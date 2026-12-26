# Implementation Plan: orca-feature-gaps_71_multimaterial-ooze-prevention

Ordered steps for implementing [`packet.spec.md`](packet.spec.md). Pre-requisite: draft packet [`orca-feature-gaps_66_per-filament-nozzle-chamber-temperature`](../orca-feature-gaps_66_per-filament-nozzle-chamber-temperature/packet.spec.md) must be implemented first (supplies `nozzle_temperature`, `nozzle_temperature_initial_layer = 200`, `DefaultGCodeEmitter::tool_extension_i64`, and the `second_layer_things_done` loop). Capture every `cargo test` run to `target/test-output.log` (`2>&1 | tee target/test-output.log` / PowerShell `Tee-Object`) per `AGENTS.md` §Test Discipline.

## Step 1: Register the 5 P42 keys in `HOST_RUNTIME_KEYS` and doc-lock

1. Edit `crates/slicer-ir/src/resolved_config.rs`:
   - Add 5 entries to `HOST_RUNTIME_KEYS` matching `packet.spec.md` §Key disposition table (`max_temp = 1500.0`):
     - `ooze_prevention`: `bool`, `SCOPE_PRINT`, `default: Some("false")`, `denied_scopes: WHOLE_PRINT_ONLY_SCOPES`, `vector_scope: VectorScope::None`.
     - `standby_temperature_delta`: `int`, `SCOPE_PRINT`, `default: Some("-5")`, `min: Some(-1500.0)`, `max: Some(1500.0)`, `denied_scopes: WHOLE_PRINT_ONLY_SCOPES`, `vector_scope: VectorScope::None`.
     - `preheat_time`: `float`, `SCOPE_PRINT`, `default: Some("30.0")`, `min: Some(0.0)`, `max: Some(120.0)`, `denied_scopes: WHOLE_PRINT_ONLY_SCOPES`, `vector_scope: VectorScope::None`.
     - `preheat_steps`: `int`, `SCOPE_PRINT`, `default: Some("1")`, `min: Some(1.0)`, `max: Some(10.0)`, `denied_scopes: WHOLE_PRINT_ONLY_SCOPES`, `vector_scope: VectorScope::None`.
     - `idle_temperature`: `int`, `SCOPE_FILAMENT`, `default: Some("0")`, `min: Some(0.0)`, `max: Some(1500.0)`, `denied_scopes: TOOL_CAPABLE_SCOPES`, `vector_scope: VectorScope::Tool`.
   - Confirm `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`) is untouched (Authoring Rule 2).
2. Edit `docs/config/host-keys.toml`: add the 5 `[host_runtime]` rows with `owner = "resolved_config.rs::HOST_RUNTIME_KEYS"`.
3. Edit `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs` (`host_runtime_keys_match_constants`): assert type, default, and bounds (where present) for all 5 rows against `HOST_RUNTIME_KEYS` (mirroring the `nozzle_diameter` / `filament_map` assertions; AC-1).
4. Add `p42_ooze_prevention_bounds` to `crates/slicer-scheduler/tests/integration/config_bounds_enforcement_tdd.rs` covering `preheat_steps` (`0`, `11`), `preheat_time` (`-1.0`, `121.0`), `standby_temperature_delta` (`-1501`), `idle_temperature` (`1501`), and `tool_config:0:ooze_prevention` denied scope (AC-N1).
5. Verify:
   - `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd::p42_ooze_prevention_bounds 2>&1 | tee target/test-output.log`

## Step 2: Add `crates/slicer-gcode/src/ooze.rs` pure helpers and preheat injector

