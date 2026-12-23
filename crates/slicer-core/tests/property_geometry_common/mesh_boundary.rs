//! Charter `H-MESH-BOUNDARY`: totality of `slicer_core::slice_mesh_ex` over
//! arbitrary index tables and plane vectors, and the exact accept/reject
//! predicate of `slicer_ir::validate_mesh`.
//!
//! One generator draws `(vertices, indices, zs)` in three branches:
//!
//! * **valid tables** — every clause of the predicate holds by construction
//!   (finite vertices, in-range indices, triangle-multiple length), so the
//!   accept direction of the iff oracle is exercised every campaign;
//! * **hostile tables** — indices are arbitrary `u32` values (never masked
//!   into range), lengths are arbitrary, and vertices may carry non-finite
//!   coordinates, so every rejection branch is genuinely exercised;
//! * **all-non-finite meshes** — every vertex carries at least one non-finite
//!   coordinate, which additionally must emit no geometry at any plane.
//!
//! `zs` always mixes finite, duplicate, descending, signed-zero, `NaN` and
//! `±INFINITY` entries, so `slice_mesh_ex` is driven over hostile plane
//! vectors in every branch.
//!
//! The oracle is wholly independent of the SUT: the expected `validate_mesh`
//! verdict is the three-clause predicate over the drawn table (triangle
//! multiple, every index in range, every vertex finite), computed here from
//! the draw alone, and the expected layer count is `zs.len()`. A panic inside
//! `slice_mesh_ex` fails the case through proptest's own panic catching, so
//! reaching the end of a check is the no-panic evidence.

use proptest::prelude::*;
use proptest::strategy::BoxedStrategy;
use proptest::test_runner::{TestCaseError, TestCaseResult};
use slicer_core::slice_mesh_ex;
use slicer_ir::{validate_mesh, IndexedTriangleSet, MeshValidationError, Point3};
use slicer_sdk::test_support::property_testing::PropertyRun;

use super::bounds::{in_range, read, to_i64, to_usize, BoundsError};

/// Registry identity of this charter.
pub const PROPERTY_ID: &str = "H-MESH-BOUNDARY";
/// Exact registry test name.
pub const TEST_NAME: &str = "proptest_mesh_boundary_totality";

/// Raw `H-MESH-BOUNDARY` profile keys, before validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawBoundaryBounds {
    /// `max_indices`.
    pub max_indices: u64,
    /// `max_planes`.
    pub max_planes: u64,
    /// `max_coord_mm`.
    pub max_coord_mm: u64,
}

impl RawBoundaryBounds {
    /// Read every `H-MESH-BOUNDARY` key from the selected registry profile.
    pub fn read(run: &PropertyRun) -> Result<Self, BoundsError> {
        Ok(Self {
            max_indices: read(run, "max_indices")?,
            max_planes: read(run, "max_planes")?,
            max_coord_mm: read(run, "max_coord_mm")?,
        })
    }
}

/// Validated `H-MESH-BOUNDARY` limits, converted without narrowing loss.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoundaryLimits {
    /// Largest generated index-table length; also caps the vertex count.
    pub max_indices: usize,
    /// Largest generated `zs` length.
    pub max_planes: usize,
    /// Largest absolute finite coordinate, whole millimetres.
    pub max_coord_mm: i64,
}

/// Reject zero, overflowing and out-of-range boundary bounds before sampling,
/// so an invalid profile can never reach a strategy.
pub fn checked_limits(raw: RawBoundaryBounds) -> Result<BoundaryLimits, BoundsError> {
    in_range("max_indices", raw.max_indices, 1..=1024)?;
    in_range("max_planes", raw.max_planes, 1..=64)?;
    in_range("max_coord_mm", raw.max_coord_mm, 1..=4096)?;
    Ok(BoundaryLimits {
        max_indices: to_usize("max_indices", raw.max_indices)?,
        max_planes: to_usize("max_planes", raw.max_planes)?,
        max_coord_mm: to_i64("max_coord_mm", raw.max_coord_mm)?,
    })
}

/// One drawn case: a vertex table, an index table and a plane vector.
#[derive(Debug, Clone, PartialEq)]
pub struct BoundaryCase {
    /// Drawn vertices, in millimetres.
    pub vertices: Vec<Point3>,
    /// Drawn indices; arbitrary `u32` in the hostile branches.
    pub indices: Vec<u32>,
    /// Drawn slice planes, in millimetres.
    pub zs: Vec<f32>,
}

/// The independent oracle: the three-clause `validate_mesh` predicate,
/// computed only from the drawn table — never from the generator's branch and
/// never from the SUT.
pub fn expected_valid(vertices: &[Point3], indices: &[u32]) -> bool {
    indices.len().is_multiple_of(3)
        && indices
            .iter()
            .all(|&index| (index as usize) < vertices.len())
        && vertices
            .iter()
            .all(|v| v.x.is_finite() && v.y.is_finite() && v.z.is_finite())
}

