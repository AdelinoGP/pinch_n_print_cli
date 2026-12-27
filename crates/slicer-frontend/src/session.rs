//! In-memory frontend session and request dispatcher.
//!
//! The session owns the canonical schema document and an optional reconciled
//! config registry. Pure operations (`capabilities`, `catalog`,
//! `config-schema`, `validate-config`, `resolve-config`) are implemented here
//! with zero filesystem or process access. Operations that need the slicing
//! engine or plugin host are delegated to an injected [`FrontendBackend`].

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde_json::Value;
use slicer_config::profile::{
    diff_profiles, import_orca_profile_chain, resolve_profile_stack, validate_profile, PnpProfile,
    PnpProfileRegistry, ProfileDiagnostic, ProfileDiagnosticSeverity, ProfileError, ProfileKind,
};
use slicer_config::{
    resolve_scope_stack, ConfigIngestor, ConfigSchemaRegistry, ExpansionContext, IngestionOutcome,
    IngestionWarning, ResolutionTarget,
};
use slicer_ir::resolved_config::ResolvedConfig;
use slicer_ir::ConfigValue;

use crate::protocol::{
    CapabilitiesResponse, ConfigResolutionTarget, DiagnosticsRequest, DiagnosticsResponse,
    DiffProfilesRequest, FrontendDiagnostic, FrontendError, FrontendEvent, FrontendEventPayload,
    FrontendOperation, FrontendRequest, FrontendResponse, ImportOrcaProfileRequest,
    ImportOrcaProfileResponse, MeshRequest, MeshResponse, PluginPageDataRequest,
    PluginPageDataResponse, ReportRequest, ReportResponse, ResolveConfigRequest,
    ResolveConfigResponse, ResolveProfileRequest, ResolveProfileResponse, ScadRequest,
    ScadResponse, SliceRequest, SliceResponse, SupportPreviewRequest, SupportPreviewResponse,
    ValidateConfigRequest, ValidateConfigResponse, VisualDebugRequest, VisualDebugResponse,
    FRONTEND_RPC_VERSION,
};
use crate::schema::{ConfigSchemaDoc, CONFIG_SCHEMA_WIRE_VERSION};

/// Backend hooks for operations that need the slicing engine, plugin host, or
/// other host services.
///
/// Every method defaults to an `unsupported_operation` error, so a pure
/// catalog-only session needs no backend and a transport adapter overrides
/// only the operations it can service.
pub trait FrontendBackend {
    /// Slice an in-memory model with progress events and cooperative cancel.
    fn slice(
        &mut self,
        _request: SliceRequest,
        _events: &mut dyn FnMut(FrontendEvent),
        _cancel: &Arc<AtomicBool>,
    ) -> Result<SliceResponse, FrontendError> {
        Err(FrontendError::unsupported("slice"))
    }

    /// Produce the support-geometry preview document.
    fn support_preview(
        &mut self,
        _request: SupportPreviewRequest,
        _events: &mut dyn FnMut(FrontendEvent),
        _cancel: &Arc<AtomicBool>,
    ) -> Result<SupportPreviewResponse, FrontendError> {
        Err(FrontendError::unsupported("support-preview"))
    }

    /// Produce a visual-debug bundle manifest.
    fn visual_debug(
        &mut self,
        _request: VisualDebugRequest,
        _events: &mut dyn FnMut(FrontendEvent),
        _cancel: &Arc<AtomicBool>,
    ) -> Result<VisualDebugResponse, FrontendError> {
        Err(FrontendError::unsupported("visual-debug"))
    }

    /// Validate the discovered module set and emit structured diagnostics.
    fn diagnostics(
        &mut self,
        _request: DiagnosticsRequest,
    ) -> Result<DiagnosticsResponse, FrontendError> {
        Err(FrontendError::unsupported("diagnostics"))
    }

    /// Produce a diagnostics/slicer report.
    fn report(&mut self, _request: ReportRequest) -> Result<ReportResponse, FrontendError> {
        Err(FrontendError::unsupported("report"))
    }

