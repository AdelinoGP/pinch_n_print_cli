# 302 — Prime-tower follow-ups: `purge_in_prime_tower`, `wipe_tower_extra_spacing`, staged MMU unload/load, skip-point travel avoid, `wipe_tower_type`

Type: task
Status: open
Assignee: —
Blocked by: — (after `orca-feature-gaps_20`, `_03`, `_04` land)
Map: ../map.md

## Question

Filed by [209](./209-reauthor-prime-tower-stack.md) under Authoring Rule 9 (2026-12-26).

Tracks the six deferred canonical prime-tower enhancements outside `_20`/`_03`/`_04`:
1. `purge_in_prime_tower` (`ToolOrdering.cpp::reorder_extruders_for_minimum_flush_volume`, `Print.cpp::_make_wipe_tower`).
2. `wipe_tower_extra_spacing` (`WipeTower2.cpp::WipeTower2` Type2 ramming/wipe `y_step` multiplier).
3. Staged MMU unload/load cooling moves (`WipeTower2::toolchange_Unload`, `toolchange_Load`).
4. Emitter-side travel-avoid-perimeter routing through wipe-tower skip-point gaps (`WipeTowerIntegration::append_tcr`, `travel_to_tower_gap` in `GCode.cpp`).
5. `wipe_tower_type` selection & per-filament soluble-lookahead solid trigger (`WipeTower2.cpp::finish_layer`, `WipeTower.cpp`).

## Answer
