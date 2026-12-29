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

use std::collections::HashMap;
use std::sync::Arc;

use infill_linker::InfillLinker;
use rectilinear_infill::RectilinearInfill;
use slicer_core::polygon_ops::{difference, intersection, offset, union, OffsetJoinType};
use slicer_ir::{
    point_in_expolygon_units, ActiveRegion, ConfigValue, ConfigView, ExPolygon, ExtrusionPath3D,
    ExtrusionRole, GlobalLayer, InfillRegion, LayerPlanIR, MeshIR, PerimeterIR, PerimeterRegion,
    Point2, Polygon, RegionKey, RegionMapIR, RegionPlan, ResolvedConfig, SliceIR, SlicedRegion,
    CURRENT_SLICE_IR_SCHEMA_VERSION,
};
use slicer_runtime::region_partition::sync_perimeter_infill_areas_into_slice;
use slicer_runtime::{commit_shell_classification_builtin, Blackboard, LayerArena};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::{PerimeterRegionView, SliceRegionView};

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

// ---------------------------------------------------------------------------
// Interior-solid union seam regression
// ---------------------------------------------------------------------------

fn stepped_config() -> ResolvedConfig {
    let mut config = ResolvedConfig {
        line_width: 0.42,
        top_shell_layers: 4,
        bottom_shell_layers: 4,
        sparse_infill_density: 20.0,
        minimum_sparse_infill_area: 0.0,
        ..ResolvedConfig::default()
    };
    config
        .extensions
        .insert("outer_wall_line_width".to_owned(), ConfigValue::Float(0.42));
    config
        .extensions
        .insert("inner_wall_line_width".to_owned(), ConfigValue::Float(0.45));
    config.extensions.insert(
        "sparse_infill_line_width".to_owned(),
        ConfigValue::Float(0.45),
    );
    config
}

/// Classify a stack of layers through the real `PrePass::ShellClassification`
/// entry point with an explicit config (unlike `classify`, which uses the
/// two-layer counterbore helper config).
fn classify_with_config(layers: &[Vec<ExPolygon>], config: ResolvedConfig) -> Vec<SliceIR> {
    let count = layers.len();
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
                ..SlicedRegion::default()
            }],
        })
        .collect();
    let mut region_map = RegionMapIR::default();
    let config_id = region_map.intern_config(config);
    for index in 0..count {
        region_map.entries.insert(
            RegionKey {
                global_layer_index: index as u32,
                object_id: OBJECT.to_owned(),
                region_id: 0,
                variant_chain: Vec::new(),
            },
            RegionPlan {
                config: config_id,
                ..RegionPlan::default()
            },
        );
    }
    let mut bb = Blackboard::new(Arc::new(MeshIR::default()), count);
    bb.commit_layer_plan(Arc::new(plan(count as u32)))
        .expect("layer plan");
    bb.commit_region_map(Arc::new(region_map))
        .expect("region map");
    bb.commit_slice_ir(Arc::new(slices)).expect("slice ir");
    commit_shell_classification_builtin(&mut bb).expect("PrePass::ShellClassification");
    bb.slice_ir().expect("slice ir").as_ref().clone()
}

fn fill_link_config() -> ConfigView {
    let entries = HashMap::from([
        ("sparse_infill_density".to_owned(), ConfigValue::Float(20.0)),
        ("fill_multiline".to_owned(), ConfigValue::Int(1)),
        ("infill_direction".to_owned(), ConfigValue::Float(0.0)),
        ("line_width".to_owned(), ConfigValue::Float(0.42)),
        ("nozzle_diameter".to_owned(), ConfigValue::Float(0.4)),
        ("bridge_line_width".to_owned(), ConfigValue::Float(0.0)),
        (
            "initial_layer_line_width".to_owned(),
            ConfigValue::Float(0.0),
        ),
        ("top_surface_line_width".to_owned(), ConfigValue::Float(0.0)),
        (
            "internal_solid_infill_line_width".to_owned(),
            ConfigValue::Float(0.0),
        ),
        (
            "sparse_infill_line_width".to_owned(),
            ConfigValue::Float(0.0),
        ),
        ("bridge_density".to_owned(), ConfigValue::Float(1.0)),
        ("bridge_speed".to_owned(), ConfigValue::Float(25.0)),
        ("bridge_flow".to_owned(), ConfigValue::Float(1.0)),
        ("thick_bridges".to_owned(), ConfigValue::Bool(false)),
        (
            "internal_bridge_density".to_owned(),
            ConfigValue::Float(1.0),
        ),
        ("internal_bridge_flow".to_owned(), ConfigValue::Float(1.0)),
        (
            "thick_internal_bridges".to_owned(),
            ConfigValue::Bool(false),
        ),
        ("top_surface_speed".to_owned(), ConfigValue::Float(60.0)),
        (
            "internal_solid_infill_speed".to_owned(),
            ConfigValue::Float(60.0),
        ),
        ("sparse_infill_speed".to_owned(), ConfigValue::Float(60.0)),
        (
            "dont_filter_internal_bridges".to_owned(),
            ConfigValue::Bool(false),
        ),
        (
            "enable_extra_bridge_layer".to_owned(),
            ConfigValue::Bool(false),
        ),
        ("internal_bridge_angle".to_owned(), ConfigValue::Float(0.0)),
        ("infill_overlap".to_owned(), ConfigValue::Float(0.45)),
        ("infill_anchor_max".to_owned(), ConfigValue::Float(20.0)),
        ("infill_anchor".to_owned(), ConfigValue::Float(4.0)),
        ("layer_height".to_owned(), ConfigValue::Float(0.2)),
    ]);
    ConfigView::from_map(entries)
}

