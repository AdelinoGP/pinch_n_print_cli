#![allow(missing_docs)]

//! TDD: finalization-aware travel coordination.
//!
//! Verifies that the `reconcile_finalization_travel` host-side pass correctly
//! adjusts `travel_moves` on `LayerCollectionIR` to route through Skirt, Brim
//! and WipeTower geometry, without modifying `ordered_entities`.
//!
//! Acceptance criteria:
//! - AC1: Skirt geometry changes first model travel transition
//! - AC2: Wipe tower geometry included in travel reconciliation
//! - AC3: No finalization geometry is a reconciliation no-op

use slicer_gcode::reconcile_finalization_travel;
use slicer_ir::{
    ExtrusionPath3D, ExtrusionRole, LayerCollectionIR, ObjectId, Point3WithWidth, PrintEntity,
    RegionKey, SemVer, ToolChange, TravelMove, TravelRetract,
};
use slicer_sdk::test_support::fixtures::extrusion_path3d_base;
use slicer_sdk::test_support::fixtures::print_entity_base;

// ============================================================================
// Test fixtures
// ============================================================================

fn semver_fixture() -> SemVer {
    SemVer {
        major: 1,
        minor: 0,
        patch: 0,
    }
}

fn point3(x: f32, y: f32, z: f32) -> Point3WithWidth {
    Point3WithWidth {
        x,
        y,
        z,
        width: 0.4,
        flow_factor: 1.0,
        ..Default::default()
    }
}

fn region_key(layer_index: u32, object_id: &str) -> RegionKey {
    RegionKey {
        global_layer_index: layer_index,
        object_id: ObjectId::from(object_id),
        region_id: 1u64,
        variant_chain: Vec::new(),
    }
}

fn make_entity(
    entity_id: u64,
    points: Vec<Point3WithWidth>,
    role: ExtrusionRole,
    layer_index: u32,
    object_id: &str,
) -> PrintEntity {
    PrintEntity {
        entity_id,
        path: ExtrusionPath3D {
            points,
            ..extrusion_path3d_base(role.clone())
        },
        tool_index: 1,
        region_key: region_key(layer_index, object_id),
        ..print_entity_base(role.clone())
    }
}

fn empty_layer(index: u32, z: f32) -> LayerCollectionIR {
    LayerCollectionIR {
        schema_version: semver_fixture(),
        global_layer_index: index,
        z,
        ordered_entities: vec![],
        tool_changes: vec![],
        z_hops: vec![],
        annotations: vec![],
        retracts: vec![],
        travel_moves: vec![],
        ..Default::default()
    }
}

// ============================================================================
// AC1: Skirt geometry changes first model travel transition
// ============================================================================

#[test]
fn skirt_geometry_changes_first_model_travel_transition() {
    // Given a layer with [Skirt entity, Model entity] and no travel_moves,
    // when reconcile_finalization_travel runs,
    // then a TravelMove is added that routes from the skirt endpoint to the
    // model entity's start point, anchored to the skirt entity's id.

    let skirt_end_x = 10.0_f32;
    let skirt_end_y = 10.0_f32;
    let model_start_x = 50.0_f32;
    let model_start_y = 50.0_f32;
    let z = 0.2_f32;

    let skirt = make_entity(
        11,
        vec![point3(5.0, 5.0, z), point3(skirt_end_x, skirt_end_y, z)],
        ExtrusionRole::Skirt,
        0,
        "skirt-obj",
    );
    let model = make_entity(
        12,
        vec![
            point3(model_start_x, model_start_y, z),
            point3(60.0, 60.0, z),
        ],
        ExtrusionRole::OuterWall,
        0,
        "model-obj",
    );

    let mut layer = empty_layer(0, z);
    layer.ordered_entities = vec![skirt, model];

    // No travel_moves before reconciliation
    assert!(
        layer.travel_moves.is_empty(),
        "precondition: no travel_moves before reconciliation"
    );

    reconcile_finalization_travel(&mut layer, None);

    // Exactly one travel: anchored after the skirt entity (id 11), targeting
    // the model entity's start.
    assert_eq!(
        layer.travel_moves,
        vec![TravelMove {
            entity_id: 11,
            x: Some(model_start_x),
            y: Some(model_start_y),
            ..Default::default()
        }],
    );

    // ordered_entities must be unchanged
    assert_eq!(
        layer.ordered_entities.len(),
        2,
        "ordered_entities must not be modified"
    );
    assert_eq!(
        layer.ordered_entities[0].role,
        ExtrusionRole::Skirt,
        "first entity must still be Skirt"
    );
    assert_eq!(
        layer.ordered_entities[1].role,
        ExtrusionRole::OuterWall,
        "second entity must still be OuterWall"
    );
}

