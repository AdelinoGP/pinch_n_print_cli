#![allow(dead_code)]

// These shared fixtures and the engine/component cache helpers (`ctx_with_mesh`,
// `mesh_fixture`, `flat_plate_object`, `identity_transform`,
// `sloped_triangle_object`, `wasm_cache::{shared_engine, compiled_component_at,
// compiled_guest, compiled_wat}`) are duplicated in
// `crates/slicer-wasm-host/tests/common/` by design (P83.1, AC-N3 — no dev-edge
// back to runtime). A future packet can extract them into a shared
// `slicer-test-fixtures` crate if duplication grows.
pub mod dispatch_fixture;
pub mod integrated_parity_harness;
pub mod ir_builders;
pub mod model_cache;
pub mod parity_invariants;
pub mod perimeter_harness;
pub mod seed;
pub mod slicer_cache;
pub mod support_wedge;
pub mod wasm_cache;
pub mod zaa_fixture;

use std::collections::{BTreeMap, HashMap};
use std::marker::PhantomData;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use slicer_ir::{
    BoundingBox3, IndexedTriangleSet, MeshIR, ObjectConfig, ObjectMesh, Point3, SemVer, Transform3d,
};
use slicer_runtime::pipeline::{PipelineConfig, PipelineStageRunners};
use slicer_runtime::wit_host::{HostExecutionContext, HostExecutionContextBuilder};
use slicer_runtime::{
    Blackboard, ConfigBoundsIndex, ExecutionPlan, FinalizationStageInput, LayerArena,
    LayerStageInput, PostpassStageInput, PrepassStageInput,
};
use slicer_runtime::{
    FinalizationStageRunner, GCodeEmitter, GCodeSerializer, LayerStageRunner, PostpassStageRunner,
    PrepassStageRunner,
};
use slicer_sdk::test_support::fixtures::ConfigViewBuilder;

/// Bound-view baseline for `com.core.classic-perimeters` (packet 06 5c-prime,
/// design.md item 11; mirrors
/// `modules/core-modules/classic-perimeters/tests/classic_perimeters_tdd.rs::baseline_config`):
/// holds every key `ClassicPerimeters::run_perimeters`'s classified
/// `require_*` reads touch on a plain-region path at the guest's
/// manifest-default values (`classic-perimeters.toml` `[config.schema]`).
/// The wall-width keys hold the auto sentinel 0 and resolve through the
/// fixture's `line_width` (the already-expanded base width), matching the
/// pre-migration fallback behaviour. A bound view always holds these keys —
/// contract tests start here and override the key under test afterwards so
/// the explicit value wins.
pub fn classic_perimeters_baseline() -> ConfigViewBuilder {
    ConfigViewBuilder::new()
        .float("nozzle_diameter", 0.4)
        .float("layer_height", 0.2)
        .float("resolution", 0.01)
        .float("bridge_line_width", 0.0)
        .float("initial_layer_line_width", 0.0)
        .float("outer_wall_line_width", 0.0)
        .float("inner_wall_line_width", 0.0)
        .float("seam_candidate_angle_threshold_deg", 30.0)
        .float("gap_infill_speed", 30.0)
        .float("filter_out_gap_fill", 0.5)
        .float("sparse_infill_density", 20.0)
        .float("bridge_flow", 1.0)
        .float("smaller_perimeter_line_width", 0.25)
        .float("small_perimeter_threshold", 0.8)
        .float("narrow_loop_length_threshold_mm", 10.0)
        .float("min_width_top_surface", 0.0)
        .float_or_percent("infill_wall_overlap", 15.0, true)
        .float_or_percent("top_bottom_infill_wall_overlap", 25.0, true)
        .bool("detect_thin_wall", true)
        .bool("gap_fill_medial_axis_on_painted", false)
        .bool("slice_has_paint", false)
        .bool("precise_outer_wall", false)
        .bool("alternate_extra_wall", false)
        .bool("spiral_mode", false)
        .bool("extra_perimeters_on_overhangs", false)
        .bool("only_one_wall_top", false)
        .bool("only_one_wall_first_layer", false)
        .bool("thick_bridges", false)
        .int("extra_perimeters", 0)
        .int("support_raft_layers", 0)
        .bool("detect_overhang_wall", true)
        .bool("overhang_reverse", false)
        .bool("overhang_reverse_internal_only", false)
        .float_or_percent("overhang_reverse_threshold", 50.0, true)
        // `perimeter_arc_tolerance` is a fail-closed `require_*` read.
        // The wall/gap speed keys are declared for the config surface but are
        // host-owned: classic-perimeters no longer reads them and emits the
        // neutral speed factor (wayfinder ticket 134).
        .float("outer_wall_speed", 30.0)
        .float("inner_wall_speed", 45.0)
        .float("perimeter_arc_tolerance", 0.0125)
}

