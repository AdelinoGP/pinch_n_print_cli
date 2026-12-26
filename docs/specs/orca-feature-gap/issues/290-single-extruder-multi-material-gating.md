# 290 — Implement `single_extruder_multi_material` gating across thermal transitions, ooze prevention, and wipe tower

Type: task
Status: open
Assignee: —
Blocked by: — (coordinates with `orca-feature-gaps_20`, `_66`, `_71`)
Map: ../map.md

## Question

Filed by [173](./173-author-packet-per-filament-nozzle-chamber-temperature.md), [139](./139-author-packet-p42-ooze-prevention-refiled.md), and [209](./209-reauthor-prime-tower-stack.md) under Authoring Rule 9 (2026-12-26).

Canonical `single_extruder_multi_material` (`PrintConfig.cpp::init_fff_params`, `coBool`, default `true`) gates: (1) `GCode::process_layer` layer-2 non-current-extruder skip, (2) `GCode::set_extruder` direct toolchange temp when `!enable_prime_tower`, (3) `init_ooze_prevention` / `GCodeProcessor::apply_config` / `Print::validate` ooze-prevention guards, and (4) `WipeTower2::wait_for_temp_enabled`. Declare live, wire all guards, and verify with Rule 8 differential.

## Answer
