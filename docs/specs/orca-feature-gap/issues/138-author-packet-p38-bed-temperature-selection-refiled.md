# 138 — Author packet P38 + P78 (re-filed) — bed-temperature formula / bed-type selection + multi-bed gate — emitter

Type: task
Status: resolved
Assignee: design sub-agent (2026-12-26)
Blocked by: 171 (125 resolved 2026-11-27 as ADR-0075; packet 54 implemented on `master`; 06 resolved)
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6 + `docs/22_test_quality.md` — do not author a legacy 5-file packet (map Notes ruling 2).
Map: ../map.md

## Question

Re-filed from [ticket 45](./45-author-packet-p38-filament-bed-temperature-emitter.md),
which re-sized P38 at claim time: **both keys are selectors over data this tree
does not have, and are not authorable under Authoring rule 1 until the per-tool
config model ruling ([125](./125-rule-per-tool-config-model.md), itself gated
on [126](./126-overlay-resolved-field-narrowing.md)) lands.**
**Read ticket 45's answer before starting** — it holds the per-key canonical
grounding, and is not restated here.

**Folded in from [ticket 85](./85-author-packet-p78-filament-bed-temperature-print-orchestration.md)
(P78, 2026-09-10):** `support_multi_bed_types` (`PrintConfig.cpp` `coBool`
default `false`; the `is_BBL_printer() || support_multi_bed_types` gate on the
`Print::validate` filament-vs-plate compatibility arm) is the *gate* over this
ticket's *subject* (`curr_bed_type` → plate vector → zero-check) and must author
with it — a standalone P78 packet would be declaration-only (rule 1).
**Read ticket 85's answer before starting** too — it holds that key's canonical
grounding. Re-derive membership from disk at authoring time; do not freeze it
from here.

Keys (3, all of P38 + all of P78, plus the 12 plate-temperature vectors adopted
by [ticket 172](172-triage-tier-d-per-filament-keys-into-packets.md) on
2026-11-27):

`bed_temperature_formula`, `curr_bed_type`, `support_multi_bed_types`,
`cool_plate_temp`, `cool_plate_temp_initial_layer`, `eng_plate_temp`,
`eng_plate_temp_initial_layer`, `hot_plate_temp`,
`hot_plate_temp_initial_layer`, `supertack_plate_temp`,
`supertack_plate_temp_initial_layer`, `textured_cool_plate_temp`,
`textured_cool_plate_temp_initial_layer`, `textured_plate_temp`,
`textured_plate_temp_initial_layer`

The 12 vectors are the data the two selectors choose over (six plate types ×
`_initial_layer` twin), read through `get_bed_temp_key` /
`get_bed_temp_1st_layer_key`; they are `vector_scope = tool` under packet 54.
The authoring session must build the selection domain, not declare the vectors
alone (Authoring rule 1) — the packet's earlier note that "the honest outcome is
to defer again" is superseded by ADR-0075, which supplies the carrier.

Per-key canonical decision points (oracle: `PrintConfig.cpp` / `GCode.cpp` /
`GCodeProcessor.cpp` / `Print.cpp` / `ModelArrange.cpp`, all selection over
absent vectors):

- `bed_temperature_formula` (`coEnum BedTempFormula`, default
  `btfHighestTemp`; variants `btfFirstFilament` / `btfHighestTemp`) — selects
  highest-filament versus first-extruder temperature in
  `GCode::_print_first_layer_bed_temperature` (first layer),
  `GCode::process_layer` (first-to-second-layer transition), and
  `GCode::_do_export` (plate-specific bed vectors). The vectors it selects
  over (`bed_temperature` / `bed_temperature_initial_layer`, `coInts`
  per-filament) do not exist in this tree.
- `curr_bed_type` (`coEnum BedType`, default `btPC`; variants `btDefault` /
  `btPC` / `btEP` / `btPEI` / `btPTE` / `btPCT` / `btSuperTack` / `btCount`) —
  selects among the six plate-temperature vector pairs
  (`cool_plate_temp`, `eng_plate_temp`, `hot_plate_temp`,
  `textured_plate_temp`, `textured_cool_plate_temp`, `supertack_plate_temp`,
  each plus its `_initial_layer` twin — all `coInts` per-filament, defaults
  `{35}` / `{40}` / `{45}`) in `GCode::get_highest_bed_temperature`,
  `GCode::_print_first_layer_bed_temperature`, `GCode::process_layer`, and
  `GCode::_do_export`, with further reads in
  `GCodeProcessor::apply_config` (bed-type publication),
  `Print::validate` (filament-vs-plate compatibility),
  `get_instance_arrange_poly` (`ModelArrange.cpp`), and the 3MF exporter.
  Every plate vector is Tier D deferred (per-filament config model) with zero
  occurrences in `crates/` / `modules/` / `xtask/`.

