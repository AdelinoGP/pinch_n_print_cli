//! AC-5 for `ridged-multi-fuzzy-skin`: distinguishable from Perlin,
//! responsive to scale and octaves, and provably byte-identical across
//! different `fuzzy_skin_persistence` values (canonical applies
//! `SetPersistence` only to Perlin and Billow).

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
use ridged_multi_fuzzy_skin::RidgedMultiFuzzySkin;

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

fn run<M: LayerModule>(config: &ConfigView, layer_index: u32) -> Vec<WallLoop> {
    let module = M::from_config(config).expect("ridged/perlin config must bind");
    let regions = vec![region_with_walls(vec![square_wall()])];
    let mut output = PerimeterOutputBuilder::new();
    module
        .run_wall_postprocess(layer_index, &regions, &mut output, config)
        .expect("run_wall_postprocess must succeed");
    output.wall_loops().to_vec()
}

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

#[test]
fn ridged_is_distinguishable_from_perlin_on_identical_input() {
    let config = config_for(1.0, 4, 0.5);
    let ridged = displacement_samples(&run::<RidgedMultiFuzzySkin>(&config, 1));
    let perlin = displacement_samples(&run::<PerlinFuzzySkin>(&config, 1));
    assert_eq!(ridged.len(), perlin.len());
    assert!(!ridged.is_empty());
    assert_ne!(
        ridged, perlin,
        "ridged multifractal must differ from perlin"
    );
}

#[test]
fn ridged_responds_to_scale_and_octaves() {
    let scale_one = displacement_samples(&run::<RidgedMultiFuzzySkin>(&config_for(1.0, 4, 0.5), 1));
    let scale_ten =
        displacement_samples(&run::<RidgedMultiFuzzySkin>(&config_for(10.0, 4, 0.5), 1));
    assert_ne!(
        scale_one, scale_ten,
        "ridged must respond to fuzzy_skin_scale"
    );
    assert!(
        sign_changes(&scale_ten) < sign_changes(&scale_one),
        "ridged scale 10 must be smoother than scale 1; scale1={} scale10={}",
        sign_changes(&scale_one),
        sign_changes(&scale_ten)
    );

    let oct_one = displacement_samples(&run::<RidgedMultiFuzzySkin>(&config_for(10.0, 1, 0.5), 1));
    let oct_eight =
        displacement_samples(&run::<RidgedMultiFuzzySkin>(&config_for(10.0, 8, 0.5), 1));
    assert_ne!(
        oct_one, oct_eight,
        "ridged must respond to fuzzy_skin_octaves (SetOctaveCount changes the multifractal sum)"
    );
    let max_delta = oct_one
        .iter()
        .zip(oct_eight.iter())
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);
    assert!(
        max_delta > 1e-3,
        "octave count must materially change the ridged displacement sequence; max_delta={max_delta}"
    );
}

#[test]
fn ridged_is_byte_identical_across_persistence_values() {
    let low = run::<RidgedMultiFuzzySkin>(&config_for(1.0, 4, 0.1), 1);
    let high = run::<RidgedMultiFuzzySkin>(&config_for(1.0, 4, 0.9), 1);
    assert_eq!(
        low, high,
        "canonical never calls SetPersistence on RidgedMulti; output must be \
         byte-identical across fuzzy_skin_persistence values"
    );
    let samples_low = displacement_samples(&low);
    let samples_high = displacement_samples(&high);
    assert_eq!(samples_low, samples_high);
    assert!(!samples_low.is_empty());
}

#[test]
fn ridged_output_is_deterministic_and_bounded() {
    let config = config_for(1.0, 4, 0.5);
    let first = run::<RidgedMultiFuzzySkin>(&config, 1);
    let second = run::<RidgedMultiFuzzySkin>(&config, 1);
    assert_eq!(first, second);
    let samples = displacement_samples(&first);
    assert!(
        samples
            .iter()
            .all(|sample| sample.is_finite() && sample.abs() <= 1.0 + 1e-5),
        "RidgedMulti sample must stay finite and within [-1, 1]"
    );
}
