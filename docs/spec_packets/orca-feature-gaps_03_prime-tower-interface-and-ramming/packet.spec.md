---
packet: orca-feature-gaps_03_prime-tower-interface-and-ramming
status: implemented
legacy_id: 254b-prime-tower-interface-and-ramming (P02)
---

# Prime-tower interface features, ramming, and tower-temperature control

## Goal

Wire all nine P02 interface / ramming / temperature keys plus ticket [166](../../specs/orca-feature-gap/issues/166-queue-pre-snapshot-source-omissions.md)'s folded `filament_cooling_before_tower` (10 keys total) onto **two existing core modules** — zero new core modules, zero new guest WASM artifacts, zero WIT/IR/typed-`ResolvedConfig` changes:

1. **Seven geometry/ramming/ironing keys on `modules/core-modules/wipe-tower`** (`PostPass::LayerFinalization`): `enable_tower_interface_features` gates an interface purge block whose depth comes from per-tool `filament_tower_interface_purge_volume`, preceded by per-tool `filament_tower_interface_pre_extrusion_dist` travel and per-tool `filament_tower_interface_pre_extrusion_length` lead-in extrusion, and followed — when `prime_tower_flat_ironing` is also on — by an `ExtrusionRole::Ironing` pass covering per-tool `filament_tower_ironing_area` mm². `enable_filament_ramming` (default `true`) prepends a ramming zigzag to each purge block.
2. **Three temperature/cooling keys on `modules/core-modules/machine-gcode-emit`** (`PostPass::GCodePostProcess`, **re-seamed onto packet [66](../orca-feature-gaps_66_per-filament-nozzle-chamber-temperature/packet.spec.md)'s per-tool thermal seam**): `filament_tower_interface_print_temp` (`vector_scope = "tool"`, `-1` resolving canonically to `nozzle_temperature_range_high`), `enable_tower_interface_cooldown_during_tower` (choosing whether the non-blocking `M104` cooldown to `base_temp` lands **before** or **after** the tower wipe run), and `filament_cooling_before_tower` (`vector_scope = "tool"`, dual read as a dynamic/template placeholder and as the post-first-layer `M104` cooling guard).

## Why

Phase 2 re-authoring under ticket [209](../../specs/orca-feature-gap/issues/209-reauthor-prime-tower-stack.md) replaces the legacy draft's design for three concrete reasons:

- **No new `prime-tower-interface` core module (Authoring Rule 4 re-seam).** The legacy draft proposed creating a 25th core module, a new guest crate, and five-crate registration churn solely to push one `GCodeCommand::Temperature`. Since then, packet [66](../orca-feature-gaps_66_per-filament-nozzle-chamber-temperature/packet.spec.md) placed per-tool nozzle temperature (`nozzle_temperature`, `nozzle_temperature_initial_layer`, `tool_config_value`, `vector_lookup`, `used_tools_from_commands`) inside the existing `PostPass::GCodePostProcess` module `machine-gcode-emit`, which already declares `nozzle_temperature_range_high` and already receives `&[GCodeCommand]` and `&mut GcodeOutputBuilder` (with `GcodeOutputBuilder::push_temperature`, `crates/slicer-sdk/src/postpass_builders.rs`). Hosting the three temperature/cooling keys there avoids creating a module for one command, keeps the core-module count unchanged (re-derive from `modules/core-modules/`), and eliminates the legacy `D-254b-2` fiction.
- **Per-filament ADR-0075 scoping supersedes legacy `D-254b-1`.** Implemented packet [`orca-feature-gaps_54_two-tier-extruder-and-tool-config-model`](../orca-feature-gaps_54_two-tier-extruder-and-tool-config-model/packet.spec.md) shipped `VectorScope::Tool`, `ConfigView::for_tool`, and `config_block_map_with_scopes` (`crates/slicer-config/src/lib.rs`). All six `filament_*` keys are now properly declared with `vector_scope = "tool"` and `denied_scopes = ["object", "layer_range", "modifier", "paint_semantic"]`.
- **Two canonical bugs in the legacy draft fixed by re-reading `OrcaSlicerDocumented`:**
  1. Legacy `D-254b-2` claimed `filament_tower_interface_print_temp = -1` meant "no override" because the port had no nozzle-temperature model. In canonical `WipeTower::set_extruder` (`WipeTower.cpp`) and `WipeTower2::set_extruder` (`WipeTower2.cpp`), `-1` resolves to `nozzle_temperature_range_high.get_at(idx)` — which is **already declared** in `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml` (`default = 240`).
  2. Legacy AC-8 placed the temperature command "before the toolchange vs before the first `WipeTower` move". Canonical `WipeTower2::tool_change` (`WipeTower2.cpp`) actually emits blocking `M109 S<interface_temp>` before the wipe (unless `wait_for_temp_on_wipe_tower` already blocked at the tower park), and uses `enable_tower_interface_cooldown_during_tower` to choose whether non-blocking `M104 S<base_temp>` fires **before** `toolchange_Wipe` (`true`, cooling down during the tower wipe) or **after** `toolchange_Wipe` (`false`, default).

## Scope

- In:
  - `modules/core-modules/wipe-tower/wipe-tower.toml`: 7 new `[config.schema.*]` tables (see disposition table).
  - `modules/core-modules/wipe-tower/src/lib.rs`: read the 7 keys (using `config.for_tool(tc.to_tool)` for the 4 `vector_scope = "tool"` keys, with root `config.get` fallback for unit tests); extend `generate_purge_paths` with `effective_volume` substitution (using `filament_tower_interface_purge_volume` when `enable_tower_interface_features` is on), lead-in travel, lead-in extrusion, ramming zigzag (`enable_filament_ramming`, default `true`), and trailing `ExtrusionRole::Ironing` pass (`enable_tower_interface_features && prime_tower_flat_ironing`). Respect `belt_floor.clip_polyline_above_floor` and `belt_purge_tower_enabled` early return (late-merge delta).
  - `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`: 3 new `[config.schema.*]` tables (`filament_tower_interface_print_temp`, `enable_tower_interface_cooldown_during_tower`, `filament_cooling_before_tower`).
  - `modules/core-modules/machine-gcode-emit/src/lib.rs`:
    - Resolve `interface_print_temp(tool)` via `config.for_tool(tool)` with `-1` → `nozzle_temperature_range_high(tool)` and `base_temp(tool)` via packet 66's `nozzle_temperature` / `nozzle_temperature_initial_layer` helper (`on_first_layer = layer_num <= 1`).
    - Detect maximal `ExtrusionRole::WipeTower` runs in `commands` (treating intervening non-extruding moves as part of the run so a single tower block is not over-split).
    - Emit `GcodeOutputBuilder::push_temperature` for interface temperature (`wait: true`, skipped when `wait_for_temp_on_wipe_tower` is active on the run — coordinated with packet `_20`) and cooldown `M104` (`wait: false`) to `base_temp` **before** the run's wipe extrusions when `enable_tower_interface_cooldown_during_tower == true` or **after** the run when `false`.
    - Publish `filament_cooling_before_tower` in `vector_lookup` (and zero it in `site_lookup` when `layer_num <= 1` or on interface layers, matching `GCode.cpp::WipeTowerIntegration::append_tcr` / `append_tcr2`), and emit non-blocking `M104` (`wait: false`) to `base_temp` at tower entry on non-first-layer, non-interface runs when `filament_cooling_before_tower(tool) > 0.0` (canonical `WipeTower::toolchange_wipe_new`'s `should_heating` guard; heating-time speed scaling is commented out in canonical `WipeTower.cpp` and is not fabricated).
  - Tests: extend `modules/core-modules/wipe-tower/tests/wipe_tower_config_schema_tdd.rs` (created by `_20`), `modules/core-modules/wipe-tower/tests/wipe_tower_tdd.rs`, `modules/core-modules/machine-gcode-emit/tests/machine_gcode_emit_tdd.rs` (or a new standalone `modules/core-modules/machine-gcode-emit/tests/prime_tower_interface_temp_tdd.rs`), `crates/slicer-scheduler/tests/integration/config_bounds_enforcement_tdd.rs`, and `crates/slicer-runtime/tests/contract/config_view_binding_tdd.rs`.
  - Rebuild `wipe-tower` and `machine-gcode-emit` guest WASM via `cargo xtask build-guests`.
  - Regenerate `docs/15_config_keys_reference.md` via `cargo xtask gen-config-docs`.
- Out:
  - Per-layer depth model, `prime_tower_infill_gap`, `prime_tower_brim_width`, `prime_tower_enable_framework`, `prime_tower_skip_points`, `wipe_tower_bridging`, `wipe_tower_no_sparse_layers`, `wipe_tower_filament`, `timelapse_type`, `wait_for_temp_on_wipe_tower`, `tool_change_on_wipe_tower`, `filament_prime_volume`, and `bed_exclude_area` tower check — owned by [`orca-feature-gaps_20_prime-tower-body-parity`](../orca-feature-gaps_20_prime-tower-body-parity/packet.spec.md).
  - Wall shapes, rotation, and `wipe_tower_extra_flow` — owned by [`orca-feature-gaps_04_wipe-tower-geometry-keys`](../orca-feature-gaps_04_wipe-tower-geometry-keys/packet.spec.md).
  - Canonical's MMU-gated multi-stage unload/load cooling state machine (`WipeTower2::toolchange_Unload` / `toolchange_Load`) — deferred (see ticket 209 Answer Rule 9 draft).
  - Heating-time speed scaling commented out in `WipeTower::toolchange_wipe_new` (`//wipe_speed *= speed_factor;`) — inactive in canonical too, not implemented.
  - Zero `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`) edits (Authoring Rule 2); confirmed zero twins exist for these 10 keys.
  - Zero new core modules, zero WIT changes, zero new typed `ResolvedConfig` fields.

## Depends on

- [`orca-feature-gaps_54_two-tier-extruder-and-tool-config-model`](../orca-feature-gaps_54_two-tier-extruder-and-tool-config-model/packet.spec.md) (`status: implemented`) — supplies `VectorScope::Tool`, `ConfigView::for_tool`, `slicer_sdk::host::tool_count()`, and `config_block_map_with_scopes`.
- [`orca-feature-gaps_66_per-filament-nozzle-chamber-temperature`](../orca-feature-gaps_66_per-filament-nozzle-chamber-temperature/packet.spec.md) (`status: draft`, FORWARD-DEP) — supplies `nozzle_temperature`, `nozzle_temperature_initial_layer` (`vector_scope = "tool"`), `tool_config_value`, `vector_lookup`, and `used_tools_from_commands` in `modules/core-modules/machine-gcode-emit/src/lib.rs`.
- [`orca-feature-gaps_20_prime-tower-body-parity`](../orca-feature-gaps_20_prime-tower-body-parity/packet.spec.md) (`status: draft`, FORWARD-DEP) — supplies `plan_tower_depths`, the `depth_offset` / `block_depth` parameters on `generate_purge_paths`, `prime_tower_infill_gap` (ramming `y_step`), `wipe_tower_config_schema_tdd.rs`, and `wait_for_temp_on_wipe_tower` (whose active flag suppresses duplicate blocking `M109` here). Recommended landing order: `66` → `20` → `03` → `04`.

## Design notes

### Key disposition table (Authoring Rules 1, 3, 6)

Zero declaration-only keys. `TOOL_CAPABLE = ["object", "layer_range", "modifier", "paint_semantic"]`, `WHOLE_PRINT_ONLY = ["object", "layer_range", "modifier", "paint_semantic", "extruder", "tool"]`.

| Key | Owner module | Type | Default | Bounds | `vector_scope` | `denied_scopes` | Canonical read site (`OrcaSlicerDocumented`) | Non-default AC |
|---|---|---|---|---|---|---|---|---|
| `enable_tower_interface_features` | `wipe-tower` | `bool` | `false` | — | `"none"` | `WHOLE_PRINT_ONLY` | `WipeTower.cpp::WipeTower` ctor (`m_use_gap_wall` cluster) & `set_extruder`; `WipeTower2.cpp::WipeTower2` ctor & `tool_change` | AC-3, AC-4, AC-5, AC-6 |
| `enable_filament_ramming` | `wipe-tower` | `bool` | `true` | — | `"none"` | `WHOLE_PRINT_ONLY` | `WipeTower2.cpp::WipeTower2` ctor, `toolchange_Unload`, `toolchange_Load`, `tool_ramming_enabled` | AC-7 (`false`) |
| `prime_tower_flat_ironing` | `wipe-tower` | `bool` | `false` | — | `"none"` | `WHOLE_PRINT_ONLY` | `WipeTower.cpp::WipeTower` ctor (`m_flat_ironing = m_flat_ironing && m_use_gap_wall`) & `toolchange_wipe_new` | AC-6 |
| `filament_tower_interface_pre_extrusion_dist` | `wipe-tower` | `float` | `10.0` | `min = 0.0` | `"tool"` | `TOOL_CAPABLE` | `WipeTower.cpp::set_extruder`, `WipeTower2.cpp::set_extruder` & `tool_change` | AC-4 |
| `filament_tower_interface_pre_extrusion_length` | `wipe-tower` | `float` | `0.0` | `min = 0.0` | `"tool"` | `TOOL_CAPABLE` | `WipeTower.cpp::set_extruder`, `WipeTower2.cpp::set_extruder` & `tool_change`, `GCode.cpp::WipeTowerIntegration::append_tcr` | AC-5 |
| `filament_tower_interface_purge_volume` | `wipe-tower` | `float` | `20.0` | `min = 0.0` | `"tool"` | `TOOL_CAPABLE` | `WipeTower2.cpp::set_extruder`, `GCode.cpp::WipeTowerIntegration::append_tcr` & `GCode::set_extruder` | AC-3 |
| `filament_tower_ironing_area` | `wipe-tower` | `float` | `4.0` | `min = 0.0` | `"tool"` | `TOOL_CAPABLE` | `WipeTower.cpp::set_extruder` (`flat_iron_area`), `WipeTower2.cpp::set_extruder` (`tower_ironing_area`) | AC-6 |
| `filament_tower_interface_print_temp` | `machine-gcode-emit` | `int` | `-1` | `min = -1` | `"tool"` | `TOOL_CAPABLE` | `WipeTower.cpp::set_extruder`, `WipeTower2.cpp::set_extruder` (`-1` → `nozzle_temperature_range_high`) & `tool_change`, `GCode.cpp::WipeTowerIntegration::append_tcr` / `append_tcr2` | AC-8, AC-9 |
| `enable_tower_interface_cooldown_during_tower` | `machine-gcode-emit` | `bool` | `false` | — | `"none"` | `WHOLE_PRINT_ONLY` | `WipeTower2.cpp::WipeTower2` ctor & `tool_change` (cooldown `M104` before vs after `toolchange_Wipe`) | AC-8 |
| `filament_cooling_before_tower` *(from 166)* | `machine-gcode-emit` | `float` | `10.0` | — | `"tool"` | `TOOL_CAPABLE` | `WipeTower.cpp::set_extruder` & `toolchange_wipe_new` (`should_heating`); `GCode.cpp::update_placeholder_parser_with_variant_params` & `WipeTowerIntegration::append_tcr` / `append_tcr2` (zeroed on contact/layer 0) | AC-10 |

Note on `enable_tower_interface_features` cross-module visibility: `machine-gcode-emit` only fires the interface `M109` / cooldown `M104` sequence when interface temperature overrides are active on a wipe-tower run; declare `enable_tower_interface_features` as a reader-only co-declaration on `machine-gcode-emit.toml` with the **identical** schema (`type = "bool"`, `default = false`, `vector_scope = "none"`, `denied_scopes = WHOLE_PRINT_ONLY`) so `assemble_registry` (`crates/slicer-config/src/lib.rs`) reconciles both cleanly and `machine-gcode-emit` never fires interface temperature changes when `enable_tower_interface_features` is `false`.

### Part 1 — Interface block and ramming inside `wipe-tower`

Within a purge block's planned Y band `[depth_offset, depth_offset + block_depth)` (supplied by `_20`'s `plan_tower_depths`), `generate_purge_paths` resolves the four per-tool parameters for incoming tool `tc.to_tool` via `config.for_tool(tc.to_tool)` (falling back to root `config.get(key)` for unit tests without child tool views):

