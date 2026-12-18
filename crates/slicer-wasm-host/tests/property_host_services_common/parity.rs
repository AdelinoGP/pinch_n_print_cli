//! Independent parity model for `H-SIMPLIFY-PARITY`.
//!
//! The contract under test is the branch rule of
//! `slicer_core::polygon_ops::simplify_polygon_mm` as it reaches a guest
//! through the two host-service forms:
//!
//! * `tolerance_mm > 0.0` runs ring Douglas-Peucker; every input vertex must
//!   land within `tolerance_mm + 1` unit of the output ring, and the output
//!   must be a subsequence of the input that starts at the input's first
//!   vertex.
//! * any other tolerance — zero, negative, `-0.0`, `NaN`, `-infinity` — is
//!   the exact collinear drop: repeat-until-stable removal of every vertex
//!   whose cross product with its two current ring neighbours is exactly
//!   zero.
//!
//! Per case the model drives the native SDK arm
//! (`slicer_sdk::host::simplify_polygon` / `simplify_polygon_batch`) and the
//! host WIT impl (`hs::Host::simplify_polygon` / `simplify_polygon_batch`
//! through a `HostExecutionContextBuilder` context) and asserts:
//!
//! * byte-equal singular results and byte-equal batch results across the two
//!   forms;
//! * every batch result equals the singular result for its own item,
//!   positionally, on both forms;
//! * the branch rule above against the independent oracles in this file.
//!
//! The oracles are written from the definitions, not from the production
//! code: [`collinear_drop_model`] re-derives the collinear drop from the
//! cross-product definition, and the positive-tolerance checks use a clamped
//! point-to-segment distance plus an index-subsequence walk. No oracle runs a
//! reference Douglas-Peucker.
//!
//! [`controls_reject_wrong_branches`] runs the same model functions against
//! three deliberate mutants — collinear drop at a positive tolerance, DP with
//! the unclamped infinite-line distance, and a batch returned in reverse
//! order — and proves the oracle rejects each one, so the property cannot be
//! a green that proves nothing.

use proptest::prelude::*;
use proptest::test_runner::TestCaseError;
use slicer_sdk::test_support::property_testing::{CaseGuard, PropertyRun};
use slicer_wasm_host::host::layer::slicer::common::host_services as hs;
use slicer_wasm_host::host::{
    HostExecutionContext, HostExecutionContextBuilder, Point2 as WitPoint2, Polygon as WitPolygon,
};

/// One simplify item: a ring plus its own tolerance.
#[derive(Debug, Clone)]
pub struct Item {
    /// The input ring, in input order.
    pub ring: Vec<(i64, i64)>,
    /// This item's own Douglas-Peucker tolerance in millimetres.
    pub tolerance_mm: f32,
}

/// One generated case: a batch of items, each with its own ring and
/// tolerance, so the per-item tolerance and the input order are both
/// exercised through the batch forms.
#[derive(Debug, Clone)]
pub struct SimplifyCase {
    /// The batch items, in request order.
    pub items: Vec<Item>,
}

/// One side of the parity comparison: the singular and batch forms of one
/// implementation, both reduced to plain coordinate lists so the WIT and IR
/// types compare byte-for-byte.
pub trait SimplifySide {
    /// The singular form on one ring at one tolerance.
    fn singular(&mut self, ring: &[(i64, i64)], tolerance_mm: f32) -> Vec<(i64, i64)>;
    /// The batch form over the whole case, in request order.
    fn batch(&mut self, items: &[Item]) -> Vec<Vec<(i64, i64)>>;
}

/// The native SDK arm: `slicer_sdk::host::simplify_polygon` and
/// `slicer_sdk::host_batch::simplify_polygon_batch`.
#[derive(Default)]
pub struct SdkNative;

impl SimplifySide for SdkNative {
    fn singular(&mut self, ring: &[(i64, i64)], tolerance_mm: f32) -> Vec<(i64, i64)> {
        let polygon = slicer_ir::Polygon {
            points: ring
                .iter()
                .map(|&(x, y)| slicer_ir::Point2 { x, y })
                .collect(),
        };
        let simplified = slicer_sdk::host::simplify_polygon(&polygon, tolerance_mm);
        simplified.points.iter().map(|p| (p.x, p.y)).collect()
    }

