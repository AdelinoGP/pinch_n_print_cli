//! Packet 58 step 3: object-major emission — per-instance row partition and
//! side-table remap.
//!
//! Canonical `GCode::_do_export` (`src/libslic3r/GCode.cpp`) exports a
//! `print_sequence = "by object"` job as N independent single-object passes:
//! instances are visited in model order (upstream `sort_object_instances_by_model_order`;
//! this port uses `MeshIR.objects` order, recorded divergence 1) and each one
//! goes through the single-object `GCode::process_layers` overload, so an
//! object carries only its own layers, its own tool sequence and its own
//! side-table anchors. This file pins that partition at the emitter boundary:
//!
//! - AC-1 `object_major_order`: every row of object A precedes every row of
//!   object B, the `;Z:` sequence restarts at the instance boundary, and the
//!   `;OBJECT:<id>` markers follow `MeshIR.objects` order.
//! - AC-2 `side_table_remap`: the index-anchored tables are remapped onto the
//!   filtered entity vector, and an anchor on another object's entity is
//!   dropped rather than clamped.
//! - AC-4 `tool_rotation_resets_per_instance`: the cross-layer tool-rotation
//!   carry restarts at each instance; the by-layer run of the same fixture
//!   still chains the previous layer's ending tool (negative control).
//! - AC-N3 `no_anchor_aliasing`: a retract anchored after another object's
//!   entity must not fire after an unrelated kept entity.
//!
//! All fixtures are hand-built `Vec<LayerCollectionIR>`; no slice runs.

#![allow(missing_docs)]

use slicer_gcode::{partition_instance_rows, DefaultGCodeEmitter, GCodeEmitter};
use slicer_ir::{
    ConfigValue, EntitySpeedProfile, ExtrusionPath3D, ExtrusionRole, GCodeCommand, LayerAnnotation,
    LayerAnnotationKind, LayerCollectionIR, ObjectMesh, Point3WithWidth, PrintEntity, RegionKey,
    ResolvedConfig, RetractMode, ToolChange, TravelMove, TravelRetract, ZHop,
};
use slicer_sdk::test_support::fixtures::{extrusion_path3d_base, print_entity_base};

const OBJECT_A: &str = "obj-a";
const OBJECT_B: &str = "obj-b";

// ============================================================================
// Fixtures
// ============================================================================

fn pt(x: f32, y: f32, z: f32) -> Point3WithWidth {
    Point3WithWidth {
        x,
        y,
        z,
        width: 0.4,
        flow_factor: 1.0,
        ..Default::default()
    }
}

/// One two-point `OuterWall` entity owned by `object`, at a distinctive X so the
/// emitted move order is readable (`[x, x + 1]`, both at `z`).
fn entity(object: &str, entity_id: u64, x: f32, z: f32, tool: u32) -> PrintEntity {
    PrintEntity {
        entity_id,
        path: ExtrusionPath3D {
            points: vec![pt(x, 20.0, z), pt(x + 1.0, 20.0, z)],
            ..extrusion_path3d_base(ExtrusionRole::OuterWall)
        },
        tool_index: tool,
        region_key: RegionKey {
            global_layer_index: 0,
            object_id: object.to_string(),
            region_id: tool as u64,
            variant_chain: Vec::new(),
        },
        ..print_entity_base(ExtrusionRole::OuterWall)
    }
}

fn row(global_layer_index: u32, z: f32, entities: Vec<PrintEntity>) -> LayerCollectionIR {
    LayerCollectionIR {
        global_layer_index,
        z,
        ordered_entities: entities,
        ..LayerCollectionIR::default()
    }
}

fn object(id: &str) -> ObjectMesh {
    ObjectMesh {
        id: id.to_string(),
        ..Default::default()
    }
}

/// Resolved config carrying `print_sequence`. The key is a packet-57
/// `HOST_RUNTIME_KEYS` row read through `ResolvedConfig::sequential_print_config`,
/// not a typed field (`ResolvedConfig`'s Postcard layout is frozen).
fn config(print_sequence: &str) -> ResolvedConfig {
    let mut config = ResolvedConfig::default();
    config.extensions.insert(
        "print_sequence".to_string(),
        ConfigValue::String(print_sequence.to_string()),
    );
    config
}

fn emitter(print_sequence: &str) -> DefaultGCodeEmitter {
    DefaultGCodeEmitter::new("by-object-step-3-test".to_string())
        .with_resolved_config(config(print_sequence))
}

// ============================================================================
// Test-side stream readers (independent of the emitter's formatting helpers)
// ============================================================================

