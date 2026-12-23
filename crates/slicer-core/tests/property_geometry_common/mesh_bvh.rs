//! Charter `H-MESH-BVH`: the BVH traversal behind `slicer_core::aabb_tree::AabbTree`
//! against the retained linear reference.
//!
//! `AabbTree::{raycast_all_hits, raycast_first_hit, closest_point}` are compared
//! against `AabbTree::{raycast_all_hits_reference, closest_point_reference}` — the
//! pre-acceleration linear scans retained as the differential oracle — on random
//! meshes, with exact `==` and no tolerance: both paths evaluate the same
//! per-triangle predicates over the same `Triangle` values and order their output
//! with total comparators, so a correct pruning traversal returns the identical
//! sequence.
//!
//! The comparison deliberately does NOT re-prove the per-triangle predicate
//! (`ray_triangle_intersection` / `closest_point_on_triangle` are shared with the
//! reference by design); per-triangle coverage stays in `H-MESH-QUERY` and
//! `crates/slicer-core/tests/aabb_tree_tdd.rs`. What this charter proves is
//! traversal and pruning equivalence, including the skip-invalid-triples arms
//! (out-of-range index, trailing partial triple, non-finite vertex), which the
//! generator asserts through its own independent skip-set expectation.
//!
//! `RayHit::distance` is the parametric `t` along the supplied direction; the tree
//! never normalizes, so no millimetre claim is made about distances here.

use std::cell::Cell;

use proptest::prelude::*;
use proptest::test_runner::TestCaseError;
use slicer_core::aabb_tree::{AabbTree, ClosestPointHit, RayHit};
use slicer_ir::{BoundingBox3, IndexedTriangleSet, Point3};
use slicer_sdk::test_support::property_testing::PropertyRun;

use super::bounds::{at_least, in_range, read, to_i64, to_usize, BoundsError};

/// Registry identity of this charter.
pub const PROPERTY_ID: &str = "H-MESH-BVH";
/// Exact registry test name.
pub const TEST_NAME: &str = "proptest_bvh_matches_linear_reference";

/// Hit dedup band of the documented output contract (`HIT_DEDUP_EPSILON`).
pub const SAME_HIT_EPSILON: f32 = 1.0e-5;

/// Smallest triangle count that can force a multi-leaf tree (`LEAF_MAX = 8`).
pub const MIN_TRIANGLES: u64 = 9;
/// Smallest query budget the witnesses need (one ray plus one probe).
pub const MIN_QUERIES: u64 = 2;

/// Raw `H-MESH-BVH` profile keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawBvhBounds {
    /// `max_abs_mm`.
    pub max_abs_mm: u64,
    /// `max_triangles`.
    pub max_triangles: u64,
    /// `max_queries`.
    pub max_queries: u64,
}

impl RawBvhBounds {
    /// Read every `H-MESH-BVH` key from the selected registry profile.
    pub fn read(run: &PropertyRun) -> Result<Self, BoundsError> {
        Ok(Self {
            max_abs_mm: read(run, "max_abs_mm")?,
            max_triangles: read(run, "max_triangles")?,
            max_queries: read(run, "max_queries")?,
        })
    }
}

/// Validated `H-MESH-BVH` limits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BvhLimits {
    /// Largest absolute coordinate, whole millimetres.
    pub max_abs_mm: i64,
    /// Largest generated triangle count.
    pub max_triangles: usize,
    /// Rays and probes per case.
    pub max_queries: usize,
}