fn diagonal_segment_count(paths: &[ExtrusionPath3D]) -> usize {
    const AXIS_EPS_MM: f32 = 1.0e-4;
    let mut diagonals = 0;
    for path in paths {
        for pair in path.points.windows(2) {
            let dx = (pair[1].x - pair[0].x).abs();
            let dy = (pair[1].y - pair[0].y).abs();
            if dx > AXIS_EPS_MM && dy > AXIS_EPS_MM {
                diagonals += 1;
            }
        }
    }
    diagonals
}

/// Regression: on the stepped-counterbore model, layers 6–8 carry both a top
/// shell band propagated down from the exposed top and a bottom shell band
/// propagated up from the counterbore bridge. Before the fix `region_partition`
/// left those as two touching polygons in `top_solid_fill` / `bottom_solid_fill`,
/// so rectilinear-infill scanned each with its own adjusted grid and phase and
/// infill-linker stitched the seam with diagonal extruding moves. Canonical
/// `discover_vertical_shells` merges every interior shell band into one
/// `stInternalSolid` polygon; assert that here at the real partition → fill →
/// link stages: one clean internal polygon, one uniform scan-line grid, and
/// zero diagonal extruding moves.
#[test]
fn counterbore_interior_solid_shell_merge_produces_one_uniform_scan_grid() {
    // Ten 0.2 mm layers matching the stepped counterbore: lower five layers
    // have a 12 mm cavity (hole half-extent 6 mm), upper five a 6 mm
    // through-hole (hole half-extent 3 mm).
    let layers: Vec<Vec<ExPolygon>> = (0..10)
        .map(|index| {
            let hole_half = if index < 5 { 6.0 } else { 3.0 };
            vec![rect_with_hole_mm(-10.0, -10.0, 10.0, 10.0, hole_half)]
        })
        .collect();
    let classified = classify_with_config(&layers, stepped_config());

    // Pick the interior layer where top and bottom propagated shell bands meet.
    let (layer_index, classified_region) = classified
        .iter()
        .enumerate()
        .find_map(|(index, slice)| {
            let region = &slice.regions[0];
            let top = region.top_shell_index.filter(|depth| *depth >= 1);
            let bottom = region.bottom_shell_index.filter(|depth| *depth >= 1);
            (top.is_some()
                && bottom.is_some()
                && !region.top_solid_fill.is_empty()
                && !region.bottom_solid_fill.is_empty()
                && region.bridge_areas.is_empty())
            .then_some((index, region.clone()))
        })
        .expect("stepped-counterbore fixture must have a layer where both shell bands meet");

    // Fixture precondition: the two propagated bands genuinely touch/overlap
    // in the model and together span the wall inset. A regression where only
    // one band exists would make the seam assertion vacuous.
    let wall_inset = offset(&layers[layer_index], -0.96, OffsetJoinType::Miter, 0.0);
    let wall_area = area_mm2(&wall_inset);
    let merged_area = area_mm2(&union(
        &classified_region.top_solid_fill,
        &classified_region.bottom_solid_fill,
    ));
    assert!(
        wall_area > 100.0 && merged_area > 100.0,
        "fixture precondition: expected a substantial solid ring, got wall {wall_area:.3} mm², \
         classified shell union {merged_area:.3} mm²"
    );

    let perimeter = PerimeterRegion {
        object_id: OBJECT.to_owned(),
        region_id: 0,
        infill_areas: wall_inset,
        ..PerimeterRegion::default()
    };
    let perimeter_ir = PerimeterIR {
        schema_version: CURRENT_SLICE_IR_SCHEMA_VERSION,
        global_layer_index: layer_index as u32,
        regions: vec![perimeter.clone()],
    };
    let mut arena = LayerArena::new();
    arena
        .set_slice(classified[layer_index].clone())
        .expect("stage classified slice");
    arena.set_perimeter(perimeter_ir).expect("stage perimeter");
    sync_perimeter_infill_areas_into_slice(&mut arena, layer_index as u32)
        .expect("partition classified interior layer");

    let partition = arena.slice().expect("partitioned slice").regions[0].clone();
    assert!(
        partition.top_solid_fill.is_empty(),
        "non-exposed top shell band (depth {:?}) must leave top_solid_fill empty, got {:.3} mm²",
        partition.top_shell_index,
        area_mm2(&partition.top_solid_fill)
    );
    assert!(
        partition.bottom_solid_fill.is_empty(),
        "non-exposed bottom shell band (depth {:?}) must leave bottom_solid_fill empty, got {:.3} mm²",
        partition.bottom_shell_index,
        area_mm2(&partition.bottom_solid_fill)
    );
    assert!(
        partition.internal_solid_fill.len() == 1,
        "interior top+bottom shell bands must union into one clean internal-solid polygon, got {} polygons",
        partition.internal_solid_fill.len()
    );
    let internal_area = area_mm2(&partition.internal_solid_fill);
    assert!(
        (internal_area - wall_area).abs() < 0.05,
        "unioned internal-solid polygon must cover the wall inset ({wall_area:.3} mm²), got {internal_area:.3} mm²"
    );
    assert!(
        partition.bridge_areas.is_empty(),
        "fixture precondition: selected interior layer must carry no bridge claim"
    );

    let fill_config = fill_link_config();
    let held_claims = vec![
        "claim:top-fill".to_string(),
        "claim:bottom-fill".to_string(),
        "claim:bridge-fill".to_string(),
        "claim:sparse-fill".to_string(),
        "claim:internal-solid-fill".to_string(),
    ];
    let mut region_view =
        SliceRegionView::from_ir(&partition, classified[layer_index].z, held_claims);
    region_view.set_config(fill_config.clone());

    let fill = RectilinearInfill::from_config(&fill_config).expect("rectilinear config");
    let mut raw = InfillOutputBuilder::new();
    fill.run_infill(
        layer_index as u32,
        std::slice::from_ref(&region_view),
        &PaintRegionLayerView::new(layer_index as u32),
        &mut raw,
        &fill_config,
    )
    .expect("rectilinear fill over partitioned internal solid");

    let prior = vec![InfillRegion {
        object_id: partition.object_id.clone(),
        region_id: partition.region_id,
        sparse_infill: raw.sparse_paths().to_vec(),
        solid_infill: raw.solid_paths().to_vec(),
        ..Default::default()
    }];
    let mut perimeter_view = PerimeterRegionView::from_ir(&perimeter);
    perimeter_view.set_sparse_infill_area(partition.sparse_infill_area.clone());
    perimeter_view.set_top_solid_fill(partition.top_solid_fill.clone());
    perimeter_view.set_bottom_solid_fill(partition.bottom_solid_fill.clone());
    perimeter_view.set_internal_solid_fill(partition.internal_solid_fill.clone());
    perimeter_view.set_bridge_areas(partition.bridge_areas.clone());
    perimeter_view.set_config(fill_config.clone());

    let linker = InfillLinker::from_config(&fill_config).expect("linker config");
    let mut linked = InfillOutputBuilder::new();
    linker
        .run_infill_postprocess(
            layer_index as u32,
            &[perimeter_view],
            &prior,
            &mut linked,
            &fill_config,
        )
        .expect("infill-linker over partitioned internal solid");

    let internal_paths: Vec<ExtrusionPath3D> = linked
        .solid_paths()
        .iter()
        .filter(|path| path.role == ExtrusionRole::InternalSolidInfill && path.points.len() > 1)
        .cloned()
        .collect();
    assert!(
        !internal_paths.is_empty(),
        "expected InternalSolidInfill paths on the interior solid layer"
    );
    let diagonals = diagonal_segment_count(&internal_paths);
    assert!(
        diagonals == 0,
        "interior solid infill must have 0 diagonal cross-seam extruding moves, got {diagonals}"
    );

    // Uniform scan-line grid: every horizontal segment lies on the same single
    // arithmetic Y progression, so consecutive unique row spacings agree.
    let mut row_ys: Vec<f32> = Vec::new();
    for path in &internal_paths {
        for pair in path.points.windows(2) {
            if (pair[1].y - pair[0].y).abs() <= 1.0e-4 && (pair[1].x - pair[0].x).abs() > 1.0e-4 {
                row_ys.push(pair[0].y);
            }
        }
    }
    row_ys.sort_by(|a, b| a.partial_cmp(b).expect("finite row coordinate"));
    row_ys.dedup_by(|a, b| (*a - *b).abs() <= 1.0e-3);
    assert!(
        row_ys.len() >= 20,
        "expected a full scan-line grid over the interior solid ring, got {} rows",
        row_ys.len()
    );
    let spacings: Vec<f32> = row_ys.windows(2).map(|pair| pair[1] - pair[0]).collect();
    let min_spacing = spacings.iter().copied().fold(f32::INFINITY, f32::min);
    let max_spacing = spacings.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    assert!(
        max_spacing - min_spacing < 0.002,
        "interior solid infill must use one uniform scan-line grid; row spacings ranged \
         {min_spacing:.4}..{max_spacing:.4} mm across {} rows",
        row_ys.len()
    );
}

