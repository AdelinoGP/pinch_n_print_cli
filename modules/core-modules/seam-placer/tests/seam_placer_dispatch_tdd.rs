//! SDK-level dispatch tests for the seam-placer module.
//!
//! Migrated from `crates/slicer-runtime/tests/live_seam_path_tdd.rs` as part
//! of the packet-28 follow-up cleanup: SDK-level trait tests belong inside
//! the module crate, not inside `slicer-runtime`. The host should only carry
//! tests for host plumbing (commit paths, blackboard contracts, dispatch
//! routing). These four tests exercise `SeamPlacer::run_wall_postprocess`
//! directly through the Rust trait — the wasmtime live-dispatch shape is
//! covered separately by host-level integration tests.

use std::collections::HashMap;

use slicer_ir::{
    ConfigValue, ConfigView, ExtrusionPath3D, ExtrusionRole, Point3WithWidth, SeamCandidate,
    SeamReason, WallBoundaryType, WallFeatureFlags, WallLoop,
};
use slicer_sdk::builders::PerimeterOutputBuilder;
use slicer_sdk::test_prelude::{seam_candidate, PerimeterRegionViewBuilder};
use slicer_sdk::traits::LayerModule;
use slicer_sdk::views::PerimeterRegionView;

use seam_placer::SeamPlacer;
use slicer_sdk::test_support::fixtures::extrusion_path3d_base;

// ── Helpers (mirrors live_seam_path_tdd.rs's IR builders) ───────────────

fn empty_seam_config() -> ConfigView {
    ConfigView::from_map(HashMap::new())
}

fn random_seam_config() -> ConfigView {
    let mut fields = HashMap::new();
    fields.insert(
        "seam_position".to_string(),
        ConfigValue::String("random".to_string()),
    );
    ConfigView::from_map(fields)
}

fn ir_point(x: f32, y: f32, z: f32) -> Point3WithWidth {
    Point3WithWidth {
        x,
        y,
        z,
        width: 0.4,
        ..Default::default()
    }
}

fn ir_flags(count: usize) -> Vec<WallFeatureFlags> {
    vec![WallFeatureFlags::default(); count]
}

fn ir_wall(layer_z: f32, points: &[(f32, f32)]) -> WallLoop {
    let path_points: Vec<_> = points
        .iter()
        .map(|(x, y)| ir_point(*x, *y, layer_z))
        .collect();
    let flags = ir_flags(path_points.len());
    let path = ExtrusionPath3D {
        points: path_points,
        ..extrusion_path3d_base(ExtrusionRole::OuterWall)
    };
    PerimeterRegionViewBuilder::new()
        .add_outer_wall_with_flags(path, flags, WallBoundaryType::ExteriorSurface)
        .build()
        .wall_loops()[0]
        .clone()
}

fn ir_candidate(x: f32, y: f32, z: f32, score: f32, reason: SeamReason) -> SeamCandidate {
    seam_candidate(ir_point(x, y, z), score, reason)
}

fn sdk_region(
    object_id: &str,
    region_id: u64,
    walls: Vec<WallLoop>,
    candidates: Vec<SeamCandidate>,
) -> PerimeterRegionView {
    {
        let mut tmp = PerimeterRegionView::default();
        tmp.set_object_id(object_id.to_string());
        tmp.set_region_id(region_id);
        tmp.set_wall_loops(walls);
        tmp.set_infill_areas(vec![]);
        tmp.set_seam_candidates(candidates);
        tmp.set_resolved_seam(None);
        tmp
    }
}

// ── Dispatch tests ─────────────────────────────────────────────────────

#[test]
fn seam_placer_selects_lowest_effective_score_candidate() {
    let config = empty_seam_config();
    let module = SeamPlacer::from_config(&config).expect("module init must succeed");
    let regions = vec![sdk_region(
        "obj-a",
        0,
        vec![ir_wall(0.2, &[(1.0, 0.0), (2.0, 0.0), (3.0, 0.0)])],
        vec![
            ir_candidate(1.0, 0.0, 0.2, 0.55, SeamReason::Aligned),
            ir_candidate(2.0, 0.0, 0.2, 0.60, SeamReason::Sharp),
            ir_candidate(3.0, 0.0, 0.2, 0.45, SeamReason::Aligned),
        ],
    )];
    let mut output = PerimeterOutputBuilder::new();

    module
        .run_wall_postprocess(0, &regions, &mut output, &config)
        .expect("wall postprocess must succeed");

    let seam = output
        .resolved_seam()
        .expect("selected seam must be committed to output");
    assert_eq!(
        seam.wall_index, 0,
        "single-wall region must resolve to wall 0"
    );
    assert!(
        (seam.point.x - 2.0).abs() < 0.001,
        "lowest effective score candidate should win, got seam at x={} instead of 2.0",
        seam.point.x
    );
}

