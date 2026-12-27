#![allow(missing_docs)]
//! Packet `orca-feature-gaps_17_support-support-keys` AC-5 and AC-N2 for the
//! tree support planner.
//!
//! Canonical ground: `Support/TreeSupport.cpp` `TreeSupport::draw_circles`
//! inflates the object layer `obj_layer_nr` outline by
//! `obj_layer_nr == 0 ? config.support_object_first_layer_gap
//!  : m_ts_data->m_xy_distance`. The organic engine (`TreeSupport3D.cpp`)
//! never reads `support_object_first_layer_gap`.

use std::collections::HashMap;

use slicer_ir::{ConfigKey, ConfigValue, ConfigView, ExPolygon, Point2, Polygon};
use slicer_sdk::prepass_builders::SupportGeometryOutput;
use slicer_sdk::prepass_types::{
    LayerPlanView, LayerPlanViewEntry, MeshObjectView, RegionSegmentationView,
    RegionSegmentationViewEntry, RegionSourceOrigin, SupportAnalysisCandidate,
    SupportAnalysisGeometryEntry, SupportAnalysisView, SupportFamilyAssignment,
    SupportGeometryView,
};
use slicer_sdk::traits::PrepassModule;
use toml::Value;
use tree_support_planner::SupportPlanner;

const OBJECT_ID: &str = "support-first-layer-gap";
const REGION_ID: &str = "0";
const LAYERS: u32 = 10;

fn planner_config(gap: f64, style: &str) -> ConfigView {
    let mut values = HashMap::<ConfigKey, ConfigValue>::new();
    values.insert("enable_support".into(), ConfigValue::Bool(true));
    values.insert(
        "support_type".into(),
        ConfigValue::String("tree(auto)".into()),
    );
    values.insert("support_style".into(), ConfigValue::String(style.into()));
    values.insert("nozzle_diameter".into(), ConfigValue::Float(0.4));
    values.insert(
        "independent_support_layer_height".into(),
        ConfigValue::Bool(true),
    );
    values.insert("tree_support_auto_brim".into(), ConfigValue::Bool(true));
    values.insert("tree_support_brim_width".into(), ConfigValue::Float(3.0));
    values.insert(
        "tree_support_branch_diameter".into(),
        ConfigValue::Float(2.0),
    );
    values.insert(
        "support_object_xy_distance".into(),
        ConfigValue::Float(0.35),
    );
    values.insert(
        "support_object_first_layer_gap".into(),
        ConfigValue::Float(gap),
    );
    values.insert("support_bottom_z_distance".into(), ConfigValue::Float(0.2));
    ConfigView::from_map(values)
}

fn layer_plan() -> LayerPlanView {
    LayerPlanView {
        layers: (0..LAYERS)
            .map(|i| LayerPlanViewEntry {
                global_layer_index: i,
                z: (i as f32 + 1.0) * 0.2,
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

fn overhang_object() -> MeshObjectView {
    MeshObjectView {
        object_id: OBJECT_ID.into(),
        vertices: vec![
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 1.8],
            [4.0, 0.0, 1.8],
            [4.0, 4.0, 1.8],
            [0.0, 4.0, 1.8],
        ],
        triangles: vec![[1, 3, 2], [1, 4, 3]],
        paint_layers: vec![],
    }
}

fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(x0, y0),
                Point2::from_mm(x1, y0),
                Point2::from_mm(x1, y1),
                Point2::from_mm(x0, y1),
            ],
        },
        holes: vec![],
    }
}

/// Solid wall at x >= 2.0 on every layer, overlapping the overhang's right
/// half so the draw_circles carve is exercised on every emitted layer.
fn wall() -> ExPolygon {
    rect(2.0, -3.0, 9.0, 7.0)
}

