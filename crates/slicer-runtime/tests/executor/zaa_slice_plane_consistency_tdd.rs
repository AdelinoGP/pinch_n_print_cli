//! AC-3 (packet `orca-feature-gaps_74`): every slice-plane reader agrees on
//! `lo + zaa_min_z` for layer >= 1 when `zaa_enabled = true`.

#![allow(missing_docs)]

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use slicer_core::algos::prepass_slice::{
    execute_prepass_slice_single_layer, layer_sample_plane_z_for_object, zaa_slice_plane_z,
};
use slicer_core::algos::region_mapping::RegionMappingPlanProjection;
use slicer_ir::{
    ActiveRegion, BoundingBox3, ConfigDelta, ConfigValue, ExPolygon, GlobalLayer,
    IndexedTriangleSet, LayerPlanIR, MeshIR, ModifierKind, ModifierVolume, ObjectConfig,
    ObjectMesh, Point2, Point3, Polygon, RegionId, RegionKey, RegionMapIR, RegionPlan,
    ResolvedConfig, SliceIR, SlicedRegion, Transform3d,
};
use slicer_runtime::builtins::support_analysis_producer::commit_support_analysis_builtin;
use slicer_runtime::Blackboard;

fn identity_transform() -> Transform3d {
    Transform3d {
        matrix: [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ],
    }
}

fn box_mesh(top: f32) -> IndexedTriangleSet {
    IndexedTriangleSet {
        vertices: vec![
            Point3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            Point3 {
                x: 10.0,
                y: 0.0,
                z: 0.0,
            },
            Point3 {
                x: 10.0,
                y: 10.0,
                z: 0.0,
            },
            Point3 {
                x: 0.0,
                y: 10.0,
                z: 0.0,
            },
            Point3 {
                x: 0.0,
                y: 0.0,
                z: top,
            },
            Point3 {
                x: 10.0,
                y: 0.0,
                z: top,
            },
            Point3 {
                x: 10.0,
                y: 10.0,
                z: top,
            },
            Point3 {
                x: 0.0,
                y: 10.0,
                z: top,
            },
        ],
        indices: vec![
            0, 1, 2, 0, 2, 3, // bottom
            4, 6, 5, 4, 7, 6, // top
            0, 4, 5, 0, 5, 1, // front
            1, 5, 6, 1, 6, 2, // right
            2, 6, 7, 2, 7, 3, // back
            3, 7, 4, 3, 4, 0, // left
        ],
    }
}

fn zaa_config(enabled: bool) -> ResolvedConfig {
    ResolvedConfig {
        support_enabled: true,
        extensions: BTreeMap::from([
            ("zaa_enabled".to_string(), ConfigValue::Bool(enabled)),
            ("zaa_min_z".to_string(), ConfigValue::Float(0.05)),
            (
                "zaa_minimize_perimeter_height".to_string(),
                ConfigValue::Float(35.0),
            ),
        ]),
        ..Default::default()
    }
}

fn active_region(object_id: &str, region_id: RegionId, config: &ResolvedConfig) -> ActiveRegion {
    ActiveRegion {
        object_id: object_id.to_string(),
        region_id,
        resolved_config: config.clone(),
        effective_layer_height: 0.2,
        ..Default::default()
    }
}

fn region_map_for(enabled: bool) -> RegionMapIR {
    let mut map = RegionMapIR::default();
    let config = map.intern_config(zaa_config(enabled));
    for layer_index in [0_u32, 1_u32] {
        map.entries.insert(
            RegionKey {
                global_layer_index: layer_index,
                object_id: "wedge".to_string(),
                region_id: 0,
                variant_chain: Vec::new(),
            },
            RegionPlan {
                config,
                ..Default::default()
            },
        );
    }
    map
}

