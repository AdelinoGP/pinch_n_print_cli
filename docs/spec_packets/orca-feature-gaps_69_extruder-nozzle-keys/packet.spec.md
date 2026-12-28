---
packet: orca-feature-gaps_69_extruder-nozzle-keys
status: implemented
---

# Extruder nozzle HRC warning trio (`nozzle_hrc`, `nozzle_type`, `required_nozzle_HRC`) and `SliceWarning` seam

## Goal

Close the actionable HRC-compatibility half of P34 (re-filed ticket [137](../../specs/orca-feature-gap/issues/137-author-packet-p34-nozzle-keys-refiled.md)) on top of the implemented ADR-0075 seams from packet [`orca-feature-gaps_54_two-tier-extruder-and-tool-config-model`](../orca-feature-gaps_54_two-tier-extruder-and-tool-config-model/packet.spec.md) with **zero declaration-only keys** (Authoring Rule 1):

1. Declare and validate the three nozzle-hardness keys in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`):
   - `nozzle_hrc`: `field_type: "int"`, `scope: SCOPE_PRINTER`, `default: Some("0")`, `min: 0`, `max: 500`, `vector_scope: VectorScope::None`, `denied_scopes: WHOLE_PRINT_ONLY_SCOPES`.
   - `nozzle_type`: `field_type: "string"`, `wire_type: Some("enum")`, `values: NOZZLE_TYPE_VALUES` (`undefine`, `hardened_steel`, `stainless_steel`, `tungsten_carbide`, `brass`), `scope: SCOPE_PRINTER`, `default: Some("undefine")`, `vector_scope: VectorScope::Extruder`, `denied_scopes: EXTRUDER_CAPABLE_SCOPES`.
   - `required_nozzle_HRC`: `field_type: "int"`, `scope: SCOPE_FILAMENT`, `default: Some("0")`, `min: 0`, `max: 500`, `vector_scope: VectorScope::Tool`, `denied_scopes: TOOL_CAPABLE_SCOPES` (exact canonical casing preserved so Orca 3MFs/CLI configs match without drops).
2. Add the missing **non-fatal post-export warning** seam (matching canonical `GCodeProcessor::update_slice_warnings` — zero G-code byte change, aborts nothing):
   - `SliceWarning` struct, `ProgressEventType::SliceWarning`, `ProgressEvent.warning`, and `ProgressEvent::slice_warning` in `crates/slicer-runtime/src/progress_events.rs` (additive JSONL schema bump `1.5.0` → `1.6.0`).
   - `SliceOutcome.slice_warnings: Vec<SliceWarning>` in `crates/slicer-runtime/src/run.rs`.
3. Implement canonical `NOZZLE_HRC_CHECKER` evaluation (`evaluate_nozzle_hrc_warnings` in `crates/slicer-runtime/src/run.rs`) using `Print::get_hrc_by_nozzle_type` hardness lookup, per-extruder `nozzle_hrc` override (`> 0` wins over `nozzle_type`), `ToolTopology::filament_map`, and active `used_tools` derived from extruded filament length.
4. **Shed `nozzle_volume`** under Authoring Rules 1 and 9 — **not declared in this packet** — and hand it to a Rule 9 deferral ticket draft that corrects ticket 41's incomplete Elegoo-only audit (canonical also reads `nozzle_volume` through `m_remaining_volume` in generic non-Elegoo `process_G1` / `process_VG1` flush-attribution paths).

## Why

When [ticket 41](../../specs/orca-feature-gap/issues/41-author-packet-p34-extruder-nozzle-nozzle-emitter.md) re-filed P34 as [ticket 137](../../specs/orca-feature-gap/issues/137-author-packet-p34-nozzle-keys-refiled.md), all four keys were blocked on the per-tool/per-extruder configuration model (now implemented as ADR-0075 by packet 54) and ticket 41 reported zero in-tree occurrences. Re-grounding against `master` and `OrcaSlicerDocumented` confirms:

- **All four keys remain absent** under `crates/`, `modules/`, `xtask/`, `docs/config/host-keys.toml`, and `docs/15_config_keys_reference.md`.
- **The tier table's `crates/slicer-gcode` owner is wrong for this tree.** None of the four keys alters emitted G-code bytes. The HRC trio is a post-export compatibility check (`GCodeProcessor::update_slice_warnings` in `OrcaSlicerDocumented/src/libslic3r/GCode/GCodeProcessor.cpp`), cleanly homed in `slicer-runtime` alongside `emit_host_support_diagnostics`, `SliceOutcome`, and `progress_events`. No WIT bump, no `RegionMapIR` version bump, no guest WASM rebuild, and zero `slicer-gcode` edits are required.
- **Non-fatal warning matches canonical directly (no divergence sign-off needed).** Ticket 137 flagged warning-vs-fatal as an open claim-time question. Keeping `NOZZLE_HRC_CHECKER` as a non-fatal post-export warning (`level = 3`, `error_code = "1000C002"`, `msg = "the_actual_nozzle_hrc_smaller_than_the_required_nozzle_hrc"`) matches canonical verbatim and avoids misusing `validation_error` (fatal-only per `docs/09_progress_events.md`) or `module_error` (requires a module ID and trips `degraded` for module failures).
- **`nozzle_volume` still has no decision point anywhere in this tree.** Re-reading `OrcaSlicerDocumented/src/libslic3r/` shows `nozzle_volume` has **three** statistics consumers (all via `m_remaining_volume`, reset on `CustomGCode::ToolChange` in `GCodeProcessor::process_filaments`): generic `m_flushing` attribution in `GCodeProcessor::process_G1`, generic `m_virtual_flushing` attribution in `GCodeProcessor::process_VG1`, and Elegoo `M6211` attribution/load-timing in `GCodeProcessor::process_elegoo_M6211`. PnP has no `m_flushing`/`m_virtual_flushing` parser, no `UsedFilaments::update_flush_per_filament` statistics channel, and no Elegoo `M6211` handler. Declaring `nozzle_volume` here would violate Authoring Rule 1; shedding it keeps packet 69 cohesive and rule-compliant.

## Scope

- In:
  - `crates/slicer-ir/src/resolved_config.rs`:
    - Export `pub const NOZZLE_TYPE_VALUES: &[&str]` (the 5 registered values from `PrintConfig.cpp` `init_fff_params` / `s_keys_map_NozzleType`), `pub const NOZZLE_HRC_MIN: i64 = 0`, `pub const NOZZLE_HRC_MAX: i64 = 500`, and `pub fn hrc_for_nozzle_type(nozzle_type: &str) -> i64`.
    - Append `nozzle_hrc`, `nozzle_type`, and `required_nozzle_HRC` to `HOST_RUNTIME_KEYS` (exact fields in Design notes).
    - Update `WHOLE_PRINT_ONLY_HOST_KEYS` / `TOOL_CAPABLE_HOST_KEYS` in the in-file test module (`host_declaration_channels_carry_exactly_the_ac1_policies`).
  - `crates/slicer-config/src/resolution.rs`:
    - Add `ResolutionError::InvalidNozzleType { scope: ConfigScope, value: String }` and `ResolutionError::InvalidNozzleHrc { key: String, scope: ConfigScope, value: i64 }` (with `Display` arms).
    - Add `pub fn validate_nozzle_hrc_keys(scoped: &ScopedConfig) -> Result<(), ResolutionError>` validating every authored `nozzle_type` (must be in `NOZZLE_TYPE_VALUES`), `nozzle_hrc` (`0..=500`), and `required_nozzle_HRC` (`0..=500`) across `Global`, `Extruder(e)`, and `Tool(f)` deltas (because `ConfigIngestor` does not enforce `HostKeyMeta.min`/`max` or `HostKeyMeta.values`).
  - `crates/slicer-runtime/src/progress_events.rs`:
    - Bump `PROGRESS_EVENT_SCHEMA_VERSION` and `PROGRESS_EVENT_SCHEMA_VERSION_INSTRUMENTED` from `"1.5.0"` to `"1.6.0"` (additive minor bump).
    - Add `pub struct SliceWarning { pub level: u8, pub error_code: String, pub msg: String, pub params: Vec<String> }` plus constants `NOZZLE_HRC_CHECKER_MSG` (`"the_actual_nozzle_hrc_smaller_than_the_required_nozzle_hrc"`) and `NOZZLE_HRC_CHECKER_CODE` (`"1000C002"`).
    - Add `ProgressEventType::SliceWarning`, optional `pub warning: Option<SliceWarning>` on `ProgressEvent` (omitted via `skip_serializing_if` on all other event types), and constructor `ProgressEvent::slice_warning(slice_id, timestamp_ms, warning)` (`phase: Some(ProgressPhase::Postpass)`, `status: ProgressStatus::Ok`, `error: None`).
    - Ensure `SliceEventCollector::record` leaves `fatal_error_count`, `non_fatal_error_count`, and `degraded` untouched for `slice_warning` (advisory hardware compatibility warning, not a module error).
  - `crates/slicer-runtime/src/run.rs`:
    - Add `pub slice_warnings: Vec<SliceWarning>` to `SliceOutcome`.
    - Call `slicer_config::resolution::validate_nozzle_hrc_keys(&scoped_config)` inside `run_slice_shared` (failing with `SliceRunError::config_resolution`).
    - Capture `NozzleHrcInputs` (global `nozzle_hrc`, per-extruder `nozzle_type`, per-tool `required_nozzle_HRC`, and `topology.filament_map`) alongside `stats_tool_diameters` before `default_resolved_config` / `per_tool_configs_map` move into `PipelineConfig`.
    - Add pure `pub fn evaluate_nozzle_hrc_warnings(used_tools: &[u32], inputs: &NozzleHrcInputs) -> Vec<SliceWarning>` implementing canonical `GCodeProcessor::update_slice_warnings`.
    - Derive `used_tools` from `estimate.filament_length_mm` (keys with extruded length `> 0.0`, sorted ascending — matching canonical `m_used_filaments.total_volumes_per_filament`).
    - Emit each `SliceWarning` as a `ProgressEvent::slice_warning` right before `emit_end_of_slice_events` (leaving `emit_end_of_slice_events`'s public signature untouched), print `warning: [<code>] <msg> (filaments: <params>)` to stderr (visible even under `--no-progress-events`), and return the `Vec<SliceWarning>` in `SliceOutcome.slice_warnings`.
  - Update existing pins/docs affected by the new `HOST_RUNTIME_KEYS` rows and `1.6.0` additive event schema:
    - `docs/config/host-keys.toml` and `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs` (`host_runtime_keys_match_constants`).
    - `crates/slicer-config/tests/registry_census_tdd.rs` (re-derive `HOST_RUNTIME_KEYS.len()` from disk at edit time) and `crates/slicer-config/tests/scope_eligibility_tdd.rs` (`AC1_WHOLE_PRINT_ONLY` / `AC1_TOOL_CAPABLE`).
    - `crates/slicer-runtime/tests/integration/progress_events_tdd.rs` and `crates/slicer-runtime/tests/unit/cancel_flag_tdd.rs` (update pinned `"1.5.0"` assertions to `"1.6.0"`).
- Out:
  - `nozzle_volume` (shed to Rule 9 deferral ticket draft covering generic `m_flushing`/`m_virtual_flushing` attribution plus Elegoo `M6211`).
  - `"E3D"` `nozzle_type` variant (oracle internal discrepancy documented below; not silently added to `NOZZLE_TYPE_VALUES` without Rule 8 verification against the installed binary).
  - External JSON loading of `resources/info/nozzle_info.json` (PnP embeds the canonical hardness table as a pure Rust `match` with zero runtime filesystem dependency; no `nozzle_info.json` ships in this repo).
  - The other `GCodeProcessor::update_slice_warnings` checks (`BED_TEMP_TOO_HIGH_THAN_FILAMENT`, `NOT_SUPPORT_TRADITIONAL_TIMELAPSE`, `SMOOTH_TIMELAPSE_WITHOUT_PRIME_TOWER`) — they ride their own feature packets.
  - `PresetBundle::get_required_hrc_by_filament_type` (`PresetBundle.cpp`, GUI preset-loader helper outside the slicing pipeline).
  - Zero `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`) edits (Authoring Rule 2).
  - Zero edits to `crates/slicer-gcode/`, `modules/core-modules/`, WIT definitions, or `RegionMapIR` (no guest WASM rebuild required).

## Depends on

- [`orca-feature-gaps_54_two-tier-extruder-and-tool-config-model`](../orca-feature-gaps_54_two-tier-extruder-and-tool-config-model/packet.spec.md) (`status: implemented`) — supplies `ConfigScope::Extruder(u32)`, `VectorScope::Extruder`, `VectorScope::Tool`, `ToolTopology::filament_map`, `per_extruder_configs_map`, `per_tool_configs_map`, and `ConfigSchemaRegistry::config_block_map_with_scopes`.

## Design notes

<!-- snippet: parity-evidence -->
Parity evidence, per key: cite the canonical consumer (file + function) and describe its behaviour. Pin behaviour with invariant or property tests, or with ported `OrcaSlicerDocumented/tests/fff_print/` assertions (porting header per `docs/ORCASLICER_ATTRIBUTION.md`), never golden G-code. A plumbing key needs the canonical default plus a test that the value reaches its consumer. Behaviour that cannot be verified goes to the human first; only with their sign-off file a `docs/DEVIATION_LOG.md` row.

### Key disposition table (Authoring Rules 1, 3, 6, 9)

Zero declaration-only keys in packet 69. Every ticket-137 key is accounted for below:

| Key | Packet 69 disposition | Host channel / type / default / `vector_scope` / `denied_scopes` | Canonical read site (`OrcaSlicerDocumented`) | Evidence / deferral |
|---|---|---|---|---|
| `nozzle_hrc` | **Added & wired** | `HOST_RUNTIME_KEYS`, `"int"`, `Some("0")`, `min: 0`, `max: 500`, `VectorScope::None`, `WHOLE_PRINT_ONLY_SCOPES` | `GCode/GCodeProcessor.cpp::GCodeProcessor::apply_config` (both overloads), `GCodeProcessor::update_slice_warnings` | AC-1, AC-2, AC-3, AC-6, AC-N1 |
| `nozzle_type` | **Added & wired** | `HOST_RUNTIME_KEYS`, `"string"` (`wire_type: Some("enum")`, `values: NOZZLE_TYPE_VALUES`), `Some("undefine")`, `VectorScope::Extruder`, `EXTRUDER_CAPABLE_SCOPES` | `GCode/GCodeProcessor.cpp::GCodeProcessor::apply_config` (both overloads), `GCodeProcessor::init_filament_maps_and_nozzle_type_when_import_only_gcode`, `GCodeProcessor::update_slice_warnings`, `Print.cpp::Print::get_hrc_by_nozzle_type` | AC-1, AC-2, AC-3, AC-4, AC-6, AC-N2 |
| `required_nozzle_HRC` | **Added & wired** | `HOST_RUNTIME_KEYS`, `"int"`, `Some("0")`, `min: 0`, `max: 500`, `VectorScope::Tool`, `TOOL_CAPABLE_SCOPES` | `GCode/GCodeProcessor.cpp::GCodeProcessor::apply_config` (both overloads), `GCodeProcessor::update_slice_warnings` | AC-1, AC-2, AC-3, AC-4, AC-6, AC-N1 |
| `nozzle_volume` | **Shed (not declared)** | — | `GCode/GCodeProcessor.cpp::GCodeProcessor::apply_config` (both overloads), `GCodeProcessor::process_filaments`, `GCodeProcessor::process_G1` (`m_flushing`), `GCodeProcessor::process_VG1` (`m_virtual_flushing`), `GCode/ElegooGCodeProcessorHelper.cpp::GCodeProcessor::process_elegoo_M6211` | Rule 9 deferral draft (absent flush-attribution statistics + Elegoo `M6211`) |

### Exact canonical HRC lookup & warning semantics

From `Print::get_hrc_by_nozzle_type` (`OrcaSlicerDocumented/src/libslic3r/Print.cpp`) and `OrcaSlicerDocumented/resources/info/nozzle_info.json`:

| `nozzle_type` | HRC value | Registered in `PrintConfig.cpp` `init_fff_params` / `s_keys_map_NozzleType`? |
|---|---|---|
| `"undefine"` | `0` | Yes |
| `"brass"` | `2` | Yes |
| `"stainless_steel"` | `20` | Yes |
| `"hardened_steel"` | `55` | Yes |
| `"tungsten_carbide"` | `85` | Yes |
| `"E3D"` *(not in `NOZZLE_TYPE_VALUES`)* | `55` in `nozzle_info.json`, absent in parse-error fallback | **No** — exists in `CommonDefs.hpp` (`enum NozzleType`), `PrintConfig.hpp` (`NozzleTypeEumnToStr`/`NozzleTypeStrToEumn`), and `nozzle_info.json`, but omitted from `PrintConfig.cpp`. Deferred pending Rule 8 check against installed `orca-slicer.exe`. |

From `GCodeProcessor::update_slice_warnings` (`OrcaSlicerDocumented/src/libslic3r/GCode/GCodeProcessor.cpp`):

```text
for each extruder e in 0..extruder_count:
    extruder_hrc[e] = if nozzle_hrc > 0 {
        nozzle_hrc
    } else {
        hrc_for_nozzle_type(nozzle_type[e])
    }

