//! `pnp_cli scad` subcommands (UpstreamSyncMap ticket 27, S3 & S4).
//!
//! Structured JSON-on-stdout verbs for GUI and MCP consumers:
//! - `pnp_cli scad inspect --input <path|-> [--label <name>]`
//! - `pnp_cli scad eval --input <path|-> --output <path> [--output-format stl|obj|3mf] [--label <name>] [--scad-param NAME=EXPR]... [--scad-extrude-height MM]`
//!
//! Both verbs exist in both feature-on (`scad`) and feature-off builds. On
//! stdout they emit **exactly one** JSON document with `schema_version: "1.0.0"`
//! on both success and failure, and never write non-JSON text to stdout.

use std::io::Write;
use std::path::Path;

use pnp_cli::io::OutputFormat;
use serde_json::{json, Value};

#[cfg(feature = "scad")]
use std::io::Read;
#[cfg(feature = "scad")]
use std::path::PathBuf;

/// Wire schema version for `pnp_cli scad inspect` and `pnp_cli scad eval`.
pub const SCAD_WIRE_SCHEMA_VERSION: &str = "1.0.0";

#[cfg(feature = "scad")]
const EXIT_SUCCESS: i32 = 0;
#[cfg(feature = "scad")]
const EXIT_CLI_OR_IO: i32 = 2;
#[cfg(feature = "scad")]
const EXIT_EMPTY_MODEL: i32 = 3;
const EXIT_SCAD_ERROR: i32 = 4;

fn emit_json(doc: &Value) -> bool {
    let serialized = match serde_json::to_string(doc) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: failed to serialize SCAD JSON response: {e}");
            return false;
        }
    };
    let mut stdout = std::io::stdout().lock();
    if let Err(e) = writeln!(stdout, "{serialized}") {
        eprintln!("error: failed to write SCAD JSON response to stdout: {e}");
        return false;
    }
    if let Err(e) = stdout.flush() {
        eprintln!("error: failed to flush SCAD JSON response to stdout: {e}");
        return false;
    }
    true
}

#[cfg(not(feature = "scad"))]
fn disabled_error_json() -> Value {
    json!({
        "code": "SCAD_SUPPORT_DISABLED",
        "kind": "backend_disabled",
        "parameter": Value::Null,
        "message": "SCAD_SUPPORT_DISABLED: this build was compiled without the `scad` feature, so OpenSCAD scripts cannot be inspected or evaluated."
    })
}

#[cfg(feature = "scad")]
enum SourceReadError {
    Io(String),
    TooLarge(String),
}

#[cfg(feature = "scad")]
fn resolve_source_label(input: &Path, explicit_label: Option<&str>) -> String {
    if let Some(label) = explicit_label {
        return label.to_owned();
    }
    if input == Path::new("-") {
        "<stdin>".to_string()
    } else {
        input.display().to_string()
    }
}

#[cfg(feature = "scad")]
fn read_scad_source(
    input: &Path,
    explicit_label: Option<&str>,
    max_source_bytes: usize,
) -> Result<slicer_model_io::ScadSource, SourceReadError> {
    let label = resolve_source_label(input, explicit_label);
    let mut bytes = Vec::new();
    let read = if input == Path::new("-") {
        std::io::stdin()
            .lock()
            .take((max_source_bytes + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|e| {
                SourceReadError::Io(format!("failed to read SCAD source from stdin: {e}"))
            })?
    } else {
        let file = std::fs::File::open(input).map_err(|e| {
            SourceReadError::Io(format!("failed to open input '{}': {e}", input.display()))
        })?;
        file.take((max_source_bytes + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|e| {
                SourceReadError::Io(format!("failed to read input '{}': {e}", input.display()))
            })?
    };

    if read > max_source_bytes {
        return Err(SourceReadError::TooLarge(format!(
            "source is at least {read} bytes, exceeding max_source_bytes ({max_source_bytes})"
        )));
    }

    let text = String::from_utf8(bytes).map_err(|e| {
        SourceReadError::Io(format!("SCAD source '{label}' is not valid UTF-8: {e}"))
    })?;

    Ok(slicer_model_io::ScadSource { label, text })
}

#[cfg(feature = "scad")]
fn scad_error_code(kind: slicer_model_io::ScadErrorKind) -> &'static str {
    match kind {
        slicer_model_io::ScadErrorKind::BackendDisabled => "SCAD_SUPPORT_DISABLED",
        _ => "SCAD_EVALUATION",
    }
}

#[cfg(feature = "scad")]
fn scad_error_json(err: &slicer_model_io::ScadError) -> Value {
    json!({
        "code": scad_error_code(err.kind),
        "kind": err.kind.as_str(),
        "parameter": err.parameter,
        "message": err.message,
    })
}

#[cfg(feature = "scad")]
fn format_name(format: OutputFormat) -> &'static str {
    match format {
        OutputFormat::Stl => "stl",
        OutputFormat::Obj => "obj",
        OutputFormat::ThreeMf => "3mf",
    }
}

