# 272 — Coordinate `com.core.part-cooling` layer-time model (packet 56) with first-layer and `slow_down_layers` speeds

Type: task
Status: open
Assignee: —
Blocked by: — (after packets `orca-feature-gaps_37` and `orca-feature-gaps_56` land)
Map: ../map.md

## Question

Filed by [219](./219-reauthor-first-layer-and-slow-down-speeds.md) under Authoring Rule 9 (2026-12-25).

`modules/core-modules/part-cooling/src/lib.rs::base_speed_for_role` has no `initial_layer_*` or `slow_down_layers` awareness, whereas canonical `CoolingBuffer::parse_layer_gcode` (`CoolingBuffer.cpp`) runs after `GCode::_extrude` / `GCodeWriter` apply first-layer and `slow_down_layers` speeds. Update `part-cooling`'s time model and slowdown denominator so short first/blended layers are timed accurately and not double-slowed.

## Answer
