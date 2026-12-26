# 289 — Reconcile `GcodeFlavor::{set_temperature, set_bed_temperature}` formatting with canonical `GCodeWriter`

Type: task
Status: open
Assignee: —
Blocked by: — (coordinate with `orca-feature-gaps_66` and `orca-feature-gaps_70`)
Map: ../map.md

## Question

Filed by [173](./173-author-packet-per-filament-nozzle-chamber-temperature.md) (pkt 66) and [138](./138-author-packet-p38-bed-temperature-selection-refiled.md) (pkt 70) under Authoring Rule 9 (2026-12-26).

`GcodeFlavor::set_temperature` and `set_bed_temperature` (`crates/slicer-gcode/src/flavor.rs`) emit `M104 T<tool> S<float>` / `M140 S<float>` without comments (pinned by `gcode_flavor_dialect_tdd.rs`), whereas canonical `GCodeWriter::{set_temperature, set_bed_temperature}` (`GCodeWriter.cpp`) emit `M104 S<int> [T<tool>] ; set nozzle temperature` and `M140 S<int> ; set bed temperature` / `M190 S<int> ; set bed temperature and wait for it to be reached`. Reconcile formatting, update `gcode_flavor_dialect_tdd.rs`, and verify via Rule 8 live differential.

## Answer
