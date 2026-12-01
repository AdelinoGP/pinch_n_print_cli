---
packet: orca-feature-gaps_57_sequential-print-clearance-validation
status: implemented
---

# Sequential-print clearance validation (`print_sequence = by object`)

## Goal

With `print_sequence = "by object"`, a slice validates the arrangement before
slicing using canonical `Print::sequential_print_clearance_valid` arithmetic —
inflated convex-hull separation, the short-object margin, and the per-instance
height limits — and fails with a structured error that names the offending
object; by-object **emission** stays out of scope, so an arrangement the validator
accepts still fails closed rather than emit a layer-major toolpath labelled
`by object`.

## Why

Ticket [124](../../specs/orca-feature-gap/issues/124-author-packet-sequential-printing-and-toolhead-clearance.md)
was split on 2026-12-01: this packet is the **validation half** of sequential
printing, and by-object **emission** is the second half
([196](../../specs/orca-feature-gap/issues/196-implement-by-object-emission.md)).
Canonical reads `nozzle_height` and the three `extruder_clearance_*` keys in one
function guarding one mode, `print_sequence == PrintSequence::ByObject`
(`Print::sequential_print_clearance_valid`, `src/libslic3r/Print.cpp`). This port
has none of it. Measured in source (excluding docs, tests, `target`): `nozzle_height`
and the three `extruder_clearance_*` keys have **zero** occurrences; `print_sequence`
appears exactly once, as the `("print_sequence", "by layer")` row of
`ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`), which is not
evidence of anything.

Three queue packets dissolved into 124 (`P25` `nozzle_height` via ticket 32, `P69`
`print_sequence` via ticket 76, `P79` the clearance trio via ticket 86) and `P80`
`extruder` folded in via ticket 87. The validator is the entire decision surface
those keys drive. By-object emission is a separate, much larger change to the layer
loop; it is filed as
[196](../../specs/orca-feature-gap/issues/196-implement-by-object-emission.md).

**Why host-side, not a module.** The four-seam test in the map's Notes asks who
consumes the result: the consumer here is the pre-slice abort path, not a module.
A `PrePass::MeshAnalysis` guest receives `objects: list<object-id>` plus a push-only
output resource (`crates/slicer-schema/wit/deps/prepass-mesh-analysis/prepass-mesh-analysis.wit`);
its world imports `host-services`, but its only mesh queries are `object-bounds`
(an AABB), `raycast-z-down` and `surface-normal-at`, with no projected hull, no
object order and no bed. Canonical
places this check in `Print::validate`, host-side, and this port's one existing
`Print::validate`-class check is the host-side `validate_printable_height` loop in
`run_slice_shared` (`crates/slicer-runtime/src/run.rs`). Making it a module would
also require a new `STAGE_ORDER` entry, a `required_slots` entry, a
`PrepassStageOutput` variant, a `PrepassExecutionError` variant, registration,
edition features and a guest tree — all for one consumer that aborts the run.

## Scope

- In:
  - A `convex_hull` primitive in `crates/slicer-core/src/polygon_ops.rs`.
  - The five keys as `HOST_RUNTIME_KEYS` rows plus a typed
    `ResolvedConfig::sequential_print_config()` accessor.
  - A host validator module in `crates/slicer-runtime/src/` implementing
    `Print::sequential_print_clearance_valid`'s horizontal and vertical passes.
  - Wiring into `run_slice_shared` after the `validate_printable_height` loop, and
    the fail-closed by-object rejection until ticket 196.
  - Removal of the `print_sequence` padding row and the generated config docs.
  - Unit and e2e tests proving each key changes the verdict at a non-default value.
- Out:
  - **By-object emission** — layer-loop inversion, per-instance origin, inter-object
    travel, `printing_by_object_gcode`, per-instance cooling reset, progress
    accounting, prime-tower forcing.
    [196](../../specs/orca-feature-gap/issues/196-implement-by-object-emission.md).
  - **`S = object_skirt_offset`** beyond the canonical default `0`.
    [197](../../specs/orca-feature-gap/issues/197-compute-object-skirt-offset-in-sequential-validator.md).
  - **The `bed_exclude_area` hull test inside the same canonical function.** The port
    has no `bed_exclude_area`; draft packet
    `docs/spec_packets/orca-feature-gaps_05_wipe-tower-bed-exclude-area/` owns it.
  - **Per-object `extruder` assignment.**
    [198](../../specs/orca-feature-gap/issues/198-implement-per-object-extruder-assignment.md).
  - The smooth-timelapse and wrapping-detection pre-checks, and the
    force-prime-tower-off rule (both ride 196; `timelapse_type` is ticket 31's
    scope and `enable_wrapping_detection` has no counterpart here).
  - Persisting `arrange_order` (196 decides the emission carrier; this packet uses
    `MeshIR.objects` order).

