//! Packet 60 Step 3: slice-mutator commit semantics.
//!
//! Drives the real commit seam (`slicer_runtime::slice_postprocess_commit`)
//! that `commit_stage_output` calls after every `PrePass::SliceTransform` /
//! `PrePass::SlicePostProcess` module. AC-2 is exercised with two real compiled
//! WASM guests through the production prepass driver on both stages: the second
//! module reads what the first committed, which is exactly what module N+1 sees
//! in the driver loop.

#![allow(missing_docs)]

use std::collections::HashMap;
use std::sync::Arc;

use slicer_core::stage_io::SlicePathZUpdate;
use slicer_ir::{
    ConfigValue, ConfigView, DiagnosticSeverity, ExPolygon, LayerPlanIR, MeshIR, PaintValue,
    Point2, Polygon, RegionKey, RegionMapIR, SliceIR, SlicedRegion, StageId,
};
use slicer_runtime::instance_pool::{build_wasm_instance_pool, WasmArtifactMetadata};
use slicer_runtime::slice_postprocess_commit::{
    apply_slice_mutator_output, SliceMutatorStage, SlicePostProcessCommitError,
};
use slicer_runtime::{
    execute_prepass, Blackboard, CompiledModuleBuilder, CompiledModuleLive, CompiledStage,
    ExecutionPlan, PrepassStageOutput, PrepassStageRunner, WasmComponent, WasmInstancePool,
    WasmRuntimeDispatcher,
};

/// `PrePass::SliceTransform` guest: records the polygons it read as the region's
/// un-compensated footprint, then writes the known 10 mm square at the origin.
const TRANSFORM_GUEST: &str = "dispatch-prepass-slice-transform-guest";
/// `PrePass::SlicePostProcess` guest: writes the polygons it read shifted by
/// +1 mm in X, and (with `slice_guest_emit_path_z`) emits one `set_path_z`.
const POSTPROCESS_GUEST: &str = "dispatch-prepass-slice-postprocess-guest";

const SLICE_TRANSFORM_STAGE: &str = "PrePass::SliceTransform";
const SLICE_POSTPROCESS_STAGE: &str = "PrePass::SlicePostProcess";

fn rect_mm(x0: f64, y0: f64, x1: f64, y1: f64) -> ExPolygon {
    let p = |x: f64, y: f64| Point2::from_mm(x as f32, y as f32);
    ExPolygon {
        contour: Polygon {
            points: vec![p(x0, y0), p(x1, y0), p(x1, y1), p(x0, y1)],
        },
        holes: Vec::new(),
    }
}

fn area_mm2(polygons: &[ExPolygon]) -> f64 {
    // Axis-aligned rectangles only: shoelace / 2, in mm².
    polygons
        .iter()
        .map(|poly| {
            let points = &poly.contour.points;
            let mut twice = 0.0_f64;
            for i in 0..points.len() {
                let a = &points[i];
                let b = &points[(i + 1) % points.len()];
                twice += (a.x as f64 / 10_000.0) * (b.y as f64 / 10_000.0)
                    - (b.x as f64 / 10_000.0) * (a.y as f64 / 10_000.0);
            }
            twice.abs() / 2.0
        })
        .sum()
}

fn key(layer: u32, object: &str, region: u64, chain: &[(&str, u32)]) -> RegionKey {
    RegionKey {
        global_layer_index: layer,
        object_id: object.to_string(),
        region_id: region,
        variant_chain: chain
            .iter()
            .map(|(name, tool)| ((*name).to_string(), PaintValue::ToolIndex(*tool)))
            .collect(),
    }
}

fn region(key: &RegionKey, polygons: Vec<ExPolygon>) -> SlicedRegion {
    SlicedRegion {
        object_id: key.object_id.clone(),
        region_id: key.region_id,
        variant_chain: key.variant_chain.clone(),
        polygons: polygons.clone(),
        infill_areas: polygons,
        ..Default::default()
    }
}

fn blackboard_with(layers: Vec<SliceIR>) -> Blackboard {
    let mut blackboard = Blackboard::new(Arc::new(MeshIR::default()), layers.len());
    blackboard
        .commit_slice_ir(Arc::new(layers))
        .expect("commit baseline slice IR");
    blackboard
}

