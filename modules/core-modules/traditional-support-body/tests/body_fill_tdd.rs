#![allow(missing_docs)]

//! AC-5: `traditional-support-body` emits constant-angle body paths.

use std::sync::Arc;

use slicer_ir::{
    ConfigValue, ConfigView, ExtrusionRole, SupportPlanIR, SupportPlanRole, SupportPlanRoleRegion,
};
use slicer_sdk::builders::SupportOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;
use traditional_support_body::TraditionalSupportBody;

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
        ("support_line_width", ConfigValue::Float(0.0)),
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

fn make_square_region_with_id(size_mm: f32, z: f32, region_id: u64) -> SliceRegionView {
    SliceRegionViewBuilder::new()
        .object_id("obj1")
        .region_id(region_id)
        .z(z)
        .add_polygon(square_polygon(0.0, 0.0, size_mm))
        .build()
}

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
        variant_chain: Vec::new(),
    };
    PaintRegionLayerView::new(layer_index).with_support_plan(Arc::new(SupportPlanIR {
        entries: vec![entry],
        ..Default::default()
    }))
}

fn paint_with_plan(family_id: &str) -> PaintRegionLayerView {
    paint_with_plan_at_anchor_z(family_id, 0, 0.3)
}

fn paint_with_plan_entries_at_anchor_z(
    layer_index: u32,
    entries: &[(u64, f32)],
) -> PaintRegionLayerView {
    let entries: Vec<slicer_ir::SupportPlanEntry> = entries
        .iter()
        .map(|(region_id, anchor_z_mm)| {
            // exhaustive: support-plan identity fixture; SupportPlanEntry has no Default impl and FRU would let a new plan field default silently
            slicer_ir::SupportPlanEntry {
                global_layer_index: layer_index as i32,
                object_id: "obj1".into(),
                region_id: *region_id,
                family_id: "traditional".into(),
                roles: vec![SupportPlanRoleRegion {
                    role: SupportPlanRole::SupportBody,
                    regions: vec![square_polygon(0.0, 0.0, 10.0)],
                }],
                demand_ids: vec!["test-demand".into()],
                body_ids: vec![format!("test-body-{region_id}")],
                anchor_layer_index: layer_index,
                anchor_z: slicer_ir::mm_to_units(*anchor_z_mm),
                skeleton: None,
                capabilities: vec![],
                provenance: vec!["test".into()],
                decline_reason: None,
                variant_chain: Vec::new(),
            }
        })
        .collect();
    PaintRegionLayerView::new(layer_index).with_support_plan(Arc::new(SupportPlanIR {
        entries,
        ..Default::default()
    }))
}

fn run_body_at(
    module: &TraditionalSupportBody,
    config: &ConfigView,
    layer_index: u32,
    region: SliceRegionView,
    paint: &PaintRegionLayerView,
) -> SupportOutputBuilder {
    let mut output = SupportOutputBuilder::new();
    module
        .run_support(
            layer_index,
            &[region],
            paint,
            &mut output,
            &mut slicer_sdk::LayerCollectionBuilder::new(),
            config,
        )
        .unwrap();
    output
}

fn run_body(
    module: &TraditionalSupportBody,
    config: &ConfigView,
    region: SliceRegionView,
    paint: &PaintRegionLayerView,
) -> SupportOutputBuilder {
    run_body_at(module, config, 0, region, paint)
}

#[test]
fn body_manifest_declares_holder_claims() {
    let manifest = include_str!("../traditional-support-body.toml");
    assert!(manifest.contains("claim:support-base-fill"));
    assert!(manifest.contains("support-family:traditional"));
    assert!(!manifest.contains("support-generator"));
    assert!(manifest.contains("Layer::Support"));
}

#[test]
fn support_disabled_no_output() {
    let config = make_config(false, 2.5, 0.0, 50.0, 0.4);
    let module = TraditionalSupportBody::from_config(&config).unwrap();
    let output = run_body(
        &module,
        &config,
        make_square_region(10.0, 0.3),
        &paint_with_plan("traditional"),
    );
    assert_eq!(output.support_paths().len(), 0);
}

#[test]
fn single_region_generates_support() {
    let config = make_config(true, 2.5, 0.0, 50.0, 0.4);
    let module = TraditionalSupportBody::from_config(&config).unwrap();
    let output = run_body(
        &module,
        &config,
        make_square_region(10.0, 0.3),
        &paint_with_plan("traditional"),
    );
    let paths = output.support_paths();
    assert!(
        (3..=5).contains(&paths.len()),
        "expected 3-5 support lines, got {}",
        paths.len()
    );
}

