# Implementation Plan: top-fill-order-and-calibration-order

## Ordering and shared rules

- Steps 1–2 depend on nothing. Land them first, ideally before packets 12, 14 and 64 verify their locked emission. Steps 3–6 start only once `orca-feature-gaps_14_top-bottom-surface-keys` reads `status: implemented`. Re-derive this from its frontmatter.
- Re-derive at the point of use, and never quote from this plan:
  - which in-tree modules mint order locks: `rg -n 'OrderLockAllocator|order_lock: Some' modules crates --glob '!**/tests/**'`;
  - whether a producer's lock is one tag per path or one tag per ExPolygon: `slicer_sdk::concentric_internal::fill_concentric_internal` (packet 64) tags every path of one narrow ExPolygon with one tag, and the per-tag remap must keep that run together;
  - the next free `DEV-###`. None is expected, because the ADR-0062 work is conformance and no deviation is filed for it.
- Every step leaves the tree compiling. Steps 1–2 change G-code only where a module already mints locks into a non-sparse vector, which today means `wave-overhangs` bridge blocks. Their grouping becomes ADR-correct, and their geometry is unchanged.
- The SDK edit in Step 1 feeds every guest. Before interpreting any guest, dispatch or e2e failure, run `cargo xtask build-guests --check` and judge it by exit code: `0` fresh, `1` stale (rebuild), `3` infrastructure error.
- Tee every `cargo test` to `target/test-output.log`, read results from the file, and end each run with `rg 'test result: ok\. [1-9]'` so a filter that matches nothing fails instead of reporting a green zero-test wall.
- Read canonical functions through a subagent before writing hand-derived constants, and cite them in test comments (`docs/22_test_quality.md` §4).

## Step 1: Per-tag remap in the SDK

- Objective: make the remap ADR-0062-conformant, mapping one global tag per local-tag block.
- Surface:
  - `crates/slicer-sdk/src/order_lock.rs` `remap_order_locks_to_global`: implement the semantics in `packet.spec.md` § Order-lock conformance (local→global map, contiguity error, unchanged tag-0 and unknown-global errors). The map is per call, i.e. per vector of one region; the caller threads `next_global` across calls, and no producer shares a local tag across two vectors today (re-derive with the `rg` at the top of this plan). Update its doc comment to say so. Add `#[cfg(test)] mod tests` for AC-1.
  - `crates/slicer-runtime/tests/executor/order_lock_tdd.rs`: correct `order_lock_infill_postprocess_preserves_block`, so both paths of the local-7 block share `1 << 63`. In `order_lock_remap_wired_at_output_boundary`, replace the non-contiguous `[1, 2, 1]` fixture with `[1, 1, 2]` and hand-derive the expected globals in its comment.
  - `crates/slicer-runtime/tests/unit/layer_collection_builder_tdd.rs`: the existing remap assertions (a mixed local/global slice) stay valid. Confirm, and do not edit them unless they fail.
- Fallout: `FinalizationOutputBuilder::apply_to` (`crates/slicer-sdk/src/traits.rs`) keeps its per-entity call, and so its behaviour. Leave it, with a code comment naming [ticket 263](../../specs/orca-feature-gap/issues/263-finalization-boundary-splits-order-lock-blocks.md).
- Verify:
  - `cargo test -p slicer-sdk --lib order_lock 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-runtime --test executor order_lock 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-runtime --test unit layer_collection_builder 2>&1 | tee target/test-output.log`
- Done when: AC-1 passes and the corrected executor tests pass.

## Step 2: Host remap and validation over all four vectors

