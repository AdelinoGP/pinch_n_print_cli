//! Canonical overhang-wall geometric split acceptance tests for
//! `arachne-perimeters` (issue 189).
//!
//! Expected values are derived from canonical `PerimeterGenerator.cpp`
//! (`traverse_extrusions`), `LayerRegion::bridging_flow`,
//! `VariableWidth.cpp::thick_polyline_to_multi_path`, and `Flow.cpp`.

#![allow(missing_docs)]

use arachne_perimeters::ArachnePerimeters;
use slicer_ir::{ConfigView, ExPolygon, ExtrusionRole, LoopType, Point2, Polygon, WallLoop};
use slicer_sdk::builders::PerimeterOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;

fn config() -> ConfigViewBuilder {
    ConfigViewBuilder::new()
        .int("wall_loops", 2)
        .float("layer_height", 0.2)
        .float("nozzle_diameter", 0.4)
        .float("line_width", 0.45)
        .float("resolution", 0.01)
        .float("bridge_line_width", 0.0)
        .float("initial_layer_line_width", 0.0)
        .float("inner_wall_line_width", 0.45)
        .float("outer_wall_line_width", 0.45)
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
        .float("min_width_top_surface", 0.0)
        .float("bridge_flow", 1.0)
        .bool("thick_bridges", false)
        .float("seam_candidate_angle_threshold_deg", 30.0)
}

fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(x0, y0),
                Point2::from_mm(x1, y0),
                Point2::from_mm(x1, y1),
                Point2::from_mm(x0, y1),
            ],
        },
        holes: Vec::new(),
    }
}

fn stepped_region(with_overhang_area: bool) -> SliceRegionView {
    let mut builder = SliceRegionViewBuilder::new()
        .object_id("obj-1")
        .region_id(1)
        .z(0.4)
        .add_polygon(rect(0.0, 2.0, 16.0, 8.0))
        .previous_layer_boundary(vec![rect(0.0, 2.0, 10.0, 8.0)]);
    if with_overhang_area {
        builder = builder.overhang_areas(vec![rect(10.0, 2.0, 16.0, 8.0)]);
    }
    builder.build()
}

fn run_walls(config: &ConfigView, layer_index: u32, region: &SliceRegionView) -> Vec<WallLoop> {
    let module = ArachnePerimeters::from_config(config).expect("valid config");
    let mut output = PerimeterOutputBuilder::new();
    module
        .run_perimeters(
            layer_index,
            std::slice::from_ref(region),
            &PaintRegionLayerView::new(layer_index),
            &mut output,
            config,
        )
        .expect("run_perimeters");
    output
        .wall_loops()
        .iter()
        .filter(|wall| matches!(wall.loop_type, LoopType::Outer | LoopType::Inner))
        .cloned()
        .collect()
}

#[test]
fn arachne_split_emits_overhang_role_and_canonical_flow() {
    let cfg = config().build();
    let region = stepped_region(true);
    let walls = run_walls(&cfg, 1, &region);

    let overhang: Vec<&WallLoop> = walls
        .iter()
        .filter(|wall| wall.path.role == ExtrusionRole::OverhangPerimeter)
        .collect();
    let supported_outer: Vec<&WallLoop> = walls
        .iter()
        .filter(|wall| wall.path.role == ExtrusionRole::OuterWall)
        .collect();
    assert!(
        !overhang.is_empty(),
        "stepped cantilever must emit OverhangPerimeter walls"
    );
    assert!(
        !supported_outer.is_empty(),
        "supported outer wall spans must remain OuterWall"
    );

    let height = 0.2_f64;
    let c = 1.0 - std::f64::consts::FRAC_PI_4;
    let mut saw_outer_overhang = false;
    for wall in &overhang {
        if wall.perimeter_index == 0 {
            saw_outer_overhang = true;
        }
        assert_eq!(
            wall.path.points.len(),
            wall.width_profile.widths.len(),
            "width profile must stay parallel with points"
        );
        assert_eq!(
            wall.path.points.len(),
            wall.feature_flags.len(),
            "feature flags must stay parallel with points"
        );
        for point in &wall.path.points {
            // Canonical arachne non-thick overhang keeps the per-vertex width
            // (`overhang_flow.with_width(flow_to_width(spacing, flow.height))`)
            // and the area is height*(width - height*(1 - PI/4)).
            let width = f64::from(point.width);
            let area = height * (width - height * c);
            let expected_factor = (area / (width * height)) as f32;
            assert!(
                (point.flow_factor - expected_factor).abs() < 1e-4,
                "overhang flow factor must match canonical area/(width*height) = {expected_factor}, got {} for width {}",
                point.flow_factor,
                point.width
            );
            assert!(
                point.x >= 10.2 - 0.01,
                "overhang point must lie outside the half-nozzle-grown lower footprint, got x={}",
                point.x
            );
        }
    }
    assert!(
        saw_outer_overhang,
        "the unsupported outer wall span must be labeled OverhangPerimeter"
    );

    for wall in &supported_outer {
        for point in &wall.path.points {
            assert!(
                (point.flow_factor - 1.0).abs() < 1e-5,
                "supported outer wall must keep wall flow, got {}",
                point.flow_factor
            );
        }
    }
}

