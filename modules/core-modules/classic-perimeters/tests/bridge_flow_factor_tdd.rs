//! Packet 17 Shape B regression probe for classic-perimeters' deliberately
//! direct perimeter bridging path. Unlike the infill wrapper, perimeter flow
//! keeps the nozzle thread base and each wall's own emitted bead width even
//! when `bridge_line_width` is positive.

use classic_perimeters::ClassicPerimeters;
use slicer_core::flow::bridging_flow;
use slicer_ir::{ConfigView, LoopType};
use slicer_sdk::builders::PerimeterOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;

fn make_config(thick_bridges: bool) -> ConfigView {
    ConfigViewBuilder::new()
        .float("resolution", 0.01)
        .float("nozzle_diameter", 0.4)
        .float("layer_height", 0.2)
        // A positive infill bridge width must not leak into perimeter flow.
        .float("bridge_line_width", 0.6)
        .float("initial_layer_line_width", 0.0)
        .float("outer_wall_line_width", 0.0)
        .float("inner_wall_line_width", 0.0)
        .float("line_width", 0.45)
        .float("seam_candidate_angle_threshold_deg", 30.0)
        .float("filter_out_gap_fill", 0.5)
        .float("sparse_infill_density", 20.0)
        .float("bridge_flow", 0.7)
        .bool("thick_bridges", thick_bridges)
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
        .int("wall_loops", 2)
        .int("extra_perimeters", 0)
        .int("support_raft_layers", 0)
        .bool("detect_overhang_wall", true)
        .bool("overhang_reverse", false)
        .bool("overhang_reverse_internal_only", false)
        .float_or_percent("overhang_reverse_threshold", 50.0, true)
        .float("perimeter_arc_tolerance", 0.0125)
        .build()
}

fn make_region() -> SliceRegionView {
    // Cover the square's (-5, -5) wall corner while leaving other vertices
    // outside the bridge area, so both flow branches are exercised.
    SliceRegionViewBuilder::new()
        .object_id("obj-1")
        .region_id(1)
        .z(0.2)
        .add_polygon(square_polygon(0.0, 0.0, 10.0))
        .bridge_areas(vec![square_polygon(-5.0, -5.0, 4.0)])
        .build()
}

fn assert_direct_perimeter_flow(thick_bridges: bool) {
    let config = make_config(thick_bridges);
    let module = ClassicPerimeters::from_config(&config).unwrap();
    let regions = vec![make_region()];
    let paint = PaintRegionLayerView::new(0);
    let mut output = PerimeterOutputBuilder::new();
    module
        .run_perimeters(0, &regions, &paint, &mut output, &config)
        .unwrap();

    let mut found_bridge = false;
    let mut found_non_bridge = false;
    for wall in output.wall_loops() {
        if !matches!(wall.loop_type, LoopType::Outer | LoopType::Inner) {
            continue;
        }
        for (index, flag) in wall.feature_flags.iter().enumerate() {
            let point = &wall.path.points[index];
            let expected = if flag.is_bridge {
                found_bridge = true;
                bridging_flow(0.7, thick_bridges, 0.4, point.width, 0.2)
            } else {
                found_non_bridge = true;
                1.0
            };
            assert!(
                (point.flow_factor - expected).abs() < 1e-6,
                "thick={thick_bridges} loop={:?} vertex={index} bridge={}: expected direct perimeter flow {expected} for width {}, got {}",
                wall.loop_type,
                flag.is_bridge,
                point.width,
                point.flow_factor
            );
        }
    }
    assert!(found_bridge, "fixture must emit bridge vertices");
    assert!(
        found_non_bridge,
        "fixture must retain non-bridge vertices as a control"
    );
}

#[test]
fn thin_bridge_vertices_keep_direct_ratio_and_non_bridge_control() {
    assert_direct_perimeter_flow(false);
}

#[test]
fn thick_bridge_vertices_keep_direct_nozzle_thread_and_wall_bead() {
    assert_direct_perimeter_flow(true);
    let absolute_anchor = bridging_flow(0.7, true, 0.4, 0.4, 0.2);
    assert!(
        (absolute_anchor - 1.0996).abs() < 1e-3,
        "independent direct-formula anchor failed: {absolute_anchor}"
    );
}