#[test]
fn seam_rotation_preserves_non_target_walls() {
    let config = empty_seam_config();
    let module = SeamPlacer::from_config(&config).expect("module init must succeed");
    // Closed loops (explicit closing repeat): only loops are seam-rotated.
    let outer_wall = ir_wall(0.2, &[(0.0, 0.0), (1.0, 0.0), (2.0, 0.0), (0.0, 0.0)]);
    let inner_wall = ir_wall(0.2, &[(0.0, 1.0), (1.0, 1.0), (2.0, 1.0), (0.0, 1.0)]);
    let regions = vec![sdk_region(
        "obj-a",
        0,
        vec![outer_wall.clone(), inner_wall.clone()],
        vec![ir_candidate(1.0, 1.0, 0.2, 0.10, SeamReason::Aligned)],
    )];
    let mut output = PerimeterOutputBuilder::new();

    module
        .run_wall_postprocess(0, &regions, &mut output, &config)
        .expect("wall postprocess must succeed");

    let seam = output
        .resolved_seam()
        .expect("resolved seam must be emitted for the selected wall");
    assert_eq!(
        seam.wall_index, 1,
        "candidate on second wall must resolve to wall 1"
    );

    let rotated_loops = output.rotated_wall_loops();
    assert_eq!(
        rotated_loops.len(),
        2,
        "all region walls must be re-emitted so sibling walls survive commit"
    );
    assert_eq!(
        rotated_loops[0].2, outer_wall,
        "non-target sibling wall must be preserved in original order"
    );
    assert_eq!(
        rotated_loops[1].2.path.points[0],
        ir_point(1.0, 1.0, 0.2),
        "target wall must be rotated so the seam point becomes the first vertex"
    );
}

#[test]
fn seam_contract_is_deterministic_across_repeated_dispatch() {
    let config = random_seam_config();
    let module = SeamPlacer::from_config(&config).expect("module init must succeed");

    let run_once = || {
        let mut output = PerimeterOutputBuilder::new();
        let regions = vec![sdk_region(
            "obj-a",
            0,
            vec![ir_wall(
                0.2,
                &[(0.0, 0.0), (1.0, 0.0), (2.0, 0.0), (3.0, 0.0)],
            )],
            vec![
                ir_candidate(0.0, 0.0, 0.2, 0.2, SeamReason::Aligned),
                ir_candidate(1.0, 0.0, 0.2, 0.2, SeamReason::Aligned),
                ir_candidate(2.0, 0.0, 0.2, 0.2, SeamReason::Aligned),
                ir_candidate(3.0, 0.0, 0.2, 0.2, SeamReason::Aligned),
            ],
        )];
        module
            .run_wall_postprocess(7, &regions, &mut output, &config)
            .expect("wall postprocess must succeed");
        (
            output.resolved_seam().cloned(),
            output.rotated_wall_loops().to_vec(),
        )
    };

    let first = run_once();
    let second = run_once();
    assert_eq!(
        first.0, second.0,
        "repeated identical dispatches must resolve the same seam"
    );
    assert_eq!(
        first.1, second.1,
        "repeated identical dispatches must emit byte-identical rotated loops"
    );
}

#[test]
fn seam_candidate_missing_from_any_wall_is_non_fatal_and_preserves_walls() {
    // Contract post-multi-module dispatch review (HIGH-2, 2026-06-09): when the resolved seam's coordinates
    // don't match any wall-loop vertex within tolerance (`seam-planner-default`
    // emits mesh-corner coords while walls live on the inset boundary — a
    // pre-existing coord-space gap), the module MUST NOT fail the layer and
    // MUST still emit every wall loop in pristine, un-rotated form so the
    // region appears in `convert_perimeter_output`'s buckets. Dropping the
    // region's walls here corrupts the `(object_id, region_id)` pairing in
    // `layer_executor::commit_layer_outputs` for multi-region prints.
    let config = empty_seam_config();
    let module = SeamPlacer::from_config(&config).expect("module init must succeed");
    let wall_points = [(0.0, 0.0), (1.0, 0.0), (2.0, 0.0)];
    let regions = vec![sdk_region(
        "obj-a",
        0,
        vec![ir_wall(0.2, &wall_points)],
        vec![ir_candidate(99.0, 99.0, 0.2, 0.10, SeamReason::Aligned)],
    )];
    let mut output = PerimeterOutputBuilder::new();

    let result = module.run_wall_postprocess(0, &regions, &mut output, &config);
    result.expect("non-matching seam candidate must not fail the layer");

    assert!(
        output.resolved_seam().is_none(),
        "no candidate matched any wall vertex → no resolved seam was committed"
    );
    let rotated = output.rotated_wall_loops();
    assert_eq!(
        rotated.len(),
        1,
        "the input wall must still be present in the output"
    );
    let (_, _, emitted_loop) = &rotated[0];
    let emitted_xy: Vec<(f32, f32)> = emitted_loop
        .path
        .points
        .iter()
        .map(|p| (p.x, p.y))
        .collect();
    let expected_xy: Vec<(f32, f32)> = wall_points.to_vec();
    assert_eq!(
        emitted_xy, expected_xy,
        "wall must be emitted pristine (un-rotated) when the seam can't be placed"
    );
}

