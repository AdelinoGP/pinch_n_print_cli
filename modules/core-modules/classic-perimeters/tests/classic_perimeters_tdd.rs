//! TDD tests for classic perimeter generation.
//!
//! Tests the ClassicPerimeters LayerModule implementation for the
//! Layer::Perimeters stage per docs/01_system_architecture.md.

use classic_perimeters::ClassicPerimeters;
use slicer_core::flow::line_width_to_spacing;
use slicer_ir::{ConfigView, ExPolygon, ExtrusionRole, LoopType, Polygon, WallBoundaryType};
use slicer_sdk::builders::PerimeterOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;

/// Create a square ExPolygon centered at origin with given side length in mm.
fn make_square(side_mm: f32) -> ExPolygon {
    square_polygon(0.0, 0.0, side_mm)
}

/// Baseline builder for `run_perimeters` fixtures (packet 06 5c-prime,
/// design.md item 11): holds every key the module's classified reads touch on
/// the tested path — the `require_*` keys — at the guest's manifest-default
/// values (classic-perimeters.toml [config.schema]). The wall-width keys hold
/// the auto sentinel 0 and resolve through the fixture's `line_width` (the
/// already-expanded base width), matching the pre-migration fallback behavior
/// exactly. Tests that exercise a specific key add it after this baseline so
/// their explicit value wins.
///
/// The wall/gap speeds are deliberately absent: the module no longer reads
/// them. They feed the host `FeedrateConfig` directly, and classic paths carry
/// the neutral speed factor (wayfinder ticket 134).
fn baseline_config() -> ConfigViewBuilder {
    ConfigViewBuilder::new()
        .float("resolution", 0.01)
        .float("nozzle_diameter", 0.4)
        .float("layer_height", 0.2)
        .float("bridge_line_width", 0.0)
        .float("initial_layer_line_width", 0.0)
        .float("outer_wall_line_width", 0.0)
        .float("inner_wall_line_width", 0.0)
        .float("seam_candidate_angle_threshold_deg", 30.0)
        .float("filter_out_gap_fill", 0.5)
        .float("sparse_infill_density", 20.0)
        .float("bridge_flow", 1.0)
        .float("smaller_perimeter_line_width", 0.25)
        .float("small_perimeter_threshold", 0.8)
        .float("narrow_loop_length_threshold_mm", 10.0)
        .float("min_width_top_surface", 0.0)
        .float_or_percent("infill_wall_overlap", 15.0, true)
        .float_or_percent("top_bottom_infill_wall_overlap", 25.0, true)
        .bool("detect_thin_wall", true)
        .bool("gap_fill_medial_axis_on_painted", false)
        .bool("slice_has_paint", false)
        .bool("precise_outer_wall", false)
        .bool("alternate_extra_wall", false)
        .bool("spiral_mode", false)
        .bool("extra_perimeters_on_overhangs", false)
        .bool("only_one_wall_top", false)
        .bool("only_one_wall_first_layer", false)
        .bool("thick_bridges", false)
        .int("extra_perimeters", 0)
        .int("support_raft_layers", 0)
        .bool("detect_overhang_wall", true)
        .bool("overhang_reverse", false)
        .bool("overhang_reverse_internal_only", false)
        .float_or_percent("overhang_reverse_threshold", 50.0, true)
        .float("perimeter_arc_tolerance", 0.0125)
}

/// Create a config with specified wall_loops and line_width.
fn make_config(wall_loops: u32, line_width: f64) -> ConfigView {
    baseline_config()
        .int("wall_loops", wall_loops as i64)
        .float("line_width", line_width)
        .build()
}

/// Create a config with speed settings too.
fn make_speed_config(
    wall_loops: u32,
    line_width: f64,
    outer_speed: f64,
    inner_speed: f64,
) -> ConfigView {
    baseline_config()
        .int("wall_loops", wall_loops as i64)
        .float("line_width", line_width)
        .float("outer_wall_speed", outer_speed)
        .float("inner_wall_speed", inner_speed)
        .build()
}

/// Create a SliceRegionView with a single square polygon.
fn make_region(side_mm: f32, z: f32) -> SliceRegionView {
    SliceRegionViewBuilder::new()
        .object_id("obj-1")
        .region_id(1)
        .z(z)
        .add_polygon(make_square(side_mm))
        .build()
}

