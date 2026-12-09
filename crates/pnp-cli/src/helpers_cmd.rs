//! Implementation of the `repair`, `decimate`, and `import` subcommands.
//!
//! These wrap the library entry points in `slicer-helpers` with on-disk mesh
//! I/O, exit-code mapping, and optional JSON-Lines stats events on stderr per
//! `docs/13_slicer_helpers_crate.md` §Integration.

use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use slicer_helpers::{
    decimate, import_step_with_options, merge_step_meshes, repair, split_connected_components,
    DecimateConfigBuilder, DecimateError, RepairError, RepairWarning, StepImportError,
    StepImportOptions, StepWarning,
};
use slicer_ir::{BoundingBox3, MeshIR, ObjectConfig, ObjectMesh};

use slicer_model_io::{assemble_object, detect_format, load_model, ModelFormat};

#[cfg(feature = "scad")]
use slicer_model_io::ModelLoadError;

use pnp_cli::io::OutputFormat;

mod exit_codes {
    pub const SUCCESS: i32 = 0;
    pub const WARNINGS_OR_PARTIAL: i32 = 1;
    pub const UNREADABLE: i32 = 2;
    pub const EMPTY_OR_TRIVIAL: i32 = 3;
    pub const PARSE_ERROR: i32 = 4;
    /// Command-line usage error, matching clap's own exit status. Carries the
    /// same value as [`UNREADABLE`] but says *why*: the invocation was wrong,
    /// not the input file. Used for SCAD/STEP option conflicts.
    #[cfg(feature = "scad")]
    pub const USAGE: i32 = 2;
}

/// Command-local SCAD input options. Empty in feature-off builds, where the
/// flags do not exist.
#[derive(Debug, Default)]
pub struct ScadImportOptions {
    #[cfg(feature = "scad")]
    parameters: Vec<slicer_model_io::ScadParameter>,
    #[cfg(feature = "scad")]
    extrude_height_mm: Option<f64>,
}

#[cfg(feature = "scad")]
impl ScadImportOptions {
    /// Build from already-parsed command-line values.
    pub fn new(
        parameters: Vec<slicer_model_io::ScadParameter>,
        extrude_height_mm: Option<f64>,
    ) -> Self {
        Self {
            parameters,
            extrude_height_mm,
        }
    }

    /// True when neither SCAD flag was supplied.
    pub fn is_empty(&self) -> bool {
        self.parameters.is_empty() && self.extrude_height_mm.is_none()
    }

    /// Options for one evaluation; FRU over `ScadEvalOptions::default()` so the
    /// adapter's bounded limits are never replaced by "unlimited".
    pub fn eval_options(&self) -> slicer_model_io::ScadEvalOptions {
        slicer_model_io::ScadEvalOptions {
            parameters: self.parameters.clone(),
            extrude_height_mm: self.extrude_height_mm,
            ..slicer_model_io::ScadEvalOptions::default()
        }
    }
}

