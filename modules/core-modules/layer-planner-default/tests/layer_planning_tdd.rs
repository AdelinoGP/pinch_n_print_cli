//! TDD tests for DefaultLayerPlanner (TASK-070).
//!
//! Tests verify uniform layer planning, multi-object LCM sync, catch-up layers,
//! and error cases per docs/02_ir_schemas.md and docs/05_module_sdk.md.

use layer_planner_default::DefaultLayerPlanner;
use slicer_sdk::prelude::*;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::LayerPlanningObject;

/// Helper: build a ConfigView with the given parameters.
fn make_config(layer_height: f64, first_layer_height: f64) -> ConfigView {
    ConfigViewBuilder::new()
        .float("layer_height", layer_height)
        .float("initial_layer_print_height", first_layer_height)
        .build()
}

// =============================================================================
// Test 1: Single object, uniform layers
// =============================================================================

#[test]
fn test_single_object_uniform_layers() {
    // 1 object, 2mm tall, layer_height=0.2 → 10 layers, ascending Z
    let config = make_config(0.2, 0.2);
    let module = DefaultLayerPlanner::from_config(&config).unwrap();

    // exhaustive: all fields define this single-object planning fixture.
    let objects = vec![LayerPlanningObject {
        object_id: "obj-1".to_string(),
        object_height: 2.0,
        layer_height: 0.2,
        first_layer_height: 0.2,
        support_raft_layers: 0,
        layer_zs: Vec::new(),
    }];
    let mut output = LayerPlanOutput::new();

    module
        .run_layer_planning(&objects, &mut output, &config)
        .expect("should succeed");

    let layers = output.layers();
    assert_eq!(layers.len(), 10, "2mm / 0.2mm = 10 layers");

    // Ascending Z
    for i in 1..layers.len() {
        assert!(
            layers[i].z > layers[i - 1].z,
            "Z must be strictly ascending: layer {} z={} vs layer {} z={}",
            i - 1,
            layers[i - 1].z,
            i,
            layers[i].z,
        );
    }

    // First layer at initial_layer_print_height
    assert!(
        (layers[0].z - 0.2).abs() < 1e-4,
        "first layer z={}, expected 0.2",
        layers[0].z,
    );

    // Each layer has obj-1 participating
    for layer in layers {
        assert_eq!(layer.active_regions.len(), 1);
        assert_eq!(layer.active_regions[0].object_id, "obj-1");
    }
}

// =============================================================================
// Test 2: First layer height respected
// =============================================================================

#[test]
fn test_initial_layer_print_height_respected() {
    // first_layer=0.3, rest=0.2 → layer 0 z=0.3, layer 1 z=0.5, ...
    let config = make_config(0.2, 0.3);
    let module = DefaultLayerPlanner::from_config(&config).unwrap();

    // exhaustive: all fields define this first-layer-height fixture.
    let objects = vec![LayerPlanningObject {
        object_id: "obj-1".to_string(),
        object_height: 2.0,
        layer_height: 0.2,
        first_layer_height: 0.3,
        support_raft_layers: 0,
        layer_zs: Vec::new(),
    }];
    let mut output = LayerPlanOutput::new();

    module
        .run_layer_planning(&objects, &mut output, &config)
        .expect("should succeed");

    let layers = output.layers();

    // First layer Z = initial_layer_print_height = 0.3
    assert!(
        (layers[0].z - 0.3).abs() < 1e-4,
        "first layer z={}, expected 0.3",
        layers[0].z,
    );

    // First layer effective_layer_height = 0.3
    assert!(
        (layers[0].active_regions[0].effective_layer_height - 0.3).abs() < 1e-4,
        "first layer effective_layer_height={}, expected 0.3",
        layers[0].active_regions[0].effective_layer_height,
    );

    // Second layer Z = 0.3 + 0.2 = 0.5
    assert!(
        (layers[1].z - 0.5).abs() < 1e-4,
        "second layer z={}, expected 0.5",
        layers[1].z,
    );

    // Second layer effective_layer_height = 0.2
    assert!(
        (layers[1].active_regions[0].effective_layer_height - 0.2).abs() < 1e-4,
        "second layer effective_layer_height={}, expected 0.2",
        layers[1].active_regions[0].effective_layer_height,
    );

    // Total layers: first at 0.3, then (2.0 - 0.3) / 0.2 = 8.5 → 9 more = 10 total
    // Actually: 0.3, 0.5, 0.7, 0.9, 1.1, 1.3, 1.5, 1.7, 1.9 = 9 layers
    assert_eq!(
        layers.len(),
        9,
        "0.3 + 8*0.2 = 1.9 ≤ 2.0, 0.3 + 9*0.2 = 2.1 > 2.0"
    );
}

#[test]
fn test_model_layers_start_above_raft_band() {
    let config = ConfigViewBuilder::new()
        .float("layer_height", 0.2)
        .float("initial_layer_print_height", 0.2)
        .int("support_raft_layers", 2)
        .build();
    let module = DefaultLayerPlanner::from_config(&config).unwrap();
    let mut output = LayerPlanOutput::new();
    // exhaustive: all fields define this raft-aware planning fixture.
    let objects = [LayerPlanningObject {
        object_id: "obj-1".to_string(),
        object_height: 1.0,
        layer_height: 0.2,
        first_layer_height: 0.2,
        support_raft_layers: 2,
        layer_zs: Vec::new(),
    }];

    module
        .run_layer_planning(&objects, &mut output, &config)
        .expect("should succeed");

    let layers = output.layers();
    assert_eq!(layers.len(), 7);
    assert!(layers[0].is_raft);
    assert!(layers[1].is_raft);
    assert!(!layers[2].is_raft);
    assert!((layers[2].z - 0.6).abs() < 1e-4);
}

// =============================================================================
// Test 3: Multi-object, same layer height
// =============================================================================

