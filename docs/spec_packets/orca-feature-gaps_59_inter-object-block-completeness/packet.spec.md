---
packet: orca-feature-gaps_59_inter-object-block-completeness
status: implemented
---

# Complete the by-object inter-object block

## Goal

Under `print_sequence = "by object"`, every inter-object transition after the
first instance emits canonical `GCode::_do_export`'s full `finished_objects > 0`
block. That means a lift to the running max printed Z plus the incoming tool's
`z_hop`, a boundary retract at the configured per-tool `retraction_length` /
`retraction_speed`, the first-layer bed and nozzle temperatures (`wait = false`,
with canonical's de-dupe and template suppression), and the resolved
`printing_by_object_gcode` with `current_object_idx`. The `support_object_skip_flush`
M624 mask is deferred to a filed ticket.

## Why

Packet
[`orca-feature-gaps_58_by-object-emission`](../orca-feature-gaps_58_by-object-emission/packet.spec.md)
(`implemented`) ships the transition as a skeleton. Its divergence 3 names
ticket
[199](../../specs/orca-feature-gap/issues/199-inter-object-block-completeness.md)
as the carrier for everything that skeleton leaves out:

- a named `INTER_OBJECT_LIFT_MM = 5.0` constant instead of `z_hop`;
- a boundary retract that hardcodes `speed: 2400.0` and reads the toolchange-twin
  `retract_length` (2.0 by default) instead of `retraction_length` (0.8);
- no temperatures;
- no `printing_by_object_gcode`.

The installed OrcaSlicer measures all of these
(§ Rule 8 evidence below). `DEV-103` still lists `printing_by_object_gcode` as
unreachable, but packet 58 made it reachable.

This is one slice because every producer sits on the same transition. The
emitter owns the motion half (lift, retract). `machine-gcode-emit` owns the
template half, which is the closed custom-G-code registry (ADR-0050) plus
canonical's temperature writers. Splitting them would leave a transition that is
half canonical on either side.

## Scope

- In:
  - `DefaultGCodeEmitter::emit_inter_object_block` (`crates/slicer-gcode/src/emit.rs`):
    - The lift becomes `state.max_printed_z + z_hop(incoming tool)`, and
      `INTER_OBJECT_LIFT_MM` is deleted.
    - The same-tool boundary retract reads the per-tool `retraction_length` and
      `retraction_speed × 60`.
    - New private helpers resolve a per-tool `path-optimization-default` key
      through `tool_configs` → `resolved_config.extensions` → canonical default.
  - A plumbing test proving `tool_config:<idx>:z_hop` and
    `tool_config:<idx>:retraction_speed` reach
    `tool_configs[idx].extensions` on the production resolver.
  - `machine-gcode-emit`:
    - A twelfth registry entry, `printing_by_object_gcode` →
      `InjectionSite::ByObjectTransition`, spliced immediately before every
      `;OBJECT:` marker after the first.
    - `current_object_idx` bound at every site, as canonical's persistent parser
      state.
    - Canonical's boundary bed temperature (`M140`, writer-state de-dupe) and
      nozzle temperature (`M104` / `G10`, single- vs multi-extruder spelling).
    - `custom_gcode_sets_temperature` suppression.
    - New manifest keys `printing_by_object_gcode` (string, empty) and
      `gcode_flavor` (string, host-owned, no module default).
  - Docs:
    - docs/03, docs/15 (prose and regenerated table) and docs/01.
    - An amendment to `DEV-103`.
    - Amendments to ADR-0050 (the closed registry now holds twelve points and
      `printing_by_object_gcode` is reachable) and ADR-0051 (`;OBJECT:` gains a
      consumer).
  - Filing the Rule 9 follow-up tickets in the plan.
  - The Rule 8 live differential, pasted into ticket 199's Answer at closure.
- Out:
  - **The M624 `support_object_skip_flush` mask.** Its prerequisites are absent;
    see Design notes and plan § Rule 9 follow-up F1.
  - **Multi-extruder temperature fan-out** (canonical emits `M104` for every used
    extruder at that filament's own temperature, with `single_extruder_multi_material`
    gating): F2. Standby and idle temperatures: ticket
    [139](../../specs/orca-feature-gap/issues/139-author-packet-p42-ooze-prevention-refiled.md).
  - **`bed_temperature_formula`, bed-type plate temperatures and the second-layer
    bed/nozzle transition**: ticket
    [138](../../specs/orca-feature-gap/issues/138-author-packet-p38-bed-temperature-selection-refiled.md).
  - **The second Z lift canonical's `travel_to` adds to the boundary travel**
    (measured `Z20.8` then `Z21.6`): investigated at implementation, F3 if out of
    scope.
  - **The boundary toolchange `retract_for_toolchange` / `unretract` pair**: F4.
    The ordering problem is in Design notes.
  - **The prime-tower toolchange retract sites in `emit_instance`.** Both
    hardcode `speed: 2400.0`; their comments name "packet 58 tool-rotation
    scheduling contract follow-up (i)", not 199. Draft packet
    `orca-feature-gaps_22_retraction-toolchange-restart-lift-emitter` already
    owns them and changes their length key to `retract_length_toolchange`.
  - **Boundary wipe and firmware-retract mode at the boundary**: draft packet
    `orca-feature-gaps_23_retraction-wipe-travel-firmware-emitter`.
  - The cooling-buffer fan reset (`M106 S0`) after the transition: ticket
    [200](../../specs/orca-feature-gap/issues/200-per-instance-cooling-layer-time.md).
  - `print_sequence` / `has_wipe_tower` template conditionals: ticket
    [201](../../specs/orca-feature-gap/issues/201-by-object-template-conditionals.md).
  - Per-object skirt offset: ticket
    [197](../../specs/orca-feature-gap/issues/197-compute-object-skirt-offset-in-sequential-validator.md).
  - Per-object extruder: ticket
    [198](../../specs/orca-feature-gap/issues/198-implement-per-object-extruder-assignment.md).
  - The retract/unretract `F` unit defect: ticket
    [191](../../specs/orca-feature-gap/issues/191-fix-retract-unretract-feedrate-units.md).
    Its interaction with this packet is pinned in Design notes.

## Depends on

- `orca-feature-gaps_58_by-object-emission` (`implemented`, 2026-12-01). It
  supplies the by-object driver in `DefaultGCodeEmitter::emit_gcode_for`,
  `emit_inter_object_block`, `EmitState::max_printed_z`, and the
  `;OBJECT:<id>` marker this packet's module splice keys on. No wait.

## Design notes

<!-- snippet: parity-evidence -->
Parity evidence, per key: cite the canonical consumer (file + function) and describe its behaviour. Pin behaviour with invariant or property tests, or with ported `OrcaSlicerDocumented/tests/fff_print/` assertions (porting header per `docs/ORCASLICER_ATTRIBUTION.md`), never golden G-code. A plumbing key needs the canonical default plus a test that the value reaches its consumer. Behaviour that cannot be verified goes to the human first; only with their sign-off file a `docs/DEVIATION_LOG.md` row.

**Canonical block, re-read from the oracle on 2026-12-01.** In `GCode::_do_export`
(`src/libslic3r/GCode.cpp`), the by-object loop does the following for
`finished_objects > 0`:

1. `set_extruder(..., by_object = true)` when `m_writer.need_toolchange`, else
   `retract()`.
2. `m_writer.travel_to_z(m_max_layer_z + z_hop.get_at(incoming filament))`.
3. `travel_to(Point(0, 0))` (packet 58: the placed bbox centre).
4. `placeholder_parser().set("current_object_idx", int(finished_objects))`.
5. `placeholder_parser_process("printing_by_object_gcode", ...)`.
6. `_print_first_layer_bed_temperature(file, print, <resolved template>, initial_extruder_id, false)`.
7. `_print_first_layer_extruder_temperatures(..., false)`.
8. `file.writeln(<resolved template>)`.

So the order is retract-or-toolchange, lift, travel, bed, nozzle, template. The
template is resolved *before* the temperatures because the suppression scan reads
the resolved text.

**Who emits what.** The emitter keeps the motion half. It already owns the
retract, toolchange, lift and travel, and it holds `tool_configs`. The module
owns the template half. ADR-0050 § 4 makes `INJECTION_POINTS` the only place a
custom-G-code point may live ("Extend, never fork"), and the suppression scan
must read the module-resolved template. The two meet at the existing PnP-only
`;OBJECT:<id>` marker. The emitter pushes it at the start of every non-empty
instance. The module splices bed, nozzle and template **immediately before** each
marker **after the first**, then re-emits the marker. The splice therefore lands
after the transition's travel and before the incoming instance's first command,
in canonical's position.

This is a host-side split of one canonical block. It was chosen over resolving
the template host-side in the emitter, because that would fork the placeholder
engine ADR-0050 § 3 keeps private to the module.

**Lift (emitter).** The lift target is `z = state.max_printed_z + z_hop_for_tool(next_first_tool)`.
`m_max_layer_z` is the running max over everything printed so far (packet 58
divergence 3; `EmitState::max_printed_z` already carries it). The hop belongs to
the **incoming** tool, matching canonical's `get_at(get_filament_config_index(initial_extruder_id))`.

`z_hop` is declared only by `path-optimization-default`
(`modules/core-modules/path-optimization-default/path-optimization-default.toml`:
float, default 0.4, 0–5). Canonical has `ConfigOptionFloats`, default `{0.4}`, and
the same range. A module key reaches the emitter through
`ResolvedConfig::extensions`, the same path the emitter's `flush_into_*` read
uses. Per-tool values reach it through `DefaultGCodeEmitter::tool_configs`, which
is `run_slice_shared`'s `per_tool_configs_map` from `resolve_runtime_scopes`
(`crates/slicer-runtime/src/run.rs`, `ConfigScope::Tool`).

Resolution order: `tool_configs.get(&tool)` → `extensions["z_hop"]`, else
`resolved_config.extensions["z_hop"]`, else the canonical default `0.4`. Only
`ConfigValue::Float` is read, mirroring `path-optimization-default`'s
`Module::from_config`.

Plan Step 1 proves the per-tool half reaches `tool_configs[idx].extensions` on the
production resolver before the emitter relies on it. If it does not, the plan
states the fallback: a host-owned `z_hop` row.

**Boundary retract (emitter).** Canonical `GCode::retract()` uses the live
filament's retraction length and speed. The same-tool arm now builds:

```text
Retract {
    length: retraction_length_for_tool(current_tool),
    speed: retraction_speed_for_tool(current_tool) * 60.0,
    mode: Gcode,
}
```

The helpers use the same resolution order as `z_hop`, with defaults
`retraction_length` 0.8 and `retraction_speed` 30.0 mm/s (the manifest defaults
and `path-optimization-default`'s `DEFAULT_RETRACTION_*`).

The length change is in scope because it is the same canonical call. Today's
`retract_length_for_tool` reads the typed `ResolvedConfig::retract_length`, which
is wipe-tower's toolchange-length twin (default 2.0; see
`docs/specs/orca-feature-gap/issues/key-correction-inventory.md`). The measured
OrcaSlicer boundary retracts 0.8 in total. `retract_length_for_tool` itself is
unchanged because its other callers are the toolchange sites packet 22 owns.

**`F` units and ticket 191.** `GCodeCommand::Retract.speed` is written verbatim
as the `F` word (`DefaultGCodeSerializer::serialize_commands_chunk`'s `Retract`
arm). The emitter's synthesized retracts therefore carry mm/min (the existing
`2400.0`). The boundary retract follows that convention: `30 mm/s → F1800`, which
is the measured canonical value.

