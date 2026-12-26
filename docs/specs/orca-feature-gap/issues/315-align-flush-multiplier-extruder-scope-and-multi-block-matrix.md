# 315 — Align `flush_multiplier` to `vector_scope = "extruder"` and support `E` blocks of `N*N` in `flush_volumes_matrix`

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Rule 9 deferral from packet `orca-feature-gaps_72_fast-purge-prime-volume-mode` ([233](./233-author-packet-p95-fast-purge-prime-volume-mode.md)).

- **Fact (re-derived):** `modules/core-modules/wipe-tower/wipe-tower.toml` declares `flush_multiplier` as scalar `float` (`0.3`, `min = 0.0`) with no `vector_scope`, and `parse_flush_volumes_matrix` accepts one `N*N` matrix. Canonical `Print.cpp::Print::_make_wipe_tower` and `GCode/ToolOrdering.cpp::prepare_flush_matrices` store `E` blocks of `N*N` and index `flush_multiplier` by `extruder_id` / `nozzle_id`.
- **Scope:** Migrate `flush_multiplier` to `vector_scope = "extruder"` using `config.for_extruder(e)` + `slicer_sdk::host::extruder_for_tool`, and extend `flush_volumes_matrix` parsing/storage to `E * N * N` with backward compatibility for single `N * N`.

## Answer
