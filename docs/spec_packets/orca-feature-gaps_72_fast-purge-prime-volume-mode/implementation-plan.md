# Implementation Plan: orca-feature-gaps_72_fast-purge-prime-volume-mode

Ordered steps for implementing [`packet.spec.md`](packet.spec.md). Preconditions: [`orca-feature-gaps_54_two-tier-extruder-and-tool-config-model`](../orca-feature-gaps_54_two-tier-extruder-and-tool-config-model/packet.spec.md) (`status: implemented`), [`orca-feature-gaps_66_per-filament-nozzle-chamber-temperature`](../orca-feature-gaps_66_per-filament-nozzle-chamber-temperature/packet.spec.md) (for `vector_lookup`, `[key[i]]` substitution, and `tool_config_value` in `machine-gcode-emit`), and recommended [`orca-feature-gaps_20_prime-tower-body-parity`](../orca-feature-gaps_20_prime-tower-body-parity/packet.spec.md) (for `filament_prime_volume`, `plan_tower_depths`, and `toml` in `wipe-tower/Cargo.toml`). Capture every `cargo test` run with `2>&1 | tee target/test-output.log` per `AGENTS.md` §Test Discipline.

## Step 1: Manifest declarations, schema guards, and bounds/reconciliation tests

1. Edit `modules/core-modules/wipe-tower/wipe-tower.toml`:
   - Add `[config.schema.prime_volume_mode]` (`type = "enum"`, `values = ["Default", "Saving", "Fast"]`, `default = "Default"`, `vector_scope = "none"`, `config_block = false`, `advanced = true`, `denied_scopes = ["object", "layer_range", "modifier", "paint_semantic", "extruder", "tool"]`).
   - Add `[config.schema.flush_multiplier_fast]` (`type = "float"`, `default = 1.2`, `min = 0.0`, `vector_scope = "extruder"`, `config_block = false`, `denied_scopes = ["object", "layer_range", "modifier", "paint_semantic"]`).
   - Add brief comments citing `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` (`init_fff_params`, `s_keys_map_PrimeVolumeMode`), `Print.cpp::Print::_make_wipe_tower` (per-extruder indexing), and `GCode.cpp::GCode::append_full_config` (`banned_keys`).
2. Edit `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`:
   - Co-declare `[config.schema.prime_volume_mode]` identically.
   - Add `[config.schema.filament_flush_temp_fast]` (`type = "int"`, `default = 0`, `min = 0`, `max = 1500`, `vector_scope = "tool"`, `config_block = false`, `denied_scopes = ["object", "layer_range", "modifier", "paint_semantic"]`).
   - Add brief comments citing `PrintConfig.cpp::init_fff_params` and `GCode.cpp::WipeTowerIntegration::append_tcr`.
3. Create `modules/core-modules/wipe-tower/tests/fast_purge_config_schema_tdd.rs` (ensuring `toml` is in `modules/core-modules/wipe-tower/Cargo.toml` `[dev-dependencies]` if not already added by packet 20) and `modules/core-modules/machine-gcode-emit/tests/fast_purge_config_schema_tdd.rs` (mirroring `flush_keys_config_schema_tdd.rs`).
4. Extend `crates/slicer-config/tests/registry_assembly_tdd.rs` with `fast_purge_keys_reconcile` (AC-1: zero warnings, `omit_from_config_block == true` on all 3 keys, `VectorScope::Extruder` on `flush_multiplier_fast`, `VectorScope::Tool` on `filament_flush_temp_fast`).
5. Extend `crates/slicer-scheduler/tests/integration/config_bounds_enforcement_tdd.rs` with `p95_fast_purge_bounds` (AC-N1: invalid enum, negative `flush_multiplier_fast`, out-of-range `filament_flush_temp_fast`, and scope denials including `tool_config:0:flush_multiplier_fast`).
6. Verify:
   - `cargo test -p wipe-tower --test fast_purge_config_schema_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p machine-gcode-emit --test fast_purge_config_schema_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-config --test registry_assembly_tdd -- fast_purge_keys_reconcile 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd::p95_fast_purge_bounds 2>&1 | tee target/test-output.log`

## Step 2: `prime_volume_mode` and per-extruder `flush_multiplier_fast` (`wipe-tower`)