/// Run the `repair` subcommand. Returns the process exit code per
/// `docs/13_slicer_helpers_crate.md` §Repair exit-code table.
pub fn run_repair(input: &Path, output: &Path, format: Option<OutputFormat>, stats: bool) -> i32 {
    if !input.exists() {
        eprintln!("error: input file not found: {}", input.display());
        return exit_codes::UNREADABLE;
    }
    let resolved_format = match resolve_output_format(format, output, Some(input)) {
        Ok(f) => f,
        Err(msg) => {
            eprintln!("error: {msg}");
            return exit_codes::UNREADABLE;
        }
    };

    if stats {
        emit_event(json!({
            "event": "start",
            "operation": "repair",
            "input": input.display().to_string(),
            "output": output.display().to_string(),
        }));
    }

    let mesh = match load_model(input) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("error: failed to load input mesh: {e}");
            return exit_codes::UNREADABLE;
        }
    };

    let total_tris: usize = mesh.objects.iter().map(|o| o.mesh.indices.len() / 3).sum();
    if total_tris == 0 {
        eprintln!("error: input mesh has zero triangles");
        return exit_codes::EMPTY_OR_TRIVIAL;
    }

    let result = match repair(mesh) {
        Ok(r) => r,
        Err(RepairError::EmptyMesh) => {
            eprintln!("error: input mesh is empty");
            return exit_codes::EMPTY_OR_TRIVIAL;
        }
        Err(e) => {
            eprintln!("error: repair failed: {e}");
            return exit_codes::UNREADABLE;
        }
    };

    if stats {
        for w in &result.stats.warnings {
            emit_event(json!({
                "event": "warning",
                "operation": "repair",
                "kind": repair_warning_kind(w),
                "detail": repair_warning_detail(w),
            }));
        }
    }

    if let Err(e) = write_mesh(&result.mesh, output, resolved_format) {
        eprintln!("error: failed to write output mesh: {e}");
        return exit_codes::UNREADABLE;
    }

    if stats {
        let warning_kinds: Vec<&'static str> = result
            .stats
            .warnings
            .iter()
            .map(repair_warning_kind)
            .collect();
        emit_event(json!({
            "event": "done",
            "operation": "repair",
            "degenerate_removed": result.stats.degenerate_removed,
            "faces_reoriented": result.stats.faces_reoriented,
            "open_edges_closed": result.stats.open_edges_closed,
            "components": result.stats.components,
            "warnings": warning_kinds,
        }));
    }

    if result.stats.warnings.is_empty() {
        exit_codes::SUCCESS
    } else {
        exit_codes::WARNINGS_OR_PARTIAL
    }
}

/// Run the `decimate` subcommand. Returns the process exit code per
/// `docs/13_slicer_helpers_crate.md` §Decimate exit-code table.
pub fn run_decimate(
    input: &Path,
    output: &Path,
    target_count: Option<usize>,
    target_ratio: Option<f32>,
    max_error: f32,
    aggressive: bool,
    stats: bool,
) -> i32 {
    if !input.exists() {
        eprintln!("error: input file not found: {}", input.display());
        return exit_codes::UNREADABLE;
    }
    let resolved_format = match resolve_output_format(None, output, Some(input)) {
        Ok(f) => f,
        Err(msg) => {
            eprintln!("error: {msg}");
            return exit_codes::UNREADABLE;
        }
    };

    if stats {
        emit_event(json!({
            "event": "start",
            "operation": "decimate",
            "input": input.display().to_string(),
            "output": output.display().to_string(),
        }));
    }

    let mesh = match load_model(input) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("error: failed to load input mesh: {e}");
            return exit_codes::UNREADABLE;
        }
    };

    let total_tris: usize = mesh.objects.iter().map(|o| o.mesh.indices.len() / 3).sum();
    if total_tris == 0 {
        eprintln!("error: input mesh has zero triangles");
        return exit_codes::EMPTY_OR_TRIVIAL;
    }

    // Effective target — used both as exit-code-3 gate and for "target reached"
    // determination after decimate returns. clap's ArgGroup guarantees exactly
    // one of target_count/target_ratio is Some.
    let effective_target = if let Some(n) = target_count {
        if total_tris <= n {
            eprintln!("error: input has {total_tris} triangles, â‰¤ requested target {n}");
            return exit_codes::EMPTY_OR_TRIVIAL;
        }
        n
    } else {
        let ratio = target_ratio.expect("clap ArgGroup guarantees a target");
        ((total_tris as f32) * ratio).round().max(1.0) as usize
    };

    let mut builder = DecimateConfigBuilder::new()
        .max_error(max_error)
        .aggressive(aggressive);
    builder = if let Some(n) = target_count {
        builder.target_count(n)
    } else {
        builder.target_ratio(target_ratio.expect("clap ArgGroup guarantees a target"))
    };
    let config = match builder.build() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: invalid decimate configuration: {e}");
            return exit_codes::UNREADABLE;
        }
    };

    let result = match decimate(mesh, config) {
        Ok(r) => r,
        Err(DecimateError::EmptyMesh) => {
            eprintln!("error: input mesh is empty");
            return exit_codes::EMPTY_OR_TRIVIAL;
        }
        Err(e) => {
            eprintln!("error: decimate failed: {e}");
            return exit_codes::UNREADABLE;
        }
    };

    if let Err(e) = write_mesh(&result.mesh, output, resolved_format) {
        eprintln!("error: failed to write output mesh: {e}");
        return exit_codes::UNREADABLE;
    }

    let target_reached = result.final_triangle_count <= effective_target;

    if stats {
        emit_event(json!({
            "event": "done",
            "operation": "decimate",
            "original_triangle_count": result.original_triangle_count,
            "final_triangle_count": result.final_triangle_count,
            "achieved_error": result.achieved_error,
            "target_reached": target_reached,
        }));
    }

    if target_reached {
        exit_codes::SUCCESS
    } else {
        exit_codes::WARNINGS_OR_PARTIAL
    }
}

