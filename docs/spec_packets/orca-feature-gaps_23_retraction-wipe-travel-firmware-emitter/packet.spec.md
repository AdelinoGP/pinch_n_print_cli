---
packet: orca-feature-gaps_23_retraction-wipe-travel-firmware-emitter
status: implemented
---

# Retraction minimum travel, layer-change gate, wipe move & before/after split, firmware mode, Z-hop style/slope, Z offset, and cut/EC distance placeholders

## Goal

Make twelve retraction keys (eleven P37 keys plus ticket `165`'s folded `retract_after_wipe`) drive live emission behaviour in `DefaultGCodeEmitter` (`crates/slicer-gcode/src/emit.rs`) and `machine-gcode-emit` (`modules/core-modules/machine-gcode-emit/`), declared on `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`) using ADR-0075 `vector_scope` array explosion with zero new `ResolvedConfig` typed fields.

## Why

The legacy draft packet (`277-retraction-wipe-travel-firmware-emitter`, P37) drifted against current architecture (triage row 23 in `docs/specs/orca-feature-gap/issues/158-asset-packet-drift-triage.md` and ticket `214`):

1. **Scalar-global `ResolvedConfig` fields (S8, S11).** Proposed eleven new typed fields on `ResolvedConfig`, breaking the frozen postcard `RegionMapIR` layout and ignoring [ADR-0075](../../adr/0075-two-tier-extruder-and-tool-config-model.md) (`orca-feature-gaps_54_two-tier-extruder-and-tool-config-model`).
2. **Module `default` on host keys (S9).** Declaring `default` in `machine-gcode-emit.toml` raises `RegistryWarning::ModuleDefaultForHostKey`.
3. **Wrong placeholder names (Rule 8).** Legacy draft tested plural `[retraction_distances_when_cut]` / `[retraction_distances_when_ec]` for a single active filament's scalar value. Canonical `GCode::update_placeholder_parser_with_variant_params` / `GCode::set_extruder` / `WipeTowerIntegration::append_tcr` (`src/libslic3r/GCode.cpp`) publish **singular** `[retraction_distance_when_cut]` / `[retraction_distance_when_ec]` for the active filament and **plural** `[retraction_distances_when_cut]` / `[retraction_distances_when_ec]` for the full per-filament array.
4. **Missing folded key from ticket `165`.** `retract_after_wipe` (`coPercents`, default `0%`, `vector_scope = tool` per ticket `214`) partitions the remaining retract after the wipe move together with `retract_before_wipe`.
5. **Missing canonical wipe-speed / retract-during-wipe math (`Wipe::calculateWipeRetractionLengths`, `GCode.cpp`).** Legacy draft emitted a simplistic 50/50 split without canonical's `retract_after_wipe` clamp (`min(clamp(v * 0.01, 0, 1), 1 - before_wipe)`), wipe-speed floor (`max(wipe_speed, 10.0)` mm/s), or `role_based_wipe_speed` hook (shared with `orca-feature-gaps_31_seam-scarf-joint-emitter`).
6. **False-green verification commands (S6) and missing Rule 8 differential plan (S2).**
7. **Missing packet 58 by-object Z-hop preservation and IMEX multi-gantry note.**

All twelve keys currently have zero live behaviour in `crates/` or `modules/`. None appear in `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`).

## Scope

