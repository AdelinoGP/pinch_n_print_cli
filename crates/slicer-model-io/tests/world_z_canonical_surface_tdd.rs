//! TDD regression tests for TASK-158: world-space Z canonical surface.
//!
//! These tests prove that `object_world_z_extent` is the sole canonical path
//! for reading an object's world-space Z range.  They lock in three invariants:
//!
//!   1. Identity transform   â†’ world Z == vertex Z (no accidental offset).
//!   2. Z translation        â†’ world Z = vertex Z + translate_z (transform is applied).
//!   3. Non-trivial mesh     â†’ world Z covers the full vertex span after transform.
//!
//! If any code path silently returns object-local Z (skipping the transform),
//! the translated-object tests will fail with the wrong numeric bounds.
//!
//! Acceptance criterion: `cargo test -p slicer-model-io --test world_z_canonical_surface_tdd`

#![allow(missing_docs)]

mod common;

use slicer_ir::{IndexedTriangleSet, ObjectMesh, Point3, Transform3d};
use slicer_model_io::loader::object_world_z_extent;

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn identity_matrix() -> [f64; 16] {
    let mut m = [0.0f64; 16];
    m[0] = 1.0;
    m[5] = 1.0;
    m[10] = 1.0;
    m[15] = 1.0;
    m
}

fn translation_matrix(tx: f64, ty: f64, tz: f64) -> [f64; 16] {
    // Column-major 4Ã—4: translation in column 3.
    let mut m = identity_matrix();
    m[12] = tx;
    m[13] = ty;
    m[14] = tz;
    m
}

fn make_object(vertices: Vec<Point3>, matrix: [f64; 16]) -> ObjectMesh {
    ObjectMesh {
        id: "test-object".to_string(),
        mesh: IndexedTriangleSet {
            vertices,
            indices: vec![],
        },
        transform: Transform3d { matrix },
        ..common::object_mesh_base()
    }
}

// ---------------------------------------------------------------------------
// AC-1: identity transform â€” world Z equals vertex Z
// ---------------------------------------------------------------------------

/// A mesh whose vertices span Z 0..20 with an identity transform must report
/// world Z [0.0, 20.0].  Any code path that ignores the transform would still
/// pass here, so this test anchors the baseline.
#[test]
fn identity_transform_world_z_equals_vertex_z() {
    let vertices = vec![
        Point3 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
        Point3 {
            x: 10.0,
            y: 10.0,
            z: 20.0,
        },
    ];
    let obj = make_object(vertices, identity_matrix());
    let (z_min, z_max) = object_world_z_extent(&obj)
        .expect("identity object with two vertices must yield an extent");

    assert!(
        (z_min - 0.0).abs() < 1e-5,
        "identity: z_min should be 0.0, got {z_min}"
    );
    assert!(
        (z_max - 20.0).abs() < 1e-5,
        "identity: z_max should be 20.0, got {z_max}"
    );
}

// ---------------------------------------------------------------------------
// AC-2: Z translation â€” world Z includes the translation offset
// ---------------------------------------------------------------------------

/// Translating an object +15 mm along Z must shift the world-space extent.
/// A code path that returns local vertex Z (0..5) instead of world Z (15..20)
/// would produce wrong bounds and fail this assertion.
#[test]
fn z_translation_shifts_world_z_extent() {
    let vertices = vec![
        Point3 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
        Point3 {
            x: 0.0,
            y: 0.0,
            z: 5.0,
        },
    ];
    let obj = make_object(vertices, translation_matrix(0.0, 0.0, 15.0));
    let (z_min, z_max) =
        object_world_z_extent(&obj).expect("translated object must yield an extent");

    assert!(
        (z_min - 15.0).abs() < 1e-5,
        "translated: world z_min should be 15.0, not local 0.0 â€” got {z_min}"
    );
    assert!(
        (z_max - 20.0).abs() < 1e-5,
        "translated: world z_max should be 20.0, not local 5.0 â€” got {z_max}"
    );
}

/// Negative Z translation must produce negative world-space Z.
/// This confirms the function is not clamping to local-space values.
#[test]
fn negative_z_translation_gives_negative_world_z() {
    let vertices = vec![
        Point3 {
            x: 0.0,
            y: 0.0,
            z: 10.0,
        },
        Point3 {
            x: 0.0,
            y: 0.0,
            z: 20.0,
        },
    ];
    // Shift down by 25 mm â†’ world Z spans [-15, -5].
    let obj = make_object(vertices, translation_matrix(0.0, 0.0, -25.0));
    let (z_min, z_max) =
        object_world_z_extent(&obj).expect("downward-translated object must yield an extent");

    assert!(
        (z_min - (-15.0)).abs() < 1e-5,
        "world z_min should be -15.0, got {z_min}"
    );
    assert!(
        (z_max - (-5.0)).abs() < 1e-5,
        "world z_max should be -5.0, got {z_max}"
    );
}

