# 219 — Re-author first-layer and slow-down speeds (packet 37, absorbs 208)

Type: task
Status: open
Assignee: —
Blocked by: 159 (resolved 2026-12-02) — **unblocked; on the frontier (pushed 2026-12-07)**
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`.
Map: ../map.md

## Question

Graduated by [160](./160-graduate-phase2-sota-packet-reauthoring-batches.md)
(Phase 2 batch P11).

Re-author `orca-feature-gaps_37` and grow its scope to absorb
[208](./208-wire-first-layer-speeds-into-emitter.md):

- `initial_layer_speed`, `initial_layer_infill_speed` and
  `initial_layer_travel_speed` are declared in `FeedrateConfig` but nobody
  reads them.
- Port the canonical first-layer selection and the `slow_down_layers` ramp
  onto the ADR-0072 seam (`role_base_speed_mm_per_s` /
  `resolve_extrusion_feedrate`).
- Use `global_layer_index` for the raft-prefix offset.
- Coordinate the per-move speed site with packet 56's cooling slowdown.

Drift: [158 asset](./158-asset-packet-drift-triage.md), row 37 and X1.

## Answer