#[test]
fn test_multi_object_same_height() {
    // 2 objects at same 0.2mm layer height, different object heights (1.0 and 2.0)
    let config = make_config(0.2, 0.2);
    let module = DefaultLayerPlanner::from_config(&config).unwrap();

    let objects = vec![
        // exhaustive: all fields define object A's planning fixture.
        LayerPlanningObject {
            object_id: "obj-A".to_string(),
            object_height: 1.0,
            layer_height: 0.2,
            first_layer_height: 0.2,
            support_raft_layers: 0,
            layer_zs: Vec::new(),
        },
        // exhaustive: all fields define object B's planning fixture.
        LayerPlanningObject {
            object_id: "obj-B".to_string(),
            object_height: 2.0,
            layer_height: 0.2,
            first_layer_height: 0.2,
            support_raft_layers: 0,
            layer_zs: Vec::new(),
        },
    ];
    let mut output = LayerPlanOutput::new();

    module
        .run_layer_planning(&objects, &mut output, &config)
        .expect("should succeed");

    let layers = output.layers();

    // Total layers = max(1.0, 2.0) / 0.2 = 10
    assert_eq!(layers.len(), 10);

    // First 5 layers (z=0.2..1.0) both objects participate
    for layer in &layers[..5] {
        assert_eq!(
            layer.active_regions.len(),
            2,
            "both objects should participate at z={}",
            layer.z
        );
    }

    // Last 5 layers (z=1.2..2.0) only obj-B participates
    for layer in &layers[5..] {
        assert_eq!(
            layer.active_regions.len(),
            1,
            "only obj-B should participate at z={}",
            layer.z
        );
        assert_eq!(layer.active_regions[0].object_id, "obj-B");
    }

    // No catch-up layers when same layer height
    for layer in layers {
        for region in &layer.active_regions {
            assert!(
                !region.is_catchup,
                "no catch-up needed when layer heights match"
            );
        }
    }
}

// =============================================================================
// Test 4: Multi-object LCM sync
// =============================================================================

/// A (0.2 mm) and B (0.3 mm) share a 0.2 mm first layer, so the sync grid
/// starts at 0.2 with LCM 0.6: both objects are native on the 0.2 and 0.8 sync
/// planes and need no catch-up. Between syncs each object is present only on
/// its own planes.
#[test]
fn test_multi_object_lcm_sync() {
    let config = make_config(0.2, 0.2);
    let module = DefaultLayerPlanner::from_config(&config).unwrap();

    let objects = vec![
        // exhaustive: all fields define object A's mixed-height fixture.
        LayerPlanningObject {
            object_id: "obj-A".to_string(),
            object_height: 1.2,
            layer_height: 0.2,
            first_layer_height: 0.2,
            support_raft_layers: 0,
            layer_zs: Vec::new(),
        },
        // exhaustive: all fields define object B's mixed-height fixture.
        LayerPlanningObject {
            object_id: "obj-B".to_string(),
            object_height: 1.2,
            layer_height: 0.3,
            first_layer_height: 0.2,
            support_raft_layers: 0,
            layer_zs: Vec::new(),
        },
    ];
    let mut output = LayerPlanOutput::new();

    module
        .run_layer_planning(&objects, &mut output, &config)
        .expect("should succeed");

    let layers = output.layers();
    let table: Vec<(f32, bool, Vec<&str>)> = layers
        .iter()
        .map(|layer| {
            (
                layer.z,
                layer.is_sync_layer,
                layer
                    .active_regions
                    .iter()
                    .map(|region| region.object_id.as_str())
                    .collect(),
            )
        })
        .collect();
    let expected: Vec<(f32, bool, Vec<&str>)> = vec![
        (0.2, true, vec!["obj-A", "obj-B"]),
        (0.4, false, vec!["obj-A"]),
        (0.5, false, vec!["obj-B"]),
        (0.6, false, vec!["obj-A"]),
        (0.8, true, vec!["obj-A", "obj-B"]),
        (1.0, false, vec!["obj-A"]),
        (1.1, false, vec!["obj-B"]),
        (1.2, false, vec!["obj-A"]),
    ];
    assert_eq!(table.len(), expected.len(), "planes {table:?}");
    for (got, want) in table.iter().zip(&expected) {
        assert!((got.0 - want.0).abs() < 1e-5, "plane z {got:?} vs {want:?}");
        assert_eq!((got.1, &got.2), (want.1, &want.2), "plane at z {}", want.0);
    }

    for layer in layers {
        for region in &layer.active_regions {
            assert!(!region.is_catchup, "aligned grids need no catch-up");
            assert_eq!(
                region.region_id, "0",
                "layer planner must emit canonical decimal region ids on mixed-height paths"
            );
        }
    }
}

// =============================================================================
// Test 5: Catch-up layer fields
// =============================================================================

