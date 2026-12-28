//! Direct native-module dispatcher for integrated hosts without `wasmtime`.
//!
//! The native request/response arms are shared with the external dispatcher.
//! External components fail explicitly; integrated modules never enter a
//! browser Wasm-in-Wasm host.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use slicer_ir::is_modifier_namespace_id as ir_is_modifier_namespace_id;
use slicer_ir::{GCodeCommand, GlobalLayer, LayerCollectionIR, StageId};
use slicer_scheduler::execution_plan::module_matches_active_region;
use slicer_sdk::native::{NativePostpassInput, NativeStageEntry};
use slicer_sdk::traits::LayerPlanningObject;

use crate::binding::{
    CompiledModuleLive, FinalizationStageInput, LayerStageInput, PostpassStageInput,
    PrepassStageInput,
};
use crate::host;
use crate::instance::WasmEngine;
use crate::traits::{
    FinalizationStageRunner, LayerStageRunner, PostpassStageRunner, PrepassStageRunner,
};

/// Structured runtime dispatch error with full diagnostic context.
#[derive(Debug, Clone)]
pub struct DispatchError {
    /// Module identifier from manifest.
    pub module_id: String,
    /// Stage being executed.
    pub stage_id: String,
    /// Export function name that was targeted.
    pub export_name: String,
    /// Phase where the error occurred.
    pub phase: DispatchPhase,
    /// Human-readable root cause.
    pub reason: String,
}

/// Phase within the dispatch lifecycle where an error occurred.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispatchPhase {
    /// No compiled component available for the module.
    MissingComponent,
    /// Unknown stage ID with no export mapping.
    UnknownStage,
    /// Typed host import linker setup failed.
    LinkerSetup,
    /// Per-call execution context creation failed (resource push error).
    ContextCreation,
    /// Typed component-model instantiation through bindgen failed.
    TypedInstantiation,
    /// Typed export call through the component-model boundary failed.
    TypedExportCall,
    /// Collected guest output failed validation or arena commit.
    OutputCommit,
}

impl std::fmt::Display for DispatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "dispatch error for module '{}' at stage '{}' (export '{}', phase {:?}): {}",
            self.module_id, self.stage_id, self.export_name, self.phase, self.reason
        )
    }
}

impl std::error::Error for DispatchError {}

/// Log a module error that the WIT contract says the host continues past.
///
/// `common.wit`'s `module-error.fatal` doc and `slicer-sdk`'s `error.rs`
/// ("If false, host logs and continues") define `fatal = false` as a
/// degraded-success signal, not a stage abort. Every dispatch path (layer,
/// prepass, finalization, postpass — wasm and native) routes its non-fatal
/// arm through this one warning so the policy has a single source.
fn warn_non_fatal_module_error(
    module_id: &str,
    stage_id: &str,
    export_name: Option<&str>,
    module_err: &slicer_sdk::error::ModuleError,
) {
    match export_name {
        Some(export_name) => log::warn!(
            "module {} at stage {} (export `{}`) reported non-fatal error (code={}): {}",
            module_id,
            stage_id,
            export_name,
            module_err.code,
            module_err.message
        ),
        None => log::warn!(
            "module {} at stage {} reported non-fatal error (code={}): {}",
            module_id,
            stage_id,
            module_err.code,
            module_err.message
        ),
    }
}

/// Dispatcher for directly linked integrated modules.
pub struct WasmRuntimeDispatcher {
    _engine: Arc<WasmEngine>,
    layer_planning_objects: Arc<[LayerPlanningObject]>,
}

impl WasmRuntimeDispatcher {
    /// Create an integrated dispatcher. The engine placeholder is retained only
    /// for API compatibility with the external dispatcher.
    #[must_use]
    pub fn new(engine: Arc<WasmEngine>) -> Self {
        Self {
            _engine: engine,
            layer_planning_objects: Arc::from([]),
        }
    }

    /// Supply host-resolved records consumed by `PrePass::LayerPlanning`.
    #[must_use]
    pub fn with_layer_planning_objects(mut self, objects: Vec<LayerPlanningObject>) -> Self {
        self.layer_planning_objects = objects.into();
        self
    }
}

thread_local! {
    static AUTHORED_COLORING_CAPTURE: std::cell::RefCell<Option<Vec<crate::marshal::AuthoredColoringContext>>> =
        const { std::cell::RefCell::new(None) };
}

/// Emit suppressed log repeats. Direct native calls use the log facade immediately.
pub fn emit_module_log_repeat_summary() {}

/// Forward module logs to the host log facade.
pub fn forward_module_logs(module_id: &str, messages: &[(String, String)]) {
    for (level, message) in messages {
        log::log!(log::Level::Info, "module {module_id}: [{level}] {message}");
    }
}

