//! Packet 48 (`_48(b)`): counterbore hole bridging in
//! `PrePass::ShellClassification` (`PrePass::ShellClassification` ->
//! `classify_counterbore_bridges_in_slices`).
//!
//! Fixtures are two-layer hand-built `SliceIR`s committed through the real
//! `commit_shell_classification_builtin` entry point:
//!
//! * Stepped-hole fixture: layer 0 is a 20 x 20 slab with a 12 mm square
//!   cavity; layer 1 is a 20 x 20 slab with a 6 mm centered through-hole whose
//!   wall sits over the cavity air. The unsupported area is the 12/6 ring
//!   (108 mm²), already classified by `classify_unsupported_bridges_in_slices`.
//! * Supported-hole fixture: layer 0 contains a ring covering the 6 mm hole's
//!   wall band (3..4 mm) and an outer ring (5..10 mm); layer 1's unsupported
//!   area is the 5/4 ring (36 mm²), so the hole wall is supported.
//! * Hole-free overhang fixture: layer 1 is a 20 x 10 ledge extending 20 mm
//!   past layer 0's 10 x 10 pillar; no holes anywhere.

#![allow(missing_docs)]

use std::sync::Arc;

use slicer_ir::{
    point_in_expolygon_units, ActiveRegion, ConfigValue, ExPolygon, GlobalLayer, LayerPlanIR,
    MeshIR, Point2, Polygon, RegionKey, RegionMapIR, RegionPlan, ResolvedConfig, SliceIR,
    SlicedRegion, CURRENT_SLICE_IR_SCHEMA_VERSION,
};
use slicer_runtime::{commit_shell_classification_builtin, Blackboard};

const OBJECT: &str = "counterbore-obj";

fn rect_mm(x0: f32, y0: f32, x1: f32, y1: f32) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(x0, y0),
                Point2::from_mm(x1, y0),
                Point2::from_mm(x1, y1),
                Point2::from_mm(x0, y1),
            ],
        },
        holes: Vec::new(),
    }
}

/// Axis-aligned rectangle with a centered square hole. Contour is CCW and
/// the hole ring CW so clipper2 NonZero treats it as a hole.
fn rect_with_hole_mm(x0: f32, y0: f32, x1: f32, y1: f32, h: f32) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(x0, y0),
                Point2::from_mm(x1, y0),
                Point2::from_mm(x1, y1),
                Point2::from_mm(x0, y1),
            ],
        },
        holes: vec![Polygon {
            points: vec![
                Point2::from_mm(-h, -h),
                Point2::from_mm(-h, h),
                Point2::from_mm(h, h),
                Point2::from_mm(h, -h),
            ],
        }],
    }
}

fn area_mm2(polygons: &[ExPolygon]) -> f64 {
    polygons
        .iter()
        .map(slicer_core::polygon_ops::expolygon_area)
        .sum::<f64>()
        / 1.0e8
}

fn covered(polygons: &[ExPolygon], x_mm: f32, y_mm: f32) -> bool {
    let p = Point2::from_mm(x_mm, y_mm);
    polygons
        .iter()
        .any(|poly| point_in_expolygon_units(poly, p.x, p.y))
}

fn plan(layers: u32) -> LayerPlanIR {
    LayerPlanIR {
        global_layers: (0..layers)
            .map(|index| GlobalLayer {
                index,
                z: 0.2 * (index + 1) as f32,
                active_regions: vec![ActiveRegion {
                    object_id: OBJECT.to_owned(),
                    effective_layer_height: 0.2,
                    ..ActiveRegion::default()
                }],
                ..GlobalLayer::default()
            })
            .collect(),
        ..LayerPlanIR::default()
    }
}

fn run_config(mode: Option<&str>) -> ResolvedConfig {
    let mut config = ResolvedConfig {
        line_width: 0.4,
        top_shell_layers: 1,
        bottom_shell_layers: 1,
        ..ResolvedConfig::default()
    };
    if let Some(mode) = mode {
        config.extensions.insert(
            "counterbore_hole_bridging".to_owned(),
            ConfigValue::String(mode.to_owned()),
        );
    }
    config
}

fn region_map(layers: u32, mode: Option<&str>) -> RegionMapIR {
    let mut region_map = RegionMapIR::default();
    let config = region_map.intern_config(run_config(mode));
    for global_layer_index in 0..layers {
        region_map.entries.insert(
            RegionKey {
                global_layer_index,
                object_id: OBJECT.to_owned(),
                region_id: 0,
                variant_chain: Vec::new(),
            },
            RegionPlan {
                config,
                ..RegionPlan::default()
            },
        );
    }
    region_map
}

