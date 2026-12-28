//! Packet 58: object-major emission — the per-instance row partition, the
//! side-table remap, the inter-object transition, and the per-instance print
//! accounting.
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
//! - AC-3 `inter_object_block`: the transition between two instances is
//!   retract-or-toolchange → lift to the running max printed Z plus the
//!   incoming tool's `z_hop` → travel to the incoming instance's placed XY bbox
//!   centre → its `;OBJECT:` marker, with the boundary retract restored by the
//!   incoming instance's first extrusion.
//! - Packet 59 AC-6 `inter_object_lift_uses_incoming_tool_z_hop`: the lift reads
//!   the **incoming** tool's `z_hop` (per-tool → global → canonical 0.4).
//! - Packet 59 AC-7 `boundary_retract_uses_retraction_keys`: the same-tool
//!   boundary retract reads `retraction_length` and `retraction_speed × 60`
//!   through the same resolution order.
//! - AC-4 `tool_rotation_resets_per_instance`: the cross-layer tool-rotation
//!   carry restarts at each instance; the by-layer run of the same fixture
//!   still chains the previous layer's ending tool (negative control).
//! - AC-6 `layer_count_is_per_instance_sum`: `PrintMetadata::layer_count` and
//!   the serialized `; total layer number:` header are the sum of the
//!   per-instance layer rows, not the global row count.
//! - AC-N1 `by_layer_never_partitions`: the default `"by layer"` mode never
//!   partitions the same fixture the object-major run partitions.
//! - AC-N2 `degenerate_instance_is_skipped`: an instance with no rows (a mesh
//!   with no triangles) contributes no marker, no row and no layer count, and
//!   does not disturb the surrounding instances' order or transition target.
//! - AC-N3 `no_anchor_aliasing`: a retract anchored after another object's
//!   entity must not fire after an unrelated kept entity.
//! - Review ruling 1 `shared_entities_print_with_first_instance`: plate-level
//!   shared entities (brim `"brim"`, skirt `"__skirt__"`, purge tower) are kept
//!   and print once, with the first emitting instance, in row-relative order.
//! - Review ruling 2 / deviation 5
//!   `row_level_fan_annotations_reach_every_instance`: the layer-start `M106`
//!   (anchor 0) and the trailing `M107` reach every instance's rows.
//! - Review finding N1 `bridge_fan_bump_is_not_copied_across_instances`: only
//!   the **first** anchor-0 annotation of a row is row-level; a part-cooling
//!   overhang bump that also lands on anchor 0 stays with the object that owns
//!   entity 0, and the restore is not shipped to the other instances.
//! - AC-5 consumer half `two_tool_boundary_purge_guard_is_off`: the tower-off
//!   rule, not a dead guard, is what keeps a by-object multi-tool run alive.
//! - Review ruling 3 `opening_pressure_advance_uses_first_instance_tool`: the
//!   header pressure advance names the first emitting instance's tool.
//! - Review finding F1
//!   `layer_change_retract_and_zhop_reach_every_instance`: a row-end retract or
//!   z-hop — the `Layer::PathOptimization` commit's deferred layer-change
//!   motion — reaches every instance, re-seated at that instance's own last
//!   kept entity (canonical `GCode::change_layer`).
//! - Review finding F2 pin `bridge_bump_owner_follows_the_anchored_entity`: a
//!   part-cooling bump anchored at `run_start - 1` stays with the previous
//!   entity's owner, so a bump can cross instances. This is the **recorded**
//!   deviation (packet § Deviations item 11, carrier ticket 200), pinned so a
//!   future fix must change it deliberately.
//!
//! All fixtures are hand-built `Vec<LayerCollectionIR>`; no slice runs.

#![allow(missing_docs)]

use slicer_gcode::emit::SharedEntities;
use slicer_gcode::{
    partition_instance_rows, DefaultGCodeEmitter, DefaultGCodeSerializer, GCodeEmitError,
    GCodeEmitter, GCodeSerializer, GcodeFlavor,
};
use slicer_ir::{
    ConfigValue, EntitySpeedProfile, ExtrusionPath3D, ExtrusionRole, FeedrateConfig, GCodeCommand,
    IndexedTriangleSet, LayerAnnotation, LayerAnnotationKind, LayerCollectionIR, ObjectMesh,
    Point3, Point3WithWidth, PrintEntity, RegionKey, ResolvedConfig, RetractMode, ToolChange,
    Transform3d, TravelMove, TravelRetract, ZHop,
};
use slicer_sdk::test_support::fixtures::{extrusion_path3d_base, print_entity_base};

const OBJECT_A: &str = "obj-a";
const OBJECT_B: &str = "obj-b";
/// The skirt-brim module's plate-level shared ids (it stamps its merged brim
/// and skirt with these `region_key.object_id` values;
/// `modules/core-modules/skirt-brim/src/lib.rs`), neither of which is a
/// `MeshIR.objects` identity.
const BRIM: &str = "brim";
const SKIRT: &str = "__skirt__";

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

/// [`entity`] carrying an explicit role, so a fixture can build the mixed
/// wall/bridge row the part-cooling overhang bump anchors on
/// (`PartCooling::run_finalization`,
/// `modules/core-modules/part-cooling/src/lib.rs`).
fn role_entity(
    object: &str,
    entity_id: u64,
    x: f32,
    z: f32,
    tool: u32,
    role: ExtrusionRole,
) -> PrintEntity {
    let mut built = entity(object, entity_id, x, z, tool);
    built.path.role = role.clone();
    built.role = role;
    built
}

fn row(global_layer_index: u32, z: f32, entities: Vec<PrintEntity>) -> LayerCollectionIR {
    LayerCollectionIR {
        global_layer_index,
        z,
        ordered_entities: entities,
        ..LayerCollectionIR::default()
    }
}

