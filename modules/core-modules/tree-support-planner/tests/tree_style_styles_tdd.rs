//! Contract tests for canonical tree support style behavior.

use std::collections::HashMap;

use slicer_ir::{ConfigKey, ConfigValue, ConfigView};
use slicer_sdk::prelude::PrepassModule;
use slicer_sdk::prepass_builders::SupportGeometryOutput;
use slicer_sdk::prepass_types::{
    LayerPlanView, LayerPlanViewEntry, MeshObjectView, RegionSegmentationView,
    RegionSegmentationViewEntry, RegionSourceOrigin, SupportAnalysisView, SupportFamilyAssignment,
    SupportGeometryView,
};
use tree_support_planner::{
    hybrid_contact_is_polygon, resolve_tree_style, style_movement, style_neighbour_direction,
    SupportPlanner,
};

fn config(style: &str) -> ConfigView {
    let mut values = HashMap::<ConfigKey, ConfigValue>::new();
    values.insert("support_style".into(), ConfigValue::String(style.into()));
    ConfigView::from_map(values)
}

fn config_with_type(style: &str, support_type: &str) -> ConfigView {
    let mut values = HashMap::<ConfigKey, ConfigValue>::new();
    values.insert("support_style".into(), ConfigValue::String(style.into()));
    values.insert(
        "support_type".into(),
        ConfigValue::String(support_type.into()),
    );
    ConfigView::from_map(values)
}