- Objective: ADR-0062 conformance at the `Infill` and `InfillPostProcess` boundaries.
- Surface: `crates/slicer-runtime/src/layer_executor.rs`:
  - `remap_infill_order_locks_from`: one remap call per region per vector, in the order sparse → solid → ironing → internal bridge.
  - `next_global_infill_tag`: the maximum over all four vectors.
  - `validate_infill_order_locks`: per vector, blocks are equal-tag runs, matched as `packet.spec.md` specifies (one common tag); a dropped region holding any lock in any vector is an error.
  - Factor one private per-vector helper so the four vectors share code.
  - Tests in `crates/slicer-runtime/tests/executor/order_lock_tdd.rs`: AC-2, AC-3 and AC-N3. Build the payload as `InfillIR { regions: vec![InfillRegion { … , ..Default::default() }], ..Default::default() }` and pass it to `LayerStageCommit::Infill` / `LayerStageCommit::InfillPostProcess` — `InfillRegion` is a `regions` element, not the commit payload. AC-3's rejection list is drops / reverses the two paths / alters a point width / splits the tags; a whole-block move past a neighbour is the **accept** case (ADR-0062 allows the block to move as a unit), so add it as a positive case in the same test rather than a rejection. `internal_bridge_infill` has no WIT producer (`infill-output-builder` exposes no internal-bridge push) and no `prior-infill-region` field, so AC-2's and AC-3's cases for that vector are host-side `InfillRegion` literals; they exercise the remap and validation arms, not dispatch.
- Verify:
  - `cargo test -p slicer-runtime --test executor order_lock 2>&1 | tee target/test-output.log`
  - `cargo test -p path-optimization-default 2>&1 | tee target/test-output.log`
  - `cargo test -p wave-overhangs 2>&1 | tee target/test-output.log`
  - `cargo xtask build-guests --check; echo "exit=$?"`, then `cargo test -p slicer-runtime --test executor 2>&1 | tee target/test-output.log` (the full executor binary: every live-pipeline test that crosses an `Infill` commit)
- Done when: AC-2, AC-3 and AC-N3 pass and the executor binary is green.

## Step 3: Keys and the fill-order enum

- Objective: declare the three keys where `packet.spec.md` § Keys places them.
- Surface:
  - New `crates/slicer-core/src/surface_fill_order.rs` (ungated): `SurfaceFillOrder` and `from_key`. Register it in `crates/slicer-core/src/lib.rs`.
  - `modules/core-modules/{concentric-infill,archimedean-chords-infill,octagram-spiral-infill}/*.toml`:
    - `top_surface_fill_order` and `bottom_surface_fill_order`: `type = "enum"`, `values = ["default", "outward", "inward"]`, `default = "default"`, `group = "Infill"`, `advanced = true`, and a `description` naming `group_fills` and the module's canonical function.
  - `modules/core-modules/{archimedean-chords-infill,octagram-spiral-infill,hilbert-curve-infill}/*.toml`:
    - `calib_flowrate_topinfill_special_order`: `type = "bool"`, `default = false`, `denied_scopes = ["tool"]`, `advanced = true`, and a `description` naming `FillPlanePath::_fill_surface_single` and `Fill::fill_surface_extrusion`.
  - Each module's `from_config` reads its keys with `require_*`. The values are stored but do not yet change output. `SurfaceFillOrder::from_key` returns `None` for any string outside `default` / `outward` / `inward`; map that `None` to `ModuleError::fatal` with a message containing the key and the offending value. Never call `unwrap_or_default`: AC-N1 pins the fatal path.
  - Do **not** add `top_surface_fill_order` or `bottom_surface_fill_order` to `ORCA_CONFIG_REJECTED_KEYS`: `docs/ORCA_CONFIG_REFERENCE.md` (`2026-05-19`) predates both keys (added `2026-07-14`, present at oracle `3e1daccd` and installed `02.08.01.55`), while `calib_flowrate_topinfill_special_order` is already present. Confirm none of the three is in `ORCA_CONFIG_REJECTED_KEYS` or `ORCA_CONFIG_PADDING`.
  - New `crates/slicer-config/tests/surface_fill_order_keys_tdd.rs`: AC-8 and AC-9, on the real registry and the real `ConfigIngestor` / `resolve_scope_stack` path. Check `crates/slicer-config/Cargo.toml` test discovery first (it auto-discovers, so each file is its own `--test` binary).
  - AC-N1: `#[cfg(test)] mod tests` for `from_key` in `crates/slicer-core/src/surface_fill_order.rs`, and a `from_config` case in each of the three modules' `tests/<name>_tdd.rs` that asserts the fatal `ModuleError` names the key and value.
