# 258 — Spiral Inset surface holder (`ipSpiralInset`)

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Filed by [212](./212-reauthor-infill-holders.md) under Authoring Rule 9 while packets `orca-feature-gaps_14_top-bottom-surface-keys` and `orca-feature-gaps_21_top-fill-order-and-calibration-order` were being re-authored (2026-12-10).

`ipSpiralInset` is a legal top, bottom and internal-solid surface pattern at oracle HEAD (`Fill/FillSpiralInset.cpp`) and is part of the fill-order gate in `group_fills` (`Fill/Fill.cpp`). Packet 14 ships the other surface holders and excludes it. Decide how to port it as a holder-only module (ADR-0076): its Arachne-based inset generation, its no-sort behaviour, and how `top_surface_fill_order` / `bottom_surface_fill_order` (packet 21) apply to it. Verify with a Rule 8 live differential.

## Answer