    /// Invoke a plugin's `page-data` export.
    fn plugin_page_data(
        &mut self,
        _request: PluginPageDataRequest,
    ) -> Result<PluginPageDataResponse, FrontendError> {
        Err(FrontendError::unsupported("plugin-page-data"))
    }

    /// Optional mesh repair/decimate/convert operation.
    fn mesh(&mut self, _request: MeshRequest) -> Result<MeshResponse, FrontendError> {
        Err(FrontendError::unsupported("mesh"))
    }

    /// Optional SCAD inspect/eval operation.
    fn scad(&mut self, _request: ScadRequest) -> Result<ScadResponse, FrontendError> {
        Err(FrontendError::unsupported("scad"))
    }
}

/// In-memory frontend session.
pub struct FrontendSession {
    doc: ConfigSchemaDoc,
    registry: Option<ConfigSchemaRegistry>,
    profiles: PnpProfileRegistry,
    backend: Option<Box<dyn FrontendBackend>>,
}

impl FrontendSession {
    /// Create a session from a canonical schema document.
    #[must_use]
    pub fn new(doc: ConfigSchemaDoc) -> Self {
        Self {
            doc,
            registry: None,
            profiles: default_profile_registry(),
            backend: None,
        }
    }

    /// Attach a reconciled config registry so `validate-config` and
    /// `resolve-config` can run in the pure core.
    #[must_use]
    pub fn with_registry(mut self, registry: ConfigSchemaRegistry) -> Self {
        self.registry = Some(registry);
        self
    }

    /// Replace the session profile registry with a validated profile set.
    ///
    /// # Panics
    ///
    /// Panics when a caller-supplied profile is invalid or has a duplicate ID.
    /// Use [`FrontendSession::try_with_profiles`] for untrusted input.
    #[must_use]
    pub fn with_profiles(self, profiles: Vec<PnpProfile>) -> Self {
        self.try_with_profiles(profiles)
            .expect("invalid frontend profile set")
    }

    /// Replace the session profile registry, returning invalid input as an error.
    pub fn try_with_profiles(mut self, profiles: Vec<PnpProfile>) -> Result<Self, FrontendError> {
        self.profiles = PnpProfileRegistry::from_profiles(profiles).map_err(profile_error)?;
        Ok(self)
    }

    /// Attach an existing canonical profile registry.
    #[must_use]
    pub fn with_profile_registry(mut self, profiles: PnpProfileRegistry) -> Self {
        self.profiles = profiles;
        self
    }

    /// Borrow the session's canonical profile registry.
    #[must_use]
    pub fn profile_registry(&self) -> &PnpProfileRegistry {
        &self.profiles
    }

    /// Validate and insert or replace one session profile.
    pub fn register_profile(&mut self, profile: PnpProfile) -> Result<(), FrontendError> {
        profile.validate().map_err(profile_error)?;
        self.profiles.insert(profile);
        Ok(())
    }

    /// Attach a backend for engine/plugin operations.
    #[must_use]
    pub fn with_backend(mut self, backend: Box<dyn FrontendBackend>) -> Self {
        self.backend = Some(backend);
        self
    }

    /// Borrow the canonical schema document.
    #[must_use]
    pub fn schema_doc(&self) -> &ConfigSchemaDoc {
        &self.doc
    }

    /// Parse a JSON request from bytes and handle it.
    pub fn handle_json(
        &mut self,
        request_json: &[u8],
        events: &mut dyn FnMut(FrontendEvent),
        cancel: &Arc<AtomicBool>,
    ) -> FrontendResponse {
        match serde_json::from_slice::<FrontendRequest>(request_json) {
            Ok(request) => self.handle_request(request, events, cancel),
            Err(error) => {
                let err = FrontendError::new(
                    "invalid_request",
                    format!("failed to parse frontend request JSON: {error}"),
                );
                FrontendResponse::failure(None, &err)
            }
        }
    }

