//! TDD tests for the new FinalizationOutputBuilder methods (Packet 40 / 41).
//!
//! Packet 41 migrates the three closure-typed methods to enum-typed forms:
//!   - modify_entity(layer, entity_id, EntityMutation)
//!   - sort_layer_by(layer, SortKey)
//!   - insert_synthetic_layer_after(idx, SyntheticLayerData)
//!
//! The enum-typed `EntityMutation` / `SortKey` / `SyntheticLayerData` API is
//! the current API.

use slicer_ir::{LayerCollectionIR, PrintEntity, TravelMove};
use slicer_sdk::prelude::*;
use slicer_sdk::test_support::fixtures::extrusion_path3d_base;
use slicer_sdk::test_support::fixtures::print_entity_base;
use slicer_sdk::{EntityMutation, OrderLockAllocator, SortKey, SyntheticLayerData};

#[test]
fn order_lock_allocator_sequence() {
    let mut allocator = OrderLockAllocator::new();
    assert_eq!(allocator.allocate(), Some(1));
    assert_eq!(allocator.allocate(), Some(2));
    assert_eq!(allocator.allocate(), Some(3));

    let mut exhausted = OrderLockAllocator::from_next(1 << 63);
    assert_eq!(exhausted.allocate(), None);

    let mut last = OrderLockAllocator::from_next((1 << 63) - 1);
    assert_eq!(last.allocate(), Some((1 << 63) - 1));
    assert_eq!(last.allocate(), None);
}

// =============================================================================
// Fixture helpers
// =============================================================================

/// Build a dummy `ExtrusionPath3D` for a given role.
fn make_path(role: ExtrusionRole) -> ExtrusionPath3D {
    ExtrusionPath3D {
        points: vec![],
        ..extrusion_path3d_base(role)
    }
}

/// Build a dummy `ExtrusionPath3D` with per-point flow_factors set.
fn make_path_with_flow(role: ExtrusionRole, flow_factor: f32) -> ExtrusionPath3D {
    ExtrusionPath3D {
        points: vec![
            slicer_ir::Point3WithWidth {
                x: 0.0,
                y: 0.0,
                z: 0.2,
                width: 0.4,
                flow_factor,
                ..Default::default()
            },
            slicer_ir::Point3WithWidth {
                x: 1.0,
                y: 0.0,
                z: 0.2,
                width: 0.4,
                flow_factor,
                ..Default::default()
            },
        ],
        ..extrusion_path3d_base(role)
    }
}

/// Build a dummy `RegionKey`.
fn make_region_key() -> RegionKey {
    RegionKey {
        global_layer_index: 0,
        object_id: "obj-1".to_string(),
        region_id: 0,
        variant_chain: Vec::new(),
    }
}

/// Build a `PrintEntity` with a specific `entity_id` and role.
fn make_entity(entity_id: u64, role: ExtrusionRole) -> PrintEntity {
    PrintEntity {
        entity_id,
        path: make_path(role.clone()),
        region_key: make_region_key(),
        ..print_entity_base(role)
    }
}

/// Build a `PrintEntity` whose `region_key.global_layer_index` carries the
/// index of the row it lives on (the consistent pre-insert fixture shape).
fn make_entity_on_layer(entity_id: u64, role: ExtrusionRole, layer_index: u32) -> PrintEntity {
    let mut entity = make_entity(entity_id, role);
    entity.region_key.global_layer_index = layer_index;
    entity
}

/// Build a `LayerCollectionIR` pre-seeded with the given entities.
fn make_layer(global_layer_index: u32, z: f32, entities: Vec<PrintEntity>) -> LayerCollectionIR {
    LayerCollectionIR {
        global_layer_index,
        z,
        ordered_entities: entities,
        ..Default::default()
    }
}

/// Build a Vec of N simple layers (no entities).
fn make_layers(n: u32) -> Vec<LayerCollectionIR> {
    (0..n)
        .map(|i| make_layer(i, i as f32 * 0.2, vec![]))
        .collect()
}

#[test]
fn order_lock_finalization_rejects_geometry_change() {
    let mut locked = make_entity(1, ExtrusionRole::SparseInfill);
    locked.path.order_lock = Some(7);
    locked.path.points = vec![slicer_ir::Point3WithWidth {
        x: 0.0,
        y: 0.0,
        z: 0.2,
        width: 0.4,
        ..Default::default()
    }];
    let original = make_layer(0, 0.2, vec![locked.clone()]);
    let mut layers = vec![original.clone()];
    let mut builder = FinalizationOutputBuilder::new();
    builder
        .modify_entity(
            0,
            1,
            EntityMutation::SetPathPoints(vec![slicer_ir::Point3WithWidth {
                x: 1.0,
                y: 0.0,
                z: 0.2,
                width: 0.4,
                ..Default::default()
            }]),
        )
        .expect("record geometry mutation");
    let error = builder
        .apply_to(&mut layers)
        .expect_err("locked geometry must reject")
        .to_string();
    assert!(error.contains("locked") && error.contains("geometry"));
    assert_eq!(layers, vec![original.clone()]);

    let mut layers = vec![original.clone()];
    let mut builder = FinalizationOutputBuilder::new();
    builder
        .modify_entity(0, 1, EntityMutation::SetSpeedFactor(0.5))
        .expect("record speed mutation");
    builder
        .apply_to(&mut layers)
        .expect("speed side mutation is legal");
    assert_eq!(layers[0].ordered_entities[0].path.speed_factor, 0.5);

    let mut first = make_entity(2, ExtrusionRole::OuterWall);
    let mut second = make_entity(1, ExtrusionRole::OuterWall);
    first.path.order_lock = Some(8);
    second.path.order_lock = Some(8);
    let original = make_layer(
        0,
        0.2,
        vec![first, second, make_entity(3, ExtrusionRole::OuterWall)],
    );
    let mut layers = vec![original.clone()];
    let mut builder = FinalizationOutputBuilder::new();
    builder
        .sort_layer_by(0, SortKey::ByEntityId)
        .expect("record sort");
    let error = builder
        .apply_to(&mut layers)
        .expect_err("reordered block must reject")
        .to_string();
    assert!(error.contains("locked entity block"));
    assert_eq!(layers, vec![original]);

    let mut first = make_entity(2, ExtrusionRole::OuterWall);
    let mut second = make_entity(3, ExtrusionRole::OuterWall);
    first.path.order_lock = Some(9);
    second.path.order_lock = Some(9);
    let mut layers = vec![make_layer(
        0,
        0.2,
        vec![make_entity(1, ExtrusionRole::OuterWall), first, second],
    )];
    let mut builder = FinalizationOutputBuilder::new();
    builder
        .sort_layer_by(0, SortKey::ByEntityId)
        .expect("record unit sort");
    builder.apply_to(&mut layers).expect("whole block may move");
}

#[test]
fn order_lock_remap_wired_at_finalization_merge() {
    let mut first = make_entity(1, ExtrusionRole::OuterWall);
    let mut second = make_entity(2, ExtrusionRole::OuterWall);
    first.path.order_lock = Some(1);
    second.path.order_lock = Some(2);
    let mut layers = vec![make_layer(0, 0.2, vec![first, second])];
    FinalizationOutputBuilder::new()
        .apply_to(&mut layers)
        .expect("finalization remap should succeed");
    assert_eq!(layers[0].ordered_entities[0].path.order_lock, Some(1 << 63));
    assert_eq!(
        layers[0].ordered_entities[1].path.order_lock,
        Some((1 << 63) | 1)
    );

    let mut existing_global = make_entity(1, ExtrusionRole::OuterWall);
    let mut new_local = make_entity(2, ExtrusionRole::OuterWall);
    existing_global.path.order_lock = Some(1 << 63);
    new_local.path.order_lock = Some(1);
    let mut layers = vec![make_layer(0, 0.2, vec![existing_global, new_local])];
    FinalizationOutputBuilder::new()
        .apply_to(&mut layers)
        .expect("finalization remap should continue existing globals");
    assert_eq!(layers[0].ordered_entities[0].path.order_lock, Some(1 << 63));
    assert_eq!(
        layers[0].ordered_entities[1].path.order_lock,
        Some((1 << 63) | 1)
    );
}

// =============================================================================
// AC-1: push_with_priority_lands_at_sorted_position
// =============================================================================

/// Given a layer with entities [OuterWall(id=1), SparseInfill(id=2), TopSolidInfill(id=3)]
/// (producer-emit order), when push_entity_with_priority is called for Ironing at
/// ExtrusionRole::Ironing.default_priority(), and apply_to runs, the post-merge
/// ordered_entities role order is [OuterWall, SparseInfill, TopSolidInfill, Ironing].
#[test]
fn push_with_priority_lands_at_sorted_position() {
    let entities = vec![
        make_entity(1, ExtrusionRole::OuterWall),
        make_entity(2, ExtrusionRole::SparseInfill),
        make_entity(3, ExtrusionRole::TopSolidInfill),
    ];
    let mut layers = vec![make_layer(0, 0.2, entities)];

    let mut builder = FinalizationOutputBuilder::new();
    let ironing_path = make_path(ExtrusionRole::Ironing);
    let priority = ExtrusionRole::Ironing.default_priority();
    builder
        .push_entity_with_priority(0, ironing_path, 0, make_region_key(), priority)
        .expect("push_entity_with_priority should succeed");

    builder
        .apply_to(&mut layers)
        .expect("apply_to should succeed");

    let roles: Vec<&ExtrusionRole> = layers[0].ordered_entities.iter().map(|e| &e.role).collect();
    assert_eq!(roles.len(), 4);
    assert_eq!(roles[0], &ExtrusionRole::OuterWall);
    assert_eq!(roles[1], &ExtrusionRole::SparseInfill);
    assert_eq!(roles[2], &ExtrusionRole::TopSolidInfill);
    assert_eq!(roles[3], &ExtrusionRole::Ironing);
}

// =============================================================================
// AC-3: sort_layer_by_priority_and_entity_id (migrated from closure to enum form)
// =============================================================================

