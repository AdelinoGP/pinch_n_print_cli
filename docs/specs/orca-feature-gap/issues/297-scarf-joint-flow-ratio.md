# 297 — Wire `scarf_joint_flow_ratio` in sloped scarf extrusion (`GCode::_extrude`)

Type: task
Status: open
Assignee: —
Blocked by: — (after `orca-feature-gaps_31_seam-scarf-joint-emitter` lands)
Map: ../map.md

## Question

Filed by [215](./215-reauthor-motion-envelope-and-flow-ratios.md) under Authoring Rule 9 (2026-12-26).

Wire `scarf_joint_flow_ratio` in `GCode::_extrude`'s `sloped` branch (`GCode.cpp`) once `_31+_32` ship sloped scarf loops, and delete its `ORCA_CONFIG_PADDING` row (`crates/slicer-gcode/src/serialize.rs`).

## Answer