/// docs/01's example: B's 0.3 mm first layer puts the sync origin at 0.3, which
/// A (0.2 mm) misses, so A takes exactly one catch-up row 0.2..0.3 there.
#[test]
fn test_catch_up_layer_fields() {
    let config = make_config(0.2, 0.2);
    let module = DefaultLayerPlanner::from_config(&config).unwrap();

    let objects = vec![
        // exhaustive: all fields define object A's catch-up fixture.
        LayerPlanningObject {
            object_id: "obj-A".to_string(),
            object_height: 1.2,
            layer_height: 0.2,
            first_layer_height: 0.2,
            support_raft_layers: 0,
            layer_zs: Vec::new(),
        },
        // exhaustive: all fields define object B's catch-up fixture.
        LayerPlanningObject {
            object_id: "obj-B".to_string(),
            object_height: 1.2,
            layer_height: 0.3,
            first_layer_height: 0.3,
            support_raft_layers: 0,
            layer_zs: Vec::new(),
        },
    ];
    let mut output = LayerPlanOutput::new();

    module
        .run_layer_planning(&objects, &mut output, &config)
        .expect("should succeed");

    let layers = output.layers();
    let catchups: Vec<(f32, bool, &RegionLayerProposal)> = layers
        .iter()
        .flat_map(|l| {
            l.active_regions
                .iter()
                .filter(|r| r.is_catchup)
                .map(move |r| (l.z, l.is_sync_layer, r))
        })
        .collect();

    assert_eq!(catchups.len(), 1, "one catch-up at the sync origin");
    let (layer_z, on_sync, region) = catchups[0];
    assert_eq!(region.object_id, "obj-A");
    assert!((layer_z - 0.3).abs() < 1e-6, "catch-up at the 0.3 origin");
    assert!(on_sync, "the catch-up plane is a sync plane");
    assert!(
        (region.catchup_z_bottom - 0.2).abs() < 1e-6,
        "catch-up starts at A's previous top"
    );
    assert!(
        (region.effective_layer_height - (layer_z - region.catchup_z_bottom)).abs() < 1e-6,
        "effective_layer_height ({}) must span catchup_z_bottom..z",
        region.effective_layer_height,
    );
    // A restarts its grid at the sync plane: its next plane is 0.5, credited
    // one full step.
    let next_a = layers
        .iter()
        .filter(|l| l.z > layer_z + 1e-6)
        .find_map(|l| {
            l.active_regions
                .iter()
                .find(|r| r.object_id == "obj-A")
                .map(|r| (l.z, r.effective_layer_height))
        })
        .expect("A continues after its catch-up");
    assert!(
        (next_a.0 - 0.5).abs() < 1e-6,
        "A re-bases to 0.5, got {}",
        next_a.0
    );
    assert!(
        (next_a.1 - 0.2).abs() < 1e-6,
        "credited one step, got {}",
        next_a.1
    );
}

// =============================================================================
// Test 6: Empty objects returns error
// =============================================================================

#[test]
fn test_empty_objects_error() {
    let config = make_config(0.2, 0.2);
    let module = DefaultLayerPlanner::from_config(&config).unwrap();

    let objects: Vec<LayerPlanningObject> = vec![];
    let mut output = LayerPlanOutput::new();

    let result = module.run_layer_planning(&objects, &mut output, &config);
    assert!(result.is_err(), "empty objects should return error");

    let err = result.unwrap_err();
    assert!(err.fatal, "empty objects error should be fatal");
}

// =============================================================================
// Test 7: Zero layer height returns error
// =============================================================================

#[test]
fn test_zero_layer_height_error() {
    let config = make_config(0.0, 0.2);
    let module = DefaultLayerPlanner::from_config(&config).unwrap();

    // exhaustive: all fields define the invalid-layer-height fixture.
    let objects = vec![LayerPlanningObject {
        object_id: "obj-1".to_string(),
        object_height: 2.0,
        layer_height: 0.0,
        first_layer_height: 0.2,
        support_raft_layers: 0,
        layer_zs: Vec::new(),
    }];
    let mut output = LayerPlanOutput::new();

    let result = module.run_layer_planning(&objects, &mut output, &config);
    assert!(result.is_err(), "zero layer height should return error");

    let err = result.unwrap_err();
    assert!(err.fatal, "zero layer height error should be fatal");
}

// =============================================================================
// Test 8: Object participation map (correct local/global index mapping)
// =============================================================================

#[test]
fn test_object_participation_map() {
    // 1 object, 2mm tall, 0.2mm layers → 10 layers
    // Each layer should have obj-1 with correct effective_layer_height
    let config = make_config(0.2, 0.2);
    let module = DefaultLayerPlanner::from_config(&config).unwrap();

    // exhaustive: all fields define this participation-map fixture.
    let objects = vec![LayerPlanningObject {
        object_id: "obj-1".to_string(),
        object_height: 2.0,
        layer_height: 0.2,
        first_layer_height: 0.2,
        support_raft_layers: 0,
        layer_zs: Vec::new(),
    }];
    let mut output = LayerPlanOutput::new();

    module
        .run_layer_planning(&objects, &mut output, &config)
        .expect("should succeed");

    let layers = output.layers();
    assert_eq!(layers.len(), 10);

    // Verify Z values match expected sequence
    for (i, layer) in layers.iter().enumerate() {
        let expected_z = 0.2 * (i as f32 + 1.0);
        assert!(
            (layer.z - expected_z).abs() < 1e-4,
            "layer {} z={}, expected {}",
            i,
            layer.z,
            expected_z,
        );
    }

    // Verify all regions have object_id = "obj-1" and consistent effective_layer_height
    for layer in layers {
        assert_eq!(layer.active_regions.len(), 1);
        let r = &layer.active_regions[0];
        assert_eq!(r.object_id, "obj-1");
        assert!((r.effective_layer_height - 0.2).abs() < 1e-4);
        assert!(!r.is_catchup);
        assert!((r.catchup_z_bottom - 0.0).abs() < 1e-6);
    }
}

// =============================================================================
// Test 9: Explicit `layer_zs` schedules (host-derived object-local tops)
// =============================================================================

#[test]
fn explicit_layer_zs_drive_a_verbatim_variable_schedule() {
    let config = make_config(0.2, 0.2);
    let module = DefaultLayerPlanner::from_config(&config).unwrap();

    // exhaustive: all fields define this explicit-schedule fixture.
    let objects = vec![LayerPlanningObject {
        object_id: "obj-1".to_string(),
        object_height: 1.0,
        layer_height: 0.2,
        first_layer_height: 0.2,
        support_raft_layers: 0,
        layer_zs: vec![0.2, 0.4, 0.5, 0.6, 0.7, 0.8, 1.0],
    }];
    let mut output = LayerPlanOutput::new();

    module
        .run_layer_planning(&objects, &mut output, &config)
        .expect("should succeed");

    let layers = output.layers();
    assert!(
        layers.iter().all(|layer| !layer.is_raft),
        "no raft requested"
    );

    // The explicit schedule is authoritative and emitted verbatim (object-local
    // tops; no raft offset when `support_raft_layers` is zero).
    let zs: Vec<f32> = layers.iter().map(|layer| layer.z).collect();
    assert_eq!(zs, vec![0.2f32, 0.4, 0.5, 0.6, 0.7, 0.8, 1.0]);

    // First native plane is credited `first_layer_height`; each later native
    // plane is the variable step to the previous native top.
    let effective: Vec<f32> = layers
        .iter()
        .map(|layer| layer.active_regions[0].effective_layer_height)
        .collect();
    assert_eq!(effective, vec![0.2f32, 0.2, 0.1, 0.1, 0.1, 0.1, 0.2]);

    for layer in layers {
        assert_eq!(layer.active_regions.len(), 1);
        let region = &layer.active_regions[0];
        assert_eq!(region.object_id, "obj-1");
        assert!(!region.is_catchup, "no catch-up at z={}", layer.z);
        assert_eq!(region.catchup_z_bottom, 0.0);
    }
}