/// With 5 entities at varying roles, after sort_layer_by(SortKey::ByPriorityAndEntityId)
/// and apply_to, the layer is sorted ascending by (role.default_priority(), entity_id).
/// Travel-anchor regression check: TravelMoves are populated with entity_id anchors that
/// include both forward references (entity later in pre-sort order) and backward references
/// (entity earlier in pre-sort order), so the assertion is non-trivial.
#[test]
fn sort_layer_by_priority_and_entity_id() {
    // Intentionally out of sorted order to make the sort observable.
    // Pre-sort order: [id=5/SparseInfill, id=1/OuterWall, id=3/Ironing, id=2/InnerWall, id=4/TopSolidInfill]
    let entities = vec![
        make_entity(5, ExtrusionRole::SparseInfill),
        make_entity(1, ExtrusionRole::OuterWall),
        make_entity(3, ExtrusionRole::Ironing),
        make_entity(2, ExtrusionRole::InnerWall),
        make_entity(4, ExtrusionRole::TopSolidInfill),
    ];

    // Populate travel_moves with anchors that mix forward and backward references
    // relative to the pre-sort entity order:
    //   TravelMove[0]: entity_id=1 (OuterWall) — forward ref (id=1 is after id=5 in pre-sort? No,
    //                  id=5 is first; id=1 is second → backward from id=3/id=4 perspective)
    //   TravelMove[1]: entity_id=4 (TopSolidInfill) — forward ref from entities earlier in pre-sort
    //   TravelMove[2]: entity_id=2 (InnerWall) — backward ref (appears at pre-sort index 3,
    //                  so it is a backward ref from id=3 and forward from id=5)
    // Using entity_ids that exist in the layer; mixed so both orphan directions are caught.
    let travel_moves = vec![
        // exhaustive: anchor test pins every travel-move transport field
        TravelMove {
            entity_id: 1,
            x: Some(100.0),
            y: None,
            z: None,
            f: None,
        },
        // exhaustive: anchor test pins every travel-move transport field
        TravelMove {
            entity_id: 4,
            x: None,
            y: Some(200.0),
            z: None,
            f: None,
        },
        // exhaustive: anchor test pins every travel-move transport field
        TravelMove {
            entity_id: 2,
            x: Some(50.0),
            y: Some(75.0),
            z: None,
            f: None,
        },
    ];

    // Capture pre-sort anchor mapping: (travel_move_index, anchor_entity_id)
    // This lets us assert post-sort that no travel move was re-aimed.
    let pre_sort_anchors: Vec<(usize, u64)> = travel_moves
        .iter()
        .enumerate()
        .map(|(i, tm)| (i, tm.entity_id))
        .collect();

    let mut layer = make_layer(0, 0.2, entities);
    layer.travel_moves = travel_moves;
    let mut layers = vec![layer];

    let mut builder = FinalizationOutputBuilder::new();
    builder
        .sort_layer_by(0, SortKey::ByPriorityAndEntityId)
        .expect("sort_layer_by should succeed");

    builder
        .apply_to(&mut layers)
        .expect("apply_to should succeed");

    let layer = &layers[0];

    // Verify ascending sort: each successive key must be >= previous
    for window in layer.ordered_entities.windows(2) {
        let key_a = (window[0].path.role.default_priority(), window[0].entity_id);
        let key_b = (window[1].path.role.default_priority(), window[1].entity_id);
        assert!(
            key_a <= key_b,
            "expected sorted order but found {:?} > {:?}",
            key_a,
            key_b
        );
    }

    // Regression check (Packet 39 anchor invariant): every TravelMove.entity_id must
    // still resolve to an entity present in ordered_entities after the sort.
    let present_ids: std::collections::HashSet<u64> =
        layer.ordered_entities.iter().map(|e| e.entity_id).collect();
    for tm in &layer.travel_moves {
        assert!(
            present_ids.contains(&tm.entity_id),
            "travel_move references entity_id={} which is no longer present after sort",
            tm.entity_id
        );
    }

    // Re-aim regression check: verify each travel_move still points to the same
    // anchor entity_id it had before the sort (no travel was re-pointed).
    assert_eq!(
        layer.travel_moves.len(),
        pre_sort_anchors.len(),
        "travel_moves count must not change after sort"
    );
    for (i, expected_anchor) in &pre_sort_anchors {
        let actual_anchor = layer.travel_moves[*i].entity_id;
        assert_eq!(
            actual_anchor, *expected_anchor,
            "travel_moves[{}] was re-aimed: expected entity_id={} but got {}",
            i, expected_anchor, actual_anchor
        );
    }
}

// =============================================================================
// AC-1 (packet 11, step 8): insert_synthetic_layer_after_inserts_at_position
// =============================================================================

/// With 3 layers, after insert_synthetic_layer_after(0, SyntheticLayerData { z, paths })
/// and apply_to, the vec becomes [layers[0], synth, layers[1], layers[2]] and every
/// row from the insert position on is renumbered up by one (BUG-08): the four
/// `global_layer_index` values are [0, 1, 2, 3] — strictly increasing and pairwise
/// distinct — and each entity's `region_key.global_layer_index` carries its own
/// row's index. The pre-insert prefix (layers[0]) is not rewritten.
/// The synth layer's entity_id namespace does not collide with neighbors.
#[test]
fn insert_synthetic_layer_after_inserts_at_position() {
    let mut layers = make_layers(3);
    // Give layers[0] an entity with id=1, layers[1] id=2, layers[2] id=3, each
    // entity's region_key carrying its own row's global_layer_index.
    for (i, entity_id) in [1u64, 2, 3].into_iter().enumerate() {
        layers[i].ordered_entities.push(make_entity_on_layer(
            entity_id,
            ExtrusionRole::OuterWall,
            i as u32,
        ));
    }

    // Synth layer specifies z and one path; host stamps entity_ids.
    let synth_path = make_path(ExtrusionRole::Ironing);
    let synth = SyntheticLayerData {
        z: 0.15,
        paths: vec![synth_path],
    };

    let mut builder = FinalizationOutputBuilder::new();
    builder
        .insert_synthetic_layer_after(0, synth)
        .expect("insert_synthetic_layer_after should succeed");

    builder
        .apply_to(&mut layers)
        .expect("apply_to should succeed");

    assert_eq!(layers.len(), 4, "should have 4 layers after insertion");
    // The inserted synth layer sits at slot 1 with the specified z.
    assert!(
        (layers[1].z - 0.15).abs() < 1e-6,
        "synth layer z should be 0.15, got {}",
        layers[1].z
    );

    // BUG-08: the insert renumbers every subsequent row — [0, 1, 2, 3] in order,
    // strictly increasing and pairwise distinct (no duplicate at the seam).
    let indices: Vec<u32> = layers.iter().map(|l| l.global_layer_index).collect();
    assert_eq!(
        indices,
        vec![0, 1, 2, 3],
        "global_layer_index values must renumber to [0, 1, 2, 3], got {:?}",
        indices
    );
    assert!(
        indices.windows(2).all(|w| w[0] < w[1]),
        "indices must be strictly increasing, got {:?}",
        indices
    );
    let distinct: std::collections::HashSet<u32> = indices.iter().copied().collect();
    assert_eq!(
        distinct.len(),
        indices.len(),
        "indices must be pairwise distinct, got {:?}",
        indices
    );

    // The entities of the inserted row and of both shifted rows each carry their
    // own row's global_layer_index in entity.region_key.global_layer_index.
    for row in &layers[1..] {
        for entity in &row.ordered_entities {
            assert_eq!(
                entity.region_key.global_layer_index, row.global_layer_index,
                "entity {} region_key must carry its own row's index {}",
                entity.entity_id, row.global_layer_index
            );
        }
    }
    // The pre-insert prefix was not rewritten: layers[0] and its entity keep 0.
    assert_eq!(layers[0].global_layer_index, 0);
    assert_eq!(
        layers[0].ordered_entities[0].region_key.global_layer_index, 0,
        "the pre-insert prefix must not be renumbered"
    );

    // Verify entity_id namespaces don't collide between synth and its neighbors
    let synth_ids: std::collections::HashSet<u64> = layers[1]
        .ordered_entities
        .iter()
        .map(|e| e.entity_id)
        .collect();
    let neighbor0_ids: std::collections::HashSet<u64> = layers[0]
        .ordered_entities
        .iter()
        .map(|e| e.entity_id)
        .collect();
    let neighbor2_ids: std::collections::HashSet<u64> = layers[2]
        .ordered_entities
        .iter()
        .map(|e| e.entity_id)
        .collect();

    assert!(
        synth_ids.is_disjoint(&neighbor0_ids),
        "synth entity_ids must not collide with layers[0]"
    );
    assert!(
        synth_ids.is_disjoint(&neighbor2_ids),
        "synth entity_ids must not collide with layers[2]"
    );
}

/// AC-2 (packet 11, step 8): a merge op recorded after an insert addresses the
/// pre-insert layer it named. Three rows z = 0.1/0.2/0.3 (indices [0, 1, 2]);
/// record insert_synthetic_layer_after(0, …) and THEN insert_entity_at(2, …)
/// and modify_entity(1, entity 2, SetSpeedFactor(0.25)). After apply_to the
/// inserted entity is in the z == 0.3 row (original index 2, now index 3) — not
/// the z == 0.1 row — and the 0.25 factor landed on the entity that was in the
/// z == 0.2 row (now index 2).
#[test]
fn recorded_ops_address_pre_insert_layers_after_a_synthetic_insert() {
    let mut layers = vec![
        make_layer(
            0,
            0.1,
            vec![make_entity_on_layer(1, ExtrusionRole::OuterWall, 0)],
        ),
        make_layer(
            1,
            0.2,
            vec![make_entity_on_layer(2, ExtrusionRole::OuterWall, 1)],
        ),
        make_layer(
            2,
            0.3,
            vec![make_entity_on_layer(3, ExtrusionRole::OuterWall, 2)],
        ),
    ];

    let mut builder = FinalizationOutputBuilder::new();
    builder
        .insert_synthetic_layer_after(
            0,
            SyntheticLayerData {
                z: 0.15,
                paths: vec![make_path(ExtrusionRole::Ironing)],
            },
        )
        .expect("record synth insert");
    builder
        .insert_entity_at(
            2,
            0,
            make_path(ExtrusionRole::OuterWall),
            0,
            make_region_key(),
        )
        .expect("record insert_entity_at");
    builder
        .modify_entity(1, 2, EntityMutation::SetSpeedFactor(0.25))
        .expect("record modify_entity");

    builder
        .apply_to(&mut layers)
        .expect("apply_to should succeed: recorded ops address pre-insert layers");

    // The inserted entity is in the z == 0.3 row (original index 2, now index 3).
    let z03 = layers
        .iter()
        .find(|l| (l.z - 0.3).abs() < 1e-6)
        .expect("z == 0.3 row exists");
    assert_eq!(
        z03.global_layer_index, 3,
        "the original third row must be renumbered to index 3"
    );
    assert_eq!(
        z03.ordered_entities.len(),
        2,
        "insert_entity_at(2, …) must land on the pre-insert layer 2 (z == 0.3)"
    );
    // …and not in the z == 0.1 row.
    let z01 = layers
        .iter()
        .find(|l| (l.z - 0.1).abs() < 1e-6)
        .expect("z == 0.1 row exists");
    assert_eq!(
        z01.ordered_entities.len(),
        1,
        "the z == 0.1 row must not receive the inserted entity"
    );

    // The 0.25 factor landed on the entity that was in the z == 0.2 row (now index 2).
    let z02 = layers
        .iter()
        .find(|l| (l.z - 0.2).abs() < 1e-6)
        .expect("z == 0.2 row exists");
    assert_eq!(z02.global_layer_index, 2);
    assert_eq!(z02.ordered_entities.len(), 1);
    assert_eq!(z02.ordered_entities[0].entity_id, 2);
    assert!(
        (z02.ordered_entities[0].path.speed_factor - 0.25).abs() < 1e-6,
        "modify_entity(1, entity 2, …) must land on the pre-insert layer 1 (z == 0.2), got {}",
        z02.ordered_entities[0].path.speed_factor
    );
}