/// AC-9 (packet 11, step 10): a closed wall loop whose `width_profile.widths`
/// is short must not be rotated into a re-shaped parallel array. The module
/// records a non-fatal code-8 diagnostic naming the wall index and both
/// lengths, and still emits the loop untouched so the region's walls reach
/// the output (HIGH-2 wall preservation).
#[test]
fn mismatched_parallel_arrays_report_non_fatal_code_8() {
    let config = empty_seam_config();
    let module = SeamPlacer::from_config(&config).expect("module init must succeed");
    // Closed loop with an explicit closing repeat; the seam candidate sits on
    // vertex 1, so rotation of wall 0 is attempted.
    let mut wall = ir_wall(0.2, &[(0.0, 0.0), (1.0, 0.0), (2.0, 0.0), (0.0, 0.0)]);
    // Mismatch: two widths against four points.
    wall.width_profile.widths = vec![0.4, 0.5];
    let input_points = wall.path.points.clone();
    let input_widths = wall.width_profile.widths.clone();
    let regions = vec![sdk_region(
        "obj-a",
        0,
        vec![wall],
        vec![ir_candidate(1.0, 0.0, 0.2, 0.10, SeamReason::Aligned)],
    )];
    let mut output = PerimeterOutputBuilder::new();

    let result = module.run_wall_postprocess(0, &regions, &mut output, &config);
    let err = result.expect_err("mismatched parallel arrays must surface a diagnostic");
    assert!(!err.fatal, "code 8 is a non-fatal diagnostic");
    assert_eq!(err.code, 8, "mismatched parallel arrays report code 8");
    assert!(
        err.message.contains("wall loop 0"),
        "message must name the wall index, got: {:?}",
        err.message
    );
    assert!(
        err.message.contains("width_profile.widths"),
        "message must name the mismatched array, got: {:?}",
        err.message
    );
    assert!(
        !err.message.contains("wall-counts"),
        "message must not reuse the unrelated wall-counts wording, got: {:?}",
        err.message
    );
    assert!(
        err.message.contains("length 2") && err.message.contains("length 4"),
        "message must name both lengths, got: {:?}",
        err.message
    );

    // The wall still reaches the output, untouched (element .2 of the entry
    // whose .1 is the wall index).
    let rotated = output.rotated_wall_loops();
    assert_eq!(
        rotated.len(),
        1,
        "the mismatched wall must still be emitted"
    );
    let (_, wall_index, emitted_loop) = &rotated[0];
    assert_eq!(*wall_index, 0);
    assert_eq!(
        emitted_loop.path.points, input_points,
        "the emitted loop must keep the input points"
    );
    assert_eq!(
        emitted_loop.width_profile.widths, input_widths,
        "the emitted loop must keep the input widths, not a re-shaped array"
    );
}

/// M-03 / MX-004: when the mismatched parallel array is `feature_flags`,
/// the code-8 diagnostic names `feature_flags` (not `width_profile.widths`)
/// and still reports both lengths.
#[test]
fn mismatched_feature_flags_report_non_fatal_code_8_naming_the_array() {
    let config = empty_seam_config();
    let module = SeamPlacer::from_config(&config).expect("module init must succeed");
    let mut wall = ir_wall(0.2, &[(0.0, 0.0), (1.0, 0.0), (2.0, 0.0), (0.0, 0.0)]);
    // Widths still match the four points; only the flags array is short.
    assert_eq!(wall.width_profile.widths.len(), wall.path.points.len());
    wall.feature_flags.truncate(2);
    let regions = vec![sdk_region(
        "obj-a",
        0,
        vec![wall],
        vec![ir_candidate(1.0, 0.0, 0.2, 0.10, SeamReason::Aligned)],
    )];
    let mut output = PerimeterOutputBuilder::new();

    let result = module.run_wall_postprocess(0, &regions, &mut output, &config);
    let err = result.expect_err("mismatched feature_flags must surface a diagnostic");
    assert!(!err.fatal, "code 8 is a non-fatal diagnostic");
    assert_eq!(err.code, 8, "mismatched parallel arrays report code 8");
    assert!(
        err.message.contains("wall loop 0"),
        "message must name the wall index, got: {:?}",
        err.message
    );
    assert!(
        err.message.contains("feature_flags"),
        "message must name the mismatched array, got: {:?}",
        err.message
    );
    assert!(
        !err.message.contains("width_profile.widths") && !err.message.contains("wall-counts"),
        "message must not name another array, got: {:?}",
        err.message
    );
    assert!(
        err.message.contains("length 2") && err.message.contains("length 4"),
        "message must name both lengths, got: {:?}",
        err.message
    );
}
