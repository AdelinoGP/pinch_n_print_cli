//! Packet `orca-feature-gaps_73` AC-6 / AC-8 runtime tests:
//! `PrePass::ShellClassification` top-surface expansion, Pass-2 propagation,
//! per-object isolation, and the five-way fill partition invariant.

use std::sync::Arc;

use slicer_core::polygon_ops::{difference, expolygon_area, intersection, union};
use slicer_ir::{
    ConfigValue, ExPolygon, ObjectId, PerimeterIR, PerimeterRegion, Point2, Polygon, RegionKey,
    RegionMapIR, RegionPlan, ResolvedConfig, SliceIR, SlicedRegion,
    CURRENT_SLICE_IR_SCHEMA_VERSION,
};
use slicer_runtime::region_partition::sync_perimeter_infill_areas_into_slice;
use slicer_runtime::{commit_shell_classification_builtin, Blackboard, LayerArena};

const LAYER_HEIGHT_MM: f32 = 0.2;
const LEDGE_INDEX: u32 = 24; // z = 5.0 mm (last layer of the 60x60 base)
const LAYER_COUNT: u32 = 50;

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
        holes: vec![],
    }
}

fn square_centered(half: f32) -> ExPolygon {
    rect_mm(-half, -half, half, half)
}

fn area_mm2(polys: &[ExPolygon]) -> f64 {
    polys.iter().map(expolygon_area).sum::<f64>() / 1e8
}

fn config(expansion: f64, only_one_wall_top: bool) -> ResolvedConfig {
    let mut extensions = std::collections::BTreeMap::new();
    extensions.insert(
        "top_surface_expansion".to_string(),
        ConfigValue::Float(expansion),
    );
    extensions.insert(
        "top_surface_expansion_margin".to_string(),
        ConfigValue::Float(0.0),
    );
    extensions.insert(
        "only_one_wall_top".to_string(),
        ConfigValue::Bool(only_one_wall_top),
    );
    ResolvedConfig {
        top_shell_layers: 3,
        bottom_shell_layers: 3,
        wall_loops: 3,
        line_width: 0.4,
        sparse_infill_density: 20.0,
        minimum_sparse_infill_area: 0.0,
        extensions,
        ..Default::default()
    }
}

/// Stepped-top solid: 60x60 mm base up to z = 5.0 mm (layer index 24), then a
/// 54x54 mm column to z = 10.0 mm. Two objects A and B share the geometry so
/// per-object config isolation is observable.
fn stepped_blackboard(expansion_a: f64, expansion_b: f64, only_one_wall_top: bool) -> Blackboard {
    let objects = ["obj-A", "obj-B"];
    let mut slices = Vec::new();
    for index in 0..LAYER_COUNT {
        let half = if index <= LEDGE_INDEX { 30.0 } else { 27.0 };
        let mut slice = SliceIR {
            schema_version: CURRENT_SLICE_IR_SCHEMA_VERSION,
            global_layer_index: index,
            z: LAYER_HEIGHT_MM * (index + 1) as f32,
            regions: Vec::new(),
        };
        for object_id in objects {
            slice.regions.push(SlicedRegion {
                object_id: object_id.to_string(),
                region_id: 0,
                polygons: vec![square_centered(half)],
                infill_areas: vec![square_centered(half)],
                effective_layer_height: LAYER_HEIGHT_MM,
                ..Default::default()
            });
        }
        slices.push(slice);
    }

    let mut region_map = RegionMapIR::default();
    let config_a = region_map.intern_config(config(expansion_a, only_one_wall_top));
    let config_b = region_map.intern_config(config(expansion_b, only_one_wall_top));
    for index in 0..LAYER_COUNT {
        for (object_id, config_id) in [("obj-A", config_a), ("obj-B", config_b)] {
            region_map.entries.insert(
                RegionKey {
                    global_layer_index: index,
                    object_id: object_id.to_string(),
                    region_id: 0,
                    variant_chain: Vec::new(),
                },
                RegionPlan {
                    config: config_id,
                    ..Default::default()
                },
            );
        }
    }

    let mut bb = Blackboard::new(Arc::new(Default::default()), LAYER_COUNT as usize);
    bb.commit_region_map(Arc::new(region_map))
        .expect("commit region map");
    bb.commit_slice_ir(Arc::new(slices))
        .expect("commit slice IR");
    commit_shell_classification_builtin(&mut bb).expect("shell classification");
    bb
}

fn region_at<'a>(bb: &'a Blackboard, layer_index: u32, object_id: &str) -> &'a SlicedRegion {
    bb.slice_ir()
        .expect("classified slices")
        .iter()
        .find(|slice| slice.global_layer_index == layer_index)
        .unwrap_or_else(|| panic!("layer {layer_index} present"))
        .regions
        .iter()
        .find(|region| region.object_id == object_id)
        .unwrap_or_else(|| panic!("region for {object_id} present"))
}

