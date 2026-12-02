# 204 — By-object boundary nozzle temperatures for every used extruder (multi-extruder fan-out)

Type: task
Status: open
Assignee: —
Blocked by: — (per-tool `nozzle_temperature_initial_layer` ingest follows ADR-0075;
standby/idle temperatures stay with
[139](139-author-packet-p42-ooze-prevention-refiled.md))
Map: ../map.md

## Filed (Rule 9, 2026-12-01)

Filed from packet
[`orca-feature-gaps_59_inter-object-block-completeness`](../../../spec_packets/orca-feature-gaps_59_inter-object-block-completeness/packet.spec.md)
(plan § Rule 9 follow-ups, F2). It carries that packet's recorded divergence 1:
the port's by-object boundary writes the **incoming tool only**, at the
**scalar-global** `nozzle_temperature_initial_layer`.

## Facts re-derived at filing (never quoted)

- **Oracle** (`D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`):
  `rg -n '_print_first_layer_extruder_temperatures' src/libslic3r/GCode.cpp` → the
  definition plus three calls in `GCode::_do_export`, one of which passes
  `printing_by_object_gcode` with `wait = false`. The body's non-template arm
  branches on `print.config().single_extruder_multi_material.value`: SEMM writes
  the first printing extruder only; otherwise it loops
  `for (unsigned int tool_id : print.extruders())` and writes
  `m_writer.set_temperature(temp, wait, tool_id)` at
  `nozzle_temperature_initial_layer.get_at(get_filament_config_index(tool_id))`,
  replacing it with the idle/standby value when `m_ooze_prevention.enable` and
  `tool_id != first_printing_extruder_id`.
- **This tree:** `rg -n 'single_extruder_multi_material' crates modules` → only
  comments and a padding-note string (`crates/slicer-gcode/src/serialize.rs`,
  `modules/core-modules/wipe-tower/src/lib.rs`). No key is read.
- **This tree:** `rg -n 'nozzle_temperature_initial_layer' modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`
  → a single scalar schema row (`[config.schema.nozzle_temperature_initial_layer]`)
  and its use in the start template.

## Question

How should the by-object boundary write nozzle temperatures when more than one
extruder is used?

- Canonical (non-SEMM): `M104 S<t> T<n>` for **every** used extruder, each at its
  own per-filament `nozzle_temperature_initial_layer`. `GCodeWriter::set_temperature`
  keeps the `T<n>` because `multiple_extruders` is set.
- Canonical (SEMM): the first printing extruder only.
- Port (packet 59): `machine-gcode-emit` writes one line for the incoming tool at
  the scalar value. The SEMM arm is not modelled.

## Required outcomes

1. Per-tool `nozzle_temperature_initial_layer` values reach `machine-gcode-emit`
   (ADR-0075's two-tier tool model) or a named substitute.
2. The boundary writes one line per used extruder at its own value in canonical
   order (`print.extruders()`), with the `M104 … T<n>` / `G10 … P<n>` spelling
   packet 59 already pins.
3. Model the `single_extruder_multi_material` gate (key ingest plus the
   first-extruder-only arm), or record why it is not representable.
4. Leave the `m_ooze_prevention` standby/idle substitution to
   [139](139-author-packet-p42-ooze-prevention-refiled.md); state the seam.
5. Keep the `custom_gcode_sets_temperature` suppression packet 59 ships.
6. Tests per `docs/22_test_quality.md`: two used tools with distinct temperatures
   give two lines at their own values; a single-tool print still gives the bare
   `M104 S<t>`; SEMM gives one line.

### Canonical references (re-derive at claim time; cite file + function)

- `GCode::_print_first_layer_extruder_temperatures` (`src/libslic3r/GCode.cpp`).
- `GCode::_do_export` (`src/libslic3r/GCode.cpp`), by-object
  `finished_objects > 0` branch.
- `GCodeWriter::set_temperature` (`src/libslic3r/GCodeWriter.cpp`), the
  `multiple_extruders` tool gate.

### In-tree anchors

- The boundary nozzle-temperature splice at the `;OBJECT:` marker in
  `run_gcode_postprocess` (`modules/core-modules/machine-gcode-emit/src/lib.rs`).
- `DefaultGCodeEmitter::tool_configs` (`crates/slicer-gcode/src/emit.rs`) and
  `resolve_runtime_scopes` (`crates/slicer-runtime/src/run.rs`), `ConfigScope::Tool`.
- ADR-0075 (`docs/adr/0075-two-tier-extruder-and-tool-config-model.md`).

## Answer
