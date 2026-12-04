# 209 — Re-author the prime-tower stack (packets 02, 03, 04, 20, 05(b))

Type: task
Status: open
Assignee: —
Blocked by: 159, 171 (packet 54 two-tier tool model: `wipe_tower_filament`, per-filament `filament_tower_*`), 173 (per-filament temperature seam for 03's interface temperature)
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`.
Map: ../map.md

## Question

Graduated by [160](./160-graduate-phase2-sota-packet-reauthoring-batches.md)
(Phase 2 batch P1). Rewrite the prime-tower draft packets once, as the modern
two-file standard requires, against the current tree:

- **Fold `orca-feature-gaps_02` into `_20`.** The map ruling says the tower
  framework, brim-width and infill-gap keys are not declared before the tower
  body exists.
- **Re-seam `_03`.** Check whether a whole new module for one `Temperature`
  command is justified, or whether the emitter or the 173 seam should consume
  it. All `filament_tower_*` keys are per-filament under ADR-0075. Splitting
  ramming/geometry from interface temperature is allowed.
- **`_04`.** Reconcile DIV-1 (skip `plan_tower_new`) with `_20`'s `plan_tower`.
- **`_20`.** Respect packet 58's forced `enable_prime_tower = false` for
  by-object multi-object prints.
- **`_05(b)`.** Add the wipe-tower-corner bed check.

The per-packet drift, the systemic findings S1–S14 and the padding twins to
delete are in [158's asset](./158-asset-packet-drift-triage.md) (rows 02, 03,
04, 05, 20). Re-derive DEV/ADR IDs at the point of use. Record the late-merge
delta from 159 before starting.

Delete the superseded draft directories (`git rm`) in the authoring commit.

**Late-merge delta ([159](./159-gate-merge-closed-perf-and-proptest-into-branch.md)):** upstream belt printing added `belt_purge_tower_*` and the belt purge prism on top of flush-into (`64ce24c2`); the tower body must compose with it.

- **Folded from [165](./165-audit-post-snapshot-upstream-additions.md) & [166](./166-queue-pre-snapshot-source-omissions.md) (2026-12-04):** add `filament_prime_volume` (`_20`, `coFloats` `45.0`, `vector_scope = tool`), `filament_cooling_before_tower` (`_03`, `coFloats` `10.0`, `vector_scope = tool`, dual read in `WipeTower::set_extruder` + `GCode::update_placeholder_parser_with_variant_params`), `tool_change_on_wipe_tower` (`_20`, `coBool` `false`), and `wait_for_temp_on_wipe_tower` (Type2 tower park wait + pre-toolchange `M104`).

## Answer
