#![allow(missing_docs)]

//! AC-6: `traditional-support-body-honeycomb` emits raw unlinked honeycomb
//! walls with `ExtrusionRole::SupportMaterial` matching AC-1's directions.

use std::sync::Arc;

use slicer_ir::{
    ConfigValue, ConfigView, ExtrusionRole, SupportPlanIR, SupportPlanRole, SupportPlanRoleRegion,
};
use slicer_sdk::builders::SupportOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;
use traditional_support_body_honeycomb::TraditionalSupportBodyHoneycomb;

fn make_config(enabled: bool, base_spacing: f64, angle: f64) -> ConfigView {
    config_with(&[
        ("enable_support", ConfigValue::Bool(enabled)),
        ("nozzle_diameter", ConfigValue::Float(0.4)),
        ("layer_height", ConfigValue::Float(0.2)),
        (
            "support_base_pattern_spacing",
            ConfigValue::Float(base_spacing),
        ),
        ("support_angle", ConfigValue::Float(angle)),
        ("support_speed", ConfigValue::Float(50.0)),
        ("line_width", ConfigValue::Float(0.4)),
        ("support_line_width", ConfigValue::Float(0.0)),
        ("support_interface_flow", ConfigValue::Percent(100.0)),
        ("support_interface_spacing", ConfigValue::Float(0.4)),
        ("support_bottom_interface_spacing", ConfigValue::Float(0.4)),
        ("support_style", ConfigValue::String("default".to_string())),
    ])
}

fn square_region(size_mm: f32, z: f32) -> SliceRegionView {
    SliceRegionViewBuilder::new()
        .object_id("obj1")
        .region_id(1)
        .z(z)
        .add_polygon(square_polygon(0.0, 0.0, size_mm))
        .build()
}

