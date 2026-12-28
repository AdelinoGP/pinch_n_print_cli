//! Packet 14 AC-10, AC-15 and AC-16 for `alignedrectilinear-infill`.

use std::collections::HashMap;

use slicer_core::fill_lines::{fill_surface_by_lines, LinesParams};
use slicer_core::flow::line_width_to_spacing;
use slicer_core::polygon_ops::{offset_with_miter_limit, OffsetJoinType};
use slicer_ir::{
    BoundingBox3, ConfigView, ExPolygon, ExtrusionPath3D, ExtrusionRole, Point2, Point3, Polygon,
};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;

use alignedrectilinear_infill::AlignedRectilinearInfill;

const LINE_WIDTH: f32 = 0.45;
const LAYER_HEIGHT: f32 = 0.2;
const SOLID_DIRECTION: f64 = 30.0;

fn config() -> ConfigView {
    ConfigViewBuilder::new()
        .float("solid_infill_direction", SOLID_DIRECTION)
        .float("line_width", f64::from(LINE_WIDTH))
        .float("nozzle_diameter", 0.4)
        .float("initial_layer_line_width", 0.0)
        .float("top_surface_line_width", 0.0)
        .float("internal_solid_infill_line_width", 0.0)
        .build()
}

/// Object bounds centred at (45, 65) mm, deliberately off the region bbox
/// centre (10, 10) mm.
fn install_bounds_45_65() {
    MockHost::new()
        .with_object_bounds(BoundingBox3 {
            min: Point3 {
                x: 35.0,
                y: 55.0,
                z: 0.0,
            },
            max: Point3 {
                x: 55.0,
                y: 75.0,
                z: 4.0,
            },
        })
        .install();
}

fn region_20mm_square() -> (SliceRegionView, ExPolygon) {
    let poly = square_polygon(10.0, 10.0, 20.0);
    let mut region = SliceRegionViewBuilder::new()
        .object_id("object")
        .region_id(0)
        .effective_layer_height(LAYER_HEIGHT)
        .z(1.0)
        .top_shell_index(Some(0))
        .top_solid_fill(vec![poly.clone()])
        .build();
    region.set_held_claims(vec![
        "claim:top-fill".to_string(),
        "claim:bottom-fill".to_string(),
        "claim:internal-solid-fill".to_string(),
    ]);
    (region, poly)
}

fn run_layer(layer_index: u32) -> (Vec<ExtrusionPath3D>, ExPolygon) {
    install_bounds_45_65();
    let (region, poly) = region_20mm_square();
    let cfg = config();
    let module = AlignedRectilinearInfill::from_config(&cfg).unwrap();
    let mut output = InfillOutputBuilder::new();
    let paint = PaintRegionLayerView::new(0);
    module
        .run_infill(
            layer_index,
            std::slice::from_ref(&region),
            &paint,
            &mut output,
            &cfg,
        )
        .unwrap();
    MockHost::uninstall();
    (output.solid_paths().to_vec(), poly)
}

fn rotate(p: Point2, angle: f64) -> Point2 {
    let c = angle.cos();
    let s = angle.sin();
    let x = p.x as f64;
    let y = p.y as f64;
    Point2 {
        x: (c * x - s * y).round() as i64,
        y: (s * x + c * y).round() as i64,
    }
}

fn adjusted_solid_spacing(width: i64, distance: i64) -> i64 {
    let intervals = (width - 1) / distance;
    if intervals < 1 {
        return distance;
    }
    let candidate = (width - 1) / intervals;
    if candidate as f64 / distance as f64 > 1.2 {
        (distance as f64 * 1.2 + 0.5).floor() as i64
    } else {
        candidate
    }
}

fn segment_intersects_vertical_line(poly: &ExPolygon, x: f64) -> bool {
    let ring = &poly.contour.points;
    let mut ys: Vec<f64> = Vec::new();
    for i in 0..ring.len() {
        let a = ring[i];
        let b = ring[(i + 1) % ring.len()];
        let ax = a.x as f64;
        let ay = a.y as f64;
        let bx = b.x as f64;
        let by = b.y as f64;
        if (ax <= x && bx > x) || (bx <= x && ax > x) {
            let t = (x - ax) / (bx - ax);
            ys.push(ay + t * (by - ay));
        }
    }
    ys.len() >= 2
}

