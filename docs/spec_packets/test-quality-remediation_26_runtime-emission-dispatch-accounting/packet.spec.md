---
packet: test-quality-remediation_26_runtime-emission-dispatch-accounting
status: draft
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
  - The content-conditional skips in `threemf_fixture_e2e_tdd.rs` (`support_enforcer_emits_paint_regions_from_disk`, `support_blocker_emits_paint_regions_from_disk`) and the benchy skip in `slice_end_to_end_tdd.rs`. These go to the final wave (Open questions).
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
| EMISSION `required_event_set_is_present_for_a_minimal_run` (`tests/e2e/acceptance_gate_gaps_tdd.rs`) | FIX (real events) | Drive `run_slice_with_collector` on a closed 10×10×1 mm cube with an `Arc<Mutex<SliceEventCollector>>`. Required set (docs/09 §Required events; docs/12 §Operability):<br>• exactly one `PhaseStart` and one `PhaseComplete` for each of `Validation`, `Prepass`, `PerLayer`, `Postpass`;<br>• for each layer index in `0..outcome.layer_count`, exactly one `LayerStart` and one `LayerComplete` with that `layer_index`;<br>• exactly one `SliceComplete`, and it is the last event.<br>Remove the `ts`/`sid` helpers if they become unused. Also delete the empty "Modifier resolution precedence + determinism" section header (PRECEDENCE was RESOLVED by row #25). | itself |
| EMISSION `medial_axis_err_produces_warn_log` (`tests/integration/medial_axis_failure_observable_tdd.rs`) | FIX (real failure) | Delete the test's own `host::log_warn` call. Run `ClassicPerimeters::run_perimeters` with the `no_spurious_diagnostics_on_happy_path` config on `make_thin_protrusion_region`'s polygon, shifted by `+2_200_000_000` units in X. Build it in units, not with `from_mm` on `f32`. The shift puts the protrusion past `i32::MAX`, so `slicer_core::medial_axis::medial_axis` returns `MedialAxisError::CoordinateOverflow`. The module's own `log_warn` (`modules/core-modules/classic-perimeters/src/lib.rs`, thin-wall branch) must produce exactly one Warn message containing `medial-axis-failed`, `region=42`, `fixture=thin_wall` and `CoordinateOverflow`. Update the module doc, which says Err "cannot be triggered". | itself; contrast `no_spurious_diagnostics_on_happy_path` |
| DISPATCH duplicate-key reach (`tests/contract/dispatch_prepass_harvest_tdd.rs`) | FIX | `seam_plan_ir_rejects_duplicate_region_keys`: first commit, to a fresh `Blackboard`, one `SeamPlanIR` whose two entries share the empty-chain key `(0, "obj-A", 1)`. Assert `assert_eq!(err, BlackboardError::DuplicateSeamPlanEntry { region_key })`. Keep the existing two-commit half, with its comment and message corrected to the slot-once rule (`DuplicatePrepassCommit { slot: SeamPlan }`). `seam_plan_ir_rejects_duplicate_region_keys_within_one_ir`: replace the Debug-substring check with exact `DuplicateSeamPlanEntry { region_key }` equality, chain included. | both, unchanged names |
| DISPATCH non-vacuous prepass commits (same file) | FIX | `prepass_seam_planning_commits_seam_plan_ir`: make the skip loud, replace the per-entry loop over the empty-input plan with `assert!(ir.entries.is_empty())` plus the schema-version pin, and drop the `DEBUG` prints. The populated case is owned by `prepass_seam_planning_commits_populated_seam_plan_ir_from_slice_ir`. Make the skips in `layer_planner_default_macro_path_emits_real_proposals` and `layer_planner_default_macro_path_is_deterministic` loud. | unchanged names |
| DISPATCH pathopt ordered/identity (`tests/contract/dispatch_pathopt_tdd.rs`, `tests/contract/dispatch_config_tdd.rs`) | FIX | Make the `load_path_optimization_default` / `PATH_OPT_DEFAULT_PATH` skips loud (2 sites + 1 site). The two tests below inherit the seeding and marker config of `path_optimization_dispatch_emits_per_layer_marker` (a seeded `PerimeterIR` and `path_optimization_emit_layer_markers = true` in the region-map config).<br>• `path_optimization_dispatch_is_deterministic`: assert `a.len() == 1` before comparing.<br>• `path_optimization_receives_real_perimeter_regions`: assert exactly one `Comment` containing `regions=4` and `entities=8` (4 regions × 2 walls, by the marker test's 1 wall → `entities=1` rule).<br>• `path_optimization_deterministic_across_repeated_runs`: assert that `results[0][0].ordered_entities` is non-empty and that its `(object_id, region_id)` sequence covers the 3 seeded regions.<br>• `path_optimization_emit_layer_markers_false_suppresses_output`: seed the same perimeter, so that suppression is observed on an input that emits a marker when the flag is true. | unchanged names |
| DISPATCH per-region shape (`tests/contract/dispatch_support_output_tdd.rs`) | FIX | `slice_postprocess_downstream_propagation_preserves_per_region_shape`. After `Layer::SlicePostProcess`, the arena slice has 3 regions whose `(object_id, region_id)` list equals the input's. After `Layer::SupportPostProcess`, the `SupportIR` holds exactly 3 paths in total. The test guest pushes one path per region with `x = polygons().len()` and `z = region.z()` (`crates/slicer-wasm-host/test-guests/dispatch-layer-support-postprocess-guest/src/lib.rs`), so the multiset of first-point `x` equals the regions' polygon counts and every `z == 0.2`. | itself |
| DISPATCH native parity content (`tests/contract/native_dispatch_parity_seam_tdd.rs`) | FIX | Assert a non-empty precondition (at least 1 region with at least 1 `sparse_infill` path), then `assert_eq!(wasm, native)` on the full `LayerStageCommit` (`PartialEq`, `crates/slicer-ir/src/stage_io.rs`). `native_dispatch_without_component`: assert `run_native_only() == run_pair().0`. | rename `native_dispatch_matches_wasm_structurally` → `native_dispatch_matches_wasm_content`; `native_dispatch_without_component` unchanged |
| DISPATCH `dag_validation_tdd.rs` | FIX | (a) Delete `collect_dispatch_audit`: its dispatch always fails with `MissingComponent`, and its fallback injects the reads under test. Build the `ModuleAccessAudit` literally, with the same paths and a comment saying it is input to `validate_startup_dag`. Keep every existing `UndeclaredAccess` / cross-stage assertion. (b) `report_contract_exposes_all_fourteen_documented_validation_passes`: replace `passes.len() == 14` with an exhaustive, wildcard-free `match` that maps each `DagValidationPass` variant to its documented "Pass N" number (`crates/slicer-scheduler/src/validation.rs` doc comments). Assert that the mapped numbers are exactly `1..=14`. A new variant is then a compile error, and a renumbering is a test failure. Waive it as a documented pass-count pin. | unchanged names |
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
- **AC-3** No silent skips remain in the touched files. `rg -n 'SKIP:' crates/slicer-runtime/tests/contract/dispatch_prepass_harvest_tdd.rs crates/slicer-runtime/tests/contract/dispatch_pathopt_tdd.rs crates/slicer-runtime/tests/contract/dispatch_config_tdd.rs` has no match. In `crates/slicer-runtime/tests/e2e/threemf_fixture_e2e_tdd.rs`, `rg -n 'skip_if_missing|Option<RegionMapIR>'` has no match, and `rg -c 'SKIP:'` prints `2` (the two out-of-scope content-conditional skips). `cargo test -p slicer-runtime --test e2e -- threemf_fixture_e2e_tdd::` reports `20 passed`.
- **AC-4** ACCOUNTING. `cargo test -p slicer-runtime --lib -- report::allocator::tests:: progress_instrumentation::tests::` reports `19 passed`. `cargo test -p slicer-runtime --test e2e -- slicer_report_html_tdd::` reports `7 passed`. `cargo test -p slicer-runtime --test integration -- wasm_instance_pool_tdd::` reports `7 passed`.
- **AC-N2** Pool counterfactual. Temporarily move `drop(first)` before the `Started` wait. This simulates a pool that does not hold the slot. `serialized_pools_block_other_leasers_until_release` must then fail, either on the 100 ms no-lease window or on the `(0, true)` assertion. Record the failure line in `## Deviations` and revert. The committed tree carries no counterfactual.
- **AC-5** FRESH. `cargo xtask test -p slicer-runtime --test contract -- guest_fixture_freshness_tdd::` reports `3 passed`. This requires fresh guests, so Verification's `--check` comes first. `rg -n 'build-test-guests\.sh|fn guest_components_are_not_stale' crates/slicer-runtime/tests/contract/guest_fixture_freshness_tdd.rs crates/slicer-runtime/tests/executor/finalization_mutation_roundtrip_tdd.rs` has no match.
- **AC-6** Drain-back. `cargo test -p slicer-runtime --test executor -- finalization_mutation_roundtrip_tdd::` reports `3 passed`. `rg -n 'read_to_string' crates/slicer-runtime/tests/executor/finalization_mutation_roundtrip_tdd.rs` has no match.
- **AC-7** KEEP-review markers: `rg -c 'KEEP-review \(runtime-emission-dispatch-accounting\)' crates/slicer-runtime/tests/contract/guest_fixture_freshness_tdd.rs` prints `2`.
- **AC-8** Census unchanged and consistent. The regenerated `slicer-runtime` array equals the committed array (21 targets; `property_*` carry `"property_testing"`). `git diff --stat docs/specs/test-quality-remediation-census.json` is empty after the refresh.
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

- [FWD] Content-conditional skips stay, and go to the final wave:
  - `threemf_fixture_e2e_tdd::support_enforcer_emits_paint_regions_from_disk` ("fixture has no support_enforcer modifier volumes").
  - `support_blocker_emits_paint_regions_from_disk` ("no resources/*.3mf carries a support_blocker modifier volume"). It may be permanently skipped; Step 0 records whether its `SKIP:` line prints under `--nocapture`.
  - The benchy skip in `slice_end_to_end_tdd.rs`.

  Each needs a fixture decision, not a test edit.
- [FWD] The `GUESTS` roster in `guest_fixture_freshness_tdd.rs` is hand-maintained (docs/22 §2.4) and covers 8 of the test guests. Deriving it from `crates/slicer-wasm-host/test-guests/*/Cargo.toml` is a final-wave candidate.
- [FWD] `serialized_pool_only_ever_returns_slot_zero_under_repeated_acquisition` (`tests/e2e/acceptance_gate_gaps_tdd.rs`) overlaps `serialized_pools_only_ever_hand_out_slot_zero` (`tests/integration/wasm_instance_pool_tdd.rs`). This packet makes no census change for it; a merge is a final-wave call.
- [FWD] If the measured `entities=` count in `path_optimization_receives_real_perimeter_regions` differs from `8` because `ir_builders::perimeter_ir` builds walls differently, pin the measured value with a derivation comment and record it. The test must still distinguish 4 regions from 1.
- [FWD] Re-ground before implementing: the packet-16 follow-up already converted some of this packet's skips to hard asserts. `threemf_fixture_e2e_tdd.rs` now has `require_fixture` in place of `skip_if_missing`, `region_map_for_fixture` returns `RegionMapIR`, and both content-conditional skips are asserts (both ran; neither had been skipping). The skips in `dispatch_config_tdd.rs`, `dispatch_prepass_harvest_tdd.rs` and the benchy skip in `slice_end_to_end_tdd.rs` are asserts too. AC-3's "`rg -c 'SKIP:'` prints `2`" no longer holds. `dispatch_pathopt_tdd.rs` was not touched.
- [FWD] `support_enforcer_emits_paint_regions_from_disk` and `support_blocker_emits_paint_regions_from_disk` (`crates/slicer-runtime/tests/e2e/threemf_fixture_e2e_tdd.rs`) each logged 0 layers with populated `segment_annotations` and passed: their names claim emitted paint regions that nothing asserts.

## Deviations
