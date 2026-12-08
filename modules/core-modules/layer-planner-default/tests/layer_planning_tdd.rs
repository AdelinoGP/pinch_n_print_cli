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
