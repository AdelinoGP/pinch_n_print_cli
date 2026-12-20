---
packet: rust-audit-remediation_08_numeric-and-allocator-hardening
status: implemented
---

# Numeric and allocator hardening on SDK- and host-reachable paths

## Goal

Turn every remaining panic, `usize` underflow, out-of-bounds index, NaN
comparator, `INFINITY` sentinel that escapes into arithmetic, and
unwound thread-local on this census's SDK- and host-reachable numeric paths
into a defined value or a typed error.

## Why

Thirteen census rows (`BUG-17`, `BUG-18`, `BUG-19`, `BUG-20`, `BUG-21`,
`X-BUG-02`, `X-BUG-03`, `X-BUG-04`, `MX-010`, `MX-016`, `MX-020`, `M-02`,
`MR-012`) reduce to nine defect classes, one per paragraph below and in the order
listed. Each was re-read on live code during authoring, not taken from the
census summary; `X-BUG-02`/`MX-016` are one defect counted twice (so thirteen
rows are twelve distinct defects), and the plan's §2 correction that `X-BUG-04`'s
deadlock half is refuted holds on the live file.

The mapping, so the count above can be checked without re-deriving it:
`BUG-19`/`M-02`/`MR-012` (a zero count decremented), `BUG-17` (a zero count
divided by and used as a chunk width), `BUG-21` (a narrow ring accumulator),
`BUG-18` (an index read before the bounds check that rejects it), `BUG-20` (a
saturating numeric coercion), `X-BUG-02`/`MX-016` (non-finite scalar heights
accepted at the module boundary — the sort-comparator half of this defect was
already closed by packet 06, commit `c43e8809`), `MX-010` (an `INFINITY`
sentinel in arithmetic), `MX-020` (a `pub fn` asserting on a caller-supplied
argument), `X-BUG-03`/`X-BUG-04` (thread-local allocator state lost on unwind).

**A count that can be zero is decremented without a guard.**
`LimitedBeadingStrategy::compute` (`crates/slicer-core/src/beading/limited.rs`)
computes `inner_idx` as `self.max_bead_count / 2 - 1` inside a branch whose only
guard is `actual_count.is_multiple_of(2) && actual_count == self.max_bead_count`.
`max_bead_count == 0` satisfies both predicates — `0` is a multiple of two and
`DistributedBeadingStrategy::compute` returns an empty `Beading` for
`bead_count == 0` — so `inner_idx` underflows `usize`. `BeadingStrategyFactory`
passes `params.max_bead_count` to `LimitedBeadingStrategy::new` verbatim, so the
cap is only ever clamped by whoever built `ArachneParams`.
`SupportPlanner::plan_candidate`
(`modules/core-modules/traditional-support-planner/src/lib.rs`) computes
`candidate.global_layer_index.min(num_layers - 1)` from `layer_plan.layers.len()`;
`plan_for_object` does guard `num_layers == 0` before calling it, so the
underflow is unreachable from the module's own entry today, but the method
carries no guard of its own and `M-02` is one of the self-validated `V2` rows.
`plan_organic_tree` (`modules/core-modules/tree-support-planner/src/organic/mod.rs`)
is `pub` in a `pub mod organic`: on an empty `LayerPlanView` it underflows at
`layer_count - 1` in two places and indexes `layer_heights_mm[0]`.

**A zero count is used as a divisor and as a chunk width.**
`union_footprint_partitioned` (`crates/slicer-core/src/algos/mesh_analysis.rs`)
guards entry with `if tris.len() < min_facets { return union_ex(tris); }`, then
derives its Morton centroids with `sx / n` where `n` is
`tri.contour.points.len() as i128`, and sizes its parallel chunks with
`order.len().div_ceil(PARALLEL_UNION_CHUNKS)`. Both counts can be zero from the
function's own argument and input rather than from a malformed caller: a contour
with zero points makes the centroid division a divide-by-zero, and
`min_facets == 0` disables the only early return, so an empty `tris` reaches
`order.chunks(0)` — `0.div_ceil(48)` is `0` — which panics on the zero chunk
width. `compute_xy_footprint` is the sole caller and passes the private
`PARALLEL_UNION_MIN_FACETS`, so `BUG-17` is unreachable in production, which is
the census's own verdict. §1 fixes the class anyway; both guards are
filter-shaped, so they drop only rings that enclose no area (D3).

