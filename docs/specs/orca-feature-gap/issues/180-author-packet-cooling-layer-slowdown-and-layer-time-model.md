# 180 — Author packet — layer slowdown and the canonical layer-time model

Type: task
Status: resolved
Assignee: wayfinder session (ses_dd0d786b6ffe7ciz7oQ5FlDvkc) — claimed & resolved 2026-11-30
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

## Answer

**Resolved 2026-11-30 by authoring packet
`orca-feature-gaps_56_cooling-layer-slowdown-and-layer-time-model`
(`docs/spec_packets/orca-feature-gaps_56_cooling-layer-slowdown-and-layer-time-model/`,
`status: draft`, two files, 18 ACs, 6 steps, cold preflight PASS).** No
production code was changed and no packet number was reserved beyond the
authored directory; the next step is
`/swarm docs/spec_packets/orca-feature-gaps_56_cooling-layer-slowdown-and-layer-time-model`.

### What the packet decides

- **Time model.** Ports `CoolingBuffer::parse_layer_gcode`'s arithmetic: 3D
  segment length ÷ programmed feedrate; travel, retract/unretract, z-hop and
  `G4` dwell counted; `_WIPE` and gated external-perimeter lines
  non-adjustable; every move before the layer's first extrusion zeroed;
  **no acceleration or jerk** (the oracle has none).
- **Slowdown.** Ports `calculate_layer_slowdown`,
  `extruder_range_slow_down_non_proportional`,
  `new_feedrate_to_reach_time_stretch` (20 iterations), the `×1.001` target,
  the strict `>` skip, the zero-min proportional arm and the min-speed floor.
  Scalar-global until ticket 171 restores canonical per-filament arrays.
- **Seam.** `part-cooling` at `PostPass::LayerFinalization` owns the model and
  the mutations. The finalization view gains travel, retract, speed-profile
  and annotation accessors (WIT `finalization-layer-finalization` 1.1.0 →
  1.2.0) because the guest boundary currently drops them; a host-precomputed
  non-adjustable-time scalar was rejected as moving a canonical decision into
  the host.
- **Mutation.** Composed per-point `SetPointSpeedFactors`, with each slowed
  index set to `f_new / base`, because a per-point profile replaces the
  scalar (ADR-0052) and `overhang-classifier-default` writes profiles before
  part-cooling runs.
- **Fan.** The existing curve consumes the post-slowdown total, matching
  `apply_layer_cooldown`'s `layer_time`.
- **Keys.** `slow_down_for_layer_cooling`, `slow_down_min_speed` and
  `slow_down_layer_time` (adds canonical `max = 1000`) drive behaviour; new
  `dont_slow_down_outer_wall`.

### Scope corrections

- **`slow_down_layers` is out.** Its only canonical read is
  `GCode::_extrude`'s `m_config.slow_down_layers > 1` layer-blend arms, not
  `CoolingBuffer`; draft packet
  `orca-feature-gaps_37_slow-down-layers-initial-layer-speed` owns it.
- **Packet 01 is not activated.** Draft
  `orca-feature-gaps_01_part-cooling-fan-scale-and-cooling-keys` (legacy 253)
  claims AC-10/AC-11 (slowdown, outer-wall exclusion) and the fan family but is
  a pre-2026-11 draft queued for Phase 2 re-alignment (tickets 158/160). Its
  cooling clauses are superseded in substance here; packet 56 does not edit it.
- **`slow_down_layer_time` was not dead.** It was already read by the fan
  curve; only `slow_down_for_layer_cooling` and `slow_down_min_speed` were the
  Rule 1 exception.

### Rule 9 follow-ups filed

- [191](191-fix-retract-unretract-feedrate-units.md) — retract/unretract `F`
  emission units (mm/s written as mm/min, 60× slow).
- [192](192-relax-cooling-slowdown-factor-clamp-and-f-rounding.md) — the
  speed-factor clamp caps slowdown at ×20; canonical `F` rounding.
- [193](193-accumulate-cooling-support-layer-flush.md) — canonical's
  support-layer + object-layer flush accumulation.
- [194](194-count-skirt-brim-wipe-tower-and-reconciled-travel-in-layer-time.md)
  — finalization order and pre-emission state.
- [195](195-dont-slow-down-outer-wall-overhang-perimeter-mapping.md) —
  `dont_slow_down_outer_wall` excludes overhang perimeters canonical would
  slow.

### Verification

Cold preflight plus two delta re-checks: the initial cold pass surfaced three
high findings (the AC-7 fixture, two missing version-pin sites, and
under-scoped test fallout) and two design ambiguities; all were fixed and the
final delta check returned **PREFLIGHT PASS** on all 11 checklist items. Every
cited pre-existing symbol, path, WIT identifier, version-pin site, test target
and docs anchor was resolved against the tree; the five follow-up tickets and
every packet link exist. No cargo command was run: this ticket authors a draft
packet, and the Rule 8 live differential against installed OrcaSlicer is a
closure obligation for `/swarm`.
