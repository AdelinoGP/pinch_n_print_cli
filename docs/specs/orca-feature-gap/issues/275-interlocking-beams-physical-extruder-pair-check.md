# 275 — Switch `com.core.interlocking-beams` region-pair check from `ToolIndex` to physical extruder (`filament_map`)

Type: task
Status: open
Assignee: —
Blocked by: — (after `orca-feature-gaps_52_interlocking-beams-slice-postprocess` lands; packet `54` already implemented)
Map: ../map.md

## Question

Filed by [218](./218-reauthor-interlocking-beams.md) under Authoring Rule 9 (2026-12-25).

Canonical `InterlockingGenerator::generate_interlocking_structure` (`InterlockingGenerator.cpp`) skips region pairs whose `region.extruder(FlowRole::frExternalPerimeter)` match. Packet `_52` pairs by `("material", PaintValue::ToolIndex(n))` in `variant_chain`; map each region's tool index (and unpainted `extensions["extruder"]`) through `host-services.extruder-for-tool` so distinct logical tools sharing one physical extruder are skipped as canonical does.

## Answer
