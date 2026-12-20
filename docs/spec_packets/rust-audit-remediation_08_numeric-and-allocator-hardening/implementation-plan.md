# Implementation Plan: numeric-and-allocator-hardening

Every step is failing-first: write the named test, watch it fail for the stated
reason (panic, underflow, saturation, or `INFINITY`), then make it pass. Steps 1-4
are inside `slicer-core` and share its `--features host-algos` build, so run
step 11's guest rebuild once at the end rather than per step — but do not
interpret a guest or module-dispatch failure before step 11 reports exit 0.

Steps 5, 6, 7, 8, 9 and 10 each change a single crate's own sources and leave the
tree compiling on their own. Steps 8 and 9 rewrite existing test call sites in the
same step as the signature change, because a signature change landed alone leaves
each of those non-compiling. In step 8 that is `tests/agg_rasterizer_tdd.rs`, the
in-crate `property_tests` module and the two `RasterizerMode::Agg` call sites in
`src/lib.rs` — `traditional_family_tdd` is not a call-site file, it never names
`extract_islands`, `extract_support` or `contours_simplified`. In step 9 it is the
`seam-planner-default` `contours` and `visibility` test modules.

## Step 1: Widen `signed_area_points` to `i128`

- Objective: `BUG-21`. A ring accumulator narrower than the local deltas its
  siblings already compute in `i128` overflows on plate-scale coordinates.
- Surface:
  - `crates/slicer-core/src/polygon_ops.rs` `signed_area_points`: accumulate
    `i128::from(pts[i].x) * i128::from(pts[j].y) - i128::from(pts[j].x) * i128::from(pts[i].y)`
    in `i128`, then convert once (`area as f64 * 0.5`). Keep the `< 3` points arm
    returning `0.0`. Keep the `f64` return type (D1) and the doc comment's
    CCW-positive contract.
  - `crates/slicer-core/src/polygon_ops.rs` `signed_area_points`'s doc comment:
    record why the width is `i128` and name the `2^30`-unit half-extent witness
    (about 107 m, so the doc says the trigger is synthetic rather than implying a
    print-reachable defect).
  - `crates/slicer-core/src/polygon_ops.rs` `mod tests`: add
    `signed_area_points_accumulates_in_i128` (AC-1) and
    `signed_area_points_rejects_degenerate_rings_with_zero` (AC-N1).
- Fallout: none. No test asserts the `i64` accumulator's wrap or saturation
  behaviour; `oriented_ring` and `remove_small_and_small_holes` consume only the
  sign and the magnitude.
- Verify: `cargo test -p slicer-core --features host-algos --lib -- polygon_ops::tests::signed_area_points 2>&1 | tee target/test-output.log`
- Done when: both tests pass, and the same tests fail with the accumulator reverted
  to `i64` (debug overflow panic).

## Step 2: Guard the zero bead cap

- Objective: `BUG-19`. `inner_idx = self.max_bead_count / 2 - 1` underflows for
  `max_bead_count == 0`, which the factory does not exclude.
- Surface:
  - `crates/slicer-core/src/beading/limited.rs` `LimitedBeadingStrategy::compute`:
    add `actual_count >= 2` to the under-cap sentinel branch's entry condition.
    Leave the branch body, the over-cap branch, and `optimal_bead_count`
    byte-identical (D2).
  - `crates/slicer-core/src/beading/limited.rs` over-cap branch comment: fix the
    stale claim that the factory rounds an odd cap up to even — the live
    `BeadingStrategyFactory::create_stack` passes `params.max_bead_count`
    verbatim and does not round. Odd-cap geometry stays exactly as it is under
    ADR-0036; only the comment is corrected, no formula or branch change.
  - `crates/slicer-core/src/beading/limited.rs` module doc comment: note that the
    canonical `max_bead_count / 2 - 1` underflows for a zero cap and that this
    port's guard is a hardening, not a formula change.
  - `crates/slicer-core/tests/beading/limited.rs`: add
    `limited_zero_cap_inserts_no_sentinel` (AC-2) and
    `limited_zero_cap_over_cap_path_still_inserts_sentinels` (AC-N2), built via a
    `max_bead_count`-parameterised variant of the existing `build_strategy`
    helper (`build_strategy` itself reads the cap from the golden fixture, so
    neither zero-cap test can reuse it unchanged).
