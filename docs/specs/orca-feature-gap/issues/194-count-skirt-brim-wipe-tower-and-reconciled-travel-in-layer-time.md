# 194 — Finalization order and pre-emission state hide skirt, brim, wipe-tower and reconciled travel from the cooling time model

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Packet
`orca-feature-gaps_56_cooling-layer-slowdown-and-layer-time-model` times the
layer at `PostPass::LayerFinalization`. Four things canonical counts are not
present yet or change afterwards:

1. **Skirt and brim** entities are added by `com.core.skirt-brim`, which the
   current DAG orders **after** `com.core.part-cooling`
   (`pnp_cli dag stage PostPass::LayerFinalization --module-dir modules/core-modules`).
2. **Wipe-tower** entities are added by `com.core.wipe-tower`, which runs after
   part-cooling and whose `[compatibility].requires` names
   `com.core.part-cooling`, so it cannot be reordered without changing that
   dependency.
3. **`reconcile_finalization_travel`** (`crates/slicer-runtime/src/postpass.rs`)
   appends skirt→model and wipe-tower travels **after** finalization and before
   emission, so even a future travel-aware view misses them.
4. **Emitter simplification** (`simplify_and_prune_indices`,
   `crates/slicer-gcode/src/emit.rs`) drops points after finalization, so the
   timed polyline is longer than the emitted one.

Canonical's cooling buffer runs on the final G-code, after all of these, so it
counts them.

## Required outcome

1. Re-derive which of the four are material to the layer-time decision on
   ordinary models (measure the seconds added per layer, not an assertion).
2. Choose the seam that lets the cooling time model see the final layer before
   emission — options include a pre-emission timing pass after all finalization
   modules, moving `part-cooling` later with an explicit `requires` edge (only
   if the wipe-tower dependency can be satisfied without a cycle), or a
   host-published final layer time. Respect Authoring Rule 4: prefer a module
   decision point over a host special case.
3. Keep the slowdown mutation and the fan time on the **same** counted set;
   never let one use pre-emission geometry and the other post-emission.
4. Tests: a layer with only a skirt/brim change gets the canonical time; a
   wipe-tower layer does; a point-simplified path's time matches the emitted
   path; a travel added by `reconcile_finalization_travel` is counted.

## Notes

- Filed by wayfinder ticket 180 while authoring packet 56 (divergence 3).
- The DAG order was measured 2026-11-30: overhang-classifier → part-cooling →
  skirt-brim → wipe-tower.
- `docs/22_test_quality.md` applies.

## Answer

_(unresolved)_
