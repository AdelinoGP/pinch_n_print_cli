# 316 — Minimum-flush extruder reordering (`ToolOrdering::reorder_extruders_for_minimum_flush_volume`) and pre-dump matrix scaling

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Rule 9 deferral from packet `orca-feature-gaps_72_fast-purge-prime-volume-mode` ([233](./233-author-packet-p95-fast-purge-prime-volume-mode.md)).

- **Fact (re-derived):** `OrcaSlicerDocumented/src/libslic3r/GCode/ToolOrdering.cpp::reorder_extruders_for_minimum_flush_volume`, `PresetBundle.cpp::PresetBundle::get_full_flush_matrix`, and `GCode.cpp::GCode::append_full_config` all branch on `prime_volume_mode == PrimeVolumeMode::pvmFast` to read `flush_multiplier_fast`. This port has no minimum-flush extruder-reordering pass, no `PresetBundle` matrix previewer, and `CONFIG_BLOCK` emits raw resolved config values rather than pre-scaled matrices.
- **Scope:** Implement minimum-flush extruder reordering if/when tool-ordering parity demands it; evaluate whether `CONFIG_BLOCK` should remain raw or scale `flush_volumes_matrix` on `Fast`.

## Answer
