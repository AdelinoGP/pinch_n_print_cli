# Implementation Plan: mesh-input-hardening

Three crates gain surface (`slicer-ir`, `slicer-core`, `slicer-model-io`), one
crate is rewired (`slicer-wasm-host`, six replaced lines), one gets a guard
(`slicer-helpers`). Order: **mesh invariant first** (Steps 1-3), because the
constructor is what every later step enforces; then the plane contract, which
shares the slicer file; then the loader, which consumes the invariant; then the
archive limits, which are independent of both; then the registry and the docs.

**TDD shape.** Each criterion is one of three kinds, and the kind decides what
"red" means:

- **Red-first by construction.** Steps 1, 2, 5 and 8 introduce symbols that do
  not exist yet, so their first test run is a compile failure. Land the test, watch
  it fail to compile, then land the type — and for `AC-9`/`AC-10` land the property
  body first and watch the runner report `unregistered_property_test` before the
  `test-properties.toml` record exists.
- **Red-first on real input.** `AC-3` (`[NAN]` planes), `AC-5` (a bomb face),
  `AC-7` (a `NaN` STL vertex, a `NaN` OBJ vertex, an out-of-range 3MF vertex
  ordinal) and `AC-N5` (a member over a 1 KiB cap) are red at HEAD against real
  fixtures — write each, run it, read the panic or the silent empty result, then fix.
- **Pins, mutation-checked.** `AC-N1`..`AC-N3`, `AC-6`, `AC-8`, `AC-N6`..`AC-N9`,
  `AC-11` and `AC-1`'s serde half hold before and after; they exist to stop an
  over-correction (a `try_from` serde attribute, a filtering loader, a `#![cfg]`
  gate) and would fail against one. Do not invent a mutation for them.

**Shared state across steps.** `slicer-ir`, `slicer-core` and `slicer-model-io` all
set `#![warn(missing_docs)]` and the closure gate is
`cargo clippy --workspace --all-targets -- -D warnings`, so every new `pub` item,
variant and variant field in Steps 1, 2 and 5 carries a doc comment in the same
commit — that is a compile-and-gate requirement, not a style note. No struct gains
or loses a field, so
`cargo xtask check-literals` has no struct-literal fallout: `ModelLoadLimits` has
two fields and `ModelLoadOptions` one, both under the five-field watchlist
threshold of `docs/21_data_defaults_and_fixtures.md`. What Steps 1 and 2 *do*
change is guest freshness: `crates/slicer-ir/**` is a direct dependency of all 24
`modules/core-modules/*` crates, so Step 1 alone puts every guest in the stale set;
`crates/slicer-core/**` is not a direct dependency of all of them (12 declare it,
12 do not) but reaches every module's closure transitively through `slicer-sdk`,
so Step 2 keeps them stale. `cargo xtask build-guests --check` therefore reports
`STALE` (exit 1) from Step 1 onwards. That is expected, not a failure — rebuild in
Step 11 before the closure gate, and never attribute a guest test failure to this
packet before `--check` returns exit 0.

## Step 1: `slicer-ir` gains the mesh validator and `try_new`

- Objective: give `IndexedTriangleSet` one owner for its three invariants, as a
  free validator plus two delegating faces, without touching its serde contract.
- Surface:
  - `crates/slicer-ir/src/validation.rs` `MeshValidationError` (new): plain enum,
    `#[derive(Debug, Clone, PartialEq, Eq)]`, hand-written `Display` and
    `impl std::error::Error`, mirroring `ImexError` (`crates/slicer-ir/src/imex.rs`)
    rather than using the `thiserror` dependency. Variants
    `IndexCountNotTriangleMultiple { len: usize }`,
    `IndexOutOfRange { triangle: usize, index: u32, vertex_count: usize }`,
    `NonFiniteVertex { index: usize }`, checked in that order.
  - `crates/slicer-ir/src/validation.rs` `validate_mesh` (new):
    `pub fn validate_mesh(set: &IndexedTriangleSet) -> Result<(), MeshValidationError>`.
    Takes `&IndexedTriangleSet` so a loader validates a large mesh in place instead
    of cloning it. An empty set is valid.
  - `crates/slicer-ir/src/slice_ir.rs` `impl IndexedTriangleSet`: add
    `pub fn validate(&self) -> Result<(), MeshValidationError>` and
    `pub fn try_new(vertices: Vec<Point3>, indices: Vec<u32>) -> Result<Self, MeshValidationError>`,
    both delegating to `validate_mesh`. Do **not** add `#[serde(try_from = …)]`,
    a private-field rewrite, or a builder — `Default`, `Serialize`, `Deserialize`
    and the public fields stay exactly as they are (see Design notes).
  - `crates/slicer-ir/src/lib.rs`: `pub use validation::{validate_mesh, MeshValidationError};`
    beside the existing `validate_travel_anchors` re-export.
  - `crates/slicer-ir/tests/mesh_validation_tdd.rs` (new): `tests/` in this crate is
    a set of standalone binaries, not an aggregator, so the file needs **no** `mod`
    line and **no** `[[test]]` entry (only `property_ir` and `property_ir_contracts`
    are declared, and those need `required-features`). Cover `AC-1`, `AC-2`,
    `AC-N1`..`AC-N3`.
