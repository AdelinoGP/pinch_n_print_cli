# 206 — By-object boundary toolchange retract/unretract pair and its order against the filament templates

Type: task
Status: open
Assignee: —
Blocked by: — (shares the boundary toolchange with
[203](203-by-object-m624-skip-flush-mask.md); toolchange retract length keys are
owned by draft packet
[`orca-feature-gaps_22_retraction-toolchange-restart-lift-emitter`](../../../spec_packets/orca-feature-gaps_22_retraction-toolchange-restart-lift-emitter/packet.spec.md);
retract `F` units by [191](191-fix-retract-unretract-feedrate-units.md))
Map: ../map.md

## Filed (Rule 9, 2026-12-01)

Filed from packet
[`orca-feature-gaps_59_inter-object-block-completeness`](../../../spec_packets/orca-feature-gaps_59_inter-object-block-completeness/packet.spec.md)
(plan § Rule 9 follow-ups, F4). It carries that packet's scope-out item "The
boundary toolchange `retract_for_toolchange` / `unretract` pair" and its Design
note "Toolchange arm ordering (F4, not built)". Packet 59 did not read
`GCode::set_extruder`'s interleaving, so it built no boundary toolchange retract.

## Facts re-derived at filing (never quoted)

- **Oracle** (`D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`):
  `rg -n 'retract|by_object|filament_end_gcode|M624|change_filament_gcode|filament_start_gcode|M625'`
  over `GCode::set_extruder`'s body in `src/libslic3r/GCode.cpp` gives this order
  for the non-wipe-tower path:
  1. `std::string gcode = this->retract(true, false);` (toolchange retract);
  2. `if (by_object) m_writer.add_object_change_labels(gcode);`;
  3. `M624 <mask>` (ticket 203) and the old filament's `filament_end_gcode`;
  4. `change_filament_gcode = this->retract(false, false, LiftType::SpiralLift, true) + change_filament_gcode;`
     (an eager lift prefixed to the toolchange template);
  5. `filament_start_gcode` for the new filament, then `M625` if step 3 masked.
- **Oracle:** an `unretract` search restricted to `GCode::set_extruder`'s body
  returns nothing. The matching unretract is not in `set_extruder`; locate it at
  claim time (expected: the writer's unretract before the incoming object's first
  extrusion).
- **This tree:** `rg -n 'InjectionSite::(FilamentEnd|FilamentChange|FilamentStart)' modules/core-modules/machine-gcode-emit/src/lib.rs`
  → `run_gcode_postprocess` splices `FilamentEnd` / `FilamentChange` templates
  **before** re-emitting each `GCodeCommand::ToolChange`, and `FilamentStart`
  after it.

## Question

The port's boundary `ToolChange` (`DefaultGCodeEmitter::emit_inter_object_block`,
different-tool arm) is bare. An emitter `Retract` pushed before it lands before
the module's `filament_end_gcode` splice. At the filing read, that matches
canonical step 1 → 3 (retract, then `filament_end_gcode`). Confirm or refute this,
and decide:

1. Is the boundary toolchange retract `retract(true, …)`, with length
   `retract_length_toolchange` (packet 22's key), or `retraction_length`?
2. Where does the step-4 lift prefix go relative to `change_filament_gcode`, and
   how does it interact with the explicit `travel_to_z` lift and ticket
   [205](205-by-object-boundary-second-lift.md)?
3. Where is the matching unretract, and does the incoming instance's first
   extrusion already restore it (as the same-tool arm relies on)?

## Required outcomes

1. Read `GCode::set_extruder`'s interleaving at claim time, record the order in
   this Answer, then build the boundary toolchange retract (and lift and unretract
   if canonical writes them) in that order, or rule it out with a reason.
2. Tests per `docs/22_test_quality.md`: the retract precedes the resolved
   `filament_end_gcode` (or follows it, per the read); a same-tool boundary is
   unchanged; the incoming instance's E is not double-counted.
3. Migrate with [191](191-fix-retract-unretract-feedrate-units.md)'s `F` unit
   change (the boundary retract `speed` is mm/min today).

### Canonical references (re-derive at claim time; cite file + function)

- `GCode::set_extruder` (`src/libslic3r/GCode.cpp`), the `by_object = true` call.
- `GCode::retract` (`src/libslic3r/GCode.cpp`), `toolchange = true` and
  `apply_instantly = true`.
- `GCode::_do_export` (`src/libslic3r/GCode.cpp`), by-object
  `finished_objects > 0` branch, the `need_toolchange` arm.
- `GCodeWriter::retract_for_toolchange`, `GCodeWriter::unretract`
  (`src/libslic3r/GCodeWriter.cpp`).

### In-tree anchors

- `DefaultGCodeEmitter::emit_inter_object_block` (`crates/slicer-gcode/src/emit.rs`).
- `run_gcode_postprocess`'s `ToolChange` splices
  (`modules/core-modules/machine-gcode-emit/src/lib.rs`).
- The prime-tower toolchange retract sites in `DefaultGCodeEmitter::emit_instance`
  (`crates/slicer-gcode/src/emit.rs`), owned by draft packet 22.

## Answer