## Depends on

None. Sequencing, not gating: draft packet
`orca-feature-gaps_05_wipe-tower-bed-exclude-area` builds a `print-validator`
module at `PrePass::MeshAnalysis` for `bed_exclude_area`; if it lands first, this
host validator must also test the exclusion polygon in the same pre-slice pass so
the two do not drift. Packet 08
(`orca-feature-gaps_08_skirt-type-and-draft-shield-keys`) supplies the per-object
skirt and draft-shield keys that make `S` nonzero; ticket 197 wires them here.

## Design notes

<!-- snippet: parity-evidence -->
Parity evidence, per key: cite the canonical consumer (file + function) and describe its behaviour. Pin behaviour with invariant or property tests, or with ported `OrcaSlicerDocumented/tests/fff_print/` assertions (porting header per `docs/ORCASLICER_ATTRIBUTION.md`), never golden G-code. A plumbing key needs the canonical default plus a test that the value reaches its consumer. Behaviour that cannot be verified goes to the human first; only with their sign-off file a `docs/DEVIATION_LOG.md` row.

**Disposition table.** Every key becomes live; there are no declaration-only keys
(Authoring rule 1).

| Key | Canonical consumer | Behaviour in this packet | Canonical type / default / bounds | Disposition |
|---|---|---|---|---|
| `print_sequence` | `Print::validate` gate; `GCode::_do_export` switches the layer loop | `"by object"` runs the validator, then fails closed until 196; `"by layer"` skips it | coEnum `"by layer"` / `"by object"`, default `by layer` | Live; emitted from the resolved value |
| `nozzle_height` | `Print::is_all_objects_are_short`; `Print::object_skirt_offset` | Selects the short-object margin `max(2.0, S) - 0.1` instead of `0.5·R + S - 0.1` | coFloat **2.5** mm, `min = 0` | Live |
| `extruder_clearance_radius` | `sequential_print_clearance_valid` horizontal `obj_distance`; vertical deflation `0.5·R + S` | Sets the per-hull inflation and the vertical box deflation | coFloat **40** mm, `min = 0` | Live |
| `extruder_clearance_height_to_rod` | `sequential_print_clearance_valid` vertical limit | Limit when a later instance overlaps the current one in Y | coFloat **40** mm, `min = 0` | Live |
| `extruder_clearance_height_to_lid` | `sequential_print_clearance_valid` vertical limit | Limit when no later instance overlaps in Y (not the last instance) | coFloat **120** mm, `min = 0` | Live |
| `extruder` | `DynamicPrintConfig::normalize_fdm`; `apply_to_print_region_config` | Not read by the validator; per-object tool identity has no subject here | coInt 1-based, `0` = inherit | Out — [198](../../specs/orca-feature-gap/issues/198-implement-per-object-extruder-assignment.md) |

**Seam.** New `crates/slicer-runtime/src/sequential_print.rs`, `pub mod
sequential_print` from the crate root, called from `run_slice_shared` immediately
after the `validate_printable_height` loop (the same `mesh_ir.objects` and
`default_resolved_config` are in scope there). It returns
`Result<(), SequentialPrintError>`; the runner maps the error to `SliceRunError`.
The module is pure host code: no WIT change, no IR change, no new stage.

