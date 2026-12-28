#![allow(missing_docs)]

//! TDD red tests for TASK-119 / TASK-119a / TASK-119b / TASK-119c: OrcaSlicer-compatible GCode emission contract.
//!
//! These tests define the canonical OrcaSlicer GCode comment, role-label, and serialization
//! contract for `DefaultGCodeEmitter` and `DefaultGCodeSerializer` and must fail only on the
//! explicit todo! stub until the green implementation is completed.
//!
//! Acceptance criteria (packet: 11_orca-gcode-emission-contract):
//! - [x] API covers `DefaultGCodeEmitter::emit_gcode()` implementing `GCodeEmitter` trait
//! - [x] API covers `DefaultGCodeSerializer::serialize_gcode()` implementing `GCodeSerializer` trait
//! - [x] Tests lock down emit behavior (layer traversal, command generation)
//! - [x] Tests lock down serialize behavior (text formatting)
//! - [x] Tests lock down metadata accumulation
//! - [x] Tests lock down error propagation
//! - [x] Orca-identical layer-change header emission (;LAYER_CHANGE, ;Z:, ;HEIGHT:)
//! - [x] Orca-identical role-boundary label emission (;TYPE:)
//! - [x] Seam-started wall-loop preservation on emit
//! - [x] Canonical retract/travel/Z-hop serialization order
//! - [x] Omission of absent role labels and retraction lines
//!
//! Reference: docs/02_ir_schemas.md (IR 11 - GCodeIR), docs/04_host_scheduler.md (lines 778-810)
//! OrcaSlicer reference: OrcaSlicerDocumented/src/libslic3r/GCodeWriter.cpp, GCodeProcessor.hpp

use std::collections::BTreeMap;

use slicer_gcode::{
    DefaultGCodeEmitter, DefaultGCodeSerializer, GCodeEmitError, GCodeEmitter, GCodeSerializer,
    GcodeFlavor,
};
use slicer_ir::{
    ConfigValue, EntitySpeedProfile, ExtrusionPath3D, ExtrusionRole, GCodeCommand, GCodeIR,
    LayerCollectionIR, ObjectId, ObjectMesh, Point3WithWidth, PrintEntity, PrintMetadata,
    RegionKey, ResolvedConfig, RetractMode, ToolChange, TravelMove, ZHop,
};
use slicer_sdk::test_support::fixtures::extrusion_path3d_base;
use slicer_sdk::test_support::fixtures::print_entity_base;

// ============================================================================
// Test fixtures
// ============================================================================

fn point3_with_width(x: f32, y: f32, z: f32) -> Point3WithWidth {
    Point3WithWidth {
        x,
        y,
        z,
        width: 0.4,
        flow_factor: 1.0,
        ..Default::default()
    }
}

fn region_key_fixture() -> RegionKey {
    RegionKey {
        global_layer_index: 0,
        object_id: ObjectId::from("test-object"),
        // region_id == 0 represents the default tool / unpainted region by
        // host convention (layer_executor::assemble_ordered_entities and
        // path-optimization-default::tool_index_of). A nonzero placeholder
        // would trigger the cross-layer tool reset in gcode_emit at the
        // very first entity, inflating command counts in fixture-based tests.
        region_id: 0u64,
        variant_chain: Vec::new(),
    }
}

fn print_entity_fixture(points: Vec<Point3WithWidth>, role: ExtrusionRole) -> PrintEntity {
    print_entity_fixture_with_id(points, role, 1)
}

/// Like [`print_entity_fixture`] but with an explicit `entity_id`, for layers
/// that carry more than one entity — `entity_id` must be unique per layer
/// (production assigns monotonic ids via `LayerEntityIdGen`).
fn print_entity_fixture_with_id(
    points: Vec<Point3WithWidth>,
    role: ExtrusionRole,
    entity_id: u64,
) -> PrintEntity {
    PrintEntity {
        entity_id,
        path: ExtrusionPath3D {
            points,
            ..extrusion_path3d_base(role.clone())
        },
        region_key: region_key_fixture(),
        ..print_entity_base(role.clone())
    }
}

fn print_entity_fixture_with_order_lock(
    points: Vec<Point3WithWidth>,
    role: ExtrusionRole,
    order_lock: Option<u64>,
) -> PrintEntity {
    let mut entity = print_entity_fixture(points, role);
    entity.path.order_lock = order_lock;
    entity
}

fn layer_collection_fixture(index: u32, z: f32) -> LayerCollectionIR {
    LayerCollectionIR {
        global_layer_index: index,
        z,
        ..Default::default()
    }
}

fn layer_with_entity(index: u32, z: f32, entity: PrintEntity) -> LayerCollectionIR {
    LayerCollectionIR {
        global_layer_index: index,
        z,
        ordered_entities: vec![entity],
        ..Default::default()
    }
}

fn gcode_ir_fixture(commands: Vec<GCodeCommand>) -> GCodeIR {
    GCodeIR {
        commands,
        metadata: PrintMetadata {
            filament_used_mm: vec![0.0],
            slicer_version: "1.0.0-test".to_string(),
            ..Default::default()
        },
        ..Default::default()
    }
}

// ============================================================================
// Structural helpers
//
// `emit_gcode` composes several passes: layer walking, then `inject_m73`
// (which *prepends* an `M73 P0 R<n>` / `M73 Q0 S<n>` pair to the head of the
// stream), then `filament_stats_comment_block` (which appends). Absolute
// `commands[N]` indices therefore encode the current pass list rather than the
// emission contract, and every one of them shifted by +2 the moment M73
// injection landed. These helpers let the tests below assert the ordering and
// content that actually constitute the contract.
// ============================================================================

/// The `Raw` text of a command, if it is one.
fn raw_text(command: &GCodeCommand) -> Option<&str> {
    match command {
        GCodeCommand::Raw { text } => Some(text.as_str()),
        _ => None,
    }
}

/// Every `Move` in stream order.
fn moves(gcode_ir: &GCodeIR) -> Vec<&GCodeCommand> {
    gcode_ir
        .commands
        .iter()
        .filter(|c| matches!(c, GCodeCommand::Move { .. }))
        .collect()
}

/// Index of the first command satisfying `pred`.
fn position_of(gcode_ir: &GCodeIR, pred: impl Fn(&GCodeCommand) -> bool) -> Option<usize> {
    gcode_ir.commands.iter().position(|c| pred(c))
}

/// Indices of every command satisfying `pred`, in stream order.
fn positions_of(gcode_ir: &GCodeIR, pred: impl Fn(&GCodeCommand) -> bool) -> Vec<usize> {
    gcode_ir
        .commands
        .iter()
        .enumerate()
        .filter(|(_, c)| pred(c))
        .map(|(i, _)| i)
        .collect()
}

fn is_move(command: &GCodeCommand) -> bool {
    matches!(command, GCodeCommand::Move { .. })
}

fn is_raw_eq(command: &GCodeCommand, expected: &str) -> bool {
    raw_text(command) == Some(expected)
}

/// Assert that `labels` occur in the stream in the given relative order,
/// each exactly once, reporting the whole stream on failure.
fn assert_raw_sequence(gcode_ir: &GCodeIR, labels: &[&str]) {
    let mut last = None::<usize>;
    for label in labels {
        let found = positions_of(gcode_ir, |c| is_raw_eq(c, label));
        assert_eq!(
            found.len(),
            1,
            "expected exactly one `{label}`, found {} in {:#?}",
            found.len(),
            gcode_ir.commands
        );
        let at = found[0];
        if let Some(prev) = last {
            assert!(
                at > prev,
                "`{label}` must follow the preceding header; got index {at} after {prev} in {:#?}",
                gcode_ir.commands
            );
        }
        last = Some(at);
    }
}

/// Assert a `Move`'s coordinates.
fn assert_move_at(command: &GCodeCommand, ex: f32, ey: f32, ez: f32) {
    match command {
        GCodeCommand::Move { x, y, z, .. } => {
            assert_eq!(*x, Some(ex));
            assert_eq!(*y, Some(ey));
            assert_eq!(*z, Some(ez));
        }
        other => panic!("expected Move command, got {other:?}"),
    }
}

// ============================================================================
// Test 1: Empty layers emit minimal GCodeIR
// ============================================================================

#[test]
fn emit_empty_layers_produces_minimal_gcode_ir() {
    let emitter = DefaultGCodeEmitter::new("1.0.0-test".to_string());
    let layer_irs: &[LayerCollectionIR] = &[];

    let result = emitter.emit_gcode(layer_irs);

    assert!(
        result.is_ok(),
        "emit_gcode should succeed, got {:?}",
        result
    );
    let gcode_ir = result.unwrap();

    // Structural invariant: with no layers there is nothing to print, so the
    // stream carries no motion and no layer markers — only the mode
    // declaration and whatever bookkeeping the surrounding passes append.
    assert!(
        moves(&gcode_ir).is_empty(),
        "empty layers must produce no Move commands, got {:#?}",
        gcode_ir.commands
    );
    assert!(
        positions_of(&gcode_ir, |c| is_raw_eq(c, ";LAYER_CHANGE")).is_empty(),
        "empty layers must produce no ;LAYER_CHANGE markers, got {:#?}",
        gcode_ir.commands
    );
    assert_eq!(
        positions_of(&gcode_ir, |c| matches!(
            c,
            GCodeCommand::ExtrusionMode { .. }
        ))
        .len(),
        1,
        "exactly one ExtrusionMode declaration must be emitted, got {:#?}",
        gcode_ir.commands
    );

    // Metadata should have layer_count = 0
    assert_eq!(
        gcode_ir.metadata.layer_count, 0,
        "layer_count should be 0 for empty input"
    );

    // Slicer version should be preserved
    assert_eq!(gcode_ir.metadata.slicer_version, "1.0.0-test");
}

// ============================================================================
// Test 2: Single layer single entity produces Move commands
// ============================================================================

#[test]
fn emit_single_layer_single_entity_produces_move_commands() {
    let emitter = DefaultGCodeEmitter::new("1.0.0-test".to_string());

    // Create a 3-point path
    let points = vec![
        point3_with_width(0.0, 0.0, 0.2),
        point3_with_width(10.0, 0.0, 0.2),
        point3_with_width(10.0, 10.0, 0.2),
    ];
    let entity = print_entity_fixture(points, ExtrusionRole::OuterWall);
    let layer = layer_with_entity(0, 0.2, entity);
    let layer_irs = &[layer];

    let result = emitter.emit_gcode(layer_irs);

    assert!(
        result.is_ok(),
        "emit_gcode should succeed, got {:?}",
        result
    );
    let gcode_ir = result.unwrap();

    // The layer's four headers precede any motion, in canonical order.
    assert_raw_sequence(
        &gcode_ir,
        &[";LAYER_CHANGE", ";Z:0.2", ";HEIGHT:0.2", ";TYPE:Outer wall"],
    );
    let first_move_at = position_of(&gcode_ir, is_move).expect("a Move must be emitted");
    let type_label_at = position_of(&gcode_ir, |c| is_raw_eq(c, ";TYPE:Outer wall"))
        .expect("role label must be emitted");
    assert!(
        type_label_at < first_move_at,
        "layer headers must precede the first Move; got headers ending at {type_label_at}, \
         first Move at {first_move_at} in {:#?}",
        gcode_ir.commands
    );

    // One Move per path point, in path order, carrying the entity's role.
    let moves = moves(&gcode_ir);
    assert_eq!(
        moves.len(),
        3,
        "one Move per path point expected, got {:#?}",
        gcode_ir.commands
    );
    assert_move_at(moves[0], 0.0, 0.0, 0.2);
    assert_move_at(moves[1], 10.0, 0.0, 0.2);
    assert_move_at(moves[2], 10.0, 10.0, 0.2);
    match moves[0] {
        GCodeCommand::Move { role, .. } => assert_eq!(*role, ExtrusionRole::OuterWall),
        other => panic!("expected Move command, got {other:?}"),
    }
}

// ============================================================================
// Test 3: Multiple layers preserve Z-order
// ============================================================================

#[test]
fn emit_multiple_layers_preserves_z_order() {
    let emitter = DefaultGCodeEmitter::new("1.0.0-test".to_string());

    // Two layers at different Z heights
    let entity1 = print_entity_fixture(
        vec![point3_with_width(0.0, 0.0, 0.2)],
        ExtrusionRole::OuterWall,
    );
    let entity2 = print_entity_fixture(
        vec![point3_with_width(0.0, 0.0, 0.4)],
        ExtrusionRole::OuterWall,
    );
    let layer1 = layer_with_entity(0, 0.2, entity1);
    let layer2 = layer_with_entity(1, 0.4, entity2);
    let layer_irs = &[layer1, layer2];

    let result = emitter.emit_gcode(layer_irs);

    assert!(
        result.is_ok(),
        "emit_gcode should succeed, got {:?}",
        result
    );
    let gcode_ir = result.unwrap();

    // Two layers, one point each: two Moves, ascending in Z.
    let moves = moves(&gcode_ir);
    assert_eq!(
        moves.len(),
        2,
        "one Move per layer expected, got {:#?}",
        gcode_ir.commands
    );
    assert_move_at(moves[0], 0.0, 0.0, 0.2);
    assert_move_at(moves[1], 0.0, 0.0, 0.4);

    // Each layer announces itself, and the second layer's marker separates the
    // two Moves — the Z ordering is a property of the layer walk, not of where
    // the commands happen to land in the vector.
    let layer_changes = positions_of(&gcode_ir, |c| is_raw_eq(c, ";LAYER_CHANGE"));
    assert_eq!(
        layer_changes.len(),
        2,
        "one ;LAYER_CHANGE per emitting layer expected, got {:#?}",
        gcode_ir.commands
    );
    let move_positions = positions_of(&gcode_ir, is_move);
    assert!(
        layer_changes[0] < move_positions[0]
            && move_positions[0] < layer_changes[1]
            && layer_changes[1] < move_positions[1],
        "expected LAYER_CHANGE / Move / LAYER_CHANGE / Move interleaving; got \
         layer changes at {layer_changes:?} and moves at {move_positions:?} in {:#?}",
        gcode_ir.commands
    );

    // The role label is emitted once: both layers print the same role, so the
    // second layer must not re-announce it.
    assert_eq!(
        positions_of(&gcode_ir, |c| is_raw_eq(c, ";TYPE:Outer wall")).len(),
        1,
        "an unchanged role must not be re-announced across layers, got {:#?}",
        gcode_ir.commands
    );
}

// ============================================================================
// Test 4: ToolChange inserted at correct position
// ============================================================================

#[test]
fn emit_tool_change_at_correct_position() {
    let emitter = DefaultGCodeEmitter::new("1.0.0-test".to_string());

    // Layer with 3 entities and a tool change after entity 1
    let entity0 = print_entity_fixture_with_id(
        vec![point3_with_width(0.0, 0.0, 0.2)],
        ExtrusionRole::OuterWall,
        1,
    );
    let entity1 = print_entity_fixture_with_id(
        vec![point3_with_width(10.0, 0.0, 0.2)],
        ExtrusionRole::OuterWall,
        2,
    );
    let entity2 = print_entity_fixture_with_id(
        vec![point3_with_width(20.0, 0.0, 0.2)],
        ExtrusionRole::OuterWall,
        3,
    );
    let mut layer = layer_collection_fixture(0, 0.2);
    layer.ordered_entities = vec![entity0, entity1, entity2];
    layer.tool_changes = vec![ToolChange {
        after_entity_index: 1,
        from_tool: 0,
        to_tool: 1,
    }];

    let layer_irs = &[layer];

    let result = emitter.emit_gcode(layer_irs);

    assert!(
        result.is_ok(),
        "emit_gcode should succeed, got {:?}",
        result
    );
    let gcode_ir = result.unwrap();

    // The contract is the *position* of the tool change within the entity
    // stream: it lands after the second entity's Move (`after_entity_index: 1`)
    // and before the third's, and it resets the role label so the post-change
    // entity re-announces `;TYPE:` even though the role is unchanged.
    let tool_change_at = position_of(&gcode_ir, |c| matches!(c, GCodeCommand::ToolChange { .. }))
        .expect("a ToolChange must be emitted");
    match &gcode_ir.commands[tool_change_at] {
        GCodeCommand::ToolChange { from, to, .. } => {
            assert_eq!(*from, 0);
            assert_eq!(*to, 1);
        }
        other => panic!("expected ToolChange command, got {other:?}"),
    }

    let move_positions = positions_of(&gcode_ir, is_move);
    assert_eq!(
        move_positions.len(),
        3,
        "one Move per entity expected, got {:#?}",
        gcode_ir.commands
    );
    assert!(
        move_positions[1] < tool_change_at && tool_change_at < move_positions[2],
        "ToolChange with after_entity_index: 1 must fall between the second and \
         third entity's Moves; got moves at {move_positions:?}, tool change at \
         {tool_change_at} in {:#?}",
        gcode_ir.commands
    );

    let type_labels = positions_of(&gcode_ir, |c| is_raw_eq(c, ";TYPE:Outer wall"));
    assert_eq!(
        type_labels.len(),
        2,
        "a tool change must reset the role label, forcing a second ;TYPE, got {:#?}",
        gcode_ir.commands
    );
    assert!(
        tool_change_at < type_labels[1] && type_labels[1] < move_positions[2],
        "the re-announced ;TYPE must sit between the ToolChange and the next \
         Move; got tool change at {tool_change_at}, labels at {type_labels:?}, \
         moves at {move_positions:?} in {:#?}",
        gcode_ir.commands
    );
}

// ============================================================================
// Test 5: ZHop generates travel sequence
// ============================================================================

#[test]
fn emit_zhop_generates_travel_sequence() {
    let emitter = DefaultGCodeEmitter::new("1.0.0-test".to_string());

    // Layer with 2 entities and a Z hop after entity 0
    let entity0 = print_entity_fixture_with_id(
        vec![point3_with_width(0.0, 0.0, 0.2)],
        ExtrusionRole::OuterWall,
        1,
    );
    let entity1 = print_entity_fixture_with_id(
        vec![point3_with_width(10.0, 0.0, 0.2)],
        ExtrusionRole::OuterWall,
        2,
    );
    let mut layer = layer_collection_fixture(0, 0.2);
    layer.ordered_entities = vec![entity0, entity1];
    layer.z_hops = vec![ZHop {
        after_entity_index: 0,
        hop_height: 0.5,
    }];

    let layer_irs = &[layer];

    let result = emitter.emit_gcode(layer_irs);

    assert!(
        result.is_ok(),
        "emit_gcode should succeed, got {:?}",
        result
    );
    let gcode_ir = result.unwrap();

    // Should have: Move, Move(Z+0.5), Move(Z back to 0.2), Move (4 commands)
    // The Z-hop should lift to z=0.2+0.5=0.7, then return to z=0.2
    assert!(
        gcode_ir.commands.len() >= 3,
        "should produce at least 3 commands"
    );

    // Find the Z-hop moves (z > layer z)
    let z_hop_moves: Vec<_> = gcode_ir
        .commands
        .iter()
        .filter_map(|cmd| match cmd {
            GCodeCommand::Move { z: Some(z), .. } if *z > 0.25 => Some(*z),
            _ => None,
        })
        .collect();

    // Should have at least one move at the hopped height
    assert!(
        z_hop_moves.iter().any(|z| (*z - 0.7).abs() < 0.01),
        "should have a Z-hop to z=0.7, got {:?}",
        z_hop_moves
    );
}

// ============================================================================
// Test 6: PrintMetadata accumulates layer_count
// ============================================================================

#[test]
fn emit_metadata_accumulates_layer_count() {
    let emitter = DefaultGCodeEmitter::new("1.0.0-test".to_string());

    // 3 layers with geometry (empty layers are skipped, see emit_gcode)
    let layer_irs = &[
        layer_with_entity(
            0,
            0.2,
            print_entity_fixture(
                vec![
                    point3_with_width(0.0, 0.0, 0.2),
                    point3_with_width(1.0, 0.0, 0.2),
                ],
                ExtrusionRole::OuterWall,
            ),
        ),
        layer_with_entity(
            1,
            0.4,
            print_entity_fixture(
                vec![
                    point3_with_width(0.0, 0.0, 0.4),
                    point3_with_width(1.0, 0.0, 0.4),
                ],
                ExtrusionRole::OuterWall,
            ),
        ),
        layer_with_entity(
            2,
            0.6,
            print_entity_fixture(
                vec![
                    point3_with_width(0.0, 0.0, 0.6),
                    point3_with_width(1.0, 0.0, 0.6),
                ],
                ExtrusionRole::OuterWall,
            ),
        ),
    ];

    let result = emitter.emit_gcode(layer_irs);

    assert!(
        result.is_ok(),
        "emit_gcode should succeed, got {:?}",
        result
    );
    let gcode_ir = result.unwrap();

    assert_eq!(gcode_ir.metadata.layer_count, 3, "layer_count should be 3");
}

// ============================================================================
// Test 7: PrintMetadata accumulates filament_used_mm per tool
// ============================================================================

#[test]
fn emit_metadata_accumulates_filament_used_mm() {
    let emitter = DefaultGCodeEmitter::new("1.0.0-test".to_string());

    // Create entities with known extrusion amounts
    // E value is computed from path length * width * flow_factor
    let points = vec![
        point3_with_width(0.0, 0.0, 0.2),
        point3_with_width(10.0, 0.0, 0.2), // 10mm travel
    ];
    let entity = print_entity_fixture(points, ExtrusionRole::OuterWall);
    let layer = layer_with_entity(0, 0.2, entity);
    let layer_irs = &[layer];

    let result = emitter.emit_gcode(layer_irs);

    assert!(
        result.is_ok(),
        "emit_gcode should succeed, got {:?}",
        result
    );
    let gcode_ir = result.unwrap();

    // Should have at least one tool's filament usage
    assert!(
        !gcode_ir.metadata.filament_used_mm.is_empty(),
        "should track filament usage"
    );

    // Total filament used should be > 0 for extrusion moves
    let total_filament: f32 = gcode_ir.metadata.filament_used_mm.iter().sum();
    assert!(
        total_filament > 0.0,
        "filament_used_mm should be > 0 for extrusion moves"
    );
}

// ============================================================================
// Test 8: Serialize Move command
// ============================================================================

#[test]
fn serialize_move_command() {
    let serializer = DefaultGCodeSerializer::new();

    let gcode_ir = gcode_ir_fixture(vec![GCodeCommand::Move {
        x: Some(10.0),
        y: Some(20.0),
        z: Some(0.2),
        e: Some(1.5),
        f: Some(1200.0),
        role: ExtrusionRole::OuterWall,
    }]);

    let result = serializer.serialize_gcode(&gcode_ir);

    assert!(
        result.is_ok(),
        "serialize_gcode should succeed, got {:?}",
        result
    );
    let text = result.unwrap();

    // Should contain G1 with X Y Z E F
    assert!(text.contains("G1"), "should contain G1 command");
    assert!(text.contains("X10"), "should contain X10");
    assert!(text.contains("Y20"), "should contain Y20");
    assert!(text.contains("Z0.2"), "should contain Z0.2");
    assert!(text.contains("E1.5"), "should contain E1.5");
    assert!(text.contains("F1200"), "should contain F1200");
}

// ============================================================================
// Test 9: Serialize FanSpeed command
// ============================================================================

