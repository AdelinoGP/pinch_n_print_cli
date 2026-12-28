# 329 — Reconcile `GcodeFlavor::set_temperature` with canonical `GCodeWriter::set_temperature`

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Rule 9 deferral from packet `orca-feature-gaps_66_per-filament-nozzle-chamber-temperature` (observed live in Rule 8 differential D1–D10).

- **Fact (re-derived):** `crates/slicer-gcode` emits `M104 T<tool> S...` whereas canonical `GCodeWriter::set_temperature` emits `M104 S... ; set nozzle temperature` with single-extruder `T` suppression, integer formatting, and canonical comment.
- **Scope:** Reconcile `GcodeFlavor::set_temperature` token order, single-extruder `T` suppression, integer formatting, and comment text with canonical `GCodeWriter::set_temperature`.

## Answer
