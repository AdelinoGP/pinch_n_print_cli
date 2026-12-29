//! Per-layer parallel executor contracts (TASK-031).
//!
//! This module defines the per-layer parallel execution contracts for running
//! all Tier-2 layer stages using rayon. Each layer gets its own `LayerArena`
//! for intermediate IR storage. Stages within each layer run sequentially,
//! but layers can be processed in parallel.

use std::fmt;
use std::sync::Arc;

use rayon::prelude::*;
use std::collections::{HashMap, HashSet};

use slicer_ir::{
    ConfigValue, ExPolygon, ExtrusionPath3D, ExtrusionRole, GCodeIR, GlobalLayer, InfillIR,
    LayerCollectionIR, LayerEntityIdGen, LayerStageCommit, ModuleId, PaintSemantic, PerimeterIR,
    Point2, Point3WithWidth, Polygon, PrintEntity, RegionKey, RegionMapIR, SeamPlanIR, SliceIR,
    StageId, SupportGeometryIR, SupportIR, SupportPlanIR, SurfaceClassificationIR,
    WallFeatureFlags,
};
use slicer_wasm_host::preparation::CommittedPreparationProjection;
use slicer_wasm_host::{
    CompiledModuleLive, LayerStageInput, LayerStageRunner, WasmComponent, WasmInstancePool,
};

use crate::instrumentation::{NoopInstrumentation, PipelineInstrumentation};
use crate::progress_events::ProgressEvent;
use crate::{
    Blackboard, BlackboardError, CompiledStage, ExecutionPlan, LayerArena, ModuleAccessAudit,
    STAGE_ORDER,
};
use slicer_core::algos::prepass_slice::LayerSliceError;

/// Base extruder; tool-resolution fallback so a region IDENTITY can never
/// enter the tool slot. When all four resolvers (paint_tool, spatial_tool,
/// variant_tool, modifier_tool) return `None`, we emit tool 0 (T0) rather
/// than the synthesized paint-variant IDENTITY stored in `region.region_id`.
/// Leaking the identity caused a 9.9 GiB OOM: `region_id as u32` produced
/// 2_664_076_552, driving `vec![0.0f32; max_tool+1]` in `emit.rs`.
const DEFAULT_TOOL: u64 = 0;

/// Sink for per-layer progress events (e.g. host-built-in paint-annotation
/// fallback warnings). Must be `Sync` because the per-layer executor fans out
/// across rayon worker threads.
pub trait LayerProgressSink {
    /// Record one progress event. Implementations must be thread-safe.
    fn record(&self, event: ProgressEvent);
}

/// A no-op `LayerProgressSink` used when callers don't want events.
pub struct NoopLayerProgressSink;

impl LayerProgressSink for NoopLayerProgressSink {
    fn record(&self, _event: ProgressEvent) {}
}

/// Top-level execution failure for the per-layer parallel executor.
#[derive(Debug, Clone, PartialEq)]
pub enum LayerExecutionError {
    /// Cooperative cancellation was requested by the slice caller.
    Cancelled,
    /// Fatal error in one layer (layer index included).
    FatalLayer {
        /// Layer that failed.
        layer_index: u32,
        /// Stage being executed.
        stage_id: StageId,
        /// Module that failed.
        module_id: ModuleId,
        /// Stable human-readable detail.
        message: String,
    },
    /// Blackboard commit failed.
    BlackboardCommit {
        /// Layer that failed to commit.
        layer_index: u32,
        /// Underlying blackboard failure.
        source: BlackboardError,
    },
    /// Rayon join failed (should never happen).
    ParallelJoin {
        /// Stable human-readable detail.
        message: String,
    },
    /// The host-built-in `Layer::Slice` stage failed.
    LayerSlice {
        /// Layer that failed.
        layer_index: u32,
        /// Underlying layer-slice failure.
        source: LayerSliceError,
    },
    /// An anchored entity contains a path point outside its declared Z contract.
    AnchoredGeometry {
        /// Entity whose committed path failed validation.
        local_id: u64,
        /// Stable validation detail.
        message: String,
    },
}

impl fmt::Display for LayerExecutionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => write!(f, "layer execution cancelled"),
            Self::FatalLayer {
                layer_index,
                stage_id,
                module_id,
                message,
            } => write!(
                f,
                "fatal layer execution failure at layer {layer_index} in {stage_id} for {module_id}: {message}"
            ),
            Self::BlackboardCommit {
                layer_index,
                source,
            } => write!(
                f,
                "blackboard commit failed for layer {layer_index}: {source}"
            ),
            Self::ParallelJoin { message } => {
                write!(f, "rayon parallel join failed: {message}")
            }
            Self::LayerSlice { layer_index, source } => write!(
                f,
                "built-in Layer::Slice failed at layer {layer_index}: {source}"
            ),
            Self::AnchoredGeometry { local_id, message } => {
                write!(f, "anchored entity {local_id} geometry validation failed: {message}")
            }
        }
    }
}

impl std::error::Error for LayerExecutionError {}

// LayerStageRunner trait is now defined in slicer-wasm-host::traits and re-exported
// from slicer_runtime via the transitional re-exports block in lib.rs (P83 Step 4c+4d).
// It takes CompiledModuleLive<'_> + LayerStageInput<'_> and returns
// Option<LayerStageCommit> (ADR-0020); the executor's `apply` performs the arena writes.

/// Executes the Tier-2 per-layer parallel pipeline using rayon with the
/// compatibility default tool selection (support and interface tool 0).
///
/// Layers are processed in parallel, but stages within each layer are sequential.
/// Each layer gets its own `LayerArena` that is freed when the layer completes.
/// Results are committed to the blackboard's write-once layer output slots.
pub fn execute_per_layer(
    plan: &ExecutionPlan,
    blackboard: &Blackboard,
    runner: &(dyn LayerStageRunner + Sync),
    wasm_handles: &HashMap<
        ModuleId,
        (
            Arc<WasmInstancePool>,
            Option<Arc<WasmComponent>>,
            Option<slicer_sdk::native::NativeStageEntry>,
        ),
    >,
) -> Result<Vec<LayerCollectionIR>, LayerExecutionError> {
    let (layers, _audits) = execute_per_layer_with_events(
        plan,
        blackboard,
        runner,
        &NoopLayerProgressSink,
        wasm_handles,
    )?;
    Ok(layers)
}

/// Like [`execute_per_layer`] but additionally routes per-layer progress
/// events (including host-built-in paint-annotation fallback warnings)
/// to `sink`. This compatibility wrapper intentionally uses tool 0 for both
/// support and interface paths; callers with configured selections must use
/// [`execute_per_layer_with_events_and_support_tools`].
///
/// Returns both the collected layer IRs and the runtime access audits from
/// all per-layer module executions (TASK-123b).
pub fn execute_per_layer_with_events(
    plan: &ExecutionPlan,
    blackboard: &Blackboard,
    runner: &(dyn LayerStageRunner + Sync),
    sink: &(dyn LayerProgressSink + Sync),
    wasm_handles: &HashMap<
        ModuleId,
        (
            Arc<WasmInstancePool>,
            Option<Arc<WasmComponent>>,
            Option<slicer_sdk::native::NativeStageEntry>,
        ),
    >,
) -> Result<(Vec<LayerCollectionIR>, Vec<ModuleAccessAudit>), LayerExecutionError> {
    execute_per_layer_with_events_and_support_tools(
        plan,
        blackboard,
        runner,
        sink,
        wasm_handles,
        SupportToolSelection::default(),
    )
}

/// Execute the ordinary per-layer worker and commit anchored events owned by
/// the same execution plan. The compatibility wrappers above intentionally do
/// not expose the additional collections.
pub fn execute_per_layer_with_anchored_events(
    plan: &ExecutionPlan,
    blackboard: &Blackboard,
    runner: &(dyn LayerStageRunner + Sync),
    sink: &(dyn LayerProgressSink + Sync),
    wasm_handles: &HashMap<
        ModuleId,
        (
            Arc<WasmInstancePool>,
            Option<Arc<WasmComponent>>,
            Option<slicer_sdk::native::NativeStageEntry>,
        ),
    >,
    anchored_entities: &[slicer_ir::AnchoredEntity],
) -> Result<
    (
        Vec<LayerCollectionIR>,
        Vec<ModuleAccessAudit>,
        Vec<slicer_ir::OrderedEventCollection>,
    ),
    LayerExecutionError,
> {
    let (committed, audits) = execute_per_layer_with_committed_anchored_events(
        plan,
        blackboard,
        runner,
        sink,
        wasm_handles,
        anchored_entities,
    )?;
    let mut layers = Vec::new();
    let mut collections = Vec::new();
    for event in committed {
        match event {
            CommittedLayerEvent::Anchored(collection) => collections.push(collection),
            CommittedLayerEvent::Model(layer) => layers.push(layer),
        }
    }
    Ok((layers, audits, collections))
}

/// One committed item in global-layer execution order.
///
/// `LayerCollectionIR` crossed clippy's `large_enum_variant` threshold when
/// packet 62 added its `point_annotations` side-table vector (216 → 240
/// bytes). Boxing the `Model` payload would churn every public
/// construction/destructure site (including the anchored-event tests) for no
/// real allocation win, so the variant shape stays as-is.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum CommittedLayerEvent {
    /// Planar work that executes before its anchor's ordinary model event.
    Anchored(slicer_ir::OrderedEventCollection),
    /// The ordinary model event for a global layer.
    Model(LayerCollectionIR),
}

/// Execute ordinary layers and return the structurally committed event stream.
///
/// Compatibility wrapper: threads anchored entities only. Support-tool
/// selection defaults to tool 0 for both support and interface paths,
/// instrumentation is a no-op, and the run is not cancellable. Callers with a
/// configured selection must use
/// [`execute_per_layer_with_committed_anchored_events_and_support_tools`];
/// callers needing instrumentation or cancellation must use
/// [`execute_per_layer_with_committed_anchored_events_instrumented`].
pub fn execute_per_layer_with_committed_anchored_events(
    plan: &ExecutionPlan,
    blackboard: &Blackboard,
    runner: &(dyn LayerStageRunner + Sync),
    sink: &(dyn LayerProgressSink + Sync),
    wasm_handles: &HashMap<
        ModuleId,
        (
            Arc<WasmInstancePool>,
            Option<Arc<WasmComponent>>,
            Option<slicer_sdk::native::NativeStageEntry>,
        ),
    >,
    anchored_entities: &[slicer_ir::AnchoredEntity],
) -> Result<(Vec<CommittedLayerEvent>, Vec<ModuleAccessAudit>), LayerExecutionError> {
    execute_per_layer_with_committed_anchored_events_and_support_tools(
        plan,
        blackboard,
        runner,
        sink,
        wasm_handles,
        SupportToolSelection::default(),
        anchored_entities,
    )
}

/// Like [`execute_per_layer_with_committed_anchored_events`] but also selects
/// the filament indices used for support and interface paths. Instrumentation
/// is a no-op and the run is not cancellable.
pub fn execute_per_layer_with_committed_anchored_events_and_support_tools(
    plan: &ExecutionPlan,
    blackboard: &Blackboard,
    runner: &(dyn LayerStageRunner + Sync),
    sink: &(dyn LayerProgressSink + Sync),
    wasm_handles: &HashMap<
        ModuleId,
        (
            Arc<WasmInstancePool>,
            Option<Arc<WasmComponent>>,
            Option<slicer_sdk::native::NativeStageEntry>,
        ),
    >,
    support_tools: SupportToolSelection,
    anchored_entities: &[slicer_ir::AnchoredEntity],
) -> Result<(Vec<CommittedLayerEvent>, Vec<ModuleAccessAudit>), LayerExecutionError> {
    execute_per_layer_with_committed_anchored_events_instrumented(
        plan,
        blackboard,
        runner,
        sink,
        &NoopInstrumentation,
        wasm_handles,
        support_tools,
        None,
        anchored_entities,
        None,
    )
}

/// Capability-complete committed-stream execution: threads anchored entities
/// together with support-tool selection, pipeline instrumentation, and the
/// cancellation flag. This is the real body; the two wrappers above fill in
/// defaults for the capabilities they do not expose.
pub(crate) fn execute_per_layer_with_committed_anchored_events_instrumented(
    plan: &ExecutionPlan,
    blackboard: &Blackboard,
    runner: &(dyn LayerStageRunner + Sync),
    sink: &(dyn LayerProgressSink + Sync),
    instrumentation: &(dyn PipelineInstrumentation + Sync),
    wasm_handles: &HashMap<
        ModuleId,
        (
            Arc<WasmInstancePool>,
            Option<Arc<WasmComponent>>,
            Option<slicer_sdk::native::NativeStageEntry>,
        ),
    >,
    support_tools: SupportToolSelection,
    cancel_flag: Option<&std::sync::atomic::AtomicBool>,
    anchored_entities: &[slicer_ir::AnchoredEntity],
    observer: Option<&dyn crate::preparation_lifecycle::PreparationLifecycleObserver>,
) -> Result<(Vec<CommittedLayerEvent>, Vec<ModuleAccessAudit>), LayerExecutionError> {
    let (layers, audits, mut producer_collections) =
        execute_per_layer_with_instrumentation_and_support_tools(
            plan,
            blackboard,
            runner,
            sink,
            instrumentation,
            wasm_handles,
            support_tools,
            cancel_flag,
            observer,
        )?;
    let mut layers = layers;
    append_same_z_entities(&mut layers, plan, anchored_entities)?;
    let (mut collections, _) = execute_anchored_event_collections_with_mode_and_feedrate(
        plan,
        anchored_entities,
        true,
        true,
        0.0,
        observer,
    )?;
    producer_collections
        .retain(|collection| !global_layer_is_raft(plan, collection.anchor_global_layer_index));
    collections.append(&mut producer_collections);
    collections.sort_by_key(|collection| collection.anchor_global_layer_index);
    let mut committed = Vec::with_capacity(layers.len() + collections.len());
    let mut collections = collections.into_iter().peekable();
    for layer in layers {
        while collections.peek().is_some_and(|collection| {
            collection.anchor_global_layer_index == layer.global_layer_index
        }) {
            committed.push(CommittedLayerEvent::Anchored(
                collections.next().expect("peeked anchored collection"),
            ));
        }
        committed.push(CommittedLayerEvent::Model(layer));
    }
    committed.extend(collections.map(CommittedLayerEvent::Anchored));
    Ok((committed, audits))
}

/// Promote the `LayerPlanIR` committed by prepass into the execution plan.
///
/// The plan is built before prepass runs (`global_layers` is empty) because the
/// layer schedule is decided by modules such as `layer-planner-default` during
/// prepass itself. Promotion also backfills each region's resolved config from
/// the committed `RegionMapIR` — see [`backfill_active_region_configs`] for why
/// the configs are not already present.
///
/// No-op when prepass committed no layer plan.
pub fn promote_global_layers(plan: &mut ExecutionPlan, blackboard: &Blackboard) {
    let Some(layer_plan) = blackboard.layer_plan() else {
        return;
    };
    let mut global_layers = layer_plan.global_layers.clone();
    if let Some(region_map) = blackboard.region_map() {
        backfill_active_region_configs(&mut global_layers, region_map);
    }
    plan.global_layers = Arc::new(global_layers);
}

/// True when `stage_id` is a module-backed schema Layer stage — the exact
/// roster slice the whole-print selection index is built from. Host-built-in
/// stages (e.g. `Layer::Slice`) and hand-built plans binding mock modules to
/// non-roster stages have no indexed pair by construction and keep the legacy
/// invoke path; they must not trip the internal-consistency fatal.
fn is_indexed_module_stage(stage_id: &StageId) -> bool {
    use slicer_wasm_host::selection::STAGES;
    STAGES.iter().any(|spec| {
        spec.stage_id == stage_id.as_str() && spec.tier_id == "layer" && !spec.wit_export.is_empty()
    })
}

/// Build and publish selection authority after late prepass and layer promotion.
/// No partial index is committed when any binding lacks exact config authority.
pub fn build_and_commit_layer_selection_index(
    plan: &ExecutionPlan,
    blackboard: &mut Blackboard,
    scoped_config: Option<&slicer_wasm_host::selection::ScopedConfigSources>,
) -> Result<(), slicer_ir::LayerStageError> {
    use slicer_wasm_host::selection::{
        build_layer_selection_index, LayerSelectionIndexInput, LayerSelectionModuleInput, STAGES,
    };

    let modules: Vec<_> = plan
        .per_layer_stages
        .iter()
        .filter(|stage| {
            STAGES
                .iter()
                .any(|spec| spec.stage_id == stage.stage_id.as_str() && spec.tier_id == "layer")
        })
        .flat_map(|stage| {
            stage
                .modules
                .iter()
                .map(|module| LayerSelectionModuleInput {
                    stage_id: stage.stage_id.as_str(),
                    module_id: module.module_id().as_str(),
                    claims: module.claims(),
                    paint_semantics: Some(module.region_split_semantics()),
                    invocation_config: module.config_view().as_ref(),
                })
        })
        .collect();
    let index = build_layer_selection_index(LayerSelectionIndexInput {
        stage_roster: STAGES,
        global_layers: plan.global_layers.as_slice(),
        modules: &modules,
        slices: blackboard
            .slice_ir()
            .map_or(&[], |slices| slices.as_slice()),
        region_map: blackboard.region_map().map(Arc::as_ref),
        support_plan: blackboard.support_plan().map(Arc::as_ref),
        // Blackboard has no committed whole-print perimeter product; arena
        // perimeters arrive later and use build-time source-key authority.
        perimeters: &[],
        scoped_config,
    })
    .map_err(|failure| slicer_ir::LayerStageError::FatalModule {
        stage_id: failure.stage_id,
        module_id: failure.module_id,
        message: failure.error.to_string(),
    })?;
    blackboard
        .commit_layer_selection_index(Arc::new(index))
        .map_err(|error| slicer_ir::LayerStageError::FatalModule {
            stage_id: StageId::from("Layer::Selection"),
            module_id: ModuleId::from("host"),
            message: error.to_string(),
        })
}

/// Backfill every `ActiveRegion.resolved_config` from the committed `RegionMapIR`.
///
/// `PrePass::LayerPlanning` runs before `PrePass::RegionMapping` (the latter's
/// slot dependency requires `LayerPlan`), so when `restore_layer_plan_configs`
/// reconstructs the configs the WIT proposal dropped, it has neither a region
/// map nor a prior layer plan to read. Every `ActiveRegion` is therefore
/// committed carrying `ResolvedConfig::default()`.
///
/// That default is what `module_claims_match_active_region` reads when routing
/// a region to a `support-family:<id>` module, so without this backfill every
/// region resolves to the `select_support_family(None, None)` fallback and only
/// the traditional family is ever routed anything.
///
/// This runs at plan promotion — after prepass, so `RegionMapIR` exists and
/// carries the authoritative *per-region* config, which is what the mixed
/// per-object family case needs. Threading the run config into
/// `PrePass::LayerPlanning` instead could only ever supply the global default.
///
/// Regions with no matching region-map entry are left untouched.
pub fn backfill_active_region_configs(
    global_layers: &mut [slicer_ir::slice_ir::GlobalLayer],
    region_map: &slicer_ir::RegionMapIR,
) {
    for layer in global_layers.iter_mut() {
        for region in layer.active_regions.iter_mut() {
            let config_id = config_for_region_smallest_chain(
                region_map,
                layer.index,
                &region.object_id,
                region.region_id,
            );
            if let Some(config_id) = config_id {
                region.resolved_config = region_map.config_for_raw(config_id).clone();
            }
        }
    }
}

/// Resolve a region's `ConfigId` in a `RegionMapIR`, tolerating painted regions.
///
/// Two-stage lookup: an exact hit on the empty-`variant_chain` `RegionKey`
/// first, else the entry with the **smallest** `variant_chain` among all
/// entries matching `(global_layer_index, object_id, region_id)`. Painted
/// regions are keyed by a non-empty `variant_chain`, so the exact lookup misses
/// them; taking the smallest chain rather than an arbitrary `HashMap` hit keeps
/// the choice deterministic across runs.
///
/// This is shared on purpose. [`backfill_active_region_configs`] uses it to
/// decide which `support-family:<id>` module a region is routed to, and
/// `commit_support_analysis_builtin` uses it to record
/// `SupportAnalysisIR.family_assignments`. When the two lookups diverged
/// (F-44), a painted tree region was routed to the tree planner but recorded as
/// `"traditional"`. Call this from both sites; do not reinline the fallback.
pub fn config_for_region_smallest_chain(
    region_map: &slicer_ir::RegionMapIR,
    global_layer_index: u32,
    object_id: &slicer_ir::slice_ir::ObjectId,
    region_id: slicer_ir::slice_ir::RegionId,
) -> Option<slicer_ir::slice_ir::ConfigId> {
    let exact = RegionKey {
        global_layer_index,
        object_id: object_id.clone(),
        region_id,
        variant_chain: Vec::new(),
    };
    region_map
        .entries
        .get(&exact)
        .map(|plan| plan.config)
        .or_else(|| {
            region_map
                .entries
                .iter()
                .filter(|(key, _)| {
                    key.global_layer_index == global_layer_index
                        && key.object_id == *object_id
                        && key.region_id == region_id
                })
                .min_by(|(a, _), (b, _)| a.variant_chain.cmp(&b.variant_chain))
                .map(|(_, plan)| plan.config)
        })
}

/// Where an [`slicer_ir::AnchoredEntity`] is executed.
///
/// The two variants are exhaustive and mutually exclusive: every anchored
/// entity takes exactly one route, so the partition computed by [`route_of`]
/// is total. Do not add a "neither" case — an entity that is not same-Z is by
/// definition a distinct anchored event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AnchoredRoute {
    /// Same-plane support: appended to the anchor layer's `ordered_entities`
    /// and printed as part of the ordinary model event.
    SameZLayerEntity,
    /// Physically distinct work below the anchor plane: executed as its own
    /// anchored `OrderedEventCollection`.
    AnchoredCollection,
}

/// Decide which route `entity` takes under `plan`.
///
/// Same-plane routing requires all three of: the `same-z-support` requesting
/// feature, a resolvable anchor layer, and planar geometry whose Z sits within
/// [`slicer_ir::AnchoredGeometryContract::COORDINATE_TOLERANCE_UNITS`] of that
/// anchor's Z. Anything else is a distinct anchored event.
fn route_of(entity: &slicer_ir::AnchoredEntity, plan: &ExecutionPlan) -> AnchoredRoute {
    if entity.provenance.requesting_feature != "same-z-support" {
        return AnchoredRoute::AnchoredCollection;
    }
    let Some(anchor) = plan
        .global_layers
        .iter()
        .find(|layer| layer.index == entity.anchor_global_layer_index)
    else {
        return AnchoredRoute::AnchoredCollection;
    };
    let same_plane = matches!(
        entity.geometry,
        slicer_ir::AnchoredGeometryContract::Planar { z }
            if (z - slicer_ir::mm_to_units(anchor.z)).abs()
                <= slicer_ir::AnchoredGeometryContract::COORDINATE_TOLERANCE_UNITS
    );
    if same_plane {
        AnchoredRoute::SameZLayerEntity
    } else {
        AnchoredRoute::AnchoredCollection
    }
}

fn append_same_z_entities(
    layers: &mut [LayerCollectionIR],
    plan: &ExecutionPlan,
    entities: &[slicer_ir::AnchoredEntity],
) -> Result<(), LayerExecutionError> {
    for entity in entities
        .iter()
        .filter(|entity| matches!(route_of(entity, plan), AnchoredRoute::SameZLayerEntity))
        .filter(|entity| !global_layer_is_raft(plan, entity.anchor_global_layer_index))
    {
        validate_anchored_entity(entity).map_err(|message| {
            LayerExecutionError::AnchoredGeometry {
                local_id: entity.local_id,
                message,
            }
        })?;
        let Some(layer) = layers
            .iter_mut()
            .find(|layer| layer.global_layer_index == entity.anchor_global_layer_index)
        else {
            continue;
        };
        let topo_order = layer.ordered_entities.len() as u32;
        layer
            .ordered_entities
            .push(anchored_entity_to_print_entity(entity, topo_order));
    }
    Ok(())
}

