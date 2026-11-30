# 180 — Author packet — layer slowdown and the canonical layer-time model

Type: task
Status: open
Assignee: — (claimed 2026-11-30 by wayfinder session ses_dd546c985ffeldvHx5DxzLBnhj and released the same day at the user's direction, before any work product — no packet authored, no code change)
Blocked by: —
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`.
Map: ../map.md

## Question

Author the packet that gives `com.core.part-cooling` the layer-time input canonical
actually uses. Filed from the review that reopened
[161](./161-canonical-part-cooling-model.md): ticket 161 was sized as direct work
but needed a new module seam and more than one session — it should have been a
packet.

Canonical `GCode/CoolingBuffer.cpp::process_layer` calls
`calculate_layer_slowdown`, and hands `apply_layer_cooldown` the **post-slowdown**
layer time (`layer_time_stretched`), whose estimate counts travel moves. This port
has neither: `estimate_layer_time` in `modules/core-modules/part-cooling/src/lib.rs`
sums extrusion-path length ÷ role base speed and ignores travel.

### Required scope

1. **Layer slowdown (new behaviour).** `slow_down_for_layer_cooling`,
   `slow_down_min_speed`, `slow_down_layers`, `dont_slow_down_outer_wall` — all
   present in the installed OrcaSlicer 2.5.1 CONFIG_BLOCK. Mechanism per canonical
   `CoolingBuffer::calculate_layer_slowdown` / `extruder_range_slow_down_*`
   (read the designated oracle; cite by function). Decide the seam: a claim-holding
   module ahead of part-cooling vs inside part-cooling (Authoring Rule 4 — the PnP
   way), and how a stretched layer reaches the G-code emitter.
2. **Layer-time model.** One time model feeding both slowdown and the fan curve:
   travel moves, and whatever acceleration treatment canonical's estimator applies
   (re-derive from the oracle; do not assume). Re-derive whether the finalization
   stage can see travel (`TravelMove` is produced by `Layer::PathOptimization`).
3. **Declaration-only keys.** `slow_down_for_layer_cooling` and
   `slow_down_min_speed` are declared in `part-cooling.toml` and read nowhere today
   (a Rule 1 violation, kept deliberately until this packet lands — Rule 9
   exception, ticket 161). The packet must make them drive behaviour.

### Authoring obligations

- Packet `implementation-plan.md` names the oracle functions to read, the
  differential cases to run at closure (Rule 8), and files a ticket for every
  deferral (Rule 9).
- Re-derive the next free `orca-feature-gaps_<NN>_` number from `docs/spec_packets/`
  at claim time.
- Sibling: [181](./181-author-packet-cooling-fan-decision-family-and-fanmover.md)
  is blocked by this packet.
