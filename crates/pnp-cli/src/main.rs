//! Binary entry point for the pnp_cli (Pinch'n'Print) unified CLI.
//!
//! Thin clap dispatcher over a noun-namespaced verb tree:
//! - `slice`         — one-shot slice: model → G-code
//! - `module`        — module-author commands (new / diagnose / config-schema)
//! - `mesh`          — mesh ops (repair / decimate / import)
//! - `dag`           — DAG introspection (stages / stage / depends / claims)

use pnp_cli::io::{write_with_parents, OutputFormat};
use pnp_cli::module_new;
use pnp_cli::profile_cmd::run_profile_from;

// Install the host-allocation accounting wrapper as the process global
// allocator so `--report` can attribute per-bracket bytes. The wrapper's fast
// path when accounting is disabled is a single relaxed atomic load per call;
// `report_alloc::enable()` flips it on for the duration of a `--report` run.
// Gated by the `report` feature so `--no-default-features` builds don't pull
// the symbol in.
//
// See docs/16_slicer_report.md §"Global allocator contract" for the binary
// installation contract. The wrapped allocator is mimalloc rather than the
// system heap (wayfinder ticket 102 candidate).
#[cfg(feature = "report")]
#[global_allocator]
static ALLOC: slicer_runtime::report::AccountingAllocator<mimalloc::MiMalloc> =
    slicer_runtime::report::AccountingAllocator::new(mimalloc::MiMalloc);

mod helpers_cmd;
mod scad_cmd;

use std::path::PathBuf;

use clap::{ArgGroup, Parser, Subcommand, ValueEnum};
use slicer_runtime::{runtime_builtins, SliceRunOptions};
use slicer_scheduler::dag_cli::{run_dag_claims, run_dag_depends, run_dag_stage, run_dag_stages};
use slicer_scheduler::{
    assemble_search_roots, load_modules_from_roots_with_integrated, LoadedModule, Producer,
};

/// Exit status used when a slice is cancelled by a signal or stdin EOF.
pub const EXIT_CODE_CANCELLED: i32 = 130;

// ---------------------------------------------------------------------------
// Top-level CLI
// ---------------------------------------------------------------------------

#[derive(Parser)]
#[command(name = "pnp_cli", version, about = "Pinch'n'Print modular slicer CLI")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CompatProfileArg {
    Orca,
    Neutral,
}

impl From<CompatProfileArg> for slicer_frontend::CompatProfile {
    fn from(profile: CompatProfileArg) -> Self {
        match profile {
            CompatProfileArg::Orca => Self::Orca,
            CompatProfileArg::Neutral => Self::Neutral,
        }
    }
}

#[derive(Subcommand)]
enum Cmd {
    /// One-shot slice: model → G-code
    Slice {
        /// Path to the input 3D model (STL, OBJ, or 3MF).
        #[arg(long)]
        model: PathBuf,
        #[cfg(feature = "scad")]
        /// Ordered `NAME=EXPR` SCAD overrides; may be repeated.
        #[arg(long = "scad-param", value_name = "NAME=EXPR")]
        scad_param: Vec<String>,
        #[cfg(feature = "scad")]
        /// Explicit 2D extrusion height in millimetres.
        #[arg(
            long = "scad-extrude-height",
            value_name = "MM",
            allow_hyphen_values = true
        )]
        scad_extrude_height: Option<f64>,
        /// Path to a JSON configuration file.
        #[arg(long)]
        config: Option<PathBuf>,
        /// Path to the output G-code file (default: stdout).
        #[arg(long)]
        output: Option<PathBuf>,
        /// Frontend compatibility profile (legacy default: Orca).
        #[arg(long, value_enum, default_value = "orca")]
        compat_profile: CompatProfileArg,
        /// Directory to search for additional modules. May be repeated.
        #[arg(long = "module-dir", value_name = "PATH")]
        module_dir: Vec<PathBuf>,
        /// Disable the platform default module search paths.
        #[arg(long = "no-default-module-paths")]
        no_default_module_paths: bool,
        /// Disable the integrated-module tier (tier 5) entirely.
        #[arg(long = "no-integrated-modules")]
        no_integrated_modules: bool,
        /// Path to a PNG thumbnail image to embed in the G-code header.
        #[arg(long)]
        thumbnail: Option<PathBuf>,
        /// Optional path for an HTML slicer report.
        #[cfg(feature = "report")]
        #[arg(long, value_name = "PATH.html")]
        report: Option<PathBuf>,
        /// Verbose report mode (per-layer-per-module rows). Requires `--report`.
        #[cfg(feature = "report")]
        #[arg(long, requires = "report")]
        report_verbose: bool,
        /// Emit per-stage/per-module timing events on stderr JSONL stream.
        #[arg(long = "instrument-stderr")]
        instrument_stderr: bool,
        /// Meter wasmtime fuel, attribute it to scopes, and print a ranked
        /// summary to stderr at slice end (ADR-0055). Costs throughput.
        #[arg(long)]
        profile: bool,
        /// Also attach each dispatch call's scope fold to its `module_complete`
        /// event. Requires `--profile`.
        #[arg(long = "profile-verbose", requires = "profile")]
        profile_verbose: bool,
        /// Suppress the default JSONL progress-event stream on stderr.
        #[arg(long = "no-progress-events")]
        no_progress_events: bool,
        /// Cancel the slice when stdin is closed (EOF). The process exits with code 130.
        #[arg(long = "cancel-on-stdin-eof")]
        cancel_on_stdin_eof: bool,
    },
    /// Re-summarise a captured progress-event stream without re-slicing.
    ///
    /// Reads the `profile_summary` event out of a `--profile` capture and
    /// prints the same ranked table `slice --profile` printed live. Mirrors
    /// `cargo xtask test --summary-from`: the expensive work already happened,
    /// and re-running it to see the numbers again would be the mistake.
    Profile {
        /// Path to a JSONL capture produced by `slice --profile` (the stderr
        /// stream), or `-` to read stdin.
        #[arg(long = "from", value_name = "EVENTS.JSONL")]
        from: PathBuf,
        /// Print the `profile_summary` event's JSON payload instead of the
        /// ranked table.
        #[arg(long)]
        json: bool,
    },
    /// Generate a support-geometry preview JSON document.
    SupportPreview {
        /// Path to the input 3D model (STL, OBJ, or 3MF).
        #[arg(long)]
        input: PathBuf,
        /// Path to the output support preview JSON file.
        #[arg(long)]
        output: PathBuf,
        /// Path to a JSON configuration file.
        #[arg(long)]
        config: Option<PathBuf>,
        /// Directory to search for additional modules. May be repeated.
        #[arg(long = "module-dir", value_name = "PATH")]
        module_dir: Vec<PathBuf>,
        /// Disable the platform default module search paths.
        #[arg(long = "no-default-module-paths")]
        no_default_module_paths: bool,
    },
    /// Generate a versioned visual-debug bundle, or render/compare G-code
    /// with the v2 shaded renderers (`render`, `compare`).
    VisualDebug {
        /// Legacy bundle request JSON (omit when using a subcommand).
        #[arg(long)]
        request: Option<PathBuf>,
        /// Legacy bundle output directory (omit when using a subcommand).
        #[arg(long)]
        output: Option<PathBuf>,
        #[arg(long, default_value_t = false)]
        overwrite: bool,
        #[command(subcommand)]
        action: Option<pnp_cli::visual_debug_v2::VisualDebugAction>,
    },
    /// Module-author commands
    Module {
        #[command(subcommand)]
        action: ModuleCmd,
    },
    /// Mesh operations
    Mesh {
        #[command(subcommand)]
        action: MeshCmd,
    },
    /// DAG introspection (manifest-only; no WASM compilation)
    Dag {
        #[command(subcommand)]
        action: DagCmd,
    },
    /// Wasm plugin commands (page-data bridge)
    Plugin {
        #[command(subcommand)]
        action: PluginCmd,
    },
    /// Versioned transport-agnostic JSON RPC facade (`slicer-frontend` 1.0.0).
    ///
    /// Reads one `FrontendRequest` JSON document (inline `--request`, a
    /// `--request-file`, or stdin) and writes one `FrontendResponse` JSON
    /// document to stdout. Progress events stream to stderr as JSON lines.
    FrontendRpc {
        /// Inline JSON request, or `-` to read stdin (default: stdin).
        #[arg(long)]
        request: Option<String>,
        /// Path to a JSON request file (`-` = stdin).
        #[arg(long = "request-file", value_name = "PATH")]
        request_file: Option<PathBuf>,
        /// Directory to search for additional modules. May be repeated.
        #[arg(long = "module-dir", value_name = "PATH")]
        module_dir: Vec<PathBuf>,
        /// Disable the platform default module search paths.
        #[arg(long = "no-default-module-paths")]
        no_default_module_paths: bool,
        /// Disable the integrated-module tier (tier 5) entirely.
        #[arg(long = "no-integrated-modules")]
        no_integrated_modules: bool,
    },
    /// OpenSCAD inspection and structured evaluation commands
    Scad {
        #[command(subcommand)]
        action: ScadCmd,
    },
}

// ---------------------------------------------------------------------------
// SCAD subcommands
// ---------------------------------------------------------------------------

#[derive(Subcommand)]
enum ScadCmd {
    /// Inspect top-level Customizer parameters from a self-contained SCAD script.
    Inspect {
        /// Path to the input .scad file, or `-` to read UTF-8 source from stdin.
        #[arg(long)]
        input: PathBuf,
        /// Optional diagnostic source label (default `<stdin>` or input path).
        #[arg(long)]
        label: Option<String>,
    },
    /// Evaluate a self-contained SCAD script to a mesh file and emit structured JSON to stdout.
    Eval {
        /// Path to the input .scad file, or `-` to read UTF-8 source from stdin.
        #[arg(long)]
        input: PathBuf,
        /// Path to the output mesh file.
        #[arg(long)]
        output: PathBuf,
        /// Output mesh format (default: infer from `--output` extension, else `stl`).
        #[arg(long = "output-format", value_enum)]
        output_format: Option<OutputFormat>,
        /// Optional diagnostic source label (default `<stdin>` or input path).
        #[arg(long)]
        label: Option<String>,
        /// Ordered `NAME=EXPR` SCAD overrides; may be repeated.
        #[arg(long = "scad-param", value_name = "NAME=EXPR")]
        scad_param: Vec<String>,
        /// Explicit 2D extrusion height in millimetres.
        #[arg(
            long = "scad-extrude-height",
            value_name = "MM",
            allow_hyphen_values = true
        )]
        scad_extrude_height: Option<f64>,
    },
}

