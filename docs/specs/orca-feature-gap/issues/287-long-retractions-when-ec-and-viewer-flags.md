# 287 — Placeholder-only `long_retractions_when_ec` and viewer-only `has_scarf_joint_seam` / `long_retraction_when_cut`

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Filed by [214](./214-reauthor-retraction-and-scarf-seam.md) under Authoring Rule 9 (2026-12-25).

1. `long_retractions_when_ec` (`coBools`, `nullable = true` in `PrintConfigDef::init_fff_params`, `PrintConfig.cpp`) has zero geometric slicing reads (placeholder publication only in `GCode.cpp`); rule out under Rule 3 or implement nullable extruder-change placeholder plumbing in `machine-gcode-emit`.
2. `has_scarf_joint_seam` (`GCodeProcessor::apply_config`, `GCodeProcessor.cpp`) and `GCodeProcessorResult::long_retraction_when_cut` (`GCode::do_export`, `GCode.cpp`) are viewer-metadata flags only; revisit only if PnP adds a viewer metadata pipeline.

## Answer
