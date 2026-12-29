//! Packet `orca-feature-gaps_42_slicing-mode-prepass` AC-2 / AC-3:
//! mesh-slice fill-rule kernel (`slice_mesh_ex_with_mode`).
//!
//! Coordinates: `IndexedTriangleSet` vertices are millimetres (`Point3`),
//! slice output `ExPolygon` points are scaled integer units (100 nm/unit).

use slicer_core::{slice_mesh_ex, slice_mesh_ex_with_mode};
use slicer_ir::polygon_measure::expolygons_area_units2;
use slicer_ir::{ExPolygon, IndexedTriangleSet, Point3, SlicingMode, UNITS_PER_MM};

fn cube_mesh() -> IndexedTriangleSet {
    let p = |x: f32, y: f32, z: f32| Point3 { x, y, z };
    let vertices = vec![
        p(0.0, 0.0, 0.0),
        p(20.0, 0.0, 0.0),
        p(20.0, 20.0, 0.0),
        p(0.0, 20.0, 0.0),
        p(0.0, 0.0, 10.0),
        p(20.0, 0.0, 10.0),
        p(20.0, 20.0, 10.0),
        p(0.0, 20.0, 10.0),
    ];
    let indices = vec![
        0, 1, 2, 0, 2, 3, // bottom
        4, 6, 5, 4, 7, 6, // top
        0, 4, 5, 0, 5, 1, // front
        1, 5, 6, 1, 6, 2, // right
        2, 6, 7, 2, 7, 3, // back
        3, 7, 4, 3, 4, 0, // left
    ];
    IndexedTriangleSet { vertices, indices }
}

/// Closed square-annulus prism: outer 10x10 mm, square through-hole 3..7 mm,
/// z 0..10 mm. Built from outer/inner wall quads plus capped top/bottom frame
/// trapezoids so the shell is a closed manifold.
fn square_annulus_prism() -> IndexedTriangleSet {
    let p = |x: f32, y: f32, z: f32| Point3 { x, y, z };
    // 0..3 outer bottom, 4..7 outer top, 8..11 inner bottom, 12..15 inner top.
    let vertices = vec![
        p(0.0, 0.0, 0.0),
        p(10.0, 0.0, 0.0),
        p(10.0, 10.0, 0.0),
        p(0.0, 10.0, 0.0),
        p(0.0, 0.0, 10.0),
        p(10.0, 0.0, 10.0),
        p(10.0, 10.0, 10.0),
        p(0.0, 10.0, 10.0),
        p(3.0, 3.0, 0.0),
        p(7.0, 3.0, 0.0),
        p(7.0, 7.0, 0.0),
        p(3.0, 7.0, 0.0),
        p(3.0, 3.0, 10.0),
        p(7.0, 3.0, 10.0),
        p(7.0, 7.0, 10.0),
        p(3.0, 7.0, 10.0),
    ];
    #[rustfmt::skip]
    let indices = vec![
        // Outer vertical walls (outward normal).
        0, 1, 5,  0, 5, 4,
        1, 2, 6,  1, 6, 5,
        2, 3, 7,  2, 7, 6,
        3, 0, 4,  3, 4, 7,
        // Inner vertical walls (inward normal).
        8, 9, 13,  8, 13, 12,
        9, 10, 14,  9, 14, 13,
        10, 11, 15,  10, 15, 14,
        11, 8, 12,  11, 12, 15,
        // Bottom frame (downward-facing trapezoids).
        0, 1, 9,  0, 9, 8,
        1, 2, 10,  1, 10, 9,
        2, 3, 11,  2, 11, 10,
        3, 0, 8,  3, 8, 11,
        // Top frame (upward-facing trapezoids).
        4, 13, 5,  4, 12, 13,
        5, 14, 6,  5, 13, 14,
        6, 15, 7,  6, 14, 15,
        7, 12, 4,  7, 15, 12,
    ];
    IndexedTriangleSet { vertices, indices }
}

fn area_mm2(polygons: &[ExPolygon]) -> f64 {
    expolygons_area_units2(polygons) / (UNITS_PER_MM * UNITS_PER_MM)
}

