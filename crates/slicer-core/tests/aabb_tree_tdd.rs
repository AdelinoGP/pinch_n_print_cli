#![allow(missing_docs)]

use slicer_core::AabbTree;
use slicer_ir::{BoundingBox3, IndexedTriangleSet, Point3};

const EPS: f32 = 1.0e-5;

fn assert_close(actual: f32, expected: f32) {
    let delta = (actual - expected).abs();
    assert!(
        delta <= EPS,
        "expected {expected}, got {actual}, delta {delta}"
    );
}

fn assert_point3(actual: Point3, expected_x: f32, expected_y: f32, expected_z: f32) {
    assert!(actual.x.is_finite(), "x must be finite: {actual:?}");
    assert!(actual.y.is_finite(), "y must be finite: {actual:?}");
    assert!(actual.z.is_finite(), "z must be finite: {actual:?}");
    assert_close(actual.x, expected_x);
    assert_close(actual.y, expected_y);
    assert_close(actual.z, expected_z);
}

fn empty_mesh() -> IndexedTriangleSet {
    IndexedTriangleSet {
        vertices: vec![],
        indices: vec![],
    }
}

fn unit_cube_mesh() -> IndexedTriangleSet {
    let vertices = vec![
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
            z: 0.0,
        },
        Point3 {
            x: 0.0,
            y: 1.0,
            z: 0.0,
        },
        Point3 {
            x: 0.0,
            y: 0.0,
            z: 1.0,
        },
        Point3 {
            x: 1.0,
            y: 0.0,
            z: 1.0,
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
    ];

    let indices = vec![
        0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 1, 2, 6, 1, 6, 5, 2, 3, 7, 2, 7, 6,
        3, 0, 4, 3, 4, 7,
    ];

    IndexedTriangleSet { vertices, indices }
}

fn assert_bounds(bounds: BoundingBox3, min: (f32, f32, f32), max: (f32, f32, f32)) {
    assert_point3(bounds.min, min.0, min.1, min.2);
    assert_point3(bounds.max, max.0, max.1, max.2);
}

#[test]
fn empty_mesh_reports_no_bounds_hits_or_closest_point() {
    let tree = AabbTree::new(empty_mesh());

    assert!(tree.is_empty());
    assert_eq!(tree.bounds(), None);
    assert_eq!(
        tree.raycast_first_hit(
            Point3 {
                x: 0.0,
                y: 0.0,
                z: -1.0,
            },
            Point3 {
                x: 0.0,
                y: 0.0,
                z: 1.0,
            },
        ),
        None
    );
    assert!(tree
        .raycast_all_hits(
            Point3 {
                x: 0.0,
                y: 0.0,
                z: -1.0,
            },
            Point3 {
                x: 0.0,
                y: 0.0,
                z: 1.0,
            },
        )
        .is_empty());
    assert_eq!(
        tree.closest_point(Point3 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        }),
        None
    );
}

// KEEP-review (core-cross): core AabbTree::bounds counterpart oracle; catches bounds-extrema regressions.
#[test]
fn bounds_match_unit_cube_vertex_extrema() {
    let tree = AabbTree::new(unit_cube_mesh());

    let bounds = tree.bounds().expect("unit cube should have bounds");
    assert_bounds(bounds, (0.0, 0.0, 0.0), (1.0, 1.0, 1.0));
}

// KEEP-review (core-cross): core AabbTree::raycast_first_hit counterpart, distinct from the SDK MeshSource raycast path.
#[test]
fn positive_z_raycast_from_below_hits_cube_bottom_face_first() {
    let tree = AabbTree::new(unit_cube_mesh());

    let hit = tree
        .raycast_first_hit(
            Point3 {
                x: 0.5,
                y: 0.5,
                z: -1.0,
            },
            Point3 {
                x: 0.0,
                y: 0.0,
                z: 1.0,
            },
        )
        .expect("ray should hit the cube");

    assert!(hit.distance.is_finite(), "distance must be finite: {hit:?}");
    assert_close(hit.distance, 1.0);
    assert_point3(hit.point, 0.5, 0.5, 0.0);
}

