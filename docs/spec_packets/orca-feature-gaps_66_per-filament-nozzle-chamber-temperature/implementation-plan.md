# Implementation Plan: orca-feature-gaps_66_per-filament-nozzle-chamber-temperature

Ordered steps for implementing [`packet.spec.md`](packet.spec.md). Capture every `cargo test` run to `target/test-output.log` (`2>&1 | tee target/test-output.log` / PowerShell `Tee-Object`) per `AGENTS.md` §Test Discipline.

## Step 1: Manifest declarations & schema guards (`machine-gcode-emit.toml`)

1. Edit `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`:
   - Update `[config.schema.nozzle_temperature_initial_layer]`: `default = 200`, `min = 0`, `max = 1500`, `vector_scope = "tool"`, `denied_scopes = ["object", "layer_range", "modifier", "paint_semantic"]`.
   - Add the 12 new `[config.schema.<key>]` sections matching the exact types, defaults, bounds, `vector_scope`, and `denied_scopes` in `packet.spec.md` §Key disposition table (`nozzle_temperature`, `chamber_temperature`, `chamber_minimal_temperature`, `temperature_vitrification`, `activate_chamber_temp_control`, `support_air_filtration`, `activate_air_filtration`, `activate_air_filtration_during_print`, `activate_air_filtration_on_completion`, `during_print_exhaust_fan_speed`, `complete_print_exhaust_fan_speed`, `auxiliary_fan`).
   - Add concise comments citing `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` (`init_fff_params`, `max_temp = 1500`) and noting that `auxiliary_fan` is intentionally shared with draft packet `orca-feature-gaps_62_part-cooling-fan-family-and-fan-mover`.
2. Add `modules/core-modules/machine-gcode-emit/tests/thermal_and_exhaust_config_schema_tdd.rs` (following `flush_keys_config_schema_tdd.rs` / `manual_filament_change_config_schema_tdd.rs`), asserting every key's `type`, `default`, `min`, `max`, `vector_scope`, and `denied_scopes` (AC-1, schema leg of AC-N1).
3. Add `shared_auxiliary_fan_reconciles` to `crates/slicer-config/tests/registry_assembly_tdd.rs` (AC-8) and `p92_thermal_and_exhaust_bounds` to `crates/slicer-scheduler/tests/integration/config_bounds_enforcement_tdd.rs` (AC-N1 bounds + scope-denial rejections).
4. Verify:
   - `cargo test -p machine-gcode-emit --test thermal_and_exhaust_config_schema_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-config --test registry_assembly_tdd -- shared_auxiliary_fan_reconciles 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd::p92_thermal_and_exhaust_bounds 2>&1 | tee target/test-output.log`

## Step 2: First-to-second-layer nozzle temperature emission (`slicer-gcode`)

1. Edit `crates/slicer-gcode/src/emit.rs`:
   - Add private helper `DefaultGCodeEmitter::tool_extension_i64(&self, tool: u32, key: &str) -> Option<i64>` mirroring `tool_extension_f32`: read `self.tool_configs.get(&tool).and_then(|c| c.extensions.get(key))`, fallback to `self.resolved_config.extensions.get(key)`, matching `ConfigValue::Int(v)`.
   - Inside `DefaultGCodeEmitter::emit_instance`:
     - Collect `used_tools: BTreeSet<u32>` from `rows` (`entity.tool_index` across all entities in this instance — canonical `m_writer.extruders()`).
     - Add `let mut second_layer_things_done = false;` local to `emit_instance` (resets per object instance in sequential mode).
     - Immediately after pushing `;LAYER_CHANGE`, `;Z:`, `;HEIGHT:`, when `summary.emitted_rows == 2 && !second_layer_things_done`:
       - For each `&tool` in `&used_tools`, read `nozzle_temperature` and `nozzle_temperature_initial_layer` via `tool_extension_i64`; if both are `Some` and `temp > 0 && temp != init_temp`, push `GCodeCommand::Temperature { tool, celsius: temp as f32, wait: false }`.
       - Set `second_layer_things_done = true;`.
   - Do **not** alter `GcodeFlavor::set_temperature` (`crates/slicer-gcode/src/flavor.rs`) in this packet; canonical formatting / `T`-suppression is tracked as a Rule 9 deferral.
2. Add tests covering AC-2:
   - `crates/slicer-gcode/tests/gcode_emit_tdd.rs`: `second_layer_nozzle_temperature_*` (default silence `200 == 200`, non-default `220 != 200`, zero sentinel `0`, multi-tool used vs unused tool).
   - `crates/slicer-gcode/tests/by_object_emission_tdd.rs`: `second_layer_temperature_resets_per_object` (2-object sequential print emits once per object on its own layer 2).
