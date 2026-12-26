//! Native filesystem and plugin-directory convenience wrappers (`native` feature).
//!
//! The core `slicer-frontend` session never reads files or spawns processes.
//! These helpers exist only for the `pnp_cli` transport adapter and are gated
//! behind the optional `native` feature.

use std::path::{Path, PathBuf};

use crate::protocol::{FrontendError, ModelPayload, SliceRequest};

/// Read a request JSON document from `path` or stdin when `path` is `None`/`-`.
pub fn read_request_bytes(path: Option<&Path>) -> Result<Vec<u8>, FrontendError> {
    match path {
        Some(path) if path.as_os_str() != "-" => std::fs::read(path).map_err(|error| {
            FrontendError::new(
                "invalid_request",
                format!("failed to read request {}: {error}", path.display()),
            )
        }),
        _ => {
            use std::io::Read as _;
            let mut bytes = Vec::new();
            std::io::stdin().read_to_end(&mut bytes).map_err(|error| {
                FrontendError::new(
                    "invalid_request",
                    format!("failed to read request from stdin: {error}"),
                )
            })?;
            Ok(bytes)
        }
    }
}

/// Load a model payload from a filesystem path.
pub fn model_payload_from_path(path: &Path) -> Result<ModelPayload, FrontendError> {
    let bytes = std::fs::read(path).map_err(|error| {
        FrontendError::new(
            "model_load",
            format!("failed to read model {}: {error}", path.display()),
        )
    })?;
    let format = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase);
    Ok(ModelPayload {
        bytes,
        label: Some(path.display().to_string()),
        format,
    })
}

/// Resolve a [`SliceRequest`] that carries a native `model_path` instead of
/// (or in addition to) in-memory bytes.
pub fn resolve_slice_model(request: &mut SliceRequest) -> Result<(), FrontendError> {
    if !request.model.bytes.is_empty() {
        return Ok(());
    }
    let Some(path) = request.model_path.as_deref() else {
        return Err(FrontendError::new(
            "invalid_request",
            "slice request carries neither model bytes nor model_path",
        ));
    };
    request.model = model_payload_from_path(Path::new(path))?;
    Ok(())
}

/// Ensure a directory exists, creating missing parents.
pub fn ensure_dir(path: &Path) -> Result<(), FrontendError> {
    std::fs::create_dir_all(path).map_err(|error| {
        FrontendError::new(
            "io",
            format!("failed to create directory {}: {error}", path.display()),
        )
    })
}

/// Resolve `dirs` relative to the current working directory for CLI adapters.
pub fn absolute_module_dirs(module_dirs: &[String]) -> Vec<PathBuf> {
    module_dirs.iter().map(PathBuf::from).collect()
}