/// True when every drawn vertex carries at least one non-finite coordinate.
pub fn all_vertices_non_finite(vertices: &[Point3]) -> bool {
    !vertices.is_empty()
        && vertices
            .iter()
            .all(|v| !v.x.is_finite() || !v.y.is_finite() || !v.z.is_finite())
}

/// Check one drawn case against the independent oracle: the `validate_mesh`
/// verdict must equal the three-clause predicate in both directions,
/// `slice_mesh_ex` must return exactly `zs.len()` layers without panicking,
/// and an all-non-finite mesh must emit no geometry at any plane.
pub fn check_case(case: &BoundaryCase) -> TestCaseResult {
    let mesh = IndexedTriangleSet {
        vertices: case.vertices.clone(),
        indices: case.indices.clone(),
    };
    let expected = expected_valid(&case.vertices, &case.indices);
    let got = validate_mesh(&mesh).is_ok();
    if got != expected {
        return Err(TestCaseError::fail(format!(
            "validate_mesh verdict mismatch: SUT returned {} but the three-clause \
             predicate expects {} (vertices={:?} indices={:?})",
            if got { "Ok" } else { "Err" },
            if expected { "Ok" } else { "Err" },
            case.vertices,
            case.indices
        )));
    }
    // Totality: exactly one layer per plane. A panic inside slice_mesh_ex
    // fails the case through proptest's panic catching before this line.
    let layers = slice_mesh_ex(&mesh, &case.zs);
    if layers.len() != case.zs.len() {
        return Err(TestCaseError::fail(format!(
            "slice_mesh_ex returned {} layers for {} planes (vertices={:?} indices={:?} zs={:?})",
            layers.len(),
            case.zs.len(),
            case.vertices,
            case.indices,
            case.zs
        )));
    }
    if all_vertices_non_finite(&case.vertices) && layers.iter().any(|layer| !layer.is_empty()) {
        return Err(TestCaseError::fail(format!(
            "an all-non-finite mesh emitted geometry (vertices={:?} zs={:?})",
            case.vertices, case.zs
        )));
    }
    Ok(())
}

/// A finite coordinate in whole millimetres, exactly representable in `f32`.
fn finite_coord(limits: BoundaryLimits) -> BoxedStrategy<f32> {
    (-limits.max_coord_mm..=limits.max_coord_mm)
        .prop_map(|mm| mm as f32)
        .boxed()
}

/// A non-finite coordinate: `NaN`, `+INFINITY` or `-INFINITY`.
fn non_finite_coord() -> BoxedStrategy<f32> {
    prop_oneof![Just(f32::NAN), Just(f32::INFINITY), Just(f32::NEG_INFINITY)].boxed()
}

/// A vertex whose three coordinates are all finite.
fn finite_vertex(limits: BoundaryLimits) -> BoxedStrategy<Point3> {
    (
        finite_coord(limits),
        finite_coord(limits),
        finite_coord(limits),
    )
        .prop_map(|(x, y, z)| Point3 { x, y, z })
        .boxed()
}

/// A vertex carrying at least one non-finite coordinate; the remaining
/// coordinates stay finite so the draw isolates the non-finite clause.
fn non_finite_vertex(limits: BoundaryLimits) -> BoxedStrategy<Point3> {
    prop_oneof![
        (
            non_finite_coord(),
            finite_coord(limits),
            finite_coord(limits)
        )
            .prop_map(|(x, y, z)| Point3 { x, y, z }),
        (
            finite_coord(limits),
            non_finite_coord(),
            finite_coord(limits)
        )
            .prop_map(|(x, y, z)| Point3 { x, y, z }),
        (
            finite_coord(limits),
            finite_coord(limits),
            non_finite_coord()
        )
            .prop_map(|(x, y, z)| Point3 { x, y, z }),
        (non_finite_coord(), non_finite_coord(), non_finite_coord()).prop_map(|(x, y, z)| Point3 {
            x,
            y,
            z
        }),
    ]
    .boxed()
}

/// One plane: finite whole millimetres (a small value set, so duplicates and
/// descending orders occur naturally), a signed zero, `NaN` or `±INFINITY`.
fn plane(limits: BoundaryLimits) -> BoxedStrategy<f32> {
    let span = limits.max_coord_mm.max(1);
    let finite = (-span..=span).prop_map(|mm| mm as f32);
    prop_oneof![
        4 => finite,
        1 => Just(0.0f32),
        1 => Just(-0.0f32),
        1 => Just(f32::NAN),
        1 => Just(f32::INFINITY),
        1 => Just(f32::NEG_INFINITY),
    ]
    .boxed()
}