fn analysis() -> SupportAnalysisView {
    SupportAnalysisView {
        candidates: vec![SupportAnalysisCandidate {
            id: 1,
            object_id: OBJECT_ID.into(),
            region_id: REGION_ID.into(),
            global_layer_index: 8,
            z_units: slicer_ir::mm_to_units(1.8),
            geometry: vec![rect(0.0, 0.0, 4.0, 4.0)],
            ..Default::default()
        }],
        model_occupancy: (0..LAYERS)
            .map(|layer| SupportAnalysisGeometryEntry {
                global_support_layer_index: layer,
                object_id: OBJECT_ID.into(),
                region_id: REGION_ID.into(),
                polygons: vec![wall()],
                ..Default::default()
            })
            .collect(),
        family_assignments: vec![SupportFamilyAssignment {
            object_id: OBJECT_ID.into(),
            region_id: REGION_ID.into(),
            variant_chain: Vec::new(),
            family_id: "tree".into(),
        }],
        ..Default::default()
    }
}

fn run(config: &ConfigView) -> SupportGeometryOutput {
    let planner = SupportPlanner::from_config(config).expect("from_config");
    let mut output = SupportGeometryOutput::new();
    planner
        .run_support_geometry_with_analysis(
            &[overhang_object()],
            &layer_plan(),
            &regions(),
            &analysis(),
            &SupportGeometryView::default(),
            &mut output,
            &ConfigView::new(),
        )
        .expect("run_support_geometry_with_analysis");
    output
}

fn point_segment_distance(px: f64, py: f64, ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    let (dx, dy) = (bx - ax, by - ay);
    let len2 = dx * dx + dy * dy;
    let t = if len2 <= 0.0 {
        0.0
    } else {
        (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0)
    };
    ((px - (ax + t * dx)).powi(2) + (py - (ay + t * dy)).powi(2)).sqrt()
}

fn distance_to_boundary(poly: &ExPolygon, x: f64, y: f64) -> f64 {
    let points = &poly.contour.points;
    let n = points.len();
    let mut best = f64::MAX;
    for i in 0..n {
        let a = points[i];
        let b = points[(i + 1) % n];
        best = best.min(point_segment_distance(
            x,
            y,
            a.x as f64 / 10_000.0,
            a.y as f64 / 10_000.0,
            b.x as f64 / 10_000.0,
            b.y as f64 / 10_000.0,
        ));
    }
    best
}

/// Minimum distance from any emitted role vertex on `layer` to the wall
/// boundary, or `None` when the layer emitted no geometry.
fn nearest_wall_distance(output: &SupportGeometryOutput, layer: i32) -> Option<f64> {
    let wall = wall();
    let mut nearest = f64::MAX;
    for entry in output.entries() {
        if entry.global_layer_index != layer {
            continue;
        }
        for role in &entry.roles {
            for region in &role.regions {
                for point in &region.contour.points {
                    let (x, y) = (point.x as f64 / 10_000.0, point.y as f64 / 10_000.0);
                    assert!(
                        !slicer_ir::point_in_polygon_winding(&wall, x, y, 0.0),
                        "role vertex ({x:.4}, {y:.4}) on layer {layer} is inside the model wall"
                    );
                    nearest = nearest.min(distance_to_boundary(&wall, x, y));
                }
            }
        }
    }
    (nearest < f64::MAX).then_some(nearest)
}

