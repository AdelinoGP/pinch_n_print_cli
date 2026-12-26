# 286 — Retract/unretract synthesis on IMEX gantry switches (`apply_imex_to_gcode`)

Type: task
Status: open
Assignee: —
Blocked by: — (after `orca-feature-gaps_22_retraction-toolchange-restart-lift-emitter` lands)
Map: ../map.md

## Question

Filed by [214](./214-reauthor-retraction-and-scarf-seam.md) under Authoring Rule 9 (2026-12-25).

`crates/slicer-ir/src/imex.rs::apply_imex_to_gcode` inserts bare `GCodeCommand::ToolChange` gantry switches using `ImexConfig::printer_extruder_id` with no surrounding `Retract`/`Unretract` pair. Decide and implement (or rule out) toolchange retract/park/unretract synthesis mapped via `printer_extruder_id` to active tool settings (`retract_length_toolchange`, `retract_restart_extra_toolchange`).

## Answer