/// Run the real `PrePass::ShellClassification` over committed two-layer slices.
fn classify(
    mode: Option<&str>,
    layers: &[Vec<ExPolygon>],
    uncompensated: &[Option<Vec<ExPolygon>>],
) -> Vec<SliceIR> {
    assert_eq!(layers.len(), uncompensated.len());
    let slices: Vec<SliceIR> = layers
        .iter()
        .enumerate()
        .map(|(index, polygons)| SliceIR {
            schema_version: CURRENT_SLICE_IR_SCHEMA_VERSION,
            global_layer_index: index as u32,
            z: 0.2 * (index + 1) as f32,
            regions: vec![SlicedRegion {
                object_id: OBJECT.to_owned(),
                region_id: 0,
                polygons: polygons.clone(),
                infill_areas: polygons.clone(),
                effective_layer_height: 0.2,
                uncompensated_polygons: uncompensated[index].clone(),
                ..SlicedRegion::default()
            }],
        })
        .collect();
    let mut bb = Blackboard::new(Arc::new(MeshIR::default()), layers.len());
    bb.commit_layer_plan(Arc::new(plan(layers.len() as u32)))
        .expect("layer plan");
    bb.commit_region_map(Arc::new(region_map(layers.len() as u32, mode)))
        .expect("region map");
    bb.commit_slice_ir(Arc::new(slices)).expect("slice ir");
    commit_shell_classification_builtin(&mut bb).expect("PrePass::ShellClassification");
    bb.slice_ir().expect("slice ir").as_ref().clone()
}

fn region(slices: &[SliceIR], layer: usize) -> &SlicedRegion {
    &slices[layer].regions[0]
}

fn stepped_layers() -> Vec<Vec<ExPolygon>> {
    vec![
        vec![rect_with_hole_mm(-10.0, -10.0, 10.0, 10.0, 6.0)],
        vec![rect_with_hole_mm(-10.0, -10.0, 10.0, 10.0, 3.0)],
    ]
}

// ---------------------------------------------------------------------------
// AC-3: sacrificiallayer fills the unsupported hole interior
// ---------------------------------------------------------------------------

#[test]
fn counterbore_filled_authors_hole_interior_as_bridge() {
    let layers = stepped_layers();
    let none = classify(Some("none"), &layers, &[None, None]);
    let filled = classify(Some("sacrificiallayer"), &layers, &[None, None]);

    // Precondition: the normal classifier sees only the 12/6 rim (108 mm²),
    // never the 6 x 6 hole interior.
    let rim = area_mm2(&region(&none, 1).bridge_areas);
    assert!(
        (rim - 108.0).abs() < 1.0,
        "fixture precondition: normal bridge rim should be 108 mm², got {rim:.3}"
    );
    assert!(
        !covered(&region(&none, 1).bridge_areas, 0.0, 0.0),
        "fixture precondition: none mode leaves the hole center uncovered"
    );

    let filled_region = region(&filled, 1);
    assert!(filled_region.is_bridge, "filled mode must set is_bridge");
    assert!(
        covered(&filled_region.bridge_areas, 0.0, 0.0),
        "sacrificiallayer bridge_areas must span the unsupported hole interior \
         (center not covered; area {:.3} mm²)",
        area_mm2(&filled_region.bridge_areas)
    );
    let filled_area = area_mm2(&filled_region.bridge_areas);
    assert!(
        filled_area > rim + 30.0,
        "sacrificiallayer must add the hole interior + anchor band beyond the \
         {rim:.3} mm² rim, got {filled_area:.3} mm²"
    );
    // `update_external_bridge_orientation` runs after this pass and picks up
    // the authored counterbore spans.
    let orientation = filled_region.bridge_orientation_deg;
    assert!(
        orientation.is_finite() && (0.0..=180.0).contains(&orientation),
        "bridge_orientation_deg must be computed for counterbore spans, got {orientation}"
    );
}

// ---------------------------------------------------------------------------
// AC-4: partiallybridge leaves the hole interior open
// ---------------------------------------------------------------------------

