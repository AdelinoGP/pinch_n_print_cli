# 285 — Arc-fitting fan-out (`Layer` / `WipeTower` / `GCodeWriter`) and `estimator.rs` `Raw` `G2`/`G3` accounting

Type: task
Status: open
Assignee: —
Blocked by: — (after `orca-feature-gaps_30_quality-precision-emitter` lands)
Map: ../map.md

## Question

Filed by [216](./216-reauthor-gcode-output-and-postprocessing.md) under Authoring Rule 9 (2026-12-25).

Canonical also calls `simplify_by_fitting_arc` in `Layer::simplify_support_*` (`Layer.cpp`), `LayerRegion.cpp`, `WipeTower.cpp` / `WipeTower2.cpp`, and gates segment density on `!enable_arc_fitting` in `GCodeWriter.cpp`. Extend arc fitting beyond perimeters and add `Raw` `G2`/`G3` arc-length accounting in `crates/slicer-gcode/src/estimator.rs` so print-time estimates include arc moves.

## Answer
