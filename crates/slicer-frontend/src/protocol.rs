//! Versioned JSON RPC envelope (`slicer-frontend` RPC `1.0.0`).
//!
//! The same request/response/event types are shared by the `pnp_cli`
//! subprocess transport and the `pnp-wasm` `wasm-bindgen` transport. Model
//! payloads travel as in-memory bytes (base64 on the JSON wire); the core
//! crate never touches the filesystem or spawns a process.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use slicer_config::profile::{
    PnpProfile, ProfileOverrides, ProfileSettings, ToolProfileResolution,
};

/// Wire version of the `slicer-frontend` JSON RPC envelope.
pub const FRONTEND_RPC_VERSION: &str = "1.0.0";

fn default_rpc_version() -> String {
    FRONTEND_RPC_VERSION.to_owned()
}

mod base64_bytes {
    use base64::Engine as _;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &Vec<u8>, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&base64::engine::general_purpose::STANDARD.encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        let encoded = String::deserialize(deserializer)?;
        base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .map_err(serde::de::Error::custom)
    }
}

/// In-memory model payload carried by slice/preview/mesh requests.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelPayload {
    /// Raw model bytes; base64-encoded on the JSON wire.
    #[serde(default, with = "base64_bytes")]
    pub bytes: Vec<u8>,
    /// Optional display label for diagnostics/reports.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Optional format hint (`stl`, `obj`, `3mf`, `scad`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
}

impl ModelPayload {
    /// Build a payload from raw bytes.
    #[must_use]
    pub fn new(bytes: impl Into<Vec<u8>>) -> Self {
        Self {
            bytes: bytes.into(),
            label: None,
            format: None,
        }
    }
}

/// A single config-schema/validation diagnostic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrontendDiagnostic {
    /// Stable machine-readable diagnostic code.
    pub code: String,
    /// Severity (`error`, `warning`, `info`).
    pub severity: String,
    /// Human-readable message.
    pub message: String,
    /// Optional config key the diagnostic applies to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Optional manifest field the diagnostic applies to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
}

impl FrontendDiagnostic {
    /// Build an error-severity diagnostic.
    #[must_use]
    pub fn error(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            severity: "error".to_owned(),
            message: message.into(),
            key: None,
            field: None,
        }
    }

    /// Build a warning-severity diagnostic.
    #[must_use]
    pub fn warning(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            severity: "warning".to_owned(),
            message: message.into(),
            key: None,
            field: None,
        }
    }
}

/// Typed error body carried by a failed [`FrontendResponse`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrontendErrorBody {
    /// Stable machine-readable error code.
    pub code: String,
    /// Human-readable error message.
    pub message: String,
    /// Optional structured details.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
}

/// Error returned inside the core session before it becomes a response.
#[derive(Debug, Clone, PartialEq)]
pub struct FrontendError {
    /// Stable machine-readable error code.
    pub code: String,
    /// Human-readable error message.
    pub message: String,
    /// Optional structured details.
    pub details: Option<Value>,
}

impl FrontendError {
    /// Build an error with a code and message.
    #[must_use]
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            details: None,
        }
    }

    /// Attach structured details.
    #[must_use]
    pub fn with_details(mut self, details: Value) -> Self {
        self.details = Some(details);
        self
    }

    /// Build an unsupported-operation error.
    #[must_use]
    pub fn unsupported(operation: &str) -> Self {
        Self::new(
            "unsupported_operation",
            format!("operation '{operation}' is not supported by this backend"),
        )
    }

    /// Build a cancelled error.
    #[must_use]
    pub fn cancelled() -> Self {
        Self::new("cancelled", "operation was cancelled")
    }

    /// Convert into the wire error body.
    #[must_use]
    pub fn to_body(&self) -> FrontendErrorBody {
        FrontendErrorBody {
            code: self.code.clone(),
            message: self.message.clone(),
            details: self.details.clone(),
        }
    }
}

impl fmt::Display for FrontendError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for FrontendError {}

/// Top-level RPC request envelope.
///
/// `op` is flattened from [`FrontendOperation`]; e.g.
/// `{"rpc_version":"1.0.0","id":"1","op":"config-schema"}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrontendRequest {
    /// RPC envelope version ([`FRONTEND_RPC_VERSION`]).
    #[serde(default = "default_rpc_version")]
    pub rpc_version: String,
    /// Optional correlation id echoed in the response.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// The requested operation and its typed parameters.
    #[serde(flatten)]
    pub operation: FrontendOperation,
}

