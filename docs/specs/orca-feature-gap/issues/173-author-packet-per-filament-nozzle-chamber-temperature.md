# 173 — Author packet — per-filament nozzle / chamber temperature control (P92)

Type: task
Status: resolved
Assignee: —
Blocked by: 171 (packet 54 supplies the per-tool `for-tool` view; 125 resolved 2026-11-27 as ADR-0075)
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6 + `docs/22_test_quality.md` — do not author a legacy 5-file packet (map Notes ruling 2).
Map: ../map.md

## Question

Author the two-file packet for **P92 — Filament / Temperature (Nozzle) —
emitter (3 keys, Tier B)**, graduated by
[172 — Triage Tier D per-filament keys into packets](./172-triage-tier-d-per-filament-keys-into-packets.md)
(2026-11-27) from the emptied Tier D. Keys (3, all re-derived from
[04-asset-tier-assignment.md](./04-asset-tier-assignment.md) at claim time):

`chamber_temperature`, `nozzle_temperature`, `temperature_vitrification`

### Why these three are one packet

They are the per-filament thermal values that share the emitter /
`machine-gcode-emit` seam. They are *not* one feature each: `nozzle_temperature`
supplies the heat the other two publish around (chamber preconditioning and the
vitrification floor), and ticket 139's ooze prevention consumes the same
hotend value. The author may split the hotend-emission arm from the
placeholder arm if the tree's seams diverge at authoring time — record the
split in the answer rather than forcing one packet.

### Canonical grounding (oracle `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`; re-derive the path at point of use)

All three are live in canonical (Authoring rule 3 passes):

- `nozzle_temperature` (`coInts`, per-filament "other layers" hotend target):
  - `GCode::process_layer` — first-to-second-layer transition sets every
    extruder's `nozzle_temperature_initial_layer → nozzle_temperature` when the
    two differ (skipping non-current extruders under SEMM / ooze prevention).
  - `GCode::set_extruder` — toolchange target, `on_first_layer()` selecting the
    initial-layer value; `print_z == 0` also forces the initial-layer value;
    `toolchange_temp_override` wins when positive.
  - `OozePrevention::_get_temp` — restores the filament temperature after a
    toolchange (initial-layer value when `nozzle_temperature == 0`).
  - `GCode::_do_export` / `update_placeholder_parser_with_variant_params`
    publish `temperature` / `nozzle_temperature` per filament.
- `chamber_temperature` (`coInts`, per-filament chamber target):
  - `GCode::_do_export` takes the max over extruders and calls
    `GCodeWriter::set_chamber_temperature`, publishing
    `chamber_temperature` / `overall_chamber_temperature`.
  - `GCodeWriter::set_chamber_temperature` emits the chamber command and its
    wait.
- `temperature_vitrification` (`coInts`, per-filament vitrification floor):
  - `GCode::_do_export` computes `min_vitrification_temperature` across used
    extruders and publishes it;
  - `GCodeProcessor::apply_config` records the per-filament value for preview /
    statistics.

### Tree state (re-derive at claim time)

- Zero occurrences of all three as behaviour under `crates/` / `modules/` /
  `xtask/` (the only `nozzle_temperature` hits are a `machine-gcode-emit`
  template string and its test). `chamber_temperature` appears only in a 3MF
  array-ingest test.
- The port's only nozzle temperature is the **scalar**
  `nozzle_temperature_initial_layer` `machine-gcode-emit` start value
  (`modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`), used in
  the default `M109 S[nozzle_temperature_initial_layer]` start G-code. There is
  no "other layers" temperature, no per-layer `M104`, and no chamber command.
  `GCodeCommand::Temperature { tool, celsius, wait }` exists in
  `crates/slicer-ir` and `crates/slicer-gcode` (`flavor.set_temperature`), and
  `machine-gcode-emit` can push it, but no stage emits one.
- `DefaultGCodeEmitter` (`crates/slicer-gcode/src/emit.rs`) iterates the layer
  IR with a per-layer loop and carries per-tool `tool_configs`; there is no
  first-to-second-layer transition point yet — introducing one is part of this
  packet's work, not an existing named point.
