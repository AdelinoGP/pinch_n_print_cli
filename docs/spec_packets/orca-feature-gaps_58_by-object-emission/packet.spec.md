---
packet: orca-feature-gaps_58_by-object-emission
status: implemented
---

# By-object emission (sequential printing)

## Goal

With `print_sequence = "by object"` and an arrangement packet 57 validated, the
slice emits one object instance's full height before the next starts — object-major
layer order, a per-instance tool/rotation reset, one inter-object transition block,
the prime tower forced off, and progress counted as the sum of the per-instance
layer rows — at canonical `GCode::_do_export` parity.

## Why

Packet
[`orca-feature-gaps_57_sequential-print-clearance-validation`](../orca-feature-gaps_57_sequential-print-clearance-validation/packet.spec.md)
validates a by-object arrangement and then **fails closed**: this port has no
object-major emission, so it cannot honour the mode it accepted. Ticket
[196](../../specs/orca-feature-gap/issues/196-implement-by-object-emission.md) is
the feature's second half, and the user ruled on 2026-12-01 that emission is
required, not optional.

Canonical `GCode::_do_export` (`src/libslic3r/GCode.cpp`) is **N independent
single-object exports concatenated**, not one print with a reordered layer loop:
per object it plans a `ToolOrdering` seeded with the previous object's last
extruder, emits through the single-object `process_layers` overload with
`ordering == nullptr` and `island_level_ordering == false` (whole instances),
keeps every coordinate in plate/world space via `set_origin(instance.shift)`,
and separates objects with retract-or-toolchange → `travel_to_z(max_layer_z +
z_hop)` → `travel_to(next origin)` → first-layer temperatures → the
`printing_by_object_gcode` template → a cooling-buffer reset. The prime tower,
print-wide tool ordering, per-layer custom G-code and nozzle-group publication are
structurally absent from that path.

## Scope

