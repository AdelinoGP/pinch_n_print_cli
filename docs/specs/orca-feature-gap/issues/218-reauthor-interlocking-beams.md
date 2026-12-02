# 218 — Re-author interlocking beams (packet 52)

Type: task
Status: open
Assignee: —
Blocked by: 159, 148
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`.
Map: ../map.md

## Question

Graduated by [160](./160-graduate-phase2-sota-packet-reauthoring-batches.md)
(Phase 2 batch P10, a dedicated ticket).

Re-author `orca-feature-gaps_52`:

- Build the single-consumer lattice in private `prepare_print` (seam 1,
  155 asset §A3), not as a new public IR.
- Drop the dead `LightningTreeIR` / `lightning_tree_ir` citations.
- Rename `mmu_segmented_region_interlocking_beam` to canonical
  `interlocking_beam` / `interlocking_depth`.
- Re-check the ordering against the current built-in order and against 148's
  ruling, including the polygons-only `SlicePostProcess` merge.
- The ADR and DEV IDs it reserved are taken; re-derive them.

Drift: [158 asset](./158-asset-packet-drift-triage.md), row 52.

## Answer