fn close(a: (f32, f32), b: (f32, f32)) {
    assert!(
        (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6,
        "{a:?} != {b:?}"
    );
}

#[test]
fn tree_strong_uses_unweighted_neighbour_sum() {
    let neighbours = [(1.0, 0.0), (-4.0, 0.0)];
    let strong = style_neighbour_direction("tree_strong", (0.0, 0.0), &neighbours);
    let slim = style_neighbour_direction("tree_slim", (0.0, 0.0), &neighbours);

    close(strong, (-3.0, 0.0));
    assert!(
        slim.0 > 0.0,
        "weighted slim direction must favour the near neighbour: {slim:?}"
    );
}

/// Canonical `drop_nodes`' `is_strong` movement-composition block is DEAD
/// code: its result is unconditionally overwritten by the final chain
/// `movement = normal(direction_to_outer)` when `dist2_to_outer > 0`, else
/// `normal(move_to_neighbor_center)` (it even reads an uninitialized
/// `movement` in its dot gate). Every style therefore takes the same final
/// movement; Strong differs only in the neighbour-sum weighting.
#[test]
fn movement_is_outer_normal_for_every_style_when_outer_is_nonzero() {
    for style in ["tree_strong", "tree_slim", "default", "tree_hybrid"] {
        close(
            style_movement(style, (1.0, 0.0), (0.0, 1.0), 2.0),
            (2.0, 0.0),
        );
        close(
            style_movement(style, (1.0, 0.0), (-1.0, 0.0), 2.0),
            (2.0, 0.0),
        );
        close(
            style_movement(style, (0.0, 0.0), (0.0, 1.0), 2.0),
            (0.0, 2.0),
        );
    }
}

#[test]
fn tree_hybrid_mints_polygon_only_for_large_flat_overhangs() {
    assert!(hybrid_contact_is_polygon("tree_hybrid", 1.01));
    assert!(!hybrid_contact_is_polygon("tree_hybrid", 1.0));
    assert!(!hybrid_contact_is_polygon("tree_slim", 2.0));
}

fn planner_config(entries: &[(&str, ConfigValue)]) -> ConfigView {
    let mut values = HashMap::<ConfigKey, ConfigValue>::new();
    values.insert("enable_support".into(), ConfigValue::Bool(true));
    values.insert("nozzle_diameter".into(), ConfigValue::Float(0.4));
    values.insert(
        "independent_support_layer_height".into(),
        ConfigValue::Bool(true),
    );
    // Contract-required (packet 65): canonical brim keys at manifest defaults.
    values.insert("tree_support_auto_brim".into(), ConfigValue::Bool(true));
    values.insert("tree_support_brim_width".into(), ConfigValue::Float(3.0));
    for (k, v) in entries {
        values.insert((*k).to_string(), v.clone());
    }
    ConfigView::from_map(values)
}

fn minimal_overhang_fixture(
    object_id: &str,
) -> (
    MeshObjectView,
    LayerPlanView,
    RegionSegmentationView,
    SupportAnalysisView,
    SupportGeometryView,
) {
    let verts = [
        [8.0_f32, 8.0, 2.0],
        [12.0, 8.0, 2.0],
        [12.0, 12.0, 2.0],
        [8.0, 12.0, 2.0],
        [8.0, 8.0, 2.4],
        [12.0, 8.0, 2.4],
        [12.0, 12.0, 2.4],
        [8.0, 12.0, 2.4],
    ];
    let tris = [
        [0_u32, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [1, 2, 6],
        [1, 6, 5],
        [2, 3, 7],
        [2, 7, 6],
        [3, 0, 4],
        [3, 4, 7],
    ];
    let obj = MeshObjectView {
        object_id: object_id.into(),
        vertices: verts.to_vec(),
        triangles: tris.to_vec(),
        paint_layers: Vec::new(),
    };
    let layer_plan = LayerPlanView {
        layers: (0..12_u32)
            .map(|i| LayerPlanViewEntry {
                global_layer_index: i,
                z: (i as f32 + 1.0) * 0.2,
                effective_layer_height: 0.2,
            })
            .collect(),
    };
    let segmentation = RegionSegmentationView {
        entries: (0..12_u32)
            .map(|i| RegionSegmentationViewEntry {
                object_id: object_id.into(),
                layer_index: i,
                region_origins: vec![RegionSourceOrigin {
                    region_id: "0".into(),
                    variant_chain: Vec::new(),
                }],
            })
            .collect(),
        region_support_configs: Vec::new(),
    };
    let analysis = SupportAnalysisView {
        family_assignments: vec![SupportFamilyAssignment {
            object_id: object_id.into(),
            region_id: "0".into(),
            variant_chain: Vec::new(),
            family_id: "tree".into(),
        }],
        ..Default::default()
    };
    (
        obj,
        layer_plan,
        segmentation,
        analysis,
        SupportGeometryView::default(),
    )
}

/// Canonical `SupportParameters::SupportParameters` mapping to `smsTreeOrganic`:
/// default / organic / grid / snug (or absent `support_style`) + tree type ->
/// organic. Explicit classic tree styles (`tree_slim`, `tree_strong`,
/// `tree_hybrid`) preserve themselves on a tree family.
#[test]
fn canonically_organic_styles_resolve_to_organic_on_tree_family() {
    assert_eq!(resolve_tree_style(&config("tree_slim")), "tree_slim");
    assert_eq!(resolve_tree_style(&config("tree_strong")), "tree_strong");
    assert_eq!(resolve_tree_style(&config("tree_hybrid")), "tree_hybrid");
    assert_eq!(resolve_tree_style(&ConfigView::new()), "organic");
    assert_eq!(
        resolve_tree_style(&ConfigView::from_map(HashMap::from([(
            "support_type".into(),
            ConfigValue::String("tree(auto)".into()),
        )]))),
        "organic"
    );
    assert_eq!(
        resolve_tree_style(&ConfigView::from_map(HashMap::from([(
            "support_type".into(),
            ConfigValue::String("tree(manual)".into()),
        )]))),
        "organic"
    );
    for style in ["default", "grid", "snug", "organic"] {
        // No support_type: this planner's family fallback is tree.
        assert_eq!(
            resolve_tree_style(&config(style)),
            "organic",
            "style={style}"
        );
        assert_eq!(
            resolve_tree_style(&config_with_type(style, "tree(auto)")),
            "organic",
            "style={style}"
        );
        assert_eq!(
            resolve_tree_style(&config_with_type(style, "tree(manual)")),
            "organic",
            "style={style}"
        );
        // The by-name style helpers are explicit surfaces and stay unaliased.
        close(
            style_neighbour_direction(style, (0.0, 0.0), &[(1.0, 0.0), (-4.0, 0.0)]),
            (0.75, 0.0),
        );
        assert!(!hybrid_contact_is_polygon(style, 2.0));
    }
}

/// Canonical degrades tree styles on a non-tree support type back to
/// smsDefault (`SupportParameters.hpp`): resolves to `"default"`, never executes
/// the organic engine even when `support_style = "organic"`, and emits zero
/// code-1005 diagnostics.
#[test]
fn non_tree_family_resolves_default_for_every_style() {
    for support_type in ["normal(auto)", "normal(manual)"] {
        let mut absent_style = HashMap::new();
        absent_style.insert(
            "support_type".into(),
            ConfigValue::String(support_type.into()),
        );
        assert_eq!(
            resolve_tree_style(&ConfigView::from_map(absent_style)),
            "default",
            "support_type={support_type}"
        );
        for style in [
            "default",
            "grid",
            "snug",
            "organic",
            "tree_strong",
            "tree_slim",
            "tree_hybrid",
        ] {
            assert_eq!(
                resolve_tree_style(&config_with_type(style, support_type)),
                "default",
                "style={style}, support_type={support_type}"
            );
        }

        // AC-N1: even when support_style="organic", non-tree support_type must
        // emit zero code-1005 diagnostics and never route through organic.
        let cfg = planner_config(&[
            ("support_type", ConfigValue::String(support_type.into())),
            ("support_style", ConfigValue::String("organic".into())),
        ]);
        assert_eq!(resolve_tree_style(&cfg), "default");
        let planner = SupportPlanner::from_config(&cfg).expect("planner config");
        let (obj, lp, rs, mut analysis, sg) = minimal_overhang_fixture("non-tree-style");
        analysis.family_assignments[0].family_id = "traditional-support".into();
        let mut output = SupportGeometryOutput::new();
        planner
            .run_support_geometry_with_analysis(&[obj], &lp, &rs, &analysis, &sg, &mut output, &cfg)
            .expect("run_support_geometry");
        assert!(
            output.diagnostics().iter().all(|d| d.code != 1005),
            "AC-N1: code-1005 retired for {support_type}: {:?}",
            output.diagnostics()
        );
        assert!(
            output.entries().is_empty(),
            "AC-N1: non-tree assignment must not plan organic trees for {support_type}: {:?}",
            output.entries()
        );
    }
}

/// AC-2: running `SupportPlanner` with `support_style = "organic"` or
/// `"default"` on a tree family emits zero code-1005 substitution warnings.
#[test]
fn organic_and_default_styles_emit_zero_code_1005_warnings() {
    for style in ["organic", "default"] {
        let cfg = planner_config(&[
            ("support_type", ConfigValue::String("tree(auto)".into())),
            ("support_style", ConfigValue::String(style.into())),
        ]);
        let planner = SupportPlanner::from_config(&cfg).expect("planner config");
        let (obj, lp, rs, analysis, sg) = minimal_overhang_fixture("organic-no-1005");
        let mut output = SupportGeometryOutput::new();
        planner
            .run_support_geometry_with_analysis(&[obj], &lp, &rs, &analysis, &sg, &mut output, &cfg)
            .expect("run_support_geometry");
        assert!(
            output.diagnostics().iter().all(|d| d.code != 1005),
            "code-1005 must never be emitted for style={style}: {:?}",
            output.diagnostics()
        );
    }
}