1. **Volume source:** `effective_volume = if interface_features { interface_purge_volume_for(tc.to_tool) } else { purge_volume_for(tc.from_tool, tc.to_tool) }` (still respecting `_20`'s `filament_prime_volume` fallback when `interface_features` is `false`, and `effective_purge_volume` flush-into / minimal-purge floor).
2. **Lead-in travel:** when `interface_features` is on, the leading zero-E travel entity spans `pre_extrusion_dist_for(tc.to_tool)` mm into the block start (clamped only if degenerate); when off, identical to `_20`.
3. **Lead-in extrusion:** when `interface_features && pre_extrusion_length_for(tc.to_tool) > 0.0`, emit one `ExtrusionRole::WipeTower` lead-in entity of that path length (`flow_factor = 1.0`), clamped to `tower_width` (matching canonical `WipeTower2::tool_change`'s `std::max(cleaning_box.ld.x(), std::min(cleaning_box.rd.x(), target_x))`).
4. **Ramming zigzag:** when `enable_filament_ramming` (canonical default `true`), emit a boustrophedon zigzag over the block's leading `y_step = (prime_tower_infill_gap / 100.0) * line_width` band at `flow_factor = 1.0` (mirroring canonical `WipeTower::toolchange_Unload`'s use of `m_extra_spacing` as its `y_step`). When `false`, omit it.
5. **Scan lines:** unchanged from `_20`, starting after the leading stages within the band.
6. **Flat ironing:** when `interface_features && prime_tower_flat_ironing`, append an `ExtrusionRole::Ironing` boustrophedon pass covering `ironing_span = (ironing_area_for(tc.to_tool) / tower_width).min(block_depth)` mm of depth at the block's scan pitch.
7. **Belt clipping (late-merge delta):** if `self.belt_floor.is_some()`, pass all newly emitted entities (including lead-in, ramming, and ironing) through `belt_floor.clip_polyline_above_floor`, matching existing `generate_purge_paths`.

Fixed within-block order: `travel → lead-in → ramming → scan lines → ironing`.

### Part 2 — Interface temperature and cooling inside `machine-gcode-emit`

Inside `run_gcode_postprocess` (`modules/core-modules/machine-gcode-emit/src/lib.rs`), reusing packet 66's `tool_config_value`, `vector_lookup`, and `nozzle_temperature` / `nozzle_temperature_initial_layer` helpers:

- **Maximal wipe-tower run scan:** walk `commands`, grouping contiguous `GCodeCommand::Move { role: ExtrusionRole::WipeTower, .. }` spans (allowing intervening non-extruding moves — `flow_factor == 0.0` or `Retract` — inside the same run so a single purge block is never split into multiple runs), recording the active `tool` from the preceding `GCodeCommand::ToolChange { to, .. }` (default `0`) and the layer index (`layer_num`, 1-based).
- **Resolved temperatures for `tool`:**
  - `base_temp = if layer_num <= 1 || nozzle_temp == 0 { init_temp } else { nozzle_temp }`.
  - `interface_temp = { let raw = filament_tower_interface_print_temp(tool); if raw == -1 { nozzle_temperature_range_high(tool) } else { raw } }`.
- **Interface temp & cooldown sequence** (only when `enable_tower_interface_features == true && interface_temp > 0 && interface_temp != base_temp`):
  - Before the run's wipe moves: if `!wait_for_temp_on_wipe_tower` (packet `_20`), emit `output.push_temperature(tool, interface_temp as f32, true)` (`M109` wait).
  - If `enable_tower_interface_cooldown_during_tower == true`: emit `output.push_temperature(tool, base_temp as f32, false)` (`M104` no-wait) immediately **before** the run's wipe moves (cools down *during* the tower).
  - If `enable_tower_interface_cooldown_during_tower == false` (default): emit `output.push_temperature(tool, base_temp as f32, false)` (`M104` no-wait) immediately **after** the run's last move (cools down *after* the tower).
- **`filament_cooling_before_tower` dual read:**
  - Populate `vector_lookup["filament_cooling_before_tower"]` across `0..slicer_sdk::host::tool_count()` for template substitution (`[filament_cooling_before_tower]`, `[filament_cooling_before_tower[i]]`). At `InjectionSite::FilamentChange`, zero the placeholder value when `layer_num <= 1 || enable_tower_interface_features` (canonical `GCode.cpp::WipeTowerIntegration::append_tcr` / `append_tcr2`).
  - On any wipe-tower run where `layer_num > 1 && !enable_tower_interface_features && filament_cooling_before_tower(tool) > 0.0`, emit `output.push_temperature(tool, base_temp as f32, false)` at run entry (canonical `WipeTower::toolchange_wipe_new`'s `should_heating` guard).

### Recorded divergences (re-derive `DEV-###` IDs at closure via `rg -o '^\| DEV-[0-9]{3}' docs/DEVIATION_LOG.md | sort -u | tail -1`)

- **Flat-ironing conjunction operand:** canonical ANDs `prime_tower_flat_ironing` with `m_use_gap_wall` (derived from `prime_tower_skip_points`). This packet preserves the conjunction shape using `enable_tower_interface_features && prime_tower_flat_ironing`.
- **Ramming zigzag only (not staged MMU unload/load):** canonical `WipeTower2::toolchange_Unload` / `toolchange_Load` run a multi-stage retraction state machine with cooling moves. This packet emits the ramming zigzag using canonical's `y_step` basis (`m_extra_spacing`); staged unload/load is deferred (Rule 9 draft returned with ticket 209).
- **Re-seam onto `machine-gcode-emit`:** canonical emits interface temperature from `GCode::set_extruder` / `WipeTowerIntegration::append_tcr` inside the G-code writer. Hosting it on `machine-gcode-emit` respects PnP's `LayerFinalization` vs `GCodePostProcess` separation and reuses packet 66's per-tool thermal seam without creating a 25th core module.

### Guest WASM & coordinate constraints

- Coordinate system: `wipe-tower` operates in plain mm floats (`Point3WithWidth`, `tower_x`, `tower_width`); never port canonical `scale_()` / `unscale()` (`docs/08_coordinate_system.md`).
- Guest WASM: editing `wipe-tower/{wipe-tower.toml, src/lib.rs}` or `machine-gcode-emit/{machine-gcode-emit.toml, src/lib.rs}` dirties both guests. Run `cargo xtask build-guests --check` and judge strictly by exit code (`0` fresh, `1` stale, `3` infra error; `AGENTS.md` §Guest WASM Staleness).

## OrcaSlicer references

Read from `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` by file + function name (never line numbers):

- `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` `init_fff_params`: declarations, types, defaults, and bounds for all 10 keys.
- `OrcaSlicerDocumented/src/libslic3r/GCode/WipeTower.cpp` `WipeTower::WipeTower` ctor (`m_flat_ironing && m_use_gap_wall`), `WipeTower::set_extruder` (`-1` → `nozzle_temperature_range_high`, `filament_cooling_before_tower`), `WipeTower::toolchange_wipe_new` (`should_heating`, commented-out `speed_factor`), `WipeTower::toolchange_Unload` (`y_step` from `m_extra_spacing`).
- `OrcaSlicerDocumented/src/libslic3r/GCode/WipeTower2.cpp` `WipeTower2::WipeTower2` ctor (`m_enable_filament_ramming`, `m_enable_tower_interface_cooldown_during_tower`), `WipeTower2::set_extruder` (`-1` → `nozzle_temperature_range_high`, `tower_ironing_area`, `tower_interface_pre_extrusion_*`), `WipeTower2::tool_change` (interface `M109`, `!m_wait_for_temp_on_wipe_tower` guard, `cooldown_during_tower` before-vs-after `toolchange_Wipe`, clamped pre-extrusion lead-in).
- `OrcaSlicerDocumented/src/libslic3r/GCode.cpp` `WipeTowerIntegration::append_tcr` / `append_tcr2` (`filament_cooling_before_tower` zeroing on `is_contact || m_layer_index == 0`), `GCode::update_placeholder_parser_with_variant_params` (`filament_cooling_before_tower` vector placeholder).

## Acceptance criteria

All tests follow `docs/22_test_quality.md`: independent hand-derived expectations, no self-referential oracles, no vacuous loops, no silent skips, and test comments naming the canonical oracle function.

- **AC-1** Manifest schema guard (`wipe-tower`). `modules/core-modules/wipe-tower/wipe-tower.toml` declares all 7 `wipe-tower` keys with exact `type`, `default`, `min`, `vector_scope`, and `denied_scopes` from the disposition table (4 `filament_tower_*` keys with `vector_scope = "tool"`). `cargo test -p wipe-tower --test wipe_tower_config_schema_tdd 2>&1 | tee target/test-output.log`
- **AC-2** Manifest schema guard (`machine-gcode-emit`) & unchanged core-module count. `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml` declares `filament_tower_interface_print_temp`, `enable_tower_interface_cooldown_during_tower`, `filament_cooling_before_tower`, and co-declares `enable_tower_interface_features` identically to `wipe-tower.toml`; `assemble_registry` reconciles both cleanly; `core_modules_directory_is_discoverable_and_all_load` stays unchanged (no new module directory). `cargo test -p slicer-config --test registry_assembly_tdd 2>&1 | tee target/test-output.log` and `cargo test -p slicer-scheduler --test scheduler_integration -- manifest_ingestion_tdd 2>&1 | tee target/test-output.log`
- **AC-3** Interface purge volume & per-tool selection. With `enable_tower_interface_features = true`, `prime_volume = 20.0`, tool 0 `filament_tower_interface_purge_volume = 40.0`, and tool 1 `filament_tower_interface_purge_volume = 60.0`: tool 0's block depth is computed from `40.0` (2× default `prime_volume`) and tool 1's from `60.0` (3×); with `enable_tower_interface_features = false`, both use `prime_volume`. `cargo test -p wipe-tower --test wipe_tower_tdd 2>&1 | tee target/test-output.log`
- **AC-4** Per-tool pre-extrusion travel distance. With `enable_tower_interface_features = true`, tool 0 `filament_tower_interface_pre_extrusion_dist = 25.0`, tool 1 `12.0`: each block's leading `flow_factor = 0.0` travel spans `25.0` mm (tool 0) and `12.0` mm (tool 1) respectively; with the gate off, travel matches `_20` verbatim. `cargo test -p wipe-tower --test wipe_tower_tdd 2>&1 | tee target/test-output.log`
- **AC-5** Per-tool pre-extrusion lead-in length & width clamp. With `enable_tower_interface_features = true` and `filament_tower_interface_pre_extrusion_length = 5.0` (and `120.0` exceeding `tower_width = 60.0`): emits one extruding lead-in entity (`flow_factor = 1.0`, `ExtrusionRole::WipeTower`) of length `5.0` mm (and clamped to `60.0` mm for `120.0`); at default `0.0`, emits none. `cargo test -p wipe-tower --test wipe_tower_tdd 2>&1 | tee target/test-output.log`
- **AC-6** Flat ironing conjunction & per-tool area. With `enable_tower_interface_features = true`, `prime_tower_flat_ironing = true`, and `filament_tower_ironing_area = 9.0` on a `tower_width = 60.0` tower: emits a trailing `ExtrusionRole::Ironing` boustrophedon pass spanning `9.0 / 60.0 = 0.15` mm (clamped to `block_depth`); emits **zero** `Ironing` entities when either `prime_tower_flat_ironing = false` **or** `enable_tower_interface_features = false`. `cargo test -p wipe-tower --test wipe_tower_tdd 2>&1 | tee target/test-output.log`
- **AC-7** Ramming zigzag default-on & opt-out. With `enable_filament_ramming = true` (canonical default), exactly one ramming zigzag precedes each block's scan lines spanning leading `y_step = (prime_tower_infill_gap / 100.0) * line_width` at `flow_factor = 1.0`; with `enable_filament_ramming = false`, zero ramming entities are emitted. Fixed order verified: `travel → lead-in → ramming → scan lines → ironing`. `cargo test -p wipe-tower --test wipe_tower_tdd 2>&1 | tee target/test-output.log`
- **AC-8** Interface temperature (`M109`) & `cooldown_during_tower` placement in `machine-gcode-emit`. With `enable_tower_interface_features = true`, `nozzle_temperature = [210, 220]`, `filament_tower_interface_print_temp = [250, 260]`, and `wait_for_temp_on_wipe_tower = false`:
  - `enable_tower_interface_cooldown_during_tower = true` emits `Temperature { tool: 0, celsius: 250.0, wait: true }` then `Temperature { tool: 0, celsius: 210.0, wait: false }` immediately **before** the first `WipeTower` move of the run.
  - `enable_tower_interface_cooldown_during_tower = false` emits `Temperature { tool: 0, celsius: 250.0, wait: true }` **before** the run and `Temperature { tool: 0, celsius: 210.0, wait: false }` immediately **after** the run's last move.
  - Intervening non-extruding move inside a wipe block does not split the run into two `Temperature` pairs.
  - With `wait_for_temp_on_wipe_tower = true`, the duplicate `wait: true` command is suppressed (deferred to `_20`'s park wait) while the `cooldown_during_tower` `wait: false` command remains emitted.
  - `cargo test -p machine-gcode-emit --test prime_tower_interface_temp_tdd 2>&1 | tee target/test-output.log`
- **AC-9** Canonical `-1` sentinel resolves to `nozzle_temperature_range_high`. With `enable_tower_interface_features = true`, `filament_tower_interface_print_temp = -1`, `nozzle_temperature = 200`, and `nozzle_temperature_range_high = 245` (tool 0) / `270` (tool 1): tool 0 emits `Temperature { tool: 0, celsius: 245.0, wait: true }` and tool 1 emits `Temperature { tool: 1, celsius: 270.0, wait: true }`. When `nozzle_temperature_range_high == nozzle_temperature`, zero commands are emitted. `cargo test -p machine-gcode-emit --test prime_tower_interface_temp_tdd 2>&1 | tee target/test-output.log`
- **AC-10** `filament_cooling_before_tower` dual read (placeholder + `M104` guard). With `filament_cooling_before_tower = [12.0, 0.0]`:
  - In `machine_start_gcode`: `[filament_cooling_before_tower]` → `12`, `[filament_cooling_before_tower[1]]` → `0`.
  - In `change_filament_gcode`: on `layer_num == 1` or when `enable_tower_interface_features = true`, placeholder evaluates to `0` (canonical `append_tcr` zeroing); on `layer_num >= 2` with `enable_tower_interface_features = false`, tool 0 emits `Temperature { tool: 0, celsius: base_temp, wait: false }` at run entry and tool 1 (`0.0`) emits nothing.
  - `cargo test -p machine-gcode-emit --test prime_tower_interface_temp_tdd 2>&1 | tee target/test-output.log`
- **AC-11** Bounds & scope rejections + generated docs. `filament_tower_interface_purge_volume = -1.0`, `filament_tower_ironing_area = -1.0`, `filament_tower_interface_pre_extrusion_dist = -1.0`, `filament_tower_interface_print_temp = -2`, and `tool_config:0:enable_filament_ramming = false` (denied scope) fail validation naming the key; `filament_tower_interface_print_temp = -1` and `tool_config:1:filament_tower_interface_purge_volume = 35.0` succeed. `docs/15_config_keys_reference.md` lists all 10 keys under their owners and `--check` exits 0. `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd 2>&1 | tee target/test-output.log`
- **AC-N1** Cross-module leakage guard. A `LoadedModule` declaring none of these keys sees `None` for all of them from `bind_module_config_view`. `cargo test -p slicer-runtime --test contract -- config_view_binding_tdd 2>&1 | tee target/test-output.log`
- **AC-N2** Inert without tower moves. A command stream with zero `ExtrusionRole::WipeTower` moves emits zero `Temperature` commands from this logic even with `enable_tower_interface_features = true` and `filament_tower_interface_print_temp = 250`. `cargo test -p machine-gcode-emit --test prime_tower_interface_temp_tdd 2>&1 | tee target/test-output.log`
- **AC-N3** Belt-printer compatibility. With `belt_floor = Some(_)` and `belt_purge_tower_enabled = true`, `WipeTower::run_finalization` returns early (zero entities); with `belt_purge_tower_enabled = false`, lead-in/ramming/ironing entities are clipped via `belt_floor.clip_polyline_above_floor`. `cargo test -p wipe-tower --test wipe_tower_tdd 2>&1 | tee target/test-output.log`

## Verification

Capture every `cargo test` run with `2>&1 | tee target/test-output.log` and confirm `rg 'test result: ok\. [1-9]' target/test-output.log` (never bare `| grep -E "^test result"`).

- `cargo test -p wipe-tower --test wipe_tower_config_schema_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p wipe-tower --test wipe_tower_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p machine-gcode-emit --test prime_tower_interface_temp_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-config --test registry_assembly_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-scheduler --test scheduler_integration -- manifest_ingestion_tdd config_bounds_enforcement_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test contract -- config_view_binding_tdd 2>&1 | tee target/test-output.log`
- `cargo xtask gen-config-docs --check`
- `cargo xtask build-guests --check` (exit `0` after rebuilding `wipe-tower` and `machine-gcode-emit`)
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-fmt`
- `cargo xtask check-test-quality`
- **Rule 8 live differential** against installed `C:\Program Files\OrcaSlicer\orca-slicer.exe` (presets from `target/orca-vendor`), executed at `/swarm` closure per `implementation-plan.md` Step 5.

## Docs impact

- `docs/15_config_keys_reference.md`: regenerate via `cargo xtask gen-config-docs` (adds 7 rows under `wipe-tower`, 3 rows + shared `enable_tower_interface_features` under `machine-gcode-emit`). Verify: `cargo xtask gen-config-docs --check`.
- `docs/DEVIATION_LOG.md`: append rows (IDs re-derived at write time via `rg -o '^\| DEV-[0-9]{3}' docs/DEVIATION_LOG.md | sort -u | tail -1`) for flat-ironing conjunction operand, ramming zigzag vs staged MMU unload/load, and `machine-gcode-emit` re-seam if output-affecting.

## Implementation closure record (2026-12-28)

Implemented on branch `pkt/03-prime-tower-interface-and-ramming`.

### Files changed

- `modules/core-modules/wipe-tower/wipe-tower.toml`: declared the seven interface/ramming/ironing keys with canonical types, defaults, bounds, vector scopes (`enable_tower_interface_features`, `enable_filament_ramming`, `prime_tower_flat_ironing` whole-print-only; four `filament_tower_*` keys `vector_scope = "tool"` / `TOOL_CAPABLE`).
- `modules/core-modules/wipe-tower/src/lib.rs`: added the seven reads (four via `read_tool_float_map` over root lists and scoped `for_tool` child views, canonical defaults 10.0/0.0/20.0/4.0/10.0), `effective_purge_volume` interface-volume substitution, and `generate_purge_paths_in_block` order `travel -> lead-in extrusion -> ramming zigzag -> scan lines -> trailing Ironing pass` inside the planned Y band; belt-floor clipping now covers the new lead-in/ramming/ironing entities.
- `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`: declared `filament_tower_interface_print_temp`, `enable_tower_interface_cooldown_during_tower`, `filament_cooling_before_tower`, and co-declared `enable_tower_interface_features` identically to `wipe-tower.toml`.
- `modules/core-modules/machine-gcode-emit/src/lib.rs`: added `filament_cooling_before_tower` to the placeholder vector table, FilamentChange-use zeroing (layer 1 or interface features) for scalar and vector spellings, `interface_temperature` (`-1` -> `nozzle_temperature_range_high`), `scan_wipe_tower_runs` maximal run grouping (non-extruding moves, retracts, annotation comments/raw skipped inside a run; extruding other-role moves, `;TYPE:` markers, toolchanges, layer markers close it), and run-entry/exit interface M109 (`wait: true`, suppressed when `wait_for_temp_on_wipe_tower` defers to packet 20's park wait), cooldown M104 before/after the run, and post-first-layer `filament_cooling_before_tower` entry M104; packet 20's park wait now resolves the interface temperature when interface features are active.
- Tests:
  - `modules/core-modules/machine-gcode-emit/tests/prime_tower_interface_temp_tdd.rs` (new, AC-8, AC-9, AC-10, AC-N2).
  - `modules/core-modules/wipe-tower/tests/wipe_tower_tdd.rs` (AC-3..AC-7, AC-N3, plus scoped `for_tool` child-view coverage; updated existing count helpers for canonical-default-on ramming).
  - `modules/core-modules/wipe-tower/tests/wipe_tower_config_schema_tdd.rs` (AC-1, AC-2 manifest half / shared-gate reconciliation fields).
  - `modules/core-modules/wipe-tower/tests/finalization_live_tdd.rs` (two-point scan-row filtering and hand-derived ramming-zigzag volume accounting for the default-on ramming entity).
  - `modules/core-modules/wipe-tower/src/lib.rs` unit test (`emits_prime_tower_role_marker` 17 = travel + ramming + 15 rows; `scan_line_count` two-point positive-flow row counter).
  - `crates/slicer-config/tests/registry_assembly_tdd.rs` (`shared_enable_tower_interface_features_reconciles`, AC-2).
  - `crates/slicer-scheduler/tests/integration/config_bounds_enforcement_tdd.rs` (`p03_prime_tower_interface_bounds_and_scopes`, AC-11).
  - `crates/slicer-runtime/tests/contract/config_view_binding_tdd.rs` (`prime_tower_interface_keys_do_not_leak_to_undeclaring_modules`, AC-N1).
- `docs/15_config_keys_reference.md`: regenerated via `cargo xtask gen-config-docs` (506 module keys, 82 host keys, 33 Orca deviations; all 11 new declarations appear under their owners).
- `docs/DEVIATION_LOG.md`: appended `DEV-222`..`DEV-225` (IDs re-derived at write time as `DEV-222` next free after `DEV-221`) for flat-ironing conjunction operand, ramming zigzag vs staged MMU unload/load, `machine-gcode-emit` re-seam (output-affecting run scope), and lead-in path-length vs canonical E semantics.

### Deviations from the authored plan

- **Ramming entity shape:** implemented as one four-point boustrophedon `ExtrusionPath3D` per purge block spanning `[y_min, y_min + y_step]` where `y_step = (prime_tower_infill_gap / 100.0) * line_width`; matches AC-7 (`exactly one ramming zigzag` spanning the leading `y_step` band at `flow_factor = 1.0`) and keeps existing `wipe_tower_tdd` scan-row row-count/tiling assertions on two-point rows. Live port `tower_moves` increases by 150 between D1 and D2 (one 3-segment zigzag per purge block across 50 layers/blocks).
- **Ironing pass shape:** a trailing row lattice over `[y_max - ironing_span, y_max]` at `scan_pitch()` starting at `y_max - ironing_span` (so AC-6's `9/60 = 0.15 mm` span places the single row exactly 0.15 mm below the block top; `600/60 = 10 -> min(depth=3.0)` gives six rows at 0.6 mm pitch). `ExtrusionRole::Ironing` on every emitted row.
- **Run scanner allowances:** the live host emits annotation comments/raw lines (e.g. `; path-optimization layer ...`) between wipe-tower moves; `scan_wipe_tower_runs` skips non-layer, non-`;TYPE:` Comment/Raw commands inside a run so a purge block is not split, while `;TYPE:`, layer markers, toolchanges, and extruding non-wipe-tower moves close it. Regression covered by the AC-8 test's intervening Comment + Retract fixture.
- **`filament_cooling_before_tower` scalar form:** `[filament_cooling_before_tower]` is published as the vector's first element (`[key]` index-0 shape, matching packet 66's `[key]` convention) at PrintStart and on layer >= 2 / gate-off FilamentChange; both scalar and `[key[i]]` spellings are zeroed on layer 1 or interface features.
- **Instrumentation only:** no WIT/IR/typed-`ResolvedConfig` or core-module-count changes; `core_modules_directory_is_discoverable_and_all_load` still pins 31 core modules.

### Verification results (closing tree)

- `cargo xtask build-guests --sync-locks && cargo xtask build-guests && cargo xtask build-guests --check` — exit 0 (lock sync 48 files, 27 root-workspace members skipped; guests rebuilt: `machine_gcode_emit_guest`, `wipe-tower-guest`; final `--check` exit 0 fresh).
- `cargo xtask gen-config-docs` and `cargo xtask gen-config-docs --check` — exit 0 (`506 module keys, 82 host keys, 33 Orca deviation(s)`).
- `cargo build --workspace` — exit 0.
- `cargo check --workspace --all-targets` — exit 0.
- `cargo clippy --workspace --all-targets -- -D warnings` — exit 0.
- `cargo xtask check-literals` — exit 0 (`0 violation(s) in 0 file(s) (watchlist: 240 types)`).
- `cargo xtask check-test-quality` — exit 0 (`0 finding(s) in 0 file(s) [enforce mode]`).
- `cargo xtask check-fmt` — exit 0 (`80 package(s) clean`).
- `cargo test -p wipe-tower --test wipe_tower_config_schema_tdd` — 4 passed, 0 failed.
- `cargo test -p wipe-tower --test wipe_tower_tdd` — 27 passed, 0 failed.
- `cargo test -p wipe-tower` — 14 unit + 11 bed_bounds + 10 finalization_live + 1 binding + 15 body + 4 config_schema + 27 wipe_tower_tdd = 82 passed, 0 failed.
- `cargo test -p machine-gcode-emit` — all green: 9 by_object + 2 flush + 41 machine_gcode_emit + 1 manual + 2 pressure + 4 prime_tower_interface_temp + 1 binding + 3 thermal_schema + 10 thermal_emission = 73 passed, 0 failed.
- `cargo test -p slicer-config --test registry_assembly_tdd` — 30 passed, 0 failed.
- `cargo test -p slicer-scheduler --test scheduler_integration -- manifest_ingestion_tdd` — 22 passed, 0 failed (31 core modules unchanged).
- `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd` — 38 passed, 0 failed.
- `cargo test -p slicer-runtime --test contract -- config_view_binding_tdd` — 20 passed, 0 failed.
- `cargo test -p slicer-runtime --test contract -- integrated_parity_wipe_tower_tdd` — 1 passed, 0 failed.
- `cargo test -p slicer-runtime --test executor -- finalization_live_tdd` — 2 passed, 0 failed.

### Rule 8 live differential

- OrcaSlicer: installed `C:\Program Files\OrcaSlicer\orca-slicer.exe`, artifact header `; generated by OrcaSlicer 2.5.1`.
- Presets: existing `target/orca-vendor` (`Bambu Lab X1 Carbon 0.4 nozzle.json` + `0.20mm Standard @BBL X1C.json` for Type1; non-BBL `Custom X1 Carbon 0.4 nozzle.json` + `0.20mm Standard @Custom X1C.json` registered in scratch `BBL.json` for Type2). Scratch `P92 Filament A/B/C` presets were refreshed before every case; D5/D6 patched `filament_tower_interface_print_temp` (250 / -1) and `nozzle_temperature_range_high` (245 / 270) per filament; D7 patched `filament_cooling_before_tower` (12 / 0) per filament. This was necessary because installed 2.5.1's CLI collapses comma-vector overrides for those filament keys (`--nozzle-temperature-range-high=245,270` landed as `245,245`; `--filament-cooling-before-tower=12,0` landed as `12,12`), while `--filament-tower-interface-print-temp=250,-1` parsed. Port base config: `layer_height=0.2`, `nozzle_diameter=0.4`, `line_width=0.5`, `prime_tower_width=60`, `prime_volume=45`, `retract_length=2`, tower `(30, 50)`, nozzles `[200,230]`, initial `[200,200]`, `machine_start_gcode=START`, `machine_end_gcode=END`, `change_filament_gcode=CHANGE`.
- Model: `target/scratch/orca-diff-20/models/two_tool_10.3mf` (two 10 mm synthetic cubes, extruder sidecars 1/2; 50 tower layers).
- Driver/evidence: `target/scratch/orca-diff-03/run_diff03.py`, `diff03_results.json`, per-case `out/run_orca_<tag>.gcode` and `out/run_port_<tag>.gcode`.
- Orca command shape: `orca-slicer.exe --slice 0 --load-settings <machine>;<process> --load-filaments <A;B> --arrange=0 --auxiliary-fan=0 --additional-cooling-fan-speed=0 --machine-start-gcode=START --machine-end-gcode=END --change-filament-gcode CHANGE --enable-prime-tower=1 --wipe-tower-x=30 --wipe-tower-y=50 --prime-tower-width=60 --wipe-tower-wall-type=rectangle [T2: --wipe-tower-type=type2 --layer-change-gcode=G92\ E0 --single-extruder-multi-material=<0|1>] [overrides] --outputdir <dir> <model>`.
- Port command shape: `target/debug/pnp_cli.exe slice --model <model> --module-dir modules/core-modules --no-default-module-paths --config <per-case JSON> --output <out.gcode> --no-progress-events`.
- Mode note: installed 2.5.1 honors `enable_filament_ramming` only on Type2 with `single_extruder_multi_material=1` (Type1 unload ramming is `#if 0`, Type2 `tool_ramming_enabled` requires `m_semm`); D1/D2 therefore ran Type2 + SEMM=1. D3-D6 ran Type2 + SEMM=0 (interface-layer path). D7_off/D7_on ran default BBL Type1 because Type1's `toolchange_wipe_new` `should_heating` guard is the canonical read site for `filament_cooling_before_tower`; Type2 zeroes the placeholder unconditionally in `append_tcr2`.

| Case | CLI / preset overrides | OrcaSlicer 2.5.1 measured | Port measured | Verdict |
|---|---|---|---|---|
| D1 default ramming | Type2 + SEMM=1, `enable_filament_ramming=1`, interface features off | 50 tower layers; 3367 tower extrusion moves; tower length 84302.416 mm; tower E 8473.917; non-first Y span 14.4 mm; ramming present; zero interface M109/cooldown (only start + per-toolchange base M104) | 50 layers; 1278 moves; length 64413.876; tower E 2778.0275; non-first Y span 6.0; one 4-point ramming zigzag per purge block (D1-D2 delta 150 moves); zero interface temps (only host layer-2 M104) | Match on ramming present and zero interface temps; geometry totals differ (Type2 wipe rows vs port scan/zigzag single tower, DEV-215). Default BBL Type1 and Type2 SEMM=0 ignore `enable_filament_ramming` in 2.5.1 (config-only diff) |
| D2 `enable_filament_ramming=0` | D1 + `--enable-filament-ramming=0` | 50 layers; 2399 moves (-968); length 60116.72; tower E 2464.852; non-first Y span 12.5 | 50 layers; 1128 moves (-150); length 58376.376; tower E 2527.0107; non-first Y span 6.0 | Both omit ramming zigzags and respond to the key; exact delta differs as D1 |
| D3 interface features | Type2 + SEMM=0, `enable_tower_interface_features=1`, `filament_tower_interface_purge_volume=40,60`, `filament_tower_interface_pre_extrusion_dist=25,12`, `filament_tower_interface_pre_extrusion_length=5,0` | 50 layers; 1153 moves; length 27967.851; tower E 1302.2194; non-first Y span 4.0; 25 tool-0 lead-ins `G1 X55.750 E5.0000 F600` (dx 25 mm, E 5; zero on tool 1); 50 cooldown base M104 after wipe rows (cooldown_during_tower default 0); zero interface M109 | 50 layers; 1578 moves; length 82632.876; tower E 3535.5026; non-first Y span 8.25 (tool-1 interface purge 60 mm^3 -> 11 rows x 0.75 mm); 50 zero-E travels of 12.0 mm (tool-1 pre-dist) and 0 lead-ins (tool-1 pre-len 0); port live purge blocks carry tool 1 (tool-0 25 mm/5 mm and per-tool 40/60 depth pinned by AC-3..AC-5 unit tests); 100 runs emit M109 T1 S240 + cooldown M104 T1 (pre/post per case) | Both respond to the interface keys; port matches authored AC formulas. Divergences: canonical lead-in uses pre-dist path with pre-len as E (DEV-225); port interface cooldown/M109 fires on all 100 `ExtrusionRole::WipeTower` runs including 50 tower-body runs (DEV-224); live port purge blocks carry tool 1 only (existing toolchange scheduling Rule 9 candidate) |
| D4 D3 + flat ironing | D3 + `prime_tower_flat_ironing=1`, `filament_tower_ironing_area=9,4` | Geometry byte-identical to D3 outside header/config block (0 non-config diff lines; 1153 moves; same temps) | 50 `;TYPE:Ironing` rows, one per purge block (moves 1628 vs 1578 = +50; length 85632.876 vs 82632.876 = +3000 mm = 50 x 60 mm; tower E 3660.234 vs 3535.503); 0 Ironing when either gate off (AC-6 unit test) | Port responds per authored AC-6 conjunction/per-tool area; installed 2.5.1's Type2 interface-layer path skips the gap-wall flat-ironing branch (`interface_layer` true), so live Orca shows no delta. Recorded as Rule 9 follow-up for Type1/Type2 selector reconciliation |
| D5 interface temp + cooldown during tower | D3 + preset interface temp `250,-1`, range high `245,270`, `enable_tower_interface_cooldown_during_tower=1` | 50 toolchange blocks: cooldown M104 before `CP TOOLCHANGE WIPE` (50 pre-wipe: 26 x S200 + 24 x S230); zero interface M109 in blocks (2.5.1 post-processing strips `M109` whose S equals the resolved interface temp); config block `250,-1` / `245,270` | 100 runs (`50 purge + 50 body`): `M109 T1 S270` then cooldown `M104 T1` immediately pre-wipe (100 each; S200 first layer / S230 later); tool-1 `-1` resolves to range-high 270; tool-0 245/250 and no-emission-when-equal pinned by AC-8/AC-9 unit tests | Cooldown placement matches (pre-wipe both); port emits the AC-8/AC-9 interface M109 that installed 2.5.1 suppresses (dedup finding, Rule 9 draft); port body-run scope doubles counts (DEV-224); live port blocks carry tool 1 |
| D6 D5 cooldown off | D5 + `enable_tower_interface_cooldown_during_tower=0` | 50 cooldown M104 after wipe rows, before `WIPE_TOWER_END` (post-wipe); zero interface M109 | 100 runs: `M109 T1 S270` pre-wipe, cooldown `M104 T1` post-wipe (100 each) | Placement matches (post-wipe both); same M109/double-count divergences as D5 |
| D7_off cooling placeholder + M104 guard | Type1 BBL; preset `filament_cooling_before_tower=12,0`; `change_filament_gcode="CHANGE A=[filament_cooling_before_tower] B=[filament_cooling_before_tower_0] C=[filament_cooling_before_tower_1]"` | Config block `12,0`; layer 1 `CHANGE A=0 B=0 C=0`; layers >= 2 `B=12 C=0`, scalar `A` follows incoming filament (`A=12` on 25 tool-0 changes, `A=0` on 24 tool-1 changes); 25 `M104 T0 S200 N0` cooling guard emissions (only cooling>0 filament; none on layer 1) | Config `12,0`; layer 1 `CHANGE A=0 B=0 C=0`; layers >= 2 `A=12 B=12 C=0` (scalar = first element per spec); zero live guard M104 because port purge blocks all carry tool 1 (cooling 0); AC-10 unit test pins tool-0 guard + tool-1 silence + layer-1 suppression | Indexed placeholders and first-layer zeroing match; scalar A semantics differ (port first-element vs Orca incoming-filament); port live guard not exercised because live purge blocks are tool 1 (Rule 9 candidate / existing scheduling divergence) |
| D7_on cooling + interface features | D7_off + `enable_tower_interface_features=1` | Identical geometry/placeholders/guards to D7_off (BBL Type1 same-category layers have no `is_contact` contact layer, so `append_tcr` zeroing does not trigger; `12,0` retained, 25 guard M104) | All runs `CHANGE A=0 B=0 C=0`; cooling guard disabled; interface M109/cooldown emitted (100 pre-wipe M109 T1 S240; cooldown M104 post-wipe); tower moves 878 vs 1278, non-first Y span 3.0 vs 6.0 (default interface purge volume 20 replaces prime_volume 45) | Port matches authored AC-10 zeroing on interface features and AC-3 interface volume; Orca needs distinct adhesion categories for contact layers (contact-layer distinction is a Rule 9 draft, DEV-224) |

Live-differential observations and divergences:

- Installed 2.5.1 `GCode.cpp` post-processing strips a tower-generated `M109` whose `S` equals the resolved interface temperature (`tcr_rotated_gcode` dedup pass), so D5/D6 live Orca emitted zero interface M109 while emitting the cooldown `M104`; port follows AC-8/AC-9 and emits the interface M109. Unit tests `prime_tower_interface_temp_tdd.rs` pin both tool temperatures and the `-1` sentinel.
- Port `machine-gcode-emit` sees both purge blocks and finish-layer tower body as `ExtrusionRole::WipeTower`, so D3-D7 interface M109/cooldown counts are 100 runs (50 purge + 50 body) vs Orca's 50 toolchange blocks; the interface sequence placement relative to each run still matches.
- Port live two-tool runs emit 203 `CHANGE`/toolchange cycles vs Orca 51 (pre-existing scheduling divergence from packet 20 Rule 9 item 6); the live port purge blocks all carry tool 1, so tool-0-specific live values (250 interface temp, 5 mm lead-in, 25 mm pre-dist, cooling guard 12) are exercised by the AC-4/AC-5/AC-8/AC-9/AC-10 unit tests rather than this two-tool live fixture.
- Installed 2.5.1 CLI collapses per-filament comma overrides for `nozzle_temperature_range_high` and `filament_cooling_before_tower` (`245,270` -> `245,245`, `12,0` -> `12,12`) in this environment; per-filament scratch presets were used for D5-D7 so the measurements above reflect the intended per-tool values.
- Type1 vs Type2 differences (ramming gated on SEMM in Type2; flat ironing skipped on Type2 interface layers; Type1 contact layers needed for interface temperature/placeholder zeroing) are canonical branch differences on the same live fixture; port has one tower body (DEV-215) and applies the packet's interface rules uniformly.

### Rule 9 deferral drafts (unnumbered — orchestrator assigns IDs)

1. **Distinguish purge-block runs from finish-layer tower-body runs in `machine-gcode-emit`.** Both carry `ExtrusionRole::WipeTower`, so the packet's maximal-run scanner emits interface M109/cooldown M104 around the body run too (100 vs 50 live), while canonical writes the sequence only from `WipeTower2::tool_change` / `GCode::set_extruder` at toolchange time (`DEV-224`).
2. **Contact/interface-layer distinction for `enable_tower_interface_features`.** Port treats every wipe-tower run as an interface run and zeroes `filament_cooling_before_tower` placeholders whenever the gate is on; canonical gates interface temperature, pre-extrusion, purge volume, and placeholder zeroing on `tcr.is_contact` / `m_current_layer_has_interface` (requires filament adhesion categories / different filament types; live Type1 same-category D7_on did not zero). 
3. **Reconcile `filament_tower_interface_pre_extrusion_length` semantics.** Packet AC-5 defines a lead-in extrusion entity of path length `min(pre_len, tower_width)`, while canonical `WipeTower2::tool_change` moves horizontally by `pre_dist` (clamped to the cleaning box) and passes `pre_len` as the `extrude_explicit` E amount (`DEV-225`).
4. **Verify canonical interface M109 dedup behavior.** Installed 2.5.1 strips tower-generated `M109 S<interface_temp>` in the `tcr_rotated_gcode` post-process when `wait_for_temp_on_wipe_tower=0`; port emits AC-8's M109. Recheck against the target upstream OrcaSlicer revision and align or record the canonical bug.
5. **Flat ironing on Type2 interface layers.** `WipeTower2::toolchange_Wipe` skips the gap-wall/spiral flat-ironing branch when `interface_layer` is true (D4 no live delta), while port appends the authored AC-6 trailing `ExtrusionRole::Ironing` pass; reconcile when the `wipe_tower_type` selector lands (`DEV-222`/`DEV-215`).
6. **Toolchange-cycle grouping and tool allocation parity.** Port live two-tool runs emit 203 `CHANGE`/toolchange cycles vs Orca 51 and every live purge block carries tool 1, hiding tool-0 live interface values; overlaps packet 20 Rule 9 item 6.
7. **Orca 2.5.1 CLI comma-vector override note.** `--nozzle-temperature-range-high=245,270` and `--filament-cooling-before-tower=12,0` normalize to first-value duplicates in the installed CLI (config block `245,245` / `12,12`), unlike `--filament-tower-interface-print-temp=250,-1`; live harnesses should set per-filament values through scratch presets.