- In:
  - The emitter's by-object branch, keyed on
    `ResolvedConfig::sequential_print_config()`.
  - Per-object partitioning of the finalization rows with the index-anchored side
    tables remapped (`tool_changes`, `retracts`, `z_hops`, `annotations`) and the
    entity-anchored ones filtered (`travel_moves`, `speed_profiles`).
  - A per-instance cross-layer tool-rotation reset.
  - The inter-object transition block (retract or toolchange, lift, travel to the
    next object's start, an `;OBJECT:<id>` marker).
  - Forcing `enable_prime_tower = false` for a by-object print with more than one
    object, before finalization.
  - Removing packet 57's fail-closed rejection and its test arm.
  - `PrintMetadata.layer_count` and `; total layer number:` as the sum of the
    per-object contributing rows.
  - Emitter-level and end-to-end tests.
- Out:
  - `printing_by_object_gcode`, the inter-object temperature re-apply, and the
    per-tool `z_hop` used by the lift — carrier
    [199](../../specs/orca-feature-gap/issues/199-inter-object-block-completeness.md).
  - Per-instance part-cooling / fan layer-time model — carrier
    [200](../../specs/orca-feature-gap/issues/200-per-instance-cooling-layer-time.md).
  - Per-object skirts and `draft_shield` (packet
    `orca-feature-gaps_08_skirt-type-and-draft-shield-keys`) and packet 57's
    `S = object_skirt_offset` follow-up
    [197](../../specs/orca-feature-gap/issues/197-compute-object-skirt-offset-in-sequential-validator.md).
  - Per-object `extruder` assignment
    ([198](../../specs/orca-feature-gap/issues/198-implement-per-object-extruder-assignment.md)).
  - Smooth-timelapse and wrapping-detection rejects (neither exists in the port),
    and the `support_object_skip_flush` M624 mask (ticket 48 returned the key to
    the queue).
  - Second-layer / power-loss-recovery sequencing: the port's emitter does not
    model either, so by-object changes nothing there. Recorded divergence.
  - An explicit `arrange_order` carrier: `MeshIR.objects` (3MF `<build>/<item>`
    order) is the order, matching packet 57's validator.

## Depends on

- `orca-feature-gaps_57_sequential-print-clearance-validation` (`implemented`,
  2026-12-01; the `draft` reading is stale): supplies
  `SequentialPrintConfig`, the `print_sequence` key and the host gate. Its
  fail-closed rejection is removed here.
- `orca-feature-gaps_05_wipe-tower-bed-exclude-area` (`draft`, sequencing only): if
  it lands first, packet 57's pass gains the exclusion polygon and this packet's
  tower-off rule is unchanged.

## Design notes

<!-- snippet: parity-evidence -->
Parity evidence, per key: cite the canonical consumer (file + function) and describe its behaviour. Pin behaviour with invariant or property tests, or with ported `OrcaSlicerDocumented/tests/fff_print/` assertions (porting header per `docs/ORCASLICER_ATTRIBUTION.md`), never golden G-code. A plumbing key needs the canonical default plus a test that the value reaches its consumer. Behaviour that cannot be verified goes to the human first; only with their sign-off file a `docs/DEVIATION_LOG.md` row.

**Object order and instances.** One `ObjectMesh` per 3MF build item; `MeshIR.objects`
order is the order. There is no `arrange_order` and no arranger, so canonical's
model-side mutable ordering and its unstable tie-break have no counterpart. Every
object is printable (the loader rejects nothing silently), so canonical's
`first_has_extrude_print_object` skip and its `first_extruder() == -1` skip have no
counterpart either.

**Where the loop lives.** `DefaultGCodeEmitter::emit_from_reconciled_layers`
(`crates/slicer-gcode/src/emit.rs`) is the whole-print walk. Extract its body into a
per-instance function

```rust
fn emit_instance(
    &self,
    rows: &[LayerCollectionIR],          // already filtered to one object and remapped
    commands: &mut Vec<GCodeCommand>,
    state: &mut EmitState,               // current_tool, e_position, prev_role, filament_per_tool, ...
) -> Result<InstanceSummary, GCodeEmitError>
```

and add the driver: when `print_sequence == ByObject && objects.len() > 1`, iterate
`objects` in order, build that object's filtered rows, call `emit_instance`, and
insert the inter-object block between instances; otherwise run the existing single
pass. The driver receives the objects through two defaulted trait methods,
`emit_gcode_for(layers, objects)` and `emit_gcode_owned_for(layers, objects)`, whose
defaults ignore `objects` and call the existing methods, so every mock emitter keeps
compiling; `postpass.rs` passes `blackboard.mesh().objects`. `emitted_layer_count` and
`filament_per_tool` accumulate across instances; `prev_layer_z`, `last_height_delta`,
`prev_role` and `current_tool` carry or reset per the contract below.

**Partitioning, not entity filtering.** Each `LayerCollectionIR` mixes objects.
For object `o` and layer row `r`:
- keep `ordered_entities` whose `region_key.object_id == o.id`, preserving their
  relative order (path optimisation already ordered them; do not re-sort);
- build an old-index → new-index map and **remap** `tool_changes[*].after_entity_index`,
  `z_hops[*].after_entity_index`, `retracts[*].after_entity_index`,
  `annotations[*]` (amended — see § Deviations items 5, 8 and 10: removed-entity
  anchors are dropped, trailing anchors re-seated, the row's first
  `after_entity_index == 0` annotation is a row-level copy, and a retract or z-hop
  at the row's last entity is a row-end motion event copied to every instance);
- filter `travel_moves` and `speed_profiles` by membership of the kept
  `entity_id`s;
- copy the row only when it has at least one kept entity; rows with no entity for
  `o` are omitted, so the object's Z sequence is its participation, not the global
  layer count.
The `apply_cross_layer_tool_rotation` remap is the working precedent for the
index-anchored tables. A filtered entity vector without the remap silently aliases
anchors (a retract lands after the wrong entity); a test must pin that.

**Per-instance state contract.**
- Carry: `filament_per_tool`, `emitted_layer_count`, the running `max_printed_z`, the
  `filament_used` array, and the tool the previous instance ended on (for the
  toolchange decision).
- Reset: `prev_role` (a `;TYPE:` marker at the first entity), `last_height_delta`
  (the first layer's `;HEIGHT:` uses the config's initial layer height), and the
  cross-layer tool rotation chain — canonical re-plans per object, so
  `prev_ending_tool` starts fresh per instance.
- `e_position` is neither reset nor re-based at the boundary: the inter-object
  block's `Retract` is **not** mirrored into it, because the serializer owns the E
  accounting and the incoming instance's first extrusion restores the retract, so
  re-basing would double-count (see § Deviations item 6).
- `current_tool` is not reset; the toolchange decision uses it, exactly as canonical
  `m_writer.need_toolchange(initial_extruder_id)` does.

**Inter-object block** (emitted when `finished_objects > 0`), in canonical order:
1. if the next instance's first tool differs from `current_tool`, a `ToolChange`
   (the serializer already emits the retract/`T<n>` around it and the pressure
   advance follows); otherwise a `Retract` with the current tool's retract length.
2. `Move { z: Some(max_printed_z + INTER_OBJECT_LIFT_MM) }` — a named constant
   `INTER_OBJECT_LIFT_MM = 5.0`, recorded divergence (canonical lifts to the running
   `m_max_layer_z` plus the **incoming** filament's per-filament `z_hop`; carrier 199).
3. `Move { x: next_start.x, y: next_start.y, z: None, f: travel_feedrate }`, where
   `next_start` is the **world-space XY bounding-box centre of the next instance** —
   the faithful analogue of canonical's target (see § Deviations item 3: canonical
   `travel_to(Point(0,0))` after `set_origin(instance.shift)` lands on the instance
   frame origin, which OrcaSlicer's 3MF loader recentres onto the placed bbox;
   measured 2026-12-01 on the installed binary with cubes and an asymmetric
   triangle). Compute it from `ObjectMesh` (mesh vertices through
   `ObjectMesh::transform`, the same world-placement routine
   `ObjectMesh::world_z_extent` uses), not from a first path point.
4. `Raw(";OBJECT:<object id>")` — a PnP-only marker, recorded divergence, used by the
   tests and harmless to OrcaSlicer's reader. It is emitted at the start of **every
   non-empty instance, including the first** (clarified 2026-12-01; see
   § Deviations), so an inter-object transition is immediately followed by the next
   instance's marker and AC-1's marker-order / AC-N2's per-instance claims are
   falsifiable. A degenerate instance (no kept rows) emits no marker.
No temperature commands: the emitter emits none today and the first-layer
temperatures come from `machine_start_gcode` placeholders in `machine-gcode-emit`;
carrier 199.

**Prime tower.** Canonical `DynamicPrintConfig::normalize_fdm_2` clears
`enable_prime_tower` for `print_sequence == by object && num_objects > 1` unless
smooth timelapse or wrapping detection is on (both rejected by `Print::validate`).
This port auto-enables the tower for multi-filament prints in `run_slice_shared`
(`crates/slicer-runtime/src/run.rs`); after that insert, when the mode is by-object
with more than one object, overwrite it to `false` in both the default resolved
config and every per-object entry, before `layer_planning_objects` and the
pipeline. The wipe-tower module reads `enable_prime_tower` and returns early when
false, so the tower entities and the emitter's `MissingToolchangePurge` /
pre-`T<n>` retract guard both self-disable.

**Progress and layer count.** `PrintMetadata.layer_count` becomes the number of
emitted layer rows across all instances (the sum), not the global-layer count.
`emit_end_of_slice_events` and the `; total layer number:` header follow it. The
`Phase::PerLayer` progress denominator (`plan.global_layers.len()`) is the slicing
phase, not emission, and stays as it is; the per-instance emission does not emit
per-layer progress events.

**Recorded divergences.**

1. **Object order** is `MeshIR.objects`, not canonical's mutable `arrange_order`.
   No arranger exists here; recorded, no carrier. (Canonical detail, from the
   2026-12-01 oracle read: `sort_object_instances_by_model_order` sorts with a
   non-stable `std::sort` and **no tie-break**, so equal `arrange_order` values are
   ordered arbitrarily upstream; `MeshIR.objects` order is strictly deterministic,
   which is the better answer under Rule 4.)
2. **No `set_origin`.** World coordinates. Canonical's inter-object travel target is
   literally `GCode::travel_to(Point(0, 0))` in the *incoming* instance's re-based
   frame — `set_origin(instance.shift)` runs **before** the transition — so it
   resolves to that instance's frame origin. OrcaSlicer's 3MF loader recentres each
   object's geometry onto its bounding box and carries the placement in `shift`, so
   on the installed binary the emitted target is the **placed instance's XY
   bounding-box centre** (measured 2026-12-01: `G1 X110 Y10` for a cube spanning
   x 100–120, y 0–20; `G1 X120 Y5` for a triangle spanning x 100–140, y 0–10 — the
   bbox centre, not the centroid and not the first path point). This port bakes
   placement into world-space geometry and stores no instance origin, so it computes
   the same target as the next instance's world-space XY bbox centre (from
   `ObjectMesh::transform`-placed vertices). Parity target; the divergence is the
   frame bookkeeping, not the emitted move.
3. **Inter-object completeness** (temperatures, `printing_by_object_gcode`,
   per-tool `z_hop`, M624) — carrier
   [199](../../specs/orca-feature-gap/issues/199-inter-object-block-completeness.md).
   Canonical's lift is `m_max_layer_z + z_hop` where `m_max_layer_z` is the **running
   max over everything printed so far** (monotone across instances) and `z_hop` is
   the **incoming** filament's per-filament value — not a per-tool max and not the
   next object's height. Measured on the installed binary (2026-12-01): the
   boundary lifts are small — a 0.4 mm retract/wipe lift to `layer_z + 0.4`, then
   the travel at `max_layer_z + 0.8` (the A1 preset's `z_hop`) — against this
   port's `INTER_OBJECT_LIFT_MM = 5.0` constant. Recorded (carrier 199 owns the
   real `z_hop` read).
   Also canonical brackets the transition with `m_enable_cooling_markers = false` and
   an avoid-crossing-perimeters one-shot toggle; the port's travel planner has no
   counterpart.
4. **Part-cooling** was computed whole-plate at `PostPass::LayerFinalization` before
   emission; canonical resets the cooling buffer per instance. Every instance
   receives its own copy of each row's fan commands (§ Deviations item 8), but the
   duty and slowdown they carry are plate-time-based, not instance-time-based.
   Carrier [200](../../specs/orca-feature-gap/issues/200-per-instance-cooling-layer-time.md).
5. **No `ToolOrdering`.** The per-object tool sequence is read from the
   post-`Layer::PathOptimization` `entity.tool_index` and `tool_changes`; the
   cross-layer rotation is reset per instance to approximate canonical's per-object
   re-plan. Recorded.
6. **Path optimisation runs whole-print** and its output is partitioned per object.
   Canonical disables island-level ordering under by-object; this port has no
   island tour, so the only observable difference is the ordering inside one
   object, which the per-object partition preserves. Recorded.
7. **No second-layer/PLR sequence** in the port, so nothing to reset. Recorded.
8. **`;OBJECT:<id>` marker** is a PnP addition for testability. Recorded.
9. **Nozzle-group publication.** The designated oracle checkout is OrcaSlicer plus
   engine-local commits; its by-object branch publishes a print-wide nozzle-group
   result (`Print::process`, fork commit "fix(engine): publish the nozzle group
   result for sequential prints"), which **upstream canonical does not**. This port
   has no nozzle-group machinery at all (that is packet
   `orca-feature-gaps_54_two-tier-extruder-and-tool-config-model` territory), so
   nothing is published either way. Recorded so a differential against the installed
   binary does not read it as a miss.
10. **The by-object gate counts instances, canonical's tower-off counts model
    objects.** Canonical's export loop is guarded on
    `print_sequence == ByObject && !has_wipe_tower`
    (`GCode::_do_export`), and `DynamicPrintConfig::normalize_fdm_2` clears
    `enable_prime_tower` only for `ByObject && num_objects > 1` where `num_objects`
    counts **model objects, not instances** — so one model object printed as several
    copies with multiple filaments keeps its tower and falls through to canonical's
    by-layer loop. The port keys both the driver and the tower-off rule on
    `MeshIR.objects` (one per 3MF build item, i.e. per instance) and runs the
    by-object loop per instance regardless. Recorded (Rule 4: the coupling is
    canonical's, the behaviour is strictly more faithful to the user's mode choice).

<!-- snippet: wasm-staleness -->
- Feeds guest WASM: run `cargo xtask build-guests --check` after edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness).

<!-- snippet: orca-delegation -->
## OrcaSlicer references

Read `OrcaSlicerDocumented/` through a subagent. Cite by function name, never line number.

- `src/libslic3r/GCode.cpp` — `GCode::_do_export`'s by-object branch, the
  single-object `GCode::process_layers` overload, `sort_object_instances_by_model_order`
  (read-only `arrange_order`), `set_origin`, the inter-object block,
  `island_level_ordering`.
- `src/libslic3r/Print.cpp` — `Print::process`'s per-object `ToolOrdering` and
  `print_object_instances_ordering`, the per-object-skirt hard error;
  `Print::validate`'s by-object pre-checks.
- `src/libslic3r/GCode/ToolOrdering.cpp` — `ToolOrdering(object, first_extruder)`,
  `sort_and_build_data`, `first_extruder`/`last_extruder`.
- `src/libslic3r/PrintConfig.cpp` — `printing_by_object_gcode` (default empty),
  `print_sequence`, `DynamicPrintConfig::normalize_fdm_2`'s tower-off rule.

## Acceptance criteria

Emitter-level fixtures live in a new `crates/slicer-gcode/tests/by_object_emission_tdd.rs`
(hand-built `Vec<LayerCollectionIR>`, no slice). End-to-end fixtures live in a new
`crates/slicer-runtime/tests/e2e/by_object_emission_e2e_tdd.rs` registered in
`tests/e2e/main.rs`. Each test comment names the canonical function.

- **AC-1** Object-major order. Two objects, each present in three global rows; the
  by-object emitter emits all three rows of object A before any row of object B. The
  `;Z:` sequence therefore contains a **decrease** at the instance boundary, and the
  `;OBJECT:<id>` markers appear in `MeshIR.objects` order. `cargo test -p
  slicer-gcode --test by_object_emission_tdd -- object_major_order`
- **AC-2** Side-table remap. A row with object A's entities at original indices
  `{0, 2}` and a retract/z-hop anchored at `after_entity_index = 2`, plus a
  `travel_move` and `speed_profile` keyed by A's `entity_id`: the filtered row has
  two entities, the retract/z-hop anchor is `1`, the travel/profile survive, and a
  `tool_change` anchored past the end is dropped rather than clamped. `cargo test -p
  slicer-gcode --test by_object_emission_tdd -- side_table_remap`
- **AC-3** Inter-object block. With the previous instance's last tool equal to the
  next instance's first tool, the block starts with a `Retract`; with different
  tools it starts with a `ToolChange`; either way it contains a Z move to
  `max_printed_z + 5.0`, a travel to the next instance's world-space XY
  bounding-box centre (canonical's instance origin as loaded — not `(0, 0)`, not
  the first extrusion point), and the `;OBJECT:` marker, in that order. `cargo test
  -p slicer-gcode --test by_object_emission_tdd -- inter_object_block`
- **AC-4** Tool-rotation reset. A two-instance fixture whose cross-layer rotation
  would chain tool A→B across the boundary must, under by-object, start the second
  instance with its own first tool and emit no rotation-induced tool change at the
  boundary; the by-layer run of the same fixture still chains. `cargo test -p
  slicer-gcode --test by_object_emission_tdd -- tool_rotation_resets_per_instance`
- **AC-5** Prime tower off. In `run_slice_shared`, a by-object print with two objects
  resolves `enable_prime_tower = false` in the default and every per-object config,
  and the emitted G-code contains no `;TYPE:Prime tower` section. `cargo test -p
  slicer-runtime --test e2e -- by_object_disables_prime_tower`. The consumer half of
  the claim (no `MissingToolchangePurge`) cannot fail on this single-filament
  fixture — the wipe-tower module skips every layer without a tool change — so it is
  pinned at emitter level by `two_tool_boundary_purge_guard_is_off`
  (`crates/slicer-gcode/tests/by_object_emission_tdd.rs`): a two-object fixture on
  different tools emits its boundary `ToolChange` and returns `Ok` with
  `enable_prime_tower = false`, while the same fixture with
  `enable_prime_tower = true` and no purge returns
  `Err(GCodeEmitError::MissingToolchangePurge)` — proving the guard is live and the
  tower-off is what keeps a by-object multi-tool run alive. `cargo test -p
  slicer-gcode --test by_object_emission_tdd -- two_tool_boundary_purge_guard_is_off`
- **AC-6** Layer count. A two-instance fixture with 3 and 2 contributing rows emits
  `; total layer number: 5`, `PrintMetadata.layer_count == 5`, and five
  `;LAYER_CHANGE` markers. `cargo test -p slicer-gcode --test by_object_emission_tdd
  -- layer_count_is_per_instance_sum`
- **AC-7** End-to-end by-object slice. Two loader-built `20mm_cube.obj` copies with a
  100 mm X separation slice successfully with `print_sequence = "by object"` (no
  fail-closed error), the `;Z:` sequence resets once, and a re-run is byte-identical.
  `cargo test -p slicer-runtime --test e2e -- by_object_slice_emits_and_is_deterministic`
- **AC-8** Single-object by-object equals by-layer. One object sliced with `"by
  object"` and with `"by layer"` produces byte-identical G-code except the
  `print_sequence` config line. `cargo test -p slicer-runtime --test e2e --
  single_object_by_object_matches_by_layer`
- **AC-N1** By-layer is mode-gated off. A two-object scene whose arrangements would
  be object-major under `"by object"` keeps a strictly non-decreasing `;Z:` sequence
  and no `;OBJECT:` marker under the default `"by layer"`. `cargo test -p
  slicer-gcode --test by_object_emission_tdd -- by_layer_never_partitions`
- **AC-N2** Empty and degenerate instances. An object whose `mesh` has no triangles
  contributes no rows, no `;OBJECT:` marker and no layer count; the remaining
  objects still emit object-major and the run does not panic. `cargo test -p
  slicer-gcode --test by_object_emission_tdd -- degenerate_instance_is_skipped`
- **AC-N3** No anchor aliasing. A retract anchored at the last original entity of an
  object that the filter keeps only partially must not fire after an unrelated
  entity; the emitter's post-emit assertion (or a test-side command-sequence
  assertion) fails if a `Retract` appears at the wrong position. `cargo test -p
  slicer-gcode --test by_object_emission_tdd -- no_anchor_aliasing`