// ---------------------------------------------------------------------------
// Plugin subcommands
// ---------------------------------------------------------------------------

#[derive(Subcommand)]
enum PluginCmd {
    /// Invoke a plugin's `slicer:plugin-pages/pages.page-data` export and print its JSON to stdout.
    PageData {
        /// Directory to search for plugin modules. May be repeated.
        #[arg(long = "module-dir", value_name = "PATH")]
        module_dir: Vec<PathBuf>,
        /// Disable the platform default module search paths.
        #[arg(long = "no-default-module-paths")]
        no_default_module_paths: bool,
        /// Reverse-domain module ID (e.g. `com.example.gcode-stamp`).
        #[arg(long = "module", value_name = "MODULE_ID")]
        module: String,
        /// Page ID declared in the plugin's `[[pages]]`.
        #[arg(long = "page", value_name = "PAGE_ID")]
        page: String,
        /// JSON request payload (default `{}`; max 64 KiB).
        #[arg(long = "request", value_name = "JSON", default_value = "{}")]
        request: String,
    },
}

// ---------------------------------------------------------------------------
// Module subcommands
// ---------------------------------------------------------------------------

#[derive(Subcommand)]
enum ModuleCmd {
    /// Scaffold a new module crate (Step 7 implements the body)
    New {
        /// Directory to create the new module crate in.
        #[arg(long, default_value = ".")]
        dir: PathBuf,
        /// Module name (reverse-domain, e.g. `com.example.my_infill`).
        #[arg(long)]
        name: String,
        /// Pipeline stage this module targets (e.g. `Layer::Infill`).
        #[arg(long)]
        stage: String,
    },
    /// Validate the discovered module set and emit structured diagnostics.
    Diagnose {
        /// Directory to search for modules. May be repeated.
        #[arg(long = "module-dir", value_name = "PATH")]
        module_dir: Vec<PathBuf>,
        /// Disable the platform default module search paths.
        #[arg(long = "no-default-module-paths")]
        no_default_module_paths: bool,
        /// Disable the integrated-module tier (tier 5) entirely.
        #[arg(long = "no-integrated-modules")]
        no_integrated_modules: bool,
    },
    /// Emit combined config schema JSON from loaded modules.
    ConfigSchema {
        /// Directory to search for modules. May be repeated.
        #[arg(long = "module-dir", value_name = "PATH")]
        module_dir: Vec<PathBuf>,
        /// Disable the platform default module search paths.
        #[arg(long = "no-default-module-paths")]
        no_default_module_paths: bool,
        /// Disable the integrated-module tier (tier 5) entirely.
        #[arg(long = "no-integrated-modules")]
        no_integrated_modules: bool,
    },
}

// ---------------------------------------------------------------------------
// Mesh subcommands
// ---------------------------------------------------------------------------

#[derive(Subcommand)]
enum MeshCmd {
    /// Repair a mesh: degenerate removal, orientation normalization, open-edge closure.
    Repair {
        /// Input mesh file (STL, OBJ, or 3MF).
        #[arg(long)]
        input: PathBuf,
        /// Output mesh file path.
        #[arg(long)]
        output: PathBuf,
        /// Output format (default: infer from extension).
        #[arg(long, value_enum)]
        format: Option<OutputFormat>,
        /// Print repair statistics to stderr as line-delimited JSON.
        #[arg(long)]
        stats: bool,
    },
    /// Reduce triangle count via QEM edge collapse.
    #[command(group = ArgGroup::new("decimate_target")
        .required(true)
        .multiple(false)
        .args(["target_count", "target_ratio"]))]
    Decimate {
        /// Input mesh file (STL, OBJ, or 3MF).
        #[arg(long)]
        input: PathBuf,
        /// Output mesh file path.
        #[arg(long)]
        output: PathBuf,
        /// Absolute target triangle count. Mutually exclusive with `--target-ratio`.
        #[arg(long)]
        target_count: Option<usize>,
        /// Fraction of original triangle count to retain (0.0–1.0). Mutually exclusive with `--target-count`.
        #[arg(long)]
        target_ratio: Option<f32>,
        /// Maximum allowed quadric error budget.
        #[arg(long, default_value_t = 0.01)]
        max_error: f32,
        /// Use sloppy simplification (faster, lower quality near boundaries).
        #[arg(long)]
        aggressive: bool,
        /// Print decimation statistics to stderr as line-delimited JSON.
        #[arg(long)]
        stats: bool,
    },
    /// Import a STEP/STP file as a triangulated mesh.
    Import {
        /// Input STEP or STP file.
        #[arg(long)]
        input: PathBuf,
        #[cfg(feature = "scad")]
        /// Ordered `NAME=EXPR` SCAD overrides; may be repeated.
        #[arg(long = "scad-param", value_name = "NAME=EXPR")]
        scad_param: Vec<String>,
        #[cfg(feature = "scad")]
        /// Explicit 2D extrusion height in millimetres.
        #[arg(
            long = "scad-extrude-height",
            value_name = "MM",
            allow_hyphen_values = true
        )]
        scad_extrude_height: Option<f64>,
        /// Output mesh file path.
        #[arg(long)]
        output: PathBuf,
        /// Output format.
        #[arg(long, value_enum, default_value_t = OutputFormat::Stl)]
        output_format: OutputFormat,
        /// Merge all solids into a single mesh before output.
        #[arg(long)]
        merge_components: bool,
        /// Skip the automatic repair pass applied after tessellation.
        #[arg(long)]
        no_repair: bool,
        /// Print import statistics to stderr as line-delimited JSON.
        #[arg(long)]
        stats: bool,
    },
    /// Convert a mesh file between formats, optionally splitting or merging connected components.
    Convert {
        /// Input mesh file (STL, OBJ, or 3MF). STEP/STP not accepted — use `mesh import`.
        #[arg(long)]
        input: PathBuf,
        /// Output mesh file path.
        #[arg(long)]
        output: PathBuf,
        /// Output format (default: infer from extension).
        #[arg(long, value_enum, alias = "format")]
        output_format: Option<OutputFormat>,
        /// Keep all connected components merged into one object per input object (no splitting).
        #[arg(long)]
        merge_components: bool,
        /// Apply mesh repair before writing output.
        #[arg(long)]
        repair: bool,
    },
}

// ---------------------------------------------------------------------------
// DAG subcommands
// ---------------------------------------------------------------------------

#[derive(Subcommand)]
enum DagCmd {
    /// List every discovered stage with tier, module count, and claim count.
    Stages {
        /// Directory to search for modules. May be repeated.
        #[arg(long = "module-dir", value_name = "PATH")]
        module_dir: Vec<PathBuf>,
        /// Disable the platform default module search paths.
        #[arg(long = "no-default-module-paths")]
        no_default_module_paths: bool,
        /// Disable the integrated-module tier (tier 5) entirely.
        #[arg(long = "no-integrated-modules")]
        no_integrated_modules: bool,
        /// Optional model file for object-id context.
        #[arg(long, value_name = "PATH")]
        model: Option<PathBuf>,
    },
    /// Full detail for a single stage (canonical id, e.g. `Layer::Infill`).
    Stage {
        /// Canonical stage id (e.g. `PrePass::MeshAnalysis`).
        id: String,
        /// Directory to search for modules. May be repeated.
        #[arg(long = "module-dir", value_name = "PATH")]
        module_dir: Vec<PathBuf>,
        /// Disable the platform default module search paths.
        #[arg(long = "no-default-module-paths")]
        no_default_module_paths: bool,
        /// Disable the integrated-module tier (tier 5) entirely.
        #[arg(long = "no-integrated-modules")]
        no_integrated_modules: bool,
        /// Optional model file.
        #[arg(long, value_name = "PATH")]
        model: Option<PathBuf>,
    },
    /// Upstream and downstream edges for a single module, across all stages.
    Depends {
        /// Reverse-domain module id (e.g. `com.example.cubic_infill`).
        module_id: String,
        /// Directory to search for modules. May be repeated.
        #[arg(long = "module-dir", value_name = "PATH")]
        module_dir: Vec<PathBuf>,
        /// Disable the platform default module search paths.
        #[arg(long = "no-default-module-paths")]
        no_default_module_paths: bool,
        /// Disable the integrated-module tier (tier 5) entirely.
        #[arg(long = "no-integrated-modules")]
        no_integrated_modules: bool,
        /// Optional model file.
        #[arg(long, value_name = "PATH")]
        model: Option<PathBuf>,
    },
    /// List every claim with its holders, requesters, and interchangeability.
    Claims {
        /// Directory to search for modules. May be repeated.
        #[arg(long = "module-dir", value_name = "PATH")]
        module_dir: Vec<PathBuf>,
        /// Disable the platform default module search paths.
        #[arg(long = "no-default-module-paths")]
        no_default_module_paths: bool,
        /// Disable the integrated-module tier (tier 5) entirely.
        #[arg(long = "no-integrated-modules")]
        no_integrated_modules: bool,
        /// Optional model file.
        #[arg(long, value_name = "PATH")]
        model: Option<PathBuf>,
    },
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn cli_integrated_registrations(
    no_integrated_modules: bool,
) -> Vec<slicer_scheduler::IntegratedModuleRegistration> {
    pnp_cli::frontend_rpc::integrated_registrations(no_integrated_modules)
}

fn load_dag_modules(
    module_dir: &[PathBuf],
    no_default_module_paths: bool,
    no_integrated_modules: bool,
) -> Vec<LoadedModule> {
    let search_roots = assemble_search_roots(module_dir, no_default_module_paths);
    match load_modules_from_roots_with_integrated(
        &search_roots,
        &cli_integrated_registrations(no_integrated_modules),
    ) {
        Ok(r) => r.modules,
        Err(e) => {
            eprintln!("error loading modules: {e:?}");
            std::process::exit(2);
        }
    }
}

fn dag_producers<'a>(loaded: &'a [LoadedModule]) -> Vec<&'a dyn Producer> {
    let mut producers: Vec<&'a dyn Producer> = runtime_builtins()
        .into_iter()
        .map(|p| p as &'a dyn Producer)
        .collect();
    producers.extend(loaded.iter().map(|m| m as &dyn Producer));
    producers
}