// KEEP-review (core-cross): core AabbTree::raycast_all_hits sorted entry/exit contract.
#[test]
fn raycast_all_hits_returns_sorted_entry_and_exit_intersections() {
    let tree = AabbTree::new(unit_cube_mesh());

    let hits = tree.raycast_all_hits(
        Point3 {
            x: 0.5,
            y: 0.5,
            z: -1.0,
        },
        Point3 {
            x: 0.0,
            y: 0.0,
            z: 1.0,
        },
    );

    assert_eq!(hits.len(), 2, "expected entry and exit hits, got {hits:?}");
    assert!(
        hits[0].distance.is_finite(),
        "distance must be finite: {hits:?}"
    );
    assert!(
        hits[1].distance.is_finite(),
        "distance must be finite: {hits:?}"
    );
    assert!(
        hits[0].distance <= hits[1].distance,
        "hits must be sorted by distance: {hits:?}"
    );
    assert_close(hits[0].distance, 1.0);
    assert_close(hits[1].distance, 2.0);
    assert_point3(hits[0].point, 0.5, 0.5, 0.0);
    assert_point3(hits[1].point, 0.5, 0.5, 1.0);
}

#[test]
fn closest_point_projects_queries_below_and_above_the_cube() {
    let tree = AabbTree::new(unit_cube_mesh());

    let below = tree
        .closest_point(Point3 {
            x: 0.25,
            y: 0.75,
            z: -2.0,
        })
        .expect("below query should project onto cube");
    assert!(
        below.squared_distance.is_finite(),
        "squared distance must be finite: {below:?}"
    );
    assert_point3(below.point, 0.25, 0.75, 0.0);
    assert_close(below.squared_distance, 4.0);

    let above = tree
        .closest_point(Point3 {
            x: 0.25,
            y: 0.75,
            z: 3.0,
        })
        .expect("above query should project onto cube");
    assert!(
        above.squared_distance.is_finite(),
        "squared distance must be finite: {above:?}"
    );
    assert_point3(above.point, 0.25, 0.75, 1.0);
    assert_close(above.squared_distance, 4.0);
}

#[test]
fn ray_miss_returns_no_intersections() {
    let tree = AabbTree::new(unit_cube_mesh());

    assert_eq!(
        tree.raycast_first_hit(
            Point3 {
                x: 2.0,
                y: 2.0,
                z: 0.5,
            },
            Point3 {
                x: 0.0,
                y: 0.0,
                z: 1.0,
            },
        ),
        None
    );
    assert!(tree
        .raycast_all_hits(
            Point3 {
                x: 2.0,
                y: 2.0,
                z: 0.5,
            },
            Point3 {
                x: 0.0,
                y: 0.0,
                z: 1.0,
            },
        )
        .is_empty());
}

fn p3(x: f32, y: f32, z: f32) -> Point3 {
    Point3 { x, y, z }
}

