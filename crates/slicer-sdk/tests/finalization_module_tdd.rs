//! TDD tests for FinalizationModule trait and WIT bindings.
//!
//! These tests verify the API defined in docs/03_wit_and_manifest.md (world-finalization.wit).
//! Tests lock down trait signatures, view types, and output builders.

use slicer_sdk::prelude::*;
use slicer_sdk::test_support::fixtures::{extrusion_path3d_base, print_entity_base, tool_change};
use std::collections::HashMap;

// =============================================================================
// Test 1: FinalizationModule trait exists with lifecycle methods
// =============================================================================

struct TestFinalizationModule {
    initialized: bool,
}

impl FinalizationModule for TestFinalizationModule {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        let _ = config.len();
        Ok(Self { initialized: true })
    }
}

#[test]
fn test_01_finalization_module_trait_exists_with_from_config() {
    let config = ConfigView::from_map(HashMap::new());

    let module = TestFinalizationModule::from_config(&config).expect("from_config should succeed");
    assert!(module.initialized);
}

// =============================================================================
// Test 2: run_finalization signature matches WIT
// =============================================================================

struct FinalizationTestModule;

impl FinalizationModule for FinalizationTestModule {
    fn from_config(_config: &ConfigView) -> Result<Self, ModuleError> {
        Ok(Self)
    }

    fn run_finalization(
        &self,
        layers: &[LayerCollectionView],
        output: &mut FinalizationOutputBuilder,
        config: &ConfigView,
    ) -> Result<(), ModuleError> {
        let _ = layers.len();
        let _ = output;
        let _ = config.len();
        Ok(())
    }
}

// test-quality: compile witness — sole compile check that FinalizationModule::run_finalization (WIT export layer-finalization.run) is implementable and callable with SDK-constructible arguments
#[test]
fn test_02_run_finalization_signature_matches_wit() {
    let config = ConfigView::from_map(HashMap::new());
    let module = FinalizationTestModule::from_config(&config).unwrap();
    let layers: Vec<LayerCollectionView> = vec![];
    let mut output = FinalizationOutputBuilder::new();

    let result = module.run_finalization(&layers, &mut output, &config);
    assert!(result.is_ok());
}

// =============================================================================
// Test 3: LayerCollectionView accessors match WIT resource
// =============================================================================

#[test]
fn test_03_layer_collection_view_accessors() {
    use slicer_ir::{LayerCollectionIR, PrintEntity, ZHop};

    let layer_ir = LayerCollectionIR {
        global_layer_index: 42,
        z: 8.4,
        ..Default::default()
    };

    let view = LayerCollectionView::new(layer_ir);
    assert_eq!(view.layer_index(), 42);
    assert!((view.z() - 8.4).abs() < 1e-6);
    assert_eq!(view.entity_count(), 0);
    assert!(view.tool_changes().is_empty());

    let e1 = PrintEntity {
        entity_id: 1,
        ..print_entity_base(ExtrusionRole::OuterWall)
    };
    let e2 = PrintEntity {
        entity_id: 2,
        ..print_entity_base(ExtrusionRole::SparseInfill)
    };
    let tc = tool_change(3, 0, 2);
    let hop = ZHop {
        after_entity_index: 1,
        hop_height: 0.4,
    };
    let populated_ir = LayerCollectionIR {
        global_layer_index: 7,
        z: 1.4,
        ordered_entities: vec![e1.clone(), e2.clone()],
        tool_changes: vec![tc.clone()],
        z_hops: vec![hop.clone()],
        ..Default::default()
    };

    let populated = LayerCollectionView::new(populated_ir);
    assert_eq!(populated.layer_index(), 7);
    assert!((populated.z() - 1.4).abs() < 1e-6);
    assert_eq!(populated.entity_count(), 2);
    assert_eq!(populated.ordered_entities(), [e1, e2].as_slice());
    assert_eq!(populated.tool_changes(), [tc].as_slice());
    assert_eq!(populated.z_hops(), [hop].as_slice());
}

// =============================================================================
// Test 4: FinalizationOutputBuilder push_entity_to_layer
// =============================================================================

#[test]
fn test_04_finalization_output_builder_push_entity() {
    let mut builder = FinalizationOutputBuilder::new();
    let path = ExtrusionPath3D {
        points: vec![],
        ..extrusion_path3d_base(ExtrusionRole::WipeTower)
    };
    let region_key = RegionKey {
        global_layer_index: 0,
        object_id: "obj-1".to_string(),
        region_id: 0,
        variant_chain: Vec::new(),
    };

    let path2 = ExtrusionPath3D {
        points: vec![],
        ..extrusion_path3d_base(ExtrusionRole::Skirt)
    };
    let region_key2 = RegionKey {
        global_layer_index: 3,
        object_id: "obj-2".to_string(),
        region_id: 5,
        variant_chain: Vec::new(),
    };

    let expected = vec![
        (0, path.clone(), region_key.clone()),
        (3, path2.clone(), region_key2.clone()),
    ];
    assert!(builder.push_entity_to_layer(0, path, 0, region_key).is_ok());
    assert!(builder
        .push_entity_to_layer(3, path2, 1, region_key2)
        .is_ok());
    assert_eq!(builder.entity_pushes(), expected.as_slice());
}

// =============================================================================
// Test 5: FinalizationOutputBuilder insert_synthetic_layer
// =============================================================================

