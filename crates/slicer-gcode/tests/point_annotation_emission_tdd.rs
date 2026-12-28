//! Packet 62 AC-1: mid-path point-annotation emission placement and
//! roll-forward through simplification (`DefaultGCodeEmitter::emit_instance`).
#![allow(missing_docs)]

use slicer_gcode::{DefaultGCodeEmitter, GCodeEmitter};
use slicer_ir::{
    EntityPointAnnotation, ExtrusionPath3D, ExtrusionRole, GCodeCommand, LayerAnnotationKind,
    LayerCollectionIR, Point3WithWidth, PrintEntity, RegionKey, ResolvedConfig, TravelMove,
};
use slicer_sdk::test_support::fixtures::{extrusion_path3d_base, print_entity_base};

fn point(x: f32, y: f32) -> Point3WithWidth {
    Point3WithWidth {
        x,
        y,
        z: 0.2,
        width: 0.4,
        flow_factor: 1.0,
        ..Default::default()
    }
}

/// Six-point closed entity: p0(0,0), p1(0,1), p2(1,1), p3(2,1), p4(2,0),
/// p5(0,0). With simplification off all six points are kept; with the default
/// resolution p2 (collinear on p1..p3) is pruned while p1, p3, p4, p5 stay.
/// The default 10% seam-gap clip moves the closed loop's terminal vertex 0.04
/// mm back along the closing edge: p5 lands at (0.04, 0).
fn entity() -> PrintEntity {
    PrintEntity {
        entity_id: 1,
        path: ExtrusionPath3D {
            points: vec![
                point(0.0, 0.0),
                point(0.0, 1.0),
                point(1.0, 1.0),
                point(2.0, 1.0),
                point(2.0, 0.0),
                point(0.0, 0.0),
            ],
            ..extrusion_path3d_base(ExtrusionRole::OuterWall)
        },
        region_key: RegionKey {
            global_layer_index: 0,
            object_id: "obj".to_string(),
            region_id: 0,
            variant_chain: Vec::new(),
        },
        ..print_entity_base(ExtrusionRole::OuterWall)
    }
}

fn layer() -> LayerCollectionIR {
    let mut entity = entity();
    let entity_id = entity.entity_id;
    entity.path.order_lock = None;
    LayerCollectionIR {
        global_layer_index: 0,
        z: 0.2,
        ordered_entities: vec![entity],
        point_annotations: vec![
            EntityPointAnnotation {
                entity_id,
                point_index: 2,
                kind: LayerAnnotationKind::Raw("A".to_string()),
            },
            EntityPointAnnotation {
                entity_id,
                point_index: 3,
                kind: LayerAnnotationKind::Raw("B".to_string()),
            },
            EntityPointAnnotation {
                entity_id,
                point_index: 9,
                kind: LayerAnnotationKind::Raw("C".to_string()),
            },
        ],
        travel_moves: vec![
            // exhaustive: AC-1 travel fixture; all five fields intentional.
            TravelMove {
                entity_id,
                x: Some(9.0),
                y: Some(9.0),
                z: None,
                f: Some(6000.0),
            },
        ],
        ..Default::default()
    }
}

fn tokens(commands: &[GCodeCommand]) -> Vec<String> {
    let mut out = Vec::new();
    for command in commands {
        match command {
            GCodeCommand::Raw { text } => out.push(text.clone()),
            GCodeCommand::Move { x: Some(x), .. } => out.push(format!("M{x}")),
            _ => {}
        }
    }
    out
}

fn emit_with(config: ResolvedConfig) -> Vec<GCodeCommand> {
    let emitter = DefaultGCodeEmitter::new("packet62-ac1".to_string()).with_resolved_config(config);
    emitter
        .emit_gcode(&[layer()])
        .expect("emit_gcode must succeed")
        .commands
}

#[test]
fn point_annotations_emit_mid_path_with_roll_forward() {
    // Nothing pruned: disable simplification and short-segment pruning.
    let unpruned_config = ResolvedConfig {
        gcode_resolution: 0.0,
        min_segment_length: 0.0,
        ..Default::default()
    };
    let unpruned = emit_with(unpruned_config);
    let sequence = tokens(&unpruned);
    // Filter out the layer header raws so only moves/annotations remain.
    let filtered: Vec<&str> = sequence
        .iter()
        .map(String::as_str)
        .filter(|token| !token.starts_with(';') && !token.starts_with("M73"))
        .collect();
    let expected = vec!["M0", "M0", "A", "M1", "B", "M2", "M2", "M0.04", "C"];
    // Moves: p0 (x=0), p1 (x=0), p2 (x=1), p3 (x=2), p4 (x=2), p5 (x=0.04, seam-gap clipped).
    // A sits before Move p2, B before Move p3, C after Move p5.
    assert_eq!(
        &filtered[..expected.len()],
        &expected[..],
        "unpruned order must be Move p0, Move p1, A, Move p2, B, Move p3, Move p4, Move p5, C: {filtered:?}"
    );

    // Retract/travel sequence comes after C (the travel move's target X is
    // emitted as travel after the entity's after-entity block).
    let c_index = filtered.iter().position(|token| *token == "C").unwrap();
    let tail = &filtered[c_index + 1..];
    assert!(
        tail.contains(&"M9") || tail.contains(&"M9.0"),
        "travel after the entity must follow C: {tail:?}"
    );

    // Point 2 pruned (default simplification): A and B keep push order and
    // both come before Move p3.
    let pruned = emit_with(ResolvedConfig::default());
    let pruned_filtered: Vec<String> = tokens(&pruned)
        .into_iter()
        .filter(|token| !token.starts_with(';') && !token.starts_with("M73"))
        .collect();
    let tokens_ref: Vec<&str> = pruned_filtered.iter().map(String::as_str).collect();
    let a = tokens_ref.iter().position(|t| *t == "A").unwrap();
    let b = tokens_ref.iter().position(|t| *t == "B").unwrap();
    let c = tokens_ref.iter().position(|t| *t == "C").unwrap();
    assert!(a < b && b < c, "A then B then C: {tokens_ref:?}");
    // Move p3 is the move at x=2 that follows p2 (the second x=2 move).
    let p3_move = tokens_ref
        .iter()
        .enumerate()
        .filter(|(_, token)| **token == "M2")
        .nth(1)
        .map(|(index, _)| index)
        .expect("Move p3 at x=2");
    assert!(
        b < p3_move,
        "both A and B must land before Move p3: {tokens_ref:?}"
    );
    // No Move p2 (x=1) in the pruned stream.
    assert!(
        !tokens_ref.contains(&"M1"),
        "p2 must be pruned: {tokens_ref:?}"
    );
}
