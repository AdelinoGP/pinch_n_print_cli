---
packet: rust-audit-remediation_06_skeletal-sentinel-and-layer-precision
status: implemented
---

# Skeletal edge-length sentinel and layer-plane precision

## Goal

Give `slicer-core`'s skeletal trapezoidation one owner for half-edge length that
returns `None` for an unresolvable endpoint instead of three module-scoped copies
that disagree on what that endpoint is worth, and keep `layer-planner-default`'s
plane dedup and row matching in `f64` so a `1e-6 mm` tolerance never falls below
`f32` resolution on tall prints.

## Why

Two independent precision defects share one fix shape — a value is quantised
before the decision that consumes it — and both land on the prepass path that
every slice traverses.

**`INC-05`.** `crates/slicer-core/src/skeletal_trapezoidation/` carries three
module-scoped copies of the same Euclidean-length computation with two different
sentinels for the same condition: `centrality.rs`'s `pub(super) fn edge_length`,
`propagation.rs`'s private `fn edge_length`, and `graph.rs`'s private
`fn nearest_edge_length`. The `centrality.rs` copy returns `f64::INFINITY` and
its doc comment calls it "an unbounded ray has no finite length"; the other two
return `0.0` for exactly the same input. The
condition is reachable in production, not hypothetical: `twin == NO_INDEX` is a
construction artifact, documented at
`crates/slicer-core/src/skeletal_trapezoidation/graph.rs`
`compact_graph_after_collapse` ("cells whose point-cell range is rejected
(outside the polygon) or that are degenerate are never transferred, so the
opposite half-edge of that raw Voronoi edge is never mirrored and stays
twin-less"), and the `centrality.rs` module docs already record that this crate's
graph "includes exterior half-edges (rays to infinity) ... that OrcaSlicer's
richer graph construction never produces". The guards show the disagreement
directly: `filter_central`, `try_dissolve`, `generate_transition_mids`,
`generate_all_transition_ends`, `push_upper_end_on_successors` and
`propagate_beadings_downward_with_transition_dist` each test the value against
*both* sentinels (`length <= 0.0 || !length.is_finite()`), which only makes sense
if no one could say which sentinel the module means. The remaining reads consume
it unguarded, and there `0.0` and `INFINITY` decide differently:
`dissolve_nearby_transitions`, `filter_transition_mids`,
`filter_end_of_central_transition` and `propagate_beadings_upward` would either
dissolve at position zero or poison `beading_dist_to_bottom_source` with an
infinite travelled distance, `generate_extra_ribs`' single
`edge_len <= DISCRETIZATION_STEP_UNITS` test lets `INFINITY` through, and
`SkeletalTrapezoidationGraph::get_nearest_beding`'s breadth-first walk treats a
twin-less edge as zero-cost today and as never-traversable under `INFINITY`.

**`MX-015` with `X-BUG-05` and `X-DUP-01`.** `modules/core-modules/layer-planner-default/src/lib.rs`
holds `Z_EPS: f64 = 1e-6` documented as "plane-matching tolerance in millimetres,
shared by the sync grid and the global-Z dedup", but the global merge narrows
every plane to `f32` *before* deduping it
(`all_zs.dedup_by(|a, b| (*a - *b).abs() < Z_EPS as f32)`) and matches rows the
same way. One `f32` unit in the last place at `z` is `z * f32::EPSILON`, which
exceeds `1e-6` above ≈ 8.39 mm and exceeds `1e-6` outright at every `z >= 16 mm`
(`ulp(16.0) = 1.9073486e-6`). Base's 496-layer, 99.2 mm print is therefore past
the point where two `f64` planes less than `Z_EPS` apart can narrow to *adjacent*
`f32` values, fail the `1e-6` comparison, and emit two global layers for one
physical plane — each carrying only the rows of the objects whose schedule
happened to round to that side. `merge_raft_sequences`
repeats the pattern with a bare `1e-6` literal for both its dedup and its row
match, so the two merge paths no longer even agree on spelling the tolerance
(`X-BUG-05` refuted the tolerance *mismatch* claim, `X-DUP-01` refuted the
early-narrowing claim; the residual validated defect is this `f32` dedup).

One slice suffices because both halves are the same class of defect on
neighbouring prepass code, both need the same discipline (decide at the
precision the consumer can represent), and neither changes any schema, WIT
package, config key, or manifest field.

## Scope

- In: `crates/slicer-core/src/skeletal_trapezoidation/{graph,centrality,propagation}.rs`
  — one `edge_length` owner returning `Option<f64>`, the three copies deleted, and
  one explicit documented response per call site.
- In: `modules/core-modules/layer-planner-default/src/lib.rs` — `merge_different_heights`,
  `merge_raft_sequences`, `merge_same_height`, `merge_layer_sequences` and a new
  `same_plane`/`Z_EPS`-based tolerance helper; `f32` narrowing moves to the last
  statement before each `LayerProposal` is pushed.
- In: the `layer-planner-default` guest rebuild and `cargo xtask build-guests --check`.
- Out: the `f64`-on-Voronoi-vertices vs canonical `cast<int64_t>().norm()` rounding
  difference in `centrality.rs`'s existing doc note — already recorded, unchanged here.
- Out: `precise_z_height` / variable layer height (`docs/specs/orca-feature-gap/issues/145`),
  `slicing_mode`, and any layer-*count* semantics; only plane identity and precision change.
- Out: `M-LAYERS-SEQ` / `M-LAYERS-MERGE` property charters — the plan's §4.1 map
  assigns this packet no registered property, and `docs/testing/properties.md`
  keeps both records as they are.
- Out: any `docs/DEVIATION_LOG.md` row (see Design notes).

## Depends on

- `rust-audit-remediation_01_ci-gate-fail-closed` (`draft`): consumes no Rust code
  symbol. The dependency is ordering only — `cargo xtask build-guests --check`
  must already fail closed before this packet's guest freshness gate is
  trustworthy, because the `layer-planner-default` guest rebuild is this packet's
  closure evidence. Implementation must wait for packet 01 to reach
  `status: implemented`.

## Design notes

### `INC-05`: one owner, `Option<f64>`, explicit per-site response

Canonical supplies no sentinel to copy. `OrcaSlicerDocumented/src/libslic3r/Arachne/SkeletalTrapezoidation.cpp`
computes every edge length inline as `(from->p - to->p).cast<int64_t>().norm()`
returning `coord_t` — in `updateIsCentral`, `filterCentral`, `updateBeadCount`,
`filterNoncentralRegions`, `generateTransitionMids`, `filterTransitionMids`,
`dissolveNearbyTransitions`, `filterEndOfCentralTransition`,
`generateTransitionEnds`, `generateTransitionEnd`, `isGoingDown`,
`applyTransitions`, `generateExtraRibs` and `discretize` — because
`constructFromPolygons` always produces both endpoints of every half-edge. There
is no unresolvable case in canonical, so no canonical constant exists to inherit
and the "canonical sentinel" option in the plan's per-packet note has nothing to
name. `Option<f64>` is therefore the honest representation: `None` means "this
PnP half-edge has no resolvable `to` endpoint", which is a statement about PnP's
`boostvoronoi`-wrapping graph and not about OrcaSlicer.

Locked design:

- New single owner `pub(super) fn edge_length(graph: &SkeletalTrapezoidationGraph, edge_idx: usize) -> Option<f64>`
  in `crates/slicer-core/src/skeletal_trapezoidation/graph.rs` (siblings reach it
  as `super::graph::edge_length`; `centrality.rs` and `propagation.rs` already
  import from `super::graph`). It returns `Some(hypot(dx, dy))` only when
  `edge_idx` is in range, the edge's `start_vertex` is resolvable, the edge's
  `twin` is not `NO_INDEX`, the twin's `start_vertex` is resolvable, and both
  vertex records exist; otherwise `None`. Geometry is unchanged from today's
  three bodies.
- Delete `centrality.rs::edge_length`, `propagation.rs::edge_length` and
  `graph.rs::nearest_edge_length`. Each surviving call site states its own
  response, in one of three sanctioned forms:
  1. `let Some(len) = edge_length(graph, idx) else { continue; };` where the site
     already skipped a non-finite or non-positive length.
  2. `edge_length(graph, idx).unwrap_or(0.0)` where the value is a *travelled
     distance* accumulated along a traversal that must not stop — an unresolvable
     edge contributes no distance. This is `get_nearest_beding`'s three reads and
     `propagate_beadings_upward`'s `beading_dist_to_bottom_source` write.
  3. `None` ⇒ the site's own negative verdict, matching today's `INFINITY`
     handling: `filter_central`'s `passes_predicate` stays `false` and
     `try_dissolve` does not dissolve.
- Invariant to document beside the new helper and pin in a test: **only
  `generate_transition_mids` and `generate_all_transition_ends` write
  `transition_mids` / `transition_ends`, and both already refuse a non-finite or
  non-positive length, so a twin-less edge never carries a transition.** That is
  what makes forms 1 and 3 equivalent to today's `0.0` behaviour at
  `filter_transition_mids` and `dissolve_nearby_transitions`, which is where the
  two sentinels currently disagree.
- That invariant is also how this packet keeps
  `docs/adr/0035-arachne-faithful-emission-and-transitions.md`'s bar satisfied
  for `generateAllTransitionEnds` and `generateExtraRibs`, the two
  ADR-0035-named emitters whose length reads this packet converts: neither body
  changes an algorithm or a control-flow shape, only which value an unresolvable
  edge supplies and the form in which the call site states its response.
- `dissolve_nearby_transitions` must scale a mid's `pos` by the length of the
  edge the mid lives on (`aligned_idx`), not the edge the filter walked in from
  (`edge_idx`). The two are equal on every graph where both endpoints resolve,
  so this is a no-op on real graphs and a correctness repair for the asymmetric
  case.
- No `docs/DEVIATION_LOG.md` row. The unresolvable half-edge is a PnP compaction
  artifact (`graph.rs` `compact_graph_after_collapse`) that canonical's
  construction cannot produce, `centrality.rs`'s module docs already record the
  topology difference normatively, and after this packet no observable PnP
  behaviour departs from a canonical rule — there is no canonical rule to depart
  from. If implementation finds the resolution does change output on a real
  fixture, stop and file a row at the then-free ID re-derived with
  `rg -o '^\| DEV-[0-9]{3}' docs/DEVIATION_LOG.md | sort -u | tail -1` (never a
  frozen literal).
- Conforms to `docs/adr/0034-arachne-faithful-graph-construction.md` for the
  graph construction it edits and to
  `docs/adr/0035-arachne-faithful-emission-and-transitions.md` for the
  emission/transition surface whose length reads it converts: the packet changes
  how an unresolvable endpoint is *represented*, not how any length, centrality
  verdict, transition or rib is computed, so the faithful-port bars those ADRs
  set for `graph.rs` / `rib.rs` / `generate_toolpaths.rs` and for
  `generateAllTransitionEnds` / `applyTransitions` / `generateExtraRibs` are met
  by leaving every algorithm intact. No ADR is proposed, so no number is claimed
  and `docs/adr/` gains no file.

### `MX-015`: decide at `f64`, narrow once per emitted plane

- `merge_different_heights` and `merge_raft_sequences` build their plane list in
  `f64`, sort and dedup it in `f64`, and match object rows against it in `f64`.
  The single `as f32` cast per emitted plane happens in the `MergedLayer`
  construction, immediately before the value is pushed as `LayerProposal.z`.
  `MergedLayer.z` stays `f32` and no struct gains or loses a field, so
  `src/property_tests.rs`'s `MergedLayer` fixtures and every `RegionLayerProposal`
  literal compile unchanged.
- New private helper beside `Z_EPS`:
  `fn same_plane(a: f64, b: f64) -> bool { (a - b).abs() < Z_EPS || (a as f32) == (b as f32) }`.
  The first clause is the fix: two `f64` planes less than `Z_EPS` apart are one
  plane regardless of what `f32` does with them. The second clause preserves the
  invariant the current code gets for free by deduping after narrowing — the
  emitted `LayerProposal.z` sequence is strictly ascending — for a schedule fine
  enough that two planes `>= Z_EPS` apart still land on one `f32` (only
  reachable below the manifest's `layer_height` minimum of `0.01` mm at any
  printable `z`).
- `Z_EPS` stays `1e-6` mm and stays `f64`. It is documented as shared by the sync
  grid *and* the global-Z dedup, so `merge_raft_sequences`' two bare `1e-6`
  literals and `merge_layer_sequences`' `all_same_height` pair are spelled
  `Z_EPS`; the values are identical, so only the merge paths' agreement changes.
- The sync grid (`SyncGrid::next_after`, `SyncGrid::contains`, `synced_rows`,
  `ObjectPlan::syncs_as_uniform`) already compares in `f64` and is not touched.
- Behaviour on every existing fixture is unchanged: the tallest object in
  `layer_planning_tdd.rs` is `2.0` mm, where one `f32` unit in the last place is
  `1.19e-7` mm — four orders of magnitude below `Z_EPS` — so the old and new
  tolerances select the same planes. The new tests pin the region above the
  ≈ 8.39 mm crossover.
- The new fixtures live in
  `modules/core-modules/layer-planner-default/tests/layer_planning_tdd.rs`. That
  path is scanned whole-file by `cargo xtask check-literals`, and
  `LayerPlanningObject` (`crates/slicer-sdk/src/traits.rs`, a `pub` struct with
  six named fields) is a watched type, so every new literal carries the file's
  `// exhaustive: <reason>` waiver (a top-level `..` FRU rest is the only other
  accepted form). `src/property_tests.rs` keeps its existing `f32` wire-space
  model unchanged — `implementation-plan.md` Steps 5-6 record why that model
  stays an independent oracle rather than a copy of `same_plane`.

<!-- snippet: wasm-staleness -->
- Feeds guest WASM: run `cargo xtask build-guests --check` after edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness).

