use crate::common::*;
use slicer_ir::{
    ExPolygon, GlobalLayer, PaintSemantic, PaintValue, Point2, Polygon, SliceIR, SlicedRegion,
};
use std::collections::HashMap;

#[test]
fn empty_guest_output_does_not_populate_arena() {
    // When the guest produces no paths (empty but valid), the arena slot should
    // remain empty. The test guest's run_support_postprocess is a no-op stub.
    let mut fx = dispatch_fixture::for_stage("Layer::SupportPostProcess").build();

    let layer = GlobalLayer {
        index: 0,
        z: 0.2,
        ..Default::default()
    };

    fx.run_layer(&layer)
        .expect("Layer::SupportPostProcess dispatch+commit should succeed");

    assert!(
        fx.arena.support().is_none(),
        "support slot should be empty for no-op stage"
    );
}

#[test]
fn real_paint_region_data_visible_through_production_support_dispatch() {
    use slicer_sdk::traits::{PaintRegionLayerView, SupportPaintPolicy};
    use std::sync::Arc;

    fn enclosing_square() -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2::from_mm(-10.0, -10.0),
                    Point2::from_mm(10.0, -10.0),
                    Point2::from_mm(10.0, 10.0),
                    Point2::from_mm(-10.0, 10.0),
                ],
            },
            holes: vec![],
        }
    }
    fn test_probe_polygon() -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2::from_mm(-1.0, -1.0),
                    Point2::from_mm(1.0, -1.0),
                    Point2::from_mm(1.0, 1.0),
                    Point2::from_mm(-1.0, 1.0),
                ],
            },
            holes: vec![],
        }
    }
    fn region_with(polygons: Vec<ExPolygon>, semantics: &[PaintSemantic]) -> SlicedRegion {
        let mut segment_annotations: HashMap<PaintSemantic, Vec<Vec<Option<PaintValue>>>> =
            HashMap::new();
        for sem in semantics {
            segment_annotations.insert(sem.clone(), vec![vec![Some(PaintValue::Flag(true))]]);
        }
        SlicedRegion {
            object_id: "obj1".to_string(),
            region_id: 0u64,
            polygons,
            segment_annotations,
            ..Default::default()
        }
    }
    fn view(semantics: &[PaintSemantic]) -> PaintRegionLayerView {
        let slice = SliceIR {
            schema_version: slicer_ir::CURRENT_SLICE_IR_SCHEMA_VERSION,
            global_layer_index: 0,
            z: 0.2,
            regions: vec![region_with(vec![enclosing_square()], semantics)],
        };
        PaintRegionLayerView::new(0).with_slice_ir(Arc::new(slice))
    }

    let probe = test_probe_polygon();

    // (a) BLOCKER alone → Blocked.
    assert_eq!(
        view(&[PaintSemantic::SupportBlocker]).paint_policy_for(&probe),
        SupportPaintPolicy::Blocked,
        "production support dispatch must surface SupportBlocker as Blocked"
    );

    // (b) ENFORCER alone → Enforced.
    assert_eq!(
        view(&[PaintSemantic::SupportEnforcer]).paint_policy_for(&probe),
        SupportPaintPolicy::Enforced,
        "production support dispatch must surface SupportEnforcer as Enforced"
    );

    // (c) BLOCKER + ENFORCER → Blocked (precedence per docs/10 §"Scenario Trace 2").
    assert_eq!(
        view(&[
            PaintSemantic::SupportBlocker,
            PaintSemantic::SupportEnforcer,
        ])
        .paint_policy_for(&probe),
        SupportPaintPolicy::Blocked,
        "blocker > enforcer precedence must hold when both annotations apply"
    );

    // (d) Neither → DefaultEligible.
    assert_eq!(
        view(&[]).paint_policy_for(&probe),
        SupportPaintPolicy::DefaultEligible,
        "absent annotations must surface as DefaultEligible (defer to overhang-angle / needs_support)"
    );

    // (e) No SliceIR attached → DefaultEligible (host hasn't wired the view).
    assert_eq!(
        PaintRegionLayerView::new(0).paint_policy_for(&probe),
        SupportPaintPolicy::DefaultEligible,
        "view without attached SliceIR must default to eligible (no policy override)"
    );
}

#[test]
fn support_postprocess_empty_bypass_when_no_slice_regions() {
    let mut fx = dispatch_fixture::for_stage("Layer::SupportPostProcess").build();

    let layer = GlobalLayer {
        index: 0,
        z: 0.2,
        ..Default::default()
    };
    fx.run_layer(&layer).unwrap();

    assert!(
        fx.arena.support().is_none(),
        "empty-input post-process: empty bypass preserved"
    );
}

