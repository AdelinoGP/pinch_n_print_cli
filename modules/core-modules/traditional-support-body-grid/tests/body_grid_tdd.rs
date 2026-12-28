#![allow(missing_docs)]

//! Packet `orca-feature-gaps_53` AC-2 / AC-4 / AC-N3:
//! `traditional-support-body-grid` emits canonical `smpRectilinearGrid`
//! body angles (`support_angle` on even layers, `support_angle + 90°` on odd
//! layers) with the same spacing, line width, role and off-grid handling as
//! the default `traditional-support-body` holder.

use std::sync::Arc;

use slicer_ir::{
    ConfigValue, ConfigView, ExtrusionRole, SupportPlanIR, SupportPlanRole, SupportPlanRoleRegion,
};
use slicer_sdk::builders::SupportOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;
use traditional_support_body_grid::GridSupportBody;

fn make_config(enabled: bool, base_spacing: f64, angle: f64, support_type: &str) -> ConfigView {
    config_with(&[
        ("enable_support", ConfigValue::Bool(enabled)),
        ("nozzle_diameter", ConfigValue::Float(0.4)),
        ("layer_height", ConfigValue::Float(0.2)),
        (
            "support_base_pattern_spacing",
            ConfigValue::Float(base_spacing),
        ),
        ("support_angle", ConfigValue::Float(angle)),
        ("line_width", ConfigValue::Float(0.4)),
        ("support_line_width", ConfigValue::Float(0.0)),
        ("support_interface_flow", ConfigValue::Percent(100.0)),
        ("support_interface_spacing", ConfigValue::Float(0.4)),
        ("support_bottom_interface_spacing", ConfigValue::Float(0.4)),
        ("support_style", ConfigValue::String("default".to_string())),
        (
            "support_type",
            ConfigValue::String(support_type.to_string()),
        ),
    ])
}

fn make_region(size_mm: f32, z: f32) -> SliceRegionView {
    SliceRegionViewBuilder::new()
        .object_id("obj1")
        .region_id(1)
        .z(z)
        .add_polygon(square_polygon(0.0, 0.0, size_mm))
        .build()
}

