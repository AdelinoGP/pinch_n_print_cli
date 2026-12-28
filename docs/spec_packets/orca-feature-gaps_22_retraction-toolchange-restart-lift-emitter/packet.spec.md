---
packet: orca-feature-gaps_22_retraction-toolchange-restart-lift-emitter
status: implemented
---

# Retraction toolchange length, restart-extra, deretraction speed, Z-lift gating, and cut placeholder

## Goal

Make eight P36 retraction keys drive live emission behaviour in `DefaultGCodeEmitter` (`crates/slicer-gcode/src/emit.rs`) and `machine-gcode-emit` (`modules/core-modules/machine-gcode-emit/`), declared on `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`) with ADR-0075 `vector_scope` array explosion and zero new `ResolvedConfig` typed fields: `retract_length_toolchange`, `retract_restart_extra`, `retract_restart_extra_toolchange`, `deretraction_speed`, `retract_lift_above`, `retract_lift_below`, `retract_lift_enforce`, and `long_retractions_when_cut`.

## Why

The legacy draft packet (`276-retraction-toolchange-restart-lift-emitter`, P36) had drifted against current architecture on six fronts (triage row 22 in `docs/specs/orca-feature-gap/issues/158-asset-packet-drift-triage.md` and ticket `214`):

1. **Scalar-global `ResolvedConfig` fields (S8, S11).** It proposed adding eight typed `ResolvedConfig` fields, breaking the frozen postcard `RegionMapIR` layout and ignoring [ADR-0075](../../adr/0075-two-tier-extruder-and-tool-config-model.md) (`orca-feature-gaps_54_two-tier-extruder-and-tool-config-model`, now implemented on `master`). All eight keys belong in `HOST_RUNTIME_KEYS` with `vector_scope` explosion into `ResolvedConfig.extensions` on `extruder_configs` / `tool_configs`.
2. **Module `default` on host keys (S9).** Declaring `default = false` for `long_retractions_when_cut` in `machine-gcode-emit.toml` raises `RegistryWarning::ModuleDefaultForHostKey`.
3. **Wrong placeholder name (Rule 8).** The legacy draft tested `[long_retractions_when_cut]` (plural) for a single active filament's boolean. Canonical `GCode::update_placeholder_parser_with_variant_params` / `GCode::set_extruder` / `WipeTowerIntegration::append_tcr` (`src/libslic3r/GCode.cpp`) publish **singular** `[long_retraction_when_cut]` for the active filament and **plural** `[long_retractions_when_cut]` for the full array.
4. **False-green verification commands (S6).** `| grep -E '^test result'` passes on 0-test filters and matches `FAILED` lines.
5. **No Rule 8 canonical arithmetic / differential plan (S2).** Notably, canonical `Extruder::deretract_speed` (`src/libslic3r/Extruder.cpp`) uses half-up `int(floor(v + 0.5))` rounding, and `GCodeWriter::lazy_lift` / `eager_lift` (`src/libslic3r/GCodeWriter.cpp`) use **inclusive** bounds (`z >= above && (z <= below || below == 0)`).
6. **Missing IMEX multi-gantry and packet 58/59 by-object coordination.** `DefaultGCodeEmitter::emit_inter_object_block` and `slicer_ir::imex::apply_imex_to_gcode` (`crates/slicer-ir/src/imex.rs`) now coexist with the per-layer emit loop.

All eight keys currently have zero live behaviour in `crates/` or `modules/`. None appear in `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`).

## Scope

