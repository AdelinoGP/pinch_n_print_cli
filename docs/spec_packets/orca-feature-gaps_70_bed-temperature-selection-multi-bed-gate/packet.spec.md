---
packet: orca-feature-gaps_70_bed-temperature-selection-multi-bed-gate
status: implemented
---

# Bed-temperature selection, plate-temperature vectors, and multi-bed compatibility gate

## Goal

Close **P38 + P78** (re-filed ticket [138](../../specs/orca-feature-gap/issues/138-author-packet-p38-bed-temperature-selection-refiled.md), folding in ticket [45](../../specs/orca-feature-gap/issues/45-author-packet-p38-filament-bed-temperature-emitter.md), ticket [85](../../specs/orca-feature-gap/issues/85-author-packet-p78-filament-bed-temperature-print-orchestration.md), and the 12 Tier D plate-temperature vectors added by ticket [172](../../specs/orca-feature-gap/issues/172-triage-tier-d-per-filament-keys-into-packets.md)). Using the ADR-0075 two-tier seams shipped by implemented packet [`orca-feature-gaps_54_two-tier-extruder-and-tool-config-model`](../orca-feature-gaps_54_two-tier-extruder-and-tool-config-model/packet.spec.md), this packet:

1. Registers all **15 keys** (`curr_bed_type`, `bed_temperature_formula`, `support_multi_bed_types`, and the 6 × 2 plate-temperature vectors) in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`) with canonical defaults, bounds, enum domains, scopes, and `VectorScope` (zero declaration-only keys; zero edits to `ORCA_CONFIG_PADDING`).
2. Adds a single shared plate-to-key mapping helper (`bed_temp_keys_for_plate`) and canonical bed-temperature selector (`resolve_bed_temperature`) in `crates/slicer-ir` so `slicer-runtime`, `slicer-gcode`, and `machine-gcode-emit` share one exact definition of `get_bed_temp_key`, `get_bed_temp_1st_layer_key`, `btfHighestTemp` vs `btfFirstFilament`.
3. Implements the pre-slice filament-vs-plate compatibility gate (`support_multi_bed_types` + `curr_bed_type` + `*_plate_temp == 0` rejection over used tools) inside `run_slice_shared` (`crates/slicer-runtime/src/run.rs`), mirroring `Print::validate` (`OrcaSlicerDocumented/src/libslic3r/Print.cpp`).
4. Emits the canonical first-to-second-layer bed-temperature transition (`M140 S<target> ; set bed temperature` with writer-state equality de-dupe and Klipper initial-0 semantics) inside `DefaultGCodeEmitter::emit_instance` (`crates/slicer-gcode/src/emit.rs`), mirroring `GCode::process_layer` and `GCodeWriter::set_bed_temperature`.
5. Co-declares the 14 read keys (deliberately **without** `default` to avoid `RegistryWarning::ModuleDefaultForHostKey`) in `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml` and wires `modules/core-modules/machine-gcode-emit/src/lib.rs` to compute `bed_temperature_initial_layer_single` (plus `bed_temperature_initial_layer`, `bed_temperature`, and legacy alias `first_layer_bed_temperature`) from the plate-selection domain for `PrintStart`, `ByObjectTransition`, and custom G-code placeholder substitution.

## Why

Before packet 54 landed, OrcaSlicer's per-filament plate-temperature arrays collapsed to element 0 during ingestion (`coerce_scalar_list`) and modules had no `ConfigView::for_tool` or `host_services::tool_count()`. Now that packet 54 is implemented:

- The port has **no** plate-type model, **no** `bed_temperature_formula` selector, **no** `support_multi_bed_types` compatibility check, and **none** of the 12 `*_plate_temp` / `*_plate_temp_initial_layer` vectors anywhere in `crates/`, `modules/`, or `xtask/`.
- The only bed-temperature key on `master` is the PnP-specific scalar `bed_temperature_initial_layer_single` (`modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`, default `60`, classified in `ORCA_CONFIG_REJECTED_KEYS` in `crates/slicer-gcode/src/serialize.rs` because canonical OrcaSlicer defines it only as a derived placeholder in `GCode::_do_export`, not a `PrintConfigDef::init_fff_params` option).
- `DefaultGCodeEmitter::emit_instance` (`crates/slicer-gcode/src/emit.rs`) emits no bed temperature at all, even though `GcodeFlavor::set_bed_temperature` (`crates/slicer-gcode/src/flavor.rs`) already formats `M140`/`M190`.
- `modules/core-modules/machine-gcode-emit/src/lib.rs` carries a temporary single-key stand-in in its `;LAYER_CHANGE` loop (commenting that other-layers equals initial-layer under ticket 138) and reads the static scalar `bed_temperature_initial_layer_single` for `PrintStart` and `ByObjectTransition`.
- Ticket 45 and ticket 85 both hit the ticket-27 owner hazard: the tier table assigned P38 to `crates/slicer-gcode` and P78 to print-orchestration, whereas live bed-temperature consumers span **three** seams in this tree — `slicer-runtime` (pre-slice compatibility validation), `slicer-gcode` (first-to-second-layer `M140` transition), and `machine-gcode-emit` (`PrintStart` / `ByObjectTransition` / placeholder substitution). Registering the 15 keys in `HOST_RUNTIME_KEYS` makes them uniformly available to all three seams, automatically emits comma-separated arrays for `VectorScope::Tool` keys into `CONFIG_BLOCK` via `ConfigSchemaRegistry::config_block_map_with_scopes` (`crates/slicer-config/src/lib.rs`) when `topology.tool_count > 1`, enforces bounds/enum/scope validation, and introduces **zero** new typed `ResolvedConfig` fields, **zero** WIT bumps, and **zero** `RegionMapIR` version bumps.
- Under Authoring Rule 3, every one of the 15 keys has live read sites inside `OrcaSlicerDocumented/src/libslic3r/` (`PrintConfig.cpp`, `PrintConfig.hpp`, `GCode.cpp`, `Print.cpp`, `GCode/GCodeProcessor.cpp`, `ModelArrange.cpp`).

## Scope

- In:
  - `crates/slicer-ir/src/resolved_config.rs`: add all 15 keys to `HOST_RUNTIME_KEYS` (full specification table in Design notes).
  - `crates/slicer-ir/src/bed_temp.rs` (new small pure helper module, re-exported from `crates/slicer-ir/src/lib.rs`): `BedType` enum + `parse_bed_type`, `bed_temp_keys_for_plate` (`get_bed_temp_key` / `get_bed_temp_1st_layer_key`), `bed_type_to_gcode_string`, `BedTempFormula` enum + `parse_bed_temp_formula`, and `select_bed_temperature` (pure integer selector over per-tool values so host emitter, runtime validator, and unit tests share one formula).
  - `docs/config/host-keys.toml` and `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs`: add the 15 `[host_runtime]` rows and lock their type, default, and `vector_scope` against `HOST_RUNTIME_KEYS` (matching the `nozzle_diameter` / `filament_map` precedent).
  - `crates/slicer-runtime/src/run.rs`: add `collect_used_plate_validation_tools` and `validate_bed_plate_compatibility` called inside `run_slice_shared` immediately after `resolved_host_options(&default_resolved_config, topology.tool_count)` (before any pipeline execution).
  - `crates/slicer-gcode/src/emit.rs`:
    - Add `DefaultGCodeEmitter::tool_extension_i64` (shared signature with draft packets 66 and 71: reads `ConfigValue::Int` from `self.tool_configs.get(&tool)` with fallback to `self.resolved_config.extensions`).
    - Extend `EmitState` with `last_bed_temperature: i64` and `finished_instances: u32` (so Klipper initializes `last_bed_temperature` to `0` on the first instance and syncs to `first_layer_bed_temp` on subsequent by-object instances, matching `GCode::_do_export`).
    - In `DefaultGCodeEmitter::emit_instance`, collect `first_layer_used_tools` from `rows.first()` and `other_layer_used_tools` from `rows` (`entity.tool_index`), compute `first_layer_bed_temp` and `other_layer_bed_temp` via `select_bed_temperature`, and inside the per-instance `second_layer_things_done` block (`summary.emitted_rows == 2`, immediately after `;LAYER_CHANGE` / `;Z:` / `;HEIGHT:`), push `GCodeCommand::Raw { text: format!("M140 S{other_layer_bed_temp} ; set bed temperature") }` when `other_layer_bed_temp != state.last_bed_temperature` (matching `GCodeWriter::set_bed_temperature(..., wait = false)`).
  - `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`: co-declare the 14 keys read by this module (`curr_bed_type`, `bed_temperature_formula`, and the 12 `*_plate_temp` / `*_plate_temp_initial_layer` keys) with matching `type`, `values` / `min` / `max`, `vector_scope`, `denied_scopes`, and **no `default`** (following the `gcode_flavor` precedent).
  - `modules/core-modules/machine-gcode-emit/src/lib.rs`:
    - Derive `bed_temp` (initial-layer bed temperature) from `curr_bed_type`, `bed_temperature_formula`, and the active plate's `*_plate_temp_initial_layer` via `ConfigView::for_tool` whenever those keys are present in `config` (always true in every `run_slice` after `seed_registry_defaults`), falling back to `config.require_int("bed_temperature_initial_layer_single")?` only for standalone unit tests using minimal `ConfigView::from_map` fixtures without plate keys.
    - Populate `base_lookup["bed_temperature_initial_layer_single"]` with the derived scalar, plus `base_lookup["bed_temperature_initial_layer"]` / `base_lookup["bed_temperature"]` / legacy alias `base_lookup["first_layer_bed_temperature"]` (vector formatted at index 0 for scalar `[key]` and indexed `[key[i]]` when draft packet 66's vector substitution lands; note: do not duplicate packet 66's `[key[i]]` engine here — see Coordination below).
    - Compute `first_layer_used_tools` from the command stream (tools carrying a `Move` before the second `;LAYER_CHANGE`, tracking `ToolChange.to`, falling back to `0..slicer_sdk::host::tool_count()` when the stream has no `Move` commands) and `first_extruder_id` (first tool executing a `Move`, defaulting to `0`).
    - In `PrintStart`, when `gcode_flavor != "klipper"` and `machine_start_gcode` does not set `M140`/`M190` (`custom_gcode_sets_temperature(&resolved, 140, 190, false)`), emit `format!("M190 S{bed_temp} ; set bed temperature and wait for it to be reached")` **immediately before** rendered `machine_start_gcode` (matching `GCode::_do_export`, which resolves `machine_start_gcode`, calls `_print_first_layer_bed_temperature(..., wait = true)`, calls `_print_first_layer_extruder_temperatures`, and then writes `machine_start_gcode`). When `machine_start_gcode` already contains `M190 S[bed_temperature_initial_layer_single]` (the default template), `custom_gcode_sets_temperature` returns `true`, so only the template's own substituted `M190 S<bed_temp>` line is emitted.
    - In `ByObjectTransition`, recompute `bed_temp` using the active plate formula (matching `GCode::_do_export`'s inter-object `_print_first_layer_bed_temperature(..., wait = false)`).
    - Remove the temporary ticket-138 single-key stand-in comment in the `;LAYER_CHANGE` loop and update `last_bed_temperature` to the resolved `other_layer_bed_temp` on `instance_layer_changes == 2` so subsequent `ByObjectTransition` de-dupes match `DefaultGCodeEmitter`'s layer-2 `M140`!
  - Rebuild `machine-gcode-emit` guest WASM via `cargo xtask build-guests`.
  - Update `crates/slicer-runtime/tests/integration/machine_start_end_gcode_emission_tdd.rs` where assertions pin the legacy `60` °C default (`M190 S60` / `BED=60` / `M190 S65`) on full `run_slice`, and regenerate `docs/15_config_keys_reference.md`.
- Out:
  - **`Print::is_BBL_printer()` vendor-identity predicate** and **`GCode::export_gcode`'s `filament_printable_reuslt` advisory check** (`get_bed_temp_1st_layer_key` over `m_initial_layer_extruders`): PnP has no vendor-identity predicate (`s_IsBBLPrinter` only appears in a `crates/slicer-gcode/src/serialize.rs` comment explaining why `printer_model` is synthesized when absent). The compatibility gate here activates on `support_multi_bed_types == true`. Returned as a Rule 9 deferral ticket draft.
  - **`GCodeProcessor::apply_config` `m_result.bed_type` preview metadata** and **`ModelArrange.cpp::get_instance_arrange_poly` auto-arrange bed-temp grouping**: PnP has no `GCodeProcessor` result struct or multi-plate temperature-grouped arranger. Returned as a Rule 9 deferral ticket draft.
  - **`default_bed_type`**: already ruled out of scope as preset-management machinery (ticket 89 / `map.md` Notes precedent).
  - **Retiring `bed_temperature_initial_layer_single` from `machine-gcode-emit.toml` and `ORCA_CONFIG_REJECTED_KEYS`**: kept declared for backwards compatibility with minimal `ConfigView::from_map` unit tests and existing `CONFIG_BLOCK` assertions until downstream fork/GUI callers migrate to `curr_bed_type` + plate vectors. Returned as a Rule 9 deferral ticket draft.
  - **`GcodeFlavor::set_bed_temperature` (`crates/slicer-gcode/src/flavor.rs`) formatting reconciliation**: currently formats `M140 S{celsius}\n` / `M190 S{celsius}\n` without canonical `; set bed temperature` comment (and pinned as `"M140 S60.5\n"` / `"M190 S60.5\n"` by `crates/slicer-gcode/tests/gcode_flavor_dialect_tdd.rs::bed_temperature_uniform`). Packet 70 emits canonical `M140 S{int} ; set bed temperature` / `M190 S{int} ; set bed temperature and wait for it to be reached` via `GCodeCommand::Raw` (matching `machine-gcode-emit`'s existing `ByObjectTransition` format). Returned alongside packet 66's `set_temperature` formatting deferral.
  - **Vector-indexed `[key[i]]` placeholder substitution engine**: owned by draft packet [`orca-feature-gaps_66_per-filament-nozzle-chamber-temperature`](../orca-feature-gaps_66_per-filament-nozzle-chamber-temperature/packet.spec.md). Packet 70 keeps scalar `[bed_temperature_initial_layer_single]`, `[bed_temperature_initial_layer]`, `[bed_temperature]`, and `[first_layer_bed_temperature]` working standalone; once packet 66 lands, `[bed_temperature_initial_layer[i]]`, `[bed_temperature[i]]`, and `[first_layer_bed_temperature[i]]` automatically resolve through packet 66's `vector_lookup`.
  - **First-layer/other-layer `CONFIG_BLOCK` compatibility tail lines** (`; first_layer_bed_temperature = %d` in `GCode::_do_export`): not a `PrintConfig` key; emitted only as a compatibility tail in Orca.
  - **Zero `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`) edits** (Authoring Rule 2). None of the 15 keys appear in `ORCA_CONFIG_PADDING` or `ORCA_CONFIG_REJECTED_KEYS`.

## Depends on

- [`orca-feature-gaps_54_two-tier-extruder-and-tool-config-model`](../orca-feature-gaps_54_two-tier-extruder-and-tool-config-model/packet.spec.md) (`status: implemented`) — supplies `VectorScope::Tool`, `TOOL_CAPABLE_SCOPES`, `WHOLE_PRINT_ONLY_SCOPES`, `ConfigView::for_tool`, `slicer_sdk::host::tool_count()`, `per_tool_configs_map`, and `ConfigSchemaRegistry::config_block_map_with_scopes`.
- Coordination (non-blocking — neither blocks the other):
  - [`orca-feature-gaps_66_per-filament-nozzle-chamber-temperature`](../orca-feature-gaps_66_per-filament-nozzle-chamber-temperature/packet.spec.md) (`status: draft`) shares `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`, `modules/core-modules/machine-gcode-emit/src/lib.rs`, `crates/slicer-gcode/src/emit.rs`, and `crates/slicer-runtime/tests/integration/machine_start_end_gcode_emission_tdd.rs`. Whichever lands first introduces `DefaultGCodeEmitter::tool_extension_i64` and the per-instance `second_layer_things_done` flag; the second reuses them directly.
  - [`orca-feature-gaps_71_multimaterial-ooze-prevention`](../orca-feature-gaps_71_multimaterial-ooze-prevention/packet.spec.md) (`status: draft`) also shares `crates/slicer-ir/src/resolved_config.rs`, `docs/config/host-keys.toml`, `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs`, and `crates/slicer-gcode/src/emit.rs`.

## Design notes

<!-- snippet: parity-evidence -->
Parity evidence, per key: cite the canonical consumer (file + function) and describe its behaviour. Pin behaviour with invariant or property tests, or with ported `OrcaSlicerDocumented/tests/fff_print/` assertions (porting header per `docs/ORCASLICER_ATTRIBUTION.md`), never golden G-code. A plumbing key needs the canonical default plus a test that the value reaches its consumer. Behaviour that cannot be verified goes to the human first; only with their sign-off file a `docs/DEVIATION_LOG.md` row.

### Key disposition table (Authoring Rules 1, 3, 6)

Zero declaration-only keys. Every key below is registered in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`) and verified live in `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` (`init_fff_params`):