- New contract:
  ```rust
  pub enum MeshValidationError {
      IndexCountNotTriangleMultiple { len: usize },
      IndexOutOfRange { triangle: usize, index: u32, vertex_count: usize },
      NonFiniteVertex { index: usize },
  }
  pub fn validate_mesh(set: &IndexedTriangleSet) -> Result<(), MeshValidationError>;
  impl IndexedTriangleSet {
      pub fn validate(&self) -> Result<(), MeshValidationError>;
      pub fn try_new(vertices: Vec<Point3>, indices: Vec<u32>) -> Result<Self, MeshValidationError>;
  }
  ```
- Fallout: `crates/slicer-ir` sets `#![warn(missing_docs)]` and the workspace builds
  with `-D warnings`, so every new `pub` item, variant and variant field needs a doc
  comment in the same commit. Serde fixtures and struct literals are untouched, so
  no test value changes. Guests go stale from here on (see the preamble).
- Verify: `cargo test -p slicer-ir --test mesh_validation_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-1, AC-2 and AC-N1..AC-N3 pass, and
  `cargo check -p slicer-ir --all-targets` is clean.

## Step 2: `slice_mesh_ex` becomes total; `sort_slice_planes` owns the planes

- Objective: remove both panic paths and the silent descending-plane garbage from
  the slicer, and give the sorted-and-finite precondition one named owner plus its
  one production caller.
- Surface:
  - `crates/slicer-core/src/triangle_mesh_slicer.rs` `slice_make_lines_for_indices`:
    skip a triangle before the plane loop when any of its three vertices has a
    non-finite `x`, `y` or `z`; resolve the three indices through
    `vertices.get(idx as usize)` and `continue` when any is absent (the shape
    `slice_mesh_slabs` already uses in the same file); replace both
    `zs.binary_search_by(|z| z.partial_cmp(&x).unwrap())` calls with
    `total_cmp`. Keep the `chunk.len() < 3 { continue; }` skip and document it as
    the documented duplicate of `try_new`'s rejection (the loader rejects, the
    slicer skips).
  - `crates/slicer-core/src/triangle_mesh_slicer.rs` `SlicePlaneError` (new):
    `#[derive(Debug, Clone, Copy, PartialEq)]` (no `Eq`: an `f32` payload), one
    variant `NonFinitePlane { index: usize, z_mm: f32 }`, `Display` naming both the
    index and the value, `impl std::error::Error`.
  - `crates/slicer-core/src/triangle_mesh_slicer.rs` `sort_slice_planes` (new):
    `pub fn sort_slice_planes(zs: &[f32]) -> Result<Vec<f32>, SlicePlaneError>`.
    All-or-nothing: on a non-finite plane return
    `Err(SlicePlaneError::NonFinitePlane { index, z_mm })` naming the caller's index,
    and return **no** vector for that call. Otherwise `sort_unstable_by(f32::total_cmp)`
    a copy and return it with duplicates preserved. Never filter the bad plane out and
    return the rest: the signature is a `Result`, not a `Vec` with dropped entries.
    **Do not reject a descending list** — descending is
    normalizable, and Step 4's caller is handed unsorted input by
    `prefetched_cross_sections_match_the_single_z_queries`
    (`[4.321, 8.0, 0.0, 10.0, 11.0]`), so a rejecting variant breaks a passing test.
  - `crates/slicer-core/src/triangle_mesh_slicer.rs` `slice_mesh_ex` doc comment:
    state the precondition (`sort_slice_planes` establishes it), state that the
    function is total regardless, and state that it returns exactly `zs.len()`
    layers. No signature change.
  - `crates/slicer-core/src/lib.rs`: extend the existing
    `pub use triangle_mesh_slicer::slice_mesh_ex;` to
    `pub use triangle_mesh_slicer::{slice_mesh_ex, sort_slice_planes, SlicePlaneError};`
    — leave the `#[cfg(feature = "host-algos")]`
    `slice_mesh_ex_parallel` re-export exactly as it is.
  - `crates/slicer-core/tests/triangle_mesh_slicer_tdd.rs`: this target carries no
    `required-features` and no `#![cfg]`, so these tests run without `host-algos`;
    keep them there. Cover `AC-3`, `AC-4`, `AC-N4`.
- Fallout: `slice_mesh_slabs` is the guard's precedent, not a target — leave its
  body alone. `slice_mesh_ex_parallel` merges `slice_make_lines_for_indices` output
  per chunk, so the guard must stay inside that worker and must depend on
  `vertices` only, never on chunk position, or
  `t191_slice_mesh_ex_parallel_matches_serial_bit_for_bit_across_chunks_holes_grazing_and_empty`
  (`crates/slicer-core/src/triangle_mesh_slicer.rs` `tests`) breaks. That test only
  runs with `--features host-algos`.