1. Edit `modules/core-modules/wipe-tower/src/lib.rs`:
   - Add `PrimeVolumeMode` enum (`Default`, `Saving`, `Fast`), `DEFAULT_FLUSH_MULTIPLIER_FAST: f32 = 1.2`, and `SAVING_PRIME_VOLUME_MM3: f32 = 15.0`.
   - Store `prime_volume_mode: PrimeVolumeMode` and `flush_multiplier_fast: Vec<f32>` on `WipeTower`.
   - In `WipeTower::from_config`:
     - Parse `prime_volume_mode` from `config.get("prime_volume_mode")` (absent → `Default`; `"Default"` / `"Saving"` / `"Fast"` → matching variant; any other string or wrong type → `Err(ModuleError::fatal(..., ...))` naming `prime_volume_mode`).
     - Populate `flush_multiplier_fast` across `0..slicer_sdk::host::extruder_count().max(1)` by reading `config.for_extruder(e).and_then(|v| v.get("flush_multiplier_fast")).or_else(|| config.get("flush_multiplier_fast"))`, falling back to `DEFAULT_FLUSH_MULTIPLIER_FAST`.
   - Add `flush_multiplier_fast_for(&self, to_tool: u32) -> f32` using `slicer_sdk::host::extruder_for_tool(to_tool).unwrap_or(0)` (falling back to index 0, then `DEFAULT_FLUSH_MULTIPLIER_FAST`).
   - Update `WipeTower::purge_volume_for(from_tool, to_tool)`:
     - Matrix present: scale by `self.flush_multiplier_fast_for(to_tool)` when `Fast`, else `self.flush_multiplier` (`Default` and `Saving`).
     - Matrix absent: use `SAVING_PRIME_VOLUME_MM3` (`15.0`) when `Saving`, else `self.prime_volume_for(to_tool)` (packet 20's `filament_prime_volume` with fallback to `self.purge_volume`).
     - Leave `grab_length`, `flush_into_*` absorption, and `filament_minimal_purge_on_wipe_tower` floor unchanged.
2. Extend `modules/core-modules/wipe-tower/tests/wipe_tower_tdd.rs` with hand-derived tests covering AC-2 (`Saving`), AC-3 (`Fast`), AC-4 (per-extruder scoping via `filament_map` and single-extruder AMS sharing), AC-N2 (invalid enum), and AC-N3 (`flush_multiplier_fast = 0.0`).
3. Verify:
   - `cargo test -p wipe-tower --test wipe_tower_tdd 2>&1 | tee target/test-output.log`

## Step 3: `flush_temperatures` fast-mode placeholder switching (`machine-gcode-emit`)

1. Edit `modules/core-modules/machine-gcode-emit/src/lib.rs`:
   - Read `prime_volume_mode` from `config.get("prime_volume_mode")`; set `use_fast_flush = matches!(..., Some(ConfigValue::String(s)) if s == "Fast")`.
   - Over `t in 0..slicer_sdk::host::tool_count().max(1)`, reuse packet 66's `tool_config_value(config, t, key)` to build `flush_temps: Vec<String>`:
     - Source key: `"filament_flush_temp_fast"` if `use_fast_flush`, else `"filament_flush_temp"`.
     - If absent or `placeholder_is_zero`, fall back to `tool_config_value(config, t, "nozzle_temperature_range_high")`.
   - Insert `"flush_temperatures"` into `vector_lookup` (all tools) and `base_lookup` (index 0, if non-empty).
   - Ensure raw `[filament_flush_temp]` stays bound to `filament_flush_temp` (with its existing zero fallback) and raw `[filament_flush_temp_fast]` / `[filament_flush_temp_fast[i]]` resolve through the existing config / vector sweep.
2. Extend `modules/core-modules/machine-gcode-emit/tests/machine_gcode_emit_tdd.rs` covering AC-5 (switching in `Fast`, `0` fallback to `nozzle_temperature_range_high`, `Saving`/`Default` parity, raw `[filament_flush_temp]` invariance, all three sites: `PrintStart`, `FilamentChange`, `PrintEnd`) and AC-N3 (`filament_flush_temp_fast = 0`).
3. Verify:
   - `cargo test -p machine-gcode-emit --test machine_gcode_emit_tdd 2>&1 | tee target/test-output.log`

## Step 4: Rebuild guest WASM, regenerate docs, add `CONFIG_BLOCK` integration test, and run gates

1. Extend `crates/slicer-runtime/tests/integration/machine_start_end_gcode_emission_tdd.rs` with `fast_purge_keys_omitted_from_config_block` (AC-6: 2-tool `run_slice` through rebuilt WASM guests confirms `prime_volume_mode`, `flush_multiplier_fast`, and `filament_flush_temp_fast` are absent from `CONFIG_BLOCK` and default output is byte-identical).
2. Rebuild guests: `cargo xtask build-guests` then `cargo xtask build-guests --check` (must exit `0`).
3. Regenerate docs: `cargo xtask gen-config-docs` then `cargo xtask gen-config-docs --check`.
4. Append `DEV-###` rows to `docs/DEVIATION_LOG.md` for the recorded divergences (re-derive next free IDs via `rg -o '^\| DEV-[0-9]{3}' docs/DEVIATION_LOG.md | sort -u | tail -1`).
5. Run all verification gates:
   - `cargo build --workspace`
   - `cargo check --workspace --all-targets`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo xtask check-literals`
   - `cargo xtask check-fmt`
   - `cargo xtask check-test-quality --report`
   - `cargo test -p wipe-tower 2>&1 | tee target/test-output.log`
   - `cargo test -p machine-gcode-emit 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-runtime --test integration -- machine_start_end_gcode_emission_tdd gcode_header_thumbnail_config_blocks_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-runtime --test contract -- integrated_parity_wipe_tower_tdd integrated_parity_machine_gcode_emit_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-runtime --test e2e -- slice_end_to_end_tdd 2>&1 | tee target/test-output.log`

## Step 5: Rule 8 live differential against installed `orca-slicer.exe` (closure gate)

Run at `/swarm` closure (not during packet authoring) using `C:\Program Files\OrcaSlicer\orca-slicer.exe` and presets from `target/orca-vendor` (`BBL` / `OrcaFilamentLibrary`, prepared via `prepare_orca_vendor.ps1 -RepoRoot <abs path>`). On a synthetic 2-tool plate (with `enable_prime_tower = 1` and a custom `change_filament_gcode` referencing `[flush_temperatures[0]]` and `[flush_temperatures[1]]`), record the exact CLI command, installed OrcaSlicer version, `OrcaSlicerDocumented` oracle HEAD, model name, and per-case port-vs-Orca comparison table in the closure record. If the installed binary predates `prime_volume_mode` or disagrees with `OrcaSlicerDocumented`, record **both** versions and file a ticket — do not pick silently.

| Case | CLI overrides | Verified parity point |
|---|---|---|
| D1 | `--prime-volume-mode Default` (baseline, `flush_volumes_matrix = 0,200,200,0`, `flush_multiplier = 0.3`, `filament_flush_temp = 220,0`, `nozzle_temperature_range_high = 240,250`) | Purge volume `60.0` mm³, `[flush_temperatures]` renders `220, 250`, all 3 fast-purge keys absent from `CONFIG_BLOCK` |
| D2 | `--prime-volume-mode Saving` (no matrix / `prime_volume = 45`, and matrix variant) | Prime volume drops to `15.0` mm³; matrix flush multiplier remains `0.3`; `[flush_temperatures]` unchanged (`220, 250`) |
| D3 | `--prime-volume-mode Fast --flush-multiplier-fast 1.2` | Matrix scales by `1.2` → `240.0` mm³ (vs `60.0` in `Default`); prime volume unchanged |
| D4 | `--prime-volume-mode Fast --flush-multiplier-fast 1.5` (single-extruder 2-tool vs dual-extruder 2-tool with `1.0,1.5`) | Single-extruder shares `1.5` across tools; dual-extruder indexes `flush_multiplier_fast` by `extruder_id` via `filament_map` |
| D5 | `--prime-volume-mode Fast --filament-flush-temp-fast 265,0` | `[flush_temperatures[0]]` switches to `265`, `[flush_temperatures[1]]` falls back from `0` to `250`; raw `[filament_flush_temp]` stays `220` |
| D6 | `--prime-volume-mode Fast --flush-multiplier-fast 0 --filament-flush-temp-fast 0,0` | Purge volume floors at `filament_minimal_purge_on_wipe_tower`; `[flush_temperatures]` falls back to `nozzle_temperature_range_high` (`240, 250`) |
