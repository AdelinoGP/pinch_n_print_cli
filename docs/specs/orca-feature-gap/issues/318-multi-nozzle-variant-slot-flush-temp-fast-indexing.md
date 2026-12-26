# 318 — Multi-nozzle variant-slot indexing (`get_filament_config_index`) for `filament_flush_temp_fast`

Type: task
Status: open
Assignee: —
Blocked by: 235
Map: ../map.md

## Question

Rule 9 deferral from packet `orca-feature-gaps_72_fast-purge-prime-volume-mode` ([233](./233-author-packet-p95-fast-purge-prime-volume-mode.md)).

- **Fact (re-derived):** `OrcaSlicerDocumented/src/libslic3r/GCode.cpp::WipeTowerIntegration::append_tcr` and `GCode::set_extruder` read `filament_flush_temp_fast.get_at(fi)` with `fi = get_filament_config_index(idx)` while reading `nozzle_temperature_range_high.get_at(idx)` at raw `idx`. Without multi-nozzle variant slots (`235` / P97), packet `72` uses `fi == idx == tool`.
- **Scope:** Wire `get_filament_config_index` mapping into `machine-gcode-emit`'s `flush_temperatures` builder once P97 lands.

## Answer
