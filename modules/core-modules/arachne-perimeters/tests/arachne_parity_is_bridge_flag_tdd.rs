//! TDD test for arachne per-vertex parity packet 148, AC-4.
//!
//! `region.bridge_areas()` marks polygons that are bridge spans. Every
//! Outer/Inner `WallLoop` vertex whose path point lies inside one of those
//! areas must get `feature_flags[j].is_bridge == true`; vertices outside get
//! `false`. `ThinWall`/`GapFill` walls must never set `is_bridge`, even if
//! their vertices happen to fall inside a bridge area (mirrors
//! `classic-perimeters`' own is_bridge shape, per-vertex not per-line).

use arachne_perimeters::ArachnePerimeters;
use slicer_core::perimeter_utils::point_in_any_polygon;
use slicer_ir::{mm_to_units, ConfigView, LoopType, Point2};
use slicer_sdk::builders::PerimeterOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;

fn make_config(wall_loops: u32, line_width_mm: f32) -> ConfigView {
    ConfigViewBuilder::new()
        .float("resolution", 0.01)
        .int("wall_loops", wall_loops as i64)
        .float("inner_wall_line_width", line_width_mm as f64)
        .float("outer_wall_line_width", line_width_mm as f64)
        // Required-read baseline (packet 06 5c', item 11): the classified
        // reads in run_perimeters/arachne_params_from_config are now
        // require_*; the view holds every key those paths read, at
        // manifest-default values. line_width holds its post-expansion
        // default (1.125 x nozzle_diameter): the raw 0 is the auto sentinel
        // expanded at Phase B and cannot survive the D-162 spacing gate.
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

/// 10mm square region (centered at origin, per `square_polygon`'s own
/// center-based convention) with the bridge area centered on the region's
/// (-, -) CORNER so it contains that corner's wall vertices (D-166: an
/// origin-centered 4mm bridge square sits ~3mm from the nearest wall under
/// the `max_bead_count = 2 * wall_loops` clamp, so the flag comparison ran
/// vacuously — every vertex outside, every flag false).
fn make_region(side_mm: f32, bridge_side_mm: f32, z: f32) -> SliceRegionView {
    let corner = -side_mm / 2.0;
    SliceRegionViewBuilder::new()
        .object_id("obj-1")
        .region_id(1)
        .z(z)
        .add_polygon(square_polygon(0.0, 0.0, side_mm))
        .bridge_areas(vec![square_polygon(corner, corner, bridge_side_mm)])
        .build()
}

#[test]
fn is_bridge_set_per_vertex_inside_bridge_area_outer_inner_only() {
    let config = make_config(2, 0.4_f32);
    let module = ArachnePerimeters::from_config(&config).unwrap();
    let regions = vec![make_region(10.0, 4.0, 0.2)];
    let paint = PaintRegionLayerView::new(0);
    let mut output = PerimeterOutputBuilder::new();

    module
        .run_perimeters(0, &regions, &paint, &mut output, &config)
        .unwrap();

    let bridge_areas = vec![square_polygon(-5.0, -5.0, 4.0)];
    assert!(
        !output.wall_loops().is_empty(),
        "expected at least one wall loop to be emitted"
    );

    let mut checked_any_outer_inner = false;
    let mut found_inside_vertex = false;
    for wall in output.wall_loops() {
        for (j, flag) in wall.feature_flags.iter().enumerate() {
            let pt = &wall.path.points[j];
            let units_pt = Point2 {
                x: mm_to_units(pt.x),
                y: mm_to_units(pt.y),
            };
            let inside = point_in_any_polygon(&units_pt, &bridge_areas);

            match wall.loop_type {
                LoopType::Outer | LoopType::Inner => {
                    checked_any_outer_inner = true;
                    found_inside_vertex |= inside;
                    assert_eq!(
                        flag.is_bridge,
                        inside,
                        "wall loop_type={:?} perimeter_index={} vertex {} at ({}, {}) mm: \
                         expected is_bridge == {} (point-in-bridge-area == {}), got {}",
                        wall.loop_type,
                        wall.perimeter_index,
                        j,
                        pt.x,
                        pt.y,
                        inside,
                        inside,
                        flag.is_bridge
                    );
                }
                _ => {
                    assert!(
                        !flag.is_bridge,
                        "ThinWall/GapFill/NonPlanarShell walls must never set is_bridge \
                         (loop_type={:?}, vertex {})",
                        wall.loop_type, j
                    );
                }
            }
        }
    }

    assert!(
        checked_any_outer_inner,
        "expected at least one Outer or Inner wall loop to verify is_bridge against"
    );
    // Anti-vacuity (D-166): the flag-equals-containment comparison above is
    // vacuously green when no vertex falls inside the bridge area — which is
    // exactly how this test kept passing while its sibling
    // bridge_flow_factor_tdd died on its own guard.
    assert!(
        found_inside_vertex,
        "expected at least one wall vertex INSIDE the bridge area \
         (fixture must produce bridge vertices, or the positive branch is never tested)"
    );
}