fn two_region_blackboard() -> (Blackboard, RegionKey, RegionKey) {
    let a_key = key(0, "obj", 1, &[]);
    let b_key = key(0, "obj", 2, &[]);
    let mut a = region(&a_key, vec![rect_mm(0.0, 0.0, 10.0, 10.0)]);
    let b = region(&b_key, vec![rect_mm(10.0, 0.0, 20.0, 10.0)]);
    // Buckets span A's bottom strip; B starts empty. The module will move the
    // strip from A to B.
    a.top_solid_fill = vec![rect_mm(0.0, 0.0, 10.0, 1.0)];
    a.bottom_solid_fill = vec![rect_mm(0.0, 1.0, 10.0, 2.0)];
    a.bridge_areas = Vec::new();
    a.internal_solid_fill = vec![rect_mm(0.0, 2.0, 10.0, 3.0)];
    let layers = vec![SliceIR {
        global_layer_index: 0,
        z: 0.2,
        regions: vec![a, b],
        ..Default::default()
    }];
    (blackboard_with(layers), a_key, b_key)
}

/// One committed `SliceIR` layer plus the prerequisites
/// `ensure_stage_prerequisites` demands of both slice-mutator stages
/// (`LayerPlanIR`, `RegionMapIR`, `SliceIR`), so a real `execute_prepass` run
/// reaches the module dispatch instead of failing on a missing slot.
fn single_region_prepass_blackboard(polygons: Vec<ExPolygon>) -> (Blackboard, RegionKey) {
    let region_key = key(0, "obj", 0, &[]);
    let mut blackboard = Blackboard::new(Arc::new(MeshIR::default()), 1);
    blackboard
        .commit_layer_plan(Arc::new(LayerPlanIR::default()))
        .expect("commit layer plan");
    blackboard
        .commit_region_map(Arc::new(RegionMapIR::default()))
        .expect("commit region map");
    blackboard
        .commit_slice_ir(Arc::new(vec![SliceIR {
            global_layer_index: 0,
            z: 0.2,
            regions: vec![region(&region_key, polygons)],
            ..Default::default()
        }]))
        .expect("commit baseline slice IR");
    (blackboard, region_key)
}

/// A real compiled test guest bound to a module id, with the wasmtime handles
/// that `execute_prepass` / `PrepassStageRunner` look up by module id.
struct SliceGuest {
    module: slicer_runtime::CompiledModule,
    pool: Arc<WasmInstancePool>,
    component: Arc<WasmComponent>,
}

impl SliceGuest {
    fn new(module_id: &str, guest: &str, stage: &str, emit_path_z: bool) -> Self {
        let config = ConfigView::from_map(HashMap::from([(
            "slice_guest_emit_path_z".to_string(),
            ConfigValue::Bool(emit_path_z),
        )]));
        let module = CompiledModuleBuilder::new(module_id)
            .config_view(Arc::new(config))
            .build();
        let pool = Arc::new(
            build_wasm_instance_pool(
                module.module_id(),
                stage,
                true,
                1,
                WasmArtifactMetadata {
                    uses_shared_memory: false,
                },
            )
            .expect("build wasm instance pool"),
        );
        Self {
            module,
            pool,
            component: crate::common::wasm_cache::compiled_guest(guest),
        }
    }

    fn live(&self) -> CompiledModuleLive<'_> {
        CompiledModuleLive::new(
            self.module.module_id(),
            Arc::clone(&self.pool),
            Some(Arc::clone(&self.component)),
            self.module.claims(),
            Arc::clone(self.module.config_view()),
        )
    }

    fn handle(
        &self,
    ) -> (
        Arc<WasmInstancePool>,
        Option<Arc<WasmComponent>>,
        Option<slicer_sdk::native::NativeStageEntry>,
    ) {
        (
            Arc::clone(&self.pool),
            Some(Arc::clone(&self.component)),
            None,
        )
    }
}

/// The guest's known replacement geometry, transcribed independently of the
/// guest crate: a counter-clockwise 10 mm square at the origin.
fn known_square() -> Vec<ExPolygon> {
    vec![rect_mm(0.0, 0.0, 10.0, 10.0)]
}

fn dispatcher() -> WasmRuntimeDispatcher {
    WasmRuntimeDispatcher::new(Arc::clone(&crate::common::wasm_cache::shared_engine()))
}

