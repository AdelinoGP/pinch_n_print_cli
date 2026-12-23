//! Registry-backed differential property for the exact support-overlap
//! certificate (`H-SUPPORT-OVERLAP`).
//!
//! The subject is `PreparedOverlap::overlaps`; the independent oracle is the
//! original Clipper2 intersection in `clipper_positive_overlap`. Every accepted
//! case runs raw-integer geometry scenarios in both directions and must
//! exercise the bounding-box, certificate, and Clipper2 paths plus both overlap
//! outcomes. This makes the coverage witness per-case rather than a hope about
//! random draws.
//!
//! The geometry is deliberately not rectangle-only: concave U-bays, nested
//! holes, chamfered octagons, sheared parallelograms, and slanted wedges
//! exercise Clipper2 `TopX` rounding on diagonal edges and the exact
//! interior-projection distance branch in `point_segment_closer_than`. The
//! `Margin` and `Near` pairs have genuinely overlapping bounding boxes, so
//! they cannot short-circuit on the bounding-box path and must reach
//! `certify_disjoint` (and for `Near`, Clipper2).

use std::cell::Cell;

use proptest::prelude::*;
use proptest::test_runner::{TestCaseError, TestCaseResult};
use slicer_ir::{ExPolygon, Point2, Polygon};
use slicer_sdk::test_support::property_testing::PropertyRun;

use super::{
    certify_disjoint, clipper_positive_overlap, strictly_separated, PreparedOverlap,
    BOUNDARY_MARGIN_UNITS, MAX_CERTIFIED_COORD,
};

const PROPERTY_ID: &str = "H-SUPPORT-OVERLAP";
const TEST_NAME: &str =
    "support_overlap::property_tests::proptest_support_overlap_certificate_matches_clipper";

#[derive(Debug, Default)]
struct Coverage {
    bbox: Cell<usize>,
    certificate: Cell<usize>,
    clipper: Cell<usize>,
    overlap: Cell<usize>,
    disjoint: Cell<usize>,
    scenarios: Cell<u32>,
    bbox_scenarios: Cell<u32>,
    certificate_scenarios: Cell<u32>,
    clipper_scenarios: Cell<u32>,
}

