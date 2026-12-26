# Implementation Plan: orca-feature-gaps_67_mmu-hardware-wipe-tower

Ordered steps for implementing [`packet.spec.md`](packet.spec.md). Preconditions: implemented packet [`orca-feature-gaps_54_two-tier-extruder-and-tool-config-model`](../orca-feature-gaps_54_two-tier-extruder-and-tool-config-model/packet.spec.md) and recommended preceding prime-tower packets `66` → `20` → `03` → `04` (see `packet.spec.md` §Depends on). Capture every `cargo test` run to `target/test-output.log` and confirm `rg 'test result: ok\. [1-9]' target/test-output.log`.

## Step 1: Manifest declarations, ADR-0075 migration, and bounds/scope guards

1. Edit `modules/core-modules/wipe-tower/wipe-tower.toml`:
   - Add 7 `[config.schema.*]` tables: `single_extruder_multi_material`, `filament_ramming_parameters`, `filament_multitool_ramming`, `filament_multitool_ramming_volume`, `filament_multitool_ramming_flow`, `extruder_printable_area`, `extruder_printable_height` with exact `type`, `default`, `min`, `max`, `unit`, `vector_scope`, and `denied_scopes` from `packet.spec.md`.
   - Migrate `[config.schema.filament_minimal_purge_on_wipe_tower]` from `type = "float-list"` (no `default`) to `type = "float"`, `vector_scope = "tool"`, `default = 15.0`, `min = 0.0`, `denied_scopes = ["object", "layer_range", "modifier", "paint_semantic"]`.
   - Confirm `filament_change_length` is **not** declared.
2. Edit `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`:
   - Add 16 new `[config.schema.*]` tables: `single_extruder_multi_material`, 5 P21 hardware keys (`cooling_tube_retraction`, `cooling_tube_length`, `parking_pos_retraction`, `extra_loading_move`, `high_current_on_filament_swap`), and 10 per-tool Tier D SEMM keys (`filament_unloading_speed_start`, `filament_unloading_speed`, `filament_loading_speed_start`, `filament_loading_speed`, `filament_cooling_moves`, `filament_cooling_initial_speed`, `filament_cooling_final_speed`, `filament_stamping_distance`, `filament_stamping_loading_speed`, `filament_toolchange_delay`).
   - Co-declare identically: `enable_filament_ramming` (matching `_03`), `wipe_tower_x`, `prime_tower_width` (matching `wipe-tower.toml`), plus **no-`default`** co-declarations for host keys `line_width` and `travel_speed` (`enable_prime_tower` is already co-declared by `_20`).
3. Do **not** touch `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`), create any new core module, edit WIT files, or add typed `ResolvedConfig` fields.
4. Tests:
   - Create `modules/core-modules/wipe-tower/tests/mmu_hardware_config_schema_tdd.rs` (AC-1).
   - Extend `crates/slicer-config/tests/registry_assembly_tdd.rs` (AC-1 reconciliation + zero new `ModuleDefaultForHostKey` warnings).
   - Extend `crates/slicer-scheduler/tests/integration/config_bounds_enforcement_tdd.rs` (AC-11).
   - Extend `crates/slicer-runtime/tests/contract/config_view_binding_tdd.rs` (AC-N1).
5. Verify:
   - `cargo test -p wipe-tower --test mmu_hardware_config_schema_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-config --test registry_assembly_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-runtime --test contract -- config_view_binding_tdd 2>&1 | tee target/test-output.log`

## Step 2: Ramming parameters, multitool ramming, minimal purge migration, and multi-extruder bounds (`wipe-tower`)

1. Edit `modules/core-modules/wipe-tower/src/lib.rs`:
   - Add `single_extruder_multi_material: bool` field read in `WipeTower::from_config`.
   - Implement `parse_ramming_parameters` (`m_semm == true`) and multitool ramming fallback (`m_semm == false`) reading per-tool views via `config.for_tool(tool)` with root `config.get` fallback for unit tests.
   - Compute `tool_ramming_enabled(tool)` and canonical `ramming_depth` / `ram_y_step` inside `plan_tower_depths` and `_03`'s ramming band (preserving `belt_floor.clip_polyline_above_floor` and `belt_purge_tower_enabled` early return).
   - Migrate `minimal_purge_for(tool)` to read scalar `filament_minimal_purge_on_wipe_tower` via `config.for_tool(tool)` (fallback root `config.get`, then `DEFAULT_MINIMAL_PURGE`).
   - Parse per-extruder `extruder_printable_area` via `config.for_extruder(e)` (with `#`-split fallback on root for `ConfigOptionPointsGroups::serialize` strings) using `slicer_ir::parse_orca_point_string`. In `run_finalization`, when `slicer_sdk::host::extruder_count() >= 2` and all extruders carry valid polygons (`>= 3` vertices), validate every tower corner (widened for brim/rotation when `_20`/`_04` are present) against every extruder's polygon, failing with `ModuleError::fatal(3, ...)` naming `extruder_printable_area`, extruder index, and corner coordinates.
   - Parse per-extruder `extruder_printable_height` via `config.for_extruder(e)`, precompute `last_layer_id[extruder_id]` using `slicer_sdk::host::extruder_for_tool(tool).unwrap_or(0)`, and skip purge/finish-layer emission when `extruder_count() >= 2 && height > 0.0 && layer_id == last_layer_id[extruder_id] && layer_z > height`.
2. Update existing tests impacted by scalar `filament_minimal_purge_on_wipe_tower` migration:
   - `modules/core-modules/wipe-tower/tests/wipe_tower_tdd.rs` (update `tower_entities_after_one_change` and add AC-9, AC-10, AC-12, AC-N3).
   - `modules/core-modules/wipe-tower/tests/finalization_live_tdd.rs` (update `ConfigValue::List` literal to `ConfigValue::Float`).
