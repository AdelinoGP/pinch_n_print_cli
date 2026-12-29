//! Steep-overhang wall reversal acceptance tests for `arachne-perimeters`
//! (packet orca-feature-gaps_55).

use arachne_perimeters::ArachnePerimeters;
use slicer_ir::{ConfigView, ExPolygon, LoopType, Point2, Point3WithWidth, Polygon, WallLoop};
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
        .float("inner_wall_line_width", 0.4)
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

fn square(cx: f32, cy: f32, side: f32) -> ExPolygon {
    square_polygon(cx, cy, side)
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

fn annulus(outer_side: f32, hole_side: f32) -> ExPolygon {
    let oh = outer_side / 2.0;
    let hh = hole_side / 2.0;
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(-oh, -oh),
                Point2::from_mm(oh, -oh),
                Point2::from_mm(oh, oh),
                Point2::from_mm(-oh, oh),
            ],
        },
        holes: vec![Polygon {
            points: vec![
                Point2::from_mm(-hh, -hh),
                Point2::from_mm(-hh, hh),
                Point2::from_mm(hh, hh),
                Point2::from_mm(hh, -hh),
            ],
        }],
    }
}

/// Square 10 mm region with a previous-boundary square of `prev_side` mm and
/// an overhang area so `has_overhang` is true.
fn square_region(prev_side: Option<f32>, with_overhang: bool) -> SliceRegionView {
    let mut builder = SliceRegionViewBuilder::new()
        .object_id("obj-1")
        .region_id(1)
        .z(0.2)
        .add_polygon(square(0.0, 0.0, 10.0));
    if let Some(prev_side) = prev_side {
        builder = builder.previous_layer_boundary(vec![square(0.0, 0.0, prev_side)]);
    }
    if with_overhang {
        builder = builder.overhang_areas(vec![square(0.0, 0.0, 10.0)]);
    }
    builder.build()
}

fn annulus_region() -> SliceRegionView {
    SliceRegionViewBuilder::new()
        .object_id("obj-1")
        .region_id(1)
        .z(0.2)
        .add_polygon(annulus(10.0, 4.0))
        .build()
}

fn run_walls(config: &ConfigView, regions: &[SliceRegionView], layer_index: u32) -> Vec<WallLoop> {
    let module = ArachnePerimeters::from_config(config).unwrap();
    let paint = PaintRegionLayerView::new(layer_index);
    let mut output = PerimeterOutputBuilder::new();
    module
        .run_perimeters(layer_index, regions, &paint, &mut output, config)
        .unwrap();
    output.wall_loops().to_vec()
}

fn signed_area_mm2(points: &[Point3WithWidth]) -> f64 {
    let mut acc = 0.0f64;
    for i in 0..points.len() {
        let p = &points[i];
        let q = &points[(i + 1) % points.len()];
        acc += f64::from(p.x) * f64::from(q.y) - f64::from(q.x) * f64::from(p.y);
    }
    acc / 2.0
}

fn is_reversed(before: &[Point3WithWidth], after: &[Point3WithWidth]) -> bool {
    let mut expected = before.to_vec();
    expected.reverse();
    expected == after
}

fn assert_reversed_wall(before: &WallLoop, after: &WallLoop, label: &str) {
    let mut expected = before.path.points.clone();
    expected.reverse();
    assert_eq!(
        after.path.points, expected,
        "{label}: expected wall points reversed"
    );
}

fn outer_wall(walls: &[WallLoop]) -> &WallLoop {
    walls
        .iter()
        .find(|w| w.perimeter_index == 0 && w.loop_type == LoopType::Outer)
        .expect("outer wall")
}

fn first_point_x(wall: &WallLoop) -> f32 {
    wall.path.points[0].x
}

fn mean_y(wall: &WallLoop) -> f32 {
    wall.path.points.iter().map(|p| p.y).sum::<f32>() / wall.path.points.len() as f32
}