#[test]
fn serialize_fan_speed_command() {
    let serializer = DefaultGCodeSerializer::new();

    let gcode_ir = gcode_ir_fixture(vec![GCodeCommand::FanSpeed { value: 255 }]);

    let result = serializer.serialize_gcode(&gcode_ir);

    assert!(
        result.is_ok(),
        "serialize_gcode should succeed, got {:?}",
        result
    );
    let text = result.unwrap();

    // Should contain M106 S255
    assert!(text.contains("M106"), "should contain M106 command");
    assert!(text.contains("S255"), "should contain S255");
}

// ============================================================================
// Test 10: Serialize Temperature command (wait=false)
// ============================================================================

#[test]
fn serialize_temperature_command_no_wait() {
    let serializer = DefaultGCodeSerializer::new();

    let gcode_ir = gcode_ir_fixture(vec![GCodeCommand::Temperature {
        tool: 0,
        celsius: 200.0,
        wait: false,
    }]);

    let result = serializer.serialize_gcode(&gcode_ir);

    assert!(
        result.is_ok(),
        "serialize_gcode should succeed, got {:?}",
        result
    );
    let text = result.unwrap();

    // Should contain M104 (no wait)
    assert!(
        text.contains("M104"),
        "should contain M104 command for no-wait temperature"
    );
    assert!(text.contains("T0"), "should contain T0");
    assert!(text.contains("S200"), "should contain S200");
}

// ============================================================================
// Test 11: Serialize Temperature command (wait=true)
// ============================================================================

#[test]
fn serialize_temperature_command_with_wait() {
    let serializer = DefaultGCodeSerializer::new();

    let gcode_ir = gcode_ir_fixture(vec![GCodeCommand::Temperature {
        tool: 0,
        celsius: 200.0,
        wait: true,
    }]);

    let result = serializer.serialize_gcode(&gcode_ir);

    assert!(
        result.is_ok(),
        "serialize_gcode should succeed, got {:?}",
        result
    );
    let text = result.unwrap();

    // Should contain M109 (wait)
    assert!(
        text.contains("M109"),
        "should contain M109 command for wait temperature"
    );
    assert!(text.contains("T0"), "should contain T0");
    assert!(text.contains("S200"), "should contain S200");
}

// ============================================================================
// Test 12: Serialize ToolChange command
// ============================================================================

#[test]
fn serialize_tool_change_command() {
    let serializer = DefaultGCodeSerializer::new();

    let gcode_ir = gcode_ir_fixture(vec![GCodeCommand::ToolChange {
        after_entity_index: 0,
        from: 0,
        to: 1,
    }]);

    let result = serializer.serialize_gcode(&gcode_ir);

    assert!(
        result.is_ok(),
        "serialize_gcode should succeed, got {:?}",
        result
    );
    let text = result.unwrap();

    // Should contain T1
    assert!(text.contains("T1"), "should contain T1 tool change command");
}

// ============================================================================
// Test 12b: Serialize ToolChange with manual_filament_change (ticket 50 / P43)
// ============================================================================

#[test]
fn serialize_tool_change_with_manual_filament_change_emits_tag_line() {
    let serializer = DefaultGCodeSerializer::new().with_manual_filament_change(true);

    let gcode_ir = gcode_ir_fixture(vec![GCodeCommand::ToolChange {
        after_entity_index: 0,
        from: 0,
        to: 1,
    }]);

    let result = serializer.serialize_gcode(&gcode_ir);

    assert!(
        result.is_ok(),
        "serialize_gcode should succeed, got {:?}",
        result
    );
    let text = result.unwrap();

    // Canonical `GCodeWriter::toolchange_prefix` tag line verbatim.
    assert!(
        text.contains("; MANUAL_TOOL_CHANGE T1"),
        "should contain the manual tool-change tag line; got {text:?}"
    );
    assert!(
        !text.lines().any(|line| line.trim() == "T1"),
        "the bare T1 command must not appear alongside the tag line; got {text:?}"
    );
}

// ============================================================================
// Test 13: Serialize Comment command
// ============================================================================

#[test]
fn serialize_comment_command() {
    let serializer = DefaultGCodeSerializer::new();

    let gcode_ir = gcode_ir_fixture(vec![GCodeCommand::Comment {
        text: "layer 1".to_string(),
    }]);

    let result = serializer.serialize_gcode(&gcode_ir);

    assert!(
        result.is_ok(),
        "serialize_gcode should succeed, got {:?}",
        result
    );
    let text = result.unwrap();

    // Should contain ; layer 1
    assert!(
        text.contains("; layer 1"),
        "should contain comment with semicolon prefix"
    );
}

// ============================================================================
// Test 14: Serialize Raw command
// ============================================================================

#[test]
fn serialize_raw_command() {
    let serializer = DefaultGCodeSerializer::new();

    let gcode_ir = gcode_ir_fixture(vec![GCodeCommand::Raw {
        text: "G28 ; home".to_string(),
    }]);

    let result = serializer.serialize_gcode(&gcode_ir);

    assert!(
        result.is_ok(),
        "serialize_gcode should succeed, got {:?}",
        result
    );
    let text = result.unwrap();

    // Should contain raw text passthrough
    assert!(
        text.contains("G28 ; home"),
        "should contain raw text passthrough"
    );
}

// ============================================================================
// Test 15: Serialize Retract/Unretract commands
// ============================================================================

#[test]
fn serialize_retract_unretract_commands() {
    let serializer = DefaultGCodeSerializer::new();

    let gcode_ir = gcode_ir_fixture(vec![
        GCodeCommand::Retract {
            length: 0.8,
            speed: 2400.0,
            mode: RetractMode::Gcode,
        },
        GCodeCommand::Unretract {
            length: 0.8,
            speed: 2400.0,
            mode: RetractMode::Gcode,
        },
    ]);

    let result = serializer.serialize_gcode(&gcode_ir);

    assert!(
        result.is_ok(),
        "serialize_gcode should succeed, got {:?}",
        result
    );
    let text = result.unwrap();

    // Should contain G1 E-0.8 F2400 for retract
    assert!(text.contains("G1"), "should contain G1 command");
    assert!(
        text.contains("E-0.8") || text.contains("E-0.80"),
        "should contain E-0.8 for retract"
    );
    assert!(text.contains("F2400"), "should contain F2400");

    // Should also contain positive E for unretract
    assert!(
        text.contains("E0.8") || text.contains("E0.80"),
        "should contain E0.8 for unretract"
    );
}

#[test]
fn emit_inserts_comment_and_raw_annotations_after_anchor_entity() {
    use slicer_ir::{LayerAnnotation, LayerAnnotationKind};
    let entity = print_entity_fixture(
        vec![
            point3_with_width(0.0, 0.0, 0.2),
            point3_with_width(1.0, 0.0, 0.2),
        ],
        ExtrusionRole::OuterWall,
    );
    let mut layer = layer_with_entity(0, 0.2, entity);
    layer.annotations = vec![
        LayerAnnotation {
            after_entity_index: 0,
            kind: LayerAnnotationKind::Comment("hello".into()),
        },
        LayerAnnotation {
            after_entity_index: 0,
            kind: LayerAnnotationKind::Raw("M117 hi".into()),
        },
    ];

    let emitter = DefaultGCodeEmitter::new("test".into());
    let ir = emitter.emit_gcode(&[layer]).unwrap();

    // Find the indices of Comment and Raw â€” they must come AFTER all Move
    // commands for entity 0 (declaration order preserved).
    let last_move = ir
        .commands
        .iter()
        .rposition(|c| matches!(c, GCodeCommand::Move { .. }))
        .unwrap();
    let comment_idx = ir
        .commands
        .iter()
        .position(|c| matches!(c, GCodeCommand::Comment { text } if text == "hello"))
        .expect("comment emitted");
    let raw_idx = ir
        .commands
        .iter()
        .position(|c| matches!(c, GCodeCommand::Raw { text } if text == "M117 hi"))
        .expect("raw emitted");
    assert!(
        comment_idx > last_move,
        "comment must appear after the entity's moves"
    );
    assert!(
        raw_idx > comment_idx,
        "raw must appear after comment (declaration order)"
    );
}

#[test]
fn emit_preserves_tool_change_path_with_annotations_present() {
    use slicer_ir::{LayerAnnotation, LayerAnnotationKind};
    let entity = print_entity_fixture(
        vec![
            point3_with_width(0.0, 0.0, 0.2),
            point3_with_width(1.0, 0.0, 0.2),
        ],
        ExtrusionRole::OuterWall,
    );
    let mut layer = layer_with_entity(0, 0.2, entity);
    layer.tool_changes = vec![ToolChange {
        after_entity_index: 0,
        from_tool: 0,
        to_tool: 1,
    }];
    layer.annotations = vec![LayerAnnotation {
        after_entity_index: 0,
        kind: LayerAnnotationKind::Comment("post-tc".into()),
    }];

    let emitter = DefaultGCodeEmitter::new("test".into());
    let ir = emitter.emit_gcode(&[layer]).unwrap();

    let tc_idx = ir
        .commands
        .iter()
        .position(|c| matches!(c, GCodeCommand::ToolChange { .. }))
        .expect("tool change emitted");
    let comment_idx = ir
        .commands
        .iter()
        .position(|c| matches!(c, GCodeCommand::Comment { .. }))
        .expect("comment emitted");
    assert!(
        tc_idx < comment_idx,
        "tool-change comes before comment at same anchor"
    );
}

#[test]
fn emit_is_deterministic_with_annotations() {
    use slicer_ir::{LayerAnnotation, LayerAnnotationKind};
    let mk = || {
        let entity = print_entity_fixture(
            vec![
                point3_with_width(0.0, 0.0, 0.2),
                point3_with_width(1.0, 0.0, 0.2),
            ],
            ExtrusionRole::OuterWall,
        );
        let mut layer = layer_with_entity(0, 0.2, entity);
        layer.annotations = vec![
            LayerAnnotation {
                after_entity_index: 0,
                kind: LayerAnnotationKind::Comment("a".into()),
            },
            LayerAnnotation {
                after_entity_index: 0,
                kind: LayerAnnotationKind::Raw("b".into()),
            },
        ];
        layer
    };
    let emitter = DefaultGCodeEmitter::new("test".into());
    let r1 = emitter.emit_gcode(&[mk()]).unwrap();
    let r2 = emitter.emit_gcode(&[mk()]).unwrap();
    assert_eq!(r1.commands.len(), r2.commands.len());
    assert_eq!(r1, r2);
}

#[test]
fn emit_emits_trailing_annotations_on_nonempty_layer() {
    use slicer_ir::{LayerAnnotation, LayerAnnotationKind};
    // A layer must carry at least one move for OrcaSlicer's g-code preview to
    // register it as a layer (libvgcode collapses gap layers). Annotations are
    // still emitted on layers that have geometry.
    let mut layer = layer_with_entity(
        0,
        0.2,
        print_entity_fixture(
            vec![
                point3_with_width(0.0, 0.0, 0.2),
                point3_with_width(1.0, 0.0, 0.2),
            ],
            ExtrusionRole::OuterWall,
        ),
    );
    layer.annotations = vec![LayerAnnotation {
        after_entity_index: 0,
        kind: LayerAnnotationKind::Comment("only".into()),
    }];
    let emitter = DefaultGCodeEmitter::new("test".into());
    let ir = emitter.emit_gcode(&[layer]).unwrap();
    assert!(ir
        .commands
        .iter()
        .any(|c| matches!(c, GCodeCommand::Comment { text } if text == "only")));
}

// Regression test for the OrcaSlicer g-code preview bug: an empty layer
// (no moves) between two real layers must NOT be emitted. A `;LAYER_CHANGE`
// with no following extrusion/travel move leaves a gap in libvgcode's
// layer_id sequence; Layers::update only opens a new layer when
// `vertex.layer_id == m_items.size()`, so every layer after the gap
// collapses into the last real layer and becomes invisible in the preview
// (reported as "viewer only shows up to layer 6").
#[test]
fn skips_empty_layer_between_real_layers_without_gap() {
    let emitter = DefaultGCodeEmitter::new("1.0.0-test".to_string());

    fn real(z: f32) -> LayerCollectionIR {
        layer_with_entity(
            0,
            z,
            print_entity_fixture(
                vec![
                    point3_with_width(0.0, 0.0, z),
                    point3_with_width(1.0, 0.0, z),
                ],
                ExtrusionRole::OuterWall,
            ),
        )
    }

    // real @0.2, real @0.4, EMPTY @0.6, real @0.8, real @1.0
    let empty = layer_collection_fixture(2, 0.6);
    let layer_irs = &[real(0.2), real(0.4), empty, real(0.8), real(1.0)];

    let ir = emitter.emit_gcode(layer_irs).unwrap();

    // The empty layer must be dropped: 4 layers emitted, not 5.
    assert_eq!(ir.metadata.layer_count, 4, "empty layer must be skipped");

    // Every `;LAYER_CHANGE` must be immediately followed by a Move before the
    // next `;LAYER_CHANGE` (no gap that the viewer would collapse).
    let mut saw_layer_change = false;
    let mut layer_change_has_move = false;
    let mut all_layer_changes_have_moves = true;
    for cmd in &ir.commands {
        match cmd {
            GCodeCommand::Raw { text } if text == ";LAYER_CHANGE" => {
                if saw_layer_change && !layer_change_has_move {
                    all_layer_changes_have_moves = false;
                }
                saw_layer_change = true;
                layer_change_has_move = false;
            }
            GCodeCommand::Move { .. } if saw_layer_change => {
                layer_change_has_move = true;
            }
            _ => {}
        }
    }
    if saw_layer_change && !layer_change_has_move {
        all_layer_changes_have_moves = false;
    }
    assert!(
        all_layer_changes_have_moves,
        "every ;LAYER_CHANGE must be followed by a Move (no viewer gap)"
    );
}

#[test]
fn locked_paths_bypass_simplification_and_min_segment() {
    let emitter = DefaultGCodeEmitter::new("1.0.0-test".to_string());
    let points = vec![
        point3_with_width(0.0, 0.0, 0.2),
        point3_with_width(0.001, 0.0, 0.2),
        point3_with_width(0.002, 0.0, 0.2),
        point3_with_width(1.0, 0.0, 0.2),
        point3_with_width(2.0, 0.0, 0.2),
    ];
    let layer = layer_with_entity(
        0,
        0.2,
        print_entity_fixture_with_order_lock(points, ExtrusionRole::SparseInfill, Some(7)),
    );

    let gcode_ir = emitter.emit_gcode(&[layer]).unwrap();
    let emitted_moves = moves(&gcode_ir);

    assert_eq!(
        emitted_moves.len(),
        5,
        "locked paths must retain every authored point"
    );
    for (command, (x, y)) in emitted_moves.iter().zip([
        (0.0, 0.0),
        (0.001, 0.0),
        (0.002, 0.0),
        (1.0, 0.0),
        (2.0, 0.0),
    ]) {
        assert_move_at(command, x, y, 0.2);
    }
}

#[test]
fn all_none_locks_neutrality() {
    let emitter = DefaultGCodeEmitter::new("1.0.0-test".to_string());
    let entity = print_entity_fixture(
        vec![
            point3_with_width(0.0, 0.0, 0.2),
            point3_with_width(1.0, 0.0, 0.2),
            point3_with_width(2.0, 0.0, 0.2),
        ],
        ExtrusionRole::SparseInfill,
    );
    assert_eq!(entity.path.order_lock, None);

    let gcode_ir = emitter
        .emit_gcode(&[layer_with_entity(0, 0.2, entity)])
        .unwrap();
    let emitted_moves = moves(&gcode_ir);

    assert_eq!(emitted_moves.len(), 2);
    assert_move_at(emitted_moves[0], 0.0, 0.0, 0.2);
    assert_move_at(emitted_moves[1], 2.0, 0.0, 0.2);
    assert_eq!(
        gcode_ir
            .commands
            .iter()
            .filter(|command| matches!(command, GCodeCommand::Raw { text } if text == ";TYPE:Sparse infill"))
            .count(),
        1
    );
}

// ============================================================================
// Orca GCode Emission Contract Tests (TASK-119 / TASK-119a / TASK-119b)
// ============================================================================
//
// These tests define the canonical OrcaSlicer GCode emission contract.
// Each test is a TDD red stub: it will fail with a concrete assertion once
// the emitting logic is implemented, and pass once the contract is fulfilled.
//
// Acceptance criteria (packet: 11_orca-gcode-emission-contract):
// - LayerChange / Z / Height headers emitted before first move of each layer
// - Role-boundary ;TYPE: labels emitted at contiguous role transitions
// - Seam-started wall loops preserved (no travel prepended that shifts loop start)
// - Retract/unretract/travel/Z-hop in canonical Orca order
// - Absent roles and retract decisions produce no fabricated lines

#[test]
fn emits_orca_layer_headers_before_first_extrusion() {
    // Given two consecutive LayerCollectionIR entries with global_layer_index=7, z=1.4
    // and global_layer_index=8, z=1.6, when DefaultGCodeEmitter + DefaultGCodeSerializer
    // emit text, then the first layer block begins with exactly ;LAYER_CHANGE,
    // ;Z:1.4, and ;HEIGHT:0.2 in that order before the first emitted G1 line for layer 7.

    let emitter = DefaultGCodeEmitter::new("1.0.0-test".to_string());
    let serializer = DefaultGCodeSerializer::new();

    // Two consecutive layers
    let entity7 = print_entity_fixture(
        vec![point3_with_width(0.0, 0.0, 1.4)],
        ExtrusionRole::OuterWall,
    );
    let layer7 = layer_with_entity(7, 1.4, entity7);

    let entity8 = print_entity_fixture(
        vec![point3_with_width(0.0, 0.0, 1.6)],
        ExtrusionRole::OuterWall,
    );
    let layer8 = layer_with_entity(8, 1.6, entity8);

    let layer_irs = &[layer7, layer8];
    let gcode_ir = emitter.emit_gcode(layer_irs).unwrap();
    let text = serializer.serialize_gcode(&gcode_ir).unwrap();

    let lines: Vec<&str> = text.lines().collect();

    // Find the first G1 line for layer 7
    let first_g1_idx = lines
        .iter()
        .position(|l| l.starts_with("G1"))
        .expect("should have a G1 line");

    // Layer-change header lines must appear BEFORE the first G1
    let header_lines = &lines[..first_g1_idx];
    let header_text = header_lines.join("\n");

    assert!(
        header_text.contains(";LAYER_CHANGE"),
        "missing ;LAYER_CHANGE before first G1 for layer 7"
    );
    assert!(
        header_text.contains(";Z:1.4"),
        "missing ;Z:1.4 before first G1 for layer 7"
    );
    assert!(
        header_text.contains(";HEIGHT:0.2"),
        "missing ;HEIGHT:0.2 (z delta 1.6 - 1.4) before first G1 for layer 7"
    );

    // Headers must appear in canonical order: ;LAYER_CHANGE, ;Z:, ;HEIGHT:
    let lc_idx = header_text.find(";LAYER_CHANGE").unwrap();
    let z_idx = header_text.find(";Z:1.4").unwrap();
    let h_idx = header_text.find(";HEIGHT:0.2").unwrap();
    assert!(
        lc_idx < z_idx && z_idx < h_idx,
        "header order must be ;LAYER_CHANGE, ;Z:, ;HEIGHT:, got: {:?}",
        header_lines
    );
}

#[test]
fn emits_orca_type_comments_at_role_boundaries() {
    // Given one emitted layer whose ordered_entities[*].path.role sequence crosses
    // OuterWall -> TopSolidInfill -> SparseInfill -> SupportMaterial -> SupportInterface
    // -> Skirt -> WipeTower, when the host serializes, then it inserts role-boundary
    // comments with exact labels at the first command of each contiguous role block
    // and never duplicates a label inside the same block.

    let emitter = DefaultGCodeEmitter::new("1.0.0-test".to_string());
    let serializer = DefaultGCodeSerializer::new();

    // Build a layer with one entity per role, no interspersed travel
    let entity_outer = print_entity_fixture_with_id(
        vec![
            point3_with_width(0.0, 0.0, 0.2),
            point3_with_width(1.0, 0.0, 0.2),
        ],
        ExtrusionRole::OuterWall,
        1,
    );
    let entity_top = print_entity_fixture_with_id(
        vec![
            point3_with_width(1.0, 0.0, 0.2),
            point3_with_width(2.0, 0.0, 0.2),
        ],
        ExtrusionRole::TopSolidInfill,
        2,
    );
    let entity_sparse = print_entity_fixture_with_id(
        vec![
            point3_with_width(2.0, 0.0, 0.2),
            point3_with_width(3.0, 0.0, 0.2),
        ],
        ExtrusionRole::SparseInfill,
        3,
    );
    let entity_support = print_entity_fixture_with_id(
        vec![
            point3_with_width(3.0, 0.0, 0.2),
            point3_with_width(4.0, 0.0, 0.2),
        ],
        ExtrusionRole::SupportMaterial,
        4,
    );
    let entity_supp_iface = print_entity_fixture_with_id(
        vec![
            point3_with_width(4.0, 0.0, 0.2),
            point3_with_width(5.0, 0.0, 0.2),
        ],
        ExtrusionRole::SupportInterface,
        5,
    );
    let entity_skirt = print_entity_fixture_with_id(
        vec![
            point3_with_width(5.0, 0.0, 0.2),
            point3_with_width(6.0, 0.0, 0.2),
        ],
        ExtrusionRole::Skirt,
        6,
    );
    let entity_brim = print_entity_fixture_with_id(
        vec![
            point3_with_width(6.0, 0.0, 0.2),
            point3_with_width(7.0, 0.0, 0.2),
        ],
        ExtrusionRole::Brim,
        7,
    );
    let entity_wipe = print_entity_fixture_with_id(
        vec![
            point3_with_width(7.0, 0.0, 0.2),
            point3_with_width(8.0, 0.0, 0.2),
        ],
        ExtrusionRole::PrimeTower,
        8,
    );

    let mut layer = layer_collection_fixture(0, 0.2);
    layer.ordered_entities = vec![
        entity_outer,
        entity_top,
        entity_sparse,
        entity_support,
        entity_supp_iface,
        entity_skirt,
        entity_brim,
        entity_wipe,
    ];

    let gcode_ir = emitter.emit_gcode(&[layer]).unwrap();
    let text = serializer.serialize_gcode(&gcode_ir).unwrap();

    // Each role must emit exactly one ;TYPE: label (no duplicates within a contiguous block)
    assert!(
        text.contains(";TYPE:Outer wall"),
        "missing ;TYPE:Outer wall for OuterWall"
    );
    assert!(
        text.contains(";TYPE:Top surface"),
        "missing ;TYPE:Top surface for TopSolidInfill"
    );
    assert!(
        text.contains(";TYPE:Sparse infill"),
        "missing ;TYPE:Sparse infill for SparseInfill"
    );
    assert!(
        text.contains(";TYPE:Support"),
        "missing ;TYPE:Support for SupportMaterial"
    );
    assert!(
        text.contains(";TYPE:Support interface"),
        "missing ;TYPE:Support interface for SupportInterface"
    );
    assert!(
        text.contains(";TYPE:Skirt"),
        "missing ;TYPE:Skirt for Skirt"
    );
    assert!(text.contains(";TYPE:Brim"), "missing ;TYPE:Brim for Brim");
    assert!(
        text.contains(";TYPE:Prime tower"),
        "missing ;TYPE:Prime tower for PrimeTower"
    );

    // No role label should appear more than once (use line-based matching to avoid
    // substring collisions: ";TYPE:Support" is a prefix of ";TYPE:Support interface")
    let type_labels = [
        ";TYPE:Outer wall",
        ";TYPE:Top surface",
        ";TYPE:Sparse infill",
        ";TYPE:Support",
        ";TYPE:Support interface",
        ";TYPE:Skirt",
        ";TYPE:Brim",
        ";TYPE:Prime tower",
    ];
    let lines: Vec<&str> = text.lines().collect();
    for label in type_labels {
        let count = lines.iter().filter(|l| l.to_string() == label).count();
        assert_eq!(
            count, 1,
            "label '{}' should appear exactly once, found {}",
            label, count
        );
    }
}

