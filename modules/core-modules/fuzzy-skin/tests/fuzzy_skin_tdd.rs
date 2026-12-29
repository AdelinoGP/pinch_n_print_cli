//! TDD tests for the fuzzy-skin module: canonical `should_fuzzify` gate,
//! `fuzzy_skin_first_layer`, and the three `fuzzy_skin_mode` geometries
//! (packet orca-feature-gaps_09), plus the preserved parallel-array and
//! determinism invariants.

use slicer_ir::{
    ConfigView, ExtrusionPath3D, LoopType, Point3WithWidth, WallBoundaryType, WallFeatureFlags,
    WallLoop, WidthProfile,
};
use slicer_sdk::builders::PerimeterOutputBuilder;
use slicer_sdk::test_prelude::ConfigViewBuilder;
use slicer_sdk::test_support::fixtures::{extrusion_path3d_base, wall_loop_base};
use slicer_sdk::traits::LayerModule;
use slicer_sdk::views::PerimeterRegionView;

use fuzzy_skin::FuzzySkinModule;

// ============================================================================
// Fixture helpers
// ============================================================================

fn base_config_builder() -> ConfigViewBuilder {
    ConfigViewBuilder::new()
        .float("fuzzy_skin_thickness", 0.2)
        .float("fuzzy_skin_point_distance", 0.3)
        .string("fuzzy_skin", "disabled_fuzzy")
        .bool("fuzzy_skin_first_layer", false)
        .string("fuzzy_skin_mode", "displacement")
}

fn config_for(fuzzy_skin: &str, first_layer: bool, mode: &str) -> ConfigView {
    base_config_builder()
        .string("fuzzy_skin", fuzzy_skin)
        .bool("fuzzy_skin_first_layer", first_layer)
        .string("fuzzy_skin_mode", mode)
        .build()
}

