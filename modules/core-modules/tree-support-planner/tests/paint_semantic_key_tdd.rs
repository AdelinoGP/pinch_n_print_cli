//! Packet 14 (paint-semantic-ssot), step 7 — the `tree-support-planner`
//! consumer half of INC-04/DUP-01/M-01, plus MX-005.
//!
//! AC-7: on the `!has_analysis_contacts` legacy mesh fallback the planner
//! honours painted enforcers and blockers resolved through the canonical
//! registry key (`slicer_ir::PaintSemantic::from_builtin_key`).
//! AC-8 (MX-005): an enforcer contact's layer index is derived from the
//! painted facet centroid Z, never from the paint-layer list index.
//! AC-N5: the hyphenated ("support-enforcer") and PascalCase
//! ("SupportEnforcer") spellings are not aliases — they emit no support
//! geometry.
//!
//! The fixture drives the public
//! `PrepassModule::run_support_geometry_with_analysis` on the classic engine
//! (an explicit `support_style`, because an absent one routes a tree family
//! to the Organic engine, which never reaches `plan_for_object`) with an
//! empty candidate list — that is what activates the legacy fallback — and
//! reads `SupportGeometryOutput::entries()`. On the spec's 11-layer grid
//! (`layer i` at `z = 0.2 * i`), the emitted `anchor_layer_index` is the
//! observable trace of the Z-derived contact layer. The mesh shape mirrors
//! the crate's own `lone_fresh_contact_emits_tip_on_origin_layer` fixture: a
//! z = 0 anchor vertex so the object spans the layer stack, and per-layer
//! outlines placed clear of the contact centroids.

use std::collections::HashMap;

use slicer_ir::{ConfigKey, ConfigValue, ConfigView, ExPolygon, Point2, Polygon};
use slicer_sdk::prepass_builders::SupportGeometryOutput;
use slicer_sdk::prepass_types::{
    LayerPlanView, LayerPlanViewEntry, MeshObjectView, PaintLayerView, PaintValueView,
    RegionSegmentationView, RegionSegmentationViewEntry, RegionSourceOrigin, SupportAnalysisView,
    SupportFamilyAssignment, SupportGeometryView, SupportGeometryViewEntry,
};
use slicer_sdk::traits::PrepassModule;

const OBJECT_ID: &str = "paint-key-probe";
const REGION_ID: &str = "0";
const LAYERS: u32 = 11;

fn planner_config() -> ConfigView {
    let mut values: HashMap<ConfigKey, ConfigValue> = HashMap::new();
    // Contract-required reads (`require_float` / `require_bool`): a bound
    // view always holds them at their manifest defaults.
    values.insert(ConfigKey::from("nozzle_diameter"), ConfigValue::Float(0.4));
    values.insert(
        ConfigKey::from("independent_support_layer_height"),
        ConfigValue::Bool(true),
    );
    // Contract-required (packet 65): canonical brim keys at manifest defaults.
    values.insert(
        ConfigKey::from("tree_support_auto_brim"),
        ConfigValue::Bool(true),
    );
    values.insert(
        ConfigKey::from("tree_support_brim_width"),
        ConfigValue::Float(3.0),
    );
    values.insert(ConfigKey::from("enable_support"), ConfigValue::Bool(true));
    values.insert(
        ConfigKey::from("support_type"),
        ConfigValue::String("tree(auto)".into()),
    );
    // Absent support_style routes a tree family to the Organic engine, which
    // never reaches plan_for_object's legacy mesh fallback; an explicit
    // classic style keeps this fixture on the fallback path under test.
    values.insert(
        ConfigKey::from("support_style"),
        ConfigValue::String("tree_strong".into()),
    );
    values.insert(
        ConfigKey::from("tree_support_branch_diameter"),
        ConfigValue::Float(5.0),
    );
    // Pin the top-Z gap to zero so the authored layer arithmetic below is
    // exact (the crate's own lone-contact fixture does the same).
    values.insert(
        ConfigKey::from("support_top_z_distance"),
        ConfigValue::Float(0.0),
    );
    ConfigView::from_map(values)
}

fn layer_plan() -> LayerPlanView {
    LayerPlanView {
        layers: (0..LAYERS)
            .map(|i| LayerPlanViewEntry {
                global_layer_index: i,
                z: i as f32 * 0.2,
                effective_layer_height: 0.2,
            })
            .collect(),
    }
}

fn regions() -> RegionSegmentationView {
    RegionSegmentationView {
        entries: (0..LAYERS)
            .map(|layer_index| RegionSegmentationViewEntry {
                object_id: OBJECT_ID.into(),
                layer_index,
                region_origins: vec![RegionSourceOrigin {
                    region_id: REGION_ID.into(),
                    variant_chain: Vec::new(),
                }],
            })
            .collect(),
        region_support_configs: vec![],
    }
}

/// Family assignment for the chain-less source origin, mirroring the crate's
/// own `tree_analysis` helper. No candidates: that is what keeps the legacy
/// `!has_analysis_contacts` fallback active.
fn analysis() -> SupportAnalysisView {
    SupportAnalysisView {
        family_assignments: vec![SupportFamilyAssignment {
            object_id: OBJECT_ID.into(),
            region_id: REGION_ID.into(),
            variant_chain: Vec::new(),
            family_id: "tree".into(),
        }],
        ..Default::default()
    }
}