- Verify:
  - `cargo test -p slicer-config --test surface_fill_order_keys_tdd 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-config --test registry_census_tdd 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-core --lib surface_fill_order 2>&1 | tee target/test-output.log`
  - `cargo test -p concentric-infill --test concentric_infill_tdd from_config 2>&1 | tee target/test-output.log`
  - `cargo test -p archimedean-chords-infill --test archimedean_chords_infill_tdd from_config 2>&1 | tee target/test-output.log`
  - `cargo test -p octagram-spiral-infill --test octagram_spiral_infill_tdd from_config 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-runtime --test e2e slice_end_to_end 2>&1 | tee target/test-output.log` (the CONFIG_BLOCK canary)
- Done when: AC-8, AC-9 and AC-N1 pass.

## Step 4: Ordering kernels

- Objective: `restore_source_path_order`, `chain_polylines`, and the ordering branches inside `fill_plane_path`.
- Surface:
  - `crates/slicer-core/src/shortest_path.rs`: add `pub fn chain_polylines(polylines: Vec<Vec<Point2>>) -> Vec<Vec<Point2>>`, porting `chain_polylines` with no `start_near`, `chain_segments_greedy2` and `improve_ordering_by_two_exchanges_with_segment_flipping`. Share packet 14's greedy core; do not duplicate it.
  - `crates/slicer-core/src/plane_path.rs`:
    - add `pub fn restore_source_path_order(source: &[Point2], fragments: &mut Vec<Vec<Point2>>)`. Its nearest-segment lookup uses `slicer_core::geometry::point_to_segment_distance_squared(p, a, b)` (`crates/slicer-core/src/geometry.rs`, ungated and wasm-safe). `slicer_core::polygon_ops::Line` has only `start` and `end` and must not gain a distance method for this;
    - add `PlanePathParams { fill_order: SurfaceFillOrder, flow_calib_special_order: bool, .. }`, and `PlanePathOutput { source: Vec<Point2>, single_block: bool, .. }`;
    - add the four-way branch of `packet.spec.md` § Fill order in the modules, run in the shifted frame before the back-transform.
  - Tests: AC-4, plus a kernel test that each branch's `single_block` value is as specified.
- Fallout: `PlanePathParams` gains two fields, so the production literals in the three plane-path modules gain them (exhaustive). Test literals already use `..PlanePathParams::default()`. `PlanePathOutput` gains two fields; check its construction sites (`rg -n 'PlanePathOutput \{' crates modules`).
- Verify:
  - `cargo test -p slicer-core --lib plane_path 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-core --lib shortest_path 2>&1 | tee target/test-output.log`
  - `cargo check -p slicer-core --target wasm32-unknown-unknown`
- Done when: AC-4 passes.

## Step 5: Module wiring

