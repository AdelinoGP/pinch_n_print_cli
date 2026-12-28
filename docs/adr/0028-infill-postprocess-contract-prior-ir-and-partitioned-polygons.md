# ADR-0028 — `run_infill_postprocess` Takes Prior `InfillIR` as Input; `PerimeterRegionView` Carries the Partitioned Fill Polygons

## Status

Accepted (2026-07-01 grilling session; see §Amendment 2026-07-01 for the resolved options).
Lands with the infill-parity effort; companion to ADR-0025.

## Context

The `Layer::InfillPostProcess` stage exists in `STAGE_ORDER`
(`crates/slicer-scheduler/src/execution_plan.rs`) and the
`run_infill_postprocess` trait hook exists
(`crates/slicer-sdk/src/traits.rs`), but the stage is currently a
no-op for all shipping modules. Two contract gaps make it unusable as the home
for the infill linker (ADR-0025):

**Gap 1 — the builder is empty and the commit replaces.**
`crates/slicer-wasm-host/src/dispatch.rs` creates a **fresh empty**
`InfillOutputBuilder` for `Layer::InfillPostProcess` — it does not pass the
paths already emitted by `Layer::Infill`. And
`crates/slicer-runtime/src/layer_executor.rs`
(`LayerStageCommit::InfillPostProcess`) **discards** the existing `InfillIR`
(`take_infill()` with `_`) and replaces it wholesale with whatever the
post-process module emits. So a post-process module cannot read what
`Layer::Infill` emitted, and its output replaces the prior stage's work
entirely. A linker that needs to read raw segments and emit linked polylines is
impossible under this contract.

**Gap 2 — `PerimeterRegionView` lacks the partitioned fill polygons.**
`run_infill_postprocess` receives `&[PerimeterRegionView]`
(`crates/slicer-sdk/src/traits.rs`). `PerimeterRegionView`
(`crates/slicer-sdk/src/views.rs`) carries `wall_loops`, `infill_areas`
(the raw wall-inset polygon, pre-partition), `seam_candidates`, and
`resolved_seam` — but NOT `sparse_infill_area`, `top_solid_fill`,
`bottom_solid_fill`, or `bridge_areas`. Those four partitioned polygons live
only on `SliceRegionView` (`crates/slicer-sdk/src/views.rs`), which `run_infill` receives but
`run_infill_postprocess` does not. A linker that needs to re-clip connected
paths against the partitioned boundary cannot see the boundary.

The grilling (2026-07-01) confirmed the project owner wants the cross-module
post-pass linker to be real, not deferred. Both gaps must close.

## Decision

Two coordinated contract changes, both required for the infill-linker to
function:

### Change 1 — `run_infill_postprocess` receives the prior `InfillIR`

The `run_infill_postprocess` signature changes so the hook can read the paths
`Layer::Infill` already emitted. Two implementation options (pick at
implementation time; the WIT change is the same either way):

**Option 1a (pre-populated builder):** The host pre-populates the
`InfillOutputBuilder` passed to `run_infill_postprocess` with the prior
`InfillIR`'s `sparse_paths` / `solid_paths` / `ironing_paths`. The module reads
them from the builder, transforms them, and pushes the result back. The
builder becomes a read-write surface. Smaller WIT change (no new parameter; the
builder just arrives non-empty). Muddies the "builder is write-only" semantics
but is the smallest diff.

**Option 1b (new input parameter):** `run_infill_postprocess` gains a new
`prior_infill: infill-ir` (or `list<extrusion-path3d>`) input parameter,
alongside `output: infill-output-builder`. The builder stays write-only. The
module reads prior paths from the input, writes linked paths to the output.
Cleaner semantics; larger WIT change (new parameter on the export).

The implementation picks one. Both require a WIT schema bump on
`world-layer.wit` and a `SliceIR`/`InfillIR` schema version bump.

### Change 2 — `PerimeterRegionView` carries the four partitioned fill polygons