/// Support carrier regions (SchemaBridgeMap ticket 19).
///
/// Support is planned in the free air under an overhang, so a family may hold
/// bodies on a layer where its region has NO cross-section at all — a
/// modifier-minted sub-region below the overhang it modifies, or a floating
/// part above nothing. Both Tier-2 gates (`module_receives_slice_region` in
/// this file, and the per-layer scheduler in
/// `crates/slicer-runtime/src/layer_executor.rs`) key on
/// `layer.active_regions`, which only lists regions with geometry, so the
/// family renderer was never invoked there and the planned column vanished
/// between the plan and the G-code (measured: traditional support planned on
/// layers 0..=123 of `resources/support_test_modifier_normal_in_tree.3mf`,
/// renderer dispatched on 125..=149 only).
///
/// Returns one empty-geometry `SlicedRegion` per `(object, region)` that the
/// support plan claims on `layer_index` for a family the module holds and
/// that the slice does not already carry. The renderer only reads the
/// identity (and `effective_layer_height`, borrowed from a sibling region of
/// the same object when one exists) to look up its plan entries.
pub fn support_carrier_regions(
    module_id: &str,
    module_claims: &[String],
    layer_index: u32,
    support_plan: Option<&slicer_ir::SupportPlanIR>,
    slice: Option<&slicer_ir::SliceIR>,
    region_map: Option<&slicer_ir::RegionMapIR>,
) -> Vec<slicer_ir::SlicedRegion> {
    crate::selection::support_carrier_regions(
        module_id,
        module_claims,
        layer_index,
        support_plan,
        slice,
        region_map,
    )
}

pub(crate) fn module_receives_slice_region(
    module_id: &str,
    module_claims: &[String],
    layer: &GlobalLayer,
    region: &slicer_ir::SlicedRegion,
) -> bool {
    if !module_claims.iter().any(|claim| {
        claim.starts_with("support-family:")
            || claim == "claim:support-base-fill"
            || claim == "claim:support-interface-fill"
    }) {
        return true;
    }
    layer.active_regions.iter().any(|active| {
        active.object_id == region.object_id
            && active.region_id == region.region_id
            && module_matches_active_region(module_id, module_claims, active)
    })
}

/// Build a `(object_id, region_id) → PerimeterRegion` index for a layer's
/// `PerimeterIR`. Shared with `slicer-runtime::region_partition`, which uses
/// the same index to detect virtual paint-variant regions (a slice region with
/// no `PerimeterIR` entry of its own shares its base region's wall geometry —
/// packets 92–95, ADR-0028 §Amendment 2026-07-01).
pub fn perimeter_region_index(
    perimeter: &slicer_ir::PerimeterIR,
) -> HashMap<(&slicer_ir::ObjectId, slicer_ir::RegionId), &slicer_ir::PerimeterRegion> {
    perimeter
        .regions
        .iter()
        .map(|r| ((&r.object_id, r.region_id), r))
        .collect()
}

/// Modifier sub-region id inversion (packet 132): ids carry the dedicated
/// namespace bit over a `base * MODIFIER_VARIANT_REGION_ID_STRIDE + hash`
/// payload with `hash != 0` (see `slicer_ir::modifier_sub_region_id`). The same
/// `slicer-ir` predicate and stride serve the region-map kernel
/// (`slicer-core::algos::region_mapping`) and the Tier-2 mint
/// (`slicer-runtime::region_partition`) — one source so every namespace
/// judgement in the pipeline agrees.
pub(crate) fn is_modifier_namespace_id(id: u64) -> bool {
    ir_is_modifier_namespace_id(id)
}

/// ADR-0028 §Amendment wall-source predicate.
///
/// Returns `Some(base_region_id)` iff `region` borrows another region's walls:
///   * a paint-variant region (non-empty `variant_chain`) WITHOUT its own
///     `PerimeterIR` entry — inverts `paint_segmentation::paint_variant_region_id`
///     (`base * STRIDE + hash`) via `slicer_ir::paint_variant_base_region_id`; or
///   * a modifier sub-region (packet 132): id in the modifier namespace with an
///     empty `variant_chain` and no own `PerimeterIR` entry — masks the namespace
///     bit and inverts the payload to the base id.
///
/// Returns `None` when the region has its own `PerimeterIR` entry (it owns its
/// walls) or is a base region.
pub fn wall_source_region_id(
    has_own_perimeter_entry: bool,
    region: &slicer_ir::SlicedRegion,
) -> Option<slicer_ir::RegionId> {
    if has_own_perimeter_entry {
        return None;
    }
    // Modifier sub-region (packet 132): the namespace id encodes its parent,
    // whether that parent is BASE or a painted variant.
    if is_modifier_namespace_id(region.region_id) {
        return slicer_ir::modifier_base_region_id(region.region_id);
    }
    // Paint-variant arm (ADR-0028 §Amendment): non-empty variant_chain, no own
    // perimeter entry → shares the base region's walls. A namespace-marked id
    // is not invertible through the paint path; the modifier arm above already
    // returned for those, so a `None` here is defensive.
    if region.variant_chain.is_empty() {
        return None;
    }
    slicer_ir::paint_variant_base_region_id(region.region_id)
}

