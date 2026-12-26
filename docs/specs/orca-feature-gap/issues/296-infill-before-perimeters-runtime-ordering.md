# 296 — Infill-before-perimeters runtime ordering (`is_infill_first`)

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Filed by [215](./215-reauthor-motion-envelope-and-flow-ratios.md) under Authoring Rule 9 (2026-12-26).

Wire `is_infill_first` into runtime layer entity ordering (not `crates/slicer-gcode`) and delete its `ORCA_CONFIG_PADDING` row (`crates/slicer-gcode/src/serialize.rs`).

## Answer