**Config channel.** `ResolvedConfig`'s Postcard layout is frozen at 3.0.0 (the
`ResolvedConfig::belt_config` doc says a new typed DSL field would change it), so
the five keys are `HostRuntimeKey` rows appended to `HOST_RUNTIME_KEYS` in
`crates/slicer-ir/src/resolved_config.rs`, with `SCOPE_PRINT` for `print_sequence`
and `SCOPE_PRINTER` for the four hardware keys, `denied_scopes:
WHOLE_PRINT_ONLY_SCOPES`, `selector: false`, and `meta: HostKeyMeta { min:
Some(0.0), .. }` on the floats. `print_sequence` carries `wire_type: Some("enum")`
and `values: &["by layer", "by object"]`, matching canonical's `coEnum`.
`seed_registry_defaults`
(`crates/slicer-config/src/resolution.rs`) seeds declared defaults into
`extensions`, and `ResolvedConfig::to_config_map` merges `extensions`, so the keys
are emitted without a typed field. Follow the `belt_config` /
`belt_config_from_source` / `BeltConfigError` shape for the typed accessor:
`SequentialPrintConfig` in a new `crates/slicer-ir/src/sequential_print.rs`, with a
`SequentialPrintConfigError::TypeMismatch { key, expected, actual }` and an
unknown-mode arm. `SequentialPrintConfig` also carries `printable_height_mm`,
sourced from the existing typed `ResolvedConfig::printable_height` (never from the
extensions), because the vertical pass's last-instance arm reads it. `print_sequence`
accepts only the canonical wire spellings
`"by layer"` and `"by object"`; anything else is a structured error (fail-closed;
canonical silently resets a rejected enum under its forward-compatibility rule —
recorded divergence 8). The four clearance floats are accepted only when **strictly
positive**: canonical's `Slic3r::validate` (`PrintConfig.cpp`) rejects
`extruder_clearance_radius`, `_height_to_rod`, `_height_to_lid` and `nozzle_height`
at `<= 0` ("invalid value"), even though the `ConfigOptionDef` `min` is 0. The
accessor mirrors that with a structured `OutOfRange` error; the row `meta.min` stays
`0.0` so the GUI-shaped declaration matches the oracle's `min`.

**Geometry.**
- Project every `ObjectMesh.mesh` vertex to world space with
  `slicer_core::transform_point3(&object.transform.matrix, vertex)` — the existing
  shared helper (its all-zero-matrix → identity arm matters because
  `Transform3d::default()` is all zeros). Do not add another transform helper; the
  `pub(crate)` copy in `crates/slicer-wasm-host/src/host.rs` is a leftover.
- Read the Z extent with `slicer_model_io::loader::object_world_z_extent(object)` so
  `z_max` and `height` are identical to the existing `validate_printable_height`
  gate; fall back to the vertex range when it returns `None`.
- `Point2::from_mm` (1 unit = 100 nm). `mesh` is the model part;
  `modifier_volumes` are separate and excluded, matching canonical's
  `is_model_part()` filter.
- `convex_hull` is a new `polygon_ops` primitive: dedupe, sort, monotone chain,
  drop collinear points. The guest-side `convex_hull` in
  `modules/core-modules/tree-support-planner/src/lib.rs` is the in-tree model
  (integer cross products); the host version takes `Point2` units. An object whose
  hull has fewer than three distinct points keeps an **empty** polygon but still
  participates in the vertical pass, the short-object test and the last-instance
  selection — canonical pushes such an instance and only its offset result is empty
  (`ClipperOffset::AddPath` rejects fewer than two points).
