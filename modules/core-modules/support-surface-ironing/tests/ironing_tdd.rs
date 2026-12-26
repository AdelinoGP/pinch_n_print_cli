//! TDD tests for the support-surface-ironing module.
//!
//! These tests were written BEFORE the implementation per TDD methodology.
//!
//! The module's declared stage is `Layer::SupportPostProcess` (see
//! `support-surface-ironing.toml` and `slicer_module_binding_tdd.rs`), so these
//! tests drive `LayerModule::run_support_postprocess` over `SliceRegionView`
//! and assert on `SupportOutputBuilder::support_paths`.

use std::collections::HashMap;

use slicer_ir::{ConfigValue, ConfigView, ExtrusionRole};
use slicer_sdk::builders::SupportOutputBuilder;
use slicer_sdk::test_prelude::square_polygon;
use slicer_sdk::traits::LayerModule;
use slicer_sdk::views::SliceRegionView;
use support_surface_ironing::SupportSurfaceIroning;

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Build a ConfigView with the manifest defaults for every key `from_config`
/// reads, overridden by the given key-value pairs.
///
/// Required-read baseline (config-scope-resolution plan): the classified
/// match-arm fallbacks in `from_config` are now `require_*`, so the view must
/// hold every key those paths read. A bound view always does (the registry
/// seeds each declared default); these fixtures seed the same values.
fn config_with(overrides: Vec<(&str, ConfigValue)>) -> ConfigView {
    let mut fields: HashMap<String, ConfigValue> = HashMap::from([
        ("support_ironing".to_string(), ConfigValue::Bool(false)),
        (
            "support_ironing_speed".to_string(),
            ConfigValue::Float(30.0),
        ),
        (
            "support_ironing_flow".to_string(),
            ConfigValue::Percent(10.0),
        ),
        (
            "support_ironing_spacing".to_string(),
            ConfigValue::Float(0.1),
        ),
        ("line_width".to_string(), ConfigValue::Float(0.4)),
    ]);
    for (k, v) in overrides {
        fields.insert(k.to_string(), v);
    }
    ConfigView::from_map(fields)
}

/// Create an enabled config with optional overrides.
fn enabled_config() -> ConfigView {
    config_with(vec![("support_ironing", ConfigValue::Bool(true))])
}