#[test]
fn counterbore_partial_leaves_hole_interior_unbridged() {
    let layers = stepped_layers();
    let none = classify(Some("none"), &layers, &[None, None]);
    let filled = classify(Some("sacrificiallayer"), &layers, &[None, None]);
    let partial = classify(Some("partiallybridge"), &layers, &[None, None]);

    let none_region = region(&none, 1);
    let partial_region = region(&partial, 1);
    let filled_region = region(&filled, 1);

    assert!(
        partial_region.is_bridge,
        "partiallybridge must set is_bridge"
    );
    assert!(
        !covered(&partial_region.bridge_areas, 0.0, 0.0),
        "partiallybridge must leave the unsupported hole center open (area {:.3} mm²)",
        area_mm2(&partial_region.bridge_areas)
    );
    let partial_area = area_mm2(&partial_region.bridge_areas);
    let filled_area = area_mm2(&filled_region.bridge_areas);
    let none_area = area_mm2(&none_region.bridge_areas);
    assert!(
        partial_area > 0.0 && partial_area < filled_area,
        "partiallybridge ({partial_area:.3} mm²) must be strictly smaller than \
         sacrificiallayer ({filled_area:.3} mm²) and non-empty"
    );
    // Partial bridging anchors into the supported rim, so it adds at most a
    // bounded band over the normal rim rather than filling the whole cavity.
    assert!(
        partial_area < none_area + 60.0,
        "partiallybridge must stay anchored near the rim ({partial_area:.3} mm² \
         vs none {none_area:.3} mm²)"
    );
}

// ---------------------------------------------------------------------------
// AC-5: supported hole is preserved
// ---------------------------------------------------------------------------

#[test]
fn counterbore_supported_hole_remains_open() {
    // Layer 0 covers the 6 mm hole wall band (ring 3..4 mm) and an outer ring
    // (5..10 mm). Layer 1's unsupported area is the 5/4 ring around the hole.
    let inner_ring = {
        let mut poly = rect_with_hole_mm(-4.0, -4.0, 4.0, 4.0, 3.0);
        // Keep the hole ring CW (already constructed by the helper).
        poly.contour = rect_mm(-4.0, -4.0, 4.0, 4.0).contour;
        poly
    };
    let outer_ring = rect_with_hole_mm(-10.0, -10.0, 10.0, 10.0, 5.0);
    let layers = vec![
        vec![inner_ring, outer_ring],
        vec![rect_with_hole_mm(-10.0, -10.0, 10.0, 10.0, 3.0)],
    ];
    let filled = classify(Some("sacrificiallayer"), &layers, &[None, None]);
    let supported = region(&filled, 1);
    assert!(
        !supported.bridge_areas.is_empty(),
        "fixture precondition: the unsupported 5/4 ring must be bridged"
    );
    assert!(
        !covered(&supported.bridge_areas, 0.0, 0.0),
        "a hole whose wall overlaps lower_slices must stay open in sacrificiallayer"
    );
}

// ---------------------------------------------------------------------------
// AC-6: un-EFC reference footprint respected
// ---------------------------------------------------------------------------

#[test]
fn counterbore_respects_uncompensated_footprint() {
    let layer0_polygons = vec![rect_with_hole_mm(-9.8, -9.8, 9.8, 9.8, 6.2)];
    let layer0_uncompensated = Some(vec![rect_mm(-10.0, -10.0, 10.0, 10.0)]);
    let layer1 = vec![rect_with_hole_mm(-10.0, -10.0, 10.0, 10.0, 3.0)];

    // With the reference footprint, layer 1 is fully supported: no counterbore
    // bridge may be authored.
    let with_footprint = classify(
        Some("sacrificiallayer"),
        &[layer0_polygons.clone(), layer1.clone()],
        &[layer0_uncompensated.clone(), None],
    );
    let with_region = region(&with_footprint, 1);
    assert!(
        !with_region.is_bridge && with_region.bridge_areas.is_empty(),
        "with uncompensated_polygons the footprint covers layer 1, got {:.3} mm² bridge",
        area_mm2(&with_region.bridge_areas)
    );

    // Control: dropping the reference footprint lets the compensated layer-0
    // cavity trigger the counterbore bridge on the same layer 1.
    let without_footprint = classify(
        Some("sacrificiallayer"),
        &[layer0_polygons, layer1],
        &[None, None],
    );
    let without_region = region(&without_footprint, 1);
    assert!(
        without_region.is_bridge && covered(&without_region.bridge_areas, 0.0, 0.0),
        "control: without the footprint the compensated cavity must trigger a \
         counterbore bridge covering the hole center, got {:.3} mm²",
        area_mm2(&without_region.bridge_areas)
    );
}