impl Default for FrontendRequest {
    fn default() -> Self {
        Self {
            rpc_version: FRONTEND_RPC_VERSION.to_owned(),
            id: None,
            operation: FrontendOperation::Capabilities,
        }
    }
}

impl FrontendRequest {
    /// Build a request at the current RPC version.
    #[must_use]
    pub fn new(operation: FrontendOperation) -> Self {
        Self {
            rpc_version: FRONTEND_RPC_VERSION.to_owned(),
            id: None,
            operation,
        }
    }

    /// Attach a correlation id.
    #[must_use]
    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }
}

/// Typed RPC operations.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "kebab-case")]
pub enum FrontendOperation {
    /// Report host capabilities and wire versions.
    Capabilities,
    /// Return the full module catalog (`modules[]`).
    Catalog,
    /// Return the canonical `config-schema` document.
    ConfigSchema,
    /// List canonical PnP profiles in stable ID order.
    ListProfiles,
    /// Resolve profile inheritance and the canonical layered profile stack.
    ResolveProfile(ResolveProfileRequest),
    /// Diff two resolved profiles against one another.
    DiffProfiles(DiffProfilesRequest),
    /// Import one Orca JSON profile and its optional parent chain.
    ImportOrcaProfile(ImportOrcaProfileRequest),
    /// Validate an authored config against the loaded schema registry.
    ValidateConfig(ValidateConfigRequest),
    /// Validate and resolve an authored config to effective values.
    ResolveConfig(ResolveConfigRequest),
    /// Slice an in-memory model to G-code with progress/cancel support.
    Slice(SliceRequest),
    /// Produce the support-geometry preview document.
    SupportPreview(SupportPreviewRequest),
    /// Produce a visual-debug bundle manifest.
    VisualDebug(VisualDebugRequest),
    /// Validate the discovered module set and emit structured diagnostics.
    Diagnostics(DiagnosticsRequest),
    /// Produce a diagnostics/slicer report.
    Report(ReportRequest),
    /// Invoke a plugin's `page-data` export.
    PluginPageData(PluginPageDataRequest),
    /// Optional mesh repair/decimate/convert operation.
    Mesh(MeshRequest),
    /// Optional SCAD inspect/eval operation.
    Scad(ScadRequest),
}

/// Request for `validate-config`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ValidateConfigRequest {
    /// Flat JSON object of config key/value pairs.
    #[serde(default)]
    pub config: Value,
    /// When true, unrecognized keys are reported as errors rather than warnings.
    #[serde(default)]
    pub strict: bool,
}

/// Response for `validate-config`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ValidateConfigResponse {
    /// True when no error diagnostics were produced.
    pub valid: bool,
    /// Error diagnostics.
    pub errors: Vec<FrontendDiagnostic>,
    /// Non-fatal warnings.
    pub warnings: Vec<FrontendDiagnostic>,
    /// Number of keys in the reconciled registry.
    pub registered_keys: usize,
}

/// Resolution target selector for `resolve-config`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ConfigResolutionTarget {
    /// Object identifier, when resolving an object-scoped config.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object_id: Option<String>,
    /// Modifier identifiers in priority order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modifier_ids: Vec<String>,
    /// Paint semantics in lexical order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paint_semantics: Vec<String>,
    /// Selected tool index, when tool-scoped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_index: Option<u32>,
    /// Selected physical extruder index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extruder_index: Option<u32>,
    /// Layer top print Z in millimetres, when a layer context applies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer_top_z: Option<f64>,
}

/// Request for `resolve-config`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ResolveConfigRequest {
    /// Flat JSON object of config key/value pairs.
    #[serde(default)]
    pub config: Value,
    /// Optional resolution target (defaults to the print-wide global target).
    #[serde(default)]
    pub target: ConfigResolutionTarget,
}

/// Response for `resolve-config`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ResolveConfigResponse {
    /// Effective resolved values in canonical key order.
    pub resolved: BTreeMap<String, Value>,
    /// Non-fatal ingestion warnings.
    pub warnings: Vec<FrontendDiagnostic>,
    /// Number of resolved keys.
    pub resolved_key_count: usize,
}

