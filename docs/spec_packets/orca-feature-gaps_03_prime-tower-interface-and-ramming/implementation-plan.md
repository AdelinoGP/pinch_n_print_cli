# Implementation Plan: orca-feature-gaps_03_prime-tower-interface-and-ramming

Ordered steps for implementing [`packet.spec.md`](packet.spec.md). Preconditions: packets [`orca-feature-gaps_66_per-filament-nozzle-chamber-temperature`](../orca-feature-gaps_66_per-filament-nozzle-chamber-temperature/packet.spec.md) and [`orca-feature-gaps_20_prime-tower-body-parity`](../orca-feature-gaps_20_prime-tower-body-parity/packet.spec.md) landed first. Capture every `cargo test` run to `target/test-output.log` and verify with `rg 'test result: ok\. [1-9]' target/test-output.log`.

## Step 1: Manifest declarations & registry/bounds guards

1. Edit `modules/core-modules/wipe-tower/wipe-tower.toml`: add the 7 `[config.schema.*]` tables (`enable_tower_interface_features`, `enable_filament_ramming`, `prime_tower_flat_ironing`, `filament_tower_interface_pre_extrusion_dist`, `filament_tower_interface_pre_extrusion_length`, `filament_tower_interface_purge_volume`, `filament_tower_ironing_area`) with exact types, defaults, bounds, `vector_scope`, and `denied_scopes` from `packet.spec.md`.
2. Edit `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`: add `filament_tower_interface_print_temp`, `enable_tower_interface_cooldown_during_tower`, `filament_cooling_before_tower`, and co-declare `enable_tower_interface_features` identically to `wipe-tower.toml`.
3. Do **not** create any new core module, guest crate, or workspace member.
4. Extend:
   - `modules/core-modules/wipe-tower/tests/wipe_tower_config_schema_tdd.rs` (AC-1).
   - `crates/slicer-config/tests/registry_assembly_tdd.rs` (AC-2 reconciliation of shared `enable_tower_interface_features`).
   - `crates/slicer-scheduler/tests/integration/config_bounds_enforcement_tdd.rs` (AC-11 bounds + denied-scope checks).
   - `crates/slicer-runtime/tests/contract/config_view_binding_tdd.rs` (AC-N1 leakage guard).
5. Verify:
   - `cargo test -p wipe-tower --test wipe_tower_config_schema_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-config --test registry_assembly_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-scheduler --test scheduler_integration -- manifest_ingestion_tdd config_bounds_enforcement_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-runtime --test contract -- config_view_binding_tdd 2>&1 | tee target/test-output.log`

## Step 2: Interface purge block, ramming zigzag, and flat ironing (`wipe-tower`)

