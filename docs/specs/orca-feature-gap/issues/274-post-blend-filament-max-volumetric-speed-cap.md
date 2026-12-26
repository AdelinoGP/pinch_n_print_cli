# 274 — Port canonical post-blend `filament_max_volumetric_speed` cap on non-zero role speeds

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Filed by [219](./219-reauthor-first-layer-and-slow-down-speeds.md) under Authoring Rule 9 (2026-12-25).

Canonical `GCode::_extrude` (`GCode.cpp`) unconditionally caps `speed = std::min(speed, filament_max_volumetric_speed / _mm3_per_mm)` whenever `filament_max_volumetric_speed > 0`, even for explicit non-zero speeds and after first-layer / `slow_down_layers` selection. `DefaultGCodeEmitter::resolve_extrusion_feedrate` (`crates/slicer-gcode/src/emit.rs`) currently reads `filament_max_volumetric_speed` only on the `base_speed == 0.0` ADR-0072 AUTO branch. Port the unconditional post-blend per-tool volumetric cap with Rule 8 verification.

## Answer