<!-- snippet: coord-system -->
- Units: 1 unit = 100 nm (10⁻⁴ mm), not OrcaSlicer's 1 nm; divide OrcaSlicer constants by 100 and convert with `Point2::from_mm` / `mm_to_units()` (`docs/08_coordinate_system.md`).

- `crates/slicer-core/**` is in `layer-planner-default`'s freshness closure even
  though `skeletal_trapezoidation` is `host-algos`-gated and never compiles for
  wasm32: `crates/slicer-sdk/Cargo.toml` path-depends on `slicer-core`
  unconditionally in `[dependencies]`, and the closure walk counts normal,
  target-specific, build and optional path edges
  (`docs/adr/0014-xtask-guest-discovery-via-validated-filesystem-walk.md`
  § Amendment — 2026-08-20). Editing `skeletal_trapezoidation/*.rs` therefore
  marks the guest stale, and Step 7's rebuild is not optional. Refresh the staged
  in-tree artifacts with `cargo xtask build-guests --force` before
  `crates/slicer-runtime/tests/common/integrated_parity_harness.rs::assert_guest_freshness`
  can pass. `--check` has a second failure mode — guest lockfile divergence — whose
  remedy is `cargo xtask build-guests --sync-locks`, not a rebuild.

<!-- snippet: orca-delegation -->
## OrcaSlicer references

