# 196 — Implement by-object emission (the sequential print loop)

Type: task
Status: resolved
Assignee: wayfinder session (2026-12-01) — claimed & resolved 2026-12-01
Blocked by: — (gated by packet `orca-feature-gaps_57_sequential-print-clearance-validation`: its validator must land first; the emission work consumes the same typed config and object order)
Map: ../map.md

## Ruling (2026-12-01)

**By-object emission is required; "validation only" is not an accepted scope.**
Packet 57's fail-closed rejection is a staging device, not the destination. This
ticket is the feature's second half: with `print_sequence = "by object"` and a
validated arrangement, the slice must emit one object instance's full height before
the next, at canonical parity. This ticket's first act is authoring its two-file
packet.

## Question

Implement the emission half of sequential printing that packet
[`orca-feature-gaps_57_sequential-print-clearance-validation`](../../../spec_packets/orca-feature-gaps_57_sequential-print-clearance-validation/packet.spec.md)
deliberately deferred: with `print_sequence = "by object"` and an arrangement the
validator accepts, emit one object instance's **full height** before the next
starts, at canonical parity.

This ticket is the Rule 9 carrier for packet 57's "no by-object emission"
divergence. Until it lands, packet 57 fails `print_sequence = "by object"` closed
after validation (the arrangement is checked, then the slice is rejected with an
explicit "by-object emission is not implemented" error), so no G-code can
declare `by object` while printing layer-major.

### Canonical scope (re-derive from the oracle at claim time)

Cite by file + function, never line number. Oracle:
`D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`.

- **Layer-loop inversion** — `GCode::_do_export` (`src/libslic3r/GCode.cpp`): when
  `print_sequence == ByObject && !has_wipe_tower`, the outer loop becomes the
  per-instance ordering and `process_layers` receives a single object's layers;
  `set_origin(instance.shift)` is applied per instance; the cooling buffer is
  reset per instance; `m_second_layer_things_done` resets.
- **Ordering** — the validator writes `ModelInstance::arrange_order`; the emitter
  sorts by it (`sort_object_instances_by_model_order`). Packet 57 does not persist
  an `arrange_order` (the port's `MeshIR.objects` order is the only order signal;
  there is no arrange field). The emission packet must introduce the carrier
  deliberately — either reuse `MeshIR.objects` order or add an explicit field,
  and say which.
- **Inter-object block** — retract or toolchange, rise to `max_layer_z + z_hop`,
  travel to the plate origin, re-apply first-layer bed/extruder temperatures,
  emit the `printing_by_object_gcode` template with `current_object_idx`, then
  descend at the next instance.
- **Pre-checks** — `Print::validate` rejects smooth timelapse and wrapping
  detection under by-object; `DynamicPrintConfig::normalize_fdm` forces the prime
  tower off. Decide each one against the port's actual support (ticket 31 owns
  `timelapse_type`; `enable_wrapping_detection` has no counterpart here).
- **Progress/accounting** — `m_layer_count` sums per-instance distinct Z counts;
  island-level ordering is disabled (`island_level_ordering`); exclude-object
  flush elision applies only to by-layer.

### In-tree anchors

- The validator and the typed config accessor land with packet 57.
- The emitter is `DefaultGCodeEmitter` / `DefaultGCodeSerializer`
  (`crates/slicer-gcode/src/emit.rs`, `serialize.rs`); the layer loop is
  `run_slice_shared` (`crates/slicer-runtime/src/run.rs`) plus
  `crates/slicer-runtime/src/layer_executor.rs`.
- `MeshIR.objects` order is the 3MF `<build>/<item>` order; `ObjectMesh.transform`
  is identity with placement baked into vertices (`assemble_object`,
  `crates/slicer-model-io/src/loader.rs`). Re-derive, do not add a transform axis
  here.

### Authoring obligations

- This is a new IR/loop seam: author a two-file packet
  (`docs/spec_packets/orca-feature-gaps_<NN>_<slug>/`, number re-derived from
  disk) under Authoring Rules 1–6, 8, 9 and `docs/22_test_quality.md`, then
  `/swarm`.
- Rule 8: a live differential against the installed `orca-slicer.exe` on a
  two-object scene, per-object ordering, origin travel, and the
  `printing_by_object_gcode` block; the table goes in the closure record.
- Resolved when the packet is implemented and a two-object slice emits
  object-major toolpaths, or the ticket names the reason it cannot.

## Progress (2026-12-01)

Packet authored: [`orca-feature-gaps_58_by-object-emission`](../../../spec_packets/orca-feature-gaps_58_by-object-emission/packet.spec.md)
(`status: draft`). Its prerequisite, packet 57, is **implemented** (clearance
validation + fail-closed gate). Next: `/swarm` packet 58.