    fn batch(&mut self, items: &[Item]) -> Vec<Vec<(i64, i64)>> {
        let requests: Vec<slicer_sdk::host_batch::SimplifyRequest> = items
            .iter()
            .map(|item| slicer_sdk::host_batch::SimplifyRequest {
                polygon: slicer_ir::Polygon {
                    points: item
                        .ring
                        .iter()
                        .map(|&(x, y)| slicer_ir::Point2 { x, y })
                        .collect(),
                },
                tolerance_mm: item.tolerance_mm,
            })
            .collect();
        slicer_sdk::host_batch::simplify_polygon_batch(&requests)
            .iter()
            .map(|polygon| polygon.points.iter().map(|p| (p.x, p.y)).collect())
            .collect()
    }
}

/// The host WIT impl: `hs::Host::simplify_polygon` and
/// `hs::Host::simplify_polygon_batch` driven through a real
/// `HostExecutionContext`, so the assertion covers the WIT types a guest
/// actually receives.
pub struct HostWit {
    ctx: HostExecutionContext,
}

impl HostWit {
    /// Build a side with a fresh execution context.
    pub fn new() -> Self {
        Self {
            ctx: HostExecutionContextBuilder::new("property-host-services", 0.0, 0.0).build(),
        }
    }
}

impl Default for HostWit {
    fn default() -> Self {
        Self::new()
    }
}

impl SimplifySide for HostWit {
    fn singular(&mut self, ring: &[(i64, i64)], tolerance_mm: f32) -> Vec<(i64, i64)> {
        let polygon = WitPolygon {
            points: ring.iter().map(|&(x, y)| WitPoint2 { x, y }).collect(),
        };
        let simplified = hs::Host::simplify_polygon(&mut self.ctx, polygon, tolerance_mm)
            .expect("host simplify_polygon must succeed");
        simplified.points.iter().map(|p| (p.x, p.y)).collect()
    }

    fn batch(&mut self, items: &[Item]) -> Vec<Vec<(i64, i64)>> {
        let requests: Vec<hs::SimplifyRequest> = items
            .iter()
            .map(|item| hs::SimplifyRequest {
                polygon: WitPolygon {
                    points: item.ring.iter().map(|&(x, y)| WitPoint2 { x, y }).collect(),
                },
                tolerance_mm: item.tolerance_mm,
            })
            .collect();
        hs::Host::simplify_polygon_batch(&mut self.ctx, requests)
            .expect("host simplify_polygon_batch must succeed")
            .iter()
            .map(|polygon| polygon.points.iter().map(|p| (p.x, p.y)).collect())
            .collect()
    }
}

/// The exact collinear drop, written from the definition: repeat until
/// stable — in each pass mark every vertex whose cross product with its two
/// current ring neighbours is exactly zero (i128, cast before subtracting),
/// remove all marked vertices at once, and stop when a pass marks none or
/// fewer than three vertices remain. Rings shorter than three vertices are
/// returned unchanged.
pub fn collinear_drop_model(ring: &[(i64, i64)]) -> Vec<(i64, i64)> {
    let mut points = ring.to_vec();
    if points.len() < 3 {
        return points;
    }
    loop {
        let n = points.len();
        if n < 3 {
            break;
        }
        let mut keep = vec![true; n];
        let mut changed = false;
        for i in 0..n {
            let prev = points[(i + n - 1) % n];
            let curr = points[i];
            let next = points[(i + 1) % n];
            let cross = (i128::from(curr.0) - i128::from(prev.0))
                * (i128::from(next.1) - i128::from(curr.1))
                - (i128::from(curr.1) - i128::from(prev.1))
                    * (i128::from(next.0) - i128::from(curr.0));
            if cross == 0 {
                keep[i] = false;
                changed = true;
            }
        }
        if !changed {
            break;
        }
        points = points
            .iter()
            .zip(keep.iter())
            .filter_map(|(p, k)| if *k { Some(*p) } else { None })
            .collect();
    }
    points
}

