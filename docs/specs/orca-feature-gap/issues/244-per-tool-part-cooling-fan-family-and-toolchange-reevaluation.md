# 244 — Per-tool part-cooling fan family and re-evaluation at tool change

Type: task
Status: open
Assignee: —
Blocked by: 171 (resolved; gated by implementation of packet `orca-feature-gaps_54_two-tier-extruder-and-tool-config-model`, which supplies `vector_scope = "tool"` and `config-view.for-tool`; also after packets `orca-feature-gaps_56_…` and `orca-feature-gaps_62_part-cooling-fan-family-and-fan-mover` land)
Map: ../map.md

## Question

Filed by [181](./181-author-packet-cooling-fan-decision-family-and-fanmover.md) under Authoring Rule 9. Facts re-derived 2026-12-07.

Canonical `CoolingBuffer::apply_layer_cooldown` reads every fan key through `EXTRUDER_CONFIG(OPT) = m_config.OPT.get_at(m_current_extruder)`. It re-runs `change_extruder_set_fan(true)` on every `T` change to a different extruder. That restores the base, or applies the new filament's base, mid-layer. Every key is per-filament (`coFloats`/`coInts`/`coBools`):

- `fan_max_speed`, `fan_min_speed`, `fan_cooling_layer_time`, `slow_down_layer_time`;
- `full_fan_speed_layer`, `close_fan_the_first_x_layers`, `reduce_fan_stop_start_freq`;
- `overhang_fan_speed`, `overhang_fan_threshold`, `enable_overhang_bridge_fan`;
- `initial_layer_fan_speed`, `internal_bridge_fan_speed`, `support_material_interface_fan_speed`, `ironing_fan_speed`, `additional_cooling_fan_speed`.

The exceptions are `auxiliary_fan` (`coBool`, printer) and `part_cooling_fan_min_pwm`.

`com.core.part-cooling` reads one scalar-global value per key (ticket 161, packets 56 and 62). A multi-filament print therefore uses tool 0's fan settings throughout, and its fan never re-evaluates at a tool change.

Decide how part-cooling reads per-tool values (`config-view.for-tool`) and where the tool-change re-evaluation is anchored. A `ToolChange` record's `after_entity_index` is one option. Decide how the `m_fan_speed` / `m_current_fan_speed` distinction ports. Then implement. Rule 8 differential: a two-filament model whose second filament has a different `fan_max_speed` and `overhang_fan_speed`, compared against installed `orca-slicer.exe`.

## Answer
