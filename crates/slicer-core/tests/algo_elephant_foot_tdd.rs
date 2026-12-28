//! Packet `orca-feature-gaps_49_elefant-foot-slice-postprocess` kernel tests
//! (AC-2). Ungated so the bare `cargo test -p slicer-core --test
//! algo_elephant_foot_tdd` run proves the kernel compiles for wasm32 guests.

use slicer_core::algos::elephant_foot::elephant_foot_compensation;
use slicer_core::polygon_ops::{expolygon_area, intersection_ex, union_ex};
use slicer_ir::{ExPolygon, Point2, Polygon, UNITS_PER_MM};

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

fn area_mm2(polys: &[ExPolygon]) -> f64 {
    polys.iter().map(expolygon_area).sum::<f64>() / (UNITS_PER_MM * UNITS_PER_MM)
}

fn bbox_mm(poly: &ExPolygon) -> (f64, f64, f64, f64) {
    let mut min_x = f64::MAX;
    let mut max_x = f64::MIN;
    let mut min_y = f64::MAX;
    let mut max_y = f64::MIN;
    for p in &poly.contour.points {
        let x = p.x as f64 / UNITS_PER_MM;
        let y = p.y as f64 / UNITS_PER_MM;
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }
    (min_x, max_x, min_y, max_y)
}

/// Vertical material span (mm) of `polys` along the thin strip around x = `x_mm`.
fn span_at_x_mm(polys: &[ExPolygon], x_mm: f32, y0: f32, y1: f32) -> f64 {
    let width_mm = 0.02_f32;
    let strip = rect(x_mm - width_mm / 2.0, y0, x_mm + width_mm / 2.0, y1);
    let clipped = intersection_ex(polys, &[strip]);
    let area = area_mm2(&clipped);
    area / f64::from(width_mm)
}

/// AC-2: zero compensation is the identity.
#[test]
fn zero_compensation_is_identity() {
    let square = rect(0.0, 0.0, 20.0, 20.0);
    let out = elephant_foot_compensation(&square, 0.757, 0.0);
    assert_eq!(
        out, square,
        "compensation = 0 must return the input unchanged"
    );
}

/// AC-2: a 20 x 20 mm square shrinks strictly inside the input with
/// `compensation = 0.2`, `min_contour_width = 0.757`.
#[test]
fn square_20mm_shrinks_inside_input() {
    let square = rect(0.0, 0.0, 20.0, 20.0);
    let out = elephant_foot_compensation(&square, 0.757, 0.2);
    let (min_x, max_x, min_y, max_y) = bbox_mm(&out);
    assert!(
        min_x > 0.0 && max_x < 20.0 && min_y > 0.0 && max_y < 20.0,
        "compensated square must lie strictly inside the input: bbox = ({min_x}, {max_x}, {min_y}, {max_y})"
    );
    let area = area_mm2(std::slice::from_ref(&out));
    assert!(
        area < 400.0 && area > 0.0,
        "compensated square area must be strictly smaller than 400 mm^2, got {area:.4}"
    );
    // Uniform full-width shrink: each side moves inward by compensation.
    assert!(
        (min_x - 0.2).abs() <= 0.02 && (max_x - 19.8).abs() <= 0.02,
        "x sides must inset by 0.2 mm, got [{min_x:.4}, {max_x:.4}]"
    );
    assert!(
        (min_y - 0.2).abs() <= 0.02 && (max_y - 19.8).abs() <= 0.02,
        "y sides must inset by 0.2 mm, got [{min_y:.4}, {max_y:.4}]"
    );
}

/// AC-2: a tiny contour below `min_w_comp` in either dimension or below
/// `5 * min_w_comp^2` in area is returned unchanged.
#[test]
fn tiny_contour_returns_unchanged() {
    let min_contour_width = 0.757_f64;
    let compensation = 0.2_f64;
    let min_w_comp = min_contour_width + 2.0 * compensation;

    // Bbox smaller than min_w_comp: 1 mm square.
    let below_bbox = rect(0.0, 0.0, 1.0, 1.0);
    assert_eq!(
        elephant_foot_compensation(&below_bbox, min_contour_width, compensation),
        below_bbox,
        "bbox {:.3} x {:.3} below min_w_comp {:.3} must be unchanged",
        1.0,
        1.0,
        min_w_comp
    );

    // Bbox large enough but area below 5 * min_w_comp^2: 2 x 2 = 4 mm^2,
    // 5 * 1.157^2 = 6.69 mm^2.
    let below_area = rect(0.0, 0.0, 2.0, 2.0);
    assert!(4.0 < 5.0 * min_w_comp * min_w_comp);
    assert_eq!(
        elephant_foot_compensation(&below_area, min_contour_width, compensation),
        below_area,
        "area 4 mm^2 below 5 * min_w_comp^2 must be unchanged"
    );
}

/// AC-2: a 20 mm square with a 2 mm-wide side rib reduces the rib width by
/// strictly less than `2 * compensation` while the body width reduces by
/// `2 * compensation` (±0.02 mm).
#[test]
fn square_with_narrow_rib_reduces_rib_less_than_body() {
    let body = rect(0.0, 0.0, 20.0, 20.0);
    // 2 mm-protruding side rib, 2 mm wide. With min_contour_width = 1.7 mm
    // and compensation = 0.2 mm, min_w_comp = 2.1 mm: the 2 mm rib sits
    // inside the width-limited transition band while the 20 mm body is fully
    // compensated.
    let rib = rect(19.9, 9.0, 22.0, 11.0);
    let input = union_ex(&[body, rib])
        .into_iter()
        .next()
        .expect("one union");

    let compensation = 0.2_f64;
    let out = elephant_foot_compensation(&input, 1.7, compensation);
    let out_polys = vec![out.clone()];

    let body_before = span_at_x_mm(std::slice::from_ref(&input), 10.0, -1.0, 21.0);
    let body_after = span_at_x_mm(&out_polys, 10.0, -1.0, 21.0);
    assert!(
        (body_before - 20.0).abs() < 0.05,
        "fixture body width must be 20 mm, got {body_before:.4}"
    );
    let body_reduction = body_before - body_after;
    assert!(
        (body_reduction - 2.0 * compensation).abs() <= 0.02,
        "body width must reduce by 2 * compensation = 0.4 mm, got {body_reduction:.4}"
    );

    let rib_before = span_at_x_mm(std::slice::from_ref(&input), 21.0, 0.0, 20.0);
    let rib_after = span_at_x_mm(&out_polys, 21.0, 0.0, 20.0);
    assert!(
        (rib_before - 2.0).abs() < 0.05,
        "fixture rib width must be 2.0 mm, got {rib_before:.4}"
    );
    let rib_reduction = rib_before - rib_after;
    assert!(
        rib_reduction < 2.0 * compensation,
        "2 mm rib width must reduce by strictly less than 2 * compensation = 0.4 mm, got {rib_reduction:.4}"
    );
    assert!(
        rib_reduction > 0.0,
        "the rib must still shrink within the transition band, got {rib_reduction:.4}"
    );
    assert!(
        rib_reduction < body_reduction,
        "rib reduction ({rib_reduction:.4}) must stay below body reduction ({body_reduction:.4})"
    );
}
