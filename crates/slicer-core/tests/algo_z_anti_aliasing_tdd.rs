//! Hand-derived acceptance tests for the pure Z Anti-Aliasing (ZAA) kernel
//! (`crates/slicer-core/src/algos/z_anti_aliasing.rs`).
//!
//! Oracles port canonical `ContourZ.cpp::contour_extrusion_path` arithmetic:
//! `d = hit_distance - (print_z - slice_z)`, `min_down`/`max_up` clamps,
//! slope-drop condition `minimize_angle_deg > 0 && minimize_angle_deg < slope_degrees`,
//! far-from-surface reset (`d < -height || d > max_up + 0.03`), perimeter
//! positive-Z zeroing, collinearity pruning, and the `GCode.cpp`
//! `(height + d) / height` volumetric extrusion ratio for non-ironing roles.

#![allow(missing_docs)]

use slicer_core::algos::z_anti_aliasing::{
    contour_path_with_hits, raycast_samples, slope_from_normal, ZaaError, ZaaParams, ZaaRaycastHit,
};
use slicer_ir::{ExtrusionRole, Point3WithWidth};

const PRINT_Z: f64 = 0.4;
const SLICE_Z: f64 = 0.25;
const HEIGHT: f64 = 0.2;
const MIN_Z: f64 = 0.05;

fn params(minimize_deg: f64) -> ZaaParams {
    // exhaustive: fixture pins every ZaaParams field explicitly
    ZaaParams {
        layer_index: 1,
        entity_id: 7,
        print_z: PRINT_Z,
        slice_z: SLICE_Z,
        height: HEIGHT,
        min_z: MIN_Z,
        minimize_perimeter_height_deg: minimize_deg,
    }
}

fn point(x: f32, y: f32, width: f32, flow: f32) -> Point3WithWidth {
    Point3WithWidth {
        x,
        y,
        z: PRINT_Z as f32,
        width,
        flow_factor: flow,
        ..Default::default()
    }
}

fn short_path(width: f32, flow: f32) -> Vec<Point3WithWidth> {
    // 0.05 mm segment -> num_segments = ceil(0.05 / 0.1) = 1 (2 samples).
    vec![point(0.0, 0.0, width, flow), point(0.05, 0.0, width, flow)]
}

fn hit_at_d(d: f64, normal: [f64; 3]) -> Option<ZaaRaycastHit> {
    Some(ZaaRaycastHit {
        distance: d + (PRINT_Z - SLICE_Z),
        normal,
    })
}

fn normal_at_deg_from_vertical(deg: f64) -> [f64; 3] {
    let rad = deg.to_radians();
    [rad.sin(), 0.0, rad.cos()]
}

fn constant_hits(
    points: &[Point3WithWidth],
    d: f64,
    normal: [f64; 3],
) -> Vec<Option<ZaaRaycastHit>> {
    raycast_samples(points)
        .into_iter()
        .map(|_| hit_at_d(d, normal))
        .collect()
}

fn assert_close(actual: f32, expected: f64, label: &str) {
    assert!(
        (f64::from(actual) - expected).abs() < 1.0e-4,
        "{label}: expected {expected}, got {actual}"
    );
}

fn assert_close64(actual: f64, expected: f64, label: &str) {
    assert!(
        (actual - expected).abs() < 1.0e-4,
        "{label}: expected {expected}, got {actual}"
    );
}

#[test]
fn shallow_20deg_perimeter_does_not_slope_drop() {
    let role = ExtrusionRole::OuterWall;
    let points = short_path(0.4, 1.0);
    let normal = normal_at_deg_from_vertical(20.0);
    let hits = constant_hits(&points, -0.10, normal);
    let out = contour_path_with_hits(&role, &points, &params(35.0), &hits)
        .expect("kernel must not error")
        .expect("non-zero d contours");
    assert_eq!(out.len(), 2, "short 0.05 mm path keeps both samples");
    for p in &out {
        // 35 < 20 is false: no slope-drop; raw d = -0.10 stays.
        assert_close(p.z, PRINT_Z - 0.10, "shallow perimeter z");
        assert_close(
            p.flow_factor,
            f64::from(1.0_f32) * (HEIGHT - 0.10) / HEIGHT,
            "shallow perimeter flow ratio",
        );
    }
}

