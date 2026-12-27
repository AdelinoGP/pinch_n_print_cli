//! Traditional-family contract for `traditional-support-interface-grid`:
//! manifest holder claims and family-attribution gating.

#![allow(missing_docs)]

use std::collections::BTreeSet;
use std::sync::Arc;

use slicer_ir::{ConfigValue, ConfigView, SupportPlanIR, SupportPlanRole, SupportPlanRoleRegion};
use slicer_sdk::builders::SupportOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;
use traditional_support_interface_grid::TraditionalSupportInterfaceGrid;

fn config() -> ConfigView {
    config_with(&[
        ("enable_support", ConfigValue::Bool(true)),
        ("nozzle_diameter", ConfigValue::Float(0.4)),
        ("layer_height", ConfigValue::Float(0.2)),
        ("support_base_pattern_spacing", ConfigValue::Float(2.5)),
        ("support_angle", ConfigValue::Float(0.0)),
        ("line_width", ConfigValue::Float(0.4)),
        ("support_interface_flow", ConfigValue::Percent(100.0)),
        ("support_interface_spacing", ConfigValue::Float(0.4)),
        ("support_bottom_interface_spacing", ConfigValue::Float(0.4)),
        ("support_style", ConfigValue::String("default".to_string())),
        ("support_interface_loop_pattern", ConfigValue::Bool(false)),
    ])
}

fn region() -> SliceRegionView {
    SliceRegionViewBuilder::new()
        .object_id("obj1")
        .region_id(1)
        .z(0.3)
        .add_polygon(square_polygon(0.0, 0.0, 10.0))
        .build()
}

fn plan(family: &str, roles: Vec<SupportPlanRoleRegion>) -> PaintRegionLayerView {
    // exhaustive: support-plan identity fixture; SupportPlanEntry has no Default impl
    let entry = slicer_ir::SupportPlanEntry {
        global_layer_index: 0,
        object_id: "obj1".into(),
        region_id: 1,
        family_id: family.into(),
        roles,
        demand_ids: vec!["test-demand".into()],
        body_ids: vec!["test-body".into()],
        anchor_layer_index: 0,
        anchor_z: slicer_ir::mm_to_units(0.3),
        skeleton: None,
        capabilities: vec![],
        provenance: vec!["test".into()],
        decline_reason: None,
        variant_chain: Vec::new(),
    };
    PaintRegionLayerView::new(0).with_support_plan(Arc::new(SupportPlanIR {
        entries: vec![entry],
        ..Default::default()
    }))
}

#[test]
fn manifest_declares_interface_holder_claims_without_support_generator() {
    let text = include_str!("../traditional-support-interface-grid.toml");
    let manifest: toml::Value = text.parse().expect("manifest parses as TOML");
    assert_eq!(
        manifest["module"]["id"].as_str(),
        Some("com.core.traditional-support-interface-grid")
    );
    assert_eq!(manifest["stage"]["id"].as_str(), Some("Layer::Support"));
    let holds: BTreeSet<&str> = manifest["claims"]["holds"]
        .as_array()
        .expect("claims.holds array")
        .iter()
        .map(|value| value.as_str().expect("claim string"))
        .collect();
    let expected: BTreeSet<&str> = ["support-family:traditional", "claim:support-interface-fill"]
        .into_iter()
        .collect();
    assert_eq!(holds, expected);
    assert!(!holds.contains("support-generator"));
}

#[test]
fn non_traditional_family_entry_is_rejected() {
    let config = config();
    let module = TraditionalSupportInterfaceGrid::from_config(&config).unwrap();
    let paint = plan(
        "tree",
        vec![SupportPlanRoleRegion {
            role: SupportPlanRole::TopInterface,
            regions: vec![square_polygon(0.0, 0.0, 10.0)],
        }],
    );
    let mut output = SupportOutputBuilder::new();
    let result = module.run_support(
        0,
        &[region()],
        &paint,
        &mut output,
        &mut slicer_sdk::LayerCollectionBuilder::new(),
        &config,
    );
    assert!(
        result.is_err(),
        "a non-traditional family plan entry must be rejected"
    );
    assert!(output.interface_paths().is_empty());
}

#[test]
fn plan_without_polygons_is_rejected() {
    let config = config();
    let module = TraditionalSupportInterfaceGrid::from_config(&config).unwrap();
    let paint = plan("traditional", Vec::new());
    let mut output = SupportOutputBuilder::new();
    let result = module.run_support(
        0,
        &[region()],
        &paint,
        &mut output,
        &mut slicer_sdk::LayerCollectionBuilder::new(),
        &config,
    );
    assert!(
        result.is_err(),
        "a plan entry without any planned polygon must be rejected"
    );
    assert!(output.interface_paths().is_empty());
}
