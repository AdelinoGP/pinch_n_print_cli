//! Polygon predicates shared across module crates.
//!
//! Lives in `slicer-ir` (rather than `slicer-helpers`) so WASM module
//! crates can depend on it without dragging `slicer-helpers`'s heavy
//! native-only dependencies (ruststep, etc.) into a wasm32 build.

use crate::slice_ir::{ExPolygon, Point2, Polygon};

/// Convert a `Point2` (integer units, 1 unit = 100 nm) to floating-point
/// millimetres. Mirrors the helper that lived in
/// `top-surface-ironing/src/lib.rs` so callers don't have to thread the
/// scale factor by hand.
#[inline]
fn units_to_mm(units: i64) -> f64 {
    units as f64 / crate::UNITS_PER_MM
}

/// Winding-number point-in-polygon test with millimetre boundary tolerance.
///
/// Returns `true` when the point `(px_mm, py_mm)` lies inside (winding
/// non-zero) OR within `eps_mm` of any contour edge. Stronger than the
/// classic even-odd test for two reasons:
///
/// 1. **Boundary tolerance.** Points within `eps_mm` of an edge count as
///    inside. Even-odd's strict inequality flips on the wrong side of
///    float epsilon when a stroke endpoint lands exactly on a polygon
///    edge — the case that the top-surface-ironing clipper hits whenever
///    a zigzag stroke's terminator coincides with the polygon contour.
///
/// 2. **f64 arithmetic.** All cross products and projections are in `f64`
///    so polygons with sub-0.1 mm features survive the test correctly.
///
/// Holes are NOT subtracted — callers union or difference at the slice
/// level before invoking. This mirrors the ironing helper's contour-only
/// semantics: an `ExPolygon` with holes treats the OUTER contour as a
/// filled region and ignores holes during point classification.
///
/// `eps_mm` is a small positive tolerance in millimetres. Pass `0.0` for
/// strict containment (winding-number only); pass `0.001` (one slicer
/// unit) for the documented "edge-points are inside" semantics.
pub fn point_in_polygon_winding(poly: &ExPolygon, px_mm: f64, py_mm: f64, eps_mm: f64) -> bool {
    point_in_contour_winding(&poly.contour, px_mm, py_mm, eps_mm)
}

/// Same predicate against a raw `Polygon` (single closed contour). Useful
/// when the caller already extracted a ring from an `ExPolygon`.
pub fn point_in_contour_winding(ring: &Polygon, px_mm: f64, py_mm: f64, eps_mm: f64) -> bool {
    let pts = &ring.points;
    let n = pts.len();
    if n < 3 {
        return false;
    }

    // First pass: boundary check. Any edge within eps_mm of the query
    // point qualifies as "inside" via tolerance.
    let eps2 = eps_mm * eps_mm;
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        if dist2_point_to_segment_mm(a, b, px_mm, py_mm) <= eps2 {
            return true;
        }
    }

    // Second pass: winding number. Each edge contributes +1 if it
    // crosses the +X horizontal ray upward, -1 if it crosses downward.
    // Non-zero winding => inside.
    let mut wn: i32 = 0;
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        let ay = units_to_mm(a.y);
        let by = units_to_mm(b.y);
        if ay <= py_mm {
            if by > py_mm && is_left(a, b, px_mm, py_mm) > 0.0 {
                wn += 1;
            }
        } else if by <= py_mm && is_left(a, b, px_mm, py_mm) < 0.0 {
            wn -= 1;
        }
    }
    wn != 0
}

/// 2× the signed triangle area (a, b, p). Positive when p is left of a→b.
#[inline]
fn is_left(a: Point2, b: Point2, px_mm: f64, py_mm: f64) -> f64 {
    let ax = units_to_mm(a.x);
    let ay = units_to_mm(a.y);
    let bx = units_to_mm(b.x);
    let by = units_to_mm(b.y);
    (bx - ax) * (py_mm - ay) - (px_mm - ax) * (by - ay)
}

