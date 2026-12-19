---
packet: rust-audit-remediation_07_mesh-input-hardening
status: implemented
---

# Mesh, 3MF-archive and Z-plane inputs are validated at the boundary

## Goal

Give `slicer-ir` the one validating constructor `IndexedTriangleSet` never had,
gate every `slicer-model-io` loader on it, bound every 3MF ZIP member read with an
explicit `ModelLoadLimits`, and make `slicer-core`'s triangle slicer total over
arbitrary index tables and plane vectors so a malformed model or a `NaN` plane is a
typed error at the boundary instead of a panic or a silent wrong answer inside the
slicer.

## Why

Six census rows share one defect class: untrusted mesh bytes, archive members, and
plane values reach production code that indexes, decompresses, and binary-searches
them on the assumption they are already well formed. §2 marks two of the rows
`PARTIAL`, and the plan's non-negotiable requires re-reading their live code before
locking acceptance criteria. That re-read, done while authoring this packet,
confirms the class and corrects two details:

**`X-INV-02`, and why it is the keystone.** `IndexedTriangleSet`
(`crates/slicer-ir/src/slice_ir.rs`) is a plain struct of `vertices: Vec<Point3>` and
`indices: Vec<u32>` with `Default`, `Serialize` and `Deserialize` and no
constructor, no accessor, and no invariant. Nothing in the tree can say whether a
set it is handed is a triangle mesh, so every consumer re-asserts its own subset of
the invariants or (more often) assumes them.

**`BUG-22`** names `slice_make_lines_for_indices`
(`crates/slicer-core/src/triangle_mesh_slicer.rs`) and `split_connected_components`
(`crates/slicer-helpers/src/split.rs`). Both index `vertices[idx as usize]` with a
`u32` read straight out of the index table: a panic on any out-of-range index. The
`repair.rs` half of the same row is **refuted** and must not be "fixed": its
`min_by` comparator is `centroid_z(a).partial_cmp(&centroid_z(b)).unwrap_or(Ordering::Equal)`,
so a `NaN` centroid orders as equal rather than panicking. The sibling
`slice_mesh_slabs` (`crates/slicer-core/src/triangle_mesh_slicer.rs`) already guards
the identical triple (`if i0 >= mesh.vertices.len() || …`), and
`build_triangles` (`crates/slicer-core/src/aabb_tree.rs`) already resolves each index
through `.get(…)?`; `slice_make_lines_for_indices` is the one of the three that
does not.

**`X-BUG-01`** is the same function's other half: `for chunk in indices.chunks(3)`
with `if chunk.len() < 3 { continue; }` drops a trailing partial triangle without a
word, and `split_connected_components`'s `let tri_count = set.indices.len() / 3`
truncates the same way. Today the drop is invisible; nothing reports it and no
caller can detect it.

**`X-BUG-06`** is the loader side of index validity. `load_obj`
(`crates/slicer-model-io/src/loader.rs`) computes `vertex_offset + idx` on `u32`,
which wraps in release and panics in debug, and `load_stl` narrows
`vertices.len() as u32` with no check. The re-read for this packet found a **third**
instance the census does not name: `resolve_object` (`crates/slicer-model-io/src/loader.rs`)
merges 3MF component meshes with `let offset = merged_vertices.len() as u32;` and
`merged_indices.extend(comp_mesh.indices.iter().map(|&i| i + offset))` — the same
unchecked `u32` offset add, on the path every multi-part Bambu/Orca project takes.

