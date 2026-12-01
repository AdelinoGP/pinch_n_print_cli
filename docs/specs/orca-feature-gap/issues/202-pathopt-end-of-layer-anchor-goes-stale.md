# 202 — `Layer::PathOptimization`'s end-of-layer anchor goes stale when entities are added after the commit

Type: task
Status: open
Assignee: —
Blocked by: — (pre-existing producer defect, surfaced by packet
`orca-feature-gaps_58_by-object-emission`'s review round 4)
Map: ../map.md

## Filed (Rule 9, 2026-12-01)

Filed from the closure review of packet
[`orca-feature-gaps_58_by-object-emission`](../../../spec_packets/orca-feature-gaps_58_by-object-emission/packet.spec.md)
(finding R4-1, low/measured): the deferred layer-change retract / z-hop anchor is a
**snapshot of `ordered_entities.len() - 1` taken at commit time**, and later stages
add entities to the row, so the anchor no longer names the row's last entity.

## Facts re-derived at filing (never quoted)

- **Producer:** the `LayerStageCommit::PathOptimization` arm of `apply`
  (`crates/slicer-runtime/src/layer_executor.rs`) stamps its deferred
  retract/z-hop/annotation/travel anchors at `ordered_entities.len().saturating_sub(1)`
  as of that commit. `modules/core-modules/path-optimization-default/src/lib.rs`
  pushes the `; path-optimization layer …` comment and its retract/unretract pairs
  through the same anchor.
- **Who adds entities afterwards:** `modules/core-modules/skirt-brim/src/lib.rs`
  appends the merged skirt (`"__skirt__"`) and brim (`"brim"`) entities after the
  commit — on layer 0 the module's commit marker reports `regions=2 entities=4`
  while the final row carries Skirt, Brim, and both objects' walls and infill
  (review round 4 measurement on a real two-cube slice).
- **Symptom measured (by-object, two cubes):** the second instance's row 0 carries
  **0** retracts and **0** z-hops against 1 for the first instance — the stale
  anchor lands mid-row on the first object's bottom-surface infill instead of the
  row end. The by-layer row-0 retract already fires mid-row for the same reason (a
  pre-existing quirk), and by-layer has no retract at the layer 0→1 change either,
  so by-object is no worse than by-layer here.
- **Canonical:** `GCode::change_layer` (`src/libslic3r/GCode.cpp`) retracts and
  lifts at every layer change of every object's export — no equivalent anchor can
  go stale because the emitter derives the position at write time.

## Question

Fix the anchor at the producer: the `Layer::PathOptimization` commit should either
carry a row-end sentinel (a trailing anchor the consumers already understand) or
defer the anchor resolution to emission time, so entities added by later stages
(skirt/brim today; any late pusher tomorrow) cannot leave the retract/z-hop
stranded mid-row. Consumers to re-check after the change:
`partition_instance_rows`'s row-end motion rule (packet 58 § Deviations item 10 —
it pattern-matches `after_entity_index == ordered_entities.len() - 1` precisely
because the producer's anchor is stale), and the by-layer emit path, which should
gain a proper layer 0→1 retract as a side effect.

## Answer
