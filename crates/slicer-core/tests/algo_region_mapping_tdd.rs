#![allow(missing_docs)]

use std::collections::{BTreeMap, HashSet};

use slicer_core::algos::region_mapping::{
    execute_region_mapping_inner, execute_region_mapping_with_cap, resolve_region_tool_index,
    RegionMappingError, RegionMappingPlanProjection, DEFAULT_REGION_MAP_CAP,
};
use slicer_ir::{
    is_modifier_namespace_id, ActiveRegion, ConfigValue, FacetPaintData, GlobalLayer,
    IndexedTriangleSet, LayerPlanIR, ObjectMesh, PaintLayer, PaintSemantic, PaintStroke,
    PaintValue, Point3, RegionKey, RegionMapIR, ResolvedConfig, SemVer,
};
use slicer_scheduler::manifest::RegionSplitValueType;
use slicer_scheduler::region_split::AggregatedRegionSplitEntry;

// ---- helpers ----------------------------------------------------------------

fn sv(major: u32, minor: u32, patch: u32) -> SemVer {
    SemVer {
        major,
        minor,
        patch,
    }
}

fn make_layer_plan() -> LayerPlanIR {
    // 2 layers, 2 objects ("obj_a", "obj_b"), 2 regions each → 4 active_regions per layer
    let mut plan = LayerPlanIR {
        schema_version: sv(1, 0, 0),
        global_layers: Vec::new(),
        object_participation: Default::default(),
    };

    for layer_idx in 0u32..2 {
        let mut active_regions = Vec::new();
        for obj_id in &["obj_a", "obj_b"] {
            for region_id in 0u64..2 {
                active_regions.push(ActiveRegion {
                    object_id: obj_id.to_string(),
                    region_id,
                    resolved_config: ResolvedConfig::default(),
                    effective_layer_height: 0.2,
                    catchup_z_bottom: 0.0,
                    tool_index: 0,
                    ..Default::default()
                });
            }
        }
        plan.global_layers.push(GlobalLayer {
            index: layer_idx,
            z: layer_idx as f32 * 0.2,
            active_regions,
            has_nonplanar: false,
            ..Default::default()
        });
    }
    plan
}

fn no_objects() -> Vec<ObjectMesh> {
    Vec::new()
}

fn no_paint_configs() -> BTreeMap<PaintSemantic, ResolvedConfig> {
    BTreeMap::new()
}

fn empty_aggregated() -> BTreeMap<String, AggregatedRegionSplitEntry> {
    BTreeMap::new()
}

/// Convert a canonical semantic name into the matching `PaintSemantic` variant.
///
/// Mirrors the kernel's `paint_semantic_namespace_key`: `material`,
/// `fuzzy_skin`, `support_enforcer`, `support_blocker` map to their built-in
/// variants; everything else becomes `PaintSemantic::Custom(name)`.
fn semantic_for(name: &str) -> PaintSemantic {
    match name {
        "material" => PaintSemantic::Material,
        "fuzzy_skin" => PaintSemantic::FuzzySkin,
        "support_enforcer" => PaintSemantic::SupportEnforcer,
        "support_blocker" => PaintSemantic::SupportBlocker,
        other => PaintSemantic::Custom(other.to_string()),
    }
}

/// Construct a synthetic `ObjectMesh` whose `paint_data` carries one `PaintLayer`
/// per supplied (semantic_name, distinct_values) pair, with each value tucked
/// into `facet_values` so `scan_paint_data` will surface it.
fn painted_object(object_id: &str, paints: &[(&str, Vec<PaintValue>)]) -> ObjectMesh {
    let layers: Vec<PaintLayer> = paints
        .iter()
        .map(|(sem_name, values)| PaintLayer {
            semantic: semantic_for(sem_name),
            facet_values: values.iter().cloned().map(Some).collect(),
            strokes: Vec::new(),
        })
        .collect();

    let mut obj = ObjectMesh {
        id: object_id.to_string(),
        ..Default::default()
    };
    if !layers.is_empty() {
        obj.paint_data = Some(FacetPaintData { layers });
    }
    obj
}

/// Strokes-carrying sibling of `painted_object`: every value lives in
/// `strokes` (one `PaintStroke` per value, same semantic as the layer) and
/// every `facet_values` entry is `None` — the shape a subdivided-only paint
/// takes after the decoder's colour reset (packet 02 step 4, AC-9).
fn stroked_object(object_id: &str, paints: &[(&str, Vec<PaintValue>)]) -> ObjectMesh {
    let layers: Vec<PaintLayer> = paints
        .iter()
        .map(|(sem_name, values)| {
            let semantic = semantic_for(sem_name);
            PaintLayer {
                semantic: semantic.clone(),
                facet_values: vec![None],
                strokes: values
                    .iter()
                    .map(|value| PaintStroke {
                        triangles: vec![[Point3::default(); 3]],
                        semantic: semantic.clone(),
                        value: value.clone(),
                    })
                    .collect(),
            }
        })
        .collect();

    let mut obj = ObjectMesh {
        id: object_id.to_string(),
        ..Default::default()
    };
    if !layers.is_empty() {
        obj.paint_data = Some(FacetPaintData { layers });
    }
    obj
}

/// A 1 mm-tall axis-aligned cube spanning `x0..x1` in X, `0..10` in Y and
/// `0..1` in Z (mid-plane slice at z = 0.5 is a non-empty square). Both the
/// kernel mint under test and the Tier-2 geometry split slice modifier meshes
/// with `slicer_core::slice_mesh_ex`, so a fixture mesh must be a solid, not
/// the flat triangle used for object meshes elsewhere.
fn modifier_cube_mesh(x0: f32, x1: f32) -> IndexedTriangleSet {
    let y1 = 10.0f32;
    let z1 = 1.0f32;
    let v = |x: f32, y: f32, z: f32| Point3 { x, y, z };
    IndexedTriangleSet {
        vertices: vec![
            v(x0, 0.0, 0.0),
            v(x1, 0.0, 0.0),
            v(x1, y1, 0.0),
            v(x0, y1, 0.0),
            v(x0, 0.0, z1),
            v(x1, 0.0, z1),
            v(x1, y1, z1),
            v(x0, y1, z1),
        ],
        indices: vec![
            0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 2, 3, 7, 2, 7, 6, 0, 4, 7, 0, 7,
            3, 1, 2, 6, 1, 6, 5,
        ],
    }
}

/// Build a parameter-modifier volume with a single `config_delta` field.
fn modifier_volume(
    id: &str,
    x0: f32,
    x1: f32,
    key: &str,
    value: &str,
) -> slicer_ir::ModifierVolume {
    modifier_volume_with_kind(
        id,
        x0,
        x1,
        key,
        value,
        slicer_ir::ModifierKind::ParameterModifier,
    )
}

fn modifier_volume_with_kind(
    id: &str,
    x0: f32,
    x1: f32,
    key: &str,
    value: &str,
    kind: slicer_ir::ModifierKind,
) -> slicer_ir::ModifierVolume {
    slicer_ir::ModifierVolume::new(
        id.to_string(),
        modifier_cube_mesh(x0, x1),
        slicer_ir::ConfigDelta {
            fields: std::collections::HashMap::from([(
                key.to_string(),
                ConfigValue::String(value.to_string()),
            )]),
        },
        0,
        kind,
    )
}

fn support_enforcer_volume(
    id: &str,
    x0: f32,
    x1: f32,
    key: &str,
    value: &str,
) -> slicer_ir::ModifierVolume {
    modifier_volume_with_kind(
        id,
        x0,
        x1,
        key,
        value,
        slicer_ir::ModifierKind::SupportEnforcer,
    )
}

/// Ticket 18 test (1): two modifiers with DISTINCT `support_type` deltas on one
/// object. The base region keeps the global family (pure base config); each
/// minted sub-region carries only its own modifier's delta, keyed by the same
/// deterministic `(base_region_id, object_id, footprint polygons)` hash the
/// Tier-2 geometry split uses — the region-map entries must match the arena
/// `SlicedRegion`s the pipeline will mint.
#[test]
fn modifier_sub_regions_carry_only_their_own_delta() {
    let mut plan = LayerPlanIR {
        schema_version: sv(1, 0, 0),
        global_layers: Vec::new(),
        object_participation: Default::default(),
    };
    plan.global_layers.push(GlobalLayer {
        index: 0,
        z: 0.5,
        active_regions: vec![ActiveRegion {
            object_id: "obj_a".to_string(),
            region_id: 0,
            resolved_config: ResolvedConfig::default(),
            effective_layer_height: 0.2,
            catchup_z_bottom: 0.0,
            tool_index: 0,
            ..Default::default()
        }],
        has_nonplanar: false,
        ..Default::default()
    });

    // Two side-by-side parameter modifiers: tree(auto) at x 0..10 and
    // normal(auto) at x 10..20 — distinct footprints, distinct deltas.
    let mv_a = modifier_volume("mod-a", 0.0, 10.0, "support_type", "tree(auto)");
    let mv_b = modifier_volume("mod-b", 10.0, 20.0, "support_type", "normal(auto)");
    let objects = vec![ObjectMesh {
        id: "obj_a".to_string(),
        modifier_volumes: vec![mv_a.clone(), mv_b.clone()],
        ..Default::default()
    }];

    let stage_invocations: Vec<(slicer_ir::StageId, Vec<slicer_ir::ModuleInvocation>)> = vec![];
    let projection = RegionMappingPlanProjection {
        stage_invocations: &stage_invocations,
    };
    let region_map = execute_region_mapping_with_cap(
        &plan,
        &projection,
        &no_paint_configs(),
        &empty_aggregated(),
        &objects,
        DEFAULT_REGION_MAP_CAP,
    )
    .expect("region mapping must succeed");

    // Base entry + one minted entry per distinct footprint.
    let keys: Vec<&RegionKey> = region_map
        .entries
        .keys()
        .filter(|k| k.object_id == "obj_a")
        .collect();
    assert_eq!(
        keys.len(),
        3,
        "expected base + 2 minted sub-region entries, got {keys:?}"
    );

    // Base region keeps the global family: the pure base config carries no
    // `support_type` extension from either modifier.
    let base_key = RegionKey {
        global_layer_index: 0,
        object_id: "obj_a".to_string(),
        region_id: 0,
        variant_chain: Vec::new(),
    };
    let base_cfg = region_map.config_for(&base_key);
    assert!(
        !base_cfg.extensions.contains_key("support_type"),
        "base region must keep the global family; got extensions={:?}",
        base_cfg.extensions
    );

    // The minted ids must be exactly the Tier-2 ids (same slice + hash) and
    // live in the modifier namespace.
    let slice_at = |mv: &slicer_ir::ModifierVolume| {
        slicer_core::slice_mesh_ex(&mv.mesh, &[0.5])
            .into_iter()
            .next()
            .expect("modifier cube must slice at z=0.5")
    };
    let expected_a = slicer_ir::modifier_sub_region_id(0, "obj_a", &slice_at(&mv_a));
    let expected_b = slicer_ir::modifier_sub_region_id(0, "obj_a", &slice_at(&mv_b));
    assert_ne!(
        expected_a, expected_b,
        "distinct footprints must mint distinct sub-region ids"
    );
    for (sub_id, expected_type) in [(expected_a, "tree(auto)"), (expected_b, "normal(auto)")] {
        assert!(
            slicer_ir::is_modifier_namespace_id(sub_id),
            "minted id {sub_id} must be in the modifier namespace"
        );
        let key = RegionKey {
            global_layer_index: 0,
            object_id: "obj_a".to_string(),
            region_id: sub_id,
            variant_chain: Vec::new(),
        };
        let cfg = region_map.config_for(&key);
        assert_eq!(
            cfg.extensions.get("support_type"),
            Some(&ConfigValue::String(expected_type.to_string())),
            "sub-region {sub_id} must carry only its own modifier's support_type; got extensions={:?}",
            cfg.extensions
        );
    }
}