/// Reject zero, overflowing and out-of-range bounds before sampling.
pub fn checked_limits(raw: RawBvhBounds) -> Result<BvhLimits, BoundsError> {
    in_range("max_abs_mm", raw.max_abs_mm, 1..=64)?;
    in_range("max_triangles", raw.max_triangles, 1..=64)?;
    at_least(
        "max_triangles",
        raw.max_triangles,
        "multi-leaf tree",
        MIN_TRIANGLES,
    )?;
    in_range("max_queries", raw.max_queries, 1..=64)?;
    at_least(
        "max_queries",
        raw.max_queries,
        "ray and probe sweep",
        MIN_QUERIES,
    )?;
    Ok(BvhLimits {
        max_abs_mm: to_i64("max_abs_mm", raw.max_abs_mm)?,
        max_triangles: to_usize("max_triangles", raw.max_triangles)?,
        max_queries: to_usize("max_queries", raw.max_queries)?,
    })
}

/// Campaign-level non-vacuity counters. Per the geometry charters' pattern the
/// deterministic witnesses assert on these, so the campaign cannot pass
/// vacuously while the witnesses still pin real comparisons.
#[derive(Debug, Default)]
pub struct BvhStats {
    /// Ray comparisons performed.
    pub ray_comparisons: Cell<usize>,
    /// Ray comparisons where the accelerated side reported at least one hit.
    pub hit_rays: Cell<usize>,
    /// Closest-point comparisons where both sides reported a point.
    pub hit_probes: Cell<usize>,
}

/// One generated differential case: a mesh plus its queries, with the
/// generator's own skip-set expectation derived independently of the SUT.
#[derive(Debug, Clone, PartialEq)]
pub struct BvhCase {
    /// The generated mesh, faults included.
    pub mesh: IndexedTriangleSet,
    /// `(origin, direction)` rays.
    pub rays: Vec<(Point3, Point3)>,
    /// Closest-point probes.
    pub probes: Vec<Point3>,
    /// Triangles the documented skip rules leave surviving.
    pub surviving: usize,
    /// Component-wise bounds over the surviving triangles' vertices.
    pub expected_bounds: Option<BoundingBox3>,
}

/// The mesh faults the generator can inject, at most one per case.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MeshFault {
    /// No fault: every triple is in range and finite.
    None,
    /// One index points past the vertex array (skipped triple).
    OutOfRangeIndex,
    /// One or two trailing indices form a partial triple (ignored).
    TrailingPartial,
    /// One vertex coordinate is NaN or infinite (skipped triple).
    NonFiniteVertex,
}

fn point(x: f32, y: f32, z: f32) -> Point3 {
    Point3 { x, y, z }
}

fn finite(point: Point3) -> bool {
    point.x.is_finite() && point.y.is_finite() && point.z.is_finite()
}

/// Half-millimetre lattice coordinate within `±max_abs_mm`; every value is
/// exactly representable in `f32`.
fn lattice(half_mm_limit: i64) -> impl Strategy<Value = f32> {
    (-half_mm_limit..=half_mm_limit).prop_map(|k| k as f32 * 0.5)
}

fn lattice_point(half_mm_limit: i64) -> impl Strategy<Value = Point3> {
    (
        lattice(half_mm_limit),
        lattice(half_mm_limit),
        lattice(half_mm_limit),
    )
        .prop_map(|(x, y, z)| point(x, y, z))
}

/// The documented total order on hit points: `x`, then `y`, then `z`.
fn point_cmp(left: Point3, right: Point3) -> std::cmp::Ordering {
    left.x
        .total_cmp(&right.x)
        .then(left.y.total_cmp(&right.y))
        .then(left.z.total_cmp(&right.z))
}

/// The documented same-hit rule: distance and all three point components
/// within `1e-5`.
fn same_hit_rule(left: RayHit, right: RayHit) -> bool {
    (left.distance - right.distance).abs() <= SAME_HIT_EPSILON
        && (left.point.x - right.point.x).abs() <= SAME_HIT_EPSILON
        && (left.point.y - right.point.y).abs() <= SAME_HIT_EPSILON
        && (left.point.z - right.point.z).abs() <= SAME_HIT_EPSILON
}

