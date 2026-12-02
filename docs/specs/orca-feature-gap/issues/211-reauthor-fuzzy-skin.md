# 211 — Re-author fuzzy skin on a shared contour/hole carrier (packets 09, 10)

Type: task
Status: open
Assignee: —
Blocked by: 159, 187 (same module; coordinate)
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`.
Map: ../map.md

## Question

Graduated by [160](./160-graduate-phase2-sota-packet-reauthoring-batches.md)
(Phase 2 batch P3).

- **`_09`.** Resolve BLOCK-1, the contour/hole marker on `LoopType` and WIT
  `wall-loop-type`, by co-designing **one** IR carrier with packet
  `orca-feature-gaps_55_steep-overhang-wall-reversal`, which computes
  contour/hole independently (`is_contour_line`, `build_ring_wall`).
- Keep the `apply_to_all || feature_flags.fuzzy_skin` gate semantics of
  ADR-0071, or specify what replaces them. Painted fuzzy skin after
  `apply_to_all` is removed must be specified.
- **`_10`.** Selection is **holder-only** ([ADR-0076](../../../adr/0076-pattern-selection-is-holder-only-via-extension-keys.md)).
  `fuzzy_skin_noise_type` is never declared. Use a holder extension key and
  the typed selector precedent (`IngestionOutcome::selector_values`). Split
  it: claim + core crate + one generator first, then the rest.

Drift: [158 asset](./158-asset-packet-drift-triage.md), rows 09–10.

**Late-merge delta ([159](./159-gate-merge-closed-perf-and-proptest-into-branch.md)):** `ir-types.wit` now exposes `overhang-band-width-mm()` (t142); reuse it rather than re-deriving overhang width.

## Answer