Ticket 191 will change the IR unit. It must migrate this site together with the
two prime-tower sites. AC-7 pins the serialized `F1800`, so a 191 change that
forgets this site goes red.

**Template site (module).** Add `InjectionSite::ByObjectTransition` and a twelfth
`INJECTION_POINTS` entry `printing_by_object_gcode`. Declare it in the manifest
as follows (canonical `PrintConfig.cpp`: `coString`, empty default, `multiline`,
`comAdvanced`, label "Between Object G-code"):

```toml
type = "string"
default = ""
advanced = true
display = "Between Object G-code"
group = "Machine G-code"
```

`multiline` has no manifest attribute, and the sibling template keys omit it.

The forward walk in `run_gcode_postprocess` counts `GCodeCommand::Raw` texts that
start with `;OBJECT:`. On the second and every later marker it does three things,
in order:

1. Resolves the template through `site_lookup` / `substitute_placeholders`.
   Unresolved keys go to the aggregated warning like every other site.
2. Emits the automatic bed and nozzle commands (below).
3. Pushes the resolved template, unless it is blank (the existing
   empty/whitespace rule).

It then re-emits the marker. By-layer streams carry no marker, and a
single-object print takes the by-layer driver (`by_object_driver_active`
requires `objects.len() > 1`), so it carries zero markers and the site never
fires either.

