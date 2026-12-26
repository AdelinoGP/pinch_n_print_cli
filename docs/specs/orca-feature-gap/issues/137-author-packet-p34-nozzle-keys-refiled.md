# 137 — Author packet P34 (re-filed) — Extruder / Nozzle / Nozzle keys

Type: task
Status: resolved
Assignee: —
Blocked by: 171 (125 resolved 2026-11-27 as ADR-0075)
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6 + `docs/22_test_quality.md` — do not author a legacy 5-file packet (map Notes ruling 2).
Map: ../map.md

## Question

Close **P34 — Extruder / Nozzle / Nozzle** — 4 keys, Tier B — once
[ticket 125](125-rule-per-tool-config-model.md) (itself gated on
[ticket 126](126-overlay-resolved-field-narrowing.md)) has ruled on the
per-tool config model: `nozzle_hrc`, `nozzle_type`, `nozzle_volume`,
`required_nozzle_HRC`.

Re-filed by [ticket 41](41-author-packet-p34-extruder-nozzle-nozzle-emitter.md):
a packet today would be 100% declaration-only (Authoring rule 1), so no packet
number was taken and no key was declared. Key membership is unchanged from
[05-asset-packet-list.md](./05-asset-packet-list.md) P34; the authoring ticket
for these keys is this one (137), not 41 — the 28→119 / 39→136 pattern.

### Canonical grounding (ticket 41's measurement, oracle `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` — re-derive the path at point of use)

All four keys are **live in canonical** (rule 3 keeps them in scope), but every
read site is in `GCodeProcessor`, not in `Print`/`GCode` slicing geometry:

- `nozzle_hrc` (`coInt` scalar, default `0`): `GCodeProcessor::apply_config`
  (both overloads) copies the scalar to every extruder;
  `Print::get_hrc_by_nozzle_type` supplies the fallback hardness when
  non-positive; `GCodeProcessor::update_slice_warnings` compares each used
  filament's requirement against its mapped extruder and appends
  `NOZZLE_HRC_CHECKER` to `GCodeProcessorResult::warnings`. Non-fatal, aborts
  nothing, emits no G-code; surfaced by `Plater::get_slice_warning_string`
  (GUI / post-export warning list).
- `nozzle_type` (`coEnums` per-extruder vector, nullable, default
  `{ntUndefine}`; registered values `undefine` / `hardened_steel` /
  `stainless_steel` / `tungsten_carbide` / `brass`): same warning path, as the
  fallback-HRC source.
- `required_nozzle_HRC` (`coInts` per-filament vector, default `{0}`): same
  warning path, as the per-filament requirement side of the comparison.
- `nozzle_volume` (`coFloats` per-extruder vector, nullable, default `{0.0}`):
  `GCodeProcessor::process_filaments` resets the active extruder's remaining
  volume on toolchange; `GCodeProcessor::process_elegoo_M6211` (via
  `process_M6211`, only when the printer model starts with "elegoo") uses it to
  apportion flushed material in filament statistics / load timing. Ignored on
  non-Elegoo printers: **no emitted-G-code effect outside Elegoo**.

### Tree state (ticket 41, re-derive at claim time)

- Zero occurrences of all four keys, `NOZZLE_HRC`, `M6211`, and `elegoo`
  (case-insensitive) under `crates/` / `modules/` / `xtask/`.
- The tier table's `crates/slicer-gcode` owner is **wrong for this tree**:
  the emitter branches on tool index / feedrate / extrusion / retraction /
  toolchanges and has no nozzle-identity decision point; `nozzle_diameter`
  itself travels via module `extensions`/raw config, not a `ResolvedConfig`
  field.
- The port has **no GCodeProcessor equivalent**: no post-export warning list
  (`SliceEventCollector` has degraded counters/flag only — the ticket-102 fog
  item), no Elegoo dialect seam, no remaining-volume tracking.