#[test]
fn extrusion_role_is_support_material() {
    let config = make_config(true, 2.5, 0.0, 50.0, 0.4);
    let module = TraditionalSupportBody::from_config(&config).unwrap();
    let output = run_body(
        &module,
        &config,
        make_square_region(10.0, 0.3),
        &paint_with_plan("traditional"),
    );
    assert!(!output.support_paths().is_empty());
    for path in output.support_paths() {
        assert_eq!(path.role, ExtrusionRole::SupportMaterial);
    }
}

#[test]
fn speed_factor_is_neutral_for_host_owned_speed() {
    let config = make_config(true, 2.5, 0.0, 80.0, 0.4);
    let module = TraditionalSupportBody::from_config(&config).unwrap();
    let output = run_body(
        &module,
        &config,
        make_square_region(10.0, 0.3),
        &paint_with_plan("traditional"),
    );
    assert!(!output.support_paths().is_empty());
    for path in output.support_paths() {
        assert!((path.speed_factor - 1.0).abs() < 0.001);
    }
}

#[test]
fn base_spacing_affects_line_count() {
    let config_low = make_config(true, 5.0, 0.0, 50.0, 0.4);
    let config_high = make_config(true, 2.5, 0.0, 50.0, 0.4);
    let module_low = TraditionalSupportBody::from_config(&config_low).unwrap();
    let module_high = TraditionalSupportBody::from_config(&config_high).unwrap();
    let output_low = run_body(
        &module_low,
        &config_low,
        make_square_region(10.0, 0.3),
        &paint_with_plan("traditional"),
    );
    let output_high = run_body(
        &module_high,
        &config_high,
        make_square_region(10.0, 0.3),
        &paint_with_plan("traditional"),
    );
    assert!(output_high.support_paths().len() > output_low.support_paths().len());
}

/// AC-5 canonical parity: every layer uses the constant `support_angle`
/// (no +90° odd-layer alternation; that belongs to ticket 213's grid holder).
#[test]
fn constant_angle_across_consecutive_layers() {
    let angle_deg = 30.0_f64;
    let config = make_config(true, 2.5, angle_deg, 50.0, 0.4);
    let module = TraditionalSupportBody::from_config(&config).unwrap();
    let layer0 = run_body_at(
        &module,
        &config,
        0,
        make_square_region(10.0, 0.3),
        &paint_with_plan_at_anchor_z("traditional", 0, 0.3),
    );
    let layer1 = run_body_at(
        &module,
        &config,
        1,
        make_square_region(10.0, 0.5),
        &paint_with_plan_at_anchor_z("traditional", 1, 0.5),
    );
    for (layer, output) in [(0, &layer0), (1, &layer1)] {
        assert!(!output.support_paths().is_empty(), "layer {layer} empty");
        for path in output.support_paths() {
            let dx = f64::from(path.points[1].x - path.points[0].x);
            let dy = f64::from(path.points[1].y - path.points[0].y);
            let actual = dy.atan2(dx).to_degrees();
            let actual = ((actual % 180.0) + 180.0) % 180.0;
            let expected = angle_deg;
            let delta = (actual - expected)
                .abs()
                .min(180.0 - (actual - expected).abs());
            assert!(
                delta < 0.1,
                "layer {layer} wall direction {actual} differs from constant {expected}"
            );
        }
    }
}

/// AC-5: adjacent layer lines are pitched `support_base_pattern_spacing +
/// flow_spacing` (±1 unit) at constant `support_angle`.
#[test]
fn body_pitch_matches_base_spacing_plus_flow_spacing() {
    let config = make_config(true, 2.5, 0.0, 50.0, 0.4);
    let module = TraditionalSupportBody::from_config(&config).unwrap();
    let output = run_body(
        &module,
        &config,
        make_square_region(10.0, 0.3),
        &paint_with_plan("traditional"),
    );
    let mut ys: Vec<i64> = output
        .support_paths()
        .iter()
        .map(|path| slicer_ir::mm_to_units(path.points[0].y))
        .collect();
    ys.sort_unstable();
    ys.dedup();
    assert!(ys.len() >= 2, "expected multiple scan lines");
    let s_mm = slicer_core::flow::line_width_to_spacing(0.4, 0.2).unwrap();
    let expected = slicer_ir::mm_to_units(2.5 + s_mm);
    for pair in ys.windows(2) {
        let gap = pair[1] - pair[0];
        assert!(
            gap.abs_diff(expected) <= 1,
            "expected pitch {expected} units, got {gap}"
        );
    }
}