/// Independent re-derivation of the documented skip-invalid-triples contract:
/// complete triples only, all three indices in range, all three vertices
/// finite. Returns the surviving count and the component-wise bounds over the
/// surviving vertices.
fn skip_set_expectation(vertices: &[Point3], indices: &[u32]) -> (usize, Option<BoundingBox3>) {
    let mut surviving = 0usize;
    let mut bounds: Option<BoundingBox3> = None;
    for triple in indices.chunks_exact(3) {
        let (a, b, c) = (triple[0] as usize, triple[1] as usize, triple[2] as usize);
        let (Some(va), Some(vb), Some(vc)) = (vertices.get(a), vertices.get(b), vertices.get(c))
        else {
            continue;
        };
        if !finite(*va) || !finite(*vb) || !finite(*vc) {
            continue;
        }
        surviving += 1;
        for vertex in [*va, *vb, *vc] {
            bounds = Some(match bounds {
                None => BoundingBox3 {
                    min: vertex,
                    max: vertex,
                },
                Some(mut current) => {
                    current.min.x = current.min.x.min(vertex.x);
                    current.min.y = current.min.y.min(vertex.y);
                    current.min.z = current.min.z.min(vertex.z);
                    current.max.x = current.max.x.max(vertex.x);
                    current.max.y = current.max.y.max(vertex.y);
                    current.max.z = current.max.z.max(vertex.z);
                    current
                }
            });
        }
    }
    (surviving, bounds)
}

/// Assemble one case from the generated parts, applying the drawn fault and
/// deriving the skip-set expectation.
#[allow(clippy::too_many_arguments)] // generated parts stay ungrouped so the strategy tuple stays flat
fn build_case(
    triangle_count: usize,
    vertex_count: usize,
    fault: MeshFault,
    vertex_pool: Vec<Point3>,
    index_stream: Vec<u32>,
    ray_pairs: Vec<(Point3, Point3)>,
    probes: Vec<Point3>,
) -> BvhCase {
    let mut vertices: Vec<Point3> = vertex_pool.into_iter().take(vertex_count).collect();
    let vertex_count = vertices.len(); // at least 3 by construction
    let mut indices: Vec<u32> = Vec::with_capacity(triangle_count * 3 + 2);
    let mut stream = index_stream.iter().copied();
    for triple in 0..triangle_count {
        for corner in 0..3 {
            let raw = stream.next().unwrap_or(0);
            let index = if fault == MeshFault::OutOfRangeIndex && triple == 0 && corner == 0 {
                vertex_count as u32 + raw % 3
            } else {
                raw % vertex_count as u32
            };
            indices.push(index);
        }
    }
    match fault {
        MeshFault::TrailingPartial => {
            let extra = 1 + stream.next().unwrap_or(0) % 2;
            for _ in 0..extra {
                indices.push(stream.next().unwrap_or(0) % vertex_count as u32);
            }
        }
        MeshFault::NonFiniteVertex => {
            let slot = (stream.next().unwrap_or(0) as usize) % vertices.len();
            let axis = stream.next().unwrap_or(0) % 3;
            let bad = match stream.next().unwrap_or(0) % 3 {
                0 => f32::NAN,
                1 => f32::INFINITY,
                _ => f32::NEG_INFINITY,
            };
            match axis {
                0 => vertices[slot].x = bad,
                1 => vertices[slot].y = bad,
                _ => vertices[slot].z = bad,
            }
        }
        _ => {}
    }
    let rays: Vec<(Point3, Point3)> = ray_pairs
        .into_iter()
        .map(|(origin, target)| {
            (
                origin,
                point(
                    target.x - origin.x,
                    target.y - origin.y,
                    target.z - origin.z,
                ),
            )
        })
        .collect();
    let (surviving, expected_bounds) = skip_set_expectation(&vertices, &indices);
    BvhCase {
        mesh: IndexedTriangleSet { vertices, indices },
        rays,
        probes,
        surviving,
        expected_bounds,
    }
}