/// Identical footprints collapse to one modifier sub-region id. The first
/// modifier in document order must own that geometry when priorities tie, so
/// config precedence and geometry ownership select the same modifier.
#[test]
fn identical_modifier_footprints_first_equal_priority_wins() {
    let plan = LayerPlanIR {
        schema_version: sv(1, 0, 0),
        global_layers: vec![GlobalLayer {
            index: 0,
            z: 0.5,
            active_regions: vec![ActiveRegion {
                object_id: "obj_a".to_string(),
                region_id: 0,
                ..Default::default()
            }],
            ..Default::default()
        }],
        ..Default::default()
    };
    let first = modifier_volume("first", 0.0, 10.0, "support_type", "tree(auto)");
    let second = modifier_volume("second", 0.0, 10.0, "support_type", "normal(auto)");
    let objects = vec![ObjectMesh {
        id: "obj_a".to_string(),
        modifier_volumes: vec![
            {
                let mut modifier = first;
                modifier.priority = 7;
                modifier
            },
            {
                let mut modifier = second;
                modifier.priority = 7;
                modifier
            },
        ],
        ..Default::default()
    }];
    let stage_invocations: Vec<(slicer_ir::StageId, Vec<slicer_ir::ModuleInvocation>)> = vec![];
    let projection = RegionMappingPlanProjection {
        stage_invocations: &stage_invocations,
    };

    let region_map = execute_region_mapping_with_cap(
        &plan,
        &projection,
        &no_paint_configs(),
        &empty_aggregated(),
        &objects,
        DEFAULT_REGION_MAP_CAP,
    )
    .expect("region mapping must succeed");
    let footprint = slicer_core::slice_mesh_ex(&objects[0].modifier_volumes[0].mesh, &[0.5])
        .into_iter()
        .next()
        .expect("modifier cube must slice at z=0.5");
    let sub_id = slicer_ir::modifier_sub_region_id(0, "obj_a", &footprint);
    let key = RegionKey {
        global_layer_index: 0,
        object_id: "obj_a".to_string(),
        region_id: sub_id,
        variant_chain: Vec::new(),
    };
    assert_eq!(
        region_map.config_for(&key).extensions.get("support_type"),
        Some(&ConfigValue::String("tree(auto)".to_string()))
    );
}

#[test]
fn modifier_parent_bound_only_applies_to_effective_parameter_footprints() {
    let no_modifiers = ObjectMesh {
        id: "obj_a".to_string(),
        ..Default::default()
    };
    assert!(map_single_region_with_object(no_modifiers, 0.5).is_ok());

    let support_only =
        support_enforcer_volume("support-only", 0.0, 10.0, "support_type", "tree(auto)");
    let support_object = ObjectMesh {
        id: "obj_a".to_string(),
        modifier_volumes: vec![support_only],
        ..Default::default()
    };
    assert!(map_single_region_with_object(support_object, 0.5).is_ok());

    let mut empty_mesh = modifier_volume("empty", 0.0, 10.0, "support_type", "tree(auto)");
    empty_mesh.mesh = IndexedTriangleSet::default();
    let empty_object = ObjectMesh {
        id: "obj_a".to_string(),
        modifier_volumes: vec![empty_mesh],
        ..Default::default()
    };
    assert!(map_single_region_with_object(empty_object, 0.5).is_ok());

    let out_of_layer = ObjectMesh {
        id: "obj_a".to_string(),
        modifier_volumes: vec![modifier_volume(
            "out-of-layer",
            0.0,
            10.0,
            "support_type",
            "tree(auto)",
        )],
        ..Default::default()
    };
    assert!(map_single_region_with_object(out_of_layer, 2.0).is_ok());

    let intersecting = ObjectMesh {
        id: "obj_a".to_string(),
        modifier_volumes: vec![modifier_volume(
            "parameter",
            0.0,
            10.0,
            "support_type",
            "tree(auto)",
        )],
        ..Default::default()
    };
    assert!(matches!(
        map_single_region_with_object(intersecting, 0.5),
        Err(RegionMappingError::ModifierParentRegionIdOutOfRange { .. })
    ));
}

/// Modifier and paint partitions must compose rather than applying the
/// modifier delta to the whole painted variant. The composed key is rooted in
/// the painted parent so the prepass splitter can materialize the matching
/// wall-less child later.
#[test]
fn painted_modifier_entries_are_spatially_composed() {
    let mut plan = single_region_plan("obj_a");
    plan.global_layers[0].z = 0.5;
    let mut object = painted_object("obj_a", &[("material", vec![PaintValue::ToolIndex(1)])]);
    object.modifier_volumes = vec![modifier_volume(
        "modifier",
        0.0,
        10.0,
        "support_type",
        "tree(auto)",
    )];
    let projection = RegionMappingPlanProjection {
        stage_invocations: &[],
    };

    let region_map = execute_region_mapping_with_cap(
        &plan,
        &projection,
        &no_paint_configs(),
        &aggregated(&["material"]),
        &[object],
        DEFAULT_REGION_MAP_CAP,
    )
    .expect("region mapping must succeed");
    let paint_chain = vec![("material".to_string(), PaintValue::ToolIndex(1))];
    let painted_key = region_map
        .entries
        .keys()
        .find(|key| key.variant_chain == paint_chain && !is_modifier_namespace_id(key.region_id))
        .expect("painted parent entry must exist");
    assert!(
        !region_map
            .config_for(painted_key)
            .extensions
            .contains_key("support_type"),
        "modifier support_type must not leak across the painted parent"
    );

    let composed = region_map
        .entries
        .keys()
        .filter(|key| key.variant_chain == paint_chain && is_modifier_namespace_id(key.region_id))
        .collect::<Vec<_>>();
    assert_eq!(
        composed.len(),
        1,
        "painted modifier coverage needs one composed RegionMap entry"
    );
    assert_eq!(
        region_map
            .config_for(composed[0])
            .extensions
            .get("support_type"),
        Some(&ConfigValue::String("tree(auto)".to_string()))
    );
}

#[test]
fn painted_variant_ids_stay_outside_modifier_namespace() {
    let chain = vec![
        ("material".to_string(), PaintValue::ToolIndex(1)),
        ("fuzzy_skin".to_string(), PaintValue::Flag(true)),
    ];
    let id = slicer_core::algos::paint_segmentation::paint_variant_region_id(0, &chain);

    assert!(!is_modifier_namespace_id(id));
    assert!(slicer_ir::modifier_sub_region_id_fits(id));
}

#[test]
fn painted_variant_id_at_modifier_parent_limit_never_becomes_sentinel() {
    let modifier_stride = slicer_ir::MODIFIER_VARIANT_REGION_ID_STRIDE;
    let max_parent = ((1u64 << 63) - 2 - (modifier_stride - 1)) / modifier_stride;
    let chain = vec![("material".to_string(), PaintValue::ToolIndex(1))];

    assert!(slicer_ir::modifier_sub_region_id_fits(max_parent));
    let id = slicer_core::algos::paint_segmentation::paint_variant_region_id(max_parent, &chain);

    assert_ne!(id, slicer_ir::MODIFIER_FOOTPRINT_REGION_ID);
    assert!(!is_modifier_namespace_id(id));
    assert_eq!(
        id / slicer_core::algos::paint_segmentation::PAINT_VARIANT_REGION_ID_STRIDE,
        max_parent
    );
}

/// Build an `aggregated_region_split` BTreeMap declaring the given semantics
/// with a default-ish entry (priority 100, ToolIndex value-type).
fn aggregated(semantics: &[&str]) -> BTreeMap<String, AggregatedRegionSplitEntry> {
    let mut out = BTreeMap::new();
    for name in semantics {
        out.insert(
            (*name).to_string(),
            AggregatedRegionSplitEntry {
                priority: 100,
                value_type: RegionSplitValueType::ToolIndex,
                declaring_modules: Vec::new(),
            },
        );
    }
    out
}

/// Declarations carrying the **real** registry priorities, so the canonical
/// axis order differs from raw `BTreeMap` name order. `material` is 100 and
/// `fuzzy_skin` is 200 (`CORE_REGION_SPLIT_PRIORITIES`), so `material` precedes
/// `fuzzy_skin` even though the name sort puts `fuzzy_skin` first. Community
/// names carry their own `(name, priority)` pair at or above
/// `COMMUNITY_PRIORITY_FLOOR` (1000).
fn aggregated_with_priorities(
    semantics: &[(&str, u32)],
) -> BTreeMap<String, AggregatedRegionSplitEntry> {
    let mut out = BTreeMap::new();
    for (name, priority) in semantics {
        out.insert(
            (*name).to_string(),
            AggregatedRegionSplitEntry {
                priority: *priority,
                value_type: RegionSplitValueType::ToolIndex,
                declaring_modules: Vec::new(),
            },
        );
    }
    out
}

/// One-layer one-object one-region plan, used by the new variant-chain tests
/// where the cross-product cardinality assertions are sensitive to baseline shape.
fn single_region_plan(object_id: &str) -> LayerPlanIR {
    let mut plan = LayerPlanIR {
        schema_version: sv(1, 0, 0),
        global_layers: Vec::new(),
        object_participation: Default::default(),
    };
    plan.global_layers.push(GlobalLayer {
        index: 0,
        z: 0.0,
        active_regions: vec![ActiveRegion {
            object_id: object_id.to_string(),
            region_id: 0,
            resolved_config: ResolvedConfig::default(),
            effective_layer_height: 0.2,
            catchup_z_bottom: 0.0,
            tool_index: 0,
            ..Default::default()
        }],
        has_nonplanar: false,
        ..Default::default()
    });
    plan
}

fn unencodable_modifier_parent_id() -> u64 {
    let stride = slicer_ir::MODIFIER_VARIANT_REGION_ID_STRIDE;
    let max_parent = ((1_u64 << 63) - 2 - (stride - 1)) / stride;
    max_parent + 1
}

fn map_single_region_with_object(
    object: ObjectMesh,
    layer_z: f32,
) -> Result<RegionMapIR, RegionMappingError> {
    let mut plan = single_region_plan(&object.id);
    plan.global_layers[0].z = layer_z;
    plan.global_layers[0].active_regions[0].region_id = unencodable_modifier_parent_id();
    let projection = RegionMappingPlanProjection {
        stage_invocations: &[],
    };
    execute_region_mapping_with_cap(
        &plan,
        &projection,
        &no_paint_configs(),
        &empty_aggregated(),
        &[object],
        DEFAULT_REGION_MAP_CAP,
    )
}

// ---- existing tests ---------------------------------------------------------