- Inflate with `offset(&[hull_ex], d_mm, OffsetJoinType::Round, 0.1)` — round join,
  Clipper `ArcTolerance = 0.1 mm`, and the helper's default miter limit `2.0`
  (canonical's `0.1` in the oracle call is the arc tolerance, not a miter limit).
  If the offset returns empty, the hull stays the **empty** polygon canonical keeps
  in its `STUDIO-2452` workaround: that object contributes no horizontal intersection
  and no Y-interval overlap in the vertical pass, but its own height test still runs.
- Horizontal margin, all in mm: `d = if short { max(0.5 * 4.0, S) - 0.1 } else { 0.5
  * extruder_clearance_radius + S - 0.1 }`, with `MAX_OUTER_NOZZLE_DIAMETER_MM =
  4.0` a named constant and `S = 0.0` (divergence 2). Test each object against the
  previously accumulated inflated hulls in order and **stop at the first
  intersection**, so one object yields at most one `TooClose` naming the first
  earlier offender (canonical `break`s there). The effective required edge gap
  is `2 * d` — `39.8` mm at defaults for tall objects, `3.8` mm when all are short.
- `height` is the world-Z **extent** (`z_max - z_min`) from `world_z_extent`, falling
  back to the vertex range when the cache is `None`; `short` is strict
  `height < nozzle_height`. `z_max` is the world-Z top.
- Vertical pass, in `MeshIR.objects` order: deflate the current inflated-hull
  bounding box by `0.5 * extruder_clearance_radius + S`; `limit = printable_height`
  for the last object, else `extruder_clearance_height_to_lid`; if any later object's
  inflated bounding box has a **strictly positive** Y-interval overlap, `limit =
  extruder_clearance_height_to_rod`; violate when `limit < z_max`.
- Violations accumulate (canonical joins messages with `\n`); this port sorts them
  by object order then kind for determinism (divergence 5).

**Messages.** Canonical text, with the required clearance appended for
actionability: `"{object} is too close to others, and collisions may be caused.
(required clearance {required:.2} mm)"` and `"{object} is too tall, and collisions
will be caused. (limit {limit:.2} mm, top {z_max:.2} mm)"`. The fail-closed error
reads `print_sequence = "by object": clearance validation passed, but by-object
emission is not implemented in this port; slicing by layer would contradict the
configured mode (see ticket 196).`

**Recorded divergences.**

1. **No by-object emission.** A valid arrangement fails closed. Carrier:
   [196](../../specs/orca-feature-gap/issues/196-implement-by-object-emission.md).
2. **`S = 0`.** Canonical returns `(0, 0)` unless `skirt_loops > 0 && skirt_type ==
   per-object`, and the port has neither `skirt_type` nor `draft_shield` (zero
   occurrences). Defaults are therefore exact; a per-object skirt is not a
   supported configuration here. Carrier:
   [197](../../specs/orca-feature-gap/issues/197-compute-object-skirt-offset-in-sequential-validator.md)
   and packet 08.
3. **No `bed_exclude_area` hull test.** Carrier: packet 05.
4. **One object per build item, document order.** Canonical sorts instances by
   `ModelObject` index with an unspecified tie-break for multiple instances of one
   object (`std::sort` on `object_index` only). The port has one `ObjectMesh` per
   3MF `<build>/<item>` and uses that order.
5. **Violation ordering and message detail.** Canonical accumulates in encounter
   order and puts too-tall entries in pointer-keyed map order; this port sorts
   deterministically and appends measured values.
6. **`printable_height` default.** Canonical 100 mm; the port's typed field defaults
   to 250 mm (pre-existing, unchanged here). The last-instance arm usually coincides
   with the runner's `validate_printable_height` rejection, but it is not strictly
   unreachable: `printable_height` is per-object and the runner reads the per-object
   value while this validator reads the default resolved config, and the runner
   returns `Ok` for a non-positive limit. It is implemented for parity and
   unit-tested directly.
7. **Pre-checks deferred.** Smooth timelapse, wrapping detection and the
   prime-tower-off normalization ride 196.
8. **Unknown `print_sequence` fails closed.** Canonical's reader silently resets a
   rejected enum value; this port rejects the slice with a structured error (the
   ticket-113 class of deliberate divergence).
9. **Empty-mesh objects count as instances.** A loader normally produces none, but a
   synthetic `ObjectMesh` with no vertices gets height 0, enters the short test and
   can occupy the last-instance index. Canonical's per-instance list never contains
   such an entry. The code comment records it; it is benign and outside the loader's
   contract.

**`prepare_prepass_context`** (`crates/slicer-runtime/src/run.rs`) skips the
existing `validate_printable_height` gate and drives prepass capture (visual debug,
support preview), not model G-code emission. The new gate stays in
`run_slice_shared` only. If implementation finds a model-G-code path through
`prepare_prepass_context`, it must say so and gate both.

<!-- snippet: wasm-staleness -->
- Feeds guest WASM: run `cargo xtask build-guests --check` after edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness).

<!-- snippet: orca-delegation -->
## OrcaSlicer references

Read `OrcaSlicerDocumented/` through a subagent. Cite by function name, never line number.

- `src/libslic3r/Print.cpp` — `Print::sequential_print_clearance_valid`,
  `Print::object_skirt_offset`, `Print::validate`'s by-object gate.
- `src/libslic3r/Print.hpp` — `Print::is_all_objects_are_short`,
  `MAX_OUTER_NOZZLE_DIAMETER`, `StringObjectException`.