/// Run the `import` subcommand. Returns the process exit code per
/// `docs/13_slicer_helpers_crate.md` §Import exit-code table.
pub fn run_import(
    input: &Path,
    output: &Path,
    output_format: OutputFormat,
    merge_components: bool,
    no_repair: bool,
    stats: bool,
) -> i32 {
    if !input.exists() {
        eprintln!("error: input file not found: {}", input.display());
        return exit_codes::UNREADABLE;
    }

    if stats {
        emit_event(json!({
            "event": "start",
            "operation": "import",
            "input": input.display().to_string(),
            "output": output.display().to_string(),
        }));
    }

    let result = match import_step_with_options(
        input,
        StepImportOptions {
            skip_repair: no_repair,
        },
    ) {
        Ok(r) => r,
        Err(StepImportError::FileNotFound(_)) | Err(StepImportError::IoError(_)) => {
            eprintln!("error: input file not readable: {}", input.display());
            return exit_codes::UNREADABLE;
        }
        Err(StepImportError::NoGeometry) => {
            eprintln!("error: STEP file contains no recognisable geometry");
            return exit_codes::EMPTY_OR_TRIVIAL;
        }
        Err(StepImportError::ParseError(msg)) => {
            eprintln!("error: STEP parse error: {msg}");
            return exit_codes::PARSE_ERROR;
        }
    };

    let final_result = if merge_components {
        merge_step_meshes(result)
    } else {
        result
    };

    if final_result.meshes.is_empty() {
        eprintln!("error: STEP file produced zero meshes");
        return exit_codes::EMPTY_OR_TRIVIAL;
    }

    if stats {
        for w in &final_result.warnings {
            emit_event(json!({
                "event": "warning",
                "operation": "import",
                "kind": step_warning_kind(w),
                "detail": step_warning_detail(w),
            }));
        }
    }

    let mesh_count = final_result.meshes.len();
    // For 3MF output when not merging: combine all solids into one MeshIR
    // (N objects in a single file) rather than splitting into _0.3mf/_1.3mf.
    if output_format == OutputFormat::ThreeMf && !merge_components && mesh_count > 1 {
        let mut all_objects = Vec::new();
        for named in &final_result.meshes {
            all_objects.extend(named.mesh.objects.clone());
        }
        let combined_bbox =
            union_bounding_boxes(final_result.meshes.iter().map(|n| n.mesh.build_volume));
        let combined = MeshIR {
            objects: all_objects,
            build_volume: combined_bbox,
            ..Default::default()
        };
        if let Err(e) = write_mesh(&combined, output, output_format) {
            eprintln!("error: failed to write combined 3MF: {e}");
            return exit_codes::UNREADABLE;
        }
    } else if mesh_count == 1 {
        if let Err(e) = write_mesh(&final_result.meshes[0].mesh, output, output_format) {
            eprintln!("error: failed to write output mesh: {e}");
            return exit_codes::UNREADABLE;
        }
    } else {
        for (i, named) in final_result.meshes.iter().enumerate() {
            let path = derive_indexed_output(output, i);
            if let Err(e) = write_mesh(&named.mesh, &path, output_format) {
                eprintln!("error: failed to write output mesh {i}: {e}");
                return exit_codes::UNREADABLE;
            }
        }
    }

    if stats {
        let total_triangles: usize = final_result
            .meshes
            .iter()
            .flat_map(|n| n.mesh.objects.iter())
            .map(|o| o.mesh.indices.len() / 3)
            .sum();
        emit_event(json!({
            "event": "done",
            "operation": "import",
            "source_unit": format!("{:?}", final_result.source_unit),
            "mesh_count": mesh_count,
            "total_triangles": total_triangles,
            "warnings": final_result.warnings.len(),
        }));
    }

    if final_result.warnings.is_empty() {
        exit_codes::SUCCESS
    } else {
        exit_codes::WARNINGS_OR_PARTIAL
    }
}

