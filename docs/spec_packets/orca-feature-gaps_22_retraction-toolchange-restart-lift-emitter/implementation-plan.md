# Implementation Plan: orca-feature-gaps_22_retraction-toolchange-restart-lift-emitter

Execute steps in order. Keep zero new typed fields on `ResolvedConfig` (`RegionMapIR` postcard layout stays untouched). Do not touch `ORCA_CONFIG_PADDING`. Re-derive `DEV-###` and `HOST_RUNTIME_KEYS` counts from disk at the point of use.

## Step 1 — Declare the eight `HOST_RUNTIME_KEYS` rows and update census/doc locks

1. In `crates/slicer-ir/src/resolved_config.rs`, append the eight `HostRuntimeKey` entries from `packet.spec.md` § Key schema & ADR-0075 `vector_scope` table to `HOST_RUNTIME_KEYS`:
   - First seven (`retract_length_toolchange`, `retract_restart_extra`, `retract_restart_extra_toolchange`, `deretraction_speed`, `retract_lift_above`, `retract_lift_below`, `retract_lift_enforce`): `vector_scope: VectorScope::Extruder`, `denied_scopes: TOOL_CAPABLE_SCOPES`, `scope: SCOPE_PRINTER`.
   - `long_retractions_when_cut`: `vector_scope: VectorScope::Tool`, `denied_scopes: TOOL_CAPABLE_SCOPES`, `scope: SCOPE_FILAMENT`.
   - Set `min: Some(0.0)` on `retract_lift_above` and `retract_lift_below`.
   - Set `meta.wire_type = Some("enum")` and `meta.values = &["all_surfaces", "top_only", "bottom_only", "top_and_bottom"]` on `retract_lift_enforce`.
   - Add no typed fields to `declare_resolved_config!` and leave `CURRENT_REGION_MAP_IR_SCHEMA_VERSION` untouched.
2. Add the matching rows to `docs/config/host-keys.toml`.
3. Update `crates/slicer-config/tests/registry_census_tdd.rs` (re-derive the expected `HOST_RUNTIME_KEYS.len()` and roster checks from the new array) and `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs`.
4. Add negative bounds test `lift_bounds_reject_negative` in `crates/slicer-config/tests/typed_scope_ingestion_tdd.rs` (AC-N2) and array-explosion coverage for `retract_length_toolchange` and `long_retractions_when_cut` (`arr[0] → Global`, `arr[1..] → scope(i)`, AC-8).
5. Run `cargo xtask gen-config-docs` and verify:
   - `cargo test -p slicer-config --test registry_census_tdd --test typed_scope_ingestion_tdd 2>&1 | tee target/test-output.log && rg 'test result: ok\. [1-9]' target/test-output.log`
   - `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock_tdd 2>&1 | tee target/test-output.log && rg 'test result: ok\. [1-9]' target/test-output.log`

## Step 2 — Add typed extension helpers and wire `DefaultGCodeEmitter::emit_instance` (TDD)

1. Write failing tests first (following `docs/22_test_quality.md`, independent hand-derived expected values, citing oracle function names):
   - `crates/slicer-gcode/tests/gcode_toolchange_wrapping.rs`:
     - `toolchange_retract_uses_toolchange_length` (AC-1: multi-tool explosion + default `10.0` arm)
     - `restart_extra_toolchange_only_after_toolchange` (AC-3: post-`T<n>` vs subsequent normal unretract)
   - `crates/slicer-gcode/tests/gcode_emit_tdd.rs`:
     - `restart_extra_adds_to_unretract` (AC-2: non-default + default `0.0` + per-tool override)
     - `deretraction_speed_overrides_unretract` (AC-4: `40.0` → `2400.0`, `29.5` half-up → `1800.0`, `0.0` fallback → `1800.0`)
     - `deretraction_speed_negative_falls_back` (AC-N3: negative falls back + firmware `G11` has no `F`)
     - `lift_bounds_inclusive_gate` (AC-5: exact boundary `layer_z == above` and `layer_z == below`, plus `below == 0.0` unbounded)
     - `lift_enforce_selects_surfaces` (AC-6: bottom, `OuterWall`, `TopSolidInfill` + `GapFill`, `Ironing`)
     - `lift_enforce_rejects_unknown` (AC-N1: fatal `GCodeEmitError::Emit` naming key and 4 legal values)