#[test]
fn test_05_finalization_output_builder_insert_synthetic() {
    let mut builder = FinalizationOutputBuilder::new();
    let path = ExtrusionPath3D {
        points: vec![],
        ..extrusion_path3d_base(ExtrusionRole::WipeTower)
    };

    let expected = vec![(5.0, vec![path.clone()])];
    let result = builder.insert_synthetic_layer(5.0, vec![path]);
    assert!(result.is_ok());
    assert_eq!(builder.synthetic_layers(), expected.as_slice());
}

// =============================================================================
// Test 6: Default run_finalization is non-panicking Ok(())
// =============================================================================

struct MinimalFinalizationModule;

impl FinalizationModule for MinimalFinalizationModule {
    fn from_config(_config: &ConfigView) -> Result<Self, ModuleError> {
        Ok(Self)
    }
}

#[test]
fn test_06_default_run_finalization_does_not_panic() {
    let config = ConfigView::from_map(HashMap::new());
    let module = MinimalFinalizationModule::from_config(&config).unwrap();
    let ir = slicer_ir::LayerCollectionIR {
        global_layer_index: 0,
        z: 0.2,
        ..Default::default()
    };
    let layers = vec![LayerCollectionView::new(ir.clone())];
    let mut output = FinalizationOutputBuilder::new();

    let result = module.run_finalization(&layers, &mut output, &config);
    assert!(result.is_ok());
    assert!(output.entity_pushes().is_empty());
    assert!(output.synthetic_layers().is_empty());
    assert!(output.annotations().is_empty());

    // An empty builder applies cleanly and leaves the non-empty layer list
    // byte-for-byte unchanged.
    let mut ir_layers = vec![ir.clone()];
    output
        .apply_to(&mut ir_layers)
        .expect("empty builder must apply cleanly");
    assert_eq!(ir_layers, vec![ir]);
}

// =============================================================================
// Test: LayerCollectionView exposes motion side tables (packet 56)
// =============================================================================

#[test]
fn view_exposes_motion_data() {
    use slicer_ir::{
        EntitySpeedProfile, LayerAnnotation, LayerAnnotationKind, LayerCollectionIR, RetractMode,
        TravelMove, TravelRetract,
    };

    let travel_moves = vec![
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
    ];
    let retracts = vec![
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
    ];
    let speed_profiles = vec![EntitySpeedProfile {
        entity_id: 11,
        factors: vec![1.0, 0.5, 0.25],
    }];
    let annotations = vec![LayerAnnotation {
        after_entity_index: 2,
        kind: LayerAnnotationKind::Raw("G4 S2".to_string()),
    }];

    let ir = LayerCollectionIR {
        global_layer_index: 7,
        z: 1.6,
        travel_moves: travel_moves.clone(),
        retracts: retracts.clone(),
        speed_profiles: speed_profiles.clone(),
        annotations: annotations.clone(),
        ..Default::default()
    };

    let native = LayerCollectionView::new(ir);
    assert_eq!(native.travel_moves(), travel_moves.as_slice());
    assert_eq!(native.retracts(), retracts.as_slice());
    assert_eq!(native.speed_profiles(), speed_profiles.as_slice());
    assert_eq!(native.annotations(), annotations.as_slice());
    assert_eq!(
        native.speed_profile_for(11),
        Some([1.0_f32, 0.5, 0.25].as_slice())
    );
    assert_eq!(native.speed_profile_for(99), None);

    let lazy = LayerCollectionView::new_lazy(7, 1.6, 0, Vec::new(), Vec::new(), Vec::new)
        .with_motion_data(
            travel_moves.clone(),
            retracts.clone(),
            speed_profiles.clone(),
            annotations.clone(),
        );
    assert_eq!(lazy.travel_moves(), travel_moves.as_slice());
    assert_eq!(lazy.retracts(), retracts.as_slice());
    assert_eq!(lazy.speed_profiles(), speed_profiles.as_slice());
    assert_eq!(lazy.annotations(), annotations.as_slice());
    assert_eq!(
        lazy.speed_profile_for(11),
        Some([1.0_f32, 0.5, 0.25].as_slice())
    );
    assert_eq!(lazy.speed_profile_for(99), None);

    let cloned = lazy.clone();
    assert_eq!(cloned.travel_moves(), travel_moves.as_slice());
    assert_eq!(cloned.retracts(), retracts.as_slice());
    assert_eq!(cloned.speed_profiles(), speed_profiles.as_slice());
    assert_eq!(cloned.annotations(), annotations.as_slice());
    let debug = format!("{cloned:?}");
    assert!(debug.contains("travel_moves"), "{debug}");
}

// =============================================================================
// Test 7: All finalization types accessible via prelude
// =============================================================================

// KEEP-review (sdk-module-contracts): a dropped or renamed prelude re-export of the FinalizationModule trait or finalization view/output types would surface only as downstream module compile errors; this test is the SDK-local witness
// test-quality: compile witness — sole compile check that slicer_sdk::prelude re-exports the FinalizationModule trait and the finalization view/output types
#[test]
fn test_07_prelude_exports_all_finalization_types() {
    fn _check_types() {
        fn _takes_finalization_module<T: FinalizationModule>(_: T) {}

        let _: LayerCollectionView;
        let _: FinalizationOutputBuilder;
    }
}
