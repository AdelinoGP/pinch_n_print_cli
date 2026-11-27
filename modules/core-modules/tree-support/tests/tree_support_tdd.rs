#![allow(missing_docs)]

use std::sync::Arc;

use slicer_ir::{
    ConfigValue, ConfigView, ExtrusionRole, Point3, SupportPlanIR, SupportPlanRole,
    SupportPlanRoleRegion, SupportPlanSkeleton,
};
use slicer_sdk::builders::SupportOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;

use tree_support::TreeSupport;

fn make_config(
    enabled: bool,
    _density: f64,
    angle: f64,
    speed: f64,
    line_width: f64,
) -> ConfigView {
    // `support_interface_flow` is declared `percent`; `ConfigViewBuilder` has
    // no percent constructor, so the fixture is built from typed pairs.
    config_with(&[
        ("enable_support", ConfigValue::Bool(enabled)),
        // Required reads (`nozzle_diameter`, `support_base_pattern_spacing`
        // in `from_config`; `layer_height` in `run_support` when the region
        // carries no effective layer height) at their manifest defaults.
        ("nozzle_diameter", ConfigValue::Float(0.4)),
        ("layer_height", ConfigValue::Float(0.2)),
        ("support_base_pattern_spacing", ConfigValue::Float(2.5)),
        ("support_angle", ConfigValue::Float(angle)),
        ("support_speed", ConfigValue::Float(speed)),
        ("support_line_width", ConfigValue::Float(line_width)),
        // Declared `int` (manifest default 1, canonical `0 = auto`).
        ("tree_support_wall_count", ConfigValue::Int(1)),
        // `percent`-declared: the magnitude is consumed directly.
        ("support_interface_flow", ConfigValue::Percent(100.0)),
        ("support_interface_spacing", ConfigValue::Float(0.4)),
        ("support_bottom_interface_spacing", ConfigValue::Float(0.4)),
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

// Packet 239c: anchor_z is the declared print plane, in canonical units. The
// default fixture declares the 0.3 mm plane every default region uses;
// `paint_with_plan_at_z` lets a test pin a different declared plane (e.g. the
// z=1.5 mm `paths_at_correct_z` fixture) so its entry stays on-grid.
fn paint_with_plan_at_z(
    family_id: &str,
    layer_index: i32,
    anchor_z_mm: f32,
) -> PaintRegionLayerView {
    // exhaustive: support-plan identity fixture; SupportPlanEntry has no Default impl and FRU would let a new plan field default silently
    let entry = slicer_ir::SupportPlanEntry {
        global_layer_index: layer_index,
        object_id: "obj1".into(),
        region_id: 1,
        family_id: family_id.into(),
        roles: vec![SupportPlanRoleRegion {
            role: SupportPlanRole::SupportBody,
            regions: vec![square_polygon(0.0, 0.0, 10.0)],
        }],
        demand_ids: vec!["test-demand".into()],
        body_ids: vec!["test-body".into()],
        anchor_layer_index: layer_index as u32,
        anchor_z: slicer_ir::mm_to_units(anchor_z_mm),
        skeleton: None,
        capabilities: vec![],
        provenance: vec!["test".into()],
        decline_reason: None,
        // Chain-less fixture region: empty chain is the exact query identity.
        variant_chain: vec![],
    };
    PaintRegionLayerView::new(layer_index as u32).with_support_plan(Arc::new(SupportPlanIR {
        entries: vec![entry],
        ..Default::default()
    }))
}

fn paint_with_plan_at(family_id: &str, layer_index: i32) -> PaintRegionLayerView {
    // exhaustive: support-plan identity fixture; SupportPlanEntry has no Default impl and FRU would let a new plan field default silently
    let entry = slicer_ir::SupportPlanEntry {
        global_layer_index: layer_index,
        object_id: "obj1".into(),
        region_id: 1,
        family_id: family_id.into(),
        roles: vec![SupportPlanRoleRegion {
            role: SupportPlanRole::SupportBody,
            regions: vec![square_polygon(0.0, 0.0, 10.0)],
        }],
        demand_ids: vec!["test-demand".into()],
        body_ids: vec!["test-body".into()],
        anchor_layer_index: layer_index as u32,
        // Packet 239c: anchor_z is the declared print plane; this fixture
        // renders on-grid at the region's own 0.3 mm plane (3000 units).
        // The old 0 silently routed the entry into the anchored branch.
        anchor_z: 3_000,
        skeleton: None,
        capabilities: vec![],
        provenance: vec!["test".into()],
        decline_reason: None,
        // Chain-less fixture region: empty chain is the exact query identity.
        variant_chain: vec![],
    };
    PaintRegionLayerView::new(layer_index as u32).with_support_plan(Arc::new(SupportPlanIR {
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
        family_id: "tree".into(),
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
        // Chain-less fixture region: empty chain is the exact query identity.
        variant_chain: vec![],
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
        ("support_speed", ConfigValue::Float(50.0)),
        ("support_line_width", ConfigValue::Float(0.4)),
        // `percent`-declared: the magnitude is consumed directly.
        ("support_interface_flow", ConfigValue::Percent(flow)),
        ("support_interface_spacing", ConfigValue::Float(0.4)),
        ("support_bottom_interface_spacing", ConfigValue::Float(0.4)),
        ("tree_support_wall_count", ConfigValue::Int(1)),
    ]);
    let module = TreeSupport::from_config(&config).unwrap();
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

/// Test 1: from_config with empty config uses defaults (canonical auto:
/// absent `support_line_width` falls back to `line_width`, 0.4 here).
#[test]
fn from_config_defaults() {
    let config = config_with(&[
        ("nozzle_diameter", ConfigValue::Float(0.4)),
        ("layer_height", ConfigValue::Float(0.2)),
        ("support_base_pattern_spacing", ConfigValue::Float(2.5)),
        ("enable_support", ConfigValue::Bool(false)),
        ("support_speed", ConfigValue::Float(50.0)),
        // The manifest default is the auto sentinel 0.0.
        ("support_line_width", ConfigValue::Float(0.0)),
        ("support_interface_flow", ConfigValue::Percent(100.0)),
        ("tree_support_wall_count", ConfigValue::Int(1)),
        ("support_interface_spacing", ConfigValue::Float(0.4)),
        ("support_bottom_interface_spacing", ConfigValue::Float(0.4)),
    ]);
    let module = TreeSupport::from_config(&config).unwrap();
    assert!(!module.enabled());
    assert!((module.line_width() - 0.4).abs() < 0.001);
}

/// Test 2: from_config reads custom config values.
#[test]
fn from_config_custom() {
    let config = make_config(true, 50.0, 15.0, 80.0, 0.6);
    let module = TreeSupport::from_config(&config).unwrap();
    assert!(module.enabled());
    assert!((module.line_width() - 0.6).abs() < 0.001);
}

/// Test 3: A 10mm square region with support enabled produces non-empty paths.
#[test]
fn square_region_produces_paths() {
    let config = make_config(true, 0.2, 0.0, 50.0, 0.4);
    let module = TreeSupport::from_config(&config).unwrap();

    let region = make_square_region(10.0, 0.3);
    let paint = paint_with_plan("tree");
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

    assert!(
        !output.support_paths().is_empty(),
        "enabled tree support on a 10mm square should produce paths"
    );
}

/// Test 4: All output paths have SupportMaterial role.
#[test]
fn paths_have_support_role() {
    let config = make_config(true, 0.2, 0.0, 50.0, 0.4);
    let module = TreeSupport::from_config(&config).unwrap();

    let region = make_square_region(10.0, 0.3);
    let paint = paint_with_plan("tree");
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
            "all tree support paths must be SupportMaterial"
        );
    }
}

/// Test 5: Disabled support produces no paths.
#[test]
fn disabled_no_paths() {
    let config = make_config(false, 0.2, 0.0, 50.0, 0.4);
    let module = TreeSupport::from_config(&config).unwrap();

    let region = make_square_region(10.0, 0.3);
    let paint = paint_with_plan("tree");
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

/// Test 6: Zero density produces no paths.
#[test]
fn zero_density_no_paths() {
    let config = make_config(false, 0.0, 0.0, 50.0, 0.4);
    let module = TreeSupport::from_config(&config).unwrap();

    let region = make_square_region(10.0, 0.3);
    let paint = paint_with_plan("tree");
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
        "zero density should produce no paths"
    );
}

/// Test 7: Empty regions produce no output.
#[test]
fn empty_regions_no_output() {
    let config = make_config(true, 0.2, 0.0, 50.0, 0.4);
    let module = TreeSupport::from_config(&config).unwrap();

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
/// width (rule 6b behaviour-change evidence); auto `0` falls back to
/// `line_width` per canonical `Flow::support_material_flow`.
#[test]
fn support_line_width_non_default_drives_extruded_width() {
    fn paths_with_width(flow: f64, support_width: f64) -> Vec<(slicer_ir::ExtrusionPath3D, bool)> {
        let config = ConfigView::from_map(std::collections::HashMap::from([
            ("enable_support".to_string(), ConfigValue::Bool(true)),
            // Fail-closed manifest declarations.
            ("nozzle_diameter".to_string(), ConfigValue::Float(0.4)),
            ("layer_height".to_string(), ConfigValue::Float(0.2)),
            (
                "support_base_pattern_spacing".to_string(),
                ConfigValue::Float(2.5),
            ),
            (
                "support_interface_spacing".to_string(),
                ConfigValue::Float(0.4),
            ),
            (
                "support_bottom_interface_spacing".to_string(),
                ConfigValue::Float(0.4),
            ),
            ("tree_support_wall_count".to_string(), ConfigValue::Int(1)),
            ("support_speed".to_string(), ConfigValue::Float(50.0)),
            (
                "support_line_width".to_string(),
                ConfigValue::Float(support_width),
            ),
            // `support_interface_flow` is declared `percent`.
            (
                "support_interface_flow".to_string(),
                ConfigValue::Percent(flow),
            ),
        ]));
        let module = TreeSupport::from_config(&config).unwrap();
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
        ("support_interface_spacing", ConfigValue::Float(0.0)),
        ("support_bottom_interface_spacing", ConfigValue::Float(0.0)),
        ("support_speed", ConfigValue::Float(50.0)),
        ("support_line_width", ConfigValue::Float(0.4)),
        // `percent`-declared: the magnitude is consumed directly.
        ("support_interface_flow", ConfigValue::Percent(100.0)),
        ("tree_support_wall_count", ConfigValue::Int(1)),
    ]);
    let module = TreeSupport::from_config(&config).unwrap();
    let region = make_square_region(10.0, 0.3);
    let paint = paint_with_plan("tree");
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
        fill_paths.len() >= 20,
        "zero base spacing must clamp to solid fill"
    );
    assert!(fill_paths
        .iter()
        .all(|path| path.points.iter().all(|point| point.width == 0.4)));
}

/// Test 8: All output points are at the correct z height.
#[test]
fn paths_at_correct_z() {
    let z = 1.5_f32;
    let config = make_config(true, 0.2, 0.0, 50.0, 0.4);
    let module = TreeSupport::from_config(&config).unwrap();

    let region = make_square_region(10.0, z);
    let paint = paint_with_plan_at_z("tree", 0, z);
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
        for pt in &path.points {
            assert!(
                (pt.z - z).abs() < 0.001,
                "all points should be at z={}, got z={}",
                z,
                pt.z
            );
        }
    }
}

/// The renderer owns branch walls; density is a traditional-support concern.
#[test]
fn tree_support_wall_count() {
    let render = |wall_count: i64| {
        let config = config_with(&[
            ("enable_support", ConfigValue::Bool(true)),
            // Required reads at manifest defaults (see `make_config`).
            ("nozzle_diameter", ConfigValue::Float(0.4)),
            ("layer_height", ConfigValue::Float(0.2)),
            ("support_base_pattern_spacing", ConfigValue::Float(2.5)),
            ("support_speed", ConfigValue::Float(50.0)),
            ("support_line_width", ConfigValue::Float(0.4)),
            ("tree_support_wall_count", ConfigValue::Int(wall_count)),
            // `percent`-declared: the magnitude is consumed directly.
            ("support_interface_flow", ConfigValue::Percent(100.0)),
            ("support_interface_spacing", ConfigValue::Float(0.4)),
            ("support_bottom_interface_spacing", ConfigValue::Float(0.4)),
        ]);
        let module = TreeSupport::from_config(&config).unwrap();
        let region = make_square_region(10.0, 0.3);
        let paint = paint_with_plan("tree");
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
        output
            .support_paths()
            .iter()
            .filter(|path| path.points.len() > 2)
            .count()
    };
    assert_eq!(render(1), 1);
    assert_eq!(render(3), 3);
}

#[test]
fn extra_wall_count_printed_from_skeleton() {
    let config = config_with(&[
        ("enable_support", ConfigValue::Bool(true)),
        // Required reads at manifest defaults (see `make_config`).
        ("nozzle_diameter", ConfigValue::Float(0.4)),
        ("layer_height", ConfigValue::Float(0.2)),
        ("support_base_pattern_spacing", ConfigValue::Float(2.5)),
        ("support_speed", ConfigValue::Float(50.0)),
        ("support_line_width", ConfigValue::Float(0.4)),
        ("tree_support_wall_count", ConfigValue::Int(1)),
        // `percent`-declared: the magnitude is consumed directly.
        ("support_interface_flow", ConfigValue::Percent(100.0)),
        ("support_interface_spacing", ConfigValue::Float(0.4)),
        ("support_bottom_interface_spacing", ConfigValue::Float(0.4)),
    ]);
    let module = TreeSupport::from_config(&config).unwrap();
    // exhaustive: skeleton wall-count fixture; SupportPlanEntry has no Default impl
    let entry = slicer_ir::SupportPlanEntry {
        global_layer_index: 0,
        object_id: "obj1".into(),
        region_id: 1,
        family_id: "tree".into(),
        roles: vec![SupportPlanRoleRegion {
            role: SupportPlanRole::SupportBody,
            regions: vec![square_polygon(0.0, 0.0, 10.0)],
        }],
        demand_ids: vec!["test-demand".into()],
        body_ids: vec!["test-body".into()],
        anchor_layer_index: 0,
        // Packet 239c: anchor_z is the declared print plane; this fixture
        // renders on-grid at the region's own 0.3 mm plane (3000 units).
        // The old 0 silently routed the entry into the anchored branch.
        anchor_z: 3_000,
        skeleton: Some(SupportPlanSkeleton {
            points: vec![Point3 {
                x: 0.5,
                y: 0.5,
                z: 0.3,
            }],
            wall_counts: vec![2],
        }),
        capabilities: vec![],
        provenance: vec!["test".into()],
        decline_reason: None,
        // Chain-less fixture region: empty chain is the exact query identity.
        variant_chain: vec![],
    };
    let paint = PaintRegionLayerView::new(0).with_support_plan(Arc::new(SupportPlanIR {
        entries: vec![entry],
        ..Default::default()
    }));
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
    assert_eq!(
        output
            .support_paths()
            .iter()
            .filter(|path| path.points.len() > 2)
            .count(),
        3,
        "base wall plus two skeleton-requested extra walls"
    );
}

/// Test 11: All point widths match the configured line_width.
#[test]
fn width_matches_config() {
    let lw = 0.6_f32;
    let config = make_config(true, 0.2, 0.0, 50.0, lw as f64);
    let module = TreeSupport::from_config(&config).unwrap();

    let region = make_square_region(10.0, 0.3);
    let paint = paint_with_plan("tree");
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
        for pt in &path.points {
            assert!(
                (pt.width - lw).abs() < 0.001,
                "all point widths should be {}, got {}",
                lw,
                pt.width
            );
        }
    }
}