#[cfg(feature = "scad")]
fn parse_eval_params(
    raw_params: &[String],
    extrude_height_mm: Option<f64>,
) -> Result<slicer_model_io::ScadEvalOptions, (&'static str, &'static str, String)> {
    let mut parameters = Vec::with_capacity(raw_params.len());
    for raw in raw_params {
        let Some((name, expression)) = raw.split_once('=') else {
            return Err((
                "SCAD_INVALID_PARAMETER_ARGUMENT",
                "invalid_parameter",
                format!(
                    "SCAD_INVALID_PARAMETER_ARGUMENT: '{raw}' is not NAME=EXPR; expected NAME=EXPR"
                ),
            ));
        };
        if name.is_empty() {
            return Err((
                "SCAD_INVALID_PARAMETER_ARGUMENT",
                "invalid_parameter",
                format!(
                    "SCAD_INVALID_PARAMETER_ARGUMENT: '{raw}' has an empty name; expected NAME=EXPR"
                ),
            ));
        }
        if expression.is_empty() {
            return Err((
                "SCAD_INVALID_PARAMETER_ARGUMENT",
                "invalid_parameter",
                format!(
                    "SCAD_INVALID_PARAMETER_ARGUMENT: '{raw}' has an empty expression; expected NAME=EXPR"
                ),
            ));
        }
        parameters.push(slicer_model_io::ScadParameter {
            name: name.to_owned(),
            expression: expression.to_owned(),
        });
    }

    if let Some(height) = extrude_height_mm {
        if !height.is_finite() || height <= 0.0 {
            return Err((
                "SCAD_INVALID_EXTRUSION_HEIGHT",
                "invalid_options",
                format!(
                    "SCAD_INVALID_EXTRUSION_HEIGHT: {height} is not a valid extrusion height; \
                     the height must be finite and strictly positive"
                ),
            ));
        }
    }

    Ok(slicer_model_io::ScadEvalOptions {
        parameters,
        extrude_height_mm,
        ..slicer_model_io::ScadEvalOptions::default()
    })
}

/// Write `mesh` into a sibling temporary file and atomically replace `output`
/// so a failed write never leaves a partial mesh behind.
#[cfg(feature = "scad")]
fn write_mesh_atomic(
    mesh: &slicer_ir::MeshIR,
    output: &Path,
    format: OutputFormat,
) -> std::io::Result<()> {
    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    let file_name = output
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("scad_out");
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_name = format!(".{file_name}.pnp_tmp_{pid}_{nanos}");
    let tmp_path: PathBuf = match output.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(tmp_name),
        _ => PathBuf::from(tmp_name),
    };

    if let Err(err) = crate::helpers_cmd::write_mesh(mesh, &tmp_path, format) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }

    // On Windows `std::fs::rename` fails when the destination exists; remove
    // the pre-existing target only after the new file is completely written.
    if output.exists() {
        if let Err(err) = std::fs::remove_file(output) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(err);
        }
    }
    if let Err(err) = std::fs::rename(&tmp_path, output) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

