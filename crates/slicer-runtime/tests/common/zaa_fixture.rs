//! Shared fixture for packet 74 (`com.core.z-anti-aliasing`) runtime tests.

#![allow(missing_docs)]

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use slicer_ir::{
    ConfigValue, ConfigView, ExtrusionPath3D, ExtrusionRole, IndexedTriangleSet, LayerCollectionIR,
    MeshIR, ObjectConfig, ObjectMesh, Point3, Point3WithWidth, PrintEntity, RegionKey, RegionMapIR,
    RegionPlan, ResolvedConfig, SemVer, StageId,
};
use slicer_runtime::{Blackboard, FinalizationStageRunner};
use slicer_sdk::test_support::fixtures::extrusion_path3d_base;

use super::finalization_input;
use super::integrated_parity_harness::{run_integrated_parity, IntegratedParitySpec};

const ZAA_WASM_PATH: &str = "../../modules/core-modules/z-anti-aliasing/z-anti-aliasing.wasm";

fn semver() -> SemVer {
    SemVer {
        major: 1,
        minor: 0,
        patch: 0,
    }
}

pub fn zaa_config() -> ConfigView {
    ConfigView::from_map(HashMap::from([
        ("zaa_enabled".to_string(), ConfigValue::Bool(false)),
        ("zaa_min_z".to_string(), ConfigValue::Float(0.05)),
        (
            "zaa_minimize_perimeter_height".to_string(),
            ConfigValue::Float(35.0),
        ),
        (
            "zaa_dont_alternate_fill_direction".to_string(),
            ConfigValue::Bool(false),
        ),
    ]))
}