fn object_ids_from_model(path: &std::path::Path) -> Option<Vec<String>> {
    match slicer_model_io::load_model(path) {
        Ok(ir) => Some(ir.objects.iter().map(|o| o.id.clone()).collect()),
        Err(e) => {
            eprintln!("warning: failed to load --model {}: {e}", path.display());
            None
        }
    }
}

fn print_json<T: serde::Serialize>(value: &T) {
    match serde_json::to_string_pretty(value) {
        Ok(json) => println!("{json}"),
        Err(e) => {
            eprintln!("error: failed to serialize output: {e}");
            std::process::exit(1);
        }
    }
}

/// Parse and validate the command-local SCAD flags into adapter options.
///
/// The raw `NAME=EXPR` tokens are split at their **first** `=` and forwarded in
/// input order with duplicates, identifier case, `$` names and expression bytes
/// preserved. Nothing here parses the value as JSON, shell code or slicer
/// config; the adapter owns expression grammar.
///
/// Returns the CLI-facing message (already carrying its fragment) on invalid
/// input; callers print it as `error: <message>` and exit 2.
#[cfg(feature = "scad")]
fn scad_cli_options(
    raw_parameters: &[String],
    extrude_height_mm: Option<f64>,
) -> Result<helpers_cmd::ScadImportOptions, String> {
    let mut parameters = Vec::with_capacity(raw_parameters.len());
    for raw in raw_parameters {
        let Some((name, expression)) = raw.split_once('=') else {
            return Err(format!(
                "SCAD_INVALID_PARAMETER_ARGUMENT: '{raw}' is not NAME=EXPR; expected NAME=EXPR"
            ));
        };
        if name.is_empty() {
            return Err(format!(
                "SCAD_INVALID_PARAMETER_ARGUMENT: '{raw}' has an empty name; \
                 expected NAME=EXPR with a non-empty name"
            ));
        }
        if expression.is_empty() {
            return Err(format!(
                "SCAD_INVALID_PARAMETER_ARGUMENT: '{raw}' has an empty expression; \
                 expected NAME=EXPR with a non-empty expression"
            ));
        }
        parameters.push(slicer_model_io::ScadParameter {
            name: name.to_owned(),
            expression: expression.to_owned(),
        });
    }

    if let Some(height) = extrude_height_mm {
        if !height.is_finite() || height <= 0.0 {
            return Err(format!(
                "SCAD_INVALID_EXTRUSION_HEIGHT: {height} is not a valid extrusion height; \
                 the height must be finite and strictly positive"
            ));
        }
    }

    Ok(helpers_cmd::ScadImportOptions::new(
        parameters,
        extrude_height_mm,
    ))
}

// ---------------------------------------------------------------------------
// main
// ---------------------------------------------------------------------------

/// Install the process-wide `log` implementation.
///
/// Without an implementation crate the `log` facade discards every record —
/// including the module logs `forward_module_logs` fans out with target
/// `slicer_module::<module_id>` and every native `log::` call site in the
/// workspace. `RUST_LOG` is honoured verbatim (so
/// `RUST_LOG=slicer_module::com.example.infill=debug` filters per module);
/// when it is unset the filter defaults to `warn`.
///
/// This writes to stderr through `env_logger`'s own writer and does not touch
/// the direct `eprintln!` diagnostics (e.g. the `warning: startup DAG ...`
/// advisories in `run_slice`), which stay unconditional.
fn init_logging() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
}

