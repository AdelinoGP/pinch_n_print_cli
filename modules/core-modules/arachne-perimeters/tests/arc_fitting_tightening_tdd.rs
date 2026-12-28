//! Packet `orca-feature-gaps_30_quality-precision-emitter`: canonical
//! `PerimeterGenerator::process_arachne` computes
//! `surface_simplify_resolution = (enable_arc_fitting && !has_fuzzy_skin) ?
//! 0.2 * m_scaled_resolution : m_scaled_resolution`.
//!
//! The tightening is measured through emitted wall geometry (point count),
//! never a private constant: a wavy contour simplified at 0.05 mm collapses
//! its 0.03 mm waves before Arachne runs, while the 0.2 × tightened outline
//! keeps them.

use arachne_perimeters::ArachnePerimeters;
use slicer_ir::{ConfigView, ExPolygon, Point2, Polygon};
use slicer_sdk::builders::PerimeterOutputBuilder;
use slicer_sdk::contour_resolution::{tolerance_units, RESOLUTION_FLOOR_MM};
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};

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

fn base_config(resolution: f64, enable_arc_fitting: bool) -> ConfigView {
    ConfigViewBuilder::new()
        .float("resolution", resolution)
        .bool("enable_arc_fitting", enable_arc_fitting)
        .float("layer_height", 0.2)
        .float("nozzle_diameter", 0.4)
        .float("line_width", 0.45)
        .float("outer_wall_line_width", 0.4)
        .float("inner_wall_line_width", 0.4)
        .float("bridge_line_width", 0.0)
        .float("initial_layer_line_width", 0.0)
        .int("wall_loops", 1)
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
        .float("overhang_reverse_threshold", 0.0)
        .float("bridge_flow", 1.0)
        .bool("thick_bridges", false)
        .float("seam_candidate_angle_threshold_deg", 30.0)
        .float("min_width_top_surface", 0.0)
        // Disable Arachne's own wall-toolpath simplification so the emitted
        // wall point count reflects the input outline's `resolution`
        // simplification (the gate under test) instead of Arachne's default
        // 0.05 mm / 0.005 mm toolpath tolerances.
        .float("wall_maximum_resolution", 0.0001)
        .float("wall_maximum_deviation", 0.0001)
        .build()
}

fn wall_vertex_count(resolution: f64, enable_arc_fitting: bool, amplitude_mm: f32) -> usize {
    let config = base_config(resolution, enable_arc_fitting);
    let module = ArachnePerimeters::from_config(&config).expect("config must construct module");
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
    output
        .wall_loops()
        .iter()
        .map(|wall| wall.path.points.len())
        .sum()
}

/// AC-4 (arachne half): at `resolution = 0.05`, arc fitting tightens the
/// simplification tolerance to 0.01 mm, preserving the 0.03 mm waves that the
/// 0.05 mm convention drops.
#[test]
fn arc_fitting_tightens_resolution_by_five_times() {
    let off = wall_vertex_count(0.05, false, 0.03);
    let on = wall_vertex_count(0.05, true, 0.03);
    assert!(off > 0 && on > 0, "both runs must emit wall geometry");
    assert!(
        on > off,
        "enable_arc_fitting must tighten 0.05 mm resolution to 0.01 mm: \
         arc_on={on} wall vertices must exceed arc_off={off}"
    );
}

/// AC-4 floor (arachne half): `0.2 * 0.002 = 0.0004` mm clamps to the
/// canonical `RESOLUTION_FLOOR_MM = 0.001` clamp (10 units).
///
/// The geometric floor equivalence is pinned white-box by the unit test
/// `effective_resolution_units_tightens_and_clamps_to_floor`
/// (`modules/core-modules/arachne-perimeters/src/lib.rs`): Arachne's wall
/// geometry cannot resolve a sub-10-unit amplitude wiggle, so this integration
/// half asserts the shared `tolerance_units` arithmetic and that the module
/// still emits a non-empty wall path at the floor.
#[test]
fn arc_fitting_tightening_clamps_to_resolution_floor() {
    let tightened_mm = 0.2 * 0.002_f32;
    assert!(
        tightened_mm < RESOLUTION_FLOOR_MM,
        "0.2 * 0.002 mm = {tightened_mm} must fall below the 0.001 mm floor"
    );
    assert!(
        (tolerance_units(tightened_mm) - 10.0).abs() < 1e-6,
        "0.2 * 0.002 mm must clamp to the 0.001 mm floor (10 units), got {}",
        tolerance_units(tightened_mm)
    );
    assert!(
        (tolerance_units(0.002) - 20.0).abs() < 1e-6,
        "arc-off 0.002 mm must remain 20 units, got {}",
        tolerance_units(0.002)
    );
    let at_floor = wall_vertex_count(0.002, true, 0.03);
    assert!(
        at_floor > 0,
        "arc-on at the 0.002 mm floor must still emit wall geometry"
    );
}
