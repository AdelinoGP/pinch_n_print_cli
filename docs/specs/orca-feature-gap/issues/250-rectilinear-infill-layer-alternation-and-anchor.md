# 250 — Verify rectilinear-infill layer alternation and scan-line anchor against canonical

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Filed by [212](./212-reauthor-infill-holders.md) under Authoring Rule 9 (surfaced while authoring packet 13, 2026-12-08; unmeasured).

Two suspected divergences in `RectilinearInfill` (`modules/core-modules/rectilinear-infill/src/lib.rs`): (1) it keeps a constant direction across layers where canonical alternates 0°/90° per layer (`Fill/Fill.cpp::Layer::make_fills` / `FillBase` angle handling); (2) it anchors scan lines at each polygon's own bbox centre where canonical anchors at the object bbox. Confirm or falsify each with a Rule 8 live differential (20×20×4 mm cube, sparse and solid X/Y coordinates across layers), then fix directly or record. Coordinate with ticket [221](./221-direct-config-and-surface-keys.md) (direction keys).

## Answer
