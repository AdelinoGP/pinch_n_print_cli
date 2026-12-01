# Implementation Plan: sequential-print clearance validation

Ordering: Step 1 (hull primitive) and Step 2 (config surface) are independent and
leave the tree compiling. Step 3 builds the validator over both. Step 4 wires it
into the slice run and adds the fail-closed rejection. Step 5 removes the padding
row and re-records the CONFIG_BLOCK baselines. Step 6 regenerates docs and runs the
gates. Step 4 is the only step that changes what a real slice emits (it raises an
error for `by object`); Step 5 is the only step that changes bytes on every print.

**Canonical functions to read before coding (Authoring Rule 8).**

- Oracle: `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`. Re-derive the
  path at claim time; the checkout is the sibling `OrcaSlicerDocumented`, not
  in-tree and not the GUI-only `Orca(pnp_gui)` fork.
- `src/libslic3r/Print.cpp`: `Print::sequential_print_clearance_valid`,
  `Print::object_skirt_offset`, `Print::validate`'s by-object gate.
- `src/libslic3r/Print.hpp`: `Print::is_all_objects_are_short`,
  `MAX_OUTER_NOZZLE_DIAMETER`.
- `src/libslic3r/PrintConfig.cpp`: the five key declarations.
- Cite by file and function only, never by line number.

## Rule 8 differential (closure evidence, not a CI test)

The implementation session runs the installed `orca-slicer.exe` (verify its version
at claim time; ticket 181 recorded 2.5.1) on synthetic models and pastes the
port-vs-Orca table into the closure record. Minimum cases, each at a non-default
value as well as at the default:

1. Two 10 mm cubes, edge gap 30 mm, `--print_sequence "by object"` — Orca accepts at
   `--extruder_clearance_radius 10`, rejects at 40; port matches.
2. Two 10×10 mm slabs with a 10 mm edge gap, heights 1 mm vs 5 mm — Orca
   accepts the short pair and rejects the tall pair at the default
   `--nozzle_height 2.5`; flips at `--nozzle_height 0.5`; port matches.
3. 130 mm object with no later Y-overlapping neighbour — Orca rejects at
   `--extruder_clearance_height_to_lid 120`, accepts at 200; port matches.
4. 50 mm object with a later Y-overlapping neighbour 100 mm away in X — Orca
   rejects at `--extruder_clearance_height_to_rod 40`, accepts at 60; port matches.
5. Single object, `--print_sequence "by object"` — Orca skips clearance validation
   (and emits); the port skips validation and fails closed on emission (divergence
   1). Record both outcomes rather than pretending they agree.

Presets come from the perf-vs-orca vendor tree (`target/orca-vendor`,
`prepare_orca_vendor.ps1 -RepoRoot <abs path>`, version-gated against the installed
cache); override keys on the CLI. Where the installed binary and the oracle source
disagree, record both versions and file a ticket.

## Rule 9 follow-ups

These deferrals are filed. Re-derive each status at closure; do not quote a number
that is not on disk.

1. [196 — Implement by-object emission](../../specs/orca-feature-gap/issues/196-implement-by-object-emission.md).
   Divergence 1; the fail-closed rejection names this ticket.
2. [197 — Compute `object_skirt_offset` in the sequential validator](../../specs/orca-feature-gap/issues/197-compute-object-skirt-offset-in-sequential-validator.md).
   Divergence 2; gated by packet
   `docs/spec_packets/orca-feature-gaps_08_skirt-type-and-draft-shield-keys/`.
3. [198 — Implement per-object `extruder` assignment](../../specs/orca-feature-gap/issues/198-implement-per-object-extruder-assignment.md).
   The `extruder` key's carrier; gated by packet
   `docs/spec_packets/orca-feature-gaps_54_two-tier-extruder-and-tool-config-model/`.
4. `bed_exclude_area`'s hull test inside the canonical validator — packet
   `docs/spec_packets/orca-feature-gaps_05_wipe-tower-bed-exclude-area/`. If that
   packet lands first, extend this pass with the exclusion polygon so the two
   validators do not diverge.

## Step 1: Add the host convex-hull primitive

- **Objective:** give the host a 2D hull it can run over projected world-space
  vertices without a guest.
