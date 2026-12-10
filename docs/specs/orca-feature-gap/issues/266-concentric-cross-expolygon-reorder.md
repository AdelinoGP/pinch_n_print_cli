# 266 — cross-expolygon shortest-traverse reorder in concentric-infill

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Filed by [212](./212-reauthor-infill-holders.md) under Authoring Rule 9 while packet `orca-feature-gaps_14_top-bottom-surface-keys` was being re-authored (2026-12-10).

Canonical `FillConcentric::_fill_surface_single` (`Fill/FillConcentric.cpp`) accumulates concentric loops across ExPolygons and runs `reorder_by_shortest_traverse` over the combined loop set, whereas packet 14's `concentric-infill` reorders per ExPolygon. Decide whether to hoist the shortest-traverse reorder across all ExPolygons of the region (matching canonical) and verify with a multi-island concentric fixture.

## Answer
