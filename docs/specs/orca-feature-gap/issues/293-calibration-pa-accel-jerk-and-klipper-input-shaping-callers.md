# 293 — Calibration PA-line acceleration/jerk and Klipper input-shaping callers

Type: task
Status: open
Assignee: —
Blocked by: — (after `orca-feature-gaps_27`, `_35`, `_38` and calibration generator workstream)
Map: ../map.md

## Question

Filed by [215](./215-reauthor-motion-envelope-and-flow-ratios.md) under Authoring Rule 9 (2026-12-26).

Port canonical `GCode::_do_export` calibration-PA-line uses of `outer_wall_acceleration` / `outer_wall_jerk` and calibration-tower callers of `GCodeWriter::set_input_shaping` (`gcfKlipper` branch).

## Answer
