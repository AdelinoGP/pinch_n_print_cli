//! Steep-overhang wall reversal acceptance tests for `classic-perimeters`
//! (packet orca-feature-gaps_55): AC-3, AC-4, AC-5, AC-7, AC-8, AC-10, N1, N2.

use classic_perimeters::ClassicPerimeters;
use slicer_ir::{ConfigView, ExPolygon, LoopType, Point2, Point3WithWidth, Polygon, WallLoop};
use slicer_sdk::builders::PerimeterOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;

fn config() -> ConfigViewBuilder {
    crate::common::classic_perimeters_baseline()
        .int("wall_loops", 2)
        .float("line_width", 0.45)
        .float("inner_wall_line_width", 0.4)
        .float("outer_wall_line_width", 0.45)
        .bool("detect_thin_wall", false)
        .float("small_perimeter_threshold", 0.0)
        .bool("detect_overhang_wall", true)
        .bool("overhang_reverse", false)
        .bool("overhang_reverse_internal_only", false)
        .float_or_percent("overhang_reverse_threshold", 50.0, true)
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
    let module = ClassicPerimeters::from_config(config).unwrap();
    let paint = PaintRegionLayerView::new(layer_index);
    let mut output = PerimeterOutputBuilder::new();
    module
        .run_perimeters(layer_index, regions, &paint, &mut output, config)
        .unwrap();
    output
        .wall_loops()
        .iter()
        .filter(|w| {
            matches!(
                w.loop_type,
                LoopType::Outer | LoopType::Inner | LoopType::Hole
            )
        })
        .cloned()
        .collect()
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

#[test]
fn classic_overhang_reverse_fifty_percent() {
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
    let off_area = signed_area_mm2(&outer_wall(&off).path.points);
    let on_area = signed_area_mm2(&outer_wall(&on).path.points);
    assert!(
        off_area * on_area < 0.0,
        "classic outer wall signed area must flip on odd layer ({off_area} -> {on_area})"
    );
    assert_reversed_wall(outer_wall(&off), outer_wall(&on), "classic odd outer");

    // Even layer must not flip.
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
    assert_eq!(
        signed_area_mm2(&outer_wall(&even_off).path.points),
        signed_area_mm2(&outer_wall(&even_on).path.points)
    );
}

#[test]
fn classic_overhang_reverse_zero_threshold() {
    let regions = vec![annulus_region()];
    let cfg = |reverse: bool, raft: i64| {
        config()
            .int("support_raft_layers", raft)
            .bool("overhang_reverse", reverse)
            .float_or_percent("overhang_reverse_threshold", 0.0, false)
            .build()
    };
    let off = run_walls(&cfg(false, 0), &regions, 1);
    let on = run_walls(&cfg(true, 0), &regions, 1);
    assert_eq!(off.len(), on.len());
    let signs: Vec<bool> = off
        .iter()
        .map(|w| signed_area_mm2(&w.path.points) > 0.0)
        .collect();
    assert!(
        signs.iter().any(|&positive| positive) && signs.iter().any(|&positive| !positive),
        "annulus must emit both contour and hole loops"
    );
    for (before, after) in off.iter().zip(on.iter()) {
        assert_reversed_wall(before, after, "zero threshold contour/hole");
    }

    // Raft layer 1 with raft_layers=1 is not reversed.
    let raft_off = run_walls(&cfg(false, 1), &regions, 1);
    let raft_on = run_walls(&cfg(true, 1), &regions, 1);
    assert_eq!(raft_off.len(), raft_on.len());
    for (before, after) in raft_off.iter().zip(raft_on.iter()) {
        assert_eq!(
            before.path.points, after.path.points,
            "raft layer must not reverse"
        );
    }
}

#[test]
fn classic_overhang_reverse_literal_threshold() {
    let literal = |reverse: bool| {
        config()
            .bool("overhang_reverse", reverse)
            .float_or_percent("overhang_reverse_threshold", 1.0, false)
            .build()
    };
    let check = |prev_side: f32, expect_reversed: bool, label: &str| {
        let regions = vec![square_region(Some(prev_side), true)];
        let off = run_walls(&literal(false), &regions, 1);
        let on = run_walls(&literal(true), &regions, 1);
        let reversed = is_reversed(&outer_wall(&off).path.points, &outer_wall(&on).path.points);
        assert_eq!(
            reversed, expect_reversed,
            "{label}: expected reversed={expect_reversed}, got {reversed}"
        );
    };
    // Classic has no second arm: 0.5 mm < offset 0.775 mm -> not steep.
    check(8.55, false, "classic 0.5 mm excursion stays un-reversed");
    check(7.55, true, "classic 1.0 mm excursion reverses");
    check(9.35, false, "classic 0.1 mm control un-reversed");
}

#[test]
fn classic_overhang_reverse_internal_only() {
    let cfg = |reverse: bool, threshold: f64, literal: bool| {
        config()
            .bool("overhang_reverse", reverse)
            .bool("overhang_reverse_internal_only", true)
            .float_or_percent("overhang_reverse_threshold", threshold, !literal)
            .build()
    };
    // Partially supported steep outer loop (prev half 4.6; outer 4.775 leaves
    // raw but is inside grown 4.8): skipped.
    let regions = vec![square_region(Some(9.2), true)];
    let off = run_walls(&cfg(false, 50.0, false), &regions, 1);
    let on = run_walls(&cfg(true, 50.0, false), &regions, 1);
    assert_eq!(
        outer_wall(&off).path.points,
        outer_wall(&on).path.points,
        "supported outer loop skipped with internal_only"
    );

    // Steep inner loops still reverse while a supported outer loop is skipped.
    let band_region = SliceRegionViewBuilder::new()
        .object_id("obj-1")
        .region_id(1)
        .z(0.2)
        .add_polygon(square(0.0, 0.0, 10.0))
        .overhang_areas(vec![square(0.0, 0.0, 10.0)])
        .previous_layer_boundary(vec![rect(-4.9, -0.1, 5.1, 0.1)])
        .build();
    let regions = vec![band_region];
    let off = run_walls(&cfg(false, 50.0, false), &regions, 1);
    let on = run_walls(&cfg(true, 50.0, false), &regions, 1);
    assert_eq!(off.len(), on.len());
    assert_eq!(
        outer_wall(&off).path.points,
        outer_wall(&on).path.points,
        "supported outer loop skipped with internal_only (band)"
    );
    let off_inner: Vec<&WallLoop> = off.iter().filter(|wall| wall.perimeter_index > 0).collect();
    let on_inner: Vec<&WallLoop> = on.iter().filter(|wall| wall.perimeter_index > 0).collect();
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
            "classic steep inner loop: split piece must follow the reversed loop direction"
        );
    }

    // Fully unsupported outer loop reverses with internal_only.
    let regions = vec![square_region(Some(2.0), true)];
    let off = run_walls(&cfg(false, 50.0, false), &regions, 1);
    let on = run_walls(&cfg(true, 50.0, false), &regions, 1);
    assert_reversed_wall(
        outer_wall(&off),
        outer_wall(&on),
        "classic fully unsupported outer reverses",
    );

    // No overhang area at threshold=0: outer loop not reversed.
    let regions = vec![square_region(None, false)];
    let off = run_walls(&cfg(false, 0.0, true), &regions, 1);
    let on = run_walls(&cfg(true, 0.0, true), &regions, 1);
    assert_eq!(
        outer_wall(&off).path.points,
        outer_wall(&on).path.points,
        "no-overhang outer loop not reversed under internal_only at threshold=0"
    );
}