/// Request for `resolve-profile`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ResolveProfileRequest {
    /// ID or same-kind name of the target profile when `profile` is not inline.
    /// This is distinct from the RPC envelope's correlation `id`.
    #[serde(default, alias = "target_id", skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<String>,
    /// Optional inline target profile, inserted before resolution.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<PnpProfile>,
    /// Additional canonical profiles available for inheritance and layering.
    #[serde(default)]
    pub profiles: Vec<PnpProfile>,
    /// Optional printer ID overriding the target-kind default selection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub printer: Option<String>,
    /// Filament IDs in zero-based tool order.
    #[serde(default)]
    pub filaments: Vec<String>,
    /// Optional process ID overriding the target-kind default selection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub process: Option<String>,
    /// Project/request and spatial overrides above the profile kinds.
    #[serde(default)]
    pub overrides: ProfileOverrides,
    /// Reject settings absent from the active config registry.
    #[serde(default)]
    pub strict: bool,
}

/// Response for `resolve-profile`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ResolveProfileResponse {
    /// Inheritance-flattened target profile.
    pub profile: PnpProfile,
    /// Effective global registry-known settings.
    pub resolved: ProfileSettings,
    /// Preserved settings excluded from slicing.
    pub unknown_settings: ProfileSettings,
    /// Effective settings for each filament tool.
    pub per_tool: BTreeMap<u32, ToolProfileResolution>,
    /// Applied layer labels in canonical precedence order.
    pub applied_layers: Vec<String>,
    /// Non-fatal unknown-key diagnostics.
    pub warnings: Vec<FrontendDiagnostic>,
}

/// Request for `diff-profiles`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DiffProfilesRequest {
    /// Current profile ID or same-kind name when `profile` is not inline.
    /// This is distinct from the RPC envelope's correlation `id`.
    #[serde(default, alias = "target_id", skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<String>,
    /// Base profile ID or same-kind name when `base` is not inline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_id: Option<String>,
    /// Optional inline current profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<PnpProfile>,
    /// Optional inline base profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<PnpProfile>,
    /// Additional canonical profiles available for inheritance.
    #[serde(default)]
    pub profiles: Vec<PnpProfile>,
}

/// Request for `import-orca-profile`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ImportOrcaProfileRequest {
    /// Target Orca JSON value. Ignored when `bytes` is non-empty.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub profile: Value,
    /// Optional parent Orca JSON values, in any order.
    #[serde(default)]
    pub chain: Vec<Value>,
    /// Optional target Orca JSON bytes, base64-encoded on the wire.
    #[serde(default, with = "base64_bytes", skip_serializing_if = "Vec::is_empty")]
    pub bytes: Vec<u8>,
    /// Reject imported settings absent from the active config registry.
    #[serde(default)]
    pub strict: bool,
}

/// Response for `import-orca-profile`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ImportOrcaProfileResponse {
    /// Inheritance-flattened target profile (the final imported document).
    pub profile: PnpProfile,
    /// Every imported and resolved document in request order (chain, then target).
    pub profiles: Vec<PnpProfile>,
    /// Non-fatal unknown-key diagnostics across the imported chain.
    pub warnings: Vec<FrontendDiagnostic>,
}

/// Request for `slice`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SliceRequest {
    /// In-memory model payload.
    #[serde(default)]
    pub model: ModelPayload,
    /// Native-adapter convenience path; ignored by the pure in-memory core.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_path: Option<String>,
    /// Flat JSON object of config key/value pairs.
    #[serde(default)]
    pub config: Value,
    /// Native-adapter convenience config path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_path: Option<String>,
    /// Additional module search directories (native adapter).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub module_dirs: Vec<String>,
    /// Disable default module search paths.
    #[serde(default)]
    pub no_default_module_paths: bool,
    /// Disable integrated modules.
    #[serde(default)]
    pub no_integrated_modules: bool,
    /// Module IDs to disable for this slice. Disabled modules remain in the
    /// catalog with `enabled: false`; selecting one for an active claim or
    /// leaving a dependent module without its required IR producer fails the
    /// slice instead of silently falling back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub disabled_modules: Vec<String>,
    /// Explicit role-claim winners, keyed by the manifest's claim ID. These
    /// values take precedence over every legacy `*_fill_holder`,
    /// `wall_generator`, and support-family selector. Scoped config uses the
    /// same map through `pnp_claim_holders`, including per-object and
    /// per-paint-region overrides.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub claim_holders: BTreeMap<String, String>,
    /// Emit progress events to the session sink.
    #[serde(default = "default_true")]
    pub progress: bool,
    /// Frontend compatibility profile. RPC defaults to frontend-neutral output.
    #[serde(default)]
    pub compat_profile: crate::CompatProfile,
}

fn default_true() -> bool {
    true
}

