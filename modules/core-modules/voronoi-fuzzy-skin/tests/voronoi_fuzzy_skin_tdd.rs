//! AC-6 for `voronoi-fuzzy-skin`: responds to `fuzzy_skin_scale` and is
//! byte-identical across two different `fuzzy_skin_octaves` values and across
//! two different `fuzzy_skin_persistence` values (canonical Voronoi uses only
//! frequency and a fixed `SetDisplacement(1.0)`).

use slicer_ir::{
    ConfigView, ExtrusionPath3D, LoopType, Point3WithWidth, WallBoundaryType, WallFeatureFlags,
    WallLoop, WidthProfile,
};
use slicer_sdk::builders::PerimeterOutputBuilder;
use slicer_sdk::test_prelude::ConfigViewBuilder;
use slicer_sdk::test_support::fixtures::{extrusion_path3d_base, wall_loop_base};
use slicer_sdk::traits::LayerModule;
use slicer_sdk::views::PerimeterRegionView;

use voronoi_fuzzy_skin::VoronoiFuzzySkin;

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

fn run(config: &ConfigView, layer_index: u32) -> Vec<WallLoop> {
    let module = VoronoiFuzzySkin::from_config(config).expect("voronoi config must bind");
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

#[test]
fn voronoi_responds_to_scale() {
    let scale_one = run(&config_for(1.0, 4, 0.5), 1);
    let scale_ten = run(&config_for(10.0, 4, 0.5), 1);
    assert_ne!(
        scale_one, scale_ten,
        "voronoi must respond to fuzzy_skin_scale"
    );
    let samples_one = displacement_samples(&scale_one);
    let samples_ten = displacement_samples(&scale_ten);
    assert_eq!(samples_one.len(), samples_ten.len());
    assert_ne!(samples_one, samples_ten);
    assert!(!samples_one.is_empty());
}

#[test]
fn voronoi_is_byte_identical_across_octave_values() {
    let oct_one = run(&config_for(1.0, 1, 0.5), 1);
    let oct_eight = run(&config_for(1.0, 8, 0.5), 1);
    assert_eq!(
        oct_one, oct_eight,
        "canonical Voronoi never receives SetOctaveCount; output must be \
         byte-identical across fuzzy_skin_octaves values"
    );
    assert!(!displacement_samples(&oct_one).is_empty());
}

#[test]
fn voronoi_is_byte_identical_across_persistence_values() {
    let low = run(&config_for(1.0, 4, 0.1), 1);
    let high = run(&config_for(1.0, 4, 0.9), 1);
    assert_eq!(
        low, high,
        "canonical Voronoi never receives SetPersistence; output must be \
         byte-identical across fuzzy_skin_persistence values"
    );
    assert!(!displacement_samples(&low).is_empty());
}

#[test]
fn voronoi_output_is_deterministic_and_bounded() {
    let config = config_for(1.0, 4, 0.5);
    let first = run(&config, 1);
    let second = run(&config, 1);
    assert_eq!(first, second);
    let samples = displacement_samples(&first);
    assert!(
        samples
            .iter()
            .all(|sample| sample.is_finite() && sample.abs() <= 1.0 + 1e-5),
        "Voronoi sample must stay finite and within [-1, 1]"
    );
}
