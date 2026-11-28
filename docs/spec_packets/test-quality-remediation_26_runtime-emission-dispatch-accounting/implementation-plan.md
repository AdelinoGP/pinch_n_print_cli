# Implementation Plan: runtime-emission-dispatch-accounting

All edits are test-only. Every test command runs under `set -o pipefail` and tees to `target/test-output.log`. Read results from the log and never re-run a test to see more output. Copy each roster to its own file before the next run overwrites the log. Paths are under `crates/slicer-runtime/` unless given in full. The disposition table in `packet.spec.md` is the authority. Start only after rows #24 and #25 have landed. When a spec stop condition fires, stop and record it under `## Deviations`.

## Step 0: Preconditions and before-rosters

- Actions:
  - Confirm #24 and #25 are in the tree:
    - `rg -n '^\| runtime \| .*runtime-planner-fidelity' docs/specs/test-quality-remediation-plan.md` matches.
    - `rg -n 'fn (support_blocker_config_delta_not_stamped|missing_fixture_returns_error|region_key_hash_and_eq_are_deterministic_across_construction_orders)\(' crates/slicer-runtime/tests/e2e` has no match.
    - If either check fails, stop.
  - Run `cargo xtask build-guests --check`, judged by exit code (0 / 1 → `cargo xtask build-guests` and re-check / 3 → stop). Then run `cargo build -p pnp-cli`.
  - For `B` in `lib unit contract executor integration e2e`, run `cargo test -p slicer-runtime <--lib | --test B> -- --list 2>&1 | tee target/test-output.log` and `cp target/test-output.log target/tqr26-B-before.list`.
  - Record `git rev-parse HEAD`, `git status --short`, and `grep -c '#\[test\]'` for every file in the spec's count tables. Re-derive any count that differs from the table, as before + the spec delta.
  - Run `cargo test -p slicer-runtime --test e2e -- threemf_fixture_e2e_tdd::support_blocker_emits_paint_regions_from_disk --nocapture 2>&1 | tee target/test-output.log` and record whether `SKIP:` printed (the `[FWD]` item).
- Done when: the baseline is noted for `## Deviations`.

## Step 1: EMISSION

- Surface:
  - `tests/e2e/cube_painted_overrides_e2e_tdd.rs`: rename the test, keep the `cached_run` half, and add the in-process `run_slice_with_collector` baseline/override pair and the region-map assertions. Before writing the assertion, read `tests/integration/region_mapping_paint_semantic_tdd.rs` `region_overlap_applies_override` to pick the field (`paint_overrides` versus effective `config_for`) that carries the override.
  - `tests/e2e/painted_fixture_parity_tdd.rs` `painted_seam_fixture_reaches_emitted_outer_wall`: add the `prepare_prepass_context` seam-plan comparison. The first model layer is the lowest `global_layer_index` with `!is_raft` in `ctx.plan.global_layers`. Keep the literal pins.
  - `tests/e2e/acceptance_gate_gaps_tdd.rs`:
    - Rewrite `required_event_set_is_present_for_a_minimal_run` to run a real slice with a collector. Build the cube like `cube` in `tests/integration/layer_range_scope_tdd.rs`, with `world_z_extent: Some((0.0, 1.0))`.
    - Delete the empty "Modifier resolution precedence" section header.
    - Touch no other test, since #24 owns the rest of the file.
  - `tests/integration/medial_axis_failure_observable_tdd.rs`: rewrite `medial_axis_err_produces_warn_log` per the spec. Remove `degenerate_polygon` if it becomes unused. Update the module doc.
- Verify: `cargo test -p slicer-runtime --test e2e -- cube_painted_overrides_e2e_tdd:: painted_fixture_parity_tdd:: acceptance_gate_gaps_tdd:: 2>&1 | tee target/test-output.log` shows 12 passed (1 + 2 + 9). `cargo test -p slicer-runtime --test integration -- medial_axis_failure_observable_tdd:: 2>&1 | tee target/test-output.log` shows `2 passed`.
- Done when: AC-1 holds. A missing documented event or a medial-axis route that is never reached is a stop condition.

## Step 2: DISPATCH contract files

- Surface:
  - `tests/contract/dispatch_prepass_harvest_tdd.rs`: apply the duplicate-key and non-vacuous rows, and make the 3 skips loud.
  - `tests/contract/dispatch_pathopt_tdd.rs`: change `load_path_optimization_default` callers to `expect`/`assert!` with the `cargo xtask build-guests` message. Seed the deterministic and receives-regions tests from the marker test's fixture. A small local helper that builds the seeded arena and blackboard is allowed. Add the population and identity assertions.
  - `tests/contract/dispatch_config_tdd.rs` `path_optimization_emit_layer_markers_false_suppresses_output`: make it loud, and seed the perimeter.
  - `tests/contract/dispatch_support_output_tdd.rs` `slice_postprocess_downstream_propagation_preserves_per_region_shape`: add the identity and per-region path assertions.
  - `tests/contract/native_dispatch_parity_seam_tdd.rs`: content equality, plus the rename.
- Verify: `cargo test -p slicer-runtime --test contract -- dispatch_prepass_harvest_tdd:: dispatch_pathopt_tdd:: dispatch_config_tdd:: dispatch_support_output_tdd:: native_dispatch_parity_seam_tdd:: 2>&1 | tee target/test-output.log` shows `54 passed`.
- Done when: the AC-2 contract part, AC-N1's first half and the AC-3 `SKIP:` checks for these three files hold.

## Step 3: DISPATCH unit and integration files

