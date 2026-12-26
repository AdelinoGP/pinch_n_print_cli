# Implementation Plan: orca-feature-gaps_20_prime-tower-body-parity

Ordered steps for implementing [`packet.spec.md`](packet.spec.md). Precondition: packet [`orca-feature-gaps_66_per-filament-nozzle-chamber-temperature`](../orca-feature-gaps_66_per-filament-nozzle-chamber-temperature/packet.spec.md) landed first (for `wait_for_temp_on_wipe_tower`'s per-tool temperatures in `machine-gcode-emit`). Capture every `cargo test` run to `target/test-output.log` and confirm `rg 'test result: ok\. [1-9]' target/test-output.log`.

## Step 1: Manifest declarations, padding twin deletions, and schema/bounds guards

1. Edit `modules/core-modules/wipe-tower/Cargo.toml`: add `toml = "0.8"` to `[dev-dependencies]`.
2. Edit `modules/core-modules/wipe-tower/wipe-tower.toml`: add the 12 `[config.schema.*]` tables from `packet.spec.md` (5 core `_20` + 4 folded `_02` with no `default` on host-owned `layer_height` + `bed_exclude_area` with no `default` + `filament_prime_volume` with `vector_scope = "tool"` and no `default` + `tool_change_on_wipe_tower`).
3. Edit `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`: add `timelapse_type`, `enable_prime_tower`, and `wait_for_temp_on_wipe_tower` with exact matching specs.
4. Edit `crates/slicer-gcode/src/serialize.rs`: delete `("prime_tower_brim_width", "3")` and `("wipe_tower_no_sparse_layers", "0")` from `ORCA_CONFIG_PADDING` (S4 canary disjointness).
5. Create `modules/core-modules/wipe-tower/tests/wipe_tower_config_schema_tdd.rs` (AC-1).
6. Extend `crates/slicer-scheduler/tests/integration/config_bounds_enforcement_tdd.rs` (AC-12) and `crates/slicer-runtime/tests/contract/config_view_binding_tdd.rs` (AC-N1).
7. Verify:
   - `cargo test -p wipe-tower --test wipe_tower_config_schema_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-runtime --test contract -- config_view_binding_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-runtime --test e2e -- slice_end_to_end_tdd 2>&1 | tee target/test-output.log`

## Step 2: Per-layer depth model, pitch, tiling, `filament_prime_volume`, and brim (`_02` + `166` fold)

1. Edit `modules/core-modules/wipe-tower/src/lib.rs`:
   - Read the new keys in `WipeTower::from_config` (using `config.for_tool(tool)` for `filament_prime_volume` with fallback to `self.purge_volume`; keeping Δz fallback for `layer_height`).
   - Implement `scan_pitch` (`(infill_gap_percent / 100.0) * line_width`) and update `purge_depth_for` / `generate_purge_paths` to tile block `k` (in ascending `after_entity_index` order computed **before** the `Reverse` insertion sort) over `[tower_y + k * block_depth, tower_y + (k + 1) * block_depth)`.
   - Implement `auto_brim_width(top_z)` (`WipeTower::get_auto_brim_by_height`) and `brim_loops` (`spacing = line_width - layer_height * (1.0 - PI / 4.0)`, `loops_num = floor((width + spacing / 2.0) / spacing)`) on the first tower layer only.
   - Update pitch-pinned baselines in `modules/core-modules/wipe-tower/src/lib.rs` and `modules/core-modules/wipe-tower/tests/wipe_tower_tdd.rs` to the formula values (`0.4` → `0.6` mm at default `150%`), and add AC-2, AC-2b, AC-2c, AC-16 tests.
2. Verify:
   - `cargo test -p wipe-tower --test wipe_tower_tdd 2>&1 | tee target/test-output.log`

## Step 3: Global `plan_tower_depths`, `finish_layer` assembly, `wipe_tower_filament`, and smooth mode

1. Edit `modules/core-modules/wipe-tower/src/lib.rs`:
   - Implement `plan_tower_depths` (framework uniformity from `_02`, backward max-propagation from `WipeTower2::plan_tower`, idle-layer membership gated by `wipe_tower_no_sparse_layers`, smooth-mode equalised outer-wall-only plan, explicit `"0"`/`"1"` ingest mapping for `timelapse_type` with fatal on unknown spelling).
   - Implement `emit_finish_layer` in canonical order: inner perimeter → grid infill (`max(pitch, wipe_tower_bridging)`, solid on first tower layer) → outer wall (`prime_tower_skip_points` gap corridor vs closed) → first-layer brim. Push via anchor-free `FinalizationOutputBuilder::push_entity_with_priority` (`RegionKey "__wipe_tower__"`, `ExtrusionRole::WipeTower`).
   - Apply 1-based `wipe_tower_filament` to finish-body `tool_index` with fatal range check against print tool count (AC-8, AC-N2).
   - Preserve `if !self.enabled || (self.belt_floor.is_some() && self.belt_purge_tower_enabled) { return Ok(()); }` (packet 58 by-object forced-off + belt purge tower guard) and clip all emitted body/brim/wall entities via `belt_floor.clip_polyline_above_floor` when `self.belt_floor.is_some()`.
2. Create standalone `modules/core-modules/wipe-tower/tests/wipe_tower_body_tdd.rs` covering AC-3, AC-3b, AC-4, AC-5, AC-6, AC-7, AC-8, AC-9, AC-11, AC-14, AC-N2, AC-N4, and AC-N5.
3. Verify:
   - `cargo test -p wipe-tower --test wipe_tower_body_tdd 2>&1 | tee target/test-output.log`

## Step 4: Widened bed-bounds & `bed_exclude_area` tower check (absorbed `05(b)`)

1. Edit `modules/core-modules/wipe-tower/src/lib.rs`:
   - Parse `bed_exclude_area` via existing `float_list_from_config` (handles both interleaved floats and Orca point strings); treat absent/empty/odd/`< 6` values as empty (no exclusion, matching `PrintConfig.cpp::get_bed_excluded_area`).
   - Extend the code-3 bed check in `run_finalization` to cover `x ∈ [tower_x - brim_extent, tower_x + tower_width + brim_extent]`, `y ∈ [tower_y - brim_extent, tower_y + max_planned_depth + brim_extent]`, checking `!point_in_polygon(cx, cy, &self.printable_area)` and `point_in_polygon(cx, cy, &self.bed_exclude_area)` with `ModuleError::fatal(3, ...)` naming the key and offending corner.
2. Extend `modules/core-modules/wipe-tower/tests/bed_bounds_tdd.rs` (AC-15).
3. Verify:
   - `cargo test -p wipe-tower --test bed_bounds_tdd 2>&1 | tee target/test-output.log`

## Step 5: Smooth-timelapse suppression, `wait_for_temp_on_wipe_tower`, and `tool_change_on_wipe_tower`

1. Edit `modules/core-modules/machine-gcode-emit/src/lib.rs`:
   - Extend the existing `structure_suppresses_timelapse` gate (already using `slicer_sdk::host::extruder_count() > 1`) with `|| (enable_prime_tower && matches!(timelapse_type, "smooth" | "1"))` on `InjectionSite::TimeLapse` (AC-10).
   - Add `wait_for_temp_on_wipe_tower` handling (reusing packet 66's per-tool thermal seam): when `true`, emit non-blocking `output.push_temperature(to_tool, preheat_temp as f32, false)` immediately before `GCodeCommand::ToolChange { to: to_tool, .. }` and blocking `output.push_temperature(to_tool, wait_for_temp as f32, true)` immediately before the wipe-tower run's extrusions (AC-18).
2. Edit `crates/slicer-gcode/src/emit.rs`:
   - Inside `DefaultGCodeEmitter::emit_instance`, when `tool_change_on_wipe_tower == true && enable_prime_tower && !belt_purge_tower_enabled`, emit a zero-E travel move to `(wipe_tower_x, wipe_tower_y)` immediately before `GCodeCommand::ToolChange` (AC-17).
3. Add tests in `modules/core-modules/machine-gcode-emit/tests/machine_gcode_emit_tdd.rs` (AC-10, AC-18) and `crates/slicer-gcode/tests/gcode_emit_tdd.rs` (AC-17). Verify `crates/slicer-runtime/tests/e2e/by_object_emission_e2e_tdd.rs` (`by_object_disables_prime_tower`, AC-N3).
4. Verify:
   - `cargo test -p machine-gcode-emit --test machine_gcode_emit_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-gcode --test gcode_emit_tdd -- tool_change_on_wipe_tower 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-runtime --test e2e -- by_object_emission_e2e_tdd 2>&1 | tee target/test-output.log`

## Step 6: Rebuild guests, regenerate docs, and run gates

1. `cargo xtask build-guests` then `cargo xtask build-guests --check` (must exit `0`).
2. `cargo xtask gen-config-docs` then `cargo xtask gen-config-docs --check`.
3. Append `DEV-###` rows to `docs/DEVIATION_LOG.md` for the recorded divergences (re-derive next free IDs via `rg -o '^\| DEV-[0-9]{3}' docs/DEVIATION_LOG.md | sort -u | tail -1`).
4. Run gates:
   - `cargo build --workspace`
   - `cargo check --workspace --all-targets`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo xtask check-literals`
   - `cargo xtask check-fmt`
   - `cargo xtask check-test-quality`
   - `cargo test -p slicer-runtime --test contract -- integrated_parity_wipe_tower_tdd 2>&1 | tee target/test-output.log`

## Step 7: Rule 8 live differential against installed `orca-slicer.exe` (closure gate)

Run at `/swarm` closure using `C:\Program Files\OrcaSlicer\orca-slicer.exe` and presets from `target/orca-vendor` (`prepare_orca_vendor.ps1 -RepoRoot <abs path>`). Paste command, OrcaSlicer version, synthetic model(s), and port-vs-Orca table into the closure record:

| Case | CLI overrides | Verified parity point |
|---|---|---|
| D1 | 2-tool default (`enable_prime_tower=1`) | Pitch `0.6` mm (`150%`), disjoint purge blocks, idle layers present, brim `3.0` mm, gap wall open |
| D2 | `--prime-tower-infill-gap 200%` | Pitch doubles to `0.8` mm, line count halves |
| D3 | `--prime-tower-brim-width -1` (at `z=50` / `z=150`) | Auto brim `4.0` mm / `8.0` mm; first tower layer only |
| D4 | `--prime-tower-enable-framework=1` | Uniform depth equal to first tower layer |
| D5 | `--wipe-tower-no-sparse-layers=1` | Idle layers omitted |
| D6 | `--wipe-tower-bridging 4.0` | Sparse grid spacing `4.0` mm; first layer remains solid |
| D7 | `--wipe-tower-filament 2` | Body entities stamped `tool_index = 1` |
| D8 | `--timelapse-type smooth --enable-prime-tower=1` (1-tool) | Wall-only equalised tower + traditional timelapse suppressed |
| D9 | `--prime-tower-skip-points=0` | Closed outer wall loop |
| D10 | `--filament-prime-volume 30,90` | Per-tool purge volumes override `prime_volume` |
| D11 | `--tool-change-on-wipe-tower=1` | Pre-`Tx` travel move to tower coordinates |
| D12 | `--wait-for-temp-on-wipe-tower=1` | Non-blocking `M104` before `Tx`, blocking `M109` before tower wipe |