/// AC-N1: empty and fully-skipped meshes report the empty-tree contract on
/// every query, skip-invalid-triples is unchanged (out-of-range index,
/// trailing partial triple, non-finite vertex) and never panics, and collinear
/// zero-area triangles report no ray hits while closest_point clamps onto
/// their segments. Every query is also compared against the retained linear
/// reference.
#[test]
fn bvh_degenerate_and_invalid_inputs() {
    let origin = p3(0.5, 0.5, -1.0);
    let dir = p3(0.0, 0.0, 1.0);

    // Empty mesh: the empty-tree contract on every query.
    let tree = AabbTree::new(empty_mesh());
    assert!(tree.is_empty());
    assert_eq!(tree.bounds(), None);
    assert!(tree.raycast_all_hits(origin, dir).is_empty());
    assert_eq!(tree.raycast_first_hit(origin, dir), None);
    assert_eq!(tree.closest_point(p3(0.0, 0.0, 0.0)), None);

    // Every triple out of range: all skipped, same empty tree, no panic.
    let tree = AabbTree::new(IndexedTriangleSet {
        vertices: vec![p3(0.0, 0.0, 0.0), p3(1.0, 0.0, 0.0), p3(0.0, 1.0, 0.0)],
        indices: vec![5, 6, 7],
    });
    assert!(tree.is_empty());
    assert_eq!(tree.bounds(), None);
    assert!(tree.raycast_all_hits(origin, dir).is_empty());
    assert_eq!(tree.closest_point(p3(0.0, 0.0, 0.0)), None);

    // A trailing partial triple alone: no complete triple, empty tree.
    let tree = AabbTree::new(IndexedTriangleSet {
        vertices: vec![p3(0.0, 0.0, 0.0), p3(1.0, 0.0, 0.0), p3(0.0, 1.0, 0.0)],
        indices: vec![0, 1],
    });
    assert!(tree.is_empty());
    assert_eq!(tree.bounds(), None);

    // A valid triple plus a trailing partial triple: exactly one survivor.
    let tree = AabbTree::new(IndexedTriangleSet {
        vertices: vec![p3(0.0, 0.0, 0.0), p3(4.0, 0.0, 0.0), p3(0.0, 4.0, 0.0)],
        indices: vec![0, 1, 2, 0, 1],
    });
    assert!(!tree.is_empty());
    assert_bounds(
        tree.bounds().expect("one survivor has bounds"),
        (0.0, 0.0, 0.0),
        (4.0, 4.0, 0.0),
    );
    let hits = tree.raycast_all_hits(p3(1.0, 1.0, -5.0), dir);
    assert_eq!(
        hits.len(),
        1,
        "the surviving triangle must still be hit: {hits:?}"
    );
    assert_eq!(
        hits,
        tree.raycast_all_hits_reference(p3(1.0, 1.0, -5.0), dir)
    );

    // A non-finite vertex: every triple referencing it is skipped.
    let tree = AabbTree::new(IndexedTriangleSet {
        vertices: vec![p3(0.0, 0.0, 0.0), p3(1.0, 0.0, 0.0), p3(f32::NAN, 1.0, 0.0)],
        indices: vec![0, 1, 2],
    });
    assert!(tree.is_empty());
    assert_eq!(tree.bounds(), None);
    assert!(tree.raycast_all_hits(origin, dir).is_empty());
    assert_eq!(tree.closest_point(p3(0.0, 0.0, 0.0)), None);

    // A valid triple plus a NaN-vertex triple: exactly one survivor.
    let tree = AabbTree::new(IndexedTriangleSet {
        vertices: vec![
            p3(0.0, 0.0, 0.0),
            p3(4.0, 0.0, 0.0),
            p3(0.0, 4.0, 0.0),
            p3(f32::NAN, 0.0, 1.0),
        ],
        indices: vec![0, 1, 2, 0, 1, 3],
    });
    assert!(!tree.is_empty());
    assert_bounds(
        tree.bounds().expect("one survivor has bounds"),
        (0.0, 0.0, 0.0),
        (4.0, 4.0, 0.0),
    );

    // Collinear zero-area triangles: the determinant is always exactly zero,
    // so no ray ever hits, and closest_point clamps onto the segments.
    let tree = AabbTree::new(IndexedTriangleSet {
        vertices: vec![
            p3(0.0, 0.0, 0.0),
            p3(1.0, 0.0, 0.0),
            p3(2.0, 0.0, 0.0),
            p3(3.0, 0.0, 0.0),
        ],
        indices: vec![0, 1, 2, 1, 2, 3],
    });
    assert!(!tree.is_empty());
    for (ray_origin, ray_dir) in [
        (p3(1.5, 0.0, -1.0), p3(0.0, 0.0, 1.0)),
        (p3(1.5, 1.0, 0.0), p3(0.0, -1.0, 0.0)),
        (p3(0.0, 0.0, 0.0), p3(1.0, 0.0, 0.0)),
    ] {
        let hits = tree.raycast_all_hits(ray_origin, ray_dir);
        assert!(
            hits.is_empty(),
            "collinear triangles must never report a ray hit: {hits:?}"
        );
        assert_eq!(hits, tree.raycast_all_hits_reference(ray_origin, ray_dir));
    }
    let probe = p3(1.5, 1.0, 0.0);
    let closest = tree.closest_point(probe);
    let hit = closest.expect("a collinear mesh still has segments to clamp onto");
    assert_point3(hit.point, 1.5, 0.0, 0.0);
    assert_close(hit.squared_distance, 1.0);
    assert_eq!(closest, tree.closest_point_reference(probe));
}