**`current_object_idx`.** Canonical sets it to `0` once at export start
(`GCode::_do_export`) and to `int(finished_objects)` at each transition. It is
persistent parser state, so every later template sees the latest value. The port
binds it at **every** site with a canonical walk value:

- `0` before the second marker, including `machine_start_gcode`;
- `k` from the marker of the (k+1)-th emitted instance onward, including that
  instance's layer and toolchange sites and `machine_end_gcode`.

Degenerate instances emit no marker, so they are not counted. This matches
canonical's `continue`-before-`++finished_objects`.

This deliberately widens the brief's "the site's dynamic lookup". A per-site
binding would leave `[current_object_idx]` verbatim in `layer_change_gcode`,
where canonical renders it.

**Nozzle temperature (module).** Canonical `_print_first_layer_extruder_temperatures`
works as follows:

- When the resolved template sets the nozzle (`custom_gcode_sets_temperature(gcode, 104, 109, include_g10 = flavor == RepRapFirmware)`),
  nothing is written and only writer state changes. The port tracks no nozzle
  state, so this means nothing is emitted.
- Otherwise it writes `GCodeWriter::set_temperature(temp, wait = false, tool)`
  when `temp > 0`. There is no de-dupe.

`GCodeWriter::set_temperature(temp, wait, tool)` forces `tool = -1` unless
`multiple_extruders` (`max used extruder id > 0`). The flavour-specific text
(`GCodeWriter::set_temperature(temperature, flavor, wait, tool, comment)`) is:

| Flavour | Single extruder | Multiple extruders |
| --- | --- | --- |
| non-RRF | `M104 S<t> ; set nozzle temperature` | `M104 S<t> T<n> ; set nozzle temperature` |
| RepRapFirmware | `G10 S<t> ; set nozzle temperature` | `G10 S<t> P<n> ; set nozzle temperature` |

The module emits exactly that text as `GCodeCommand::Raw`. It does **not** use
`GCodeCommand::Temperature`: `GcodeFlavor::set_temperature`
(`crates/slicer-gcode/src/flavor.rs`) always prints `T`/`P` and puts `T` before
`S`, and changing that shared helper is out of scope.

- `t` is `nozzle_temperature_initial_layer`, the module's existing scalar `int`.
- "Multiple extruders" is a pre-scan of the input stream for any
  `GCodeCommand::ToolChange` with `from > 0 || to > 0`. This is the port's
  analogue of canonical's max-used-id test, and the same pre-scan shape as the
  existing time-lapse `multi_tool` gate.