/// ADR-0028 §Amendment tool-index precedence — pinned HERE, in one function:
///
/// (a) the region's `variant_chain` carries a `("material", ToolIndex(n))`
///     entry → `n` (extraction idiom mirrors slicer-core
///     `region_mapping.rs` `chain_tool_index`); else
/// (b) the interned `RegionMapIR` config for this region key carries an
///     `extensions["extruder"]` non-negative integer → that value (exact
///     variant key first, then the base key with an empty chain); else
/// (c) `0` (default tool).
pub fn resolve_region_tool_index(
    variant_chain: &[(String, slicer_ir::PaintValue)],
    region_map: Option<&slicer_ir::RegionMapIR>,
    layer_index: u32,
    object_id: &slicer_ir::ObjectId,
    region_id: slicer_ir::RegionId,
) -> u32 {
    // (a) painted material tool.
    for (sem_name, value) in variant_chain {
        if sem_name == "material" {
            if let slicer_ir::PaintValue::ToolIndex(n) = value {
                return *n;
            }
        }
    }
    // (b) modifier-volume config delta: RegionMapIR extensions["extruder"].
    if let Some(rm) = region_map {
        let region_id = crate::selection::map_space_region_id(region_id, variant_chain);
        let mk_key = |chain: Vec<(String, slicer_ir::PaintValue)>| slicer_ir::RegionKey {
            global_layer_index: layer_index,
            object_id: object_id.clone(),
            region_id,
            variant_chain: chain,
        };
        for key in [mk_key(variant_chain.to_vec()), mk_key(Vec::new())] {
            if rm.entries.contains_key(&key) {
                if let Some(slicer_ir::ConfigValue::Int(n)) =
                    rm.config_for(&key).extensions.get("extruder")
                {
                    if *n >= 0 {
                        return *n as u32;
                    }
                }
            }
        }
    }
    // (c) default tool.
    0
}

/// Translate current product identity into full-origin indexed key space.
pub(crate) fn indexed_region_origin(
    object_id: &slicer_ir::ObjectId,
    region_id: slicer_ir::RegionId,
    variant_chain: &[(String, slicer_ir::PaintValue)],
) -> crate::marshal::OriginId {
    crate::marshal::OriginId {
        object_id: object_id.clone(),
        region_id: crate::selection::map_space_region_id(region_id, variant_chain),
        variant_chain: variant_chain.to_vec(),
    }
}

/// Match a model target's exact build-time authority, never a sibling chain.
pub(crate) fn selected_model_target<'a>(
    selection: &'a crate::selection::LayerSelection,
    origin: &crate::marshal::OriginId,
) -> Option<&'a crate::selection::SelectedLayerTarget> {
    selection.targets.iter().find(|target| {
        matches!(&target.source, crate::selection::LayerTargetSource::Model { key, .. }
            if key.object_id == origin.object_id
                && key.region_id == origin.region_id
                && key.variant_chain == origin.variant_chain)
    })
}

/// Indexed tool resolution reads build-time host metadata, not module config. Direct legacy
/// builders retain the live-map exact-then-empty-chain resolution above.
pub(crate) fn resolve_region_tool_index_with_selection(
    variant_chain: &[(String, slicer_ir::PaintValue)],
    region_map: Option<&slicer_ir::RegionMapIR>,
    layer_index: u32,
    object_id: &slicer_ir::ObjectId,
    region_id: slicer_ir::RegionId,
    selection: Option<&crate::selection::LayerSelection>,
) -> u32 {
    let Some(selection) = selection else {
        return resolve_region_tool_index(
            variant_chain,
            region_map,
            layer_index,
            object_id,
            region_id,
        );
    };
    for (semantic, value) in variant_chain {
        if let ("material", slicer_ir::PaintValue::ToolIndex(tool)) = (semantic.as_str(), value) {
            return *tool;
        }
    }
    selected_model_target(
        selection,
        &indexed_region_origin(object_id, region_id, variant_chain),
    )
    .and_then(|target| target.resolved_role_tool)
    .unwrap_or(0)
}

// ── Host-local OrderedEntityView projection (used by Layer::PathOptimization) ──

/// Host-local projection of a single staged
/// `LayerCollectionIR.ordered_entities[i]` entry.
#[derive(Debug, Clone)]
pub struct OrderedEntityView {
    /// Index into the host-staged `LayerCollectionIR.ordered_entities`
    /// at the time this snapshot was projected.
    pub original_index: u32,
    /// Resolved tool/extruder index of the entity (first-class selector since
    /// the region_id↔tool split; the guest reads this, not `region_key.region_id`).
    pub tool_index: u32,
    /// Optional stable ordering lock carried by the extrusion path.
    pub order_lock: Option<u64>,
    /// Region key of the entity at `original_index`.
    pub region_key: slicer_ir::RegionKey,
    /// Extrusion role of the entity's path.
    pub role: slicer_ir::ExtrusionRole,
    /// First point of `path.points`.
    pub start_point: slicer_ir::Point3WithWidth,
    /// Last point of `path.points`.
    pub end_point: slicer_ir::Point3WithWidth,
    /// Number of points in `path.points`.
    pub point_count: u32,
}

