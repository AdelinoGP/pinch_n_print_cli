#![allow(missing_docs)]
//! Regression tests for bed placement.
//!
//! `tmp/base.stl`-shaped models are authored far from the origin and below the
//! plate (that model sits at X ~ -728, z_min = -75.7). Before placement the
//! slicer emitted those raw coordinates, so the print was both off the plate in
//! XY and truncated at z = 0 — 116 layers instead of 495.

use slicer_ir::{
    BoundingBox3, IndexedTriangleSet, MeshIR, ObjectConfig, ObjectMesh, Point3, SemVer,
};
use slicer_model_io::{
    bed_center_mm, bed_overflow_mm, place_bare_mesh_on_bed, BedOverflow, BedShapeDefect,
};
use std::collections::HashMap;

fn p3(x: f32, y: f32, z: f32) -> Point3 {
    Point3 { x, y, z }
}

/// A hand-built object using the all-zero identity convention these fixtures
/// share. The production loader's `assemble_object` instead writes a real
/// identity matrix; the `identity_matrix_placement_...` regression covers that
/// shape.
fn object(id: &str, vertices: Vec<Point3>) -> ObjectMesh {
    ObjectMesh {
        id: id.to_string(),
        mesh: IndexedTriangleSet {
            indices: (0..vertices.len() as u32).collect(),
            vertices,
        },
        transform: slicer_ir::Transform3d { matrix: [0.0; 16] },
        config: ObjectConfig {
            data: HashMap::new(),
        },
        modifier_volumes: vec![],
        paint_data: None,
        ..Default::default()
    }
}

fn mesh_of(objects: Vec<ObjectMesh>) -> MeshIR {
    MeshIR {
        schema_version: SemVer {
            major: 1,
            minor: 0,
            patch: 0,
        },
        objects,
        build_volume: BoundingBox3 {
            min: p3(0.0, 0.0, 0.0),
            max: p3(0.0, 0.0, 0.0),
        },
    }
}