/// AC-N2: a ray lying in a triangle's plane, a ray parallel to that plane but
/// displaced, and a zero-length direction all return no hit from that
/// triangle, while a second, non-parallel triangle in the same mesh still
/// reports its hit. The zero direction neither panics nor reports a spurious
/// hit at the origin. Every query is compared against the reference.
#[test]
fn ray_parallel_and_zero_direction() {
    // A lies in the z = 0 plane; B is a vertical triangle the rays still hit.
    let tree = AabbTree::new(IndexedTriangleSet {
        vertices: vec![
            p3(0.0, 0.0, 0.0),
            p3(4.0, 0.0, 0.0),
            p3(0.0, 4.0, 0.0),
            p3(2.0, 0.0, -1.0),
            p3(2.0, 2.0, -1.0),
            p3(2.0, 0.0, 3.0),
        ],
        indices: vec![0, 1, 2, 3, 4, 5],
    });
    let dir = p3(1.0, 0.0, 0.0);

    // A ray lying in A's plane: no hit from A, B still reports its hit.
    let origin = p3(0.5, 0.5, 0.0);
    let hits = tree.raycast_all_hits(origin, dir);
    assert_eq!(hits.len(), 1, "only B may report a hit: {hits:?}");
    assert_close(hits[0].distance, 1.5);
    assert_point3(hits[0].point, 2.0, 0.5, 0.0);
    assert_eq!(hits, tree.raycast_all_hits_reference(origin, dir));

    // A ray parallel to A's plane but displaced: the same contract.
    let origin = p3(0.5, 0.5, 1.0);
    let hits = tree.raycast_all_hits(origin, dir);
    assert_eq!(hits.len(), 1, "only B may report a hit: {hits:?}");
    assert_close(hits[0].distance, 1.5);
    assert_point3(hits[0].point, 2.0, 0.5, 1.0);
    assert_eq!(hits, tree.raycast_all_hits_reference(origin, dir));

    // A zero-length direction: no hit from any triangle, no panic, and no
    // spurious hit at the origin.
    let zero = p3(0.0, 0.0, 0.0);
    let origin = p3(0.5, 0.5, 0.0);
    let hits = tree.raycast_all_hits(origin, zero);
    assert!(
        hits.is_empty(),
        "a zero direction must not report hits: {hits:?}"
    );
    assert_eq!(tree.raycast_first_hit(origin, zero), None);
    assert_eq!(hits, tree.raycast_all_hits_reference(origin, zero));
}