    /// Handle one typed request.
    pub fn handle_request(
        &mut self,
        request: FrontendRequest,
        events: &mut dyn FnMut(FrontendEvent),
        cancel: &Arc<AtomicBool>,
    ) -> FrontendResponse {
        let id = request.id.clone();
        if !rpc_version_compatible(&request.rpc_version) {
            let err = FrontendError::new(
                "unsupported_rpc_version",
                format!(
                    "request rpc_version '{}' is not compatible with '{}'",
                    request.rpc_version, FRONTEND_RPC_VERSION
                ),
            );
            return FrontendResponse::failure(id, &err);
        }

        let mut sequence = 0_u64;
        let mut sink = |mut event: FrontendEvent| {
            sequence += 1;
            event.sequence = sequence;
            event.rpc_version = FRONTEND_RPC_VERSION.to_owned();
            events(event);
        };

        match self.execute(request.operation, &mut sink, cancel) {
            Ok(value) => FrontendResponse::success(id, value),
            Err(error) => {
                if error.code == "cancelled" {
                    sink(FrontendEvent::new(FrontendEventPayload::Cancelled {
                        message: error.message.clone(),
                    }));
                }
                FrontendResponse::failure(id, &error)
            }
        }
    }

    /// Execute one typed operation and serialize its typed response.
    pub fn execute(
        &mut self,
        operation: FrontendOperation,
        events: &mut dyn FnMut(FrontendEvent),
        cancel: &Arc<AtomicBool>,
    ) -> Result<Value, FrontendError> {
        if cancel.load(Ordering::Relaxed) {
            return Err(FrontendError::cancelled());
        }
        match operation {
            FrontendOperation::Capabilities => to_value(CapabilitiesResponse {
                rpc_version: FRONTEND_RPC_VERSION.to_owned(),
                config_schema_version: CONFIG_SCHEMA_WIRE_VERSION.to_owned(),
                capabilities: self.doc.capabilities,
            }),
            FrontendOperation::Catalog => to_value(&self.doc.modules),
            FrontendOperation::ConfigSchema => to_value(&self.doc),
            FrontendOperation::ListProfiles => to_value(self.profiles.values().collect::<Vec<_>>()),
            FrontendOperation::ResolveProfile(request) => {
                to_value(self.resolve_profile_operation(&request)?)
            }
            FrontendOperation::DiffProfiles(request) => {
                to_value(self.diff_profiles_operation(&request)?)
            }
            FrontendOperation::ImportOrcaProfile(request) => {
                to_value(self.import_orca_profile_operation(&request)?)
            }
            FrontendOperation::ValidateConfig(request) => to_value(self.validate_config(&request)?),
            FrontendOperation::ResolveConfig(request) => to_value(self.resolve_config(&request)?),
            FrontendOperation::Slice(request) => {
                let disabled = requested_disabled_modules(&request);
                self.doc
                    .apply_disabled_modules(disabled.iter().map(String::as_str));
                self.run_long("slice", events, cancel, |backend, sink, token| {
                    backend.slice(request, sink, token)
                })
            }
            FrontendOperation::SupportPreview(request) => {
                self.run_long("support-preview", events, cancel, |backend, sink, token| {
                    backend.support_preview(request, sink, token)
                })
            }
            FrontendOperation::VisualDebug(request) => {
                self.run_long("visual-debug", events, cancel, |backend, sink, token| {
                    backend.visual_debug(request, sink, token)
                })
            }
            FrontendOperation::Diagnostics(request) => {
                let backend = self.backend_mut()?;
                to_value(backend.diagnostics(request)?)
            }
            FrontendOperation::Report(request) => {
                let backend = self.backend_mut()?;
                to_value(backend.report(request)?)
            }
            FrontendOperation::PluginPageData(request) => {
                let backend = self.backend_mut()?;
                to_value(backend.plugin_page_data(request)?)
            }
            FrontendOperation::Mesh(request) => {
                let backend = self.backend_mut()?;
                to_value(backend.mesh(request)?)
            }
            FrontendOperation::Scad(request) => {
                let backend = self.backend_mut()?;
                to_value(backend.scad(request)?)
            }
        }
    }

    fn backend_mut(&mut self) -> Result<&mut Box<dyn FrontendBackend>, FrontendError> {
        self.backend.as_mut().ok_or_else(|| {
            FrontendError::new("backend_unavailable", "no frontend backend attached")
        })
    }

