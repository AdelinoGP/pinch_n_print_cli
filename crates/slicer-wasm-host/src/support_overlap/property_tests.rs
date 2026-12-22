//! Registry-backed differential property for the exact support-overlap
//! certificate (`H-SUPPORT-OVERLAP`).
//!
//! The subject is `PreparedOverlap::overlaps`; the independent oracle is the
//! original Clipper2 intersection in `clipper_positive_overlap`. Every accepted
//! case runs ten raw-integer geometry scenarios in both directions and must
//! exercise the bounding-box, certificate, and Clipper2 paths plus both overlap
//! outcomes. This makes the coverage witness per-case rather than a hope about
//! random draws.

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
}

impl Coverage {
    fn record(&self, scenario: Scenario, path: &'static str, overlap: bool) {
        self.scenarios.set(self.scenarios.get() | scenario.bit());
        match path {
            "bbox" => self.bbox.set(self.bbox.get() + 1),
            "certificate" => self.certificate.set(self.certificate.get() + 1),
            "clipper" => self.clipper.set(self.clipper.get() + 1),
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
    Touching,
    Concentric,
    HoleNested,
    Reversed,
    VertexInside,
    Degenerate,
    BeyondCoordinate,
}

impl Scenario {
    const ALL: [Self; 10] = [
        Self::Separated,
        Self::Margin,
        Self::Near,
        Self::Touching,
        Self::Concentric,
        Self::HoleNested,
        Self::Reversed,
        Self::VertexInside,
        Self::Degenerate,
        Self::BeyondCoordinate,
    ];
    const ALL_MASK: u32 = (1 << Self::ALL.len()) - 1;

    fn bit(self) -> u32 {
        1 << self as u32
    }

    fn pair(self, case: &OverlapCase) -> (ExPolygon, ExPolygon) {
        let w = case.width;
        let h = case.height;
        let vertices = case.vertices;
        let reverse = case.reverse;
        let margin = BOUNDARY_MARGIN_UNITS;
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
            Self::Margin => (
                rectangle(0, 0, w, h, vertices, case.rings, reverse),
                rectangle(w + margin, 0, 2 * w + margin, h, vertices, 1, reverse),
            ),
            Self::Near => (
                rectangle(0, 0, w, h, vertices, case.rings, reverse),
                rectangle(
                    w + case.near_gap,
                    0,
                    2 * w + case.near_gap,
                    h,
                    vertices,
                    1,
                    reverse,
                ),
            ),
            Self::Touching => (
                rectangle(0, 0, w, h, vertices, case.rings, reverse),
                rectangle(w, 0, 2 * w, h, vertices, 1, reverse),
            ),
            Self::Concentric => (
                rectangle(0, 0, w, h, vertices, 1, reverse),
                rectangle(w / 4, h / 4, 3 * w / 4, 3 * h / 4, vertices, 1, reverse),
            ),
            Self::HoleNested => {
                let hx0 = w / 4;
                let hx1 = 3 * w / 4;
                let hy0 = h / 4;
                let hy1 = 3 * h / 4;
                let outer = ExPolygon {
                    contour: polygon(rectangle_points(0, 0, w, h, vertices, reverse)),
                    holes: vec![polygon(rectangle_points(hx0, hy0, hx1, hy1, 4, !reverse))],
                };
                let inner = rectangle(
                    hx0 + margin + 1,
                    hy0 + margin + 1,
                    hx1 - margin - 1,
                    hy1 - margin - 1,
                    vertices,
                    1,
                    reverse,
                );
                (outer, inner)
            }
            Self::Reversed => (
                rectangle(0, 0, w, h, vertices, 1, true),
                rectangle(w / 2, 0, w + w / 2, h, vertices, 1, false),
            ),
            Self::VertexInside => {
                let vw = (vertices as i64 + 2).max(9);
                let vh = (vertices as i64 + 2).max(8);
                (
                    rectangle(0, 0, w, h, vertices, 1, reverse),
                    rectangle(w - 1, h / 2, w - 1 + vw, h / 2 + vh, vertices, 1, reverse),
                )
            }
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
        };
        let dx = if self == Self::BeyondCoordinate {
            // Ignore the random translation for this one guard case so every
            // x coordinate is provably outside the certificate's domain.
            MAX_CERTIFIED_COORD + 1
        } else {
            case.dx
        };
        (shifted(&a, dx, case.dy), shifted(&b, dx, case.dy))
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
    let translation = (limits.max_abs_units / 16).clamp(64, 4096);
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

    let want_ab = clipper_positive_overlap(a, b);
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

    coverage.record(scenario, decision_path(&prepared_a, &prepared_b), want_ab);
    coverage.record(scenario, decision_path(&prepared_b, &prepared_a), want_ba);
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
    println!(
        "H-SUPPORT-OVERLAP coverage: bbox={}, certificate={}, clipper={}, overlap={}, disjoint={}, scenarios={:#x}",
        coverage.bbox.get(),
        coverage.certificate.get(),
        coverage.clipper.get(),
        coverage.overlap.get(),
        coverage.disjoint.get(),
        coverage.scenarios.get()
    );
}