#[test]
fn regular_and_even_odd_are_identity_on_valid_mesh() {
    let cube = cube_mesh();
    let annulus = square_annulus_prism();
    let zs = [5.0_f32];

    for (label, mesh, expected_area_mm2, expected_holes) in [
        ("cube", &cube, 400.0_f64, 0_usize),
        ("annulus", &annulus, 84.0_f64, 1_usize),
    ] {
        let baseline = slice_mesh_ex(mesh, &zs);
        assert_eq!(baseline.len(), 1, "{label}: one slice plane");
        assert!(!baseline[0].is_empty(), "{label}: bounded mesh must slice");
        assert_eq!(
            baseline[0].iter().map(|ep| ep.holes.len()).sum::<usize>(),
            expected_holes,
            "{label}: baseline hole count"
        );
        assert!(
            (area_mm2(&baseline[0]) - expected_area_mm2).abs() < expected_area_mm2 * 0.01,
            "{label}: baseline area {} mm2 != {expected_area_mm2} mm2",
            area_mm2(&baseline[0])
        );

        let regular = slice_mesh_ex_with_mode(mesh, &zs, SlicingMode::Regular);
        let even_odd = slice_mesh_ex_with_mode(mesh, &zs, SlicingMode::EvenOdd);
        assert_eq!(
            serde_json::to_string(&regular).expect("serialize regular"),
            serde_json::to_string(&baseline).expect("serialize baseline"),
            "{label}: regular mode must be byte-identical to the pre-packet baseline"
        );
        assert_eq!(
            serde_json::to_string(&even_odd).expect("serialize even_odd"),
            serde_json::to_string(&regular).expect("serialize regular"),
            "{label}: regular and even_odd must be identical on valid manifold meshes"
        );
    }
}

#[test]
fn close_holes_fills_annulus_hole() {
    let annulus = square_annulus_prism();
    let zs = [5.0_f32];

    let regular = slice_mesh_ex_with_mode(&annulus, &zs, SlicingMode::Regular);
    assert_eq!(regular.len(), 1);
    let regular_holes: usize = regular[0].iter().map(|ep| ep.holes.len()).sum();
    assert_eq!(
        regular_holes, 1,
        "precondition: annulus under regular mode carries one hole"
    );
    let regular_area = area_mm2(&regular[0]);
    assert!(
        (regular_area - 84.0).abs() < 0.84,
        "precondition: annulus material area is 84 mm2, got {regular_area}"
    );

    let closed = slice_mesh_ex_with_mode(&annulus, &zs, SlicingMode::CloseHoles);
    assert_eq!(closed.len(), 1);
    let layer = &closed[0];
    assert!(!layer.is_empty(), "close_holes must keep the material");
    for expolygon in layer {
        assert!(
            expolygon.holes.is_empty(),
            "close_holes must emit zero-hole ExPolygons, got {expolygon:?}"
        );
    }
    let closed_area = area_mm2(layer);
    assert!(
        (closed_area - 100.0).abs() <= 1.0,
        "close_holes filled area {closed_area} mm2 must equal the 100 mm2 outer contour within 1%"
    );
    let min_x = layer
        .iter()
        .flat_map(|ep| ep.contour.points.iter())
        .map(|p| p.x)
        .min()
        .expect("non-empty contour");
    let max_x = layer
        .iter()
        .flat_map(|ep| ep.contour.points.iter())
        .map(|p| p.x)
        .max()
        .expect("non-empty contour");
    assert_eq!(min_x, 0);
    assert_eq!(max_x, slicer_ir::mm_to_units(10.0) as i64);

    // A mesh with no holes keeps the same solid cross-section under
    // close_holes (the Positive union may rotate the polygon start vertex, so
    // compare the vertex set and area rather than serialized point order).
    let cube = cube_mesh();
    let cube_regular = slice_mesh_ex_with_mode(&cube, &zs, SlicingMode::Regular);
    let cube_closed = slice_mesh_ex_with_mode(&cube, &zs, SlicingMode::CloseHoles);
    assert_eq!(cube_closed.len(), 1);
    assert_eq!(cube_closed[0].len(), 1);
    assert!(cube_closed[0][0].holes.is_empty());
    let mut regular_points = cube_regular[0][0].contour.points.clone();
    let mut closed_points = cube_closed[0][0].contour.points.clone();
    regular_points.sort_by_key(|p| (p.x, p.y));
    closed_points.sort_by_key(|p| (p.x, p.y));
    assert_eq!(
        closed_points, regular_points,
        "close_holes must preserve the solid cube contour vertices"
    );
    assert!(
        (area_mm2(&cube_closed[0]) - area_mm2(&cube_regular[0])).abs() < 1e-6,
        "close_holes must preserve the solid cube area"
    );
}