- `src/libslic3r/PrintConfig.cpp` — the five key declarations and defaults;
  `DynamicPrintConfig::normalize_fdm` for the `extruder` fan-out (not read here).
- `src/libslic3r/GCode.cpp` — `GCode::_do_export`'s by-object loop (ticket 196's
  scope, read only to prove emission is out of scope).

## Acceptance criteria

Unless a criterion says otherwise, geometry cases live in
`crates/slicer-runtime/tests/unit/sequential_print_clearance_tdd.rs` (registered in
`tests/unit/main.rs`) and call
`slicer_runtime::sequential_print::validate_sequential_print_clearance` directly.
Fixtures are synthetic box meshes; `mesh_with_two_objects` in
`crates/slicer-runtime/tests/unit/multi_object_transform_world_z_tdd.rs` shows the
`MeshIR` construction pattern, but its own two objects share an XY footprint, so do
not reuse its geometry. Expected values are hand-derived from the cited canonical
formula; each test comment names the oracle function.

- **AC-1** Config surface. The five `HOST_RUNTIME_KEYS` rows exist with the
  canonical `field_type`, `default` and `meta.min`, in `SCOPE_PRINT` /
  `SCOPE_PRINTER` and `WHOLE_PRINT_ONLY_SCOPES`; `print_sequence` carries
  `wire_type = "enum"` and `values = ["by layer", "by object"]`;
  `ResolvedConfig::sequential_print_config()` returns them plus
  `printable_height_mm` equal to the typed `ResolvedConfig::printable_height`;
  `"by object"` parses and an unknown spelling returns
  `SequentialPrintConfigError`. Both whole-print rosters carry the five keys
  (`AC1_WHOLE_PRINT_ONLY` in `crates/slicer-config/tests/scope_eligibility_tdd.rs`
  and `WHOLE_PRINT_ONLY_HOST_KEYS` in `crates/slicer-ir/src/resolved_config.rs`),
  and the census row count is re-derived from disk at edit time (56 if nothing else
  lands first). `cargo test -p slicer-ir --test sequential_print_config_tdd`,
  `cargo test -p slicer-ir --lib -- scope_eligibility_tests`,
  `cargo test -p slicer-config --test registry_census_tdd -- host_runtime_rows_are_exact`,
  `cargo test -p slicer-config --test scope_eligibility_tdd`
- **AC-2** Horizontal pass at a non-default value. Two 10 mm cubes with centres at
  `(-20, 0)` and `(20, 0)` (edge gap 30 mm). At `extruder_clearance_radius = 40`, `d
  = 19.9`, the inflated hulls overlap and the validator returns one `TooClose`
  naming the later object and the earlier one; at `extruder_clearance_radius = 10`,
  `d = 4.9`, the same scene passes. Control: the same scene with `print_sequence =
  "by layer"` returns `Ok` even though the pair would violate, proving the gate is
  mode-gated. `cargo test -p slicer-runtime
  --test unit -- sequential_print_clearance_horizontal`
- **AC-3** Short-object branch. Two objects with 10 × 10 mm footprints and centres at
  `(-10, 0)` and `(10, 0)` (edge gap 10 mm), each **1 mm tall**, pass at the default
  `nozzle_height = 2.5` (`d = 1.9`, inflated gap 6.2 mm); the same scene with the
  slabs made **5 mm tall** fails (`d = 19.9`); and the 1 mm scene fails when
  `nozzle_height = 0.5` flips it from short to tall. `cargo test -p slicer-runtime
  --test unit -- sequential_print_clearance_short_objects`
- **AC-4** `extruder_clearance_height_to_lid`. Object A (earlier) is 130 mm tall with
  footprint `[-5, 5]²` at `(0, 0)`; object B is 10 mm tall at `(100, 50)`, so the
  bounding-box gap is 90 mm in X (≈98.5 mm nearest-point) and its Y interval
  `[45, 55]` does not overlap A's `[-5, 5]`. A's `z_max = 130` exceeds the default lid
  limit 120 and the validator returns `TooTall` for A; with
  `extruder_clearance_height_to_lid = 200` the same scene passes.
  `printable_height_mm` is 250 (the port default) so the earlier runner gate is not
  involved. `cargo test -p slicer-runtime --test unit --
  sequential_print_clearance_to_lid`