pub fn pipeline_config_base(
    mesh_ir: Arc<MeshIR>,
    plan: ExecutionPlan,
    runners: PipelineStageRunners,
) -> PipelineConfig {
    // exhaustive: PipelineConfig centralizes the shared test pipeline boundary construction.
    PipelineConfig {
        cancel_flag: None,
        mesh_ir,
        plan,
        runners,
        support_tools: Default::default(),
        resolved_configs: Arc::new(BTreeMap::new()),
        default_resolved_config: Arc::new(slicer_ir::ResolvedConfig::default()),
        bounds: Arc::new(ConfigBoundsIndex::empty()),
        wasm_handles: HashMap::new(),
        anchored_entities: Vec::new(),
    }
}

pub fn pipeline_stage_runners_base(
    prepass: Box<dyn PrepassStageRunner>,
    layer: Box<dyn LayerStageRunner + Sync>,
    finalization: Box<dyn FinalizationStageRunner>,
    postpass: Box<dyn PostpassStageRunner>,
    emitter: Box<dyn GCodeEmitter>,
    serializer: Box<dyn GCodeSerializer>,
) -> PipelineStageRunners {
    // exhaustive: PipelineStageRunners is a trait-object holder; this helper centralizes its test construction.
    PipelineStageRunners {
        prepass,
        layer,
        finalization,
        postpass,
        emitter,
        serializer,
    }
}

pub fn point3_with_width(
    x: f32,
    y: f32,
    z: f32,
    width: f32,
) -> slicer_runtime::wit_host::Point3WithWidth {
    // exhaustive: Point3WithWidth has no Default; this helper centralizes its fixture defaults.
    slicer_runtime::wit_host::Point3WithWidth {
        x,
        y,
        z,
        width,
        flow_factor: 1.0,
        overhang_quartile: None,
        dist_to_top_mm: 0.0,
        overhang_distance_mm: None,
    }
}

pub fn ctx_with_mesh(module_id: &str, mesh: Arc<MeshIR>) -> HostExecutionContext {
    HostExecutionContextBuilder::new(module_id.to_string(), 0.0, 0.0)
        .mesh_ir(Some(mesh))
        .build()
}

pub fn point3(x: f32, y: f32, z: f32) -> Point3 {
    Point3 { x, y, z }
}

pub fn semver() -> SemVer {
    SemVer {
        major: 1,
        minor: 0,
        patch: 0,
    }
}

pub fn build_volume() -> BoundingBox3 {
    BoundingBox3 {
        min: point3(0.0, 0.0, 0.0),
        max: point3(200.0, 200.0, 200.0),
    }
}

pub fn identity_transform() -> Transform3d {
    Transform3d {
        matrix: [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ],
    }
}

pub fn translation_transform(tx: f64, ty: f64, tz: f64) -> Transform3d {
    Transform3d {
        matrix: [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, tx, ty, tz, 1.0,
        ],
    }
}

pub fn mesh_fixture(objects: Vec<ObjectMesh>) -> Arc<MeshIR> {
    Arc::new(MeshIR {
        schema_version: semver(),
        objects,
        build_volume: build_volume(),
    })
}

pub fn flat_plate_object(id: &str, local_z: f32, transform: Transform3d) -> ObjectMesh {
    ObjectMesh {
        id: id.to_string(),
        mesh: IndexedTriangleSet {
            vertices: vec![
                point3(0.0, 0.0, local_z),
                point3(10.0, 0.0, local_z),
                point3(0.0, 10.0, local_z),
                point3(10.0, 10.0, local_z),
            ],
            indices: vec![0, 1, 2, 1, 3, 2],
        },
        transform,
        config: ObjectConfig {
            data: HashMap::new(),
        },
        ..Default::default()
    }
}

