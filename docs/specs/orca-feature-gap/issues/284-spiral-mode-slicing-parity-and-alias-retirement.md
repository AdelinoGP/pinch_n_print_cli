# 284 — Remaining `spiral_mode` slicing-side parity and `spiral_vase` alias retirement

Type: task
Status: open
Assignee: —
Blocked by: — (after `orca-feature-gaps_25_spiral-vase-modes` and `orca-feature-gaps_47` land)
Map: ../map.md

## Question

Filed by [216](./216-reauthor-gcode-output-and-postprocessing.md) under Authoring Rule 9 (2026-12-25).

1. Wire remaining canonical `spiral_mode` slicing checks: `PrintObject.cpp` (`interface_shells` suppression once `_47` lands and `std::min(bottom_shell_layers, m_layers.size())` cap), `Fill/Fill.cpp` `stTop` ironing checks, and decide `filament_is_mixed` scope (`Print::validate`, `Print.cpp`).
2. After the transition window following `_25`, retire the legacy `("spiral_vase", "spiral_mode")` entry from `CONFIG_KEY_ALIASES` (`crates/slicer-ir/src/config_schema.rs`).

## Answer