impl Coverage {
    fn record(&self, scenario: Scenario, path: &'static str, overlap: bool) {
        let mask = scenario.bit();
        self.scenarios.set(self.scenarios.get() | mask);
        match path {
            "bbox" => {
                self.bbox.set(self.bbox.get() + 1);
                self.bbox_scenarios.set(self.bbox_scenarios.get() | mask);
            }
            "certificate" => {
                self.certificate.set(self.certificate.get() + 1);
                self.certificate_scenarios
                    .set(self.certificate_scenarios.get() | mask);
            }
            "clipper" => {
                self.clipper.set(self.clipper.get() + 1);
                self.clipper_scenarios
                    .set(self.clipper_scenarios.get() | mask);
            }
            _ => unreachable!("unknown decision path {path}"),
        }
        if overlap {
            self.overlap.set(self.overlap.get() + 1);
        } else {
            self.disjoint.set(self.disjoint.get() + 1);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scenario {
    Separated,
    Margin,
    Near,
    SlantedMargin,
    SlantedSeparated,
    Touching,
    SlantedOverlap,
    Concentric,
    HoleNested,
    Reversed,
    VertexInside,
    Degenerate,
    BeyondCoordinate,
    LargeMagnitude,
}

impl Scenario {
    const ALL: [Self; 14] = [
        Self::Separated,
        Self::Margin,
        Self::Near,
        Self::SlantedMargin,
        Self::SlantedSeparated,
        Self::Touching,
        Self::SlantedOverlap,
        Self::Concentric,
        Self::HoleNested,
        Self::Reversed,
        Self::VertexInside,
        Self::Degenerate,
        Self::BeyondCoordinate,
        Self::LargeMagnitude,
    ];
    const ALL_MASK: u32 = (1 << Self::ALL.len()) - 1;

    fn bit(self) -> u32 {
        1 << self as u32
    }

    /// Expected `(decision path, positive overlap)` for this scenario. Pinning
    /// both makes a geometry drift that stops exercising a path fail loudly
    /// instead of silently becoming another bounding-box witness.
    fn expectation(self) -> (&'static str, bool) {
        match self {
            Self::Separated => ("bbox", false),
            Self::Margin => ("certificate", false),
            Self::Near => ("clipper", false),
            Self::SlantedMargin => ("certificate", false),
            Self::SlantedSeparated => ("certificate", false),
            Self::Touching => ("clipper", false),
            Self::SlantedOverlap => ("clipper", true),
            Self::Concentric => ("clipper", true),
            Self::HoleNested => ("certificate", false),
            Self::Reversed => ("clipper", true),
            Self::VertexInside => ("clipper", true),
            Self::Degenerate => ("clipper", false),
            Self::BeyondCoordinate => ("clipper", true),
            Self::LargeMagnitude => ("certificate", false),
        }
    }

    /// Every scenario except the explicit bounding-box separation case must
    /// have overlapping operands' bounds, so no other scenario may be decided
    /// by `strictly_separated`.
    fn bbox_must_overlap(self) -> bool {
        self != Self::Separated
    }

    fn pair(self, case: &OverlapCase) -> (ExPolygon, ExPolygon) {
        let w = case.width;
        let h = case.height;
        let vertices = case.vertices;
        let reverse = case.reverse;
        let margin = BOUNDARY_MARGIN_UNITS;
        let k = ((w.min(h) - 8) / 4).max(4);
        let (a, b) = match self {
            Self::Separated => (
                rectangle(0, 0, w, h, vertices, case.rings, reverse),
                rectangle(
                    w + margin + 1,
                    0,
                    2 * w + margin + 1,
                    h,
                    vertices,
                    1,
                    reverse,
                ),
            ),
            Self::Margin => u_bay_and_tooth(w, h, vertices, reverse),
            Self::Near => slanted_wedges(k, case.near_gap, reverse),
            Self::SlantedMargin => slanted_wedges(k, margin, reverse),
            Self::SlantedSeparated => slanted_wedges(k, margin + 2, reverse),
            Self::Touching => slanted_wedges(k, 0, reverse),
            Self::SlantedOverlap => slanted_wedges(k, -(k / 2).max(1), reverse),
            Self::Concentric => concentric_chamfered(w, h, reverse),
            Self::HoleNested => hole_nested_chamfered(w, h, vertices, reverse),
            Self::Reversed => reversed_sheared_parallelograms(w, h),
            Self::VertexInside => vertex_inside_chamfered(w, h, vertices, reverse),
            Self::Degenerate => (
                ExPolygon {
                    contour: polygon(vec![(0, 0), (w, 0)]),
                    holes: Vec::new(),
                },
                rectangle(0, 0, w, h, vertices, 1, reverse),
            ),
            Self::BeyondCoordinate => (
                rectangle(0, 0, w, h, vertices, 1, reverse),
                rectangle(w / 2, 0, w + w / 2, h, vertices, 1, reverse),
            ),
            Self::LargeMagnitude => large_magnitude_pair(w, h),
        };
        match self {
            Self::BeyondCoordinate => {
                // Ignore the random translation for this one guard case so
                // every x coordinate is provably outside the certificate's
                // domain.
                let dx = MAX_CERTIFIED_COORD + 1;
                (shifted(&a, dx, case.dy), shifted(&b, dx, case.dy))
            }
            Self::LargeMagnitude => (a, b),
            _ => (shifted(&a, case.dx, case.dy), shifted(&b, case.dx, case.dy)),
        }
    }
}

#[derive(Debug, Clone)]
struct OverlapCase {
    dx: i64,
    dy: i64,
    width: i64,
    height: i64,
    near_gap: i64,
    vertices: usize,
    rings: usize,
    reverse: bool,
}

#[derive(Clone, Copy)]
struct Limits {
    max_rings: usize,
    max_vertices: usize,
    max_abs_units: i64,
    max_near_contact_units: i64,
}

fn limits(run: &PropertyRun) -> Limits {
    let max_rings = usize::try_from(run.bound("max_rings").expect("max_rings bound"))
        .expect("max_rings fits usize");
    let max_vertices = usize::try_from(
        run.bound("max_vertices_per_ring")
            .expect("max_vertices_per_ring bound"),
    )
    .expect("max_vertices_per_ring fits usize");
    let max_abs_units = i64::try_from(run.bound("max_abs_units").expect("max_abs_units bound"))
        .expect("max_abs_units fits i64");
    let max_near_contact_units = i64::try_from(
        run.bound("max_near_contact_units")
            .expect("max_near_contact_units bound"),
    )
    .expect("max_near_contact_units fits i64");
    assert!(max_rings >= 2, "hole-nested scenario needs two rings");
    assert!(max_vertices >= 4, "rectangle scenarios need four vertices");
    assert!(max_abs_units >= 1024, "translation domain is too small");
    assert!(max_near_contact_units >= 1, "near-contact domain is empty");
    Limits {
        max_rings,
        max_vertices,
        max_abs_units,
        max_near_contact_units,
    }
}

fn case_strategy(limits: Limits) -> BoxedStrategy<OverlapCase> {
    // Scale translations across the full registered domain so the certificate
    // sees large offsets instead of a small fixed box around the origin.
    let translation = limits.max_abs_units;
    let min_size = limits.max_vertices as i64 + 32 + 8 * limits.max_rings as i64;
    let max_near = limits.max_near_contact_units.min(3);
    (
        -translation..=translation,
        -translation..=translation,
        min_size..min_size + 64,
        min_size..min_size + 64,
        1..=max_near,
        4..=limits.max_vertices,
        1..=limits.max_rings,
        any::<bool>(),
    )
        .prop_map(
            |(dx, dy, width, height, near_gap, vertices, rings, reverse)| OverlapCase {
                dx,
                dy,
                width,
                height,
                near_gap,
                vertices,
                rings,
                reverse,
            },
        )
        .boxed()
}

fn polygon(points: Vec<(i64, i64)>) -> Polygon {
    Polygon {
        points: points.into_iter().map(|(x, y)| Point2 { x, y }).collect(),
    }
}

fn triangle(points: Vec<(i64, i64)>) -> ExPolygon {
    ExPolygon {
        contour: polygon(points),
        holes: Vec::new(),
    }
}

fn rectangle_points(
    x0: i64,
    y0: i64,
    x1: i64,
    y1: i64,
    vertices: usize,
    reverse: bool,
) -> Vec<(i64, i64)> {
    assert!(vertices >= 4);
    let extra = vertices - 4;
    assert!(
        x1 - x0 > extra as i64 + 1 && y1 > y0,
        "rectangle is too small for {vertices} distinct vertices"
    );
    let mut points = Vec::with_capacity(vertices);
    points.push((x0, y0));
    for index in 1..=extra {
        let x = x0 + (x1 - x0) * index as i64 / (extra as i64 + 1);
        points.push((x, y0));
    }
    points.push((x1, y0));
    points.push((x1, y1));
    points.push((x0, y1));
    if reverse {
        points.reverse();
    }
    points
}

fn rectangle(
    x0: i64,
    y0: i64,
    x1: i64,
    y1: i64,
    vertices: usize,
    rings: usize,
    reverse: bool,
) -> ExPolygon {
    assert!(rings >= 1);
    let holes = (0..rings - 1)
        .map(|index| {
            let hx0 = x0 + 8 + 8 * index as i64;
            let hy0 = y0 + 8;
            polygon(rectangle_points(hx0, hy0, hx0 + 4, hy0 + 4, 4, !reverse))
        })
        .collect();
    ExPolygon {
        contour: polygon(rectangle_points(x0, y0, x1, y1, vertices, reverse)),
        holes,
    }
}

/// Concave U-bay with a tooth nested in its open bay. The tooth's sides sit
/// exactly `BOUNDARY_MARGIN_UNITS` from both bay walls; the bounding boxes
/// overlap (the tooth is inside the U's box), so `certify_disjoint` must do
/// the work.
fn u_bay_and_tooth(w: i64, h: i64, vertices: usize, reverse: bool) -> (ExPolygon, ExPolygon) {
    let margin = BOUNDARY_MARGIN_UNITS;
    let arm = (w / 5).max(8);
    let base = (h / 5).max(8);
    let x0 = arm + margin;
    let x1 = w - arm - margin;
    let y0 = base + margin + 1;
    let y1 = h - margin - 1;
    assert!(
        x1 > x0 + vertices as i64 + 2 && y1 > y0,
        "U-bay is too small for the tooth: w={w}, h={h}, vertices={vertices}"
    );
    let mut u_points = vec![
        (0, 0),
        (w, 0),
        (w, h),
        (w - arm, h),
        (w - arm, base),
        (arm, base),
        (arm, h),
        (0, h),
    ];
    if reverse {
        u_points.reverse();
    }
    let u = ExPolygon {
        contour: polygon(u_points),
        holes: Vec::new(),
    };
    let tooth = rectangle(x0, y0, x1, y1, vertices, 1, reverse);
    (u, tooth)
}

/// Two complementary right triangles sharing a `(3, 4, 5)` diagonal direction.
/// Translating the lower-right triangle by `shift * (2, 1)` moves its
/// hypotenuse by exactly `shift` units of perpendicular distance (the
/// `(2, 1)` vector has normal component `1` against a `(3, 4)` edge).
fn slanted_wedges(k: i64, shift: i64, reverse: bool) -> (ExPolygon, ExPolygon) {
    assert!(k > 0);
    let mut a_points = vec![(0, 0), (3 * k, 4 * k), (0, 4 * k)];
    let mut b_points = vec![
        (2 * shift, shift),
        (3 * k + 2 * shift, shift),
        (3 * k + 2 * shift, 4 * k + shift),
    ];
    if reverse {
        a_points.reverse();
        b_points.reverse();
    }
    (triangle(a_points), triangle(b_points))
}

fn chamfered_points(x0: i64, y0: i64, x1: i64, y1: i64, c: i64) -> Vec<(i64, i64)> {
    assert!(
        c > 0 && 2 * c < x1 - x0 && 2 * c < y1 - y0,
        "chamfer {c} too large for box ({x0},{y0})-({x1},{y1})"
    );
    vec![
        (x0 + c, y0),
        (x1 - c, y0),
        (x1, y0 + c),
        (x1, y1 - c),
        (x1 - c, y1),
        (x0 + c, y1),
        (x0, y1 - c),
        (x0, y0 + c),
    ]
}

fn chamfered(x0: i64, y0: i64, x1: i64, y1: i64, c: i64, reverse: bool) -> ExPolygon {
    let mut points = chamfered_points(x0, y0, x1, y1, c);
    if reverse {
        points.reverse();
    }
    ExPolygon {
        contour: polygon(points),
        holes: Vec::new(),
    }
}

/// Nested chamfered octagons: genuinely overlapping bboxes and positive-area
/// overlap decided by Clipper2.
fn concentric_chamfered(w: i64, h: i64, reverse: bool) -> (ExPolygon, ExPolygon) {
    let c = (w.min(h) / 8).max(2);
    let outer = chamfered(0, 0, w, h, c, reverse);
    let c_inner = (w.min(h) / 16).max(2);
    let inner = chamfered(w / 4, h / 4, 3 * w / 4, 3 * h / 4, c_inner, reverse);
    (outer, inner)
}

/// Chamfered outer octagon with a rectangular hole; the inner chamfered-inset
/// rectangle sits `margin + 1` units inside every hole edge, so the
/// certificate proves disjointness with overlapping bounds.
fn hole_nested_chamfered(w: i64, h: i64, vertices: usize, reverse: bool) -> (ExPolygon, ExPolygon) {
    let c = (w.min(h) / 8).max(2);
    let mut outer_points = chamfered_points(0, 0, w, h, c);
    if reverse {
        outer_points.reverse();
    }
    let hx0 = w / 4;
    let hx1 = 3 * w / 4;
    let hy0 = h / 4;
    let hy1 = 3 * h / 4;
    let hole = polygon(rectangle_points(hx0, hy0, hx1, hy1, 4, !reverse));
    let outer = ExPolygon {
        contour: polygon(outer_points),
        holes: vec![hole],
    };
    let gap = BOUNDARY_MARGIN_UNITS + 1;
    let inner = rectangle(
        hx0 + gap,
        hy0 + gap,
        hx1 - gap,
        hy1 - gap,
        vertices,
        1,
        reverse,
    );
    (outer, inner)
}

/// Sheared parallelograms with one contour reversed (CW) and a positive-area
/// overlap, exercising non-rectilinear edges and reversed ring orientation.
fn reversed_sheared_parallelograms(w: i64, h: i64) -> (ExPolygon, ExPolygon) {
    let shear = (w / 4).max(1);
    let mut a_points = vec![(shear, 0), (w, 0), (w - shear, h), (0, h)];
    a_points.reverse();
    let x = shear;
    let b_points = vec![(x + shear, 0), (x + w, 0), (x + w - shear, h), (x, h)];
    (triangle(a_points), triangle(b_points))
}

/// Chamfered octagon with a slanted triangular wedge poking one vertex inside
/// the octagon's right edge: overlapping bounds and positive-area overlap.
fn vertex_inside_chamfered(
    w: i64,
    h: i64,
    vertices: usize,
    reverse: bool,
) -> (ExPolygon, ExPolygon) {
    let c = (w.min(h) / 8).max(2);
    let a = chamfered(0, 0, w, h, c, reverse);
    let vw = (vertices as i64 + 2).max(9);
    let vh = (vertices as i64 + 2).max(8);
    let mut b_points = vec![(w - 2, h / 2), (w + vw, h / 2 - vh), (w + vw, h / 2 + vh)];
    if reverse {
        b_points.reverse();
    }
    (a, triangle(b_points))
}

/// Large-magnitude certificate cases near `MAX_CERTIFIED_COORD`: a giant
/// triangle spans nearly the whole certificate domain and a small rectangle
/// sits in its upper-left corner outside the triangle, far from every edge.
/// Their bounds overlap, every coordinate stays within `|coord| <=
/// MAX_CERTIFIED_COORD`, and the exact `i128` distance products approach the
/// top of the integer range.
fn large_magnitude_pair(w: i64, h: i64) -> (ExPolygon, ExPolygon) {
    let m = MAX_CERTIFIED_COORD - 10_000;
    assert!(m > 0);
    let a = triangle(vec![(-m, -m), (m, -m), (m, m)]);
    let bw = (w / 8).max(8);
    let bh = (h / 8).max(8);
    let x0 = -m + 1_000;
    let y1 = m - 1_000;
    let b = rectangle(x0, y1 - bh, x0 + bw, y1, 4, 1, false);
    (a, b)
}

fn shifted(poly: &ExPolygon, dx: i64, dy: i64) -> ExPolygon {
    fn shift_ring(ring: &Polygon, dx: i64, dy: i64) -> Polygon {
        Polygon {
            points: ring
                .points
                .iter()
                .map(|point| Point2 {
                    x: point.x + dx,
                    y: point.y + dy,
                })
                .collect(),
        }
    }
    ExPolygon {
        contour: shift_ring(&poly.contour, dx, dy),
        holes: poly
            .holes
            .iter()
            .map(|ring| shift_ring(ring, dx, dy))
            .collect(),
    }
}

fn decision_path(a: &PreparedOverlap<'_>, b: &PreparedOverlap<'_>) -> &'static str {
    if let (Some(a_bounds), Some(b_bounds)) = (a.bounds, b.bounds) {
        if strictly_separated(a_bounds, b_bounds) {
            return "bbox";
        }
    }
    match (a.chunked(), b.chunked()) {
        (Some(a_chunked), Some(b_chunked)) if certify_disjoint(a_chunked, b_chunked) => {
            "certificate"
        }
        _ => "clipper",
    }
}

fn check_pair(
    scenario: Scenario,
    a: &ExPolygon,
    b: &ExPolygon,
    coverage: &Coverage,
    seen: &mut u32,
) -> TestCaseResult {
    *seen |= scenario.bit();
    let prepared_a = PreparedOverlap::new(a);
    let prepared_b = PreparedOverlap::new(b);
    let (expected_path, expected_overlap) = scenario.expectation();

    if scenario.bbox_must_overlap() {
        match (prepared_a.bounds, prepared_b.bounds) {
            (Some(a_bounds), Some(b_bounds)) if !strictly_separated(a_bounds, b_bounds) => {}
            bounds => {
                return Err(TestCaseError::fail(format!(
                    "{scenario:?}: scenario bounds must overlap (got {bounds:?}); a={a:?}; b={b:?}"
                )));
            }
        }
    }

    let want_ab = clipper_positive_overlap(a, b);
    if want_ab != expected_overlap {
        return Err(TestCaseError::fail(format!(
            "{scenario:?}: geometry drifted from expected overlap {expected_overlap}, Clipper2 said {want_ab}; a={a:?}; b={b:?}"
        )));
    }
    let path_ab = decision_path(&prepared_a, &prepared_b);
    if path_ab != expected_path {
        return Err(TestCaseError::fail(format!(
            "{scenario:?}: expected decision path {expected_path}, got {path_ab}; a={a:?}; b={b:?}"
        )));
    }
    let got_ab = prepared_a.overlaps(&prepared_b);
    if got_ab != want_ab {
        return Err(TestCaseError::fail(format!(
            "{scenario:?}: prepared/Clipper2 mismatch: got {got_ab}, want {want_ab}; a={a:?}; b={b:?}"
        )));
    }
    let want_ba = clipper_positive_overlap(b, a);
    let got_ba = prepared_b.overlaps(&prepared_a);
    if got_ba != want_ba {
        return Err(TestCaseError::fail(format!(
            "{scenario:?}: reverse prepared/Clipper2 mismatch: got {got_ba}, want {want_ba}; a={a:?}; b={b:?}"
        )));
    }
    let path_ba = decision_path(&prepared_b, &prepared_a);
    if path_ba != expected_path {
        return Err(TestCaseError::fail(format!(
            "{scenario:?}: reverse expected decision path {expected_path}, got {path_ba}; a={a:?}; b={b:?}"
        )));
    }

    coverage.record(scenario, path_ab, want_ab);
    coverage.record(scenario, path_ba, want_ba);
    Ok(())
}

fn check_case(case: &OverlapCase, coverage: &Coverage) -> TestCaseResult {
    let before = (
        coverage.bbox.get(),
        coverage.certificate.get(),
        coverage.clipper.get(),
    );
    let mut seen = 0;
    for scenario in Scenario::ALL {
        let (a, b) = scenario.pair(case);
        check_pair(scenario, &a, &b, coverage, &mut seen)?;
    }
    if seen != Scenario::ALL_MASK {
        return Err(TestCaseError::fail(format!(
            "case {case:?} did not execute every scenario: mask {seen:#x}"
        )));
    }
    let after = (
        coverage.bbox.get(),
        coverage.certificate.get(),
        coverage.clipper.get(),
    );
    if after.0 == before.0 || after.1 == before.1 || after.2 == before.2 {
        return Err(TestCaseError::fail(format!(
            "case {case:?} was not decided through bbox, certificate, and Clipper2: before={before:?}, after={after:?}"
        )));
    }
    Ok(())
}

#[test]
fn proptest_support_overlap_certificate_matches_clipper() {
    let run = PropertyRun::new(PROPERTY_ID, TEST_NAME).expect("H-SUPPORT-OVERLAP context");
    let limits = limits(&run);
    let coverage = Coverage::default();
    let strategy = case_strategy(limits);
    run.check(&strategy, |case, _guard| check_case(&case, &coverage))
        .expect("H-SUPPORT-OVERLAP prepared/Clipper2 differential");

    assert!(coverage.bbox.get() > 0, "bounding-box path is vacuous");
    assert!(
        coverage.certificate.get() > 0,
        "certificate path is vacuous"
    );
    assert!(coverage.clipper.get() > 0, "Clipper2 path is vacuous");
    assert!(
        coverage.overlap.get() > 0,
        "positive-overlap arm is vacuous"
    );
    assert!(coverage.disjoint.get() > 0, "disjoint arm is vacuous");
    assert_eq!(coverage.scenarios.get(), Scenario::ALL_MASK);

    // The bbox path is exercised only by the deliberately separated pair;
    // Margin and Near (and every overlapping-bbox scenario) must never
    // short-circuit on `strictly_separated`.
    assert_eq!(
        coverage.bbox_scenarios.get(),
        Scenario::Separated.bit(),
        "only the Separated scenario may decide via bbox"
    );
    let overlapping_scenarios = Scenario::ALL_MASK & !Scenario::Separated.bit();
    assert_eq!(
        coverage.bbox_scenarios.get() & overlapping_scenarios,
        0,
        "an overlapping-bbox scenario was decided by the bbox fast path"
    );
    assert_eq!(
        coverage.certificate_scenarios.get() & (Scenario::Margin.bit() | Scenario::Near.bit()),
        Scenario::Margin.bit(),
        "Margin must reach certify_disjoint and prove disjointness; Near must not take the certificate"
    );
    let required_certificate = Scenario::Margin.bit()
        | Scenario::SlantedMargin.bit()
        | Scenario::SlantedSeparated.bit()
        | Scenario::HoleNested.bit()
        | Scenario::LargeMagnitude.bit();
    assert_eq!(
        coverage.certificate_scenarios.get() & required_certificate,
        required_certificate,
        "certificate path missed a non-rectilinear/concave/large-magnitude scenario"
    );
    let required_clipper = Scenario::Near.bit()
        | Scenario::Touching.bit()
        | Scenario::SlantedOverlap.bit()
        | Scenario::Concentric.bit()
        | Scenario::Reversed.bit()
        | Scenario::VertexInside.bit()
        | Scenario::Degenerate.bit()
        | Scenario::BeyondCoordinate.bit();
    assert_eq!(
        coverage.clipper_scenarios.get() & required_clipper,
        required_clipper,
        "Clipper2 path missed a near-contact/slanted/overlap scenario"
    );

    println!(
        "H-SUPPORT-OVERLAP coverage: bbox={}, certificate={}, clipper={}, overlap={}, disjoint={}, scenarios={:#x}, bbox_scenarios={:#x}, certificate_scenarios={:#x}, clipper_scenarios={:#x}",
        coverage.bbox.get(),
        coverage.certificate.get(),
        coverage.clipper.get(),
        coverage.overlap.get(),
        coverage.disjoint.get(),
        coverage.scenarios.get(),
        coverage.bbox_scenarios.get(),
        coverage.certificate_scenarios.get(),
        coverage.clipper_scenarios.get()
    );
}