/// AC-8: basic shape — 2 layers × 2 objects × 2 regions = 8 entries
#[test]
fn region_map_has_expected_entry_count() {
    let plan = make_layer_plan();
    let stage_invocations: Vec<(slicer_ir::StageId, Vec<slicer_ir::ModuleInvocation>)> = vec![];
    let projection = RegionMappingPlanProjection {
        stage_invocations: &stage_invocations,
    };
    let configs = no_paint_configs();
    let agg = empty_aggregated();
    let objects = no_objects();

    let result = execute_region_mapping_with_cap(
        &plan,
        &projection,
        &configs,
        &agg,
        &objects,
        DEFAULT_REGION_MAP_CAP,
    );

    let region_map: RegionMapIR = result.expect("region mapping must succeed");
    // 2 layers × 2 objects × 2 regions = 8 entries
    assert_eq!(
        region_map.entries.len(),
        8,
        "expected 8 entries, got {}",
        region_map.entries.len()
    );
}

/// AC-8: each (layer, object, region) key is present and uniquely addressable
#[test]
fn region_map_keys_are_correct() {
    let plan = make_layer_plan();
    let stage_invocations: Vec<(slicer_ir::StageId, Vec<slicer_ir::ModuleInvocation>)> = vec![];
    let projection = RegionMappingPlanProjection {
        stage_invocations: &stage_invocations,
    };
    let configs = no_paint_configs();
    let agg = empty_aggregated();
    let objects = no_objects();

    let region_map = execute_region_mapping_with_cap(
        &plan,
        &projection,
        &configs,
        &agg,
        &objects,
        DEFAULT_REGION_MAP_CAP,
    )
    .unwrap();

    // Spot-check a few expected keys
    let expected_keys = [
        RegionKey {
            global_layer_index: 0,
            object_id: "obj_a".to_string(),
            region_id: 0,
            variant_chain: Vec::new(),
        },
        RegionKey {
            global_layer_index: 0,
            object_id: "obj_a".to_string(),
            region_id: 1,
            variant_chain: Vec::new(),
        },
        RegionKey {
            global_layer_index: 1,
            object_id: "obj_b".to_string(),
            region_id: 0,
            variant_chain: Vec::new(),
        },
        RegionKey {
            global_layer_index: 1,
            object_id: "obj_b".to_string(),
            region_id: 1,
            variant_chain: Vec::new(),
        },
    ];
    for key in &expected_keys {
        assert!(
            region_map.entries.contains_key(key),
            "missing key: {:?}",
            key
        );
    }
}

/// AC-8: cap exceeded produces the correct error variant
#[test]
fn region_map_cap_exceeded_returns_error() {
    let plan = make_layer_plan(); // 8 entries
    let stage_invocations: Vec<(slicer_ir::StageId, Vec<slicer_ir::ModuleInvocation>)> = vec![];
    let projection = RegionMappingPlanProjection {
        stage_invocations: &stage_invocations,
    };
    let configs = no_paint_configs();
    let agg = empty_aggregated();
    let objects = no_objects();

    // Cap of 3 is below the 8 entries we have
    let result = execute_region_mapping_with_cap(&plan, &projection, &configs, &agg, &objects, 3);

    match result {
        Err(RegionMappingError::CapExceeded {
            entry_count, cap, ..
        }) => {
            assert_eq!(entry_count, 8);
            assert_eq!(cap, 3);
        }
        other => panic!("expected CapExceeded, got {:?}", other),
    }
}

/// docs/04 §RegionMapIR Memory Budget Contract: the overflow diagnostic names
/// the top contributing `(object_id, region_count, layer_count)` tuples.
///
/// `layer_count` is each object's own layer span (not the map-wide layer
/// count), equal counts tie-break by object id, and the list keeps only the
/// five highest contributors. The call is repeated so a `HashMap`-iteration
/// order leak in the ordering fails deterministically.
#[test]
fn region_map_cap_exceeded_names_top_contributors_deterministically() {
    let mut plan = LayerPlanIR {
        schema_version: sv(1, 0, 0),
        global_layers: Vec::new(),
        object_participation: Default::default(),
    };
    // 9 entries over 3 layers:
    //   obj_a {0,1}, obj_b {0}, obj_c {1,2}, obj_d {0,1}, obj_e {0}, obj_f {0}
    for (layer_idx, object_ids) in [
        (0u32, &["obj_a", "obj_b", "obj_d", "obj_e", "obj_f"][..]),
        (1, &["obj_a", "obj_c", "obj_d"][..]),
        (2, &["obj_c"][..]),
    ] {
        let active_regions = object_ids
            .iter()
            .enumerate()
            .map(|(region_id, object_id)| ActiveRegion {
                object_id: (*object_id).to_string(),
                region_id: region_id as u64,
                resolved_config: ResolvedConfig::default(),
                effective_layer_height: 0.2,
                catchup_z_bottom: 0.0,
                tool_index: 0,
                ..Default::default()
            })
            .collect();
        plan.global_layers.push(GlobalLayer {
            index: layer_idx,
            z: layer_idx as f32 * 0.2,
            active_regions,
            has_nonplanar: false,
            ..Default::default()
        });
    }

    let stage_invocations: Vec<(slicer_ir::StageId, Vec<slicer_ir::ModuleInvocation>)> = vec![];
    let projection = RegionMappingPlanProjection {
        stage_invocations: &stage_invocations,
    };
    let configs = no_paint_configs();
    let agg = empty_aggregated();
    let objects = no_objects();

    // Map-wide layer count is 3; per-object spans are 2/1/2/2/1/1, so asserting
    // `layer_count == 2` (never 3) pins the per-object meaning.
    for _ in 0..5 {
        match execute_region_mapping_with_cap(&plan, &projection, &configs, &agg, &objects, 4) {
            Err(RegionMappingError::CapExceeded {
                entry_count,
                cap,
                top_contributors,
                ..
            }) => {
                assert_eq!(entry_count, 9);
                assert_eq!(cap, 4);
                let actual: Vec<(&str, usize, usize)> = top_contributors
                    .iter()
                    .map(|contributor| {
                        (
                            contributor.object_id.as_str(),
                            contributor.region_count,
                            contributor.layer_count,
                        )
                    })
                    .collect();
                assert_eq!(
                    actual,
                    vec![
                        ("obj_a", 2, 2),
                        ("obj_c", 2, 2),
                        ("obj_d", 2, 2),
                        ("obj_b", 1, 1),
                        ("obj_e", 1, 1),
                    ],
                    "the diagnostic must name the top five contributors in \
                     (region_count, layer_count, object_id) order and truncate obj_f"
                );
            }
            other => panic!("expected CapExceeded, got {:?}", other),
        }
    }
}

/// AC-8: empty layer plan produces empty entries map
#[test]
fn empty_layer_plan_produces_empty_map() {
    let plan = LayerPlanIR::default();
    let stage_invocations: Vec<(slicer_ir::StageId, Vec<slicer_ir::ModuleInvocation>)> = vec![];
    let projection = RegionMappingPlanProjection {
        stage_invocations: &stage_invocations,
    };
    let configs = no_paint_configs();
    let agg = empty_aggregated();
    let objects = no_objects();

    let region_map = execute_region_mapping_with_cap(
        &plan,
        &projection,
        &configs,
        &agg,
        &objects,
        DEFAULT_REGION_MAP_CAP,
    )
    .unwrap();

    assert!(
        region_map.entries.is_empty(),
        "expected no entries for empty plan"
    );
}

// ---- AC-2 paint-scan test ---------------------------------------------------

/// AC-2: `scan_paint_data` extracts distinct PaintValues per opted-in semantic
/// per object. We drive the private helper indirectly through the kernel — an
/// object painted with 4 distinct ToolIndex values for `material` must yield
/// exactly 5 chains (1 empty + 4 single-value variants) per (layer, region).
#[test]
fn region_mapping_paint_scan() {
    let plan = single_region_plan("obj_a");
    let stage_invocations: Vec<(slicer_ir::StageId, Vec<slicer_ir::ModuleInvocation>)> = vec![];
    let projection = RegionMappingPlanProjection {
        stage_invocations: &stage_invocations,
    };
    let configs = no_paint_configs();
    let agg = aggregated(&["material"]);

    // Four distinct tool indices, each repeated multiple times to exercise
    // the de-dup path inside scan_paint_data.
    let paints = vec![(
        "material",
        vec![
            PaintValue::ToolIndex(1),
            PaintValue::ToolIndex(1),
            PaintValue::ToolIndex(2),
            PaintValue::ToolIndex(2),
            PaintValue::ToolIndex(3),
            PaintValue::ToolIndex(4),
        ],
    )];
    let objects = vec![painted_object("obj_a", &paints)];

    let region_map = execute_region_mapping_with_cap(
        &plan,
        &projection,
        &configs,
        &agg,
        &objects,
        DEFAULT_REGION_MAP_CAP,
    )
    .expect("region mapping must succeed");

    // 1 layer × 1 region × (1 + 4) chains = 5 entries.
    assert_eq!(region_map.entries.len(), 5);

    let expected: HashSet<Vec<(String, PaintValue)>> = [
        vec![],
        vec![("material".to_string(), PaintValue::ToolIndex(1))],
        vec![("material".to_string(), PaintValue::ToolIndex(2))],
        vec![("material".to_string(), PaintValue::ToolIndex(3))],
        vec![("material".to_string(), PaintValue::ToolIndex(4))],
    ]
    .into_iter()
    .collect();

    let actual: HashSet<Vec<(String, PaintValue)>> = region_map
        .entries
        .keys()
        .map(|k| k.variant_chain.clone())
        .collect();
    assert_eq!(actual, expected, "variant_chains mismatch");
}

/// AC-9 (packet 02 step 4): the Material axis must expand from `strokes`
/// alone. Two distinct ToolIndex values carried only by strokes (every
/// `facet_values` entry `None`) must yield the same three chains the
/// facet_values path yields for the same value set — empty plus one per
/// value.
#[test]
fn region_mapping_paint_scan_reads_stroke_values() {
    let plan = single_region_plan("obj_a");
    let stage_invocations: Vec<(slicer_ir::StageId, Vec<slicer_ir::ModuleInvocation>)> = vec![];
    let projection = RegionMappingPlanProjection {
        stage_invocations: &stage_invocations,
    };
    let configs = no_paint_configs();
    let agg = aggregated(&["material"]);

    let objects = vec![stroked_object(
        "obj_a",
        &[(
            "material",
            vec![PaintValue::ToolIndex(0), PaintValue::ToolIndex(2)],
        )],
    )];

    let region_map = execute_region_mapping_with_cap(
        &plan,
        &projection,
        &configs,
        &agg,
        &objects,
        DEFAULT_REGION_MAP_CAP,
    )
    .expect("region mapping must succeed");

    // 1 layer × 1 region × (1 empty + 2 single-value) chains = 3 entries.
    assert_eq!(region_map.entries.len(), 3);

    let expected: HashSet<Vec<(String, PaintValue)>> = [
        vec![],
        vec![("material".to_string(), PaintValue::ToolIndex(0))],
        vec![("material".to_string(), PaintValue::ToolIndex(2))],
    ]
    .into_iter()
    .collect();

    let actual: HashSet<Vec<(String, PaintValue)>> = region_map
        .entries
        .keys()
        .map(|k| k.variant_chain.clone())
        .collect();
    assert_eq!(actual, expected, "variant_chains mismatch");
}

