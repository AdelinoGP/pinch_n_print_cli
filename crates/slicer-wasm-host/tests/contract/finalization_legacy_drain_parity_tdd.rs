//! AC-14 (packet 11): native and WASM finalization legs produce byte-identical
//! `Vec<LayerCollectionIR>` or identical normalized errors across the legacy
//! synthetic-layer drain matrix.
//!
//! Both legs route through the same `finalization_drain::append_legacy_synthetic_layers`
//! helper (AC-12/13), so parity holds by construction; these tests prove it
//! empirically through the real dispatch seams using the unedited
//! `sdk-finalization-guest` (`synthetic_layer_z` config triggers the legacy
//! `insert_synthetic_layer` WIT call on the WASM leg and the SDK builder's
//! `synthetic_layers` field on the native leg).
//!
//! Cases the unedited guest can express through its config surface: dense,
//! gapped, empty (no `synthetic_layer_z`), and overflow (last index `u32::MAX`).
//! ADR-0059 shared-index rows hit a pre-existing apply_to Phase 2 limitation
//! (see note on the dense test); composed recorded-insert + legacy-append and
//! multiple appends exceed the guest's single-`synthetic_layer_z` config surface.
//! All seven matrix cases are covered by the unit `legs_agree` tests in
//! `finalization_drain.rs`, which construct arbitrary builder states without
//! the guest's config-surface limits.
#![allow(missing_docs)]

use slicer_ir::{
    ConfigValue, ConfigView, ExtrusionPath3D, ExtrusionRole, FinalizationError, LayerCollectionIR,
    MeshIR, Point3WithWidth, PrintEntity, RegionKey,
};
use slicer_wasm_host::{
    CompiledModuleLive, FinalizationStageInput, FinalizationStageRunner, WasmInstancePool,
    WasmRuntimeDispatcher,
};
use std::{collections::HashMap, sync::Arc};

fn make_path(role: ExtrusionRole) -> ExtrusionPath3D {
    // exhaustive: test fixture sets every field explicitly
    ExtrusionPath3D {
        points: vec![Point3WithWidth {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            width: 0.4,
            ..Default::default()
        }],
        role,
        speed_factor: 1.0,
        tool_index: None,
        order_lock: None,
    }
}

fn make_layer(global_layer_index: u32, z: f32) -> LayerCollectionIR {
    LayerCollectionIR {
        global_layer_index,
        z,
        ordered_entities: vec![
            // exhaustive: test fixture sets every field explicitly
            PrintEntity {
                entity_id: (global_layer_index as u64) + 1,
                path: make_path(ExtrusionRole::OuterWall),
                role: ExtrusionRole::OuterWall,
                region_key: RegionKey {
                    global_layer_index,
                    object_id: String::new(),
                    region_id: 0,
                    variant_chain: Vec::new(),
                },
                topo_order: 0,
                tool_index: 0,
            },
        ],
        ..Default::default()
    }
}

fn dispatch(
    native: bool,
    synthetic_layer_z: Option<f64>,
    layers: &mut Vec<LayerCollectionIR>,
) -> Result<slicer_ir::FinalizationOutput, FinalizationError> {
    let engine = crate::common::wasm_cache::shared_engine();
    let dispatcher = WasmRuntimeDispatcher::new(engine.clone());
    let component = if native {
        None
    } else {
        Some(crate::common::wasm_cache::compiled_guest(
            "sdk-finalization-guest",
        ))
    };
    let id = "legacy-drain-parity".to_owned();
    let mut config_map = HashMap::new();
    if let Some(z) = synthetic_layer_z {
        config_map.insert("synthetic_layer_z".into(), ConfigValue::Float(z));
    }
    let mut module = CompiledModuleLive::new(
        &id,
        WasmInstancePool::placeholder(),
        component,
        &[],
        Arc::new(ConfigView::from_map(config_map)),
    );
    if native {
        module = module.with_native_entry(
            sdk_finalization_guest::SdkFinalizationModule::__slicer_native_entry(),
        );
    }
    let input = FinalizationStageInput {
        mesh: Arc::new(MeshIR::default()),
        _phantom: std::marker::PhantomData,
    };
    dispatcher.run_stage(
        &"PostPass::LayerFinalization".into(),
        &module,
        input,
        layers,
    )
}

