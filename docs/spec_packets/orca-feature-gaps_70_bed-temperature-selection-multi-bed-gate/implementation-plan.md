# Implementation Plan — Bed-temperature selection, plate-temperature vectors, and multi-bed gate (`orca-feature-gaps_70_bed-temperature-selection-multi-bed-gate`)

Follow `docs/22_test_quality.md` for every test (independent hand-derived expectations, no self-referential oracles, no vacuous loops, no silent skips, test comments naming the canonical oracle function). Capture every `cargo test` invocation with `2>&1 | tee target/test-output.log`.

**Concurrency note with draft packets 66 and 71:** This packet depends only on implemented packet `54` (`orca-feature-gaps_54_two-tier-extruder-and-tool-config-model`). Shared files with draft packets 66/71 are `crates/slicer-ir/src/resolved_config.rs`, `docs/config/host-keys.toml`, `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs`, `crates/slicer-gcode/src/emit.rs`, `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`, `modules/core-modules/machine-gcode-emit/src/lib.rs`, and `crates/slicer-runtime/tests/integration/machine_start_end_gcode_emission_tdd.rs`. Reuse `DefaultGCodeEmitter::tool_extension_i64` and `second_layer_things_done` verbatim if packet 66 has already landed when implementing.

---

## Step 1 — Shared plate-temperature model in `slicer-ir` and `HOST_RUNTIME_KEYS` registration

1. Create `crates/slicer-ir/src/bed_temp.rs` and re-export it from `crates/slicer-ir/src/lib.rs`:
   - `pub enum BedType { CoolPlate, EngineeringPlate, HighTempPlate, TexturedPeiPlate, TexturedCoolPlate, SupertackPlate }` with:
     - `pub const ALL: &'static [BedType]` and `pub const CONFIG_VALUES: &'static [&'static str]` matching `def->enum_values` in `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` verbatim.
     - `parse_config_str(&str) -> Option<Self>`, `as_config_str(&self) -> &'static str`.
     - `gcode_string(&self) -> &'static str` mirroring `bed_type_to_gcode_string` (`PrintConfig.hpp`).
     - `temp_key(&self) -> &'static str` mirroring `get_bed_temp_key` (`PrintConfig.hpp`).
     - `initial_layer_temp_key(&self) -> &'static str` mirroring `get_bed_temp_1st_layer_key` (`PrintConfig.hpp`).
   - `pub enum BedTempFormula { FirstFilament, HighestTemp }` with `CONFIG_VALUES = &["by_first_filament", "by_highest_temp"]`, `parse_config_str`, and `as_config_str`.
   - `pub fn select_bed_temperature<F>(formula: BedTempFormula, used_tools: impl IntoIterator<Item = u32>, first_extruder_id: u32, temp_for_tool: F) -> Option<i64> where F: Fn(u32) -> Option<i64>`:
     - `HighestTemp`: `used_tools.into_iter().filter_map(temp_for_tool).max().or(Some(0))` (mirroring `GCode::get_highest_bed_temperature`, which initializes `int bed_temp = 0;`).
     - `FirstFilament`: `temp_for_tool(first_extruder_id)` (mirroring `GCode::get_bed_temperature`).
   - Add inline `#[cfg(test)]` unit tests covering AC-2 (bijection across all 6 variants, `HighestTemp` vs `FirstFilament`, empty `used_tools` → `0`, unused tool ignored).
