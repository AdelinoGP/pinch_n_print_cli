//! AC-5 (packet orca-feature-gaps_09): `LoopType::Hole` carries the
//! contour-vs-hole distinction from both perimeter generators.
//!
//! The test constructs a single `ExPolygon` with both windings — a
//! counter-clockwise contour and a clockwise hole — and runs it through
//! `classic-perimeters` (`run_perimeters`) and separately through
//! `arachne-perimeters`. Each generator must emit a contour ring labelled
//! `LoopType::Outer` (depth 0) and a hole ring labelled `LoopType::Hole`
//! rather than collapsing both into the depth-only `Outer` label.

#![allow(missing_docs)]

use arachne_perimeters::ArachnePerimeters;
use classic_perimeters::ClassicPerimeters;
use slicer_ir::{ConfigView, ExPolygon, LoopType, Polygon};
use slicer_sdk::builders::PerimeterOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;

/// 10 mm square counter-clockwise contour with a centred 4 mm square hole
/// whose vertices wind clockwise (the canonical `ExPolygon` hole winding).
fn square_with_clockwise_hole() -> ExPolygon {
    let mut poly = square_polygon(0.0, 0.0, 10.0);
    let mut hole: Polygon = square_polygon(0.0, 0.0, 4.0).contour;
    hole.points.reverse();
    assert!(
        signed_area_units(&poly.contour.points) > 0.0,
        "fixture contour must wind counter-clockwise"
    );
    assert!(
        signed_area_units(&hole.points) < 0.0,
        "fixture hole must wind clockwise"
    );
    poly.holes.push(hole);
    poly
}

fn signed_area_units(points: &[slicer_ir::Point2]) -> f64 {
    let mut sum = 0.0_f64;
    for index in 0..points.len() {
        let a = points[index];
        let b = points[(index + 1) % points.len()];
        sum += (a.x as f64) * (b.y as f64) - (b.x as f64) * (a.y as f64);
    }
    sum
}

fn region(z: f32) -> SliceRegionView {
    SliceRegionViewBuilder::new()
        .object_id("loop-type-obj")
        .region_id(0)
        .z(z)
        .add_polygon(square_with_clockwise_hole())
        .build()
}

/// Classic generator baseline: the keys its classified reads touch at their
/// manifest defaults, with `wall_loops = 1` so the emitted set is one contour
/// ring and one hole ring.
fn classic_config() -> ConfigView {
    ConfigViewBuilder::new()
        .float("resolution", 0.01)
        .float("nozzle_diameter", 0.4)
        .float("layer_height", 0.2)
        .float("bridge_line_width", 0.0)
        .float("initial_layer_line_width", 0.0)
        .float("outer_wall_line_width", 0.0)
        .float("inner_wall_line_width", 0.0)
        .float("seam_candidate_angle_threshold_deg", 30.0)
        .float("filter_out_gap_fill", 0.5)
        .float("sparse_infill_density", 20.0)
        .float("bridge_flow", 1.0)
        .float("smaller_perimeter_line_width", 0.25)
        .float("small_perimeter_threshold", 0.8)
        .float("narrow_loop_length_threshold_mm", 10.0)
        .float("min_width_top_surface", 0.0)
        .float_or_percent("infill_wall_overlap", 15.0, true)
        .float_or_percent("top_bottom_infill_wall_overlap", 25.0, true)
        .bool("detect_thin_wall", false)
        .bool("gap_fill_medial_axis_on_painted", false)
        .bool("slice_has_paint", false)
        .bool("precise_outer_wall", false)
        .bool("alternate_extra_wall", false)
        .bool("spiral_mode", false)
        .bool("extra_perimeters_on_overhangs", false)
        .bool("only_one_wall_top", false)
        .bool("only_one_wall_first_layer", false)
        .bool("detect_overhang_wall", true)
        .bool("overhang_reverse", false)
        .bool("overhang_reverse_internal_only", false)
        .float_or_percent("overhang_reverse_threshold", 50.0, true)
        .bool("thick_bridges", false)
        .int("extra_perimeters", 0)
        .int("support_raft_layers", 0)
        .float("perimeter_arc_tolerance", 0.0125)
        .int("wall_loops", 1)
        .float("line_width", 0.4)
        .build()
}