/// Execute `pnp_cli scad inspect`.
pub fn run_scad_inspect(
    #[cfg_attr(not(feature = "scad"), allow(unused_variables))] input: &Path,
    #[cfg_attr(not(feature = "scad"), allow(unused_variables))] label: Option<&str>,
) -> i32 {
    #[cfg(not(feature = "scad"))]
    {
        let doc = json!({
            "schema_version": SCAD_WIRE_SCHEMA_VERSION,
            "ok": false,
            "engine": Value::Null,
            "params": [],
            "diagnostics": [],
            "error": disabled_error_json(),
        });
        let _ = emit_json(&doc);
        EXIT_SCAD_ERROR
    }

    #[cfg(feature = "scad")]
    {
        let limits = slicer_model_io::ScadLimits::default();
        let source = match read_scad_source(input, label, limits.max_source_bytes) {
            Ok(source) => source,
            Err(SourceReadError::Io(message)) => {
                let doc = json!({
                    "schema_version": SCAD_WIRE_SCHEMA_VERSION,
                    "ok": false,
                    "engine": Value::Null,
                    "params": [],
                    "diagnostics": [],
                    "error": {
                        "code": "SCAD_IO_ERROR",
                        "kind": "io",
                        "parameter": Value::Null,
                        "message": message,
                    },
                });
                let _ = emit_json(&doc);
                return EXIT_CLI_OR_IO;
            }
            Err(SourceReadError::TooLarge(message)) => {
                let doc = json!({
                    "schema_version": SCAD_WIRE_SCHEMA_VERSION,
                    "ok": false,
                    "engine": Value::Null,
                    "params": [],
                    "diagnostics": [],
                    "error": {
                        "code": "SCAD_EVALUATION",
                        "kind": "complexity_limit",
                        "parameter": Value::Null,
                        "message": message,
                    },
                });
                let _ = emit_json(&doc);
                return EXIT_SCAD_ERROR;
            }
        };

        match slicer_model_io::inspect_scad_parameters(&source, &limits) {
            Ok(inspected) => {
                let doc = json!({
                    "schema_version": SCAD_WIRE_SCHEMA_VERSION,
                    "ok": true,
                    "engine": inspected.engine,
                    "params": inspected.params,
                    "diagnostics": inspected.diagnostics,
                    "error": Value::Null,
                });
                if emit_json(&doc) {
                    EXIT_SUCCESS
                } else {
                    EXIT_CLI_OR_IO
                }
            }
            Err(err) => {
                let doc = json!({
                    "schema_version": SCAD_WIRE_SCHEMA_VERSION,
                    "ok": false,
                    "engine": Value::Null,
                    "params": [],
                    "diagnostics": err.diagnostics,
                    "error": scad_error_json(&err),
                });
                let _ = emit_json(&doc);
                EXIT_SCAD_ERROR
            }
        }
    }
}