/// Project the host-staged `LayerCollectionIR.ordered_entities` into
/// a snapshot list of [`OrderedEntityView`] for one
/// `Layer::PathOptimization` invocation.
///
/// This version takes an `Option<&LayerCollectionIR>` directly (IR-typed,
/// no LayerArena reference needed).
pub fn project_ordered_entities_from(
    layer_collection: Option<&slicer_ir::LayerCollectionIR>,
) -> Vec<OrderedEntityView> {
    let Some(lc) = layer_collection else {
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
                tool_index: entity.tool_index,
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

/// Install `topology` as the native module's host-computed tool topology for
/// one invocation (ADR-0075).
///
/// The single place a native entry's `slicer_sdk::host::{tool_count,
/// extruder_count, extruder_for_tool}` answer is installed. Callers pass the
/// exact topology the equivalent WASM leg hands its `HostExecutionContext`, so
/// the two legs cannot report different counts: a module's bound config view
/// for most legs, the layer selection's own topology on the Layer leg.
pub(crate) fn with_native_topology<R>(
    topology: &slicer_ir::ConfigTopology,
    run: impl FnOnce() -> R,
) -> R {
    slicer_sdk::host::with_tool_topology(
        slicer_sdk::host::ToolTopology {
            tool_count: topology.tool_count.max(1),
            extruder_count: topology.extruder_count.max(1),
            filament_map: if topology.filament_map.is_empty() {
                vec![0]
            } else {
                topology.filament_map.clone()
            },
        },
        run,
    )
}

/// Install the module's host-computed tool topology for one native invocation.
///
/// A natively-linked module reads `slicer_sdk::host::tool_count` /
/// `extruder_count` / `extruder_for_tool` exactly like a WASM guest, so every
/// native entry — prepass, finalization and both postpass forms — runs inside
/// the same scope. The topology comes from the module's own bound config view,
/// which the plan carries; a module with no two-tier authority reports the
/// single-tool machine.
fn with_native_tool_topology<R>(module: &CompiledModuleLive<'_>, run: impl FnOnce() -> R) -> R {
    with_native_topology(module.config_view.topology(), run)
}

/// Topology a native Layer entry runs under (ADR-0075).
///
/// The WASM Layer leg installs `selection.tool_topology` on its
/// `HostExecutionContext` (`dispatch_layer_call` → `set_scoped_config`), so the
/// native leg reads the same field rather than the module's bound view. The two
/// differ exactly when a `LayerSelection` was built from a
/// `ScopedConfigSources` that `build_live_execution_plan` never saw; reading the
/// module view there made a native module report a single-tool machine for a
/// multi-tool print the WASM module saw correctly.
///
/// The module view is the fallback only for a selection that carries no topology
/// at all (`ConfigTopology::default()`, all zeros) — a production selection is
/// filled with `ConfigTopology::single()` at minimum by `build_layer`.
fn native_layer_topology<'a>(
    selection: &'a crate::selection::LayerSelection,
    module: &'a CompiledModuleLive<'_>,
) -> &'a slicer_ir::ConfigTopology {
    if selection.tool_topology.tool_count > 0 {
        &selection.tool_topology
    } else {
        module.config_view.topology()
    }
}

fn build_dispatch_authored_coloring_context(
    selection: &crate::selection::LayerSelection,
) -> crate::marshal::AuthoredColoringContext {
    let mut granted_regions = std::collections::HashSet::new();
    let mut region_tools = HashMap::new();
    for target in &selection.targets {
        if let crate::selection::LayerTargetSource::Model { key, .. } = &target.source {
            // Grants and host tool authority retain the delivered SOURCE identity.
            let origin = crate::marshal::OriginId {
                object_id: key.object_id.clone(),
                region_id: key.region_id,
                variant_chain: key.variant_chain.clone(),
            };
            if target.authored_coloring {
                granted_regions.insert(origin.clone());
            }
            if let Some(tool) = target.resolved_role_tool {
                // Preserve paint-over-extruder precedence: a material-painted
                // source keeps its paint resolution downstream.
                let painted = key.variant_chain.iter().any(|(semantic, value)| {
                    semantic == "material" && matches!(value, slicer_ir::PaintValue::ToolIndex(_))
                });
                if !painted {
                    region_tools.insert(origin, tool);
                }
            }
        }
    }
    let context = crate::marshal::AuthoredColoringContext {
        // Host-computed, not config-derived: the range check must not depend on
        // whether this module happened to declare a per-tool key (ADR-0075).
        tool_count: selection.tool_topology.tool_count,
        granted_regions,
        region_tools,
    };
    AUTHORED_COLORING_CAPTURE.with(|capture| {
        if let Some(contexts) = capture.borrow_mut().as_mut() {
            contexts.push(context.clone());
        }
    });
    context
}

