//! Integrated-module `slicer-frontend` backend for the in-memory transport.
//!
//! Unlike the native `pnp_cli` adapter this backend never touches the
//! filesystem or spawns external components: models arrive as bytes, config
//! values arrive in the request JSON, and every stage runs through the linked
//! integrated modules.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde_json::{json, Value};

use slicer_frontend::{
    DiagnosticsModule, DiagnosticsRequest, DiagnosticsResponse, FrontendBackend,
    FrontendDiagnostic, FrontendError, FrontendEvent, FrontendEventPayload, MeshRequest,
    MeshResponse, PluginPageDataRequest, PluginPageDataResponse, ReportRequest, ReportResponse,
    SliceRequest, SliceResponse, SupportPreviewRequest, SupportPreviewResponse, VisualDebugRequest,
    VisualDebugResponse,
};
use slicer_ir::resolved_config::{CLAIM_HOLDERS_CONFIG_KEY, DISABLED_MODULES_CONFIG_KEY};
use slicer_ir::{ConfigValue, MeshIR};
use slicer_model_io::{ImportNormalization, ModelFormat, ModelLoadOptions};
use slicer_runtime::{
    run_slice_with_export_options_and_emitter, SliceExportOptions, SliceRunError,
    SliceRunErrorKind, SliceRunOptions,
};
use slicer_scheduler::{DiagnosticLevel, LoadModulesReport};

use crate::emit::{progress_event_to_frontend, QueueEmitter};

/// Orca 3MF key/enum normalization supplied to the shared in-memory loader.
struct OrcaImportNormalization;

impl ImportNormalization for OrcaImportNormalization {
    fn normalize_key(&self, key: &str) -> String {
        slicer_gcode::compat::orca::normalize_import_key(key)
    }

    fn normalize_value(&self, key: &str, value: &str) -> String {
        slicer_gcode::compat::orca::normalize_import_value(key, value)
    }
}

/// `slicer-frontend` backend backed by linked integrated modules.
pub(crate) struct IntegratedBackend {
    report: LoadModulesReport,
}

impl IntegratedBackend {
    pub(crate) fn new(report: LoadModulesReport) -> Self {
        Self { report }
    }

    fn diagnostics_from_report(&self) -> DiagnosticsResponse {
        let stages: BTreeSet<&str> = self.report.modules.iter().map(|m| m.stage()).collect();
        let pass = !self
            .report
            .diagnostics
            .iter()
            .any(|d| matches!(d.level, DiagnosticLevel::Error));
        let modules = self
            .report
            .modules
            .iter()
            .map(|module| DiagnosticsModule {
                id: module.id().to_owned(),
                provenance: format!("{:?}", module.provenance()).to_lowercase(),
            })
            .collect();
        let diagnostics: Vec<FrontendDiagnostic> = self
            .report
            .diagnostics
            .iter()
            .map(|d| {
                let severity = match d.level {
                    DiagnosticLevel::Error => "error",
                    DiagnosticLevel::Warning => "warning",
                    DiagnosticLevel::Info => "info",
                };
                FrontendDiagnostic {
                    code: "module_diagnostic".to_owned(),
                    severity: severity.to_owned(),
                    message: d.message.clone(),
                    key: None,
                    field: Some(
                        d.field
                            .clone()
                            .unwrap_or_else(|| d.path.display().to_string()),
                    ),
                }
            })
            .collect();
        DiagnosticsResponse {
            pass,
            modules_loaded: self.report.modules.len(),
            stages: stages.len(),
            modules,
            diagnostics,
        }
    }

