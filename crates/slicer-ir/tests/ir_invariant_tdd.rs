#![allow(missing_docs)]

//! TDD tests for packet `rust-audit-remediation_11_layer-and-parallel-vec-invariants` —
//! the invariant owners that live in `slicer-ir`.
//!
//! Acceptance criteria exercised (the `slicer-ir` halves):
//!   - AC-7: `SupportPlanSkeleton::{try_new, validate, points_with_wall_counts}`
//!     own the `points` / `wall_counts` length rule. `left` is always the
//!     wall-count side and `right` always the point side.
//!   - AC-8: `EntitySpeedProfile::{for_entity, validate_for}` own the
//!     `factors` / point-count length rule under the same convention.
//!   - AC-N2: `layer_index::renumber_rows_for_insert` owns the synthetic-insert
//!     shift (row indices and entity `region_key`s) and refuses to wrap `u32`.

use slicer_ir::{
    renumber_rows_for_insert, EntitySpeedProfile, ExtrusionPath3D, ExtrusionRole,
    LayerCollectionIR, LayerRowIndexError, ParallelVecLengthMismatch, Point3, PrintEntity,
    RegionKey, SupportPlanSkeleton,
};

fn point(z: f32) -> Point3 {
    Point3 { x: 0.0, y: 0.0, z }
}

#[test]
fn support_plan_skeleton_rejects_a_wall_count_mismatch() {
    let p0 = point(0.1);
    let p1 = point(0.2);

    // The constructor refuses a length disagreement; the error carries the
    // wall-count side in `left` and the point side in `right`, and Display
    // prints both lengths.
    let err = SupportPlanSkeleton::try_new(vec![p0, p1], vec![1]).unwrap_err();
    assert_eq!(err, ParallelVecLengthMismatch { left: 1, right: 2 });
    let message = err.to_string();
    assert!(
        message.contains("wall-counts length 1"),
        "Display must carry the wall-count-side length, got: {message}"
    );
    assert!(
        message.contains("points length 2"),
        "Display must carry the point-side length, got: {message}"
    );

    // Agreeing lengths are accepted, including two empty vectors.
    assert!(SupportPlanSkeleton::try_new(vec![p0], vec![1]).is_ok());
    assert!(SupportPlanSkeleton::try_new(vec![], vec![]).is_ok());

    // A struct-literal skeleton — the shape a deserialize can hand back —
    // fails the checked reader, while the zip-based pairing iterator yields
    // the shorter length instead of panicking.
    let literal = SupportPlanSkeleton {
        points: vec![p0, p1],
        wall_counts: vec![1],
    };
    assert_eq!(
        literal.validate(),
        Err(ParallelVecLengthMismatch { left: 1, right: 2 })
    );
    let pairs: Vec<(&Point3, u32)> = literal.points_with_wall_counts().collect();
    assert_eq!(pairs, vec![(&p0, 1)]);
}

#[test]
fn entity_speed_profile_validates_against_the_target_point_count() {
    // One factor per point is accepted; a short profile is refused with the
    // factor side in `left` and the point count in `right`.
    assert!(EntitySpeedProfile::for_entity(3, 2, vec![1.0, 1.0]).is_ok());
    assert_eq!(
        EntitySpeedProfile::for_entity(3, 2, vec![1.0]).unwrap_err(),
        ParallelVecLengthMismatch { left: 1, right: 2 }
    );

    // The checked reader validates a struct-literal profile against the
    // target entity's point count.
    let literal = EntitySpeedProfile {
        entity_id: 3,
        factors: vec![],
    };
    assert_eq!(
        literal.validate_for(2),
        Err(ParallelVecLengthMismatch { left: 0, right: 2 })
    );
}

// ── AC-N2 (packet 11, step 3): the insert shift cannot wrap an index ──

fn row_with_index(global_layer_index: u32) -> LayerCollectionIR {
    LayerCollectionIR {
        global_layer_index,
        ..Default::default()
    }
}

fn entity_with_key(global_layer_index: u32) -> PrintEntity {
    // exhaustive: watched type with no Default impl; fixture pins every field
    PrintEntity {
        entity_id: 1,
        // exhaustive: ExtrusionPath3D is a watched type with no Default impl
        path: ExtrusionPath3D {
            points: Vec::new(),
            role: ExtrusionRole::OuterWall,
            speed_factor: 1.0,
            tool_index: None,
            order_lock: None,
        },
        role: ExtrusionRole::OuterWall,
        region_key: RegionKey {
            global_layer_index,
            ..Default::default()
        },
        topo_order: 0,
        tool_index: 0,
    }
}

fn row_with_entity(global_layer_index: u32, entity_key: u32) -> LayerCollectionIR {
    LayerCollectionIR {
        global_layer_index,
        ordered_entities: vec![entity_with_key(entity_key)],
        ..Default::default()
    }
}

#[test]
fn renumber_rows_for_insert_rejects_u32_max() {
    // A touched row at u32::MAX fails before anything is written: no
    // saturating increment, no partial shift, no duplicate.
    let mut rows = vec![row_with_index(0), row_with_index(u32::MAX)];
    assert_eq!(
        renumber_rows_for_insert(&mut rows, 1),
        Err(LayerRowIndexError::Overflow {
            global_layer_index: u32::MAX
        })
    );
    assert_eq!(rows[0].global_layer_index, 0);
    assert_eq!(rows[1].global_layer_index, u32::MAX);

    // An entity region_key at u32::MAX on a touched row fails the same way,
    // atomically — the row index and the entity key are both untouched.
    let mut entity_overflow = vec![row_with_index(0), row_with_entity(1, u32::MAX)];
    assert_eq!(
        renumber_rows_for_insert(&mut entity_overflow, 1),
        Err(LayerRowIndexError::Overflow {
            global_layer_index: u32::MAX
        })
    );
    assert_eq!(entity_overflow[1].global_layer_index, 1);
    assert_eq!(
        entity_overflow[1].ordered_entities[0]
            .region_key
            .global_layer_index,
        u32::MAX
    );

    // Dense fixture: every row from insert_pos moves up by one, entity keys
    // follow their rows, and the returned index is what the caller stamps on
    // the row it then inserts at insert_pos.
    let mut dense = vec![
        row_with_entity(0, 0),
        row_with_entity(1, 1),
        row_with_entity(2, 2),
    ];
    assert_eq!(renumber_rows_for_insert(&mut dense, 1), Ok(1));
    assert_eq!(
        dense
            .iter()
            .map(|row| row.global_layer_index)
            .collect::<Vec<_>>(),
        vec![0, 2, 3]
    );
    assert_eq!(
        dense
            .iter()
            .map(|row| row.ordered_entities[0].region_key.global_layer_index)
            .collect::<Vec<_>>(),
        vec![0, 2, 3]
    );
}
