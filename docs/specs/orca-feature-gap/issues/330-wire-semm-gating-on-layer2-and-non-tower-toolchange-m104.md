# 330 — Wire `single_extruder_multi_material` gating on layer-2 transition and non-prime-tower toolchange `M104`

Type: task
Status: open
Assignee: —
Blocked by: 119, 139
Map: ../map.md

## Question

Rule 9 deferral from packet `orca-feature-gaps_66_per-filament-nozzle-chamber-temperature` (observed live in Rule 8 differential D10).

- **Fact (re-derived):** In canonical `GCode::process_layer` / `GCode::set_extruder`, `single_extruder_multi_material` and `ooze_prevention` gate the layer-2 nozzle temperature transition and non-prime-tower toolchange `M104`.
- **Scope:** Coordinate with packets `67` (`single_extruder_multi_material`) and `71` (`ooze_prevention`) to gate layer-2 transition and non-prime-tower toolchange `M104`.

## Answer
