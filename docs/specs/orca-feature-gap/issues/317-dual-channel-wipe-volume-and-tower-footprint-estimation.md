# 317 — Dual-channel `wipe_volume_ec` / `wipe_volume_nc` + `volume_to_purge` tower planning and footprint estimation

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Rule 9 deferral from packet `orca-feature-gaps_72_fast-purge-prime-volume-mode` ([233](./233-author-packet-p95-fast-purge-prime-volume-mode.md)).

- **Fact (re-derived):** `OrcaSlicerDocumented/src/libslic3r/Print.cpp::Print::_make_wipe_tower` passes `wipe_volume_ec`, `wipe_volume_nc` (overridden to `15.f` in `pvmSaving`), and `volume_to_purge` (from `multi_extruder_flush * flush_multiplier[_fast]`) separately to `wipe_tower.plan_toolchange(...)`. `modules/core-modules/wipe-tower/src/lib.rs::WipeTower::purge_volume_for` collapses prime volume and flush volume into one value (matrix when present, else `prime_volume` / `filament_prime_volume`), so `Saving`'s `15.0` mm³ cap applies only on the matrix-absent path. No `WipeTowerEstimate::estimate_wipe_tower_footprint` equivalent exists in-tree.
- **Scope:** Track dual-channel prime vs flush volume planning and tower footprint estimation (coordinated with tickets `209` and `235`).

## Answer