3. Verify:
   - `cargo test -p slicer-gcode --test gcode_emit_tdd -- second_layer_nozzle_temperature 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-gcode --test by_object_emission_tdd -- second_layer_temperature_resets_per_object 2>&1 | tee target/test-output.log`

## Step 3: Vector-indexed placeholders, derived placeholders, chamber & exhaust emission (`machine-gcode-emit`)

1. Edit `modules/core-modules/machine-gcode-emit/src/lib.rs`:
   - Add `used_tools_from_commands(commands: &[GCodeCommand], tool_count: u32) -> BTreeSet<u32>` (tracks `current_tool` across `ToolChange`, records on every `Move`; falls back to `0..tool_count` when the stream has no `Move` commands).
   - Add `tool_config_value<'a>(config: &'a ConfigView, tool: u32, key: &str) -> Option<&'a ConfigValue>` reading `config.for_tool(tool).and_then(|v| v.get(key))`, falling back to `config.get(key)`.
   - Add `exhaust_fan_pwm(percent: i64) -> i64 { (percent as f64 / 100.0 * 255.0) as i64 }` citing canonical `GCodeWriter::set_exhaust_fan` (truncation, NOT rounding or `255.5` bias).
   - Build `vector_lookup: HashMap<String, Vec<String>>` over `0..slicer_sdk::host::tool_count()` for all declared `vector_scope = "tool"` keys, plus derived vectors:
     - `temperature` (alias of `nozzle_temperature`),
     - `first_layer_temperature` (alias of `nozzle_temperature_initial_layer`),
     - `during_print_exhaust_fan_speed_num` (`exhaust_fan_pwm` of each `during_print_exhaust_fan_speed[t]`).
   - Extend `substitute_placeholders` (keeping its existing scalar contract intact, including `empty_list_config_key_passes_through_verbatim`) to accept `&HashMap<String, Vec<String>>` and resolve `[name[idx]]` with warn-and-pass on unknown key or out-of-bounds index.
   - Insert derived scalar placeholders into `base_lookup`:
     - `overall_chamber_temperature`: max `chamber_temperature(t)` across `used_tools` (initial `0`).
     - `min_vitrification_temperature`: min `temperature_vitrification(t)` across `used_tools` (initial `i32::MAX as i64`).
   - Bind `old_filament_temp` and `new_filament_temp` in `site_lookup` for `InjectionSite::FilamentChange` (`on_first_layer = ctx.layer_num <= 1`, falling back to `nozzle_temperature_initial_layer(t)` when `nozzle_temperature(t) == 0`).
   - In `InjectionSite::PrintStart`:
     - Evaluate `machine_start_gcode` template **before** emitting chamber lines so `custom_gcode_sets_temperature(&rendered_start, 141, 191, false)` can suppress synthesized `M191`.
     - If `activate_chamber_temp_control_any && max_chamber_temp > 0 && !suppressed`: emit `"M106 P2 S255 "` (if `auxiliary_fan`), `M191 S{max_chamber_temp} ;set chamber_temperature and wait for it to be reached`, `"M106 P2 S0 "` (if `auxiliary_fan`).
     - Emit rendered `machine_start_gcode`.
     - After `machine_start_gcode`: if `support_air_filtration` and any used tool satisfies `activate_air_filtration(t) && activate_air_filtration_during_print(t)`, emit `M106 P3 S{exhaust_fan_pwm(max_speed)} ; {enable|disable} exhaust fan `.
   - In `InjectionSite::PrintEnd`:
     - Emit rendered `machine_end_gcode`.
     - If `activate_chamber_temp_control_any && max_chamber_temp > 0`: emit `"M141 S0;set chamber_temperature"` (no template suppression — matches canonical `GCode::_do_export`).
     - If `support_air_filtration` and any used tool satisfies `activate_air_filtration(t) && activate_air_filtration_on_completion(t)`, emit `M106 P3 S{exhaust_fan_pwm(max_speed)} ; {enable|disable} exhaust fan `.
   - Update comment in `run_gcode_postprocess` referencing `60 °C / 215 °C` → `60 °C / 200 °C`.
2. Add `modules/core-modules/machine-gcode-emit/tests/thermal_and_exhaust_emission_tdd.rs` covering AC-3, AC-4, AC-5, AC-6, AC-7, AC-N2, and AC-N3 (including `98%` → `S249` vs `255.5` bias's `S250`, and `90%` → `S229` vs rounding's `S230`).
3. Verify:
   - `cargo test -p machine-gcode-emit 2>&1 | tee target/test-output.log`

## Step 4: Align legacy `215` default test fixtures to canonical `200`

