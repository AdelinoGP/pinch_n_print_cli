# Implementation Plan: runtime-registration-and-merges

All edits are test-only. Every test command runs under `set -o pipefail` and tees to `target/test-output.log`. Read results from the log; never re-run a test to see more of its output. Copy each roster to its own file before the next run overwrites the log. Paths are under `crates/slicer-runtime/` unless they are given in full. The disposition table in `packet.spec.md` is the authority for each change and its survivor.

## Step 0: Preconditions and before-rosters

- Objective: establish fresh guests and a fresh `pnp_cli`, then capture the discovery baseline.
- Surface: none (read-only).
- Actions:
  - Run `cargo xtask build-guests --check` and judge it by exit code. On exit 1, run `cargo xtask build-guests` and re-check. On exit 3, stop.
  - Run `cargo build -p pnp-cli`.
  - For each roster `B` in `lib unit contract executor integration e2e support_family_routing arachne_parity_round2`, run `cargo test -p slicer-runtime <--lib | --test B> -- --list 2>&1 | tee target/test-output.log`, then `cp target/test-output.log target/tqr24-B-before.list`.
  - Record `git rev-parse HEAD`, `git status --short` and the before `#[test]` count (`grep -c '#\[test\]'`) of every file named in the spec's delta list.
- Verify: each `target/tqr24-*-before.list` exists and is non-empty.
- Done when: the baseline is recorded in a scratch note that later goes into `## Deviations`.

## Step 1: REG — single registration

- Surface: in `Cargo.toml`, delete the `[[test]] name = "support_family_routing"` stanza and nothing else. Keep `mod support_family_routing;` in `tests/integration/main.rs`. In `tests/integration/support_family_routing.rs`, add a `// KEEP-review (runtime-reg-merges):` marker above `cross_family_body_overlap`. It names the same-object, same-layer scope it pins and the two-object owner `different_objects_choosing_different_families_both_survive_xy_overlap` (`crates/slicer-wasm-host/tests/unit/support_cross_family_scope_tdd.rs`).
- Verify: `cargo test -p slicer-runtime --test integration -- support_family_routing:: 2>&1 | tee target/test-output.log` shows 8 passed. `cargo test -p slicer-runtime --test support_family_routing` fails with `no test target named`. `cargo test -p slicer-wasm-host --test unit -- --exact support_cross_family_scope_tdd::different_objects_choosing_different_families_both_survive_xy_overlap 2>&1 | tee target/test-output.log` shows 1 passed.
- Done when: AC-1, AC-N1 and AC-2 hold.

## Step 2: RETIRE rows

- Surface:
  - `tests/unit/slice_run_options_default_tdd.rs`: delete `default_supports_field_remainder_initialization`.
  - `src/layer_executor.rs` `mod tests`: delete `test_layer_stage_output_equality` and its `use slicer_ir::LayerStageOutput;` line.
  - `src/instrumentation.rs`: delete the final `#[cfg(test)] mod tests`, which contains only `noop_instrumentation_compiles_and_runs`. The other `#[cfg(test)]` modules stay.
  - `tests/e2e/slice_end_to_end_tdd.rs`: delete `no_un_routed_prepass_modules_remain` and its doc comment.
  - Delete `tests/contract/paint_region_transport_widening_tdd.rs` and its `mod paint_region_transport_widening_tdd;` line in `tests/contract/main.rs`.
- Verify: `cargo test -p slicer-runtime --lib 2>&1 | tee target/test-output.log` passes. `cargo test -p slicer-runtime --test unit -- --exact slice_run_options_default_tdd::default_is_a_quiet_empty_baseline 2>&1 | tee target/test-output.log` shows 1 passed. `cargo check -p slicer-runtime --all-targets` is clean, with no unused-import warnings.
- Done when: the five names are gone and the tree compiles.

## Step 3: DUP-RUNTIME merges

Do each sub-step as a retire-plus-union edit. A sub-step is done when its survivor passes with `--exact`. The filter is `<mod>::<fn>` in the bucket named.