    fn slice_in_memory(
        &mut self,
        request: SliceRequest,
        events: &mut dyn FnMut(FrontendEvent),
        cancel: &Arc<AtomicBool>,
    ) -> Result<SliceResponse, FrontendError> {
        if cancel.load(Ordering::Relaxed) {
            return Err(FrontendError::cancelled());
        }
        if request.model.bytes.is_empty() {
            if request.model_path.is_some() {
                return Err(FrontendError::new(
                    "unsupported_operation",
                    "model_path requires filesystem access; pass model bytes in the request",
                ));
            }
            return Err(FrontendError::new(
                "invalid_request",
                "slice request carries no in-memory model bytes",
            ));
        }
        if request.config_path.is_some() {
            return Err(FrontendError::new(
                "unsupported_operation",
                "config_path requires filesystem access; pass config values in request.config",
            ));
        }
        if !request.module_dirs.is_empty() {
            return Err(FrontendError::new(
                "unsupported_operation",
                "external module directories are unavailable in pnp-wasm; only integrated modules are embedded",
            ));
        }

        let bytes = &request.model.bytes;
        let format_hint = request
            .model
            .format
            .clone()
            .map(|format| format.to_ascii_lowercase())
            .or_else(|| extension_of(request.model.label.as_deref()))
            .unwrap_or_else(|| "stl".to_owned());
        let load_label = format!("model.{format_hint}");
        let display_label = request
            .model
            .label
            .clone()
            .unwrap_or_else(|| load_label.clone());
        let format = slicer_model_io::detect_format(Path::new(&load_label)).map_err(|error| {
            FrontendError::new(
                "model_load",
                format!("failed to detect model format for '{display_label}': {error}"),
            )
        })?;

        let explicit_config = json_to_config_map(&request.config)?;
        let config_entries = collect_config_overrides(&request, &explicit_config)?;

        let is_3mf = format == ModelFormat::ThreeMf;
        let project_3mf = is_3mf && slicer_model_io::is_project_3mf_from_bytes(bytes);
        let mut mesh = load_mesh_bytes(bytes, &load_label, format, project_3mf, &display_label)?;
        place_mesh(&mut mesh, format, project_3mf, &request.config);

        let layer_ranges = if is_3mf {
            let raw = slicer_model_io::read_3mf_layer_config_ranges_from_bytes(bytes).map_err(
                |error| {
                    FrontendError::new(
                        "model_load",
                        format!("failed to read layer ranges from '{display_label}': {error}"),
                    )
                },
            )?;
            let object_ids: Vec<slicer_ir::ObjectId> = mesh
                .objects
                .iter()
                .map(|object| object.id.clone())
                .collect();
            slicer_model_io::map_layer_config_ranges(&raw, &object_ids)
                .map_err(|error| {
                    FrontendError::new(
                        "model_load",
                        format!("failed to map layer ranges from '{display_label}': {error}"),
                    )
                })?
                .into_iter()
                .map(|range| slicer_config::LayerRangeInput {
                    object_id: range.object_id,
                    source_index: range.source_index,
                    min_z: range.min_z,
                    max_z: range.max_z,
                    values: range.values,
                })
                .collect()
        } else {
            Vec::new()
        };

        let model_label = display_label;

        events(FrontendEvent::new(FrontendEventPayload::Progress {
            phase: "slicing".to_owned(),
            layer: None,
            total_layers: None,
            fraction: None,
            message: None,
        }));

        let queue = Arc::new(QueueEmitter::new());
        let opts = SliceRunOptions {
            mesh: Arc::new(mesh),
            model_label: model_label.clone(),
            config_path: None,
            output_path: None,
            module_dirs: Vec::new(),
            no_default_module_paths: true,
            no_integrated_modules: request.no_integrated_modules,
            thumbnail: None,
            report: None,
            report_verbose: false,
            instrument_stderr: false,
            profile: false,
            profile_verbose: false,
            progress_events: request.progress,
            cancel_flag: Some(Arc::clone(cancel)),
            config_overrides: config_entries,
            layer_ranges,
        };
        let outcome = run_slice_with_export_options_and_emitter(
            opts,
            SliceExportOptions {
                compat_profile: request.compat_profile,
                capture_preview: true,
            },
            Some(queue.clone()),
        )
        .map_err(|error| map_slice_error(error, cancel))?;

        for event in queue.drain() {
            if let Some(frontend_event) = progress_event_to_frontend(event) {
                events(frontend_event);
            }
        }

        let mut warnings: Vec<FrontendDiagnostic> = outcome
            .ingestion_warnings
            .iter()
            .map(|warning| FrontendDiagnostic::warning("ingestion_warning", format!("{warning:?}")))
            .collect();
        warnings.extend(
            outcome
                .module_diagnostics
                .iter()
                .filter(|diagnostic| diagnostic.level == DiagnosticLevel::Warning)
                .map(|diagnostic| {
                    let mut warning = FrontendDiagnostic::warning(
                        "module_lifecycle_warning",
                        diagnostic.message.clone(),
                    );
                    warning.field = diagnostic.field.clone();
                    warning
                }),
        );

        Ok(SliceResponse {
            gcode: outcome.gcode_text,
            layer_count: outcome.layer_count,
            wallclock_ms: outcome.wallclock_ms,
            warnings,
            preview_ir: outcome
                .preview_layers
                .map(|layers| slicer_frontend::PreviewIrDoc::from_layers(&layers))
                .unwrap_or_default(),
        })
    }
}