/// A variable explicit schedule has no single step, so it is exempt from sync;
/// with B as the only syncing step there is no grid, and each object is present
/// only on its own planes.
#[test]
fn explicit_variable_schedule_is_exempt_from_sync() {
    let config = make_config(0.2, 0.2);
    let module = DefaultLayerPlanner::from_config(&config).unwrap();

    // Object A carries the variable explicit schedule; object B uses the
    // uniform scalar fallback (`layer_zs` empty).
    let objects = vec![
        // exhaustive: all fields define object A's explicit-schedule fixture.
        LayerPlanningObject {
            object_id: "obj-A".to_string(),
            object_height: 1.0,
            layer_height: 0.2,
            first_layer_height: 0.2,
            support_raft_layers: 0,
            layer_zs: vec![0.2, 0.4, 0.5, 0.6, 0.7, 0.8, 1.0],
        },
        // exhaustive: all fields define object B's uniform fixture.
        LayerPlanningObject {
            object_id: "obj-B".to_string(),
            object_height: 1.0,
            layer_height: 0.2,
            first_layer_height: 0.2,
            support_raft_layers: 0,
            layer_zs: Vec::new(),
        },
    ];
    let mut output = LayerPlanOutput::new();

    module
        .run_layer_planning(&objects, &mut output, &config)
        .expect("should succeed");

    let layers = output.layers();
    let zs: Vec<f32> = layers.iter().map(|layer| layer.z).collect();
    assert_eq!(zs, vec![0.2f32, 0.4, 0.5, 0.6, 0.7, 0.8, 1.0]);

    let rows = |object_id: &str| -> Vec<(f32, f32)> {
        layers
            .iter()
            .filter_map(|layer| {
                layer
                    .active_regions
                    .iter()
                    .find(|region| region.object_id == object_id)
                    .map(|region| (layer.z, region.effective_layer_height))
            })
            .collect()
    };
    assert_eq!(
        rows("obj-A"),
        vec![
            (0.2f32, 0.2f32),
            (0.4, 0.2),
            (0.5, 0.1),
            (0.6, 0.1),
            (0.7, 0.1),
            (0.8, 0.1),
            (1.0, 0.2),
        ],
        "A's schedule steps are independent of B's planes"
    );
    assert_eq!(
        rows("obj-B"),
        vec![
            (0.2f32, 0.2f32),
            (0.4, 0.2),
            (0.6, 0.2),
            (0.8, 0.2),
            (1.0, 0.2)
        ],
        "B is absent from A-only planes; no catch-up fills them"
    );
    for layer in layers {
        assert!(!layer.is_sync_layer, "no grid without two syncing steps");
        for region in &layer.active_regions {
            assert!(!region.is_catchup, "no catch-up at z={}", layer.z);
            assert_eq!(region.catchup_z_bottom, 0.0);
        }
    }
}

#[test]
fn explicit_schedule_with_raft_offsets_tops() {
    let config = ConfigViewBuilder::new()
        .float("layer_height", 0.2)
        .float("initial_layer_print_height", 0.2)
        .int("support_raft_layers", 1)
        .build();
    let module = DefaultLayerPlanner::from_config(&config).unwrap();
    let mut output = LayerPlanOutput::new();

    // exhaustive: all fields define the raft-offset explicit-schedule fixture.
    let objects = [LayerPlanningObject {
        object_id: "obj-1".to_string(),
        object_height: 1.0,
        layer_height: 0.2,
        first_layer_height: 0.2,
        support_raft_layers: 1,
        layer_zs: vec![0.2, 0.4],
    }];

    module
        .run_layer_planning(&objects, &mut output, &config)
        .expect("should succeed");

    let layers = output.layers();

    // Derivation from the module's scalar raft convention:
    //   raft_top = first_layer_height + (raft_layers - 1) * layer_height
    //            = 0.2 + 0 * 0.2 = 0.2
    //   raft plane i = first_layer_height + i * layer_height = 0.2
    //   explicit model tops = raft_top + z = 0.2 + 0.2 = 0.4, 0.2 + 0.4 = 0.6
    assert_eq!(layers.len(), 3);
    assert!(layers[0].is_raft);
    assert_eq!(layers[0].z, 0.2f32);
    assert!(!layers[1].is_raft);
    assert_eq!(layers[1].z, 0.4f32);
    assert!(!layers[2].is_raft);
    assert_eq!(layers[2].z, 0.6f32);
}

#[test]
fn explicit_schedule_differs_from_uniform_fallback_negative_control() {
    let config = make_config(0.2, 0.2);
    let module = DefaultLayerPlanner::from_config(&config).unwrap();

    // exhaustive: all fields define the explicit-schedule fixture.
    let explicit = vec![LayerPlanningObject {
        object_id: "obj-1".to_string(),
        object_height: 1.0,
        layer_height: 0.2,
        first_layer_height: 0.2,
        support_raft_layers: 0,
        layer_zs: vec![0.2, 0.4, 0.5, 0.6, 0.7, 0.8, 1.0],
    }];
    // exhaustive: all fields define the uniform-fallback fixture.
    let uniform = vec![LayerPlanningObject {
        object_id: "obj-1".to_string(),
        object_height: 1.0,
        layer_height: 0.2,
        first_layer_height: 0.2,
        support_raft_layers: 0,
        layer_zs: Vec::new(),
    }];

    let mut explicit_output = LayerPlanOutput::new();
    module
        .run_layer_planning(&explicit, &mut explicit_output, &config)
        .expect("should succeed");
    let mut uniform_output = LayerPlanOutput::new();
    module
        .run_layer_planning(&uniform, &mut uniform_output, &config)
        .expect("should succeed");

    let explicit_zs: Vec<f32> = explicit_output
        .layers()
        .iter()
        .map(|layer| layer.z)
        .collect();
    let uniform_zs: Vec<f32> = uniform_output
        .layers()
        .iter()
        .map(|layer| layer.z)
        .collect();

    assert_eq!(explicit_zs, vec![0.2f32, 0.4, 0.5, 0.6, 0.7, 0.8, 1.0]);
    assert_eq!(uniform_zs, vec![0.2f32, 0.4, 0.6, 0.8, 1.0]);
    assert_ne!(
        explicit_zs, uniform_zs,
        "an implementation that ignores layer_zs would emit the uniform grid"
    );
}