- **AC-5** `extruder_clearance_height_to_rod`. Object A is 50 mm tall at `(0, 0)` with
  footprint `[-5, 5]²`; object B is 10 mm tall at `(100, 8)`. A's inflated hull is
  deflated by `0.5 · 40 + 0 = 20.0` mm, leaving its Y interval at `[-4.9, 4.9]`;
  B's inflated Y interval is `[3, 13] + 19.9 = [-16.9, 32.9]`, so the intervals
  overlap by 9.8 mm and the limit downgrades from lid to rod: A fails at the
  default 40 mm and passes at `extruder_clearance_height_to_rod = 60`. Control:
  moving B to `(100, 40)` gives a raw Y gap of 30 mm — above the comparison's
  ≈19.8 mm reach — so the lid limit 120 applies and A passes.
  `cargo test -p slicer-runtime --test unit -- sequential_print_clearance_to_rod`
- **AC-6** Last-instance `printable_height` arm. Called directly with two objects
  whose *last* object tops 110 mm and `printable_height = 100`, the validator
  returns `TooTall` for that object; at `printable_height = 120` it passes. The test
  comment records that the runner's `validate_printable_height` gate usually
  coincides with this arm but does not make it strictly unreachable (per-object
  limits and a non-positive limit; divergence 6).
  `cargo test -p slicer-runtime --test unit -- sequential_print_clearance_last_instance_height`
- **AC-7** Fail-closed wiring. Build a two-object `MeshIR` in the e2e binary by
  loading `resources/20mm_cube.obj` twice, giving the copies distinct ids and
  translating the second copy's **vertices** by `+30 mm` in X (edge gap 10 mm), then
  re-deriving its `world_z_extent` from the translated vertices. With `print_sequence
  = "by object"` the slice returns a `SliceRunError` naming the clearance collision;
  translating the second copy by `+100 mm` instead (gap 80 mm, above the 39.8 mm
  requirement) makes the same scene pass validation and return the
  `by-object emission is not implemented` error naming `196`. The `+30 mm` scene
  with `"by layer"` slices successfully. A single-object scene with `"by object"`
  fails closed after the validator's canonical single-object skip.
  `cargo test -p slicer-runtime --test e2e -- sequential_print_gate`
- **AC-8** CONFIG_BLOCK. `print_sequence` no longer appears in
  `ORCA_CONFIG_PADDING`. A new unit test in `crates/slicer-gcode/src/serialize.rs`'s
  test module feeds the writer an effective map containing
  `print_sequence = "by object"` and gets exactly one `print_sequence = by object`
  line, then feeds an empty map and gets **zero** `print_sequence` lines (proving
  the padding twin is gone and the value is not hardcoded). On the production
  registry path, `slice_end_to_end_tdd` emits exactly one `print_sequence = by layer`
  line at the default because the registry seeds the default.
  `cargo test -p slicer-gcode --lib -- config_block_emits_resolved_print_sequence`
  and `cargo test -p slicer-runtime --test e2e -- slice_end_to_end`
- **AC-9** Hull primitive. `convex_hull` returns a CCW polygon with duplicate and
  interior points removed and collinear points dropped; inputs with fewer than three
  distinct points return fewer than three points or an empty polygon, and the
  validator keeps such objects with an empty hull (AC-N3). `cargo test -p
  slicer-core --features host-algos --lib -- convex_hull`
- **AC-10** Manifest-free. `cargo xtask gen-config-docs` regenerates
  `docs/15_config_keys_reference.md` with all five keys and their owners, and
  `--check` exits 0. `cargo xtask gen-config-docs --check`
- **AC-N1** Rejection is structured, not a panic. A `print_sequence` value of
  `"by object "` (trailing space), `"by_object"`, or a non-string value returns
  `SequentialPrintConfigError`; a `nozzle_height`, `extruder_clearance_radius`,
  `extruder_clearance_height_to_rod` or `extruder_clearance_height_to_lid` of `0` or
  a negative value returns `SequentialPrintConfigError::OutOfRange` (canonical
  `Slic3r::validate` rejects `<= 0`); `printable_height_mm` is read from the typed
  field, never from `extensions`. `cargo test -p slicer-ir --test
  sequential_print_config_tdd`