fn global_layer_is_raft(plan: &ExecutionPlan, global_layer_index: u32) -> bool {
    plan.global_layers
        .iter()
        .any(|layer| layer.index == global_layer_index && layer.is_raft)
}

/// Convert one [`slicer_ir::AnchoredEntity`] into the `PrintEntity` that
/// represents it inside a `LayerCollectionIR` row.
///
/// This is the single conversion used by both anchored routes: the same-Z route
/// ([`append_same_z_entities`], which appends into the anchor layer's ordinary
/// model row) and the synthesized off-grid row route
/// (`crate::anchored_rows::synthesize_anchored_rows`). `topo_order` is the
/// entity's position within the destination row's `ordered_entities`.
pub(crate) fn anchored_entity_to_print_entity(
    entity: &slicer_ir::AnchoredEntity,
    topo_order: u32,
) -> PrintEntity {
    PrintEntity {
        entity_id: entity.local_id,
        path: slicer_ir::ExtrusionPath3D {
            points: entity.path_points.clone(),
            role: entity.role.clone(),
            speed_factor: 1.0,
            tool_index: None,
            order_lock: None,
        },
        role: entity.role.clone(),
        region_key: RegionKey::default(),
        topo_order,
        tool_index: 0,
    }
}

/// Like [`execute_per_layer_with_events`] but selects the filament indices
/// used for support and interface paths.
pub fn execute_per_layer_with_events_and_support_tools(
    plan: &ExecutionPlan,
    blackboard: &Blackboard,
    runner: &(dyn LayerStageRunner + Sync),
    sink: &(dyn LayerProgressSink + Sync),
    wasm_handles: &HashMap<
        ModuleId,
        (
            Arc<WasmInstancePool>,
            Option<Arc<WasmComponent>>,
            Option<slicer_sdk::native::NativeStageEntry>,
        ),
    >,
    support_tools: SupportToolSelection,
) -> Result<(Vec<LayerCollectionIR>, Vec<ModuleAccessAudit>), LayerExecutionError> {
    let (layers, audits, _producer_collections) =
        execute_per_layer_with_instrumentation_and_support_tools(
            plan,
            blackboard,
            runner,
            sink,
            &NoopInstrumentation,
            wasm_handles,
            support_tools,
            None,
            None,
        )?;
    Ok((layers, audits))
}

/// Like [`execute_per_layer_with_events`] but additionally records timing,
/// memory, and DAG bracket calls into `instrumentation`. This compatibility
/// wrapper intentionally uses tool 0 for both support and interface paths;
/// callers with configured selections must use
/// [`execute_per_layer_with_instrumentation_and_support_tools`]. Pass
/// `&NoopInstrumentation` for zero-overhead behavior identical to the
/// non-instrumented variant.
pub fn execute_per_layer_with_instrumentation(
    plan: &ExecutionPlan,
    blackboard: &Blackboard,
    runner: &(dyn LayerStageRunner + Sync),
    sink: &(dyn LayerProgressSink + Sync),
    instrumentation: &(dyn PipelineInstrumentation + Sync),
    wasm_handles: &HashMap<
        ModuleId,
        (
            Arc<WasmInstancePool>,
            Option<Arc<WasmComponent>>,
            Option<slicer_sdk::native::NativeStageEntry>,
        ),
    >,
    cancel_flag: Option<&std::sync::atomic::AtomicBool>,
) -> Result<(Vec<LayerCollectionIR>, Vec<ModuleAccessAudit>), LayerExecutionError> {
    let (layers, audits, _producer_collections) =
        execute_per_layer_with_instrumentation_and_support_tools(
            plan,
            blackboard,
            runner,
            sink,
            instrumentation,
            wasm_handles,
            SupportToolSelection::default(),
            cancel_flag,
            None,
        )?;
    Ok((layers, audits))
}

pub(crate) fn execute_per_layer_with_instrumentation_and_support_tools(
    plan: &ExecutionPlan,
    blackboard: &Blackboard,
    runner: &(dyn LayerStageRunner + Sync),
    sink: &(dyn LayerProgressSink + Sync),
    instrumentation: &(dyn PipelineInstrumentation + Sync),
    wasm_handles: &HashMap<
        ModuleId,
        (
            Arc<WasmInstancePool>,
            Option<Arc<WasmComponent>>,
            Option<slicer_sdk::native::NativeStageEntry>,
        ),
    >,
    support_tools: SupportToolSelection,
    cancel_flag: Option<&std::sync::atomic::AtomicBool>,
    observer: Option<&dyn crate::preparation_lifecycle::PreparationLifecycleObserver>,
) -> Result<
    (
        Vec<LayerCollectionIR>,
        Vec<ModuleAccessAudit>,
        Vec<slicer_ir::OrderedEventCollection>,
    ),
    LayerExecutionError,
> {
    let global_layers = &plan.global_layers;

    use rayon::iter::ParallelIterator;
    let results: Result<
        Vec<(
            LayerCollectionIR,
            Vec<ModuleAccessAudit>,
            Vec<slicer_ir::OrderedEventCollection>,
        )>,
        LayerExecutionError,
    > = global_layers
        .par_iter()
        .map(|layer| {
            if cancel_flag.is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed)) {
                return Err(LayerExecutionError::Cancelled);
            }
            execute_single_layer(
                plan,
                blackboard,
                runner,
                sink,
                instrumentation,
                &[],
                layer,
                wasm_handles,
                support_tools,
                observer,
            )
        })
        .collect();

    match results {
        Ok(layer_results) => {
            let mut layer_irs = Vec::with_capacity(layer_results.len());
            let mut all_audits = Vec::new();
            let mut anchored_collections = Vec::new();
            for (layer_ir, audits, mut collections) in layer_results {
                all_audits.extend(audits);
                anchored_collections.append(&mut collections);
                layer_irs.push(layer_ir);
            }
            Ok((layer_irs, all_audits, anchored_collections))
        }
        Err(e) => Err(e),
    }
}

/// Execute all stages for a single layer sequentially, collecting runtime
/// access audits for each user module that produces output.
///
/// Returns the finalized `LayerCollectionIR`, access audits, and anchored event
/// collections committed during this layer's execution.
fn execute_single_layer(
    plan: &ExecutionPlan,
    blackboard: &Blackboard,
    runner: &(dyn LayerStageRunner + Sync),
    sink: &(dyn LayerProgressSink + Sync),
    instrumentation: &(dyn PipelineInstrumentation + Sync),
    required_semantics: &[PaintSemantic],
    layer: &GlobalLayer,
    wasm_handles: &HashMap<
        ModuleId,
        (
            Arc<WasmInstancePool>,
            Option<Arc<WasmComponent>>,
            Option<slicer_sdk::native::NativeStageEntry>,
        ),
    >,
    support_tools: SupportToolSelection,
    observer: Option<&dyn crate::preparation_lifecycle::PreparationLifecycleObserver>,
) -> Result<
    (
        LayerCollectionIR,
        Vec<ModuleAccessAudit>,
        Vec<slicer_ir::OrderedEventCollection>,
    ),
    LayerExecutionError,
> {
    instrumentation.on_layer_start(layer.index, layer.z);
    let result = execute_single_layer_inner(
        plan,
        blackboard,
        runner,
        sink,
        instrumentation,
        required_semantics,
        layer,
        wasm_handles,
        support_tools,
        observer,
    );
    instrumentation.on_layer_end(layer.index);
    result
}

#[derive(Clone, Copy)]
/// Per-run tool selection: the filament indices chosen for support and
/// interface paths, the per-feature filament selectors, plus the number of
/// tools the machine has configured.
pub struct SupportToolSelection {
    /// Filament index used for support paths.
    pub support_tool: u32,
    /// Filament index used for interface paths.
    pub interface_tool: u32,
    /// Canonical `support_interface_not_for_body` (`PrintConfig.cpp` coBool,
    /// default true): when true and the interface filament is explicitly
    /// configured, a support-body fallback that would land on the interface
    /// tool advances to the smallest configured tool that is not the
    /// interface tool. False permits the body to share the interface tool.
    /// Parsed in `crate::run::parse_support_tool_selection`; runtime-only
    /// like the support selectors, never a module-manifest key.
    pub support_interface_not_for_body: bool,
    /// Number of configured tools/filaments, minimum 1. Used to range-check a
    /// guest-authored [`slicer_ir::ExtrusionPath3D::tool_index`]: an authored
    /// index is honored only when it is `< tool_count`.
    pub tool_count: u32,
    /// Per-feature filament selectors (canonical `*_filament_id` family).
    /// `None` per field means inherit — the existing resolution decides.
    pub feature_filaments: FeatureFilamentSelection,
}

impl Default for SupportToolSelection {
    /// Tool 0 for support and interface, and a single-tool machine — the
    /// honest default for a context with no configured filament list. Written
    /// by hand rather than derived so `tool_count` cannot default to 0, which
    /// would silently reject every authored tool index.
    fn default() -> Self {
        Self {
            support_tool: 0,
            interface_tool: 0,
            support_interface_not_for_body: true,
            tool_count: 1,
            feature_filaments: FeatureFilamentSelection::default(),
        }
    }
}

/// Per-run filament selection for model features: the canonical
/// `*_filament_id` family (`sparse_infill_filament_id`,
/// `internal_solid_filament_id`, `top_surface_filament_id`,
/// `bottom_surface_filament_id`, `inner_wall_filament_id`,
/// `outer_wall_filament_id`; coInt, default 0 = Default/inherit).
/// Each field is the explicit 0-based tool when the run configured a
/// non-zero selector, and `None` when the key is 0/absent/invalid — inherit,
/// i.e. the existing paint/variant/spatial/modifier resolution decides.
/// Parsed from the raw config source beside [`SupportToolSelection`] (see
/// `crate::run::parse_support_tool_selection`); runtime-only like the
/// support selectors, never a module-manifest key.
#[derive(Debug, Clone, Copy, Default)]
pub struct FeatureFilamentSelection {
    /// Explicit tool for sparse infill, if configured.
    pub sparse: Option<u32>,
    /// Explicit tool for internal solid infill, if configured.
    pub internal_solid: Option<u32>,
    /// Explicit tool for top solid surfaces (and ironing), if configured.
    pub top_surface: Option<u32>,
    /// Explicit tool for bottom solid surfaces, if configured.
    pub bottom_surface: Option<u32>,
    /// Explicit tool for inner walls, if configured.
    pub inner_wall: Option<u32>,
    /// Explicit tool for outer walls, if configured.
    pub outer_wall: Option<u32>,
}

/// Prepare only the region projection consumed by the current layer export.
/// Stages that marshal only perimeter IR (or no region view at all) do not pay
/// for the corresponding derived-region allocation.
fn prepare_dispatch_region_views(arena: &mut LayerArena, stage_id: &str, blackboard: &Blackboard) {
    let surface = blackboard
        .surface_classification()
        .map(|classification| classification.as_ref());
    match stage_id {
        "Layer::Perimeters" => {
            arena.ensure_prepared_perimeter_source_regions(surface);
        }
        "Layer::Infill"
        | "Layer::Support"
        | "Layer::AnchoredEvents"
        | "Layer::SupportPostProcess" => {
            arena.ensure_prepared_regions(surface);
        }
        _ => {}
    }
}

/// Resolve indexed source identities against this call's actual ordinary views.
/// Unlike plain dispatch's explicit empty identity handles, an absent or
/// geometry-empty model view is not work for a prepared consumer. Non-model
/// contexts are themselves ordinary work and must not become model identities.
pub(crate) fn prepared_call_has_available_work(
    layer_index: u32,
    input: &LayerStageInput<'_>,
) -> bool {
    use slicer_wasm_host::selection::LayerTargetSource;

    let Some(selection) = input.selection else {
        return false;
    };
    selection.invoke
        && selection.targets.iter().any(|target| match &target.source {
            LayerTargetSource::Model { key, members } => {
                std::iter::once(key).chain(members).any(|member| {
                    member.global_layer_index == layer_index
                        && input.slice.is_some_and(|slice| {
                            slice.global_layer_index == layer_index
                                && slice.regions.iter().any(|region| {
                                    region.object_id == member.object_id
                                        && region.region_id == member.region_id
                                        && region.variant_chain == member.variant_chain
                                        && (!region.polygons.is_empty()
                                            || !region.infill_areas.is_empty()
                                            || region.nonplanar_surface.is_some())
                                })
                        })
                })
            }
            LayerTargetSource::SupportCarrier { .. } => true,
            LayerTargetSource::Raft { global_layer_index } => *global_layer_index == layer_index,
            LayerTargetSource::AnchoredStage { anchor_layer_index } => {
                *anchor_layer_index == layer_index
            }
        })
}

fn execute_single_layer_inner(
    plan: &ExecutionPlan,
    blackboard: &Blackboard,
    runner: &(dyn LayerStageRunner + Sync),
    sink: &(dyn LayerProgressSink + Sync),
    instrumentation: &(dyn PipelineInstrumentation + Sync),
    required_semantics: &[PaintSemantic],
    layer: &GlobalLayer,
    wasm_handles: &HashMap<
        ModuleId,
        (
            Arc<WasmInstancePool>,
            Option<Arc<WasmComponent>>,
            Option<slicer_sdk::native::NativeStageEntry>,
        ),
    >,
    support_tools: SupportToolSelection,
    observer: Option<&dyn crate::preparation_lifecycle::PreparationLifecycleObserver>,
) -> Result<
    (
        LayerCollectionIR,
        Vec<ModuleAccessAudit>,
        Vec<slicer_ir::OrderedEventCollection>,
    ),
    LayerExecutionError,
> {
    let mut audits = Vec::new();

    // Create an isolated LayerArena for this layer
    // Declared before the arena so its drop notification follows arena release,
    // including every error and unwind path after active module calls return.
    #[allow(clippy::needless_late_init)] // Declaration order defines the required drop order.
    let _arena_lifecycle;
    let mut arena = LayerArena::new();
    _arena_lifecycle = LayerArenaObservation::new(observer, layer.index);

    // Hydrate the per-layer arena's SliceIR slot from the prepass-committed
    // `Vec<SliceIR>` on the blackboard. Production paths run PrePass::Slice
    // first (via `commit_slice_builtin`), which commits the Vec<SliceIR>.
    // Test fixtures that bypass the prepass executor must call
    // `common::seed::seed_slice_ir` before `execute_per_layer`; a missing
    // commit surfaces as a hard `FatalLayer` error (spec §Commit 2).
    hydrate_slice_arena(&mut arena, blackboard, layer)?;

    // Execute stages sequentially in deterministic order.
    // Immediately before `Layer::PathOptimization` runs, freeze the assembled
    // `LayerCollectionIR.ordered_entities` into the arena so the path-
    // optimization commit path (and any downstream per-layer stage) can see
    // the same entity sequence that the host emitter will consume.
    for stage in &plan.per_layer_stages {
        prestage_layer_collection_if_path_optimization(
            &mut arena,
            stage,
            layer,
            blackboard,
            support_tools,
        );
        instrumentation.on_stage_start(&stage.stage_id, Some(layer.index));
        // Execute modules in topological order within each stage
        for module in &stage.modules {
            // Only module-backed schema Layer stages have indexed selection pairs.
            let selection = if is_indexed_module_stage(&stage.stage_id) {
                Some(
                    blackboard
                        .layer_selection_index()
                        .ok_or_else(|| slicer_ir::LayerStageError::FatalModule {
                            stage_id: stage.stage_id.clone(),
                            module_id: module.module_id().to_owned(),
                            message: "internal consistency: layer selection index is not committed"
                                .into(),
                        })
                        .and_then(|index| {
                            index
                                .selection_for(layer.index, module.module_id())
                                .ok_or_else(|| slicer_ir::LayerStageError::FatalModule {
                                    stage_id: stage.stage_id.clone(),
                                    module_id: module.module_id().to_owned(),
                                    message: format!(
                                        "internal consistency: layer selection is missing for layer {}",
                                        layer.index
                                    ),
                                })
                        })
                        .map_err(|error| LayerExecutionError::FatalLayer {
                            layer_index: layer.index,
                            stage_id: stage.stage_id.clone(),
                            module_id: module.module_id().to_owned(),
                            message: error.to_string(),
                        })?,
                )
            } else {
                None
            };
            // Skip before instrumentation so an ineligible module remains absent
            // from the instrumentation and audit log.
            if selection
                .as_ref()
                .is_some_and(|selection| !selection.invoke)
            {
                continue;
            }

            instrumentation.on_module_start(&stage.stage_id, Some(layer.index), module.module_id());

            // Build the IR-typed borrow structs for the new slicer-wasm-host trait boundary.
            // CompiledModuleLive borrows from CompiledModule for the duration of this call.
            let (instance_pool, wasm_component, native_entry) = wasm_handles
                .get(module.module_id().as_str())
                .map(|(p, c, e)| (Arc::clone(p), c.clone(), *e))
                .unwrap_or_else(|| (WasmInstancePool::placeholder(), None, None));
            let mut live_module = CompiledModuleLive::new(
                module.module_id(),
                instance_pool,
                wasm_component,
                module.claims(),
                Arc::clone(module.config_view()),
            );
            if let Some(entry) = native_entry {
                live_module = live_module.with_native_entry(entry);
            }
            prepare_dispatch_region_views(&mut arena, &stage.stage_id, blackboard);
            let prepared_regions = arena.prepared_regions();
            let prepared_perimeter_source_regions = arena.prepared_perimeter_source_regions();
            let input = LayerStageInput {
                selection,
                mesh: Arc::clone(blackboard.mesh()),
                paint_regions: None,
                seam_plan: blackboard.seam_plan().cloned(),
                support_plan: blackboard.support_plan().cloned(),
                region_map: blackboard.region_map().cloned(),
                slice: arena.slice(),
                perimeter: arena.perimeter(),
                layer_collection: arena.layer_collection(),
                surface_classification: blackboard.surface_classification().map(|a| a.as_ref()),
                prepared_regions,
                prepared_perimeter_source_regions,
                // Committed InfillIR is only marshalled into the
                // `prior-infill` parameter of `run-infill-postprocess`
                // (ADR-0028 Option 1b); every other stage gets `None`.
                infill: if stage.stage_id == "Layer::InfillPostProcess" {
                    arena.infill()
                } else {
                    None
                },
                // Committed SupportIR is only marshalled into the
                // `prior-support` parameter of `run-support-postprocess`
                // (ADR-0025 / layer-support-postprocess@2.0.0).
                support: if stage.stage_id == "Layer::SupportPostProcess" {
                    arena.support()
                } else {
                    None
                },
            };
            // Seam plan consulted by the perimeter arms of `apply` (ADR-0020).
            let seam_plan_ir_for_commit = blackboard.seam_plan().map(|arc| arc.as_ref());

            let run_result = runner.run_stage(&stage.stage_id, layer, &live_module, input);
            // Pull the wasm linear-memory sample for the just-completed call.
            // Returns (0, 0) for non-wasm runners (test mocks, host built-ins).
            let (wasm_before, wasm_after) = runner.last_wasm_mem_sample();
            // Fuel/scope marks (ADR-0055), drained before `on_module_end` so
            // `--profile-verbose` still has this call's fold to hang off the
            // `module_complete` that `on_module_end` emits. Both accessors
            // return empty/zero when profiling is off.
            instrumentation.on_module_profile(
                &stage.stage_id,
                Some(layer.index),
                module.module_id(),
                &runner.last_profile_marks(),
                runner.last_call_fuel(),
            );
            instrumentation.on_module_end(
                &stage.stage_id,
                Some(layer.index),
                module.module_id(),
                wasm_before,
                wasm_after,
            );
            let commit = match run_result {
                Ok(commit) => commit,
                Err(e) => {
                    let message = e.to_string();
                    instrumentation.on_module_error(
                        &stage.stage_id,
                        Some(layer.index),
                        module.module_id(),
                        &message,
                        true,
                    );
                    instrumentation.on_stage_end(&stage.stage_id, Some(layer.index));
                    return Err(LayerExecutionError::FatalLayer {
                        layer_index: layer.index,
                        stage_id: stage.stage_id.clone(),
                        module_id: module.module_id().to_owned(),
                        message,
                    });
                }
            };

            // Apply the invocation's per-stage commit (ADR-0020). `None` means it
            // committed nothing. `apply` owns the stage's own pre/post hooks —
            // entity-order proposal, seam back-fill, fill partition, anchor
            // stamping — so there is no replayed protocol here.
            if let Some(staged) = commit {
                let ctx = StageApplyContext {
                    stage_id: &stage.stage_id,
                    module_id: module.module_id().as_str(),
                    layer_index: layer.index,
                    seam_plan: seam_plan_ir_for_commit,
                    config_view: Some(module.config_view().as_ref()),
                    committed_slices: blackboard.slice_ir().map(|slices| slices.as_slice()),
                };
                if let Err(e) = apply(&mut arena, staged, &ctx) {
                    let message = e.to_string();
                    instrumentation.on_module_error(
                        &stage.stage_id,
                        Some(layer.index),
                        module.module_id(),
                        &message,
                        true,
                    );
                    instrumentation.on_stage_end(&stage.stage_id, Some(layer.index));
                    return Err(LayerExecutionError::FatalLayer {
                        layer_index: layer.index,
                        stage_id: stage.stage_id.clone(),
                        module_id: module.module_id().to_owned(),
                        message,
                    });
                }
            }

            let writes = ir_path_for_layer_stage(&stage.stage_id)
                .map(|p| vec![p])
                .unwrap_or_default();
            let runtime_reads = runner.last_runtime_reads();
            let batch_calls = runner.last_batch_calls();
            // Drain module log messages (already forwarded to the human `log`
            // facade inside the dispatcher; this clears the thread-local stash)
            // and forward each onto the structured stream as a `module_log`
            // event. Dropping them here is what made `--instrument-stderr`
            // blind to everything a module logged.
            for (level, message) in runner.last_log_messages() {
                instrumentation.on_module_log(
                    &stage.stage_id,
                    Some(layer.index),
                    module.module_id(),
                    &level,
                    &message,
                );
            }
            if !writes.is_empty() || !runtime_reads.is_empty() || !batch_calls.is_empty() {
                audits.push(ModuleAccessAudit {
                    module_id: module.module_id().to_owned(),
                    runtime_reads,
                    runtime_writes: writes,
                    batch_calls,
                    diagnostics: Vec::new(),
                });
            }
        }

        ensure_infill_slot_committed(&mut arena, &stage.stage_id);

        // Host-built-in paint-annotation runs at the `Layer::PaintRegionAnnotation`
        // stage (docs/04 §Full Lifecycle and docs/10 §Paint Region Resolution).
        // If a WASM module is registered for this stage, it handles the annotation
        // and the host handler is skipped.
        if stage.stage_id == "Layer::PaintRegionAnnotation" && stage.modules.is_empty() {
            let pa_module_id = "host:paint_annotator".to_string();
            instrumentation.on_module_start(&stage.stage_id, Some(layer.index), &pa_module_id);
            run_paint_annotation(
                blackboard,
                required_semantics,
                sink,
                &mut arena,
                layer,
                &stage.stage_id,
            )?;
            instrumentation.on_module_end(&stage.stage_id, Some(layer.index), &pa_module_id, 0, 0);
        }
        instrumentation.on_stage_end(&stage.stage_id, Some(layer.index));
    }

    // Safety-net: if no `Layer::PaintRegionAnnotation` stage was in the
    // execution plan (e.g. tests that construct plans by hand), run the host
    // annotator. Production plans always include this stage via
    // `build_execution_plan`, so this path is only exercised when the plan
    // is built outside the normal pipeline.
    let paint_annotation_ran = plan
        .per_layer_stages
        .iter()
        .any(|s| s.stage_id == "Layer::PaintRegionAnnotation");
    if !paint_annotation_ran {
        run_paint_annotation(
            blackboard,
            required_semantics,
            sink,
            &mut arena,
            layer,
            "Layer::PaintRegionAnnotation",
        )?;
    }

    // If `Layer::PathOptimization` pre-staged a LayerCollectionIR, take it and
    // append any guest-emitted tool changes accumulated during that stage.
    // Otherwise fall back to direct assembly from arena slots (stages without
    // a PathOptimization module, or tests that omit it).
    let mut layer_output = arena.take_layer_collection().unwrap_or_else(|| {
        let (ordered_entities, support_entity_identities) =
            assemble_ordered_entities_with_support_identities(
                layer.index,
                layer.is_raft,
                arena.perimeter(),
                arena.infill(),
                arena.support(),
                blackboard.region_map().map(|arc| arc.as_ref()),
                arena.slice(),
                support_tools,
            );
        LayerCollectionIR {
            global_layer_index: layer.index,
            z: layer.z,
            ordered_entities,
            support_entity_identities,
            ..Default::default()
        }
    });
    layer_output
        .tool_changes
        .extend(arena.take_deferred_tool_changes());
    layer_output
        .annotations
        .extend(arena.take_deferred_annotations());
    layer_output.z_hops.extend(arena.take_deferred_z_hops());
    layer_output
        .retracts
        .extend(
            arena
                .take_deferred_retracts()
                .into_iter()
                .map(|r| slicer_ir::TravelRetract {
                    after_entity_index: r.after_entity_index,
                    length: r.length,
                    speed: r.speed,
                    is_unretract: r.is_unretract,
                    mode: r.mode,
                }),
        );
    {
        let raw_travels = arena.take_deferred_travel_moves();
        let mapped: Vec<slicer_ir::TravelMove> = raw_travels
            .into_iter()
            .map(|m| slicer_ir::TravelMove {
                entity_id: layer_output
                    .ordered_entities
                    .get(m.after_entity_index as usize)
                    .map(|e| e.entity_id)
                    .unwrap_or(0),
                x: m.x,
                y: m.y,
                z: m.z,
                f: m.f,
            })
            .collect();
        layer_output.travel_moves.extend(mapped);
    }
    let anchored_collections = arena.take_anchored_event_collections().unwrap_or_default();
    if let Some(observer) = observer {
        observer.on_layer_arena(
            layer.index,
            crate::preparation_lifecycle::LayerArenaLifecycleStatus::Committed,
        );
    }
    Ok((layer_output, audits, anchored_collections))
}