fn chord_span(poly: &ExPolygon, x: f64) -> f64 {
    let ring = &poly.contour.points;
    let mut ys: Vec<f64> = Vec::new();
    for i in 0..ring.len() {
        let a = ring[i];
        let b = ring[(i + 1) % ring.len()];
        let ax = a.x as f64;
        let ay = a.y as f64;
        let bx = b.x as f64;
        let by = b.y as f64;
        if (ax <= x && bx > x) || (bx <= x && ax > x) {
            let t = (x - ax) / (bx - ax);
            ys.push(ay + t * (by - ay));
        }
    }
    if ys.len() < 2 {
        return 0.0;
    }
    ys.sort_by(|a, b| a.partial_cmp(b).unwrap());
    ys.last().unwrap() - ys[0]
}

fn point_in_polygon(p: Point2, poly: &ExPolygon, tol: i64) -> bool {
    let inside_ring = |ring: &[Point2]| -> bool {
        let mut inside = false;
        for i in 0..ring.len() {
            let a = ring[i];
            let b = ring[(i + 1) % ring.len()];
            if (a.y > p.y) != (b.y > p.y) {
                let x = a.x as f64 + (p.y - a.y) as f64 * (b.x - a.x) as f64 / (b.y - a.y) as f64;
                if (p.x as f64) < x {
                    inside = !inside;
                }
            }
        }
        inside
    };
    let near = |ring: &[Point2]| -> bool {
        for i in 0..ring.len() {
            let a = ring[i];
            let b = ring[(i + 1) % ring.len()];
            let dx = (b.x - a.x) as f64;
            let dy = (b.y - a.y) as f64;
            let len2 = dx * dx + dy * dy;
            if len2 == 0.0 {
                continue;
            }
            let t = (((p.x - a.x) as f64 * dx + (p.y - a.y) as f64 * dy) / len2).clamp(0.0, 1.0);
            let qx = a.x as f64 + t * dx;
            let qy = a.y as f64 + t * dy;
            if ((p.x as f64 - qx).powi(2) + (p.y as f64 - qy).powi(2)).sqrt() <= tol as f64 {
                return true;
            }
        }
        false
    };
    (inside_ring(&poly.contour.points) && !poly.holes.iter().any(|h| inside_ring(&h.points)))
        || near(&poly.contour.points)
}