Read `OrcaSlicerDocumented/` through a subagent. Cite by function name, never line number.

- `OrcaSlicerDocumented/src/libslic3r/Arachne/SkeletalTrapezoidation.cpp` `updateIsCentral`: `dD` is `(to.p - from.p).cast<int64_t>().norm()` — a `coord_t`, never a sentinel, because `constructFromPolygons` gives every half-edge both endpoints. Borrowed as the *value* rule; deliberately not borrowed as an error rule, because canonical has no unresolvable half-edge.
- `OrcaSlicerDocumented/src/libslic3r/Arachne/SkeletalTrapezoidation.cpp` `filterCentral`, `updateBeadCount`, `filterNoncentralRegions`, `generateTransitionMids`, `filterTransitionMids`, `dissolveNearbyTransitions`, `filterEndOfCentralTransition`, `generateTransitionEnds`, `generateTransitionEnd`, `isGoingDown`, `applyTransitions`, `generateExtraRibs`, `discretize`: each recomputes the same inline `norm()` and consumes it unguarded. Deliberately not borrowed: canonical never needs a guard, so the PnP guards in this packet are PnP-only and add no canonical behaviour.
- `OrcaSlicerDocumented/src/libslic3r/Slicing.cpp` `generate_object_layers`: layer Z is `coordf_t` (double) throughout. Borrowed as the precedent for keeping `layer-planner-default`'s plane arithmetic in `f64` and narrowing only at the wire boundary, which is what `docs/02_ir_schemas.md` § "Print top vs sample plane" already requires for the sample plane.