/// AC-2 (packet 11, step 8), two inserts composing: record
/// insert_synthetic_layer_after(0, A) then insert_synthetic_layer_after(1, B)
/// then modify_entity(2, entity 3, SetSpeedFactor(0.35)) on the same three-row
/// fixture. After apply_to the row order is [0.1, A, 0.2, B, 0.3] — B at slot 3,
/// directly after the original second row, so the second recorded insert landed
/// where the guest asked — the 0.35 factor is on the z == 0.3 row at slot 4, and
/// B's entity at slot 3 still carries its pre-insert path.speed_factor. The
/// count-form resolve (recorded + count of positions at or below it) returns 3
/// for the recorded 2 and would write the factor onto B; the chronological fold
/// returns 4.
#[test]
fn recorded_ops_compose_across_two_synthetic_inserts() {
    let mut layers = vec![
        make_layer(
            0,
            0.1,
            vec![make_entity_on_layer(1, ExtrusionRole::OuterWall, 0)],
        ),
        make_layer(
            1,
            0.2,
            vec![make_entity_on_layer(2, ExtrusionRole::OuterWall, 1)],
        ),
        make_layer(
            2,
            0.3,
            vec![make_entity_on_layer(3, ExtrusionRole::OuterWall, 2)],
        ),
    ];

    // Distinct z and a marker speed_factor on each synthetic path.
    let path_a = ExtrusionPath3D {
        speed_factor: 0.7,
        ..make_path(ExtrusionRole::Ironing)
    };
    let path_b = ExtrusionPath3D {
        speed_factor: 0.8,
        ..make_path(ExtrusionRole::Ironing)
    };

    let mut builder = FinalizationOutputBuilder::new();
    builder
        .insert_synthetic_layer_after(
            0,
            SyntheticLayerData {
                z: 0.15,
                paths: vec![path_a],
            },
        )
        .expect("record insert A");
    builder
        .insert_synthetic_layer_after(
            1,
            SyntheticLayerData {
                z: 0.25,
                paths: vec![path_b],
            },
        )
        .expect("record insert B");
    builder
        .modify_entity(2, 3, EntityMutation::SetSpeedFactor(0.35))
        .expect("record modify_entity");

    builder
        .apply_to(&mut layers)
        .expect("apply_to should succeed: two inserts compose chronologically");

    // Row order by z: [0.1, A(0.15), 0.2, B(0.25), 0.3] — B at slot 3, directly
    // after the original second row.
    let zs: Vec<f32> = layers.iter().map(|l| l.z).collect();
    assert_eq!(
        zs,
        vec![0.1f32, 0.15, 0.2, 0.25, 0.3],
        "row order must be [0.1, A, 0.2, B, 0.3], got {:?}",
        zs
    );
    assert!((layers[3].z - 0.25).abs() < 1e-6, "B sits at slot 3");
    assert_eq!(layers[3].global_layer_index, 3);

    // The 0.35 factor is on the z == 0.3 row at slot 4 (index 4).
    assert!((layers[4].z - 0.3).abs() < 1e-6);
    assert_eq!(layers[4].global_layer_index, 4);
    assert_eq!(layers[4].ordered_entities[0].entity_id, 3);
    assert!(
        (layers[4].ordered_entities[0].path.speed_factor - 0.35).abs() < 1e-6,
        "modify_entity(2, entity 3, …) must land on the original third row (z == 0.3), got {}",
        layers[4].ordered_entities[0].path.speed_factor
    );

    // B's entity at slot 3 still carries its pre-insert path.speed_factor (0.8),
    // not the 0.35 the count-form resolve would have written onto it.
    assert_eq!(layers[3].ordered_entities.len(), 1);
    assert!(
        (layers[3].ordered_entities[0].path.speed_factor - 0.8).abs() < 1e-6,
        "B's entity must keep its pre-insert speed_factor 0.8, got {}",
        layers[3].ordered_entities[0].path.speed_factor
    );
}

/// AC-3 (packet 11, step 8): a synthetic insert preserves intentional index
/// sharing between rows. Four rows modelling the synthesize_anchored_rows shape
/// — indices [0, 1, 2, 2], the third row being a solo off-grid row that adopted
/// the fourth row's index (ADR-0059) — become [0, 1, 2, 3, 3] after
/// insert_synthetic_layer_after(1, …): the pair that shared an index still
/// shares one, the rows that differed still differ, the inserted row's index is
/// 2, and rows[0] is still 0. Renumbering to dense positions would break
/// ADR-0059 by giving the anchored pair distinct indices.
#[test]
fn synthetic_insert_preserves_intentional_anchored_index_sharing() {
    let mut layers = vec![
        make_layer(0, 0.1, vec![]),
        make_layer(1, 0.2, vec![]),
        // Solo off-grid row that adopted the fourth row's index (ADR-0059).
        make_layer(2, 0.3, vec![]),
        make_layer(2, 0.4, vec![]),
    ];

    let mut builder = FinalizationOutputBuilder::new();
    builder
        .insert_synthetic_layer_after(
            1,
            SyntheticLayerData {
                z: 0.25,
                paths: vec![make_path(ExtrusionRole::Ironing)],
            },
        )
        .expect("record synth insert");

    builder
        .apply_to(&mut layers)
        .expect("apply_to should succeed");

    let indices: Vec<u32> = layers.iter().map(|l| l.global_layer_index).collect();
    assert_eq!(
        indices,
        vec![0, 1, 2, 3, 3],
        "the anchored pair must keep sharing one index after the shift, got {:?}",
        indices
    );
    // The pair that shared an index still shares one…
    assert_eq!(layers[3].global_layer_index, layers[4].global_layer_index);
    // …the rows that differed still differ…
    assert_ne!(layers[0].global_layer_index, layers[1].global_layer_index);
    assert_ne!(layers[1].global_layer_index, layers[2].global_layer_index);
    assert_ne!(layers[2].global_layer_index, layers[3].global_layer_index);
    // …the inserted row's index is 2…
    assert!(
        (layers[2].z - 0.25).abs() < 1e-6,
        "the inserted row sits at slot 2"
    );
    assert_eq!(layers[2].global_layer_index, 2);
    // …and rows[0] is still 0.
    assert_eq!(layers[0].global_layer_index, 0);
}

#[test]
fn shared_pair_insert_collision_is_rejected_before_mutation() {
    use slicer_sdk::traits::FinalizationApplyError;

    let original = vec![
        make_layer(
            0,
            0.1,
            vec![make_entity_on_layer(1, ExtrusionRole::OuterWall, 0)],
        ),
        make_layer(
            1,
            0.2,
            vec![make_entity_on_layer(2, ExtrusionRole::OuterWall, 1)],
        ),
        make_layer(
            1,
            0.3,
            vec![make_entity_on_layer(3, ExtrusionRole::OuterWall, 1)],
        ),
    ];
    let mut layers = original.clone();
    let mut builder = FinalizationOutputBuilder::new();
    builder
        .insert_synthetic_layer_after(
            1,
            SyntheticLayerData {
                z: 0.25,
                paths: vec![make_path(ExtrusionRole::Ironing)],
            },
        )
        .expect("record synth insert");

    let error = builder
        .apply_to(&mut layers)
        .expect_err("an insert-boundary shared pair must reject");
    assert_eq!(
        error,
        FinalizationApplyError::SharedPairCollision {
            global_layer_index: 1,
        }
    );
    assert_eq!(layers, original, "rejection must not shift or insert a row");
}

// =============================================================================
// AC-8: legacy_push_preserves_prepend (Skirt sorts first due to priority 0)
// =============================================================================

/// Given a layer with two OuterWall entities (perimeters), when the legacy
/// push_entity_to_layer is called with a Skirt path and apply_to runs,
/// the skirt entity appears at index 0 of ordered_entities (Skirt priority==0,
/// lowest priority value, stable-sorts to front).
#[test]
fn legacy_push_preserves_prepend() {
    let entities = vec![
        make_entity(1, ExtrusionRole::OuterWall),
        make_entity(2, ExtrusionRole::OuterWall),
    ];
    let mut layers = vec![make_layer(0, 0.2, entities)];

    let mut builder = FinalizationOutputBuilder::new();
    // Legacy alias — push_entity_to_layer(layer, path, region) wraps priority=0
    builder
        .push_entity_to_layer(0, make_path(ExtrusionRole::Skirt), 0, make_region_key())
        .expect("push_entity_to_layer (legacy) should succeed");

    builder
        .apply_to(&mut layers)
        .expect("apply_to should succeed");

    assert_eq!(layers[0].ordered_entities.len(), 3);
    assert_eq!(
        layers[0].ordered_entities[0].role,
        ExtrusionRole::Skirt,
        "Skirt (priority 0) should sort to index 0"
    );
}

// =============================================================================
// NEG-1: modify_entity_unknown_id_errors
// =============================================================================

/// Given layer entities with ids {1, 2}, when modify_entity(layer=0, entity_id=99, ...)
/// is recorded and apply_to runs, the result is Err whose message contains both
/// the literal substrings "entity_id" and "99". No entity is mutated.
#[test]
fn modify_entity_unknown_id_errors() {
    let entities = vec![
        make_entity(1, ExtrusionRole::OuterWall),
        make_entity(2, ExtrusionRole::InnerWall),
    ];
    let original_speed_factors: Vec<f32> = entities.iter().map(|e| e.path.speed_factor).collect();
    let mut layers = vec![make_layer(0, 0.2, entities)];

    let mut builder = FinalizationOutputBuilder::new();
    builder
        .modify_entity(0, 99, EntityMutation::SetSpeedFactor(0.1))
        .expect("recording modify_entity should succeed (error deferred to apply_to)");

    let result = builder.apply_to(&mut layers);
    assert!(
        result.is_err(),
        "apply_to should return Err for unknown entity_id"
    );
    let msg = result.unwrap_err().to_string();
    assert!(
        msg.contains("entity_id"),
        "error message should contain 'entity_id', got: {:?}",
        msg
    );
    assert!(
        msg.contains("99"),
        "error message should contain '99', got: {:?}",
        msg
    );

    // No entity should have been mutated
    for (entity, original_sf) in layers[0]
        .ordered_entities
        .iter()
        .zip(original_speed_factors.iter())
    {
        assert!(
            (entity.path.speed_factor - original_sf).abs() < 1e-6,
            "entity_id={} should be unchanged",
            entity.entity_id
        );
    }
}

// =============================================================================
// NEG-2: insert_synthetic_layer_out_of_bounds_errors
// =============================================================================

/// With 3 layers, when insert_synthetic_layer_after(99, synth) is recorded and
/// apply_to runs, the result is Err with message containing "synthetic" and "99".
/// The original Vec<LayerCollectionIR> length is unchanged.
#[test]
fn insert_synthetic_layer_out_of_bounds_errors() {
    let mut layers = make_layers(3);
    let synth = SyntheticLayerData {
        z: 0.15,
        paths: vec![],
    };

    let mut builder = FinalizationOutputBuilder::new();
    builder.insert_synthetic_layer_after(99, synth).expect(
        "recording insert_synthetic_layer_after should succeed (error deferred to apply_to)",
    );

    let result = builder.apply_to(&mut layers);
    assert!(
        result.is_err(),
        "apply_to should return Err for out-of-bounds index"
    );
    let msg = result.unwrap_err().to_string();
    assert!(
        msg.contains("synthetic"),
        "error message should contain 'synthetic', got: {:?}",
        msg
    );
    assert!(
        msg.contains("99"),
        "error message should contain '99', got: {:?}",
        msg
    );

    // Original vec length must be unchanged
    assert_eq!(
        layers.len(),
        3,
        "layer count should remain 3 after failed insert"
    );
    // The shift cannot run before the bounds check: no row is renumbered.
    let indices: Vec<u32> = layers.iter().map(|l| l.global_layer_index).collect();
    assert_eq!(
        indices,
        vec![0, 1, 2],
        "a rejected insert must not renumber any row, got {:?}",
        indices
    );

    // The same check AFTER a successful insert, with a fresh fixture and
    // builder. The vec has grown to 4 rows, so a bound tested against the
    // recorded idx alone (3 >= 4 is false) would let the resolved position 4
    // reach layers.insert out of bounds; the bound must test the resolved
    // position and return Err instead of panicking.
    let mut layers = make_layers(3);
    let mut builder = FinalizationOutputBuilder::new();
    builder
        .insert_synthetic_layer_after(
            0,
            SyntheticLayerData {
                z: 0.15,
                paths: vec![],
            },
        )
        .expect("record first insert");
    builder
        .insert_synthetic_layer_after(
            3,
            SyntheticLayerData {
                z: 0.35,
                paths: vec![],
            },
        )
        .expect("record second insert");

    let result = builder.apply_to(&mut layers);
    assert!(
        result.is_err(),
        "the second insert must be rejected against the resolved position, not the recorded idx"
    );
    let msg = result.unwrap_err().to_string();
    assert!(
        msg.contains("synthetic") && msg.contains('3'),
        "error message should still name the recorded idx, got: {:?}",
        msg
    );
    // On that Err the vec is the post-first-insert state: the first insert's
    // shift stands and the rejected second insert moved nothing.
    assert_eq!(
        layers.len(),
        4,
        "the first insert stands and the rejected second insert moved nothing"
    );
    let indices: Vec<u32> = layers.iter().map(|l| l.global_layer_index).collect();
    assert_eq!(
        indices,
        vec![0, 1, 2, 3],
        "on Err the vec must hold the post-first-insert rows [0, 1, 2, 3], got {:?}",
        indices
    );
}