- `n` is the tool live at the marker: the `to` of the last `ToolChange` walked,
  initially `0`. The boundary `ToolChange` precedes the marker, so `n` is the
  incoming tool. Per ADR-0050 § 5, `n` is a tool index, not a filament id.

`single_extruder_multi_material` has no port occurrence outside the serializer's
padding notes, so the SEMM arm is not modelled (F2).

**Bed temperature (module).** Canonical `_print_first_layer_bed_temperature`
always calls `m_writer.set_bed_temperature(bed_temp, wait)`, and so always syncs
writer state. It writes the result only when the template has no line-leading
`M140`/`M190`. The template's parsed `S` is **not** used, because the code is
inside `#if 0`. `GCodeWriter::set_bed_temperature` returns `""` when
`temperature == m_last_bed_temperature` (with `wait = false`).

Writer state has three producers:

1. The start sync, `_print_first_layer_bed_temperature(..., machine_start_gcode, ..., true)`.
   `GCode::_do_export` calls it only when `gcode_flavor != gcfKlipper`. Under
   Klipper the state stays at the `GCodeWriter` constructor value `0`.
2. The per-object second-layer transition in `GCode::process_layer` (the
   `!first_layer && !m_second_layer_things_done` block), which sets the
   other-layers bed temperature. `m_second_layer_things_done` resets per object.
3. The boundary itself.

The port has one bed key (`bed_temperature_initial_layer_single`) and no
other-layers bed key (ticket 138). The module therefore keeps
`last_bed_temperature: i64`:

- After `PrintStart` it is `0` under `gcode_flavor == "klipper"`, else
  `bed_temperature_initial_layer_single`. The start template is not parsed.
- It becomes `bed_temperature_initial_layer_single` at the second `;LAYER_CHANGE`
  after any `;OBJECT:` marker. This stands in for canonical's second-layer
  transition under the single-key model, where other-layers = initial-layer.
- At a boundary:
  - If the resolved template matches `M140`/`M190`, set the state to the
    computed value and emit nothing.
  - Else if the state differs, emit `M140 S<bed> ; set bed temperature` and set
    the state.
  - Else emit nothing.

In every port-representable configuration this leaves the boundary `M140`
present only under Klipper, and only when no earlier instance printed two layers.
That is the measured shape: no `M140` at the A1 boundary.

Rejected: parsing `M140`/`M190 S` out of the resolved `machine_start_gcode` as
the de-dupe baseline. The oracle's `#if 0` shows canonical never adopts template
values into writer state.

**`custom_gcode_sets_temperature` port (module-private fn).** It scans every line
of the resolved template:

- Skip leading spaces and tabs.
- A line starting `M<int>` with `<int>` ∈ {set, wait} counts, whether or not an
  `S` follows.
- A line starting `G10` counts only when `include_g10` is set **and** an `S<int>`
  parses.
- `;`-led lines, lowercase letters and other codes (`M1040`) do not count.

It returns whether any line counted. It is case-sensitive and line-leading only.
It is cited by function name in the code comment. The parsed value is unused for
bed (`#if 0`) and has no port consumer for nozzle (no writer state).

**`gcode_flavor` in the module.** It is a `HOST_RUNTIME_KEYS` row (`string`, no
default) and `assemble_registry` (`crates/slicer-config/src/lib.rs`) lets a module
co-declare a host key. The manifest declares `type = "string"` with **no
`default`**: a module default would trigger `RegistryWarning::ModuleDefaultForHostKey`
and would never win anyway. `printable_area` in `wipe-tower.toml` is the no-default
precedent.

An absent value means Marlin, matching `run_slice_shared`'s fallback. Only
`"klipper"` (bed start-sync gate) and `"reprapfirmware"` (`G10` spelling,
`include_g10`) change behaviour. The guest does not depend on `slicer-gcode`, so
it matches these strings itself.

**Marker contract.** `;OBJECT:<id>` now has a consumer outside `slicer-gcode`. Per
ADR-0051 obligation 2, the ADR's consumer table gains a row in the same commit as
the consumer. The producer stays `DefaultGCodeEmitter::emit_gcode_for`'s by-object
driver. The module does not emit the marker; it splices before it.

**Toolchange arm ordering (F4, not built).** The port's boundary `ToolChange` is
bare, and the module splices `filament_end_gcode` and `change_filament_gcode`
immediately before every `ToolChange`. The filing read for ticket
[206](../../specs/orca-feature-gap/issues/206-by-object-boundary-toolchange-retract-pair.md)
finds canonical `GCode::set_extruder` emitting `retract(true, false)` before the
object-change labels and the `filament_end_gcode` block, so an emitter-side
`Retract` pushed before the boundary `ToolChange` lands on the observed canonical
side of the interleaving. The matching unretract is **not** inside
`set_extruder`; ticket 206 re-derives its site before choosing an order. This
packet does not build the pair.

**Recorded divergences (packet-local; no new DEV row).**

