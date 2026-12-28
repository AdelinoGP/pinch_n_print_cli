//! Frozen preparation identity and owner-private transport failures.

#[cfg(feature = "wasmtime")]
use crate::host::HostExecutionContext;
use slicer_ir::{ModuleId, StageId};
pub use slicer_schema::preparation::PreparationInputError;
pub use slicer_schema::preparation::PreparationProjectionError;
use slicer_schema::preparation::{
    PreparationDeclaration, PreparationDeclarationError, PreparationTransportError,
};
use slicer_sdk::error::ModuleError;
use std::{fmt, sync::Arc};
#[cfg(feature = "wasmtime")]
use wasmtime::component::Component;
#[cfg(feature = "wasmtime")]
use wasmtime::{Engine, Store};

#[cfg(feature = "wasmtime")]
#[path = "preparation_bindings.rs"]
// The fixture-only re-exports make undocumented bindgen-generated members reachable.
// Keep this allowance on generated bindings, never on the authored public facade.
#[cfg_attr(feature = "preparation-test-fixtures", allow(missing_docs))]
mod preparation_bindings;
#[cfg(feature = "wasmtime")]
#[path = "preparation_host.rs"]
mod preparation_host;
#[path = "preparation_input.rs"]
mod preparation_input;
#[path = "preparation_native.rs"]
mod preparation_native;
#[path = "preparation_projection.rs"]
pub(crate) mod preparation_projection;
pub use preparation_projection::{
    CommittedPreparationProjection, PreparationDiagnosticAccounting, PreparationProjectionRequest,
};
#[cfg(feature = "wasmtime")]
#[path = "preparation_wasm.rs"]
mod preparation_wasm;
/// Real WIT plan lookup handler, exposed only for transport contract fixtures.
#[cfg(all(feature = "wasmtime", feature = "preparation-test-fixtures"))]
pub use preparation_bindings::perimeters::slicer::layer_preparation::plan_access::Host as WitPlanAccess;
/// Real WIT piece read and plan open handlers, plus their exact transport error.
#[cfg(all(feature = "wasmtime", feature = "preparation-test-fixtures"))]
pub use preparation_bindings::perimeters::slicer::layer_preparation::preparation_types::{
    HostPreparedPiece as WitPreparedPiece, HostPreparedPlanView as WitPreparedPlanView,
    PreparationError as WitPreparationError,
};
#[cfg(feature = "wasmtime")]
pub use preparation_host::PreparedHostState;
#[cfg(feature = "wasmtime")]
pub use preparation_host::{PreparationOutputData, PreparedPieceData, PreparedPlanViewData};
pub use preparation_input::{CommittedPreparationInputs, PreparationSelectionContext};
pub use preparation_native::{freeze_native, NativePreparationArtifact, PreparationInputData};

// The ordinary-dispatch stub registers these two interfaces on
// `Linker<HostExecutionContext>` and implements their host traits there.
#[cfg(feature = "wasmtime")]
pub(crate) use preparation_bindings::perimeters::slicer::layer_preparation::{
    plan_access, preparation_types,
};
#[cfg(feature = "wasmtime")]
pub(crate) use preparation_host::PreparationProjectionOutputData;

pub use crate::preparation_store::{
    PreparationOwner, PreparationPhase, PreparationTransaction, PreparedOwnerStore,
    PreparedPieceHandle, PreparedPlanHandle, PreparedPlanMetadata, StagedPreparation,
};

/// Failure at declaration, execution, transport, or publication boundaries.
#[derive(Debug)]
pub enum PreparationFailure {
    /// Declaration validation failed.
    Declaration(PreparationDeclarationError),
    /// Opaque transport access failed.
    Transport(PreparationTransportError),
    /// Committed input validation or a typed input read failed.
    Input(PreparationInputError),
    /// The module reported an execution failure.
    Module(ModuleError),
    /// Preparation execution trapped.
    Trap {
        /// Execution trap detail.
        detail: String,
    },
    /// The print authority was disposed.
    Disposed,
    /// An active operation prevents disposal.
    Busy,
    /// The owner does not match the print or artifact.
    InvalidOwner,
    /// Preparation has already started for this owner.
    AlreadyStarted,
    /// Publication validation rejected the staged plan.
    PublicationRejected {
        /// Publication rejection detail.
        detail: String,
    },
    /// The typed projection validator rejected a scene.
    ///
    /// Carried as a typed variant, not a detail prefix, so consumers never have
    /// to parse a formatted string to recognize a projection fault.
    ProjectionRejected {
        /// The rejected view.
        view: String,
        /// The validator's typed reason.
        error: PreparationProjectionError,
        /// Host-side field path that failed validation.
        field: String,
    },
}

impl fmt::Display for PreparationFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Declaration(error) => error.fmt(f),
            Self::Transport(error) => error.fmt(f),
            Self::Input(error) => error.fmt(f),
            Self::Module(error) => error.fmt(f),
            Self::Trap { detail } => write!(f, "preparation trap: {detail}"),
            Self::Disposed => f.write_str("preparation disposed"),
            Self::Busy => f.write_str("preparation busy"),
            Self::InvalidOwner => f.write_str("invalid preparation owner"),
            Self::AlreadyStarted => f.write_str("preparation already started"),
            Self::PublicationRejected { detail } => {
                write!(f, "preparation publication rejected: {detail}")
            }
            Self::ProjectionRejected { view, error, field } => {
                write!(
                    f,
                    "preparation projection rejected: view={view} error={error:?} field={field}"
                )
            }
        }
    }
}
impl std::error::Error for PreparationFailure {}