/// Per-tool geometry: a `ConfigScope::Tool(n)` override resolved through
/// `resolve_scope_stack` binds to the painted variant chain whose material
/// entry carries `ToolIndex(n)`, at highest precedence (OrcaSlicer
/// filament-override-last). The painted tool-1 region's `RegionPlan.config`
/// must carry the per-tool `line_width`, while tool-2 (no override) and the
/// base (empty) chain keep the global value.
#[test]
fn region_mapping_applies_per_tool_config_overlay_to_painted_tool() {
    use slicer_config::resolution::resolved_target_key;
    use slicer_config::{
        assemble_registry, resolve_scope_stack, ConfigScope, ExpansionContext, HostChannels,
        ResolutionTarget, ScopeDelta, ScopedConfig,
    };

    let plan = single_region_plan("obj_a");
    let stage_invocations: Vec<(slicer_ir::StageId, Vec<slicer_ir::ModuleInvocation>)> = vec![];
    let projection = RegionMappingPlanProjection {
        stage_invocations: &stage_invocations,
    };
    let configs = no_paint_configs();
    let agg = aggregated(&["material"]);

    // One object painted with material tool 1 and tool 2.
    let paints = vec![(
        "material",
        vec![PaintValue::ToolIndex(1), PaintValue::ToolIndex(2)],
    )];
    let objects = vec![painted_object("obj_a", &paints)];

    let registry = assemble_registry(&[], &HostChannels::from_live())
        .expect("host registry must assemble")
        .registry;
    let expansion = ExpansionContext {
        nozzle_diameter_mm: 0.4,
        ..ExpansionContext::default()
    };

    let base_line_width = 0.45;
    let tool1_width = 0.65;
    let scoped = ScopedConfig {
        deltas: BTreeMap::from([
            (
                ConfigScope::Global,
                ScopeDelta {
                    values: BTreeMap::from([(
                        "line_width".to_owned(),
                        ConfigValue::Float(base_line_width),
                    )]),
                },
            ),
            (
                ConfigScope::Tool(1),
                ScopeDelta {
                    values: BTreeMap::from([(
                        "line_width".to_owned(),
                        ConfigValue::Float(tool1_width),
                    )]),
                },
            ),
        ]),
        ..ScopedConfig::default()
    };

    let resolve_target = |paints: &[String], tool_index: Option<u32>| {
        resolve_scope_stack(
            &registry,
            &scoped,
            &ResolutionTarget {
                object_id: "obj_a".to_owned(),
                paint_semantics: paints.to_vec(),
                tool_index,
                ..ResolutionTarget::default()
            },
            &expansion,
        )
        .expect("target stack must resolve")
    };
    let default_config = resolve_target(&[], None);
    let material_paints = vec!["material".to_owned()];
    let resolved_configs = BTreeMap::from([
        (
            resolved_target_key("obj_a", &[], &[], None),
            default_config.clone(),
        ),
        (
            resolved_target_key("obj_a", &[], &material_paints, Some(1)),
            resolve_target(&material_paints, Some(1)),
        ),
        (
            resolved_target_key("obj_a", &[], &material_paints, Some(2)),
            resolve_target(&material_paints, Some(2)),
        ),
    ]);

    let region_map = execute_region_mapping_inner(
        &plan,
        &projection,
        &configs,
        &agg,
        &objects,
        Some((&resolved_configs, &default_config)),
        DEFAULT_REGION_MAP_CAP,
        None,
    )
    .expect("region mapping must succeed");

    let key_for = |chain: Vec<(String, PaintValue)>| RegionKey {
        global_layer_index: 0,
        object_id: "obj_a".to_string(),
        region_id: 0,
        variant_chain: chain,
    };

    // Tool 1's painted region carries the per-tool line_width override.
    let tool1_key = key_for(vec![("material".to_string(), PaintValue::ToolIndex(1))]);
    assert_eq!(
        region_map.config_for(&tool1_key).line_width,
        tool1_width,
        "tool-1 painted region must carry the tool_config:1 line_width override"
    );

    // Tool 2 (no override) and the base chain keep the global line_width.
    let tool2_key = key_for(vec![("material".to_string(), PaintValue::ToolIndex(2))]);
    assert_eq!(
        region_map.config_for(&tool2_key).line_width,
        base_line_width,
        "tool-2 has no override and must keep the global line_width"
    );
    let base_key = key_for(vec![]);
    assert_eq!(
        region_map.config_for(&base_key).line_width,
        base_line_width,
        "the base (unpainted) chain must keep the global line_width"
    );
}

/// Per-tool precedence ORDER: when the SAME key (`line_width`) is set by BOTH a
/// per-paint-semantic scope (`material`) AND a per-tool scope (`Tool(1)`), the
/// per-tool value must WIN (`... < per_paint_semantic < per_tool`, OrcaSlicer
/// filament-override-last) through `resolve_scope_stack` and bind to the
/// matching painted chain in `execute_region_mapping_inner`.
#[test]
fn region_mapping_per_tool_config_overrides_paint_semantic_on_same_key() {
    use slicer_config::resolution::resolved_target_key;
    use slicer_config::{
        assemble_registry, resolve_scope_stack, ConfigScope, ExpansionContext, HostChannels,
        ResolutionTarget, ScopeDelta, ScopedConfig,
    };

    let plan = single_region_plan("obj_a");
    let stage_invocations: Vec<(slicer_ir::StageId, Vec<slicer_ir::ModuleInvocation>)> = vec![];
    let projection = RegionMappingPlanProjection {
        stage_invocations: &stage_invocations,
    };
    let agg = aggregated(&["material"]);

    // One object painted material tool 1 and tool 2.
    let paints = vec![(
        "material",
        vec![PaintValue::ToolIndex(1), PaintValue::ToolIndex(2)],
    )];
    let objects = vec![painted_object("obj_a", &paints)];

    let registry = assemble_registry(&[], &HostChannels::from_live())
        .expect("host registry must assemble")
        .registry;
    let expansion = ExpansionContext {
        nozzle_diameter_mm: 0.4,
        ..ExpansionContext::default()
    };

    let base_line_width = 0.45;
    let paint_width = 0.95;
    let tool1_width = 0.65;

    let scoped = ScopedConfig {
        deltas: BTreeMap::from([
            (
                ConfigScope::Global,
                ScopeDelta {
                    values: BTreeMap::from([(
                        "line_width".to_owned(),
                        ConfigValue::Float(base_line_width),
                    )]),
                },
            ),
            (
                ConfigScope::PaintSemantic("material".to_owned()),
                ScopeDelta {
                    values: BTreeMap::from([(
                        "line_width".to_owned(),
                        ConfigValue::Float(paint_width),
                    )]),
                },
            ),
            (
                ConfigScope::Tool(1),
                ScopeDelta {
                    values: BTreeMap::from([(
                        "line_width".to_owned(),
                        ConfigValue::Float(tool1_width),
                    )]),
                },
            ),
        ]),
        ..ScopedConfig::default()
    };

    let resolve_target = |paints: &[String], tool_index: Option<u32>| {
        resolve_scope_stack(
            &registry,
            &scoped,
            &ResolutionTarget {
                object_id: "obj_a".to_owned(),
                paint_semantics: paints.to_vec(),
                tool_index,
                ..ResolutionTarget::default()
            },
            &expansion,
        )
        .expect("target stack must resolve")
    };
    let default_config = resolve_target(&[], None);
    let material_paints = vec!["material".to_owned()];
    let resolved_configs = BTreeMap::from([
        (
            resolved_target_key("obj_a", &[], &[], None),
            default_config.clone(),
        ),
        (
            resolved_target_key("obj_a", &[], &material_paints, Some(1)),
            resolve_target(&material_paints, Some(1)),
        ),
        (
            resolved_target_key("obj_a", &[], &material_paints, Some(2)),
            resolve_target(&material_paints, Some(2)),
        ),
    ]);
    let configs = BTreeMap::from([(
        PaintSemantic::Material,
        resolve_target(&material_paints, None),
    )]);

    let region_map = execute_region_mapping_inner(
        &plan,
        &projection,
        &configs,
        &agg,
        &objects,
        Some((&resolved_configs, &default_config)),
        DEFAULT_REGION_MAP_CAP,
        None,
    )
    .expect("region mapping must succeed");

    let key_for = |chain: Vec<(String, PaintValue)>| RegionKey {
        global_layer_index: 0,
        object_id: "obj_a".to_string(),
        region_id: 0,
        variant_chain: chain,
    };

    // Tool 1: paint-semantic AND per-tool both set line_width — per-tool WINS.
    let tool1_key = key_for(vec![("material".to_string(), PaintValue::ToolIndex(1))]);
    assert_eq!(
        region_map.config_for(&tool1_key).line_width,
        tool1_width,
        "per-tool override must win over the per-paint-semantic value on the same key"
    );

    // Tool 2: only the paint-semantic override applies (no per-tool override).
    let tool2_key = key_for(vec![("material".to_string(), PaintValue::ToolIndex(2))]);
    assert_eq!(
        region_map.config_for(&tool2_key).line_width,
        paint_width,
        "tool-2 has no per-tool override, so the per-paint-semantic value applies"
    );
}

// ---- AC-9 / AC-N1 / AC-N3 tests --------------------------------------------

/// AC-9 (a): an unpainted object with a non-empty aggregated_region_split still
/// produces exactly one entry per (layer, ActiveRegion) with `variant_chain ==
/// vec![]` — the object simply doesn't drive any cross-product axis.
#[test]
fn region_mapping_emits_empty_chain_for_unpainted_object() {
    let plan = make_layer_plan();
    let stage_invocations: Vec<(slicer_ir::StageId, Vec<slicer_ir::ModuleInvocation>)> = vec![];
    let projection = RegionMappingPlanProjection {
        stage_invocations: &stage_invocations,
    };
    let configs = no_paint_configs();
    let agg = aggregated(&["material"]);
    // No paint_data on either object.
    let objects = vec![
        ObjectMesh {
            id: "obj_a".to_string(),
            ..Default::default()
        },
        ObjectMesh {
            id: "obj_b".to_string(),
            ..Default::default()
        },
    ];

    let region_map = execute_region_mapping_with_cap(
        &plan,
        &projection,
        &configs,
        &agg,
        &objects,
        DEFAULT_REGION_MAP_CAP,
    )
    .expect("region mapping must succeed");

    // 2 layers × 2 objects × 2 regions × 1 chain = 8 entries.
    assert_eq!(region_map.entries.len(), 8);
    for key in region_map.entries.keys() {
        assert!(
            key.variant_chain.is_empty(),
            "expected empty variant_chain, got {:?}",
            key.variant_chain
        );
    }
}

