#![allow(missing_docs)]
//! TDD tests for `slicer_core::support_loops::contact_loops` — the port of
//! canonical `LoopInterfaceProcessor::generate` (`Support/SupportCommon.cpp`)
//! and `SUPPORT_MATERIAL_MARGIN` (1.5 mm) at `n_contact_loops = 1`.
//!
//! Canonical oracle note: `union_ex` / `offset_ex` (Clipper) emit the inset
//! square contour starting at `(19.6, 19.6)` and walking CCW
//! `(19.6, 19.6) -> (0, 19.6) -> (0, 0) -> (19.6, 0)`, verified against
//! canonical `ClipperOffset` + `offset_paths` in `ClipperUtils.cpp`. That is
//! why the coarse square places its four stamps at `(19.6, 19.6)`,
//! `(17.8, 19.6)`, `(0, 19.6)` and `(0, 0)` (see `packet.spec.md` § Deviations).

use slicer_core::polygon_ops::{
    difference_ex, intersection_ex, offset_polylines, offset_with_miter_limit, OffsetJoinType,
    ORCA_DEFAULT_MITER_LIMIT,
};
use slicer_core::support_loops::{contact_loops, contact_loops_with_centers};
use slicer_ir::{mm_to_units, units_to_mm, ExPolygon, Point2, Polygon, UNITS_PER_MM};

const WIDTH_MM: f32 = 0.4;
const MARGIN_MM: f32 = 1.5;
const CIRCLE_RADIUS_MM: f64 = 0.6;
const CIRCLE_DISTANCE_MM: f64 = 1.8;
const HEX_APOTHEM_MM: f64 = 0.6 * 0.866_025_403_784_438_6; // circle_radius * sqrt(3)/2

fn square(min_mm: f32, max_mm: f32) -> ExPolygon {
    let lo = mm_to_units(min_mm);
    let hi = mm_to_units(max_mm);
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2 { x: lo, y: lo },
                Point2 { x: hi, y: lo },
                Point2 { x: hi, y: hi },
                Point2 { x: lo, y: hi },
            ],
        },
        holes: Vec::new(),
    }
}