- Fallout: none. `beading/factory.rs` and `tests/beading/factory.rs` keep passing
  because every factory-built cap is `>= 1`.
- Verify: `cargo test -p slicer-core --test beading_limited 2>&1 | tee target/test-output.log`
- Done when: both new tests pass and `cargo test -p slicer-core --test beading_limited 2>&1 | tee target/test-output.log`
  is green with the pre-existing golden fixtures unchanged.

## Step 3: Make the partitioned footprint union total

- Objective: `BUG-17`. `sx / n` divides by zero for a zero-point contour and
  `order.len().div_ceil(PARALLEL_UNION_CHUNKS)` yields a zero chunk width when the
  candidate set is empty.
- Surface:
  - `crates/slicer-core/src/algos/mesh_analysis.rs`
    `union_footprint_partitioned`: keep `if tris.len() < min_facets { return union_ex(tris); }`
    as-is, then filter the candidate list to `ExPolygon`s whose
    `contour.points.len() >= 3` and return `union_ex(tris)` when that list is empty.
    Build the Morton key list from the filtered indices and keep the existing
    `order.sort_unstable()` + `chunks` shape, which is then provably non-zero (D3).
  - `crates/slicer-core/src/algos/mesh_analysis.rs` `mod tests`: add
    `union_footprint_partitioned_is_total_on_empty_and_degenerate_inputs` (AC-3)
    and extend the existing partition test to cover a degenerate ring mixed with
    real ones.
- Fallout: `compute_xy_footprint`'s doc comment describes the threshold's measured
  cost; do not touch it. No fixture asserts a degenerate polygon surviving the
  partition.
- Verify: `cargo test -p slicer-core --features host-algos --lib -- algos::mesh_analysis 2>&1 | tee target/test-output.log`
- Done when: the new tests pass and the existing
  `partitioned union must cover the same region as the one-shot union` assertion
  still holds.

## Step 4: Filter out-of-range painted records before sorting

- Objective: `BUG-18`. The sort comparator indexes the contour edge table before
  the grouping loop's range check can reject the record.