1. Create `crates/slicer-gcode/src/ooze.rs` (with the standard AGPLv3 porting header per `docs/ORCASLICER_ATTRIBUTION.md` citing `OrcaSlicerDocumented/src/libslic3r/GCode.cpp` and `OrcaSlicerDocumented/src/libslic3r/GCode/GCodeProcessor.cpp`), and declare `pub mod ooze;` in `crates/slicer-gcode/src/lib.rs`:
   - `pub struct OozeSettings` (`enabled: bool`, `standby_temperature_delta: i64`, `preheat_time: f64`, `preheat_steps: i64`).
   - `pub fn active_nozzle_temp(on_first_layer: bool, nozzle_temp: Option<i64>, init_temp: Option<i64>) -> Option<i64>`: matches `OozePrevention::_get_temp`.
   - `pub fn pre_toolchange_command(flavor: GcodeFlavor, outgoing: u32, idle_temp: i64, standby_delta: i64, active_temp: Option<i64>) -> Option<GCodeCommand>`:
     - `idle_temp != 0` → `Raw { text: format!("{} ;cooldown", flavor.set_temperature(outgoing, idle_temp as f32, false).trim_end_matches('\n')) }`.
     - `idle_temp == 0 && standby_delta != 0` → `(base + standby_delta).max(0)` with ` ;cooldown` marker.
     - Otherwise `None`.
   - `pub fn post_toolchange_command(incoming: u32, idle_temp: i64, standby_delta: i64, active_temp: Option<i64>) -> Option<GCodeCommand>`:
     - Fires when `standby_delta != 0 || idle_temp != 0` (documented Rule 4 bugfix divergence from canonical `OozePrevention::post_toolchange`) and `active_temp` is `Some(t)` → `Temperature { tool: incoming, celsius: t as f32, wait: true }`.
   - `pub fn is_start_barrier(cmd: &GCodeCommand) -> bool`: case-insensitive leading command token check on `Raw { text }` for `G28`, `G29`, `PRINT_START`, `START_PRINT`.
   - `pub fn cooldown_matches_tool(text: &str, tool: u32) -> bool`: returns `true` iff `text` contains `"cooldown"`, its leading verb is `M104` or `G10`, and its `T` (or `P`) numeric parameter equals `tool`.
   - `pub fn inject_ooze_preheat(commands: &mut Vec<GCodeCommand>, elapsed: &mut Vec<f64>, settings: &OozeSettings, filament_count: usize, flavor: GcodeFlavor, tool_temps: impl Fn(u32, bool) -> Option<i64>)`:
     - Early return unless `settings.enabled && settings.preheat_time > 0.0 && filament_count > 1`.
     - Clamp `steps = settings.preheat_steps.max(1) as usize`; `time_step = settings.preheat_time / (steps as f64)`.
     - Single forward walk tracking `current_layer_num` (incremented on `;LAYER_CHANGE`) and building synced `out: Vec<(GCodeCommand, f64)>`.
     - At each `GCodeCommand::ToolChange { to, .. }`, perform the exact `ExportLines::insert_lines` reverse walk (`rev_offset`, `last_time_insertion`, `None` = `m_lines.rend()` skip, `insert_pos = stopped + 1`, `rev_offset = out.len() - insert_pos`, `cooldown_matches_tool` → `"; removed M104"`), using `tool_temps(to, current_layer_num <= 1)` (skip if `None` or `<= 0`).
     - Split `out` back into `*commands` and `*elapsed`.
2. Verify:
   - `cargo check -p slicer-gcode --all-targets`

## Step 3: Wire `OozePrevention` and preheat backtrace into `DefaultGCodeEmitter`

1. Edit `crates/slicer-gcode/src/emit.rs`:
   - Add private helpers alongside packet 66's `tool_extension_i64`:
     - `tool_extension_bool(&self, key: &str, default: bool) -> bool` (reads `ConfigValue::Bool` from `self.resolved_config.extensions`).
     - `global_extension_i64(&self, key: &str, default: i64) -> i64` (reads `ConfigValue::Int` from `self.resolved_config.extensions`).
     - `global_extension_f64(&self, key: &str, default: f64) -> f64` (reads `ConfigValue::Float` or `ConfigValue::Int` from `self.resolved_config.extensions`).
     - `ooze_settings(&self) -> crate::ooze::OozeSettings`.
     - `active_nozzle_temp_for(&self, tool: u32, on_first_layer: bool) -> Option<i64>` (reads `nozzle_temperature` and `nozzle_temperature_initial_layer` via `tool_extension_i64` and delegates to `ooze::active_nozzle_temp`).
   - In `emit_instance`:
     - In packet 66's `second_layer_things_done` loop: skip `tool != state.current_tool` when `ooze.enabled` (AC-4).
     - At both layer-boundary and intra-layer `GCodeCommand::ToolChange` sites (let `on_first_layer = summary.emitted_rows == 1`):
       - Emit `ooze::pre_toolchange_command(self.flavor, from, idle_from, ooze.standby_temperature_delta, self.active_nozzle_temp_for(from, on_first_layer))` immediately **before** `ToolChange` (and before the pre-`T<n>` retract? Check canonical `GCode::set_extruder`: `pre_toolchange` runs at the start of `set_extruder`, right before `T<n>` / after the outgoing filament end g-code; placing it immediately before `ToolChange` keeps retract/travel sequencing intact).
       - Emit `ooze::post_toolchange_command(to, idle_to, ooze.standby_temperature_delta, self.active_nozzle_temp_for(to, on_first_layer))` immediately **after** `ToolChange` (and after `pressure_advance_command_for_tool` if any).
   - In `emit_inter_object_block`, inside the `next_first_tool != state.current_tool` branch (`on_first_layer = true`): emit `pre_toolchange_command` before `ToolChange` and `post_toolchange_command` after.
   - In `emit_from_reconciled_layers`, immediately after `let (estimate, mut elapsed) = crate::estimator::estimate_print_with_elapsed(...)` and **before** `if !self.resolved_config.disable_m73 { crate::m73::inject_m73(&mut gcode_ir, &elapsed); }`:
     - Call `crate::ooze::inject_ooze_preheat(&mut gcode_ir.commands, &mut elapsed, &self.ooze_settings(), self.tool_configs.len().max(1), self.flavor, |tool, on_first| self.active_nozzle_temp_for(tool, on_first));`.