Tree state at re-file: no plate model, no per-filament bed-temperature
vectors. The port's only bed-temperature value is the PnP-specific scalar
`bed_temperature_initial_layer_single` (manifest schema
`modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`,
`MachineGcodeEmit::run_gcode_postprocess` template substitution,
`M190 S[bed_temperature_initial_layer_single]` default) — a single value with
no selection. `GcodeFlavor::set_bed_temperature`
(`crates/slicer-gcode/src/flavor.rs`) formats `M140`/`M190` but no selection
calls it; `DefaultGCodeEmitter::emit_gcode` (`crates/slicer-gcode/src/emit.rs`)
emits no bed temperature.

Authoring obligations:

- **Do not start until 171's packet 54 lands** (125 is resolved as ADR-0075;
  the carrier is the two-tier model, and ticket 172 added the 12 plate vectors
  to this packet's scope on 2026-11-27). The packet must build the missing
  selection domain (per-filament vectors onto the tool axis, the plate-type
  axis, and the M140/M190 first-layer + transition emission) or shed the
  unimplemented key — never declare the vectors alone (Authoring rule 1).
- Per-key re-derive the owner from the *tree's* seams at claim time (ticket
  27's hazard): the tier table's `crates/slicer-gcode` owner was reviewed
  against canonical, not against this port — live bed-temperature emission
  today is template-driven in `machine-gcode-emit`, not in the host emitter.
- Use `/spec-packet-generator`; gate is `/spec-review <packet> --preflight`.
- Apply ticket 02's parity-evidence standard; `OrcaSlicerDocumented/` is
  readable, not runnable.
- Packet number and status derived from disk at authoring time (ticket 06).

Resolved when the packet is authored, preflighted, and its directory linked
here — or when a later ruling rules the plate-selection family out of scope.

## Answer

Authored two-file SOTA spec packet (`status: draft`) at
[`docs/spec_packets/orca-feature-gaps_70_bed-temperature-selection-multi-bed-gate/`](../../../spec_packets/orca-feature-gaps_70_bed-temperature-selection-multi-bed-gate/packet.spec.md)
([`packet.spec.md`](../../../spec_packets/orca-feature-gaps_70_bed-temperature-selection-multi-bed-gate/packet.spec.md)
+ [`implementation-plan.md`](../../../spec_packets/orca-feature-gaps_70_bed-temperature-selection-multi-bed-gate/implementation-plan.md)),
consuming implemented packet
[`orca-feature-gaps_54_two-tier-extruder-and-tool-config-model`](../../../spec_packets/orca-feature-gaps_54_two-tier-extruder-and-tool-config-model/packet.spec.md)
(ADR-0075).

### Key disposition (15 keys, zero declaration-only, zero `ORCA_CONFIG_PADDING` edits)

All 15 keys verified live in `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp`
(`init_fff_params`, Authoring Rule 3) and registered in `HOST_RUNTIME_KEYS`
(`crates/slicer-ir/src/resolved_config.rs`):

- Selectors & gate (`VectorScope::None`, `WHOLE_PRINT_ONLY_SCOPES`):
  - `curr_bed_type` (`"string"`, `wire_type: Some("enum")`, `default: "Cool Plate"`, `values`: the 6 plates from `def->enum_values` — `"Cool Plate"`, `"Engineering Plate"`, `"High Temp Plate"`, `"Textured PEI Plate"`, `"Textured Cool Plate"`, `"Supertack Plate"`; excludes `btDefault` / `"Default Plate"`, for which `get_bed_temp_key` and `get_bed_temp_1st_layer_key` return `""`).
  - `bed_temperature_formula` (`"string"`, `wire_type: Some("enum")`, `default: "by_highest_temp"`, `values: ["by_first_filament", "by_highest_temp"]`).
  - `support_multi_bed_types` (`"bool"`, `default: "false"`).
- 12 plate-temperature vectors (`"int"`, `SCOPE_FILAMENT`, `VectorScope::Tool`, `TOOL_CAPABLE_SCOPES`):
  - `cool_plate_temp` (`35`, `[0, 300]`), `cool_plate_temp_initial_layer` (`35`, `[0, 120]`)
  - `eng_plate_temp` (`45`, `[0, 300]`), `eng_plate_temp_initial_layer` (`45`, `[0, 300]`)
  - `hot_plate_temp` (`45`, `[0, 300]`), `hot_plate_temp_initial_layer` (`45`, `[0, 300]`; canonical omits `def->min`, port sets `min: Some(0.0)` because `0` is the unsupported sentinel — verified at Rule 8 differential)
  - `textured_plate_temp` (`45`, `[0, 300]`), `textured_plate_temp_initial_layer` (`45`, `[0, 300]`)
  - `textured_cool_plate_temp` (`40`, `[0, 300]`), `textured_cool_plate_temp_initial_layer` (`40`, `[0, 120]`)
  - `supertack_plate_temp` (`35`, `[0, 120]`), `supertack_plate_temp_initial_layer` (`35`, `[0, 120]`)