impl FrontendBackend for IntegratedBackend {
    fn slice(
        &mut self,
        request: SliceRequest,
        events: &mut dyn FnMut(FrontendEvent),
        cancel: &Arc<AtomicBool>,
    ) -> Result<SliceResponse, FrontendError> {
        self.slice_in_memory(request, events, cancel)
    }

    fn support_preview(
        &mut self,
        _request: SupportPreviewRequest,
        _events: &mut dyn FnMut(FrontendEvent),
        _cancel: &Arc<AtomicBool>,
    ) -> Result<SupportPreviewResponse, FrontendError> {
        Err(FrontendError::new(
            "unsupported_operation",
            "support-preview is not available in the in-memory pnp-wasm transport",
        ))
    }

    fn visual_debug(
        &mut self,
        _request: VisualDebugRequest,
        _events: &mut dyn FnMut(FrontendEvent),
        _cancel: &Arc<AtomicBool>,
    ) -> Result<VisualDebugResponse, FrontendError> {
        Err(FrontendError::new(
            "unsupported_operation",
            "visual-debug is not available in the in-memory pnp-wasm transport",
        ))
    }

    fn diagnostics(
        &mut self,
        _request: DiagnosticsRequest,
    ) -> Result<DiagnosticsResponse, FrontendError> {
        Ok(self.diagnostics_from_report())
    }

    fn report(&mut self, request: ReportRequest) -> Result<ReportResponse, FrontendError> {
        let diagnostics = self.diagnostics_from_report();
        let report = match request.format.as_str() {
            "html" => {
                let json = serde_json::to_string_pretty(&diagnostics)
                    .map_err(|error| FrontendError::new("serialization", error.to_string()))?;
                Value::String(format!("<pre>{json}</pre>"))
            }
            _ => serde_json::to_value(&diagnostics)
                .map_err(|error| FrontendError::new("serialization", error.to_string()))?,
        };
        Ok(ReportResponse { report })
    }

    fn plugin_page_data(
        &mut self,
        _request: PluginPageDataRequest,
    ) -> Result<PluginPageDataResponse, FrontendError> {
        Err(FrontendError::new(
            "unsupported_operation",
            "external plugin modules are unavailable in pnp-wasm",
        ))
    }

    fn mesh(&mut self, _request: MeshRequest) -> Result<MeshResponse, FrontendError> {
        Err(FrontendError::unsupported("mesh"))
    }

    #[cfg(feature = "scad")]
    fn scad(
        &mut self,
        request: slicer_frontend::ScadRequest,
    ) -> Result<slicer_frontend::ScadResponse, FrontendError> {
        scad_operation(request)
    }
}

fn extension_of(label: Option<&str>) -> Option<String> {
    label
        .and_then(|label| Path::new(label).extension().and_then(|ext| ext.to_str()))
        .map(|ext| ext.to_ascii_lowercase())
}

fn json_to_config_value(value: &Value) -> Option<ConfigValue> {
    match value {
        Value::Bool(flag) => Some(ConfigValue::Bool(*flag)),
        Value::Number(number) => {
            if let Some(integer) = number.as_i64() {
                Some(ConfigValue::Int(integer))
            } else {
                number.as_f64().map(ConfigValue::Float)
            }
        }
        Value::String(text) => Some(ConfigValue::String(text.clone())),
        Value::Array(items) => items
            .iter()
            .map(json_to_config_value)
            .collect::<Option<Vec<_>>>()
            .map(ConfigValue::List),
        Value::Null | Value::Object(_) => None,
    }
}

fn json_to_config_map(value: &Value) -> Result<HashMap<String, ConfigValue>, FrontendError> {
    let object = match value {
        Value::Null => return Ok(HashMap::new()),
        Value::Object(map) => map,
        _ => {
            return Err(FrontendError::new(
                "invalid_config",
                "config payload must be a JSON object",
            ))
        }
    };
    let mut out = HashMap::with_capacity(object.len());
    for (key, raw) in object {
        let converted = json_to_config_value(raw).ok_or_else(|| {
            FrontendError::new(
                "invalid_config",
                format!("config key '{key}' has an unsupported JSON value type"),
            )
        })?;
        out.insert(key.clone(), converted);
    }
    Ok(out)
}

