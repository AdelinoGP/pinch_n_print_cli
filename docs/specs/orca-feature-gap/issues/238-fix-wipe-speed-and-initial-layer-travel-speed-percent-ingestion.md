# 238 — Register `wipe_speed` and `initial_layer_travel_speed` as `float_or_percent` so `ConfigIngestor` preserves `%`

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Filed by [182](./182-audit-direct-implemented-tickets-for-canonical-equivalence.md) under Authoring Rule 9 (auditing direct-impl ticket [128](./128-rule-percent-typing-for-config-keys.md); see [182 asset](./182-asset-direct-impl-canonical-equivalence-audit.md) T4).

### Confirmed Divergence (Rule 8 Live Differential, OrcaSlicer 2.5.1 vs `pnp_cli`)

- **Canonical oracle (`OrcaSlicerDocumented` `3e1daccd`):**
  - `PrintConfig.cpp::PrintConfigDef::init_fff_params`: `wipe_speed` is `coFloatOrPercent`, `ratio_over = "travel_speed"`, default **`80%`** (`ConfigOptionFloatOrPercent(80, true)`).
  - `GCode.cpp`: `config.get_abs_value("wipe_speed", travel_speed)` resolves `"50%"` at `travel_speed = 200` to `100 mm/s` (`F6000`).
- **Current port (`crates/slicer-ir/src/feedrate.rs::SPEED_META`, `crates/slicer-config/src/lib.rs::HostChannels::from_live`, `crates/slicer-config/src/ingestion.rs::coerce_value`):**
  - `HostChannels::from_live` registers `wipe_speed` and `initial_layer_travel_speed` with `field_type == "float"` (`SPEED_META` is `None`).
  - `coerce_value`'s `"float"` arm calls `parse_finite_float`, which strips trailing `%` and returns `ConfigValue::Float(50.0)`, **destroying `is_percent`** before `FeedrateConfig::from_raw_config`'s `if value.is_percent` branch ever runs. Default `wipe_speed` is also absolute `80.0` rather than `80%` of `travel_speed`.
- **Live differential (`cube_20x20x4.stl`, `wipe=1`, `travel_speed=200`, `wipe_speed="50%"`):**
  - **OrcaSlicer 2.5.1:** CONFIG_BLOCK `wipe_speed = 50%` (percentage preserved, resolved against `travel_speed`).
  - **Pinch 'n Print:** CONFIG_BLOCK `wipe_speed = 50` (percentage stripped to absolute `50 mm/s`).

### Fix & Acceptance

- Register `wipe_speed` (base `travel_speed`, default `80%`) and `initial_layer_travel_speed` (base `travel_speed`) as `float_or_percent` in `SPEED_META` / `HostChannels::from_live` so `ConfigIngestor::coerce_value` preserves `is_percent` and `FeedrateConfig::from_raw_config` resolves percentage spellings identically to canonical.
- Add end-to-end ingestion + emission tests (`wipe_speed = "50%"` with `travel_speed = 200` → `100 mm/s`, and omitted default `80%` scaling with `travel_speed`) and verify via Rule-8 differential.

## Answer
