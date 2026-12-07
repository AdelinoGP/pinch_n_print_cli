# 245 — Machine-level fan G-code housekeeping (header zeroing, force-resume after tool change, flavor spellings, `max_additional_fan`)

Type: task
Status: open
Assignee: —
Blocked by: — (coordinate with packet `orca-feature-gaps_62_part-cooling-fan-family-and-fan-mover`, which declares `auxiliary_fan` / `additional_cooling_fan_speed` in `part-cooling.toml`, and with [226](./226-implement-additional-fan-template-placeholders.md))
Map: ../map.md

## Question

Filed by [181](./181-author-packet-cooling-fan-decision-family-and-fanmover.md) under Authoring Rule 9. Facts re-derived 2026-12-07 against oracle `OrcaSlicerDocumented`. Four canonical fan behaviours sit outside `CoolingBuffer` and outside packet 62:

1. **Header zeroing.** `GCode::_do_export` writes `set_fan(0)` and, with `auxiliary_fan`, `set_additional_fan(0)` (`M106 P2 S0`). It does this after `print_machine_envelope` and before the start G-code, when `close_fan_the_first_x_layers[initial_extruder] != 0`.
2. **Force resume after tool-change G-code.** `GCode::set_extruder` appends `;_FORCE_RESUME_FAN_SPEED` after `toolchange_gcode_parsed` when `change_filament_gcode` is non-empty (except for the first tool change under `manual_filament_change`). `WipeTowerIntegration::append_tcr` appends it after the processed `change_filament_gcode`. `CoolingBuffer` turns the marker into a re-send of the part fan and, with `auxiliary_fan`, of `M106 P2`. So a template that changes the fan does not leave it wrong.
3. **Flavor spellings.** `GCodeWriter::set_fan` writes `M126`/`M127` for MakerWare/Sailfish and `M106 P…` for Mach3/Machinekit. `FanMover::get_fan_speed` parses the same forms. The port writes `M106 S` / `M107` for every flavor (`PartCooling::percent_to_fan_s`, `modules/core-modules/part-cooling/src/lib.rs`).
4. **`max_additional_fan` placeholder.** `GCode::_do_export` publishes `ToolOrdering::cal_max_additional_fan`, the highest `additional_cooling_fan_speed` over the print's filaments.

Decide the owner of each item: `machine-gcode-emit` at `PostPass::GCodePostProcess`, the emitter, or part-cooling. Then implement, and verify each against installed `orca-slicer.exe` (Rule 8). Item 2 needs a tool-change template containing `M106`. Item 3 needs `gcode_flavor` set to a non-Marlin value.

## Answer