- **AC-N2** The `-0.1` epsilon and the short margin. At the default
  `extruder_clearance_radius = 40`, two tall 10 mm cubes whose raw hulls are
  **39.85 mm** apart pass: `d = 19.9` requires 39.8 mm, and without the `-0.1` the
  requirement would be 40.0 mm and the pair would fail. The short branch's
  `max(2.0, S)` is pinned separately: two 10 × 10 mm footprints 1 mm tall 3 mm apart
  fail at `d = 1.9` and 4 mm apart pass.
  `cargo test -p slicer-runtime --test unit -- sequential_print_clearance_epsilon`
- **AC-N3** Degenerate geometry. An object whose hull has fewer than three distinct
  projected points keeps an empty polygon: it contributes no horizontal collision
  and no Y interval, but it still counts in the short-object test, the
  last-instance selection and its own height test. A scene with a degenerate object
  as the **last** instance and the other objects clear validates it for height (a
  110 mm degenerate object fails `printable_height = 100`); a degenerate object
  between two valid ones does not hide their pair check.
  `cargo test -p slicer-runtime --test unit -- sequential_print_clearance_degenerate`
- **AC-11** A non-default clearance float reaches the validator through the real
  resolver. The two-cube +30 mm scene (10 mm edge gap) with
  `{"print_sequence":"by object","extruder_clearance_radius":10}` passes clearance
  (`d = 4.9`, required 9.8 mm) and therefore returns the fail-closed emission error,
  not the collision error — proving the configured radius, not the canonical default,
  drove the verdict. `cargo test -p slicer-runtime --test e2e -- sequential_print_gate`

## Verification

Capture every `cargo test` run with `2>&1 | tee target/test-output.log`
(AGENTS.md §Test Discipline).

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-fmt`
- `cargo xtask check-test-quality --report`
- `cargo xtask gen-config-docs --check`
- `cargo xtask build-guests` then `cargo xtask build-guests --check` (exit 0):
  editing `slicer-ir` and `slicer-core` changes the guest dependency fingerprint,
  so guests go stale by construction and must be rebuilt.
- `cargo test -p slicer-ir --test sequential_print_config_tdd`
- `cargo test -p slicer-ir --lib -- scope_eligibility_tests`
- `cargo test -p slicer-config --test registry_census_tdd -- host_runtime_rows_are_exact`
- `cargo test -p slicer-config --test scope_eligibility_tdd`
- `cargo test -p slicer-core --features host-algos --lib -- convex_hull`
- `cargo test -p slicer-runtime --test unit -- sequential_print_clearance`
- `cargo test -p slicer-gcode --lib -- config_block_emits_resolved_print_sequence`
- `cargo test -p slicer-runtime --test e2e -- sequential_print_gate`
- `cargo test -p slicer-runtime --test e2e -- slice_end_to_end`
- The Rule 8 live differential table (plan § Rule 8) is pasted into the closure
  record.

## Docs impact

- `docs/config/host-keys.toml` § `[host_runtime]`: five rows with `default`,
  `owner = "resolved_config.rs::HOST_RUNTIME_KEYS"` and a note naming the canonical
  key. Check: `rg -q '^print_sequence ' docs/config/host-keys.toml`.
- `docs/15_config_keys_reference.md`: regenerated by `cargo xtask gen-config-docs`;
  the five keys appear in the host-key table. Check:
  `rg -q 'extruder_clearance_height_to_lid' docs/15_config_keys_reference.md`.
- No scheduler, WIT, SDK or IR-schema doc changes: the packet adds no stage, no
  contract type and no IR field. `docs/04_host_scheduler.md` stays untouched.

## Open questions

- `[FWD]` `prepare_prepass_context` skips the existing printable-height gate. If
  implementation finds a model-G-code path through it, gate that path too and say
  so in the closure record. Otherwise the gate stays in `run_slice_shared` only.
- `[FWD]` Deleting the `print_sequence` padding row while adding five registry keys
  changes the residual padding tail for every print; re-derive
  `CONFIG_BLOCK_ACCEPTED_TARGET`'s headroom (ticket 132) and re-record any test that
  pins the tail's exact keys. This is baseline fallout, not scope.

## Deviations

- **2026-12-01, found while planning the implementation (no scope change).**
  1. The `TooClose` message reports the **required** clearance only. The earlier
     wording carried a "measured" distance that no criterion defined and that
     would require a hull-to-hull distance computation the validator never uses.
  2. Step 2 also deletes the `print_sequence` padding row. Adding the key to
     `HOST_RUNTIME_KEYS` while the padding twin remains makes the production
     CONFIG_BLOCK canary (`slice_end_to_end_tdd`) fail on shadowing; the deletion
     is one line and belongs with the declaration. Step 5 keeps the test
     re-recording and the serializer-level AC-8.

## Closure notes (2026-12-01)

- **`prepare_prepass_context` is not gated**, as the first `[FWD]` allowed. The
  visual-debug path builds an in-memory `GCodeIR` for rendering
  (`PostpassCaptureShape` in `crates/pnp-cli/src/visual_debug.rs`), not a printable
  file, and `run_slice_shared` is the only model-G-code entry point.
- **CONFIG_BLOCK headroom re-derived.** `CONFIG_BLOCK_ACCEPTED_TARGET` is unchanged
  at 96; the five keys now emit as real registry rows and the one padding row was
  deleted. `gen-config-docs --check` is current, and the production canary
  (`wedge_per_region_config_delivery_structural_canary` in
  `slice_end_to_end_tdd.rs`) plus the 26-case
  `gcode_header_thumbnail_config_blocks_tdd` are green with the new tail.
- **Test-only merge fallout.** `23a14387` edits
  `modules/core-modules/wipe-tower/tests/wipe_tower_tdd.rs`, outside the packet's
  code scope: it replaces redundant `..Default::default()` rests with `// exhaustive:`
  waivers so `check-literals` and `clippy::needless_update` agree. No production
  file is touched.

