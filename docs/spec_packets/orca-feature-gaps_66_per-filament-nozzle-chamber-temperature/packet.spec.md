---
packet: orca-feature-gaps_66_per-filament-nozzle-chamber-temperature
status: implemented
---

# Per-filament nozzle, chamber, vitrification, and exhaust-fan control

## Goal

Close P92 (ticket [173](../../specs/orca-feature-gap/issues/173-author-packet-per-filament-nozzle-chamber-temperature.md)), including the residual header/footer exhaust-fan keys absorbed from dissolved draft packet `orca-feature-gaps_01_part-cooling-fan-scale-and-cooling-keys`, `chamber_minimal_temperature` folded from [165](../../specs/orca-feature-gap/issues/165-audit-post-snapshot-upstream-additions.md), and the `M191` auxiliary-fan bracket folded from [181](../../specs/orca-feature-gap/issues/181-author-packet-cooling-fan-decision-family-and-fanmover.md). Using the ADR-0075 seams shipped by implemented packet [`orca-feature-gaps_54_two-tier-extruder-and-tool-config-model`](../orca-feature-gaps_54_two-tier-extruder-and-tool-config-model/packet.spec.md), this packet:

1. Declares and wires the 12 new keys (plus updates `nozzle_temperature_initial_layer` to canonical default `200`, max `1500`, `vector_scope = "tool"`) in `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml` with zero declaration-only keys.
2. Emits the canonical first-to-second-layer `GCodeCommand::Temperature` (`M104` / `G10`) transition for every used tool whose `nozzle_temperature` is positive and differs from `nozzle_temperature_initial_layer` inside `DefaultGCodeEmitter::emit_instance` (`crates/slicer-gcode/src/emit.rs`), resetting per object instance in sequential (`by object`) mode.
3. Adds vector-indexed `[key[i]]` placeholder substitution (reusable by [226](../../specs/orca-feature-gap/issues/226-implement-additional-fan-template-placeholders.md)) and canonical derived placeholders (`temperature`, `first_layer_temperature`, `overall_chamber_temperature`, `min_vitrification_temperature`, `during_print_exhaust_fan_speed_num`, plus `old_filament_temp` / `new_filament_temp` at `FilamentChange`) inside `modules/core-modules/machine-gcode-emit/src/lib.rs`.
4. Synthesizes canonical `PrintStart` and `PrintEnd` chamber-temperature (`M191` / `M141`, with `auxiliary_fan` `M106 P2` bracket around `M191` and `custom_gcode_sets_temperature` suppression on `machine_start_gcode`) and exhaust-fan (`M106 P3`) commands in `modules/core-modules/machine-gcode-emit/src/lib.rs`.

## Why

Before packet 54 landed, OrcaSlicer's per-filament thermal vectors collapsed to element 0 during ingestion (`coerce_scalar_list`) and modules had no `ConfigView::for_tool` or `host_services::tool_count()`. Now that packet 54 is implemented:

- The tree still carries only the scalar `nozzle_temperature_initial_layer` key in `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml` (with a pre-existing deviation row `215` vs canonical `200.0` in `docs/15_config_keys_reference.md`). There is no `nozzle_temperature`, no first-to-second-layer `M104` emission, no chamber command (`M191` / `M141`), no vitrification placeholder, no exhaust-fan `M106 P3` emission, and no `[key[i]]` placeholder indexing.
- Leaving `nozzle_temperature_initial_layer` at `215` while adding canonical `nozzle_temperature = 200` would trigger a spurious `M104 T0 S200` on layer 2 of every default slice. Aligning `nozzle_temperature_initial_layer` to canonical `200` (and `max = 1500`) keeps canonical defaults silent (`200 == 200`), matches `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp`, and eliminates the existing `docs/15_config_keys_reference.md` deviation row.
- Draft packet `orca-feature-gaps_01_part-cooling-fan-scale-and-cooling-keys` was dissolved and its four header/footer air-filtration keys routed here by [160](../../specs/orca-feature-gap/issues/160-graduate-phase2-sota-packet-reauthoring-batches.md). Re-reading `OrcaSlicerDocumented/src/libslic3r/GCode.cpp::GCode::_do_export` shows that `activate_air_filtration_during_print` and `activate_air_filtration_on_completion` are both live `coBools` (default `{true}`) in the slicing pipeline — not dead, and no longer obstructed by the old scalar-only model — so this packet **retires the legacy `DIV-A` collapse** and declares both keys directly.
- Ticket [209](../../specs/orca-feature-gap/issues/209-reauthor-prime-tower-stack.md) (Phase 2 prime-tower stack re-authoring) waits on this packet's per-filament temperature seam.
- Under ADR-0075 and `seed_registry_defaults` (`crates/slicer-config/src/resolution.rs`), every key declared in `machine-gcode-emit.toml` automatically lands in `ResolvedConfig.extensions` on `default_resolved_config` and `tool_configs[t]`, reconstructs comma-separated arrays in `CONFIG_BLOCK` via `ConfigSchemaRegistry::config_block_map_with_scopes` (`crates/slicer-config/src/lib.rs`) when `topology.tool_count > 1`, and is whitelisted on `ConfigView::for_tool(t)` inside `machine-gcode-emit`. No new typed `ResolvedConfig` fields, no `HOST_RUNTIME_KEYS` entry, no WIT bump, and no `RegionMapIR` version bump are required.

## Scope

- In:
  - `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`: declare the 12 new keys and update `nozzle_temperature_initial_layer` (13 keys total; full table in Design notes). All shared declarations (`auxiliary_fan`) match canonical `PrintConfig.cpp` and draft packet [`orca-feature-gaps_62_part-cooling-fan-family-and-fan-mover`](../orca-feature-gaps_62_part-cooling-fan-family-and-fan-mover/packet.spec.md).
  - `crates/slicer-gcode/src/emit.rs`: add `DefaultGCodeEmitter::tool_extension_i64` (mirroring `tool_extension_f32`) and emit `GCodeCommand::Temperature { tool, celsius, wait: false }` for every used tool in `rows` at the first-to-second-layer transition (`summary.emitted_rows == 2`, guarded by a per-instance `second_layer_things_done` flag) when `nozzle_temperature > 0 && nozzle_temperature != nozzle_temperature_initial_layer`.
  - `modules/core-modules/machine-gcode-emit/src/lib.rs`:
    - Collect the used-tool set from `GCodeCommand` stream (`Move` / `ToolChange`), falling back to `0..slicer_sdk::host::tool_count()` when the stream carries no `Move` commands (unit-test placeholder fixtures).
    - Vector-indexed placeholder substitution `[key[i]]` (plus scalar `[key]` reading index 0) built from `config.for_tool(t)` for every `vector_scope = "tool"` key declared in `machine-gcode-emit.toml`, extending `PLACEHOLDER_ALIASES` so `[first_layer_temperature[i]]` and `[temperature[i]]` resolve cleanly.
    - Derived placeholders from `GCode::_do_export`: `temperature`, `overall_chamber_temperature`, `min_vitrification_temperature`, `during_print_exhaust_fan_speed_num`, and per-toolchange `old_filament_temp` / `new_filament_temp` at `InjectionSite::FilamentChange`.
    - `PrintStart` chamber emission (`M191 S<max_chamber_temp> ;set chamber_temperature and wait for it to be reached`, bracketed by `M106 P2 S255 ` / `M106 P2 S0 ` when `auxiliary_fan` is `true`, suppressed by `custom_gcode_sets_temperature(&rendered_start, 141, 191, false)`) **before** `machine_start_gcode`.
    - `PrintStart` exhaust-fan emission (`M106 P3 S<trunc(speed / 100.0 * 255)>`) **after** `machine_start_gcode`, gated by `support_air_filtration && any(activate_air_filtration && activate_air_filtration_during_print)`.
    - `PrintEnd` chamber-off (`M141 S0;set chamber_temperature`) **after** `machine_end_gcode` (no `custom_gcode_sets_temperature` check, matching canonical `GCode::_do_export`), followed by `PrintEnd` exhaust-fan emission (`M106 P3 S<trunc(speed / 100.0 * 255)>`), gated by `support_air_filtration && any(activate_air_filtration && activate_air_filtration_on_completion)`.
  - Update the 4 existing test files (plus `docs/15_config_keys_reference.md` regeneration) whose assertions pin the legacy `215` default on `nozzle_temperature_initial_layer`.
  - Rebuild `machine-gcode-emit` guest WASM via `cargo xtask build-guests`.