impl WasmRuntimeDispatcher {
    /// Invoke a selected prepared Layer module through its frozen fresh adapter.
    /// Input selection, marshalling and commit reconstruction are shared with
    /// ordinary dispatch; synthetic host anchored work never enters this method.
    #[allow(clippy::too_many_arguments)]
    pub fn run_prepared_stage(
        &self,
        stage_id: &StageId,
        layer: &GlobalLayer,
        module: &CompiledModuleLive<'_>,
        input: LayerStageInput<'_>,
        binding: &crate::preparation::FrozenPreparationBinding,
        owner: &crate::preparation::PreparationOwner,
    ) -> Result<Option<slicer_ir::LayerStageCommit>, slicer_ir::LayerStageError> {
        self.run_prepared_stage_with_failure(
            stage_id, layer, module, input, binding, owner, &mut None,
        )
    }

    /// Internal runtime observation adapter; not part of the prepared module API.
    #[doc(hidden)]
    #[allow(clippy::too_many_arguments)]
    pub fn run_prepared_stage_with_failure(
        &self,
        stage_id: &StageId,
        layer: &GlobalLayer,
        module: &CompiledModuleLive<'_>,
        input: LayerStageInput<'_>,
        binding: &crate::preparation::FrozenPreparationBinding,
        owner: &crate::preparation::PreparationOwner,
        failure: &mut Option<Arc<crate::preparation::PreparationFailure>>,
    ) -> Result<Option<slicer_ir::LayerStageCommit>, slicer_ir::LayerStageError> {
        self.run_layer_stage(
            stage_id,
            layer,
            module,
            input,
            Some((binding, owner)),
            failure,
        )
    }

