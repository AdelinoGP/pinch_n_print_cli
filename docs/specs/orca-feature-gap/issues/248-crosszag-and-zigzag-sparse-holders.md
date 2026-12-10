# 248 — Author CrossZag and ZigZag sparse-fill holders

Type: task
Status: open
Assignee: —
Blocked by: — (after packet `orca-feature-gaps_13_infill-pattern-specific-keys` lands its shared `slicer_core::fill_lines` extensions)
Map: ../map.md

## Question

Filed by [212](./212-reauthor-infill-holders.md) under Authoring Rule 9 (re-derived 2026-12-08 against oracle `Fill/Fill.cpp::Layer::make_fills` and `Fill/FillRectilinear.cpp`).

CrossZag and ZigZag are distinct canonical sparse patterns. CrossZag reads `infill_shift_step` and `symmetric_infill_y_axis`; ZigZag reads `symmetric_infill_y_axis`. Packet 13 ships only locked-zag and declares both keys there. Author `claim:sparse-fill` holders for CrossZag and ZigZag (packet or direct, sized at claim time) whose declarations of the shared keys match packet 13's exactly.

## Answer