/// A one-segment entity from `start`, for the brim transition tests.
fn segment_entity(entity_id: u64, start: (f32, f32), role: ExtrusionRole) -> PrintEntity {
    make_entity(
        entity_id,
        vec![
            point3(start.0, start.1, 0.2),
            point3(start.0 + 5.0, start.1, 0.2),
        ],
        role,
        0,
        "obj",
    )
}

fn travel_to(entity_id: u64, target: (f32, f32)) -> TravelMove {
    TravelMove {
        entity_id,
        x: Some(target.0),
        y: Some(target.1),
        ..Default::default()
    }
}

/// `skirt-brim` emits `ExtrusionRole::Brim`: with no skirt, the brim-to-model
/// transition still needs its travel, and brim loops get none between them.
#[test]
fn brim_to_model_transition_gets_a_travel() {
    let mut layer = empty_layer(0, 0.2);
    layer.ordered_entities = vec![
        segment_entity(21, (1.0, 1.0), ExtrusionRole::Brim),
        segment_entity(22, (2.0, 2.0), ExtrusionRole::Brim),
        segment_entity(23, (50.0, 50.0), ExtrusionRole::OuterWall),
    ];

    reconcile_finalization_travel(&mut layer, None);

    assert_eq!(layer.travel_moves, vec![travel_to(22, (50.0, 50.0))]);
}

#[test]
fn skirt_to_brim_and_brim_to_model_transitions_both_get_a_travel() {
    let mut layer = empty_layer(0, 0.2);
    layer.ordered_entities = vec![
        segment_entity(31, (1.0, 1.0), ExtrusionRole::Skirt),
        segment_entity(32, (10.0, 10.0), ExtrusionRole::Brim),
        segment_entity(33, (50.0, 50.0), ExtrusionRole::OuterWall),
    ];

    reconcile_finalization_travel(&mut layer, None);

    assert_eq!(
        layer.travel_moves,
        vec![travel_to(31, (10.0, 10.0)), travel_to(32, (50.0, 50.0))],
    );
}

/// The tower is the next stop after the skirt, so no travel heads to the model
/// first.
#[test]
fn skirt_before_wipe_tower_travels_only_to_the_tower() {
    let mut layer = empty_layer(0, 0.2);
    layer.ordered_entities = vec![
        segment_entity(41, (1.0, 1.0), ExtrusionRole::Skirt),
        segment_entity(42, (100.0, 100.0), ExtrusionRole::WipeTower),
        segment_entity(43, (50.0, 50.0), ExtrusionRole::OuterWall),
    ];

    reconcile_finalization_travel(&mut layer, None);

    assert_eq!(layer.travel_moves, vec![travel_to(41, (100.0, 100.0))]);
}

// ============================================================================
// AC2: Wipe tower geometry included in travel reconciliation
// ============================================================================