/// Regression: on the exposed counterbore layer (Z = 1.2 in the stepped
/// model), `bottom_solid_fill` and `bridge_areas` are classified by separate
/// openings; the bridge classifier trims the unsupported rim by its one-unit
/// safety offset, leaving a sub-micron frame after `bottom − bridge`. Without
/// the sliver filter a scan-line filler emits one full-width `Bottom surface`
/// bead along that zero-width frame. Assert the raw partition difference is a
/// tiny sliver and that `region_partition` drops it, leaving the bridge claim
/// as the only bottom-layer fill.
#[test]
fn counterbore_exposed_bottom_bridge_rim_leaves_no_degenerate_bottom_sliver() {
    let layers: Vec<Vec<ExPolygon>> = (0..10)
        .map(|index| {
            let hole_half = if index < 5 { 6.0 } else { 3.0 };
            vec![rect_with_hole_mm(-10.0, -10.0, 10.0, 10.0, hole_half)]
        })
        .collect();
    let classified = classify_with_config(&layers, stepped_config());
    let exposed_layer = &classified[5];
    let classified_region = &exposed_layer.regions[0];
    assert!(
        classified_region.bottom_shell_index == Some(0),
        "fixture precondition: layer 5 must carry the exposed bottom shell, got {:?}",
        classified_region.bottom_shell_index
    );
    assert!(
        !classified_region.bottom_solid_fill.is_empty()
            && !classified_region.bridge_areas.is_empty(),
        "fixture precondition: layer 5 must have both a bottom shell and a bridge rim"
    );

    let wall_inset = offset(&layers[5], -0.96, OffsetJoinType::Miter, 0.0);
    let raw_residual = difference(
        &intersection(&classified_region.bottom_solid_fill, &wall_inset),
        &classified_region.bridge_areas,
    );
    let residual_area = area_mm2(&raw_residual);
    assert!(
        (1.0e-5..0.05).contains(&residual_area),
        "fixture precondition: the uncompensated bottom-minus-bridge rim must be a \
         sub-micron sliver, got {residual_area:.6} mm²"
    );

    let perimeter = PerimeterRegion {
        object_id: OBJECT.to_owned(),
        region_id: 0,
        infill_areas: wall_inset,
        ..PerimeterRegion::default()
    };
    let perimeter_ir = PerimeterIR {
        schema_version: CURRENT_SLICE_IR_SCHEMA_VERSION,
        global_layer_index: exposed_layer.global_layer_index,
        regions: vec![perimeter],
    };
    let mut arena = LayerArena::new();
    arena
        .set_slice(exposed_layer.clone())
        .expect("stage classified exposed layer");
    arena.set_perimeter(perimeter_ir).expect("stage perimeter");
    sync_perimeter_infill_areas_into_slice(&mut arena, exposed_layer.global_layer_index)
        .expect("partition exposed counterbore layer");

    let partition = arena.slice().expect("partitioned slice").regions[0].clone();
    assert!(
        partition.bottom_solid_fill.is_empty(),
        "degenerate bottom-minus-bridge sliver must be dropped; got {} polygon(s), {:.6} mm²",
        partition.bottom_solid_fill.len(),
        area_mm2(&partition.bottom_solid_fill)
    );
    assert!(
        !partition.bridge_areas.is_empty(),
        "the bridge claim must remain after the sliver is dropped"
    );
}

