//! Edge-case coverage for classic-perimeters: a concave (L-shaped) region must
//! still emit walls with an Outer wall at index 0 and not panic.

#![allow(missing_docs)]

use classic_perimeters::ClassicPerimeters;
use slicer_ir::{ExPolygon, LoopType, Point2, Polygon};
use slicer_sdk::builders::PerimeterOutputBuilder;
use slicer_sdk::test_prelude::{ConfigViewBuilder, SliceRegionViewBuilder};
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};

/// L-shape: 10×10 square with the upper-right 5×5 quadrant removed.
fn l_shape() -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(-5.0, -5.0),
                Point2::from_mm(5.0, -5.0),
                Point2::from_mm(5.0, 0.0),
                Point2::from_mm(0.0, 0.0),
                Point2::from_mm(0.0, 5.0),
                Point2::from_mm(-5.0, 5.0),
            ],
        },
        holes: vec![],
    }
}

#[test]
fn concave_region_emits_outer_wall_without_panic() {
    // Holds every key `run_perimeters` reads on the tested path (packet 06
    // 5c-prime, design.md item 11): the 27 require_* reads at the guest's
    // manifest-default values (classic-perimeters.toml [config.schema]). The
    // wall-width keys hold the auto sentinel 0 and resolve through the
    // fixture's `line_width` (the already-expanded base width), matching the
    // pre-migration fallback behavior exactly.
    let cfg = ConfigViewBuilder::new()
        .float("resolution", 0.01)
        .float("nozzle_diameter", 0.4)
        .float("layer_height", 0.2)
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
        .int("wall_loops", 2)
        .float("line_width", 0.4)
        // Fail-closed migration keys (classic-perimeters.toml manifest defaults).
        .float("outer_wall_speed", 30.0)
        .float("inner_wall_speed", 45.0)
        .float("perimeter_arc_tolerance", 0.0125)
        .build();
    let module = ClassicPerimeters::from_config(&cfg).unwrap();

    let region = SliceRegionViewBuilder::new()
        .object_id("obj-1")
        .region_id(1)
        .z(0.2)
        .add_polygon(l_shape())
        .build();
    let paint = PaintRegionLayerView::new(0);
    let mut output = PerimeterOutputBuilder::new();

    module
        .run_perimeters(0, &[region], &paint, &mut output, &cfg)
        .expect("run_perimeters must not panic on a concave region");

    let walls = output.wall_loops();
    assert!(!walls.is_empty(), "concave region must still emit walls");
    assert_eq!(
        walls[0].loop_type,
        LoopType::Outer,
        "first wall must be the outer loop"
    );
    assert_eq!(walls[0].perimeter_index, 0, "outer wall is index 0");
}