/// Entry point for `mesh import`: routes a detected `.scad` input to the SCAD
/// branch and every other input to the unchanged STEP importer.
pub fn run_import_command(
    input: &Path,
    output: &Path,
    output_format: OutputFormat,
    merge_components: bool,
    no_repair: bool,
    stats: bool,
    #[cfg_attr(not(feature = "scad"), allow(unused_variables))] scad: ScadImportOptions,
) -> i32 {
    if matches!(detect_format(input), Ok(ModelFormat::Scad)) {
        // Feature-off builds must fail with the adapter's actionable
        // "SCAD support is disabled" diagnostic before any STEP path can run.
        // The STEP-only flags are deliberately not checked here: with no
        // evaluation support compiled in, `SCAD_SUPPORT_DISABLED` is the
        // actionable error, and the flags cannot change that outcome.
        #[cfg(feature = "scad")]
        {
            return run_scad_import(
                input,
                output,
                output_format,
                merge_components,
                no_repair,
                stats,
                &scad,
            );
        }
        #[cfg(not(feature = "scad"))]
        {
            return match load_model(input) {
                Err(e) => {
                    eprintln!("error: {e}");
                    exit_codes::PARSE_ERROR
                }
                Ok(_) => {
                    eprintln!("error: .scad input loaded without SCAD support");
                    exit_codes::PARSE_ERROR
                }
            };
        }
    }

    run_import(
        input,
        output,
        output_format,
        merge_components,
        no_repair,
        stats,
    )
}