#[test]
fn empty_regions_no_output() {
    let config = make_config(true, 2.5, 0.0, 50.0, 0.4);
    let module = TraditionalSupportBody::from_config(&config).unwrap();
    let mut region = SliceRegionView::default();
    region.set_object_id("obj1".to_string());
    region.set_region_id(1);
    region.set_polygons(vec![]);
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
    assert_eq!(output.support_paths().len(), 0);
}

#[test]
fn disabled_support_no_output_with_plan() {
    let config = make_config(false, 2.5, 0.0, 50.0, 0.4);
    let module = TraditionalSupportBody::from_config(&config).unwrap();
    let paint = paint_with_plan_at_anchor_z("traditional", 1, 0.5);
    let output = run_body(&module, &config, make_square_region(10.0, 0.3), &paint);
    assert_eq!(output.support_paths().len(), 0);
}

#[test]
fn opposite_family_plan_is_rejected() {
    let config = make_config(true, 2.5, 0.0, 50.0, 0.4);
    let module = TraditionalSupportBody::from_config(&config).unwrap();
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
fn zero_base_spacing_clamps_to_solid_pitch() {
    let config = make_config(true, 0.0, 0.0, 50.0, 0.4);
    let module = TraditionalSupportBody::from_config(&config).unwrap();
    let output = run_body(
        &module,
        &config,
        make_square_region(10.0, 0.3),
        &paint_with_plan("traditional"),
    );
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

#[test]
fn configured_support_speed_emits_exact_feedrate() {
    use slicer_gcode::{DefaultGCodeEmitter, GCodeEmitter};
    use slicer_ir::{FeedrateConfig, GCodeCommand, LayerCollectionIR, PrintEntity, ResolvedConfig};
    use slicer_sdk::test_support::fixtures::print_entity_base;

    let config = make_config(true, 2.5, 0.0, 25.0, 0.4);
    let module = TraditionalSupportBody::from_config(&config).unwrap();
    let output = run_body(
        &module,
        &config,
        make_square_region(10.0, 0.3),
        &paint_with_plan("traditional"),
    );
    let paths = output.support_paths().to_vec();
    assert!(paths.iter().all(|path| path.speed_factor == 1.0));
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
    let emitter = DefaultGCodeEmitter::new_with_config(
        "1.0".into(),
        FeedrateConfig {
            support_speed: 25.0,
            ..Default::default()
        },
    )
    .with_resolved_config(ResolvedConfig::default());
    let gcode = emitter.emit_gcode(&[layer]).expect("emit support gcode");
    let feeds: Vec<f32> = gcode
        .commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Move {
                role: ExtrusionRole::SupportMaterial,
                e: Some(e),
                f: Some(f),
                ..
            } if *e > 0.0 => Some(*f),
            _ => None,
        })
        .collect();
    assert!(
        !feeds.is_empty(),
        "the body plan must emit SupportMaterial moves"
    );
    assert!(
        feeds.iter().all(|feed| *feed == 1500.0),
        "support_speed=25 must emit F1500, got {feeds:?}"
    );
}

