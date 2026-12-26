# Implementation Plan: orca-feature-gaps_23_retraction-wipe-travel-firmware-emitter

Execute steps in order. Keep zero new typed fields on `ResolvedConfig` (`RegionMapIR` layout untouched). Do not touch `ORCA_CONFIG_PADDING`. Re-derive `DEV-###` and `HOST_RUNTIME_KEYS` counts from disk at point of use.

## Step 1 — Declare the twelve `HOST_RUNTIME_KEYS` rows and update census/doc locks

1. In `crates/slicer-ir/src/resolved_config.rs`, append the twelve `HostRuntimeKey` entries from `packet.spec.md` § Key schema & ADR-0075 `vector_scope` table:
   - `Extruder` + `TOOL_CAPABLE_SCOPES`: `retraction_minimum_travel`, `retract_when_changing_layer`, `wipe`, `wipe_distance` (`min: 0.0`), `retract_before_wipe` (`percent`, default `"100"`), `z_hop_types` (`wire_type: Some("enum")`, 4 values), `travel_slope` (`min: 1.0`, `max: 90.0`).
   - `Tool` + `TOOL_CAPABLE_SCOPES`: `retract_after_wipe` (`percent`, default `"0"`), `retraction_distances_when_cut` (`min: 10.0`, `max: 18.0`), `retraction_distances_when_ec` (`min: 0.0`, `max: 10.0`).
   - `None` + `WHOLE_PRINT_ONLY_SCOPES`: `use_firmware_retraction`, `z_offset`.
   - Zero new fields in `declare_resolved_config!`.
2. Add the matching rows to `docs/config/host-keys.toml`.
3. Update `crates/slicer-config/tests/registry_census_tdd.rs` (re-derive `HOST_RUNTIME_KEYS.len()`) and `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs`.
4. Add `retraction_bounds_reject` in `crates/slicer-config/tests/typed_scope_ingestion_tdd.rs` (AC-N2) plus `arr[0] → Global` explosion checks for `retract_after_wipe` and `retraction_distances_when_cut` (AC-9).
5. Run `cargo xtask gen-config-docs` and verify:
   - `cargo test -p slicer-config --test registry_census_tdd --test typed_scope_ingestion_tdd 2>&1 | tee target/test-output.log && rg 'test result: ok\. [1-9]' target/test-output.log`
   - `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock_tdd 2>&1 | tee target/test-output.log && rg 'test result: ok\. [1-9]' target/test-output.log`

## Step 2 — Wire travel gate, layer-change retract, wipe move & canonical split (TDD)

1. Write failing tests first in `crates/slicer-gcode/tests/gcode_emit_tdd.rs`:
   - `minimum_travel_gates_retract` (AC-1)
   - `retract_on_layer_change` (AC-2)
   - `wipe_emits_move` (AC-3, including empty-prior-extrusion guard)
   - `wipe_split_before_during_after` (AC-4, including `before = 80%` + `after = 50%` clamp overflow and default `100%`/`0%`)
2. In `crates/slicer-gcode/src/emit.rs`:
   - Reuse `tool_extension_bool` / `tool_extension_f32` (adding them if packet 22 has not yet landed), plus `tool_extension_percent` helper reading `ConfigValue::Percent` / `Float` / `Int`.
   - Implement `calculate_wipe_retraction_lengths` matching canonical `Wipe::calculateWipeRetractionLengths` (`GCode.cpp`): clamp `before` to `[0, 1]`, clamp `after` to `[0, 1 - before]`, floor `wipe_speed` at `10.0` mm/s, default `role_based_wipe_speed` to `true` (reading `extensions["role_based_wipe_speed"]` when present), cap during-wipe retract to `retract_speed * wipe_path_len / wipe_speed`, and roll excess into `before`.
   - Implement reverse-retrace wipe polyline builder over the entity's preceding points (`last_point` backward up to `wipe_distance`), emitting `GCodeCommand::Move { e: None, role: Custom("Wipe"), .. }` between the `before` and `after` retracts. Skip when no prior extrusion exists in the layer.
   - Gate entity retract/unretract pairs on attached travel XY length `< retraction_minimum_travel`.
   - On layer entry with `prev_layer_z.is_some()` and `layer_z != prev_layer_z`, emit a `Retract` if `retract_when_changing_layer` is `true` for the active tool.