`PerimeterRegionView` (`crates/slicer-sdk/src/views.rs`) gains four
`Vec<ExPolygon>` fields mirroring `SliceRegionView`:
- `sparse_infill_area`
- `top_solid_fill`
- `bottom_solid_fill`
- `bridge_areas`

The host populates them at dispatch time
(`crates/slicer-wasm-host/src/dispatch.rs`) by copying from the
corresponding `SliceIR` region. The `perimeter-region-view` WIT resource
(`crates/slicer-schema/wit/deps/ir-types.wit`) gains the four fields. The
`PerimeterRegionViewBuilder` test fixture
(`crates/slicer-sdk/src/test_support/fixtures.rs`) gains setters for them.

### Change 3 — `LayerStageCommit::InfillPostProcess` merges, not replaces

`crates/slicer-runtime/src/layer_executor.rs` changes from
"discard-and-replace" to "merge" — the linker's emitted paths merge into the
existing `InfillIR` (or, under Option 1a where the builder was pre-populated,
the linker's output *is* the merged set, so replace is correct). The exact
merge semantics depend on Option 1a vs 1b and are decided at implementation.

## Consequences

**Positive**:
- The `Layer::InfillPostProcess` stage becomes usable. The infill-linker module
  (ADR-0025) can read prior-stage raw segments and the partitioned fill
  polygons, and emit linked polylines.
- The `run_infill_postprocess` hook graduates from no-op to load-bearing. Any
  future `Layer::InfillPostProcess` module (not just the linker) benefits from
  reading prior output.

**Negative**:
- **WIT schema bump triggers full guest-rebuild** (`cargo xtask
  build-guests`). Every guest's bindgen regenerates. Per `CLAUDE.md` WIT/Type
  Changes Checklist: search all `wit_host.rs`, `dispatch.rs`, and `wit_guest`
  modules for affected types; verify type identity across component boundaries;
  run `cargo build --tests` after WIT changes.
- **Every exhaustive match on `PerimeterRegionView` gains fields.** The blast
  radius is ~30 files (surveyed via grep): `slicer-sdk`, `slicer-wasm-host`,
  `slicer-macros`, `slicer-runtime` tests, `test-guests`, and several
  `core-modules`. Each must add the new fields to construction and (if
  exhaustive) to match arms. This is the standard schema-bump pattern
  (ADR-0002, ADR-0009, ADR-0010 all paid it).
- **`InfillIR` schema version bump** (minor, additive) for the prior-IR input
  path if Option 1b is chosen.
- **Test fixtures gain fields.** `PerimeterRegionViewBuilder` and every test
  that constructs a `PerimeterRegionView` must populate the new fields (or
  default them empty). Existing tests that don't care about fill polygons can
  leave them empty.

**Trade-offs we explicitly accept**:
- The schema bump cost is real (~30 files, full guest rebuild) but is the
  standard pattern. It is not a reason to defer the contract change. Deferring
  means the linker cannot exist, which means Architecture A cannot ship.
- The "builder is write-only" semantics (Option 1a) vs "new input parameter"
  (Option 1b) is an implementation detail. Both are valid; the implementation
  picks based on which produces cleaner host-dispatch code. The WIT change is
  the same shape either way (one new field or one new param).

## Amendment 2026-07-01 — options resolved, field list extended (grilling session)

The 2026-07-01 grilling session (recorded in the packet roadmap under `docs/spec_packets/_OLD/`, packets 129–140)
resolved every open choice in this ADR and extended the field list. These resolutions are
binding for the implementing packets:

1. **Option 1b selected.** `run_infill_postprocess` gains a `prior-infill` input parameter;
   the `InfillOutputBuilder` stays write-only. The parameter shape **mirrors `InfillIR`'s
   region buckets** (`InfillRegion { object_id, region_id, sparse_infill, solid_infill,
   ironing }`, `crates/slicer-ir/src/slice_ir.rs`) so region attribution comes free
   from the IR structure — no per-path origin field is needed.

2. **Change 3 resolved: the commit stays replace, with a full re-emit contract.** The
   postprocess module emits the COMPLETE replacement `InfillIR`, including buckets it did not
   transform (e.g. `ironing` passes through by re-emit; testable as paths-in == paths-out).
   This is safe because a stage with zero registered modules never produces a commit — the
   prior `InfillIR` is preserved (`crates/slicer-runtime/src/layer_executor.rs`; the
   replace at 1151-1156 fires only when a module actually ran). That preservation behavior is
   pinned by a negative acceptance criterion in the contract packet.

3. **`perimeter-region-view` gains six fields, not four.** Beyond `sparse-infill-area`,
   `top-solid-fill`, `bottom-solid-fill`, `bridge-areas`:
   - `tool-index` — host-computed at dispatch: variant-chain material tool →
     `RegionMapIR.extensions["extruder"]` → `DEFAULT_TOOL(0)`. Needed because tool is
     otherwise resolved per-entity only after this stage
     (`crates/slicer-runtime/src/layer_executor.rs`).
   - `wall-source-region-id: option<region-id>` — `none` = the region owns its walls;
     `some(base)` = the region shares the base region's walls (derived from the absence of a
     per-variant PerimeterIR entry, `crates/slicer-runtime/src/region_partition.rs`;
     later also populated for modifier sub-regions per ADR-0030).
   Both fields exist for the linker's wall-sharing-group connection predicate (ADR-0025
   §Amendment). Per-region *config* remains invisible at this stage
   (`crates/slicer-wasm-host/src/dispatch.rs` — a single global `ConfigView`);
   the linker deliberately uses path-level observables (`speed_factor`, endpoint widths)
   instead of config for compatibility checks.