Implementation sequencing note (packet 58's plan should be read with this): keep
packet 57's fail-closed rejection in `run_slice_shared` until the emitter's
by-object branch and the inter-object block are verified. Removing it in Step 1,
before the emitter can emit object-major, would let a by-object slice silently
emit layer-major — the exact state packet 57 exists to prevent. Remove it as the
last verified step.

## Answer

**Resolved 2026-12-01.** Packet
[`orca-feature-gaps_58_by-object-emission`](../../../spec_packets/orca-feature-gaps_58_by-object-emission/packet.spec.md)
is `status: implemented`, and the resolved-when clause is met: a two-object slice
emits object-major toolpaths (`by_object_slice_emits_and_is_deterministic`: all of
object 0's layers before object 1's, one `;Z:` reset after the second `;OBJECT:`
marker, byte-identical re-run).

What landed (the emitter's by-object branch, `DefaultGCodeEmitter`'s driver in
`crates/slicer-gcode/src/emit.rs`, plus `run_slice_shared`'s tower-off in
`crates/slicer-runtime/src/run.rs`):

- object-major emission via `partition_instance_rows` (per-instance rows with
  `tool_changes`/`z_hops`/`retracts`/`annotations` anchors remapped — never
  clamped — `travel_moves`/`speed_profiles` filtered by `entity_id`), per-instance
  tool-rotation reset, `;OBJECT:<id>` marker per non-empty instance, plate-level
  shared entities (brim/skirt/belt-purge) kept with the first emitting instance;
- the inter-object transition: `Retract` (same tool) or `ToolChange` (+ pressure
  advance) → Z to running `max_printed_z + INTER_OBJECT_LIFT_MM` → XY travel to the
  next instance's placed bounding-box centre (canonical's instance origin as
  OrcaSlicer loads it; measured `G1 X110 Y10`) → marker;
- row-level fan duty copied to every instance, row-end retract/z-hop copied and
  re-seated per instance;
- `enable_prime_tower = false` for by-object with >1 object in the default and
  every per-object config; packet 57's fail-closed rejection and
  `emission_not_implemented_message` removed;
- `PrintMetadata.layer_count` / `; total layer number:` = the per-instance row sum.

Evidence: `crates/slicer-gcode/tests/by_object_emission_tdd.rs` (16 tests —
AC-1–AC-4, AC-6, AC-N1–AC-N3, the deviation pins 7/8/10/11 and the AC-5 consumer
control) and `crates/slicer-runtime/tests/e2e/by_object_emission_e2e_tdd.rs` (AC-5,
AC-7, AC-8, shared brim/skirt); every review-driven test was mutation-checked. The
by-layer stream is byte-identical (`slice_end_to_end`, 42 tests).

**Rule 8 live differential** (OrcaSlicer 2.5.1, vendor stamp `2.8.0.16`; full table
in the packet's closure record): object order, inter-object block shape, prime-tower
suppression and the per-instance layer count agree; the single-object case
disagrees (canonical's `{if print_sequence != "by object"}` template conditionals,
cooling feedrates and `M73` placement) and is recorded with carriers.

**Review history:** four cold full reviews; rounds 1–3 CHANGES REQUESTED (dropped
brim/skirt entities, cross-instance fan leaks, lost layer-change retracts — each
found by reviewers running the real binary and each fixed with a mutation-pinned
test), round 4 **APPROVED WITH NOTES, no closure-blocking findings**.

**Rule 9 follow-ups (statuses re-derived at closure, 2026-12-01 — all `open`):**
[197](197-compute-object-skirt-offset-in-sequential-validator.md) (`S =
object_skirt_offset`; per-object skirts also packet `orca-feature-gaps_08_skirt-type-and-draft-shield-keys`),
[198](198-implement-per-object-extruder-assignment.md) (per-object `extruder`),
[199](199-inter-object-block-completeness.md) (first-layer temperatures,
`printing_by_object_gcode` + `current_object_idx`, per-tool `z_hop`, M624),
[200](200-per-instance-cooling-layer-time.md) (per-instance cooling; its text now
also carries the cross-boundary fan-bump ownership and per-instance fan-off
outcomes found in review), [201](201-by-object-template-conditionals.md) (filed
this session: the `{if print_sequence != "by object"}` template conditionals),
[202](202-pathopt-end-of-layer-anchor-goes-stale.md) (filed this session: the
`Layer::PathOptimization` end-of-layer anchor goes stale when later stages add
entities). Recorded divergences with no carrier (object order = `MeshIR.objects`;
no `set_origin`; `INTER_OBJECT_LIFT_MM`; the `;OBJECT:` marker) are listed in the
packet's Design notes.
