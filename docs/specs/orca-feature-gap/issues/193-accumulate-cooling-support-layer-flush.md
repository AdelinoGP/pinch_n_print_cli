# 193 — Cooling layer time must accumulate buffered support layers with the next object layer

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Canonical `CoolingBuffer::process_layer` (`GCode/CoolingBuffer.cpp`)
accumulates G-code in `m_gcode` and only runs
`parse_layer_gcode` / `calculate_layer_slowdown` / `apply_layer_cooldown`
when `flush` is true — "either an object layer or the very last print layer".
The flush therefore times and slows the **collected support-only layers plus
one object layer** as one block. `GCode::process_layers` sets
`cooling_buffer_flush` accordingly.

Packet
`orca-feature-gaps_56_cooling-layer-slowdown-and-layer-time-model` finalizes
each `LayerCollectionIR` independently, so a support-only layer below an
object layer is timed alone and never contributes to the object layer's
target. This changes both the slowdown and the fan decision on prints with
support-only layers.

## Required outcome

1. Re-derive canonical's flush rule from `GCode::process_layers` and
   `CoolingBuffer::process_layer` (which layers set `cooling_buffer_flush`;
   what happens to a trailing support-only run).
2. Decide the port seam: cross-layer state in `part-cooling`'s
   `run_finalization` (it receives all layers in one call), or a host-annotated
   "flush group" on the finalization view. The chosen seam must let the
   slowdown mutation and the fan time cover the same block canonical covers.
3. Tests: a support-only layer followed by a short object layer slows the
   object layer to the combined target; the same object layer without the
   support layer slows differently; a trailing support-only run matches
   canonical's last-flush behaviour.
4. Rule 8 live differential on a synthetic supported overhang with a
   support-only layer below it, pasted into the ticket.

## Notes

- Filed by wayfinder ticket 180 while authoring packet 56 (divergence 2).
- Packet 56's per-layer model is a deliberate intermediate state; this ticket
  closes the accumulation gap without re-litigating the time arithmetic.
- `docs/22_test_quality.md` applies.

## Answer

_(unresolved)_