| Key | Canonical type | `field_type` / `wire_type` | Scope | Default | Bounds (`min`, `max`) | `vector_scope` | `denied_scopes` | Canonical read site (`OrcaSlicerDocumented`) | Non-default AC |
|---|---|---|---|---|---|---|---|---|---|
| `curr_bed_type` | `coEnum BedType` | `"string"` / `Some("enum")` | `SCOPE_PRINTER` | `"Cool Plate"` | `values`: 6 plates (below) | `VectorScope::None` | `WHOLE_PRINT_ONLY_SCOPES` | `GCode.cpp::GCode::get_highest_bed_temperature`, `GCode::_print_first_layer_bed_temperature`, `GCode::process_layer`, `GCode::_do_export`, `GCode::get_bed_temperature`; `Print.cpp::Print::validate`; `GCode/GCodeProcessor.cpp::GCodeProcessor::apply_config`; `ModelArrange.cpp::get_instance_arrange_poly` | AC-1, AC-3, AC-4, AC-5, AC-6, AC-7 |
| `bed_temperature_formula` | `coEnum BedTempFormula` | `"string"` / `Some("enum")` | `SCOPE_PRINTER` | `"by_highest_temp"` | `values`: `["by_first_filament", "by_highest_temp"]` | `VectorScope::None` | `WHOLE_PRINT_ONLY_SCOPES` | `GCode.cpp::GCode::_print_first_layer_bed_temperature`, `GCode::process_layer`, `GCode::_do_export` | AC-1, AC-4, AC-5, AC-6 |
| `support_multi_bed_types` | `coBool` | `"bool"` | `SCOPE_PRINTER` | `"false"` | — | `VectorScope::None` | `WHOLE_PRINT_ONLY_SCOPES` | `Print.cpp::Print::validate` | AC-1, AC-3, AC-N3, AC-N4 |
| `cool_plate_temp` | `coInts` | `"int"` | `SCOPE_FILAMENT` | `"35"` | `[0, 300]` | `VectorScope::Tool` | `TOOL_CAPABLE_SCOPES` | `PrintConfig.hpp::get_bed_temp_key(btPC)` → `GCode::get_bed_temperature`, `GCode::process_layer`, `Print::validate` | AC-2, AC-3, AC-4, AC-5, AC-7 |
| `cool_plate_temp_initial_layer` | `coInts` | `"int"` | `SCOPE_FILAMENT` | `"35"` | `[0, 120]` | `VectorScope::Tool` | `TOOL_CAPABLE_SCOPES` | `PrintConfig.hpp::get_bed_temp_1st_layer_key(btPC)` → `GCode::get_bed_temperature`, `GCode::_print_first_layer_bed_temperature`, `GCode::_do_export` | AC-2, AC-4, AC-5, AC-6, AC-7 |
| `eng_plate_temp` | `coInts` | `"int"` | `SCOPE_FILAMENT` | `"45"` | `[0, 300]` | `VectorScope::Tool` | `TOOL_CAPABLE_SCOPES` | `get_bed_temp_key(btEP)` (same sites) | AC-2, AC-3, AC-5 |
| `eng_plate_temp_initial_layer` | `coInts` | `"int"` | `SCOPE_FILAMENT` | `"45"` | `[0, 300]` | `VectorScope::Tool` | `TOOL_CAPABLE_SCOPES` | `get_bed_temp_1st_layer_key(btEP)` (same sites) | AC-2, AC-5 |
| `hot_plate_temp` | `coInts` | `"int"` | `SCOPE_FILAMENT` | `"45"` | `[0, 300]` | `VectorScope::Tool` | `TOOL_CAPABLE_SCOPES` | `get_bed_temp_key(btPEI)` (same sites) | AC-2, AC-3, AC-4, AC-5 |
| `hot_plate_temp_initial_layer` | `coInts` | `"int"` | `SCOPE_FILAMENT` | `"45"` | `[0, 300]` *(see note)* | `VectorScope::Tool` | `TOOL_CAPABLE_SCOPES` | `get_bed_temp_1st_layer_key(btPEI)` (same sites) | AC-2, AC-4, AC-5, AC-6 |
| `textured_plate_temp` | `coInts` | `"int"` | `SCOPE_FILAMENT` | `"45"` | `[0, 300]` | `VectorScope::Tool` | `TOOL_CAPABLE_SCOPES` | `get_bed_temp_key(btPTE)` (same sites) | AC-2, AC-3, AC-5 |
| `textured_plate_temp_initial_layer` | `coInts` | `"int"` | `SCOPE_FILAMENT` | `"45"` | `[0, 300]` | `VectorScope::Tool` | `TOOL_CAPABLE_SCOPES` | `get_bed_temp_1st_layer_key(btPTE)` (same sites) | AC-2, AC-5 |
| `textured_cool_plate_temp` | `coInts` | `"int"` | `SCOPE_FILAMENT` | `"40"` | `[0, 300]` | `VectorScope::Tool` | `TOOL_CAPABLE_SCOPES` | `get_bed_temp_key(btPCT)` (same sites) | AC-2, AC-3, AC-5 |
| `textured_cool_plate_temp_initial_layer` | `coInts` | `"int"` | `SCOPE_FILAMENT` | `"40"` | `[0, 120]` | `VectorScope::Tool` | `TOOL_CAPABLE_SCOPES` | `get_bed_temp_1st_layer_key(btPCT)` (same sites) | AC-2, AC-5 |
| `supertack_plate_temp` | `coInts` | `"int"` | `SCOPE_FILAMENT` | `"35"` | `[0, 120]` | `VectorScope::Tool` | `TOOL_CAPABLE_SCOPES` | `get_bed_temp_key(btSuperTack)` (same sites) | AC-2, AC-3, AC-5 |
| `supertack_plate_temp_initial_layer` | `coInts` | `"int"` | `SCOPE_FILAMENT` | `"35"` | `[0, 120]` | `VectorScope::Tool` | `TOOL_CAPABLE_SCOPES` | `get_bed_temp_1st_layer_key(btSuperTack)` (same sites) | AC-2, AC-5 |