**A ring accumulator is narrower than its siblings.**
`signed_area_points` (`crates/slicer-core/src/polygon_ops.rs`) sums
`pts[i].x * pts[j].y - pts[j].x * pts[i].y` into an `i64`. The same crate
already runs this arithmetic in `i128` in `is_zero_width_excursion` and
`ring_double_area`, and `is_zero_width_excursion`'s own doc comment states the
`|coordinate| <= 2^30` bound that keeps those products under `2^63`. The
shoelace accumulates over the whole ring instead of over a local delta, so the
bound does not carry: `signed_area_points` is reached from `oriented_ring`
(which decides every Clipper output ring's winding) and from
`remove_small_and_small_holes`. The census's `PARTIAL` verdict is right about the
trigger magnitude — a four-term sum only reaches `i64::MAX + 1` once a coordinate
half-extent reaches `2^30` units, about 107 m, which no print bed produces. This
is boundary hardening on a `slicer-core` utility that every guest and every SDK
caller can reach with coordinates decoded from a user-supplied 3MF, which is
exactly the class §1 says is fixed rather than excused.

**An index is read before the bounds check that would have rejected it.**
`post_process_painted_lines`
(`crates/slicer-core/src/algos/paint_segmentation/colorize.rs`) sorts
`painted_lines` with a comparator that indexes
`contours[a.contour_idx].edges[a.line_idx]`, then runs a grouping loop whose
`if ci < contours.len() && li < contours[ci].edges.len()` check silently drops
exactly the records the comparator would have panicked on.

**A numeric coercion saturates instead of refusing.** `coerce_value`'s `"int"`
arm (`crates/slicer-config/src/ingestion.rs`) accepts any
`ConfigValue::Float(value)` that is finite and whole, then casts it with
`*value as i64`. Rust's float-to-int casts saturate, so an authored `1e30`
becomes `Int(i64::MAX)` and flows on to a fail-closed `require_int` reader as
if the author had written it. `ConfigIngestionError` already carries the
`TypeMismatch` variant the sibling rejection tests match on.

**A sort comparator could see NaN — comparator half already closed by packet
06.** `merge_raft_sequences` and `merge_different_heights`
(`modules/core-modules/layer-planner-default/src/lib.rs`) sorted Z planes with
`partial_cmp(...).unwrap()` until packet 06 commit `c43e8809` replaced both
sorts with `f64::total_cmp` over `Vec<f64>`, together with the `f64` plane
arithmetic that makes `f64` — not `f32` — the correct comparison type. That
comparator half of `X-BUG-02`/`MX-016` is closed on this tree; this packet
credits it, does not revert it, and does not re-implement the obsolete
`f32::total_cmp` substitution. The remaining half is the boundary: the entry
validates `layer_zs` for finiteness explicitly but only rejects
`layer_height`/`first_layer_height`/`object_height` with `<= 0.0`, which is
`false` for NaN and `+inf`, so a non-finite scalar height still reaches the
planner (a NaN `object_height` never satisfies the layer loop's termination
check). This packet adds the missing scalar finiteness validation (D5) and
keeps a regression pin proving the `f64::total_cmp` sorts tolerate NaN without
panic (AC-7, TEST_OR_DOC).

**An `INFINITY` sentinel escapes into arithmetic.** `signed_distance_to_contours`
(`modules/core-modules/seam-planner-default/src/contours.rs`) returns
`f32::INFINITY` when no contour segment exists. `build_seam_candidates`'s
predecessor-layer arm (`modules/core-modules/seam-planner-default/src/visibility.rs`)
adds the flow-width terms to that value and stores the result as `overhang` and
`unsupported_dist` on every `SeamCandidate` of the layer. `visibility` is
declared `#[allow(dead_code)]` and exercised only by tests (the module doc
comment records why), so the whole defect is currently latent — but the caller
maps *every* layer Z through `extract_layer_contours` with no empty-layer
filter, so a predecessor layer with no contour turns latent into live the moment
the dormant planner is reconnected. §1's "unreachable triggers are still fixed"
applies.

**A `pub fn` asserts on a caller-supplied argument.**
`contours_simplified` (`modules/core-modules/traditional-support-planner/src/agg_raster.rs`)
opens with `assert!(in_cell_offset_is_valid(offset_in_grid, pixel_size), ...)`.
The module is `pub mod agg_raster`, so an SDK caller or a guest-side arithmetic
mistake yields a panic (and, in a guest, a trap with no diagnostic) instead of a
reported contract violation. The single in-crate caller already clamps both
offsets into the bound, so the assert can only fire for a caller that skipped
the clamp. `SupportGrid::extract_islands` and `SupportGrid::extract_support`
propagate the same argument.

**The accounting allocator does not restore its thread-local state on unwind.**
`account` (`crates/slicer-runtime/src/report/allocator.rs`) sets `IN_ACCOUNTING`
and then manually clears it on the success path only, and detaches `CTX_STACK`
with `Cell::take` before re-attaching it. Any unwind between those two points
leaves the thread either permanently un-accounted (the flag stays set, so every
later allocation short-circuits) or with its scope stack silently emptied (every
later allocation becomes unattributed). The deadlock half of `X-BUG-04` is
refuted — `account` locks `stats_map()` only via `if let Ok(...)` and never holds
the guard across a re-entry — so only the restore-on-unwind half remains.

This is one coherent slice because every change is the same shape — a value,
index, or thread-local that is currently trusted becomes defined or reported —
and none of them changes a reachable output value: the guards fire only where
the code panics today, and the two behaviour changes (`M-02`'s decline,
`MX-020`'s error) replace a panic with a record. It lands as queue row #8 so it
runs after packet 01's fail-closed gates, under which the guest rebuild this
packet forces is actually verified.

## Scope

- In:
  - `slicer-core`: `i128` shoelace accumulation in `signed_area_points`; a
    zero-cap guard in `LimitedBeadingStrategy::compute`; empty-partition and
    degeneracy guards in `union_footprint_partitioned`; a pre-sort range filter
    in `post_process_painted_lines`.
  - `slicer-config`: an exact-range check on `coerce_value`'s `"int"` float arm.
  - `layer-planner-default`: finite-height validation at the module boundary
    (both Z-plane sorts already use `f64::total_cmp` — packet 06 `c43e8809` —
    and are not touched).
  - `traditional-support-planner`: an empty-plan decline in `plan_candidate`; a
    fallible `contours_simplified` / `extract_islands` / `extract_support`.
  - `seam-planner-default`: `Option<f32>` return from `signed_distance_to_contours`
    with explicit `None` arms in `build_seam_candidates`.
  - `tree-support-planner`: an empty-layer-plan refusal in `plan_organic_tree`.
  - `slicer-runtime`: RAII drop guards around `IN_ACCOUNTING` and `CTX_STACK` in
    `account`.
- Out:
  - `LimitedBeadingStrategy`'s reachable branches. ADR-0036 bars any change to
    the under-cap sentinel formula, the over-cap recompute, or
    `optimal_bead_count`; the guard is added *around* those branches, not inside
    them (D2).
  - `BeadingStrategyFactory` clamping `max_bead_count`. Silently rewriting an SDK
    caller's `ArachneParams` is a worse contract than refusing to panic on the
    value it was given (D2).
  - The widget-level guards that already exist: `plan_for_object`'s
    `num_layers == 0` early return, the module entry's `layer_plan.layers.is_empty()`
    refusals in both planners, and the `layer_zs` finiteness loop in
    `layer-planner-default`. Those stay exactly as they are; this packet adds the
    guards at the layer that currently lacks one, not at the layer that has one.
  - Converting sibling `partial_cmp(...).unwrap_or(Ordering::Equal)` sites in
    `tree-support-planner` to `total_cmp`. They have no census row and
    `unwrap_or(Equal)` is not a panic (D4).
  - `CTX_STACK`/`IN_ACCOUNTING` access during thread-local destruction
    (`LocalKey::with` panics on access during teardown). That is a distinct
    defect class with no census row; the guards keep the existing `with` calls
    (D9).
  - `X-BUG-04`'s deadlock. Refuted in plan §2 and re-confirmed on the live file;
    nothing in this packet changes the locking.
  - Any change to `slicer-core`'s public re-exports, WIT, IR fields, or schema
    versions. Every changed item outside ModuleError codes is private,
    `pub(crate)`, or crate-local.

## Depends on

- `rust-audit-remediation_01_ci-gate-fail-closed` (draft): consumes **no Rust
  code symbols**. It is a gate dependency only — this packet forces a full guest
  rebuild (D7), and packet 01 is what makes `cargo xtask build-guests --check`
  and `cargo xtask test --summary` fail closed instead of reporting green on a
  discovery or parse failure. Implementation must wait for it, or run the
  freshness check by hand and confirm it prints one line per guest.
- Orca-gap issue [238](../../specs/orca-feature-gap/issues/238-fix-wipe-speed-and-initial-layer-travel-speed-percent-ingestion.md)
  (re-verified open and unassigned at implementation preflight): `BUG-20` edits
  `coerce_value`'s `"int"` arm while 238 edits the `"float"` and
  `float_or_percent` registration around it. No symbol is shared, so this is a
  merge-order coordination, not a code dependency (D6).

## Design notes

**D1 — `BUG-21` entity is `i128`, not `f64`.** `signed_area_points` must keep its
`f64` *return* type: `signed_area` feeds `remove_small_and_small_holes`'s
`f64` `min_area`/`min_hole_area` comparisons and `oriented_ring`'s `> 0.0` sign
test. Only the accumulator widens: `i128` sums of `i128::from(x) * i128::from(y)`
converted once at the end. Accumulating in `f64` instead would round any ring
whose shoelace exceeds `2^53` and would turn `oriented_ring`'s `> 0.0` sign test
into a rounding artefact on a near-degenerate ring, so it is not an option even
though the return type stays `f64`.

**D2 — `BUG-19`'s guard goes outside ADR-0036's branches.** ADR-0036 sets the bar
as "a faithful, algorithm-level port of `LimitedBeadingStrategy.cpp` in ALL
branches". The under-cap sentinel branch computes `max_bead_count / 2 - 1` and
is reachable only for an even `max_bead_count >= 2`, which canonical's
`2 * inset_count` always satisfies; with `max_bead_count == 0` canonical
underflows the same `size_t` subtraction. The guard is therefore
`actual_count >= 2` added to the *entry condition* of that branch, leaving its
body byte-identical. Clamping in `BeadingStrategyFactory` was rejected: the
factory is an SDK-visible constructor whose caller may legitimately be modelling
a zero-wall region, and silently raising the cap to 2 would change bead geometry
rather than refuse to panic.

**D3 — `BUG-17`'s partition drops only zero-area rings.** The fix filters the
contour list to rings with at least three points before building Morton
centroids, and returns `union_ex(tris)` when nothing survives. Two things make
that exact rather than approximate: a ring with fewer than three points encloses
no area, so dropping it cannot change a union; and doing it before the centroid
step removes both hazards at once (`points.len()` as a divisor, and
`order.len()` becoming `0` when `min_facets` is `0`). Keeping the degenerate ring
in the final merge instead would put an empty path in front of Clipper2 for no
gain. `tris.len() < min_facets` keeps using `tris.len()` and stays the exact
one-shot path `PARALLEL_UNION_MIN_FACETS` was measured against.

**D4 — the `total_cmp` sorts are packet 06's, not this packet's.** Both sorts
are `slice::sort_by`, whose documented contract requires a total order; `Equal`
for NaN is not one, and the resulting order would depend on the sort's internal
comparison sequence. Packet 06 commit `c43e8809` already replaced both
`partial_cmp(...).unwrap()` sorts with `f64::total_cmp` over `Vec<f64>` — a
total order by construction, and the tree's existing choice in
`crates/slicer-core/src/aabb_tree.rs` and
`crates/slicer-config/src/{ingestion,resolution}.rs` — together with the `f64`
plane arithmetic that makes `f64` the correct comparison type. This packet
credits that work, does not revert its `f64` precision, and does not substitute
`f32::total_cmp`; its own contribution at this defect is the boundary
validation in D5 plus the AC-7 regression pin.

**D5 — the remaining `X-BUG-02`/`MX-016` half is fixed at the boundary.** The
comparator layer was closed by packet 06 `c43e8809` (D4); what remains is the
module silently planning a non-finite-height object. The boundary check mirrors
the existing `layer_zs` loop (same `!is_finite()` predicate, one new fatal code)
and runs before the `<= 0.0` checks, so NaN reports as non-finite rather than as
the "must be positive" message it currently slips past. The new code is
`ERR_NON_FINITE_HEIGHT: u32 = 7`, the next free value in that module's
`const ERR_*` block; the message names the offending field so a caller can tell
`layer_height` from `first_layer_height`.

**D6 — `BUG-20` reuses `TypeMismatch`.** `ConfigIngestionError` has exactly two
variants and is a `pub` enum on the ingestion boundary; adding a
`NumericOutOfRange` variant would be a public-enum breaking change for a defect
that is already a type-level refusal ("this authored value cannot be represented
by the declared int type"). The sibling tests
`strict_ingestion_rejects_non_integral_float_for_declared_int` and
`strict_ingestion_accepts_integral_float_for_declared_int` already assert on
`TypeMismatch { expected: "int", .. }`, so the new rejection joins that family.
The range test is `value >= -(2^63) && value < 2^63` written with the exact f64
bounds — not `i64::MIN as f64 <= value <= i64::MAX as f64`, because
`i64::MAX as f64` rounds *up* to `2^63` and would accept the one value that
still saturates.

**D7 — the guest rebuild covers the affected closure, and the plan's note
undercounts it.** `crates/slicer-core/**` sits inside the fingerprint closure of
the guests that reach it through `slicer-sdk`
(`xtask/src/build_guests.rs::guest_closure_input_paths` walks path dependencies'
`src/**` and `Cargo.toml`), so the `slicer-core` half of this packet stales that
affected closure — previously measured at 58 of about 69 guests — not literally
every guest, and not only the planners the plan's per-packet note names. The
module edits additionally touch `layer-planner-default`,
`traditional-support-planner`, `tree-support-planner`, and — easy to miss
because the file is dormant — `seam-planner-default` (`MX-010`), which plan
note #8 now names. The full `cargo xtask build-guests` rebuild followed by
`--check` (exit 0) runs regardless of which subset the fingerprint marks stale.

<!-- snippet: wasm-staleness -->
- Feeds guest WASM: run `cargo xtask build-guests --check` after edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness).

**D8 — `MX-010` returns `Option<f32>` rather than clamping to a finite sentinel.**
No finite sentinel is arithmetically safe here: the consumer adds
`OVERHANG_FLOW_FRACTION * flow_width` and compares the result against
`OVERHANG_ANGLE_TAN * height`, so any large finite sentinel is a scoring
distortion and a small one is indistinguishable from a real distance. `None`
lets each call site state what "no previous outline" means. The predecessor case
reuses the layer-0 arm's `(0.0, 0.0)` — there is no measurable overhang against
an outline that does not exist — and the current-layer case uses `unwrap_or(0.0)`,
which keeps `embedded_distance` finite for a caller that ever queries a point
outside its contour table. Two call sites, both in
`build_seam_candidates_with_sample_count`, so the signature change does not leave
the crate.

**D9 — allocator guards are two named types, not inline flag juggling.**
`AccountingGuard` and `CtxStackGuard` in
`crates/slicer-runtime/src/report/allocator.rs`, each constructed at the top of
`account` and restoring on `Drop`. Naming them is what lets the tests prove the
unwind behaviour directly instead of provoking an overflow inside the allocator
(README gotcha 2: the guard must be provably *called* by `account`, and the tests
must exercise the guard rather than a copy of its logic). `CTX_STACK`'s guard
owns the detached `Option<Vec<u32>>` so the restore is a value move with no
allocation, preserving `account`'s re-entrancy precondition.

**D10 — no `test-properties.toml` registration.** Plan §4.1's map has no row for
packet #8: every defect here is a deterministic total-function guard whose
witness is a single hand-built input, not a randomized domain. Registering a
property would add a charter and a Windows profile measurement for coverage a
failing-first unit test already gives.

**Locked assumptions.**

- `Point2` is `{ x: i64, y: i64 }` (`crates/slicer-ir/src/slice_ir.rs`) and 1 unit
  is 100 nm, so squared units are `1e-8 mm^2` (`docs/08_coordinate_system.md`).
- `slicer-core`'s `algos::mesh_analysis` and `algos::paint_segmentation` are
  `#[cfg(feature = "host-algos")]`, so every `slicer-core` command below carries
  `--features host-algos` even where the filtered test lives outside a gated
  module (AGENTS.md §Feature-gated test files report green when they don't
  compile).
- `crates/slicer-core/src/beading/**` is *not* feature-gated, so the
  `beading_limited` target runs under default features.
- `seam-planner-default`'s `visibility` module is dormant by design, and its
  `#[allow(dead_code)]` is deliberate. This packet does not reconnect it and does
  not remove the allow.
- `OrcaSlicerDocumented/` is not present in this checkout, so every canonical
  claim below is taken from the in-tree port records named in the OrcaSlicer
  references section rather than from a fresh read of the C++ source.

## OrcaSlicer references

`OrcaSlicerDocumented/` is absent from this checkout, so no canonical source was
read for this packet. The two canonical facts it depends on are recorded in-tree
and are cited by function name only:

- `LimitedBeadingStrategy.cpp` `compute`: the under-cap sentinel insert this port
  mirrors, and the `max_bead_count / 2 - 1` index inside it that canonical also
  underflows for a zero cap. Borrowed: the branch's formula, unchanged
  (ADR-0036). Deliberately not borrowed: the underflow itself — the guard is a
  PnP hardening the canonical port audit did not enumerate, recorded here so a
  later faithful-port review does not read it as an invented formula.
- `SupportGridPattern` `extract_support` / `contours_simplified`: canonical
  asserts the in-cell bound `abs(2 * offset) < pixel_size - 10` at the top of the
  function. Borrowed: the bound itself, already ported as
  `in_cell_offset_is_valid` / `IN_CELL_BOUND_EPSILON`
  (`modules/core-modules/traditional-support-planner/src/agg_raster.rs`).
  Deliberately not borrowed: asserting on a public caller — this port reports the
  violation as a typed error instead.
- No `DEV` row is required or created: all thirteen census rows carry
  `gcode_parity_risk: false`, and no reachable output value changes.

## Acceptance criteria

- **AC-1** `slicer_core::polygon_ops::signed_area_points` accumulates the
  shoelace cross products in `i128` and returns the exact hand-derivable value for
  a CCW square whose corners sit at `(±2^30, ±2^30)` units — the smallest
  power-of-two half-extent at which the four-term sum leaves `i64` — namely
  `4611686018427387904.0` (that is `2^62`, the square's area `(2^31)^2`), and the
  negative of that value for the same ring in CW order. A new in-crate test
  `polygon_ops::tests::signed_area_points_accumulates_in_i128` asserts both.
  `cargo test -p slicer-core --features host-algos --lib -- polygon_ops::tests::signed_area_points 2>&1 | tee target/test-output.log`
- **AC-N1** `signed_area_points` is total at that magnitude. The same input
  overflows the `i64` accumulator by exactly one: each of the four shoelace terms
  is `2^61`, which fits, and their sum is `2^63`, which is `i64::MAX + 1`. So the
  criterion pins the accumulator width specifically — a `i64` accumulator panics
  there in a debug build while `i128` returns the AC-1 value. The untouched
  degenerate contract still holds in the same run: `[]`, a 1-point ring and a
  2-point ring each return `0.0`. Asserted in
  `signed_area_points_rejects_degenerate_rings_with_zero`.
  `cargo test -p slicer-core --features host-algos --lib -- polygon_ops::tests::signed_area_points 2>&1 | tee target/test-output.log`
- **AC-2** `LimitedBeadingStrategy::compute` with `max_bead_count == 0` and
  `bead_count == 0` returns a `Beading` whose `bead_widths` and
  `toolpath_locations` are empty, whose `left_over == thickness`, and which
  contains no sentinel — instead of underflowing `inner_idx`. New test
  `limited_zero_cap_inserts_no_sentinel` in
  `crates/slicer-core/tests/beading/limited.rs`.
  `cargo test -p slicer-core --test beading_limited -- limited_zero_cap_inserts_no_sentinel 2>&1 | tee target/test-output.log`
- **AC-N2** The same zero cap stays total on the over-cap path:
  `compute(thickness, 1)` returns `bead_widths == [0.0, 0.0]` and
  `left_over == thickness`, and `compute_and_strip(thickness, 1)` returns an empty
  beading. Asserts that the guard narrows only the under-cap branch. New test
  `limited_zero_cap_over_cap_path_still_inserts_sentinels`.
  `cargo test -p slicer-core --test beading_limited -- limited_zero_cap_over_cap_path_still_inserts_sentinels 2>&1 | tee target/test-output.log`
- **AC-3** `union_footprint_partitioned` is total on the inputs that currently
  divide by zero or ask `slice::chunks` for zero-width chunks: with `min_facets`
  `0`, an empty slice returns an empty `Vec`, and a slice containing one
  zero-point-contour `ExPolygon` returns exactly the same result as the same slice
  with that polygon removed. New in-crate tests in
  `crates/slicer-core/src/algos/mesh_analysis.rs::tests`.
  `cargo test -p slicer-core --features host-algos --lib -- algos::mesh_analysis::tests::union_footprint 2>&1 | tee target/test-output.log`
- **AC-4** `post_process_painted_lines` drops `PaintedLine` records whose
  `(contour_idx, line_idx)` is outside the contour's edge table *before* sorting,
  and its result for `[out_of_range_a, out_of_range_b, in_range_a, in_range_b]` is
  identical to the result for `[in_range_a, in_range_b]` — proving the records are
  excluded before the comparator runs rather than merely skipped afterwards. New
  in-crate test `post_process_painted_lines_drops_out_of_range_records_before_sorting`
  in `crates/slicer-core/src/algos/paint_segmentation/colorize.rs::tests`, built from
  a one-contour/one-edge `Contour` and **two** out-of-range `PaintedLine` records
  sharing `(contour_idx: 0, line_idx: 5)` (two records with equal keys are required
  so `Ordering::then_with` enters the edge-indexing closure and panics pre-fix).
  `cargo test -p slicer-core --features host-algos --lib -- paint_segmentation::colorize 2>&1 | tee target/test-output.log`
- **AC-5** `ConfigIngestor::ingest_flat` rejects an integral `ConfigValue::Float`
  outside the exactly representable `i64` range instead of saturating:
  `Float(1e30)` for an `int`-declared key returns
  `ConfigIngestionError::TypeMismatch { expected: "int", .. }` naming that key.
  New test `strict_ingestion_rejects_out_of_range_integral_float_for_declared_int`
  in `crates/slicer-config/tests/typed_scope_ingestion_tdd.rs`.
  `cargo test -p slicer-config --test typed_scope_ingestion_tdd -- strict_ingestion_rejects_out_of_range_integral_float_for_declared_int 2>&1 | tee target/test-output.log`
- **AC-N5** The range boundary is exact in both directions on the same fixture:
  `Float(-9223372036854775808.0)` (exactly `-2^63`, the value at `i64::MIN`) is
  accepted as `Int(i64::MIN)`, while `Float(9223372036854775808.0)` (exactly
  `2^63`, one representable step above `i64::MAX`) is rejected as in AC-5.
  `Float(100.0)` keeps its existing acceptance. New test
  `strict_ingestion_int_float_range_boundary_is_exact`.
  `cargo test -p slicer-config --test typed_scope_ingestion_tdd -- strict_ingestion_int_float_range_boundary_is_exact 2>&1 | tee target/test-output.log`
- **AC-6** `DefaultLayerPlanner::run_layer_planning` rejects a non-finite
  `layer_height`, `first_layer_height`, or `object_height` with a fatal
  `ModuleError` whose `code` is `ERR_NON_FINITE_HEIGHT` (`7`) and whose message
  names the offending field, instead of planning it. New test
  `test_non_finite_layer_height_rejected` in
  `modules/core-modules/layer-planner-default/tests/layer_planning_tdd.rs`.
  `cargo test -p layer-planner-default --test layer_planning_tdd -- test_non_finite_layer_height_rejected 2>&1 | tee target/test-output.log`
- **AC-N6** All three fields are validated, not just `layer_height`:
  `first_layer_height = f64::INFINITY` and `object_height = f64::NAN` each return
  the same fatal code with `first_layer_height` / `object_height` in the message,
  and a wholly finite object in the same batch still produces its layers.
  `cargo test -p layer-planner-default --test layer_planning_tdd -- test_non_finite_ 2>&1 | tee target/test-output.log`
- **AC-7** (TEST_OR_DOC regression pin; the production change already landed in
  packet 06 `c43e8809`) `merge_raft_sequences` compares Z planes with
  `f64::total_cmp`, so a plan carrying `raft_layers > 0` and a NaN `layer_height`
  returns a layer vector instead of panicking, and that vector is sorted under
  `f64::total_cmp` (NaN last). This criterion pins the packet-06 behaviour; it
  is not a red-first production-change test, and the sort substitution it once
  prescribed is obsolete — re-implementing it as `f32::total_cmp` would revert
  packet 06's `f64` precision work. New in-crate test
  `merge_raft_sequences_totally_orders_nan_planes` in
  `modules/core-modules/layer-planner-default/src/lib.rs`, constructing the
  private `ObjectPlan` directly so the pin exercises the sort itself rather
  than the AC-6 boundary that now rejects NaN heights upstream.
  `cargo test -p layer-planner-default --lib -- merge_raft_sequences_totally_orders_nan_planes 2>&1 | tee target/test-output.log`
- **AC-8** `SupportPlanner::plan_candidate` declines a candidate instead of
  underflowing when `layer_plan.layers` is empty: it returns `Ok(())`, pushes
  exactly one `SupportPlanEntry`, and that entry's `decline_reason` is
  `Some(SupportPlanDeclineReason::NoRoute)` with empty `body_ids` and empty
  `roles`. New in-crate test
  `plan_candidate_declines_on_empty_layer_plan` in
  `modules/core-modules/traditional-support-planner/src/lib.rs`.
  `cargo test -p traditional-support-planner --lib -- plan_candidate_declines_on_empty_layer_plan 2>&1 | tee target/test-output.log`
- **AC-N8** The decline does not fabricate geometry, scoped so it cannot
  contradict AC-8. `SupportPlanEntry::anchor_layer_index` is `u32`
  (`crates/slicer-ir/src/slice_ir.rs`), so on an empty plan *every* possible
  value is at or past the `layer_plan.layers.len() == 0` bound and the
  unqualified form of this criterion is unsatisfiable. The criterion is therefore
  confined to entries that claim geometry: every `SupportPlanEntry` with
  `decline_reason.is_none()` carries an `anchor_layer_index` strictly below the
  plan length (compare after a `usize` conversion; the field is `u32` and the
  length is not), and when `layers.is_empty()` that filtered set is empty because
  the only entry emitted is the single declined one AC-8 asserts. Stated plainly:
  on an empty plan the bound clause holds with zero non-declined entries, which is
  the invariant itself — nothing claims a layer index in a plan that has none — so
  the clause is a guard against a future second emission path rather than a
  witness, and the discriminating half of the test is the declined entry's shape,
  which a fabricated-geometry regression fails. Independently of the decline, no
  entry carries supported geometry: `body_ids` and `roles` are empty and
  `skeleton` is `None` — those are the entry's only geometry-bearing fields,
  since `SupportGeometryOutput` holds nothing but `entries`, `raft_plan` and
  `diagnostics`. Asserted in the AC-8 test.
  `cargo test -p traditional-support-planner --lib -- plan_candidate_declines_on_empty_layer_plan 2>&1 | tee target/test-output.log`
- **AC-9** `agg_raster::contours_simplified`, `SupportGrid::extract_islands`, and
  `SupportGrid::extract_support` each return `Result<Vec<ExPolygon>, InCellOffsetError>`,
  and an `offset_in_grid` that violates `in_cell_offset_is_valid` returns
  `Err(InCellOffsetError { offset_in_grid, pixel_size, max_offset })` whose
  `max_offset == max_in_cell_offset(pixel_size)` — instead of asserting. New
  test `extract_islands_reports_out_of_cell_offset` in
  `modules/core-modules/traditional-support-planner/tests/agg_rasterizer_tdd.rs`.
  `cargo test -p traditional-support-planner --test agg_rasterizer_tdd -- extract_islands_reports_out_of_cell_offset 2>&1 | tee target/test-output.log`
- **AC-N9** The existing in-crate pin that asserts a panic is rewritten to assert
  the error, and the legal side of the boundary still succeeds:
  `extract_islands(max_in_cell_offset(10), false)` and
  `extract_islands(-max_in_cell_offset(10), false)` each return `Ok` with two
  islands, while `±(max + 1)` each return `Err` carrying
  `max_offset == max_in_cell_offset(10)`. The boundary pair is asserted in the
  block that today wraps those calls in `catch_unwind` inside
  `traditional_planner_controls`
  (`modules/core-modules/traditional-support-planner/src/property_tests.rs`),
  which is `#[cfg(feature = "property_testing")] mod property_tests;` in the lib
  target — so the run needs both that feature and that test's own name, not a
  substring of the file or module name; nothing in either target is named
  `agg_raster`. Once the calls return `Result`, the block asserts the `Err`
  directly and drops its `catch_unwind` wrapper; the module's
  `catch_unwind`/`AssertUnwindSafe` import and its `panic_message` helper stay,
  both still used by the mask/grid-length-mismatch pin higher in the same test.
  The test-target side of the same boundary is AC-9's
  `extract_islands_reports_out_of_cell_offset`. Two commands, because `--lib`
  and the integration target do not run each other:
  `cargo test -p traditional-support-planner --features property_testing --lib -- traditional_planner_controls 2>&1 | tee target/test-output.log`
  and
  `cargo test -p traditional-support-planner --test agg_rasterizer_tdd -- extract_islands_reports_out_of_cell_offset 2>&1 | tee target/test-output.log`
- **AC-10** `contours::signed_distance_to_contours` returns `Option<f32>`:
  `None` for an empty `contours` slice and for a slice whose contours all have no
  edges, `Some(d)` otherwise with the same magnitude and sign the function
  returns today. Asserted by the existing `contours_signed_distance_sign_convention`
  test's three call sites updated to `Some(...)` plus a new
  `signed_distance_to_contours_returns_none_without_contours`.
  `cargo test -p seam-planner-default --lib -- signed_distance 2>&1 | tee target/test-output.log`
- **AC-N10** No `INFINITY` reaches a `SeamCandidate`: driving
  `build_seam_candidates_with_sample_count` over a two-layer stack whose layer 0
  has zero contours and whose layer 1 has one square yields candidates where
  `overhang`, `unsupported_dist` and `embedded_distance` are all finite, with
  `overhang == 0.0` and `unsupported_dist == 0.0`. New test
  `missing_predecessor_contours_yield_finite_candidate_distances` in
  `modules/core-modules/seam-planner-default/src/visibility.rs::tests`.
  `cargo test -p seam-planner-default --lib -- missing_predecessor_contours_yield_finite_candidate_distances 2>&1 | tee target/test-output.log`
- **AC-11** `plan_organic_tree` returns a fatal `ModuleError` on an empty
  `LayerPlanView` instead of underflowing `layer_count - 1` or indexing
  `layer_heights_mm[0]`: the guard is the function's first statement, and the
  error carries the module's existing `empty layer-plan-view` message. New
  in-crate test `plan_organic_tree_refuses_empty_layer_plan` in
  `modules/core-modules/tree-support-planner/src/lib.rs::tests`, calling
  `crate::organic::plan_organic_tree` directly with an empty plan, empty object
  and analysis views, and a `SupportPlanner::from_config` built from a
  `ConfigView` holding both required keys (`nozzle_diameter` and
  `independent_support_layer_height`, at manifest defaults, matching
  `support_line_width_explicit_and_auto_forms`).
  `cargo test -p tree-support-planner --lib -- plan_organic_tree_refuses_empty_layer_plan 2>&1 | tee target/test-output.log`
- **AC-12** `account` clears `IN_ACCOUNTING` on unwinding: after a panic raised
  while `AccountingGuard` is alive, caught by `catch_unwind` in the same thread,
  `IN_ACCOUNTING` reads `false` and a following `account(1)` still attributes to
  the open scope. New in-crate test
  `accounting_guard_clears_reentrancy_flag_on_unwind` in
  `crates/slicer-runtime/src/report/allocator.rs::tests`.
  `cargo test -p slicer-runtime --lib -- report::allocator 2>&1 | tee target/test-output.log`
- **AC-13** `account` restores the thread's scope stack on unwinding: after a
  panic raised while `CtxStackGuard` holds a detached stack, caught by
  `catch_unwind` in the same thread, `CTX_STACK` still holds the pushed key and
  `pop_scope(key)` returns the deltas recorded before the panic. New in-crate test
  `accounting_ctx_guard_restores_scope_stack_on_unwind`.
  `cargo test -p slicer-runtime --lib -- report::allocator 2>&1 | tee target/test-output.log`

## Verification

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask build-guests` then `cargo xtask build-guests --check` (expect exit 0;
  the `slicer-core` half of this packet stales the affected guest closure, so a
  bare `--check` can report exit 1 on a clean tree until the rebuild)
- `cargo test -p slicer-core --features host-algos --lib 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-core --features host-algos --test beading_limited 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-config --test typed_scope_ingestion_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p layer-planner-default 2>&1 | tee target/test-output.log`
- `cargo test -p traditional-support-planner --features property_testing 2>&1 | tee target/test-output.log`
- `cargo test -p traditional-support-planner --test agg_rasterizer_tdd --test traditional_family_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p seam-planner-default 2>&1 | tee target/test-output.log`
- `cargo test -p tree-support-planner --lib 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --lib 2>&1 | tee target/test-output.log`
- `cargo xtask check-literals` and `cargo xtask check-test-quality` (new in-crate
  test modules plus the rewritten `catch_unwind` pin)

## Docs impact

- `docs/16_slicer_report.md` § Architecture: extend the `allocator.rs` bullet to
  record that `IN_ACCOUNTING` and `CTX_STACK` are restored by drop guards, so a
  panic inside one bracket cannot permanently disable accounting on that thread.
  `rg -q 'AccountingGuard' docs/16_slicer_report.md`
- `docs/testing/properties.md` § `M-SUPPORT-GRID`: its `### Domain` paragraph
  lists "an invalid offset with its own assertion guard" among the checked cases,
  and `MX-020` turns that guard into a returned `Err(InCellOffsetError)`. Rewrite
  that clause to say the invalid offset is reported, record in `### Owner` — whose
  symbol list already names `extract_islands`, `extract_support` and
  `contours_simplified` — that those three now return
  `Result<_, InCellOffsetError>`, and append a packet-qualified AC-9/AC-N9 line
  for `rust-audit-remediation_08_numeric-and-allocator-hardening` to the
  `### Acceptance` mapping. Qualify it, because the `AC-1`/`AC-8`/`AC-N1` already
  on that line belong to the packet that authored the property and this packet's
  own AC-8 is about the support-plan decline, not the grid. The case stays in the
  domain and stays asserted — the legal in-cell boundary is still `Ok` with two
  islands — so only the expected outcome changes. The generator is untouched
  (every generated `Islands` case is already clamped inside the bound by
  `validate_islands`), so `generator_version` stays `1` and
  `test-properties.toml` is not edited (D10).
  `rg -q 'InCellOffsetError' docs/testing/properties.md`

Those two are the whole doc surface: no IR field, WIT record, schema version,
manifest key, config key, scheduler rule, claim, host service, or SDK trait
changes in this packet. The new `ERR_NON_FINITE_HEIGHT` code is module-local —
`docs/05_module_sdk.md` documents the `ModuleError::fatal(code, message)` shape,
not a per-module code registry — and `InCellOffsetError` is a new type inside an
existing module crate, not a cross-crate contract.

## Open questions

- `[FWD]` **`BUG-20` merge order against orca-gap issue 238.** Re-verified at
  implementation preflight: issue 238 is still open and unassigned, and it edits
  `coerce_value`'s `"float"`/`float_or_percent` arms and their registration,
  while this packet edits only the `"int"` arm — no shared symbols. This packet
  lands the int-arm change alone; if 238 lands first, rebase the int-arm change
  on it (merge-order coordination only, D6).
- `[FWD]` **`seam-planner-default` guest rebuild.** Resolved during
  implementation: plan per-packet note #8 now names `seam-planner-default`
  alongside `layer-planner-default`, `traditional-support-planner` and
  `tree-support-planner`, and D7 records that the rebuild covers the affected
  closure rather than every guest. The full `cargo xtask build-guests` +
  `--check` runs regardless.
- `[FWD]` **Odd `max_bead_count` above 1.** The guard narrows only the
  `max_bead_count < 2` case; odd caps `>= 3` keep reaching the odd centre-bead
  branch exactly as they do today. That branch is faithful to
  `LimitedBeadingStrategy.cpp` and ADR-0036 governs it, so a geometry change
  there is a new ADR amendment, not this packet. No action expected unless a
  reviewer reads AC-2 as widening the guard.
