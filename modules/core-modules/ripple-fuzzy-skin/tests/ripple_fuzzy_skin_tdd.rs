//! AC-7 for `ripple-fuzzy-skin`: an arc-length-driven sine (not a noise
//! sample) completing exactly `fuzzy_skin_ripples_per_layer` full periods
//! around a closed loop, with `fuzzy_skin_ripple_offset` shifting the phase by
//! `ripple_phase_shift_rad`, `fuzzy_skin_layers_between_ripple_offset`
//! recurring the shift every N layers, and byte-identity across
//! `fuzzy_skin_scale`, `fuzzy_skin_octaves`, and `fuzzy_skin_persistence`.

use slicer_ir::{
    ConfigView, ExtrusionPath3D, LoopType, Point3WithWidth, WallBoundaryType, WallFeatureFlags,
    WallLoop, WidthProfile,
};
use slicer_sdk::builders::PerimeterOutputBuilder;
use slicer_sdk::test_prelude::ConfigViewBuilder;
use slicer_sdk::test_support::fixtures::{extrusion_path3d_base, wall_loop_base};
use slicer_sdk::traits::LayerModule;
use slicer_sdk::views::PerimeterRegionView;

use ripple_fuzzy_skin::RippleFuzzySkin;

const THICKNESS: f32 = 0.3;
const POINT_DISTANCE: f64 = 0.5;

fn config_for(ripples_per_layer: i64, ripple_offset: f64, layers_between: i64) -> ConfigView {
    ConfigViewBuilder::new()
        .float("fuzzy_skin_thickness", 0.3)
        .float("fuzzy_skin_point_distance", POINT_DISTANCE)
        .string("fuzzy_skin", "external")
        .bool("fuzzy_skin_first_layer", true)
        .string("fuzzy_skin_mode", "displacement")
        .int("fuzzy_skin_ripples_per_layer", ripples_per_layer)
        .float("fuzzy_skin_ripple_offset", ripple_offset)
        .int("fuzzy_skin_layers_between_ripple_offset", layers_between)
        .build()
}