## Acceptance criteria

- **AC-1** `crates/slicer-core/src/skeletal_trapezoidation/` contains exactly one edge-length definition and no `nearest_edge_length`: `rg -n 'fn (edge_length|nearest_edge_length)\b' crates/slicer-core/src/skeletal_trapezoidation/` prints one line, in `graph.rs`, with signature `-> Option<f64>`. `cargo check -p slicer-core --features host-algos --all-targets`
- **AC-2** `skeletal_trapezoidation::graph::edge_length` returns `None` for each of the four unresolvable shapes — out-of-range `edge_idx`, `start_vertex == NO_INDEX`, `twin == NO_INDEX`, twin's `start_vertex == NO_INDEX` — and `Some(5.0)` for the vertices `(0.0, 0.0)` and `(3.0, 4.0)` in 100 nm units. `cargo test -p slicer-core --features host-algos --lib -- skeletal_trapezoidation::graph::tests::edge_length`
- **AC-3** `skeletal_trapezoidation::centrality::filter_central` leaves `central == false` on an edge whose `twin` is `NO_INDEX` even when both endpoints' `distance_to_boundary` are equal and above `CentralityParams::transition_filter_dist`, where the same graph with a resolvable twin and a radius swing smaller than `length * sin(transitioning_angle_rad / 2)` sets `central == true`. `cargo test -p slicer-core --features host-algos --test centrality -- twin_less_edge_is_not_central`
- **AC-N1** `skeletal_trapezoidation::propagation::generate_transition_mids` followed by `generate_all_transition_ends` on a graph containing one central, resolvable edge and one central edge whose `twin` is `NO_INDEX` leaves `transition_mids` and `transition_ends` empty on the twin-less edge, non-empty on the resolvable one, and does not panic. `cargo test -p slicer-core --features host-algos --test propagation -- twin_less_edge_gets_no_transition`
- **AC-N2** After the full `generate_transition_mids` → `generate_all_transition_ends` → `filter_transition_mids` pipeline, no edge with `twin == NO_INDEX` carries a `TransitionMiddle` or `TransitionEnd` — the precondition that makes `filter_transition_mids` and `dissolve_nearby_transitions`' skip-form equivalent to the old zero-length behaviour. `cargo test -p slicer-core --features host-algos --test propagation -- twin_less_edges_never_carry_transitions`
- **AC-4** `SkeletalTrapezoidationGraph::get_nearest_beding` returns the populated beading when it sits one resolvable edge beyond a `twin == NO_INDEX` edge whose `start_vertex` is valid and whose `radius_units` budget is not consumed by it, i.e. the unresolvable edge contributes `0.0` travelled distance rather than `INFINITY`. `cargo test -p slicer-core --features host-algos --test skeletal_trapezoidation -- nearest_beding_skips_unresolvable_length`
- **AC-5** Two objects, each carrying a **single-entry** explicit `layer_zs` schedule — `obj-A` at `z - 5e-8`, `obj-B` at `z + 5e-8`, where `z = (16.0 + f64::from(f32::from_bits(16.0f32.to_bits() + 1))) / 2.0` is the `f64` midpoint between `16.0f32` and its successor, so the two entries narrow to *different* `f32`s (`16.0` and `16.0000019073486328`) while differing by only `1e-7` mm — `DefaultLayerPlanner::run_layer_planning` pushes exactly one `LayerProposal`, whose `active_regions` holds two `RegionLayerProposal`s, one per `object_id` (`obj-A`, then `obj-B`). Pre-fix this fixture emits two `LayerProposal`s of one region each. Two objects, not one object with two entries: `merge_different_heights` consumes at most one row per object per plane (`cursors[i] += 1`), so a single object could never contribute two regions to one proposal — its second row would be orphaned. Both objects keep the same `layer_height` and set `first_layer_height` to their own entry, so `ObjectPlan::syncs_as_uniform` holds for both, `SyncGrid::for_plans` sees one distinct step and returns `None`, and no catch-up row enters the fixture. `cargo test -p layer-planner-default --test layer_planning_tdd -- plane_dedup_holds_across_f32_rounding_boundary`
- **AC-6** Each of AC-5's and AC-6's emitted `LayerProposal.z` sequences is strictly ascending — trivially so at one element, which is the point: that half of the assertion is the negative control, and the substantive half is the plane count and its regions — and the same two-object construction with `obj-A` at `base = 99.2_f32 as f64` (`99.1999969482421875`) and `obj-B` at `base + 1.5e-6` (`99.199998448242183713`) — `1.5e-6` mm apart, above `Z_EPS`, yet both narrowing to `99.2_f32` — yields one `LayerProposal` at `z == 99.2_f32` carrying both regions, never two at one `z`. These are exact `f64` values chosen to sit *below* the `f32` rounding midpoint between `99.2_f32` and its successor (`99.200000762939453125`): the decimal spelling `99.2 + 2e-6` crosses that midpoint and would round to two different `f32`s. Here `same_plane`'s tolerance clause is false (`|Δ| = 1.5e-6 >= Z_EPS`), so only its `(a as f32) == (b as f32)` clause keeps the plane single — drop that clause and the run emits two proposals that both narrow to `99.2_f32`, which the ascent assertion rejects. `cargo test -p layer-planner-default --test layer_planning_tdd -- emitted_plane_zs_stay_strictly_ascending`
- **AC-N3** The same two-object construction with `obj-A` at `base = 99.2_f32 as f64` and `obj-B` at `base + 1e-5` — `1e-5` mm apart, more than `Z_EPS` *and* more than one `f32` unit in the last place at `99.2` (`7.6293945e-6`), so the two entries narrow to distinct `f32`s — still produces two `LayerProposal`s with distinct `z`; the tolerance must not over-merge. `cargo test -p layer-planner-default --test layer_planning_tdd -- distinct_planes_beyond_z_eps_stay_separate`
- **AC-7** `merge_raft_sequences` deduplicates raft rows and matches their regions with the same tolerance and precision as the model-layer path: two objects' raft planes differing by `1e-9` mm in `f64` yield one raft `LayerProposal` carrying both, with `is_raft == true`. The assertion covers both halves — a dedup that merges planes the region match still rejects would drop a region, which two independent `1e-6` literals cannot rule out. `cargo test -p layer-planner-default --test layer_planning_tdd -- raft_plane_dedup_matches_model_layer_precision`
- **AC-8** Every pre-existing fixture in `layer_planning_tdd.rs` still passes unchanged. `test_multi_object_lcm_sync` keeps both objects on the uniform fallback (`layer_zs` empty; 0.2 and 0.3 mm layer steps over a 0.2 mm first layer) and its table `[(0.2, true, [obj-A, obj-B]), (0.4, false, [obj-A]), (0.5, false, [obj-B]), (0.6, false, [obj-A]), (0.8, true, [obj-A, obj-B]), (1.0, false, [obj-A]), (1.1, false, [obj-B]), (1.2, false, [obj-A])]`. `explicit_layer_zs_drive_a_verbatim_variable_schedule` keeps its one object's `layer_zs` of `[0.2, 0.4, 0.5, 0.6, 0.7, 0.8, 1.0]`, the emitted plane list `[0.2, 0.4, 0.5, 0.6, 0.7, 0.8, 1.0]`, and its `effective_layer_height` credits `[0.2, 0.2, 0.1, 0.1, 0.1, 0.1, 0.2]`. `cargo test -p layer-planner-default 2>&1 | tee target/test-output.log`
- **AC-9** The `M-LAYERS-SEQ` / `M-LAYERS-MERGE` charters still hold after the narrowing change. `cargo xtask test --summary --properties --property M-LAYERS-SEQ --property M-LAYERS-MERGE --tier routine` — the registry-backed lane; a bare `cargo test` of registered proptests panics with `missing_property_context` because `PropertyRun::new` (`crates/slicer-sdk/src/test_support/property_testing/run.rs`) requires `PNP_PROPERTY_CONTEXT`, which only the lane sets
- **AC-10** `cargo xtask build-guests --check` exits `0` after `cargo xtask build-guests --force`, proving the rebuilt `layer-planner-default` artifact embeds the unchanged WIT world and carries a current fingerprint. `cargo xtask build-guests --force && cargo xtask build-guests --check; echo $?`