/// A plane vector of up to `max_planes` entries.
fn planes(limits: BoundaryLimits) -> BoxedStrategy<Vec<f32>> {
    prop::collection::vec(plane(limits), 0..=limits.max_planes).boxed()
}

/// Indices for the valid branch: in range by construction, triangle-multiple
/// length, and empty when the vertex table is empty (a non-empty table against
/// zero vertices would be out of range).
fn valid_indices(vertex_count: usize, limits: BoundaryLimits) -> BoxedStrategy<Vec<u32>> {
    if vertex_count == 0 {
        return Just(Vec::new()).boxed();
    }
    let max_triangles = (limits.max_indices / 3).max(1);
    let index = 0..(vertex_count as u32);
    prop::collection::vec((index.clone(), index.clone(), index), 0..=max_triangles)
        .prop_map(|triples: Vec<(u32, u32, u32)>| {
            triples
                .into_iter()
                .flat_map(|(a, b, c)| [a, b, c])
                .collect()
        })
        .boxed()
}

/// The valid branch: every clause of the predicate holds by construction, so
/// the accept direction of the iff oracle is exercised every campaign.
fn valid_case(limits: BoundaryLimits) -> BoxedStrategy<BoundaryCase> {
    prop::collection::vec(finite_vertex(limits), 0..=limits.max_indices)
        .prop_flat_map(move |vertices| {
            let indices = valid_indices(vertices.len(), limits);
            (Just(vertices), indices, planes(limits)).prop_map(|(vertices, indices, zs)| {
                BoundaryCase {
                    vertices,
                    indices,
                    zs,
                }
            })
        })
        .boxed()
}

/// The hostile branch: arbitrary `u32` indices (never masked into range),
/// arbitrary table lengths, and vertices that may carry non-finite
/// coordinates, so every rejection branch is genuinely exercised.
fn hostile_case(limits: BoundaryLimits) -> BoxedStrategy<BoundaryCase> {
    let vertex = prop_oneof![
        2 => finite_vertex(limits),
        1 => non_finite_vertex(limits),
    ];
    (
        prop::collection::vec(vertex, 0..=limits.max_indices),
        prop::collection::vec(any::<u32>(), 0..=limits.max_indices),
        planes(limits),
    )
        .prop_map(|(vertices, indices, zs)| BoundaryCase {
            vertices,
            indices,
            zs,
        })
        .boxed()
}

/// The all-non-finite branch: every vertex carries at least one non-finite
/// coordinate, so the no-geometry clause is asserted on every such draw.
fn all_non_finite_case(limits: BoundaryLimits) -> BoxedStrategy<BoundaryCase> {
    (
        prop::collection::vec(non_finite_vertex(limits), 1..=limits.max_indices),
        prop::collection::vec(any::<u32>(), 0..=limits.max_indices),
        planes(limits),
    )
        .prop_map(|(vertices, indices, zs)| BoundaryCase {
            vertices,
            indices,
            zs,
        })
        .boxed()
}

/// The campaign strategy: valid, hostile and all-non-finite branches, so both
/// directions of the iff oracle and the no-geometry clause are exercised every
/// campaign.
pub fn case_strategy(limits: BoundaryLimits) -> BoxedStrategy<BoundaryCase> {
    prop_oneof![
        1 => valid_case(limits),
        2 => hostile_case(limits),
        1 => all_non_finite_case(limits),
    ]
    .boxed()
}

/// Assert the totality clause for one mesh and plane vector: exactly one
/// layer per plane. A panic inside `slice_mesh_ex` fails the witness before
/// this returns.
fn assert_layer_count(mesh: &IndexedTriangleSet, zs: &[f32]) {
    let layers = slice_mesh_ex(mesh, zs);
    assert_eq!(
        layers.len(),
        zs.len(),
        "witness: one layer per plane for zs={zs:?}"
    );
}

/// Assert the no-geometry clause: an all-non-finite mesh yields exactly one
/// empty layer per plane, at any plane vector.
fn assert_no_geometry(mesh: &IndexedTriangleSet, zs: &[f32]) {
    let layers = slice_mesh_ex(mesh, zs);
    assert_eq!(
        layers.len(),
        zs.len(),
        "witness: one layer per plane for zs={zs:?}"
    );
    assert!(
        layers.iter().all(|layer| layer.is_empty()),
        "witness: an all-non-finite mesh emits no geometry at zs={zs:?}"
    );
}