/// SCAD branch of `mesh import`: evaluate one self-contained script explicitly,
/// write exactly the requested file in source coordinates, and emit accepted
/// information diagnostics plus the stats rows.
///
/// No repair, no connected-component splitting, no placement and no temp files:
/// the explicit loader already returns one fused object in source coordinates.
#[cfg(feature = "scad")]
fn run_scad_import(
    input: &Path,
    output: &Path,
    output_format: OutputFormat,
    merge_components: bool,
    no_repair: bool,
    stats: bool,
    scad: &ScadImportOptions,
) -> i32 {
    if !input.exists() {
        eprintln!("error: input file not found: {}", input.display());
        return exit_codes::UNREADABLE;
    }

    if merge_components {
        eprintln!(
            "error: SCAD_STEP_OPTION_CONFLICT: --merge-components is a STEP-only option; \
             SCAD import produces one fused object and never repairs"
        );
        return exit_codes::USAGE;
    }
    if no_repair {
        eprintln!(
            "error: SCAD_STEP_OPTION_CONFLICT: --no-repair is a STEP-only option; \
             SCAD import produces one fused object and never repairs"
        );
        return exit_codes::USAGE;
    }

    if stats {
        emit_event(json!({
            "event": "start",
            "operation": "import",
            "input": input.display().to_string(),
            "output": output.display().to_string(),
        }));
    }

    let loaded = match slicer_model_io::load_scad_model(input, &scad.eval_options()) {
        Ok(loaded) => loaded,
        Err(e @ ModelLoadError::ScadEmpty { .. }) => {
            eprintln!("error: {e}");
            return exit_codes::EMPTY_OR_TRIVIAL;
        }
        Err(e @ ModelLoadError::Io(_)) => {
            eprintln!("error: {e}");
            return exit_codes::UNREADABLE;
        }
        Err(e) => {
            eprintln!("error: {e}");
            return exit_codes::PARSE_ERROR;
        }
    };

    // Every accepted diagnostic is information (the adapter rejects partial,
    // degraded and unknown classes), so the stats kind is fixed.
    for diagnostic in &loaded.diagnostics {
        if stats {
            let stage = serde_json::to_value(diagnostic.stage).unwrap_or(Value::Null);
            emit_event(json!({
                "event": "diagnostic",
                "operation": "import",
                "kind": "scad_information",
                "code": &diagnostic.code,
                "message": &diagnostic.message,
                "source_label": &loaded.provenance.source_label,
                "stage": stage,
            }));
        } else {
            eprintln!("note: scad {}: {}", diagnostic.code, diagnostic.message);
        }
    }

    if let Err(e) = write_mesh(&loaded.mesh, output, output_format) {
        eprintln!("error: failed to write output mesh: {e}");
        return exit_codes::UNREADABLE;
    }

    if stats {
        let total_triangles: usize = loaded
            .mesh
            .objects
            .iter()
            .map(|object| object.mesh.indices.len() / 3)
            .sum();
        emit_event(json!({
            "event": "done",
            "operation": "import",
            "source_unit": "mm",
            "mesh_count": 1,
            "total_triangles": total_triangles,
            "warnings": 0,
        }));
    }

    exit_codes::SUCCESS
}

