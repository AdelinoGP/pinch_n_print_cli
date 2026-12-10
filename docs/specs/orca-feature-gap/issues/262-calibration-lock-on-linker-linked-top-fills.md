# 262 — calibration special order on linker-linked top fills

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Filed by [212](./212-reauthor-infill-holders.md) under Authoring Rule 9 while packets `orca-feature-gaps_14_top-bottom-surface-keys` and `orca-feature-gaps_21_top-fill-order-and-calibration-order` were being re-authored (2026-12-10).

When `calib_flowrate_topinfill_special_order` is set, canonical `Fill::fill_surface_extrusion` (`Fill/FillBase.cpp`) freezes order and direction of every top fill. Packet 21 covers archimedean, octagram and hilbert. `rectilinear-infill`, `alignedrectilinear-infill`, and `gyroid-infill` emit `order_lock: None` solid paths that the infill-linker joins, so there is no block to lock at fill time. Decide how linker output gets locked under the flag (linker-side lock vs post-linker pass), implement it, and verify with a Rule 8 differential on the flow-rate calibration model.

## Answer