/// Exercise live module factors, not a hand-authored neutral entity. Absolute F
/// pins catch a shared slowdown that a tool/global feedrate ratio cannot detect.
#[test]
fn auto_wall_factors_emit_absolute_volumetric_feedrates() {
    use slicer_gcode::{DefaultGCodeEmitter, GCodeEmitter};
    use slicer_ir::{
        ConfigValue, FeedrateConfig, GCodeCommand, LayerCollectionIR, PrintEntity, ResolvedConfig,
    };
    use slicer_sdk::test_support::fixtures::print_entity_base;

    for (outer_speed, inner_speed, max, outer_f, inner_f) in [
        // 8 / (0.4 * 0.2 * 1) * 60 = F6000; 12 gives F9000.
        (0.0, 0.0, 8.0, 6000.0, 6000.0),
        (0.0, 0.0, 12.0, 9000.0, 9000.0),
        // Explicit speeds emit exactly the configured value: 30 mm/s -> F1800,
        // 45 mm/s -> F2700. Before ticket 134 the module's private /50 base
        // double-counted these as F1080/F2430.
        (30.0, 45.0, 0.0, 1800.0, 2700.0),
    ] {
        // Construct with positive speeds, then override at invocation time:
        // this also catches incorrectly retaining cached non-AUTO factors.
        let module = ClassicPerimeters::from_config(&make_config(2, 0.4)).unwrap();
        let config = make_speed_config(2, 0.4, outer_speed, inner_speed);
        let mut output = PerimeterOutputBuilder::new();
        module
            .run_perimeters(
                0,
                &[make_region(10.0, 0.2)],
                &PaintRegionLayerView::new(0),
                &mut output,
                &config,
            )
            .unwrap();
        let layer = LayerCollectionIR {
            // Emit on layer 1: layer 0 is overridden by `initial_layer_speed`,
            // which is not what these base/volumetric feedrate pins measure.
            global_layer_index: 1,
            z: 0.2,
            ordered_entities: output
                .wall_loops()
                .iter()
                .enumerate()
                .map(|(index, wall)| PrintEntity {
                    entity_id: index as u64,
                    path: wall.path.clone(),
                    ..print_entity_base(wall.path.role.clone())
                })
                .collect(),
            ..Default::default()
        };
        let mut resolved = ResolvedConfig {
            initial_layer_print_height: 0.2,
            ..Default::default()
        };
        resolved.extensions.insert(
            "filament_max_volumetric_speed".into(),
            ConfigValue::Float(max),
        );
        let emitter = DefaultGCodeEmitter::new_with_config(
            "1.0".into(),
            FeedrateConfig {
                outer_wall_speed: outer_speed as f32,
                inner_wall_speed: inner_speed as f32,
                ..Default::default()
            },
        )
        .with_resolved_config(resolved);
        let gcode = emitter.emit_gcode(&[layer]).unwrap();
        for (role, expected_f) in [
            (ExtrusionRole::OuterWall, outer_f),
            (ExtrusionRole::InnerWall, inner_f),
        ] {
            let feeds: Vec<_> = gcode
                .commands
                .iter()
                .filter_map(|command| match command {
                    GCodeCommand::Move {
                        role: move_role,
                        e: Some(e),
                        f: Some(f),
                        ..
                    } if *move_role == role && *e > 0.0 => Some(*f),
                    _ => None,
                })
                .collect();
            assert!(
                !feeds.is_empty(),
                "live module must emit extruding {role:?} moves"
            );
            assert!(feeds.iter().all(|f| *f == expected_f), "{role:?}, speeds={outer_speed}/{inner_speed}, max={max}: expected F{expected_f}, got {feeds:?}");
        }
    }
}