/// AC-10: on a 20x20 mm square with the object bbox centre at (45,65), every
/// layer's segments run at 30 degrees, each is a 2-point unlocked raw segment,
/// positions are `x0 + i*ls` in the rotated frame with `ls =
/// _adjust_solid_spacing(rotated_bbox_width, 4071)` and `x0 =
/// rotated_bbox.min.x + (ls + 1)/2` (full-infill branch skips align_to_grid, so
/// the object centre does not anchor the grid), and endpoints lie on the outer
/// `-0.05*s` offset rather than the `-0.5*s` inner boundary.
#[test]
fn ac10_lines_anchor_to_region_bbox_outer_span_and_angles() {
    let spacing_mm = line_width_to_spacing(LINE_WIDTH, LAYER_HEIGHT).unwrap();
    let spacing_units = slicer_ir::mm_to_units(spacing_mm);
    assert_eq!(spacing_units, 4071);
    let angle_rad = SOLID_DIRECTION.to_radians();
    let rotate_angle = angle_rad + std::f64::consts::FRAC_PI_2;

    let region = square_polygon(10.0, 10.0, 20.0);
    let rotated_ring: Vec<Point2> = region
        .contour
        .points
        .iter()
        .map(|&p| rotate(p, -rotate_angle))
        .collect();
    let rotated = ExPolygon {
        contour: Polygon {
            points: rotated_ring,
        },
        holes: Vec::new(),
    };
    let min_x = rotated.contour.points.iter().map(|p| p.x).min().unwrap();
    let max_x = rotated.contour.points.iter().map(|p| p.x).max().unwrap();
    let width = max_x - min_x;
    let ls = adjusted_solid_spacing(width, spacing_units);
    let x0 = min_x + (ls + 1) / 2;
    let n_vlines = (width + ls - 1) / ls;
    let offset1 = (-(0.5 - 0.45) * spacing_units as f64) as i64;
    let outer = offset_with_miter_limit(
        std::slice::from_ref(&rotated),
        slicer_ir::units_to_mm(offset1),
        OffsetJoinType::Miter,
        3.0,
        0.0,
    );
    assert_eq!(outer.len(), 1, "outer offset stays one polygon");
    let inner = offset_with_miter_limit(
        std::slice::from_ref(&rotated),
        -0.5 * spacing_mm,
        OffsetJoinType::Miter,
        3.0,
        0.0,
    );
    assert_eq!(inner.len(), 1);
    let expected_segments = (0..n_vlines)
        .filter(|&i| {
            let x = (x0 + i * ls) as f64;
            segment_intersects_vertical_line(&outer[0], x)
        })
        .count();
    assert!(
        expected_segments > 0,
        "population guard: hand-derived lines exist"
    );

    for layer_index in [0u32, 1, 2] {
        let (paths, poly) = run_layer(layer_index);
        assert!(!paths.is_empty(), "population guard: paths emitted");
        assert_eq!(
            paths.len(),
            expected_segments,
            "layer {layer_index} segment count"
        );
        let mut outer_spans: Vec<f64> = Vec::new();
        let mut inner_spans: Vec<f64> = Vec::new();
        for path in &paths {
            assert!(path.order_lock.is_none(), "raw segments are unlocked");
            assert_eq!(path.points.len(), 2, "each path is a two-point raw segment");
            assert_eq!(path.role, ExtrusionRole::TopSolidInfill);
            let pts: Vec<Point2> = path
                .points
                .iter()
                .map(|p| Point2::from_mm(p.x, p.y))
                .collect();
            for pair in pts.windows(2) {
                let dx = (pair[1].x - pair[0].x) as f64;
                let dy = (pair[1].y - pair[0].y) as f64;
                let angle = dy.atan2(dx).to_degrees().rem_euclid(180.0);
                let mut diff = (angle - SOLID_DIRECTION).rem_euclid(180.0);
                if diff > 90.0 {
                    diff = 180.0 - diff;
                }
                assert!(
                    diff <= 0.1,
                    "layer {layer_index} angle {angle} != 30 mod 180"
                );
            }
            // Rotate the endpoints back into the kernel frame: both must have
            // the same x = x0 + i*ls to within 1 unit.
            let a = rotate(pts[0], -rotate_angle);
            let b = rotate(pts[1], -rotate_angle);
            assert!(
                (a.x - b.x).abs() <= 1,
                "rotated endpoints must share a line x"
            );
            let rel = (a.x - x0).rem_euclid(ls);
            assert!(
                rel <= 1 || rel >= ls - 1,
                "line position {} is not x0 + i*ls (x0={x0}, ls={ls})",
                a.x
            );
            let idx = ((a.x - x0) as f64 / ls as f64).round() as i64;
            let line_x = (x0 + idx * ls) as f64;
            let expected_outer = chord_span(&outer[0], line_x);
            let expected_inner = chord_span(&inner[0], line_x);
            let actual = ((a.y - b.y) as f64).abs();
            assert!(
                (actual - expected_outer).abs() <= 2.0,
                "segment span {actual} must match outer-offset span {expected_outer}"
            );
            outer_spans.push(actual);
            inner_spans.push(expected_inner);
            for p in [pts[0], pts[1]] {
                assert!(
                    point_in_polygon(p, &poly, 1),
                    "endpoint {p:?} outside the region polygon"
                );
            }
        }
        // The inner-boundary control is measurably shorter across the set.
        let outer_total: f64 = outer_spans.iter().sum();
        let inner_total: f64 = inner_spans.iter().sum();
        assert!(
            outer_total > inner_total * 1.01,
            "outer spans {outer_total} must exceed inner spans {inner_total} measurably"
        );
    }
}

/// AC-10 wiring: emitted paths equal a direct `fill_surface_by_lines` call
/// with the same angle, spacing, density 1.0, monotonic=false,
/// dont_connect=true, dont_adjust=false, point for point.
#[test]
fn ac10_module_is_a_thin_caller_of_fill_surface_by_lines() {
    install_bounds_45_65();
    let (region, poly) = region_20mm_square();
    let cfg = config();
    let module = AlignedRectilinearInfill::from_config(&cfg).unwrap();
    let mut output = InfillOutputBuilder::new();
    let paint = PaintRegionLayerView::new(0);
    module
        .run_infill(0, std::slice::from_ref(&region), &paint, &mut output, &cfg)
        .unwrap();
    MockHost::uninstall();
    let paths = output.solid_paths();

    let spacing_units =
        slicer_ir::mm_to_units(line_width_to_spacing(LINE_WIDTH, LAYER_HEIGHT).unwrap());
    let direct = fill_surface_by_lines(
        &poly,
        &LinesParams {
            spacing_units,
            density: 1.0,
            angle_rad: SOLID_DIRECTION.to_radians(),
            reference: Point2::from_mm(45.0, 65.0),
            monotonic: false,
            dont_connect: true,
            dont_adjust: false,
            ..LinesParams::default()
        },
    );
    assert_eq!(paths.len(), direct.polylines.len());
    for (path, expected) in paths.iter().zip(direct.polylines.iter()) {
        assert_eq!(path.points.len(), expected.len());
        for (p, e) in path.points.iter().zip(expected.iter()) {
            let got = Point2::from_mm(p.x, p.y);
            assert!(
                (got.x - e.x).abs() <= 1 && (got.y - e.y).abs() <= 1,
                "module path {got:?} != direct kernel {e:?}"
            );
        }
    }
}

