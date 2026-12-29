//! AC-3 and AC-4 for `perlin-fuzzy-skin`: scale changes the coherent-noise
//! frequency (larger scale is smoother), octaves add higher-frequency detail,
//! and persistence weights the higher octaves' amplitude.

use slicer_ir::{
    ConfigView, ExtrusionPath3D, LoopType, Point3WithWidth, WallBoundaryType, WallFeatureFlags,
    WallLoop, WidthProfile,
};
use slicer_sdk::builders::PerimeterOutputBuilder;
use slicer_sdk::test_prelude::ConfigViewBuilder;
use slicer_sdk::test_support::fixtures::{extrusion_path3d_base, wall_loop_base};
use slicer_sdk::traits::LayerModule;
use slicer_sdk::views::PerimeterRegionView;

use perlin_fuzzy_skin::PerlinFuzzySkin;

const THICKNESS: f32 = 0.3;

fn config_for(scale: f64, octaves: i64, persistence: f64) -> ConfigView {
    ConfigViewBuilder::new()
        .float("fuzzy_skin_thickness", f64::from(THICKNESS))
        .float("fuzzy_skin_point_distance", 0.4)
        .string("fuzzy_skin", "external")
        .bool("fuzzy_skin_first_layer", true)
        .string("fuzzy_skin_mode", "displacement")
        .float("fuzzy_skin_scale", scale)
        .int("fuzzy_skin_octaves", octaves)
        .float("fuzzy_skin_persistence", persistence)
        .build()
}

fn pt(x: f32, y: f32, z: f32, width: f32) -> Point3WithWidth {
    Point3WithWidth {
        x,
        y,
        z,
        width,
        flow_factor: 1.0,
        ..Default::default()
    }
}

/// Closed 20 mm square outer loop: 80 mm perimeter, sampled in millimetres.
fn square_wall() -> WallLoop {
    let points = vec![
        pt(0.0, 0.0, 0.2, 0.4),
        pt(20.0, 0.0, 0.2, 0.4),
        pt(20.0, 20.0, 0.2, 0.4),
        pt(0.0, 20.0, 0.2, 0.4),
        pt(0.0, 0.0, 0.2, 0.4),
    ];
    let widths = points.iter().map(|point| point.width).collect();
    let mut wall = wall_loop_base(LoopType::Outer, WallBoundaryType::ExteriorSurface);
    let role = wall.path.role.clone();
    wall.path = ExtrusionPath3D {
        points,
        ..extrusion_path3d_base(role)
    };
    wall.width_profile = WidthProfile { widths };
    wall.feature_flags = vec![WallFeatureFlags::default(); wall.path.points.len()];
    wall
}

fn region_with_walls(walls: Vec<WallLoop>) -> PerimeterRegionView {
    let mut view = PerimeterRegionView::default();
    view.set_object_id("obj-0".to_string());
    view.set_region_id(0);
    view.set_wall_loops(walls);
    view.set_infill_areas(vec![]);
    view.set_seam_candidates(vec![]);
    view.set_resolved_seam(None);
    view
}

fn run(config: &ConfigView, layer_index: u32) -> Vec<WallLoop> {
    let module = PerlinFuzzySkin::from_config(config).expect("perlin config must bind");
    let regions = vec![region_with_walls(vec![square_wall()])];
    let mut output = PerimeterOutputBuilder::new();
    module
        .run_wall_postprocess(layer_index, &regions, &mut output, config)
        .expect("run_wall_postprocess must succeed");
    output.wall_loops().to_vec()
}