fn main() {
    init_logging();
    let cli = Cli::parse();
    match cli.cmd {
        // ── slice ──────────────────────────────────────────────────────────
        Cmd::Slice {
            model,
            #[cfg(feature = "scad")]
            scad_param,
            #[cfg(feature = "scad")]
            scad_extrude_height,
            config,
            output,
            compat_profile,
            module_dir,
            no_default_module_paths,
            no_integrated_modules,
            thumbnail,
            #[cfg(feature = "report")]
            report,
            #[cfg(feature = "report")]
            report_verbose,
            instrument_stderr,
            profile,
            profile_verbose,
            no_progress_events,
            cancel_on_stdin_eof,
        } => {
            if !model.exists() {
                eprintln!("error: model file not found: {}", model.display());
                std::process::exit(1);
            }
            if let Some(ref cfg) = config {
                if !cfg.exists() {
                    eprintln!("error: config file not found: {}", cfg.display());
                    std::process::exit(1);
                }
            }
            #[cfg(feature = "scad")]
            let scad_options = match scad_cli_options(&scad_param, scad_extrude_height) {
                Ok(options) => options,
                Err(message) => {
                    eprintln!("error: {message}");
                    std::process::exit(2);
                }
            };
            #[cfg(not(feature = "scad"))]
            let scad_options = helpers_cmd::ScadImportOptions::default();
            #[cfg(not(feature = "scad"))]
            let _ = &scad_options;
            #[cfg(feature = "scad")]
            {
                if !scad_options.is_empty()
                    && !matches!(
                        slicer_model_io::detect_format(&model),
                        Ok(slicer_model_io::ModelFormat::Scad)
                    )
                {
                    eprintln!(
                        "error: SCAD_OPTIONS_REQUIRE_SCAD_INPUT: \
                         --scad-param/--scad-extrude-height require a .scad input ({})",
                        model.display()
                    );
                    std::process::exit(2);
                }
            }
            let output_path = output.clone();
            let model_label = model.to_string_lossy().into_owned();
            // A `.scad` input is evaluated through the explicit adapter; every
            // other format keeps the non-evaluating `load_model` path. The
            // branch keys on the *detected* format, not on the flags: a plain
            // `--model model.scad` slices with default options, while a
            // non-SCAD input carrying SCAD flags was already rejected above.
            #[cfg(feature = "scad")]
            let mesh = if matches!(
                slicer_model_io::detect_format(&model),
                Ok(slicer_model_io::ModelFormat::Scad)
            ) {
                match slicer_model_io::load_scad_model(&model, &scad_options.eval_options()) {
                    Ok(loaded) => {
                        // Accepted information goes to stderr before any G-code
                        // exists. Slice has no `--stats`/JSONL diagnostic event;
                        // the plain `note:` line matches `place_model_on_bed`'s
                        // convention.
                        for diagnostic in &loaded.diagnostics {
                            eprintln!("note: scad {}: {}", diagnostic.code, diagnostic.message);
                        }
                        loaded.mesh
                    }
                    Err(e) => {
                        eprintln!("error: failed to load model {}: {e}", model.display());
                        std::process::exit(1);
                    }
                }
            } else {
                match slicer_model_io::load_model(&model) {
                    Ok(m) => m,
                    Err(e) => {
                        eprintln!("error: failed to load model {}: {e}", model.display());
                        std::process::exit(1);
                    }
                }
            };
            #[cfg(not(feature = "scad"))]
            let mesh = match slicer_model_io::load_model(&model) {
                Ok(m) => m,
                Err(e) => {
                    eprintln!("error: failed to load model {}: {e}", model.display());
                    std::process::exit(1);
                }
            };
            let mesh = std::sync::Arc::new(place_model_on_bed(mesh, &model, config.as_deref()));
            // Model-authored layer ranges live only in a 3MF's
            // `Metadata/layer_config_ranges.xml` member, so bare meshes
            // (STL/OBJ) can never carry them and are not probed. Parse the
            // member once here — the runtime never touches model bytes — and
            // map its one-based object ordinals onto the loaded MeshIR object
            // order (post-`place_model_on_bed`; that step is a pass-through
            // for 3MF). A malformed member or unmappable ordinal fails the
            // whole slice before any module loads, atomically.
            let layer_ranges: Vec<slicer_config::LayerRangeInput> = if matches!(
                slicer_model_io::detect_format(&model),
                Ok(slicer_model_io::ModelFormat::ThreeMf)
            ) {
                let raw = match slicer_model_io::read_3mf_layer_config_ranges(&model) {
                    Ok(raw) => raw,
                    Err(e) => {
                        eprintln!(
                            "error: failed to read layer ranges from {}: {e}",
                            model.display()
                        );
                        std::process::exit(1);
                    }
                };
                let object_ids: Vec<slicer_ir::ObjectId> = mesh
                    .objects
                    .iter()
                    .map(|object| object.id.clone())
                    .collect();
                match slicer_model_io::map_layer_config_ranges(&raw, &object_ids) {
                    Ok(mapped) => mapped
                        .into_iter()
                        .map(|range| slicer_config::LayerRangeInput {
                            object_id: range.object_id,
                            source_index: range.source_index,
                            min_z: range.min_z,
                            max_z: range.max_z,
                            values: range.values,
                        })
                        .collect(),
                    Err(e) => {
                        eprintln!(
                            "error: failed to map layer ranges from {}: {e}",
                            model.display()
                        );
                        std::process::exit(1);
                    }
                }
            } else {
                Vec::new()
            };
            #[cfg(feature = "report")]
            let (report_opt, report_verbose_opt) = (report, report_verbose);
            #[cfg(not(feature = "report"))]
            let (report_opt, report_verbose_opt): (Option<PathBuf>, bool) = (None, false);
            // Seed the model's authored config (from a 3MF project's
            // project_settings.config) so the G-code / pipeline sees the
            // real, per-model OrcaSlicer settings rather than the
            // serializer's hardcoded defaults. The extractor is generic:
            // every key in the sidecar is ingested with heuristic string
            // coercion (see `coerce_string_to_config_value`), so any
            // OrcaSlicer key PNP learns to consume later is already
            // available in `config_overrides` without further wiring.
            let mut config_overrides: std::collections::HashMap<String, slicer_ir::ConfigValue> =
                std::collections::HashMap::new();
            if let Some(sidecar) = slicer_model_io::read_3mf_project_settings(&model) {
                // `filament_colour` / `extruder_colour` come through as
                // `ConfigValue::List` from the generic extractor (they are
                // JSON arrays in `project_settings.config`). Downstream
                // consumers (`serialize.rs::resolve_filament_colour_csv`,
                // `visual_debug.rs::filament_tool_colors`) accept both
                // `String` (semicolon-joined) and `List`, so we forward the
                // list form directly.
                for (key, value) in sidecar {
                    if key == "thumbnail_path" {
                        // `thumbnail_path` is an invocation-time routing
                        // key for `pipeline.rs` to read a PNG from disk;
                        // a 3MF should never override it — the CLI
                        // `--thumbnail` flag is the correct source.
                        continue;
                    }
                    config_overrides.insert(key, value);
                }
            }
            // Seed `<plate>` metadata from `Metadata/model_settings.config` (ticket 09, P1.0).
            // Plate metadata overrides project-level defaults, while explicit `--config` wins over both.
            if let Some(plate_meta) = slicer_model_io::read_3mf_plate_metadata(&model) {
                for (key, value) in plate_meta {
                    if key == "thumbnail_path" {
                        continue;
                    }
                    config_overrides.insert(key, slicer_ir::ConfigValue::String(value));
                }
            }
            let cancel_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let signal_cancel_flag = cancel_flag.clone();
            if let Err(e) = ctrlc::set_handler(move || {
                signal_cancel_flag.store(true, std::sync::atomic::Ordering::Relaxed);
            }) {
                eprintln!("warning: failed to install cancellation signal handler: {e}");
            }
            if cancel_on_stdin_eof {
                let stdin_cancel_flag = cancel_flag.clone();
                std::thread::spawn(move || {
                    let mut stdin = std::io::stdin();
                    let mut buffer = [0_u8; 4096];
                    loop {
                        match std::io::Read::read(&mut stdin, &mut buffer) {
                            Ok(0) => {
                                stdin_cancel_flag.store(true, std::sync::atomic::Ordering::Relaxed);
                                break;
                            }
                            Ok(_) => {}
                            Err(_) => break,
                        }
                    }
                });
            }
            let opts = SliceRunOptions {
                mesh,
                model_label,
                config_path: config,
                output_path: output,
                module_dirs: module_dir,
                no_default_module_paths,
                no_integrated_modules,
                thumbnail,
                report: report_opt,
                report_verbose: report_verbose_opt,
                instrument_stderr,
                profile,
                profile_verbose,
                progress_events: !no_progress_events,
                cancel_flag: Some(cancel_flag.clone()),
                config_overrides,
                layer_ranges,
            };
            match slicer_runtime::run_slice_with_export_options(
                opts,
                slicer_runtime::SliceExportOptions {
                    compat_profile: compat_profile.into(),
                    capture_preview: false,
                },
            ) {
                Ok(outcome) => {
                    // Printed to stderr, after the JSONL stream, so G-code on
                    // stdout is never polluted by a diagnostic.
                    if let Some(summary) = outcome.profile.as_ref() {
                        eprint!("{}", slicer_runtime::format_profile_summary(summary));
                    }
                    if let Some(out_path) = output_path {
                        if let Err(e) = write_with_parents(&out_path, outcome.gcode_text.as_bytes())
                        {
                            eprintln!("error: failed to write output {}: {e}", out_path.display());
                            std::process::exit(1);
                        }
                    } else {
                        print!("{}", outcome.gcode_text);
                    }
                }
                Err(e) => {
                    if cancel_flag.load(std::sync::atomic::Ordering::Relaxed) {
                        if let Some(ref out_path) = output_path {
                            let _ = std::fs::remove_file(out_path);
                        }
                        let output_label = output_path.as_ref().map_or_else(
                            || "<stdout>".to_owned(),
                            |path| path.display().to_string(),
                        );
                        eprintln!("slice cancelled; output not written: {output_label}");
                        std::process::exit(EXIT_CODE_CANCELLED);
                    }
                    eprintln!("error: {e}");
                    std::process::exit(1);
                }
            }
        }

        Cmd::Profile { from, json } => match run_profile_from(&from, json) {
            Ok(rendered) => print!("{rendered}"),
            Err(e) => {
                eprintln!("error: {e}");
                std::process::exit(1);
            }
        },

        Cmd::SupportPreview {
            input,
            output,
            config,
            module_dir,
            no_default_module_paths,
        } => {
            if pnp_cli::support_preview::run_support_preview(
                &input,
                &output,
                config.as_deref(),
                &module_dir,
                no_default_module_paths,
            )
            .map_err(|e| {
                eprintln!("support-preview failed: {e}");
                e
            })
            .is_err()
            {
                std::process::exit(1);
            }
        }

        Cmd::VisualDebug {
            request,
            output,
            overwrite,
            action,
        } => {
            if let Some(action) = action {
                match pnp_cli::visual_debug_v2::run_cli(action) {
                    Ok(summary_path) => println!("{}", summary_path.display()),
                    Err(e) => {
                        eprintln!("error: {e}");
                        std::process::exit(1);
                    }
                }
            } else {
                let (Some(request), Some(output)) = (request, output) else {
                    eprintln!(
                        "error: visual-debug requires --request and --output (legacy bundle mode), \
                         or a subcommand: render, compare"
                    );
                    std::process::exit(1);
                };
                match pnp_cli::visual_debug::run_cli(&request, &output, overwrite) {
                    Ok(manifest_path) => println!("{}", manifest_path.display()),
                    Err(e) => {
                        eprintln!("error: {e}");
                        std::process::exit(1);
                    }
                }
            }
        }

        // ── module ─────────────────────────────────────────────────────────
        Cmd::Module { action } => match action {
            ModuleCmd::New { dir, name, stage } => {
                if let Err(e) = module_new::execute_in(&dir, &name, &stage) {
                    eprintln!("error: {e}");
                    std::process::exit(1);
                }
            }
            ModuleCmd::Diagnose {
                module_dir,
                no_default_module_paths,
                no_integrated_modules,
            } => {
                std::process::exit(slicer_runtime::diagnose::run_diagnose(
                    &module_dir,
                    no_default_module_paths,
                    no_integrated_modules,
                ));
            }
            ModuleCmd::ConfigSchema {
                module_dir,
                no_default_module_paths,
                no_integrated_modules,
            } => {
                let options = pnp_cli::frontend_rpc::CliModuleOptions::new(
                    module_dir,
                    no_default_module_paths,
                    no_integrated_modules,
                );
                match pnp_cli::frontend_rpc::config_schema_json(&options) {
                    Ok(json) => println!("{json}"),
                    Err(error) => {
                        eprintln!("error loading modules: {error}");
                        std::process::exit(1);
                    }
                }
            }
        },

        // ── mesh ───────────────────────────────────────────────────────────
        Cmd::Mesh { action } => match action {
            MeshCmd::Repair {
                input,
                output,
                format,
                stats,
            } => {
                std::process::exit(helpers_cmd::run_repair(&input, &output, format, stats));
            }
            MeshCmd::Decimate {
                input,
                output,
                target_count,
                target_ratio,
                max_error,
                aggressive,
                stats,
            } => {
                std::process::exit(helpers_cmd::run_decimate(
                    &input,
                    &output,
                    target_count,
                    target_ratio,
                    max_error,
                    aggressive,
                    stats,
                ));
            }
            MeshCmd::Import {
                input,
                #[cfg(feature = "scad")]
                scad_param,
                #[cfg(feature = "scad")]
                scad_extrude_height,
                output,
                output_format,
                merge_components,
                no_repair,
                stats,
            } => {
                #[cfg(feature = "scad")]
                let scad_options = match scad_cli_options(&scad_param, scad_extrude_height) {
                    Ok(options) => options,
                    Err(message) => {
                        eprintln!("error: {message}");
                        std::process::exit(2);
                    }
                };
                #[cfg(not(feature = "scad"))]
                let scad_options = helpers_cmd::ScadImportOptions::default();
                #[cfg(feature = "scad")]
                {
                    if !scad_options.is_empty()
                        && !matches!(
                            slicer_model_io::detect_format(&input),
                            Ok(slicer_model_io::ModelFormat::Scad)
                        )
                    {
                        eprintln!(
                            "error: SCAD_OPTIONS_REQUIRE_SCAD_INPUT: \
                             --scad-param/--scad-extrude-height require a .scad input ({})",
                            input.display()
                        );
                        std::process::exit(2);
                    }
                }
                std::process::exit(helpers_cmd::run_import_command(
                    &input,
                    &output,
                    output_format,
                    merge_components,
                    no_repair,
                    stats,
                    scad_options,
                ));
            }
            MeshCmd::Convert {
                input,
                output,
                output_format,
                merge_components,
                repair,
            } => {
                std::process::exit(helpers_cmd::run_convert(
                    &input,
                    &output,
                    output_format,
                    merge_components,
                    repair,
                ));
            }
        },

        // ── dag ────────────────────────────────────────────────────────────
        Cmd::Dag { action } => match action {
            DagCmd::Stages {
                module_dir,
                no_default_module_paths,
                no_integrated_modules,
                model: _,
            } => {
                let loaded =
                    load_dag_modules(&module_dir, no_default_module_paths, no_integrated_modules);
                let producers = dag_producers(&loaded);
                print_json(&run_dag_stages(&producers));
            }
            DagCmd::Stage {
                id,
                module_dir,
                no_default_module_paths,
                no_integrated_modules,
                model: _,
            } => {
                let loaded =
                    load_dag_modules(&module_dir, no_default_module_paths, no_integrated_modules);
                let producers = dag_producers(&loaded);
                match run_dag_stage(&producers, &id) {
                    Some(out) => print_json(&out),
                    None => {
                        eprintln!("error: no modules in stage {id:?}");
                        std::process::exit(1);
                    }
                }
            }
            DagCmd::Depends {
                module_id,
                module_dir,
                no_default_module_paths,
                no_integrated_modules,
                model,
            } => {
                let loaded =
                    load_dag_modules(&module_dir, no_default_module_paths, no_integrated_modules);
                let producers = dag_producers(&loaded);
                let object_ids = model.as_deref().and_then(object_ids_from_model);
                match run_dag_depends(&producers, &module_id, object_ids.as_deref()) {
                    Some(out) => print_json(&out),
                    None => {
                        eprintln!("error: module {module_id:?} not found in any loaded manifest");
                        std::process::exit(1);
                    }
                }
            }
            DagCmd::Claims {
                module_dir,
                no_default_module_paths,
                no_integrated_modules,
                model: _,
            } => {
                let loaded =
                    load_dag_modules(&module_dir, no_default_module_paths, no_integrated_modules);
                let producers = dag_producers(&loaded);
                print_json(&run_dag_claims(&producers));
            }
        },
        // ── plugin ─────────────────────────────────────────────────────────
        Cmd::Plugin { action } => match action {
            PluginCmd::PageData {
                module_dir,
                no_default_module_paths,
                module,
                page,
                request,
            } => {
                if let Err(err) = pnp_cli::plugin_cmd::run_plugin_page_data(
                    &module_dir,
                    no_default_module_paths,
                    &module,
                    &page,
                    &request,
                ) {
                    eprintln!("error: {err}");
                    std::process::exit(1);
                }
            }
        },
        // ── frontend-rpc ───────────────────────────────────────────────────
        Cmd::FrontendRpc {
            request,
            request_file,
            module_dir,
            no_default_module_paths,
            no_integrated_modules,
        } => {
            let bytes = match (request_file.as_deref(), request.as_deref()) {
                (Some(path), _) => slicer_frontend::native::read_request_bytes(Some(path)),
                (None, Some("-")) | (None, None) => {
                    slicer_frontend::native::read_request_bytes(None)
                }
                (None, Some(text)) => Ok(text.as_bytes().to_vec()),
            };
            let bytes = match bytes {
                Ok(bytes) => bytes,
                Err(error) => {
                    eprintln!("error: {error}");
                    std::process::exit(1);
                }
            };
            let options = pnp_cli::frontend_rpc::CliModuleOptions::new(
                module_dir,
                no_default_module_paths,
                no_integrated_modules,
            );
            let response = pnp_cli::frontend_rpc::handle_frontend_request(&options, &bytes);
            match serde_json::to_string(&response) {
                Ok(json) => println!("{json}"),
                Err(error) => {
                    eprintln!("error: failed to serialize response: {error}");
                    std::process::exit(1);
                }
            }
            if !response.ok {
                std::process::exit(1);
            }
        }
        // ── scad ───────────────────────────────────────────────────────────
        Cmd::Scad { action } => match action {
            ScadCmd::Inspect { input, label } => {
                std::process::exit(scad_cmd::run_scad_inspect(&input, label.as_deref()));
            }
            ScadCmd::Eval {
                input,
                output,
                output_format,
                label,
                scad_param,
                scad_extrude_height,
            } => {
                std::process::exit(scad_cmd::run_scad_eval(
                    &input,
                    &output,
                    output_format,
                    label.as_deref(),
                    &scad_param,
                    scad_extrude_height,
                ));
            }
        },
    }
}