/// Deterministic witnesses for every clause and convention, run before the
/// generated campaign so no branch depends on RNG frequency.
pub fn deterministic_witnesses() {
    // A valid two-triangle set: the predicate and the SUT agree on `Ok`, and
    // slice_mesh_ex returns exactly one layer per plane for every plane shape,
    // including descending, duplicate, signed-zero and non-finite vectors.
    let quad = IndexedTriangleSet {
        vertices: vec![
            Point3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            Point3 {
                x: 1.0,
                y: 0.0,
                z: 0.0,
            },
            Point3 {
                x: 1.0,
                y: 1.0,
                z: 1.0,
            },
            Point3 {
                x: 0.0,
                y: 1.0,
                z: 1.0,
            },
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
    };
    assert!(
        validate_mesh(&quad).is_ok(),
        "witness: the valid quad must validate"
    );
    assert_layer_count(&quad, &[0.5]);
    assert_layer_count(&quad, &[2.0, 1.0]);
    assert_layer_count(&quad, &[-0.0, 0.0]);
    assert_layer_count(&quad, &[1.0, 1.0]);
    assert_layer_count(&quad, &[f32::NAN]);
    assert_layer_count(&quad, &[f32::INFINITY, f32::NEG_INFINITY]);
    assert_layer_count(&quad, &[]);

    // Each rejection clause, pinned to its exact variant.
    let partial = IndexedTriangleSet {
        vertices: quad.vertices.clone(),
        indices: vec![0, 1, 2, 0, 1, 2, 0],
    };
    assert!(
        matches!(
            validate_mesh(&partial),
            Err(MeshValidationError::IndexCountNotTriangleMultiple { len: 7 })
        ),
        "witness: a 7-index table must be IndexCountNotTriangleMultiple {{ len: 7 }}"
    );
    let bomb = IndexedTriangleSet {
        vertices: quad.vertices.clone(),
        indices: vec![0, 1, 4],
    };
    assert!(
        matches!(
            validate_mesh(&bomb),
            Err(MeshValidationError::IndexOutOfRange {
                triangle: 0,
                index: 4,
                vertex_count: 4
            })
        ),
        "witness: index 4 against 4 vertices must be IndexOutOfRange"
    );
    let mut nan_vertices = quad.vertices.clone();
    nan_vertices[2].z = f32::NAN;
    let nan_mesh = IndexedTriangleSet {
        vertices: nan_vertices,
        indices: vec![0, 1, 2],
    };
    assert!(
        matches!(
            validate_mesh(&nan_mesh),
            Err(MeshValidationError::NonFiniteVertex { index: 2 })
        ),
        "witness: a NaN vertex at ordinal 2 must be NonFiniteVertex {{ index: 2 }}"
    );

    // An all-non-finite mesh yields no geometry at any plane, hostile planes
    // included.
    let all_nan = IndexedTriangleSet {
        vertices: vec![
            Point3 {
                x: f32::NAN,
                y: 0.0,
                z: 0.0,
            },
            Point3 {
                x: 0.0,
                y: f32::INFINITY,
                z: 0.0,
            },
            Point3 {
                x: 0.0,
                y: 0.0,
                z: f32::NEG_INFINITY,
            },
        ],
        indices: vec![0, 1, 2],
    };
    assert!(
        validate_mesh(&all_nan).is_err(),
        "witness: the all-non-finite mesh must not validate"
    );
    assert_no_geometry(&all_nan, &[0.0, 0.5, 1.0]);
    assert_no_geometry(&all_nan, &[f32::NAN, f32::INFINITY, f32::NEG_INFINITY]);
    assert_no_geometry(&all_nan, &[]);

    // Empty conventions: the empty set is valid, and an empty mesh still
    // yields one (empty) layer per plane.
    let empty = IndexedTriangleSet::default();
    assert!(
        validate_mesh(&empty).is_ok(),
        "witness: the empty set is valid"
    );
    assert!(
        slice_mesh_ex(&empty, &[]).is_empty(),
        "witness: no planes means no layers"
    );
    let one = slice_mesh_ex(&empty, &[0.0]);
    assert_eq!(one.len(), 1, "witness: one plane means one layer");
    assert!(one[0].is_empty(), "witness: an empty mesh layer is empty");
}

/// Run the registry-selected `H-MESH-BOUNDARY` property.
pub fn run_property() {
    let run = PropertyRun::new(PROPERTY_ID, TEST_NAME).expect("H-MESH-BOUNDARY registry context");
    let raw = RawBoundaryBounds::read(&run).expect("H-MESH-BOUNDARY bound keys");
    let limits = checked_limits(raw).expect("H-MESH-BOUNDARY checked profile bounds");
    deterministic_witnesses();
    let strategy = case_strategy(limits);
    run.check(&strategy, |case, _guard| check_case(&case))
        .expect("H-MESH-BOUNDARY boundary totality");
}