#[test]
fn slice_postprocess_downstream_propagation_preserves_per_region_shape() {
    let mut input_slice = ir_builders::slice_ir::with_count(3).build();
    // Vary the per-region polygon counts (1 / 2 / 3) so the post-process stage
    // has something to normalise. The support guest's `x = polygons().len()`
    // reads the slice the stage *consumed*, so this seed is only a precondition:
    // the meaningful downstream assertion is against the re-emitted output.
    for (index, region) in input_slice.regions.iter_mut().enumerate() {
        while region.polygons.len() <= index {
            let first = region
                .polygons
                .first()
                .expect("the fixture builder gives every region a base polygon")
                .clone();
            region.polygons.push(first);
        }
    }
    let input_identities: Vec<(String, u64)> = input_slice
        .regions
        .iter()
        .map(|region| (region.object_id.clone(), region.region_id))
        .collect();
    assert_eq!(input_identities.len(), 3);
    // Pin the seeded counts independently of the arena's post-process output.
    let seeded_x: Vec<f32> = input_slice
        .regions
        .iter()
        .map(|region| region.polygons.len() as f32)
        .collect();
    assert_eq!(
        seeded_x,
        vec![1.0, 2.0, 3.0],
        "the fixture must seed one, two and three polygons on its three regions"
    );
    let map = dispatch_fixture::region_map_for_slice(
        &input_slice,
        0,
        slicer_ir::ResolvedConfig::default(),
    );
    let mut fx = dispatch_fixture::for_stage("Layer::SlicePostProcess")
        .with_region_map(map.clone())
        .with_slice(input_slice)
        .build();

    let layer = GlobalLayer {
        index: 0,
        z: 0.2,
        ..Default::default()
    };
    fx.run_layer(&layer)
        .expect("Layer::SlicePostProcess dispatch+commit should succeed");

    // After `Layer::SlicePostProcess`, the arena slice must still carry the
    // input's three regions with the same `(object_id, region_id)` identities.
    let slice = fx
        .arena
        .slice()
        .expect("slice slot must stay populated after post-process");
    let post_identities: Vec<(String, u64)> = slice
        .regions
        .iter()
        .map(|region| (region.object_id.clone(), region.region_id))
        .collect();
    assert_eq!(
        post_identities, input_identities,
        "SlicePostProcess must preserve per-region identity"
    );

    // The post-process test guest re-emits exactly one polygon per region
    // (`set_polygons(&key, &[polygon])` in
    // `crates/slicer-wasm-host/test-guests/dispatch-layer-slice-postprocess-guest/src/lib.rs`),
    // so the seeded 1/2/3 counts do not survive unchanged. Pinning that
    // normalisation is what makes the downstream counts below production
    // output rather than a restatement of this fixture.
    let mut downstream_counts: Vec<f32> = slice
        .regions
        .iter()
        .map(|region| region.polygons.len() as f32)
        .collect();
    assert_eq!(
        downstream_counts.len(),
        3,
        "the post-processed slice must still carry three regions"
    );
    downstream_counts.sort_by(|a, b| a.partial_cmp(b).expect("finite polygon counts"));
    assert_eq!(
        downstream_counts,
        vec![1.0, 1.0, 1.0],
        "the post-process guest re-emits one polygon per region; the seeded 1/2/3 \
         counts therefore do not survive, which is what makes the counts below \
         production output rather than a restatement of this fixture"
    );

    // The support test guest pushes one path per region with
    // `x = polygons().len()` and `z = region.z()`
    // (`crates/slicer-wasm-host/test-guests/dispatch-layer-support-postprocess-guest/src/lib.rs`).
    // The expected counts come from the slice the downstream stage actually
    // consumes (`slice`, the post-process output), not from the seeded input:
    // `Layer::SlicePostProcess` re-emits one polygon per region, so the seeded
    // 1/2/3 counts are normalised before the support stage sees them.

    // Now dispatch a downstream stage that consumes slice regions (Support).
    let mut fx_sup = dispatch_fixture::for_stage("Layer::SupportPostProcess")
        .with_region_map(map)
        .with_slice(slice.clone())
        .build();
    fx_sup
        .run_layer(&layer)
        .expect("Layer::SupportPostProcess dispatch+commit should succeed");

    let support = fx_sup
        .arena
        .support()
        .expect("SupportPostProcess must commit a SupportIR for a non-empty slice");
    let paths: Vec<&slicer_ir::ExtrusionPath3D> = support
        .entries
        .iter()
        .flat_map(|entry| entry.paths.iter())
        .collect();
    assert_eq!(
        paths.len(),
        3,
        "the test guest pushes exactly one support path per slice region"
    );

    // Per-region attribution: the committed entries must name the three regions
    // the stage consumed. This is what a guest that pushed three paths for one
    // region would fail, which a bare `x` multiset cannot distinguish.
    let mut support_identities: Vec<(String, u64)> = support
        .entries
        .iter()
        .filter(|entry| !entry.paths.is_empty())
        .map(|entry| (entry.object_id.clone(), entry.region_id))
        .collect();
    support_identities.sort();
    support_identities.dedup();
    let mut expected_support_identities = input_identities.clone();
    expected_support_identities.sort();
    assert_eq!(
        support_identities, expected_support_identities,
        "each committed support entry must keep the source region's identity"
    );

    let mut measured_x: Vec<f32> = paths
        .iter()
        .map(|path| {
            path.points
                .first()
                .expect("support path carries its first point")
                .x
        })
        .collect();
    measured_x.sort_by(|a, b| a.partial_cmp(b).expect("finite first-point x"));
    assert_eq!(
        measured_x, downstream_counts,
        "each support path's first-point x must equal that region's polygon count \
         on the slice the stage consumed"
    );
    for path in &paths {
        let first = path
            .points
            .first()
            .expect("support path carries its first point");
        assert_eq!(
            first.z, 0.2,
            "support path z must equal the slice region z (0.2), got {}",
            first.z
        );
    }
}