    fn run_long<T, F>(
        &mut self,
        operation: &str,
        events: &mut dyn FnMut(FrontendEvent),
        cancel: &Arc<AtomicBool>,
        invoke: F,
    ) -> Result<Value, FrontendError>
    where
        T: serde::Serialize,
        F: FnOnce(
            &mut Box<dyn FrontendBackend>,
            &mut dyn FnMut(FrontendEvent),
            &Arc<AtomicBool>,
        ) -> Result<T, FrontendError>,
    {
        if cancel.load(Ordering::Relaxed) {
            return Err(FrontendError::cancelled());
        }
        events(FrontendEvent::new(FrontendEventPayload::Started {
            operation: operation.to_owned(),
        }));
        let backend = self.backend.as_mut().ok_or_else(|| {
            FrontendError::new("backend_unavailable", "no frontend backend attached")
        })?;
        let result = invoke(backend, events, cancel);
        if cancel.load(Ordering::Relaxed) {
            return Err(FrontendError::cancelled());
        }
        let response = result?;
        let value = to_value(response)?;
        let (layer_count, wallclock_ms) = completion_facts(operation, &value);
        events(FrontendEvent::new(FrontendEventPayload::Completed {
            operation: operation.to_owned(),
            layer_count,
            wallclock_ms,
        }));
        Ok(value)
    }

    fn resolve_profile_operation(
        &self,
        request: &ResolveProfileRequest,
    ) -> Result<ResolveProfileResponse, FrontendError> {
        self.require_registry_for_strict(request.strict)?;
        let mut profiles = self.profiles.clone();
        for profile in &request.profiles {
            profiles.insert(profile.clone());
        }
        let target_id = if let Some(profile) = &request.profile {
            let id = profile.id.clone();
            profiles.insert(profile.clone());
            id
        } else {
            request.profile_id.clone().ok_or_else(|| {
                FrontendError::new(
                    "invalid_request",
                    "resolve-profile requires a profile_id or inline profile",
                )
            })?
        };
        let target = profiles.resolve(&target_id).map_err(profile_error)?;
        let (target, target_diagnostics) = if let Some(registry) = &self.registry {
            let validated =
                validate_profile(&target, registry, request.strict).map_err(profile_error)?;
            (validated.profile, validated.diagnostics)
        } else {
            (target, Vec::new())
        };
        let mut printer = request.printer.clone();
        let mut filaments = request.filaments.clone();
        let mut process = request.process.clone();
        match target.kind {
            ProfileKind::Printer => {
                if printer.is_none() {
                    printer = Some(target.id.clone());
                }
            }
            ProfileKind::Filament => {
                if filaments.is_empty() {
                    filaments.push(target.id.clone());
                }
            }
            ProfileKind::Process => {
                if process.is_none() {
                    process = Some(target.id.clone());
                }
            }
        }
        let resolution = resolve_profile_stack(
            self.registry.as_ref(),
            &profiles,
            printer.as_deref(),
            &filaments,
            process.as_deref(),
            &request.overrides,
            request.strict,
        )
        .map_err(profile_error)?;
        let mut warnings: Vec<FrontendDiagnostic> = resolution
            .diagnostics
            .iter()
            .map(frontend_profile_diagnostic)
            .collect();
        for warning in target_diagnostics.iter().map(frontend_profile_diagnostic) {
            if !warnings.contains(&warning) {
                warnings.push(warning);
            }
        }
        Ok(ResolveProfileResponse {
            profile: target,
            resolved: resolution.settings,
            unknown_settings: resolution.unknown_settings,
            per_tool: resolution.per_tool,
            applied_layers: resolution.applied_layers,
            warnings,
        })
    }