- Verify: `cargo test -p slicer-core --test triangle_mesh_slicer_tdd 2>&1 | tee target/test-output.log`
  and `cargo test -p slicer-core --features host-algos --lib 2>&1 | tee target/test-output.log`
  (the second is the run that compiles `slice_mesh_ex_parallel` and its
  `t191_…grazing_and_empty` bit-identity test; without `--features host-algos` the
  first command cannot see them).
- Done when: AC-3, AC-4 and AC-N4 pass, every pre-existing test in
  `triangle_mesh_slicer_tdd` still passes unchanged, and the `host-algos` lib run is
  green including the parallel/serial bit-identity test.

## Step 3: the connected-component split skips instead of panicking

- Objective: remove the out-of-range index panic from
  `split_connected_components` without giving the function an error channel.
- Surface:
  - `crates/slicer-helpers/src/split.rs` `split_connected_components`: resolve the
    three indices of each face once, up front, into a `Vec<Option<[u32; 3]>>` or
    equivalent, and skip a face whose three indices are not all inside
    `set.vertices`. The adjacency build, the DFS labelling, the
    `component_id[t].expect(...)` and the remap closure then all read the filtered
    view, so `tri_count` and the per-face loops cannot disagree. Keep the
    deterministic first-seen remap order and the ascending seed order; those are
    `H-HELPERS-SPLIT`'s contract.
  - `crates/slicer-helpers/src/split.rs` doc comment: state that a face whose three
    indices are not all inside the vertex table is skipped, and that a trailing
    partial index triple is skipped (`indices.len() / 3` face count).
  - `crates/slicer-helpers/tests/split_tdd.rs`: add the bomb-face cases (AC-5).
    Standalone binary, no `mod` line, no `required-features`.
- Fallout: `H-HELPERS-SPLIT`'s Contract sentence "Every input face appears in
  exactly one output component" becomes untrue for an invalid face; both the
  charter (Step 11) and the doc comment must say so. `property_testing` generators
  are unchanged, so `generator_version` stays `1`.
- Verify: `cargo test -p slicer-helpers --test split_tdd 2>&1 | tee target/test-output.log`
  and `cargo test -p slicer-helpers --features property_testing 2>&1 | tee target/test-output.log`
  (the second is the only run that compiles `property_helpers` and its
  `H-HELPERS-SPLIT` body — the owner feature is default-off).
- Done when: AC-5 passes and every pre-existing test in `split_tdd` and in the
  `property_testing` build still passes.

## Step 4: `prefetch_cross_sections` calls `sort_slice_planes`

- Objective: replace the hand-rolled finite check and `partial_cmp(...).unwrap_or(Equal)`
  sort with the new owner, so the sorted precondition has one implementation and a
  non-test caller.
- Surface:
  - `crates/slicer-wasm-host/src/exact_z_query.rs` `prefetch_cross_sections`:
    collect the deduped candidate planes (keep the existing `seen` set keyed by
    `mm_to_units`), then `let Ok(planes) = sort_slice_planes(&candidates) else { return; };`,
    then rebuild `pending: Vec<(f32, i64)>` as
    `planes.iter().map(|&z| (z, mm_to_units(z)))`, then slice once and zip into the
    memo exactly as today. Import from `slicer_core::sort_slice_planes`; the crate
    already depends on `slicer-core` and already imports `slice_mesh_ex`.
  - `crates/slicer-wasm-host/src/exact_z_query.rs` doc comments: the
    `prefetch_cross_sections` comment and `cross_sections`' field comment may keep
    saying the memo is keyed by canonical Z units; drop any wording that claims the
    function does its own plane ordering.
  - `crates/slicer-wasm-host/tests/contract/exact_z_support_query.rs`: extend the
    existing module (it is registered as `mod exact_z_support_query;` in
    `crates/slicer-wasm-host/tests/contract/main.rs` — do not add a new file to that
    aggregator). Cover AC-6.
- Fallout: none outside this file. `support_aggregation.rs`'s call site passes one
  plane per non-declined entry, derived from `units_to_mm(entry.anchor_z)` — finite
  by construction, unsorted and undeduplicated — and `prefetch_cross_sections`
  dedups by `mm_to_units` internally, so the rewiring is behaviour-identical there.
- Verify: `cargo test -p slicer-wasm-host --test contract exact_z_support_query 2>&1 | tee target/test-output.log`
- Done when: AC-6 passes, `prefetched_cross_sections_match_the_single_z_queries`
  (which feeds `[4.321, 8.0, 0.0, 10.0, 11.0]`, an unsorted list) still passes, and
  `support_exact_z_seeding_tdd` still passes.

## Step 5: `slicer-model-io` gains `ModelLoadLimits`, `ModelLoadOptions`, and the gate entry

- Objective: create the limit type, its validation, and the options-taking loader
  entry that the archive work and the tests both need — before any read changes.