/// AC-N3: a NaN or infinite component in the ray origin or direction returns
/// an empty hit vector, and a NaN or infinite probe returns None from
/// closest_point, on both the accelerated path and the retained reference,
/// without panicking. The tree is non-empty and a finite control query hits,
/// so the shared guard is proved to run before any node test (without it the
/// infinite arms can mint a distance-0.0 hit at the origin).
#[test]
fn non_finite_query_inputs() {
    let tree = AabbTree::new(unit_cube_mesh());
    let origin = p3(0.5, 0.5, -1.0);
    let dir = p3(0.0, 0.0, 1.0);

    let finite_hits = tree.raycast_all_hits(origin, dir);
    assert_eq!(
        finite_hits.len(),
        2,
        "the finite control query must hit the cube: {finite_hits:?}"
    );

    for (label, bad_origin, bad_dir) in [
        ("NaN origin x", p3(f32::NAN, 0.5, -1.0), dir),
        ("NaN origin y", p3(0.5, f32::NAN, -1.0), dir),
        ("NaN origin z", p3(0.5, 0.5, f32::NAN), dir),
        ("+inf origin x", p3(f32::INFINITY, 0.5, -1.0), dir),
        ("-inf origin z", p3(0.5, 0.5, f32::NEG_INFINITY), dir),
        ("NaN dir x", origin, p3(f32::NAN, 0.0, 1.0)),
        ("NaN dir z", origin, p3(0.0, 0.0, f32::NAN)),
        ("+inf dir x", origin, p3(f32::INFINITY, 0.0, 1.0)),
        ("-inf dir z", origin, p3(0.0, 0.0, f32::NEG_INFINITY)),
    ] {
        let hits = tree.raycast_all_hits(bad_origin, bad_dir);
        assert!(
            hits.is_empty(),
            "{label}: accelerated path must return no hits, got {hits:?}"
        );
        assert_eq!(
            tree.raycast_first_hit(bad_origin, bad_dir),
            None,
            "{label}: first hit must be None"
        );
        let reference = tree.raycast_all_hits_reference(bad_origin, bad_dir);
        assert!(
            reference.is_empty(),
            "{label}: reference must return no hits, got {reference:?}"
        );
        assert_eq!(hits, reference, "{label}: both paths must agree");
    }

    for (label, probe) in [
        ("NaN probe x", p3(f32::NAN, 0.5, 0.5)),
        ("NaN probe z", p3(0.5, 0.5, f32::NAN)),
        ("+inf probe y", p3(0.5, f32::INFINITY, 0.5)),
        ("-inf probe x", p3(f32::NEG_INFINITY, 0.5, 0.5)),
    ] {
        let accelerated = tree.closest_point(probe);
        assert_eq!(
            accelerated, None,
            "{label}: accelerated closest_point must be None, got {accelerated:?}"
        );
        let reference = tree.closest_point_reference(probe);
        assert_eq!(
            reference, None,
            "{label}: reference closest_point must be None, got {reference:?}"
        );
        assert_eq!(accelerated, reference, "{label}: both paths must agree");
    }
}

/// Packet 13 regression: the per-triangle predicate accepts barycentric slack
/// of `RAY_EPSILON`, whose world-space reach is `extent * RAY_EPSILON`. On a
/// 100 mm triangle that is 1e-4 mm, so the fixed `±RAY_EPSILON` node pad used
/// to prune the node before the predicate could report the hit.
#[test]
fn bvh_matches_reference_for_grazing_hit_on_large_triangle() {
    let tree = AabbTree::new(IndexedTriangleSet {
        vertices: vec![p3(0.0, 0.0, 0.0), p3(100.0, 0.0, 0.0), p3(0.0, 100.0, 0.0)],
        indices: vec![0, 1, 2],
    });
    let origin = p3(-5e-5, 50.0, -1.0);
    let dir = p3(0.0, 0.0, 1.0);

    let reference = tree.raycast_all_hits_reference(origin, dir);
    assert_eq!(
        reference.len(),
        1,
        "the grazing ray must hit the 100 mm triangle in the reference: {reference:?}"
    );
    let accelerated = tree.raycast_all_hits(origin, dir);
    assert_eq!(
        accelerated, reference,
        "BVH must not prune a grazing hit on a 100 mm triangle"
    );
    assert_eq!(
        tree.raycast_first_hit(origin, dir),
        accelerated.first().copied()
    );
}

/// Packet 13 regression: a 2 mm triangle grazing hit still needs the fixed
/// `RAY_EPSILON` floor of the slab padding.
#[test]
fn bvh_matches_reference_for_grazing_hit_on_small_triangle() {
    let tree = AabbTree::new(IndexedTriangleSet {
        vertices: vec![p3(0.0, 0.0, 0.0), p3(2.0, 0.0, 0.0), p3(0.0, 2.0, 0.0)],
        indices: vec![0, 1, 2],
    });
    let origin = p3(-1.5e-6, 1.0, -1.0);
    let dir = p3(0.0, 0.0, 1.0);

    let reference = tree.raycast_all_hits_reference(origin, dir);
    assert_eq!(
        reference.len(),
        1,
        "the grazing ray must hit the 2 mm triangle in the reference: {reference:?}"
    );
    assert_eq!(
        tree.raycast_all_hits(origin, dir),
        reference,
        "BVH must not prune a grazing hit on a 2 mm triangle"
    );
}

