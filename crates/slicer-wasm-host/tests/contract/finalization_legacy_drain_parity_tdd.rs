//! AC-14 (packet 11): native and WASM finalization legs produce byte-identical
//! `Vec<LayerCollectionIR>` or identical normalized errors across the full
//! legacy synthetic-layer drain matrix.
//!
//! Both legs route through the same `finalization_drain::append_legacy_synthetic_layers`
//! helper (AC-12/13), so parity holds by construction; these tests prove it
//! empirically through the real dispatch seams.
//!
//! The `sdk-finalization-guest` carries a user-approved, test-only, config-gated
//! `drain_case` extension (recorded in the packet Deviations). When `drain_case`
//! is absent the guest behaves exactly as before; every pre-existing config path
//! (`region_chain_case`, `annotation_target`, `intentional_error_code`,
//! `intentional_non_fatal_error_code`, `synthetic_layer_z`) is preserved.
//! The `drain_case` path returns before the default witness loop so shared-index
//! inputs reach the drain rather than failing in the unrelated witness path.
//!
//! All seven AC-14 cases are covered through real two-leg dispatch:
//! dense (1), ADR-0059 shared-index (2), gapped (3), composed recorded-insert +
//! legacy-append (4), empty (5), multiple appends (6), overflow (7).
//! AC-18 order-lock rejection (8) and AC-15 ID exhaustion (9) are also exercised
//! with real two-leg error parity and atomicity.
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