- Surface:
  - `crates/slicer-model-io/Cargo.toml` `[dependencies]`: add
    `serde = { workspace = true, features = ["derive"] }`, the same spelling
    `slicer-scad`, `slicer-scheduler` and `slicer-runtime` already use. This crate
    declares `serde_json` but **not** `serde` today, so the
    `#[derive(Serialize, Deserialize)]` on `ModelLoadLimits` fails to compile until
    the edge exists. The root `[workspace.dependencies]` entry
    (`serde = { version = "1.0.228", features = ["derive"] }`) supplies the version,
    and a member's own `features` are unioned with the inherited set, so restating
    `derive` is harmless and keeps this manifest identical to its siblings. This is a
    third-party workspace dependency, not a first-party path, so ADR-0017's leaf rule
    — "the only first-party normal dependency is `slicer-ir`, plus the default-off
    `slicer-scad`" — is unchanged. Land this with the `limits.rs` commit, not after it.
  - `crates/slicer-model-io/src/limits.rs` (new module): `ModelLoadLimits`
    (`#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]`,
    `Default` with `max_3mf_member_bytes: 512 * 1024 * 1024` and
    `max_3mf_total_bytes: 1024 * 1024 * 1024`),
    `pub(crate) fn first_violation(&self) -> Option<&'static str>` following
    `ScadLimits::first_violation`'s rule and wording (`0` and `usize::MAX` are not
    "unlimited"), and `ModelLoadOptions { pub limits: ModelLoadLimits }` with
    `Default`. Docs state where the defaults come from and that this module exists
    so `sidecar.rs` can share the type without importing `loader`.
  - `crates/slicer-model-io/src/lib.rs`: `pub mod limits;` and
    `pub use limits::{ModelLoadLimits, ModelLoadOptions};` plus
    `load_model_with_options` in the existing `pub use loader::{…}` list.
  - `crates/slicer-model-io/src/loader.rs` `load_model_with_options` (new):
    `pub fn load_model_with_options(path: &Path, options: &ModelLoadOptions) -> Result<MeshIR, ModelLoadError>`.
    Run `options.limits.first_violation()` **first**, before `detect_format`, and
    return `ModelLoadError::InvalidLoadOptions { detail }`; then the body of today's
    `load_model`, which becomes a one-line delegation with
    `&ModelLoadOptions::default()`.
  - `crates/slicer-model-io/src/loader.rs` `ModelLoadError`: add
    `InvalidLoadOptions { detail: String }` here; `ThreeMfMemberTooLarge { member: String, byte_len: u64, limit: usize }`
    and `Mesh(slicer_ir::MeshValidationError)` land in Step 7 and Step 8, or here if
    splitting the enum edit hurts review — either way `Display` and the existing
    `#[non_exhaustive]`-free shape stay as they are. `pnp_cli` matches this enum
    only through `Err(e @ ModelLoadError::X { .. })` arms in
    `crates/pnp-cli/src/helpers_cmd.rs`, so new variants need no call-site edit.
  - `crates/slicer-model-io/tests/model_loader_tdd.rs`: `AC-N6` (invalid options,
    including the `.nope`-path precedence case) and an unchanged-fixture regression
    for `AC-N9`.
- New contract:
  ```rust
  pub struct ModelLoadLimits {
      pub max_3mf_member_bytes: usize,
      pub max_3mf_total_bytes: usize,
  }
  pub struct ModelLoadOptions { pub limits: ModelLoadLimits }
  pub fn load_model_with_options(path: &Path, options: &ModelLoadOptions) -> Result<MeshIR, ModelLoadError>;
  ```
- Fallout: `crates/slicer-model-io/Cargo.toml` gains one third-party dependency
  (`serde`), which is the only manifest change in the packet, and
  `crates/slicer-model-io/src/lib.rs`'s re-export list is the only source-level
  compile surface. Neither new struct is a watched literal type (two and one named
  fields), so `cargo xtask check-literals` has no fallout. `crates/slicer-model-io`
  is not in any core guest's path-dependency closure — its only edge anywhere near
  one is `slicer-core`'s **dev**-dependency on it
  (`crates/slicer-core/Cargo.toml`), and the freshness walk excludes dev-deps — so
  guest freshness is unaffected by this step.
- Verify: `cargo test -p slicer-model-io --test model_loader_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-N6 and AC-N9 pass, and `load_model`'s behaviour on the three cube
  fixtures is byte-identical.

## Step 6: checked `u32` offset arithmetic at the three merge sites

- Objective: make the two counter operations that mint indices fail loudly instead
  of wrapping in release or panicking in debug, and make the failure testable at
  `u32::MAX` without a four-billion-vertex fixture.
- Surface:
  - `crates/slicer-model-io/src/loader.rs` `checked_vertex_offset` (new, private):
    `fn checked_vertex_offset(base: u32, index: u32) -> Option<u32>` =
    `base.checked_add(index)`, documented as the one owner of the
    "merge two index tables" arithmetic.
  - `crates/slicer-model-io/src/loader.rs` `load_obj`: replace
    `let vertex_offset = vertices.len() as u32;` with `u32::try_from(vertices.len())`
    mapped to `ModelLoadError::ObjParse` naming both counts, and
    `indices.push(vertex_offset + idx)` with
    `checked_vertex_offset(vertex_offset, idx).ok_or_else(|| ModelLoadError::ObjParse(…))`
    naming the model ordinal, the offset and the index.
  - `crates/slicer-model-io/src/loader.rs` `resolve_object`: the `NormalPart` merge
    arm (`let offset = merged_vertices.len() as u32;` and
    `merged_indices.extend(comp_mesh.indices.iter().map(|&i| i + offset))`) gets the
    same two changes, mapped to `ModelLoadError::ThreeMfParse` naming the component
    object id.
  - `crates/slicer-model-io/src/loader.rs` `load_stl`: `u32::try_from(vertices.len())`
    for the deduped index, mapped to `ModelLoadError::StlParse`; and replace
    `&stl.vertices[vi]` / `vertex_map[&key]` with `get`-based lookups that return
    `ModelLoadError::StlParse` naming the face ordinal and the index.
  - `crates/slicer-model-io/src/loader.rs` `#[cfg(test)] mod tests`: unit-test
    `checked_vertex_offset` at `(u32::MAX - 1, 5)`, `(u32::MAX - 5, 5)` and
    `(0, 0)` (AC-8).
