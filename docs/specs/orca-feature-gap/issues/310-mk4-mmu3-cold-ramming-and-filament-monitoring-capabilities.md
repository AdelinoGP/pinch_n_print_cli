# 310 — Explicit capability flags for MK4 MMU3 cold-ramming and `M591` filament monitoring

Type: task
Status: open
Assignee: —
Blocked by: — (after `orca-feature-gaps_67_mmu-hardware-wipe-tower` lands)
Map: ../map.md

## Question

Filed by [119](./119-author-packet-p21-mmu-hardware-wipe-tower-refiled.md) (pkt 67) under Authoring Rule 9 (2026-12-26).

Canonical `WipeTower2` ctor sniffs `printer_notes` for `PRINTER_MODEL_MK4` + `MMU` to gate `M591 S0`/`M591 R` and `old_temperature - 20` cold ramming. Model explicit capability flags rather than `printer_notes` string sniffing if MK4 MMU3 parity is required.

## Answer
