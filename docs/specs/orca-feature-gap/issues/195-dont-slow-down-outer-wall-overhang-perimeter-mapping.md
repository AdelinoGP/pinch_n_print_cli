# 195 — `dont_slow_down_outer_wall` excludes overhang perimeters canonical would slow

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Canonical `is_external_perimeter` (`ExtrusionEntity.hpp`) is
`role == erExternalPerimeter` only. `erOverhangPerimeter` is a **different
role**, so canonical's `CoolingBuffer::parse_layer_gcode` marks overhang
perimeter lines as adjustable even when `dont_slow_down_outer_wall` is true.

This port has no `OverhangPerimeter` role; overhang walls are
`ExtrusionRole::OuterWall` entities, and `overhang-classifier-default` gives
them per-point speed profiles. Packet
`orca-feature-gaps_56_cooling-layer-slowdown-and-layer-time-model` therefore
maps `dont_slow_down_outer_wall` to "exclude `OuterWall`", which excludes the
classifier-profiled overhang walls that canonical would keep adjustable.

## Required outcome

1. Re-derive the role set from canonical `ExtrusionEntity.hpp` /
   `is_external_perimeter` and from the port's emitted overhang-wall roles
   (currently `OuterWall` plus a profile; packet
   `orca-feature-gaps_55_steep-overhang-wall-reversal` and ticket
   [189](189-implement-canonical-overhang-wall-geometric-split.md) may add an
   overhang-wall identity).
2. Choose a mapping: carry an overhang-perimeter bit on the finalization view
   (from the classifier's profile or a role), or narrow the exclusion to
   "outer wall without an overhang profile". Implement one and remove the
   ambiguity.
3. Tests: with `dont_slow_down_outer_wall = true`, a profiled overhang wall is
   slowed and a plain outer wall is not; with `false`, both are slowed.
4. Rule 8 live differential on an overhang-wall model against installed
   OrcaSlicer, pasted into the ticket.

## Notes

- Found by the cold preflight of packet 56 (2026-11-30). Packet 56 records
  this as divergence 6.
- Do not change `ExtrusionRole` in packet 56; this ticket owns the role
  identity decision.
- `docs/22_test_quality.md` applies.

## Answer

_(unresolved)_
