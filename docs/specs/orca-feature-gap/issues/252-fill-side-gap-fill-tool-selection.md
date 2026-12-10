# 252 — Tool selection for fill-side gap fill under feature-filament ids

Type: task
Status: open
Assignee: —
Blocked by: — (after packet `orca-feature-gaps_63_infill-gap-fill` is implemented)
Map: ../map.md

## Question

Filed by [212](./212-reauthor-infill-holders.md) under Authoring Rule 9 (re-derived 2026-12-08 against oracle `GCode/ToolOrdering.cpp::LayerTools::extruder` and the tree).

`feature_tool_for_role` (`crates/slicer-runtime/src/layer_executor.rs`) routes every `GapFill` extrusion to the outer-wall filament, following ticket 46's ruling, which assumed gap fill is wall-side only. Packet 63 adds fill-side gap fill. Canonical resolves a fill collection's tool from the solid-fill collection, and a top-surface collection mixed with gap fill resolves to `internal_solid_filament_id`. How should fill-side gap fill pick its tool when the `*_filament_id` keys are non-default? Rule 8 differential with two tools.

## Answer
