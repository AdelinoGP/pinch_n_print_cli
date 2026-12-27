//! Thin `pnp_cli` transport adapter over `slicer-frontend`.
//!
//! `pnp_cli module config-schema` and `pnp_cli frontend-rpc` both build a
//! [`FrontendSession`] from the loaded module set and route requests through
//! the shared `slicer-frontend` contract. The adapter owns filesystem access
//! (`--module-dir`, temp files for in-memory model/config payloads) and
//! process-level concerns; the session core stays pure.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use slicer_config::{assemble_registry, ConfigSchemaRegistry, HostChannels, ModuleDeclaration};
use slicer_frontend::{
    DiagnosticsModule, DiagnosticsRequest, DiagnosticsResponse, FrontendBackend,
    FrontendDiagnostic, FrontendError, FrontendEvent, FrontendResponse, FrontendSession,
    MeshRequest, MeshResponse, PluginPageDataRequest, PluginPageDataResponse, ReportRequest,
    ReportResponse, SliceRequest, SliceResponse, SupportPreviewRequest, SupportPreviewResponse,
    VisualDebugRequest, VisualDebugResponse,
};
use slicer_scheduler::{
    assemble_search_roots, build_config_schema_doc, load_modules_from_roots_with_integrated,
    ConfigSchemaCapabilities, DiagnosticLevel, IntegratedModuleRegistration, LoadModulesReport,
};

/// Module discovery options forwarded from the CLI.
#[derive(Debug, Clone, Default)]
pub struct CliModuleOptions {
    /// Additional module search directories.
    pub module_dirs: Vec<PathBuf>,
    /// Disable platform default module search paths.
    pub no_default_module_paths: bool,
    /// Disable the integrated-module tier.
    pub no_integrated_modules: bool,
}

impl CliModuleOptions {
    /// Build options from CLI flags.
    pub fn new(
        module_dirs: Vec<PathBuf>,
        no_default_module_paths: bool,
        no_integrated_modules: bool,
    ) -> Self {
        Self {
            module_dirs,
            no_default_module_paths,
            no_integrated_modules,
        }
    }
}

/// Integrated module registrations honoring `--no-integrated-modules`.
pub fn integrated_registrations(no_integrated_modules: bool) -> Vec<IntegratedModuleRegistration> {
    if no_integrated_modules {
        Vec::new()
    } else {
        slicer_integrated_modules::integrated_registrations()
    }
}

/// Load the module set selected by `options`.
pub fn load_modules(options: &CliModuleOptions) -> Result<LoadModulesReport, FrontendError> {
    let search_roots = assemble_search_roots(&options.module_dirs, options.no_default_module_paths);
    load_modules_from_roots_with_integrated(
        &search_roots,
        &integrated_registrations(options.no_integrated_modules),
    )
    .map_err(|error| {
        FrontendError::new(
            "module_loading",
            format!(
                "failed to load modules from {}: {}",
                error.path.display(),
                error.message
            ),
        )
    })
}

/// Assemble the reconciled config registry from loaded modules.
pub fn build_registry(
    modules: &[slicer_scheduler::LoadedModule],
) -> Result<ConfigSchemaRegistry, FrontendError> {
    let declarations: Vec<ModuleDeclaration> = modules
        .iter()
        .map(|module| ModuleDeclaration {
            module_id: module.id().to_owned(),
            schema: module.config_schema().clone(),
            claim_exclusive_group: None,
        })
        .collect();
    let host = HostChannels::from_live();
    assemble_registry(&declarations, &host)
        .map(|outcome| outcome.registry)
        .map_err(|error| FrontendError::new("registry_assembly", error.to_string()))
}

/// Build a `slicer-frontend` session for the selected module set.
pub fn build_session(options: &CliModuleOptions) -> Result<FrontendSession, FrontendError> {
    let report = load_modules(options)?;
    let doc = build_config_schema_doc(
        &report.modules,
        ConfigSchemaCapabilities {
            scad: cfg!(feature = "scad"),
        },
    );
    let registry = build_registry(&report.modules)?;
    let backend = CliFrontendBackend {
        options: options.clone(),
        report,
    };
    Ok(FrontendSession::new(doc)
        .with_registry(registry)
        .with_backend(Box::new(backend)))
}

