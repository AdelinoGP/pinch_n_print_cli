#![allow(missing_docs)]

//! TDD tests for packet `rust-audit-remediation_07_mesh-input-hardening` Step 1 —
//! the `IndexedTriangleSet` mesh validator (`validate_mesh`, `MeshValidationError`)
//! and its two delegating faces (`IndexedTriangleSet::validate`,
//! `IndexedTriangleSet::try_new`).
//!
//! Acceptance criteria exercised:
//!   - AC-1:  `try_new` accepts a valid two-triangle set and returns it unchanged;
//!     the serde and struct-literal contract is untouched — a JSON payload with an
//!     out-of-range index still deserializes and is then rejected by `validate_mesh`,
//!     and `IndexedTriangleSet { vertices, indices }` still constructs.
//!   - AC-2:  `MeshValidationError`'s `Display` names the offending value for each
//!     variant, and the error is `std::error::Error`.
//!   - AC-N1: an index exactly one past the vertex table is `IndexOutOfRange`
//!     naming the triangle ordinal, the index and the vertex count; the same mesh
//!     at the last valid index is accepted.
//!   - AC-N2: a NaN / infinite vertex coordinate is `NonFiniteVertex` naming the
//!     vertex ordinal.
//!   - AC-N3: an index count that is not a multiple of three is
//!     `IndexCountNotTriangleMultiple` naming the count.
//!
//! The three conditions are checked in the order count → range → finiteness
//! (implementation-plan Step 1); the precedence pins below lock that order.

use slicer_ir::{validate_mesh, IndexedTriangleSet, MeshValidationError, Point3};

fn point(x: f32, y: f32, z: f32) -> Point3 {
    Point3 { x, y, z }
}

/// A unit quad: four finite vertices, two triangles, every index in range.
fn quad() -> (Vec<Point3>, Vec<u32>) {
    let vertices = vec![
        point(0.0, 0.0, 0.0),
        point(1.0, 0.0, 0.0),
        point(1.0, 1.0, 0.0),
        point(0.0, 1.0, 0.0),
    ];
    let indices = vec![0, 1, 2, 0, 2, 3];
    (vertices, indices)
}

// ============================================================================
// AC-1: try_new accepts a valid set; serde and literal contract unchanged
// ============================================================================

#[test]
fn try_new_accepts_a_valid_two_triangle_set_and_preserves_the_serde_and_literal_contract() {
    let (vertices, indices) = quad();

    // The plain struct literal still constructs (literal contract unchanged).
    let literal = IndexedTriangleSet {
        vertices: vertices.clone(),
        indices: indices.clone(),
    };

    // try_new accepts the same two-triangle set and returns it unchanged.
    let built = IndexedTriangleSet::try_new(vertices.clone(), indices.clone())
        .expect("a valid two-triangle set must be accepted by try_new");
    assert_eq!(built, literal);
    assert!(built.validate().is_ok());
    assert!(validate_mesh(&built).is_ok());

    // The serde contract is unchanged: a JSON payload whose indices contain an
    // out-of-range value still DESERIALIZES ...
    let payload = r#"{"vertices":[{"x":0.0,"y":0.0,"z":0.0},{"x":1.0,"y":0.0,"z":0.0},{"x":1.0,"y":1.0,"z":0.0},{"x":0.0,"y":1.0,"z":0.0}],"indices":[0,1,2,0,9,3]}"#;
    let decoded: IndexedTriangleSet = serde_json::from_str(payload)
        .expect("an out-of-range index must not break deserialization");
    assert_eq!(decoded.indices, vec![0, 1, 2, 0, 9, 3]);
    assert_eq!(decoded.vertices.len(), 4);

    // ... and is then rejected by validate_mesh (validation is opt-in, not serde).
    assert_eq!(
        validate_mesh(&decoded),
        Err(MeshValidationError::IndexOutOfRange {
            triangle: 1,
            index: 9,
            vertex_count: 4,
        })
    );
    assert!(
        IndexedTriangleSet::try_new(decoded.vertices.clone(), decoded.indices.clone()).is_err()
    );

    // Default still derives, and an empty set is valid.
    let empty = IndexedTriangleSet::default();
    assert!(validate_mesh(&empty).is_ok(), "an empty set is valid");
    assert!(IndexedTriangleSet::try_new(Vec::new(), Vec::new()).is_ok());
}

// ============================================================================
// AC-2: Display names the offending value; the error is std::error::Error
// ============================================================================