fn case_strategy(limits: BvhLimits) -> impl Strategy<Value = BvhCase> {
    let half_mm_limit = limits.max_abs_mm * 2;
    let max_triangles = limits.max_triangles;
    let max_queries = limits.max_queries;
    (
        1..=max_triangles,
        3..=(3 * max_triangles),
        prop_oneof![
            4 => Just(MeshFault::None),
            1 => Just(MeshFault::OutOfRangeIndex),
            1 => Just(MeshFault::TrailingPartial),
            1 => Just(MeshFault::NonFiniteVertex),
        ],
        prop::collection::vec(lattice_point(half_mm_limit), 3..=(3 * max_triangles)),
        prop::collection::vec(any::<u32>(), 3 * max_triangles + 2),
        prop::collection::vec(
            (lattice_point(half_mm_limit), lattice_point(half_mm_limit)),
            1..=max_queries,
        ),
        prop::collection::vec(lattice_point(half_mm_limit), 1..=max_queries),
    )
        .prop_map(
            |(
                triangle_count,
                vertex_count,
                fault,
                vertex_pool,
                index_stream,
                ray_pairs,
                probes,
            )| {
                build_case(
                    triangle_count,
                    vertex_count,
                    fault,
                    vertex_pool,
                    index_stream,
                    ray_pairs,
                    probes,
                )
            },
        )
}

/// Compare one accelerated query result against the retained linear reference.
///
/// The accelerated hit list must additionally satisfy the documented output
/// contract on its own — ordered by `(distance, point)` under the total order,
/// with no consecutive duplicates under the `1e-5` same-hit rule — so a
/// traversal that emits the right multiset in the wrong order is still
/// rejected. Both sides are then compared with exact `==`: no tolerance, no
/// envelope.
pub fn check_differential(
    case: &BvhCase,
    accelerated: &[RayHit],
    reference: &[RayHit],
    accelerated_closest: Option<ClosestPointHit>,
    reference_closest: Option<ClosestPointHit>,
) -> Result<(), String> {
    for pair in accelerated.windows(2) {
        let (left, right) = (pair[0], pair[1]);
        let ordered = left
            .distance
            .total_cmp(&right.distance)
            .then_with(|| point_cmp(left.point, right.point));
        if ordered == std::cmp::Ordering::Greater {
            return Err(format!(
                "accelerated hits are not ordered by (distance, point): {left:?} before {right:?} (case {case:?})"
            ));
        }
        if same_hit_rule(left, right) {
            return Err(format!(
                "accelerated hits carry a consecutive duplicate under the {SAME_HIT_EPSILON} same-hit rule: {left:?} then {right:?} (case {case:?})"
            ));
        }
    }
    if accelerated.len() < reference.len() {
        return Err(format!(
            "accelerated hit count {} below reference {} (case {case:?})",
            accelerated.len(),
            reference.len()
        ));
    }
    if accelerated.len() > reference.len() {
        return Err(format!(
            "accelerated hit count {} above reference {} (case {case:?})",
            accelerated.len(),
            reference.len()
        ));
    }
    for (index, (got, want)) in accelerated.iter().zip(reference.iter()).enumerate() {
        if got != want {
            return Err(format!(
                "hit {index} differs: accelerated {got:?} vs reference {want:?} (case {case:?})"
            ));
        }
    }
    if accelerated_closest != reference_closest {
        return Err(format!(
            "closest_point differs from reference: accelerated {accelerated_closest:?} vs reference {reference_closest:?} (case {case:?})"
        ));
    }
    Ok(())
}

