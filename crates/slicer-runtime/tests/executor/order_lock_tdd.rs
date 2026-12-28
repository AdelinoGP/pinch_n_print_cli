//! Host order-lock enforcement coverage.

#![allow(missing_docs)]

use slicer_ir::{
    ExtrusionPath3D, ExtrusionRole, InfillIR, InfillRegion, LayerStageCommit, Point3WithWidth,
    CURRENT_INFILL_IR_SCHEMA_VERSION,
};
use slicer_runtime::{apply_for_test, LayerArena, StageApplyContext};
use slicer_sdk::test_support::fixtures::extrusion_path3d_base;

fn path(lock: Option<u64>) -> ExtrusionPath3D {
    ExtrusionPath3D {
        points: vec![
            Point3WithWidth {
                x: 0.0,
                y: 0.0,
                ..Default::default()
            },
            Point3WithWidth {
                x: 1.0,
                y: 0.0,
                ..Default::default()
            },
        ],
        order_lock: lock,
        ..extrusion_path3d_base(ExtrusionRole::SparseInfill)
    }
}

fn infill(paths: Vec<ExtrusionPath3D>) -> InfillIR {
    InfillIR {
        // Current-behavior output fixture: sources the owning InfillIR constant (V1).
        schema_version: CURRENT_INFILL_IR_SCHEMA_VERSION,
        global_layer_index: 4,
        regions: vec![InfillRegion {
            sparse_infill: paths,
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn context(stage_id: &'static str) -> StageApplyContext<'static> {
    // exhaustive: order-lock commit fixtures explicitly pin all apply context metadata.
    StageApplyContext {
        stage_id,
        module_id: "com.test.order-lock",
        layer_index: 4,
        seam_plan: None,
        config_view: None,
        committed_slices: None,
    }
}

#[test]
fn order_lock_infill_postprocess_preserves_block() {
    let mut arena = LayerArena::new();
    let mut prior = infill(vec![path(Some(7)), path(Some(7)), path(None)]);
    prior.regions[0].sparse_infill[1].points[1].x = 2.0;
    apply_for_test(
        &mut arena,
        LayerStageCommit::Infill(prior),
        &context("Layer::Infill"),
    )
    .expect("prior infill commit must succeed");
    let committed_prior = arena.infill().expect("prior infill must be staged").clone();

    let mut dropped = committed_prior.clone();
    dropped.regions[0].sparse_infill.remove(1);
    let mut reversed = committed_prior.clone();
    reversed.regions[0].sparse_infill.swap(0, 1);
    let mut altered = committed_prior.clone();
    altered.regions[0].sparse_infill[0].points[0].width += 1.0;

    for bad in [dropped, reversed, altered] {
        assert!(matches!(
            apply_for_test(
                &mut arena,
                LayerStageCommit::InfillPostProcess(bad),
                &context("Layer::InfillPostProcess"),
            ),
            Err(slicer_ir::LayerStageError::OrderLockViolation { .. })
        ));
        assert_eq!(arena.infill(), Some(&committed_prior));
    }

    apply_for_test(
        &mut arena,
        LayerStageCommit::InfillPostProcess(committed_prior.clone()),
        &context("Layer::InfillPostProcess"),
    )
    .expect("unchanged locked block must be accepted");
    let paths = &arena
        .infill()
        .expect("compliant infill must be staged")
        .regions[0]
        .sparse_infill;
    // ADR-0062: one local tag (7) maps to one global tag (G0) across the
    // whole run, not a fresh global per path.
    assert_eq!(paths[0].order_lock, Some(1 << 63));
    assert_eq!(paths[1].order_lock, Some(1 << 63));
    assert_eq!(paths[2].order_lock, None);
}

#[test]
fn order_lock_all_none_neutrality() {
    let input = infill(vec![path(None), path(None), path(None)]);
    let mut arena = LayerArena::new();
    apply_for_test(
        &mut arena,
        LayerStageCommit::Infill(input.clone()),
        &context("Layer::Infill"),
    )
    .expect("unlocked infill commit must succeed");
    assert_eq!(arena.infill(), Some(&input));

    let replacement = infill(vec![path(None), path(None), path(None)]);
    apply_for_test(
        &mut arena,
        LayerStageCommit::InfillPostProcess(replacement.clone()),
        &context("Layer::InfillPostProcess"),
    )
    .expect("unlocked post-process commit must succeed");
    assert_eq!(arena.infill(), Some(&replacement));
}

#[test]
fn order_lock_remap_wired_at_output_boundary() {
    // [1, 1, 2]: the tag-1 run maps to G0 and advances next to 1; the tag-2
    // run maps to G1 and advances next to 2. (Per-path mapping would have
    // produced G0, G1, G2.)
    let local = infill(vec![path(Some(1)), path(Some(1)), path(Some(2))]);
    let mut arena = LayerArena::new();
    apply_for_test(
        &mut arena,
        LayerStageCommit::Infill(local),
        &context("Layer::Infill"),
    )
    .expect("infill output commit must remap local tags");
    let paths = &arena.infill().expect("infill must be staged").regions[0].sparse_infill;
    assert_eq!(paths[0].order_lock, Some(1 << 63));
    assert_eq!(paths[1].order_lock, Some(1 << 63));
    assert_eq!(paths[2].order_lock, Some((1 << 63) | 1));

    // Prior commit: [1, 1, 2] -> [G0, G0, G1], next = 2. Replacement of
    // [1, 1, 2] maps the tag-1 run to G2 and the tag-2 run to G3.
    let mut post_arena = LayerArena::new();
    apply_for_test(
        &mut post_arena,
        LayerStageCommit::Infill(infill(vec![path(Some(1)), path(Some(1)), path(Some(2))])),
        &context("Layer::Infill"),
    )
    .expect("post-process prior commit must succeed");
    apply_for_test(
        &mut post_arena,
        LayerStageCommit::InfillPostProcess(infill(vec![
            path(Some(1)),
            path(Some(1)),
            path(Some(2)),
        ])),
        &context("Layer::InfillPostProcess"),
    )
    .expect("post-process output commit must remap local tags");
    let paths = &post_arena
        .infill()
        .expect("post-process infill must be staged")
        .regions[0]
        .sparse_infill;
    assert_eq!(paths[0].order_lock, Some((1 << 63) | 2));
    assert_eq!(paths[1].order_lock, Some((1 << 63) | 2));
    assert_eq!(paths[2].order_lock, Some((1 << 63) | 3));
}

const G: u64 = 1 << 63;

fn path_span(lock: Option<u64>, x0: f32, x1: f32) -> ExtrusionPath3D {
    let mut p = path(lock);
    p.points[0].x = x0;
    p.points[1].x = x1;
    p
}

#[derive(Clone, Copy)]
enum Vector {
    Solid,
    Ironing,
    InternalBridge,
}

fn infill_region(region: InfillRegion) -> InfillIR {
    InfillIR {
        schema_version: CURRENT_INFILL_IR_SCHEMA_VERSION,
        global_layer_index: 4,
        regions: vec![region],
        ..Default::default()
    }
}

fn vector_paths<'a>(region: &'a InfillRegion, vector: Vector) -> &'a [ExtrusionPath3D] {
    match vector {
        Vector::Solid => &region.solid_infill,
        Vector::Ironing => &region.ironing,
        Vector::InternalBridge => &region.internal_bridge_infill,
    }
}

fn region_vector_mut(region: &mut InfillRegion, vector: Vector) -> &mut Vec<ExtrusionPath3D> {
    match vector {
        Vector::Solid => &mut region.solid_infill,
        Vector::Ironing => &mut region.ironing,
        Vector::InternalBridge => &mut region.internal_bridge_infill,
    }
}

#[test]
fn order_lock_host_remaps_all_four_vectors_in_walk_order() {
    let region = InfillRegion {
        sparse_infill: vec![path(Some(1))],
        solid_infill: vec![path(Some(3)), path(Some(3)), path(None), path(Some(4))],
        ironing: vec![path(Some(5))],
        internal_bridge_infill: vec![path(Some(6)), path(Some(6))],
        ..Default::default()
    };
    let mut arena = LayerArena::new();
    apply_for_test(
        &mut arena,
        LayerStageCommit::Infill(infill_region(region)),
        &context("Layer::Infill"),
    )
    .expect("infill commit must remap every vector");

    // Hand-derived walk: sparse tag 1 -> G0; solid tag 3 -> G1 (two paths),
    // tag 4 -> G2; ironing tag 5 -> G3; internal bridge tag 6 -> G4 (two
    // paths). Each vector starts its own local->global map.
    let committed = arena.infill().expect("infill must be staged").clone();
    let r = &committed.regions[0];
    assert_eq!(
        r.sparse_infill
            .iter()
            .map(|p| p.order_lock)
            .collect::<Vec<_>>(),
        vec![Some(G)]
    );
    assert_eq!(
        r.solid_infill
            .iter()
            .map(|p| p.order_lock)
            .collect::<Vec<_>>(),
        vec![Some(G | 1), Some(G | 1), None, Some(G | 2)]
    );
    assert_eq!(
        r.ironing.iter().map(|p| p.order_lock).collect::<Vec<_>>(),
        vec![Some(G | 3)]
    );
    assert_eq!(
        r.internal_bridge_infill
            .iter()
            .map(|p| p.order_lock)
            .collect::<Vec<_>>(),
        vec![Some(G | 4), Some(G | 4)]
    );

    // Second commit to the same arena: `next_global_infill_tag` saw G4 in
    // internal_bridge_infill, so the solid [1, 1] block maps to G5, G5.
    let second = InfillRegion {
        solid_infill: vec![path(Some(1)), path(Some(1))],
        ..Default::default()
    };
    apply_for_test(
        &mut arena,
        LayerStageCommit::Infill(infill_region(second)),
        &context("Layer::Infill"),
    )
    .expect("second infill commit must continue global numbering");
    let r = &arena.infill().expect("infill must be staged").regions[0];
    let solid: Vec<Option<u64>> = r.solid_infill.iter().map(|p| p.order_lock).collect();
    assert_eq!(solid.last().copied(), Some(Some(G | 5)));
    assert_eq!(solid.get(solid.len() - 2).copied(), Some(Some(G | 5)));
}

#[test]
fn order_lock_collision_control_same_local_tag_two_commits() {
    // Two commits, each tagging local 1 on a solid_infill block of the same
    // region, must leave two distinct global tags (before this packet both
    // stayed local 1 and collided).
    let first = InfillRegion {
        solid_infill: vec![path(Some(1)), path(Some(1))],
        ..Default::default()
    };
    let second = InfillRegion {
        solid_infill: vec![path(Some(1)), path(Some(1))],
        ..Default::default()
    };
    let mut arena = LayerArena::new();
    apply_for_test(
        &mut arena,
        LayerStageCommit::Infill(infill_region(first)),
        &context("Layer::Infill"),
    )
    .expect("first commit");
    apply_for_test(
        &mut arena,
        LayerStageCommit::Infill(infill_region(second)),
        &context("Layer::Infill"),
    )
    .expect("second commit");
    let solid = &arena.infill().expect("infill staged").regions[0].solid_infill;
    assert_eq!(
        solid.iter().map(|p| p.order_lock).collect::<Vec<_>>(),
        vec![Some(G), Some(G), Some(G | 1), Some(G | 1)]
    );
}

fn setup_vector_arena(vector: Vector) -> (LayerArena, InfillIR) {
    let mut region = InfillRegion::default();
    region_vector_mut(&mut region, vector).extend([
        path_span(Some(1), 0.0, 1.0),
        path_span(Some(1), 1.0, 2.0),
        path_span(None, 5.0, 6.0),
    ]);
    let mut arena = LayerArena::new();
    apply_for_test(
        &mut arena,
        LayerStageCommit::Infill(infill_region(region)),
        &context("Layer::Infill"),
    )
    .expect("prior infill commit must succeed");
    let committed = arena.infill().expect("prior infill staged").clone();
    (arena, committed)
}

#[test]
fn order_lock_infill_postprocess_validates_every_vector() {
    for vector in [Vector::Solid, Vector::Ironing, Vector::InternalBridge] {
        let expected: Vec<Option<u64>> = vec![Some(G), Some(G), None];

        let (_arena, committed) = setup_vector_arena(vector);
        assert_eq!(
            vector_paths(&committed.regions[0], vector)
                .iter()
                .map(|p| p.order_lock)
                .collect::<Vec<_>>(),
            expected
        );

        // Rejections: drop the block, reverse its two paths, alter a point
        // width, or split the two paths' tags.
        let mut dropped = committed.clone();
        {
            let v = region_vector_mut(&mut dropped.regions[0], vector);
            v.remove(1);
            v.remove(0);
        }
        let mut swapped = committed.clone();
        {
            let v = region_vector_mut(&mut swapped.regions[0], vector);
            v.swap(0, 1);
        }
        let mut width_changed = committed.clone();
        region_vector_mut(&mut width_changed.regions[0], vector)[0].points[0].width += 0.1;
        let mut split_tags = committed.clone();
        region_vector_mut(&mut split_tags.regions[0], vector)[1].order_lock = Some(G | 1);

        for bad in [dropped, swapped, width_changed, split_tags] {
            let (mut probe, _) = setup_vector_arena(vector);
            let error = apply_for_test(
                &mut probe,
                LayerStageCommit::InfillPostProcess(bad),
                &context("Layer::InfillPostProcess"),
            )
            .expect_err("illegal locked-block mutation must be rejected");
            assert!(
                matches!(error, slicer_ir::LayerStageError::OrderLockViolation { .. }),
                "expected OrderLockViolation, got {error:?}"
            );
            assert_eq!(probe.infill(), Some(&committed));
        }

        // Positive 1: the whole block moves past the neighbour as a unit; it
        // is accepted, remapped, and lands at its new position.
        let mut moved = committed.clone();
        {
            let v = region_vector_mut(&mut moved.regions[0], vector);
            let block: Vec<ExtrusionPath3D> = v.drain(0..2).collect();
            v.extend(block);
        }
        let (mut probe, _) = setup_vector_arena(vector);
        apply_for_test(
            &mut probe,
            LayerStageCommit::InfillPostProcess(moved),
            &context("Layer::InfillPostProcess"),
        )
        .expect("whole-block move is legal under ADR-0062");
        let after = probe.infill().expect("infill staged");
        let v = vector_paths(&after.regions[0], vector);
        let max_x: Vec<f32> = v.iter().map(|p| p.points[0].x).collect();
        assert_eq!(max_x, vec![5.0, 0.0, 1.0]);
        assert_eq!(
            v.iter().map(|p| p.order_lock).collect::<Vec<_>>(),
            vec![None, Some(G), Some(G)]
        );

        // Positive 2: block left in place with the original global tag.
        let (mut probe, _) = setup_vector_arena(vector);
        apply_for_test(
            &mut probe,
            LayerStageCommit::InfillPostProcess(committed.clone()),
            &context("Layer::InfillPostProcess"),
        )
        .expect("unchanged global-tagged block accepted");
        let after = probe.infill().expect("infill staged");
        assert_eq!(
            vector_paths(&after.regions[0], vector)
                .iter()
                .map(|p| p.order_lock)
                .collect::<Vec<_>>(),
            expected
        );

        // Positive 3: block left in place retagged with one fresh local tag,
        // which remaps to one fresh global (G1).
        let mut relocked = committed.clone();
        for p in region_vector_mut(&mut relocked.regions[0], vector)[0..2].iter_mut() {
            p.order_lock = Some(1);
        }
        let (mut probe, _) = setup_vector_arena(vector);
        apply_for_test(
            &mut probe,
            LayerStageCommit::InfillPostProcess(relocked),
            &context("Layer::InfillPostProcess"),
        )
        .expect("fresh local-tagged block accepted");
        let after = probe.infill().expect("infill staged");
        assert_eq!(
            vector_paths(&after.regions[0], vector)
                .iter()
                .map(|p| p.order_lock)
                .collect::<Vec<_>>(),
            vec![Some(G | 1), Some(G | 1), None]
        );
    }
}

#[test]
fn order_lock_contract_errors_on_new_vectors() {
    let solid_region = InfillRegion {
        solid_infill: vec![path(Some(0))],
        ..Default::default()
    };
    let mut arena = LayerArena::new();
    let error = apply_for_test(
        &mut arena,
        LayerStageCommit::Infill(infill_region(solid_region)),
        &context("Layer::Infill"),
    )
    .expect_err("tag 0 in solid_infill must fail");
    match error {
        slicer_ir::LayerStageError::OrderLockViolation { message } => {
            assert!(message.contains("order-lock tag 0 is invalid"), "{message}");
        }
        other => panic!("expected OrderLockViolation, got {other:?}"),
    }
    assert_eq!(arena.infill(), None, "arena must be unchanged after error");

    let ironing_region = InfillRegion {
        ironing: vec![path(Some(2)), path(None), path(Some(2))],
        ..Default::default()
    };
    let error = apply_for_test(
        &mut arena,
        LayerStageCommit::Infill(infill_region(ironing_region)),
        &context("Layer::Infill"),
    )
    .expect_err("non-contiguous ironing tags must fail");
    match error {
        slicer_ir::LayerStageError::OrderLockViolation { message } => {
            assert!(message.contains("not contiguous"), "{message}");
            assert!(message.contains('2'), "{message}");
        }
        other => panic!("expected OrderLockViolation, got {other:?}"),
    }
    assert_eq!(arena.infill(), None, "arena must be unchanged after error");
}
