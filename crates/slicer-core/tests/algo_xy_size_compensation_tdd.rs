//! Packet `orca-feature-gaps_49_elefant-foot-slice-postprocess` XY-size
//! kernel tests (AC-3, AC-4). Ungated so the bare `cargo test -p slicer-core
//! --test algo_xy_size_compensation_tdd` run proves the kernel compiles for
//! wasm32 guests.

use slicer_core::algos::xy_size_compensation::{
    apply_slice_compensation, shrink_contour_holes, SliceCompensationLayer,
    SliceCompensationParams, SliceCompensationRegion,
};
use slicer_core::polygon_ops::{expolygon_area, intersection_ex};
use slicer_ir::{ExPolygon, Point2, Polygon, RegionKey, UNITS_PER_MM};

fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(x0, y0),
                Point2::from_mm(x1, y0),
                Point2::from_mm(x1, y1),
                Point2::from_mm(x0, y1),
            ],
        },
        holes: Vec::new(),
    }
}

fn hole_cw(x0: f32, y0: f32, x1: f32, y1: f32) -> Polygon {
    Polygon {
        points: vec![
            Point2::from_mm(x0, y0),
            Point2::from_mm(x0, y1),
            Point2::from_mm(x1, y1),
            Point2::from_mm(x1, y0),
        ],
    }
}

fn area_mm2(polys: &[ExPolygon]) -> f64 {
    polys.iter().map(expolygon_area).sum::<f64>() / (UNITS_PER_MM * UNITS_PER_MM)
}

fn ring_width_mm(points: &[Point2], axis_x: bool) -> f64 {
    let values: Vec<f64> = points
        .iter()
        .map(|p| if axis_x { p.x } else { p.y } as f64 / UNITS_PER_MM)
        .collect();
    let min = values.iter().copied().fold(f64::MAX, f64::min);
    let max = values.iter().copied().fold(f64::MIN, f64::max);
    max - min
}

fn square_with_hole() -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(0.0, 0.0),
                Point2::from_mm(10.0, 0.0),
                Point2::from_mm(10.0, 10.0),
                Point2::from_mm(0.0, 10.0),
            ],
        },
        holes: vec![hole_cw(3.0, 3.0, 7.0, 7.0)],
    }
}

fn single_poly(polys: &[ExPolygon]) -> &ExPolygon {
    assert_eq!(polys.len(), 1, "expected one ExPolygon, got {polys:?}");
    &polys[0]
}

/// AC-3: separate contour/hole deltas on a 10 mm square with a concentric
/// 4 mm hole. Positive `xy_hole_compensation` enlarges the hole aperture.
#[test]
fn xy_compensation_contour_and_hole_signs() {
    let input = vec![square_with_hole()];
    let cases = [
        ("positive contour only", 0.5, 0.0, 11.0, 4.0),
        ("positive hole only", 0.0, 0.5, 10.0, 5.0),
        ("negative both", -0.5, -0.5, 9.0, 3.0),
        ("positive then negative", 0.5, -0.5, 11.0, 3.0),
    ];
    for (label, contour_delta, hole_delta, expected_contour, expected_hole) in cases {
        let out = shrink_contour_holes(contour_delta, hole_delta, &input);
        let poly = single_poly(&out);
        let contour_width = ring_width_mm(&poly.contour.points, true);
        let hole = &poly.holes[0];
        let hole_width_x = ring_width_mm(&hole.points, true);
        let hole_width_y = ring_width_mm(&hole.points, false);
        assert!(
            (contour_width - expected_contour).abs() <= 1.0e-3,
            "{label}: contour width must be {expected_contour} mm, got {contour_width:.4}"
        );
        assert!(
            (hole_width_x - expected_hole).abs() <= 1.0e-3
                && (hole_width_y - expected_hole).abs() <= 1.0e-3,
            "{label}: hole width must be {expected_hole} mm, got {hole_width_x:.4} x {hole_width_y:.4}"
        );
    }
}

