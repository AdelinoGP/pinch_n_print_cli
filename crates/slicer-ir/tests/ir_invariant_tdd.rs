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
//!   - AC-17: the same shift rejects an insert-boundary shared pair atomically
//!     while preserving intentional sharing away from that boundary.
//!   - AC-6 (slicer-ir half): `SliceIR::{find_region, find_region_mut}` and
//!     `SlicedRegion::{source_key, matches_source_key}` own the full-source
//!     (object_id, region_id, ordered variant_chain) region identity.
//!   - AC-N5: lookup never decodes a namespace id — a minted modifier or
//!     paint-variant id matches only itself, never its recovered base.
//!   - AC-N3: a malformed skeleton still decodes through JSON (both field
//!     lengths preserved) and then fails `validate()` — no panic, no schema
//!     version move.

use slicer_ir::region_id::{paint_variant_base_region_id, paint_variant_region_id};
use slicer_ir::{
    modifier_base_region_id, modifier_sub_region_id, renumber_rows_for_insert, EntitySpeedProfile,
    ExPolygon, ExtrusionPath3D, ExtrusionRole, LayerCollectionIR, LayerRowIndexError, PaintValue,
    ParallelVecLengthMismatch, Point2, Point3, Polygon, PrintEntity, RegionKey, SliceIR,
    SlicedRegion, SupportPlanSkeleton, SupportSourceKey,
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

// ── AC-N3 (packet 11): a malformed skeleton on the wire still decodes and
// then fails the rule — no panic. Added at step-14 closure: no step 1–13's
// Verify/Done-when line was assigned this pin (implementation-plan gap), and
// the packet's Verification section requires its targeted command to pass
// with a non-zero count. It pins behavior Steps 1–2 already implemented, so
// it passes on first run rather than failing first. ──

#[test]
fn mismatched_skeleton_round_trips_through_json_and_fails_validate() {
    // A struct-literal skeleton whose parallel lists disagree — the shape a
    // malformed wire document carries.
    let literal = SupportPlanSkeleton {
        points: vec![point(0.1), point(0.2)],
        wall_counts: vec![1],
    };

    // The wire stays compatible: serialization and deserialization both
    // succeed and preserve both field lengths exactly — no schema version
    // moves and no decode-time rejection.
    let json = serde_json::to_string(&literal).expect("serialization succeeds");
    let decoded: SupportPlanSkeleton = serde_json::from_str(&json)
        .expect("deserialization succeeds — no panic, no decode-time rejection");
    assert_eq!(decoded.points.len(), 2, "points length preserved");
    assert_eq!(decoded.wall_counts.len(), 1, "wall_counts length preserved");

    // The paired-vector rule is enforced by the checked reader, not at decode
    // time: the decoded skeleton fails validate() with the wall-count side in
    // `left` and the point side in `right`.
    assert_eq!(
        decoded.validate(),
        Err(ParallelVecLengthMismatch { left: 1, right: 2 })
    );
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

#[test]
fn shared_pair_insert_collision_is_rejected_before_mutation() {
    let mut rows = vec![
        row_with_entity(0, 0),
        row_with_entity(1, 1),
        row_with_entity(1, 1),
    ];
    let before = rows.clone();

    assert_eq!(
        renumber_rows_for_insert(&mut rows, 2),
        Err(LayerRowIndexError::SharedPairCollision {
            global_layer_index: 1,
        })
    );
    assert_eq!(rows, before, "rejection must be atomic");

    // The same intentional pair is valid away from the insert boundary: the
    // shift preserves ADR-0059 sharing instead of rejecting every repeated index.
    let mut anchored = vec![
        row_with_entity(0, 0),
        row_with_entity(1, 1),
        row_with_entity(2, 2),
        row_with_entity(2, 2),
    ];
    assert_eq!(renumber_rows_for_insert(&mut anchored, 2), Ok(2));
    assert_eq!(
        anchored
            .iter()
            .map(|row| row.global_layer_index)
            .collect::<Vec<_>>(),
        vec![0, 1, 3, 3]
    );
}

// ── AC-6(i) / AC-N5 (packet 11, step 4): full-source region lookup ──

fn square(x: i64, y: i64, size: i64) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2 { x, y },
                Point2 { x: x + size, y },
                Point2 {
                    x: x + size,
                    y: y + size,
                },
                Point2 { x, y: y + size },
            ],
        },
        holes: Vec::new(),
    }
}