fn rect_expoly(x0: f32, y0: f32, x1: f32, y1: f32) -> ExPolygon {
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

fn wedge_mesh(top: f32, modifier: Option<IndexedTriangleSet>) -> MeshIR {
    let modifier_volumes = modifier
        .map(|mesh| {
            vec![
                // exhaustive: fixture pins every ModifierVolume field explicitly
                ModifierVolume {
                    id: "mod".to_string(),
                    mesh,
                    config_delta: ConfigDelta {
                        fields: HashMap::new(),
                    },
                    priority: 0,
                    kind: ModifierKind::ParameterModifier,
                },
            ]
        })
        .unwrap_or_default();
    MeshIR {
        schema_version: slicer_ir::SemVer {
            major: 1,
            minor: 0,
            patch: 0,
        },
        objects: vec![ObjectMesh {
            id: "wedge".to_string(),
            mesh: box_mesh(top),
            transform: identity_transform(),
            config: ObjectConfig {
                data: HashMap::new(),
            },
            modifier_volumes,
            paint_data: None,
            ..Default::default()
        }],
        build_volume: BoundingBox3 {
            min: Point3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            max: Point3 {
                x: 200.0,
                y: 200.0,
                z: 200.0,
            },
        },
    }
}

#[test]
fn zaa_slice_plane_is_lo_plus_min_z_on_layer_one() {
    let map = region_map_for(true);
    assert_eq!(zaa_slice_plane_z(1, 0.4, 0.2, Some(0.05)), Ok(0.25));
    assert_eq!(
        layer_sample_plane_z_for_object(Some(&map), 1, "wedge", 0.4, 0.2),
        Ok(0.25)
    );
    assert_eq!(
        layer_sample_plane_z_for_object(None, 1, "wedge", 0.4, 0.2),
        Ok(0.30)
    );
}

#[test]
fn zaa_slice_plane_consistency() {
    // A 10x10x0.255 box: at layer 1 (band [0.2, 0.4]) the canonical ZAA plane
    // lo + 0.05 = 0.25 hits it, while the midpoint 0.30 misses it.
    let top = 0.255_f32;
    let mesh = wedge_mesh(top, None);
    let layer = GlobalLayer {
        index: 1,
        z: 0.4,
        active_regions: vec![active_region("wedge", 0, &zaa_config(true))],
        ..Default::default()
    };
    let enabled_map = region_map_for(true);
    let disabled_map = region_map_for(false);

    // 1. PrePass::Slice samples at 0.25 (hits) with ZAA enabled, and at the
    //    midpoint 0.30 (misses) with ZAA disabled.
    let enabled_slice = execute_prepass_slice_single_layer(&mesh, &layer, Some(&enabled_map))
        .expect("zaa slice succeeds");
    assert!(
        !enabled_slice.regions[0].polygons.is_empty(),
        "PrePass::Slice must sample at lo + 0.05 = 0.25 and hit the 0.255 box"
    );
    let disabled_slice = execute_prepass_slice_single_layer(&mesh, &layer, Some(&disabled_map))
        .expect("disabled slice succeeds");
    assert!(
        disabled_slice.regions[0].polygons.is_empty(),
        "zaa_enabled=false keeps midpoint 0.30, above the 0.255 box"
    );

    // 2. region_mapping re-derives modifier footprints on the same plane: the
    //    parameter-modifier box (top 0.255) yields a modifier sub-region entry
    //    only when ZAA is enabled (plane 0.25 hits it; midpoint 0.30 misses).
    let modifier_mesh = wedge_mesh(top, Some(box_mesh(top)));
    let plan = LayerPlanIR {
        global_layers: vec![GlobalLayer {
            index: 1,
            z: 0.4,
            active_regions: vec![active_region("wedge", 0, &zaa_config(true))],
            ..Default::default()
        }],
        ..Default::default()
    };
    let stage_invocations: Vec<(slicer_ir::StageId, Vec<slicer_ir::ModuleInvocation>)> = Vec::new();
    let projection = RegionMappingPlanProjection {
        stage_invocations: &stage_invocations,
    };
    let empty_paint = BTreeMap::new();
    let empty_split = BTreeMap::new();

    let mapped_enabled = slicer_core::algos::region_mapping::execute_region_mapping(
        &plan,
        &projection,
        &empty_paint,
        &empty_split,
        &modifier_mesh.objects,
    )
    .expect("region mapping (ZAA enabled) succeeds");
    assert!(
        mapped_enabled
            .entries
            .keys()
            .any(|key| key.object_id == "wedge"
                && slicer_ir::is_modifier_namespace_id(key.region_id)),
        "region_mapping must sample modifier footprint at 0.25 and mint a sub-region"
    );

    let disabled_plan = LayerPlanIR {
        global_layers: vec![GlobalLayer {
            index: 1,
            z: 0.4,
            active_regions: vec![active_region("wedge", 0, &zaa_config(false))],
            ..Default::default()
        }],
        ..Default::default()
    };
    let mapped_disabled = slicer_core::algos::region_mapping::execute_region_mapping(
        &disabled_plan,
        &projection,
        &empty_paint,
        &empty_split,
        &modifier_mesh.objects,
    )
    .expect("region mapping (ZAA disabled) succeeds");
    assert!(
        !mapped_disabled
            .entries
            .keys()
            .any(|key| key.object_id == "wedge"
                && slicer_ir::is_modifier_namespace_id(key.region_id)),
        "disabled mapping samples midpoint 0.30, misses the 0.255 modifier, mints no sub-region"
    );

    // 3. support_analysis_producer samples support-enforcer modifier volumes
    //    on the same plane: the enforcer box (top 0.255) covers the layer-1
    //    slice only when ZAA is enabled.
    for enabled in [true, false] {
        // exhaustive: fixture pins every ModifierVolume field explicitly
        let modifier_volume = ModifierVolume {
            id: "enforcer".to_string(),
            mesh: box_mesh(top),
            config_delta: ConfigDelta {
                fields: HashMap::new(),
            },
            priority: 0,
            kind: ModifierKind::SupportEnforcer,
        };
        let support_mesh = MeshIR {
            schema_version: slicer_ir::SemVer {
                major: 1,
                minor: 0,
                patch: 0,
            },
            objects: vec![ObjectMesh {
                id: "object".to_string(),
                mesh: box_mesh(top),
                transform: identity_transform(),
                config: ObjectConfig {
                    data: HashMap::new(),
                },
                modifier_volumes: vec![modifier_volume],
                paint_data: None,
                ..Default::default()
            }],
            build_volume: BoundingBox3 {
                min: Point3 {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                },
                max: Point3 {
                    x: 200.0,
                    y: 200.0,
                    z: 200.0,
                },
            },
        };
        let config = zaa_config(enabled);
        let mut blackboard = Blackboard::new(Arc::new(support_mesh), 2);
        let global_layers = vec![
            GlobalLayer {
                index: 0,
                z: 0.2,
                active_regions: vec![active_region("object", 3, &config)],
                ..Default::default()
            },
            GlobalLayer {
                index: 1,
                z: 0.4,
                active_regions: vec![active_region("object", 3, &config)],
                ..Default::default()
            },
        ];
        blackboard
            .commit_layer_plan(Arc::new(LayerPlanIR {
                global_layers,
                ..Default::default()
            }))
            .expect("commit layer plan");
        let slices = vec![
            SliceIR {
                global_layer_index: 0,
                regions: vec![SlicedRegion {
                    object_id: "object".to_string(),
                    region_id: 3,
                    effective_layer_height: 0.2,
                    polygons: vec![rect_expoly(1.0, 1.0, 3.0, 3.0)],
                    ..Default::default()
                }],
                ..Default::default()
            },
            SliceIR {
                global_layer_index: 1,
                regions: vec![SlicedRegion {
                    object_id: "object".to_string(),
                    region_id: 3,
                    effective_layer_height: 0.2,
                    polygons: vec![rect_expoly(0.0, 0.0, 4.0, 4.0)],
                    ..Default::default()
                }],
                ..Default::default()
            },
        ];
        blackboard
            .commit_slice_ir(Arc::new(slices))
            .expect("commit slices");
        let mut rm = RegionMapIR::default();
        let config_id = rm.intern_config(config.clone());
        for layer_index in [0_u32, 1_u32] {
            rm.entries.insert(
                RegionKey {
                    global_layer_index: layer_index,
                    object_id: "object".to_string(),
                    region_id: 3,
                    variant_chain: Vec::new(),
                },
                RegionPlan {
                    config: config_id,
                    ..Default::default()
                },
            );
        }
        blackboard
            .commit_region_map(Arc::new(rm))
            .expect("commit region map");
        commit_support_analysis_builtin(&mut blackboard, &config)
            .expect("support analysis succeeds");
        let analysis = blackboard.support_analysis().expect("support analysis IR");
        assert!(
            !analysis.candidates.is_empty(),
            "population guard: overhang fixture emits a support candidate (enabled={enabled})"
        );
        let enforced = analysis
            .candidates
            .iter()
            .any(|candidate| candidate.enforced);
        assert_eq!(
            enforced, enabled,
            "support_analysis_producer must sample enforcer modifier at lo+0.05 when ZAA is enabled"
        );
    }
}