1. **Nozzle temperature is the scalar-global
   `nozzle_temperature_initial_layer`.** Only the incoming tool gets a command.
   Canonical (non-SEMM) writes every used extruder at its own per-filament value.
   Carrier: F2 (fan-out and SEMM), ticket 139 (standby/idle).
2. **Bed state uses the single-key model.** The port has no other-layers bed key
   and no formula. Carrier: ticket 138.
3. **One lift, not two** (measured, § Rule 8 evidence). Disposition at Step 6,
   with carrier F3 if not built.
4. **No boundary wipe; mode is always `RetractMode::Gcode`.** Carrier: packet
   `orca-feature-gaps_23_retraction-wipe-travel-firmware-emitter`.
5. **No M624 mask and no BBL label-object block** (`; stop printing object`,
   `M625`). Carrier: F1.
6. **IMEX heater remapping.** `slicer_ir::imex::apply_imex_to_gcode` runs inside
   the emitter before this module, so it does not see module-inserted
   temperatures. By-object × IMEX output: unmeasured.

<!-- snippet: wasm-staleness -->
- Feeds guest WASM: run `cargo xtask build-guests --check` after edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness).

<!-- snippet: orca-delegation -->
## OrcaSlicer references

Read `OrcaSlicerDocumented/` through a subagent. Cite by function name, never line number.

- `src/libslic3r/GCode.cpp`:
  - `GCode::_do_export`: the by-object `finished_objects > 0` block, the
    export-start `current_object_idx = 0`, and the Klipper-gated start
    temperature calls.
  - `GCode::_print_first_layer_bed_temperature`, including its `#if 0`.
  - `GCode::_print_first_layer_extruder_temperatures`.
  - `custom_gcode_sets_temperature` (anonymous namespace).
  - `GCode::process_layer`'s second-layer temperature transition.
  - `GCode::set_extruder`: F4 only, not read here.
- `src/libslic3r/GCodeWriter.cpp`:
  - `GCodeWriter::set_temperature`, both overloads: the `tool = -1` rule and the
    `S` before `T` / `P` spelling.
  - `GCodeWriter::set_bed_temperature`: equality de-dupe.
  - `GCodeWriter::set_extruders`: `multiple_extruders` = max id > 0.
- `src/libslic3r/PrintConfig.cpp`: `printing_by_object_gcode` (coString, empty,
  multiline, comAdvanced) and `current_object_idx` (coInt, "zero-based").

### Rule 8 evidence already measured (2026-12-01, user-run; reproduce, do not hardcode)

The user ran the installed `orca-slicer.exe` on
`target/scratch/orca-diff-58/two_cubes.3mf` with the A1 preset:

```text
--print-sequence "by object" --arrange=0 --z-hop 0.8
--printing-by-object-gcode "M117 obj [current_object_idx]"
```

The run exited 0. Output: `target/scratch/orca-diff-199/out/two/plate_1.gcode`,
with `; max_z_height: 20.00` and `; total layer number: 200`. The boundary was:

```gcode
G1 E-.63661 F1800
; WIPE_START
G1 F12000
G1 X1.093 Y.323 E-.16339
; WIPE_END
G1 Z20.8 F42000
M204 S10000
; stop printing object, unique label id: 8
M625
G1 Z21.6 F42000
G1 X110 Y10 Z21.6 F42000
M104 S220 ; set nozzle temperature
M117 obj 1
M106 S0
; CHANGE_LAYER
; Z_HEIGHT: 0.2
```

What this measures:

- The retract is `F1800` (30 mm/s), and retract plus wipe total 0.8 mm.
- The first lift is `max_layer_z + z_hop` = 20.8.
- There is a **second** lift to 21.6 from `travel_to`'s lift path.
- The XY target is the placed bbox centre.
- The nozzle command is `M104` with no `T`, plus the writer comment.
- The template resolves with `current_object_idx = 1`.
- There is **no `M140`**. The start state already equals the bed temperature,
  so the de-dupe suppresses it.
- The fan-off belongs to ticket 200.

The port's block is expected to match the retract `F`, the first lift, the
travel, the nozzle line and the template line. It differs on the wipe split
(divergence 4), the label block and `M625` (divergence 5), and the second lift
(divergence 3).

## Acceptance criteria

Module fixtures live in a new
`modules/core-modules/machine-gcode-emit/tests/by_object_transition_tdd.rs`. It is
auto-discovered as its own test binary; the package is `machine-gcode-emit`, and
its only feature (`property_testing`) does not gate this file. Fixtures are
hand-built `GCodeCommand` streams run through `MachineGcodeEmit::run_gcode_postprocess`.

Emitter fixtures extend `crates/slicer-gcode/tests/by_object_emission_tdd.rs`.
The plumbing test is a new `crates/slicer-runtime/tests/integration/by_object_tool_keys_tdd.rs`,
registered in `tests/integration/main.rs`. The e2e test extends
`crates/slicer-runtime/tests/e2e/by_object_emission_e2e_tdd.rs`.

Every test comment cites the canonical function its expected value is derived
from. No golden G-code.