#[test]
fn steep_45deg_perimeter_applies_slope_drop_and_clamps_min_down() {
    let role = ExtrusionRole::OuterWall;
    let normal = normal_at_deg_from_vertical(45.0);
    assert_close64(
        slope_from_normal(normal).to_degrees(),
        45.0,
        "slope_from_normal 45 deg",
    );

    // width 0.4 -> half_width * sin(45) = 0.14142136, above min_down -0.15.
    let points = short_path(0.4, 1.0);
    let hits = constant_hits(&points, 0.0, normal);
    let out = contour_path_with_hits(&role, &points, &params(35.0), &hits)
        .expect("steep contour succeeds")
        .expect("slope drop makes d non-zero");
    let expected_d = -0.2 * (45.0_f64.to_radians()).sin();
    for p in &out {
        assert_close(p.z, PRINT_Z + expected_d, "steep perimeter z");
        assert_close(
            p.flow_factor,
            (HEIGHT + expected_d) / HEIGHT,
            "steep perimeter flow ratio",
        );
    }

    // width 1.0 -> half_width * sin(45) = 0.353553, clamped to min_down -0.15.
    let wide_points = short_path(1.0, 1.0);
    let wide_hits = constant_hits(&wide_points, 0.0, normal);
    let wide_out = contour_path_with_hits(&role, &wide_points, &params(35.0), &wide_hits)
        .expect("wide steep contour succeeds")
        .expect("clamped slope drop contours");
    for p in &wide_out {
        assert_close(p.z, PRINT_Z - 0.15, "clamped perimeter z");
    }
}

#[test]
fn minimize_angle_zero_disables_slope_drop() {
    let role = ExtrusionRole::OuterWall;
    let normal = normal_at_deg_from_vertical(45.0);
    let points = short_path(0.4, 1.0);
    let hits = constant_hits(&points, -0.05, normal);

    let disabled = contour_path_with_hits(&role, &points, &params(0.0), &hits)
        .expect("disabled slope drop succeeds")
        .expect("raw -0.05 contours");
    for p in &disabled {
        assert_close(p.z, PRINT_Z - 0.05, "minimize=0 keeps raw d");
    }

    let enabled = contour_path_with_hits(&role, &points, &params(35.0), &hits)
        .expect("enabled slope drop succeeds")
        .expect("raw -0.05 contours");
    for p in &enabled {
        // -0.05 - 0.141421 = -0.191421 clamps to min_down = -0.15.
        assert_close(p.z, PRINT_Z - 0.15, "enabled slope drop clamps");
    }
}

#[test]
fn top_solid_infill_clamps_both_ways_without_perimeter_zero_cap() {
    let role = ExtrusionRole::TopSolidInfill;
    let points = short_path(0.4, 1.0);
    let hits = vec![
        hit_at_d(0.07, [0.0, 0.0, 1.0]),
        hit_at_d(-0.2, [0.0, 0.0, 1.0]),
    ];
    let out = contour_path_with_hits(&role, &points, &params(35.0), &hits)
        .expect("top solid contour succeeds")
        .expect("samples contour");
    assert_eq!(out.len(), 2, "two non-collinear samples survive");
    // 0.07 <= max_up + 0.03 (0.08) then clamps to max_up = min_z = +0.05.
    assert_close(out[0].z, PRINT_Z + 0.05, "top solid raised to +min_z");
    assert_close(out[0].flow_factor, (HEIGHT + 0.05) / HEIGHT, "raised flow");
    // -0.2 passes `d < -height` (strict) then clamps to min_down = -0.15.
    assert_close(out[1].z, PRINT_Z - 0.15, "top solid clamped down");
    assert_close(out[1].flow_factor, (HEIGHT - 0.15) / HEIGHT, "lowered flow");
}

#[test]
fn ironing_clamps_up_to_height_and_keeps_flow_factor() {
    let role = ExtrusionRole::Ironing;
    let points = short_path(0.4, 0.8);
    // raw d = 0.22 <= height + 0.03 = 0.23 -> clamps to max_up = height = 0.2.
    let hits = constant_hits(&points, 0.22, [0.0, 0.0, 1.0]);
    let out = contour_path_with_hits(&role, &points, &params(35.0), &hits)
        .expect("ironing contour succeeds")
        .expect("ironing contours");
    for p in &out {
        assert_close(p.z, PRINT_Z + HEIGHT, "ironing clamped to height");
        assert_close(p.flow_factor, 0.8, "ironing flow_factor left unchanged");
    }
}

#[test]
fn far_from_surface_guard_resets_d_to_zero() {
    let role = ExtrusionRole::TopSolidInfill;
    let points = short_path(0.4, 1.0);
    let normal = [0.0, 0.0, 1.0];

    let too_low = constant_hits(&points, -0.25, normal);
    assert!(
        contour_path_with_hits(&role, &points, &params(35.0), &too_low)
            .expect("guard does not error")
            .is_none(),
        "d < -height resets to 0 -> was_contoured false -> path untouched"
    );

    let too_high = constant_hits(&points, 0.09, normal);
    assert!(
        contour_path_with_hits(&role, &points, &params(35.0), &too_high)
            .expect("guard does not error")
            .is_none(),
        "d > max_up + 0.03 resets to 0 -> path untouched"
    );
}

#[test]
fn perimeter_positive_z_clamps_to_zero() {
    let role = ExtrusionRole::OuterWall;
    let points = short_path(0.4, 1.0);
    let hits = vec![
        hit_at_d(0.03, [0.0, 0.0, 1.0]),
        hit_at_d(-0.05, [0.0, 0.0, 1.0]),
    ];
    let out = contour_path_with_hits(&role, &points, &params(0.0), &hits)
        .expect("perimeter contour succeeds")
        .expect("negative sample contours");
    assert_eq!(out.len(), 2);
    assert_close(out[0].z, PRINT_Z, "positive perimeter d is zeroed");
    assert_close(out[0].flow_factor, 1.0, "zero-d perimeter flow unchanged");
    assert_close(out[1].z, PRINT_Z - 0.05, "negative perimeter d kept");
    assert_close(
        out[1].flow_factor,
        (HEIGHT - 0.05) / HEIGHT,
        "negative flow",
    );
}