- Out:
  - `GcodeFlavor::set_temperature` (`crates/slicer-gcode/src/flavor.rs`) token-order / single-extruder `T`-suppression / integer-format / comment reconciliation with `GCodeWriter::set_temperature` (currently pinned to `"M104 T0 S210.5\n"` by `crates/slicer-gcode/tests/gcode_flavor_dialect_tdd.rs::rrf_temperature_uses_g10_and_m116`; Rule 9 deferral ticket draft returned by ticket 173).
  - `single_extruder_multi_material` gating on the 1st-to-2nd-layer transition and non-prime-tower toolchange `M104` (`GCode::process_layer` and `GCode::set_extruder` — `single_extruder_multi_material` is currently only a residual entry in `ORCA_CONFIG_PADDING`, not a live key; Rule 9 deferral ticket draft returned by ticket 173).
  - `ooze_prevention`, `idle_temperature`, `standby_temperature_delta`, `preheat_time`, `preheat_steps`, and `OozePrevention::_get_temp` — owned by ticket [139](../../specs/orca-feature-gap/issues/139-author-packet-p42-ooze-prevention-refiled.md).
  - Wipe-tower interface temperature override (`filament_tower_interface_print_temp`), `wait_for_temp_on_wipe_tower` (`defer_temp_wait` pre-toolchange `M104`), and `toolchange_temp_override` — owned by ticket [209](../../specs/orca-feature-gap/issues/209-reauthor-prime-tower-stack.md).
  - The 3 additional-fan placeholder keys (`additional_fan_full_speed_layer`, `close_additional_fan_first_x_layers`, `first_x_layer_fan_speed`) — owned by ticket [226](../../specs/orca-feature-gap/issues/226-implement-additional-fan-template-placeholders.md) (may reuse this packet's `[key[i]]` substitution seam).
  - The `part-cooling` layer/end-of-print `M106 P2` auxiliary-fan schedule — owned by draft packet [`orca-feature-gaps_62_part-cooling-fan-family-and-fan-mover`](../orca-feature-gaps_62_part-cooling-fan-family-and-fan-mover/packet.spec.md). This packet only co-declares `auxiliary_fan` identically to bracket `M191`.
  - `GCodeProcessorResult::filament_vitrification_temperature` preview/statistics metadata (`GCodeProcessor::apply_config` in `OrcaSlicerDocumented/src/libslic3r/GCode/GCodeProcessor.cpp`) — PnP has no `GCodeProcessor` equivalent (Rule 9 deferral ticket draft returned by ticket 173).
  - Housekeeping outside packet 66's files: `git rm -r docs/spec_packets/orca-feature-gaps_01_part-cooling-fan-scale-and-cooling-keys` and updating `docs/specs/orca-feature-gap/map.md` (retiring `DIV-A` and marking 173 resolved) are executed in the orchestrating commit, not during concurrent authoring.
  - Zero `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`) edits (Authoring Rule 2).

## Depends on

- [`orca-feature-gaps_54_two-tier-extruder-and-tool-config-model`](../orca-feature-gaps_54_two-tier-extruder-and-tool-config-model/packet.spec.md) (`status: implemented`) — supplies `VectorScope::Tool`, `ConfigView::for_tool`, `slicer_sdk::host::tool_count()`, `config_block_map_with_scopes`, and `per_tool_configs_map`.
- Coordination (non-blocking): [`orca-feature-gaps_62_part-cooling-fan-family-and-fan-mover`](../orca-feature-gaps_62_part-cooling-fan-family-and-fan-mover/packet.spec.md) (`status: draft`) must declare `auxiliary_fan` identically (`type = "bool"`, `default = false`, `vector_scope = "none"`) so `assemble_registry` reconciles both declarations cleanly.

## Design notes

<!-- snippet: parity-evidence -->
Parity evidence, per key: cite the canonical consumer (file + function) and describe its behaviour. Pin behaviour with invariant or property tests, or with ported `OrcaSlicerDocumented/tests/fff_print/` assertions (porting header per `docs/ORCASLICER_ATTRIBUTION.md`), never golden G-code. A plumbing key needs the canonical default plus a test that the value reaches its consumer. Behaviour that cannot be verified goes to the human first; only with their sign-off file a `docs/DEVIATION_LOG.md` row.

### Key disposition table (Authoring Rules 1, 3, 6)

Zero declaration-only keys. Every key below is declared in `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml` and verified live in `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` (`max_temp = 1500`):

