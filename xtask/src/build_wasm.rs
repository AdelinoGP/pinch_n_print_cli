//! `cargo xtask build-wasm` — build and package the `pnp-wasm` browser bundle.
//!
//! Default build: nightly `wasm32-unknown-unknown` with
//! `+atomics,+bulk-memory,+mutable-globals`, `-Z build-std=panic_abort,std`,
//! and the `threads` feature (`wasm-bindgen-rayon` `initThreadPool`), then
//! `wasm-bindgen --target web` into `target/pnp-wasm-pkg`.
//!
//! `--single-threaded` builds the same crate on stable without atomics or
//! `wasm-bindgen-rayon` (useful where nightly/rust-src is unavailable).

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// wasm-bindgen crate version pinned in `Cargo.lock`; the CLI must match it.
const WASM_BINDGEN_VERSION: &str = "0.2.117";

/// Parsed `build-wasm` command-line options.
#[derive(Debug, Clone, Default)]
pub struct BuildWasmOptions {
    /// Enable the optional `scad` feature.
    pub scad: bool,
    /// Build the debug profile instead of release.
    pub debug: bool,
    /// Build without atomics / `wasm-bindgen-rayon` on stable.
    pub single_threaded: bool,
    /// Skip the `wasm-bindgen` CLI packaging step (cargo build only).
    pub no_bindgen: bool,
    /// Override the output package directory (default `target/pnp-wasm-pkg`).
    pub out_dir: Option<PathBuf>,
}

/// Parse `build-wasm` arguments.
pub fn parse_args(args: &[String]) -> Result<BuildWasmOptions, String> {
    let mut options = BuildWasmOptions::default();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--scad" => options.scad = true,
            "--debug" => options.debug = true,
            "--single-threaded" => options.single_threaded = true,
            "--no-bindgen" => options.no_bindgen = true,
            "--out" => {
                let Some(value) = iter.next() else {
                    return Err("--out requires a directory path".to_owned());
                };
                options.out_dir = Some(PathBuf::from(value));
            }
            other => return Err(format!("unknown build-wasm argument '{other}'")),
        }
    }
    Ok(options)
}

fn run_tool(command: &mut Command, what: &str) -> Result<(), String> {
    let status = command
        .status()
        .map_err(|error| format!("failed to spawn {what}: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{what} failed with {status}"))
    }
}

