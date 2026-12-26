#![allow(missing_docs, dead_code)]

//! P93 AC-N2 — `RegionMappingError::CapExceeded::top_contributors[0]` must
//! name the worst-contributing `ObjectId` (highest cross-product entry count)
//! when the per-insert cap guard in `execute_region_mapping_inner` trips.
//!
//! Uses a small synthetic cap (5) — we never approach the real
//! `DEFAULT_REGION_MAP_CAP` (750_000) in tests because that would explode
//! memory. The diagnostic shape is identical regardless of cap magnitude, so
//! the test exercises the same code path that fires in production.

use std::collections::{BTreeMap, HashMap};

use slicer_core::algos::region_mapping::{
    execute_region_mapping_inner, RegionMappingError, RegionMappingPlanProjection,
};
use slicer_ir::{
    ActiveRegion, FacetPaintData, GlobalLayer, IndexedTriangleSet, LayerPlanIR, ModuleInvocation,
    ObjectConfig, ObjectMesh, PaintLayer, PaintSemantic, PaintValue, ResolvedConfig, SemVer,
    StageId, Transform3d,
};
use slicer_scheduler::region_split::AggregatedRegionSplitEntry;
use slicer_scheduler::RegionSplitValueType;

/// The cap diagnostic ranks contributors by entry count, not by name or by
/// insertion order.
#[test]
fn region_map_cap_exceeded_named_contributor() {
    // Two objects on one layer, inserted in `active_regions` order:
    //   - `obj_alpha` (inserted first, sorts first by name) paints 2 distinct
    //     Material values: 1 (empty chain) + 2 (single-element chains) = 3
    //     entries.
    //   - `obj_zeta` (inserted second, sorts last) paints 4 distinct values:
    //     1 + 4 = 5 entries.
    //   With cap = 7 the per-insert guard trips on the 8th entry, by which
    //   point alpha holds 3 entries and zeta 4. Ranking by contribution count
    //   puts zeta first; ranking by name or by insertion would put alpha first.
    let layer_plan = layer_plan_alpha_zeta();
    let aggregated = aggregated_region_split_material();
    let objects = vec![
        object_with_paint("obj_alpha", &[10, 11]),
        object_with_paint("obj_zeta", &[0, 1, 2, 3]),
    ];
    let stage_invocations: Vec<(StageId, Vec<ModuleInvocation>)> = Vec::new();
    let projection = RegionMappingPlanProjection {
        stage_invocations: &stage_invocations,
    };

    let err = execute_region_mapping_inner(
        &layer_plan,
        &projection,
        &BTreeMap::new(),
        &aggregated,
        &objects,
        None,
        /* cap = */ 7,
        // No layer-range authority: this fixture exercises the cap guard.
        None,
    )
    .expect_err("cross-product expansion must exceed cap of 7");

    match err {
        RegionMappingError::CapExceeded {
            top_contributors,
            cap,
            entry_count,
            ..
        } => {
            assert_eq!(cap, 7);
            assert_eq!(entry_count, 8, "the guard trips on the 8th entry");
            let ranked: Vec<(&str, usize, usize)> = top_contributors
                .iter()
                .map(|c| (c.object_id.as_str(), c.region_count, c.layer_count))
                .collect();
            assert_eq!(
                ranked,
                vec![("obj_zeta", 4, 1), ("obj_alpha", 3, 1)],
                "worst-contributing ObjectId must be FIRST element (AC-N2),                  ahead of an object that sorts and inserts earlier"
            );
        }
        other => panic!("expected CapExceeded, got {other:?}"),
    }
}

// ---- fixtures ----------------------------------------------------------

fn sv() -> SemVer {
    SemVer {
        major: 1,
        minor: 0,
        patch: 0,
    }
}

fn layer_plan_alpha_zeta() -> LayerPlanIR {
    LayerPlanIR {
        schema_version: sv(),
        global_layers: vec![
            // exhaustive: GlobalLayer fixture intentionally specifies every field.
            GlobalLayer {
                index: 0,
                z: 0.2,
                active_regions: vec![active_region("obj_alpha", 1), active_region("obj_zeta", 1)],
                has_nonplanar: false,
                is_sync_layer: false,
                is_raft: false,
            },
        ],
        object_participation: HashMap::new(),
    }
}

fn active_region(object_id: &str, region_id: u64) -> ActiveRegion {
    // exhaustive: ActiveRegion fixture intentionally specifies every field.
    ActiveRegion {
        object_id: object_id.to_string(),
        region_id,
        resolved_config: ResolvedConfig::default(),
        effective_layer_height: 0.2,
        nonplanar_shell: None,
        is_catchup_layer: false,
        catchup_z_bottom: 0.0,
        tool_index: 0,
    }
}

fn aggregated_region_split_material() -> BTreeMap<String, AggregatedRegionSplitEntry> {
    let mut m = BTreeMap::new();
    m.insert(
        "material".to_string(),
        AggregatedRegionSplitEntry {
            priority: 0,
            value_type: RegionSplitValueType::ToolIndex,
            declaring_modules: Vec::new(),
        },
    );
    m
}

fn object_with_paint(id: &str, tool_indices: &[u32]) -> ObjectMesh {
    let facet_values: Vec<Option<PaintValue>> = tool_indices
        .iter()
        .map(|&t| Some(PaintValue::ToolIndex(t)))
        .collect();
    // exhaustive: ObjectMesh fixture intentionally specifies every field.
    ObjectMesh {
        id: id.to_string(),
        mesh: IndexedTriangleSet::default(),
        transform: Transform3d {
            matrix: [
                1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
            ],
        },
        config: ObjectConfig {
            data: HashMap::new(),
        },
        modifier_volumes: Vec::new(),
        paint_data: Some(FacetPaintData {
            layers: vec![PaintLayer {
                semantic: PaintSemantic::Material,
                facet_values,
                strokes: Vec::new(),
            }],
        }),
        world_z_extent: None,
        ..Default::default()
    }
}