#[test]
fn opposite_family_plan_is_rejected() {
    let config = make_config(true, 20.0, 0.0, 50.0, 0.4);
    let module = TreeSupport::from_config(&config).unwrap();
    let region = make_square_region(10.0, 0.3);
    let paint = paint_with_plan("traditional");
    let mut output = SupportOutputBuilder::new();

    let result = module.run_support(
        0,
        &[region],
        &paint,
        &mut output,
        &mut slicer_sdk::LayerCollectionBuilder::new(),
        &config,
    );

    assert!(result.is_err());
    assert!(output.support_paths().is_empty());
}

#[test]
fn tree_bodies_render_hollow_concentric_walls() {
    let config = config_with(&[
        ("enable_support", ConfigValue::Bool(true)),
        // Required reads at manifest defaults (see `make_config`).
        ("nozzle_diameter", ConfigValue::Float(0.4)),
        ("layer_height", ConfigValue::Float(0.2)),
        ("support_base_pattern_spacing", ConfigValue::Float(2.5)),
        ("support_speed", ConfigValue::Float(50.0)),
        ("support_line_width", ConfigValue::Float(0.4)),
        ("tree_support_wall_count", ConfigValue::Int(2)),
        // `percent`-declared: the magnitude is consumed directly.
        ("support_interface_flow", ConfigValue::Percent(100.0)),
        ("support_interface_spacing", ConfigValue::Float(0.4)),
        ("support_bottom_interface_spacing", ConfigValue::Float(0.4)),
    ]);
    let module = TreeSupport::from_config(&config).unwrap();
    let mut output = SupportOutputBuilder::new();
    module
        .run_support(
            0,
            &[make_square_region(10.0, 0.3)],
            &paint_with_plan("tree"),
            &mut output,
            &mut slicer_sdk::LayerCollectionBuilder::new(),
            &config,
        )
        .unwrap();
    let paths = output.support_paths();
    assert_eq!(paths.iter().filter(|p| p.points.len() > 2).count(), 2);
    assert!(
        paths.iter().any(|p| p.points.len() == 2),
        "interior must be filled"
    );
}

