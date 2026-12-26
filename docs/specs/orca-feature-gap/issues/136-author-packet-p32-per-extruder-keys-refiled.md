# 136 — Author packet P32 (re-filed) — per-extruder identity / geometry / tool-map — emitter

Type: task
Status: resolved
Assignee: —
Blocked by: 171 (125 resolved 2026-11-27 as ADR-0075; 06 resolved)
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6 + `docs/22_test_quality.md` — do not author a legacy 5-file packet (map Notes ruling 2).
Map: ../map.md

## Question

Re-filed from [ticket 39](./39-author-packet-p32-extruder-nozzle-extruder-geometry-mapping-emitter.md),
which re-sized P32 at claim time: **six of its seven keys are per-extruder-vector
or absent-feature keys and are not authorable under Authoring rule 1 until the
per-tool config model ruling ([125](./125-rule-per-tool-config-model.md), itself
gated on [126](./126-overlay-resolved-field-narrowing.md)) lands.**
**Read ticket 39's answer before starting** — it holds the per-key canonical
grounding, and is not restated here.

Keys (6, from P32 after ticket 39 ruled `extruder_colour` already covered):

`extruder_offset`, `extruder_type`, `master_extruder_id`,
`physical_extruder_map`, `printer_extruder_id`, `printer_extruder_variant`

Per-key canonical decision points (oracle: `GCode.cpp`/`Print.cpp`/
`ToolOrdering.cpp`/`FilamentGroup.cpp`, all per-extruder or absent-feature):

- `extruder_offset` — per-extruder XY offsets applied at emission:
  `GCode::point_to_gcode` / `GCode::gcode_to_point` subtract the active
  extruder's offset from every coordinate, and
  `WipeTowerIntegration::post_process_wipe_tower_moves` /
  `WipeTowerIntegration::transform_gcode` compensate wipe-tower moves and add a
  bridging move when the offset changes at `[change_filament_gcode]`. The port
  has no offset term anywhere in `crates/slicer-gcode` emission.
- `extruder_type` (bowden/direct per extruder) — feeds
  `ToolOrdering.cpp::build_filament_group_context`'s
  `prefer_non_model_filament` (multi-material filament preferencing) and
  `Print::update_filament_maps_to_config`'s variant backfill via
  `get_index_for_extruder`. Neither machinery exists in the port.
- `master_extruder_id` — filament-grouping algorithm
  (`FilamentGroup.cpp`: `FilamentGroup::calc_group_by_kmedoids` plus the
  exhaustive group scorer; seeds the full filament→tool map and the PAM
  starting point, and inflates the objective when the master is
  under-represented). The whole grouping feature is absent.
- `physical_extruder_map` — internal→physical tool index map consumed at
  emission: `GCode::_do_export`'s first-filaments reorder,
  `GCode::generate_timelapse_gcode`'s and the layer/wrapping gcode
  placeholder seeds (`curr_physical_extruder_id`,
  `most_used_physical_extruder_id`), and `WipeTower`'s M104/M109 `T{map[…]}`.
  The port emits plain runtime `tool_index` T values with no logical/physical
  split anywhere.
- `printer_extruder_id` / `printer_extruder_variant` — the *shape* of
  per-extruder option arrays: `ParameterUtils.cpp::get_index_for_extruder_parameter`
  resolves a slot index from both, `update_values_to_printer_extruders`
  (PrintApply/PrintConfig) reshapes arrays to matching extruders, and
  `Print::get_filament_unprintable_flow` reads the variant list directly. The
  port has no per-extruder vector model — `nozzle_diameter` is a scalar in
  `ResolvedConfig`; whether an *extruder* axis is even distinct from the *tool*
  axis is open fog pending 125.

Authoring obligations:

- **Do not start until 125 lands.** If that ruling defers the per-extruder
  family again, the honest outcome is to defer this packet again — never
  declare the keys (Authoring rule 1). Per-key re-derive the owner from the
  *tree's* seams at claim time (ticket 27's hazard); the "emitter" owner from
  the tier table was reviewed against canonical, not against this port.
- The packet, when authorable, must either build every missing decision point
  (per-extruder vectors at the emission seam, filament grouping, physical tool
  map) or shed the unimplemented keys — it may not record them as
  declared-with-gap.
- Use `/spec-packet-generator`; gate is `/spec-review <packet> --preflight`.
- Apply ticket 02's parity-evidence standard; `OrcaSlicerDocumented/` is
  readable, not runnable.