fn parse_claim_holders(
    config: &Value,
    request_holders: &BTreeMap<String, String>,
) -> Result<Vec<String>, FrontendError> {
    let mut holders: BTreeMap<String, String> = BTreeMap::new();
    if let Some(existing) = config.get(CLAIM_HOLDERS_CONFIG_KEY) {
        match existing {
            Value::Array(entries) => {
                for entry in entries {
                    let text = entry.as_str().ok_or_else(|| {
                        FrontendError::new(
                            "invalid_config",
                            "pnp_claim_holders entries must be strings",
                        )
                    })?;
                    let (claim, holder) = text.split_once('=').ok_or_else(|| {
                        FrontendError::new(
                            "invalid_config",
                            format!("invalid pnp_claim_holders entry '{text}'"),
                        )
                    })?;
                    holders.insert(claim.to_owned(), holder.to_owned());
                }
            }
            Value::String(text) => {
                for entry in text.split(',') {
                    let (claim, holder) = entry.split_once('=').ok_or_else(|| {
                        FrontendError::new(
                            "invalid_config",
                            format!("invalid pnp_claim_holders entry '{entry}'"),
                        )
                    })?;
                    holders.insert(claim.to_owned(), holder.to_owned());
                }
            }
            Value::Object(entries) => {
                for (claim, holder) in entries {
                    let holder = holder.as_str().ok_or_else(|| {
                        FrontendError::new(
                            "invalid_config",
                            "pnp_claim_holders values must be module-id strings",
                        )
                    })?;
                    holders.insert(claim.clone(), holder.to_owned());
                }
            }
            _ => {
                return Err(FrontendError::new(
                    "invalid_config",
                    "pnp_claim_holders must be an object, string, or string array",
                ))
            }
        }
    }
    holders.extend(request_holders.clone());
    Ok(holders
        .into_iter()
        .map(|(claim, holder)| format!("{claim}={holder}"))
        .collect())
}

fn collect_config_overrides(
    request: &SliceRequest,
    explicit_config: &HashMap<String, ConfigValue>,
) -> Result<HashMap<String, ConfigValue>, FrontendError> {
    let mut config: HashMap<String, ConfigValue> = HashMap::new();
    let is_3mf = request
        .model
        .format
        .as_deref()
        .is_some_and(|format| format.eq_ignore_ascii_case("3mf"))
        || extension_of(request.model.label.as_deref()).as_deref() == Some("3mf");
    if is_3mf {
        let orca = OrcaImportNormalization;
        let noop = slicer_model_io::NoopImportNormalization;
        let project = slicer_model_io::is_project_3mf_from_bytes(&request.model.bytes);
        let normalizer: &dyn ImportNormalization =
            if project && slicer_model_io::is_orca_3mf_from_bytes(&request.model.bytes) {
                &orca
            } else {
                &noop
            };
        if let Some(settings) =
            slicer_model_io::read_3mf_project_settings_from_bytes_with_normalizer(
                &request.model.bytes,
                normalizer,
            )
        {
            for (key, value) in settings {
                if key == "thumbnail_path" {
                    continue;
                }
                config.insert(key, value);
            }
        }
        if let Some(plate_meta) =
            slicer_model_io::read_3mf_plate_metadata_from_bytes_with_normalizer(
                &request.model.bytes,
                normalizer,
            )
        {
            for (key, value) in plate_meta {
                if key == "thumbnail_path" {
                    continue;
                }
                config.insert(key, ConfigValue::String(value));
            }
        }
    }
    config.extend(explicit_config.clone());

    if !request.disabled_modules.is_empty() {
        config.insert(
            DISABLED_MODULES_CONFIG_KEY.to_owned(),
            ConfigValue::List(
                request
                    .disabled_modules
                    .iter()
                    .cloned()
                    .map(ConfigValue::String)
                    .collect(),
            ),
        );
    }
    let claim_holders = parse_claim_holders(&request.config, &request.claim_holders)?;
    if !claim_holders.is_empty() {
        config.insert(
            CLAIM_HOLDERS_CONFIG_KEY.to_owned(),
            ConfigValue::List(claim_holders.into_iter().map(ConfigValue::String).collect()),
        );
    }
    Ok(config)
}