#[test]
fn fifty_percent_reverses_steep_loops_on_odd_layers() {
    let regions = vec![square_region(Some(9.0), true)];
    let off = run_walls(
        &config()
            .bool("overhang_reverse", false)
            .float_or_percent("overhang_reverse_threshold", 50.0, true)
            .build(),
        &regions,
        1,
    );
    let on = run_walls(
        &config()
            .bool("overhang_reverse", true)
            .float_or_percent("overhang_reverse_threshold", 50.0, true)
            .build(),
        &regions,
        1,
    );
    assert_eq!(off.len(), on.len());
    assert!(
        signed_area_mm2(&outer_wall(&off).path.points)
            * signed_area_mm2(&outer_wall(&on).path.points)
            < 0.0,
        "outer wall winding must flip on the odd layer"
    );
    assert_reversed_wall(outer_wall(&off), outer_wall(&on), "odd layer outer wall");

    // Even layer: no reversal.
    let even_off = run_walls(
        &config().bool("overhang_reverse", false).build(),
        &regions,
        0,
    );
    let even_on = run_walls(
        &config().bool("overhang_reverse", true).build(),
        &regions,
        0,
    );
    assert_eq!(even_off.len(), even_on.len());
    for (before, after) in even_off.iter().zip(even_on.iter()) {
        assert_eq!(before.path.points, after.path.points);
    }
}

#[test]
fn zero_threshold_reverses_every_class_and_respects_raft() {
    let regions = vec![annulus_region()];
    let zero_cfg = config().bool("overhang_reverse", true).float_or_percent(
        "overhang_reverse_threshold",
        0.0,
        false,
    );
    let off_cfg = config().bool("overhang_reverse", false).float_or_percent(
        "overhang_reverse_threshold",
        0.0,
        false,
    );
    let off = run_walls(&off_cfg.build(), &regions, 1);
    let on = run_walls(&zero_cfg.build(), &regions, 1);
    assert_eq!(off.len(), on.len());
    let off_signs: Vec<bool> = off
        .iter()
        .map(|w| signed_area_mm2(&w.path.points) > 0.0)
        .collect();
    assert!(
        off_signs.iter().any(|&positive| positive) && off_signs.iter().any(|&positive| !positive),
        "annulus must emit both contour and hole loops"
    );
    for (before, after) in off.iter().zip(on.iter()) {
        assert_reversed_wall(before, after, "zero threshold every class");
    }

    // With a raft of 1 layer, layer 1 is still raft: not reversed.
    let raft_cfg = |reverse: bool| {
        config()
            .int("support_raft_layers", 1)
            .bool("overhang_reverse", reverse)
            .float_or_percent("overhang_reverse_threshold", 0.0, false)
            .build()
    };
    let raft_off = run_walls(&raft_cfg(false), &regions, 1);
    let raft_on = run_walls(&raft_cfg(true), &regions, 1);
    assert_eq!(raft_off.len(), raft_on.len());
    for (before, after) in raft_off.iter().zip(raft_on.iter()) {
        assert_eq!(before.path.points, after.path.points);
    }
    // Layer 3 is odd and above the raft: reversed.
    let above_off = run_walls(&raft_cfg(false), &regions, 3);
    let above_on = run_walls(&raft_cfg(true), &regions, 3);
    assert_eq!(above_off.len(), above_on.len());
    for (before, after) in above_off.iter().zip(above_on.iter()) {
        assert_reversed_wall(before, after, "layer 3 above raft");
    }
}

#[test]
fn literal_threshold_above_half_width() {
    let literal = |reverse: bool| {
        config()
            .bool("overhang_reverse", reverse)
            .float_or_percent("overhang_reverse_threshold", 1.0, false)
            .build()
    };
    // Outer wall centerline sits 0.225 mm inside the 10 mm model boundary.
    // Previous-boundary half-widths place it 0.5, 1.0 and 0.1 mm beyond the
    // previous edge respectively.
    let check = |prev_side: f32, expect_reversed: bool, label: &str| {
        let regions = vec![square_region(Some(prev_side), true)];
        let off = run_walls(&literal(false), &regions, 1);
        let on = run_walls(&literal(true), &regions, 1);
        assert_eq!(off.len(), on.len());
        let reversed = is_reversed(&outer_wall(&off).path.points, &outer_wall(&on).path.points);
        assert_eq!(
            reversed, expect_reversed,
            "{label}: expected reversed={expect_reversed}, got {reversed}"
        );
    };
    // 0.5 mm excursion: threshold arm (offset 0.775) does not fire, but
    // arachne's second arm (0.5 > 0.5 * 0.4) does.
    check(8.55, true, "0.5 mm excursion (second arm)");
    check(7.55, true, "1.0 mm excursion (threshold arm)");
    // 0.1 mm excursion fires neither arm.
    check(9.35, false, "0.1 mm excursion control");
}

