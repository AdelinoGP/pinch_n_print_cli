# 199 — Complete the by-object inter-object block

Type: task
Status: resolved
Assignee: wayfinder session (ses_dcc092f7dffeHHSGUEy6xVgQsD) — claimed & resolved 2026-12-01
Blocked by: — (packet `orca-feature-gaps_58_by-object-emission` is implemented, 2026-12-01; it ships the block's structural skeleton and files this ticket for its remaining producers)
Map: ../map.md

## Question

Finish the inter-object transition block that packet
[`orca-feature-gaps_58_by-object-emission`](../../../spec_packets/orca-feature-gaps_58_by-object-emission/packet.spec.md)
ships in skeleton form. Packet 58 emits, between instances: retract-or-toolchange →
lift by a named `INTER_OBJECT_LIFT_MM` constant → travel to the next object's first
point → `;OBJECT:<id>` marker. The remaining canonical producers are deferred here.

### Canonical references (re-derive at claim time; cite file + function)

- `GCode::_do_export` (`src/libslic3r/GCode.cpp`), the `finished_objects > 0` block:
  `m_writer.travel_to_z(m_max_layer_z + m_writer.config.z_hop.get_at(filament_index))`,
  `_print_first_layer_bed_temperature(..., wait=false)`,
  `_print_first_layer_extruder_temperatures(..., wait=false)`, and
  `placeholder_parser_process("printing_by_object_gcode", …, initial_extruder_id)`.
- `PrintConfig.cpp`: `printing_by_object_gcode` is `coString` with the **empty**
  default, `multiline`, `comAdvanced`; `current_object_idx` is a `coInt` placeholder
  set to the finished-object count.
- `GCode::set_extruder(..., by_object=true)`: the `M624` labeled-id mask path when
  `support_object_skip_flush` is on.

### In-tree anchors

- `GCodeCommand::Temperature` exists (`crates/slicer-gcode/src/serialize.rs`) but the
  host emitter never emits it; first-layer temperatures are `machine_start_gcode`
  placeholders in `machine-gcode-emit`.
- `INJECTION_POINTS` in `modules/core-modules/machine-gcode-emit` is a closed
  registry; `printing_by_object_gcode` is one of five explicitly unreachable points
  (`DEV-103`).
- The per-tool `z_hop` is a `path-optimization-default` schema key, not a host key.

### Required outcome

- Emit the first-layer bed and nozzle temperatures with `wait = false` before the
  next object, unless the (future) template already sets them — the canonical
  `custom_gcode_sets_temperature` suppression.
- Resolve `printing_by_object_gcode` with `current_object_idx` (zero-based finished
  count) and emit it; add the injection site to `INJECTION_POINTS` or resolve it
  host-side, and name which.
- Use the configured per-tool `z_hop` for the inter-object lift instead of the
  constant.
- Implement the `support_object_skip_flush` M624 mask for the by-object toolchange
  path, or file the reason it cannot work before the exclude-object seam exists.
- A live differential against the installed `orca-slicer.exe` on a two-object scene
  with `printing_by_object_gcode = "M117 obj [current_object_idx]"` and a
  temperature template, pasted into the Answer.

## Answer

**Implemented 2026-12-01 by packet
[`orca-feature-gaps_59_inter-object-block-completeness`](../../../spec_packets/orca-feature-gaps_59_inter-object-block-completeness/packet.spec.md)
(`status: implemented`).** The transition now emits canonical's full
`finished_objects > 0` block on the production path. The emitter keeps the motion
half; `machine-gcode-emit` keeps the template half and meets the emitter at the
`;OBJECT:<id>` marker.

### What landed

- **Lift** — `DefaultGCodeEmitter::emit_inter_object_block` lifts to
  `state.max_printed_z + z_hop(incoming tool)`, resolved through
  `tool_configs[tool].extensions["z_hop"]` → `resolved_config.extensions["z_hop"]`
  → canonical 0.4. `INTER_OBJECT_LIFT_MM = 5.0` is deleted. The per-tool plumbing
  is proven by `by_object_tool_keys` on the production resolver
  (`tool_config:1:z_hop = 1.5` lands in `tool_configs[1]`).
- **Boundary retract** — the same-tool arm now uses
  `retraction_length` (0.8 default) and `retraction_speed × 60` (1800 default),
  not the toolchange-twin `retract_length` (2.0) and the hardcoded `2400`.
- **Bed temperature** — `machine-gcode-emit` adds
  `InjectionSite::ByObjectTransition`: before every `;OBJECT:` marker after the
  first it writes `M140 S<bed> ; set bed temperature` only when the bed writer
  state differs and the resolved template sets no `M140`/`M190`. The state starts
  at the bed value (0 under Klipper, matching canonical's skipped start sync) and
  syncs again at the second `;LAYER_CHANGE` of an instance.
- **Nozzle temperature** — `M104 S<t> ; set nozzle temperature` (single extruder),
  `M104 S<t> T<n>` (multi), and the `G10 S.. [P..]` spellings under
  RepRapFirmware, all with `wait=false`. A resolved template line that sets the
  nozzle suppresses the automatic line (`custom_gcode_sets_temperature` port).
- **`printing_by_object_gcode`** — declared on `machine-gcode-emit` (string,
  empty, advanced), resolved with `current_object_idx` (zero-based finished
  count) and spliced before the incoming marker. `current_object_idx` is bound at
  every site as canonical persistent parser state.
- **M624 `support_object_skip_flush`** — consciously deferred, not faked: the port
  has no Bambu flavor, no exclude-object/label-id model, and no filament-flush
  toolchange carrier. Filed as [203](203-by-object-m624-skip-flush-mask.md); it
  also carries the BBL `; stop printing object` / `M625` label block.
- **Residual carriers filed** — [204](204-by-object-multi-extruder-temperature-fan-out.md)
  (multi-extruder fan-out), [205](205-by-object-boundary-second-lift.md) (the
  second lift canonical's `travel_to` retract-lift adds), [206](206-by-object-boundary-toolchange-retract-pair.md)
  (boundary toolchange retract pair), and [207](207-machine-gcode-emit-layer-marker-by-object.md)
  (the pre-existing `ERR_MALFORMED_LAYER_MARKER` warnings, 118 on the two-cube
  by-object slice; final triples are well-formed).
- **Docs/contracts** — docs/03 (twelve injection points + the by-object site),
  docs/15 prose/table, docs/01, `DEV-103` (five unreachable points → four), and
  ADR-0050 / ADR-0051 amendments (`;OBJECT:` gains a registered consumer).

### Rule 8 live differential

Installed OrcaSlicer 2.5.1 (cache stamp 2.8.0.16), A1 preset
(`Bambu Lab A1 0.4 nozzle` + `0.20mm Standard @BBL A1` + `Bambu PLA Basic`), on
`target/scratch/orca-diff-58/two_cubes.3mf` (and `slab_then_cube.3mf` for the
Klipper case). Orca command: `--slice 0 --load-settings <machine;process>
--load-filaments <filament> --print-sequence "by object" --arrange=0 <overrides>`.
Port: `target/debug/pnp_cli slice --model <same 3mf> --config <json>
--module-dir modules/core-modules --no-default-module-paths`, with the same
overrides and the Orca CONFIG_BLOCK values.

| # | Case | Orca | Port | Agree? |
|---|------|------|------|--------|
| 1 | Template baseline, `M117 obj [current_object_idx]`, `--z-hop 0.8` | retract `E-.63661 F1800` + wipe `E-.16339` (0.8 total); `Z20.8`; `M625`; `Z21.6`; `X110 Y10`; `M104 S220`; `M117 obj 1`; no `M140` | `G1 E-0.80000 F1800`; `G0 Z20.8`; `G0 X110 Y10`; `M104 S220`; `M117 obj 1`; no `M140` | **yes** on F/0.8 total, first lift, XY target, nozzle, template, bed absence. Deltas: wipe split (packet 23), second lift (205), `M625`/label block (203), fan reset (200) |
| 2 | Template sets nozzle (`M104 S230`) | one `M104 S230`; automatic `M104 S220` absent | one `M104 S230`; automatic absent | **yes** (suppression) |
| 3 | Klipper + one-layer first object (`slab_then_cube.3mf`, `--gcode-flavor klipper`) | `M140 S35 ; set bed temperature` at the boundary | `M140 S35 ; set bed temperature` before the incoming `;OBJECT:` | **yes** (Klipper start-sync skipped; first object never reaches the second-layer sync) |
| 4 | Multi-filament boundary | not run: the port has no per-object extruder assignment (ticket [198](198-implement-per-object-extruder-assignment.md)), so the boundary toolchange cannot be exercised | — | out of scope; fan-out is 204 |
| 5 | `retraction_speed = 40` | `E-.58214 F2400` + wipe (0.8 total) | `G1 E-0.80000 F2400` | **yes** on F and total length |

Case 1 also surfaced the 118 `ERR_MALFORMED_LAYER_MARKER` warnings (ticket 207),
which do not change the emitted G-code; every one of the 200 `;LAYER_CHANGE`
triples has its `;Z:`/`;HEIGHT:` in the final output.

### Verification

- `by_object_transition_tdd` 9 passed (AC-2–AC-5, AC-N1–N4 + AC-1); the existing
  `machine_gcode_emit_tdd` 38 passed.
- `by_object_emission_tdd` 18 passed (AC-6/AC-7 + fallout); `gcode_emit_tdd` 38.
- `by_object_tool_keys` 1 passed (AC-8).
- e2e `by_object` 9 passed (AC-9), `slice_end_to_end` 42, integrated parity 1
  (AC-10), `machine_start_end_gcode_emission` 18.
- Gates: `cargo build --workspace`, `cargo check --workspace --all-targets`,
  `cargo clippy --workspace --all-targets -- -D warnings` (exit 0);
  `check-literals` 0; `check-fmt` 62 clean; `check-test-quality --report` 0;
  `gen-config-docs --check` and `check-deviations --check` exit 0;
  `build-guests --check` exit 0.

**Not carried, by design:** M624 (203), multi-extruder fan-out (204), the second
lift (205), the toolchange retract pair (206), the layer-marker warning (207);
per-object skirts (197), per-object extruder (198), per-instance cooling (200),
template conditionals (201), and the pre-existing packet 58 anchor defect (202)
stay with their own tickets.