3. Verify:
   - `cargo test -p slicer-gcode --test gcode_emit_tdd -- minimum_travel_gates_retract 2>&1 | tee target/test-output.log && rg 'test result: ok\. [1-9]' target/test-output.log`
   - `cargo test -p slicer-gcode --test gcode_emit_tdd -- wipe_split_before_during_after 2>&1 | tee target/test-output.log && rg 'test result: ok\. [1-9]' target/test-output.log`

## Step 3 — Wire firmware mode, Z-hop style/slope, and Z offset (TDD)

1. Write failing tests first in `crates/slicer-gcode/tests/gcode_emit_tdd.rs`:
   - `firmware_mode_selects_g10_g11` (AC-5)
   - `hop_type_selects_shape` (AC-6: `normal`, `slope` long travel, `slope` steep fallback, `"Slope Lift"` display string)
   - `z_offset_shifts_targets` (AC-7: moves, Z-hops, and `emit_inter_object_block`, `;Z:` comment unshifted)
   - `hop_type_rejects_unknown` (AC-N1)
2. In `crates/slicer-gcode/src/emit.rs`:
   - Parse `z_hop_types` strictly (case-insensitive snake_case + canonical `"Auto Lift"` / `"Normal Lift"` / `"Slope Lift"` / `"Spiral Lift"`), returning `GCodeEmitError::Emit` naming `z_hop_types` and the four legal values on mismatch. Validate upfront in `emit_gcode_for`.
   - Override `RetractMode::Firmware` when `use_firmware_retraction == true`; otherwise preserve `r.mode` verbatim.
   - Compute diagonal slope-lift lead-in when `d_xy > 0.0 && dz.atan2(d_xy) < travel_slope.to_radians()` (`slope_top = source + (dir * dz / tan(slope_rad), dz)`); fall back to normal vertical lift for `normal`, steep travels, zero-XY travels, and `spiral` (until helical follow-up lands).
   - Add `z_offset` to every emitted `GCodeCommand::Move.z` (including `emit_inter_object_block`'s lift Z) without shifting `;Z:` layer-change comment strings.
3. Verify:
   - `cargo test -p slicer-gcode --test gcode_emit_tdd --test by_object_emission_tdd 2>&1 | tee target/test-output.log && rg 'test result: ok\. [1-9]' target/test-output.log`

## Step 4 — Publish cut/EC distance placeholders in `machine-gcode-emit` and rebuild guest

1. In `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`, add `[config.schema.retraction_distances_when_cut]` and `[config.schema.retraction_distances_when_ec]` with `type = "float"`, `display`, `group = "Machine G-code"`, and **no `default`**.
2. In `modules/core-modules/machine-gcode-emit/src/lib.rs`, publish singular (`retraction_distance_when_cut`, `retraction_distance_when_ec`) and plural (`retraction_distances_when_cut`, `retraction_distances_when_ec`) placeholder entries via `ConfigView::for_tool`.
3. Add `cut_and_ec_distance_placeholders` in `modules/core-modules/machine-gcode-emit/tests/machine_gcode_emit_tdd.rs` (AC-8).
4. Verify and rebuild guest:
   - `cargo test -p machine-gcode-emit --test machine_gcode_emit_tdd 2>&1 | tee target/test-output.log && rg 'test result: ok\. [1-9]' target/test-output.log`
   - `cargo xtask build-guests --check` (rebuild with `cargo xtask build-guests` if exit `1`, then re-check exit `0`).

## Step 5 — Deviation row, Rule 8 differential, and closure gates

1. Re-derive next free `DEV-###` in `docs/DEVIATION_LOG.md` and append one row documenting `spiral` vertical fallback and non-nullable `retraction_distances_when_ec` default `10.0`.
2. Run the Rule 8 live differential against `orca-slicer.exe` (`C:\Program Files\OrcaSlicer`, presets from `target/orca-vendor`) across every AC case and record version + table in closure notes (no committed goldens).
3. Run full gates:
   - `cargo check --workspace --all-targets`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo xtask check-fmt`
   - `cargo xtask check-literals`
   - `cargo xtask check-test-quality`
   - `cargo xtask gen-config-docs --check`
   - `cargo test -p slicer-runtime --test e2e -- imex_acceptance_tdd 2>&1 | tee target/test-output.log && rg 'test result: ok\. [1-9]' target/test-output.log`
   - `cargo xtask build-guests --check` (expect exit `0`)
   - Closure gate: `cargo xtask test --summary --workspace`
4. Update `packet.spec.md` front matter to `status: implemented` and append any `## Deviations`.