## Amendment 2026-09-29 — "ran and re-emitted nothing" commits the empty replacement

Amendment 2026-07-01 item 2's preservation clause was read too loosely at the
producer boundary, and the loose reading shipped a containment hole.

**What item 2 said.** "This is safe because a stage with zero registered modules
never produces a commit — the prior `InfillIR` is preserved ... the replace
fires only when a module actually ran."

**What went wrong.** The *consumer* clause was right — `apply`'s
`InfillPostProcess` arm replaces whenever it is reached, and is reached only
when a module actually ran. But the **producer** (`deconstruct_layer_ctx`,
`crates/slicer-wasm-host/src/dispatch.rs`, and its native twin
`commit_native_layer_response`, `crates/slicer-wasm-host/src/marshal/native.rs`)
mapped an all-empty invocation output to `Ok(None)` for both infill stages. So a
linker that ran and clipped every path to nothing — a *verdict* — was encoded
identically to a stage that never ran — an *absence* — and the prior `InfillIR`
was preserved. On the affected layers that prior IR is the raw, bbox-expanded
emitter envelope the linker had just rejected: wayfinder perf-vs-orca ticket 35
measured 60 such classic Benchy layers carrying 68.0% of the printed sparse mm,
with 88.7% of one revived layer path outside the part cross-section.

**Contract, restated.** For `Layer::InfillPostProcess` only, a ran invocation
that re-emits nothing commits the **empty replacement set** — an `InfillIR` with
no regions and no raft regions. Absence still means no commit, and is still
reached by all the paths that never enter the commit producer: a stage with zero
registered modules, a per-layer region-split skip, or a fatal missing component
(ADR-0020 §Amendment). The two are now distinguishable at the boundary because
they are produced by different code paths, not by inspecting an empty payload.

`Layer::Infill` keeps its merge semantics and therefore keeps `Ok(None)` for an
empty output: for a merge stage "emitted nothing" genuinely means "no
contribution", and a merge into nothing is a no-op, not a replacement. The same
reasoning leaves `Layer::SupportPostProcess` unchanged: its shipped consumer
(`support-surface-ironing`) is additive, so an all-empty invocation must leave
the prior `SupportIR` untouched.