#[test]
fn top_surface_expansion_shell_classification() {
    // Baseline: both objects with expansion 0.0.
    let baseline = stepped_blackboard(0.0, 0.0, true);
    let base_ledge = region_at(&baseline, LEDGE_INDEX, "obj-A");
    let base_ledge_area = area_mm2(&base_ledge.top_solid_fill);
    assert!(base_ledge_area > 0.0, "baseline ledge top fill non-empty");

    // A expands by 2.0 mm; B stays at 0.0 (per-object override isolation).
    let expanded = stepped_blackboard(2.0, 0.0, true);
    let a_ledge = region_at(&expanded, LEDGE_INDEX, "obj-A");
    let b_ledge = region_at(&expanded, LEDGE_INDEX, "obj-B");
    assert_eq!(a_ledge.top_shell_index, Some(0));
    assert_eq!(b_ledge.top_shell_index, Some(0));

    let a_ledge_area = area_mm2(&a_ledge.top_solid_fill);
    let b_ledge_area = area_mm2(&b_ledge.top_solid_fill);
    assert!(
        a_ledge_area > base_ledge_area + 1.0,
        "expansion 2.0 must increase ledge top_solid_fill area: {} vs baseline {}",
        a_ledge_area,
        base_ledge_area
    );
    assert!(
        (b_ledge_area - base_ledge_area).abs() < 1e-3,
        "object B (expansion 0.0) must remain unchanged: {} vs {}",
        b_ledge_area,
        base_ledge_area
    );
    assert!(
        a_ledge.internal_solid_fill.is_empty(),
        "depth-0 internal_solid_fill must exclude the expanded exposed top"
    );

    // Pass-2 propagation into z = 4.8 (depth 1) and z = 4.6 (depth 2).
    for (index, depth, label) in [
        (LEDGE_INDEX - 1, 1u8, "z=4.8"),
        (LEDGE_INDEX - 2, 2u8, "z=4.6"),
    ] {
        let a_layer = region_at(&expanded, index, "obj-A");
        let b_layer = region_at(&expanded, index, "obj-B");
        let base_layer = region_at(&baseline, index, "obj-A");
        assert_eq!(
            a_layer.top_shell_index,
            Some(depth),
            "{label} must be top-shell depth {depth}"
        );
        let a_area = area_mm2(&a_layer.top_solid_fill);
        let b_area = area_mm2(&b_layer.top_solid_fill);
        let base_area = area_mm2(&base_layer.top_solid_fill);
        assert!(
            a_area > b_area + 1.0,
            "expanded shadow must propagate to {label}: {a_area} vs {b_area}"
        );
        assert!(
            (b_area - base_area).abs() < 1e-3,
            "object B shadow must stay unchanged at {label}: {b_area} vs {base_area}"
        );
        assert!(
            difference(&a_layer.internal_solid_fill, &a_layer.top_solid_fill).is_empty(),
            "the shell-band marker in internal_solid_fill must stay within top_solid_fill at {label}"
        );
    }
}

#[test]
fn top_surface_expansion_partition_invariant() {
    let bb = stepped_blackboard(2.0, 0.0, true);
    let classified = region_at(&bb, LEDGE_INDEX, "obj-A").clone();
    let expanded_top_area = area_mm2(&classified.top_solid_fill);
    assert!(
        expanded_top_area > 0.0,
        "classified ledge must carry non-empty expanded top_solid_fill"
    );

    // Inject disjoint bridge/bottom/internal patches inside the central hole of
    // the expanded top ring so all five buckets are populated and the
    // pairwise-disjointness assertion is non-vacuous.
    let mut region = classified;
    region.bridge_areas = vec![rect_mm(-1.0, -1.0, 1.0, 1.0)];
    region.bottom_solid_fill = vec![rect_mm(2.0, -1.0, 4.0, 1.0)];
    region.internal_solid_fill = vec![rect_mm(-4.0, -1.0, -2.0, 1.0)];

    let slice = SliceIR {
        schema_version: CURRENT_SLICE_IR_SCHEMA_VERSION,
        global_layer_index: LEDGE_INDEX,
        z: LAYER_HEIGHT_MM * (LEDGE_INDEX + 1) as f32,
        regions: vec![region],
    };
    let wall_inset = square_centered(30.0);
    let perimeter = PerimeterIR {
        schema_version: slicer_ir::SemVer {
            major: 1,
            minor: 0,
            patch: 0,
        },
        global_layer_index: LEDGE_INDEX,
        regions: vec![PerimeterRegion {
            object_id: ObjectId::from("obj-A"),
            region_id: 0,
            walls: Vec::new(),
            infill_areas: vec![wall_inset.clone()],
            ..Default::default()
        }],
    };
    let mut arena = LayerArena::new();
    arena.set_slice(slice).expect("stage slice");
    arena.set_perimeter(perimeter).expect("stage perimeter");
    sync_perimeter_infill_areas_into_slice(&mut arena, LEDGE_INDEX).expect("partition fills");
    let partitioned_slice = arena.slice().expect("partitioned slice");
    let partitioned = &partitioned_slice.regions[0];

    let buckets = [
        ("bridge_areas", &partitioned.bridge_areas),
        ("bottom_solid_fill", &partitioned.bottom_solid_fill),
        ("top_solid_fill", &partitioned.top_solid_fill),
        ("internal_solid_fill", &partitioned.internal_solid_fill),
        ("sparse_infill_area", &partitioned.sparse_infill_area),
    ];
    for (name, bucket) in buckets {
        assert!(
            !bucket.is_empty(),
            "{name} must be non-empty in the five-way partition fixture"
        );
    }
    assert!(
        area_mm2(&partitioned.top_solid_fill) > 0.0,
        "partitioned top_solid_fill must remain non-empty"
    );
    for i in 0..buckets.len() {
        for j in (i + 1)..buckets.len() {
            let (name_a, a) = buckets[i];
            let (name_b, b) = buckets[j];
            assert!(
                intersection(a, b).is_empty(),
                "{name_a} and {name_b} must be pairwise disjoint"
            );
        }
    }
    let all: Vec<ExPolygon> = buckets
        .iter()
        .flat_map(|(_, bucket)| bucket.iter().cloned())
        .collect();
    let bucket_union = union(&all, &[]);
    assert!(
        difference(std::slice::from_ref(&wall_inset), &bucket_union).is_empty(),
        "the five disjoint buckets must cover the wall inset"
    );
    assert!(
        difference(&bucket_union, std::slice::from_ref(&wall_inset)).is_empty(),
        "the five buckets must stay inside the wall inset"
    );
}