#[test]
fn gap_fill_paths_carry_neutral_speed_factor() {
    for speed in [0.0, 30.0] {
        let config = baseline_config()
            .int("wall_loops", 2)
            .float("line_width", 0.4)
            .float("gap_infill_speed", speed)
            .bool("detect_thin_wall", false)
            .build();
        let module = ClassicPerimeters::from_config(&config).unwrap();
        let region = SliceRegionViewBuilder::new()
            .object_id("rib")
            .region_id(1)
            .z(0.2)
            .add_polygon(ExPolygon {
                contour: Polygon {
                    points: vec![
                        slicer_ir::Point2::from_mm(0.0, 0.0),
                        slicer_ir::Point2::from_mm(1.7, 0.0),
                        slicer_ir::Point2::from_mm(1.7, 10.0),
                        slicer_ir::Point2::from_mm(0.0, 10.0),
                    ],
                },
                holes: vec![],
            })
            .build();
        let mut output = PerimeterOutputBuilder::new();
        module
            .run_perimeters(
                0,
                &[region],
                &PaintRegionLayerView::new(0),
                &mut output,
                &config,
            )
            .unwrap();
        let gaps: Vec<_> = output
            .wall_loops()
            .iter()
            .filter(|wall| wall.loop_type == LoopType::GapFill)
            .collect();
        assert!(
            !gaps.is_empty(),
            "the narrow rib must produce live medial-axis gap fill"
        );
        for gap in gaps {
            // The host FeedrateConfig resolves gap_infill_speed; the module
            // must not scale it a second time (wayfinder ticket 134).
            assert_eq!(gap.path.speed_factor, 1.0, "gap speed={speed}");
        }
    }
}

/// Audit-gap closure: a per-region `line_width` config reaches the emitted wall
/// geometry. Two runs with different `line_width` must produce proportionally
/// different outer-wall extrusion widths. Combined with
/// `region_mapping_applies_per_tool_config_overlay_to_painted_tool` (which proves
/// `tool_config:<n>:line_width` lands in a painted tool's `RegionPlan.config`),
/// this establishes per-tool `line_width` end-to-end: config → RegionPlan →
/// perimeter geometry.
#[test]
fn per_region_line_width_sets_emitted_wall_width() {
    let outer_width_for = |lw: f64| -> f32 {
        let config = make_config(2, lw);
        let module = ClassicPerimeters::from_config(&config).unwrap();
        let regions = vec![make_region(10.0, 0.2)];
        let paint = PaintRegionLayerView::new(0);
        let mut output = PerimeterOutputBuilder::new();
        module
            .run_perimeters(0, &regions, &paint, &mut output, &config)
            .unwrap();
        let outer = output
            .wall_loops()
            .iter()
            .find(|w| w.loop_type == LoopType::Outer)
            .expect("an outer wall loop must be emitted")
            .clone();
        outer.path.points[0].width
    };

    let w_narrow = outer_width_for(0.4);
    let w_wide = outer_width_for(0.8);

    assert!(
        (w_narrow - 0.4).abs() < 1e-4,
        "outer wall extrusion width must equal the per-region line_width 0.4; got {w_narrow}"
    );
    assert!(
        (w_wide - 0.8).abs() < 1e-4,
        "outer wall extrusion width must equal the per-region line_width 0.8; got {w_wide}"
    );
    assert!(
        w_wide > w_narrow,
        "a wider per-region line_width must yield a wider emitted wall ({w_wide} > {w_narrow})"
    );
}

#[test]
fn single_square_two_walls() {
    let config = make_config(2, 0.4);
    let module = ClassicPerimeters::from_config(&config).unwrap();
    let regions = vec![make_region(10.0, 0.2)];
    let paint = PaintRegionLayerView::new(0);
    let mut output = PerimeterOutputBuilder::new();

    module
        .run_perimeters(0, &regions, &paint, &mut output, &config)
        .unwrap();

    let walls = output.wall_loops();
    assert_eq!(walls.len(), 2, "Expected 2 wall loops (outer + inner)");

    // Infill area should be non-empty and smaller than input
    let infill = output.infill_areas();
    assert!(!infill.is_empty(), "Infill areas should be computed");
}