/// Drive two real compiled WASM guests, in order, through the production
/// prepass driver on `stage`, and return the committed region.
///
/// The initial region polygon is `[2, 5] × [2, 5]` mm — deliberately distinct
/// from the transform guest's `[0, 10]²` square, so the two modules' outputs
/// are distinguishable in the committed result.
fn drive_two_wasm_modules(stage: &str, guests: [&str; 2]) -> SlicedRegion {
    let (mut blackboard, region_key) =
        single_region_prepass_blackboard(vec![rect_mm(2.0, 2.0, 5.0, 5.0)]);
    let first = SliceGuest::new("com.test.slice-mod-1", guests[0], stage, false);
    let second = SliceGuest::new("com.test.slice-mod-2", guests[1], stage, false);
    let plan = ExecutionPlan {
        prepass_stages: vec![CompiledStage {
            stage_id: stage.to_string(),
            modules: vec![first.module.clone(), second.module.clone()],
        }],
        ..ExecutionPlan::default()
    };
    let wasm_handles = HashMap::from([
        (first.module.module_id().clone(), first.handle()),
        (second.module.module_id().clone(), second.handle()),
    ]);

    let audits = execute_prepass(&plan, &mut blackboard, &dispatcher(), &wasm_handles)
        .expect("prepass driver must run both modules");
    assert_eq!(
        audits.len(),
        2,
        "both guests must actually dispatch on {stage}: {audits:?}"
    );

    let slice = blackboard.slice_ir().expect("committed SliceIR");
    slice[0]
        .regions
        .iter()
        .find(|region| region.object_id == region_key.object_id)
        .expect("committed region")
        .clone()
}

// ---------------------------------------------------------------------------
// AC-2: multi-module ordering through real WASM guests
// ---------------------------------------------------------------------------

/// AC-2: module-by-module commit is observable in the driver loop, on BOTH
/// slice-mutator stages.
///
/// Module 1 (`dispatch-prepass-slice-transform-guest`) reads `[2, 5]²` and
/// writes `known_square()` `[0, 10]²`. Module 2
/// (`dispatch-prepass-slice-postprocess-guest`) reads what module 1 committed
/// and writes it shifted by +1 mm in X.
///
/// Counterfactual: if module 2 had read the pre-module-1 `[2, 5]²` instead of
/// module 1's commit, it would have written `[3, 6] × [2, 5]`. The committed
/// `[1, 11] × [0, 10]` is only reachable through module 1's commit.
#[test]
fn slice_postprocess_prepass_multi_module() {
    for stage in [SLICE_TRANSFORM_STAGE, SLICE_POSTPROCESS_STAGE] {
        let committed = drive_two_wasm_modules(stage, [TRANSFORM_GUEST, POSTPROCESS_GUEST]);

        assert_eq!(
            committed.polygons,
            vec![rect_mm(1.0, 0.0, 11.0, 10.0)],
            "{stage}: module 2 must write module 1's committed [0, 10]² shifted by +1 mm in X"
        );
        assert_ne!(
            committed.polygons,
            vec![rect_mm(3.0, 2.0, 6.0, 5.0)],
            "{stage}: module 2 must not have read the pre-module-1 [2, 5]² geometry"
        );
        assert_eq!(
            committed.uncompensated_polygons.as_deref(),
            Some([rect_mm(2.0, 2.0, 5.0, 5.0)].as_slice()),
            "{stage}: module 1 must have recorded the original [2, 5]² as its read \
             footprint, and module 2 must not overwrite it"
        );
        assert_eq!(
            committed.infill_areas, committed.polygons,
            "{stage}: the commit must sync infill_areas for an updated region"
        );
    }
}

/// AC-2 (read chain): two `dispatch-prepass-slice-transform-guest` modules on
/// `PrePass::SliceTransform`. Module 1 writes `known_square()` and records
/// `[2, 5]²` as its read footprint; module 2 records **its** read footprint,
/// which must be exactly module 1's output.
///
/// This is the direct witness the postprocess leg cannot give: the transform
/// guest writes back what it read, so `uncompensated_polygons` after two
/// modules is "what module 2 saw".
#[test]
fn slice_postprocess_prepass_multi_module_read_chain() {
    let committed =
        drive_two_wasm_modules(SLICE_TRANSFORM_STAGE, [TRANSFORM_GUEST, TRANSFORM_GUEST]);

    assert_eq!(
        committed.uncompensated_polygons.as_deref(),
        Some(known_square().as_slice()),
        "module 2 must record module 1's committed [0, 10]² as the polygons it read"
    );
    assert_ne!(
        committed.uncompensated_polygons.as_deref(),
        Some([rect_mm(2.0, 2.0, 5.0, 5.0)].as_slice()),
        "module 2 must not have read the pre-module-1 [2, 5]² geometry"
    );
    assert_eq!(
        committed.polygons,
        known_square(),
        "module 2 rewrites the known square, so the commit equals module 2's write"
    );
}

