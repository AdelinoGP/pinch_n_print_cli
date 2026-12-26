# 294 — Bambu flavor `M1003` power-loss recovery and `is_BBL_printer()` bed-plate gate

Type: task
Status: open
Assignee: —
Blocked by: — (after `orca-feature-gaps_27` and `orca-feature-gaps_70`, pending Bambu flavor ruling)
Map: ../map.md

## Question

Filed by [215](./215-reauthor-motion-envelope-and-flow-ratios.md) and [138](./138-author-packet-p38-bed-temperature-selection-refiled.md) under Authoring Rule 9 (2026-12-26).

1. Add Bambu flavor support (`m_is_bbl_printers`) and `M1003 S1/S0` in `GcodeFlavor::enable_power_loss_recovery` (`GCodeWriter.cpp`).
2. Decide whether `is_BBL_printer()` should auto-enable the filament-vs-plate gate (`Print::validate`, `Print.cpp`) and whether a first-layer advisory analog of `filament_printable_reuslt` (`GCode::export_gcode`) is wanted.

## Answer
