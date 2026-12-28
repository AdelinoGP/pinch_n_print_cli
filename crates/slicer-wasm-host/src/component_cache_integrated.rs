//! Integrated-host engine cache; external components are rejected.

use std::path::Path;
use std::sync::Arc;

use crate::instance::{WasmComponent, WasmEngine, WasmLoadError};

/// Return the process-global integrated engine placeholder.
#[must_use]
pub fn shared_engine(profile: bool) -> Arc<WasmEngine> {
    static ENGINE: std::sync::OnceLock<Arc<WasmEngine>> = std::sync::OnceLock::new();
    let _ = profile;
    Arc::clone(ENGINE.get_or_init(|| Arc::new(WasmEngine::new())))
}

/// Reject an external component with the integrated-host diagnostic.
pub fn cached_component(
    profile: bool,
    _path: &Path,
    bytes: &[u8],
) -> Result<Arc<WasmComponent>, WasmLoadError> {
    shared_engine(profile)
        .compile_component(bytes)
        .map(Arc::new)
}