**`BUG-05`** is the archive side: `load_3mf` calls `read_to_end` on the
`3dmodel.model` member and then on every other `*.model` member;
`read_3mf_project_settings` does the same for `project_settings.config`;
`read_3mf_plate_metadata` delegates to `parse_3mf_sidecar`
(`crates/slicer-model-io/src/sidecar.rs`), which reads `Metadata/model_settings.config`
unbounded; `is_project_3mf` reads the model member unbounded. A fifth unbounded
read sits in neither of those two files: `read_3mf_layer_config_ranges`
(`crates/slicer-model-io/src/layer_config_ranges.rs`) opens the archive, looks up
`Metadata/layer_config_ranges.xml`, and `read_to_end`s it — on both live production
3MF slicing paths, `crates/pnp-cli/src/main.rs` and
`crates/pnp-cli/src/visual_debug.rs` (the latter twice). A 3MF is a ZIP, a
ZIP member declares its own uncompressed size, and none of these five reads
consults it or a limit. The plan's per-packet note for #7 states the enforcement
target as `ModelLoadOptions::limits` — **that type does not exist in the tree**
(`rg ModelLoadOptions` matches only this plan and packet 02's scope line), so this
packet creates it rather than applying it.

**`X-INV-01`** is the plane side, and it is the one row carrying
`gcode_parity_risk: true`. `slice_make_lines_for_indices` binary-searches `zs` with
`zs.binary_search_by(|z| z.partial_cmp(&min_z).unwrap())` — the `unwrap` panics on a
`NaN` plane, and on a triangle whose three vertex `z`s are all `NaN` (`f32::min`
propagates the `NaN`) — and the search silently returns a garbage index for an
unsorted `zs`. Of the five production multi-plane drivers (the other four —
`crates/slicer-runtime/src/builtins/support_analysis_producer.rs`,
`modules/core-modules/tree-support-planner/src/organic/draw.rs`,
`crates/slicer-core/src/algos/prepass_slice.rs`, and
`crates/slicer-core/src/algos/paint_segmentation/modifier_volumes.rs` — build
ascending finite vectors by construction), the one that works around the
precondition by hand — `ExactZQueryService::prefetch_cross_sections`
(`crates/slicer-wasm-host/src/exact_z_query.rs`) — rejects non-finite planes
in its loop and re-sorts with
`partial_cmp(...).unwrap_or(Ordering::Equal)`, under a comment that states the
precondition ("`slice_mesh_ex` binary-searches the plane list, so it must be
ascending"). The precondition is real, load-bearing, and owned by nobody.

One packet because the six share one enforcement shape — one validating
constructor, one archive-limit type, one guarded triple, one sorted-plane owner —
and because the mesh gate is what makes the other five cheap: once
`IndexedTriangleSet::try_new` exists, the loader rejects at the boundary and the
slicer only has to stay total.

## Scope

- In: `slicer_ir::validation::MeshValidationError` and
  `slicer_ir::validation::validate_mesh`, plus `IndexedTriangleSet::validate` and
  `IndexedTriangleSet::try_new` as their ergonomic faces.
- In: `slicer_core::triangle_mesh_slicer::SlicePlaneError` and
  `sort_slice_planes`, `slice_mesh_ex` made total over any `(mesh, zs)`, and
  `prefetch_cross_sections` routed through `sort_slice_planes`.
- In: a guarded index triple in `slice_make_lines_for_indices` and in
  `split_connected_components`, matching the existing `slice_mesh_slabs` /
  `build_triangles` shape.
- In: `slicer_model_io::limits::{ModelLoadLimits, ModelLoadOptions}` with
  `load_model_with_options`, and every ZIP member read in `loader.rs`,
  `sidecar.rs` and `layer_config_ranges.rs` bounded through it.
- In: checked `u32` narrowing and offset arithmetic in `load_stl`, `load_obj`, and
  `resolve_object`; every loader-produced `IndexedTriangleSet` validated before it
  becomes an `ObjectMesh`.
- In: `ModelLoadError::Mesh`, `ModelLoadError::ThreeMfMemberTooLarge`, and
  `ModelLoadError::InvalidLoadOptions`.
- In: one manifest line — `serde = { workspace = true, features = ["derive"] }` in
  `crates/slicer-model-io/Cargo.toml`, which declares `serde_json` but not `serde`
  today. A third-party workspace dependency, so ADR-0017's first-party leaf rule is
  untouched; see Design notes.
- In: two registered properties (`H-MESH-BOUNDARY`, `H-IO-3MF-LIMITS`) with their
  charters, plus the `H-MESH-SLICE` and `H-HELPERS-SPLIT` charter amendments the
  new rejection contracts require.
- Out: `repair.rs`'s and `decimate.rs`'s own unchecked `vertices[idx as usize]`
  reads (`phase1_remove_degenerates`, the seed comparator's closure,
  `compute_centroid`, `compact_mesh`). They sit behind `pnp_cli mesh repair|decimate`
  → `load_model`, which this packet validates; guarding them is the same one-line
  pattern and belongs with the `mesh convert`/`mesh repair` surface, not here. See
  Open questions.
- Out: the STEP importer (`crates/slicer-helpers/src/import/step.rs`), which builds
  its `ObjectMesh` inline and is already recorded as outside the model-loader
  contract (`docs/02_ir_schemas.md` § `ObjectMesh` Assembly Contract). No census
  row names it.
- Out: a `pnp_cli` flag, or any other user-facing knob, that overrides the load
  limits. `load_model` uses `ModelLoadOptions::default()`; the options type is a
  library seam for SDK and test callers.
- Out: geometric mesh repair. Degenerate triangles, self-intersection, open
  surfaces and non-manifold edges are not errors and are not validated — the
  `H-MESH-SLICE` and `H-MESH-SCAD` charters feed open and grazing geometry today
  and must keep working.
- Out: vertex-count, triangle-count, or total-object caps. `BUG-05` is about
  *unbounded bytes read from an archive*, not about model size policy.
- Out: any WIT change, any IR field or schema-version bump, and any `DEV` row. See
  Design notes.
- Out: `slicer-scad`'s conversion. The crate-private `convert_mesh`
  (`crates/slicer-scad/src/conversion.rs`, declared via the private
  `mod conversion;` in `crates/slicer-scad/src/lib.rs`) already returns
  `Result<IndexedTriangleSet, ConversionFailure>` from a checked converter driven by
  `&ScadLimits`, so its output is validated by construction. (The path
  `slicer_scad::conversion` does not resolve publicly — the module is private; see
  Deviations.)

## Depends on

- `rust-audit-remediation_01_ci-gate-fail-closed` (`draft`): consumes no Rust code
  symbol. The dependency is ordering only — implementation must wait, because this
  packet's closure evidence is a mix of gate runs (`cargo xtask check-test-quality`,
  `cargo xtask build-guests --check`, the property lane's census) and packet 01 is
  what makes those gates fail closed instead of passing on zero work. Packet 01
  touches only `xtask`; if it renames a gate or a flag cited here, re-derive the
  command at implementation time.

## Design notes

### One validating constructor, and serde stays exactly as it is

`IndexedTriangleSet` is decoded from `slicer-ir` fixtures, from `postcard` payloads,
and from modules' own serialized scratch. Turning it into `#[serde(try_from = …)]`
would break every one of those at decode time, including payloads that are
legitimate inputs to *other* code, so validation is opt-in and additive. Locked:

- Both derives, `Default`, the field order and the field names are untouched. A
  struct literal `IndexedTriangleSet { vertices, indices }` keeps compiling, and a
  serialized set that would fail validation still round-trips. AC-1 pins both.
- `pub fn validate_mesh(set: &IndexedTriangleSet) -> Result<(), MeshValidationError>`
  in `crates/slicer-ir/src/validation.rs` is the single owner, beside the crate's
  existing `validate_travel_anchors` and in the same shape (a free function in that
  module, re-exported from `crates/slicer-ir/src/lib.rs`).
- `impl IndexedTriangleSet` gains `validate(&self)` and
  `try_new(vertices: Vec<Point3>, indices: Vec<u32>) -> Result<Self, MeshValidationError>`
  in `crates/slicer-ir/src/slice_ir.rs`, each delegating to `validate_mesh`. Two
  faces, one owner.
- Exactly three rejected conditions, in this order, each with its own variant:
  1. `indices.len() % 3 != 0` → `MeshValidationError::IndexCountNotTriangleMultiple { len: usize }`
  2. any `indices[i] >= vertices.len()` → `MeshValidationError::IndexOutOfRange { triangle: usize, index: u32, vertex_count: usize }`
  3. any vertex with a non-finite `x`, `y`, or `z` → `MeshValidationError::NonFiniteVertex { index: usize }`
- `#[derive(Debug, Clone, PartialEq, Eq)] + Display + std::error::Error`, matching
  `ImexError` (`crates/slicer-ir/src/imex.rs`), which is this crate's own precedent
  for a small enum with a hand-written `Display` rather than a `thiserror` derive.
  `crates/slicer-ir` sets `#![warn(missing_docs)]`, so every variant and field
  carries a doc comment; the workspace's `-D warnings` clippy gate makes that
  mandatory, not stylistic.
- An empty set (`vertices` and `indices` both empty) is **valid**. `load_stl` on an
  empty STL produces one, `assemble_object` accepts it, and `slice_mesh_ex` returns
  one empty layer per plane for it — that is existing behaviour, not a defect.

### `ModelLoadLimits` bounds bytes, nothing else

There is no canonical counterpart to borrow: canonical OrcaSlicer extracts 3MF
members through miniz, allocating by the member's declared uncompressed size with
no byte cap — verified at `PrusaFileParser::check_3mf_from_prusa`
(`OrcaSlicerDocumented/src/libslic3r/Format/3mf.cpp`), which calls
`mz_zip_reader_extract_file_to_mem` sized by `stat.m_uncomp_size` — so this is a
PnP-invented boundary. `OrcaSlicerDocumented/` is present in this checkout
(gitignored; see `.gitignore`), and no canonical size policy is cited from it, so
no canonical citation is invented for these limits. Two fields, both bytes:

| field | default | why |
|---|---|---|
| `max_3mf_member_bytes` | 512 MiB | about four times the XML text of a 2,000,000-triangle model, and `slicer_scad::ScadLimits::max_triangles` defaults to exactly that facet budget for the SCAD ingress, so the cap sits far past any model this pipeline accepts |
| `max_3mf_total_bytes` | 1 GiB | two times the member cap, so one large `3dmodel.model` plus the sub-model `3D/Objects/*.model` set of a multi-plate project still loads |

The two are separate because the per-member cap alone does not bound work: an
archive with thousands of members each just under the cap is still unbounded in
total. Locked:

- `crates/slicer-model-io/src/limits.rs` is a new module owning `ModelLoadLimits`
  (`#[derive(Debug, Clone, Copy, PartialEq, Eq)]`, `Serialize`/`Deserialize` for the
  same reason `ScadLimits` has them — which requires the `serde` workspace dependency
  this crate does not declare yet; see the ADR-0017 note below) and
  `ModelLoadOptions { pub limits: ModelLoadLimits }` with `Default`. It is a sibling
  module, not part of `loader.rs`, so `sidecar.rs` can take the type without a
  `sidecar → loader` module edge.
- `0` and `usize::MAX` are **not** "unlimited".
  `ModelLoadLimits::first_violation` returns `Option<&'static str>` and follows
  `ScadLimits::first_violation`'s wording and rule,
  and `load_model_with_options` runs it before format detection, returning
  `ModelLoadError::InvalidLoadOptions { detail: String }`. Validating first is
  deliberate: a caller who passed nonsense limits gets told so even when the path
  is also wrong.
- One reader helper owns the check, and it checks twice: reject when the member's
  *declared* uncompressed size (`zip::read::ZipFile::size`, i.e. the central
  directory's `uncompressed_size`) exceeds the cap, and then read through
  `Read::take(cap + 1)` and reject again if the actual byte count exceeds the cap.
  The declared size is attacker-controlled; the `take` is what makes the bound real
  for a lying header.
- The total-bytes counter is accumulated per `load_3mf` call across the model
  member, every sub-model member, and the sidecar member, and is rejected with the
  running total in the message.
- `ModelLoadError::ThreeMfMemberTooLarge { member: String, byte_len: u64, limit: usize }`
  carries the archive's own member path plus the byte length and the limit it broke,
  and the existing `Display` impl renders all three, so a `pnp_cli` failure names the
  member without new plumbing.
- `read_3mf_project_settings`, `read_3mf_plate_metadata` and `is_project_3mf`
  return `Option`/`bool` and keep their signatures. Each gains a crate-private
  `*_with_limits(&Path, &ModelLoadLimits)` seam that the public function delegates
  to with `ModelLoadLimits::default()`; exceeding the cap is `None` / `None` /
  `false` plus a `log::warn!`, matching the "unreadable sidecar is the silent
  default" contract `parse_3mf_sidecar` already documents. The seams are private so
  the crate does not grow four more public pairs, and they exist so the caps are
  testable at a kilobyte scale instead of needing a 512 MiB fixture.
- `read_3mf_layer_config_ranges` (`crates/slicer-model-io/src/layer_config_ranges.rs`)
  keeps its public signature and gains the same shape of crate-private seam,
  `read_3mf_layer_config_ranges_with_limits(&Path, &ModelLoadLimits)`. It differs
  from the trio above in the one way that matters: it already returns
  `Result<_, LayerRangeParseError>`, so over-cap is an `Err` rather than a silent
  default. The over-cap result is `LayerRangeParseError::ArchiveRead { detail }` —
  the existing "the 3MF file or the range member could not be opened or read"
  variant, whose `detail` is a `String` that names the member, the byte length and
  the limit it broke — because that enum is public, `PartialEq`, and documented as
  aborting the whole read. A fifth variant would report an archive-condition
  failure through a new public arm for no gain, and this function is not on the
  `load_model` path, so `ModelLoadError::ThreeMfMemberTooLarge` is the wrong
  carrier here. The absent-member case stays `Ok(Vec::new())`, so the seam checks
  presence with `ZipArchive::index_for_name` before calling the shared reader, and
  passes `limits.max_3mf_total_bytes` as the remaining total because the call opens
  its own archive and has no per-`load_model` accumulation to subtract from.
- `parse_3mf_sidecar` keeps its public signature and `R: Read + Seek` generality;
  `pub(crate) fn parse_3mf_sidecar_with_limits(zip, &ModelLoadLimits)` is the
  implementation.

### The loader rejects; the slicer skips. Never filter at the loader.

The two halves of the mesh contract must not be interchangeable, and this is the
one place a fresh implementer will get it wrong:

- **The loader rejects.** A `ModelLoadError::Mesh(MeshValidationError)` from
  `load_model` aborts the load. It must not drop the offending triangle, because
  `FacetPaintData.layers` is positionally aligned with facets:
  `resolve_object` computes `comp_facet_count = comp_mesh.indices.len() / 3` and
  back-pads every paint semantic by that count, so removing a face silently shifts
  every paint value after it onto the wrong facet. `parse_3mf_model_xml`'s
  `is_degenerate_triangle` filter is the paint *stroke* subset and is unrelated —
  it filters stroke triangles before `MeshCollector` counts facets, so it is not a
  precedent for filtering production geometry here.
- **The slicer skips.** `slice_make_lines_for_indices` and
  `split_connected_components` have no error channel and must stay total. Each skips
  a triangle whose three indices are not all in range — the exact shape
  `slice_mesh_slabs` (`if i0 >= mesh.vertices.len() || …`) and `build_triangles`
  (`.get(…)?` through `filter_map`) already use in the same crates. A trailing
  partial triple is skipped for the same reason and documented as skipped.

`ModelLoadError::Mesh` wraps the `slicer_ir` error rather than re-spelling it, so
there is one message for one condition; `Display` delegates, and the `Mesh`
variant's doc comment records that the inner error crosses the crate boundary.

### `u32` arithmetic gets checked at the three merge sites

`load_obj` merges `tobj` meshes into one set, `resolve_object` merges 3MF component
meshes, and `load_stl` mints indices from a dedup table. All three do `as u32` or
`+` on a value that is a count of vertices. The merges move to
`u32::try_from(...)` for the offset and `checked_add` for each remapped index,
returning `ModelLoadError::ObjParse` / `ModelLoadError::ThreeMfParse` /
`ModelLoadError::StlParse` with the counts in the message. No new error variant:
these are parse failures about the file's own size, not a mesh-invariant violation,
and the three format variants already carry a `String`.

The pair `(base, index)` → `Option<u32>` is extracted into one small private
function in `loader.rs` so the overflow branch is unit-testable at `u32::MAX`
without allocating four billion vertices; `load_obj` and `resolve_object` both call
it, so it is not a helper with test-only callers.

### `slice_mesh_ex` becomes total; `sort_slice_planes` owns the sorted precondition

- `slice_make_lines_for_indices`'s two `partial_cmp(...).unwrap()` calls become
  `total_cmp`, which is total over `f32` (it orders `NaN` and `-0.0` deterministically
  and never returns `None`). This is the sanctioned remedy the plan names
  ("typed error, `total_cmp`, checked arithmetic, drop guard") and it is what
  removes the `NaN` panic.
- A triangle with any non-finite vertex coordinate is skipped before the plane loop.
  Without that, `Point2::from_mm` narrows the intersection through
  `(mm * UNITS_PER_MM as f32).round() as i64`, and that cast is defined rather than
  checked: `NaN` becomes `0` and `±inf` saturates to `i64::MIN`/`i64::MAX`, so a
  non-finite vertex manufactures ring vertices at the origin or at the far ends of
  the grid — geometry no caller asked for. Skipping is a no-op for every finite
  mesh, so no accepted input changes.
- `pub fn sort_slice_planes(zs: &[f32]) -> Result<Vec<f32>, SlicePlaneError>` is
  all-or-nothing. `Err(SlicePlaneError::NonFinitePlane { index, z_mm })` names the
  first non-finite plane at the caller's index and returns **no** plane list; only a
  wholly finite input produces a `Vec`, sorted ascending by `f32::total_cmp` with
  duplicates preserved. It deliberately does **not** reject a descending list:
  descending is normalizable, not invalid, and the one caller that needs it
  (`prefetch_cross_sections`) is routinely handed unsorted input — the existing
  `prefetched_cross_sections_match_the_single_z_queries` test feeds
  `[4.321, 8.0, 0.0, 10.0, 11.0]` and would fail against a rejecting variant. There is
  no separate "check" twin: a caller that wants to assert rather than normalize
  compares the returned `Vec` with its input.
- `ExactZQueryService::prefetch_cross_sections` calls it in place of its hand-rolled
  finite check and `partial_cmp(...).unwrap_or(Equal)` sort. Behaviour is identical
  on every input it accepts today: it dedups by `mm_to_units` before sorting, so
  `-0.0` and `0.0` can never both reach the sort (they are the one finite pair
  `total_cmp` and `partial_cmp` order differently, and `mm_to_units` maps both to
  `0`), and the two comparators agree on every other finite pair. It still builds
  `(plane, z_units)` from `mm_to_units(plane)` afterwards, which is the same value
  the dedup used.
- `slice_mesh_ex` keeps its signature and its `zs.len()`-shaped output. Its doc
  comment states the precondition (ascending, finite — what
  `sort_slice_planes` establishes), states that it is total anyway, and states
  that `sort_slice_planes` is how a caller proves the precondition.
- `cross_section_at_z` (`crates/slicer-core/src/algos/mesh_cross_section.rs`) needs
  no change: with the slicer total, a non-finite `z` yields an empty section rather
  than a panic, and `ExactZQueryService::query` already refuses a non-finite `Z`
  with `"exact-z-support-query: Z must be finite"` before it gets there.

### Parity: no output changes, no `DEV` row, no schema bump

`X-INV-01` carries `gcode_parity_risk: true`, so it gets an explicit answer rather
than the benefit of the doubt. The accepted input domain does not shrink and its
output does not move: every change here is either (a) an index or plane guard that
is a no-op on a mesh and a plane list the loader and the layer plan already
produce, (b) a `partial_cmp` → `total_cmp` replacement that is value-identical on
every pair of distinct finite `f32`, or (c) rejection of input that could not be
sliced before (out-of-range indices panicked; `NaN` planes panicked). Canonical
`slice_mesh_ex` (`TriangleMeshSlicer.cpp`) is handed the layer plan's ascending
plane list and binary-searches each triangle's own span — the in-tree evidence for
that is the `docs/specs/_OLD/perf-vs-orca/evidence/t129-prepass-work-set-parity/FINDINGS.md`
row describing one triangle pass over all Z planes — so it neither sorts nor
tolerates a `NaN` plane either, and no canonical behaviour is departed from by
checking the same precondition PnP already relies on.

Therefore: no `docs/DEVIATION_LOG.md` row, no fixture change, and no
`generator_version` bump for `H-MESH-SLICE` or `H-HELPERS-SPLIT` (their generators
are unchanged; only their stated rejection contracts widen). No IR field is added
or retyped, so `CURRENT_MESH_IR_SCHEMA_VERSION`
(`crates/slicer-ir/src/slice_ir.rs`) stays at its current value and no WIT world
changes — `try_new`, `validate`, `MeshValidationError`, `sort_slice_planes` and
`SlicePlaneError` are host-only Rust surface.

Two ADRs govern the placement, and the packet conforms to both rather than amending
either:

- `docs/adr/0017-file-format-io-boundary-separation.md`: the archive reads, the
  limit type and the loader gate live in `slicer-model-io`, which stays a leaf
  whose only first-party normal dependency is `slicer-ir` (plus the default-off
  `slicer-scad`). One dependency **is** added, and it is not a first-party crate:
  `crates/slicer-model-io/Cargo.toml` declares `serde_json` but **not** `serde`
  today, so `ModelLoadLimits`' `Serialize`/`Deserialize` derives do not compile
  until the manifest gains `serde = { workspace = true, features = ["derive"] }` —
  the spelling `slicer-scad`, `slicer-scheduler` and `slicer-runtime` already use.
  ADR-0017 constrains the first-party edge set, which is unchanged, so an added
  third-party workspace dependency leaves the ADR satisfied; `limits.rs` otherwise
  uses only `core`, and `ModelLoadError::Mesh` reuses the existing `slicer-ir` edge.
- `docs/adr/0004-test-support-lives-in-slicer-sdk.md`: unchanged. The new properties
  use the existing `slicer-sdk` `property_testing` harness that `property_geometry`
  and `property_io` already mount; no test-support code moves. ADR-0004 is the ADR
  that governs `slicer_sdk::test_support` and its `test`/`property_testing` feature
  gates, which is exactly the surface both new properties ride on. ADR-0054
  (`docs/adr/0054-host-side-test-support-crate.md`) is likewise untouched, but it
  governs `crates/pnp-cli-locator` and has nothing to do with this packet.

No new ADR is filed. The decisions this packet takes — the two limit defaults, the
enforcement point, and "reject at the loader, skip in the slicer" — are recorded in
`docs/02_ir_schemas.md` § IR 0 as normative loader behaviour, which is the contract
home that already owns `assemble_object`'s assembly rule and the `ObjectId`
derivation. If a reviewer judges the byte limits architectural rather than
documentary, that is a scope question, not a correctness one; see Open questions.

### Guest freshness and units

<!-- snippet: wasm-staleness -->
- Feeds guest WASM: run `cargo xtask build-guests --check` after edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness).
- Concretely for this packet: `crates/slicer-ir/**` is a direct dependency of all 24 `modules/core-modules/*` crates, so Step 1's `slicer-ir` items alone mark **every** guest stale. `crates/slicer-core/**` is *not* a direct dependency of all 24 — 12 modules declare it and 12 do not — but it still enters every module's path-dependency closure transitively through `slicer-sdk`, which all 24 declare and which declares `slicer-core`, and the `cargo xtask build-guests` freshness walk follows path dependencies transitively (normal, target-specific and build deps, excluding dev-deps). So Step 2 keeps every artifact stale. Expect exit `1` from `--check` from Step 1 onwards and rebuild before the closure gate. No WIT file changes, so a rebuilt artifact's embedded world must be byte-identical to today's.

<!-- snippet: coord-system -->
- Units: 1 unit = 100 nm (10⁻⁴ mm), not OrcaSlicer's 1 nm; divide OrcaSlicer constants by 100 and convert with `Point2::from_mm` / `mm_to_units()` (`docs/08_coordinate_system.md`).
- Concretely for this packet: `IndexedTriangleSet.vertices` are unscaled `f32` **millimetres**; every guard added here tests `f32` finiteness in mm, before `Point2::from_mm` narrows to the integer grid. Do not add a units conversion, and do not "fix" the saturating `as i64` in `mm_to_units` — the guard makes it unreachable, and changing `mm_to_units` would move every coordinate in the program.

## Acceptance criteria

- **AC-1** `IndexedTriangleSet::try_new` accepts a two-triangle set and its output equals the plain struct literal, and the type's serde and literal contract is unchanged: a JSON payload whose `indices` contains an out-of-range value still **deserializes** into a value that `validate_mesh` then rejects, and `IndexedTriangleSet { vertices, indices }` still constructs. `cargo test -p slicer-ir --test mesh_validation_tdd 2>&1 | tee target/test-output.log`
- **AC-2** `MeshValidationError`'s `Display` names the offending value for each variant — `IndexCountNotTriangleMultiple` prints the count (`7`), `IndexOutOfRange` prints the index, the vertex count and the triangle ordinal, `NonFiniteVertex` prints the vertex ordinal — and the error is `std::error::Error`, so `Box<dyn std::error::Error>` accepts it. `cargo test -p slicer-ir --test mesh_validation_tdd -- validation_error_messages_name_the_offending_value 2>&1 | tee target/test-output.log`
- **AC-N1** `validate_mesh` rejects an index exactly one past the end of the vertex table (`vertex_count = 4`, `index = 4`, `triangle = 1`) with `MeshValidationError::IndexOutOfRange`, and accepts the same mesh after that index becomes `3`. `cargo test -p slicer-ir --test mesh_validation_tdd -- try_new_rejects_an_index_outside_the_vertex_table 2>&1 | tee target/test-output.log`
- **AC-N2** `validate_mesh` rejects a vertex at ordinal 2 holding `f32::NAN` in `z` and a vertex holding `f32::INFINITY` in `x`, each with `MeshValidationError::NonFiniteVertex` naming that ordinal. `cargo test -p slicer-ir --test mesh_validation_tdd -- try_new_rejects_a_non_finite_vertex 2>&1 | tee target/test-output.log`
- **AC-N3** `validate_mesh` rejects a set with `indices.len() == 7` with `MeshValidationError::IndexCountNotTriangleMultiple { len: 7 }`. `cargo test -p slicer-ir --test mesh_validation_tdd -- try_new_rejects_a_trailing_partial_triangle 2>&1 | tee target/test-output.log`
- **AC-3** `slice_mesh_ex` returns exactly `zs.len()` layers and does not panic for every hostile input in one test: `zs` of `[NAN]`, `[f32::INFINITY]`, `[NEG_INFINITY]`, `[2.0, 1.0]` (descending), `[-0.0, 0.0, 1.0]` (signed-zero pair), `[1.0, 1.0]` (duplicate) and `[]`; and a mesh whose `indices` contain an out-of-range value, whose `indices.len()` is a non-multiple of three, and whose three vertices are all `NAN`. The cube fixture's six-plane cross-section is unchanged by the same call. `cargo test -p slicer-core --test triangle_mesh_slicer_tdd -- slice_mesh_ex_never_panics_on_hostile_planes_and_indices 2>&1 | tee target/test-output.log`
- **AC-4** `sort_slice_planes` returns `[0.5, 1.0, 1.0, 2.0]` for the input `[2.0, 0.5, 1.0, 1.0]` (descending input is normalized, not rejected), returns an empty vector for an empty input, returns `[1.0]` for `[1.0]`, preserves duplicate planes, and orders a `-0.0`/`0.0` pair without losing either; `SlicePlaneError` is `std::error::Error` and its display names the plane value and its index. `cargo test -p slicer-core --test triangle_mesh_slicer_tdd -- sort_slice_planes_orders_and_keeps_duplicates 2>&1 | tee target/test-output.log`
- **AC-N4** `sort_slice_planes` rejects `[1.0, NAN]` with `SlicePlaneError::NonFinitePlane { index: 1, .. }`, `[f32::INFINITY, 1.0]` with `index: 0`, and a single `[f32::NEG_INFINITY]` with `index: 0` — before any sorting happens, so the reported index is the caller's index, not a post-sort position. `cargo test -p slicer-core --test triangle_mesh_slicer_tdd -- sort_slice_planes_rejects_non_finite_planes 2>&1 | tee target/test-output.log`
- **AC-5** `split_connected_components` skips a face whose three indices are not all inside `vertices` (a two-solid fixture plus one bomb face still yields exactly two components, and a bomb face alone yields none), while every pre-existing test in that binary still passes unchanged. `cargo test -p slicer-helpers --test split_tdd 2>&1 | tee target/test-output.log`
- **AC-6** `ExactZQueryService::prefetch_cross_sections` still serves the single-Z answer for an unsorted, duplicated, signed-zero-mixed plane list and builds the object's z-independent terms exactly once; a list containing `NaN` or `INFINITY` leaves every finite plane queryable with the unchanged result and still builds the terms once. `cargo test -p slicer-wasm-host --test contract exact_z_support_query 2>&1 | tee target/test-output.log`
- **AC-7** `load_model` returns `ModelLoadError::Mesh(..)` for a 3MF whose `<triangle>` references a vertex ordinal outside that object's vertex list, for an STL fixture carrying a `NaN` vertex, and for an OBJ fixture carrying a non-finite vertex (`v NaN 0 0`, referenced by one face so `tobj` actually emits it) that arrives as `ModelLoadError::Mesh(MeshValidationError::NonFiniteVertex { .. })` — each naming the variant of `MeshValidationError` that fired — while the existing cube fixtures for all three formats still load. Do not try to reach `IndexCountNotTriangleMultiple` through `load_model`: `load_obj` calls `tobj::load_obj(path, &tobj::GPU_LOAD_OPTIONS)`, and that profile sets `triangulate: true`, so `tobj` emits exactly one index triple per triangle and no OBJ file can produce an index count that is not a multiple of three. That condition is pinned at its own seam instead — by AC-N3 against `validate_mesh`, plus the `checked_mesh` unit test in Step 7. `cargo test -p slicer-model-io --test model_loader_tdd 2>&1 | tee target/test-output.log`
- **AC-8** The three loaders' `u32` merge arithmetic is checked: the extracted offset helper returns `None` for `(u32::MAX - 1, 5)` and `Some(u32::MAX)` for `(u32::MAX - 5, 5)`, and `load_obj` on a merged fixture still produces the same indices as before the refactor. `cargo test -p slicer-model-io --lib 2>&1 | tee target/test-output.log`
- **AC-N5** `load_model_with_options` on a 3MF whose `3D/3dmodel.model` member is 4096 bytes with `max_3mf_member_bytes = 1024` returns `ModelLoadError::ThreeMfMemberTooLarge { byte_len: 4096, limit: 1024, .. }` naming that member, and returns no partial `MeshIR`; the same archive with `max_3mf_member_bytes = 4096` loads. `cargo test -p slicer-model-io --test model_loader_tdd -- load_3mf_member_over_the_limit_is_rejected 2>&1 | tee target/test-output.log`
- **AC-N6** `load_model_with_options` rejects `max_3mf_member_bytes = 0`, `max_3mf_member_bytes = usize::MAX`, `max_3mf_total_bytes = 0` and `max_3mf_total_bytes = usize::MAX` with `ModelLoadError::InvalidLoadOptions` whose display names the field and says the value is not "unlimited", and it does so before format detection (a `.nope` path still reports the options failure). `cargo test -p slicer-model-io --test model_loader_tdd -- invalid_load_options_are_rejected 2>&1 | tee target/test-output.log`
- **AC-N7** `load_model_with_options` rejects an archive whose two sub-model members are each under `max_3mf_member_bytes` but whose accumulated total exceeds `max_3mf_total_bytes`, and the error names the running total and the limit. `cargo test -p slicer-model-io --test model_loader_tdd -- load_3mf_total_bytes_over_the_limit_is_rejected 2>&1 | tee target/test-output.log`
- **AC-N8** The sidecar, project-settings, project-classification and layer-range caps are all enforced at a kilobyte scale through the crate-private seams, each against its own 2048-byte member: `parse_3mf_sidecar_with_limits` on `Metadata/model_settings.config` with `max_3mf_member_bytes = 1024` yields the empty `ParsedSidecar` (the value the missing-sidecar and read-error arms already return), `read_3mf_project_settings_with_limits` yields `None`, `is_project_3mf_with_limits` on a 3MF whose `3D/3dmodel.model` is padded to 2048 bytes yields `false`, and `read_3mf_layer_config_ranges_with_limits` on a 2048-byte `Metadata/layer_config_ranges.xml` yields `Err(LayerRangeParseError::ArchiveRead { .. })` whose `detail` names that member, `2048` and `1024`; with `max_3mf_member_bytes = 4096` all four return what the default limits return for the same archives, and a 3MF with no range member still returns `Ok(Vec::new())` at the 1024-byte cap. `cargo test -p slicer-model-io --lib 2>&1 | tee target/test-output.log`
- **AC-9** Property `H-MESH-BOUNDARY` is registered in `test-properties.toml` with `package = "slicer-core"`, `target_kind = "test"`, `target_name = "property_geometry"`, `test_name = "proptest_mesh_boundary_totality"`, `production_symbol = "slicer_core::triangle_mesh_slicer::slice_mesh_ex"`, `production_path = "crates/slicer-core/src/triangle_mesh_slicer.rs"`, `features = ["slicer-core/property_testing"]`, `requires_host_algos = false`, `requires_scad = false`, `generator_version = 1`, `charter = "docs/testing/properties.md#h-mesh-boundary"`, routine `cases = 64` / extended `cases = 512`, and `bounds = { max_indices = 32, max_planes = 6, max_coord_mm = 8 }`; for arbitrary index tables and arbitrary plane vectors `slice_mesh_ex` returns `zs.len()` layers without panicking, and `validate_mesh` returns `Ok` if and only if the table is a triangle multiple, every index is in range, and every vertex is finite. `cargo xtask test --summary --properties --property H-MESH-BOUNDARY --tier routine 2>&1 | tee target/test-output.log`
- **AC-10** Property `H-IO-3MF-LIMITS` is registered with `package = "slicer-model-io"`, `target_kind = "test"`, `target_name = "property_io"`, `test_name = "proptest_three_mf_member_limits"`, `production_symbol = "slicer_model_io::load_model_with_options"`, `production_path = "crates/slicer-model-io/src/loader.rs"`, `features = ["slicer-model-io/property_testing"]`, `requires_host_algos = false`, `requires_scad = false`, `generator_version = 1`, `charter = "docs/testing/properties.md#h-io-3mf-limits"`, routine `cases = 64` / extended `cases = 512`, and `bounds = { max_member_bytes = 4096, max_members = 3, max_cap = 2048 }`; for drawn member sizes and drawn caps, acceptance is exactly "every member's uncompressed size is at most `max_3mf_member_bytes` and the sum is at most `max_3mf_total_bytes`", with a member one byte over the cap always rejected. `cargo xtask test --summary --properties --property H-IO-3MF-LIMITS --tier routine 2>&1 | tee target/test-output.log`
- **AC-11** The `H-MESH-SLICE` charter no longer claims that unsorted planes and invalid indices are "outside any rejection contract", `H-HELPERS-SPLIT` states the out-of-range skip and drops "no malformed-index error contract exists" in favour of the skip contract, and `docs/testing/properties.md` carries both new charters in the established shape — a `Registry record:` paragraph followed by the eleven `###` subheadings the neighbouring charters use (Stable property ID, Owner, Contract, Domain, Strategy, Oracle, Tolerance, Shrinking, Execution, Failure record, Acceptance). The `H-MESH-SLICE` wording must match `sort_slice_planes`' all-or-nothing contract: `Err(SlicePlaneError::NonFinitePlane)` returns **no** plane list, so the charter must not say "rejects the non-finite plane and returns the rest" — that describes a filter, and this function returns `Result<Vec<f32>, SlicePlaneError>`. Write the two clauses as separate sentences, each on its own source line, so these checks can match a hard-wrapped paragraph: `rg -q "rejects any plane list containing a non-finite plane" docs/testing/properties.md && rg -q "returns finite lists in ascending order with duplicates preserved" docs/testing/properties.md && rg -q "^## H-MESH-BOUNDARY" docs/testing/properties.md && rg -q "^## H-IO-3MF-LIMITS" docs/testing/properties.md`
- **AC-N9** `load_model` — the production entry with default limits — produces byte-identical `MeshIR` for the three cube fixtures before and after this packet's `slicer-ir` and loader changes: the same object count, vertex counts, index tables, `build_volume`, and per-object `world_z_extent`. `cargo test -p slicer-model-io --test model_loader_tdd 2>&1 | tee target/test-output.log`
- **AC-12** `phase1_remove_degenerates` (`crates/slicer-helpers/src/repair.rs`) resolves all three indices through `vertices.get` before any dereference and drops a triangle with any out-of-range index from the kept set — without incrementing `degenerate_removed` and without adding a `RepairWarning` — so repair is total over arbitrary index tables; the skip is documented on the function; valid input is byte-identical. Proven by the bomb and all-invalid cases in `cargo test -p slicer-helpers --test repair_tdd 2>&1 | tee target/test-output.log`.
- **AC-13** `phase2_normalize_orientation` (`crates/slicer-helpers/src/repair.rs`) builds an up-front index-range-only validity mask and filters seed candidates before `min_by`, so an invalid triangle never seeds; the `centroid_z` closure and the `partial_cmp(...).unwrap_or(Ordering::Equal)` comparator stay byte-identical (NaN-z Equal behaviour preserved), adjacency and the BFS are unchanged, and an empty filtered iterator breaks the component loop. Pinned by in-source tests: `cargo test -p slicer-helpers --lib 2>&1 | tee target/test-output.log`.
- **AC-14** `compute_centroid` (`crates/slicer-helpers/src/repair.rs`) returns `Option<Point3>` — all-or-nothing via `get?` on the first out-of-range index, with a zero-count guard before the division — and the phase-3 caller skips the ENTIRE fan-cap on `None` (no centroid vertex, no cap triangles, no `open_edges_closed` increment). A subset average over only the valid vertices is rejected: it would fabricate geometry while the cap triangles still emit the raw out-of-range ids. The `Some` path is bit-identical. Pinned by in-source OOB/empty/valid tests: `cargo test -p slicer-helpers --lib 2>&1 | tee target/test-output.log`.
- **AC-15** `compact_mesh` (`crates/slicer-helpers/src/decimate.rs`) iterates the index table in triangle chunks, skipping trailing partial chunks and chunks with any out-of-range index; every `old_to_new`/`original_vertices` access is dominated by the same-index bounds resolution through `original_vertices.get`; the output index table is always a multiple of three with every index in range; valid input is byte-identical. Pinned by in-source mid-stream/all-invalid/trailing-partial tests: `cargo test -p slicer-helpers --lib 2>&1 | tee target/test-output.log`.
- **AC-16** Preservation: every pre-existing `repair_tdd`/`decimate_tdd` test passes unchanged, and no public `decimate()` bomb test is added — `meshopt::simplify*` runs before `compact_mesh` and is not vendored, so such a test could pin UB inside meshopt rather than this guard. The site-2..4 guards are defense-in-depth pinned in-source, with reachability recorded honestly in Deviations; a pre-meshopt input gate is follow-up only. `cargo test -p slicer-helpers --test repair_tdd 2>&1 | tee target/test-output.log` and `cargo test -p slicer-helpers --test decimate_tdd 2>&1 | tee target/test-output.log`.

## Verification

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality`
- `cargo test -p slicer-ir --test mesh_validation_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-core --features host-algos --test triangle_mesh_slicer_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-core --features host-algos --lib 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-core --features host-algos --no-fail-fast 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-model-io --test model_loader_tdd 2>&1 | tee target/test-output.log`
- `cargo xtask test --summary --properties --property H-IO-ID --property H-IO-EXTENT --property H-IO-PLACEMENT --property H-IO-3MF-LIMITS --tier routine 2>&1 | tee target/test-output.log`
  (registry-backed lane replacing the invalid plain
  `cargo test -p slicer-model-io --features property_testing`: the generated
  properties read `PNP_PROPERTY_CONTEXT` through `PropertyRun`, so a plain
  `cargo test` of them is invalid by design)
- `cargo xtask test --summary --properties --property H-HELPERS-SPLIT --tier routine 2>&1 | tee target/test-output.log`
  (registry-backed lane replacing the invalid plain
  `cargo test -p slicer-helpers --features property_testing`)
- `cargo test -p slicer-helpers --features property_testing --test property_helper_controls 2>&1 | tee target/test-output.log`
  (the explicit non-registry control binary: hand-built deterministic witnesses
  that never construct a `PropertyRun`, so plain `cargo test` is correct here
  and no registry execution substitutes for them)
- `cargo test -p slicer-helpers --lib 2>&1 | tee target/test-output.log`
  (in-source AC-13/AC-14/AC-15 guard pins)
- `cargo test -p slicer-helpers --test repair_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-helpers --test decimate_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-wasm-host --test contract 2>&1 | tee target/test-output.log`
- `cargo xtask test --summary --properties --property H-MESH-BOUNDARY --tier routine 2>&1 | tee target/test-output.log`
- `cargo xtask test --summary --properties --property H-IO-3MF-LIMITS --tier routine 2>&1 | tee target/test-output.log`
- Shared H-GCODE evidence (test-only commit; production `emit.rs` unchanged —
  see Deviations): `cargo test -p slicer-gcode --features property_testing --test property_gcode -- gcode_feedrate_controls 2>&1 | tee target/test-output.log`
  and `cargo test -p slicer-gcode --features property_testing --test property_gcode -- gcode_emission_controls 2>&1 | tee target/test-output.log`
  (every mutation rejected, including the sixth `InternalSolidAlias`);
  `cargo xtask test --summary --properties --property H-GCODE-FEEDRATE --tier routine 2>&1 | tee target/test-output.log`
  and `--tier extended`; `cargo xtask test --summary --properties --property H-GCODE-EMIT --tier routine 2>&1 | tee target/test-output.log`
  and `--tier extended`; `cargo xtask test --summary --properties --property H-GCODE-SERIALIZE --tier routine 2>&1 | tee target/test-output.log`;
  `cargo xtask test --summary --properties --property H-GCODE-TEMPLATE --tier routine 2>&1 | tee target/test-output.log`;
  named baselines `cargo test -p slicer-gcode --test gcode_feedrate_emission_tdd 2>&1 | tee target/test-output.log`,
  `cargo test -p slicer-gcode --test gcode_emit_format_tdd 2>&1 | tee target/test-output.log`
  and `cargo test -p slicer-gcode --test gcode_emit_tdd 2>&1 | tee target/test-output.log`
- `cargo xtask test --summary --properties --tier routine 2>&1 | tee target/test-output.log`
  (the whole routine lane, because the `property_testing` owner features are
  default-off: a bare `cargo test -p <crate>` compiles those binaries out and
  reports green with zero tests, which is the false-green trap AGENTS.md
  §Test Discipline describes)
- `cargo xtask build-guests --check` after `cargo xtask build-guests`, judged by exit code (0 fresh, 1 stale, 3 infrastructure) — never a `STALE:` grep
- Closure gate, after every command above passes: `cargo xtask test --summary --workspace`, dispatched
  to a sub-agent that returns `FACT pass/fail` (required because this packet marks every
  guest stale, so the closure run must go through the freshness gate)

## Docs impact

- `docs/02_ir_schemas.md` § IR 0 — MeshIR: add the normative loader-validation
  contract (`IndexedTriangleSet::try_new`'s three rejected conditions, "the loader
  rejects / the slicer skips", `ModelLoadLimits`'s two defaults and that exceeding
  them is `ModelLoadError::ThreeMfMemberTooLarge`), and state that no field is added
  so `CURRENT_MESH_IR_SCHEMA_VERSION` is unchanged.
  `rg -q "rejects a mesh whose index table is not a triangle multiple" docs/02_ir_schemas.md`
- `docs/testing/properties.md` § H-MESH-SLICE: replace the
  "Unsorted or duplicate planes, invalid indices and open meshes are outside any
  rejection contract and are never fed" sentence with the new contract. Duplicates,
  descending planes and open meshes stay legal; invalid indices are skipped; and
  `slice_mesh_ex` stays total, returning exactly `zs.len()` layers either way. The
  `sort_slice_planes` clause is all-or-nothing and must be written that way: it
  rejects any plane list containing a non-finite plane with
  `SlicePlaneError::NonFinitePlane`, and returns finite lists in ascending order
  with duplicates preserved. A rejected list yields no vector at all, so "rejects
  the non-finite plane and returns the rest" is the wrong sentence for this
  signature — that describes a filtering function, not one returning
  `Result<Vec<f32>, SlicePlaneError>`. Keep those two clauses on separate source
  lines inside the hard-wrapped paragraph.
  `rg -q "rejects any plane list containing a non-finite plane" docs/testing/properties.md`
- `docs/testing/properties.md` § H-HELPERS-SPLIT: state the out-of-range skip in
  Contract and replace the Acceptance sentence that claims no malformed-index
  handling exists. `rg -q "a face whose three indices are not all inside the vertex table is skipped" docs/testing/properties.md`
- `docs/testing/properties.md` § H-MESH-BOUNDARY (new charter, appended in the
  established shape: a `Registry record:` paragraph followed by the eleven `###`
  subheadings Stable property ID, Owner, Contract, Domain, Strategy, Oracle,
  Tolerance, Shrinking, Execution, Failure record, Acceptance — the same set
  `H-MESH-SLICE` and `H-HELPERS-SPLIT` already carry).
  `rg -q "^## H-MESH-BOUNDARY" docs/testing/properties.md`
- `docs/testing/properties.md` § H-IO-3MF-LIMITS (new charter, same eleven-heading
  shape as `H-MESH-BOUNDARY`).
  `rg -q "^## H-IO-3MF-LIMITS" docs/testing/properties.md`
- `docs/testing/properties.md` § Measured profiles: a new subsection recording both
  pilots' measured cases and wall times on this machine, with the invariants the
  neighbouring subsections record (`accepted_cases` equal to `cases`,
  `rejected_test_calls = 0`, `call_counts_complete = true`, `shrink_completed = null`).
  `rg -q "rust-audit-remediation_07_mesh-input-hardening" docs/testing/properties.md`

## Open questions

- `[FWD — RESOLVED by AC-12..AC-16]` `repair.rs` (`phase1_remove_degenerates`, the seed comparator's
  `centroid_z` closure, `compute_centroid`) and `decimate.rs` (`compact_mesh`) hold
  four more `vertices[idx as usize]` reads of the same class as `BUG-22`'s two named
  sites. They are out of scope above because their only production caller loads
  through the now-validated `load_model`. If the implementer finds a non-test caller
  that constructs an `IndexedTriangleSet` itself and passes it to
  `slicer_helpers::repair` or `slicer_helpers::decimate`, extend Step 3's guard to
  those four sites with the same `get`-and-skip shape; no criterion changes, and
  `AC-5`'s binary is the one that would prove it.
  **Resolution:** the trigger was found — the STEP importer builds
  `IndexedTriangleSet` values directly (`polygon_to_mesh_ir` in
  `crates/slicer-helpers/src/import/step.rs`) and passes them to `repair::repair`
  without going through `load_model` — so the four sites were guarded under
  AC-12..AC-16. Two corrections to this bullet are recorded in Deviations: the
  proving binaries are `repair_tdd`/`decimate_tdd`/in-source tests, not `AC-5`'s
  `split_tdd` binary (which proves the `split.rs` guard only), and the phase-2
  guard filters seed candidates before `min_by` rather than rewriting the
  comparator.
- `[FWD]` The two byte limits are PnP inventions with no canonical counterpart and
  no measurement behind them beyond the triangle-count arithmetic in Design notes.
  If implementation measures a legitimate fixture that needs more than 512 MiB for
  one member, raise the default and record the measurement in the charter rather
  than adding an exemption.
- `[FWD]` `H-MESH-BOUNDARY` is registered with `requires_host_algos = false`
  because its body calls only `slice_mesh_ex` and `validate_mesh`, neither of which
  is feature-gated, and the `property_geometry` target's own `required-features` is
  `["property_testing"]`. If adding the module makes that target fail to build
  without `slicer-core/host-algos`, set `requires_host_algos = true` (as every
  neighbouring record does) instead of adding a `#![cfg]` gate — a file-level gate
  in that binary is the false-green trap AGENTS.md §Test Discipline describes.

## Deviations

Recorded by the swarm planner during the preflight sanity-check against the live
tree (implement mode, packet 07). Both fixes are documentation-only: no acceptance
criterion, verification command, step, or scope item changed, so the packet was not
blocked.

1. **Stale `OrcaSlicerDocumented/` absence claim and wrong ZIP-library name**
   (Design notes, "`ModelLoadLimits` bounds bytes, nothing else"). The packet
   stated that canonical OrcaSlicer reads 3MF members through `libzip` and that
   `` `OrcaSlicerDocumented/` `` is "absent from this checkout". Against the live
   tree the directory is present (gitignored, see `.gitignore`) and contains the
   canonical source, and canonical extracts 3MF members through **miniz**, not
   libzip — verified at `PrusaFileParser::check_3mf_from_prusa`
   (`OrcaSlicerDocumented/src/libslic3r/Format/3mf.cpp`), which calls
   `mz_zip_reader_extract_file_to_mem` sized by the member's declared
   `stat.m_uncomp_size` with no byte cap. The sentence was corrected to name miniz
   and cite the function, and to state the directory is present. The substantive
   decision is unchanged: the two byte limits are PnP-invented and no canonical
   size policy is cited.
2. **Non-resolving `slicer_scad::conversion` citation** (Scope, Out bullet). The
   packet cited `` `slicer_scad::conversion` `` as already returning
   `Result<IndexedTriangleSet, ConversionFailure>`. That crate-qualified path does
   not resolve: the module is declared private (`mod conversion;` in
   `crates/slicer-scad/src/lib.rs`) and the converter is `pub(crate) fn convert_mesh`
   (`crates/slicer-scad/src/conversion.rs`), carrying exactly the cited signature
   driven by `&ScadLimits`. The bullet was corrected to cite the crate-private
   path. The scope decision is unchanged: slicer-scad's output is validated by
   construction and stays out of scope.

### Implementation-time records (AC-12..AC-16 guards and the shared H-GCODE commit)

Recorded by the implementation agent when applying the approved four-site guard
contract (AC-12..AC-16) and the shared test-only H-GCODE fix onto current
integration. None of these weakens an existing criterion; AC-12..AC-16 were
approved as exact guards before implementation.

3. **FWD-1 trigger found: the STEP importer bypasses the loader.**
   `polygon_to_mesh_ir` (`crates/slicer-helpers/src/import/step.rs`, the
   `IndexedTriangleSet { vertices, indices }` construction near the face
   collection loop) builds sets directly from truck polygon data, and
   `import_step_with_options` (same file, the `repair::repair(named.mesh.clone())`
   call in the component loop) passes them to `slicer_helpers::repair` without
   going through the now-validated `load_model`. This is the non-test
   self-constructing caller the first open question asked about, so the four
   sites were guarded (AC-12..AC-16) instead of recording a narrowing deviation.
   The `pnp_cli mesh repair|decimate` paths still load through `load_model`.
4. **Corrected proving binaries.** The first open question claimed "`AC-5`'s
   binary is the one that would prove it" — wrong: `split_tdd` proves the
   `split_connected_components` guard (AC-5) only. The four-site guards are
   proven by `repair_tdd` (AC-12 bomb and all-invalid cases), `decimate_tdd`
   (AC-16 preservation, existing tests unchanged) and the in-source test modules
   in `crates/slicer-helpers/src/repair.rs` and
   `crates/slicer-helpers/src/decimate.rs` (AC-13/AC-14/AC-15 pins, which call
   the private sites directly with hostile input).
5. **Filter-before-`min_by` is the spec-conformant phase-2 shape.** AC-13 keeps
   the `centroid_z` closure and the
   `partial_cmp(...).unwrap_or(Ordering::Equal)` comparator byte-identical and
   filters seed candidates through an up-front index-range-only mask before
   `min_by`; adjacency and the BFS are unchanged, an empty filtered iterator
   breaks the loop, and the NaN-z Equal behaviour is preserved (pinned in-source
   against a `total_cmp` mutant). Rewriting the comparator itself was rejected
   because it would change the NaN ordering contract.
6. **Subset-average rejected for `compute_centroid`.** AC-14 returns
   `Option<Point3>` all-or-nothing and the phase-3 caller skips the ENTIRE
   fan-cap on `None`. Averaging only the valid subset was rejected because it
   fabricates geometry while the cap triangles still emit the raw out-of-range
   ids; the `Some` path is bit-identical (pinned against an independent f32 bit
   pattern).
7. **Reachability recorded honestly.** Site 1 (`phase1_remove_degenerates`) is
   the load-bearing guard for the STEP trigger. Sites 2-4 are defense-in-depth:
   after phase 1 every surviving index is in range, and `decimate` reaches
   `phase2_normalize_orientation` only after `compact_mesh`, whose AC-15 guard
   guarantees in-range output. No public `decimate()` bomb test was added:
   `meshopt::simplify*` runs before `compact_mesh` and is not vendored, so such
   a test could pin UB inside meshopt rather than this guard; a pre-meshopt
   input gate is follow-up only (AC-16).
8. **Shared H-GCODE scope (test-only commit, landed in packet 07 first).**
   Production was already correct: `role_base_speed_mm_per_s`
   (`crates/slicer-gcode/src/emit.rs`) reads `internal_solid_infill_speed` for
   `ExtrusionRole::InternalSolidInfill` (wayfinder ticket 133), matching
   canonical `GCode::_extrude` (OrcaSlicerDocumented
   `src/libslic3r/GCode/GCode.cpp`), which reads `internal_solid_infill_speed`
   for `erSolidInfill`. The staleness was in the test oracle:
   `expected_base_speed_mm_per_s` (`crates/slicer-gcode/tests/property_gcode.rs`)
   aliased `RoleSlot::InternalSolidInfill` to `sparse_infill_speed`, and the
   fixtures left `internal_solid_infill_speed` at its default. Because the
   defaults of the two fields are equal, the feedrate charter could not
   discriminate the arm, and the emission charter was latently red on any
   `InternalSolidInfill` draw (oracle 65.0 vs production default 100.0). The
   test-only fix splits the oracle arm, sets distinct fixture values (emission
   `internal_solid_infill_speed = 66.0` vs `sparse_infill_speed = 65.0`), adds
   the sixth `InternalSolidAlias` mutation that `gcode_feedrate_controls` must
   reject, and corrects the `H-GCODE-FEEDRATE` charter citation from
   `GCode::_extrude_piece` to `GCode::_extrude` with its Acceptance mutation
   list updated. Production `emit.rs` is unchanged; packet 11 inherits this
   commit by rebase rather than a duplicate cherry-pick.
9. **Verification commands replaced with registry-backed lanes.** The two plain
   `cargo test -p <crate> --features property_testing` commands in the original
   Verification list were invalid (the generated properties read
   `PNP_PROPERTY_CONTEXT` through `PropertyRun`, so a plain run is invalid by
   design) and were replaced with `cargo xtask test --summary --properties`
   lanes for `H-IO-ID`/`H-IO-EXTENT`/`H-IO-PLACEMENT`/`H-IO-3MF-LIMITS` and
   `H-HELPERS-SPLIT`, while the explicit non-registry
   `property_helper_controls` binary (and the `property_gcode.rs` `*_controls`
   tests, which never construct a `PropertyRun`) is retained under plain
   `cargo test`.