/// AC-9 (b): a single semantic with N distinct values yields exactly N+1 chains
/// per (layer, ActiveRegion).
#[test]
fn region_mapping_emits_n_plus_1_chains_for_single_semantic_n_distinct_values() {
    let plan = single_region_plan("obj_a");
    let stage_invocations: Vec<(slicer_ir::StageId, Vec<slicer_ir::ModuleInvocation>)> = vec![];
    let projection = RegionMappingPlanProjection {
        stage_invocations: &stage_invocations,
    };
    let configs = no_paint_configs();
    let agg = aggregated(&["material"]);

    let paints = vec![(
        "material",
        vec![
            PaintValue::ToolIndex(1),
            PaintValue::ToolIndex(2),
            PaintValue::ToolIndex(3),
        ],
    )];
    let objects = vec![painted_object("obj_a", &paints)];

    let region_map = execute_region_mapping_with_cap(
        &plan,
        &projection,
        &configs,
        &agg,
        &objects,
        DEFAULT_REGION_MAP_CAP,
    )
    .expect("region mapping must succeed");

    // 1 × 1 × (1 + 3) = 4 entries.
    assert_eq!(region_map.entries.len(), 4);
    let expected: HashSet<Vec<(String, PaintValue)>> = [
        vec![],
        vec![("material".to_string(), PaintValue::ToolIndex(1))],
        vec![("material".to_string(), PaintValue::ToolIndex(2))],
        vec![("material".to_string(), PaintValue::ToolIndex(3))],
    ]
    .into_iter()
    .collect();
    let actual: HashSet<Vec<(String, PaintValue)>> = region_map
        .entries
        .keys()
        .map(|k| k.variant_chain.clone())
        .collect();
    assert_eq!(actual, expected);
}

/// AC-9 (c) / AC-3 / AC-4: two semantics (`material` with 2 distinct ToolIndex
/// values, `fuzzy_skin` with 1 Flag value) produce `(1+2) × (1+1) = 6` chains
/// per (layer, ActiveRegion). Verifies SET membership of the enumerated chains.
/// The analytic invariant is `entries.len() == layers × active_regions × ∏(1 + K_i)`.
#[test]
fn region_mapping_two_semantics_produces_cross_product_cardinality() {
    let plan = single_region_plan("obj_a");
    let stage_invocations: Vec<(slicer_ir::StageId, Vec<slicer_ir::ModuleInvocation>)> = vec![];
    let projection = RegionMappingPlanProjection {
        stage_invocations: &stage_invocations,
    };
    let configs = no_paint_configs();
    // Real registry priorities: `material` (100) < `fuzzy_skin` (200), so the
    // canonical axis order is material-first — the opposite of raw name order.
    // The equal-priority `aggregated` helper cannot distinguish the two.
    let agg = aggregated_with_priorities(&[("material", 100), ("fuzzy_skin", 200)]);

    let paints = vec![
        (
            "material",
            vec![PaintValue::ToolIndex(1), PaintValue::ToolIndex(2)],
        ),
        ("fuzzy_skin", vec![PaintValue::Flag(true)]),
    ];
    let objects = vec![painted_object("obj_a", &paints)];

    let region_map = execute_region_mapping_with_cap(
        &plan,
        &projection,
        &configs,
        &agg,
        &objects,
        DEFAULT_REGION_MAP_CAP,
    )
    .expect("region mapping must succeed");

    // 1 × 1 × (1+2) × (1+1) = 6 entries.
    assert_eq!(region_map.entries.len(), 6);

    // Canonical axis order is `(priority, semantic name)`: material (100) then
    // fuzzy_skin (200). Raw name order would put "fuzzy_skin" first.
    // Expected six chains:
    //   []
    //   [material=ToolIndex(1)]
    //   [material=ToolIndex(2)]
    //   [fuzzy_skin=Flag(true)]
    //   [material=ToolIndex(1), fuzzy_skin=Flag(true)]
    //   [material=ToolIndex(2), fuzzy_skin=Flag(true)]
    let fs = "fuzzy_skin".to_string();
    let mat = "material".to_string();
    let expected: HashSet<Vec<(String, PaintValue)>> = [
        vec![],
        vec![(fs.clone(), PaintValue::Flag(true))],
        vec![(mat.clone(), PaintValue::ToolIndex(1))],
        vec![(mat.clone(), PaintValue::ToolIndex(2))],
        vec![
            (mat.clone(), PaintValue::ToolIndex(1)),
            (fs.clone(), PaintValue::Flag(true)),
        ],
        vec![
            (mat.clone(), PaintValue::ToolIndex(2)),
            (fs.clone(), PaintValue::Flag(true)),
        ],
    ]
    .into_iter()
    .collect();
    let actual: HashSet<Vec<(String, PaintValue)>> = region_map
        .entries
        .keys()
        .map(|k| k.variant_chain.clone())
        .collect();
    assert_eq!(actual, expected, "expected cross-product chains");
}

/// AC-9 (d): within any non-empty chain, the `(semantic, value)` pairs appear
/// in canonical `(priority, semantic name)` order. `zeta_semantic` carries the
/// *higher* priority number so it sorts first, which makes the sequence
/// distinguishable from both raw name order (`alpha` first) and a pure lexical
/// tie-break.
#[test]
fn region_mapping_chains_ordered_by_aggregated_region_split_canonical_order() {
    let plan = single_region_plan("obj_a");
    let stage_invocations: Vec<(slicer_ir::StageId, Vec<slicer_ir::ModuleInvocation>)> = vec![];
    let projection = RegionMappingPlanProjection {
        stage_invocations: &stage_invocations,
    };
    let configs = no_paint_configs();
    // Community priorities: alpha 1100 > zeta 1000, so zeta is canonical-first.
    let agg = aggregated_with_priorities(&[("alpha_semantic", 1100), ("zeta_semantic", 1000)]);
    let canonical_order = vec!["zeta_semantic".to_string(), "alpha_semantic".to_string()];

    let paints = vec![
        ("alpha_semantic", vec![PaintValue::ToolIndex(1)]),
        ("zeta_semantic", vec![PaintValue::ToolIndex(9)]),
    ];
    let objects = vec![painted_object("obj_a", &paints)];

    let region_map = execute_region_mapping_with_cap(
        &plan,
        &projection,
        &configs,
        &agg,
        &objects,
        DEFAULT_REGION_MAP_CAP,
    )
    .expect("region mapping must succeed");

    // 1 × 1 × (1+1) × (1+1) = 4 entries.
    assert_eq!(region_map.entries.len(), 4);
    for key in region_map.entries.keys() {
        // Every name in the chain must be a known canonical axis...
        let positions: Vec<usize> = key
            .variant_chain
            .iter()
            .map(|(name, _)| {
                canonical_order
                    .iter()
                    .position(|c| c == name)
                    .expect("semantic name must be in canonical_order")
            })
            .collect();
        // ...and the positions must be strictly ascending.
        for w in positions.windows(2) {
            assert!(
                w[0] < w[1],
                "chain {:?} violates canonical order (positions {:?})",
                key.variant_chain,
                positions
            );
        }
    }
}

/// AC-9 (e): two objects with disjoint paint sets produce chains that only
/// reference their own painted semantic. obj_a has only `material`,
/// obj_b has only `fuzzy_skin`; both semantics are declared globally.
#[test]
fn region_mapping_two_objects_with_disjoint_paint_emit_per_object_chains() {
    let mut plan = LayerPlanIR {
        schema_version: sv(1, 0, 0),
        global_layers: Vec::new(),
        object_participation: Default::default(),
    };
    plan.global_layers.push(GlobalLayer {
        index: 0,
        z: 0.0,
        active_regions: vec![
            ActiveRegion {
                object_id: "obj_a".to_string(),
                region_id: 0,
                resolved_config: ResolvedConfig::default(),
                effective_layer_height: 0.2,
                catchup_z_bottom: 0.0,
                tool_index: 0,
                ..Default::default()
            },
            ActiveRegion {
                object_id: "obj_b".to_string(),
                region_id: 0,
                resolved_config: ResolvedConfig::default(),
                effective_layer_height: 0.2,
                catchup_z_bottom: 0.0,
                tool_index: 0,
                ..Default::default()
            },
        ],
        has_nonplanar: false,
        ..Default::default()
    });

    let stage_invocations: Vec<(slicer_ir::StageId, Vec<slicer_ir::ModuleInvocation>)> = vec![];
    let projection = RegionMappingPlanProjection {
        stage_invocations: &stage_invocations,
    };
    let configs = no_paint_configs();
    let agg = aggregated(&["material", "fuzzy_skin"]);

    let objects = vec![
        painted_object(
            "obj_a",
            &[(
                "material",
                vec![PaintValue::ToolIndex(1), PaintValue::ToolIndex(2)],
            )],
        ),
        painted_object("obj_b", &[("fuzzy_skin", vec![PaintValue::Flag(true)])]),
    ];

    let region_map = execute_region_mapping_with_cap(
        &plan,
        &projection,
        &configs,
        &agg,
        &objects,
        DEFAULT_REGION_MAP_CAP,
    )
    .expect("region mapping must succeed");

    // obj_a contributes 1 + 2 = 3 chains; obj_b contributes 1 + 1 = 2 chains.
    assert_eq!(region_map.entries.len(), 5);

    for key in region_map.entries.keys() {
        match key.object_id.as_str() {
            "obj_a" => {
                assert!(
                    key.variant_chain
                        .iter()
                        .all(|(name, _)| name != "fuzzy_skin"),
                    "obj_a chain must not reference fuzzy_skin: {:?}",
                    key.variant_chain
                );
            }
            "obj_b" => {
                assert!(
                    key.variant_chain.iter().all(|(name, _)| name != "material"),
                    "obj_b chain must not reference material: {:?}",
                    key.variant_chain
                );
            }
            other => panic!("unexpected object_id: {}", other),
        }
    }
}

/// AC-9 (f) / AC-7b: empty-aggregation overlay equivalence proof.
///
/// With empty `aggregated_region_split` AND no paint_data AND empty
/// `paint_semantic_configs`, every produced chain is `vec![]` and no overlays
/// could have been applied — so the chain-derived `effective_config` is
/// identical to `stamp_modifier_config_deltas(base, modifiers)`. With no
/// modifier_volumes either, that further collapses to the base config.
#[test]
fn region_mapping_chain_derived_overlay_matches_layer_wide_overlay_when_aggregation_empty() {
    let plan = make_layer_plan();
    let stage_invocations: Vec<(slicer_ir::StageId, Vec<slicer_ir::ModuleInvocation>)> = vec![];
    let projection = RegionMappingPlanProjection {
        stage_invocations: &stage_invocations,
    };
    let configs = no_paint_configs();
    let agg = empty_aggregated();
    // No paint_data, no modifier_volumes — every region's effective_config
    // must equal the base ResolvedConfig::default() the ActiveRegions carry.
    let objects = vec![
        ObjectMesh {
            id: "obj_a".to_string(),
            ..Default::default()
        },
        ObjectMesh {
            id: "obj_b".to_string(),
            ..Default::default()
        },
    ];

    let region_map = execute_region_mapping_with_cap(
        &plan,
        &projection,
        &configs,
        &agg,
        &objects,
        DEFAULT_REGION_MAP_CAP,
    )
    .expect("region mapping must succeed");

    let base = ResolvedConfig::default();
    for key in region_map.entries.keys() {
        assert!(
            key.variant_chain.is_empty(),
            "expected empty chain, got {:?}",
            key.variant_chain
        );
        let resolved = region_map.config_for(key);
        assert_eq!(
            resolved, &base,
            "chain-derived effective_config must equal base when overlays/modifiers absent"
        );
    }
}

