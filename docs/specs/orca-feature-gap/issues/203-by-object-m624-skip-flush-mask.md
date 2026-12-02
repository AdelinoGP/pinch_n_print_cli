# 203 — By-object boundary `M624` `support_object_skip_flush` mask and BBL label-object block

Type: task
Status: open
Assignee: —
Blocked by: — (no carrier exists yet for the three prerequisites below; this ticket
owns deciding whether to build them or keep the mask out. Shares the boundary
toolchange with [206](206-by-object-boundary-toolchange-retract-pair.md).)
Map: ../map.md

## Filed (Rule 9, 2026-12-01)

Filed from packet
[`orca-feature-gaps_59_inter-object-block-completeness`](../../../spec_packets/orca-feature-gaps_59_inter-object-block-completeness/packet.spec.md)
(plan § Rule 9 follow-ups, F1). It carries that packet's recorded divergence 5
("No M624 mask and no BBL label-object block"). Packet 59 ships the rest of the
by-object inter-object block that ticket
[199](199-inter-object-block-completeness.md) asked for; 199's "implement the
`support_object_skip_flush` M624 mask … or file the reason it cannot work" outcome
moves here.

## Facts re-derived at filing (never quoted)

- **Oracle** (`D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`):
  `rg -n 'support_object_skip_flush' src/libslic3r` → hits in `GCode.cpp` (the
  by-object `GCode::_do_export` gate and a `PrintSequence::ByLayer` gate),
  `Preset.cpp`, `PrintConfig.cpp` (`coBool`) and `PrintConfig.hpp`.
- **Oracle:** `rg -n 'M625' src/libslic3r/GCode.cpp` → `M625` is written in
  `GCode::set_extruder` (after `filament_start_gcode`, under
  `add_change_filament_624`), in the wipe-tower `append_tcr` path, and in the
  `; stop printing object` label blocks.
- **This tree:** `rg -n support_object_skip_flush crates modules` → one hit, the
  comment in `DefaultGCodeEmitter::emit_inter_object_block`
  (`crates/slicer-gcode/src/emit.rs`) that points here. No key, no code.
- **This tree:** `rg -n -i exclude_object crates modules` → no match (exit 1).
- **This tree:** `GcodeFlavor` (`crates/slicer-gcode/src/flavor.rs`) has
  `Marlin`, `Marlin2`, `Klipper`, `RepRapFirmware`, `Repetier`, and no Bambu/BBL
  variant.

## Question

Canonical, by-object, at a boundary that needs a toolchange:

1. `GCode::_do_export` stages
   `m_filament_instances_code = _encode_label_ids_to_base64({incoming instance's labeled id})`
   only when `m_enable_exclude_object && support_object_skip_flush.value`, then
   calls `set_extruder(initial_extruder_id, …, by_object = true)`.
2. `GCode::set_extruder` calls `m_writer.add_object_change_labels(gcode)` when
   `by_object` (the `; stop printing object …` label block).
3. It writes `M624 <mask>` **only inside a non-empty `filament_end_gcode`** block,
   before the template, and sets `add_change_filament_624`.
4. It writes `M625` after a non-empty `filament_start_gcode` only when step 3 fired.
5. There is no same-tool mask: the same-tool arm calls `GCode::retract()` only.

`_encode_label_ids_to_base64` is a base64 64-bit bitset over sorted label ids.

The port lacks every prerequisite:

- (a) a Bambu/BBL G-code flavour (`m_enable_exclude_object` is flavour-driven);
- (b) an exclude-object / labeled-instance id model, including the
  `; stop printing object` / `M625` label block packet 59 measured in its Rule 8
  case 1;
- (c) a filament-flush toolchange carrier (`support_object_skip_flush` skips the
  flush for excluded objects).

## Required outcomes

1. Either implement the by-object mask and label block — the staged mask, the
   `M624` inside a non-empty `filament_end_gcode`, the `M625` after a non-empty
   `filament_start_gcode`, `add_object_change_labels` — with the prerequisites it
   needs; or state at claim time, with a fresh re-derivation, which prerequisite
   still blocks it and file that prerequisite as its own ticket.
2. If built: pin the order relative to the boundary retract that
   [206](206-by-object-boundary-toolchange-retract-pair.md) settles (canonical
   writes `retract(true, false)`, then the labels, then the masked
   `filament_end_gcode`).
3. Tests per `docs/22_test_quality.md`: mask present only with exclude-object on and
   `support_object_skip_flush` on and a toolchange boundary; absent at a same-tool
   boundary; absent when `filament_end_gcode` is empty; `M625` paired with `M624`.
4. Remove packet 59 divergence 5 from the docs it is recorded in, or restate it
   with this ticket's ruling.

### Canonical references (re-derive at claim time; cite file + function)

- `GCode::_do_export` (`src/libslic3r/GCode.cpp`): by-object
  `finished_objects > 0` branch, the `need_toolchange` arm.
- `GCode::set_extruder` (`src/libslic3r/GCode.cpp`): `add_object_change_labels`,
  `add_change_filament_624`, the `M624` / `M625` writes.
- `GCode::_encode_label_ids_to_base64` (`src/libslic3r/GCode.cpp`).
- `GCodeWriter::add_object_change_labels` (`src/libslic3r/GCodeWriter.cpp`).
- `support_object_skip_flush` definition (`src/libslic3r/PrintConfig.cpp`).

### In-tree anchors

- `DefaultGCodeEmitter::emit_inter_object_block` (`crates/slicer-gcode/src/emit.rs`),
  the different-tool arm: a bare `GCodeCommand::ToolChange`.
- `GcodeFlavor` (`crates/slicer-gcode/src/flavor.rs`).
- `INJECTION_POINTS` `filament_end_gcode` / `filament_start_gcode` splice in
  `run_gcode_postprocess` (`modules/core-modules/machine-gcode-emit/src/lib.rs`).

## Answer