#[test]
fn infill_boundary_inset_uses_flow_spacing_not_raw_width() {
    let line_width = 0.8_f32;
    let layer_height = 0.2_f32;
    let config = baseline_config()
        .int("wall_loops", 1)
        .float("line_width", line_width as f64)
        .float("outer_wall_line_width", line_width as f64)
        .float("inner_wall_line_width", line_width as f64)
        .float("layer_height", layer_height as f64)
        // This test asserts the infill boundary inset is exactly
        // spacing-derived; hold the overlap keys at 0.0 (the value the
        // pre-migration missing-key fallback produced) rather than the
        // manifest 15%/25% percent defaults.
        .float("infill_wall_overlap", 0.0)
        .float("top_bottom_infill_wall_overlap", 0.0)
        .build();
    let module = ClassicPerimeters::from_config(&config).unwrap();
    let regions = vec![make_region(10.0, 0.2)];
    let paint = PaintRegionLayerView::new(0);
    let mut output = PerimeterOutputBuilder::new();

    module
        .run_perimeters(0, &regions, &paint, &mut output, &config)
        .unwrap();

    let infill = output.infill_areas();
    assert_eq!(
        infill.len(),
        1,
        "the square should produce one infill polygon"
    );
    let contour = &infill[0][0].contour;
    let min_x = contour.points.iter().map(|p| p.x).min().unwrap() as f64;
    let max_x = contour.points.iter().map(|p| p.x).max().unwrap() as f64;
    let actual_side_mm = (max_x - min_x) / 10_000.0;
    let spacing = line_width_to_spacing(line_width, layer_height).unwrap() as f64;
    // Canonical `process_classic`: the single wall centerline is inset by
    // `ext_perimeter_spacing / 2` (half the flow spacing), then the overlap
    // (held at 0 here) is subtracted.
    let expected_side_mm = 10.0 - line_width as f64 - spacing;

    assert!(
        (actual_side_mm - expected_side_mm).abs() < 0.01,
        "infill boundary must use half the flow spacing {spacing}/2, not raw width {line_width}: expected side {expected_side_mm}, got {actual_side_mm}"
    );
    assert!(
        (actual_side_mm - (10.0 - 3.0 * line_width as f64)).abs() > 0.03,
        "infill boundary must not use the raw line-width inset"
    );
}

#[test]
fn outer_wall_is_index_zero() {
    let config = make_config(2, 0.4);
    let module = ClassicPerimeters::from_config(&config).unwrap();
    let regions = vec![make_region(10.0, 0.2)];
    let paint = PaintRegionLayerView::new(0);
    let mut output = PerimeterOutputBuilder::new();

    module
        .run_perimeters(0, &regions, &paint, &mut output, &config)
        .unwrap();

    let walls = output.wall_loops();
    assert!(!walls.is_empty());
    assert_eq!(walls[0].perimeter_index, 0, "Outer wall should be index 0");
    assert_eq!(
        walls[0].loop_type,
        LoopType::Outer,
        "First wall should be Outer"
    );
}

#[test]
fn inner_walls_correct_type() {
    let config = make_config(3, 0.4);
    let module = ClassicPerimeters::from_config(&config).unwrap();
    let regions = vec![make_region(10.0, 0.2)];
    let paint = PaintRegionLayerView::new(0);
    let mut output = PerimeterOutputBuilder::new();

    module
        .run_perimeters(0, &regions, &paint, &mut output, &config)
        .unwrap();

    let walls = output.wall_loops();
    assert!(walls.len() >= 3, "Expected at least 3 wall loops");

    for (i, wall) in walls.iter().enumerate().skip(1) {
        assert_eq!(
            wall.loop_type,
            LoopType::Inner,
            "Wall {} should be Inner",
            i
        );
        assert_eq!(
            wall.perimeter_index, i as u32,
            "Wall {} should have perimeter_index {}",
            i, i
        );
    }
}

#[test]
fn infill_area_computed() {
    let config = make_config(2, 0.4);
    let module = ClassicPerimeters::from_config(&config).unwrap();
    let regions = vec![make_region(10.0, 0.2)];
    let paint = PaintRegionLayerView::new(0);
    let mut output = PerimeterOutputBuilder::new();

    module
        .run_perimeters(0, &regions, &paint, &mut output, &config)
        .unwrap();

    let infill = output.infill_areas();
    assert!(!infill.is_empty(), "Infill areas should be non-empty");

    // Infill area should be smaller than original polygon
    // Original is 10x10=100mm^2, after 2 walls + half width inset, much smaller
    let infill_area: f64 = infill
        .iter()
        .flat_map(|call| call.iter())
        .map(|p| polygon_area_mm(&p.contour))
        .sum();
    assert!(
        infill_area < 100.0,
        "Infill area ({}) should be smaller than input (100mm^2)",
        infill_area
    );
    assert!(infill_area > 0.0, "Infill area should be positive");
}

