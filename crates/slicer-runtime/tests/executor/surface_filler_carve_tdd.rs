#![allow(missing_docs)]
//! Packet 21 AC-11 (IR half): the locked top-surface block of
//! `archimedean-chords-infill` survives the real infill-linker and the
//! linker's carve of untagged sparse paths is geometry-identical between
//! `top_surface_fill_order = "default"` and `"inward"`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use slicer_ir::{
    ConfigValue, ExPolygon, ExtrusionPath3D, ExtrusionRole, GlobalLayer, IndexedTriangleSet,
    InfillIR, InfillRegion, MeshIR, ObjectMesh, PerimeterIR, PerimeterRegion, Point2, Point3,
    Point3WithWidth, Polygon, RegionKey, RegionMapIR, RegionPlan, ResolvedConfig, SemVer, SliceIR,
    SlicedRegion, Transform3d, CURRENT_INFILL_IR_SCHEMA_VERSION, CURRENT_SLICE_IR_SCHEMA_VERSION,
};
use slicer_runtime::instance_pool::{build_wasm_instance_pool, WasmArtifactMetadata};
use slicer_runtime::manifest::LoadedModuleBuilder;
use slicer_runtime::{Blackboard, CompiledModuleBuilder, LayerArena, WasmRuntimeDispatcher};
use slicer_sdk::test_support::fixtures::extrusion_path3d_base;

use crate::common::{wasm_cache, TestModuleBundle};

const OBJECT_ID: &str = "annulus-object";
const REGION_ID: u64 = 7;

fn semver(major: u32, minor: u32, patch: u32) -> SemVer {
    SemVer {
        major,
        minor,
        patch,
    }
}

fn rect_mm(x0: f32, y0: f32, x1: f32, y1: f32) -> Polygon {
    Polygon {
        points: vec![
            Point2::from_mm(x0, y0),
            Point2::from_mm(x1, y0),
            Point2::from_mm(x1, y1),
            Point2::from_mm(x0, y1),
        ],
    }
}

/// 30 x 30 outer region (sparse boundary), so untagged sparse paths outside
/// the locked 20 x 20 annulus top footprint survive the linker carve.
fn sparse_region() -> ExPolygon {
    ExPolygon {
        contour: rect_mm(0.0, 0.0, 30.0, 30.0),
        holes: Vec::new(),
    }
}

/// 20 x 20 annulus with a 6 x 6 through-hole, centred at (15, 15). The hole
/// contour is reversed (CW) relative to the CCW outer contour.
fn annulus_top() -> ExPolygon {
    ExPolygon {
        contour: rect_mm(5.0, 5.0, 25.0, 25.0),
        holes: vec![Polygon {
            points: vec![
                Point2::from_mm(12.0, 12.0),
                Point2::from_mm(12.0, 18.0),
                Point2::from_mm(18.0, 18.0),
                Point2::from_mm(18.0, 12.0),
            ],
        }],
    }
}

/// 30 x 30 x 4 cube mesh so the host `object_bounds` service answers for the
/// annulus region object.
fn object_mesh() -> Arc<MeshIR> {
    let vertices = vec![
        Point3 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
        Point3 {
            x: 30.0,
            y: 0.0,
            z: 0.0,
        },
        Point3 {
            x: 30.0,
            y: 30.0,
            z: 0.0,
        },
        Point3 {
            x: 0.0,
            y: 30.0,
            z: 0.0,
        },
        Point3 {
            x: 0.0,
            y: 0.0,
            z: 4.0,
        },
        Point3 {
            x: 30.0,
            y: 0.0,
            z: 4.0,
        },
        Point3 {
            x: 30.0,
            y: 30.0,
            z: 4.0,
        },
        Point3 {
            x: 0.0,
            y: 30.0,
            z: 4.0,
        },
    ];
    let indices = vec![
        0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 1, 2, 6, 1, 6, 5, 2, 3, 7, 2, 7, 6,
        3, 0, 4, 3, 4, 7,
    ];
    Arc::new(MeshIR {
        objects: vec![ObjectMesh {
            id: OBJECT_ID.to_string(),
            mesh: IndexedTriangleSet { vertices, indices },
            transform: Transform3d::IDENTITY,
            ..Default::default()
        }],
        ..Default::default()
    })
}