/// Clamped point-to-segment distance in workspace units, written from the
/// definition: the projection parameter is clamped to `[0, 1]`, with a
/// point-distance fallback for a degenerate segment. Every coordinate is cast
/// to `f64` before subtracting.
fn point_segment_distance(point: (i64, i64), a: (i64, i64), b: (i64, i64)) -> f64 {
    let dx = b.0 as f64 - a.0 as f64;
    let dy = b.1 as f64 - a.1 as f64;
    let len_sq = dx * dx + dy * dy;
    let px = point.0 as f64 - a.0 as f64;
    let py = point.1 as f64 - a.1 as f64;
    if len_sq <= f64::EPSILON {
        return (px * px + py * py).sqrt();
    }
    let t = ((px * dx + py * dy) / len_sq).clamp(0.0, 1.0);
    let ex = px - t * dx;
    let ey = py - t * dy;
    (ex * ex + ey * ey).sqrt()
}

/// Distance from a point to a closed ring: the minimum over the ring's
/// segments, or the point distance for a single-vertex ring. An empty ring
/// is infinitely far.
fn distance_to_ring(point: (i64, i64), ring: &[(i64, i64)]) -> f64 {
    match ring.len() {
        0 => f64::INFINITY,
        1 => {
            let dx = point.0 as f64 - ring[0].0 as f64;
            let dy = point.1 as f64 - ring[0].1 as f64;
            (dx * dx + dy * dy).sqrt()
        }
        _ => (0..ring.len())
            .map(|i| point_segment_distance(point, ring[i], ring[(i + 1) % ring.len()]))
            .fold(f64::INFINITY, f64::min),
    }
}

/// The output must be a subsequence of the input, starting at the input's
/// first vertex: strictly increasing input indices, no invented vertex, no
/// reordering. An empty input must produce an empty output; a non-empty
/// input must produce a non-empty output.
fn check_subsequence(input: &[(i64, i64)], output: &[(i64, i64)]) -> Result<(), String> {
    if input.is_empty() {
        if output.is_empty() {
            return Ok(());
        }
        return Err(format!(
            "empty input must simplify to an empty output, got {output:?}"
        ));
    }
    if output.is_empty() {
        return Err(format!(
            "non-empty input {input:?} must not simplify to an empty output"
        ));
    }
    if output[0] != input[0] {
        return Err(format!(
            "output must start at the input's first vertex {:?}, got {:?}",
            input[0], output[0]
        ));
    }
    let mut start = 0usize;
    for (k, out_point) in output.iter().enumerate() {
        match input[start..].iter().position(|p| p == out_point) {
            Some(offset) => start += offset + 1,
            None => {
                return Err(format!(
                    "output vertex {k} {out_point:?} is not a subsequence of the input {input:?}"
                ))
            }
        }
    }
    Ok(())
}

/// Every input vertex must lie within `tolerance_mm + 1` unit of the output
/// ring (clamped point-to-segment distance over the closed output ring).
fn check_within_tolerance(item: &Item, output: &[(i64, i64)]) -> Result<(), String> {
    let bound = f64::from(item.tolerance_mm) * slicer_ir::UNITS_PER_MM + 1.0;
    for (index, vertex) in item.ring.iter().enumerate() {
        let distance = distance_to_ring(*vertex, output);
        if distance > bound {
            return Err(format!(
                "input vertex {index} {vertex:?} lies {distance} units from the output ring \
                 {output:?}, beyond the tolerance bound {bound} (tolerance {} mm)",
                item.tolerance_mm
            ));
        }
    }
    Ok(())
}

/// The branch rule against the independent oracles, on one item's output.
fn check_branch(item: &Item, output: &[(i64, i64)]) -> Result<(), String> {
    if item.tolerance_mm > 0.0 {
        check_subsequence(&item.ring, output)?;
        check_within_tolerance(item, output)
    } else {
        let expected = collinear_drop_model(&item.ring);
        if output != expected.as_slice() {
            return Err(format!(
                "tolerance {} mm is not positive: expected the exact collinear drop \
                 {expected:?}, got {output:?}",
                item.tolerance_mm
            ));
        }
        Ok(())
    }
}

