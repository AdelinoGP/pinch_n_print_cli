# 208 — Wire the first-layer speeds into the emitter (declared, never read)

Type: task
Status: resolved (absorbed)
Assignee: —
Blocked by: —
Map: ../map.md

## Filed (Rule 9, 2026-12-01)

Surfaced by [158 — Triage all 52 draft packets](./158-triage-draft-packets-for-drift-and-phase2-batching.md)
(asset row for packet `orca-feature-gaps_37`, item X1 in
[158-asset-packet-drift-triage.md](./158-asset-packet-drift-triage.md)).

`initial_layer_speed`, `initial_layer_infill_speed` and
`initial_layer_travel_speed` are `FeedrateConfig` fields
(`crates/slicer-ir/src/feedrate.rs`) with defaults, `SPEED_KEYS` rows and
`SPEED_BOUNDS` rows, but a grep of every `crates/*/src` and `modules/*/src`
file on 2026-12-01 found no reader outside `feedrate.rs`. The emitter's
ADR-0072 seam (`role_base_speed_mm_per_s` / `resolve_extrusion_feedrate`,
`crates/slicer-gcode/src/emit.rs`) has no first-layer branch. A user who sets
these keys gets no change in output: a Rule 1 defect on master, not a draft
packet gap.

## Question

**Port canonical first-layer speed selection (`GCode::_extrude` initial-layer
branch and travel-speed selection, OrcaSlicer `GCode.cpp`) onto the ADR-0072
feedrate seam, so layer 0 (and the raft-aware first object layer) uses these
three keys, and prove it equal to canonical under Rule 8.**

- Re-derive canonical precedence (initial-layer vs role speed vs
  `slow_down_layers` ramp, which packet 37 owns) from the oracle before coding.
- Decide whether this ticket lands directly or is absorbed into the packet 37
  re-authoring (batch B17 in the 158 asset); record the choice in the answer.

## Answer

**Absorbed 2026-12-02 by [219 — Re-author first-layer and slow-down speeds](./219-reauthor-first-layer-and-slow-down-speeds.md)**
(ruling in [160](./160-graduate-phase2-sota-packet-reauthoring-batches.md)).
The first-layer speeds are wired as part of packet 37's re-authoring, not
directly. Re-authored packet:
[`docs/spec_packets/orca-feature-gaps_37_slow-down-layers-initial-layer-speed/packet.spec.md`](../../../spec_packets/orca-feature-gaps_37_slow-down-layers-initial-layer-speed/packet.spec.md).