- Fallout: none. Index values and vertex order are unchanged for every representable
  mesh, so `AC-N9`'s three fixtures keep their exact index tables.
- Verify: `cargo test -p slicer-model-io --lib 2>&1 | tee target/test-output.log`
- Done when: AC-8 passes and the loader's existing tests are untouched and green.

## Step 7: every loader-produced mesh goes through the validator

- Objective: make an invalid mesh a typed load error at the one seam where parsed
  bytes become an `IndexedTriangleSet`, rejecting rather than filtering.
- Surface:
  - `crates/slicer-model-io/src/loader.rs` `checked_mesh` (new, private):
    `fn checked_mesh(set: IndexedTriangleSet) -> Result<IndexedTriangleSet, ModelLoadError>`
    calling `set.validate()` and wrapping a failure in
    `ModelLoadError::Mesh(MeshValidationError)`. Takes ownership so no large mesh is
    cloned. Its doc comment records that a caller must never filter the offending
    face instead, and why (`FacetPaintData.layers` is positionally aligned with
    facets).
  - `crates/slicer-model-io/src/loader.rs` `ModelLoadError::Mesh(slicer_ir::MeshValidationError)`:
    `Display` delegates to the inner error; the variant doc says the inner error
    crosses the crate boundary unchanged.
  - `crates/slicer-model-io/src/loader.rs` `load_stl` and `load_obj`: wrap their
    returned `IndexedTriangleSet` in `checked_mesh(...)`.
  - `crates/slicer-model-io/src/loader.rs` `load_3mf`: after
    `parse_3mf_model_xml(...)`, run `checked_mesh` on each part's mesh **and** on
    each `ModifierVolume.mesh`, so a modifier volume cannot smuggle an invalid table
    past the gate. `ThreeMfPart` (`crates/slicer-model-io/src/loader.rs`) is a 4-tuple
    **type alias**, not a struct:
    `(IndexedTriangleSet, Option<FacetPaintData>, Vec<ModifierVolume>, HashMap<String, ConfigValue>)`.
    Destructure it positionally — `let (mesh, paint, modifiers, metadata) = part;` —
    and rebuild the tuple in the same order; there is no `.mesh` field on the part
    itself. `ModifierVolume` **is** a struct with a plain `mesh` field, and it is
    `Serialize`-only, so that check is a read plus a rewrap; no `ModifierVolume::new`
    call site changes.
  - `crates/slicer-model-io/tests/model_loader_tdd.rs`: the three rejection fixtures
    of AC-7 — a 3MF `<triangle>` naming a vertex ordinal past that object's vertex
    list (`IndexOutOfRange`), an STL carrying a `NaN` vertex (`NonFiniteVertex`), and
    an OBJ carrying `v NaN 0 0` referenced by one face (`NonFiniteVertex`) — plus
    `load_model_produces_mesh_ir` / `bounding_box_computed` for AC-N9. The OBJ
    fixture must **not** be a trailing partial index triple: `load_obj` passes
    `tobj::GPU_LOAD_OPTIONS`, whose `triangulate: true` makes `tobj` emit one index
    triple per triangle, so no OBJ file can reach
    `IndexCountNotTriangleMultiple` through `load_model`. Referencing the `NaN`
    vertex from a face is load-bearing too: with `single_index: true` `tobj` emits
    only the vertices a face references, so an unreferenced `v NaN 0 0` is dropped
    and the load succeeds.
  - `crates/slicer-model-io/src/loader.rs` `#[cfg(test)] mod tests`: a `checked_mesh`
    unit test that a 7-index `IndexedTriangleSet` maps to
    `ModelLoadError::Mesh(MeshValidationError::IndexCountNotTriangleMultiple { len: 7 })`
    — the seam AC-N3 pins on `validate_mesh`, proving the loader neither drops the
    trailing triple nor filters the offending face.
- Fallout: `load_scad_model` / `assemble_scad_mesh_ir` are deliberately left alone —
  `slicer_scad::conversion` already returns a checked `IndexedTriangleSet` — so the
  `scad` feature's tests and `scad_model_ingest` are unaffected.
