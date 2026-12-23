# Implementation Plan: skeletal-sentinel-and-layer-precision

Two independent halves share the plan's discipline rather than its code. Do the
skeletal half first (Steps 1-4): it touches only `slicer-core`, needs no guest
rebuild, and its suite is the longest-running check. Then the layer-planner half
(Steps 5-7), which does need a guest rebuild.

**TDD shape differs between the halves, by fact, not by preference.** Each
criterion below is one of three kinds, and the kind decides what "red" means for
it:

- **Red-first:** `AC-5` is red at HEAD (two `f32` planes survive a `1e-7` mm
  `f64` gap — measured on the tree: the two objects land on `16.0` and
  `16.000001907348633`, one region each) and `AC-1` is red at HEAD (three
  definitions). Write AC-5 before touching `lib.rs`; AC-1 goes green only at the
  end of Step 3.
- **Red-first by construction:** `AC-2` cannot exist before the `Option<f64>`
  signature. Land the new helper returning `Some(0.0)` for an unresolvable
  endpoint, run AC-2, watch its four `None` cases fail, then add the guard.
- **Regression pins, mutation-checked:** `AC-3`, `AC-4`, `AC-N1`, `AC-N2` and
  `AC-6` must each be observed failing against the mutation its step names, then
  passing. `AC-N3`, `AC-7`, `AC-8`, `AC-9` and `AC-10` constrain the refactor and
  hold both before and after; no honest mutation turns them red, so do not invent
  one — they exist to catch an over-correction (over-merging planes) or a stale
  artifact, and they would fail against those.

**Shared state across steps.** No struct gains, loses or retypes a field in either
half, so `src/property_tests.rs` compiles untouched and no production
struct-literal site moves. The *test* literals are not free, though:
`collect_enforced_files` (`xtask/src/check_literals.rs`) walks
`modules/core-modules/*/tests/**` with `ScanMode::WholeFile`, and
`LayerPlanningObject` (`crates/slicer-sdk/src/traits.rs`, a `pub` struct with six
named fields under `crates/*/src`) is a watched type. Every new
`LayerPlanningObject` literal in `tests/layer_planning_tdd.rs` therefore carries a
non-empty `// exhaustive: <reason>` on its opening-brace line or the line above, or
a top-level `..` FRU rest — the same form every existing fixture in that file
uses.

## Step 1: One `edge_length` owner returning `Option<f64>`

- Objective: collapse `graph.rs`'s `nearest_edge_length` onto a `pub(super)`
  `edge_length` whose `None` states "this half-edge has no resolvable `to`
  endpoint", and convert `get_nearest_beding`'s three reads.
- Surface:
  - `crates/slicer-core/src/skeletal_trapezoidation/graph.rs` `edge_length` (new):
    `pub(super) fn edge_length(graph: &SkeletalTrapezoidationGraph, edge_idx: usize) -> Option<f64>`.
    Return `None` when `graph.edges.get(edge_idx)` is absent, when
    `edge.start_vertex == NO_INDEX`, when `edge.twin == NO_INDEX`, when the twin's
    `start_vertex` is `NO_INDEX`, or when either vertex record is missing;
    otherwise `Some(hypot)` over the two `STVertex.position` values (each a
    `crate::voronoi::Vertex { x: f64, y: f64 }`).
    Reuse `centrality.rs`'s existing body for the geometry, not
    `propagation.rs`'s. Doc the invariant: `None` is PnP-only (a
    `compact_graph_after_collapse` artifact), canonical has no such half-edge.
  - `crates/slicer-core/src/skeletal_trapezoidation/graph.rs` `nearest_edge_length`:
    delete; its three call sites inside `get_nearest_beding` become
    `edge_length(self, edge_idx).unwrap_or(0.0)` — the form-2 rule, argued in the
    Approach note below.
  - `crates/slicer-core/src/skeletal_trapezoidation/graph.rs` `tests`: add the
    helper's unit tests (AC-2) alongside `clamp_implausible_vertex_*`.
- Approach note: `get_nearest_beding` accumulates a *travelled distance* and uses
  it as a `radius_units` budget, so an unresolvable edge must contribute `0.0`,
  not skip the neighbour: `edge_length(self, edge_idx).unwrap_or(0.0)`. A
  `continue` there would prune a neighbour that today's code relaxes through
  (design-note form 2).
- Fallout: none outside `graph.rs`; `centrality.rs`'s `pub(super)` copy and
  `propagation.rs`'s private copy both still exist at this point, so the tree
  compiles.