/// Per-layer outlines placed clear of both contact centroids, mirroring the
/// crate's lone-contact fixture so collision checks never reject the column.
fn support_geometry() -> SupportGeometryView {
    let far_box = ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(8.0, 8.0),
                Point2::from_mm(14.0, 8.0),
                Point2::from_mm(14.0, 14.0),
                Point2::from_mm(8.0, 14.0),
            ],
        },
        holes: vec![],
    };
    SupportGeometryView {
        entries: (0..LAYERS)
            .map(|layer| SupportGeometryViewEntry {
                global_support_layer_index: layer,
                object_id: OBJECT_ID.into(),
                region_id: REGION_ID.into(),
                outlines: vec![far_box.clone()],
                ..Default::default()
            })
            .collect(),
    }
}

fn flag(value: bool) -> Option<PaintValueView> {
    Some(PaintValueView {
        kind: "flag".into(),
        flag: Some(value),
        ..Default::default()
    })
}

/// Two upward-facing facets on a plate at `z` plus a z = 0 anchor vertex so
/// the object spans the layer stack. Facet 0's centroid is (~0.067, ~0.067);
/// facet 1's is (~1.067, ~1.067). The upward winding keeps
/// `detect_overhang_facets` silent, so only painted contacts emit demands.
fn plate(z: f32) -> MeshObjectView {
    MeshObjectView {
        object_id: OBJECT_ID.into(),
        vertices: vec![
            [0.0, 0.0, 0.0],
            [0.0, 0.0, z],
            [0.2, 0.0, z],
            [0.0, 0.2, z],
            [1.0, 1.0, z],
            [1.2, 1.0, z],
            [1.0, 1.2, z],
        ],
        triangles: vec![[1, 2, 3], [4, 5, 6]],
        paint_layers: vec![],
    }
}

/// The enforcer is always the first paint layer, so its list index is zero.
/// Both facets are painted over the same footprint used by the blocker.
fn enforcer_layer(semantic: &str) -> PaintLayerView {
    PaintLayerView {
        semantic: semantic.into(),
        facet_values: vec![flag(true), flag(true)],
        ..Default::default()
    }
}

fn blocker_layer() -> PaintLayerView {
    PaintLayerView {
        semantic: "support_blocker".into(),
        facet_values: vec![flag(true), flag(true)],
        ..Default::default()
    }
}

fn run(z: f32, paint_layers: Vec<PaintLayerView>) -> SupportGeometryOutput {
    let mut object = plate(z);
    object.paint_layers = paint_layers;
    let planner =
        tree_support_planner::SupportPlanner::from_config(&planner_config()).expect("from_config");
    let mut output = SupportGeometryOutput::new();
    planner
        .run_support_geometry_with_analysis(
            &[object],
            &layer_plan(),
            &regions(),
            &analysis(),
            &support_geometry(),
            &mut output,
            &ConfigView::new(),
        )
        .expect("run_support_geometry_with_analysis");
    output
}

#[test]
fn legacy_mesh_fallback_honours_the_registry_key() {
    // AC-7: the canonical enforcer emits on the legacy fallback, and the
    // canonical blocker over the same footprint suppresses that emission.
    let enforcer = run(1.0, vec![enforcer_layer("support_enforcer")]);
    assert!(
        !enforcer.entries().is_empty(),
        "a canonically painted enforcer must emit support geometry on the legacy fallback"
    );

    let blocked = run(
        1.0,
        vec![enforcer_layer("support_enforcer"), blocker_layer()],
    );
    assert!(
        blocked.entries().is_empty(),
        "the canonical blocker must suppress the same painted footprint, got {} entries",
        blocked.entries().len()
    );
}

#[test]
fn enforcer_contact_layer_index_comes_from_facet_z() {
    // AC-8 (MX-005): layer i is at z = 0.2 * i. At Z = 1.0 the first layer
    // with z >= centroid is index 5, so the contact targets anchor 4, not the
    // enforcer's paint-layer list index 0.
    let output = run(1.0, vec![enforcer_layer("support_enforcer")]);
    let anchors: Vec<u32> = output
        .entries()
        .iter()
        .map(|entry| entry.anchor_layer_index)
        .collect();
    assert_eq!(
        anchors.iter().max(),
        Some(&4),
        "the Z-derived contact must reach anchor layer 4: {anchors:?}"
    );

    // At Z = 0.2 the overhang layer is 1 and the target saturates at anchor
    // 0. The run must be non-empty and no emitted entry may sit above 0.
    let low = run(0.2, vec![enforcer_layer("support_enforcer")]);
    let low_anchors: Vec<u32> = low
        .entries()
        .iter()
        .map(|entry| entry.anchor_layer_index)
        .collect();
    assert!(
        !low_anchors.is_empty(),
        "the low-Z enforcer must still emit support geometry"
    );
    assert!(
        low_anchors.iter().all(|&anchor| anchor == 0),
        "the low-Z contact must be capped at anchor layer 0: {low_anchors:?}"
    );
}

#[test]
fn hyphenated_and_pascal_keys_are_not_aliases() {
    // AC-N5: neither non-canonical spelling may resolve to SupportEnforcer.
    // There is no blocker in these runs, so accepting an alias would emit.
    for semantic in ["support-enforcer", "SupportEnforcer"] {
        let output = run(1.0, vec![enforcer_layer(semantic)]);
        assert!(
            output.entries().is_empty(),
            "semantic {semantic:?} is not the canonical registry key and must emit no support geometry, got {} entries",
            output.entries().len()
        );
    }
}