/// Run the `convert` subcommand. Returns the process exit code.
///
/// Rejects `.step`/`.stp` input before attempting any load (AC-N1).
/// Unless `--merge-components`, splits each object's mesh into connected
/// components, producing one `ObjectMesh` per component.
pub fn run_convert(
    input: &Path,
    output: &Path,
    format: Option<OutputFormat>,
    merge_components: bool,
    do_repair: bool,
) -> i32 {
    // AC-N1: reject STEP/STP before touching the file.
    let ext_lower = input
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase());
    if matches!(ext_lower.as_deref(), Some("step") | Some("stp")) {
        eprintln!(
            "error: STEP/STP files are not supported by `mesh convert`. Use `mesh import` instead."
        );
        return exit_codes::UNREADABLE;
    }

    let resolved_format = match resolve_output_format(format, output, Some(input)) {
        Ok(f) => f,
        Err(msg) => {
            eprintln!("error: {msg}");
            return exit_codes::UNREADABLE;
        }
    };

    let mut mesh = match load_model(input) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("error: failed to load input mesh: {e}");
            return exit_codes::UNREADABLE;
        }
    };

    let total_tris: usize = mesh.objects.iter().map(|o| o.mesh.indices.len() / 3).sum();
    if total_tris == 0 {
        eprintln!("error: input mesh has zero triangles");
        return exit_codes::EMPTY_OR_TRIVIAL;
    }

    // Optional repair pass.
    if do_repair {
        mesh = match repair(mesh) {
            Ok(r) => r.mesh,
            Err(RepairError::EmptyMesh) => {
                eprintln!("error: input mesh is empty after repair");
                return exit_codes::EMPTY_OR_TRIVIAL;
            }
            Err(e) => {
                eprintln!("error: repair failed: {e}");
                return exit_codes::UNREADABLE;
            }
        };
    }

    // Split or keep components.
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("object");

    let final_objects: Vec<ObjectMesh> = if merge_components {
        mesh.objects
    } else {
        // Split-to-objects re-assembly routes through the same `assemble_object`
        // seam as the loader (packet 75, Phase 4 / TASK-219). The single-component
        // case previously *reused* the parent's `world_z_extent`; routing through
        // the seam *recomputes* it from the (identical) component mesh — equivalent
        // under the identity transform convert uses (locked by a regression test).
        let mut out_objects: Vec<ObjectMesh> = Vec::new();
        for obj in &mesh.objects {
            let components = split_connected_components(&obj.mesh);
            if components.len() == 1 {
                out_objects.push(assemble_object(
                    stem.to_string(),
                    components.into_iter().next().unwrap(),
                    ObjectConfig {
                        data: std::collections::HashMap::new(),
                    },
                    Vec::new(),
                    None,
                ));
            } else {
                for (i, component) in components.into_iter().enumerate() {
                    out_objects.push(assemble_object(
                        format!("{stem}_{i}"),
                        component,
                        ObjectConfig {
                            data: std::collections::HashMap::new(),
                        },
                        Vec::new(),
                        None,
                    ));
                }
            }
        }
        out_objects
    };

    if final_objects.is_empty() {
        eprintln!("error: no objects after processing");
        return exit_codes::EMPTY_OR_TRIVIAL;
    }

    let build_volume = union_bounding_boxes(final_objects.iter().map(|o| {
        let mut min = slicer_ir::Point3 {
            x: f32::INFINITY,
            y: f32::INFINITY,
            z: f32::INFINITY,
        };
        let mut max = slicer_ir::Point3 {
            x: f32::NEG_INFINITY,
            y: f32::NEG_INFINITY,
            z: f32::NEG_INFINITY,
        };
        for v in &o.mesh.vertices {
            min.x = min.x.min(v.x);
            min.y = min.y.min(v.y);
            min.z = min.z.min(v.z);
            max.x = max.x.max(v.x);
            max.y = max.y.max(v.y);
            max.z = max.z.max(v.z);
        }
        BoundingBox3 { min, max }
    }));

    let output_mesh = MeshIR {
        objects: final_objects,
        build_volume,
        ..Default::default()
    };

    if let Err(e) = write_mesh(&output_mesh, output, resolved_format) {
        eprintln!("error: failed to write output mesh: {e}");
        return exit_codes::UNREADABLE;
    }

    exit_codes::SUCCESS
}

//â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€ helpers â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

/// Compute the union of multiple `BoundingBox3` values.
/// Falls back to a zero bbox if the iterator is empty.
fn union_bounding_boxes(bboxes: impl Iterator<Item = BoundingBox3>) -> BoundingBox3 {
    let mut result: Option<BoundingBox3> = None;
    for bb in bboxes {
        result = Some(match result {
            None => bb,
            Some(acc) => BoundingBox3 {
                min: slicer_ir::Point3 {
                    x: acc.min.x.min(bb.min.x),
                    y: acc.min.y.min(bb.min.y),
                    z: acc.min.z.min(bb.min.z),
                },
                max: slicer_ir::Point3 {
                    x: acc.max.x.max(bb.max.x),
                    y: acc.max.y.max(bb.max.y),
                    z: acc.max.z.max(bb.max.z),
                },
            },
        });
    }
    result.unwrap_or_default()
}

fn emit_event(value: Value) {
    let stderr = io::stderr();
    let mut lock = stderr.lock();
    let _ = writeln!(lock, "{value}");
}

fn repair_warning_kind(w: &RepairWarning) -> &'static str {
    match w {
        RepairWarning::LargeCapLoop { .. } => "large_cap_loop",
        RepairWarning::MultipleComponents { .. } => "multiple_components",
    }
}