- `GcodeFlavor` (`crates/slicer-gcode/src/flavor.rs`) has `set_temperature` and
  `set_bed_temperature`; there is no chamber-temperature writer.
- The canonical chamber command is gated by `activate_chamber_temp_control`, a
  separate Cooling key. `04` files it under P01 (part-cooling), but
  `key-correction-inventory.md` records it `NOT-YET-BUILT` / shed-to-queue and a
  tree grep finds no implementation. Re-derive its status at claim time and
  decide whether the gate lands here (the chamber feature is inert without it)
  or is already tracked by another ticket — do not silently assume it exists.

### Authoring obligations

- **Do not start until 171's packet 54 lands.** The per-tool `for-tool` view is
  the seam this packet reads; without it a per-filament temperature would be
  declaration-only (Authoring rule 1).
- Re-derive the **owner** as well as the size (ticket 27's hazard): the hotend
  emission is the host emitter, the chamber command may belong in the emitter's
  writer with a `machine-gcode-emit` placeholder, and vitrification is
  placeholder-only. A packet that declares keys on a module that cannot read
  them is the failure this map keeps finding.
- Under Authoring rule 4, prefer the port's seams: per-layer temperature
  changes belong in the layer loop of `DefaultGCodeEmitter`, not in a module;
  the placeholders belong in `machine-gcode-emit`'s generic sweep. Do not
  reproduce canonical's `GCode::process_layer` placement verbatim if the port
  has a cleaner boundary — record the divergence with rationale.
- Every key needs at least one AC asserting a behaviour change at a non-default
  value (rule 6): a different `nozzle_temperature` changes the emitted `M104`;
  a non-zero `chamber_temperature` emits the chamber command; a non-default
  `temperature_vitrification` changes the published placeholder. Defaults must
  stay byte-identical.
- Sequence note: [139 — P42 ooze prevention](./139-author-packet-p42-ooze-prevention-refiled.md)
  consumes `nozzle_temperature`; it should author after this packet (or
  co-author the hotend read).
- Re-derive the packet number from `docs/spec_packets/` at claim time
  (`orca-feature-gaps_<NN>_`); the map's `05` entry calls it P92 but the packet
  directory number is a ledger fact.
- Apply ticket 02's parity-evidence standard — canonical function-read plus
  invariant tests; `OrcaSlicerDocumented/` is readable, not runnable.

- **Absorbs draft packet 01's residual (2026-12-02,
  [160](./160-graduate-phase2-sota-packet-reauthoring-batches.md)):** the
  exhaust/air-filtration header/footer keys `activate_air_filtration`
  (per-filament under ADR-0075), `during_print_exhaust_fan_speed`,
  `complete_print_exhaust_fan_speed` and `support_air_filtration`. They share
  the canonical `GCode::_do_export` site. Draft
  `orca-feature-gaps_01_part-cooling-fan-scale-and-cooling-keys` is
  dissolved; `git rm` it in this packet's authoring commit.

Resolved when the packet (or split pair) is authored, preflighted, and its
directory linked here.

- **Folded from [165](./165-audit-post-snapshot-upstream-additions.md) (2026-12-04):** add `chamber_minimal_temperature` (`coInts`, `{0}`, `vector_scope = tool`; canonical `GCode::_do_export` placeholder). Also note [226](./226-implement-additional-fan-template-placeholders.md) owns the 3 additional-fan placeholders (may share vector-indexed `[key[i]]` seam), and confirm whether `DIV-A` stays or revisits `activate_air_filtration_during_print` / `_on_completion` when porting dissolved packet `01`.

- **Folded from [181](./181-author-packet-cooling-fan-decision-family-and-fanmover.md) (2026-12-07, Rule 9):** canonical `GCodeWriter::set_chamber_temperature` (wait form, `M191`) brackets the wait with `M106 P2 S255` … `M106 P2 S0` when `auxiliary_fan` is on. Packet `orca-feature-gaps_62_part-cooling-fan-family-and-fan-mover` declares `auxiliary_fan` in `part-cooling.toml`; the chamber writer that lands here must read the same declaration (identical shared manifest entry) and emit the bracket.