struct LayerArenaObservation<'a> {
    observer: Option<&'a dyn crate::preparation_lifecycle::PreparationLifecycleObserver>,
    layer_index: u32,
}

impl<'a> LayerArenaObservation<'a> {
    fn new(
        observer: Option<&'a dyn crate::preparation_lifecycle::PreparationLifecycleObserver>,
        layer_index: u32,
    ) -> Self {
        if let Some(observer) = observer {
            observer.on_layer_arena(
                layer_index,
                crate::preparation_lifecycle::LayerArenaLifecycleStatus::Created,
            );
        }
        Self {
            observer,
            layer_index,
        }
    }
}

impl Drop for LayerArenaObservation<'_> {
    fn drop(&mut self) {
        if let Some(observer) = self.observer {
            observer.on_layer_arena(
                self.layer_index,
                crate::preparation_lifecycle::LayerArenaLifecycleStatus::Dropped,
            );
        }
    }
}

struct AnchoredHostObservation<'a>(
    Option<&'a dyn crate::preparation_lifecycle::PreparationLifecycleObserver>,
);

impl Drop for AnchoredHostObservation<'_> {
    fn drop(&mut self) {
        if let Some(observer) = self.0 {
            observer.on_anchored_host_closure(
                crate::preparation_lifecycle::AnchoredHostClosureStatus::Finished,
            );
        }
    }
}

/// Hydrate the per-layer arena's `SliceIR` slot from the prepass-committed
/// `Vec<SliceIR>` on the blackboard, unless already staged. Shared by
/// [`execute_single_layer_inner`] and [`execute_captured_stages`] (packet
/// 158) so the two per-layer entry points hydrate identically.
fn hydrate_slice_arena(
    arena: &mut LayerArena,
    blackboard: &Blackboard,
    layer: &GlobalLayer,
) -> Result<(), LayerExecutionError> {
    if arena.slice().is_some() {
        return Ok(());
    }
    let slice_vec = blackboard
        .slice_ir()
        .ok_or_else(|| LayerExecutionError::FatalLayer {
            layer_index: layer.index,
            stage_id: "PrePass::Slice".to_string(),
            module_id: "host:slice".to_string(),
            message: "blackboard slice_ir empty when Tier 2 started".to_string(),
        })?;
    let mut slice = slicer_ir::layer_index::find_slice(slice_vec, layer.index)
        .cloned()
        .ok_or_else(|| LayerExecutionError::FatalLayer {
            layer_index: layer.index,
            stage_id: "PrePass::Slice".to_string(),
            module_id: "host:slice".to_string(),
            message: format!("slice_ir Vec missing entry for layer index {}", layer.index),
        })?;
    // Production prepass already materializes modifier sub-regions. Retain the
    // footprint fallback for focused tests and callers that seed a pre-ticket-19
    // blackboard slice directly.
    stage_modifier_footprints(&mut slice, blackboard, layer);
    arena
        .set_slice(slice)
        .map_err(|_| LayerExecutionError::FatalLayer {
            layer_index: layer.index,
            stage_id: "PrePass::Slice".to_string(),
            module_id: "host:slice".to_string(),
            message: "slice arena slot already occupied".to_string(),
        })
}

/// Stage a modifier-footprint `SlicedRegion` for each non-support modifier
/// volume whose mesh cross-section at this layer's Z is non-empty (packet 132
/// follow-up 1). The footprint carries `region_id ==
/// MODIFIER_FOOTPRINT_REGION_ID`; `sync_perimeter_infill_areas_into_slice`
/// consumes it and mints the modifier sub-region. Support subtypes
/// (`support_enforcer` / `support_blocker`) are skipped — they flow through the
/// support path (`slice_modifier_volumes` / paint segmentation). This is a
/// no-op for objects without `modifier_volumes`.
fn stage_modifier_footprints(slice: &mut SliceIR, blackboard: &Blackboard, layer: &GlobalLayer) {
    let mesh = blackboard.mesh();
    for object in &mesh.objects {
        if slice.regions.iter().any(|region| {
            region.object_id == object.id && slicer_ir::is_modifier_namespace_id(region.region_id)
        }) {
            continue;
        }
        // Modifier volumes are sampled on the same plane as the object's
        // cross-section (canonical `compute_slice_z` samples the layer's band
        // midpoint). The band comes from the object's base regions, so this
        // stays in lockstep with `region_mapping`'s re-derivation of the same
        // footprint ids.
        let band = slice
            .regions
            .iter()
            .filter(|region| {
                region.object_id == object.id
                    && !slicer_ir::is_modifier_namespace_id(region.region_id)
            })
            .map(|region| region.effective_layer_height)
            .fold(0.0_f32, f32::max);
        let plane_z = slicer_core::algos::prepass_slice::layer_sample_plane_z_for_object(
            blackboard.region_map().map(|map| map.as_ref()),
            layer.index,
            &object.id,
            layer.z,
            band,
        )
        .unwrap_or_else(|_| slicer_core::algos::prepass_slice::layer_sample_plane_z(layer.z, band));
        let mut modifier_indices: Vec<usize> = (0..object.modifier_volumes.len()).collect();
        modifier_indices.sort_by_key(|&index| {
            (
                std::cmp::Reverse(object.modifier_volumes[index].priority),
                index,
            )
        });
        for modifier_index in modifier_indices {
            let mv = &object.modifier_volumes[modifier_index];
            // Skip support_* modifiers: those go through the existing support path.
            let is_support_modifier = match mv.kind() {
                slicer_ir::ModifierKind::ParameterModifier => false,
                slicer_ir::ModifierKind::NegativePart => false,
                slicer_ir::ModifierKind::SupportEnforcer => true,
                slicer_ir::ModifierKind::SupportBlocker => true,
            };
            if is_support_modifier {
                continue;
            }
            if mv.mesh.vertices.is_empty() || mv.mesh.indices.is_empty() {
                continue;
            }
            // Reuse the existing `slice_mesh_ex` path at the single layer plane.
            let polygons = match slicer_core::slice_mesh_ex(&mv.mesh, &[plane_z])
                .into_iter()
                .next()
            {
                Some(polys) => polys,
                None => continue,
            };
            // Empty cross-section ⇒ no footprint on that layer.
            if polygons.is_empty() {
                continue;
            }
            slice.regions.push(slicer_ir::SlicedRegion {
                object_id: object.id.clone(),
                region_id: crate::region_partition::MODIFIER_FOOTPRINT_REGION_ID,
                polygons,
                ..Default::default()
            });
        }
    }
}

/// Immediately before `Layer::PathOptimization` runs, freeze the assembled
/// `LayerCollectionIR.ordered_entities` into the arena so the
/// path-optimization commit path (and any downstream per-layer stage) can
/// see the same entity sequence the host emitter will consume. Shared by
/// [`execute_single_layer_inner`] and [`execute_captured_stages`] (packet 158).
fn prestage_layer_collection_if_path_optimization(
    arena: &mut LayerArena,
    stage: &CompiledStage,
    layer: &GlobalLayer,
    blackboard: &Blackboard,
    support_tools: SupportToolSelection,
) {
    if stage.stage_id != "Layer::PathOptimization" || arena.layer_collection().is_some() {
        return;
    }
    let (ordered_entities, support_entity_identities) =
        assemble_ordered_entities_with_support_identities(
            layer.index,
            layer.is_raft,
            arena.perimeter(),
            arena.infill(),
            arena.support(),
            blackboard.region_map().map(|arc| arc.as_ref()),
            arena.slice(),
            support_tools,
        );
    arena.set_layer_collection(LayerCollectionIR {
        global_layer_index: layer.index,
        z: layer.z,
        ordered_entities,
        support_entity_identities,
        ..Default::default()
    });
}

// ── Typed tap capture (packet 158) ─────────────────────────────────────────
//
// Request-gated, post-commit IR capture at the executor boundary. Runs only
// the scheduler dependency closure required to reach the furthest selected
// tap, then stops (docs/specs/visual-pipeline-debug.md "Dependency
// Closure"; ADR-0037). Scope for this packet is the `Layer::*` stages whose
// committed output is one of the four arena-owned IR types
// (`PerimeterIR`/`InfillIR`/`SupportIR`/`LayerCollectionIR`) reachable from
// [`apply`]; PrePass and G-code taps are out of scope here.

/// Per-layer stage IDs this packet supports as typed-capture taps. Mirrors
/// the `Layer::*` rows of the Stage Tap Inventory
/// (`docs/specs/visual-pipeline-debug.md`) whose source is an [`apply`]
/// commit boundary.
pub const SUPPORTED_TAP_STAGE_IDS: &[&str] = &[
    "Layer::Perimeters",
    "Layer::PerimetersPostProcess",
    "Layer::Infill",
    "Layer::InfillPostProcess",
    "Layer::Support",
    "Layer::SupportPostProcess",
    "Layer::PathOptimization",
];

// ── Blackboard-read tap capture (packet 161, Step 3) ───────────────────────
//
// A second, distinct tap family (ADR-0040 "three tap classes"): these taps
// source from the committed, whole-print `Vec<SliceIR>` Blackboard slot
// (`Blackboard::slice_ir`) rather than a per-layer `LayerArena` commit. They
// are read directly off a `Blackboard` obtained from
// `crate::run::prepare_prepass_context` — prepass only, no per-layer
// scheduler closure, no module dispatch, no `LayerStageRunner` involved (see
// [`execute_blackboard_taps`]).

/// SliceIR-family Blackboard-read taps this packet supports
/// (`docs/specs/visual-pipeline-debug.md` Stage Tap Inventory). All of them read
/// the same committed `Vec<SliceIR>` slot; the tap id is capture identity
/// only — it does not change which fields are cloned. `PrePass::SliceTransform`
/// and `PrePass::SlicePostProcess` are the pre/post pair for the same
/// post-edit annotation view (mirrors the `Layer::Perimeters`/`Layer::PerimetersPostProcess`
/// pairing in [`SUPPORTED_TAP_STAGE_IDS`]).
///
/// Packet 161 Step 4 adds five more Blackboard-read taps, each sourcing a
/// different prepass composite instead of `Vec<SliceIR>` (still validated
/// against the same committed `Vec<SliceIR>` layer universe — see
/// [`execute_blackboard_taps`]):
/// - `PrePass::MeshAnalysis` and `PrePass::OverhangAnnotation` both read the
///   committed `SurfaceClassificationIR` (`CapturedIr::SurfaceClassification`).
/// - `PrePass::SeamPlanning` reads the committed `SeamPlanIR`
///   (`CapturedIr::SeamPlan`).
/// - `PrePass::SupportGeometry` reads the committed `SupportGeometryIR` +
///   `SupportPlanIR` composite (`CapturedIr::SupportGeometry`).
/// - `PrePass::RegionMapping` reads the committed `RegionMapIR` retained
///   alongside the whole-print `Vec<SliceIR>` for a render-time join
///   (`CapturedIr::RegionMapping`).
pub const BLACKBOARD_TAP_STAGE_IDS: &[&str] = &[
    "Layer::Slice",
    "PrePass::SliceTransform",
    "PrePass::SlicePostProcess",
    "PrePass::PaintSegmentation",
    "Layer::PaintRegionAnnotation",
    "PrePass::MeshAnalysis",
    "PrePass::OverhangAnnotation",
    "PrePass::SeamPlanning",
    "PrePass::SupportGeometry",
    "PrePass::RegionMapping",
];

/// PostPass whole-print taps (ADR-0040 "three tap classes", packet 161 Step
/// 5): the third tap class. Unlike [`SUPPORTED_TAP_STAGE_IDS`] (bounded
/// per-layer arena closure) and [`BLACKBOARD_TAP_STAGE_IDS`] (prepass-only,
/// already-committed reads), these two taps source from driving the *whole*
/// per-layer -> finalization -> postpass pipeline prefix — every stage,
/// every layer — via [`crate::postpass::execute_postpass_with_capture`]'s
/// optional `PostPassCapture` sink:
/// - `PostPass::LayerFinalization` reads the finalized, travel-reconciled
///   `Vec<LayerCollectionIR>` (`CapturedIr::LayerFinalization`) — the same
///   stage id the scheduler already assigns the module-based finalization
///   stage (`ExecutionPlan::layer_finalization_stage`).
/// - `PostPass::GCodeEmit` reads the initially emitted `GCodeIR`
///   (`CapturedIr::GCodeEmit`), before any `GCodePostProcess` module runs —
///   the same stage id `execute_postpass_with_capture` already uses to
///   instrument the host-built-in emission stage.
///
/// A request selecting either tap pays the cost of the whole print (not a
/// truncated per-layer closure): `pnp-cli`'s visual-debug command records
/// this as a documented whole-print closure deviation in the manifest's
/// `executed_stage_ids`/`executed_layer_indices` rather than silently
/// pretending it only ran the requested layers.
pub const POSTPASS_TAP_STAGE_IDS: &[&str] = &["PostPass::LayerFinalization", "PostPass::GCodeEmit"];

/// The pinned IR schema string for `CapturedIr::PreparationProjection`.
///
/// Packet 06 owns the projection DTO contract (`1.0.0`); the bundle request
/// schema (`1.4.0`) is a separate axis. `pnp-cli` reuses this constant so the
/// runtime variant and the bundle writer cannot drift apart.
pub const PREPARATION_PROJECTION_SCHEMA_VERSION: &str = "1.0.0";

/// A renderer-owned, post-commit IR snapshot. Always an owned clone taken
/// immediately after [`apply`] returns `Ok` — never a borrow into
/// `LayerArena` (ADR-0037).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(tag = "kind", content = "value")]
pub enum CapturedIr {
    /// Shared, post-Ready whole-print diagnostics, independent of private plans.
    PreparationProjection(
        #[serde(serialize_with = "serialize_preparation_projection")]
        Arc<CommittedPreparationProjection>,
    ),
    /// `Layer::Perimeters` / `Layer::PerimetersPostProcess` commit.
    Perimeter(PerimeterIR),
    /// `Layer::Infill` / `Layer::InfillPostProcess` commit.
    Infill(InfillIR),
    /// `Layer::Support` / `Layer::SupportPostProcess` commit.
    Support(SupportIR),
    /// `Layer::PathOptimization` commit.
    LayerCollection(LayerCollectionIR),
    /// Blackboard-read SliceIR-family tap (packet 161, Step 3): one
    /// whole-print `SliceIR` entry, selected by `global_layer_index`, from
    /// the committed `Vec<SliceIR>` Blackboard slot. Covers
    /// `Layer::Slice`, `PrePass::SliceTransform`,
    /// `PrePass::SlicePostProcess`, `PrePass::PaintSegmentation` and
    /// `Layer::PaintRegionAnnotation` (see
    /// [`BLACKBOARD_TAP_STAGE_IDS`]).
    Slice(SliceIR),
    /// Blackboard-read composite tap (packet 161, Step 4): the whole-print
    /// committed `SurfaceClassificationIR`, unfiltered by layer (its
    /// `overhang_quartile_polygons` field stays keyed by object id first, then
    /// global layer index in the captured payload for the renderer to filter at
    /// render time).
    /// Covers `PrePass::MeshAnalysis` and `PrePass::OverhangAnnotation`.
    SurfaceClassification(SurfaceClassificationIR),
    /// Blackboard-read tap (packet 161, Step 4): the whole-print committed
    /// `SeamPlanIR`. Covers `PrePass::SeamPlanning`.
    SeamPlan(SeamPlanIR),
    /// Blackboard-read composite tap (packet 161, Step 4): the committed
    /// `SupportGeometryIR` (coarse outlines) paired with the committed
    /// `SupportPlanIR` (planned branch geometry) — both prepass artifacts
    /// documented as `PrePass::SupportGeometry`'s source
    /// (`docs/specs/visual-pipeline-debug.md` Stage Tap Inventory).
    SupportGeometry {
        /// Coarse support outline IR.
        geometry: SupportGeometryIR,
        /// Planned branch-geometry IR.
        plan: SupportPlanIR,
    },
    /// Blackboard-read composite tap (packet 161, Step 4): the committed
    /// `RegionMapIR` retained alongside the whole-print `Vec<SliceIR>` for
    /// the renderer to join by `RegionKey` at render time (Step 6) — this
    /// capture step performs no join. Covers `PrePass::RegionMapping`.
    RegionMapping {
        /// Region-to-dispatch mapping IR.
        region_map: RegionMapIR,
        /// Whole-print slice IR, retained for the render-time join.
        slice_ir: Vec<SliceIR>,
    },
    /// PostPass whole-print capture (packet 161, Step 5): the finalized,
    /// travel-reconciled `Vec<LayerCollectionIR>` fed into G-code emission,
    /// captured unfiltered by layer (mirrors `RegionMapping`'s
    /// whole-composite-then-render-time-filter pattern) — the renderer
    /// selects the request's chosen layers at render time (Step 6). Covers
    /// `PostPass::LayerFinalization`.
    LayerFinalization(Vec<LayerCollectionIR>),
    /// PostPass whole-print capture (packet 161, Step 5): the `GCodeIR` as
    /// initially emitted, before any `GCodePostProcess` module runs. Covers
    /// `PostPass::GCodeEmit`.
    GCodeEmit(GCodeIR),
}

fn serialize_preparation_projection<S>(
    projection: &Arc<CommittedPreparationProjection>,
    serializer: S,
) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    serde::Serialize::serialize(projection.scene(), serializer)
}

impl CapturedIr {
    /// The captured IR type's own `schema_version`, formatted `MAJOR.MINOR.PATCH`.
    ///
    /// For the two composite variants (`SupportGeometry`, `RegionMapping`)
    /// this reports the primary IR's version (`SupportGeometryIR`,
    /// `RegionMapIR` respectively) — the secondary IR's own
    /// `schema_version` field is still directly inspectable on the captured
    /// struct itself. `LayerFinalization` reports its first layer's
    /// `schema_version` (falling back to
    /// `slicer_ir::CURRENT_LAYER_COLLECTION_IR_SCHEMA_VERSION` for an empty
    /// print, which never occurs downstream of a real capture) since
    /// `LayerCollectionIR`'s schema version is not print-wide state.
    pub fn schema_version_string(&self) -> String {
        let v = match self {
            Self::PreparationProjection(_) => {
                return PREPARATION_PROJECTION_SCHEMA_VERSION.into();
            }
            Self::Perimeter(ir) => ir.schema_version,
            Self::Infill(ir) => ir.schema_version,
            Self::Support(ir) => ir.schema_version,
            Self::LayerCollection(ir) => ir.schema_version,
            Self::Slice(ir) => ir.schema_version,
            Self::SurfaceClassification(ir) => ir.schema_version,
            Self::SeamPlan(ir) => ir.schema_version,
            Self::SupportGeometry { geometry, .. } => geometry.schema_version,
            Self::RegionMapping { region_map, .. } => region_map.schema_version,
            Self::LayerFinalization(layers) => layers
                .first()
                .map(|l| l.schema_version)
                .unwrap_or(slicer_ir::CURRENT_LAYER_COLLECTION_IR_SCHEMA_VERSION),
            Self::GCodeEmit(ir) => ir.schema_version,
        };
        format!("{}.{}.{}", v.major, v.minor, v.patch)
    }
}

/// One typed tap capture: the requested stage's committed IR for one layer.
#[derive(Debug, Clone, PartialEq)]
pub struct StageCapture {
    /// The tap (per-layer stage id) this capture was taken at.
    pub stage_id: StageId,
    /// Global layer index this capture belongs to.
    pub layer_index: u32,
    /// Layer Z (mm) at capture time.
    pub layer_z: f32,
    /// The renderer-owned captured IR.
    pub ir: CapturedIr,
}

/// A layer the closure executed for a genuine, real scheduler-fixed-order
/// correctness dependency even though it was not in the request's selected
/// layer set: executed, not rendered/retained (docs/specs/
/// visual-pipeline-debug.md "Dependency Closure"). No tap in
/// `SUPPORTED_TAP_STAGE_IDS` has such a dependency today (Tier 2 per-layer
/// work is cross-layer-independent — see [`execute_captured_stages`]), so
/// this never appears in practice; it exists so a future tap that does need
/// one reports a specific, real reason here instead of the closure silently
/// running every layer.
#[derive(Debug, Clone, PartialEq)]
pub struct LayerExpansion {
    /// The layer that was executed but not captured.
    pub layer_index: u32,
    /// Human-readable reason it was required.
    pub reason: String,
}

/// Request for [`execute_captured_stages`]: the taps (per-layer stage ids)
/// and layers a visual-debug request selected. Both must be validated
/// (non-empty, resolvable) by the caller before matching against the plan;
/// [`execute_captured_stages`] performs the plan-relative validation itself
/// and fails closed rather than executing a partial closure.
#[derive(Debug, Clone)]
pub struct CaptureRequest {
    /// Selected taps, as per-layer stage ids (see [`SUPPORTED_TAP_STAGE_IDS`]).
    pub stage_ids: Vec<StageId>,
    /// Selected global layer indices.
    pub layer_indices: Vec<u32>,
}

