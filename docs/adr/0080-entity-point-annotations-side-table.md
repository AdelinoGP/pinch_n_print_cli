# ADR-0080 — Mid-path annotations are an `entity_id`-keyed side table on `LayerCollectionIR`

<!-- filename: 0080-entity-point-annotations-side-table -->

## Status

Accepted (2026-12-26). Authored for packet
`orca-feature-gaps_62_part-cooling-fan-family-and-fan-mover`.

## Context

Canonical `GCode::_extrude` writes role-based fan markers (`;_OVERHANG_FAN_*`,
`;_INTERNAL_BRIDGE_FAN_*`, `;_SUPP_INTERFACE_FAN_*`, `;_IRONING_FAN_*`) per
extrusion segment, at the point where the per-segment request changes.
`LayerAnnotation` can only anchor after a whole entity
(`after_entity_index`), so the part-cooling module cannot switch the fan in the
middle of a wall loop or bridge path. The finalization tier also needs to stay
general: any finalization module (including community modules) may want to
place a raw G-code line or a comment mid-path.

## Decision

### 1. `LayerCollectionIR.point_annotations` is an `entity_id`-keyed additive side table

```rust
pub struct EntityPointAnnotation {
    pub entity_id: u64,
    pub point_index: u32,
    pub kind: LayerAnnotationKind,
}
```

`#[serde(default)] pub point_annotations: Vec<EntityPointAnnotation>` on
`LayerCollectionIR`, with `CURRENT_LAYER_COLLECTION_IR_SCHEMA_VERSION` bumped
additively (1.4.0 → 1.5.0), an empty `Vec` in the explicit `Default` impl, and
`FinalizationOutputBuilder::push_point_annotation(layer_index, entity_id,
point_index, kind)` as the SDK producer. The WIT channel is
`finalization-output-builder.push-point-annotation` (additive minor bump of
`slicer:finalization-layer-finalization`, 1.3.0 → 1.4.0).

This extends ADR-0052's pattern: the anchor is the stable `entity_id`, not a
row position, so the table survives entity reordering (`SortLayer`,
`SetEntityOrder`) and by-object row partition (`partition_instance_rows`
filters the table by kept `entity_id`, exactly like `speed_profiles`). Each
push is validated at `apply_to`: an unknown layer yields
`FinalizationApplyError::AnnotationUnknownLayer`, an unknown entity yields
`FinalizationApplyError::PointAnnotationUnknownEntity`; both fail atomically.

### 2. Roll-forward emission rule

`DefaultGCodeEmitter::emit_instance` groups annotations by `entity_id` in
push order. Before each emitted `Move` whose original point index is `k`, it
emits, in push order, every annotation of that entity whose `point_index` lies
in `(previous kept index, k]` (the previous kept index starts at `-1`, so
index `0` lands before the first move). Annotations whose index is past the
last kept index are emitted after the entity's last `Move`, before the
after-entity retract/travel/annotation block. This is the "first kept index ≥
k" roll-forward: a point pruned by `simplify_and_prune_indices` never loses
its annotation.

### 3. Anchor contract

`point_index` refers to the entity's **final** `path.points`. An index past
the end is legal and flushes after the last move. A finalization module that
rewrites an entity's points (`EntityMutation::SetPathPoints`) after
annotations were pushed for that entity owns re-anchoring them. Today
`part-cooling` runs after `overhang-classifier-default` (an `ir_write_read`
edge), so no current module does this.

### 4. Rejected alternatives

- **Widening `LayerAnnotation` with a point index** — it is shared by every
  world and every existing literal/fixture; an additive side table keeps old
  layers and serialized IR byte-compatible.
- **A new `entity-mutation` variant** — `set-*` means replace, while
  annotations must accumulate in push order.
- **Fan sections computed in the emitter** — that moves a cooling decision
  from the module into the host emitter.

## Consequences

- A layer with no `point_annotations` emits byte-identical G-code.
- Finalization guests emit mid-path annotations through the new WIT builder
  method; the host records them as `FinalizationBuilderPush::PointAnnotation`
  and `apply_finalization_pushes` replays them through the same SDK builder as
  the native path, so both transports commit identical tables.
- Part-cooling's per-segment fan requests use this carrier; the former
  whole-entity `LayerAnnotation` bump/restore is removed.