params = []
for each tool t in used_tools (sorted ascending, unique):
    filament_hrc = required_nozzle_HRC[t]   // default 0
    extruder_id  = filament_map[t]          // 0-based (ADR-0075); default 0 when empty
    extruder_val = extruder_hrc.get(extruder_id).unwrap_or(0)
    if extruder_val != 0 && extruder_val < filament_hrc:
        params.push(t.to_string())

if !params.is_empty():
    emit SliceWarning {
        level: 3,
        error_code: "1000C002",
        msg: "the_actual_nozzle_hrc_smaller_than_the_required_nozzle_hrc",
        params,
    }
```

Key canonical subtleties preserved verbatim:
1. **Strict `<` comparison:** `extruder_val == filament_hrc` (e.g., `stainless_steel` `20` vs `required_nozzle_HRC = 20`) emits **no** warning; `20` vs `21` emits a warning.
2. **Zero-hardness guard (`extruder_val != 0`):** when `nozzle_hrc == 0` and `nozzle_type == "undefine"`, hardness is unknown and **no** warning fires even when `required_nozzle_HRC > 0`.
3. **Scalar `nozzle_hrc` overrides per-extruder `nozzle_type` whenever `nozzle_hrc > 0`:** including lowering effective hardness (e.g., `nozzle_hrc = 20` on a `hardened_steel` nozzle triggers a warning against `required_nozzle_HRC = 50`).
4. **Used filaments only:** canonical iterates `m_used_filaments.total_volumes_per_filament` keys. In PnP, `estimate.filament_length_mm` (`crates/slicer-gcode/src/estimator.rs`) is already a `BTreeMap<u32, f64>` keyed by logical tool index (sorted ascending); filtering entries with `*len > 0.0` mirrors canonical's used-filament set without touching `slicer-gcode`.
5. **Exact casing for `required_nozzle_HRC`:** `AGENTS.md` §Config Key Naming Convention prohibits kebab-case (hyphens), not canonical uppercase acronyms. Keeping `required_nozzle_HRC` verbatim preserves OrcaSlicer 3MF/CLI/CONFIG_BLOCK interoperability (renaming it would silently drop every real Orca 3MF's requirement).

### Why `SliceWarning` is a new additive `1.6.0` event instead of `validation_error` / `module_error`

- `ProgressEvent::validation_error` (`crates/slicer-runtime/src/progress_events.rs`, `docs/09_progress_events.md`) is documented and hardcoded as **fatal-only** (`ProgressStatus::FatalError`).
- `ProgressEvent::module_error` requires `stage` and `module_id`; inventing a fake module ID for a host compatibility check corrupts event provenance, and setting `error.fatal = false` flips `SliceEventCollector::is_degraded()` / `non_fatal_error_count` which frontends treat as a degraded module failure.
- Adding `ProgressEventType::SliceWarning` with `warning: Option<SliceWarning>`, `error: None`, `status: ProgressStatus::Ok`, and `phase: Some(ProgressPhase::Postpass)` is explicitly backward-compatible under `docs/09_progress_events.md` §Compatibility (minor bump `1.5.0` → `1.6.0`). Emitting `slice_warning` before `emit_end_of_slice_events` preserves `emit_end_of_slice_events`'s public signature and keeps `slice_stats` → `slice_complete` terminal.
- Mirroring `SliceOutcome.ingestion_warnings` with `SliceOutcome.slice_warnings: Vec<SliceWarning>` lets programmatic callers inspect warnings without parsing stderr.

<!-- snippet: orca-delegation -->
## OrcaSlicer references

Read from `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` by file + function name (never line numbers):

- `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` `init_fff_params`: declares `required_nozzle_HRC` (`coInts`, default `{0}`, `min = 0`, `max = 500`), `nozzle_type` (`coEnums`, nullable, default `{ntUndefine}`, 5 `enum_values`), `nozzle_hrc` (`coInt`, default `0`, `min = 0`, `max = 500`), and `nozzle_volume` (`coFloats`, nullable, default `{0.0}`).
- `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` `s_keys_map_NozzleType`: maps the 5 registered enum strings (`undefine`, `hardened_steel`, `stainless_steel`, `tungsten_carbide`, `brass`).
- `OrcaSlicerDocumented/src/libslic3r/CommonDefs.hpp` `enum NozzleType` and `OrcaSlicerDocumented/src/libslic3r/PrintConfig.hpp` `NozzleTypeEumnToStr` / `NozzleTypeStrToEumn`: additionally define `ntE3D` / `"E3D"`.
- `OrcaSlicerDocumented/resources/info/nozzle_info.json` and `OrcaSlicerDocumented/src/libslic3r/Print.cpp` `Print::get_hrc_by_nozzle_type`: canonical `nozzle_type` → HRC mapping (`undefine: 0`, `brass: 2`, `stainless_steel: 20`, `hardened_steel: 55`, `tungsten_carbide: 85`; `E3D: 55` in JSON only, absent in catch fallback).
- `OrcaSlicerDocumented/src/libslic3r/GCode/GCodeProcessor.hpp` (`NOZZLE_HRC_CHECKER`) and `OrcaSlicerDocumented/src/libslic3r/GCode/GCodeProcessor.cpp`:
  - `GCodeProcessor::apply_config` (both `FullPrintConfig` and `DynamicPrintConfig` overloads): populates `m_result.nozzle_hrc`, `m_result.nozzle_type`, `m_result.required_nozzle_HRC`, and `m_nozzle_volume`.
  - `GCodeProcessor::init_filament_maps_and_nozzle_type_when_import_only_gcode`: pads empty `m_result.nozzle_type` with `ntUndefine`.
  - `GCodeProcessor::update_slice_warnings`: builds `nozzle_hrc_lists`, checks each used filament against `m_filament_maps[f]` with `extruder_hrc != 0 && extruder_hrc < filament_hrc`, emits `level = 3`, `error_code = "1000C002"`, `msg = NOZZLE_HRC_CHECKER`.
  - `GCodeProcessor::process_filaments`: resets `m_remaining_volume[last_extruder_id] = m_nozzle_volume[last_extruder_id]` on `CustomGCode::ToolChange` (shed with `nozzle_volume`).
  - `GCodeProcessor::process_G1` (`EMoveType::Unretract && m_flushing`) and `GCodeProcessor::process_VG1` (`EMoveType::Unretract && m_virtual_flushing`): generic non-Elegoo consumers of `m_remaining_volume` updating `UsedFilaments::update_flush_per_filament` (shed with `nozzle_volume`).
- `OrcaSlicerDocumented/src/libslic3r/GCode/ElegooGCodeProcessorHelper.cpp` `GCodeProcessor::process_elegoo_M6211` (called from `GCodeProcessor::process_M6211` when `printer_model` starts with `"elegoo"`): vendor-gated consumer of `m_nozzle_volume` / `m_remaining_volume` (shed with `nozzle_volume`).
- `OrcaSlicerDocumented/src/slic3r/GUI/Plater.cpp` `Plater::get_slice_warning_string`: renders `NOZZLE_HRC_CHECKER` as a non-fatal advisory message.

## Acceptance criteria

All tests comply with `docs/22_test_quality.md`: independent hand-derived expectations (from `Print::get_hrc_by_nozzle_type` and `GCodeProcessor::update_slice_warnings`), boundary inputs, negative controls, no self-referential oracles, no vacuous loops, and no silent skips.

- **AC-1** Host schema & ADR-0075 array explosion. `HOST_RUNTIME_KEYS` declares `nozzle_hrc` (`"int"`, `Some("0")`, `VectorScope::None`, `WHOLE_PRINT_ONLY_SCOPES`), `nozzle_type` (`"string"`, `wire_type: Some("enum")`, 5 values, `Some("undefine")`, `VectorScope::Extruder`, `EXTRUDER_CAPABLE_SCOPES`), and `required_nozzle_HRC` (`"int"`, `Some("0")`, `VectorScope::Tool`, `TOOL_CAPABLE_SCOPES`). `ConfigIngestor::tolerant` explodes `nozzle_type = ["brass", "hardened_steel"]` so `"brass"` lands in `Global` and `"hardened_steel"` lands in `Extruder(1)`, and explodes `required_nozzle_HRC = ["10", "50"]` so `10` lands in `Global` and `50` lands in `Tool(1)`. `cargo test -p slicer-config --test typed_scope_ingestion_tdd -- nozzle_hrc_trio_explodes_per_scope` and `cargo test -p slicer-config --test registry_census_tdd --test scope_eligibility_tdd`
- **AC-2** Hardness lookup table & strict-`<` boundary contract. `hrc_for_nozzle_type` returns `0`/`2`/`20`/`55`/`85` for the 5 registered values. `evaluate_nozzle_hrc_warnings` emits `NOZZLE_HRC_CHECKER` when `brass` (`2`) meets `required_nozzle_HRC = 3`, when `stainless_steel` (`20`) meets `21`, and when `hardened_steel` (`55`) meets `56`; emits **no** warning at exact equality (`20` vs `20`, `55` vs `55`, `85` vs `85`) or when `nozzle_hrc == 0` and `nozzle_type == "undefine"` against `required_nozzle_HRC = 85`. `cargo test -p slicer-runtime --lib -- nozzle_hrc`
- **AC-3** Scalar `nozzle_hrc` override precedence (both raising and lowering). With `nozzle_type = "brass"` (`2`), `required_nozzle_HRC = 50`, and `nozzle_hrc = 55`, zero warnings emit. With `nozzle_type = "hardened_steel"` (`55`), `required_nozzle_HRC = 50`, and `nozzle_hrc = 20`, a warning emits naming tool `"0"`. `cargo test -p slicer-runtime --lib -- nozzle_hrc_scalar_overrides_nozzle_type`
- **AC-4** Multi-extruder `filament_map` routing & used-filaments filtering. With `extruder 0 = brass (2)`, `extruder 1 = hardened_steel (55)`, `filament_map = [0, 1]`, and `required_nozzle_HRC = [50, 50]`:
  - `used_tools = [0, 1]` emits one `SliceWarning` with `level == 3`, `error_code == "1000C002"`, `msg == "the_actual_nozzle_hrc_smaller_than_the_required_nozzle_hrc"`, and `params == ["0"]` only.
  - `used_tools = [1]` (tool 0 unused) emits **zero** warnings.
  - `cargo test -p slicer-runtime --lib -- nozzle_hrc_multi_extruder_and_unused_tool`
- **AC-5** `SliceWarning` progress-event schema (`1.6.0`) & non-degraded collector semantics. `ProgressEvent::slice_warning` serializes `"schema_version": "1.6.0"`, `"event": "slice_warning"`, `"phase": "postpass"`, `"status": "ok"`, and `"warning": { "level": 3, "error_code": "1000C002", "msg": ..., "params": [...] }` with no `"error"` field; `SliceEventCollector` records it without incrementing `fatal_error_count` or `non_fatal_error_count` and leaves `is_degraded() == false`. `cargo test -p slicer-runtime --test integration -- progress_events_tdd`
- **AC-6** End-to-end `run_slice` warning emission, `CONFIG_BLOCK` parity, and byte-identical G-code.
  - A slice with `nozzle_type = "brass"` and `required_nozzle_HRC = "50"` succeeds (non-fatal), returns `outcome.slice_warnings` containing `error_code == "1000C002"` with `params == ["0"]`, emits `slice_warning` strictly before `slice_complete` with `degraded == false`, prints `; nozzle_type = brass` and `; required_nozzle_HRC = 50` in `CONFIG_BLOCK`, and emits identical non-`CONFIG_BLOCK` G-code move/command lines to an unchecked baseline slice (`nozzle_type = "undefine"`, `required_nozzle_HRC = "0"`).
  - A default single-extruder slice produces `outcome.slice_warnings.is_empty()` and zero `slice_warning` events.
  - `cargo test -p slicer-runtime --test integration -- two_tier_tool_identity_run_path_tdd::nozzle_hrc_warning_end_to_end`
- **AC-N1** Invalid `nozzle_hrc` / `required_nozzle_HRC` rejected fatally. Negative values (`-1`) or values above `500` (`501`) in `Global` or `tool_config:1:required_nozzle_HRC` fail with `ResolutionError::InvalidNozzleHrc`; scoped `extruder_config:0:nozzle_hrc = 50` or `object:obj1:required_nozzle_HRC = 50` fail with `ResolutionError::ScopeDenied`. `cargo test -p slicer-config --test scope_resolution_tdd -- invalid_nozzle_hrc_is_fatal`
- **AC-N2** Invalid `nozzle_type` rejected fatally. Unknown strings (`"titanium"`, `"E3D"` while unshipped) in `Global` or `extruder_config:1:nozzle_type` fail with `ResolutionError::InvalidNozzleType`; `object:obj1:nozzle_type = "brass"` fails with `ResolutionError::ScopeDenied`. `cargo test -p slicer-config --test scope_resolution_tdd -- invalid_nozzle_type_is_fatal`

## Verification

Capture every `cargo test` run with `2>&1 | tee target/test-output.log` (AGENTS.md §Test Discipline).

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-fmt`
- `cargo xtask check-test-quality --report`
- `cargo xtask gen-config-docs --check`
- `cargo test -p slicer-ir --lib -- resolved_config 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-config --test registry_census_tdd --test scope_eligibility_tdd --test typed_scope_ingestion_tdd --test scope_resolution_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --lib -- nozzle_hrc 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock_tdd cancel_flag_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test integration -- progress_events_tdd two_tier_tool_identity_run_path_tdd 2>&1 | tee target/test-output.log`
- **Rule 8 live differential** against installed `C:\Program Files\OrcaSlicer\orca-slicer.exe` (presets from `target/orca-vendor`), executed at `/swarm` closure per `implementation-plan.md` Step 5 (including verifying whether the installed binary accepts `"E3D"` as a `nozzle_type` value).