#[test]
fn preserves_seam_started_wall_loop_order_in_output() {
    // Given a wall-loop entity whose first Point3WithWidth is already the resolved
    // seam start (20.0, 10.0, 0.2), when the host serializes that wall loop, then
    // the first extruding move for that loop is emitted at X20 Y10 Z0.2 and the
    // emit path does not prepend a travel-only move that changes the loop start point.

    let emitter = DefaultGCodeEmitter::new("1.0.0-test".to_string());
    let serializer = DefaultGCodeSerializer::new();

    // First point of the wall loop is already the seam start (20.0, 10.0, 0.2)
    let seam_x = 20.0;
    let seam_y = 10.0;
    let seam_z = 0.2;
    let points = vec![
        point3_with_width(seam_x, seam_y, seam_z), // seam start
        point3_with_width(seam_x + 1.0, seam_y, seam_z), // second point
        point3_with_width(seam_x + 1.0, seam_y + 1.0, seam_z),
    ];
    let entity = print_entity_fixture(points, ExtrusionRole::OuterWall);
    let layer = layer_with_entity(0, seam_z, entity);

    let gcode_ir = emitter.emit_gcode(&[layer]).unwrap();
    let text = serializer.serialize_gcode(&gcode_ir).unwrap();

    let lines: Vec<&str> = text.lines().collect();

    // Find the first G1 line that has X and Y (extruding move)
    let first_extrude_idx = lines
        .iter()
        .position(|l| l.starts_with("G1") && (l.contains("X20") || l.contains("X 20")));
    assert!(
        first_extrude_idx.is_some(),
        "should find an extruding G1 with X20, got:\n{}",
        text
    );
    let first_extrude = lines[first_extrude_idx.unwrap()];

    // First extruding move must be AT the seam start coordinates
    assert!(
        first_extrude.contains(&format!("X{}", seam_x))
            && first_extrude.contains(&format!("Y{}", seam_y)),
        "first extruding move should be at seam start ({}, {}), got: {}",
        seam_x,
        seam_y,
        first_extrude
    );

    // No travel-only line with X20 Y10 should appear BEFORE the first extruding G1
    // (travel lines have no E, extruding lines do)
    let travel_with_seam_start: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(idx, l)| {
            let line_idx = *idx;
            l.starts_with("G1")
                && (l.contains(&format!("X{}", seam_x)) || l.contains(&format!("Y{}", seam_y)))
                && !l.contains('E')
                && line_idx < first_extrude_idx.unwrap()
        })
        .map(|(idx, _)| idx)
        .collect();

    assert!(
        travel_with_seam_start.is_empty(),
        "no travel-only move should prepend the seam-started loop, violating lines: {:?}",
        travel_with_seam_start
    );
}

#[test]
fn serializes_retract_travel_and_z_hop_in_canonical_order() {
    // Given a postpass command sequence containing Retract {length: 0.8, speed: 1800.0},
    // one travel move with no E, one Z-hop up to 0.6, one Z-hop return to 0.4, and
    // Unretract {length: 0.8, speed: 1800.0}, when the final text is serialized, then
    // it contains G1 E-0.8 F1800, hop-up G1 Z0.6, XY travel without E, hop-down G1 Z0.4,
    // and G1 E0.8 F1800 in that exact order.

    let serializer = DefaultGCodeSerializer::new();

    // Build a GCodeIR with the Orca-canonical order: retract -> hop-up (Z-only,
    // no XY) -> travel (XY, no E) -> hop-down (Z-only) -> unretract
    let commands = vec![
        GCodeCommand::Retract {
            length: 0.8,
            speed: 1800.0,
            mode: RetractMode::Gcode,
        },
        GCodeCommand::Move {
            x: None,
            y: None,
            z: Some(0.6),
            e: None,
            f: None,
            role: ExtrusionRole::Custom("Travel".to_string()),
        },
        GCodeCommand::Move {
            x: Some(50.0),
            y: Some(50.0),
            z: Some(0.4),
            e: None,
            f: None,
            role: ExtrusionRole::Custom("Travel".to_string()),
        },
        GCodeCommand::Move {
            x: None,
            y: None,
            z: Some(0.4),
            e: None,
            f: None,
            role: ExtrusionRole::Custom("Travel".to_string()),
        },
        GCodeCommand::Unretract {
            length: 0.8,
            speed: 1800.0,
            mode: RetractMode::Gcode,
        },
    ];

    let gcode_ir = gcode_ir_fixture(commands);
    let text = serializer.serialize_gcode(&gcode_ir).unwrap();
    let lines: Vec<&str> = text.lines().collect();

    // Find indices of key lines
    let retract_idx = lines
        .iter()
        .position(|l| l.contains("E-0.8"))
        .expect("should have retract E-0.8");
    let hop_up_idx = lines
        .iter()
        .position(|l| l.contains("Z0.6") && !l.contains("X"))
        .expect("should have hop-up Z0.6");
    let travel_idx = lines
        .iter()
        .position(|l| l.contains("X50") || l.contains("X 50"))
        .expect("should have XY travel");
    let hop_down_idx = lines
        .iter()
        .position(|l| l.contains("Z0.4") && !l.contains("X"))
        .expect("should have hop-down Z0.4");
    let unretract_idx = lines
        .iter()
        .position(|l| l.contains("E0.8"))
        .expect("should have unretract E0.8");

    // Canonical order: retract BEFORE hop-up, hop-up BEFORE travel-without-E,
    // travel BEFORE hop-down, hop-down BEFORE unretract
    assert!(retract_idx < hop_up_idx, "retract must come before hop-up");
    assert!(hop_up_idx < travel_idx, "hop-up must come before travel");
    assert!(
        travel_idx < hop_down_idx,
        "travel must come before hop-down"
    );
    assert!(
        hop_down_idx < unretract_idx,
        "hop-down must come before unretract"
    );
}

#[test]
fn omits_absent_role_labels_and_retraction_lines() {
    // Given a layer whose entities contain only OuterWall and SparseInfill roles
    // and whose postpass queue contains no retracts, unretracts, or support entities,
    // when the host serializes, then the output contains no ;TYPE:Support,
    // no ;TYPE:Support interface, no ;TYPE:Skirt, no ;TYPE:Prime tower,
    // and no retract line matching G1 E-.

    let emitter = DefaultGCodeEmitter::new("1.0.0-test".to_string());
    let serializer = DefaultGCodeSerializer::new();

    // Only OuterWall + SparseInfill â€” no support, skirt, wipe/prime tower
    let entity_outer = print_entity_fixture_with_id(
        vec![
            point3_with_width(0.0, 0.0, 0.2),
            point3_with_width(1.0, 0.0, 0.2),
        ],
        ExtrusionRole::OuterWall,
        1,
    );
    let entity_sparse = print_entity_fixture_with_id(
        vec![
            point3_with_width(1.0, 0.0, 0.2),
            point3_with_width(2.0, 0.0, 0.2),
        ],
        ExtrusionRole::SparseInfill,
        2,
    );

    let mut layer = layer_collection_fixture(0, 0.2);
    layer.ordered_entities = vec![entity_outer, entity_sparse];
    // No tool_changes, no z_hops â€” those are the only source of retract/unretract

    let gcode_ir = emitter.emit_gcode(&[layer]).unwrap();
    let text = serializer.serialize_gcode(&gcode_ir).unwrap();

    // Absent roles must not appear
    assert!(
        !text.contains(";TYPE:Support"),
        "must not fabricate ;TYPE:Support when no SupportMaterial entity exists"
    );
    assert!(
        !text.contains(";TYPE:Support interface"),
        "must not fabricate ;TYPE:Support interface"
    );
    assert!(
        !text.contains(";TYPE:Skirt"),
        "must not fabricate ;TYPE:Skirt"
    );
    assert!(
        !text.contains(";TYPE:Prime tower"),
        "must not fabricate ;TYPE:Prime tower"
    );
    assert!(
        !text.contains(";TYPE:Wipe"),
        "must not fabricate ;TYPE:Wipe tower"
    );

    // No retract lines when no retract was queued
    assert!(
        !text.contains("E-"),
        "must not emit retract lines when no retract was queued"
    );
}

// ============================================================================
// AC-5 (packet 34): Per-command retract-mode dispatch in DefaultGCodeSerializer
// ============================================================================

#[test]
fn gcode_emit_dispatches_per_command_retract_mode() {
    // A synthetic GCodeIR containing one Retract { mode: Gcode, .. } followed by
    // one Retract { mode: Firmware, .. } must produce exactly:
    //   - one `G1 E-...` line (G-code-mode branch)
    //   - one `G10` line (firmware-mode branch)
    // in that order, with no cross-mode bleed.
    let serializer = DefaultGCodeSerializer::new();

    let gcode_ir = gcode_ir_fixture(vec![
        GCodeCommand::Retract {
            length: 0.8,
            speed: 1800.0,
            mode: RetractMode::Gcode,
        },
        GCodeCommand::Retract {
            length: 0.8,
            speed: 1800.0,
            mode: RetractMode::Firmware,
        },
    ]);

    let text = serializer
        .serialize_gcode(&gcode_ir)
        .expect("serialize_gcode should succeed");
    let lines: Vec<&str> = text.lines().collect();

    let g1_eneg_lines: Vec<(usize, &&str)> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.starts_with("G1 E-"))
        .collect();
    let g10_lines: Vec<(usize, &&str)> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.trim() == "G10")
        .collect();

    assert_eq!(
        g1_eneg_lines.len(),
        1,
        "expected exactly one `G1 E-` line, got {}: {:?}",
        g1_eneg_lines.len(),
        lines
    );
    assert_eq!(
        g10_lines.len(),
        1,
        "expected exactly one `G10` line, got {}: {:?}",
        g10_lines.len(),
        lines
    );

    let g1_idx = g1_eneg_lines[0].0;
    let g10_idx = g10_lines[0].0;
    assert!(
        g1_idx < g10_idx,
        "expected `G1 E-` (idx {}) to precede `G10` (idx {}): {:?}",
        g1_idx,
        g10_idx,
        lines
    );

    // No cross-mode bleed: the firmware-mode line must be EXACTLY `G10`
    // (no parameters, no comments, no trailing whitespace) and the G-code-mode
    // line must not be a bare `G10`.
    assert_eq!(
        *g10_lines[0].1, "G10",
        "firmware-mode retract must be exactly `G10`, got {:?}",
        g10_lines[0].1
    );
    // No additional retract-style lines (no extra `G1 E-`, no extra `G10`/`G11`).
    let total_retractish = lines
        .iter()
        .filter(|l| l.starts_with("G1 E-") || l.trim() == "G10" || l.trim() == "G11")
        .count();
    assert_eq!(
        total_retractish, 2,
        "expected exactly 2 retract-related lines, got {}: {:?}",
        total_retractish, lines
    );
}

// ============================================================================
// Cross-layer tool reset: T0 default must be re-emitted when layer N+1 starts
// with the default tool after layer N ended on a painted tool.
// ============================================================================

fn entity_with_region_id(id: u64) -> PrintEntity {
    PrintEntity {
        entity_id: 1,
        path: ExtrusionPath3D {
            points: vec![point3_with_width(0.0, 0.0, 0.0)],
            ..extrusion_path3d_base(ExtrusionRole::OuterWall)
        },
        role: ExtrusionRole::OuterWall,
        tool_index: id as u32,
        region_key: RegionKey {
            global_layer_index: 0,
            object_id: ObjectId::from("test-object"),
            region_id: id,
            variant_chain: Vec::new(),
        },
        ..print_entity_base(ExtrusionRole::OuterWall)
    }
}

#[test]
fn layer_boundary_emits_t0_when_returning_to_default_tool() {
    // Layer 0: ends on tool 2 (painted region). Layer 1: first entity is
    // tool 0 (unpainted body). Without the cross-layer reset, layer 1
    // silently inherits T2 and the body is extruded with the wrong filament.
    let layer0 = LayerCollectionIR {
        global_layer_index: 0,
        z: 0.2,
        ordered_entities: vec![entity_with_region_id(2)],
        ..Default::default()
    };
    let layer1 = LayerCollectionIR {
        global_layer_index: 1,
        z: 0.4,
        ordered_entities: vec![entity_with_region_id(0)],
        ..Default::default()
    };

    let emitter = DefaultGCodeEmitter::new("1.0.0-test".to_string());
    let result = emitter.emit_gcode(&[layer0, layer1]).expect("emit_gcode");

    let tool_changes: Vec<(u32, u32)> = result
        .commands
        .iter()
        .filter_map(|cmd| match cmd {
            GCodeCommand::ToolChange { from, to, .. } => Some((*from, *to)),
            _ => None,
        })
        .collect();
    // Layer 0 starts on T0 (initial), switches implicitly to T2 (no entry
    // before first entity needed because current_tool=0 already, but the
    // first entity's region_id=2 triggers our cross-layer reset which on
    // layer 0 is technically the first-entity reset). Layer 1's first
    // entity is T0, so a 2â†’0 transition must appear.
    assert!(
        tool_changes.contains(&(0, 2)),
        "expected initial 0â†’2 transition at layer 0 start, got {:?}",
        tool_changes,
    );
    assert!(
        tool_changes.contains(&(2, 0)),
        "expected 2â†’0 transition at layer-1 boundary so the unpainted body \
         uses the default extruder, got {:?}",
        tool_changes,
    );
}

#[test]
fn layer_boundary_no_redundant_tool_change_when_tool_unchanged() {
    // Both layers start on tool 1: no cross-layer ToolChange should appear,
    // even though current_tool initially defaults to 0 (the very first
    // layer's first entity legitimately triggers 0â†’1; the second layer must
    // NOT trigger 1â†’1).
    let layer0 = LayerCollectionIR {
        global_layer_index: 0,
        z: 0.2,
        ordered_entities: vec![entity_with_region_id(1)],
        ..Default::default()
    };
    let layer1 = LayerCollectionIR {
        global_layer_index: 1,
        z: 0.4,
        ordered_entities: vec![entity_with_region_id(1)],
        ..Default::default()
    };

    let emitter = DefaultGCodeEmitter::new("1.0.0-test".to_string());
    let result = emitter.emit_gcode(&[layer0, layer1]).expect("emit_gcode");

    let tool_changes: Vec<(u32, u32)> = result
        .commands
        .iter()
        .filter_map(|cmd| match cmd {
            GCodeCommand::ToolChange { from, to, .. } => Some((*from, *to)),
            _ => None,
        })
        .collect();
    assert_eq!(
        tool_changes,
        vec![(0, 1)],
        "only the layer-0 initial transition 0â†’1 should fire; layer 1 is \
         already on T1, so no redundant tool change should be emitted",
    );
}

// ============================================================================
// Regression (RC5): volumetric E = length × width × layer_height / filament_area
//
// Guards against the historical bug where the emitter computed
// `E = distance × width × flow_factor`, omitting the layer-height and
// filament-cross-section terms. That produced ~12–22× over-extrusion
// (filament E/mm ≈ 0.4–0.7 instead of OrcaSlicer's ~0.033 for a 0.4 mm wall
// at 0.2 mm layers). See handoff RC5 / G5.
// ============================================================================

#[test]
fn emit_e_uses_volumetric_flow_formula() {
    // Single straight 10 mm horizontal extrusion at z = 0.2 (first layer uses
    // the 0.2 mm default height), width 0.4 mm, flow_factor 1.0.
    let p0 = Point3WithWidth {
        x: 0.0,
        y: 0.0,
        z: 0.2,
        width: 0.4,
        flow_factor: 1.0,
        ..Default::default()
    };
    let p1 = Point3WithWidth {
        x: 10.0,
        y: 0.0,
        z: 0.2,
        width: 0.4,
        flow_factor: 1.0,
        ..Default::default()
    };
    let entity = print_entity_fixture(vec![p0, p1], ExtrusionRole::OuterWall);
    let layer = layer_with_entity(0, 0.2, entity);

    let emitter = DefaultGCodeEmitter::new("1.0.0-test".to_string());
    let gcode_ir = emitter
        .emit_gcode(&[layer])
        .expect("emit_gcode must succeed");

    let total_e: f32 = gcode_ir.metadata.filament_used_mm.iter().sum();

    // Expected: V = length × width × height = 10 × 0.4 × 0.2 = 0.8 mm³.
    // E = V / filament_area, filament_area = π·(1.75/2)² ≈ 2.405 mm².
    let filament_area = std::f32::consts::PI * (1.75 / 2.0_f32).powi(2);
    let expected_e = 10.0 * 0.4 * 0.2 / filament_area; // ≈ 0.3326 mm

    assert!(
        (total_e - expected_e).abs() < 1e-4,
        "volumetric E mismatch: got {total_e:.5} mm, expected {expected_e:.5} mm \
         (length×width×height/filament_area). A value ~12× larger (~{:.4}) indicates \
         the layer-height/filament-area terms are missing.",
        10.0 * 0.4_f32, // the old buggy value
    );

    // E/mm of XY path must be in OrcaSlicer's plausible range (~0.033 for a
    // 0.4 mm × 0.2 mm line), never the ~0.4 of the old formula.
    let e_per_mm = total_e / 10.0;
    assert!(
        e_per_mm < 0.1,
        "E/mm {e_per_mm:.4} is implausibly high (over-extrusion regression)"
    );
}

#[test]
fn offgrid_pass_height_delta_matches_recorded_verdict() {
    // Behaviour lock for packet 239c (support-layer-height-producer) Step 5
    // measurement record (docs/07_implementation_status.md TASK-519,
    // measured 2026-08-30): three two-point extrusion rows at Z = 0.2 / 0.35 /
    // 0.4 mm, distance 10 mm, width 0.4 mm, flow 1.0, filament Ø 1.75 mm. The
    // off-grid pass (0.35 − 0.2 = 0.15 mm plane delta) and the following-object
    // pass (0.4 − 0.35 = 0.05 mm plane delta) both had |h_applied − plane_delta|
    // ≤ 1e-6, so verdict = CONSISTENT — the emitter applies its own row-Z gap
    // height term. If this fails, the emitter's height term has been changed.
    let row_points = |z: f32| {
        vec![
            Point3WithWidth {
                x: 0.0,
                y: 0.0,
                z,
                width: 0.4,
                flow_factor: 1.0,
                ..Default::default()
            },
            Point3WithWidth {
                x: 10.0,
                y: 0.0,
                z,
                width: 0.4,
                flow_factor: 1.0,
                ..Default::default()
            },
        ]
    };
    let layers: Vec<LayerCollectionIR> = [0.2_f32, 0.35, 0.4]
        .into_iter()
        .enumerate()
        .map(|(i, z)| {
            layer_with_entity(
                i as u32,
                z,
                print_entity_fixture(row_points(z), ExtrusionRole::OuterWall),
            )
        })
        .collect();

    let emitter = DefaultGCodeEmitter::new("1.0.0-test".to_string());
    let gcode_ir = emitter
        .emit_gcode(&layers)
        .expect("emit_gcode must succeed");

    // Emitted E is cumulative (absolute). Each two-point row produces exactly
    // one extrusion Move (first point e_delta == 0 → e: None); collect the
    // cumulative E per row in emission order.
    let cumulative_e: Vec<f32> = gcode_ir
        .commands
        .iter()
        .filter_map(|cmd| match cmd {
            GCodeCommand::Move { e: Some(e), .. } => Some(*e),
            _ => None,
        })
        .collect();
    assert_eq!(
        cumulative_e.len(),
        3,
        "expected exactly one cumulative E per extrusion row, got {:?}",
        cumulative_e,
    );

    // Per-pass applied height: h = E_increment × filament_area / (distance × width).
    let filament_area = std::f32::consts::PI * (1.75 / 2.0_f32).powi(2);
    let dist_width = 10.0 * 0.4_f32;
    let increment = |cum: &[f32], idx: usize| cum[idx] - cum[idx - 1];
    let h_offgrid = increment(&cumulative_e, 1) * filament_area / dist_width;
    let h_object = increment(&cumulative_e, 2) * filament_area / dist_width;

    assert!(
        (h_offgrid - 0.15).abs() <= 1e-6,
        "recorded verdict CONSISTENT (docs/07 TASK-519, 2026-08-30): off-grid \
         applied height {h_offgrid} mm vs declared plane delta 0.15 mm — emitter \
         applies its own row-Z gap height term, no mis-scale; assert-only lock, \
         no emitter change authorized",
    );
    assert!(
        (h_object - 0.05).abs() <= 1e-6,
        "recorded verdict CONSISTENT (docs/07 TASK-519, 2026-08-30): \
         following-object applied height {h_object} mm vs declared plane delta \
         0.05 mm — emitter applies its own row-Z gap height term, no mis-scale; \
         assert-only lock, no emitter change authorized",
    );
}

#[test]
fn coarse_pass_height_delta_matches_recorded_verdict() {
    // Behaviour lock for packet 239d (support-coarse-floating-planes) Step 6
    // measurement record (docs/07_implementation_status.md TASK-527,
    // measured 2026-09-02): three two-point extrusion rows at Z = 0.2 / 0.65 /
    // 0.75 mm, distance 10 mm, width 0.4 mm, flow 1.0, filament Ø 1.75 mm.
    let row_points = |z: f32| {
        vec![
            Point3WithWidth {
                x: 0.0,
                y: 0.0,
                z,
                width: 0.4,
                flow_factor: 1.0,
                ..Default::default()
            },
            Point3WithWidth {
                x: 10.0,
                y: 0.0,
                z,
                width: 0.4,
                flow_factor: 1.0,
                ..Default::default()
            },
        ]
    };
    let layers: Vec<LayerCollectionIR> = [0.2_f32, 0.65, 0.75]
        .into_iter()
        .enumerate()
        .map(|(i, z)| {
            layer_with_entity(
                i as u32,
                z,
                print_entity_fixture(row_points(z), ExtrusionRole::OuterWall),
            )
        })
        .collect();

    let emitter = DefaultGCodeEmitter::new("1.0.0-test".to_string());
    let gcode_ir = emitter
        .emit_gcode(&layers)
        .expect("emit_gcode must succeed");

    let cumulative_e: Vec<f32> = gcode_ir
        .commands
        .iter()
        .filter_map(|cmd| match cmd {
            GCodeCommand::Move { e: Some(e), .. } => Some(*e),
            _ => None,
        })
        .collect();
    assert_eq!(
        cumulative_e.len(),
        3,
        "expected exactly one cumulative E per extrusion row, got {:?}",
        cumulative_e,
    );

    let filament_area = std::f32::consts::PI * (1.75 / 2.0_f32).powi(2);
    let dist_width = 10.0 * 0.4_f32;
    let increment = |cum: &[f32], idx: usize| cum[idx] - cum[idx - 1];
    let h_coarse = increment(&cumulative_e, 1) * filament_area / dist_width;
    let h_object = increment(&cumulative_e, 2) * filament_area / dist_width;

    assert!(
        (h_coarse - 0.45).abs() <= 1e-6,
        "verdict CONSISTENT: coarse applied height {h_coarse} mm vs declared plane delta 0.45 mm"
    );
    assert!(
        (h_coarse - 0.45000002_f32).abs() <= 1e-6,
        "verdict CONSISTENT: coarse applied height {h_coarse} mm vs TASK-527 recorded applied-height constant 0.45000002 mm (the height term the emitter actually applied, not a re-derivation)"
    );
    assert!(
        (cumulative_e[1] - 1.0809543).abs() <= 1e-6,
        "verdict CONSISTENT: coarse cumulative E {} vs recorded 1.0809543",
        cumulative_e[1]
    );
    assert!(
        (h_object - 0.1).abs() <= 1e-6,
        "verdict CONSISTENT: following-object applied height {h_object} mm vs declared plane delta 0.1 mm"
    );
    assert!(
        (h_object - 0.10000003_f32).abs() <= 1e-6,
        "verdict CONSISTENT: following-object applied height {h_object} mm vs TASK-527 recorded applied-height constant 0.10000003 mm (the height term the emitter actually applied, not a re-derivation)"
    );
    assert!(
        (cumulative_e[2] - 1.247255).abs() <= 1e-6,
        "verdict CONSISTENT: following-object cumulative E {} vs recorded 1.247255",
        cumulative_e[2]
    );
}