/// Place a freshly loaded model on the print bed.
///
/// Bare meshes carry no plate coordinate system — their coordinates are
/// whatever the authoring tool emitted — so they are dropped onto the bed and
/// centred on it. That covers STL and OBJ, plus a SCAD script that was
/// *explicitly* loaded through `load_scad_model` (source coordinates, exactly
/// like an STL).
///
/// A 3MF keeps its authored XY. A Bambu Studio / OrcaSlicer project 3MF
/// (`slicer_model_io::is_project_3mf`) also keeps its authored Z; any other
/// 3MF has each object dropped onto the bed in Z
/// (`slicer_model_io::ensure_objects_on_bed`).
///
/// Mirrors OrcaSlicer's CLI load (`OrcaSlicer.cpp`): every object loaded from
/// an STL or a non-project 3MF gets `ModelObject::ensure_on_bed`
/// (`Model.cpp`), while a project 3MF is exempt unless `--ensure-on-bed` is
/// given. Canonical also arranges non-project 3MF objects in XY
/// (`need_arrange`); pnp does not (recorded as a [FWD] gap). Centring a bare
/// mesh is `Model::center_instances_around_point` (`Model.cpp`).
fn place_model_on_bed(
    mut mesh: slicer_ir::MeshIR,
    model_path: &std::path::Path,
    config_path: Option<&std::path::Path>,
) -> slicer_ir::MeshIR {
    match slicer_model_io::detect_format(model_path) {
        Ok(
            slicer_model_io::ModelFormat::Stl
            | slicer_model_io::ModelFormat::Obj
            | slicer_model_io::ModelFormat::Scad,
        ) => {}
        Ok(slicer_model_io::ModelFormat::ThreeMf) => {
            if slicer_model_io::is_project_3mf(model_path) {
                // Project placement is authored in both XY and Z.
                return mesh;
            }
            for (object_id, dz) in slicer_model_io::ensure_objects_on_bed(&mut mesh) {
                eprintln!("note: dropped 3MF object {object_id} onto the bed (dz={dz:.2} mm)");
            }
            return mesh;
        }
        // An undetectable format has already failed in `load_model`, so treat
        // it as pass-through.
        Err(_) => return mesh,
    }

    let (bed_shape, warning) = read_bed_shape(config_path);
    if let Some(msg) = warning {
        eprintln!("{msg}");
    }
    let Some(center) = slicer_model_io::bed_center_mm(&bed_shape) else {
        eprintln!("warning: bed_shape does not describe a usable plate; skipping bed placement");
        return mesh;
    };

    if let Some(p) = slicer_model_io::place_bare_mesh_on_bed(&mut mesh, center) {
        if p.dx != 0.0 || p.dy != 0.0 || p.dz != 0.0 {
            eprintln!(
                "note: placed model on bed centre ({:.1}, {:.1}) mm (shift dx={:.2} dy={:.2} dz={:.2} mm)",
                center.0, center.1, p.dx, p.dy, p.dz
            );
        }
        // `world_z_extent` is cached when the object is assembled at load time.
        // Placement translates the geometry afterwards, so refresh the cache or
        // it would keep describing the pre-placement Z range (a model loaded
        // below Z=0 would still report a negative `z_min` while resting on the
        // plate).
        for object in &mut mesh.objects {
            let extent = slicer_model_io::loader::object_world_z_extent(object);
            object.world_z_extent = extent;
        }
    }
    warn_if_off_bed(&mesh, &bed_shape, belt_infinite_y(config_path));
    mesh
}

/// The operator-facing bed warning, or `None` when there is nothing to warn
/// about.
///
/// Extracted from `warn_if_off_bed` (packet 09 step 11) so the classification
/// is assertable without stderr capture:
/// - `BedOverflow::Exceeds` keeps the pre-existing warning text verbatim,
///   including the `belt_printer_infinite_y` X-only narrowing and the run of
///   spaces where a line was joined (left deliberately: it is an
///   operator-visible line and this step is about classification).
/// - `BedOverflow::Undetermined` gets its own text naming the defect variant
///   and the number of coordinates supplied — a malformed plate warns instead
///   of reading as Fits (INV-06).
/// - `BedOverflow::Fits` returns `None`.
fn bed_warning(mesh: &slicer_ir::MeshIR, bed_shape: &[f64], infinite_y: bool) -> Option<String> {
    match slicer_model_io::bed_overflow_mm(mesh, bed_shape) {
        slicer_model_io::BedOverflow::Fits => None,
        slicer_model_io::BedOverflow::Exceeds { x_mm, y_mm } => {
            let over_x = x_mm;
            let over_y = if infinite_y { 0.0 } else { y_mm };
            if over_x <= 0.0 && over_y <= 0.0 {
                return None;
            }
            Some(format!(
                "warning: model extends past the print bed by {over_x:.2} mm in X and              {over_y:.2} mm in Y; slicing anyway, but the print will not fit"
            ))
        }
        slicer_model_io::BedOverflow::Undetermined { reason } => Some(format!(
            "warning: bed_shape is malformed ({reason:?}): {} coordinates supplied; cannot tell whether the model fits the print bed",
            bed_shape.len()
        )),
    }
}

/// Warn when the model's XY footprint spills past the plate.
///
/// Nothing downstream knows the printer volume (`MeshIR::build_volume` is the
/// model AABB, not the plate), so without this a too-large model slices
/// silently and prints off the bed. Warn rather than fail: `bed_shape` falls
/// back to a 250 x 250 default when unconfigured, and refusing to slice on an
/// unconfigured bed would be worse than printing a warning.
///
/// On a belt printer with `belt_printer_infinite_y` the belt direction (bed Y)
/// is unbounded, so only an X overflow is reported.
fn warn_if_off_bed(mesh: &slicer_ir::MeshIR, bed_shape: &[f64], infinite_y: bool) {
    if let Some(message) = bed_warning(mesh, bed_shape, infinite_y) {
        eprintln!("{message}");
    }
}

/// Parse `printable_area` from a config JSON value.
///
/// Accepts both spellings Orca and this port produce: the interleaved
/// `[x0, y0, x1, y1, ...]` float list and the 3MF point-string form
/// (`["0x0", "250x0", ...]`, expanded through
/// [`slicer_ir::parse_orca_point_string`]). The registry path already accepts
/// both; this pre-ingestion reader must agree with it or bed placement uses
/// the 250 x 250 fallback for a plate the slicer itself understands.
fn parse_printable_area(value: &serde_json::Value) -> Option<Vec<f64>> {
    let area = value.get("printable_area")?.as_array()?;
    let mut out = Vec::with_capacity(area.len() * 2);
    for item in area {
        if let Some(number) = item.as_f64() {
            out.push(number);
        } else {
            let (x, y) = slicer_ir::parse_orca_point_string(item.as_str()?)?;
            out.push(x);
            out.push(y);
        }
    }
    Some(out)
}