    fn diff_profiles_operation(
        &self,
        request: &DiffProfilesRequest,
    ) -> Result<slicer_config::profile::ProfileDiff, FrontendError> {
        let mut profiles = self.profiles.clone();
        for profile in &request.profiles {
            profiles.insert(profile.clone());
        }
        let current_id = if let Some(profile) = &request.profile {
            let id = profile.id.clone();
            profiles.insert(profile.clone());
            id
        } else {
            request.profile_id.clone().ok_or_else(|| {
                FrontendError::new(
                    "invalid_request",
                    "diff-profiles requires a current profile_id or inline profile",
                )
            })?
        };
        let base_id = if let Some(profile) = &request.base {
            let id = profile.id.clone();
            profiles.insert(profile.clone());
            id
        } else {
            request.base_id.clone().ok_or_else(|| {
                FrontendError::new(
                    "invalid_request",
                    "diff-profiles requires a base_id or inline base profile",
                )
            })?
        };
        let current = profiles.resolve(&current_id).map_err(profile_error)?;
        let base = profiles.resolve(&base_id).map_err(profile_error)?;
        Ok(diff_profiles(&current, &base))
    }

    fn import_orca_profile_operation(
        &self,
        request: &ImportOrcaProfileRequest,
    ) -> Result<ImportOrcaProfileResponse, FrontendError> {
        self.require_registry_for_strict(request.strict)?;
        let mut documents = request
            .chain
            .iter()
            .map(serde_json::to_vec)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| FrontendError::new("invalid_request", error.to_string()))?;
        if request.bytes.is_empty() {
            if request.profile.is_null() {
                return Err(FrontendError::new(
                    "invalid_request",
                    "import-orca-profile requires profile JSON or bytes",
                ));
            }
            documents.push(
                serde_json::to_vec(&request.profile)
                    .map_err(|error| FrontendError::new("invalid_request", error.to_string()))?,
            );
        } else {
            documents.push(request.bytes.clone());
        }
        let imported = import_orca_profile_chain(&documents).map_err(profile_error)?;
        let mut profiles = Vec::with_capacity(imported.len());
        let mut warnings = Vec::new();
        for profile in imported {
            if let Some(registry) = &self.registry {
                let validated =
                    validate_profile(&profile, registry, request.strict).map_err(profile_error)?;
                warnings.extend(
                    validated
                        .diagnostics
                        .iter()
                        .map(frontend_profile_diagnostic),
                );
                profiles.push(validated.profile);
            } else {
                profiles.push(profile);
            }
        }
        let profile = profiles
            .last()
            .cloned()
            .ok_or_else(|| FrontendError::new("invalid_request", "no Orca profile was imported"))?;
        Ok(ImportOrcaProfileResponse {
            profile,
            profiles,
            warnings,
        })
    }

    fn require_registry_for_strict(&self, strict: bool) -> Result<(), FrontendError> {
        if strict && self.registry.is_none() {
            return Err(FrontendError::new(
                "registry_unavailable",
                "strict profile validation requires a config registry",
            ));
        }
        Ok(())
    }

    fn validate_config(
        &self,
        request: &ValidateConfigRequest,
    ) -> Result<ValidateConfigResponse, FrontendError> {
        let registry = self.registry.as_ref().ok_or_else(|| {
            FrontendError::new(
                "registry_unavailable",
                "no config registry attached to this frontend session",
            )
        })?;
        let values = json_object_to_config_map(&request.config)?;
        let mut ingestor = ConfigIngestor::new(registry);
        let response = match ingestor.ingest_flat(&values) {
            Ok(()) => {
                let outcome = ingestor.finish();
                let (mut errors, warnings) = diagnostics_from_outcome(&outcome, request.strict);
                // Ingestion types/coerces values; bounds and scope admission are
                // checked by the resolver, so run a default-target resolution to
                // validate them too.
                let expansion = expansion_context_from_config(&values);
                if let Err(error) = resolve_scope_stack(
                    registry,
                    &outcome.scoped,
                    &ResolutionTarget::default(),
                    &expansion,
                ) {
                    errors.push(FrontendDiagnostic::error(
                        "config_resolution",
                        error.to_string(),
                    ));
                }
                ValidateConfigResponse {
                    valid: errors.is_empty(),
                    errors,
                    warnings,
                    registered_keys: registry.len(),
                }
            }
            Err(error) => ValidateConfigResponse {
                valid: false,
                errors: vec![FrontendDiagnostic::error(
                    "config_ingestion",
                    error.to_string(),
                )],
                warnings: Vec::new(),
                registered_keys: registry.len(),
            },
        };
        Ok(response)
    }

    fn resolve_config(
        &self,
        request: &ResolveConfigRequest,
    ) -> Result<ResolveConfigResponse, FrontendError> {
        let registry = self.registry.as_ref().ok_or_else(|| {
            FrontendError::new(
                "registry_unavailable",
                "no config registry attached to this frontend session",
            )
        })?;
        let values = json_object_to_config_map(&request.config)?;
        let mut ingestor = ConfigIngestor::new(registry);
        ingestor
            .ingest_flat(&values)
            .map_err(|error| FrontendError::new("config_ingestion", error.to_string()))?;
        let outcome = ingestor.finish();
        let warnings = diagnostics_from_warnings(&outcome.warnings, false).1;
        let target = resolution_target(&request.target);
        let expansion = expansion_context_from_config(&values);
        let resolved = resolve_scope_stack(registry, &outcome.scoped, &target, &expansion)
            .map_err(|error| FrontendError::new("config_resolution", error.to_string()))?;
        let values = resolved_config_to_json(&resolved);
        Ok(ResolveConfigResponse {
            resolved_key_count: values.len(),
            resolved: values,
            warnings,
        })
    }
}