#[test]
fn wipe_tower_geometry_is_included_in_travel_reconciliation() {
    // Given a finalized layer with one ToolChange and one appended WipeTower
    // entity block, when the reconciliation pass runs, then the emitted travel
    // sequence includes the wipe-tower detour between the tool change and the
    // next model entity and preserves the matched retract/unretract pairing.

    let wipe_x = 100.0_f32;
    let wipe_y = 100.0_f32;
    let z = 0.2_f32;

    let model1 = make_entity(
        11,
        vec![point3(10.0, 10.0, z), point3(20.0, 20.0, z)],
        ExtrusionRole::OuterWall,
        0,
        "obj1",
    );
    let wipe_tower = make_entity(
        12,
        vec![point3(wipe_x, wipe_y, z), point3(110.0, 100.0, z)],
        ExtrusionRole::WipeTower,
        0,
        "wipe",
    );
    let model2 = make_entity(
        13,
        vec![point3(30.0, 30.0, z), point3(40.0, 40.0, z)],
        ExtrusionRole::OuterWall,
        0,
        "obj1",
    );

    // ToolChange after entity 0 (model1), as packet 15 would emit.
    let tool_change = ToolChange {
        after_entity_index: 0,
        from_tool: 0,
        to_tool: 1,
    };

    // Retract/unretract pairing from packet 15, anchored at entity 0.
    let pre_retracts = vec![
        TravelRetract {
            after_entity_index: 0,
            length: 1.0,
            speed: 30.0,
            is_unretract: false, // retract
            ..Default::default()
        },
        TravelRetract {
            after_entity_index: 0,
            length: 1.0,
            speed: 30.0,
            is_unretract: true, // unretract
            ..Default::default()
        },
    ];

    let mut layer = empty_layer(0, z);
    layer.ordered_entities = vec![model1, wipe_tower, model2];
    layer.tool_changes = vec![tool_change];
    layer.retracts = pre_retracts.clone();

    assert!(
        layer.travel_moves.is_empty(),
        "precondition: no travel_moves before reconciliation"
    );

    reconcile_finalization_travel(&mut layer, None);

    // Exactly one travel: the wipe-tower detour, targeting the tower start and
    // anchored after the entity preceding the tower (model1, id 11).
    assert_eq!(
        layer.travel_moves,
        vec![TravelMove {
            entity_id: 11,
            x: Some(wipe_x),
            y: Some(wipe_y),
            ..Default::default()
        }],
    );

    // Retract/unretract pairing from packet 15 must be preserved unchanged.
    assert_eq!(
        layer.retracts.len(),
        pre_retracts.len(),
        "retract count must be unchanged after reconciliation"
    );
    for (i, (actual, expected)) in layer.retracts.iter().zip(pre_retracts.iter()).enumerate() {
        assert_eq!(
            actual.after_entity_index, expected.after_entity_index,
            "retract[{}].after_entity_index mismatch",
            i
        );
        assert_eq!(
            actual.is_unretract, expected.is_unretract,
            "retract[{}].is_unretract mismatch",
            i
        );
        assert!(
            (actual.length - expected.length).abs() < 0.001,
            "retract[{}].length mismatch",
            i
        );
    }

    // ordered_entities must be unchanged
    assert_eq!(
        layer.ordered_entities.len(),
        3,
        "ordered_entities must not be modified"
    );
}

// ============================================================================
// AC3: No finalization geometry is a reconciliation no-op
// ============================================================================

#[test]
fn no_finalization_geometry_is_a_reconciliation_no_op() {
    // Given a layer with only model entities (no Skirt, Brim or WipeTower),
    // when reconcile_finalization_travel runs,
    // then travel_moves and retracts are identical to before.

    let model = make_entity(
        11,
        vec![point3(10.0, 10.0, 0.2), point3(20.0, 20.0, 0.2)],
        ExtrusionRole::OuterWall,
        0,
        "obj1",
    );
    let model2 = make_entity(
        12,
        vec![point3(30.0, 30.0, 0.2), point3(40.0, 40.0, 0.2)],
        ExtrusionRole::InnerWall,
        0,
        "obj1",
    );

    let mut layer = empty_layer(0, 0.2);
    layer.ordered_entities = vec![model, model2];

    // Snapshot pre-reconciliation state
    let pre_travel_count = layer.travel_moves.len();
    let pre_retract_count = layer.retracts.len();

    reconcile_finalization_travel(&mut layer, None);

    assert_eq!(
        layer.travel_moves.len(),
        pre_travel_count,
        "travel_moves must be unchanged when no finalization geometry exists"
    );
    assert_eq!(
        layer.retracts.len(),
        pre_retract_count,
        "retracts must be unchanged when no finalization geometry exists"
    );
}

// ============================================================================
// Negative regression: reconciliation preserves entity order
// ============================================================================

/// Run reconciliation over `layer`; assert that it appended exactly
/// `expected_travels` (`(anchor entity_id, x, y)`, in anchor order) and that
/// `ordered_entities` keeps its length, roles, `topo_order`s and first points.
fn assert_reconciliation_preserves_entity_order(
    mut layer: LayerCollectionIR,
    expected_travels: &[(u64, f32, f32)],
    fixture: &str,
) {
    // Snapshot pre-reconciliation state
    let pre_roles: Vec<_> = layer
        .ordered_entities
        .iter()
        .map(|e| e.role.clone())
        .collect();
    let pre_topo: Vec<_> = layer
        .ordered_entities
        .iter()
        .map(|e| e.topo_order)
        .collect();
    let pre_first_points: Vec<_> = layer
        .ordered_entities
        .iter()
        .map(|e| (e.path.points[0].x, e.path.points[0].y))
        .collect();
    let pre_len = layer.ordered_entities.len();

    reconcile_finalization_travel(&mut layer, None);

    // Witness that the pass acted on this fixture.
    let travels: Vec<_> = layer
        .travel_moves
        .iter()
        .map(|tm| (tm.entity_id, tm.x, tm.y))
        .collect();
    let expected: Vec<_> = expected_travels
        .iter()
        .map(|&(id, x, y)| (id, Some(x), Some(y)))
        .collect();
    assert_eq!(
        travels, expected,
        "{fixture}: reconciliation must add these travel moves"
    );

    // Length must be unchanged
    assert_eq!(
        layer.ordered_entities.len(),
        pre_len,
        "{fixture}: ordered_entities length must not change after reconciliation"
    );

    // Roles must be in the same order
    let post_roles: Vec<_> = layer
        .ordered_entities
        .iter()
        .map(|e| e.role.clone())
        .collect();
    assert_eq!(
        post_roles, pre_roles,
        "{fixture}: entity roles must remain in the same order after reconciliation"
    );

    // Topo_orders must be in the same order
    let post_topo: Vec<_> = layer
        .ordered_entities
        .iter()
        .map(|e| e.topo_order)
        .collect();
    assert_eq!(
        post_topo, pre_topo,
        "{fixture}: entity topo_orders must remain in the same order after reconciliation"
    );

    // First points must match (proves content wasn't swapped)
    let post_first_points: Vec<_> = layer
        .ordered_entities
        .iter()
        .map(|e| (e.path.points[0].x, e.path.points[0].y))
        .collect();
    assert_eq!(
        post_first_points, pre_first_points,
        "{fixture}: entity first-point content must remain unchanged after reconciliation"
    );
}