- Verify: `cargo test -p slicer-model-io --test model_loader_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-7 and AC-N9 pass, and `cargo test -p slicer-model-io` is green —
  including `threemf_sidecar_classification_tdd`,
  `threemf_project_settings_extraction_tdd`, `nonuniform_scale_bake_tdd` and
  `bed_placement_tdd`, each of which builds a 3MF through `assemble_object`.

## Step 8: bound every ZIP member read

- Objective: make an archive member's size a checked input, at both the declared-size
  and the actually-read level, for every member this crate reads.
- Surface:
  - `crates/slicer-model-io/src/limits.rs`: `pub(crate) fn read_zip_member_capped<R: Read + Seek>(archive: &mut zip::ZipArchive<R>, name: &str, remaining_total: usize, limits: &ModelLoadLimits) -> Result<Vec<u8>, MemberTooLarge>`
    — reject on the declared `ZipFile::size()` before reading, allocate no more than
    `min(declared, cap)`, read through `Read::take(cap as u64 + 1)` and reject again
    on the actual length, and reject when the member's size would exceed the
    remaining total budget. `MemberTooLarge` is the crate-private carrier of
    `{ byte_len: u64, limit: usize, kind: MemberLimit }`; `loader.rs` maps it to
    `ModelLoadError::ThreeMfMemberTooLarge`, and `layer_config_ranges.rs` maps it to
    `LayerRangeParseError::ArchiveRead`.
  - `crates/slicer-model-io/src/loader.rs` `load_3mf`: route the model member and
    every `*.model` sub-model member through `read_zip_member_capped`, threading a
    running total, and map failures to
    `ModelLoadError::ThreeMfMemberTooLarge { member, byte_len, limit }`.
  - `crates/slicer-model-io/src/loader.rs` `read_3mf_project_settings` and
    `read_3mf_plate_metadata`: keep the public signature, add crate-private
    `read_3mf_project_settings_with_limits(&Path, &ModelLoadLimits)` and
    `read_3mf_plate_metadata_with_limits(&Path, &ModelLoadLimits)`, with the public
    functions delegating with `ModelLoadLimits::default()`. Over-cap is `None` plus a
    `log::warn!`, matching the module's existing "unreadable sidecar is silent
    default" contract.
  - `crates/slicer-model-io/src/loader.rs` `is_project_3mf`: same split; over-cap is
    `false` plus a `log::warn!`. The public function keeps returning `bool`, because
    its callers use it as a heuristic, not as a validation result.
  - `crates/slicer-model-io/src/sidecar.rs` `parse_3mf_sidecar`: keep the public
    `pub fn parse_3mf_sidecar<R: Read + Seek>(zip: &mut zip::ZipArchive<R>) -> ParsedSidecar`
    and move the body to `pub(crate) fn parse_3mf_sidecar_with_limits<R: Read + Seek>(zip, &ModelLoadLimits, total_remaining: usize) -> ParsedSidecar`,
    importing `crate::limits::ModelLoadLimits`. Over-cap yields the same empty
    `ParsedSidecar` the missing-sidecar and read-error arms already return, plus a
    `warn`.
  - `crates/slicer-model-io/src/layer_config_ranges.rs` `read_3mf_layer_config_ranges`:
    the fifth unbounded read in this crate. Keep the public signature and add
    `pub(crate) fn read_3mf_layer_config_ranges_with_limits(path: &Path, limits: &ModelLoadLimits) -> Result<Vec<RawLayerConfigRange>, LayerRangeParseError>`
    with the public function delegating at `ModelLoadLimits::default()`. Route the
    `Metadata/layer_config_ranges.xml` read through
    `crate::limits::read_zip_member_capped`, passing
    `remaining_total = limits.max_3mf_total_bytes` — this function opens its own
    archive, so the whole total budget is available and there is no running total to
    thread. Preserve the absent-member arm (`Ok(Vec::new())` on
    `zip::result::ZipError::FileNotFound`) by testing presence with
    `ZipArchive::index_for_name` before calling the reader, or the cap starts
    rejecting archives that legitimately omit the member. Map `MemberTooLarge` to
    `LayerRangeParseError::ArchiveRead { detail }`, the enum's existing "the 3MF file
    or the range member could not be opened or read" variant, with `detail` carrying
    the member name, the byte length and the limit. Do **not** add a
    `LayerRangeParseError` variant and do **not** route this through
    `ModelLoadError`: the enum is public, `PartialEq`, and documented as aborting the
    whole read, and this function is not on the `load_model` path. Unlike the trio
    above, over-cap here is an `Err`, not a silent `None`/`false` — the function
    already has an error channel and an all-or-nothing contract.
  - `crates/slicer-model-io/tests/model_loader_tdd.rs`: AC-N5 and AC-N7, built with
    `zip::ZipWriter` over a `Cursor` the way `threemf_cube_file` already does, with a
    padded XML comment to reach an exact member size.
  - `crates/slicer-model-io/src/loader.rs` `#[cfg(test)] mod tests`: AC-N8 against the
    crate-private seams (a 2048-byte sidecar with a 1024-byte cap, then a 4096-byte
    cap) — this is why the seams are private rather than public: the caps are
    testable at kilobyte scale without a 512 MiB fixture and without four new public
    function pairs.
  - `crates/slicer-model-io/src/layer_config_ranges.rs` `#[cfg(test)] mod tests`
    (new — the module has no test module today): the AC-N8 layer-range arm. Write a
    `zip::ZipWriter` archive over a `Cursor` (the shape `threemf_cube_file` already
    uses) whose `Metadata/layer_config_ranges.xml` is a valid `<objects>` document
    padded with an XML comment to exactly 2048 bytes; at
    `max_3mf_member_bytes = 1024` the seam returns
    `Err(LayerRangeParseError::ArchiveRead { .. })`, at `4096` it parses the same
    bytes, and the same archive minus the member returns `Ok(Vec::new())` at the
    smaller cap.