### Rule 8 live differential (closure record)

Oracle binary: `C:\Program Files\OrcaSlicer\orca-slicer.exe`, **OrcaSlicer 2.5.1**
(confirmed from the emitted G-code header `; generated by OrcaSlicer 2.5.1`
and `Metadata/slice_info.config` `OrcaSlicer-Version = 2.5.1`). Presets came
from `target/orca-vendor`:

- D1–D5/D7: `BBL\machine\Bambu Lab X1 Carbon 0.4 nozzle.json`,
  `BBL\process\0.20mm Standard @BBL X1C.json`,
  `BBL\filament\Bambu PLA Basic @BBL X1C.json`.
- D6: `BBL\machine\Bambu Lab H2D 0.4 nozzle.json`,
  `BBL\process\0.20mm Standard @BBL H2D.json`,
  `BBL\filament\Bambu PLA Basic @BBL H2D.json` (loaded twice).

Synthetic models (scratch under `target/scratch/orca-diff-69/`, not committed):
`cube_20x20x10.stl` (20 × 20 × 10 mm at x,y ∈ [80,100], z ∈ [0,10]); D6 used
`d6_both.3mf` / `d6_only_tool1.3mf` with two 20 × 20 × 10 mm cubes
(`cube_a` at [80,100]², `cube_b` at [40,60]²), object extruder `1/2` for both
tools used and `2/2` for only tool 1 used.