/// Successful output of [`execute_captured_stages`].
#[derive(Debug, Clone, Default)]
pub struct CaptureOutput {
    /// Retained typed captures, one per requested (tap, layer) pair,
    /// deterministically ordered by (`STAGE_ORDER` position, layer_index).
    pub captures: Vec<StageCapture>,
    /// Layers executed for correctness but not captured, ordered by
    /// layer_index.
    pub expansions: Vec<LayerExpansion>,
    /// The truncated per-layer stage closure that actually ran, in fixed
    /// `STAGE_ORDER` order — the prerequisite stages through and including
    /// the furthest selected tap, and nothing after it.
    pub closure_stage_ids: Vec<StageId>,
    /// Global layer indices the closure actually ran the truncated stage
    /// sequence for, ascending (follow-up fix: layer-skip). Equal to the
    /// request's validated, plan-applicable `layer_indices` — a non-selected
    /// layer never appears here because it was never executed (see
    /// [`execute_captured_stages`]).
    pub executed_layer_indices: Vec<u32>,
}

/// Failure modes specific to typed tap capture (packet 158). Every variant
/// fails outright — never a partial success (docs/specs/
/// visual-pipeline-debug.md Success Criterion 2).
#[derive(Debug, Clone, PartialEq)]
pub enum CaptureExecutionError {
    /// A requested tap is not a supported, documented tap.
    UnknownTap {
        /// The offending tap name, verbatim from the request.
        tap: String,
    },
    /// No requested layer index resolves to a real layer in the plan.
    NoApplicableLayer,
    /// A requested tap's source IR was unavailable at its documented
    /// commit boundary (e.g. no module bound to that stage in this plan).
    TapSourceUnavailable {
        /// The tap whose source was unavailable.
        stage_id: StageId,
        /// The layer at which it was unavailable.
        layer_index: u32,
    },
    /// The underlying per-layer executor failed.
    Layer(LayerExecutionError),
}