// ---------------------------------------------------------------------------
// Regression: `role_equals` omitted the GapFill / SupportBaseInterface /
// RaftInfill arms, so two consecutive entities of one of those roles fell
// through to `_ => false` and re-emitted an identical `;TYPE:` label.
//
// Root cause: the role-change detector compared by variant identity through an
// explicit match table that never listed those three same-variant pairs, which
// contradicts its own documented contract ("functionally equal for ;TYPE:
// labeling") and the emitter's "emit ;TYPE: when the role changes" rule.
//
// Formerly failing input: one layer with two consecutive `ExtrusionRole::GapFill`
// entities (each a two-point open path). Formerly emitted output:
// `;TYPE:Gap infill` before the first entity AND `;TYPE:Gap infill` before the
// second. Now exactly one label is emitted; a genuine role change still emits a
// second label.
// ---------------------------------------------------------------------------

#[test]
fn same_role_entities_emit_one_type_label_including_gap_fill() {
    let gap_a = print_entity_fixture_with_id(
        vec![
            point3_with_width(0.0, 0.0, 0.2),
            point3_with_width(1.0, 0.0, 0.2),
        ],
        ExtrusionRole::GapFill,
        1,
    );
    let gap_b = print_entity_fixture_with_id(
        vec![
            point3_with_width(2.0, 0.0, 0.2),
            point3_with_width(3.0, 0.0, 0.2),
        ],
        ExtrusionRole::GapFill,
        2,
    );
    let layer = LayerCollectionIR {
        global_layer_index: 0,
        z: 0.2,
        ordered_entities: vec![gap_a.clone(), gap_b],
        ..layer_collection_fixture(0, 0.2)
    };

    let emitter = DefaultGCodeEmitter::new("1.0.0-test".to_string());
    let gcode_ir = emitter.emit_gcode(&[layer]).expect("emission must succeed");
    let labels = positions_of(&gcode_ir, |command| is_raw_eq(command, ";TYPE:Gap infill"));
    assert_eq!(
        labels.len(),
        1,
        "two consecutive GapFill entities must emit exactly one ;TYPE:Gap infill label, got {} at {labels:?}",
        labels.len()
    );

    // A genuine role change still re-emits the label.
    let sparse = print_entity_fixture_with_id(
        vec![
            point3_with_width(4.0, 0.0, 0.2),
            point3_with_width(5.0, 0.0, 0.2),
        ],
        ExtrusionRole::SparseInfill,
        3,
    );
    let layer = LayerCollectionIR {
        global_layer_index: 0,
        z: 0.2,
        ordered_entities: vec![gap_a, sparse],
        ..layer_collection_fixture(0, 0.2)
    };
    let gcode_ir = emitter.emit_gcode(&[layer]).expect("emission must succeed");
    assert_eq!(
        positions_of(&gcode_ir, |command| is_raw_eq(command, ";TYPE:Gap infill")).len(),
        1,
        "the GapFill label must appear once before the role change"
    );
    assert_eq!(
        positions_of(&gcode_ir, |command| is_raw_eq(
            command,
            ";TYPE:Sparse infill"
        ))
        .len(),
        1,
        "a role change must still emit the new role's label"
    );
}

// ============================================================================
// Packet 58 step 2: the per-instance emission seam
//
// `emit_gcode_for` / `emit_gcode_owned_for` carry `MeshIR.objects` to the
// emitter so a by-object print can walk one instance at a time. Step 2 lands
// only the seam: the object list must be ignored on the default (by-layer)
// path, every existing emitter must keep working through the trait defaults,
// and a malformed `print_sequence` must fail closed with a typed error.
// ============================================================================

/// Packet 58 step 2: the object-aware entry points must leave the default
/// (by-layer) path untouched. Two objects with the default `print_sequence`
/// emit exactly the whole-collection stream `emit_gcode` produces.
#[test]
fn emit_gcode_for_matches_emit_gcode_for_a_by_layer_print() {
    let layers = vec![
        layer_with_entity(
            0,
            0.2,
            print_entity_fixture_with_id(
                vec![
                    point3_with_width(10.0, 10.0, 0.2),
                    point3_with_width(11.0, 10.0, 0.2),
                ],
                ExtrusionRole::OuterWall,
                1,
            ),
        ),
        layer_with_entity(
            1,
            0.4,
            print_entity_fixture_with_id(
                vec![
                    point3_with_width(20.0, 10.0, 0.4),
                    point3_with_width(21.0, 10.0, 0.4),
                ],
                ExtrusionRole::InnerWall,
                2,
            ),
        ),
    ];
    let objects = vec![ObjectMesh::default(), ObjectMesh::default()];
    let emitter = DefaultGCodeEmitter::new("by-layer-for-test".to_string());

    let plain = emitter.emit_gcode(&layers).expect("plain emission");
    let borrowed = emitter
        .emit_gcode_for(&layers, &objects)
        .expect("object-aware borrowed emission");
    let owned = emitter
        .emit_gcode_owned_for(layers.clone(), &objects)
        .expect("object-aware owned emission");

    assert_eq!(
        borrowed, plain,
        "emit_gcode_for must be IR-identical to emit_gcode on a by-layer print"
    );
    assert_eq!(
        owned, plain,
        "emit_gcode_owned_for must be IR-identical to emit_gcode on a by-layer print"
    );
    let serializer = DefaultGCodeSerializer::new();
    assert_eq!(
        serializer
            .serialize_gcode(&borrowed)
            .expect("serialize the object-aware stream"),
        serializer
            .serialize_gcode(&plain)
            .expect("serialize the plain stream"),
        "the object-aware path must serialize byte-identically to emit_gcode"
    );
}

/// Packet 58 step 2: `emit_gcode_for` / `emit_gcode_owned_for` are *defaulted*
/// trait methods. An emitter that implements only `emit_gcode` keeps compiling
/// and the defaults ignore the object list.
#[test]
fn object_aware_emitter_methods_default_to_the_existing_methods() {
    struct BorrowOnlyEmitter;

    impl GCodeEmitter for BorrowOnlyEmitter {
        fn emit_gcode(&self, layer_irs: &[LayerCollectionIR]) -> Result<GCodeIR, GCodeEmitError> {
            Ok(GCodeIR {
                metadata: PrintMetadata {
                    layer_count: layer_irs.len() as u32,
                    ..Default::default()
                },
                ..Default::default()
            })
        }
    }

    let layers = vec![
        layer_collection_fixture(0, 0.2),
        layer_collection_fixture(1, 0.4),
    ];
    let objects = vec![ObjectMesh::default(), ObjectMesh::default()];
    let emitter = BorrowOnlyEmitter;

    let plain = emitter.emit_gcode(&layers).expect("plain emission");
    assert_eq!(
        plain.metadata.layer_count, 2,
        "the mock must report the row count it was given"
    );

    assert_eq!(
        emitter
            .emit_gcode_for(&layers, &objects)
            .expect("default emit_gcode_for"),
        plain,
        "the default emit_gcode_for must delegate to emit_gcode"
    );
    assert_eq!(
        emitter
            .emit_gcode_owned_for(layers.clone(), &objects)
            .expect("default emit_gcode_owned_for"),
        plain,
        "the default emit_gcode_owned_for must delegate to emit_gcode_owned"
    );
}

/// Packet 58 step 2: the emitter reads `print_sequence` once per emission. A
/// value outside the canonical two-value set must fail closed with the typed
/// config variant — never a panic, and never a silent by-layer emission of a
/// print the host asked to sequence by object.
#[test]
fn malformed_print_sequence_is_a_config_error() {
    let mut config = ResolvedConfig::default();
    config.extensions.insert(
        "print_sequence".to_string(),
        ConfigValue::String("by objects".to_string()),
    );
    let emitter =
        DefaultGCodeEmitter::new("config-error-test".to_string()).with_resolved_config(config);
    let layers = vec![layer_with_entity(
        0,
        0.2,
        print_entity_fixture(
            vec![
                point3_with_width(0.0, 0.0, 0.2),
                point3_with_width(1.0, 0.0, 0.2),
            ],
            ExtrusionRole::OuterWall,
        ),
    )];

    match emitter.emit_gcode(&layers) {
        Err(GCodeEmitError::Config(message)) => assert!(
            message.contains("print_sequence"),
            "the config error must name the offending key, got {message:?}"
        ),
        other => panic!("expected GCodeEmitError::Config, got {other:?}"),
    }
}

// ============================================================================
// ADR-0075: per-tool filament diameter drives the E axis
// ============================================================================

/// AC-7 (ADR-0075): `emit_from_reconciled_layers` converts each move's
/// extruded volume to filament length using the **active tool's**
/// `filament_diameter` (canonical `Extruder::filament_diameter`,
/// `Extruder.cpp`). Two tools feeding equal-length, equal-width paths must
/// therefore produce E deltas in the ratio `(1.75 / 2.85)²` — the inverse
/// ratio of their cross-sections — where a single global diameter would have
/// produced identical deltas.
#[test]
fn per_tool_filament_diameter_drives_e_axis() {
    use std::collections::BTreeMap;

    // Extrusion length of the second point of each two-point entity. Both
    // entities are 10 mm long, same layer, same width, same flow, so only the
    // filament cross-section can make their E deltas differ.
    fn emitted_e(diameters: [(u32, f32); 2]) -> (f32, f32) {
        let tool_configs: BTreeMap<u32, ResolvedConfig> = diameters
            .into_iter()
            .map(|(tool, filament_diameter)| {
                (
                    tool,
                    ResolvedConfig {
                        filament_diameter,
                        ..ResolvedConfig::default()
                    },
                )
            })
            .collect();
        let emitter =
            DefaultGCodeEmitter::new("1.0.0-test".to_string()).with_tool_configs(tool_configs);

        let tool_zero = print_entity_fixture_with_id(
            vec![
                point3_with_width(0.0, 0.0, 0.2),
                point3_with_width(10.0, 0.0, 0.2),
            ],
            ExtrusionRole::OuterWall,
            1,
        );
        let tool_one = print_entity_fixture_with_id(
            vec![
                point3_with_width(0.0, 5.0, 0.2),
                point3_with_width(10.0, 5.0, 0.2),
            ],
            ExtrusionRole::OuterWall,
            2,
        );
        let mut layer = layer_collection_fixture(0, 0.2);
        layer.ordered_entities = vec![tool_zero, tool_one];
        layer.tool_changes = vec![ToolChange {
            after_entity_index: 0,
            from_tool: 0,
            to_tool: 1,
        }];

        let gcode_ir = emitter
            .emit_gcode(&[layer])
            .expect("a two-tool fixture must emit");
        // The per-move `e` is the absolute E position, so the accumulated
        // per-tool totals are what isolate each tool's own E deltas.
        let used = &gcode_ir.metadata.filament_used_mm;
        assert_eq!(
            used.len(),
            2,
            "the fixture must feed both tools, got {used:?}"
        );
        assert!(
            used.iter().all(|millimetres| *millimetres > 0.0),
            "each tool must extrude, got {used:?}"
        );
        (used[0], used[1])
    }

    // Control: equal diameters must produce equal E for equal geometry.
    let (control_zero, control_one) = emitted_e([(0, 1.75), (1, 1.75)]);
    assert!(
        (control_zero - control_one).abs() <= f32::EPSILON,
        "equal filament diameters must produce equal E deltas, got {control_zero} vs {control_one}"
    );

    // A 2.85 mm filament has a (2.85/1.75)² larger cross-section, so it needs
    // proportionally less E for the same extruded volume.
    let (thin, thick) = emitted_e([(0, 1.75), (1, 2.85)]);
    assert!(thin > 0.0 && thick > 0.0, "both tools must extrude");
    let ratio = thick / thin;
    let expected = (1.75_f32 / 2.85).powi(2);
    assert!(
        (ratio - expected).abs() <= 1.0e-5,
        "tool 1 (2.85 mm) must emit (1.75/2.85)² of tool 0's (1.75 mm) E: expected {expected}, got {ratio} ({thick} / {thin})"
    );
}

// ============================================================================
// ADR-0075: per-tool filament density drives the weight statistics
// ============================================================================

/// Every `; filament used [...]` comment the emitter appended, in stream order.
fn filament_stat_lines(gcode_ir: &GCodeIR) -> Vec<String> {
    gcode_ir
        .commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Raw { text } if text.starts_with("; filament used [") => {
                Some(text.clone())
            }
            _ => None,
        })
        .collect()
}

/// One outer-wall bead per tool: 1000 mm long, 5 mm wide, 0.2 mm layer height.
///
/// The geometry makes the hand computation below exact and two-decimal:
/// extruded volume = `1000 x 5 x 0.2 = 1000 mm³ = 1 cm³` per tool. Both tools
/// run 1.75 mm filament over the same path length, so their filament lengths
/// agree and only the density can separate the gram values.
fn density_fixture_layer() -> LayerCollectionIR {
    let point = |x: f32, y: f32| Point3WithWidth {
        x,
        y,
        z: 0.2,
        width: 5.0,
        flow_factor: 1.0,
        ..Point3WithWidth::default()
    };
    let tool_zero = print_entity_fixture_with_id(
        vec![point(0.0, 0.0), point(1000.0, 0.0)],
        ExtrusionRole::OuterWall,
        1,
    );
    let tool_one = print_entity_fixture_with_id(
        vec![point(0.0, 10.0), point(1000.0, 10.0)],
        ExtrusionRole::OuterWall,
        2,
    );
    let mut layer = layer_collection_fixture(0, 0.2);
    layer.ordered_entities = vec![tool_zero, tool_one];
    layer.tool_changes = vec![ToolChange {
        after_entity_index: 0,
        from_tool: 0,
        to_tool: 1,
    }];
    layer
}

/// The two-tool fixture: Global density 1.24 g/cm³, tool 1's filament
/// 1.27 g/cm³, both 1.75 mm. `configured = false` leaves both tiers unset.
fn density_emitter(configured: bool) -> DefaultGCodeEmitter {
    use std::collections::BTreeMap;

    let (global_density, tool_one_density) = if configured {
        (Some(1.24), Some(1.27))
    } else {
        (None, None)
    };
    let tool_configs: BTreeMap<u32, ResolvedConfig> = BTreeMap::from([
        (
            0,
            ResolvedConfig {
                filament_diameter: 1.75,
                ..ResolvedConfig::default()
            },
        ),
        (
            1,
            ResolvedConfig {
                filament_diameter: 1.75,
                filament_density: tool_one_density,
                ..ResolvedConfig::default()
            },
        ),
    ]);
    DefaultGCodeEmitter::new("1.0.0-test".to_string())
        .with_resolved_config(ResolvedConfig {
            filament_diameter: 1.75,
            filament_density: global_density,
            ..ResolvedConfig::default()
        })
        .with_tool_configs(tool_configs)
}

/// AC-5 (ADR-0075): the export statistics price **each tool with its own**
/// `filament_density`, so tool 0 keeps the print-wide 1.24 g/cm³ and tool 1 uses
/// its 1.27 g/cm³ override.
///
/// Hand-computed expectation from canonical
/// `DoExport::update_print_stats_and_format_filament_stats` (`GCode.cpp`):
/// `grams = filament_length_mm x PI x (d/2)² / 1000 x density` with `d` in mm,
/// and `filament_length_mm = extruded_volume_mm3 / (PI x (d/2)²)`, so the
/// cross-section cancels and `grams = volume_mm3 / 1000 x density`. The fixture
/// extrudes `1000 mm³ = 1 cm³` per tool, so the weights are 1.24 g and 1.27 g —
/// both distinguishing the per-tool read from a single-density price
/// (`1.24, 1.24`) and from the wrong tool's density (`1.27, 1.27`).
#[test]
fn per_tool_filament_density_drives_the_weight_statistics() {
    let gcode_ir = density_emitter(true)
        .emit_gcode(&[density_fixture_layer()])
        .expect("a two-tool density fixture must emit");

    assert_eq!(
        gcode_ir.metadata.filament_used_mm.len(),
        2,
        "the fixture must extrude on both tools, got {:?}",
        gcode_ir.metadata.filament_used_mm
    );
    assert_eq!(
        filament_stat_lines(&gcode_ir),
        vec![
            // 1000 mm³ at 1.75 mm filament = 415.75 mm per tool.
            "; filament used [mm] = 415.75, 415.75".to_string(),
            // 1000 mm³ per tool / 1000 = 1 cm³, independent of the density.
            "; filament used [cm3] = 1.00, 1.00".to_string(),
            "; filament used [g] = 1.24, 1.27".to_string(),
        ],
        "each tool must be priced with its own density"
    );
}

/// AC-5 (ADR-0075): with no `filament_density` on either tier the emitter omits
/// the `filament used [g]` line entirely — never a zero-gram line, never a
/// fabricated default density — while the volume statistics stay.
#[test]
fn unconfigured_filament_density_omits_the_weight_line() {
    let gcode_ir = density_emitter(false)
        .emit_gcode(&[density_fixture_layer()])
        .expect("a density-free fixture must still emit");
    let lines = filament_stat_lines(&gcode_ir);

    assert!(
        lines
            .iter()
            .all(|line| !line.starts_with("; filament used [g]")),
        "the weight line must be absent without a configured density, got {lines:?}"
    );
    assert_eq!(
        lines,
        vec![
            "; filament used [mm] = 415.75, 415.75".to_string(),
            "; filament used [cm3] = 1.00, 1.00".to_string(),
        ],
        "the length and volume statistics stay when only the density is unset"
    );
}

// ============================================================================
// Packet 09 steps 8-9 (INV-05): duplicate `entity_id` tests
//
// The invariant under test lives in `DefaultGCodeEmitter`'s per-layer entity
// loop (`emit_instance`, crates/slicer-gcode/src/emit.rs): `entity_id` must be
// unique within a layer because the side-data lookups
// (`speed_profiles_by_entity`, travel moves) key on it — a duplicate silently
// aliases one entity's profile onto another. Step 8 pinned the pre-fix
// behaviour (a `debug_assert!` panic on `seen_entity_ids.insert(entity_id)`);
// step 9 replaced that panic with the typed `GCodeEmitError::DuplicateEntityId`
// returned from the same loop.
// ============================================================================

/// AC-7: a duplicate `entity_id` inside one layer is a typed emit error.
///
/// One layer (`global_layer_index == 3`, `z == 1.5`) carrying two entities
/// that both carry `entity_id == 7`; `emit_gcode` must return
/// `Err(GCodeEmitError::DuplicateEntityId { layer_index: 3, entity_id: 7 })`
/// with both fields carrying the fixture's values. The pre-fix RED (step 8,
/// recorded in target/test-output.step8-red.log) was the `debug_assert!`
/// panic "gcode_emit: duplicate entity_id 7 in layer Z=1.5 — entity_ids must
/// be unique per layer" from the same loop.
#[test]
fn duplicate_entity_id_is_a_typed_emit_error() {
    let emitter = DefaultGCodeEmitter::new("1.0.0-test".to_string());
    let layer = LayerCollectionIR {
        global_layer_index: 3,
        z: 1.5,
        ordered_entities: vec![
            print_entity_fixture_with_id(
                vec![
                    point3_with_width(0.0, 0.0, 1.5),
                    point3_with_width(10.0, 0.0, 1.5),
                ],
                ExtrusionRole::OuterWall,
                7,
            ),
            print_entity_fixture_with_id(
                vec![
                    point3_with_width(0.0, 50.0, 1.5),
                    point3_with_width(10.0, 50.0, 1.5),
                ],
                ExtrusionRole::OuterWall,
                7,
            ),
        ],
        ..Default::default()
    };

    let result = emitter.emit_gcode(&[layer]);

    match result {
        Err(GCodeEmitError::DuplicateEntityId {
            layer_index,
            entity_id,
        }) => {
            assert_eq!(layer_index, 3, "the error must name the fixture's layer");
            assert_eq!(entity_id, 7, "the error must name the duplicated id");
        }
        other => panic!(
            "expected Err(GCodeEmitError::DuplicateEntityId {{ layer_index: 3, entity_id: 7 }}), \
             got {other:?}"
        ),
    }
}