2. In `crates/slicer-gcode/src/emit.rs`:
   - Add `tool_extension_bool`, `tool_extension_str`, and per-tool helpers beside `tool_extension_f32`:
     - `retract_length_toolchange_for_tool(&self, tool: u32) -> f32` (default `10.0`)
     - `retract_restart_extra_for_tool(&self, tool: u32) -> f32` (default `0.0`)
     - `retract_restart_extra_toolchange_for_tool(&self, tool: u32) -> f32` (default `0.0`)
     - `deretraction_speed_for_tool(&self, tool: u32) -> f32` (default `0.0`)
     - `retract_lift_above_for_tool(&self, tool: u32) -> f32` (default `0.0`)
     - `retract_lift_below_for_tool(&self, tool: u32) -> f32` (default `0.0`)
     - `retract_lift_enforce_for_tool(&self, tool: u32) -> Result<RetractLiftEnforce, GCodeEmitError>` (default `AllSurfaces`; normalizes canonical display strings and rejects unknown values with `GCodeEmitError::Emit` naming `retract_lift_enforce` and all four legal values).
   - Add `parse_retract_lift_enforce` and validate active tool's setting once up front in `emit_gcode_for` (so AC-N1 fails even if a layer has no `ZHop`).
   - Add `pending_toolchange_restart: bool` and `last_non_gap_role: Option<ExtrusionRole>` to `EmitState`:
     - Update `last_non_gap_role` after each non-`GapFill` entity (`!matches!(role, ExtrusionRole::GapFill)` and `!matches!(role, ExtrusionRole::Custom(s) if s == "GapInfill" || s == "Travel")`).
     - Set `pending_toolchange_restart = true` at every `GCodeCommand::ToolChange` emitted inside `emit_instance`, and consume it on the next emitted `GCodeCommand::Unretract`.
   - Switch both `enable_prime_tower`-gated pre-`T<n>` retract synthesis sites in `emit_instance` (layer-boundary tool reset and intra-layer `tool_changes` arm) to `self.retract_length_toolchange_for_tool(...)`.
   - In the `Unretract` loop, add restart extra and apply canonical half-up `deretraction_speed`:
     - `let rounded = (ds + 0.5).floor() as i32; let speed_f = if rounded > 0 { rounded as f32 * 60.0 } else { retract_feedrate(r.speed) };` (for `RetractMode::Gcode`).
   - Gate `entity_z_hop` lift-up and matching lift-down with `should_lift(layer_z, is_bottom_layer, state.last_non_gap_role.as_ref(), state.current_tool)?` (inclusive `>=` / `<=`, `below == 0.0` disables upper bound).
   - Keep `emit_inter_object_block` untouched (packet 58 semantics preserved; tickets `205` and `206` own boundary extensions).
3. Update any existing multi-tool `gcode_toolchange_wrapping` / `by_object_emission_tdd` / `golden_emit_tdd` test assertions whose default toolchange retract moved from `2.0` → `10.0` (document every moved expectation; do not weaken assertions).
4. Verify:
   - `cargo test -p slicer-gcode --test gcode_emit_tdd --test gcode_toolchange_wrapping --test by_object_emission_tdd 2>&1 | tee target/test-output.log && rg 'test result: ok\. [1-9]' target/test-output.log`

## Step 3 — Publish `long_retractions_when_cut` placeholders in `machine-gcode-emit` and rebuild guest

1. In `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`, add `[config.schema.long_retractions_when_cut]` with `type = "bool"`, `display = "Long retraction when cut"`, `group = "Machine G-code"`, and **no `default`** (host key rule).
2. In `modules/core-modules/machine-gcode-emit/src/lib.rs`, populate placeholder lookup entries (canonical `GCode::update_placeholder_parser_with_variant_params` / `GCode::set_extruder` spellings):
   - `"long_retraction_when_cut"` (singular): active tool's `ConfigView::for_tool(active_tool)` bool (fallback root view) formatted as `"1"` / `"0"`.
   - `"long_retractions_when_cut"` (plural): comma-separated `"1"`/`"0"` list across `0..slicer_sdk::host::tool_count()` using `ConfigView::for_tool(t)`.
3. Add `long_retraction_placeholder` test in `modules/core-modules/machine-gcode-emit/tests/machine_gcode_emit_tdd.rs` (AC-7), asserting both singular and plural spellings across tool `0` and tool `1`.
4. Verify and rebuild guest:
   - `cargo test -p machine-gcode-emit --test machine_gcode_emit_tdd 2>&1 | tee target/test-output.log && rg 'test result: ok\. [1-9]' target/test-output.log`
   - `cargo xtask build-guests --check` (if exit `1`, run `cargo xtask build-guests` and re-check exit `0`).

## Step 4 — Record deviations, IMEX check, Rule 8 differential, and closure gates

1. Re-derive next free `DEV-###` (`rg -o '^\| DEV-[0-9]{3}' docs/DEVIATION_LOG.md | sort -u | tail -1`) and append one row documenting:
   - `retract_lift_above`/`below` adopting `min = 0.0` (canonical `PrintConfigDef::init_fff_params` registers both twice — first with `min = 0`, second without).
   - `RetractMode::Firmware` `G11` carrying no `F` word in `DefaultGCodeSerializer`.
2. Run the Rule 8 live differential against `orca-slicer.exe` (`C:\Program Files\OrcaSlicer`, presets from `target/orca-vendor`) on synthetic single- and two-tool models for all non-default cases and boundaries (`deretraction_speed = 29.5`, `layer_z == retract_lift_above`, `layer_z == retract_lift_below`, `retract_lift_enforce = "Top Only"`, `retract_length_toolchange = 15`, `retract_restart_extra = 0.5`, `retract_restart_extra_toolchange = 0.4`, `long_retractions_when_cut = 1`). Record the version and per-case table in the closure note (commit no goldens).
3. Run gates:
   - `cargo check --workspace --all-targets`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo xtask check-fmt`
   - `cargo xtask check-literals`
   - `cargo xtask check-test-quality`
   - `cargo xtask gen-config-docs --check`
   - `cargo test -p slicer-runtime --test e2e -- imex_acceptance_tdd 2>&1 | tee target/test-output.log && rg 'test result: ok\. [1-9]' target/test-output.log`
   - `cargo xtask build-guests --check` (expect exit `0`)
   - Closure gate: `cargo xtask test --summary --workspace`
4. Update `packet.spec.md` front matter to `status: implemented` and append any `## Deviations` encountered during implementation.