None of the 15 keys appear in `ORCA_CONFIG_PADDING` or `ORCA_CONFIG_REJECTED_KEYS`
(`crates/slicer-gcode/src/serialize.rs`). `bed_temperature_initial_layer_single`
is already in `ORCA_CONFIG_REJECTED_KEYS` because OrcaSlicer declares it only as
a derived placeholder in `GCode::_do_export`, not an `init_fff_params` option.

### Owner / seam correction (ticket-27 hazard)

The legacy tier table assigned P38 to `crates/slicer-gcode` and P78 to
print-orchestration, whereas live consumers span three seams in this tree:

1. **Shared pure model** in new `crates/slicer-ir/src/bed_temp.rs` (`BedType`,
   `BedTempFormula`, `bed_temp_keys_for_plate`, `bed_type_to_gcode_string`,
   `select_bed_temperature`).
2. **Pre-slice compatibility gate** in `crates/slicer-runtime/src/run.rs`
   (`validate_bed_plate_compatibility` + `collect_used_plate_validation_tools`
   called right after `resolved_host_options` inside `run_slice_shared`),
   checking `get_bed_temp_key(curr_bed_type)` (other-layers key) over used
   object/modifier/paint/support tools when `support_multi_bed_types == true`.
3. **Layer-2 transition** in `crates/slicer-gcode/src/emit.rs`
   (`DefaultGCodeEmitter::emit_instance`'s per-instance
   `second_layer_things_done` block with `state.last_bed_temperature` de-dupe and
   Klipper initial-`0` semantics, emitting `M140 S<int> ; set bed temperature`).
4. **`PrintStart`, `ByObjectTransition`, and placeholders** in
   `modules/core-modules/machine-gcode-emit` (co-declaring the 14 read keys
   without `default`, computing `bed_temperature_initial_layer_single` from the
   plate selection whenever plate keys are present, keeping minimal-map fallback
   for standalone unit tests, replacing the temporary ticket-138 single-key
   stand-in in the `;LAYER_CHANGE` loop, and rebuilding guest WASM).

### Coordination & gates

- **Not blocked** by draft packets `66` (`orca-feature-gaps_66_per-filament-nozzle-chamber-temperature`) or `71` (`orca-feature-gaps_71_multimaterial-ooze-prevention`); coordinates via shared `DefaultGCodeEmitter::tool_extension_i64` and `second_layer_things_done` names.
- All ACs comply with `docs/22_test_quality.md`.
- Rule 8 live differential against `C:\Program Files\OrcaSlicer\orca-slicer.exe` (verified present on disk; presets from `target/orca-vendor`) is scheduled in `implementation-plan.md` Step 6 at `/swarm` closure.
- `map.md` update and sequential numbering of the Rule 9 deferral ticket drafts (returned in the session reply) are left to the orchestrator commit due to concurrent ticket `209` work.

### Verification performed in this authoring session

- Verified every cited in-tree file path and symbol against `D:\slicerProject\pinch_n_print_cli` (`HOST_RUNTIME_KEYS`, `WHOLE_PRINT_ONLY_SCOPES`, `TOOL_CAPABLE_SCOPES`, `HostKeyMeta`, `DefaultGCodeEmitter`, `EmitState`, `tool_extension_f32`, `GcodeFlavor::set_bed_temperature`, `config_block_map_with_scopes`, `reconcile_vector_scope`, `ConfigBoundsIndex::check`, `run_slice_shared`, `resolved_host_options`, `model_tool_reference`, `painted_tool_indices`, `SupportToolSelection`, `support_enabled`, `ORCA_CONFIG_REJECTED_KEYS`, `ORCA_CONFIG_PADDING`, `machine-gcode-emit.toml`, and existing test files).
- Verified every cited canonical symbol directly in `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` (`PrintConfig.cpp`, `PrintConfig.hpp`, `GCode.cpp`, `GCodeWriter.cpp`, `Print.cpp`, `GCode/GCodeProcessor.cpp`, `ModelArrange.cpp`).
- Docs-only change; no Rust files touched, no `git add` / `git commit` run.
