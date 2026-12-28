//! `wasm-bindgen` exports consumed by `pnp-web`.
//!
//! All JS interaction happens on the main thread: `slicer-frontend` owns the
//! streaming event sink, and the runtime progress queue is drained into that
//! sink after each blocking slice call. Worker threads never call JS closures.

use wasm_bindgen::prelude::*;

use slicer_frontend::{
    FrontendError, FrontendEvent, FrontendOperation, FrontendRequest, FrontendResponse,
    SliceRequest, FRONTEND_RPC_VERSION,
};

use crate::{CancelToken, PnpEngine};

fn failure_json(error: &FrontendError) -> String {
    serde_json::to_string(&FrontendResponse::failure(None, error))
        .unwrap_or_else(|_| "{\"ok\":false}".to_owned())
}

fn emit_event(callback: Option<&js_sys::Function>, event: &FrontendEvent) {
    let Some(callback) = callback else {
        return;
    };
    if let Ok(json) = serde_json::to_string(event) {
        let _ = callback.call1(&JsValue::NULL, &JsValue::from_str(&json));
    }
}

/// `pnp-wasm` engine handle.
#[wasm_bindgen]
pub struct PnpWasm {
    engine: PnpEngine,
}

#[wasm_bindgen]
impl PnpWasm {
    /// Construct an engine holding the full embedded integrated-module catalog.
    #[wasm_bindgen(constructor)]
    pub fn new() -> Result<PnpWasm, JsValue> {
        PnpEngine::new()
            .map(|engine| PnpWasm { engine })
            .map_err(|error| JsValue::from_str(&error.to_string()))
    }

    /// Handle one full `slicer-frontend` JSON RPC envelope.
    ///
    /// `on_event` is invoked once per streaming [`FrontendEvent`] with its JSON
    /// serialization. The method returns the serialized [`FrontendResponse`].
    #[wasm_bindgen(js_name = handleJson)]
    pub fn handle_json(
        &mut self,
        request_json: &str,
        on_event: Option<js_sys::Function>,
    ) -> String {
        self.dispatch(request_json.as_bytes(), on_event.as_ref())
    }

    /// Slice a model from a `SliceRequest`-shaped JSON object.
    ///
    /// `request_json` carries `model`, `config`, `claim_holders`, etc. without
    /// the RPC envelope; the engine wraps it in a `slice` request and returns
    /// the serialized [`FrontendResponse`], streaming events to `on_event`.
    #[wasm_bindgen(js_name = slice)]
    pub fn slice(&mut self, request_json: &str, on_event: Option<js_sys::Function>) -> String {
        let request: SliceRequest = match serde_json::from_str(request_json) {
            Ok(request) => request,
            Err(error) => {
                return failure_json(&FrontendError::new(
                    "invalid_request",
                    format!("failed to parse slice request JSON: {error}"),
                ))
            }
        };
        let envelope = FrontendRequest::new(FrontendOperation::Slice(request));
        let bytes = match serde_json::to_vec(&envelope) {
            Ok(bytes) => bytes,
            Err(error) => {
                return failure_json(&FrontendError::new(
                    "serialization",
                    format!("failed to serialize slice request: {error}"),
                ))
            }
        };
        self.dispatch(&bytes, on_event.as_ref())
    }

    /// Request cooperative cancellation of the current or next slice.
    pub fn cancel(&self) {
        self.engine.cancel();
    }

    /// Clear a previous cancellation request.
    #[wasm_bindgen(js_name = resetCancel)]
    pub fn reset_cancel(&self) {
        self.engine.reset_cancel();
    }

    /// Whether cancellation is currently requested.
    #[wasm_bindgen(js_name = isCancelled)]
    pub fn is_cancelled(&self) -> bool {
        self.engine.cancel_token().is_cancelled()
    }

    /// A standalone cancellation handle that can be shared with a worker (or
    /// called from inside an event callback without borrowing the engine).
    #[wasm_bindgen(js_name = cancelToken)]
    pub fn cancel_token(&self) -> PnpCancelToken {
        PnpCancelToken {
            token: self.engine.cancel_token(),
        }
    }
}

impl PnpWasm {
    fn dispatch(&mut self, request_json: &[u8], callback: Option<&js_sys::Function>) -> String {
        let mut emit = |event: FrontendEvent| emit_event(callback, &event);
        let response = self.engine.handle_json(request_json, &mut emit);
        serde_json::to_string(&response).unwrap_or_else(|_| "{\"ok\":false}".to_owned())
    }
}

/// Standalone cooperative-cancellation handle (`pnp-wasm`).
#[wasm_bindgen]
pub struct PnpCancelToken {
    token: CancelToken,
}

#[wasm_bindgen]
impl PnpCancelToken {
    /// Request cancellation.
    pub fn cancel(&self) {
        self.token.cancel();
    }

    /// Clear a previous cancellation request.
    pub fn reset(&self) {
        self.token.reset();
    }

    /// Whether cancellation is currently requested.
    #[wasm_bindgen(js_name = isCancelled)]
    pub fn is_cancelled(&self) -> bool {
        self.token.is_cancelled()
    }
}

/// Whether this build can initialize a rayon thread pool.
#[wasm_bindgen(js_name = threadsSupported)]
#[must_use]
pub fn threads_supported() -> bool {
    cfg!(all(feature = "threads", target_feature = "atomics"))
}

/// Initialize the `wasm-bindgen-rayon` thread pool (`SharedArrayBuffer` must be
/// available; the page needs cross-origin isolation).
///
/// `wasm-bindgen-rayon` already exports the `initThreadPool(numWorkers)`
/// binding, so re-export it instead of defining a second exported wrapper.
#[cfg(all(feature = "threads", target_feature = "atomics"))]
#[allow(unused_imports)] // exported by its own `#[wasm_bindgen(js_name = initThreadPool)]`
pub use wasm_bindgen_rayon::init_thread_pool;

/// Stub presented when the build has no multi-threaded `threads` support: the
/// returned promise rejects with an explanatory error instead of failing at the
/// JS export boundary.
#[cfg(not(all(feature = "threads", target_feature = "atomics")))]
#[wasm_bindgen(js_name = initThreadPool)]
pub fn init_thread_pool(_num_workers: usize) -> Result<js_sys::Promise, JsValue> {
    Err(JsValue::from_str(
        "pnp-wasm was built without the multi-threaded `threads` feature",
    ))
}

/// Wire version re-exported for JS callers.
#[wasm_bindgen(js_name = rpcVersion)]
#[must_use]
pub fn rpc_version() -> String {
    FRONTEND_RPC_VERSION.to_owned()
}
