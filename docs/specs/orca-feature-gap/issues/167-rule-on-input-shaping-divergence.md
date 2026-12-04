# 167 — Rule on the input-shaping divergence (`DIV-267-4`) and its six keys

Type: grilling
Status: resolved
Assignee: wayfinder session (ff739845-db9f-4540-a822-81aeff7f9719) — claimed & resolved 2026-12-03
Blocked by: —
Map: ../map.md

## Question

**Should this port implement canonical's optional input-shaping block (M593 and
the six `input_shaping_*` keys), or accept packet 267's `DIV-267-4` as a
recorded divergence?**

Filed by [123](./123-audit-gap-source-key-set-completeness.md). The audit found
six canonical keys that are absent from the gap source and that packet
[267](../../../spec_packets/orca-feature-gaps_19_printer-machine-power-recovery-emitter/) records as a
divergence rather than a queue item:

| key | type | default | canonical read site |
|---|---|---|---|
| `input_shaping_emit` | coBool | false | `GCode.cpp::print_machine_envelope` — gates the M593 block |
| `input_shaping_type` | coEnum | Default | same — selects the shaper |
| `input_shaping_freq_x` | coFloat | 0 | same |
| `input_shaping_freq_y` | coFloat | 0 | same |
| `input_shaping_damp_x` | coFloat | 0.1 | same |
| `input_shaping_damp_y` | coFloat | 0.1 | same |

`DIV-267-4` says: *"Input shaping is not emitted. Canonical's optional M593
block is gated on `input_shaping_emit` and the input-shaping keys; PnP has none
of them."* The divergence is not an improvement on canonical — it suppresses a
feature — so it does not self-justify under authoring rule 4's "recorded
divergence with rationale" clause. It needs an explicit user ruling.

### The decision

**Implement.** Add the six keys and the M593 block to `machine-gcode-emit`'s
machine-envelope emission (owner of the printer envelope site; canonical
`GCode::print_machine_envelope`). The block is gated on `input_shaping_emit`
and non-Marlin-legacy flavors; the keys are scalar-global (canonical's
per-nozzle vector model is ticket [125](./125-rule-per-tool-config-model.md)'s
future, not this packet's). Amend packet 267 or file a new packet; do not
declare the keys without the emitter decision point.

**Accept.** Record a `DEVIATION_LOG.md` row naming `DIV-267-4`, the six keys,
the canonical read site, and why the feature is out of scope for this port
(e.g. no shipping printer profile uses it, or the port deliberately does not
emit machine-envelope M-codes for it). Mark the six keys out of scope in
[05's packet list](./05-asset-packet-list.md) and close
[166](./166-queue-pre-snapshot-source-omissions.md)'s input-shaping bullet; the
queue target does not grow by six.

### Constraints

- HITL grilling: this resolves through the human's ruling, not an agent
  standing in for it.
- Do not let packet 267's draft `DIV-267-4` stand as the answer by default; the
  packet is pre-Phase-2 and its divergences are proposals, not user rulings.
- If the answer is "implement", the packet carries the behaviour-changing AC at
  a non-default value (authoring rule 6) and the `input_shaping_emit = false`
  default stays byte-identical.
- If the answer is "accept", the deviation row is the artifact; no key is
  declared "for parity".

### Scoping

One ruling, six keys. Do not fold this into ticket 166's 20-key queue segment
until the ruling lands; 166 can proceed on the other clusters meanwhile.

## Answer

**Resolved 2026-12-03 (HITL ruling — user approved recommended option: Implement & fold into `#215`).**

- **Ruling: Implement.** Retire packet 267's draft `DIV-267-4` (no `DEVIATION_LOG.md` row) and fold the six scalar-global `input_shaping_*` keys (`input_shaping_emit`, `input_shaping_type`, `input_shaping_freq_x`, `input_shaping_freq_y`, `input_shaping_damp_x`, `input_shaping_damp_y`) into [215 — Re-author machine envelope, motion and flow ratios](./215-reauthor-motion-envelope-and-flow-ratios.md) (`_19→_27` `GCode::print_machine_envelope` port).
- **Verified canonical facts (`OrcaSlicerDocumented` `3e1daccd7c567a0a3d2b5721841d30845f21307e`):**
  - `PrintConfig.cpp` (`PrintConfigDef::init_fff_params`): all six keys are **scalar-global** (`coBool`, `coEnum<InputShaperType>`, `coFloat`), with zero ADR-0075 per-tool vector dependency. `input_shaping_type` enum values: `Default`, `MZV`, `ZV`, `ZVD`, `ZVDD`, `ZVDDD`, `EI`, `EI2`, `2HUMP_EI`, `EI3`, `3HUMP_EI`, `DAA`, `Disable` (default `Default`). Defaults: `input_shaping_emit = false`, `input_shaping_freq_{x,y} = 0.0` (range `0..=1000`), `input_shaping_damp_{x,y} = 0.1` (range `0..=1`).
  - `GCode.cpp::GCode::print_machine_envelope`: sits inside the outer `if ((flavor == gcfMarlinLegacy || flavor == gcfMarlinFirmware || flavor == gcfRepRapFirmware) && print.config().emit_machine_limits_to_gcode.value == true)` guard, gated by `if (print.config().input_shaping_emit.value && flavor != gcfMarlinLegacy)` — meaning `print_machine_envelope` reaches `set_input_shaping` for **`Marlin2` (`gcfMarlinFirmware`) and `RepRapFirmware`**, skips `Marlin` (`gcfMarlinLegacy`), and never enters the outer envelope block for `Klipper`. (The `gcfKlipper` branch of `GCodeWriter::set_input_shaping` in `GCodeWriter.cpp` is only reached by calibration-tower callers in `GCode.cpp`, which are separate calibration machinery, though implementing the full `set_input_shaping` helper in `crates/slicer-gcode` is ~80 lines and keeps `GcodeFlavor` complete.)
  - `GCodeWriter.cpp::GCodeWriter::set_input_shaping`: emits `M593 [X|Y] [F%.2f] [D%.3f]` for `Marlin2` (X then Y, or axis-omitted `F0.00 D0.00` on `Disable`), `M593 [P"..."] [F%.2f] [S%.3f]` for `RepRapFirmware` (single line, skips Y; omits `P` on `Default`/`DAA`), and `SET_INPUT_SHAPER` for `Klipper`; validates `freq >= 0` and `0 <= damp <= 1`.
- **Obligations passed to `#215`:**
  - Remove `#167` from `#215`'s blockers and fold the six keys into `_19→_27` (`crates/slicer-gcode` host emitter).
  - Add Rule-6 / Rule-8 non-default behavior ACs (Marlin2 X+Y, RepRapFirmware single-line with shaper type, `Disable`, `Marlin` legacy skip, `emit_machine_limits_to_gcode = false` skip, and byte-identical default `input_shaping_emit = false`), verified by live differential against `orca-slicer.exe` at `/swarm` closure.
  - Queue ledger (`04-asset-tier-assignment.md`, `05-asset-packet-list.md`, `map.md`) updated to add the 6 keys under `#215` (Tier A/B host-emitter fold).