1. Grep `215` in tests referencing `nozzle_temperature_initial_layer` and update the canonical-default literals from `215` to `200` in:
   - `modules/core-modules/machine-gcode-emit/tests/machine_gcode_emit_tdd.rs` (`with_declared_defaults`, `first_layer_temperature_alias_resolves_to_nozzle_temperature_initial_layer`)
   - `modules/core-modules/machine-gcode-emit/tests/by_object_transition_tdd.rs` (`with_declared_defaults`, `M104_215` / `G10_215` and dependent expectations)
   - `modules/core-modules/machine-gcode-emit/src/property_tests.rs` (default seed `ConfigValue::Int(215)` → `200`)
   - `crates/slicer-runtime/tests/integration/machine_start_end_gcode_emission_tdd.rs` (`M109 S215` → `M109 S200`, `EXTRUDER=215` → `EXTRUDER=200`, `; nozzle_temperature_initial_layer = 215` → `200`)
   - Check `crates/slicer-runtime/tests/contract/integrated_parity_machine_gcode_emit_tdd.rs` and `crates/slicer-runtime/tests/e2e/by_object_emission_e2e_tdd.rs` for any additional `215` literals.
2. Add the AC-9 2-tool `run_slice` + `CONFIG_BLOCK` integration test in `crates/slicer-runtime/tests/integration/machine_start_end_gcode_emission_tdd.rs`.

## Step 5: Rebuild guest WASM, regenerate docs, and run gates

1. Rebuild guests: `cargo xtask build-guests` then `cargo xtask build-guests --check` (must exit `0`).
2. Regenerate config docs: `cargo xtask gen-config-docs` then `cargo xtask gen-config-docs --check` (confirm `nozzle_temperature_initial_layer` deviation row is gone and all 12 new keys appear under `machine-gcode-emit`).
3. Run all verification gates:
   - `cargo build --workspace`
   - `cargo check --workspace --all-targets`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo xtask check-literals`
   - `cargo xtask check-fmt`
   - `cargo xtask check-test-quality --report`
   - `cargo test -p machine-gcode-emit 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-gcode --test gcode_emit_tdd --test by_object_emission_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-runtime --test integration -- machine_start_end_gcode_emission_tdd gcode_header_thumbnail_config_blocks_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-runtime --test contract -- integrated_parity_machine_gcode_emit 2>&1 | tee target/test-output.log`
4. Run `cargo xtask test --summary --workspace` only at closure after every narrow command above is green.

## Step 6: Rule 8 live differential against installed `orca-slicer.exe` (closure gate)

Run at `/swarm` closure (not during packet authoring) using `C:\Program Files\OrcaSlicer\orca-slicer.exe` and presets from `target/orca-vendor` (`prepare_orca_vendor.ps1 -RepoRoot <abs path>`). Record the exact command, OrcaSlicer version, synthetic model(s), and per-case port-vs-Orca table in the packet closure record:

| Case | CLI overrides | Verified parity point |
|---|---|---|
| D1 | default preset (200 / 200) | Zero layer-2 `M104`, zero `M191`/`M141`, zero `M106 P2`/`P3` |
| D2 | `--nozzle-temperature 220` (`init = 200`) | Layer-2 `M104` at `S220` emitted once after layer-2 marker |
| D3 | `--nozzle-temperature 0` (`init = 200`) | Zero layer-2 `M104` |
| D4 | `--activate-chamber-temp-control=1 --chamber-temperature 50` | `M191 S50` before start G-code, `M141 S0` after end G-code |
| D5 | D4 + `--auxiliary-fan=1` | `M106 P2 S255` / `M191 S50` / `M106 P2 S0` bracket at start only |
| D6 | D4 + start template containing `M191 S45` | Start `M191` suppressed; end `M141 S0` still emitted |
| D7 | `--support-air-filtration=1 --activate-air-filtration=1 --during-print-exhaust-fan-speed 90 --complete-print-exhaust-fan-speed 98` | Start `M106 P3 S229` and end `M106 P3 S249` (truncation, not rounding or `255.5`) |
| D8 | D7 + `--activate-air-filtration-during-print=0` | Start `P3` silenced; end `M106 P3 S249` still emitted |
| D9 | Custom start template referencing `[chamber_minimal_temperature]`, `[overall_chamber_temperature]`, `[min_vitrification_temperature]`, `[during_print_exhaust_fan_speed_num]` | Exact substituted values match |
| D10 | 2-tool synthetic model with distinct `nozzle_temperature`, `chamber_temperature`, `temperature_vitrification`, `during_print_exhaust_fan_speed` | Per-tool `M104` on layer 2, max chamber, min vitrification, `[key[0]]`/`[key[1]]` placeholders, comma-separated `CONFIG_BLOCK` |

## Housekeeping (orchestrator commit, outside concurrent authoring)

- `git rm -r docs/spec_packets/orca-feature-gaps_01_part-cooling-fan-scale-and-cooling-keys` (dissolved into this packet).
- Update `docs/specs/orca-feature-gap/map.md` to retire `DIV-A` in `## Out of scope`, record ticket `173` resolved, and move ticket `209` to unblocked.