/// AC-N4: distinct ids are unaffected — each entity's feedrate matches its
/// own `speed_profiles` row, and one entity's factor never reaches the other
/// entity's `F` values (the aliasing AC-7's duplicate would cause).
///
/// The same two-entity layer shape as AC-7 (`global_layer_index == 3`,
/// `z == 1.5`) but with distinct ids 7 and 8 and one `EntitySpeedProfile` row
/// per entity. Entity 8's row is listed FIRST in `speed_profiles`: any
/// keying by row position instead of `entity_id` would swap the profiles and
/// fail the assertions below. Moves are attributed to entities by their
/// disjoint Y geometry (0.0 vs 100.0), not by stream position, so inter-entity
/// commands cannot confuse the attribution. Two-point paths are used because
/// `simplify_and_prune_indices` keeps every point when `n <= 2`, making the
/// move counts deterministic.
///
/// Expected feedrates are exact: the default `FeedrateConfig` sets
/// `outer_wall_speed = 60.0` mm/s and `feedrate_from_base_mm_per_s` computes
/// `round(base * 60 * factor.clamp(0.05, 5.0) * 1000) / 1000`, so factor 1.0
/// gives exactly 3600.0 and factor 2.0 gives exactly 7200.0 mm/min.
#[test]
fn distinct_entity_ids_keep_their_own_speed_profiles() {
    let emitter = DefaultGCodeEmitter::new("1.0.0-test".to_string());
    let layer = LayerCollectionIR {
        global_layer_index: 3,
        z: 1.5,
        ordered_entities: vec![
            print_entity_fixture_with_id(
                vec![
                    point3_with_width(0.0, 0.0, 1.5),
                    point3_with_width(10.0, 0.0, 1.5),
                ],
                ExtrusionRole::OuterWall,
                7,
            ),
            print_entity_fixture_with_id(
                vec![
                    point3_with_width(0.0, 100.0, 1.5),
                    point3_with_width(10.0, 100.0, 1.5),
                ],
                ExtrusionRole::OuterWall,
                8,
            ),
        ],
        speed_profiles: vec![
            EntitySpeedProfile {
                entity_id: 8,
                factors: vec![2.0, 2.0],
            },
            EntitySpeedProfile {
                entity_id: 7,
                factors: vec![1.0, 1.0],
            },
        ],
        ..Default::default()
    };

    let gcode_ir = emitter
        .emit_gcode(&[layer])
        .expect("distinct entity_ids with per-entity profiles must emit");

    // Attribute moves to entities by their disjoint Y geometry.
    let moves_at_y = |y: f32| -> Vec<&GCodeCommand> {
        moves(&gcode_ir)
            .into_iter()
            .filter(|command| {
                matches!(command, GCodeCommand::Move { y: Some(move_y), .. } if *move_y == y)
            })
            .collect()
    };
    let feedrate_of = |command: &&GCodeCommand| -> Option<f32> {
        match command {
            GCodeCommand::Move { f, .. } => *f,
            _ => None,
        }
    };
    let extrusion_count = |commands: &[&GCodeCommand]| -> usize {
        commands
            .iter()
            .filter(|command| matches!(command, GCodeCommand::Move { e: Some(_), .. }))
            .count()
    };

    let entity7_moves = moves_at_y(0.0);
    let entity8_moves = moves_at_y(100.0);

    // Both entities are fully emitted: two moves each (two-point paths), and
    // each contributes an extrusion command (the second point extrudes; the
    // first only positions).
    assert_eq!(
        entity7_moves.len(),
        2,
        "entity 7 must emit both of its points' moves, got {entity7_moves:?}"
    );
    assert_eq!(
        entity8_moves.len(),
        2,
        "entity 8 must emit both of its points' moves, got {entity8_moves:?}"
    );
    assert_eq!(
        extrusion_count(&entity7_moves),
        1,
        "entity 7 must contribute an extrusion command, got {entity7_moves:?}"
    );
    assert_eq!(
        extrusion_count(&entity8_moves),
        1,
        "entity 8 must contribute an extrusion command, got {entity8_moves:?}"
    );

    // Each entity's feedrate matches its own speed_profiles row: entity 7's
    // row is all 1.0 (F = 3600.0), entity 8's row is all 2.0 (F = 7200.0).
    assert!(
        entity7_moves
            .iter()
            .all(|command| feedrate_of(command) == Some(3600.0)),
        "every entity-7 move must carry its own row's feedrate 3600.0, got {entity7_moves:?}"
    );
    assert!(
        entity8_moves
            .iter()
            .all(|command| feedrate_of(command) == Some(7200.0)),
        "every entity-8 move must carry its own row's feedrate 7200.0, got {entity8_moves:?}"
    );

    // The aliasing AC-7's duplicate would cause: entity 8's factor must never
    // reach entity 7's F values, and vice versa.
    assert!(
        entity7_moves
            .iter()
            .all(|command| feedrate_of(command) != Some(7200.0)),
        "entity 8's factor must never reach entity 7's F token, got {entity7_moves:?}"
    );
    assert!(
        entity8_moves
            .iter()
            .all(|command| feedrate_of(command) != Some(3600.0)),
        "entity 7's factor must never reach entity 8's F token, got {entity8_moves:?}"
    );
}

// ============================================================================
// Packet 66 (P92) AC-2: first-to-second-layer nozzle temperature transition
//
// Canonical `GCode::process_layer` emits `set_temperature(temperature, false,
// extruder)` once per object on the second layer for every used extruder whose
// `nozzle_temperature > 0 && nozzle_temperature != nozzle_temperature_initial_layer`.
// ============================================================================

fn thermal_emitter(
    global_pairs: &[(&str, ConfigValue)],
    tool_pairs: &[(u32, &[(&str, ConfigValue)])],
) -> DefaultGCodeEmitter {
    use std::collections::BTreeMap;

    let mut resolved = ResolvedConfig::default();
    for (key, value) in global_pairs {
        resolved
            .extensions
            .insert((*key).to_string(), value.clone());
    }
    let tool_configs: BTreeMap<u32, ResolvedConfig> = tool_pairs
        .iter()
        .map(|(tool, pairs)| {
            let mut config = ResolvedConfig::default();
            for (key, value) in *pairs {
                config.extensions.insert((*key).to_string(), value.clone());
            }
            (*tool, config)
        })
        .collect();
    DefaultGCodeEmitter::new("packet-66-thermal".to_string())
        .with_resolved_config(resolved)
        .with_tool_configs(tool_configs)
}

fn thermal_layer_rows(entities_per_layer: &[Vec<(u32, u32)>]) -> Vec<LayerCollectionIR> {
    entities_per_layer
        .iter()
        .enumerate()
        .map(|(layer_index, tools)| {
            let z = 0.2 * (layer_index as f32 + 1.0);
            let mut entities = Vec::new();
            for (position, (entity_id, tool)) in tools.iter().enumerate() {
                let x = position as f32 * 5.0;
                let mut entity = print_entity_fixture_with_id(
                    vec![
                        point3_with_width(x, 0.0, z),
                        point3_with_width(x + 1.0, 0.0, z),
                    ],
                    ExtrusionRole::OuterWall,
                    u64::from(*entity_id),
                );
                entity.tool_index = *tool;
                entities.push(entity);
            }
            let mut layer = layer_collection_fixture(layer_index as u32, z);
            if tools.len() > 1 {
                layer.tool_changes = tools
                    .windows(2)
                    .enumerate()
                    .map(|(index, pair)| ToolChange {
                        after_entity_index: index as u32,
                        from_tool: pair[0].1,
                        to_tool: pair[1].1,
                    })
                    .collect();
            }
            layer.ordered_entities = entities;
            layer
        })
        .collect()
}

fn temperature_commands(gcode_ir: &GCodeIR) -> Vec<(u32, f32, bool)> {
    gcode_ir
        .commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Temperature {
                tool,
                celsius,
                wait,
            } => Some((*tool, *celsius, *wait)),
            _ => None,
        })
        .collect()
}

#[test]
fn second_layer_nozzle_temperature_default_silence() {
    let emitter = thermal_emitter(
        &[
            ("nozzle_temperature", ConfigValue::Int(200)),
            ("nozzle_temperature_initial_layer", ConfigValue::Int(200)),
        ],
        &[],
    );
    let gcode_ir = emitter
        .emit_gcode(&thermal_layer_rows(&[
            vec![(1, 0)],
            vec![(2, 0)],
            vec![(3, 0)],
        ]))
        .expect("three-layer slice must emit");
    assert_eq!(
        gcode_ir.metadata.layer_count, 3,
        "the fixture must emit all three layers"
    );
    assert!(
        temperature_commands(&gcode_ir).is_empty(),
        "canonical default 200 == 200 must emit no Temperature command, got {:?}",
        temperature_commands(&gcode_ir)
    );
}

#[test]
fn second_layer_nozzle_temperature_non_default_emits_on_layer_two() {
    let emitter = thermal_emitter(
        &[
            ("nozzle_temperature", ConfigValue::Int(220)),
            ("nozzle_temperature_initial_layer", ConfigValue::Int(200)),
        ],
        &[],
    );
    let gcode_ir = emitter
        .emit_gcode(&thermal_layer_rows(&[
            vec![(1, 0)],
            vec![(2, 0)],
            vec![(3, 0)],
        ]))
        .expect("three-layer slice must emit");
    assert_eq!(
        temperature_commands(&gcode_ir),
        vec![(0, 220.0, false)],
        "exactly one M104 transition for tool 0 at 220 must be emitted"
    );

    // Ordering: after the second `;HEIGHT:` marker and before layer 2's first Move.
    let heights = positions_of(
        &gcode_ir,
        |c| matches!(c, GCodeCommand::Raw { text } if text.starts_with(";HEIGHT:")),
    );
    assert_eq!(
        heights.len(),
        3,
        "three layers must carry three ;HEIGHT: markers"
    );
    let layer_two_height = heights[1];
    let temperature_at =
        positions_of(&gcode_ir, |c| matches!(c, GCodeCommand::Temperature { .. }))[0];
    let next_move_after_height = gcode_ir
        .commands
        .iter()
        .enumerate()
        .skip(layer_two_height + 1)
        .find(|(_, command)| is_move(command))
        .map(|(index, _)| index)
        .expect("layer 2 must contain a Move");
    assert!(
        temperature_at > layer_two_height && temperature_at < next_move_after_height,
        "Temperature must sit after the second ;HEIGHT: ({layer_two_height}) and before layer 2's first Move ({next_move_after_height}), got {temperature_at}"
    );
}

#[test]
fn second_layer_nozzle_temperature_zero_sentinel_silence() {
    let emitter = thermal_emitter(
        &[
            ("nozzle_temperature", ConfigValue::Int(0)),
            ("nozzle_temperature_initial_layer", ConfigValue::Int(200)),
        ],
        &[],
    );
    let gcode_ir = emitter
        .emit_gcode(&thermal_layer_rows(&[
            vec![(1, 0)],
            vec![(2, 0)],
            vec![(3, 0)],
        ]))
        .expect("three-layer slice must emit");
    assert!(
        temperature_commands(&gcode_ir).is_empty(),
        "nozzle_temperature = 0 is the disable sentinel (temperature > 0 guard), got {:?}",
        temperature_commands(&gcode_ir)
    );
}

#[test]
fn second_layer_nozzle_temperature_multi_tool_used_only() {
    let emitter = thermal_emitter(
        &[],
        &[
            (
                0,
                &[
                    ("nozzle_temperature", ConfigValue::Int(215)),
                    ("nozzle_temperature_initial_layer", ConfigValue::Int(200)),
                ][..],
            ),
            (
                1,
                &[
                    ("nozzle_temperature", ConfigValue::Int(230)),
                    ("nozzle_temperature_initial_layer", ConfigValue::Int(230)),
                ][..],
            ),
            (
                2,
                &[
                    ("nozzle_temperature", ConfigValue::Int(250)),
                    ("nozzle_temperature_initial_layer", ConfigValue::Int(200)),
                ][..],
            ),
        ],
    );
    let layers = thermal_layer_rows(&[
        vec![(1, 0), (2, 1)],
        vec![(3, 0), (4, 1)],
        vec![(5, 0), (6, 1)],
    ]);
    let gcode_ir = emitter
        .emit_gcode(&layers)
        .expect("multi-tool slice must emit");
    assert_eq!(
        temperature_commands(&gcode_ir),
        vec![(0, 215.0, false)],
        "only used tool 0 differs from its initial-layer temperature; tool 1 matches and unused tool 2 must not emit"
    );
}

/// Packet `orca-feature-gaps_71` (P42) AC-4: canonical `GCode::process_layer`
/// skips non-current extruders in the 1st-to-2nd-layer nozzle transition when
/// `ooze_prevention` is enabled. Layer 1 ends on tool 0, so layer 2 is entered
/// with `state.current_tool == 0`.
#[test]
fn second_layer_ooze_skips_inactive_extruder() {
    let tool_pairs: &[(u32, &[(&str, ConfigValue)])] = &[
        (
            0,
            &[
                ("nozzle_temperature", ConfigValue::Int(215)),
                ("nozzle_temperature_initial_layer", ConfigValue::Int(200)),
            ],
        ),
        (
            1,
            &[
                ("nozzle_temperature", ConfigValue::Int(235)),
                ("nozzle_temperature_initial_layer", ConfigValue::Int(200)),
            ],
        ),
    ];
    let layers = thermal_layer_rows(&[vec![(1, 0), (2, 1), (3, 0)], vec![(4, 0), (5, 1)]]);
    // Control: ooze_prevention false emits the other-layers transition for
    // both used tools (non-waiting M104 only).
    let control = thermal_emitter(&[("ooze_prevention", ConfigValue::Bool(false))], tool_pairs)
        .emit_gcode(&layers)
        .expect("control multi-tool slice must emit");
    let control_non_waiting: Vec<(u32, f32, bool)> = temperature_commands(&control)
        .into_iter()
        .filter(|(_, _, wait)| !*wait)
        .collect();
    assert_eq!(
        control_non_waiting,
        vec![(0, 215.0, false), (1, 235.0, false)],
        "ooze_prevention = false must emit layer-2 M104 for both used tools"
    );

    // With ooze_prevention true, only the active tool 0 emits its layer-2
    // transition; tool 1 is skipped.
    let ooze = thermal_emitter(&[("ooze_prevention", ConfigValue::Bool(true))], tool_pairs)
        .emit_gcode(&layers)
        .expect("ooze multi-tool slice must emit");
    let ooze_non_waiting: Vec<(u32, f32, bool)> = temperature_commands(&ooze)
        .into_iter()
        .filter(|(_, _, wait)| !*wait)
        .collect();
    assert_eq!(
        ooze_non_waiting,
        vec![(0, 215.0, false)],
        "ooze_prevention = true must skip the inactive extruder on layer 2"
    );
}

// ============================================================================
// Packet orca-feature-gaps_70: layer-2 bed-temperature transition
// ============================================================================

/// One two-point Outer-Wall entity on `tool` at `z`.
fn bed_temp_entity(entity_id: u64, tool: u32, z: f32) -> PrintEntity {
    let mut entity = print_entity_fixture_with_id(
        vec![
            point3_with_width(0.0, 0.0, z),
            point3_with_width(1.0, 0.0, z),
        ],
        ExtrusionRole::OuterWall,
        entity_id,
    );
    entity.tool_index = tool;
    entity
}

/// One layer row carrying `entities`.
fn bed_temp_row(index: u32, z: f32, entities: Vec<PrintEntity>) -> LayerCollectionIR {
    let mut row = layer_collection_fixture(index, z);
    row.ordered_entities = entities;
    row
}

/// A two-layer single-tool print, one entity per layer on tool 0.
fn bed_temp_two_layer_rows() -> Vec<LayerCollectionIR> {
    vec![
        bed_temp_row(0, 0.2, vec![bed_temp_entity(1, 0, 0.2)]),
        bed_temp_row(1, 0.4, vec![bed_temp_entity(2, 0, 0.4)]),
    ]
}

/// Every `Raw` command text in stream order.
fn bed_temp_raw_lines(gcode_ir: &GCodeIR) -> Vec<&str> {
    gcode_ir.commands.iter().filter_map(raw_text).collect()
}

/// Emitter carrying only global `extensions` (single-tool plate selection).
fn bed_temp_emitter(
    extensions: &[(&str, ConfigValue)],
    flavor: slicer_gcode::GcodeFlavor,
) -> DefaultGCodeEmitter {
    let mut config = ResolvedConfig::default();
    for (key, value) in extensions {
        config.extensions.insert((*key).to_string(), value.clone());
    }
    DefaultGCodeEmitter::new("1.0.0-test".to_string())
        .with_resolved_config(config)
        .with_flavor(flavor)
}

/// AC-4: canonical Cool Plate defaults are 35 °C initial and 35 °C other-layer.
/// On Marlin the start sync seeds writer state at 35, so layer 2's 35 is equal
/// and `GCodeWriter::set_bed_temperature` de-dupes it — no `M140` at all.
#[test]
fn second_layer_bed_temperature_cool_plate_stays_silent() {
    let emitter = bed_temp_emitter(
        &[
            ("curr_bed_type", ConfigValue::String("Cool Plate".into())),
            ("cool_plate_temp_initial_layer", ConfigValue::Int(35)),
            ("cool_plate_temp", ConfigValue::Int(35)),
        ],
        slicer_gcode::GcodeFlavor::Marlin,
    );
    let gcode_ir = emitter
        .emit_gcode(&bed_temp_two_layer_rows())
        .expect("two-layer fixture must emit");
    let lines = bed_temp_raw_lines(&gcode_ir);
    assert_eq!(
        lines
            .iter()
            .filter(|line| **line == ";LAYER_CHANGE")
            .count(),
        2,
        "fixture must actually emit two layers: {lines:?}"
    );
    assert!(
        lines.iter().all(|line| !line.starts_with("M140")),
        "35 == 35 must de-dupe: no M140 on layer 2, got {:?}",
        lines
            .iter()
            .filter(|l| l.starts_with("M140"))
            .collect::<Vec<_>>()
    );
}

/// AC-4: High Temp Plate 70 initial -> 60 other emits exactly one
/// `M140 S60 ; set bed temperature` on layer 2, after `;HEIGHT:` and before
/// that layer's moves (`GCode::process_layer` / `GCodeWriter::set_bed_temperature`).
#[test]
fn second_layer_bed_temperature_drop_emits_once_between_height_and_moves() {
    let emitter = bed_temp_emitter(
        &[
            (
                "curr_bed_type",
                ConfigValue::String("High Temp Plate".into()),
            ),
            ("hot_plate_temp_initial_layer", ConfigValue::Int(70)),
            ("hot_plate_temp", ConfigValue::Int(60)),
        ],
        slicer_gcode::GcodeFlavor::Marlin,
    );
    let gcode_ir = emitter
        .emit_gcode(&bed_temp_two_layer_rows())
        .expect("two-layer fixture must emit");
    let lines = bed_temp_raw_lines(&gcode_ir);
    let layer_markers: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter_map(|(index, line)| (*line == ";LAYER_CHANGE").then_some(index))
        .collect();
    assert_eq!(layer_markers.len(), 2);
    let layer2 = layer_markers[1];
    let height2 = lines[layer2..]
        .iter()
        .position(|line| *line == ";HEIGHT:0.2")
        .map(|offset| layer2 + offset)
        .expect("layer 2 must emit ;HEIGHT:");
    assert_eq!(
        lines[height2 + 1],
        "M140 S60 ; set bed temperature",
        "layer-2 M140 must immediately follow ;LAYER_CHANGE / ;Z: / ;HEIGHT:"
    );
    assert_eq!(
        lines.iter().filter(|line| line.starts_with("M140")).count(),
        1,
        "exactly one M140 on a two-layer print: {lines:?}"
    );
    let layer2_command = gcode_ir
        .commands
        .iter()
        .enumerate()
        .filter_map(|(index, command)| {
            (raw_text(command) == Some(";LAYER_CHANGE")).then_some(index)
        })
        .nth(1)
        .expect("second layer-change command must exist");
    let first_move_after = gcode_ir
        .commands
        .iter()
        .enumerate()
        .skip(layer2_command)
        .find_map(|(index, command)| matches!(command, GCodeCommand::Move { .. }).then_some(index))
        .expect("layer 2 must emit a move");
    let m140_command = gcode_ir
        .commands
        .iter()
        .position(|command| raw_text(command) == Some("M140 S60 ; set bed temperature"))
        .expect("M140 raw command must exist");
    assert!(
        m140_command < first_move_after,
        "M140 ({m140_command}) must precede layer 2's first move ({first_move_after})"
    );
}

/// AC-4: on a two-tool print using tools 0 and 1 (first move on tool 0),
/// `by_highest_temp` selects max over used tools (initial 80 -> other 75),
/// while `by_first_filament` reads tool 0 only (initial 60 -> other 55). Tool 2
/// is configured but unused and must not affect either formula.
#[test]
fn second_layer_bed_temperature_formula_selects_highest_or_first_filament() {
    use std::collections::BTreeMap;

    let tool_config = |initial: i64, other: i64| {
        let mut config = ResolvedConfig::default();
        config.extensions.insert(
            "hot_plate_temp_initial_layer".into(),
            ConfigValue::Int(initial),
        );
        config
            .extensions
            .insert("hot_plate_temp".into(), ConfigValue::Int(other));
        config
    };
    let tool_configs: BTreeMap<u32, ResolvedConfig> = BTreeMap::from([
        (0, tool_config(60, 55)),
        (1, tool_config(80, 75)),
        (2, tool_config(110, 100)),
    ]);
    let run = |formula: &str| -> Vec<String> {
        let mut config = ResolvedConfig::default();
        config.extensions.insert(
            "curr_bed_type".into(),
            ConfigValue::String("High Temp Plate".into()),
        );
        config.extensions.insert(
            "bed_temperature_formula".into(),
            ConfigValue::String(formula.into()),
        );
        let emitter = DefaultGCodeEmitter::new("1.0.0-test".to_string())
            .with_resolved_config(config)
            .with_tool_configs(tool_configs.clone());
        let rows = vec![
            bed_temp_row(
                0,
                0.2,
                vec![bed_temp_entity(1, 0, 0.2), bed_temp_entity(2, 1, 0.2)],
            ),
            bed_temp_row(1, 0.4, vec![bed_temp_entity(3, 0, 0.4)]),
        ];
        emitter
            .emit_gcode(&rows)
            .expect("two-tool fixture must emit")
            .commands
            .iter()
            .filter_map(raw_text)
            .filter(|line| line.starts_with("M140"))
            .map(str::to_owned)
            .collect()
    };
    assert_eq!(
        run("by_highest_temp"),
        vec!["M140 S75 ; set bed temperature".to_string()],
        "highest temp: initial max(60,80)=80 -> other max(55,75)=75; unused tool 2 ignored"
    );
    assert_eq!(
        run("by_first_filament"),
        vec!["M140 S55 ; set bed temperature".to_string()],
        "first filament: tool 0 initial 60 -> other 55"
    );
}

/// AC-4 / canonical `GCode::process_layer`: `btfFirstFilament`'s
/// `first_extruder_id` is `layer_tools.extruders.front()` for the layer being
/// processed, so the layer-2 transition reads the second layer's first tool.
/// Here layer 1 starts on tool 0 (initial 60), while layer 2 starts on tool 1
/// (other 75): `by_first_filament` must emit `M140 S75`, not tool 0's 55.
#[test]
fn second_layer_bed_temperature_first_filament_reads_layer_two_first_tool() {
    use std::collections::BTreeMap;

    let tool_config = |initial: i64, other: i64| {
        let mut config = ResolvedConfig::default();
        config.extensions.insert(
            "hot_plate_temp_initial_layer".into(),
            ConfigValue::Int(initial),
        );
        config
            .extensions
            .insert("hot_plate_temp".into(), ConfigValue::Int(other));
        config
    };
    let tool_configs: BTreeMap<u32, ResolvedConfig> =
        BTreeMap::from([(0, tool_config(60, 55)), (1, tool_config(80, 75))]);
    let mut config = ResolvedConfig::default();
    config.extensions.insert(
        "curr_bed_type".into(),
        ConfigValue::String("High Temp Plate".into()),
    );
    config.extensions.insert(
        "bed_temperature_formula".into(),
        ConfigValue::String("by_first_filament".into()),
    );
    let emitter = DefaultGCodeEmitter::new("1.0.0-test".to_string())
        .with_resolved_config(config)
        .with_tool_configs(tool_configs);
    let rows = vec![
        bed_temp_row(
            0,
            0.2,
            vec![bed_temp_entity(1, 0, 0.2), bed_temp_entity(2, 1, 0.2)],
        ),
        bed_temp_row(
            1,
            0.4,
            vec![bed_temp_entity(3, 1, 0.4), bed_temp_entity(4, 0, 0.4)],
        ),
    ];
    let gcode_ir = emitter
        .emit_gcode(&rows)
        .expect("two-tool fixture must emit");
    let m140: Vec<&str> = gcode_ir
        .commands
        .iter()
        .filter_map(raw_text)
        .filter(|line| line.starts_with("M140"))
        .collect();
    assert_eq!(
        m140,
        vec!["M140 S75 ; set bed temperature"],
        "by_first_filament on layer 2 reads tool 1 (layer 2's first tool): 75"
    );
}

