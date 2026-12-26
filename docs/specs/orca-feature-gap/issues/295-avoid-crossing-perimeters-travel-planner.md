# 295 — Avoid-crossing-perimeters travel planner (`reduce_crossing_wall`, `max_travel_detour_distance`)

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Filed by [215](./215-reauthor-motion-envelope-and-flow-ratios.md) under Authoring Rule 9 (2026-12-26).

Build canonical `AvoidCrossingPerimeters` travel planning (`GCode::travel_to`, `GCode.cpp`) consuming `reduce_crossing_wall` and `max_travel_detour_distance`, and delete both residual rows from `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`).

## Answer