/// Layer with an entity carrying a specific entity_id (for ID-exhaustion).
fn make_layer_with_entity_id(global_layer_index: u32, z: f32, entity_id: u64) -> LayerCollectionIR {
    LayerCollectionIR {
        global_layer_index,
        z,
        ordered_entities: vec![
            // exhaustive: test fixture sets every field explicitly
            PrintEntity {
                entity_id,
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
    drain_case: i64,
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
    let config_map = HashMap::from([("drain_case".into(), ConfigValue::Int(drain_case))]);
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

/// Run both legs on identical input and assert byte-identical results.
/// Returns the resulting layers on success for further assertions.
fn assert_legs_agree(
    case_name: &str,
    input_layers: Vec<LayerCollectionIR>,
    drain_case: i64,
) -> Vec<LayerCollectionIR> {
    let mut wasm_layers = input_layers.clone();
    let mut native_layers = input_layers.clone();
    let wasm_result = dispatch(false, drain_case, &mut wasm_layers);
    let native_result = dispatch(true, drain_case, &mut native_layers);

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

/// Run both legs expecting identical errors, and assert the error message
/// contains the expected drain-error fragment (proving the drain was reached,
/// not an earlier unrelated apply_to error).
fn assert_legs_agree_drain_error(
    case_name: &str,
    input_layers: Vec<LayerCollectionIR>,
    drain_case: i64,
    expected_fragment: &str,
) {
    let mut wasm_layers = input_layers.clone();
    let mut native_layers = input_layers.clone();
    let wasm_result = dispatch(false, drain_case, &mut wasm_layers);
    let native_result = dispatch(true, drain_case, &mut native_layers);

    let wasm_err = wasm_result.expect_err(&format!("{case_name}: WASM leg must fail"));
    let native_err = native_result.expect_err(&format!("{case_name}: native leg must fail"));

    assert_eq!(
        wasm_err.to_string(),
        native_err.to_string(),
        "{case_name}: identical normalized error messages"
    );
    assert!(
        wasm_err.to_string().contains(expected_fragment),
        "{case_name}: error must name the drain failure ({expected_fragment}), got: {wasm_err}"
    );
    assert_eq!(
        wasm_layers, input_layers,
        "{case_name}: WASM leg must leave caller layers unchanged on error"
    );
    assert_eq!(
        native_layers, input_layers,
        "{case_name}: native leg must leave caller layers unchanged on error"
    );
}

#[test]
fn legs_agree_dense_rows_with_legacy_append() {
    let input = vec![make_layer(0, 0.1), make_layer(1, 0.2), make_layer(2, 0.3)];
    let result = assert_legs_agree("dense", input, 1);
    let appended = result
        .iter()
        .find(|l| l.global_layer_index == 3)
        .expect("dense: appended row at index 3");
    assert!((appended.z - 0.25).abs() < 1e-6, "dense: appended z");
    assert!(
        appended
            .ordered_entities
            .iter()
            .any(|e| e.path.role == ExtrusionRole::Ironing),
        "dense: appended row carries the Ironing path"
    );
}

#[test]
fn legs_agree_adr0059_shared_index_rows_with_legacy_append() {
    // ADR-0059 shape: two rows intentionally share index 2.
    let input = vec![
        make_layer(0, 0.1),
        make_layer(1, 0.2),
        make_layer(2, 0.3),
        make_layer_with_entity_id(2, 0.35, 4),
    ];
    let result = assert_legs_agree("adr0059-shared", input, 2);
    // Existing shared pair untouched; append at last + 1 = 3.
    let shared_count = result.iter().filter(|l| l.global_layer_index == 2).count();
    assert_eq!(shared_count, 2, "adr0059-shared: pair still shares index 2");
    let appended = result
        .iter()
        .find(|l| l.global_layer_index == 3)
        .expect("adr0059-shared: appended row at index 3");
    assert!(
        (appended.z - 0.40).abs() < 1e-6,
        "adr0059-shared: appended z"
    );
}

#[test]
fn legs_agree_gapped_rows_with_legacy_append() {
    let input = vec![make_layer(0, 0.1), make_layer(5, 0.2), make_layer(10, 0.3)];
    let result = assert_legs_agree("gapped", input, 3);
    // Append at last identity + 1 = 11, not at vec position 3.
    let appended = result
        .iter()
        .find(|l| l.global_layer_index == 11)
        .expect("gapped: appended row at identity 11 (last + 1)");
    assert!((appended.z - 0.55).abs() < 1e-6, "gapped: appended z");
    assert!(
        !result.iter().any(|l| l.global_layer_index == 3),
        "gapped: no row at position-style index 3"
    );
}

#[test]
fn legs_agree_composed_recorded_insert_plus_legacy_append() {
    let input = vec![make_layer(0, 0.1), make_layer(1, 0.2), make_layer(2, 0.3)];
    let result = assert_legs_agree("composed", input, 4);
    // Recorded insert_synthetic_layer_after(0, z=0.15) lands at position 1
    // with identity 1; original rows shift to [0, 2, 3].
    let recorded = result
        .iter()
        .find(|l| (l.z - 0.15).abs() < 1e-6)
        .expect("composed: recorded synthetic row at z=0.15");
    assert_eq!(
        recorded.global_layer_index, 1,
        "composed: recorded row identity"
    );
    // Legacy append drains at the end: last identity + 1 = 4.
    let legacy = result
        .iter()
        .find(|l| (l.z - 0.35).abs() < 1e-6)
        .expect("composed: legacy appended row at z=0.35");
    assert_eq!(
        legacy.global_layer_index, 4,
        "composed: legacy row identity"
    );
    // Original rows shifted: identities [0, 2, 3] still present.
    for expected in [0u32, 2, 3] {
        assert!(
            result.iter().any(|l| l.global_layer_index == expected),
            "composed: original row identity {expected} preserved"
        );
    }
}

#[test]
fn legs_agree_empty_synthetic_list() {
    let input = vec![make_layer(0, 0.1), make_layer(1, 0.2)];
    let result = assert_legs_agree("empty", input, 5);
    assert_eq!(result.len(), 2, "empty: no row appended");
    assert_eq!(
        result
            .iter()
            .map(|l| l.global_layer_index)
            .collect::<Vec<_>>(),
        vec![0, 1],
        "empty: input rows unchanged"
    );
}

#[test]
fn legs_agree_multiple_appends() {
    let input = vec![make_layer(0, 0.1), make_layer(1, 0.2)];
    let result = assert_legs_agree("multiple-appends", input, 6);
    // Three legacy appends at identities 2, 3, 4.
    for (expected_index, expected_z) in [(2u32, 0.25f32), (3, 0.30), (4, 0.35)] {
        let row = result
            .iter()
            .find(|l| l.global_layer_index == expected_index)
            .unwrap_or_else(|| panic!("multiple: row at identity {expected_index}"));
        assert!(
            (row.z - expected_z).abs() < 1e-6,
            "multiple: row {expected_index} z={expected_z}, got {}",
            row.z
        );
    }
    assert_eq!(result.len(), 5, "multiple: 2 input + 3 appended rows");
}

#[test]
fn legs_agree_overflow_returns_identical_errors() {
    // Last row at u32::MAX: the drain's renumber would overflow.
    let input = vec![make_layer(0, 0.1), make_layer(u32::MAX, 0.2)];
    assert_legs_agree_drain_error("overflow", input, 7, "overflow");
}

#[test]
fn legs_agree_order_lock_rejection() {
    // AC-18: legacy append carrying an order_lock path must be rejected.
    let input = vec![make_layer(0, 0.1), make_layer(1, 0.2)];
    assert_legs_agree_drain_error("order-lock", input, 8, "order_lock");
}

#[test]
fn legs_agree_id_exhaustion() {
    // AC-15: input entity at u64::MAX leaves no room for drain-allocated IDs.
    let input = vec![
        make_layer(0, 0.1),
        make_layer_with_entity_id(1, 0.2, u64::MAX),
    ];
    assert_legs_agree_drain_error("id-exhaustion", input, 9, "exhaust");
}