#[test]
fn subdivision_and_collinearity_pruning_preserve_i_zero() {
    let role = ExtrusionRole::TopSolidInfill;
    let points = vec![point(0.0, 0.0, 0.4, 1.0), point(1.0, 0.0, 0.4, 1.0)];
    assert_eq!(raycast_samples(&points).len(), 11, "1.0 mm -> 11 samples");

    // Constant d: interior collinear samples collapse onto the last point;
    // the `i == 0` corner is preserved, leaving start and end.
    let hits = constant_hits(&points, -0.05, [0.0, 0.0, 1.0]);
    let out = contour_path_with_hits(&role, &points, &params(0.0), &hits)
        .expect("collinear contour succeeds")
        .expect("non-zero d contours");
    assert!(out.len() <= 11, "never more than one point per sample");
    assert_eq!(out.len(), 2, "collinear interior collapsed");
    assert_close(out[0].x, 0.0, "i == 0 corner x preserved");
    assert_close(out[1].x, 1.0, "last x preserved");
    assert_close64(f64::from(out[0].flow_factor), 0.75, "flow ratio");

    // Curved d keeps interior points (not collinear) but still <= 11 samples.
    let curved_hits: Vec<Option<ZaaRaycastHit>> = (0..11)
        .map(|i| {
            let d = -0.05 - 0.001 * (i * i) as f64;
            hit_at_d(d, [0.0, 0.0, 1.0])
        })
        .collect();
    let curved = contour_path_with_hits(&role, &points, &params(0.0), &curved_hits)
        .expect("curved contour succeeds")
        .expect("curved d contours");
    assert!(
        curved.len() > 2 && curved.len() <= 11,
        "got {}",
        curved.len()
    );
}

#[test]
fn non_ironing_volumetric_ratio_matches_height_plus_d_over_height() {
    let role = ExtrusionRole::TopSolidInfill;
    let points = short_path(0.4, 1.2);
    let hits = constant_hits(&points, -0.10, [0.0, 0.0, 1.0]);
    let out = contour_path_with_hits(&role, &points, &params(0.0), &hits)
        .expect("flow ratio succeeds")
        .expect("contours");
    let expected = 1.2 * (HEIGHT - 0.10) / HEIGHT;
    for p in &out {
        assert_close64(f64::from(p.flow_factor), expected, "flow_factor_out");
    }
}

#[test]
fn low_z_guard_rejects() {
    let role = ExtrusionRole::TopSolidInfill;
    let points = short_path(0.4, 1.0);
    // print_z 0.15, slice_z 0.0, height 0.2, min_down = -0.15 -> new_z = 0.0.
    // exhaustive: fixture pins every ZaaParams field explicitly
    let params = ZaaParams {
        layer_index: 3,
        entity_id: 42,
        print_z: 0.15,
        slice_z: 0.0,
        height: 0.2,
        min_z: 0.05,
        minimize_perimeter_height_deg: 35.0,
    };
    let hits: Vec<Option<ZaaRaycastHit>> = (0..raycast_samples(&points).len())
        .map(|_| {
            Some(ZaaRaycastHit {
                distance: 0.0,
                normal: [0.0, 0.0, 1.0],
            })
        })
        .collect();
    let error = contour_path_with_hits(&role, &points, &params, &hits)
        .expect_err("new_z below 0.1 must fail");
    match error {
        ZaaError::LowZ {
            layer_index,
            entity_id,
            new_z,
        } => {
            assert_eq!(layer_index, 3);
            assert_eq!(entity_id, 42);
            assert!((f64::from(new_z) - 0.0).abs() < 1.0e-4, "new_z = {new_z}");
        }
    }
}

#[test]
fn ineligible_roles_and_short_paths_are_untouched() {
    let points = short_path(0.4, 1.0);
    let hits = constant_hits(&points, -0.05, [0.0, 0.0, 1.0]);
    for role in [
        ExtrusionRole::SparseInfill,
        ExtrusionRole::BottomSolidInfill,
        ExtrusionRole::InternalSolidInfill,
        ExtrusionRole::SupportMaterial,
    ] {
        assert!(
            contour_path_with_hits(&role, &points, &params(35.0), &hits)
                .expect("ineligible role returns Ok")
                .is_none(),
            "{role:?} must be untouched"
        );
    }
    let single = vec![point(0.0, 0.0, 0.4, 1.0)];
    assert!(
        contour_path_with_hits(&ExtrusionRole::TopSolidInfill, &single, &params(35.0), &[])
            .expect("short path returns Ok")
            .is_none(),
        "fewer than two points must be untouched"
    );
}