- 3a dispatch (`contract`): delete `missing_component_is_fatal` from `tests/contract/dispatch_protocol_tdd.rs`. In `tests/contract/dispatch_missing_component_tdd.rs` `missing_component_is_fatal_for_all_five_stages`, set the `Layer::Infill` layer to `GlobalLayer { index: 0, z: 0.2, ..Default::default() }`. Verify `--test contract -- --exact dispatch_missing_component_tdd::missing_component_is_fatal_for_all_five_stages`.
- 3b config-view (`contract`): in `tests/contract/config_view_binding_tdd.rs`, delete `main_production_entry_path_routes_through_build_live_execution_plan`. Fold `bind_module_config_view_hides_undeclared_keys_entirely` into `bind_module_config_view_exposes_only_declared_keys` (both module fixtures, all assertions). Fold `build_live_execution_plan_filters_every_module_config_view_through_bind_helper` into `build_live_execution_plan_never_exposes_undeclared_keys_to_compiled_modules` (the two-key module plus `get_float("density") == Some(0.25)`). Move any helper or import left unused. Verify both survivors, plus `config_view_encapsulation_source_tdd::main_production_entry_path_uses_bind_module_config_view`.
- 3c version pin (`integration`): in `tests/integration/progress_events_tdd.rs`, delete `event_schema_version_matches_documented_version_table`. Verify `cargo test -p slicer-runtime --lib -- baseline_schema_version_matches_documented_version_table`, which must report 1 passed and not 0.
- 3d cube (`executor`): delete `cube_4color_full_pipeline_no_panic` and `cube_fuzzy_painted_full_pipeline_no_panic`. Move each one's `slice_mesh_ex(&object_mesh, &[12.5])` non-empty precondition into `cube_4color_all_50_layers_have_layer_map_entries` and `cube_fuzzy_painted_all_50_layers_have_map_entries`. Clone the `ObjectMesh` before the mesh moves into `Arc`. Verify both with `--exact`.
- 3e diagnostic (`integration`): delete `out_of_range_code_is_captured`. Add to the doc comment of `support_geometry_diagnostic_round_trips` that its `code == 99` assertion also covers AC-N2 (no host code-range enforcement). Verify `--exact prepass_diagnostic_roundtrip_tdd::support_geometry_diagnostic_round_trips`.
- 3f header/skirt (`integration`): delete `rejects_layer_count_drift` and `rejects_missing_sentinel_block` from `tests/integration/gcode_header_thumbnail_config_blocks_tdd.rs`, and `rejects_no_skirt_when_required` from `tests/integration/gcode_skirt_brim_emission_tdd.rs`. Verify `header_layer_count_matches_sliced`, `block_ordering_header_before_body_config_after` and `skirt_disabled_emits_nothing` with `--exact`.
- 3g default-slice (`e2e`, `tests/e2e/slice_end_to_end_tdd.rs`): delete `slice_e2e_module_discovery_runs_on_live_path`, `slice_mvp_run_succeeds_and_writes_output`, `slice_mvp_no_canonical_placeholder_regression`, `slice_mvp_content_is_deterministic`, `wedge_gcode_contains_exact_bridge_infill_marker`, `wedge_default_emits_retract_commands` and `wedge_default_emits_unretract_commands`. Before the equality assertion in `wedge_default_retract_unretract_counts_are_equal`, add `retract_count > 0` and `unretract_count > 0` assertions carrying the deleted tests' messages. Fix comments that point at deleted tests. Verify `cargo test -p slicer-runtime --test e2e -- slice_end_to_end_tdd:: 2>&1 | tee target/test-output.log`.
- 3h 3MF (`e2e`, `tests/e2e/threemf_fixture_e2e_tdd.rs`): delete `support_blocker_config_delta_not_stamped`. In `support_enforcer_config_delta_not_stamped`, load the mesh with `crate::common::model_cache::cached_load_model`. Take the enforcer object id from `mesh_ir.objects[0]` (obj4) and the blocker object id from `mesh_ir.objects[1]` (obj5). Assert that `region_map.entries` has at least one key whose `object_id` matches each of them. Then assert that no key for either object carries `extensions["extruder"]`. Do the `mesh_ir` load after the existing `region_map_for_fixture` skip guard. Change the message to name both the support_enforcer and support_blocker kinds. Because this touches the message, cite the canonical code as `PrintApply.cpp` plus its function name, with no line numbers (OrcaSlicer citation rule). Replace the blocker test's "kept separate" comment with a note saying the merged test now checks each object separately. If either per-object presence assertion fails, stop and record a deviation. Do not drop it. Verify with `--exact`.
- Done when: all survivors pass, and `cargo check -p slicer-runtime --all-targets` is clean.

## Step 4: REVIEW verdicts

- Surface:
  - `tests/integration/progress_events_tdd.rs`: delete `helper_constructors_produce_correct_event_types`. Add markers to the seven `*_event_has_required_fields` tests.
  - `tests/e2e/acceptance_gate_gaps_tdd.rs`: delete `region_key_hash_and_eq_are_deterministic_across_construction_orders`. Touch nothing else in the file, because row #26 owns its remaining edits.
  - `tests/e2e/threemf_fixture_e2e_tdd.rs`: delete `missing_fixture_returns_error`. Reword the module doc in `tests/common/model_cache.rs` so it no longer names that test as its example. Drop `load_model` only if it becomes unused.
  - `tests/integration/pnp_cli_freshness_tdd.rs`: add `equal_mtime_binary_is_not_stale`, which asserts `staleness_reason(Some(t), t) == None`. Add markers to all four tests.
  - `tests/contract/macro_all_worlds_roundtrip_tdd.rs`: in `extrusion_role_custom_payload_roundtrip`, replace the inline IR-to-WIT `match` with `slicer_wasm_host::marshal::leaf::ir_to_wit_extrusion_role`. Merge `paint_semantic_custom_empty_string_roundtrip` into `paint_semantic_custom_payload_roundtrip`, which loops over the payloads `"com.example/texture@1"` and `""`, encodes each with `ir_to_wit_paint_semantic`, and asserts `WitPaintSemantic::Custom(payload)`. Remove the inline WIT-to-IR copy. Correct the doc comments that call the encoder private or the macro's.
  - `tests/contract/modifier_split_subregion_density_tdd.rs` and `tests/executor/modifier_region_split_tdd.rs`: replace the local `const MODIFIER_FOOTPRINT_REGION_ID: u64 = u64::MAX;` with `use slicer_ir::MODIFIER_FOOTPRINT_REGION_ID;`.
  - Markers only:
    - `region_map_cap_exceeded_named_contributor`: the marker also states the insertion-order gap.
    - `native_adapter_tdd` (4 tests).
    - `illegal_label_rejected`: negative control for `canonical_wit_resolves`.
    - The five `*_runner_invokes_*wasm_export` tests in `tests/contract/dispatch_protocol_tdd.rs`.
    - The two tests in `tests/contract/overhang_areas_empty_until_p106_tdd.rs`: also replace the "until packet 106" comments with the guest-glue `SliceRegionView::default()` contract.
    - `slice_e2e_real_pipeline_produces_gcode`, `wedge_mvp_gcode_has_extrusion_moves` and `cli_rejects_top_shell_layers_string` in `tests/e2e/slice_end_to_end_tdd.rs`.