| Key | Type | Default | Bounds | `vector_scope` | `denied_scopes` | Canonical read site (`OrcaSlicerDocumented`) | Non-default AC |
|---|---|---|---|---|---|---|---|
| `nozzle_temperature` | `int` | `200` | `[0, 1500]` | `"tool"` | `TOOL_CAPABLE` | `GCode.cpp::GCode::process_layer`, `GCode::set_extruder`, `OozePrevention::_get_temp`, `GCode::_do_export`, `GCode::update_placeholder_parser_with_variant_params` | AC-1, AC-2, AC-4 |
| `nozzle_temperature_initial_layer` *(update)* | `int` | `200` *(was 215)* | `[0, 1500]` *(was 300)* | `"tool"` *(new)* | `TOOL_CAPABLE` | Same sites + `first_layer_temperature` alias | AC-1, AC-2, AC-4 |
| `chamber_temperature` | `int` | `0` | `[0, 1500]` | `"tool"` | `TOOL_CAPABLE` | `GCode.cpp::GCode::_do_export` → `GCodeWriter::set_chamber_temperature`; placeholders `chamber_temperature`, `overall_chamber_temperature` | AC-3, AC-5 |
| `chamber_minimal_temperature` *(from 165)* | `int` | `0` | `[0, 1500]` | `"tool"` | `TOOL_CAPABLE` | `GCode.cpp::GCode::_do_export` (placeholder only; tooltip explicitly states it emits no `M141`/`M191`) | AC-3 |
| `temperature_vitrification` | `int` | `100` | none | `"tool"` | `TOOL_CAPABLE` | `GCode.cpp::GCode::_do_export` (`min_vitrification_temperature`); `GCode/GCodeProcessor.cpp::GCodeProcessor::apply_config` | AC-3, AC-6 |
| `activate_chamber_temp_control` | `bool` | `false` | — | `"tool"` | `TOOL_CAPABLE` | `GCode.cpp::GCode::_do_export` (OR across used extruders gating `M191`/`M141`) | AC-5, AC-N2 |
| `support_air_filtration` *(from 01)* | `bool` | `true` | — | `"none"` | `WHOLE_PRINT_ONLY` | `GCode.cpp::GCode::_do_export` (outer master enable for both `M106 P3` writes) | AC-7, AC-N3 |
| `activate_air_filtration` *(from 01)* | `bool` | `false` | — | `"tool"` | `TOOL_CAPABLE` | `GCode.cpp::GCode::_do_export` (per-tool enable for both `M106 P3` writes) | AC-7, AC-N3 |
| `activate_air_filtration_during_print` *(retires `DIV-A`)* | `bool` | `true` | — | `"tool"` | `TOOL_CAPABLE` | `GCode.cpp::GCode::_do_export` (per-tool start `M106 P3` gate) | AC-7 |
| `activate_air_filtration_on_completion` *(retires `DIV-A`)* | `bool` | `true` | — | `"tool"` | `TOOL_CAPABLE` | `GCode.cpp::GCode::_do_export` (per-tool end `M106 P3` gate) | AC-7 |
| `during_print_exhaust_fan_speed` *(from 01)* | `int` | `60` | `[0, 100]` | `"tool"` | `TOOL_CAPABLE` | `GCode.cpp::GCode::_do_export` → `GCodeWriter::set_exhaust_fan`; placeholder `during_print_exhaust_fan_speed_num` | AC-3, AC-7 |
| `complete_print_exhaust_fan_speed` *(from 01)* | `int` | `80` | `[0, 100]` | `"tool"` | `TOOL_CAPABLE` | `GCode.cpp::GCode::_do_export` → `GCodeWriter::set_exhaust_fan` | AC-7 |
| `auxiliary_fan` *(shared with 62, from 181)* | `bool` | `false` | — | `"none"` | `WHOLE_PRINT_ONLY` | `GCodeWriter.cpp::GCodeWriter::set_chamber_temperature` (`M106 P2 S255` / `S0` bracket around `M191`) | AC-5, AC-8 |

Where `TOOL_CAPABLE` in manifest TOML is `["object", "layer_range", "modifier", "paint_semantic"]` and `WHOLE_PRINT_ONLY` is `["object", "layer_range", "modifier", "paint_semantic", "extruder", "tool"]`.

Note on `DIV-A` retirement: ticket 173 asked whether `DIV-A` stays or revisits `activate_air_filtration_during_print` / `activate_air_filtration_on_completion`. Both are live `coBools` (`{true}`) read in `GCode.cpp::GCode::_do_export` and listed in `filament_options_with_variant` in `PrintConfig.cpp`. With ADR-0075's `vector_scope = "tool"` already shipped, collapsing them would lose canonical start-vs-end per-filament control for zero savings. This packet declares and wires both, retiring `DIV-A`.

### Owner & seam rationale (Authoring Rule 4)

