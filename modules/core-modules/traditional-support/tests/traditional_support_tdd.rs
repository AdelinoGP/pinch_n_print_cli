//! TDD tests for the traditional-support module.

use std::sync::Arc;

use slicer_ir::{
    ConfigValue, ConfigView, ExtrusionRole, SupportPlanIR, SupportPlanRole, SupportPlanRoleRegion,
};
use slicer_sdk::builders::SupportOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;

use traditional_support::TraditionalSupport;

fn make_config(
    enabled: bool,
    base_spacing: f64,
    angle: f64,
    speed: f64,
    line_width: f64,
) -> ConfigView {
    // `support_interface_flow` is declared `percent`; `ConfigViewBuilder` has
    // no percent constructor, so the fixture is built from typed pairs.
    config_with(&[
        ("enable_support", ConfigValue::Bool(enabled)),
        // Required reads (`nozzle_diameter` in `from_config`; `layer_height`
        // in `run_support` when the region carries no effective layer height)
        // at their manifest defaults.
        ("nozzle_diameter", ConfigValue::Float(0.4)),
        ("layer_height", ConfigValue::Float(0.2)),
        (
            "support_base_pattern_spacing",
            ConfigValue::Float(base_spacing),
        ),
        ("support_angle", ConfigValue::Float(angle)),
        ("support_speed", ConfigValue::Float(speed)),
        ("line_width", ConfigValue::Float(line_width)),
        // `percent`-declared: the magnitude is consumed directly.
        ("support_interface_flow", ConfigValue::Percent(100.0)),
        ("support_interface_spacing", ConfigValue::Float(0.4)),
        ("support_bottom_interface_spacing", ConfigValue::Float(0.4)),
        ("support_style", ConfigValue::String("default".to_string())),
    ])
}

fn make_square_region(size_mm: f32, z: f32) -> SliceRegionView {
    SliceRegionViewBuilder::new()
        .object_id("obj1")
        .region_id(1)
        .z(z)
        .add_polygon(square_polygon(0.0, 0.0, size_mm))
        .build()
}

fn paint_with_plan(family_id: &str) -> PaintRegionLayerView {
    paint_with_plan_at(family_id, 0)
}

fn paint_with_plan_at(family_id: &str, layer_index: u32) -> PaintRegionLayerView {
    // exhaustive: support-plan identity fixture; SupportPlanEntry has no Default impl and FRU would let a new plan field default silently
    let entry = slicer_ir::SupportPlanEntry {
        global_layer_index: layer_index as i32,
        object_id: "obj1".into(),
        region_id: 1,
        family_id: family_id.into(),
        roles: vec![SupportPlanRoleRegion {
            role: SupportPlanRole::SupportBody,
            regions: vec![square_polygon(0.0, 0.0, 10.0)],
        }],
        demand_ids: vec!["test-demand".into()],
        body_ids: vec!["test-body".into()],
        anchor_layer_index: layer_index,
        // Packet 239c: anchor_z is the declared print plane; this fixture
        // renders on-grid at the region's own 0.3 mm plane (3000 units).
        // The old 0 silently routed the entry into the anchored branch.
        anchor_z: 3_000,
        skeleton: None,
        capabilities: vec![],
        provenance: vec!["test".into()],
        decline_reason: None,
        // Chainless source: `make_square_region` sets no variant chain and
        // `support_plan_entries_for` matches the chain exactly, so empty is
        // the exact identity rather than a wildcard.
        variant_chain: Vec::new(),
    };
    PaintRegionLayerView::new(layer_index).with_support_plan(Arc::new(SupportPlanIR {
        entries: vec![entry],
        ..Default::default()
    }))
}

/// Packet 239c variant: pins the declared print plane so the entry stays
/// on-grid with whatever region Z the test renders at.
fn paint_with_plan_at_anchor_z(
    family_id: &str,
    layer_index: u32,
    anchor_z_mm: f32,
) -> PaintRegionLayerView {
    // exhaustive: support-plan identity fixture; SupportPlanEntry has no Default impl and FRU would let a new plan field default silently
    let entry = slicer_ir::SupportPlanEntry {
        global_layer_index: layer_index as i32,
        object_id: "obj1".into(),
        region_id: 1,
        family_id: family_id.into(),
        roles: vec![SupportPlanRoleRegion {
            role: SupportPlanRole::SupportBody,
            regions: vec![square_polygon(0.0, 0.0, 10.0)],
        }],
        demand_ids: vec!["test-demand".into()],
        body_ids: vec!["test-body".into()],
        anchor_layer_index: layer_index,
        anchor_z: slicer_ir::mm_to_units(anchor_z_mm),
        skeleton: None,
        capabilities: vec![],
        provenance: vec!["test".into()],
        decline_reason: None,
        // Chainless source, as in `paint_with_plan_at`; the anchored variant
        // adds only the declared print plane, never a paint chain.
        variant_chain: Vec::new(),
    };
    PaintRegionLayerView::new(layer_index).with_support_plan(Arc::new(SupportPlanIR {
        entries: vec![entry],
        ..Default::default()
    }))
}