2. Register all **15 keys** in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`) using the exact table in `packet.spec.md` §Design notes:
   - `curr_bed_type` (`"string"`, `wire_type: Some("enum")`, `values: BedType::CONFIG_VALUES`, `default: Some("Cool Plate")`, `SCOPE_PRINTER`, `WHOLE_PRINT_ONLY_SCOPES`, `VectorScope::None`)
   - `bed_temperature_formula` (`"string"`, `wire_type: Some("enum")`, `values: BedTempFormula::CONFIG_VALUES`, `default: Some("by_highest_temp")`, `SCOPE_PRINTER`, `WHOLE_PRINT_ONLY_SCOPES`, `VectorScope::None`)
   - `support_multi_bed_types` (`"bool"`, `default: Some("false")`, `SCOPE_PRINTER`, `WHOLE_PRINT_ONLY_SCOPES`, `VectorScope::None`)
   - 12 plate vectors (`"int"`, `SCOPE_FILAMENT`, `TOOL_CAPABLE_SCOPES`, `VectorScope::Tool`, canonical defaults & bounds; `hot_plate_temp_initial_layer` sets `min: Some(0.0), max: Some(300.0)`).
3. Add the 15 matching `[host_runtime]` rows to `docs/config/host-keys.toml` and add assertions in `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs` locking each key's type, default, and `vector_scope` against `HOST_RUNTIME_KEYS`.
4. Add `p38_p78_bed_temp_bounds` tests in `crates/slicer-scheduler/tests/integration/config_bounds_enforcement_tdd.rs` (registered as `mod config_bounds_enforcement_tdd;` in `crates/slicer-scheduler/tests/integration/main.rs`, run via `--test scheduler_integration`) covering AC-N1 (`"Default Plate"`, `"Glass Plate"`, `"average"`, `121` on `cool_plate_temp_initial_layer` / `supertack_plate_temp`, `-1` on `hot_plate_temp_initial_layer`, `301` on `cool_plate_temp`, `tool_config:0:curr_bed_type`).
5. **Verify:**
   - `cargo test -p slicer-ir --lib -- bed_temp 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd 2>&1 | tee target/test-output.log`

---

## Step 2 — Pre-slice `support_multi_bed_types` compatibility gate in `slicer-runtime`

1. In `crates/slicer-runtime/src/run.rs`:
   - Add `fn collect_used_plate_validation_tools(objects: &[slicer_ir::ObjectMesh], support_tools: &crate::layer_executor::SupportToolSelection, support_enabled: bool) -> BTreeSet<u32>`:
     - For each object: `model_tool_reference(&object.config.data).unwrap_or(0)`, plus `model_tool_reference(&modifier.config_delta.fields)` for each modifier, plus `painted_tool_indices(object)`.
     - Include every `Some(t)` from `support_tools.feature_filaments` (`sparse`, `internal_solid`, `top_surface`, `bottom_surface`, `inner_wall`, `outer_wall`).
     - When `support_enabled`: include `support_tools.support_tool` and `support_tools.interface_tool`.
   - Add `fn validate_bed_plate_compatibility(default: &ResolvedConfig, per_tool: &BTreeMap<u32, ResolvedConfig>, objects: &[slicer_ir::ObjectMesh], support_tools: &crate::layer_executor::SupportToolSelection) -> Result<(), SliceRunError>`:
     - Return `Ok(())` unless `default.extensions.get("support_multi_bed_types") == Some(&ConfigValue::Bool(true))`.
     - Parse `curr_bed_type` via `BedType::parse_config_str` (if absent, return `Ok(())`).
     - Look up `key = bed_type.temp_key()` (other-layers key, matching `Print::validate`'s `get_bed_temp_key`).
     - For each `tool` in `collect_used_plate_validation_tools(...)`: read `Int` from `per_tool.get(&tool).unwrap_or(default).extensions.get(key)` (falling back to `default.extensions.get(key)`).
     - If `value == 0`, return `Err(SliceRunError::config_resolution(format!("Plate {} does not support filament {} ({key} = 0)", bed_type.as_config_str(), tool + 1)))`.
   - Call `validate_bed_plate_compatibility(&default_resolved_config, &per_tool_configs_map, &mesh_ir.objects, &support_tools).map_err(PreparationVisualCaptureError::Slice)?;` inside `run_slice_shared` immediately after `let (relative, support_tools) = resolved_host_options(&default_resolved_config, topology.tool_count);`.
2. **Verify:** create Step 2's integration assertions in `crates/slicer-runtime/tests/integration/bed_temperature_selection_tdd.rs` (registered via `mod` in `crates/slicer-runtime/tests/integration/main.rs` or the binary's root file — verify registration per README gotcha #4) covering AC-3, AC-N3, and AC-N4; run narrow tests after Step 4 rebuilds the guest (or run non-guest unit test of `validate_bed_plate_compatibility` directly here).

---

## Step 3 — Layer-2 bed-temperature transition in `DefaultGCodeEmitter`

1. In `crates/slicer-gcode/src/emit.rs`:
   - Add `fn tool_extension_i64(&self, tool: u32, key: &str) -> Option<i64>` (if not already added by packet 66), mirroring `tool_extension_f32` and reading `ConfigValue::Int`.
   - Add `fn resolve_bed_temperature(&self, first_layer: bool, used_tools: &BTreeSet<u32>, first_extruder_id: u32) -> Option<i64>`:
     - Parse `curr_bed_type` from `self.resolved_config.extensions`; return `None` when absent (AC-N2).
     - Parse `bed_temperature_formula` (default `BedTempFormula::HighestTemp`).
     - Select `key = if first_layer { bed_type.initial_layer_temp_key() } else { bed_type.temp_key() }`.
     - Delegate to `slicer_ir::bed_temp::select_bed_temperature`.
   - Extend `EmitState` with `last_bed_temperature: i64` and `finished_instances: u32` (initialized to `0` wherever `EmitState` is constructed).
   - Inside `emit_instance`:
     - Collect `first_layer_used_tools` from `rows.first()`'s `ordered_entities` (defaulting to `{state.current_tool}` if empty), `first_extruder_id` from `rows.first().and_then(|r| r.ordered_entities.first()).map_or(state.current_tool, |e| e.tool_index)`, and `other_layer_used_tools` from all `rows`' `ordered_entities`.
     - Compute `first_layer_bed_temp = self.resolve_bed_temperature(true, &first_layer_used_tools, first_extruder_id)`.
     - Seed `state.last_bed_temperature`:
       - If `state.finished_instances == 0`: `if matches!(self.flavor, GcodeFlavor::Klipper) { 0 } else { first_layer_bed_temp.unwrap_or(0) }`.
       - Else: `first_layer_bed_temp.unwrap_or(state.last_bed_temperature)` (mirrors `ByObjectTransition` calling `_print_first_layer_bed_temperature(..., wait = false)` before `;OBJECT:`).
     - Track `let mut second_layer_things_done = false;` local to `emit_instance` (shared with packet 66).
     - Immediately after pushing `;LAYER_CHANGE` / `;Z:` / `;HEIGHT:` when `summary.emitted_rows == 2 && !second_layer_things_done`:
       - If `let Some(bed_temp) = self.resolve_bed_temperature(false, &other_layer_used_tools, first_extruder_id)` and `bed_temp != state.last_bed_temperature`:
         - Push `GCodeCommand::Raw { text: format!("M140 S{bed_temp} ; set bed temperature") }`.
         - Update `state.last_bed_temperature = bed_temp`.
       - Set `second_layer_things_done = true`.
     - Increment `state.finished_instances += 1` before returning when `summary.emitted_rows > 0`.
2. Add tests in `crates/slicer-gcode/tests/gcode_emit_tdd.rs` (`second_layer_bed_temperature_*`, `bed_temperature_absent_stays_silent`) and `crates/slicer-gcode/tests/by_object_emission_tdd.rs` (`second_layer_bed_temperature_resets_per_object`) covering AC-4, AC-5 (emitter half), and AC-N2.
3. **Verify:**
   - `cargo test -p slicer-gcode --test gcode_emit_tdd --test by_object_emission_tdd --test gcode_flavor_dialect_tdd 2>&1 | tee target/test-output.log`

---

## Step 4 — `machine-gcode-emit` co-declarations, selection, `PrintStart`, placeholders, and guest rebuild

1. In `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`:
   - Co-declare the 14 read keys (`curr_bed_type`, `bed_temperature_formula`, and the 12 `*_plate_temp` / `*_plate_temp_initial_layer` keys) with **no `default`** and exact matching `type`, `values` / `min` / `max`, `vector_scope`, and `denied_scopes` (matching the `gcode_flavor` precedent).
   - Keep `bed_temperature_initial_layer_single` declared for standalone unit-test and `CONFIG_BLOCK` compatibility (deferral draft tracks eventual retirement).
2. In `modules/core-modules/machine-gcode-emit/src/lib.rs`:
   - Add a pre-walk helper scanning `commands` to collect `(first_layer_used_tools, other_layer_used_tools, first_extruder_id)` (tracking `current_tool` across `ToolChange`, resetting per-object layer count on `;OBJECT:`, falling back to `0..slicer_sdk::host::tool_count()` and `0` when the stream has no `Move` commands).
   - Add `tool_config_int(config, tool, key) -> Option<i64>` reading `config.for_tool(tool).and_then(|v| v.get(key))` with root fallback `config.get(key)` (accepting `ConfigValue::Int`).
   - Resolve `(bed_temp, other_layer_bed_temp)`:
     - When `config.get("curr_bed_type")` is `Some(ConfigValue::String(name))` and `BedType::parse_config_str(name)` succeeds and the plate's initial-layer key is present in `config`: compute both via `slicer_ir::bed_temp::select_bed_temperature` unconditionally.
     - Otherwise (minimal standalone `ConfigView::from_map` fixture): fall back to `config.require_int("bed_temperature_initial_layer_single")?` for both.
   - Populate `base_lookup["bed_temperature_initial_layer_single"]` with `bed_temp.to_string()`. When plate keys are present, also populate `"bed_temperature_initial_layer"`, `"bed_temperature"`, and legacy alias `"first_layer_bed_temperature"` (index 0 for scalar `[key]`, reusing packet 66's `vector_lookup` if present).
   - In `PrintStart`: when `!matches!(flavor, FlavorClass::Klipper)`:
     - Resolve `machine_start_gcode` template first (if present).
     - If `!custom_gcode_sets_temperature(&resolved_start, 140, 190, false)`: emit `format!("M190 S{bed_temp} ; set bed temperature and wait for it to be reached")` **before** pushing `resolved_start`.
     - If `machine_start_gcode` is absent/empty and flavor is non-Klipper: still emit `M190 S{bed_temp} ; set bed temperature and wait for it to be reached` (matches canonical `_print_first_layer_bed_temperature`).
   - In `ByObjectTransition`: existing logic uses the now-plate-selected `bed_temp` with `last_bed_temperature` de-dupe.
   - In the `;LAYER_CHANGE` loop: replace the temporary ticket-138 `last_bed_temperature = bed_temp` stand-in with `last_bed_temperature = other_layer_bed_temp` (removing the stale comment referencing ticket 138).
3. Add `modules/core-modules/machine-gcode-emit/tests/bed_temperature_selection_tdd.rs` covering AC-6 (and verify `machine_gcode_emit_tdd.rs` and `by_object_transition_tdd.rs` stay green via the standalone fallback).
4. Rebuild guest WASM: `cargo xtask build-guests && cargo xtask build-guests --check` (confirm exit `0`).
5. **Verify:**
   - `cargo test -p machine-gcode-emit 2>&1 | tee target/test-output.log`

---

## Step 5 — End-to-end integration tests, legacy default-test update, and doc regeneration

1. Update `crates/slicer-runtime/tests/integration/machine_start_end_gcode_emission_tdd.rs`:
   - `start_gcode_default_substitutes` and `start_block_position_before_extrusion_mode_and_first_g1`: expect canonical Cool Plate default `M190 S35` and `BED=35` (instead of legacy `60`).
   - `substitution_uses_overridden_temp_values`: override `curr_bed_type` / `cool_plate_temp_initial_layer = 65` (instead of raw `bed_temperature_initial_layer_single = 65`) and confirm `M190 S65` and no `BED=35`.
   - `module_manifest_registers_five_keys_with_expected_types_and_defaults` and `new_keys_appear_in_config_block`: keep verifying `; bed_temperature_initial_layer_single = 60` in `CONFIG_BLOCK` while the key remains declared.
2. Complete `crates/slicer-runtime/tests/integration/bed_temperature_selection_tdd.rs` covering AC-3, AC-7, AC-N3, and AC-N4 end-to-end through `run_slice` and the rebuilt `machine-gcode-emit.wasm` (including all 6 plates, 2-tool `CONFIG_BLOCK` comma-separated reconstruction, and `by_object_emission_e2e_tdd`).
3. Regenerate `docs/15_config_keys_reference.md`: `cargo xtask gen-config-docs && cargo xtask gen-config-docs --check`.
4. **Verify:**
   - `cargo test -p slicer-config --test registry_assembly_tdd --test scope_resolution_tdd --test typed_scope_ingestion_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-runtime --test integration -- bed_temperature_selection_tdd machine_start_end_gcode_emission_tdd gcode_header_thumbnail_config_blocks_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-runtime --test e2e -- by_object_emission_e2e_tdd 2>&1 | tee target/test-output.log`

---

## Step 6 — Rule 8 live differential against installed OrcaSlicer and closure gates

1. Verify `target/orca-vendor` is prepared (`prepare_orca_vendor.ps1 -RepoRoot D:\slicerProject\pinch_n_print_cli`, version-gated against `C:\Program Files\OrcaSlicer\orca-slicer.exe`).
2. Run a live differential matrix on synthetic 1-tool and 2-tool models comparing `pnp_cli` vs `C:\Program Files\OrcaSlicer\orca-slicer.exe` (CLI overrides `--key value`, booleans as `--key=0`), recording commands, versions, and a per-case table in the closure record:
   - Default `Cool Plate` (single tool): verify `35` °C start and silent layer-2 transition.
   - Each of the 6 plate types (`Cool Plate`, `Engineering Plate`, `High Temp Plate`, `Textured PEI Plate`, `Textured Cool Plate`, `Supertack Plate`) with distinct `*_initial_layer` and other-layer values.
   - 2-tool `by_highest_temp` vs `by_first_filament` with asymmetric `[60, 80]` initial / `[55, 75]` other.
   - Klipper flavor with equal initial/other (`35` / `35`): verify layer-2 `M140 S35` emits.
   - `support_multi_bed_types=1` with `eng_plate_temp=0` on a used tool (must reject) vs unused tool (must pass), and `eng_plate_temp_initial_layer=0` with `eng_plate_temp=60` (must pass).
   - Negative `hot_plate_temp_initial_layer=-1`: record whether `orca-slicer.exe` accepts or rejects (compare against our `min = 0` decision).
   - If the installed binary disagrees with `OrcaSlicerDocumented` on any case, record both versions and file a ticket rather than picking silently.
3. Run required workspace gates:
   - `cargo build --workspace`
   - `cargo check --workspace --all-targets`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo xtask check-literals`
   - `cargo xtask check-fmt`
   - `cargo xtask check-test-quality --report`
   - `cargo xtask build-guests --check` (confirm exit `0`)
   - `cargo xtask test --summary --workspace`
4. Close the packet (`status: implemented`), appending any divergences to `## Deviations` in `packet.spec.md` and recording the differential table in the closure record.
