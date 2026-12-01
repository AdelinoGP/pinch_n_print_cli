# Implementation Plan: by-object emission

Ordering (corrected 2026-12-01 at swarm planning; see `packet.spec.md` § Deviations):
Step 2 (emitter per-instance seam) → Step 3 (partition + remap) → Step 4
(inter-object block) → Step 5a (layer count + emitter-level tests) → Step 1 (host
config + fail-closed removal) → Step 5b (e2e tests and packet-57 fallout) → Step 6
(docs and gates). **Step 1's fail-closed removal runs late on purpose**: ticket
[196](../../specs/orca-feature-gap/issues/196-implement-by-object-emission.md)'s
Progress note requires packet 57's fail-closed rejection to stay in
`run_slice_shared` until the emitter's by-object branch and the inter-object block
are verified — removing it earlier would let a by-object slice silently emit
layer-major, the exact state packet 57 exists to prevent. Each step leaves the tree
compiling; Steps 2–5a are best developed test-first against the hand-built emitter
fixtures.

**Canonical functions to read before coding (Authoring Rule 8).**

- Oracle: `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`. Re-derive the
  path; it is the sibling checkout, not in-tree and not the GUI-only fork.
- `src/libslic3r/GCode.cpp`: `GCode::_do_export`'s by-object branch,
  `GCode::process_layers` (both overloads), `GCode::set_origin`,
  `sort_object_instances_by_model_order`, `island_level_ordering`.
- `src/libslic3r/Print.cpp`: `Print::process`'s per-object `ToolOrdering` and
  `print_object_instances_ordering`; `Print::validate`'s by-object gate.
- `src/libslic3r/GCode/ToolOrdering.cpp`: `ToolOrdering(object, first_extruder)`,
  `sort_and_build_data`, `first_extruder`/`last_extruder`.
- `src/libslic3r/PrintConfig.cpp`: `printing_by_object_gcode`, `print_sequence`,
  `DynamicPrintConfig::normalize_fdm_2`'s tower-off rule.
- Cite by file and function only, never by line number.

## Rule 8 differential (closure evidence, not a CI test)

Run the installed `orca-slicer.exe` (verify the version at claim time) on a two-object
scene — two 20 mm cubes 100 mm apart in X — with `--print_sequence "by object"` and
paste the port-vs-Orca table into the closure record. Cases:

1. Object order: both emit all of object 0 before object 1 (Z resets once).
2. Inter-object block: retract or toolchange, Z above the tallest printed layer,
   a travel toward the next object, then its first extrusion.
3. No prime tower: a multi-filament by-object scene emits no tower entities.
4. Layer count: `; total layer number:` equals the sum of the per-object layer rows.
5. Single object: by-object and by-layer G-code agree except the config line.

Where the installed binary and the oracle source disagree, record both versions and
file a ticket; do not pick silently.

## Rule 9 follow-ups

These deferrals are filed. Re-derive each status at closure; do not quote a number
that is not on disk.

1. [199 — Complete the by-object inter-object block](../../specs/orca-feature-gap/issues/199-inter-object-block-completeness.md):
   first-layer temperatures, `printing_by_object_gcode` with `current_object_idx`,
   the per-tool `z_hop`, the M624 mask. Carrier for divergence 3.
2. [200 — Per-instance cooling and layer-time model](../../specs/orca-feature-gap/issues/200-per-instance-cooling-layer-time.md):
   carrier for divergence 4.
3. Per-object skirts and `draft_shield` stay with packet
   `orca-feature-gaps_08_skirt-type-and-draft-shield-keys` and ticket 197.
4. Per-object `extruder` stays with ticket 198.
5. An explicit `arrange_order` carrier: not filed — there is no arranger, and
   `MeshIR.objects` order is the only ordering the port owns. Re-open only if an
   arranger lands.

## Step 1: Force the tower off and remove the fail-closed rejection

**Executes after Step 5a** (see Ordering): the fail-closed rejection is removed only
once the emitter's by-object branch and inter-object block are verified by
`by_object_emission_tdd`. The prime-tower half is unconditional and belongs to this
step as written.

- **Objective:** make a validated by-object slice proceed, and suppress the prime
  tower exactly as canonical normalization does.