/// AC-3: an annihilated 0.4 mm island is dropped rather than emitted invalid.
#[test]
fn annihilated_small_island_is_dropped() {
    let big = rect(0.0, 0.0, 10.0, 10.0);
    let tiny = rect(20.0, 0.0, 20.4, 0.4);
    let out = shrink_contour_holes(-0.5, 0.0, &[big, tiny]);
    let poly = single_poly(&out);
    let width = ring_width_mm(&poly.contour.points, true);
    assert!(
        (width - 9.0).abs() <= 1.0e-3,
        "only the shrunk 9 mm big island must remain, got contour width {width:.4}"
    );
    let area = area_mm2(&out);
    assert!(
        (area - 81.0).abs() <= 0.05,
        "remaining area must be 9 x 9 = 81 mm^2, got {area:.4}"
    );
}

fn layer_with(regions: Vec<(RegionKey, Vec<ExPolygon>)>) -> SliceCompensationLayer {
    SliceCompensationLayer {
        global_layer_index: 0,
        regions: regions
            .into_iter()
            .map(|(key, polygons)| SliceCompensationRegion { key, polygons })
            .collect(),
    }
}

fn key(region_id: u64) -> RegionKey {
    RegionKey {
        global_layer_index: 0,
        object_id: "obj".to_owned(),
        region_id,
        variant_chain: Vec::new(),
    }
}

fn xy_params(contour: f64, hole: f64) -> SliceCompensationParams {
    // exhaustive: pins every kernel parameter to an explicit test value.
    SliceCompensationParams {
        xy_contour_compensation: contour,
        xy_hole_compensation: hole,
        elefant_foot_compensation: 0.0,
        elefant_foot_compensation_layers: 1,
        raft_layers: 0,
        min_contour_width_mm: 0.757,
        slice_closing_radius_mm: 0.049,
    }
}

fn update_polygons(
    updates: &[slicer_core::algos::xy_size_compensation::SliceCompensationUpdate],
    region_id: u64,
) -> Vec<ExPolygon> {
    updates
        .iter()
        .find(|update| update.key.region_id == region_id)
        .and_then(|update| update.polygons.clone())
        .unwrap_or_else(|| panic!("region {region_id} must have a polygon update: {updates:?}"))
}

/// AC-4: overlapping 10 mm regions with `(0.5, 0.5)` assign the shared band
/// strictly to the lower region index with zero inter-region overlap.
#[test]
fn multi_region_positive_growth_assigns_shared_band_to_lower_index() {
    let layer = layer_with(vec![
        (key(0), vec![rect(0.0, 0.0, 10.0, 10.0)]),
        (key(1), vec![rect(8.0, 0.0, 18.0, 10.0)]),
    ]);
    let updates = apply_slice_compensation(&[layer], &xy_params(0.5, 0.5));
    assert_eq!(
        updates.len(),
        2,
        "both regions must be rewritten: {updates:?}"
    );

    let r0 = update_polygons(&updates, 0);
    let r1 = update_polygons(&updates, 1);

    let overlap = intersection_ex(&r0, &r1);
    let overlap_area = area_mm2(&overlap);
    assert!(
        overlap_area <= 1.0e-6,
        "inter-region overlap must be zero, got {overlap_area:.6} mm^2"
    );

    let min_x = |polys: &[ExPolygon]| {
        polys
            .iter()
            .flat_map(|p| p.contour.points.iter())
            .map(|p| p.x as f64 / UNITS_PER_MM)
            .fold(f64::MAX, f64::min)
    };
    let max_x = |polys: &[ExPolygon]| {
        polys
            .iter()
            .flat_map(|p| p.contour.points.iter())
            .map(|p| p.x as f64 / UNITS_PER_MM)
            .fold(f64::MIN, f64::max)
    };
    // Merged grown union is [-0.5, 18.5] x [-0.5, 10.5]; region 0 owns the
    // shared band up to x = 10.5, region 1 starts there.
    assert!(
        (min_x(&r0) + 0.5).abs() <= 1.0e-3 && (max_x(&r0) - 10.5).abs() <= 1.0e-3,
        "lower region index must own the shared band: r0 x-range = [{:.4}, {:.4}]",
        min_x(&r0),
        max_x(&r0)
    );
    assert!(
        (min_x(&r1) - 10.5).abs() <= 1.0e-3 && (max_x(&r1) - 18.5).abs() <= 1.0e-3,
        "upper region index must start after the processed band: r1 x-range = [{:.4}, {:.4}]",
        min_x(&r1),
        max_x(&r1)
    );
    let total = area_mm2(&r0) + area_mm2(&r1);
    assert!(
        (total - 19.0 * 11.0).abs() <= 0.05,
        "grown partition must cover the 19 x 11 mm merged union, got {total:.4}"
    );
}