fn paint_with_plan_at_anchor_z(layer_index: u32, anchor_z_mm: f32) -> PaintRegionLayerView {
    // exhaustive: support-plan identity fixture; SupportPlanEntry has no Default impl and FRU would let a new plan field default silently
    let entry = slicer_ir::SupportPlanEntry {
        global_layer_index: layer_index as i32,
        object_id: "obj1".into(),
        region_id: 1,
        family_id: "traditional".into(),
        roles: vec![SupportPlanRoleRegion {
            role: SupportPlanRole::SupportBody,
            regions: vec![square_polygon(0.0, 0.0, 20.0)],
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

fn run_honeycomb(
    module: &TraditionalSupportBodyHoneycomb,
    config: &ConfigView,
    layer_index: u32,
    region_z_mm: f32,
    anchor_z_mm: f32,
) -> SupportOutputBuilder {
    let mut output = SupportOutputBuilder::new();
    module
        .run_support(
            layer_index,
            &[square_region(20.0, region_z_mm)],
            &paint_with_plan_at_anchor_z(layer_index, anchor_z_mm),
            &mut output,
            &mut slicer_sdk::LayerCollectionBuilder::new(),
            config,
        )
        .unwrap();
    output
}

/// Direction (mod 180°) of each non-degenerate segment of a path.
///
/// Honeycomb walls are zig-zag polylines whose consecutive segments alternate
/// between the three hex directions, so the endpoint-to-endpoint chord is not
/// a wall direction; each segment must be checked individually.
fn segment_directions_deg(path: &slicer_ir::ExtrusionPath3D) -> Vec<f64> {
    path.points
        .windows(2)
        .filter_map(|window| {
            let dx = f64::from(window[1].x - window[0].x);
            let dy = f64::from(window[1].y - window[0].y);
            if dx == 0.0 && dy == 0.0 {
                return None;
            }
            Some(((dy.atan2(dx).to_degrees() % 180.0) + 180.0) % 180.0)
        })
        .collect()
}

fn angle_delta(a: f64, b: f64) -> f64 {
    let delta = (a - b).abs();
    delta.min(180.0 - delta)
}

#[test]
fn honeycomb_body_manifest_declares_holder_claims() {
    let manifest = include_str!("../traditional-support-body-honeycomb.toml");
    assert!(manifest.contains("claim:support-base-fill"));
    assert!(manifest.contains("support-family:traditional"));
    assert!(!manifest.contains("support-generator"));
    assert!(manifest.contains("Layer::Support"));
}

#[test]
fn honeycomb_body_emits_raw_clipped_hex_walls_unchanged() {
    let config = make_config(true, 2.5, 0.0);
    let module = TraditionalSupportBodyHoneycomb::from_config(&config).unwrap();
    let output = run_honeycomb(&module, &config, 0, 0.3, 0.3);
    let raw_paths = output.support_paths();
    assert!(!raw_paths.is_empty(), "expected raw honeycomb walls");

    // AC-6/AC-1: wall directions mod 180° are within 0.1° of {0, 60, 120}.
    let expected = [0.0, 60.0, 120.0];
    for path in raw_paths {
        assert_eq!(path.role, ExtrusionRole::SupportMaterial);
        let directions = segment_directions_deg(path);
        assert!(
            !directions.is_empty(),
            "raw honeycomb wall path must have at least one segment"
        );
        for direction in directions {
            assert!(
                expected
                    .iter()
                    .any(|target| angle_delta(direction, *target) < 0.1),
                "unexpected honeycomb wall segment direction {direction}"
            );
        }
    }

    // AC-6: the emitted walls are the raw kernel output (no inline linking,
    // no fallback), so the path set matches closing_ex + half-spacing inset +
    // fill_honeycomb exactly.
    let s_mm = slicer_core::flow::line_width_to_spacing(0.4, 0.2).unwrap();
    let density = (s_mm / (2.5 + s_mm)).min(1.0) as f64;
    let polygon = square_polygon(0.0, 0.0, 20.0);
    let closed = slicer_core::polygon_ops::closing_ex(
        std::slice::from_ref(&polygon),
        0.0001_f64,
        slicer_core::polygon_ops::OffsetJoinType::Square,
    );
    let inset = slicer_core::polygon_ops::offset(
        &closed,
        -0.5 * s_mm,
        slicer_core::polygon_ops::OffsetJoinType::Square,
        0.0,
    );
    let mut expected_paths: Vec<Vec<(f32, f32)>> = Vec::new();
    for expoly in &inset {
        for polyline in slicer_core::fill_honeycomb::fill_honeycomb(
            expoly,
            slicer_ir::mm_to_units(s_mm),
            density,
            0.0,
        ) {
            if polyline.len() >= 2 {
                expected_paths.push(
                    polyline
                        .iter()
                        .map(|p| (slicer_ir::units_to_mm(p.x), slicer_ir::units_to_mm(p.y)))
                        .collect(),
                );
            }
        }
    }
    let actual_paths: Vec<Vec<(f32, f32)>> = raw_paths
        .iter()
        .map(|path| path.points.iter().map(|p| (p.x, p.y)).collect())
        .collect();
    assert_eq!(
        actual_paths, expected_paths,
        "body holder must emit the raw kernel walls unchanged for support-linker"
    );
}

#[test]
fn honeycomb_body_uses_hex_directions_at_rotated_angle() {
    let config = make_config(true, 2.5, 30.0);
    let module = TraditionalSupportBodyHoneycomb::from_config(&config).unwrap();
    let output = run_honeycomb(&module, &config, 0, 0.3, 0.3);
    let paths = output.support_paths();
    assert!(!paths.is_empty());
    let expected = [150.0, 30.0, 90.0];
    let mut matched = [false; 3];
    for path in paths {
        let directions = segment_directions_deg(path);
        assert!(
            !directions.is_empty(),
            "raw honeycomb wall path must have at least one segment"
        );
        for direction in directions {
            let mut hit = false;
            for (index, target) in expected.iter().enumerate() {
                if angle_delta(direction, *target) < 0.1 {
                    matched[index] = true;
                    hit = true;
                }
            }
            assert!(hit, "unexpected wall segment direction {direction}");
        }
    }
    assert!(
        matched.iter().all(|hit| *hit),
        "all three hex wall directions must be present (not a single-direction rectilinear fallback): {matched:?}"
    );
}

#[test]
fn honeycomb_body_world_aligned_across_layers() {
    let config = make_config(true, 2.5, 0.0);
    let module = TraditionalSupportBodyHoneycomb::from_config(&config).unwrap();
    let layer0 = run_honeycomb(&module, &config, 0, 0.3, 0.3);
    let layer1 = run_honeycomb(&module, &config, 1, 0.5, 0.5);
    let xy0: Vec<Vec<(f32, f32)>> = layer0
        .support_paths()
        .iter()
        .map(|path| path.points.iter().map(|p| (p.x, p.y)).collect())
        .collect();
    let xy1: Vec<Vec<(f32, f32)>> = layer1
        .support_paths()
        .iter()
        .map(|path| path.points.iter().map(|p| (p.x, p.y)).collect())
        .collect();
    assert!(!xy0.is_empty());
    assert_eq!(xy0, xy1, "hex walls must stay world-aligned across layers");
    assert!(layer1
        .support_paths()
        .iter()
        .flat_map(|path| path.points.iter())
        .all(|point| (point.z - 0.5).abs() < 1e-4));
}

#[test]
fn honeycomb_body_off_grid_entry_proposes_anchored_collection() {
    let config = make_config(true, 2.5, 0.0);
    let module = TraditionalSupportBodyHoneycomb::from_config(&config).unwrap();
    let mut output = SupportOutputBuilder::new();
    let mut builder = slicer_sdk::LayerCollectionBuilder::new();
    module
        .run_support(
            0,
            &[square_region(20.0, 0.3)],
            &paint_with_plan_at_anchor_z(0, 0.26),
            &mut output,
            &mut builder,
            &config,
        )
        .unwrap();
    assert!(output.support_paths().is_empty());
    let proposal = builder
        .anchored_proposal()
        .expect("off-grid entry must propose an anchored collection");
    assert!(!proposal.events.is_empty());
    for event in &proposal.events {
        match &event.geometry {
            slicer_ir::AnchoredGeometryContract::Planar { z } => {
                assert_eq!(*z, slicer_ir::mm_to_units(0.26));
            }
            other => panic!("expected Planar geometry, got {other:?}"),
        }
    }
}

#[test]
fn honeycomb_body_disabled_emits_nothing() {
    let config = make_config(false, 2.5, 0.0);
    let module = TraditionalSupportBodyHoneycomb::from_config(&config).unwrap();
    let output = run_honeycomb(&module, &config, 0, 0.3, 0.3);
    assert!(output.support_paths().is_empty());
}
