# 213 — Re-author support base/interface/contacts and tree-support brim (packets 53, 15, 16, 17, tree brim pair)

Type: task
Status: open
Assignee: —
Blocked by: 159 (resolved 2026-12-02) — **unblocked; on the frontier (pushed 2026-12-07)**
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`.
Map: ../map.md

## Question

Graduated by [160](./160-graduate-phase2-sota-packet-reauthoring-batches.md)
(Phase 2 batch P5).

- **Re-author draft packet `orca-feature-gaps_53_support-base-pattern-holder`
  holder-only** ([ADR-0076](../../../adr/0076-pattern-selection-is-holder-only-via-extension-keys.md)).
  Select through a support-base holder extension key, not value-keyed
  `traditional-base-pattern:<value>` claims. **Undeclare
  `support_base_pattern`** (153's "stays declared" clause is superseded).
  Keep its other findings:
  - multi-writer `Layer::Support` (accumulating `OrderedEventCollection`s);
  - the ADR-0059 Ruling 5 need;
  - the shared scan-fill kernel.
  - **2026-12-07 delta (packet 61 rewrite, [170](./170-author-packet-honeycomb-support-body-holder.md)):**
    draft packet `orca-feature-gaps_61_honeycomb-support-body-holder` now defines
    the ADR-0076 `claim:support-base-fill` / `support_base_fill_holder` seam,
    undeclares `support_base_pattern`, extracts `slicer_core::support_fill` +
    `traditional-support-body`, accumulates `AnchoredEvents`, and adds ADR-0059
    Ruling 5. When authoring 213, coordinate with packet 61: if packet 61 lands
    first, packet 53 shrinks to `traditional-support-body-grid` (or folds onto
    the same seam) and retires draft packet 53's obsolete selector design.
- **`_16`.** Interface fill holders on the same seam, holder-only.
- **`_15`.** Contact-loop generator. The spacing default 0.4→0.5 is X8,
  handled in ticket 221.
  - The bottom `-1` mirror is host-side (`BOTTOM_AUTO_BASES`).
  - Coordinate with `support-generation-remediation_07_organic-tree-engine`,
    which also declares `support_interface_spacing` on the tree planner.
- **`_17`.** The five host-declared support keys that have no readers.
  `enforce_support_layers` is X9, handled in ticket 221.
- **Tree-support brim pair.** `tree_support_auto_brim` and
  `tree_support_brim_width` (classic `TreeSupport::draw_circles`). The six
  organic keys are **not** here: they belong to
  `support-generation-remediation_07_organic-tree-engine`.
- **Draft packet `orca-feature-gaps_44_organic-tree-support-keys` was
  deleted** on 2026-12-02 under 160's ruling (`git rm`). Its brim design can be
  recovered from git history if useful.

Drift: [158 asset](./158-asset-packet-drift-triage.md), rows 15–17 and 44.

**Late-merge delta ([159](./159-gate-merge-closed-perf-and-proptest-into-branch.md)):** `prepass-support-geometry` is at 2.1.0 with `print-plane-occupancy` (t148). Both support planners declare the belt keys, and the belt support floor is in the modules (`cbb7cf58`).

## Answer