- In:
  - Twelve `HOST_RUNTIME_KEYS` declarations in `crates/slicer-ir/src/resolved_config.rs` (zero new typed `ResolvedConfig` fields; zero `RegionMapIR` bump):
    - `retraction_minimum_travel` (`float`, default `"2.0"`, `VectorScope::Extruder`, `TOOL_CAPABLE_SCOPES`)
    - `retract_when_changing_layer` (`bool`, default `"false"`, `VectorScope::Extruder`, `TOOL_CAPABLE_SCOPES`)
    - `wipe` (`bool`, default `"false"`, `VectorScope::Extruder`, `TOOL_CAPABLE_SCOPES`)
    - `wipe_distance` (`float`, default `"1.0"`, `min = 0.0`, `VectorScope::Extruder`, `TOOL_CAPABLE_SCOPES`)
    - `retract_before_wipe` (`percent`, default `"100"`, `VectorScope::Extruder`, `TOOL_CAPABLE_SCOPES`)
    - `retract_after_wipe` (`percent`, default `"0"`, `VectorScope::Tool`, `TOOL_CAPABLE_SCOPES`) — folded from ticket `165`
    - `use_firmware_retraction` (`bool`, default `"false"`, `VectorScope::None`, `WHOLE_PRINT_ONLY_SCOPES`)
    - `z_hop_types` (`string`, enum `auto` / `normal` / `slope` / `spiral`, default `"slope"`, `VectorScope::Extruder`, `TOOL_CAPABLE_SCOPES`)
    - `travel_slope` (`float`, default `"3.0"`, `min = 1.0`, `max = 90.0`, `VectorScope::Extruder`, `TOOL_CAPABLE_SCOPES`)
    - `z_offset` (`float`, default `"0.0"`, `VectorScope::None`, `WHOLE_PRINT_ONLY_SCOPES`)
    - `retraction_distances_when_cut` (`float`, default `"18.0"`, `min = 10.0`, `max = 18.0`, `VectorScope::Tool`, `TOOL_CAPABLE_SCOPES`)
    - `retraction_distances_when_ec` (`float`, default `"10.0"`, `min = 0.0`, `max = 10.0`, `VectorScope::Tool`, `TOOL_CAPABLE_SCOPES`)
  - Emitter wiring inside `DefaultGCodeEmitter::emit_instance` (`crates/slicer-gcode/src/emit.rs`):
    - `retraction_minimum_travel` travel-distance gate on entity retract/unretract pairs (skips pair when attached travel XY length `< threshold`).
    - `retract_when_changing_layer` gate on Z-changing layer transitions (`layer_z + z_offset != prev_z`).
    - Wipe path emission & canonical `Wipe::calculateWipeRetractionLengths` three-part split (`before_wipe`, `during_wipe`, `after_wipe`), with `retract_after_wipe` clamped to `min(clamp(v * 0.01, 0, 1), 1 - before_wipe)` and a `role_based_wipe_speed` hook (defaults `true` when packet 31 is not yet landed; reads `role_based_wipe_speed` once packet 31 lands).
    - `use_firmware_retraction` overriding `RetractMode::Firmware` (`G10` / `G11`) across emitted retract/unretract commands (preserving `path-optimization-default`'s per-command `RetractMode::Firmware` when `use_firmware_retraction == false`).
    - `z_hop_types` strict parser (normalizes canonical `"Auto Lift"`, `"Normal Lift"`, `"Slope Lift"`, `"Spiral Lift"` to snake_case; fatal `GCodeEmitError::Emit` on unknown strings) + `travel_slope` diagonal slope-lift lead-in (`atan2(dz, d_xy) < travel_slope_rad`, XY extent `dz / tan(travel_slope_rad)`).
    - `z_offset` additive shift applied to every emitted Z coordinate (`Move.z`), while keeping `;Z:<layer_z>` layer-change comments unshifted (canonical `layer_z` placeholder subtracts `z_offset`).
  - `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`: declare `retraction_distances_when_cut` and `retraction_distances_when_ec` with **no `default`**, and publish both singular (`[retraction_distance_when_cut]`, `[retraction_distance_when_ec]`) and plural (`[retraction_distances_when_cut]`, `[retraction_distances_when_ec]`) placeholders in `modules/core-modules/machine-gcode-emit/src/lib.rs`.
  - Docs & census updates: `docs/config/host-keys.toml`, `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs`, `crates/slicer-config/tests/registry_census_tdd.rs`, `docs/15_config_keys_reference.md` (via `cargo xtask gen-config-docs`), fresh `docs/DEVIATION_LOG.md` row (re-derived at implementation time), and guest WASM rebuild for `machine-gcode-emit`.
- Out:
  - Full helical arc generation (`G2`/`G3`) for `z_hop_types = "spiral"` and `spiral_lift_fits_printable_area` printable-area check (`GCodeWriter::lazy_lift` / `eager_lift`, `GCodeWriter.cpp`): Rule 9 follow-up ticket draft (spiral style parses cleanly and falls back to normal lift until helical emitter support lands — see ticket `214` Answer).
  - `long_retractions_when_ec` (`coBools`, `nullable = true`): placeholder-only in canonical; tracked in Rule 9 follow-up ticket draft (see ticket `214` Answer).
  - `wipe_inward`, `wipe_inward_distance`, `wipe_on_loops`, `wipe_before_external_loop`, `role_based_wipe_speed`: owned by merged scarf/slope/loop-wipe packet `orca-feature-gaps_31_seam-scarf-joint-emitter`.
  - Canonical `retraction_distances_when_ec` nullable (`nil`) representation: host key defaults to `10.0` (canonical default); nullable `nil` omission tracked in `docs/DEVIATION_LOG.md`.
  - By-object second lift (`GCode::travel_to` retract-lift path): ticket `205`.
  - IMEX gantry-switch retract/unretract synthesis in `slicer_ir::imex::apply_imex_to_gcode`: Rule 9 follow-up ticket draft (same ticket as packet 22).
  - `ORCA_CONFIG_PADDING` edits (Rule 2): none of the twelve keys have a padding row today.

## Depends on

- `orca-feature-gaps_54_two-tier-extruder-and-tool-config-model` (status: `implemented` on `master`).
- Sequencing note (soft coordination, not a hard blocker): `orca-feature-gaps_22_retraction-toolchange-restart-lift-emitter` adds `tool_extension_bool` / `tool_extension_str` and `should_lift` in `crates/slicer-gcode/src/emit.rs`; if implemented first, packet 23 reuses them directly. `orca-feature-gaps_31_seam-scarf-joint-emitter` owns `role_based_wipe_speed` and loop-end wipes (`wipe_on_loops` takes precedence over retract wipe when coinciding on the same loop boundary).

## Design notes

### Key schema & ADR-0075 `vector_scope` table

| Key | Canonical type (`PrintConfigDef::init_fff_params`) | `HOST_RUNTIME_KEYS` `field_type` | Default | Bounds | `vector_scope` | `denied_scopes` | Canonical read site (`OrcaSlicerDocumented`) |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `retraction_minimum_travel` | `coFloats` | `"float"` | `"2.0"` | none | `VectorScope::Extruder` | `TOOL_CAPABLE_SCOPES` | `GCode::needs_retraction` (`GCode.cpp`) |
| `retract_when_changing_layer` | `coBools` | `"bool"` | `"false"` | — | `VectorScope::Extruder` | `TOOL_CAPABLE_SCOPES` | `GCode::change_layer` (`GCode.cpp`) |
| `wipe` | `coBools` | `"bool"` | `"false"` | — | `VectorScope::Extruder` | `TOOL_CAPABLE_SCOPES` | `GCode::extrude_loop` / `extrude_multi_path` / `extrude_path` (`GCode.cpp`) |
| `wipe_distance` | `coFloats` | `"float"` | `"1.0"` | `min: 0.0` | `VectorScope::Extruder` | `TOOL_CAPABLE_SCOPES` | `Wipe::calculateWipeRetractionLengths` (`GCode.cpp`) |
| `retract_before_wipe` | `coPercents` | `"percent"` | `"100"` | none | `VectorScope::Extruder` | `TOOL_CAPABLE_SCOPES` | `Extruder::retract_before_wipe` (`Extruder.cpp`), `Wipe::calculateWipeRetractionLengths` (`GCode.cpp`) |
| `retract_after_wipe` | `coPercents` | `"percent"` | `"0"` | none | `VectorScope::Tool` | `TOOL_CAPABLE_SCOPES` | `Extruder::retract_after_wipe` (`Extruder.cpp`), `Wipe::calculateWipeRetractionLengths` (`GCode.cpp`) |
| `use_firmware_retraction` | `coBool` | `"bool"` | `"false"` | — | `VectorScope::None` | `WHOLE_PRINT_ONLY_SCOPES` | `Extruder::use_firmware_retraction` (`Extruder.cpp`), `GCodeWriter::_retract` / `unretract` (`GCodeWriter.cpp`) |
| `z_hop_types` | `coEnums` | `"string"` (`wire_type: Some("enum")`) | `"slope"` | 4 values | `VectorScope::Extruder` | `TOOL_CAPABLE_SCOPES` | `GCode::to_lift_type` / `needs_retraction` / `change_layer` (`GCode.cpp`) |
| `travel_slope` | `coFloats` | `"float"` | `"3.0"` | `min: 1.0`, `max: 90.0` | `VectorScope::Extruder` | `TOOL_CAPABLE_SCOPES` | `GCodeWriter::travel_to_xyz` / `eager_lift` (`GCodeWriter.cpp`), `GCode::needs_retraction` (`GCode.cpp`) |
| `z_offset` | `coFloat` | `"float"` | `"0.0"` | none | `VectorScope::None` | `WHOLE_PRINT_ONLY_SCOPES` | `GCode::change_layer` / `_do_export` (`GCode.cpp`) |
| `retraction_distances_when_cut` | `coFloats` | `"float"` | `"18.0"` | `min: 10.0`, `max: 18.0` | `VectorScope::Tool` | `TOOL_CAPABLE_SCOPES` | `GCode::update_placeholder_parser_with_variant_params` / `set_extruder` / `do_export` (`GCode.cpp`) |
| `retraction_distances_when_ec` | `coFloats` (`nullable = true`) | `"float"` | `"10.0"` | `min: 0.0`, `max: 10.0` | `VectorScope::Tool` | `TOOL_CAPABLE_SCOPES` | `GCode::update_placeholder_parser_with_variant_params` / `set_extruder` (`GCode.cpp`) |

Note on `retract_after_wipe`: ticket `214` explicitly assigns `vector_scope = "tool"` (matching `filament_retract_after_wipe` per-filament overrides); `TOOL_CAPABLE_SCOPES` ensures both `extruder_config:` and `tool_config:` remain statable with `Extruder(e) < Tool(f)` precedence.

### Exact canonical arithmetic

1. **Before/during/after wipe split (`Extruder::retract_before_wipe`, `Extruder::retract_after_wipe`, `Wipe::calculateWipeRetractionLengths`):**
   - `before_factor = (retract_before_wipe * 0.01).clamp(0.0, 1.0)`
   - `after_factor = (retract_after_wipe * 0.01).clamp(0.0, 1.0).min(1.0 - before_factor)`
   - Given total retraction length `L`:
     - `before = L * before_factor`
     - `after = L * after_factor`
     - `remaining = L - (before + after)`
     - If `remaining <= EPSILON`: emit `{ before, 0.0, after }` (no during-wipe retraction).
     - Else: `wipe_speed_mm_s = max(effective_wipe_speed, 10.0)` where `effective_wipe_speed` is current emitting role speed when `role_based_wipe_speed` is `true` (default until packet 31 lands), else `FeedrateConfig::wipe_speed`.
     - `wipe_path_len = min(available_retrace_len, wipe_distance)`
     - `during_cap = retract_speed_mm_s * wipe_path_len / wipe_speed_mm_s`
     - If `during_cap <= EPSILON`: `{ before, 0.0, after }`
     - Else if `during_cap >= remaining`: `{ before, remaining, after }`
     - Else: `{ before + (remaining - during_cap), during_cap, after }` (excess moves to `before`, matching canonical).
   - Wipe direction invariant: retraces the last extrusion segment(s) in reverse up to `wipe_path_len`; when no prior extrusion exists in the layer, emit no wipe move.
2. **Minimum travel gate (`GCode::needs_retraction`, `GCode.cpp`):**
   - Computes XY Euclidean length of the attached `travel_moves` segment from the entity's last emitted point. If `travel_xy_len < retraction_minimum_travel`, skip the entity's retract/unretract pair. (When no `travel_moves` exist for an entity, do not suppress explicit retracts.)
   - `retraction_minimum_travel = 0.0` disables the gate (all travels retract as before).
3. **Layer-change retract gate (`GCode::change_layer`, `GCode.cpp`):**
   - On entering a new layer where `prev_layer_z` is `Some(pz)` and `layer_z != pz` (with `z_offset` added uniformly to both, cancellation is exact), if `retract_when_changing_layer` is `true`, emit a `GCodeCommand::Retract` using the active tool's `retraction_length_for_tool` / `retraction_speed_for_tool * 60.0` before the layer's first move.
4. **Slope Z-hop lead-in (`GCodeWriter::travel_to_xyz`, `GCodeWriter.cpp`):**
   - `slope_rad = travel_slope_deg.to_radians()`
   - Given `dz = hop_height` and next travel XY delta `delta_xy` with norm `d_xy`:
     - `normal`: emit vertical-only `Move { x: None, y: None, z: Some(layer_z + dz + z_offset), .. }`.
     - `slope` (and `auto` when `d_xy > 0.0`): if `d_xy > 0.0 && dz.atan2(d_xy) < slope_rad`, emit diagonal `Move` to `(last_x + dir_x * dz / tan(slope_rad), last_y + dir_y * dz / tan(slope_rad), layer_z + dz + z_offset)`; if `d_xy == 0.0` or travel is steeper than `slope_rad`, emit vertical-only lift (matching canonical `travel_to_xyz`).
     - `spiral`: accepted by parser; falls back to normal vertical lift until the helical arc follow-up ticket lands (recorded in `docs/DEVIATION_LOG.md`).
5. **Z offset (`GCode::_do_export`, `GCode::change_layer`, `GCode.cpp`):**
   - Every emitted `GCodeCommand::Move { z: Some(z), .. }` adds `z_offset` (`z + z_offset`).
   - `;Z:<layer_z>` layer-change marker comments remain unshifted (canonical `layer_z` placeholder subtracts `z_offset`).
   - `z_offset` also applies consistently in `emit_inter_object_block`'s lift Z (`state.max_printed_z + z_hop_for_tool(next_first_tool) + z_offset`) without changing which tool's `z_hop` is read (packet 58 semantics preserved).
6. **Cut/EC distance placeholders (`GCode::update_placeholder_parser_with_variant_params` / `GCode::set_extruder`, `GCode.cpp`):**
   - `machine-gcode-emit.toml` declares both keys with `type = "float"` and **no `default`**.
   - Publish singular `[retraction_distance_when_cut]` / `[retraction_distance_when_ec]` (active tool via `ConfigView::for_tool`) and plural `[retraction_distances_when_cut]` / `[retraction_distances_when_ec]` (comma-separated list across `0..tool_count()`).

### Preserving packet 58 by-object semantics & IMEX multi-gantry (`a72bf524`)

- Packet 58 (`DefaultGCodeEmitter::emit_inter_object_block`) keeps reading `z_hop_for_tool(next_first_tool)` (incoming tool's hop), `retraction_length_for_tool(state.current_tool)`, and `retraction_speed_for_tool(state.current_tool) * 60.0`. `z_offset` shifts the emitted Z target; `use_firmware_retraction` selects `RetractMode::Firmware` on the emitted `Retract`.
- `slicer_ir::imex::apply_imex_to_gcode` (`crates/slicer-ir/src/imex.rs`) clones primary-layer `Retract`/`Unretract`/`Move` commands onto secondary heads with transformed XY (`ImexHeadTransform`) and inserts gantry-switch `ToolChange` commands without re-running wipe/travel logic. Wipe moves therefore transform cleanly under Copy/Mirror! Gantry-switch retract/unretract synthesis is deferred with packet 22 to the shared Rule 9 IMEX follow-up ticket draft.

### Rule 8 canonical-equivalence plan (closure gate at `/swarm`)

- Before coding: re-verify cited functions in `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`.
- At `/swarm` closure: run live differential against installed `orca-slicer.exe` (`C:\Program Files\OrcaSlicer`, presets from `target/orca-vendor`) on synthetic single- and two-tool models covering: `retraction_minimum_travel = 2.0` vs `0.0`, `retract_when_changing_layer = 1`, `wipe = 1` + `wipe_distance = 2.0`, `retract_before_wipe = 50%` + `retract_after_wipe = 25%` + clamped overflow (`before = 80%`, `after = 50%` → `after` clamped to `20%`), `use_firmware_retraction = 1` (`G10`/`G11`), `z_hop_types = "Normal Lift"` vs `"Slope Lift"` (`travel_slope = 3.0`), `z_offset = 0.5`, `retraction_distances_when_cut = 15`, `retraction_distances_when_ec = 8`. Record binary version and per-case table (no committed goldens).

### Context & ledger hygiene

- Re-derive next free `DEV-###` (`rg -o '^\| DEV-[0-9]{3}' docs/DEVIATION_LOG.md | sort -u | tail -1`) and `HOST_RUNTIME_KEYS.len()` at implementation time.

## OrcaSlicer references

- `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` `PrintConfigDef::init_fff_params`: declares all twelve keys, types, defaults, bounds, and `z_hop_types` enum labels/keys.
- `OrcaSlicerDocumented/src/libslic3r/Extruder.cpp` `Extruder::retract_before_wipe`, `Extruder::retract_after_wipe`, `Extruder::use_firmware_retraction`: percent-to-factor clamping (`after` capped at `1 - before`).
- `OrcaSlicerDocumented/src/libslic3r/GCode.cpp` `Wipe::calculateWipeRetractionLengths`, `GCode::needs_retraction`, `GCode::change_layer`, `GCode::to_lift_type`, `GCode::update_placeholder_parser_with_variant_params`, `GCode::set_extruder`, `GCode::do_export`: three-part wipe split, travel threshold, layer-change retract, `z_offset`, lift-type mapping, and singular/plural cut/EC placeholders.
- `OrcaSlicerDocumented/src/libslic3r/GCodeWriter.cpp` `GCodeWriter::_retract`, `GCodeWriter::unretract`, `GCodeWriter::travel_to_xyz`, `GCodeWriter::lazy_lift`, `GCodeWriter::eager_lift`: `G10`/`G11`, slope-lift trig (`dz / tan(travel_slope)`), and spiral radius/bounds check.

## Acceptance criteria

- **AC-1 (`retraction_minimum_travel`).** Given a single-tool fixture with two entity travels of XY length `1.0` mm and `5.0` mm: at default `retraction_minimum_travel = 2.0`, the `1.0` mm travel emits zero `Retract`/`Unretract` while the `5.0` mm travel emits both; at `0.0`, both travels emit retracts. `cargo test -p slicer-gcode --test gcode_emit_tdd -- minimum_travel_gates_retract`
- **AC-2 (`retract_when_changing_layer`).** Given a two-layer fixture (`layer_z` `0.2` and `0.4`): with `retract_when_changing_layer = true`, a `GCodeCommand::Retract` precedes layer 1's first move (using `retraction_length_for_tool` / `retraction_speed_for_tool * 60.0`); with `false` (default), zero layer-change retracts emit. `cargo test -p slicer-gcode --test gcode_emit_tdd -- retract_on_layer_change`
- **AC-3 (`wipe` + `wipe_distance`).** Given a fixture whose last extrusion segment runs `(0, 0) → (10, 0)` with `wipe = true` and `wipe_distance = 2.0`: a wipe `Move` retraces `(10, 0) → (8, 0)` (exact XY length `2.0` mm, `e: None`) after the retract step and before the travel; with `wipe = false` (default), zero wipe moves emit. With no prior extrusion in the layer, zero wipe moves emit even when `wipe = true`. `cargo test -p slicer-gcode --test gcode_emit_tdd -- wipe_emits_move`
- **AC-4 (`retract_before_wipe` + `retract_after_wipe` canonical split).** Given a wipe-enabled fixture with total retract `2.0`, `wipe_distance = 10.0`, and `retract_speed = 30.0` mm/s: (a) `before = 50%`, `after = 25%` emits pre-wipe `1.0`, during-wipe `0.5`, post-wipe `0.5`; (b) clamp overflow `before = 80%`, `after = 50%` caps `after` at `1 - 0.8 = 0.2` (`1.6` before, `0.0` during, `0.4` after — total always `2.0` within `1e-5`); (c) defaults `before = 100%`, `after = 0%` emit full `2.0` before wipe with zero post-wipe remainder. `cargo test -p slicer-gcode --test gcode_emit_tdd -- wipe_split_before_during_after`
- **AC-5 (`use_firmware_retraction`).** With `use_firmware_retraction = true`, all emitted `Retract`/`Unretract` commands carry `RetractMode::Firmware` (serializing to `G10`/`G11`); with `false` (default), `TravelRetract::mode` passes through unchanged (preserving `path-optimization-default`'s per-command mode). `cargo test -p slicer-gcode --test gcode_emit_tdd -- firmware_mode_selects_g10_g11`
- **AC-6 (`z_hop_types` + `travel_slope`).** Given a `ZHop` of height `0.4` followed by a `20.0` mm X-travel: `normal` emits vertical-only lift (`x: None, y: None, z: layer_z + 0.4`); `slope` with `travel_slope = 3.0°` emits diagonal lift whose XY extent equals `0.4 / tan(3.0°) ≈ 7.6324` mm within `1e-3` mm; `slope` with a short `2.0` mm X-travel (`atan2(0.4, 2.0) ≈ 11.31° >= 3.0°`) falls back to vertical-only lift. Canonical display spelling `"Slope Lift"` parses identically to `"slope"`. `cargo test -p slicer-gcode --test gcode_emit_tdd -- hop_type_selects_shape`
- **AC-7 (`z_offset`).** With `z_offset = 0.5`, every emitted `Move.z` (including layer moves, Z-hops, and `emit_inter_object_block` boundary lift) equals `base_z + 0.5`, while `;Z:` marker comments stay unshifted; with `0.0` (default), Z matches baseline exactly. `cargo test -p slicer-gcode --test gcode_emit_tdd -- z_offset_shifts_targets`
- **AC-8 (`retraction_distances_when_cut` / `_ec` placeholders).** Given `retraction_distances_when_cut = [18.0, 14.0]` and `retraction_distances_when_ec = [10.0, 6.0]` exploded via `VectorScope::Tool`, `machine-gcode-emit.toml` declares both keys with **no `default`**, and `change_filament_gcode` renders singular `[retraction_distance_when_cut]`/`[retraction_distance_when_ec]` (`18`/`10` on tool 0, `14`/`6` on tool 1) and plural `[retraction_distances_when_cut]`/`[retraction_distances_when_ec]` (`18,14` / `10,6`). `cargo test -p machine-gcode-emit --test machine_gcode_emit_tdd -- cut_and_ec_distance_placeholders`
- **AC-9 (Registry / `host-keys.toml` / `vector_scope` invariants).** All twelve keys exist in `HOST_RUNTIME_KEYS` (zero new `ResolvedConfig` typed fields; `CURRENT_REGION_MAP_IR_SCHEMA_VERSION` unchanged), match `docs/config/host-keys.toml`, and explode `arr[0] → Global` only. `cargo test -p slicer-config --test registry_census_tdd` and `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock_tdd`
- **AC-10 (IMEX + by-object preservation).** `apply_imex_to_gcode` on a parallel Copy plan transforms emitted wipe `Move` coordinates onto secondary heads, and `emit_inter_object_block` preserves incoming-tool `z_hop_for_tool` (shifted by `z_offset`). `cargo test -p slicer-gcode --test by_object_emission_tdd` and `cargo test -p slicer-runtime --test e2e -- imex_acceptance_tdd`
- **AC-N1 (Negative: unknown `z_hop_types`).** Setting `z_hop_types = "helicopter"` fails `emit_gcode` with `GCodeEmitError::Emit` naming `z_hop_types` and the four legal values (`auto`, `normal`, `slope`, `spiral`). `cargo test -p slicer-gcode --test gcode_emit_tdd -- hop_type_rejects_unknown`
- **AC-N2 (Negative: out-of-range bounds).** `wipe_distance = -0.5`, `travel_slope = 0.0`, `travel_slope = 95.0`, `retraction_distances_when_cut = 5.0`, `retraction_distances_when_cut = 25.0`, `retraction_distances_when_ec = -1.0`, and `retraction_distances_when_ec = 15.0` each fail `validate_extension` (`crates/slicer-config/src/resolution.rs`) naming the key. `cargo test -p slicer-config --test typed_scope_ingestion_tdd -- retraction_bounds_reject`

## Verification

- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-fmt`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality`
- `cargo xtask gen-config-docs --check`
- `cargo test -p slicer-config --test registry_census_tdd --test typed_scope_ingestion_tdd 2>&1 | tee target/test-output.log && rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock_tdd 2>&1 | tee target/test-output.log && rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-gcode --test gcode_emit_tdd --test by_object_emission_tdd 2>&1 | tee target/test-output.log && rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p machine-gcode-emit --test machine_gcode_emit_tdd 2>&1 | tee target/test-output.log && rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-runtime --test e2e -- imex_acceptance_tdd 2>&1 | tee target/test-output.log && rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo xtask build-guests --check` (judge by exit code: `0` fresh, `1` stale → rebuild, `3` infra error)
- Closure gate (after every narrow command above passes): `cargo xtask test --summary --workspace` plus the Rule 8 live differential against installed `orca-slicer.exe`.

## Docs impact

- `docs/config/host-keys.toml`: add all twelve `[host_runtime]` rows.
- `docs/15_config_keys_reference.md`: regenerate via `cargo xtask gen-config-docs`.
- `docs/DEVIATION_LOG.md`: append one row (re-derived next free `DEV-###`) documenting `spiral` fallback to normal lift (pending helical follow-up ticket) and non-nullable `retraction_distances_when_ec` default `10.0`.

## Open questions

None. Wait on Rule 8 live differential only at `/swarm` closure.

## Implementation closure record (2026-12-28)

Implemented on branch `pkt/23-retraction-wipe-travel-firmware-emitter` off `ae6737e1c` (includes Packet 22 and 25).

### Files changed

- `crates/slicer-ir/src/resolved_config.rs`: appended the twelve `HOST_RUNTIME_KEYS` rows (`retraction_minimum_travel`, `retract_when_changing_layer`, `wipe`, `wipe_distance`, `retract_before_wipe`, `retract_after_wipe`, `use_firmware_retraction`, `z_hop_types`, `travel_slope`, `z_offset`, `retraction_distances_when_cut`, `retraction_distances_when_ec`) with the specified types/defaults/bounds/`wire_type: enum`/`vector_scope`/`TOOL_CAPABLE_SCOPES` or `WHOLE_PRINT_ONLY_SCOPES`; zero new typed `ResolvedConfig` fields and `CURRENT_REGION_MAP_IR_SCHEMA_VERSION` untouched; AC-1 test rosters updated.
- `crates/slicer-gcode/src/emit.rs`: added `ZHopType` + strict `parse_z_hop_type`, `WipeRetractionLengths` + `calculate_wipe_retraction_lengths` (canonical `Wipe::calculateWipeRetractionLengths` arithmetic with percent clamping, `max(wipe_speed, 10.0)`, during cap and excess rolled into before), `build_wipe_retrace` reverse-retrace builder, `attached_travel_xy_length`, per-tool helpers (`tool_extension_percent`, `retraction_minimum_travel_for_tool`, `retract_when_changing_layer_for_tool`, `wipe_for_tool`, `wipe_distance_for_tool`, `retract_before_wipe_for_tool`, `retract_after_wipe_for_tool`, `z_hop_type_for_tool`, `travel_slope_for_tool`, `firmware_retraction_enabled`, `effective_retract_mode`, `z_offset`, `role_based_wipe_speed_enabled`, `effective_wipe_speed_mm_s`), up-front `validate_z_hop_types`, layer-change retract, minimum-travel gate on entity retract/wipe/unretract pairs, wipe moves (`ExtrusionRole::Custom("Wipe")`) with negative during-wipe E deltas, vertical/slope Z-hop shape, `z_offset` on every emitted `Move.z` (including inter-object lift; `;Z:` comments stay unshifted), and `use_firmware_retraction` overriding `RetractMode::Firmware` across all emitted retract/unretract sites.
- `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`: declared `retraction_distances_when_cut` and `retraction_distances_when_ec` (`float`, `vector_scope = "tool"`, `TOOL_CAPABLE_SCOPES` denials, **no `default`**).
- `modules/core-modules/machine-gcode-emit/src/lib.rs`: `build_vector_lookup` publishes plural comma-separated `retraction_distances_when_cut` / `retraction_distances_when_ec` over `0..tool_count()`; `base_lookup` joins them; `site_lookup` publishes singular `retraction_distance_when_cut` / `retraction_distance_when_ec` for the active tool.
- Docs: `docs/config/host-keys.toml` (twelve rows), `docs/15_config_keys_reference.md` (regenerated), `docs/DEVIATION_LOG.md` (`DEV-242`), this closure record. No `ORCA_CONFIG_PADDING` edits.
- Tests: `crates/slicer-config/tests/registry_census_tdd.rs` (`packet23_retraction_wipe_rows_carry_canonical_registry_shape`, count `162 → 174`, ordered roster), `crates/slicer-config/tests/typed_scope_ingestion_tdd.rs` (`retraction_bounds_reject`, `retraction_wipe_tool_vectors_explode_per_scope`), `crates/slicer-config/tests/scope_eligibility_tdd.rs` (roster entries), `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs` (`packet23_retraction_wipe_keys_match_host_runtime_declarations`), `crates/slicer-gcode/tests/gcode_emit_tdd.rs` (`minimum_travel_gates_retract`, `retract_on_layer_change`, `wipe_emits_move`, `wipe_split_before_during_after`, `firmware_mode_selects_g10_g11`, `hop_type_selects_shape`, `hop_type_rejects_unknown`, `z_offset_shifts_targets`), `crates/slicer-gcode/tests/by_object_emission_tdd.rs` (`inter_object_lift_preserves_z_hop_and_applies_z_offset`), `modules/core-modules/machine-gcode-emit/tests/machine_gcode_emit_tdd.rs` (`cut_and_ec_distance_placeholders`), `crates/slicer-runtime/tests/e2e/imex_acceptance_tdd.rs` (`imex_acceptance_tdd_transforms_wipe_moves_onto_secondary_heads`).

### Implementation notes

- `retract_before_wipe` / `retract_after_wipe` percent helpers read `ConfigValue::Percent`, `Float`, and `Int` through the per-tool → global → default lookup (`100` / `0` defaults); `retract_after_wipe` is clamped to `1 - retract_before_wipe`.
- Wipe retrace path is per-layer (cleared on every layer boundary and after a wipe consumes it) and uses the entity's emitted kept polyline, so a layer with no prior extrusion emits no wipe move.
- `role_based_wipe_speed` hook defaults to `true` (canonical default) and reads the extension when authored; effective wipe speed uses the active role's base speed or `FeedrateConfig::wipe_speed`, floored at 10 mm/s. Packet 31 can replace the hook with its full key declaration without changing the sweep math.
- During-wipe retraction is carried by negative relative-E deltas on the wipe `Move`s (absolute `Move.e` values account for the serializer accumulator); with firmware retraction the wipe delta is absorbed into `state.e_position` because firmware `G10`/`G11` do not move the inline E accumulator.
- `use_firmware_retraction` is applied through `effective_retract_mode` at every `GCodeCommand::Retract` / `Unretract` push (entity pair, layer-change, both prime-tower toolchange sites, inter-object block) and preserves the incoming `TravelRetract.mode` when false.
- Slope Z-hop uses the first attached travel destination's XY delta and `dz.atan2(d_xy) < travel_slope.to_radians()`; steep/short/zero-XY travels and the parsed-but-deferred `spiral` style fall back to a normal vertical lift. `auto` follows the slope gate when `d_xy > 0` (otherwise vertical).
- `z_offset` adds to every emitted `Move.z` including entity extrusion Moves, Z-hop up/down, and `emit_inter_object_block`'s boundary lift; `;Z:` / `;HEIGHT:` comments stay in unshifted layer coordinates.
- `minimum_travel_gates_retract` compares attached `travel_moves` XY length against `retraction_minimum_travel` (default 2.0); absent `travel_moves` never suppresses explicit retracts, and threshold `0.0` disables the gate.

### Verification results (closing tree)

- `cargo xtask build-guests --sync-locks` — exit 0 (`synced 59 lockfile(s), skipped 27 root-workspace member(s)`).
- `cargo xtask build-guests` — exit 0 (rebuilt `machine_gcode_emit_guest` after the machine-gcode-emit manifest/lib declaration change).
- `cargo xtask build-guests --check` — exit 0 (`EXIT_FRESH`).
- `cargo xtask gen-config-docs` / `--check` — exit 0 (`666 module keys, 192 host keys, 33 Orca deviation(s)`).
- `cargo build --workspace` — exit 0.
- `cargo check --workspace --all-targets` — exit 0.
- `cargo check --target wasm32-unknown-unknown -p pnp-wasm` — exit 0.
- `cargo clippy --workspace --all-targets -- -D warnings` — exit 0.
- `cargo xtask check-literals` — exit 0 (`0 violation(s) in 0 file(s) (watchlist: 250 types)`).
- `cargo xtask check-test-quality` — exit 0 (`0 finding(s) in 0 file(s) [enforce mode]`).
- `cargo xtask check-fmt` — exit 0 (`92 package(s) clean`).
- `cargo test -p slicer-config --test registry_census_tdd --test typed_scope_ingestion_tdd --test scope_eligibility_tdd` — 13 + 10 + 35 passed, 0 failed.
- `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock_tdd` — 12 passed, 0 failed (93 filtered).
- `cargo test -p slicer-gcode --test gcode_emit_tdd --test by_object_emission_tdd` — 73 + 24 passed, 0 failed.
- `cargo test -p machine-gcode-emit --test machine_gcode_emit_tdd` — 45 passed, 0 failed.
- `cargo test -p slicer-runtime --test e2e -- imex_acceptance_tdd` — 6 passed, 0 failed.
- `cargo xtask test --summary --workspace` — **FAIL (pre-existing, out of packet scope):** `modules/core-modules/part-cooling/tests/slicer_module_binding_tdd.rs::binding_surface_matches_finalization_stage` fails with `stage_export` `slicer:finalization-layer-finalization/layer-finalization@1.5.0#run` vs expected `1.4.0#run` (the canonical WIT dependency already carries `@1.5.0` at `ae6737e1c`; this packet touches neither WIT nor `part-cooling`). `VERDICT: FAIL` (`target/closure-test-summary.log` / `target/test-output.log`); all packet narrow tests above are green.

### Rule 8 live differential against installed OrcaSlicer

- **Installed binary:** `C:\Program Files\OrcaSlicer\orca-slicer.exe`; generated headers identify `OrcaSlicer 2.5.1` on 2026-12-28.
- **Oracle checkout:** `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`; re-verified `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`) defaults/bounds/enum labels for all twelve keys, `Extruder::retract_before_wipe` / `retract_after_wipe` / `use_firmware_retraction` (`Extruder.cpp`), `Wipe::calculateWipeRetractionLengths` / `GCode::needs_retraction` / `GCode::change_layer` / `GCode::to_lift_type` / `GCode::update_placeholder_parser_with_variant_params` / `GCode::set_extruder` (`GCode.cpp`), and `GCodeWriter::travel_to_xyz` / `_retract` / `unretract` / `lazy_lift` / `eager_lift` (`GCodeWriter.cpp`).
- **Models/presets/driver:** synthetic `target/rule8/cube_20x20x4.stl` (single-tool 20-layer cube), `target/rule8/pkt25/two_cubes.3mf` (single-tool 50-layer two-object plate for Z-hop/Z-offset), and `target/scratch/orca-diff-66/models/two_tool.3mf` (two-tool plate for cut/EC placeholders); presets from `target/orca-vendor/BBL` (`Bambu Lab A1 0.4 nozzle`, `0.20mm Standard @BBL A1`, `Bambu PLA Basic @BBL A1`). Scratch driver `target/scratch/orca-diff-23/run_diff23.py`, per-case commands `*_cmd.txt`, G-code and `results.json` under `target/scratch/orca-diff-23/out/` (gitignored under `target/`).
- **CLI command shape (Orca):** `orca-slicer.exe --slice 0 --load-settings "<A1 machine>;<A1 process>" --load-filaments "<PLA;PLA for two-tool>" --arrange 0 --skirt-loops=0 --brim-width=0 --use-relative-e-distances=1 --machine-start-gcode=START --machine-end-gcode=END --time-lapse-gcode=;noop --change-filament-gcode=<template> --enable-prime-tower=0 --auxiliary-fan=0` plus baseline overrides (`retract_when_changing_layer=0`, `wipe=0`, `wipe_distance=1`, `retract_before_wipe=100%`, `retract_after_wipe=0%`, `retraction_minimum_travel=2`, `use_firmware_retraction=0`, `z_hop_types="Normal Lift"`, `travel_slope=3`, `z_offset=0`, `retraction_distances_when_cut=18`, `retraction_distances_when_ec=10`, `outer_wall_speed=60`) and per-case overrides. Port: `target/debug/pnp_cli.exe slice --model <model> --config <case>/port.json --output <case>/port.gcode --module-dir modules/core-modules --no-default-module-paths --no-progress-events`.

| Case | Overrides (both sides) | OrcaSlicer 2.5.1 measured | Port measured | Verdict |
|---|---|---|---|---|
| S0 base single-tool | none beyond baseline | 20 layers; 41 retract / 40 unretract (`E-.8 F1800`); Z 0.2..4.4; 40 vertical lifts; `; Z_HEIGHT` 0.2..4.0 | 20 layers; 19 retract / 19 unretract (`E-0.80000 F1800`); Z 0.2..4.0; 0 hops; `;Z:` 0.2..4.0 | Retract length/speed identical; Orca emits extra per-layer retract/lift pairs from path/object transitions (see observations) |
| S1 `retraction_minimum_travel=2` | `--retraction-minimum-travel=2` / `2.0` | 41 retract / 40 unretract | 19 retract / 19 unretract | Same baseline; port gate on IR fixture AC-1 |
| S2 `retraction_minimum_travel=0` | `--retraction-minimum-travel=0` / `0.0` | 129 retract / 128 unretract (+88 short-travel retracts) | 19 retract / 19 unretract | Orca adds short-travel retracts in `needs_retraction`; port path-optimizer-default only emits the 19 long-travel pairs, emitter gate verified by AC-1 (Rule 9 candidate) |
| S3 `retract_when_changing_layer=1` | `--retract-when-changing-layer=1` / `true` | 41 retract / 40 unretract (no delta from S0; Orca baseline already carries layer-start retract pair) | 38 retract / 19 unretract (19 layer-change retracts added before each new layer's first move; baseline 19) | Port AC-2 layer-change retract verified; observed Orca preset baseline masks the toggle delta (see observations) |
| S4 `wipe=1`, `wipe_distance=2` | `--wipe=1 --wipe-distance=2` | 40 wipe blocks, wipe XY total 69.96 mm (avg 1.75), wipe E 0 | 19 wipe blocks, wipe XY total 38.01 mm (avg 2.00, clipped at 2.0), wipe E 0 | Wipe retrace geometry/`wipe_distance` clip matches per block; block count follows retract pair count (40 vs 19) |
| S5 `wipe=1`, `wipe_distance=10`, `retract_before_wipe=50%`, `retract_after_wipe=25%` | `--wipe=1 --wipe-distance=10 --retract-before-wipe=50% --retract-after-wipe=25%` | 40 wipe blocks, wipe E total 7.068; regular wipe block pre `0.4` / during `0.2` / post `0.2`; short-path blocks roll excess into pre (`0.57916`, during `~0.0208`, post `0.2`) | 19 wipe blocks, wipe E total 3.800 (=19 × 0.2); pre `0.4` / during `0.2` / post `0.2` | Canonical split matches exactly; Orca extra short-path blocks follow same excess-roll-in formula (port AC-4 + short-path cap test) |
| S6 clamp `retract_before_wipe=80%`, `retract_after_wipe=50%` | `--retract-before-wipe=80% --retract-after-wipe=50%` with wipe=1, distance=10 | retract values `0.64` and `0.16`; wipe E total 0 | retract values `0.64` and `0.16`; wipe E total 0 | Match — `after` clamped to `1 - 0.8 = 0.2` (`0.16` of `0.8`), no during-wipe E |
| S7 `use_firmware_retraction=1` | `--use-firmware-retraction=1` | 0 inline retract lines; 41 `G10` / 40 `G11` | 0 inline retract lines; 19 `G10` / 19 `G11` | All retract/unretract commands are firmware mode in both; count delta same S0 path pair delta |
| S8 `z_hop_types="Normal Lift"` | `--z-hop-types="Normal Lift"` with `travel_slope=3` on two-cubes | 50 layers; Z 0.2..10.4; 0 diagonal lifts, 196 vertical lifts | 50 layers; Z 0.2..10.4; 0 diagonal lifts, 50 vertical lifts | Vertical-only lift shape matches; hop count differs by path-optimizer hop frequency |
| S9 `z_hop_types="Slope Lift"`, `travel_slope=3` | `--z-hop-types="Slope Lift" --travel-slope=3` | 145 diagonal lifts (aspect dXY/dZ 19.082), 1 vertical fallback | 45 diagonal lifts (aspect dXY/dZ 19.083), 5 vertical fallbacks | Slope aspect matches `1/tan(3°) = 19.081`; steep/short travels fall back vertical on both |
| S10 `z_offset=0.5` | `--z-offset=0.5` on two-cubes | Move Z 0.7..10.9; `; Z_HEIGHT` comments 0.2..10.0 unshifted | Move Z 0.7..10.9; `;Z:` comments 0.2..10.0 unshifted | Match — additive shift on emitted Z, comments unshifted |
| T1 cut/EC placeholders (two-tool) | `retraction_distances_when_cut=15`, `filament_retraction_distances_when_cut=15`, `retraction_distances_when_ec=8`; `change_filament_gcode` template `CHANGE CUT=[retraction_distance_when_cut]/[retraction_distances_when_cut] EC=[retraction_distance_when_ec]/[retraction_distances_when_ec]` | `CHANGE CUT=15/15 EC=8/8` on both tools (bare plural resolves active slot `15` / `8`; `18` filament override required `--filament-retraction-distances-when-cut=15` to override A1 default `18`) | `CHANGE CUT=15/15,15 EC=8/8,8` (singular active tool `15`/`8`; plural comma-separated per-tool vectors per AC-8) | Singular values match (`15`/`8`); port plural comma-list follows AC-8 contract while installed Orca bare plural resolves active slot (same contract split as packet 22) |

### Live observations beyond the recorded rows

- **Path-optimizer retraction/hop frequency:** Orca emits an extra retract/unretract pair per layer around its object-start/outer-wall travel plus short-travel retracts when `retraction_minimum_travel=0`; the port's `path-optimization-default` emits one retract pair per layer (and only where its travel policy decides). The emitter gates and shapes match at equal IR inputs (AC-1..AC-6), but live total counts stay 41/40 vs 19/19 (or 129/128 vs 19/19 at threshold 0). This is a `path-optimization-default` placement-parity gap, returned as a Rule 9 candidate.
- **`retract_when_changing_layer` live baseline:** installed Orca's A1 preset/object-start path emits a layer-start retract pair even with `retract_when_changing_layer=0` in the config block (41 retract lines both at 0 and 1), so the toggle delta is masked in the live cube; the port adds exactly 19 layer-change `Retract` commands when enabled (19 → 38) and none when false/absent.
- **Wipe speed/feedrate:** port defaults `outer_wall_speed=60` in the differential config to match the Orca override; role-based wipe speed and `max(..., 10.0)` floor are shared. Wipe block count follows the retract count difference; per-block geometry matches the `wipe_distance` clip.
- **Bare plural cut/EC placeholders:** installed Orca `PlaceholderParser.cpp` resolves `[retraction_distances_when_cut]` / `[retraction_distances_when_ec]` as the active slot scalar (`15`/`8`), while the port publishes AC-8's comma-separated vector (`15,15` / `8,8`) and exposes indexed `[retraction_distances_when_cut[i]]`; already recorded as a Rule 9 candidate on packet 22 and retained here.
- **`retraction_distances_when_cut` filament override:** Orca A1's `Bambu PLA Basic` preset carries `filament_retraction_distances_when_cut=18`; overriding only the global key rendered `18` in `set_extruder`, requiring `--filament-retraction-distances-when-cut=15` to observe `15`. Port's tool-vector host key resolves tool values via `ConfigView::for_tool` and renders `15/8` on the active tool.

### Rule 9 deferral candidates (returned unnumbered — orchestrator assigns IDs)

1. Full helical `G2`/`G3` spiral Z-hop generation plus `GCodeWriter::eager_lift` / `travel_to_xyz` `spiral_lift_fits_printable_area` boundary fallback (`z_hop_types = spiral` currently parses and falls back to normal vertical lift).
2. Nullable `coFloats` model for `retraction_distances_when_ec` (`nil` omission / per-filament nullable vector) beyond the non-nullable default `10.0` host row.
3. `path-optimization-default` retract/hop placement parity with Orca's `GCode::needs_retraction` / per-layer travel pattern (short-travel retracts and extra layer/object-start retract-lift pairs) so live counts match beyond emitter-level AC coverage.
4. IMEX gantry-switch retract/unretract synthesis around `slicer_ir::imex::apply_imex_to_gcode`'s inserted `ToolChange` commands (same deferral as packet 22; wipe Moves already transform cleanly).
5. Bare plural placeholder vector semantics (`[retraction_distances_when_cut]` / `_ec`) vs installed Orca active-slot resolution (shared with packet 22's `long_retractions_when_cut` observation).
6. `long_retractions_when_ec` placeholder-only bool key (still ticket 214 queue item, out of packet 23 scope).
