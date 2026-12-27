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
pub use protocol::{
    CapabilitiesResponse, ConfigResolutionTarget, DiagnosticsModule, DiagnosticsRequest,
    DiagnosticsResponse, FrontendDiagnostic, FrontendError, FrontendErrorBody, FrontendEvent,
    FrontendEventPayload, FrontendOperation, FrontendRequest, FrontendResponse, MeshRequest,
    MeshResponse, ModelPayload, PluginPageDataRequest, PluginPageDataResponse, ReportRequest,
    ReportResponse, ResolveConfigRequest, ResolveConfigResponse, ScadRequest, ScadResponse,
    SliceRequest, SliceResponse, SupportPreviewRequest, SupportPreviewResponse,
    ValidateConfigRequest, ValidateConfigResponse, VisualDebugRequest, VisualDebugResponse,
    FRONTEND_RPC_VERSION,
};
pub use schema::{
    CatalogPage, CatalogRegionSplit, ClaimCatalogEntry, ConfigSchemaDoc, FieldMetadata,
    FieldSchemaEntry, HostSchemaEntry, ModuleCatalogEntry, ModuleSchemaEntry, SchemaCapabilities,
    UiPlacement, VisibleIf, CONFIG_SCHEMA_WIRE_VERSION,
};
pub use session::{FrontendBackend, FrontendSession};
pub use slicer_gcode::{CompatProfile, CustomRoleDefinition};