/// Remainders of every `Raw` command that starts with `prefix`.
fn raw_values<'a>(commands: &'a [GCodeCommand], prefix: &str) -> Vec<&'a str> {
    commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Raw { text } => text.strip_prefix(prefix),
            _ => None,
        })
        .collect()
}

fn numbers_from_raw(commands: &[GCodeCommand], prefix: &str) -> Vec<f32> {
    raw_values(commands, prefix)
        .into_iter()
        .map(|raw| {
            raw.parse::<f32>().unwrap_or_else(|error| {
                panic!("{prefix} marker must carry a number, got {raw:?}: {error}")
            })
        })
        .collect()
}

/// X of every emitted `Move` that sets one (travel moves and Z hops carry none).
fn move_xs(commands: &[GCodeCommand]) -> Vec<f32> {
    commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Move { x: Some(x), .. } => Some(*x),
            _ => None,
        })
        .collect()
}

/// `(after_entity_index, from, to)` of every emitted tool change.
fn tool_changes(commands: &[GCodeCommand]) -> Vec<(u32, u32, u32)> {
    commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::ToolChange {
                after_entity_index,
                from,
                to,
            } => Some((*after_entity_index, *from, *to)),
            _ => None,
        })
        .collect()
}

/// `(length, speed)` of every emitted retract, in stream order.
fn retracts(commands: &[GCodeCommand]) -> Vec<(f32, f32)> {
    commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Retract { length, speed, .. } => Some((*length, *speed)),
            _ => None,
        })
        .collect()
}

fn index_of_raw(commands: &[GCodeCommand], text: &str) -> usize {
    commands
        .iter()
        .position(|command| matches!(command, GCodeCommand::Raw { text: raw } if raw == text))
        .unwrap_or_else(|| panic!("command stream must contain the raw line {text:?}"))
}

// ============================================================================
// AC-1 — object-major order
// ============================================================================

/// AC-1. Canonical `GCode::_do_export` runs the single-object
/// `GCode::process_layers` overload per instance, so all three of object A's
/// rows precede any row of object B, `;Z:` decreases at the instance boundary,
/// and the `;OBJECT:` markers appear in `MeshIR.objects` order.
///
/// Falsified by: a single whole-collection pass (the Z sequence would be
/// non-decreasing and only one marker could appear), an instance loop that
/// visits objects out of order, or a missing per-instance carry reset — both
/// objects are `OuterWall`, so without the `prev_role` reset the second
/// instance emits no `;TYPE:` at all, and without the `prev_layer_z` reset its
/// first `;HEIGHT:` would be `0.2 - 0.6 = -0.4`.
#[test]
fn object_major_order() {
    let rows = vec![
        row(
            0,
            0.2,
            vec![
                entity(OBJECT_A, 101, 10.0, 0.2, 0),
                entity(OBJECT_B, 201, 20.0, 0.2, 0),
            ],
        ),
        row(
            1,
            0.4,
            vec![
                entity(OBJECT_A, 102, 10.0, 0.4, 0),
                entity(OBJECT_B, 202, 20.0, 0.4, 0),
            ],
        ),
        row(
            2,
            0.6,
            vec![
                entity(OBJECT_A, 103, 10.0, 0.6, 0),
                entity(OBJECT_B, 203, 20.0, 0.6, 0),
            ],
        ),
    ];
    let objects = vec![object(OBJECT_A), object(OBJECT_B)];

    let gcode = emitter("by object")
        .emit_gcode_for(&rows, &objects)
        .expect("by-object emission");
    let commands = &gcode.commands;

    // Ruling 2: one marker per non-empty instance, including the first.
    assert_eq!(
        raw_values(commands, ";OBJECT:"),
        vec!["obj-a", "obj-b"],
        "markers must follow MeshIR.objects order and cover every instance"
    );

    let z_values = numbers_from_raw(commands, ";Z:");
    assert_eq!(
        z_values,
        vec![0.2, 0.4, 0.6, 0.2, 0.4, 0.6],
        "object A's three rows must precede object B's three rows"
    );
    assert!(
        z_values[3] < z_values[2],
        "the ;Z: sequence must restart (decrease) at the instance boundary, got {z_values:?}"
    );

    // Every emitted entity move, in stream order: A's six, then B's six.
    assert_eq!(
        move_xs(commands),
        vec![10.0, 11.0, 10.0, 11.0, 10.0, 11.0, 20.0, 21.0, 20.0, 21.0, 20.0, 21.0],
        "object-contiguous move order: all of A's moves before any of B's"
    );

    // Per-instance carry reset (packet 58 per-instance state contract).
    assert_eq!(
        raw_values(commands, ";TYPE:"),
        vec!["Outer wall", "Outer wall"],
        "each instance must re-state its first entity's ;TYPE: marker"
    );
    assert_eq!(
        numbers_from_raw(commands, ";HEIGHT:"),
        vec![0.2, 0.2, 0.2, 0.2, 0.2, 0.2],
        "each instance's first row ;HEIGHT: is the initial layer height, not a delta across objects"
    );
}