2. Add tests (complying with `docs/22_test_quality.md`, independent hand-derived expectations, oracle function cited in comments):
   - `crates/slicer-gcode/tests/ooze_prevention_tdd.rs`: AC-2 (`standby_delta_*`), AC-3 (`idle_temperature_absolute_and_mixed`), AC-5 (`preheat_backtrace_multi_step_and_cooldown_removal`), AC-6 (`preheat_backtrace_barriers`), AC-N2 (`ooze_disabled_is_silent`), AC-N3 (`zero_delta_and_zero_idle_is_silent`), AC-N4 (`preheat_gate_negatives`).
   - `crates/slicer-gcode/tests/gcode_emit_tdd.rs`: `second_layer_ooze_skips_inactive_extruder` (AC-4).
3. Add `crates/slicer-runtime/tests/integration/ooze_prevention_end_to_end_tdd.rs` (registered with a `mod` line in `crates/slicer-runtime/tests/integration/main.rs`!) covering AC-7 (`run_slice` + `CONFIG_BLOCK` comma-separated `idle_temperature` + single-tool default silence).
4. Verify:
   - `cargo test -p slicer-gcode --test ooze_prevention_tdd --test gcode_emit_tdd --test by_object_emission_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-runtime --test integration -- ooze_prevention_end_to_end_tdd gcode_header_thumbnail_config_blocks_tdd 2>&1 | tee target/test-output.log`

## Step 4: Regenerate docs and run all gates

1. Run `cargo xtask gen-config-docs` then verify `cargo xtask gen-config-docs --check`.
2. Run all workspace gates:
   - `cargo build --workspace`
   - `cargo check --workspace --all-targets`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo xtask check-literals`
   - `cargo xtask check-fmt`
   - `cargo xtask check-test-quality --report`
   - `cargo test -p slicer-gcode --lib -- padding_never_fabricates_viewer_consumed_keys 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd 2>&1 | tee target/test-output.log`

## Step 5: Rule 8 live differential against installed `orca-slicer.exe` (closure gate)

Run at `/swarm` closure (not during packet authoring) using `C:\Program Files\OrcaSlicer\orca-slicer.exe` and presets from `target/orca-vendor` (`prepare_orca_vendor.ps1 -RepoRoot <abs path>`). Record the exact command, OrcaSlicer version, synthetic 2-tool model(s), and per-case port-vs-Orca table in the packet closure record:

| Case | CLI overrides | Verified parity point |
|---|---|---|
| D1 | default (`ooze_prevention=0`) | Zero `;cooldown`, zero `; preheat`, zero `; removed M104`, both tools get layer-2 `M104` when `!= init` |
| D2 | `--ooze-prevention=1 --standby-temperature-delta -10` (2-tool, `idle_temperature = 0,0`) | Layer-2 `M104` skips inactive extruder; outgoing tool emits `S(temp-10) ;cooldown`; incoming tool restores with `M109` |
| D3 | `--ooze-prevention=1 --standby-temperature-delta 0 --idle-temperature 150,160` | Outgoing tool emits `S150`/`S160 ;cooldown`; note Rule 4 bugfix divergence: PnP emits `M109` restore while canonical `OozePrevention::post_toolchange` omits it |
| D4 | `--ooze-prevention=1 --standby-temperature-delta -15 --idle-temperature 0,170` | Tool 0 uses delta branch; tool 1 uses absolute `170` |
| D5 | `--ooze-prevention=1 --preheat-time 30 --preheat-steps 2` (print > 40s between switches) | Two advance preheat `M104` lines per return switch with `preheat T<n> time: <s>s`; intervening `;cooldown` inside window replaced with `; removed M104` |
| D6 | `--ooze-prevention=1 --preheat-time 0` | Standby cooldown + restore still active; zero `; preheat` lines |
| D7 | Single-tool `--ooze-prevention=1 --preheat-time 30` | Zero `; preheat` lines (`filament_count <= 1`) |
