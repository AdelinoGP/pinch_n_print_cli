#![allow(missing_docs)]

use std::sync::Arc;

use part_cooling::PartCooling;
use slicer_ir::{
    ConfigValue, ConfigView, ExtrusionPath3D, ExtrusionRole, LayerCollectionIR, Point3WithWidth,
    PrintEntity, RegionKey, SemVer, StageId,
};
use slicer_runtime::{Blackboard, FinalizationStageRunner};
use slicer_sdk::test_support::fixtures::extrusion_path3d_base;

use crate::common::{
    finalization_input,
    integrated_parity_harness::{run_integrated_parity, IntegratedParitySpec},
    parity_invariants::{assert_finalization_parity_structural, ParityTolerance},
};

fn semver() -> SemVer {
    SemVer {
        major: 1,
        minor: 0,
        patch: 0,
    }
}

fn layer(index: u32, role: ExtrusionRole) -> LayerCollectionIR {
    LayerCollectionIR {
        schema_version: semver(),
        global_layer_index: index,
        z: 0.2 + index as f32 * 0.2,
        // exhaustive: parity comparison pins every field explicitly
        ordered_entities: vec![PrintEntity {
            entity_id: index as u64 + 1,
            path: ExtrusionPath3D {
                points: vec![
                    Point3WithWidth {
                        x: 0.0,
                        y: 0.0,
                        z: 0.2 + index as f32 * 0.2,
                        width: 0.4,
                        ..Default::default()
                    },
                    Point3WithWidth {
                        x: 10.0,
                        y: 0.0,
                        z: 0.2 + index as f32 * 0.2,
                        width: 0.4,
                        ..Default::default()
                    },
                ],
                ..extrusion_path3d_base(role.clone())
            },
            role,
            tool_index: 0,
            region_key: RegionKey {
                global_layer_index: index,
                object_id: "parity-object".into(),
                region_id: 0,
                variant_chain: Vec::new(),
            },
            topo_order: 0,
        }],
        ..Default::default()
    }
}

#[test]
fn integrated_parity_part_cooling() {
    let config = Arc::new(ConfigView::from_map(
        [
            ("fan_max_speed".into(), ConfigValue::Percent(80.0)),
            ("fan_min_speed".into(), ConfigValue::Percent(20.0)),
            ("close_fan_the_first_x_layers".into(), ConfigValue::Int(0)),
            ("enable_overhang_bridge_fan".into(), ConfigValue::Bool(true)),
            ("overhang_fan_speed".into(), ConfigValue::Int(100)),
            (
                "reduce_fan_stop_start_freq".into(),
                ConfigValue::Bool(false),
            ),
            ("slow_down_layer_time".into(), ConfigValue::Float(5.0)),
            ("fan_cooling_layer_time".into(), ConfigValue::Float(60.0)),
            ("full_fan_speed_layer".into(), ConfigValue::Int(0)),
            ("part_cooling_fan_min_pwm".into(), ConfigValue::Int(0)),
            ("outer_wall_speed".into(), ConfigValue::Float(60.0)),
            ("inner_wall_speed".into(), ConfigValue::Float(60.0)),
            ("thin_wall_speed".into(), ConfigValue::Float(30.0)),
            ("top_surface_speed".into(), ConfigValue::Float(100.0)),
            ("bottom_surface_speed".into(), ConfigValue::Float(100.0)),
            ("sparse_infill_speed".into(), ConfigValue::Float(100.0)),
            (
                "internal_solid_infill_speed".into(),
                ConfigValue::Float(100.0),
            ),
            ("bridge_speed".into(), ConfigValue::Float(25.0)),
            (
                "internal_bridge_speed".into(),
                ConfigValue::FloatOrPercent {
                    value: 37.5,
                    is_percent: false,
                },
            ),
            ("support_speed".into(), ConfigValue::Float(80.0)),
            ("support_interface_speed".into(), ConfigValue::Float(80.0)),
            ("gap_infill_speed".into(), ConfigValue::Float(30.0)),
            ("ironing_speed".into(), ConfigValue::Float(20.0)),
            ("filament_ironing_speed".into(), ConfigValue::Float(0.0)),
            ("skirt_speed".into(), ConfigValue::Float(50.0)),
            (
                "wipe_tower_max_purge_speed".into(),
                ConfigValue::Float(90.0),
            ),
            ("prime_tower_speed".into(), ConfigValue::Float(90.0)),
            ("travel_speed".into(), ConfigValue::Float(120.0)),
            ("wipe_speed".into(), ConfigValue::Float(96.0)),
        ]
        .into_iter()
        .collect(),
    ));
    let stage: StageId = "PostPass::LayerFinalization".into();
    let mut native_layers = vec![
        layer(0, ExtrusionRole::OuterWall),
        layer(1, ExtrusionRole::BridgeInfill),
    ];
    let mut wasm_layers = native_layers.clone();
    let blackboard = Blackboard::new(Arc::new(slicer_ir::MeshIR::default()), 0);
    run_integrated_parity(
        IntegratedParitySpec {
            module_id: "com.core.part-cooling".into(),
            wasm_path: std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../modules/core-modules/part-cooling/part-cooling.wasm"),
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
            config: Arc::clone(&config),
            native_entry: PartCooling::__slicer_native_entry(),
        },
        |dispatcher, native_live, wasm_live, _native_module, _wasm_module| {
            FinalizationStageRunner::run_stage(
                dispatcher,
                &stage,
                native_live,
                finalization_input(&blackboard),
                &mut native_layers,
            )
            .expect("native finalization dispatch");
            FinalizationStageRunner::run_stage(
                dispatcher,
                &stage,
                wasm_live,
                finalization_input(&blackboard),
                &mut wasm_layers,
            )
            .expect("wasm finalization dispatch");
        },
    );
    assert!(!native_layers.is_empty());
    assert!(!wasm_layers.is_empty());
    assert!(native_layers
        .iter()
        .any(|layer| !layer.annotations.is_empty()));
    assert!(wasm_layers
        .iter()
        .any(|layer| !layer.annotations.is_empty()));
    assert_finalization_parity_structural(&native_layers, &wasm_layers, ParityTolerance::default())
        .expect("part cooling native/wasm parity");
}