## Verification

Capture every `cargo test` run with `2>&1 | tee target/test-output.log`
(AGENTS.md §Test Discipline).

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-fmt`
- `cargo xtask check-test-quality --report`
- `cargo xtask build-guests --check` (exit 0; no WIT change is expected)
- `cargo test -p slicer-gcode --test by_object_emission_tdd`
- `cargo test -p slicer-runtime --test e2e -- by_object`
- `cargo test -p slicer-runtime --test e2e -- slice_end_to_end` (by-layer regression)
- `cargo test -p slicer-runtime --test unit -- sequential_print` (packet 57's gate)
- The Rule 8 live differential table (plan § Rule 8) is pasted into the closure
  record.

## Docs impact

- `docs/01_system_architecture.md` § pipeline tiers: one sentence that
  `PostPass::GCodeEmit` has two orders (layer-major by default, object-major under
  `print_sequence = "by object"`). Check: `rg -q 'object-major' docs/01_system_architecture.md`.
- `docs/09_progress_events.md`: `PrintMetadata.layer_count` is the sum of the
  per-instance layer rows under by-object. Check: `rg -q 'per-instance' docs/09_progress_events.md`.
- `docs/DEVIATION_LOG.md`: **DEV-103** already records that
  `printing_by_object_gcode` needs a by-object path; amend its row to name packet 58
  and ticket 199 as the carrier. Re-derive the highest `DEV-###` at edit time; do not
  create a new id unless the amendment needs one.
