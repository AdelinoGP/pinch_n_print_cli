//! AC-4 (packet `orca-feature-gaps_74`): `zaa_dont_alternate_fill_direction`
//! in `monotonic-infill` suppresses odd-layer `FRAC_PI_2` rotation only when
//! `zaa_enabled` is true.

#![allow(missing_docs)]

use slicer_ir::{BoundingBox3, ConfigView, ExtrusionPath3D, Point3};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;

use monotonic_infill::MonotonicInfill;

const SOLID_DIRECTION_DEG: f64 = 45.0;

fn config(zaa_enabled: bool, dont_alternate: bool) -> ConfigView {
    ConfigViewBuilder::new()
        .float("solid_infill_direction", SOLID_DIRECTION_DEG)
        .bool("zaa_enabled", zaa_enabled)
        .bool("zaa_dont_alternate_fill_direction", dont_alternate)
        .float("line_width", 0.45)
        .float("nozzle_diameter", 0.4)
        .float("initial_layer_line_width", 0.0)
        .float("top_surface_line_width", 0.0)
        .float("internal_solid_infill_line_width", 0.0)
        .float("sparse_infill_line_width", 0.0)
        // Packet 64 manifest defaults (required reads).
        .bool("detect_narrow_internal_solid_infill", false)
        .float("seam_gap", 0.04)
        .build()
}

fn fixture() -> SliceRegionView {
    let mut region = SliceRegionViewBuilder::new()
        .object_id("object")
        .region_id(0)
        .effective_layer_height(0.2)
        .z(1.0)
        .top_shell_index(Some(0))
        .top_solid_fill(vec![square_polygon(10.0, 10.0, 10.0)])
        .bottom_shell_index(Some(0))
        .bottom_solid_fill(vec![])
        .build();
    region.set_internal_solid_fill(vec![]);
    region.set_held_claims(vec!["claim:top-fill".to_string()]);
    region
}

fn line_angles_deg(paths: &[ExtrusionPath3D]) -> Vec<f64> {
    let mut angles = Vec::new();
    for path in paths {
        for w in path.points.windows(2) {
            let dx = f64::from(w[1].x - w[0].x);
            let dy = f64::from(w[1].y - w[0].y);
            if dx.hypot(dy) > 1.0e-6 {
                angles.push(dy.atan2(dx).to_degrees().rem_euclid(180.0));
            }
        }
    }
    angles
}

fn mean_angle_mod_180(angles: &[f64]) -> f64 {
    // All parallel fill lines fold to one orientation; verify with circular mean.
    let (mut cx, mut cy) = (0.0, 0.0);
    for &angle in angles {
        let rad = (angle * 2.0).to_radians();
        cx += rad.cos();
        cy += rad.sin();
    }
    (cy.atan2(cx).to_degrees() / 2.0).rem_euclid(180.0)
}

fn angle_delta_mod_180(a: f64, b: f64) -> f64 {
    let mut d = (a - b).rem_euclid(180.0);
    if d > 90.0 {
        d = 180.0 - d;
    }
    d
}

fn layer_orientation(zaa_enabled: bool, dont_alternate: bool, layer_index: u32) -> f64 {
    let region = fixture();
    let config = config(zaa_enabled, dont_alternate);
    let module = MonotonicInfill::from_config(&config).expect("module from_config");
    MockHost::new()
        .with_object_bounds(BoundingBox3 {
            min: Point3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            max: Point3 {
                x: 30.0,
                y: 20.0,
                z: 4.0,
            },
        })
        .install();
    let mut output = InfillOutputBuilder::new();
    let paint = PaintRegionLayerView::new(layer_index);
    module
        .run_infill(
            layer_index,
            std::slice::from_ref(&region),
            &paint,
            &mut output,
            &config,
        )
        .expect("run_infill");
    MockHost::uninstall();
    let paths = output.solid_paths().to_vec();
    assert!(!paths.is_empty(), "population guard: solid paths exist");
    let angles = line_angles_deg(&paths);
    assert!(!angles.is_empty(), "population guard: line angles exist");
    mean_angle_mod_180(&angles)
}

#[test]
fn zaa_direction_alternation_rules() {
    // Default: zaa_enabled = false, flag true -> still alternates by 90 deg.
    let z0 = layer_orientation(false, true, 0);
    let z1 = layer_orientation(false, true, 1);
    assert!(
        (angle_delta_mod_180(z0, z1) - 90.0).abs() < 1e-4,
        "zaa_enabled=false must gate the flag: layer0={z0}, layer1={z1}"
    );

    // zaa_enabled = true + flag true -> constant orientation across layers.
    let c0 = layer_orientation(true, true, 0);
    let c1 = layer_orientation(true, true, 1);
    assert!(
        angle_delta_mod_180(c0, c1) < 1e-4,
        "zaa_enabled=true + flag=true keeps orientation: layer0={c0}, layer1={c1}"
    );
    assert!(
        (angle_delta_mod_180(c0, SOLID_DIRECTION_DEG)).abs() < 1e-4,
        "constant orientation should be the base solid_infill_direction (45 deg): got {c0}"
    );

    // zaa_enabled = true + flag false -> alternates by 90 deg.
    let a0 = layer_orientation(true, false, 0);
    let a1 = layer_orientation(true, false, 1);
    assert!(
        (angle_delta_mod_180(a0, a1) - 90.0).abs() < 1e-4,
        "zaa_enabled=true + flag=false alternates: layer0={a0}, layer1={a1}"
    );
}