impl fmt::Display for CaptureExecutionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownTap { tap } => write!(f, "unsupported visual-debug tap: '{tap}'"),
            Self::NoApplicableLayer => write!(
                f,
                "no requested layer applies to this plan; nothing to capture"
            ),
            Self::TapSourceUnavailable {
                stage_id,
                layer_index,
            } => write!(
                f,
                "tap '{stage_id}' source IR unavailable at layer {layer_index}: \
                 no module committed it at its documented boundary"
            ),
            Self::Layer(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for CaptureExecutionError {}

impl From<LayerExecutionError> for CaptureExecutionError {
    fn from(e: LayerExecutionError) -> Self {
        Self::Layer(e)
    }
}

fn capture_ir_for_stage(stage_id: &str, arena: &LayerArena) -> Option<CapturedIr> {
    match stage_id {
        "Layer::Perimeters" | "Layer::PerimetersPostProcess" => {
            arena.perimeter().cloned().map(CapturedIr::Perimeter)
        }
        "Layer::Infill" | "Layer::InfillPostProcess" => {
            arena.infill().cloned().map(CapturedIr::Infill)
        }
        "Layer::Support" | "Layer::SupportPostProcess" => {
            arena.support().cloned().map(CapturedIr::Support)
        }
        "Layer::PathOptimization" => arena
            .layer_collection()
            .cloned()
            .map(CapturedIr::LayerCollection),
        _ => None,
    }
}

/// Commit an empty `InfillIR` when the `Layer::InfillPostProcess` stage ran
/// without any module committing the arena slot.
///
/// Modules legitimately return no commit when a layer carries no infill work
/// (walls-only tip layers, empty plans). `Layer::InfillPostProcess` is still
/// the documented boundary for the final [`slicer_ir::InfillIR`], so the slot
/// is committed empty-but-present here — the same always-commit discipline as
/// [`prestage_layer_collection_if_path_optimization`] — and its typed tap
/// captures the empty IR instead of failing. Slots of other stages and
/// already-committed slots are untouched.
fn ensure_infill_slot_committed(arena: &mut LayerArena, stage_id: &str) {
    if stage_id != "Layer::InfillPostProcess" || arena.infill().is_some() {
        return;
    }
    // Unoccupied (checked above) and write-once: cannot collide.
    let _ = arena.set_infill(slicer_ir::InfillIR::default());
}

/// Request-gated, typed post-stage capture at the executor boundary
/// (packet 158), using the compatibility default tool selection (support and
/// interface tool 0).
///
/// Executes only the scheduler dependency closure required to reach the
/// furthest tap in `request.stage_ids`: `plan.per_layer_stages` is
/// truncated (in fixed `STAGE_ORDER` order) to the prerequisite stages
/// through and including that tap; nothing after it runs. That truncated
/// closure runs ONLY for layers in `request.layer_indices` — Tier 2
/// per-layer work has no cross-layer dependency for the `Layer::*` stages
/// this packet supports (docs/01_system_architecture.md "Tier 2 —
/// Per-Layer": "Each layer runs independently. Layers share no mutable
/// state. The Blackboard is read-only during this tier."), so a
/// non-selected layer is never required for correctness in this closure's
/// scope and is not executed at all — no arena is created, no module is
/// invoked, no `apply` call runs. [`CaptureOutput::expansions`] therefore
/// stays empty for every request today; the type is retained so a future
/// tap with a genuine, real correctness dependency can report a
/// specifically-worded [`LayerExpansion`] rather than the closure silently
/// over-running.
///
/// A capture is taken immediately after [`apply`] returns `Ok` for a
/// requested (tap, layer) pair — a post-commit, renderer-owned clone, never
/// a borrow into `LayerArena` (ADR-0037). `Layer::InfillPostProcess`'s slot
/// is always committed at its stage boundary (an empty `InfillIR` when no
/// module contributed — see [`ensure_infill_slot_committed`]), so its tap
/// captures empty-but-present IR on work-free layers. For a tap whose slot is
/// genuinely never committed (e.g. `Layer::Support` with support disabled)
/// the whole call fails with [`CaptureExecutionError::TapSourceUnavailable`]
/// rather than returning a partial bundle.
pub fn execute_captured_stages(
    plan: &ExecutionPlan,
    blackboard: &Blackboard,
    runner: &(dyn LayerStageRunner + Sync),
    wasm_handles: &HashMap<
        ModuleId,
        (
            Arc<WasmInstancePool>,
            Option<Arc<WasmComponent>>,
            Option<slicer_sdk::native::NativeStageEntry>,
        ),
    >,
    request: &CaptureRequest,
) -> Result<CaptureOutput, CaptureExecutionError> {
    execute_captured_stages_with_support_tools(
        plan,
        blackboard,
        runner,
        wasm_handles,
        SupportToolSelection::default(),
        request,
    )
}

/// Like [`execute_captured_stages`] but selects the filament indices used for
/// support and interface paths.
pub fn execute_captured_stages_with_support_tools(
    plan: &ExecutionPlan,
    blackboard: &Blackboard,
    runner: &(dyn LayerStageRunner + Sync),
    wasm_handles: &HashMap<
        ModuleId,
        (
            Arc<WasmInstancePool>,
            Option<Arc<WasmComponent>>,
            Option<slicer_sdk::native::NativeStageEntry>,
        ),
    >,
    support_tools: SupportToolSelection,
    request: &CaptureRequest,
) -> Result<CaptureOutput, CaptureExecutionError> {
    crate::capture_observability::record_capture_invocation();
    for tap in &request.stage_ids {
        if !SUPPORTED_TAP_STAGE_IDS.contains(&tap.as_str()) {
            return Err(CaptureExecutionError::UnknownTap { tap: tap.clone() });
        }
    }
    if request.stage_ids.is_empty() {
        return Ok(CaptureOutput::default());
    }

    let real_layer_indices: HashSet<u32> = plan.global_layers.iter().map(|l| l.index).collect();
    let applicable: HashSet<u32> = request
        .layer_indices
        .iter()
        .copied()
        .filter(|i| real_layer_indices.contains(i))
        .collect();
    if applicable.is_empty() {
        return Err(CaptureExecutionError::NoApplicableLayer);
    }

    let requested: HashSet<&str> = request.stage_ids.iter().map(|s| s.as_str()).collect();
    let Some(furthest_idx) = plan
        .per_layer_stages
        .iter()
        .rposition(|s| requested.contains(s.stage_id.as_str()))
    else {
        // None of the (validated, documented) requested taps have any
        // module bound to their stage in this plan — their source can
        // never become available in this closure.
        let mut missing_taps: Vec<&String> = request.stage_ids.iter().collect();
        missing_taps.sort();
        return Err(CaptureExecutionError::TapSourceUnavailable {
            stage_id: missing_taps[0].clone(),
            layer_index: *applicable.iter().min().expect("applicable is non-empty"),
        });
    };
    let truncated_stages = &plan.per_layer_stages[..=furthest_idx];
    let closure_stage_ids: Vec<StageId> = truncated_stages
        .iter()
        .map(|s| s.stage_id.clone())
        .collect();

    // Only the requested (applicable) layers ever execute the closure — see
    // the "no cross-layer dependency" note on this function's doc comment.
    // A non-selected layer is skipped entirely, not merely un-retained.
    let mut sorted_layers: Vec<&GlobalLayer> = plan
        .global_layers
        .iter()
        .filter(|l| applicable.contains(&l.index))
        .collect();
    sorted_layers.sort_by_key(|l| l.index);
    let executed_layer_indices: Vec<u32> = sorted_layers.iter().map(|l| l.index).collect();

    // Stays empty: no tap in `SUPPORTED_TAP_STAGE_IDS` has a genuine
    // cross-layer correctness dependency today, so no layer is ever
    // executed-but-not-retained. See [`LayerExpansion`] for when a real one
    // would be recorded here.
    let expansions: Vec<LayerExpansion> = Vec::new();

    // Layers are independent at Tier 2 (docs/01 "Each layer runs independently.
    // Layers share no mutable state."), so capture executes them with the same
    // rayon parallelism as the ordinary per-layer path. Results are collected in
    // layer order and the first failing layer's error is returned, preserving the
    // serial loop's deterministic error choice.
    let per_layer: Vec<Result<Vec<StageCapture>, CaptureExecutionError>> = sorted_layers
        .par_iter()
        .map(|layer| {
            let layer = *layer;
            let mut layer_captures = Vec::new();
            let mut arena = LayerArena::new();
            hydrate_slice_arena(&mut arena, blackboard, layer)?;

            for stage in truncated_stages {
                prestage_layer_collection_if_path_optimization(
                    &mut arena,
                    stage,
                    layer,
                    blackboard,
                    support_tools,
                );

                for module in &stage.modules {
                    // Only module-backed schema Layer stages have indexed selection pairs.
                    let selection = if is_indexed_module_stage(&stage.stage_id) {
                        Some(
                            blackboard
                                .layer_selection_index()
                                .ok_or_else(|| slicer_ir::LayerStageError::FatalModule {
                                    stage_id: stage.stage_id.clone(),
                                    module_id: module.module_id().to_owned(),
                                    message:
                                        "internal consistency: layer selection index is not committed"
                                            .into(),
                                })
                                .and_then(|index| {
                                    index
                                        .selection_for(layer.index, module.module_id())
                                        .ok_or_else(|| slicer_ir::LayerStageError::FatalModule {
                                            stage_id: stage.stage_id.clone(),
                                            module_id: module.module_id().to_owned(),
                                            message: format!(
                                                "internal consistency: layer selection is missing for layer {}",
                                                layer.index
                                            ),
                                        })
                                })
                                .map_err(|error| LayerExecutionError::FatalLayer {
                                    layer_index: layer.index,
                                    stage_id: stage.stage_id.clone(),
                                    module_id: module.module_id().to_owned(),
                                    message: error.to_string(),
                                })?,
                        )
                    } else {
                        None
                    };
                    if selection
                        .as_ref()
                        .is_some_and(|selection| !selection.invoke)
                    {
                        continue;
                    }
                    let (instance_pool, wasm_component, native_entry) = wasm_handles
                        .get(module.module_id().as_str())
                        .map(|(p, c, e)| (Arc::clone(p), c.clone(), *e))
                        .unwrap_or_else(|| (WasmInstancePool::placeholder(), None, None));
                    let mut live_module = CompiledModuleLive::new(
                        module.module_id(),
                        instance_pool,
                        wasm_component,
                        module.claims(),
                        Arc::clone(module.config_view()),
                    );
                    if let Some(entry) = native_entry {
                        live_module = live_module.with_native_entry(entry);
                    }
                    prepare_dispatch_region_views(&mut arena, &stage.stage_id, blackboard);
                    let prepared_regions = arena.prepared_regions();
                    let prepared_perimeter_source_regions = arena.prepared_perimeter_source_regions();
                    let input = LayerStageInput {
                        selection,
                        mesh: Arc::clone(blackboard.mesh()),
                        paint_regions: None,
                        seam_plan: blackboard.seam_plan().cloned(),
                        support_plan: blackboard.support_plan().cloned(),
                        region_map: blackboard.region_map().cloned(),
                        slice: arena.slice(),
                        perimeter: arena.perimeter(),
                        layer_collection: arena.layer_collection(),
                        surface_classification: blackboard.surface_classification().map(|a| a.as_ref()),
                        prepared_regions,
                        prepared_perimeter_source_regions,
                        // Same gating as `execute_per_layer`: the committed
                        // InfillIR feeds only `run-infill-postprocess`.
                        infill: if stage.stage_id == "Layer::InfillPostProcess" {
                            arena.infill()
                        } else {
                            None
                        },
                        support: if stage.stage_id == "Layer::SupportPostProcess" {
                            arena.support()
                        } else {
                            None
                        },
                    };
                    let seam_plan_ir_for_commit = blackboard.seam_plan().map(|arc| arc.as_ref());

                    let commit = runner
                        .run_stage(&stage.stage_id, layer, &live_module, input)
                        .map_err(|e| {
                            CaptureExecutionError::Layer(LayerExecutionError::FatalLayer {
                                layer_index: layer.index,
                                stage_id: stage.stage_id.clone(),
                                module_id: module.module_id().to_owned(),
                                message: e.to_string(),
                            })
                        })?;

                    if let Some(staged) = commit {
                        let ctx = StageApplyContext {
                            stage_id: &stage.stage_id,
                            module_id: module.module_id().as_str(),
                            layer_index: layer.index,
                            seam_plan: seam_plan_ir_for_commit,
                            config_view: Some(module.config_view().as_ref()),
                            committed_slices: blackboard.slice_ir().map(|slices| slices.as_slice()),
                        };
                        apply(&mut arena, staged, &ctx).map_err(|e| {
                            CaptureExecutionError::Layer(LayerExecutionError::FatalLayer {
                                layer_index: layer.index,
                                stage_id: stage.stage_id.clone(),
                                module_id: module.module_id().to_owned(),
                                message: e.to_string(),
                            })
                        })?;
                    }
                }

                ensure_infill_slot_committed(&mut arena, &stage.stage_id);

                if requested.contains(stage.stage_id.as_str()) {
                    match capture_ir_for_stage(&stage.stage_id, &arena) {
                        Some(ir) => layer_captures.push(StageCapture {
                            stage_id: stage.stage_id.clone(),
                            layer_index: layer.index,
                            layer_z: layer.z,
                            ir,
                        }),
                        None => {
                            return Err(CaptureExecutionError::TapSourceUnavailable {
                                stage_id: stage.stage_id.clone(),
                                layer_index: layer.index,
                            })
                        }
                    }
                }
            }
            Ok(layer_captures)
        })
        .collect();
    let mut captures = Vec::new();
    for layer_result in per_layer {
        captures.extend(layer_result?);
    }

    captures.sort_by_key(|c| {
        (
            STAGE_ORDER
                .iter()
                .position(|s| *s == c.stage_id.as_str())
                .unwrap_or(usize::MAX),
            c.layer_index,
        )
    });
    // `expansions` is always empty (see the field's initializer above), so
    // there is nothing to sort.

    Ok(CaptureOutput {
        captures,
        expansions,
        closure_stage_ids,
        executed_layer_indices,
    })
}

/// Request-gated, Blackboard-read capture (packet 161, Steps 3-4): every tap
/// in [`BLACKBOARD_TAP_STAGE_IDS`].
///
/// Distinct closure from [`execute_captured_stages`] (ADR-0040 "three tap
/// classes"): this reads already-committed prepass artifacts straight off
/// `Blackboard` getters. It never constructs a [`LayerArena`], never takes a
/// `LayerStageRunner`/`WasmInstancePool`, and never invokes a module — there
/// is no per-layer scheduler closure to run because every source is already
/// fully committed by prepass (`crate::run::prepare_prepass_context` runs
/// prepass, then this function reads off its `blackboard` field). Each
/// clone happens once, immediately — never a live borrow retained past this
/// call.
///
/// The committed, whole-print `Vec<SliceIR>` (`blackboard.slice_ir()`) is the
/// layer universe every Blackboard-read tap validates `request.layer_indices`
/// against, SliceIR-family or composite alike: in the real pipeline every
/// prepass artifact this function reads (`SurfaceClassificationIR`,
/// `SeamPlanIR`, `SupportGeometryIR`/`SupportPlanIR`, `RegionMapIR`) is
/// committed for the same whole print, alongside `PrePass::Slice`, before any
/// per-layer tier runs. The four SliceIR-family taps capture the single
/// `SliceIR` entry matching the requested layer; the five composite taps
/// (`PrePass::MeshAnalysis`, `PrePass::OverhangAnnotation`,
/// `PrePass::SeamPlanning`, `PrePass::SupportGeometry`,
/// `PrePass::RegionMapping`) are not themselves layer-indexed at the top
/// level, so each applicable requested layer gets the *whole* committed
/// composite, unfiltered — the renderer performs any per-layer filtering or
/// `RegionKey` join at render time (Step 6), never this capture step.
///
/// `CaptureOutput::closure_stage_ids` is always empty here (no arena stage
/// sequence ran); `CaptureOutput::expansions` is always empty (no cross-layer
/// dependency exists for a whole-print, already-committed slot).
///
/// # Errors
///
/// - [`CaptureExecutionError::UnknownTap`] if a requested tap is not in
///   [`BLACKBOARD_TAP_STAGE_IDS`].
/// - [`CaptureExecutionError::NoApplicableLayer`] if no requested layer index
///   matches a `global_layer_index` present in the committed `Vec<SliceIR>`.
/// - [`CaptureExecutionError::TapSourceUnavailable`] if the `Vec<SliceIR>`
///   Blackboard slot itself was never committed (prepass never ran
///   `PrePass::Slice` — should not happen downstream of
///   `prepare_prepass_context`, but fails closed rather than panicking), or
///   if a requested composite tap's own Blackboard slot was never committed.
pub fn execute_blackboard_taps(
    blackboard: &Blackboard,
    request: &CaptureRequest,
) -> Result<CaptureOutput, CaptureExecutionError> {
    crate::capture_observability::record_capture_invocation();
    for tap in &request.stage_ids {
        if !BLACKBOARD_TAP_STAGE_IDS.contains(&tap.as_str()) {
            return Err(CaptureExecutionError::UnknownTap { tap: tap.clone() });
        }
    }
    if request.stage_ids.is_empty() {
        return Ok(CaptureOutput::default());
    }

    let Some(slice_ir) = blackboard.slice_ir() else {
        let mut missing_taps: Vec<&String> = request.stage_ids.iter().collect();
        missing_taps.sort();
        let layer_index = request
            .layer_indices
            .iter()
            .copied()
            .min()
            .ok_or(CaptureExecutionError::NoApplicableLayer)?;
        return Err(CaptureExecutionError::TapSourceUnavailable {
            stage_id: missing_taps[0].clone(),
            layer_index,
        });
    };

    let real_layer_indices: HashSet<u32> = slice_ir.iter().map(|s| s.global_layer_index).collect();
    let applicable: HashSet<u32> = request
        .layer_indices
        .iter()
        .copied()
        .filter(|i| real_layer_indices.contains(i))
        .collect();
    if applicable.is_empty() {
        return Err(CaptureExecutionError::NoApplicableLayer);
    }

    let mut sorted_layer_indices: Vec<u32> = applicable.into_iter().collect();
    sorted_layer_indices.sort_unstable();

    let mut captures = Vec::new();
    for &layer_index in &sorted_layer_indices {
        // `real_layer_indices` was built from `slice_ir`, so this `find`
        // always succeeds for every index in `sorted_layer_indices`.
        let ir = slice_ir
            .iter()
            .find(|s| s.global_layer_index == layer_index)
            .expect("layer_index came from real_layer_indices, derived from slice_ir");
        for tap in &request.stage_ids {
            let captured_ir = match tap.as_str() {
                "Layer::Slice"
                | "PrePass::SliceTransform"
                | "PrePass::SlicePostProcess"
                | "PrePass::PaintSegmentation"
                | "Layer::PaintRegionAnnotation" => CapturedIr::Slice(ir.clone()),
                "PrePass::MeshAnalysis" | "PrePass::OverhangAnnotation" => {
                    let sc = blackboard.surface_classification().ok_or(
                        CaptureExecutionError::TapSourceUnavailable {
                            stage_id: tap.clone(),
                            layer_index,
                        },
                    )?;
                    CapturedIr::SurfaceClassification((**sc).clone())
                }
                "PrePass::SeamPlanning" => {
                    let sp = blackboard.seam_plan().ok_or(
                        CaptureExecutionError::TapSourceUnavailable {
                            stage_id: tap.clone(),
                            layer_index,
                        },
                    )?;
                    CapturedIr::SeamPlan((**sp).clone())
                }
                "PrePass::SupportGeometry" => {
                    let geometry = blackboard.support_geometry().ok_or(
                        CaptureExecutionError::TapSourceUnavailable {
                            stage_id: tap.clone(),
                            layer_index,
                        },
                    )?;
                    let plan = blackboard.support_plan().ok_or(
                        CaptureExecutionError::TapSourceUnavailable {
                            stage_id: tap.clone(),
                            layer_index,
                        },
                    )?;
                    CapturedIr::SupportGeometry {
                        geometry: (**geometry).clone(),
                        plan: (**plan).clone(),
                    }
                }
                "PrePass::RegionMapping" => {
                    let region_map = blackboard.region_map().ok_or(
                        CaptureExecutionError::TapSourceUnavailable {
                            stage_id: tap.clone(),
                            layer_index,
                        },
                    )?;
                    CapturedIr::RegionMapping {
                        region_map: (**region_map).clone(),
                        slice_ir: (**slice_ir).clone(),
                    }
                }
                _ => {
                    unreachable!("tap validated against BLACKBOARD_TAP_STAGE_IDS at function entry")
                }
            };
            captures.push(StageCapture {
                stage_id: tap.clone(),
                layer_index,
                layer_z: ir.z,
                ir: captured_ir,
            });
        }
    }

    // Deterministic ordering: tap position in `STAGE_ORDER`, then layer index
    // — mirrors `execute_captured_stages`'s sort.
    captures.sort_by_key(|c| {
        (
            STAGE_ORDER
                .iter()
                .position(|s| *s == c.stage_id.as_str())
                .unwrap_or(usize::MAX),
            c.layer_index,
        )
    });

    Ok(CaptureOutput {
        captures,
        expansions: Vec::new(),
        closure_stage_ids: Vec::new(),
        executed_layer_indices: sorted_layer_indices,
    })
}

/// Maps a layer stage ID to the coarse IR write path used as fallback
/// when the stage has no narrow runtime_writes instrumentation.
///
/// This mapping is used in `execute_single_layer` when `runtime_writes` is
/// empty (non-instrumented stage). Each stage in the per-layer pipeline
/// produces exactly one primary IR type, and this mapping records that
/// write in the runtime audit. `Layer::Slice` is a host-built-in and
/// is excluded (no audit).
pub fn ir_path_for_layer_stage(stage_id: &StageId) -> Option<String> {
    match stage_id.as_str() {
        "Layer::Slice" => None, // host-built-in, not audited
        "Layer::Perimeters" | "Layer::PerimetersPostProcess" => Some(String::from("PerimeterIR")),
        "Layer::Infill" | "Layer::InfillPostProcess" => Some(String::from("InfillIR")),
        "Layer::Support" | "Layer::SupportPostProcess" => Some(String::from("SupportIR")),
        "Layer::PathOptimization" => Some(String::from("LayerCollectionIR")),
        _ => None,
    }
}

/// No-op stub: paint annotation is now handled by `PrePass::PaintSegmentation`
/// which writes colour data directly into `SliceIR` segment annotations.
/// The `Layer::PaintRegionAnnotation` stage dispatch and safety-net paths are
/// retained for plan wiring, but the host built-in body is a no-op (AC-16).
fn run_paint_annotation(
    _blackboard: &Blackboard,
    _required_semantics: &[PaintSemantic],
    _sink: &(dyn LayerProgressSink + Sync),
    _arena: &mut LayerArena,
    _layer: &GlobalLayer,
    _event_stage: &str,
) -> Result<(), LayerExecutionError> {
    Ok(())
}

/// Paint-derived dominant tool for one wall loop: the
/// `WallFeatureFlags::tool_index` with the most occurrences across the loop's
/// flags.
///
/// The result is a function of the input multiset alone: most occurrences
/// wins, equal counts resolve to the lowest tool index, and `None` when no
/// flag carries a tool. The lowest-key tie-break follows the in-tree
/// precedents `dominant_paint_state` (`crates/slicer-model-io/src/loader.rs`)
/// and ADR-0061 (`docs/adr/0061-deterministic-bridge-orientation-tie-break.md`)
/// and matches the `DEFAULT_TOOL = 0` base extrusion this value sits beside.
fn dominant_tool_index(flags: &[WallFeatureFlags]) -> Option<u64> {
    let mut counts: std::collections::BTreeMap<u64, usize> = std::collections::BTreeMap::new();
    for f in flags {
        if let Some(ti) = f.tool_index {
            *counts.entry(ti as u64).or_default() += 1;
        }
    }
    counts
        .into_iter()
        .max_by_key(|&(tool, count)| (count, std::cmp::Reverse(tool)))
        .map(|(tool, _)| tool)
}

#[cfg(test)]
mod dominant_tool_index_tests {
    use super::dominant_tool_index;
    use slicer_ir::WallFeatureFlags;

    fn flags(tool_index: Option<u32>) -> WallFeatureFlags {
        WallFeatureFlags {
            tool_index,
            ..Default::default()
        }
    }

    /// AC-3: the most frequent `tool_index` wins, equal counts resolve to the
    /// lowest tool index, and `None` when no flag carries a tool.
    #[test]
    fn dominant_tool_index_resolves_ties_to_the_lowest_tool_index() {
        assert_eq!(
            dominant_tool_index(&[flags(Some(2)), flags(Some(1))]),
            Some(1),
            "[Some(2), Some(1)] is a 1-1 tie and must resolve to the lowest tool index"
        );
        assert_eq!(
            dominant_tool_index(&[flags(Some(1)), flags(Some(2)), flags(Some(2))]),
            Some(2),
            "[Some(1), Some(2), Some(2)] has a strict maximum at tool 2"
        );
        assert_eq!(
            dominant_tool_index(&[flags(Some(3)), flags(None), flags(Some(3)), flags(Some(1)),]),
            Some(3),
            "[Some(3), None, Some(3), Some(1)] has a strict maximum at tool 3"
        );
        assert_eq!(
            dominant_tool_index(&[flags(None), flags(None)]),
            None,
            "[None, None] carries no tool index"
        );
    }

    /// 64 rotations of one tied multiset must all return a single distinct
    /// result: the answer is a function of the multiset, not the order the
    /// flags happen to arrive in.
    #[test]
    fn dominant_tool_index_is_permutation_invariant_across_shuffles() {
        let multiset = [
            flags(Some(2)),
            flags(Some(1)),
            flags(Some(2)),
            flags(Some(1)),
            flags(None),
        ];
        let results: std::collections::HashSet<Option<u64>> = (0..64)
            .map(|rotation| {
                let rotated: Vec<WallFeatureFlags> = multiset
                    .iter()
                    .cycle()
                    .skip(rotation % multiset.len())
                    .take(multiset.len())
                    .cloned()
                    .collect();
                dominant_tool_index(&rotated)
            })
            .collect();
        assert_eq!(
            results.len(),
            1,
            "64 rotations of one multiset must return a single distinct result, got {results:?}"
        );
        assert!(
            results.contains(&Some(1)),
            "the tied multiset [2, 1, 2, 1, None] must resolve to the lowest tool index, got {results:?}"
        );
    }
}

/// Map an extrusion role to the configured feature-filament selector, if any.
///
/// Ports canonical `LayerTools::extruder` (`GCode/ToolOrdering.cpp`): solid
/// collections read `top_surface_filament_id` for top-surface or ironing
/// roles, `bottom_surface_filament_id` for bottom-surface roles, and
/// `internal_solid_filament_id` otherwise; non-solid infill reads
/// `sparse_infill_filament_id`; perimeters read `inner_wall_filament_id` for
/// the inner role and `outer_wall_filament_id` for anything else. The port's
/// roles are per path rather than per collection, so the collection-level
/// else-branches land per role: `ThinWall` and `GapFill` read the outer
/// selector, bridge roles read the sparse selector. Roles outside the feature
/// family (support, skirt/brim, raft, towers, custom) return `None` and keep
/// their existing resolution.
fn feature_tool_for_role(
    selection: &FeatureFilamentSelection,
    role: &slicer_ir::ExtrusionRole,
) -> Option<u64> {
    use slicer_ir::ExtrusionRole as R;
    let tool = match role {
        R::OuterWall | R::ThinWall | R::GapFill | R::OverhangPerimeter => selection.outer_wall,
        R::InnerWall => selection.inner_wall,
        R::SparseInfill | R::BridgeInfill | R::InternalBridgeInfill => selection.sparse,
        R::InternalSolidInfill => selection.internal_solid,
        R::TopSolidInfill | R::Ironing => selection.top_surface,
        R::BottomSolidInfill => selection.bottom_surface,
        _ => None,
    };
    tool.map(u64::from)
}

/// Thin identity-preserving drain from committed arena IR into `PrintEntity`s.
///
/// Ordering is deterministic and documented: for each `PerimeterRegion` in
/// committed order, emit one `PrintEntity` per wall loop (ordered by the
/// region's own `walls` slice, whose order is guest-preserved); then for each
/// `InfillRegion` in committed order, emit sparse / solid / ironing paths in
/// that order, then internal-bridge paths; finally emit `SupportIR` paths (support / interface / raft /
/// ironing). `region_key` carries `(global_layer_index, object_id, region_id, variant_chain)`
/// for perimeter and infill entities. `SupportIR` entries are attributed with
/// their own `(object_id, region_id)`, so support `PrintEntity`s carry the
/// owning identity from the `SupportEntry` rather than inventing synthetic
/// identity. `topo_order` is the entity's 0-based position in the emitted
/// sequence.
///
/// Assemble ordered entities and their support-attribution side table.
///
/// The side table is keyed by the stable `PrintEntity.entity_id`, so a path
/// optimizer may permute entities without needing to rewrite attribution.
pub fn assemble_ordered_entities_with_support_identities(
    global_layer_index: u32,
    global_layer_is_raft: bool,
    perimeter: Option<&PerimeterIR>,
    infill: Option<&InfillIR>,
    support: Option<&SupportIR>,
    region_map: Option<&RegionMapIR>,
    slice: Option<&SliceIR>,
    support_tools: SupportToolSelection,
) -> (Vec<PrintEntity>, Vec<slicer_ir::SupportEntityIdentity>) {
    let mut out: Vec<PrintEntity> = Vec::new();
    let mut support_entity_identities = Vec::new();
    let id_gen = LayerEntityIdGen::new();
    let push = |path: slicer_ir::ExtrusionPath3D,
                role: slicer_ir::ExtrusionRole,
                tool_index: u32,
                key: RegionKey,
                support_identity: Option<&slicer_ir::SupportEntry>,
                identities: &mut Vec<slicer_ir::SupportEntityIdentity>,
                acc: &mut Vec<PrintEntity>| {
        let topo_order = acc.len() as u32;
        let entity_id = id_gen.next();
        if let Some(entry) = support_identity {
            identities.push(slicer_ir::SupportEntityIdentity {
                entity_id,
                family_id: entry.family_id.clone(),
                body_id: entry.body_id.clone(),
                demand_ids: entry.demand_ids.clone(),
            });
        }
        acc.push(PrintEntity {
            entity_id,
            path,
            role,
            // Tool is now an explicit SELECTOR; `region_key.region_id` stays a
            // pure region IDENTITY so a paint-variant identity can never leak
            // into the tool slot (the packet-125 OOM).
            tool_index,
            region_key: key,
            topo_order,
        });
    };

    // Fix 2 (Step 19 / Option B′): build two lookup tables from the SliceIR
    // to drive the per-wall and per-infill tool resolution.
    //
    // (a) `variant_tool_by_region` maps full `RegionKey` identity → ToolIndex
    //     for the painted variants. Used when the host's per-region bucketing
    //     correctly attributes a `PerimeterRegion` / `InfillRegion` to a
    //     painted variant (via the synthesized `region_id` from
    //     `paint_segmentation::paint_variant_region_id`).
    //
    // (b) `painted_regions` is the list of painted SlicedRegions with their
    //     tool indices and polygons. Used as the SPATIAL fallback: when the
    //     guest's SDK-side `SliceRegionView` adapter touches all per-region
    //     polygons up front (see `slicer_macros::__slicer_adapt_slice_regions`),
    //     the host's `current_slice_region` ends up at the LAST region
    //     visited and ALL wall_loops the guest pushes get the same origin.
    //     We salvage the per-wall tool by doing a point-in-polygon test of
    //     the wall's start vertex against each painted SlicedRegion. This
    //     is the path-of-least-disturbance fix that avoids changing the WIT
    //     surface or the SDK adapter pattern (which would be a P95 + P96
    //     architectural change; tracked as a follow-up).
    let material_tool = |chain: &[(String, slicer_ir::PaintValue)]| {
        chain
            .iter()
            .find_map(|(semantic, value)| match (semantic.as_str(), value) {
                ("material", slicer_ir::PaintValue::ToolIndex(n)) => Some(u64::from(*n)),
                _ => None,
            })
    };
    let variant_tool_by_region: HashMap<RegionKey, u64> = slice
        .map(|s| {
            let mut m: HashMap<RegionKey, u64> = HashMap::new();
            for r in &s.regions {
                if let Some(tool) = material_tool(&r.variant_chain) {
                    m.insert(
                        RegionKey {
                            global_layer_index,
                            object_id: r.object_id.clone(),
                            region_id: r.region_id,
                            variant_chain: r.variant_chain.clone(),
                        },
                        tool,
                    );
                }
            }
            m
        })
        .unwrap_or_default();
    let painted_regions: Vec<(u64, &Vec<slicer_ir::ExPolygon>)> = slice
        .map(|s| {
            let mut v: Vec<(u64, &Vec<slicer_ir::ExPolygon>)> = Vec::new();
            for r in &s.regions {
                if r.variant_chain.is_empty() {
                    continue;
                }
                for (sem_name, value) in &r.variant_chain {
                    if sem_name == "material" {
                        if let slicer_ir::PaintValue::ToolIndex(n) = value {
                            v.push((*n as u64, &r.polygons));
                            break;
                        }
                    }
                }
            }
            v
        })
        .unwrap_or_default();
    // MMU topology closure: build a parallel set of full RegionKey
    // identities for BASE (unpainted) SlicedRegions. The wall/infill
    // tool resolver below uses this set to *skip* the spatial fallback for
    // BASE walls — a BASE outer wall's first vertex may sit inside a
    // per-color cell (the bisector is shared), and the previous
    // `spatial_tool.or(variant_tool)` chain reattributed the BASE wall to
    // that per-color tool, producing a wall whose geometry (the full model
    // outer outline) escapes its attributed per-color cell. BASE walls
    // must stay on `DEFAULT_TOOL` and not pick up a per-color attribution
    // from the spatial point-in-polygon test.
    let base_region_keys: HashSet<RegionKey> = slice
        .map(|s| {
            s.regions
                .iter()
                .filter(|r| r.variant_chain.is_empty())
                .map(|r| RegionKey {
                    global_layer_index,
                    object_id: r.object_id.clone(),
                    region_id: r.region_id,
                    variant_chain: r.variant_chain.clone(),
                })
                .collect()
        })
        .unwrap_or_default();

    // Spatial fallback: find the painted SlicedRegion whose polygons contain
    // the given (x, y) point (mm). Returns the painted variant's ToolIndex
    // if a containing region exists. Walls and infill paths emit in mm-space
    // (`ExtrusionPath3D.points: Point3WithWidth { x: f32, y: f32, z: f32,
    //  dist_to_top_mm: 0.0, overhang_distance_mm: None }`).
    let lookup_tool_by_point_mm = |px_mm: f32, py_mm: f32| -> Option<u64> {
        if painted_regions.is_empty() {
            return None;
        }
        let px_mm = px_mm as f64;
        let py_mm = py_mm as f64;
        // 1 µm tolerance. Polygon-edge ties are rare in practice; first-match
        // policy is deterministic in SliceIR.regions order.
        let eps_mm: f64 = 1.0e-3;
        for (tool, polys) in &painted_regions {
            for ep in polys.iter() {
                if slicer_ir::point_in_polygon_winding(ep, px_mm, py_mm, eps_mm) {
                    return Some(*tool);
                }
            }
        }
        None
    };

    if !global_layer_is_raft {
        if let Some(perim) = perimeter {
            for region in &perim.regions {
                // Pre-compute the per-region config-extensions "extruder" fallback
                // (packet 68 / AC-2): when no paint-derived tool exists for a wall,
                // a modifier-volume config delta stamped into
                // `RegionPlan.config.extensions["extruder"]` selects the tool.
                // Paint-derived tools (`dominant_tool_index`) still win.
                let base_key = RegionKey {
                    global_layer_index,
                    object_id: region.object_id.clone(),
                    region_id: region.region_id,
                    variant_chain: Vec::new(),
                };
                let modifier_tool: Option<u64> = region_map.and_then(|rm| {
                    if rm.entries.contains_key(&base_key) {
                        rm.config_for(&base_key)
                            .extensions
                            .get("extruder")
                            .and_then(|v| match v {
                                ConfigValue::Int(n) if *n >= 0 => Some(*n as u64),
                                _ => None,
                            })
                    } else {
                        None
                    }
                });
                // Per Step 19 Fix 2: look up the source SlicedRegion's
                // Material/ToolIndex by the region's full identity. This
                // wins over modifier-tool but yields to a paint-pipeline-emitted
                // per-point Material tool (forward compat: paint v2 doesn't write
                // segment_annotations[Material] today).
                let region_key = RegionKey {
                    global_layer_index,
                    object_id: region.object_id.clone(),
                    region_id: region.region_id,
                    variant_chain: region.variant_chain.clone(),
                };
                // Ordinary infill uses map-space ids while slices retain raw
                // painted ids. The committed ordered chain still carries the
                // material selector; never borrow a sibling's pair-keyed tool.
                let variant_tool = variant_tool_by_region
                    .get(&region_key)
                    .copied()
                    .or_else(|| material_tool(&region.variant_chain));
                for wl in &region.walls {
                    let paint_tool = dominant_tool_index(&wl.feature_flags);
                    // MMU topology closure: prefer `variant_tool` (the
                    // per-region paint-derived tool, looked up from the source
                    // `SlicedRegion`'s variant chain) over the spatial fallback.
                    // The previous chain (`paint.or(spatial).or(variant)`) let
                    // the spatial fallback re-attribute a per-color region's
                    // walls to whichever per-color cell the wall's FIRST vertex
                    // happened to land in — producing walls that escape their
                    // own per-color cell when the first vertex sits on an
                    // adjacent cell's bisector.
                    //
                    // The spatial fallback is reserved for the LIFO-touch case
                    // (when a PerimeterRegion was emitted with the wrong region
                    // id by the guest): when `variant_tool` is None for this
                    // full identity — i.e. the region has no material
                    // variant chain (BASE) or the SDK adapter lost the origin
                    // (untagged) — fall through to spatial classification. BASE
                    // regions are explicitly excluded: their walls are the
                    // full-model outer outline, never a per-color cell wall,
                    // and reattributing them to a per-color tool produces
                    // per-color headers that escape their own per-color cells
                    // (MMU topology closure).
                    let region_is_base = base_region_keys.contains(&region_key);
                    let region_is_tagged = variant_tool.is_some();
                    // Spatial fallback: when the host's per-region bucketing
                    // collapsed all wall_loops under a single PerimeterRegion
                    // (SDK adapter LIFO touch — see comment on `painted_regions`
                    // above), classify each wall by its first vertex's containing
                    // painted SlicedRegion. This restores per-wall tool identity
                    // in the gcode without a WIT/SDK redesign.
                    let spatial_tool: Option<u64> = wl
                        .path
                        .points
                        .first()
                        .and_then(|p| lookup_tool_by_point_mm(p.x, p.y));
                    let resolved_tool = paint_tool
                        .or(variant_tool)
                        .or(if region_is_base || region_is_tagged {
                            None
                        } else {
                            spatial_tool
                        })
                        .or(modifier_tool)
                        .or(feature_tool_for_role(
                            &support_tools.feature_filaments,
                            &wl.path.role,
                        ))
                        .unwrap_or(DEFAULT_TOOL);
                    let entity_key = RegionKey {
                        global_layer_index,
                        object_id: region.object_id.clone(),
                        // Pure region IDENTITY (restored — packet 125 had overwritten
                        // this with the tool). Postpass back-refs key on this.
                        region_id: region.region_id,
                        variant_chain: region.variant_chain.clone(),
                    };
                    let role = wl.path.role.clone();
                    push(
                        wl.path.clone(),
                        role,
                        resolved_tool as u32,
                        entity_key,
                        None,
                        &mut support_entity_identities,
                        &mut out,
                    );
                }
            }
        }
    }

    if !global_layer_is_raft {
        if let Some(inf) = infill {
            for region in &inf.regions {
                let infill_region_key = RegionKey {
                    global_layer_index,
                    object_id: region.object_id.clone(),
                    region_id: region.region_id,
                    variant_chain: region.variant_chain.clone(),
                };
                let variant_tool = variant_tool_by_region
                    .get(&infill_region_key)
                    .copied()
                    .or_else(|| material_tool(&region.variant_chain));
                // Per-path spatial fallback (same reasoning as the wall loop).
                // Infill paths are likely emitted in a single guest batch and
                // need per-path tool resolution when host bucketing collapsed.
                let infill_region_is_tagged = variant_tool.is_some();
                let mut infill_push =
                    |path: &slicer_ir::ExtrusionPath3D,
                     role: slicer_ir::ExtrusionRole,
                     acc: &mut Vec<PrintEntity>| {
                        let spatial_tool: Option<u64> = path
                            .points
                            .first()
                            .and_then(|p| lookup_tool_by_point_mm(p.x, p.y));
                        // A guest-authored per-path tool wins outright when it names a
                        // configured tool: it is the most specific statement of intent
                        // available, the same way a paint-derived tool already beats
                        // the region default in the wall loop above. Out of range (or
                        // absent) it is ignored and the host resolves as it always has
                        // — silently, never an error.
                        //
                        // Authority note: `tool_index` reaching this point has ALREADY
                        // been validated. The authoritative two-sided permission grant
                        // (module discloses `claim:authored-coloring` AND a fill claim
                        // it holds is listed in `fill_authored_coloring`) and the strip
                        // of every ungranted or out-of-range value live at the
                        // marshal/commit boundary, in `convert_infill_output`
                        // (`crates/slicer-wasm-host/src/marshal/out.rs`, see
                        // `authored_coloring_granted`). This site only consumes an
                        // already-validated value; the range filter below is
                        // defence-in-depth, not the enforcement point.
                        let authored_tool: Option<u64> = path
                            .tool_index
                            .filter(|t| *t < support_tools.tool_count)
                            .map(u64::from);
                        // MMU topology closure: prefer `variant_tool` over the
                        // spatial fallback for tagged regions, matching the wall-loop
                        // resolver above. Below every paint-derived source, an
                        // explicit feature-filament selector (`*_filament_id`, paint
                        // wins by map ruling) applies before the default tool.
                        let resolved_tool = authored_tool
                            .or(variant_tool)
                            .or(if infill_region_is_tagged {
                                None
                            } else {
                                spatial_tool
                            })
                            .or(feature_tool_for_role(
                                &support_tools.feature_filaments,
                                &role,
                            ))
                            .unwrap_or(DEFAULT_TOOL);
                        let key = RegionKey {
                            global_layer_index,
                            object_id: region.object_id.clone(),
                            // Pure region IDENTITY (restored — see wall-loop note above).
                            region_id: region.region_id,
                            variant_chain: region.variant_chain.clone(),
                        };
                        push(
                            path.clone(),
                            role,
                            resolved_tool as u32,
                            key,
                            None,
                            &mut support_entity_identities,
                            acc,
                        );
                    };
                for path in &region.sparse_infill {
                    infill_push(path, path.role.clone(), &mut out);
                }
                for path in &region.solid_infill {
                    infill_push(path, path.role.clone(), &mut out);
                }
                for path in &region.ironing {
                    infill_push(path, path.role.clone(), &mut out);
                }
                for path in &region.internal_bridge_infill {
                    infill_push(path, path.role.clone(), &mut out);
                }
            }
        }
    }

    if let Some(slice_ir) = slice {
        for slice_region in &slice_ir.regions {
            for polygon in &slice_region.raft_fill {
                let mut points: Vec<Point3WithWidth> = polygon
                    .contour
                    .points
                    .iter()
                    .map(|point| Point3WithWidth {
                        x: point.x as f32 / 10_000.0,
                        y: point.y as f32 / 10_000.0,
                        z: slice_ir.z,
                        width: 0.4,
                        flow_factor: 1.0,
                        overhang_quartile: None,
                        dist_to_top_mm: 0.0,
                        overhang_distance_mm: None,
                    })
                    .collect();
                if points.len() != 2 {
                    if let Some(first) = points.first().copied() {
                        if points.last() != Some(&first) {
                            points.push(first);
                        }
                    }
                }
                if points.len() < 2 {
                    continue;
                }
                let path = ExtrusionPath3D {
                    points,
                    role: ExtrusionRole::RaftInfill,
                    speed_factor: 1.0,
                    tool_index: None,
                    order_lock: None,
                };
                let key = RegionKey {
                    global_layer_index,
                    object_id: slice_region.object_id.clone(),
                    region_id: slice_region.region_id,
                    // The raft entity's back-reference preserves the source
                    // region's ordered chain (empty only for a genuinely
                    // chain-less source, never a wildcard).
                    variant_chain: slice_region.variant_chain.clone(),
                };
                push(
                    path,
                    ExtrusionRole::RaftInfill,
                    DEFAULT_TOOL as u32,
                    key,
                    None,
                    &mut support_entity_identities,
                    &mut out,
                );
            }
        }
    }

    if !global_layer_is_raft {
        if let Some(sup) = support {
            for entry in &sup.entries {
                let key = RegionKey {
                    global_layer_index,
                    object_id: entry.object_id.clone(),
                    region_id: entry.region_id,
                    // The support entity's back-reference preserves the owning
                    // entry's ordered source chain (empty only for a genuinely
                    // chain-less source, never a wildcard). The physical
                    // family/body/demand side table below is unchanged.
                    variant_chain: entry.variant_chain.clone(),
                };
                // Canonical (OrcaSlicer `GCode.cpp::process_layer` / `ToolOrdering`)
                // selects the interface extruder per EXTRUSION ROLE of the path
                // being emitted, not per aggregate entry. Entry role stays
                // authoritative when it is explicit; when it is the default
                // `SupportBody` (which is also what an untagged marshal fallback
                // produces, F-28), fall back to the per-path role so an interface
                // or ironing path still lands on the interface tool.
                let entry_tool = match entry.role {
                    slicer_ir::SupportRole::TopInterface
                    | slicer_ir::SupportRole::BottomInterface
                    | slicer_ir::SupportRole::Ironing => Some(support_tools.interface_tool),
                    slicer_ir::SupportRole::SupportBody => None,
                    _ => Some(support_tools.support_tool),
                };
                for path in &entry.paths {
                    let tool = entry_tool.unwrap_or(match path.role {
                        slicer_ir::ExtrusionRole::SupportInterface
                        | slicer_ir::ExtrusionRole::Ironing => support_tools.interface_tool,
                        _ => support_tools.support_tool,
                    });
                    push(
                        path.clone(),
                        path.role.clone(),
                        tool,
                        key.clone(),
                        Some(entry),
                        &mut support_entity_identities,
                        &mut out,
                    );
                }
            }
        }
    }

    (out, support_entity_identities)
}

// ── Runtime-side per-stage commit (ADR-0020) ───────────────────────────────
//
// `apply` (above) and these helpers depend only on `LayerArena` and `slicer-ir`
// types, so they live here rather than in `slicer-wasm-host` (which must not
// depend on slicer-runtime). The producer in `slicer-wasm-host` builds the
// `LayerStageCommit`; this side performs the arena writes.

/// Test-only wrapper around the crate-private [`apply`] so integration tests can
/// exercise per-stage commit behavior (e.g. the PerimetersPostProcess field
/// preservation or the PathOptimization anchor stamping) without compiling a
/// bespoke WAT guest per case.
#[doc(hidden)]
pub fn apply_for_test(
    arena: &mut LayerArena,
    commit: LayerStageCommit,
    ctx: &StageApplyContext<'_>,
) -> Result<(), slicer_ir::LayerStageError> {
    apply(arena, commit, ctx)
}

/// Host-local projection of a single staged
/// `LayerCollectionIR.ordered_entities[i]` entry, mirroring the WIT
/// `ordered-entity-view` record. Built once per `Layer::PathOptimization`
/// invocation by [`project_ordered_entities`] and stashed on
/// `LayerCollectionBuilderData` so the host-side
/// `HostLayerCollectionBuilder::get_ordered_entities` impl can serve
/// repeated reads from a snapshot rather than the live arena.
#[derive(Debug, Clone)]
pub struct OrderedEntityView {
    /// Index into the host-staged `LayerCollectionIR.ordered_entities`
    /// at the time this snapshot was projected.
    pub original_index: u32,
    /// Region key of the entity at `original_index`.
    pub region_key: RegionKey,
    /// Extrusion role of the entity's path.
    pub role: slicer_ir::ExtrusionRole,
    /// First point of `path.points`. PrintEntity invariant requires
    /// `path.points` to be non-empty.
    pub start_point: slicer_ir::Point3WithWidth,
    /// Last point of `path.points`.
    pub end_point: slicer_ir::Point3WithWidth,
    /// Number of points in `path.points`.
    pub point_count: u32,
    /// Optional stable ordering lock carried by the extrusion path.
    pub order_lock: Option<u64>,
}

/// Per-physical-event accounting recorded while anchored work is committed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnchoredEventAccounting {
    /// Stable identity of the physical event.
    pub event_local_id: u64,
    /// Position assigned by the committed entity-order proposal.
    pub topo_order: u32,
    /// Cooling fan speed selected for this event, or zero when not requested.
    pub cooling_fan_speed: f32,
    /// Independently estimated execution time, or zero when not requested.
    pub time_s: f64,
}