fn load_mesh_bytes(
    bytes: &[u8],
    load_label: &str,
    format: ModelFormat,
    project_3mf: bool,
    display_label: &str,
) -> Result<MeshIR, FrontendError> {
    if format == ModelFormat::Scad {
        #[cfg(feature = "scad")]
        {
            return load_scad_slice_bytes(bytes, display_label);
        }
        #[cfg(not(feature = "scad"))]
        {
            return Err(FrontendError::new(
                "unsupported_operation",
                "SCAD slice input requires the `scad` feature",
            ));
        }
    }
    let orca = OrcaImportNormalization;
    let noop = slicer_model_io::NoopImportNormalization;
    let normalizer: &dyn ImportNormalization = if format == ModelFormat::ThreeMf
        && project_3mf
        && slicer_model_io::is_orca_3mf_from_bytes(bytes)
    {
        &orca
    } else {
        &noop
    };
    slicer_model_io::load_model_from_bytes_with_normalizer(
        bytes,
        load_label,
        &ModelLoadOptions::default(),
        normalizer,
    )
    .map_err(|error| {
        FrontendError::new(
            "model_load",
            format!("failed to load model {display_label}: {error}"),
        )
    })
}

#[cfg(feature = "scad")]
fn load_scad_slice_bytes(bytes: &[u8], display_label: &str) -> Result<MeshIR, FrontendError> {
    let text = std::str::from_utf8(bytes).map_err(|error| {
        FrontendError::new(
            "model_load",
            format!("SCAD source '{display_label}' is not valid UTF-8: {error}"),
        )
    })?;
    let source = slicer_model_io::ScadSource {
        label: display_label.to_owned(),
        text: text.to_owned(),
    };
    let output =
        slicer_model_io::evaluate_scad(&source, &slicer_model_io::ScadEvalOptions::default())
            .map_err(|error| FrontendError::new("model_load", error.message))?;
    match output.geometry {
        slicer_model_io::ScadGeometry::Mesh(its) => Ok(slicer_model_io::assemble_scad_mesh_ir(
            Path::new(display_label),
            its,
        )),
        slicer_model_io::ScadGeometry::Contours(_) => Err(FrontendError::new(
            "model_load",
            format!("SCAD_NEEDS_EXTRUSION: '{display_label}' evaluates to 2D geometry"),
        )),
        slicer_model_io::ScadGeometry::Empty => Err(FrontendError::new(
            "model_load",
            format!("SCAD_EMPTY_MODEL: '{display_label}' evaluated to no geometry"),
        )),
    }
}

fn bed_shape_from_config(config: &Value) -> Vec<f64> {
    let default_shape = || slicer_ir::ResolvedConfig::default().printable_area;
    let Some(area) = config
        .get("printable_area")
        .or_else(|| config.get("bed_shape"))
        .and_then(Value::as_array)
    else {
        return default_shape();
    };
    let mut out = Vec::with_capacity(area.len() * 2);
    for item in area {
        if let Some(number) = item.as_f64() {
            out.push(number);
        } else if let Some(text) = item.as_str() {
            let Some((x, y)) = slicer_ir::parse_orca_point_string(text) else {
                return default_shape();
            };
            out.push(x);
            out.push(y);
        } else {
            return default_shape();
        }
    }
    if slicer_model_io::bed_extent_mm(&out).is_none() {
        return default_shape();
    }
    out
}

fn place_mesh(mesh: &mut MeshIR, format: ModelFormat, project_3mf: bool, config: &Value) {
    match format {
        ModelFormat::ThreeMf => {
            if project_3mf {
                return;
            }
            let _ = slicer_model_io::ensure_objects_on_bed(mesh);
        }
        _ => {
            let bed_shape = bed_shape_from_config(config);
            let Some(center) = slicer_model_io::bed_center_mm(&bed_shape) else {
                return;
            };
            if slicer_model_io::place_bare_mesh_on_bed(mesh, center).is_some() {
                for object in &mut mesh.objects {
                    object.world_z_extent = slicer_model_io::loader::object_world_z_extent(object);
                }
            }
        }
    }
}

fn map_slice_error(error: SliceRunError, cancel: &AtomicBool) -> FrontendError {
    if cancel.load(Ordering::Relaxed) {
        return FrontendError::cancelled();
    }
    let lifecycle = error.kind() == SliceRunErrorKind::ModuleLifecycle;
    let details = error
        .details()
        .cloned()
        .unwrap_or_else(|| json!({ "kind": format!("{:?}", error.kind()) }));
    FrontendError::new(
        if lifecycle {
            "module_lifecycle_validation"
        } else {
            "slice_failed"
        },
        error.to_string(),
    )
    .with_details(details)
}