- Surface:
  - `crates/slicer-core/src/algos/paint_segmentation/colorize.rs`
    `post_process_painted_lines`: after the existing empty-input early return,
    `retain` only records with `contour_idx < contours.len()` and
    `line_idx < contours[contour_idx].edges.len()`, then sort. The grouping loop's
    own range check stays (it is now provably always true, and removing it would
    make a future caller's mistake a panic again).
  - `crates/slicer-core/src/algos/paint_segmentation/colorize.rs` `mod tests`: add
    `post_process_painted_lines_drops_out_of_range_records_before_sorting` (AC-4,
    with two out-of-range records sharing `(0, 5)` so `then_with` indexes `edges[5]`
    and panics pre-fix).
- Fallout: none. Every in-range record keeps its input-relative order, so the two
  call sites in `paint_segmentation/mod.rs` (`run_paint_segmentation` and the
  region-split path) see identical output.
- Verify: `cargo test -p slicer-core --features host-algos --lib -- paint_segmentation 2>&1 | tee target/test-output.log`
- Done when: the new test passes and the four pre-existing
  `post_process_painted_lines` tests are unchanged and green.

## Step 5: Refuse an out-of-range integral float for an int key

- Objective: `BUG-20`. `*value as i64` saturates, so an authored `1e30` reaches
  `require_int` readers as `i64::MAX`.
- Surface:
  - `crates/slicer-config/src/ingestion.rs` `coerce_value`: extend the `"int"`
    arm's float guard to `value.is_finite() && value.fract() == 0.0 && value >= -(2f64.powi(63)) && value < 2f64.powi(63)`,
    so an out-of-range value falls through to the arm's existing `Err(mismatch())`
    (D6). Extend the guard's comment to name the saturation it prevents.
  - `crates/slicer-config/tests/typed_scope_ingestion_tdd.rs`: add
    `strict_ingestion_rejects_out_of_range_integral_float_for_declared_int`
    (AC-5) and `strict_ingestion_int_float_range_boundary_is_exact` (AC-N5),
    reusing `declared_keys_with_type(&registry, "int")`.
- Fallout: `strict_ingestion_accepts_integral_float_for_declared_int` (100.0) and
  `strict_ingestion_rejects_non_integral_float_for_declared_int` (1.5) must stay
  green — both sit inside the new range and are the witnesses that the guard
  narrowed nothing else.
- Verify: `cargo test -p slicer-config --test typed_scope_ingestion_tdd 2>&1 | tee target/test-output.log`
- Done when: all four int-float tests pass and no other `slicer-config` test
  changed expectation.

## Step 6: Reject non-finite heights at the module boundary

- Objective: `X-BUG-02` and `MX-016`, remaining half. The module entry validates
  `layer_zs` for finiteness but lets NaN and `+inf` scalar heights through
  `<= 0.0`. The sort-comparator half was closed by packet 06 commit `c43e8809`
  (both Z-plane sorts already use `f64::total_cmp` over `Vec<f64>`); this step
  does not touch the sorts and must not substitute `f32::total_cmp`.
- Surface:
  - `modules/core-modules/layer-planner-default/src/lib.rs`: add
    `const ERR_NON_FINITE_HEIGHT: u32 = 7;` beside `ERR_INVALID_LAYER_ZS`, and in
    `DefaultLayerPlanner::run_layer_planning` reject a non-finite
    `object_height`, `layer_height` or `first_layer_height` with
    `ModuleError::fatal(ERR_NON_FINITE_HEIGHT, ...)` naming the field, placed
    before the existing `<= 0.0` checks (D5).
  - `modules/core-modules/layer-planner-default/src/lib.rs`: add a bare
    `#[cfg(test)] mod numeric_guard_tests` (no feature gate — `property_testing`
    stays opt-in) holding `merge_raft_sequences_totally_orders_nan_planes`
    (AC-7, a TEST_OR_DOC regression pin crediting packet 06 `c43e8809`): it
    constructs the private `ObjectPlan` directly — bypassing the new boundary
    validation — and proves the existing `f64::total_cmp` sort tolerates NaN
    without panic, NaN last. It is not a red-first production-change test.
  - `modules/core-modules/layer-planner-default/tests/layer_planning_tdd.rs`: add
    `test_non_finite_layer_height_rejected` (AC-6) and the `first_layer_height` /
    `object_height` / finite-sibling cases (AC-N6).
- Fallout: no `ConfigView` or manifest change, so `check-literals` and
  `gen-config-docs --check` see nothing new. The new code is module-local, so no
  WIT or IR impact.
- Verify: `cargo test -p layer-planner-default 2>&1 | tee target/test-output.log`
- Done when: the whole module crate is green, including the `property_testing`
  suite under `cargo test -p layer-planner-default --features property_testing 2>&1 | tee target/test-output.log`.

## Step 7: Decline a candidate on an empty layer plan

- Objective: `M-02`. `plan_candidate` computes `num_layers - 1` with no guard of
  its own.
- Surface:
  - `modules/core-modules/traditional-support-planner/src/lib.rs`
    `SupportPlanner::plan_candidate`: replace the local
    `let num_layers = layer_plan.layers.len() as u32;` with a
    `let Some(last_layer) = layer_plan.layers.len().checked_sub(1) else { return push_declined(output, obj, candidate, demand_id, SupportPlanDeclineReason::NoRoute); };`
    and use `last_layer` as `u32` in the `min` clamp. `plan_for_object`'s existing
    `num_layers == 0` early return stays untouched — this is the second line of
    defence, not a replacement.
  - `modules/core-modules/traditional-support-planner/src/lib.rs`: add a bare
    `#[cfg(test)] mod numeric_guard_tests` (separate from the feature-gated
    `property_tests`) holding `plan_candidate_declines_on_empty_layer_plan`
    (AC-8, AC-N8). `SupportPlanEntry::anchor_layer_index` is `u32`, so AC-N8's
    assertion has to be scoped to entries with `decline_reason.is_none()` — on an
    empty plan every `u32` is at or past the `len() == 0` bound, and the single
    entry the guard emits is the declined one, so the filtered set is what the
    test asserts empty. Compare `anchor_layer_index as usize` against
    `layer_plan.layers.len()`; comparing the two types directly does not compile.
    Say in the test comment that the bound clause holds vacuously there and is a
    guard against a second emission path, so a reader does not mistake it for the
    witness. The discriminating assertions are the declined entry's own shape:
    empty `body_ids`, empty `roles` and a `None` `skeleton`.
- Fallout: none. The decline path already exists for `blocked` and
  `candidate_geometry.is_empty()`.
- Verify: `cargo test -p traditional-support-planner --lib -- plan_candidate_declines_on_empty_layer_plan 2>&1 | tee target/test-output.log`
- Done when: the new test passes and `cargo test -p traditional-support-planner --test traditional_family_tdd 2>&1 | tee target/test-output.log`
  is unchanged and green.

## Step 8: Report an out-of-cell grid offset instead of asserting

- Objective: `MX-020`. Three `pub` items assert on a caller-supplied argument.
- Surface:
  - `modules/core-modules/traditional-support-planner/src/agg_raster.rs`: add
    `pub struct InCellOffsetError { pub offset_in_grid: i64, pub pixel_size: i64, pub max_offset: i64 }`
    with `Display` + `std::error::Error`, and delete the `assert!` from
    `contours_simplified`.
  - New contract: `pub fn contours_simplified(grid_size: (usize, usize), pixel_size: i64, left_bottom: Point2, grid: &[u8], offset_in_grid: i64, fill_holes: bool) -> Result<Vec<ExPolygon>, InCellOffsetError>`;
    `pub fn SupportGrid::extract_islands(&self, offset_in_grid: i64, fill_holes: bool) -> Result<Vec<ExPolygon>, InCellOffsetError>`;
    `pub fn SupportGrid::extract_support(&self, offset_in_grid: i64, fill_holes: bool, samples: &[Point2]) -> Result<Vec<ExPolygon>, InCellOffsetError>`.
    `contours_simplified` returns `Err(InCellOffsetError { offset_in_grid, pixel_size, max_offset: max_in_cell_offset(pixel_size) })`
    when `in_cell_offset_is_valid` is false, before touching the grid.
  - `modules/core-modules/traditional-support-planner/src/lib.rs`'s
    `RasterizerMode::Agg` arm: the two `extract_islands` calls already clamp into
    the bound, so map any `Err` to `ModuleError::fatal` with the error's `Display`
    text and `?` it out of `plan_candidate`'s rasterizer step.
  - `modules/core-modules/traditional-support-planner/src/property_tests.rs`: the
    `catch_unwind` block inside `traditional_planner_controls` that asserts
    `"escapes the macro cell"` becomes an `assert!(matches!(..., Err(_)))` on the
    boundary pair (AC-N9). The legal half — `±max_in_cell_offset(10)` at pixel
    size 10, i.e. `±4` — keeps its two-island assertion and only gains the
    `unwrap`/`expect` the new `Result` return forces. Keep the
    `use std::panic::{catch_unwind, AssertUnwindSafe};` import and the
    `panic_message` helper: the mask/grid-length-mismatch pin higher in the same
    test still asserts a specified panic through both, so removing them turns a
    `-D warnings` clippy gate red and deletes coverage this packet does not own.
  - `modules/core-modules/traditional-support-planner/tests/agg_rasterizer_tdd.rs`
    and `src/property_tests.rs`: `?`/`unwrap` every `extract_support` and
    `extract_islands` call site, and add
    `extract_islands_reports_out_of_cell_offset` (AC-9).
  - `docs/testing/properties.md` § `M-SUPPORT-GRID`: rewrite the `### Domain`
    clause that lists "an invalid offset with its own assertion guard" to say the
    invalid offset is reported as `Err(InCellOffsetError)` rather than panicked,
    record in `### Owner` (whose symbol list already names all three) that
    `extract_islands`, `extract_support` and `contours_simplified` now return
    `Result<_, InCellOffsetError>`, and append a packet-qualified AC-9/AC-N9 line
    for this packet to the `### Acceptance` mapping — the `AC-1`/`AC-8`/`AC-N1`
    already there belong to the packet that authored the property, and this
    packet's AC-8 is the support-plan decline, not the grid. The generated domain
    is unchanged — every generated `Islands` case is clamped inside the bound by
    `validate_islands`, so the panic case was only ever the fixed
    `traditional_planner_controls` witness — so `generator_version` stays `1` and
    `test-properties.toml` is untouched (D10).
- Fallout: every `SupportGrid::extract_islands` and `extract_support` call site —
  `tests/agg_rasterizer_tdd.rs`, `src/property_tests.rs`, `src/lib.rs`, plus the
  internal `self.extract_islands(offset_in_grid, fill_holes)` call **inside**
  `extract_support` itself (`modules/core-modules/traditional-support-planner/src/agg_raster.rs`),
  which must propagate the `Err` rather than unwrap it, so the new return type
  reaches `extract_support`'s own contract instead of being flattened behind it —
  plus the `agg_raster.rs` module doc's "canonical asserts the same bound"
  sentence, which must say this port reports it instead.
- Verify: `cargo test -p traditional-support-planner --features property_testing --lib -- traditional_planner_controls 2>&1 | tee target/test-output.log`
  and `cargo test -p traditional-support-planner --test agg_rasterizer_tdd 2>&1 | tee target/test-output.log`,
  then `rg -q 'InCellOffsetError' docs/testing/properties.md`.
- Done when: no `catch_unwind` remains around a grid-offset call, the legal
  boundary still yields two islands, and the `M-SUPPORT-GRID` grep is clean.

## Step 9: Return `Option` from `signed_distance_to_contours`

- Objective: `MX-010`. `f32::INFINITY` escapes into `overhang`,
  `unsupported_dist` and `embedded_distance`.
- Surface:
  - `modules/core-modules/seam-planner-default/src/contours.rs`
    `signed_distance_to_contours`: return `Option<f32>`, `None` when no segment was
    visited, `Some(signed)` otherwise. Keep the even-odd crossing rule and the
    sign convention; document that `None` means "no contour segment", not "zero
    distance".
  - `modules/core-modules/seam-planner-default/src/visibility.rs`
    `build_seam_candidates_with_sample_count`: the predecessor arm becomes
    `match signed_distance_to_contours(prev, *p2d) { Some(prev_dist) => (...), None => (0.0, 0.0) }`,
    and `curr_dist` becomes `signed_distance_to_contours(contours, *p2d).unwrap_or(0.0)`
    (D8). Extend the function's doc comment to record the `None` semantics.
  - `modules/core-modules/seam-planner-default/src/contours.rs` `mod tests`: update
    the three `inside` / `outside` / `on_edge` assertions to `Some(...)` and add
    `signed_distance_to_contours_returns_none_without_contours` (AC-10).
  - `modules/core-modules/seam-planner-default/src/visibility.rs` `mod tests`: add
    `missing_predecessor_contours_yield_finite_candidate_distances` (AC-N10).
- Fallout: the two call sites in `visibility.rs` only. `signed_distance_to_contours`
  is `pub(crate)` and is not re-exported, so nothing outside the crate sees the
  signature.
- Verify: `cargo test -p seam-planner-default --lib 2>&1 | tee target/test-output.log`
- Done when: the crate's tests are green and no test asserts an `INFINITY`
  distance.

## Step 10: Refuse an empty layer plan in the organic tree planner

- Objective: `MR-012`. `plan_organic_tree` is `pub` and underflows on an empty
  plan.
- Surface:
  - `modules/core-modules/tree-support-planner/src/organic/mod.rs`
    `plan_organic_tree`: make the first statement
    `if layer_plan.layers.is_empty() { return Err(ModuleError::fatal(1, "empty layer-plan-view")); }`
    — the same code and message `PrepassModule::run_support_geometry` already uses,
    so the two layers report identically (AC-11). Leave the rest of the function
    untouched; `layer_count - 1` and `layer_heights_mm[0]` are then provably safe.
  - `modules/core-modules/tree-support-planner/src/lib.rs` `mod tests`: add
    `plan_organic_tree_refuses_empty_layer_plan`, building the planner with
    `SupportPlanner::from_config` from a `ConfigView` holding both required keys
    (`nozzle_diameter` and `independent_support_layer_height`, at manifest defaults,
    matching `support_line_width_explicit_and_auto_forms`).
- Fallout: none. The only production caller already guards emptiness, so no
  behaviour changes for `pnp_cli` or for a well-formed SDK call.
- Verify: `cargo test -p tree-support-planner --lib -- plan_organic_tree_refuses_empty_layer_plan 2>&1 | tee target/test-output.log`
- Done when: the new test passes and `cargo test -p tree-support-planner --lib 2>&1 | tee target/test-output.log` is
  green.

## Step 11: Restore the allocator's thread-local state on unwind, then rebuild the guests

- Objective: `X-BUG-03` and `X-BUG-04` (the non-deadlock half), then the guest and
  gate closure the earlier steps owe.
- Surface:
  - `crates/slicer-runtime/src/report/allocator.rs`: add
    `AccountingGuard` (constructed by `AccountingGuard::enter() -> Option<Self>`,
    `Drop` clears `IN_ACCOUNTING`) and `CtxStackGuard` (constructed by
    `CtxStackGuard::take() -> Self` owning the detached
    `Option<Vec<u32>>`, `Drop` restores it, plus a `top() -> Option<u32>` reader).
    Rewrite `account` as: acquire `AccountingGuard`, early-return on `None`, bump
    `TOTAL_BYTES`/`PEAK_BYTES`, acquire `CtxStackGuard`, attribute through
    `top()`, then let both guards drop (D9). No `unsafe`, no new allocation.
  - `crates/slicer-runtime/src/report/allocator.rs` `mod tests`: add
    `accounting_guard_clears_reentrancy_flag_on_unwind` (AC-12) and
    `accounting_ctx_guard_restores_scope_stack_on_unwind` (AC-13), each using
    `std::panic::catch_unwind` around a `panic!` raised while the guard is alive.
  - `docs/16_slicer_report.md` § Architecture: extend the `allocator.rs` bullet.
  - Guest closure: `cargo xtask build-guests` (rebuilding form) then
    `cargo xtask build-guests --check` and judge by exit code. The `slicer-core`
    edits in steps 1-4 are inside every guest's fingerprint closure, so `--check`
    alone reports exit 1 on this tree until the rebuild runs (D7).
- Fallout: `docs/16_slicer_report.md`'s allocator bullet, and the freshness
  metadata under each guest's `target/` fingerprint file — regenerated by the
  rebuild, never hand-edited.
- Verify: `cargo test -p slicer-runtime --lib -- report::allocator 2>&1 | tee target/test-output.log`, then
  `cargo xtask build-guests && cargo xtask build-guests --check` (exit 0).
- Done when: both guard tests pass, `docs/16_slicer_report.md` matches the
  `AccountingGuard` grep, and the freshness check exits 0.

## Step 12: Close the packet

- Objective: run the packet's acceptance ceremony and record it.
- Surface:
  - `docs/specs/rust-audit-remediation-plan.md` § 6 Ledger: append the row for
    packet #8 with the closing commit (re-derived, never amended after recording),
    the thirteen census ids, and the verification commands actually run.
  - `docs/spec_packets/rust-audit-remediation_08_numeric-and-allocator-hardening/packet.spec.md`:
    set `status: implemented`; append a `## Deviations` section if any acceptance
    criterion changed during implementation.
- Verify: `cargo build --workspace`, then
  `cargo check --workspace --all-targets`, then
  `cargo clippy --workspace --all-targets -- -D warnings`, then
  `cargo xtask test --summary --workspace` (the packet's closure gate; every
  narrower command in Verification must already be green).
- Done when: the ledger row exists, the packet reads `implemented`, and the
  workspace summary is green.