/// AC-4: Klipper skips the start-time writer-state sync, so `last_bed_temperature`
/// starts at 0; equal 35/35 plate values therefore still emit `M140 S35` on
/// layer 2 (`GCode::_do_export` / `GCode::process_layer`).
#[test]
fn second_layer_bed_temperature_klipper_emits_equal_temperature() {
    let emitter = bed_temp_emitter(
        &[
            ("curr_bed_type", ConfigValue::String("Cool Plate".into())),
            ("cool_plate_temp_initial_layer", ConfigValue::Int(35)),
            ("cool_plate_temp", ConfigValue::Int(35)),
        ],
        slicer_gcode::GcodeFlavor::Klipper,
    );
    let gcode_ir = emitter
        .emit_gcode(&bed_temp_two_layer_rows())
        .expect("two-layer fixture must emit");
    let lines = bed_temp_raw_lines(&gcode_ir);
    assert_eq!(
        lines
            .iter()
            .filter(|line| **line == "M140 S35 ; set bed temperature")
            .count(),
        1,
        "Klipper starts writer state at 0 so 35 != 0 emits once: {lines:?}"
    );
}

/// AC-N2: with no `curr_bed_type` in `resolved_config.extensions`, bare
/// `DefaultGCodeEmitter::new(...)` stays silent on every layer.
#[test]
fn bed_temperature_absent_stays_silent() {
    let emitter = DefaultGCodeEmitter::new("1.0.0-test".to_string());
    let gcode_ir = emitter
        .emit_gcode(&bed_temp_two_layer_rows())
        .expect("two-layer fixture must emit");
    let lines = bed_temp_raw_lines(&gcode_ir);
    assert_eq!(
        lines
            .iter()
            .filter(|line| **line == ";LAYER_CHANGE")
            .count(),
        2,
        "fixture must actually emit two layers: {lines:?}"
    );
    assert!(
        lines.iter().all(|line| !line.starts_with("M140")),
        "absent curr_bed_type must emit no bed command: {lines:?}"
    );
}

// ============================================================================
// Packet 68: extruder_offset emitter semantics
// ============================================================================

fn extruder_offset_config(offset: &str) -> ResolvedConfig {
    let mut config = ResolvedConfig::default();
    config.extensions.insert(
        "extruder_offset".to_string(),
        ConfigValue::String(offset.to_string()),
    );
    config
}

fn offset_emitter(tool_zero: &str, tool_one: &str, filament_map: Vec<u32>) -> DefaultGCodeEmitter {
    DefaultGCodeEmitter::new("packet-68-offset-test".to_string())
        .with_extruder_configs(BTreeMap::from([
            (0, extruder_offset_config(tool_zero)),
            (1, extruder_offset_config(tool_one)),
        ]))
        .with_filament_map(filament_map)
}

/// AC-2: a non-default extruder offset shifts every emitted XY move on the
/// active mapped extruder, leaves pure-Z moves untouched, and keeps volumetric
/// `e_delta` / `filament_used_mm` identical to a zero-offset control.
#[test]
fn extruder_offset_shifts_xy_and_preserves_e() {
    let make_layer = || {
        let mut tool_zero = print_entity_fixture_with_id(
            vec![
                point3_with_width(0.0, 0.0, 0.2),
                point3_with_width(10.0, 0.0, 0.2),
            ],
            ExtrusionRole::OuterWall,
            1,
        );
        tool_zero.tool_index = 0;
        let mut tool_one = print_entity_fixture_with_id(
            vec![
                point3_with_width(20.0, 20.0, 0.2),
                point3_with_width(30.0, 20.0, 0.2),
            ],
            ExtrusionRole::OuterWall,
            2,
        );
        tool_one.tool_index = 1;
        let mut layer = layer_collection_fixture(0, 0.2);
        layer.ordered_entities = vec![tool_zero, tool_one];
        layer.tool_changes = vec![ToolChange {
            after_entity_index: 0,
            from_tool: 0,
            to_tool: 1,
        }];
        // exhaustive: the anchored-travel assertion pins every TravelMove field (axis, z, feedrate)
        layer.travel_moves = vec![TravelMove {
            entity_id: 2,
            x: Some(25.0),
            y: Some(20.0),
            z: None,
            f: Some(6000.0),
        }];
        layer.z_hops = vec![ZHop {
            after_entity_index: 1,
            hop_height: 0.5,
        }];
        layer
    };

    let offset_ir = offset_emitter("0x0", "18x-2.5", vec![0, 1])
        .emit_gcode(&[make_layer()])
        .expect("offset emission must succeed");
    let control_ir = offset_emitter("0x0", "0x0", vec![0, 1])
        .emit_gcode(&[make_layer()])
        .expect("control emission must succeed");

    // Every OuterWall path move is emitted in stream order. Tool-0 XY is
    // unchanged; tool-1 XY is shifted by (-18.0, +2.5).
    let path_moves: Vec<(f32, f32, f32)> = offset_ir
        .commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Move {
                x: Some(x),
                y: Some(y),
                z: Some(z),
                role: ExtrusionRole::OuterWall,
                ..
            } => Some((*x, *y, *z)),
            _ => None,
        })
        .collect();
    assert_eq!(
        path_moves,
        vec![
            (0.0, 0.0, 0.2),
            (10.0, 0.0, 0.2),
            (2.0, 22.5, 0.2),
            (12.0, 22.5, 0.2),
        ],
        "tool-0 stays at model XY; tool-1 shifts by (-18.0, +2.5)"
    );

    // The anchored travel after tool 1 is shifted too.
    let shifted_travel = offset_ir.commands.iter().find_map(|command| match command {
        GCodeCommand::Move {
            x: Some(7.0),
            y: Some(22.5),
            z: None,
            role: ExtrusionRole::Custom(role),
            ..
        } if role == "Travel" => Some((7.0_f32, 22.5_f32)),
        _ => None,
    });
    assert_eq!(
        shifted_travel,
        Some((7.0, 22.5)),
        "anchored travel on tool 1 shifts (25, 20) -> (25 - 18, 20 + 2.5)"
    );

    // Pure-Z hops keep x/y absent in both runs.
    let pure_z = |ir: &GCodeIR| -> Vec<f32> {
        ir.commands
            .iter()
            .filter_map(|command| match command {
                GCodeCommand::Move {
                    x: None,
                    y: None,
                    z: Some(z),
                    ..
                } => Some(*z),
                _ => None,
            })
            .collect()
    };
    assert_eq!(pure_z(&offset_ir), vec![0.7, 0.2]);
    assert_eq!(pure_z(&offset_ir), pure_z(&control_ir));

    let e_values = |ir: &GCodeIR| -> Vec<Option<f32>> {
        ir.commands
            .iter()
            .filter_map(|command| match command {
                GCodeCommand::Move {
                    e,
                    role: ExtrusionRole::OuterWall,
                    ..
                } => Some(*e),
                _ => None,
            })
            .collect()
    };
    assert_eq!(
        e_values(&offset_ir),
        e_values(&control_ir),
        "volumetric e comes from unshifted model-space distances"
    );
    assert_eq!(
        offset_ir.metadata.filament_used_mm, control_ir.metadata.filament_used_mm,
        "filament_used_mm must be invariant under extruder_offset"
    );
    assert!(
        offset_ir
            .metadata
            .filament_used_mm
            .iter()
            .any(|used| *used > 0.0),
        "the fixture must actually extrude filament for the invariant to be observable"
    );
}

/// AC-3: a mid-layer tool change whose active offset changes emits a
/// `Custom("Travel")` continuity move to the same model-space XY in the new
/// offset frame immediately after the `ToolChange`; equal offsets emit none.
#[test]
fn extruder_offset_toolchange_continuity_move() {
    let make_layer = || {
        let mut tool_zero = print_entity_fixture_with_id(
            vec![
                point3_with_width(40.0, 40.0, 0.2),
                point3_with_width(50.0, 40.0, 0.2),
            ],
            ExtrusionRole::OuterWall,
            1,
        );
        tool_zero.tool_index = 0;
        let mut tool_one = print_entity_fixture_with_id(
            vec![
                point3_with_width(60.0, 40.0, 0.2),
                point3_with_width(70.0, 40.0, 0.2),
            ],
            ExtrusionRole::OuterWall,
            2,
        );
        tool_one.tool_index = 1;
        let mut layer = layer_collection_fixture(0, 0.2);
        layer.ordered_entities = vec![tool_zero, tool_one];
        layer.tool_changes = vec![ToolChange {
            after_entity_index: 0,
            from_tool: 0,
            to_tool: 1,
        }];
        layer
    };

    let offset_ir = offset_emitter("0x0", "18x0", vec![0, 1])
        .emit_gcode(&[make_layer()])
        .expect("offset emission must succeed");
    let tool_change_at = position_of(&offset_ir, |c| matches!(c, GCodeCommand::ToolChange { .. }))
        .expect("a ToolChange must be emitted");
    match &offset_ir.commands[tool_change_at + 1] {
        GCodeCommand::Move {
            x,
            y,
            z,
            e,
            f,
            role,
        } => {
            assert_eq!(*x, Some(32.0), "50 - 18 = 32 in the new offset frame");
            assert_eq!(*y, Some(40.0));
            assert_eq!(*z, None);
            assert_eq!(*e, None);
            assert!(f.is_some(), "continuity move uses the travel feedrate");
            assert_eq!(*role, ExtrusionRole::Custom("Travel".to_string()));
        }
        other => panic!("expected the continuity move immediately after ToolChange, got {other:?}"),
    }

    let control_ir = offset_emitter("0x0", "0x0", vec![0, 1])
        .emit_gcode(&[make_layer()])
        .expect("control emission must succeed");
    let control_tool_change = position_of(&control_ir, |c| {
        matches!(c, GCodeCommand::ToolChange { .. })
    })
    .expect("a ToolChange must be emitted in the control run");
    assert!(
        !matches!(
            control_ir.commands[control_tool_change + 1],
            GCodeCommand::Move {
                z: None,
                e: None,
                ..
            }
        ),
        "equal offsets must not emit a continuity move: next command is {:?}",
        control_ir.commands[control_tool_change + 1]
    );
    let control_travel_xy = control_ir
        .commands
        .iter()
        .filter(|command| {
            matches!(
                command,
                GCodeCommand::Move {
                    x: Some(_),
                    y: Some(_),
                    z: None,
                    role: ExtrusionRole::Custom(role),
                    ..
                } if role == "Travel"
            )
        })
        .count();
    assert_eq!(
        control_travel_xy, 0,
        "the zero-offset control fixture has no travel moves at all"
    );
}

// ============================================================================
// Packet 68: physical_extruder_map serializer remapping
// ============================================================================

/// AC-4: `physical_extruder_map` remaps `ToolChange` and `Temperature` wire
/// indices through `filament_map`, across Marlin M104/M109 and RepRapFirmware
/// G10.
#[test]
fn physical_extruder_map_remaps_tool_and_temp() {
    let commands = vec![
        GCodeCommand::ToolChange {
            after_entity_index: 0,
            from: 0,
            to: 0,
        },
        GCodeCommand::ToolChange {
            after_entity_index: 0,
            from: 0,
            to: 1,
        },
        GCodeCommand::Temperature {
            tool: 0,
            celsius: 210.0,
            wait: false,
        },
        GCodeCommand::Temperature {
            tool: 1,
            celsius: 230.0,
            wait: true,
        },
    ];
    let text = DefaultGCodeSerializer::new()
        .with_physical_extruder_map(vec![1, 0])
        .with_filament_map(vec![0, 1])
        .serialize_gcode(&gcode_ir_fixture(commands.clone()))
        .expect("serialization must succeed");
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    assert!(
        lines.contains(&"T1"),
        "logical tool 0 -> physical T1: {lines:?}"
    );
    assert!(
        lines.contains(&"T0"),
        "logical tool 1 -> physical T0: {lines:?}"
    );
    assert!(
        lines.contains(&"M104 T1 S210"),
        "Temperature tool 0 -> M104 T1 S210: {lines:?}"
    );
    assert!(
        lines.contains(&"M109 T0 S230"),
        "Temperature tool 1 -> M109 T0 S230: {lines:?}"
    );

    let rrf = DefaultGCodeSerializer::new()
        .with_flavor(GcodeFlavor::RepRapFirmware)
        .with_physical_extruder_map(vec![1, 0])
        .with_filament_map(vec![0, 1])
        .serialize_gcode(&gcode_ir_fixture(vec![GCodeCommand::Temperature {
            tool: 0,
            celsius: 210.0,
            wait: false,
        }]))
        .expect("RepRapFirmware serialization must succeed");
    assert!(
        rrf.lines().any(|line| line.trim() == "G10 P1 S210"),
        "RepRapFirmware temperature must use the physical P index: {rrf}"
    );

    // Multi-filament mapping: filament_map [0, 0, 1] with physical [1, 0]
    // maps logical tools 0, 1 -> T1 and tool 2 -> T0.
    let multi = DefaultGCodeSerializer::new()
        .with_physical_extruder_map(vec![1, 0])
        .with_filament_map(vec![0, 0, 1])
        .serialize_gcode(&gcode_ir_fixture(vec![
            GCodeCommand::ToolChange {
                after_entity_index: 0,
                from: 0,
                to: 0,
            },
            GCodeCommand::ToolChange {
                after_entity_index: 0,
                from: 0,
                to: 1,
            },
            GCodeCommand::ToolChange {
                after_entity_index: 0,
                from: 1,
                to: 2,
            },
        ]))
        .expect("multi-filament serialization must succeed");
    let tool_lines: Vec<&str> = multi
        .lines()
        .map(str::trim)
        .filter(|line| {
            line.strip_prefix('T')
                .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()))
        })
        .collect();
    assert_eq!(
        tool_lines,
        vec!["T1", "T1", "T0"],
        "filament_map chains tool -> logical extruder -> physical tool"
    );
}

/// AC-5: the identity guards for unauthored `[]` and canonical single-extruder
/// `[0]` preserve AMS `T0..T3` even when `filament_map` maps every tool to
/// extruder 0.
#[test]
fn physical_extruder_map_default_keeps_ams_tools() {
    let commands: Vec<GCodeCommand> = (0..=3)
        .map(|to| GCodeCommand::ToolChange {
            after_entity_index: 0,
            from: 0,
            to,
        })
        .collect();
    for map in [Vec::new(), vec![0]] {
        let text = DefaultGCodeSerializer::new()
            .with_physical_extruder_map(map.clone())
            .with_filament_map(vec![0, 0, 0, 0])
            .serialize_gcode(&gcode_ir_fixture(commands.clone()))
            .expect("serialization must succeed");
        let tool_lines: Vec<&str> = text
            .lines()
            .map(str::trim)
            .filter(|line| {
                line.strip_prefix('T').is_some_and(|rest| {
                    !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit())
                })
            })
            .collect();
        assert_eq!(
            tool_lines,
            vec!["T0", "T1", "T2", "T3"],
            "physical_extruder_map {map:?} must be an identity no-op for AMS tools"
        );
    }
}

// ============================================================================
// Packet 20 AC-17: `tool_change_on_wipe_tower` pre-Tx travel
// ============================================================================

fn toolchange_fixture_emitter(
    tool_change_on_wipe_tower: Option<bool>,
    belt_purge_tower_enabled: bool,
) -> DefaultGCodeEmitter {
    let mut resolved = ResolvedConfig {
        enable_prime_tower: true,
        ..ResolvedConfig::default()
    };
    resolved
        .extensions
        .insert("wipe_tower_x".to_string(), ConfigValue::Float(12.5));
    resolved
        .extensions
        .insert("wipe_tower_y".to_string(), ConfigValue::Float(34.5));
    if let Some(enabled) = tool_change_on_wipe_tower {
        resolved.extensions.insert(
            "tool_change_on_wipe_tower".to_string(),
            ConfigValue::Bool(enabled),
        );
    }
    if belt_purge_tower_enabled {
        resolved.extensions.insert(
            "belt_purge_tower_enabled".to_string(),
            ConfigValue::Bool(true),
        );
    }
    DefaultGCodeEmitter::new("packet-20-toolchange".to_string()).with_resolved_config(resolved)
}

fn toolchange_fixture_layer() -> LayerCollectionIR {
    let entity = |entity_id: u64, x: f32, tool: u32, role: ExtrusionRole| {
        let mut entity = print_entity_fixture_with_id(
            vec![
                point3_with_width(x, 0.0, 0.2),
                point3_with_width(x + 1.0, 0.0, 0.2),
            ],
            role,
            entity_id,
        );
        entity.tool_index = tool;
        entity
    };
    let mut layer = layer_collection_fixture(0, 0.2);
    // The WipeTower entity satisfies the emitter's `MissingToolchangePurge`
    // guard for enable_prime_tower=true.
    layer.ordered_entities = vec![
        entity(1, 0.0, 0, ExtrusionRole::OuterWall),
        entity(2, 10.0, 1, ExtrusionRole::OuterWall),
        entity(3, 20.0, 1, ExtrusionRole::WipeTower),
    ];
    layer.tool_changes = vec![ToolChange {
        after_entity_index: 0,
        from_tool: 0,
        to_tool: 1,
    }];
    layer
}

fn is_tower_travel(command: &GCodeCommand) -> bool {
    matches!(
        command,
        GCodeCommand::Move {
            x: Some(x),
            y: Some(y),
            e: None,
            role: ExtrusionRole::Custom(role),
            ..
        } if (*x - 12.5).abs() < 1e-4
            && (*y - 34.5).abs() < 1e-4
            && role == "Travel"
    )
}

#[test]
fn tool_change_on_wipe_tower_travels_to_tower_before_toolchange() {
    // Enabled: a zero-E travel to the configured tower position immediately
    // precedes the ToolChange command (`GCode.cpp::append_tcr2`).
    let gcode_ir = toolchange_fixture_emitter(Some(true), false)
        .emit_gcode(&[toolchange_fixture_layer()])
        .expect("enabled fixture must emit");
    let tool_change_at = position_of(&gcode_ir, |command| {
        matches!(command, GCodeCommand::ToolChange { .. })
    })
    .expect("a ToolChange must be emitted");
    assert!(
        tool_change_at > 0,
        "ToolChange must have a preceding command"
    );
    let before = &gcode_ir.commands[tool_change_at - 1];
    assert!(
        is_tower_travel(before),
        "immediately before ToolChange must be the zero-E tower travel to (12.5, 34.5); got {before:?} in {:#?}",
        gcode_ir.commands
    );

    // Disabled (default absent and explicit false): no pre-Tx tower travel.
    for disabled in [None, Some(false)] {
        let gcode_ir = toolchange_fixture_emitter(disabled, false)
            .emit_gcode(&[toolchange_fixture_layer()])
            .expect("disabled fixture must emit");
        assert!(
            !gcode_ir.commands.iter().any(is_tower_travel),
            "tool_change_on_wipe_tower={disabled:?} must emit zero pre-Tx tower travels; got {:#?}",
            gcode_ir.commands
        );
        assert!(
            position_of(&gcode_ir, |command| matches!(
                command,
                GCodeCommand::ToolChange { .. }
            ))
            .is_some(),
            "the ToolChange itself must still be emitted"
        );
    }

    // Belt purge tower owns the travel: no duplicate pre-Tx tower move.
    let gcode_ir = toolchange_fixture_emitter(Some(true), true)
        .emit_gcode(&[toolchange_fixture_layer()])
        .expect("belt fixture must emit");
    assert!(
        !gcode_ir.commands.iter().any(is_tower_travel),
        "belt_purge_tower_enabled must suppress the pre-Tx tower travel; got {:#?}",
        gcode_ir.commands
    );
}

// ============================================================================
// Packet orca-feature-gaps_22: restart extra, deretraction speed, Z-lift gate
// ============================================================================

fn unretract_entity(id: u64, tool: u32, z: f32, x: f32) -> PrintEntity {
    let mut entity = print_entity_fixture_with_id(
        vec![
            point3_with_width(x, 0.0, z),
            point3_with_width(x + 1.0, 0.0, z),
        ],
        ExtrusionRole::OuterWall,
        id,
    );
    entity.tool_index = tool;
    entity
}

fn unretract_travel(after_entity_index: u32, length: f32, speed: f32) -> slicer_ir::TravelRetract {
    slicer_ir::TravelRetract {
        after_entity_index,
        length,
        speed,
        is_unretract: true,
        ..Default::default()
    }
}

fn unretract_lengths(ir: &GCodeIR) -> Vec<f32> {
    ir.commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Unretract { length, .. } => Some(*length),
            _ => None,
        })
        .collect()
}

fn unretract_speeds(ir: &GCodeIR) -> Vec<f32> {
    ir.commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Unretract { speed, .. } => Some(*speed),
            _ => None,
        })
        .collect()
}

/// AC-2: `retract_restart_extra` adds to normal unretract length; per-tool
/// `tool_config:1:retract_restart_extra` overrides the global value for tool 1.
#[test]
fn restart_extra_adds_to_unretract() {
    let single_tool_layer = || {
        let mut layer = layer_collection_fixture(0, 0.2);
        layer.ordered_entities = vec![unretract_entity(1, 0, 0.2, 0.0)];
        layer.retracts = vec![unretract_travel(0, 0.8, 30.0)];
        layer
    };

    // Non-default 0.5: 0.8 + 0.5 = 1.3.
    let mut resolved = ResolvedConfig::default();
    resolved
        .extensions
        .insert("retract_restart_extra".to_string(), ConfigValue::Float(0.5));
    let emitter = DefaultGCodeEmitter::new("packet-22".to_string()).with_resolved_config(resolved);
    let ir = emitter.emit_gcode(&[single_tool_layer()]).expect("emit");
    assert_eq!(unretract_lengths(&ir).len(), 1);
    assert!(
        (unretract_lengths(&ir)[0] - 1.3).abs() < 1e-5,
        "0.8 + 0.5 must unretract 1.3, got {:?}",
        unretract_lengths(&ir)
    );

    // Default 0.0: 0.8.
    let default_emitter = DefaultGCodeEmitter::new("packet-22".to_string());
    let ir = default_emitter
        .emit_gcode(&[single_tool_layer()])
        .expect("emit");
    assert!(
        (unretract_lengths(&ir)[0] - 0.8).abs() < 1e-5,
        "default restart extra must leave 0.8, got {:?}",
        unretract_lengths(&ir)
    );

    // Per-tool override: tool 0 keeps 0.5 (1.3), tool 1 uses 0.2 (1.0).
    let mut tool_one = ResolvedConfig::default();
    tool_one
        .extensions
        .insert("retract_restart_extra".to_string(), ConfigValue::Float(0.2));
    let mut global = ResolvedConfig::default();
    global
        .extensions
        .insert("retract_restart_extra".to_string(), ConfigValue::Float(0.5));
    let emitter = DefaultGCodeEmitter::new("packet-22".to_string())
        .with_resolved_config(global)
        .with_tool_configs(BTreeMap::from([(1u32, tool_one)]));

    let ir = emitter
        .emit_gcode(&[single_tool_layer()])
        .expect("tool 0 emit");
    assert!(
        (unretract_lengths(&ir)[0] - 1.3).abs() < 1e-5,
        "tool 0 must unretract 0.8 + 0.5 = 1.3, got {:?}",
        unretract_lengths(&ir)
    );

    // Tool 1: the layer-boundary ToolChange consumes the first unretract's
    // pending toolchange extra (default 0.0 -> 0.8); the second unretract is
    // a normal unretract and uses tool 1's 0.2 -> 1.0.
    let mut tool_one_layer = layer_collection_fixture(0, 0.2);
    tool_one_layer.ordered_entities = vec![unretract_entity(1, 1, 0.2, 0.0)];
    tool_one_layer.retracts = vec![
        unretract_travel(0, 0.8, 30.0),
        unretract_travel(0, 0.8, 30.0),
    ];
    let ir = emitter.emit_gcode(&[tool_one_layer]).expect("tool 1 emit");
    let lengths = unretract_lengths(&ir);
    assert_eq!(lengths.len(), 2, "tool 1 must emit two unretracts");
    assert!(
        (lengths[0] - 0.8).abs() < 1e-5,
        "post-toolchange unretract uses default toolchange extra 0.0 -> 0.8, got {lengths:?}"
    );
    assert!(
        (lengths[1] - 1.0).abs() < 1e-5,
        "tool 1 normal unretract must be 0.8 + 0.2 = 1.0, got {lengths:?}"
    );
}