Orca command form:

```
"C:\Program Files\OrcaSlicer\orca-slicer.exe" --slice 0 \
  --load-settings "<machine>;<process>" --load-filaments "<filament>" \
  --arrange 0 --outputdir <dir> --export-3mf <out.3mf> \
  --nozzle-type ... --nozzle-hrc ... --required-nozzle-HRC ... <model>
```

Orca's `NOZZLE_HRC_CHECKER` warning was read from the exported 3MF's
`Metadata/slice_info.config` (`<warning msg=... level=... error_code=...>`; the
3MF warning element does not serialize `params`). Port command form:

```
target\debug\pnp_cli.exe slice --model <model> --module-dir modules/core-modules \
  --no-default-module-paths --config <run>/config.json --output <run>/out.gcode
```

Both sides used `layer_height = 0.2`, `initial_layer_print_height = 0.2`,
`nozzle_diameter = 0.4` (`["0.4","0.4"]` for D6), `line_width = 0.45`,
`sparse_infill_line_width = 0.45`, `infill_direction = 0`,
`sparse_infill_density = 20`, `wall_loops = 2`, `wall_generator = classic`, plus
each case's overrides. Port warnings were read from stderr (the
`warning: [<code>] <msg> (filaments: <params>)` line and schema `1.6.0` JSONL
`slice_warning` event).

