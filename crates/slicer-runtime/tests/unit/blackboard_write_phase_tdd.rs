#![allow(missing_docs)]

//! Write-legality contract for the `Blackboard` prepass slots (packet 18,
//! AC-7 / AC-N4).
//!
//! One authority — `Blackboard::check_slot_write` — decides every prepass-slot
//! write: a second `commit_*` on a populated slot is a duplicate commit, a
//! `replace_*` refinement requires an already-committed base, and the whole
//! `replace_*` family is refused after the first per-layer (Tier 2) write in
//! every build profile. `commit_support_plan` is the one documented carve-out:
//! it merges same-schema commits and never moves the phase.

use std::sync::Arc;

use slicer_ir::{
    LayerCollectionIR, LayerPlanIR, MeshIR, RaftPlan, RegionMapIR, SeamPlanIR, SliceIR,
    SupportAnalysisIR, SupportGeometryIR, SupportPlanEntry, SupportPlanIR, SurfaceClassificationIR,
};
use slicer_runtime::{Blackboard, BlackboardError, BlackboardPrepassSlot};

/// Commit a fresh default fixture into `slot`, dispatching on the roster so the
/// legality table below stays total over `BlackboardPrepassSlot::ALL`.
fn commit_slot(board: &mut Blackboard, slot: BlackboardPrepassSlot) -> Result<(), BlackboardError> {
    match slot {
        BlackboardPrepassSlot::SurfaceClassification => {
            board.commit_surface_classification(Arc::new(SurfaceClassificationIR::default()))
        }
        BlackboardPrepassSlot::LayerPlan => {
            board.commit_layer_plan(Arc::new(LayerPlanIR::default()))
        }
        BlackboardPrepassSlot::SeamPlan => board.commit_seam_plan(Arc::new(SeamPlanIR::default())),
        BlackboardPrepassSlot::SupportPlan => {
            board.commit_support_plan(Arc::new(SupportPlanIR::default()))
        }
        BlackboardPrepassSlot::RegionMap => {
            board.commit_region_map(Arc::new(RegionMapIR::default()))
        }
        BlackboardPrepassSlot::SliceIR => board.commit_slice_ir(Arc::new(vec![SliceIR::default()])),
        BlackboardPrepassSlot::SupportGeometry => {
            board.commit_support_geometry(Arc::new(SupportGeometryIR::default()))
        }
        BlackboardPrepassSlot::SupportAnalysis => {
            board.commit_support_analysis(Arc::new(SupportAnalysisIR::default()))
        }
    }
}

/// A support-plan entry whose identity is exactly `(0, "cube", region_id, [])`,
/// so two entries with different `region_id` merge without colliding.
fn support_plan_entry(region_id: u64) -> SupportPlanEntry {
    // Every field is pinned so the merge assertions attribute identity to
    // (layer, object, region, variant_chain) only.
    // exhaustive: SupportPlanEntry has no Default; the full literal is the fixture.
    SupportPlanEntry {
        global_layer_index: 0,
        object_id: String::from("cube"),
        region_id,
        family_id: String::from("test-family"),
        demand_ids: Vec::new(),
        body_ids: Vec::new(),
        anchor_layer_index: 0,
        anchor_z: 0,
        roles: Vec::new(),
        skeleton: None,
        capabilities: Vec::new(),
        provenance: Vec::new(),
        decline_reason: None,
        variant_chain: Vec::new(),
    }
}