/// The full per-case oracle: cross-form parity, positional batch agreement,
/// and the branch rule, with the case label in every message.
pub fn verify_case(
    case: &SimplifyCase,
    side_a: &mut dyn SimplifySide,
    side_b: &mut dyn SimplifySide,
) -> Result<(), String> {
    let mut singulars_a: Vec<Vec<(i64, i64)>> = Vec::with_capacity(case.items.len());
    let mut singulars_b: Vec<Vec<(i64, i64)>> = Vec::with_capacity(case.items.len());
    for (index, item) in case.items.iter().enumerate() {
        let singular_a = side_a.singular(&item.ring, item.tolerance_mm);
        let singular_b = side_b.singular(&item.ring, item.tolerance_mm);
        if singular_a != singular_b {
            return Err(format!(
                "item {index} (tolerance {} mm): native SDK and host WIT singular results \
                 differ: sdk={singular_a:?} host={singular_b:?}",
                item.tolerance_mm
            ));
        }
        singulars_a.push(singular_a);
        singulars_b.push(singular_b);
    }

    let batch_a = side_a.batch(&case.items);
    let batch_b = side_b.batch(&case.items);
    if batch_a.len() != case.items.len() || batch_b.len() != case.items.len() {
        return Err(format!(
            "batch returned {} and {} results for {} items",
            batch_a.len(),
            batch_b.len(),
            case.items.len()
        ));
    }
    if batch_a != batch_b {
        return Err(format!(
            "native SDK and host WIT batch results differ: sdk={batch_a:?} host={batch_b:?}"
        ));
    }
    for (index, item) in case.items.iter().enumerate() {
        if batch_a[index] != singulars_a[index] {
            return Err(format!(
                "item {index} (tolerance {} mm): batch result {:?} does not equal the singular \
                 result {:?} positionally on the native SDK side",
                item.tolerance_mm, batch_a[index], singulars_a[index]
            ));
        }
        if batch_b[index] != singulars_b[index] {
            return Err(format!(
                "item {index} (tolerance {} mm): batch result {:?} does not equal the singular \
                 result {:?} positionally on the host WIT side",
                item.tolerance_mm, batch_b[index], singulars_b[index]
            ));
        }
    }

    for (index, item) in case.items.iter().enumerate() {
        check_branch(item, &singulars_a[index]).map_err(|error| {
            format!("item {index} (tolerance {} mm): {error}", item.tolerance_mm)
        })?;
    }
    Ok(())
}

/// The AC-1 ring: a 100000-unit square with a 200-unit (0.02 mm) bump above
/// the midpoint of its bottom edge.
fn bump_ring() -> Vec<(i64, i64)> {
    vec![
        (0, 0),
        (50_000, 200),
        (100_000, 0),
        (100_000, 100_000),
        (0, 100_000),
    ]
}

/// A square whose bottom edge carries an exactly collinear midpoint.
fn collinear_ring() -> Vec<(i64, i64)> {
    vec![
        (0, 0),
        (50_000, 0),
        (100_000, 0),
        (100_000, 100_000),
        (0, 100_000),
    ]
}

/// The AC-1 ring with a 900-unit (0.09 mm) bump: outside a 0.05 mm
/// tolerance, inside a 0.2 mm one.
fn bump900_ring() -> Vec<(i64, i64)> {
    vec![
        (0, 0),
        (50_000, 900),
        (100_000, 0),
        (100_000, 100_000),
        (0, 100_000),
    ]
}

/// A ring whose interior vertex sits exactly 1 unit (0.0001 mm) off the
/// chord: discriminates an f64 tolerance conversion from a quantised one.
fn sub_unit_ring() -> Vec<(i64, i64)> {
    vec![
        (0, 0),
        (50_000, 1),
        (100_000, 0),
        (100_000, 100_000),
        (0, 100_000),
    ]
}