fn run_aligned(
    direction: f64,
    align: bool,
    rotation: f64,
    layer_index: u32,
) -> Vec<ExtrusionPath3D> {
    install_bounds_45_65();
    let (mut region, _poly) = region_20mm_square();
    let cfg = config();
    let mut fields = HashMap::new();
    fields.insert(
        "solid_infill_direction".to_string(),
        slicer_ir::ConfigValue::Float(direction),
    );
    fields.insert(
        "align_infill_direction_to_model".to_string(),
        slicer_ir::ConfigValue::Bool(align),
    );
    fields.insert(
        "model_rotation_deg".to_string(),
        slicer_ir::ConfigValue::Float(rotation),
    );
    let region_cfg = ConfigView::from_map(fields);
    region.set_config(region_cfg);
    let module = AlignedRectilinearInfill::from_config(&cfg).unwrap();
    let mut output = InfillOutputBuilder::new();
    let paint = PaintRegionLayerView::new(0);
    module
        .run_infill(
            layer_index,
            std::slice::from_ref(&region),
            &paint,
            &mut output,
            &cfg,
        )
        .unwrap();
    MockHost::uninstall();
    output.solid_paths().to_vec()
}

fn canonical_points(paths: &[ExtrusionPath3D]) -> Vec<Vec<(i64, i64)>> {
    paths
        .iter()
        .map(|p| {
            p.points
                .iter()
                .map(|q| {
                    let pt = Point2::from_mm(q.x, q.y);
                    (pt.x, pt.y)
                })
                .collect()
        })
        .collect()
}

fn sorted_points(paths: &[ExtrusionPath3D]) -> Vec<(i64, i64)> {
    let mut pts: Vec<(i64, i64)> = paths
        .iter()
        .flat_map(|p| {
            p.points.iter().map(|q| {
                let pt = Point2::from_mm(q.x, q.y);
                (pt.x, pt.y)
            })
        })
        .collect();
    pts.sort_unstable();
    pts
}

#[test]
fn ac15_align_composition_gate_negative_layer_invariance_and_discrimination() {
    let a = run_aligned(0.0, true, 30.0, 0);
    let b = run_aligned(30.0, false, 0.0, 0);
    assert!(!a.is_empty(), "population guard: alignment emits paths");
    assert_eq!(canonical_points(&a), canonical_points(&b));

    let gate_on = run_aligned(0.0, false, 30.0, 0);
    let gate_off = run_aligned(0.0, false, 0.0, 0);
    assert_eq!(canonical_points(&gate_on), canonical_points(&gate_off));

    let neg = run_aligned(0.0, true, -30.0, 0);
    let pos = run_aligned(330.0, false, 0.0, 0);
    let neg_pts = sorted_points(&neg);
    let pos_pts = sorted_points(&pos);
    assert_eq!(neg_pts.len(), pos_pts.len());
    for (n, p) in neg_pts.iter().zip(pos_pts.iter()) {
        assert!((n.0 - p.0).abs() <= 1 && (n.1 - p.1).abs() <= 1);
    }

    let zero = run_aligned(0.0, false, 0.0, 0);
    assert_ne!(canonical_points(&a), canonical_points(&zero));

    // FillAlignedRectilinear::_layer_angle returns 0: layer 1 stays at 30 deg.
    let layer1 = run_aligned(0.0, true, 30.0, 1);
    let layer1_direct = run_aligned(30.0, false, 0.0, 1);
    assert_eq!(canonical_points(&layer1), canonical_points(&layer1_direct));
}

#[test]
fn ac16_missing_object_is_fatal_before_any_path_push() {
    MockHost::new().install();
    let (region, _poly) = region_20mm_square();
    let cfg = config();
    let module = AlignedRectilinearInfill::from_config(&cfg).unwrap();
    let mut output = InfillOutputBuilder::new();
    let paint = PaintRegionLayerView::new(0);
    let error = module
        .run_infill(0, std::slice::from_ref(&region), &paint, &mut output, &cfg)
        .expect_err("missing object_bounds must fail");
    MockHost::uninstall();
    assert!(error.fatal);
    assert_eq!(error.code, 1);
    assert!(error.message.contains("object_bounds"));
    assert!(output.solid_paths().is_empty());
}
