//! TDD tests for the traditional-support module.
//!
//! SupportBody emission moved to the `traditional-support-body` /
//! `traditional-support-body-honeycomb` holders (ADR-0076
//! `claim:support-base-fill`); body-fill coverage lives in
//! `traditional-support-body/tests/body_fill_tdd.rs` and
//! `traditional-support-body-honeycomb/tests/honeycomb_body_tdd.rs`.
//! Interface rendering remains covered here.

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
    config_with(&[
        ("enable_support", ConfigValue::Bool(enabled)),
        ("nozzle_diameter", ConfigValue::Float(0.4)),
        ("layer_height", ConfigValue::Float(0.2)),
        (
            "support_base_pattern_spacing",
            ConfigValue::Float(base_spacing),
        ),
        ("support_angle", ConfigValue::Float(angle)),
        ("support_speed", ConfigValue::Float(speed)),
        ("line_width", ConfigValue::Float(line_width)),
        ("support_interface_flow", ConfigValue::Percent(100.0)),
        ("support_interface_spacing", ConfigValue::Float(0.4)),
        ("support_bottom_interface_spacing", ConfigValue::Float(0.4)),
        ("support_style", ConfigValue::String("default".to_string())),
        ("support_interface_loop_pattern", ConfigValue::Bool(false)),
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

fn paint_with_interface_plan() -> PaintRegionLayerView {
    paint_with_interface_plan_on(0)
}

fn paint_with_interface_plan_on(layer_index: u32) -> PaintRegionLayerView {
    // exhaustive: interface-rendering fixture; SupportPlanEntry has no Default impl
    let entry = slicer_ir::SupportPlanEntry {
        global_layer_index: layer_index as i32,
        object_id: "obj1".into(),
        region_id: 1,
        family_id: "traditional".into(),
        roles: vec![SupportPlanRoleRegion {
            role: SupportPlanRole::TopInterface,
            regions: vec![square_polygon(0.0, 0.0, 10.0)],
        }],
        demand_ids: vec!["test-demand".into()],
        body_ids: vec!["test-body".into()],
        anchor_layer_index: layer_index,
        anchor_z: 3_000,
        skeleton: None,
        capabilities: vec![],
        provenance: vec!["test".into()],
        decline_reason: None,
        variant_chain: Vec::new(),
    };
    PaintRegionLayerView::new(layer_index).with_support_plan(Arc::new(SupportPlanIR {
        entries: vec![entry],
        ..Default::default()
    }))
}

/// AC-3: canonical `SupportParameters::support_interface_angle`'s constant
/// arm is `support_angle + 90°` on **every** interface layer. Pinned per layer
/// index so an inverted fix (for example leaving even layers at
/// `support_angle`, canonical's `smipGrid` arm) fails.
#[test]
fn interface_direction_is_support_angle_plus_90_on_every_layer() {
    for base_angle in [0.0_f64, 30.0_f64] {
        let config = make_config(true, 2.5, base_angle, 50.0, 0.4);
        let module = TraditionalSupport::from_config(&config).unwrap();
        let expected = ((base_angle + 90.0) % 180.0 + 180.0) % 180.0;
        for layer_index in 0..4u32 {
            let paint = paint_with_interface_plan_on(layer_index);
            let mut output = SupportOutputBuilder::new();
            module
                .run_support(
                    layer_index,
                    &[make_square_region(10.0, 0.3)],
                    &paint,
                    &mut output,
                    &mut slicer_sdk::LayerCollectionBuilder::new(),
                    &config,
                )
                .unwrap();
            let paths = output.interface_paths();
            assert!(
                !paths.is_empty(),
                "layer {layer_index}: interface paths expected"
            );
            for (path, _) in paths {
                assert_eq!(path.points.len(), 2);
                let dx = f64::from(path.points[1].x - path.points[0].x);
                let dy = f64::from(path.points[1].y - path.points[0].y);
                let angle = ((dy.atan2(dx).to_degrees() % 180.0) + 180.0) % 180.0;
                let delta = (angle - expected)
                    .abs()
                    .min(180.0 - (angle - expected).abs());
                assert!(
                    delta < 0.5,
                    "layer {layer_index} base_angle {base_angle}: interface must fill at \
                     support_angle+90° ({expected}°), got {angle}°"
                );
            }
        }
    }
}

fn interface_paths(flow: f64) -> Vec<(slicer_ir::ExtrusionPath3D, bool)> {
    let config = config_with(&[
        ("enable_support", ConfigValue::Bool(true)),
        ("nozzle_diameter", ConfigValue::Float(0.4)),
        ("layer_height", ConfigValue::Float(0.2)),
        ("support_base_pattern_spacing", ConfigValue::Float(2.5)),
        ("support_angle", ConfigValue::Float(0.0)),
        ("support_speed", ConfigValue::Float(50.0)),
        ("line_width", ConfigValue::Float(0.4)),
        ("support_interface_flow", ConfigValue::Percent(flow)),
        ("support_interface_spacing", ConfigValue::Float(0.4)),
        ("support_bottom_interface_spacing", ConfigValue::Float(0.4)),
        ("support_style", ConfigValue::String("default".to_string())),
        ("support_interface_loop_pattern", ConfigValue::Bool(false)),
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
            (
                "support_interface_loop_pattern".to_string(),
                ConfigValue::Bool(false),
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

/// Wayfinder ticket 168: a configured support speed reaches the emitter
/// exactly once; the renderer contributes the neutral factor, and the host
/// selects `support_interface_speed` as the per-role base.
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

/// AC-5: `traditional-support` suppresses `SupportBody` (owned by the
/// `claim:support-base-fill` holders) while preserving its interface and
/// raft-related rendering arms.
#[test]
fn support_body_roles_are_not_emitted_by_traditional_support() {
    // exhaustive: support-plan role fixture pins the complete SupportPlanEntry contract
    let entry = slicer_ir::SupportPlanEntry {
        global_layer_index: 0,
        object_id: "obj1".into(),
        region_id: 1,
        family_id: "traditional".into(),
        roles: vec![
            SupportPlanRoleRegion {
                role: SupportPlanRole::SupportBody,
                regions: vec![square_polygon(0.0, 0.0, 10.0)],
            },
            SupportPlanRoleRegion {
                role: SupportPlanRole::TopInterface,
                regions: vec![square_polygon(0.0, 0.0, 4.0)],
            },
            SupportPlanRoleRegion {
                role: SupportPlanRole::BottomInterface,
                regions: vec![square_polygon(5.0, 5.0, 9.0)],
            },
            SupportPlanRoleRegion {
                role: SupportPlanRole::RaftRelated,
                regions: vec![square_polygon(1.0, 1.0, 9.0)],
            },
        ],
        demand_ids: vec!["test-demand".into()],
        body_ids: vec!["test-body".into()],
        anchor_layer_index: 0,
        anchor_z: 3_000,
        skeleton: None,
        capabilities: vec![],
        provenance: vec!["test".into()],
        decline_reason: None,
        variant_chain: Vec::new(),
    };
    let paint = PaintRegionLayerView::new(0).with_support_plan(Arc::new(SupportPlanIR {
        entries: vec![entry],
        ..Default::default()
    }));
    let config = make_config(true, 2.5, 0.0, 50.0, 0.4);
    let module = TraditionalSupport::from_config(&config).unwrap();
    let mut output = SupportOutputBuilder::new();
    module
        .run_support(
            0,
            &[make_square_region(10.0, 0.3)],
            &paint,
            &mut output,
            &mut slicer_sdk::LayerCollectionBuilder::new(),
            &config,
        )
        .unwrap();

    assert!(
        output.support_paths().is_empty(),
        "traditional-support must not emit SupportBody paths"
    );
    let interfaces = output.interface_paths();
    assert!(
        interfaces.iter().any(|(_, is_top)| *is_top),
        "top interface must be preserved"
    );
    assert!(
        interfaces.iter().any(|(_, is_top)| !*is_top),
        "bottom interface must be preserved"
    );
    assert!(
        output.raft_paths().is_empty(),
        "RaftRelated renders no SupportBody paths on the traditional-support arm"
    );
}