/// Project the host-staged `LayerCollectionIR.ordered_entities` into
/// a snapshot list of [`OrderedEntityView`] for one
/// `Layer::PathOptimization` invocation.
///
/// When no `LayerCollectionIR` is staged on the arena, returns
/// an empty `Vec` (no error).
pub fn project_ordered_entities(arena: &LayerArena) -> Vec<OrderedEntityView> {
    let Some(lc) = arena.layer_collection() else {
        return Vec::new();
    };
    lc.ordered_entities
        .iter()
        .enumerate()
        .map(|(i, entity)| {
            let start_point = *entity
                .path
                .points
                .first()
                .expect("PrintEntity invariant: path.points non-empty");
            let end_point = *entity
                .path
                .points
                .last()
                .expect("PrintEntity invariant: path.points non-empty");
            OrderedEntityView {
                original_index: i as u32,
                region_key: entity.region_key.clone(),
                role: entity.path.role.clone(),
                start_point,
                end_point,
                point_count: entity.path.points.len() as u32,
                order_lock: entity.path.order_lock,
            }
        })
        .collect()
}

/// Commit the ordered event collections returned by a global-layer worker.
///
/// Collections are deliberately kept separate from the ordinary model event
/// stream. Within an anchored collection, events execute in physical-Z order;
/// the caller inserts the collection at its anchor's ordinary event boundary.
pub fn commit_ordered_event_collections(collections: &mut [slicer_ir::OrderedEventCollection]) {
    for collection in collections {
        collection.sort_deterministically();
        if collection.runtime_hooks.optimize_paths {
            // Anchored execution uses the same proposal core as
            // Layer::PathOptimization: permutation, reversal, and slot
            // reassignment happen atomically after full proposal validation.
            let proposal = (0..collection.events.len())
                .rev()
                .map(|index| (index as u32, true))
                .collect::<Vec<_>>();
            apply_order_proposal(
                &mut collection.events,
                &proposal,
                |event| event.path_points.reverse(),
                |_, _| {},
            )
            .expect("generated anchored optimization proposal is valid");
        }
    }
}

fn validate_anchored_entity(entity: &slicer_ir::AnchoredEntity) -> Result<(), String> {
    for (index, point) in entity.path_points.iter().enumerate() {
        if point.width <= 0.0 || !point.width.is_finite() {
            return Err(format!(
                "anchored entity point[{index}].width must be finite and positive, got {}",
                point.width
            ));
        }
        if point.flow_factor <= 0.0 || !point.flow_factor.is_finite() {
            return Err(format!(
                "anchored entity point[{index}].flow_factor must be finite and positive, got {}",
                point.flow_factor
            ));
        }
        let Some(z) = point.z.is_finite().then(|| slicer_ir::mm_to_units(point.z)) else {
            return Err(match entity.geometry {
                slicer_ir::AnchoredGeometryContract::Planar { .. } => {
                    "anchored entity planar z mismatch: path point Z is not finite".to_string()
                }
                slicer_ir::AnchoredGeometryContract::ZSpanning { .. } => {
                    "anchored entity z-span violation: path point Z is not finite".to_string()
                }
            });
        };
        match entity.geometry {
            slicer_ir::AnchoredGeometryContract::Planar { z: plane }
                if (z - plane).abs()
                    > slicer_ir::AnchoredGeometryContract::COORDINATE_TOLERANCE_UNITS =>
            {
                return Err(format!(
                    "anchored entity planar z mismatch: path point Z {z} differs from plane {plane}"
                ));
            }
            slicer_ir::AnchoredGeometryContract::ZSpanning { min_z, max_z }
                if z < min_z - slicer_ir::AnchoredGeometryContract::COORDINATE_TOLERANCE_UNITS
                    || z > max_z
                        + slicer_ir::AnchoredGeometryContract::COORDINATE_TOLERANCE_UNITS =>
            {
                return Err(format!(
                    "anchored entity z-span violation: path point Z {z} is outside [{min_z}, {max_z}]"
                ));
            }
            _ => {}
        }
    }
    Ok(())
}

/// Build and commit the anchored event collections owned by the supplied plan.
///
/// Anchored events remain separate from the ordinary model event stream. The
/// scheduler closure is derived for every event before the collection is
/// committed, preserving the capability-based execution boundary.
pub fn execute_anchored_event_collections(
    plan: &ExecutionPlan,
    entities: &[slicer_ir::AnchoredEntity],
) -> Result<Vec<slicer_ir::OrderedEventCollection>, LayerExecutionError> {
    execute_anchored_event_collections_with_accounting(plan, entities, 0.0)
        .map(|(collections, _accounting)| collections)
}

/// Build anchored collections and record runtime accounting independently for
/// each physical event, retaining event boundaries and deterministic order.
pub fn execute_anchored_event_collections_with_accounting(
    plan: &ExecutionPlan,
    entities: &[slicer_ir::AnchoredEntity],
    feedrate_mm_s: f64,
) -> Result<
    (
        Vec<slicer_ir::OrderedEventCollection>,
        Vec<AnchoredEventAccounting>,
    ),
    LayerExecutionError,
> {
    execute_anchored_event_collections_with_mode_and_feedrate(
        plan,
        entities,
        true,
        true,
        feedrate_mm_s,
        None,
    )
}

/// Build anchored collections using the requested execution mode. A parallel
/// request is honored only when the anchored invocation declares parallel
/// safety; immutable entity snapshots make both modes deterministic.
pub fn execute_anchored_event_collections_with_mode(
    plan: &ExecutionPlan,
    entities: &[slicer_ir::AnchoredEntity],
    force_parallel: bool,
    module: &slicer_scheduler::manifest::LoadedModule,
) -> Result<
    (
        Vec<slicer_ir::OrderedEventCollection>,
        Vec<AnchoredEventAccounting>,
    ),
    LayerExecutionError,
> {
    execute_anchored_event_collections_with_mode_and_feedrate(
        plan,
        entities,
        force_parallel,
        module.layer_parallel_safe(),
        0.0,
        None,
    )
}

fn execute_anchored_event_collections_with_mode_and_feedrate(
    plan: &ExecutionPlan,
    entities: &[slicer_ir::AnchoredEntity],
    force_parallel: bool,
    layer_parallel_safe: bool,
    feedrate_mm_s: f64,
    observer: Option<&dyn crate::preparation_lifecycle::PreparationLifecycleObserver>,
) -> Result<
    (
        Vec<slicer_ir::OrderedEventCollection>,
        Vec<AnchoredEventAccounting>,
    ),
    LayerExecutionError,
> {
    let _host_lifecycle = AnchoredHostObservation(observer);
    if let Some(observer) = observer {
        observer.on_anchored_host_closure(
            crate::preparation_lifecycle::AnchoredHostClosureStatus::Start,
        );
    }
    let invoke = |entity: &slicer_ir::AnchoredEntity| {
        let invocation = plan.anchored_invocation(entity, layer_parallel_safe);
        let optimize_paths = invocation
            .closure
            .derived_capabilities
            .iter()
            .any(|capability| capability == "Layer::PathOptimization");
        let mut executed = entity.clone();
        executed.input_capabilities = invocation.closure.input_capabilities;
        executed.output_capabilities = invocation.closure.output_capabilities;
        (executed, invocation.layer_parallel_safe, optimize_paths)
    };
    // Same-plane support belongs to the ordinary model layer. Anchored
    // collections contain only physically distinct events below that plane.
    let anchored_entities = entities
        .iter()
        .filter(|entity| !global_layer_is_raft(plan, entity.anchor_global_layer_index))
        .collect::<Vec<_>>();
    for entity in &anchored_entities {
        validate_anchored_entity(entity).map_err(|message| {
            LayerExecutionError::AnchoredGeometry {
                local_id: entity.local_id,
                message,
            }
        })?;
    }
    let anchored_entities = anchored_entities
        .into_iter()
        .filter(|entity| matches!(route_of(entity, plan), AnchoredRoute::AnchoredCollection));
    let anchored_entities = anchored_entities.collect::<Vec<_>>();
    let invoked: Vec<(slicer_ir::AnchoredEntity, bool, bool)> = if force_parallel
        && anchored_entities.iter().all(|entity| {
            plan.anchored_invocation(entity, layer_parallel_safe)
                .layer_parallel_safe
        }) {
        anchored_entities
            .par_iter()
            .map(|entity| invoke(entity))
            .collect()
    } else {
        anchored_entities
            .iter()
            .map(|entity| invoke(entity))
            .collect()
    };

    let mut collections = Vec::new();
    for (entity, _parallel_safe, optimize_paths) in &invoked {
        let Some(collection) =
            collections
                .iter_mut()
                .find(|collection: &&mut slicer_ir::OrderedEventCollection| {
                    collection.anchor_global_layer_index == entity.anchor_global_layer_index
                })
        else {
            collections.push(slicer_ir::OrderedEventCollection {
                anchor_global_layer_index: entity.anchor_global_layer_index,
                events: Vec::new(),
                runtime_hooks: slicer_ir::AnchoredEventRuntimeHooks {
                    optimize_paths: *optimize_paths,
                    ..Default::default()
                },
            });
            let collection = collections.last_mut().expect("collection was just pushed");
            collection.events.push(entity.clone());
            continue;
        };
        collection.runtime_hooks.optimize_paths |= optimize_paths;
        collection.events.push(entity.clone());
    }
    collections.sort_by_key(|collection| collection.anchor_global_layer_index);
    let mut arena = LayerArena::new();
    apply(
        &mut arena,
        LayerStageCommit::AnchoredEvents(collections),
        &StageApplyContext {
            stage_id: "Anchored::Event",
            module_id: "host:anchored-events",
            layer_index: 0,
            seam_plan: None,
            // Synthetic host-side context: no module config channel exists for
            // anchored-event commits, so bridge post-processing falls back to
            // canonical defaults.
            config_view: None,
            committed_slices: None,
        },
    )
    .map_err(|error| LayerExecutionError::AnchoredGeometry {
        local_id: entities.first().map_or(0, |entity| entity.local_id),
        message: error.to_string(),
    })?;
    let collections = arena
        .take_anchored_event_collections()
        .expect("successful anchored apply commits collections to the arena");
    let accounting = collections
        .iter()
        .flat_map(|collection| {
            collection
                .events
                .iter()
                .enumerate()
                .map(|(topo_order, event)| AnchoredEventAccounting {
                    event_local_id: event.local_id,
                    topo_order: topo_order as u32,
                    cooling_fan_speed: if collection.runtime_hooks.account_cooling {
                        // Anchored events do not carry extrusion roles. Use
                        // their committed geometry as the local cooling-demand
                        // criterion: longer toolpaths request proportionally
                        // more fan, capped at the firmware's 8-bit maximum.
                        event
                            .path_points
                            .windows(2)
                            .map(|segment| {
                                let dx = segment[1].x - segment[0].x;
                                let dy = segment[1].y - segment[0].y;
                                let dz = segment[1].z - segment[0].z;
                                (dx * dx + dy * dy + dz * dz).sqrt()
                            })
                            .sum::<f32>()
                            .clamp(0.0, 255.0)
                    } else {
                        0.0
                    },
                    time_s: if collection.runtime_hooks.account_time {
                        let positions = event
                            .path_points
                            .iter()
                            .map(|point| slicer_ir::Point3 {
                                x: point.x,
                                y: point.y,
                                z: point.z,
                            })
                            .collect::<Vec<_>>();
                        slicer_gcode::estimator::estimate_event_time(
                            &positions,
                            feedrate_mm_s,
                            &slicer_gcode::estimator::EstimatorLimits::default(),
                        )
                    } else {
                        0.0
                    },
                })
        })
        .collect();
    Ok((collections, accounting))
}

/// Validate a `set-entity-order` proposal from a `Layer::PathOptimization`
/// module and apply it to the arena's staged `LayerCollectionIR.ordered_entities`.
///
/// Validation order — first failure short-circuits with the corresponding
/// diagnostic; on `Err` the arena's `ordered_entities` is left in its pre-call
/// state (no partial mutation):
/// 1. `proposal.len() == ordered_entities.len()` else
///    `"set-entity-order: expected N indices, got M"`
/// 2. each index in `[0, N)` else
///    `"set-entity-order: index N out of range [0, M)"`
/// 3. no duplicate indices else
///    `"set-entity-order: duplicate index N"`
///
/// On `Ok`, the entities are permuted into the proposed order; entries whose
/// reversal flag is `true` have `path.points` reversed in place; each entity's
/// `topo_order` is reassigned to its new 0-based slot.
pub fn apply_entity_order_proposal(
    arena: &mut LayerArena,
    proposal: &[(u32, bool)],
) -> Result<(), String> {
    arena
        .layer_collection()
        .ok_or_else(|| "set-entity-order: no LayerCollectionIR staged on arena".to_string())?
        .ordered_entities
        .len();
    let lc = arena
        .layer_collection()
        .expect("layer_collection presence verified above");
    validate_entity_order_locks(&lc.ordered_entities, proposal)?;
    let mut lc = arena
        .take_layer_collection()
        .expect("layer_collection presence verified above");
    let result = apply_order_proposal(
        &mut lc.ordered_entities,
        proposal,
        |entity| entity.path.points.reverse(),
        |entity, topo_order| entity.topo_order = topo_order,
    );
    arena.set_layer_collection(lc);
    result
}

fn validate_entity_order_locks(
    entities: &[slicer_ir::PrintEntity],
    proposal: &[(u32, bool)],
) -> Result<(), String> {
    for start in 0..entities.len() {
        let Some(tag) = entities[start].path.order_lock else {
            continue;
        };
        if start > 0 && entities[start - 1].path.order_lock == Some(tag) {
            continue;
        }
        let end = (start + 1..=entities.len())
            .find(|&i| i == entities.len() || entities[i].path.order_lock != Some(tag))
            .unwrap_or(entities.len());
        let positions: Vec<usize> = proposal
            .iter()
            .enumerate()
            .filter_map(|(slot, &(idx, reverse))| {
                if (start..end).contains(&(idx as usize)) {
                    if reverse {
                        return Some(usize::MAX);
                    }
                    Some(slot)
                } else {
                    None
                }
            })
            .collect();
        if positions.contains(&usize::MAX) {
            return Err(format!("set-entity-order: locked block {tag} was reversed"));
        }
        if positions.len() != end - start {
            return Err(format!("set-entity-order: locked block {tag} was split"));
        }
        let contiguous = positions.windows(2).all(|w| w[1] == w[0] + 1);
        let ordered = positions
            .iter()
            .enumerate()
            .all(|(i, &slot)| proposal[slot].0 as usize == start + i);
        if !contiguous || !ordered {
            return Err(format!(
                "set-entity-order: locked block {tag} was interleaved or reordered"
            ));
        }
    }
    Ok(())
}

fn remap_infill_order_locks_from(
    ir: &mut InfillIR,
    mut next: u64,
) -> Result<(), slicer_ir::LayerStageError> {
    for region in &mut ir.regions {
        // Fixed walk order: sparse -> solid -> ironing -> internal bridge,
        // matching `assemble_ordered_entities_with_support_identities`. One
        // remap call per vector of one region (the local->global map is per
        // vector).
        slicer_runtime_order_lock_remap(&mut region.sparse_infill, &mut next)?;
        slicer_runtime_order_lock_remap(&mut region.solid_infill, &mut next)?;
        slicer_runtime_order_lock_remap(&mut region.ironing, &mut next)?;
        slicer_runtime_order_lock_remap(&mut region.internal_bridge_infill, &mut next)?;
    }
    Ok(())
}

/// The four `InfillRegion` extrusion vectors in canonical walk order.
fn infill_region_vectors(region: &slicer_ir::InfillRegion) -> [&[slicer_ir::ExtrusionPath3D]; 4] {
    [
        &region.sparse_infill,
        &region.solid_infill,
        &region.ironing,
        &region.internal_bridge_infill,
    ]
}

fn next_global_infill_tag(ir: &InfillIR) -> u64 {
    ir.regions
        .iter()
        .flat_map(infill_region_vectors)
        .flat_map(|paths| paths.iter())
        .filter_map(|path| path.order_lock)
        .filter(|tag| tag & (1 << 63) != 0)
        .map(|tag| tag & !(1 << 63))
        .max()
        .map_or(0, |max| max + 1)
}

fn slicer_runtime_order_lock_remap(
    paths: &mut [slicer_ir::ExtrusionPath3D],
    next: &mut u64,
) -> Result<(), slicer_ir::LayerStageError> {
    crate::order_lock::remap_order_locks_to_global(paths, next)
        .map_err(|message| slicer_ir::LayerStageError::OrderLockViolation { message })
}

/// Validate the locked blocks of one extrusion vector.
///
/// Blocks are maximal runs of equal `Some(tag)`. Each old block must survive
/// as a contiguous run with identical paths (points, order and direction) all
/// carrying one common tag: the original global tag, or a single local tag
/// that the following remap maps to one global. The block may move as a unit
/// relative to unrelated paths (ADR-0062).
fn validate_vector_order_locks(
    old_paths: &[slicer_ir::ExtrusionPath3D],
    new_paths: &[slicer_ir::ExtrusionPath3D],
) -> Result<(), String> {
    let mut start = 0usize;
    while start < old_paths.len() {
        let Some(tag) = old_paths[start].order_lock else {
            start += 1;
            continue;
        };
        let mut end = start + 1;
        while end < old_paths.len() && old_paths[end].order_lock == Some(tag) {
            end += 1;
        }
        let block_len = end - start;
        let mut found = false;
        if block_len <= new_paths.len() {
            for i in 0..=new_paths.len() - block_len {
                let points_match =
                    (0..block_len).all(|j| new_paths[i + j].points == old_paths[start + j].points);
                if !points_match {
                    continue;
                }
                let Some(common) = new_paths[i].order_lock else {
                    continue;
                };
                let all_common =
                    (0..block_len).all(|j| new_paths[i + j].order_lock == Some(common));
                if !all_common {
                    continue;
                }
                let tag_ok = if common & (1 << 63) != 0 {
                    common == tag
                } else {
                    common != 0
                };
                if tag_ok {
                    found = true;
                    break;
                }
            }
        }
        if !found {
            return Err(format!(
                "locked infill block {tag} was dropped, reordered, or changed"
            ));
        }
        start = end;
    }
    Ok(())
}

fn validate_infill_order_locks(previous: &InfillIR, replacement: &InfillIR) -> Result<(), String> {
    for old_region in &previous.regions {
        // Full-source join: `(object_id, region_id)` alone collapses chained
        // variants sharing both. The ordered chain is part of the identity —
        // equal empty chains still match exactly (empty is a real value, never
        // a wildcard).
        let Some(new_region) = replacement.regions.iter().find(|r| {
            r.object_id == old_region.object_id
                && r.region_id == old_region.region_id
                && r.variant_chain == old_region.variant_chain
        }) else {
            if infill_region_vectors(old_region)
                .iter()
                .any(|paths| paths.iter().any(|p| p.order_lock.is_some()))
            {
                return Err("locked infill region was dropped".into());
            }
            continue;
        };
        let old_vectors = infill_region_vectors(old_region);
        let new_vectors = infill_region_vectors(new_region);
        for (old_paths, new_paths) in old_vectors.iter().zip(new_vectors.iter()) {
            validate_vector_order_locks(old_paths, new_paths)?;
        }
    }
    Ok(())
}