/// Handle one raw JSON request using a fresh session for `options`.
///
/// Events are written to stderr as JSON lines; stdout is reserved for the
/// single `FrontendResponse` JSON document.
pub fn handle_frontend_request(
    options: &CliModuleOptions,
    request_json: &[u8],
) -> FrontendResponse {
    let mut session = match build_session(options) {
        Ok(session) => session,
        Err(error) => return FrontendResponse::failure(None, &error),
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let mut sink = |event: FrontendEvent| {
        if let Ok(line) = serde_json::to_string(&event) {
            eprintln!("{line}");
        }
    };
    session.handle_json(request_json, &mut sink, &cancel)
}

/// Run `pnp_cli module config-schema` through the frontend session.
pub fn config_schema_json(options: &CliModuleOptions) -> Result<serde_json::Value, FrontendError> {
    let mut session = build_session(options)?;
    let cancel = Arc::new(AtomicBool::new(false));
    let mut sink = |_event: FrontendEvent| {};
    session.execute(
        slicer_frontend::FrontendOperation::ConfigSchema,
        &mut sink,
        &cancel,
    )
}

struct CliFrontendBackend {
    options: CliModuleOptions,
    report: LoadModulesReport,
}

/// Pure Orca 3MF key/enum normalization supplied to the shared importer.
struct OrcaImportNormalization;

impl slicer_model_io::ImportNormalization for OrcaImportNormalization {
    fn normalize_key(&self, key: &str) -> String {
        slicer_gcode::compat::orca::normalize_import_key(key)
    }

    fn normalize_value(&self, key: &str, value: &str) -> String {
        slicer_gcode::compat::orca::normalize_import_value(key, value)
    }
}

impl CliFrontendBackend {
    fn diagnostics_from_report(&self, request: &DiagnosticsRequest) -> DiagnosticsResponse {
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
        let mut diagnostics: Vec<FrontendDiagnostic> = self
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
        if request.no_integrated_modules != self.options.no_integrated_modules {
            diagnostics.push(FrontendDiagnostic::warning(
                "options_ignored",
                "diagnostics ran against the session's module set; per-request module flags are ignored",
            ));
        }
        DiagnosticsResponse {
            pass,
            modules_loaded: self.report.modules.len(),
            stages: stages.len(),
            modules,
            diagnostics,
        }
    }

    fn effective_module_dirs(&self, request_dirs: &[String]) -> Vec<PathBuf> {
        if request_dirs.is_empty() {
            self.options.module_dirs.clone()
        } else {
            request_dirs.iter().map(PathBuf::from).collect()
        }
    }
}

impl FrontendBackend for CliFrontendBackend {
    fn slice(
        &mut self,
        request: SliceRequest,
        events: &mut dyn FnMut(FrontendEvent),
        cancel: &Arc<AtomicBool>,
    ) -> Result<SliceResponse, FrontendError> {
        use slicer_frontend::FrontendEventPayload;
        let temp = tempfile::tempdir()
            .map_err(|error| FrontendError::new("io", format!("tempdir failed: {error}")))?;
        let model_path = write_model_path(&temp, &request.model, request.model_path.as_deref())?;
        let config_path = write_slice_config_path(&temp, &request)?;

        let format = slicer_model_io::detect_format(&model_path).ok();
        let loaded_3mf_from_bytes = format == Some(slicer_model_io::ModelFormat::ThreeMf)
            && !request.model.bytes.is_empty();
        let project_3mf = if loaded_3mf_from_bytes {
            slicer_model_io::is_project_3mf_from_bytes(&request.model.bytes)
        } else {
            format == Some(slicer_model_io::ModelFormat::ThreeMf)
                && slicer_model_io::is_project_3mf(&model_path)
        };
        let orca_3mf = project_3mf
            && if loaded_3mf_from_bytes {
                slicer_model_io::is_orca_3mf_from_bytes(&request.model.bytes)
            } else {
                slicer_model_io::is_orca_3mf(&model_path)
            };
        let model_label = request
            .model
            .label
            .clone()
            .or_else(|| request.model_path.clone())
            .unwrap_or_else(|| {
                if format == Some(slicer_model_io::ModelFormat::ThreeMf) {
                    "rpc-model.3mf".to_owned()
                } else {
                    "rpc-model".to_owned()
                }
            });
        let mut mesh = if loaded_3mf_from_bytes {
            let orca = OrcaImportNormalization;
            let noop = slicer_model_io::NoopImportNormalization;
            let normalizer: &dyn slicer_model_io::ImportNormalization =
                if orca_3mf { &orca } else { &noop };
            slicer_model_io::load_3mf_from_bytes_with_normalizer(
                &request.model.bytes,
                &model_label,
                &slicer_model_io::ModelLoadOptions::default(),
                normalizer,
            )
        } else {
            slicer_model_io::load_model(&model_path)
        }
        .map_err(|error| {
            FrontendError::new(
                "model_load",
                format!("failed to load model {}: {error}", model_path.display()),
            )
        })?;
        // Mirror the legacy `pnp_cli slice` placement conventions.
        match format {
            Some(slicer_model_io::ModelFormat::ThreeMf) => {
                if !project_3mf {
                    let _ = slicer_model_io::ensure_objects_on_bed(&mut mesh);
                }
            }
            Some(_) => {
                let bed_shape = slicer_ir::ResolvedConfig::default().printable_area;
                if let Some(center) = slicer_model_io::bed_center_mm(&bed_shape) {
                    let _ = slicer_model_io::place_bare_mesh_on_bed(&mut mesh, center);
                }
            }
            None => {}
        }

        events(FrontendEvent::new(FrontendEventPayload::Progress {
            phase: "slicing".to_owned(),
            layer: None,
            total_layers: None,
            fraction: None,
            message: None,
        }));

        let module_dirs = self.effective_module_dirs(&request.module_dirs);
        let opts = slicer_runtime::SliceRunOptions {
            mesh: Arc::new(mesh),
            model_label,
            config_path,
            output_path: None,
            module_dirs,
            no_default_module_paths: request.no_default_module_paths
                || self.options.no_default_module_paths,
            no_integrated_modules: request.no_integrated_modules
                || self.options.no_integrated_modules,
            thumbnail: None,
            report: None,
            report_verbose: false,
            instrument_stderr: false,
            profile: false,
            profile_verbose: false,
            progress_events: false,
            cancel_flag: Some(cancel.clone()),
            config_overrides: HashMap::new(),
            layer_ranges: Vec::new(),
        };
        let outcome = slicer_runtime::run_slice_with_export_options(
            opts,
            slicer_runtime::SliceExportOptions {
                compat_profile: request.compat_profile,
                capture_preview: true,
            },
        )
        .map_err(|error| {
            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                FrontendError::cancelled()
            } else {
                let lifecycle = error.kind() == slicer_runtime::SliceRunErrorKind::ModuleLifecycle;
                let details = error.details().cloned().unwrap_or_else(
                    || serde_json::json!({ "kind": format!("{:?}", error.kind()) }),
                );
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
        })?;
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

    fn support_preview(
        &mut self,
        request: SupportPreviewRequest,
        _events: &mut dyn FnMut(FrontendEvent),
        cancel: &Arc<AtomicBool>,
    ) -> Result<SupportPreviewResponse, FrontendError> {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(FrontendError::cancelled());
        }
        let temp = tempfile::tempdir()
            .map_err(|error| FrontendError::new("io", format!("tempdir failed: {error}")))?;
        let model_path = write_model_path(&temp, &request.model, request.model_path.as_deref())?;
        let config_path =
            write_config_path(&temp, &request.config, request.config_path.as_deref())?;
        let module_dirs = self.effective_module_dirs(&request.module_dirs);
        let doc = crate::support_preview::support_preview_doc(
            &model_path,
            config_path.as_deref(),
            &module_dirs,
            request.no_default_module_paths || self.options.no_default_module_paths,
        )
        .map_err(|message| FrontendError::new("support_preview_failed", message))?;
        let document = serde_json::to_value(&doc)
            .map_err(|error| FrontendError::new("serialization", error.to_string()))?;
        Ok(SupportPreviewResponse { document })
    }

    fn visual_debug(
        &mut self,
        request: VisualDebugRequest,
        _events: &mut dyn FnMut(FrontendEvent),
        cancel: &Arc<AtomicBool>,
    ) -> Result<VisualDebugResponse, FrontendError> {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(FrontendError::cancelled());
        }
        let parsed: crate::visual_debug::VisualDebugRequest =
            serde_json::from_value(request.request).map_err(|error| {
                FrontendError::new(
                    "invalid_request",
                    format!("invalid visual-debug request: {error}"),
                )
            })?;
        let temp_dir;
        let output_dir = match request.output_dir {
            Some(dir) => PathBuf::from(dir),
            None => {
                temp_dir = tempfile::tempdir().map_err(|error| {
                    FrontendError::new("io", format!("tempdir failed: {error}"))
                })?;
                temp_dir.path().to_path_buf()
            }
        };
        let manifest_path =
            crate::visual_debug::run_visual_debug(parsed, &output_dir, request.overwrite)
                .map_err(|error| FrontendError::new("visual_debug_failed", error.to_string()))?;
        let bytes = std::fs::read(&manifest_path).map_err(|error| {
            FrontendError::new("io", format!("failed to read manifest: {error}"))
        })?;
        let manifest: serde_json::Value = serde_json::from_slice(&bytes)
            .map_err(|error| FrontendError::new("serialization", error.to_string()))?;
        Ok(VisualDebugResponse { manifest })
    }

    fn diagnostics(
        &mut self,
        request: DiagnosticsRequest,
    ) -> Result<DiagnosticsResponse, FrontendError> {
        Ok(self.diagnostics_from_report(&request))
    }

    fn report(&mut self, request: ReportRequest) -> Result<ReportResponse, FrontendError> {
        let diagnostics = self.diagnostics_from_report(&DiagnosticsRequest {
            module_dirs: request.module_dirs.clone(),
            no_default_module_paths: request.no_default_module_paths,
            no_integrated_modules: request.no_integrated_modules,
        });
        let report = match request.format.as_str() {
            "html" => {
                let json = serde_json::to_string_pretty(&diagnostics)
                    .map_err(|error| FrontendError::new("serialization", error.to_string()))?;
                serde_json::Value::String(format!("<pre>{json}</pre>"))
            }
            _ => serde_json::to_value(&diagnostics)
                .map_err(|error| FrontendError::new("serialization", error.to_string()))?,
        };
        Ok(ReportResponse { report })
    }

    fn plugin_page_data(
        &mut self,
        request: PluginPageDataRequest,
    ) -> Result<PluginPageDataResponse, FrontendError> {
        let payload = if request.request.is_null() {
            "{}".to_owned()
        } else {
            serde_json::to_string(&request.request)
                .map_err(|error| FrontendError::new("serialization", error.to_string()))?
        };
        let module_dirs = self.effective_module_dirs(&request.module_dirs);
        let response = crate::plugin_cmd::fetch_plugin_page_data(
            &module_dirs,
            request.no_default_module_paths || self.options.no_default_module_paths,
            &request.module_id,
            &request.page_id,
            &payload,
        )
        .map_err(|message| FrontendError::new("plugin_page_data_failed", message))?;
        let data: serde_json::Value = serde_json::from_str(&response).map_err(|error| {
            FrontendError::new(
                "plugin_response_invalid",
                format!("plugin page-data response is not valid JSON: {error}"),
            )
        })?;
        Ok(PluginPageDataResponse { data })
    }

    fn mesh(&mut self, _request: MeshRequest) -> Result<MeshResponse, FrontendError> {
        Err(FrontendError::unsupported("mesh"))
    }
}