- Fallout: `crates/pnp-cli` calls `read_3mf_project_settings`,
  `read_3mf_plate_metadata`, `is_project_3mf` and `read_3mf_layer_config_ranges`
  through unchanged signatures (the last at `crates/pnp-cli/src/main.rs` and twice in
  `crates/pnp-cli/src/visual_debug.rs` — the production 3MF slicing paths, which is
  why this read is in scope); no call site moves. The default limits cannot reject
  any fixture in the tree (the largest 3MF under `tests/` is far below 512 MiB), so
  no fixture changes.
- Verify: `cargo test -p slicer-model-io 2>&1 | tee target/test-output.log`
- Done when: AC-N5, AC-N7 and AC-N8 pass and every pre-existing `slicer-model-io`
  test is green.

## Step 9: register `H-MESH-BOUNDARY`

- Objective: pin the two acceptance gates — totality over arbitrary tables and
  planes, and `try_new`'s exact accept/reject predicate — as a registered property
  with a total, independent oracle.
- Surface:
  - `crates/slicer-core/tests/property_geometry_common/mesh_boundary.rs` (new) plus
    a `mod mesh_boundary;` line in
    `crates/slicer-core/tests/property_geometry_common/mod.rs` (this file **is** an
    aggregator — the `mod` line is mandatory or the module never compiles).
  - `crates/slicer-core/tests/property_geometry.rs`: `#[test] fn proptest_mesh_boundary_totality()`
    delegating to `property_geometry_common::mesh_boundary::run_property()`, reading
    its configuration from `PNP_PROPERTY_CONTEXT` through `PropertyRun` like every
    neighbour. Never hardcode a Proptest config.
  - `test-properties.toml`: the `[[property]]` record of AC-9.
- Approach: one generator of `(vertices, indices, zs)`. `indices` are arbitrary
  `u32` values (not masked into range) so the out-of-range branch is genuinely
  exercised; `zs` mixes finite, duplicate, descending, signed-zero, `NaN` and
  `±INFINITY` entries. Oracle, wholly independent of the SUT: the expected
  `validate_mesh` verdict is a three-clause predicate over the drawn table, and the
  expected layer count is `zs.len()`. A second part asserts that a mesh whose every
  vertex is non-finite yields no geometry at any plane.
- Verify: `cargo xtask test --summary --properties --property H-MESH-BOUNDARY --tier routine 2>&1 | tee target/test-output.log`
- Done when: AC-9 passes, the runner's census reports no `unregistered_property_test`
  or `missing_property_execution`, and the pilot's measured pair is recorded for
  Step 11.

## Step 10: register `H-IO-3MF-LIMITS`

- Objective: pin the archive bound as a property over drawn member sizes and drawn
  caps, not as a single hand-built fixture.
- Surface:
  - `crates/slicer-model-io/tests/property_io.rs`: `#[test] fn proptest_three_mf_member_limits()`
    in the same file as `H-IO-EXTENT` / `H-IO-PLACEMENT`, with its own body function
    in-file (that target has no aggregator module to extend).
  - `test-properties.toml`: the `[[property]]` record of AC-10.
- Approach: build a valid single-object cube 3MF in memory with `zip::ZipWriter`,
  pad `3D/3dmodel.model` and any sub-model members to drawn uncompressed sizes (an
  XML comment of drawn length keeps the document parseable), and draw
  `max_3mf_member_bytes` / `max_3mf_total_bytes` from the record's bounds. Oracle:
  a pure arithmetic predicate over the drawn sizes and caps — acceptance iff every
  member ≤ member cap and the sum ≤ total cap — so the test never reimplements the
  reader. Include the boundary pair (exactly at the cap, and one byte over) in the
  generator's coverage rather than as a separate case.
- Verify: `cargo xtask test --summary --properties --property H-IO-3MF-LIMITS --tier routine 2>&1 | tee target/test-output.log`
- Done when: AC-10 passes through the registry executor and the pilot's measured
  pair is recorded for Step 11.

## Step 11: docs, charters, measured profiles, guest rebuild, closure

- Objective: land the normative contracts the code now enforces, and close the
  packet against a fresh guest tree.