/// One plate-level **shared** entity (review ruling 1): its
/// `region_key.object_id` is not an instance id, matching the skirt-brim
/// module's `"brim"` / `"__skirt__"` stamps. The path is a closed three-point
/// loop (`x`, `x + 1`, `x`) so the entity is a legal loop for its role and the
/// emitter's closure warning stays quiet; the role makes the `;TYPE:` stream
/// readable.
fn shared_entity(object: &str, entity_id: u64, x: f32, z: f32, role: ExtrusionRole) -> PrintEntity {
    PrintEntity {
        entity_id,
        path: ExtrusionPath3D {
            points: vec![pt(x, 20.0, z), pt(x + 1.0, 20.0, z), pt(x, 20.0, z)],
            ..extrusion_path3d_base(role.clone())
        },
        tool_index: 0,
        region_key: RegionKey {
            global_layer_index: 0,
            object_id: object.to_string(),
            region_id: 0,
            variant_chain: Vec::new(),
        },
        ..print_entity_base(role)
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

/// X of every entity-path move, i.e. every `Move` that sets X **except** the
/// travel-role moves (Z hops and the inter-object XY travel).
fn entity_xs(commands: &[GCodeCommand]) -> Vec<f32> {
    commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Move {
                x: Some(_),
                role: ExtrusionRole::Custom(name),
                ..
            } if name == "Travel" => None,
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

/// Z of every Z-only move (no X and no Y), in stream order.
fn z_only_travels(commands: &[GCodeCommand]) -> Vec<f32> {
    commands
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
}

fn index_of_raw(commands: &[GCodeCommand], text: &str) -> usize {
    commands
        .iter()
        .position(|command| matches!(command, GCodeCommand::Raw { text: raw } if raw == text))
        .unwrap_or_else(|| panic!("command stream must contain the raw line {text:?}"))
}

/// Positions of every `Raw` command whose text is exactly `text`.
fn raw_indices(commands: &[GCodeCommand], text: &str) -> Vec<usize> {
    commands
        .iter()
        .enumerate()
        .filter_map(|(index, command)| match command {
            GCodeCommand::Raw { text: raw } if raw == text => Some(index),
            _ => None,
        })
        .collect()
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

    // Every extruding move, in stream order: A's six, then B's six. The
    // inter-object transition's travel move (step 4) sets X without E, so it
    // is excluded here; `;OBJECT:` splits the two halves.
    let b_marker = index_of_raw(commands, ";OBJECT:obj-b");
    assert_eq!(
        entity_xs(&commands[..b_marker]),
        vec![10.0, 11.0, 10.0, 11.0, 10.0, 11.0],
        "object-contiguous move order: all of A's moves before any of B's"
    );
    assert_eq!(
        entity_xs(&commands[b_marker..]),
        vec![20.0, 21.0, 20.0, 21.0, 20.0, 21.0],
        "object B's six extrusion moves follow its marker"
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
/// **dropped**, never clamped onto A's last entity. A `u32::MAX`-anchored
/// trailing tool change — production's "after the row's last entity" position —
/// is dropped too (packet 58 deviation 5: trailing anchors survive only in the
/// annotation table, whose trailing classification fires them).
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
        // A true trailing anchor (`u32::MAX`), production's "after the row's
        // last entity" position. AC-2 requires it to be dropped from every
        // partition: keeping it would leave an entry the entity loop can never
        // fire, and clamping it would move the change onto A's last kept entity
        // — a tool change this object never authored.
        ToolChange {
            after_entity_index: u32::MAX,
            from_tool: 0,
            to_tool: 1,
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

    let partitioned = partition_instance_rows(
        std::slice::from_ref(&source),
        OBJECT_A,
        &[OBJECT_A, OBJECT_B],
        SharedEntities::Excluded,
    );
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
        "the anchor at 0 is remapped; the anchor at 3 (object B's entity) is \
         dropped, not clamped; and the u32::MAX trailing anchor is dropped, not \
         kept as a trailing entry"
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
    let b_partitioned = partition_instance_rows(
        std::slice::from_ref(&source),
        OBJECT_B,
        &[OBJECT_A, OBJECT_B],
        SharedEntities::Excluded,
    );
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
        vec![(0, 0, 1), (u32::MAX, 1, 0)],
        "A's instance emits only the remapped 0 -> 1 tool change, then the \
         inter-object block's boundary change into B (which starts on T0)"
    );
    assert_eq!(
        retracts(a_instance),
        vec![(0.8, 2400.0)],
        "A's instance must emit the retract anchored on its own last entity"
    );
}

// ============================================================================
// AC-3 — inter-object transition block
// ============================================================================

/// Four corner vertices of a `[x_min, x_max] x [y_min, y_max]` footprint, plus
/// two at `z = 20` so the set is a plausible box; only the XY extent matters to
/// the transition target.
fn mesh_box(x_min: f32, y_min: f32, x_max: f32, y_max: f32) -> IndexedTriangleSet {
    IndexedTriangleSet {
        vertices: vec![
            Point3 {
                x: x_min,
                y: y_min,
                z: 0.0,
            },
            Point3 {
                x: x_max,
                y: y_min,
                z: 0.0,
            },
            Point3 {
                x: x_max,
                y: y_max,
                z: 0.0,
            },
            Point3 {
                x: x_min,
                y: y_max,
                z: 0.0,
            },
            Point3 {
                x: x_min,
                y: y_min,
                z: 20.0,
            },
            Point3 {
                x: x_max,
                y: y_max,
                z: 20.0,
            },
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
    }
}

/// A mesh with vertices but **no triangles**: `IndexedTriangleSet::indices`
/// holds three entries per triangle, so an empty vector is zero triangles —
/// the shape a load with no printable surfaces leaves behind (packet 58
/// AC-N2). The vertices are kept so the object still has a placeable XY
/// extent: the test can then prove the degenerate instance is skipped on its
/// empty row set, not on a missing mesh.
fn mesh_without_triangles(x_min: f32, y_min: f32, x_max: f32, y_max: f32) -> IndexedTriangleSet {
    IndexedTriangleSet {
        indices: Vec::new(),
        ..mesh_box(x_min, y_min, x_max, y_max)
    }
}

/// Identity rotation plus an XY translation, column-major (`m[12]` / `m[13]`).
fn translated(x: f64, y: f64) -> Transform3d {
    let mut matrix = [0.0_f64; 16];
    matrix[0] = 1.0;
    matrix[5] = 1.0;
    matrix[10] = 1.0;
    matrix[15] = 1.0;
    matrix[12] = x;
    matrix[13] = y;
    Transform3d { matrix }
}

fn object_with_mesh(id: &str, mesh: IndexedTriangleSet, transform: Transform3d) -> ObjectMesh {
    ObjectMesh {
        id: id.to_string(),
        mesh,
        transform,
        ..Default::default()
    }
}

/// Resolved config for the AC-3 fixtures: values are distinctive so the
/// expectations below are literals rather than re-read defaults.
///
/// No `z_hop` here: the AC-3 block pins the canonical 0.4 mm fallback (packet
/// 59 AC-6 covers the global and per-tool reads).
fn transition_config(print_sequence: &str) -> ResolvedConfig {
    let mut config = config(print_sequence);
    // Boundary retract length 0.6 mm through `path-optimization-default`'s
    // `retraction_length` (canonical `GCode::retract`; the module default is
    // 0.8). The typed `ResolvedConfig::retract_length` is the toolchange-length
    // twin (default 2.0) and no longer drives the inter-object block.
    config
        .extensions
        .insert("retraction_length".to_string(), ConfigValue::Float(0.6));
    // First-layer height 0.2 mm, used for the incoming instance's first
    // extrusion E delta.
    config.initial_layer_print_height = 0.2;
    // Filament diameter 2.0 mm → cross-section π mm², so the E delta below is
    // readable by hand.
    config.filament_diameter = 2.0;
    config
}

/// Emitter over `config` with a distinctive travel speed (90 mm/s → `F5400`).
fn emitter_with_config(config: ResolvedConfig) -> DefaultGCodeEmitter {
    DefaultGCodeEmitter::new_with_config(
        "by-object-step-4-test".to_string(),
        FeedrateConfig {
            travel_speed: 90.0,
            ..Default::default()
        },
    )
    .with_resolved_config(config)
}

/// Emitter for the AC-3 fixtures.
fn transition_emitter(print_sequence: &str) -> DefaultGCodeEmitter {
    emitter_with_config(transition_config(print_sequence))
}

/// The `block_len` commands immediately before `marker_text`.
fn block_before<'a>(
    commands: &'a [GCodeCommand],
    marker_text: &str,
    block_len: usize,
) -> &'a [GCodeCommand] {
    let marker = index_of_raw(commands, marker_text);
    assert!(
        marker >= block_len,
        "the stream needs {block_len} commands before {marker_text:?}, marker is at {marker}"
    );
    &commands[marker - block_len..marker]
}

fn first_extrusion_e(commands: &[GCodeCommand]) -> f32 {
    commands
        .iter()
        .find_map(|command| match command {
            GCodeCommand::Move { e: Some(e), .. } => Some(*e),
            _ => None,
        })
        .expect("stream must contain an extruding move")
}

fn last_extrusion_e(commands: &[GCodeCommand]) -> f32 {
    commands
        .iter()
        .rev()
        .find_map(|command| match command {
            GCodeCommand::Move { e: Some(e), .. } => Some(*e),
            _ => None,
        })
        .expect("stream must contain an extruding move")
}

/// The two-instance row fixture both AC-3 cases share.
///
/// Object A occupies two global rows (z = 0.2, 0.6) and object B one (z = 0.2),
/// so the transition's lift can tell the **running** maximum (0.6) apart from
/// the incoming instance's height (0.2). `object_b_tool` is B's first tool: 0
/// for the retract arm, 1 for the toolchange arm.
fn transition_rows(object_b_tool: u32) -> Vec<LayerCollectionIR> {
    vec![
        row(
            0,
            0.2,
            vec![
                entity(OBJECT_A, 101, 15.0, 0.2, 0),
                entity(OBJECT_B, 201, 100.0, 0.2, object_b_tool),
            ],
        ),
        row(1, 0.6, vec![entity(OBJECT_A, 102, 15.0, 0.6, 0)]),
    ]
}

/// AC-3. Canonical `GCode::_do_export`'s `finished_objects > 0` branch emits,
/// between two instances: `m_writer.need_toolchange(initial_extruder_id)` ?
/// `set_extruder` : `GCode::retract()`, then
/// `travel_to_z(m_max_layer_z + z_hop)`, then `travel_to(Point(0, 0))` in the
/// incoming instance's `set_origin` frame. This test pins the motion half the
/// emitter owns today — the retract-or-toolchange choice, the lift target, the
/// XY target, their order, and the `;OBJECT:` marker immediately after. The
/// temperatures and `printing_by_object_gcode` are spliced into the module's
/// `;OBJECT:` splice site (`orca-feature-gaps_59`), not emitted here.
///
/// The XY target is the incoming instance's placed bounding-box centre, hand
/// derived from the fixture: a box spanning x 100–120 / y 0–20 with an all-zero
/// `Transform3d` (zeros mean identity, the `object_world_z_extent` convention)
/// has centre (110, 10) — the value measured on the installed OrcaSlicer 2.5.1
/// for the same cube; a box spanning x 105–125 / y 2–22 after a (+5, +2)
/// translation has centre (115, 12).
///
/// Those values falsify the neighbouring implementations: `(0, 0)` catches a
/// missing target; the first path point of B's entity is (100, 20); and case 2
/// separates a transform-applying centre (115, 12) from a transform-ignoring
/// one (110, 10). Case 1 doubles as the zero-matrix-as-identity check: the
/// fixture states the legacy all-zero matrix explicitly (`Transform3d {
/// matrix: [0.0; 16] }`, which `Transform3d::default()` no longer produces
/// now that `Default` is the identity) — multiplying by it would put the
/// target at (0, 0).
///
/// `transition_config` carries no `z_hop`, so the lift is the canonical fallback
/// `0.6 + 0.4 = 1.0` (packet 59 AC-6 pins the per-tool and global reads).
///
/// Falsified by: a missing block; Z-before-retract order; a lift from the
/// incoming instance's height (0.2 + 0.4 = 0.6 instead of 0.6 + 0.4 = 1.0) or
/// from a stale `max_printed_z`; a travel to `(0, 0)`, to the first path point,
/// or to the unplaced mesh centre; a tool change that leaves `current_tool`
/// stale (the incoming instance would emit a second `T<n>`); an
/// unretracted-vs-rebased E bookkeeping slip (pinned below); and, under
/// `print_sequence = "by layer"`, any trace of the block.
#[test]
fn inter_object_block() {
    // --- Same tool: canonical `GCode::retract()`. --------------------------
    let same_tool_objects = vec![
        object_with_mesh(
            OBJECT_A,
            mesh_box(0.0, 0.0, 20.0, 20.0),
            Transform3d { matrix: [0.0; 16] },
        ),
        object_with_mesh(
            OBJECT_B,
            mesh_box(100.0, 0.0, 120.0, 20.0),
            Transform3d { matrix: [0.0; 16] },
        ),
    ];
    let same_tool_rows = transition_rows(0);
    let gcode = transition_emitter("by object")
        .emit_gcode_for(&same_tool_rows, &same_tool_objects)
        .expect("by-object emission");
    let commands = &gcode.commands;

    let block = block_before(commands, ";OBJECT:obj-b", 3);
    match &block[0] {
        GCodeCommand::Retract { length, mode, .. } => {
            assert_eq!(
                *length, 0.6,
                "the same-tool transition retracts the live tool's `retraction_length` \
                 extension (0.6), not the toolchange twin `retract_length` (2.0)"
            );
            assert_eq!(*mode, RetractMode::Gcode);
        }
        other => panic!("expected the same-tool block to start with a Retract, got {other:?}"),
    }
    match &block[1] {
        GCodeCommand::Move {
            x: None,
            y: None,
            z: Some(z),
            e: None,
            ..
        } => assert_eq!(
            *z,
            0.6 + 0.4,
            "the lift is the running max printed Z (0.6) + the canonical 0.4 fallback \
             `z_hop`, not the incoming instance's 0.2 + 0.4"
        ),
        other => panic!("expected the block's second command to be a Z-only Move, got {other:?}"),
    }
    match &block[2] {
        GCodeCommand::Move {
            x: Some(x),
            y: Some(y),
            z: None,
            f,
            ..
        } => {
            assert_eq!(
                (*x, *y),
                (110.0, 10.0),
                "the travel target is the placed XY bbox centre of the incoming instance \
                 ((100 + 120) / 2, (0 + 20) / 2), not (0, 0) and not a first path point"
            );
            assert_eq!(
                *f,
                Some(5400.0),
                "the XY travel uses the travel feedrate (90 mm/s x 60)"
            );
        }
        other => panic!("expected the block's third command to be an XY Move, got {other:?}"),
    }
    assert_eq!(
        raw_values(commands, ";OBJECT:"),
        vec!["obj-a", "obj-b"],
        "the transition sits immediately before the incoming instance's marker"
    );
    assert_eq!(
        retracts(&commands[..index_of_raw(commands, ";OBJECT:obj-b")]),
        vec![(0.6, 1800.0)],
        "the same-tool transition emits exactly one retract, before the marker, at \
         `retraction_speed` 30 mm/s x 60 = F1800"
    );

    // E bookkeeping across the boundary. The serializer's M83 accumulator
    // after the block's retract is `e_last_a - 0.6`, so the incoming
    // instance's first extrusion emits `delta + 0.6` — it restores the retract,
    // which is canonical's `GCodeWriter::unretract` before that object's first
    // extrusion, folded into this move. Hand-derived delta: 1.0 mm of path x
    // 0.4 mm width x 0.2 mm layer height / (pi * 1.0^2 mm^2 filament
    // cross-section) = 0.08 / pi.
    let marker = index_of_raw(commands, ";OBJECT:obj-b");
    let e_last_a = last_extrusion_e(&commands[..marker]);
    let e_first_b = first_extrusion_e(&commands[marker..]);
    let filament_area = std::f32::consts::PI * 1.0_f32 * 1.0_f32;
    let first_extrusion_delta = 1.0 * 0.4 * 0.2 / filament_area;
    let serialized_delta = e_first_b - (e_last_a - 0.6);
    assert!(
        (serialized_delta - (first_extrusion_delta + 0.6)).abs() < 1e-3,
        "the incoming instance's first extrusion must restore the boundary retract: \
         serialized delta {serialized_delta}, expected {} \
         (0.6 means re-based/double-counted E)",
        first_extrusion_delta + 0.6
    );

    // --- Different tool: canonical `set_extruder(by_object = true)`. -------
    let different_tool_objects = vec![
        object_with_mesh(
            OBJECT_A,
            mesh_box(0.0, 0.0, 20.0, 20.0),
            Transform3d { matrix: [0.0; 16] },
        ),
        object_with_mesh(
            OBJECT_B,
            mesh_box(100.0, 0.0, 120.0, 20.0),
            translated(5.0, 2.0),
        ),
    ];
    let different_tool_rows = transition_rows(1);
    let gcode = transition_emitter("by object")
        .emit_gcode_for(&different_tool_rows, &different_tool_objects)
        .expect("by-object emission");
    let commands = &gcode.commands;

    let block = block_before(commands, ";OBJECT:obj-b", 3);
    match &block[0] {
        GCodeCommand::ToolChange {
            after_entity_index,
            from,
            to,
        } => assert_eq!(
            (*after_entity_index, *from, *to),
            (u32::MAX, 0, 1),
            "a differing first tool starts the block with the boundary tool change"
        ),
        other => panic!("expected the toolchange block to start with a ToolChange, got {other:?}"),
    }
    assert!(
        retracts(&commands[..index_of_raw(commands, ";OBJECT:obj-b")]).is_empty(),
        "the toolchange arm must not also retract"
    );
    match &block[1] {
        GCodeCommand::Move {
            x: None,
            y: None,
            z: Some(z),
            ..
        } => assert_eq!(
            *z,
            0.6 + 0.4,
            "the lift is independent of the tool arm: max printed Z (0.6) + the \
             incoming tool's `z_hop` (unset here, so the canonical 0.4)"
        ),
        other => panic!("expected the block's second command to be a Z-only Move, got {other:?}"),
    }
    match &block[2] {
        GCodeCommand::Move {
            x: Some(x),
            y: Some(y),
            z: None,
            ..
        } => assert_eq!(
            (*x, *y),
            (115.0, 12.0),
            "the target follows the placement transform: ((105 + 125) / 2, (2 + 22) / 2)"
        ),
        other => panic!("expected the block's third command to be an XY Move, got {other:?}"),
    }
    assert_eq!(
        tool_changes(commands),
        vec![(u32::MAX, 0, 1)],
        "the boundary tool change must update the live tool, or the incoming \
         instance emits a second T1 at its first row"
    );

    // --- Negative control: the same fixture under `by layer`. --------------
    let by_layer = transition_emitter("by layer")
        .emit_gcode_for(&same_tool_rows, &same_tool_objects)
        .expect("by-layer emission");
    assert!(
        raw_values(&by_layer.commands, ";OBJECT:").is_empty(),
        "the boundary marker is by-object only"
    );
    let max_move_z = by_layer
        .commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Move { z: Some(z), .. } => Some(*z),
            _ => None,
        })
        .fold(f32::NEG_INFINITY, f32::max);
    assert_eq!(
        max_move_z, 0.6,
        "a by-layer run must not lift above the last printed layer"
    );
}

/// AC-3 fallback. A hand-built instance whose `ObjectMesh` carries no vertices
/// (every AC-1/AC-2/AC-N3 fixture builds `ObjectMesh::default()`) still gets a
/// transition target: the centre of its own partitioned row geometry, because
/// the partition keeps only rows with entities. Object B's entities span
/// x = [10, 31] (two two-point paths at x = 10 and x = 30) and y = 20, so the
/// hand-derived centre is ((10 + 31) / 2, 20) = (20.5, 20).
///
/// Falsified by: `(0, 0)` (the pre-packet target), `None` (a missing XY move),
/// or the first path point (10, 20).
#[test]
fn inter_object_block_falls_back_to_row_bounds() {
    let rows = vec![row(
        0,
        0.2,
        vec![
            entity(OBJECT_A, 101, 5.0, 0.2, 0),
            entity(OBJECT_B, 201, 10.0, 0.2, 0),
            entity(OBJECT_B, 202, 30.0, 0.2, 0),
        ],
    )];
    let objects = vec![object(OBJECT_A), object(OBJECT_B)];
    let gcode = transition_emitter("by object")
        .emit_gcode_for(&rows, &objects)
        .expect("by-object emission");
    let commands = &gcode.commands;

    let block = block_before(commands, ";OBJECT:obj-b", 3);
    match &block[2] {
        GCodeCommand::Move {
            x: Some(x),
            y: Some(y),
            z: None,
            ..
        } => assert_eq!(
            (*x, *y),
            (20.5, 20.0),
            "a mesh-less instance targets its row geometry's bbox centre, not (0, 0)"
        ),
        other => panic!("expected the block's third command to be an XY Move, got {other:?}"),
    }
}

// ============================================================================
// Packet 59 AC-6 — the lift reads the incoming tool's z_hop
// ============================================================================

/// Packet 59 AC-6. Canonical `GCode::_do_export` (`src/libslic3r/GCode.cpp`)
/// lifts the by-object transition to
/// `m_max_layer_z + z_hop.get_at(incoming filament)` — the running maximum,
/// plus the **incoming** tool's hop.
///
/// `transition_rows` prints object A up to z = 0.6, so the running max is 0.6
/// while the incoming instance's own height is 0.2. The global `z_hop` is 0.8
/// and tool 1's is 1.5, so:
///
/// - the same-tool (T0) lift is `0.6 + 0.8 = 1.4`;
/// - a boundary change into T1 lifts `0.6 + 1.5 = 2.1`, not `0.6 + 0.8`, which
///   is what proves the hop follows the incoming tool;
/// - with no `z_hop` anywhere the canonical fallback gives `0.6 + 0.4 = 1.0`.
///
/// Falsified by: the deleted 5.0 constant (a lift of 5.6), the incoming
/// instance's height (`0.2 + 0.8 = 1.0` on the same-tool arm), the live tool's
/// hop at a boundary (`0.6 + 0.8 = 1.4` into T1), or a missing fallback.
#[test]
fn inter_object_lift_uses_incoming_tool_z_hop() {
    let objects = vec![
        object_with_mesh(
            OBJECT_A,
            mesh_box(0.0, 0.0, 20.0, 20.0),
            Transform3d { matrix: [0.0; 16] },
        ),
        object_with_mesh(
            OBJECT_B,
            mesh_box(100.0, 0.0, 120.0, 20.0),
            Transform3d { matrix: [0.0; 16] },
        ),
    ];

    let mut global = transition_config("by object");
    global
        .extensions
        .insert("z_hop".to_string(), ConfigValue::Float(0.8));
    let tool_1 = ResolvedConfig {
        extensions: std::collections::BTreeMap::from([(
            "z_hop".to_string(),
            ConfigValue::Float(1.5),
        )]),
        ..ResolvedConfig::default()
    };
    let emitter_with_hops = || {
        emitter_with_config(global.clone())
            .with_tool_configs(std::collections::BTreeMap::from([(1u32, tool_1.clone())]))
    };

    let lift_of = |emitter: DefaultGCodeEmitter, object_b_tool: u32| -> f32 {
        let gcode = emitter
            .emit_gcode_for(&transition_rows(object_b_tool), &objects)
            .expect("by-object emission");
        match &block_before(&gcode.commands, ";OBJECT:obj-b", 3)[1] {
            GCodeCommand::Move {
                x: None,
                y: None,
                z: Some(z),
                ..
            } => *z,
            other => {
                panic!("expected the block's second command to be a Z-only Move, got {other:?}")
            }
        }
    };

    let same_tool_lift = lift_of(emitter_with_hops(), 0);
    assert!(
        (same_tool_lift - (0.6 + 0.8)).abs() < 1e-6,
        "the same-tool lift must be max printed Z (0.6) + the global z_hop (0.8) = 1.4, \
         got {same_tool_lift}"
    );

    let toolchange_lift = lift_of(emitter_with_hops(), 1);
    assert!(
        (toolchange_lift - (0.6 + 1.5)).abs() < 1e-6,
        "the boundary lift must read the incoming tool's z_hop (1.5), giving \
         0.6 + 1.5 = 2.1, not the live tool's 0.8; got {toolchange_lift}"
    );

    let fallback_lift = lift_of(transition_emitter("by object"), 0);
    assert!(
        (fallback_lift - (0.6 + 0.4)).abs() < 1e-6,
        "with no z_hop in either bucket the lift is the canonical 0.4 fallback, \
         0.6 + 0.4 = 1.0, got {fallback_lift}"
    );

    // The deleted constant's target must not survive anywhere in the stream.
    let gcode = emitter_with_hops()
        .emit_gcode_for(&transition_rows(0), &objects)
        .expect("by-object emission");
    let z_only = z_only_travels(&gcode.commands);
    assert!(
        z_only.iter().all(|z| *z != 5.6),
        "no Z-only move may reach 5.6 (the deleted 5.0 constant); got {z_only:?}"
    );
}

// ============================================================================
// Packet 59 AC-7 — the boundary retract reads retraction_length / _speed
// ============================================================================

/// Packet 59 AC-7. Canonical `GCode::retract` (`src/libslic3r/GCode.cpp`) uses
/// the live filament's `retraction_length` and `retraction_speed`, so the
/// same-tool boundary retract is:
///
/// - global `retraction_length = 0.6`, `retraction_speed = 45.0` →
///   `{ length: 0.6, speed: 2700.0 }` (mm/s → mm/min);
/// - tool 0's `retraction_speed = 20.0` overriding the global 45.0 →
///   `{ length: 0.6, speed: 1200.0 }`;
/// - neither key set → `{ 0.8, 1800.0 }`, `path-optimization-default`'s
///   defaults, which `DefaultGCodeSerializer` renders as
///   `G1 E-0.80000 F1800`.
///
/// Falsified by: the toolchange twin `retract_length` (2.0), the old 2400
/// mm/min constant, a `retraction_speed` read that forgets the `× 60` (F45), or
/// a per-tool value that loses to the global one.
#[test]
fn boundary_retract_uses_retraction_keys() {
    let objects = vec![
        object_with_mesh(
            OBJECT_A,
            mesh_box(0.0, 0.0, 20.0, 20.0),
            Transform3d { matrix: [0.0; 16] },
        ),
        object_with_mesh(
            OBJECT_B,
            mesh_box(100.0, 0.0, 120.0, 20.0),
            Transform3d { matrix: [0.0; 16] },
        ),
    ];

    // The fixture carries no entity retracts, so the single retract before the
    // incoming marker is the boundary one.
    let boundary_retract = |emitter: DefaultGCodeEmitter| -> (f32, f32) {
        let gcode = emitter
            .emit_gcode_for(&transition_rows(0), &objects)
            .expect("by-object emission");
        let emitted = retracts(&gcode.commands[..index_of_raw(&gcode.commands, ";OBJECT:obj-b")]);
        assert_eq!(
            emitted.len(),
            1,
            "the same-tool block emits exactly one retract, got {emitted:?}"
        );
        emitted[0]
    };

    let mut global = config("by object");
    global
        .extensions
        .insert("retraction_length".to_string(), ConfigValue::Float(0.6));
    global
        .extensions
        .insert("retraction_speed".to_string(), ConfigValue::Float(45.0));
    assert_eq!(
        boundary_retract(emitter_with_config(global.clone())),
        (0.6, 2700.0),
        "the global `retraction_length` 0.6 and `retraction_speed` 45 mm/s x 60 = F2700"
    );

    let tool_0 = ResolvedConfig {
        extensions: std::collections::BTreeMap::from([(
            "retraction_speed".to_string(),
            ConfigValue::Float(20.0),
        )]),
        ..ResolvedConfig::default()
    };
    assert_eq!(
        boundary_retract(
            emitter_with_config(global)
                .with_tool_configs(std::collections::BTreeMap::from([(0u32, tool_0)]))
        ),
        (0.6, 1200.0),
        "tool 0's `retraction_speed` 20 mm/s must beat the global 45: 20 x 60 = F1200"
    );

    // Neither key set: the canonical defaults, i.e. the `F1800` the installed
    // OrcaSlicer emits at the boundary.
    let gcode = emitter_with_config(config("by object"))
        .emit_gcode_for(&transition_rows(0), &objects)
        .expect("by-object emission");
    assert_eq!(
        retracts(&gcode.commands[..index_of_raw(&gcode.commands, ";OBJECT:obj-b")]),
        vec![(0.8, 1800.0)],
        "with neither key set the retract is `path-optimization-default`'s 0.8 mm at 30 mm/s"
    );
    let text = DefaultGCodeSerializer::new()
        .serialize_gcode(&gcode)
        .expect("serialization");
    assert!(
        text.contains("G1 E-0.80000 F1800"),
        "the serialized fallback retract must be `G1 E-0.80000 F1800`, got:\n{text}"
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
        entity_xs(&by_object.commands),
        vec![10.0, 11.0, 100.0, 101.0, 200.0, 201.0],
        "object B's instance must keep its own authored order (no rotation carry from A)"
    );
    assert_eq!(
        tool_changes(&by_object.commands),
        vec![(u32::MAX, 0, 1), (u32::MAX, 1, 0), (0, 0, 1)],
        "B starts under its own first tool (the inter-object block's 1 -> 0 \
         boundary change), then its own 0 -> 1 change"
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
        entity_xs(&by_layer.commands),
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

    let partitioned = partition_instance_rows(
        std::slice::from_ref(&source),
        OBJECT_A,
        &[OBJECT_A, OBJECT_B],
        SharedEntities::Excluded,
    );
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
        vec![(0.8, 2400.0)],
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
    // A's side also carries the packet-58 step-4 transition retract — the
    // `path-optimization-default` defaults (`retraction_length` 0.8,
    // `retraction_speed` 30 mm/s → F1800) — emitted immediately before B's
    // marker.
    let b_marker = index_of_raw(commands, ";OBJECT:obj-b");
    assert_eq!(
        retracts(&commands[..b_marker]),
        vec![(0.8, 2400.0), (0.8, 1800.0)],
        "object A's instance must contain exactly one entity retract before the \
         transition, then the boundary retract at the canonical defaults"
    );
    assert_eq!(
        retracts(&commands[b_marker..]),
        vec![(0.4, 1500.0)],
        "object B's retract still fires inside B's instance, after B's own entity"
    );
    let b_partitioned = partition_instance_rows(
        std::slice::from_ref(&source),
        OBJECT_B,
        &[OBJECT_A, OBJECT_B],
        SharedEntities::Excluded,
    );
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

// ============================================================================
// AC-6 — layer count is the per-instance sum
// ============================================================================

/// AC-6. Canonical `GCodeProcessor::process` (`src/libslic3r/GCode/GCodeProcessor.cpp`)
/// derives the file's layer count from the `;LAYER_CHANGE`-equivalent markers it
/// reads over the whole concatenated stream, and `GCode::_do_export`
/// (`src/libslic3r/GCode.cpp`) concatenates one single-object export per
/// instance, so a by-object job's `; total layer number:` is the **sum** of the
/// per-instance layer rows. Measured on the installed OrcaSlicer 2.5.1
/// (2026-12-01): two 100-layer cubes printed by-object report
/// `; total layer number: 200` where the same scene by-layer reports 100.
///
/// The fixture makes the sum and the global row count disagree by construction:
/// three global rows, of which object A contributes all three and object B the
/// first two, so the sum is 5 and the global count is 3. A build that kept the
/// by-layer accumulator, or that reported one instance's count, says 3 or 2.
///
/// Falsified by: `layer_count` 3 (the global row count) or 2 (an instance
/// count), a header that disagrees with the body's marker count, or a marker
/// count that disagrees with the sum. The by-layer negative control below
/// re-runs the same fixture and expects 3, proving the fixture separates the
/// two accounting rules rather than passing under either.
#[test]
fn layer_count_is_per_instance_sum() {
    let rows = vec![
        row(
            0,
            0.2,
            vec![
                entity(OBJECT_A, 101, 10.0, 0.2, 0),
                entity(OBJECT_B, 201, 50.0, 0.2, 0),
            ],
        ),
        row(
            1,
            0.4,
            vec![
                entity(OBJECT_A, 102, 10.0, 0.4, 0),
                entity(OBJECT_B, 202, 50.0, 0.4, 0),
            ],
        ),
        // Object B has no entity in the third global row: its instance is two
        // rows tall, object A's is three.
        row(2, 0.6, vec![entity(OBJECT_A, 103, 10.0, 0.6, 0)]),
    ];
    let objects = vec![object(OBJECT_A), object(OBJECT_B)];

    let gcode = emitter("by object")
        .emit_gcode_for(&rows, &objects)
        .expect("by-object emission");
    let commands = &gcode.commands;

    assert_eq!(
        gcode.metadata.layer_count, 5,
        "layer_count must be the sum of the per-instance rows (3 + 2), \
         not the global row count (3) and not one instance's count"
    );
    assert_eq!(
        raw_values(commands, ";LAYER_CHANGE").len(),
        5,
        "the metadata must agree with the emitted ;LAYER_CHANGE marker count"
    );
    assert_eq!(
        numbers_from_raw(commands, ";Z:"),
        vec![0.2, 0.4, 0.6, 0.2, 0.4],
        "the marker sequence is A's three rows, then B's two"
    );

    // The header reads `PrintMetadata.layer_count` through the serializer, so
    // this pins the file-level `; total layer number:` a viewer and
    // `GCodeProcessor` see, not just the IR field.
    let text = DefaultGCodeSerializer::new()
        .serialize_gcode(&gcode)
        .expect("serialization");
    let header_line = text
        .lines()
        .find(|line| line.starts_with("; total layer number:"))
        .expect("the serialized file must carry the `; total layer number:` header");
    assert_eq!(
        header_line.trim(),
        "; total layer number: 5",
        "the header must report the per-instance sum"
    );
    assert_eq!(
        text.matches(";LAYER_CHANGE").count(),
        5,
        "the file's `;LAYER_CHANGE` count must equal the header's total"
    );

    // Negative control: the same fixture under the default `"by layer"` still
    // counts global rows (3), so AC-6's 5 is the by-object rule, not a fixture
    // artefact.
    let by_layer = emitter("by layer")
        .emit_gcode_for(&rows, &objects)
        .expect("by-layer emission");
    assert_eq!(
        by_layer.metadata.layer_count, 3,
        "by-layer keeps the global row count, so the fixture distinguishes the two rules"
    );
    assert_eq!(
        raw_values(&by_layer.commands, ";LAYER_CHANGE").len(),
        3,
        "by-layer emits one marker per global row"
    );
}

// ============================================================================
// AC-N1 — by-layer is mode-gated off
// ============================================================================

/// AC-N1. Canonical gates the object-major path on
/// `print_sequence == ByObject && !has_wipe_tower` in `GCode::_do_export`
/// (`src/libslic3r/GCode.cpp`); under the default `"by layer"` the same scene
/// runs one whole-collection `GCode::process_layers` pass, so the `;Z:`
/// sequence is non-decreasing across the whole print and no `;OBJECT:` marker
/// is written.
///
/// The positive control is the identical fixture under `"by object"`: it does
/// partition (the Z sequence restarts and both markers appear), so this test
/// cannot pass on a fixture that merely has no object-major arrangement to
/// express — it fails on a mode gate that leaks the object-major path into the
/// default.
///
/// Falsified by: any `;OBJECT:` marker, a `;Z:` decrease, or entities ordered
/// object-major instead of layer-major.
#[test]
fn by_layer_never_partitions() {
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

    let by_layer = emitter("by layer")
        .emit_gcode_for(&rows, &objects)
        .expect("by-layer emission");
    let commands = &by_layer.commands;

    assert!(
        raw_values(commands, ";OBJECT:").is_empty(),
        "the default mode must never write an ;OBJECT: marker, got {:?}",
        raw_values(commands, ";OBJECT:")
    );
    let z_values = numbers_from_raw(commands, ";Z:");
    assert_eq!(
        z_values,
        vec![0.2, 0.4, 0.6],
        "one pass over the global rows"
    );
    assert!(
        z_values.windows(2).all(|pair| pair[0] <= pair[1]),
        "the ;Z: sequence must be non-decreasing under by-layer, got {z_values:?}"
    );
    assert_eq!(
        entity_xs(commands),
        vec![10.0, 11.0, 20.0, 21.0, 10.0, 11.0, 20.0, 21.0, 10.0, 11.0, 20.0, 21.0],
        "layer-major order: each global row keeps both objects' entities, A then B"
    );

    // Positive control: the same fixture is object-major under `"by object"`.
    let by_object = emitter("by object")
        .emit_gcode_for(&rows, &objects)
        .expect("by-object emission");
    assert_eq!(
        numbers_from_raw(&by_object.commands, ";Z:"),
        vec![0.2, 0.4, 0.6, 0.2, 0.4, 0.6],
        "the same fixture does restart per object when the mode asks for it"
    );
    assert_eq!(
        raw_values(&by_object.commands, ";OBJECT:"),
        vec!["obj-a", "obj-b"],
        "and it carries the per-instance markers"
    );
}

// ============================================================================
// AC-N2 — empty and degenerate instances
// ============================================================================

/// AC-N2. Canonical `GCode::_do_export` skips an instance it cannot print
/// (`ToolOrdering::first_extruder() == -1`, i.e. nothing for any extruder) and
/// still counts it in `m_layer_count`. This port's contract is the narrower one
/// packet 58's AC-N2 records: a degenerate instance contributes no rows, no
/// `;OBJECT:` marker and no layer count — the row set is the participation.
///
/// The fixture's middle object carries `mesh_box`'s vertices with an empty
/// `indices` vector (zero triangles) and no `LayerCollectionIR` entity names
/// it, which is the row set a load with no printable surfaces produces. Its
/// placed bbox centre is (50, 10), so a driver that opened a transition for it,
/// or that indexed the cached centres by finished-instance count instead of by
/// object index, would travel to (50, 10) rather than object B's (110, 10).
///
/// Falsified by: a third `;OBJECT:` marker, a `;Z:` row at the degenerate
/// object's position, a layer count that counts it (3 objects or 2 rows, against
/// the sum 4), a panic, or a transition target of (50, 10).
#[test]
fn degenerate_instance_is_skipped() {
    let rows = vec![
        row(
            0,
            0.2,
            vec![
                entity(OBJECT_A, 101, 10.0, 0.2, 0),
                entity(OBJECT_B, 201, 100.0, 0.2, 0),
            ],
        ),
        row(
            1,
            0.4,
            vec![
                entity(OBJECT_A, 102, 10.0, 0.4, 0),
                entity(OBJECT_B, 202, 100.0, 0.4, 0),
            ],
        ),
    ];
    let degenerate = "obj-no-triangles";
    let objects = vec![
        object_with_mesh(
            OBJECT_A,
            mesh_box(0.0, 0.0, 20.0, 20.0),
            Transform3d { matrix: [0.0; 16] },
        ),
        object_with_mesh(
            degenerate,
            mesh_without_triangles(40.0, 0.0, 60.0, 20.0),
            Transform3d { matrix: [0.0; 16] },
        ),
        object_with_mesh(
            OBJECT_B,
            mesh_box(100.0, 0.0, 120.0, 20.0),
            Transform3d { matrix: [0.0; 16] },
        ),
    ];

    let gcode = emitter("by object")
        .emit_gcode_for(&rows, &objects)
        .expect("a degenerate instance must not fail the run");
    let commands = &gcode.commands;

    assert_eq!(
        raw_values(commands, ";OBJECT:"),
        vec!["obj-a", "obj-b"],
        "an instance with no rows writes no marker, and the other objects keep their order"
    );
    assert_eq!(
        gcode.metadata.layer_count, 4,
        "the degenerate instance adds no layer count: 2 + 0 + 2, not the object count (3) \
         and not the global row count (2)"
    );
    assert_eq!(
        numbers_from_raw(commands, ";Z:"),
        vec![0.2, 0.4, 0.2, 0.4],
        "object B's instance follows object A's directly, with its own Z restart"
    );
    assert_eq!(
        entity_xs(commands),
        vec![10.0, 11.0, 10.0, 11.0, 100.0, 101.0, 100.0, 101.0],
        "the remaining objects still emit object-major: both of A's rows, then both of B's"
    );

    // The one transition in the stream belongs to object B: a skip that
    // desynchronised the centre cache would target the degenerate object's
    // (50, 10).
    let block = block_before(commands, ";OBJECT:obj-b", 3);
    match &block[2] {
        GCodeCommand::Move {
            x: Some(x),
            y: Some(y),
            z: None,
            ..
        } => assert_eq!(
            (*x, *y),
            (110.0, 10.0),
            "the transition targets object B's bbox centre, not the skipped instance's"
        ),
        other => panic!("expected the block's third command to be an XY Move, got {other:?}"),
    }
}

// ============================================================================
// Review ruling 1 — plate-level shared entities (brim / skirt / purge tower)
// ============================================================================

/// Review finding (critical). The skirt-brim module stamps its merged brim as
/// `object_id: "brim"` and its skirt as `"__skirt__"`
/// (`modules/core-modules/skirt-brim/src/lib.rs`), and the belt purge tower as
/// `"__belt_purge_tower__"`; none of those is a `MeshIR.objects` id, so the
/// pre-ruling partition dropped every one of them. Measured on the real binary:
/// a by-layer slice of the default scene carries `;TYPE:Skirt` once and
/// `;TYPE:Brim` once, the by-object slice of the same scene zero and zero.
///
/// Ruling: an entity whose `region_key.object_id` matches no object id is a
/// plate-level shared entity. It is kept, prints once, with the first emitting
/// instance (the first object in `objects` order that owns an entity of its
/// own), in its row-relative position; a row holding only shared entities is
/// copied for that instance too, and every other instance never sees them.
/// Canonical `Print::process` prints a brim and a skirt **per object**; this
/// port's merged entities carry no object identity, so per-object placement is
/// packet `orca-feature-gaps_08_skirt-type-and-draft-shield-keys` plus ticket
/// 197's scope — but nothing is silently dropped.
///
/// Falsified by: the pre-ruling partition (object A's entity-X list would be
/// `[10, 11, 10, 11]` and both `;TYPE:Brim`/`;TYPE:Skirt` markers would be
/// gone); shared entities leaking into the second instance (B's list would carry
/// x = 1..8); the shared-only row not being copied for A (`;Z:` would be
/// `[0.2, 0.6, 0.2, 0.6]`, not `[0.2, 0.4, 0.6, 0.2, 0.6]`); or the by-layer run
/// changing, which would mean the rule leaked into the default mode.
#[test]
fn shared_entities_print_with_first_instance() {
    let rows = vec![
        row(
            0,
            0.2,
            vec![
                shared_entity(BRIM, 1, 1.0, 0.2, ExtrusionRole::Brim),
                entity(OBJECT_A, 101, 10.0, 0.2, 0),
                shared_entity(SKIRT, 2, 5.0, 0.2, ExtrusionRole::Skirt),
                entity(OBJECT_B, 201, 20.0, 0.2, 0),
            ],
        ),
        // Only shared entities: the row still belongs to the first instance (a
        // row is copied when it carries a shared entity) and to no other.
        row(
            1,
            0.4,
            vec![
                shared_entity(BRIM, 3, 3.0, 0.4, ExtrusionRole::Brim),
                shared_entity(SKIRT, 4, 7.0, 0.4, ExtrusionRole::Skirt),
            ],
        ),
        row(
            2,
            0.6,
            vec![
                entity(OBJECT_A, 102, 10.0, 0.6, 0),
                entity(OBJECT_B, 202, 20.0, 0.6, 0),
            ],
        ),
    ];
    let objects = vec![object(OBJECT_A), object(OBJECT_B)];

    let by_object = emitter("by object")
        .emit_gcode_for(&rows, &objects)
        .expect("by-object emission");
    let commands = &by_object.commands;
    let b_marker = index_of_raw(commands, ";OBJECT:obj-b");

    assert_eq!(
        entity_xs(&commands[..b_marker]),
        vec![
            1.0, 2.0, 1.04, // brim at x = 1 (closed loop, 0.04 mm default seam-gap clip)
            10.0, 11.0, // object A's own entity
            5.0, 6.0, 5.04, // skirt at x = 5 (closed loop, seam-gap clipped)
            3.0, 4.0, 3.04, // the shared-only row's brim (seam-gap clipped)
            7.0, 8.0, 7.04, // the shared-only row's skirt (seam-gap clipped)
            10.0, 11.0, // object A's second row
        ],
        "the first emitting instance carries every shared entity exactly once, \
         in row-relative order, interleaved with its own geometry"
    );
    assert_eq!(
        entity_xs(&commands[b_marker..]),
        vec![20.0, 21.0, 20.0, 21.0],
        "the second instance must not see any shared entity"
    );
    assert_eq!(
        numbers_from_raw(commands, ";Z:"),
        vec![0.2, 0.4, 0.6, 0.2, 0.6],
        "the shared-only row is object A's (0.4); B contributes only its own rows"
    );
    assert_eq!(
        raw_values(commands, ";TYPE:"),
        vec![
            "Brim",
            "Outer wall",
            "Skirt",
            "Brim",
            "Skirt",
            "Outer wall",
            "Outer wall",
        ],
        "the shared Brim/Skirt roles appear in the first instance's stream only"
    );
    assert_eq!(
        by_object.metadata.layer_count, 5,
        "the shared-only row counts for the instance that emits it (3 + 2)"
    );

    // Negative control: the same fixture is unchanged under `"by layer"` — the
    // shared-entity rule is a by-object partition rule, not a whole-stream one.
    let by_layer = emitter("by layer")
        .emit_gcode_for(&rows, &objects)
        .expect("by-layer emission");
    assert!(
        raw_values(&by_layer.commands, ";OBJECT:").is_empty(),
        "the shared-entity rule must not activate the object-major path"
    );
    assert_eq!(
        entity_xs(&by_layer.commands),
        vec![
            1.0, 2.0, 1.04, 10.0, 11.0, 5.0, 6.0, 5.04, 20.0, 21.0, // row 0, in place
            3.0, 4.0, 3.04, 7.0, 8.0, 7.04, // row 1, in place
            10.0, 11.0, 20.0, 21.0, // row 2, in place
        ],
        "by-layer keeps every entity in its global row position"
    );
}

// ============================================================================
// Review ruling 2 / deviation 5 — fan annotations reach every instance
// ============================================================================

/// Review findings (high + medium). `FinalizationOutputBuilder::push_fan_speed`
/// (`crates/slicer-sdk/src/traits.rs`) anchors every layer's `M106`/`M107` at
/// `after_entity_index: 0`, which in a mixed row is the *first object's* entity.
/// The pre-ruling partition dropped that annotation from every other instance,
/// so after object A's trailing `M107` every later instance printed fan-off
/// (measured: the only fan command after the second `;OBJECT:` marker was the
/// final `M107`; canonical's by-object output has four `M106 S>0` after
/// `printing object Object_2`).
///
/// Ruling: anchor 0 is a **row-level** annotation — "after this row's first
/// entity" — and is copied into every instance's copy of the row with the anchor
/// unchanged. Trailing annotations (`u32::MAX`, re-seated by
/// `AnchorRemap::Trailing`) already copy to every instance; deviation 5 records
/// that they must, or an object's last entity leaves the part fan on. The
/// command text keeps its plate-time value (packet 58 divergence 4 / ticket
/// 200), which this test pins by using one identical `M106 S255` for both rows.
///
/// Falsified by: reverting the row-level copy (object B's segment loses
/// `M106 S255` entirely — the high finding); dropping the trailing re-seat (both
/// segments lose `M107` — deviation 5); an anchor that lands after the wrong
/// entity (B's `M106` would precede its first move, or follow A's geometry); or
/// a duplicated annotation (each segment must carry exactly one of each).
#[test]
fn row_level_fan_annotations_reach_every_instance() {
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
    ];
    let rows = rows
        .into_iter()
        .map(|mut row| {
            row.annotations = vec![
                LayerAnnotation {
                    after_entity_index: 0,
                    kind: LayerAnnotationKind::Raw("M106 S255".to_string()),
                },
                LayerAnnotation {
                    after_entity_index: u32::MAX,
                    kind: LayerAnnotationKind::Raw("M107".to_string()),
                },
            ];
            row
        })
        .collect::<Vec<_>>();
    let objects = vec![object(OBJECT_A), object(OBJECT_B)];

    let gcode = emitter("by object")
        .emit_gcode_for(&rows, &objects)
        .expect("by-object emission");
    let commands = &gcode.commands;
    let b_marker = index_of_raw(commands, ";OBJECT:obj-b");

    // Each instance: its own rows carry the layer-start fan command after its
    // own last move of the row (`x + 1`) and the trailing fan-off after the row.
    for (segment, last_entity_x, instance) in [
        (&commands[..b_marker], 11.0_f32, "object A"),
        (&commands[b_marker..], 21.0_f32, "object B"),
    ] {
        let start_fans = raw_indices(segment, "M106 S255");
        assert_eq!(
            start_fans.len(),
            2,
            "{instance} must carry one layer-start fan command per row (both rows), \
             found {}",
            start_fans.len()
        );
        assert_eq!(
            raw_indices(segment, "M107").len(),
            2,
            "{instance} must carry one trailing fan-off per row (deviation 5)"
        );
        for (row_index, &fan) in start_fans.iter().enumerate() {
            match segment.get(fan.wrapping_sub(1)) {
                Some(GCodeCommand::Move {
                    x: Some(x),
                    e: Some(_),
                    ..
                }) => assert_eq!(
                    *x, last_entity_x,
                    "{instance} row {row_index}: the fan command must follow that \
                     row's own last extrusion (x = {last_entity_x}), not another \
                     object's entity"
                ),
                other => panic!(
                    "{instance} row {row_index}: expected the row's last extrusion \
                     before M106, got {other:?}"
                ),
            }
        }
        let fan_offs = raw_indices(segment, "M107");
        for (row_index, &fan_off) in fan_offs.iter().enumerate() {
            assert!(
                fan_off > start_fans[row_index],
                "{instance} row {row_index}: the trailing M107 must follow its \
                 row's M106"
            );
        }
    }
    assert_eq!(
        raw_values(commands, ";OBJECT:"),
        vec!["obj-a", "obj-b"],
        "the annotation plumbing must not disturb the instance order"
    );
}

// ============================================================================
// Review finding N1 — only the first anchor-0 annotation is row-level
// ============================================================================

/// Review finding N1 (medium). `PartCooling::run_finalization`
/// (`modules/core-modules/part-cooling/src/lib.rs`) anchors its overhang bump at
/// `entity_idx - 1`, or `0` when the bridge run *starts* at row index 0 or 1,
/// and its restore at the last bridge entity's index. A row whose bridge run
/// starts at index 1 therefore carries **two** anchor-0 annotations — the layer
/// duty and the bump. The pre-fix partition treated every anchor-0 annotation as
/// row-level, so the bump was copied into every instance, while the restore
/// (anchored on object A's last bridge entity) was dropped for object B as
/// another object's anchor. Object B then ran that whole layer at the
/// bridge-fan speed.
///
/// Fixture, row 0, hand-built (no slice):
///   entities    `[a:OuterWall(x=10), a:BridgeInfill(x=12), a:BridgeInfill(x=14),
///                a:OuterWall(x=16), b:OuterWall(x=20)]`
///   annotations `[M106 S100 @0  (layer duty),
///                 M106 S255 @0  (bump: the bridge run starts at row index 1),
///                 M106 S100 @2  (restore: after the last bridge entity)]`
/// Row 1 carries its own layer duty plus a trailing `M107` (`u32::MAX`), so the
/// multi-row fixture also pins that deviation 5's trailing re-seat still reaches
/// both instances.
///
/// Ruling: only the **first** anchor-0 annotation of a row is row-level and
/// copied into every instance; every later anchor-0 annotation remaps like any
/// other anchor. Object A's copy keeps the bump (its anchor entity 0 is A's),
/// object B's copy drops it (anchor entity 0 is A's).
///
/// Falsified by: copying every anchor-0 annotation again (B's segment gains
/// `M106 S255` — the measured defect); dropping the bump from A too (A's
/// sequence loses `M106 S255`); routing the restore to B (row 0 of B's segment
/// gains a second `M106 S100`); or losing the trailing `M107` from either
/// instance.
#[test]
fn bridge_fan_bump_is_not_copied_across_instances() {
    let mut bridge_row = row(
        0,
        0.2,
        vec![
            entity(OBJECT_A, 101, 10.0, 0.2, 0),
            role_entity(OBJECT_A, 102, 12.0, 0.2, 0, ExtrusionRole::BridgeInfill),
            role_entity(OBJECT_A, 103, 14.0, 0.2, 0, ExtrusionRole::BridgeInfill),
            entity(OBJECT_A, 104, 16.0, 0.2, 0),
            entity(OBJECT_B, 201, 20.0, 0.2, 0),
        ],
    );
    // Producer push order: the layer duty first, then the bump, then the
    // restore (exactly what `PartCooling::run_finalization` pushes for this row).
    bridge_row.annotations = vec![
        LayerAnnotation {
            after_entity_index: 0,
            kind: LayerAnnotationKind::Raw("M106 S100".to_string()),
        },
        LayerAnnotation {
            after_entity_index: 0,
            kind: LayerAnnotationKind::Raw("M106 S255".to_string()),
        },
        LayerAnnotation {
            after_entity_index: 2,
            kind: LayerAnnotationKind::Raw("M106 S100".to_string()),
        },
    ];
    let mut second_row = row(
        1,
        0.4,
        vec![
            entity(OBJECT_A, 105, 10.0, 0.4, 0),
            entity(OBJECT_B, 202, 20.0, 0.4, 0),
        ],
    );
    second_row.annotations = vec![
        LayerAnnotation {
            after_entity_index: 0,
            kind: LayerAnnotationKind::Raw("M106 S100".to_string()),
        },
        LayerAnnotation {
            after_entity_index: u32::MAX,
            kind: LayerAnnotationKind::Raw("M107".to_string()),
        },
    ];
    let rows = vec![bridge_row, second_row];
    let objects = vec![object(OBJECT_A), object(OBJECT_B)];

    let gcode = emitter("by object")
        .emit_gcode_for(&rows, &objects)
        .expect("by-object emission");
    let commands = &gcode.commands;
    let b_marker = index_of_raw(commands, ";OBJECT:obj-b");
    let (a_segment, b_segment) = (&commands[..b_marker], &commands[b_marker..]);

    // Object A owns entity 0, so it keeps all three row-0 annotations in push
    // order: the duty and the bump both sit after entity 0, the restore after
    // entity 2 (the last bridge entity). Row 1 adds its own duty.
    assert_eq!(
        raw_values(a_segment, "M106 S"),
        vec!["100", "255", "100", "100"],
        "object A must run duty, bump, restore for row 0, then row 1's duty"
    );

    // Object B's copy of row 0 keeps the row-level duty (`M106 S100`) and
    // neither the bump nor the restore; row 1 contributes just its duty.
    assert_eq!(
        raw_values(b_segment, "M106 S"),
        vec!["100", "100"],
        "object B must carry only the two layer duties — one per row — and no \
         bridge bump and no restore"
    );
    assert!(
        raw_values(b_segment, "M106 S255").is_empty(),
        "object B must never run at the bridge-fan speed: the bump is anchored on \
         object A's bridge run, not on B's layer"
    );

    // Deviation 5 still holds: the trailing `M107` reaches both instances.
    assert_eq!(
        raw_indices(a_segment, "M107").len(),
        1,
        "object A must carry row 1's trailing fan-off"
    );
    assert_eq!(
        raw_indices(b_segment, "M107").len(),
        1,
        "object B must carry row 1's trailing fan-off too (deviation 5)"
    );
    assert_eq!(
        raw_values(commands, ";OBJECT:"),
        vec!["obj-a", "obj-b"],
        "the annotation rule must not disturb the instance order"
    );
}

// ============================================================================
// AC-5's consumer half — the purge guard is live, and tower-off is what saves it
// ============================================================================

/// AC-5, consumer side. The e2e half asserts "no `;TYPE:Prime tower` and no
/// `MissingToolchangePurge`", which the single-filament e2e fixture cannot fail:
/// the wipe-tower module emits nothing when no layer has a tool change, so the
/// guard never arms. This test builds the state that does arm it — two objects
/// whose first tools differ (the inter-object block emits a `ToolChange`) and one
/// intra-row `tool_changes` entry that survives the partition.
///
/// Under packet 58's forced `enable_prime_tower = false` the run is `Ok` and the
/// boundary tool change is emitted; with the tower on and no purge entities the
/// same fixture returns `MissingToolchangePurge`, proving the guard is live and
/// that the tower-off rule (not a dead guard) is what keeps a by-object
/// multi-tool print alive.
///
/// Falsified by: a guard that never fires (the negative control returns `Ok`), a
/// partition that loses the intra-row tool change (same), a missing boundary
/// `ToolChange`, or a by-object run that only succeeds because the boundary
/// change is silently suppressed.
#[test]
fn two_tool_boundary_purge_guard_is_off() {
    let mut source = row(
        0,
        0.2,
        vec![
            entity(OBJECT_A, 101, 10.0, 0.2, 0),
            entity(OBJECT_B, 201, 20.0, 0.2, 1),
            entity(OBJECT_B, 202, 30.0, 0.2, 0),
        ],
    );
    // Object B's own intra-row change (global anchor 1 = B's first entity);
    // object A's partition drops it as another object's anchor.
    source.tool_changes = vec![ToolChange {
        after_entity_index: 1,
        from_tool: 1,
        to_tool: 0,
    }];
    let rows = vec![source];
    let objects = vec![object(OBJECT_A), object(OBJECT_B)];

    let mut tower_off = config("by object");
    tower_off.enable_prime_tower = false;
    let gcode = DefaultGCodeEmitter::new("by-object-tower-off-test".to_string())
        .with_resolved_config(tower_off)
        .emit_gcode_for(&rows, &objects)
        .expect("a by-object multi-tool run must not need a purge tower");
    assert_eq!(
        tool_changes(&gcode.commands),
        vec![(u32::MAX, 0, 1), (0, 1, 0)],
        "the inter-object block changes 0 -> 1 at the boundary, then object B's \
         own intra-row change runs 1 -> 0"
    );
    assert_eq!(
        raw_values(&gcode.commands, ";OBJECT:"),
        vec!["obj-a", "obj-b"],
        "the multi-tool run still emits both instances"
    );

    // Negative control: tower on, no purge geometry anywhere.
    let mut tower_on = config("by object");
    tower_on.enable_prime_tower = true;
    let error = DefaultGCodeEmitter::new("by-object-tower-on-test".to_string())
        .with_resolved_config(tower_on)
        .emit_gcode_for(&rows, &objects)
        .expect_err("the purge guard must reject a bare tool change when the tower is on");
    assert_eq!(
        error,
        GCodeEmitError::MissingToolchangePurge {
            layer_index: 0,
            tool_change_index: 0,
        },
        "the guard is live: without the tower-off rule this is the error a \
         by-object multi-tool print would hit"
    );
}

// ============================================================================
// Review ruling 3 — the header pressure advance names the first instance's tool
// ============================================================================

/// Review finding (low). The header used to read the whole-print first row's
/// first entity. Row 0 here lists object B's entity first, so that entry is T1,
/// while the first **emitting instance** (objects order) is object A on T0.
/// Canonical `GCode::_do_export` runs one `process_layers` pass per object and
/// its start-of-file `set_pressure_advance` follows the object it prints first.
///
/// Falsified by: reading the whole-print first row (the header becomes
/// `M900 K0.0900`, tool 1's per-tool value, and the stream starts with two
/// identical tool-1 lines).
#[test]
fn opening_pressure_advance_uses_first_instance_tool() {
    let rows = vec![
        row(
            0,
            0.2,
            vec![
                entity(OBJECT_B, 201, 20.0, 0.2, 1),
                entity(OBJECT_A, 101, 10.0, 0.2, 0),
            ],
        ),
        row(1, 0.4, vec![entity(OBJECT_B, 202, 20.0, 0.4, 1)]),
    ];
    let objects = vec![object(OBJECT_A), object(OBJECT_B)];

    let mut resolved = config("by object");
    resolved.enable_pressure_advance = true;
    // The global value is the fallback; both tools carry an override so the
    // header line identifies which tool was read.
    resolved.pressure_advance = 0.02;
    let tool_0 = ResolvedConfig {
        enable_pressure_advance: true,
        pressure_advance: 0.04,
        ..ResolvedConfig::default()
    };
    let tool_1 = ResolvedConfig {
        enable_pressure_advance: true,
        pressure_advance: 0.09,
        ..ResolvedConfig::default()
    };
    let gcode = DefaultGCodeEmitter::new("by-object-pa-header-test".to_string())
        .with_resolved_config(resolved)
        .with_tool_configs(std::collections::BTreeMap::from([
            (0u32, tool_0),
            (1u32, tool_1),
        ]))
        .emit_gcode_for(&rows, &objects)
        .expect("by-object emission");

    let pa_lines: Vec<&str> = gcode
        .commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Raw { text } if text.starts_with("M900 ") => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        pa_lines,
        vec!["M900 K0.0400", "M900 K0.0900"],
        "the header must name the first emitting instance's tool (T0, 0.04), \
         then the boundary tool change to T1 (0.09)"
    );
}

// ============================================================================
// Review finding F1 — the layer-change retract and z-hop reach every instance
// ============================================================================

/// Review finding F1 (measured on a real two-cube by-object slice: cube #1's
/// export carried two `E-` retract lines and three `G0 Z` hops, cube #0's 198
/// of each, one block per row). The `LayerStageCommit::PathOptimization` arm of
/// `apply` (`crates/slicer-runtime/src/layer_executor.rs`) stamps every
/// deferred retract and z-hop with the **live** end-of-layer anchor
/// `ordered_entities.len() - 1`, so the partition attributed the layer-change
/// retract/lift to whichever object owned the row's last entity and dropped it
/// for every other instance. Canonical retracts and lifts every object on every
/// layer change (`GCode::change_layer`, `src/libslic3r/GCode.cpp`), so the entry
/// is a row-level motion event: each instance's copy of the row carries it,
/// re-seated at that copy's last kept entity.
///
/// Falsified by: the row-end retract/z-hop staying with the owner of the row's
/// last entity (object A's partition tables are empty and its emitted segment
/// has no `E-`/hop); a copy seated at anchor 0 instead of object A's last kept
/// entity (the retract/hop would precede A's second entity move); a copy that
/// leaks the `tool_change` anchored at the same index (object A would emit a
/// `T1` it never authored); or a partition that changes the unpartitioned
/// stream (the by-layer control would then carry two retracts/hops).
#[test]
fn layer_change_retract_and_zhop_reach_every_instance() {
    let mut first_row = row(
        0,
        0.2,
        vec![
            entity(OBJECT_A, 101, 10.0, 0.2, 0),
            entity(OBJECT_A, 102, 11.0, 0.2, 0),
            entity(OBJECT_B, 201, 20.0, 0.2, 0),
        ],
    );
    // Exactly what the `Layer::PathOptimization` commit defers for a layer
    // change, all stamped with the row's last entity index (2).
    first_row.retracts = vec![TravelRetract {
        after_entity_index: 2,
        length: 0.8,
        speed: 40.0,
        ..TravelRetract::default()
    }];
    first_row.z_hops = vec![ZHop {
        after_entity_index: 2,
        hop_height: 0.4,
    }];
    // Anchored at the same row end, but entity-specific: AC-2's
    // `side_table_remap` already pins that it stays with its owner.
    first_row.tool_changes = vec![ToolChange {
        after_entity_index: 2,
        from_tool: 0,
        to_tool: 1,
    }];
    let rows = vec![
        first_row,
        row(
            1,
            0.4,
            vec![
                entity(OBJECT_A, 103, 10.0, 0.4, 0),
                entity(OBJECT_B, 202, 20.0, 0.4, 1),
            ],
        ),
    ];
    let instance_ids = [OBJECT_A, OBJECT_B];

    // Partition level: the anchor is what the rule is about.
    let a_rows = partition_instance_rows(&rows, OBJECT_A, &instance_ids, SharedEntities::Excluded);
    assert_eq!(a_rows.len(), 2, "object A prints both rows");
    assert_eq!(
        a_rows[0].retracts,
        vec![TravelRetract {
            after_entity_index: 1,
            length: 0.8,
            speed: 40.0,
            ..TravelRetract::default()
        }],
        "the row-end retract is re-seated at object A's last kept entity (index 1), \
         not dropped as another object's anchor"
    );
    assert_eq!(
        a_rows[0].z_hops,
        vec![ZHop {
            after_entity_index: 1,
            hop_height: 0.4,
        }],
        "the row-end z-hop is re-seated at object A's last kept entity (index 1)"
    );
    assert!(
        a_rows[0].tool_changes.is_empty(),
        "the tool_change anchored at the same row end must not be copied: got {:?}",
        a_rows[0].tool_changes
    );

    let b_rows = partition_instance_rows(&rows, OBJECT_B, &instance_ids, SharedEntities::Excluded);
    assert_eq!(b_rows.len(), 2, "object B prints both rows");
    assert_eq!(
        b_rows[0].retracts,
        vec![TravelRetract {
            after_entity_index: 0,
            length: 0.8,
            speed: 40.0,
            ..TravelRetract::default()
        }],
        "object B owns the row's last entity, so the retract lands at its kept index 0"
    );
    assert_eq!(
        b_rows[0].z_hops,
        vec![ZHop {
            after_entity_index: 0,
            hop_height: 0.4,
        }],
        "object B's z-hop stays at its kept index 0"
    );
    assert_eq!(
        b_rows[0].tool_changes,
        vec![ToolChange {
            after_entity_index: 0,
            from_tool: 0,
            to_tool: 1,
        }],
        "the tool_change stays with its owner (entity-specific, never copied)"
    );

    // Emitter level: both instances actually emit the deferred motion. The
    // fixture's retract is the only one at F2400 (its 40 mm/s x 60; the
    // inter-object block's boundary retract reads `retraction_speed`'s 30 mm/s →
    // 1800 mm/min), so the filter isolates the row-end event.
    let gcode = emitter("by object")
        .emit_gcode_for(&rows, &[object(OBJECT_A), object(OBJECT_B)])
        .expect("by-object emission");
    let commands = &gcode.commands;
    let b_marker = index_of_raw(commands, ";OBJECT:obj-b");
    let (a_segment, b_segment) = (&commands[..b_marker], &commands[b_marker..]);

    let row_end_retracts = |segment: &[GCodeCommand]| -> Vec<(f32, f32)> {
        retracts(segment)
            .into_iter()
            .filter(|(_, speed)| *speed == 2400.0)
            .collect()
    };
    assert_eq!(
        row_end_retracts(a_segment),
        vec![(0.8, 2400.0)],
        "object A's export must carry the layer-change retract"
    );
    assert_eq!(
        row_end_retracts(b_segment),
        vec![(0.8, 2400.0)],
        "object B's export must carry the layer-change retract too"
    );

    // Z-only moves: the z-hop is a pair (up to `row z + hop` = 0.6, back down to
    // the row's Z after the tool change), and object A's segment adds the
    // inter-object lift `max printed Z (0.4) + z_hop (0.4) = 0.8` — never 0.6,
    // so `hop_z` below still isolates the row-end hop (packet 59: the lift reads
    // the incoming tool's `z_hop`; `inter_object_block` pins the value).
    let z_only_moves = |segment: &[GCodeCommand]| -> Vec<f32> {
        segment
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
    let hop_z = 0.2_f32 + 0.4_f32;
    let hop_ups = |segment: &[GCodeCommand]| -> usize {
        z_only_moves(segment)
            .into_iter()
            .filter(|z| *z == hop_z)
            .count()
    };
    assert_eq!(
        hop_ups(a_segment),
        1,
        "object A's export must hop once, after its own row end; got {:?}",
        z_only_moves(a_segment)
    );
    assert_eq!(
        hop_ups(b_segment),
        1,
        "object B's export must hop once, at its own row end; got {:?}",
        z_only_moves(b_segment)
    );

    // Positional proof of the re-seat: on object A the retract and hop follow
    // A's **second** (last kept) entity move, not its first.
    let a_last_kept_entity_move = a_segment
        .iter()
        .position(|command| matches!(command, GCodeCommand::Move { x: Some(x), .. } if *x == 11.0))
        .expect("object A's second entity must emit a move at x = 11");
    let a_row_end_retract = a_segment
        .iter()
        .position(
            |command| matches!(command, GCodeCommand::Retract { speed, .. } if *speed == 2400.0),
        )
        .expect("object A's segment must carry the row-end retract");
    assert!(
        a_row_end_retract > a_last_kept_entity_move,
        "the retract must be re-seated at anchor 1 (after A's last kept entity), \
         not at anchor 0"
    );
    let a_row_end_hop = a_segment
        .iter()
        .position(|command| {
            matches!(command, GCodeCommand::Move { x: None, y: None, z: Some(z), .. } if *z == hop_z)
        })
        .expect("object A's segment must carry the row-end hop");
    assert!(
        a_row_end_hop > a_last_kept_entity_move,
        "the z-hop must be re-seated at anchor 1 (after A's last kept entity), \
         not at anchor 0"
    );

    assert!(
        tool_changes(a_segment).is_empty(),
        "object A must not emit the tool_change anchored on object B's entity; got {:?}",
        tool_changes(a_segment)
    );
    assert_eq!(
        tool_changes(b_segment),
        vec![(0, 0, 1)],
        "object B keeps the tool_change anchored on its own entity, once"
    );

    // Negative control: the unpartitioned by-layer stream is unchanged — the
    // same fixture still emits exactly one retract and one z-hop.
    let by_layer = emitter("by layer")
        .emit_gcode_for(&rows, &[object(OBJECT_A), object(OBJECT_B)])
        .expect("by-layer emission");
    assert_eq!(
        retracts(&by_layer.commands),
        vec![(0.8, 2400.0)],
        "by-layer must carry the fixture's single row-end retract, unchanged"
    );
    assert_eq!(
        z_only_moves(&by_layer.commands),
        vec![hop_z, 0.2],
        "by-layer must carry the fixture's single row-end hop pair (up, down), \
         unchanged"
    );
}

// ============================================================================
// Review finding F2 — a bridge-fan bump follows the previous entity's owner
// ============================================================================

/// Review finding F2 **pin**, not a celebration. `PartCooling::run_finalization`
/// (`modules/core-modules/part-cooling/src/lib.rs`) anchors an overhang bridge
/// bump at `run_start - 1`, which means "after the entity **before** the bridge
/// run" — i.e. really "before entity `run_start`". The partition's remap reads
/// the anchor as "after entity k", so the bump goes to the owner of the
/// previous entity. When the bridge run starts at row index 1 (object B's
/// `BridgeInfill`), the bump at anchor 0 lands in object A's segment and the
/// restore at anchor 1 lands in object B's: A runs a bump with no restore, B a
/// restore with no bump. The symmetric case (a restore on a run end that is
/// another object's entity) wants the opposite side, so no single anchor-side
/// rule fixes both without an intent marker. Canonical computes fan state per
/// object (the `CoolingBuffer` is reset per instance,
/// `src/libslic3r/GCode.cpp`), and carrier ticket 200
/// (`docs/specs/orca-feature-gap/issues/200-per-instance-cooling-layer-time.md`)
/// owns the real fix. This test records today's behaviour — packet § Deviations
/// item 11 — so that fix has to change it deliberately.
///
/// Falsified by: any change that routes the bump or the restore differently
/// (for example a per-instance cooling model). That failure is the intended
/// signal: update this pin together with the deviation, not around it.
#[test]
fn bridge_bump_owner_follows_the_anchored_entity() {
    let mut source = row(
        0,
        0.2,
        vec![
            entity(OBJECT_A, 101, 10.0, 0.2, 0),
            role_entity(OBJECT_B, 201, 20.0, 0.2, 0, ExtrusionRole::BridgeInfill),
            entity(OBJECT_B, 202, 30.0, 0.2, 0),
        ],
    );
    // `PartCooling::run_finalization`'s push order for this row: the layer
    // duty, then the bridge bump (`run_start - 1 = 0`), then the restore
    // (`run_end = 1`).
    source.annotations = vec![
        LayerAnnotation {
            after_entity_index: 0,
            kind: LayerAnnotationKind::Raw("M106 S100".to_string()),
        },
        LayerAnnotation {
            after_entity_index: 0,
            kind: LayerAnnotationKind::Raw("M106 S255".to_string()),
        },
        LayerAnnotation {
            after_entity_index: 1,
            kind: LayerAnnotationKind::Raw("M106 S100".to_string()),
        },
    ];
    let rows = vec![source];

    let gcode = emitter("by object")
        .emit_gcode_for(&rows, &[object(OBJECT_A), object(OBJECT_B)])
        .expect("by-object emission");
    let commands = &gcode.commands;
    let b_marker = index_of_raw(commands, ";OBJECT:obj-b");
    let (a_segment, b_segment) = (&commands[..b_marker], &commands[b_marker..]);

    assert_eq!(
        raw_values(a_segment, "M106 S"),
        vec!["100", "255"],
        "recorded behaviour: object A carries the layer duty and the bridge bump \
         (the bump is anchored at run_start - 1 = 0, object A's entity), but not \
         the restore anchored on object B's bridge entity"
    );
    assert_eq!(
        raw_values(b_segment, "M106 S"),
        vec!["100", "100"],
        "recorded behaviour: object B carries the layer duty and the restore \
         remapped onto its first entity; the bump stayed with object A"
    );
    assert!(
        raw_values(b_segment, "M106 S255").is_empty(),
        "object B never runs the bridge-fan speed — the deviation is the missing \
         bump/restore pairing, not a leaked bump"
    );
    assert_eq!(
        raw_values(commands, ";OBJECT:"),
        vec!["obj-a", "obj-b"],
        "the annotation rule must not disturb the instance order"
    );
}

/// AC-6 differential leg (packet rust-audit-remediation_10 step 2):
/// `object_world_xy_centre` is private, so the leg reaches it through
/// by-object emission. The inter-object travel target must be the incoming
/// instance's placed bbox centre for the legacy `Transform3d { matrix: [0.0; 16] }`
/// and for `Transform3d::IDENTITY` alike — and that centre rather than the
/// instance row centre (`rows_xy_centre` over the same rows is (58, 20): the
/// entity paths sit at y = 20 and span x 15..101).
#[test]
fn object_world_xy_centre_zero_transform_equals_identity() {
    let travel_target = |b_transform: Transform3d| -> (f32, f32) {
        let objects = vec![
            object_with_mesh(
                OBJECT_A,
                mesh_box(0.0, 0.0, 20.0, 20.0),
                Transform3d { matrix: [0.0; 16] },
            ),
            object_with_mesh(OBJECT_B, mesh_box(100.0, 0.0, 120.0, 20.0), b_transform),
        ];
        let gcode = transition_emitter("by object")
            .emit_gcode_for(&transition_rows(0), &objects)
            .expect("by-object emission");
        let block = block_before(&gcode.commands, ";OBJECT:obj-b", 3);
        match &block[2] {
            GCodeCommand::Move {
                x: Some(x),
                y: Some(y),
                z: None,
                ..
            } => (*x, *y),
            other => panic!("expected the block's third command to be an XY Move, got {other:?}"),
        }
    };

    let zero_target = travel_target(Transform3d { matrix: [0.0; 16] });
    let identity_target = travel_target(Transform3d::IDENTITY);

    assert_eq!(
        zero_target, identity_target,
        "the zero matrix and the identity diagonal must give the same inter-object travel target"
    );
    assert_eq!(
        zero_target,
        (110.0, 10.0),
        "the target is the placed bbox centre ((100 + 120) / 2, (0 + 20) / 2), \
         not the instance row centre (58, 20) and not (0, 0)"
    );
}

// ----------------------------------------------------------------------------
// Packet 62 AC-2: point_annotations follow their entity rows
// ----------------------------------------------------------------------------

#[test]
fn point_annotations_follow_entity_rows() {
    use slicer_ir::EntityPointAnnotation;
    let mut source = row(
        0,
        0.2,
        vec![
            entity(OBJECT_A, 101, 10.0, 0.2, 0),
            entity(OBJECT_B, 201, 50.0, 0.2, 0),
            entity(OBJECT_A, 102, 30.0, 0.2, 0),
        ],
    );
    source.point_annotations = vec![
        EntityPointAnnotation {
            entity_id: 101,
            point_index: 1,
            kind: LayerAnnotationKind::Raw("A101".to_string()),
        },
        EntityPointAnnotation {
            entity_id: 201,
            point_index: 0,
            kind: LayerAnnotationKind::Raw("B201".to_string()),
        },
        EntityPointAnnotation {
            entity_id: 102,
            point_index: 1,
            kind: LayerAnnotationKind::Raw("A102".to_string()),
        },
    ];

    let a_rows = partition_instance_rows(
        std::slice::from_ref(&source),
        OBJECT_A,
        &[OBJECT_A, OBJECT_B],
        SharedEntities::Excluded,
    );
    assert_eq!(a_rows.len(), 1);
    let a_ids: Vec<u64> = a_rows[0]
        .point_annotations
        .iter()
        .map(|annotation| annotation.entity_id)
        .collect();
    assert_eq!(
        a_ids,
        vec![101, 102],
        "object A keeps exactly its own point annotations, in order"
    );
    assert_eq!(a_rows[0].point_annotations[0].point_index, 1);
    assert_eq!(a_rows[0].point_annotations[1].point_index, 1);

    let b_rows = partition_instance_rows(
        std::slice::from_ref(&source),
        OBJECT_B,
        &[OBJECT_A, OBJECT_B],
        SharedEntities::Excluded,
    );
    assert_eq!(b_rows.len(), 1);
    assert_eq!(
        b_rows[0]
            .point_annotations
            .iter()
            .map(|annotation| annotation.entity_id)
            .collect::<Vec<_>>(),
        vec![201],
        "object B keeps exactly its own point annotation"
    );
}

// ============================================================================
// Packet 66 (P92) AC-2: first-to-second-layer temperature resets per object
// ============================================================================

#[test]
fn second_layer_temperature_resets_per_object() {
    let mut thermal = config("by object");
    thermal
        .extensions
        .insert("nozzle_temperature".to_string(), ConfigValue::Int(220));
    thermal.extensions.insert(
        "nozzle_temperature_initial_layer".to_string(),
        ConfigValue::Int(200),
    );
    let thermal_emitter =
        DefaultGCodeEmitter::new("packet-66-by-object".to_string()).with_resolved_config(thermal);

    // Two objects, each with exactly two layers. The second layer of each
    // instance must emit its own Temperature command (canonical
    // `GCode::_do_export` resets `m_second_layer_things_done = false` per
    // object instance).
    let rows = vec![
        row(0, 0.2, vec![entity(OBJECT_A, 101, 10.0, 0.2, 0)]),
        row(1, 0.2, vec![entity(OBJECT_B, 201, 20.0, 0.2, 0)]),
        row(2, 0.4, vec![entity(OBJECT_A, 102, 10.0, 0.4, 0)]),
        row(3, 0.4, vec![entity(OBJECT_B, 202, 20.0, 0.4, 0)]),
    ];
    let objects = vec![object(OBJECT_A), object(OBJECT_B)];
    let gcode = thermal_emitter
        .emit_gcode_for(&rows, &objects)
        .expect("by-object thermal emission must succeed");
    let temperatures: Vec<(u32, f32, bool)> = gcode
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
        .collect();
    assert_eq!(
        temperatures,
        vec![(0, 220.0, false), (0, 220.0, false)],
        "each object instance must emit its own layer-2 transition exactly once"
    );

    let second_object = index_of_raw(&gcode.commands, ";OBJECT:obj-b");
    let first_instance = gcode.commands[..second_object]
        .iter()
        .filter(|command| matches!(command, GCodeCommand::Temperature { .. }))
        .count();
    let second_instance = gcode.commands[second_object..]
        .iter()
        .filter(|command| matches!(command, GCodeCommand::Temperature { .. }))
        .count();
    assert_eq!(
        (first_instance, second_instance),
        (1, 1),
        "each object's own stream must carry exactly one Temperature command"
    );
}

/// AC-5 (packet `orca-feature-gaps_70`): in a two-object sequential print with
/// `hot_plate_temp_initial_layer = 70` and `hot_plate_temp = 60`, each object
/// emits its own layer-2 `M140 S60 ; set bed temperature`, because the
/// inter-object transition re-syncs the writer state to the initial-layer
/// temperature before each subsequent instance. That reset applies under
/// Klipper too (canonical `GCode::_do_export` calls
/// `_print_first_layer_bed_temperature(..., wait = false)` at every transition),
/// even though Klipper skips the start-time sync for the first instance.
#[test]
fn second_layer_bed_temperature_resets_per_object() {
    let rows = vec![
        row(
            0,
            0.2,
            vec![
                entity(OBJECT_A, 101, 10.0, 0.2, 0),
                entity(OBJECT_B, 201, 50.0, 0.2, 0),
            ],
        ),
        row(
            1,
            0.4,
            vec![
                entity(OBJECT_A, 102, 10.0, 0.4, 0),
                entity(OBJECT_B, 202, 50.0, 0.4, 0),
            ],
        ),
    ];
    let objects = vec![object(OBJECT_A), object(OBJECT_B)];
    for flavor in [GcodeFlavor::Marlin, GcodeFlavor::Klipper] {
        let mut config = ResolvedConfig::default();
        config.extensions.insert(
            "print_sequence".to_string(),
            ConfigValue::String("by object".to_string()),
        );
        config.extensions.insert(
            "curr_bed_type".to_string(),
            ConfigValue::String("High Temp Plate".to_string()),
        );
        config.extensions.insert(
            "hot_plate_temp_initial_layer".to_string(),
            ConfigValue::Int(70),
        );
        config
            .extensions
            .insert("hot_plate_temp".to_string(), ConfigValue::Int(60));
        let gcode = DefaultGCodeEmitter::new("bed-temp-reset-test".to_string())
            .with_resolved_config(config)
            .with_flavor(flavor)
            .emit_gcode_for(&rows, &objects)
            .expect("two-object two-layer emission must succeed");
        let commands = &gcode.commands;
        let m140_positions: Vec<usize> = commands
            .iter()
            .enumerate()
            .filter_map(|(index, command)| match command {
                GCodeCommand::Raw { text } if text == "M140 S60 ; set bed temperature" => {
                    Some(index)
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            m140_positions.len(),
            2,
            "{flavor:?}: each instance must emit its own layer-2 M140 S60; commands: {commands:?}"
        );
        let object_b_marker = commands
            .iter()
            .position(
                |command| matches!(command, GCodeCommand::Raw { text } if text == ";OBJECT:obj-b"),
            )
            .expect("second instance marker must exist");
        assert!(
            m140_positions[0] < object_b_marker,
            "{flavor:?}: first object's layer-2 M140 must precede the second object"
        );
        assert!(
            m140_positions[1] > object_b_marker,
            "{flavor:?}: second object's layer-2 M140 must follow the second object marker"
        );
        for &position in &m140_positions {
            let height_before = commands[..position]
                .iter()
                .rposition(|command| {
                    matches!(command, GCodeCommand::Raw { text } if text.starts_with(";HEIGHT:"))
                })
                .expect("a layer marker triple must precede the M140");
            assert!(
                matches!(
                    &commands[height_before + 1],
                    GCodeCommand::Raw { text } if text == "M140 S60 ; set bed temperature"
                ),
                "{flavor:?}: M140 must sit immediately after ;HEIGHT:"
            );
        }
    }
}

/// AC-3 (packet 68): in a two-object sequential print whose second object uses
/// tool 1 with offset `10x5`, the inter-object `next_start` XY travel shifts by
/// `(-10.0, -5.0)`.
#[test]
fn extruder_offset_shifts_inter_object_travel() {
    fn offset_config(offset: &str) -> ResolvedConfig {
        let mut config = ResolvedConfig::default();
        config.extensions.insert(
            "extruder_offset".to_string(),
            ConfigValue::String(offset.to_string()),
        );
        config
    }

    let objects = vec![
        object_with_mesh(
            OBJECT_A,
            mesh_box(0.0, 0.0, 20.0, 20.0),
            Transform3d { matrix: [0.0; 16] },
        ),
        object_with_mesh(
            OBJECT_B,
            mesh_box(100.0, 0.0, 120.0, 20.0),
            Transform3d { matrix: [0.0; 16] },
        ),
    ];
    let rows = transition_rows(1);

    let travel_to_object_b = |tool_one_offset: &str| -> (f32, f32) {
        let emitter = emitter_with_config(transition_config("by object"))
            .with_extruder_configs(std::collections::BTreeMap::from([
                (0, offset_config("0x0")),
                (1, offset_config(tool_one_offset)),
            ]))
            .with_filament_map(vec![0, 1]);
        let gcode = emitter
            .emit_gcode_for(&rows, &objects)
            .expect("by-object emission must succeed");
        let block = block_before(&gcode.commands, ";OBJECT:obj-b", 3);
        match &block[2] {
            GCodeCommand::Move {
                x: Some(x),
                y: Some(y),
                z: None,
                ..
            } => (*x, *y),
            other => panic!("expected the inter-object XY travel as block[2], got {other:?}"),
        }
    };

    assert_eq!(
        travel_to_object_b("0x0"),
        (110.0, 10.0),
        "control: the incoming object's placed bbox centre"
    );
    assert_eq!(
        travel_to_object_b("10x5"),
        (100.0, 5.0),
        "the next_start travel is shifted by the incoming tool's (-10, -5) offset"
    );
}

// ============================================================================
// AC-4 (packet orca-feature-gaps_24) — object markers follow the ;OBJECT: sentinel
// ============================================================================

/// AC-4. In a two-instance by-object emission with `exclude_object = true` and
/// `gcode_label_objects = true`, each instance's `;OBJECT:<id>` sentinel
/// precedes its start label / firmware marker, and the inter-object transition
/// block still sits immediately before the next `;OBJECT:<id>` so
/// `machine-gcode-emit`'s `printing_by_object_gcode` splice site stays intact.
#[test]
fn object_markers_follow_by_object_sentinel() {
    let mut config = config("by object");
    config
        .extensions
        .insert("exclude_object".to_string(), ConfigValue::Bool(true));
    config
        .extensions
        .insert("gcode_label_objects".to_string(), ConfigValue::Bool(true));
    let emitter = DefaultGCodeEmitter::new("by-object-object-marker-test".to_string())
        .with_resolved_config(config)
        .with_flavor(GcodeFlavor::Klipper);

    let rows = vec![row(
        0,
        0.2,
        vec![
            entity(OBJECT_A, 101, 10.0, 0.2, 0),
            entity(OBJECT_B, 201, 20.0, 0.2, 0),
        ],
    )];
    let objects = vec![object(OBJECT_A), object(OBJECT_B)];
    let gcode = emitter
        .emit_gcode_for(&rows, &objects)
        .expect("by-object emission with object markers");

    let raw_at = |index: usize| -> &str {
        match &gcode.commands[index] {
            GCodeCommand::Raw { text } => text.as_str(),
            other => panic!("expected Raw at {index}, got {other:?}"),
        }
    };

    let a_marker = index_of_raw(&gcode.commands, ";OBJECT:obj-a");
    let b_marker = index_of_raw(&gcode.commands, ";OBJECT:obj-b");
    assert!(
        raw_at(a_marker + 1).starts_with("; OBJECT_START id=obj-a"),
        "instance A's start label must immediately follow ;OBJECT:obj-a, got {:?}",
        raw_at(a_marker + 1)
    );
    assert!(
        raw_at(a_marker + 2).starts_with("EXCLUDE_OBJECT_START NAME=pnp_"),
        "instance A's firmware start marker must follow ;OBJECT:obj-a, got {:?}",
        raw_at(a_marker + 2)
    );
    assert!(
        raw_at(b_marker + 1).starts_with("; OBJECT_START id=obj-b"),
        "instance B's start label must immediately follow ;OBJECT:obj-b, got {:?}",
        raw_at(b_marker + 1)
    );
    assert!(
        raw_at(b_marker + 2).starts_with("EXCLUDE_OBJECT_START NAME=pnp_"),
        "instance B's firmware start marker must follow ;OBJECT:obj-b, got {:?}",
        raw_at(b_marker + 2)
    );

    // Each instance's end markers precede the next instance's transition block
    // (or end the stream for the last instance).
    let a_end_label = index_of_raw(&gcode.commands, "; OBJECT_END id=obj-a");
    let a_end_marker = gcode
        .commands
        .iter()
        .position(|command| {
            matches!(command, GCodeCommand::Raw { text }
                if text.starts_with("EXCLUDE_OBJECT_END NAME=pnp_"))
        })
        .expect("instance A must emit EXCLUDE_OBJECT_END");
    assert!(
        a_end_label < a_end_marker && a_end_marker < b_marker,
        "instance A's end markers must close before the transition into B \
         (label {a_end_label}, marker {a_end_marker}, b marker {b_marker})"
    );
    let b_end_label = index_of_raw(&gcode.commands, "; OBJECT_END id=obj-b");
    assert!(
        b_end_label > b_marker,
        "instance B's end label must follow its start"
    );

    // The `printing_by_object_gcode` splice seam immediately before
    // `;OBJECT:obj-b` is untouched: the three transition commands (retract,
    // lift, XY travel) remain directly ahead of the sentinel.
    assert!(
        b_marker >= 3,
        "transition block must exist before ;OBJECT:obj-b"
    );
    match &gcode.commands[b_marker - 3] {
        GCodeCommand::Retract { .. } => {}
        other => panic!("expected boundary Retract three commands before marker, got {other:?}"),
    }
    match &gcode.commands[b_marker - 2] {
        GCodeCommand::Move {
            x: None,
            y: None,
            z: Some(_),
            ..
        } => {}
        other => panic!("expected lift Z move two commands before marker, got {other:?}"),
    }
    match &gcode.commands[b_marker - 1] {
        GCodeCommand::Move {
            x: Some(_),
            y: Some(_),
            z: None,
            ..
        } => {}
        other => panic!("expected XY travel move immediately before marker, got {other:?}"),
    }
}

/// Packet orca-feature-gaps_23 AC-10: `emit_inter_object_block` preserves
/// incoming-tool `z_hop_for_tool` selection and adds `z_offset` to the emitted
/// boundary lift; `use_firmware_retraction` also selects `Firmware` on its
/// boundary `Retract`.
#[test]
fn inter_object_lift_preserves_z_hop_and_applies_z_offset() {
    let objects = vec![
        object_with_mesh(
            OBJECT_A,
            mesh_box(0.0, 0.0, 20.0, 20.0),
            Transform3d { matrix: [0.0; 16] },
        ),
        object_with_mesh(
            OBJECT_B,
            mesh_box(100.0, 0.0, 120.0, 20.0),
            Transform3d { matrix: [0.0; 16] },
        ),
    ];

    let mut global = transition_config("by object");
    global
        .extensions
        .insert("z_hop".to_string(), ConfigValue::Float(0.8));
    global
        .extensions
        .insert("z_offset".to_string(), ConfigValue::Float(0.5));
    let tool_1 = ResolvedConfig {
        extensions: std::collections::BTreeMap::from([(
            "z_hop".to_string(),
            ConfigValue::Float(1.5),
        )]),
        ..ResolvedConfig::default()
    };
    let emitter = || {
        emitter_with_config(global.clone())
            .with_tool_configs(std::collections::BTreeMap::from([(1u32, tool_1.clone())]))
    };
    let lift_of = |object_b_tool: u32| -> f32 {
        let gcode = emitter()
            .emit_gcode_for(&transition_rows(object_b_tool), &objects)
            .expect("by-object emission");
        match &block_before(&gcode.commands, ";OBJECT:obj-b", 3)[1] {
            GCodeCommand::Move {
                x: None,
                y: None,
                z: Some(z),
                ..
            } => *z,
            other => {
                panic!("expected the block's second command to be a Z-only Move, got {other:?}")
            }
        }
    };
    let same_tool_lift = lift_of(0);
    assert!(
        (same_tool_lift - (0.6 + 0.8 + 0.5)).abs() < 1e-6,
        "same-tool boundary lift must be 0.6 + global z_hop 0.8 + z_offset 0.5 = 1.9, \
         got {same_tool_lift}"
    );
    let toolchange_lift = lift_of(1);
    assert!(
        (toolchange_lift - (0.6 + 1.5 + 0.5)).abs() < 1e-6,
        "toolchange boundary lift must read the incoming tool's z_hop 1.5 plus \
         z_offset 0.5 = 2.6, got {toolchange_lift}"
    );

    // The boundary retract honours use_firmware_retraction.
    let mut firmware_global = transition_config("by object");
    firmware_global.extensions.insert(
        "use_firmware_retraction".to_string(),
        ConfigValue::Bool(true),
    );
    let gcode = emitter_with_config(firmware_global)
        .emit_gcode_for(&transition_rows(0), &objects)
        .expect("by-object emission");
    match &block_before(&gcode.commands, ";OBJECT:obj-b", 3)[0] {
        GCodeCommand::Retract { mode, .. } => assert_eq!(
            *mode,
            RetractMode::Firmware,
            "use_firmware_retraction must force the boundary retract to Firmware"
        ),
        other => panic!("expected the block's first command to be Retract, got {other:?}"),
    }
}