- Packet number and status derived from disk at authoring time (ticket 06).

Resolved when the packet is authored, preflighted, and its directory linked
here — or when a later ruling rules the per-extruder family out of scope.

Fold candidate: [142](./142-author-packet-p63-extruder-ams-count-refiled.md)
(`extruder_ams_count`, P63) shares this ticket's grouping subject (its capacity
feeds the same `FilamentGroup.cpp` scorer as `master_extruder_id`) and the same
125 blocker — consider folding it in at claim time before taking a new packet
number. Second fold candidate:
[143](./143-author-packet-p64-nozzle-volume-type-tool-ordering-refiled.md)
(`nozzle_volume_type`, P64) — per-extruder nozzle-list + unprintable-volume
arms of the same grouping subject, same 06 + 125 blocker.

## Answer

Authored two-file SOTA spec packet [`orca-feature-gaps_68_per-extruder-identity-geometry-tool-map`](../../../spec_packets/orca-feature-gaps_68_per-extruder-identity-geometry-tool-map/packet.spec.md) (`status: draft`) + [`implementation-plan.md`](../../../spec_packets/orca-feature-gaps_68_per-extruder-identity-geometry-tool-map/implementation-plan.md) on top of implemented packet [`orca-feature-gaps_54_two-tier-extruder-and-tool-config-model`](../../../spec_packets/orca-feature-gaps_54_two-tier-extruder-and-tool-config-model/packet.spec.md) (ADR-0075). Zero declaration-only keys (Authoring Rule 1); zero WIT, `RegionMapIR`, `ORCA_CONFIG_PADDING`, or `machine-gcode-emit` edits.

### Per-key verdict (re-derived from the tree and `OrcaSlicerDocumented`)

| Key | Verdict | Owner / seam | Canonical oracle (`OrcaSlicerDocumented`) |
|---|---|---|---|
| `extruder_offset` | **In packet 68** (added & wired) | `HOST_RUNTIME_KEYS` (`"string"`, `Some("0x0")`, `VectorScope::Extruder`, `EXTRUDER_CAPABLE_SCOPES`) + `DefaultGCodeEmitter` (`crates/slicer-gcode/src/emit.rs`) | `PrintConfig.cpp::init_fff_params`, `GCode.cpp::GCode::point_to_gcode`, `GCode.hpp::WipeTowerIntegration` ctor, `GCode.cpp::WipeTowerIntegration::post_process_wipe_tower_moves` *(note: `transform_gcode` uses a hardcoded `(0, 0)` local, not the config key)* |
| `physical_extruder_map` | **In packet 68** (added & wired) | `HOST_RUNTIME_KEYS` (`"int-list"`, `None`, `VectorScope::None`, `WHOLE_PRINT_ONLY_SCOPES`) + `DefaultGCodeSerializer::serialize_commands_chunk` (`crates/slicer-gcode/src/serialize.rs`) with AMS/IMEX safety guards | `PrintConfig.cpp::init_fff_params`, `GCode.cpp::GCode::_do_export`, `GCode/WipeTower.cpp::WipeTowerWriter::format_line_M104`/`format_line_M109`, `GCode/GCodeProcessor.cpp` tool-change `real_tool` |
| `printer_extruder_id` | **Already live** (no duplicate declaration) | Existing `HOST_RUNTIME_KEYS` row (`"int-list"`, `Some("1")`, `WHOLE_PRINT_ONLY_SCOPES`) from tickets 09/10; live consumer `ImexConfig::physical_tool_id` (`crates/slicer-ir/src/imex.rs`), parsed into `BeltConfig.extruder_ids` (`crates/slicer-ir/src/resolved_config.rs::parse_belt_config`, not read in `crates/slicer-ir/src/belt.rs`) | `PrintConfig.cpp::init_fff_params` / `extend_extruder_variant`, `ParameterUtils.cpp::get_index_for_extruder_parameter`, `GCode/GCodeProcessor.cpp::GCodeProcessor::apply_config` |
| `extruder_type` | **Shed** (not declared — Rule 1 / Rule 9 deferral draft below) | Absent `FilamentGroup` / `ToolOrdering` engine | `GCode/ToolOrdering.cpp::build_filament_group_context` (`prefer_non_model_filament`), `GCode/GCodeProcessor.cpp` (`has_mixed_extruder_types`), `PrintConfig.cpp::get_index_for_extruder` |
| `master_extruder_id` | **Shed** (not declared — Rule 1 / Rule 9 deferral draft below) | Absent `FilamentGroup` / `ToolOrdering` engine | `GCode/ToolOrdering.cpp::build_filament_group_context` / `ToolOrdering::get_recommended_filament_maps`, `FilamentGroup.cpp::FilamentGroup::calc_group_by_kmedoids`, `GCode.hpp::WipeTowerIntegration` ctor |
| `printer_extruder_variant` | **Shed** (not declared — Rule 1 / Rule 9 deferral draft below) | Absent `FilamentGroup` / variant-array machinery | `Print.cpp::Print::get_filament_unprintable_flow`, `GCode.cpp::WipeTowerIntegration::append_tcr` / `GCode::set_extruder`, `PrintConfig.cpp::extend_extruder_variant` |

