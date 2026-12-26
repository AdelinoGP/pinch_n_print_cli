# Implementation Plan: orca-feature-gaps_68_per-extruder-identity-geometry-tool-map

Ordered steps for implementing [`packet.spec.md`](packet.spec.md). Capture every `cargo test` run to `target/test-output.log` (`2>&1 | tee target/test-output.log` / PowerShell `Tee-Object`) per `AGENTS.md` §Test Discipline.

## Step 1: Host schema rows & parsing/validation (`slicer-ir`, `slicer-config`)

1. Edit `crates/slicer-ir/src/resolved_config.rs`:
   - Append two rows to `HOST_RUNTIME_KEYS` (do **not** duplicate existing `printer_extruder_id`):
     - `extruder_offset`: `field_type: "string"`, `scope: SCOPE_PRINTER`, `default: Some("0x0")`, `denied_scopes: EXTRUDER_CAPABLE_SCOPES`, `vector_scope: VectorScope::Extruder`.
     - `physical_extruder_map`: `field_type: "int-list"`, `scope: SCOPE_PRINTER`, `default: None`, `denied_scopes: WHOLE_PRINT_ONLY_SCOPES`, `vector_scope: VectorScope::None`.
   - Add `pub fn parse_extruder_offset_xy(value: &ConfigValue) -> Option<(f64, f64)>` (delegates to existing `parse_orca_point_string` for `ConfigValue::String`).
   - Add `pub fn parse_physical_extruder_map(value: &ConfigValue) -> Result<Vec<u32>, ConfigResolutionError>` (accepts `ConfigValue::List` of `Int`, integral `Float`, or numeric `String`; rejects negative values and non-integers).
   - Update the in-file `HOST_RUNTIME_KEYS` roster tests in `crates/slicer-ir/src/resolved_config.rs`.
2. Edit `crates/slicer-config/src/resolution.rs`:
   - Add `ResolutionError::InvalidExtruderOffset { scope: ConfigScope, value: String }` and `ResolutionError::InvalidPhysicalExtruderMap { index: usize, value: i64 }` (with `Display` arms).
   - Validate any authored `extruder_offset` in `Global` and `Extruder(e)` deltas via `slicer_ir::parse_orca_point_string` (returning `InvalidExtruderOffset` on malformed `"XxY"` strings or non-finite coordinates).
   - Add `pub fn resolve_physical_extruder_map(scoped: &ScopedConfig) -> Result<Vec<u32>, ResolutionError>` (returns `Vec::new()` when unauthored; validates non-negative integer entries when authored, returning `InvalidPhysicalExtruderMap` on invalid values).
3. Update `HOST_RUNTIME_KEYS` roster/eligibility pins:
   - `crates/slicer-config/tests/registry_census_tdd.rs` (re-derive the expected `HOST_RUNTIME_KEYS.len()` from the tree at edit time).
   - `crates/slicer-config/tests/scope_eligibility_tdd.rs` (register `extruder_offset` under extruder-capable and `physical_extruder_map` under whole-print-only expectations).
   - Add `extruder_offset_explodes_per_extruder` to `crates/slicer-config/tests/typed_scope_ingestion_tdd.rs` (AC-1).
   - Add `invalid_extruder_offset_is_fatal` and `invalid_physical_extruder_map_is_fatal` to `crates/slicer-config/tests/scope_resolution_tdd.rs` (AC-N1, AC-N2).
4. Verify:
   - `cargo test -p slicer-ir --lib -- resolved_config imex::tests 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-config --test registry_census_tdd --test scope_eligibility_tdd --test typed_scope_ingestion_tdd --test scope_resolution_tdd 2>&1 | tee target/test-output.log`

## Step 2: `extruder_offset` subtraction & continuity move (`slicer-gcode/src/emit.rs`)