## Verification

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo test -p slicer-core --features host-algos --no-fail-fast 2>&1 | tee target/test-output.log`
- `cargo xtask test --summary --properties --property M-LAYERS-SEQ --property M-LAYERS-MERGE --tier routine` (AC-9 charters via the registry-backed lane)
- `cargo test -p layer-planner-default 2>&1 | tee target/test-output.log` (non-property unit + integration tests)
- `cargo xtask build-guests --check` (exit code, never a `STALE:` grep)
- Closure gate, after every command above passes: `cargo xtask test --summary --workspace`
  (required because the packet rewrites a guest artifact; dispatch it to a sub-agent
  that returns `FACT pass/fail`, per AGENTS.md §Test Discipline)

## Docs impact

- `docs/02_ir_schemas.md` § Print top vs sample plane: add one normative sentence
  that `LayerProposal.z` (`layer-proposal.z: f32`) is narrowed from the planner's
  `f64` plane exactly once per emitted proposal, while plane dedup and row
  matching are `f64` — `rg -q "narrowed from the planner's \`f64\`" docs/02_ir_schemas.md`

## Open questions

- `[FWD]` `merge_layer_sequences`' `all_same_height` comparison spells the layer-height
  tolerance as a bare `1e-6`. Replacing it with `Z_EPS` is value-identical and keeps
  one name for the tolerance; folding it into Step 6 or leaving it are both green.
- `[FWD]` `dissolve_nearby_transitions` currently scales `pos` by `edge_idx`'s
  length while the mids live on `aligned_idx`. Scaling by `aligned_idx` is the
  design note's preference and is value-identical on every graph where both
  endpoints resolve; if the implementer finds a fixture where the two differ,
  AC-N2 is the criterion that must stay green either way.

## Deviations

- Review iteration 1 (blocker, packet-defect), fixed in this packet: AC-9 and the
  Verification block originally specified bare `cargo test -p layer-planner-default
  --features property_testing [--lib]`, which cannot pass as written — registered
  proptests panic with `PropertyRunError { kind: "missing_property_context" }`
  because `PropertyRun::new` requires `PNP_PROPERTY_CONTEXT`, set only by the
  registry-backed lane (`xtask/src/test.rs`, `xtask/src/properties/executor.rs`;
  registry records `test-properties.toml` M-LAYERS-SEQ / M-LAYERS-MERGE). AC-9 and
  Verification now use `cargo xtask test --summary --properties --property
  M-LAYERS-SEQ --property M-LAYERS-MERGE --tier routine`, and Verification
  additionally runs `cargo test -p layer-planner-default 2>&1 | tee
  target/test-output.log` for the non-property unit + integration tests. The AC-9
  criterion itself (both charters still hold) is unchanged; only the command form
  was corrected. Evidence: review-iteration-1 fix run — both charters VERDICT: PASS,
  64/64 accepted cases each, 0 rejects, clean census.
- Review iteration 1 (warning, assessed, not actioned): propagation.rs's form-1
  conversion dropped the old `len <= 0.0` arm at sites that divide by the edge
  length (`generate_all_transition_ends`, `push_upper_end_on_successors`). Every
  such division is followed by a comparison NaN fails (`>= 0.0`, `<= 1.0`,
  `> 0.0`), a NaN-ignoring `.min(1.0)` / `.max(0.0)` clamp, or an `f64::EPSILON`
  floor on the divisor, and `rib_source_foot` zero-guards its locally computed
  `len_sq` — so no non-finite value can reach `TransitionEnd.pos`,
  `transition_ratio`, or bead-count writes. The only behavioural delta is for
  resolvable coincident-vertex edges (hypot == 0.0 with both endpoints resolvable),
  which implementation-plan.md step 3 explicitly re-scoped when it prescribed the
  let-else form verbatim; restoring the `len <= 0.0` arm would contradict that
  prescription, i.e. it is a scope change rather than a warning fix.
