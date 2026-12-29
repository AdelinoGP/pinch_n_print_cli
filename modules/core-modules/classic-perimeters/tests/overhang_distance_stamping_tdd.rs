//! Packet 62 AC-12: classic-perimeters stamps `overhang_distance_mm` whenever
//! the overhang fan consumes it (speed bands at 0, `enable_overhang_bridge_fan`
//! on, threshold != 0%).
#![allow(missing_docs)]

use classic_perimeters::ClassicPerimeters;
use slicer_ir::ConfigView;
use slicer_sdk::builders::PerimeterOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};

fn baseline_config() -> ConfigViewBuilder {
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
        .float("perimeter_arc_tolerance", 0.0125)
        .int("wall_loops", 2)
        .float("line_width", 0.4)
}

fn overhang_region() -> slicer_sdk::views::SliceRegionView {
    let mut builder = SliceRegionViewBuilder::new()
        .object_id("obj-1")
        .region_id(1)
        .z(0.2)
        .add_polygon(square_polygon(0.0, 0.0, 10.0))
        .previous_layer_boundary(vec![square_polygon(0.0, 0.0, 10.0)]);
    builder = builder.overhang_band_width_mm(0.4);
    builder.build()
}

fn run_layer_1(config: &ConfigView) -> bool {
    let module = ClassicPerimeters::from_config(config).expect("module config");
    let mut output = PerimeterOutputBuilder::new();
    module
        .run_perimeters(
            1,
            &[overhang_region()],
            &PaintRegionLayerView::new(1),
            &mut output,
            config,
        )
        .expect("run_perimeters");
    output
        .wall_loops()
        .iter()
        .flat_map(|wall| wall.path.points.iter())
        .any(|point| point.overhang_distance_mm.is_some())
}

#[test]
fn classic_stamps_overhang_distance_when_fan_consumes_it() {
    // Speed bands at 0 -> the classifier does not consume distances; the fan
    // does (enabled, threshold 95%), so the producer must stamp them.
    let fan_on = baseline_config()
        .bool("enable_overhang_speed", true)
        .float("overhang_1_4_speed", 0.0)
        .float("overhang_2_4_speed", 0.0)
        .float("overhang_3_4_speed", 0.0)
        .float("overhang_4_4_speed", 0.0)
        .bool("enable_overhang_bridge_fan", true)
        .string("overhang_fan_threshold", "95%")
        .build();
    assert!(
        run_layer_1(&fan_on),
        "layer 1 must carry Some(overhang_distance_mm) when the overhang fan is on"
    );

    // Control: neither consumer is active (speed off, threshold 0%) -> no
    // stamps.
    let inactive = baseline_config()
        .bool("enable_overhang_speed", false)
        .float("overhang_1_4_speed", 0.0)
        .float("overhang_2_4_speed", 0.0)
        .float("overhang_3_4_speed", 0.0)
        .float("overhang_4_4_speed", 0.0)
        .bool("enable_overhang_bridge_fan", true)
        .string("overhang_fan_threshold", "0%")
        .build();
    assert!(
        !run_layer_1(&inactive),
        "no distance stamps when both consumers are inactive"
    );
}
