# 205 — By-object boundary second lift from `GCode::travel_to`'s retract-lift path

Type: task
Status: open
Assignee: —
Blocked by: — (coordinate with draft packets
[`orca-feature-gaps_22_retraction-toolchange-restart-lift-emitter`](../../../spec_packets/orca-feature-gaps_22_retraction-toolchange-restart-lift-emitter/packet.spec.md)
and
[`orca-feature-gaps_23_retraction-wipe-travel-firmware-emitter`](../../../spec_packets/orca-feature-gaps_23_retraction-wipe-travel-firmware-emitter/packet.spec.md),
which own the retract-lift machinery)
Map: ../map.md

## Filed (Rule 9, 2026-12-01)

Filed from packet
[`orca-feature-gaps_59_inter-object-block-completeness`](../../../spec_packets/orca-feature-gaps_59_inter-object-block-completeness/packet.spec.md)
(plan § Step 6 and § Rule 9 follow-ups, F3). It carries that packet's recorded
divergence 3 ("One lift, not two"). Step 6 ruled the second lift out of scope: it
is not a function of keys this tree already reads. It is gated by
`retract_lift_enforce`, `retract_lift_above` and `retract_lift_below`, and it
depends on the writer's lazy-lift state, all of which packets 22/23 own.

## Facts re-derived at filing (never quoted)

- **Measured** (packet 59 Rule 8, installed OrcaSlicer 2.5.1, `two_cubes.3mf`,
  `--z-hop 0.8`, first object top at 20.0): the boundary writes `G1 Z20.8`, then
  `G1 Z21.6` / `G1 X110 Y10 Z21.6`.
- **Oracle** (`D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`):
  `rg -n 'lazy_lift|eager_lift|retract_lift_enforce|retract_lift_above|retract_lift_below|needs_retraction' src/libslic3r/GCode.cpp src/libslic3r/GCodeWriter.cpp`
  → `GCode::travel_to` computes `needs_retraction` and calls
  `this->retract(false, false, lift_type, false, role)`; `GCode::retract` reads
  `retract_lift_enforce` and calls `m_writer.eager_lift` (`apply_instantly`) or
  `m_writer.lazy_lift`; both lifts read `retract_lift_above` / `retract_lift_below`
  and set `target_lift = z_hop.get_at(filament_id)`.
- **This tree:** `rg -n 'retract_lift_above|retract_lift_below|retract_lift_enforce|z_hop_types' crates modules`
  → no match (exit 1). The keys appear only in the draft packets 22 (AC-5,
  `retract_lift_above`) and 23 (AC-6/AC-N1, `z_hop_types`).

## Question

The arithmetic, as read at filing (verify at claim time):

1. `m_writer.travel_to_z(m_max_layer_z + z_hop)` = `20.0 + 0.8` → `G1 Z20.8`. This
   is the explicit lift packet 59 builds. It does not set the writer's
   `m_lifted`.
2. `travel_to(Point(0, 0))` → `needs_retraction` → `GCode::retract` →
   `GCodeWriter::lazy_lift`. With `m_lifted == 0 && m_to_lift == 0` and
   `m_pos.z()` inside `[retract_lift_above, retract_lift_below]`, it stages
   `m_to_lift = z_hop = 0.8`.
3. The travel applies the staged lift on top of the current Z: `20.8 + 0.8 = 21.6`
   → `G1 Z21.6`, then `G1 X110 Y10 Z21.6`.

Should the port reproduce the second lift? If so, where: in
`emit_inter_object_block`, or as part of the generic retract-lift model that
packet 22 (`retract_lift_above` / `below`) and packet 23 (`z_hop_types`) introduce?

## Required outcomes

1. Re-read `GCode::travel_to`, `GCode::needs_retraction`, `GCode::retract` and
   `GCodeWriter::lazy_lift` / `eager_lift` and confirm or correct the arithmetic
   above, including how the same-tool arm's earlier `GCode::retract()` (step 1 of
   the block) interacts with the writer's lift state.
2. Agree the ownership with the packet 22/23 owners: either the boundary picks up
   the second lift once the retract-lift model exists, or it is ruled out with a
   recorded reason.
3. If built: a test pinning `max_printed_z + z_hop` then `+ z_hop` at the boundary
   under default lift gates, and a test that `retract_lift_above` above the
   boundary Z suppresses the second lift.
4. Update packet 59 divergence 3 where it is recorded.

### Canonical references (re-derive at claim time; cite file + function)

- `GCode::_do_export` (`src/libslic3r/GCode.cpp`), by-object
  `finished_objects > 0` branch (`travel_to_z`, then `travel_to`).
- `GCode::travel_to`, `GCode::needs_retraction`, `GCode::retract`
  (`src/libslic3r/GCode.cpp`).
- `GCodeWriter::lazy_lift`, `GCodeWriter::eager_lift`, `GCodeWriter::travel_to_z`
  (`src/libslic3r/GCodeWriter.cpp`).

### In-tree anchors

- `DefaultGCodeEmitter::emit_inter_object_block` (`crates/slicer-gcode/src/emit.rs`):
  the single `max_printed_z + z_hop_for_tool(next_first_tool)` lift.
- Draft packets `orca-feature-gaps_22_retraction-toolchange-restart-lift-emitter`
  and `orca-feature-gaps_23_retraction-wipe-travel-firmware-emitter`.

## Answer