// ============================================================================
// AC-2 — side-table remap
// ============================================================================

/// AC-2. One row holds object A's entities at original indices `{0, 2}` and
/// object B's at `{1, 3}`. Object A's partition keeps two entities; the retract,
/// z-hop and annotation anchored at index 2 must move to index 1, the travel
/// move and speed profile keyed by A's `entity_id` must survive, B's must not,
/// and the tool change anchored at index 3 (another object's entity) must be
/// **dropped**, never clamped onto A's last entity.
///
/// Canonical reference: `GCode::_do_export` gives each instance only its own
/// `process_layers` input, so a side-table row attached to another object's
/// path never reaches the instance.
#[test]
fn side_table_remap() {
    let mut source = row(
        0,
        0.2,
        vec![
            entity(OBJECT_A, 101, 10.0, 0.2, 0),
            entity(OBJECT_B, 201, 50.0, 0.2, 0),
            entity(OBJECT_A, 102, 30.0, 0.2, 1),
            entity(OBJECT_B, 202, 60.0, 0.2, 0),
        ],
    );
    source.tool_changes = vec![
        ToolChange {
            after_entity_index: 0,
            from_tool: 0,
            to_tool: 1,
        },
        ToolChange {
            after_entity_index: 3,
            from_tool: 1,
            to_tool: 0,
        },
    ];
    source.z_hops = vec![ZHop {
        after_entity_index: 2,
        hop_height: 0.4,
    }];
    source.retracts = vec![TravelRetract {
        after_entity_index: 2,
        length: 0.8,
        speed: 40.0,
        ..TravelRetract::default()
    }];
    source.annotations = vec![
        LayerAnnotation {
            after_entity_index: 2,
            kind: LayerAnnotationKind::Comment("after-a2".to_string()),
        },
        LayerAnnotation {
            after_entity_index: 1,
            kind: LayerAnnotationKind::Comment("after-b1".to_string()),
        },
    ];
    source.travel_moves = vec![
        TravelMove {
            entity_id: 101,
            x: Some(9.0),
            y: Some(9.0),
            f: Some(6000.0),
            ..TravelMove::default()
        },
        TravelMove {
            entity_id: 201,
            x: Some(79.0),
            y: Some(9.0),
            f: Some(6000.0),
            ..TravelMove::default()
        },
    ];
    source.speed_profiles = vec![
        EntitySpeedProfile {
            entity_id: 102,
            factors: vec![2.0],
        },
        EntitySpeedProfile {
            entity_id: 202,
            factors: vec![3.0],
        },
    ];

    let partitioned = partition_instance_rows(std::slice::from_ref(&source), OBJECT_A);
    assert_eq!(partitioned.len(), 1, "the row keeps one entity of object A");
    let a_row = &partitioned[0];

    assert_eq!(
        a_row
            .ordered_entities
            .iter()
            .map(|entity| entity.entity_id)
            .collect::<Vec<_>>(),
        vec![101, 102],
        "object A's entities, in their authored relative order"
    );
    assert_eq!(
        a_row.tool_changes,
        vec![ToolChange {
            after_entity_index: 0,
            from_tool: 0,
            to_tool: 1,
        }],
        "the anchor at 0 is remapped, and the anchor at 3 (object B's entity) is dropped, not clamped"
    );
    assert_eq!(
        a_row.z_hops,
        vec![ZHop {
            after_entity_index: 1,
            hop_height: 0.4,
        }],
        "the z-hop anchor moves from original index 2 to kept index 1"
    );
    assert_eq!(
        a_row.retracts,
        vec![TravelRetract {
            after_entity_index: 1,
            length: 0.8,
            speed: 40.0,
            ..TravelRetract::default()
        }],
        "the retract anchor moves from original index 2 to kept index 1"
    );
    assert_eq!(
        a_row.annotations,
        vec![LayerAnnotation {
            after_entity_index: 1,
            kind: LayerAnnotationKind::Comment("after-a2".to_string()),
        }],
        "the annotation anchored on A is remapped; the one anchored on B's entity is dropped"
    );
    assert_eq!(
        a_row
            .travel_moves
            .iter()
            .map(|travel| travel.entity_id)
            .collect::<Vec<_>>(),
        vec![101],
        "travel moves are filtered by kept entity_id"
    );
    assert_eq!(
        a_row
            .speed_profiles
            .iter()
            .map(|profile| profile.entity_id)
            .collect::<Vec<_>>(),
        vec![102],
        "speed profiles are filtered by kept entity_id"
    );

    // The same row's object-B partition keeps B's side-table rows: an anchor
    // follows its own entity, it is not globally dropped.
    let b_partitioned = partition_instance_rows(std::slice::from_ref(&source), OBJECT_B);
    let b_row = &b_partitioned[0];
    assert_eq!(
        b_row
            .ordered_entities
            .iter()
            .map(|entity| entity.entity_id)
            .collect::<Vec<_>>(),
        vec![201, 202]
    );
    assert_eq!(
        b_row.tool_changes,
        vec![ToolChange {
            after_entity_index: 1,
            from_tool: 1,
            to_tool: 0,
        }],
        "B's tool change (original anchor 3) is remapped to B's kept index 1"
    );

    // End to end through the emitter: object A's instance emits exactly the one
    // remapped tool change. A clamp of the dropped anchor onto kept index 1
    // would add a second `1 -> 0` tool change after A's last entity.
    let gcode = emitter("by object")
        .emit_gcode_for(
            std::slice::from_ref(&source),
            &[object(OBJECT_A), object(OBJECT_B)],
        )
        .expect("by-object emission");
    let a_instance = &gcode.commands[..index_of_raw(&gcode.commands, ";OBJECT:obj-b")];
    assert_eq!(
        tool_changes(a_instance),
        vec![(0, 0, 1)],
        "A's instance must emit only the remapped 0 -> 1 tool change"
    );
    assert_eq!(
        retracts(a_instance),
        vec![(0.8, 40.0)],
        "A's instance must emit the retract anchored on its own last entity"
    );
}