/// A collinear reversal spike: the middle vertex lies on the line through
/// its neighbours but 50000 units beyond the segment between them, so the
/// collinear drop retires it while any positive tolerance below 5 mm must
/// not.
fn reversal_spike_ring() -> Vec<(i64, i64)> {
    vec![(0, 0), (100_000, 0), (50_000, 0), (50_000, 100_000)]
}

/// A ring whose middle vertex projects onto the chord line *before* the
/// chord's start: the infinite-line distance is 30 units while the clamped
/// point-to-segment distance is ~50000 units, so an unclamped DP drops a
/// vertex a clamped DP must keep.
fn projection_beyond_endpoint_ring() -> Vec<(i64, i64)> {
    vec![(0, 0), (-50_000, 30), (100_000, 0)]
}

/// One witness case: a label and its items.
fn witness(label: &str, items: Vec<(&[(i64, i64)], f32)>) -> (String, SimplifyCase) {
    (
        label.to_string(),
        SimplifyCase {
            items: items
                .into_iter()
                .map(|(ring, tolerance_mm)| Item {
                    ring: ring.to_vec(),
                    tolerance_mm,
                })
                .collect(),
        },
    )
}

/// The deterministic witnesses: the rare shapes the generator may not reach,
/// run through the same oracle as every generated case.
fn witness_cases() -> Vec<(String, SimplifyCase)> {
    let bump = bump_ring();
    let collinear = collinear_ring();
    let bump900 = bump900_ring();
    let sub_unit = sub_unit_ring();
    let spike = reversal_spike_ring();
    let projection = projection_beyond_endpoint_ring();
    let triangle: &[(i64, i64)] = &[(0, 0), (10, 0), (0, 10)];
    let identical: &[(i64, i64)] = &[(7, 7), (7, 7), (7, 7), (7, 7)];
    let extreme: &[(i64, i64)] = &[(i64::MAX, 0), (i64::MIN, 0), (0, i64::MIN)];
    let empty: &[(i64, i64)] = &[];
    let one: &[(i64, i64)] = &[(5, 5)];
    let two: &[(i64, i64)] = &[(0, 0), (10, 0)];
    vec![
        witness(
            "ac1-bump-batch",
            vec![
                (bump.as_slice(), 0.05),
                (bump.as_slice(), 0.0),
                (bump.as_slice(), 0.001),
            ],
        ),
        witness(
            "collinear-non-positive",
            vec![
                (collinear.as_slice(), 0.0),
                (collinear.as_slice(), -1.0),
                (collinear.as_slice(), f32::NAN),
            ],
        ),
        witness(
            "bump-900",
            vec![(bump900.as_slice(), 0.0), (bump900.as_slice(), 0.2)],
        ),
        witness(
            "sub-unit",
            vec![
                (sub_unit.as_slice(), 0.00005),
                (sub_unit.as_slice(), 0.0002),
            ],
        ),
        witness(
            "reversal-spike",
            vec![(spike.as_slice(), 0.05), (spike.as_slice(), 0.0)],
        ),
        witness(
            "projection-beyond-endpoint",
            vec![(projection.as_slice(), 0.01)],
        ),
        witness("triangle-collapse", vec![(triangle, 0.2), (triangle, 0.0)]),
        witness(
            "degenerate",
            vec![
                (empty, 0.05),
                (empty, 0.0),
                (one, 0.2),
                (two, 0.0),
                (identical, 0.0),
                (identical, 0.2),
            ],
        ),
        witness(
            "extreme-tolerances",
            vec![
                (bump.as_slice(), f32::NEG_INFINITY),
                (bump.as_slice(), f32::MIN_POSITIVE),
                (bump.as_slice(), 1.0e30),
                (bump.as_slice(), f32::INFINITY),
                (bump.as_slice(), f32::MAX),
            ],
        ),
        witness("plate-extreme", vec![(extreme, 0.0), (extreme, 0.2)]),
    ]
}

/// One generation step for the ring walk.
#[derive(Debug, Clone, Copy)]
enum Step {
    /// A fresh random point inside the declared bounds.
    Random,
    /// Continue the current direction exactly: collinear with the previous
    /// two points.
    Straight,
    /// Repeat the previous point exactly.
    Duplicate,
    /// Double back through the previous point: a collinear reversal.
    Spike,
}