/// Squared distance from `(px_mm, py_mm)` to the closed segment ab. f64.
fn dist2_point_to_segment_mm(a: Point2, b: Point2, px_mm: f64, py_mm: f64) -> f64 {
    let ax = units_to_mm(a.x);
    let ay = units_to_mm(a.y);
    let bx = units_to_mm(b.x);
    let by = units_to_mm(b.y);
    let dx = bx - ax;
    let dy = by - ay;
    let len2 = dx * dx + dy * dy;
    if len2 == 0.0 {
        // Degenerate edge: distance to vertex.
        let ex = px_mm - ax;
        let ey = py_mm - ay;
        return ex * ex + ey * ey;
    }
    // Project p onto ab, clamp to [0, 1].
    let t = (((px_mm - ax) * dx + (py_mm - ay) * dy) / len2).clamp(0.0, 1.0);
    let cx = ax + t * dx;
    let cy = ay + t * dy;
    let ex = px_mm - cx;
    let ey = py_mm - cy;
    ex * ex + ey * ey
}

/// Even-odd containment in exact scaled integer units.
///
/// This is the inclusive-ray form used by `perimeter_utils` and
/// `traditional-support-planner`; callers with a different boundary contract
/// keep their own on-edge guard.
pub fn point_in_ring_units(ring: &[Point2], x: i64, y: i64) -> bool {
    if ring.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut previous = ring.len() - 1;
    for current in 0..ring.len() {
        let a = ring[current];
        let b = ring[previous];
        if (a.y > y) != (b.y > y) {
            let dy = i128::from(a.y) - i128::from(b.y);
            let lhs = (i128::from(x) - i128::from(b.x)) * dy;
            let rhs = (i128::from(a.x) - i128::from(b.x)) * (i128::from(y) - i128::from(b.y));
            if (dy > 0) == (lhs < rhs) {
                inside = !inside;
            }
        }
        previous = current;
    }
    inside
}

/// Strict-ray variant in exact scaled integer units, used by the SDK tri-state
/// classifier after its own on-edge check.
pub fn point_in_ring_units_strict(ring: &[Point2], x: i64, y: i64) -> bool {
    if ring.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut previous = ring.len() - 1;
    for current in 0..ring.len() {
        let a = ring[current];
        let b = ring[previous];
        if (a.y > y) != (b.y > y) {
            let dy = i128::from(b.y) - i128::from(a.y);
            let lhs = (i128::from(x) - i128::from(a.x)) * dy;
            let rhs = (i128::from(b.x) - i128::from(a.x)) * (i128::from(y) - i128::from(a.y));
            let crosses_right = if dy > 0 { lhs < rhs } else { lhs > rhs };
            if crosses_right {
                inside = !inside;
            }
        }
        previous = current;
    }
    inside
}

/// Scaled-unit variant preserving the SDK's truncating i128 division.
pub fn point_in_ring_units_truncating(ring: &[Point2], x: i64, y: i64) -> bool {
    if ring.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut previous = ring.len() - 1;
    for current in 0..ring.len() {
        let a = ring[current];
        let b = ring[previous];
        if (a.y > y) != (b.y > y) {
            let dy = i128::from(b.y) - i128::from(a.y);
            if dy != 0 {
                let crossing =
                    (i128::from(b.x) - i128::from(a.x)) * (i128::from(y) - i128::from(a.y)) / dy
                        + i128::from(a.x);
                if i128::from(x) < crossing {
                    inside = !inside;
                }
            }
        }
        previous = current;
    }
    inside
}

/// Even-odd containment with an already-scaled `f64` query in workspace units.
pub fn point_in_ring_units_f64(ring: &[Point2], x_units: f64, y_units: f64) -> bool {
    if ring.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut previous = ring.len() - 1;
    for current in 0..ring.len() {
        let yi = ring[current].y as f64;
        let yj = ring[previous].y as f64;
        if (yi > y_units) != (yj > y_units) {
            let xi = ring[current].x as f64;
            let xj = ring[previous].x as f64;
            let x_intersection = xi + (y_units - yi) * (xj - xi) / (yj - yi);
            if x_units < x_intersection {
                inside = !inside;
            }
        }
        previous = current;
    }
    inside
}