fn config_with_noise_params(
    ripples_per_layer: i64,
    ripple_offset: f64,
    layers_between: i64,
    scale: f64,
    octaves: i64,
    persistence: f64,
) -> ConfigView {
    ConfigViewBuilder::new()
        .float("fuzzy_skin_thickness", 0.3)
        .float("fuzzy_skin_point_distance", POINT_DISTANCE)
        .string("fuzzy_skin", "external")
        .bool("fuzzy_skin_first_layer", true)
        .string("fuzzy_skin_mode", "displacement")
        .int("fuzzy_skin_ripples_per_layer", ripples_per_layer)
        .float("fuzzy_skin_ripple_offset", ripple_offset)
        .int("fuzzy_skin_layers_between_ripple_offset", layers_between)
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

/// Closed 20 mm square outer loop: 80 mm perimeter, so the closed-loop
/// ripple anchor lies on the left-bottom corner/edge crossing of y = 0.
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
    let module = RippleFuzzySkin::from_config(config).expect("ripple config must bind");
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

/// Count contiguous same-sign runs (half-period lobes) ignoring near-zero
/// samples. A sine completing `N` full periods around the loop has `2N` runs.
fn half_period_runs(samples: &[f32]) -> usize {
    let mut last = 0_i32;
    let mut runs = 0_usize;
    for &sample in samples {
        if sample.abs() <= 1e-4 {
            continue;
        }
        let sign = if sample > 0.0 { 1 } else { -1 };
        if sign != last {
            runs += 1;
            last = sign;
        }
    }
    runs
}

fn assert_negated(left: &[f32], right: &[f32]) {
    assert_eq!(left.len(), right.len());
    assert!(!left.is_empty());
    for (index, (a, b)) in left.iter().zip(right.iter()).enumerate() {
        assert!(
            (a + b).abs() < 1e-4,
            "samples at index {index} must be negated by a pi phase shift: a={a} b={b}"
        );
    }
}

#[test]
fn ripple_completes_exact_period_count_around_closed_loop() {
    let four = displacement_samples(&run(&config_for(4, 0.0, 1), 1));
    let eight = displacement_samples(&run(&config_for(8, 0.0, 1), 1));
    assert!(!four.is_empty());
    assert_eq!(
        half_period_runs(&four),
        8,
        "ripples_per_layer=4 must complete exactly four full periods (8 half-period runs)"
    );
    assert_eq!(
        half_period_runs(&eight),
        16,
        "ripples_per_layer=8 must complete exactly eight full periods (16 half-period runs)"
    );
    assert_ne!(four, eight);
}

#[test]
fn ripple_offset_shifts_phase_by_canonical_phase_shift() {
    // Layer 1 with layers_between=1 gives period_index=1; offset=50% shifts
    // by pi radians, negating every sin sample relative to offset=0.
    assert_eq!(
        fuzzy_skin_core::ripple_phase_shift_rad(1, 50.0, 1),
        std::f64::consts::PI,
        "test premise: ripple_phase_shift_rad(1, 50, 1) is pi"
    );
    let baseline = displacement_samples(&run(&config_for(4, 0.0, 1), 1));
    let shifted = displacement_samples(&run(&config_for(4, 50.0, 1), 1));
    assert_ne!(
        baseline, shifted,
        "ripple_offset must shift the displacement sequence"
    );
    assert_negated(&baseline, &shifted);

    // Layer 0 has period_index 0, so offset 50% is still unshifted.
    let layer_zero_baseline = displacement_samples(&run(&config_for(4, 0.0, 1), 0));
    let layer_zero_offset = displacement_samples(&run(&config_for(4, 50.0, 1), 0));
    assert_eq!(
        layer_zero_baseline, layer_zero_offset,
        "period_index 0 must have zero phase shift regardless of ripple_offset"
    );
}

#[test]
fn layers_between_ripple_offset_recurs_phase_shift_every_n_layers() {
    let offset_layers = config_for(4, 50.0, 2);
    let zero_offset = config_for(4, 0.0, 2);
    let layer0 = run(&offset_layers, 0);
    let layer1 = run(&offset_layers, 1);
    assert_eq!(
        layer0, layer1,
        "layers_between=2: layers 0 and 1 both have period_index 0 and must match"
    );
    let layer2 = displacement_samples(&run(&offset_layers, 2));
    let layer2_zero = displacement_samples(&run(&zero_offset, 2));
    let layer1_samples = displacement_samples(&layer1);
    assert_ne!(
        layer2, layer1_samples,
        "period_index 1 layer must be phase-shifted"
    );
    assert_negated(&layer2_zero, &layer2);
    let layer3 = displacement_samples(&run(&offset_layers, 3));
    assert_ne!(
        layer3, layer2_zero,
        "layer 3 must keep the period_index 1 shift"
    );
}

#[test]
fn ripple_ignores_scale_octaves_and_persistence() {
    let base = config_with_noise_params(4, 50.0, 1, 1.0, 4, 0.5);
    let variants = [
        config_with_noise_params(4, 50.0, 1, 10.0, 4, 0.5),
        config_with_noise_params(4, 50.0, 1, 1.0, 8, 0.5),
        config_with_noise_params(4, 50.0, 1, 1.0, 4, 0.9),
    ];
    let reference = run(&base, 2);
    for variant in &variants {
        let output = run(variant, 2);
        assert_eq!(
            output, reference,
            "ripple short-circuits before any noise module; scale/octaves/persistence must not change output"
        );
    }
    let samples = displacement_samples(&reference);
    assert!(
        samples
            .iter()
            .all(|sample| sample.is_finite() && sample.abs() <= 1.0 + 1e-5),
        "ripple sine sample must stay finite and within [-1, 1]"
    );
}

#[test]
fn ripple_output_is_deterministic() {
    let config = config_for(4, 50.0, 1);
    assert_eq!(run(&config, 2), run(&config, 2));
}