// ---------------------------------------------------------------------------
// AC-3: world Z covers the full vertex span (multi-vertex mesh)
// ---------------------------------------------------------------------------

/// A mesh with many vertices at different Z values must have its world-space
/// extent equal to the full span [min_vertex_z, max_vertex_z] when the
/// transform is identity.
#[test]
fn full_vertex_span_covered_by_world_z_extent() {
    let vertices: Vec<Point3> = (0..=10)
        .map(|i| Point3 {
            x: i as f32,
            y: 0.0,
            z: i as f32 * 4.8,
        })
        .collect();
    let expected_z_min = 0.0_f32;
    let expected_z_max = 10.0 * 4.8_f32;

    let obj = make_object(vertices, identity_matrix());
    let (z_min, z_max) =
        object_world_z_extent(&obj).expect("multi-vertex object must yield an extent");

    assert!(
        (z_min - expected_z_min).abs() < 1e-4,
        "multi-vertex z_min should be {expected_z_min}, got {z_min}"
    );
    assert!(
        (z_max - expected_z_max).abs() < 1e-4,
        "multi-vertex z_max should be {expected_z_max}, got {z_max}"
    );
}

// ---------------------------------------------------------------------------
// AC-4: zero-matrix transform is treated as identity (canonical convention)
// ---------------------------------------------------------------------------

/// A zero-matrix (all elements zero) must be treated as identity per the
/// canonical convention.  Fixtures that leave `Transform3d::matrix` uninitialised
/// all-zero must still get correct world-space Z.
#[test]
fn zero_matrix_treated_as_identity_canonical_surface() {
    let vertices = vec![
        Point3 {
            x: 0.0,
            y: 0.0,
            z: 3.0,
        },
        Point3 {
            x: 0.0,
            y: 0.0,
            z: 11.0,
        },
    ];
    let obj = make_object(vertices, [0.0f64; 16]);
    let (z_min, z_max) = object_world_z_extent(&obj)
        .expect("zero-matrix object must yield extent using identity convention");

    assert!(
        (z_min - 3.0).abs() < 1e-5,
        "zero-matrix z_min should be 3.0 (identity), got {z_min}"
    );
    assert!(
        (z_max - 11.0).abs() < 1e-5,
        "zero-matrix z_max should be 11.0 (identity), got {z_max}"
    );
}

// ---------------------------------------------------------------------------
// AC-5: XY translation does not alter world Z
// ---------------------------------------------------------------------------

/// A purely lateral (XY) translation must leave world-space Z unchanged
/// relative to the vertex coordinates.
#[test]
fn xy_translation_does_not_change_world_z() {
    let vertices = vec![
        Point3 {
            x: 0.0,
            y: 0.0,
            z: 2.0,
        },
        Point3 {
            x: 0.0,
            y: 0.0,
            z: 8.0,
        },
    ];
    let obj = make_object(vertices, translation_matrix(100.0, 50.0, 0.0));
    let (z_min, z_max) =
        object_world_z_extent(&obj).expect("XY-translated object must yield an extent");

    assert!(
        (z_min - 2.0).abs() < 1e-5,
        "XY-translate: world z_min should still be 2.0, got {z_min}"
    );
    assert!(
        (z_max - 8.0).abs() < 1e-5,
        "XY-translate: world z_max should still be 8.0, got {z_max}"
    );
}

// ---------------------------------------------------------------------------
// Rotation, scale and empty-mesh cases
// ---------------------------------------------------------------------------

/// A 90 degree rotation about X maps (x, y, z) to (x, -z, y), so a vertical rod
/// along +Z lies along -Y and its world Z span collapses to {0}: no extent.
#[test]
fn rotation_about_x_collapses_world_z_extent_to_none() {
    // Column-major storage: m[col * 4 + row].
    let mut m = [0.0f64; 16];
    m[0] = 1.0; // col 0 row 0: X stays X
    m[6] = 1.0; // col 1 row 2: +Y becomes +Z
    m[9] = -1.0; // col 2 row 1: +Z becomes -Y
    m[15] = 1.0;
    let vertices = vec![
        Point3 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
        Point3 {
            x: 0.0,
            y: 0.0,
            z: 10.0,
        },
    ];
    let obj = make_object(vertices, m);
    let extent = object_world_z_extent(&obj);

    assert!(
        extent.is_none(),
        "rotated rod has zero world Z span, got {extent:?}"
    );
}