#[test]
fn invalid_layer_zs_is_fatal_error() {
    let config = make_config(0.2, 0.2);
    let module = DefaultLayerPlanner::from_config(&config).unwrap();

    let invalid_schedules = [
        vec![0.0],
        vec![-0.1],
        vec![f64::NAN],
        vec![f64::INFINITY],
        vec![0.2, f64::NEG_INFINITY],
    ];

    for schedule in invalid_schedules {
        // exhaustive: all fields define the invalid-layer_zs fixture.
        let objects = vec![LayerPlanningObject {
            object_id: "obj-1".to_string(),
            object_height: 1.0,
            layer_height: 0.2,
            first_layer_height: 0.2,
            support_raft_layers: 0,
            layer_zs: schedule,
        }];
        let mut output = LayerPlanOutput::new();

        let err = module
            .run_layer_planning(&objects, &mut output, &config)
            .expect_err("non-finite or non-positive layer_zs must be fatal");

        assert!(err.fatal, "layer_zs error must be fatal: {err}");
        assert_eq!(err.code, 6, "named layer_zs error code: {err}");
        assert!(
            err.message.contains("layer_zs"),
            "message must name the field: {err}"
        );
    }
}

// =============================================================================
// Packet 08 (X-BUG-02/MX-016 remaining half): non-finite scalar heights
// =============================================================================

/// AC-6: a non-finite `layer_height` is rejected with the fatal
/// `ERR_NON_FINITE_HEIGHT` (7) code naming the field, instead of being
/// planned. Pre-fix the `<= 0.0` check is false for NaN and ±inf, so the
/// object was planned with a non-finite height.
#[test]
fn test_non_finite_layer_height_rejected() {
    let config = make_config(0.2, 0.2);
    let module = DefaultLayerPlanner::from_config(&config).unwrap();

    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        // exhaustive: all fields define the non-finite-layer_height fixture.
        let objects = vec![LayerPlanningObject {
            object_id: "obj-1".to_string(),
            object_height: 2.0,
            layer_height: bad,
            first_layer_height: 0.2,
            support_raft_layers: 0,
            layer_zs: Vec::new(),
        }];
        let mut output = LayerPlanOutput::new();

        let err = module
            .run_layer_planning(&objects, &mut output, &config)
            .expect_err("a non-finite layer_height must be fatal");
        assert!(
            err.fatal,
            "non-finite layer_height error must be fatal: {err}"
        );
        assert_eq!(err.code, 7, "ERR_NON_FINITE_HEIGHT code: {err}");
        assert!(
            err.message.contains("layer_height"),
            "message must name the field: {err}"
        );
    }
}

/// AC-N6: all three scalar fields are validated, not just `layer_height`.
/// `first_layer_height = +inf` and `object_height = NaN` each return the same
/// fatal code with the field named in the message, and a wholly finite object
/// still produces its layers (the pre-existing finite skip path for
/// `object_height <= 0.0` is unchanged by the new validation).
#[test]
fn test_non_finite_first_layer_height_and_object_height_rejected() {
    let config = make_config(0.2, 0.2);
    let module = DefaultLayerPlanner::from_config(&config).unwrap();

    // exhaustive: all fields define the wholly finite sibling fixture.
    let finite_object = LayerPlanningObject {
        object_id: "obj-finite".to_string(),
        object_height: 2.0,
        layer_height: 0.2,
        first_layer_height: 0.2,
        support_raft_layers: 0,
        layer_zs: Vec::new(),
    };

    // first_layer_height = +inf: fatal code 7 naming the field, with a wholly
    // finite sibling in the same batch — the batch is rejected atomically
    // rather than silently planning around the non-finite object.
    // exhaustive: all fields define the non-finite-first_layer_height fixture.
    let inf_first = LayerPlanningObject {
        object_id: "obj-inf-first".to_string(),
        object_height: 2.0,
        layer_height: 0.2,
        first_layer_height: f64::INFINITY,
        support_raft_layers: 0,
        layer_zs: Vec::new(),
    };
    let mut output = LayerPlanOutput::new();
    let err = module
        .run_layer_planning(&[finite_object.clone(), inf_first], &mut output, &config)
        .expect_err("a non-finite first_layer_height must be fatal");
    assert!(err.fatal, "first_layer_height error must be fatal: {err}");
    assert_eq!(err.code, 7, "ERR_NON_FINITE_HEIGHT code: {err}");
    assert!(
        err.message.contains("first_layer_height"),
        "message must name first_layer_height: {err}"
    );

    // object_height = NaN: same fatal code, message names object_height.
    // Pre-fix this never satisfied the layer loop's termination check.
    // exhaustive: all fields define the NaN-object_height fixture.
    let nan_height = LayerPlanningObject {
        object_id: "obj-nan-height".to_string(),
        object_height: f64::NAN,
        layer_height: 0.2,
        first_layer_height: 0.2,
        support_raft_layers: 0,
        layer_zs: Vec::new(),
    };
    let mut output = LayerPlanOutput::new();
    let err = module
        .run_layer_planning(&[finite_object.clone(), nan_height], &mut output, &config)
        .expect_err("a NaN object_height must be fatal");
    assert!(err.fatal, "object_height error must be fatal: {err}");
    assert_eq!(err.code, 7, "ERR_NON_FINITE_HEIGHT code: {err}");
    assert!(
        err.message.contains("object_height"),
        "message must name object_height: {err}"
    );

    // The wholly finite object from the same fixture batch still produces its
    // layers once the non-finite sibling is absent, and the pre-existing
    // finite skip path (`object_height <= 0.0` continues past the object) is
    // unchanged by the new validation.
    // exhaustive: all fields define the finite zero-height skip fixture.
    let zero_height = LayerPlanningObject {
        object_id: "obj-zero".to_string(),
        object_height: 0.0,
        layer_height: 0.2,
        first_layer_height: 0.2,
        support_raft_layers: 0,
        layer_zs: Vec::new(),
    };
    let mut output = LayerPlanOutput::new();
    module
        .run_layer_planning(&[finite_object, zero_height], &mut output, &config)
        .expect("a wholly finite batch still plans");
    let layers = output.layers();
    assert!(
        !layers.is_empty(),
        "the wholly finite object must still produce its layers"
    );
    assert!(
        layers.iter().all(|layer| layer
            .active_regions
            .iter()
            .all(|region| region.object_id == "obj-finite")),
        "only the wholly finite object participates; the zero-height object is skipped"
    );
}