/// Bit-for-bit `f32` scaled-unit containment over integer `Point2` vertices.
pub fn point_in_ring_units_f32(ring: &[Point2], x_units: f32, y_units: f32) -> bool {
    if ring.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut previous = ring.len() - 1;
    for current in 0..ring.len() {
        let pix = ring[current].x as f32;
        let piy = ring[current].y as f32;
        let pjx = ring[previous].x as f32;
        let pjy = ring[previous].y as f32;
        if (piy > y_units) != (pjy > y_units) {
            let x_intersection = (pjx - pix) * (y_units - piy) / (pjy - piy) + pix;
            if x_units < x_intersection {
                inside = !inside;
            }
        }
        previous = current;
    }
    inside
}

/// Bit-for-bit `f32` containment over floating-point XY pairs. The coordinate
/// scale is whichever scale the caller's pairs already use.
pub fn point_in_ring_f32(ring: &[[f32; 2]], x: f32, y: f32) -> bool {
    if ring.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut previous = ring.len() - 1;
    for current in 0..ring.len() {
        let pi = ring[current];
        let pj = ring[previous];
        if (pi[1] > y) != (pj[1] > y) {
            let x_intersection = (pj[0] - pi[0]) * (y - pi[1]) / (pj[1] - pi[1]) + pi[0];
            if x < x_intersection {
                inside = !inside;
            }
        }
        previous = current;
    }
    inside
}

/// Scaled-unit `f64` containment preserving division-before-multiplication
/// arithmetic used by wave-overhangs.
pub fn point_in_ring_units_f64_div_mul(ring: &[Point2], x_units: f64, y_units: f64) -> bool {
    if ring.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut previous = ring.len() - 1;
    for current in 0..ring.len() {
        let xi = ring[current].x as f64;
        let yi = ring[current].y as f64;
        let xj = ring[previous].x as f64;
        let yj = ring[previous].y as f64;
        if (yi > y_units) != (yj > y_units) {
            let t = (y_units - yi) / (yj - yi);
            if x_units < xi + t * (xj - xi) {
                inside = !inside;
            }
        }
        previous = current;
    }
    inside
}

/// Forward-edge scaled-unit `f64` containment preserving the lightning
/// kernel's integer-delta arithmetic.
pub fn point_in_ring_units_f64_forward(ring: &[Point2], x: i64, y: i64) -> bool {
    if ring.len() < 3 {
        return false;
    }
    let mut inside = false;
    for current in 0..ring.len() {
        let start = ring[current];
        let end = ring[(current + 1) % ring.len()];
        if (start.y > y) != (end.y > y) {
            let intersection_x = start.x as f64
                + (y - start.y) as f64 * (end.x - start.x) as f64 / (end.y - start.y) as f64;
            if (x as f64) < intersection_x {
                inside = !inside;
            }
        }
    }
    inside
}

/// Forward-edge `f32` containment over floating-point XY pairs.
pub fn point_in_ring_f32_forward(ring: &[[f32; 2]], x: f32, y: f32) -> bool {
    point_in_ring_f32_forward_with_epsilon(ring, x, y, 0.0)
}

/// Forward-edge `f32` containment with a site-specific horizontal-edge
/// epsilon, in the same coordinate units as the ring.
pub fn point_in_ring_f32_forward_with_epsilon(
    ring: &[[f32; 2]],
    x: f32,
    y: f32,
    horizontal_epsilon: f32,
) -> bool {
    if ring.len() < 3 {
        return false;
    }
    let mut inside = false;
    for current in 0..ring.len() {
        let start = ring[current];
        let end = ring[(current + 1) % ring.len()];
        let dy = end[1] - start[1];
        if horizontal_epsilon > 0.0 && dy.abs() < horizontal_epsilon {
            continue;
        }
        let (y_lo, y_hi) = if start[1] <= end[1] {
            (start[1], end[1])
        } else {
            (end[1], start[1])
        };
        if y < y_lo || y >= y_hi {
            continue;
        }
        let x_intersection = start[0] + (end[0] - start[0]) * (y - start[1]) / dy;
        if x < x_intersection {
            inside = !inside;
        }
    }
    inside
}