/// AC-5: classic tree style (`tree_strong`), object layer 0 uses
/// `support_object_first_layer_gap` while layer 1 uses
/// `support_object_xy_distance = 0.35`; with `support_style = "organic"` the
/// plan is identical at gap 0.2 and gap 1.0.
#[test]
fn classic_layer_zero_uses_first_layer_gap_and_organic_is_unchanged() {
    const XY_DISTANCE_MM: f64 = 0.35;
    const TOLERANCE_MM: f64 = 0.05;

    let classic_02 = run(&planner_config(0.2, "tree_strong"));
    let classic_10 = run(&planner_config(1.0, "tree_strong"));

    let nearest_02_layer0 = nearest_wall_distance(&classic_02, 0)
        .expect("classic plan must emit geometry on object layer 0");
    let nearest_10_layer0 = nearest_wall_distance(&classic_10, 0)
        .expect("classic plan must emit geometry on object layer 0");
    assert!(
        (nearest_02_layer0 - 0.2).abs() <= TOLERANCE_MM,
        "classic layer 0 with gap 0.2 must keep ~0.2 mm from the wall, got {nearest_02_layer0:.4}"
    );
    assert!(
        (nearest_10_layer0 - 1.0).abs() <= TOLERANCE_MM,
        "classic layer 0 with gap 1.0 must keep ~1.0 mm from the wall, got {nearest_10_layer0:.4}"
    );

    // Layer 1 uses support_object_xy_distance in both runs, so it is
    // identical and keeps ~0.35 mm from the wall.
    let nearest_02_layer1 =
        nearest_wall_distance(&classic_02, 1).expect("classic plan must emit geometry on layer 1");
    let nearest_10_layer1 =
        nearest_wall_distance(&classic_10, 1).expect("classic plan must emit geometry on layer 1");
    assert!(
        (nearest_02_layer1 - XY_DISTANCE_MM).abs() <= TOLERANCE_MM,
        "classic layer 1 must use support_object_xy_distance = 0.35 mm, got {nearest_02_layer1:.4}"
    );
    assert!(
        (nearest_10_layer1 - nearest_02_layer1).abs() < 1e-4,
        "classic layer 1 must be identical at gap 0.2 and 1.0: {nearest_10_layer1:.4} vs {nearest_02_layer1:.4}"
    );

    let above_02: Vec<_> = classic_02
        .entries()
        .iter()
        .filter(|entry| entry.global_layer_index > 0)
        .collect();
    let above_10: Vec<_> = classic_10
        .entries()
        .iter()
        .filter(|entry| entry.global_layer_index > 0)
        .collect();
    assert!(
        !above_02.is_empty(),
        "classic plan must emit layers above object layer 0"
    );
    assert_eq!(
        above_02, above_10,
        "the first-layer gap may only change object layer 0; layers above it must be identical"
    );

    // Organic engine: the key is never read, so the complete plan is identical
    // at both values.
    let organic_02 = run(&planner_config(0.2, "organic"));
    let organic_10 = run(&planner_config(1.0, "organic"));
    assert!(
        !organic_02.entries().is_empty(),
        "organic control must emit a non-empty plan"
    );
    assert_eq!(
        organic_02.entries(),
        organic_10.entries(),
        "the organic engine never reads support_object_first_layer_gap and must be identical"
    );
}

/// AC-N2: both tree-planner host-key reader tables
/// (`support_object_first_layer_gap`, `support_bottom_z_distance`) carry no
/// module `default`, so `assemble_registry` raises no
/// `RegistryWarning::ModuleDefaultForHostKey`. Parsed manifest data is
/// asserted, and the helper panics when a table is missing.
#[test]
fn host_keys_carry_no_manifest_default() {
    let manifest: Value = include_str!("../tree-support-planner.toml")
        .parse()
        .expect("tree-support-planner.toml must parse as TOML");
    let schema_entry = |key: &str| -> &Value {
        manifest
            .get("config")
            .and_then(|c| c.get("schema"))
            .and_then(|s| s.get(key))
            .unwrap_or_else(|| panic!("tree-support-planner.toml is missing [config.schema.{key}]"))
    };
    for key in [
        "support_object_first_layer_gap",
        "support_bottom_z_distance",
    ] {
        let entry = schema_entry(key);
        assert!(
            entry.get("default").is_none(),
            "{key} is host-declared and must carry no module `default`, got {:?}",
            entry.get("default")
        );
        assert_eq!(
            entry.get("type").and_then(Value::as_str),
            Some("float"),
            "{key} must remain a float reader table"
        );
    }
}