#[test]
fn explicit_first_layer_credit_applies_to_the_first_scheduled_plane() {
    // Object A's schedule starts at 0.4, above its 0.3 first-layer height, so
    // it is not the uniform schedule and is exempt from sync. A is absent from
    // B's 0.3 plane, and its first scheduled plane at 0.4 is credited
    // `first_layer_height` (0.3), not `layer_height` (0.1).
    let config = make_config(0.1, 0.3);
    let module = DefaultLayerPlanner::from_config(&config).unwrap();

    let objects = vec![
        // exhaustive: all fields define object A's delayed-schedule fixture.
        LayerPlanningObject {
            object_id: "obj-A".to_string(),
            object_height: 0.6,
            layer_height: 0.1,
            first_layer_height: 0.3,
            support_raft_layers: 0,
            layer_zs: vec![0.4, 0.5, 0.6],
        },
        // exhaustive: all fields define object B's uniform fixture.
        LayerPlanningObject {
            object_id: "obj-B".to_string(),
            object_height: 0.6,
            layer_height: 0.1,
            first_layer_height: 0.3,
            support_raft_layers: 0,
            layer_zs: Vec::new(),
        },
    ];
    let mut output = LayerPlanOutput::new();

    module
        .run_layer_planning(&objects, &mut output, &config)
        .expect("should succeed");

    let layers = output.layers();
    let zs: Vec<f32> = layers.iter().map(|layer| layer.z).collect();
    assert_eq!(zs, vec![0.3f32, 0.4, 0.5, 0.6]);

    let a_regions: Vec<(f32, bool, f32)> = layers
        .iter()
        .filter_map(|layer| {
            layer
                .active_regions
                .iter()
                .find(|region| region.object_id == "obj-A")
                .map(|region| (layer.z, region.is_catchup, region.effective_layer_height))
        })
        .collect();

    assert_eq!(
        a_regions,
        vec![
            (0.4f32, false, 0.3f32),
            (0.5f32, false, 0.1f32),
            (0.6f32, false, 0.1f32),
        ],
        "A is absent at 0.3 and its first scheduled plane keeps the first_layer_height credit"
    );
}

// =============================================================================
// Test 12: canonical midpoint termination (`generate_object_layers`)
// =============================================================================

/// Canonical `generate_object_layers` (`Slicing.cpp`) keeps a layer while its
/// midpoint (`print_z + 0.5 × height`) is below the object height, so a
/// fractional object height gains a final layer whose print top overshoots it.
/// A 0.55 mm object with 0.2 mm layers therefore plans three layers
/// (0.2 / 0.4 / **0.6**); a top-based loop plans two.
#[test]
fn uniform_plan_keeps_the_canonical_final_layer_on_a_fractional_height() {
    let config = make_config(0.2, 0.2);
    let module = DefaultLayerPlanner::from_config(&config).unwrap();

    // exhaustive: all fields define this fractional-height fixture.
    let objects = vec![LayerPlanningObject {
        object_id: "obj-1".to_string(),
        object_height: 0.55,
        layer_height: 0.2,
        first_layer_height: 0.2,
        support_raft_layers: 0,
        layer_zs: Vec::new(),
    }];
    let mut output = LayerPlanOutput::new();

    module
        .run_layer_planning(&objects, &mut output, &config)
        .expect("should succeed");

    let zs: Vec<f32> = output.layers().iter().map(|layer| layer.z).collect();
    assert_eq!(zs, vec![0.2f32, 0.4, 0.6]);
}

/// The host-derived explicit schedule is authoritative, so its native planes
/// must survive the merge even when a plane's print top is above the object
/// height: the schedule's own midpoint termination already decided the plane
/// belongs to the object. This is the base fixture's 496th layer (99.2 on a
/// 99.1598 mm object); the merge's own top-based filter used to drop it and
/// silently keep 495.
#[test]
fn explicit_schedule_keeps_a_native_plane_above_the_object_height() {
    let config = make_config(0.2, 0.2);
    let module = DefaultLayerPlanner::from_config(&config).unwrap();

    // exhaustive: all fields define this above-height native-plane fixture.
    let objects = vec![LayerPlanningObject {
        object_id: "obj-1".to_string(),
        object_height: 0.55,
        layer_height: 0.2,
        first_layer_height: 0.2,
        support_raft_layers: 0,
        layer_zs: vec![0.2, 0.4, 0.6],
    }];
    let mut output = LayerPlanOutput::new();

    module
        .run_layer_planning(&objects, &mut output, &config)
        .expect("should succeed");

    let layers = output.layers();
    let zs: Vec<f32> = layers.iter().map(|layer| layer.z).collect();
    assert_eq!(zs, vec![0.2f32, 0.4, 0.6]);

    let last = layers.last().expect("three layers");
    assert_eq!(last.active_regions.len(), 1);
    let region = &last.active_regions[0];
    assert!(
        !region.is_catchup,
        "the 0.6 plane is native, not a catch-up"
    );
    assert!(
        (region.effective_layer_height - 0.2).abs() < 1e-6,
        "the native step is 0.2, got {}",
        region.effective_layer_height
    );
}