/// Selected artifact identity. Only declaration-validated adapters construct it.
pub struct FrozenPreparationBinding {
    module_id: ModuleId,
    stage_id: StageId,
    artifact_kind: String,
    artifact_identity: Arc<()>,
    declaration: Option<PreparationDeclaration>,
    native: Option<slicer_sdk::native::NativePreparedStageEntry>,
    native_plain: Option<slicer_sdk::native::NativeStageEntry>,
    #[cfg(feature = "wasmtime")]
    wasm: Option<preparation_wasm::FrozenWasmArtifact>,
}

impl FrozenPreparationBinding {
    /// Invoke a frozen WASM component in a fresh owner-bound store.
    #[cfg(feature = "wasmtime")]
    pub fn with_wasm_plan<R>(
        &self,
        owner: &PreparationOwner,
        ordinary_context: HostExecutionContext,
        call: impl FnOnce(&Component, &mut Store<PreparedHostState>) -> wasmtime::Result<R>,
    ) -> Result<R, PreparationFailure> {
        owner.originating_store()?.validate_owner(owner, self)?;
        let _guard = owner.active_guard()?;
        let artifact = self.wasm.as_ref().ok_or(PreparationFailure::InvalidOwner)?;
        let mut store = Store::new(
            &artifact.engine,
            PreparedHostState::for_binding(ordinary_context, owner.clone(), self),
        );
        call(&artifact.component, &mut store).map_err(|error| PreparationFailure::Trap {
            detail: error.to_string(),
        })
    }
    /// Return the selected module identity.
    pub fn module_id(&self) -> &ModuleId {
        &self.module_id
    }
    /// Return the selected stage identity.
    pub fn stage_id(&self) -> &StageId {
        &self.stage_id
    }
    /// Return the selected artifact kind.
    pub fn artifact_kind(&self) -> &str {
        &self.artifact_kind
    }
    /// Return the validated preparation declaration.
    pub fn declaration(&self) -> Option<&PreparationDeclaration> {
        self.declaration.as_ref()
    }
    pub(crate) fn artifact_identity(&self) -> Arc<()> {
        Arc::clone(&self.artifact_identity)
    }
}

#[cfg(test)]
pub(crate) fn test_binding() -> FrozenPreparationBinding {
    // exhaustive: FrozenPreparationBinding has no Default; the test constructor pins every binding field explicitly
    FrozenPreparationBinding {
        module_id: "test.module".into(),
        stage_id: "layer".into(),
        artifact_kind: "native".into(),
        artifact_identity: Arc::new(()),
        declaration: Some(PreparationDeclaration::new(
            slicer_schema::PREPARATION_INTERFACE,
            vec![],
            vec!["view".into()],
        )),
        native: None,
        native_plain: None,
        #[cfg(feature = "wasmtime")]
        wasm: None,
    }
}

/// Reject an external preparation artifact in an integrated-only build.
#[cfg(not(feature = "wasmtime"))]
pub fn freeze_wasm(
    module_id: ModuleId,
    _declaration: Option<PreparationDeclaration>,
    _engine: crate::instance::WasmEngine,
    _component: crate::instance::WasmComponent,
    _stage_id: StageId,
) -> Result<FrozenPreparationBinding, PreparationFailure> {
    Err(PreparationFailure::Trap {
        detail: format!(
            "external preparation module '{module_id}' requires the native `wasmtime` feature"
        ),
    })
}

/// Freeze one WASM artifact after typed validation of its declared preparation capability.
#[cfg(feature = "wasmtime")]
pub fn freeze_wasm(
    module_id: ModuleId,
    declaration: Option<PreparationDeclaration>,
    engine: Engine,
    component: Component,
    stage_id: StageId,
) -> Result<FrozenPreparationBinding, PreparationFailure> {
    use PreparationDeclarationError as D;
    let reject = |error| PreparationFailure::Declaration(error);
    if !Engine::same(&engine, component.engine()) {
        return Err(reject(D::IncompatibleExport(module_id)));
    }
    let exported = component
        .get_export_index(None, slicer_schema::PREPARATION_INTERFACE)
        .is_some();
    match (&declaration, exported) {
        (Some(_), false) => return Err(reject(D::MissingExport(module_id))),
        (None, true) => return Err(reject(D::UndeclaredExport(module_id))),
        (Some(declared), true)
            if format!("{}#prepare-print", declared.interface())
                != slicer_schema::PREPARATION_QUALIFIED_EXPORT =>
        {
            return Err(reject(D::IncompatibleExport(module_id)));
        }
        _ => {}
    }
    let stage = slicer_schema::STAGES
        .iter()
        .find(|stage| stage.stage_id == stage_id)
        .filter(|stage| stage.tier_id == slicer_schema::TIER_LAYER)
        .ok_or_else(|| reject(D::UnsupportedStage(module_id.clone())))?;
    let indices = preparation_wasm::validate_indices(&component, stage.wit_world, exported)
        .map_err(|_| reject(D::IncompatibleExport(module_id.clone())))?;
    Ok(FrozenPreparationBinding {
        module_id,
        stage_id: stage_id.clone(),
        artifact_kind: "wasm".into(),
        artifact_identity: Arc::new(()),
        declaration,
        native: None,
        native_plain: None,
        #[cfg(feature = "wasmtime")]
        wasm: Some(preparation_wasm::FrozenWasmArtifact {
            engine,
            component,
            stage_id,
            indices,
        }),
    })
}