/// AC-N1: empty aggregated_region_split → every chain is empty, even when the
/// object's paint_data contains values for semantics that just didn't opt in.
#[test]
fn region_mapping_empty_aggregation_no_variants() {
    let plan = make_layer_plan();
    let stage_invocations: Vec<(slicer_ir::StageId, Vec<slicer_ir::ModuleInvocation>)> = vec![];
    let projection = RegionMappingPlanProjection {
        stage_invocations: &stage_invocations,
    };
    let configs = no_paint_configs();
    let agg = empty_aggregated();

    let objects = vec![
        painted_object(
            "obj_a",
            &[(
                "material",
                vec![PaintValue::ToolIndex(1), PaintValue::ToolIndex(2)],
            )],
        ),
        painted_object("obj_b", &[("fuzzy_skin", vec![PaintValue::Flag(true)])]),
    ];

    let region_map = execute_region_mapping_with_cap(
        &plan,
        &projection,
        &configs,
        &agg,
        &objects,
        DEFAULT_REGION_MAP_CAP,
    )
    .expect("region mapping must succeed");

    // 2 × 2 × 2 = 8 baseline entries, each with an empty variant_chain.
    assert_eq!(region_map.entries.len(), 8);
    for key in region_map.entries.keys() {
        assert!(
            key.variant_chain.is_empty(),
            "expected empty chain (no opted-in semantics), got {:?}",
            key.variant_chain
        );
    }
}

/// AC-N3: a `PaintValue::Scalar(_)` value on an opted-in semantic must
/// produce a `ScalarInRegionSplitFacetValue` error from the kernel.
#[test]
fn region_mapping_no_scalar_in_variant_chain() {
    let plan = single_region_plan("obj_a");
    let stage_invocations: Vec<(slicer_ir::StageId, Vec<slicer_ir::ModuleInvocation>)> = vec![];
    let projection = RegionMappingPlanProjection {
        stage_invocations: &stage_invocations,
    };
    let configs = no_paint_configs();
    let agg = aggregated(&["material"]);
    let objects = vec![painted_object(
        "obj_a",
        &[("material", vec![PaintValue::Scalar(0.5)])],
    )];

    let result = execute_region_mapping_with_cap(
        &plan,
        &projection,
        &configs,
        &agg,
        &objects,
        DEFAULT_REGION_MAP_CAP,
    );

    match result {
        Err(RegionMappingError::ScalarInRegionSplitFacetValue { scalar_bits, .. }) => {
            assert_eq!(scalar_bits, 0.5_f32.to_bits(), "expected scalar=0.5");
        }
        other => panic!("expected ScalarInRegionSplitFacetValue, got {:?}", other),
    }
}

/// AC-9 (packet 02 step 4): the `PaintValue::Scalar` rejection fires on
/// stroke-carried values too, with the same `scalar_bits` the facet-value
/// case asserts.
#[test]
fn region_mapping_no_scalar_in_stroke_values() {
    let plan = single_region_plan("obj_a");
    let stage_invocations: Vec<(slicer_ir::StageId, Vec<slicer_ir::ModuleInvocation>)> = vec![];
    let projection = RegionMappingPlanProjection {
        stage_invocations: &stage_invocations,
    };
    let configs = no_paint_configs();
    let agg = aggregated(&["material"]);
    let objects = vec![stroked_object(
        "obj_a",
        &[("material", vec![PaintValue::Scalar(0.5)])],
    )];

    let result = execute_region_mapping_with_cap(
        &plan,
        &projection,
        &configs,
        &agg,
        &objects,
        DEFAULT_REGION_MAP_CAP,
    );

    match result {
        Err(RegionMappingError::ScalarInRegionSplitFacetValue { scalar_bits, .. }) => {
            assert_eq!(scalar_bits, 0.5_f32.to_bits(), "expected scalar=0.5");
        }
        other => panic!("expected ScalarInRegionSplitFacetValue, got {:?}", other),
    }
}

/// AC-5: distinct chains that derive identical `ResolvedConfig` (because
/// `paint_semantic_configs` is empty) must intern to a SHARED `ConfigId`.
/// `RegionMapIR.configs` is bounded by the number of distinct configs, NOT
/// the entry count.
#[test]
fn region_mapping_config_interning() {
    let plan = single_region_plan("obj_a");
    let stage_invocations: Vec<(slicer_ir::StageId, Vec<slicer_ir::ModuleInvocation>)> = vec![];
    let projection = RegionMappingPlanProjection {
        stage_invocations: &stage_invocations,
    };
    let configs = no_paint_configs();
    let agg = aggregated(&["material"]);

    let paints = vec![(
        "material",
        vec![
            PaintValue::ToolIndex(1),
            PaintValue::ToolIndex(2),
            PaintValue::ToolIndex(3),
        ],
    )];
    let objects = vec![painted_object("obj_a", &paints)];

    let region_map = execute_region_mapping_with_cap(
        &plan,
        &projection,
        &configs,
        &agg,
        &objects,
        DEFAULT_REGION_MAP_CAP,
    )
    .expect("region mapping must succeed");

    // 4 entries — all four interned ResolvedConfigs are equal (no overlays).
    assert_eq!(region_map.entries.len(), 4);
    assert!(
        region_map.configs.len() <= region_map.entries.len(),
        "interner must not produce more configs than entries"
    );

    // Two distinct variant chains should resolve to the SAME ConfigId.
    let empty_key = region_map
        .entries
        .keys()
        .find(|k| k.variant_chain.is_empty())
        .expect("empty chain entry must exist");
    let other_key = region_map
        .entries
        .keys()
        .find(|k| !k.variant_chain.is_empty())
        .expect("non-empty chain entry must exist");
    assert_eq!(
        region_map.entries[empty_key].config, region_map.entries[other_key].config,
        "equivalent ResolvedConfigs must share a ConfigId"
    );
}

/// AC-4: explicit cross-product entry-count formula check.
/// `entries.len() == layers × active_regions × ∏(1 + K_i)`
/// — concretely 1 × 1 × (1+2) × (1+1) = 6.
#[test]
fn region_mapping_cross_product_entry_count() {
    let plan = single_region_plan("obj_a");
    let stage_invocations: Vec<(slicer_ir::StageId, Vec<slicer_ir::ModuleInvocation>)> = vec![];
    let projection = RegionMappingPlanProjection {
        stage_invocations: &stage_invocations,
    };
    let configs = no_paint_configs();
    let agg = aggregated(&["material", "fuzzy_skin"]);

    let paints = vec![
        (
            "material",
            vec![PaintValue::ToolIndex(1), PaintValue::ToolIndex(2)],
        ),
        ("fuzzy_skin", vec![PaintValue::Flag(true)]),
    ];
    let objects = vec![painted_object("obj_a", &paints)];

    let region_map = execute_region_mapping_with_cap(
        &plan,
        &projection,
        &configs,
        &agg,
        &objects,
        DEFAULT_REGION_MAP_CAP,
    )
    .expect("region mapping must succeed");

    // 1 layer × 1 active_region × (1 + 2) × (1 + 1) = 6.
    assert_eq!(region_map.entries.len(), 6);
}

/// AC-3: redirect alias — drives the same 6-chain enumeration as
/// `region_mapping_two_semantics_produces_cross_product_cardinality`, but
/// asserts the chain SET to satisfy AC-3's "enumeration" wording.
#[test]
fn region_mapping_enumerate_chains() {
    let plan = single_region_plan("obj_a");
    let stage_invocations: Vec<(slicer_ir::StageId, Vec<slicer_ir::ModuleInvocation>)> = vec![];
    let projection = RegionMappingPlanProjection {
        stage_invocations: &stage_invocations,
    };
    let configs = no_paint_configs();
    let agg = aggregated(&["material", "fuzzy_skin"]);

    let paints = vec![
        (
            "material",
            vec![PaintValue::ToolIndex(1), PaintValue::ToolIndex(2)],
        ),
        ("fuzzy_skin", vec![PaintValue::Flag(true)]),
    ];
    let objects = vec![painted_object("obj_a", &paints)];

    let region_map = execute_region_mapping_with_cap(
        &plan,
        &projection,
        &configs,
        &agg,
        &objects,
        DEFAULT_REGION_MAP_CAP,
    )
    .expect("region mapping must succeed");

    let fs = "fuzzy_skin".to_string();
    let mat = "material".to_string();
    let expected: HashSet<Vec<(String, PaintValue)>> = [
        vec![],
        vec![(fs.clone(), PaintValue::Flag(true))],
        vec![(mat.clone(), PaintValue::ToolIndex(1))],
        vec![(mat.clone(), PaintValue::ToolIndex(2))],
        vec![
            (fs.clone(), PaintValue::Flag(true)),
            (mat.clone(), PaintValue::ToolIndex(1)),
        ],
        vec![
            (fs.clone(), PaintValue::Flag(true)),
            (mat.clone(), PaintValue::ToolIndex(2)),
        ],
    ]
    .into_iter()
    .collect();
    let actual: HashSet<Vec<(String, PaintValue)>> = region_map
        .entries
        .keys()
        .map(|k| k.variant_chain.clone())
        .collect();
    assert_eq!(actual, expected);
}

// ---- ADR-0075 two-tier tool identity ---------------------------------------

/// Build an unpainted object that names a tool through the object-level
/// `extruder` host runtime key.
fn object_naming_tool(object_id: &str, tool: i64) -> ObjectMesh {
    let mut object = ObjectMesh {
        id: object_id.to_string(),
        ..Default::default()
    };
    object
        .config
        .data
        .insert("extruder".to_string(), ConfigValue::Int(tool));
    object
}

fn two_object_plan() -> LayerPlanIR {
    let mut plan = LayerPlanIR {
        schema_version: sv(1, 0, 0),
        global_layers: Vec::new(),
        object_participation: Default::default(),
    };
    let region = |object_id: &str| ActiveRegion {
        object_id: object_id.to_string(),
        region_id: 0,
        resolved_config: ResolvedConfig::default(),
        effective_layer_height: 0.2,
        catchup_z_bottom: 0.0,
        tool_index: 0,
        ..Default::default()
    };
    plan.global_layers.push(GlobalLayer {
        index: 0,
        z: 0.0,
        active_regions: vec![region("obj_a"), region("obj_b")],
        has_nonplanar: false,
        ..Default::default()
    });
    plan
}

fn nozzle_of(config: &ResolvedConfig) -> ConfigValue {
    config
        .to_config_map()
        .get("nozzle_diameter")
        .cloned()
        .expect("every resolved target carries the nozzle_diameter host key")
}