- Surface:
  - `tests/unit/dag_validation_tdd.rs`:
    - Delete `collect_dispatch_audit` and its now-unused imports, and inline literal `ModuleAccessAudit` fixtures.
    - Rewrite the pass-inventory test as an exhaustive `match`, with the waiver `// test-quality: documented pass-count pin — the 14 startup DAG validation passes (DagValidationPass, crates/slicer-scheduler/src/validation.rs)`.
  - `tests/unit/path_ordering_tdd.rs`: comment reconciliation only.
  - `tests/integration/runtime_wiring_tdd.rs` `core_modules_build_a_multi_tier_execution_plan`: per the spec. Reuse the file's existing `ExecutionPlanRequest` / `build_execution_plan` imports. If `build_execution_plan` rejects the full core set (for example claim or order validation), stop and record. Do not filter modules to get green.
- Verify: `cargo test -p slicer-runtime --test unit -- dag_validation_tdd:: path_ordering_tdd:: --skip overhang_classifier_manifest_dag_validation_tdd:: 2>&1 | tee target/test-output.log` shows `18 passed`. `cargo test -p slicer-runtime --test integration -- runtime_wiring_tdd:: 2>&1 | tee target/test-output.log` shows `6 passed`.
- Done when: AC-2 and AC-N1 hold.

## Step 4: ACCOUNTING

- Surface:
  - `src/report/allocator.rs` `mod tests`: add `ENABLED_LOCK`, and rewrite the two weak tests. `enable_disable_round_trip` takes the lock. Use `unsafe { GlobalAlloc::alloc(&a, layout) }` / `dealloc` with a `// SAFETY:` comment.
  - `src/progress_instrumentation.rs` `mod tests` `module_complete_carries_elapsed_and_wasm_peak_kb`: return the worker's measured `Duration`, add the outer stopwatch, and assert both bounds.
  - `tests/e2e/slicer_report_html_tdd.rs`: change `busy_work` to return its measured `Duration` (callers that ignore it are unaffected), add the bracket stopwatches, and rename the test.
  - `tests/integration/wasm_instance_pool_tdd.rs` `serialized_pools_block_other_leasers_until_release`: add the `Started` handshake and the `released` flag. Keep the 100 ms and 1 s windows.
- Verify: `cargo test -p slicer-runtime --lib -- report::allocator::tests:: progress_instrumentation::tests:: 2>&1 | tee target/test-output.log` shows `19 passed`. `cargo test -p slicer-runtime --test e2e -- slicer_report_html_tdd:: 2>&1 | tee target/test-output.log` shows `7 passed`. `cargo test -p slicer-runtime --test integration -- wasm_instance_pool_tdd:: 2>&1 | tee target/test-output.log` shows `7 passed`. Then run the AC-N2 counterfactual, record it, revert and re-run green.
- Done when: AC-4 and AC-N2 hold.

## Step 5: FRESH and drain-back

- Surface:
  - `tests/contract/guest_fixture_freshness_tdd.rs`: delete `guest_components_are_not_stale`, replace the script remediation text, update the module doc, and add 2 markers.
  - `tests/executor/finalization_mutation_roundtrip_tdd.rs`: rewrite `drain_back_forwards_merge_ops` as the 2-layer behavioural dispatch, reusing `load_guest`, `make_module`, `make_layer` and `entity_with_id`. Drop `PathBuf` if unused. Fix the module doc and the `load_guest` message.
- Verify: `cargo xtask test -p slicer-runtime --test contract -- guest_fixture_freshness_tdd:: 2>&1 | tee target/test-output.log` shows `3 passed`. `cargo test -p slicer-runtime --test executor -- finalization_mutation_roundtrip_tdd:: 2>&1 | tee target/test-output.log` shows `3 passed`.
- Done when: AC-5, AC-6 and AC-7 hold.

## Step 6: threemf fixture skips (#24 [FWD])

- Surface: `tests/e2e/threemf_fixture_e2e_tdd.rs`.
  - Replace `skip_if_missing` with `fn require_fixture(path: &Path)`, which asserts `path.is_file()` with the remediation message.
  - `region_map_for_fixture` returns `RegionMapIR`.
  - Convert every call site, #24's merged `support_enforcer_config_delta_not_stamped` included; `continue` in the fixtures loop becomes a plain `require_fixture` call.
  - Leave the two content-conditional `SKIP:` branches untouched.
- Verify: `cargo test -p slicer-runtime --test e2e -- threemf_fixture_e2e_tdd:: 2>&1 | tee target/test-output.log` shows `20 passed`.
- Done when: AC-3 holds.

## Step 7: After-rosters, census, ledger, gates

- Actions:
  - Repeat the Step 0 `-- --list` capture into `target/tqr26-*-after.list` and diff each pair. Expected: `contract` loses `guest_fixture_freshness_tdd::guest_components_are_not_stale` and renames the native parity test; `e2e` shows the two renames; nothing else changes.
  - Regenerate the `slicer-runtime` census array and expect no diff. Record target counts (21 / 21) and per-file `#[test]` counts.
  - Edit only the `| runtime |` §7 row, in place. Final state: `#24 runtime-registration-and-merges, #25 runtime-planner-fidelity, #26 runtime-emission-dispatch-accounting done; runtime wave complete`. Add this packet's changed and renamed symbols, the 1 retirement and its survivor, and the validation commands. Merge the remaining gaps from #24, #25 and this packet's `[FWD]` items into the row's gap column.
  - Append the baseline, the counterfactual result and the counts to `## Deviations`.
- Verify: every command in the spec's Verification section, plus the AC-9 greps.
- Done when: AC-8, AC-9 and AC-10 hold and all gates are green.