// ---------------------------------------------------------------------------
// Issue 277 part 1: chbFilled sacrificial fill survives region_partition
// ---------------------------------------------------------------------------

/// Canonical `Layer::make_perimeters` extra-fill recovery: `process_no_bridge`
/// authors the sacrificial bridge outside the region's slice polygons (across
/// the cleared hole interior); `region_partition` must recover that part of
/// the bridge claim instead of clipping it away with the wall-inset
/// intersection, so the G-code bridge layer extrudes across the hole.
#[test]
fn counterbore_filled_bridge_survives_region_partition_into_hole_interior() {
    let layers = stepped_layers();
    let classified = classify(Some("sacrificiallayer"), &layers, &[None, None]);
    let region = &classified[1].regions[0];
    assert!(
        covered(&region.bridge_areas, 0.0, 0.0),
        "fixture precondition: sacrificiallayer bridge_areas must span the hole interior"
    );
    assert!(
        !region.polygons.is_empty(),
        "fixture precondition: the carved perimeter surface must keep the supported outer ring"
    );

    // The perimeter module generates its wall inset on the carved surface; the
    // hole interior is therefore outside `infill_areas` and outside
    // `slice_region.polygons`.
    let wall_inset = offset(&region.polygons, -0.9, OffsetJoinType::Miter, 0.0);
    assert!(
        !wall_inset.is_empty(),
        "fixture precondition: the carved outer ring must yield a wall inset"
    );
    let perimeter = PerimeterRegion {
        object_id: OBJECT.to_owned(),
        region_id: 0,
        infill_areas: wall_inset,
        ..PerimeterRegion::default()
    };
    let perimeter_ir = PerimeterIR {
        schema_version: CURRENT_SLICE_IR_SCHEMA_VERSION,
        global_layer_index: classified[1].global_layer_index,
        regions: vec![perimeter],
    };
    let mut arena = LayerArena::new();
    arena
        .set_slice(classified[1].clone())
        .expect("stage classified counterbore layer");
    arena.set_perimeter(perimeter_ir).expect("stage perimeter");
    sync_perimeter_infill_areas_into_slice(&mut arena, classified[1].global_layer_index)
        .expect("partition counterbore layer");

    let partition = arena.slice().expect("partitioned slice").regions[0].clone();
    assert!(
        covered(&partition.bridge_areas, 0.0, 0.0),
        "partitioned bridge_areas must preserve the sacrificial fill across the hole \
         center (area {:.3} mm²)",
        area_mm2(&partition.bridge_areas)
    );
    assert!(
        covered(&partition.bridge_areas, 2.5, 0.0),
        "sacrificial fill must cover the 3 mm hole interior up to the hole wall"
    );
    assert!(
        covered(&partition.bridge_areas, 4.5, 0.0),
        "sacrificial fill must still cover the unsupported 3..6 mm rim"
    );
    assert!(
        !covered(&partition.bridge_areas, 8.2, 0.0),
        "recovered bridge fill must stay off the supported outer ring"
    );
    assert!(
        !covered(&partition.sparse_infill_area, 0.0, 0.0),
        "sparse infill must not reclaim the hole interior"
    );
    assert!(
        area_mm2(&partition.bridge_areas) > 100.0,
        "recovered sacrificial bridge must keep the full span area, got {:.3} mm²",
        area_mm2(&partition.bridge_areas)
    );
}