#[test]
fn arachne_split_respects_detect_gate_raft_gate_and_sparse_boundary() {
    let region = stepped_region(true);

    let cfg_off = config().bool("detect_overhang_wall", false).build();
    let walls = run_walls(&cfg_off, 1, &region);
    assert!(
        walls
            .iter()
            .all(|wall| wall.path.role != ExtrusionRole::OverhangPerimeter),
        "detect_overhang_wall=false must not emit OverhangPerimeter walls"
    );

    let cfg_raft = config().int("support_raft_layers", 1).build();
    let walls = run_walls(&cfg_raft, 1, &region);
    assert!(
        walls
            .iter()
            .all(|wall| wall.path.role != ExtrusionRole::OverhangPerimeter),
        "layer_index == raft_layers must not split"
    );

    let supported_only = stepped_region(false);
    let cfg = config().build();
    let walls = run_walls(&cfg, 1, &supported_only);
    assert!(
        walls
            .iter()
            .all(|wall| wall.path.role != ExtrusionRole::OverhangPerimeter),
        "a region with an empty overhang_areas set must not split"
    );
}

#[test]
fn arachne_split_composes_with_overhang_reversal() {
    let region = stepped_region(true);
    let off_cfg = config().bool("overhang_reverse", false).build();
    let on_cfg = config().bool("overhang_reverse", true).build();
    let off = run_walls(&off_cfg, 1, &region);
    let on = run_walls(&on_cfg, 1, &region);

    for perimeter_index in [0u32, 1u32] {
        let off_band: Vec<&WallLoop> = off
            .iter()
            .filter(|wall| wall.perimeter_index == perimeter_index)
            .collect();
        let on_band: Vec<&WallLoop> = on
            .iter()
            .filter(|wall| wall.perimeter_index == perimeter_index)
            .collect();
        assert!(
            !off_band.is_empty(),
            "fixture must emit perimeter_index {perimeter_index}"
        );
        assert_eq!(
            off_band.len(),
            on_band.len(),
            "reversal must not change the split piece count for band {perimeter_index}"
        );
        for (off_wall, on_wall) in off_band.iter().zip(on_band.iter().rev()) {
            let mut expected = off_wall.path.points.clone();
            expected.reverse();
            assert_eq!(
                on_wall.path.points, expected,
                "reversed split piece must follow the reversed loop direction (band {perimeter_index})"
            );
            assert_eq!(
                on_wall.path.role, off_wall.path.role,
                "reversal must preserve each split piece role"
            );
        }
    }
}

#[test]
fn arachne_thick_bridges_override_overhang_width_with_thread_diameter() {
    let cfg = config().bool("thick_bridges", true).build();
    let region = stepped_region(true);
    let walls = run_walls(&cfg, 1, &region);
    let height = 0.2_f64;
    let mut checked = false;
    for wall in walls
        .iter()
        .filter(|wall| wall.path.role == ExtrusionRole::OverhangPerimeter)
    {
        for point in &wall.path.points {
            assert!(
                (point.width - 0.4).abs() < 1e-5,
                "thick bridge overhang width must be the 0.4 mm thread diameter, got {}",
                point.width
            );
            let area = std::f64::consts::PI * 0.4 * 0.4 / 4.0;
            assert!(
                (point.flow_factor as f64 * f64::from(point.width) * height - area).abs() < 1e-4,
                "thick bridge overhang flow must reproduce the round thread area {area}"
            );
            checked = true;
        }
    }
    assert!(checked, "fixture must emit overhang points");
}