fn ramp_object(id: &str) -> ObjectMesh {
    ObjectMesh {
        id: id.to_string(),
        mesh: IndexedTriangleSet {
            vertices: vec![
                Point3 {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                },
                Point3 {
                    x: 10.0,
                    y: 0.0,
                    z: 10.0,
                },
                Point3 {
                    x: 10.0,
                    y: 10.0,
                    z: 10.0,
                },
                Point3 {
                    x: 0.0,
                    y: 10.0,
                    z: 0.0,
                },
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
        },
        transform: slicer_ir::Transform3d {
            matrix: [
                1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
            ],
        },
        config: ObjectConfig {
            data: HashMap::new(),
        },
        ..Default::default()
    }
}

fn entity(
    id: u64,
    object_id: &str,
    layer_index: u32,
    z: f32,
    order_lock: Option<u64>,
) -> PrintEntity {
    let points = vec![
        Point3WithWidth {
            x: 0.27,
            y: 5.0,
            z,
            width: 0.4,
            flow_factor: 1.0,
            ..Default::default()
        },
        Point3WithWidth {
            x: 0.43,
            y: 5.0,
            z,
            width: 0.4,
            flow_factor: 1.0,
            ..Default::default()
        },
    ];
    // exhaustive: fixture pins every PrintEntity field explicitly
    PrintEntity {
        entity_id: id,
        path: ExtrusionPath3D {
            points,
            order_lock,
            ..extrusion_path3d_base(ExtrusionRole::TopSolidInfill)
        },
        role: ExtrusionRole::TopSolidInfill,
        tool_index: 0,
        region_key: RegionKey {
            global_layer_index: layer_index,
            object_id: object_id.to_string(),
            region_id: 0,
            variant_chain: Vec::new(),
        },
        topo_order: 0,
    }
}

fn config_with_zaa(enabled: bool) -> ResolvedConfig {
    ResolvedConfig {
        extensions: BTreeMap::from([
            ("zaa_enabled".to_string(), ConfigValue::Bool(enabled)),
            ("zaa_min_z".to_string(), ConfigValue::Float(0.05)),
            (
                "zaa_minimize_perimeter_height".to_string(),
                ConfigValue::Float(35.0),
            ),
            (
                "zaa_dont_alternate_fill_direction".to_string(),
                ConfigValue::Bool(false),
            ),
        ]),
        ..Default::default()
    }
}

pub struct ZaaFixture {
    pub mesh: Arc<MeshIR>,
    pub layers: Vec<LayerCollectionIR>,
    pub region_map: Arc<RegionMapIR>,
    pub config: Arc<ConfigView>,
}

pub fn zaa_fixture() -> ZaaFixture {
    let mesh = Arc::new(MeshIR {
        schema_version: semver(),
        objects: vec![ramp_object("objA"), ramp_object("objB")],
        build_volume: slicer_ir::BoundingBox3 {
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
    });
    let layers = vec![
        LayerCollectionIR {
            global_layer_index: 0,
            z: 0.2,
            ordered_entities: vec![entity(10, "objA", 0, 0.2, Some(7))],
            ..Default::default()
        },
        LayerCollectionIR {
            global_layer_index: 1,
            z: 0.4,
            ordered_entities: vec![
                // Object A: ZAA enabled, order-locked entity.
                entity(1, "objA", 1, 0.4, Some(7)),
                // Object B: ZAA disabled.
                entity(2, "objB", 1, 0.4, None),
            ],
            ..Default::default()
        },
    ];
    let mut region_map = RegionMapIR::default();
    let key_a = RegionKey {
        global_layer_index: 1,
        object_id: "objA".to_string(),
        region_id: 0,
        variant_chain: Vec::new(),
    };
    let key_b = RegionKey {
        global_layer_index: 1,
        object_id: "objB".to_string(),
        region_id: 0,
        variant_chain: Vec::new(),
    };
    let config_a = region_map.intern_config(config_with_zaa(true));
    let config_b = region_map.intern_config(config_with_zaa(false));
    region_map.entries.insert(
        key_a,
        RegionPlan {
            config: config_a,
            ..Default::default()
        },
    );
    region_map.entries.insert(
        key_b,
        RegionPlan {
            config: config_b,
            ..Default::default()
        },
    );
    ZaaFixture {
        mesh,
        layers,
        region_map: Arc::new(region_map),
        config: Arc::new(zaa_config()),
    }
}

/// Run the real `com.core.z-anti-aliasing` module on native and WASM legs.
pub fn run_zaa_both_legs(fixture: &ZaaFixture) -> (Vec<LayerCollectionIR>, Vec<LayerCollectionIR>) {
    let stage: StageId = "PostPass::LayerFinalization".into();
    let mut blackboard = Blackboard::new(Arc::clone(&fixture.mesh), 0);
    blackboard
        .commit_region_map(Arc::clone(&fixture.region_map))
        .expect("commit fixture region map");
    run_integrated_parity(
        IntegratedParitySpec {
            module_id: "com.core.z-anti-aliasing".into(),
            wasm_path: std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(ZAA_WASM_PATH),
            stage: stage.clone(),
            version: semver(),
            min_ir_schema: semver(),
            max_ir_schema: SemVer {
                major: 5,
                minor: 0,
                patch: 0,
            },
            tier: slicer_schema::TIER_FINALIZATION.into(),
            claims: Vec::new(),
            config: Arc::clone(&fixture.config),
            native_entry: z_anti_aliasing::ZAntiAliasing::__slicer_native_entry(),
        },
        |dispatcher, native_live, wasm_live, _native_module, _wasm_module| {
            let mut native_layers = fixture.layers.clone();
            let mut wasm_layers = fixture.layers.clone();
            FinalizationStageRunner::run_stage(
                dispatcher,
                &stage,
                native_live,
                finalization_input(&blackboard),
                &mut native_layers,
            )
            .expect("native ZAA dispatch");
            FinalizationStageRunner::run_stage(
                dispatcher,
                &stage,
                wasm_live,
                finalization_input(&blackboard),
                &mut wasm_layers,
            )
            .expect("wasm ZAA dispatch");
            (native_layers, wasm_layers)
        },
    )
}

/// Assert the AC-8 fixture behaviour on both legs and their exact parity.
pub fn assert_zaa_layers(native: &[LayerCollectionIR], wasm: &[LayerCollectionIR]) {
    assert_eq!(
        native, wasm,
        "native and WASM ZAA results must be identical"
    );
    for (leg, layers) in [("native", native), ("wasm", wasm)] {
        assert_eq!(layers.len(), 2, "{leg}: layer count");
        // Layer 0 is skipped: untouched.
        let layer0 = layers
            .iter()
            .find(|l| l.global_layer_index == 0)
            .expect("layer 0 present");
        let entity0 = &layer0.ordered_entities[0];
        assert_eq!(entity0.path.points.len(), 2, "{leg}: layer 0 untouched");
        for p in &entity0.path.points {
            assert_eq!(p.z, 0.2, "{leg}: layer 0 z untouched");
            assert_eq!(p.flow_factor, 1.0, "{leg}: layer 0 flow untouched");
        }

        let layer1 = layers
            .iter()
            .find(|l| l.global_layer_index == 1)
            .expect("layer 1 present");
        assert_eq!(layer1.ordered_entities.len(), 2, "{leg}: layer 1 entities");
        let a = layer1
            .ordered_entities
            .iter()
            .find(|e| e.region_key.object_id == "objA")
            .expect("{leg}: objA entity present");
        let b = layer1
            .ordered_entities
            .iter()
            .find(|e| e.region_key.object_id == "objB")
            .expect("{leg}: objB entity present");

        // Object A (zaa_enabled=true): contoured non-constant Z inside
        // [0.4 - 0.15, 0.4 + 0.05] = [0.25, 0.45] and scaled flow factors.
        assert!(a.path.points.len() >= 2, "{leg}: objA points present");
        let z_min = a
            .path
            .points
            .iter()
            .map(|p| p.z)
            .fold(f32::INFINITY, f32::min);
        let z_max = a
            .path
            .points
            .iter()
            .map(|p| p.z)
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(
            (z_max - z_min).abs() > 1.0e-3,
            "{leg}: objA Z must be non-constant, got [{z_min}, {z_max}]"
        );
        for p in &a.path.points {
            assert!(
                p.z >= 0.25 - 1.0e-4 && p.z <= 0.45 + 1.0e-4,
                "{leg}: objA point z {} outside [0.25, 0.45]",
                p.z
            );
            let expected_flow = (0.2 + (p.z - 0.4)) / 0.2;
            assert!(
                (p.flow_factor - expected_flow).abs() < 1.0e-4,
                "{leg}: objA flow {} != expected {expected_flow} for z {}",
                p.flow_factor,
                p.z
            );
        }
        assert!(
            a.path
                .points
                .iter()
                .any(|p| (p.flow_factor - 1.0).abs() > 1.0e-3),
            "{leg}: objA flow_factor must be scaled away from 1.0"
        );

        // Object B (zaa_enabled=false): completely flat and unscaled.
        assert_eq!(b.path.points.len(), 2, "{leg}: objB untouched point count");
        for p in &b.path.points {
            assert_eq!(p.z, 0.4, "{leg}: objB stays flat at print_z");
            assert_eq!(p.flow_factor, 1.0, "{leg}: objB flow stays 1.0");
        }
    }
}
