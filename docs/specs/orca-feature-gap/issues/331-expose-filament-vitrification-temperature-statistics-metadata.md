# 331 — Expose `GCodeProcessorResult::filament_vitrification_temperature` preview/statistics metadata

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Rule 9 deferral from packet `orca-feature-gaps_66_per-filament-nozzle-chamber-temperature`.

- **Fact (re-derived):** Canonical `GCodeProcessor` records `GCodeProcessorResult::filament_vitrification_temperature` for preview/statistics metadata; no `GCodeProcessorResult` equivalent exists in-tree yet.
- **Scope:** Surface `filament_vitrification_temperature` in slice statistics / preview metadata when `GCodeProcessor` stats parity lands.

## Answer