1. Edit `crates/slicer-gcode/src/emit.rs`:
   - Add fields `extruder_configs: BTreeMap<u32, ResolvedConfig>` and `filament_map: Vec<u32>` to `DefaultGCodeEmitter` (initialized empty in `new` and `new_with_config`).
   - Add builders `pub fn with_extruder_configs(mut self, extruder_configs: BTreeMap<u32, ResolvedConfig>) -> Self` and `pub fn with_filament_map(mut self, filament_map: Vec<u32>) -> Self`.
   - Add helper `fn extruder_offset_for_tool(&self, tool: u32) -> (f32, f32)` mapping `tool` → `self.filament_map.get(tool as usize).copied().unwrap_or(0)` → `self.extruder_configs.get(&extruder)` (fallback `self.resolved_config`) → `extensions.get("extruder_offset")` → `slicer_ir::parse_orca_point_string` (default `(0.0, 0.0)`).
   - In `emit_instance`:
     - Track `let mut last_unshifted_xy: Option<(f32, f32)> = None;` across moves in this instance.
     - Keep `e_delta` distance computed from **unshifted** model-space `point` and `prev_point`.
     - Subtract `(ox, oy) = self.extruder_offset_for_tool(active_tool)` from emitted extrusion `Move { x: Some(point.x - ox), y: Some(point.y - oy), .. }` and travel `Move { x: tm.x.map(|x| x - ox), y: tm.y.map(|y| y - oy), .. }`; update `last_unshifted_xy` from unshifted `(point.x, point.y)` / `(tm.x, tm.y)`.
     - On mid-layer `ToolChange { from_tool, to_tool, .. }`, after pushing `GCodeCommand::ToolChange`, if `extruder_offset_for_tool(tc.from_tool) != extruder_offset_for_tool(tc.to_tool)` and `let Some((lx, ly)) = last_unshifted_xy`, push a `Custom("Travel")` continuity move to `(lx - new_ox, ly - new_oy)`.
   - In `emit_inter_object_block`:
     - Subtract `(ox, oy) = self.extruder_offset_for_tool(next_first_tool)` from `next_start` when emitting the inter-object XY travel move.
2. Add tests covering AC-2 and AC-3:
   - `crates/slicer-gcode/tests/gcode_emit_tdd.rs`: `extruder_offset_shifts_xy_and_preserves_e` and `extruder_offset_toolchange_continuity_move` (verify both non-zero offset shifting + unchanged `metadata.filament_used_mm` and zero-offset control emits no continuity move).
   - `crates/slicer-gcode/tests/by_object_emission_tdd.rs`: `extruder_offset_shifts_inter_object_travel`.
3. Verify:
   - `cargo test -p slicer-gcode --test gcode_emit_tdd --test by_object_emission_tdd 2>&1 | tee target/test-output.log`

## Step 3: `physical_extruder_map` remapping (`slicer-gcode/src/serialize.rs`)

1. Edit `crates/slicer-gcode/src/serialize.rs`:
   - Add `physical_extruder_map: Vec<u32>` and `filament_map: Vec<u32>` to `DefaultGCodeSerializer` (initialized empty in `with_extrusion_mode`).
   - Add builders `pub fn with_physical_extruder_map(mut self, map: Vec<u32>) -> Self` and `pub fn with_filament_map(mut self, map: Vec<u32>) -> Self`.
   - Add helper `fn physical_extruder_for(&self, tool: u32) -> u32` with the exact guards in `packet.spec.md` (`is_empty()` or `len() == 1 && [0]` returns `tool`; otherwise `filament_map.get(tool).copied().unwrap_or(tool)` then `physical_extruder_map.get(ext).copied().unwrap_or(ext)`).
   - In `serialize_commands_chunk`, apply `self.physical_extruder_for` to `GCodeCommand::Temperature { tool, celsius, wait }` and `GCodeCommand::ToolChange { to, .. }`.
2. Add tests covering AC-4 and AC-5 in `crates/slicer-gcode/tests/gcode_emit_tdd.rs`:
   - `physical_extruder_map_remaps_tool_and_temp` (swapped `[1, 0]`, multi-filament `filament_map = [0, 0, 1]`, Marlin `M104`/`M109` and RepRapFirmware `G10`).
   - `physical_extruder_map_default_keeps_ams_tools` (empty `[]` and canonical `[0]` preserve `T0..T3`).
