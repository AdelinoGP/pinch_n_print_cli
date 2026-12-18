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

use slicer_ir::{EntitySpeedProfile, ParallelVecLengthMismatch, Point3, SupportPlanSkeleton};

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