fn paint_with_interface_plan() -> PaintRegionLayerView {
    // exhaustive: interface-rendering fixture; SupportPlanEntry has no Default impl
    let entry = slicer_ir::SupportPlanEntry {
        global_layer_index: 0,
        object_id: "obj1".into(),
        region_id: 1,
        family_id: "traditional".into(),
        roles: vec![SupportPlanRoleRegion {
            role: SupportPlanRole::TopInterface,
            regions: vec![square_polygon(0.0, 0.0, 10.0)],
        }],
        demand_ids: vec!["test-demand".into()],
        body_ids: vec!["test-body".into()],
        anchor_layer_index: 0,
        // Packet 239c: anchor_z is the declared print plane; this fixture
        // renders on-grid at the region's own 0.3 mm plane (3000 units).
        // The old 0 silently routed the entry into the anchored branch.
        anchor_z: 3_000,
        skeleton: None,
        capabilities: vec![],
        provenance: vec!["test".into()],
        decline_reason: None,
        // Chainless source, as in `paint_with_plan_at`; the interface fixture
        // differs only in the planned role.
        variant_chain: Vec::new(),
    };
    PaintRegionLayerView::new(0).with_support_plan(Arc::new(SupportPlanIR {
        entries: vec![entry],
        ..Default::default()
    }))
}

fn interface_paths(flow: f64) -> Vec<(slicer_ir::ExtrusionPath3D, bool)> {
    let config = config_with(&[
        ("enable_support", ConfigValue::Bool(true)),
        // Required reads at manifest defaults (see `make_config`).
        ("nozzle_diameter", ConfigValue::Float(0.4)),
        ("layer_height", ConfigValue::Float(0.2)),
        ("support_base_pattern_spacing", ConfigValue::Float(2.5)),
        ("support_angle", ConfigValue::Float(0.0)),
        ("support_speed", ConfigValue::Float(50.0)),
        ("line_width", ConfigValue::Float(0.4)),
        // `percent`-declared: the magnitude is consumed directly.
        ("support_interface_flow", ConfigValue::Percent(flow)),
        ("support_interface_spacing", ConfigValue::Float(0.4)),
        ("support_bottom_interface_spacing", ConfigValue::Float(0.4)),
        ("support_style", ConfigValue::String("default".to_string())),
    ]);
    let module = TraditionalSupport::from_config(&config).unwrap();
    let region = make_square_region(10.0, 0.3);
    let paint = paint_with_interface_plan();
    let mut output = SupportOutputBuilder::new();
    module
        .run_support(
            0,
            &[region],
            &paint,
            &mut output,
            &mut slicer_sdk::LayerCollectionBuilder::new(),
            &config,
        )
        .unwrap();
    output.interface_paths().to_vec()
}

/// Test 1: enable_support=false produces no output.
#[test]
fn support_disabled_no_output() {
    let config = make_config(false, 2.5, 0.0, 50.0, 0.4);
    let module = TraditionalSupport::from_config(&config).unwrap();

    let region = make_square_region(10.0, 0.3);
    let paint = paint_with_plan("traditional");
    let mut output = SupportOutputBuilder::new();

    module
        .run_support(
            0,
            &[region],
            &paint,
            &mut output,
            &mut slicer_sdk::LayerCollectionBuilder::new(),
            &config,
        )
        .unwrap();

    assert_eq!(
        output.support_paths().len(),
        0,
        "disabled support should produce no paths"
    );
}

/// Test 2: Enabled support with a 10mm square region produces paths.
#[test]
fn single_region_generates_support() {
    let config = make_config(true, 2.5, 0.0, 50.0, 0.4);
    let module = TraditionalSupport::from_config(&config).unwrap();

    let region = make_square_region(10.0, 0.3);
    let paint = paint_with_plan("traditional");
    let mut output = SupportOutputBuilder::new();

    module
        .run_support(
            0,
            &[region],
            &paint,
            &mut output,
            &mut slicer_sdk::LayerCollectionBuilder::new(),
            &config,
        )
        .unwrap();

    let paths = output.support_paths();
    // spacing=2mm over 10mm range -> expect ~4 lines
    assert!(
        paths.len() >= 3 && paths.len() <= 5,
        "expected 3-5 support lines, got {}",
        paths.len()
    );
}