#[test]
fn internal_only_supported_portion() {
    let internal_cfg = |threshold: f64, literal: bool| {
        config()
            .bool("overhang_reverse", true)
            .bool("overhang_reverse_internal_only", true)
            .float_or_percent("overhang_reverse_threshold", threshold, !literal)
            .build()
    };
    let off_cfg = |threshold: f64, literal: bool| {
        config()
            .bool("overhang_reverse", false)
            .bool("overhang_reverse_internal_only", true)
            .float_or_percent("overhang_reverse_threshold", threshold, !literal)
            .build()
    };

    // Partially supported steep outer loop: prev square 9.2 mm (half 4.6);
    // the outer wall sits at 4.775 (leaves the raw footprint) but lies inside
    // the 0.2 mm-grown footprint (4.8), so it has a supported portion.
    let regions = vec![square_region(Some(9.2), true)];
    let off = run_walls(&off_cfg(50.0, false), &regions, 1);
    let on = run_walls(&internal_cfg(50.0, false), &regions, 1);
    assert_eq!(
        outer_wall(&off).path.points,
        outer_wall(&on).path.points,
        "partially supported outer loop must not reverse"
    );

    // Steep inner loop: a horizontal band support crosses the outer loop
    // (supported portion) while inner loops leave the raw footprint; inner
    // loops are not outer, so they still reverse.
    let band_region = SliceRegionViewBuilder::new()
        .object_id("obj-1")
        .region_id(1)
        .z(0.2)
        .add_polygon(square(0.0, 0.0, 10.0))
        .overhang_areas(vec![square(0.0, 0.0, 10.0)])
        .previous_layer_boundary(vec![rect(-4.9, -0.1, 5.1, 0.1)])
        .build();
    let regions = vec![band_region];
    let off = run_walls(&off_cfg(50.0, false), &regions, 1);
    let on = run_walls(&internal_cfg(50.0, false), &regions, 1);
    assert_eq!(off.len(), on.len());
    assert_eq!(
        outer_wall(&off).path.points,
        outer_wall(&on).path.points,
        "supported outer loop skipped with internal_only"
    );
    let off_inner: Vec<_> = off.iter().filter(|wall| wall.perimeter_index > 0).collect();
    let on_inner: Vec<_> = on.iter().filter(|wall| wall.perimeter_index > 0).collect();
    assert_eq!(
        off_inner.len(),
        on_inner.len(),
        "reversal must not change the split inner piece count"
    );
    assert!(!off_inner.is_empty(), "fixture must emit inner loops");
    for (before, after) in off_inner.iter().zip(on_inner.iter().rev()) {
        let mut expected = before.path.points.clone();
        expected.reverse();
        assert_eq!(
            after.path.points, expected,
            "steep inner loop: split piece must follow the reversed loop direction"
        );
    }

    // Fully unsupported outer loop: prev central square 2 mm; outer reverses.
    let regions = vec![square_region(Some(2.0), true)];
    let off = run_walls(&off_cfg(50.0, false), &regions, 1);
    let on = run_walls(&internal_cfg(50.0, false), &regions, 1);
    assert_reversed_wall(
        outer_wall(&off),
        outer_wall(&on),
        "fully unsupported outer loop reverses with internal_only",
    );

    // Region with no overhang area at threshold=0: outer loop not reversed.
    let no_overhang = square_region(None, false);
    let regions = vec![no_overhang];
    let off = run_walls(&off_cfg(0.0, true), &regions, 1);
    let on = run_walls(&internal_cfg(0.0, true), &regions, 1);
    assert_eq!(
        outer_wall(&off).path.points,
        outer_wall(&on).path.points,
        "no-overhang outer loop not reversed under internal_only at threshold=0"
    );
}

