# 255 — port the sparse-direction branch of `PrintObject::bridge_over_infill` (internal bridge angle)

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Filed by [212](./212-reauthor-infill-holders.md) under Authoring Rule 9 while packet `orca-feature-gaps_11_infill-angle-and-multiline-keys` was being re-authored (2026-12-10).

Canonical `PrintObject::bridge_over_infill` (`PrintObject.cpp`) sets an internal bridge's angle from the lower layer's same-region **sparse** infill direction + 90°, plus the `align_infill_direction_to_model` term, taken mod π. The port always derives the internal-bridge angle through `determine_bridging_angle`. Port the sparse-direction branch (including the model-alignment term that packet 11 publishes as `model_rotation_deg`) or record the divergence in `docs/DEVIATION_LOG.md`. Confirm with a Rule 8 live differential on a sparse cube with an internal bridge over 15 % rectilinear infill, comparing the internal-bridge line direction.

## Answer
