# 189 — Implement canonical overhang-wall geometric split (`erOverhangPerimeter` + overhang flow)

Type: task
Status: open
Assignee: —
Blocked by: — (coordinate with packet `orca-feature-gaps_55_steep-overhang-wall-reversal`; the reversal must land first so the split's direction interaction is testable)
Map: ../map.md

## Question

Canonical `traverse_loops` (classic) and `traverse_extrusions` (arachne)
(`PerimeterGenerator.cpp`) split each wall loop inside the
`detect_overhang_wall && layer_id > raft_layers` branch:

- the intersection with the grown lower slices is emitted with the normal
  external/perimeter role and flow;
- the difference (`ctDifference` / `diff_pl` outside
  `m_lower_slices_polygons`, which is the lower footprint grown by
  `nozzle_diameter / 2`) is emitted with `erOverhangPerimeter` and the
  overhang flow (`overhang_flow`, `mm3_per_mm_overhang`);
- arachne additionally groups the supported parts by path width for the
  steep-threshold test.

The port emits one whole `WallLoop` per closed ring and has no
`erOverhangPerimeter` role, no overhang flow, and no geometric split. Its
overhang-aware speed comes from the per-vertex
`overhang_quartile` / `overhang_distance_mm` carrier
(`PerimeterSpatialContext` + `overhang-classifier-default`), which is a
different mechanism. Packet
`orca-feature-gaps_55_steep-overhang-wall-reversal` deliberately does not port
the split: the reversal only needs the whole-loop steep test, and the port's
whole-loop threshold test plus arachne's second arm is equivalent for the
reversal decision.

## Required outcome

1. Decide whether the port needs the geometric split for printed geometry
   (overhang flow/width) at all, or whether the annotation/classifier model
   already produces canonical-equivalent overhang extrusion. Record the
   decision; if the answer is "not needed", record the divergence with
   rationale and close the ticket without code.
2. If needed: add the split to both holders under the existing
   `detect_overhang_wall` gate, using the lower footprint grown by
   `nozzle_diameter / 2`, the role-specific flow widths, and the overhang flow.
   Preserve the `WallLoop` parallel arrays and closing-repeat invariants;
   decide the IR representation for the split (two `WallLoop`s vs a path role
   split) under Authoring Rule 4, and bump the IR/WIT contract if a new role or
   field is required.
3. Compose with the reversal: canonical reverses the closed loop **after**
   the split, so the split parts of a reversed loop follow the loop's
   direction; pin this with a test.
4. Rule 8 live differential against the installed `orca-slicer.exe` on a
   synthetic 100% overhang model, both holders, with `detect_overhang_wall`
   on/off and the reversal on/off; record the per-case table. No goldens.

## Notes

- The port's `overhang_distance_mm` carrier is not a substitute for the
  geometric split if the overhang flow/width changes the printed bead; that is
  the question this ticket settles.
- `docs/22_test_quality.md` applies; any geometric split test owes a
  conservation/coverage assertion on top of the difference assertion (map
  Notes, ticket 98's rule).

- **Consumers added by [181](./181-author-packet-cooling-fan-decision-family-and-fanmover.md) (2026-12-07):** packet `orca-feature-gaps_62_part-cooling-fan-family-and-fan-mover` ports two canonical reads of `erOverhangPerimeter`. In `check_overhang_fan` (`GCode::_extrude`) the role is always fan-on. In `FanMover::_process_gcode_line`, `fan_speedup_overhangs` moves only commands under `;TYPE:Overhang wall`. Until this ticket adds the role, part-cooling has no always-on arm for it, and the FanMover overhangs-only mode moves nothing. If this ticket adds the role, it must also add the part-cooling always-on arm and the `;TYPE:Overhang wall` label.

## Answer

_(unresolved — decide and implement, or record the superseding divergence.)_