/// Whether the `--config` JSON selects a belt printer with an unbounded belt
/// axis (`belt_printer` and `belt_printer_infinite_y`, the latter defaulting
/// to `true` as in Orca).
fn belt_infinite_y(config_path: Option<&std::path::Path>) -> bool {
    let Some(value) = config_path
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
    else {
        return false;
    };
    let flag = |key: &str, default: bool| match value.get(key) {
        Some(serde_json::Value::Bool(b)) => *b,
        Some(serde_json::Value::Number(n)) => n.as_f64().is_some_and(|v| v != 0.0),
        Some(serde_json::Value::String(s)) => s == "1" || s == "true",
        _ => default,
    };
    flag("belt_printer", false) && flag("belt_printer_infinite_y", true)
}

/// `printable_area` from the `--config` JSON, falling back to the resolved
/// default, plus a warning when the authored area is malformed.
///
/// Returns `(shape, warning)`: a valid authored area round-trips as
/// `(coords, None)`; an absent area (no config, unreadable JSON, or no
/// `printable_area` key) returns the default silently, as before; a malformed
/// authored area — unparseable, or parsing to a polygon that cannot describe
/// a plate — returns the 250 x 250 default with a `Some` warning naming
/// `printable_area` and the fallback, so the silent fallback is no longer
/// silent (packet 09, INV-06).
fn read_bed_shape(config_path: Option<&std::path::Path>) -> (Vec<f64>, Option<String>) {
    let default_shape = || slicer_ir::ResolvedConfig::default().printable_area;
    let fallback_warning = |path: &std::path::Path, detail: &str| {
        format!(
            "warning: printable_area in {} is malformed ({detail}); falling back to the default 250 x 250 bed",
            path.display()
        )
    };
    let Some(path) = config_path else {
        return (default_shape(), None);
    };
    let Some(value) = std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
    else {
        // No readable config JSON: the area is absent, not malformed.
        return (default_shape(), None);
    };
    if value.get("printable_area").is_none() {
        return (default_shape(), None);
    }
    let Some(coords) = parse_printable_area(&value) else {
        return (
            default_shape(),
            Some(fallback_warning(path, "unparseable point list")),
        );
    };
    if slicer_model_io::bed_extent_mm(&coords).is_none() {
        return (
            default_shape(),
            Some(fallback_warning(path, "not a usable plate polygon")),
        );
    }
    (coords, None)
}

#[cfg(test)]
mod printable_area_tests {
    // AC-9 (packet 09 step 10): `bed_warning` does not exist until step 11
    // extracts it from `warn_if_off_bed`, so this import is the sanctioned
    // add-then-fill compile-error RED for AC-9 only.
    use super::{bed_warning, parse_printable_area, read_bed_shape};

    #[test]
    fn interleaved_numbers_parse() {
        let value = serde_json::json!({ "printable_area": [0.0, 0.0, 250.0, 0.0, 250.0, 250.0, 0.0, 250.0] });
        assert_eq!(
            parse_printable_area(&value),
            Some(vec![0.0, 0.0, 250.0, 0.0, 250.0, 250.0, 0.0, 250.0])
        );
    }

    #[test]
    fn orca_point_strings_parse_to_the_same_area() {
        let value = serde_json::json!({ "printable_area": ["0x0", "250x0", "250x250", "0x250"] });
        assert_eq!(
            parse_printable_area(&value),
            Some(vec![0.0, 0.0, 250.0, 0.0, 250.0, 250.0, 0.0, 250.0])
        );
    }

    #[test]
    fn malformed_point_string_is_rejected() {
        let value = serde_json::json!({ "printable_area": ["0x0", "not-a-point"] });
        assert_eq!(parse_printable_area(&value), None);
    }

    /// A unit-cube `MeshIR` at the origin for the bed-warning tests: the
    /// plate classification must not depend on the model, so a minimal
    /// modelled mesh is enough.
    fn unit_cube_mesh() -> slicer_ir::MeshIR {
        slicer_ir::MeshIR {
            schema_version: slicer_ir::SemVer {
                major: 1,
                minor: 0,
                patch: 0,
            },
            objects: vec![slicer_ir::ObjectMesh {
                id: "unit-cube".to_string(),
                mesh: slicer_ir::IndexedTriangleSet {
                    vertices: vec![
                        slicer_ir::Point3 {
                            x: 0.0,
                            y: 0.0,
                            z: 0.0,
                        },
                        slicer_ir::Point3 {
                            x: 1.0,
                            y: 0.0,
                            z: 0.0,
                        },
                        slicer_ir::Point3 {
                            x: 0.0,
                            y: 1.0,
                            z: 0.0,
                        },
                        slicer_ir::Point3 {
                            x: 0.0,
                            y: 0.0,
                            z: 1.0,
                        },
                    ],
                    indices: vec![0, 1, 2, 3],
                },
                ..Default::default()
            }],
            build_volume: slicer_ir::BoundingBox3 {
                min: slicer_ir::Point3 {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                },
                max: slicer_ir::Point3 {
                    x: 1.0,
                    y: 1.0,
                    z: 1.0,
                },
            },
        }
    }

    /// AC-9 (packet 09, step 10): the CLI must warn when the plate is
    /// malformed instead of staying silent.
    ///
    /// RED (pre-fix, recorded in target/test-output.step10-ac9-red.log): this
    /// test does not compile against the pre-fix tree — `bed_warning` does
    /// not exist until step 11 extracts it from `warn_if_off_bed`, and
    /// `read_bed_shape` still returns `Vec<f64>` rather than
    /// `(Vec<f64>, Option<String>)`. That compile error is the sanctioned
    /// add-then-fill RED for AC-9 only; AC-8's RED is a real assertion
    /// failure in `slicer-model-io`'s `bed_placement_tdd.rs`.
    ///
    /// The assertions pin step 11's contract: `bed_warning` returns
    /// `Some(msg)` naming the defect variant and the number of coordinates
    /// supplied for a malformed plate, and `None` for a model that fits a
    /// well-formed plate; `read_bed_shape` returns the 250x250 default plus a
    /// warning naming `printable_area` and the fallback for a malformed
    /// authored area, and `(coords, None)` for a valid one.
    #[test]
    fn bed_warning_reports_a_malformed_plate() {
        let mesh = unit_cube_mesh();

        // A malformed plate (even length < 6 -> TooFewPoints): the warning
        // names the defect variant and the number of coordinates supplied.
        let malformed = vec![0.0, 0.0, 10.0, 0.0];
        let warning = bed_warning(&mesh, &malformed, false).expect("a malformed plate must warn");
        assert!(
            warning.contains("TooFewPoints"),
            "the warning must name the defect variant, got: {warning}"
        );
        assert!(
            warning.contains("4 coordinates"),
            "the warning must name the number of coordinates supplied, got: {warning}"
        );

        // A model that fits a well-formed plate: no warning.
        let plate = vec![0.0, 0.0, 250.0, 0.0, 250.0, 250.0, 0.0, 250.0];
        assert_eq!(
            bed_warning(&mesh, &plate, false),
            None,
            "a model that fits a well-formed plate must not warn"
        );

        // `read_bed_shape` returns `(Vec<f64>, Option<String>)`: a malformed
        // authored `printable_area` falls back to the 250x250 default with a
        // warning naming `printable_area` and the fallback.
        let dir = tempfile::tempdir().expect("tempdir");
        let bad_config = dir.path().join("bad.json");
        std::fs::write(
            &bad_config,
            r#"{ "printable_area": [0.0, 0.0, 10.0, 0.0] }"#,
        )
        .expect("write malformed config");
        let (shape, warning) = read_bed_shape(Some(bad_config.as_path()));
        assert_eq!(
            shape,
            slicer_ir::ResolvedConfig::default().printable_area,
            "a malformed authored printable_area must fall back to the default bed"
        );
        let warning = warning.expect("a malformed authored printable_area must warn");
        assert!(
            warning.contains("printable_area"),
            "the warning must name printable_area, got: {warning}"
        );
        assert!(
            warning.contains("250"),
            "the warning must name the 250x250 fallback, got: {warning}"
        );

        // A valid authored `printable_area` round-trips with no warning.
        let good_config = dir.path().join("good.json");
        let good_area = vec![0.0, 0.0, 250.0, 0.0, 250.0, 250.0, 0.0, 250.0];
        std::fs::write(
            &good_config,
            r#"{ "printable_area": [0.0, 0.0, 250.0, 0.0, 250.0, 250.0, 0.0, 250.0] }"#,
        )
        .expect("write valid config");
        let (shape, warning) = read_bed_shape(Some(good_config.as_path()));
        assert_eq!(shape, good_area, "a valid printable_area must round-trip");
        assert_eq!(warning, None, "a valid printable_area must not warn");
    }
}

// ---------------------------------------------------------------------------
// SCAD bed placement (inline, feature-gated)
// ---------------------------------------------------------------------------

/// Placement coverage for the production `place_model_on_bed` helper.
///
/// Each test builds its mesh through the real `load_scad_model` ingestion path,
/// then calls the production placement function directly. Every expected
/// coordinate is derived analytically from the unplaced AABB and the selected
/// bed centre, never from observed placed output, so a wrong translation cannot
/// ratify itself.
///
/// Vertices are `f32`, and every fixture coordinate and shift below is an exact
/// integer multiple of 1 mm, so `EPS_MM = 1e-3` absorbs `f32` round-off only.
#[cfg(all(test, feature = "scad"))]
mod scad_placement_tests {
    use std::path::{Path, PathBuf};

    use super::place_model_on_bed;

    /// Tolerance for placed coordinates: `f32` vertices with
    /// integer-millimetre fixtures and shifts.
    const EPS_MM: f32 = 1e-3;

    /// Two disjoint bodies, deliberately off-centre and below the plate.
    /// Unplaced AABB: `x[-30,-18] y[5,11] z[-4,4]`.
    const TWO_BODY: &str =
        "translate([-30,5,-4]) cube([4,6,8]);\ntranslate([-20,7,-2]) cube([2,2,4]);\n";

