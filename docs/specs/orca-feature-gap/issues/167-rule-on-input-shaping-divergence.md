# 167 — Rule on the input-shaping divergence (`DIV-267-4`) and its six keys

Type: grilling
Status: open
Assignee: —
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