- `docs/15_config_keys_reference.md`: no change (packet 57 owns the keys).

## Open questions

- `None.` Both `[FWD]` items in packet 57 remain owned there.

### Rule 8 live differential (2026-12-01)

Installed `C:\Program Files\OrcaSlicer\orca-slicer.exe`, **2.5.1** (G-code header
`; generated by OrcaSlicer 2.5.1`; vendor cache stamp `2.8.0.16` = staged
`target/orca-vendor` `BBL.json` `02.08.00.16`, prepared by
`docs/specs/_OLD/perf-vs-orca/evidence/orca-rig-repair/prepare_orca_vendor.ps1 -RepoRoot <abs path>`);
the packet-57 record's "2.5.0-beta" is the upstream **vendor tag**, not the binary
version. Presets: `Bambu Lab A1 0.4 nozzle` / `0.20mm Standard @BBL A1` /
`Bambu PLA Basic @BBL A1` (plus `Bambu PLA Matte` for the multi-filament case).
Models generated under `target/scratch/orca-diff-58/make_models.py`: `two_cubes.3mf`
(two 20 mm cubes as two build items, 100 mm X separation), a multi-filament variant
(`Metadata/model_settings.config` per-object extruder 1/2), an asymmetric-triangle
probe, and `single_cube.3mf`.

