# 279 — Per-extruder `nozzle_diameter` & `outer_wall_filament_id` in `combine_infill` (`_45` Half B) and `polyhole` (`_50`)

Type: task
Status: open
Assignee: —
Blocked by: — (after `orca-feature-gaps_45` and `orca-feature-gaps_50` land; packet `54` already implemented)
Map: ../map.md

## Question

Filed by [217](./217-reauthor-shell-prepass-and-slice-compensation.md) under Authoring Rule 9 (2026-12-25).

Canonical `PrintObject::combine_infill` (`PrintObject.cpp`) caps height by `min(nozzle_diameter[sparse_infill_filament_id - 1], nozzle_diameter[internal_solid_filament_id - 1])`, and `PrintObject::_transform_hole_to_polyholes` groups holes by `outer_wall_filament_id` and sizes edges from that filament's `nozzle_diameter`. Replace the single-nozzle fallback in `_45` Half B and `_50` using ADR-0075 per-tool `ConfigView`.

## Answer