fn plan_at(layer_index: u32, anchor_z_mm: f32, family_id: &str) -> PaintRegionLayerView {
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

fn run_at(
    module: &GridSupportBody,
    config: &ConfigView,
    layer_index: u32,
    region: SliceRegionView,
    paint: &PaintRegionLayerView,
) -> (SupportOutputBuilder, slicer_sdk::LayerCollectionBuilder) {
    let mut output = SupportOutputBuilder::new();
    let mut anchored = slicer_sdk::LayerCollectionBuilder::new();
    module
        .run_support(
            layer_index,
            &[region],
            paint,
            &mut output,
            &mut anchored,
            config,
        )
        .expect("grid holder run_support must succeed");
    (output, anchored)
}

fn direction_deg(dx: f32, dy: f32) -> f64 {
    let degrees = f64::from(dy).atan2(f64::from(dx)).to_degrees();
    ((degrees % 180.0) + 180.0) % 180.0
}

fn angle_delta(a: f64, b: f64) -> f64 {
    let delta = (a - b).abs();
    delta.min(180.0 - delta)
}

fn assert_paths_at_angle(paths: &[slicer_ir::ExtrusionPath3D], expected: f64, context: &str) {
    assert!(!paths.is_empty(), "{context}: expected body paths");
    for path in paths {
        assert_eq!(path.role, ExtrusionRole::SupportMaterial, "{context}: role");
        assert!(
            (path.speed_factor - 1.0).abs() < 0.001,
            "{context}: speed factor must stay host-owned"
        );
        assert!(path.points.len() >= 2, "{context}: degenerate path");
        let dx = path.points[1].x - path.points[0].x;
        let dy = path.points[1].y - path.points[0].y;
        let actual = direction_deg(dx, dy);
        assert!(
            angle_delta(actual, expected) < 0.1,
            "{context}: path direction {actual}° differs from expected {expected}°"
        );
    }
}

/// AC-2: over a 10 × 10 mm `SupportBody` plan region with
/// `support_angle = 45`, `line_width = 0.4`, `layer_height = 0.2`,
/// `support_base_pattern_spacing = 2.5`, layers 0 and 2 emit at 45° and
/// layers 1 and 3 at 135° (mod 180°), with equal path counts between the two
/// parity groups.
#[test]
fn grid_angle_alternates_by_layer_parity() {
    let config = make_config(true, 2.5, 45.0, "normal(auto)");
    let module = GridSupportBody::from_config(&config).unwrap();
    let mut counts = Vec::new();
    for layer_index in 0..4u32 {
        let z = 0.3 + 0.2 * layer_index as f32;
        let (output, anchored) = run_at(
            &module,
            &config,
            layer_index,
            make_region(10.0, z),
            &plan_at(layer_index, z, "traditional"),
        );
        let expected = if layer_index % 2 == 0 { 45.0 } else { 135.0 };
        let paths = output.support_paths();
        assert_paths_at_angle(paths, expected, &format!("layer {layer_index}"));
        assert!(
            anchored.anchored_proposal().is_none(),
            "on-grid layer {layer_index} must use the regular support route"
        );
        counts.push(paths.len());
    }
    assert_eq!(counts[0], counts[2], "even layers must emit equal counts");
    assert_eq!(counts[1], counts[3], "odd layers must emit equal counts");
    assert_eq!(
        counts[0], counts[1],
        "the 45° and 135° parity groups must emit equal path counts: {counts:?}"
    );
}

/// AC-4: an off-grid plan entry at support layer 1 emits through the anchored
/// collection builder with the 135° odd-layer angle, while the same layer's
/// on-grid route stays on the regular support output at 135°.
#[test]
fn off_grid_layer_one_emits_anchored_collection_at_135_degrees() {
    let config = make_config(true, 2.5, 45.0, "normal(auto)");
    let module = GridSupportBody::from_config(&config).unwrap();
    let layer_index = 1u32;
    let region_z = 0.5f32;
    let off_grid_z = 0.46f32;

    let (output, anchored) = run_at(
        &module,
        &config,
        layer_index,
        make_region(10.0, region_z),
        &plan_at(layer_index, off_grid_z, "traditional"),
    );
    assert!(
        output.support_paths().is_empty(),
        "off-grid entry must not reach the on-grid support output"
    );
    let proposal = anchored
        .anchored_proposal()
        .expect("off-grid entry must propose an anchored collection");
    assert_eq!(proposal.anchor_global_layer_index, layer_index);
    assert!(!proposal.events.is_empty(), "anchored collection is empty");
    for (index, event) in proposal.events.iter().enumerate() {
        assert_eq!(event.local_id, index as u64);
        assert_eq!(event.anchor_global_layer_index, layer_index);
        assert_eq!(event.role, ExtrusionRole::SupportMaterial);
        match &event.geometry {
            slicer_ir::AnchoredGeometryContract::Planar { z } => {
                assert_eq!(*z, slicer_ir::mm_to_units(off_grid_z));
            }
            other => panic!("expected Planar geometry, got {other:?}"),
        }
        assert!(event.path_points.len() >= 2);
        let dx = event.path_points[1].x - event.path_points[0].x;
        let dy = event.path_points[1].y - event.path_points[0].y;
        let actual = direction_deg(dx, dy);
        assert!(
            angle_delta(actual, 135.0) < 0.1,
            "off-grid layer 1 event direction {actual}° differs from 135°"
        );
    }

    let (on_grid_output, on_grid_anchored) = run_at(
        &module,
        &config,
        layer_index,
        make_region(10.0, region_z),
        &plan_at(layer_index, region_z, "traditional"),
    );
    assert!(
        on_grid_anchored.anchored_proposal().is_none(),
        "on-grid layer 1 must not emit an anchored collection"
    );
    assert_paths_at_angle(on_grid_output.support_paths(), 135.0, "on-grid layer 1");
}

/// AC-N3: `enable_support = false` writes nothing, and a tree-family selection
/// with no traditional plan entry for the region writes nothing.
#[test]
fn disabled_and_tree_auto_support_write_no_body_geometry() {
    let disabled = make_config(false, 2.5, 45.0, "normal(auto)");
    let disabled_module = GridSupportBody::from_config(&disabled).unwrap();
    let (disabled_output, disabled_anchored) = run_at(
        &disabled_module,
        &disabled,
        0,
        make_region(10.0, 0.3),
        &plan_at(0, 0.3, "traditional"),
    );
    assert!(disabled_output.support_paths().is_empty());
    assert!(disabled_anchored.anchored_proposal().is_none());

    let tree_config = make_config(true, 2.5, 45.0, "tree(auto)");
    let tree_module = GridSupportBody::from_config(&tree_config).unwrap();
    let empty_plan = PaintRegionLayerView::new(0);
    let (tree_output, tree_anchored) = run_at(
        &tree_module,
        &tree_config,
        0,
        make_region(10.0, 0.3),
        &empty_plan,
    );
    assert!(
        tree_output.support_paths().is_empty(),
        "a tree(auto) slice delivers no traditional plan entry and must emit no body geometry"
    );
    assert!(tree_anchored.anchored_proposal().is_none());
}

/// Spacing parity with `traditional-support-body`: both parities keep the
/// canonical `support_base_pattern_spacing + flow spacing` pitch and line
/// width.
#[test]
fn both_parities_keep_base_spacing_pitch_and_line_width() {
    let config = make_config(true, 2.5, 0.0, "normal(auto)");
    let module = GridSupportBody::from_config(&config).unwrap();
    let s_mm = slicer_core::flow::line_width_to_spacing(0.4, 0.2).unwrap();
    let expected_pitch = slicer_ir::mm_to_units(2.5 + s_mm);
    for layer_index in 0..2u32 {
        let z = 0.3 + 0.2 * layer_index as f32;
        let (output, _) = run_at(
            &module,
            &config,
            layer_index,
            make_region(10.0, z),
            &plan_at(layer_index, z, "traditional"),
        );
        let paths = output.support_paths();
        assert!(!paths.is_empty());
        assert!(paths
            .iter()
            .all(|path| path.points.iter().all(|point| point.width == 0.4)));
        // Layer 0 is horizontal scan lines spaced along y; layer 1 is
        // vertical scan lines spaced along x.
        let mut offsets: Vec<i64> = paths
            .iter()
            .map(|path| {
                if layer_index == 0 {
                    slicer_ir::mm_to_units(path.points[0].y)
                } else {
                    slicer_ir::mm_to_units(path.points[0].x)
                }
            })
            .collect();
        offsets.sort_unstable();
        offsets.dedup();
        assert!(offsets.len() >= 2, "expected multiple scan lines");
        for pair in offsets.windows(2) {
            let gap = pair[1] - pair[0];
            assert!(
                gap.abs_diff(expected_pitch) <= 1,
                "layer {layer_index}: expected pitch {expected_pitch} units, got {gap}"
            );
        }
    }
}