3. Verify:
   - `cargo test -p slicer-gcode --test gcode_emit_tdd -- physical_extruder_map_ 2>&1 | tee target/test-output.log`

## Step 4: Runtime wiring, host-keys doc lock, and verification (`slicer-runtime`)

1. Edit `crates/slicer-runtime/src/run.rs` in `run_slice_shared`:
   - Resolve and validate `physical_extruder_map` via `slicer_config::resolution::resolve_physical_extruder_map(&scoped_config)?`.
   - Chain `.with_extruder_configs(per_extruder_configs_map.clone()).with_filament_map(topology.filament_map.clone())` onto `DefaultGCodeEmitter::new_with_config(...)`.
   - Chain `.with_physical_extruder_map(if imex_plan.active { Vec::new() } else { physical_extruder_map }).with_filament_map(topology.filament_map.clone())` onto `DefaultGCodeSerializer::with_extrusion_mode(...)`.
2. Edit `docs/config/host-keys.toml` (add `extruder_offset` and `physical_extruder_map` under `[host_runtime]`) and update `host_runtime_keys_match_constants` in `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs`.
3. Add AC-6 and AC-7 tests to `crates/slicer-runtime/tests/integration/two_tier_tool_identity_run_path_tdd.rs`:
   - `extruder_offset_and_physical_map_end_to_end` (2-extruder `run_slice` checking shifted XY, unchanged `filament_used_mm`, swapped `T1`/`T0`, `CONFIG_BLOCK` values, and single-extruder default silence).
   - `imex_skips_physical_extruder_map` (confirms `is_imex = true` with `printer_extruder_id` is not double-remapped by `physical_extruder_map`).
4. Regenerate config docs and run all gates:
   - `cargo xtask gen-config-docs` then `cargo xtask gen-config-docs --check`
   - `cargo build --workspace`
   - `cargo check --workspace --all-targets`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo xtask check-literals`
   - `cargo xtask check-fmt`
   - `cargo xtask check-test-quality --report`
   - `cargo test -p slicer-ir --lib -- resolved_config imex::tests 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-config --test registry_census_tdd --test scope_eligibility_tdd --test typed_scope_ingestion_tdd --test scope_resolution_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-gcode --test gcode_emit_tdd --test by_object_emission_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-runtime --test integration -- two_tier_tool_identity_run_path_tdd gcode_header_thumbnail_config_blocks_tdd 2>&1 | tee target/test-output.log`

## Step 5: Rule 8 live differential against installed `orca-slicer.exe` (closure gate)

Run at `/swarm` closure (not during packet authoring) using `C:\Program Files\OrcaSlicer\orca-slicer.exe` and presets from `target/orca-vendor` (`prepare_orca_vendor.ps1 -RepoRoot <abs path>`). Record the exact command, OrcaSlicer version, synthetic model(s), and per-case port-vs-Orca table in the packet closure record:

| Case | CLI overrides | Verified parity point |
|---|---|---|
| D1 | Default single-extruder preset (`0x0`, unauthored map) | Zero XY shift, zero continuity moves, unchanged `T0` |
| D2 | 2-extruder preset, `--extruder-offset 0x0,12x-3` | Tool-1 XY shifted by `(-12, +3)`, tool-0 XY unshifted, identical filament extruded (`E` total) |
| D3 | D2 with mid-layer tool change | Continuity `G1`/`G0` move immediately follows toolchange to shifted position |
| D4 | 2-extruder preset, `--physical-extruder-map 1,0` | Logical tool 0 emits `T1` (and `M104 T1` where emitted); logical tool 1 emits `T0` |
| D5 | Single-extruder 4-color AMS with `--physical-extruder-map 0` | `T0..T3` preserved (no collapse to `T0`) |
| D6 | 2-extruder preset with `extruder_offset` and `physical_extruder_map` | `CONFIG_BLOCK` emits matching `extruder_offset` and `physical_extruder_map` lines |
| D7 | 2-object sequential print with D2 offsets | Object 2's inter-object XY travel shifted by `(-12, +3)` |