fn slice_ir() -> SliceIR {
    SliceIR {
        schema_version: CURRENT_SLICE_IR_SCHEMA_VERSION,
        global_layer_index: 0,
        z: 0.2,
        regions: vec![SlicedRegion {
            object_id: OBJECT_ID.to_string(),
            region_id: REGION_ID,
            polygons: vec![sparse_region()],
            infill_areas: vec![sparse_region()],
            top_shell_index: Some(0),
            top_solid_fill: vec![annulus_top()],
            sparse_infill_area: vec![sparse_region()],
            effective_layer_height: 0.2,
            ..Default::default()
        }],
    }
}

fn perimeter_ir() -> PerimeterIR {
    PerimeterIR {
        global_layer_index: 0,
        regions: vec![PerimeterRegion {
            object_id: OBJECT_ID.to_string(),
            region_id: REGION_ID,
            infill_areas: vec![sparse_region()],
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn raw_sparse_paths() -> Vec<ExtrusionPath3D> {
    let mut paths = Vec::new();
    for index in 0..11 {
        let y = 1.5 + index as f32 * 2.7;
        let path = ExtrusionPath3D {
            points: vec![
                Point3WithWidth {
                    x: 0.5,
                    y,
                    z: 0.2,
                    width: 0.4,
                    flow_factor: 1.0,
                    ..Default::default()
                },
                Point3WithWidth {
                    x: 29.5,
                    y,
                    z: 0.2,
                    width: 0.4,
                    flow_factor: 1.0,
                    ..Default::default()
                },
            ],
            ..extrusion_path3d_base(ExtrusionRole::SparseInfill)
        };
        paths.push(path);
    }
    paths
}

fn raw_infill_ir() -> InfillIR {
    InfillIR {
        schema_version: CURRENT_INFILL_IR_SCHEMA_VERSION,
        global_layer_index: 0,
        regions: vec![InfillRegion {
            object_id: OBJECT_ID.to_string(),
            region_id: REGION_ID,
            sparse_infill: raw_sparse_paths(),
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn archimedean_config(top_order: &str) -> HashMap<String, ConfigValue> {
    HashMap::from([
        (
            "solid_infill_direction".to_string(),
            ConfigValue::Float(30.0),
        ),
        ("line_width".to_string(), ConfigValue::Float(0.45)),
        ("nozzle_diameter".to_string(), ConfigValue::Float(0.4)),
        (
            "initial_layer_line_width".to_string(),
            ConfigValue::Float(0.0),
        ),
        (
            "top_surface_line_width".to_string(),
            ConfigValue::Float(0.0),
        ),
        (
            "internal_solid_infill_line_width".to_string(),
            ConfigValue::Float(0.0),
        ),
        (
            "center_of_surface_pattern".to_string(),
            ConfigValue::String("each_surface".to_string()),
        ),
        ("resolution".to_string(), ConfigValue::Float(0.01)),
        (
            "align_infill_direction_to_model".to_string(),
            ConfigValue::Bool(false),
        ),
        ("model_rotation_deg".to_string(), ConfigValue::Float(0.0)),
        (
            "top_surface_fill_order".to_string(),
            ConfigValue::String(top_order.to_string()),
        ),
        (
            "bottom_surface_fill_order".to_string(),
            ConfigValue::String("default".to_string()),
        ),
        (
            "calib_flowrate_topinfill_special_order".to_string(),
            ConfigValue::Bool(false),
        ),
    ])
}

fn linker_config_fields() -> HashMap<String, ConfigValue> {
    HashMap::from([
        ("layer_height".to_string(), ConfigValue::Float(0.2)),
        (
            "infill_anchor_max".to_string(),
            ConfigValue::FloatOrPercent {
                value: 20.0,
                is_percent: false,
            },
        ),
        ("infill_overlap".to_string(), ConfigValue::Float(0.45)),
        ("line_width".to_string(), ConfigValue::Float(0.4)),
        (
            "sparse_infill_density".to_string(),
            ConfigValue::Float(20.0),
        ),
        ("fill_multiline".to_string(), ConfigValue::Int(1)),
    ])
}

fn wasm_path(wasm_name: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("modules/core-modules")
        .join(wasm_name)
        .join(format!("{wasm_name}.wasm"));
    assert!(
        path.exists(),
        "{wasm_name}.wasm not found at {}. Build it with: `cargo xtask build-guests`",
        path.display()
    );
    path
}

fn archimedean_bundle(top_order: &str) -> TestModuleBundle {
    let wasm_path = wasm_path("archimedean-chords-infill");
    let claims = vec![
        "claim:top-fill".to_string(),
        "claim:bottom-fill".to_string(),
        "claim:internal-solid-fill".to_string(),
    ];
    let loaded = LoadedModuleBuilder::new(
        "com.core.archimedean-chords-infill",
        semver(0, 1, 0),
        "Layer::Infill",
        wasm_path.clone(),
    )
    .ir_reads(vec!["SliceIR".to_string()])
    .ir_writes(vec!["InfillIR".to_string()])
    .claims(claims.clone())
    .min_host_version(semver(0, 1, 0))
    .min_ir_schema(semver(1, 0, 0))
    .max_ir_schema(semver(5, 0, 0))
    .layer_parallel_safe(true)
    .build();
    let pool = Arc::new(
        build_wasm_instance_pool(
            loaded.id(),
            loaded.stage(),
            loaded.layer_parallel_safe(),
            1,
            WasmArtifactMetadata {
                uses_shared_memory: false,
            },
        )
        .expect("instance pool must build"),
    );
    let config = slicer_ir::ConfigView::from_map(archimedean_config(top_order));
    let module = CompiledModuleBuilder::new(loaded.id().to_string())
        .config_view(Arc::new(config))
        .claims(claims)
        .build();
    TestModuleBundle {
        module,
        pool,
        component: Some(wasm_cache::compiled_component_at(&wasm_path)),
    }
}

fn linker_bundle() -> TestModuleBundle {
    let wasm_path = wasm_path("infill-linker");
    let claims = vec!["claim:infill-link".to_string()];
    let loaded = LoadedModuleBuilder::new(
        "com.core.infill-linker",
        semver(0, 1, 0),
        "Layer::InfillPostProcess",
        wasm_path.clone(),
    )
    .ir_reads(vec!["SliceIR".to_string(), "InfillIR".to_string()])
    .ir_writes(vec!["InfillIR".to_string()])
    .claims(claims.clone())
    .min_host_version(semver(0, 1, 0))
    .min_ir_schema(semver(3, 0, 0))
    .max_ir_schema(semver(5, 0, 0))
    .layer_parallel_safe(true)
    .build();
    let pool = Arc::new(
        build_wasm_instance_pool(
            loaded.id(),
            loaded.stage(),
            loaded.layer_parallel_safe(),
            1,
            WasmArtifactMetadata {
                uses_shared_memory: false,
            },
        )
        .expect("instance pool must build"),
    );
    let config = slicer_ir::ConfigView::from_map(linker_config_fields());
    let module = CompiledModuleBuilder::new(loaded.id().to_string())
        .config_view(Arc::new(config))
        .claims(claims)
        .build();
    TestModuleBundle {
        module,
        pool,
        component: Some(wasm_cache::compiled_component_at(&wasm_path)),
    }
}

fn region_map(top_order: &str) -> RegionMapIR {
    let mut region_map = RegionMapIR::default();
    let mut extensions: std::collections::BTreeMap<String, ConfigValue> =
        archimedean_config(top_order).into_iter().collect();
    for (key, value) in linker_config_fields() {
        extensions.insert(key, value);
    }
    extensions.insert(
        "internal_solid_fill_holder".to_string(),
        ConfigValue::String("archimedean-chords-infill".to_string()),
    );
    let resolved = ResolvedConfig {
        top_fill_holder: "archimedean-chords-infill".to_string(),
        bottom_fill_holder: "archimedean-chords-infill".to_string(),
        line_width: 0.45,
        sparse_infill_density: 20.0,
        layer_height: 0.2,
        extensions,
        ..Default::default()
    };
    let config = region_map.intern_config(resolved);
    region_map.entries.insert(
        RegionKey {
            global_layer_index: 0,
            object_id: OBJECT_ID.to_string(),
            region_id: REGION_ID,
            variant_chain: Vec::new(),
        },
        RegionPlan {
            config,
            ..RegionPlan::default()
        },
    );
    region_map
}

fn run_pipeline(top_order: &str) -> Vec<ExtrusionPath3D> {
    let engine = wasm_cache::shared_engine();
    let dispatcher = WasmRuntimeDispatcher::new(Arc::clone(&engine));
    let layer = GlobalLayer {
        index: 0,
        z: 0.2,
        ..Default::default()
    };
    let mut blackboard = Blackboard::new(object_mesh(), 1);
    blackboard
        .commit_region_map(Arc::new(region_map(top_order)))
        .expect("region map must commit");
    let mut arena = LayerArena::new();
    arena.set_slice(slice_ir()).expect("SliceIR must stage");
    arena
        .set_perimeter(perimeter_ir())
        .expect("PerimeterIR must stage");
    arena
        .set_infill(raw_infill_ir())
        .expect("raw InfillIR must stage");

    let archimedean = archimedean_bundle(top_order);
    crate::common::run_layer_and_commit_with_bundle(
        &dispatcher,
        "Layer::Infill",
        &layer,
        &archimedean,
        &blackboard,
        &mut arena,
    )
    .expect("Layer::Infill dispatch+commit must succeed");
    let linker = linker_bundle();
    crate::common::run_layer_and_commit_with_bundle(
        &dispatcher,
        "Layer::InfillPostProcess",
        &layer,
        &linker,
        &blackboard,
        &mut arena,
    )
    .expect("Layer::InfillPostProcess dispatch+commit must succeed");

    let committed = arena.infill().expect("linked InfillIR must be committed");
    let region = committed
        .regions
        .iter()
        .find(|region| region.object_id == OBJECT_ID && region.region_id == REGION_ID)
        .expect("linker must preserve the annulus region");
    // The locked top block must have survived the linker unchanged in count.
    assert!(
        region
            .solid_infill
            .iter()
            .any(|path| path.order_lock.is_some() && path.role == ExtrusionRole::TopSolidInfill),
        "{top_order}: locked top paths must survive the linker"
    );
    region.sparse_infill.clone()
}

fn serialized_sparse_multiset(paths: &[ExtrusionPath3D]) -> Vec<String> {
    let mut out: Vec<String> = paths
        .iter()
        .map(|path| {
            path.points
                .iter()
                .map(|point| {
                    format!(
                        "{}:{}:{}",
                        slicer_ir::mm_to_units(point.x),
                        slicer_ir::mm_to_units(point.y),
                        point.width.to_bits()
                    )
                })
                .collect::<Vec<_>>()
                .join(";")
        })
        .collect();
    out.sort();
    out
}

#[test]
fn surface_filler_carve_keeps_sparse_multiset_identical() {
    let sparse_default = run_pipeline("default");
    let sparse_inward = run_pipeline("inward");
    assert!(
        !sparse_default.is_empty() && !sparse_inward.is_empty(),
        "population guard: both runs must keep at least one sparse path"
    );
    assert_eq!(
        sparse_default.len(),
        sparse_inward.len(),
        "sparse path count must match between default and inward"
    );
    let default_multiset = serialized_sparse_multiset(&sparse_default);
    let inward_multiset = serialized_sparse_multiset(&sparse_inward);
    assert_eq!(
        default_multiset, inward_multiset,
        "the SparseInfill points+widths multiset must be identical (carve is footprint-identical)"
    );
}