### Rule 8 live differential (2026-12-01)

Installed `C:\Program Files\OrcaSlicer\orca-slicer.exe`, **2.5.0-beta** (vendor cache
stamp `02.08.00.16`), vendor presets from `target/orca-vendor` (Bambu Lab A1 0.4
nozzle / 0.20mm Standard @BBL A1 / Bambu PLA Basic @BBL A1). Invocation:

```
orca-slicer.exe --slice 0
  --load-settings "<machine>;<process>" --load-filaments "<filament>"
  --print-sequence=by object --arrange=0
  --extruder-clearance-radius=40 --extruder-clearance-height-to-rod=40
  --extruder-clearance-height-to-lid=120 --nozzle-height=2.5
  [one case override] --outputdir <dir> <model>.3mf
```

The four baseline overrides are required: the A1 machine preset otherwise overrides
the canonical defaults (radius 73, rod 25, lid 256). `--arrange=0` is required too —
the CLI auto-arranges by default, which would silently repair the test arrangement.
Models are generated by `target/scratch/orca-diff/make_models.py` (two 20 mm cubes in
one 3MF, each build item translated/scaled as noted).

| Case | Model / override | OrcaSlicer 2.5.0-beta | Port (unit/e2e) |
|---|---|---|---|
| 1 | two cubes, 30 mm gap, radius 40 | **reject**, `Object_2 is too close to others, and collisions may be caused.` | `TooClose`, required 39.8 mm |
| 2 | same, radius 10 | accept (exit 0) | `Ok` |
| 3 | 10 mm gap, both 1 mm tall, nozzle 2.5 | accept | `Ok` |
| 4 | 10 mm gap, both 5 mm tall, nozzle 2.5 | **reject**, too close | `TooClose` |
| 5 | 10 mm gap, 1 mm tall, nozzle 0.5 | **reject**, too close | `TooClose` |
| 6 | 130 mm object, lid 120 | **reject**, `Object_1 is too tall, and collisions will be caused.` | `TooTall`, limit 120 |
| 7 | same, lid 200 | accept | `Ok` |
| 8 | 50 mm object with a Y-overlapping later object, rod 40 | **reject**, too tall | `TooTall`, limit 40 |
| 9 | same, rod 60 | accept | `Ok` |
| 10 | same, later object clear in Y, rod 40 | accept (lid applies) | `Ok` |
| 11 | single object, by object | accept and emit | skips validation, then fails closed on emission (divergence 1) |

All ten multi-object verdicts and case 11's validation skip agree; case 11's port
outcome is the recorded fail-closed divergence, not a clearance disagreement. The
**Port** column is the analogous unit/e2e fixture (10 mm boxes, centre-placed), not
the same 3MF sliced through `pnp_cli`; the verdict classes and the hand-derived
arithmetic are equivalent, but this is not a same-model byte comparison.