// =============================================================================
// NEG-3: ties_preserve_insertion_order (stable-sort tiebreaker)
// =============================================================================

/// Given a layer with two distinct Ironing entities pushed by separate
/// push_entity_with_priority(..., priority) calls at the same priority,
/// the relative order of those two entities post-merge is the producer-call order
/// (stable-sort guarantee).
#[test]
fn ties_preserve_insertion_order() {
    // Start with an empty layer (no pre-existing entities)
    let mut layers = vec![make_layer(0, 0.2, vec![])];

    let ironing_priority = ExtrusionRole::Ironing.default_priority();

    let mut builder = FinalizationOutputBuilder::new();

    // Push "ironing A" first, then "ironing B" — both at same priority
    let path_a = ExtrusionPath3D {
        points: vec![],
        speed_factor: 0.8, // marker to distinguish A
        ..extrusion_path3d_base(ExtrusionRole::Ironing)
    };
    let path_b = ExtrusionPath3D {
        points: vec![],
        speed_factor: 0.6, // marker to distinguish B
        ..extrusion_path3d_base(ExtrusionRole::Ironing)
    };

    builder
        .push_entity_with_priority(0, path_a, 0, make_region_key(), ironing_priority)
        .expect("push A should succeed");
    builder
        .push_entity_with_priority(0, path_b, 0, make_region_key(), ironing_priority)
        .expect("push B should succeed");

    builder
        .apply_to(&mut layers)
        .expect("apply_to should succeed");

    assert_eq!(
        layers[0].ordered_entities.len(),
        2,
        "should have 2 ironing entities"
    );

    // A was pushed first → must appear before B (stable-sort preserves insertion order on ties)
    let sf0 = layers[0].ordered_entities[0].path.speed_factor;
    let sf1 = layers[0].ordered_entities[1].path.speed_factor;
    assert!(
        (sf0 - 0.8).abs() < 1e-6,
        "first entity should be ironing A (speed_factor=0.8), got {}",
        sf0
    );
    assert!(
        (sf1 - 0.6).abs() < 1e-6,
        "second entity should be ironing B (speed_factor=0.6), got {}",
        sf1
    );
}

// =============================================================================
// NEW AC-1: modify_entity_set_speed_factor_applies
// =============================================================================

/// Explicit fixture test for EntityMutation::SetSpeedFactor (AC-1 per packet.spec.md).
/// Three entities (ids 1, 2, 3); entity 2 starts at speed_factor==1.0.
/// After SetSpeedFactor(0.5) on entity 2, entity 2 has speed_factor==0.5 and
/// entities 1 and 3 are byte-unchanged (speed_factor still 1.0).
#[test]
fn modify_entity_set_speed_factor_applies() {
    let entities = vec![
        make_entity(1, ExtrusionRole::OuterWall),
        make_entity(2, ExtrusionRole::InnerWall),
        make_entity(3, ExtrusionRole::SparseInfill),
    ];
    let mut layers = vec![make_layer(0, 0.2, entities)];

    let mut builder = FinalizationOutputBuilder::new();
    builder
        .modify_entity(0, 2, EntityMutation::SetSpeedFactor(0.5))
        .expect("modify_entity should succeed");

    builder
        .apply_to(&mut layers)
        .expect("apply_to should succeed");

    for entity in &layers[0].ordered_entities {
        if entity.entity_id == 2 {
            assert!(
                (entity.path.speed_factor - 0.5).abs() < 1e-6,
                "entity_id=2 should have speed_factor 0.5, got {}",
                entity.path.speed_factor
            );
        } else {
            assert!(
                (entity.path.speed_factor - 1.0).abs() < 1e-6,
                "entity_id={} should have speed_factor 1.0 (unchanged), got {}",
                entity.entity_id,
                entity.path.speed_factor
            );
        }
    }

    // Packet 189: a whole-entity SetSpeedFactor must NOT create a per-point
    // carrier row. `speed_profiles` stays empty for the pre-packet behaviour.
    assert!(
        layers[0].speed_profiles.is_empty(),
        "SetSpeedFactor must not write any EntitySpeedProfile row, got {}",
        layers[0].speed_profiles.len()
    );
}

// =============================================================================
// NEW AC-2: modify_entity_set_flow_factor_applies
// =============================================================================

/// Explicit fixture test for EntityMutation::SetFlowFactor (AC-2 per packet.spec.md).
/// Three entities (ids 1, 2, 3); entity 2 has two Point3WithWidth points each with
/// flow_factor==1.0.  After SetFlowFactor(0.7) on entity 2, EVERY points[i].flow_factor
/// for entity 2 is 0.7.  Entities 1 and 3 per-point flow_factors are unchanged.
#[test]
fn modify_entity_set_flow_factor_applies() {
    let entity1 = PrintEntity {
        entity_id: 1,
        path: make_path_with_flow(ExtrusionRole::OuterWall, 1.0),
        region_key: make_region_key(),
        ..print_entity_base(ExtrusionRole::OuterWall)
    };
    let entity2 = PrintEntity {
        entity_id: 2,
        path: make_path_with_flow(ExtrusionRole::InnerWall, 1.0),
        region_key: make_region_key(),
        topo_order: 1,
        ..print_entity_base(ExtrusionRole::InnerWall)
    };
    let entity3 = PrintEntity {
        entity_id: 3,
        path: make_path_with_flow(ExtrusionRole::SparseInfill, 1.0),
        region_key: make_region_key(),
        topo_order: 2,
        ..print_entity_base(ExtrusionRole::SparseInfill)
    };

    let mut layers = vec![make_layer(0, 0.2, vec![entity1, entity2, entity3])];

    let mut builder = FinalizationOutputBuilder::new();
    builder
        .modify_entity(0, 2, EntityMutation::SetFlowFactor(0.7))
        .expect("modify_entity should succeed");

    builder
        .apply_to(&mut layers)
        .expect("apply_to should succeed");

    for entity in &layers[0].ordered_entities {
        if entity.entity_id == 2 {
            assert!(
                !entity.path.points.is_empty(),
                "entity_id=2 should have points"
            );
            for (i, pt) in entity.path.points.iter().enumerate() {
                assert!(
                    (pt.flow_factor - 0.7).abs() < 1e-6,
                    "entity_id=2 points[{}].flow_factor should be 0.7, got {}",
                    i,
                    pt.flow_factor
                );
            }
        } else {
            for (i, pt) in entity.path.points.iter().enumerate() {
                assert!(
                    (pt.flow_factor - 1.0).abs() < 1e-6,
                    "entity_id={} points[{}].flow_factor should be 1.0 (unchanged), got {}",
                    entity.entity_id,
                    i,
                    pt.flow_factor
                );
            }
        }
    }
}

// =============================================================================
// NEW NEG-4: closure_api_is_fully_removed
// =============================================================================

/// Grep regression: the closure-typed generic bounds for
/// `FnOnce(&mut PrintEntity)` and `Fn(&PrintEntity)` are gone from the
/// FinalizationOutputBuilder impl block in traits.rs; this grep pins their
/// absence.
// test-quality: migration guard — pins absence of the closure-typed FinalizationOutputBuilder bounds (F: FnOnce(&mut PrintEntity), F: Fn(&PrintEntity)) in crates/slicer-sdk/src/traits.rs until a compile-fail harness exists (docs/22 §2.5 use (a))
#[test]
fn closure_api_is_fully_removed() {
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let traits_path = format!("{}/src/traits.rs", manifest_dir);
    let source = std::fs::read_to_string(&traits_path)
        .unwrap_or_else(|e| panic!("could not read {}: {}", traits_path, e));

    assert!(
        !source.contains("F: FnOnce(&mut PrintEntity)"),
        "closure bound 'F: FnOnce(&mut PrintEntity)' must be removed from traits.rs"
    );
    assert!(
        !source.contains("F: Fn(&PrintEntity)"),
        "closure bound 'F: Fn(&PrintEntity)' must be removed from traits.rs"
    );
}

// =============================================================================
// Packet 189 AC: modify_entity_set_point_speed_factors_applies
// =============================================================================

/// Build an `ExtrusionPath3D` with exactly `n` points along +X.
fn make_path_with_n_points(role: ExtrusionRole, n: usize) -> ExtrusionPath3D {
    ExtrusionPath3D {
        points: (0..n)
            .map(|i| slicer_ir::Point3WithWidth {
                x: i as f32,
                y: 0.0,
                z: 0.2,
                width: 0.4,
                flow_factor: 1.0,
                ..Default::default()
            })
            .collect(),
        ..extrusion_path3d_base(role)
    }
}

/// Build a `PrintEntity` whose path has exactly `n` points.
fn make_entity_with_n_points(entity_id: u64, role: ExtrusionRole, n: usize) -> PrintEntity {
    PrintEntity {
        entity_id,
        path: make_path_with_n_points(role.clone(), n),
        region_key: make_region_key(),
        ..print_entity_base(role)
    }
}

/// `EntityMutation::SetPointSpeedFactors` on a 4-point entity writes exactly one
/// `EntitySpeedProfile` row (entity_id == 2, factors == the supplied vector) into
/// `layers[0].speed_profiles`, leaves the untouched entity without a row, and does
/// NOT overwrite any entity's whole-entity `path.speed_factor`.
#[test]
fn modify_entity_set_point_speed_factors_applies() {
    let entities = vec![
        make_entity_with_n_points(1, ExtrusionRole::OuterWall, 4),
        make_entity_with_n_points(2, ExtrusionRole::InnerWall, 4),
    ];
    let mut layers = vec![make_layer(0, 0.2, entities)];

    let mut builder = FinalizationOutputBuilder::new();
    builder
        .modify_entity(
            0,
            2,
            EntityMutation::SetPointSpeedFactors(vec![0.5, 0.6, 0.7, 0.8]),
        )
        .expect("modify_entity should succeed");

    builder
        .apply_to(&mut layers)
        .expect("apply_to should succeed");

    assert_eq!(
        layers[0].speed_profiles.len(),
        1,
        "exactly one EntitySpeedProfile row should be written, got {}",
        layers[0].speed_profiles.len()
    );
    let profile: &slicer_ir::EntitySpeedProfile = &layers[0].speed_profiles[0];
    assert_eq!(
        profile.entity_id, 2,
        "the profile row must belong to entity_id 2"
    );
    assert_eq!(
        profile.factors,
        vec![0.5f32, 0.6, 0.7, 0.8],
        "profile factors must match the mutation payload verbatim"
    );

    // The untouched entity contributes no row.
    assert!(
        !layers[0].speed_profiles.iter().any(|p| p.entity_id == 1),
        "entity_id=1 was not mutated and must not have a profile row"
    );

    // Whole-entity scalars are untouched by the per-point carrier.
    for entity in &layers[0].ordered_entities {
        assert!(
            (entity.path.speed_factor - 1.0).abs() < 1e-6,
            "entity_id={} path.speed_factor must stay 1.0, got {}",
            entity.entity_id,
            entity.path.speed_factor
        );
    }
}