/// Raw-vertex AABB, valid for the all-zero fixture convention and for objects
/// whose placement shifted the vertices.
fn world_aabb(mesh: &MeshIR) -> (Point3, Point3) {
    let mut lo = p3(f32::INFINITY, f32::INFINITY, f32::INFINITY);
    let mut hi = p3(f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    for o in &mesh.objects {
        for v in &o.mesh.vertices {
            lo = p3(lo.x.min(v.x), lo.y.min(v.y), lo.z.min(v.z));
            hi = p3(hi.x.max(v.x), hi.y.max(v.y), hi.z.max(v.z));
        }
    }
    (lo, hi)
}

fn identity_transform() -> slicer_ir::Transform3d {
    let mut matrix = [0.0f64; 16];
    matrix[0] = 1.0;
    matrix[5] = 1.0;
    matrix[10] = 1.0;
    matrix[15] = 1.0;
    slicer_ir::Transform3d { matrix }
}

/// World-space AABB, applying the zero-matrix-is-identity convention. This is
/// the space the prepass slices (`object_world_mesh`) and `MeshIR::build_volume`
/// is required to track.
fn world_aabb_transformed(mesh: &MeshIR) -> (Point3, Point3) {
    let mut lo = p3(f32::INFINITY, f32::INFINITY, f32::INFINITY);
    let mut hi = p3(f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    for object in &mesh.objects {
        let m = &object.transform.matrix;
        let identity = m.iter().all(|value| *value == 0.0);
        for vertex in &object.mesh.vertices {
            let world = if identity {
                *vertex
            } else {
                let (x, y, z) = (
                    f64::from(vertex.x),
                    f64::from(vertex.y),
                    f64::from(vertex.z),
                );
                p3(
                    (m[0] * x + m[4] * y + m[8] * z + m[12]) as f32,
                    (m[1] * x + m[5] * y + m[9] * z + m[13]) as f32,
                    (m[2] * x + m[6] * y + m[10] * z + m[14]) as f32,
                )
            };
            lo = p3(lo.x.min(world.x), lo.y.min(world.y), lo.z.min(world.z));
            hi = p3(hi.x.max(world.x), hi.y.max(world.y), hi.z.max(world.z));
        }
    }
    (lo, hi)
}

/// The `tmp/base.stl` case: far off-origin in XY and sunk below the plate.
#[test]
fn far_off_origin_model_is_centred_and_dropped_onto_the_bed() {
    let mut mesh = mesh_of(vec![object(
        "base",
        vec![
            p3(-780.0, 25.0, -75.0),
            p3(-680.0, 70.0, 20.0),
            p3(-730.0, 50.0, -30.0),
        ],
    )]);

    let placement = place_bare_mesh_on_bed(&mut mesh, (125.0, 125.0)).expect("placeable");

    let (lo, hi) = world_aabb(&mesh);
    assert!(
        (lo.z - 0.0).abs() < 1e-3,
        "model must rest on the plate, got z_min {}",
        lo.z
    );
    assert!(
        ((lo.x + hi.x) / 2.0 - 125.0).abs() < 1e-3,
        "X centre should be the bed centre, got {}",
        (lo.x + hi.x) / 2.0
    );
    assert!(
        ((lo.y + hi.y) / 2.0 - 125.0).abs() < 1e-3,
        "Y centre should be the bed centre, got {}",
        (lo.y + hi.y) / 2.0
    );
    assert!((placement.dz - 75.0).abs() < 1e-3, "dz lifts z_min to 0");
}

/// Placement is a rigid-body move: multi-object scenes keep their arrangement.
#[test]
fn multi_object_relative_positions_are_preserved() {
    let mut mesh = mesh_of(vec![
        object(
            "a",
            vec![p3(0.0, 0.0, 0.0), p3(10.0, 0.0, 0.0), p3(0.0, 10.0, 10.0)],
        ),
        object(
            "b",
            vec![p3(40.0, 0.0, 0.0), p3(50.0, 0.0, 0.0), p3(40.0, 10.0, 10.0)],
        ),
    ]);

    let before = mesh.objects[1].mesh.vertices[0].x - mesh.objects[0].mesh.vertices[0].x;
    place_bare_mesh_on_bed(&mut mesh, (125.0, 125.0)).expect("placeable");
    let after = mesh.objects[1].mesh.vertices[0].x - mesh.objects[0].mesh.vertices[0].x;

    assert!(
        (before - after).abs() < 1e-4,
        "inter-object spacing changed: {before} -> {after}"
    );
}

/// An already-centred, already-grounded model is left alone.
#[test]
fn already_placed_model_is_not_moved() {
    let mut mesh = mesh_of(vec![object(
        "centred",
        vec![
            p3(120.0, 120.0, 0.0),
            p3(130.0, 120.0, 0.0),
            p3(125.0, 130.0, 5.0),
        ],
    )]);

    let placement = place_bare_mesh_on_bed(&mut mesh, (125.0, 125.0)).expect("placeable");
    assert!(placement.dx.abs() < 1e-4);
    assert!(placement.dy.abs() < 1e-4);
    assert!(placement.dz.abs() < 1e-4);
}

/// `build_volume` is the model AABB, so it must follow the model.
#[test]
fn build_volume_tracks_the_placed_model() {
    let mut mesh = mesh_of(vec![object(
        "m",
        vec![
            p3(-500.0, -500.0, -10.0),
            p3(-490.0, -500.0, -10.0),
            p3(-500.0, -490.0, 0.0),
        ],
    )]);

    place_bare_mesh_on_bed(&mut mesh, (125.0, 125.0)).expect("placeable");

    let (lo, hi) = world_aabb(&mesh);
    assert!((mesh.build_volume.min.x - lo.x).abs() < 1e-3);
    assert!((mesh.build_volume.max.z - hi.z).abs() < 1e-3);
    assert!((mesh.build_volume.min.z - 0.0).abs() < 1e-3);
}

/// Regression: an identity-matrix object's placement must update
/// `MeshIR::build_volume` to the **post-placement world-space** AABB union.
///
/// Root cause: `place_bare_mesh_on_bed` recomputed `build_volume` with
/// `compute_bounding_box_union` over **raw** mesh vertices. The loader
/// assembles every object with a *real* identity matrix (`assemble_object`),
/// not the all-zero fixture convention, so placement folds the translation
/// into `ObjectMesh::transform.matrix` and leaves the vertices untouched. The
/// raw-vertex recompute therefore preserved the pre-placement box, while the
/// prepass slices world-space geometry
/// (`slicer_core::algos::prepass_slice::object_world_mesh`) and
/// `crates/pnp-cli/src/visual_debug.rs`'s `mesh_xy_bounds` reads
/// `build_volume` as the world-space model extent.
///
/// Formerly failing input: this single identity-matrix object at
/// x[-500,-490], y[-500,-490], z[-10,0], placed at bed centre (125,125),
/// reported `build_volume.min.x == -500` and `build_volume.max.z == 0`
/// instead of the placed world union x[120,130], y[120,130], z[0,10].
#[test]
fn identity_matrix_placement_updates_build_volume_to_the_world_union() {
    let vertices = vec![
        p3(-500.0, -500.0, -10.0),
        p3(-490.0, -500.0, -10.0),
        p3(-500.0, -490.0, 0.0),
    ];
    let mut mesh = mesh_of(vec![object("identity-matrix", vertices.clone())]);
    mesh.objects[0].transform = identity_transform();
    let (pre_lo, pre_hi) = world_aabb_transformed(&mesh);
    mesh.build_volume = BoundingBox3 {
        min: pre_lo,
        max: pre_hi,
    };

    let placement = place_bare_mesh_on_bed(&mut mesh, (125.0, 125.0)).expect("placeable");
    assert_eq!(
        (placement.dx, placement.dy, placement.dz),
        (620.0, 620.0, 10.0)
    );
    assert_eq!(
        mesh.objects[0].mesh.vertices, vertices,
        "the real identity-matrix branch folds the shift into transform.matrix"
    );
    assert_eq!(
        (
            mesh.objects[0].transform.matrix[12],
            mesh.objects[0].transform.matrix[13],
            mesh.objects[0].transform.matrix[14],
        ),
        (620.0, 620.0, 10.0)
    );

    let (lo, hi) = world_aabb_transformed(&mesh);
    assert_eq!((lo.x, lo.y, lo.z), (120.0, 120.0, 0.0));
    assert_eq!((hi.x, hi.y, hi.z), (130.0, 130.0, 10.0));
    assert_eq!(
        mesh.build_volume,
        BoundingBox3 { min: lo, max: hi },
        "build_volume must be the post-placement world AABB union; the former raw-vertex \
         recompute kept x[-500,-490], y[-500,-490], z[-10,0]"
    );
}

/// AC-4 differential leg (packet rust-audit-remediation_10 step 2). The two
/// writers diverge by design, so each is compared on what it actually
/// promises:
///
/// - `place_bare_mesh_on_bed` shifts a zero-matrix object's vertices and
///   leaves the matrix zero, while an `IDENTITY` object keeps its vertices
///   and folds the same shift into `transform.matrix[12..14]` — so the two
///   runs are compared in **world space**: same `BedPlacement`, same placed
///   world AABB, same refreshed `mesh.build_volume` (the vertex arrays
///   themselves differ; `identity_matrix_placement_updates_build_volume_to_the_world_union`
///   pins that branch).
/// - `ensure_objects_on_bed` routes both transforms through the identity
///   reader and shifts vertices in either case, so there the vertex sets are
///   asserted identical and each run's `transform.matrix` is asserted
///   unchanged (the shift lives in the vertices for both).
#[test]
fn place_bare_mesh_zero_transform_shifts_vertices_like_identity() {
    let vertices = vec![
        p3(-500.0, -500.0, -10.0),
        p3(-490.0, -500.0, -10.0),
        p3(-500.0, -490.0, 0.0),
    ];

    // --- place_bare_mesh_on_bed, compared in world space. ------------------
    let mut zero_mesh = mesh_of(vec![object("place", vertices.clone())]);
    let mut identity_mesh = mesh_of(vec![object("place", vertices.clone())]);
    identity_mesh.objects[0].transform = slicer_ir::Transform3d::IDENTITY;

    let zero_placement =
        place_bare_mesh_on_bed(&mut zero_mesh, (125.0, 125.0)).expect("zero mesh placeable");
    let identity_placement = place_bare_mesh_on_bed(&mut identity_mesh, (125.0, 125.0))
        .expect("identity mesh placeable");

    assert_eq!(
        zero_placement, identity_placement,
        "both transforms must produce the same BedPlacement"
    );
    assert_eq!(
        (zero_placement.dx, zero_placement.dy, zero_placement.dz),
        (620.0, 620.0, 10.0),
        "the shared placement is non-degenerate so an error path cannot pass"
    );

    let (zero_lo, zero_hi) = world_aabb_transformed(&zero_mesh);
    let (identity_lo, identity_hi) = world_aabb_transformed(&identity_mesh);
    assert_eq!(
        (zero_lo, zero_hi),
        (identity_lo, identity_hi),
        "both transforms must place the model at the same world AABB"
    );
    assert_eq!((zero_lo.x, zero_lo.y, zero_lo.z), (120.0, 120.0, 0.0));
    assert_eq!((zero_hi.x, zero_hi.y, zero_hi.z), (130.0, 130.0, 10.0));

    assert_eq!(
        zero_mesh.build_volume, identity_mesh.build_volume,
        "both transforms must refresh build_volume to the same world union"
    );
    assert_eq!(
        zero_mesh.build_volume,
        BoundingBox3 {
            min: zero_lo,
            max: zero_hi
        },
        "build_volume must be the post-placement world AABB union"
    );

    // The documented divergence, pinned so the world-space comparison above
    // cannot pass by both writers taking the same branch: the zero-matrix
    // object carries the shift in its vertices, the identity object in its
    // translation column.
    assert_eq!(
        zero_mesh.objects[0].transform.matrix, [0.0; 16],
        "place_bare_mesh_on_bed leaves a zero matrix zero"
    );
    assert_eq!(
        identity_mesh.objects[0].mesh.vertices, vertices,
        "place_bare_mesh_on_bed leaves an identity object's vertices untouched"
    );

    // --- ensure_objects_on_bed: vertices carry the shift for both. --------
    let ensure_vertices = || vec![p3(0.0, 0.0, 5.0), p3(10.0, 0.0, 5.0), p3(0.0, 10.0, 9.0)];
    let mut zero_ensure = mesh_of(vec![object("ensure", ensure_vertices())]);
    let mut identity_ensure = mesh_of(vec![object("ensure", ensure_vertices())]);
    identity_ensure.objects[0].transform = slicer_ir::Transform3d::IDENTITY;

    let zero_moved = slicer_model_io::ensure_objects_on_bed(&mut zero_ensure);
    let identity_moved = slicer_model_io::ensure_objects_on_bed(&mut identity_ensure);

    assert_eq!(
        zero_moved, identity_moved,
        "both transforms must report the same moved list"
    );
    assert_eq!(
        zero_moved,
        vec![("ensure".to_string(), -5.0)],
        "the shared move is non-degenerate so an error path cannot pass"
    );
    assert_eq!(
        zero_ensure.objects[0].mesh.vertices, identity_ensure.objects[0].mesh.vertices,
        "ensure_objects_on_bed shifts vertices for both transforms, so the vertex sets are identical"
    );
    assert_eq!(
        zero_ensure.objects[0].transform.matrix, [0.0; 16],
        "ensure_objects_on_bed leaves a zero matrix zero (the shift lives in the vertices)"
    );
    assert_eq!(
        identity_ensure.objects[0].transform.matrix,
        slicer_ir::Transform3d::IDENTITY.matrix,
        "ensure_objects_on_bed leaves an identity matrix unchanged (the shift lives in the vertices)"
    );
}

#[test]
fn zero_shift_placement_still_refreshes_build_volume() {
    // Formerly failing input: an already-centred identity mesh whose
    // `build_volume` was stale, placed with an exactly-zero translation. The
    // old early return skipped the recompute and left the stale box; the
    // world-space contract is refreshed on every successful placement.
    //
    // The x coordinates are signed zeros, so the same test pins that a
    // zero-shift placement does not rewrite `-0.0` to `+0.0`.
    let vertices = vec![p3(-0.0, -1.0, 0.0), p3(0.0, 1.0, 0.0), p3(-0.0, 0.0, 2.0)];
    let mut mesh = mesh_of(vec![object("centred", vertices)]);
    mesh.objects[0].transform = identity_transform();
    mesh.build_volume = BoundingBox3 {
        min: p3(-9.0, -9.0, -9.0),
        max: p3(9.0, 9.0, 9.0),
    };

    let placement = place_bare_mesh_on_bed(&mut mesh, (0.0, 0.0)).expect("placeable");
    assert_eq!(
        (placement.dx, placement.dy, placement.dz),
        (0.0, 0.0, 0.0),
        "the test input must be exactly centred so the old early return fired"
    );
    assert_eq!(
        mesh.objects[0].mesh.vertices[0].x.to_bits(),
        (-0.0_f32).to_bits(),
        "a zero-shift placement must preserve the `-0.0` bit pattern"
    );
    let (lo, hi) = world_aabb_transformed(&mesh);
    assert_eq!(
        mesh.build_volume,
        BoundingBox3 { min: lo, max: hi },
        "a zero-shift placement must still refresh build_volume; the old early return kept \
         the stale [-9,9] box"
    );
}

#[test]
fn extreme_same_sign_extents_do_not_overflow_the_midpoint() {
    // Formerly failing input: every vertex at x = +2e38. The f32 expression
    // `(min.x + max.x) / 2.0` overflowed to `+inf`, so `dx` became `-inf`, the
    // shifted vertices became non-finite, and the post-shift union was `None`
    // (a panic on the debug-build arm). The f64 midpoint keeps the shift
    // finite and the world-space box is still refreshed.
    let vertices = vec![
        p3(2.0e38, -1.0, 0.0),
        p3(2.0e38, 1.0, 0.0),
        p3(2.0e38, 0.0, 2.0),
    ];
    let mut mesh = mesh_of(vec![object("extreme", vertices)]);
    mesh.objects[0].transform = identity_transform();
    mesh.build_volume = BoundingBox3 {
        min: p3(-9.0, -9.0, -9.0),
        max: p3(9.0, 9.0, 9.0),
    };

    let placement = place_bare_mesh_on_bed(&mut mesh, (125.0, 125.0)).expect("finite geometry");
    assert!(
        placement.dx.is_finite() && placement.dy.is_finite() && placement.dz.is_finite(),
        "the f64 midpoint must keep an extreme same-sign shift finite, got {placement:?}"
    );
    let (lo, hi) = world_aabb_transformed(&mesh);
    assert_eq!(
        mesh.build_volume,
        BoundingBox3 { min: lo, max: hi },
        "an extreme-coordinate placement must still refresh build_volume"
    );
}

#[test]
fn non_finite_y_world_returns_none_without_mutation() {
    // Finite X (the AABB gate accepts the object) but a non-finite Y extent:
    // there is no finite box to place. The seam must return `None` before any
    // mutation, not shift the vertices by an infinite amount.
    let vertices = vec![
        p3(0.0, f32::INFINITY, 0.0),
        p3(4.0, 3.0, 2.0),
        p3(2.0, 1.0, 1.0),
    ];
    let mut mesh = mesh_of(vec![object("nonfinite-y", vertices.clone())]);
    mesh.objects[0].transform = identity_transform();
    let stale = BoundingBox3 {
        min: p3(-9.0, -9.0, -9.0),
        max: p3(9.0, 9.0, 9.0),
    };
    mesh.build_volume = stale;

    let placement = place_bare_mesh_on_bed(&mut mesh, (125.0, 125.0));
    assert_eq!(
        placement, None,
        "a non-finite Y extent has no finite placement"
    );
    assert_eq!(
        mesh.objects[0].mesh.vertices, vertices,
        "a None placement must not mutate the vertices"
    );
    assert_eq!(
        mesh.build_volume, stale,
        "a None placement must not rewrite build_volume"
    );
}

#[test]
fn bed_centre_is_read_from_the_bed_shape_polygon() {
    // Default 250 x 250 square from `ResolvedConfig::bed_shape`.
    let square = vec![0.0, 0.0, 250.0, 0.0, 250.0, 250.0, 0.0, 250.0];
    assert_eq!(bed_center_mm(&square), Some((125.0, 125.0)));
}

#[test]
fn unusable_bed_shapes_are_rejected_rather_than_guessed() {
    assert_eq!(bed_center_mm(&[]), None, "empty");
    assert_eq!(bed_center_mm(&[0.0, 0.0, 1.0, 1.0]), None, "two points");
    assert_eq!(
        bed_center_mm(&[0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
        None,
        "zero area"
    );
    assert_eq!(
        bed_center_mm(&[0.0, 0.0, f64::NAN, 0.0, 1.0, 1.0]),
        None,
        "non-finite"
    );
}

// ---------------------------------------------------------------------------
// Packet 09 steps 10-11 (INV-06): malformed bed_shape classification
//
// `bed_overflow_mm` (crates/slicer-model-io/src/loader.rs) used to return
// `Option<(f32, f32)>`: `None` meant both "the model fits" and "the plate
// could not be classified" (`bed_extent_mm` returns `None` for a malformed
// `bed_shape` and the `?` propagated it). A malformed plate therefore read
// as Fits — the conflation INV-06 pins. Step 11 changed the return type to
// `BedOverflow { Fits, Exceeds { x_mm, y_mm }, Undetermined { reason:
// BedShapeDefect } }`; the tests below assert the real classification
// directly. The step-10 failing-first RED, recorded against the pre-fix
// `Option` API through a local mirror, is preserved in
// target/test-output.step10-red.log.
// ---------------------------------------------------------------------------

/// A model larger than the plate must be reported, not silently sliced.
#[test]
fn oversized_model_reports_bed_overflow() {
    let square = vec![0.0, 0.0, 250.0, 0.0, 250.0, 250.0, 0.0, 250.0];
    let mut mesh = mesh_of(vec![object(
        "huge",
        vec![p3(0.0, 0.0, 0.0), p3(400.0, 0.0, 0.0), p3(0.0, 300.0, 10.0)],
    )]);
    place_bare_mesh_on_bed(&mut mesh, (125.0, 125.0)).expect("placeable");

    // AC-N5 rewrite (packet 09 steps 10-11): the pre-step-10 assertion
    // (`.expect("must report overflow")` plus the 75/25 tolerance checks) is
    // re-encoded against the real `BedOverflow::Exceeds` classification —
    // the same live values and the same 1e-3 tolerance, now also pinning the
    // `Exceeds` variant itself.
    match bed_overflow_mm(&mesh, &square) {
        BedOverflow::Exceeds { x_mm, y_mm } => {
            // 400 mm wide on a 250 mm bed, centred: 75 mm past each X edge
            // and 25 mm past each Y edge.
            assert!((x_mm - 75.0).abs() < 1e-3, "over_x was {x_mm}");
            assert!((y_mm - 25.0).abs() < 1e-3, "over_y was {y_mm}");
        }
        other => panic!("expected the Exceeds classification, got {other:?}"),
    }
}

/// A model that fits reports no overflow.
#[test]
fn fitting_model_reports_no_overflow() {
    let square = vec![0.0, 0.0, 250.0, 0.0, 250.0, 250.0, 0.0, 250.0];
    let mut mesh = mesh_of(vec![object(
        "small",
        vec![p3(0.0, 0.0, 0.0), p3(20.0, 0.0, 0.0), p3(0.0, 20.0, 5.0)],
    )]);
    place_bare_mesh_on_bed(&mut mesh, (125.0, 125.0)).expect("placeable");

    // AC-N5 rewrite (packet 09 steps 10-11): the pre-step-10 assertion
    // (`assert_eq!(bed_overflow_mm(&mesh, &square), None)`) is re-encoded
    // against the real `BedOverflow::Fits` classification.
    assert_eq!(
        bed_overflow_mm(&mesh, &square),
        BedOverflow::Fits,
        "a model that fits must classify as Fits, never Exceeds or Undetermined"
    );
}

/// A unit-cube mesh at the origin for the malformed-plate tests: the plate
/// classification must not depend on the model, so a minimal modelled
/// `MeshIR` is enough.
fn unit_cube_mesh() -> MeshIR {
    mesh_of(vec![object(
        "unit-cube",
        vec![
            p3(0.0, 0.0, 0.0),
            p3(1.0, 0.0, 0.0),
            p3(0.0, 1.0, 0.0),
            p3(0.0, 0.0, 1.0),
        ],
    )])
}

/// AC-8: a plate polygon that is not a plate is `Undetermined`, not `Fits`.
///
/// The four malformed `bed_shape` inputs map one-to-one onto the
/// `BedShapeDefect` classification arms: even length < 6 -> `TooFewPoints`,
/// odd length -> `OddCoordinateCount`, a non-finite component -> `NonFinite`,
/// and a zero-area polygon -> `Degenerate`. Each input must produce
/// `BedOverflow::Undetermined { reason }` with the matching variant — never
/// `BedOverflow::Fits`.
///
/// RED (pre-fix, recorded in target/test-output.step10-red.log): the live
/// `bed_extent_mm` rejected all four inputs, so `bed_overflow_mm` returned
/// `None` and the step-10 mirror read it as `Fits` — the assertion failed
/// for all four inputs with the live `Fits` reading against the expected
/// `Undetermined`, which is exactly the misclassification this criterion
/// pins.
#[test]
fn malformed_bed_shape_is_undetermined() {
    let mesh = unit_cube_mesh();
    let cases: [(&str, Vec<f64>, BedShapeDefect); 4] = [
        (
            "even length < 6",
            vec![0.0, 0.0, 10.0, 0.0],
            BedShapeDefect::TooFewPoints,
        ),
        (
            "odd coordinate count",
            vec![0.0, 0.0, 10.0, 0.0, 10.0, 10.0, 0.0],
            BedShapeDefect::OddCoordinateCount,
        ),
        (
            "non-finite component",
            vec![0.0, 0.0, f64::NAN, 0.0, 10.0, 10.0],
            BedShapeDefect::NonFinite,
        ),
        (
            "degenerate zero-area polygon",
            vec![5.0, 5.0, 5.0, 5.0, 5.0, 5.0],
            BedShapeDefect::Degenerate,
        ),
    ];

    for (label, bed_shape, reason) in cases {
        assert_eq!(
            bed_overflow_mm(&mesh, &bed_shape),
            BedOverflow::Undetermined { reason },
            "malformed bed_shape ({label}) must classify as Undetermined, never Fits"
        );
    }
}

/// AC-N5: the two real answers are unchanged — a 20x20 footprint on a
/// 250x250 plate classifies as `BedOverflow::Fits`, and the same footprint on
/// a 10x10 plate classifies as `BedOverflow::Exceeds { x_mm, y_mm }`
/// carrying the same numeric values the pre-fix `Option<(f32, f32)>` `Some`
/// arm reported.
#[test]
fn bed_overflow_classifies_fits_and_exceeds() {
    let plate_250 = vec![0.0, 0.0, 250.0, 0.0, 250.0, 250.0, 0.0, 250.0];
    let plate_10 = vec![0.0, 0.0, 10.0, 0.0, 10.0, 10.0, 0.0, 10.0];
    // The 20x20 footprint the pre-step-10 `fitting_model_reports_no_overflow`
    // fixture uses.
    let footprint = || {
        mesh_of(vec![object(
            "footprint",
            vec![p3(0.0, 0.0, 0.0), p3(20.0, 0.0, 0.0), p3(0.0, 20.0, 5.0)],
        )])
    };

    // 250x250 plate: the footprint fits.
    let mut fits_mesh = footprint();
    place_bare_mesh_on_bed(&mut fits_mesh, (125.0, 125.0)).expect("placeable");
    assert_eq!(
        bed_overflow_mm(&fits_mesh, &plate_250),
        BedOverflow::Fits,
        "a 20x20 footprint on a 250x250 plate must classify as Fits"
    );

    // 10x10 plate, footprint centred on the plate centre (5, 5): the model
    // spans (-5, -5)-(15, 15), so it spills 5 mm past each edge — the pre-fix
    // `Some` arm reported (5.0, 5.0) and `Exceeds { x_mm, y_mm }` must carry
    // those same values.
    let mut exceeds_mesh = footprint();
    place_bare_mesh_on_bed(&mut exceeds_mesh, (5.0, 5.0)).expect("placeable");
    assert_eq!(
        bed_overflow_mm(&exceeds_mesh, &plate_10),
        BedOverflow::Exceeds {
            x_mm: 5.0,
            y_mm: 5.0
        },
        "a 20x20 footprint on a 10x10 plate must classify as Exceeds with the pre-fix Some values"
    );
}

// ---------------------------------------------------------------------------
// Non-project 3MF placement: canonical `ModelObject::ensure_on_bed` per object
// ---------------------------------------------------------------------------

/// Write a minimal 3MF whose root model document carries `metadata`.
fn write_3mf_with_metadata(
    dir: &std::path::Path,
    name: &str,
    metadata: &str,
) -> std::path::PathBuf {
    use std::io::Write as _;
    let path = dir.join(name);
    let file = std::fs::File::create(&path).expect("create 3mf");
    let mut zip = zip::ZipWriter::new(file);
    zip.start_file("3D/3dmodel.model", zip::write::SimpleFileOptions::default())
        .expect("start model");
    write!(
        zip,
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <model unit=\"millimeter\" xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\">\n\
         {metadata}\n<resources/>\n<build/>\n</model>\n"
    )
    .expect("write model");
    zip.finish().expect("finish 3mf");
    path
}

#[test]
fn project_3mf_is_detected_by_application_or_orca_version_tag() {
    let dir = tempfile::tempdir().expect("tempdir");
    let cases = [
        (
            "orca.3mf",
            r#"<metadata name="Application">OrcaSlicer-2.3.0</metadata>"#,
            true,
        ),
        (
            "bambu.3mf",
            r#"<metadata name="Application">BambuStudio-01.10.00.89</metadata>"#,
            true,
        ),
        (
            "orca_tag.3mf",
            r#"<metadata name="OrcaSlicer">2.3.2</metadata>"#,
            true,
        ),
        (
            "prusa.3mf",
            r#"<metadata name="Application">PrusaSlicer-2.7.1</metadata>"#,
            false,
        ),
        (
            "bad_tag.3mf",
            r#"<metadata name="OrcaSlicer">nightly</metadata>"#,
            false,
        ),
        (
            "plain.3mf",
            r#"<metadata name="Title">cube</metadata>"#,
            false,
        ),
    ];
    for (name, metadata, project) in cases {
        let path = write_3mf_with_metadata(dir.path(), name, metadata);
        assert_eq!(
            slicer_model_io::is_project_3mf(&path),
            project,
            "{name} ({metadata})"
        );
    }
    assert!(
        !slicer_model_io::is_project_3mf(&dir.path().join("missing.3mf")),
        "an unreadable file is not a project"
    );
}

/// A loader-shaped object (`assemble_object` writes a real identity matrix)
/// with one parameter modifier riding inside it.
fn assembled_with_modifier(id: &str, z_min: f32, z_max: f32) -> ObjectMesh {
    let body = IndexedTriangleSet {
        vertices: vec![
            p3(10.0, 20.0, z_min),
            p3(12.0, 20.0, z_min),
            p3(10.0, 22.0, z_max),
        ],
        indices: vec![0, 1, 2],
    };
    let modifier = slicer_ir::ModifierVolume::new(
        format!("{id}-mod"),
        IndexedTriangleSet {
            vertices: vec![
                p3(10.5, 20.5, z_min + 1.0),
                p3(11.0, 20.5, z_min + 1.0),
                p3(10.5, 21.0, z_min + 2.0),
            ],
            indices: vec![0, 1, 2],
        },
        slicer_ir::ConfigDelta::default(),
        0,
        slicer_ir::ModifierKind::ParameterModifier,
    );
    slicer_model_io::assemble_object(
        id.to_string(),
        body,
        ObjectConfig {
            data: HashMap::new(),
        },
        vec![modifier],
        None,
    )
}

#[test]
fn ensure_objects_on_bed_drops_each_object_independently_in_z_only() {
    let mut mesh = mesh_of(vec![
        assembled_with_modifier("floating", 5.0, 9.0),
        assembled_with_modifier("sinking", -3.0, 2.0),
        assembled_with_modifier("resting", 0.0, 4.0),
    ]);
    let before = mesh.clone();

    let moved = slicer_model_io::ensure_objects_on_bed(&mut mesh);

    assert_eq!(
        moved,
        vec![("floating".to_string(), -5.0), ("sinking".to_string(), 3.0)],
        "each object moves by its own -min_z; the resting one is untouched"
    );
    let extents: Vec<Option<(f32, f32)>> = mesh.objects.iter().map(|o| o.world_z_extent).collect();
    assert_eq!(
        extents,
        vec![Some((0.0, 4.0)), Some((0.0, 5.0)), Some((0.0, 4.0))],
        "cached world extents follow the drop"
    );
    for (after, original) in mesh.objects.iter().zip(&before.objects) {
        let dz = after.mesh.vertices[0].z - original.mesh.vertices[0].z;
        for (a, o) in after.mesh.vertices.iter().zip(&original.mesh.vertices) {
            assert_eq!((a.x, a.y), (o.x, o.y), "{}: XY is untouched", after.id);
            assert_eq!(a.z - o.z, dz, "{}: rigid Z shift", after.id);
        }
        for (a, o) in after.modifier_volumes[0]
            .mesh
            .vertices
            .iter()
            .zip(&original.modifier_volumes[0].mesh.vertices)
        {
            assert_eq!((a.x, a.y), (o.x, o.y));
            assert_eq!(
                a.z - o.z,
                dz,
                "{}: the modifier rides with its object",
                after.id
            );
        }
    }
    assert_eq!(mesh.build_volume.min.z, 0.0);
    assert_eq!(mesh.build_volume.max.z, 5.0);
}