/// Test 3: All output paths have role SupportMaterial.
#[test]
fn extrusion_role_is_support_material() {
    let config = make_config(true, 2.5, 0.0, 50.0, 0.4);
    let module = TraditionalSupport::from_config(&config).unwrap();

    let region = make_square_region(10.0, 0.3);
    let paint = paint_with_plan("traditional");
    let mut output = SupportOutputBuilder::new();

    module
        .run_support(
            0,
            &[region],
            &paint,
            &mut output,
            &mut slicer_sdk::LayerCollectionBuilder::new(),
            &config,
        )
        .unwrap();

    assert!(!output.support_paths().is_empty());
    for path in output.support_paths() {
        assert_eq!(
            path.role,
            ExtrusionRole::SupportMaterial,
            "all support paths must be SupportMaterial"
        );
    }
}

/// Test 4: support paths carry the neutral factor; the host emitter owns the
/// absolute speed (wayfinder ticket 168, the ticket-134 contract).
#[test]
fn speed_factor_is_neutral_for_host_owned_speed() {
    let config = make_config(true, 2.5, 0.0, 80.0, 0.4);
    let module = TraditionalSupport::from_config(&config).unwrap();

    let region = make_square_region(10.0, 0.3);
    let paint = paint_with_plan("traditional");
    let mut output = SupportOutputBuilder::new();

    module
        .run_support(
            0,
            &[region],
            &paint,
            &mut output,
            &mut slicer_sdk::LayerCollectionBuilder::new(),
            &config,
        )
        .unwrap();

    assert!(!output.support_paths().is_empty());
    for path in output.support_paths() {
        assert!(
            (path.speed_factor - 1.0).abs() < 0.001,
            "support paths must carry the neutral factor, got {} at support_speed=80",
            path.speed_factor
        );
    }
}

/// Test 5: Smaller base spacing produces more lines.
#[test]
fn base_spacing_affects_line_count() {
    let config_low = make_config(true, 5.0, 0.0, 50.0, 0.4);
    let config_high = make_config(true, 2.5, 0.0, 50.0, 0.4);

    let module_low = TraditionalSupport::from_config(&config_low).unwrap();
    let module_high = TraditionalSupport::from_config(&config_high).unwrap();

    let region_low = make_square_region(10.0, 0.3);
    let region_high = make_square_region(10.0, 0.3);

    let paint = paint_with_plan("traditional");
    let mut output_low = SupportOutputBuilder::new();
    let mut output_high = SupportOutputBuilder::new();

    module_low
        .run_support(
            0,
            &[region_low],
            &paint,
            &mut output_low,
            &mut slicer_sdk::LayerCollectionBuilder::new(),
            &config_low,
        )
        .unwrap();
    module_high
        .run_support(
            0,
            &[region_high],
            &paint,
            &mut output_high,
            &mut slicer_sdk::LayerCollectionBuilder::new(),
            &config_high,
        )
        .unwrap();

    let count_low = output_low.support_paths().len();
    let count_high = output_high.support_paths().len();

    assert!(
        count_high > count_low,
        "smaller base spacing should produce more lines: low={}, high={}",
        count_low,
        count_high
    );
}