**Coverage.** `infill_postprocess_empty_replacement_supersedes_prior_ir`
(`crates/slicer-runtime/tests/contract/infill_postprocess_contract_tdd.rs`)
drives the real `com.core.infill-linker` over a raw envelope disjoint from its
sparse partition and asserts zero committed paths; its positive control
`infill_postprocess_inside_path_survives_so_the_clip_is_real` pins that the same
harness keeps an inside path, so the zero is a clip verdict and not a vacuous
harness. The pre-existing `infill_postprocess_absent_module_is_fatal_without_mutating_infill`
(AC-N1) still pins the preservation half.

The producer boundary itself is pinned on both legs by
`crates/slicer-wasm-host/tests/contract/infill_postprocess_empty_commit_tdd.rs`:
empty→empty-replacement and empty→commit-nothing on each leg, both-legs
agreement on the empty replacement, and
`raft_only_output_is_not_the_empty_case_on_either_leg` — the regression for a
predicate asymmetry fixed alongside this change (the native emptiness check
lacked `raft_fill`, so a native raft-only `InfillPostProcess` output was
dropped). Each of those assertions was watched red under a deliberately
reverted source before being accepted green.

## Amendment (2026-12-28) — a second occupant: `com.core.infill-gap-fill`

Packet [`orca-feature-gaps_63_infill-gap-fill`](../spec_packets/orca-feature-gaps_63_infill-gap-fill/packet.spec.md) adds the fill-side gap-fill pass (canonical `Fill::_create_gap_fill`, `FillBase.cpp`) as a second `Layer::InfillPostProcess` module. Five points follow.

1. **Per-region config is visible at this stage (correcting the 2026-07-01 amendment, item 3).** That item said per-region *config* "remains invisible at this stage … a single global `ConfigView`". It is no longer true: since packet 131 the `perimeter-region-view` `config` accessor is populated for this stage — the wasm leg resolves it through `indexed_region_origins` in `crates/slicer-wasm-host/src/host.rs`, and the native leg calls `PerimeterRegionView::set_config` in `native_infill_postprocess_regions`. `infill-gap-fill`'s per-region `gap_fill_target` (read from that view, falling back to the module config) depends on it.
2. **ADR-0025 Decision 2 still holds — connection stays single-owner.** Its "single `Layer::InfillPostProcess` module" is the single owner of path *connection*. `infill-gap-fill` connects, clips and chains nothing: it re-emits the linker's paths verbatim and appends `GapFill` chains derived from area the linked fill left uncovered. The stage therefore gains a second occupant with a different responsibility, not a second linker.
3. **Multiple modules compose module-by-module on this stage.** `execute_single_layer_inner` (`crates/slicer-runtime/src/layer_executor.rs`) builds each module's `LayerStageInput` from the arena and applies that module's `LayerStageCommit::InfillPostProcess` before the next module runs, so `infill-gap-fill` receives the linker's committed `InfillIR` as `prior_infill`. The ordering edge is the soft `compatibility.after` (ADR-0077 §Amendment), not a synthetic IR edge.
4. **`perimeter-region-view` gains four additive accessors.** `z`, `effective-layer-height`, `top-shell-index` and `bottom-shell-index` mirror the matching `slice-region-view` accessors, with `infill-gap-fill` as the concrete consumer: `z` stamps the appended paths (a wall-less sub-region has no walls to read it from), `effective-layer-height` is canonical `Flow::height()` for the spacing and width conversions, and the shell indices decide whether a solid bucket is canonical `stTop` / `stBottom` or `stInternalSolid`. The change stays inside `slicer:ir-handles@1.0.0`, following the `raft-fill` precedent (commit `c49f3410`).
5. **The re-emit obligation applies to every occupant.** Under Change 3 each `Layer::InfillPostProcess` module emits the complete replacement `InfillIR`: for every `prior_infill` region it calls `begin_region`, re-pushes every sparse, solid and ironing path verbatim and in order, then appends its own paths. Under `gap_fill_target = nowhere` (the canonical default) the output equals `prior_infill` exactly, which is what keeps a default-config slice byte-identical.