- Verify: `cargo test -p slicer-core --features host-algos --lib -- skeletal_trapezoidation::graph::tests 2>&1 | tee target/test-output.log`
- Done when: AC-2 passes, after its four `None` cases were first observed red
  against a body that returns `Some(0.0)` for an unresolvable endpoint. AC-1 is
  Step 3's, not this step's — two module-scoped copies (one `pub(super)`, one
  private) still exist here.

## Step 2: Delete `centrality.rs`'s copy and state its `None` rule

- Objective: route `filter_central` and `try_dissolve` through the shared helper
  with the same verdict `INFINITY` produced.
- Surface:
  - `crates/slicer-core/src/skeletal_trapezoidation/centrality.rs` `edge_length`:
    delete the `pub(super)` copy; `use super::graph::edge_length;`.
  - `crates/slicer-core/src/skeletal_trapezoidation/centrality.rs` `filter_central`:
    replace `d_d.is_finite() && d_d > EPS` with a match on the `Option` — `None`
    leaves `passes_predicate` false, `Some(d_d)` keeps `d_d > EPS` and the
    `d_r < d_d * cap` term. Update the "Infinite-length or unresolvable edges
    default to non-central" comment to name `None`.
  - `crates/slicer-core/src/skeletal_trapezoidation/centrality.rs` `try_dissolve`:
    `let Some(length) = edge_length(graph, edge_idx) else { return false; };`
    and drop the `!length.is_finite()` arm and the now-stale parenthetical in the
    `to_v == NO_INDEX` comment.
- Verify: `cargo test -p slicer-core --features host-algos --test centrality 2>&1 | tee target/test-output.log`
- Done when: the existing `centrality` binary is green with its three
  self-captured baselines unchanged (no re-capture needed). AC-3 lands in Step 4.

## Step 3: Delete `propagation.rs`'s copy and convert nine call sites

- Objective: give each remaining read an explicit, documented response.
- Surface: `crates/slicer-core/src/skeletal_trapezoidation/propagation.rs`
  - `edge_length` (private): delete; `use super::graph::edge_length;`. Fix its
    "scaled-integer unit space" doc claim on the way out — positions are `f64`
    Voronoi coordinates, not scaled integers.
  - `generate_transition_mids`, `generate_all_transition_ends`,
    `push_upper_end_on_successors`, `propagate_beadings_downward_with_transition_dist`:
    collapse `if len <= 0.0 || !len.is_finite() { continue; }` onto
    `let Some(len) = edge_length(graph, edge_idx) else { continue; };`
    (design-note form 1).
  - `generate_extra_ribs`: `let Some(edge_len) = edge_length(graph, edge_idx) else { continue; };`
    then keep the `edge_len <= DISCRETIZATION_STEP_UNITS` test. This is the site
    whose only guard is a *lower* bound, so an `INFINITY`-returning copy would slip
    through it (the edge is merely "long enough") while today's `0.0` copy is
    skipped as too short.
  - `filter_end_of_central_transition`: same form-1 conversion at its recursive
    `traveled + length` term.
  - `filter_transition_mids`, `dissolve_nearby_transitions`: form 1, with a
    comment recording *why* it is equivalent — only `generate_transition_mids`
    writes `transition_mids`, and it refuses an unresolvable edge, so no
    twin-less edge ever carries a mid.
  - `dissolve_nearby_transitions`: move the `ab_size` read after `aligned_idx` is
    known and scale a mid's `pos` by the length of the edge the mid lives on.
  - `propagate_beadings_upward`: form 2 —
    `graph.beading_dist_to_bottom_source[to_v] = from_dist + edge_length(graph, edge_idx).unwrap_or(0.0);`
    under the existing "the copy remembers how far it has travelled" comment. Do
    **not** `continue`: the side-table copy must still be written, and an
    unresolvable edge simply adds no distance.
- Fallout: none. Every signature stays identical; the helper is `pub(super)`.
- Verify: `cargo test -p slicer-core --features host-algos --test propagation --test arachne_transition_filter --test arachne_construction_transition_ends_splits 2>&1 | tee target/test-output.log`
- Done when: AC-1's `rg` now prints one line (the duplication is gone only after
  this step), those three binaries are green, and AC-N1/AC-N2 are red against a
  helper body that returns `Some(0.0)` for an unresolvable endpoint and green
  after.

## Step 4: Pin the skeletal behaviour at its public entry points

- Objective: prove the per-site rules from outside the module.
- Surface:
  - `crates/slicer-core/tests/centrality.rs`: AC-3. A helper body returning
    `Some(f64::INFINITY)` makes this test red — `INFINITY > EPS` and
    `d_r < INFINITY * cap` both hold, so the twin-less edge becomes central,
    which is exactly the failure the `Option` removes.
  - `crates/slicer-core/tests/propagation.rs`: AC-N1 and AC-N2. Build the
    hand-built `STHalfEdge`/`STVertex` graphs the file already uses, with one
    central edge whose `twin` is `NO_INDEX` and `start_vertex` valid.
  - `crates/slicer-core/tests/skeletal_trapezoidation.rs`: AC-4's
    `get_nearest_beding` case. The file already imports `NO_INDEX` and builds
    graphs directly. `unwrap_or(f64::INFINITY)` at Step 1's three call sites makes
    it red — the neighbour is pruned instead of relaxed through at zero cost.