/// Packet 13 regression: at `|coord| >= 32.0` mm an `f32` `±RAY_EPSILON` pad
/// rounds to zero, and a tiny/subnormal direction made a naive slab swap turn
/// `0.0 * inf = NaN` into `lo = +inf`, falsely pruning the node.
#[test]
fn bvh_matches_reference_for_subnormal_dir_at_32mm_coordinate() {
    let tree = AabbTree::new(IndexedTriangleSet {
        vertices: vec![p3(32.0, 0.0, 0.0), p3(33.0, 0.0, 0.0), p3(32.0, 1.0, 0.0)],
        indices: vec![0, 1, 2],
    });
    let origin = p3(32.0, 0.5, -1.0);
    let dir = p3(1e-40_f32, 0.0, 1.0);

    let reference = tree.raycast_all_hits_reference(origin, dir);
    assert_eq!(
        reference.len(),
        1,
        "the subnormal-direction ray must hit in the reference: {reference:?}"
    );
    assert_eq!(
        tree.raycast_all_hits(origin, dir),
        reference,
        "BVH must not prune a node for a subnormal direction component"
    );
}

/// Packet 13 regression: large-coordinate (`>= 100 mm`) grazing ray on a
/// 100 mm triangle, plus closest-point and ray differential equivalence on a
/// multi-leaf grid based at 100 mm.
#[test]
fn bvh_matches_reference_at_large_coordinates() {
    let large = AabbTree::new(IndexedTriangleSet {
        vertices: vec![
            p3(100.0, 0.0, 0.0),
            p3(200.0, 0.0, 0.0),
            p3(100.0, 100.0, 0.0),
        ],
        indices: vec![0, 1, 2],
    });
    let origin = p3(99.99995, 50.0, -1.0);
    let dir = p3(0.0, 0.0, 1.0);
    let reference = large.raycast_all_hits_reference(origin, dir);
    assert_eq!(
        reference.len(),
        1,
        "the grazing ray must hit the 100 mm triangle based at 100 mm in the reference: {reference:?}"
    );
    assert_eq!(
        large.raycast_all_hits(origin, dir),
        reference,
        "BVH must not prune a grazing hit at x >= 100 mm"
    );

    let mut vertices = Vec::new();
    for j in 0..4 {
        for i in 0..4 {
            vertices.push(p3(100.0 + i as f32 * 0.5, 100.0 + j as f32 * 0.5, 0.0));
        }
    }
    let mut indices = Vec::new();
    for j in 0..3u32 {
        for i in 0..3u32 {
            let v = |di: u32, dj: u32| -> u32 { (j + dj) * 4 + (i + di) };
            indices.extend_from_slice(&[v(0, 0), v(1, 0), v(1, 1), v(0, 0), v(1, 1), v(0, 1)]);
        }
    }
    let tree = AabbTree::new(IndexedTriangleSet { vertices, indices });
    assert!(!tree.is_empty());

    for probe in [
        p3(100.123, 100.377, 0.9),
        p3(99.7, 100.2, -0.4),
        p3(101.9, 102.1, 0.0),
    ] {
        let reference = tree.closest_point_reference(probe);
        assert!(
            reference.is_some(),
            "probe {probe:?} must have a reference closest point"
        );
        assert_eq!(
            tree.closest_point(probe),
            reference,
            "closest_point must match the reference for probe {probe:?}"
        );
    }

    let mut hitting_rays = 0;
    for (origin, dir) in [
        (p3(100.123, 100.377, -1.0), p3(0.0, 0.0, 1.0)),
        (p3(100.5, 100.5, -1.0), p3(1e-40_f32, 0.0, 1.0)),
        (p3(99.99995, 101.0, -1.0), p3(0.0, 0.0, 1.0)),
    ] {
        let accelerated = tree.raycast_all_hits(origin, dir);
        let reference = tree.raycast_all_hits_reference(origin, dir);
        assert_eq!(
            accelerated, reference,
            "ray origin {origin:?} dir {dir:?} must match the reference"
        );
        if !reference.is_empty() {
            hitting_rays += 1;
        }
    }
    assert!(
        hitting_rays >= 2,
        "the large-coordinate ray sweep must contain hitting rays to be non-vacuous"
    );
}