- **Surface:** `crates/slicer-runtime/src/run.rs`, in `run_slice_shared`:
  - after the existing multi-filament auto-enable of `enable_prime_tower` and after
    `resolve_runtime_scopes`, read
    `default_resolved_config.sequential_print_config()`; when it is `ByObject` and
    `mesh_ir.objects.len() > 1`, set `enable_prime_tower = false` in the default
    resolved config and in every entry of `resolved_configs_map` **before**
    `layer_planning_objects` and the pipeline;
  - delete the `if sequential.print_sequence == ByObject { return Err(...) }` block
    and the `emission_not_implemented_message` export it used.
- **Tests:** extend `crates/slicer-runtime/tests/e2e/sequential_print_gate_e2e_tdd.rs`
  (packet 57) so the valid-arrangement case now slices instead of erroring; move the
  by-object success assertions to the new packet-58 e2e file if the file grows.
- **Verify:** `cargo test -p slicer-runtime --test e2e -- sequential_print_gate`
- **Done when:** a valid two-object by-object slice reaches the emitter, and
  `enable_prime_tower` is false in the resolved configs the modules see.

## Step 2: Extract the per-instance emission seam

- **Objective:** make the emitter able to run one object's rows at a time without
  changing the default path.
- **Surface:** `crates/slicer-gcode/src/emit.rs`:
  - extract the per-layer walk of `emit_from_reconciled_layers` into
    `fn emit_instance(&self, rows: &[LayerCollectionIR], commands: &mut Vec<GCodeCommand>,
    state: &mut EmitState) -> Result<InstanceSummary, GCodeEmitError>`, with
    `EmitState` holding `current_tool`, `e_position`, `prev_layer_z`,
    `last_height_delta`, `prev_role`, `filament_per_tool`, `filament_used_mm`,
    `emitted_layer_count` and `max_printed_z`;
  - add the driver: `print_sequence == ByObject && objects.len() > 1` iterates
    `objects` in order, builds that object's rows (Step 3), calls `emit_instance`,
    and inserts the inter-object block (Step 4); otherwise the existing single pass
    runs unchanged;
  - read the mode once from `self.resolved_config.sequential_print_config()` (the
    emitter already holds the resolved config) and make a config error a
    `GCodeEmitError` variant, not a panic;
  - the by-object driver needs the object list. Add two **defaulted** trait methods,
    `emit_gcode_for(&self, layers: &[LayerCollectionIR], objects: &[ObjectMesh])` and
    `emit_gcode_owned_for(&self, layers: Vec<LayerCollectionIR>, objects: &[ObjectMesh])`,
    whose defaults ignore `objects` and call the existing methods, so every mock and
    test emitter keeps compiling; `DefaultGCodeEmitter` overrides both. `postpass.rs`
    calls the `_for` variants with `blackboard.mesh().objects` (the blackboard is
    already a parameter); `pipeline.rs` threads no new state.
- **Fallout:** the existing `DefaultGCodeEmitter::emit_gcode` implementations and
  their tests stay valid through the defaults; the runtime call sites switch to the
  `_for` variants. Keep the by-layer command sequence byte-identical;
  `slice_end_to_end` is the guard.
- **Verify:** `cargo test -p slicer-gcode --test gcode_emit_tdd`;
  `cargo test -p slicer-runtime --test e2e -- slice_end_to_end`
- **Done when:** the default path is byte-identical and the seam is callable with a
  filtered row set.

## Step 3: Partition the rows and remap the side tables

- **Objective:** give each instance its own row set, correctly anchored.
- **Surface:** `crates/slicer-gcode/src/emit.rs`, a new `partition_instance_rows`
  helper:
  - keep `ordered_entities` whose `region_key.object_id` matches, preserving order;
  - old→new index map; remap `tool_changes`, `z_hops`, `retracts`, `annotations`;
    drop an anchor that points past the kept set (never clamp); `annotations` whose
    anchor entity was removed are dropped (annotation rules amended:
    `packet.spec.md` § Deviations items 5 and 8; row-end retract/z-hop copy:
    item 10);
  - filter `travel_moves` and `speed_profiles` by kept `entity_id`;
  - omit a row with no kept entity;
  - reset the cross-layer tool rotation carry per instance (apply
    `apply_cross_layer_tool_rotation` to the per-object row set, not the whole
    vector).
- **Tests:** the emitter-level `side_table_remap`, `object_major_order`,
  `tool_rotation_resets_per_instance` and `no_anchor_aliasing` cases (AC-1–AC-4,
  AC-N3).
- **Verify:** `cargo test -p slicer-gcode --test by_object_emission_tdd`
- **Done when:** the filtered rows carry exactly their own anchors and the
  by-object command sequence is object-contiguous.

