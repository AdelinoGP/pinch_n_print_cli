# 273 — Honour `travel_speed_z` on Z-hop moves (`GCodeWriter::_travel_to_z` / `_spiral_travel_to_z`)

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Filed by [219](./219-reauthor-first-layer-and-slow-down-speeds.md) under Authoring Rule 9 (2026-12-25).

Canonical `GCodeWriter::_travel_to_z` / `_spiral_travel_to_z` (`GCodeWriter.cpp`) check `travel_speed_z` first and fall back to `initial_layer_travel_speed` (first layer) or `travel_speed` only when `travel_speed_z == 0`. `DefaultGCodeEmitter::emit_instance` (`crates/slicer-gcode/src/emit.rs`) currently resolves z-hop moves via `ExtrusionRole::Custom("Travel")`, ignoring `FeedrateConfig::travel_speed_z`. Wire `travel_speed_z > 0.0` with fallback to `travel_feedrate_for_layer_mm_per_min` and verify with a Rule 8 differential.

## Answer