/// AC-6 (ADR-0075): an **unpainted** object that names a tool resolves that
/// tool's scope exactly as a painted region does, and the physical extruder is
/// the one `filament_map` names — not the tool index itself.
#[test]
fn unpainted_extruder_resolves_tool_scope() {
    use slicer_config::resolution::resolved_target_key;
    use slicer_config::{
        assemble_registry, resolve_scope_stack, resolve_tool_topology, ConfigScope,
        ExpansionContext, HostChannels, ResolutionTarget, ScopeDelta, ScopedConfig,
    };

    let plan = two_object_plan();
    let stage_invocations: Vec<(slicer_ir::StageId, Vec<slicer_ir::ModuleInvocation>)> = vec![];
    let projection = RegionMappingPlanProjection {
        stage_invocations: &stage_invocations,
    };
    let configs = no_paint_configs();
    let agg = aggregated(&["material"]);

    // `obj_a` is unpainted and names tool 1 through the object's `extruder`
    // key. `obj_b` reaches tool 1 through a painted `material` chain instead.
    let objects = vec![
        object_naming_tool("obj_a", 1),
        painted_object("obj_b", &[("material", vec![PaintValue::ToolIndex(1)])]),
    ];

    let registry = assemble_registry(&[], &HostChannels::from_live())
        .expect("host registry must assemble")
        .registry;
    let scoped = ScopedConfig {
        deltas: BTreeMap::from([
            (
                ConfigScope::Global,
                ScopeDelta {
                    values: BTreeMap::from([
                        ("line_width".to_owned(), ConfigValue::Float(0.45)),
                        // Extruder 0's nozzle; extruder 1's is the override below.
                        ("nozzle_diameter".to_owned(), ConfigValue::Float(0.4)),
                        // Orca's 1-based map: tool 0 → extruder 1, tool 1 →
                        // extruder 0. Deliberately NOT the identity, so a
                        // resolver that confuses the two tiers cannot pass.
                        (
                            "filament_map".to_owned(),
                            ConfigValue::List(vec![ConfigValue::Int(2), ConfigValue::Int(1)]),
                        ),
                    ]),
                },
            ),
            (
                ConfigScope::Tool(1),
                ScopeDelta {
                    values: BTreeMap::from([("line_width".to_owned(), ConfigValue::Float(0.65))]),
                },
            ),
            (
                ConfigScope::Extruder(1),
                ScopeDelta {
                    values: BTreeMap::from([(
                        "nozzle_diameter".to_owned(),
                        ConfigValue::Float(0.6),
                    )]),
                },
            ),
        ]),
        ..ScopedConfig::default()
    };
    let expansion = ExpansionContext {
        nozzle_diameter_mm: 0.4,
        ..ExpansionContext::default()
    };

    // ADR-0075: the map is 1-based on the wire and 0-based here.
    let topology = resolve_tool_topology(&scoped, &[1])
        .expect("every authored map entry names a declared extruder");
    assert_eq!(topology.tool_count, 2);
    assert_eq!(topology.extruder_count, 2);
    assert_eq!(topology.filament_map, vec![1, 0]);
    assert_eq!(topology.extruder_for_tool(1), Some(0));
    assert_eq!(topology.extruder_for_tool(0), Some(1));

    let resolve = |object_id: &str, paints: &[String], tool_index: Option<u32>| {
        resolve_scope_stack(
            &registry,
            &scoped,
            &ResolutionTarget {
                object_id: object_id.to_owned(),
                paint_semantics: paints.to_vec(),
                tool_index,
                ..ResolutionTarget::default()
            },
            &expansion,
        )
        .expect("every authored scope in this fixture is admissible")
    };
    let material = vec!["material".to_owned()];
    // Tool 1 prints on extruder 0 (0.4 mm), tool 0 on extruder 1 (0.6 mm).
    let tool_one = resolve("", &[], Some(1));
    let tool_zero = resolve("", &[], Some(0));
    assert_eq!(
        nozzle_of(&tool_one),
        ConfigValue::Float(0.4),
        "filament_map sends tool 1 to extruder 0"
    );
    assert_eq!(
        nozzle_of(&tool_zero),
        ConfigValue::Float(0.6),
        "filament_map sends tool 0 to extruder 1"
    );

    let default_config = ResolvedConfig::default();
    let resolved_configs = BTreeMap::from([
        (
            resolved_target_key("obj_a", &[], &[], Some(1)),
            tool_one.clone(),
        ),
        (
            resolved_target_key("obj_b", &[], &[], None),
            resolve("obj_b", &[], None),
        ),
        (
            resolved_target_key("obj_b", &[], &material, Some(1)),
            resolve("obj_b", &material, Some(1)),
        ),
    ]);

    let region_map = execute_region_mapping_inner(
        &plan,
        &projection,
        &configs,
        &agg,
        &objects,
        Some((&resolved_configs, &default_config)),
        DEFAULT_REGION_MAP_CAP,
        None,
    )
    .expect("region mapping must succeed");

    let key_for = |object_id: &str, chain: Vec<(String, PaintValue)>| RegionKey {
        global_layer_index: 0,
        object_id: object_id.to_string(),
        region_id: 0,
        variant_chain: chain,
    };

    // The unpainted object's base region: tool 1 from the object's `extruder`,
    // extruder 0 from `filament_map`.
    let unpainted = region_map.config_for(&key_for("obj_a", vec![]));
    assert_eq!(
        unpainted.line_width, 0.65,
        "an unpainted object naming tool 1 must receive tool_config:1 line_width"
    );
    assert_eq!(
        nozzle_of(unpainted),
        ConfigValue::Float(0.4),
        "the same region must receive extruder 0's nozzle, not tool 1's own index"
    );

    // The painted region reaching the same tool resolves the same config, so
    // the two tool-identity paths cannot disagree.
    let painted = region_map.config_for(&key_for(
        "obj_b",
        vec![("material".to_string(), PaintValue::ToolIndex(1))],
    ));
    assert_eq!(
        painted.line_width, unpainted.line_width,
        "painted tool 1 and unpainted object tool 1 must resolve identically"
    );
    assert_eq!(nozzle_of(painted), nozzle_of(unpainted));

    // An object with no tool reference still inherits the print-wide config.
    let plain = region_map.config_for(&key_for("obj_b", vec![]));
    assert_eq!(
        plain.line_width, 0.45,
        "a region with no tool identity keeps the global line_width"
    );
}

/// ADR-0075 (In-scope): unpainted tool identity is
/// `("material", ToolIndex(n))` → `extensions["extruder"]` → `0`.
///
/// The `0` is not cosmetic. `dispatch::resolve_region_tool_index` and
/// `LayerSelection::resolve_region_tool_index_with_selection` both default a
/// region with no authored tool to tool 0, so a region mapper that answered
/// "no tool" would resolve its own config from the object tier while the
/// geometry around it was dispatched as tool 0.
#[test]
fn unpainted_tool_identity_falls_back_to_tool_zero() {
    use std::collections::HashMap;

    use slicer_ir::ModifierVolume;

    let object_config: HashMap<String, ConfigValue> = HashMap::new();
    let modifiers: Vec<ModifierVolume> = Vec::new();

    assert_eq!(
        resolve_region_tool_index(&[], &object_config, &modifiers),
        Some(0),
        "an object that names no tool prints on tool 0, matching dispatch and          LayerSelection"
    );

    // The paint chain still outranks both fallbacks, and the authored
    // `extruder` still outranks the `0`.
    assert_eq!(
        resolve_region_tool_index(
            &[("material".to_string(), PaintValue::ToolIndex(2))],
            &object_config,
            &modifiers,
        ),
        Some(2),
        "a painted tool wins over the object fallback"
    );
    let authored: HashMap<String, ConfigValue> =
        HashMap::from([("extruder".to_string(), ConfigValue::Int(1))]);
    assert_eq!(
        resolve_region_tool_index(&[], &authored, &modifiers),
        Some(1),
        "an authored extensions[\"extruder\"] wins over the 0 fallback"
    );
}

// ---- ADR-0075 tool-index target lookup -------------------------------------

/// The hand-built target map both tests below share: the tool-less column of
/// one object, with a distinct `line_width` per paint chain. No `Some(0)` or
/// `Some(1)` key exists, which is the shape a harness that predates the
/// two-tier model supplies.
fn tool_less_targets(
    fuzzy_line_width: f64,
    plain_line_width: f64,
) -> BTreeMap<String, ResolvedConfig> {
    use slicer_config::resolution::resolved_target_key;

    let fuzzy = vec!["fuzzy_skin".to_owned()];
    BTreeMap::from([
        (
            resolved_target_key("obj_a", &[], &[], None),
            ResolvedConfig {
                line_width: plain_line_width,
                ..ResolvedConfig::default()
            },
        ),
        (
            resolved_target_key("obj_a", &[], &fuzzy, None),
            ResolvedConfig {
                line_width: fuzzy_line_width,
                ..ResolvedConfig::default()
            },
        ),
    ])
}

/// Map one fuzzy-skin-painted `obj_a` through the kernel with `targets`.
fn map_fuzzy_object(targets: &BTreeMap<String, ResolvedConfig>, object: ObjectMesh) -> RegionMapIR {
    let plan = single_region_plan("obj_a");
    let stage_invocations: Vec<(slicer_ir::StageId, Vec<slicer_ir::ModuleInvocation>)> = vec![];
    let projection = RegionMappingPlanProjection {
        stage_invocations: &stage_invocations,
    };
    let default_config = ResolvedConfig::default();
    execute_region_mapping_inner(
        &plan,
        &projection,
        &no_paint_configs(),
        &aggregated(&["fuzzy_skin"]),
        &[object],
        Some((targets, &default_config)),
        DEFAULT_REGION_MAP_CAP,
        None,
    )
    .expect("region mapping must succeed")
}

/// The key of `obj_a`'s fuzzy-skin variant chain at layer 0.
fn fuzzy_chain_key() -> RegionKey {
    RegionKey {
        global_layer_index: 0,
        object_id: "obj_a".to_string(),
        region_id: 0,
        variant_chain: vec![("fuzzy_skin".to_string(), PaintValue::Flag(true))],
    }
}

/// ADR-0075 (review fix): a region whose tool index is the **unauthored
/// default** `0` retries the tool-less target when the map precomputes no
/// tool-0 entry, so a partial map keeps applying its paint overrides instead of
/// silently dropping them for the base config.
///
/// The fixture holds no `Some(0)` key at all, so without the retry the
/// fuzzy-skin chain resolves the plain object target (`0.45`) rather than its
/// own (`0.8`). Production precomputes both columns for every `0..tool_count`
/// (`resolve_runtime_scopes`), which is why this fallback cannot change a real
/// slice.
#[test]
fn unauthored_tool_retries_the_tool_less_target() {
    let targets = tool_less_targets(0.8, 0.45);
    let object = painted_object("obj_a", &[("fuzzy_skin", vec![PaintValue::Flag(true)])]);
    let region_map = map_fuzzy_object(&targets, object);

    assert_eq!(
        region_map
            .config_for(&RegionKey {
                variant_chain: Vec::new(),
                ..fuzzy_chain_key()
            })
            .line_width,
        0.45,
        "the empty chain keeps the plain object target"
    );
    assert_eq!(
        region_map.config_for(&fuzzy_chain_key()).line_width,
        0.8,
        "an unauthored tool-0 region must retry the tool-less fuzzy_skin target, \
         not fall back to the plain object config"
    );
}

/// ADR-0075 (review fix): the retry above is restricted to the unauthored
/// default. A region that **names** a tool — here `extruder = 1` on the object —
/// must not inherit the tool-less target when the map holds no tool-1 entry,
/// because that would hide a missing precompute for the tool it asked for.
///
/// Same map as [`unauthored_tool_retries_the_tool_less_target`], which pins that
/// this exact `0.8` fuzzy-skin entry *is* reachable for the unauthored case, so
/// the `0.45` below cannot pass by the fixture being empty.
#[test]
fn authored_tool_never_retries_the_tool_less_target() {
    let targets = tool_less_targets(0.8, 0.45);
    let mut object = painted_object("obj_a", &[("fuzzy_skin", vec![PaintValue::Flag(true)])]);
    object
        .config
        .data
        .insert("extruder".to_string(), ConfigValue::Int(1));
    let region_map = map_fuzzy_object(&targets, object);

    assert_eq!(
        region_map.config_for(&fuzzy_chain_key()).line_width,
        0.45,
        "an object naming tool 1 with no precomputed tool-1 target falls back to the \
         object's base config, never to the tool-less fuzzy_skin target"
    );
}