## Amendment 2026-12-28 — the narrow internal-solid polygon bucket

The full re-emit contract now covers a polygon bucket, not only paths.
`InfillRegion` gains `narrow_internal_solid_fill: Vec<ExPolygon>` (InfillIR
schema `1.3.0`, additive and `#[serde(default)]`), published by the
`Layer::Infill` internal-solid holder: it is the narrow part of canonical
`split_solid_surface` (`Fill/Fill.cpp`), the exact area the holder filled with
`FillConcentricInternal`.

- **Producer.** The holder (`rectilinear-infill`, `gyroid-infill`,
  `monotonic-infill`) publishes it at `Layer::Infill` through
  `infill-output-builder::push-narrow-internal-solid-fill`, correlated with the
  current origin like every other per-region push.
- **Mirror.** `prior-infill-region` carries
  `narrow-internal-solid-fill: list<ex-polygon>` so a `Layer::InfillPostProcess`
  module reads exactly what the holder claimed. The record field is a breaking
  shared-type change, so `slicer:ir-handles` and
  `slicer:layer-infill-postprocess` major to `2.0.0` (ADR-0045).
- **Re-emit duty.** Every post-process module re-emits the bucket verbatim for
  every region it re-emits, including when the region's paths moved to a
  `majority_owner`. `infill-linker` does so; `infill-gap-fill` uses it to exclude
  the narrow area from gap fill.
- **Emptiness.** Both producer-boundary predicates
  (`deconstruct_layer_ctx`, `commit_native_layer_response`) count the bucket, so
  a polygon-only output is not the "ran and re-emitted nothing" case — the same
  lesson the raft-fill bucket taught in Amendment 2026-09-29.

## Future-Reviewer Notes

- **Do not add fields to `PerimeterRegionView` that are not needed by a concrete
  `Layer::InfillPostProcess` consumer.** The four fill polygons are needed by
  the infill-linker. Future "nice to have" fields (e.g. `overhang_areas` on the
  post-process view) wait for a concrete consumer.
- **Do not split `run_infill_postprocess` into separate "read" and "write"
  hooks.** One hook that reads prior and writes new is the right granularity.
  Splitting introduces ordering complexity with no benefit.
- **The `InfillPostProcess` commit-merge (Change 3) is not the same as the
  `Infill` commit-merge** (`layer_executor.rs`, which merges multiple
  `Layer::Infill` modules' disjoint outputs). The post-process merge is
  "linker output supersedes the raw segments it linked." If this proves
  confusing, a future ADR can separate the two commit semantics explicitly.

## References

- `docs/adr/0025-infill-linker-as-raw-emit-post-pass.md` — Architecture A (why the linker needs this).
- `docs/adr/0026-infill-linking-algorithms-in-linker-module.md` — algorithm home.
- `crates/slicer-scheduler/src/execution_plan.rs` — `Layer::InfillPostProcess` in `STAGE_ORDER`.
- `crates/slicer-sdk/src/traits.rs` — `run_infill_postprocess` trait hook.
- `crates/slicer-wasm-host/src/dispatch.rs` — current dispatch (empty builder).
- `crates/slicer-runtime/src/layer_executor.rs` — `Infill` merge vs `InfillPostProcess` replace.
- `crates/slicer-sdk/src/views.rs` — `PerimeterRegionView` (lacks fill polygons).
- `crates/slicer-sdk/src/views.rs` — `SliceRegionView` (has the four fill polygons).
- `crates/slicer-schema/wit/deps/world-layer/world-layer.wit` — WIT signature (tier world; retired by packet 164 per ADR-0045 — the per-stage packages under `crates/slicer-schema/wit/deps/` are now authoritative).
- `crates/slicer-schema/wit/deps/ir-types.wit` — `perimeter-region-view` resource (target of the field addition).
- `CLAUDE.md` "WIT/Type Changes Checklist" — rebuild ceremony.
- `docs/adr/0002-wit-marshalling-type-unification.md` — prior WIT schema bump precedent.