/// Reserved for future non-axis-aligned surface normal tests.
#[allow(dead_code)]
pub fn sloped_triangle_object(id: &str, transform: Transform3d) -> ObjectMesh {
    ObjectMesh {
        id: id.to_string(),
        mesh: IndexedTriangleSet {
            vertices: vec![
                point3(0.0, 0.0, 0.0),
                point3(10.0, 0.0, 0.0),
                point3(0.0, 10.0, 10.0),
            ],
            indices: vec![0, 1, 2],
        },
        transform,
        config: ObjectConfig {
            data: HashMap::new(),
        },
        ..Default::default()
    }
}

// ── Payload-capturing G-code emitter (TASK-400) ───────────────────────────
/// A `GCodeEmitter` that clones and stores every `LayerCollectionIR` row it is
/// handed before producing a valid `GCodeIR`. Used to record the exact row
/// sequence a pipeline run hands to emission, so a later executor switch can be
/// proven equivalent on the empty-anchored-collection path.
///
/// The emitter is moved into `PipelineStageRunners.emitter` as a boxed trait
/// object, so callers must clone the `Arc` handle out via [`Self::handle`]
/// *before* the move, and read the rows through the handle afterwards.
pub struct CapturedRowsEmitter {
    rows: Arc<Mutex<Vec<slicer_ir::LayerCollectionIR>>>,
}

impl Default for CapturedRowsEmitter {
    fn default() -> Self {
        Self::new()
    }
}

