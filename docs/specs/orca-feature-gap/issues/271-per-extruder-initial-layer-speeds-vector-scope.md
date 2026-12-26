# 271 — Migrate `initial_layer_speed`, `initial_layer_infill_speed`, and `initial_layer_travel_speed` to `vector_scope = "extruder"`

Type: task
Status: open
Assignee: —
Blocked by: — (after packet `orca-feature-gaps_37_slow-down-layers-initial-layer-speed` lands; packet `54` already implemented)
Map: ../map.md

## Question

Filed by [219](./219-reauthor-first-layer-and-slow-down-speeds.md) under Authoring Rule 9 (2026-12-25).

Canonical `PrintConfigDef::init_fff_params` / `print_options_with_variant` (`PrintConfig.cpp`) declares `initial_layer_speed` (`coFloats`), `initial_layer_infill_speed` (`coFloats`), and `initial_layer_travel_speed` (`coFloatsOrPercents`) as per-nozzle arrays indexed by `NOZZLE_CONFIG(...)` (`GCode.cpp::_extrude`) and `m_cached_extruder_idx` (`GCodeWriter.cpp`). `crates/slicer-ir/src/feedrate.rs` currently models all three as scalar `f32` fields. Migrate them to per-extruder resolution (leaving `slow_down_layers` scalar `coInt`) and verify with a multi-extruder Rule 8 differential.

## Answer