    fn run_layer_stage(
        &self,
        stage_id: &StageId,
        layer: &GlobalLayer,
        module: &CompiledModuleLive<'_>,
        input: LayerStageInput<'_>,
        prepared: Option<(
            &crate::preparation::FrozenPreparationBinding,
            &crate::preparation::PreparationOwner,
        )>,
        preparation_failure: &mut Option<Arc<crate::preparation::PreparationFailure>>,
    ) -> Result<Option<slicer_ir::LayerStageCommit>, slicer_ir::LayerStageError> {
        let module_id_str = module.module_id.as_str();
        let selection = input
            .selection
            .ok_or_else(|| slicer_ir::LayerStageError::FatalModule {
                stage_id: stage_id.clone(),
                module_id: module.module_id.clone(),
                message: "scheduled layer module has no selection".to_string(),
            })?;
        if !selection.invoke {
            return Ok(None);
        }
        let stage_export = slicer_schema::stage_by_id(stage_id)
            .map(|stage| stage.stage_id)
            .ok_or_else(|| slicer_ir::LayerStageError::FatalModule {
                stage_id: stage_id.clone(),
                module_id: module.module_id.clone(),
                message: "unknown stage ID".to_string(),
            })?;
        let effective_config_view = (*selection.invocation_config).clone();
        let mut held_claims_map = HashMap::new();
        let mut config_fields_per_region = HashMap::new();
        for target in &selection.targets {
            if let crate::selection::LayerTargetSource::Model { key, members } = &target.source {
                for member in std::iter::once(key).chain(members.iter()) {
                    let origin = crate::marshal::OriginId {
                        object_id: member.object_id.clone(),
                        region_id: member.region_id,
                        variant_chain: member.variant_chain.clone(),
                    };
                    held_claims_map.insert(origin.clone(), target.held_claims.clone());
                    config_fields_per_region
                        .insert(origin, host::config_view_to_data(&target.config).fields);
                }
            }
        }
        if stage_export != "Layer::Infill" {
            if let Some(perimeter) = input.perimeter {
                for region in &perimeter.regions {
                    // Perimeter products are stored under their exact SOURCE
                    // identity; the temporary map-space address is never the
                    // delivered key.
                    let authority = crate::marshal::OriginId {
                        object_id: region.object_id.clone(),
                        region_id: region.region_id,
                        variant_chain: region.variant_chain.clone(),
                    };
                    if let Some(config) = selection.perimeter_configs.get(&authority) {
                        config_fields_per_region
                            .insert(authority, host::config_view_to_data(config).fields);
                    }
                }
            }
        }
        let model_origins: std::collections::HashSet<_> =
            config_fields_per_region.keys().cloned().collect();
        for target in &selection.targets {
            if let crate::selection::LayerTargetSource::SupportCarrier {
                object_id,
                region_id,
                variant_chain,
                ..
            } = &target.source
            {
                let origin = crate::marshal::OriginId {
                    object_id: object_id.clone(),
                    region_id: *region_id,
                    variant_chain: variant_chain.clone(),
                };
                if model_origins.contains(&origin) {
                    return Err(slicer_ir::LayerStageError::FatalModule {
                        stage_id: stage_id.clone(),
                        module_id: module.module_id.clone(),
                        message: format!(
                            "internal consistency: support carrier collides with model authority: {origin:?}"
                        ),
                    });
                }
                // Distinct carrier provenance may share a full source origin;
                // every such handle explicitly carries invocation authority.
                held_claims_map.insert(origin.clone(), target.held_claims.clone());
                config_fields_per_region.insert(
                    origin,
                    host::config_view_to_data(&selection.invocation_config).fields,
                );
            }
        }
        let authored_coloring_ctx = build_dispatch_authored_coloring_context(selection);
        let transport = crate::marshal::transport::assemble_layer_transport_for_stage(
            selection,
            layer.index,
            input.slice,
            input.perimeter,
            input.support_plan.as_deref(),
            input.prepared_regions,
            input.surface_classification,
            stage_export != "Layer::PerimetersPostProcess",
        );
        if let Some(entry) = &module.native_entry {
            let stage_export = slicer_schema::stage_by_id(stage_id)
                .map(|s| s.stage_id)
                .ok_or_else(|| slicer_ir::LayerStageError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module.module_id.clone(),
                    message: "unknown stage ID".to_string(),
                })?;
            let NativeStageEntry::Layer(entry) = entry else {
                return Err(slicer_ir::LayerStageError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module.module_id.clone(),
                    message: "native entry family does not match layer runner".to_string(),
                });
            };
            let request = crate::marshal::native::build_native_layer_request_from_selection(
                stage_export,
                layer.index,
                &input,
                module,
                selection,
                &transport,
                layer.is_raft,
            );
            let topology = native_layer_topology(selection, module);
            let mesh_guard = slicer_sdk::host::install_mesh_source_guard(Box::new(
                crate::host::NativeMeshSource {
                    mesh: std::sync::Arc::clone(&input.mesh),
                },
            ));
            let response = if let Some((binding, owner)) = prepared {
                match binding.with_native_plan(owner, |frozen_entry| {
                    let NativeStageEntry::Layer(frozen_entry) = frozen_entry else {
                        return Err(slicer_sdk::error::ModuleError::fatal(
                            57400,
                            "native entry family does not match layer runner",
                        ));
                    };
                    with_native_topology(topology, || frozen_entry(&request))
                }) {
                    Ok(response) => response,
                    // WIT `module-error.fatal` contract: a prepared native
                    // entry that reports `fatal = false` is a degraded success,
                    // exactly like the ordinary leg below and the wasm leg.
                    // Log, record no preparation failure (there is none — the
                    // prepare phase succeeded) and continue with no commit.
                    Err(crate::preparation::PreparationFailure::Module(module_err))
                        if !module_err.fatal =>
                    {
                        warn_non_fatal_module_error(
                            &module.module_id,
                            stage_id,
                            Some(stage_export),
                            &module_err,
                        );
                        return Ok(None);
                    }
                    Err(error) => {
                        let message = error.to_string();
                        *preparation_failure = Some(Arc::new(error));
                        return Err(slicer_ir::LayerStageError::FatalModule {
                            stage_id: stage_id.clone(),
                            module_id: module.module_id.clone(),
                            message,
                        });
                    }
                }
            } else {
                match with_native_topology(topology, || entry(&request)) {
                    Ok(response) => response,
                    // WIT `module-error.fatal` contract: `fatal = false` is a
                    // degraded success. The host logs it and continues with no
                    // module-injected output instead of failing the layer.
                    Err(module_err) if !module_err.fatal => {
                        warn_non_fatal_module_error(
                            &module.module_id,
                            stage_id,
                            Some(stage_export),
                            &module_err,
                        );
                        return Ok(None);
                    }
                    Err(module_err) => {
                        return Err(slicer_ir::LayerStageError::FatalModule {
                            stage_id: stage_id.clone(),
                            module_id: module.module_id.clone(),
                            message: format!(
                                "module error (code={}, fatal={}): {}",
                                module_err.code, module_err.fatal, module_err.message
                            ),
                        });
                    }
                }
            };
            drop(mesh_guard);
            return crate::marshal::native::commit_native_layer_response_with_authored(
                &response,
                stage_export,
                layer.index,
                input.support_plan.as_deref(),
                Some(&authored_coloring_ctx),
                crate::marshal::native::native_untagged_origin_fallback(&request),
            )
            .map_err(|message| slicer_ir::LayerStageError::FatalModule {
                stage_id: stage_id.clone(),
                module_id: module.module_id.clone(),
                message,
            });
        }
        Err(slicer_ir::LayerStageError::FatalModule {
            stage_id: stage_id.clone(),
            module_id: module.module_id.clone(),
            message: "external WASM components require the native `wasmtime` feature; this build supports integrated modules only".to_string(),
        })
    }
}