## Step 4: Emit the inter-object block

- **Objective:** reproduce canonical's transition between instances, minus the
  producers deferred to ticket 199.
- **Surface:** `crates/slicer-gcode/src/emit.rs`, in the driver:
  - `INTER_OBJECT_LIFT_MM = 5.0` (named constant, divergence 3);
  - if the next instance's first tool differs from `state.current_tool` →
    `GCodeCommand::ToolChange`; else `GCodeCommand::Retract` with the current tool's
    retract length;
  - `Move { x: None, y: None, z: Some(state.max_printed_z + INTER_OBJECT_LIFT_MM) }`;
  - `Move { x: Some(next_start.x), y: Some(next_start.y), z: None, f: travel_feedrate }`
    where `next_start` is the next instance's **world-space XY bounding-box centre**
    (canonical's instance origin as OrcaSlicer loads it; measured `G1 X110 Y10`),
    computed from `ObjectMesh::transform`-placed vertices — superseding the original
    first-path-point target (`packet.spec.md` § Deviations item 3);
  - `Raw(";OBJECT:<id>")`.
- **Tests:** `inter_object_block` (AC-3).
- **Verify:** `cargo test -p slicer-gcode --test by_object_emission_tdd -- inter_object_block`
- **Done when:** the block's order and targets are pinned by test and the by-object
  G-code does not travel to `(0, 0)`.

## Step 5a: Layer count and the emitter-level test matrix

- **Objective:** make progress accounting per-instance and close the emitter-level
  test matrix. Runs before Step 1 (see Ordering).
- **Surface:**
  - `emit_from_reconciled_layers` sets `PrintMetadata.layer_count` to the number of
    emitted instance rows (the sum), not the global row count;
  - complete `crates/slicer-gcode/tests/by_object_emission_tdd.rs` (started in
    Steps 3–4) with the AC-6, AC-N1 and AC-N2 cases.
- **Fallout:** any test asserting `PrintMetadata.layer_count` for a by-object run
  (none today; by-layer unchanged). The `; total layer number:` header and `M73`
  follow the metadata.
- **Verify:** `cargo test -p slicer-gcode --test by_object_emission_tdd`;
  `cargo test -p slicer-runtime --test e2e -- slice_end_to_end`
- **Done when:** AC-1–AC-4, AC-6 and AC-N1–AC-N3 all pass and the by-layer path is
  byte-identical.

## Step 5b: End-to-end tests and packet-57 fallout

Runs after Step 1 (its e2e cases need the fail-closed rejection gone).

- **Objective:** close the end-to-end matrix and retire packet 57's interim.
- **Surface:**
  - remove packet 57's fail-closed assertion from
    `crates/slicer-runtime/tests/e2e/sequential_print_gate_e2e_tdd.rs` and keep the
    collision cases (the valid-arrangement case must now slice instead of erroring);
  - new `crates/slicer-runtime/tests/e2e/by_object_emission_e2e_tdd.rs` (AC-5,
    AC-7, AC-8) registered with a `mod` line in
    `crates/slicer-runtime/tests/e2e/main.rs` (aggregated binary — an unregistered
    file silently compiles to zero tests).
- **Verify:** `cargo test -p slicer-runtime --test e2e -- by_object`;
  `cargo test -p slicer-runtime --test e2e -- sequential_print_gate`;
  `cargo test -p slicer-runtime --test e2e -- slice_end_to_end`
- **Done when:** every AC in the spec has a passing case and packet 57's suite is
  green with the new behaviour.

## Step 6: Docs, deviation amendment and gates

- **Objective:** leave the tree documented, honest and green.
- **Surface:**
  - `docs/01_system_architecture.md` — the two emission orders;
  - `docs/09_progress_events.md` — the per-instance layer count;
  - `docs/DEVIATION_LOG.md` — amend the existing `DEV-103` row (re-derive the highest
    `DEV-###` at edit time; do not create a new id unless the amendment needs one) to
    name packet 58 and ticket 199 as the carrier for `printing_by_object_gcode`.
- **Verify:**
  - `cargo build --workspace`
  - `cargo check --workspace --all-targets`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo xtask check-literals`
  - `cargo xtask check-fmt`
  - `cargo xtask check-test-quality --report`
  - `cargo xtask build-guests --check` (exit 0)
  - the Step 5 test commands
- **Done when:** all gates are green, no guest is stale, and the Rule 8 differential
  table is in the closure record.
