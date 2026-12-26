---
packet: orca-feature-gaps_34_walls-flow-compensation-emitter
status: superseded
superseded_by: orca-feature-gaps_33_walls-flow-ratios-emitter
legacy_id: 288-walls-flow-compensation-emitter (P55)
backlog_source: docs/specs/orca-feature-gap/issues/215-reauthor-motion-envelope-and-flow-ratios.md
---

# Superseded: `orca-feature-gaps_34_walls-flow-compensation-emitter`

Superseded by [`orca-feature-gaps_33_walls-flow-ratios-emitter`](../orca-feature-gaps_33_walls-flow-ratios-emitter/packet.spec.md) during Phase 2 SOTA re-authoring ([ticket 215](../../specs/orca-feature-gap/issues/215-reauthor-motion-envelope-and-flow-ratios.md), drift triage [ticket 158](../../specs/orca-feature-gap/issues/158-asset-packet-drift-triage.md) rows 33 and 34).

## Why this packet was folded

All flow-ratio multipliers (`print_flow_ratio`, `filament_flow_ratio`, unconditional role ratios, `set_other_flow_ratios`-gated role ratios, `first_layer_flow_ratio`, `brim_flow_ratio`) and `SmallAreaInfillFlowCompensator` (`GCode::_needSAFC` / `SmallAreaInfillFlowCompensator::modify_flow`) live in one canonical path: `GCode::_extrude` (`OrcaSlicerDocumented/src/libslic3r/GCode.cpp`). Splitting them across packets 33 and 34 forced a draft forward dependency on `set_other_flow_ratios`, duplicated `ORCA_CONFIG_PADDING` cleanup, and left `brim_flow_ratio` and `filament_flow_ratio` unowned.

## Key disposition table

| Key | Disposition | Current owner |
|---|---|---|
| `print_flow_ratio` | Folded (padding twin deleted) | `orca-feature-gaps_33_walls-flow-ratios-emitter` |
| `sparse_infill_flow_ratio` | Folded | `orca-feature-gaps_33_walls-flow-ratios-emitter` |
| `support_flow_ratio` | Folded | `orca-feature-gaps_33_walls-flow-ratios-emitter` |
| `support_interface_flow_ratio` | Folded (padding twin deleted) | `orca-feature-gaps_33_walls-flow-ratios-emitter` |
| `top_solid_infill_flow_ratio` | Folded (padding twin deleted) | `orca-feature-gaps_33_walls-flow-ratios-emitter` |
| `small_area_infill_flow_compensation` | Folded (padding twin deleted) | `orca-feature-gaps_33_walls-flow-ratios-emitter` |
| `small_area_infill_flow_compensation_model` | Folded (canonical PCHIP interpolation) | `orca-feature-gaps_33_walls-flow-ratios-emitter` |
| `reduce_crossing_wall` | Returned to queue (no avoid-crossing-perimeters planner; Rule 9 deferral draft filed in ticket 215 close record) | Unimplemented queue item (`ORCA_CONFIG_PADDING` residual) |

Legacy files (`requirements.md`, `design.md`, `task-map.md`) were removed during the two-file migration. No implementation work happens in this directory.
