# 301 — Synthesize `_print_first_layer_extruder_temperatures` at `InjectionSite::PrintStart` with ooze standby drop

Type: task
Status: open
Assignee: —
Blocked by: — (after `orca-feature-gaps_66` and `orca-feature-gaps_71` land)
Map: ../map.md

## Question

Filed by [139](./139-author-packet-p42-ooze-prevention-refiled.md) under Authoring Rule 9 (2026-12-26).

Canonical `GCode::_print_first_layer_extruder_temperatures` (`GCode.cpp`) emits initial-layer nozzle temps for all printing extruders when custom start G-code omits `M104`/`M109`/`G10`, dropping non-initial extruders to standby temp when `ooze_prevention` is active. Wire synthesis at `InjectionSite::PrintStart` in `modules/core-modules/machine-gcode-emit/src/lib.rs`.

## Answer