#[test]
fn set_path_points_then_point_speed_factors_applies_in_order() {
    let original_point_count = 3;
    let entities = vec![make_entity_with_n_points(
        2,
        ExtrusionRole::SparseInfill,
        original_point_count,
    )];
    let mut layers = vec![make_layer(0, 0.2, entities)];
    let new_points = make_path_with_n_points(ExtrusionRole::SparseInfill, 5).points;
    let new_factors = vec![0.5_f32, 0.6, 0.7, 0.8, 0.9];

    assert!(new_points.len() > original_point_count);
    assert_eq!(new_points.len(), new_factors.len());

    let mut builder = FinalizationOutputBuilder::new();
    builder
        .modify_entity(0, 2, EntityMutation::SetPathPoints(new_points.clone()))
        .expect("recording SetPathPoints should succeed");
    builder
        .modify_entity(
            0,
            2,
            EntityMutation::SetPointSpeedFactors(new_factors.clone()),
        )
        .expect("recording SetPointSpeedFactors should succeed");

    builder
        .apply_to(&mut layers)
        .expect("path points must be applied before point speed factors");

    let entity = &layers[0].ordered_entities[0];
    assert_eq!(entity.path.points, new_points);
    let profile = layers[0]
        .speed_profiles
        .iter()
        .find(|profile| profile.entity_id == 2)
        .expect("expected a speed profile for entity_id 2");
    assert_eq!(profile.factors, new_factors);
    assert_eq!(profile.factors.len(), entity.path.points.len());
}

#[test]
fn set_path_points_rejects_empty_or_unclosed_loop() {
    let make_point = |x: f32, y: f32| slicer_ir::Point3WithWidth {
        x,
        y,
        z: 0.2,
        width: 0.4,
        flow_factor: 1.0,
        ..Default::default()
    };
    let original_points = vec![
        make_point(0.0, 0.0),
        make_point(1.0, 0.0),
        make_point(1.0, 1.0),
        make_point(0.0, 0.0),
    ];

    assert!(ExtrusionRole::OuterWall.is_loop());

    let mut empty_layers = {
        let mut entity = make_entity_with_n_points(1, ExtrusionRole::OuterWall, 4);
        entity.path.points = original_points.clone();
        assert!(entity.path.is_closed());
        vec![make_layer(0, 0.2, vec![entity])]
    };
    let mut empty_builder = FinalizationOutputBuilder::new();
    empty_builder
        .modify_entity(0, 1, EntityMutation::SetPathPoints(Vec::new()))
        .expect("recording empty SetPathPoints should succeed");
    let empty_result = empty_builder.apply_to(&mut empty_layers);
    assert!(empty_result.is_err());
    assert_eq!(
        empty_layers[0].ordered_entities[0].path.points,
        original_points
    );

    let mut unclosed_layers = {
        let mut entity = make_entity_with_n_points(1, ExtrusionRole::OuterWall, 4);
        entity.path.points = original_points.clone();
        vec![make_layer(0, 0.2, vec![entity])]
    };
    let unclosed_points = vec![
        make_point(0.0, 0.0),
        make_point(1.0, 0.0),
        make_point(1.0, 1.0),
    ];
    assert_ne!(
        (
            unclosed_points.first().unwrap().x,
            unclosed_points.first().unwrap().y
        ),
        (
            unclosed_points.last().unwrap().x,
            unclosed_points.last().unwrap().y
        )
    );
    let mut unclosed_builder = FinalizationOutputBuilder::new();
    unclosed_builder
        .modify_entity(0, 1, EntityMutation::SetPathPoints(unclosed_points))
        .expect("recording unclosed SetPathPoints should succeed");
    let unclosed_result = unclosed_builder.apply_to(&mut unclosed_layers);
    assert!(unclosed_result.is_err());
    assert_eq!(
        unclosed_layers[0].ordered_entities[0].path.points,
        original_points
    );
}

// =============================================================================
// Packet 189 NEG: modify_entity_set_point_speed_factors_length_mismatch_errors
// =============================================================================

/// A `SetPointSpeedFactors` payload whose length differs from the target entity's
/// point count makes `apply_to` return Err naming BOTH lengths, and writes no
/// partial profile row.
#[test]
fn modify_entity_set_point_speed_factors_length_mismatch_errors() {
    let entities = vec![
        make_entity_with_n_points(1, ExtrusionRole::OuterWall, 4),
        make_entity_with_n_points(2, ExtrusionRole::InnerWall, 4),
    ];
    let mut layers = vec![make_layer(0, 0.2, entities)];
    // Whole-entity factor atomicity pin: capture every path.speed_factor before
    // the rejected mutation so the assertion below can prove none changed.
    let speed_factors_before: Vec<f32> = layers[0]
        .ordered_entities
        .iter()
        .map(|e| e.path.speed_factor)
        .collect();

    let mut builder = FinalizationOutputBuilder::new();
    builder
        .modify_entity(0, 2, EntityMutation::SetPointSpeedFactors(vec![0.5, 0.6]))
        .expect("recording modify_entity should succeed (error deferred to apply_to)");

    let result = builder.apply_to(&mut layers);
    assert!(
        result.is_err(),
        "apply_to should return Err on a factors/points length mismatch"
    );
    let msg = result.unwrap_err().to_string();
    // The message must name both the supplied length (2) and the point count (4).
    // Match on standalone tokens so an unrelated "24" cannot satisfy the check.
    let has_token = |msg: &str, tok: char| {
        msg.char_indices().any(|(i, c)| {
            c == tok
                && !msg[..i].ends_with(|p: char| p.is_ascii_digit())
                && !msg[i + 1..].starts_with(|p: char| p.is_ascii_digit())
        })
    };
    assert!(
        has_token(&msg, '2'),
        "error message should name the supplied factor count 2, got: {:?}",
        msg
    );
    assert!(
        has_token(&msg, '4'),
        "error message should name the entity point count 4, got: {:?}",
        msg
    );

    assert!(
        layers[0].speed_profiles.is_empty(),
        "no partial EntitySpeedProfile row may be written on error, got {}",
        layers[0].speed_profiles.len()
    );

    // Whole-entity factor atomicity: the targeted entity (entity_id == 2 at
    // ordered_entities[1]) as well as ordered_entities[0] keep their
    // path.speed_factor — the rejection writes nothing anywhere.
    let speed_factors_after: Vec<f32> = layers[0]
        .ordered_entities
        .iter()
        .map(|e| e.path.speed_factor)
        .collect();
    assert_eq!(
        speed_factors_after, speed_factors_before,
        "a rejected SetPointSpeedFactors must not change any path.speed_factor"
    );
}

// =============================================================================
// Packet 189 / ADR-0052 Decision 1: the upsert guarantee
// =============================================================================

/// A second `SetPointSpeedFactors` for the SAME `entity_id` REPLACES the existing
/// `EntitySpeedProfile` row rather than appending a second one, and the later
/// submission wins. Packet 191 relies on this (geometry mutation followed by a
/// resized profile for the same entity).
#[test]
fn modify_entity_set_point_speed_factors_upsert_replaces_row() {
    let entities = vec![
        make_entity_with_n_points(1, ExtrusionRole::OuterWall, 4),
        make_entity_with_n_points(2, ExtrusionRole::InnerWall, 4),
    ];
    let mut layers = vec![make_layer(0, 0.2, entities)];

    let mut builder = FinalizationOutputBuilder::new();
    builder
        .modify_entity(
            0,
            2,
            EntityMutation::SetPointSpeedFactors(vec![0.5, 0.6, 0.7, 0.8]),
        )
        .expect("first modify_entity should succeed");
    builder
        .modify_entity(
            0,
            2,
            EntityMutation::SetPointSpeedFactors(vec![0.1, 0.2, 0.3, 0.4]),
        )
        .expect("second modify_entity should succeed");

    builder
        .apply_to(&mut layers)
        .expect("apply_to should succeed");

    assert_eq!(
        layers[0].speed_profiles.len(),
        1,
        "the second write must REPLACE the row, not append: got {} rows ({:?})",
        layers[0].speed_profiles.len(),
        layers[0].speed_profiles
    );
    let profile: &slicer_ir::EntitySpeedProfile = &layers[0].speed_profiles[0];
    assert_eq!(
        profile.entity_id, 2,
        "the surviving row must still belong to entity_id 2"
    );
    assert_eq!(
        profile.factors,
        vec![0.1f32, 0.2, 0.3, 0.4],
        "submission order wins: the SECOND payload must be the stored one, got {:?}",
        profile.factors
    );
}

// =============================================================================
// Packet 09 / AC-N8: apply_to reports typed failures atomically
// =============================================================================

