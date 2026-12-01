//! Host-side runner for the `slicer:plugin-pages@1.0.0` WIT contract (UpstreamSyncMap ticket 11, P3.6).
//!
//! Invokes a plugin `.wasm` component's exported `slicer:plugin-pages/pages.page-data`
//! function without requiring a model or full slice pipeline. Enforces the v1 payload
//! size caps (64 KiB request, 1 MiB response) as hard errors rather than truncations.

use std::fmt;
use std::path::Path;

use crate::host::{self, HostExecutionContext, HostExecutionContextBuilder};
use crate::instance::WasmEngine;

/// Maximum request payload size in bytes (64 KiB, P3.6).
pub const PLUGIN_PAGE_MAX_REQUEST_BYTES: usize = 64 * 1024;

/// Maximum response payload size in bytes (1 MiB, P3.6).
pub const PLUGIN_PAGE_MAX_RESPONSE_BYTES: usize = 1024 * 1024;

/// Errors returned while invoking `slicer:plugin-pages/pages.page-data`.
#[derive(Debug)]
pub enum PluginPageError {
    /// Request JSON exceeded [`PLUGIN_PAGE_MAX_REQUEST_BYTES`].
    RequestTooLarge {
        /// Actual byte length of the request.
        len: usize,
        /// Configured cap in bytes.
        max: usize,
    },
    /// Response JSON exceeded [`PLUGIN_PAGE_MAX_RESPONSE_BYTES`].
    ResponseTooLarge {
        /// Actual byte length of the response.
        len: usize,
        /// Configured cap in bytes.
        max: usize,
    },
    /// Failed to initialize the Wasmtime engine or compile the component.
    Load(String),
    /// Failed to configure the linker or instantiate the component.
    Instantiate(String),
    /// Wasmtime trap or transport error while calling `page-data`.
    Trap(String),
    /// Plugin returned `Err(msg)` from `page-data`.
    GuestError(String),
}

impl fmt::Display for PluginPageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RequestTooLarge { len, max } => write!(
                f,
                "plugin page-data request is {len} bytes, exceeding the {max}-byte cap"
            ),
            Self::ResponseTooLarge { len, max } => write!(
                f,
                "plugin page-data response is {len} bytes, exceeding the {max}-byte cap"
            ),
            Self::Load(msg) => write!(f, "failed to load plugin component: {msg}"),
            Self::Instantiate(msg) => write!(f, "failed to instantiate plugin component: {msg}"),
            Self::Trap(msg) => write!(f, "plugin page-data trapped: {msg}"),
            Self::GuestError(msg) => write!(f, "plugin page-data returned error: {msg}"),
        }
    }
}

impl std::error::Error for PluginPageError {}

/// Instantiate `wasm_path` and call `slicer:plugin-pages/pages.page-data(page_id, request)`.
///
/// The linker registers WASI plus the `GcodePostprocessModule` host imports so a
/// single plugin component that exports both `PostPass::GCodePostProcess` and
/// `slicer:plugin-pages/pages` instantiates cleanly without needing a second binary.
pub fn call_plugin_page_data(
    module_id: &str,
    wasm_path: &Path,
    page_id: &str,
    request: &str,
) -> Result<String, PluginPageError> {
    if request.len() > PLUGIN_PAGE_MAX_REQUEST_BYTES {
        return Err(PluginPageError::RequestTooLarge {
            len: request.len(),
            max: PLUGIN_PAGE_MAX_REQUEST_BYTES,
        });
    }

    let engine = WasmEngine::new();
    let wt_engine = engine.wasmtime_engine();
    let component = wasmtime::component::Component::from_file(wt_engine, wasm_path)
        .map_err(|e| PluginPageError::Load(e.to_string()))?;

    let mut linker = wasmtime::component::Linker::<HostExecutionContext>::new(wt_engine);
    let _ = wasmtime_wasi::p2::add_to_linker_sync(&mut linker);
    host::GcodePostprocessModule::add_to_linker::<_, wasmtime::component::HasSelf<_>>(
        &mut linker,
        |ctx| ctx,
    )
    .map_err(|e| PluginPageError::Instantiate(e.to_string()))?;

    let ctx = HostExecutionContextBuilder::new(module_id.to_string(), 0.0, 0.0).build();
    let mut store = wasmtime::Store::new(wt_engine, ctx);

    let bindings = host::PluginPages::instantiate(&mut store, &component, &linker)
        .map_err(|e| PluginPageError::Instantiate(e.to_string()))?;

    let guest_res = bindings
        .slicer_plugin_pages_pages()
        .call_page_data(&mut store, page_id, request)
        .map_err(|e| PluginPageError::Trap(e.to_string()))?;

    let response = guest_res.map_err(PluginPageError::GuestError)?;
    if response.len() > PLUGIN_PAGE_MAX_RESPONSE_BYTES {
        return Err(PluginPageError::ResponseTooLarge {
            len: response.len(),
            max: PLUGIN_PAGE_MAX_RESPONSE_BYTES,
        });
    }
    Ok(response)
}