#[cfg(feature = "scad")]
fn map_scad_diagnostics(
    diagnostics: &[slicer_model_io::ScadDiagnostic],
) -> Vec<FrontendDiagnostic> {
    diagnostics
        .iter()
        .map(|diagnostic| {
            let severity = if matches!(
                diagnostic.class,
                slicer_model_io::ScadDiagnosticClass::Information
            ) {
                "info"
            } else {
                "warning"
            };
            FrontendDiagnostic {
                code: diagnostic.code.clone(),
                severity: severity.to_owned(),
                message: diagnostic.message.clone(),
                key: None,
                field: Some(format!("{:?}", diagnostic.stage).to_lowercase()),
            }
        })
        .collect()
}

#[cfg(feature = "scad")]
fn scad_operation(
    request: slicer_frontend::ScadRequest,
) -> Result<slicer_frontend::ScadResponse, FrontendError> {
    let source = slicer_model_io::ScadSource {
        label: "scad-input.scad".to_owned(),
        text: request.source.clone(),
    };
    match request.operation.as_str() {
        "inspect" => {
            let inspected = slicer_model_io::inspect_scad_parameters(
                &source,
                &slicer_model_io::ScadLimits::default(),
            )
            .map_err(|error| {
                FrontendError::new("scad_evaluation", error.message.clone()).with_details(json!({
                    "kind": error.kind.as_str(),
                    "parameter": error.parameter,
                    "diagnostics": map_scad_diagnostics(&error.diagnostics),
                }))
            })?;
            Ok(slicer_frontend::ScadResponse {
                mesh: slicer_frontend::ModelPayload::default(),
                diagnostics: map_scad_diagnostics(&inspected.diagnostics),
            })
        }
        "eval" => {
            let mut parameters = Vec::with_capacity(request.parameters.len());
            for raw in &request.parameters {
                let Some((name, expression)) = raw.split_once('=') else {
                    return Err(FrontendError::new(
                        "invalid_request",
                        format!("SCAD parameter '{raw}' is not NAME=EXPR"),
                    ));
                };
                if name.is_empty() || expression.is_empty() {
                    return Err(FrontendError::new(
                        "invalid_request",
                        format!("SCAD parameter '{raw}' requires a non-empty name and expression"),
                    ));
                }
                parameters.push(slicer_model_io::ScadParameter {
                    name: name.to_owned(),
                    expression: expression.to_owned(),
                });
            }
            if let Some(height) = request
                .extrude_height_mm
                .filter(|height| !height.is_finite() || *height <= 0.0)
            {
                return Err(FrontendError::new(
                    "invalid_request",
                    format!("extrude_height_mm must be finite and strictly positive, got {height}"),
                ));
            }
            let options = slicer_model_io::ScadEvalOptions {
                parameters,
                extrude_height_mm: request.extrude_height_mm,
                ..slicer_model_io::ScadEvalOptions::default()
            };
            let output = slicer_model_io::evaluate_scad(&source, &options).map_err(|error| {
                FrontendError::new("scad_evaluation", error.message.clone()).with_details(json!({
                    "kind": error.kind.as_str(),
                    "parameter": error.parameter,
                    "diagnostics": map_scad_diagnostics(&error.diagnostics),
                }))
            })?;
            let diagnostics = map_scad_diagnostics(&output.diagnostics);
            match output.geometry {
                slicer_model_io::ScadGeometry::Mesh(its) => {
                    let mesh = slicer_model_io::assemble_scad_mesh_ir(
                        Path::new("scad-output.3mf"),
                        its,
                    );
                    let mut bytes = Vec::new();
                    let mut cursor = std::io::Cursor::new(&mut bytes);
                    slicer_model_io::write_3mf(&mesh, &mut cursor).map_err(|error| {
                        FrontendError::new(
                            "serialization",
                            format!("failed to serialize SCAD mesh: {error}"),
                        )
                    })?;
                    Ok(slicer_frontend::ScadResponse {
                        mesh: slicer_frontend::ModelPayload {
                            bytes,
                            label: Some("scad-output.3mf".to_owned()),
                            format: Some("3mf".to_owned()),
                        },
                        diagnostics,
                    })
                }
                slicer_model_io::ScadGeometry::Contours(_) => Err(FrontendError::new(
                    "scad_needs_extrusion",
                    "SCAD_NEEDS_EXTRUSION: source evaluates to 2D geometry; supply extrude_height_mm",
                )),
                slicer_model_io::ScadGeometry::Empty => Err(FrontendError::new(
                    "scad_empty_model",
                    "SCAD_EMPTY_MODEL: source evaluated to no geometry",
                )),
            }
        }
        other => Err(FrontendError::new(
            "invalid_request",
            format!("unknown SCAD operation '{other}' (expected 'inspect' or 'eval')"),
        )),
    }
}