fn repair_warning_detail(w: &RepairWarning) -> Value {
    match w {
        RepairWarning::LargeCapLoop { vertex_count } => json!({ "vertex_count": vertex_count }),
        RepairWarning::MultipleComponents { count } => json!({ "count": count }),
    }
}

fn step_warning_kind(w: &StepWarning) -> &'static str {
    match w {
        StepWarning::UnsupportedSchema { .. } => "unsupported_schema",
        StepWarning::UnknownUnit => "unknown_unit",
        StepWarning::RepairApplied { .. } => "repair_applied",
        StepWarning::MultipleComponents { .. } => "multiple_components",
    }
}

fn step_warning_detail(w: &StepWarning) -> Value {
    match w {
        StepWarning::UnsupportedSchema { schema } => json!({ "schema": schema }),
        StepWarning::UnknownUnit => Value::Null,
        StepWarning::RepairApplied {
            component_index,
            stats,
        } => json!({
            "component_index": component_index,
            "degenerate_removed": stats.degenerate_removed,
            "faces_reoriented": stats.faces_reoriented,
            "open_edges_closed": stats.open_edges_closed,
        }),
        StepWarning::MultipleComponents { count } => json!({ "count": count }),
    }
}

/// Resolve the output format using (in priority order):
/// 1. Explicit `--format` flag, if present.
/// 2. The output path's extension.
/// 3. The input path's extension (fallback when output has no extension).
fn resolve_output_format(
    explicit: Option<OutputFormat>,
    output: &Path,
    input: Option<&Path>,
) -> Result<OutputFormat, String> {
    if let Some(f) = explicit {
        return Ok(f);
    }
    if let Some(f) = format_from_extension(output) {
        return Ok(f);
    }
    if let Some(input) = input {
        if let Some(f) = format_from_extension(input) {
            return Ok(f);
        }
    }
    Err(format!(
        "could not determine output format for {} — pass --format <stl|obj|3mf>",
        output.display()
    ))
}

#[cfg_attr(not(feature = "scad"), allow(dead_code))]
pub(crate) fn format_from_extension(path: &Path) -> Option<OutputFormat> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase());
    match ext.as_deref() {
        Some("stl") => Some(OutputFormat::Stl),
        Some("obj") => Some(OutputFormat::Obj),
        Some("3mf") => Some(OutputFormat::ThreeMf),
        _ => None,
    }
}

/// `<stem>_<index>.<ext>` per `docs/13_slicer_helpers_crate.md` §Import multi-solid rule.
fn derive_indexed_output(base: &Path, index: usize) -> PathBuf {
    let ext = base.extension().and_then(|s| s.to_str());
    let stem = base.file_stem().and_then(|s| s.to_str()).unwrap_or("out");
    let new_name = match ext {
        Some(e) => format!("{stem}_{index}.{e}"),
        None => format!("{stem}_{index}"),
    };
    match base.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.join(new_name),
        _ => PathBuf::from(new_name),
    }
}

pub(crate) fn write_mesh(mesh: &MeshIR, path: &Path, format: OutputFormat) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    match format {
        OutputFormat::Stl => {
            let file = std::fs::File::create(path)?;
            let mut w = BufWriter::new(file);
            write_stl_binary(mesh, &mut w)
        }
        OutputFormat::Obj => {
            let file = std::fs::File::create(path)?;
            let mut w = BufWriter::new(file);
            slicer_model_io::write_obj(mesh, &mut w)
        }
        OutputFormat::ThreeMf => {
            let file = std::fs::File::create(path)?;
            slicer_model_io::write_3mf(mesh, file)
        }
    }
}