### Key design decisions

- **`extruder_offset` as `"string"` + `VectorScope::Extruder`:** preserves Orca's `"XxY"` per-extruder wire format (reusing `slicer_ir::parse_orca_point_string`), explodes `["0x0", "18x0"]` with element `0` at `Global` and element `1` at `Extruder(1)`, reconstructs `; extruder_offset = 0x0,18x0` in `CONFIG_BLOCK` via `config_block_map_with_scopes`, keeps volumetric `e_delta` in unshifted model space, and emits a mid-layer `ToolChange` travel continuity move when the offset changes.
- **`physical_extruder_map` 0-based at `DefaultGCodeSerializer`:** leaves logical `tool_index` inside `GCodeIR` untouched so `extruder_offset`, `filament_per_tool`, `retract_length`, and `pressure_advance` stay consistent in logical space. Chains `filament_map[tool]` → `physical_extruder_map[logical_extruder]`; treats both `[]` and canonical single-extruder `[0]` as identity so 4-color AMS prints never collapse `T1..T3` to `T0`; skipped when `imex_plan.active` so `ImexConfig::physical_tool_id` is never double-remapped.
- **`142` (`extruder_ams_count`, `has_filament_switcher`) and `143` (`nozzle_volume_type`) not folded into packet 68:** kept with the shed `extruder_type` / `master_extruder_id` / `printer_extruder_variant` trio in the Rule 9 filament-grouping deferral draft so the whole `FilamentGroup` / multi-nozzle grouping engine stays one cohesive ticket/packet.

### Rule 9 deferral ticket drafts (returned to orchestrator; no new issue files created under concurrency rules)

1. **Multi-nozzle filament-grouping engine & extruder-variant keys** — carries shed keys `extruder_type`, `master_extruder_id`, and `printer_extruder_variant` (plus canonical `printer_extruder_id` variant-slot role), cross-linked to fold candidates [142](./142-author-packet-p63-extruder-ams-count-refiled.md) (`extruder_ams_count`, `has_filament_switcher`) and [143](./143-author-packet-p64-nozzle-volume-type-tool-ordering-refiled.md) (`nozzle_volume_type`). Re-derived gap: zero occurrences of `FilamentGroup`, `build_filament_group_context`, `extruder_type`, `master_extruder_id`, or `printer_extruder_variant` under `crates/`, `modules/`, `xtask/`.
2. **Physical-extruder & first-filament custom G-code placeholders** — `first_tools`, `first_filaments`, `curr_physical_extruder_id`, `most_used_physical_extruder_id` (`GCode.cpp::GCode::_do_export`, `GCode::generate_timelapse_gcode`, `insert_wrapping_detection_gcode`), plus `old_extruder_variant` / `new_extruder_variant` (depends on draft 1) and `wrapping_detection_gcode` (not yet live in `modules/core-modules/machine-gcode-emit`). Deferred out of packet 68 to stay disjoint from draft packet `orca-feature-gaps_66_per-filament-nozzle-chamber-temperature`.
3. **Wipe-tower pre-cool `M104`/`M109` physical tool target** — `WipeTowerWriter::format_line_M104` / `format_line_M109` (`GCode/WipeTower.cpp`) routed to prime-tower stack ticket [209](./209-reauthor-prime-tower-stack.md).

Rule 8 live differential against `C:\Program Files\OrcaSlicer\orca-slicer.exe` is scheduled as `implementation-plan.md` Step 5 at `/swarm` closure.

No Rust code, `map.md`, or new issue files were edited; no `git add` / `git commit` was run.