fn deretraction_fixture_emitter(deretraction_speed: Option<f32>) -> DefaultGCodeEmitter {
    let mut resolved = ResolvedConfig::default();
    if let Some(value) = deretraction_speed {
        resolved.extensions.insert(
            "deretraction_speed".to_string(),
            ConfigValue::Float(f64::from(value)),
        );
    }
    DefaultGCodeEmitter::new("packet-22".to_string()).with_resolved_config(resolved)
}

fn deretraction_fixture_layer() -> LayerCollectionIR {
    let mut layer = layer_collection_fixture(0, 0.2);
    layer.ordered_entities = vec![unretract_entity(1, 0, 0.2, 0.0)];
    layer.retracts = vec![unretract_travel(0, 0.8, 30.0)];
    layer
}

/// AC-4: `deretraction_speed` overrides the unretract feedrate with canonical
/// `Extruder::deretract_speed` half-up rounding `floor(v + 0.5) * 60`; `0.0`
/// falls back to the active tool's retract speed.
#[test]
fn deretraction_speed_overrides_unretract() {
    for (deretraction_speed, expected) in [
        (Some(40.0_f32), 2400.0_f32),
        (Some(29.5), 1800.0),
        (Some(0.0), 1800.0),
        (None, 1800.0),
    ] {
        let emitter = deretraction_fixture_emitter(deretraction_speed);
        let ir = emitter
            .emit_gcode(&[deretraction_fixture_layer()])
            .expect("emit");
        let speeds = unretract_speeds(&ir);
        assert_eq!(speeds.len(), 1, "one unretract expected");
        assert!(
            (speeds[0] - expected).abs() < 1e-4,
            "deretraction_speed={deretraction_speed:?} must emit F={expected}, got {:?}",
            speeds
        );
    }
}

/// AC-N3: negative `deretraction_speed` falls back to retract speed (never a
/// negative or zero `F`), and firmware mode serializes a bare `G11` with no `F`.
#[test]
fn deretraction_speed_negative_falls_back() {
    let emitter = deretraction_fixture_emitter(Some(-5.0));
    let ir = emitter
        .emit_gcode(&[deretraction_fixture_layer()])
        .expect("emit");
    let speeds = unretract_speeds(&ir);
    assert_eq!(speeds.len(), 1);
    assert!(
        speeds[0] > 0.0 && speeds[0].is_finite(),
        "negative deretraction_speed must never emit negative/zero F, got {}",
        speeds[0]
    );
    assert!(
        (speeds[0] - 1800.0).abs() < 1e-4,
        "negative deretraction_speed falls back to retract speed 30 mm/s -> F1800, got {}",
        speeds[0]
    );

    let mut firmware_layer = layer_collection_fixture(0, 0.2);
    firmware_layer.ordered_entities = vec![unretract_entity(1, 0, 0.2, 0.0)];
    let mut firmware_retract = unretract_travel(0, 0.8, 30.0);
    firmware_retract.mode = RetractMode::Firmware;
    firmware_layer.retracts = vec![firmware_retract];
    let ir = emitter
        .emit_gcode(&[firmware_layer])
        .expect("firmware emit");
    let text = DefaultGCodeSerializer::new()
        .serialize_gcode(&ir)
        .expect("serialize");
    let g11_lines: Vec<&str> = text
        .lines()
        .filter(|line| line.trim_start().starts_with("G11"))
        .collect();
    assert_eq!(g11_lines.len(), 1, "expected one G11 line, got {text}");
    assert_eq!(
        g11_lines[0].trim(),
        "G11",
        "firmware unretract must be a bare G11 without F"
    );
}

fn zhop_fixture_layer(
    global_layer_index: u32,
    z: f32,
    role: ExtrusionRole,
    hop_height: f32,
    tool: u32,
) -> LayerCollectionIR {
    let mut layer = layer_collection_fixture(global_layer_index, z);
    let mut entity = print_entity_fixture_with_id(
        vec![
            point3_with_width(0.0, 0.0, z),
            point3_with_width(2.0, 0.0, z),
        ],
        role,
        1,
    );
    entity.tool_index = tool;
    entity.region_key.global_layer_index = global_layer_index;
    layer.ordered_entities = vec![entity];
    layer.z_hops = vec![ZHop {
        after_entity_index: 0,
        hop_height,
    }];
    layer
}

fn lift_up_present(ir: &GCodeIR, target_z: f32) -> bool {
    ir.commands.iter().any(|command| {
        matches!(
            command,
            GCodeCommand::Move {
                x: None,
                y: None,
                z: Some(z),
                e: None,
                ..
            } if (*z - target_z).abs() < 1e-4
        )
    })
}

fn lift_gate_emitter(above: f32, below: f32) -> DefaultGCodeEmitter {
    let mut resolved = ResolvedConfig::default();
    resolved.extensions.insert(
        "retract_lift_above".to_string(),
        ConfigValue::Float(f64::from(above)),
    );
    resolved.extensions.insert(
        "retract_lift_below".to_string(),
        ConfigValue::Float(f64::from(below)),
    );
    DefaultGCodeEmitter::new("packet-22".to_string()).with_resolved_config(resolved)
}

/// AC-5: `retract_lift_above` / `retract_lift_below` use canonical inclusive
/// bounds `z >= above && (z <= below || below == 0)` from
/// `GCodeWriter::lazy_lift` / `eager_lift`.
#[test]
fn lift_bounds_inclusive_gate() {
    let hop_height = 0.4_f32;
    let layer_at = |z: f32| zhop_fixture_layer(0, z, ExtrusionRole::OuterWall, hop_height, 0);

    // (a) above=5.0, below=0.0: 1.0 skips; 5.0 (inclusive) and 10.0 lift.
    let emitter = lift_gate_emitter(5.0, 0.0);
    for (z, expected) in [(1.0_f32, false), (5.0, true), (10.0, true)] {
        let ir = emitter.emit_gcode(&[layer_at(z)]).expect("emit");
        assert_eq!(
            lift_up_present(&ir, z + hop_height),
            expected,
            "above=5 below=0 at z={z}: lift expected {expected}"
        );
    }

    // (b) above=0.0, below=5.0: 1.0 and 5.0 (inclusive) lift; 10.0 skips.
    let emitter = lift_gate_emitter(0.0, 5.0);
    for (z, expected) in [(1.0_f32, true), (5.0, true), (10.0, false)] {
        let ir = emitter.emit_gcode(&[layer_at(z)]).expect("emit");
        assert_eq!(
            lift_up_present(&ir, z + hop_height),
            expected,
            "above=0 below=5 at z={z}: lift expected {expected}"
        );
    }

    // (c) both 0.0: `below == 0` disables the upper bound, all three lift.
    let emitter = lift_gate_emitter(0.0, 0.0);
    for z in [1.0_f32, 5.0, 10.0] {
        let ir = emitter.emit_gcode(&[layer_at(z)]).expect("emit");
        assert!(
            lift_up_present(&ir, z + hop_height),
            "default bounds must lift at z={z}"
        );
    }
}

fn lift_enforce_layers() -> Vec<LayerCollectionIR> {
    let make_entity = |id: u64, x: f32, z: f32, role: ExtrusionRole| {
        let mut entity = print_entity_fixture_with_id(
            vec![
                point3_with_width(x, 0.0, z),
                point3_with_width(x + 1.0, 0.0, z),
            ],
            role,
            id,
        );
        entity.tool_index = 0;
        entity
    };

    let mut layer0 = layer_collection_fixture(0, 0.2);
    layer0.ordered_entities = vec![make_entity(1, 0.0, 0.2, ExtrusionRole::OuterWall)];
    layer0.z_hops = vec![ZHop {
        after_entity_index: 0,
        hop_height: 0.4,
    }];

    let mut layer1 = layer_collection_fixture(1, 0.4);
    layer1.ordered_entities = vec![
        make_entity(2, 0.0, 0.4, ExtrusionRole::OuterWall),
        make_entity(3, 10.0, 0.4, ExtrusionRole::TopSolidInfill),
        make_entity(4, 20.0, 0.4, ExtrusionRole::GapFill),
    ];
    layer1.z_hops = vec![
        ZHop {
            after_entity_index: 0,
            hop_height: 0.5,
        },
        ZHop {
            after_entity_index: 2,
            hop_height: 0.6,
        },
    ];

    let mut layer2 = layer_collection_fixture(2, 0.8);
    layer2.ordered_entities = vec![make_entity(5, 0.0, 0.8, ExtrusionRole::Ironing)];
    layer2.z_hops = vec![ZHop {
        after_entity_index: 0,
        hop_height: 0.7,
    }];

    vec![layer0, layer1, layer2]
}

/// AC-6: `retract_lift_enforce` follows canonical `GCode::retract` surface
/// selection: bottom layer (`m_layer_index == 0`), last non-gap extrusion role
/// (`m_last_notgapfill_extrusion_role` — `GapFill` preserves it).
#[test]
fn lift_enforce_selects_surfaces() {
    // Up-Z values are distinct per Z-hop and never collide with any layer's
    // hop-down Z: layer0 0.2+0.4=0.6, layer1 OuterWall 0.4+0.5=0.9, layer1
    // post-GapFill 0.4+0.6=1.0, layer2 Ironing 0.8+0.7=1.5.
    let hop_zs = [0.6_f32, 0.9, 1.0, 1.5];
    let cases = [
        ("all_surfaces", [true, true, true, true]),
        ("bottom_only", [true, false, false, false]),
        ("top_only", [false, false, true, true]),
        ("top_and_bottom", [true, false, true, true]),
        // Canonical display spelling normalizes to `top_only`.
        ("Top Only", [false, false, true, true]),
    ];
    for (enforce, expected) in cases {
        let mut resolved = ResolvedConfig::default();
        resolved.extensions.insert(
            "retract_lift_enforce".to_string(),
            ConfigValue::String(enforce.to_string()),
        );
        let emitter =
            DefaultGCodeEmitter::new("packet-22".to_string()).with_resolved_config(resolved);
        let ir = emitter.emit_gcode(&lift_enforce_layers()).expect("emit");
        let observed: Vec<bool> = hop_zs.iter().map(|z| lift_up_present(&ir, *z)).collect();
        assert_eq!(
            observed,
            expected.to_vec(),
            "retract_lift_enforce={enforce}: expected lifted hops {expected:?}, got {observed:?}"
        );
    }
}

/// AC-N1: unknown `retract_lift_enforce` fails closed with
/// `GCodeEmitError::Emit` naming the key and all four legal values, even when
/// the layer has no Z-hop.
#[test]
fn lift_enforce_rejects_unknown() {
    let mut resolved = ResolvedConfig::default();
    resolved.extensions.insert(
        "retract_lift_enforce".to_string(),
        ConfigValue::String("sometimes".to_string()),
    );
    let emitter = DefaultGCodeEmitter::new("packet-22".to_string()).with_resolved_config(resolved);
    // No Z-hop on this layer: validation must still run up front.
    let mut layer = layer_collection_fixture(0, 0.2);
    layer.ordered_entities = vec![unretract_entity(1, 0, 0.2, 0.0)];
    let error = emitter
        .emit_gcode(&[layer])
        .expect_err("unknown retract_lift_enforce must fail");
    match error {
        GCodeEmitError::Emit(message) => {
            assert!(
                message.contains("retract_lift_enforce"),
                "error must name retract_lift_enforce: {message}"
            );
            for legal in ["all_surfaces", "top_only", "bottom_only", "top_and_bottom"] {
                assert!(
                    message.contains(legal),
                    "error must list legal value {legal}: {message}"
                );
            }
        }
        other => panic!("expected GCodeEmitError::Emit, got {other:?}"),
    }
}

// ============================================================================
// Packet orca-feature-gaps_23: minimum travel, layer-change retract, wipe,
// firmware retraction, Z-hop shape/slope, and Z offset
// ============================================================================

fn retract_pair(after_entity_index: u32, length: f32, speed: f32) -> Vec<slicer_ir::TravelRetract> {
    let withdraw = slicer_ir::TravelRetract {
        after_entity_index,
        length,
        speed,
        is_unretract: false,
        ..Default::default()
    };
    let restore = slicer_ir::TravelRetract {
        after_entity_index,
        length,
        speed,
        is_unretract: true,
        ..Default::default()
    };
    vec![withdraw, restore]
}

fn outer_wall_entity(id: u64, points: &[(f32, f32, f32)]) -> PrintEntity {
    let mut entity = print_entity_fixture_with_id(
        points
            .iter()
            .map(|&(x, y, z)| point3_with_width(x, y, z))
            .collect(),
        ExtrusionRole::OuterWall,
        id,
    );
    entity.tool_index = 0;
    entity
}

fn retract_lengths_and_modes(ir: &GCodeIR) -> Vec<(f32, RetractMode)> {
    ir.commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Retract { length, mode, .. } => Some((*length, *mode)),
            _ => None,
        })
        .collect()
}

fn unretract_count(ir: &GCodeIR) -> usize {
    ir.commands
        .iter()
        .filter(|command| matches!(command, GCodeCommand::Unretract { .. }))
        .count()
}

fn wipe_move_indices(ir: &GCodeIR) -> Vec<usize> {
    ir.commands
        .iter()
        .enumerate()
        .filter_map(|(index, command)| match command {
            GCodeCommand::Move {
                role: ExtrusionRole::Custom(name),
                ..
            } if name == "Wipe" => Some(index),
            _ => None,
        })
        .collect()
}

/// AC-1: `retraction_minimum_travel` gates the entity retract/unretract pair
/// on the attached travel XY length (`GCode::needs_retraction`).
#[test]
fn minimum_travel_gates_retract() {
    let fixture = || {
        let mut layer = layer_collection_fixture(0, 0.2);
        layer.ordered_entities = vec![
            outer_wall_entity(1, &[(0.0, 0.0, 0.2), (1.0, 0.0, 0.2)]),
            outer_wall_entity(2, &[(10.0, 0.0, 0.2), (11.0, 0.0, 0.2)]),
        ];
        layer.retracts = [retract_pair(0, 0.8, 30.0), retract_pair(1, 0.8, 30.0)].concat();
        layer.travel_moves = vec![
            TravelMove {
                entity_id: 1,
                x: Some(2.0),
                y: Some(0.0),
                ..Default::default()
            },
            TravelMove {
                entity_id: 2,
                x: Some(16.0),
                y: Some(0.0),
                ..Default::default()
            },
        ];
        layer
    };

    // Default threshold 2.0: the 1.0 mm travel is suppressed, the 5.0 mm one
    // keeps its retract/unretract pair.
    let ir = DefaultGCodeEmitter::new("packet-23".to_string())
        .emit_gcode(&[fixture()])
        .expect("emit");
    assert_eq!(
        retract_lengths_and_modes(&ir).len(),
        1,
        "only the 5.0 mm travel (>= 2.0 default) may retract, got {:?}",
        retract_lengths_and_modes(&ir)
    );
    assert_eq!(
        unretract_count(&ir),
        1,
        "the suppressed entity must also skip its unretract"
    );
    let retract_index = ir
        .commands
        .iter()
        .position(|command| matches!(command, GCodeCommand::Retract { .. }))
        .expect("one retract");
    let entity_two_start = ir
        .commands
        .iter()
        .position(|command| {
            matches!(
                command,
                GCodeCommand::Move { x: Some(x), .. } if (*x - 10.0).abs() < 1e-5
            )
        })
        .expect("entity 2 has an extrusion move at x=10");
    let entity_two_travel = ir
        .commands
        .iter()
        .position(|command| {
            matches!(
                command,
                GCodeCommand::Move {
                    x: Some(x),
                    role: ExtrusionRole::Custom(name),
                    ..
                } if name == "Travel" && (*x - 16.0).abs() < 1e-5
            )
        })
        .expect("entity 2 has its travel to x=16");
    assert!(
        retract_index > entity_two_start && retract_index < entity_two_travel,
        "the surviving retract must belong to the 5.0 mm-travel entity"
    );

    // Threshold 0.0 disables the gate: both entities retain their pairs.
    let mut resolved = ResolvedConfig::default();
    resolved.extensions.insert(
        "retraction_minimum_travel".to_string(),
        ConfigValue::Float(0.0),
    );
    let ir = DefaultGCodeEmitter::new("packet-23".to_string())
        .with_resolved_config(resolved)
        .emit_gcode(&[fixture()])
        .expect("emit");
    assert_eq!(
        retract_lengths_and_modes(&ir).len(),
        2,
        "retraction_minimum_travel=0.0 must retract on both travels"
    );
    assert_eq!(unretract_count(&ir), 2);
}

/// AC-2: `retract_when_changing_layer` emits a `Retract` on a Z-changing layer
/// transition using the active tool's `retraction_length`/`retraction_speed`.
#[test]
fn retract_on_layer_change() {
    let layers = || {
        vec![
            layer_with_entity(
                0,
                0.2,
                outer_wall_entity(1, &[(0.0, 0.0, 0.2), (1.0, 0.0, 0.2)]),
            ),
            layer_with_entity(
                1,
                0.4,
                outer_wall_entity(2, &[(0.0, 0.0, 0.4), (1.0, 0.0, 0.4)]),
            ),
        ]
    };

    let mut resolved = ResolvedConfig::default();
    resolved.extensions.insert(
        "retract_when_changing_layer".to_string(),
        ConfigValue::Bool(true),
    );
    resolved
        .extensions
        .insert("retraction_length".to_string(), ConfigValue::Float(1.1));
    resolved
        .extensions
        .insert("retraction_speed".to_string(), ConfigValue::Float(25.0));
    let ir = DefaultGCodeEmitter::new("packet-23".to_string())
        .with_resolved_config(resolved)
        .emit_gcode(&layers())
        .expect("emit");
    let retracts = retract_lengths_and_modes(&ir);
    assert_eq!(
        retracts.len(),
        1,
        "only layer 1 changes Z, got {retracts:?}"
    );
    assert!(
        (retracts[0].0 - 1.1).abs() < 1e-5,
        "layer-change retract uses retraction_length 1.1, got {}",
        retracts[0].0
    );
    let z_marker = ir
        .commands
        .iter()
        .position(|command| matches!(command, GCodeCommand::Raw { text } if text == ";Z:0.4"))
        .expect("layer 1 ;Z marker");
    let first_layer1_move = ir
        .commands
        .iter()
        .enumerate()
        .skip(z_marker)
        .find_map(|(index, command)| matches!(command, GCodeCommand::Move { .. }).then_some(index))
        .expect("layer 1 has a move");
    let retract_index = ir
        .commands
        .iter()
        .position(|command| matches!(command, GCodeCommand::Retract { .. }))
        .expect("one retract");
    assert!(
        retract_index > z_marker && retract_index < first_layer1_move,
        "layer-change retract must precede layer 1's first move \
         (marker {z_marker}, retract {retract_index}, move {first_layer1_move})"
    );
    assert!(
        retracts[0].1 == RetractMode::Gcode,
        "layer-change retract defaults to Gcode mode"
    );

    // Default false: zero layer-change retracts.
    let ir = DefaultGCodeEmitter::new("packet-23".to_string())
        .emit_gcode(&layers())
        .expect("emit");
    assert_eq!(
        retract_lengths_and_modes(&ir).len(),
        0,
        "retract_when_changing_layer defaults to false"
    );
}

/// AC-3: `wipe` + `wipe_distance` retraces the last extrusion segment in
/// reverse, with no wipe when disabled or when the layer has no prior
/// extrusion.
#[test]
fn wipe_emits_move() {
    let fixture = || {
        let mut layer = layer_collection_fixture(0, 0.2);
        layer.ordered_entities = vec![outer_wall_entity(1, &[(0.0, 0.0, 0.2), (10.0, 0.0, 0.2)])];
        layer.retracts = retract_pair(0, 0.8, 30.0);
        layer.travel_moves = vec![TravelMove {
            entity_id: 1,
            x: Some(30.0),
            y: Some(0.0),
            ..Default::default()
        }];
        layer
    };

    let mut resolved = ResolvedConfig::default();
    resolved
        .extensions
        .insert("wipe".to_string(), ConfigValue::Bool(true));
    resolved
        .extensions
        .insert("wipe_distance".to_string(), ConfigValue::Float(2.0));
    let ir = DefaultGCodeEmitter::new("packet-23".to_string())
        .with_resolved_config(resolved)
        .emit_gcode(&[fixture()])
        .expect("emit");
    let wipe_indices = wipe_move_indices(&ir);
    assert_eq!(wipe_indices.len(), 1, "expected one wipe retrace move");
    let wipe_index = wipe_indices[0];
    match &ir.commands[wipe_index] {
        GCodeCommand::Move {
            x, y, z, e, role, ..
        } => {
            assert!(matches!(role, ExtrusionRole::Custom(name) if name == "Wipe"));
            assert!(z.is_none(), "wipe move stays on the layer Z");
            assert!(
                e.is_none(),
                "default 100% before-wipe leaves no during-wipe E"
            );
            let wipe_x = x.expect("wipe x");
            let wipe_y = y.expect("wipe y");
            let dx = wipe_x - 10.0;
            let dy = wipe_y;
            assert!(
                ((dx * dx + dy * dy).sqrt() - 2.0).abs() < 1e-3,
                "wipe move must retrace exactly 2.0 mm from (10,0), got ({wipe_x},{wipe_y})"
            );
            assert!(
                (wipe_x - 8.0).abs() < 1e-3 && wipe_y.abs() < 1e-3,
                "wipe must move (10,0) -> (8,0), got ({wipe_x},{wipe_y})"
            );
        }
        other => panic!("expected wipe Move, got {other:?}"),
    }
    let retract_index = ir
        .commands
        .iter()
        .position(|command| matches!(command, GCodeCommand::Retract { .. }))
        .expect("retract");
    let travel_index = ir
        .commands
        .iter()
        .position(|command| {
            matches!(
                command,
                GCodeCommand::Move {
                    x: Some(x),
                    role: ExtrusionRole::Custom(name),
                    ..
                } if name == "Travel" && (*x - 30.0).abs() < 1e-4
            )
        })
        .expect("travel to x=30");
    assert!(
        retract_index < wipe_index && wipe_index < travel_index,
        "sequence must be retract ({retract_index}) -> wipe ({wipe_index}) -> travel ({travel_index})"
    );

    // Default wipe=false emits zero wipe moves.
    let ir = DefaultGCodeEmitter::new("packet-23".to_string())
        .emit_gcode(&[fixture()])
        .expect("emit");
    assert!(
        wipe_move_indices(&ir).is_empty(),
        "wipe=false must not emit wipe moves"
    );
    assert_eq!(retract_lengths_and_modes(&ir).len(), 1);

    // No prior extrusion in the layer (a single-point entity emits no
    // extrusion segment): wipe stays silent even when enabled.
    let mut resolved = ResolvedConfig::default();
    resolved
        .extensions
        .insert("wipe".to_string(), ConfigValue::Bool(true));
    resolved
        .extensions
        .insert("wipe_distance".to_string(), ConfigValue::Float(2.0));
    let mut empty_layer = layer_collection_fixture(0, 0.2);
    empty_layer.ordered_entities = vec![outer_wall_entity(1, &[(5.0, 0.0, 0.2)])];
    empty_layer.retracts = retract_pair(0, 0.8, 30.0);
    empty_layer.travel_moves = vec![TravelMove {
        entity_id: 1,
        x: Some(30.0),
        y: Some(0.0),
        ..Default::default()
    }];
    let ir = DefaultGCodeEmitter::new("packet-23".to_string())
        .with_resolved_config(resolved)
        .emit_gcode(&[empty_layer])
        .expect("emit");
    assert!(
        wipe_move_indices(&ir).is_empty(),
        "a layer with no prior extrusion must emit no wipe move"
    );
    assert_eq!(
        retract_lengths_and_modes(&ir).len(),
        1,
        "the explicit retract still emits without a wipe path"
    );
}