impl CapturedRowsEmitter {
    pub fn new() -> Self {
        Self {
            rows: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Clone the shared capture handle. Must be called before the emitter is
    /// boxed into `PipelineStageRunners`.
    pub fn handle(&self) -> Arc<Mutex<Vec<slicer_ir::LayerCollectionIR>>> {
        Arc::clone(&self.rows)
    }

    /// The captured row sequence, in the order the pipeline handed them over.
    pub fn captured(&self) -> Vec<slicer_ir::LayerCollectionIR> {
        self.rows.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl GCodeEmitter for CapturedRowsEmitter {
    fn emit_gcode(
        &self,
        layer_irs: &[slicer_ir::LayerCollectionIR],
    ) -> Result<slicer_ir::GCodeIR, slicer_runtime::GCodeEmitError> {
        self.rows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .extend(layer_irs.iter().cloned());

        // exhaustive: PrintMetadata has no Default-bearing test helper in this module.
        let mut ir = slicer_ir::GCodeIR {
            commands: Vec::new(),
            metadata: slicer_ir::PrintMetadata {
                slicer_version: "test".into(),
                estimated_print_time_s: 0,
                filament_used_mm: Vec::new(),
                layer_count: 0,
            },
            ..Default::default()
        };
        ir.metadata.layer_count = layer_irs.len() as u32;
        Ok(ir)
    }
}

// ── Ordered-entities counter serialization (D-113B) ───────────────────────
// `slicer_wasm_host::host::HOST_GET_ORDERED_ENTITIES_TOTAL_CALLS` is a single
// process-wide `AtomicU32` shared by every test in this binary that drives a
// real `Layer::PathOptimization` WASM dispatch. Rust's default test harness
// runs `#[test]` fns concurrently on multiple threads, so a reset+read pair
// in one test races against increments from unrelated sibling tests unless
// all of them serialize through this lock for their dispatch critical
// section. See the process-wide ordered-entities counter serialization contract.
static ORDERED_ENTITIES_COUNTER_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

pub fn ordered_entities_counter_lock() -> MutexGuard<'static, ()> {
    ORDERED_ENTITIES_COUNTER_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

pub fn assert_close(actual: f32, expected: f32, label: &str) {
    assert!(
        (actual - expected).abs() < 1.0e-4,
        "{label} expected {expected}, got {actual}"
    );
}

pub fn assert_unit_length(x: f32, y: f32, z: f32, label: &str) {
    let magnitude = (x * x + y * y + z * z).sqrt();
    assert_close(magnitude, 1.0, label);
}

pub fn assert_perpendicular(x: f32, y: f32, z: f32, edge1: [f32; 3], edge2: [f32; 3], label: &str) {
    let dot1 = x * edge1[0] + y * edge1[1] + z * edge1[2];
    let dot2 = x * edge2[0] + y * edge2[1] + z * edge2[2];
    assert_close(dot1, 0.0, &format!("{label} dot edge1"));
    assert_close(dot2, 0.0, &format!("{label} dot edge2"));
}

// ── commit_hec_for_test ───────────────────────────────────────────────────────
// Thin test helper that converts a legacy `HostExecutionContext` (built in tests
// via `HostExecutionContextBuilder`) into the new `LayerStageCommit` IR enum,
// then delegates to `slicer_runtime::apply_for_test`.
// Only the stage families exercised by the executor tests are handled; all other
// stage_ids are treated as a no-op (no commit).

#[allow(dead_code)]
pub fn commit_hec_for_test(
    stage_id: &str,
    module_id: &str,
    layer_index: u32,
    ctx: &slicer_runtime::wit_host::HostExecutionContext,
    arena: &mut slicer_runtime::LayerArena,
    seam_plan_ir: Option<&slicer_ir::SeamPlanIR>,
) -> Result<(), slicer_ir::LayerStageError> {
    use slicer_ir::{
        LayerAnnotationKind, LayerStageCommit, PathOptimizationCommit, RetractSpec, TravelMoveDest,
    };
    use slicer_runtime::wit_host::{
        convert_infill_output, convert_perimeter_output, convert_support_output,
        GcodeCommandCollected,
    };
    use slicer_runtime::StageApplyContext;

    let mk_fatal = |what: &str, reason: String| slicer_ir::LayerStageError::FatalModule {
        stage_id: stage_id.to_string(),
        module_id: module_id.to_string(),
        message: format!("invalid {what} output: {reason}"),
    };

    // exhaustive: this helper pins every apply context field for a minimal commit fixture.
    let apply_ctx = StageApplyContext {
        stage_id,
        module_id,
        layer_index,
        seam_plan: seam_plan_ir,
        config_view: None,
        committed_slices: None,
    };

    let commit_opt: Option<LayerStageCommit> = match stage_id {
        "Layer::Infill" => {
            let infill = ctx.infill_output();
            if !infill.sparse_paths.is_empty()
                || !infill.solid_paths.is_empty()
                || !infill.ironing_paths.is_empty()
            {
                let ir = convert_infill_output(infill, layer_index, None)
                    .map_err(|r| mk_fatal("infill", r))?;
                Some(LayerStageCommit::Infill(ir))
            } else {
                None
            }
        }
        "Layer::InfillPostProcess" => {
            let infill = ctx.infill_output();
            if !infill.sparse_paths.is_empty()
                || !infill.solid_paths.is_empty()
                || !infill.ironing_paths.is_empty()
            {
                let ir = convert_infill_output(infill, layer_index, None)
                    .map_err(|r| mk_fatal("infill", r))?;
                Some(LayerStageCommit::InfillPostProcess(ir))
            } else {
                // Production mirror: the wasm and native legs both commit the
                // EMPTY replacement set for a ran `Layer::InfillPostProcess`
                // invocation that re-emitted nothing (ADR-0028 §Amendment
                // Change 3; wayfinder ticket 37). `None` here would preserve the
                // raw prior IR, which is the containment hole the fix closes.
                Some(LayerStageCommit::InfillPostProcess(
                    slicer_runtime::wit_host::empty_infill_replacement(layer_index),
                ))
            }
        }
        "Layer::Support" => {
            let support = ctx.support_output();
            if !support.support_paths.is_empty()
                || !support.interface_paths.is_empty()
                || !support.raft_paths.is_empty()
            {
                let ir = convert_support_output(support, layer_index)
                    .map_err(|r| mk_fatal("support", r))?;
                Some(LayerStageCommit::Support(ir))
            } else {
                None
            }
        }
        "Layer::SupportPostProcess" => {
            let support = ctx.support_output();
            if !support.support_paths.is_empty()
                || !support.interface_paths.is_empty()
                || !support.raft_paths.is_empty()
            {
                let ir = convert_support_output(support, layer_index)
                    .map_err(|r| mk_fatal("support", r))?;
                Some(LayerStageCommit::SupportPostProcess(ir))
            } else {
                None
            }
        }
        "Layer::Perimeters" => {
            let perimeter = ctx.perimeter_output();
            let has_any = !perimeter.wall_loops.is_empty()
                || !perimeter.rotated_wall_loops.is_empty()
                || !perimeter.infill_areas.is_empty()
                || !perimeter.seam_candidates.is_empty();
            if has_any {
                let ir = convert_perimeter_output(perimeter, layer_index)
                    .map_err(|r| mk_fatal("perimeter", r))?;
                Some(LayerStageCommit::Perimeters(ir))
            } else {
                None
            }
        }
        "Layer::PerimetersPostProcess" => {
            let perimeter = ctx.perimeter_output();
            let has_any = !perimeter.wall_loops.is_empty()
                || !perimeter.rotated_wall_loops.is_empty()
                || !perimeter.infill_areas.is_empty()
                || !perimeter.seam_candidates.is_empty();
            if has_any {
                let ir = convert_perimeter_output(perimeter, layer_index)
                    .map_err(|r| mk_fatal("perimeter", r))?;
                Some(LayerStageCommit::PerimetersPostProcess(Some(ir)))
            } else {
                None
            }
        }
        "Layer::PathOptimization" => {
            let mut tool_changes = Vec::new();
            let mut z_hops = Vec::new();
            let mut annotations = Vec::new();
            let mut retracts = Vec::new();
            let mut travel_moves = Vec::new();
            for (i, cmd) in ctx.gcode_output().commands.iter().enumerate() {
                match cmd {
                    GcodeCommandCollected::ToolChange {
                        after_entity_index,
                        from_tool,
                        to_tool,
                    } => {
                        tool_changes.push(slicer_ir::ToolChange {
                            after_entity_index: *after_entity_index,
                            from_tool: *from_tool,
                            to_tool: *to_tool,
                        });
                    }
                    GcodeCommandCollected::Comment(text) => {
                        annotations.push(LayerAnnotationKind::Comment(text.clone()));
                    }
                    GcodeCommandCollected::Raw(text) => {
                        annotations.push(LayerAnnotationKind::Raw(text.clone()));
                    }
                    GcodeCommandCollected::Move(cmd) => {
                        travel_moves.push(TravelMoveDest {
                            x: cmd.x,
                            y: cmd.y,
                            z: cmd.z,
                            f: cmd.f,
                        });
                    }
                    GcodeCommandCollected::ZHop { hop_height, .. } => {
                        if !hop_height.is_finite() || *hop_height <= 0.0 {
                            return Err(slicer_ir::LayerStageError::FatalModule {
                                stage_id: stage_id.to_string(),
                                module_id: module_id.to_string(),
                                message: format!(
                                    "Layer::PathOptimization push-z-hop call {i} rejected: \
                                     hop-height={hop_height} not finite and strictly positive"
                                ),
                            });
                        }
                        z_hops.push(*hop_height);
                    }
                    GcodeCommandCollected::Retract {
                        length,
                        speed,
                        mode,
                    } => {
                        retracts.push(RetractSpec {
                            length: *length,
                            speed: *speed,
                            is_unretract: false,
                            mode: *mode,
                        });
                    }
                    GcodeCommandCollected::Unretract {
                        length,
                        speed,
                        mode,
                    } => {
                        retracts.push(RetractSpec {
                            length: *length,
                            speed: *speed,
                            is_unretract: true,
                            mode: *mode,
                        });
                    }
                    other => {
                        return Err(slicer_ir::LayerStageError::FatalModule {
                            stage_id: stage_id.to_string(),
                            module_id: module_id.to_string(),
                            message: format!(
                                "Layer::PathOptimization unsupported GCode command at {i}: \
                                 {:?}",
                                std::mem::discriminant(other)
                            ),
                        });
                    }
                }
            }
            let is_empty = tool_changes.is_empty()
                && z_hops.is_empty()
                && annotations.is_empty()
                && retracts.is_empty()
                && travel_moves.is_empty();
            if is_empty {
                None
            } else {
                Some(LayerStageCommit::PathOptimization(PathOptimizationCommit {
                    tool_changes,
                    z_hops,
                    annotations,
                    retracts,
                    travel_moves,
                    ..Default::default()
                }))
            }
        }
        _ => None,
    };

    if let Some(commit) = commit_opt {
        slicer_runtime::apply_for_test(arena, commit, &apply_ctx)
    } else {
        Ok(())
    }
}

// ── Stage input helpers ───────────────────────────────────────────────────────
/// Prepare lightning's real paired artifact from committed geometry, never from
/// a pre-encoded answer. Keep the store alive for the owner's ordinary calls.
pub fn prepare_lightning(
    slices: Vec<slicer_ir::SliceIR>,
    region_map: slicer_ir::RegionMapIR,
    config: Arc<slicer_ir::ConfigView>,
    native: bool,
) -> (
    slicer_wasm_host::preparation::FrozenPreparationBinding,
    slicer_wasm_host::preparation::PreparedOwnerStore,
    slicer_wasm_host::preparation::PreparationOwner,
) {
    use slicer_wasm_host::preparation::{
        freeze_native, freeze_wasm, CommittedPreparationInputs, NativePreparationArtifact,
        PreparationInputData, PreparationProjectionRequest, PreparationSelectionContext,
        PreparedOwnerStore,
    };
    let module_id = "com.core.lightning-infill";
    let declaration = Some(slicer_schema::preparation::PreparationDeclaration::new(
        "slicer:layer-preparation/prepare@1.0.0",
        vec!["layer_plan".into(), "slices".into(), "region_map".into()],
        vec!["planning_geometry".into()],
    ));
    let binding = if native {
        freeze_native(
            module_id.into(),
            declaration,
            NativePreparationArtifact::Prepared {
                entry: lightning_infill::LightningInfill::__slicer_prepared_native_entry(),
                schema: lightning_infill::LightningInfill::__SLICER_PREPARATION_SCHEMA,
            },
        )
    } else {
        let engine = wasm_cache::shared_engine().wasmtime_engine().clone();
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../modules/core-modules/lightning-infill/lightning-infill.wasm");
        integrated_parity_harness::assert_guest_freshness(&path);
        let component = wasmtime::component::Component::from_file(&engine, path)
            .expect("load real lightning component");
        freeze_wasm(
            module_id.into(),
            declaration,
            engine,
            component,
            "Layer::Infill".into(),
        )
    }
    .expect("freeze real lightning pair");
    let store = PreparedOwnerStore::new();
    let owner = store.create_owner(&binding).expect("lightning owner");
    let layers = slices
        .iter()
        .map(|slice| slicer_ir::GlobalLayer {
            index: slice.global_layer_index,
            z: slice.z,
            ..Default::default()
        })
        .collect();
    let committed = CommittedPreparationInputs::new(
        Arc::new(slicer_ir::MeshIR::default()),
        Arc::new(slicer_ir::LayerPlanIR {
            global_layers: layers,
            ..Default::default()
        }),
        Arc::new(slices),
        Arc::new(region_map),
        None,
        None,
        None,
        None,
        None,
    )
    .expect("commit lightning planning inputs");
    let input = PreparationInputData::from_committed(
        &owner,
        Arc::new(committed),
        PreparationSelectionContext::new(
            "Layer::Infill".into(),
            module_id.into(),
            vec!["claim:sparse-fill".into()],
            Default::default(),
            config,
        ),
    )
    .expect("bind lightning planning inputs");
    binding
        .prepare_with_diagnostics(
            &owner,
            input,
            PreparationProjectionRequest::new(Vec::new()).unwrap(),
            |_| Ok(()),
        )
        .expect("module prepare_print must publish Ready pieces");
    (binding, store, owner)
}

// Construct *StageInput borrow structs from the legacy Blackboard/LayerArena
// so existing test call sites can use the new trait boundary with minimal churn.

pub fn layer_input<'a>(
    blackboard: &'a Blackboard,
    arena: &'a LayerArena,
    selection: &'a slicer_wasm_host::selection::LayerSelection,
) -> LayerStageInput<'a> {
    // exhaustive: LayerStageInput is a boundary carrier with borrowed runtime state.
    LayerStageInput {
        selection: Some(selection),
        mesh: blackboard.mesh().clone(),
        paint_regions: None,
        seam_plan: blackboard.seam_plan().cloned(),
        support_plan: blackboard.support_plan().cloned(),
        region_map: blackboard.region_map().cloned(),
        slice: arena.slice(),
        perimeter: arena.perimeter(),
        layer_collection: arena.layer_collection(),
        surface_classification: blackboard.surface_classification().map(|a| a.as_ref()),
        prepared_regions: arena.prepared_regions(),
        prepared_perimeter_source_regions: arena.prepared_perimeter_source_regions(),
        infill: arena.infill(),
        support: arena.support(),
    }
}

pub fn prepass_input(blackboard: &Blackboard) -> PrepassStageInput<'_> {
    // exhaustive: PrepassStageInput is a boundary carrier with borrowed runtime state.
    PrepassStageInput {
        mesh: blackboard.mesh().clone(),
        layer_plan: blackboard.layer_plan().cloned(),
        slice_ir: blackboard.slice_ir().cloned(),
        region_map: blackboard.region_map().cloned(),
        support_analysis: blackboard.support_analysis().cloned(),
        support_geometry: blackboard.support_geometry().cloned(),
        _phantom: PhantomData,
    }
}

pub fn finalization_input(blackboard: &Blackboard) -> FinalizationStageInput<'_> {
    FinalizationStageInput {
        mesh: blackboard.mesh().clone(),
        region_map: blackboard.region_map().cloned(),
        _phantom: PhantomData,
    }
}

