# 263 — finalization output boundary splits multi-path order-lock blocks

Type: bug
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Filed by [212](./212-reauthor-infill-holders.md) under Authoring Rule 9 while packets `orca-feature-gaps_14_top-bottom-surface-keys` and `orca-feature-gaps_21_top-fill-order-and-calibration-order` were being re-authored (2026-12-10).

`FinalizationOutputBuilder::apply_to` (`crates/slicer-sdk/src/traits.rs`) remaps order-lock tags one entity at a time, so a multi-path locked block emitted at the finalization boundary still receives one global tag per path and breaks apart in `path-optimization-default`'s `coalesce_locked_candidates`. Packet 21 fixes the same defect in `remap_order_locks_to_global` (`crates/slicer-sdk/src/order_lock.rs`) for the infill vectors only. Make the finalization boundary remap per local tag (per layer), add a test that a two-path finalization block survives as one candidate, and check ADR-0062 conformance.

## Answer