/// AC-N8 (packet 09, step 14): `apply_to` returns `FinalizationApplyError`
/// variants carrying the fixture's fields, the batch stays atomic (the layer
/// vector is byte-identical to its pre-call state after either error), and
/// each variant's `Display` reproduces the message wording the pre-typing
/// tests assert.
///
/// RED (pre-fix): `FinalizationApplyError` does not exist — `apply_to`
/// returns `Result<(), String>` — so this test fails to compile until step 14
/// lands the typed error (add-then-fill, the same shape step 13's AC-10
/// used for `parse_canonical_region_id`).
#[test]
fn apply_to_reports_typed_failures_atomically() {
    use slicer_ir::{LayerAnnotation, LayerAnnotationKind};
    use slicer_sdk::traits::FinalizationApplyError;

    // -- PointCountMismatch: payload length differs from the point count --
    let mut entity = make_entity(7, ExtrusionRole::OuterWall);
    entity.path.points = (0..4)
        .map(|i| slicer_ir::Point3WithWidth {
            x: i as f32,
            y: 0.0,
            z: 0.2,
            width: 0.4,
            flow_factor: 1.0,
            ..Default::default()
        })
        .collect();
    let original = make_layer(0, 0.2, vec![entity]);
    let mut layers = vec![original.clone()];
    let mut builder = FinalizationOutputBuilder::new();
    builder
        .modify_entity(0, 7, EntityMutation::SetPointSpeedFactors(vec![0.5, 0.6]))
        .expect("record factors mutation");
    let error = builder
        .apply_to(&mut layers)
        .expect_err("factors/points mismatch must reject");
    assert_eq!(
        error,
        FinalizationApplyError::PointCountMismatch {
            layer: 0,
            entity_id: 7,
            expected: 4,
            actual: 2,
        },
        "all four fields carry the fixture's values"
    );
    assert_eq!(
        layers,
        vec![original.clone()],
        "the batch is atomic: no partial EntitySpeedProfile row may land"
    );
    assert_eq!(
        error.to_string(),
        "modify_entity: SetPointSpeedFactors length mismatch for entity_id 7 in layer 0: \
         got 2 factors but the entity has 4 points",
        "Display reproduces the pre-typing message wording"
    );

    // -- PositionOutOfBounds: insert beyond the layer's entity count --
    let original = make_layer(0, 0.2, vec![make_entity(1, ExtrusionRole::OuterWall)]);
    let mut layers = vec![original.clone()];
    let mut builder = FinalizationOutputBuilder::new();
    builder
        .insert_entity_at(
            0,
            99,
            make_path(ExtrusionRole::OuterWall),
            0,
            make_region_key(),
        )
        .expect("record insert");
    let error = builder
        .apply_to(&mut layers)
        .expect_err("out-of-bounds insert must reject");
    assert_eq!(
        error,
        FinalizationApplyError::PositionOutOfBounds {
            layer: 0,
            position: 99,
            entity_count: 1,
        }
    );
    assert_eq!(
        layers,
        vec![original.clone()],
        "the batch is atomic: the rejected insert leaves the layer untouched"
    );
    assert!(
        error.to_string().contains("position 99 out of bounds"),
        "Display keeps the substring finalization_builder_insert.rs asserts, got: {error}"
    );

    // -- LockedEntityBlockViolation: SortLayer reorders a shared order_lock block --
    let mut first = make_entity(2, ExtrusionRole::OuterWall);
    let mut second = make_entity(1, ExtrusionRole::OuterWall);
    first.path.order_lock = Some(8);
    second.path.order_lock = Some(8);
    let original = make_layer(
        0,
        0.2,
        vec![first, second, make_entity(3, ExtrusionRole::OuterWall)],
    );
    let mut layers = vec![original.clone()];
    let mut builder = FinalizationOutputBuilder::new();
    builder
        .sort_layer_by(0, SortKey::ByEntityId)
        .expect("record sort");
    let error = builder
        .apply_to(&mut layers)
        .expect_err("reordered locked block must reject");
    assert_eq!(
        error,
        FinalizationApplyError::LockedEntityBlockViolation { tag: 8 },
        "the u64 tag reaches the variant"
    );
    assert_eq!(
        layers,
        vec![original.clone()],
        "the SortLayer arm restores the pre-sort vec before returning"
    );
    assert_eq!(
        error.to_string(),
        "locked entity block 8 was split or reordered",
        "Display reproduces the helper's pre-typing message"
    );

    // -- AnnotationUnknownLayer: annotation recorded for an absent layer --
    let original = make_layer(0, 0.2, vec![]);
    let mut layers = vec![original.clone()];
    let mut builder = FinalizationOutputBuilder::new();
    builder
        .push_annotation(
            99,
            LayerAnnotation {
                after_entity_index: 0,
                kind: LayerAnnotationKind::Comment("hello".to_string()),
            },
        )
        .expect("record annotation");
    let error = builder
        .apply_to(&mut layers)
        .expect_err("unknown-layer annotation must reject");
    assert_eq!(
        error,
        FinalizationApplyError::AnnotationUnknownLayer { layer_index: 99 }
    );
    assert_eq!(
        layers,
        vec![original.clone()],
        "the batch is atomic: no annotation lands on any layer"
    );
    assert_eq!(
        error.to_string(),
        "annotation references unknown layer 99",
        "Display keeps the substring finalization_annotation_access_tdd.rs asserts"
    );

    // -- OrderLockRemap: an entity carrying order_lock == Some(0) --
    let mut entity = make_entity(1, ExtrusionRole::OuterWall);
    entity.path.order_lock = Some(0);
    let original = make_layer(0, 0.2, vec![entity]);
    let mut layers = vec![original.clone()];
    let error = FinalizationOutputBuilder::new()
        .apply_to(&mut layers)
        .expect_err("order-lock tag 0 must reject");
    assert!(
        matches!(error, FinalizationApplyError::OrderLockRemap(_)),
        "expected OrderLockRemap, got {error:?}"
    );
    assert_eq!(
        layers,
        vec![original.clone()],
        "the batch is atomic: the rejected remap leaves the entity untouched"
    );
    assert!(
        error.to_string().contains("order-lock tag 0 is invalid"),
        "Display carries the remap helper's message verbatim, got: {error}"
    );
}

// =============================================================================
// AC-16: gapped/shared predecessor-identity coverage for every recorded op
// =============================================================================

use slicer_sdk::traits::{ApplyOp, FinalizationApplyError};

fn ac16_synthetic(z: f32) -> SyntheticLayerData {
    SyntheticLayerData {
        z,
        paths: vec![make_path(ExtrusionRole::Ironing)],
    }
}

fn ac16_record_insert(builder: &mut FinalizationOutputBuilder, predecessor: u32, z: f32) {
    builder
        .insert_synthetic_layer_after(predecessor, ac16_synthetic(z))
        .expect("record synthetic insert");
}

fn ac16_builder_with_first_insert() -> FinalizationOutputBuilder {
    let mut builder = FinalizationOutputBuilder::new();
    ac16_record_insert(&mut builder, 0, 0.15);
    builder
}

fn ac16_apply_first_insert(layers: &mut Vec<LayerCollectionIR>) {
    ac16_builder_with_first_insert()
        .apply_to(layers)
        .expect("fixture first insert must succeed");
}

fn ac16_entity(entity_id: u64, layer_index: u32) -> PrintEntity {
    let mut entity = make_entity_with_n_points(entity_id, ExtrusionRole::OuterWall, 2);
    entity.region_key.global_layer_index = layer_index;
    entity
}

fn ac16_layer(global_layer_index: u32, z: f32, entity_ids: &[u64]) -> LayerCollectionIR {
    make_layer(
        global_layer_index,
        z,
        entity_ids
            .iter()
            .map(|entity_id| ac16_entity(*entity_id, global_layer_index))
            .collect(),
    )
}

fn ac16_gapped() -> Vec<LayerCollectionIR> {
    vec![
        ac16_layer(0, 0.1, &[1]),
        ac16_layer(5, 0.5, &[3, 2, 4]),
        ac16_layer(10, 1.0, &[5]),
    ]
}

fn ac16_shared() -> Vec<LayerCollectionIR> {
    vec![
        ac16_layer(0, 0.1, &[1]),
        ac16_layer(1, 0.2, &[3, 2, 4]),
        ac16_layer(2, 0.3, &[8]),
        ac16_layer(2, 0.4, &[9]),
    ]
}

// Fixture only: AC-1 independently pins this transform. These expected states
// isolate the rejected second op's atomicity from the already-proven first insert.
fn ac16_gapped_after_first_insert() -> Vec<LayerCollectionIR> {
    let mut layers = ac16_gapped();
    ac16_apply_first_insert(&mut layers);
    layers
}

fn ac16_ids(layer: &LayerCollectionIR) -> Vec<u64> {
    layer
        .ordered_entities
        .iter()
        .map(|entity| entity.entity_id)
        .collect()
}

fn ac16_row(layers: &[LayerCollectionIR], z: f32) -> &LayerCollectionIR {
    layers
        .iter()
        .find(|layer| (layer.z - z).abs() < 1e-6)
        .expect("fixture row with requested z")
}

fn ac16_comment(text: &str) -> slicer_ir::LayerAnnotation {
    slicer_ir::LayerAnnotation {
        after_entity_index: 0,
        kind: slicer_ir::LayerAnnotationKind::Comment(text.to_string()),
    }
}

#[test]
fn ac16_gapped_second_insert_uses_predecessor_identity() {
    let mut layers = ac16_gapped();
    let mut builder = ac16_builder_with_first_insert();
    ac16_record_insert(&mut builder, 5, 0.55);

    builder.apply_to(&mut layers).expect("gapped inserts");

    assert_eq!(
        layers
            .iter()
            .map(|layer| layer.global_layer_index)
            .collect::<Vec<_>>(),
        vec![0, 1, 6, 7, 12]
    );
    assert_eq!(ac16_row(&layers, 0.5).global_layer_index, 6);
    assert_eq!(ac16_row(&layers, 0.55).global_layer_index, 7);
    assert_eq!(ac16_row(&layers, 1.0).global_layer_index, 12);
}

#[test]
fn ac16_shared_second_insert_preserves_pair_and_uses_predecessor_identity() {
    let mut layers = ac16_shared();
    let mut builder = ac16_builder_with_first_insert();
    ac16_record_insert(&mut builder, 1, 0.25);

    builder
        .apply_to(&mut layers)
        .expect("shared-stream inserts");

    assert_eq!(
        layers
            .iter()
            .map(|layer| layer.global_layer_index)
            .collect::<Vec<_>>(),
        vec![0, 1, 2, 3, 4, 4]
    );
    assert_eq!(ac16_row(&layers, 0.2).global_layer_index, 2);
    assert_eq!(ac16_row(&layers, 0.25).global_layer_index, 3);
    assert_eq!(ac16_row(&layers, 0.3).global_layer_index, 4);
    assert_eq!(ac16_row(&layers, 0.4).global_layer_index, 4);
}

#[test]
fn ac16_gapped_modify_scalar_and_point_profile_target_original_rows() {
    let original_point_speed = ac16_gapped()[2].ordered_entities[0].path.speed_factor;
    let mut layers = ac16_gapped();
    let mut builder = ac16_builder_with_first_insert();
    builder
        .modify_entity(5, 2, EntityMutation::SetSpeedFactor(0.25))
        .expect("record scalar mutation");
    builder
        .modify_entity(10, 5, EntityMutation::SetPointSpeedFactors(vec![0.5, 0.6]))
        .expect("record point profile");

    builder.apply_to(&mut layers).expect("gapped mutations");

    let scalar_row = ac16_row(&layers, 0.5);
    assert_eq!(scalar_row.global_layer_index, 6);
    let scalar = scalar_row
        .ordered_entities
        .iter()
        .find(|entity| entity.entity_id == 2)
        .expect("scalar target entity");
    assert_eq!(scalar.path.speed_factor, 0.25);

    let point_row = ac16_row(&layers, 1.0);
    assert_eq!(point_row.global_layer_index, 11);
    assert_eq!(point_row.speed_profiles.len(), 1);
    assert_eq!(point_row.speed_profiles[0].entity_id, 5);
    assert_eq!(point_row.speed_profiles[0].factors, vec![0.5, 0.6]);
    assert_eq!(
        point_row.ordered_entities[0].path.speed_factor, original_point_speed,
        "point profiles must not overwrite the scalar factor"
    );
}

#[test]
fn ac16_shared_modify_scalar_and_point_profile_target_unique_recorded_row() {
    let mut layers = ac16_shared();
    let mut builder = ac16_builder_with_first_insert();
    builder
        .modify_entity(1, 2, EntityMutation::SetSpeedFactor(0.25))
        .expect("record scalar mutation");
    builder
        .modify_entity(1, 3, EntityMutation::SetPointSpeedFactors(vec![0.5, 0.6]))
        .expect("record point profile");

    builder
        .apply_to(&mut layers)
        .expect("shared-stream mutations");

    let target = ac16_row(&layers, 0.2);
    assert_eq!(target.global_layer_index, 2);
    assert_eq!(
        target
            .ordered_entities
            .iter()
            .find(|entity| entity.entity_id == 2)
            .expect("scalar target")
            .path
            .speed_factor,
        0.25
    );
    assert_eq!(target.speed_profiles.len(), 1);
    assert_eq!(target.speed_profiles[0].entity_id, 3);
    assert_eq!(target.speed_profiles[0].factors, vec![0.5, 0.6]);
    assert!(ac16_row(&layers, 0.3).speed_profiles.is_empty());
    assert!(ac16_row(&layers, 0.4).speed_profiles.is_empty());
}

#[test]
fn ac16_gapped_sort_targets_original_row() {
    let mut layers = ac16_gapped();
    let mut builder = ac16_builder_with_first_insert();
    builder
        .sort_layer_by(5, SortKey::ByEntityId)
        .expect("record sort");

    builder.apply_to(&mut layers).expect("gapped sort");

    let target = ac16_row(&layers, 0.5);
    assert_eq!(target.global_layer_index, 6);
    assert_eq!(ac16_ids(target), vec![2, 3, 4]);
    assert_eq!(ac16_ids(ac16_row(&layers, 1.0)), vec![5]);
}