```
orca-slicer.exe --slice 0
  --load-settings "<machine>;<process>" --load-filaments "<filament>[;<filament2>]"
  "--print-sequence=by object" --arrange=0
  --outputdir <dir> <model>.3mf
```

`--arrange=0` is mandatory (proven: without it Orca relocates the scene); reruns are
byte-identical. Port column = this packet's passing cases (test names in
`crates/slicer-gcode/tests/by_object_emission_tdd.rs` and
`crates/slicer-runtime/tests/e2e/by_object_emission_e2e_tdd.rs`).

| Case (plan § Rule 8) | Model | OrcaSlicer 2.5.1 | Port | Agree? |
|---|---|---|---|---|
| 1 Object order | `two_cubes.3mf`, by object | exit 0; `; printing object Object_1 id:0 copy 0` ×100 then `Object_2` ×100; layer numbering monotone 1→200 (never resets); Z 20 → 0.2 **once** | `object_major_order` / `by_object_slice_emits_and_is_deterministic`: A's 3 rows before B's, `;Z:` decrease exactly once, `;OBJECT:` markers in `MeshIR.objects` order | yes (dialect differs: `;OBJECT:` PnP marker vs `; printing object` + `M624/M625`; port restarts the per-instance `;Z:` ladder, Orca numbers layers monotonically) |
| 2 Inter-object block | same run | literal (`target/scratch/orca-diff-58/case2_block.txt`): retract `G1 E-.63661 F1800` + wipe → `G1 Z20.4` (0.4 lift) → `G1 Z20.8` → `G1 X110 Y10 Z20.8` (**bbox centre** of the x 100–120 / y 0–20 cube) → `M104 S220`, `M106 S0` → layer change → first extrusion at the object's start. Multi-filament: `T1` + AMS `change_filament_gcode` flush (no tower geometry). No `M140/M190/M109`; `printing_by_object_gcode` resolved empty | `inter_object_block`: `Retract` (same tool) or `ToolChange` (+ pressure advance) → `Move z = running max_printed_z + INTER_OBJECT_LIFT_MM (5.0)` → `Move xy` = next instance's placed **XY bbox centre** (hand-derived `(110, 10)` for the same cube) → `;OBJECT:` marker → first extrusion (E accounting pinned) | **partial** — order, retract/toolchange decision, "travel to the instance origin, never (0,0)", and "temps absent" agree; deltas: lift constant 5.0 vs canonical `m_max_layer_z +` incoming filament `z_hop` (measured 0.4–0.8; divergence 3, carrier 199), boundary `M104`/`M106 S0` and `printing_by_object_gcode` absent (carrier 199; fan-off half also 200), AMS flush left to the toolchange path (ticket 201 item 2 / 199) |
| 3 No prime tower | multi-filament pair, by object vs by layer | by object: resolved `enable_prime_tower = 0` (auto-disabled from the preset's `1`), **0** `; FEATURE: Prime tower`, 0 `WIPE_TOWER` markers, one boundary `T1`; by layer: `= 1`, 249 tower features, 498 markers | `by_object_disables_prime_tower`: `enable_prime_tower == false` in the default (CONFIG_BLOCK `= 0`) and every per-object `RegionMapIR` config (fixture authors `true` globally **and** on `cube#1`, so the override is load-bearing — mutation-checked), no `;TYPE:Prime tower`, run `Ok` (no `MissingToolchangePurge`) | yes |
| 4 Layer count | `two_cubes.3mf` (2 × 100 layers) | `; total layer number: 200` (sum) vs 100 by layer; 200 vs 100 `; CHANGE_LAYER`; `M73 L<n>` 200 vs 100 | `layer_count_is_per_instance_sum` (3+2 rows): `; total layer number: 5`, `PrintMetadata.layer_count == 5`, five `;LAYER_CHANGE`; by-layer control 3 | yes |
| 5 Single object | `single_cube.3mf`, both modes | **not byte-identical**: `fc` exit 1; config differs in 2 keys only; body deltas = `{if print_sequence != "by object"}` timelapse/machine-end template blocks (100 vs 0 `SKIPPABLE_START`), cooling feedrates (`F10655` vs `F13548`; identical with `--slow-down-layer-time=0`), `M73 P/R` placement | `single_object_by_object_matches_by_layer`: byte-identical except the `print_sequence` config line | **no — recorded** (packet § Deviations item 4): canonical's delta is template-conditionals + per-mode layer-time + progress placement; carriers [199](../../specs/orca-feature-gap/issues/199-inter-object-block-completeness.md), [200](../../specs/orca-feature-gap/issues/200-per-instance-cooling-layer-time.md), 180/181, and ticket [201](../../specs/orca-feature-gap/issues/201-by-object-template-conditionals.md) (filed from this run). AC-8 stays the port's interim invariant |

Where the installed binary and the oracle source were compared they **agree** (the
travel target resolves to the instance origin = placed bbox on the 3MF import path;
the template conditionals are in the oracle's own machine profiles, re-derived at
201's filing), so no binary-vs-source ticket is owed. Incidental CLI findings:
`--version` is rejected and `--help` is silent (version read from the G-code header);
`--time-lapse-gcode=` with an empty `=`-value swallows `--outputdir` (use the
two-token form). Evidence: `target/scratch/orca-diff-58/` (manifest, per-case
outputs, `case2_block.txt`, `fc_result.txt`).

## Deviations

Recorded 2026-12-01. Items 1–2 are packet-defect fixes from swarm planning, before
any implementation dispatch; item 3 is a Rule 8 evidence correction; items 4–6 are
implementation clarifications; items 7–8 are review-driven behaviour changes (with
item 9 noting the same round's smaller fixes); items 10–11 are from review round 3
(one behaviour change, one recorded gap). None changes scope.

1. **Step ordering (plan § Ordering).** The plan's original Step 1 removed packet
   57's fail-closed rejection first, contradicting ticket
   [196](../../specs/orca-feature-gap/issues/196-implement-by-object-emission.md)'s
   later Progress note ("keep packet 57's fail-closed rejection in `run_slice_shared`
   until the emitter's by-object branch and the inter-object block are verified …
   Remove it as the last verified step"). Execution order is now 2 → 3 → 4 → 5a →
   1 → 5b → 6, and the plan's Step 5 is split into 5a (emitter: layer count +
   `by_object_emission_tdd`) and 5b (e2e + packet-57 fallout, after Step 1).
2. **`;OBJECT:<id>` marker policy.** The design note put the marker inside the
   inter-object block, gated on `finished_objects > 0`, which makes AC-1's "the
   `;OBJECT:<id>` markers appear in `MeshIR.objects` order" and AC-N2's "contributes
   … no `;OBJECT:` marker" vacuous for the first instance (only one marker could
   ever exist). Ruled: the marker is emitted at the start of every non-empty
   instance including the first; the transition block (retract/toolchange, lift,
   travel) is immediately followed by the next instance's marker, which keeps AC-3's
   "… and the `;OBJECT:` marker, in that order" reading intact. No scope change.

Also corrected as a stale ledger fact: `Depends on` named packet 57 as `draft`; it is
`status: implemented` as of 2026-12-01.

3. **Inter-object travel target (2026-12-01, after the Rule 8 OrcaSlicer-side
   evidence run).** The design note originally targeted "the first point of the next
   instance's first entity" and recorded canonical's `travel_to(Point(0, 0))` as a
   frame-relative target "with no counterpart". The installed OrcaSlicer 2.5.1
   disproves the premise: the emitted travel is the placed instance's **XY
   bounding-box centre** (`G1 X110 Y10` for a cube spanning x 100–120 / y 0–20;
   `G1 X120 Y5` for an asymmetric triangle spanning x 100–140 / y 0–10 — bbox centre,
   not the centroid, not a first path point), i.e. canonical's instance frame origin,
   which Orca's 3MF loader recentres onto the bbox while carrying placement in
   `shift`. The port has the same quantity derivable (`ObjectMesh` world-placement
   vertices), so the target is now the next instance's world-space XY bbox centre —
   parity, not divergence. AC-3's expected target was amended accordingly. Evidence:
   `target/scratch/orca-diff-58/case2_block.txt`, `out/asym_byobject/plate_1.gcode`.
4. **AC-8 is a port-internal mode-gating invariant, not a canonical-equality
   claim.** The Rule 8 evidence run shows the installed OrcaSlicer's single-object
   `by object` and `by layer` outputs are **not** byte-identical (config aside): the
   machine templates wrap `time_lapse_gcode` and `machine_end_gcode` in
   `{if print_sequence != "by object"}` (by-layer carries 100 per-layer timelapse
   blocks, by-object zero), the cooling feedrates differ because the layer-time
   model counts those blocks, and `M73 P/R` placement differs. Those deltas map to
   carriers [199](../../specs/orca-feature-gap/issues/199-inter-object-block-completeness.md),
   [200](../../specs/orca-feature-gap/issues/200-per-instance-cooling-layer-time.md),
   tickets 180/181's cooling family, and ticket 201 (filed for the template
   conditionals). Do not "fix" AC-8 to match Orca without landing those carriers.
5. **Trailing anchors survive the partition; removed-entity anchors do not
   (2026-12-01, Step 3 implementation clarification).** The plan's "drop an anchor
   that points past the kept set (never clamp)" and "annotations whose anchor entity
   was removed are dropped" are two distinct rules, and the implementation needs
   both: an anchor on a **removed** entity is dropped (all four index-anchored
   tables), while a **trailing** anchor (`after_entity_index` at/past the row's last
   entity — the production part-cooling fan-off annotation uses `u32::MAX`) is
   re-seated to the kept count so `emit_instance`'s `anchor >= entity_count`
   trailing classification still fires it; dropping it would lose the fan-off for
   the instances that print that row. Coverage is narrower than "after every
   object": `PartCooling::run_finalization`
   (`modules/core-modules/part-cooling/src/lib.rs`) pushes its single `u32::MAX`
   `M107` on the **global** last row only, so the trailing copy reaches only the
   instances that print that row — when objects differ in height and the tallest is
   not printed last, the last instance ends with the part fan on (review round 3,
   finding F3; unmeasured; carrier
   [200](../../specs/orca-feature-gap/issues/200-per-instance-cooling-layer-time.md)).
   `tool_changes`/`z_hops`/`retracts` trailing anchors
   are dropped (AC-2), which is behaviour-preserving because those tables are looked
   up by live entity index. AC-2's "a tool_change anchored past the end is dropped
   rather than clamped" is unchanged.
6. **The boundary `Retract` is deliberately not mirrored into `state.e_position`
   (2026-12-01, Step 4).** `DefaultGSerializer::serialize_commands_chunk`
   (`crates/slicer-gcode/src/serialize.rs`) subtracts the retract `length` from its
   own `e_accumulator`, and `emit_instance` never mirrors retracts into
   `e_position` (an entity's `Retract`/`Unretract` pair cancels; the synthesised
   pre-`T<n>` retract is recovered by the next extrusion's E). Canonical emits an
   explicit `GCodeWriter::unretract` before the incoming object's first extrusion;
   here that restoration is folded into that extrusion's E. Re-basing `e_position`
   at the boundary would double-count and leave the next instance `length` short —
   pinned by `inter_object_block`'s serialized-E assertion (mutation-checked).
7. **Shared plate-level entities print with the first emitting instance (ruled and
   implemented 2026-12-01, post-review).** Entities whose `region_key.object_id`
   matches no `ObjectMesh` — skirt-brim stamps `"brim"` / `"__skirt__"`, and
   `"__belt_purge_tower__"` likewise — were silently dropped by the partition (review
   finding, severity critical: a default-on brim/skirt vanished from by-object
   output). Ruled: shared entities are kept and attach to the first instance in
   `objects` order whose own partition is non-empty, with their row-relative order
   preserved; degenerate instances still contribute nothing (AC-N2 unchanged).
   Canonical places per-object skirt/brim with each object; this port's merged
   entities carry no object identity, so they print once, with the first instance.
   The per-object placement gap belongs to packet
   `orca-feature-gaps_08_skirt-type-and-draft-shield-keys` and ticket
   [197](../../specs/orca-feature-gap/issues/197-compute-object-skirt-offset-in-sequential-validator.md).
   Pinned by `shared_entities_print_with_first_instance` plus the e2e `;TYPE:Brim` /
   `;TYPE:Skirt` presence assertions.
   Known topology (review round 2, severity low): a shared row is copied to the
   first emitting instance even when that object has no geometry in it, so a skirt
   taller than one layer, a draft-shield-like skirt, or a belt purge tower
   (`"__belt_purge_tower__"`; belt plus by-object is not rejected by
   `crates/slicer-runtime/src/sequential_print.rs`) prints inside the first
   instance up to plate height before the next object starts on the bed.
   `max_printed_z` includes those rows, so the inter-object lift is still safe.
   Harmless at the default skirt height of 1 layer; other heights unmeasured.
8. **The row's first anchor-0 annotation copies to every instance (ruled and
   implemented 2026-12-01, post-review; narrowed in review round 2).**
   `FinalizationOutputBuilder::push_fan_speed` (`crates/slicer-sdk/src/traits.rs`)
   anchors each layer's fan command at `after_entity_index: 0`, which the partition
   attributed to whichever object owned entity 0 — so every instance after the
   first printed with the fan off (review finding, severity high). Ruled: **only the
   first** annotation in a row with `after_entity_index == 0` is row-level and is
   copied into every instance's copy of the row, its anchor staying `0` (after that
   copy's first entity, mirroring the unpartitioned position). Any later anchor-0
   annotation in the same row follows the normal per-entity remap and stays with
   the object that owns entity 0. Trailing (`u32::MAX`) annotations already copy to
   every instance (item 5); annotations anchored at a specific kept entity still
   follow that entity; anchors on removed entities are still dropped.
   The rule rests on a producer contract: `PartCooling::run_finalization`
   (`modules/core-modules/part-cooling/src/lib.rs`) pushes exactly one layer-duty
   annotation per row via `push_fan_speed` **before** any overhang bump/restore, so
   in a multi-entity row the first anchor-0 annotation is the layer duty
   (single-entity rows can carry a path-optimization comment first —
   `; path-optimization layer …`, pushed by the `Layer::PathOptimization` commit in
   `crates/slicer-runtime/src/layer_executor.rs` at the end-of-layer anchor, which is
   `0` there, before part-cooling runs; harmless, since such a row reaches exactly
   one instance; review round 3, finding F4). Its
   overhang-fan bump lands at anchor 0 when the bridge run starts at row index 0 or
   1, so the round-1 rule ("every anchor-0 annotation is row-level") leaked that
   bump across objects. Round-2 reproduction: row `[a:OuterWall, a:BridgeInfill,
   a:BridgeInfill, a:OuterWall, b:OuterWall]` with
   `[M106 S100@0, M106 S255@0, M106 S100@2]` — before the fix, B received A's
   `M106 S255` bump. The fan **values** stay plate-time-based — divergence 4 is
   unchanged in substance: each instance receives the same plate-time-derived duty.
   Pinned by `row_level_fan_annotations_reach_every_instance` and
   `bridge_fan_bump_is_not_copied_across_instances`
   (`crates/slicer-gcode/tests/by_object_emission_tdd.rs`).
9. **Smaller fixes in the same post-review round (2026-12-01).** The opening
   pressure-advance tool is now derived from the first emitting instance's first
   entity under by-object, and
   `side_table_remap` gained a true `u32::MAX` trailing `tool_change` case alongside
   AC-2's past-the-end one. Count correction: the fix-wave commit message said
   "2 new tests + 2 extended"; the file gained 4 new tests with `side_table_remap`
   extended — 9 → 13 `#[test]` functions in `by_object_emission_tdd`.
10. **Row-end motion events copy to every instance (ruled 2026-12-01, review
    round 3).** The `Layer::PathOptimization` commit
    (`crates/slicer-runtime/src/layer_executor.rs`) anchors its deferred layer-change
    retract and z-hop at the row's last entity index (`ordered_entities.len() - 1`) —
    a live index, not a trailing one — so the partition attributed them to whichever
    object owned that entity, and every other instance changed layer with no retract
    and no lift (review finding F1, severity medium; measured on a two-cube by-object
    slice: `E-` retract lines 2 vs 198 and `G0 Z` hops 3 vs 198 across the
    instances, where by-layer emits one block per row). Ruled: a `retracts` or
    `z_hops` entry anchored at the row's last entity is a **row-end motion event**,
    copied into every instance's copy of the row and re-seated at that copy's last
    kept entity. `tool_changes` and `annotations` at that anchor keep their existing
    rules (AC-2's `side_table_remap` pins the tool-change drop; item 5 covers
    annotations); `travel_moves` are **not** copied — the deferred travel's target is
    one object's geometry (measured `X100.225 Y0.225`, inside cube#1 on a two-cube
    scene), and the by-layer run already exhibits that pre-existing quirk. Canonical
    retracts and lifts on every layer change per object (`GCode::change_layer`,
    `src/libslic3r/GCode.cpp`). Pinned by
    `layer_change_retract_and_zhop_reach_every_instance`
    (`crates/slicer-gcode/tests/by_object_emission_tdd.rs`).
    Two known limits (review round 4). (a) The rule matches the producer's anchor,
    which is a **stale snapshot**: the `LayerStageCommit::PathOptimization` arm of
    `apply` (`crates/slicer-runtime/src/layer_executor.rs`) stamps `len() - 1` at
    commit time and later stages add entities to the row (skirt/brim on layer 0), so
    the anchor ends mid-row and the copy misses those rows — measured: the second
    instance's row 0 carries 0 retracts / 0 z-hops against 1 for the first. A
    pre-existing producer defect; ticket
    [202](../../specs/orca-feature-gap/issues/202-pathopt-end-of-layer-anchor-goes-stale.md)
    owns the fix. (b) The row-end copy cannot distinguish the layer-change
    retract/unretract pair from an inter-region one (both stamp `row_last`), so each
    instance carries every row-end pair — they are paired, so the net E is zero and
    the cost is one no-op retract/unretract per row per instance (review round 4,
    finding N3; unmeasured beyond the two-cube scene).
11. **Cross-boundary fan bumps follow their anchored entity (recorded, carrier
    200).** Review finding F2 (severity low/medium, measured with an emitter probe):
    row `[a:OuterWall, b:BridgeInfill, b:OuterWall]` with
    `[M106 S100@0, M106 S255@0, M106 S100@1]` — part-cooling's overhang bump is
    anchored at `run_start - 1` ("after entity k−1" really means "before entity k"),
    so the partition gives it to the owner of the *previous* entity: A receives the
    bump without its restore, and B's bridge runs at the layer duty. The symmetric
    case (a restore at an object boundary) wants the opposite side, so no anchor-side
    rule can fix both without an intent marker in the annotation model. Recorded
    under carrier
    [200](../../specs/orca-feature-gap/issues/200-per-instance-cooling-layer-time.md)
    (per-instance cooling owns per-object fan semantics; canonical resets the cooling
    buffer per instance). Pinned by `bridge_bump_owner_follows_the_anchored_entity`
    (`crates/slicer-gcode/tests/by_object_emission_tdd.rs`) — a pin of the recorded
    behaviour, not an endorsement of it. Frequency on real models: unmeasured.