pub fn postpass_input(blackboard: &Blackboard) -> PostpassStageInput<'_> {
    PostpassStageInput {
        mesh: blackboard.mesh().clone(),
        _phantom: PhantomData,
    }
}

/// Test-only bundle that carries the `CompiledModule` together with the wasm-host
/// handles (`pool`, `component`) that are no longer stored inside the module itself
/// (post-P85 field migration). Use `as_live()` to get a `CompiledModuleLive<'_>`.
#[allow(dead_code)]
pub struct TestModuleBundle {
    pub module: slicer_runtime::CompiledModule,
    pub pool: Arc<slicer_wasm_host::WasmInstancePool>,
    pub component: Option<Arc<slicer_wasm_host::WasmComponent>>,
}

impl TestModuleBundle {
    #[allow(dead_code)]
    pub fn as_live(&self) -> slicer_wasm_host::CompiledModuleLive<'_> {
        slicer_wasm_host::CompiledModuleLive::new(
            self.module.module_id(),
            Arc::clone(&self.pool),
            self.component.clone(),
            self.module.claims(),
            Arc::clone(self.module.config_view()),
        )
    }

    /// Consume the bundle and return the inner `CompiledModule` plus the
    /// matching `wasm_handles` entry. Useful when building an ExecutionPlan
    /// that needs both the module (to put into a CompiledStage) and a
    /// `wasm_handles` map keyed by module_id (for execute_prepass).
    #[allow(dead_code)]
    pub fn into_module_and_handles(
        self,
    ) -> (
        slicer_runtime::CompiledModule,
        HashMap<
            String,
            (
                Arc<slicer_wasm_host::WasmInstancePool>,
                Option<Arc<slicer_wasm_host::WasmComponent>>,
                Option<slicer_sdk::native::NativeStageEntry>,
            ),
        >,
    ) {
        let id = self.module.module_id().to_string();
        let mut handles = HashMap::new();
        handles.insert(id, (self.pool, self.component, None));
        (self.module, handles)
    }
}