#[test]
fn ac16_shared_sort_targets_unique_recorded_row() {
    let mut layers = ac16_shared();
    let mut builder = ac16_builder_with_first_insert();
    builder
        .sort_layer_by(1, SortKey::ByEntityId)
        .expect("record sort");

    builder.apply_to(&mut layers).expect("shared-stream sort");

    let target = ac16_row(&layers, 0.2);
    assert_eq!(target.global_layer_index, 2);
    assert_eq!(ac16_ids(target), vec![2, 3, 4]);
    assert_eq!(ac16_ids(ac16_row(&layers, 0.3)), vec![8]);
    assert_eq!(ac16_ids(ac16_row(&layers, 0.4)), vec![9]);
}

#[test]
fn ac16_gapped_insert_entity_at_targets_original_row() {
    let mut layers = ac16_gapped();
    let mut builder = ac16_builder_with_first_insert();
    builder
        .insert_entity_at(
            10,
            0,
            make_path(ExtrusionRole::InnerWall),
            7,
            make_region_key(),
        )
        .expect("record entity insert");

    builder.apply_to(&mut layers).expect("gapped entity insert");

    let target = ac16_row(&layers, 1.0);
    assert_eq!(target.global_layer_index, 11);
    assert_eq!(ac16_ids(target), vec![6, 5]);
    assert_eq!(target.ordered_entities[0].tool_index, 7);
    assert_eq!(target.ordered_entities[0].role, ExtrusionRole::InnerWall);
    assert_eq!(ac16_ids(ac16_row(&layers, 0.5)), vec![3, 2, 4]);
}

#[test]
fn ac16_shared_insert_entity_at_targets_unique_recorded_row() {
    let mut layers = ac16_shared();
    let mut builder = ac16_builder_with_first_insert();
    builder
        .insert_entity_at(
            1,
            0,
            make_path(ExtrusionRole::InnerWall),
            7,
            make_region_key(),
        )
        .expect("record entity insert");

    builder
        .apply_to(&mut layers)
        .expect("shared-stream entity insert");

    let target = ac16_row(&layers, 0.2);
    assert_eq!(target.global_layer_index, 2);
    assert_eq!(ac16_ids(target), vec![5, 3, 2, 4]);
    assert_eq!(target.ordered_entities[0].tool_index, 7);
    assert_eq!(ac16_ids(ac16_row(&layers, 0.3)), vec![8]);
    assert_eq!(ac16_ids(ac16_row(&layers, 0.4)), vec![9]);
}

/// Packet 11 (BUG-08): an entity inserted into a row shifted by a prior
/// synthetic insert carries the row's resolved `global_layer_index` in its
/// `region_key`, matching every pre-existing entity on that row.
#[test]
fn ac16_insert_entity_at_stamps_resolved_global_layer_index() {
    let mut layers = ac16_gapped();
    let mut builder = ac16_builder_with_first_insert();
    builder
        .insert_entity_at(
            10,
            0,
            make_path(ExtrusionRole::InnerWall),
            7,
            make_region_key(),
        )
        .expect("record entity insert");

    builder.apply_to(&mut layers).expect("gapped entity insert");

    let target = ac16_row(&layers, 1.0);
    assert_eq!(target.global_layer_index, 11);
    let inserted = &target.ordered_entities[0];
    assert_eq!(
        inserted.region_key.global_layer_index, 11,
        "inserted entity must carry its owning row's resolved global_layer_index"
    );
    for entity in &target.ordered_entities {
        assert_eq!(
            entity.region_key.global_layer_index, target.global_layer_index,
            "every entity on the row must agree with its row identity"
        );
    }
}

#[test]
fn ac16_gapped_set_entity_order_targets_original_row() {
    let mut layers = ac16_gapped();
    let mut builder = ac16_builder_with_first_insert();
    builder
        .set_entity_order(5, vec![(2, false), (0, false), (1, false)])
        .expect("record permutation");

    builder.apply_to(&mut layers).expect("gapped permutation");

    let target = ac16_row(&layers, 0.5);
    assert_eq!(target.global_layer_index, 6);
    assert_eq!(ac16_ids(target), vec![4, 3, 2]);
    assert_eq!(ac16_ids(ac16_row(&layers, 1.0)), vec![5]);
}

#[test]
fn ac16_shared_set_entity_order_targets_unique_recorded_row() {
    let mut layers = ac16_shared();
    let mut builder = ac16_builder_with_first_insert();
    builder
        .set_entity_order(1, vec![(2, false), (0, false), (1, false)])
        .expect("record permutation");

    builder
        .apply_to(&mut layers)
        .expect("shared-stream permutation");

    let target = ac16_row(&layers, 0.2);
    assert_eq!(target.global_layer_index, 2);
    assert_eq!(ac16_ids(target), vec![4, 3, 2]);
    assert_eq!(ac16_ids(ac16_row(&layers, 0.3)), vec![8]);
    assert_eq!(ac16_ids(ac16_row(&layers, 0.4)), vec![9]);
}

#[test]
fn ac16_gapped_annotations_target_original_row() {
    let mut layers = ac16_gapped();
    let mut builder = ac16_builder_with_first_insert();
    builder
        .push_annotation(10, ac16_comment("gapped"))
        .expect("record annotation");

    builder.apply_to(&mut layers).expect("gapped annotation");

    let target = ac16_row(&layers, 1.0);
    assert_eq!(target.global_layer_index, 11);
    assert_eq!(target.annotations, vec![ac16_comment("gapped")]);
    assert!(ac16_row(&layers, 0.1).annotations.is_empty());
    assert!(ac16_row(&layers, 0.15).annotations.is_empty());
    assert!(ac16_row(&layers, 0.5).annotations.is_empty());
}

#[test]
fn ac16_shared_annotations_target_unique_recorded_row() {
    let mut layers = ac16_shared();
    let mut builder = ac16_builder_with_first_insert();
    builder
        .push_annotation(1, ac16_comment("shared"))
        .expect("record annotation");

    builder
        .apply_to(&mut layers)
        .expect("shared-stream annotation");

    let target = ac16_row(&layers, 0.2);
    assert_eq!(target.global_layer_index, 2);
    assert_eq!(target.annotations, vec![ac16_comment("shared")]);
    assert!(ac16_row(&layers, 0.1).annotations.is_empty());
    assert!(ac16_row(&layers, 0.15).annotations.is_empty());
    assert!(ac16_row(&layers, 0.3).annotations.is_empty());
    assert!(ac16_row(&layers, 0.4).annotations.is_empty());
}

#[test]
fn ac16_gapped_position_style_insert_rejects_without_mutation() {
    let expected = ac16_gapped_after_first_insert();
    let mut layers = ac16_gapped();
    let mut builder = ac16_builder_with_first_insert();
    ac16_record_insert(&mut builder, 1, 0.55);

    let error = builder
        .apply_to(&mut layers)
        .expect_err("position-style insert must not alias a gapped row");

    assert_eq!(
        error,
        FinalizationApplyError::SyntheticLayerOutOfBounds {
            index: 1,
            layer_count: 4,
        }
    );
    assert_eq!(layers, expected);
}

#[test]
fn ac16_gapped_position_style_modify_rejects_without_mutation() {
    let expected = ac16_gapped_after_first_insert();
    let mut layers = ac16_gapped();
    let mut builder = ac16_builder_with_first_insert();
    builder
        .modify_entity(1, 2, EntityMutation::SetSpeedFactor(0.9))
        .expect("record scalar mutation");
    let error = builder
        .apply_to(&mut layers)
        .expect_err("position-style scalar mutation must reject");
    assert_eq!(
        error,
        FinalizationApplyError::EntityNotFound {
            layer: 2,
            entity_id: 2,
        }
    );
    assert_eq!(layers, expected);

    let mut layers = ac16_gapped();
    let mut builder = ac16_builder_with_first_insert();
    builder
        .modify_entity(1, 2, EntityMutation::SetPointSpeedFactors(vec![0.5, 0.6]))
        .expect("record point profile");
    let error = builder
        .apply_to(&mut layers)
        .expect_err("position-style point profile must reject");
    assert_eq!(
        error,
        FinalizationApplyError::EntityNotFound {
            layer: 2,
            entity_id: 2,
        }
    );
    assert_eq!(layers, expected);
}

#[test]
fn ac16_gapped_position_style_sort_is_documented_zero_mutation_noop() {
    let expected = ac16_gapped_after_first_insert();
    let mut layers = ac16_gapped();
    let mut builder = ac16_builder_with_first_insert();
    builder
        .sort_layer_by(1, SortKey::ByEntityId)
        .expect("record sort");

    builder
        .apply_to(&mut layers)
        .expect("SortLayer retains its pre-existing unknown-layer no-op");

    assert_eq!(layers, expected);
}

#[test]
fn ac16_gapped_position_style_insert_entity_rejects_without_mutation() {
    let expected = ac16_gapped_after_first_insert();
    let mut layers = ac16_gapped();
    let mut builder = ac16_builder_with_first_insert();
    builder
        .insert_entity_at(
            1,
            0,
            make_path(ExtrusionRole::InnerWall),
            0,
            make_region_key(),
        )
        .expect("record entity insert");

    let error = builder
        .apply_to(&mut layers)
        .expect_err("position-style entity insert must reject");

    assert_eq!(
        error,
        FinalizationApplyError::LayerNotFound {
            layer: 2,
            op: ApplyOp::InsertEntityAt,
        }
    );
    assert_eq!(layers, expected);
}

#[test]
fn ac16_gapped_position_style_set_order_rejects_without_mutation() {
    let expected = ac16_gapped_after_first_insert();
    let mut layers = ac16_gapped();
    let mut builder = ac16_builder_with_first_insert();
    builder
        .set_entity_order(1, vec![(0, false)])
        .expect("record permutation");

    let error = builder
        .apply_to(&mut layers)
        .expect_err("position-style permutation must reject");

    assert_eq!(
        error,
        FinalizationApplyError::LayerNotFound {
            layer: 2,
            op: ApplyOp::SetEntityOrder,
        }
    );
    assert_eq!(layers, expected);
}

#[test]
fn ac16_gapped_position_style_annotation_rejects_without_mutation() {
    let expected = ac16_gapped_after_first_insert();
    let mut layers = ac16_gapped();
    let mut builder = ac16_builder_with_first_insert();
    builder
        .push_annotation(1, ac16_comment("wrong row"))
        .expect("record annotation");

    let error = builder
        .apply_to(&mut layers)
        .expect_err("position-style annotation must reject");

    assert_eq!(
        error,
        FinalizationApplyError::AnnotationUnknownLayer { layer_index: 2 }
    );
    assert_eq!(layers, expected);
}

#[test]
fn ac16_overflow_modify_entity_and_point_profile_fail_closed() {
    let expected = ac16_gapped_after_first_insert();
    let mut layers = ac16_gapped();
    let mut builder = ac16_builder_with_first_insert();
    builder
        .modify_entity(u32::MAX, 1, EntityMutation::SetSpeedFactor(0.9))
        .expect("record scalar mutation");
    let error = builder
        .apply_to(&mut layers)
        .expect_err("overflowing scalar address must reject, not wrap");
    assert_eq!(
        error,
        FinalizationApplyError::EntityNotFound {
            layer: u32::MAX,
            entity_id: 1,
        }
    );
    assert_eq!(layers, expected);

    let mut layers = ac16_gapped();
    let mut builder = ac16_builder_with_first_insert();
    builder
        .modify_entity(
            u32::MAX,
            5,
            EntityMutation::SetPointSpeedFactors(vec![0.5, 0.6]),
        )
        .expect("record point profile");
    let error = builder
        .apply_to(&mut layers)
        .expect_err("overflowing point-profile address must reject, not wrap");
    assert_eq!(
        error,
        FinalizationApplyError::EntityNotFound {
            layer: u32::MAX,
            entity_id: 5,
        }
    );
    assert_eq!(layers, expected);
}

