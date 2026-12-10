# 269 — `support_critical_regions_only` second canonical read (`bottom_is_fully_supported` → `stBottomBridge`)

Type: task
Status: open
Assignee: —
Blocked by: — (after packet `orca-feature-gaps_17_support-support-keys` lands the contact-filter read)
Map: ../map.md

## Question

Filed by [213](./213-reauthor-support-and-tree-brim.md) under Authoring Rule 9 while packet `orca-feature-gaps_17_support-support-keys` was being re-authored (2026-12-10).

In canonical OrcaSlicer, `support_critical_regions_only` has a second slicing-pipeline read in `PrintObject.cpp`: under the `stTreeAuto` branch, `bottom_is_fully_supported &= (support_interface_top_layers > 0 && max_bridge_length == 0 && support_critical_regions_only == false)` selects between `stBottom` and `stBottomBridge`. Packet 17 ports only the contact-filter read because this tree has no `stBottomBridge` decision point yet. Once bottom-bridge classification exists, wire `support_critical_regions_only` into that predicate and verify with a Rule 8 live differential.

## Answer
