# 306 — Wipe-tower pre-cool `M104`/`M109` physical tool target (`m_physical_extruder_map`)

Type: task
Status: open
Assignee: —
Blocked by: — (after `orca-feature-gaps_68` and `orca-feature-gaps_20`/`_03` land)
Map: ../map.md

## Question

Filed by [136](./136-author-packet-p32-per-extruder-keys-refiled.md) (pkt 68) under Authoring Rule 9 (2026-12-26).

Canonical `WipeTowerWriter::format_line_M104` / `format_line_M109` (`WipeTower.cpp`) emit `T{m_physical_extruder_map[target_extruder]}`. Route physical tool remapping into wipe-tower pre-cool temperature commands once packets 68 and 20/03 land.

## Answer