**Notes verified directly against `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp`:**

1. **`curr_bed_type` enum domain:** Uses `def->enum_values` verbatim (the 6 plates handled by `get_bed_temp_key` / `get_bed_temp_1st_layer_key` in `PrintConfig.hpp`):
   `["Cool Plate", "Engineering Plate", "High Temp Plate", "Textured PEI Plate", "Textured Cool Plate", "Supertack Plate"]`.
   `s_keys_map_BedType` also contains `"Default Plate" -> btDefault`, which `def->enum_values` intentionally omits and for which `get_bed_temp_key` / `get_bed_temp_1st_layer_key` return `""`. Restricting the enum domain to the 6 selectable plates guarantees every admitted value maps to a real vector pair. (`ConfigIngestor` passes `"string" | "enum"` strings with spaces through unmodified; `ConfigBoundsIndex::check` in `crates/slicer-scheduler/src/config_resolution.rs` validates membership via `values.contains(value)`.)
2. **`hot_plate_temp_initial_layer` lower bound:** Canonical `PrintConfig.cpp` omits `def->min = 0` on `hot_plate_temp_initial_layer` while setting `def->min = 0` on all 5 sibling `*_initial_layer` definitions and `def->max = 300`. The tooltip states `"A value of 0 means the filament does not support printing on the High Temp Plate."` The port explicitly sets `min: Some(0.0), max: Some(300.0)` because negative bed temperatures are nonsensical; verify at Rule 8 differential time whether `orca-slicer.exe` rejects negative values or passes them through.
3. **`machine-gcode-emit.toml` co-declaration:** Co-declares 14 of the 15 keys (all except `support_multi_bed_types`, which `machine-gcode-emit` never reads) with identical `type`, `values` / `min` / `max`, `vector_scope`, `denied_scopes`, and **omitted `default`** (matching the `gcode_flavor` precedent in `machine-gcode-emit.toml`). `reconcile_vector_scope` (`crates/slicer-config/src/lib.rs`) reconciles host + module cleanly with zero `RegistryWarning::ModuleDefaultForHostKey`.
4. **Canonical `CONFIG_BLOCK` note:** None of the 15 keys appear in `ORCA_CONFIG_PADDING` or `ORCA_CONFIG_REJECTED_KEYS` (`crates/slicer-gcode/src/serialize.rs`). Because `field_type` is `"int"` with `vector_scope = VectorScope::Tool` for the 12 plate vectors, `ConfigSchemaRegistry::config_block_map_with_scopes` emits scalar values on single-tool runs and comma-separated lists on multi-tool runs.