/// Response for `slice`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SliceResponse {
    /// Final G-code text.
    pub gcode: String,
    /// Number of layers sliced.
    pub layer_count: u32,
    /// Wall-clock time in milliseconds.
    pub wallclock_ms: u64,
    /// Non-fatal ingestion diagnostics.
    pub warnings: Vec<FrontendDiagnostic>,
    /// Structured Preview/Overlay IR (`preview-ir` `1.0.0`).
    #[serde(default)]
    pub preview_ir: crate::PreviewIrDoc,
}

/// Request for `support-preview`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SupportPreviewRequest {
    /// In-memory model payload.
    #[serde(default)]
    pub model: ModelPayload,
    /// Native-adapter convenience path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_path: Option<String>,
    /// Flat JSON object of config key/value pairs.
    #[serde(default)]
    pub config: Value,
    /// Native-adapter convenience config path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_path: Option<String>,
    /// Additional module search directories.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub module_dirs: Vec<String>,
    /// Disable default module search paths.
    #[serde(default)]
    pub no_default_module_paths: bool,
}

/// Response for `support-preview`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SupportPreviewResponse {
    /// Support-preview document JSON.
    pub document: Value,
}

/// Request for `visual-debug`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VisualDebugRequest {
    /// Visual-debug request document JSON.
    #[serde(default)]
    pub request: Value,
    /// Native-adapter output directory, when writing images to disk.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_dir: Option<String>,
    /// Overwrite an existing non-empty output directory.
    #[serde(default)]
    pub overwrite: bool,
}

/// Response for `visual-debug`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VisualDebugResponse {
    /// Bundle manifest JSON.
    pub manifest: Value,
}

/// Request for `diagnostics`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DiagnosticsRequest {
    /// Additional module search directories.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub module_dirs: Vec<String>,
    /// Disable default module search paths.
    #[serde(default)]
    pub no_default_module_paths: bool,
    /// Disable integrated modules.
    #[serde(default)]
    pub no_integrated_modules: bool,
}

/// One module row in a diagnostics response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticsModule {
    /// Module identifier.
    pub id: String,
    /// Registration provenance.
    pub provenance: String,
}

/// Response for `diagnostics`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DiagnosticsResponse {
    /// True when diagnostics report no errors.
    pub pass: bool,
    /// Number of modules loaded.
    pub modules_loaded: usize,
    /// Number of distinct stages represented.
    pub stages: usize,
    /// Loaded modules.
    pub modules: Vec<DiagnosticsModule>,
    /// Structured diagnostics.
    pub diagnostics: Vec<FrontendDiagnostic>,
}

/// Request for `report`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReportRequest {
    /// Additional module search directories.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub module_dirs: Vec<String>,
    /// Disable default module search paths.
    #[serde(default)]
    pub no_default_module_paths: bool,
    /// Disable integrated modules.
    #[serde(default)]
    pub no_integrated_modules: bool,
    /// Report format (`json` or `html`).
    #[serde(default = "default_report_format")]
    pub format: String,
}

fn default_report_format() -> String {
    "json".to_owned()
}

/// Response for `report`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReportResponse {
    /// Report payload (JSON document or HTML text).
    pub report: Value,
}

/// Request for `plugin-page-data`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PluginPageDataRequest {
    /// External plugin module id.
    pub module_id: String,
    /// Declared page identifier.
    pub page_id: String,
    /// JSON request payload passed to the page.
    #[serde(default)]
    pub request: Value,
    /// Additional module search directories.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub module_dirs: Vec<String>,
    /// Disable default module search paths.
    #[serde(default)]
    pub no_default_module_paths: bool,
}

/// Response for `plugin-page-data`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PluginPageDataResponse {
    /// JSON response returned by the plugin page.
    pub data: Value,
}

/// Optional mesh operation request.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MeshRequest {
    /// Operation name (`repair`, `decimate`, `convert`).
    pub operation: String,
    /// In-memory model payload.
    #[serde(default)]
    pub model: ModelPayload,
    /// Operation-specific parameters.
    #[serde(default)]
    pub params: Value,
}

/// Response for a mesh operation.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MeshResponse {
    /// Resulting model payload.
    pub model: ModelPayload,
    /// Structured statistics.
    #[serde(default)]
    pub stats: Value,
}

/// Optional SCAD operation request.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ScadRequest {
    /// Operation name (`inspect`, `eval`).
    #[serde(default = "default_scad_operation")]
    pub operation: String,
    /// SCAD source text.
    pub source: String,
    /// Ordered `NAME=EXPR` parameter overrides.
    #[serde(default)]
    pub parameters: Vec<String>,
    /// Explicit 2D extrusion height in millimetres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extrude_height_mm: Option<f64>,
}