#[test]
fn empty_polygon_no_output() {
    let config = make_config(2, 0.4);
    let module = ClassicPerimeters::from_config(&config).unwrap();
    let mut region = SliceRegionView::default();
    region.set_object_id("obj-1".to_string());
    region.set_region_id(1);
    region.set_polygons(Vec::new());
    region.set_infill_areas(Vec::new());
    region.set_effective_layer_height(0.2);
    region.set_z(0.2);
    region.set_has_nonplanar(false);
    let regions = vec![region];
    let paint = PaintRegionLayerView::new(0);
    let mut output = PerimeterOutputBuilder::new();

    module
        .run_perimeters(0, &regions, &paint, &mut output, &config)
        .unwrap();

    assert_eq!(
        output.wall_loops().len(),
        0,
        "No wall loops for empty input"
    );
    assert_eq!(output.infill_areas().len(), 0, "No infill for empty input");
}

#[test]
fn wall_loops_zero() {
    let config = make_config(0, 0.4);
    let module = ClassicPerimeters::from_config(&config).unwrap();
    let regions = vec![make_region(10.0, 0.2)];
    let paint = PaintRegionLayerView::new(0);
    let mut output = PerimeterOutputBuilder::new();

    module
        .run_perimeters(0, &regions, &paint, &mut output, &config)
        .unwrap();

    assert_eq!(
        output.wall_loops().len(),
        0,
        "No wall loops with wall_loops=0"
    );
    // Infill areas should be the input polygons themselves
    assert!(
        !output.infill_areas().is_empty(),
        "Infill should be input polygons"
    );
}

/// `alternate_extra_wall` adds exactly one wall on odd layers.
///
/// Canonical `process_classic` (`PerimeterGenerator.cpp`) does `loop_number++`
/// under `alternate_extra_wall && layer_id % 2 == 1 && !m_spiral_vase &&
/// sparse_infill_density > 0`; `loop_number` is 0-indexed so the wall count is
/// `loop_number + 1`. Before this fix the key was declared in the classic
/// manifest but read nowhere, so every layer emitted the base count.
#[test]
fn alternate_extra_wall_adds_one_wall_on_odd_layers() {
    let config = baseline_config()
        .int("wall_loops", 2)
        .float("line_width", 0.4)
        .bool("alternate_extra_wall", true)
        .float("sparse_infill_density", 20.0)
        .build();
    let module = ClassicPerimeters::from_config(&config).unwrap();
    let paint = PaintRegionLayerView::new(0);

    let run = |layer_index: u32| {
        let regions = vec![make_region(10.0, 0.2)];
        let mut output = PerimeterOutputBuilder::new();
        module
            .run_perimeters(layer_index, &regions, &paint, &mut output, &config)
            .unwrap();
        output.wall_loops().len()
    };

    // Layer 2 (even) is the baseline; layer 3 (odd) must carry one more loop.
    let even = run(2);
    let odd = run(3);
    assert_eq!(
        odd,
        even + 1,
        "alternate_extra_wall must add exactly one wall loop on odd layers \
         (even layer 2 emitted {even}, odd layer 3 emitted {odd})"
    );
}

