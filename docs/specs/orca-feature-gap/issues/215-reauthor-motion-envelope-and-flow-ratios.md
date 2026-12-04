# 215 — Re-author machine envelope, motion and flow ratios (packets 19→27, 35, 38, 33+34)

Type: task
Status: open
Assignee: —
Blocked by: 159, 171 (packet 54: `coFloats` accelerations/jerks, `filament_flow_ratio`) — 159, 167, and 171 resolved (packet 54 awaits `/swarm` implementation)
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`.
Map: ../map.md

## Question

Graduated by [160](./160-graduate-phase2-sota-packet-reauthoring-batches.md)
(Phase 2 batch P7).

- **Fold `_19` into `_27`**: one canonical `GCode::print_machine_envelope`
  port on `MachineLimitPair`. The envelope reads `.normal` and the estimator
  uses `select()` (ruling 117). M413 power-loss recovery may stay a small
  step.
- **Input shaping folded in ([167](./167-rule-on-input-shaping-divergence.md),
  resolved 2026-12-03):** retire `DIV-267-4` and fold all six scalar-global
  `input_shaping_*` keys (`input_shaping_emit`, `input_shaping_type`,
  `input_shaping_freq_x/y`, `input_shaping_damp_x/y`) + canonical
  `GCodeWriter::set_input_shaping` (`GCodeWriter.cpp`) into the `_19→_27`
  `GCode::print_machine_envelope` (`GCode.cpp`) port. Observe canonical's exact
  outer envelope gate (`emit_machine_limits_to_gcode && (MarlinLegacy | Marlin2 | RRF)`)
  plus inner `input_shaping_emit && flavor != MarlinLegacy` gate, with
  Rule-6/Rule-8 ACs (Marlin2 X+Y, RRF single-line + shaper type, `Disable`,
  Marlin legacy skip, and byte-identical default `input_shaping_emit = false`).
- **`_35` and `_38`.** Accelerations and jerk. Use registry `base_key` +
  `expand_automatic_values` for the percent keys, and `denied_scopes`. Give
  junction deviation a single owner. Re-baseline goldens with provenance
  for the default output change. File a Rule 9 ticket for the travel-jerk
  non-borrows.
- **Merge `_34` into `_33`.** Cover the whole canonical `GCode::_extrude`
  ratio block, including `brim_flow_ratio`, per-filament
  `filament_flow_ratio` and `WipeTower::set_first_layer_flow_ratio`. Feed
  the ratio into ADR-0072's `flow_factor` in `resolve_extrusion_feedrate`.

Drift: [158 asset](./158-asset-packet-drift-triage.md), rows 19, 27, 33–35 and 38.

**Late-merge delta ([159](./159-gate-merge-closed-perf-and-proptest-into-branch.md)):** IMEX gantry layout (`a72bf524`) affects per-extruder motion limits; `overhang-band-width-mm()` (t142) feeds the overhang flow ratio.

- **Folded from [166](./166-queue-pre-snapshot-source-omissions.md) (2026-12-04):** add `initial_layer_travel_acceleration` (`_35`, `base_key = travel_acceleration`, `vector_scope = extruder`, `GCode::travel_to`) and `initial_layer_travel_jerk` (`_38`, `base_key = travel_jerk`, `vector_scope = extruder`, `GCode::travel_to` — closes first-layer travel half of `DEV-184(d)`). `brim_flow_ratio` (`_33+_34`, `GCode::_extrude`) is now formally counted in `04`/`05` P54.

## Answer