#[test]
fn ac16_overflow_insert_and_entity_ops_fail_closed() {
    let expected = ac16_gapped_after_first_insert();
    let mut layers = ac16_gapped();
    let mut builder = ac16_builder_with_first_insert();
    ac16_record_insert(&mut builder, u32::MAX, 0.55);
    let error = builder
        .apply_to(&mut layers)
        .expect_err("overflowing insert address must reject, not wrap");
    assert_eq!(
        error,
        FinalizationApplyError::SyntheticLayerOutOfBounds {
            index: u32::MAX,
            layer_count: 4,
        }
    );
    assert_eq!(layers, expected);

    let mut layers = ac16_gapped();
    let mut builder = ac16_builder_with_first_insert();
    builder
        .insert_entity_at(
            u32::MAX,
            0,
            make_path(ExtrusionRole::InnerWall),
            0,
            make_region_key(),
        )
        .expect("record entity insert");
    let error = builder
        .apply_to(&mut layers)
        .expect_err("overflowing entity-insert address must reject, not wrap");
    assert_eq!(
        error,
        FinalizationApplyError::LayerNotFound {
            layer: u32::MAX,
            op: ApplyOp::InsertEntityAt,
        }
    );
    assert_eq!(layers, expected);

    let mut layers = ac16_gapped();
    let mut builder = ac16_builder_with_first_insert();
    builder
        .set_entity_order(u32::MAX, vec![(0, false)])
        .expect("record permutation");
    let error = builder
        .apply_to(&mut layers)
        .expect_err("overflowing permutation address must reject, not wrap");
    assert_eq!(
        error,
        FinalizationApplyError::LayerNotFound {
            layer: u32::MAX,
            op: ApplyOp::SetEntityOrder,
        }
    );
    assert_eq!(layers, expected);
}

/// Packet 11: a synthetic insert must not wrap an exhausted `u64` entity-id
/// space; the rejection is typed and leaves every row untouched.
#[test]
fn insert_synthetic_layer_entity_id_overflow_fails_closed() {
    let mut layers = vec![ac16_layer(0, 0.1, &[u64::MAX])];
    let before = layers.clone();
    let mut builder = FinalizationOutputBuilder::new();
    ac16_record_insert(&mut builder, 0, 0.15);

    let error = builder
        .apply_to(&mut layers)
        .expect_err("exhausted entity id space must reject, not wrap");

    assert_eq!(
        error,
        FinalizationApplyError::SyntheticEntityIdOverflow {
            entity_id: u64::MAX,
        }
    );
    assert_eq!(layers, before, "rejection must be atomic");
}

#[test]
fn ac16_overflow_sort_and_annotation_fail_closed() {
    let expected = ac16_gapped_after_first_insert();
    let mut layers = ac16_gapped();
    let mut builder = ac16_builder_with_first_insert();
    builder
        .sort_layer_by(u32::MAX, SortKey::ByEntityId)
        .expect("record sort");
    builder
        .apply_to(&mut layers)
        .expect("overflowing SortLayer address retains its zero-mutation no-op");
    assert_eq!(layers, expected);

    let mut layers = ac16_gapped();
    let mut builder = ac16_builder_with_first_insert();
    builder
        .push_annotation(u32::MAX, ac16_comment("overflow"))
        .expect("record annotation");
    let error = builder
        .apply_to(&mut layers)
        .expect_err("overflowing annotation address must reject, not wrap");
    assert_eq!(
        error,
        FinalizationApplyError::AnnotationUnknownLayer {
            layer_index: u32::MAX,
        }
    );
    assert_eq!(layers, expected);
}

// =============================================================================
// Packet 62 AC-3: point-annotation builder carrier
// =============================================================================

#[test]
fn point_annotation_push_and_apply_round_trip_in_push_order() {
    use slicer_ir::{EntityPointAnnotation, LayerAnnotationKind};
    let mut layer = make_layer(0, 0.2, vec![make_entity(1, ExtrusionRole::OuterWall)]);
    layer.ordered_entities[0].path.points = vec![
        slicer_ir::Point3WithWidth::default(),
        slicer_ir::Point3WithWidth::default(),
    ];
    let mut layers = vec![layer];
    let mut builder = FinalizationOutputBuilder::new();
    builder
        .push_point_annotation(0, 1, 2, LayerAnnotationKind::Raw("A".to_string()))
        .expect("record first point annotation");
    builder
        .push_point_annotation(0, 1, 4, LayerAnnotationKind::Comment("mid".to_string()))
        .expect("record second point annotation");
    builder
        .apply_to(&mut layers)
        .expect("apply_to must succeed");
    assert_eq!(
        layers[0].point_annotations,
        vec![
            EntityPointAnnotation {
                entity_id: 1,
                point_index: 2,
                kind: LayerAnnotationKind::Raw("A".to_string()),
            },
            EntityPointAnnotation {
                entity_id: 1,
                point_index: 4,
                kind: LayerAnnotationKind::Comment("mid".to_string()),
            },
        ],
        "apply_to stores the point annotations in push order"
    );
}

#[test]
fn point_annotation_unknown_layer_and_unknown_entity_reject() {
    use slicer_ir::LayerAnnotationKind;
    use slicer_sdk::traits::FinalizationApplyError;
    let layer = make_layer(0, 0.2, vec![make_entity(1, ExtrusionRole::OuterWall)]);

    let mut layers = vec![layer.clone()];
    let mut builder = FinalizationOutputBuilder::new();
    builder
        .push_point_annotation(99, 1, 0, LayerAnnotationKind::Raw("A".to_string()))
        .expect("record point annotation");
    let error = builder
        .apply_to(&mut layers)
        .expect_err("unknown layer must reject");
    assert_eq!(
        error,
        FinalizationApplyError::AnnotationUnknownLayer { layer_index: 99 }
    );
    assert_eq!(layers, vec![layer.clone()], "atomic rollback");

    let mut layers = vec![layer.clone()];
    let mut builder = FinalizationOutputBuilder::new();
    builder
        .push_point_annotation(0, 42, 0, LayerAnnotationKind::Raw("A".to_string()))
        .expect("record point annotation");
    let error = builder
        .apply_to(&mut layers)
        .expect_err("unknown entity must reject");
    assert_eq!(
        error,
        FinalizationApplyError::PointAnnotationUnknownEntity {
            layer: 0,
            entity_id: 42,
        }
    );
    assert_eq!(layers, vec![layer], "atomic rollback");
}

/// AC-7 (packet `orca-feature-gaps_74`): `SetContouredPathPoints` is legal on
/// an `order_lock`-bearing entity when it only subdivides/modulates the
/// existing XY polyline, and rejects geometry drift / unclosed loops atomically.
#[test]
fn contoured_path_points() {
    let pt = |x: f32, y: f32, z: f32| slicer_ir::Point3WithWidth {
        x,
        y,
        z,
        width: 0.4,
        flow_factor: 1.0,
        ..Default::default()
    };
    let original_points = vec![pt(0.0, 0.0, 0.4), pt(1.0, 0.0, 0.4)];
    let mut entity = make_entity(1, ExtrusionRole::TopSolidInfill);
    entity.path.order_lock = Some(42);
    entity.path.points = original_points.clone();
    let initial = vec![make_layer(0, 0.2, vec![]), make_layer(1, 0.4, vec![entity])];

    // Valid subdivision on the order-locked entity: midpoint lies on the
    // original XY segment, endpoints match, loop closure n/a (not a loop).
    let mut layers = initial.clone();
    let mut builder = FinalizationOutputBuilder::new();
    builder
        .modify_entity(
            1,
            1,
            EntityMutation::SetContouredPathPoints(vec![
                pt(0.0, 0.0, 0.4),
                pt(0.5, 0.0, 0.45),
                pt(1.0, 0.0, 0.4),
            ]),
        )
        .expect("record contoured path");
    builder
        .apply_to(&mut layers)
        .expect("contoured subdivision of an order-locked entity must apply");
    let updated = &layers[1].ordered_entities[0];
    assert_eq!(updated.path.points.len(), 3);
    assert_eq!(updated.path.points[1].z, 0.45);
    assert!(
        updated.path.order_lock.is_some(),
        "order lock survives the contour edit (remapped to global)"
    );

    // Shifting an interior point off the original polyline by > 1e-3 mm fails
    // with a typed error and leaves the layer collection untouched.
    let mut drifted = initial.clone();
    let mut builder = FinalizationOutputBuilder::new();
    builder
        .modify_entity(
            1,
            1,
            EntityMutation::SetContouredPathPoints(vec![
                pt(0.0, 0.0, 0.4),
                pt(0.5, 0.01, 0.45),
                pt(1.0, 0.0, 0.4),
            ]),
        )
        .expect("record drifted contour");
    let error = builder
        .apply_to(&mut drifted)
        .expect_err("off-polyline interior point must reject");
    assert_eq!(
        error,
        FinalizationApplyError::ContouredGeometryChanged {
            layer: 1,
            entity_id: 1,
        }
    );
    assert_eq!(drifted, initial, "rejected edit must be atomic");

    // Shifting an endpoint off the original endpoint also rejects.
    let mut endpoint_shift = initial.clone();
    let mut builder = FinalizationOutputBuilder::new();
    builder
        .modify_entity(
            1,
            1,
            EntityMutation::SetContouredPathPoints(vec![pt(0.0, 0.0, 0.4), pt(1.002, 0.0, 0.4)]),
        )
        .expect("record endpoint shift");
    let error = builder
        .apply_to(&mut endpoint_shift)
        .expect_err("endpoint drift > 1e-3 mm must reject");
    assert!(matches!(
        error,
        FinalizationApplyError::ContouredGeometryChanged { .. }
    ));
    assert_eq!(endpoint_shift, initial, "endpoint rejection must be atomic");

    // Unclosed loop replacement rejects with FinalizationApplyError::UnclosedLoop.
    let mut loop_entity = make_entity(2, ExtrusionRole::OuterWall);
    loop_entity.path.order_lock = Some(42);
    loop_entity.path.points = vec![
        pt(0.0, 0.0, 0.4),
        pt(1.0, 0.0, 0.4),
        pt(1.0, 1.0, 0.4),
        pt(0.0, 0.0, 0.4),
    ];
    let loop_initial = vec![make_layer(1, 0.4, vec![loop_entity])];
    let mut loop_layers = loop_initial.clone();
    let mut builder = FinalizationOutputBuilder::new();
    builder
        .modify_entity(
            1,
            2,
            EntityMutation::SetContouredPathPoints(vec![
                pt(0.0, 0.0, 0.4),
                pt(0.5, 0.0, 0.4),
                pt(1.0, 0.0, 0.4),
                pt(1.0, 1.0, 0.4),
            ]),
        )
        .expect("record unclosed loop contour");
    let error = builder
        .apply_to(&mut loop_layers)
        .expect_err("unclosed loop contour must reject");
    assert_eq!(
        error,
        FinalizationApplyError::UnclosedLoop {
            layer: 1,
            entity_id: 2,
        }
    );
    assert_eq!(
        loop_layers, loop_initial,
        "unclosed loop rejection is atomic"
    );
}