/// the two safety conjuncts must actually gate the bump. They are
/// only live because `spiral_vase` / `sparse_infill_density` are declared in
/// `classic-perimeters.toml`; an undeclared key is dropped by
/// `ConfigView::from_declared` and would silently read its fallback.
#[test]
fn alternate_extra_wall_suppressed_by_spiral_vase_and_zero_density() {
    let base = |spiral: bool, density: f64| {
        baseline_config()
            .int("wall_loops", 2)
            .float("line_width", 0.4)
            .bool("alternate_extra_wall", true)
            .bool("spiral_mode", spiral)
            .float("sparse_infill_density", density)
            .build()
    };

    let run = |config: &ConfigView| {
        let module = ClassicPerimeters::from_config(config).unwrap();
        let regions = vec![make_region(10.0, 0.2)];
        let paint = PaintRegionLayerView::new(0);
        let mut output = PerimeterOutputBuilder::new();
        module
            .run_perimeters(3, &regions, &paint, &mut output, config)
            .unwrap();
        output.wall_loops().len()
    };

    let enabled = run(&base(false, 20.0));
    assert_eq!(
        run(&base(true, 20.0)),
        enabled - 1,
        "spiral_vase must suppress the alternate_extra_wall bump"
    );
    assert_eq!(
        run(&base(false, 0.0)),
        enabled - 1,
        "sparse_infill_density == 0 must suppress the alternate_extra_wall bump"
    );
}

#[test]
fn seam_candidates_generated() {
    let config = make_config(2, 0.4);
    let module = ClassicPerimeters::from_config(&config).unwrap();
    let regions = vec![make_region(10.0, 0.2)];
    let paint = PaintRegionLayerView::new(0);
    let mut output = PerimeterOutputBuilder::new();

    module
        .run_perimeters(0, &regions, &paint, &mut output, &config)
        .unwrap();

    let seams = output.seam_candidates();
    assert!(
        !seams.is_empty(),
        "Seam candidates should be generated from outer wall corners"
    );
    // All seam candidates should have positive scores and correct Z
    for (pos, score) in seams {
        assert!(*score > 0.0, "Seam score should be positive, got {}", score);
        assert!((pos.z - 0.2).abs() < 0.01, "Seam Z should match layer Z");
    }
}

#[test]
fn speed_factor_is_neutral_at_configured_speeds() {
    let config = make_speed_config(2, 0.4, 30.0, 60.0);
    let module = ClassicPerimeters::from_config(&config).unwrap();
    let regions = vec![make_region(10.0, 0.2)];
    let paint = PaintRegionLayerView::new(0);
    let mut output = PerimeterOutputBuilder::new();

    module
        .run_perimeters(0, &regions, &paint, &mut output, &config)
        .unwrap();

    let walls = output.wall_loops();
    assert!(walls.len() >= 2);

    // Wall and gap speeds feed FeedrateConfig directly; the module must not
    // divide them by a private base a second time (wayfinder ticket 134).
    let outer = &walls[0];
    assert_eq!(outer.path.role, ExtrusionRole::OuterWall);
    assert_eq!(
        outer.path.speed_factor, 1.0,
        "Outer speed_factor must stay neutral at a configured 30 mm/s"
    );

    let inner = &walls[1];
    assert_eq!(inner.path.role, ExtrusionRole::InnerWall);
    assert_eq!(
        inner.path.speed_factor, 1.0,
        "Inner speed_factor must stay neutral at a configured 60 mm/s"
    );

    // Verify boundary types
    assert_eq!(outer.boundary_type, WallBoundaryType::ExteriorSurface);
    assert_eq!(inner.boundary_type, WallBoundaryType::Interior);
}

fn make_overlap_config(infill_overlap: f64, top_bottom_overlap: f64) -> ConfigView {
    baseline_config()
        .int("wall_loops", 1)
        .float("line_width", 0.4)
        .float("outer_wall_line_width", 0.4)
        .float("inner_wall_line_width", 0.4)
        .float("layer_height", 0.2)
        .float("infill_wall_overlap", infill_overlap)
        .float("top_bottom_infill_wall_overlap", top_bottom_overlap)
        .build()
}

fn make_top_shell_region(side_mm: f32, z: f32, top_shell_index: Option<u8>) -> SliceRegionView {
    let mut region = make_region(side_mm, z);
    region.set_top_shell_index(top_shell_index);
    region
}

fn infill_area_mm2(output: &PerimeterOutputBuilder) -> f64 {
    output
        .infill_areas()
        .iter()
        .flat_map(|call| call.iter())
        .map(|polygon| polygon_area_mm(&polygon.contour))
        .sum()
}