fn rect(x0: f32, y0: f32, width: f32, height: f32) -> ExPolygon {
    let x1 = x0 + width;
    let y1 = y0 + height;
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

/// Region whose `-0.5 * w` inset domain is `[0.0, 19.6]^2` with collinear
/// subdivision into ten 1.96 mm segments per edge (40 vertices).
fn segmented_inset_square() -> ExPolygon {
    let outward = 0.2_f32;
    let lo = 0.0_f32;
    let hi = 19.6_f32;
    let step = (hi - lo) / 10.0;
    let mut points: Vec<Point2> = Vec::new();
    points.push(Point2::from_mm(lo - outward, lo - outward));
    for k in 1..10 {
        points.push(Point2::from_mm(lo + step * k as f32, lo - outward));
    }
    points.push(Point2::from_mm(hi + outward, lo - outward));
    for k in 1..10 {
        points.push(Point2::from_mm(hi + outward, lo + step * k as f32));
    }
    points.push(Point2::from_mm(hi + outward, hi + outward));
    for k in (1..10).rev() {
        points.push(Point2::from_mm(lo + step * k as f32, hi + outward));
    }
    points.push(Point2::from_mm(lo - outward, hi + outward));
    for k in (1..10).rev() {
        points.push(Point2::from_mm(lo - outward, lo + step * k as f32));
    }
    ExPolygon {
        contour: Polygon { points },
        holes: Vec::new(),
    }
}

/// Regular 32-gon of radius 10 mm centred at (10, 10); a genuinely polygonal
/// contour that survives `union_ex` without collinear simplification.
fn regular_polygon(center_mm: f64, radius_mm: f64, sides: usize) -> ExPolygon {
    let points = (0..sides)
        .map(|i| {
            let angle = 2.0 * std::f64::consts::PI * (i as f64) / (sides as f64);
            Point2::from_mm(
                (center_mm + radius_mm * angle.cos()) as f32,
                (center_mm + radius_mm * angle.sin()) as f32,
            )
        })
        .collect();
    ExPolygon {
        contour: Polygon { points },
        holes: Vec::new(),
    }
}

fn approx(point: Point2, expected_mm: (f64, f64), tolerance_units: f64) -> bool {
    let ex = expected_mm.0 * UNITS_PER_MM;
    let ey = expected_mm.1 * UNITS_PER_MM;
    ((point.x as f64 - ex).abs() <= tolerance_units)
        && ((point.y as f64 - ey).abs() <= tolerance_units)
}

fn point_near_any_vertex(loop_points: &[Point2], expected_mm: (f64, f64), tol: f64) -> bool {
    loop_points.iter().any(|p| approx(*p, expected_mm, tol))
}

fn pair_distance_sq(a: Point2, b: Point2) -> i128 {
    let dx = (a.x - b.x) as i128;
    let dy = (a.y - b.y) as i128;
    dx * dx + dy * dy
}

fn hexagon_vertices(center_mm: (f64, f64), radius_mm: f64) -> Vec<(f64, f64)> {
    (0..6)
        .map(|i| {
            let angle = i as f64 * std::f64::consts::PI / 3.0;
            (
                center_mm.0 + radius_mm * angle.cos(),
                center_mm.1 + radius_mm * angle.sin(),
            )
        })
        .collect()
}

fn distance_to_segment_mm(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let vx = b.0 - a.0;
    let vy = b.1 - a.1;
    let wx = p.0 - a.0;
    let wy = p.1 - a.1;
    let len2 = vx * vx + vy * vy;
    let t = if len2 == 0.0 {
        0.0
    } else {
        ((wx * vx + wy * vy) / len2).clamp(0.0, 1.0)
    };
    let cx = a.0 + t * vx;
    let cy = a.1 + t * vy;
    ((p.0 - cx).powi(2) + (p.1 - cy).powi(2)).sqrt()
}

fn near_boundary(point: Point2, min_mm: f64, max_mm: f64, tol_mm: f64) -> bool {
    let x = units_to_mm(point.x) as f64;
    let y = units_to_mm(point.y) as f64;
    (x - min_mm).abs() <= tol_mm
        || (x - max_mm).abs() <= tol_mm
        || (y - min_mm).abs() <= tol_mm
        || (y - max_mm).abs() <= tol_mm
}

fn point_in_expolygons(point: Point2, polys: &[ExPolygon], tol_units: f64) -> bool {
    let px = point.x as f64;
    let py = point.y as f64;
    polys.iter().any(|expoly| {
        let ring_contains = |ring: &[Point2], is_contour: bool| -> bool {
            let mut inside = false;
            let n = ring.len();
            for i in 0..n {
                let a = ring[i];
                let b = ring[(i + 1) % n];
                let ax = a.x as f64;
                let ay = a.y as f64;
                let bx = b.x as f64;
                let by = b.y as f64;
                let dx = bx - ax;
                let dy = by - ay;
                let cross = (px - ax) * dy - (py - ay) * dx;
                let seg_len = dx.hypot(dy).max(1.0);
                let on_segment = cross.abs() <= tol_units * seg_len
                    && px >= ax.min(bx) - tol_units
                    && px <= ax.max(bx) + tol_units
                    && py >= ay.min(by) - tol_units
                    && py <= ay.max(by) + tol_units;
                if on_segment && is_contour {
                    return true;
                }
                if (ay > py) != (by > py) {
                    let x_int = ax + (py - ay) * dx / dy;
                    if px < x_int {
                        inside = !inside;
                    }
                }
            }
            inside
        };
        if !ring_contains(&expoly.contour.points, true) {
            return false;
        }
        for hole in &expoly.holes {
            if ring_contains(&hole.points, false) {
                return false;
            }
        }
        true
    })
}

fn ring_area_units2(points: &[Point2]) -> f64 {
    let mut acc = 0.0_f64;
    for i in 0..points.len() {
        let a = points[i];
        let b = points[(i + 1) % points.len()];
        acc += (a.x as f64) * (b.y as f64) - (b.x as f64) * (a.y as f64);
    }
    acc / 2.0
}

fn expolygon_area_mm2(polys: &[ExPolygon]) -> f64 {
    let units2 = polys
        .iter()
        .map(|e| {
            let mut a = ring_area_units2(&e.contour.points).abs();
            for hole in &e.holes {
                a -= ring_area_units2(&hole.points).abs();
            }
            a
        })
        .sum::<f64>();
    units2 / (UNITS_PER_MM * UNITS_PER_MM)
}

fn assert_loop_closed_and_non_degenerate(loop_points: &[Point2]) {
    assert!(loop_points.len() >= 4);
    assert_eq!(
        loop_points.first(),
        loop_points.last(),
        "loop must be closed"
    );
    for pair in loop_points.windows(2) {
        assert_ne!(
            pair[0], pair[1],
            "loop must not contain a zero-length segment"
        );
    }
}

fn segments_intersect(a: Point2, b: Point2, c: Point2, d: Point2) -> bool {
    let orient = |p: Point2, q: Point2, r: Point2| -> i128 {
        let pqx = (q.x - p.x) as i128;
        let pqy = (q.y - p.y) as i128;
        let prx = (r.x - p.x) as i128;
        let pry = (r.y - p.y) as i128;
        pqx * pry - pqy * prx
    };
    let o1 = orient(a, b, c);
    let o2 = orient(a, b, d);
    let o3 = orient(c, d, a);
    let o4 = orient(c, d, b);
    ((o1 > 0 && o2 < 0) || (o1 < 0 && o2 > 0)) && ((o3 > 0 && o4 < 0) || (o3 < 0 && o4 > 0))
}

fn assert_loop_simple(loop_points: &[Point2]) {
    let n = loop_points.len() - 1; // closed seam duplicate excluded as a vertex
    assert!(n >= 3);
    for i in 0..n {
        for j in (i + 1)..n {
            if j == i + 1 || (i == 0 && j == n - 1) {
                continue;
            }
            assert!(
                !segments_intersect(
                    loop_points[i],
                    loop_points[i + 1],
                    loop_points[j],
                    loop_points[j + 1],
                ),
                "loop self-intersects between segments {i} and {j}"
            );
        }
    }
}

fn offset_region(region: &ExPolygon, delta_mm: f32) -> Vec<ExPolygon> {
    offset_with_miter_limit(
        std::slice::from_ref(region),
        delta_mm,
        OffsetJoinType::Miter,
        ORCA_DEFAULT_MITER_LIMIT as f32,
        0.0,
    )
}

fn loop_trim_band(loops: &[Vec<Point2>]) -> Vec<ExPolygon> {
    offset_polylines(
        loops,
        (CIRCLE_RADIUS_MM as f32) * 1.1,
        OffsetJoinType::Square,
    )
}

#[test]
fn square_region_loop_shape() {
    let region = square(-0.2, 19.8);
    let result = contact_loops_with_centers(&[region.clone()], WIDTH_MM, MARGIN_MM);
    let contact = &result.0;
    let centers = &result.1;
    assert_eq!(contact.loops.len(), 1, "exactly one closed loop");
    let loop_points = &contact.loops[0];
    assert_loop_closed_and_non_degenerate(loop_points);
    assert_loop_simple(loop_points);

    // Canonical Clipper `offset_ex` emits the inset square starting at
    // (19.6, 19.6) and walking CCW, so the four stamps land at
    // (19.6,19.6), (17.8,19.6), (0,19.6), (0,0) (see module docs / Deviations).
    assert_eq!(centers.len(), 1);
    let placed = &centers[0];
    assert_eq!(
        placed.len(),
        4,
        "coarse square gets four stamps: {placed:?}"
    );
    let expected_centers = [(19.6, 19.6), (17.8, 19.6), (0.0, 19.6), (0.0, 0.0)];
    for (actual, expected) in placed.iter().zip(expected_centers) {
        assert!(
            approx(*actual, expected, 1.0),
            "stamp centre {actual:?} != {expected:?} mm within 1 unit"
        );
    }

    // Hexagon boundary points on each of the four stamps appear on the loop.
    let expected_hex_points: &[(f64, f64)] = &[
        // top-right corner (19.6, 19.6)
        (19.6, 19.6 - HEX_APOTHEM_MM),
        (19.3, 19.6 - HEX_APOTHEM_MM),
        (19.0, 19.6),
        // top-edge stamp (17.8, 19.6)
        (18.4, 19.6),
        (18.1, 19.6 - HEX_APOTHEM_MM),
        (17.5, 19.6 - HEX_APOTHEM_MM),
        (17.2, 19.6),
        // top-left corner (0, 19.6)
        (0.6, 19.6),
        (0.3, 19.6 - HEX_APOTHEM_MM),
        (0.0, 19.6 - HEX_APOTHEM_MM),
        // bottom-left corner (0, 0)
        (0.6, 0.0),
        (0.3, HEX_APOTHEM_MM),
        (0.0, HEX_APOTHEM_MM),
    ];
    for expected in expected_hex_points {
        assert!(
            point_near_any_vertex(loop_points, *expected, 1.0),
            "expected hexagon boundary vertex {expected:?} missing from loop {loop_points:?}"
        );
    }

    // Every loop vertex is explained by the domain boundary or one of the
    // four expected hexagons — no extra fifth stamp.
    let hexagons: Vec<Vec<(f64, f64)>> = expected_centers
        .iter()
        .map(|center| hexagon_vertices(*center, CIRCLE_RADIUS_MM))
        .collect();
    for point in loop_points {
        let mm = (units_to_mm(point.x) as f64, units_to_mm(point.y) as f64);
        let on_domain = near_boundary(*point, 0.0, 19.6, 0.001);
        let on_hexagon = hexagons.iter().any(|hex| {
            (0..6).any(|i| distance_to_segment_mm(mm, hex[i], hex[(i + 1) % 6]) <= 0.001)
        });
        assert!(
            on_domain || on_hexagon,
            "loop vertex {mm:?} is not explained by the four expected stamps"
        );
    }

    // Every loop vertex lies inside offset(region, 1.5 mm).
    let expanded = offset_region(&region, MARGIN_MM);
    for point in loop_points {
        assert!(
            point_in_expolygons(*point, &expanded, 2.0),
            "loop vertex {point:?} outside the 1.5 mm clip region"
        );
    }

    // Canonical `union_ex` strips collinear vertices, so the segmented square's
    // inset domain is the same 4-vertex square and gets the same four stamps
    // (see Deviations: the packet's >4 expectation on collinear subdivision
    // contradicts canonical Clipper union simplification).
    let segmented = contact_loops_with_centers(&[segmented_inset_square()], WIDTH_MM, MARGIN_MM);
    assert_eq!(
        segmented.1.first().map(Vec::len),
        Some(4),
        "collinear subdivision collapses in canonical union_ex/offset"
    );

    // A genuinely polygonal (non-collinear) fine contour gets more than four
    // stamps, at most first vertex + one per walked segment, pairwise separated
    // by at least circle_distance - 1 unit.
    let sides = 32usize;
    let polygon = regular_polygon(10.0, 10.0, sides);
    let fine = contact_loops_with_centers(&[polygon.clone()], WIDTH_MM, MARGIN_MM);
    assert_eq!(fine.0.loops.len(), 1, "fine contour yields one loop");
    assert_loop_closed_and_non_degenerate(&fine.0.loops[0]);
    assert_loop_simple(&fine.0.loops[0]);
    let fine_centers = &fine.1[0];
    assert!(
        fine_centers.len() > 4,
        "finer contour must place more stamps than the coarse square, got {}",
        fine_centers.len()
    );
    assert!(
        fine_centers.len() <= 40,
        "at most 40 stamps, got {}",
        fine_centers.len()
    );
    let min_separation_units = (CIRCLE_DISTANCE_MM * UNITS_PER_MM - 1.0) as i128;
    let min_separation_sq = min_separation_units * min_separation_units;
    for i in 0..fine_centers.len() {
        for j in (i + 1)..fine_centers.len() {
            let d2 = pair_distance_sq(fine_centers[i], fine_centers[j]);
            assert!(
                d2 >= min_separation_sq,
                "centres {:?} and {:?} are closer than circle_distance - 1 unit",
                fine_centers[i],
                fine_centers[j]
            );
        }
    }
    let fine_expanded = offset_region(&polygon, MARGIN_MM);
    for point in &fine.0.loops[0] {
        assert!(
            point_in_expolygons(*point, &fine_expanded, 2.0),
            "fine loop vertex {point:?} outside the 1.5 mm clip region"
        );
    }
}

#[test]
fn narrow_island_yields_no_loop() {
    // An island narrower than 2 * circle_radius (1.2 mm at w = 0.4) whose
    // inset domain is fully consumed by the placed hexagon yields zero loops,
    // and the plain fill area (residual == input) is unchanged.
    let narrow = rect(0.0, 0.0, 0.5, 0.5);
    let narrow_result = contact_loops(&[narrow.clone()], WIDTH_MM, MARGIN_MM);
    assert!(
        narrow_result.loops.is_empty(),
        "a 0.5 mm square leaves no loop after stamping, got {:?}",
        narrow_result.loops
    );
    assert!(
        (expolygon_area_mm2(&narrow_result.residual) - 0.25).abs() < 1e-6,
        "plain fill residual must preserve the narrow island area"
    );

    // A hole-free island whose inset domain is empty yields zero loops and no
    // panic. Canonical residual is `diff(regions, offset(empty, ...))` = the
    // input regions, not an empty set (see Deviations).
    let tiny = rect(0.0, 0.0, 0.3, 0.3);
    let tiny_result = contact_loops(&[tiny.clone()], WIDTH_MM, MARGIN_MM);
    assert!(tiny_result.loops.is_empty());
    assert!(
        !tiny_result.residual.is_empty(),
        "canonical residual preserves the input island when no loops exist"
    );
    assert!(
        (expolygon_area_mm2(&tiny_result.residual) - 0.09).abs() < 1e-6,
        "empty-inset residual must equal the input island area"
    );

    // Canonical control (packet Deviation): a 1.0 mm × 10 mm strip is narrower
    // than 2 * circle_radius, yet canonical LoopInterfaceProcessor::generate
    // emits one closed (non-self-intersecting) loop because there is no width
    // guard in canonical. The kernel ports that behaviour.
    let strip = rect(0.0, 0.0, 10.0, 1.0);
    let strip_result = contact_loops(&[strip], WIDTH_MM, MARGIN_MM);
    assert_eq!(
        strip_result.loops.len(),
        1,
        "canonical 1.0 mm strip emits one closed contact loop"
    );
    assert_loop_closed_and_non_degenerate(&strip_result.loops[0]);
    assert_loop_simple(&strip_result.loops[0]);
}

#[test]
fn residual_and_loop_band_do_not_overlap() {
    let region = square(-0.2, 19.8);
    let result = contact_loops(&[region.clone()], WIDTH_MM, MARGIN_MM);
    assert_eq!(result.loops.len(), 1);
    let trim = loop_trim_band(&result.loops);
    assert!(!trim.is_empty());

    let overlap = intersection_ex(&result.residual, &trim);
    let overlap_area = expolygon_area_mm2(&overlap);
    assert!(
        overlap_area < 1e-4,
        "residual and loop trim band must not overlap, got {overlap_area} mm^2"
    );

    let residual_outside = difference_ex(&result.residual, &trim);
    let residual_area = expolygon_area_mm2(&result.residual);
    let outside_area = expolygon_area_mm2(&residual_outside);
    assert!((residual_area - outside_area).abs() < 1e-6);
    let region_area = expolygon_area_mm2(&[region]);
    assert!(
        residual_area > 0.5 * region_area && residual_area < region_area,
        "residual must be a trimmed subset that still keeps the interior fill \
         (residual {residual_area} mm^2 of {region_area} mm^2)"
    );
}