fn default_config() -> ConfigView {
    base_config_builder().build()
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

fn square_points(z: f32, width: f32) -> Vec<Point3WithWidth> {
    vec![
        pt(0.0, 0.0, z, width),
        pt(10.0, 0.0, z, width),
        pt(10.0, 10.0, z, width),
        pt(0.0, 10.0, z, width),
        pt(0.0, 0.0, z, width),
    ]
}

/// Two-point straight outer path along +x, used to isolate the mode geometry.
fn straight_points(z: f32, width: f32) -> Vec<Point3WithWidth> {
    vec![pt(0.0, 0.0, z, width), pt(10.0, 0.0, z, width)]
}

/// Wall loop with all per-vertex feature flags false: the canonical gate alone
/// must select loops for perturbation.
fn make_wall(loop_type: LoopType, perimeter_index: u32, points: Vec<Point3WithWidth>) -> WallLoop {
    let widths: Vec<f32> = points.iter().map(|point| point.width).collect();
    let flags = vec![WallFeatureFlags::default(); points.len()];
    let mut wall = wall_loop_base(loop_type, WallBoundaryType::ExteriorSurface);
    wall.perimeter_index = perimeter_index;
    let role = wall.path.role.clone();
    wall.path = ExtrusionPath3D {
        points,
        ..extrusion_path3d_base(role)
    };
    wall.width_profile = WidthProfile { widths };
    wall.feature_flags = flags;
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

fn run_once(config: &ConfigView, layer_index: u32, walls: Vec<WallLoop>) -> Vec<WallLoop> {
    let module = FuzzySkinModule::from_config(config).expect("config must bind");
    let regions = vec![region_with_walls(walls)];
    let mut output = PerimeterOutputBuilder::new();
    module
        .run_wall_postprocess(layer_index, &regions, &mut output, config)
        .expect("run_wall_postprocess must succeed");
    output.wall_loops().to_vec()
}

/// Canonical gate fixture: outer contour (depth 0), inner contour (depth 1),
/// hole outer loop (depth 0), and hole inner loop (depth 1).
fn gate_walls() -> Vec<WallLoop> {
    vec![
        make_wall(LoopType::Outer, 0, square_points(0.4, 0.4)),
        make_wall(LoopType::Inner, 1, square_points(0.4, 0.4)),
        make_wall(LoopType::Hole, 0, square_points(0.4, 0.4)),
        make_wall(LoopType::Hole, 1, square_points(0.4, 0.4)),
    ]
}

/// Replica of the module's deterministic xorshift32 RNG so width formulas can
/// be asserted against the exact noise sample for each vertex.
struct TestRng {
    state: u32,
}

impl TestRng {
    fn new(seed: u32) -> Self {
        Self {
            state: if seed == 0 { 1 } else { seed },
        }
    }

    fn next_f32(&mut self) -> f32 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 17;
        self.state ^= self.state << 5;
        (self.state as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

fn seed_for(layer_index: u32, wall_index: u32) -> u32 {
    layer_index
        .wrapping_mul(65537)
        .wrapping_add(wall_index.wrapping_mul(257))
        .wrapping_add(1)
}

fn expected_width(input_width: f32, sample: f32) -> f32 {
    (input_width + sample + 0.01_f32).max(0.01_f32)
}

// ============================================================================
// AC-8 (packet orca-feature-gaps_10): classic provably ignores the three
// coherent-noise parameters
// ============================================================================

#[test]
fn classic_output_is_byte_identical_across_all_three_noise_parameters() {
    let base_config = config_for("external", true, "displacement");
    let input = gate_walls();
    let baseline = run_once(&base_config, 1, input.clone());
    assert!(
        baseline[0].path.points.len() > input[0].path.points.len(),
        "fixture must actually perturb the outer loop"
    );

    let with_params = |scale: f64, octaves: i64, persistence: f64| {
        base_config_builder()
            .string("fuzzy_skin", "external")
            .bool("fuzzy_skin_first_layer", true)
            .string("fuzzy_skin_mode", "displacement")
            .float("fuzzy_skin_scale", scale)
            .int("fuzzy_skin_octaves", octaves)
            .float("fuzzy_skin_persistence", persistence)
            .build()
    };

    for config in [
        with_params(0.1, 4, 0.5),
        with_params(500.0, 4, 0.5),
        with_params(1.0, 1, 0.5),
        with_params(1.0, 10, 0.5),
        with_params(1.0, 4, 0.01),
        with_params(1.0, 4, 1.0),
    ] {
        let output = run_once(&config, 1, input.clone());
        assert_eq!(
            output, baseline,
            "classic (UniformNoise) takes no frequency/octave/persistence \
             setter; output must be byte-identical across noise parameter values"
        );
    }
}

// ============================================================================
// AC-2: canonical `should_fuzzify` six-value loop-selection gate
// ============================================================================

#[test]
fn should_fuzzify_gate_matches_canonical_for_all_six_values() {
    // Expected perturbed set per fuzzy_skin value over:
    // [outer contour p0, inner contour p1, hole outer p0, hole inner p1].
    let cases: [(&str, [bool; 4]); 6] = [
        ("disabled_fuzzy", [false, false, false, false]),
        ("none", [false, false, false, false]),
        ("external", [true, false, false, false]),
        ("hole", [false, false, true, false]),
        ("all", [true, false, true, false]),
        ("allwalls", [true, true, true, true]),
    ];

    for (fuzzy_skin, expected) in cases {
        let config = config_for(fuzzy_skin, false, "displacement");
        let input = gate_walls();
        let output = run_once(&config, 1, input.clone());
        assert_eq!(
            output.len(),
            input.len(),
            "{fuzzy_skin}: loop count must be preserved"
        );
        for (index, (input_wall, output_wall)) in input.iter().zip(output.iter()).enumerate() {
            if expected[index] {
                assert_ne!(
                    output_wall, input_wall,
                    "{fuzzy_skin}: loop {index} must be perturbed by canonical should_fuzzify"
                );
                assert!(
                    output_wall.path.points.len() > input_wall.path.points.len(),
                    "{fuzzy_skin}: loop {index} displacement must insert samples"
                );
            } else {
                assert_eq!(
                    output_wall, input_wall,
                    "{fuzzy_skin}: non-selected loop {index} must be byte-identical to input"
                );
            }
        }
    }
}

// ============================================================================
// AC-3: `fuzzy_skin_first_layer` gate
// ============================================================================

#[test]
fn first_layer_gate_suppresses_layer_zero_and_override_perturbs_outer() {
    let walls = gate_walls();

    // Default fuzzy_skin_first_layer = false: every loop at layer 0 passes
    // through byte-identical while the outer loop at layer 1 is perturbed.
    let default_first_layer = config_for("external", false, "displacement");
    let layer0 = run_once(&default_first_layer, 0, walls.clone());
    for (index, (input_wall, output_wall)) in walls.iter().zip(layer0.iter()).enumerate() {
        assert_eq!(
            output_wall, input_wall,
            "layer 0 loop {index} must pass through byte-identical when \
             fuzzy_skin_first_layer is false"
        );
    }
    let layer1 = run_once(&default_first_layer, 1, walls.clone());
    assert_ne!(
        layer1[0], walls[0],
        "layer 1 outer contour must be perturbed when fuzzy_skin = external"
    );
    assert_eq!(
        layer1[2], walls[2],
        "layer 1 hole loop must stay byte-identical under fuzzy_skin = external"
    );

    // With fuzzy_skin_first_layer = true the outer loop at layer 0 perturbs too.
    let first_layer_on = config_for("external", true, "displacement");
    let layer0_on = run_once(&first_layer_on, 0, walls.clone());
    assert_ne!(
        layer0_on[0], walls[0],
        "layer 0 outer contour must perturb when fuzzy_skin_first_layer = true"
    );
    assert_eq!(
        layer0_on[2], walls[2],
        "layer 0 hole loop must stay byte-identical under fuzzy_skin = external"
    );
    assert_eq!(
        layer0_on[1], walls[1],
        "layer 0 inner contour stays byte-identical under fuzzy_skin = external"
    );
}

// ============================================================================
// AC-4: three `fuzzy_skin_mode` geometries
// ============================================================================

#[test]
fn mode_displacement_moves_points_and_keeps_input_widths() {
    let config = config_for("external", false, "displacement");
    let input = vec![make_wall(LoopType::Outer, 0, straight_points(0.4, 0.4))];
    let output = run_once(&config, 1, input.clone());
    let out_wall = &output[0];
    let input_points = &input[0].path.points;

    assert!(
        out_wall.path.points.len() > input_points.len(),
        "displacement mode must insert resampled subdivision points"
    );
    assert_ne!(
        out_wall.path.points.as_slice(),
        input_points.as_slice(),
        "displacement mode must move emitted point coordinates off the input"
    );
    let input_width = input_points[0].width;
    for (index, width) in out_wall.width_profile.widths.iter().enumerate() {
        assert_eq!(
            *width, input_width,
            "displacement mode must keep width_profile[{index}] equal to input width"
        );
        assert_eq!(
            out_wall.path.points[index].width, *width,
            "point and profile widths must stay parallel at index {index}"
        );
    }
}

#[test]
fn mode_extrusion_keeps_point_count_and_coordinates_and_perturbs_widths() {
    let config = config_for("external", false, "extrusion");
    let input = vec![make_wall(LoopType::Outer, 0, straight_points(0.4, 0.4))];
    let output = run_once(&config, 1, input.clone());
    let out_wall = &output[0];
    let input_points = &input[0].path.points;
    let input_width = input_points[0].width;

    assert!(
        out_wall.path.points.len() > input_points.len(),
        "extrusion mode must subdivide segments along fuzzy_skin_point_distance \
         so widths vary along straight walls (OrcaSlicer parity)"
    );
    for (index, output_point) in out_wall.path.points.iter().enumerate() {
        assert!(
            output_point.y.abs() < 1e-6,
            "extrusion mode must keep subdivided point {index} collinear (y=0), got y={}",
            output_point.y
        );
        assert_eq!(
            output_point.flow_factor, input_points[0].flow_factor,
            "extrusion mode must not alter flow_factor at vertex {index}"
        );
    }

    let mut rng = TestRng::new(seed_for(1, 0));
    let sample = rng.next_f32() * 0.2_f32;
    let expected_first_sample = expected_width(input_width, sample);
    assert!(
        expected_first_sample != input_width,
        "fixture noise sample must actually perturb the width"
    );
    assert_eq!(
        out_wall.width_profile.widths[0], input_width,
        "the path start vertex keeps its input width"
    );
    assert_eq!(
        out_wall.width_profile.widths[1], expected_first_sample,
        "each perturbed width must equal max(input_width + r + 0.01, 0.01) \
         for that vertex's noise sample r"
    );
    assert!(
        out_wall
            .width_profile
            .widths
            .iter()
            .any(|width| *width != input_width),
        "extrusion mode must perturb at least one width_profile entry"
    );
    for (index, width) in out_wall.width_profile.widths.iter().enumerate() {
        assert_eq!(
            out_wall.path.points[index].width, *width,
            "point and profile widths must stay parallel at index {index}"
        );
    }
}

#[test]
fn mode_extrusion_keeps_closed_loop_point_count() {
    let config = config_for("external", false, "extrusion");
    let input = vec![make_wall(LoopType::Outer, 0, square_points(0.4, 0.4))];
    let output = run_once(&config, 1, input.clone());
    let out_wall = &output[0];

    assert!(
        out_wall.path.points.len() > input[0].path.points.len(),
        "extrusion mode subdivides closed-loop edges so variable-width bumps \
         appear along straight walls"
    );
    for output_point in &out_wall.path.points {
        let on_boundary = (output_point.x.abs() < 1e-4 || (output_point.x - 10.0).abs() < 1e-4)
            || (output_point.y.abs() < 1e-4 || (output_point.y - 10.0).abs() < 1e-4);
        assert!(
            on_boundary,
            "extrusion mode must keep every subdivided point on the original square edges, got ({}, {})",
            output_point.x, output_point.y
        );
    }
    assert!(
        out_wall
            .width_profile
            .widths
            .iter()
            .any(|width| *width != 0.4),
        "extrusion mode must perturb at least one width on a multi-segment loop"
    );
    assert_eq!(
        out_wall.feature_flags.len(),
        out_wall.path.points.len(),
        "feature flags stay parallel with points"
    );
}

#[test]
fn mode_combined_offsets_by_half_width_delta() {
    let config = config_for("external", false, "combined");
    let input = vec![make_wall(LoopType::Outer, 0, straight_points(0.4, 0.4))];
    let output = run_once(&config, 1, input.clone());
    let out_wall = &output[0];
    let input_points = &input[0].path.points;
    let input_width = input_points[0].width;

    assert!(
        out_wall.path.points.len() > input_points.len(),
        "combined mode inserts resampled subdivision points"
    );
    assert_ne!(
        out_wall.path.points.as_slice(),
        input_points.as_slice(),
        "combined mode must move point coordinates"
    );
    assert!(
        out_wall
            .width_profile
            .widths
            .iter()
            .any(|width| *width != input_width),
        "combined mode must also change widths"
    );

    // Simulate the sampling walk to recover each inserted vertex's noise
    // sample and assert both canonical formulas exactly.
    let mut rng = TestRng::new(seed_for(1, 0));
    let min_dist = 0.3_f32 * 0.75;
    let range = 0.3_f32 * 0.5;
    let seg_len = 10.0_f32;
    let mut dist = min_dist;
    let mut inserted_index = 1_usize;
    while dist < seg_len {
        let sample = rng.next_f32() * 0.2_f32;
        let rad = expected_width(input_width, sample);
        let expected_offset = (rad - input_width) / 2.0;
        let point = out_wall.path.points[inserted_index];
        let profile_width = out_wall.width_profile.widths[inserted_index];
        assert_eq!(
            point.width, rad,
            "combined inserted vertex {inserted_index} width must equal \
             max(input_width + r + 0.01, 0.01)"
        );
        assert_eq!(
            profile_width, rad,
            "combined width_profile[{inserted_index}] must match the point width"
        );
        assert!(
            (point.y - expected_offset).abs() <= 1e-5,
            "combined perpendicular offset at vertex {inserted_index} must equal \
             (perturbed_width - input_width) / 2: expected {expected_offset}, got {}",
            point.y
        );
        // The along-segment coordinate stays on the original line.
        assert!(
            (point.x - dist).abs() <= 1e-4,
            "combined vertex {inserted_index} must keep its along-segment position"
        );
        inserted_index += 1;
        dist += min_dist + rng.next_f32().abs() * range;
    }
    assert_eq!(
        inserted_index,
        out_wall.path.points.len() - 1,
        "the simulated walk must account for every inserted combined vertex"
    );
    assert_eq!(
        out_wall.path.points.last().copied(),
        Some(*input_points.last().unwrap()),
        "the original segment-end vertex passes through unchanged"
    );
}

// ============================================================================
// Preserved invariants: parallelism, determinism, finiteness, widths, errors
// ============================================================================

#[test]
fn feature_flags_and_widths_parallel_with_points() {
    let config = config_for("external", false, "displacement");
    let walls = vec![make_wall(LoopType::Outer, 0, square_points(0.4, 0.4))];
    let output = run_once(&config, 1, walls);
    let wall = &output[0];
    assert_eq!(
        wall.feature_flags.len(),
        wall.path.points.len(),
        "feature_flags.len() must equal path.points.len() after perturbation"
    );
    assert_eq!(
        wall.width_profile.widths.len(),
        wall.path.points.len(),
        "width_profile.widths.len() must equal path.points.len() after perturbation"
    );
}

#[test]
fn all_output_points_finite() {
    let config = config_for("allwalls", true, "combined");
    let walls = gate_walls();
    let output = run_once(&config, 0, walls);
    for wall in output {
        for point in &wall.path.points {
            assert!(point.x.is_finite(), "x must be finite, got {}", point.x);
            assert!(point.y.is_finite(), "y must be finite, got {}", point.y);
            assert!(point.z.is_finite(), "z must be finite, got {}", point.z);
            assert!(point.width.is_finite(), "width must be finite");
            assert!(point.flow_factor.is_finite(), "flow_factor must be finite");
        }
    }
}

#[test]
fn deterministic_output() {
    let config = config_for("external", false, "combined");
    let walls = vec![make_wall(LoopType::Outer, 0, square_points(0.4, 0.4))];
    let first = run_once(&config, 1, walls.clone());
    let second = run_once(&config, 1, walls);
    assert_eq!(
        first, second,
        "same inputs must produce identical outputs (seeded RNG)"
    );
}

#[test]
fn empty_regions_no_output() {
    let module = FuzzySkinModule::from_config(&default_config()).unwrap();
    let regions: Vec<PerimeterRegionView> = vec![];
    let mut output = PerimeterOutputBuilder::new();
    module
        .run_wall_postprocess(0, &regions, &mut output, &default_config())
        .unwrap();
    assert!(
        output.wall_loops().is_empty(),
        "empty regions should produce no wall loops"
    );
}

#[test]
fn from_config_defaults_and_invalid_enum_values() {
    FuzzySkinModule::from_config(&default_config()).expect("canonical defaults must bind");

    let invalid_skin = base_config_builder().string("fuzzy_skin", "bogus").build();
    let error = match FuzzySkinModule::from_config(&invalid_skin) {
        Ok(_) => panic!("unknown fuzzy_skin value must be rejected"),
        Err(error) => error,
    };
    assert!(
        error.fatal && error.message.contains("fuzzy_skin") && error.message.contains("bogus"),
        "unknown fuzzy_skin must fail loudly naming key and value: {error:?}"
    );

    let invalid_mode = base_config_builder()
        .string("fuzzy_skin_mode", "bogus")
        .build();
    let error = match FuzzySkinModule::from_config(&invalid_mode) {
        Ok(_) => panic!("unknown fuzzy_skin_mode value must be rejected"),
        Err(error) => error,
    };
    assert!(
        error.fatal && error.message.contains("fuzzy_skin_mode") && error.message.contains("bogus"),
        "unknown fuzzy_skin_mode must fail loudly naming key and value: {error:?}"
    );
}

#[test]
fn non_positive_or_non_finite_thickness_returns_loops_unchanged() {
    for (thickness, point_distance) in [(0.0_f64, 0.3), (0.2, 0.0), (f64::NAN, 0.3)] {
        let config = ConfigViewBuilder::new()
            .float("fuzzy_skin_thickness", thickness)
            .float("fuzzy_skin_point_distance", point_distance)
            .string("fuzzy_skin", "external")
            .bool("fuzzy_skin_first_layer", true)
            .string("fuzzy_skin_mode", "displacement")
            .build();
        let walls = vec![make_wall(LoopType::Outer, 0, square_points(0.4, 0.4))];
        let output = run_once(&config, 1, walls.clone());
        assert_eq!(
            output, walls,
            "degenerate thickness={thickness} / point_distance={point_distance} must \
             return input unchanged"
        );
    }
}

#[test]
fn inserted_samples_carry_segment_end_width_on_both_channels() {
    let config = config_for("external", false, "displacement");
    let widths = [0.4_f32, 0.6, 0.4, 0.6, 0.4];
    let xs = [0.0_f32, 10.0, 10.0, 0.0, 0.0];
    let ys = [0.0_f32, 0.0, 10.0, 10.0, 0.0];
    let flow_factors = [1.0_f32, 1.5, 0.8, 1.2, 1.0];
    let points: Vec<Point3WithWidth> = (0..5)
        .map(|i| Point3WithWidth {
            x: xs[i],
            y: ys[i],
            z: 0.4,
            width: widths[i],
            flow_factor: flow_factors[i],
            ..Default::default()
        })
        .collect();
    let wall = make_wall(LoopType::Outer, 0, points);
    let output = run_once(&config, 1, vec![wall]);
    let out = &output[0];
    assert!(
        out.path.points.len() > 5,
        "displacement mode must insert samples on the 10 mm segment"
    );
    for (index, (point, profile_width)) in out
        .path
        .points
        .iter()
        .zip(out.width_profile.widths.iter())
        .enumerate()
    {
        assert_eq!(
            point.width, *profile_width,
            "index {index} breaks the parallel-by-point width contract"
        );
    }
    let first_insert = out.path.points[1];
    assert_eq!(
        first_insert.width, 0.6,
        "first inserted sample on segment 0 must carry the segment-END width 0.6"
    );
    assert_eq!(
        out.width_profile.widths[1], 0.6,
        "first inserted sample profile width must carry the segment-END width 0.6"
    );
}

#[test]
fn closed_loop_perturbs_closing_edge() {
    let config = config_for("external", false, "displacement");
    let wall = make_wall(LoopType::Outer, 0, square_points(0.4, 0.4));
    assert!(wall.path.is_closed(), "fixture must be a closed loop");
    let output = run_once(&config, 1, vec![wall]);
    let points = &output[0].path.points;
    assert!(
        points.len() > 5,
        "closed loop must gain perturbation samples"
    );
    // Closing segment runs (0,10) -> (0,0) along x = 0; at least one sample
    // between the final straight edge's endpoints must lie off x = 0.
    let last_vertex = points.last().copied().expect("nonempty");
    let mut seen_closing_sample = false;
    for point in points.iter().rev().skip(1) {
        if (point.x - 0.0).abs() > 1e-3 || (point.y - 0.0).abs() > 1e-3 {
            if (point.x - 0.0).abs() > 1e-3 && point.y > 0.0 && point.y < 10.0 {
                seen_closing_sample = true;
                break;
            }
        } else if *point == last_vertex {
            break;
        }
    }
    assert!(
        seen_closing_sample,
        "the closing edge of a closed loop must be perturbed too"
    );
}
