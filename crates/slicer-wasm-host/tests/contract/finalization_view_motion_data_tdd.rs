//! Finalization `LayerCollectionView` motion-data seam (packet 56, WIT 1.3.0).
//!
//! `LayerCollectionViewData::from_ir` must carry the source IR's travel
//! moves, retracts, speed profiles and annotations, and the four WIT
//! accessors must return them field-for-field.
#![allow(missing_docs)]

use slicer_ir::{
    EntitySpeedProfile, LayerAnnotation, LayerAnnotationKind, LayerCollectionIR, RetractMode,
    TravelMove, TravelRetract,
};
use slicer_wasm_host::host::finalization_types as fm;
use slicer_wasm_host::host::{HostExecutionContextBuilder, LayerCollectionViewData};

fn sample_layer() -> LayerCollectionIR {
    LayerCollectionIR {
        global_layer_index: 7,
        z: 1.6,
        travel_moves: vec![
            // exhaustive: TravelMove fields are the fixture
            TravelMove {
                entity_id: 11,
                x: Some(1.5),
                y: Some(-2.25),
                z: Some(0.4),
                f: Some(120.0),
            },
            // exhaustive: TravelMove fields are the fixture
            TravelMove {
                entity_id: 12,
                x: None,
                y: Some(3.0),
                z: None,
                f: None,
            },
        ],
        retracts: vec![
            // exhaustive: TravelRetract fields are the fixture
            TravelRetract {
                after_entity_index: 2,
                length: 0.8,
                speed: 30.0,
                is_unretract: false,
                mode: RetractMode::Gcode,
            },
            // exhaustive: TravelRetract fields are the fixture
            TravelRetract {
                after_entity_index: 4,
                length: 0.6,
                speed: 45.0,
                is_unretract: true,
                mode: RetractMode::Firmware,
            },
        ],
        speed_profiles: vec![EntitySpeedProfile {
            entity_id: 11,
            factors: vec![1.0, 0.5, 0.25],
        }],
        annotations: vec![LayerAnnotation {
            after_entity_index: 2,
            kind: LayerAnnotationKind::Raw("G4 S2".to_string()),
        }],
        ..Default::default()
    }
}

#[test]
fn finalization_view_motion_data_from_ir_matches_source() {
    let layer = sample_layer();
    let data = LayerCollectionViewData::from_ir(&layer);
    assert_eq!(data.layer_index, 7);
    assert_eq!(data.travel_moves, layer.travel_moves);
    assert_eq!(data.retracts, layer.retracts);
    assert_eq!(data.speed_profiles, layer.speed_profiles);
    assert_eq!(data.annotations, layer.annotations);
}

#[test]
fn finalization_view_motion_data_accessors_match_source() {
    let layer = sample_layer();
    let mut ctx = HostExecutionContextBuilder::new("packet56-motion-data", 0.0, 0.2).build();
    let view = ctx
        .push_finalization_layer_view(&layer)
        .expect("push finalization layer view");
    let rep = view.rep();

    let travel_moves =
        <slicer_wasm_host::host::HostExecutionContext as fm::HostLayerCollectionView>::travel_moves(
            &mut ctx,
            wasmtime::component::Resource::new_borrow(rep),
        )
        .expect("travel_moves accessor");
    assert_eq!(travel_moves.len(), 2);
    for (got, want) in travel_moves.iter().zip(&layer.travel_moves) {
        assert_eq!(got.entity_id, want.entity_id);
        assert_eq!(got.x, want.x);
        assert_eq!(got.y, want.y);
        assert_eq!(got.z, want.z);
        assert_eq!(got.f, want.f);
    }

    let retracts =
        <slicer_wasm_host::host::HostExecutionContext as fm::HostLayerCollectionView>::retracts(
            &mut ctx,
            wasmtime::component::Resource::new_borrow(rep),
        )
        .expect("retracts accessor");
    assert_eq!(retracts.len(), 2);
    for (got, want) in retracts.iter().zip(&layer.retracts) {
        assert_eq!(got.after_entity_index, want.after_entity_index);
        assert_eq!(got.length, want.length);
        assert_eq!(got.speed, want.speed);
        assert_eq!(got.is_unretract, want.is_unretract);
        let mode_matches = match want.mode {
            RetractMode::Gcode => matches!(got.mode, fm::RetractModeView::Gcode),
            RetractMode::Firmware => matches!(got.mode, fm::RetractModeView::Firmware),
        };
        assert!(mode_matches, "retract mode must match the IR");
    }

    let speed_profiles
        = <slicer_wasm_host::host::HostExecutionContext as fm::HostLayerCollectionView>::speed_profiles(
            &mut ctx,
            wasmtime::component::Resource::new_borrow(rep),
        )
        .expect("speed_profiles accessor");
    assert_eq!(speed_profiles.len(), 1);
    assert_eq!(speed_profiles[0].entity_id, 11);
    assert_eq!(speed_profiles[0].factors, vec![1.0, 0.5, 0.25]);

    let annotations =
        <slicer_wasm_host::host::HostExecutionContext as fm::HostLayerCollectionView>::annotations(
            &mut ctx,
            wasmtime::component::Resource::new_borrow(rep),
        )
        .expect("annotations accessor");
    assert_eq!(annotations.len(), 1);
    assert_eq!(annotations[0].layer_index, 7);
    assert_eq!(annotations[0].after_entity_index, 2);
    assert!(matches!(
        &annotations[0].kind,
        fm::AnnotationKind::Raw(text) if text == "G4 S2"
    ));

    let reads = ctx.runtime_reads();
    assert!(
        reads.iter().any(|read| read == "LayerCollectionIR"),
        "each accessor must audit a LayerCollectionIR read: {reads:?}"
    );
}
