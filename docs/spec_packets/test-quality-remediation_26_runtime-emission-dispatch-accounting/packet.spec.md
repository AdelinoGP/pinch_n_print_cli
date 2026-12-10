---
packet: test-quality-remediation_26_runtime-emission-dispatch-accounting
status: implemented
backlog_source: docs/specs/test-quality-remediation-plan.md (Packet Queue row #26; task ids runtime/EMISSION, runtime/DISPATCH, runtime/ACCOUNTING, runtime/FRESH; relocated wasm-host/ACCOUNTING `wasm_instance_pool_tdd` and macros `drain_back_forwards_merge_ops`; picks up #24's `[FWD]` on `region_map_for_fixture`)
---

# Runtime emission, dispatch, accounting and freshness tests on real production evidence

## Goal

Every §5.11 runtime EMISSION, DISPATCH, ACCOUNTING and FRESH item, plus the relocated `wasm_instance_pool_tdd` and `drain_back_forwards_merge_ops` items, has a recorded disposition. The FIX items assert values produced by production code: real slices, real module dispatch, the production allocator and timers, the xtask freshness exit contract and the macro drain-back. Silent fixture and guest skips in the touched files fail loudly. The `| runtime |` ledger row reaches its final state.

## Why

The named tests pass without production evidence:

- **Constructed inputs.** `required_event_set_is_present_for_a_minimal_run` records events it constructed itself. `medial_axis_err_produces_warn_log` writes the warning it then asserts. `drain_back_forwards_merge_ops` greps `crates/slicer-macros/src/lib.rs`. `validates_undeclared_runtime_access_and_cross_stage_dependency_rules` injects its runtime reads through a fallback after a dispatch that always fails with `MissingComponent`.
- **Unreached validator.** `seam_plan_ir_rejects_duplicate_region_keys` is rejected by the slot-once rule, so it never reaches the duplicate-key validator.
- **Weak or vacuous checks.** Several dispatch tests assert only `is_ok()`, `is_some()`, a commit variant, a shape, or equality of two empty vectors.
- **Timing guesses.** The pool-contention test treats "nothing arrived in 100 ms" as proof of blocking, whether or not the contender ever ran. The timing tests check `> 0` instead of bounding the production timer.
- **Silent skips.** Several guest and fixture lookups `return` with an `eprintln!("SKIP: …")`.

This packet only strengthens tests; row #24 owns the merges. Grounding forces 1 retirement: the plan's FRESH item says "retire once the gated entry point owns it", and that entry point now exists.

## Scope

- In: test functions and test-only helpers in the files of the disposition table, including inline `#[cfg(test)]` modules in `crates/slicer-runtime/src/report/allocator.rs` and `crates/slicer-runtime/src/progress_instrumentation.rs`. The `slicer-runtime` census key (verify-only refresh). The `| runtime |` §7 row.
- Out:
  - Any production change.
  - The content-conditional diagnostic branches in `threemf_fixture_e2e_tdd.rs` (`support_enforcer_emits_paint_regions_from_disk`, `support_blocker_emits_paint_regions_from_disk`). They no longer skip (packet 16 made both run and assert the no-D14-violation rule), but neither asserts the paint regions its name claims; they go to the final wave (Open questions). The benchy cases in `slice_end_to_end_tdd.rs` are already `assert_path_exists` asserts and need no decision.
  - The `GUESTS` roster in `guest_fixture_freshness_tdd.rs`.
  - CLI EMISSION rows (row #27).
  - Every file row #25 edits.

## Depends on

- `docs/spec_packets/test-quality-remediation_24_runtime-registration-and-merges/` (draft; queue `generated`). It must land first. It deletes tests from two files this packet edits:
  - `tests/e2e/acceptance_gate_gaps_tdd.rs`: `region_key_hash_and_eq_are_deterministic_across_construction_orders`.
  - `tests/e2e/threemf_fixture_e2e_tdd.rs`: `support_blocker_config_delta_not_stamped` and `missing_fixture_returns_error`, with the blocker case merged into the survivor `support_enforcer_config_delta_not_stamped`.

  This packet edits only #24's survivors in those files and cites none of the removed names.
- `docs/spec_packets/test-quality-remediation_25_runtime-planner-fidelity/` (draft): it must land first. The two packets' edited source files are disjoint. Both edit the census key and the `| runtime |` row, in the order #24 → #25 → #26, and this packet writes the final row state.

## Design notes

- Feeds guest WASM: run `cargo xtask build-guests --check` after edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness).<!-- snippet: wasm-staleness -->
- Units: 1 unit = 100 nm (10⁻⁴ mm), not OrcaSlicer's 1 nm; divide OrcaSlicer constants by 100 and convert with `Point2::from_mm` / `mm_to_units()` (`docs/08_coordinate_system.md`).<!-- snippet: coord-system -->
- Guest freshness is an operational precondition. It was stale at authoring because of unrelated uncommitted edits. `xtask_check_mode_reports_freshness` is red until it is fresh. The `cube_painted_overrides` cached run drives the `pnp_cli` binary, so run `cargo build -p pnp-cli` first.
- Feature gates: no edited file carries `#![cfg(feature`. The edited targets (`--lib`, `unit`, `contract`, `executor`, `integration`, `e2e`) have no `required-features`. `src/report/` is behind the default-on `report` feature, so bare runs are feature-correct.
- **Loud skip form.** A missing guest or fixture panics with the path and the remediation `cargo xtask build-guests` (guests) or "fixture is committed under resources/" (fixtures). The `./test-guests/build-test-guests.sh` remediation messages name a script that does not exist (`crates/slicer-wasm-host/test-guests/*.sh` has no match), so they are replaced.
- Marker form: `// KEEP-review (runtime-emission-dispatch-accounting): <regression input>`, on the line above `#[test]`.
- Stop conditions: a strengthened assertion fails on HEAD production code; a production path does not emit a documented event; native and wasm content differ; or the overflow route does not reach `medial_axis`. Record the measured value under `## Deviations` and raise it. Never loosen a tolerance (the 0.5 mm seam window, the 100 ms and 1 s pool windows) or drop an assertion.

### Disposition table and survivor map

Paths are under `crates/slicer-runtime/` unless given in full.

| Item | Disposition | Change (test-only) | Survivor / rename |
|---|---|---|---|
| EMISSION `cube_painted_overrides_e2e_tdd.rs` | FIX (semantic effect) | Keep both `cached_run` success assertions, which cover the CLI JSON parse path. Add an in-process `slicer_runtime::run::run_slice_with_collector` pair on `cached_load_model(resources/cube_4color.3mf)`: baseline `{"wall_loops": Int(2)}` and override `+ {"paint_config:material:wall_loops": Int(5)}`. From each `SliceOutcome.region_map`, the override map must have at least 1 `RegionKey` whose `variant_chain` holds a `("material", _)` pair and whose resolved `wall_loops` is `5`. Read it via `RegionPlan.paint_overrides[&PaintSemantic::Material]` or `config_for(key)`, matching the field `region_mapping_paint_semantic_tdd::region_overlap_applies_override` pins. The baseline map must have none at 5. Update the module doc, which calls it parse-only. | rename `paint_config_override_parses_cleanly_on_the_live_path` → `paint_config_override_changes_painted_region_wall_loops` |
| EMISSION seam plan vs emitted start (`tests/e2e/painted_fixture_parity_tdd.rs`) | FIX | In `painted_seam_fixture_reaches_emitted_outer_wall`, keep the literal `(102.496, 88.628) ± 0.5` pins. Also run `prepare_prepass_context` on the same mesh and config, and assert that the emitted first outer-wall start lies within 0.5 mm in XY of some `chosen_candidate.point` of a `ctx.blackboard.seam_plan()` entry on the first model layer. | itself |
| EMISSION `required_event_set_is_present_for_a_minimal_run` (`tests/e2e/acceptance_gate_gaps_tdd.rs`) | FIX (real events) | Drive `run_slice_with_collector` on a closed 10×10×1 mm cube with an `Arc<Mutex<SliceEventCollector>>`. Required set (docs/09 §Required events; docs/12 §Operability):<br>• exactly one `PhaseStart` and one `PhaseComplete` for each of `Validation`, `Prepass`, `PerLayer`, `Postpass`;<br>• for each layer index in `0..announced`, exactly one `LayerStart` and one `LayerComplete` with that `layer_index`, where `announced` is the run's own `PerLayer` `phase_start.layer_count` (`SliceOutcome.layer_count` is the best-effort G-code marker proxy and over-counts the CONFIG_BLOCK's `; layer…` comment lines; see Deviations);<br>• exactly one `SliceComplete`, and it is the last event.<br>Remove the `ts`/`sid` helpers if they become unused. Also delete the empty "Modifier resolution precedence + determinism" section header (PRECEDENCE was RESOLVED by row #25). | itself |
| EMISSION `medial_axis_err_produces_warn_log` (`tests/integration/medial_axis_failure_observable_tdd.rs`) | FIX (real failure) | Delete the test's own `host::log_warn` call. Run `ClassicPerimeters::run_perimeters` with the `no_spurious_diagnostics_on_happy_path` config on `make_thin_protrusion_region`'s polygon, shifted by `+2_200_000_000` units in X. Build it in units, not with `from_mm` on `f32`. The shift puts the protrusion past `i32::MAX`, so `slicer_core::medial_axis::medial_axis` returns `MedialAxisError::CoordinateOverflow`. The module's own `log_warn` (`modules/core-modules/classic-perimeters/src/lib.rs`, thin-wall branch) must produce exactly five Warn messages (one per thin protrusion the miter-limit corner cascade yields), every one containing `medial-axis-failed`, `region=42`, `fixture=thin_wall` and `CoordinateOverflow`. Update the module doc, which says Err "cannot be triggered". | itself; contrast `no_spurious_diagnostics_on_happy_path` |
| DISPATCH duplicate-key reach (`tests/contract/dispatch_prepass_harvest_tdd.rs`) | FIX | `seam_plan_ir_rejects_duplicate_region_keys`: first commit, to a fresh `Blackboard`, one `SeamPlanIR` whose two entries share the empty-chain key `(0, "obj-A", 1)`. Assert `assert_eq!(err, BlackboardError::DuplicateSeamPlanEntry { region_key })`. Keep the existing two-commit half, with its comment and message corrected to the slot-once rule (`DuplicatePrepassCommit { slot: SeamPlan }`). `seam_plan_ir_rejects_duplicate_region_keys_within_one_ir`: replace the Debug-substring check with exact `DuplicateSeamPlanEntry { region_key }` equality, chain included. | both, unchanged names |
| DISPATCH non-vacuous prepass commits (same file) | FIX | `prepass_seam_planning_commits_seam_plan_ir`: make the skip loud, replace the per-entry loop over the empty-input plan with `assert!(ir.entries.is_empty())` plus the schema-version pin, and drop the `DEBUG` prints. The populated case is owned by `prepass_seam_planning_commits_populated_seam_plan_ir_from_slice_ir`. Make the skips in `layer_planner_default_macro_path_emits_real_proposals` and `layer_planner_default_macro_path_is_deterministic` loud. | unchanged names |
| DISPATCH pathopt ordered/identity (`tests/contract/dispatch_pathopt_tdd.rs`, `tests/contract/dispatch_config_tdd.rs`) | FIX | Make the `load_path_optimization_default` / `PATH_OPT_DEFAULT_PATH` skips loud (2 sites + 1 site). The two tests below inherit the seeding and marker config of `path_optimization_dispatch_emits_per_layer_marker` (a seeded `PerimeterIR` and `path_optimization_emit_layer_markers = true` in the region-map config).<br>• `path_optimization_dispatch_is_deterministic`: assert `a.len() == 1` before comparing.<br>• `path_optimization_receives_real_perimeter_regions`: assert exactly one `Comment` containing `regions=4` and `entities=8` (4 regions × 2 walls, by the marker test's 1 wall → `entities=1` rule).<br>• `path_optimization_deterministic_across_repeated_runs`: assert that `results[0][0].ordered_entities` is non-empty and that its `(object_id, region_id)` sequence covers the 3 seeded regions.<br>• `path_optimization_emit_layer_markers_false_suppresses_output`: seed the same perimeter, so that suppression is observed on an input that emits a marker when the flag is true. | unchanged names |
| DISPATCH per-region shape (`tests/contract/dispatch_support_output_tdd.rs`) | FIX | `slice_postprocess_downstream_propagation_preserves_per_region_shape`. After `Layer::SlicePostProcess`, the arena slice has 3 regions whose `(object_id, region_id)` list equals the input's. After `Layer::SupportPostProcess`, the `SupportIR` holds exactly 3 paths in total. The test guest pushes one path per region with `x = polygons().len()` and `z = region.z()` (`crates/slicer-wasm-host/test-guests/dispatch-layer-support-postprocess-guest/src/lib.rs`), so the multiset of first-point `x` equals the regions' polygon counts and every `z == 0.2`. | itself |
| DISPATCH native parity content (`tests/contract/native_dispatch_parity_seam_tdd.rs`) | FIX | Assert a non-empty precondition (at least 1 region with at least 1 `sparse_infill` path), then `assert_eq!(wasm, native)` on the full `LayerStageCommit` (`PartialEq`, `crates/slicer-ir/src/stage_io.rs`). `native_dispatch_without_component`: assert `run_native_only() == run_pair().0`. | rename `native_dispatch_matches_wasm_structurally` → `native_dispatch_matches_wasm_content`; `native_dispatch_without_component` unchanged |
| DISPATCH `dag_validation_tdd.rs` | FIX | (a) Delete `collect_dispatch_audit`: its dispatch always fails with `MissingComponent`, and its fallback injects the reads under test. Build the `ModuleAccessAudit` literally, with the same paths and a comment saying it is input to `validate_startup_dag`. Keep every existing `UndeclaredAccess` / cross-stage assertion. (b) `report_contract_exposes_all_fourteen_documented_validation_passes`: replace `passes.len() == 14` with an exhaustive, wildcard-free `match` that maps each `DagValidationPass` variant to its documented "Pass N" number (`crates/slicer-scheduler/src/validation.rs` doc comments). Assert that the mapped numbers are exactly `1..=14`. A new variant is then a compile error, and a duplicated or skipped number in this mapping is a test failure (a doc-comment-only renumber is not detected). Waive it as a documented pass-count pin. | unchanged names |
| DISPATCH `path_ordering_tdd.rs` reconciliation | FIX (comments) | The module doc and the AC-1 comment say "host pre-staging fallback (packet-18)" orders the entities, but the same file's `no_module_proposal_leaves_raw_assembled_order` documents the host fallback as removed. Reword both to name the real orderer, `group_then_nearest_neighbor` (`modules/core-modules/path-optimization-default/src/lib.rs`), via its `set_entity_order` proposal, with the no-proposal test as the contrast. No assertion change. | unchanged |
| DISPATCH `runtime_wiring_tdd.rs` tier shape | FIX | `core_modules_build_a_multi_tier_execution_plan`:<br>• Replace the silent `return` with `assert!(core_modules_root.is_dir())`.<br>• Derive the expected per-tier counts directly from each `modules/core-modules/<name>/<name>.toml` `stage.id` (TOML parse, independent of the loader).<br>• Build the plan with `build_execution_plan(&ExecutionPlanRequest { .. })`, grouping `sorted_stages` per stage.<br>• Assert that the module counts in `prepass_stages`, `per_layer_stages` (excluding the host-injected `Layer::PaintRegionAnnotation`), `layer_finalization_stage` and `postpass_stages` equal the manifest counts, and that each module id appears exactly once in its tier.<br>• Drop `let _ = postpass_count` and the `bindings.len() == report.modules.len()` tautology. | itself |
| DISPATCH `layer_slice_tdd.rs` missing-fixture pass | RESOLVED | Both wedge tests assert `path.is_file()` with "required wedge fixture missing" (since `06958e77`), and no early return remains. | — |
| ACCOUNTING `src/report/allocator.rs` | FIX | `nested_scopes_pop_in_lifo_order`: call the private `account` through `use super::*`. Push scope a, `account(100)`, push b, `account(30)`, then pop b and assert `{current: 30, peak: 30, total_alloc: 30}`. Then `account(-50)`, pop a, and assert `{current: 50, peak: 100, total_alloc: 100}`. `push_pop_returns_default_when_disabled`: call `GlobalAlloc::alloc`/`dealloc` on `AccountingAllocator::new(std::alloc::System)` for a 64-byte `Layout` inside a scope while disabled, and assert zero stats. Contrast: `enable()` gives `total_alloc == 64`, then `disable()`. Add a `static ENABLED_LOCK: Mutex<()>` held by every test that reads or toggles `ENABLED` (including `enable_disable_round_trip`). | unchanged names |
| ACCOUNTING `src/progress_instrumentation.rs` | FIX | `module_complete_carries_elapsed_and_wasm_peak_kb`: have the worker return its measured interval (`inner`), and add an outer `Instant` from before `on_module_start` to after `on_module_end`. Assert `inner.as_millis() <= elapsed_ms <= outer.as_millis()`; the lower bound is at least 2 by construction. | itself |
| ACCOUNTING `tests/e2e/slicer_report_html_tdd.rs` | FIX | Bracket the layer with an inner stopwatch, which is `busy_work`'s measured duration (returned), and an outer stopwatch spanning `on_layer_start..on_layer_end`. Assert `inner_ns <= duration_ns() <= outer_ns`. | rename `collector_layer_duration_is_non_zero_after_busy_work` → `collector_layer_duration_is_bounded_by_independent_stopwatches` |
| ACCOUNTING (relocated) `tests/integration/wasm_instance_pool_tdd.rs` | FIX | `serialized_pools_block_other_leasers_until_release`. The contender sends `Started` immediately before `acquire()`. The main thread `recv()`s `Started` with no timeout, keeps the existing 100 ms no-lease window, then stores `released = true` (`AtomicBool`, `SeqCst`) and drops `first`. After acquiring, the contender sends `(slot_index, released.load(SeqCst))`, and the main thread asserts `(0, true)` within the existing 1 s. A non-blocking pool returns before `released` is set, so the test fails. | itself |
| FRESH `tests/contract/guest_fixture_freshness_tdd.rs` | FIX + 1 retirement | Retire `guest_components_are_not_stale` (mtime). Survivor: `xtask_check_mode_reports_freshness`, which asserts the `cargo xtask build-guests --check` exit code `Some(0)` over all guests. `cargo xtask test` runs that gate in its preflight, so the gated entry point owns freshness. The "replace substring checks" part is RESOLVED: the survivor asserts the exit code, not `STALE:` text. Replace `./test-guests/build-test-guests.sh` in every message with `cargo xtask build-guests`, and update the module doc. Add markers to `all_guest_component_files_exist` and `guest_components_are_valid_wasm_components` (preserved). | `xtask_check_mode_reports_freshness` |
| macros (relocated) `drain_back_forwards_merge_ops` (`tests/executor/finalization_mutation_roundtrip_tdd.rs`) | FIX (source grep → behaviour) | Replace the source grep with a dispatch of `finalization-mutation-roundtrip-guest` (authored with `#[slicer_module]`, so its drain-back is the macro's `for op in sdk_output.merge_ops()`). Use 2 layers, each holding `entity_id` 1 and a control `entity_id` 2 at `speed_factor` 1.0. Assert that entity 1 is `0.5` on both layers and entity 2 stays `1.0`. Regression input: a drain-back that forwards only the first merge op, or none. Fix the stale "EXPECTED TO FAIL" and `build-test-guests.sh` text in the module doc and `load_guest`. | itself; `modify_entity_round_trips_through_wit` unchanged |
| #24 `[FWD]` `region_map_for_fixture` (`tests/e2e/threemf_fixture_e2e_tdd.rs`) | IN | Every fixture it and `skip_if_missing` name is committed (`resources/cube_positive_n_negative.3mf`, `bridge_support_enforcers.3mf`, `cube_4color.3mf`, `cube_cilindrical_modifier.3mf`). The fix is one helper plus mechanical call sites in a file no other runtime packet still edits. Replace `skip_if_missing` with a loud `require_fixture(&Path)`. `region_map_for_fixture` returns `RegionMapIR` (no `Option`). Convert every `let Some(region_map) = … else { return; }` and `if skip_if_missing(..) { return/continue; }` site, including #24's survivor `support_enforcer_config_delta_not_stamped`. | unchanged names |

Expected static `#[test]` counts. "before" means after #24 lands: HEAD, minus the #24 deltas for the two shared files. Step 0 re-derives.

| File | before | after |
|---|---|---|
| `tests/contract/guest_fixture_freshness_tdd.rs` | 4 | 3 |
| `tests/e2e/acceptance_gate_gaps_tdd.rs` | 9 (HEAD 10, #24 −1) | 9 |
| `tests/e2e/threemf_fixture_e2e_tdd.rs` | 20 (HEAD 22, #24 −2) | 20 |
| all other edited files | HEAD count | unchanged |

HEAD counts for the other edited files: `cube_painted_overrides_e2e_tdd.rs` 1, `painted_fixture_parity_tdd.rs` 2, `medial_axis_failure_observable_tdd.rs` 2, `dispatch_prepass_harvest_tdd.rs` 19, `dispatch_pathopt_tdd.rs` 15, `dispatch_config_tdd.rs` 5, `dispatch_support_output_tdd.rs` 4, `native_dispatch_parity_seam_tdd.rs` 11, `dag_validation_tdd.rs` 12, `path_ordering_tdd.rs` 6, `runtime_wiring_tdd.rs` 6, `src/report/allocator.rs` 3, `src/progress_instrumentation.rs` 16, `slicer_report_html_tdd.rs` 7, `wasm_instance_pool_tdd.rs` 7, `finalization_mutation_roundtrip_tdd.rs` 3.

Net −1 (`contract`). The test target count is unchanged (21 after #24).

## Acceptance criteria

- **AC-1** EMISSION. Each of the following reports `1 passed`:
  - `cargo test -p slicer-runtime --test e2e -- --exact cube_painted_overrides_e2e_tdd::paint_config_override_changes_painted_region_wall_loops`
  - `cargo test -p slicer-runtime --test e2e -- --exact painted_fixture_parity_tdd::painted_seam_fixture_reaches_emitted_outer_wall`
  - `cargo test -p slicer-runtime --test e2e -- --exact acceptance_gate_gaps_tdd::required_event_set_is_present_for_a_minimal_run`
  - `cargo test -p slicer-runtime --test integration -- --exact medial_axis_failure_observable_tdd::medial_axis_err_produces_warn_log`

  The required-event test body calls `run_slice_with_collector` and constructs no `ProgressEvent`; the diff review checks this, because other tests in that file legitimately build events. `rg -n 'host::log_warn\(' crates/slicer-runtime/tests/integration/medial_axis_failure_observable_tdd.rs` has no match.
- **AC-2** DISPATCH. `cargo test -p slicer-runtime --test contract -- dispatch_prepass_harvest_tdd:: dispatch_pathopt_tdd:: dispatch_config_tdd:: dispatch_support_output_tdd:: native_dispatch_parity_seam_tdd::` reports `54 passed`. `cargo test -p slicer-runtime --test unit -- dag_validation_tdd:: path_ordering_tdd:: --skip overhang_classifier_manifest_dag_validation_tdd::` reports `18 passed` (the `--skip` excludes the 3 tests of `overhang_classifier_manifest_dag_validation_tdd::`, which the substring filter would otherwise match). `cargo test -p slicer-runtime --test integration -- runtime_wiring_tdd::` reports `6 passed`.
- **AC-N1** Duplicate-key reach. `seam_plan_ir_rejects_duplicate_region_keys` asserts `BlackboardError::DuplicateSeamPlanEntry` on a fresh blackboard. `rg -n 'collect_dispatch_audit' crates/slicer-runtime/tests/unit/dag_validation_tdd.rs` has no match.
- **AC-3** No silent skips remain in the touched files. `rg -n 'SKIP:' crates/slicer-runtime/tests/contract/dispatch_prepass_harvest_tdd.rs crates/slicer-runtime/tests/contract/dispatch_pathopt_tdd.rs crates/slicer-runtime/tests/contract/dispatch_config_tdd.rs` has no match. In `crates/slicer-runtime/tests/e2e/threemf_fixture_e2e_tdd.rs`, `rg -n 'skip_if_missing|Option<RegionMapIR>'` has no match. The two out-of-scope content-conditional branches are not skips at this tree: packet 16 converted them to always-run `DIAGNOSTIC:` counters that each assert no D14 violation, so `rg -c 'SKIP:'` prints `0` (measured; see Deviations). `cargo test -p slicer-runtime --test e2e -- threemf_fixture_e2e_tdd::` reports `20 passed`.
- **AC-4** ACCOUNTING. `cargo test -p slicer-runtime --lib -- report::allocator::tests:: progress_instrumentation::tests::` reports `19 passed`. `cargo test -p slicer-runtime --test e2e -- slicer_report_html_tdd::` reports `7 passed`. `cargo test -p slicer-runtime --test integration -- wasm_instance_pool_tdd::` reports `7 passed`.
- **AC-N2** Pool counterfactual. Temporarily move `drop(first)` before the `Started` wait. This simulates a pool that does not hold the slot. `serialized_pools_block_other_leasers_until_release` must then fail, either on the 100 ms no-lease window or on the `(0, true)` assertion. Record the failure line in `## Deviations` and revert. The committed tree carries no counterfactual.
- **AC-5** FRESH. `cargo xtask test -p slicer-runtime --test contract -- guest_fixture_freshness_tdd::` reports `3 passed`. This requires fresh guests, so Verification's `--check` comes first. `rg -n 'build-test-guests\.sh|fn guest_components_are_not_stale' crates/slicer-runtime/tests/contract/guest_fixture_freshness_tdd.rs crates/slicer-runtime/tests/executor/finalization_mutation_roundtrip_tdd.rs` has no match.
- **AC-6** Drain-back. `cargo test -p slicer-runtime --test executor -- finalization_mutation_roundtrip_tdd::` reports `3 passed`. `rg -n 'read_to_string' crates/slicer-runtime/tests/executor/finalization_mutation_roundtrip_tdd.rs` has no match.
- **AC-7** KEEP-review markers: `rg -c 'KEEP-review \(runtime-emission-dispatch-accounting\)' crates/slicer-runtime/tests/contract/guest_fixture_freshness_tdd.rs` prints `2`.
- **AC-8** Census unchanged and consistent. The regenerated `slicer-runtime` array equals the committed array (22 targets; `property_*` carry `"property_testing"`). `git diff --stat docs/specs/test-quality-remediation-census.json` is empty after the refresh.
- **AC-9** Final ledger state. `rg -n '^\| runtime \| .*runtime-emission-dispatch-accounting' docs/specs/test-quality-remediation-plan.md` matches one line, and that line also contains `runtime-registration-and-merges` and `runtime-planner-fidelity`. `rg -c '^\| runtime \|' docs/specs/test-quality-remediation-plan.md` prints `1`.
- **AC-10** `cargo xtask check-test-quality --report crates/slicer-runtime` reports `0 finding(s)`.

## Verification

- `cargo xtask build-guests --check` (exit 0 required; exit 1 → `cargo xtask build-guests`, then re-check; exit 3 → stop)
- `cargo build -p pnp-cli`
- `set -o pipefail; mkdir -p target; cargo test -p slicer-runtime --lib -- report::allocator::tests:: progress_instrumentation::tests:: 2>&1 | tee target/test-output.log`
- `set -o pipefail; cargo test -p slicer-runtime --test unit -- dag_validation_tdd:: path_ordering_tdd:: --skip overhang_classifier_manifest_dag_validation_tdd:: 2>&1 | tee target/test-output.log`
- `set -o pipefail; cargo test -p slicer-runtime --test contract -- dispatch_prepass_harvest_tdd:: dispatch_pathopt_tdd:: dispatch_config_tdd:: dispatch_support_output_tdd:: native_dispatch_parity_seam_tdd:: 2>&1 | tee target/test-output.log`
- `set -o pipefail; cargo xtask test -p slicer-runtime --test contract -- guest_fixture_freshness_tdd:: 2>&1 | tee target/test-output.log`
- `set -o pipefail; cargo test -p slicer-runtime --test executor -- finalization_mutation_roundtrip_tdd:: 2>&1 | tee target/test-output.log`
- `set -o pipefail; cargo test -p slicer-runtime --test integration -- medial_axis_failure_observable_tdd:: runtime_wiring_tdd:: wasm_instance_pool_tdd:: 2>&1 | tee target/test-output.log`
- `set -o pipefail; cargo test -p slicer-runtime --test e2e -- cube_painted_overrides_e2e_tdd:: painted_fixture_parity_tdd:: acceptance_gate_gaps_tdd:: slicer_report_html_tdd:: threemf_fixture_e2e_tdd:: 2>&1 | tee target/test-output.log`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality --report crates/slicer-runtime` (0 unwaived findings)

## Docs impact

none: the edits are test-only and change no IR, WIT, scheduler, manifest, host-service or SDK contract. The census JSON and the §7 row are in-scope artifacts, checked by AC-8 and AC-9. docs/22 §2.4 still names the `dag_validation_tdd.rs` literal report as its example; refreshing it belongs to the final wave (row #28).

## Open questions

- RESOLVED (FWD closure) — `support_enforcer_emits_paint_regions_from_disk` / `support_blocker_emits_paint_regions_from_disk` assert the emitted annotations on new fixtures. See Deviations, "FWD closure".
- RESOLVED (FWD closure) — untagged module output is parity-equal across the two dispatch legs; the native leg mirrors the wasm drain's origin resolution. See Deviations, "FWD closure".
- RESOLVED (FWD closure) — the `GUESTS` roster is derived from `cargo xtask build-guests --list`. See Deviations, "FWD closure".
- RESOLVED (FWD closure) — the serialized-pool overlap is merged into `serialized_pools_only_ever_hand_out_slot_zero`. See Deviations, "FWD closure".
- RESOLVED: `path_optimization_receives_real_perimeter_regions` measured exactly `regions=4` and `entities=8` on the seeded four-region / two-wall perimeter, so the pin stands with its derivation comment (4 regions x 2 wall loops). The test distinguishes 4 regions from 1 by asserting the literal counts.
- RESOLVED: the benchy cases in `slice_end_to_end_tdd.rs` are not skips. Every benchy fixture is loaded through `assert_path_exists`, so there is no skip and no fixture decision to make.
- DONE (re-ground): confirmed at `e864a1c8`; the packet-16 follow-up already converted some of this packet's skips to hard asserts. `threemf_fixture_e2e_tdd.rs` now has `require_fixture` in place of `skip_if_missing`, `region_map_for_fixture` returns `RegionMapIR`, and both content-conditional branches are asserts (both ran; neither had been skipping). The skips in `dispatch_config_tdd.rs`, `dispatch_prepass_harvest_tdd.rs` and the benchy cases in `slice_end_to_end_tdd.rs` are asserts too. AC-3's "`rg -c 'SKIP:'` prints `2`" no longer holds. Packet 16 did not touch `dispatch_pathopt_tdd.rs`; this packet converted its two remaining `load_path_optimization_default` skips to hard asserts.

## Deviations

### Re-grounding at `e864a1c8` (before any edit)

Rows already satisfied at this tree, verified rather than re-edited:

- `layer_slice_tdd.rs` (RESOLVED) — both wedge tests assert `path.is_file()`; no early return.
- `threemf_fixture_e2e_tdd.rs` (the #24 `[FWD]`) — `require_fixture(&Path)` asserts every fixture is committed, `region_map_for_fixture` returns `RegionMapIR` (no `Option`), and no `skip_if_missing` remains. Step 6 became verify-only.
- `dispatch_config_tdd.rs` / `dispatch_prepass_harvest_tdd.rs` — no `SKIP:` and no silent `return` remained. The only live silent skips were the two `load_path_optimization_default` sites in `dispatch_pathopt_tdd.rs`.
- `dispatch_support_output_tdd.rs` — the 3-region input already existed; only the assertions were weak.

Every edited file's static `#[test]` count matched the packet's "before" table (`guest_fixture_freshness` 4, `acceptance_gate_gaps` 9, `threemf_fixture_e2e` 20, all others at HEAD).

### Baseline

- `git rev-parse HEAD` = `e864a1c8daa3e3b9642286a72193689b50d197ef`; `git status --short` empty.
- `cargo xtask build-guests --check` exit 0 (fresh) before and after the edits; `cargo build -p pnp-cli` run before the cached-CLI assertions.
- Before/after rosters: `target/tqr26-{lib,unit,contract,executor,integration,e2e}-{before,after}.list` (149 / 87 / 309->308 / 243 / 379 / 185).
- Host Windows, dev profile, default features, shared `target/`. Deterministic fixtures and no environment-dependent tolerances were introduced.

### Packet defects corrected (criteria no test binary could satisfy)

1. **AC-8 "21 targets".** The committed `slicer-runtime` census key has **22** targets and the array regenerated from `cargo metadata --no-deps --format-version 1` equals it exactly (the four `property_*` entries carry `"property_testing"`); `git diff --stat docs/specs/test-quality-remediation-census.json` is empty. Same defect #25 recorded. Corrected in AC-8.
2. **AC-3 "`rg -c 'SKIP:'` prints 2".** Measured **0**. Packet 16 had already replaced both content-conditional `SKIP:` branches with always-run `DIAGNOSTIC:` counters plus a no-D14-violation assertion, which is stronger than a skip, so those branches are no longer skips at all. Corrected in AC-3. The `[FWD]` on the two tests (they assert no D14 violation, not emitted paint regions) stands.
3. **AC-1 EMISSION row 3 — `0..outcome.layer_count` is not the layer bound.** `SliceOutcome.layer_count` is the best-effort G-code marker proxy `count_layer_change_markers` (`crates/slicer-runtime/src/run.rs`), whose `"; layer"` prefix also matches the CONFIG_BLOCK's `; layer_change_gcode` and `; layer_height` lines. Measured on the 10x10x1 mm cube: `layer_count` **7** for **5** announced layers. Corrected criterion: the bound is the run's own `PerLayer` `phase_start.layer_count` (produced by the pipeline, not constructed by the test), asserted as sorted equality `layer_indices == 0..n` for both `LayerStart` and `LayerComplete` (a gap, a duplicate, or an extra index fails), plus `outcome.layer_count >= announced_layers`. This is stronger than the original wording, not weaker. `progress_events: true` is required for the per-phase/per-layer adapter to be attached while a collector is supplied; it is the documented `pnp_cli slice` default (`SliceRunOptions::progress_events` doc comment; `crates/pnp-cli/src/main.rs` sets `progress_events: !no_progress_events`).
4. **AC-1 EMISSION row 4 — "exactly one Warn message" is unsatisfiable.** `opening_ex(polygons, nozzle_diameter / 3)` rounds the square body's four corners, so `clip_polygons(..., Difference)` returns the 0.22 mm protrusion **plus four corner slivers**: five separate `medial_axis` calls, all five past `i32::MAX`, so the thin-wall branch logs five `medial-axis-failed` Warns (`actual_max` 2199950000 / 2199950781 / 2200001100 / 2200050000 twice, vs `i32_max` 2147483647; gap-fill failures 0). Corrected criterion: pin the count at **5** with that derivation (pinned, not bounded) and assert **every** message is `Warn` and carries all four required tokens, so no message escapes the check.
5. **AC-2 native parity fixture.** `run_pair()` fed both legs the guest's *untagged* push. Measured divergence: the wasm leg tags the path from `HostExecutionContext::current_slice_region` (`object_id "parity-object"`, no raft region), while the native leg's `InfillOutputBuilder` has no fallback (`object_id ""`) and `OriginBucket::new` mints a synthetic empty `InfillRaftRegion` (`crates/slicer-wasm-host/src/marshal/out.rs`). The fixture now drives the guest's tagged-origin path (`custom_paint_case = "control"`), which is the parity surface `crates/slicer-wasm-host/tests/contract/custom_paint_guest_output_fatal_tdd.rs` already pins across both legs, and the full-`LayerStageCommit` equality is retained. The untagged fallback divergence is recorded as `[FWD]` in Open questions and needs a production decision; this packet changed no production code.

### AC-N2 counterfactual (reverted)

With `drop(first)` moved above the `Started` wait, the test fails on the 100 ms no-lease window:

```
thread 'wasm_instance_pool_tdd::serialized_pools_block_other_leasers_until_release' panicked at crates\slicer-runtime\tests\integration\wasm_instance_pool_tdd.rs:195:5:
second acquire should remain blocked while the only serialized slot is leased
test result: FAILED. 0 passed; 1 failed
```

Log: `target/tqr26-acn2-counterfactual.log`. The green file was restored byte-identically (`cmp` identical; no `COUNTERFACTUAL` marker survives) and re-ran 7/7.

### Measured evidence

- EMISSION: painted region maps 625 entries in both runs; 500 carry a `("material", _)` chain and all 500 resolve `wall_loops == 5`; the baseline map has 0 at 5. Seam plan 550 entries, 2 on the first model layer, minimum XY distance 0.035214417 mm to the emitted outer-wall start. Event histogram: one `PhaseStart`/`PhaseComplete` per phase, 5 `LayerStart` and 5 `LayerComplete` at indices 0..4, one `SliceStats`, one `SliceComplete` and it is last. `medial-axis-failed` 5, all thin-wall Warns with `CoordinateOverflow`.
- DISPATCH: `regions=4` and `entities=8` with exactly one marker in `path_optimization_receives_real_perimeter_regions`; `a.len() == 1` in the deterministic test; `ordered_entities` covers `obj-0/0`, `obj-1/1`, `obj-2/2`. Tier counts 4 / 15 / 4 / 1 over 24 manifests, with `Layer::PaintRegionAnnotation` asserted as exactly one host-injected stage.
- ACCOUNTING: allocator `{30,30,30}` then `{50,100,100}`, and 0 / `total_alloc == 64` for the disabled/enabled 64-byte `Layout` pair; module timer `inner = 36.4032 ms <= elapsed_ms = 36 <= outer = 36.7284 ms`; report layer `33,306,600 <= 33,316,500 <= 33,345,400 ns`; pool `blocked 104.4 ms`, `unblock 121 us`, `slot 0`, `released = true`.

### Roster and census

- Before/after `-- --list` diff: `contract` loses `guest_fixture_freshness_tdd::guest_components_are_not_stale` (retirement) and renames `native_dispatch_parity_seam_tdd::native_dispatch_matches_wasm_structurally` -> `native_dispatch_matches_wasm_content`; `e2e` renames `cube_painted_overrides_e2e_tdd::paint_config_override_parses_cleanly_on_the_live_path` -> `paint_config_override_changes_painted_region_wall_loops` and `slicer_report_html_tdd::collector_layer_duration_is_non_zero_after_busy_work` -> `collector_layer_duration_is_bounded_by_independent_stopwatches`. `lib`, `unit`, `executor`, `integration` are byte-identical. No test target added or removed (22 test targets, unchanged).
- Census: regenerated `slicer-runtime` array equals the committed array (22 / 22, `required` lists included); `git diff --stat docs/specs/test-quality-remediation-census.json` is empty.

### Gates

`cargo build --workspace` PASS; `cargo check --workspace --all-targets` PASS; `cargo clippy --workspace --all-targets -- -D warnings` PASS; `cargo xtask check-literals` PASS (0 violations, 205 watched types); `cargo xtask check-fmt` PASS (70 packages clean); `cargo xtask check-test-quality --report crates/slicer-runtime` 0 findings; `cargo xtask build-guests --check` exit 0.

### Review round 1 (independent packet review) — changes made

The first full review returned CHANGES REQUESTED. Each finding and its resolution:

- **H1 (required-event test could pass vacuously).** The layer bound came from the same event stream under test, so a run announcing 0 layers would satisfy the index-coverage equalities. Added an independent pin: `announced_layers == 5` (1.0 mm fixture at 0.2 mm layers), alongside the existing coverage equality and `outcome.layer_count >= announced_layers`.
- **M4 (fixture geometry inconsistent).** `cube_mesh` built a 10 mm-tall mesh but pinned `world_z_extent` to `[0, 1]`. Replaced `cube(origin, extent)` with `block(origin, xy_extent, z_extent)` and the fixture now builds a real 10 x 10 x 1.0 mm block, so the mesh and the world-Z extent agree.
- **H2 (parity test retargeted away from the divergence).** Kept the tagged-origin fixture (that is the production shape: every core module that emits per-region output calls `begin_region`), and strengthened the precondition to pin the exact committed content (one region, `object_id "parity-object"`, `region_id 0`, non-empty chain, one two-point sparse-infill path at the region z), so the full-commit equality is not two empty payloads. Corrected the assertion message, which still described the untagged-fallback failure this fixture cannot produce.
- **H3 (false ledger claim).** Added the untagged-leg divergence as a top-level `[FWD]` in Open questions, naming both legs' measured output and the production decision it needs. The Deviations sentence now matches the packet.
- **M1 (self-referential pass inventory).** Narrowed the waiver and the comment to what the test actually protects: a new variant is a compile error, and a duplicated or skipped number in this mapping fails `1..=14`. A doc-comment-only renumber is not detected, and the waiver says so instead of claiming "a renumbering is a test failure".
- **M2 (degenerate per-region multiset).** The seeded slice now varies its polygon counts 1 / 2 / 3, `SlicePostProcess` is asserted to preserve all three identities, and the support stage is asserted two ways: the committed `SupportEntry` set must carry the three source `(object_id, region_id)` identities, and each path's first-point `x` must equal the polygon count of the slice the stage actually consumed. (Measured: `Layer::SlicePostProcess` re-emits one polygon per region, so the downstream counts are normalised; the identity assertion is what a "three paths for one region" guest would fail.)
- **M3 (five-count derivation unproven).** Added a pin that the thin protrusion's own coordinate (`shift + 1100` units, i.e. the 0.22 mm protrusion's right edge) appears among the failed inputs, so the test witnesses the protrusion and not only the body's corner slivers. Corrected "rounds the corners" to "miter-limit-squares".
- **L3 (allocator flag left enabled on panic).** Added a `DisableOnDrop` guard so `ENABLED` is restored on every exit path.
- **L4 (stale remediation text in other files).** Replaced `build-test-guests.sh` with `cargo xtask build-guests` in `tests/executor/anchored_events_roundtrip_tdd.rs` and `tests/executor/macro_finalization_deep_copy_tdd.rs`. One-line message text only; no assertion or test change.
- **L5 (resolved Open questions unmarked).** Marked the `entities=8` conditional FWD RESOLVED (measured exactly 4 regions / 8 entities) and the re-ground FWD DONE.
- **L6 (tier totals not recorded).** Recorded the measured 4 / 15 / 4 / 1 totals in a comment next to the builder call; the expected sets remain manifest-derived.

Post-fix verification: contract 54, unit 18, lib 19, e2e 39, integration 15, executor 3, contract freshness 3, and the four AC-1 `--exact` runs each 1; `dispatch_support_output_tdd::` 4, `anchored_events_roundtrip_tdd::` 7, `macro_finalization_deep_copy_tdd::` 3; `check-test-quality --report crates/slicer-runtime` 0 findings (the narrowed waiver still parses).

### Review round 2 (post-fix review) — notes cleared

The second full review returned APPROVED WITH NOTES (no critical/high/medium findings remain). Its four Low notes are cleared on the final tree:

- **L-a (Open questions wording).** The block is rewritten: the threemf item no longer claims "skips stay" (packet 16 made both branches run and assert), the orphan sentence and the duplicated threemf bullet are gone, the benchy item is recorded as RESOLVED, and the untagged-parity `[FWD]` stands as its own item.
- **L-b (decorative support-shape step).** The test now pins the post-process stage's actual re-emit: the seeded 1/2/3 counts are asserted as a precondition, the post-processed slice is asserted to carry exactly one polygon per region, and `assert_ne!` pins that the re-emitted counts differ from the seeded ones. The downstream `x` assertion is therefore against production output, and the unused `expected_x` sort is gone.
- **L-c (stale disposition-row wording).** The dag row no longer claims "a renumbering is a test failure" (it names the duplicate/skip case and the doc-only gap) and the medial-axis row says "miter-limit corner cascade", matching the fixed waiver and comment.
- **Info (third stale message).** `tests/executor/support_anchored_reach_tdd.rs` now names `cargo xtask build-guests`; `rg -n 'build-test-guests' crates/ --glob '*.rs'` has no match.

### Review round 3 (final closure review) — notes cleared

APPROVED WITH NOTES with three Low/Info notes, all cleared: the redundant `assert_ne!` in the support-shape test is removed (it followed two equalities and could never fail) and its meaning folded into the `[1,1,1]` post-process pin; the `## Scope` "Out" bullet no longer calls the threemf branches skips; and the re-ground item now states that packet 16 did not touch `dispatch_pathopt_tdd.rs` while this packet converted its two remaining skips.

### FWD closure (post-commit follow-up)

The four `[FWD]` items left open at commit time are closed.

- **Untagged native/wasm parity (production).** Measured cause: the wasm macro glue adapts every region view up front (`__slicer_adapt_slice_regions` / `__slicer_adapt_perimeter_regions` in `slicer-macros`), each accessor `touch_*`es the host, so an untagged push resolves to the last adapted view; the drain (`__slicer_drain_infill` / `_perimeter` / `_support`) replays pushes category by category and `set-current-origin` is sticky, so an untagged push after a tagged one in DRAIN order inherits it. The native leg had neither. `native_untagged_origin_fallback` (stage → adapted view list → last view) and `resolve_{infill,perimeter,support}_origins` (sticky drain-order walk; an empty `set_infill_areas` call is skipped as the drain skips it) in `crates/slicer-wasm-host/src/marshal/native.rs` now reproduce both rules; `crates/slicer-wasm-host/src/dispatch.rs` passes the fallback from the request it ran. `commit_native_layer_response_with_authored` gained an `untagged_fallback` parameter; the request-less `commit_native_layer_response` passes `None`. Evidence: `native_dispatch_parity_seam_tdd::native_dispatch_matches_wasm_content_for_untagged_push` (two-region slice; wasm commits region 1 of `parity-object`, full-commit equality) passes, and with the dispatcher passing `None` it fails with native `object_id ""` (`target/tqr-fwd-untagged-counterfactual.log`); `marshal::native::untagged_origin_tests` (5) pin the stage mapping and drain order with literal expectations.
- **threemf modifier fixtures.** Measured: `bridge_support_enforcers.3mf`'s enforcers (a cone and two small cylinders) sit under the bridge span and never contain a contour-edge midpoint, so 0 annotated layers is correct for that geometry; the blocker test also sliced `objects.first()`, the enforcer-bearing object. New fixtures `resources/cube_support_enforcer_modifier.3mf` and `resources/cube_support_blocker_modifier.3mf` are `cube_cilindrical_modifier.3mf` with only the modifier part's `subtype` changed (parameter-modifier keys dropped). Both tests share `assert_modifier_volume_annotations`: one region per layer with an empty chain (D14), and the annotation vector equals an analytic oracle (edge midpoint inside the cylinder's bounding-box circle, every midpoint at least 2 mm from the wall) on five layers, with exactly two marked edges.
- **`GUESTS` roster.** `guest_fixture_freshness_tdd` derives its roster from `cargo xtask build-guests --list` (the freshness gate's own `discover_guests`), 68 guests across core modules and test guests, and asserts both trees are present. The suite ran in 4.96 s.
- **Serialized-pool overlap.** `acceptance_gate_gaps_tdd::serialized_pool_only_ever_returns_slot_zero_under_repeated_acquisition` is retired; its `InstancePoolMode::Serialized` check and 16-cycle loop moved into `wasm_instance_pool_tdd::serialized_pools_only_ever_hand_out_slot_zero`.