/// Build the owned index for a direct dispatcher fixture from static metadata
/// and committed products. Hold it across dispatch and borrow via `selection_for`.
/// Executor-entry fixtures instead use production `build_and_commit_layer_selection_index`.
#[allow(dead_code)]
pub fn selection_for_module(
    stage_id: &str,
    layer: &slicer_ir::GlobalLayer,
    module: &slicer_runtime::CompiledModule,
    blackboard: &Blackboard,
    staged_slice: Option<&slicer_ir::SliceIR>,
    staged_perimeter: Option<&slicer_ir::PerimeterIR>,
) -> Result<slicer_wasm_host::selection::LayerSelectionIndex, slicer_ir::LayerStageError> {
    use slicer_wasm_host::selection::{
        build_layer_selection_index, LayerSelectionIndexInput, LayerSelectionModuleInput, STAGES,
    };
    // exhaustive: static binding authority is taken directly from the compiled module.
    let modules = [LayerSelectionModuleInput {
        stage_id,
        module_id: module.module_id(),
        claims: module.claims(),
        paint_semantics: Some(module.region_split_semantics()),
        invocation_config: module.config_view().as_ref(),
    }];
    // exhaustive: the fixture snapshot preserves absent products without synthetic entries.
    let input = LayerSelectionIndexInput {
        stage_roster: STAGES,
        global_layers: std::slice::from_ref(layer),
        modules: &modules,
        // Direct-dispatch fixtures carry the call-local staged slice; the
        // committed whole-print product is only the fallback when no staged
        // slice exists (executor-driven fixtures provision there instead).
        slices: staged_slice
            .map(std::slice::from_ref)
            .or_else(|| blackboard.slice_ir().map(|v| v.as_slice()))
            .unwrap_or(&[]),
        region_map: blackboard.region_map().map(|a| a.as_ref()),
        support_plan: blackboard.support_plan().map(|a| a.as_ref()),
        // Blackboard exposes no whole-print perimeter product.
        perimeters: staged_perimeter.map(std::slice::from_ref).unwrap_or(&[]),
        scoped_config: None,
    };
    build_layer_selection_index(input).map_err(|e| slicer_ir::LayerStageError::FatalModule {
        stage_id: e.stage_id,
        module_id: e.module_id,
        message: format!("{:?}", e.error),
    })
}