#[test]
fn no_detect_arm() {
    let regions = vec![annulus_region()];
    let cfg = |reverse: bool, detect: bool, internal_only: bool, raft: i64| {
        config()
            .int("support_raft_layers", raft)
            .bool("detect_overhang_wall", detect)
            .bool("overhang_reverse", reverse)
            .bool("overhang_reverse_internal_only", internal_only)
            .build()
    };
    let off = run_walls(&cfg(false, false, false, 0), &regions, 1);
    let on = run_walls(&cfg(true, false, false, 0), &regions, 1);
    assert_eq!(off.len(), on.len());
    for (before, after) in off.iter().zip(on.iter()) {
        assert_reversed_wall(before, after, "no-detect odd layer both classes");
    }

    // Even layer never reverses.
    let even_off = run_walls(&cfg(false, false, false, 0), &regions, 0);
    let even_on = run_walls(&cfg(true, false, false, 0), &regions, 0);
    for (before, after) in even_off.iter().zip(even_on.iter()) {
        assert_eq!(before.path.points, after.path.points);
    }

    // Raft layer (layer 1 with raft 1) never reverses.
    let raft_off = run_walls(&cfg(false, false, false, 1), &regions, 1);
    let raft_on = run_walls(&cfg(true, false, false, 1), &regions, 1);
    for (before, after) in raft_off.iter().zip(raft_on.iter()) {
        assert_eq!(before.path.points, after.path.points);
    }

    // internal_only skips outer loops (perimeter_index == 0) and reverses inner.
    let internal_off = run_walls(&cfg(false, false, true, 0), &regions, 1);
    let internal_on = run_walls(&cfg(true, false, true, 0), &regions, 1);
    assert_eq!(internal_off.len(), internal_on.len());
    let mut saw_outer = false;
    let mut saw_inner = false;
    for (before, after) in internal_off.iter().zip(internal_on.iter()) {
        if before.perimeter_index == 0 {
            assert_eq!(before.path.points, after.path.points);
            saw_outer = true;
        } else {
            assert_reversed_wall(before, after, "no-detect inner loop");
            saw_inner = true;
        }
    }
    assert!(saw_outer && saw_inner);
}

#[test]
fn overhang_second_arm() {
    let literal = |reverse: bool| {
        config()
            .bool("overhang_reverse", reverse)
            .float_or_percent("overhang_reverse_threshold", 1.0, false)
            .build()
    };
    // Outer wall centerline 0.5 mm beyond previous edge. Threshold offset is
    // 1.0 - 0.225 = 0.775, so the threshold arm alone would not fire; the
    // second arm fires because 0.5 > 0.5 * nozzle (0.2).
    let regions = vec![square_region(Some(8.55), true)];
    let off = run_walls(&literal(false), &regions, 1);
    let on = run_walls(&literal(true), &regions, 1);
    assert_reversed_wall(
        outer_wall(&off),
        outer_wall(&on),
        "arachne second arm reverses 0.5 mm excursion",
    );

    // Control at 0.1 mm fires neither arm.
    let control = vec![square_region(Some(9.35), true)];
    let off = run_walls(&literal(false), &control, 1);
    let on = run_walls(&literal(true), &control, 1);
    assert_eq!(
        outer_wall(&off).path.points,
        outer_wall(&on).path.points,
        "0.1 mm excursion stays un-reversed"
    );
}