/// AC-7 (packet 02 step 5): two off-grid plan entries for two regions in one
/// dispatch produce ONE anchored proposal.
#[test]
fn two_off_grid_entries_propose_one_collection() {
    let config = make_config(true, 2.5, 0.0, 50.0, 0.4);
    let module = TraditionalSupportBody::from_config(&config).unwrap();
    let layer_index = 0u32;
    let region_z_mm = 0.3f32;
    let off_grid_z_mm = 0.26f32;
    let off_grid_z = slicer_ir::mm_to_units(off_grid_z_mm);

    let regions = vec![
        make_square_region_with_id(10.0, region_z_mm, 1),
        make_square_region_with_id(10.0, region_z_mm, 2),
    ];
    let paint =
        paint_with_plan_entries_at_anchor_z(layer_index, &[(1, off_grid_z_mm), (2, off_grid_z_mm)]);
    let mut output = SupportOutputBuilder::new();
    let mut builder = slicer_sdk::LayerCollectionBuilder::new();
    module
        .run_support(
            layer_index,
            &regions,
            &paint,
            &mut output,
            &mut builder,
            &config,
        )
        .expect("two off-grid entries in one dispatch must not abort");

    let proposal = builder
        .anchored_proposal()
        .expect("one anchored proposal for the whole dispatch");
    assert_eq!(proposal.anchor_global_layer_index, layer_index);

    let single_count = |region_id: u64| {
        let regions = vec![make_square_region_with_id(10.0, region_z_mm, region_id)];
        let paint = paint_with_plan_entries_at_anchor_z(layer_index, &[(region_id, off_grid_z_mm)]);
        let mut output = SupportOutputBuilder::new();
        let mut builder = slicer_sdk::LayerCollectionBuilder::new();
        module
            .run_support(
                layer_index,
                &regions,
                &paint,
                &mut output,
                &mut builder,
                &config,
            )
            .unwrap();
        builder.anchored_proposal().unwrap().events.len()
    };
    let expected = single_count(1) + single_count(2);
    assert!(expected > 0, "each off-grid entry must render paths");
    assert_eq!(proposal.events.len(), expected);
    let mut ids: Vec<u64> = proposal.events.iter().map(|event| event.local_id).collect();
    ids.sort_unstable();
    assert_eq!(ids, (0..proposal.events.len() as u64).collect::<Vec<_>>());
    for event in &proposal.events {
        assert_eq!(event.anchor_global_layer_index, layer_index);
        match &event.geometry {
            slicer_ir::AnchoredGeometryContract::Planar { z } => assert_eq!(*z, off_grid_z),
            other => panic!("expected Planar geometry, got {other:?}"),
        }
    }
    let sources: std::collections::BTreeSet<&str> = proposal
        .events
        .iter()
        .map(|event| event.provenance.source_plan_entry.as_str())
        .collect();
    assert_eq!(sources.len(), 2);
}

#[test]
fn anchored_proposal_omitted_for_on_grid_only_support() {
    let config = make_config(true, 2.5, 0.0, 50.0, 0.4);
    let module = TraditionalSupportBody::from_config(&config).unwrap();
    let layer_index = 0u32;
    let region_z_mm = 0.3f32;
    let regions = vec![
        make_square_region_with_id(10.0, region_z_mm, 1),
        make_square_region_with_id(10.0, region_z_mm, 2),
    ];
    let paint =
        paint_with_plan_entries_at_anchor_z(layer_index, &[(1, region_z_mm), (2, region_z_mm)]);
    let mut output = SupportOutputBuilder::new();
    let mut builder = slicer_sdk::LayerCollectionBuilder::new();
    module
        .run_support(
            layer_index,
            &regions,
            &paint,
            &mut output,
            &mut builder,
            &config,
        )
        .unwrap();
    assert!(builder.anchored_proposal().is_none());
    assert!(!output.support_paths().is_empty());
}

#[test]
fn anchored_proposal_emitted_once_for_single_off_grid_entry() {
    let config = make_config(true, 2.5, 0.0, 50.0, 0.4);
    let module = TraditionalSupportBody::from_config(&config).unwrap();
    let layer_index = 0u32;
    let region_z_mm = 0.3f32;
    let off_grid_z_mm = 0.26f32;
    let off_grid_z = slicer_ir::mm_to_units(off_grid_z_mm);
    let regions = vec![
        make_square_region_with_id(10.0, region_z_mm, 1),
        make_square_region_with_id(10.0, region_z_mm, 2),
    ];
    let paint =
        paint_with_plan_entries_at_anchor_z(layer_index, &[(1, off_grid_z_mm), (2, region_z_mm)]);
    let mut output = SupportOutputBuilder::new();
    let mut builder = slicer_sdk::LayerCollectionBuilder::new();
    module
        .run_support(
            layer_index,
            &regions,
            &paint,
            &mut output,
            &mut builder,
            &config,
        )
        .unwrap();
    let proposal = builder
        .anchored_proposal()
        .expect("off-grid entry proposes once");
    assert_eq!(proposal.anchor_global_layer_index, layer_index);
    assert!(!proposal.events.is_empty());
    for event in &proposal.events {
        match &event.geometry {
            slicer_ir::AnchoredGeometryContract::Planar { z } => assert_eq!(*z, off_grid_z),
            other => panic!("expected Planar geometry, got {other:?}"),
        }
        assert!(event.provenance.source_plan_entry.starts_with("obj1:1:"));
    }
    assert!(!output.support_paths().is_empty());
}