- Verify:
  - `--test integration -- progress_events_tdd:: pnp_cli_freshness_tdd:: region_map_cap_overflow_tdd::`
  - `--test contract -- macro_all_worlds_roundtrip_tdd:: native_adapter_tdd:: wit_single_source_tdd:: dispatch_protocol_tdd:: overhang_areas_empty_until_p106_tdd:: modifier_split_subregion_density_tdd::`
  - `--test executor -- modifier_region_split_tdd::`
  - `--test e2e -- threemf_fixture_e2e_tdd:: acceptance_gate_gaps_tdd::`
  - Every run tees to the log.
- Done when: AC-6, AC-7 and AC-8 hold, apart from the `arachne_parity_round2.rs` count, which Step 5 supplies.

## Step 5: BRITTLE

- Surface:
  - `tests/e2e/run_slice_api_tdd.rs` `run_slice_against_wedge_returns_nonempty_gcode`: delete the `run_rs_path` / `_stale_build_plan` block and its comment.
  - `tests/arachne_parity_round2.rs`:
    - Run each of the four tests with `cargo test -p slicer-runtime --test arachne_parity_round2 -- --exact <name> 2>&1 | tee target/test-output.log`.
    - Record the result and `git log -1 --format=%h -- crates/slicer-runtime/tests/arachne_parity_round2.rs`.
    - If all four pass, reword the module doc's "Three RED parity-gap tests … fails on purpose" lines to describe four green regression locks, keeping the "Do not `#[ignore]`, weaken, or delete" rule.
    - Add a marker to each test either way.
    - Never edit a test body.
  - `no_linker_module_degraded_raw_output`: no edit (RESOLVED).
- Verify: `cargo test -p slicer-runtime --test e2e -- --exact run_slice_api_tdd::run_slice_against_wedge_returns_nonempty_gcode 2>&1 | tee target/test-output.log` shows 1 passed. `git diff -U0 crates/slicer-runtime/tests/arachne_parity_round2.rs` shows only comment lines.
- Done when: AC-5 and AC-9 hold.

## Step 6: After-rosters, census, ledger, gates

- Actions:
  - Repeat Step 0's `-- --list` capture into `target/tqr24-*-after.list`. Expect the `support_family_routing` list to fail as "no test target".
  - Diff each before and after pair. The removed and added names must equal the survivor map exactly: 28 `#[test]` fns removed and 1 added (net −27), plus one fewer binary.
  - Record the before and after `#[test]` count of each edited file, and the before and after runtime target counts from `cargo metadata`.
  - Regenerate only the `slicer-runtime` array of `docs/specs/test-quality-remediation-census.json` from `cargo metadata --no-deps --format-version 1`. Write each test target as `{"target", "required": required-features or []}` in metadata order, with 2-space indent, and leave other keys untouched.
  - Update the `| runtime |` row of the §7 ledger in `docs/specs/test-quality-remediation-plan.md` (the file has unrelated uncommitted edits, so edit only that row). It records:
    - state: `#24 runtime-registration-and-merges done; #25/#26 open`
    - the retired and merged symbols
    - the survivors
    - the validation commands
    - the gaps: the cap-ranking `[FWD]`, the no-linker `paths` pin, and rows #25/#26
  - Append the Step 0 baseline, the Step 5 provenance and the counts to `## Deviations` in `packet.spec.md`.
- Verify:
  - All commands in the spec's Verification section, including `cargo check --workspace --all-targets`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo xtask check-literals` and `cargo xtask check-test-quality --report crates/slicer-runtime` (0 findings).
  - `rg -n '^\| runtime \| .*runtime-registration-and-merges' docs/specs/test-quality-remediation-plan.md`.
  - `rg -c '"target": "support_family_routing"' docs/specs/test-quality-remediation-census.json` prints nothing.
- Done when: AC-3, AC-4, AC-10, AC-11 and AC-12 hold and every gate is green.