/// Recover the signed perpendicular displacement sample sequence (scaled by
/// thickness) from the emitted outer wall, segment by segment.
fn displacement_samples(walls: &[WallLoop]) -> Vec<f32> {
    let input = square_wall();
    let out = &walls[0].path.points;
    let src = &input.path.points;
    let mut samples = Vec::new();
    let mut idx = 1;
    for seg in 0..src.len() - 1 {
        let p0 = src[seg];
        let p1 = src[seg + 1];
        let dx = p1.x - p0.x;
        let dy = p1.y - p0.y;
        let len = (dx * dx + dy * dy).sqrt();
        let perp_x = -dy / len;
        let perp_y = dx / len;
        while idx < out.len() {
            let q = out[idx];
            if q.x == p1.x && q.y == p1.y && q.z == p1.z {
                idx += 1;
                break;
            }
            let offset = (q.x - p0.x) * perp_x + (q.y - p0.y) * perp_y;
            samples.push(offset / THICKNESS);
            idx += 1;
        }
    }
    samples
}

fn sign_changes(samples: &[f32]) -> usize {
    let mut last = 0_i32;
    let mut changes = 0_usize;
    for &sample in samples {
        if sample == 0.0 {
            continue;
        }
        let sign = if sample > 0.0 { 1 } else { -1 };
        if last != 0 && sign != last {
            changes += 1;
        }
        last = sign;
    }
    changes
}

fn variance(samples: &[f32]) -> f64 {
    let mean = samples.iter().map(|&s| f64::from(s)).sum::<f64>() / samples.len() as f64;
    samples
        .iter()
        .map(|&s| {
            let d = f64::from(s) - mean;
            d * d
        })
        .sum::<f64>()
        / samples.len() as f64
}

#[test]
fn perlin_scale_controls_frequency_and_larger_scale_is_smoother() {
    let scale_one = displacement_samples(&run(&config_for(1.0, 4, 0.5), 1));
    let scale_ten = displacement_samples(&run(&config_for(10.0, 4, 0.5), 1));
    assert!(!scale_one.is_empty());
    assert_eq!(scale_one.len(), scale_ten.len());
    assert_ne!(
        scale_one, scale_ten,
        "scale must change the Perlin displacement sequence"
    );
    let changes_one = sign_changes(&scale_one);
    let changes_ten = sign_changes(&scale_ten);
    assert!(
        changes_ten < changes_one,
        "SetFrequency(1 / scale): scale 10 must be measurably smoother than scale 1; \
         sign changes scale1={changes_one} scale10={changes_ten}"
    );
}

#[test]
fn perlin_octaves_add_higher_frequency_detail() {
    let one = displacement_samples(&run(&config_for(10.0, 1, 0.5), 1));
    let eight = displacement_samples(&run(&config_for(10.0, 8, 0.5), 1));
    assert_ne!(
        one, eight,
        "octave count must change the Perlin displacement sequence"
    );
    let changes_one = sign_changes(&one);
    let changes_eight = sign_changes(&eight);
    assert!(
        changes_eight > changes_one,
        "SetOctaveCount: 8 octaves must add strictly more sign changes than 1; \
         sign changes oct1={changes_one} oct8={changes_eight}"
    );
}

#[test]
fn perlin_persistence_weights_higher_octave_amplitude() {
    let low = displacement_samples(&run(&config_for(1.0, 4, 0.1), 1));
    let high = displacement_samples(&run(&config_for(1.0, 4, 0.9), 1));
    assert_ne!(
        low, high,
        "persistence must change the Perlin displacement sequence"
    );
    let variance_low = variance(&low);
    let variance_high = variance(&high);
    assert!(
        variance_high > variance_low,
        "SetPersistence: 0.9 must have strictly larger displacement variance than 0.1 \
         at fixed octave count > 1; variance p0.1={variance_low} p0.9={variance_high}"
    );
}

#[test]
fn perlin_output_is_deterministic_finite_and_bounded() {
    let config = config_for(1.0, 4, 0.5);
    let first = run(&config, 1);
    let second = run(&config, 1);
    assert_eq!(
        first, second,
        "identical config and layer must be deterministic"
    );
    let samples = displacement_samples(&first);
    assert!(!samples.is_empty());
    assert!(
        samples
            .iter()
            .all(|sample| sample.is_finite() && sample.abs() <= 1.0 + 1e-5),
        "Perlin sample must stay finite and within [-1, 1]"
    );
}