/// Real-wasm variant of `run_layer_and_commit` that uses the bundle's actual
/// `pool` and `component` (not the placeholder). dispatch_tdd needs this to
/// drive real guest execution.
#[allow(dead_code)]
pub fn run_layer_and_commit_with_bundle(
    dispatcher: &slicer_wasm_host::WasmRuntimeDispatcher,
    stage_id: &str,
    layer: &slicer_ir::GlobalLayer,
    bundle: &TestModuleBundle,
    blackboard: &Blackboard,
    arena: &mut slicer_runtime::LayerArena,
) -> Result<(), slicer_ir::LayerStageError> {
    use slicer_runtime::StageApplyContext;
    use slicer_wasm_host::LayerStageRunner;
    let live = bundle.as_live();
    let index = selection_for_module(
        stage_id,
        layer,
        &bundle.module,
        blackboard,
        arena.slice(),
        arena.perimeter(),
    )?;
    let selection = index
        .selection_for(layer.index, bundle.module.module_id())
        .ok_or_else(|| slicer_ir::LayerStageError::FatalModule {
            stage_id: stage_id.to_string(),
            module_id: bundle.module.module_id().to_owned(),
            message: "fixture layer selection bound pair is missing".into(),
        })?;
    let input = layer_input(blackboard, arena, selection);
    let commit_opt =
        LayerStageRunner::run_stage(dispatcher, &stage_id.to_string(), layer, &live, input)?;
    let seam_plan_arc = blackboard.seam_plan().cloned();
    // exhaustive: this helper pins every apply context field for the live bundle fixture.
    let ctx = StageApplyContext {
        stage_id,
        module_id: bundle.module.module_id(),
        layer_index: layer.index,
        seam_plan: seam_plan_arc.as_deref(),
        config_view: Some(bundle.module.config_view().as_ref()),
        committed_slices: blackboard.slice_ir().map(|slices| slices.as_slice()),
    };
    // PerimetersPostProcess(None) still needs apply so seam back-fill runs on
    // the existing arena perimeter even when the guest emitted no new perimeter.
    let effective_commit = if commit_opt.is_none() && stage_id == "Layer::PerimetersPostProcess" {
        Some(slicer_ir::LayerStageCommit::PerimetersPostProcess(None))
    } else {
        commit_opt
    };
    if let Some(commit) = effective_commit {
        slicer_runtime::apply_for_test(arena, commit, &ctx)
    } else {
        Ok(())
    }
}

/// Convenience: dispatch a Layer stage AND commit the resulting LayerStageCommit
/// to the arena in one call using a real component-backed module bundle.
#[allow(dead_code)]
pub fn run_layer_and_commit(
    dispatcher: &slicer_wasm_host::WasmRuntimeDispatcher,
    stage_id: &str,
    layer: &slicer_ir::GlobalLayer,
    bundle: &TestModuleBundle,
    blackboard: &Blackboard,
    arena: &mut slicer_runtime::LayerArena,
) -> Result<(), slicer_ir::LayerStageError> {
    run_layer_and_commit_with_bundle(dispatcher, stage_id, layer, bundle, blackboard, arena)
}