// ---------------------------------------------------------------------------
// AC-4
// ---------------------------------------------------------------------------

/// AC-4: a `SliceTransform` commit syncs `infill_areas` for updated regions
/// only; an untouched region stays byte-identical.
#[test]
fn slice_transform_syncs_infill_areas() {
    let (mut blackboard, a_key, b_key) = two_region_blackboard();
    let before_b = blackboard.slice_ir().expect("slice IR")[0]
        .regions
        .iter()
        .find(|region| region.region_id == b_key.region_id)
        .expect("region B")
        .clone();

    let new_polygons = vec![rect_mm(0.0, 0.0, 6.0, 6.0)];
    apply_slice_mutator_output(
        &mut blackboard,
        SliceMutatorStage::SliceTransform,
        vec![(a_key.clone(), new_polygons.clone())],
        Vec::new(),
        Vec::new(),
    )
    .expect("transform commit");

    let slice = blackboard.slice_ir().expect("slice IR");
    let a = slice[0]
        .regions
        .iter()
        .find(|region| region.region_id == a_key.region_id)
        .expect("region A");
    assert_eq!(a.polygons, new_polygons);
    assert_eq!(a.infill_areas, new_polygons, "infill_areas == polygons");
    let b = slice[0]
        .regions
        .iter()
        .find(|region| region.region_id == b_key.region_id)
        .expect("region B");
    assert_eq!(b, &before_b, "untouched region must stay byte-identical");
}

// ---------------------------------------------------------------------------
// AC-5
// ---------------------------------------------------------------------------

/// Width of each bucket x-band, in millimetres.
const BAND_MM: f64 = 2.5;
/// Height of each bucket x-band, in millimetres (it straddles the moved strip).
const BAND_HEIGHT_MM: f64 = 2.0;

fn band(index: usize) -> ExPolygon {
    let x0 = index as f64 * BAND_MM;
    rect_mm(x0, 0.0, x0 + BAND_MM, BAND_HEIGHT_MM)
}

/// AC-5 fixture: two layers, three regions.
///
/// - layer 0 / object `obj` / region A: `x:[0,10] y:[0,10]`, with all FOUR
///   fill buckets populated as four disjoint x-bands, each `2.5 mm × 2 mm`
///   over `y:[0,2]`;
/// - layer 0 / object `obj` / region B: `x:[10,20] y:[0,10]`, all buckets
///   empty (B gains the moved strip);
/// - layer 1 / object `obj2` / region C: `x:[0,10] y:[0,10]`,
///   `internal_solid_fill` deliberately EMPTY with the other three buckets
///   spanning `x:[0,10] y:[0,2]` — the empty-bucket case.
fn reclip_blackboard() -> (Blackboard, RegionKey, RegionKey, RegionKey) {
    let a_key = key(0, "obj", 1, &[]);
    let b_key = key(0, "obj", 2, &[]);
    let c_key = key(1, "obj2", 0, &[]);

    let mut a = region(&a_key, vec![rect_mm(0.0, 0.0, 10.0, 10.0)]);
    a.top_solid_fill = vec![band(0)];
    a.bottom_solid_fill = vec![band(1)];
    a.bridge_areas = vec![band(2)];
    a.internal_solid_fill = vec![band(3)];

    let b = region(&b_key, vec![rect_mm(10.0, 0.0, 20.0, 10.0)]);

    let mut c = region(&c_key, vec![rect_mm(0.0, 0.0, 10.0, 10.0)]);
    c.top_solid_fill = vec![rect_mm(0.0, 0.0, 10.0, 2.0)];
    c.bottom_solid_fill = vec![rect_mm(0.0, 0.0, 10.0, 2.0)];
    c.bridge_areas = vec![rect_mm(0.0, 0.0, 10.0, 2.0)];
    c.internal_solid_fill = Vec::new();

    let layers = vec![
        SliceIR {
            global_layer_index: 0,
            z: 0.2,
            regions: vec![a, b],
            ..Default::default()
        },
        SliceIR {
            global_layer_index: 1,
            z: 0.4,
            regions: vec![c],
            ..Default::default()
        },
    ];
    (blackboard_with(layers), a_key, b_key, c_key)
}