// ---------------------------------------------------------------------------
// Issue 277 part 3: transition-layer surface carve removes floating hole walls
// ---------------------------------------------------------------------------

/// On the counterbore transition layer `process_no_bridge` removes the
/// unsupported span from the perimeter surface. `none` leaves the raw slice
/// (with its floating hole wall), while `partiallybridge` and `sacrificiallayer`
/// carve that span out so perimeters are generated on the supported ring and
/// relocate to the bridge-span boundary, matching OrcaSlicer 2.5.1.
#[test]
fn counterbore_transition_layer_carves_unsupported_hole_walls() {
    let layers = stepped_layers();
    let none = classify(Some("none"), &layers, &[None, None]);
    let partial = classify(Some("partiallybridge"), &layers, &[None, None]);
    let filled = classify(Some("sacrificiallayer"), &layers, &[None, None]);

    let none_region = region(&none, 1);
    let partial_region = region(&partial, 1);
    let filled_region = region(&filled, 1);

    // `none`: process_no_bridge returns early; the raw slice surface keeps the
    // 3..10 mm ring, so the 3 mm hole wall stays in the perimeter input.
    assert!(
        covered(&none_region.polygons, 3.2, 0.0)
            && covered(&none_region.polygons, 4.5, 0.0)
            && covered(&none_region.polygons, 8.0, 0.0),
        "fixture precondition: none mode must keep the raw hole-bearing slice surface"
    );

    for (mode, classified_region) in [
        ("partiallybridge", partial_region),
        ("sacrificiallayer", filled_region),
    ] {
        assert!(
            !covered(&classified_region.polygons, 3.2, 0.0),
            "{mode}: the unsupported inner hole wall must be carved out of the perimeter surface"
        );
        assert!(
            !covered(&classified_region.polygons, 4.5, 0.0),
            "{mode}: the unsupported 3..6 mm rim must be carved out of the perimeter surface"
        );
        assert!(
            covered(&classified_region.polygons, 8.0, 0.0),
            "{mode}: the supported outer ring must remain in the perimeter surface"
        );
    }

    let raw_area = area_mm2(&none_region.polygons);
    let filled_area = area_mm2(&filled_region.polygons);
    assert!(
        raw_area - filled_area > 50.0,
        "fixture precondition: sacrificiallayer carve must remove the unsupported \
         rim + hole area from the surface (raw {raw_area:.3} mm², carved {filled_area:.3} mm²)"
    );
}