| Case | OrcaSlicer 2.5.1 (measured) | PnP port (measured) | Verdict |
|---|---|---|---|
| D1 default (`nozzle_type=undefine`, `nozzle_hrc=0`, `required_nozzle_HRC=0`) | Zero `warning` entries; config block `nozzle_type = undefine`, `nozzle_hrc = 0`, `required_nozzle_HRC = 0`; 4988 command lines | Zero `slice_warnings` / `slice_warning` events; config block `nozzle_type = undefine`, `nozzle_hrc = 0`, `required_nozzle_HRC = 0`; 3352 command lines; `degraded = false` | Warning-absence and key-disclosure parity ✓ |
| D2 `nozzle_type=brass`, `required_nozzle_HRC=50` | `1000C002` level 3 `the_actual_nozzle_hrc_smaller_than_the_required_nozzle_hrc`; non-CONFIG_BLOCK commands identical to D1 (4988 lines) | `SliceWarning` `level=3`, `error_code=1000C002`, `msg=the_actual_nozzle_hrc_smaller_than_the_required_nozzle_hrc`, `params=["0"]`; stderr warning line and JSONL `slice_warning` strictly before `slice_complete`, `degraded=false`; config block `nozzle_type = brass`, `required_nozzle_HRC = 50`; non-CONFIG_BLOCK commands identical to D1 (3352 lines) | ✓ |
| D3a `nozzle_type=stainless_steel`, `required_nozzle_HRC=20` | Zero `warning` entries | Zero warnings | Exact-equality boundary ✓ |
| D3b `nozzle_type=stainless_steel`, `required_nozzle_HRC=21` | `1000C002` level 3 | `1000C002` level 3, `params=["0"]` | Strict `<` boundary ✓ |
| D4 `nozzle_type=brass`, `nozzle_hrc=55`, `required_nozzle_HRC=50` | Zero `warning` entries (scalar raises brass hardness to 55) | Zero warnings | Scalar override suppression ✓ |
| D5 `nozzle_type=hardened_steel`, `nozzle_hrc=20`, `required_nozzle_HRC=50` | `1000C002` level 3 (scalar lowers hardened steel to 20) | `1000C002` level 3, `params=["0"]` | Scalar override lowering ✓ |
| D6 two extruders: `nozzle_type=[brass,hardened_steel]`, `required_nozzle_HRC=[50,50]`, `filament_map=[1,2]` | Both tools used (`filament used [cm3] = 1.70, 1.67`): `1000C002` level 3 present. Only tool 1 used (`0.00, 3.37`): zero `warning` entries. H2D's variant layout needed the 7-variant enum array (`brass`×3, `hardened_steel`×4) to retain per-extruder types in the config block (`nozzle_type = brass,hardened_steel`). | Both tools used (stats volumes `{0, 1}`): one warning `params=["0"]`. Only-tool-1 live 3MF (`d6_only_tool1_clean.3mf`): PnP still attributes first-layer/initial extrusions to tool 0 (existing 3MF object-tool/first-layer emitter behavior, outside packet 69), so tool 0 is genuinely in `used_tools` and the warning correctly reports `params=["0"]`; the evaluator with `used_tools=[1]` returns zero warnings and is pinned by AC-4 (`nozzle_hrc_multi_extruder_and_unused_tool`). | Both-used and evaluator unused-tool semantics ✓; live only-tool-1 tool attribution gap recorded (pre-existing) |
| D7 `nozzle_type=E3D` | CLI rejected: exit code `-2` (`4294967294`), stderr `Invalid value for option --nozzle-type` | Rejected by `validate_nozzle_hrc_keys` with `ResolutionError::InvalidNozzleType` (AC-N2) | Agree: 5-value registered domain excludes `E3D`; leave unshipped ✓ |