    fn write_fixture(dir: &Path, name: &str, text: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, text).expect("write fixture");
        path
    }

    /// The default `printable_area` as the resolved config exposes it, so the
    /// expected centre is derived rather than hardcoded.
    fn default_bed_shape() -> Vec<f64> {
        slicer_ir::ResolvedConfig::default().printable_area
    }

    /// Load a fixture through the production SCAD ingest path (`load_model`
    /// refuses implicit evaluation by design).
    fn load_scad(path: &Path) -> slicer_ir::MeshIR {
        slicer_model_io::load_scad_model(path, &slicer_model_io::ScadEvalOptions::default())
            .unwrap_or_else(|e| panic!("load_scad_model {}: {e}", path.display()))
            .mesh
    }

    fn aabb_of(vertices: impl Iterator<Item = (f32, f32, f32)>) -> ([f32; 3], [f32; 3]) {
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for (x, y, z) in vertices {
            min[0] = min[0].min(x);
            min[1] = min[1].min(y);
            min[2] = min[2].min(z);
            max[0] = max[0].max(x);
            max[1] = max[1].max(y);
            max[2] = max[2].max(z);
        }
        (min, max)
    }

    /// One vertex in world space, applying the object transform with the host's
    /// zero-matrix-is-identity convention.
    ///
    /// Placement folds its shift into `transform.matrix` (the loader assembles
    /// objects with a real identity matrix, and `place_bare_mesh_on_bed` only
    /// rewrites vertices for an all-zero matrix), so raw vertices are *not*
    /// where the placed geometry lives. Reading them directly would inspect the
    /// pre-placement coordinates and ratify a broken translation.
    fn world_vertex(object: &slicer_ir::ObjectMesh, vertex: &slicer_ir::Point3) -> (f32, f32, f32) {
        let m = &object.transform.matrix;
        if slicer_ir::Transform3d::is_all_zero_matrix(m) {
            return (vertex.x, vertex.y, vertex.z);
        }
        let (x, y, z) = (vertex.x as f64, vertex.y as f64, vertex.z as f64);
        (
            (m[0] * x + m[4] * y + m[8] * z + m[12]) as f32,
            (m[1] * x + m[5] * y + m[9] * z + m[13]) as f32,
            (m[2] * x + m[6] * y + m[10] * z + m[14]) as f32,
        )
    }

    /// World-space AABB of the vertices matching a geometric filter. Splitting
    /// the two cubes by their documented X gap avoids depending on triangle
    /// connectivity and cannot absorb a placement error.
    fn subset_aabb(
        mesh: &slicer_ir::MeshIR,
        keep: impl Fn(f32, f32, f32) -> bool,
    ) -> ([f32; 3], [f32; 3]) {
        aabb_of(
            mesh.objects
                .iter()
                .flat_map(|object| {
                    object
                        .mesh
                        .vertices
                        .iter()
                        .map(move |vertex| world_vertex(object, vertex))
                })
                .filter(|(x, y, z)| keep(*x, *y, *z)),
        )
    }

    fn mesh_aabb(mesh: &slicer_ir::MeshIR) -> ([f32; 3], [f32; 3]) {
        subset_aabb(mesh, |_, _, _| true)
    }

    fn assert_aabb(
        mesh: &slicer_ir::MeshIR,
        expected_min: [f32; 3],
        expected_max: [f32; 3],
        context: &str,
    ) {
        let (min, max) = mesh_aabb(mesh);
        for axis in 0..3 {
            assert!(
                (min[axis] - expected_min[axis]).abs() <= EPS_MM,
                "{context}: min[{axis}] expected {} got {} (tolerance {EPS_MM})",
                expected_min[axis],
                min[axis]
            );
            assert!(
                (max[axis] - expected_max[axis]).abs() <= EPS_MM,
                "{context}: max[{axis}] expected {} got {} (tolerance {EPS_MM})",
                expected_max[axis],
                max[axis]
            );
        }
    }

    fn assert_vertices_untouched(
        placed: &slicer_ir::MeshIR,
        original: &slicer_ir::MeshIR,
        context: &str,
    ) {
        assert_eq!(
            placed.objects.len(),
            original.objects.len(),
            "{context}: object count"
        );
        for (placed_object, original_object) in placed.objects.iter().zip(&original.objects) {
            assert_eq!(placed_object.id, original_object.id, "{context}: object id");
            assert_eq!(
                placed_object.mesh.vertices.len(),
                original_object.mesh.vertices.len(),
                "{context}: vertex count"
            );
            for (index, (placed_vertex, original_vertex)) in placed_object
                .mesh
                .vertices
                .iter()
                .zip(&original_object.mesh.vertices)
                .enumerate()
            {
                assert_eq!(
                    placed_vertex, original_vertex,
                    "{context}: vertex {index} must be untouched"
                );
            }
            assert_eq!(
                placed_object.mesh.indices, original_object.mesh.indices,
                "{context}: indices"
            );
            assert_eq!(
                placed_object.transform.matrix, original_object.transform.matrix,
                "{context}: transform"
            );
            assert_eq!(
                placed_object.world_z_extent, original_object.world_z_extent,
                "{context}: cached world Z extent"
            );
        }
        assert_eq!(
            placed.build_volume, original.build_volume,
            "{context}: build volume"
        );
    }

    #[test]
    fn scad_placement_centers_and_drops_to_bed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let scad = write_fixture(dir.path(), "two_body.scad", TWO_BODY);
        let unplaced = load_scad(&scad);

        // Fixture AABB, measured from the unplaced source coordinates.
        let (min, max) = mesh_aabb(&unplaced);
        assert_aabb(
            &unplaced,
            [-30.0, 5.0, -4.0],
            [-18.0, 11.0, 4.0],
            "unplaced two-body fixture",
        );

        // Analytic expectation: whole-model translation onto the bed centre,
        // dropped so `min_z` becomes 0.
        let center = slicer_model_io::bed_center_mm(&default_bed_shape())
            .expect("the default bed_shape describes a plate");
        assert!(
            (center.0 - 125.0).abs() <= EPS_MM && (center.1 - 125.0).abs() <= EPS_MM,
            "default bed centre must be (125, 125), got {center:?}"
        );
        let dx = center.0 - (min[0] + max[0]) / 2.0;
        let dy = center.1 - (min[1] + max[1]) / 2.0;
        let dz = -min[2];
        assert!(
            (dx - 149.0).abs() <= EPS_MM && (dy - 117.0).abs() <= EPS_MM,
            "expected dx=149 dy=117 from the unplaced AABB, got ({dx}, {dy})"
        );
        assert!((dz - 4.0).abs() <= EPS_MM, "expected dz=4, got {dz}");

        let original_id = unplaced.objects[0].id.clone();
        let placed = place_model_on_bed(unplaced, &scad, None);

        assert_eq!(
            placed.objects.len(),
            1,
            "SCAD ingestion fuses into a single object; placement must not split it"
        );
        assert_eq!(
            placed.objects[0].id, original_id,
            "bed placement must not re-identify the object"
        );
        assert_aabb(
            &placed,
            [min[0] + dx, min[1] + dy, min[2] + dz],
            [max[0] + dx, max[1] + dy, max[2] + dz],
            "placed two-body fixture (analytic)",
        );
        // The same expectation in absolute millimetres: x[119,131] y[122,128]
        // z[0,8].
        assert_aabb(
            &placed,
            [119.0, 122.0, 0.0],
            [131.0, 128.0, 8.0],
            "placed two-body fixture (absolute)",
        );

        let extent = placed.objects[0]
            .world_z_extent
            .expect("a placed solid keeps a world Z extent");
        assert!(
            (extent.0 - 0.0).abs() <= EPS_MM && (extent.1 - 8.0).abs() <= EPS_MM,
            "cached world_z_extent must follow placement: expected (0, 8), got {extent:?}"
        );
    }

    #[test]
    fn scad_placement_refreshes_build_volume_to_world_union() {
        let dir = tempfile::tempdir().expect("tempdir");
        let scad = write_fixture(dir.path(), "two_body.scad", TWO_BODY);
        let unplaced = load_scad(&scad);
        let unplaced_box = unplaced.build_volume;

        let placed = place_model_on_bed(unplaced, &scad, None);
        let (min, max) = mesh_aabb(&placed);
        let bv_min = [
            placed.build_volume.min.x,
            placed.build_volume.min.y,
            placed.build_volume.min.z,
        ];
        let bv_max = [
            placed.build_volume.max.x,
            placed.build_volume.max.y,
            placed.build_volume.max.z,
        ];

        for axis in 0..3 {
            assert!(
                (bv_min[axis] - min[axis]).abs() <= EPS_MM,
                "placed build_volume.min[{axis}] must follow the world geometry: expected {} got {}",
                min[axis],
                bv_min[axis]
            );
            assert!(
                (bv_max[axis] - max[axis]).abs() <= EPS_MM,
                "placed build_volume.max[{axis}] must follow the world geometry: expected {} got {}",
                max[axis],
                bv_max[axis]
            );
        }
        assert_ne!(
            placed.build_volume, unplaced_box,
            "the consumer path must refresh build_volume after placement, not keep the loaded box"
        );
    }

    #[test]
    fn scad_placement_preserves_disconnected_offsets() {
        let dir = tempfile::tempdir().expect("tempdir");
        let scad = write_fixture(dir.path(), "two_body.scad", TWO_BODY);
        let unplaced = load_scad(&scad);

        // The two cubes are disjoint. Split them at the midpoint of the X gap
        // (-26 .. -20) so each body's AABB is measured independently.
        let (a_min, a_max) = subset_aabb(&unplaced, |x, _, _| x < -25.0);
        let (b_min, b_max) = subset_aabb(&unplaced, |x, _, _| x >= -25.0);
        assert!(
            (a_min[0] - (-30.0)).abs() <= EPS_MM
                && (a_max[0] - (-26.0)).abs() <= EPS_MM
                && (a_min[1] - 5.0).abs() <= EPS_MM
                && (a_max[1] - 11.0).abs() <= EPS_MM
                && (a_min[2] - (-4.0)).abs() <= EPS_MM
                && (a_max[2] - 4.0).abs() <= EPS_MM,
            "first body pre-placement AABB must be x[-30,-26] y[5,11] z[-4,4], got {a_min:?}..{a_max:?}"
        );
        assert!(
            (b_min[0] - (-20.0)).abs() <= EPS_MM
                && (b_max[0] - (-18.0)).abs() <= EPS_MM
                && (b_min[1] - 7.0).abs() <= EPS_MM
                && (b_max[1] - 9.0).abs() <= EPS_MM
                && (b_min[2] - (-2.0)).abs() <= EPS_MM
                && (b_max[2] - 2.0).abs() <= EPS_MM,
            "second body pre-placement AABB must be x[-20,-18] y[7,9] z[-2,2], got {b_min:?}..{b_max:?}"
        );

        let center = slicer_model_io::bed_center_mm(&default_bed_shape())
            .expect("the default bed_shape describes a plate");
        let placed = place_model_on_bed(unplaced, &scad, None);

        // The whole model is one rigid translation, so the bodies stay on their
        // own sides of the X gap and can be re-split with the same filter.
        let (placed_a_min, placed_a_max) = subset_aabb(&placed, |x, _, _| x < 125.0);
        let (placed_b_min, placed_b_max) = subset_aabb(&placed, |x, _, _| x >= 125.0);

        // Both bodies must report the same delta. Per-body centring would move
        // them differently and fail here.
        let delta_a = [
            placed_a_min[0] - a_min[0],
            placed_a_min[1] - a_min[1],
            placed_a_min[2] - a_min[2],
        ];
        let delta_b = [
            placed_b_min[0] - b_min[0],
            placed_b_min[1] - b_min[1],
            placed_b_min[2] - b_min[2],
        ];
        for axis in 0..3 {
            assert!(
                (delta_a[axis] - delta_b[axis]).abs() <= EPS_MM,
                "both bodies must receive the same shift; axis {axis}: {delta_a:?} vs {delta_b:?}"
            );
        }

        // The inter-body offset vector is invariant under a rigid translation.
        for axis in 0..3 {
            assert!(
                ((placed_b_min[axis] - placed_a_min[axis]) - (b_min[axis] - a_min[axis])).abs()
                    <= EPS_MM,
                "inter-body offset min[{axis}] changed under placement"
            );
            assert!(
                ((placed_b_max[axis] - placed_a_max[axis]) - (b_max[axis] - a_max[axis])).abs()
                    <= EPS_MM,
                "inter-body offset max[{axis}] changed under placement"
            );
        }

        // Analytic absolute placement, from the same whole-model expectation as
        // the centring test: body A x[119,123] y[122,128] z[0,8], body B
        // x[129,131] y[124,126] z[2,6].
        let dx = center.0 - (-24.0);
        let dy = center.1 - 8.0;
        let dz = 4.0;
        assert!(
            (placed_a_min[0] - (a_min[0] + dx)).abs() <= EPS_MM
                && (placed_a_max[0] - (a_max[0] + dx)).abs() <= EPS_MM
                && (placed_b_min[0] - (b_min[0] + dx)).abs() <= EPS_MM
                && (placed_b_max[0] - (b_max[0] + dx)).abs() <= EPS_MM
                && (placed_a_min[1] - (a_min[1] + dy)).abs() <= EPS_MM
                && (placed_a_max[1] - (a_max[1] + dy)).abs() <= EPS_MM
                && (placed_a_min[2] - (a_min[2] + dz)).abs() <= EPS_MM
                && (placed_a_max[2] - (a_max[2] + dz)).abs() <= EPS_MM
                && (placed_b_min[2] - (b_min[2] + dz)).abs() <= EPS_MM
                && (placed_b_max[2] - (b_max[2] + dz)).abs() <= EPS_MM,
            "per-body placed AABBs must equal their pre-placement AABB plus ({dx}, {dy}, {dz}); \
             got A {placed_a_min:?}..{placed_a_max:?}, B {placed_b_min:?}..{placed_b_max:?}"
        );
    }

    #[test]
    fn scad_placement_uses_configured_bed_centre() {
        let dir = tempfile::tempdir().expect("tempdir");
        let scad = write_fixture(dir.path(), "two_body.scad", TWO_BODY);
        let config = write_fixture(
            dir.path(),
            "bed.json",
            r#"{"printable_area":[0,0,100,0,100,100,0,100]}"#,
        );
        let unplaced = load_scad(&scad);
        let (min, max) = mesh_aabb(&unplaced);

        let configured_bed_shape = [0.0, 0.0, 100.0, 0.0, 100.0, 100.0, 0.0, 100.0];
        let center = slicer_model_io::bed_center_mm(&configured_bed_shape)
            .expect("the configured bed_shape describes a plate");
        assert!(
            (center.0 - 50.0).abs() <= EPS_MM && (center.1 - 50.0).abs() <= EPS_MM,
            "configured bed centre must be (50, 50), got {center:?}"
        );
        let dx = center.0 - (min[0] + max[0]) / 2.0;
        let dy = center.1 - (min[1] + max[1]) / 2.0;
        let dz = -min[2];
        assert!(
            (dx - 74.0).abs() <= EPS_MM
                && (dy - 42.0).abs() <= EPS_MM
                && (dz - 4.0).abs() <= EPS_MM,
            "expected dx=74 dy=42 dz=4 from the unplaced AABB, got ({dx}, {dy}, {dz})"
        );

        let placed = place_model_on_bed(unplaced, &scad, Some(&config));
        // x[-30,-18]+74 = [44,56]; y[5,11]+42 = [47,53]; z[-4,4]+4 = [0,8].
        assert_aabb(
            &placed,
            [44.0, 47.0, 0.0],
            [56.0, 53.0, 8.0],
            "configured-bed placement",
        );
    }

    /// A minimal 3MF whose root model document carries `metadata`. Placement
    /// reads only that metadata; the mesh itself is passed in separately.
    fn write_3mf_marker(dir: &Path, name: &str, metadata: &str) -> PathBuf {
        use std::io::Write as _;
        let path = dir.join(name);
        let file = std::fs::File::create(&path).expect("create 3mf");
        let mut zip = zip::ZipWriter::new(file);
        zip.start_file("3D/3dmodel.model", zip::write::SimpleFileOptions::default())
            .expect("start model");
        write!(
            zip,
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>
<model unit=\"millimeter\">
             {metadata}
<resources/>
<build/>
</model>
"
        )
        .expect("write model");
        zip.finish().expect("finish 3mf");
        path
    }

    #[test]
    fn scad_placement_leaves_project_3mf_untouched() {
        let dir = tempfile::tempdir().expect("tempdir");
        let scad = write_fixture(dir.path(), "two_body.scad", TWO_BODY);
        let unplaced = load_scad(&scad);
        assert_aabb(
            &unplaced,
            [-30.0, 5.0, -4.0],
            [-18.0, 11.0, 4.0],
            "project 3MF input (deliberately off-centre and below Z=0)",
        );
        let project = write_3mf_marker(
            dir.path(),
            "project.3mf",
            r#"<metadata name="Application">OrcaSlicer-2.3.0</metadata>"#,
        );

        let placed = place_model_on_bed(unplaced.clone(), &project, None);
        assert_vertices_untouched(&placed, &unplaced, "project 3MF pass-through");
        assert_eq!(
            placed, unplaced,
            "a project 3MF keeps its authored placement"
        );
    }

    #[test]
    fn scad_placement_drops_non_project_3mf_in_z_only() {
        let dir = tempfile::tempdir().expect("tempdir");
        let scad = write_fixture(dir.path(), "two_body.scad", TWO_BODY);
        let unplaced = load_scad(&scad);
        let generic = write_3mf_marker(
            dir.path(),
            "generic.3mf",
            r#"<metadata name="Application">PrusaSlicer-2.7.1</metadata>"#,
        );

        let placed = place_model_on_bed(unplaced, &generic, None);
        // z[-4,4]+4 = [0,8]; XY keeps the authored x[-30,-18] y[5,11].
        assert_aabb(
            &placed,
            [-30.0, 5.0, 0.0],
            [-18.0, 11.0, 8.0],
            "non-project 3MF dropped onto the bed in Z only",
        );
    }

    #[test]
    fn scad_placement_skips_when_bed_shape_is_unusable() {
        let dir = tempfile::tempdir().expect("tempdir");
        let scad = write_fixture(dir.path(), "two_body.scad", TWO_BODY);
        let config = write_fixture(dir.path(), "empty_bed.json", r#"{"printable_area":[]}"#);
        let unplaced = load_scad(&scad);

        // `bed_center_mm` rejects a polygon with fewer than three points, so the
        // existing warning path returns the mesh in source coordinates.
        assert!(
            slicer_model_io::bed_center_mm(&[]).is_none(),
            "an empty bed_shape must not describe a plate"
        );

        let placed = place_model_on_bed(unplaced.clone(), &scad, Some(&config));
        assert_aabb(
            &placed,
            [-30.0, 5.0, -4.0],
            [-18.0, 11.0, 4.0],
            "unusable bed_shape keeps source coordinates",
        );
        assert_vertices_untouched(&placed, &unplaced, "unusable bed_shape");
        assert_eq!(
            placed, unplaced,
            "an unusable bed_shape must leave the mesh unchanged"
        );
    }
}

#[cfg(test)]
mod compat_profile_arg_tests {
    use super::{Cli, Cmd, CompatProfileArg};
    use clap::Parser;

    fn parse_profile(arguments: &[&str]) -> CompatProfileArg {
        let cli = Cli::try_parse_from(arguments).expect("slice arguments parse");
        match cli.cmd {
            Cmd::Slice { compat_profile, .. } => compat_profile,
            _ => panic!("expected slice command"),
        }
    }

    #[test]
    fn legacy_slice_defaults_to_orca() {
        assert!(matches!(
            parse_profile(&["pnp_cli", "slice", "--model", "model.stl"]),
            CompatProfileArg::Orca
        ));
    }

    #[test]
    fn slice_accepts_neutral_profile() {
        assert!(matches!(
            parse_profile(&[
                "pnp_cli",
                "slice",
                "--model",
                "model.stl",
                "--compat-profile",
                "neutral",
            ]),
            CompatProfileArg::Neutral
        ));
    }
}
