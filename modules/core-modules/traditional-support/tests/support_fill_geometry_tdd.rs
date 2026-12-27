//! Geometric invariants for traditional support scan-line filling.

use slicer_ir::{
    ConfigValue, ConfigView, ExPolygon, Point2, Polygon, SupportPlanEntry, SupportPlanIR,
    SupportPlanRole, SupportPlanRoleRegion,
};
use slicer_sdk::builders::SupportOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;
use std::sync::Arc;
use traditional_support::TraditionalSupport;

fn config(angle: f64, line_width: f64) -> ConfigView {
    config_with(&[
        ("enable_support", ConfigValue::Bool(true)),
        // Required reads (`nozzle_diameter`, `support_base_pattern_spacing`
        // in `from_config`; `layer_height` in `run_support` when the region
        // carries no effective layer height) at their manifest defaults.
        ("nozzle_diameter", ConfigValue::Float(0.4)),
        ("layer_height", ConfigValue::Float(0.2)),
        ("support_base_pattern_spacing", ConfigValue::Float(1.6429)),
        ("support_angle", ConfigValue::Float(angle)),
        ("support_speed", ConfigValue::Float(50.0)),
        ("line_width", ConfigValue::Float(line_width)),
        // `percent`-declared: the magnitude is consumed directly.
        ("support_interface_flow", ConfigValue::Percent(100.0)),
        // Canonical interface pitch = gap + flow spacing. 0.4 + 0.3571 rounds
        // to 0.757 mm and never samples the y = 0 line through the crossing
        // vertex; 0.6429 + 0.3571 yields a 1 mm pitch whose scan lines hit it.
        ("support_interface_spacing", ConfigValue::Float(0.6429)),
        (
            "support_bottom_interface_spacing",
            ConfigValue::Float(0.6429),
        ),
        ("support_style", ConfigValue::String("default".to_string())),
        ("support_interface_loop_pattern", ConfigValue::Bool(false)),
    ])
}

fn region(points: &[(f32, f32)]) -> SliceRegionView {
    SliceRegionViewBuilder::new()
        .object_id("obj1")
        .region_id(1)
        .z(0.3)
        .add_polygon(ExPolygon {
            contour: Polygon {
                points: points.iter().map(|&(x, y)| Point2::from_mm(x, y)).collect(),
            },
            holes: vec![],
        })
        .build()
}

/// Since packets 220–222 the module renders ONLY planned structural entries
/// (no legacy filler over raw slice regions), so every fixture must seed a
/// plan carrying the region under test as a `SupportBody` polygon.
fn paint_with_plan(points: &[(f32, f32)]) -> PaintRegionLayerView {
    // exhaustive: support-plan identity fixture; SupportPlanEntry has no Default impl and FRU would let a new plan field default silently
    let entry = SupportPlanEntry {
        global_layer_index: 0,
        object_id: "obj1".into(),
        region_id: 1,
        family_id: "traditional".into(),
        roles: vec![SupportPlanRoleRegion {
            role: SupportPlanRole::TopInterface,
            regions: vec![ExPolygon {
                contour: Polygon {
                    points: points.iter().map(|&(x, y)| Point2::from_mm(x, y)).collect(),
                },
                holes: vec![],
            }],
        }],
        demand_ids: vec!["fill-geometry-demand".into()],
        body_ids: vec!["fill-geometry-body".into()],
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

fn run_support(
    points: &[(f32, f32)],
    angle: f64,
    line_width: f64,
) -> Result<Vec<slicer_ir::ExtrusionPath3D>, slicer_sdk::error::ModuleError> {
    let config = config(angle, line_width);
    let module = TraditionalSupport::from_config(&config).unwrap();
    let paint = paint_with_plan(points);
    let mut output = SupportOutputBuilder::new();
    module.run_support(
        0,
        &[region(points)],
        &paint,
        &mut output,
        &mut slicer_sdk::LayerCollectionBuilder::new(),
        &config,
    )?;
    Ok(output
        .interface_paths()
        .iter()
        .map(|(path, _)| path.clone())
        .collect())
}

#[test]
fn scan_starts_at_rotated_bbox_min() {
    let paths = run_support(
        &[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)],
        0.0,
        0.4,
    )
    .unwrap();
    assert!(!paths.is_empty());
    assert!(paths[0].points[0].y.abs() < 0.001);
}

#[test]
fn crossing_vertex_contributes_one_intersection() {
    let paths = run_support(
        &[(0.0, -4.0), (5.0, 0.0), (10.0, 6.0), (0.0, 6.0)],
        0.0,
        0.4,
    )
    .unwrap();
    let crossing = paths
        .iter()
        .find(|path| path.points[0].y.abs() < 0.001)
        .expect("visited scan line at crossing vertex");
    // Interface roles fill at canonical support_angle + 90° (packet 16), so the
    // scan line through the crossing vertex is vertical; its span runs along Y.
    let span = (crossing.points[1].x - crossing.points[0].x)
        .hypot(crossing.points[1].y - crossing.points[0].y);
    assert!(
        span > 4.9,
        "crossing vertex scan span {span} must be full width"
    );
}

#[test]
fn fill_phase_is_translation_invariant() {
    let base = run_support(
        &[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)],
        27.0,
        0.4,
    )
    .unwrap();
    let shifted = run_support(
        &[(3.0, 2.0), (13.0, 2.0), (13.0, 12.0), (3.0, 12.0)],
        27.0,
        0.4,
    )
    .unwrap();
    assert_eq!(base.len(), shifted.len());
    for (a, b) in base.iter().zip(shifted.iter()) {
        for (pa, pb) in a.points.iter().zip(b.points.iter()) {
            assert!((pb.x - pa.x - 3.0).abs() < 0.001);
            assert!((pb.y - pa.y - 2.0).abs() < 0.001);
        }
    }
}

#[test]
fn zero_length_span_is_dropped() {
    let paths = run_support(&[(5.0, 0.0), (0.0, 10.0), (10.0, 10.0)], 0.0, 0.4).unwrap();
    assert!(paths.iter().all(|path| {
        (path.points[0].x - path.points[1].x).abs() + (path.points[0].y - path.points[1].y).abs()
            > 0.0
    }));
    assert!(paths[0].points[0].y > 0.0);
}

/// P29 (ticket 36): canonical auto (`Flow::support_material_flow`) — a zero
/// `line_width` (Orca's auto `0`) resolves to the nozzle diameter instead of
/// erroring, so the run succeeds and every path is nozzle-wide.
#[test]
fn zero_line_width_resolves_to_nozzle_auto() {
    let paths = run_support(
        &[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)],
        0.0,
        0.0,
    )
    .expect("zero line width is auto, not an error");
    assert!(!paths.is_empty());
    assert!(paths.iter().all(|path| path
        .points
        .iter()
        .all(|point| (point.width - 0.4).abs() < 0.001)));
}