Measured note: adding the three host-runtime rows makes the default PnP
`CONFIG_BLOCK` disclose `nozzle_type`, `nozzle_hrc`, and `required_nozzle_HRC`
(and the multi-extruder string-list row renders with the serializer's existing
`;` list separator). Non-`CONFIG_BLOCK` move/command lines are byte-identical
across D1–D5 on both sides (Orca: 4988 identical command lines; PnP: 3352
identical command lines, matching SHA-256 prefix across D1–D5).

## Docs impact

- `docs/config/host-keys.toml`: add `nozzle_hrc`, `nozzle_type`, and `required_nozzle_HRC` under `[host_runtime]` (locked by `host_runtime_keys_match_constants` in `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs`).
- `docs/09_progress_events.md`: add the `1.6.0` row and `slice_warning` entry to the Required Field Matrix, Schema Version Cadence, and Event Schema example.
- `docs/15_config_keys_reference.md`: regenerate via `cargo xtask gen-config-docs` and verify `cargo xtask gen-config-docs --check` exits `0`. Check: `rg -q 'nozzle_hrc' docs/15_config_keys_reference.md && rg -q 'nozzle_type' docs/15_config_keys_reference.md && rg -q 'required_nozzle_HRC' docs/15_config_keys_reference.md`
- `docs/specs/orca-feature-gap/map.md` (orchestrator commit, outside concurrent authoring): record ticket `137` resolved and file the Rule 9 deferral ticket for `nozzle_volume` (plus the `"E3D"` check note).