impl PrepassStageRunner for WasmRuntimeDispatcher {
    fn run_stage(
        &self,
        stage_id: &StageId,
        module: &CompiledModuleLive<'_>,
        input: PrepassStageInput<'_>,
    ) -> Result<slicer_core::PrepassStageOutput, slicer_ir::PrepassRunnerError> {
        if let Some(entry) = &module.native_entry {
            let stage_export = slicer_schema::stage_by_id(stage_id)
                .map(|s| s.stage_id)
                .ok_or_else(|| slicer_ir::PrepassRunnerError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module.module_id.clone(),
                    message: "unknown stage ID".to_string(),
                })?;
            let NativeStageEntry::Prepass(entry) = entry else {
                return Err(slicer_ir::PrepassRunnerError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module.module_id.clone(),
                    message: "native entry family does not match prepass runner".to_string(),
                });
            };
            let response = match with_native_tool_topology(module, || {
                entry(
                    &crate::marshal::native::build_native_prepass_request(
                        stage_export,
                        &input,
                        module,
                    ),
                    Some(&self.layer_planning_objects),
                )
            }) {
                Ok(response) => response,
                // WIT `module-error.fatal` contract: `fatal = false` is a
                // degraded success. The host logs it and continues with no
                // module-injected output instead of failing the stage.
                Err(module_err) if !module_err.fatal => {
                    warn_non_fatal_module_error(
                        &module.module_id,
                        stage_id,
                        Some(stage_export),
                        &module_err,
                    );
                    return Ok(slicer_core::PrepassStageOutput::None);
                }
                Err(module_err) => {
                    return Err(slicer_ir::PrepassRunnerError::FatalModule {
                        stage_id: stage_id.clone(),
                        module_id: module.module_id.clone(),
                        message: format!(
                            "module error (code={}, fatal={}): {}",
                            module_err.code, module_err.fatal, module_err.message
                        ),
                    });
                }
            };
            return crate::marshal::native::commit_native_prepass_response_with_inputs(
                &response,
                stage_export,
                input.layer_plan.as_deref(),
                input.region_map.as_deref(),
                Some(module.config_view.as_ref()),
            )
            .map_err(|message| slicer_ir::PrepassRunnerError::FatalModule {
                stage_id: stage_id.clone(),
                module_id: module.module_id.clone(),
                message,
            });
        }
        Err(slicer_ir::PrepassRunnerError::FatalModule {
            stage_id: stage_id.clone(),
            module_id: module.module_id.clone(),
            message: "external WASM components require the native `wasmtime` feature; this build supports integrated modules only".to_string(),
        })
    }
}

impl LayerStageRunner for WasmRuntimeDispatcher {
    fn run_stage(
        &self,
        stage_id: &StageId,
        layer: &GlobalLayer,
        module: &CompiledModuleLive<'_>,
        input: LayerStageInput<'_>,
    ) -> Result<Option<slicer_ir::LayerStageCommit>, slicer_ir::LayerStageError> {
        self.run_layer_stage(stage_id, layer, module, input, None, &mut None)
    }
}

impl FinalizationStageRunner for WasmRuntimeDispatcher {
    fn run_stage(
        &self,
        stage_id: &StageId,
        module: &CompiledModuleLive<'_>,
        input: FinalizationStageInput<'_>,
        layers: &mut Vec<LayerCollectionIR>,
    ) -> Result<slicer_ir::FinalizationOutput, slicer_ir::FinalizationError> {
        if let Some(entry) = &module.native_entry {
            let stage_export = slicer_schema::stage_by_id(stage_id)
                .map(|s| s.stage_id)
                .ok_or_else(|| slicer_ir::FinalizationError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module.module_id.clone(),
                    message: "unknown stage ID".to_string(),
                })?;
            let NativeStageEntry::Finalization(entry) = entry else {
                return Err(slicer_ir::FinalizationError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module.module_id.clone(),
                    message: "native entry family does not match finalization runner".to_string(),
                });
            };
            let _mesh_guard = slicer_sdk::host::install_mesh_source_guard(Box::new(
                crate::host::NativeMeshSource {
                    mesh: std::sync::Arc::clone(&input.mesh),
                },
            ));
            let response = match with_native_tool_topology(module, || {
                entry(&crate::marshal::native::build_native_finalization_request(
                    stage_export,
                    &input,
                    module,
                    layers,
                ))
            }) {
                Ok(response) => response,
                // WIT `module-error.fatal` contract: `fatal = false` means the
                // host logs and continues with no module-injected output, so
                // the layer set stays exactly as it arrived. Only a fatal=true
                // error fails the stage.
                Err(module_err) if !module_err.fatal => {
                    warn_non_fatal_module_error(
                        &module.module_id,
                        stage_id,
                        Some(stage_export),
                        &module_err,
                    );
                    return Ok(slicer_ir::FinalizationOutput::NonFatalError {
                        message: module_err.to_string(),
                    });
                }
                Err(module_err) => {
                    return Err(slicer_ir::FinalizationError::FatalModule {
                        stage_id: stage_id.clone(),
                        module_id: module.module_id.clone(),
                        message: format!(
                            "module error (code={}, fatal={}): {}",
                            module_err.code, module_err.fatal, module_err.message
                        ),
                    });
                }
            };
            return crate::marshal::native::commit_native_finalization_response(
                response, module, stage_id, layers,
            )
            .map_err(|message| slicer_ir::FinalizationError::FatalModule {
                stage_id: stage_id.clone(),
                module_id: module.module_id.clone(),
                message,
            });
        }
        Err(slicer_ir::FinalizationError::FatalModule {
            stage_id: stage_id.clone(),
            module_id: module.module_id.clone(),
            message: "external WASM components require the native `wasmtime` feature; this build supports integrated modules only".to_string(),
        })
    }
}