/// AC-4: canonical `Wipe::calculateWipeRetractionLengths` split of a 2.0 mm
/// retraction into before-wipe, during-wipe, and after-wipe lengths, including
/// the `retract_after_wipe` clamp and the 100%/0% defaults.
#[test]
fn wipe_split_before_during_after() {
    let fixture = || {
        let mut layer = layer_collection_fixture(0, 0.2);
        layer.ordered_entities = vec![outer_wall_entity(1, &[(0.0, 0.0, 0.2), (10.0, 0.0, 0.2)])];
        layer.retracts = retract_pair(0, 2.0, 30.0);
        layer
    };
    let emitter = |before: Option<f64>, after: Option<f64>| {
        let mut resolved = ResolvedConfig::default();
        resolved
            .extensions
            .insert("wipe".to_string(), ConfigValue::Bool(true));
        resolved
            .extensions
            .insert("wipe_distance".to_string(), ConfigValue::Float(10.0));
        if let Some(value) = before {
            resolved.extensions.insert(
                "retract_before_wipe".to_string(),
                ConfigValue::Percent(value),
            );
        }
        if let Some(value) = after {
            resolved.extensions.insert(
                "retract_after_wipe".to_string(),
                ConfigValue::Percent(value),
            );
        }
        DefaultGCodeEmitter::new("packet-23".to_string()).with_resolved_config(resolved)
    };

    // Returns (retract lengths in stream order, total during-wipe E retracted).
    let analyze = |ir: &GCodeIR| -> (Vec<f32>, f32) {
        let last_extrusion = ir
            .commands
            .iter()
            .rposition(|command| {
                matches!(
                    command,
                    GCodeCommand::Move {
                        e: Some(_),
                        role: ExtrusionRole::OuterWall,
                        ..
                    }
                )
            })
            .expect("entity extrusion move");
        let mut acc = match &ir.commands[last_extrusion] {
            GCodeCommand::Move { e: Some(e), .. } => *e,
            _ => unreachable!(),
        };
        let mut retract_lengths = Vec::new();
        let mut during = 0.0_f32;
        for command in &ir.commands[last_extrusion + 1..] {
            match command {
                GCodeCommand::Retract {
                    length,
                    mode: RetractMode::Gcode,
                    ..
                } => {
                    retract_lengths.push(*length);
                    acc -= *length;
                }
                GCodeCommand::Unretract {
                    length,
                    mode: RetractMode::Gcode,
                    ..
                } => {
                    acc += *length;
                }
                GCodeCommand::Move {
                    e: Some(e),
                    role: ExtrusionRole::Custom(name),
                    ..
                } if name == "Wipe" => {
                    let delta = *e - acc;
                    assert!(
                        delta <= 1e-6,
                        "wipe during-retraction must move E negative, got delta {delta}"
                    );
                    during += -delta;
                    acc = *e;
                }
                GCodeCommand::Move { e: Some(e), .. } => acc = *e,
                _ => {}
            }
        }
        (retract_lengths, during)
    };

    // (a) 50% before, 25% after of 2.0 = 1.0 before, 0.5 remaining during, 0.5 after.
    let ir = emitter(Some(50.0), Some(25.0))
        .emit_gcode(&[fixture()])
        .expect("emit");
    let (lengths, during) = analyze(&ir);
    assert_eq!(lengths.len(), 2, "expected pre-wipe + post-wipe retracts");
    assert!(
        (lengths[0] - 1.0).abs() < 1e-4,
        "pre-wipe retract must be 1.0, got {lengths:?}"
    );
    assert!(
        (during - 0.5).abs() < 1e-4,
        "during-wipe retraction must be 0.5, got {during}"
    );
    assert!(
        (lengths[1] - 0.5).abs() < 1e-4,
        "post-wipe retract must be 0.5, got {lengths:?}"
    );
    assert!(
        (lengths[0] + during + lengths[1] - 2.0).abs() < 1e-5,
        "split must sum to the total 2.0 retraction"
    );

    // (b) 80% before, 50% after clamps after to 1 - 0.8 = 0.2:
    // 1.6 before, 0.0 during, 0.4 after.
    let ir = emitter(Some(80.0), Some(50.0))
        .emit_gcode(&[fixture()])
        .expect("emit");
    let (lengths, during) = analyze(&ir);
    assert_eq!(lengths.len(), 2);
    assert!(
        (lengths[0] - 1.6).abs() < 1e-4,
        "clamped pre-wipe retract must be 1.6, got {lengths:?}"
    );
    assert!(
        during.abs() < 1e-5,
        "clamped overflow leaves 0.0 during wipe, got {during}"
    );
    assert!(
        (lengths[1] - 0.4).abs() < 1e-4,
        "clamped post-wipe retract must be 0.4, got {lengths:?}"
    );
    assert!(
        (lengths[0] + during + lengths[1] - 2.0).abs() < 1e-5,
        "clamped split must still sum to 2.0"
    );

    // (c) defaults 100% before, 0% after: full 2.0 before wipe, no post-wipe.
    let ir = emitter(None, None).emit_gcode(&[fixture()]).expect("emit");
    let (lengths, during) = analyze(&ir);
    assert_eq!(
        lengths.len(),
        1,
        "default 100%/0% emits one full pre-wipe retract, got {lengths:?}"
    );
    assert!(
        (lengths[0] - 2.0).abs() < 1e-4,
        "default pre-wipe retract must be 2.0, got {lengths:?}"
    );
    assert!(
        during.abs() < 1e-5,
        "default after/before split leaves 0.0 during wipe, got {during}"
    );

    // (d) short wipe path cap: wipe_path_len 0.1 mm at 30 mm/s retract speed
    // and 60 mm/s wipe speed caps during at 30*0.1/60 = 0.05, rolling the
    // remaining 0.45 into before => 1.0 + 0.45 = 1.45 before, 0.05 during,
    // 0.5 after (sum 2.0).
    let mut resolved = ResolvedConfig::default();
    resolved
        .extensions
        .insert("wipe".to_string(), ConfigValue::Bool(true));
    resolved
        .extensions
        .insert("wipe_distance".to_string(), ConfigValue::Float(0.1));
    resolved.extensions.insert(
        "retract_before_wipe".to_string(),
        ConfigValue::Percent(50.0),
    );
    resolved
        .extensions
        .insert("retract_after_wipe".to_string(), ConfigValue::Percent(25.0));
    let ir = DefaultGCodeEmitter::new("packet-23".to_string())
        .with_resolved_config(resolved)
        .emit_gcode(&[fixture()])
        .expect("emit");
    let (lengths, during) = analyze(&ir);
    assert_eq!(lengths.len(), 2);
    assert!(
        (lengths[0] - 1.45).abs() < 1e-4,
        "short wipe path rolls excess 0.45 into before -> 1.45, got {lengths:?}"
    );
    assert!(
        (during - 0.05).abs() < 1e-4,
        "short wipe path caps during at 0.05, got {during}"
    );
    assert!(
        (lengths[1] - 0.5).abs() < 1e-4,
        "post-wipe stays 0.5, got {lengths:?}"
    );
    assert!(
        (lengths[0] + during + lengths[1] - 2.0).abs() < 1e-5,
        "short-path split still sums to 2.0"
    );
}

/// AC-5: `use_firmware_retraction` forces every emitted retract/unretract to
/// `RetractMode::Firmware` (`G10`/`G11`); false preserves per-command modes.
#[test]
fn firmware_mode_selects_g10_g11() {
    let layer_with_mode = |mode: RetractMode| {
        let mut layer = layer_collection_fixture(0, 0.2);
        layer.ordered_entities = vec![outer_wall_entity(1, &[(0.0, 0.0, 0.2), (10.0, 0.0, 0.2)])];
        layer.retracts = vec![
            // exhaustive: retraction fixture pins every TravelRetract field.
            slicer_ir::TravelRetract {
                after_entity_index: 0,
                length: 0.8,
                speed: 30.0,
                is_unretract: false,
                mode,
            },
            // exhaustive: retraction fixture pins every TravelRetract field.
            slicer_ir::TravelRetract {
                after_entity_index: 0,
                length: 0.8,
                speed: 30.0,
                is_unretract: true,
                mode,
            },
        ];
        layer
    };

    let mut resolved = ResolvedConfig::default();
    resolved.extensions.insert(
        "use_firmware_retraction".to_string(),
        ConfigValue::Bool(true),
    );
    let ir = DefaultGCodeEmitter::new("packet-23".to_string())
        .with_resolved_config(resolved)
        .emit_gcode(&[layer_with_mode(RetractMode::Gcode)])
        .expect("emit");
    let retracts = retract_lengths_and_modes(&ir);
    assert_eq!(retracts.len(), 1, "one entity retract");
    assert!(
        retracts
            .iter()
            .all(|(_, mode)| *mode == RetractMode::Firmware),
        "use_firmware_retraction=true must force Retract to Firmware: {retracts:?}"
    );
    let unretracts: Vec<RetractMode> = ir
        .commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Unretract { mode, .. } => Some(*mode),
            _ => None,
        })
        .collect();
    assert_eq!(unretracts, vec![RetractMode::Firmware]);
    let text = DefaultGCodeSerializer::new()
        .serialize_gcode(&ir)
        .expect("serialize");
    assert!(
        text.lines().any(|line| line.trim() == "G10"),
        "firmware retract must serialize as G10:\n{text}"
    );
    assert!(
        text.lines().any(|line| line.trim() == "G11"),
        "firmware unretract must serialize as G11:\n{text}"
    );

    // Default false passes TravelRetract.mode through per command.
    let mut layer = layer_collection_fixture(0, 0.2);
    layer.ordered_entities = vec![
        outer_wall_entity(1, &[(0.0, 0.0, 0.2), (10.0, 0.0, 0.2)]),
        outer_wall_entity(2, &[(20.0, 0.0, 0.2), (30.0, 0.0, 0.2)]),
    ];
    layer.retracts = vec![
        // exhaustive: retraction fixture pins every TravelRetract field.
        slicer_ir::TravelRetract {
            after_entity_index: 0,
            length: 0.8,
            speed: 30.0,
            is_unretract: false,
            mode: RetractMode::Gcode,
        },
        // exhaustive: retraction fixture pins every TravelRetract field.
        slicer_ir::TravelRetract {
            after_entity_index: 0,
            length: 0.8,
            speed: 30.0,
            is_unretract: true,
            mode: RetractMode::Firmware,
        },
        // exhaustive: retraction fixture pins every TravelRetract field.
        slicer_ir::TravelRetract {
            after_entity_index: 1,
            length: 0.8,
            speed: 30.0,
            is_unretract: false,
            mode: RetractMode::Firmware,
        },
        // exhaustive: retraction fixture pins every TravelRetract field.
        slicer_ir::TravelRetract {
            after_entity_index: 1,
            length: 0.8,
            speed: 30.0,
            is_unretract: true,
            mode: RetractMode::Gcode,
        },
    ];
    let ir = DefaultGCodeEmitter::new("packet-23".to_string())
        .emit_gcode(&[layer])
        .expect("emit");
    let modes: Vec<RetractMode> = retract_lengths_and_modes(&ir)
        .into_iter()
        .map(|(_, mode)| mode)
        .collect();
    assert_eq!(
        modes,
        vec![RetractMode::Gcode, RetractMode::Firmware],
        "false must preserve per-command retract modes"
    );
    let unretract_modes: Vec<RetractMode> = ir
        .commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Unretract { mode, .. } => Some(*mode),
            _ => None,
        })
        .collect();
    assert_eq!(
        unretract_modes,
        vec![RetractMode::Firmware, RetractMode::Gcode],
        "false must preserve per-command unretract modes"
    );
}

fn hop_fixture(travel_dest_x: f32) -> LayerCollectionIR {
    let mut layer = layer_collection_fixture(0, 0.2);
    layer.ordered_entities = vec![outer_wall_entity(1, &[(0.0, 0.0, 0.2), (1.0, 0.0, 0.2)])];
    layer.z_hops = vec![ZHop {
        after_entity_index: 0,
        hop_height: 0.4,
    }];
    layer.travel_moves = vec![TravelMove {
        entity_id: 1,
        x: Some(travel_dest_x),
        y: Some(0.0),
        ..Default::default()
    }];
    layer
}

fn hop_up_move(ir: &GCodeIR) -> &GCodeCommand {
    ir.commands
        .iter()
        .find(|command| {
            matches!(
                command,
                GCodeCommand::Move {
                    z: Some(z),
                    role: ExtrusionRole::Custom(name),
                    ..
                } if name == "Travel" && (*z - 0.6).abs() < 1e-4
            )
        })
        .expect("Z-hop up to layer_z + 0.4")
}

fn hop_emitter(z_hop_types: Option<&str>) -> DefaultGCodeEmitter {
    let mut resolved = ResolvedConfig::default();
    if let Some(value) = z_hop_types {
        resolved.extensions.insert(
            "z_hop_types".to_string(),
            ConfigValue::String(value.to_string()),
        );
    }
    resolved
        .extensions
        .insert("travel_slope".to_string(), ConfigValue::Float(3.0));
    DefaultGCodeEmitter::new("packet-23".to_string()).with_resolved_config(resolved)
}

/// AC-6: `z_hop_types` + `travel_slope` select vertical vs diagonal lift shape,
/// with slope fallback on steep/zero-XY travels and canonical display strings.
#[test]
fn hop_type_selects_shape() {
    // normal -> vertical-only lift.
    let ir = hop_emitter(Some("normal"))
        .emit_gcode(&[hop_fixture(21.0)])
        .expect("emit");
    match hop_up_move(&ir) {
        GCodeCommand::Move { x, y, z, .. } => {
            assert!(x.is_none() && y.is_none(), "normal lift is vertical-only");
            assert!((z.expect("hop z") - 0.6).abs() < 1e-4);
        }
        _ => unreachable!(),
    }

    // slope with a 20.0 mm travel at 3 degrees -> diagonal lead-in of
    // 0.4 / tan(3 degrees) = 7.6324 mm in X.
    let expected_extent = 0.4_f32 / 3.0_f32.to_radians().tan();
    let ir = hop_emitter(Some("slope"))
        .emit_gcode(&[hop_fixture(21.0)])
        .expect("emit");
    let diagonal_x = match hop_up_move(&ir) {
        GCodeCommand::Move {
            x: Some(x),
            y: Some(y),
            z: Some(z),
            ..
        } => {
            assert!(y.abs() < 1e-4, "slope lead-in must stay on the travel ray");
            assert!((*z - 0.6).abs() < 1e-4);
            *x
        }
        other => panic!("slope lift must be diagonal, got {other:?}"),
    };
    let extent = diagonal_x - 1.0;
    assert!(
        (extent - expected_extent).abs() < 1e-3,
        "slope XY extent must be 0.4/tan(3 deg) = {expected_extent}, got {extent}"
    );

    // Canonical display spelling parses identically to the wire key.
    let ir_display = hop_emitter(Some("Slope Lift"))
        .emit_gcode(&[hop_fixture(21.0)])
        .expect("emit");
    match hop_up_move(&ir_display) {
        GCodeCommand::Move {
            x: Some(x),
            y: Some(y),
            z: Some(z),
            ..
        } => {
            assert!(
                (*x - diagonal_x).abs() < 1e-4,
                "\"Slope Lift\" must match \"slope\""
            );
            assert!(y.abs() < 1e-4);
            assert!((*z - 0.6).abs() < 1e-4);
        }
        other => panic!("\"Slope Lift\" must produce the diagonal lift, got {other:?}"),
    }

    // steep travel (2.0 mm < dz / tan(3 deg)): atan2(0.4, 2.0) >= 3 degrees ->
    // falls back to vertical-only lift.
    let ir = hop_emitter(Some("slope"))
        .emit_gcode(&[hop_fixture(3.0)])
        .expect("emit");
    match hop_up_move(&ir) {
        GCodeCommand::Move { x, y, z, .. } => {
            assert!(
                x.is_none() && y.is_none(),
                "steep travel must fall back to a vertical lift"
            );
            assert!((z.expect("hop z") - 0.6).abs() < 1e-4);
        }
        _ => unreachable!(),
    }

    // Zero-XY travel (no travel move) falls back to vertical-only lift.
    let mut no_travel = hop_fixture(1.0);
    no_travel.travel_moves.clear();
    let ir = hop_emitter(Some("slope"))
        .emit_gcode(&[no_travel])
        .expect("emit");
    assert!(
        matches!(
            hop_up_move(&ir),
            GCodeCommand::Move {
                x: None,
                y: None,
                ..
            }
        ),
        "zero-XY travel must fall back to a vertical lift"
    );

    // Spiral Lift is accepted by the parser and falls back to a vertical lift
    // until helical arc emission lands.
    let ir_spiral = hop_emitter(Some("Spiral Lift"))
        .emit_gcode(&[hop_fixture(21.0)])
        .expect("emit");
    match hop_up_move(&ir_spiral) {
        GCodeCommand::Move { x, y, z, .. } => {
            assert!(
                x.is_none() && y.is_none(),
                "spiral fallback must be vertical-only until helical arcs land"
            );
            assert!((z.expect("hop z") - 0.6).abs() < 1e-4);
        }
        _ => unreachable!(),
    }

    // Default z_hop_types is slope: the long travel still lifts diagonally.
    let ir_default = hop_emitter(None)
        .emit_gcode(&[hop_fixture(21.0)])
        .expect("emit");
    assert!(
        matches!(
            hop_up_move(&ir_default),
            GCodeCommand::Move {
                x: Some(_),
                y: Some(_),
                ..
            }
        ),
        "default z_hop_types=slope must produce a diagonal lift on a long travel"
    );
}

/// AC-N1: unknown `z_hop_types` fails closed naming the key and four values.
#[test]
fn hop_type_rejects_unknown() {
    let mut resolved = ResolvedConfig::default();
    resolved.extensions.insert(
        "z_hop_types".to_string(),
        ConfigValue::String("helicopter".to_string()),
    );
    let emitter = DefaultGCodeEmitter::new("packet-23".to_string()).with_resolved_config(resolved);
    // No Z-hop on the layer: preflight must still reject the value.
    let layer = layer_with_entity(
        0,
        0.2,
        outer_wall_entity(1, &[(0.0, 0.0, 0.2), (1.0, 0.0, 0.2)]),
    );
    let error = emitter
        .emit_gcode(&[layer])
        .expect_err("unknown z_hop_types must fail");
    match error {
        GCodeEmitError::Emit(message) => {
            assert!(
                message.contains("z_hop_types"),
                "error must name z_hop_types: {message}"
            );
            for legal in ["auto", "normal", "slope", "spiral"] {
                assert!(
                    message.contains(legal),
                    "error must list legal value {legal}: {message}"
                );
            }
        }
        other => panic!("expected GCodeEmitError::Emit, got {other:?}"),
    }
}

/// AC-7: `z_offset` shifts every emitted Move Z coordinate while `;Z:`
/// layer-change comments stay unshifted.
#[test]
fn z_offset_shifts_targets() {
    let layers = || {
        vec![
            {
                let mut layer = hop_fixture(21.0);
                layer.z = 0.2;
                layer
            },
            {
                let mut layer = layer_collection_fixture(1, 0.4);
                layer.ordered_entities =
                    vec![outer_wall_entity(2, &[(0.0, 0.0, 0.4), (1.0, 0.0, 0.4)])];
                layer.z_hops = vec![ZHop {
                    after_entity_index: 0,
                    hop_height: 0.4,
                }];
                layer
            },
        ]
    };
    let move_zs = |ir: &GCodeIR| -> Vec<f32> {
        ir.commands
            .iter()
            .filter_map(|command| match command {
                GCodeCommand::Move { z: Some(z), .. } => Some(*z),
                _ => None,
            })
            .collect()
    };
    let z_comments = |ir: &GCodeIR| -> Vec<String> {
        ir.commands
            .iter()
            .filter_map(|command| match command {
                GCodeCommand::Raw { text } if text.starts_with(";Z:") => Some(text.clone()),
                _ => None,
            })
            .collect()
    };

    let mut shifted_config = ResolvedConfig::default();
    shifted_config
        .extensions
        .insert("z_offset".to_string(), ConfigValue::Float(0.5));
    shifted_config.extensions.insert(
        "z_hop_types".to_string(),
        ConfigValue::String("normal".into()),
    );
    let shifted = DefaultGCodeEmitter::new("packet-23".to_string())
        .with_resolved_config(shifted_config)
        .emit_gcode(&layers())
        .expect("emit");

    let mut baseline_config = ResolvedConfig::default();
    baseline_config
        .extensions
        .insert("z_offset".to_string(), ConfigValue::Float(0.0));
    baseline_config.extensions.insert(
        "z_hop_types".to_string(),
        ConfigValue::String("normal".into()),
    );
    let baseline = DefaultGCodeEmitter::new("packet-23".to_string())
        .with_resolved_config(baseline_config)
        .emit_gcode(&layers())
        .expect("emit");

    let shifted_zs = move_zs(&shifted);
    let baseline_zs = move_zs(&baseline);
    assert!(
        !baseline_zs.is_empty() && baseline_zs.len() == shifted_zs.len(),
        "both runs must emit the same number of Z moves"
    );
    for (base, shifted_z) in baseline_zs.iter().zip(&shifted_zs) {
        assert!(
            (*shifted_z - (*base + 0.5)).abs() < 1e-4,
            "every Move.z must equal base + 0.5, got baseline {base} vs shifted {shifted_z}"
        );
    }
    assert!(
        baseline_zs.iter().any(|z| (*z - 0.6).abs() < 1e-4),
        "baseline fixture must include a 0.2 + 0.4 Z-hop (got {baseline_zs:?})"
    );
    assert!(
        shifted_zs.iter().any(|z| (*z - 1.1).abs() < 1e-4),
        "shifted fixture must include the 0.6 + 0.5 Z-hop (got {shifted_zs:?})"
    );
    assert_eq!(
        z_comments(&shifted),
        vec![";Z:0.2".to_string(), ";Z:0.4".to_string()],
        "layer-change ;Z: comments must stay unshifted"
    );
    assert_eq!(
        z_comments(&shifted),
        z_comments(&baseline),
        ";Z: comments must match baseline exactly"
    );

    // Default (absent) z_offset matches an explicit 0.0 baseline.
    let default_ir = DefaultGCodeEmitter::new("packet-23".to_string())
        .emit_gcode(&layers())
        .expect("emit");
    assert_eq!(
        move_zs(&default_ir),
        baseline_zs,
        "default z_offset=0.0 must match baseline Move.z exactly"
    );
}
