# 303 — Retire legacy `bed_temperature_initial_layer_single` manifest key once callers migrate to plate vectors

Type: task
Status: open
Assignee: —
Blocked by: — (after `orca-feature-gaps_70_bed-temperature-selection-multi-bed-gate` lands)
Map: ../map.md

## Question

Filed by [138](./138-author-packet-p38-bed-temperature-selection-refiled.md) under Authoring Rule 9 (2026-12-26).

Canonical `PrintConfig.cpp` defines `bed_temperature_initial_layer_single` only as a placeholder (listed in `ORCA_CONFIG_REJECTED_KEYS`). Once packet 70 lands and callers stop authoring it as an input key, remove its `[config.schema]` entry from `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml` (keeping it strictly as a computed placeholder) and drop the standalone fallback path.

## Answer