fn default_scad_operation() -> String {
    "eval".to_owned()
}

/// Response for a SCAD operation.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ScadResponse {
    /// Evaluated mesh payload (empty for `inspect`).
    pub mesh: ModelPayload,
    /// Structured SCAD parameters/diagnostics.
    #[serde(default)]
    pub diagnostics: Vec<FrontendDiagnostic>,
}

/// Response for `capabilities`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CapabilitiesResponse {
    /// RPC envelope version.
    pub rpc_version: String,
    /// Canonical config-schema version.
    pub config_schema_version: String,
    /// Host build capabilities.
    pub capabilities: crate::schema::SchemaCapabilities,
}

/// Top-level RPC response envelope.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FrontendResponse {
    /// RPC envelope version.
    #[serde(default = "default_rpc_version")]
    pub rpc_version: String,
    /// Correlation id echoed from the request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// True when the operation succeeded.
    pub ok: bool,
    /// Typed operation result serialized as JSON, present when `ok`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    /// Structured error, present when `!ok`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<FrontendErrorBody>,
}

impl FrontendResponse {
    /// Build a successful response.
    #[must_use]
    pub fn success(id: Option<String>, result: Value) -> Self {
        Self {
            rpc_version: FRONTEND_RPC_VERSION.to_owned(),
            id,
            ok: true,
            result: Some(result),
            error: None,
        }
    }

    /// Build an error response.
    #[must_use]
    pub fn failure(id: Option<String>, error: &FrontendError) -> Self {
        Self {
            rpc_version: FRONTEND_RPC_VERSION.to_owned(),
            id,
            ok: false,
            result: None,
            error: Some(error.to_body()),
        }
    }
}

/// Typed payload of a streaming [`FrontendEvent`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "kebab-case")]
pub enum FrontendEventPayload {
    /// Long-running operation started.
    Started {
        /// Operation name (`slice`, `support-preview`, ...).
        operation: String,
    },
    /// Slicing progress update.
    Progress {
        /// Current pipeline phase.
        phase: String,
        /// Current zero-based layer index, when applicable.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        layer: Option<u32>,
        /// Total layer count, when known.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        total_layers: Option<u32>,
        /// Completion fraction in `[0, 1]`, when known.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fraction: Option<f64>,
        /// Optional human-readable message.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    /// One module dispatch started.
    ModuleStarted {
        /// Module identifier.
        module_id: String,
        /// Scheduler stage identifier.
        stage: String,
        /// Layer index, when the module runs per layer.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        layer: Option<u32>,
    },
    /// One module dispatch completed.
    ModuleCompleted {
        /// Module identifier.
        module_id: String,
        /// Scheduler stage identifier.
        stage: String,
        /// Layer index, when the module runs per layer.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        layer: Option<u32>,
        /// Dispatch duration in milliseconds, when measured.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        duration_ms: Option<u64>,
    },
    /// Log line emitted by the engine or a module.
    Log {
        /// Log level (`debug`, `info`, `warn`, `error`).
        level: String,
        /// Log message.
        message: String,
        /// Source module identifier, when known.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        module_id: Option<String>,
    },
    /// Non-fatal warning.
    Warning {
        /// Warning message.
        message: String,
    },
    /// Fatal or operation-level error.
    Error {
        /// Error code when available.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<String>,
        /// Error message.
        message: String,
    },
    /// Operation cancelled through the cancel token or a signal.
    Cancelled {
        /// Cancellation message.
        message: String,
    },
    /// Long-running operation completed successfully.
    Completed {
        /// Operation name.
        operation: String,
        /// Layer count, when applicable.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        layer_count: Option<u32>,
        /// Wall-clock time in milliseconds, when measured.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wallclock_ms: Option<u64>,
    },
}

/// One streaming event emitted through the session callback sink.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrontendEvent {
    /// RPC envelope version.
    #[serde(default = "default_rpc_version")]
    pub rpc_version: String,
    /// Monotonic per-request sequence number (assigned by the session).
    #[serde(default)]
    pub sequence: u64,
    /// Typed event payload.
    #[serde(flatten)]
    pub payload: FrontendEventPayload,
}

impl FrontendEvent {
    /// Build an event at the current RPC version with a zero sequence.
    #[must_use]
    pub fn new(payload: FrontendEventPayload) -> Self {
        Self {
            rpc_version: FRONTEND_RPC_VERSION.to_owned(),
            sequence: 0,
            payload,
        }
    }
}
