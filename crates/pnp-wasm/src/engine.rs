//! Transport-neutral in-memory engine wrapper around [`FrontendSession`].
//!
//! The same engine drives both the `wasm-bindgen` exports and native tests, so
//! the integrated-module slice path is exercised identically on the host and in
//! the browser bundle.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use slicer_config::{assemble_registry, ConfigSchemaRegistry, HostChannels, ModuleDeclaration};
use slicer_frontend::{
    ConfigSchemaDoc, FrontendError, FrontendEvent, FrontendResponse, FrontendSession,
};
use slicer_scheduler::{
    build_config_schema_doc, load_modules_from_roots_with_integrated, ConfigSchemaCapabilities,
    LoadModulesReport,
};

use crate::backend::IntegratedBackend;

/// Construct the canonical schema document and reconciled config registry from
/// the embedded integrated-module registrations.
fn build_session() -> Result<FrontendSession, FrontendError> {
    let registrations = slicer_integrated_modules::integrated_registrations();
    let report: LoadModulesReport = load_modules_from_roots_with_integrated(&[], &registrations)
        .map_err(|error| {
            FrontendError::new(
                "module_loading",
                format!(
                    "failed to load integrated modules from {}: {}",
                    error.path.display(),
                    error.message
                ),
            )
        })?;
    let doc = build_config_schema_doc(
        &report.modules,
        ConfigSchemaCapabilities {
            scad: cfg!(feature = "scad"),
        },
    );
    let registry = build_registry(&report.modules)?;
    let backend = IntegratedBackend::new(report);
    Ok(FrontendSession::new(doc)
        .with_registry(registry)
        .with_backend(Box::new(backend)))
}

fn build_registry(
    modules: &[slicer_scheduler::LoadedModule],
) -> Result<ConfigSchemaRegistry, FrontendError> {
    let declarations: Vec<ModuleDeclaration> = modules
        .iter()
        .map(|module| ModuleDeclaration {
            module_id: module.id().to_owned(),
            schema: module.config_schema().clone(),
            claim_exclusive_group: None,
        })
        .collect();
    let host = HostChannels::from_live();
    assemble_registry(&declarations, &host)
        .map(|outcome| outcome.registry)
        .map_err(|error| FrontendError::new("registry_assembly", error.to_string()))
}

/// Shareable cooperative-cancellation handle.
///
/// Clone it into a worker, or expose it to JS, and call [`CancelToken::cancel`]
/// to request cancellation of an in-flight or next slice. Reset with
/// [`CancelToken::reset`] before reusing the engine.
#[derive(Clone, Debug)]
pub struct CancelToken {
    flag: Arc<AtomicBool>,
}

impl CancelToken {
    fn new() -> Self {
        Self {
            flag: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Request cancellation.
    pub fn cancel(&self) {
        self.flag.store(true, Ordering::Relaxed);
    }

    /// Clear a previous cancellation request.
    pub fn reset(&self) {
        self.flag.store(false, Ordering::Relaxed);
    }

    /// Whether cancellation is currently requested.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::Relaxed)
    }

    fn shared(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.flag)
    }
}

/// In-memory `pnp-wasm` engine: integrated modules only, no filesystem or
/// external component host.
pub struct PnpEngine {
    session: FrontendSession,
    cancel: CancelToken,
}

impl PnpEngine {
    /// Build an engine with the full embedded integrated-module catalog.
    ///
    /// # Errors
    ///
    /// Returns a frontend error when embedded manifests or the reconciled
    /// config registry fail to load.
    pub fn new() -> Result<Self, FrontendError> {
        Ok(Self {
            session: build_session()?,
            cancel: CancelToken::new(),
        })
    }

    /// The engine's cancellation handle.
    #[must_use]
    pub fn cancel_token(&self) -> CancelToken {
        self.cancel.clone()
    }

    /// Request cancellation through the engine's own token.
    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    /// Clear a previous cancellation request.
    pub fn reset_cancel(&self) {
        self.cancel.reset();
    }

    /// Borrow the canonical schema document.
    #[must_use]
    pub fn schema_doc(&self) -> &ConfigSchemaDoc {
        self.session.schema_doc()
    }

    /// Parse and execute one JSON RPC request, forwarding streaming events to
    /// `emit`.
    pub fn handle_json(
        &mut self,
        request_json: &[u8],
        emit: &mut dyn FnMut(FrontendEvent),
    ) -> FrontendResponse {
        let cancel = self.cancel.shared();
        self.session.handle_json(request_json, emit, &cancel)
    }
}