/// Test 6: Alternating angle — layer 0 vs layer 1 rotated by 90 degrees.
#[test]
fn alternating_angle() {
    let config = make_config(true, 2.5, 0.0, 50.0, 0.4);
    let module = TraditionalSupport::from_config(&config).unwrap();

    let region0 = make_square_region(10.0, 0.3);
    let region1 = make_square_region(10.0, 0.5);

    let paint = paint_with_plan("traditional");
    // Packet 239c: the layer-1 fixture must declare an anchor_z on-grid with
    // its own region (0.5 mm = 5000 units), or the entry routes to the
    // anchored branch and this test observes no paths.
    let paint1 = paint_with_plan_at_anchor_z("traditional", 1, 0.5);
    let mut output0 = SupportOutputBuilder::new();
    let mut output1 = SupportOutputBuilder::new();

    module
        .run_support(
            0,
            &[region0],
            &paint,
            &mut output0,
            &mut slicer_sdk::LayerCollectionBuilder::new(),
            &config,
        )
        .unwrap();
    module
        .run_support(
            1,
            &[region1],
            &paint1,
            &mut output1,
            &mut slicer_sdk::LayerCollectionBuilder::new(),
            &config,
        )
        .unwrap();

    let paths0 = output0.support_paths();
    let paths1 = output1.support_paths();

    assert!(!paths0.is_empty(), "layer 0 should have lines");
    assert!(!paths1.is_empty(), "layer 1 should have lines");

    // Layer 0 (angle=0): horizontal lines (dy ~ 0)
    let avg_dy_0: f32 = paths0
        .iter()
        .map(|p| (p.points[0].y - p.points[1].y).abs())
        .sum::<f32>()
        / paths0.len() as f32;

    // Layer 1 (angle=90): vertical lines (dx ~ 0)
    let avg_dx_1: f32 = paths1
        .iter()
        .map(|p| (p.points[0].x - p.points[1].x).abs())
        .sum::<f32>()
        / paths1.len() as f32;

    assert!(
        avg_dy_0 < 0.01,
        "layer 0 lines should be horizontal, avg dy={}",
        avg_dy_0
    );
    assert!(
        avg_dx_1 < 0.01,
        "layer 1 lines should be vertical, avg dx={}",
        avg_dx_1
    );
}

/// Test 7: Empty regions produce no output.
#[test]
fn empty_regions_no_output() {
    let config = make_config(true, 2.5, 0.0, 50.0, 0.4);
    let module = TraditionalSupport::from_config(&config).unwrap();

    // Region with empty polygons
    let mut region = SliceRegionView::default();
    region.set_object_id("obj1".to_string());
    region.set_region_id(1);
    region.set_polygons(vec![]);
    // empty polygons

    region.set_infill_areas(vec![]);
    region.set_effective_layer_height(0.2);
    region.set_z(0.3);
    region.set_has_nonplanar(false);

    let paint = PaintRegionLayerView::new(0);
    let mut output = SupportOutputBuilder::new();

    module
        .run_support(
            0,
            &[region],
            &paint,
            &mut output,
            &mut slicer_sdk::LayerCollectionBuilder::new(),
            &config,
        )
        .unwrap();

    assert_eq!(
        output.support_paths().len(),
        0,
        "empty regions should produce no paths"
    );
}

/// Test 8: Disabled support produces no output.
#[test]
fn disabled_support_no_output() {
    let config = make_config(false, 2.5, 0.0, 50.0, 0.4);
    let module = TraditionalSupport::from_config(&config).unwrap();

    let region = make_square_region(10.0, 0.3);
    let paint = paint_with_plan_at("traditional", 1);
    let mut output = SupportOutputBuilder::new();

    module
        .run_support(
            0,
            &[region],
            &paint,
            &mut output,
            &mut slicer_sdk::LayerCollectionBuilder::new(),
            &config,
        )
        .unwrap();

    assert_eq!(
        output.support_paths().len(),
        0,
        "disabled support should produce no paths"
    );
}

#[test]
fn opposite_family_plan_is_rejected() {
    let config = make_config(true, 2.5, 0.0, 50.0, 0.4);
    let module = TraditionalSupport::from_config(&config).unwrap();
    let region = make_square_region(10.0, 0.3);
    let paint = paint_with_plan("tree");
    let mut output = SupportOutputBuilder::new();

    let result = module.run_support(
        0,
        &[region],
        &paint,
        &mut output,
        &mut slicer_sdk::LayerCollectionBuilder::new(),
        &config,
    );

    assert!(result.is_err(), "non-traditional family must be rejected");
    assert!(output.support_paths().is_empty());
    assert!(output.interface_paths().is_empty());
}

#[test]
fn interface_pitch_derives_from_interface_flow_over_line_width() {
    let baseline = interface_paths(100.0);
    let doubled = interface_paths(200.0);
    let fallback_zero = interface_paths(0.0);
    let fallback_negative = interface_paths(-25.0);

    assert!(!baseline.is_empty());
    assert_eq!(baseline[0].0.points[0].width, 0.4);
    assert_eq!(doubled[0].0.points[0].width, 0.8);
    assert!(doubled.len() < baseline.len());
    assert_eq!(fallback_zero.len(), baseline.len());
    assert_eq!(fallback_negative.len(), baseline.len());
}