#[test]
fn flags_are_per_island() {
    let cantilever = square(5.0, 5.0, 10.0);
    let block = square(25.0, 5.0, 10.0);
    let region = SliceRegionViewBuilder::new()
        .object_id("obj-1")
        .region_id(1)
        .z(0.2)
        .add_polygon(cantilever)
        .add_polygon(block)
        .overhang_areas(vec![square(5.0, 5.0, 10.0)])
        .previous_layer_boundary(vec![square(25.0, 5.0, 12.0)])
        .build();
    let regions = vec![region];
    let off = run_walls(
        &config().bool("overhang_reverse", false).build(),
        &regions,
        1,
    );
    let on = run_walls(
        &config().bool("overhang_reverse", true).build(),
        &regions,
        1,
    );
    assert_eq!(off.len(), on.len());
    let mut saw_cantilever = false;
    let mut saw_block = false;
    for (before, after) in off.iter().zip(on.iter()) {
        if first_point_x(before) < 15.0 {
            assert_reversed_wall(before, after, "steep cantilever island");
            saw_cantilever = true;
        } else {
            assert_eq!(
                before.path.points, after.path.points,
                "supported block island must not reverse"
            );
            saw_block = true;
        }
    }
    assert!(saw_cantilever && saw_block);
}

fn ring_with_tab() -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(0.0, 0.0),
                Point2::from_mm(10.0, 0.0),
                Point2::from_mm(10.0, 4.7),
                Point2::from_mm(14.0, 4.7),
                Point2::from_mm(14.0, 5.3),
                Point2::from_mm(10.0, 5.3),
                Point2::from_mm(10.0, 10.0),
                Point2::from_mm(0.0, 10.0),
            ],
        },
        holes: vec![Polygon {
            points: vec![
                Point2::from_mm(3.0, 3.0),
                Point2::from_mm(3.0, 7.0),
                Point2::from_mm(7.0, 7.0),
                Point2::from_mm(7.0, 3.0),
            ],
        }],
    }
}

#[test]
fn open_line_marks_the_hole_class() {
    let region = SliceRegionViewBuilder::new()
        .object_id("obj-1")
        .region_id(1)
        .z(0.2)
        .add_polygon(ring_with_tab())
        .overhang_areas(vec![rect(10.0, 4.7, 14.0, 5.3)])
        .previous_layer_boundary(vec![rect(0.0, 0.0, 10.0, 10.0)])
        .build();
    let regions = vec![region];
    let off = run_walls(
        &config().bool("overhang_reverse", false).build(),
        &regions,
        1,
    );
    let on = run_walls(
        &config().bool("overhang_reverse", true).build(),
        &regions,
        1,
    );
    assert_eq!(off.len(), on.len());

    let mut saw_open = false;
    let mut saw_hole_reversed = false;
    let mut saw_outer_unchanged = false;
    for (before, after) in off.iter().zip(on.iter()) {
        if !before.path.is_closed() {
            assert_eq!(
                before.path.points, after.path.points,
                "open line keeps its point order"
            );
            saw_open = true;
            continue;
        }
        let all_in_hole_neighborhood = before
            .path
            .points
            .iter()
            .all(|p| p.x > 1.5 && p.x < 8.5 && p.y > 1.5 && p.y < 8.5);
        if all_in_hole_neighborhood {
            assert_reversed_wall(before, after, "closed hole loop");
            saw_hole_reversed = true;
        } else {
            assert_eq!(
                before.path.points, after.path.points,
                "supported contour loop stays unreversed"
            );
            saw_outer_unchanged = true;
        }
    }
    assert!(saw_open, "fixture must emit an open arachne line");
    assert!(saw_hole_reversed, "fixture must emit a closed hole loop");
    assert!(
        saw_outer_unchanged,
        "fixture must emit a supported outer loop"
    );
}