// ============================================================================
// AC-4 — tool rotation resets per instance
// ============================================================================

/// AC-4. Object A's single row ends on tool 1; object B's first row is
/// authored `[tool 0, tool 1]`. Whole-vector rotation chains A's ending tool
/// into B's first layer (moving B's tool-1 cluster to the front), which is what
/// the by-layer run of this fixture still does. Canonical `GCode::_do_export`
/// re-plans `ToolOrdering` per object, so under by-object the carry must start
/// fresh: B's instance keeps its own first entity (x = 100, its own first tool
/// 0) and the move order stays `100, 200`.
///
/// Falsified by: applying `apply_cross_layer_tool_rotation` to the whole-print
/// vector before partitioning (B's X order would become `200, 100` and the
/// tool changes would be `(0, 1, 0)` instead of `(MAX, 1, 0)` + `(0, 0, 1)`).
#[test]
fn tool_rotation_resets_per_instance() {
    let mut second_row = row(
        1,
        0.8,
        vec![
            entity(OBJECT_B, 201, 100.0, 0.8, 0),
            entity(OBJECT_B, 202, 200.0, 0.8, 1),
        ],
    );
    second_row.tool_changes = vec![ToolChange {
        after_entity_index: 0,
        from_tool: 0,
        to_tool: 1,
    }];
    let rows = vec![
        row(0, 0.2, vec![entity(OBJECT_A, 101, 10.0, 0.2, 1)]),
        second_row,
    ];
    let objects = vec![object(OBJECT_A), object(OBJECT_B)];

    let by_object = emitter("by object")
        .emit_gcode_for(&rows, &objects)
        .expect("by-object emission");
    assert_eq!(
        move_xs(&by_object.commands),
        vec![10.0, 11.0, 100.0, 101.0, 200.0, 201.0],
        "object B's instance must keep its own authored order (no rotation carry from A)"
    );
    assert_eq!(
        tool_changes(&by_object.commands),
        vec![(u32::MAX, 0, 1), (u32::MAX, 1, 0), (0, 0, 1)],
        "B starts under its own first tool (a 1 -> 0 boundary change), then its own 0 -> 1 change"
    );
    assert_eq!(
        numbers_from_raw(&by_object.commands, ";HEIGHT:"),
        vec![0.2, 0.2],
        "B's first row re-seeds ;HEIGHT: from the initial layer height (0.8 - 0.2 = 0.6 under a leaked carry)"
    );

    // Negative control: identical fixture under `print_sequence = "by layer"`.
    // The whole-vector rotation chains tool 1 across the layer boundary, so
    // object B's row is reordered to `[tool 1, tool 0]`.
    let by_layer = emitter("by layer")
        .emit_gcode_for(&rows, &objects)
        .expect("by-layer emission");
    assert_eq!(
        move_xs(&by_layer.commands),
        vec![10.0, 11.0, 200.0, 201.0, 100.0, 101.0],
        "by-layer keeps the whole-vector rotation: B's row starts with its tool-1 cluster"
    );
    assert_eq!(
        tool_changes(&by_layer.commands),
        vec![(u32::MAX, 0, 1), (0, 1, 0)],
        "by-layer chains A's ending tool 1 into B's row (one change, mid-row)"
    );
    assert_eq!(
        numbers_from_raw(&by_layer.commands, ";HEIGHT:"),
        vec![0.2, 0.6],
        "by-layer computes ;HEIGHT: across the whole-print Z sequence"
    );
}