// =============================================================================
// Packet 06 (MX-015): plane identity is decided in `f64` and narrowed to the
// `f32` wire type exactly once per emitted proposal. These fixtures sit above
// the ~8.39 mm crossover where one `f32` ulp exceeds `Z_EPS` (1e-6 mm), so the
// pre-fix narrow-then-dedup could split one physical plane into two global
// layers, each carrying only the rows that rounded to its side.
// =============================================================================

/// The emitted `LayerProposal.z` sequence must be strictly ascending: the wire
/// type is `f32`, so two proposals at one z would be indistinguishable
/// downstream. Shared by the packet-06 fixtures.
fn assert_strictly_ascending(layers: &[LayerProposal]) {
    for pair in layers.windows(2) {
        assert!(
            pair[1].z > pair[0].z,
            "emitted z sequence must be strictly ascending, got {} then {}",
            pair[0].z,
            pair[1].z
        );
    }
}

/// Builds the packet-06 two-object fixture: each object carries a single-entry
/// explicit `layer_zs` schedule and sets `first_layer_height` to its own entry,
/// so `ObjectPlan::syncs_as_uniform` holds for both and `SyncGrid::for_plans`
/// sees one distinct step (no grid, hence no catch-up rows). Both objects share
/// `layer_height`; `object_height` is inert for explicit schedules (they are
/// emitted verbatim) and only needs to be positive.
fn two_object_single_plane_fixture(z_a: f64, z_b: f64) -> Vec<LayerPlanningObject> {
    vec![
        // exhaustive: all fields define object A's single-plane schedule fixture.
        LayerPlanningObject {
            object_id: "obj-A".to_string(),
            object_height: 200.0,
            layer_height: 0.2,
            first_layer_height: z_a,
            support_raft_layers: 0,
            layer_zs: vec![z_a],
        },
        // exhaustive: all fields define object B's single-plane schedule fixture.
        LayerPlanningObject {
            object_id: "obj-B".to_string(),
            object_height: 200.0,
            layer_height: 0.2,
            first_layer_height: z_b,
            support_raft_layers: 0,
            layer_zs: vec![z_b],
        },
    ]
}

/// Runs the planner on `objects` and returns the emitted proposals in push order.
fn run_fixture(objects: &[LayerPlanningObject]) -> Vec<LayerProposal> {
    let config = make_config(0.2, 0.2);
    let module = DefaultLayerPlanner::from_config(&config).unwrap();
    let mut output = LayerPlanOutput::new();
    module
        .run_layer_planning(objects, &mut output, &config)
        .expect("should succeed");
    output.layers().to_vec()
}

/// AC-5: two single-entry explicit schedules at `z - 5e-8` and `z + 5e-8`,
/// where `z` is the `f64` midpoint between `16.0f32` and its successor. The
/// entries differ by only 1e-7 mm in `f64` yet narrow to *different* `f32`s
/// (16.0 and 16.0000019073486328), so the pre-fix narrow-then-dedup emitted
/// two proposals of one region each; the `f64` dedup must merge them into one
/// proposal carrying both regions.
#[test]
fn plane_dedup_holds_across_f32_rounding_boundary() {
    let successor = f64::from(f32::from_bits(16.0f32.to_bits() + 1));
    let z = (16.0 + successor) / 2.0;
    let objects = two_object_single_plane_fixture(z - 5e-8, z + 5e-8);

    let layers = run_fixture(&objects);

    assert_strictly_ascending(&layers);
    assert_eq!(
        layers.len(),
        1,
        "two f64 planes 1e-7 mm apart are one physical plane; pre-fix the f32 \
         dedup split them into two proposals of one region each, got {} proposals at {:?}",
        layers.len(),
        layers.iter().map(|layer| layer.z).collect::<Vec<_>>()
    );
    assert!(
        layers[0].z == 16.0f32 || layers[0].z == f32::from_bits(16.0f32.to_bits() + 1),
        "the merged plane's emitted z must be one of the two narrowed values, got {}",
        layers[0].z
    );
    let ids: Vec<&str> = layers[0]
        .active_regions
        .iter()
        .map(|region| region.object_id.as_str())
        .collect();
    assert_eq!(
        ids,
        vec!["obj-A", "obj-B"],
        "the single merged plane must carry both objects' regions in plan order"
    );
    assert!(!layers[0].is_raft && !layers[0].is_sync_layer);
}

/// AC-6: both entries narrow to `99.2f32` — `base` is `99.2f32` widened to
/// `f64`, and `base + 1.5e-6` sits below the `f32` rounding midpoint
/// (99.200000762939453125) — while their `f64` gap (1.5e-6) exceeds `Z_EPS`.
/// Only `same_plane`'s wire-equality clause keeps the plane single; dropping
/// it emits two proposals that both narrow to `99.2f32`, which the
/// strictly-ascending guard rejects. The planes are spelled as `99.2f32 as f64`
/// plus a small `f64` delta on purpose: the decimal spelling `99.2 + 2e-6`
/// sits above the rounding midpoint and would round to a different `f32`,
/// exercising the tolerance clause instead of the wire clause.
#[test]
fn emitted_plane_zs_stay_strictly_ascending() {
    let base = 99.2f32 as f64;
    let objects = two_object_single_plane_fixture(base, base + 1.5e-6);

    let layers = run_fixture(&objects);

    assert_strictly_ascending(&layers);
    assert_eq!(
        layers.len(),
        1,
        "two f64 planes that narrow to the same f32 are one wire plane; dropping \
         same_plane's wire-equality clause emits two proposals that both narrow to \
         99.2f32, got {} proposals at {:?}",
        layers.len(),
        layers.iter().map(|layer| layer.z).collect::<Vec<_>>()
    );
    assert_eq!(layers[0].z, 99.2f32);
    let ids: Vec<&str> = layers[0]
        .active_regions
        .iter()
        .map(|region| region.object_id.as_str())
        .collect();
    assert_eq!(
        ids,
        vec!["obj-A", "obj-B"],
        "the single wire plane must carry both objects' regions in plan order"
    );
}