#[test]
fn overlap_schema_declares_context_specific_percent_keys() {
    let manifest = include_str!("../classic-perimeters.toml");
    assert!(manifest.contains(
        "[config.schema.infill_wall_overlap]\ntype       = \"percent\"\ndefault    = \"15%\"\nratio_over = \"inner_wall_line_width\""
    ));
    assert!(manifest.contains(
        "[config.schema.top_bottom_infill_wall_overlap]\ntype       = \"percent\"\ndefault    = \"25%\"\nratio_over = \"inner_wall_line_width\""
    ));
}

#[test]
fn overlap_uses_top_bottom_key_on_layer_zero() {
    let config = make_overlap_config(0.0, 0.1);
    let module = ClassicPerimeters::from_config(&config).unwrap();
    let regions = vec![make_region(10.0, 0.2)];
    let paint = PaintRegionLayerView::new(0);

    let mut layer_zero = PerimeterOutputBuilder::new();
    module
        .run_perimeters(0, &regions, &paint, &mut layer_zero, &config)
        .unwrap();
    let mut regular_layer = PerimeterOutputBuilder::new();
    module
        .run_perimeters(1, &regions, &paint, &mut regular_layer, &config)
        .unwrap();

    assert!(
        infill_area_mm2(&layer_zero) > infill_area_mm2(&regular_layer),
        "layer zero must use top_bottom_infill_wall_overlap"
    );
}

#[test]
fn overlap_uses_top_bottom_key_for_topmost_top_shell() {
    let config = make_overlap_config(0.0, 0.1);
    let module = ClassicPerimeters::from_config(&config).unwrap();
    let paint = PaintRegionLayerView::new(0);
    let topmost = vec![make_top_shell_region(10.0, 0.4, Some(0))];
    let non_topmost = vec![make_top_shell_region(10.0, 0.4, Some(1))];

    let mut topmost_output = PerimeterOutputBuilder::new();
    module
        .run_perimeters(1, &topmost, &paint, &mut topmost_output, &config)
        .unwrap();
    let mut non_topmost_output = PerimeterOutputBuilder::new();
    module
        .run_perimeters(1, &non_topmost, &paint, &mut non_topmost_output, &config)
        .unwrap();

    assert!(
        infill_area_mm2(&topmost_output) > infill_area_mm2(&non_topmost_output),
        "top_shell_index == Some(0) must use top_bottom_infill_wall_overlap"
    );
}

#[test]
fn only_one_wall_top_topmost_is_unconditional() {
    let config = baseline_config()
        .int("wall_loops", 2)
        .float("line_width", 0.4)
        .float("outer_wall_line_width", 0.4)
        .float("inner_wall_line_width", 0.4)
        .float("layer_height", 0.2)
        .bool("only_one_wall_top", true)
        .float("min_width_top_surface", 5.0)
        .build();
    let module = ClassicPerimeters::from_config(&config).unwrap();
    let regions = vec![make_top_shell_region(1.0, 0.4, Some(0))];
    let paint = PaintRegionLayerView::new(0);
    let mut output = PerimeterOutputBuilder::new();

    module
        .run_perimeters(1, &regions, &paint, &mut output, &config)
        .unwrap();

    assert_eq!(
        output.wall_loops().len(),
        1,
        "topmost top sub-area must force exactly one wall despite min_width_top_surface"
    );
}

#[test]
fn only_one_wall_top_non_topmost_uses_min_width_top_surface() {
    let make_config_with_threshold = |threshold| {
        baseline_config()
            .int("wall_loops", 2)
            .float("line_width", 0.4)
            .float("outer_wall_line_width", 0.4)
            .float("inner_wall_line_width", 0.4)
            .float("layer_height", 0.2)
            .bool("only_one_wall_top", true)
            .float("min_width_top_surface", threshold)
            .build()
    };
    let mut region = make_top_shell_region(10.0, 0.4, Some(1));
    region.set_top_solid_fill(vec![make_square(4.0)]);
    let regions = vec![region];
    let paint = PaintRegionLayerView::new(0);

    let low_threshold = make_config_with_threshold(0.0);
    let low_module = ClassicPerimeters::from_config(&low_threshold).unwrap();
    let mut low_output = PerimeterOutputBuilder::new();
    low_module
        .run_perimeters(1, &regions, &paint, &mut low_output, &low_threshold)
        .unwrap();

    let high_threshold = make_config_with_threshold(5.0);
    let high_module = ClassicPerimeters::from_config(&high_threshold).unwrap();
    let mut high_output = PerimeterOutputBuilder::new();
    high_module
        .run_perimeters(1, &regions, &paint, &mut high_output, &high_threshold)
        .unwrap();

    let low_wall_loops = low_output.wall_loops().len();
    let high_wall_loops = high_output.wall_loops().len();
    assert!(
        high_wall_loops > low_wall_loops,
        "a non-topmost top sub-area below min_width_top_surface must keep full walls: \
         low={low_wall_loops}, high={high_wall_loops}"
    );
}