#[test]
fn one_wall_top_shares_island_flags() {
    let region = SliceRegionViewBuilder::new()
        .object_id("obj-1")
        .region_id(1)
        .z(0.2)
        .add_polygon(square(0.0, 0.0, 10.0))
        .top_shell_index(Some(1))
        .top_solid_fill(vec![rect(-4.0, 0.0, 4.0, 4.0)])
        .overhang_areas(vec![square(0.0, 0.0, 10.0)])
        .previous_layer_boundary(vec![rect(-4.5, -0.5, 4.5, 4.5)])
        .build();
    let regions = vec![region];
    let cfg = |reverse: bool| {
        config()
            .bool("only_one_wall_top", true)
            .bool("overhang_reverse", reverse)
            .build()
    };
    let off = run_walls(&cfg(false), &regions, 1);
    let on = run_walls(&cfg(true), &regions, 1);
    assert_eq!(off.len(), on.len());
    let mut saw_top = false;
    let mut saw_second_inner = false;
    for (before, after) in off.iter().zip(on.iter()) {
        let top_wall = mean_y(before) > 0.0;
        if top_wall {
            assert_reversed_wall(before, after, "steep top wall shares island flag");
            saw_top = true;
        } else if before.perimeter_index >= 1 && before.path.is_closed() {
            assert_reversed_wall(before, after, "second-pass inner wall");
            saw_second_inner = true;
        }
    }
    assert!(saw_top, "expected a top-subarea wall (mean y > 0)");
    assert!(saw_second_inner, "expected second-pass inner walls");
}

#[test]
fn feature_off_is_inert() {
    let regions = vec![square_region(Some(8.0), true)];
    let baseline = run_walls(&config().build(), &regions, 1);
    let variants = [
        config()
            .float_or_percent("overhang_reverse_threshold", 0.0, false)
            .build(),
        config().bool("detect_overhang_wall", false).build(),
        config()
            .bool("overhang_reverse_internal_only", true)
            .build(),
        config()
            .bool("detect_overhang_wall", false)
            .bool("overhang_reverse_internal_only", true)
            .float_or_percent("overhang_reverse_threshold", 150.0, true)
            .build(),
    ];
    for variant in variants {
        let walls = run_walls(&variant, &regions, 1);
        assert_eq!(baseline.len(), walls.len());
        for (base, got) in baseline.iter().zip(walls.iter()) {
            let base_positions: Vec<_> = base.path.points.iter().map(|p| (p.x, p.y, p.z)).collect();
            let got_positions: Vec<_> = got.path.points.iter().map(|p| (p.x, p.y, p.z)).collect();
            assert_eq!(
                base_positions, got_positions,
                "with overhang_reverse=false, other keys must not change point order"
            );
        }
    }
}

#[test]
fn even_raft_and_supported_layers_never_reverse() {
    let regions = vec![square_region(Some(8.0), true)];
    let on = config().bool("overhang_reverse", true).build();
    let off = config().bool("overhang_reverse", false).build();
    let base = run_walls(&off, &regions, 2);
    for layer in [2u32, 4u32] {
        let walls = run_walls(&on, &regions, layer);
        for (before, after) in base.iter().zip(walls.iter()) {
            assert_eq!(before.path.points, after.path.points);
        }
    }
    // No-detect arm also never reverses on even layers.
    let on_no_detect = config()
        .bool("overhang_reverse", true)
        .bool("detect_overhang_wall", false)
        .build();
    let walls = run_walls(&on_no_detect, &regions, 2);
    for (before, after) in base.iter().zip(walls.iter()) {
        let before_positions: Vec<_> = before.path.points.iter().map(|p| (p.x, p.y, p.z)).collect();
        let after_positions: Vec<_> = after.path.points.iter().map(|p| (p.x, p.y, p.z)).collect();
        assert_eq!(before_positions, after_positions);
    }

    // Raft layer never reverses (odd layer 1 with raft 1).
    let raft_on = config()
        .int("support_raft_layers", 1)
        .bool("overhang_reverse", true)
        .build();
    let raft_off = config()
        .int("support_raft_layers", 1)
        .bool("overhang_reverse", false)
        .build();
    let raft_base = run_walls(&raft_off, &regions, 1);
    let raft_walls = run_walls(&raft_on, &regions, 1);
    for (before, after) in raft_base.iter().zip(raft_walls.iter()) {
        assert_eq!(before.path.points, after.path.points);
    }

    // Region with no overhang area never reverses at threshold > 0, even
    // though its outer wall leaves the previous footprint.
    let supported = vec![square_region(Some(6.0), false)];
    let supported_off = run_walls(&off, &supported, 1);
    let supported_on = run_walls(&on, &supported, 1);
    for (before, after) in supported_off.iter().zip(supported_on.iter()) {
        assert_eq!(before.path.points, after.path.points);
    }
}
