# 199 — Complete the by-object inter-object block

Type: task
Status: open
Assignee: wayfinder session (ses_dcc092f7dffeHHSGUEy6xVgQsD) — claimed 2026-12-01
Blocked by: — (packet `orca-feature-gaps_58_by-object-emission` is implemented, 2026-12-01; it ships the block's structural skeleton and files this ticket for its remaining producers)
Map: ../map.md

## Question

Finish the inter-object transition block that packet
[`orca-feature-gaps_58_by-object-emission`](../../../spec_packets/orca-feature-gaps_58_by-object-emission/packet.spec.md)
ships in skeleton form. Packet 58 emits, between instances: retract-or-toolchange →
lift by a named `INTER_OBJECT_LIFT_MM` constant → travel to the next object's first
point → `;OBJECT:<id>` marker. The remaining canonical producers are deferred here.

### Canonical references (re-derive at claim time; cite file + function)

- `GCode::_do_export` (`src/libslic3r/GCode.cpp`), the `finished_objects > 0` block:
  `m_writer.travel_to_z(m_max_layer_z + m_writer.config.z_hop.get_at(filament_index))`,
  `_print_first_layer_bed_temperature(..., wait=false)`,
  `_print_first_layer_extruder_temperatures(..., wait=false)`, and
  `placeholder_parser_process("printing_by_object_gcode", …, initial_extruder_id)`.
- `PrintConfig.cpp`: `printing_by_object_gcode` is `coString` with the **empty**
  default, `multiline`, `comAdvanced`; `current_object_idx` is a `coInt` placeholder
  set to the finished-object count.
- `GCode::set_extruder(..., by_object=true)`: the `M624` labeled-id mask path when
  `support_object_skip_flush` is on.

### In-tree anchors

- `GCodeCommand::Temperature` exists (`crates/slicer-gcode/src/serialize.rs`) but the
  host emitter never emits it; first-layer temperatures are `machine_start_gcode`
  placeholders in `machine-gcode-emit`.
- `INJECTION_POINTS` in `modules/core-modules/machine-gcode-emit` is a closed
  registry; `printing_by_object_gcode` is one of five explicitly unreachable points
  (`DEV-103`).
- The per-tool `z_hop` is a `path-optimization-default` schema key, not a host key.

### Required outcome

- Emit the first-layer bed and nozzle temperatures with `wait = false` before the
  next object, unless the (future) template already sets them — the canonical
  `custom_gcode_sets_temperature` suppression.
- Resolve `printing_by_object_gcode` with `current_object_idx` (zero-based finished
  count) and emit it; add the injection site to `INJECTION_POINTS` or resolve it
  host-side, and name which.
- Use the configured per-tool `z_hop` for the inter-object lift instead of the
  constant.
- Implement the `support_object_skip_flush` M624 mask for the by-object toolchange
  path, or file the reason it cannot work before the exclude-object seam exists.
- A live differential against the installed `orca-slicer.exe` on a two-object scene
  with `printing_by_object_gcode = "M117 obj [current_object_idx]"` and a
  temperature template, pasted into the Answer.

## Answer