/// Arachne generator baseline: the classified-read keys at manifest defaults,
/// with `wall_loops = 1`.
fn arachne_config() -> ConfigView {
    ConfigViewBuilder::new()
        .float("resolution", 0.01)
        .int("wall_loops", 1)
        .float("inner_wall_line_width", 0.4)
        .float("outer_wall_line_width", 0.4)
        .bool("detect_thin_wall", false)
        .float("layer_height", 0.2)
        .float("nozzle_diameter", 0.4)
        .float("line_width", 0.45)
        .float("bridge_line_width", 0.0)
        .float("initial_layer_line_width", 0.0)
        .int("extra_perimeters", 0)
        .bool("precise_outer_wall", false)
        .string("wall_sequence", "InnerOuter")
        .int("support_raft_layers", 0)
        .bool("only_one_wall_top", false)
        .string("wall_direction", "counter_clockwise")
        .bool("alternate_extra_wall", false)
        .bool("spiral_mode", false)
        .float("sparse_infill_density", 20.0)
        .bool("only_one_wall_first_layer", false)
        .bool("detect_overhang_wall", true)
        .bool("overhang_reverse", false)
        .bool("overhang_reverse_internal_only", false)
        .float_or_percent("overhang_reverse_threshold", 50.0, true)
        .float("bridge_flow", 1.0)
        .bool("thick_bridges", false)
        .float("seam_candidate_angle_threshold_deg", 30.0)
        .build()
}

fn assert_contour_and_hole_emitted(label: &str, loops: &[LoopType]) {
    assert!(
        loops.contains(&LoopType::Outer),
        "{label}: must emit a contour ring labelled LoopType::Outer; got {loops:?}"
    );
    assert!(
        loops.contains(&LoopType::Hole),
        "{label}: must emit a hole ring labelled LoopType::Hole; got {loops:?}"
    );
    assert!(
        loops.iter().all(|loop_type| *loop_type != LoopType::Inner),
        "{label}: at wall_loops=1 no Inner ring should be emitted; got {loops:?}"
    );
}

#[test]
fn classic_perimeters_emits_contour_outer_and_hole_loop_type() {
    let config = classic_config();
    let module = ClassicPerimeters::from_config(&config).expect("classic config must bind");
    let regions = vec![region(0.2)];
    let paint = PaintRegionLayerView::new(0);
    let mut output = PerimeterOutputBuilder::new();

    module
        .run_perimeters(0, &regions, &paint, &mut output, &config)
        .expect("classic run_perimeters must succeed");

    let loops: Vec<LoopType> = output
        .wall_loops()
        .iter()
        .map(|wall| wall.loop_type)
        .collect();
    assert_contour_and_hole_emitted("classic-perimeters", &loops);
}

#[test]
fn arachne_perimeters_emits_contour_outer_and_hole_loop_type() {
    let config = arachne_config();
    let module = ArachnePerimeters::from_config(&config).expect("arachne config must bind");
    let regions = vec![region(0.2)];
    let paint = PaintRegionLayerView::new(0);
    let mut output = PerimeterOutputBuilder::new();

    module
        .run_perimeters(0, &regions, &paint, &mut output, &config)
        .expect("arachne run_perimeters must succeed");

    let loops: Vec<LoopType> = output
        .wall_loops()
        .iter()
        .map(|wall| wall.loop_type)
        .collect();
    assert_contour_and_hole_emitted("arachne-perimeters", &loops);
}

#[test]
fn loop_type_hole_wire_variant_is_additive() {
    // Every pre-existing wire token still round-trips; the new `Hole` variant
    // is the sixth `wall-loop-type` value and serializes under its own name.
    for (loop_type, token) in [
        (LoopType::Outer, "\"Outer\""),
        (LoopType::Inner, "\"Inner\""),
        (LoopType::ThinWall, "\"ThinWall\""),
        (LoopType::NonPlanarShell, "\"NonPlanarShell\""),
        (LoopType::GapFill, "\"GapFill\""),
        (LoopType::Hole, "\"Hole\""),
    ] {
        let encoded = serde_json::to_string(&loop_type).expect("LoopType must serialize");
        assert_eq!(encoded, token, "wire spelling for {loop_type:?}");
        let decoded: LoopType = serde_json::from_str(&encoded).expect("LoopType must deserialize");
        assert_eq!(decoded, loop_type);
    }
}