fn find_region<'a>(slice: &'a [SliceIR], region_key: &RegionKey) -> &'a SlicedRegion {
    slice
        .iter()
        .find(|layer| layer.global_layer_index == region_key.global_layer_index)
        .expect("committed layer")
        .regions
        .iter()
        .find(|region| {
            region.object_id == region_key.object_id && region.region_id == region_key.region_id
        })
        .expect("committed region")
}

/// AC-5: a `SlicePostProcess` commit re-clips fill buckets from the pre-commit
/// per-object layer union, for every bucket, including one that is empty.
///
/// Hand arithmetic. Region A's four buckets are four disjoint
/// `2.5 mm × 2 mm = 5 mm²` x-bands over `y:[0,2]`. The module moves the
/// `x:[0,10] y:[0,1]` strip from A to B:
///
/// - A's new polygons are `x:[0,10] y:[1,10]`, so each band keeps its
///   `y:[1,2]` half: `2.5 × 1 = 2.5 mm²` per bucket;
/// - B's new polygons are `x:[10,20] y:[0,10]` ∪ `x:[0,10] y:[0,1]`, so each
///   band's `y:[0,1]` half moves across: `2.5 × 1 = 2.5 mm²` per bucket;
/// - `2.5 + 2.5 = 5 mm²` per bucket, i.e. the pre-commit bucket is conserved,
///   and every one of the four buckets moves real area (no bucket is inert).
///
/// Region C (layer 1, object `obj2`) starts with three `10 mm × 2 mm = 20 mm²`
/// buckets and an empty `internal_solid_fill`; its polygons shrink to
/// `x:[0,10] y:[1,10]`, so each populated bucket keeps `10 × 1 = 10 mm²` and
/// the empty bucket must stay empty.
#[test]
fn slice_postprocess_fill_bucket_reclip() {
    let (mut blackboard, a_key, b_key, c_key) = reclip_blackboard();

    let a_new = vec![rect_mm(0.0, 1.0, 10.0, 10.0)];
    let b_new = vec![rect_mm(10.0, 0.0, 20.0, 10.0), rect_mm(0.0, 0.0, 10.0, 1.0)];
    let c_new = vec![rect_mm(0.0, 1.0, 10.0, 10.0)];
    apply_slice_mutator_output(
        &mut blackboard,
        SliceMutatorStage::SlicePostProcess,
        vec![
            (a_key.clone(), a_new),
            (b_key.clone(), b_new),
            (c_key.clone(), c_new),
        ],
        Vec::new(),
        Vec::new(),
    )
    .expect("postprocess commit");

    let slice = blackboard.slice_ir().expect("slice IR");
    let a = find_region(slice, &a_key);
    let b = find_region(slice, &b_key);
    let c = find_region(slice, &c_key);

    // Every one of A's four buckets retains exactly its 2.5 mm² y:[1,2] half.
    for (label, bucket) in [
        ("top_solid_fill", &a.top_solid_fill),
        ("bottom_solid_fill", &a.bottom_solid_fill),
        ("bridge_areas", &a.bridge_areas),
        ("internal_solid_fill", &a.internal_solid_fill),
    ] {
        assert!(
            (area_mm2(bucket) - 2.5).abs() < 1e-6,
            "A.{label} must keep its 2.5 mm² y:[1,2] half, got {:?} mm²",
            area_mm2(bucket)
        );
    }
    // …and B gains exactly the 2.5 mm² y:[0,1] half of every one of them.
    for (label, bucket) in [
        ("top_solid_fill", &b.top_solid_fill),
        ("bottom_solid_fill", &b.bottom_solid_fill),
        ("bridge_areas", &b.bridge_areas),
        ("internal_solid_fill", &b.internal_solid_fill),
    ] {
        assert!(
            (area_mm2(bucket) - 2.5).abs() < 1e-6,
            "B.{label} must gain the moved 2.5 mm² y:[0,1] half, got {:?} mm²",
            area_mm2(bucket)
        );
    }
    // Conservation: each pre-commit 5 mm² bucket splits 2.5 / 2.5 across A and B.
    for (label, a_bucket, b_bucket) in [
        ("top_solid_fill", &a.top_solid_fill, &b.top_solid_fill),
        (
            "bottom_solid_fill",
            &a.bottom_solid_fill,
            &b.bottom_solid_fill,
        ),
        ("bridge_areas", &a.bridge_areas, &b.bridge_areas),
        (
            "internal_solid_fill",
            &a.internal_solid_fill,
            &b.internal_solid_fill,
        ),
    ] {
        assert!(
            (area_mm2(a_bucket) + area_mm2(b_bucket) - 5.0).abs() < 1e-6,
            "{label} must conserve its pre-commit 5 mm², got {:?} mm²",
            area_mm2(a_bucket) + area_mm2(b_bucket)
        );
    }

    // Empty-bucket case: C's three populated buckets keep 10 mm² each and the
    // empty one stays empty rather than acquiring geometry from the re-clip.
    for (label, bucket) in [
        ("top_solid_fill", &c.top_solid_fill),
        ("bottom_solid_fill", &c.bottom_solid_fill),
        ("bridge_areas", &c.bridge_areas),
    ] {
        assert!(
            (area_mm2(bucket) - 10.0).abs() < 1e-6,
            "C.{label} must keep its 10 mm² y:[1,2] half, got {:?} mm²",
            area_mm2(bucket)
        );
    }
    assert!(
        c.internal_solid_fill.is_empty(),
        "an empty bucket must stay empty through the re-clip, got {:?}",
        c.internal_solid_fill
    );

    // Containment: every bucket lies inside its region's updated polygons.
    for region in [a, b, c] {
        assert_eq!(
            region.infill_areas, region.polygons,
            "infill_areas == polygons"
        );
        for bucket in [
            &region.top_solid_fill,
            &region.bottom_solid_fill,
            &region.bridge_areas,
            &region.internal_solid_fill,
        ] {
            let clipped = slicer_core::polygon_ops::intersection_ex(bucket, &region.polygons);
            assert!(
                (area_mm2(bucket) - area_mm2(&clipped)).abs() < 1e-6,
                "bucket polygons must lie inside the region's polygons"
            );
        }
    }
}