// ---- ADR-0075 modifier sub-region tool identity ----------------------------

/// Two-tier scope fixture for the unpainted modifier sub-region tests.
///
/// `filament_map = [2, 1]` (Orca 1-based) sends **tool 0 → extruder 1**
/// (0.6 mm nozzle) and **tool 1 → extruder 0** (0.4 mm nozzle), so the two
/// tiers disagree on purpose. `line_width` carries a distinct authored value at
/// every tool tier and at the print default, which makes all three arms of the
/// tool-identity chain observable: no tool → `0.45`, tool 0 → `0.5`, tool 1 →
/// `0.65`.
fn two_tier_scope() -> (
    slicer_config::ConfigSchemaRegistry,
    slicer_config::ScopedConfig,
    slicer_config::ExpansionContext,
) {
    use slicer_config::{
        assemble_registry, ConfigScope, ExpansionContext, HostChannels, ScopeDelta, ScopedConfig,
    };

    let registry = assemble_registry(&[], &HostChannels::from_live())
        .expect("host registry must assemble")
        .registry;
    let scoped = ScopedConfig {
        deltas: BTreeMap::from([
            (
                ConfigScope::Global,
                ScopeDelta {
                    values: BTreeMap::from([
                        ("line_width".to_owned(), ConfigValue::Float(0.45)),
                        // Extruder 0's nozzle; extruder 1's is the override below.
                        ("nozzle_diameter".to_owned(), ConfigValue::Float(0.4)),
                        (
                            "filament_map".to_owned(),
                            ConfigValue::List(vec![ConfigValue::Int(2), ConfigValue::Int(1)]),
                        ),
                    ]),
                },
            ),
            (
                ConfigScope::Tool(0),
                ScopeDelta {
                    values: BTreeMap::from([("line_width".to_owned(), ConfigValue::Float(0.5))]),
                },
            ),
            (
                ConfigScope::Tool(1),
                ScopeDelta {
                    values: BTreeMap::from([("line_width".to_owned(), ConfigValue::Float(0.65))]),
                },
            ),
            (
                ConfigScope::Extruder(1),
                ScopeDelta {
                    values: BTreeMap::from([(
                        "nozzle_diameter".to_owned(),
                        ConfigValue::Float(0.6),
                    )]),
                },
            ),
        ]),
        ..ScopedConfig::default()
    };
    let expansion = ExpansionContext {
        nozzle_diameter_mm: 0.4,
        ..ExpansionContext::default()
    };
    (registry, scoped, expansion)
}

fn resolve_two_tier_target(
    registry: &slicer_config::ConfigSchemaRegistry,
    scoped: &slicer_config::ScopedConfig,
    expansion: &slicer_config::ExpansionContext,
    modifier_ids: &[String],
    tool_index: Option<u32>,
) -> ResolvedConfig {
    use slicer_config::{resolve_scope_stack, ResolutionTarget};

    resolve_scope_stack(
        registry,
        scoped,
        &ResolutionTarget {
            object_id: "obj_a".to_owned(),
            modifier_ids: modifier_ids.to_vec(),
            tool_index,
            ..ResolutionTarget::default()
        },
        expansion,
    )
    .expect("every authored scope in this fixture is admissible")
}

/// The host's precomputed target map for one object, in the shape
/// `resolve_runtime_scopes` builds: every (modifier subset x tool) pair,
/// including the tool-less `None` column.
fn two_tier_targets(
    registry: &slicer_config::ConfigSchemaRegistry,
    scoped: &slicer_config::ScopedConfig,
    expansion: &slicer_config::ExpansionContext,
    modifier_ids: &[String],
) -> BTreeMap<String, ResolvedConfig> {
    use slicer_config::resolution::resolved_target_key;

    let empty: Vec<String> = Vec::new();
    let mut targets = BTreeMap::new();
    for modifiers in [&empty, modifier_ids] {
        for tool_index in [None, Some(0), Some(1)] {
            targets.insert(
                resolved_target_key("obj_a", modifiers, &[], tool_index),
                resolve_two_tier_target(registry, scoped, expansion, modifiers, tool_index),
            );
        }
    }
    targets
}

/// Map one unpainted object carrying `modifier` through the kernel, returning
/// the region map plus the modifier's Tier-2 sub-region id at z = 0.5.
fn map_unpainted_object_with_modifier(
    object: ObjectMesh,
    modifier: &slicer_ir::ModifierVolume,
    targets: &BTreeMap<String, ResolvedConfig>,
) -> (RegionMapIR, u64) {
    let mut plan = single_region_plan(&object.id);
    plan.global_layers[0].z = 0.5;
    let stage_invocations: Vec<(slicer_ir::StageId, Vec<slicer_ir::ModuleInvocation>)> = vec![];
    let projection = RegionMappingPlanProjection {
        stage_invocations: &stage_invocations,
    };
    let default_config = ResolvedConfig::default();
    let region_map = execute_region_mapping_inner(
        &plan,
        &projection,
        &no_paint_configs(),
        &empty_aggregated(),
        &[object],
        Some((targets, &default_config)),
        DEFAULT_REGION_MAP_CAP,
        None,
    )
    .expect("region mapping must succeed");
    let footprint = slicer_core::slice_mesh_ex(&modifier.mesh, &[0.5])
        .into_iter()
        .next()
        .expect("the modifier cube must slice at z = 0.5");
    let sub_id = slicer_ir::modifier_sub_region_id(0, "obj_a", &footprint);
    (region_map, sub_id)
}

/// AC-6 (ADR-0075) on the modifier leg: an **unpainted** object naming tool 1
/// through its authored `extruder` must mint its modifier sub-regions with tool
/// 1's scope too — tool 1's `line_width` and the nozzle of the extruder
/// `filament_map` sends tool 1 to.
///
/// The sub-region path used to hardcode `tool_index: None`, so it resolved the
/// tool-less target: the object's tier minus every tool and extruder delta.
/// The fixture precomputes that tool-less target as well (`two_tier_targets`),
/// exactly as `resolve_runtime_scopes` does, so restoring `None` cannot pass by
/// finding the map empty — it resolves `0.45` and the assertions below fail.
#[test]
fn unpainted_modifier_sub_region_resolves_object_tool_scope() {
    let (registry, scoped, expansion) = two_tier_scope();

    // The fixture is discriminating: one distinct `line_width` per tool arm.
    let no_modifiers: Vec<String> = Vec::new();
    let target = |tool_index| {
        resolve_two_tier_target(&registry, &scoped, &expansion, &no_modifiers, tool_index)
    };
    assert_eq!(target(None).line_width, 0.45, "print default line_width");
    assert_eq!(target(Some(0)).line_width, 0.5, "tool 0's line_width");
    assert_eq!(target(Some(1)).line_width, 0.65, "tool 1's line_width");

    // Parameter modifier covering x 0..10 of the layer; its own delta must
    // still be stamped onto the sub-region.
    let modifier = modifier_volume("mod-a", 0.0, 10.0, "support_type", "tree(auto)");
    let modifier_ids = vec![modifier.id.clone()];
    let mut object = object_naming_tool("obj_a", 1);
    object.modifier_volumes = vec![modifier.clone()];

    let targets = two_tier_targets(&registry, &scoped, &expansion, &modifier_ids);
    let (region_map, sub_id) = map_unpainted_object_with_modifier(object, &modifier, &targets);

    let key_for = |region_id: u64| RegionKey {
        global_layer_index: 0,
        object_id: "obj_a".to_string(),
        region_id,
        variant_chain: Vec::new(),
    };

    // The parent region resolves tool 1 (0.65 mm width, extruder 0's nozzle).
    let base = region_map.config_for(&key_for(0));
    assert_eq!(
        base.line_width, 0.65,
        "the unpainted object's base region must resolve tool 1's line_width"
    );

    let sub = region_map.config_for(&key_for(sub_id));
    assert_eq!(
        sub.line_width, 0.65,
        "an unpainted modifier sub-region on a tool-1 object must resolve tool 1's line_width, \
         not the tool-less object tier"
    );
    assert_eq!(
        nozzle_of(sub),
        ConfigValue::Float(0.4),
        "tool 1 prints on extruder 0, so the sub-region keeps the 0.4 mm nozzle"
    );
    assert_eq!(
        sub.extensions.get("support_type"),
        Some(&ConfigValue::String("tree(auto)".to_string())),
        "the owning modifier's own delta still stamps onto its sub-region; got extensions={:?}",
        sub.extensions
    );
}

/// AC-6 (ADR-0075): when the **modifier** volume authors `extruder`, that value
/// outranks the object's fallback (`0`) on the modifier sub-region path,
/// matching the painted-modifier path and `layer_executor`'s
/// last-writer-wins order.
///
/// The object authors no tool, so the object arm of the chain is `Some(0)`:
/// tool 0 → extruder 1 → the 0.6 mm nozzle. The modifier's `extruder = 1` must
/// win, giving tool 1's `0.65` width and extruder 0's `0.4` nozzle. All three
/// candidate targets are precomputed, so the assertion distinguishes the
/// modifier arm (`0.65` / `0.4`) from the object fallback (`0.5` / `0.6`) and
/// from the tool-less arm (`0.45`).
#[test]
fn unpainted_modifier_authored_extruder_drives_sub_region_tool_scope() {
    use std::collections::HashMap;

    let (registry, scoped, expansion) = two_tier_scope();

    let no_modifiers: Vec<String> = Vec::new();
    let object_arm =
        resolve_two_tier_target(&registry, &scoped, &expansion, &no_modifiers, Some(0));
    assert_eq!(object_arm.line_width, 0.5, "tool 0's line_width");
    assert_eq!(
        nozzle_of(&object_arm),
        ConfigValue::Float(0.6),
        "tool 0 prints on extruder 1"
    );

    let modifier = slicer_ir::ModifierVolume::new(
        "mod-a".to_string(),
        modifier_cube_mesh(0.0, 10.0),
        slicer_ir::ConfigDelta {
            fields: HashMap::from([("extruder".to_string(), ConfigValue::Int(1))]),
        },
        0,
        slicer_ir::ModifierKind::ParameterModifier,
    );
    let modifier_ids = vec![modifier.id.clone()];
    let mut object = ObjectMesh {
        id: "obj_a".to_string(),
        ..Default::default()
    };
    object.modifier_volumes = vec![modifier.clone()];

    let targets = two_tier_targets(&registry, &scoped, &expansion, &modifier_ids);
    let (region_map, sub_id) = map_unpainted_object_with_modifier(object, &modifier, &targets);

    let sub = region_map.config_for(&RegionKey {
        global_layer_index: 0,
        object_id: "obj_a".to_string(),
        region_id: sub_id,
        variant_chain: Vec::new(),
    });
    assert_eq!(
        sub.line_width, 0.65,
        "a modifier authoring extruder = 1 must resolve tool 1's line_width, \
         not the object's tool-0 fallback"
    );
    assert_eq!(
        nozzle_of(sub),
        ConfigValue::Float(0.4),
        "tool 1 prints on extruder 0, so the sub-region keeps the 0.4 mm nozzle"
    );
}