- Objective: the keys change output.
- Surface:
  - `concentric-infill` `run_infill`: for the exposed top, use the stored `top_surface_fill_order`; for the exposed bottom, `bottom_surface_fill_order`; for internal solid, `Default`. Add `pub fn order_lines_by_inset(lines: &mut VariableWidthLines, order: SurfaceFillOrder)` beside `run_infill` and call it once per expolygon on the Arachne lines, **before** `to_thick_polyline` / `clip_end` / `thick_polyline_to_extrusion_paths_2`; it is a `stable_sort` on `ExtrusionLine::inset_idx` (descending for `Outward`, ascending for `Inward`), and it is skipped under `Default`, where `chain_points` runs instead. `ExtrusionPath3D` has no `inset_idx` (fields: `points`, `role`, `speed_factor`, `tool_index`, `order_lock`), so this function is the seam AC-5 asserts on; keep it `pub` so the `tests/concentric_infill_tdd.rs` integration test can call it. The emitted path sequence then follows the line order because `run_infill` converts the already-ordered lines. The enum values are parsed once in `from_config` (Step 3); `run_infill` never re-reads a raw string, so AC-N1's fatal path is the only out-of-domain path.
  - `archimedean-chords-infill` and `octagram-spiral-infill`: pass the role-scoped `fill_order`, and set `flow_calib_special_order` only on the exposed top. Emit one tag per expolygon when `single_block` is set, and one per fragment otherwise.
  - `hilbert-curve-infill`: set `flow_calib_special_order` only on the exposed top, with `fill_order` always `Default`. Tags as above.
  - Tests: AC-5, AC-6 and AC-7 in the modules' `tests/<name>_tdd.rs`, with test names containing `fill_order` / `calib`. Use packet 14's annulus fixture, and assert the fragment count before any order assertion. AC-5's monotonicity clauses call `order_lines_by_inset` directly (the `inset_idx` seam); AC-7's chained-sequence clause compares against a hand-derived sequence in the comment, never against a `chain_polylines` call (`docs/22_test_quality.md`, self-referential oracle).
- Verify:
  - `cargo test -p concentric-infill --test concentric_infill_tdd 2>&1 | tee target/test-output.log`
  - `cargo test -p archimedean-chords-infill --test archimedean_chords_infill_tdd 2>&1 | tee target/test-output.log`
  - `cargo test -p octagram-spiral-infill --test octagram_spiral_infill_tdd 2>&1 | tee target/test-output.log`
  - `cargo test -p hilbert-curve-infill --test hilbert_curve_infill_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-5, AC-6, AC-7 and AC-N2 pass, with packet 14's existing module-test assertions unchanged (adding cases is allowed; deleting, loosening or rewriting an existing assertion is not).

## Step 6: Dispatch, e2e, docs and closure

- Surface:
  - `crates/slicer-runtime/tests/contract/integrated_parity_surface_fillers_tdd.rs` (packet 14): the AC-10 cases.
  - `crates/slicer-runtime/tests/e2e/surface_filler_holders_tdd.rs` (packet 14): AC-11's G-code half.
  - New `crates/slicer-runtime/tests/executor/surface_filler_carve_tdd.rs` with a `mod` line in `crates/slicer-runtime/tests/executor/main.rs`: AC-11's IR half. Dispatch the module at `Layer::Infill` for `default` and `inward` and the real `infill-linker` at `Layer::InfillPostProcess` with `crate::common::run_layer_and_commit_with_bundle`, over one arena per run, each carrying the same raw sparse paths. Compare the committed `InfillIR.sparse_infill` multisets (points plus per-point widths, serialized and sorted), not their order.
  - Every bullet in `packet.spec.md` § Docs impact; the `docs/02_ir_schemas.md` edit must carry the finalization-boundary caveat, not just the four-vector statement. Then `cargo xtask gen-config-docs`. Run the Rule 8 differential and paste the table into the closure record.
- Verify:
  - `cargo xtask build-guests; cargo xtask build-guests --check; echo "exit=$?"` (expect `0`)
  - `cargo test -p slicer-runtime --test contract integrated_parity_surface_fillers 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-runtime --test e2e surface_filler_holders 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-runtime --test executor surface_filler_carve 2>&1 | tee target/test-output.log`
  - `cargo xtask gen-config-docs --check`
  - `cargo build --workspace`
  - `cargo check --workspace --all-targets`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo xtask check-fmt`, `cargo xtask check-literals`, `cargo xtask check-test-quality --report`
- Done when: every Verification item in `packet.spec.md` is green and the Rule 8 table is recorded.
