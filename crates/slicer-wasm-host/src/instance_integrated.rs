//! Integrated-host compatibility types used when `wasmtime` is disabled.
//!
//! These types keep the transport-neutral runtime API intact. Constructing or
//! invoking an external component is an explicit error; integrated modules use
//! `dispatch_integrated` and never instantiate these placeholders.

use std::fmt;

/// Structured errors for external component compilation and instantiation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WasmLoadError {
    /// External component compilation is unavailable in this build.
    CompilationFailed {
        /// Human-readable reason for the compilation failure.
        reason: String,
    },
    /// External component instantiation is unavailable in this build.
    InstantiationFailed {
        /// Module identifier from the manifest.
        module_id: String,
        /// Human-readable reason for the instantiation failure.
        reason: String,
    },
}

/// Structured errors for external component invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WasmCallError {
    /// The requested export is unavailable in this build.
    ExportNotFound {
        /// Module identifier from the manifest.
        module_id: String,
        /// Export function name that was looked up.
        export_name: String,
        /// Human-readable reason.
        reason: String,
    },
    /// The external export call is unavailable in this build.
    CallFailed {
        /// Module identifier from the manifest.
        module_id: String,
        /// Export function name that was called.
        export_name: String,
        /// Human-readable reason for the call failure.
        reason: String,
    },
}

impl fmt::Display for WasmCallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ExportNotFound {
                module_id,
                export_name,
                reason,
            } => {
                write!(
                    f,
                    "export '{export_name}' not found in module '{module_id}': {reason}"
                )
            }
            Self::CallFailed {
                module_id,
                export_name,
                reason,
            } => {
                write!(
                    f,
                    "call to '{export_name}' failed in module '{module_id}': {reason}"
                )
            }
        }
    }
}

impl std::error::Error for WasmCallError {}

impl fmt::Display for WasmLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CompilationFailed { reason } => write!(f, "WASM compilation failed: {reason}"),
            Self::InstantiationFailed { module_id, reason } => {
                write!(
                    f,
                    "WASM instantiation failed for module '{module_id}': {reason}"
                )
            }
        }
    }
}

impl std::error::Error for WasmLoadError {}

/// Module identity carried by the integrated compatibility store.
#[derive(Debug, Clone)]
pub struct HostState {
    module_id: String,
}

impl HostState {
    /// Create host state for `module_id`.
    #[must_use]
    pub fn new(module_id: String) -> Self {
        Self { module_id }
    }

    /// Return the module identifier.
    #[must_use]
    pub fn module_id(&self) -> &str {
        &self.module_id
    }
}

/// Fuel budget retained for API compatibility; integrated native calls are unmetered.
pub const FUEL_BUDGET: u64 = 1 << 62;

/// Observer for host-entry fuel samples.
pub trait FuelSampleSink: 'static {
    /// Record consumed fuel. Integrated native calls never invoke this hook.
    fn record_host_entry_fuel(&mut self, consumed: u64) {
        let _ = consumed;
    }
}

impl FuelSampleSink for HostState {}

/// Minimal store carrying caller data without a component runtime.
#[derive(Debug)]
pub struct IntegratedStore<T> {
    data: T,
}

impl<T> IntegratedStore<T> {
    /// Borrow the stored caller data.
    #[must_use]
    pub fn data(&self) -> &T {
        &self.data
    }

    /// Mutably borrow the stored caller data.
    pub fn data_mut(&mut self) -> &mut T {
        &mut self.data
    }
}

/// Construct an integrated store. External components cannot use this store.
#[must_use]
pub fn new_store<T: FuelSampleSink>(_engine: &WasmEngine, data: T) -> IntegratedStore<T> {
    IntegratedStore { data }
}

/// Integrated engine placeholder; it never compiles external components.
#[derive(Debug, Clone, Default)]
pub struct WasmEngine {
    profiling: bool,
}

impl WasmEngine {
    /// Create an integrated engine with profiling disabled.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Create an integrated engine. Fuel profiling is always reported as false.
    #[must_use]
    pub fn with_profiling(_profiling: bool) -> Self {
        Self { profiling: false }
    }

    /// Return whether external fuel profiling is active (always false here).
    #[must_use]
    pub fn profiling_enabled(&self) -> bool {
        self.profiling
    }

    /// Return this integrated engine for compatibility with native call sites.
    #[must_use]
    pub fn wasmtime_engine(&self) -> &Self {
        self
    }

    /// Reject external component compilation with a stable error.
    pub fn compile_component(&self, _wasm_bytes: &[u8]) -> Result<WasmComponent, WasmLoadError> {
        Err(external_unavailable("compilation"))
    }

    /// Create an integrated linker placeholder.
    #[must_use]
    pub fn new_linker(&self) -> WasmLinker {
        WasmLinker
    }
}

/// Integrated component placeholder.
#[derive(Debug, Clone)]
pub struct WasmComponent;

impl WasmComponent {
    /// Return this placeholder for compatibility with native call sites.
    #[must_use]
    pub fn wasmtime_component(&self) -> &Self {
        self
    }

    /// Reject component serialization because no external component exists.
    pub fn serialize(&self) -> Result<Vec<u8>, WasmLoadError> {
        Err(external_unavailable("serialization"))
    }

    /// Reject external instantiation.
    pub fn instantiate(
        &self,
        _engine: &WasmEngine,
        state: HostState,
    ) -> Result<WasmInstance, WasmLoadError> {
        Err(WasmLoadError::InstantiationFailed {
            module_id: state.module_id,
            reason: external_reason("instantiation"),
        })
    }

    /// Reject external instantiation with an explicit linker.
    pub fn instantiate_with_linker(
        &self,
        _engine: &WasmEngine,
        state: HostState,
        _linker: &WasmLinker,
    ) -> Result<WasmInstance, WasmLoadError> {
        Err(WasmLoadError::InstantiationFailed {
            module_id: state.module_id,
            reason: external_reason("instantiation"),
        })
    }
}

/// Integrated linker placeholder.
#[derive(Debug)]
pub struct WasmLinker;

impl WasmLinker {
    /// Return this placeholder for compatibility with native call sites.
    pub fn linker_mut(&mut self) -> &mut Self {
        self
    }
}

/// Integrated instance placeholder.
#[derive(Debug)]
pub struct WasmInstance {
    state: HostState,
}

impl WasmInstance {
    /// Return the module identifier.
    #[must_use]
    pub fn module_id(&self) -> &str {
        self.state.module_id()
    }

    /// Integrated native instances do not consume guest fuel.
    #[must_use]
    pub fn fuel_consumed(&self) -> u64 {
        0
    }

    /// Reject an external void export call.
    pub fn call_void_export(&mut self, export_name: &str) -> Result<(), WasmCallError> {
        Err(WasmCallError::CallFailed {
            module_id: self.state.module_id.clone(),
            export_name: export_name.to_owned(),
            reason: external_reason("call"),
        })
    }

    /// Reject an external text transform call.
    pub fn call_text_transform(
        &mut self,
        export_name: &str,
        _input: &str,
    ) -> Result<String, WasmCallError> {
        Err(WasmCallError::CallFailed {
            module_id: self.state.module_id.clone(),
            export_name: export_name.to_owned(),
            reason: external_reason("call"),
        })
    }
}

fn external_reason(operation: &str) -> String {
    format!(
        "external WASM component {operation} requires the native `wasmtime` feature; this build supports integrated modules only"
    )
}

fn external_unavailable(operation: &str) -> WasmLoadError {
    WasmLoadError::CompilationFailed {
        reason: external_reason(operation),
    }
}
