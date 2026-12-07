# 181 — Author packet — part-cooling fan-decision family and the FanMover pass

Type: task
Status: resolved
Assignee: wayfinder session (2026-12-07) — claimed & resolved
Blocked by: 180 (resolved 2026-11-30 by packet `orca-feature-gaps_56_cooling-layer-slowdown-and-layer-time-model`; unblocked)
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`.
Map: ../map.md

## Question

Author the packet that finishes canonical `change_extruder_set_fan` and the fan
post-pass. Filed from the review that reopened
[161](./161-canonical-part-cooling-model.md). All keys below are in the designated
oracle (`CoolingBuffer.cpp`, `FanMover.cpp`) **and** in the installed OrcaSlicer
2.5.1 CONFIG_BLOCK — ticket 161's claim that `initial_layer_fan_speed` is a
"post-snapshot addition" is not a reason to defer it.

### Required scope

1. **Per-role fan overrides** in `apply_layer_cooldown`:
   `internal_bridge_fan_speed` (`-1` falls back to the overhang value *and* its
   `>` gate), `support_material_interface_fan_speed`, `ironing_fan_speed`
   (`>= 0` enables), `initial_layer_fan_speed` (layer-0 override, only honoured
   when `close_fan_the_first_x_layers <= 0`, with the anchored ramp branch).
2. **`additional_cooling_fan_speed`** — the separate auxiliary-fan channel
   (zeroed inside the close-layers window, otherwise its configured value).
3. **Overhang-wall fan** — canonical raises the fan on overhanging *perimeters*
   (`overhang_fan_threshold`), not only bridges. This port's only overhang role is
   `BridgeInfill`. Decide where overhang-wall classification lives (Rule 4).
4. **FanMover pass** — `fan_speedup_time`, `fan_speedup_overhangs`,
   `fan_kickstart` (canonical `GCode/FanMover.cpp`): fan commands are moved
   earlier by elapsed time, which needs the layer-time model from ticket 180.

### Authoring obligations

- Implementation plan names the oracle functions to read, the Rule 8 differential
  cases (installed `orca-slicer.exe` on synthetic models; the arch/bridge,
  support-interface, and ironing models are the minimum), and files a ticket for
  every deferral (Rule 9).
- Re-derive the next free `orca-feature-gaps_<NN>_` number at claim time.

- **Notes from [165](./165-audit-post-snapshot-upstream-additions.md) & [166](./166-queue-pre-snapshot-source-omissions.md) (2026-12-04):** `initial_layer_fan_speed` is now formally reconciled in `04`/`05` under this ticket; additionally, FanMover (`GCode/FanMover.cpp`) must forward `part_cooling_fan_min_pwm` (already live from [161](./161-canonical-part-cooling-model.md)) to `set_fan` so moved/kickstarted fan commands honour the PWM floor.

## Answer

**Resolved 2026-12-07 by authoring packet
`orca-feature-gaps_62_part-cooling-fan-family-and-fan-mover`
(`docs/spec_packets/orca-feature-gaps_62_part-cooling-fan-family-and-fan-mover/`,
`status: draft`, two files, 17 ACs + 2 negative, 7 steps, inline preflight).**
No production code changed. Implementation (`/swarm`) **must wait for packet 56**,
for two reasons: the packet consumes 56's post-slowdown layer time, and both packets
bump the same finalization WIT package.

### What the packet decides

- **Mid-entity anchor (new contract).** Canonical switches the fan per segment:
  `GCode::_extrude` writes `;_OVERHANG_FAN_START`/`_END` where `pre && cur`
  changes. A `LayerAnnotation` can only follow a whole entity, so the packet adds:
  - an `entity_id`-keyed side table `LayerCollectionIR.point_annotations`
    (`EntityPointAnnotation { entity_id, point_index, kind }`), following
    ADR-0052's pattern;
  - an additive WIT `push-point-annotation` on `finalization-output-builder`;
  - emitter placement with a "first kept index ≥ k" roll-forward, so pruned
    points keep their annotation;
  - a by-object partition by entity id;
  - a new ADR.

  Rejected alternatives: widening `LayerAnnotation`; a `set-*` entity mutation,
  which would replace rather than accumulate; host-side fan sections.
- **Layer-level decisions**, ported from `CoolingBuffer::apply_layer_cooldown`'s
  `change_extruder_set_fan`:
  - The `initial_layer_fan_speed` override applies only when `close <= 0`, and
    every role request is off on layer 0. The anchored ramp is ported with it.
  - Gates are evaluated after the ramp. Only the overhang request has the `>`
    gate. Internal bridge, support interface and ironing may lower the fan.
    `internal_bridge_fan_speed = -1` copies the overhang speed and its control.
  - `additional_cooling_fan_speed` with `auxiliary_fan` emits
    `M106 P2 S(int)(255·p/100)`. It has no PWM floor, is zero inside the close
    window, is not ramped, and ends with `M106 P2 S0` at end of print. It
    survives the `fan_max_speed = 0` short-circuit.
- **Per-segment requests:**
  - OVERHANG: `BridgeInfill` always. Walls go through `check_overhang_fan` on
    `overlap = min(curr, next)` from the stamped `overhang_distance_mm`, and take
    a constant arm when there are no distances.
  - INTERNAL_BRIDGE.
  - SUPP_INTERFACE: `SupportInterface` and `SupportBaseInterface`.
  - IRONING.

  These follow canonical priority and emit only on change, as `M106 S…`
  (including `S0`), matching `set_fan`. They replace the whole-entity
  `BridgeInfill` bump. The producers (classic, arachne) also stamp distances when
  the fan consumes them, via `overhang_distances_consumed_or_inactive`, which
  mirrors canonical `need_overhang_detection`.
- **FanMover** is a new core module `com.core.fan-mover` at
  `PostPass::TextPostProcess`:
  - The stage is live in `execute_postpass_with_instrumentation` but had no
    core holder. Canonical `FanMover` is a text processor that splits `G1`
    lines, which no IR seam can express.
  - Text is processed in `;LAYER_CHANGE` chunks with a flush at each chunk end.
    Timing uses feedrate only, with no acceleration, as canonical does.
  - Output is byte-identical when the module is disabled
    (`fan_speedup_time == 0 && fan_kickstart <= 0`).
  - The per-slice cost of the TextPostProcess round trip is unmeasured; the
    plan's Step 7 measures it.
- **Keys made live:**
  - Ten newly declared: `initial_layer_fan_speed`, `internal_bridge_fan_speed`,
    `support_material_interface_fan_speed`, `ironing_fan_speed`,
    `overhang_fan_threshold` (enum, canonical default `"95%"`),
    `additional_cooling_fan_speed`, `auxiliary_fan`, `fan_speedup_time`,
    `fan_speedup_overhangs`, `fan_kickstart`. None was declared in the tree
    before this packet.
  - Two already declared that gain new consumers: `enable_overhang_bridge_fan`
    and `part_cooling_fan_min_pwm`.
  - All twelve are present in the installed OrcaSlicer 2.5.1 CONFIG_BLOCK
    (`target/scratch/orca-diff/out/plate_1.gcode`).

### Facts re-derived at authoring (oracle `OrcaSlicerDocumented`)

- `check_overhang_fan` maps the thresholds 10/25/50/75/95% to overlap `<=`
  0.9/0.75/0.5/0.25/0.05. `"0%"` maps to `is_external_perimeter`.
  `erBridgeInfill` and `erOverhangPerimeter` are always on. Canonical thin walls
  are `erExternalPerimeter` (`PerimeterGenerator.cpp`).
- `estimate_extrusion_quality` uses `next = extended_points[i+1 < n ? i+1 : i]`.
- `FanMover` is constructed only when `fan_speedup_time != 0 || fan_kickstart > 0`,
  and a negative time behaves as its absolute value. `FanMover` reads
  `; custom gcode` markers, but nothing in `libslic3r` writes them.
- The oracle removed canonical's silent 0→1 promotion of
  `close_fan_the_first_x_layers` and added the anchored ramp. Whether installed
  2.5.1 agrees is an `[FWD]` case for the Step 7 differential. Under Rule 8, if
  they disagree, record both and file a ticket.

### Rule 9 follow-ups

- [243](243-overhang-fan-overlap-curl-term-and-section-vertices.md): the
  curled-line term in the overlap, and the section-boundary vertices when the
  classifier is inactive.
- [244](244-per-tool-part-cooling-fan-family-and-toolchange-reevaluation.md):
  per-tool vectors for the whole fan family, and re-evaluating
  `change_extruder_set_fan` at a tool change. Gated on packet 54.
- [245](245-machine-level-fan-gcode-housekeeping.md): header zeroing before the
  start G-code, `;_FORCE_RESUME_FAN_SPEED` after tool-change G-code, flavor fan
  spellings, and the `max_additional_fan` placeholder.
- [173](173-author-packet-per-filament-nozzle-chamber-temperature.md) (note
  added): the `M191` chamber-wait auxiliary-fan bracket.
- [189](189-implement-canonical-overhang-wall-geometric-split.md) (note
  added): `erOverhangPerimeter` is always fan-on, and FanMover's
  `fan_speedup_overhangs` matches `;TYPE:Overhang wall`. Until 189 lands, the
  overhangs-only mode moves nothing.

### Verification

Every pre-existing item the packet cites was resolved against the tree:

- symbols and paths;
- WIT identifiers;
- test binaries, including the `required-features = ["test"]` on
  `finalization_builder_tdd`;
- the production `LayerCollectionIR` literal sites.

The ADRs that touch these seams (0008, 0020, 0045, 0050, 0052, 0053) were
checked, and the design conforms. ADR-0052's boundary criterion holds because the
carrier crosses from part-cooling to the emitter.

No cargo command was run, because this ticket authors a draft packet. The Rule 8
live differential is a `/swarm` closure obligation (plan Step 7).
