---
packet: orca-feature-gaps_20_prime-tower-body-parity
status: implemented
legacy_id: 307-prime-tower-body-parity (P22+P24) + folded 254a (P02) + 05(b) (P04) + 165/166 folds
---

# Prime-tower body parity, geometry planning, bed-exclusion check, and smooth timelapse

## Goal

Grow the purge-only stub in `modules/core-modules/wipe-tower` into a full canonical-parity prime tower body — absorbing legacy draft packet `orca-feature-gaps_02_prime-tower-geometry-keys`, subpart `05(b)` of `orca-feature-gaps_05_wipe-tower-bed-exclude-area`, and the ticket `165`/`166` folds (`filament_prime_volume`, `tool_change_on_wipe_tower`, `wait_for_temp_on_wipe_tower`):

1. **Per-layer & global depth planning (`plan_tower_depths`):** tile multiple tool-change purge blocks along Y without overlap, apply `prime_tower_infill_gap` scan-line pitch, apply `prime_tower_enable_framework` depth uniformity, run canonical `WipeTower2::plan_tower` backward max-propagation with idle-layer entries gated by `wipe_tower_no_sparse_layers`, and override `prime_volume` per incoming tool via `filament_prime_volume` (`vector_scope = "tool"`).
2. **`finish_layer` body assembly:** emit inner perimeter, sparse/solid grid infill (`wipe_tower_bridging`, solid on adhesion first layer), outer wall with `prime_tower_skip_points` open-vs-closed gap corridor, and first-layer brim (`prime_tower_brim_width`, including canonical `-1` Auto height formula).
3. **Forced-filament tool selection & smooth timelapse:** honor 1-based `wipe_tower_filament` (with fatal out-of-range check) and `timelapse_type` (`"traditional"` / `"smooth"`, accepting canonical `"0"` / `"1"` ingest spellings) with traditional-snapshot suppression inside `machine-gcode-emit` (reusing live `slicer_sdk::host::extruder_count() > 1`).
4. **Tower bed-bounds & `bed_exclude_area` check (`05(b)`):** validate the planned max-depth + brim extent against both `printable_area` (must stay inside) and `bed_exclude_area` (must stay outside when non-degenerate).
5. **Pre-`Tx` travel & deferred park-wait:** wire `tool_change_on_wipe_tower` (pre-`Tx` travel to tower inside `DefaultGCodeEmitter::emit_instance`) and `wait_for_temp_on_wipe_tower` (pre-`Tx` non-blocking `M104` + blocking `M109` at tower run entry inside `machine-gcode-emit`).
6. **Delete padding twins (S4):** remove `("prime_tower_brim_width", "3")` and `("wipe_tower_no_sparse_layers", "0")` from `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`) in the same change so the e2e disjointness canary stays green.

## Why

Phase 2 re-authoring under ticket [209](../../specs/orca-feature-gap/issues/209-reauthor-prime-tower-stack.md) resolves every finding from [158](../../specs/orca-feature-gap/issues/158-asset-packet-drift-triage.md), [159](../../specs/orca-feature-gap/issues/159-gate-merge-closed-perf-and-proptest-into-branch.md), [165](../../specs/orca-feature-gap/issues/165-audit-post-snapshot-upstream-additions.md), and [166](../../specs/orca-feature-gap/issues/166-queue-pre-snapshot-source-omissions.md):

- **Folded `_02` into `_20`:** per the `map.md` prime-tower ruling, `prime_tower_infill_gap`, `prime_tower_brim_width`, `prime_tower_enable_framework`, and `layer_height` must not be declared ahead of the tower body.
- **Absorbed `05(b)` into `_20`:** `bed_exclude_area`'s tower-corner check runs inside the same `run_finalization` code-3 site widened to the real planned depth + brim (and rotated wall vertices once `_04` lands). Subparts `05(a)` and `05(c)` remain owned by ticket [210](../../specs/orca-feature-gap/issues/210-reauthor-skirt-brim-and-placement-validation.md).
- **Packet 58 by-object invariant:** `crates/slicer-runtime/src/run.rs` forces `enable_prime_tower = false` when `sequential.print_sequence == PrintSequence::ByObject && mesh_ir.objects.len() > 1` (after `resolve_runtime_scopes`). This packet **respects** that override unconditionally: `run_finalization` returns early when `!self.enabled`. Canonical `DynamicPrintConfig::normalize_fdm_2`'s smooth-timelapse exemption is recorded as a known divergence rather than weakening packet 58's collision-safety invariant.
- **Late-merge delta — belt purge tower:** `modules/core-modules/wipe-tower/src/lib.rs` now guards `if !self.enabled || (self.belt_floor.is_some() && self.belt_purge_tower_enabled) { return Ok(()); }` and clips emitted paths via `belt_floor.clip_polyline_above_floor`, while `crates/slicer-gcode/src/emit.rs` checks `has_belt_purge_target` for `MissingToolchangePurge`. Every new body/brim/wall path in this packet composes with that guard and clipper.
- **Systemic fixes (S3, S4, S5, S9, S11):**
  - Bounds/defaults validate via `assemble_registry` → `resolve_scope_stack` → `validate_extension` / `seed_registry_defaults` (`crates/slicer-config`), not retired `ConfigBoundsIndex`.
  - Deletes both `ORCA_CONFIG_PADDING` twins (`prime_tower_brim_width`, `wipe_tower_no_sparse_layers`).
  - Drops frozen `DEV-201/202/203` IDs (already taken in `docs/DEVIATION_LOG.md`); re-derive next free `DEV-###` IDs at closure.
  - Omits `default` on host-owned `layer_height` co-declaration to avoid `RegistryWarning::ModuleDefaultForHostKey` (S9).
  - Uses ADR-0075 `vector_scope = "tool"` on `filament_prime_volume` (S11) and live `slicer_sdk::host::extruder_count() > 1` for `machine-gcode-emit`'s timelapse gate (already closed by ADR-0075).

## Scope

