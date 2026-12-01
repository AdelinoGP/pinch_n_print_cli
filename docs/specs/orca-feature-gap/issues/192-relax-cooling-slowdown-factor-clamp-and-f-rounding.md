# 192 — Cooling slowdown is capped by the speed-factor clamp and the emitter's `F` rounding

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Packet
`orca-feature-gaps_56_cooling-layer-slowdown-and-layer-time-model` ports
canonical `CoolingBuffer::calculate_layer_slowdown` /
`extruder_range_slow_down_non_proportional` through the finalization
speed-factor mutation. Two arithmetic differences remain:

1. **Factor clamp.** `feedrate_from_base_mm_per_s`
   (`crates/slicer-gcode/src/emit.rs`) clamps every speed factor to
   `0.05..5.0` (ADR-0052). Canonical has no such cap: it slows an adjustable
   block to any feedrate down to `slow_down_min_speed`, and when that is `0`
   it scales proportionally with no floor (`time_max = FLT_MAX`). A
   `slow_down_min_speed` below `0.05 × base_speed` is therefore unreachable
   through the mutation. Packet 56 recomputes the fan's layer time from the
   clamped factors, so the fan sees the emitted time, but the slowdown itself
   diverges.
2. **`F` rounding.** Canonical rewrites a slowed line as
   `int(floor(60·feedrate + 0.5))` mm/min (`CoolingBuffer::apply_layer_cooldown`).
   The port's `push_fixed_trimmed` writes 3 decimal places. This is a smaller
   delta, but it can move a boundary comparison.

## Required outcome

Decide between two carriers and implement one:

- **A. Absolute-feedrate mutation.** Add a finalization mutation that carries
  an absolute mm/s (or mm/min) feedrate per point/entity, bypassing the
  `0.05..5.0` factor clamp, and have `part-cooling` use it for slowdown. This
  is canonical-exact but touches the WIT `entity-mutation` variant, the SDK
  applier, the emitter's per-point `F` selection and the schema/drift tests.
- **B. Relax the clamp for cooling slowdown only.** Keep factors but admit
  factors below 0.05 when they come from the cooling mutation; requires a
  distinguishable carrier so it cannot relax ADR-0052 globally.

Then adopt canonical `int(floor(60·f + 0.5))` for slowed lines (or record a
`DEVIATION_LOG` row if the 3-decimal rendering is deliberately kept).

Tests: a layer whose target requires a factor below 0.05 reaches the target
under the chosen carrier; the same layer records the exact canonical `F`
word; a non-cooling factor at 0.01 still clamps (negative control).

## Notes

- Filed by wayfinder ticket 180 while authoring packet 56. Packet 56 records
  this as divergence 1.
- ADR-0052 is the governing decision for the current clamp; reading it is
  mandatory before choosing A or B.
- `docs/22_test_quality.md` applies.

## Answer

_(unresolved)_
