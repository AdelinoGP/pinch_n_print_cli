# 226 — Implement additional-fan G-code template placeholders (direct)

Type: task
Status: open
Assignee: —
Blocked by: 171 (packet `orca-feature-gaps_54_two-tier-extruder-and-tool-config-model` supplies `vector_scope = "tool"` and `config-view.for-tool`; awaits `/swarm` implementation)
Map: ../map.md

## Question

Filed by [166](./166-queue-pre-snapshot-source-omissions.md) (see [166 asset](./166-asset-pre-snapshot-queue-plan.md)).

Implement the three pre-snapshot additional-fan G-code template placeholder keys directly in `modules/core-modules/machine-gcode-emit` (`vector_scope = "tool"`, Tier A):

| Key | Canonical Type | Default | Canonical Read Site (`OrcaSlicerDocumented` `3e1daccd`) |
|---|---|---|---|
| `additional_fan_full_speed_layer` | `coInts` | `{0}` | `GCode.cpp::update_placeholder_parser_with_variant_params` ONLY |
| `close_additional_fan_first_x_layers` | `coInts` | `{1}` | `GCode.cpp::update_placeholder_parser_with_variant_params` ONLY |
| `first_x_layer_fan_speed` | `coFloats` | `{0.0}` | `GCode.cpp::update_placeholder_parser_with_variant_params` ONLY |

### Constraints & Acceptance

- **Strictly placeholder-only in canonical:** zero hits in `CoolingBuffer.cpp`, `FanMover.cpp`, or GUI. **Do NOT invent a fan schedule in `part-cooling`.** Passes Authoring Rules 1 & 3 under the `#47`/`#43`/`#44` template-placeholder precedent.
- Declare all three keys with canonical bounds (re-verify in `PrintConfig.cpp::init_fff_params`) and `vector_scope = "tool"` (ADR-0075).
- Verify `[key]` and `[key[i]]` substitution in custom G-code templates renders non-default per-tool values; default output stays byte-identical.
- **Rule 8 live differential** against installed `orca-slicer.exe` verifying both custom-template placeholder substitution equality and zero unreferenced `M106` change. (May reuse any vector-indexed placeholder seam built by [173](./173-author-packet-per-filament-nozzle-chamber-temperature.md) or fold at claim time.)

## Answer
