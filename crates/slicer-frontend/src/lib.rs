//! Transport-agnostic frontend facade and versioned wire contract for
//! Pinch'n'Print.
//!
//! `slicer-frontend` is shared by the `pnp_cli` subprocess transport and the
//! `pnp-wasm` `wasm-bindgen` transport. Its core:
//!
//! - operates on in-memory bytes (`&[u8]` model payloads),
//! - speaks typed JSON request/response/event structs (`protocol`),
//! - owns the canonical `config-schema` `1.6.0` document (`schema`),
//! - reports progress through an `FnMut(FrontendEvent)` callback sink,
//! - supports cooperative cancellation through an `Arc<AtomicBool>`, and
//! - never touches `std::fs` or `std::process` outside the optional `native`
//!   feature.
//!
//! Feature flags:
//! - `native`: filesystem/plugin-directory convenience wrappers for `pnp_cli`.
//! - `starter-profiles`: embed the compact 16-profile generic starter corpus
//!   (enabled by default).

#![warn(missing_docs)]

#[cfg(feature = "native")]
pub mod native;
pub mod preview_ir;
pub mod protocol;
pub mod schema;
pub mod session;

pub use preview_ir::{
    PreviewIrDoc, PreviewLayer, PreviewMarker, PreviewOverlay, PreviewPolygon, PreviewPolyline,
    PreviewToolpathChunk, PreviewVolume, PREVIEW_IR_VERSION,
};
pub use profile::{
    diff_profiles, import_orca_profile, import_orca_profile_chain, import_orca_profile_value,
    import_orca_profile_with_parents, layer_profiles, resolve_profile, resolve_profile_chain,
    resolve_profile_stack, validate_profile, CompatibilityPredicate, LayerRangeOverride,
    PnpProfile, PnpProfileRegistry, ProfileDiagnostic, ProfileDiagnosticSeverity, ProfileDiff,
    ProfileError, ProfileKind, ProfileLayer, ProfileOverrides, ProfileSettings, ProfileValidation,
    ProfileValueChange, ResolvedProfile, ToolProfileResolution, MAX_PROFILE_INHERITANCE_DEPTH,
    PNP_PROFILE_SCHEMA_VERSION,
};
#[cfg(feature = "starter-profiles")]
pub use profile::{starter_profiles, starter_profiles_json, STARTER_PROFILES_JSON};
pub use protocol::{
    CapabilitiesResponse, ConfigResolutionTarget, DiagnosticsModule, DiagnosticsRequest,
    DiagnosticsResponse, DiffProfilesRequest, FrontendDiagnostic, FrontendError, FrontendErrorBody,
    FrontendEvent, FrontendEventPayload, FrontendOperation, FrontendRequest, FrontendResponse,
    ImportOrcaProfileRequest, ImportOrcaProfileResponse, MeshRequest, MeshResponse, ModelPayload,
    PluginPageDataRequest, PluginPageDataResponse, ReportRequest, ReportResponse,
    ResolveConfigRequest, ResolveConfigResponse, ResolveProfileRequest, ResolveProfileResponse,
    ScadRequest, ScadResponse, SliceRequest, SliceResponse, SupportPreviewRequest,
    SupportPreviewResponse, ValidateConfigRequest, ValidateConfigResponse, VisualDebugRequest,
    VisualDebugResponse, FRONTEND_RPC_VERSION,
};
pub use schema::{
    CatalogPage, CatalogRegionSplit, ClaimCatalogEntry, ConfigSchemaDoc, FieldMetadata,
    FieldSchemaEntry, HostSchemaEntry, ModuleCatalogEntry, ModuleSchemaEntry, SchemaCapabilities,
    UiPlacement, VisibleIf, CONFIG_SCHEMA_WIRE_VERSION,
};
pub use session::{FrontendBackend, FrontendSession};
pub use slicer_config::profile;
pub use slicer_gcode::{CompatProfile, CustomRoleDefinition};