#[test]
fn body_fill_alternates_direction_across_layers() {
    // All keys are fail-closed reads; seeded at `tree-support.toml`
    // manifest defaults (see `make_config`, which this mirrors).
    let config = config_with(&[
        ("enable_support", ConfigValue::Bool(true)),
        ("nozzle_diameter", ConfigValue::Float(0.4)),
        ("layer_height", ConfigValue::Float(0.2)),
        ("support_base_pattern_spacing", ConfigValue::Float(2.5)),
        ("support_speed", ConfigValue::Float(50.0)),
        ("support_line_width", ConfigValue::Float(0.4)),
        ("support_interface_flow", ConfigValue::Percent(100.0)),
        ("tree_support_wall_count", ConfigValue::Int(1)),
        ("support_interface_spacing", ConfigValue::Float(0.4)),
        ("support_bottom_interface_spacing", ConfigValue::Float(0.5)),
    ]);
    let module = TreeSupport::from_config(&config).unwrap();
    let mut horizontal = SupportOutputBuilder::new();
    module
        .run_support(
            0,
            &[make_square_region(10.0, 0.3)],
            &paint_with_plan("tree"),
            &mut horizontal,
            &mut slicer_sdk::LayerCollectionBuilder::new(),
            &config,
        )
        .unwrap();
    let mut vertical = SupportOutputBuilder::new();
    let paint = paint_with_plan_at_z("tree", 1, 0.5);
    module
        .run_support(
            1,
            &[make_square_region(10.0, 0.5)],
            &paint,
            &mut vertical,
            &mut slicer_sdk::LayerCollectionBuilder::new(),
            &config,
        )
        .unwrap();
    let h = horizontal
        .support_paths()
        .iter()
        .find(|p| p.points.len() == 2)
        .unwrap();
    let v = vertical
        .support_paths()
        .iter()
        .find(|p| p.points.len() == 2)
        .unwrap();
    assert!((h.points[0].y - h.points[1].y).abs() < 0.001);
    assert!((v.points[0].x - v.points[1].x).abs() < 0.001);
}

#[test]
fn sub_pitch_tip_region_emits_solid_center_line() {
    let config = make_config(true, 0.0, 0.0, 50.0, 0.4);
    let module = TreeSupport::from_config(&config).unwrap();
    let mut output = SupportOutputBuilder::new();
    module
        .run_support(
            0,
            &[make_square_region(0.5, 0.3)],
            &paint_with_plan("tree"),
            &mut output,
            &mut slicer_sdk::LayerCollectionBuilder::new(),
            &config,
        )
        .unwrap();
    assert!(output.support_paths().iter().any(|p| p.points.len() == 2));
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
    let body_config = make_config(true, 20.0, 0.0, 25.0, 0.4);
    let body_module = TreeSupport::from_config(&body_config).unwrap();
    let mut body_output = SupportOutputBuilder::new();
    body_module
        .run_support(
            0,
            &[make_square_region(10.0, 0.3)],
            &paint_with_plan("tree"),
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
    let interface_config = make_config(true, 20.0, 0.0, 25.0, 0.4);
    let interface_module = TreeSupport::from_config(&interface_config).unwrap();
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