/// Contour-and-not-holes containment in exact scaled integer units.
pub fn point_in_expolygon_units(poly: &ExPolygon, x: i64, y: i64) -> bool {
    point_in_ring_units(&poly.contour.points, x, y)
        && !poly
            .holes
            .iter()
            .any(|hole| point_in_ring_units(&hole.points, x, y))
}

/// Even-odd containment for a millimetre query against scaled-unit vertices.
pub fn point_in_ring_mm(ring: &[Point2], x_mm: f64, y_mm: f64) -> bool {
    point_in_ring_units_f64(ring, x_mm * crate::UNITS_PER_MM, y_mm * crate::UNITS_PER_MM)
}

#[cfg(test)]
mod even_odd_tests {
    use super::*;

    fn ring(points: &[(i64, i64)]) -> Vec<Point2> {
        points.iter().map(|&(x, y)| Point2 { x, y }).collect()
    }

    fn square(half: i64) -> Vec<Point2> {
        ring(&[(-half, -half), (half, -half), (half, half), (-half, half)])
    }

    #[test]
    fn scale_modes_do_not_confuse_units_with_millimetres() {
        let ring = square(50_000);
        assert!(point_in_ring_units_f64(&ring, 2_500.0, 2_500.0));
        assert!(!point_in_ring_mm(&ring, 2_500.0, 2_500.0));
        assert!(point_in_ring_mm(&ring, 2.5, 2.5));
        assert!(point_in_ring_units(&ring, 2_500, 2_500));
        assert!(!point_in_ring_units(&ring, 60_000, 2_500));
    }

    #[test]
    fn expolygon_units_subtracts_holes() {
        let poly = ExPolygon {
            contour: Polygon {
                points: square(50_000),
            },
            holes: vec![Polygon {
                points: square(10_000),
            }],
        };
        assert!(!point_in_expolygon_units(&poly, 0, 0));
        assert!(point_in_expolygon_units(&poly, 20_000, 0));
        assert!(!point_in_expolygon_units(&poly, 60_000, 0));
    }

    #[test]
    fn integer_modes_keep_their_distinct_rounding_contracts() {
        let triangle = ring(&[(-3, -3), (-3, -2), (-2, 0)]);
        assert!(!point_in_ring_units(&triangle, -3, -1));
        assert!(point_in_ring_units_truncating(&triangle, -3, -1));

        let boundary_square = ring(&[(0, 0), (10, 0), (10, 10), (0, 10)]);
        assert!(point_in_ring_units_strict(&boundary_square, 0, 5));
        assert!(!point_in_ring_units(&boundary_square, 0, 5));
    }

    #[test]
    fn arithmetic_order_modes_cover_forward_and_division_first_sites() {
        let integer_ring = square(50_000);
        assert!(point_in_ring_units_f64_div_mul(
            &integer_ring,
            2_500.0,
            2_500.0
        ));
        assert!(!point_in_ring_units_f64_div_mul(
            &integer_ring,
            60_000.0,
            2_500.0
        ));
        assert!(point_in_ring_units_f64_forward(&integer_ring, 2_500, 2_500));
        assert!(!point_in_ring_units_f64_forward(
            &integer_ring,
            60_000,
            2_500
        ));

        let float_ring = [[-5.0_f32, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]];
        assert!(point_in_ring_f32_forward(&float_ring, 2.5, 2.5));
        assert!(!point_in_ring_f32_forward(&float_ring, 6.0, 2.5));
        assert_eq!(
            point_in_ring_f32_forward_with_epsilon(&float_ring, 2.5, 2.5, 1.0e-9),
            point_in_ring_f32_forward(&float_ring, 2.5, 2.5)
        );
    }