fn write_stl_binary(mesh: &MeshIR, w: &mut impl Write) -> io::Result<()> {
    let mut triangles: Vec<stl_io::Triangle> = Vec::new();
    for obj in &mesh.objects {
        let its = &obj.mesh;
        for t in 0..(its.indices.len() / 3) {
            let i0 = its.indices[t * 3] as usize;
            let i1 = its.indices[t * 3 + 1] as usize;
            let i2 = its.indices[t * 3 + 2] as usize;
            let v0 = &its.vertices[i0];
            let v1 = &its.vertices[i1];
            let v2 = &its.vertices[i2];

            let e1 = [v1.x - v0.x, v1.y - v0.y, v1.z - v0.z];
            let e2 = [v2.x - v0.x, v2.y - v0.y, v2.z - v0.z];
            let n = [
                e1[1] * e2[2] - e1[2] * e2[1],
                e1[2] * e2[0] - e1[0] * e2[2],
                e1[0] * e2[1] - e1[1] * e2[0],
            ];
            let mag = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            let normal = if mag > 0.0 {
                stl_io::Normal::new([n[0] / mag, n[1] / mag, n[2] / mag])
            } else {
                stl_io::Normal::new([0.0, 0.0, 1.0])
            };

            triangles.push(stl_io::Triangle {
                normal,
                vertices: [
                    stl_io::Vertex::new([v0.x, v0.y, v0.z]),
                    stl_io::Vertex::new([v1.x, v1.y, v1.z]),
                    stl_io::Vertex::new([v2.x, v2.y, v2.z]),
                ],
            });
        }
    }
    stl_io::write_stl(w, triangles.iter())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derive_indexed_output_cases() {
        let cases = [
            ("/tmp/foo/cube.stl", 3usize, "/tmp/foo/cube_3.stl"),
            ("cube", 0, "cube_0"),
        ];
        for (base, index, expected) in cases {
            assert_eq!(
                derive_indexed_output(Path::new(base), index),
                PathBuf::from(expected),
                "derive_indexed_output({base}, {index})"
            );
        }
    }

    #[test]
    fn format_from_extension_recognises_lowercase_and_uppercase() {
        assert_eq!(
            format_from_extension(Path::new("a.STL")),
            Some(OutputFormat::Stl)
        );
        assert_eq!(
            format_from_extension(Path::new("a.obj")),
            Some(OutputFormat::Obj)
        );
        assert_eq!(
            format_from_extension(Path::new("a.3mf")),
            Some(OutputFormat::ThreeMf)
        );
        assert_eq!(format_from_extension(Path::new("a.step")), None);
    }

    #[test]
    fn resolve_output_format_priority_ladder() {
        // Priority ladder: explicit --format, then output extension, then input
        // extension; the last rung proves both extension-less paths are an error.
        let cases: [(
            Option<OutputFormat>,
            &str,
            Option<&str>,
            Result<OutputFormat, &str>,
        ); 4] = [
            (
                Some(OutputFormat::Stl),
                "out.obj",
                Some("in.3mf"),
                Ok(OutputFormat::Stl),
            ),
            (None, "out.obj", Some("in.stl"), Ok(OutputFormat::Obj)),
            (None, "out_no_ext", Some("in.stl"), Ok(OutputFormat::Stl)),
            (
                None,
                "out_no_ext",
                Some("in_no_ext"),
                Err("could not determine output format for out_no_ext"),
            ),
        ];
        for (explicit, output, input, expected) in cases {
            let actual = resolve_output_format(explicit, Path::new(output), input.map(Path::new));
            match expected {
                Ok(format) => assert_eq!(
                    actual,
                    Ok(format),
                    "explicit={explicit:?} output={output} input={input:?}"
                ),
                Err(prefix) => {
                    let err = actual.expect_err(
                        "an output path and input path with no known extension must be rejected",
                    );
                    assert!(
                        err.starts_with(prefix),
                        "error for output={output} input={input:?} should start with {prefix:?}, got: {err}"
                    );
                    // Regression pin for the double-encoded UTF-8 that used to
                    // render the separator as `â€”`: the message is user-facing.
                    assert!(
                        err.contains('—') && !err.contains("â€”"),
                        "error text must carry a real em dash, got: {err}"
                    );
                }
            }
        }
    }
}
