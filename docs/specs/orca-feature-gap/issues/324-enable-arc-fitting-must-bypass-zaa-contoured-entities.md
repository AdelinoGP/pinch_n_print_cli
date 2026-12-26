# 324 — `enable_arc_fitting` must bypass ZAA-contoured entities

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Rule 9 deferral from packet `orca-feature-gaps_74_z-anti-aliasing` ([228](./228-author-packet-p93-z-anti-aliasing.md)).

- **Fact (re-derived):** Canonical `GCode.cpp` and `ExtrusionEntity.cpp::ExtrusionPath::simplify_by_fitting_arc` skip arc fitting and simplification when `path.z_contoured` is true; in PnP, `enable_arc_fitting` exists only as an `ORCA_CONFIG_PADDING` entry in `crates/slicer-gcode/src/serialize.rs`.
- **Trigger to reopen:** When `enable_arc_fitting` is implemented in-tree.

## Answer
