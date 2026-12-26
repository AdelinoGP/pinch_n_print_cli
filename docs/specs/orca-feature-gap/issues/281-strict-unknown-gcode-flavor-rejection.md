# 281 — Strict unknown-value rejection for `gcode_flavor`

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Filed by [216](./216-reauthor-gcode-output-and-postprocessing.md) under Authoring Rule 9 (2026-12-25).

`GcodeFlavor::from_config_str` (`crates/slicer-gcode/src/flavor.rs`) warns via `log::warn!` and falls back to `GcodeFlavor::Marlin` on unknown strings, while canonical `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`) declares `gcode_flavor` as a 5-value `coEnum` (`marlin`, `klipper`, `reprapfirmware`, `repetier`, `marlin2`). Validate `gcode_flavor` strictly during `assemble_registry` / `validate_extension` (or `run.rs` resolution) so misspelled values fail cleanly.

## Answer
