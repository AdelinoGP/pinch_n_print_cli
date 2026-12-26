# 304 — Multi-nozzle filament-grouping engine & extruder-variant keys (`extruder_type`, `master_extruder_id`, `printer_extruder_variant`)

Type: task
Status: open
Assignee: —
Blocked by: — (cross-link/fold with [142](./142-author-packet-p63-extruder-ams-count-refiled.md) and [143](./143-author-packet-p64-nozzle-volume-type-tool-ordering-refiled.md))
Map: ../map.md

## Question

Filed by [136](./136-author-packet-p32-per-extruder-keys-refiled.md) (pkt 68) under Authoring Rule 9 (2026-12-26).

`extruder_type`, `master_extruder_id`, `printer_extruder_variant`, and the variant-slot role of `printer_extruder_id` have zero in-tree consumers; their canonical slicing consumers sit in `FilamentGroup.cpp` / `ToolOrdering.cpp::build_filament_group_context` / `PrintConfig.cpp::extend_extruder_variant`. Coordinate with tickets 142 and 143 when scoping the multi-nozzle filament-grouping subsystem.

## Answer
