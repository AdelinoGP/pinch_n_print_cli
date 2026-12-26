# 311 — Lift SEMM raw commands (`M907`/`M906`/`M900`/`G4`/`M400`) into typed `GCodeCommand` / `GcodeFlavor` variants

Type: task
Status: open
Assignee: —
Blocked by: — (after `orca-feature-gaps_67_mmu-hardware-wipe-tower` lands)
Map: ../map.md

## Question

Filed by [119](./119-author-packet-p21-mmu-hardware-wipe-tower-refiled.md) (pkt 67) under Authoring Rule 9 (2026-12-26).

Packet 67 emits `M907`/`M906`, `M900`/`SET_PRESSURE_ADVANCE`/`M572`, `G4 S`/`G4 P`, and `G4 S0`/`M400` as flavor-branched `Raw` commands inside `machine-gcode-emit` to avoid a WIT/IR bump. Promote them into typed `GCodeCommand` variants (`Dwell`, `Trimpot`, `DisableLinearAdvance`, `FlushQueue`) and `GcodeFlavor` methods during a future IR/dialect refactor.

## Answer