- **AC-1** `machine-gcode-emit.toml` declares:
  - `printing_by_object_gcode`: `type = "string"`, `default = ""`,
    `advanced = true`, `display = "Between Object G-code"`.
  - `gcode_flavor`: `type = "string"` with no `default` key.

  The parse is with the `toml` dev-dependency.
  `cargo test -p machine-gcode-emit --test by_object_transition_tdd -- manifest_declares_by_object_keys`
- **AC-2** Placement and order. The input stream has:
  - two instances, each opening with `Raw(";OBJECT:a")` / `Raw(";OBJECT:b")`
    and one `;LAYER_CHANGE` / `;Z:` / `;HEIGHT:` triple;
  - a lift `Move` and a travel `Move` before `;OBJECT:b`.

  The config is `printing_by_object_gcode = "M117 obj [current_object_idx]"`,
  `nozzle_temperature_initial_layer = 215` and no `gcode_flavor`. The output
  contains, contiguously and immediately before the re-emitted `;OBJECT:b` and
  after the travel `Move`: `Raw("M104 S215 ; set nozzle temperature")` then
  `Raw("M117 obj 1")`. Nothing is spliced before `;OBJECT:a`. An empty
  `printing_by_object_gcode` still emits the `M104` line and no blank `Raw`.
  `cargo test -p machine-gcode-emit --test by_object_transition_tdd -- transition_splices_before_incoming_marker`
- **AC-3** `current_object_idx` is canonical persistent state. With three
  single-layer instances:
  - the by-object template renders `obj 1` then `obj 2`;
  - `layer_change_gcode = "L[current_object_idx]"` renders `L0`, `L1`, `L2` in
    instance order;
  - `machine_start_gcode` containing `[current_object_idx]` renders `0`;
  - `machine_end_gcode` renders `2`.

  `cargo test -p machine-gcode-emit --test by_object_transition_tdd -- current_object_idx_is_persistent`
- **AC-4** Nozzle spelling (`GCodeWriter::set_temperature`). On the AC-2 stream:
  - absent flavour, no tool > 0 → `M104 S215 ; set nozzle temperature`;
  - `gcode_flavor = "reprapfirmware"` → `G10 S215 ; set nozzle temperature`.

  With a boundary `ToolChange { from: 0, to: 1, .. }` before `;OBJECT:b`:
  - absent flavour → `M104 S215 T1 ; set nozzle temperature`;
  - RRF → `G10 S215 P1 ; set nozzle temperature`.

  With `nozzle_temperature_initial_layer = 0`, no nozzle line.
  `cargo test -p machine-gcode-emit --test by_object_transition_tdd -- nozzle_temperature_spelling`
- **AC-5** Bed writer state (`_print_first_layer_bed_temperature` +
  `GCodeWriter::set_bed_temperature`). Config: `gcode_flavor = "klipper"`,
  `bed_temperature_initial_layer_single = 60`, three single-layer instances.
  Exactly one `Raw("M140 S60 ; set bed temperature")` is emitted. It sits at the
  first transition, before that transition's `M104` line. The second transition
  carries none (de-dupe).
  `cargo test -p machine-gcode-emit --test by_object_transition_tdd -- klipper_bed_temperature_emits_once`
- **AC-6** Emitter lift is the running max plus the incoming tool's `z_hop`
  (`GCode::_do_export`). The fixture is `transition_rows`: running max 0.6,
  global `extensions["z_hop"] = 0.8`, and `tool_configs[1].extensions["z_hop"] = 1.5`.
  - Same-tool (tool 0) lift is `0.6 + 0.8`.
  - Toolchange-to-tool-1 lift is `0.6 + 1.5`, not `0.6 + 0.8`.
  - With no `z_hop` anywhere, the lift is `0.6 + 0.4`.

  All within 1e-6, and no Z-only `Move` reaches `5.6`.
  `cargo test -p slicer-gcode --test by_object_emission_tdd -- inter_object_lift_uses_incoming_tool_z_hop`
- **AC-7** Boundary retract (`GCode::retract`). With `extensions["retraction_length"] = 0.6`
  and `extensions["retraction_speed"] = 45.0`, the same-tool block's `Retract` is
  `{ length: 0.6, speed: 2700.0, mode: Gcode }`. With
  `tool_configs[0].extensions["retraction_speed"] = 20.0`, the speed is `1200.0`.
  With neither set, it is `{ 0.8, 1800.0 }`. `DefaultGCodeSerializer` renders the
  fallback retract with `F1800`.
  `cargo test -p slicer-gcode --test by_object_emission_tdd -- boundary_retract_uses_retraction_keys`
- **AC-8** Plumbing. `prepare_prepass_context` is given `tool_config:1:z_hop = 1.5`
  and `tool_config:1:retraction_speed = 20.0`. Its `PrepassContext.tool_configs[&1].extensions`
  holds `"z_hop" → Float(1.5)` and `"retraction_speed" → Float(20.0)`, and
  `default_resolved_config.extensions["z_hop"]` is `Float(0.4)` (registry seed).
  `cargo test -p slicer-runtime --test integration -- by_object_tool_keys`