- Surface:
  - `docs/02_ir_schemas.md` § IR 0 — MeshIR: the loader-validation contract, the
    two limit defaults, and the sentence that no field changed so
    `CURRENT_MESH_IR_SCHEMA_VERSION` is untouched.
  - `docs/testing/properties.md` § H-MESH-SLICE: the new contract sentence. Write
    the `sort_slice_planes` half as its own sentences — "rejects any plane list
    containing a non-finite plane" and "returns finite lists in ascending order with
    duplicates preserved" — because the function is all-or-nothing and an `Err`
    returns no plane vector at all. Do **not** write "rejects the non-finite plane
    and returns the rest": that describes a filter. Keep each checked clause on a
    single source line, since the charter text is hard-wrapped at ~100 columns and
    `rg -q` matches per line — a clause split across a wrap cannot satisfy AC-11.
  - `docs/testing/properties.md` § H-HELPERS-SPLIT: state the out-of-range skip in
    Contract, and replace the Acceptance sentence that claims no malformed-index
    handling exists.
  - `docs/testing/properties.md`: `## H-MESH-BOUNDARY` and `## H-IO-3MF-LIMITS` in
    the established shape every neighbouring charter uses — a `Registry record:`
    paragraph, then eleven `###` subheadings (Stable property ID, Owner, Contract,
    Domain, Strategy, Oracle, Tolerance, Shrinking, Execution, Failure record,
    Acceptance) — plus a `§ Measured profiles` subsection carrying both pilots'
    measured cases and wall times.
  - `crates/slicer-ir/src/slice_ir.rs` and the new modules' rustdoc: already written
    in Steps 1-8; this step only re-reads them for the contract wording.
- Fallout: the guest rebuild. `crates/slicer-ir/**` changed in Step 1, so every
  `modules/core-modules/*` artifact is stale; rebuild before the closure run.
- Verify: `cargo xtask build-guests && cargo xtask build-guests --check` (judge the
  exit code: 0 fresh, 1 stale, 3 infrastructure error), then the full Verification
  list in `packet.spec.md`, then `cargo xtask test --summary --workspace` through a
  sub-agent that returns `FACT pass/fail`.
- Done when: AC-11 and AC-N9 pass, `--check` exits `0` after the rebuild, and every
  command in `packet.spec.md` § Verification has been observed green.

## Step 12 (added at implementation): four-site guards and the shared H-GCODE commit

Added when the approved AC-12..AC-16 contract and the shared test-only H-GCODE
fix were applied on top of Steps 1-11 after the rebase onto current integration.
The exact acceptance text lives in `packet.spec.md` AC-12..AC-16 and the
Deviations records 3-9; this step only records the implementation shape.

- **AC-12..AC-16 (one commit).** `crates/slicer-helpers/src/repair.rs`:
  `phase1_remove_degenerates` resolves all three indices through
  `vertices.get` and drops invalid triangles from `kept` without counting them
  as degenerate or warning; `phase2_normalize_orientation` builds an up-front
  index-range-only mask and filters seed candidates before `min_by` (comparator
  and BFS byte-identical); `compute_centroid` returns `Option<Point3>`
  (all-or-nothing `get?`, zero-count guard) and the phase-3 caller skips the
  entire fan-cap on `None`. `crates/slicer-helpers/src/decimate.rs`:
  `compact_mesh` iterates triangle chunks, skipping partial and out-of-range
  chunks, with every remap access dominated by same-index `get` resolution.
  Tests: bomb and all-invalid cases in `crates/slicer-helpers/tests/repair_tdd.rs`;
  in-source pins in both `src` modules (phase-2 seed mask, NaN-z Equal,
  centroid OOB/empty/bit-identical, phase-3 whole-cap skip, compact_mesh
  mid-stream/all-invalid/trailing-partial/byte-identity). No public
  `decimate()` bomb test (meshopt runs first and is not vendored).
- **Shared H-GCODE (one test-only commit).**
  `crates/slicer-gcode/tests/property_gcode.rs`: the oracle arm for
  `RoleSlot::InternalSolidInfill` reads `internal_solid_infill_speed`; fixtures
  set distinct values (emission 66.0 vs sparse 65.0); sixth
  `FeedrateMutation::InternalSolidAlias` added and rejected by
  `gcode_feedrate_controls`. `docs/testing/properties.md`: `H-GCODE-FEEDRATE`
  citation corrected to canonical `GCode::_extrude` (OrcaSlicerDocumented) and
  its Acceptance list names the sixth mutation; `H-GCODE-EMIT` Domain records
  the 66.0/65.0 pin. Production `crates/slicer-gcode/src/emit.rs` unchanged.
- **Verification lanes.** The two invalid plain `--features property_testing`
  commands in `packet.spec.md` § Verification were replaced with registry-backed
  `cargo xtask test --summary --properties` lanes (H-IO-ID/H-IO-EXTENT/
  H-IO-PLACEMENT/H-IO-3MF-LIMITS and H-HELPERS-SPLIT), retaining the explicit
  non-registry `property_helper_controls` binary and the `property_gcode.rs`
  `*_controls` tests under plain `cargo test`.
- Verify: the full Verification list in `packet.spec.md`, including the
  H-CONFIG-INTERN routine canary after the rebase over packet 18's edits to
  `test-properties.toml` and `docs/testing/properties.md`.