### Owner & seam rationale (Authoring Rule 4)

- **Shared pure model in `crates/slicer-ir/src/bed_temp.rs`:** `slicer-ir` is already a dependency of `slicer-config`, `slicer-runtime`, `slicer-gcode`, and `machine-gcode-emit` (via `slicer-sdk`). Placing `BedType`, `BedTempFormula`, `bed_temp_keys_for_plate`, `bed_type_to_gcode_string`, and `select_bed_temperature` there gives all three consumers one exact mapping table with zero duplication.
- **Pre-slice compatibility gate → `crates/slicer-runtime/src/run.rs::run_slice_shared`:** runs immediately after `let (relative, support_tools) = resolved_host_options(&default_resolved_config, topology.tool_count);` — matching the exact precedent of `validate_printable_height` and `validate_sequential_print_clearance` (`crates/slicer-runtime/src/run.rs`).
  - Uses `collect_used_plate_validation_tools(&mesh_ir.objects, &support_tools, default_resolved_config.support_enabled)`:
    - For each object: `model_tool_reference(&object.config.data).unwrap_or(0)`, plus `model_tool_reference(&modifier.config_delta.fields)` for each modifier, plus `painted_tool_indices(object)`.
    - For `support_tools.feature_filaments`: every `Some(t)` across `sparse`, `internal_solid`, `top_surface`, `bottom_surface`, `inner_wall`, `outer_wall`.
    - When `default_resolved_config.support_enabled`: `support_tools.support_tool` and `support_tools.interface_tool`.
    - Matches `Print::validate`'s `this->extruders()` semantics: an **unused** filament slot with `*_plate_temp = 0` never rejects the print.
  - Only runs when `default_resolved_config.extensions.get("support_multi_bed_types") == Some(&ConfigValue::Bool(true))`.
  - Looks up `bed_temp_key` (`other_layers` key, matching `Print::validate`'s `get_bed_temp_key(m_config.curr_bed_type)` — **not** `get_bed_temp_1st_layer_key`!) on `per_tool_configs_map.get(&tool).unwrap_or(&default_resolved_config)`.
  - If `temp == 0`, returns `Err(SliceRunError::config_resolution(format!("Plate does not support filament {} on {} ({} = 0)", tool + 1, bed_type.as_config_str(), bed_temp_key)))`.
  - Note: canonical `Print::validate` contains a benign redundant nested `for (unsigned int extruder_id : extruders)` loop; this port iterates the sorted deduplicated `BTreeSet<u32>` once for deterministic error reporting.
- **First-to-second-layer transition → `DefaultGCodeEmitter::emit_instance` (`crates/slicer-gcode/src/emit.rs`):** `machine-gcode-emit` runs at `PostPass::GCodePostProcess` *after* `DefaultGCodeEmitter` produces `GCodeIR`, so `DefaultGCodeEmitter` owns the per-instance `second_layer_things_done` block (matching draft packets 66 and 71).
  - `tool_extension_i64(&self, tool: u32, key: &str) -> Option<i64>` reads `self.tool_configs.get(&tool)` then `self.resolved_config.extensions` (accepting `ConfigValue::Int`).
  - `resolve_bed_temperature(&self, first_layer: bool, used_tools: &BTreeSet<u32>, first_extruder_id: u32) -> Option<i64>`:
    - Returns `None` immediately if `curr_bed_type` is absent from `self.resolved_config.extensions` (keeps bare unit tests using `DefaultGCodeEmitter::new(...)` completely unchanged).
    - Reads `bed_temperature_formula` (default `BedTempFormula::HighestTemp`).
    - Under `HighestTemp`: `used_tools.iter().filter_map(|&t| self.tool_extension_i64(t, key)).max().or(Some(0))` (matching `GCode::get_highest_bed_temperature`, which initializes `int bed_temp = 0;`).
    - Under `FirstFilament`: `self.tool_extension_i64(first_extruder_id, key)` (matching `GCode::get_bed_temperature(first_extruder_id, ...)`).
  - `EmitState` tracks `last_bed_temperature: i64` and `finished_instances: u32`:
    - At the start of each `emit_instance` call:
      - `first_layer_used_tools` = distinct `entity.tool_index` across `rows.first()`'s `ordered_entities` (defaulting to `{state.current_tool}` if empty).
      - `first_extruder_id` = `rows.first().and_then(|r| r.ordered_entities.first()).map_or(state.current_tool, |e| e.tool_index)`.
      - `first_layer_bed_temp = self.resolve_bed_temperature(true, &first_layer_used_tools, first_extruder_id)`.
      - If `state.finished_instances == 0`: `state.last_bed_temperature = if matches!(self.flavor, GcodeFlavor::Klipper) { 0 } else { first_layer_bed_temp.unwrap_or(0) }`.
      - If `state.finished_instances > 0`: `state.last_bed_temperature = first_layer_bed_temp.unwrap_or(state.last_bed_temperature)` (because `machine-gcode-emit`'s `ByObjectTransition` runs `_print_first_layer_bed_temperature(..., wait = false)` before `;OBJECT:<name>` and syncs writer state even under Klipper).
      - Wait: what about **non-first-layer** `used_tools` in `GCode::get_highest_bed_temperature(false, print)`? Collect `other_layer_used_tools: BTreeSet<u32>` across **all** `rows`' `ordered_entities` (`entity.tool_index`) — matching `print.get_slice_used_filaments(false)`.
    - Inside `if summary.emitted_rows == 2 && !second_layer_things_done` (immediately after pushing `;LAYER_CHANGE` / `;Z:` / `;HEIGHT:`):
      - If `let Some(bed_temp) = self.resolve_bed_temperature(false, &other_layer_used_tools, first_extruder_id)`:
        - If `bed_temp != state.last_bed_temperature`:
          - Push `GCodeCommand::Raw { text: format!("M140 S{bed_temp} ; set bed temperature") }`.
          - Set `state.last_bed_temperature = bed_temp`.
      - Set `second_layer_things_done = true`.
    - Increment `state.finished_instances += 1` when returning from `emit_instance` (non-empty instance).
  - Note on `GCode::_print_first_layer_bed_temperature` under non-Klipper default (`Cool Plate`: `35` °C initial, `35` °C other): `state.last_bed_temperature` initializes to `35`, layer-2 `other_layer_bed_temp` is `35`, so `35 != 35` is `false` and **no spurious `M140` is emitted on layer 2**. Under Klipper (`state.last_bed_temperature` starts at `0`), `35 != 0` is `true`, so `M140 S35 ; set bed temperature` **is** emitted on layer 2 (matching canonical `GCode::_do_export` skipping start-time `_print_first_layer_bed_temperature` for `gcfKlipper`!).
- **`PrintStart`, `ByObjectTransition`, and placeholders → `modules/core-modules/machine-gcode-emit`:**
  - Exact `bed_temperature_initial_layer_single` resolution rule (zero hidden precedence on real slices):
    - If `config.get("curr_bed_type")` is `Some(ConfigValue::String(plate_name))` and the active plate's `*_plate_temp_initial_layer` exists in `config`: compute `bed_temp = select_bed_temperature(...)` unconditionally (always active in every `run_slice` after `seed_registry_defaults`). Also compute `other_layer_bed_temp` from `*_plate_temp` over `other_layer_used_tools`.
    - Otherwise (standalone unit tests building minimal `ConfigView::from_map` with only `bed_temperature_initial_layer_single` and no plate keys): fall back to `config.require_int("bed_temperature_initial_layer_single")?` for both `bed_temp` and `other_layer_bed_temp`.
  - Populate `base_lookup`:
    - `"bed_temperature_initial_layer_single"` → `bed_temp.to_string()`.
    - `"bed_temperature_initial_layer"` → initial-layer plate temp of tool 0 (if plate keys present).
    - `"bed_temperature"` → other-layer plate temp of tool 0 (if plate keys present).
    - `"first_layer_bed_temperature"` → legacy alias for `"bed_temperature_initial_layer"` (matching `GCode::_do_export`).
  - `PrintStart`: canonical `GCode::_do_export` resolves `machine_start_gcode`, then when `gcode_flavor != "klipper"`, calls `_print_first_layer_bed_temperature(..., wait = true)`. When `!custom_gcode_sets_temperature(&resolved_start, 140, 190, false)`, emit `format!("M190 S{bed_temp} ; set bed temperature and wait for it to be reached")` **before** `resolved_start` (matching canonical output order where `_print_first_layer_bed_temperature` writes ahead of `machine_start_gcode`). When the default template is used (contains `M190 S[bed_temperature_initial_layer_single]`), `custom_gcode_sets_temperature` returns `true`, so no duplicate `M190` is emitted.
  - `ByObjectTransition`: continues using `bed_temp` with `last_bed_temperature` de-dupe and `custom_gcode_sets_temperature(&resolved, 140, 190, false)` (now driven by the plate-selected temperature!).
  - `;LAYER_CHANGE` loop: when `object_markers > 0 && instance_layer_changes == 2`, update `last_bed_temperature = other_layer_bed_temp` (replacing the temporary single-key stand-in that set `last_bed_temperature = bed_temp`).
  - Tool-set extraction for `machine-gcode-emit`:
    - Track `current_tool = 0u32`, `object_layers = 0u32` (reset on `;OBJECT:`), `first_layer_used_tools`, `other_layer_used_tools`, and `first_extruder_id` (first `Move`'s `current_tool`) by scanning `commands` once before `PrintStart`.
    - When `commands` contains no `Move` commands (e.g., empty unit-test fixture), fall back to `0..slicer_sdk::host::tool_count()` and `first_extruder_id = 0`.
    - When `object_layers <= 1` (first layer), a `Move` inserts `current_tool` into `first_layer_used_tools`; every `Move` inserts `current_tool` into `other_layer_used_tools`.
    - Note for `ByObjectTransition`: in canonical `GCode::_do_export`, `print.get_slice_used_filaments(true)` is computed once print-wide; using `first_layer_used_tools` across the stream matches canonical `GCode::_print_first_layer_bed_temperature` cleanly.

### Exact canonical arithmetic / semantics (Authoring Rule 8)

- `get_bed_temp_key(bed_type)` / `get_bed_temp_1st_layer_key(bed_type)` (`PrintConfig.hpp`):
  - `Cool Plate` (`btPC`) → `cool_plate_temp` / `cool_plate_temp_initial_layer`
  - `Engineering Plate` (`btEP`) → `eng_plate_temp` / `eng_plate_temp_initial_layer`
  - `High Temp Plate` (`btPEI`) → `hot_plate_temp` / `hot_plate_temp_initial_layer`
  - `Textured PEI Plate` (`btPTE`) → `textured_plate_temp` / `textured_plate_temp_initial_layer`
  - `Textured Cool Plate` (`btPCT`) → `textured_cool_plate_temp` / `textured_cool_plate_temp_initial_layer`
  - `Supertack Plate` (`btSuperTack`) → `supertack_plate_temp` / `supertack_plate_temp_initial_layer`
- `bed_type_to_gcode_string(bed_type)` (`PrintConfig.hpp`):
  - `btSuperTack → "supertack_plate"`, `btPC → "cool_plate"`, `btPCT → "textured_cool_plate"`, `btEP → "eng_plate"`, `btPEI → "hot_plate"`, `btPTE → "textured_plate"`, else `"unknown"`.
- `GCode::get_highest_bed_temperature(is_first_layer, print)` (`GCode.cpp`): integer `max` starting at `0` over `print.get_slice_used_filaments(is_first_layer)`.
- `GCode::_print_first_layer_bed_temperature` (`GCode.cpp`): `btfHighestTemp` calls `get_highest_bed_temperature(true, print)`; `btfFirstFilament` calls `get_bed_temperature(first_printing_extruder_id, true, curr_bed_type)`. `custom_gcode_sets_temperature(gcode, 140, 190, false)` suppresses emitting the line while writer state always updates (`m_last_bed_temperature = bed_temp`).
- `GCode::process_layer` (`GCode.cpp`): same formula with `is_first_layer = false` and `wait = false`; `GCodeWriter::set_bed_temperature` (`GCodeWriter.cpp`) emits nothing when `temperature == m_last_bed_temperature` (and `!wait || m_last_bed_temperature_reached`).
- `Print::validate` (`Print.cpp`): when `support_multi_bed_types` (or canonical `is_BBL_printer()`), checks `get_bed_temp_key(curr_bed_type)` (other-layers vector!) at every used extruder; rejects when `curr_bed_temp == 0`.

<!-- snippet: wasm-staleness -->
- Feeds guest WASM: run `cargo xtask build-guests --check` after edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness).

<!-- snippet: orca-delegation -->
## OrcaSlicer references

Read directly from `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` (cited by file + function name, never line numbers):

- `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` `s_keys_map_BedType`, `s_keys_map_BedTempFormula`, `init_fff_params`: declares all 15 keys, enum domains, bounds (`hot_plate_temp_initial_layer` omits `def->min`), and defaults (`btPC`, `btfHighestTemp`, `false`, `{35}`/`{40}`/`{45}`). Also declares `bed_temperature_initial_layer_single` only as a placeholder description (not an `init_fff_params` option).
- `OrcaSlicerDocumented/src/libslic3r/PrintConfig.hpp` `enum BedType`, `bed_type_to_gcode_string`, `get_bed_temp_key`, `get_bed_temp_1st_layer_key`: maps the 6 selectable plates to their `*_plate_temp` / `*_plate_temp_initial_layer` vector keys and G-code string names (`btDefault` returns `""`).
- `OrcaSlicerDocumented/src/libslic3r/GCode.cpp` `GCode::get_bed_temperature`, `GCode::get_highest_bed_temperature`, `GCode::_print_first_layer_bed_temperature`, `GCode::process_layer`, `GCode::_do_export`: first-layer and layer-2 bed-temperature selection, `bed_temperature_initial_layer_single` / `bed_temperature_initial_layer` / `bed_temperature` / `first_layer_bed_temperature` placeholders, Klipper skipping start-time `_print_first_layer_bed_temperature`, by-object `wait = false` transition call, and `filament_printable_reuslt` advisory check (`get_bed_temp_1st_layer_key`).
- `OrcaSlicerDocumented/src/libslic3r/GCodeWriter.cpp` `GCodeWriter::set_bed_temperature`: emits `M140 S<int> ; set bed temperature` / `M190 S<int> ; set bed temperature and wait for it to be reached`, de-duplicating when `temperature == m_last_bed_temperature && (!wait || m_last_bed_temperature_reached)`.
- `OrcaSlicerDocumented/src/libslic3r/Print.cpp` `Print::validate`: `is_BBL_printer() || m_config.support_multi_bed_types.value` gate rejecting any used extruder whose `get_bed_temp_key(m_config.curr_bed_type)` entry is `0` with `STRING_EXCEPT_FILAMENT_NOT_MATCH_BED_TYPE`.
- `OrcaSlicerDocumented/src/libslic3r/GCode/GCodeProcessor.cpp` `GCodeProcessor::apply_config`: stores `m_result.bed_type = (BedType)bed_type->value` (deferred — no `GCodeProcessor` equivalent in-tree).
- `OrcaSlicerDocumented/src/libslic3r/ModelArrange.cpp` `get_instance_arrange_poly`: attaches `bed_temp` / `first_bed_temp` for temperature-grouped plate arrangement (deferred — no multi-plate temperature-grouped arranger in-tree).

## Acceptance criteria

All tests follow `docs/22_test_quality.md`: independent hand-derived expectations, no self-referential oracles, no vacuous loops, no silent skips, and test comments citing the canonical oracle function.

- **AC-1** Registry & doc lock. All 15 keys exist in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`) with exact canonical `field_type`, `wire_type`, `values`, `default`, `min`, `max`, `vector_scope`, and `denied_scopes`; `docs/config/host-keys.toml` matches `HOST_RUNTIME_KEYS` verbatim; and `machine-gcode-emit.toml` co-declares the 14 read keys without `default` producing zero `RegistryWarning::ModuleDefaultForHostKey` warnings. `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock_tdd` and `cargo test -p slicer-config --test registry_assembly_tdd`
- **AC-2** Pure plate-mapping and selector invariants (`crates/slicer-ir/src/bed_temp.rs`). All 6 `BedType` variants map bijectively to their canonical `*_plate_temp` / `*_plate_temp_initial_layer` keys and `bed_type_to_gcode_string` values; `select_bed_temperature` returns the max over `used_tools` for `BedTempFormula::HighestTemp` (0 when empty), returns `first_extruder_id`'s value for `BedTempFormula::FirstFilament`, and ignores unused tool slots. `cargo test -p slicer-ir --lib -- bed_temp`
- **AC-3** Pre-slice `support_multi_bed_types` compatibility gate (`crates/slicer-runtime/src/run.rs`). With `support_multi_bed_types = true`, `curr_bed_type = "Engineering Plate"`, and tool 0's `eng_plate_temp = 0` on a slice using tool 0, `run_slice` fails with `SliceRunErrorKind::ConfigResolution` naming the plate and filament (`eng_plate_temp`). With `support_multi_bed_types = false` (default), the same config succeeds. Also verifies `eng_plate_temp_initial_layer = 0` with `eng_plate_temp = 60` is **allowed** by `Print::validate`'s other-layers check. `cargo test -p slicer-runtime --test integration -- bed_temperature_selection_tdd -- multi_bed_gate_`
- **AC-4** `DefaultGCodeEmitter` first-to-second-layer `M140` transition.
  - Default silence: with `curr_bed_type = "Cool Plate"` (`35` / `35`) on Marlin, zero `M140` commands are emitted on layer 2 (`35 == 35`).
  - Drop/raise transition: with `curr_bed_type = "High Temp Plate"`, `hot_plate_temp_initial_layer = 70`, `hot_plate_temp = 60`, layer 2 emits exactly one `M140 S60 ; set bed temperature` (after `;HEIGHT:`, before layer 2's moves).
  - Formula selection: on a 2-tool print using tools 0 and 1 with `hot_plate_temp_initial_layer = [60, 80]`, `hot_plate_temp = [55, 75]`, first move on tool 0: `by_highest_temp` emits `M140 S75 ; set bed temperature` (initial writer state `80`, `75 != 80`), while `by_first_filament` emits `M140 S55 ; set bed temperature` (initial writer state `60`, `55 != 60`).
  - Klipper initial-0 semantics: with `flavor = GcodeFlavor::Klipper` and `cool_plate_temp_initial_layer = 35`, `cool_plate_temp = 35`, layer 2 **does** emit `M140 S35 ; set bed temperature` because Klipper skips start-time bed sync (`0 != 35`).
  - `cargo test -p slicer-gcode --test gcode_emit_tdd -- second_layer_bed_temperature`
- **AC-5** By-object transition + layer-2 reset parity. In a 2-object sequential slice where `hot_plate_temp_initial_layer = 70` and `hot_plate_temp = 60`, object 1 emits `M140 S60 ; set bed temperature` on layer 2, `ByObjectTransition` emits `M140 S70 ; set bed temperature` before `;OBJECT:<obj2>` (and updates writer state to `70`), and object 2 emits `M140 S60 ; set bed temperature` on its own layer 2. Under Klipper, object 2 also sees writer state `70` from `ByObjectTransition` (not `0`). `cargo test -p slicer-gcode --test by_object_emission_tdd -- second_layer_bed_temperature_resets_per_object` and `cargo test -p machine-gcode-emit --test by_object_transition_tdd`
- **AC-6** `machine-gcode-emit` `PrintStart` synthesis, suppression, and placeholders.
  - With plate keys present and `machine_start_gcode = "G28"` (no `M140`/`M190`), `gcode_flavor = "marlin"`: emits `M190 S80 ; set bed temperature and wait for it to be reached` **before** `G28` under `by_highest_temp` with `hot_plate_temp_initial_layer = [60, 80]` (and `M190 S60` under `by_first_filament`).
  - With `gcode_flavor = "klipper"` and `machine_start_gcode = "G28"`: emits **no** synthesized `M190`.
  - With default `machine_start_gcode` containing `M190 S[bed_temperature_initial_layer_single]`: emits **only** the template's single `M190 S80` (no duplicate synthesized line), and substitutes `[bed_temperature_initial_layer]`, `[bed_temperature]`, and `[first_layer_bed_temperature]`.
  - Standalone fallback: minimal `ConfigView::from_map` containing only `bed_temperature_initial_layer_single = 60` (no plate keys) keeps existing `machine_gcode_emit_tdd` and `by_object_transition_tdd` tests green.
  - `cargo test -p machine-gcode-emit --test bed_temperature_selection_tdd`
- **AC-7** Full `run_slice` + guest WASM + `CONFIG_BLOCK` parity across all 6 plates. On a 2-tool slice through the rebuilt `machine-gcode-emit.wasm` with array inputs `curr_bed_type = "Textured PEI Plate"`, `textured_plate_temp_initial_layer = ["60", "85"]`, `textured_plate_temp = ["55", "80"]`, `bed_temperature_formula = "by_highest_temp"`:
  - `M190 S85` appears in start G-code, `M140 S80 ; set bed temperature` appears on layer 2, and `CONFIG_BLOCK` contains `; curr_bed_type = Textured PEI Plate`, `; bed_temperature_formula = by_highest_temp`, `; textured_plate_temp_initial_layer = 60,85`, and `; textured_plate_temp = 55,80` (via `config_block_map_with_scopes`).
  - Switching `curr_bed_type` to each of the 6 plates routes to that plate's exact default/overridden vector pair.
  - Default single-tool slice emits `M190 S35` (canonical `Cool Plate` default) with zero layer-2 `M140`.
  - `cargo test -p slicer-runtime --test integration -- bed_temperature_selection_tdd machine_start_end_gcode_emission_tdd`
- **AC-N1** Invalid enum domains & out-of-bounds rejections. `curr_bed_type = "Default Plate"` (omitted from `def->enum_values`), `curr_bed_type = "Glass Plate"`, `bed_temperature_formula = "average"`, `cool_plate_temp_initial_layer = 121`, `supertack_plate_temp = 121`, `hot_plate_temp_initial_layer = -1`, `cool_plate_temp = 301`, and `tool_config:0:curr_bed_type = "Cool Plate"` (denied scope) fail config validation with typed errors naming the key. `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd::p38_p78_bed_temp_bounds`
- **AC-N2** Bare emitter silence when plate keys are absent. Calling `DefaultGCodeEmitter::new("test".into()).emit_gcode(...)` on a multi-layer slice with no `curr_bed_type` in `resolved_config.extensions` emits zero `M140` commands. `cargo test -p slicer-gcode --test gcode_emit_tdd -- bed_temperature_absent_stays_silent`
- **AC-N3** Unused-tool zero-temp does **not** falsely reject. With `support_multi_bed_types = true`, `curr_bed_type = "Engineering Plate"`, `eng_plate_temp = ["60", "0"]`, and an object using only tool 0 (tool 1 configured only via `tool_config:1:eng_plate_temp = 0` or array element 1, never referenced by any object/modifier/paint/support), `run_slice` **succeeds**. `cargo test -p slicer-runtime --test integration -- bed_temperature_selection_tdd -- multi_bed_gate_ignores_unused_tool`
- **AC-N4** Painted / modifier / support tool zero-temp **does** reject. With `support_multi_bed_types = true`, `curr_bed_type = "Engineering Plate"`, `eng_plate_temp = ["60", "0"]`, and tool 1 referenced via paint chain, modifier `extruder`, or `support_enabled = true` + `support_filament = 2`, `run_slice` fails with `SliceRunErrorKind::ConfigResolution`. `cargo test -p slicer-runtime --test integration -- bed_temperature_selection_tdd -- multi_bed_gate_checks_used_tools`

## Verification

Capture every `cargo test` run with `2>&1 | tee target/test-output.log` (AGENTS.md §Test Discipline).

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-fmt`
- `cargo xtask check-test-quality --report`
- `cargo xtask gen-config-docs --check`
- `cargo xtask build-guests --check` (rebuild with `cargo xtask build-guests` after editing `slicer-ir` / `machine-gcode-emit`, then confirm exit `0`)
- `cargo test -p slicer-ir --lib -- bed_temp 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-config --test registry_assembly_tdd --test scope_resolution_tdd --test typed_scope_ingestion_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-gcode --test gcode_emit_tdd --test by_object_emission_tdd --test gcode_flavor_dialect_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p machine-gcode-emit 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test integration -- bed_temperature_selection_tdd machine_start_end_gcode_emission_tdd gcode_header_thumbnail_config_blocks_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test e2e -- by_object_emission_e2e_tdd 2>&1 | tee target/test-output.log`
- **Rule 8 live differential** against installed `C:\Program Files\OrcaSlicer\orca-slicer.exe` (presets from `target/orca-vendor`), executed at `/swarm` closure per `implementation-plan.md` Step 6.

## Docs impact

- `docs/config/host-keys.toml`: add the 15 `[host_runtime]` rows for P38 + P78 + 12 plate vectors. Check: `rg -q 'curr_bed_type' docs/config/host-keys.toml && rg -q 'support_multi_bed_types' docs/config/host-keys.toml && rg -q 'textured_cool_plate_temp_initial_layer' docs/config/host-keys.toml`
- `docs/15_config_keys_reference.md`: regenerate via `cargo xtask gen-config-docs`. Check: `cargo xtask gen-config-docs --check && rg -q 'bed_temperature_formula' docs/15_config_keys_reference.md`
- `docs/specs/orca-feature-gap/map.md` (orchestrator commit, outside concurrent authoring): record ticket `138` resolved and link this packet directory.

## Deviations

- **Per-layer `first_extruder_id` for `by_first_filament` (Rule 8 differential catch).** Install
  OrcaSlicer 2.5.1 emitted `M140 S75 ; set bed temperature` on layer 2 of the two-tool
  differential (initial `[60, 80]`, other `[55, 75]`, tools 0 and 1 both used) because canonical
  `GCode::process_layer` reads `first_extruder_id = layer_tools.extruders.front()` for the layer
  being processed — in that model the first object on layer 2 is the tool-1 cube. The first cut
  followed the plan's fixed `rows.first()` value and emitted `M140 S55`; `DefaultGCodeEmitter`'s
  layer-2 transition now resolves `layer_first_extruder_id` from the second layer row's first
  entity, matching both `GCode::process_layer` and the installed binary. `by_highest_temp` is
  unaffected (max over all used tools). Pinned by
  `second_layer_bed_temperature_first_filament_reads_layer_two_first_tool`
  (`crates/slicer-gcode/tests/gcode_emit_tdd.rs`).
- **Negative `hot_plate_temp_initial_layer` (`Design note 2` verification).** Installed
  OrcaSlicer 2.5.1 accepts `--hot-plate-temp-initial-layer -1` (the config block prints `-1` and
  the resolved start temperature becomes `M190 S0`), matching canonical `PrintConfig.cpp`
  omitting `def->min` on this key. The port keeps the explicit `min: Some(0.0), max: Some(300.0)`
  from the key disposition table and rejects `-1` with `ConfigResolutionError::OutOfRange`
  (ticket 113 bounds-enforcement rule; negative bed temperatures are nonsensical). No ticket is
  filed: the packet's Design note 2 called for this differential check specifically.
- **Vendor-identity gate arm (`is_BBL_printer()`) deferred.** On the installed binary with the
  Bambu Lab X1 Carbon 0.4 nozzle profile, `Print::validate`'s `is_BBL_printer()` arm rejects a
  used `eng_plate_temp = 0` even with `support_multi_bed_types = false` (live case
  `orca_gate_off_pass` returned `Plate 1: Engineering Plate does not support filament 1`). The
  port's gate activates only on `support_multi_bed_types == true`, so the same config succeeds
  with the gate off (`multi_bed_gate_rejects_zero_other_layer_temp_for_used_tool`). With
  `support_multi_bed_types = 1` both reject/accept identically (used-tool reject names the
  filament, unused-tool pass, initial-zero pass). Rule 9 draft below tracks the vendor predicate.
- **Rule 9 deferral drafts (unnumbered; orchestrator to file against its ledger):**
  1. `is_BBL_printer()` vendor-identity predicate for the multi-bed compatibility gate: the port
     has no vendor-identity concept (only a comment in `crates/slicer-gcode/src/serialize.rs`
     explaining `printer_model` synthesis), so its `Print::validate` gate intentionally rests on
     `support_multi_bed_types` alone. Also covers `GCode::export_gcode`'s
     `filament_printable_reuslt` advisory check over `m_initial_layer_extruders`, deferred in
     Scope.
  2. `GCodeProcessor::apply_config` `m_result.bed_type` preview metadata and
     `ModelArrange.cpp::get_instance_arrange_poly` auto-arrange bed-temperature grouping: no
     `GCodeProcessor`/multi-plate arranger equivalent in-tree (Scope deferral).
  3. Retiring `bed_temperature_initial_layer_single` from `machine-gcode-emit.toml` and
     `ORCA_CONFIG_REJECTED_KEYS` (`crates/slicer-gcode/src/serialize.rs`) once standalone
     `ConfigView::from_map` unit fixtures and downstream fork/GUI callers migrate to
     `curr_bed_type` + plate vectors (Scope deferral).
  4. `GcodeFlavor::set_bed_temperature` formatting reconciliation in
     `crates/slicer-gcode/src/flavor.rs`: still formats `M140 S{celsius}` / `M190 S{celsius}`
     without canonical `; set bed temperature` comments (pinned by
     `gcode_flavor_dialect_tdd::bed_temperature_uniform`), while packet 70 emits canonical
     `GCodeCommand::Raw` lines; pairs with draft packet 66's `set_temperature` formatting
     deferral (Scope deferral).
- **Standalone fallback synthesis scope.** `machine-gcode-emit`'s synthesized PrintStart `M190`
  runs only when plate keys are present (always true in real `run_slice` after
  `seed_registry_defaults`); minimal `ConfigView::from_map` fixtures with only
  `bed_temperature_initial_layer_single` keep the pre-plate no-synthesis behaviour so the existing
  `machine_gcode_emit_tdd` / `by_object_transition_tdd` standalone suite stays green (AC-6
  standalone fallback).

## Closure record — Rule 8 live differential

- **Port:** `pnp_cli 0.1.0` (`target/debug/pnp_cli.exe`), modules from `modules/core-modules`,
  `--no-default-module-paths --no-progress-events`, config JSON snake_case keys.
- **Oracle:** `C:\Program Files\OrcaSlicer\orca-slicer.exe`, artifact header
  `; generated by OrcaSlicer 2.5.1`; presets from `target/orca-vendor` (installed `BBL.opc` stamp
  `2.8.0.16` == vendor `BBL.json` version `02.08.00.16`), machine
  `Bambu Lab X1 Carbon 0.4 nozzle.json`, process `0.20mm Standard @BBL X1C.json`, filament
  `Bambu PLA Basic @BBL X1C.json`; CLI overrides use dash keys (`--curr-bed-type`,
  `--hot-plate-temp-initial-layer`, booleans `--support-multi-bed-types=1`).
- **Models:** single-tool `resources/20mm_cube.obj`; synthetic two-tool
  `2tool_cube.3mf` (two cube objects, `Metadata/model_settings.config` extruders `1` and `2`,
  unpainted; temp dir `C:\Users\agpen\AppData\Local\Temp\opencode\orca-70\2tool_cube.3mf`).
  Orca overrides verified: `--curr-bed-type` routes `curr_bed_type`; plate temps are filament
  vectors and accept comma-separated values for the two-tool model.

| Case | OrcaSlicer 2.5.1 | Port `pnp_cli` | Verdict |
|---|---|---|---|
| Default Cool Plate, single tool | `M190 S35 ;wait for bed temp`, `M140 S35 ;set bed temp` from X1C template; **no layer-2 `M140`** (35 == 35) | `M190 S35`; **no layer-2 `M140`** | Match on bed selection / silent transition (start template text is profile-specific: pnp default template emits M190 only) |
| Cool Plate, initial 61 / other 51 | `M190 S61`, layer-2 `M140 S51 ; set bed temperature` | `M190 S61`, `M140 S51 ; set bed temperature` | Match |
| Engineering Plate, initial 62 / other 52 | `M190 S62`, layer-2 `M140 S52 ; set bed temperature` | `M190 S62`, `M140 S52 ; set bed temperature` | Match |
| High Temp Plate, initial 63 / other 53 | `M190 S63`, layer-2 `M140 S53 ; set bed temperature` | `M190 S63`, `M140 S53 ; set bed temperature` | Match |
| Textured PEI Plate, initial 64 / other 54 | `M190 S64`, layer-2 `M140 S54 ; set bed temperature` | `M190 S64`, `M140 S54 ; set bed temperature` | Match |
| Textured Cool Plate, initial 65 / other 55 | `M190 S65`, layer-2 `M140 S55 ; set bed temperature` | `M190 S65`, `M140 S55 ; set bed temperature` | Match |
| Supertack Plate, initial 66 / other 56 | `M190 S66`, layer-2 `M140 S56 ; set bed temperature` | `M190 S66`, `M140 S56 ; set bed temperature` | Match |
| Two tools, `hot_plate_temp_initial_layer = [60,80]`, `hot_plate_temp = [55,75]`, `by_highest_temp` | `M190 S80`, layer-2 `M140 S75 ; set bed temperature` | `M190 S80`, layer-2 `M140 S75 ; set bed temperature` | Match |
| Two tools, same vectors, `by_first_filament` | `M190 S60`, layer-2 `M140 S75 ; set bed temperature` (layer-2 first tool = tool 1) | `M190 S60`, layer-2 `M140 S75 ; set bed temperature` (after per-layer fix above) | Match |
| Klipper, Cool Plate 35 / 35 | `M190 S35` (template), layer-2 `M140 S35 ; set bed temperature` (writer state starts 0) | `M190 S35`, layer-2 `M140 S35 ; set bed temperature` | Match |
| `support_multi_bed_types = 1`, X1C profile, single tool, `eng_plate_temp = 0` | Rejected: `Plate 1: Engineering Plate does not support filament 1` | Rejected (`ConfigResolution`): `Plate does not support filament 1 on Engineering Plate (eng_plate_temp = 0)` | Match (both reject used filament 1) |
| `support_multi_bed_types = 1`, two tools, `eng_plate_temp = [60,0]` | Rejected: `Plate 1: Engineering Plate does not support filament 2` | Rejected: `Plate does not support filament 2 on Engineering Plate (eng_plate_temp = 0)` | Match (used tool 1 rejects) |
| `support_multi_bed_types = 1`, single tool, two filaments loaded, `eng_plate_temp = [60,0]`, tool 1 unused | Pass (`M190 S0`, layer-2 `M140 S60`) | Pass with same aligned initial `[0,0]` overrides (`M190 S0`, `M140 S60`) | Match (unused slot ignored) |
| `support_multi_bed_types = 1`, `eng_plate_temp_initial_layer = 0`, `eng_plate_temp = 60` | Pass (`M190 S0`, layer-2 `M140 S60`) | Pass (`M190 S0`, `M140 S60`) | Match (other-layers key checked) |
| `support_multi_bed_types` absent, X1C profile, `eng_plate_temp = 0` | Rejected via `is_BBL_printer()` arm | Pass (gate activates on `support_multi_bed_types` only) | Deliberate scope-out divergence (`is_BBL_printer()` Rule 9 draft above) |
| `hot_plate_temp_initial_layer = -1` | Accepted in config (`-1` echoed); effective start `M190 S0`, layer-2 `M140 S60` | Rejected: `value -1 outside allowed range [0, 300]` | Deliberate bounds-enforcement divergence (`Design note 2`; port min 0) |

Differential logs/artifacts: `C:\Users\agpen\AppData\Local\Temp\opencode\orca-70\matrix\` and
`orca_matrix.txt` / `pnp_matrix.txt`.

### Gate evidence

Closure run on 2026-12-28 (all commands exited `0`):

- `cargo xtask build-guests --sync-locks && cargo xtask build-guests && cargo xtask build-guests --check`: exit `0` (48 lockfiles synced, 27 root-workspace members skipped, 39 guests built, `--check` clean).
- `cargo xtask gen-config-docs --check`: exit `0` (`482 module keys, 97 host keys, 34 Orca deviation(s)`).
- `cargo build --workspace`: exit `0`.
- `cargo check --workspace --all-targets`: exit `0`.
- `cargo clippy --workspace --all-targets -- -D warnings`: exit `0`.
- `cargo xtask check-literals`: exit `0` (`0 violation(s) in 0 file(s) (watchlist: 240 types)`).
- `cargo xtask check-test-quality`: exit `0` (`0 finding(s) in 0 file(s) [enforce mode]`).
- `cargo xtask check-fmt`: exit `0` (`80 package(s) clean`).
- Packet tests: all AC suites green; closure re-runs after rebuilt guests:
  - `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock_tdd`: `5 passed; 0 failed` (includes `p38_p78_bed_temperature_keys_match_host_runtime_declarations`).
  - `cargo test -p slicer-runtime --test integration -- machine_start_end_gcode_emission_tdd bed_temperature_selection_tdd gcode_header_thumbnail_config_blocks_tdd`: `51 passed; 0 failed`.
  - Non-runtime targeted suites reported green by prior closure run (`slicer-ir` bed_temp, `slicer-config` registry assembly/census/scope/typed ingestion, `slicer-scheduler` config bounds, `slicer-gcode` emit/by-object/flavor, `machine-gcode-emit`, `slicer-runtime` e2e by-object).
