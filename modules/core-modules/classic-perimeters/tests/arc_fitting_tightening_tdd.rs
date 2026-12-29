//! Packet `orca-feature-gaps_29`/`orca-feature-gaps_30` style tightening test:
//! canonical `PerimeterGenerator::process_classic` computes
//! `surface_simplify_resolution = (enable_arc_fitting && !has_fuzzy_skin) ?
//! 0.2 * m_scaled_resolution : m_scaled_resolution`.
//!
//! These tests observe the module's contour simplification output through the
//! published infill area (`wall_loops = 0` publishes the simplified contour),
//! so the tightening is measured on emitted geometry, never a cached field.

use classic_perimeters::ClassicPerimeters;
use slicer_ir::{ExPolygon, Point2, Polygon};
use slicer_sdk::builders::PerimeterOutputBuilder;
use slicer_sdk::contour_resolution::{tolerance_units, RESOLUTION_FLOOR_MM};
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};

/// 10 mm square with a subdivided zig-zag bottom edge of the given amplitude.
/// Interior zig-zag vertices deviate up to `amplitude_mm` from the bottom
/// chord, so Douglas–Peucker with a threshold below the amplitude retains
/// them while a threshold above it collapses the edge to the two corners.
fn wavy_square(amplitude_mm: f32) -> ExPolygon {
    let steps = 20;
    let mut points = Vec::with_capacity(steps + 4);
    for i in 0..=steps {
        let x = 10.0 * (i as f32) / (steps as f32);
        let y = if i % 2 == 1 { amplitude_mm } else { 0.0 };
        points.push(Point2::from_mm(x, y));
    }
    points.push(Point2::from_mm(10.0, 10.0));
    points.push(Point2::from_mm(0.0, 10.0));
    ExPolygon {
        contour: Polygon { points },
        holes: Vec::new(),
    }
}

fn baseline_config() -> ConfigViewBuilder {
    ConfigViewBuilder::new()
        .float("resolution", 0.05)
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
        .float("line_width", 0.4)
        .bool("detect_thin_wall", false)
        .bool("gap_fill_medial_axis_on_painted", false)
        .bool("slice_has_paint", false)
        .bool("precise_outer_wall", false)
        .bool("alternate_extra_wall", false)
        .bool("spiral_mode", false)
        .bool("extra_perimeters_on_overhangs", false)
        .bool("only_one_wall_top", false)
        .bool("only_one_wall_first_layer", false)
        .bool("thick_bridges", false)
        .bool("detect_overhang_wall", true)
        .bool("overhang_reverse", false)
        .bool("overhang_reverse_internal_only", false)
        .float_or_percent("overhang_reverse_threshold", 50.0, true)
        .int("wall_loops", 0)
        .int("extra_perimeters", 0)
        .int("support_raft_layers", 0)
        .float("perimeter_arc_tolerance", 0.0125)
}

fn simplified_vertex_count(resolution: f64, enable_arc_fitting: bool, amplitude_mm: f32) -> usize {
    let config = baseline_config()
        .float("resolution", resolution)
        .bool("enable_arc_fitting", enable_arc_fitting)
        .build();
    let module = ClassicPerimeters::from_config(&config).expect("config must construct module");
    let region = SliceRegionViewBuilder::new()
        .object_id("arc-tightening")
        .region_id(1)
        .z(0.2)
        .add_polygon(wavy_square(amplitude_mm))
        .build();
    let mut output = PerimeterOutputBuilder::new();
    module
        .run_perimeters(
            0,
            &[region],
            &PaintRegionLayerView::new(0),
            &mut output,
            &config,
        )
        .expect("run_perimeters must succeed");
    let areas = output
        .infill_areas()
        .first()
        .expect("wall_loops=0 publishes the simplified contour as infill area");
    assert!(
        !areas.is_empty(),
        "simplified fixture must publish a non-empty contour"
    );
    areas
        .iter()
        .map(|area| area.contour.points.len())
        .sum::<usize>()
}

/// AC-4: at `resolution = 0.05` the canonical tightening (0.2 × 0.05 = 0.01 mm)
/// retains strictly more vertices than arc-off (0.05 mm) on a 0.03 mm wave.
#[test]
fn arc_fitting_tightens_resolution_by_five_times() {
    let off = simplified_vertex_count(0.05, false, 0.03);
    let on = simplified_vertex_count(0.05, true, 0.03);
    assert!(off > 0 && on > 0, "both runs must emit geometry");
    assert!(
        on > off,
        "enable_arc_fitting must tighten 0.05 mm resolution to 0.01 mm: \
         arc_on={on} vertices must exceed arc_off={off}"
    );
}

/// AC-4 floor: at `resolution = 0.002`, `0.2 * 0.002 = 0.0004` mm clamps to the
/// canonical `RESOLUTION_FLOOR_MM = 0.001` (10 units), matching arc-off at
/// `resolution = 0.001`, and strictly tighter than arc-off at `0.002`.
#[test]
fn arc_fitting_tightening_clamps_to_resolution_floor() {
    assert!(
        (tolerance_units(0.2 * RESOLUTION_FLOOR_MM * 2.0) - 10.0).abs() < 1e-6,
        "0.2 * 0.002 mm must clamp to the 0.001 mm floor (10 units)"
    );
    let floor_off = simplified_vertex_count(RESOLUTION_FLOOR_MM as f64, false, 0.0015);
    let fine_on = simplified_vertex_count(0.002, true, 0.0015);
    let coarse_off = simplified_vertex_count(0.002, false, 0.0015);
    assert_eq!(
        fine_on, floor_off,
        "arc-on at 0.002 mm must clamp to the 0.001 mm floor and match arc-off at 0.001"
    );
    assert!(
        fine_on > coarse_off,
        "clamped arc-on must retain more vertices than arc-off at 0.002 mm: \
         fine_on={fine_on} coarse_off={coarse_off}"
    );
}