/// P29 (ticket 36): a non-default `support_line_width` changes the extruded
/// width (rule 6b behaviour-change evidence).
#[test]
fn support_line_width_non_default_drives_extruded_width() {
    fn paths_with_width(flow: f64, support_width: f64) -> Vec<(slicer_ir::ExtrusionPath3D, bool)> {
        let config = ConfigView::from_map(std::collections::HashMap::from([
            ("enable_support".to_string(), ConfigValue::Bool(true)),
            // Required reads (fail-closed manifest declarations).
            ("nozzle_diameter".to_string(), ConfigValue::Float(0.4)),
            ("layer_height".to_string(), ConfigValue::Float(0.2)),
            ("support_angle".to_string(), ConfigValue::Float(60.0)),
            (
                "support_base_pattern_spacing".to_string(),
                ConfigValue::Float(2.5),
            ),
            ("support_speed".to_string(), ConfigValue::Float(50.0)),
            ("line_width".to_string(), ConfigValue::Float(0.4)),
            (
                "support_line_width".to_string(),
                ConfigValue::Float(support_width),
            ),
            // `support_interface_flow` is declared `percent`.
            (
                "support_interface_flow".to_string(),
                ConfigValue::Percent(flow),
            ),
            (
                "support_interface_spacing".to_string(),
                ConfigValue::Float(0.4),
            ),
            (
                "support_bottom_interface_spacing".to_string(),
                ConfigValue::Float(0.4),
            ),
            (
                "support_style".to_string(),
                ConfigValue::String("default".to_string()),
            ),
        ]));
        let module = TraditionalSupport::from_config(&config).unwrap();
        let region = make_square_region(10.0, 0.3);
        let paint = paint_with_interface_plan();
        let mut output = SupportOutputBuilder::new();
        module
            .run_support(
                0,
                &[region],
                &paint,
                &mut output,
                &mut slicer_sdk::LayerCollectionBuilder::new(),
                &config,
            )
            .unwrap();
        output.interface_paths().to_vec()
    }

    let baseline = paths_with_width(100.0, 0.4);
    let wide = paths_with_width(100.0, 0.8);
    assert!(!baseline.is_empty() && !wide.is_empty());
    for (path, _) in &baseline {
        for point in &path.points {
            assert_eq!(point.width, 0.4);
        }
    }
    for (path, _) in &wide {
        for point in &path.points {
            assert_eq!(point.width, 0.8);
        }
    }
}

#[test]
fn nonpositive_interface_flow_falls_back_to_default_module_boundary() {
    let baseline = interface_paths(100.0);
    for flow in [0.0, -5.0] {
        let fallback = interface_paths(flow);
        assert_eq!(fallback.len(), baseline.len());
        for ((actual, _), (expected, _)) in fallback.iter().zip(&baseline) {
            assert_eq!(actual.points.len(), expected.points.len());
            for (point, default_point) in actual.points.iter().zip(&expected.points) {
                assert!(point.width > 0.0, "fallback must not emit zero-width paths");
                assert!(point.x.is_finite() && point.y.is_finite());
                assert_eq!(point.x, default_point.x);
                assert_eq!(point.y, default_point.y);
                assert_eq!(point.width, default_point.width);
            }
        }
    }
}

#[test]
fn zero_base_and_interface_spacing_clamp_to_solid_pitch() {
    let config = config_with(&[
        ("enable_support", ConfigValue::Bool(true)),
        // Required reads at manifest defaults (see `make_config`).
        ("nozzle_diameter", ConfigValue::Float(0.4)),
        ("layer_height", ConfigValue::Float(0.2)),
        ("support_base_pattern_spacing", ConfigValue::Float(0.0)),
        ("support_angle", ConfigValue::Float(0.0)),
        ("support_interface_spacing", ConfigValue::Float(0.0)),
        ("support_bottom_interface_spacing", ConfigValue::Float(0.0)),
        ("support_speed", ConfigValue::Float(50.0)),
        ("line_width", ConfigValue::Float(0.4)),
        // `percent`-declared: the magnitude is consumed directly.
        ("support_interface_flow", ConfigValue::Percent(100.0)),
        ("support_style", ConfigValue::String("default".to_string())),
    ]);
    let module = TraditionalSupport::from_config(&config).unwrap();
    let region = make_square_region(10.0, 0.3);
    let paint = paint_with_plan("traditional");
    let mut output = SupportOutputBuilder::new();
    module
        .run_support(
            0,
            &[region],
            &paint,
            &mut output,
            &mut slicer_sdk::LayerCollectionBuilder::new(),
            &config,
        )
        .unwrap();
    let fill_paths: Vec<_> = output
        .support_paths()
        .iter()
        .filter(|path| path.points.len() == 2)
        .collect();
    assert!(
        fill_paths.len() >= 10,
        "zero base spacing must clamp to solid fill, got {} lines",
        fill_paths.len()
    );
    assert!(fill_paths
        .iter()
        .all(|path| path.points.iter().all(|point| point.width == 0.4)));
}