/// AC-4: `(-0.5, -0.5)` trims both regions against the merged set without
/// growing either.
#[test]
fn multi_region_negative_growth_trims_without_growing() {
    let layer = layer_with(vec![
        (key(0), vec![rect(0.0, 0.0, 10.0, 10.0)]),
        (key(1), vec![rect(8.0, 0.0, 18.0, 10.0)]),
    ]);
    let updates = apply_slice_compensation(&[layer], &xy_params(-0.5, -0.5));
    assert_eq!(
        updates.len(),
        2,
        "both regions must be rewritten: {updates:?}"
    );
    let r0 = update_polygons(&updates, 0);
    let r1 = update_polygons(&updates, 1);

    let bounds = |polys: &[ExPolygon]| -> (f64, f64, f64, f64) {
        let mut min_x = f64::MAX;
        let mut max_x = f64::MIN;
        let mut min_y = f64::MAX;
        let mut max_y = f64::MIN;
        for p in polys.iter().flat_map(|p| p.contour.points.iter()) {
            let x = p.x as f64 / UNITS_PER_MM;
            let y = p.y as f64 / UNITS_PER_MM;
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
        (min_x, max_x, min_y, max_y)
    };
    let (r0_min_x, r0_max_x, r0_min_y, r0_max_y) = bounds(&r0);
    let (r1_min_x, r1_max_x, r1_min_y, r1_max_y) = bounds(&r1);
    assert!(
        r0_min_x >= -1.0e-6 && r0_max_x <= 10.0 && r0_min_y >= -1.0e-6 && r0_max_y <= 10.0,
        "region 0 must not grow beyond its original box, got ({r0_min_x}, {r0_max_x}, {r0_min_y}, {r0_max_y})"
    );
    assert!(
        r1_min_x >= 8.0 && r1_max_x <= 18.0 + 1.0e-6 && r1_min_y >= -1.0e-6 && r1_max_y <= 10.0,
        "region 1 must not grow beyond its original box, got ({r1_min_x}, {r1_max_x}, {r1_min_y}, {r1_max_y})"
    );
    // Trimmed against the merged [0,18] x [0,10] shrunk by 0.5: [0.5,17.5] x [0.5,9.5].
    assert!(
        (r0_min_x - 0.5).abs() <= 1.0e-3 && (r0_max_x - 10.0).abs() <= 1.0e-3,
        "region 0 must trim to the merged inset, got x [{r0_min_x:.4}, {r0_max_x:.4}]"
    );
    assert!(
        (r1_min_x - 8.0).abs() <= 1.0e-3 && (r1_max_x - 17.5).abs() <= 1.0e-3,
        "region 1 must trim to the merged inset, got x [{r1_min_x:.4}, {r1_max_x:.4}]"
    );
    assert!(
        area_mm2(&r0) < 100.0 && area_mm2(&r1) < 100.0,
        "both regions must lose area: r0={:.4}, r1={:.4}",
        area_mm2(&r0),
        area_mm2(&r1)
    );
}