/// Build a SliceRegionView with a 10mm square slice polygon at the given z.
fn region_with_square_at_z(z: f32) -> SliceRegionView {
    let mut region = SliceRegionView::default();
    region.set_object_id("obj-0".to_string());
    region.set_region_id(0);
    region.set_polygons(vec![square_polygon(5.0, 5.0, 10.0)]);
    region.set_z(z);
    region
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn from_config_defaults() {
    // Required-read baseline (config-scope-resolution plan): the classified
    // reads are now `require_*`, so the view carries every declared key at
    // its manifest default. The seeded defaults are the canonical
    // `support_ironing*` values (speed 30.0, flow 0.1, spacing 0.1).
    let config = config_with(vec![]);
    let module = SupportSurfaceIroning::from_config(&config).unwrap();
    assert!(!module.support_ironing());
    assert!((module.support_ironing_speed() - 30.0).abs() < 0.001);
    assert!((module.support_ironing_flow() - 0.1).abs() < 0.001);
    assert!((module.support_ironing_spacing() - 0.1).abs() < 0.001);
    assert!((module.line_width() - 0.4).abs() < 0.001);
}

#[test]
fn from_config_custom() {
    let config = config_with(vec![
        ("support_ironing", ConfigValue::Bool(true)),
        ("support_ironing_speed", ConfigValue::Float(20.0)),
        ("support_ironing_flow", ConfigValue::Percent(20.0)),
        ("support_ironing_spacing", ConfigValue::Float(0.15)),
        ("line_width", ConfigValue::Float(0.5)),
    ]);
    let module = SupportSurfaceIroning::from_config(&config).unwrap();
    assert!(module.support_ironing());
    assert!((module.support_ironing_speed() - 20.0).abs() < 0.001);
    assert!((module.support_ironing_flow() - 0.2).abs() < 0.001);
    assert!((module.support_ironing_spacing() - 0.15).abs() < 0.001);
    assert!((module.line_width() - 0.5).abs() < 0.001);
}

#[test]
fn legacy_ironing_speed_is_ignored() {
    let config = config_with(vec![("ironing_speed", ConfigValue::Float(20.0))]);
    let module = SupportSurfaceIroning::from_config(&config).unwrap();
    assert!((module.support_ironing_speed() - 30.0).abs() < 0.001);
}

#[test]
fn disabled_no_paths() {
    let config = config_with(vec![]);
    let module = SupportSurfaceIroning::from_config(&config).unwrap();
    let region = region_with_square_at_z(1.0);
    let mut output = SupportOutputBuilder::new();
    module
        .run_support_postprocess(
            0,
            &[region],
            &[],
            &slicer_sdk::views::SupportPlanView::new(0),
            &mut output,
            &config,
        )
        .unwrap();
    assert!(output.support_paths().is_empty());
}

#[test]
fn explicit_false_no_paths() {
    let config = config_with(vec![("support_ironing", ConfigValue::Bool(false))]);
    let module = SupportSurfaceIroning::from_config(&config).unwrap();
    let region = region_with_square_at_z(1.0);
    let mut output = SupportOutputBuilder::new();
    module
        .run_support_postprocess(
            0,
            &[region],
            &[],
            &slicer_sdk::views::SupportPlanView::new(0),
            &mut output,
            &config,
        )
        .unwrap();
    assert!(output.support_paths().is_empty());
}

#[test]
fn legacy_ironing_enabled_is_not_a_support_gate() {
    let config = config_with(vec![("ironing_enabled", ConfigValue::Bool(true))]);
    let module = SupportSurfaceIroning::from_config(&config).unwrap();
    let region = region_with_square_at_z(1.0);
    let mut output = SupportOutputBuilder::new();
    module
        .run_support_postprocess(
            0,
            &[region],
            &[],
            &slicer_sdk::views::SupportPlanView::new(0),
            &mut output,
            &config,
        )
        .unwrap();
    assert!(output.support_paths().is_empty());
}

#[test]
fn square_region_produces_paths() {
    let config = enabled_config();
    let module = SupportSurfaceIroning::from_config(&config).unwrap();
    let region = region_with_square_at_z(1.0);
    let mut output = SupportOutputBuilder::new();
    module
        .run_support_postprocess(
            0,
            &[region],
            &[],
            &slicer_sdk::views::SupportPlanView::new(0),
            &mut output,
            &config,
        )
        .unwrap();
    assert!(
        !output.support_paths().is_empty(),
        "expected ironing paths for a 10mm square region"
    );
}

#[test]
fn paths_have_ironing_role() {
    let config = enabled_config();
    let module = SupportSurfaceIroning::from_config(&config).unwrap();
    let region = region_with_square_at_z(1.0);
    let mut output = SupportOutputBuilder::new();
    module
        .run_support_postprocess(
            0,
            &[region],
            &[],
            &slicer_sdk::views::SupportPlanView::new(0),
            &mut output,
            &config,
        )
        .unwrap();
    for path in output.support_paths() {
        assert_eq!(
            path.role,
            ExtrusionRole::Ironing,
            "all ironing paths must have ExtrusionRole::Ironing"
        );
    }
}

#[test]
fn empty_regions_no_output() {
    let config = enabled_config();
    let module = SupportSurfaceIroning::from_config(&config).unwrap();
    let mut output = SupportOutputBuilder::new();
    module
        .run_support_postprocess(
            0,
            &[],
            &[],
            &slicer_sdk::views::SupportPlanView::new(0),
            &mut output,
            &config,
        )
        .unwrap();
    assert!(output.support_paths().is_empty());
}

#[test]
fn paths_at_correct_z() {
    let z = 1.5_f32;
    let config = enabled_config();
    let module = SupportSurfaceIroning::from_config(&config).unwrap();
    let region = region_with_square_at_z(z);
    let mut output = SupportOutputBuilder::new();
    module
        .run_support_postprocess(
            0,
            &[region],
            &[],
            &slicer_sdk::views::SupportPlanView::new(0),
            &mut output,
            &config,
        )
        .unwrap();
    assert!(!output.support_paths().is_empty());
    for path in output.support_paths() {
        for pt in &path.points {
            assert!((pt.z - z).abs() < 0.001, "expected z={z}, got z={}", pt.z);
        }
    }
}

#[test]
fn flow_rate_applied() {
    let config = config_with(vec![
        ("support_ironing", ConfigValue::Bool(true)),
        ("support_ironing_flow", ConfigValue::Percent(15.0)),
    ]);
    let module = SupportSurfaceIroning::from_config(&config).unwrap();
    let region = region_with_square_at_z(1.0);
    let mut output = SupportOutputBuilder::new();
    module
        .run_support_postprocess(
            0,
            &[region],
            &[],
            &slicer_sdk::views::SupportPlanView::new(0),
            &mut output,
            &config,
        )
        .unwrap();
    assert!(!output.support_paths().is_empty());
    for path in output.support_paths() {
        for pt in &path.points {
            assert!(
                (pt.flow_factor - 0.15).abs() < 0.001,
                "expected flow_factor=0.15, got {}",
                pt.flow_factor
            );
        }
    }
}

#[test]
fn spacing_affects_density() {
    // Narrow spacing => more paths
    let config_narrow = config_with(vec![
        ("support_ironing", ConfigValue::Bool(true)),
        ("support_ironing_spacing", ConfigValue::Float(0.1)),
    ]);
    let module_narrow = SupportSurfaceIroning::from_config(&config_narrow).unwrap();
    let region_narrow = region_with_square_at_z(1.0);
    let mut output_narrow = SupportOutputBuilder::new();
    module_narrow
        .run_support_postprocess(
            0,
            &[region_narrow],
            &[],
            &slicer_sdk::views::SupportPlanView::new(0),
            &mut output_narrow,
            &config_narrow,
        )
        .unwrap();

    // Wide spacing => fewer paths
    let config_wide = config_with(vec![
        ("support_ironing", ConfigValue::Bool(true)),
        ("support_ironing_spacing", ConfigValue::Float(0.4)),
    ]);
    let module_wide = SupportSurfaceIroning::from_config(&config_wide).unwrap();
    let region_wide = region_with_square_at_z(1.0);
    let mut output_wide = SupportOutputBuilder::new();
    module_wide
        .run_support_postprocess(
            0,
            &[region_wide],
            &[],
            &slicer_sdk::views::SupportPlanView::new(0),
            &mut output_wide,
            &config_wide,
        )
        .unwrap();

    assert!(
        output_narrow.support_paths().len() > output_wide.support_paths().len(),
        "narrow spacing ({}) should produce more paths than wide spacing ({})",
        output_narrow.support_paths().len(),
        output_wide.support_paths().len()
    );
}

#[test]
fn width_matches_config() {
    let config = config_with(vec![
        ("support_ironing", ConfigValue::Bool(true)),
        ("line_width", ConfigValue::Float(0.4)),
    ]);
    let module = SupportSurfaceIroning::from_config(&config).unwrap();
    let region = region_with_square_at_z(1.0);
    let mut output = SupportOutputBuilder::new();
    module
        .run_support_postprocess(
            0,
            &[region],
            &[],
            &slicer_sdk::views::SupportPlanView::new(0),
            &mut output,
            &config,
        )
        .unwrap();
    assert!(!output.support_paths().is_empty());
    for path in output.support_paths() {
        for pt in &path.points {
            assert!(
                (pt.width - 0.4).abs() < 0.001,
                "expected width=0.4, got {}",
                pt.width
            );
        }
    }
}

#[test]
fn rectilinear_pattern() {
    // For a large region, paths should have parallel-line geometry:
    // each path should have exactly 2 points (start/end of a scan line),
    // and all scan lines should share the same Y direction (horizontal lines
    // means all points in a path have the same Y).
    let config = config_with(vec![
        ("support_ironing", ConfigValue::Bool(true)),
        ("support_ironing_spacing", ConfigValue::Float(0.5)),
    ]);
    let module = SupportSurfaceIroning::from_config(&config).unwrap();
    let region = region_with_square_at_z(1.0);
    let mut output = SupportOutputBuilder::new();
    module
        .run_support_postprocess(
            0,
            &[region],
            &[],
            &slicer_sdk::views::SupportPlanView::new(0),
            &mut output,
            &config,
        )
        .unwrap();

    let paths = output.support_paths();
    assert!(paths.len() >= 2, "expected multiple scan lines");

    for path in paths {
        // Each scan line segment should have exactly 2 points
        assert_eq!(
            path.points.len(),
            2,
            "each ironing scan line should be a 2-point segment"
        );

        // Both points in a scan line should have the same Y (horizontal lines)
        let y0 = path.points[0].y;
        let y1 = path.points[1].y;
        assert!(
            (y0 - y1).abs() < 0.001,
            "scan line points should have same Y: {} vs {}",
            y0,
            y1
        );
    }
}

#[test]
fn support_ironing_preserves_prior_support_body_and_other_entries() {
    use slicer_ir::{ExtrusionPath3D, Point3WithWidth, SupportEntry, SupportRole};

    let config = config_with(vec![
        ("support_ironing", ConfigValue::Bool(true)),
        ("support_ironing_spacing", ConfigValue::Float(0.5)),
    ]);
    let module = SupportSurfaceIroning::from_config(&config).unwrap();

    // exhaustive: ironing fixture pins every ExtrusionPath3D contract field
    let make_path = |role: ExtrusionRole| ExtrusionPath3D {
        points: vec![
            Point3WithWidth {
                x: 0.0,
                y: 0.0,
                z: 1.0,
                width: 0.4,
                flow_factor: 1.0,
                ..Default::default()
            },
            Point3WithWidth {
                x: 9.0,
                y: 0.0,
                z: 1.0,
                width: 0.4,
                flow_factor: 1.0,
                ..Default::default()
            },
        ],
        role,
        speed_factor: 1.0,
        tool_index: None,
        order_lock: None,
    };
    let linked_body = make_path(ExtrusionRole::SupportMaterial);
    let interface = make_path(ExtrusionRole::SupportInterface);
    let raft = make_path(ExtrusionRole::RaftInfill);
    let prior_support = vec![
        SupportEntry {
            family_id: "traditional".into(),
            body_id: "body-1".into(),
            role: SupportRole::SupportBody,
            paths: vec![linked_body.clone()],
            ..Default::default()
        },
        SupportEntry {
            family_id: "traditional".into(),
            body_id: "body-1".into(),
            role: SupportRole::TopInterface,
            paths: vec![interface.clone()],
            ..Default::default()
        },
        SupportEntry {
            family_id: "traditional".into(),
            body_id: "body-1".into(),
            role: SupportRole::Raft,
            paths: vec![raft.clone()],
            ..Default::default()
        },
    ];

    let region = region_with_square_at_z(1.0);
    let mut output = SupportOutputBuilder::new();
    module
        .run_support_postprocess(
            0,
            &[region],
            &prior_support,
            &slicer_sdk::views::SupportPlanView::new(0),
            &mut output,
            &config,
        )
        .unwrap();

    let support_paths = output.support_paths();
    assert!(
        support_paths.contains(&linked_body),
        "support-linker's linked body path must survive support ironing"
    );
    assert!(
        support_paths
            .iter()
            .any(|path| path.role == ExtrusionRole::Ironing),
        "support ironing must still emit its ironing paths"
    );
    assert_eq!(output.interface_paths(), &[(interface, true)]);
    assert_eq!(output.raft_paths(), &[raft]);
}
