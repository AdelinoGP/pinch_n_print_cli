//! WIT / wasmtime marshalling and dispatch for Pinch 'n Print's WASM module host.
//!
//! The default `wasmtime` feature provides external component execution on
//! native targets. With default features disabled, the same crate exposes the
//! transport-neutral marshalling, selection, preparation, and direct native
//! module dispatcher needed by an integrated `wasm32` host. No second dispatch
//! crate is required (ADR-0056 §6).

pub mod batch;
pub mod binding;
#[cfg(feature = "wasmtime")]
mod component_cache;
#[cfg(not(feature = "wasmtime"))]
#[path = "component_cache_integrated.rs"]
mod component_cache;
#[cfg(feature = "wasmtime")]
pub mod dispatch;
#[cfg(not(feature = "wasmtime"))]
#[path = "dispatch_integrated.rs"]
pub mod dispatch;
pub mod exact_z_query;
pub mod execution_plan_live;
mod finalization_drain;
pub mod host;
#[cfg(feature = "wasmtime")]
pub mod instance;
#[cfg(not(feature = "wasmtime"))]
#[path = "instance_integrated.rs"]
pub mod instance;
/// IR-to-WIT and WIT-to-IR marshalling helpers for the WASM stage boundary.
pub mod marshal;
#[cfg(feature = "wasmtime")]
pub mod plugin_pages;
pub mod pool;
pub mod preparation;
#[cfg(feature = "wasmtime")]
mod preparation_denied;
mod preparation_store;
/// Host-side fuel/scope profiling: mark records, the scope-stack fold, and the
/// process-global scope-name registry (ADR-0055).
pub mod profiling;
pub mod selection;
pub mod support_aggregation;
mod support_overlap;
pub mod support_territory;
pub mod traits;

// ---------------------------------------------------------------------------
// Public surface re-exports
// ---------------------------------------------------------------------------

pub use binding::{
    CompiledModuleLive, FinalizationStageInput, LayerStageInput, PostpassStageInput,
    PrepassStageInput,
};

pub use instance::{
    new_store, FuelSampleSink, HostState, WasmCallError, WasmComponent, WasmEngine, WasmInstance,
    WasmLinker, WasmLoadError, FUEL_BUDGET,
};

pub use profiling::{fold_marks, register_scope, scope_name, MarkEdge, ProfileMark, ScopeTotals};

pub use pool::{
    build_wasm_instance_pool, InstancePoolError, InstancePoolMode, WasmArtifactMetadata,
    WasmInstanceLease, WasmInstancePool,
};

#[cfg(feature = "wasmtime")]
pub use plugin_pages::{
    call_plugin_page_data, PluginPageError, PLUGIN_PAGE_MAX_REQUEST_BYTES,
    PLUGIN_PAGE_MAX_RESPONSE_BYTES,
};

pub use traits::{
    FinalizationStageRunner, LayerStageRunner, PostpassStageRunner, PrepassStageRunner,
};

pub use dispatch::{DispatchError, DispatchPhase, WasmRuntimeDispatcher};

pub use host::NativeMeshSource;

pub use execution_plan_live::{
    build_live_execution_plan, load_live_modules_for_plan,
    load_live_modules_for_plan_manifest_first, load_live_modules_for_plan_with_config,
    LiveModuleBinding, LiveModuleLoadError, LiveModuleLoadOutput, ManifestFirstLiveLoadOutput,
};
