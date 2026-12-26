# 139 — Author packet P42 (re-filed) — Multimaterial / Ooze prevention keys

Type: task
Status: resolved
Assignee: design-subagent
Blocked by: — (125 resolved as ADR-0075; packet 54 implemented; packet 66 drafted)
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6 + `docs/22_test_quality.md` — do not author a legacy 5-file packet (map Notes ruling 2).
Map: ../map.md

## Question

Close **P42 — Multimaterial / Ooze prevention — emitter** — 5 keys, Tier B —
once [ticket 125](125-rule-per-tool-config-model.md) (itself gated on
[ticket 126](126-overlay-resolved-field-narrowing.md)) has ruled on the
per-tool config model: `ooze_prevention`, `standby_temperature_delta`,
`preheat_time`, `preheat_steps`, and the `idle_temperature` absolute standby
value adopted by
[ticket 172](172-triage-tier-d-per-filament-keys-into-packets.md) on
2026-11-27 (`coInts`, per filament; the `OozePrevention::_get_temp` absolute
branch, with `standby_temperature_delta` applying when it is 0).
`idle_temperature` is `vector_scope = tool` under packet 54. This ticket also
consumes `nozzle_temperature` from
[ticket 173](173-author-packet-per-filament-nozzle-chamber-temperature.md); it
should author after (or co-author) that packet so the restored filament
temperature is available.

Re-filed by
[ticket 49](49-author-packet-p42-multimaterial-ooze-prevention-emitter.md):
a packet today would be 100% declaration-only (Authoring rule 1), so no packet
number was taken and no key was declared. Key membership is unchanged from
[05-asset-packet-list.md](./05-asset-packet-list.md) P42; the authoring ticket
for these keys is this one (139), not 49 — the 28→119 / 39→136 pattern.

### Canonical grounding (ticket 49's measurement, oracle `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` — re-derive the path at point of use)

All four keys are **live in canonical** (rule 3 keeps them in scope):

- `ooze_prevention` (`coBool`, default `false`): `init_ooze_prevention`
(`GCode.cpp`) enables iff set and **not** `single_extruder_multi_material`
(a P02 key absent from this tree); `OozePrevention::pre_toolchange`
parks the outgoing extruder at standby (delta branch below, else the
per-filament `idle_temperature` absolute), `post_toolchange` restores the
filament temp. `GCodeProcessor` additionally gates its preheat backtrace
on this key (see below).
- `standby_temperature_delta` (`coInt`, default `-5`, `[−max_temp,
max_temp]`): the delta applied by both ooze arms when the per-filament
`idle_temperature` entry is `0`. `idle_temperature` is Tier D deferred.
- `preheat_time` (`coFloat`, default `30.0`, `[0, 120]`) + `preheat_steps`
(`coInt`, default `1`, `[1, 10]`, dev-mode, clamped to `>= 1`): the
`GCodeProcessor` backtrace window and step count. The consumer is a
post-process pass (usage-block builder + advance-`M104` injector), gated
on `ooze_prevention && preheat_time > 0 && (is_XL_printer ||
(!single_extruder_multi_material && filament_count > 1))`.

### Tree state (ticket 49, re-derive at claim time)

- Zero occurrences of all four keys as behaviour under `crates/` /
`modules/` / `xtask/` (the sole hit is the `("ooze_prevention", "0")`
`ORCA_CONFIG_PADDING` row — rule 2, not evidence). No `ResolvedConfig`
field, no manifest row, no read site.
- The host emitter (`crates/slicer-gcode/src/emit.rs`) never emits
`Temperature` commands — only modules do (`machine-gcode-emit` start
temps) — and holds no base nozzle temperature: its only temp field is
ticket 47's unrelated `filament_flush_temp`. Canonical's standby target
derives from per-filament `nozzle_temperature` /
`nozzle_temperature_initial_layer` vectors (Tier D); the port's only
nozzle temp (`nozzle_temperature_initial_layer`) is module-manifest-side
and unreadable from the host without a seam violation.
- No `GCodeProcessor` equivalent: no usage-block builder, no backtrace
injector, no XL-printer concept, no multi-filament count source
(`filament_diameter` vectors are Tier D). `single_extruder_multi_material`
is absent (P02), so the init gate's second term is unwirable.

### Authoring obligations (same as any queue ticket)

- Use `/spec-packet-generator`; the gate is `/spec-review <packet> --preflight`.
- Apply 02's parity-evidence standard; re-derive packet number from disk per
ticket 06's rule; re-derive the owner seam per the ticket-27 lesson
(`crates/slicer-gcode` stands as tiered — emission-time — until disproven).
- Re-size under the "Packets are for complex implementation only" rule: if the
temp source exists by then and the ooze pair is declare-and-wire, implement
directly in the session instead of authoring (the ticket-42 precedent splits
the pairs if they size differently).

### Open design questions (for claim time, not now)

- **Base-temperature source for the standby arms.** Scalar host field, Tier D
vector read, or something the port already holds — decided against 125's
model, not before it. Reading the module-owned
`nozzle_temperature_initial_layer` from the host is a seam violation, not
an option.
- **`idle_temperature` interplay.** Tier D absent means the delta branch is
always taken; whether the scalar port records that as a divergence (the
DEV-169/170/171 precedent) or wires a fallback is a claim-time ruling.
- **Preheat injector scope.** Full usage-block builder vs a minimal
advance-`M104` insertion at the existing toolchange seam; the XL-gating has
no port counterpart (vendor-specific — 03-class question, do not pre-decide).
- **`single_extruder_multi_material` in the init gate.** Absent (P02); with
the default `false` the gate reduces to the bool alone — record whether that
reduction is a divergence or inert-by-default.