## Answer

Authored two-file SOTA spec packet (`status: draft`):

- [`docs/spec_packets/orca-feature-gaps_66_per-filament-nozzle-chamber-temperature/packet.spec.md`](../../../spec_packets/orca-feature-gaps_66_per-filament-nozzle-chamber-temperature/packet.spec.md)
- [`docs/spec_packets/orca-feature-gaps_66_per-filament-nozzle-chamber-temperature/implementation-plan.md`](../../../spec_packets/orca-feature-gaps_66_per-filament-nozzle-chamber-temperature/implementation-plan.md)

### Scope & design summary (13 keys, zero declaration-only)

Built on the ADR-0075 seams implemented by packet [`orca-feature-gaps_54_two-tier-extruder-and-tool-config-model`](../../../spec_packets/orca-feature-gaps_54_two-tier-extruder-and-tool-config-model/packet.spec.md) (`VectorScope::Tool`, `ConfigView::for_tool`, `slicer_sdk::host::tool_count()`, `seed_registry_defaults`, `config_block_map_with_scopes`) — requiring zero new typed `ResolvedConfig` fields, zero `HOST_RUNTIME_KEYS` churn, zero WIT bump, and zero `RegionMapIR` bump:

- **Core P92 keys (3):** `nozzle_temperature` (`int`, `200`, `[0, 1500]`, `tool`), `chamber_temperature` (`int`, `0`, `[0, 1500]`, `tool`), `temperature_vitrification` (`int`, `100`, unbounded, `tool`).
- **Existing key aligned (1):** `nozzle_temperature_initial_layer` updated from `default = 215, max = 300` (unscoped) to canonical `default = 200, max = 1500, vector_scope = "tool"` so canonical defaults stay silent at the layer-2 transition (`200 == 200`) and the pre-existing `docs/15_config_keys_reference.md` deviation row is eliminated.
- **Supporting gate (1):** `activate_chamber_temp_control` (`bool`, `false`, `tool`) — verified zero tree occurrences today; required so `chamber_temperature` emission is canonically gated and not inert.
- **Folded from [165](./165-audit-post-snapshot-upstream-additions.md) (1):** `chamber_minimal_temperature` (`int`, `0`, `[0, 1500]`, `tool`; placeholder-only per canonical `PrintConfig.cpp` tooltip).
- **Absorbed from dissolved packet `orca-feature-gaps_01_part-cooling-fan-scale-and-cooling-keys` (4 + 2 retiring `DIV-A`):** `support_air_filtration` (`bool`, `true`, whole-print), `activate_air_filtration` (`bool`, `false`, `tool`), `during_print_exhaust_fan_speed` (`int`, `60`, `[0, 100]`, `tool`), `complete_print_exhaust_fan_speed` (`int`, `80`, `[0, 100]`, `tool`), plus `activate_air_filtration_during_print` and `activate_air_filtration_on_completion` (both `bool`, `true`, `tool`). Re-checking `OrcaSlicerDocumented/src/libslic3r/GCode.cpp::GCode::_do_export` and `PrintConfig.cpp` confirmed both `DIV-A` keys are live `coBools` in the slicing pipeline; under ADR-0075 there is no reason to preserve the collapse, so **`DIV-A` is retired**.
- **Folded from [181](./181-author-packet-cooling-fan-decision-family-and-fanmover.md) (1 shared):** `auxiliary_fan` (`bool`, `false`, whole-print) co-declared identically to draft packet `orca-feature-gaps_62_part-cooling-fan-family-and-fan-mover` to emit the `M106 P2 S255 ` / `M191 S<max>` / `M106 P2 S0 ` bracket in `GCodeWriter::set_chamber_temperature`.

### Seams & canonical verification