- **Surface:** `crates/slicer-core/src/polygon_ops.rs` gains
  `pub fn convex_hull(points: &[Point2]) -> Polygon` — dedupe, lexicographic sort,
  Andrew's monotone chain with an integer (`i128`) cross product, CCW output, drop
  collinear points. The guest-side model is `convex_hull` in
  `modules/core-modules/tree-support-planner/src/lib.rs`; do not import it (host
  crate, different units). **No transform helper is added**: the validator uses the
  existing `slicer_core::transform_point3` and
  `slicer_model_io::loader::object_world_z_extent`.
- **Tests:** add cases to the existing `mod tests` in `polygon_ops.rs`: a square
  with interior and duplicate points, all-collinear input, fewer than three distinct
  points, and a hull whose input order is reversed.
- **Verify:** `cargo test -p slicer-core --features host-algos --lib -- convex_hull`
- **Done when:** the hull is CCW, duplicate- and collinear-free, and the degenerate
  cases return without panicking.

## Step 2: Declare the five keys and the typed accessor

- **Objective:** make the keys ingestible, canonical by default, and readable by the
  host without changing `ResolvedConfig`'s Postcard layout.
- **Surface:**
  - `crates/slicer-ir/src/sequential_print.rs` (new, declared `pub mod
    sequential_print;` in `crates/slicer-ir/src/lib.rs`):
    - `pub enum PrintSequence { ByLayer, ByObject }` with `from_wire(&str)` /
      `as_wire()`;
    - `pub struct SequentialPrintConfig { print_sequence, nozzle_height_mm,
      extruder_clearance_radius_mm, extruder_clearance_height_to_rod_mm,
      extruder_clearance_height_to_lid_mm, printable_height_mm }` with `Default` =
      the canonical values (250.0 for `printable_height_mm`, the port's typed-field
      default);
    - `pub enum SequentialPrintConfigError { TypeMismatch { key, expected, actual },
      UnknownPrintSequence { value } }`;
    - `impl ResolvedConfig { pub fn sequential_print_config(&self) ->
      Result<SequentialPrintConfig, SequentialPrintConfigError> }`, reading
      `extensions` the way `ResolvedConfig::belt_config` does and setting
      `printable_height_mm` from the existing typed `self.printable_height` (never
      from `extensions`), plus `sequential_print_config_from_source` for tests.
  - `crates/slicer-ir/src/resolved_config.rs`: five `HostRuntimeKey` rows **appended
    at the end** of `HOST_RUNTIME_KEYS` (the census indexes rows by position):
    `print_sequence` (`string`, `"by layer"`, `SCOPE_PRINT`, `wire_type =
    Some("enum")`, `values = &["by layer", "by object"]`), `nozzle_height`
    (`float`, `"2.5"`, `SCOPE_PRINTER`), `extruder_clearance_radius` (`float`,
    `"40"`, `SCOPE_PRINTER`), `extruder_clearance_height_to_rod` (`float`, `"40"`,
    `SCOPE_PRINTER`), `extruder_clearance_height_to_lid` (`float`, `"120"`,
    `SCOPE_PRINTER`). All five: `selector: false`, `denied_scopes:
    WHOLE_PRINT_ONLY_SCOPES`, and `meta: HostKeyMeta { min: Some(0.0), ..
    HostKeyMeta::NONE }` on the four floats.
  - `docs/config/host-keys.toml` `[host_runtime]`: five rows with `default`,
    `owner = "resolved_config.rs::HOST_RUNTIME_KEYS"`, and a note naming the canonical
    key and default.
- **Fallout:**
  - `host_runtime_rows_are_exact` (`crates/slicer-config/tests/registry_census_tdd.rs`)
    asserts `HOST_RUNTIME_KEYS.len() == 51`; re-derive the new count from disk at
    edit time (56 if nothing else lands first) and append per-row assertions.
  - **Both whole-print denials rosters** must gain the five keys or their
    exactness assertions panic:
    `AC1_WHOLE_PRINT_ONLY` in
    `crates/slicer-config/tests/scope_eligibility_tdd.rs` and
    `WHOLE_PRINT_ONLY_HOST_KEYS` in
    `crates/slicer-ir/src/resolved_config.rs`'s `scope_eligibility_tests`.
  - `seed_registry_defaults` (`crates/slicer-config/src/resolution.rs`) seeds the
    defaults into `extensions`; `to_config_map` then emits them. `min: Some(0.0)` is
    enforced by `check_extension_scalar` at resolution, so a negative value is
    rejected before the validator.