/// Check one generated case end to end: bounds and emptiness against the
/// generator's skip-set expectation, then every ray and probe against the
/// retained reference.
pub fn check_scene(case: &BvhCase, limits: BvhLimits, stats: &BvhStats) -> Result<(), String> {
    let tree = AabbTree::new(case.mesh.clone());
    if tree.is_empty() != (case.surviving == 0) {
        return Err(format!(
            "is_empty {} but the skip rules leave {} surviving triangle(s) (case {case:?})",
            tree.is_empty(),
            case.surviving
        ));
    }
    if tree.bounds() != case.expected_bounds {
        return Err(format!(
            "bounds {:?} != skip-rule expectation {:?} (case {case:?})",
            tree.bounds(),
            case.expected_bounds
        ));
    }
    if case.rays.is_empty() || case.probes.is_empty() {
        return Err(format!("case carries no queries (case {case:?})"));
    }
    if case.rays.len() > limits.max_queries {
        return Err(format!(
            "{} rays exceeded the query budget {} (case {case:?})",
            case.rays.len(),
            limits.max_queries
        ));
    }
    for (index, (origin, dir)) in case.rays.iter().enumerate() {
        let accelerated = tree.raycast_all_hits(*origin, *dir);
        let reference = tree.raycast_all_hits_reference(*origin, *dir);
        let probe = case.probes[index % case.probes.len()];
        let accelerated_closest = tree.closest_point(probe);
        let reference_closest = tree.closest_point_reference(probe);
        check_differential(
            case,
            &accelerated,
            &reference,
            accelerated_closest,
            reference_closest,
        )?;
        let first = tree.raycast_first_hit(*origin, *dir);
        if first != accelerated.first().copied() {
            return Err(format!(
                "raycast_first_hit {first:?} != raycast_all_hits first {:?} (case {case:?})",
                accelerated.first()
            ));
        }
        if first != reference.first().copied() {
            return Err(format!(
                "raycast_first_hit {first:?} != reference first {:?} (case {case:?})",
                reference.first()
            ));
        }
        stats.ray_comparisons.set(stats.ray_comparisons.get() + 1);
        if !accelerated.is_empty() {
            stats.hit_rays.set(stats.hit_rays.get() + 1);
        }
        if accelerated_closest.is_some() {
            stats.hit_probes.set(stats.hit_probes.get() + 1);
        }
    }
    Ok(())
}

/// The unit cube shared by the witnesses and the mutation controls.
pub fn unit_cube_mesh() -> IndexedTriangleSet {
    let vertices = vec![
        point(0.0, 0.0, 0.0),
        point(1.0, 0.0, 0.0),
        point(1.0, 1.0, 0.0),
        point(0.0, 1.0, 0.0),
        point(0.0, 0.0, 1.0),
        point(1.0, 0.0, 1.0),
        point(1.0, 1.0, 1.0),
        point(0.0, 1.0, 1.0),
    ];
    let indices = vec![
        0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 1, 2, 6, 1, 6, 5, 2, 3, 7, 2, 7, 6,
        3, 0, 4, 3, 4, 7,
    ];
    IndexedTriangleSet { vertices, indices }
}

fn run_witness(label: &str, case: &BvhCase, limits: BvhLimits) -> BvhStats {
    let stats = BvhStats::default();
    check_scene(case, limits, &stats)
        .unwrap_or_else(|error| panic!("H-MESH-BVH witness {label} failed: {error}"));
    stats
}