- In:
  - `modules/core-modules/wipe-tower/wipe-tower.toml`: 12 new schema tables (5 core `_20` + 4 folded `_02` + 1 folded `05(b)` + 2 folded `166`).
  - `modules/core-modules/wipe-tower/Cargo.toml`: add `toml = "0.8"` to `[dev-dependencies]` for `wipe_tower_config_schema_tdd.rs`.
  - `modules/core-modules/wipe-tower/src/lib.rs`: `from_config` reads; `plan_tower_depths` (tiling + `prime_tower_enable_framework` + `WipeTower2::plan_tower` backward max-propagation + idle-layer set + smooth equalisation); `scan_pitch`; `brim_loops` / `auto_brim_width`; `emit_finish_layer` (inner perimeter → grid infill → open/closed outer wall → first-layer brim via anchor-free `FinalizationOutputBuilder::push_entity_with_priority`, `crates/slicer-sdk/src/traits.rs`); `filament_prime_volume` per-tool override fallback to `self.purge_volume`; `wipe_tower_filament` forced `tool_index` + fatal range check; widened code-3 `printable_area` + `bed_exclude_area` check; `belt_floor` early-return & polyline clipping across all new entities.
  - `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`: 3 tables (`timelapse_type`, `enable_prime_tower`, `wait_for_temp_on_wipe_tower`).
  - `modules/core-modules/machine-gcode-emit/src/lib.rs`: smooth-timelapse suppression conjunction on `InjectionSite::TimeLapse` (accepting `"smooth"` and `"1"`); `wait_for_temp_on_wipe_tower` pre-`Tx` non-blocking `M104` + blocking `M109` at wipe-tower run entry (reusing packet 66's per-tool thermal seam).
  - `crates/slicer-gcode/src/emit.rs`: `tool_change_on_wipe_tower` pre-`T<n>` zero-E travel move to `(wipe_tower_x, wipe_tower_y)` inside `DefaultGCodeEmitter::emit_instance` (gated on `enable_prime_tower` and `!belt_purge_tower_enabled` when on a belt).
  - `crates/slicer-gcode/src/serialize.rs`: delete `("prime_tower_brim_width", "3")` and `("wipe_tower_no_sparse_layers", "0")` from `ORCA_CONFIG_PADDING`.
  - Tests: NEW `modules/core-modules/wipe-tower/tests/wipe_tower_config_schema_tdd.rs` and `modules/core-modules/wipe-tower/tests/wipe_tower_body_tdd.rs`; extend `wipe_tower_tdd.rs`, `bed_bounds_tdd.rs`, `finalization_live_tdd.rs`, `machine_gcode_emit_tdd.rs`, `crates/slicer-gcode/tests/gcode_emit_tdd.rs`, `crates/slicer-scheduler/tests/integration/config_bounds_enforcement_tdd.rs`, `crates/slicer-runtime/tests/contract/config_view_binding_tdd.rs`, `crates/slicer-runtime/tests/e2e/by_object_emission_e2e_tdd.rs`, and `crates/slicer-runtime/tests/e2e/slice_end_to_end_tdd.rs`.
  - Rebuild `wipe-tower` and `machine-gcode-emit` guest WASM via `cargo xtask build-guests`.
  - Regenerate `docs/15_config_keys_reference.md` via `cargo xtask gen-config-docs`.
- Out:
  - Interface features, ramming, flat ironing, interface temperature, and `filament_cooling_before_tower` — owned by [`orca-feature-gaps_03_prime-tower-interface-and-ramming`](../orca-feature-gaps_03_prime-tower-interface-and-ramming/packet.spec.md).
  - Wall shapes (`rectangle`/`cone`/`rib`), fillet, rotation, and `wipe_tower_extra_flow` — owned by [`orca-feature-gaps_04_wipe-tower-geometry-keys`](../orca-feature-gaps_04_wipe-tower-geometry-keys/packet.spec.md).
  - Subparts `05(a)` (`bed_exclude_area` host object validator) and `05(c)` (`start_end_points` / `travel_point_*`) — owned by ticket [210](../../specs/orca-feature-gap/issues/210-reauthor-skirt-brim-and-placement-validation.md).
  - `wipe_tower_type` selection (single-tower union), soluble-lookahead solid trigger, emitter-side travel-avoid-perimeter routing through skip-point gaps, and `single_extruder_multi_material` gating on `wait_for_temp_on_wipe_tower` (Rule 9 deferral drafts returned in ticket 209's Answer).
  - Runtime re-fitting of `m_extra_spacing` to meet a minimum tower depth and non-first-layer brim chamfer taper (excluded from `_02`).
  - Zero new core modules, zero WIT changes, zero new typed `ResolvedConfig` fields.

## Depends on

- [`orca-feature-gaps_54_two-tier-extruder-and-tool-config-model`](../orca-feature-gaps_54_two-tier-extruder-and-tool-config-model/packet.spec.md) (`status: implemented`) — `VectorScope::Tool`, `ConfigView::for_tool`, `slicer_sdk::host::extruder_count()`, `config_block_map_with_scopes`.
- [`orca-feature-gaps_66_per-filament-nozzle-chamber-temperature`](../orca-feature-gaps_66_per-filament-nozzle-chamber-temperature/packet.spec.md) (`status: draft`, FORWARD-DEP) — `nozzle_temperature` / `nozzle_temperature_initial_layer` and `tool_config_value` in `machine-gcode-emit` for `wait_for_temp_on_wipe_tower`'s `M104`/`M109` targets.
- Recommended prime-tower landing order: `66` → `20` → `03` → `04`.

## Design notes

### Key disposition table (Authoring Rules 1, 3, 6)

Zero declaration-only keys. `TOOL_CAPABLE = ["object", "layer_range", "modifier", "paint_semantic"]`, `WHOLE_PRINT_ONLY = ["object", "layer_range", "modifier", "paint_semantic", "extruder", "tool"]`.

| Key | Source | Owner(s) | Type | Default | Bounds / values | `vector_scope` | `denied_scopes` | Canonical read site (`OrcaSlicerDocumented`) | Non-default AC |
|---|---|---|---|---|---|---|---|---|---|
| `wipe_tower_bridging` | `_20` | `wipe-tower` | `float` | `10.0` | none | `"none"` | `WHOLE_PRINT_ONLY` | `WipeTower2.cpp::finish_layer` | AC-6 |
| `wipe_tower_no_sparse_layers` | `_20` | `wipe-tower` | `bool` | `false` | — | `"none"` | `WHOLE_PRINT_ONLY` | `WipeTower2.cpp::finish_layer` & `WipeTower.cpp` ctor | AC-4 |
| `prime_tower_skip_points` | `_20` | `wipe-tower` | `bool` | `true` | — | `"none"` | `WHOLE_PRINT_ONLY` | `WipeTower2.cpp::use_gap_wall` & `compute_wall_skip_points` | AC-11 (`false`) |
| `wipe_tower_filament` | `_20` | `wipe-tower` | `int` | `0` | `min = 0` | `"none"` | `WHOLE_PRINT_ONLY` | `ToolOrdering.cpp::insert_wipe_tower_extruder`, `WipeTower2.cpp::first_toolchange_to_nonsoluble_nonsupport`, `Print.cpp::validate` | AC-8, AC-N2 |
| `timelapse_type` | `_20` | `wipe-tower`, `machine-gcode-emit` | `enum` | `"traditional"` | `["traditional", "smooth"]` (also accepts `"0"` / `"1"`) | `"none"` | `WHOLE_PRINT_ONLY` | `Print.cpp::enable_timelapse_print`, `GCode.cpp::process_layer`, `WipeTower.cpp::plan_tower_new` | AC-9, AC-10, AC-14 |
| `enable_prime_tower` *(co-decl)* | `_20` | `machine-gcode-emit` | `bool` | `false` | — | `"none"` | `WHOLE_PRINT_ONLY` | `Print.cpp::has_wipe_tower`, `GCode.cpp::process_layer` | AC-10, AC-N4 |
| `prime_tower_infill_gap` | `_02` | `wipe-tower` | `percent` | `"150%"` | `min = 100` | `"none"` | `WHOLE_PRINT_ONLY` | `WipeTower.cpp::WipeTower` ctor, `generate` / `generate_new` | AC-2 |
| `prime_tower_brim_width` | `_02` | `wipe-tower` | `float` | `3.0` | `min = -1.0` | `"none"` | `WHOLE_PRINT_ONLY` | `WipeTower2.cpp::finish_layer`, `WipeTower.cpp::get_auto_brim_by_height` | AC-2b, AC-2c |
| `prime_tower_enable_framework` | `_02` | `wipe-tower` | `bool` | `false` | — | `"none"` | `WHOLE_PRINT_ONLY` | `WipeTower.cpp::generate_wipe_tower_blocks` | AC-3b |
| `layer_height` *(co-decl, host key)* | `_02` | `wipe-tower` | `float` | *(none — host-owned)* | `min = 0.01`, `unit = "mm"` | `"none"` | `WHOLE_PRINT_ONLY` | `WipeTower2.cpp::finish_layer` & `get_wipe_depth` | AC-2, AC-2b |
| `bed_exclude_area` *(co-decl w/ 210)* | `05(b)` | `wipe-tower` | `float-list` | *(none)* | none | `"none"` | `WHOLE_PRINT_ONLY` | `PrintConfig.cpp::get_bed_excluded_area` (tower-side extension per ticket 209) | AC-15 |
| `filament_prime_volume` | `166` | `wipe-tower` | `float` | *(none — falls back to `prime_volume`)* | `min = 1.0` | `"tool"` | `TOOL_CAPABLE` | `WipeTowerEstimate.cpp::estimate_wipe_tower_footprint`, `Print.cpp::_make_wipe_tower` | AC-16 |
| `tool_change_on_wipe_tower` | `166` | `wipe-tower` | `bool` | `false` | — | `"none"` | `WHOLE_PRINT_ONLY` | `GCode.cpp::WipeTowerIntegration::append_tcr2` | AC-17 |
| `wait_for_temp_on_wipe_tower` | `165` | `machine-gcode-emit` | `bool` | `false` | — | `"none"` | `WHOLE_PRINT_ONLY` | `WipeTower2.cpp::wait_for_temp_enabled` & `toolchange_Change`, `GCode.cpp::set_extruder` (`defer_temp_wait`) | AC-18 |

*Note on `filament_prime_volume` having no manifest default:* canonical default is `45.0`, equal to `prime_volume`'s default `45.0`. Leaving `default` unset (matching `filament_minimal_purge_on_wipe_tower` in `modules/core-modules/wipe-tower/wipe-tower.toml`) ensures `seed_registry_defaults` never shadows an explicit `prime_volume` override (such as `70.0` in existing tests) when the user did not supply `filament_prime_volume`.

### Key algorithms & exact canonical formulas

1. **Block tiling & depth planning (`plan_tower_depths`):**
   - For each tool change on layer `i`, `effective_volume` uses `filament_prime_volume(tc.to_tool)` when present (else `self.purge_volume`), routed through existing `purge_volume_for` / `effective_purge_volume` (flush matrix, multiplier, `grab_length`, flush-into absorption, `minimal_purge_for`).
   - Scan-line pitch: `pitch = (prime_tower_infill_gap / 100.0) * line_width` (default `150%` → `0.6` mm at `0.4` mm line width).
   - `block_depth = (trunc(volume / (line_width * layer_height * tower_width)) + 1.0) * pitch` (matching existing `purge_depth_for` + `WipeTower2::get_wipe_depth`).
   - Multiple tool changes on one layer tile disjointly: block `k` (in ascending `after_entity_index` order — computed **before** the `Reverse(after_entity_index)` insertion sort) spans `[tower_y + k * block_depth, tower_y + (k + 1) * block_depth)`.
   - If `prime_tower_enable_framework == true`: force every tower layer's `layer_depth` to `layer_depth[first_tower_layer]` (`WipeTower::generate_wipe_tower_blocks`).
   - Backward max-propagation (`WipeTower2::plan_tower`): iterate layers top-down; maintain `max_depth` (`if this_layer_depth > max_depth - line_width { max_depth = this_layer_depth + line_width; }`), and for each lower layer `j < i`, if `depth[j] - this_layer_depth < 2.0 * line_width`, set `depth[j] = this_layer_depth`.
   - Idle layers: when `wipe_tower_no_sparse_layers == false` (default), emit body entities on every spanned layer; when `true`, only on layers with tool changes.
   - Smooth timelapse (`timelapse_type == "smooth"` / `"1"` with `enable_prime_tower == true`): force tower on every object layer with outer-wall-only deliverable and equalised depth (`WipeTower::plan_tower_new` / `update_all_layer_depth`).
2. **First-layer brim (`brim_loops`, `WipeTower2::finish_layer` & `WipeTower::get_auto_brim_by_height`):**
   - Effective width: if `prime_tower_brim_width < 0.0`, `auto_brim(top_z) = if top_z < 100.0 { top_z / 100.0 * 8.0 } else { 8.0 }`; else `prime_tower_brim_width`.
   - Spacing: `spacing = line_width - layer_height * (1.0 - PI / 4.0)`.
   - `loops_num = floor((width + spacing / 2.0) / spacing)`. Emit `loops_num` outward-offset rectangle loops on the **first tower layer only**, tagged `ExtrusionRole::WipeTower`, `tool_index = 0`, `RegionKey.object_id = "__wipe_tower__"`.
3. **`finish_layer` emission order:** inner perimeter rectangle → grid infill (`spacing = max(pitch, wipe_tower_bridging)`, solid on first tower layer) → outer wall (open gap corridor when `prime_tower_skip_points == true`, closed when `false`; `_04` plugs in cone/rib shapes here) → first-layer brim. Body entities use anchor-free `FinalizationOutputBuilder::push_entity_with_priority` (`crates/slicer-sdk/src/traits.rs`); purge blocks keep anchored `insert_entity_at`.
4. **Bed bounds & `bed_exclude_area` check (`05(b)`):**
   - Validated rectangle: `x ∈ [tower_x - brim_extent, tower_x + tower_width + brim_extent]`, `y ∈ [tower_y - brim_extent, tower_y + max_planned_depth + brim_extent]` where `brim_extent = loops_num * spacing` (superseded by placed wall vertices once `_04` lands).
   - Every corner must satisfy `point_in_polygon(cx, cy, &self.printable_area)` (existing check), AND when `bed_exclude_area` parses to ≥ 3 vertices with even length (accepting Orca point strings via existing `float_list_from_config` / `slicer_ir::parse_orca_point_string`), no corner may satisfy `point_in_polygon(cx, cy, &self.bed_exclude_area)`. Degenerate/absent `bed_exclude_area` excludes nothing (matching `PrintConfig.cpp::get_bed_excluded_area`). Both fail with `ModuleError::fatal(3, ...)` naming the key and offending corner.
5. **By-object & belt-printer composition:**
   - **Packet 58 (`crates/slicer-runtime/src/run.rs`):** `if sequential.print_sequence == PrintSequence::ByObject && mesh_ir.objects.len() > 1`, host clears `enable_prime_tower = false` on all resolved configs; `run_finalization` returns early unconditionally (even if `timelapse_type == "smooth"`).
   - **Belt purge tower (late-merge delta):** preserve `if !self.enabled || (self.belt_floor.is_some() && self.belt_purge_tower_enabled) { return Ok(()); }` in `WipeTower::run_finalization`, preserve `has_belt_purge_target` in `crates/slicer-gcode/src/emit.rs`, and pass every emitted body/brim/wall path through `belt_floor.clip_polyline_above_floor` when `self.belt_floor.is_some()`.
6. **Smooth-timelapse suppression (`machine-gcode-emit`):**
   - Extend the existing `structure_suppresses_timelapse` gate (which already uses live `slicer_sdk::host::extruder_count() > 1`) with `|| (enable_prime_tower && matches!(timelapse_type, "smooth" | "1"))` on `InjectionSite::TimeLapse` (`GCode.cpp::process_layer`).
7. **`tool_change_on_wipe_tower` (`crates/slicer-gcode/src/emit.rs`) & `wait_for_temp_on_wipe_tower` (`machine-gcode-emit`):**
   - Inside `DefaultGCodeEmitter::emit_instance`, when `tool_change_on_wipe_tower == true && enable_prime_tower && !belt_purge_tower_enabled`, push a zero-E travel move to `(wipe_tower_x, wipe_tower_y)` before `GCodeCommand::ToolChange`.
   - Inside `machine-gcode-emit`'s `run_gcode_postprocess`, when `wait_for_temp_on_wipe_tower == true`, emit non-blocking `output.push_temperature(to_tool, preheat_temp as f32, false)` ahead of `GCodeCommand::ToolChange { to: to_tool, .. }` (`GCode::set_extruder` `defer_temp_wait`) and blocking `output.push_temperature(to_tool, wait_for_temp as f32, true)` immediately before the tower run's wipe extrusions (`WipeTower2::toolchange_Change`).

### Recorded divergences (re-derive `DEV-###` IDs at closure via `rg -o '^\| DEV-[0-9]{3}' docs/DEVIATION_LOG.md | sort -u | tail -1`)

- **Single-tower union:** no `wipe_tower_type` selector; Type1 framework semantics (`prime_tower_enable_framework`) ride the Type2-planned body.
- **Smooth-timelapse suppression observability:** `machine-gcode-emit` reads co-declared `timelapse_type` + `enable_prime_tower` directly (no host signal).
- **Skip-points travel-avoid non-borrow:** tower emits the open gap corridor; emitter-side travel-avoid-perimeter routing is deferred (Rule 9 draft returned with ticket 209).
- **By-object override precedence:** packet 58's forced `enable_prime_tower = false` for multi-object `ByObject` prints applies even when `timelapse_type == "smooth"`.
- **`wait_for_temp_on_wipe_tower` without `single_extruder_multi_material`:** canonical disables `wait_for_temp_on_wipe_tower` when `single_extruder_multi_material` is true (`WipeTower2.cpp::wait_for_temp_enabled`); until `single_extruder_multi_material` lands (Rule 9 draft), the port gates on `wait_for_temp_on_wipe_tower` alone.
- **Auto-brim height source:** uses the top `LayerCollectionView::z()` (single-plate equivalent of canonical's `max_height` over `m_objects`).
- **First-tower-layer brim only:** no non-first-layer chamfer taper.

### Guest WASM & coordinate constraints

- Coordinate system: `wipe-tower` operates in plain mm floats (`docs/08_coordinate_system.md`); never port `scale_()` / `unscale()`.
- Guest WASM: editing `wipe-tower/{wipe-tower.toml, src/lib.rs}` or `machine-gcode-emit/{machine-gcode-emit.toml, src/lib.rs}` dirties both guests. Run `cargo xtask build-guests --check` and judge strictly by exit code (`0` fresh, `1` stale, `3` infra error; `AGENTS.md` §Guest WASM Staleness).

## OrcaSlicer references

Read from `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` by file + function name (never line numbers):

- `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` `init_fff_params`, `s_keys_map_TimelapseType`, `get_bed_excluded_area`, `DynamicPrintConfig::normalize_fdm_2`.
- `OrcaSlicerDocumented/src/libslic3r/GCode/WipeTower.cpp` `WipeTower::WipeTower` ctor, `generate` / `generate_new`, `generate_wipe_tower_blocks`, `get_auto_brim_by_height`, `plan_tower_new` / `update_all_layer_depth`.
- `OrcaSlicerDocumented/src/libslic3r/GCode/WipeTower2.cpp` `finish_layer`, `plan_tower`, `get_wipe_depth`, `first_toolchange_to_nonsoluble_nonsupport`, `use_gap_wall`, `wait_for_temp_enabled`, `toolchange_Change`.
- `OrcaSlicerDocumented/src/libslic3r/GCode/ToolOrdering.cpp` `insert_wipe_tower_extruder`, `fill_wipe_tower_partitions`.
- `OrcaSlicerDocumented/src/libslic3r/GCode/WipeTowerEstimate.cpp` `estimate_wipe_tower_footprint` (`filament_prime_volume`).
- `OrcaSlicerDocumented/src/libslic3r/Print.cpp` `has_wipe_tower`, `enable_timelapse_print`, `validate`, `_make_wipe_tower`.
- `OrcaSlicerDocumented/src/libslic3r/GCode.cpp` `process_layer` (smooth suppression), `WipeTowerIntegration::append_tcr2` (`tool_change_on_wipe_tower`), `GCode::set_extruder` (`defer_temp_wait`).

## Acceptance criteria

All tests follow `docs/22_test_quality.md`: independent hand-derived expectations, no self-referential oracles, no vacuous loops, no silent skips, and test comments naming the canonical oracle function.

- **AC-1** Manifest schema guard & padding deletion. `wipe-tower.toml` declares all 12 new keys from the disposition table (with `layer_height` and `bed_exclude_area` and `filament_prime_volume` carrying no `default`); `machine-gcode-emit.toml` declares `timelapse_type`, `enable_prime_tower`, and `wait_for_temp_on_wipe_tower`; `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`) no longer contains `prime_tower_brim_width` or `wipe_tower_no_sparse_layers`, and the e2e disjointness canary passes. `cargo test -p wipe-tower --test wipe_tower_config_schema_tdd 2>&1 | tee target/test-output.log` and `cargo test -p slicer-runtime --test e2e -- slice_end_to_end_tdd 2>&1 | tee target/test-output.log`
- **AC-2** Scan-line pitch (`prime_tower_infill_gap`) & block tiling (folded `_02`). At `"200%"` with `line_width = 0.4`, scan lines are spaced `0.8` mm (half the count of `"100%"`); default `"150%"` yields `0.6` mm. On a layer with 3 tool changes, block `k` spans `[tower_y + k * block_depth, tower_y + (k + 1) * block_depth)` disjointly (preserving reverse insertion safety). `cargo test -p wipe-tower --test wipe_tower_tdd 2>&1 | tee target/test-output.log`
- **AC-2b** First-layer brim (`prime_tower_brim_width = 6.0`). Emits `floor((6.0 + spacing / 2.0) / spacing)` outward-offset rectangle loops with `spacing = line_width - layer_height * (1.0 - PI / 4.0)` on the **first tower layer only** (`0.0` emits none). `cargo test -p wipe-tower --test wipe_tower_tdd 2>&1 | tee target/test-output.log`
- **AC-2c** Auto brim sentinel (`prime_tower_brim_width = -1.0`). Resolves to `4.0` mm at `top_z = 50.0` and `8.0` mm at `top_z = 150.0` (`WipeTower::get_auto_brim_by_height`). `cargo test -p wipe-tower --test wipe_tower_tdd 2>&1 | tee target/test-output.log`
- **AC-3** Backward max-propagation (`plan_tower`). For layers with purge depths `(6.0, 2.0, 4.0)` and `prime_tower_width = 60.0`, planned depths propagate top-down to `(6.0, 6.0, 4.0)` with tower-wide max `6.0 + line_width`. `cargo test -p wipe-tower --test wipe_tower_body_tdd 2>&1 | tee target/test-output.log`
- **AC-3b** Framework uniformity (`prime_tower_enable_framework = true`). Forces later tower layers to match the first tower layer's planned depth (`3 * block_depth` when layer 0 has 3 tool changes and later layers have 1); `false` preserves per-layer depth. `cargo test -p wipe-tower --test wipe_tower_body_tdd 2>&1 | tee target/test-output.log`
- **AC-4** Idle layers (`wipe_tower_no_sparse_layers`). On a 5-layer print with tool changes only on layers 1 and 4, `false` emits tower-body entities on all 5 layers; `true` emits only on layers 1 and 4. `cargo test -p wipe-tower --test wipe_tower_body_tdd 2>&1 | tee target/test-output.log`
- **AC-5** `finish_layer` assembly order. Inner perimeter → grid infill → outer wall → first-layer brim, all `ExtrusionRole::WipeTower` on `RegionKey "__wipe_tower__"`, via anchor-free `push_entity_with_priority` coexisting with anchored `insert_entity_at` purge blocks. `cargo test -p wipe-tower --test wipe_tower_body_tdd 2>&1 | tee target/test-output.log`
- **AC-6** Sparse grid bridging (`wipe_tower_bridging`). At `4.0` with `pitch = 0.6`, sparse lines space `4.0` mm apart (`max(pitch, bridging)`); at default `10.0` on a sub-10 mm depth, spacing matches the pitch floor. `cargo test -p wipe-tower --test wipe_tower_body_tdd 2>&1 | tee target/test-output.log`
- **AC-7** First-layer solid infill rule. First tower layer uses solid full-coverage pitch; mid-print layer uses AC-6 sparse bridging. `cargo test -p wipe-tower --test wipe_tower_body_tdd 2>&1 | tee target/test-output.log`
- **AC-8** Forced finish filament (`wipe_tower_filament = 2`). Body entities on a 2-tool print carry `tool_index = 1`; `0` (auto) keeps `tc.to_tool`. `cargo test -p wipe-tower --test wipe_tower_body_tdd 2>&1 | tee target/test-output.log`
- **AC-9** Smooth timelapse tower (`timelapse_type = "smooth"`, `enable_prime_tower = true`). Single-filament print emits outer-wall-only tower layer on every object layer with equalised depth; `"traditional"` emits none. `cargo test -p wipe-tower --test wipe_tower_body_tdd 2>&1 | tee target/test-output.log`
- **AC-10** Smooth timelapse suppression (`machine-gcode-emit`). With `enable_prime_tower = true` and `timelapse_type = "smooth"` (or `"1"`), `InjectionSite::TimeLapse` emits zero snapshots regardless of `slicer_sdk::host::extruder_count()`; `"traditional"` / `"0"` or `enable_prime_tower = false` matches the existing `printer_structure` gate. `cargo test -p machine-gcode-emit --test machine_gcode_emit_tdd 2>&1 | tee target/test-output.log`
- **AC-11** Gap corridor (`prime_tower_skip_points`). Default `true` emits an open wall polyline carrying one gap corridor; `false` emits a closed loop. `cargo test -p wipe-tower --test wipe_tower_body_tdd 2>&1 | tee target/test-output.log`
- **AC-12** Registry bounds & scope checks. `wipe_tower_filament = -1`, `prime_tower_infill_gap = "99%"`, `prime_tower_brim_width = -2.0`, `filament_prime_volume = 0.5`, `timelapse_type = "spiral"`, and `tool_config:0:wipe_tower_no_sparse_layers = true` fail validation naming the key; `"110%"`, `-1.0`, and `tool_config:1:filament_prime_volume = 60.0` succeed. `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd 2>&1 | tee target/test-output.log`
- **AC-13** Generated docs. `docs/15_config_keys_reference.md` lists all new keys under their owners and `cargo xtask gen-config-docs --check` exits 0.
- **AC-14** Canonical `"0"` / `"1"` spellings for `timelapse_type`. `"1"` activates smooth mode identically to `"smooth"`, `"0"` selects traditional identically to `"traditional"`, and unknown spellings fail fatally naming `timelapse_type`. `cargo test -p wipe-tower --test wipe_tower_body_tdd 2>&1 | tee target/test-output.log`
- **AC-15** Tower `bed_exclude_area` & widened `printable_area` check (absorbed `05(b)`). Tower whose deepest planned layer + brim escapes `printable_area` **or** has a corner inside a non-degenerate `bed_exclude_area` (including Orca point-string format `["0x0","20x0","20x20","0x20"]`) fails with `ModuleError::fatal(3, ...)` naming the key and offending corner. Absent/degenerate `bed_exclude_area` excludes nothing. `cargo test -p wipe-tower --test bed_bounds_tdd 2>&1 | tee target/test-output.log`
- **AC-16** Per-tool `filament_prime_volume` (folded `166`). With `prime_volume = 45.0` and `filament_prime_volume = [30.0, 90.0]`, incoming tool 0 purges `30.0` mm³ and tool 1 purges `90.0` mm³ (before flush-into / `minimal_purge_for`); when `filament_prime_volume` is absent and `prime_volume = 70.0`, both purge `70.0` mm³. `cargo test -p wipe-tower --test wipe_tower_tdd 2>&1 | tee target/test-output.log`
- **AC-17** `tool_change_on_wipe_tower` pre-`Tx` travel (folded `166`). With `enable_prime_tower = true` and `tool_change_on_wipe_tower = true`, `DefaultGCodeEmitter::emit_instance` pushes a zero-E travel move to `(wipe_tower_x, wipe_tower_y)` immediately before `GCodeCommand::ToolChange`; with `false` (default), no pre-`Tx` tower travel is emitted. `cargo test -p slicer-gcode --test gcode_emit_tdd -- tool_change_on_wipe_tower 2>&1 | tee target/test-output.log`
- **AC-18** `wait_for_temp_on_wipe_tower` deferred wait (folded `165`). With `wait_for_temp_on_wipe_tower = true` and `nozzle_temperature = [200, 230]`, `machine-gcode-emit` emits non-blocking `Temperature { tool: 1, celsius: 230.0, wait: false }` ahead of `ToolChange { to: 1 }` and blocking `Temperature { tool: 1, celsius: 230.0, wait: true }` before the tower wipe moves; with `false` (default), neither is emitted. `cargo test -p machine-gcode-emit --test machine_gcode_emit_tdd -- wait_for_temp_on_wipe_tower 2>&1 | tee target/test-output.log`
- **AC-N1** Cross-module leakage guard. A module declaring none of these keys sees `None` for all of them via `bind_module_config_view`. `cargo test -p slicer-runtime --test contract -- config_view_binding_tdd 2>&1 | tee target/test-output.log`
- **AC-N2** Dynamic `wipe_tower_filament` range check. `wipe_tower_filament = 5` on a 2-tool print fails fatally naming the key and valid range. `cargo test -p wipe-tower --test wipe_tower_body_tdd 2>&1 | tee target/test-output.log`
- **AC-N3** Packet 58 by-object forced-off honored. On a 2-object `PrintSequence::ByObject` print with `enable_prime_tower = true` (including `timelapse_type = "smooth"`), the host clears `enable_prime_tower = false` and `wipe-tower` emits zero entities. `cargo test -p slicer-runtime --test e2e -- by_object_emission_e2e_tdd::by_object_disables_prime_tower 2>&1 | tee target/test-output.log`
- **AC-N4** Belt-printer composition (late-merge delta). With `belt_floor = Some(_)` and `belt_purge_tower_enabled = true`, `WipeTower::run_finalization` emits zero entities (even with `timelapse_type = "smooth"`); with `belt_purge_tower_enabled = false`, all body/brim/wall entities are clipped via `belt_floor.clip_polyline_above_floor`. `cargo test -p wipe-tower --test wipe_tower_body_tdd 2>&1 | tee target/test-output.log`
- **AC-N5** Tower disabled inertness. With `enable_prime_tower = false` and `timelapse_type = "smooth"`, zero tower entities are emitted and traditional timelapse injection is unchanged. `cargo test -p wipe-tower --test wipe_tower_body_tdd 2>&1 | tee target/test-output.log`

## Verification

Capture every `cargo test` run with `2>&1 | tee target/test-output.log` and confirm `rg 'test result: ok\. [1-9]' target/test-output.log`.

- `cargo test -p wipe-tower 2>&1 | tee target/test-output.log`
- `cargo test -p machine-gcode-emit --test machine_gcode_emit_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-gcode --test gcode_emit_tdd -- tool_change_on_wipe_tower 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test contract -- config_view_binding_tdd integrated_parity_wipe_tower_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test e2e -- slice_end_to_end_tdd by_object_emission_e2e_tdd 2>&1 | tee target/test-output.log`
- `cargo xtask gen-config-docs --check`
- `cargo xtask build-guests --check` (exit `0` after rebuilding `wipe-tower` and `machine-gcode-emit`)
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-fmt`
- `cargo xtask check-test-quality`
- **Rule 8 live differential** against installed `C:\Program Files\OrcaSlicer\orca-slicer.exe` (presets from `target/orca-vendor`), executed at `/swarm` closure per `implementation-plan.md` Step 7.

## Docs impact

- `docs/15_config_keys_reference.md`: regenerate via `cargo xtask gen-config-docs` (adds all new `wipe-tower` and `machine-gcode-emit` keys). Verify: `cargo xtask gen-config-docs --check`.
- `docs/DEVIATION_LOG.md`: append rows for the recorded divergences above (re-derive next free `DEV-###` IDs via `rg -o '^\| DEV-[0-9]{3}' docs/DEVIATION_LOG.md | sort -u | tail -1`).

## Implementation closure record (2026-12-28)

Implemented on branch `pkt/20-prime-tower-body-parity`.

### Files changed

- `modules/core-modules/wipe-tower/wipe-tower.toml`: declared the 12 `wipe-tower` schema keys (including host-owned `layer_height` co-declaration without default and `bed_exclude_area` with no default, plus per-tool `filament_prime_volume`).
- `modules/core-modules/wipe-tower/src/lib.rs`: per-layer/global depth planning (`plan_tower_depths`, cumulative-Y block tiling, framework uniformity, canonical `WipeTower2::plan_tower` backward max-propagation, idle-layer gating, smooth equalisation), `scan_pitch`, `auto_brim_width` / `brim_loops`, `emit_finish_layer` (inner perimeter → grid infill → open/closed outer wall → first-layer brim via anchor-free `push_entity_with_priority`), forced `wipe_tower_filament` + fatal range check, widened bed-bounds and `bed_exclude_area` corner checks, `belt_floor` guard/clipping, and per-tool `filament_prime_volume` override.
- `modules/core-modules/wipe-tower/Cargo.toml`: added `toml = "0.8"` dev-dependency for the schema guard.
- `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`, `src/lib.rs`: declared `timelapse_type`, `enable_prime_tower`, `wait_for_temp_on_wipe_tower`; added smooth-timelapse `InjectionSite::TimeLapse` suppression; added pre-`Tx` non-blocking `M104` and tower-entry blocking `M109` via the packet 66 per-tool thermal seam; indexed root `ConfigValue::List` by tool for direct `ConfigView` fixtures.
- `crates/slicer-gcode/src/compat/orca.rs`: removed the `prime_tower_brim_width` and `wipe_tower_no_sparse_layers` `ORCA_CONFIG_PADDING` twins.
- `crates/slicer-gcode/src/emit.rs`: emitted the `tool_change_on_wipe_tower` zero-E travel move to `(wipe_tower_x, wipe_tower_y)` immediately before `GCodeCommand::ToolChange` when tower is enabled and not belt-purge-clipped.
- Tests: new `modules/core-modules/wipe-tower/tests/wipe_tower_config_schema_tdd.rs` and `wipe_tower_body_tdd.rs`; extended `wipe-tower/tests/{wipe_tower_tdd.rs, bed_bounds_tdd.rs, finalization_live_tdd.rs}`, `machine-gcode-emit/tests/machine_gcode_emit_tdd.rs`, `slicer-gcode/tests/gcode_emit_tdd.rs`, `slicer-scheduler/tests/integration/config_bounds_enforcement_tdd.rs`, `slicer-runtime/tests/contract/config_view_binding_tdd.rs`, `slicer-runtime/tests/e2e/by_object_emission_e2e_tdd.rs`.
- `docs/15_config_keys_reference.md`: regenerated (495 module keys, 82 host keys, 33 Orca deviations).
- `docs/DEVIATION_LOG.md`: appended `DEV-215`..`DEV-221` for the seven recorded divergences above.
- `Cargo.lock` plus 48 guest `Cargo.lock` files updated by `cargo xtask build-guests --sync-locks` (lock convergence; 27 root-workspace members skipped by design).

### Deviations from the authored plan

- **AC-3 prose arithmetic:** canonical `WipeTower2::plan_tower` over raw depths `(6.0, 2.0, 4.0)` with top-down propagation yields planned depths `(6.0, 4.0, 4.0)` and tower max `6.0 + line_width` (`6.4` at `line_width = 0.4`); `WipeTower2::plan_tower`'s `depth[j] - this_layer_depth < 2 * line_width` check leaves layer 0 at `6.0` and raises layer 1 to `4.0` from the top layer, not `(6.0, 6.0, 4.0)` as the AC prose sketched. `wipe_tower_body_tdd.rs` pins the canonical `[6.0, 4.0, 4.0]` and max `6.4`.
- **AC-2 row-count wording:** `prime_tower_infill_gap` scales scan-line pitch (`150%` → `0.75` mm at `0.5` mm line width; `200%` → `1.0` mm), while fixed purge volume keeps the scan-row count unchanged rather than halving it. Live OrcaSlicer 2.5.1 Type1 D2 showed the same 8 rows at `z=2.0` with spacing `0.75` → `1.00` mm and depth growth (`7.25` → `9.5` mode); port depth grew `6.0` → `8.0` with matching pitch `0.75` → `1.00` mm. Tests pin pitch/density and canonical row invariance.
- **`layer_height` denied scopes:** the co-declared host key intentionally has no `denied_scopes`; adding `WHOLE_PRINT_ONLY` would make the registry union a new denial onto host key `layer_height` and break existing production `layer_range` height-profile tests. Documented in the schema guard and tests.
- **`enable_prime_tower` scope split:** `enable_prime_tower` carries `WHOLE_PRINT_ONLY` denied scopes in `machine-gcode-emit`; the existing by-object e2e fixture was updated to author it globally only (no object scope) and include `timelapse_type = "smooth"` for AC-N3 (packet 58's host override still clears it for multi-object by-object prints).
- **`tool_config_value` list indexing:** `machine-gcode-emit` now indexes root `ConfigValue::List` entries by tool index so AC-18's `nozzle_temperature = [200, 230]` works for direct `ConfigView` fixtures as well as resolved per-tool vectors.

### Verification results (closing tree)

- `cargo xtask build-guests --sync-locks && cargo xtask build-guests && cargo xtask build-guests --check` — all exit 0; final check fresh (0 built; lock sync 48 files).
- `cargo xtask gen-config-docs` and `--check` — exit 0 (`495 module keys, 82 host keys, 33 Orca deviation(s)`).
- `cargo build --workspace` — exit 0.
- `cargo check --workspace --all-targets` — exit 0.
- `cargo clippy --workspace --all-targets -- -D warnings` — exit 0.
- `cargo xtask check-literals` — exit 0 (`0 violation(s) in 0 file(s)`).
- `cargo xtask check-test-quality` — exit 0 (`0 finding(s) in 0 file(s)`).
- `cargo xtask check-fmt` — exit 0 (`80 package(s) clean`); `cargo fmt -p wipe-tower` applied after the final test addition.
- `cargo test -p wipe-tower --no-fail-fast` — 73 passed across 7 binaries (14 + 11 + 10 + 1 + 15 + 2 + 20), 0 failed.
- `cargo test -p machine-gcode-emit --test machine_gcode_emit_tdd --no-fail-fast` — 41 passed, 0 failed.
- `cargo test -p slicer-gcode --test gcode_emit_tdd --no-fail-fast -- tool_change_on_wipe_tower` — 1 passed (47 filtered), 0 failed.
- `cargo test -p slicer-scheduler --test scheduler_integration --no-fail-fast -- config_bounds_enforcement_tdd` — 37 passed (71 filtered), 0 failed.
- `cargo test -p slicer-runtime --test contract --no-fail-fast -- config_view_binding_tdd integrated_parity_wipe_tower_tdd` — 20 passed (302 filtered), 0 failed.
- `cargo test -p slicer-runtime --test e2e --no-fail-fast -- slice_end_to_end_tdd by_object_emission_e2e_tdd` — 39 passed (165 filtered), 0 failed.

### Rule 8 live differential

- OrcaSlicer: installed `C:\Program Files\OrcaSlicer\orca-slicer.exe`, artifact header `; generated by OrcaSlicer 2.5.1`.
- Presets: `target/orca-vendor` materialized by `prepare_orca_vendor.ps1` (`Bambu Lab X1 Carbon 0.4 nozzle.json`, `0.20mm Standard @BBL X1C.json`, scratch `P92 Filament A/B/C` derived from the BBL PLA template). BBL-vendor presets force Type1 (`Print::wipe_tower_type` returns Type1 when `is_BBL_printer()`); for Type2-sensitive cases a scratch non-BBL copy (`Custom X1 Carbon 0.4 nozzle.json` + `0.20mm Standard @Custom X1C.json`, registered in the scratch `target/orca-vendor/BBL.json`) selected `wipe_tower_type = type2` with `single_extruder_multi_material = 0` and `layer_change_gcode = G92 E0` (non-BBL Marlin relative-E validation). Both scratch presets live under ignored `target/`.
- Models (generated by `target/scratch/orca-diff-20/make_models20.py`, synthetic cubes with `Metadata/model_settings.config` extruder sidecars): `two_tool_10.3mf` (two 10 mm cubes, extruders 1/2), `two_tool_50.3mf` / `two_tool_150.3mf` (same at 50/150 mm), `two_tool_short_10.3mf` (tool 0 10 mm, tool 1 4 mm), `three_tool_10.3mf` (tools 0/1 10 mm, tool 2 0.2 mm pad), `cube20.stl` (20×20×10 mm single-tool cube).
- Driver/evidence: `target/scratch/orca-diff-20/run_diff20_final.py`, `diff20_final.json`, `final_run.log`, per-case `target/scratch/orca-diff-20/out/final_orca_*` and `final_port_*`.
- Orca command shape: `orca-slicer.exe --slice 0 --load-settings <machine>;<process> --load-filaments <P92 A[;B[;C]]> --arrange=0 --auxiliary-fan=0 --additional-cooling-fan-speed=0 --machine-start-gcode=START --machine-end-gcode=END --change-filament-gcode=CHANGE --enable-prime-tower=1 --wipe-tower-x=30 --wipe-tower-y=50 --prime-tower-width=60 --wipe-tower-wall-type=rectangle [T2: --wipe-tower-type=type2 --layer-change-gcode=G92\ E0 --single-extruder-multi-material=0] [per-case overrides] --outputdir <dir> <model>`.
- Port command shape: `target/debug/pnp_cli.exe slice --model <model> --module-dir modules/core-modules --no-default-module-paths --config <per-case JSON> --output <out.gcode> --no-progress-events`; port config uses `layer_height=0.2`, `nozzle_diameter=0.4`, `line_width=0.5` (matches Orca's nozzle×1.25 perimeter width), `prime_tower_width=60`, `prime_volume=45`, `retract_length=2`, matching start/end/change macros, two tools at `nozzle_temperature=[200,230]`/`initial=[200,200]`, and matching per-case keys.
- Measurement scope: tower moves isolated by coordinate region (`15..105 × 30..85` mm), layer Z from `; Z_HEIGHT:` (Type1) / `;Z:` (Type2/port), plus raw `CHANGE`, `M104`/`M109`, and `TIMELAPSE` line counts.

| Case | Mode/model + overrides | OrcaSlicer 2.5.1 measured | Port measured | Verdict |
|---|---|---|---|---|
| D1 default | T1 · `two_tool_10.3mf` | 50 tower layers; first outward X `3.2`; `z=2.0` scan pitch `0.75` mm (8 rows of dx=59); non-first depth mode `7.25`; first-layer len `1948.876` | 50 layers; first outward `3.2`; scan pitch `0.75` mm (dx=59 rows); non-first depth mode `6.0`; first-layer len `2173.376` | Match on layers, brim, default pitch; body depth/wall geometry differs (`7.25` vs `6.0`, recorded single-tower union) |
| D2 `prime_tower_infill_gap=200%` | T1 · `two_tool_10.3mf` | 50 layers; `z=2.0` pitch `1.00` mm (same 8 rows); depth mode `7.25`→`9.5`; first-layer len `2282.376` | 50 layers; `z=2.0` pitch `1.00` mm; depth `6.0`→`8.0`; first-layer len `2207.376` | Match on pitch doubling and row invariance; depth/geometry offset as D1 |
| D3 auto brim (`-1`) @ 50 / 150 mm | T1 · `two_tool_50.3mf` / `two_tool_150.3mf` | outward X `4.114` / `8.227` mm (250 / 750 layers) | outward X `4.114` / `8.227` mm (250 / 750 layers) | Match on auto-brim width and layer count |
| D4 `prime_tower_enable_framework=1` | T1 · `three_tool_10.3mf` | 50 layers; non-first depth mode `14.0` (range `14.0..18.57`; baseline D1 `7.25`); first-layer len `2827.376` | 50 layers; non-first depth `12.0` (range `12.0..12.0`; baseline `6.0`); first-layer len `3227.376` | Match on framework expanding/equalising depth; exact span differs (T1 body + ram geometry vs port body) |
| D5 `wipe_tower_no_sparse_layers=1` | T2 · `two_tool_short_10.3mf` off vs on | off/on both 20 tower layers (`0.2..4.0`, the toolchange span), no geometry delta | off/on both 20 tower layers, no geometry delta | Not observable on this live fixture (spanned tower equals toolchange span; Orca CLI drops floating pads); AC-4 unit test pins the 5-layer idle fixture |
| D6 `wipe_tower_bridging=4` | T1 · `two_tool_10.3mf`; T2 off/on check | T1 byte-identical to D1 (first-layer len `1948.876`, total `36875.336`); T2 off/on byte-identical apart from config header (first-layer solid grid unchanged; no non-first sparse body in fixture) | port default total extrusion `58376.376` → `41030.376` with `wipe_tower_bridging=4` (sparse spacing `0.75` floor → `4.0` mm, fewer rows) | Live Orca 2.5.1 does not expose the key here (Type1 ctor hardcodes bridging `10.0`); port honors AC-6; Type2 live sparse-grid check deferred |
| D7 `wipe_tower_filament=2` | T2 · `two_tool_10.3mf` | first-layer len `1539.429`→`1674.429`; non-first depth mode `4.0`→`5.0`; total `27967.851`→`31221.334` | total `58376.376` unchanged from default; only config block changes; unit AC-8 pins body entity `tool_index=1` | Live g-code divergence: port IR tool index verified by AC-8 but extrusion flow/geometry not re-driven by forced finish filament |
| D8 smooth / traditional | T1 · `cube20.stl`, `timelapse_type=1/0`, `time_lapse_gcode=TIMELAPSE` | smooth: 50 layers, first outward `3.2`, wall-only body with first-layer taper (`10.36`→`5.789` y-span), first-layer len `1282.59`; 50 `TIMELAPSE`; traditional: 0 tower layers, 50 `TIMELAPSE` | smooth: 50 layers, outward `3.2`, wall-only body plus first-layer brim, constant `5.789` span, first-layer len `1149.223`; 0 `TIMELAPSE`; traditional: 0 layers, 50 `TIMELAPSE` | Match wall-only/traditional zero tower and first-layer brim; divergences: non-first-layer taper (recorded DEV-221) and TimeLapse template markers (port suppresses per AC-10; installed 2.5.1 emitted 50) |
| D9 `prime_tower_skip_points=0` | T1 · `two_tool_10.3mf` | full-height left-wall closed layers `27/49` → `49/49`; 50 layers; first outward `3.2` | `0/49` → `49/49`; 50 layers; first outward `3.2` | Match closure response (closed outer wall loop) |
| D10 `filament_prime_volume=30,90` | T1 · `two_tool_10.3mf` | depth mode `7.25`→`13.25` (range `5.0..17.82`); first-layer len `1948.876`→`2758.876` | depth `6.0`→`12.0`; first-layer len `2173.376`→`3227.376` | Both honor per-tool purge volumes; depth grows in both (exact geometry differs) |
| D11 `tool_change_on_wipe_tower=1` | T2 · `two_tool_10.3mf` | toolchange/wipe block changes vs baseline (3,233 unified-diff lines; retract/travel ordering around `CHANGE` shifts; total `27967.851`) | extra zero-E `G0 X30 Y50` immediately before `CHANGE` (two pre-CHANGE tower travels vs one default); AC-17 unit test pins move before `ToolChange` | Both respond to key; port pre-`Tx` travel observed; Orca's surrounding toolchange ordering differs (block reorder) |
| D12 `wait_for_temp_on_wipe_tower=1` | T2 · `two_tool_10.3mf`, SEMM=0 | 53 `M104` + 50 `M109`; each toolchange emits preheat `M104` and blocking `M109 S200/230 ;_WAIT_FOR_TEMP_ON_WIPE_TOWER` before tower wipe (200 first layer, 230 later) | preheat `M104 T<n> S200/230` ahead of `CHANGE` and blocking `M109 T<n> S200/230` immediately before tower wipe (204/98 due to 203 toolchange cycles vs Orca 50) | Match deferred-wait semantics, timing and target temperatures; emission counts differ due to toolchange-cycle splitting |

Live-differential observations and divergences (beyond the seven recorded rows):

- Type1/Type2 body geometry differs as expected from the recorded single-tower union: `prime_tower_infill_gap` is a Type1 spacing key in canonical, while canonical Type2 uses `wipe_tower_extra_spacing`/`wipe_tower_extra_flow` and `wipe_tower_bridging`; the port applies the Type1-style gap pitch to its one body, and Type1's `WipeTower::WipeTower` hardcodes `m_bridging(10.f)` in the installed binary. Live depth/geometry offsets are therefore not a formula mismatch inside the chosen single body.
- `wipe_tower_filament=2` changes Orca Type2's live body volume/depth, while port's g-code output is unchanged (IR entity `tool_index=1` is pinned by AC-8).
- On two-tool prints the port emits extra `CHANGE`/tool-change cycles per layer (`203` vs Orca `50` on `two_tool_10.3mf`, `1003` vs `250`, etc.), which explains the larger `M104`/`M109` counts in D12; this is pre-existing emitter scheduling outside the new tower-body entity emission, but it is visible in Rule 8.
- Smooth timelapse: port implements AC-10 (suppresses `InjectionSite::TimeLapse` when `enable_prime_tower && timelapse_type == smooth/1`), while the installed OrcaSlicer 2.5.1 BBL Type1 run still emitted the user `time_lapse_gcode` template once per layer (50 markers). Port also emits only first-layer brim (no non-first-layer taper, DEV-221).
- Idle-layer live fixture limitation: non-project 3mf objects are dropped to the bed by Orca's CLI loader, and a multi-pad floating object was rejected by the installed CLI; with toolchange span equal to tower span, `wipe_tower_no_sparse_layers` had no geometric delta in either engine on the live fixture. AC-4 unit coverage remains the verified gate.
- Type2 custom-machine non-first layers emitted toolchange wipe rows without the full inner-perimeter/grid/wall body that the port emits every layer; this is part of the deferred Type1/Type2 selector/body-shape work rather than a hidden tweak to the single body.

### Rule 9 deferral drafts (unnumbered — orchestrator assigns IDs)

1. **Type1/Type2 tower selector and per-type geometry.** Implement `wipe_tower_type` selection so Type1 and Type2 body shapes/planning can diverge canonically (covers single-tower union, Type1 `wipe_tower_bridging` hardcode, `prime_tower_infill_gap` vs `wipe_tower_extra_spacing`, and Type2 per-layer wipe-integrated body vs full finish-layer body). Existing packet 20 records the union in `DEV-215`; this draft is the follow-up owner.
2. **Soluble-lookahead solid trigger.** Canonical Type2 `finish_layer` forces solid infill when the next layer has a soluble filament wipe/ram; the packet's `finish_layer` body has no soluble-filament lookahead yet (also listed in `_20`'s out-of-scope note).
3. **Emitter-side travel-avoid-perimeter routing through skip-point gaps.** `prime_tower_skip_points` currently controls only the open gap corridor in the outer wall; emitter travel avoidance through the gap is still deferred (`DEV-217`).
4. **`single_extruder_multi_material` gating for `wait_for_temp_on_wipe_tower`.** Canonical `WipeTower2::wait_for_temp_enabled` disables the wait when `single_extruder_multi_material` is true; port gates on `wait_for_temp_on_wipe_tower` alone until SEMM lands (`DEV-219`).
5. **Forced `wipe_tower_filament` live g-code emission.** Wire the forced 1-based finish filament selection into extrusion flow/tool-index path emission so live g-code geometry/tool choice matches Orca Type2 D7 (unit AC-8 already pins IR `tool_index`).
6. **Toolchange-cycle grouping parity.** Align emitter per-layer toolchange scheduling/path ordering so two-tool prints do not emit extra `CHANGE` cycles (`203` vs Orca `50` on the Rule 8 two-tool fixture), which currently inflates purge/wipe and wait-temperature counts.
7. **Smooth-timelapse template injection gate recheck.** Confirm against the target OrcaSlicer version whether `time_lapse_gcode` user-template injection in smooth+prime-tower mode is suppressed (documented `GCode.cpp::process_layer` gate / AC-10) or still emitted (observed 50 markers in installed 2.5.1 BBL Type1); reconcile port suppression behavior with the version matrix.
8. **Orca-compatible live idle-layer fixture.** Add a project-format 3mf fixture that preserves floating/part z placements (or a supported split-part construction) so `wipe_tower_no_sparse_layers` can be live-diffed against Orca rather than only unit-tested (AC-4).