- In:
  - Eight `HOST_RUNTIME_KEYS` declarations in `crates/slicer-ir/src/resolved_config.rs` (zero new typed `ResolvedConfig` fields; zero `RegionMapIR` bump), stored in `ResolvedConfig.extensions` and resolved through `resolve_scope_stack` (`crates/slicer-config/src/resolution.rs`):
    - `retract_length_toolchange` (`float`, default `"10.0"`, `VectorScope::Extruder`, `TOOL_CAPABLE_SCOPES`)
    - `retract_restart_extra` (`float`, default `"0.0"`, `VectorScope::Extruder`, `TOOL_CAPABLE_SCOPES`)
    - `retract_restart_extra_toolchange` (`float`, default `"0.0"`, `VectorScope::Extruder`, `TOOL_CAPABLE_SCOPES`)
    - `deretraction_speed` (`float`, default `"0.0"`, `VectorScope::Extruder`, `TOOL_CAPABLE_SCOPES`)
    - `retract_lift_above` (`float`, default `"0.0"`, `min = 0.0`, `VectorScope::Extruder`, `TOOL_CAPABLE_SCOPES`)
    - `retract_lift_below` (`float`, default `"0.0"`, `min = 0.0`, `VectorScope::Extruder`, `TOOL_CAPABLE_SCOPES`)
    - `retract_lift_enforce` (`string`, enum wire values `all_surfaces` / `top_only` / `bottom_only` / `top_and_bottom`, default `"all_surfaces"`, `VectorScope::Extruder`, `TOOL_CAPABLE_SCOPES`)
    - `long_retractions_when_cut` (`bool`, default `"false"`, `VectorScope::Tool`, `TOOL_CAPABLE_SCOPES`)
  - Helper accessors on `DefaultGCodeEmitter` (`crates/slicer-gcode/src/emit.rs`) generalizing the live `tool_extension_f32` / `retract_length_for_tool` / `z_hop_for_tool` pattern (also adding `tool_extension_bool` and `tool_extension_str` with `tool_configs[tool].extensions` → `resolved_config.extensions` → canonical default fallback).
  - Wiring inside `DefaultGCodeEmitter::emit_instance` (`crates/slicer-gcode/src/emit.rs`):
    - Layer-boundary and intra-layer toolchange pre-`T<n>` retract length selection (`retract_length_toolchange_for_tool`, gated on `enable_prime_tower` just as today).
    - Normal unretract restart extra (`retract_restart_extra_for_tool`) and post-toolchange unretract restart extra (`retract_restart_extra_toolchange_for_tool`) tracked per tool/boundary.
    - `deretraction_speed` override on `GCodeCommand::Unretract` in `RetractMode::Gcode` using canonical `floor(v + 0.5)` half-up rounding (`<= 0` falls back to `retraction_speed_for_tool` / incoming retract speed; multiplied by `60.0` for mm/min `F`).
    - Z-lift gating helper `should_lift(layer_z, is_bottom_layer, last_non_gap_role, tool)` implementing canonical inclusive bounds (`layer_z >= above && (layer_z <= below || below == 0.0)`) and `retract_lift_enforce` (`all_surfaces`, `bottom_only`, `top_only`, `top_and_bottom`).
    - Strict parse of `retract_lift_enforce` (fatal `GCodeEmitError::Emit` naming the key and four legal values on unknown strings; also accepts canonical display spellings normalized via `enum` mapping if authored from Orca 3MF).
  - `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`: declare `long_retractions_when_cut` with **no `default`** (avoiding `RegistryWarning::ModuleDefaultForHostKey`), and publish **both** `[long_retraction_when_cut]` (singular, active tool's `1`/`0`) and `[long_retractions_when_cut]` (plural, comma-separated per-tool list from `ConfigView::for_tool`) in `modules/core-modules/machine-gcode-emit/src/lib.rs` (note: canonical `GCode::do_export` also ORs `long_retractions_when_cut && retraction_distances_when_cut > 0` into `GCodeProcessorResult::long_retraction_when_cut`; see Out of Scope for viewer-result parity).
  - Docs & census updates: `docs/config/host-keys.toml`, `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs`, `crates/slicer-config/tests/registry_census_tdd.rs`, `docs/15_config_keys_reference.md` (via `cargo xtask gen-config-docs`), and a fresh `docs/DEVIATION_LOG.md` row (ID re-derived at implementation time) recording the `retract_lift_enforce` surface-role approximation if needed and the `G11` no-speed limitation.
  - Guest WASM rebuild for `machine-gcode-emit`.
- Out:
  - `retract_before_wipe` and `retract_after_wipe`: owned by `orca-feature-gaps_23_retraction-wipe-travel-firmware-emitter`.
  - `long_retractions_when_ec` (`coBools`, `nullable = true`): **no geometric slicing-pipeline read site** in canonical `src/libslic3r/` (placeholder-only in `GCode::update_placeholder_parser_with_variant_params` / `GCode::set_extruder` / `WipeTowerIntegration::append_tcr`). Returned to queue via Rule 9 follow-up ticket draft (see ticket `214` Answer).
  - Viewer result flag `GCodeProcessorResult::long_retraction_when_cut` (`GCode::do_export`, `src/libslic3r/GCode.cpp`): PnP has no `GCodeProcessor` viewer pipeline (Rule 9 follow-up ticket draft if viewer parity is later added).
  - By-object boundary toolchange retract/unretract pair: ticket `206` (`docs/specs/orca-feature-gap/issues/206-by-object-boundary-toolchange-retract-pair.md`), which should consume `retract_length_toolchange_for_tool` once this packet lands.
  - By-object boundary second lift: ticket `205` (`docs/specs/orca-feature-gap/issues/205-by-object-boundary-second-lift.md`), which should call `should_lift` once this packet lands.
  - Retract/unretract `GCodeCommand` IR feedrate unit migration (mm/min → consistent contract): ticket `191` (`docs/specs/orca-feature-gap/issues/191-fix-retract-unretract-feedrate-units.md`).
  - IMEX gantry-switch retract/unretract synthesis inside `slicer_ir::imex::apply_imex_to_gcode` (`crates/slicer-ir/src/imex.rs`): Rule 9 follow-up ticket draft (see Design notes § IMEX multi-gantry interaction).
  - `ORCA_CONFIG_PADDING` edits (Rule 2): none of the eight keys have a padding row today.
  - Per-filament `retract_length_toolchange` default output change audit: intended canonical alignment (`2.0` → `10.0` at toolchange synthesis sites).

## Depends on

- `orca-feature-gaps_54_two-tier-extruder-and-tool-config-model` (status: `implemented` on `master`; delivers `VectorScope`, `ConfigScope::Extruder(u32)`, `TOOL_CAPABLE_SCOPES`, `ConfigView::{for_tool, for_extruder}`, and `host_services::{tool_count, extruder_count}`).

## Design notes

### Key schema & ADR-0075 `vector_scope` table

| Key | Canonical type (`PrintConfigDef::init_fff_params`) | `HOST_RUNTIME_KEYS` `field_type` | Default | Bounds | `vector_scope` | `denied_scopes` | Canonical read site (`OrcaSlicerDocumented`) |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `retract_length_toolchange` | `coFloats` | `"float"` | `"10.0"` | none | `VectorScope::Extruder` | `TOOL_CAPABLE_SCOPES` | `Extruder::retract_length_toolchange` (`Extruder.cpp`), `GCodeWriter::retract_for_toolchange` (`GCodeWriter.cpp`) |
| `retract_restart_extra` | `coFloats` | `"float"` | `"0.0"` | none | `VectorScope::Extruder` | `TOOL_CAPABLE_SCOPES` | `Extruder::retract_restart_extra` (`Extruder.cpp`), `GCodeWriter::retract` (`GCodeWriter.cpp`) |
| `retract_restart_extra_toolchange` | `coFloats` | `"float"` | `"0.0"` | none | `VectorScope::Extruder` | `TOOL_CAPABLE_SCOPES` | `Extruder::retract_restart_extra_toolchange` (`Extruder.cpp`), `GCodeWriter::retract_for_toolchange` (`GCodeWriter.cpp`) |
| `deretraction_speed` | `coFloats` | `"float"` | `"0.0"` | none | `VectorScope::Extruder` | `TOOL_CAPABLE_SCOPES` | `Extruder::deretract_speed` (`Extruder.cpp`), `GCodeWriter::unretract` (`GCodeWriter.cpp`) |
| `retract_lift_above` | `coFloats` | `"float"` | `"0.0"` | `min: 0.0` | `VectorScope::Extruder` | `TOOL_CAPABLE_SCOPES` | `GCodeWriter::lazy_lift` / `eager_lift` (`GCodeWriter.cpp`) |
| `retract_lift_below` | `coFloats` | `"float"` | `"0.0"` | `min: 0.0` | `VectorScope::Extruder` | `TOOL_CAPABLE_SCOPES` | `GCodeWriter::lazy_lift` / `eager_lift` (`GCodeWriter.cpp`) |
| `retract_lift_enforce` | `coEnums` | `"string"` (`wire_type: Some("enum")`) | `"all_surfaces"` | 4 values | `VectorScope::Extruder` | `TOOL_CAPABLE_SCOPES` | `GCode::retract` (`GCode.cpp`) |
| `long_retractions_when_cut` | `coBools` | `"bool"` | `"false"` | — | `VectorScope::Tool` | `TOOL_CAPABLE_SCOPES` | `GCode::update_placeholder_parser_with_variant_params` / `GCode::set_extruder` / `WipeTowerIntegration::append_tcr` / `GCode::do_export` (`GCode.cpp`) |

Why `VectorScope::Extruder` + `TOOL_CAPABLE_SCOPES` for the first seven keys? Canonical OrcaSlicer declares them on the printer extruder array with optional filament overrides (`m_config->...get_at(m_config_index)`). Under ADR-0075 precedence (`Global < Object < LayerRange < Modifier < PaintSemantic < Extruder(e) < Tool(f)`), `VectorScope::Extruder` explodes printer-extruder arrays into `Extruder(e)` while `TOOL_CAPABLE_SCOPES` keeps `tool_config:<f>:<key>` statable so per-filament overrides win cleanly. This matches the landed `retract_length`, `enable_pressure_advance`, and `pressure_advance` precedent in `crates/slicer-ir/src/resolved_config.rs::host_key_vector_scope`.

Why `long_retractions_when_cut` gets `VectorScope::Tool`? It is strictly per-filament (`filament_long_retractions_when_cut` in `PrintConfig.cpp`).

### Note on `retract_lift_above` / `retract_lift_below` duplicate registration in canonical

`PrintConfigDef::init_fff_params` (`PrintConfig.cpp`) registers `retract_lift_above` and `retract_lift_below` **twice**: the first block sets `def->min = 0`, and a later block re-adds both without `def->min` (both default `{0.}`). This packet adopts `min: Some(0.0)` matching the first block's explicit physical bound (negative Z-lift bounds are meaningless in this port). Record this detail in the closure notes / Rule 8 check against the installed binary.

### Exact canonical arithmetic

1. **Deretraction speed (`Extruder::deretract_speed`, `Extruder.cpp`):**
   - `rounded_deretract = (deretraction_speed + 0.5).floor() as i32` (half-up rounding per canonical `int(floor(v + 0.5))`; values yielding `<= 0` trigger the fallback).
   - If `rounded_deretract > 0`: emit `F = rounded_deretract as f32 * 60.0`.
   - Else: fall back to the active tool's retract speed (`(retraction_speed + 0.5).floor() as i32 * 60.0`, matching `retract_feedrate` in `crates/slicer-gcode/src/emit.rs` — or incoming `r.speed * 60.0` when `deretraction_speed <= 0.0`).
   - Only applies to `RetractMode::Gcode` (canonical `G11` in `DefaultGCodeSerializer::serialize_commands_chunk`, `crates/slicer-gcode/src/serialize.rs`, carries no `F` word).
2. **Lift bounds (`GCodeWriter::lazy_lift` / `eager_lift`, `GCodeWriter.cpp`):**
   - Inclusive inequalities: `layer_z >= above && (layer_z <= below || below == 0.0)`.
   - Zero sentinel: `below == 0.0` disables the upper bound; `above == 0.0` admits `layer_z >= 0.0`.
3. **Lift surface enforce (`GCode::retract`, `GCode.cpp`):**
   - Canonical checks `last_notgapfill_extrusion_role` (`TopSolidInfill` or `Ironing`) for `top_only` / `top_and_bottom`, and `layer_index == 0` for `bottom_only` / `top_and_bottom`:
     - `all_surfaces`: `true`
     - `bottom_only`: `is_bottom_layer` (`layer.global_layer_index == 0` — or first emitted layer index of the current instance)
     - `top_only`: `last_non_gap_role_is_top_or_ironing` (tracks the last emitted non-`GapFill` entity role in `emit_instance` — **no new IR field needed**, because `emit_instance` already walks `layer.ordered_entities` in emission order!)
     - `top_and_bottom`: `is_bottom_layer || last_non_gap_role_is_top_or_ironing`
   - Tracking `last_non_gap_role` directly in `EmitState` (`crates/slicer-gcode/src/emit.rs`) matches canonical `m_last_notgapfill_extrusion_role` accurately rather than the legacy draft's coarse "topmost layer only" divergence!
   - Unknown `retract_lift_enforce` string fails closed with `GCodeEmitError::Emit` naming `retract_lift_enforce` and the four legal values (`all_surfaces`, `top_only`, `bottom_only`, `top_and_bottom`). Canonical display strings (`"All Surfaces"`, `"Top Only"`, `"Bottom Only"`, `"Top and Bottom"`) are normalized to snake_case during ingestion/parse.
4. **Restart extra (`GCodeWriter::retract` / `retract_for_toolchange`, `GCodeWriter.cpp`):**
   - Normal unretract length = `r.length + retract_restart_extra_for_tool(state.current_tool)`.
   - Post-toolchange unretract length = `r.length + retract_restart_extra_toolchange_for_tool(state.current_tool)` (triggered on the first unretract after a `GCodeCommand::ToolChange`, then cleared back to normal).
   - Note: `retract_before_wipe` scaling of `restart_extra` happens in packet 23's wipe-split helper when wipe is active (`factor * retract_restart_extra` / `factor * retract_restart_extra_toolchange`).
5. **Toolchange retract length (`GCodeWriter::retract_for_toolchange`, `GCodeWriter.cpp`):**
   - Both toolchange synthesis sites in `DefaultGCodeEmitter::emit_instance` (layer-boundary tool reset and intra-layer `layer.tool_changes` arm, gated on `enable_prime_tower`) use `self.retract_length_toolchange_for_tool(outgoing_tool)` (default `10.0`) instead of `self.retract_length_for_tool(outgoing_tool)` (default `2.0`).
   - Existing `retract_length_for_tool` (`crates/slicer-gcode/src/emit.rs`) stays untouched for wipe-tower compatibility tests until callers migrate; the new `retract_length_toolchange_for_tool` follows the exact same `tool_configs.get(&tool)` → `resolved_config.extensions` → default `10.0` lookup chain.
6. **`long_retractions_when_cut` placeholders (`GCode::update_placeholder_parser_with_variant_params` / `GCode::set_extruder` / `WipeTowerIntegration::append_tcr`, `GCode.cpp`):**
   - `machine-gcode-emit.toml` declares `[config.schema.long_retractions_when_cut]` with `type = "bool"`, `group = "Machine G-code"`, and **no `default`** (host key rule).
   - At placeholder lookup time in `modules/core-modules/machine-gcode-emit/src/lib.rs`, publish:
     - `long_retraction_when_cut` (singular): `"1"` if active tool's `ConfigView::for_tool(active_tool)` (or root fallback) is `true`, else `"0"`.
     - `long_retractions_when_cut` (plural): comma-separated `"1"`/`"0"` list over `0..slicer_sdk::host::tool_count()` using `ConfigView::for_tool(t)`.

### Preserving packet 58 by-object semantics

`DefaultGCodeEmitter::emit_inter_object_block` (`crates/slicer-gcode/src/emit.rs`) already implements packet 58's same-tool retract (`retraction_length_for_tool`, `retraction_speed_for_tool * 60.0`) and incoming-tool Z-hop (`max_printed_z + z_hop_for_tool(next_first_tool)`). This packet **does not alter** `emit_inter_object_block`'s structure or tool-ownership rules:
- The layer-boundary and intra-layer toolchange synthesis sites in `emit_instance` stay gated on `enable_prime_tower` (which `run_slice_shared` forces `false` in by-object multi-object prints).
- `should_lift` gates `emit_instance`'s `entity_z_hop` arms without altering `emit_inter_object_block`'s explicit `travel_to_z` lift (the second lift remains ticket `205`; the different-tool boundary retract pair remains ticket `206`).

### IMEX multi-gantry interaction (`a72bf524`)

`slicer_ir::imex::apply_imex_to_gcode` (`crates/slicer-ir/src/imex.rs`) runs **after** `emit_instance` (and before the estimator), cloning each layer's emitted commands onto every secondary head in `ImexPlan::secondary_heads` and inserting `GCodeCommand::ToolChange { after_entity_index: u32::MAX, from, to }` gantry switches using `printer_extruder_id` (1-based physical `T<n>` IDs, distinct from ADR-0075 `filament_map`). Consequence:
- Toolchange retract/unretract lengths, deretraction speeds, and Z-lift gating computed in `emit_instance` carry over verbatim onto every secondary head's transformed copy/mirror pass.
- `apply_imex_to_gcode` does **not** currently synthesize retract/unretract pairs around its inserted gantry-switch `ToolChange` commands; adding per-gantry retract/park semantics requires consulting `ImexConfig::printer_extruder_id` alongside `tool_configs` and is explicitly deferred via a Rule 9 follow-up ticket draft (see ticket `214` Answer).
- `ImexPlan::disabled()` (`is_imex = false`) remains an exact no-op.

### Rule 8 canonical-equivalence plan (closure gate at `/swarm`)

- **Before coding:** re-verify the oracle citations listed under `## OrcaSlicer references` against `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`.
- **Closure differential against installed `orca-slicer.exe` (`C:\Program Files\OrcaSlicer`):** run on synthetic single-tool and two-tool models using presets from `target/orca-vendor` (`prepare_orca_vendor.ps1 -RepoRoot <abs path>`), overriding keys on CLI (`--retract-length-toolchange 15`, `--retract-restart-extra 0.5`, `--retract-restart-extra-toolchange 0.4`, `--deretraction-speed 40`, `--retract-lift-above 10`, `--retract-lift-below 1`, `--retract-lift-enforce "Top Only"`, `--long-retractions-when-cut=1`). Record CLI command, binary version, oracle vs binary check (especially `retract_lift_above` / `retract_lift_below` duplicate defs and `deretraction_speed` `floor(v + 0.5)` half-up rounding at `v = 29.5` → `30` → `F1800`), and per-case port-vs-Orca table in the closure record.
- **No committed goldens:** permanent tests derive expected values analytically from the cited canonical formulas (`docs/22_test_quality.md`).

### Context & ledger hygiene

- Re-derive the next free `DEV-###` row in `docs/DEVIATION_LOG.md` at implementation time (`rg -o '^\| DEV-[0-9]{3}' docs/DEVIATION_LOG.md | sort -u | tail -1`).
- Re-derive `HOST_RUNTIME_KEYS.len()` and indices in `crates/slicer-config/tests/registry_census_tdd.rs` when adding the eight rows.

## OrcaSlicer references

- `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` `PrintConfigDef::init_fff_params`: declares all eight keys, types, defaults, enum labels/keys, and `retract_lift_above`/`below` bounds (note duplicate registration).
- `OrcaSlicerDocumented/src/libslic3r/Extruder.cpp` `Extruder::retract_length_toolchange`, `Extruder::retract_restart_extra`, `Extruder::retract_restart_extra_toolchange`, `Extruder::deretract_speed`: per-index lookup and half-up `int(floor(v + 0.5))` rounding with `speed > 0 ? speed : retract_speed()` fallback.
- `OrcaSlicerDocumented/src/libslic3r/GCodeWriter.cpp` `GCodeWriter::retract`, `GCodeWriter::retract_for_toolchange`, `GCodeWriter::_retract`, `GCodeWriter::unretract`, `GCodeWriter::lazy_lift`, `GCodeWriter::eager_lift`: toolchange length/restart selection, `G10`/`G11` firmware mode, `deretract_speed() * 60.0`, inclusive `z >= above && (z <= below || below == 0)` bounds.
- `OrcaSlicerDocumented/src/libslic3r/GCode.cpp` `GCode::retract`: `retract_lift_enforce` check against `m_layer_index == 0` and `m_last_notgapfill_extrusion_role` (`erTopSolidInfill`, `erIroning`).
- `OrcaSlicerDocumented/src/libslic3r/GCode.cpp` `GCode::update_placeholder_parser_with_variant_params`, `GCode::set_extruder`, `WipeTowerIntegration::append_tcr`, `GCode::do_export`: singular `[long_retraction_when_cut]` vs plural `[long_retractions_when_cut]` placeholder publication and `long_retraction_when_cut` processor result flag.

## Acceptance criteria

- **AC-1 (`retract_length_toolchange`, ADR-0075 `vector_scope`).** Given a two-tool fixture with `retract_length_toolchange = ["15.0", "6.0"]` exploded via `ConfigIngestor::tolerant` (`15.0` → `Global`, `6.0` → `Tool(1)`), and global `retract_length = 2.0`, when `DefaultGCodeEmitter::emit_instance` synthesizes pre-`T<n>` retracts with `enable_prime_tower = true` (both layer-boundary and intra-layer toolchange sites), then outgoing tool `0` emits `GCodeCommand::Retract.length == 15.0` and outgoing tool `1` emits `length == 6.0`; at canonical default (`10.0`), both emit `10.0` (intended delta from legacy `2.0`). `cargo test -p slicer-gcode --test gcode_toolchange_wrapping -- toolchange_retract_uses_toolchange_length`
- **AC-2 (`retract_restart_extra`).** Given a single-tool travel fixture with base retract/unretract length `0.8` and `retract_restart_extra = 0.5`, when `emit_instance` emits a non-toolchange `GCodeCommand::Unretract`, then `length == 1.3` (within `1e-5`); with `retract_restart_extra = 0.0` (default), `length == 0.8`. With `tool_config:1:retract_restart_extra = 0.2`, tool `1` unretracts `1.0` while tool `0` unretracts `1.3`. `cargo test -p slicer-gcode --test gcode_emit_tdd -- restart_extra_adds_to_unretract`
- **AC-3 (`retract_restart_extra_toolchange`).** Given a two-tool fixture with `retract_restart_extra = 0.1`, `retract_restart_extra_toolchange = 0.4`, and base unretract `0.8`, when `emit_instance` emits the first unretract after a `GCodeCommand::ToolChange`, then `length == 1.2`, while the subsequent non-toolchange unretract in the same run emits `0.9` (does not leak toolchange extra onto normal unretracts). `cargo test -p slicer-gcode --test gcode_toolchange_wrapping -- restart_extra_toolchange_only_after_toolchange`
- **AC-4 (`deretraction_speed`, half-up rounding + zero fallback).** Given an unretract in `RetractMode::Gcode` whose incoming `TravelRetract::speed` is `30.0` mm/s (`F1800`): (a) with `deretraction_speed = 40.0`, emitted `Unretract.speed == 2400.0`; (b) with `deretraction_speed = 29.5` (half-up boundary `floor(29.5 + 0.5) = 30`), emitted `Unretract.speed == 1800.0`; (c) with `deretraction_speed = 0.0` (default), emitted `Unretract.speed == 1800.0` (falls back to retract speed). `cargo test -p slicer-gcode --test gcode_emit_tdd -- deretraction_speed_overrides_unretract`
- **AC-5 (`retract_lift_above` and `retract_lift_below`, inclusive boundaries).** Given a fixture with `ZHop`s at `layer_z` values `1.0`, `5.0`, and `10.0`: (a) with `retract_lift_above = 5.0` and `retract_lift_below = 0.0` (unbounded above), `1.0` skips lift while `5.0` (inclusive boundary) and `10.0` lift; (b) with `retract_lift_above = 0.0` and `retract_lift_below = 5.0`, `1.0` and `5.0` (inclusive boundary) lift while `10.0` skips lift; (c) with both `0.0` (default), all three lift. `cargo test -p slicer-gcode --test gcode_emit_tdd -- lift_bounds_inclusive_gate`
- **AC-6 (`retract_lift_enforce`, canonical role tracking).** Given a three-layer fixture where layer 0 is bottom, layer 1 contains an `OuterWall` entity followed by a `ZHop` and a `TopSolidInfill` entity followed by a `GapFill` entity followed by a `ZHop`, and layer 2 contains an `Ironing` entity followed by a `ZHop`: `all_surfaces` lifts all four `ZHop`s; `bottom_only` lifts only layer 0; `top_only` lifts only the post-`TopSolidInfill`/`GapFill` (non-gap role preserved!) and post-`Ironing` `ZHop`s; `top_and_bottom` lifts layer 0 plus both top-surface `ZHop`s (never layer 1's post-`OuterWall` `ZHop`). `cargo test -p slicer-gcode --test gcode_emit_tdd -- lift_enforce_selects_surfaces`
- **AC-7 (`long_retractions_when_cut` host key + singular/plural placeholders).** Given `long_retractions_when_cut = [false, true]` exploded via `VectorScope::Tool`, `machine-gcode-emit.toml` declares the key with **no `default`** (zero `ModuleDefaultForHostKey` warnings for it), and a `change_filament_gcode` template referencing `[long_retraction_when_cut]` and `[long_retractions_when_cut]` renders `0` / `0,1` for tool `0` and `1` / `0,1` for tool `1`. `cargo test -p machine-gcode-emit --test machine_gcode_emit_tdd -- long_retraction_placeholder`
- **AC-8 (Registry / `host-keys.toml` / `vector_scope` invariants).** All eight keys exist in `HOST_RUNTIME_KEYS` (zero new `ResolvedConfig` typed fields; `CURRENT_REGION_MAP_IR_SCHEMA_VERSION` unchanged), match `docs/config/host-keys.toml`, declare the table's exact `vector_scope` and `denied_scopes`, and survive `ConfigIngestor::tolerant` array explosion with `arr[0] → Global` only. `cargo test -p slicer-config --test registry_census_tdd` and `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock_tdd`
- **AC-9 (By-object & IMEX preservation).** Existing `emit_inter_object_block` same-tool retract and incoming-tool `z_hop_for_tool` behaviour is unchanged, and `apply_imex_to_gcode` on a parallel copy plan preserves the toolchange retract/unretract and lift gating emitted for the primary pass. `cargo test -p slicer-gcode --test by_object_emission_tdd` and `cargo test -p slicer-runtime --test e2e -- imex_acceptance_tdd`
- **AC-N1 (Negative: unknown `retract_lift_enforce`).** Setting `retract_lift_enforce = "sometimes"` fails `emit_gcode` with `GCodeEmitError::Emit` naming `retract_lift_enforce` and all four legal values (`all_surfaces`, `top_only`, `bottom_only`, `top_and_bottom`). `cargo test -p slicer-gcode --test gcode_emit_tdd -- lift_enforce_rejects_unknown`
- **AC-N2 (Negative: negative lift bounds).** Authoring `retract_lift_above = -1.0` or `retract_lift_below = -0.5` is rejected by registry validation (`validate_extension`, `crates/slicer-config/src/resolution.rs`) with a bounds error naming the key. `cargo test -p slicer-config --test typed_scope_ingestion_tdd -- lift_bounds_reject_negative`
- **AC-N3 (Negative: `deretraction_speed` on firmware mode + zero/negative fallback).** With `deretraction_speed = -5.0`, `RetractMode::Gcode` falls back to retract speed (never emits negative or zero `F`); in `RetractMode::Firmware`, `DefaultGCodeSerializer` emits bare `G11` without an `F` word. `cargo test -p slicer-gcode --test gcode_emit_tdd -- deretraction_speed_negative_falls_back`

## Verification

Every test command tees combined output to `target/test-output.log` and verifies non-zero test execution (`rg 'test result: ok\. [1-9]'`) so a 0-test filter can never report green (`docs/22_test_quality.md`).

- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-fmt`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality`
- `cargo xtask gen-config-docs --check`
- `cargo test -p slicer-config --test registry_census_tdd --test typed_scope_ingestion_tdd 2>&1 | tee target/test-output.log && rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock_tdd 2>&1 | tee target/test-output.log && rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-gcode --test gcode_emit_tdd --test gcode_toolchange_wrapping --test by_object_emission_tdd 2>&1 | tee target/test-output.log && rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p machine-gcode-emit --test machine_gcode_emit_tdd 2>&1 | tee target/test-output.log && rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-runtime --test e2e -- imex_acceptance_tdd 2>&1 | tee target/test-output.log && rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo xtask build-guests --check` (judge by exit code: `0` fresh, `1` stale → rebuild with `cargo xtask build-guests`, `3` infra error)
- Closure gate (only after every narrow command above is green): `cargo xtask test --summary --workspace` plus the Rule 8 live differential against installed `orca-slicer.exe`.

## Docs impact

- `docs/config/host-keys.toml`: add the eight `[host_runtime]` rows matching `HOST_RUNTIME_KEYS`.
- `docs/15_config_keys_reference.md`: regenerate via `cargo xtask gen-config-docs` (checked with `--check`).
- `docs/DEVIATION_LOG.md`: append one row (re-derive next free `DEV-###`) documenting the `G11` no-speed limitation and the `retract_lift_above`/`below` `min = 0` resolution of canonical's duplicate `PrintConfigDef` entry.

## Open questions

None. Wait on Rule 8 live differential only at `/swarm` closure (not blocking authoring).

## Implementation closure record (2026-12-28)

Implemented on branch `pkt/22-retraction-toolchange-restart-lift-emitter` off `master`.

### Files changed

- `crates/slicer-ir/src/resolved_config.rs`: appended the eight `HOST_RUNTIME_KEYS` rows (`retract_length_toolchange`, `retract_restart_extra`, `retract_restart_extra_toolchange`, `deretraction_speed`, `retract_lift_above`, `retract_lift_below`, `retract_lift_enforce`, `long_retractions_when_cut`) with the specified types/defaults/bounds/`wire_type: enum`/`vector_scope`/`TOOL_CAPABLE_SCOPES`; zero new typed `ResolvedConfig` fields and `CURRENT_REGION_MAP_IR_SCHEMA_VERSION` untouched.
- `crates/slicer-gcode/src/emit.rs`: added `RetractLiftEnforce` + `parse_retract_lift_enforce` (wire and canonical display spellings, unknown fails closed naming the key and four legal values); per-tool helpers beside `tool_extension_f32` (`tool_extension_bool`, `tool_extension_str`, `retract_length_toolchange_for_tool`, `retract_restart_extra_for_tool`, `retract_restart_extra_toolchange_for_tool`, `deretraction_speed_for_tool`, `retract_lift_above_for_tool`, `retract_lift_below_for_tool`, `retract_lift_enforce_for_tool`, `deretraction_feedrate`, `should_lift`); up-front `validate_retract_lift_enforce` in `emit_from_reconciled_layers`; `EmitState::{pending_toolchange_restart, last_non_gap_role}`; both `enable_prime_tower`-gated toolchange synthesis sites now use `retract_length_toolchange_for_tool`; entity `Unretract` applies restart extra (normal vs first-after-toolchange) and `deretraction_speed` half-up rounding with incoming-retract fallback in `RetractMode::Gcode`; `entity_z_hop` up/down gated once per entity by `should_lift`; `emit_inter_object_block` untouched.
- `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`: declared `long_retractions_when_cut` (`bool`, `vector_scope = "tool"`, `display = "Long retraction when cut"`, `group = "Machine G-code"`, `denied_scopes = TOOL_CAPABLE`, **no `default`**).
- `modules/core-modules/machine-gcode-emit/src/lib.rs`: `build_vector_lookup` publishes plural `long_retractions_when_cut` per-tool `1`/`0` vector and `base_lookup` renders it comma-separated; `site_lookup` publishes singular `long_retraction_when_cut` for the active/previous/next tool at each injection site (`FilamentEnd` previous, `FilamentChange`/`FilamentStart` next, other sites live tool).
- Tests: `crates/slicer-config/tests/registry_census_tdd.rs` (`packet22_retraction_rows_carry_canonical_registry_shape`, expected roster/len 153), `crates/slicer-config/tests/typed_scope_ingestion_tdd.rs` (`lift_bounds_reject_negative`, `retraction_and_cut_vector_keys_explode_per_scope`), `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs` (`packet22_retraction_keys_match_host_runtime_declarations`), `crates/slicer-gcode/tests/gcode_toolchange_wrapping.rs` (`toolchange_retract_uses_toolchange_length`, `restart_extra_toolchange_only_after_toolchange`), `crates/slicer-gcode/tests/gcode_emit_tdd.rs` (`restart_extra_adds_to_unretract`, `deretraction_speed_overrides_unretract`, `deretraction_speed_negative_falls_back`, `lift_bounds_inclusive_gate`, `lift_enforce_selects_surfaces`, `lift_enforce_rejects_unknown`), `modules/core-modules/machine-gcode-emit/tests/machine_gcode_emit_tdd.rs` (`long_retraction_placeholder`). Added `slicer-config` dev-dependency to `crates/slicer-gcode/Cargo.toml` for the AC-1 `ConfigIngestor::tolerant` explosion fixture.
- Docs: `docs/config/host-keys.toml` (eight rows), `docs/15_config_keys_reference.md` (regenerated), `docs/DEVIATION_LOG.md` (`DEV-241`), this closure record. No `ORCA_CONFIG_PADDING` edits.

### Implementation notes

- `retract_lift_enforce` tracks canonical `m_last_notgapfill_extrusion_role` exactly in `EmitState::last_non_gap_role` (skipping `GapFill` and `Custom("GapInfill"/"Travel")`), so `top_only`/`top_and_bottom` use the real last non-gap role instead of a layer-coarse approximation. `is_bottom_layer` is `layer.global_layer_index == 0 || summary.emitted_rows == 1` (covers the first emitted row of each by-object instance).
- Both toolchange pre-retracts and the unretract gate use outgoing/incoming tools consistently; `pending_toolchange_restart` is set at both `ToolChange` pushes inside `emit_instance` (not in `emit_inter_object_block`, which keeps packet 58 semantics and remains byte-identical for same-tool/object boundaries).
- Unknown `retract_lift_enforce` is rejected up front even for a Z-hop-free layer (`lift_enforce_rejects_unknown`).
- `deretraction_speed` fallback uses the incoming retract feedrate when the rounded deretraction speed is `<= 0` (preserving the existing `gcode_feedrate_emission_tdd` incoming-speed contract); firmware `G11` carries no `F` word.
- `retract_length_toolchange` default is canonical `10.0` (the legacy typed `ResolvedConfig::retract_length` 2.0 helper is retained for tests/compatibility and not read by either toolchange synthesis site).

### Verification results (closing tree)

- `cargo xtask build-guests --sync-locks` — exit 0 (`synced 51 lockfile(s), skipped 27 root-workspace member(s)`).
- `cargo xtask build-guests` — exit 0 (`built 1 guest(s)`, `machine_gcode_emit_guest` rebuilt after lock sync).
- `cargo xtask build-guests --check` — exit 0 (`EXIT_FRESH`).
- `cargo xtask gen-config-docs` / `--check` — exit 0 (`600 module keys, 171 host keys, 33 Orca deviation(s)`).
- `cargo build --workspace` — exit 0; `cargo check --workspace --all-targets` — exit 0 (first invocation hit a concurrent target-incremental prune by Disk Guard; rerun clean).
- `cargo check --target wasm32-unknown-unknown -p pnp-wasm` — exit 0.
- `cargo clippy --workspace --all-targets -- -D warnings` — exit 0.
- `cargo xtask check-literals` — exit 0 (`0 violation(s) in 0 file(s) (watchlist: 245 types)`).
- `cargo xtask check-test-quality` — exit 0 (`0 finding(s) in 0 file(s) [enforce mode]`).
- `cargo xtask check-fmt` — exit 0 (`84 package(s) clean`).
- `cargo test -p slicer-config --test registry_census_tdd --test typed_scope_ingestion_tdd` — 12 + 33 passed, 0 failed.
- `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock_tdd` — 10 passed, 0 failed.
- `cargo test -p slicer-gcode --test gcode_emit_tdd --test gcode_toolchange_wrapping --test by_object_emission_tdd` — 65 + 6 + 23 passed, 0 failed (also full `cargo test -p slicer-gcode`: all binaries green).
- `cargo test -p machine-gcode-emit --test machine_gcode_emit_tdd` — 44 passed, 0 failed (also full `cargo test -p machine-gcode-emit`: all binaries green).
- `cargo test -p slicer-runtime --test e2e -- imex_acceptance_tdd` — 5 passed, 0 failed.
- `cargo xtask test --summary --workspace` — **FAIL (pre-existing, out of packet scope):** pnp-cli test `cube_4color_typed_ingestion_renders_manifest` fails with `config resolution failed: base key travel_acceleration required by initial_layer_travel_acceleration must be positive and finite, got 0` (the `resources/cube_4color.3mf` project settings author `travel_acceleration: 0`, rejected by packet 35's base-key validation; this branch touches neither acceleration resolution nor that fixture). `VERDICT: FAIL` (run tail captured in `target/closure-test-summary.log`); all packet narrow tests above are green and the final `target/test-output.log` holds the green gcode packet test run.

### Rule 8 live differential against installed OrcaSlicer

- **Installed binary:** `C:\Program Files\OrcaSlicer\orca-slicer.exe`; generated G-code headers identify `OrcaSlicer 2.5.1` (2026-12-28).
- **Oracle checkout:** `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`; re-verified `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`) declarations/defaults/enum labels and duplicate `retract_lift_above`/`below` registration, `Extruder::deretract_speed`/`retract_length_toolchange`/`retract_restart_extra*` (`Extruder.cpp`), `GCodeWriter::retract`/`retract_for_toolchange`/`unretract`/`lazy_lift`/`eager_lift` (`GCodeWriter.cpp`), `GCode::retract`/`update_placeholder_parser_with_variant_params`/`set_extruder` (`GCode.cpp`), and `PlaceholderParser.cpp` vector placeholder expansion.
- **Oracle vs installed binary checks:** (1) `PrintConfig.cpp` registers `retract_lift_above` and `retract_lift_below` twice, first with `min = 0`, later without; both default `{0.}`. The port adopts `min: Some(0.0)`; installed Orca's A1 process preset overrides the live `retract_lift_below` default to `255` in `CONFIG_BLOCK` while `PrintConfigDef` default remains 0 (unbounded for a 250 mm bed). (2) `Extruder::deretract_speed` is `int(floor(v + 0.5))` with `speed > 0 ? speed : retract_speed()`; installed Orca measured `29.5 -> 30 -> F1800` and `40 -> F2400` (matches port). (3) `GCodeWriter::lazy_lift`/`eager_lift` bounds are inclusive `m_pos.z() >= above && (m_pos.z() <= below || below == 0.)`; live layer z=5.0 (layer 25) is included by both bounds in Orca and port. (4) `GCode::retract` surface gate uses `m_layer_index == 0` for bottom and `m_last_notgapfill_extrusion_role` in `{erTopSolidInfill, erIroning}` for top; live `Top Only` lifted only layer 50 (top) in both engines.
- **Models/presets/scratch driver:** copied packet-68 synthetic models into `target/scratch/orca-diff-22/` (single-tool `two_same_tool.3mf` = two 20×20×10 mm boxes both extruder 1; two-tool `two_tool.3mf`); presets from `target/orca-vendor/BBL` (A1 0.4 machine/0.20 Standard process/Bambu PLA Basic, two filaments for two-tool). Driver `target/scratch/orca-diff-22/run_diff22.py`, results `target/scratch/orca-diff-22/results.json`, per-case commands `*_orca_cmd.txt` / `*_port_cmd.txt`, G-code under `orca_out/` and `port_out/`. Scratch files are gitignored under `target/`.
- **CLI command shape (Orca):** `orca-slicer.exe --slice 0 --load-settings "<A1 machine>;<A1 process>" --load-filaments "<Bambu PLA Basic @BBL A1(;...)>" --arrange 0 --skirt-loops=0 --brim-width=0 --wipe=0 --use-relative-e-distances=1 --machine-start-gcode=START --machine-end-gcode=END --time-lapse-gcode=;noop --change-filament-gcode=<CHANGE or placeholder template> --outputdir <dir> --layer-height=0.2 --initial-layer-print-height=0.2 --enable-prime-tower=<0|1> [--prime-tower-width=60 --wipe-tower-x=30 --wipe-tower-y=30 --wipe-tower-wall-type=rectangle --physical-extruder-map=0 --wall-loops=2 --sparse-infill-density=20%] [per-case key overrides] <model>`. Port: `target/debug/pnp_cli.exe slice --model <model> --module-dir modules/core-modules --no-default-module-paths --config <case>/config.json --output <case>/port.gcode --no-progress-events`.

| Case | Overrides (both sides) | OrcaSlicer 2.5.1 measured | Port measured | Verdict |
|---|---|---|---|---|
| S0 default single-tool | layer 0.2, 2 objects same tool | 50 layers, lift layers 1..50 (344 lift moves, Auto Lift slope/multi-hop), retract `(-0.8, F1800)`, unretract `(0.8, F1800)` | 50 layers, lift layers 1..50 (50 lift moves, one normal hop per region travel), retract `(-0.8, F1800)`, unretract `(0.8, F1800)` | Lift-layer set and retract/unretract E/F match; hop count differs by lift type (`Auto Lift` slope vs normal) |
| S1 `deretraction_speed=40` | `--deretraction-speed=40` / `deretraction_speed: 40` | unretract `(0.8, F2400)` | unretract `(0.8, F2400)` | Match |
| S2 `deretraction_speed=29.5` | `--deretraction-speed=29.5` / `29.5` | unretract `(0.8, F1800)` (half-up `floor(29.5+0.5)=30`) | unretract `(0.8, F1800)` | Match |
| S3 `retract_restart_extra=0.5` | `0.5` (+ toolchange extra 0.4) | unretract `(1.3, F1800)` | unretract `(1.3, F1800)` | Match |
| S4 `retract_lift_above=5`, `below=0` | `--retract-lift-above=5 --retract-lift-below=0` | lift layers 25..50 (26 layers; z=5.0 layer 25 inclusive), 178 lift moves | lift layers 25..50 (26 layers), 26 lift moves | Inclusive lower bound + layer set match |
| S5 `above=0`, `below=5` | `--retract-lift-above=0 --retract-lift-below=5` | lift layers 1..25 (25 layers; z=5.0 layer 25 inclusive), 168 lift moves | lift layers 1..25 (25 layers), 25 lift moves | Inclusive upper bound + layer set match |
| S6 `retract_lift_enforce="Top Only"` | `--retract-lift-enforce="Top Only"` / `top_only` | lift layer 50 only (2 lift moves) | lift layer 50 only (1 lift move) | Top-surface role gate matches |
| T0 two-tool default | two filaments, prime tower `enable_prime_tower=1` | toolchange retract `(-2.0, F1800)` (A1 preset `retract_length_toolchange=2`), unretract `(2.0, F1800)`; regular `(-0.8, F1800)/(0.8, F1800)` | toolchange retract `(-10.0, F2400)` (canonical host default 10.0), path-opt unretract `(0.8, F1800)`; regular `(-0.8, F1800)/(0.8, F1800)` | Intended canonical default delta (`2.0` preset -> `10.0`); live Orca preset carries 2.0; post-toolchange unretract pairing differs (see R9 candidates) |
| T1 `retract_length_toolchange=15` | `--retract-length-toolchange=15` / `15.0` | retract `(-15.0, F1800)` present, unretract `(15.0, F1800)` | retract `(-15.0, F2400)` present (port keeps 2400 toolchange retract speed per existing synthesis site), path-opt unretract `(0.8, F1800)` | Toolchange retract length 15 matches on both; speed/unretract-length divergence recorded below |
| T2 `retract_restart_extra=0.1`, `retract_restart_extra_toolchange=0.4` | `15.0`, `0.1`, `0.4` | regular unretract `(0.9, F1800)`, post-toolchange unretract `(15.1, F1800)` (shared-extruder path restores 15.0 + incoming filament's stored normal extra 0.1, not 0.4) | regular unretract `(0.9, F1800)`, post-toolchange unretract `(1.2, F1800)` (0.8 path-opt base + 0.4 toolchange extra per AC-3) | Regular extra matches; packet AC-3 toolchange extra implemented; observed Orca quirk + base-length mismatch recorded below |
| T3 `long_retractions_when_cut=1` placeholder | `--long-retractions-when-cut=1` / `long_retractions_when_cut: true`, template `CHANGE [long_retraction_when_cut] / [long_retractions_when_cut]` | `CONFIG_BLOCK long_retractions_when_cut=1`; 50 `CHANGE 1 / 1` lines (bare vector resolves active slot) | `CONFIG_BLOCK long_retractions_when_cut=1,1`; `CHANGE 1 / 1,1` (singular active + plural comma list per AC-7) | Singular agrees; plural comma-list follows packet AC-7 contract while installed Orca's bare vector resolves the active slot |

### Live observations beyond the recorded rows

- **Toolchange retract speed:** port synthesized pre-`T<n>` retract keeps the existing `speed: 2400.0` literal (`F2400`) while Orca uses `Extruder::retract_speed() * 60` (`F1800` with `retraction_speed=30`). This packet only changed the retract **length** at those sites per scope; recorded as a Rule 9 candidate.
- **Post-toolchange unretract pairing:** the port's post-toolchange unretract consumes the path-optimizer `TravelRetract` base length (`0.8`) plus the restart extra, whereas installed Orca restores the full toolchange retract length (`15.0` with `retract_length_toolchange=15`) plus its stored restart extra. This is the existing path-optimizer/toolchange synthesis split (tickets 205/206 own boundary extensions) and is recorded as a Rule 9 candidate.
- **Shared-extruder restart-extra-toolchange quirk:** installed Orca 2.5.1 on A1 SEMM with `single_extruder_multi_material=true` measured 15.1 (15.0 retract + incoming filament's stored normal `retract_restart_extra=0.1`), not 15.4 (`retract_restart_extra_toolchange=0.4`); port follows the packet AC-3 contract (`0.8 + 0.4 = 1.2`). Reconcile with upstream `Extruder::retract`/`unretract` shared-extruder state if canonical parity on that quirk is desired.
- **Bare plural placeholder:** installed Orca's `PlaceholderParser.cpp` `legacy_variable_expansion` resolves a bare vector `[long_retractions_when_cut]` by `ctx->current_extruder_id` (active slot, measured `1`), while `[long_retractions_when_cut[i]]` is the indexed form; port implements AC-7's comma-separated plural (`1,1` / `0,1`). Rule 9 candidate to reconcile if Orca's bare-vector behavior is the intended contract.
- **Default preset vs canonical PrintConfigDef:** Orca A1 preset has `retract_length_toolchange=2` and `retract_lift_below=255`; port host defaults follow `PrintConfigDef` (`10.0`, `min=0`, `0.0`). Live single-tool overrides and lift sets match; default toolchange length delta is the intended canonical alignment stated in the packet Scope.

### Rule 9 deferral candidates (returned unnumbered — orchestrator assigns IDs)

1. Reconcile post-toolchange unretract base length and toolchange retract/unretract pairing with canonical (port uses path-optimizer base length + restart extra; Orca restores the full toolchange retract amount; also toolchange retract speed `F2400` vs canonical `F1800`), coordinating with tickets 205/206.
2. Resolve the shared-extruder `retract_restart_extra_toolchange` live-binary quirk (Orca 2.5.1 measured incoming filament's stored normal extra; port implements the packet AC-3 formula).
3. Reconcile bare plural `[long_retractions_when_cut]` placeholder contract (installed Orca `PlaceholderParser.cpp` active-slot indexing vs packet AC-7 comma-separated list); keep indexed `[long_retractions_when_cut[i]]` parity.
4. IMEX gantry-switch retract/unretract synthesis around `slicer_ir::imex::apply_imex_to_gcode`'s inserted `ToolChange` commands (out of scope; requires `ImexConfig::printer_extruder_id` + `tool_configs`).
5. Viewer result flag `GCodeProcessorResult::long_retraction_when_cut` (`GCode::do_export` OR of `long_retractions_when_cut && retraction_distances_when_cut > 0`); no PnP GCodeProcessor viewer pipeline yet.
6. Keep `long_retractions_when_ec` (`coBools`, nullable) out of this packet; still a Rule 9 queue item per ticket 214 (no geometric slicing-pipeline read site).
