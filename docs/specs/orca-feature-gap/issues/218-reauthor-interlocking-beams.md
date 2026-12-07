# 218 — Re-author interlocking beams (packet 52)

Type: task
Status: open
Assignee: —
Blocked by: 225 (resolved 2026-12-06: packet `orca-feature-gaps_60_prepass-slice-postprocess-seams` authored — awaits `/swarm` implementation) (ADR-0077 platform seams: `PrePass::SlicePostProcess` whole-print seam and sibling fill-bucket re-clip commit — 148 and 159 resolved)
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`.
Map: ../map.md

## Question

Graduated by [160](./160-graduate-phase2-sota-packet-reauthoring-batches.md)
(Phase 2 batch P10, a dedicated ticket); seam updated by [148 — Rule the home of the slice-mutating passes](./148-rule-slice-mutating-pass-home.md) ([ADR-0077](../../../adr/0077-prepass-slice-postprocess-seams-and-multi-mutator-ordering.md)).

Re-author `orca-feature-gaps_52`:

- Implement `com.core.interlocking-beams` as a **single whole-print core WASM module on `PrePass::SlicePostProcess`** (`slicer:prepass-slice-postprocess@1.0.0`, [ADR-0077](../../../adr/0077-prepass-slice-postprocess-seams-and-multi-mutator-ordering.md)) — running as the last step of PrePass after `PrePass::PaintSegmentation`, `Support*`, and `SeamPlanning`. Neither a new public `InterlockingLatticeIR` nor a `LayerPreparation::prepare_print` opaque-byte split is needed because the stage is already whole-print.
- Drop the dead `LightningTreeIR` / `lightning_tree_ir` citations and the retired Tier-2 `Layer::SlicePostProcess` citations.
- Rename `mmu_segmented_region_interlocking_beam` to canonical
  `interlocking_beam` / `interlocking_depth`.
- Rely on ADR-0077's `PrePass::SlicePostProcess` host commit rule (re-clipping object-level `top_solid_fill`, `bottom_solid_fill`, `bridge_areas`, and `internal_solid_fill` onto updated sibling regions and syncing `infill_areas = polygons`), and test `interlocking_boundary_avoidance = 0` to prove solid/bridge fill is preserved across transferred beam teeth.
- Re-derive ADR (none expected beyond ADR-0077 unless a new deviation arises) and DEV IDs from disk at authoring time.

Drift: [158 asset](./158-asset-packet-drift-triage.md), row 52.

## Answer