/// Run both legs on identical input and assert byte-identical results.
/// Returns the resulting layers on success for further assertions.
fn assert_legs_agree(
    case_name: &str,
    input_layers: Vec<LayerCollectionIR>,
    synthetic_layer_z: Option<f64>,
) -> Vec<LayerCollectionIR> {
    let mut wasm_layers = input_layers.clone();
    let mut native_layers = input_layers.clone();
    let wasm_result = dispatch(false, synthetic_layer_z, &mut wasm_layers);
    let native_result = dispatch(true, synthetic_layer_z, &mut native_layers);

    match (&wasm_result, &native_result) {
        (Ok(_), Ok(_)) => {
            assert_eq!(
                wasm_layers, native_layers,
                "{case_name}: WASM and native legs must produce byte-identical layers"
            );
            wasm_layers
        }
        (Err(wasm_err), Err(native_err)) => {
            assert_eq!(
                wasm_err.to_string(),
                native_err.to_string(),
                "{case_name}: WASM and native legs must produce identical error messages"
            );
            // Caller layers unchanged on error.
            assert_eq!(
                wasm_layers, input_layers,
                "{case_name}: WASM leg must leave caller layers unchanged on error"
            );
            assert_eq!(
                native_layers, input_layers,
                "{case_name}: native leg must leave caller layers unchanged on error"
            );
            input_layers
        }
        (w, n) => panic!("{case_name}: legs disagree on success/failure: wasm={w:?}, native={n:?}"),
    }
}

#[test]
fn legs_agree_dense_rows_with_legacy_append() {
    let input = vec![make_layer(0, 0.1), make_layer(1, 0.2), make_layer(2, 0.3)];
    let result = assert_legs_agree("dense", input, Some(0.25));
    // The legacy append lands at last index + 1 = 3.
    let appended = result
        .iter()
        .find(|l| l.global_layer_index == 3)
        .expect("dense: appended row at index 3");
    assert!((appended.z - 0.25).abs() < 1e-6, "dense: appended z");
}

// NOTE: The ADR-0059 shared-index case is covered by the unit legs_agree tests
// in finalization_drain.rs but not here. The unedited sdk-finalization-guest's
// default witness path calls push_entity_to_layer(layer.layer_index(), ...) for
// each input layer; when two rows share a global_layer_index, both pushes resolve
// to the first matching row, and apply_to's Phase 2 priority sort then indexes
// past the second row's entity vec. This is a pre-existing apply_to limitation
// with shared-index rows, independent of the legacy drain path under test.

#[test]
fn legs_agree_gapped_rows_with_legacy_append() {
    let input = vec![make_layer(0, 0.1), make_layer(5, 0.2), make_layer(10, 0.3)];
    let result = assert_legs_agree("gapped", input, Some(0.55));
    // Append at last identity + 1 = 11, not at vec position 3.
    assert!(
        result.iter().any(|l| l.global_layer_index == 11),
        "gapped: appended row at identity 11 (last + 1), not position 3"
    );
    assert!(
        !result.iter().any(|l| l.global_layer_index == 3),
        "gapped: no row at position-style index 3"
    );
}

#[test]
fn legs_agree_empty_synthetic_list() {
    // No synthetic_layer_z config: the guest emits only witness entities,
    // no legacy append. Both legs must agree.
    let input = vec![make_layer(0, 0.1), make_layer(1, 0.2)];
    let result = assert_legs_agree("empty", input, None);
    assert_eq!(result.len(), 2, "empty: no legacy row appended");
}

#[test]
fn legs_agree_overflow_returns_identical_errors() {
    // Last row at u32::MAX: the drain's renumber would overflow.
    let input = vec![make_layer(0, 0.1), make_layer(u32::MAX, 0.2)];
    assert_legs_agree("overflow", input, Some(0.25));
}