1. Edit `modules/core-modules/wipe-tower/src/lib.rs`:
   - Add fields on `WipeTower` for the 3 scalar bools (`enable_tower_interface_features`, `enable_filament_ramming`, `prime_tower_flat_ironing`) and read the 4 `vector_scope = "tool"` keys via `config.for_tool(tc.to_tool)` (falling back to root `config.get(key)` for unit tests constructed via `ConfigView::from_map` without child tool views).
   - In `generate_purge_paths` (using `_20`'s `depth_offset` / `block_depth` band):
     - Select `effective_volume` from `filament_tower_interface_purge_volume` when `enable_tower_interface_features` is on.
     - Emit lead-in travel of `filament_tower_interface_pre_extrusion_dist` mm when gate is on.
     - Emit clamped lead-in extrusion (`flow_factor = 1.0`, `ExtrusionRole::WipeTower`, clamped to `tower_width`) when gate is on and `pre_extrusion_length > 0.0`.
     - Emit ramming zigzag (`flow_factor = 1.0`, `y_step = (prime_tower_infill_gap / 100.0) * line_width`) when `enable_filament_ramming` is on (default `true`).
     - Emit scan lines after the leading stages.
     - Emit trailing `ExtrusionRole::Ironing` boustrophedon pass covering `(ironing_area / tower_width).min(block_depth)` when `enable_tower_interface_features && prime_tower_flat_ironing`.
     - Preserve `belt_floor.clip_polyline_above_floor` across all emitted entities and `belt_purge_tower_enabled` early return (late-merge delta).
2. Update any existing entity-count assertions in `modules/core-modules/wipe-tower/src/lib.rs` and `modules/core-modules/wipe-tower/tests/` impacted by canonical default `enable_filament_ramming = true` (re-express against the formula; never loosen assertions). Check `crates/slicer-runtime/tests/contract/integrated_parity_wipe_tower_tdd.rs` and `crates/slicer-runtime/tests/executor/finalization_live_tdd.rs`.
3. Add AC-3, AC-4, AC-5, AC-6, AC-7, and AC-N3 tests to `modules/core-modules/wipe-tower/tests/wipe_tower_tdd.rs` (testing distinct per-tool values on tools 0 and 1).
4. Verify:
   - `cargo test -p wipe-tower --test wipe_tower_tdd 2>&1 | tee target/test-output.log`

## Step 3: Interface temperature, cooldown timing, and `filament_cooling_before_tower` (`machine-gcode-emit`)

1. Edit `modules/core-modules/machine-gcode-emit/src/lib.rs` (reusing packet 66's `tool_config_value`, `vector_lookup`, and `nozzle_temperature` / `nozzle_temperature_initial_layer` helpers):
   - Add `filament_cooling_before_tower` to `vector_lookup` over `0..slicer_sdk::host::tool_count()`.
   - In `InjectionSite::FilamentChange`, override `filament_cooling_before_tower` in `site_lookup` to `"0"` when `layer_num <= 1 || enable_tower_interface_features` (canonical `WipeTowerIntegration::append_tcr` / `append_tcr2`).
   - Add maximal `ExtrusionRole::WipeTower` run scanner (merging intervening non-extruding moves inside the same run; tracking preceding `ToolChange.to` and 1-based `layer_num`).
   - For each run on `tool`:
     - Compute `base_temp` (`init_temp` when `layer_num <= 1 || nozzle_temp == 0`, else `nozzle_temp`).
     - Compute `interface_temp` (`nozzle_temperature_range_high(tool)` when `filament_tower_interface_print_temp(tool) == -1`, else raw value).
     - When `enable_tower_interface_features && interface_temp > 0 && interface_temp != base_temp`:
       - Emit `output.push_temperature(tool, interface_temp as f32, true)` before the run unless `wait_for_temp_on_wipe_tower` is true.
       - Emit `output.push_temperature(tool, base_temp as f32, false)` before the run's wipe moves when `enable_tower_interface_cooldown_during_tower` is `true`, or immediately after the run when `false`.
     - Otherwise, when `layer_num > 1 && !enable_tower_interface_features && filament_cooling_before_tower(tool) > 0.0`, emit `output.push_temperature(tool, base_temp as f32, false)` at run entry (`WipeTower::toolchange_wipe_new`'s `should_heating`).
2. Create standalone test file `modules/core-modules/machine-gcode-emit/tests/prime_tower_interface_temp_tdd.rs` covering AC-8, AC-9, AC-10, and AC-N2.
3. Verify:
   - `cargo test -p machine-gcode-emit --test prime_tower_interface_temp_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p machine-gcode-emit --test machine_gcode_emit_tdd 2>&1 | tee target/test-output.log`

## Step 4: Rebuild guests, regenerate docs, and run gates

1. `cargo xtask build-guests` then `cargo xtask build-guests --check` (must exit `0`).
2. `cargo xtask gen-config-docs` then `cargo xtask gen-config-docs --check`.
3. Update `docs/DEVIATION_LOG.md` only if output-affecting divergences require registration (re-derive the next `DEV-###` ID via `rg -o '^\| DEV-[0-9]{3}' docs/DEVIATION_LOG.md | sort -u | tail -1`).
4. Run gates:
   - `cargo build --workspace`
   - `cargo check --workspace --all-targets`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo xtask check-literals`
   - `cargo xtask check-fmt`
   - `cargo xtask check-test-quality`
   - Narrow parity tests: `cargo test -p slicer-runtime --test contract -- integrated_parity_wipe_tower_tdd 2>&1 | tee target/test-output.log` and `cargo test -p slicer-runtime --test executor -- finalization_live_tdd 2>&1 | tee target/test-output.log`

## Step 5: Rule 8 live differential against installed `orca-slicer.exe` (closure gate)

Run at `/swarm` closure using `C:\Program Files\OrcaSlicer\orca-slicer.exe` and presets from `target/orca-vendor` (`prepare_orca_vendor.ps1 -RepoRoot <abs path>`). Paste command, OrcaSlicer version, synthetic model(s), and port-vs-Orca table into the closure record:

| Case | CLI overrides | Verified parity point |
|---|---|---|
| D1 | 2-tool default (`enable_tower_interface_features=0`, `enable_filament_ramming=1`) | Ramming zigzag present; zero interface `M109` / cooldown `M104` |
| D2 | `--enable-filament-ramming=0` | Ramming zigzag omitted |
| D3 | `--enable-tower-interface-features=1 --filament-tower-interface-purge-volume 40,60 --filament-tower-interface-pre-extrusion-dist 25,12 --filament-tower-interface-pre-extrusion-length 5,0` | Per-tool block depth, travel distance, and lead-in extrusion |
| D4 | D3 + `--prime-tower-flat-ironing=1 --filament-tower-ironing-area 9,4` | Ironing pass emitted only when both gates true; area matches |
| D5 | D3 + `--filament-tower-interface-print-temp 250,-1 --nozzle-temperature-range-high 245,270 --enable-tower-interface-cooldown-during-tower=1` | Tool 0 `M109 S250` + pre-wipe `M104`; tool 1 `-1` resolves to `M109 S270` |
| D6 | D5 with `--enable-tower-interface-cooldown-during-tower=0` | Cooldown `M104` moves after wipe run |
| D7 | `--filament-cooling-before-tower 12,0` with `change_filament_gcode` referencing `[filament_cooling_before_tower[0]]` | `0` on layer 1 / interface layers; `12` + `M104` on later non-interface layers |