/// Helper: compute signed area of a polygon in mm^2 from scaled i64 coords.
fn polygon_area_mm(poly: &Polygon) -> f64 {
    let pts = &poly.points;
    let n = pts.len();
    if n < 3 {
        return 0.0;
    }
    let mut area: f64 = 0.0;
    for i in 0..n {
        let j = (i + 1) % n;
        area += (pts[i].x as f64) * (pts[j].y as f64);
        area -= (pts[j].x as f64) * (pts[i].y as f64);
    }
    // Convert from scaled units^2 to mm^2
    (area.abs() / 2.0) / (10_000.0 * 10_000.0)
}

/// Ticket 19: `classify_narrow_island` must classify both polarities through
/// the live `run_perimeters` path.
///
/// The classification is consumed as a wall-width swap: a narrow island gets
/// `smaller_perimeter_line_width`, everything else the configured
/// `outer_wall_line_width`. The candidate replaced the two-pass opening with
/// the single-erosion emptiness predicate; an inverted predicate, a forgotten
/// `/ 2`, or a wrong threshold would flip this observable.
///
/// Wide-island control keeps the test from passing on a predicate that is
/// simply always true (or always false): the two arms demand opposite verdicts
/// from the same code path.
#[test]
fn narrow_island_classification_selects_outer_wall_width_in_both_polarities() {
    let outer_width_for = |width_mm: f32, height_mm: f32| -> f32 {
        // threshold 0.8 mm -> opening distance 0.4 mm, so 1.6 mm is wide and
        // 0.3 mm is narrow (and >= the 10 mm min-length filter is waived by
        // setting it to 0 — this test isolates the width predicate).
        let config = baseline_config()
            .int("wall_loops", 1)
            .float("line_width", 0.4)
            .float("outer_wall_line_width", 0.4)
            .float("inner_wall_line_width", 0.4)
            .float("smaller_perimeter_line_width", 0.25)
            .float("small_perimeter_threshold", 0.8)
            .float("narrow_loop_length_threshold_mm", 0.0)
            .build();
        let module = ClassicPerimeters::from_config(&config).unwrap();
        let region = SliceRegionViewBuilder::new()
            .object_id("obj-1")
            .region_id(1)
            .z(0.2)
            .add_polygon(ExPolygon {
                contour: Polygon {
                    points: vec![
                        slicer_ir::Point2::from_mm(0.0, 0.0),
                        slicer_ir::Point2::from_mm(width_mm, 0.0),
                        slicer_ir::Point2::from_mm(width_mm, height_mm),
                        slicer_ir::Point2::from_mm(0.0, height_mm),
                    ],
                },
                holes: vec![],
            })
            .build();
        let mut output = PerimeterOutputBuilder::new();
        module
            .run_perimeters(
                0,
                &[region],
                &PaintRegionLayerView::new(0),
                &mut output,
                &config,
            )
            .unwrap();
        output
            .wall_loops()
            .iter()
            .find(|w| w.loop_type == LoopType::Outer)
            .expect("an outer wall loop must be emitted")
            .path
            .points[0]
            .width
    };

    let narrow = outer_width_for(0.3, 20.0);
    let wide = outer_width_for(4.0, 20.0);
    assert!(
        (narrow - 0.25).abs() < 1e-4,
        "a rib narrower than smaller_perimeter_threshold_mm must take the smaller \
         outer width 0.25; got {narrow}"
    );
    assert!(
        (wide - 0.4).abs() < 1e-4,
        "a wide island must keep the configured outer width 0.4; got {wide}"
    );
}