- **Tests:** new `crates/slicer-ir/tests/sequential_print_config_tdd.rs` — defaults
  match canonical; `"by layer"`/`"by object"` parse; unknown, trailing-space and
  non-string values are errors; a missing extension falls back to the default.
- **Verify:** `cargo test -p slicer-ir --test sequential_print_config_tdd`;
  `cargo test -p slicer-config --test registry_census_tdd -- host_runtime_rows_are_exact`
- **Done when:** the five keys round-trip through the resolver into `extensions`, the
  accessor returns them, and the census is green.

## Step 3: Build the validator module

- **Objective:** port `Print::sequential_print_clearance_valid`'s arithmetic over
  `MeshIR.objects`.
- **Surface:** `crates/slicer-runtime/src/sequential_print.rs` (new, `pub mod
  sequential_print;` in `crates/slicer-runtime/src/lib.rs`):
  - `pub const MAX_OUTER_NOZZLE_DIAMETER_MM: f32 = 4.0;`
  - `pub struct SequentialPrintViolation { object: ObjectId, kind: ViolationKind }`
    with `ViolationKind::{TooClose { other, required_mm }, TooTall { limit_mm,
    z_max_mm }}` and a `Display` that reproduces the canonical messages with the
    measured values appended;
  - `pub enum SequentialPrintError { Violations(Vec<SequentialPrintViolation>) }`
    with `Display` joining the messages with `\n` in object order;
  - `pub fn validate_sequential_print_clearance(objects: &[ObjectMesh], config:
    &SequentialPrintConfig) -> Result<(), SequentialPrintError>`:
    1. `print_sequence != ByObject` or `objects.len() <= 1` → `Ok(())`.
    2. Per object: project `mesh.vertices` to world space with
       `slicer_core::transform_point3(&object.transform.matrix, vertex)`, then to
       `Point2::from_mm`, hull, `ExPolygon`, inflate with `offset(&[hull], d_mm,
       OffsetJoinType::Round, 0.1)`; an empty offset leaves the **empty** polygon
       canonical keeps in its `STUDIO-2452` workaround (no horizontal contribution, no
       Y overlap; the object's own height test still runs). Take `height` / `z_max`
       from `slicer_model_io::loader::object_world_z_extent(object)` (falling back to
       the vertex range). Keep objects with fewer than three distinct points as
       instances with an empty hull; they still take part in the short test, the
       last-instance index and their own height test.
    3. Horizontal: for each object in order, `intersection` its inflated hull against
       the previously accumulated inflated hulls and **break at the first hit**, so
       one object yields at most one `TooClose` naming the first earlier offender;
       then push its inflated hull onto the accumulated list.
    4. Vertical, in `objects` order: deflated bbox by `0.5 * radius + S`; `limit =
       printable_height` for the last, else lid; if any later object's inflated bbox
       has a strictly positive Y-interval overlap, `limit = rod`; violation when
       `limit < z_max`.
- **Tests:** new `crates/slicer-runtime/tests/unit/sequential_print_clearance_tdd.rs`,
  registered with a `mod` line in `tests/unit/main.rs`. Fixtures are synthetic box
  `ObjectMesh` values (follow `mesh_with_two_objects` in
  `tests/unit/multi_object_transform_world_z_tdd.rs`); each test comment names
  `Print::sequential_print_clearance_valid`. Cover AC-2 through AC-6, AC-9's
  degenerate-object retention, AC-N2 and AC-N3.
- **Verify:** `cargo test -p slicer-runtime --test unit -- sequential_print_clearance`
- **Done when:** every branch has a passing case at a non-default value and the
  epsilon/zero-radius cases are pinned.

## Step 4: Wire the gate into the slice run and fail closed

- **Objective:** make a real slice validate a by-object arrangement and refuse to
  emit a mode it cannot honour.
- **Surface:** `crates/slicer-runtime/src/run.rs`, in `run_slice_shared` immediately
  after the `validate_printable_height` loop:
  ```rust
  let sequential = default_resolved_config
      .sequential_print_config()
      .map_err(|error| SliceRunError(format!("sequential print config: {error}")))?;
  sequential_print::validate_sequential_print_clearance(&mesh_ir.objects, &sequential)
      .map_err(|error| SliceRunError(format!("{error}")))?;
  if sequential.print_sequence == PrintSequence::ByObject {
      return Err(SliceRunError(sequential_print::emission_not_implemented_message()));
  }
  ```
  Export `emission_not_implemented_message()` so the test and the error share one
  string. Do not gate `prepare_prepass_context` (see the spec's `[FWD]`); if a
  model-G-code path is found there, gate it and record why.
- **Tests:** new `crates/slicer-runtime/tests/e2e/sequential_print_gate_e2e_tdd.rs`,
  registered in `tests/e2e/main.rs`. Build the fixture by loading
  `resources/20mm_cube.obj` twice with `slicer_model_io::load_model`, giving the
  copies distinct ids, translating the second copy's **vertices** by `+30 mm` (or
  `+100 mm` for the passing case) in X, and re-deriving its `world_z_extent`. Do not
  reuse `mesh_with_two_objects` — its objects share an XY footprint by construction
  and would fail the horizontal test. Assert the `SliceRunError` text for the
  collision and for the fail-closed case, and that `by layer` on the `+30 mm` scene
  slices.
- **Verify:** `cargo test -p slicer-runtime --test e2e -- sequential_print_gate`
- **Done when:** AC-7 passes and no `by object` run produces G-code.

## Step 5: Remove the padding row and re-record the CONFIG_BLOCK baselines

- **Objective:** stop the hardcoded `print_sequence = by layer` twin from shadowing
  the resolved value.
- **Surface:** delete `("print_sequence", "by layer")` from `ORCA_CONFIG_PADDING` in
  `crates/slicer-gcode/src/serialize.rs`. No other padding row changes.
- **Fallout:**
  - The residual padding tail shifts for every print because the accepted-pair
    target is unchanged while five registry keys are added. Re-derive
    `CONFIG_BLOCK_ACCEPTED_TARGET`'s headroom from the emitted block (ticket 132)
    and re-record tests that pin tail keys or exact bytes — in particular
    `crates/slicer-runtime/tests/e2e/slice_end_to_end_tdd.rs`.
  - Add the AC-8 unit test in `crates/slicer-gcode/src/serialize.rs`'s test module
    (`config_block_emits_resolved_print_sequence`): an effective map containing
    `print_sequence = "by object"` renders exactly one such line, and an empty map
    renders **zero** `print_sequence` lines. Do not put this assertion in
    `gcode_header_thumbnail_config_blocks_tdd`: that binary drives
    `run_pipeline_with_raw_config` with an unseeded `ResolvedConfig::default()`, so
    its default case emits no `print_sequence` line at all, and its raw overlay
    would pass on today's tree.
  - Add the production-registry assertion to `slice_end_to_end_tdd`: exactly one
    `print_sequence = by layer` line at the default, because the registry seeds the
    default.
  - Packet `orca-feature-gaps_41`'s AC-N1 greps for `print_sequence` in
    `serialize.rs` and expects nothing; that criterion is satisfied by this step.
    Its "padding table untouched" clause is superseded for this one row.
- **Verify:** `cargo test -p slicer-gcode --lib -- config_block_emits_resolved_print_sequence`;
  `cargo test -p slicer-runtime --test e2e -- slice_end_to_end`
- **Done when:** the block carries the resolved value once, default output is
  re-recorded, and no test pins the deleted row.

## Step 6: Regenerate docs, rebuild guests, run the gates

- **Objective:** leave the tree green and the artifacts fresh.
- **Surface:** `cargo xtask gen-config-docs` (updates
  `docs/15_config_keys_reference.md`); no hand edits to that file.
- **Fallout:** editing `crates/slicer-ir` and `crates/slicer-core` changes every
  guest's dependency fingerprint, so `cargo xtask build-guests --check` reports
  stale by construction. Run `cargo xtask build-guests`, then `--check` and judge by
  exit code (0 fresh, 1 stale, 3 infrastructure error).
- **Verify:**
  - `cargo build --workspace`
  - `cargo check --workspace --all-targets`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo xtask check-literals`
  - `cargo xtask check-fmt`
  - `cargo xtask check-test-quality --report`
  - `cargo xtask gen-config-docs --check`
  - `cargo xtask build-guests` then `cargo xtask build-guests --check`
  - the narrow test commands from Steps 1–5
- **Done when:** all gates are green, guests are fresh, and the Rule 8 differential
  table is in the closure record.