/// AC-6: negative control. A polygons-only merge (no re-clip) leaves a bucket
/// outside the updated region, so the AC-5 containment invariant fails.
#[test]
fn slice_postprocess_reclip_negative_control() {
    let (blackboard, a_key, _b_key) = two_region_blackboard();
    let mut simulated = blackboard.slice_ir().expect("slice IR").as_ref().clone();
    let a = simulated[0]
        .regions
        .iter_mut()
        .find(|region| region.region_id == a_key.region_id)
        .expect("A");
    // Polygons-only update, bypassing the re-clip.
    a.polygons = vec![rect_mm(0.0, 1.0, 10.0, 10.0)];
    a.infill_areas = a.polygons.clone();

    let leaked = area_mm2(&a.top_solid_fill)
        - area_mm2(&slicer_core::polygon_ops::intersection_ex(
            &a.top_solid_fill,
            &a.polygons,
        ));
    assert!(
        leaked > 0.0,
        "the negative control must leak the 10 mm² strip when re-clip is bypassed"
    );
}

// ---------------------------------------------------------------------------
// AC-8b: path-Z carriage and index validation
// ---------------------------------------------------------------------------

/// AC-8b: `path_z_updates` addressing a real path/vertex are carried through
/// the contract but rejected with a typed non-fatal diagnostic, and the polygon
/// update still commits. Region A is a one-polygon, four-vertex square, so
/// `path 0 / vertex 2` is a valid target.
#[test]
fn slice_postprocess_path_z_carriage() {
    let (mut blackboard, a_key, _b_key) = two_region_blackboard();
    let update = SlicePathZUpdate {
        key: a_key.clone(),
        path_index: 0,
        vertex_index: 2,
        z: 0.42,
    };
    let diagnostics = apply_slice_mutator_output(
        &mut blackboard,
        SliceMutatorStage::SlicePostProcess,
        vec![(a_key.clone(), vec![rect_mm(0.0, 0.0, 9.0, 9.0)])],
        vec![update],
        Vec::new(),
    )
    .expect("a valid path-z must be non-fatal");

    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].code, 3001);
    assert_eq!(diagnostics[0].severity, DiagnosticSeverity::Warn);
    assert!(
        diagnostics[0].message.contains("path 0") && diagnostics[0].message.contains("vertex 2"),
        "diagnostic must name path/vertex: {}",
        diagnostics[0].message
    );
    let committed = blackboard.slice_ir().expect("slice IR")[0]
        .regions
        .iter()
        .find(|region| region.region_id == a_key.region_id)
        .expect("A");
    assert_eq!(committed.polygons, vec![rect_mm(0.0, 0.0, 9.0, 9.0)]);
}

