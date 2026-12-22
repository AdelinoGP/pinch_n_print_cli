//! Deterministic mutation controls for `H-MESH-BVH`.
//!
//! The real `AabbTree` passes the property's own checker
//! (`mesh_bvh::check_differential`) on the named unit-cube fixture, and five
//! fabricated accelerated results — a dropped hit, an extra hit, a reordered
//! pair, a distance perturbed by `1e-3`, and a `closest_point` answer picking
//! the lexicographically larger of two equidistant candidates — are each
//! rejected with their own distinct message. No synthetic mutation implies a
//! prior SUT failure.

use slicer_core::aabb_tree::{AabbTree, ClosestPointHit, RayHit};
use slicer_ir::{BoundingBox3, Point3};

use super::mesh_bvh::{check_differential, unit_cube_mesh, BvhCase};

fn p3(x: f32, y: f32, z: f32) -> Point3 {
    Point3 { x, y, z }
}

fn must_reject<T: std::fmt::Debug>(arm: &str, result: Result<T, String>, needle: &str) {
    match result {
        Ok(value) => panic!("{arm}: the checker accepted a wrong result ({value:?})"),
        Err(message) => assert!(
            message.contains(needle),
            "{arm}: rejected for an unexpected reason (wanted {needle:?}): {message}"
        ),
    }
}

/// The named fixture: a unit cube queried by a +Z ray through its centre
/// (two deduped hits) and a closest-point probe at its centre (a six-way
/// equidistant tie that resolves to the lexicographically smallest face
/// centre).
fn cube_case() -> BvhCase {
    BvhCase {
        mesh: unit_cube_mesh(),
        rays: vec![(p3(0.5, 0.5, -1.0), p3(0.0, 0.0, 1.0))],
        probes: vec![p3(0.5, 0.5, 0.5)],
        surviving: 12,
        expected_bounds: Some(BoundingBox3 {
            min: p3(0.0, 0.0, 0.0),
            max: p3(1.0, 1.0, 1.0),
        }),
    }
}

/// Run every BVH query mutation arm.
pub fn run() {
    let case = cube_case();
    let tree = AabbTree::new(case.mesh.clone());
    let (origin, dir) = case.rays[0];
    let probe = case.probes[0];

    let accelerated = tree.raycast_all_hits(origin, dir);
    let reference = tree.raycast_all_hits_reference(origin, dir);
    let accelerated_closest = tree.closest_point(probe);
    let reference_closest = tree.closest_point_reference(probe);

    // The real SUT passes the same checker the property uses, on a fixture
    // that compares two hits and an equidistant closest-point tie.
    assert_eq!(
        accelerated.len(),
        2,
        "the cube fixture must compare exactly two deduped hits, got {accelerated:?}"
    );
    assert_eq!(
        accelerated_closest,
        Some(ClosestPointHit {
            point: p3(0.0, 0.5, 0.5),
            squared_distance: 0.25,
        }),
        "the cube centre probe must resolve to the lexicographically smallest face centre"
    );
    check_differential(
        &case,
        &accelerated,
        &reference,
        accelerated_closest,
        reference_closest,
    )
    .unwrap_or_else(|error| panic!("real SUT rejected by its own checker: {error}"));

    // Arm 1: a dropped hit.
    let dropped = &accelerated[1..];
    must_reject(
        "arm 1 (dropped hit)",
        check_differential(
            &case,
            dropped,
            &reference,
            accelerated_closest,
            reference_closest,
        ),
        "below reference",
    );

    // Arm 2: a fabricated extra hit appended after the real ones.
    let mut extra = accelerated.clone();
    extra.push(RayHit {
        distance: 3.0,
        point: p3(0.5, 0.5, 2.0),
    });
    must_reject(
        "arm 2 (extra hit)",
        check_differential(
            &case,
            &extra,
            &reference,
            accelerated_closest,
            reference_closest,
        ),
        "above reference",
    );

    // Arm 3: two hits swapped out of order.
    let mut reordered = accelerated.clone();
    reordered.swap(0, 1);
    must_reject(
        "arm 3 (reordered pair)",
        check_differential(
            &case,
            &reordered,
            &reference,
            accelerated_closest,
            reference_closest,
        ),
        "not ordered",
    );

    // Arm 4: one distance perturbed by 1e-3 (still ordered and dedup-clean,
    // so only the exact comparison can catch it).
    let mut perturbed = accelerated.clone();
    perturbed[0].distance += 1.0e-3;
    must_reject(
        "arm 4 (perturbed distance)",
        check_differential(
            &case,
            &perturbed,
            &reference,
            accelerated_closest,
            reference_closest,
        ),
        "differs",
    );

    // Arm 5: the closest-point answer replaced by the lexicographically
    // larger of two equidistant candidates (same squared distance 0.25).
    let larger = ClosestPointHit {
        point: p3(1.0, 0.5, 0.5),
        squared_distance: 0.25,
    };
    must_reject(
        "arm 5 (larger equidistant closest)",
        check_differential(
            &case,
            &accelerated,
            &reference,
            Some(larger),
            reference_closest,
        ),
        "closest_point differs",
    );
}
