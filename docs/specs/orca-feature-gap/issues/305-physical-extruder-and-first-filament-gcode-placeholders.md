# 305 — Physical-extruder & first-filament custom G-code placeholders and `wrapping_detection_gcode`

Type: task
Status: open
Assignee: —
Blocked by: — (after `orca-feature-gaps_66` and `orca-feature-gaps_68` land)
Map: ../map.md

## Question

Filed by [136](./136-author-packet-p32-per-extruder-keys-refiled.md) (pkt 68) under Authoring Rule 9 (2026-12-26).

Publish `first_tools`, `first_filaments`, `curr_physical_extruder_id`, `most_used_physical_extruder_id` (`GCode.cpp::_do_export`, `generate_timelapse_gcode`, `insert_wrapping_detection_gcode`), `old_extruder_variant` / `new_extruder_variant` (blocked on [304](./304-multi-nozzle-filament-grouping-and-extruder-variants.md)), and `wrapping_detection_gcode` in `modules/core-modules/machine-gcode-emit`.

## Answer