#[test]
fn validation_error_messages_name_the_offending_value() {
    // IndexCountNotTriangleMultiple prints the count (7).
    let (vertices, _) = quad();
    let seven_indices = IndexedTriangleSet {
        vertices: vertices.clone(),
        indices: vec![0, 1, 2, 0, 1, 2, 0],
    };
    let err = validate_mesh(&seven_indices).unwrap_err();
    assert_eq!(
        err,
        MeshValidationError::IndexCountNotTriangleMultiple { len: 7 }
    );
    let msg = err.to_string();
    assert!(
        msg.contains('7'),
        "IndexCountNotTriangleMultiple must print the count 7, got: {msg}"
    );

    // IndexOutOfRange prints the index (9), the vertex count (5) and the
    // triangle ordinal (2) — three distinct digits, each named exactly once.
    let five_vertices = vec![
        point(0.0, 0.0, 0.0),
        point(1.0, 0.0, 0.0),
        point(2.0, 0.0, 0.0),
        point(3.0, 0.0, 0.0),
        point(4.0, 0.0, 0.0),
    ];
    let bad_index = IndexedTriangleSet {
        vertices: five_vertices,
        indices: vec![0, 1, 2, 0, 1, 2, 0, 9, 1],
    };
    let err = validate_mesh(&bad_index).unwrap_err();
    assert_eq!(
        err,
        MeshValidationError::IndexOutOfRange {
            triangle: 2,
            index: 9,
            vertex_count: 5,
        }
    );
    let msg = err.to_string();
    assert!(
        msg.contains('9'),
        "IndexOutOfRange must print the offending index 9, got: {msg}"
    );
    assert!(
        msg.contains('5'),
        "IndexOutOfRange must print the vertex count 5, got: {msg}"
    );
    assert!(
        msg.contains('2'),
        "IndexOutOfRange must print the triangle ordinal 2, got: {msg}"
    );

    // NonFiniteVertex prints the vertex ordinal (3).
    let nan_vertex = IndexedTriangleSet {
        vertices: vec![
            point(0.0, 0.0, 0.0),
            point(1.0, 0.0, 0.0),
            point(1.0, 1.0, 0.0),
            point(0.0, 1.0, f32::NAN),
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
    };
    let err = validate_mesh(&nan_vertex).unwrap_err();
    assert_eq!(err, MeshValidationError::NonFiniteVertex { index: 3 });
    let msg = err.to_string();
    assert!(
        msg.contains('3'),
        "NonFiniteVertex must print the vertex ordinal 3, got: {msg}"
    );

    // The error is std::error::Error: a Box<dyn Error> accepts it and still
    // renders the offending value through the trait object.
    let boxed: Box<dyn std::error::Error> = Box::new(err);
    let boxed_msg = boxed.to_string();
    assert!(
        boxed_msg.contains('3'),
        "the boxed error must render the vertex ordinal 3, got: {boxed_msg}"
    );
}

// ============================================================================
// AC-N1: an index exactly one past the vertex table is rejected; one inside is not
// ============================================================================

#[test]
fn try_new_rejects_an_index_outside_the_vertex_table() {
    // Four vertices (valid ordinals 0..=3); the second triangle references
    // index 4 — exactly one past the end of the vertex table.
    let (vertices, _) = quad();
    let bad_indices = vec![0, 1, 2, 0, 4, 2];

    let err = IndexedTriangleSet::try_new(vertices.clone(), bad_indices.clone()).unwrap_err();
    assert_eq!(
        err,
        MeshValidationError::IndexOutOfRange {
            triangle: 1,
            index: 4,
            vertex_count: 4,
        }
    );

    // The free validator is the single owner and agrees.
    let set = IndexedTriangleSet {
        vertices: vertices.clone(),
        indices: bad_indices,
    };
    assert_eq!(
        validate_mesh(&set),
        Err(MeshValidationError::IndexOutOfRange {
            triangle: 1,
            index: 4,
            vertex_count: 4,
        })
    );
    assert!(set.validate().is_err());

    // The same mesh with the offending index moved to the last valid ordinal
    // (3) is accepted and returned unchanged.
    let good_indices = vec![0, 1, 2, 0, 3, 2];
    let ok = IndexedTriangleSet::try_new(vertices.clone(), good_indices.clone())
        .expect("index 3 is inside a four-vertex table");
    assert_eq!(
        ok,
        IndexedTriangleSet {
            vertices,
            indices: good_indices,
        }
    );

    // Precedence pin: the range check fires before the finiteness check, so a
    // mesh with both an out-of-range index and a NaN vertex reports the range
    // violation (implementation-plan Step 1: count → range → finiteness).
    let both_bad = IndexedTriangleSet {
        vertices: vec![
            point(0.0, 0.0, 0.0),
            point(1.0, 0.0, 0.0),
            point(1.0, 1.0, f32::NAN),
            point(0.0, 1.0, 0.0),
        ],
        indices: vec![0, 1, 2, 0, 4, 2],
    };
    assert_eq!(
        validate_mesh(&both_bad),
        Err(MeshValidationError::IndexOutOfRange {
            triangle: 1,
            index: 4,
            vertex_count: 4,
        })
    );
}

// ============================================================================
// AC-N2: non-finite vertex coordinates are rejected, naming the ordinal
// ============================================================================

#[test]
fn try_new_rejects_a_non_finite_vertex() {
    // A vertex at ordinal 2 holding NaN in z.
    let nan_z_vertices = vec![
        point(0.0, 0.0, 0.0),
        point(1.0, 0.0, 0.0),
        point(1.0, 1.0, f32::NAN),
    ];
    let err = IndexedTriangleSet::try_new(nan_z_vertices.clone(), vec![0, 1, 2]).unwrap_err();
    assert_eq!(err, MeshValidationError::NonFiniteVertex { index: 2 });

    let nan_z_set = IndexedTriangleSet {
        vertices: nan_z_vertices,
        indices: vec![0, 1, 2],
    };
    assert_eq!(
        validate_mesh(&nan_z_set),
        Err(MeshValidationError::NonFiniteVertex { index: 2 })
    );

    // A vertex holding INFINITY in x, at ordinal 1.
    let inf_x_vertices = vec![
        point(0.0, 0.0, 0.0),
        point(f32::INFINITY, 0.0, 0.0),
        point(1.0, 1.0, 0.0),
    ];
    let err = IndexedTriangleSet::try_new(inf_x_vertices.clone(), vec![0, 1, 2]).unwrap_err();
    assert_eq!(err, MeshValidationError::NonFiniteVertex { index: 1 });

    let inf_x_set = IndexedTriangleSet {
        vertices: inf_x_vertices,
        indices: vec![0, 1, 2],
    };
    assert_eq!(
        validate_mesh(&inf_x_set),
        Err(MeshValidationError::NonFiniteVertex { index: 1 })
    );

    // NEG_INFINITY in y is non-finite too, at ordinal 0.
    let neg_inf_y_set = IndexedTriangleSet {
        vertices: vec![
            point(0.0, f32::NEG_INFINITY, 0.0),
            point(1.0, 0.0, 0.0),
            point(1.0, 1.0, 0.0),
        ],
        indices: vec![0, 1, 2],
    };
    assert_eq!(
        validate_mesh(&neg_inf_y_set),
        Err(MeshValidationError::NonFiniteVertex { index: 0 })
    );
}

// ============================================================================
// AC-N3: an index count that is not a multiple of three is rejected
// ============================================================================

#[test]
fn try_new_rejects_a_trailing_partial_triangle() {
    // Seven indices: two full triangles plus a trailing partial triple.
    let (vertices, _) = quad();
    let indices = vec![0, 1, 2, 0, 2, 3, 0];

    let err = IndexedTriangleSet::try_new(vertices.clone(), indices.clone()).unwrap_err();
    assert_eq!(
        err,
        MeshValidationError::IndexCountNotTriangleMultiple { len: 7 }
    );

    let set = IndexedTriangleSet { vertices, indices };
    assert_eq!(
        validate_mesh(&set),
        Err(MeshValidationError::IndexCountNotTriangleMultiple { len: 7 })
    );
    assert!(set.validate().is_err());

    // Precedence pin: the count check fires before the range check, so a
    // seven-index table whose last index is also out of range still reports
    // the count violation (implementation-plan Step 1: count → range →
    // finiteness).
    let (vertices, _) = quad();
    let count_and_range_bad = IndexedTriangleSet {
        vertices,
        indices: vec![0, 1, 2, 0, 2, 3, 99],
    };
    assert_eq!(
        validate_mesh(&count_and_range_bad),
        Err(MeshValidationError::IndexCountNotTriangleMultiple { len: 7 })
    );
}