/// Deterministic, RNG-independent witnesses: the empty tree, the unit cube, an
/// equidistant closest-point pair, the skip-invalid arms, and a non-finite
/// query. Each pins that the checker compares real (sometimes non-empty)
/// results, so the campaign cannot pass vacuously.
pub fn deterministic_witnesses(limits: BvhLimits) {
    // Empty tree: no bounds, no hits, no closest point, on both paths.
    let empty = BvhCase {
        mesh: IndexedTriangleSet::default(),
        rays: vec![(point(0.0, 0.0, -1.0), point(0.0, 0.0, 1.0))],
        probes: vec![point(0.0, 0.0, 0.0)],
        surviving: 0,
        expected_bounds: None,
    };
    run_witness("empty tree", &empty, limits);

    // Unit cube: a +Z ray through the centre compares two deduped hits and a
    // centre probe compares an equidistant six-way closest-point tie.
    let cube = BvhCase {
        mesh: unit_cube_mesh(),
        rays: vec![(point(0.5, 0.5, -1.0), point(0.0, 0.0, 1.0))],
        probes: vec![point(0.5, 0.5, 0.5)],
        surviving: 12,
        expected_bounds: Some(BoundingBox3 {
            min: point(0.0, 0.0, 0.0),
            max: point(1.0, 1.0, 1.0),
        }),
    };
    let stats = run_witness("unit cube", &cube, limits);
    assert!(
        stats.hit_rays.get() >= 1 && stats.hit_probes.get() >= 1,
        "H-MESH-BVH: the cube witness must compare non-empty hits and a closest point, got {stats:?}"
    );
    let tree = AabbTree::new(unit_cube_mesh());
    let hits = tree.raycast_all_hits(point(0.5, 0.5, -1.0), point(0.0, 0.0, 1.0));
    assert_eq!(
        hits.len(),
        2,
        "H-MESH-BVH: the cube witness ray must compare exactly two deduped hits, got {hits:?}"
    );

    // Equidistant pair: two triangles whose closest points to the probe are
    // exactly equidistant (squared distance 35.0); the lexicographically
    // smaller point must win on both paths.
    let pair = BvhCase {
        mesh: IndexedTriangleSet {
            vertices: vec![
                point(8.0, 0.0, 0.0),
                point(12.0, 0.0, 0.0),
                point(8.0, 4.0, 0.0),
                point(0.0, 0.0, 10.0),
                point(2.0, 0.0, 10.0),
                point(0.0, 2.0, 10.0),
            ],
            indices: vec![0, 1, 2, 3, 4, 5],
        },
        rays: vec![(point(9.0, 1.0, -5.0), point(0.0, 0.0, 1.0))],
        probes: vec![point(5.0, -1.0, 5.0)],
        surviving: 2,
        expected_bounds: Some(BoundingBox3 {
            min: point(0.0, 0.0, 0.0),
            max: point(12.0, 4.0, 10.0),
        }),
    };
    run_witness("equidistant pair", &pair, limits);
    let tree = AabbTree::new(pair.mesh.clone());
    let closest = tree.closest_point(point(5.0, -1.0, 5.0));
    assert_eq!(
        closest,
        Some(ClosestPointHit {
            point: point(2.0, 0.0, 10.0),
            squared_distance: 35.0,
        }),
        "H-MESH-BVH: the equidistant pair must resolve to the lexicographically smaller point"
    );

    // Out-of-range index: the second triple is skipped, one triangle survives.
    let out_of_range = BvhCase {
        mesh: IndexedTriangleSet {
            vertices: vec![
                point(0.0, 0.0, 0.0),
                point(4.0, 0.0, 0.0),
                point(0.0, 4.0, 0.0),
            ],
            indices: vec![0, 1, 2, 0, 1, 9],
        },
        rays: vec![(point(1.0, 1.0, -5.0), point(0.0, 0.0, 1.0))],
        probes: vec![point(1.0, 1.0, 3.0)],
        surviving: 1,
        expected_bounds: Some(BoundingBox3 {
            min: point(0.0, 0.0, 0.0),
            max: point(4.0, 4.0, 0.0),
        }),
    };
    run_witness("out-of-range index", &out_of_range, limits);

    // NaN vertex: the triple referencing it is skipped, one triangle survives.
    let nan_vertex = BvhCase {
        mesh: IndexedTriangleSet {
            vertices: vec![
                point(0.0, 0.0, 0.0),
                point(4.0, 0.0, 0.0),
                point(0.0, 4.0, 0.0),
                point(f32::NAN, 0.0, 1.0),
            ],
            indices: vec![0, 1, 2, 0, 1, 3],
        },
        rays: vec![(point(1.0, 1.0, -5.0), point(0.0, 0.0, 1.0))],
        probes: vec![point(1.0, 1.0, 3.0)],
        surviving: 1,
        expected_bounds: Some(BoundingBox3 {
            min: point(0.0, 0.0, 0.0),
            max: point(4.0, 4.0, 0.0),
        }),
    };
    run_witness("NaN vertex", &nan_vertex, limits);

    // Large-coordinate grazing ray: a 100 mm triangle based at x = 100 mm
    // plus eight unit triangles at the origin so the tree branches. The ray
    // at x = 99.99995 is 5e-5 mm outside the big triangle's AABB but inside
    // its RAY_EPSILON barycentric slack (1e-4 mm), and the second ray carries
    // a subnormal direction component. Both must match the reference, and the
    // closest-point probe compares a non-empty result at >= 100 mm.
    let mut large_vertices = vec![
        point(100.0, 0.0, 0.0),
        point(200.0, 0.0, 0.0),
        point(100.0, 100.0, 0.0),
    ];
    let mut large_indices = vec![0, 1, 2];
    for k in 0..8u32 {
        let base = large_vertices.len() as u32;
        large_vertices.push(point(k as f32, 0.0, 10.0));
        large_vertices.push(point(k as f32 + 1.0, 0.0, 10.0));
        large_vertices.push(point(k as f32, 1.0, 10.0));
        large_indices.extend_from_slice(&[base, base + 1, base + 2]);
    }
    let large = BvhCase {
        mesh: IndexedTriangleSet {
            vertices: large_vertices,
            indices: large_indices,
        },
        rays: vec![
            (point(99.99995, 50.0, -1.0), point(0.0, 0.0, 1.0)),
            (point(100.0, 50.0, -1.0), point(1e-40_f32, 0.0, 1.0)),
        ],
        probes: vec![point(150.0, 50.0, -1.0)],
        surviving: 9,
        expected_bounds: Some(BoundingBox3 {
            min: point(0.0, 0.0, 0.0),
            max: point(200.0, 100.0, 10.0),
        }),
    };
    let stats = run_witness("large-coordinate grazing", &large, limits);
    assert!(
        stats.hit_rays.get() >= 2,
        "H-MESH-BVH: the large-coordinate witness must compare hitting rays, got {stats:?}"
    );
    assert_eq!(
        stats.hit_probes.get(),
        2,
        "H-MESH-BVH: the large-coordinate witness must compare closest points, got {stats:?}"
    );

    // Non-finite query: both paths short-circuit through the shared guard.
    let non_finite = BvhCase {
        mesh: unit_cube_mesh(),
        rays: vec![
            (point(f32::NAN, 0.5, -1.0), point(0.0, 0.0, 1.0)),
            (point(0.5, 0.5, -1.0), point(f32::INFINITY, 0.0, 1.0)),
        ],
        probes: vec![point(f32::NEG_INFINITY, 0.5, 0.5)],
        surviving: 12,
        expected_bounds: Some(BoundingBox3 {
            min: point(0.0, 0.0, 0.0),
            max: point(1.0, 1.0, 1.0),
        }),
    };
    let stats = run_witness("non-finite query", &non_finite, limits);
    assert_eq!(
        stats.hit_rays.get(),
        0,
        "H-MESH-BVH: non-finite queries must compare empty hit lists on both paths"
    );
    assert_eq!(
        stats.hit_probes.get(),
        0,
        "H-MESH-BVH: non-finite probes must compare None on both paths"
    );
}

/// Run the registry-selected `H-MESH-BVH` property.
pub fn run_property() {
    let run = PropertyRun::new(PROPERTY_ID, TEST_NAME).expect("H-MESH-BVH registry context");
    let raw = RawBvhBounds::read(&run).expect("H-MESH-BVH bound keys");
    let limits = checked_limits(raw).expect("H-MESH-BVH checked profile bounds");
    deterministic_witnesses(limits);
    let stats = BvhStats::default();
    let strategy = case_strategy(limits);
    run.check(&strategy, |case, _guard| {
        check_scene(&case, limits, &stats).map_err(TestCaseError::fail)
    })
    .expect("H-MESH-BVH traversal matches the retained linear reference");
}