/// AC-8b: a `path_z_updates` entry naming a path index the region does not have
/// is a typed error, and the blackboard snapshot stays pointer-identical — the
/// same output's polygon update must NOT land.
#[test]
fn slice_postprocess_path_z_carriage_path_index_out_of_range() {
    let (mut blackboard, a_key, _b_key) = two_region_blackboard();
    let before = Arc::clone(blackboard.slice_ir().expect("slice IR"));

    let error = apply_slice_mutator_output(
        &mut blackboard,
        SliceMutatorStage::SlicePostProcess,
        vec![(a_key.clone(), vec![rect_mm(0.0, 0.0, 9.0, 9.0)])],
        vec![SlicePathZUpdate {
            key: a_key.clone(),
            path_index: 1,
            vertex_index: 0,
            z: 0.42,
        }],
        Vec::new(),
    )
    .expect_err("a path index past the region's polygons must reject the commit");

    match error {
        SlicePostProcessCommitError::PathIndexOutOfRange {
            key,
            path_index,
            polygon_count,
        } => {
            assert_eq!(key, a_key);
            assert_eq!(path_index, 1);
            assert_eq!(
                polygon_count, 1,
                "the effective polygons come from the same output's polygon update"
            );
        }
        other => panic!("expected PathIndexOutOfRange, got {other:?}"),
    }
    let after = blackboard.slice_ir().expect("slice IR");
    assert!(
        Arc::ptr_eq(&before, after),
        "a rejected commit must leave the blackboard snapshot unchanged"
    );
}

/// AC-8b: a `path_z_updates` entry naming a vertex past the addressed path's
/// contour is a typed error, and the blackboard snapshot stays
/// pointer-identical. No polygon update is supplied, so the path index is
/// resolved against the committed region's own polygons.
#[test]
fn slice_postprocess_path_z_carriage_vertex_index_out_of_range() {
    let (mut blackboard, a_key, _b_key) = two_region_blackboard();
    let before = Arc::clone(blackboard.slice_ir().expect("slice IR"));

    let error = apply_slice_mutator_output(
        &mut blackboard,
        SliceMutatorStage::SlicePostProcess,
        Vec::new(),
        vec![SlicePathZUpdate {
            key: a_key.clone(),
            path_index: 0,
            vertex_index: 4,
            z: 0.42,
        }],
        Vec::new(),
    )
    .expect_err("a vertex index past the contour must reject the commit");

    match error {
        SlicePostProcessCommitError::VertexIndexOutOfRange {
            key,
            path_index,
            vertex_index,
            vertex_count,
        } => {
            assert_eq!(key, a_key);
            assert_eq!(path_index, 0);
            assert_eq!(vertex_index, 4);
            assert_eq!(
                vertex_count, 4,
                "region A is a four-point square (valid indices 0..=3)"
            );
        }
        other => panic!("expected VertexIndexOutOfRange, got {other:?}"),
    }
    let after = blackboard.slice_ir().expect("slice IR");
    assert!(
        Arc::ptr_eq(&before, after),
        "a rejected commit must leave the blackboard snapshot unchanged"
    );
}

