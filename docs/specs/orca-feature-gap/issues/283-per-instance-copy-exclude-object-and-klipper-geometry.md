# 283 — Per-instance copy exclusion identity and Klipper `CENTER=`/`POLYGON=` metadata

Type: task
Status: open
Assignee: —
Blocked by: — (after `orca-feature-gaps_24_gcode-output-emitter-modes` lands)
Map: ../map.md

## Question

Filed by [216](./216-reauthor-gcode-output-and-postprocessing.md) under Authoring Rule 9 (2026-12-25).

`LayerCollectionIR` carries `RegionKey.object_id`, not a separate copy/instance index or per-object footprint polygon, whereas canonical `GCode::set_object_info` (`GCode.cpp`) emits `CENTER=` and `POLYGON=` on `EXCLUDE_OBJECT_DEFINE`. Carry instance copy identity and footprint into emission so physical copies in by-layer mode exclude independently with Klipper geometry.

## Answer
