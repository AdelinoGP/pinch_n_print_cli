# 222 — Direct: `flush_into_*` canonical parity fix and first-layer tool ordering (packets 40, 41)

Type: task
Status: open
Assignee: —
Blocked by: 159
Map: ../map.md

## Question

Graduated by [160](./160-graduate-phase2-sota-packet-reauthoring-batches.md)
(direct batch D3). **Direct implementation, no packet**, under Rules 1–9
with a Rule 8 live differential.

- **40 (X7).** The `flush_into_*` keys are live but diverge from canonical:
  - the `flush_into_support` default should be `true`;
  - the infill gate should admit only `erInternalInfill`
    (`WipingExtrusions::is_overriddable`);
  - the objects gate is too wide;
  - `max_purge_depth` is not reduced by the absorbed volume;
  - remove the `.unwrap_or` fallbacks.
  Re-test through `run_finalization`, not the legacy `process()`.
- **41.** Port canonical `apply_first_layer_order` (`ToolOrdering.cpp`) for
  both `apply_cross_layer_tool_rotation` call sites, the whole-print one and
  packet 58's per-instance one. The `int-list` exists host-side.

Delete the dissolved draft directories 40/41 in the landing commit.
Drift: [158 asset](./158-asset-packet-drift-triage.md), rows 40 and 41.

**Late-merge delta ([159](./159-gate-merge-closed-perf-and-proptest-into-branch.md)):** `flush_into_*` came from upstream belt work (`a501b234`); the parity fix must keep the belt purge prism (`64ce24c2`) working. IMEX tool layout (`a72bf524`) bears on first-layer tool ordering.

- **Folded from [165](./165-audit-post-snapshot-upstream-additions.md) (2026-12-04):** add `toolchange_ordering` (`Default`/`Cyclic`).

## Answer