- **AC-9** End to end, on the two-cube by-object fixture with
  `printing_by_object_gcode = "M117 obj [current_object_idx]"` and `z_hop = 0.8`:
  - the G-code holds exactly one `M117 obj 1` line, after the boundary XY travel
    and before `;OBJECT:cube#1`;
  - the line directly before it is `M104 S215 ; set nozzle temperature`;
  - no `M140` line occurs anywhere;
  - the boundary Z-only travel's `Z` equals the max `;Z:` before the marker plus
    0.8 (±1e-3);
  - the boundary `G1 E-` retract carries `F1800`.

  The same scene under `"by layer"` has no `M117 obj` line.
  `cargo test -p slicer-runtime --test e2e -- by_object_transition`
- **AC-10** Integrated parity holds on the new branch.
  `integrated_parity_machine_gcode_emit`'s stream gains two `;OBJECT:` markers and
  its config gains `printing_by_object_gcode`. The WASM and integrated outputs
  stay identical.
  `cargo test -p slicer-runtime --test contract -- integrated_parity_machine_gcode_emit`
- **AC-N1** Nozzle suppression (`custom_gcode_sets_temperature`).
  - These templates emit **no** automatic nozzle line:
    - `M109 S230` (absent flavour);
    - `  M104 S230` (leading spaces);
    - `M104` with no `S` (an M-code counts without `S`);
    - RRF with `G10 S230`.
    In each case the template text itself is emitted.
  - These templates **keep** the automatic line:
    - `; M104 S230` (comment-led);
    - `M1040 S1`;
    - RRF with `G10 P0` (no `S`);
    - absent flavour with `G10 S230`.

  `cargo test -p machine-gcode-emit --test by_object_transition_tdd -- nozzle_suppression_matches_canonical_scan`
- **AC-N2** Bed de-dupe controls. No `M140` is emitted in any of:
  - an absent flavour with single-layer instances (the start sync);
  - Klipper where the first instance has two `;LAYER_CHANGE`s (second-layer
    state);
  - Klipper with single-layer instances and a by-object template `M190 S70`.

  In the template case, `M190 S70` itself is emitted and the automatic `M140`
  is suppressed at every transition. The state-sync value is not observable from
  a static template without conditionals (ticket 201), so this AC does not claim
  a 60-vs-70 distinction.
  `cargo test -p machine-gcode-emit --test by_object_transition_tdd -- bed_dedupe_and_suppression`
- **AC-N3** No transition outside by-object boundaries. Two streams are run with
  `printing_by_object_gcode = "M117 obj [current_object_idx]"`: one with no
  `;OBJECT:` marker, and one with exactly one. Neither output contains a `Raw`
  starting with `M104`, `G10`, `M140` or `M117 obj`. Their `Raw` count equals the
  input `Raw` count plus the configured start, end and layer templates only.
  `[current_object_idx]` in `layer_change_gcode` renders `0` throughout.
  `cargo test -p machine-gcode-emit --test by_object_transition_tdd -- no_transition_without_second_marker`
- **AC-N4** Unresolved placeholders. `printing_by_object_gcode = "M117 [no_such_key]"`
  emits `M117 [no_such_key]` verbatim and returns `Ok`. The single aggregated
  warning names `printing_by_object_gcode (ByObjectTransition)`.
  `cargo test -p machine-gcode-emit --test by_object_transition_tdd -- unresolved_by_object_placeholder_warns`

## Verification

Capture every `cargo test` run with `2>&1 | tee target/test-output.log` and
confirm a non-zero pass count (`rg 'test result: ok\. [1-9]' target/test-output.log`),
per AGENTS.md § Test Discipline.

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-fmt`
- `cargo xtask check-test-quality --report` (no new findings in touched files)
- `cargo xtask gen-config-docs --check` (exit 0 after regeneration)
- `cargo xtask check-deviations --check` (exit 0; regenerates doc 07 and doc 15 tables)
- `cargo xtask build-guests --check` (exit 0)
- `cargo test -p machine-gcode-emit --test by_object_transition_tdd`
- `cargo test -p machine-gcode-emit --test machine_gcode_emit_tdd` (existing sites unchanged)
- `cargo test -p slicer-gcode --test by_object_emission_tdd`
- `cargo test -p slicer-runtime --test integration -- by_object_tool_keys`
- `cargo test -p slicer-runtime --test integration -- machine_start_end_gcode_emission`
- `cargo test -p slicer-runtime --test e2e -- by_object`
- `cargo test -p slicer-runtime --test e2e -- slice_end_to_end` (by-layer regression)
- `cargo test -p slicer-runtime --test contract -- integrated_parity_machine_gcode_emit`
- The Rule 8 differential table (plan § Rule 8) is pasted into ticket 199's Answer.

## Docs impact

- `docs/03_wit_and_manifest.md` § "Machine start / end G-code emission (packet 59)"
  (a legacy packet number, unrelated to this packet). Change "eleven registered"
  to "twelve registered". Add a paragraph on the `ByObjectTransition` site: it
  splices before every `;OBJECT:` after the first; covers `current_object_idx`
  semantics, the bed/nozzle writers and suppression, `gcode_flavor`'s two
  decision values, and the M624 deferral naming F1.
  Check: `rg -q 'twelve registered' docs/03_wit_and_manifest.md && rg -q 'ByObjectTransition' docs/03_wit_and_manifest.md`
- `docs/15_config_keys_reference.md`:
  - § "Custom G-code injection points" (hand-written prose): "eleven" →
    "twelve"; list `printing_by_object_gcode`; add its placeholder-table row
    (`[current_object_idx]`); note `[current_object_idx]` at every site; delete
    its § "Not implemented" bullet.
  - Generated module table: run `cargo xtask gen-config-docs`.

  Check: `rg -q 'printing_by_object_gcode' docs/15_config_keys_reference.md && ! rg -q 'printing_by_object_gcode. — it requires a by-object' docs/15_config_keys_reference.md && cargo xtask gen-config-docs --check`
- `docs/01_system_architecture.md`: in the `PostPass::GCodeEmit` two-orders
  paragraph, one sentence saying that `machine-gcode-emit` completes the
  transition at the `;OBJECT:` marker (temperatures, `printing_by_object_gcode`).
  Check: `rg -q 'printing_by_object_gcode' docs/01_system_architecture.md`
- `docs/DEVIATION_LOG.md` `DEV-103`: amend the title to *four* unreachable points.
  Remove `printing_by_object_gcode` from the list and from the 2026-12-01 carrier
  clause, and add a dated note that this packet made it reachable. Re-derive the
  highest `DEV-###` at edit time; no new row is created. M624 is not an injection
  point and stays out of this row (its carrier is F1).
  Check: `rg 'DEV-103' docs/DEVIATION_LOG.md | rg -q 'orca-feature-gaps_59'`
