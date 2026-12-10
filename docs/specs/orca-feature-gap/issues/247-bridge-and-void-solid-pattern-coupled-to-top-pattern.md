# 247 — Bridge and void-extension solid fill coupled to the top pattern

Type: task
Status: open
Assignee: —
Blocked by: — (after packet `orca-feature-gaps_12_infill-pattern-holder-mapping` lands `monotonic-infill`)
Map: ../map.md

## Question

Filed by [212](./212-reauthor-infill-holders.md) under Authoring Rule 9 (re-derived 2026-12-08 against oracle `Fill/Fill.cpp::group_fills`).

Canonical `group_fills` switches bridge fill and void-extension solid fill to the monotonic filler when `top_surface_pattern` is monotonic or monotonicline (the canonical default). This port selects bridge fill independently through `bridge_fill_holder` and has no coupling rule. Decide: should `monotonic-infill` also hold `claim:bridge-fill`, should a coupling rule derive the bridge holder from the top holder, or is independent selection a recorded divergence? Rule 8 differential on a bridging fixture at `top_surface_pattern = monotonic` vs `rectilinear`.

## Answer