- Verify: `cargo test -p slicer-core --features host-algos --test propagation --test skeletal_trapezoidation --test centrality 2>&1 | tee target/test-output.log`
- Done when: AC-N1, AC-N2, AC-3 and AC-4 pass, and
  `cargo test -p slicer-core --features host-algos --no-fail-fast` is green in
  full (`rg '^test result' target/test-output.log` shows no `FAILED`).

## Step 5: `f64` plane dedup in `merge_different_heights`

- Objective: decide plane identity in the precision the arithmetic uses.
- Surface: `modules/core-modules/layer-planner-default/src/lib.rs`
  - `same_plane` (new, beside `Z_EPS`): `fn same_plane(a: f64, b: f64) -> bool`,
    `(a - b).abs() < Z_EPS || (a as f32) == (b as f32)`. Doc both clauses: the
    first is the tolerance, the second keeps the emitted `LayerProposal.z` strictly
    ascending when the wire type cannot represent the gap.
  - `merge_different_heights`: `print_z` becomes an `f64`-returning closure over
    `raft_top + row.local_z`; `all_zs` becomes `Vec<f64>`; sort with
    `sort_by(f64::total_cmp)` (states intent, cannot panic on the finite schedule
    the module already validates); dedup with `same_plane`; the row-matching loop
    compares `print_z(row)` against the `f64` plane with `same_plane`; the
    `MergedLayer` literal takes `z: z_f64 as f32` as its only narrowing.
  - `merge_same_height`: `MergedLayer { z: z_f64 as f32, .. }` replaces the
    pre-narrowed `let z = z_f64 as f32;` binding; no numeric change.
- Fallout:
  - `MergedLayer.z` stays `f32`, so `src/property_tests.rs`'s `MergedLayer`
    fixtures and its `to_bits()` comparisons compile untouched, and no
    `RegionLayerProposal` literal changes.
  - `src/property_tests.rs` **is** in this half's blast radius even though it
    compiles unchanged: `model_general_planes` computes
    `let global = |row: &ModelRow| (raft_top + row.local_z) as f32;`, builds
    `Vec<f32>`, and dedups plus row-matches with `COINCIDENCE as f32`. It must
    not be rewritten onto `same_plane`, and the reason it stays a valid oracle is
    mechanical, not a promise: every generated fixture is built from integer
    1/1024 mm quanta (`quantized_spec`, `witness_spec`), and
    `check_native_lists`' derived conversion envelope rejects — as
    `CheckFailure::Oracle` — any fixture whose global top is not exactly
    representable in `f32` (`f64::from(narrowed).to_bits() != global.to_bits()`).
    On that corpus the smallest non-zero gap between two distinct planes is one
    quantum (`0.0009765625` mm ≈ 977 × `Z_EPS`, the module doc block's own
    argument), so `same_plane`'s tolerance clause can only fire on equal `f64`
    values and `(a as f32) == (b as f32)` is exactly `a == b`; the model's
    wire-space rule therefore agrees with the SUT's `f64` rule plane-for-plane
    without either side deriving the other. That is
    the distinction `docs/22_test_quality.md` §2.1 draws: the model states the
    *output* contract (`LayerProposal.z` is `f32`, and the emitted sequence is
    strictly ascending) rather than mirroring the *decision* (`same_plane`). The
    off-grid `raw_spec` fixtures that also reach `expected_table` through
    `checked_witness` (`fractional_height_specs`, `no_native_specs`,
    `ended_object_specs`, `rounding_probe_specs`) keep ≥ 0.1 mm (10⁵ × `Z_EPS`)
    between planes the model calls distinct, and the one pair it calls a single
    plane differs by ~1e-16 in `f64` (`0.2 + 2 × 0.2` = `0.6000000000000001`
    versus `0.3 + 0.3` = `0.6`), ten orders below `Z_EPS` — so the equivalence
    holds there too. If a later generator widening lets two planes fall inside `(Z_EPS, 0.1 mm)`, re-derive
    the model in pure `f64` plus a quantized `f32` wire-equality invariant — do
    not copy `same_plane` into it.
  - `src/property_tests.rs`'s module doc block enumerates `merge_different_heights`'
    and `merge_raft_sequences`' `1e-6` uses. Its "## `1e-6` uses" list stays true
    as a *value* claim (`Z_EPS` is `1e-6`) but goes stale as a *rule* description:
    after Steps 5-6 those two dedup/row-match pairs decide with `same_plane`
    (tolerance **or** equal `f32`), not with a bare `< 1e-6`, and
    `all_same_height` spells the tolerance `Z_EPS`. Edit that doc block in Step 6
    alongside the code it describes.
  - New fixtures add `LayerPlanningObject` literals in
    `tests/layer_planning_tdd.rs`. `LayerPlanningObject`
    (`crates/slicer-sdk/src/traits.rs`) is a watched type — a `pub` struct with six
    named fields — and `modules/core-modules/*/tests/**` is scanned
    `ScanMode::WholeFile`, so each literal needs a non-empty
    `// exhaustive: <reason>` on its opening-brace line or the immediately
    preceding line, or a top-level `..` FRU rest. Match the existing fixtures in
    that file; a missing waiver fails `cargo xtask check-literals`.