- `docs/adr/0050-custom-gcode-architecture.md`: an amendment section. The closed
  table is twelve entries. The "Five canonical custom-G-code points stay
  unreachable" consequence now names four. `printing_by_object_gcode` is admitted
  because it lands at canonical's site, not "somewhere else".
  Check: `rg -q 'orca-feature-gaps_59' docs/adr/0050-custom-gcode-architecture.md`
- `docs/adr/0051-gcode-marker-contract-ownership.md`: an amendment adding
  `;OBJECT:<id>` to the governed markers, with producer
  `DefaultGCodeEmitter::emit_gcode_for` and a consumer row for
  `machine-gcode-emit`'s `ByObjectTransition`.
  Check: `rg -q 'OBJECT:' docs/adr/0051-gcode-marker-contract-ownership.md`
- `modules/core-modules/machine-gcode-emit/src/lib.rs` module doc and the
  manifest `description`: "eleven" → "twelve", and four unreachable points.
  Check: `! rg -q 'eleven registered' modules/core-modules/machine-gcode-emit`
- The follow-up tickets F1–F4 are filed under `docs/specs/orca-feature-gap/issues/`
  (plan § Rule 9). The `emit_inter_object_block` doc comment and inline comments
  stop naming ticket 199 and name ticket 203 / ticket 206 / packet 22 instead.
  Check: `! rg -q 'ticket 199' crates/slicer-gcode/src/emit.rs`

## Open questions

None. Two items are resolved in the design: the brief's start-G-code bed parse
(rejected per the oracle's `#if 0`) and the second lift (measured, Step 6
disposition with carrier F3).

## Deviations

1. **Packet correction (2026-12-01, implementation).** Plan § Rule 9 F1 claimed
   `rg support_object_skip_flush crates modules` returns nothing; it returns the
   single `emit_inter_object_block` comment, with no read site. Ticket 203 records
   the literal result. The plan text is corrected.
2. **Packet correction (2026-12-01, implementation).** The F4 note asserted a
   "later unretract" inside `GCode::set_extruder`; the filing read finds
   `retract(true, false)` before the object-change labels and the
   `filament_end_gcode` block, and no unretract inside `set_extruder`. The note is
   corrected; ticket 206 re-derives the unretract site before choosing an order.
3. **Differential finding (2026-12-01).** The two-cube by-object slice emits 118
   `ERR_MALFORMED_LAYER_MARKER (code 12)` warnings from `machine-gcode-emit`
   while the final G-code's 200 `;LAYER_CHANGE` triples are all well-formed. The
   layer-window logic is unchanged by this packet (its diff adds the per-instance
   layer counter only; a base-tree run was not performed). Filed as ticket
   [207](../../specs/orca-feature-gap/issues/207-machine-gcode-emit-layer-marker-by-object.md).
4. **Closure-review correction (2026-12-01, L1).** AC-N2's "state synced to 60,
   not 70" clause is not observable from a static template without conditionals
   (ticket 201): every boundary suppresses the automatic `M140` whenever the
   template sets one. The AC now states the suppression only.
5. **Closure-review correction (2026-12-01, L4).** A single-object print takes the
   by-layer driver (`by_object_driver_active` requires `objects.len() > 1`), so it
   carries **zero** `;OBJECT:` markers, not one. The packet and docs/03 wording
   are corrected; the conclusion (the site never fires) is unchanged.
6. **Closure-review comment/unit fixes (2026-12-01, L2/L3).** The production e2e
   comment/message now says the non-Klipper start sync seeds the bed state (the
   module does not parse the start template), and the emitter test comment says
   `1800 mm/min`, not `mm/s`.