/// A current-schema support plan carrying `entries` and a raft plan with the
/// given layer count.
fn support_plan_with(entries: Vec<SupportPlanEntry>, raft_layers: u32) -> SupportPlanIR {
    SupportPlanIR {
        entries,
        raft_plan: Some(RaftPlan {
            raft_layers,
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// A blackboard with the three `replace_*`-targeted prepass slots committed,
/// plus the committed `SliceIR` Arc for pointer-equality assertions.
fn seeded_replace_targets_with_layers(layer_count: usize) -> (Blackboard, Arc<Vec<SliceIR>>) {
    let mut board = Blackboard::new(Arc::new(MeshIR::default()), layer_count);
    board
        .commit_surface_classification(Arc::new(SurfaceClassificationIR::default()))
        .expect("surface classification commits during PrePass");
    board
        .commit_layer_plan(Arc::new(LayerPlanIR::default()))
        .expect("layer plan commits during PrePass");
    let committed: Arc<Vec<SliceIR>> = Arc::new(vec![SliceIR::default()]);
    board
        .commit_slice_ir(Arc::clone(&committed))
        .expect("slice ir commits during PrePass");
    (board, committed)
}

fn seeded_replace_targets() -> (Blackboard, Arc<Vec<SliceIR>>) {
    seeded_replace_targets_with_layers(1)
}

/// Assert the whole `replace_*` family is refused with the typed Tier-2 error
/// and that the committed `SliceIR` Arc is undisturbed.
fn assert_replace_family_refused_after_tier2(
    board: &mut Blackboard,
    committed: &Arc<Vec<SliceIR>>,
) {
    let before = board
        .slice_ir()
        .expect("slice ir stays readable after the Tier-2 write")
        .clone();
    assert!(Arc::ptr_eq(&before, committed));
    assert_eq!(
        board.replace_slice_ir(Arc::new(vec![SliceIR::default()])),
        Err(BlackboardError::ReplaceAfterTier2Write {
            slot: BlackboardPrepassSlot::SliceIR
        })
    );
    assert_eq!(
        board.replace_layer_plan(Arc::new(LayerPlanIR::default())),
        Err(BlackboardError::ReplaceAfterTier2Write {
            slot: BlackboardPrepassSlot::LayerPlan
        })
    );
    assert_eq!(
        board.replace_surface_classification(Arc::new(SurfaceClassificationIR::default())),
        Err(BlackboardError::ReplaceAfterTier2Write {
            slot: BlackboardPrepassSlot::SurfaceClassification
        })
    );
    assert!(
        Arc::ptr_eq(board.slice_ir().expect("slice ir still committed"), &before),
        "a rejected replace must not disturb the previously committed Arc"
    );
}

#[test]
fn replace_family_is_rejected_after_the_first_tier2_write() {
    // (1) commit_layer_output (one layer slot) closes the replace_* family.
    let (mut board, committed) = seeded_replace_targets();
    board
        .commit_layer_output(0, LayerCollectionIR::default())
        .expect("first per-layer write succeeds");
    assert_replace_family_refused_after_tier2(&mut board, &committed);

    // (2) drain_layer_outputs closes the family on its own phase transition:
    // no earlier commit_layer_output precedes it, so the drain's
    // `self.phase = BlackboardWritePhase::Tier2` assignment is the only thing
    // that can put the board into Tier 2.
    let (mut board, committed) = seeded_replace_targets_with_layers(0);
    board
        .drain_layer_outputs()
        .expect("an empty layer-output set drains once");
    assert_replace_family_refused_after_tier2(&mut board, &committed);
}

#[test]
fn blackboard_write_legality_table_is_total_over_every_slot() {
    assert_eq!(
        BlackboardPrepassSlot::ALL.len(),
        8,
        "the roster names every prepass slot"
    );

    // (a) Every non-merging slot refuses a second commit, naming its own slot.
    for slot in BlackboardPrepassSlot::ALL {
        if slot == BlackboardPrepassSlot::SupportPlan {
            continue; // the documented carve-out, asserted in (b)
        }
        let mut board = Blackboard::new(Arc::new(MeshIR::default()), 0);
        commit_slot(&mut board, slot).expect("first commit succeeds");
        assert_eq!(
            commit_slot(&mut board, slot),
            Err(BlackboardError::DuplicatePrepassCommit { slot }),
            "second commit for {slot} must be refused with that exact slot"
        );
    }

    // (b) SupportPlan is the one carve-out: same-schema commits merge, and only
    // a schema_version mismatch is a duplicate commit.
    let mut board = Blackboard::new(Arc::new(MeshIR::default()), 0);
    board
        .commit_support_plan(Arc::new(support_plan_with(vec![support_plan_entry(0)], 2)))
        .expect("first support plan commit succeeds");
    board
        .commit_support_plan(Arc::new(support_plan_with(vec![support_plan_entry(1)], 4)))
        .expect("a same-schema support plan commit merges instead of duplicating");
    {
        let merged = board.support_plan().expect("merged plan is readable");
        assert_eq!(
            merged.entries.len(),
            2,
            "entries are the union of both commits"
        );
        assert_eq!(
            merged.raft_plan.as_ref().map(|raft| raft.raft_layers),
            Some(2),
            "a committed raft_plan survives the merge (raft_plan_min fold)"
        );
    }
    let mut mismatched = support_plan_with(vec![support_plan_entry(2)], 6);
    mismatched.schema_version.patch += 1;
    assert_eq!(
        board.commit_support_plan(Arc::new(mismatched)),
        Err(BlackboardError::DuplicatePrepassCommit {
            slot: BlackboardPrepassSlot::SupportPlan
        }),
        "only a schema_version mismatch is a duplicate support-plan commit"
    );

    // (c) The carve-out never moves the phase: after those support-plan commits
    // the replace_* family is still legal, pinning that a SupportPlan commit is
    // a PrePass-slot write and never a Tier-2 transition.
    board
        .commit_surface_classification(Arc::new(SurfaceClassificationIR::default()))
        .expect("surface classification commits after support-plan commits");
    board
        .commit_layer_plan(Arc::new(LayerPlanIR::default()))
        .expect("layer plan commits after support-plan commits");
    board
        .commit_slice_ir(Arc::new(vec![SliceIR::default()]))
        .expect("slice ir commits after support-plan commits");
    board
        .replace_surface_classification(Arc::new(SurfaceClassificationIR::default()))
        .expect("replace stays legal after support-plan commits");
    board
        .replace_layer_plan(Arc::new(LayerPlanIR::default()))
        .expect("replace stays legal after support-plan commits");
    board
        .replace_slice_ir(Arc::new(vec![SliceIR::default()]))
        .expect("replace stays legal after support-plan commits");

    // (d) A fresh blackboard refuses each replace_* before its base commit ran.
    let mut fresh = Blackboard::new(Arc::new(MeshIR::default()), 0);
    assert_eq!(
        fresh.replace_slice_ir(Arc::new(vec![SliceIR::default()])),
        Err(BlackboardError::MissingRequiredPrepass {
            slot: BlackboardPrepassSlot::SliceIR
        })
    );
    assert_eq!(
        fresh.replace_layer_plan(Arc::new(LayerPlanIR::default())),
        Err(BlackboardError::MissingRequiredPrepass {
            slot: BlackboardPrepassSlot::LayerPlan
        })
    );
    assert_eq!(
        fresh.replace_surface_classification(Arc::new(SurfaceClassificationIR::default())),
        Err(BlackboardError::MissingRequiredPrepass {
            slot: BlackboardPrepassSlot::SurfaceClassification
        })
    );

    // (e) A repeated replace_slice_ir during PrePass is legal and publishes a
    // new Arc each time.
    let mut board = Blackboard::new(Arc::new(MeshIR::default()), 0);
    board
        .commit_slice_ir(Arc::new(vec![SliceIR::default()]))
        .expect("base slice ir commits");
    let first = board
        .slice_ir()
        .expect("committed slice ir is readable")
        .clone();
    board
        .replace_slice_ir(Arc::new(vec![SliceIR::default(), SliceIR::default()]))
        .expect("first PrePass replace is legal");
    let second = board
        .slice_ir()
        .expect("replaced slice ir is readable")
        .clone();
    assert!(
        !Arc::ptr_eq(&first, &second),
        "each PrePass replace publishes a new Arc"
    );
    board
        .replace_slice_ir(Arc::new(vec![SliceIR::default()]))
        .expect("second PrePass replace is legal");
    let third = board
        .slice_ir()
        .expect("re-replaced slice ir is readable")
        .clone();
    assert!(
        !Arc::ptr_eq(&second, &third),
        "a repeated PrePass replace publishes a new Arc again"
    );
}
