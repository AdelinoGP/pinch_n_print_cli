# 292 — Short-travel acceleration and jerk overrides (`GCode::travel_to`)

Type: task
Status: open
Assignee: —
Blocked by: — (after `orca-feature-gaps_35` and `orca-feature-gaps_38` land)
Map: ../map.md

## Question

Filed by [215](./215-reauthor-motion-envelope-and-flow-ratios.md) under Authoring Rule 9 (2026-12-26).

Port canonical `GCode::travel_to` (`GCode.cpp`) non-first-layer short-travel overrides (`travel.length() < scale_(retraction_minimum_travel)`): `bridge_acceleration` / `outer_wall_acceleration` and `outer_wall_jerk`, closing the short-travel half of legacy `DEV-184(d)`.

## Answer