- **Hotend layer-2 transition → `DefaultGCodeEmitter::emit_instance` (`crates/slicer-gcode/src/emit.rs`):** adds `tool_extension_i64` (mirroring `tool_extension_f32`), collects `used_tools` from `rows`, tracks per-instance `second_layer_things_done` (resets automatically per object in sequential `by object` mode), and emits `GCodeCommand::Temperature { tool, celsius, wait: false }` on `summary.emitted_rows == 2` when `temp > 0 && temp != init_temp`.
- **Chamber, exhaust, and placeholders → `modules/core-modules/machine-gcode-emit/src/lib.rs`:**
  - Adds `[key[i]]` vector-indexed placeholder substitution (reusable by [226](./226-implement-additional-fan-template-placeholders.md)) built from `config.for_tool(t)` while preserving scalar `[key]` fallback and `empty_list_config_key_passes_through_verbatim`.
  - Publishes derived placeholders `temperature`, `first_layer_temperature`, `overall_chamber_temperature`, `min_vitrification_temperature`, `during_print_exhaust_fan_speed_num`, and per-toolchange `old_filament_temp` / `new_filament_temp` at `InjectionSite::FilamentChange`.
  - Computes active `used_tools` from the command stream (falling back to `0..tool_count()` only when there are no `Move` commands).
  - Uses exact canonical `GCodeWriter::set_exhaust_fan` truncation `(percent as f64 / 100.0 * 255.0) as i64` (pinned at `90% → S229` vs rounding's `S230` and `98% → S249` vs `255.5` bias's `S250`).
  - Suppresses start `M191` via existing `custom_gcode_sets_temperature(&rendered_start, 141, 191, false)`; end `M141 S0;set chamber_temperature` is emitted unconditionally when active (matching `GCode::_do_export`).
- **Rule 8 live differential:** queued as Step 6 of `implementation-plan.md` against `C:\Program Files\OrcaSlicer\orca-slicer.exe` (presets from `target/orca-vendor`) for `/swarm` closure; both paths exist on this host.

### Deferred items (Rule 9 ticket drafts returned to orchestrator for sequential numbering)

1. **`GcodeFlavor::set_temperature` canonical formatting reconciliation** (`crates/slicer-gcode/src/flavor.rs`: `S` before `T`, integer formatting, single-extruder `T` suppression, comment; pinned today by `crates/slicer-gcode/tests/gcode_flavor_dialect_tdd.rs::rrf_temperature_uses_g10_and_m116`).
2. **`single_extruder_multi_material` gating on layer-2 nozzle transition and non-prime-tower toolchange `M104`** (`GCode::process_layer` / `GCode::set_extruder`; `single_extruder_multi_material` is currently only in `ORCA_CONFIG_PADDING`, interacting with `ooze_prevention` in [139](./139-author-packet-p42-ooze-prevention-refiled.md)).
3. **`GCodeProcessorResult::filament_vitrification_temperature` preview/statistics metadata** (`GCodeProcessor::apply_config` in `OrcaSlicerDocumented/src/libslic3r/GCode/GCodeProcessor.cpp`; no `GCodeProcessor` equivalent in-tree).

Already-tracked related work: `ooze_prevention` / `idle_temperature` / `OozePrevention::_get_temp` → [139](./139-author-packet-p42-ooze-prevention-refiled.md); wipe-tower interface temperature and `wait_for_temp_on_wipe_tower` → [209](./209-reauthor-prime-tower-stack.md) (now unblocked on 173); 3 additional-fan placeholders → [226](./226-implement-additional-fan-template-placeholders.md); `part-cooling` `M106 P2` layer schedule → `orca-feature-gaps_62_part-cooling-fan-family-and-fan-mover`.

### Orchestrator commit housekeeping (not performed during concurrent authoring)

- `git rm -r docs/spec_packets/orca-feature-gaps_01_part-cooling-fan-scale-and-cooling-keys` (dissolved into packet 66).
- Update `docs/specs/orca-feature-gap/map.md`: mark `173` resolved, move `209` to unblocked, and retire `DIV-A` in `## Out of scope`.
- Assign sequential ticket numbers to the 3 Rule 9 deferral drafts above.