fn write_model_path(
    temp: &tempfile::TempDir,
    model: &slicer_frontend::ModelPayload,
    model_path: Option<&str>,
) -> Result<PathBuf, FrontendError> {
    if model.bytes.is_empty() {
        let Some(path) = model_path else {
            return Err(FrontendError::new(
                "invalid_request",
                "request carries neither in-memory model bytes nor model_path",
            ));
        };
        return Ok(PathBuf::from(path));
    }
    let extension = model
        .format
        .clone()
        .or_else(|| {
            model.label.as_deref().and_then(|label| {
                std::path::Path::new(label)
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .map(str::to_owned)
            })
        })
        .unwrap_or_else(|| "stl".to_owned());
    let path = temp.path().join(format!("model.{extension}"));
    std::fs::write(&path, &model.bytes).map_err(|error| {
        FrontendError::new(
            "io",
            format!("failed to stage model payload {}: {error}", path.display()),
        )
    })?;
    Ok(path)
}

fn write_slice_config_path(
    temp: &tempfile::TempDir,
    request: &SliceRequest,
) -> Result<Option<PathBuf>, FrontendError> {
    if request.disabled_modules.is_empty() && request.claim_holders.is_empty() {
        return write_config_path(temp, &request.config, request.config_path.as_deref());
    }

    let mut config = if !request.config.is_null() {
        request.config.clone()
    } else if let Some(path) = request.config_path.as_deref() {
        let text = std::fs::read_to_string(path).map_err(|error| {
            FrontendError::new("io", format!("failed to read config path {path}: {error}"))
        })?;
        serde_json::from_str(&text).map_err(|error| {
            FrontendError::new(
                "invalid_config",
                format!("failed to parse config path {path}: {error}"),
            )
        })?
    } else {
        serde_json::json!({})
    };
    let object = config.as_object_mut().ok_or_else(|| {
        FrontendError::new("invalid_config", "config payload must be a JSON object")
    })?;

    if !request.disabled_modules.is_empty() {
        object.insert(
            slicer_ir::resolved_config::DISABLED_MODULES_CONFIG_KEY.to_owned(),
            serde_json::to_value(&request.disabled_modules)
                .map_err(|error| FrontendError::new("serialization", error.to_string()))?,
        );
    }

    let mut holders = BTreeMap::new();
    if let Some(existing) = object.get(slicer_ir::resolved_config::CLAIM_HOLDERS_CONFIG_KEY) {
        match existing {
            serde_json::Value::Array(entries) => {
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
            serde_json::Value::String(text) => {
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
            serde_json::Value::Object(entries) => {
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
    holders.extend(request.claim_holders.clone());
    let entries: Vec<String> = holders
        .into_iter()
        .map(|(claim, holder)| format!("{claim}={holder}"))
        .collect();
    object.insert(
        slicer_ir::resolved_config::CLAIM_HOLDERS_CONFIG_KEY.to_owned(),
        serde_json::to_value(entries)
            .map_err(|error| FrontendError::new("serialization", error.to_string()))?,
    );
    write_config_value(temp, &config).map(Some)
}

fn write_config_value(
    temp: &tempfile::TempDir,
    config: &serde_json::Value,
) -> Result<PathBuf, FrontendError> {
    let path = temp.path().join("config.json");
    let text = serde_json::to_string(config)
        .map_err(|error| FrontendError::new("serialization", error.to_string()))?;
    let mut file = std::fs::File::create(&path).map_err(|error| {
        FrontendError::new(
            "io",
            format!("failed to stage config payload {}: {error}", path.display()),
        )
    })?;
    file.write_all(text.as_bytes()).map_err(|error| {
        FrontendError::new(
            "io",
            format!("failed to write config payload {}: {error}", path.display()),
        )
    })?;
    Ok(path)
}

fn write_config_path(
    temp: &tempfile::TempDir,
    config: &serde_json::Value,
    config_path: Option<&str>,
) -> Result<Option<PathBuf>, FrontendError> {
    if let Some(path) = config_path {
        return Ok(Some(PathBuf::from(path)));
    }
    if config.is_null() {
        return Ok(None);
    }
    let path = temp.path().join("config.json");
    let text = serde_json::to_string(config)
        .map_err(|error| FrontendError::new("serialization", error.to_string()))?;
    let mut file = std::fs::File::create(&path).map_err(|error| {
        FrontendError::new(
            "io",
            format!("failed to stage config payload {}: {error}", path.display()),
        )
    })?;
    file.write_all(text.as_bytes()).map_err(|error| {
        FrontendError::new(
            "io",
            format!("failed to write config payload {}: {error}", path.display()),
        )
    })?;
    Ok(Some(path))
}
