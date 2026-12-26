# 307 — Implement `filament_change_length` (Type1 / dual-nozzle tower ramming length)

Type: task
Status: open
Assignee: —
Blocked by: — (after [302](./302-prime-tower-deferred-keys-and-mmu-load-unload.md) `wipe_tower_type` and [304](./304-multi-nozzle-filament-grouping-and-extruder-variants.md))
Map: ../map.md

## Question

Filed by [119](./119-author-packet-p21-mmu-hardware-wipe-tower-refiled.md) (pkt 67) under Authoring Rule 9 (2026-12-26).

`filament_change_length` has zero read sites in `WipeTower2.cpp`; canonical reads live solely in Type1/dual-nozzle `WipeTower.cpp::set_toolchange` / `plan_toolchange` and `WipeTowerEstimate.cpp::estimate_wipe_tower_footprint`. Wire once Type1 `wipe_tower_type` and multi-nozzle filament grouping land.

## Answer