#[cfg(feature = "starter-profiles")]
fn default_profile_registry() -> PnpProfileRegistry {
    let profiles = slicer_config::profile::starter_profiles()
        .expect("embedded starter profiles must be valid JSON");
    PnpProfileRegistry::from_profiles(profiles)
        .expect("embedded starter profile IDs must be unique")
}

#[cfg(not(feature = "starter-profiles"))]
fn default_profile_registry() -> PnpProfileRegistry {
    PnpProfileRegistry::default()
}

fn profile_error(error: ProfileError) -> FrontendError {
    FrontendError::new(error.code(), error.to_string())
}

fn frontend_profile_diagnostic(diagnostic: &ProfileDiagnostic) -> FrontendDiagnostic {
    let severity = match diagnostic.severity {
        ProfileDiagnosticSeverity::Warning => "warning",
        ProfileDiagnosticSeverity::Error => "error",
    };
    FrontendDiagnostic {
        code: diagnostic.code.clone(),
        severity: severity.to_owned(),
        message: diagnostic.message.clone(),
        key: diagnostic.key.clone(),
        field: None,
    }
}

fn rpc_version_compatible(version: &str) -> bool {
    let mut parts = version.split('.');
    let major = parts.next();
    let minor = parts.next();
    let patch = parts.next();
    major == Some("1")
        && minor.and_then(|value| value.parse::<u32>().ok()).is_some()
        && patch.and_then(|value| value.parse::<u32>().ok()).is_some()
        && parts.next().is_none()
}

fn to_value<T: serde::Serialize>(value: T) -> Result<Value, FrontendError> {
    serde_json::to_value(value)
        .map_err(|error| FrontendError::new("serialization", error.to_string()))
}

fn requested_disabled_modules(request: &SliceRequest) -> Vec<String> {
    let mut disabled: std::collections::BTreeSet<String> =
        request.disabled_modules.iter().cloned().collect();
    if let Some(value) = request
        .config
        .get(slicer_ir::resolved_config::DISABLED_MODULES_CONFIG_KEY)
    {
        match value {
            Value::Array(entries) => {
                disabled.extend(entries.iter().filter_map(Value::as_str).map(str::to_owned));
            }
            Value::String(text) => {
                disabled.extend(
                    text.split(',')
                        .map(str::trim)
                        .filter(|id| !id.is_empty())
                        .map(str::to_owned),
                );
            }
            _ => {}
        }
    }
    disabled.into_iter().collect()
}

fn completion_facts(operation: &str, value: &Value) -> (Option<u32>, Option<u64>) {
    match operation {
        "slice" => (
            value
                .get("layer_count")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok()),
            value.get("wallclock_ms").and_then(Value::as_u64),
        ),
        _ => (None, None),
    }
}