- **Hotend 1st→2nd-layer transition → `DefaultGCodeEmitter::emit_instance` (`crates/slicer-gcode/src/emit.rs`):** `machine-gcode-emit` runs at `PostPass::GCodePostProcess` *after* `DefaultGCodeEmitter` produces `GCodeIR` and cannot safely reconstruct which entity belongs to which tool across arbitrary `by object` partitions or layer-boundary resets without duplicating emitter state. `DefaultGCodeEmitter` already owns `self.tool_configs`, `EmitState`, `summary.emitted_rows`, and `GCodeCommand::Temperature` (following the `tool_extension_f32` precedent for `z_hop` / `retraction_length` / `retraction_speed`). Adding `tool_extension_i64(&self, tool: u32, key: &str) -> Option<i64>` reads `self.tool_configs.get(&tool).and_then(|c| c.extensions.get(key))` with fallback to `self.resolved_config.extensions.get(key)` (accepting `ConfigValue::Int`).
  - Collect `used_tools: BTreeSet<u32>` from `rows` (`entity.tool_index` across all entities of this instance — matching canonical `m_writer.extruders()`).
  - Track `let mut second_layer_things_done = false;` local to `emit_instance` (so sequential `by object` prints automatically reset it for each object instance, matching `GCode::_do_export`'s `m_second_layer_things_done = false`).
  - Immediately after pushing `;LAYER_CHANGE` / `;Z:` / `;HEIGHT:` on the second non-empty layer row (`summary.emitted_rows == 2 && !second_layer_things_done`):
    - For each `tool` in `&used_tools`:
      - If `let (Some(temp), Some(init_temp)) = (self.tool_extension_i64(tool, "nozzle_temperature"), self.tool_extension_i64(tool, "nozzle_temperature_initial_layer"))` and `temp > 0 && temp != init_temp`:
        - Push `GCodeCommand::Temperature { tool, celsius: temp as f32, wait: false }`.
    - Set `second_layer_things_done = true;`.
  - When a unit test constructs `DefaultGCodeEmitter` without loading `machine-gcode-emit.toml` (so neither key is in `extensions`), `tool_extension_i64` returns `None` and zero `Temperature` commands are emitted. When defaults are seeded (`200` and `200`), `temp != init_temp` is `false` and zero `Temperature` commands are emitted.
  - Known divergence (Rule 9 deferral ticket draft): `single_extruder_multi_material` and `ooze_prevention` non-current-extruder skipping are deferred until those keys are live (`ooze_prevention` → ticket 139); `GcodeFlavor::set_temperature` emits `M104 T<tool> S<celsius>` rather than canonical `M104 S<int> T<tool> ; set nozzle temperature` (single-extruder `T` suppression deferred).
- **Chamber, vitrification, exhaust-fan, and placeholders → `modules/core-modules/machine-gcode-emit`:** owns `InjectionSite::PrintStart`, `InjectionSite::FilamentChange`, `InjectionSite::PrintEnd`, `custom_gcode_sets_temperature`, `PLACEHOLDER_ALIASES`, and `substitute_placeholders`.
  - **Used-tool set:** walk `commands` tracking `current_tool = 0u32`; on every `GCodeCommand::Move`, insert `current_tool` into `used_tools: BTreeSet<u32>`; on every `GCodeCommand::ToolChange { to, .. }`, set `current_tool = *to`. If `used_tools` is empty (no `Move` commands — e.g. empty unit-test stream), fall back to `0..slicer_sdk::host::tool_count()`.
  - **Per-tool value helper:** `tool_config_value(config, tool, key)` checks `config.for_tool(tool).and_then(|v| v.get(key))`, falling back to root `config.get(key)` (so tests calling `ConfigView::from_map` without child `tool_views` still resolve index 0 cleanly).
  - **Vector-indexed placeholder seam (reusable by ticket 226):** build `vector_lookup: HashMap<String, Vec<String>>` across `0..slicer_sdk::host::tool_count()` for every declared `vector_scope = "tool"` key (plus derived vector keys `temperature`, `first_layer_temperature`, and `during_print_exhaust_fan_speed_num`). In `substitute_placeholders`, when a bracketed token matches `name[idx]` where `idx` parses as `usize`:
    - Look up `vector_lookup.get(name).and_then(|vals| vals.get(idx))`.
    - On hit, substitute `val`. On miss (unknown vector or out-of-bounds index), leave verbatim and record in `unresolved` (matching the existing warn-and-pass contract).
    - Scalar `[name]` continues checking `lookup` (where `base_lookup` holds index 0, preserving `empty_list_config_key_passes_through_verbatim`).
  - **Derived scalar placeholders:**
    - `overall_chamber_temperature`: `used_tools.iter().map(|&t| chamber_temp(t)).max().unwrap_or(0)` (matches canonical `auto max_chamber_temp = 0; max = std::max(...)`).
    - `min_vitrification_temperature`: `used_tools.iter().filter_map(|&t| vitrification_temp(t)).min().unwrap_or(i32::MAX as i64)` (matches canonical `int min_temperature_vitrification = INT_MAX; min = std::min(...)`).
    - `during_print_exhaust_fan_speed_num`: vector of `exhaust_fan_pwm(speed_t)` across `0..tool_count()`.
    - At `InjectionSite::FilamentChange`: bind `old_filament_temp` and `new_filament_temp` using `on_first_layer = ctx.layer_num <= 1` (`nozzle_temperature_initial_layer(t)` on first layer or when `nozzle_temperature(t) == 0`, else `nozzle_temperature(t)`).
  - **Exact canonical exhaust-fan PWM formula (`GCodeWriter::set_exhaust_fan`):**
    ```rust
    /// Canonical `GCodeWriter::set_exhaust_fan`: `(int)(speed / 100.0 * 255)`.
    /// Truncates toward zero — distinct from `set_fan`'s `255.5` bias (at 98%:
    /// `trunc(98.0 / 100.0 * 255.0) = 249`, whereas `trunc(255.5 * 98 / 100) = 250`).
    fn exhaust_fan_pwm(percent: i64) -> i64 {
        (percent as f64 / 100.0 * 255.0) as i64
    }
    ```
  - **Exact emission order (`GCode.cpp::GCode::_do_export`):**
    1. `PrintStart`, **before** rendered `machine_start_gcode`: if `activate_chamber_temp_control_any && max_chamber_temp > 0 && !custom_gcode_sets_temperature(&rendered_start, 141, 191, false)`:
       - if `auxiliary_fan`: push `"M106 P2 S255 "`
       - push `format!("M191 S{max_chamber_temp} ;set chamber_temperature and wait for it to be reached")`
       - if `auxiliary_fan`: push `"M106 P2 S0 "`
    2. `PrintStart`: push rendered `machine_start_gcode` (if non-empty after trim).
    3. `PrintStart`, **after** rendered `machine_start_gcode`: if `support_air_filtration` and any used tool has `activate_air_filtration(t) && activate_air_filtration_during_print(t)`, let `speed` be the max `during_print_exhaust_fan_speed(t)` over those matching tools and push `format!("M106 P3 S{} ; {} ", exhaust_fan_pwm(speed), if speed == 0 { "disable exhaust fan" } else { "enable exhaust fan" })`.
    4. Forward command walk (unchanged except `old_filament_temp` / `new_filament_temp` at `FilamentChange`).
    5. `PrintEnd`: push rendered `machine_end_gcode` (if non-empty after trim).
    6. `PrintEnd`, **after** rendered `machine_end_gcode`: if `activate_chamber_temp_control_any && max_chamber_temp > 0`, push `"M141 S0;set chamber_temperature"` (canonical does **not** run `custom_gcode_sets_temperature` on `machine_end_gcode`).
    7. `PrintEnd`, **after** `M141 S0`: if `support_air_filtration` and any used tool has `activate_air_filtration(t) && activate_air_filtration_on_completion(t)`, let `speed` be the max `complete_print_exhaust_fan_speed(t)` over those matching tools and push `format!("M106 P3 S{} ; {} ", exhaust_fan_pwm(speed), if speed == 0 { "disable exhaust fan" } else { "enable exhaust fan" })`.
  - Note: canonical `GCode::_do_export` writes `M106 P2 S255 \n` and `M106 P2 S0 \n` with a trailing space (`GCodeWriter::set_chamber_temperature`) and `M141 S0;set chamber_temperature\n` with no space before `;`. Note also `GCodeWriter::set_exhaust_fan` omits comments only when `GCodeWriter::full_gcode_comment` is false; this port emits the full comment unconditionally.

<!-- snippet: wasm-staleness -->
- Feeds guest WASM: run `cargo xtask build-guests --check` after edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness).

<!-- snippet: orca-delegation -->
## OrcaSlicer references

Read from `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` by file + function name (never line numbers):

- `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` `init_fff_params` / `filament_options_with_variant`: defines `max_temp = 1500` and all 13 keys (`activate_air_filtration`, `activate_air_filtration_during_print`, `activate_air_filtration_on_completion`, `during_print_exhaust_fan_speed`, `complete_print_exhaust_fan_speed`, `temperature_vitrification`, `nozzle_temperature_initial_layer`, `auxiliary_fan`, `support_air_filtration`, `activate_chamber_temp_control`, `chamber_temperature`, `chamber_minimal_temperature`, `nozzle_temperature`).
- `OrcaSlicerDocumented/src/libslic3r/GCode.cpp` `GCode::_do_export`: `activate_chamber_temp_control` OR, `max_chamber_temp` max, `min_temperature_vitrification` min, `chamber_temperature` / `overall_chamber_temperature` / `chamber_minimal_temperature` / `min_vitrification_temperature` / `temperature` / `first_layer_temperature` / `during_print_exhaust_fan_speed_num` placeholders, `M191` pre-start emission with `custom_gcode_sets_temperature(machine_start_gcode, 141, 191, false, temp_out)`, start-of-print and end-of-print `support_air_filtration` / `activate_air_filtration*` / `set_exhaust_fan` reductions, end-of-print `set_chamber_temperature(0, false)` without template suppression, and per-object `m_second_layer_things_done = false`.
- `OrcaSlicerDocumented/src/libslic3r/GCode.cpp` `GCode::process_layer`: 1st-to-2nd-layer transition loop (`temperature > 0 && temperature != nozzle_temperature_initial_layer`), skipping non-current extruders only under `single_extruder_multi_material || m_ooze_prevention.enable`.
- `OrcaSlicerDocumented/src/libslic3r/GCode.cpp` `GCode::set_extruder` & `WipeTowerIntegration::append_tcr`: `new_filament_temp` / `old_filament_temp` computation (`on_first_layer()` or `abs(print_z) < EPSILON` selects initial-layer temperature); direct `set_temperature` only under `defer_temp_wait` or `single_extruder_multi_material && !enable_prime_tower`.
- `OrcaSlicerDocumented/src/libslic3r/GCode.cpp` `GCode::update_placeholder_parser_with_variant_params`: `nozzle_temperature`, `nozzle_temperature_initial_layer`, and legacy alias `first_layer_temperature`.
- `OrcaSlicerDocumented/src/libslic3r/GCode.cpp` `OozePrevention::_get_temp`: `nozzle_temperature == 0` falls back to `nozzle_temperature_initial_layer`.
- `OrcaSlicerDocumented/src/libslic3r/GCodeWriter.cpp` `GCodeWriter::set_chamber_temperature`: `M106 P2 S255` / `M191 S<t>` / `M106 P2 S0` when `config.auxiliary_fan` is true; `M141 S<t>` when `wait == false`.
- `OrcaSlicerDocumented/src/libslic3r/GCodeWriter.cpp` `GCodeWriter::set_exhaust_fan`: `M106 P3 S<(int)(speed / 100.0 * 255)>`.
- `OrcaSlicerDocumented/src/libslic3r/GCode/GCodeProcessor.cpp` `GCodeProcessor::apply_config`: populates `m_result.filament_vitrification_temperature[i] = static_cast<float>(config.temperature_vitrification.get_at(i))` (deferred — no `GCodeProcessor` equivalent in-tree).