/// Execute `pnp_cli scad eval`.
#[allow(clippy::too_many_arguments)]
pub fn run_scad_eval(
    #[cfg_attr(not(feature = "scad"), allow(unused_variables))] input: &Path,
    #[cfg_attr(not(feature = "scad"), allow(unused_variables))] output: &Path,
    #[cfg_attr(not(feature = "scad"), allow(unused_variables))] output_format: Option<OutputFormat>,
    #[cfg_attr(not(feature = "scad"), allow(unused_variables))] label: Option<&str>,
    #[cfg_attr(not(feature = "scad"), allow(unused_variables))] raw_params: &[String],
    #[cfg_attr(not(feature = "scad"), allow(unused_variables))] extrude_height_mm: Option<f64>,
) -> i32 {
    #[cfg(not(feature = "scad"))]
    {
        let doc = json!({
            "schema_version": SCAD_WIRE_SCHEMA_VERSION,
            "ok": false,
            "output": Value::Null,
            "format": Value::Null,
            "mesh_count": 0,
            "total_vertices": 0,
            "total_triangles": 0,
            "provenance": Value::Null,
            "diagnostics": [],
            "error": disabled_error_json(),
        });
        let _ = emit_json(&doc);
        EXIT_SCAD_ERROR
    }

    #[cfg(feature = "scad")]
    {
        let eval_failure = |code: &str,
                            kind: &str,
                            parameter: Option<&str>,
                            message: &str,
                            diagnostics: &[slicer_model_io::ScadDiagnostic]|
         -> Value {
            json!({
                "schema_version": SCAD_WIRE_SCHEMA_VERSION,
                "ok": false,
                "output": Value::Null,
                "format": Value::Null,
                "mesh_count": 0,
                "total_vertices": 0,
                "total_triangles": 0,
                "provenance": Value::Null,
                "diagnostics": diagnostics,
                "error": {
                    "code": code,
                    "kind": kind,
                    "parameter": parameter,
                    "message": message,
                },
            })
        };

        let resolved_format = output_format
            .or_else(|| crate::helpers_cmd::format_from_extension(output))
            .unwrap_or(OutputFormat::Stl);

        let options = match parse_eval_params(raw_params, extrude_height_mm) {
            Ok(opts) => opts,
            Err((code, kind, message)) => {
                let _ = emit_json(&eval_failure(code, kind, None, &message, &[]));
                return EXIT_CLI_OR_IO;
            }
        };

        let source = match read_scad_source(input, label, options.limits.max_source_bytes) {
            Ok(source) => source,
            Err(SourceReadError::Io(message)) => {
                let _ = emit_json(&eval_failure("SCAD_IO_ERROR", "io", None, &message, &[]));
                return EXIT_CLI_OR_IO;
            }
            Err(SourceReadError::TooLarge(message)) => {
                let _ = emit_json(&eval_failure(
                    "SCAD_EVALUATION",
                    "complexity_limit",
                    None,
                    &message,
                    &[],
                ));
                return EXIT_SCAD_ERROR;
            }
        };

        let eval_out = match slicer_model_io::evaluate_scad(&source, &options) {
            Ok(out) => out,
            Err(err) => {
                let _ = emit_json(&eval_failure(
                    scad_error_code(err.kind),
                    err.kind.as_str(),
                    err.parameter.as_deref(),
                    &err.message,
                    &err.diagnostics,
                ));
                return EXIT_SCAD_ERROR;
            }
        };

        match eval_out.geometry {
            slicer_model_io::ScadGeometry::Contours(_) => {
                let message = format!(
                    "SCAD_NEEDS_EXTRUSION: '{}' evaluates to 2D geometry; supply \
                     --scad-extrude-height <MM> to extrude it explicitly.",
                    source.label
                );
                let _ = emit_json(&eval_failure(
                    "SCAD_NEEDS_EXTRUSION",
                    "needs_extrusion",
                    None,
                    &message,
                    &eval_out.diagnostics,
                ));
                EXIT_SCAD_ERROR
            }
            slicer_model_io::ScadGeometry::Empty => {
                let message = format!(
                    "SCAD_EMPTY_MODEL: '{}' evaluated to no geometry.",
                    source.label
                );
                let _ = emit_json(&eval_failure(
                    "SCAD_EMPTY_MODEL",
                    "empty_model",
                    None,
                    &message,
                    &eval_out.diagnostics,
                ));
                EXIT_EMPTY_MODEL
            }
            slicer_model_io::ScadGeometry::Mesh(its) => {
                let mesh = slicer_model_io::assemble_scad_mesh_ir(Path::new(&source.label), its);
                let mesh_count = mesh.objects.len();
                let total_vertices: usize =
                    mesh.objects.iter().map(|o| o.mesh.vertices.len()).sum();
                let total_triangles: usize =
                    mesh.objects.iter().map(|o| o.mesh.indices.len() / 3).sum();

                if let Err(err) = write_mesh_atomic(&mesh, output, resolved_format) {
                    let message =
                        format!("failed to write output mesh '{}': {err}", output.display());
                    let _ = emit_json(&eval_failure(
                        "SCAD_IO_ERROR",
                        "io",
                        None,
                        &message,
                        &eval_out.diagnostics,
                    ));
                    return EXIT_CLI_OR_IO;
                }

                let applied_params: Vec<Value> = eval_out
                    .provenance
                    .parameters
                    .iter()
                    .map(|p| json!({ "name": p.name, "expr": p.expression }))
                    .collect();

                let doc = json!({
                    "schema_version": SCAD_WIRE_SCHEMA_VERSION,
                    "ok": true,
                    "output": output.display().to_string(),
                    "format": format_name(resolved_format),
                    "mesh_count": mesh_count,
                    "total_vertices": total_vertices,
                    "total_triangles": total_triangles,
                    "provenance": {
                        "engine": "openrscad",
                        "revision": eval_out.provenance.engine.revision,
                        "patch_digest": eval_out.provenance.engine.patch_digest,
                        "backend": eval_out.provenance.engine.backend,
                        "source_label": eval_out.provenance.source_label,
                        "source_digest": eval_out.provenance.source_digest,
                        "applied_params": applied_params,
                        "extrude_height_mm": extrude_height_mm,
                    },
                    "diagnostics": eval_out.diagnostics,
                    "error": Value::Null,
                });

                if emit_json(&doc) {
                    EXIT_SUCCESS
                } else {
                    EXIT_CLI_OR_IO
                }
            }
        }
    }
}