/// The tolerance menu: every branch of the rule, including the IEEE edges.
fn tolerance_strategy() -> impl Strategy<Value = f32> {
    prop::sample::select(vec![
        0.0f32,
        -0.0,
        -1.0,
        f32::NAN,
        f32::NEG_INFINITY,
        0.00005,
        0.0002,
        0.001,
        0.01,
        0.05,
        0.2,
        1.0,
        1.0e30,
        f32::INFINITY,
    ])
}

/// A total ring generator: a walk of `max_vertices` steps, each a random
/// point, an exact straight continuation, a duplicate, or a reversal spike.
/// Derived points that would leave the declared coordinate bound fall back to
/// the random point, so the bound stays honest and the generator never
/// rejects (the profiles carry zero rejection budgets).
fn ring_strategy(max_vertices: u64, max_abs_units: i64) -> impl Strategy<Value = Vec<(i64, i64)>> {
    let coordinate = -(max_abs_units)..=(max_abs_units);
    let cell = (
        prop::sample::select(vec![
            Step::Random,
            Step::Straight,
            Step::Duplicate,
            Step::Spike,
        ]),
        (coordinate.clone(), coordinate),
    );
    prop::collection::vec(cell, 0..=(max_vertices as usize)).prop_map(move |cells| {
        let mut ring: Vec<(i64, i64)> = Vec::with_capacity(cells.len());
        for (step, (rx, ry)) in cells {
            let random = (rx, ry);
            let candidate = match step {
                Step::Random => random,
                Step::Duplicate => ring.last().copied().unwrap_or(random),
                Step::Straight | Step::Spike => match ring.len() {
                    0 | 1 => random,
                    _ => {
                        let a = ring[ring.len() - 2];
                        let b = ring[ring.len() - 1];
                        match step {
                            Step::Straight => (2 * b.0 - a.0, 2 * b.1 - a.1),
                            _ => (2 * a.0 - b.0, 2 * a.1 - b.1),
                        }
                    }
                },
            };
            let inside = candidate.0.abs() <= max_abs_units && candidate.1.abs() <= max_abs_units;
            ring.push(if inside { candidate } else { random });
        }
        ring
    })
}

/// The case generator: 1..=max_batch_items items, each an independent ring
/// at an independent tolerance.
fn case_strategy(
    max_vertices: u64,
    max_abs_units: u64,
    max_batch_items: u64,
) -> impl Strategy<Value = SimplifyCase> {
    let item = (
        ring_strategy(max_vertices, max_abs_units as i64),
        tolerance_strategy(),
    )
        .prop_map(|(ring, tolerance_mm)| Item { ring, tolerance_mm });
    prop::collection::vec(item, 1..=(max_batch_items as usize))
        .prop_map(|items| SimplifyCase { items })
}

/// Registry entry point for `H-SIMPLIFY-PARITY`.
pub fn run_property() -> Result<(), String> {
    let run = PropertyRun::new("H-SIMPLIFY-PARITY", "proptest_simplify_polygon_parity")
        .map_err(|error| error.to_string())?;
    let max_vertices = run
        .bound("max_vertices")
        .map_err(|error| error.to_string())?;
    let max_abs_units = run
        .bound("max_abs_units")
        .map_err(|error| error.to_string())?;
    let max_batch_items = run
        .bound("max_batch_items")
        .map_err(|error| error.to_string())?;

    for (label, case) in witness_cases() {
        verify_case(&case, &mut SdkNative, &mut HostWit::new())
            .map_err(|error| format!("witness {label}: {error}"))?;
    }

    let strategy = case_strategy(max_vertices, max_abs_units, max_batch_items);
    run.check(&strategy, |case: SimplifyCase, _guard: &mut CaseGuard| {
        verify_case(&case, &mut SdkNative, &mut HostWit::new()).map_err(TestCaseError::fail)
    })
    .map_err(|error| error.to_string())
}