/// AC-N3: `base + 1e-5` exceeds both `Z_EPS` and one `f32` ulp at 99.2
/// (7.6293945e-6), so the entries narrow to distinct `f32`s and must stay two
/// proposals with distinct z — the tolerance must not over-merge.
#[test]
fn distinct_planes_beyond_z_eps_stay_separate() {
    let base = 99.2f32 as f64;
    let objects = two_object_single_plane_fixture(base, base + 1e-5);

    let layers = run_fixture(&objects);

    assert_strictly_ascending(&layers);
    assert_eq!(
        layers.len(),
        2,
        "planes 1e-5 mm apart (above Z_EPS and above one f32 ulp at 99.2) must stay \
         separate, got {} proposals at {:?}",
        layers.len(),
        layers.iter().map(|layer| layer.z).collect::<Vec<_>>()
    );
    assert_eq!(layers[0].z, 99.2f32);
    assert_ne!(
        layers[0].z, layers[1].z,
        "the two proposals must carry distinct z"
    );
    assert_eq!(layers[0].active_regions.len(), 1);
    assert_eq!(layers[0].active_regions[0].object_id, "obj-A");
    assert_eq!(layers[1].active_regions.len(), 1);
    assert_eq!(layers[1].active_regions[0].object_id, "obj-B");
}

/// Builds the packet-06 two-object raft fixture: each object contributes exactly
/// one raft plane at its own `first_layer_height` (`support_raft_layers: 1`) and
/// carries a single-entry explicit `layer_zs` schedule at the same Z, so the
/// model band is one merged proposal both before and after the raft-path fix
/// and the raft band is the only discriminator. `object_height` is inert for
/// explicit schedules (they are emitted verbatim) and only needs to be positive.
fn two_object_single_raft_plane_fixture(z_a: f64, z_b: f64) -> Vec<LayerPlanningObject> {
    vec![
        // exhaustive: all fields define object A's single-raft-plane fixture.
        LayerPlanningObject {
            object_id: "obj-A".to_string(),
            object_height: 200.0,
            layer_height: 0.2,
            first_layer_height: z_a,
            support_raft_layers: 1,
            layer_zs: vec![z_a],
        },
        // exhaustive: all fields define object B's single-raft-plane fixture.
        LayerPlanningObject {
            object_id: "obj-B".to_string(),
            object_height: 200.0,
            layer_height: 0.2,
            first_layer_height: z_b,
            support_raft_layers: 1,
            layer_zs: vec![z_b],
        },
    ]
}

/// AC-7: the two raft planes differ by 1e-9 mm in `f64` — obj-A at
/// `mid - 0.5e-9`, obj-B at `mid + 0.5e-9`, where `mid` is the `f64` midpoint
/// between `16.0f32` and its successor — so the pair straddles the `f32`
/// rounding midpoint and narrows to *different* `f32`s (16.0 and
/// 16.0000019073486328125) whose `f32` gap (1.9073486e-6) exceeds the old bare
/// `1e-6` comparison. Pre-fix the narrow-then-compare raft path emitted two
/// raft proposals of one region each while the model-layer path, already
/// decided in `f64`, merged the same 1e-9 mm gap into one proposal carrying
/// both regions; `merge_raft_sequences` must dedup and region-match with the
/// same `same_plane` rule and yield one raft `LayerProposal` carrying both.
#[test]
fn raft_plane_dedup_matches_model_layer_precision() {
    let successor = f64::from(f32::from_bits(16.0f32.to_bits() + 1));
    let mid = (16.0 + successor) / 2.0;
    let objects = two_object_single_raft_plane_fixture(mid - 0.5e-9, mid + 0.5e-9);

    let layers = run_fixture(&objects);

    assert_strictly_ascending(&layers);

    // The model band, decided in `f64` with `same_plane` since step 5, merges
    // this same 1e-9 mm gap into one proposal carrying both regions; the raft
    // band must agree with it plane-for-plane.
    let model: Vec<&LayerProposal> = layers.iter().filter(|layer| !layer.is_raft).collect();
    assert_eq!(
        model.len(),
        1,
        "the model band merges the 1e-9 mm f64 gap into one proposal, got {}",
        model.len()
    );
    let model_ids: Vec<&str> = model[0]
        .active_regions
        .iter()
        .map(|region| region.object_id.as_str())
        .collect();
    assert_eq!(
        model_ids,
        vec!["obj-A", "obj-B"],
        "the merged model plane must carry both objects' regions in plan order"
    );

    let raft: Vec<&LayerProposal> = layers.iter().filter(|layer| layer.is_raft).collect();
    assert_eq!(
        raft.len(),
        1,
        "two raft planes 1e-9 mm apart in f64 are one physical plane; the pre-fix narrow-then-compare raft path split them into two proposals of one region each, got {} raft proposals at {:?}",
        raft.len(),
        raft.iter().map(|layer| layer.z).collect::<Vec<_>>()
    );
    assert!(
        raft[0].z == 16.0f32 || raft[0].z == f32::from_bits(16.0f32.to_bits() + 1),
        "the merged raft plane's emitted z must be one of the two narrowed values, got {}",
        raft[0].z
    );
    let raft_ids: Vec<&str> = raft[0]
        .active_regions
        .iter()
        .map(|region| region.object_id.as_str())
        .collect();
    assert_eq!(
        raft_ids,
        vec!["obj-A", "obj-B"],
        "the single merged raft plane must carry both objects' regions in plan order"
    );
}