fn chain(value: &str) -> Vec<(String, PaintValue)> {
    vec![("seam".to_string(), PaintValue::Custom(value.to_string()))]
}

fn source_key(
    object_id: &str,
    region_id: u64,
    variant_chain: Vec<(String, PaintValue)>,
) -> SupportSourceKey {
    SupportSourceKey {
        object_id: object_id.to_string(),
        region_id,
        variant_chain,
    }
}

fn region(
    object_id: &str,
    region_id: u64,
    variant_chain: Vec<(String, PaintValue)>,
    polygons: Vec<ExPolygon>,
) -> SlicedRegion {
    SlicedRegion {
        object_id: object_id.to_string(),
        region_id,
        variant_chain,
        polygons,
        ..Default::default()
    }
}

#[test]
fn find_region_mut_matches_the_full_source_identity() {
    // Two regions share (object_id, region_id) and differ only by chain.
    let polygons_a = vec![square(0, 0, 10)];
    let polygons_b = vec![square(100, 100, 10)];
    let mut slice = SliceIR {
        regions: vec![
            region("object-a", 7, chain("a"), polygons_a.clone()),
            region("object-a", 7, chain("b"), polygons_b.clone()),
        ],
        ..Default::default()
    };
    let key_a = source_key("object-a", 7, chain("a"));
    let key_b = source_key("object-a", 7, chain("b"));

    // Each key mutates the chain-matching region only.
    slice
        .find_region_mut(&key_a)
        .expect("chain-a key matches region a")
        .is_bridge = true;
    slice
        .find_region_mut(&key_b)
        .expect("chain-b key matches region b")
        .top_shell_index = Some(2);

    // Reads through find_region see each region's own state, and
    // clone_region_polys-equivalent reads return each region's own polygons.
    let region_a = slice.find_region(&key_a).expect("region a readable");
    let region_b = slice.find_region(&key_b).expect("region b readable");
    assert!(region_a.is_bridge);
    assert_eq!(region_a.top_shell_index, None);
    assert!(!region_b.is_bridge);
    assert_eq!(region_b.top_shell_index, Some(2));
    assert_eq!(region_a.polygons, polygons_a);
    assert_eq!(region_b.polygons, polygons_b);

    // source_key round-trips the full identity.
    assert_eq!(region_a.source_key(), key_a);
    assert_eq!(region_b.source_key(), key_b);

    // An empty chain is an exact identity, never a wildcard: the chain-less
    // key matches neither chain-differing region.
    let empty_key = source_key("object-a", 7, Vec::new());
    assert!(slice.find_region(&empty_key).is_none());
    assert!(slice.find_region_mut(&empty_key).is_none());
}

#[test]
fn find_region_mut_never_decodes_a_namespace_id() {
    // Modifier namespace: the minted sub-region id matches only itself; the
    // recovered base id must not decode to it.
    let footprint = vec![square(0, 0, 10)];
    let sub_id = modifier_sub_region_id(7, "object-a", &footprint);
    let base_id = modifier_base_region_id(sub_id).expect("minted id is in the modifier namespace");
    assert_ne!(sub_id, base_id);
    let mut slice = SliceIR {
        regions: vec![region("object-a", sub_id, Vec::new(), footprint)],
        ..Default::default()
    };
    assert!(slice
        .find_region_mut(&source_key("object-a", sub_id, Vec::new()))
        .is_some());
    assert!(slice
        .find_region_mut(&source_key("object-a", base_id, Vec::new()))
        .is_none());

    // Paint-variant namespace: the same rule for the strided painted id — the
    // exact id matches, its recovered base does not.
    let mint_chain = chain("a");
    let painted_id = paint_variant_region_id(7, &mint_chain);
    let paint_base = paint_variant_base_region_id(painted_id).expect("painted id is unmarked");
    assert_ne!(painted_id, paint_base);
    let mut painted_slice = SliceIR {
        regions: vec![region(
            "object-a",
            painted_id,
            mint_chain.clone(),
            vec![square(0, 0, 10)],
        )],
        ..Default::default()
    };
    assert!(painted_slice
        .find_region_mut(&source_key("object-a", painted_id, mint_chain.clone()))
        .is_some());
    assert!(painted_slice
        .find_region_mut(&source_key("object-a", paint_base, mint_chain.clone()))
        .is_none());
}