fn apply_order_proposal<T>(
    items: &mut Vec<T>,
    proposal: &[(u32, bool)],
    mut reverse_item: impl FnMut(&mut T),
    mut set_topo_order: impl FnMut(&mut T, u32),
) -> Result<(), String> {
    let n = items.len();
    if proposal.len() != n {
        return Err(format!(
            "set-entity-order: expected {} indices, got {}",
            n,
            proposal.len()
        ));
    }
    for (idx, _reverse) in proposal {
        if (*idx as usize) >= n {
            return Err(format!(
                "set-entity-order: index {} out of range [0, {})",
                idx, n
            ));
        }
    }
    let mut seen = vec![false; n];
    for (idx, _reverse) in proposal {
        let slot = *idx as usize;
        if seen[slot] {
            return Err(format!("set-entity-order: duplicate index {}", idx));
        }
        seen[slot] = true;
    }

    // Validation passed — apply permutation, per-entity reversal, and
    // topo_order reassignment.
    let original = std::mem::take(items);
    let mut buckets: Vec<Option<T>> = original.into_iter().map(Some).collect();
    let mut new_entities: Vec<T> = Vec::with_capacity(n);
    for (new_slot, (orig_idx, reverse)) in proposal.iter().enumerate() {
        let mut entity = buckets[*orig_idx as usize]
            .take()
            .expect("uniqueness validated above");
        if *reverse {
            reverse_item(&mut entity);
        }
        set_topo_order(&mut entity, new_slot as u32);
        new_entities.push(entity);
    }
    *items = new_entities;
    Ok(())
}

/// Read-only context threaded into [`apply`] (ADR-0020). The output-side twin of
/// `slicer_wasm_host::LayerStageInput`: an extensible borrow-struct carrying the
/// arena-apply-time reads. New apply-time dependencies (e.g. paint regions for
/// seam work) add a field here rather than churning `apply`'s signature.
pub struct StageApplyContext<'a> {
    /// Stage id of the invocation being committed (for error messages).
    pub stage_id: &'a str,
    /// Module id of the invocation being committed (for error messages).
    pub module_id: &'a str,
    /// Global layer index this commit belongs to.
    pub layer_index: u32,
    /// Seam plan consulted by the perimeter arms to back-fill `resolved_seam`.
    pub seam_plan: Option<&'a slicer_ir::SeamPlanIR>,
    /// The module's already-resolved config view. No commit arm reads it since
    /// the `Layer::InfillPostProcess` internal-bridge constructor was removed
    /// (internal bridges are authored by the ShellClassification prepass);
    /// retained as a borrow slot so a future commit arm can read resolved
    /// module config without re-threading the dispatch context. Callers still
    /// populate it (see `layer_executor`'s `StageApplyContext` construction).
    pub config_view: Option<&'a slicer_ir::ConfigView>,
    /// Whole-print SliceIR committed by prepass; read-only cross-layer input.
    /// Unread since the same removal; kept as the extensible borrow slot.
    pub committed_slices: Option<&'a [SliceIR]>,
}

/// Back-fill `resolved_seam` on perimeter regions that the guest left unresolved,
/// from the planning-chosen candidate in `seam_plan` (ADR-0020).
///
/// This is the single home for the seam injection that was previously written
/// twice with divergent code (`Layer::Perimeters` reconstructed `SeamPosition`
/// field-by-field; `Layer::PerimetersPostProcess` cloned `chosen_candidate`).
/// `SeamPlanEntry.chosen_candidate` is itself a `SeamPosition`, so a clone is the
/// faithful, drift-proof form.
fn backfill_resolved_seam(
    perim: &mut PerimeterIR,
    seam_plan: &slicer_ir::SeamPlanIR,
    layer_index: u32,
) {
    for region in &mut perim.regions {
        if region.resolved_seam.is_some() {
            continue;
        }
        // Exact identity lookup only (mirrors `resolve_seam_for_perimeter_region`):
        // seam planning runs in the LATE prepass phase, after paint segmentation
        // has committed the paint-split SliceIR, so its entries carry the full
        // variant chain. A painted variant without its own entry gets no seam
        // (degraded path) rather than its unpainted sibling's seam.
        let chosen = seam_plan
            .entries
            .iter()
            .find(|e| {
                e.region_key.global_layer_index == layer_index
                    && e.region_key.object_id == region.object_id
                    && e.region_key.region_id == region.region_id
                    && e.region_key.variant_chain == region.variant_chain
            })
            .map(|entry| entry.chosen_candidate.clone());
        if let Some(entry) = chosen {
            region.resolved_seam = Some(entry);
        }
    }
}

fn support_entries_overlap(
    left: &slicer_ir::SupportEntry,
    right: &slicer_ir::SupportEntry,
) -> bool {
    fn swept(entry: &slicer_ir::SupportEntry) -> Vec<ExPolygon> {
        let mut out = Vec::new();
        for path in &entry.paths {
            for pair in path.points.windows(2) {
                let a = &pair[0];
                let b = &pair[1];
                let dx = b.x - a.x;
                let dy = b.y - a.y;
                let length = (dx * dx + dy * dy).sqrt();
                if length <= f32::EPSILON {
                    continue;
                }
                let half = a.width.max(b.width).max(0.0) * 0.5;
                let nx = -dy / length * half;
                let ny = dx / length * half;
                out.push(ExPolygon {
                    contour: Polygon {
                        points: vec![
                            Point2 {
                                x: slicer_ir::mm_to_units(a.x + nx),
                                y: slicer_ir::mm_to_units(a.y + ny),
                            },
                            Point2 {
                                x: slicer_ir::mm_to_units(b.x + nx),
                                y: slicer_ir::mm_to_units(b.y + ny),
                            },
                            Point2 {
                                x: slicer_ir::mm_to_units(b.x - nx),
                                y: slicer_ir::mm_to_units(b.y - ny),
                            },
                            Point2 {
                                x: slicer_ir::mm_to_units(a.x - nx),
                                y: slicer_ir::mm_to_units(a.y - ny),
                            },
                        ],
                    },
                    holes: Vec::new(),
                });
            }
        }
        out
    }
    let left = swept(left);
    let right = swept(right);
    left.iter().any(|a| {
        right.iter().any(|b| {
            let overlap = slicer_core::polygon_ops::intersection(
                std::slice::from_ref(a),
                std::slice::from_ref(b),
            );
            overlap
                .iter()
                .map(|p| {
                    p.contour
                        .points
                        .iter()
                        .enumerate()
                        .map(|(i, x)| {
                            let y = &p.contour.points[(i + 1) % p.contour.points.len()];
                            (x.x as f64) * (y.y as f64) - (y.x as f64) * (x.y as f64)
                        })
                        .sum::<f64>()
                        .abs()
                        * 0.5
                })
                .sum::<f64>()
                > 0.0
        })
    })
}

/// Apply one module invocation's [`LayerStageCommit`] to the per-layer arena,
/// including the stage's own pre/post hooks (ADR-0020).
///
/// This is the deep replacement for the `apply_entity_order_proposal` →
/// `commit_layer_outputs` → inline-seam-injection → anchor-override protocol that
/// was previously replayed across four call sites in `execute_single_layer_inner`.
/// Each arm sequences its own hooks; the type makes a forgotten step a compile
/// error rather than a silent regression.
///
/// Anchor note: the `PathOptimization` arm stamps `ordered_entities.len()-1`
/// (per-invocation, "end of layer") onto the four deferred groups here, while
/// travel-move `entity_id`s are resolved later, at end-of-layer assembly, against
/// the final entity list. That asymmetry is inherent — the final list does not
/// exist until every stage has run.
pub(crate) fn apply(
    arena: &mut LayerArena,
    commit: LayerStageCommit,
    ctx: &StageApplyContext<'_>,
) -> Result<(), slicer_ir::LayerStageError> {
    match commit {
        LayerStageCommit::SeedLayerCollection(lc) => {
            let _ = arena.take_layer_collection(); // clear any auto-assembled one
            arena.set_layer_collection(lc);
        }
        LayerStageCommit::AnchoredEvents(mut collections) => {
            for collection in &collections {
                for entity in &collection.events {
                    validate_anchored_entity(entity).map_err(|message| {
                        slicer_ir::LayerStageError::FatalModule {
                            stage_id: ctx.stage_id.to_string(),
                            module_id: ctx.module_id.to_string(),
                            message,
                        }
                    })?;
                }
            }
            commit_ordered_event_collections(&mut collections);
            // ADR-0076 (packet orca-feature-gaps_61): accumulate across
            // multiple Layer::Support writers (traditional-support interface
            // anchors + body-holder anchors) instead of replacing, so all
            // off-grid anchored batches survive in one layer.
            let mut existing = arena.take_anchored_event_collections().unwrap_or_default();
            existing.extend(collections);
            arena.set_anchored_event_collections(existing);
        }
        LayerStageCommit::Perimeters(mut ir) => {
            let _ = arena.take_perimeter();
            // Seam back-fill and fill partition are independent (one reads/writes
            // `resolved_seam`, the other `infill_areas`), so back-filling the
            // owned IR before commit is equivalent to the original take→set→
            // partition→take→inject→set sequence, without the double round-trip.
            if let Some(seam_plan) = ctx.seam_plan {
                backfill_resolved_seam(&mut ir, seam_plan, ctx.layer_index);
            }
            arena
                .set_perimeter(ir)
                .map_err(|e| slicer_ir::LayerStageError::ArenaCommit { source: e })?;
            crate::region_partition::sync_perimeter_infill_areas_into_slice(
                arena,
                ctx.layer_index,
            )?;
        }
        LayerStageCommit::PerimetersPostProcess(incoming) => {
            let mut original = arena.take_perimeter();
            if let (Some(seam_plan), Some(orig_perim)) = (ctx.seam_plan, original.as_mut()) {
                backfill_resolved_seam(orig_perim, seam_plan, ctx.layer_index);
            }
            // Full-source join by `(object_id, region_id, ordered chain)`, not
            // positional index and not the pair alone: a post-process module
            // that drops a region must not mis-route preserved fields, and a
            // sibling variant differing only by chain must not borrow another
            // variant's preserved fields.
            match (incoming, original) {
                (Some(mut ir_owned), Some(orig_perim)) => {
                    for region in ir_owned.regions.iter_mut() {
                        let Some(orig_region) = orig_perim.regions.iter().find(|r| {
                            r.object_id == region.object_id
                                && r.region_id == region.region_id
                                && r.variant_chain == region.variant_chain
                        }) else {
                            continue;
                        };
                        if region.resolved_seam.is_none() {
                            if let Some(rs) = &orig_region.resolved_seam {
                                region.resolved_seam = Some(rs.clone());
                            }
                        }
                        if region.infill_areas.is_empty() {
                            region.infill_areas = orig_region.infill_areas.clone();
                        }
                        if region.seam_candidates.is_empty() {
                            region.seam_candidates = orig_region.seam_candidates.clone();
                        }
                    }
                    arena
                        .set_perimeter(ir_owned)
                        .map_err(|e| slicer_ir::LayerStageError::ArenaCommit { source: e })?;
                }
                (Some(ir_owned), None) => {
                    arena
                        .set_perimeter(ir_owned)
                        .map_err(|e| slicer_ir::LayerStageError::ArenaCommit { source: e })?;
                }
                (None, Some(orig_perim)) => {
                    arena
                        .set_perimeter(orig_perim)
                        .map_err(|e| slicer_ir::LayerStageError::ArenaCommit { source: e })?;
                }
                (None, None) => {}
            }
            if arena.perimeter().is_some() {
                crate::region_partition::sync_perimeter_infill_areas_into_slice(
                    arena,
                    ctx.layer_index,
                )?;
            }
        }
        LayerStageCommit::Infill(ir) => {
            let mut ir = ir;
            let next = arena.infill().map(next_global_infill_tag).unwrap_or(0);
            remap_infill_order_locks_from(&mut ir, next)?;
            // Raft transport (packet 240b): the delivered raft polygons commit
            // onto SliceIR (SlicedRegion.raft_fill) for the matching regions,
            // regardless of arena InfillIR merge history, before the path-IR
            // merge — the raft module's footprint seed and emitted fill both
            // ride SliceIR.
            if !ir.raft_regions.is_empty() {
                if let Some(mut slice) = arena.take_slice() {
                    for raft_region in &ir.raft_regions {
                        // Delivery and commit retain raw source IDs; join the
                        // slice by the same complete ordered source identity.
                        if let Some(slice_region) = slice.regions.iter_mut().find(|candidate| {
                            candidate.object_id == raft_region.object_id
                                && candidate.region_id == raft_region.region_id
                                && candidate.variant_chain == raft_region.variant_chain
                        }) {
                            slice_region.raft_fill.extend(raft_region.polygons.clone());
                        }
                    }
                    arena
                        .set_slice(slice)
                        .map_err(|e| slicer_ir::LayerStageError::ArenaCommit { source: e })?;
                }
            }
            let existing = arena.take_infill();
            if let Some(mut existing) = existing {
                merge_infill_ir(&mut existing, ir);
                arena
                    .set_infill(existing)
                    .map_err(|e| slicer_ir::LayerStageError::ArenaCommit { source: e })?;
            } else {
                arena
                    .set_infill(ir)
                    .map_err(|e| slicer_ir::LayerStageError::ArenaCommit { source: e })?;
            }
        }
        LayerStageCommit::InfillPostProcess(ir) => {
            let mut ir = ir;
            if let Some(previous) = arena.infill() {
                validate_infill_order_locks(previous, &ir).map_err(|message| {
                    slicer_ir::LayerStageError::OrderLockViolation { message }
                })?;
            }
            let next = arena.infill().map(next_global_infill_tag).unwrap_or(0);
            remap_infill_order_locks_from(&mut ir, next)?;
            // Internal bridges have a single producer: the ShellClassification
            // prepass authors `internal_bridge_areas` + per-polygon angles and
            // the fill module holding the bridge claim emits them. This arm
            // only commits the module's InfillIR.
            let _ = arena.take_infill();
            arena
                .set_infill(ir)
                .map_err(|e| slicer_ir::LayerStageError::ArenaCommit { source: e })?;
        }
        LayerStageCommit::Support(ir) => {
            let mut incoming = ir;
            if let Some(mut existing) = arena.take_support() {
                let mut drop_existing = vec![false; existing.entries.len()];
                let mut drop_incoming = vec![false; incoming.entries.len()];
                for (incoming_index, incoming_entry) in incoming.entries.iter().enumerate() {
                    for (existing_index, existing_entry) in existing.entries.iter().enumerate() {
                        if incoming_entry.family_id != existing_entry.family_id
                            && support_entries_overlap(incoming_entry, existing_entry)
                        {
                            drop_incoming[incoming_index] = true;
                            drop_existing[existing_index] = true;
                        }
                    }
                }
                for (index, entry) in existing.entries.iter().enumerate() {
                    if drop_existing[index] {
                        for demand_id in &entry.demand_ids {
                            arena.push_support_routing_diagnostic(
                                crate::blackboard::SupportRoutingDiagnostic {
                                    family_id: entry.family_id.clone(),
                                    body_id: entry.body_id.clone(),
                                    demand_id: demand_id.clone(),
                                    reason: "cross-family swept-path overlap".to_string(),
                                },
                            );
                        }
                    }
                }
                for (index, entry) in incoming.entries.iter().enumerate() {
                    if drop_incoming[index] {
                        for demand_id in &entry.demand_ids {
                            arena.push_support_routing_diagnostic(
                                crate::blackboard::SupportRoutingDiagnostic {
                                    family_id: entry.family_id.clone(),
                                    body_id: entry.body_id.clone(),
                                    demand_id: demand_id.clone(),
                                    reason: "cross-family swept-path overlap".to_string(),
                                },
                            );
                        }
                    }
                }
                existing.entries = existing
                    .entries
                    .into_iter()
                    .enumerate()
                    .filter_map(|(index, entry)| (!drop_existing[index]).then_some(entry))
                    .collect();
                incoming.entries = incoming
                    .entries
                    .into_iter()
                    .enumerate()
                    .filter_map(|(index, entry)| (!drop_incoming[index]).then_some(entry))
                    .collect();
                existing.entries.extend(incoming.entries);
                incoming = existing;
            }
            arena
                .set_support(incoming)
                .map_err(|e| slicer_ir::LayerStageError::ArenaCommit { source: e })?;
        }
        LayerStageCommit::SupportWithAnchoredEvents {
            support,
            anchored_events,
        } => {
            apply(arena, LayerStageCommit::Support(support), ctx)?;
            apply(
                arena,
                LayerStageCommit::AnchoredEvents(anchored_events),
                ctx,
            )?;
        }
        LayerStageCommit::SupportPostProcess(ir) => {
            let _ = arena.take_support();
            arena
                .set_support(ir)
                .map_err(|e| slicer_ir::LayerStageError::ArenaCommit { source: e })?;
        }
        LayerStageCommit::SupportPostProcessWithAnchoredEvents {
            support,
            anchored_events,
        } => {
            apply(arena, LayerStageCommit::SupportPostProcess(support), ctx)?;
            apply(
                arena,
                LayerStageCommit::AnchoredEvents(anchored_events),
                ctx,
            )?;
        }
        LayerStageCommit::PathOptimization(c) => {
            // Apply the entity-order proposal first — it permutes the staged
            // `ordered_entities` the anchor and downstream emit will reference.
            if let Some(ref proposal) = c.order_proposal {
                apply_entity_order_proposal(arena, proposal).map_err(|message| {
                    slicer_ir::LayerStageError::FatalModule {
                        stage_id: ctx.stage_id.to_string(),
                        module_id: ctx.module_id.to_string(),
                        message,
                    }
                })?;
            }
            // End-of-layer anchor, computed once from arena state. The producer
            // carried no anchor for these four groups (ADR-0020), so there is no
            // placeholder to override — the lie cannot exist.
            let anchor = arena
                .layer_collection()
                .map(|lc| lc.ordered_entities.len().saturating_sub(1) as u32)
                .unwrap_or(0);

            for tc in c.tool_changes {
                arena.push_deferred_tool_change(tc);
            }
            for hop_height in c.z_hops {
                if !hop_height.is_finite() || hop_height <= 0.0 {
                    return Err(slicer_ir::LayerStageError::FatalModule {
                        stage_id: ctx.stage_id.to_string(),
                        module_id: ctx.module_id.to_string(),
                        message: format!(
                            "Layer::PathOptimization push-z-hop rejected: \
                             hop-height={hop_height} is not finite and strictly positive"
                        ),
                    });
                }
                arena.push_deferred_z_hop(slicer_ir::ZHop {
                    after_entity_index: anchor,
                    hop_height,
                });
            }
            for kind in c.annotations {
                arena.push_deferred_annotation(slicer_ir::LayerAnnotation {
                    after_entity_index: anchor,
                    kind,
                });
            }
            for r in c.retracts {
                arena.push_deferred_retract(crate::blackboard::DeferredRetract {
                    after_entity_index: anchor,
                    length: r.length,
                    speed: r.speed,
                    is_unretract: r.is_unretract,
                    mode: r.mode,
                });
            }
            for t in c.travel_moves {
                arena.push_deferred_travel_move(crate::blackboard::DeferredTravelMove {
                    after_entity_index: anchor,
                    x: t.x,
                    y: t.y,
                    z: t.z,
                    f: t.f,
                });
            }
        }
    }
    Ok(())
}

/// Merge `incoming`'s regions into `existing` in place.
///
/// `Layer::Infill` runs multiple modules per layer that each write
/// disjoint fields of `InfillRegion` (rectilinear/gyroid populate
/// `sparse_infill` / `solid_infill`; top-surface-ironing populates
/// `ironing`). When the layer-arena `infill` slot is already occupied,
/// the dispatch layer calls this helper to append per-region paths
/// instead of failing with `SlotAlreadyOccupied`.
///
/// Regions match on `(object_id, region_id, variant_chain)` with ordered chains.
/// A region present in `incoming` but not `existing` is pushed as-is. The schema_version /
/// global_layer_index of `existing` win on conflict.
fn merge_infill_ir(existing: &mut InfillIR, incoming: InfillIR) {
    for new_region in incoming.regions {
        match existing.regions.iter_mut().find(|r| {
            r.object_id == new_region.object_id
                && r.region_id == new_region.region_id
                && r.variant_chain == new_region.variant_chain
        }) {
            Some(target) => {
                target.sparse_infill.extend(new_region.sparse_infill);
                target.solid_infill.extend(new_region.solid_infill);
                target.ironing.extend(new_region.ironing);
                target
                    .internal_bridge_infill
                    .extend(new_region.internal_bridge_infill);
                // Packet 64: one holder writes the narrow internal-solid bucket
                // per region under the internal-solid claim, so concatenation is
                // the Layer::Infill merge rule (same as the path buckets).
                target
                    .narrow_internal_solid_fill
                    .extend(new_region.narrow_internal_solid_fill);
            }
            None => existing.regions.push(new_region),
        }
    }
    existing.raft_regions.extend(incoming.raft_regions);
}

#[cfg(test)]
mod tests {
    /// Packet 64: `merge_infill_ir` concatenates the narrow internal-solid
    /// bucket, exactly as it concatenates the path buckets. One holder writes it
    /// per region under the internal-solid claim, so concatenation is the
    /// `Layer::Infill` merge rule.
    #[test]
    fn merge_infill_ir_concatenates_the_narrow_internal_solid_bucket() {
        let rectangle = |min_x: f32, max_x: f32| slicer_ir::ExPolygon {
            contour: slicer_ir::Polygon {
                points: vec![
                    slicer_ir::Point2::from_mm(min_x, 0.0),
                    slicer_ir::Point2::from_mm(max_x, 0.0),
                    slicer_ir::Point2::from_mm(max_x, 1.0),
                    slicer_ir::Point2::from_mm(min_x, 1.0),
                ],
            },
            holes: Vec::new(),
        };
        // exhaustive: this fixture pins every InfillRegion field the merge assertion reads.
        let region = |polygons: Vec<slicer_ir::ExPolygon>| slicer_ir::InfillRegion {
            object_id: "obj".to_string(),
            region_id: 0,
            variant_chain: Vec::new(),
            sparse_infill: Vec::new(),
            solid_infill: Vec::new(),
            ironing: Vec::new(),
            internal_bridge_infill: Vec::new(),
            narrow_internal_solid_fill: polygons,
        };
        let mut existing = slicer_ir::InfillIR {
            regions: vec![region(vec![rectangle(0.0, 1.0)])],
            ..slicer_ir::InfillIR::default()
        };
        let incoming = slicer_ir::InfillIR {
            regions: vec![region(vec![rectangle(2.0, 3.0)])],
            ..slicer_ir::InfillIR::default()
        };

        super::merge_infill_ir(&mut existing, incoming);

        assert_eq!(existing.regions.len(), 1, "one region per identity");
        assert_eq!(
            existing.regions[0].narrow_internal_solid_fill,
            vec![rectangle(0.0, 1.0), rectangle(2.0, 3.0)],
            "the narrow bucket must concatenate across Layer::Infill outputs"
        );
    }

    #[test]
    fn ensure_infill_slot_committed_fills_an_unoccupied_infill_slot() {
        // Regression (wave_overhang_bridge_fill_e2e): work-free layers left
        // the Layer::InfillPostProcess slot unoccupied, so its typed tap failed
        // with TapSourceUnavailable mid-model instead of capturing the
        // empty-but-present IR the stage boundary guarantees.
        let mut arena = super::LayerArena::new();
        assert!(arena.infill().is_none());
        super::ensure_infill_slot_committed(&mut arena, "Layer::InfillPostProcess");
        assert!(
            arena.infill().is_some(),
            "the InfillPostProcess boundary must commit even when no module did"
        );

        let mut other = super::LayerArena::new();
        super::ensure_infill_slot_committed(&mut other, "Layer::Support");
        assert!(other.infill().is_none(), "other stages keep skip-on-empty");
    }