// ---------------------------------------------------------------------------
// Issue 277 part 2: chbFilled fill counts as solid support for the layer above
// ---------------------------------------------------------------------------

/// Canonical `PrintObject::detect_surfaces_type` counts `chbFilled` sacrificial
/// fill as solid support for layers above. On a 3-layer fixture where layer 2
/// is solid over layer 1's 3 mm hole, the unsupported-bottom classifier would
/// mark that hole as a bridge site on layer 2 (as `none` does); with
/// `sacrificiallayer`, layer 1's sacrificial fill covers the hole and layer 2
/// must not treat it as unsupported air.
#[test]
fn counterbore_chbfilled_fill_supports_upper_layer_in_shell_classification() {
    let layers = vec![
        vec![rect_with_hole_mm(-10.0, -10.0, 10.0, 10.0, 6.0)],
        vec![rect_with_hole_mm(-10.0, -10.0, 10.0, 10.0, 3.0)],
        vec![rect_mm(-10.0, -10.0, 10.0, 10.0)],
    ];

    let none = classify(Some("none"), &layers, &[None, None, None]);
    let filled = classify(Some("sacrificiallayer"), &layers, &[None, None, None]);

    // Fixture precondition / control: without sacrificial bridging, the solid
    // layer above the 3 mm hole sees it as unsupported bottom and bridges it.
    assert!(
        covered(&region(&none, 2).bridge_areas, 0.0, 0.0),
        "control: none mode treats the hole under layer 2 as unsupported air"
    );
    assert!(
        covered(&region(&none, 1).bridge_areas, 4.5, 0.0),
        "control: none mode bridges the 3..6 mm rim on layer 1"
    );
    assert!(
        region(&none, 2).bottom_shell_index == Some(0),
        "control: none mode stamps layer 2 with an exposed bottom shell"
    );

    // With chbFilled sacrificial fill on layer 1, the layer above must count
    // that fill as solid support: no bridge claim, no bottom shell, no bottom
    // solid fill over the filled hole.
    let upper = region(&filled, 2);
    assert!(
        !covered(&upper.bridge_areas, 0.0, 0.0),
        "sacrificiallayer fill must clear the layer-above bridge claim over the hole"
    );
    assert!(
        !covered(&upper.bottom_solid_fill, 0.0, 0.0),
        "sacrificiallayer fill must clear the layer-above bottom solid fill over the hole"
    );
    assert!(
        upper.bottom_shell_index.is_none(),
        "sacrificiallayer fill must keep the layer above from classifying the filled hole as an exposed bottom"
    );
    assert!(
        covered(&region(&filled, 1).bridge_areas, 0.0, 0.0),
        "fixture precondition: the sacrificial fill itself still spans the hole on layer 1"
    );
}