/// Wayfinder ticket 168: a configured support speed reaches the emitter
/// exactly once. The renderer contributes the neutral factor, and the host
/// selects `support_speed` / `support_interface_speed` as the per-role base.
/// Before the fix, `support_speed = 25` emitted F750 (12.5 mm/s) because the
/// module divided by its private 50 mm/s base on top of the host base.
#[test]
fn configured_support_speeds_emit_exact_feedrates() {
    use slicer_gcode::{DefaultGCodeEmitter, GCodeEmitter};
    use slicer_ir::{FeedrateConfig, GCodeCommand, LayerCollectionIR, PrintEntity, ResolvedConfig};
    use slicer_sdk::test_support::fixtures::print_entity_base;

    fn feeds_for(
        paths: &[slicer_ir::ExtrusionPath3D],
        feedrate: FeedrateConfig,
        role: ExtrusionRole,
    ) -> Vec<f32> {
        let layer = LayerCollectionIR {
            z: 0.3,
            ordered_entities: paths
                .iter()
                .enumerate()
                .map(|(index, path)| PrintEntity {
                    entity_id: index as u64,
                    path: path.clone(),
                    ..print_entity_base(path.role.clone())
                })
                .collect(),
            ..Default::default()
        };
        let emitter = DefaultGCodeEmitter::new_with_config("1.0".into(), feedrate)
            .with_resolved_config(ResolvedConfig::default());
        let gcode = emitter.emit_gcode(&[layer]).expect("emit support gcode");
        gcode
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
            .collect()
    }

    // Body role: the host base is `support_speed`.
    let body_config = make_config(true, 2.5, 0.0, 25.0, 0.4);
    let body_module = TraditionalSupport::from_config(&body_config).unwrap();
    let mut body_output = SupportOutputBuilder::new();
    body_module
        .run_support(
            0,
            &[make_square_region(10.0, 0.3)],
            &paint_with_plan("traditional"),
            &mut body_output,
            &mut slicer_sdk::LayerCollectionBuilder::new(),
            &body_config,
        )
        .unwrap();
    let body_paths = body_output.support_paths().to_vec();
    assert!(
        body_paths.iter().all(|path| path.speed_factor == 1.0),
        "support paths must carry the neutral factor"
    );
    let body_feeds = feeds_for(
        &body_paths,
        FeedrateConfig {
            support_speed: 25.0,
            ..Default::default()
        },
        ExtrusionRole::SupportMaterial,
    );
    assert!(
        !body_feeds.is_empty(),
        "the body plan must emit SupportMaterial moves"
    );
    assert!(
        body_feeds.iter().all(|feed| *feed == 1500.0),
        "support_speed=25 must emit F1500, got {body_feeds:?}"
    );

    // Interface role: the host base is `support_interface_speed`, a different
    // key from the body speed, so one shared module factor cannot be right.
    let interface_config = make_config(true, 2.5, 0.0, 25.0, 0.4);
    let interface_module = TraditionalSupport::from_config(&interface_config).unwrap();
    let mut interface_output = SupportOutputBuilder::new();
    interface_module
        .run_support(
            0,
            &[make_square_region(10.0, 0.3)],
            &paint_with_interface_plan(),
            &mut interface_output,
            &mut slicer_sdk::LayerCollectionBuilder::new(),
            &interface_config,
        )
        .unwrap();
    let interface_paths: Vec<_> = interface_output
        .interface_paths()
        .iter()
        .map(|(path, _)| path.clone())
        .collect();
    assert!(
        interface_paths.iter().all(|path| path.speed_factor == 1.0),
        "interface paths must carry the neutral factor"
    );
    let interface_feeds = feeds_for(
        &interface_paths,
        FeedrateConfig {
            support_interface_speed: 40.0,
            ..Default::default()
        },
        ExtrusionRole::SupportInterface,
    );
    assert!(
        !interface_feeds.is_empty(),
        "the interface plan must emit SupportInterface moves"
    );
    assert!(
        interface_feeds.iter().all(|feed| *feed == 2400.0),
        "support_interface_speed=40 must emit F2400, got {interface_feeds:?}"
    );
}