    #[test]
    fn f32_modes_cover_integer_and_float_rings() {
        let integer_ring = square(50_000);
        assert!(point_in_ring_units_f32(&integer_ring, 2_500.0, 2_500.0));
        assert!(!point_in_ring_units_f32(&integer_ring, 60_000.0, 2_500.0));

        let float_ring = [[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]];
        assert!(point_in_ring_f32(&float_ring, 2.5, 2.5));
        assert!(!point_in_ring_f32(&float_ring, 6.0, 2.5));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(side_mm: f64) -> ExPolygon {
        let half = (side_mm / 2.0 * crate::UNITS_PER_MM) as i64;
        ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2 { x: -half, y: -half },
                    Point2 { x: half, y: -half },
                    Point2 { x: half, y: half },
                    Point2 { x: -half, y: half },
                ],
            },
            holes: vec![],
        }
    }

    #[test]
    fn interior_point_is_inside() {
        let poly = square(10.0);
        assert!(point_in_polygon_winding(&poly, 0.0, 0.0, 0.0));
        assert!(point_in_polygon_winding(&poly, 4.99, 4.99, 0.0));
    }

    #[test]
    fn far_exterior_point_is_outside() {
        let poly = square(10.0);
        assert!(!point_in_polygon_winding(&poly, 100.0, 0.0, 0.0));
        assert!(!point_in_polygon_winding(&poly, 5.001, 0.0, 0.0));
    }

    #[test]
    fn exact_edge_point_is_inside_with_default_eps() {
        let poly = square(10.0);
        // Exact +X edge midpoint
        assert!(
            point_in_polygon_winding(&poly, 5.0, 0.0, 0.001),
            "edge-midpoint must be inside with eps=0.001"
        );
        // Vertex
        assert!(
            point_in_polygon_winding(&poly, 5.0, 5.0, 0.001),
            "vertex must be inside with eps=0.001"
        );
    }

    #[test]
    fn near_edge_point_within_eps_is_inside() {
        let poly = square(10.0);
        // 0.0005 mm outside +X edge — within 0.001 eps tolerance.
        assert!(point_in_polygon_winding(&poly, 5.0005, 0.0, 0.001));
        // 0.002 mm outside — beyond 0.001 eps tolerance.
        assert!(!point_in_polygon_winding(&poly, 5.002, 0.0, 0.001));
    }

    #[test]
    fn degenerate_polygon_returns_false() {
        let too_few = ExPolygon {
            contour: Polygon {
                points: vec![Point2 { x: 0, y: 0 }, Point2 { x: 1, y: 0 }],
            },
            holes: vec![],
        };
        assert!(!point_in_polygon_winding(&too_few, 0.0, 0.0, 0.001));
    }

    #[test]
    fn winding_handles_concave_polygon() {
        // U-shape: outer 20×20 with a 8×16 notch cut from the +Y side.
        // Test point in the notch should be OUTSIDE despite being inside
        // the bounding box.
        let u = ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2 {
                        x: -100_000,
                        y: -100_000,
                    }, // -10, -10
                    Point2 {
                        x: 100_000,
                        y: -100_000,
                    }, //  10, -10
                    Point2 {
                        x: 100_000,
                        y: 100_000,
                    }, //  10,  10
                    Point2 {
                        x: 40_000,
                        y: 100_000,
                    }, //   4,  10
                    Point2 {
                        x: 40_000,
                        y: 20_000,
                    }, //   4,   2
                    Point2 {
                        x: -40_000,
                        y: 20_000,
                    }, //  -4,   2
                    Point2 {
                        x: -40_000,
                        y: 100_000,
                    }, //  -4,  10
                    Point2 {
                        x: -100_000,
                        y: 100_000,
                    }, // -10,  10
                ],
            },
            holes: vec![],
        };
        // Inside U (lower section)
        assert!(point_in_polygon_winding(&u, 0.0, -5.0, 0.001));
        // Inside the notch — OUTSIDE the U
        assert!(!point_in_polygon_winding(&u, 0.0, 5.0, 0.001));
        // Inside the arm
        assert!(point_in_polygon_winding(&u, 7.0, 5.0, 0.001));
    }
}