// ============================================================================
// AC-N3 — no anchor aliasing
// ============================================================================

/// AC-N3. A retract anchored at the last original entity of an object that the
/// filter keeps only partially must not fire after an unrelated entity.
///
/// The row is `[A, B, A, B]`. Object A's retract is anchored at original index 2
/// (its own last entity, length 0.8); object B's is anchored at index 1
/// (length 0.4). Filtering A's entities without remapping would leave B's
/// retract at index 1 — a live index in the two-entity partition — so it would
/// fire after A's *second* entity with B's 0.4 length, while A's own 0.8 retract
/// would vanish past the end of the row.
#[test]
fn no_anchor_aliasing() {
    let mut source = row(
        0,
        0.2,
        vec![
            entity(OBJECT_A, 101, 10.0, 0.2, 0),
            entity(OBJECT_B, 201, 50.0, 0.2, 0),
            entity(OBJECT_A, 102, 30.0, 0.2, 0),
            entity(OBJECT_B, 202, 60.0, 0.2, 0),
        ],
    );
    source.retracts = vec![
        TravelRetract {
            after_entity_index: 1,
            length: 0.4,
            speed: 25.0,
            ..TravelRetract::default()
        },
        TravelRetract {
            after_entity_index: 2,
            length: 0.8,
            speed: 40.0,
            mode: RetractMode::Gcode,
            ..TravelRetract::default()
        },
    ];

    let partitioned = partition_instance_rows(std::slice::from_ref(&source), OBJECT_A);
    assert_eq!(
        partitioned[0].retracts,
        vec![TravelRetract {
            after_entity_index: 1,
            length: 0.8,
            speed: 40.0,
            ..TravelRetract::default()
        }],
        "object A keeps only the retract anchored on its own last entity, remapped to index 1"
    );

    let gcode = emitter("by object")
        .emit_gcode_for(
            std::slice::from_ref(&source),
            &[object(OBJECT_A), object(OBJECT_B)],
        )
        .expect("by-object emission");
    let commands = &gcode.commands;

    // A's retract must fire immediately after A's last kept entity (x = 31),
    // with A's own length. The aliased defect fires B's 0.4 retract there.
    let first_retract = commands
        .iter()
        .position(|command| matches!(command, GCodeCommand::Retract { .. }))
        .expect("object A's retract must be emitted");
    assert_eq!(
        retracts(&commands[..first_retract + 1]),
        vec![(0.8, 40.0)],
        "the first retract in the stream is object A's own"
    );
    match first_retract
        .checked_sub(1)
        .and_then(|index| commands.get(index))
    {
        Some(GCodeCommand::Move { x: Some(x), .. }) => assert_eq!(
            *x, 31.0,
            "the retract must follow object A's last kept entity (x = 31), not an unrelated one"
        ),
        other => panic!("expected object A's last move before the retract, got {other:?}"),
    }

    // Object B's retract is not lost either: it fires after B's own entity.
    let b_marker = index_of_raw(commands, ";OBJECT:obj-b");
    assert_eq!(
        retracts(&commands[..b_marker]),
        vec![(0.8, 40.0)],
        "object A's instance must contain exactly one retract"
    );
    assert_eq!(
        retracts(&commands[b_marker..]),
        vec![(0.4, 25.0)],
        "object B's retract still fires inside B's instance, after B's own entity"
    );
    let b_partitioned = partition_instance_rows(std::slice::from_ref(&source), OBJECT_B);
    assert_eq!(
        b_partitioned[0].retracts,
        vec![TravelRetract {
            after_entity_index: 0,
            length: 0.4,
            speed: 25.0,
            ..TravelRetract::default()
        }],
        "B's retract (original anchor 1) is remapped to B's kept index 0"
    );
}