    fn anchored_entity(width: f32, flow_factor: f32) -> slicer_ir::AnchoredEntity {
        // Pins every AnchoredEntity field so a future transport widening
        // fails here instead of silently defaulting (E=0 class).
        // exhaustive: every field pinned intentionally.
        slicer_ir::AnchoredEntity {
            local_id: 1,
            anchor_global_layer_index: 0,
            geometry: slicer_ir::AnchoredGeometryContract::Planar { z: 2000 },
            input_capabilities: Vec::new(),
            output_capabilities: Vec::new(),
            provenance: slicer_ir::AnchoredEntityProvenance {
                requesting_feature: String::new(),
                source_plan_entry: String::new(),
            },
            path_points: vec![
                // exhaustive: fixture pins every Point3WithWidth field
                slicer_ir::Point3WithWidth {
                    x: 0.0,
                    y: 0.0,
                    z: 0.2,
                    width,
                    flow_factor,
                    overhang_quartile: None,
                    dist_to_top_mm: 0.0,
                    overhang_distance_mm: None,
                },
            ],
            role: slicer_ir::ExtrusionRole::SupportMaterial,
        }
    }

    #[test]
    fn validate_anchored_entity_rejects_non_positive_width_and_flow() {
        assert!(super::validate_anchored_entity(&anchored_entity(0.0, 1.0))
            .unwrap_err()
            .contains("width must be finite and positive"));
        assert!(super::validate_anchored_entity(&anchored_entity(0.4, 0.0))
            .unwrap_err()
            .contains("flow_factor must be finite and positive"));
    }

    #[test]
    fn support_tool_selection_assigns_entities() {
        fn path(role: slicer_ir::ExtrusionRole) -> slicer_ir::ExtrusionPath3D {
            let point = slicer_ir::Point3WithWidth {
                x: 1.0,
                y: 1.0,
                z: 0.2,
                width: 0.4,
                flow_factor: 1.0,
                overhang_quartile: None,
                overhang_distance_mm: None,
                ..Default::default()
            };
            // exhaustive: this test intentionally pins the path defaults.
            slicer_ir::ExtrusionPath3D {
                points: vec![point, point],
                role,
                speed_factor: 1.0,
                tool_index: None,
                order_lock: None,
            }
        }

        let support = slicer_ir::SupportIR {
            entries: vec![
                slicer_ir::SupportEntry {
                    paths: vec![path(slicer_ir::ExtrusionRole::SupportMaterial)],
                    ..Default::default()
                },
                slicer_ir::SupportEntry {
                    paths: vec![path(slicer_ir::ExtrusionRole::SupportInterface)],
                    ..Default::default()
                },
                slicer_ir::SupportEntry {
                    paths: vec![path(slicer_ir::ExtrusionRole::SupportMaterial)],
                    ..Default::default()
                },
                slicer_ir::SupportEntry {
                    paths: vec![path(slicer_ir::ExtrusionRole::Ironing)],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let mut raw_config = std::collections::HashMap::new();
        raw_config.insert("support_filament", slicer_ir::ConfigValue::Int(2));
        raw_config.insert("support_interface_filament", slicer_ir::ConfigValue::Int(3));
        let support_tools = crate::run::parse_support_tool_selection(&raw_config, 1);

        let entities = super::assemble_ordered_entities_with_support_identities(
            0,
            false,
            None,
            None,
            Some(&support),
            None,
            None,
            support_tools,
        )
        .0;

        assert_eq!(
            entities
                .iter()
                .map(|entity| entity.tool_index)
                .collect::<Vec<_>>(),
            vec![1, 2, 1, 2]
        );
    }

    #[test]
    fn support_tool_selection_default_keeps_tool_zero() {
        fn path(role: slicer_ir::ExtrusionRole) -> slicer_ir::ExtrusionPath3D {
            let point = slicer_ir::Point3WithWidth {
                x: 1.0,
                y: 1.0,
                z: 0.2,
                width: 0.4,
                flow_factor: 1.0,
                overhang_quartile: None,
                overhang_distance_mm: None,
                ..Default::default()
            };
            // exhaustive: this test intentionally pins the path defaults.
            slicer_ir::ExtrusionPath3D {
                points: vec![point, point],
                role,
                speed_factor: 1.0,
                tool_index: None,
                order_lock: None,
            }
        }

        let support = slicer_ir::SupportIR {
            entries: vec![
                slicer_ir::SupportEntry {
                    paths: vec![path(slicer_ir::ExtrusionRole::SupportMaterial)],
                    ..Default::default()
                },
                slicer_ir::SupportEntry {
                    paths: vec![path(slicer_ir::ExtrusionRole::SupportInterface)],
                    ..Default::default()
                },
                slicer_ir::SupportEntry {
                    paths: vec![path(slicer_ir::ExtrusionRole::SupportMaterial)],
                    ..Default::default()
                },
                slicer_ir::SupportEntry {
                    paths: vec![path(slicer_ir::ExtrusionRole::Ironing)],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        let entities = super::assemble_ordered_entities_with_support_identities(
            0,
            false,
            None,
            None,
            Some(&support),
            None,
            None,
            super::SupportToolSelection::default(),
        )
        .0;

        assert!(entities.iter().all(|entity| entity.tool_index == 0));
    }

    #[test]
    fn support_interface_not_for_body_moves_colliding_body_off_interface_tool() {
        fn path(role: slicer_ir::ExtrusionRole) -> slicer_ir::ExtrusionPath3D {
            let point = slicer_ir::Point3WithWidth {
                x: 1.0,
                y: 1.0,
                z: 0.2,
                width: 0.4,
                flow_factor: 1.0,
                overhang_quartile: None,
                overhang_distance_mm: None,
                ..Default::default()
            };
            // exhaustive: this test intentionally pins the path defaults.
            slicer_ir::ExtrusionPath3D {
                points: vec![point, point],
                role,
                speed_factor: 1.0,
                tool_index: None,
                order_lock: None,
            }
        }

        let support = slicer_ir::SupportIR {
            entries: vec![
                slicer_ir::SupportEntry {
                    paths: vec![path(slicer_ir::ExtrusionRole::SupportMaterial)],
                    ..Default::default()
                },
                slicer_ir::SupportEntry {
                    paths: vec![path(slicer_ir::ExtrusionRole::SupportInterface)],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        // Two tools; both selectors collide on tool 1. Default true advances
        // the body to tool 0 while the interface stays on tool 1.
        let mut colliding = std::collections::HashMap::new();
        colliding.insert(
            "filament_density".to_string(),
            slicer_ir::ConfigValue::List(vec![
                slicer_ir::ConfigValue::Float(1.24),
                slicer_ir::ConfigValue::Float(1.24),
            ]),
        );
        colliding.insert(
            "support_filament".to_string(),
            slicer_ir::ConfigValue::Int(2),
        );
        colliding.insert(
            "support_interface_filament".to_string(),
            slicer_ir::ConfigValue::Int(2),
        );
        let gated = crate::run::parse_support_tool_selection(&colliding, 2);
        let entities = super::assemble_ordered_entities_with_support_identities(
            0,
            false,
            None,
            None,
            Some(&support),
            None,
            None,
            gated,
        )
        .0;
        assert_eq!(
            entities
                .iter()
                .map(|entity| entity.tool_index)
                .collect::<Vec<_>>(),
            vec![0, 1]
        );

        // Explicit false permits the body to share the interface tool.
        colliding.insert(
            "support_interface_not_for_body".to_string(),
            slicer_ir::ConfigValue::Bool(false),
        );
        let ungated = crate::run::parse_support_tool_selection(&colliding, 2);
        let entities = super::assemble_ordered_entities_with_support_identities(
            0,
            false,
            None,
            None,
            Some(&support),
            None,
            None,
            ungated,
        )
        .0;
        assert_eq!(
            entities
                .iter()
                .map(|entity| entity.tool_index)
                .collect::<Vec<_>>(),
            vec![1, 1]
        );
    }

    /// AC-1 — P125 WI-2 / B: a region whose four tool resolvers all return
    /// `None` must produce a `RegionKey.region_id` of `DEFAULT_TOOL` (0), never
    /// the paint-variant IDENTITY (`region.region_id`).
    ///
    /// The captured OOM value was `0x3E8281949ECA9508`; when cast to `u32` that
    /// yields 2_664_076_552, driving a 9.9 GiB allocation in `emit.rs`.
    ///
    /// NOTE: `assemble_ordered_entities` is `pub(crate)`, so this test lives
    /// here rather than in `tests/integration/`. Run with:
    ///   cargo test -p slicer-runtime -- tool_fallback_never_leaks_region_identity
    #[test]
    fn tool_fallback_never_leaks_region_identity() {
        use slicer_ir::{
            ExtrusionPath3D, ExtrusionRole, InfillIR, InfillRegion, LoopType, PerimeterIR,
            PerimeterRegion, Point3WithWidth, SemVer, WallBoundaryType, WallFeatureFlags, WallLoop,
            WidthProfile,
        };

        // A paint-variant IDENTITY large enough to produce a 9.9 GiB alloc
        // when passed as u32 to vec![0.0f32; max_tool+1].
        const IDENTITY: u64 = 0x3E8281949ECA9508;

        let schema_version = SemVer {
            major: 1,
            minor: 0,
            patch: 0,
        };

        // One wall-loop point; spatial lookup will return None (no SliceIR).
        let pt = Point3WithWidth {
            x: 1.0,
            y: 1.0,
            z: 0.2,
            width: 0.4,
            flow_factor: 1.0,
            overhang_quartile: None,
            overhang_distance_mm: None,
            ..Default::default()
        };
        // exhaustive: this test intentionally pins the path defaults.
        let wall_path = ExtrusionPath3D {
            points: vec![pt, pt],
            role: ExtrusionRole::OuterWall,
            speed_factor: 1.0,
            tool_index: None,
            order_lock: None,
        };
        // feature_flags: tool_index = None  → paint_tool resolver returns None
        let flags = WallFeatureFlags {
            tool_index: None,
            fuzzy_skin: false,
            is_bridge: false,
            is_thin_wall: false,
            skip_ironing: false,
            ..Default::default()
        };
        // exhaustive: WallLoop explicit test fixture preserves boundary data
        let wall = WallLoop {
            perimeter_index: 0,
            loop_type: LoopType::Outer,
            path: wall_path.clone(),
            width_profile: WidthProfile::default(),
            feature_flags: vec![flags],
            boundary_type: WallBoundaryType::Interior,
        };

        let perimeter = PerimeterIR {
            schema_version,
            global_layer_index: 0,
            regions: vec![PerimeterRegion {
                object_id: "obj".to_string(),
                region_id: IDENTITY, // the dangerous identity
                walls: vec![wall],
                infill_areas: Vec::new(),
                seam_candidates: Vec::new(),
                resolved_seam: None,
                ..Default::default()
            }],
        };

        // Infill path — also no resolvable tool.
        let infill = InfillIR {
            schema_version,
            global_layer_index: 0,
            raft_regions: Vec::new(),
            regions: vec![InfillRegion {
                object_id: "obj".to_string(),
                region_id: IDENTITY,
                sparse_infill: vec![wall_path.clone()],
                solid_infill: Vec::new(),
                ..Default::default()
            }],
        };

        // No slice (no variant_tool), no region_map (no modifier_tool),
        // no support — all four resolvers will return None at both sites.
        let entities = super::assemble_ordered_entities_with_support_identities(
            0,
            false,
            Some(&perimeter),
            Some(&infill),
            None, // support
            None, // region_map  → modifier_tool = None
            None, // slice       → variant_tool = None, spatial_tool = None
            super::SupportToolSelection::default(),
        )
        .0;

        assert!(
            !entities.is_empty(),
            "expected at least one PrintEntity (wall + infill)"
        );
        for entity in &entities {
            // Post region_id↔tool split: the TOOL lives in the first-class
            // `tool_index` (a pure selector). When all four resolvers return
            // None it falls back to DEFAULT_TOOL=0 — the paint-variant IDENTITY
            // can never reach the tool slot (the packet-125 9.9 GiB OOM).
            assert_eq!(
                entity.tool_index, 0,
                "tool_index must be DEFAULT_TOOL=0 on fallback, \
                 not the paint-variant identity {IDENTITY:#x}; got {:#x}",
                entity.tool_index
            );
            // And the identity is correctly PRESERVED in its own slot
            // (`region_key.region_id`) — the split keeps the back-reference the
            // postpasses depend on, instead of zeroing it (packet-125 floor).
            assert_eq!(
                entity.region_key.region_id, IDENTITY,
                "region_key.region_id must preserve the region IDENTITY {IDENTITY:#x} \
                 (no longer overwritten by the tool); got {:#x}",
                entity.region_key.region_id
            );
        }
    }

    /// Every `*_filament_id` key drives the tool of its own roles and no
    /// other: the six-key family routed through one role→tool map (canonical
    /// `LayerTools::extruder`, `GCode/ToolOrdering.cpp`). Run with:
    ///   cargo test -p slicer-runtime -- feature_filament_selection_routes_each_role
    #[test]
    fn feature_filament_selection_routes_each_role_to_its_configured_tool() {
        use slicer_ir::{
            ExtrusionPath3D, ExtrusionRole, InfillIR, InfillRegion, LoopType, PerimeterIR,
            PerimeterRegion, Point3WithWidth, SemVer, WallBoundaryType, WallFeatureFlags, WallLoop,
            WidthProfile,
        };

        let schema_version = SemVer {
            major: 1,
            minor: 0,
            patch: 0,
        };
        fn path(role: ExtrusionRole) -> ExtrusionPath3D {
            let pt = Point3WithWidth {
                x: 1.0,
                y: 1.0,
                z: 0.2,
                width: 0.4,
                flow_factor: 1.0,
                overhang_quartile: None,
                overhang_distance_mm: None,
                ..Default::default()
            };
            // exhaustive: this test intentionally pins the path defaults.
            ExtrusionPath3D {
                points: vec![pt, pt],
                role,
                speed_factor: 1.0,
                tool_index: None,
                order_lock: None,
            }
        }
        fn wall(role: ExtrusionRole) -> WallLoop {
            // exhaustive: WallLoop explicit test fixture preserves boundary data
            WallLoop {
                perimeter_index: 0,
                loop_type: LoopType::Outer,
                path: path(role),
                width_profile: WidthProfile::default(),
                feature_flags: vec![WallFeatureFlags {
                    tool_index: None,
                    ..Default::default()
                }],
                boundary_type: WallBoundaryType::Interior,
            }
        }

        let perimeter = PerimeterIR {
            schema_version,
            global_layer_index: 0,
            regions: vec![PerimeterRegion {
                object_id: "obj".to_string(),
                region_id: 0,
                walls: vec![
                    wall(ExtrusionRole::OuterWall),
                    wall(ExtrusionRole::InnerWall),
                    wall(ExtrusionRole::ThinWall),
                    wall(ExtrusionRole::GapFill),
                ],
                infill_areas: Vec::new(),
                seam_candidates: Vec::new(),
                resolved_seam: None,
                ..Default::default()
            }],
        };
        let infill = InfillIR {
            schema_version,
            global_layer_index: 0,
            raft_regions: Vec::new(),
            // exhaustive: every region vector pinned so an unrouted role fails here
            regions: vec![InfillRegion {
                object_id: "obj".to_string(),
                region_id: 0,
                variant_chain: Vec::new(),
                sparse_infill: vec![
                    path(ExtrusionRole::SparseInfill),
                    path(ExtrusionRole::BridgeInfill),
                    path(ExtrusionRole::Custom("unknown".to_string())),
                ],
                solid_infill: vec![
                    path(ExtrusionRole::InternalSolidInfill),
                    path(ExtrusionRole::TopSolidInfill),
                    path(ExtrusionRole::BottomSolidInfill),
                ],
                ironing: vec![path(ExtrusionRole::Ironing)],
                internal_bridge_infill: vec![path(ExtrusionRole::InternalBridgeInfill)],
                narrow_internal_solid_fill: Vec::new(),
            }],
        };

        // One distinct tool per key; the `Custom` role has no selector.
        let selection = super::SupportToolSelection {
            tool_count: 7,
            // exhaustive: one distinct tool per key is the test's point
            feature_filaments: super::FeatureFilamentSelection {
                sparse: Some(1),
                internal_solid: Some(2),
                top_surface: Some(3),
                bottom_surface: Some(4),
                inner_wall: Some(5),
                outer_wall: Some(6),
            },
            ..Default::default()
        };
        let entities = super::assemble_ordered_entities_with_support_identities(
            0,
            false,
            Some(&perimeter),
            Some(&infill),
            None,
            None,
            None,
            selection,
        )
        .0;

        assert_eq!(
            entities
                .iter()
                .map(|entity| entity.tool_index)
                .collect::<Vec<_>>(),
            // walls: outer/inner/thin/gap — then sparse, bridge, custom(0),
            // internal-solid, top, bottom, ironing(top), internal-bridge(sparse)
            vec![6, 5, 6, 6, 1, 1, 0, 2, 3, 4, 3, 1]
        );
    }

    /// Default (all-inherit) selection changes nothing: every role keeps the
    /// pre-existing resolution (tool 0 with no paint, variant, or modifier).
    #[test]
    fn feature_filament_selection_default_is_identity() {
        use slicer_ir::{
            ExtrusionPath3D, ExtrusionRole, InfillIR, InfillRegion, LoopType, PerimeterIR,
            PerimeterRegion, Point3WithWidth, SemVer, WallBoundaryType, WallFeatureFlags, WallLoop,
            WidthProfile,
        };

        let schema_version = SemVer {
            major: 1,
            minor: 0,
            patch: 0,
        };
        let pt = Point3WithWidth {
            x: 1.0,
            y: 1.0,
            z: 0.2,
            width: 0.4,
            flow_factor: 1.0,
            overhang_quartile: None,
            overhang_distance_mm: None,
            ..Default::default()
        };
        // exhaustive: this test intentionally pins the path defaults.
        let wall_path = ExtrusionPath3D {
            points: vec![pt, pt],
            role: ExtrusionRole::OuterWall,
            speed_factor: 1.0,
            tool_index: None,
            order_lock: None,
        };
        // exhaustive: WallLoop explicit test fixture preserves boundary data
        let wall = WallLoop {
            perimeter_index: 0,
            loop_type: LoopType::Outer,
            path: wall_path.clone(),
            width_profile: WidthProfile::default(),
            feature_flags: vec![WallFeatureFlags {
                tool_index: None,
                ..Default::default()
            }],
            boundary_type: WallBoundaryType::Interior,
        };
        let perimeter = PerimeterIR {
            schema_version,
            global_layer_index: 0,
            regions: vec![PerimeterRegion {
                object_id: "obj".to_string(),
                region_id: 0,
                walls: vec![wall],
                infill_areas: Vec::new(),
                seam_candidates: Vec::new(),
                resolved_seam: None,
                ..Default::default()
            }],
        };
        let infill = InfillIR {
            schema_version,
            global_layer_index: 0,
            raft_regions: Vec::new(),
            regions: vec![InfillRegion {
                object_id: "obj".to_string(),
                region_id: 0,
                sparse_infill: vec![wall_path.clone()],
                solid_infill: vec![ExtrusionPath3D {
                    role: ExtrusionRole::TopSolidInfill,
                    ..wall_path.clone()
                }],
                ..Default::default()
            }],
        };

        let entities = super::assemble_ordered_entities_with_support_identities(
            0,
            false,
            Some(&perimeter),
            Some(&infill),
            None,
            None,
            None,
            super::SupportToolSelection::default(),
        )
        .0;

        assert!(!entities.is_empty());
        assert!(entities.iter().all(|entity| entity.tool_index == 0));
    }

    /// Map ruling Q4: a paint-derived tool wins over an explicit
    /// feature-filament selector; the selector applies where paint is silent.
    #[test]
    fn paint_derived_tool_wins_over_feature_filament_selection() {
        use slicer_ir::{
            ExtrusionPath3D, ExtrusionRole, InfillIR, InfillRegion, LoopType, PerimeterIR,
            PerimeterRegion, Point3WithWidth, SemVer, WallBoundaryType, WallFeatureFlags, WallLoop,
            WidthProfile,
        };

        let schema_version = SemVer {
            major: 1,
            minor: 0,
            patch: 0,
        };
        let pt = Point3WithWidth {
            x: 1.0,
            y: 1.0,
            z: 0.2,
            width: 0.4,
            flow_factor: 1.0,
            overhang_quartile: None,
            overhang_distance_mm: None,
            ..Default::default()
        };
        // exhaustive: this test intentionally pins the path defaults.
        let painted_path = ExtrusionPath3D {
            points: vec![pt, pt],
            role: ExtrusionRole::OuterWall,
            speed_factor: 1.0,
            tool_index: None,
            order_lock: None,
        };
        // exhaustive: WallLoop explicit test fixture preserves boundary data
        let painted_wall = WallLoop {
            perimeter_index: 0,
            loop_type: LoopType::Outer,
            path: painted_path,
            width_profile: WidthProfile::default(),
            feature_flags: vec![WallFeatureFlags {
                tool_index: Some(2),
                ..Default::default()
            }],
            boundary_type: WallBoundaryType::Interior,
        };
        // exhaustive: WallLoop explicit test fixture preserves boundary data
        let plain_wall = WallLoop {
            perimeter_index: 1,
            loop_type: LoopType::Outer,
            // exhaustive: this test intentionally pins the path defaults.
            path: ExtrusionPath3D {
                points: vec![pt, pt],
                role: ExtrusionRole::OuterWall,
                speed_factor: 1.0,
                tool_index: None,
                order_lock: None,
            },
            width_profile: WidthProfile::default(),
            feature_flags: vec![WallFeatureFlags {
                tool_index: None,
                ..Default::default()
            }],
            boundary_type: WallBoundaryType::Interior,
        };
        let perimeter = PerimeterIR {
            schema_version,
            global_layer_index: 0,
            regions: vec![PerimeterRegion {
                object_id: "obj".to_string(),
                region_id: 0,
                walls: vec![painted_wall, plain_wall],
                infill_areas: Vec::new(),
                seam_candidates: Vec::new(),
                resolved_seam: None,
                ..Default::default()
            }],
        };
        let infill = InfillIR {
            schema_version,
            global_layer_index: 0,
            raft_regions: Vec::new(),
            regions: vec![InfillRegion {
                object_id: "obj".to_string(),
                region_id: 0,
                sparse_infill: Vec::new(),
                solid_infill: Vec::new(),
                ..Default::default()
            }],
        };

        let selection = super::SupportToolSelection {
            tool_count: 3,
            feature_filaments: super::FeatureFilamentSelection {
                outer_wall: Some(1),
                ..Default::default()
            },
            ..Default::default()
        };
        let entities = super::assemble_ordered_entities_with_support_identities(
            0,
            false,
            Some(&perimeter),
            Some(&infill),
            None,
            None,
            None,
            selection,
        )
        .0;

        assert_eq!(
            entities
                .iter()
                .map(|entity| entity.tool_index)
                .collect::<Vec<_>>(),
            vec![2, 1]
        );
    }
}

/// The registry-backed property for the paint-derived dominant-tool rule
/// (`H-RUNTIME-TOOL-DOMINANCE`), including its tie and mutation controls; see
/// `layer_executor/property_tests.rs`.
///
/// The attributes are stacked rather than combined into
/// `#[cfg(all(test, feature = "property_testing"))]`: `xtask`'s literal scanner
/// recognizes an exact `#[cfg(test)]` ident and treats the module as test-only
/// code, so the stacked form keeps these fixtures visible to both the
/// struct-literal and test-quality scanners.
#[cfg(test)]
#[cfg(feature = "property_testing")]
mod property_tests;