/// A Z scale of 2 must double the world-space extent.
#[test]
fn z_scale_doubles_world_z_extent() {
    let mut m = identity_matrix();
    m[10] = 2.0;
    let vertices = vec![
        Point3 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
        Point3 {
            x: 0.0,
            y: 0.0,
            z: 20.0,
        },
    ];
    let obj = make_object(vertices, m);
    let (z_min, z_max) = object_world_z_extent(&obj).expect("scaled object must yield an extent");

    assert!(
        (z_min - 0.0).abs() < 1e-5,
        "scaled: z_min should be 0.0, got {z_min}"
    );
    assert!(
        (z_max - 40.0).abs() < 1e-5,
        "scaled: z_max should be 40.0, got {z_max}"
    );
}

/// A mesh without vertices has no world-space Z extent.
#[test]
fn empty_mesh_has_no_world_z_extent() {
    let obj = make_object(vec![], identity_matrix());
    let extent = object_world_z_extent(&obj);

    assert!(
        extent.is_none(),
        "empty mesh must yield None, got {extent:?}"
    );
}

/// AC-4 differential leg (packet rust-audit-remediation_10 step 2):
/// `object_world_z_extent` must return the same `Some((z_min, z_max))` for the
/// legacy `[0.0; 16]` matrix and for `Transform3d::IDENTITY`, on a fixture
/// whose vertices are not all `z == 0` and whose extent is non-degenerate so
/// an error path cannot pass.
#[test]
fn zero_transform_extent_equals_identity_transform_extent() {
    let vertices = vec![
        Point3 {
            x: 0.0,
            y: 0.0,
            z: 1.5,
        },
        Point3 {
            x: 10.0,
            y: 10.0,
            z: 20.0,
        },
        Point3 {
            x: 5.0,
            y: 2.0,
            z: 7.25,
        },
    ];
    let zero_obj = make_object(vertices.clone(), [0.0f64; 16]);
    let identity_obj = make_object(vertices, Transform3d::IDENTITY.matrix);

    let zero_extent = object_world_z_extent(&zero_obj);
    let identity_extent = object_world_z_extent(&identity_obj);

    assert_eq!(
        zero_extent, identity_extent,
        "the legacy zero matrix and the identity diagonal must give the same world Z extent"
    );
    let (z_min, z_max) =
        identity_extent.expect("non-degenerate fixture must yield an extent, not None");
    assert!(
        z_max > z_min,
        "extent must be non-degenerate so an error path cannot pass, got ({z_min}, {z_max})"
    );
    assert_eq!(
        (z_min, z_max),
        (1.5, 20.0),
        "the shared extent is the raw vertex Z span (identity convention)"
    );
}

/// AC-N2 (packet rust-audit-remediation_10 step 3): a legacy serialized
/// `ObjectMesh` whose `transform.matrix` is `[0.0; 16]` still deserializes
/// and still reads as identity through the public reader. `Default` is not
/// what makes that work — the wire form names its sixteen zeros explicitly,
/// and `object_world_z_extent` decodes them through
/// `Transform3d::is_all_zero_matrix`. This is the test that proves flipping
/// `Default` did not remove the legacy arm.
#[test]
fn legacy_zero_matrix_object_mesh_reads_as_identity() {
    // Legacy wire form recorded before packet 10 flipped `Default`.
    let legacy_json = r#"{
        "id": "legacy-zero",
        "mesh": {
            "vertices": [
                { "x": 0.0, "y": 0.0, "z": 1.5 },
                { "x": 10.0, "y": 10.0, "z": 20.0 },
                { "x": 5.0, "y": 2.0, "z": 7.25 }
            ],
            "indices": []
        },
        "transform": {
            "matrix": [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]
        },
        "config": { "data": {} },
        "modifier_volumes": [],
        "paint_data": null
    }"#;
    let legacy: ObjectMesh =
        serde_json::from_str(legacy_json).expect("legacy zero-matrix ObjectMesh must deserialize");

    let identity_obj = make_object(
        vec![
            Point3 {
                x: 0.0,
                y: 0.0,
                z: 1.5,
            },
            Point3 {
                x: 10.0,
                y: 10.0,
                z: 20.0,
            },
            Point3 {
                x: 5.0,
                y: 2.0,
                z: 7.25,
            },
        ],
        Transform3d::IDENTITY.matrix,
    );

    assert_eq!(
        object_world_z_extent(&legacy),
        object_world_z_extent(&identity_obj),
        "the deserialized zero matrix must read as identity through object_world_z_extent"
    );
    assert_eq!(
        object_world_z_extent(&legacy),
        Some((1.5, 20.0)),
        "the shared extent is non-degenerate so an error path cannot pass"
    );
    assert!(
        Transform3d::is_identity_matrix(&legacy.transform.matrix),
        "the legacy zero matrix must classify as identity through the shared reader"
    );
}