/// AC-8b end-to-end: the real `dispatch-prepass-slice-postprocess-guest` emits
/// one `set_path_z` through the WIT builder. The value survives the full
/// guest → WIT → host → `PrepassStageOutput` round trip exactly, and the
/// production `execute_prepass` driver reports it as a non-fatal 3001
/// diagnostic on the module's audit while the shifted polygons commit.
#[test]
fn slice_postprocess_path_z_carriage_wit_roundtrip() {
    let (mut blackboard, region_key) =
        single_region_prepass_blackboard(vec![rect_mm(0.0, 0.0, 10.0, 10.0)]);
    let stage: StageId = SLICE_POSTPROCESS_STAGE.to_string();
    let guest = SliceGuest::new("com.test.slice-path-z", POSTPROCESS_GUEST, &stage, true);
    let dispatcher = dispatcher();

    // --- the WIT round trip: what the guest emitted is what the host lifted ---
    let output = PrepassStageRunner::run_stage(
        &dispatcher,
        &stage,
        &guest.live(),
        crate::common::prepass_input(&blackboard),
    )
    .expect("wasm SlicePostProcess dispatch");
    let PrepassStageOutput::SlicePostProcess {
        polygon_updates,
        path_z_updates,
        uncompensated_updates,
    } = output
    else {
        panic!("expected a slice-postprocess output, got {output:?}");
    };
    assert_eq!(
        path_z_updates,
        vec![SlicePathZUpdate {
            key: region_key.clone(),
            path_index: 0,
            vertex_index: 0,
            z: 0.2,
        }],
        "the WIT builder round-trip must preserve (key, path 0, vertex 0, region z)"
    );
    assert_eq!(
        polygon_updates,
        vec![(region_key.clone(), vec![rect_mm(1.0, 0.0, 11.0, 10.0)])],
        "the guest writes the read polygons shifted by +1 mm in X"
    );
    assert!(
        uncompensated_updates.is_empty(),
        "the postprocess guest sets no un-compensated footprint"
    );

    // --- the production driver: non-fatal diagnostic + committed polygons ----
    let plan = ExecutionPlan {
        prepass_stages: vec![CompiledStage {
            stage_id: stage.clone(),
            modules: vec![guest.module.clone()],
        }],
        ..ExecutionPlan::default()
    };
    let wasm_handles = HashMap::from([(guest.module.module_id().clone(), guest.handle())]);
    let audits = execute_prepass(&plan, &mut blackboard, &dispatcher, &wasm_handles)
        .expect("prepass driver must commit the path-z output");

    let path_z_diagnostics: Vec<_> = audits
        .iter()
        .flat_map(|audit| audit.diagnostics.iter())
        .filter(|diagnostic| diagnostic.code == 3001)
        .collect();
    assert_eq!(
        path_z_diagnostics.len(),
        1,
        "exactly one 3001 diagnostic on the module audit, got {audits:?}"
    );
    assert_eq!(path_z_diagnostics[0].severity, DiagnosticSeverity::Warn);
    assert!(
        path_z_diagnostics[0].message.contains("path 0")
            && path_z_diagnostics[0].message.contains("vertex 0"),
        "diagnostic must name path/vertex: {}",
        path_z_diagnostics[0].message
    );

    let committed = blackboard.slice_ir().expect("slice IR")[0]
        .regions
        .iter()
        .find(|region| region.object_id == region_key.object_id)
        .expect("committed region");
    assert_eq!(
        committed.polygons,
        vec![rect_mm(1.0, 0.0, 11.0, 10.0)],
        "the shifted polygons must commit alongside the non-fatal diagnostic"
    );
}

// ---------------------------------------------------------------------------
// AC-N2 / AC-N3
// ---------------------------------------------------------------------------

/// AC-N2: an update naming an absent region key is a typed error and leaves
/// the committed `SliceIR` unchanged.
#[test]
fn slice_postprocess_unknown_region_key_is_rejected() {
    let (mut blackboard, a_key, _b_key) = two_region_blackboard();
    let before = Arc::clone(blackboard.slice_ir().expect("slice IR"));
    let unknown = key(0, "obj", 999, &[]);

    let error = apply_slice_mutator_output(
        &mut blackboard,
        SliceMutatorStage::SlicePostProcess,
        vec![
            (a_key, vec![rect_mm(0.0, 0.0, 1.0, 1.0)]),
            (unknown.clone(), vec![rect_mm(0.0, 0.0, 1.0, 1.0)]),
        ],
        Vec::new(),
        Vec::new(),
    )
    .expect_err("unknown key must reject the whole commit");

    match error {
        SlicePostProcessCommitError::UnknownRegionKey { key } => assert_eq!(key, unknown),
        other => panic!("expected UnknownRegionKey, got {other:?}"),
    }
    let after = blackboard.slice_ir().expect("slice IR");
    assert!(
        Arc::ptr_eq(&before, after),
        "rejected commit must leave the blackboard snapshot unchanged"
    );
}

/// AC-N3: the additive field is a minor schema bump and old JSON decodes with
/// `None`.
#[test]
fn uncompensated_polygons_schema_is_additive() {
    assert_eq!(
        slicer_ir::CURRENT_SLICE_IR_SCHEMA_VERSION,
        slicer_ir::SemVer {
            major: 4,
            minor: 11,
            patch: 0
        }
    );
    let decoded: SlicedRegion = serde_json::from_str(
        r#"{"object_id":"o","region_id":1,"polygons":[],"infill_areas":[],"nonplanar_surface":null,"effective_layer_height":0.2}"#,
    )
        .expect("missing additive field must decode");
    assert_eq!(decoded.uncompensated_polygons, None);
}
