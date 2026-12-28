//! Finalization `region-key` variant chain on the native and real SDK WASM
//! dispatch seams (`slicer:finalization-layer-finalization@1.2.0`).
//!
//! Before 1.2.0 the WIT `region-key` had no `variant-chain`: the WASM glue
//! dropped the chain in both directions while the native builder kept its
//! `RegionKey`, so a painted region's entity lost its identity on WASM only.
#![allow(missing_docs)]

use slicer_ir::{
    ConfigValue, ConfigView, ExtrusionPath3D, ExtrusionRole, FinalizationError, LayerCollectionIR,
    MeshIR, PaintValue, PrintEntity, RegionKey,
};
use slicer_wasm_host::{
    CompiledModuleLive, FinalizationStageInput, FinalizationStageRunner, WasmInstancePool,
    WasmRuntimeDispatcher,
};
use std::{collections::HashMap, sync::Arc};

const CHAIN_FATAL: &str =
    "custom paint values cannot cross the WIT boundary as variant-chain identity";

fn input_layer() -> LayerCollectionIR {
    LayerCollectionIR {
        // exhaustive: PrintEntity has no Default; every field is the fixture
        ordered_entities: vec![PrintEntity {
            entity_id: 1,
            // exhaustive: ExtrusionPath3D has no Default; every field is the fixture
            path: ExtrusionPath3D {
                points: Vec::new(),
                role: ExtrusionRole::OuterWall,
                speed_factor: 1.0,
                tool_index: None,
                order_lock: None,
            },
            role: ExtrusionRole::OuterWall,
            region_key: RegionKey {
                global_layer_index: 0,
                object_id: "painted".into(),
                region_id: 7,
                variant_chain: vec![
                    ("material".into(), PaintValue::ToolIndex(2)),
                    ("density".into(), PaintValue::Scalar(0.5)),
                    ("route".into(), PaintValue::Custom("x".into())),
                ],
            },
            topo_order: 0,
            tool_index: 2,
        }],
        ..Default::default()
    }
}

fn dispatch(
    native: bool,
    case: i64,
    layers: &mut Vec<LayerCollectionIR>,
) -> Result<slicer_ir::FinalizationOutput, FinalizationError> {
    let engine = crate::common::wasm_cache::shared_engine();
    let dispatcher = WasmRuntimeDispatcher::new(engine.clone());
    let component = if native {
        None
    } else {
        Some(Arc::new(
            engine
                .compile_component(
                    &std::fs::read(
                        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                            .join("test-guests/sdk-finalization-guest.component.wasm"),
                    )
                    .expect("real SDK guest required; build-guests first"),
                )
                .expect("compile SDK guest"),
        ))
    };
    let id = "region-chain-witness".to_owned();
    let mut module = CompiledModuleLive::new(
        &id,
        WasmInstancePool::placeholder(),
        component,
        &[],
        Arc::new(ConfigView::from_map(HashMap::from([(
            "region_chain_case".into(),
            ConfigValue::Int(case),
        )]))),
    );
    if native {
        module = module.with_native_entry(
            sdk_finalization_guest::SdkFinalizationModule::__slicer_native_entry(),
        );
    }
    let input = FinalizationStageInput {
        mesh: Arc::new(MeshIR::default()),
        region_map: None,
        _phantom: std::marker::PhantomData,
    };
    dispatcher.run_stage(
        &"PostPass::LayerFinalization".into(),
        &module,
        input,
        layers,
    )
}

/// The guest observes the input chain (with `Custom` shown as `ToolIndex(0)`,
/// as on every host-to-guest view) and its echoed push commits that chain.
#[test]
fn finalization_region_key_chain_round_trips_on_both_transports() {
    for (leg, native) in [("native", true), ("wasm", false)] {
        let mut layers = vec![input_layer()];
        dispatch(native, 1, &mut layers).unwrap_or_else(|e| panic!("{leg}: {e}"));
        let pushed = layers[0]
            .ordered_entities
            .iter()
            .find(|e| e.region_key.object_id == "region-chain-witness")
            .unwrap_or_else(|| panic!("{leg}: echoed entity not committed"));
        assert_eq!(pushed.region_key.region_id, 7, "{leg}");
        assert_eq!(
            pushed.region_key.variant_chain,
            vec![
                ("material".to_string(), PaintValue::ToolIndex(2)),
                ("density".to_string(), PaintValue::Scalar(0.5)),
                ("route".to_string(), PaintValue::ToolIndex(0)),
            ],
            "{leg}"
        );
    }
}

/// A pushed region key holding `PaintValue::Custom` is the code-12 error on
/// both legs, and nothing is committed.
#[test]
fn finalization_custom_chain_push_is_fatal_on_both_transports() {
    for (leg, native) in [("native", true), ("wasm", false)] {
        let mut layers = vec![input_layer()];
        let before = layers.clone();
        let error = dispatch(native, 2, &mut layers)
            .expect_err(&format!("{leg}: custom chain push must fail"));
        let message = error.to_string();
        assert!(
            message.contains(CHAIN_FATAL) && message.contains("12"),
            "{leg}: {message}"
        );
        assert_eq!(layers, before, "{leg}: failed dispatch must not commit");
    }
}