- Verify: `cargo test -p layer-planner-default --test layer_planning_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-5 (red before this step), AC-6 and AC-N3 pass and every existing
  fixture still passes unchanged. AC-6 goes red if `same_plane`'s
  `(a as f32) == (b as f32)` clause is dropped — the run then emits two
  `LayerProposal`s that both narrow to `99.2_f32`, so the emitted `z` sequence is
  not strictly ascending. Restore the clause rather than relaxing the test, and
  keep the fixture's planes written as `99.2_f32 as f64` plus a small `f64` delta:
  the decimal spelling `99.2 + 2e-6` sits above the `f32` rounding midpoint
  (`99.200000762939453125`) and rounds to a *different* `f32`, so it exercises the
  tolerance clause instead of the wire clause and the fixture stops testing this
  step.

## Step 6: One tolerance across both merge paths

- Objective: make the raft path use the same helper and the same spelling.
- Surface: `modules/core-modules/layer-planner-default/src/lib.rs`
  - `merge_raft_sequences`: build `all_zs` in `f64` from
    `first_layer_height + index * layer_height` without the `as f32` cast, dedup
    with `same_plane`, match regions with `same_plane`, narrow once in the
    `MergedLayer` literal. Replace both bare `1e-6` literals with `Z_EPS`.
  - `merge_layer_sequences` `all_same_height`: spell the two `1e-6` literals
    `Z_EPS` (value-identical; resolves the `[FWD]` on the tolerance's single name).
- Fallout:
  - `raft_top` is unchanged and still `f64`; `is_raft` stays `true` on the raft
    band only.
  - `src/property_tests.rs`'s `model_raft_planes` is the second wired model over
    this path: it takes
    `(spec.first_layer_height_mm + f64::from(index) * spec.layer_height_mm) as f32`,
    dedups with `COINCIDENCE as f32` and matches the per-object raft index the same
    way. Leave it in wire space for the reason Step 5 records — the quantum-grid
    corpus plus `check_native_lists`' `f32`-exactness envelope make its `f32` rule
    equivalent to `same_plane` without mirroring it — and do **not** re-point it at
    `same_plane` to "keep the two in sync". Also update the module doc block's
    "## `1e-6` uses" list in this step: `merge_raft_sequences`' dedup and raft-index
    match and `merge_different_heights`' global-Z dedup and row match are
    `same_plane` decisions over `Z_EPS`, not bare `1e-6` comparisons, and
    `all_same_height` now spells the tolerance `Z_EPS`.
- Verify: `cargo test -p layer-planner-default 2>&1 | tee target/test-output.log`
- Done when: AC-7 and AC-8 pass. Prefer the behavioural criteria over greps for
  the literal removal (README gotcha 7): AC-7 fails if the raft dedup and the raft
  region match disagree about the tolerance, which is what the two independent
  `1e-6` literals permit.

## Step 7: Docs, guest rebuild, and closure

- Objective: land the normative sentence and prove the guest artifact is fresh.
- Surface:
  - `docs/02_ir_schemas.md` § "Print top vs sample plane": one sentence —
    `LayerProposal.z` is narrowed from the planner's `f64` plane exactly once per
    emitted proposal, while plane dedup and row matching stay `f64`.
  - Rebuild the guest: `cargo xtask build-guests --force` (refreshes both
    `target/guests/` and the staged in-tree `.wasm` that
    `integrated_parity_harness::assert_guest_freshness` judges by mtime).
- Verify: `cargo xtask build-guests --check; echo $?` prints `0`.
- Done when: AC-9, AC-10 pass, and the full Verification block in
  `packet.spec.md` is green — including the single `cargo xtask test --summary --workspace`
  closure gate, dispatched to a sub-agent that returns `FACT pass/fail`.