/// Control mutant (a): the exact collinear drop applied at every tolerance,
/// including positive ones. Caught by the positive-tolerance distance bound
/// on the reversal-spike witness: the drop retires a vertex 50000 units
/// beyond the output ring.
#[derive(Default)]
pub struct CollinearDropAlways;

impl SimplifySide for CollinearDropAlways {
    fn singular(&mut self, ring: &[(i64, i64)], _tolerance_mm: f32) -> Vec<(i64, i64)> {
        collinear_drop_model(ring)
    }

    fn batch(&mut self, items: &[Item]) -> Vec<Vec<(i64, i64)>> {
        items
            .iter()
            .map(|item| collinear_drop_model(&item.ring))
            .collect()
    }
}

/// Douglas-Peucker with the projection deliberately NOT clamped to the
/// segment — the distance is measured to the infinite line through the chord
/// endpoints. Everything else mirrors the canonical ring DP, including the
/// honest branch rule, so only the distance measure is wrong.
fn unclamped_line_dp(ring: &[(i64, i64)], tolerance_mm: f32) -> Vec<(i64, i64)> {
    if ring.len() < 3 {
        return ring.to_vec();
    }
    if tolerance_mm > 0.0 {
        unclamped_dp_positive(ring, tolerance_mm)
    } else {
        collinear_drop_model(ring)
    }
}

/// The positive-tolerance half of [`unclamped_line_dp`].
fn unclamped_dp_positive(ring: &[(i64, i64)], tolerance_mm: f32) -> Vec<(i64, i64)> {
    let tolerance_units = f64::from(tolerance_mm) * slicer_ir::UNITS_PER_MM;
    let mut closed: Vec<(i64, i64)> = ring.to_vec();
    closed.push(ring[0]);
    let last = closed.len() - 1;
    let mut keep = vec![false; closed.len()];
    keep[0] = true;
    keep[last] = true;
    let tol_sq = tolerance_units * tolerance_units;
    let mut stack: Vec<(usize, usize)> = vec![(0, last)];
    while let Some((lo, hi)) = stack.pop() {
        if hi <= lo + 1 {
            continue;
        }
        let a = closed[lo];
        let b = closed[hi];
        let ax = a.0 as f64;
        let ay = a.1 as f64;
        let dx = b.0 as f64 - ax;
        let dy = b.1 as f64 - ay;
        let seg_len_sq = dx * dx + dy * dy;
        let mut best_idx = lo;
        let mut best_dist_sq = -1.0_f64;
        for (offset, p) in closed[lo + 1..hi].iter().enumerate() {
            let px = p.0 as f64 - ax;
            let py = p.1 as f64 - ay;
            let dist_sq = if seg_len_sq <= f64::EPSILON {
                px * px + py * py
            } else {
                // MUTANT: unclamped projection — distance to the infinite line.
                let t = (px * dx + py * dy) / seg_len_sq;
                let ex = px - t * dx;
                let ey = py - t * dy;
                ex * ex + ey * ey
            };
            if dist_sq > best_dist_sq {
                best_dist_sq = dist_sq;
                best_idx = lo + 1 + offset;
            }
        }
        if best_dist_sq > tol_sq {
            keep[best_idx] = true;
            stack.push((lo, best_idx));
            stack.push((best_idx, hi));
        }
    }
    let mut simplified: Vec<(i64, i64)> = closed
        .iter()
        .zip(keep)
        .filter_map(|(p, k)| if k { Some(*p) } else { None })
        .collect();
    simplified.pop();
    simplified
}

/// Control mutant (b): DP with the unclamped infinite-line distance, in both
/// forms. Caught by the positive-tolerance distance bound on the
/// projection-beyond-endpoint witness: the mutant retires a vertex whose
/// clamped distance to the output ring is ~50000 units.
#[derive(Default)]
pub struct UnclampedLineDp;

impl SimplifySide for UnclampedLineDp {
    fn singular(&mut self, ring: &[(i64, i64)], tolerance_mm: f32) -> Vec<(i64, i64)> {
        unclamped_line_dp(ring, tolerance_mm)
    }