fn json_object_to_config_map(value: &Value) -> Result<HashMap<String, ConfigValue>, FrontendError> {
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

fn diagnostics_from_outcome(
    outcome: &IngestionOutcome,
    strict: bool,
) -> (Vec<FrontendDiagnostic>, Vec<FrontendDiagnostic>) {
    diagnostics_from_warnings(&outcome.warnings, strict)
}

fn diagnostics_from_warnings(
    warnings: &[IngestionWarning],
    strict: bool,
) -> (Vec<FrontendDiagnostic>, Vec<FrontendDiagnostic>) {
    let mut errors = Vec::new();
    let mut out_warnings = Vec::new();
    for warning in warnings {
        match warning {
            IngestionWarning::UnrecognizedKey {
                wire_key,
                key,
                suggestion,
            } => {
                let mut diagnostic = if strict {
                    FrontendDiagnostic::error(
                        "unrecognized_key",
                        format!("config key '{wire_key}' is not declared by the loaded schema"),
                    )
                } else {
                    FrontendDiagnostic::warning(
                        "unrecognized_key",
                        format!("config key '{wire_key}' is not declared by the loaded schema"),
                    )
                };
                diagnostic.key = Some(key.clone());
                if let Some(suggestion) = suggestion {
                    diagnostic
                        .message
                        .push_str(&format!("; did you mean '{suggestion}'?"));
                }
                if strict {
                    errors.push(diagnostic);
                } else {
                    out_warnings.push(diagnostic);
                }
            }
            IngestionWarning::UntypedValue {
                key,
                declared_type,
                authored,
            } => {
                let mut diagnostic = FrontendDiagnostic::warning(
                    "untyped_value",
                    format!(
                        "config key '{key}' value {authored} cannot be represented as {declared_type}"
                    ),
                );
                diagnostic.key = Some(key.clone());
                out_warnings.push(diagnostic);
            }
        }
    }
    (errors, out_warnings)
}

fn expansion_context_from_config(
    values: &std::collections::HashMap<String, ConfigValue>,
) -> ExpansionContext {
    let nozzle_diameter_mm = values
        .get("nozzle_diameter")
        .and_then(|value| match value {
            ConfigValue::Float(v) if v.is_finite() && *v > 0.0 => Some(*v),
            ConfigValue::Int(v) if *v > 0 => Some(*v as f64),
            ConfigValue::List(items) => items.first().and_then(|first| match first {
                ConfigValue::Float(v) if v.is_finite() && *v > 0.0 => Some(*v),
                ConfigValue::Int(v) if *v > 0 => Some(*v as f64),
                _ => None,
            }),
            _ => None,
        })
        .unwrap_or(0.4);
    ExpansionContext {
        nozzle_diameter_mm,
        tool_bases: BTreeMap::new(),
        extruder_bases: BTreeMap::new(),
    }
}

fn resolution_target(target: &ConfigResolutionTarget) -> ResolutionTarget {
    ResolutionTarget {
        object_id: target.object_id.clone().unwrap_or_default(),
        modifier_ids: target.modifier_ids.clone(),
        paint_semantics: target.paint_semantics.clone(),
        tool_index: target.tool_index,
        extruder_index: target.extruder_index,
        layer_top_z: target.layer_top_z,
    }
}

fn resolved_config_to_json(resolved: &ResolvedConfig) -> BTreeMap<String, Value> {
    resolved
        .to_config_map()
        .into_iter()
        .map(|(key, value)| (key, config_value_to_json(&value)))
        .collect()
}

fn config_value_to_json(value: &ConfigValue) -> Value {
    match value {
        ConfigValue::Bool(flag) => Value::Bool(*flag),
        ConfigValue::Int(integer) => Value::from(*integer),
        ConfigValue::Float(float) => serde_json::Number::from_f64(*float)
            .map(Value::Number)
            .unwrap_or(Value::Null),
        ConfigValue::String(text) => Value::String(text.clone()),
        ConfigValue::List(items) => Value::Array(items.iter().map(config_value_to_json).collect()),
        ConfigValue::Percent(percent) => Value::String(format!("{percent}%")),
        ConfigValue::FloatOrPercent { value, is_percent } => {
            if *is_percent {
                Value::String(format!("{value}%"))
            } else {
                serde_json::Number::from_f64(*value)
                    .map(Value::Number)
                    .unwrap_or(Value::Null)
            }
        }
    }
}