#[test]
fn reconciliation_preserves_model_extrusion_entity_order() {
    // Given a layer with [Skirt, ModelWall1, WipeTower, ModelWall2, InnerWall]
    // (and a second [OuterWall, WipeTower, OuterWall] fixture below),
    // when reconcile_finalization_travel runs,
    // then ordered_entities is identical in length, roles, topo_orders, and
    // first-point content.  This proves the reconciliation pass never reorders
    // model extrusion entities.

    let z = 0.2_f32;

    let skirt = make_entity(
        11,
        vec![point3(0.0, 0.0, z), point3(5.0, 5.0, z)],
        ExtrusionRole::Skirt,
        0,
        "skirt-obj",
    );
    let mut model_wall1 = make_entity(
        12,
        vec![point3(10.0, 10.0, z), point3(20.0, 20.0, z)],
        ExtrusionRole::OuterWall,
        0,
        "model-obj",
    );
    model_wall1.topo_order = 1;

    let mut wipe_tower = make_entity(
        13,
        vec![point3(100.0, 100.0, z), point3(110.0, 100.0, z)],
        ExtrusionRole::WipeTower,
        0,
        "wipe",
    );
    wipe_tower.topo_order = 2;

    let mut model_wall2 = make_entity(
        14,
        vec![point3(30.0, 30.0, z), point3(40.0, 40.0, z)],
        ExtrusionRole::OuterWall,
        0,
        "model-obj",
    );
    model_wall2.topo_order = 3;

    let mut inner_wall = make_entity(
        15,
        vec![point3(50.0, 50.0, z), point3(60.0, 60.0, z)],
        ExtrusionRole::InnerWall,
        0,
        "model-obj",
    );
    inner_wall.topo_order = 4;

    let mut layer = empty_layer(0, z);
    layer.ordered_entities = vec![skirt, model_wall1, wipe_tower, model_wall2, inner_wall];

    // Skirt (id 11) -> first model start, then wall1 (id 12, preceding the
    // tower) -> tower start.
    assert_reconciliation_preserves_entity_order(
        layer,
        &[(11, 10.0, 10.0), (12, 100.0, 100.0)],
        "skirt + tower + inner wall",
    );

    // Second fixture: a WipeTower entity sitting directly between two model
    // walls must not cause the model extrusion entities to be reordered.
    let model1 = make_entity(
        21,
        vec![point3(10.0, 10.0, z), point3(20.0, 20.0, z)],
        ExtrusionRole::OuterWall,
        0,
        "model-obj",
    );
    let mut wipe_tower = make_entity(
        22,
        vec![point3(100.0, 100.0, z), point3(110.0, 100.0, z)],
        ExtrusionRole::WipeTower,
        0,
        "wipe",
    );
    wipe_tower.topo_order = 1;

    let mut model2 = make_entity(
        23,
        vec![point3(30.0, 30.0, z), point3(40.0, 40.0, z)],
        ExtrusionRole::OuterWall,
        0,
        "model-obj",
    );
    model2.topo_order = 2;

    let mut layer = empty_layer(0, z);
    layer.ordered_entities = vec![model1, wipe_tower, model2];

    // No skirt: only the detour from the wall preceding the tower (id 21).
    assert_reconciliation_preserves_entity_order(
        layer,
        &[(21, 100.0, 100.0)],
        "tower between two walls",
    );
}