#[test]
fn classic_overhang_reverse_no_detect() {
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
        assert_reversed_wall(before, after, "classic no-detect both classes");
    }

    let even_off = run_walls(&cfg(false, false, false, 0), &regions, 0);
    let even_on = run_walls(&cfg(true, false, false, 0), &regions, 0);
    for (before, after) in even_off.iter().zip(even_on.iter()) {
        assert_eq!(before.path.points, after.path.points);
    }

    let raft_off = run_walls(&cfg(false, false, false, 1), &regions, 1);
    let raft_on = run_walls(&cfg(true, false, false, 1), &regions, 1);
    for (before, after) in raft_off.iter().zip(raft_on.iter()) {
        assert_eq!(before.path.points, after.path.points);
    }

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
            assert_reversed_wall(before, after, "classic no-detect inner loop");
            saw_inner = true;
        }
    }
    assert!(saw_outer && saw_inner);

    // Split pieces of reversed loops follow the reversed loop direction.
    let split_region = square_region(Some(8.0), true);
    let off = run_walls(&cfg(false, true, false, 0), &[split_region.clone()], 1);
    let on = run_walls(&cfg(true, true, false, 0), &[split_region], 1);
    for perimeter_index in [0u32, 1u32] {
        let off_band: Vec<&WallLoop> = off
            .iter()
            .filter(|wall| wall.perimeter_index == perimeter_index)
            .collect();
        let on_band: Vec<&WallLoop> = on
            .iter()
            .filter(|wall| wall.perimeter_index == perimeter_index)
            .collect();
        assert_eq!(off_band.len(), on_band.len());
        for (before, after) in off_band.iter().zip(on_band.iter().rev()) {
            let mut expected = before.path.points.clone();
            expected.reverse();
            assert_eq!(after.path.points, expected);
        }
    }
}

#[test]
fn classic_overhang_reverse_per_island() {
    let region = SliceRegionViewBuilder::new()
        .object_id("obj-1")
        .region_id(1)
        .z(0.2)
        .add_polygon(square(5.0, 5.0, 10.0))
        .add_polygon(square(25.0, 5.0, 10.0))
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
            assert_reversed_wall(before, after, "classic steep cantilever");
            saw_cantilever = true;
        } else {
            assert_eq!(
                before.path.points, after.path.points,
                "classic supported block must not reverse"
            );
            saw_block = true;
        }
    }
    assert!(saw_cantilever && saw_block);
}

#[test]
fn classic_overhang_reverse_feature_off() {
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
fn classic_overhang_reverse_even_raft_and_supported() {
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

    let supported = vec![square_region(Some(6.0), false)];
    let supported_off = run_walls(&off, &supported, 1);
    let supported_on = run_walls(&on, &supported, 1);
    for (before, after) in supported_off.iter().zip(supported_on.iter()) {
        assert_eq!(before.path.points, after.path.points);
    }
}