fn tool_output(command: &mut Command) -> Option<String> {
    let output = command.output().ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn has_nightly_toolchain() -> bool {
    tool_output(Command::new("rustup").args(["toolchain", "list"])).is_some_and(|list| {
        list.lines().any(|line| {
            let name = line.split_whitespace().next().unwrap_or_default();
            name == "nightly" || name.starts_with("nightly-")
        })
    })
}

fn nightly_has_rust_src() -> bool {
    tool_output(Command::new("rustup").args([
        "component",
        "list",
        "--toolchain",
        "nightly",
        "--installed",
    ]))
    .is_some_and(|components| {
        components
            .lines()
            .any(|line| line.trim() == "rust-src" || line.trim_start().starts_with("rust-src-"))
    })
}

fn build_cargo_command(
    ws: &Path,
    target_dir: &Path,
    options: &BuildWasmOptions,
) -> Result<Command, String> {
    let profile_arg = if options.debug {
        "--debug"
    } else {
        "--release"
    };
    let mut features: Vec<&str> = Vec::new();
    if !options.single_threaded {
        features.push("threads");
    }
    if options.scad {
        features.push("scad");
    }
    let feature_list = features.join(",");

    let mut cmd = Command::new("cargo");
    cmd.current_dir(ws)
        .env("CARGO_TARGET_DIR", target_dir)
        .env("CARGO_INCREMENTAL", "0");

    if options.single_threaded {
        cmd.args([
            "build",
            "-p",
            "pnp-wasm",
            "--target",
            "wasm32-unknown-unknown",
            profile_arg,
        ]);
    } else {
        if !has_nightly_toolchain() {
            return Err(
                "the multi-threaded build needs a nightly toolchain with rust-src\n\
                 install with: rustup toolchain install nightly --component rust-src --target wasm32-unknown-unknown\n\
                 or pass --single-threaded for a stable non-atomics build"
                    .to_owned(),
            );
        }
        if !nightly_has_rust_src() {
            return Err(
                "nightly is installed but its `rust-src` component is missing\n\
                 install with: rustup component add rust-src --toolchain nightly"
                    .to_owned(),
            );
        }
        let rustflags = concat!(
            "--cfg getrandom_backend=\"wasm_js\" ",
            "-C target-feature=+atomics,+bulk-memory,+mutable-globals"
        );
        cmd.env("RUSTFLAGS", rustflags).args([
            "+nightly",
            "build",
            "-p",
            "pnp-wasm",
            "--target",
            "wasm32-unknown-unknown",
            profile_arg,
            "-Zbuild-std=panic_abort,std",
        ]);
    }
    if !feature_list.is_empty() {
        cmd.args(["--features", &feature_list]);
    }
    Ok(cmd)
}

fn wasm_artifact_path(target_dir: &Path, debug: bool) -> PathBuf {
    let profile = if debug { "debug" } else { "release" };
    target_dir
        .join("wasm32-unknown-unknown")
        .join(profile)
        .join("pnp_wasm.wasm")
}

fn find_wasm_bindgen() -> Option<PathBuf> {
    if let Some(explicit) = env::var_os("WASM_BINDGEN")
        .map(PathBuf::from)
        .filter(|path| path.is_file())
    {
        return Some(explicit);
    }
    let exe_name = if cfg!(windows) {
        "wasm-bindgen.exe"
    } else {
        "wasm-bindgen"
    };
    if let Some(path_var) = env::var_os("PATH") {
        for dir in env::split_paths(&path_var) {
            let candidate = dir.join(exe_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let cargo_home = env::var_os("CARGO_HOME").map(PathBuf::from).or_else(|| {
        env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
            .map(|home| PathBuf::from(home).join(".cargo"))
    });
    let candidate = cargo_home?.join("bin").join(exe_name);
    candidate.is_file().then_some(candidate)
}

fn check_wasm_bindgen_version(cli: &Path) -> Result<(), String> {
    let output = Command::new(cli)
        .arg("--version")
        .output()
        .map_err(|error| format!("failed to run {}: {error}", cli.display()))?;
    if !output.status.success() {
        return Err(format!(
            "{} --version failed with {}",
            cli.display(),
            output.status
        ));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    if text.contains(WASM_BINDGEN_VERSION) {
        Ok(())
    } else {
        Err(format!(
            "wasm-bindgen CLI version mismatch: need {WASM_BINDGEN_VERSION}, `{}` reported '{}'\n\
             install the matching version with: cargo install wasm-bindgen-cli --version {WASM_BINDGEN_VERSION} --locked",
            cli.display(),
            text.trim()
        ))
    }
}

fn run_wasm_bindgen(
    ws: &Path,
    wasm: &Path,
    out_dir: &Path,
    options: &BuildWasmOptions,
) -> Result<(), String> {
    let cli = find_wasm_bindgen().ok_or_else(|| {
        format!(
            "wasm-bindgen CLI not found on PATH or in CARGO_HOME/bin\n\
             install the matching version with: cargo install wasm-bindgen-cli --version {WASM_BINDGEN_VERSION} --locked"
        )
    })?;
    check_wasm_bindgen_version(&cli)?;
    fs::create_dir_all(out_dir)
        .map_err(|error| format!("failed to create {}: {error}", out_dir.display()))?;
    let mut cmd = Command::new(&cli);
    cmd.current_dir(ws)
        .arg("--target")
        .arg("web")
        .arg("--out-dir")
        .arg(out_dir)
        .arg("--out-name")
        .arg("pnp_wasm")
        .arg(wasm);
    run_tool(&mut cmd, "wasm-bindgen --target web")?;

    let threads = !options.single_threaded;
    let package_json = serde_json::json!({
        "name": "pnp-wasm",
        "version": "0.1.0",
        "description": "Pinch'n'Print integrated slicing engine (wasm32 transport over slicer-frontend)",
        "type": "module",
        "main": "pnp_wasm.js",
        "module": "pnp_wasm.js",
        "types": "pnp_wasm.d.ts",
        "sideEffects": ["./pnp_wasm.js", "./snippets/*"],
        "files": [
            "pnp_wasm.js",
            "pnp_wasm_bg.wasm",
            "pnp_wasm.d.ts",
            "snippets/",
            "README.md"
        ],
        "pnpWasm": {
            "threads": threads,
            "scad": options.scad,
            "target": "web"
        }
    });
    let package_json_text = serde_json::to_string_pretty(&package_json)
        .map_err(|error| format!("failed to serialize package.json: {error}"))?;
    fs::write(out_dir.join("package.json"), package_json_text)
        .map_err(|error| format!("failed to write package.json: {error}"))?;
    let readme = format!(
        "# pnp-wasm\n\n\
         Built by `cargo xtask build-wasm` (threads={threads}, scad={scad}).\n\n\
         ```js\n\
         import init, {{ PnpWasm, initThreadPool }} from './pnp_wasm.js';\n\
         await init();\n\
         {threads_init}\
         const bytes = Uint8Array.from(atob(base64Stl), (c) => c.charCodeAt(0));\n\
         const model = {{ bytes: base64Stl, format: 'stl', label: 'model.stl' }};\n\
         const engine = new PnpWasm();\n\
         const response = JSON.parse(\n\
           engine.slice(\n\
             JSON.stringify({{ model, config: {{ layer_height: 0.2 }} }}),\n\
             (eventJson) => console.log(eventJson),\n\
           ),\n\
         );\n\
         ```\n\n\
         Note: `model.bytes` is base64 text; `SliceRequest` JSON requests carry\n\
         base64-encoded model payloads. `handleJson` accepts a full\n\
         `slicer-frontend` RPC envelope (`rpc_version`, `op`, ...).\n\n\
         For the multi-threaded build the page must be cross-origin isolated\n\
         (COOP/COEP) so `SharedArrayBuffer` is available, and\n\
         `initThreadPool(navigator.hardwareConcurrency)` must be awaited before the\n\
         first slice.\n",
        threads = threads,
        scad = options.scad,
        threads_init = if threads {
            "await initThreadPool(navigator.hardwareConcurrency);\n"
        } else {
            ""
        }
    );
    fs::write(out_dir.join("README.md"), readme)
        .map_err(|error| format!("failed to write README.md: {error}"))?;
    Ok(())
}

/// Run the `build-wasm` command and return its process exit code.
pub fn build_wasm_command(ws: &Path, options: &BuildWasmOptions) -> u8 {
    let target_dir = ws.join("target").join("wasm-bindgen-target");
    let mut cargo = match build_cargo_command(ws, &target_dir, options) {
        Ok(cmd) => cmd,
        Err(message) => {
            eprintln!("xtask: build-wasm: {message}");
            return 1;
        }
    };
    let profile = if options.debug { "debug" } else { "release" };
    let mode = if options.single_threaded {
        "single-threaded"
    } else {
        "multi-threaded"
    };
    println!("xtask: build-wasm: cargo build ({mode}, {profile})");
    if let Err(message) = run_tool(&mut cargo, "cargo build -p pnp-wasm") {
        eprintln!("xtask: build-wasm: {message}");
        return 1;
    }
    let wasm = wasm_artifact_path(&target_dir, options.debug);
    if !wasm.is_file() {
        eprintln!(
            "xtask: build-wasm: expected wasm artifact missing at {}",
            wasm.display()
        );
        return 1;
    }
    if options.no_bindgen {
        println!("xtask: build-wasm: wrote {}", wasm.display());
        return 0;
    }
    let out_dir = options
        .out_dir
        .clone()
        .unwrap_or_else(|| ws.join("target").join("pnp-wasm-pkg"));
    if let Err(message) = run_wasm_bindgen(ws, &wasm, &out_dir, options) {
        eprintln!("xtask: build-wasm: {message}");
        return 1;
    }
    println!(
        "xtask: build-wasm: packaged {} (threads={}, scad={})",
        out_dir.display(),
        !options.single_threaded,
        options.scad
    );
    println!("  wasm: {}", out_dir.join("pnp_wasm_bg.wasm").display());
    println!("  js:   {}", out_dir.join("pnp_wasm.js").display());
    println!("  ts:   {}", out_dir.join("pnp_wasm.d.ts").display());
    0
}