    fn batch(&mut self, items: &[Item]) -> Vec<Vec<(i64, i64)>> {
        items
            .iter()
            .map(|item| unclamped_line_dp(&item.ring, item.tolerance_mm))
            .collect()
    }
}

/// Control mutant (c): correct singular results, but the batch form returns
/// them in reverse order. Caught by the positional batch-equals-singular
/// check on any multi-item case whose items simplify differently.
#[derive(Default)]
pub struct ReversedBatch {
    inner: SdkNative,
}

impl SimplifySide for ReversedBatch {
    fn singular(&mut self, ring: &[(i64, i64)], tolerance_mm: f32) -> Vec<(i64, i64)> {
        self.inner.singular(ring, tolerance_mm)
    }

    fn batch(&mut self, items: &[Item]) -> Vec<Vec<(i64, i64)>> {
        let mut results = self.inner.batch(items);
        results.reverse();
        results
    }
}

/// The control's own fixed table. Every case must pass with the real
/// implementations on both sides; each mutant must be rejected on at least
/// one case.
fn control_table() -> Vec<(String, SimplifyCase)> {
    let bump = bump_ring();
    let collinear = collinear_ring();
    let spike = reversal_spike_ring();
    let projection = projection_beyond_endpoint_ring();
    vec![
        witness(
            "bump-batch",
            vec![
                (bump.as_slice(), 0.05),
                (bump.as_slice(), 0.0),
                (bump.as_slice(), 0.001),
            ],
        ),
        witness("reversal-spike", vec![(spike.as_slice(), 0.05)]),
        witness(
            "projection-beyond-endpoint",
            vec![(projection.as_slice(), 0.01)],
        ),
        witness(
            "collinear-non-positive",
            vec![
                (collinear.as_slice(), 0.0),
                (collinear.as_slice(), f32::NAN),
            ],
        ),
    ]
}

/// Run one mutant against every control case and collect the rejections.
fn rejections_for<M: SimplifySide>(
    table: &[(String, SimplifyCase)],
    make: impl Fn() -> M,
) -> Vec<(String, String)> {
    table
        .iter()
        .filter_map(|(label, case)| {
            let mut side_a = make();
            let mut side_b = make();
            verify_case(case, &mut side_a, &mut side_b)
                .err()
                .map(|error| (label.clone(), error))
        })
        .collect()
}

/// Assert the mutant was rejected by the named oracle rule on at least one
/// control case.
fn expect_rejection(
    mutant: &str,
    rejections: &[(String, String)],
    rule: &str,
) -> Result<(), String> {
    if rejections.iter().any(|(_, error)| error.contains(rule)) {
        Ok(())
    } else {
        Err(format!(
            "{mutant} was not rejected by the oracle rule `{rule}` on any control case; \
             rejections: {rejections:?}"
        ))
    }
}

/// AC-N4 control: the oracle must reject three deliberate wrong branches,
/// so `H-SIMPLIFY-PARITY` cannot be a green that proves nothing. The same
/// table must also pass with the real implementations on both sides — the
/// controls discriminate, they do not fail everything.
pub fn controls_reject_wrong_branches() -> Result<(), String> {
    let table = control_table();

    let collinear = rejections_for(&table, CollinearDropAlways::default);
    expect_rejection(
        "mutant (a): collinear drop applied at a positive tolerance",
        &collinear,
        "beyond the tolerance bound",
    )?;

    let unclamped = rejections_for(&table, UnclampedLineDp::default);
    expect_rejection(
        "mutant (b): Douglas-Peucker with the unclamped infinite-line distance",
        &unclamped,
        "beyond the tolerance bound",
    )?;

    let reversed = rejections_for(&table, ReversedBatch::default);
    expect_rejection(
        "mutant (c): batch results returned in reverse order",
        &reversed,
        "positionally",
    )?;

    for (label, case) in &table {
        verify_case(case, &mut SdkNative, &mut HostWit::new()).map_err(|error| {
            format!("control table case `{label}` must pass with the real implementations: {error}")
        })?;
    }
    Ok(())
}
