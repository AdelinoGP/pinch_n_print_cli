# 291 — Preview/statistics metadata for `filament_vitrification_temperature`, `bed_type`, and arrange bed-temp grouping

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Filed by [173](./173-author-packet-per-filament-nozzle-chamber-temperature.md) and [138](./138-author-packet-p38-bed-temperature-selection-refiled.md) under Authoring Rule 9 (2026-12-26).

Canonical `GCodeProcessor::apply_config` (`GCodeProcessor.cpp`) populates `filament_vitrification_temperature` and `bed_type` on `GCodeProcessorResult`, and `ModelArrange::get_instance_arrange_poly` (`ModelArrange.cpp`) reads plate bed temps. Track until PnP adds a preview-statistics metadata struct or multi-plate temperature-grouped arranger, or rule out if no consumer exists.

## Answer