impl PostpassStageRunner for WasmRuntimeDispatcher {
    fn run_gcode_postprocess(
        &self,
        stage_id: &StageId,
        module: &CompiledModuleLive<'_>,
        input: PostpassStageInput<'_>,
        commands: &mut Vec<GCodeCommand>,
    ) -> Result<slicer_ir::PostpassOutput, slicer_ir::PostpassError> {
        if let Some(entry) = &module.native_entry {
            let stage_export = slicer_schema::stage_by_id(stage_id)
                .map(|s| s.stage_id)
                .ok_or_else(|| slicer_ir::PostpassError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module.module_id.clone(),
                    message: "unknown stage ID".to_string(),
                })?;
            let NativeStageEntry::Postpass(entry) = entry else {
                return Err(slicer_ir::PostpassError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module.module_id.clone(),
                    message: "native entry family does not match postpass runner".to_string(),
                });
            };
            let response = match with_native_tool_topology(module, || {
                entry(&crate::marshal::native::build_native_postpass_request(
                    stage_export,
                    &input,
                    module,
                    NativePostpassInput::Gcode(commands.clone()),
                ))
            }) {
                Ok(response) => response,
                // WIT `module-error.fatal` contract: `fatal = false` means the
                // host logs and continues with no module-injected output; the
                // command stream is left exactly as it arrived. Only a
                // fatal=true error fails the stage.
                Err(module_err) if !module_err.fatal => {
                    warn_non_fatal_module_error(
                        &module.module_id,
                        stage_id,
                        Some(stage_export),
                        &module_err,
                    );
                    return Ok(slicer_ir::PostpassOutput::NonFatalError {
                        message: module_err.to_string(),
                    });
                }
                Err(module_err) => {
                    return Err(slicer_ir::PostpassError::FatalModule {
                        stage_id: stage_id.clone(),
                        module_id: module.module_id.clone(),
                        message: format!(
                            "module error (code={}, fatal={}): {}",
                            module_err.code, module_err.fatal, module_err.message
                        ),
                    });
                }
            };
            return crate::marshal::native::commit_native_postpass_response(
                response,
                Some(commands),
            )
            .map_err(|message| slicer_ir::PostpassError::FatalModule {
                stage_id: stage_id.clone(),
                module_id: module.module_id.clone(),
                message,
            });
        }
        Err(slicer_ir::PostpassError::FatalModule {
            stage_id: stage_id.clone(),
            module_id: module.module_id.clone(),
            message: "external WASM components require the native `wasmtime` feature; this build supports integrated modules only".to_string(),
        })
    }

    fn run_text_postprocess(
        &self,
        stage_id: &StageId,
        module: &CompiledModuleLive<'_>,
        input: PostpassStageInput<'_>,
        text: String,
    ) -> Result<slicer_ir::PostpassOutput, slicer_ir::PostpassError> {
        if let Some(entry) = &module.native_entry {
            let stage_export = slicer_schema::stage_by_id(stage_id)
                .map(|s| s.stage_id)
                .ok_or_else(|| slicer_ir::PostpassError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module.module_id.clone(),
                    message: "unknown stage ID".to_string(),
                })?;
            let NativeStageEntry::Postpass(entry) = entry else {
                return Err(slicer_ir::PostpassError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module.module_id.clone(),
                    message: "native entry family does not match postpass runner".to_string(),
                });
            };
            let response = match with_native_tool_topology(module, || {
                entry(&crate::marshal::native::build_native_postpass_request(
                    stage_export,
                    &input,
                    module,
                    NativePostpassInput::Text(text),
                ))
            }) {
                Ok(response) => response,
                // WIT `module-error.fatal` contract: `fatal = false` means the
                // host logs and continues. No module-injected text replaces the
                // incoming text. Only a fatal=true error fails the stage.
                Err(module_err) if !module_err.fatal => {
                    warn_non_fatal_module_error(
                        &module.module_id,
                        stage_id,
                        Some(stage_export),
                        &module_err,
                    );
                    return Ok(slicer_ir::PostpassOutput::NonFatalError {
                        message: module_err.to_string(),
                    });
                }
                Err(module_err) => {
                    return Err(slicer_ir::PostpassError::FatalModule {
                        stage_id: stage_id.clone(),
                        module_id: module.module_id.clone(),
                        message: format!(
                            "module error (code={}, fatal={}): {}",
                            module_err.code, module_err.fatal, module_err.message
                        ),
                    });
                }
            };
            return crate::marshal::native::commit_native_postpass_response(response, None)
                .map_err(|message| slicer_ir::PostpassError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module.module_id.clone(),
                    message,
                });
        }
        Err(slicer_ir::PostpassError::FatalModule {
            stage_id: stage_id.clone(),
            module_id: module.module_id.clone(),
            message: "external WASM components require the native `wasmtime` feature; this build supports integrated modules only".to_string(),
        })
    }
}