3. Add AC-13 (`extruder_printable_area`) and AC-14 (`extruder_printable_height`) tests to `modules/core-modules/wipe-tower/tests/bed_bounds_tdd.rs`.
4. Verify:
   - `cargo test -p wipe-tower --test wipe_tower_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p wipe-tower --test bed_bounds_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p wipe-tower --test finalization_live_tdd 2>&1 | tee target/test-output.log`

## Step 3: SEMM choreography & `wait_for_temp_enabled` closure (`machine-gcode-emit`)

1. Edit `modules/core-modules/machine-gcode-emit/src/lib.rs`:
   - Read `single_extruder_multi_material`, `enable_filament_ramming`, `enable_prime_tower`, `wipe_tower_x`, `prime_tower_width`, `line_width`, `travel_speed`, and the 5 P21 hardware scalars.
   - Add per-tool reader helper for the 10 `vector_scope = "tool"` SEMM keys (`config.for_tool(tool)` with root `config.get` fallback).
   - Gate `_20`'s `wait_for_temp_on_wipe_tower` with `&& !single_extruder_multi_material` (`WipeTower2::wait_for_temp_enabled`).
   - Add `load_move_x_advanced`, `load_move_x_advanced_there_and_back`, `format_wait_command`, `format_flush_queue`, `format_disable_linear_advance`, and `format_trimpot` helpers (matching `WipeTower2.cpp` / `WipeTower.cpp` formulas verbatim, guarding zero speeds).
   - On each maximal `ExtrusionRole::WipeTower` run associated with a `ToolChange { from, to, .. }`, when `enable_prime_tower && single_extruder_multi_material && enable_filament_ramming`:
     - Before the run: optional trimpot `750`, disable linear advance, 4-stage unload retraction ladder (`from`), cooling shuttle + stamping (`from`), dwell (`from`), park retract (`from`, preserving negative-retract = forward-load sign), and flush planner queue.
     - After `ToolChange` / before wipe moves: 3-phase load ladder (`to`), return travel, flush planner queue, and optional trimpot `550`.
   - When `enable_prime_tower == false` or zero `ToolChange`s are present, emit nothing (AC-N2).
2. Create `modules/core-modules/machine-gcode-emit/tests/semm_choreography_tdd.rs` covering AC-2, AC-3, AC-4, AC-5, AC-6, AC-7, AC-8, and AC-N2.
3. Audit existing `modules/core-modules/machine-gcode-emit/tests/machine_gcode_emit_tdd.rs`, `crates/slicer-runtime/tests/contract/integrated_parity_wipe_tower_tdd.rs`, and `crates/slicer-runtime/tests/executor/finalization_live_tdd.rs` for any multi-tool test fixture with `enable_prime_tower = true` now receiving default SEMM moves (re-express expected command sequences against the canonical formulas; never disable `single_extruder_multi_material` just to hide a defect).
4. Verify:
   - `cargo test -p machine-gcode-emit --test semm_choreography_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p machine-gcode-emit --test machine_gcode_emit_tdd 2>&1 | tee target/test-output.log`

## Step 4: Rebuild guests, regenerate docs, and run gates

1. `cargo xtask build-guests` then `cargo xtask build-guests --check` (must exit `0`).
2. `cargo xtask gen-config-docs` then `cargo xtask gen-config-docs --check`.
3. Update `docs/DEVIATION_LOG.md` for output-affecting divergences (re-derive next free `DEV-###` IDs via `rg -o '^\| DEV-[0-9]{3}' docs/DEVIATION_LOG.md | sort -u | tail -1`).
4. Run gates:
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
| D1 | 2-tool SEMM defaults (`--single-extruder-multi-material=1 --enable-filament-ramming=1 --enable-prime-tower=1`) | 4-stage unload ladder (`15, 55.3, 15.8, 7.9`), 4 cooling moves, `e_park = -2.0`, 3-phase load (`18, 63, 9`) |
| D2 | `--cooling-tube-retraction 60 --cooling-tube-length 8 --filament-unloading-speed-start 80 --filament-unloading-speed 60` | Scaled unload distances & feedrates |
| D3 | `--filament-cooling-moves 2 --filament-cooling-initial-speed 2 --filament-cooling-final-speed 5 --filament-stamping-distance 1 --filament-stamping-loading-speed 20` | Shuttle acceleration & stamping between cooling moves (`i = 1` only) |
| D4 | `--filament-toolchange-delay 1.5 --parking-pos-retraction 100 --extra-loading-move 8 --high-current-on-filament-swap=1` | `G4 S1.500`, `e_park = +6.0`, `edist = 108.0`, `M907 E750`/`E550` |
| D5 | `--single-extruder-multi-material=0 --wait-for-temp-on-wipe-tower=1 --filament-multitool-ramming 1,0 --filament-multitool-ramming-volume 12,10 --filament-multitool-ramming-flow 6,10` | Zero SEMM choreography, deferred temp wait enabled, multitool ramming band on tool 0 only |
| D6 | `--filament-minimal-purge-on-wipe-tower 5,25` with flush-into enabled | Per-tool purge floors `5` and `25` mm³ |
| D7 | 2-extruder (`--nozzle-diameter 0.4,0.4 --extruder-printable-area 0x0,200x0,200x200,0x200#50x0,250x0,250x200,50x200 --extruder-printable-height 100,1`) | Shared-bed clamp rejects tower at `x = 10`, accepts at `x = 60`; skips tool 1 above `z = 1.0` |