- Three keys are per-extruder/per-filament vectors (`nozzle_type`,
  `nozzle_volume`, `required_nozzle_HRC`) and the fourth (`nozzle_hrc`) is
  compared per-extruder against per-filament requirements: full parity needs
  the per-tool axis (today `extract_float_or_first` keeps element 0 and drops
  the rest — ticket 118's finding), i.e. ticket 125's ruling.

### Authoring obligations (same as any queue ticket)

- Use `/spec-packet-generator`; the gate is `/spec-review <packet> --preflight`.
- Apply 02's parity-evidence standard; re-derive packet number from disk per
  ticket 06's rule; re-derive the owner seam per the ticket-27 lesson.
- Re-size under the "Packets are for complex implementation only" rule: if the
  warning-list seam exists by then and the work is declare-and-wire, implement
  directly in the session instead of authoring.

### Open design questions (for claim time, not now)

- **Warning vs fatal.** Canonical is explicitly a non-fatal post-export
  warning. If the port maps it onto a fatal validator (ticket-26/113
  precedent), that is a deliberate divergence needing human sign-off per
  ticket 02 — surface it first, never file the deviation silently.
- **Vendor scope of `nozzle_volume`.** Its only behavioural effect is
  Elegoo-M6211 attribution. Whether that is 03-class out-of-scope vendor work
  or a statistics feature worth building is a scoping ruling for this ticket,
  not pre-decided here.
- **Whether `GCodeProcessor` warnings satisfy Authoring rule 3** is recorded
  as settled-yes for these keys (libslic3r read sites, none in the excluded
  set); do not re-litigate without new evidence.

Resolved when all four keys are either live behind behaviour-changing decision
points with tests asserting the change at non-default values, or consciously
ruled out of scope per rule 3 with the queue count shrunk accordingly.

## Answer

**Authored two-file SOTA spec packet [`orca-feature-gaps_69_extruder-nozzle-keys`](../../../spec_packets/orca-feature-gaps_69_extruder-nozzle-keys/packet.spec.md) (`status: draft`)** with `implementation-plan.md`, covering **3 of the 4 keys** with zero declaration-only keys (Authoring Rule 1), zero `ORCA_CONFIG_PADDING` edits (Rule 2), zero WIT/`RegionMapIR`/guest-WASM changes, and **1 key shed** to a Rule 9 deferral ticket draft.

### Re-grounded tree state & owner correction

- Re-verified against `master` (packet 54 / ADR-0075 implemented): all four keys (`nozzle_hrc`, `nozzle_type`, `nozzle_volume`, `required_nozzle_HRC`), `NOZZLE_HRC`, `M6211`, and `elegoo` have **zero occurrences** under `crates/`, `modules/`, `xtask/`, `docs/config/host-keys.toml`, and `docs/15_config_keys_reference.md`.
- **Owner corrected from `crates/slicer-gcode` to `crates/slicer-runtime` (+ `slicer-ir` / `slicer-config`):** none of the four keys alters emitted G-code bytes. The HRC trio implements the post-export compatibility check (`GCodeProcessor::update_slice_warnings` in `OrcaSlicerDocumented/src/libslic3r/GCode/GCodeProcessor.cpp`), homed cleanly alongside `SliceOutcome`, `emit_host_support_diagnostics`, and `progress_events`.

### Per-key disposition (Authoring Rules 1, 3, 6, 9)

All four keys are live in canonical `OrcaSlicerDocumented/src/libslic3r/` (none ruled dead under Rule 3):

1. **`nozzle_hrc`** → **Added & wired in packet 69.** `HOST_RUNTIME_KEYS` (`field_type: "int"`, `scope: SCOPE_PRINTER`, `default: Some("0")`, `min: 0`, `max: 500`, `VectorScope::None`, `WHOLE_PRINT_ONLY_SCOPES`). Scalar primary hardness overriding `nozzle_type` whenever `> 0` (`GCodeProcessor::apply_config` both overloads, `GCodeProcessor::update_slice_warnings`).
2. **`nozzle_type`** → **Added & wired in packet 69.** `HOST_RUNTIME_KEYS` (`field_type: "string"`, `wire_type: Some("enum")`, `values: NOZZLE_TYPE_VALUES`, `scope: SCOPE_PRINTER`, `default: Some("undefine")`, `VectorScope::Extruder`, `EXTRUDER_CAPABLE_SCOPES`). Five registered values from `PrintConfig.cpp` `init_fff_params` / `s_keys_map_NozzleType`: `undefine` (`0`), `brass` (`2`), `stainless_steel` (`20`), `hardened_steel` (`55`), `tungsten_carbide` (`85`) per `Print::get_hrc_by_nozzle_type` (`Print.cpp`) and `resources/info/nozzle_info.json`.
   - **Oracle internal discrepancy flagged (not silently added):** `"E3D"` (`ntE3D`, HRC `55`) appears in `CommonDefs.hpp` (`enum NozzleType`), `PrintConfig.hpp` (`NozzleTypeEumnToStr` / `NozzleTypeStrToEumn`), and `resources/info/nozzle_info.json`, but is **omitted** from `PrintConfig.cpp` (`init_fff_params`'s `def->enum_values` and `s_keys_map_NozzleType`) and from `Print::get_hrc_by_nozzle_type`'s JSON parse-error fallback map. Packet 69 ships the 5 registered values and checks `--nozzle-type E3D` against installed `orca-slicer.exe` in Rule 8 case D7.
3. **`required_nozzle_HRC`** → **Added & wired in packet 69.** `HOST_RUNTIME_KEYS` (`field_type: "int"`, `scope: SCOPE_FILAMENT`, `default: Some("0")`, `min: 0`, `max: 500`, `VectorScope::Tool`, `TOOL_CAPABLE_SCOPES`). Exact canonical uppercase `HRC` casing preserved so Orca 3MFs/CLI configs match without drops (`AGENTS.md` forbids kebab-case, not canonical uppercase acronyms).
4. **`nozzle_volume`** → **Shed (not declared in packet 69; Rule 9 deferral draft returned to orchestrator).**
   - **Correction to ticket 41's oracle audit:** `nozzle_volume` is **not** solely Elegoo-`M6211`. In `OrcaSlicerDocumented/src/libslic3r/GCode/GCodeProcessor.cpp`, `GCodeProcessor::process_filaments` resets `m_remaining_volume[last_extruder_id] = m_nozzle_volume[last_extruder_id]` on `CustomGCode::ToolChange`, and **two generic non-Elegoo paths** consume `m_remaining_volume`: `GCodeProcessor::process_G1` (`EMoveType::Unretract && m_flushing`) and `GCodeProcessor::process_VG1` (`EMoveType::Unretract && m_virtual_flushing`), both updating `UsedFilaments::update_flush_per_filament`. `ElegooGCodeProcessorHelper.cpp::GCodeProcessor::process_elegoo_M6211` (called from `GCodeProcessor::process_M6211` when `printer_model` starts with `"elegoo"`) is a third, vendor-gated consumer. It still has **zero emitted-G-code effect**, and PnP lacks `m_flushing`/`m_virtual_flushing` parsing, flush-attribution statistics, and Elegoo `M6211` handling.

### Design-question rulings recorded in packet 69

- **Warning vs fatal:** Resolved as **non-fatal post-export warning** matching canonical `GCodeProcessor::update_slice_warnings` verbatim (`level = 3`, `error_code = "1000C002"`, `msg = "the_actual_nozzle_hrc_smaller_than_the_required_nozzle_hrc"`, `params` = sorted ascending 0-based offending active filament indices) — no divergence sign-off needed. Because `ProgressEvent::validation_error` is fatal-only and `module_error` requires a module ID and flips `degraded`, packet 69 adds an additive `SliceWarning` struct + `ProgressEventType::SliceWarning` (JSONL schema bump `1.5.0` → `1.6.0`, `error: None`, `degraded` unchanged) plus `SliceOutcome.slice_warnings`.
- **Enum/range validation:** Because `ConfigIngestor` does not enforce `HostKeyMeta.min`/`max` or `HostKeyMeta.values`, packet 69 adds `validate_nozzle_hrc_keys` in `crates/slicer-config/src/resolution.rs` (`ResolutionError::InvalidNozzleType`, `ResolutionError::InvalidNozzleHrc`).
- **Rule 8 live differential** against `C:\Program Files\OrcaSlicer\orca-slicer.exe` (`target/orca-vendor`) is scheduled in packet 69 `implementation-plan.md` Step 5 (cases D1–D7) at `/swarm` closure.
- **No queue-count change yet** (all 4 keys remain live in canonical; 3 ride packet 69, 1 rides the Rule 9 deferral draft returned to the orchestrator — no new numbered issue file created in this concurrent session).