## Acceptance criteria

All tests follow `docs/22_test_quality.md`: independent hand-derived expectations, no self-referential oracles, no vacuous loops, no silent skips, and test comments naming the canonical oracle function.

- **AC-1** Manifest schema guard. `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml` declares all 13 keys from the Design notes table with exact `type`, `default`, `min`, `max`, `vector_scope`, and `denied_scopes` (`nozzle_temperature_initial_layer` updated to `default = 200`, `max = 1500`, `vector_scope = "tool"`). `cargo test -p machine-gcode-emit --test thermal_and_exhaust_config_schema_tdd`
- **AC-2** First-to-second-layer `nozzle_temperature` transition in `DefaultGCodeEmitter`.
  - Default silence: with `nozzle_temperature = 200` and `nozzle_temperature_initial_layer = 200` on a 3-layer slice, zero `GCodeCommand::Temperature` commands are emitted.
  - Single-tool non-default: with `nozzle_temperature = 220` and `nozzle_temperature_initial_layer = 200`, exactly one `GCodeCommand::Temperature { tool: 0, celsius: 220.0, wait: false }` is emitted on layer 2 (after `;HEIGHT:`, before layer 2's moves).
  - Zero-sentinel silence: with `nozzle_temperature = 0` and `nozzle_temperature_initial_layer = 200`, zero `Temperature` commands are emitted (`temperature > 0` guard).
  - Multi-tool per-tool transition: with `tool_configs[0]` `(init=200, other=215)` and `tool_configs[1]` `(init=230, other=230)`, both tools used in `rows`, only tool 0 emits `Temperature { tool: 0, celsius: 215.0, wait: false }`; unused tool 2 in `tool_configs` with `(init=200, other=250)` emits nothing.
  - By-object reset: in a 2-object sequential print where each object has 2 layers and `nozzle_temperature = 220 != 200`, each object instance emits `Temperature { tool: 0, celsius: 220.0, wait: false }` on its own second layer (2 total).
  - `cargo test -p slicer-gcode --test gcode_emit_tdd -- second_layer_nozzle_temperature` and `cargo test -p slicer-gcode --test by_object_emission_tdd -- second_layer_temperature_resets_per_object`
- **AC-3** Vector-indexed `[key[i]]` and derived placeholders in `machine-gcode-emit`.
  - With `ToolTopology { tool_count: 2, extruder_count: 1, .. }` and per-tool `ConfigView`s carrying `nozzle_temperature = (210, 240)`, `nozzle_temperature_initial_layer = (205, 235)`, `chamber_temperature = (35, 55)`, `chamber_minimal_temperature = (25, 45)`, `temperature_vitrification = (60, 90)`, `during_print_exhaust_fan_speed = (40, 98)`:
    - `[nozzle_temperature]` → `210`, `[nozzle_temperature[1]]` → `240`, `[temperature[1]]` → `240`, `[first_layer_temperature[1]]` → `235`.
    - `[chamber_temperature[0]]` → `35`, `[chamber_temperature[1]]` → `55`, `[overall_chamber_temperature]` → `55`.
    - `[chamber_minimal_temperature]` → `25`, `[chamber_minimal_temperature[1]]` → `45` (and emits no `M141`/`M191` by itself).
    - `[min_vitrification_temperature]` → `60` (and changing tool 0 to `110` shifts it to `90`).
    - `[during_print_exhaust_fan_speed_num[0]]` → `102`, `[during_print_exhaust_fan_speed_num[1]]` → `249` (`trunc(98.0 / 100.0 * 255.0)`, proving truncation without the `255.5` bias).
  - Out-of-bounds `[nozzle_temperature[5]]` passes through verbatim with one aggregated warning (no panic, no empty substitution).
  - `cargo test -p machine-gcode-emit --test thermal_and_exhaust_emission_tdd -- vector_and_derived_placeholders`
- **AC-4** Toolchange `[old_filament_temp]` / `[new_filament_temp]` placeholders at `InjectionSite::FilamentChange`.
  - On layer 1 (`layer_num == 1`, `on_first_layer`), `change_filament_gcode = "; [old_filament_temp]->[new_filament_temp]"` renders initial-layer temperatures (`205->235`).
  - On layer 2 (`layer_num == 2`), it renders other-layer temperatures (`210->240`).
  - When tool 1 has `nozzle_temperature = 0`, layer 2 falls back to tool 1's `nozzle_temperature_initial_layer` (`235`).
  - `cargo test -p machine-gcode-emit --test thermal_and_exhaust_emission_tdd -- toolchange_filament_temp_placeholders`
- **AC-5** Chamber temperature emission, `auxiliary_fan` bracket, and `M191` suppression.
  - With `activate_chamber_temp_control = [false, true]` and `chamber_temperature = [30, 50]` on a stream using tools 0 and 1: emits `M191 S50 ;set chamber_temperature and wait for it to be reached` **before** rendered `machine_start_gcode`, and `M141 S0;set chamber_temperature` **after** rendered `machine_end_gcode` (and before end `M106 P3`).
  - With `auxiliary_fan = true`: emits `M106 P2 S255 ` immediately before `M191 S50` and `M106 P2 S0 ` immediately after `M191 S50` (and no `P2` lines around `M141 S0` at print end). With `auxiliary_fan = false`, zero `P2` lines appear.
  - With `machine_start_gcode` containing `M191 S45`: synthesized `M191` is suppressed while end-of-print `M141 S0` is **still emitted** (canonical `_do_export` checks `custom_gcode_sets_temperature` on start only).
  - Unused-tool guard: when tool 1 is configured with `activate_chamber_temp_control = true, chamber_temperature = 50` but the command stream has moves only on tool 0 (no `ToolChange` to 1), zero `M191`/`M141` lines are emitted.
  - `cargo test -p machine-gcode-emit --test thermal_and_exhaust_emission_tdd -- chamber_emission_bracket_and_suppression`
- **AC-6** `temperature_vitrification` end-to-end min over used tools only.
  - Configured tools `(60, 100)`: when both are used, `[min_vitrification_temperature]` → `60`. When only tool 1 is used (stream switches to tool 1 before any `Move`), `[min_vitrification_temperature]` → `100`.
  - `cargo test -p machine-gcode-emit --test thermal_and_exhaust_emission_tdd -- vitrification_uses_active_tools_only`
- **AC-7** Exhaust-fan emission (`M106 P3`) and `DIV-A` retirement.
  - `support_air_filtration = true`, `activate_air_filtration = [true, true]`, `activate_air_filtration_during_print = [true, false]`, `activate_air_filtration_on_completion = [false, true]`, `during_print_exhaust_fan_speed = [90, 98]`, `complete_print_exhaust_fan_speed = [40, 98]` (both tools used):
    - After `machine_start_gcode`: emits `M106 P3 S229` (`trunc(90.0 / 100.0 * 255.0) = 229`, NOT `230` rounding, and ignoring tool 1's `98` because `activate_air_filtration_during_print[1]` is `false`).
    - After `machine_end_gcode` and `M141 S0`: emits `M106 P3 S249` (`trunc(98.0 / 100.0 * 255.0) = 249`, NOT `250` from `255.5` bias, and ignoring tool 0 because `activate_air_filtration_on_completion[0]` is `false`).
  - `cargo test -p machine-gcode-emit --test thermal_and_exhaust_emission_tdd -- exhaust_fan_per_tool_gates_and_truncation`
- **AC-8** Shared `auxiliary_fan` registry check. Loading `machine-gcode-emit.toml` alongside a manifest entry declaring `auxiliary_fan` with identical `type = "bool"`, `default = false`, `vector_scope = "none"` succeeds cleanly in `assemble_registry`. `cargo test -p slicer-config --test registry_assembly_tdd -- shared_auxiliary_fan_reconciles`
- **AC-9** Full `run_slice` + `CONFIG_BLOCK` + guest WASM parity. On a 2-tool slice through the rebuilt `machine-gcode-emit.wasm` with array inputs `nozzle_temperature = ["210", "235"]`, `chamber_temperature = ["0", "45"]`, `activate_chamber_temp_control = ["false", "true"]`, `activate_air_filtration = ["true", "false"]`, `during_print_exhaust_fan_speed = ["40", "80"]`:
  - `M191 S45` precedes start G-code, `M106 P3 S102` follows start G-code, `M104` fires for each used tool differing from `200` on layer 2, and `M141 S0` precedes no trailing `P3` (when `on_completion` is `false`).
  - `CONFIG_BLOCK` contains comma-separated `; nozzle_temperature = 210,235` and `; chamber_temperature = 0,45` (via `config_block_map_with_scopes`).
  - Single-tool default slice stays silent on `M104`, `M191`, `M141`, `M106 P2`, and `M106 P3`.
  - `cargo test -p slicer-runtime --test integration -- machine_start_end_gcode_emission_tdd`
- **AC-N1** Type, bounds, and scope rejections. Out-of-range `nozzle_temperature = 1501`, `during_print_exhaust_fan_speed = 101`, non-bool `activate_chamber_temp_control = "yes"`, and `tool_config:0:support_air_filtration = false` (denied scope) fail validation with typed errors naming the key. `cargo test -p machine-gcode-emit --test thermal_and_exhaust_config_schema_tdd` and `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd::p92_thermal_and_exhaust_bounds`
- **AC-N2** Chamber zero-temp guard. `activate_chamber_temp_control = true` with `chamber_temperature = 0` emits zero `M191` and zero `M141` lines at either end. `cargo test -p machine-gcode-emit --test thermal_and_exhaust_emission_tdd -- chamber_zero_temp_emits_nothing`
- **AC-N3** Exhaust master-enable and per-tool-enable silences. Either `support_air_filtration = false` or `activate_air_filtration = false` (on all used tools) emits zero `M106 P3` lines regardless of fan speeds. `cargo test -p machine-gcode-emit --test thermal_and_exhaust_emission_tdd -- exhaust_gates_silence_both_ends`

## Verification

Capture every `cargo test` run with `2>&1 | tee target/test-output.log` (AGENTS.md §Test Discipline).

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-fmt`
- `cargo xtask check-test-quality --report`
- `cargo xtask gen-config-docs --check`
- `cargo xtask build-guests --check` (rebuild with `cargo xtask build-guests` after editing `machine-gcode-emit`, then confirm exit `0`)
- `cargo test -p machine-gcode-emit 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-gcode --test gcode_emit_tdd --test by_object_emission_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-config --test registry_assembly_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test integration -- machine_start_end_gcode_emission_tdd gcode_header_thumbnail_config_blocks_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test contract -- integrated_parity_machine_gcode_emit 2>&1 | tee target/test-output.log`
- **Rule 8 live differential** against installed `C:\Program Files\OrcaSlicer\orca-slicer.exe` (presets from `target/orca-vendor`), executed at `/swarm` closure per `implementation-plan.md` Step 6.

## Docs impact

- `docs/15_config_keys_reference.md`: regenerate via `cargo xtask gen-config-docs` (adds all 12 new keys under `machine-gcode-emit` and removes the pre-existing `nozzle_temperature_initial_layer` `215` vs `200.0` deviation row). Check: `cargo xtask gen-config-docs --check && rg -q 'chamber_minimal_temperature' docs/15_config_keys_reference.md && rg -q 'temperature_vitrification' docs/15_config_keys_reference.md`
- `docs/specs/orca-feature-gap/map.md` (orchestrator commit, outside concurrent authoring): retire `DIV-A` in `## Out of scope`, record ticket `173` resolved, and note ticket `209` unblocked.

## Implementation closure record (2026-12-27)

Implemented on branch `pkt/66-per-filament-nozzle-chamber-temperature`.

### Files changed

- `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`: declared the 12 new keys and aligned `nozzle_temperature_initial_layer` to canonical `200 / [0, 1500] / vector_scope = "tool" / TOOL_CAPABLE`.
- `modules/core-modules/machine-gcode-emit/src/lib.rs`: used-tool tracking, `[key[i]]` vector placeholders, derived scalars (`overall_chamber_temperature`, `min_vitrification_temperature`, `temperature` / `first_layer_temperature`, `during_print_exhaust_fan_speed_num`), toolchange `old_filament_temp` / `new_filament_temp`, `PrintStart` chamber (`M191` + `auxiliary_fan` bracket + `custom_gcode_sets_temperature` suppression) and `PrintStart`/`PrintEnd` exhaust (`M106 P3`), and `PrintEnd` chamber-off (`M141 S0`).
- `crates/slicer-gcode/src/emit.rs`: `DefaultGCodeEmitter::tool_extension_i64`, used-tool collection from instance rows, per-instance `second_layer_things_done`, and the layer-2 `GCodeCommand::Temperature` transition.
- `crates/slicer-gcode/src/serialize.rs`: Rule 8 D10 parity fix — `ConfigValue::List` of `Bool` now serializes in `CONFIG_BLOCK` with comma separators (`0,1`) matching canonical `ConfigOptionBoolsTempl::serialize` / installed OrcaSlicer 2.5.1 (previously `;`-joined). New unit test `config_block_joins_bool_list_values_with_commas`.
- Tests:
  - `modules/core-modules/machine-gcode-emit/tests/thermal_and_exhaust_config_schema_tdd.rs` (new, AC-1 / AC-N1 schema)
  - `modules/core-modules/machine-gcode-emit/tests/thermal_and_exhaust_emission_tdd.rs` (new, AC-3..AC-7, AC-N2, AC-N3)
  - `modules/core-modules/machine-gcode-emit/tests/machine_gcode_emit_tdd.rs`, `by_object_transition_tdd.rs`, `src/property_tests.rs`: legacy `215` default fixtures aligned to canonical `200`.
  - `crates/slicer-gcode/tests/gcode_emit_tdd.rs`: four `second_layer_nozzle_temperature_*` tests (AC-2).
  - `crates/slicer-gcode/tests/by_object_emission_tdd.rs`: `second_layer_temperature_resets_per_object` (AC-2).
  - `crates/slicer-config/tests/registry_assembly_tdd.rs`: `shared_auxiliary_fan_reconciles` (AC-8).
  - `crates/slicer-scheduler/tests/integration/config_bounds_enforcement_tdd.rs`: `p92_thermal_and_exhaust_bounds` (AC-N1).
  - `crates/slicer-runtime/tests/integration/machine_start_end_gcode_emission_tdd.rs`: `two_tool_thermal_chamber_and_exhaust_end_to_end` and `single_tool_default_slice_stays_silent_on_p92_commands` (AC-9); legacy `215` expectations aligned to `200`.
  - `crates/slicer-runtime/tests/contract/integrated_parity_machine_gcode_emit_tdd.rs` and `crates/slicer-runtime/tests/e2e/by_object_emission_e2e_tdd.rs`: legacy `215` expectations aligned to `200`.
- `docs/15_config_keys_reference.md`: regenerated via `cargo xtask gen-config-docs` (480 module keys, 82 host keys, 33 Orca deviations; the `nozzle_temperature_initial_layer` `215` vs `200.0` deviation row is gone and all 12 new keys appear under `machine-gcode-emit`).

### Deviations from the authored plan

- **AC-N1 non-bool fixture:** installed repo validation intentionally accepts canonical CLI bool spellings (`"yes"`/`"no"`/`"on"`/`"off"`/`"1"`/`"0"` via `cli_bool_spelling` in `slicer_ir::slice_ir`, and `validate_extension` in `slicer_config`), so `activate_chamber_temp_control = "yes"` normalizes to a valid bool rather than failing. `p92_thermal_and_exhaust_bounds` therefore exercises the rejection with a value outside that documented roster (`"maybe"`), while still asserting the key-naming `TypeMismatch`. No validation behavior was weakened.
- **Rule 8 D10 bool-vector `CONFIG_BLOCK` separator:** fixed in `crates/slicer-gcode/src/serialize.rs` as noted above; the closed tree matches OrcaSlicer's `; activate_chamber_temp_control = 0,1` representation.
- **Rule 9 deferral drafts:** returned unnumbered below; no numbered issue files created.

### Verification results (closing tree)

- `cargo build --workspace` — exit 0.
- `cargo check --workspace --all-targets` — exit 0.
- `cargo clippy --workspace --all-targets -- -D warnings` — exit 0.
- `cargo xtask check-literals` — exit 0 (`0 violation(s) in 0 file(s)`).
- `cargo xtask check-fmt` — exit 0 (`80 package(s) clean`).
- `cargo xtask check-test-quality` — exit 0 (`0 finding(s) in 0 file(s)`).
- `cargo xtask gen-config-docs --check` — exit 0 (`OK: doc 15 generated sections current`); `rg -q chamber_minimal_temperature` and `rg -q temperature_vitrification` both match `docs/15_config_keys_reference.md`.
- `cargo xtask build-guests --sync-locks && cargo xtask build-guests && cargo xtask build-guests --check` — all exit 0 (lockfiles synced; guests rebuilt; final check fresh).
- `cargo test -p machine-gcode-emit` — all green: `by_object_transition_tdd` 9, `flush_keys_config_schema_tdd` 2, `machine_gcode_emit_tdd` 39, `manual_filament_change_config_schema_tdd` 1, `pressure_advance_config_schema_tdd` 2, `slicer_module_binding_tdd` 1, `thermal_and_exhaust_config_schema_tdd` 3, `thermal_and_exhaust_emission_tdd` 10; 0 failed.
- `cargo test -p slicer-gcode --test gcode_emit_tdd --test by_object_emission_tdd` — 47 + 21 passed; `cargo test -p slicer-gcode --lib -- config_block_joins_bool_list_values_with_commas` — 1 passed.
- `cargo test -p slicer-config --test registry_assembly_tdd` — 29 passed.
- `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd` — 36 passed.
- `cargo test -p slicer-runtime --test integration -- machine_start_end_gcode_emission_tdd gcode_header_thumbnail_config_blocks_tdd` — 47 passed (21 + 26), including AC-9.
- `cargo test -p slicer-runtime --test contract -- integrated_parity_machine_gcode_emit` — 1 passed.
- `cargo test -p slicer-runtime --test e2e -- by_object_emission_e2e_tdd` — 5 passed.

### Rule 8 live differential

- OrcaSlicer: installed `C:\Program Files\OrcaSlicer\orca-slicer.exe`, artifact header `; generated by OrcaSlicer 2.5.1`.
- Presets: `target/orca-vendor` materialized by `prepare_orca_vendor.ps1` (`Bambu Lab X1 Carbon 0.4 nozzle.json`, `0.20mm Standard @BBL X1C.json`, `Bambu PLA Basic @BBL X1C.json`). For deterministic per-filament values, two scratch filament presets (`P92 Filament A/B`) derived from `Bambu PLA Basic @BBL X1C.json` were registered in the scratch `target/orca-vendor/BBL.json` bundle.
- Models: `target/scratch/orca-diff-66/models/cube20.stl` (20×20×10 mm synthetic cube, single-tool D1–D9) and `target/scratch/orca-diff-66/models/two_tool.3mf` (two 10 mm synthetic cubes, sidecar `extruder` 1/2, multi-tool D10; generated by `make_two_tool_3mf.py`).
- Driver/evidence: `target/scratch/orca-diff-66/run_diff66.py`, `diff66_results.json`, `diff66_summary.md`, per-case `out/orca_*` and `out/port_*` outputs.
- Orca command shape: `orca-slicer.exe --slice 0 --load-settings <machine>;<process> --load-filaments <filament A[;B]> --arrange 0 --enable-prime-tower=0 --auxiliary-fan=<0|1> --additional-cooling-fan-speed 0 --machine-start-gcode <template> --machine-end-gcode END --change-filament-gcode CHANGE [per-case overrides] --outputdir <dir> <model>`.
- Port command shape: `target/debug/pnp_cli.exe slice --model <model> --module-dir modules/core-modules --no-default-module-paths --config <per-case JSON> --output <out.gcode> --no-progress-events` with matching thermal/start/end values and `additional_cooling_fan_speed = 0`.
- Both engines used `filament_start_gcode = FSTART` / `filament_end_gcode = FEND` to remove vendor-boilerplate fan lines from comparison; neither changes any of the 13 keys under test.

| Case | CLI / preset overrides | OrcaSlicer 2.5.1 | Port | Verdict |
|---|---|---|---|---|
| D1 default (200/200) | shared baseline, `auxiliary_fan=0`, `activate_chamber_temp_control=0` | zero layer-2 `M104`; no `M191`/`M141`; no `M106 P2`/`P3` | same | Match |
| D2 `nozzle_temperature=220` (init 200) | same | one layer-2 `M104 S220 ; set nozzle temperature` | one layer-2 `M104 T0 S220` | Match on value/position; formatting/comment divergence is the deferred `GcodeFlavor::set_temperature` Rule 9 item |
| D3 `nozzle_temperature=0` (init 200) | same | zero layer-2 `M104` (`> 0` guard) | zero layer-2 `M104` | Match |
| D4 chamber 50 | `activate_chamber_temp_control=1`, `chamber_temperature=50` | `M191 S50 ;set chamber_temperature and wait for it to be reached` before `START`; `M141 S0;set chamber_temperature` after `END` | identical lines and order | Match |
| D5 D4 + auxiliary fan | `auxiliary_fan=1` | `M106 P2 S255` immediately before `M191 S50`; `M106 P2 S0` immediately after; no `P2` around end `M141 S0` | identical bracket and adjacency; no `P2` around `M141 S0` | Match (extra standalone `P2 S0` part-cooling lines are outside the chamber bracket on both engines) |
| D6 D4 + start template `M191 S45` | `machine_start_gcode=M191 S45` | synthesized `M191 S50` suppressed; end `M141 S0` still emitted | same | Match |
| D7 air filtration | `activate_air_filtration=1`, `during_print_exhaust_fan_speed=90`, `complete_print_exhaust_fan_speed=98` | `M106 P3 S229` after `START`; `M106 P3 S249` after `END` | `M106 P3 S229 ; enable exhaust fan` after `START`; `M106 P3 S249 ; enable exhaust fan` after `END` | Match on numeric PWM/order (229/249 prove truncation); comment-text difference is the packet's recorded `full_gcode_comment` divergence |
| D8 D7 + during-print off | `activate_air_filtration_during_print=0` | no start `M106 P3`; end `M106 P3 S249` emitted | same | Match |
| D9 placeholder template | `P92 CM=[chamber_minimal_temperature] OC=[overall_chamber_temperature] MV=[min_vitrification_temperature] EX=[during_print_exhaust_fan_speed_num]` with CM 33, chamber 50, vitrification 60, speed 40 | `P92 CM=33 OC=50 MV=60 EX=102` | `P92 CM=33 OC=50 MV=60 EX=102` | Match |
| D10 2-tool | presets A/B: `nozzle_temperature` 210/235 (init 200/200), `chamber_temperature` 0/45, `activate_chamber_temp_control` 0/1, `temperature_vitrification` 60/100, `during_print_exhaust_fan_speed` 40/80, `activate_air_filtration` 1/0, `during` 1/1, `completion` 0/0; template `P92D N=[nozzle_temperature_0]…` (Orca legacy syntax) vs `[nozzle_temperature[0]]…` (port AC-3 syntax) | `M191 S45`; template `P92D N=210,235 C=0,45 V=60,100 E=102,204 OC=45 MV=60`; start `M106 P3 S102`; end `M141 S0` with no trailing `P3`; `M104 S210`/`M104 S235` emitted on layer 2 (and additionally at each toolchange); `CONFIG_BLOCK`: `nozzle_temperature = 210,235`, `chamber_temperature = 0,45`, `temperature_vitrification = 60,100`, `during_print_exhaust_fan_speed = 40,80`, `complete_print_exhaust_fan_speed = 40,98`, `activate_chamber_temp_control = 0,1`, `activate_air_filtration = 1,0`, `activate_air_filtration_during_print = 1,1`, `activate_air_filtration_on_completion = 0,0` | `M191 S45`; identical template values; start `M106 P3 S102 ; enable exhaust fan`; end `M141 S0` with no trailing `P3`; layer-2 transition emits `M104 T0 S210` and `M104 T1 S235`; identical comma-separated `CONFIG_BLOCK` values for all listed keys | Match on all packet parity points. Notes: (a) installed Orca 2.5.1 rejects literal numeric `[key[0]]` (its parser expects legacy `[key_0]` or a symbol index); port implements AC-3 numeric indexing and matched values against Orca's equivalent legacy syntax; (b) extra Orca per-toolchange `M104` lines belong to deferred `single_extruder_multi_material` / toolchange behavior (Rule 9 item 2); (c) port comments on `M106 P3` are the packet's recorded full-comment divergence |

Unrecorded divergences found: none. The D10 bool-vector `CONFIG_BLOCK` separator divergence uncovered during the differential was fixed in-tree (`crates/slicer-gcode/src/serialize.rs`) and pinned by `config_block_joins_bool_list_values_with_commas`.

### Rule 9 deferral drafts (unnumbered — orchestrator assigns IDs)

1. **Reconcile `GcodeFlavor::set_temperature` with canonical `GCodeWriter::set_temperature`.** `crates/slicer-gcode/src/flavor.rs` emits `M104 T<tool> S<celsius>` while canonical `GCodeWriter::set_temperature` orders `S` before `T`, suppresses `T` for single-extruder prints, formats integer temperatures without a decimal suffix, and appends ` ; set nozzle temperature` (currently pinned by `crates/slicer-gcode/tests/gcode_flavor_dialect_tdd.rs::rrf_temperature_uses_g10_and_m116`). Observed live in D2/D10.
2. **Wire `single_extruder_multi_material` gating on the layer-2 transition and non-prime-tower toolchange `M104`.** `GCode::process_layer` / `GCode::set_extruder` skip non-current extruder transitions under `single_extruder_multi_material || m_ooze_prevention.enable` and emit toolchange temperatures on the single-nozzle multi-material path; `single_extruder_multi_material` is currently only a residual entry in `ORCA_CONFIG_PADDING`, and `ooze_prevention` is owned by ticket 139. Observed live in D10 (extra per-toolchange `M104` lines in OrcaSlicer 2.5.1).
3. **Expose `GCodeProcessorResult::filament_vitrification_temperature` preview/statistics metadata.** Canonical `GCodeProcessor::apply_config` (`OrcaSlicerDocumented/src/libslic3r/GCode/GCodeProcessor.cpp`) populates `m_result.filament_vitrification_temperature[i]`; PnP has no `GCodeProcessor` equivalent, so the placeholder/emission half is implemented here and the preview metadata half remains deferred.