Resolved when all four keys are either live behind behaviour-changing decision
points with tests asserting the change at non-default values, or consciously
ruled out of scope per rule 3 with the queue count shrunk accordingly.

## Answer

Authored two-file SOTA spec packet [`orca-feature-gaps_71_multimaterial-ooze-prevention`](../../../spec_packets/orca-feature-gaps_71_multimaterial-ooze-prevention/packet.spec.md) (`status: draft`) with [`implementation-plan.md`](../../../spec_packets/orca-feature-gaps_71_multimaterial-ooze-prevention/implementation-plan.md). All 5 P42 keys are covered with **zero declaration-only keys** (Authoring Rules 1, 3, 6) and **zero `ORCA_CONFIG_PADDING` edits** (Rule 2 — confirmed `ooze_prevention` is absent from `ORCA_CONFIG_PADDING` and appears only in the `viewer_consumed` banned list of `padding_never_fabricates_viewer_consumed_keys` in `crates/slicer-gcode/src/serialize.rs`).

### Dependencies

- [`orca-feature-gaps_54_two-tier-extruder-and-tool-config-model`](../../../spec_packets/orca-feature-gaps_54_two-tier-extruder-and-tool-config-model/packet.spec.md) (`status: implemented`) — supplies `VectorScope::Tool`, `TOOL_CAPABLE_SCOPES`, `WHOLE_PRINT_ONLY_SCOPES`, `per_tool_configs_map`, and `ConfigSchemaRegistry::config_block_map_with_scopes`.
- [`orca-feature-gaps_66_per-filament-nozzle-chamber-temperature`](../../../spec_packets/orca-feature-gaps_66_per-filament-nozzle-chamber-temperature/packet.spec.md) (`status: draft`, must land first) — supplies `nozzle_temperature`, aligns `nozzle_temperature_initial_layer` to canonical `200`, adds `DefaultGCodeEmitter::tool_extension_i64`, and adds the `second_layer_things_done` loop in `DefaultGCodeEmitter::emit_instance`.

### Key resolutions (against `OrcaSlicerDocumented` & the tree)

- **Owner & registration (`HOST_RUNTIME_KEYS` + `crates/slicer-gcode`):** all 5 keys (`ooze_prevention`, `standby_temperature_delta`, `preheat_time`, `preheat_steps`, `idle_temperature`) register in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`) and `docs/config/host-keys.toml` (locked by `host_keys_doc_lock_tdd`), matching ticket 139's tiered owner (`crates/slicer-gcode`) without `ModuleDefaultForHostKey` warnings, WIT changes, or `RegionMapIR` bumps.
- **No usage-block builder needed:** inspecting `OrcaSlicerDocumented/src/libslic3r/GCode/GCodeProcessor.cpp` `GCodeProcessor::post_process` confirmed that `m_filament_blocks` / `m_extruder_blocks` serve Bambu's separate `m_enable_pre_heating` / `NOZZLE_CHANGE_*` pipeline, **not** `ooze_prevention` / `preheat_time` / `preheat_steps`. The P42 preheat backtrace is simply `ExportLines::insert_lines` + `process_line_T`, which maps cleanly onto `crates/slicer-gcode/src/ooze.rs` using the existing `estimate_print_with_elapsed` (`crates/slicer-gcode/src/estimator.rs`) cumulative timeline (spliced before `inject_m73` with `elapsed` kept 1:1 synced).
- **Rule 4 bugfix divergence (recorded in packet 71):** canonical `OozePrevention::post_toolchange` (`GCode.cpp`) checks only `standby_temperature_delta.value != 0`, so setting `standby_temperature_delta = 0` with a non-zero `idle_temperature` cools the nozzle in `pre_toolchange` and never restores it on return. Packet 71 checks `standby_delta != 0 || idle_incoming != 0` so an `idle_temperature`-parked tool is always restored with blocking `wait: true`.
- **Safety clamp on delta arm:** `(base + standby_delta).max(0)` avoids unsigned wraparound when a negative `standby_temperature_delta` exceeds `base`.
- **Layer-2 inactive-extruder skip:** extends packet 66's `second_layer_things_done` loop in `DefaultGCodeEmitter::emit_instance` to skip tools `!= state.current_tool` when `ooze_prevention` is `true` (matching `GCode::process_layer`).
- **Rule 8 live differential:** specified in packet 71 `implementation-plan.md` Step 5 (cases D1–D7 against `C:\Program Files\OrcaSlicer\orca-slicer.exe` using `target/orca-vendor` presets); executed at `/swarm` closure, not during authoring.
- **Rule 9 deferral drafts (returned to orchestrator for sequential numbering):**
  1. `single_extruder_multi_material` gating (shared with packet 66 / ticket 119).
  2. `printer_notes` / `is_XL_printer` / `M104.1` dual-cache preheat command.
  3. `physical_extruder_map` tool-number remapping in `GCodeProcessor` preheat (distinct from ADR-0075 `filament_map`).
  4. `GCode::_print_first_layer_extruder_temperatures` at `InjectionSite::PrintStart` (including non-initial extruder standby drop).
  5. Re-confirmation of packet 66's existing `GcodeFlavor::set_temperature` formatting deferral (`crates/slicer-gcode/src/flavor.rs`).

