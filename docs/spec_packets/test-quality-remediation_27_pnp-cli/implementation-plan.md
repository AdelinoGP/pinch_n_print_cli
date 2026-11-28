# Implementation Plan: pnp-cli

The edits are test-only. Every test command runs as `set -o pipefail; mkdir -p target; <cmd> 2>&1 | tee target/test-output.log`. Read results from the log; never re-run to see more output. Precondition for Steps 1, 2, 4, 7 and 8: `cargo xtask build-guests --check` exits `0`. On a non-zero exit, stop and report it; do not rebuild unless the operator says so. Do not edit `crates/pnp-cli/src/main.rs`.

Baseline at authoring: `cargo xtask check-test-quality --report crates/pnp-cli` reported 0 findings.

## Step 1: CLI e2e rows through the production entry point

- Objective: make `e2e_with_layers`, `e2e_output_to_file` and `e2e_model_load_error` exercise `pnp_cli slice` (EMISSION, CROSS).
- Surface:
  - `crates/pnp-cli/tests/e2e_integration_tdd.rs` gets a `slice_cli(model, config_json, output) -> std::process::Output` helper built on `assert_cmd::Command::cargo_bin("pnp_cli")`. It passes `--module-dir <ws>/modules/core-modules --no-default-module-paths --no-progress-events` and the `SLICER_MODULE_PATH` env var removed (as in `crates/pnp-cli/tests/integrated_provenance_tdd.rs` `cli`).
  - `e2e_with_layers`: delete `LayerCountEmitter` and `let _ = output`. Use the config `{"layer_height":1.0,"initial_layer_print_height":1.0}` in a `TempDir`. Compute the expected layer count from `load_model(&stl_fixture_path())` vertex Z max minus min (20.0 mm) divided by `1.0`. Assert the exit succeeds and the `;LAYER_CHANGE` line count of the written G-code equals that value.
  - `e2e_output_to_file`: the output path is `<tmp>/nested/deeper/test_output.gcode`. Assert its parent is absent before the run. Assert the exit succeeds, the file is nonempty and contains `;LAYER_CHANGE`, and stdout contains no `;LAYER_CHANGE`. Remove the test-side `std::fs::write`.
  - `e2e_model_load_error`: model `<tmp>/missing.stl` (assert it does not exist first). Assert `status.code() == Some(1)`, stderr contains `error: failed to load model` and `missing.stl`, and `<tmp>/out.gcode` does not exist. `ModelLoadError` stays imported for `e2e_unsupported_format`.
- Verify: `cargo test -p pnp-cli --test e2e_integration_tdd` reports `8 passed`, and `cargo test -p slicer-model-io --test model_loader_tdd -- --exact nonexistent_file_error` reports `1 passed`.
- Done when: AC-1, AC-2 and AC-3 hold. If the AC-1 count differs from 20, record the measured value and the reason under `## Deviations` and do not derive the oracle from pipeline output.

## Step 2: Replace the typed-tap brace counting

- Objective: remove the source-grep evidence from `ordinary_slice_has_no_tap_capture` and keep the test as packet 158's AC-N1 boundary.
- Surface:
  - `crates/pnp-cli/tests/visual_debug_typed_tap_capture_tdd.rs`: delete `function_body` and the `runtime_src` / `run.rs` / `pipeline.rs` / `layer_executor.rs` reads. Keep the `pnp_cli slice --output <tmp>/out.gcode` run. Snapshot every path created under the `TempDir` (a recursive `read_dir` walk, as `snapshot_tree` does in `crates/pnp-cli/tests/support_preview_tdd.rs`). Assert the created set equals exactly `{out.gcode}` and the G-code contains `;LAYER_CHANGE`. Rewrite the test's leading comment to say why: the ordinary entry `run_slice` (`crates/slicer-runtime/src/run.rs`) shares `run_pipeline_until_preparation` with the capture path, so a text check of forwarder bodies proves nothing. The observable contract is that no bundle or PNG is written.
  - Add `// test-quality: determinism pin — typed capture manifest images/executed_stage_ids` above `typed_capture_is_deterministic`.
- Verify: `cargo test -p pnp-cli --test visual_debug_typed_tap_capture_tdd` reports `10 passed`, and `rg -c 'fn function_body' crates/pnp-cli/tests/visual_debug_typed_tap_capture_tdd.rs` exits 1.
- Done when: AC-4 holds.

## Step 3: Controlled default-tier search-path test

- Objective: remove the last ambient tautology in `crates/pnp-cli/tests/module_search_path_tdd.rs`.
- Surface:
  - `missing_platform_defaults_silently_skipped`: use a tempdir `a`. Assert:
    - `assemble_search_roots_with(&[a], None, true) == vec![a]`.
    - `with_defaults = assemble_search_roots_with(&[a], None, false)` has `with_defaults[0] == a` and `len() <= 3`.
    - Every `with_defaults[1..]` entry `is_dir()`, has `file_name() == "modules"`, and either equals `std::env::current_exe().unwrap().parent().unwrap().join("modules")` or has a path component equal to `modular-slicer`.
  - Fix the file doc: the helper is the `pub` env-injecting variant in `crates/slicer-scheduler/src/module_search_path.rs`, re-exported through `slicer_runtime::module_search_path`, not `pub(crate)`.
- Verify: `cargo test -p pnp-cli --test module_search_path_tdd` reports `8 passed`.
- Done when: AC-5 holds.

## Step 4: Explicit support-preview assumptions

- Objective: make the fixture and path assumptions in `crates/pnp-cli/tests/support_preview_tdd.rs` explicit and falsifiable.
- Surface:
  - Add `const FIXTURE_LAYER_COUNT: u64 = 40;` with a doc comment saying it is the global layer count `prepare_prepass_context` plans for `resources/bridge_support_enforcers.3mf` under its sidecar config.
    - `support_disabled_yields_empty_layers_exit_zero` and `sidecar_disables_support_without_config_file` assert `doc["layer_count"] == FIXTURE_LAYER_COUNT`, and the first also asserts `prepared_context(false).plan.global_layers.len() as u64 == FIXTURE_LAYER_COUNT`.
    - `preview_json_schema_and_nonempty_support` asserts `doc["layer_count"] == FIXTURE_LAYER_COUNT`.
  - `coordinates_are_mm_not_internal_units`: count matched emitted points and assert the count is `> 0` before the closing `expected.values().all(Vec::is_empty)`. Hoist the `1_000.0` literal to a named `const` whose comment says internal units are 10⁴ × mm.
  - `missing_input_errors_without_output`: the input is `tmp.path().join("does-not-exist.3mf")`, with `assert!(!input.exists())` as a precondition.
- Verify: `cargo test -p pnp-cli --test support_preview_tdd` reports `12 passed`.
- Done when: AC-6 holds.

## Step 5: module_new template-vs-compiled distinction

- Objective: parameterize the duplicated inline template tests, label template-text checks honestly, and stop the stage-method check being satisfied by the generated test name.
- Surface:
  - `crates/pnp-cli/src/module_new.rs` `mod tests`:
    - Retire `manifest_prepass_stage`, `manifest_postpass_stage` and `manifest_finalization_stage` (survivor: `every_generated_manifest_stage_id_matches_the_shared_schema`).
    - Merge `lib_rs_default_stage`, `lib_rs_perimeter_stage`, `lib_rs_prepass_stage` and `lib_rs_postpass_stage` into `lib_rs_names_struct_and_stage_method`, a 4-row table: `("my-infill","Layer::Infill","MyInfill","run_infill")`, `("wall-gen","Layer::Perimeters","WallGen","run_perimeters")`, `("mesh-tool","PrePass::MeshAnalysis","MeshTool","run_mesh_analysis")`, `("gcode-fix","PostPass::TextPostProcess","GcodeFix","run_text_postprocess")`. Each row asserts `pub struct <S>` and `fn <method>(`.
    - Merge the four `lib_rs_*_uses_*_module_trait` tests into `lib_rs_stage_families_use_their_sdk_trait`, with the same 14 literal (stage, trait) rows and `impl <Trait> for TestMod`.
    - Add a test-local `const SCAFFOLD_FALLTHROUGH_STAGES: [&str; 3] = ["Layer::AnchoredEvents", "PrePass::SeamPlanning", "PrePass::SupportGeometry"];`.
    - `generated_lib_rs_stage_method_matches_shared_schema` (positive): for every `STAGES` row whose id is not in `SCAFFOLD_FALLTHROUGH_STAGES`, assert `lib.contains(&format!("fn {}(", spec.method))`.
    - New `scaffold_fallthrough_stages_defect_witness`: collect the `STAGES` ids whose generated lib.rs lacks `fn {method}(`, then `assert_eq!` them to `SCAFFOLD_FALLTHROUGH_STAGES` with the message `defect fixed — shrink set, update §7 gap`. Put `// test-quality: defect witness — stage_fn_signature fall-through to fn run(&self) (crates/pnp-cli/src/module_new.rs)` above it.
    - Do not pin the three parameter-list mismatches (`run_infill` lacks `_paint`, `run_infill_postprocess` lacks `_prior_infill`, `run_gcode_postprocess` uses the undefined `GcodeCommandView`). Pinning them would need a signature parser. They stay uncovered and go into the §7 gap.
    - Add `// test-quality: generated-source template check — template text is the product; does not prove the scaffold compiles` above each surviving test that asserts on generated text.
    - Add a short paragraph at the top of `mod tests` stating the template-vs-compiled distinction.
  - `crates/pnp-cli/tests/module_new_tdd.rs`: extend the module doc with the same distinction: these tests check written file text and structure, and no test compiles a scaffold. There are no test-body changes.
- Verify: `cargo test -p pnp-cli --lib module_new::tests -- --list` lists 26 tests, `cargo test -p pnp-cli --lib module_new::tests` reports `26 passed`, and `cargo test -p pnp-cli --test module_new_tdd` reports `26 passed`.
- Done when: AC-8 and AC-N1 hold.

## Step 6: Parameterize the helpers_cmd ladders

- Objective: table-drive the `derive_indexed_output` and `resolve_output_format` cases in `crates/pnp-cli/src/helpers_cmd.rs` `mod tests`.
- Surface:
  - `derive_indexed_output_cases`: the rows `("/tmp/foo/cube.stl", 3, "/tmp/foo/cube_3.stl")` and `("cube", 0, "cube_0")`.
  - `resolve_output_format_priority_ladder` has four rungs:
    - explicit: `(Some(Stl), "out.obj", Some("in.3mf")) -> Stl`
    - output extension: `(None, "out.obj", Some("in.stl")) -> Obj`
    - input extension: `(None, "out_no_ext", Some("in.stl")) -> Stl`
    - error: `(None, "out_no_ext", Some("in_no_ext")) -> Err` whose text starts with `could not determine output format for out_no_ext`
  - `format_from_extension_recognises_lowercase_and_uppercase` is kept unchanged.
- Verify: `cargo test -p pnp-cli --bin pnp_cli helpers_cmd::tests -- --list` lists the 3 names, and `cargo test -p pnp-cli --bin pnp_cli helpers_cmd::tests` reports `3 passed`.
- Done when: AC-9 and AC-N2 hold.

## Step 7: KEEP-review markers (integrated provenance, determinism)

- Objective: record the earn-their-keep verdicts in the code.
- Surface:
  - `crates/pnp-cli/tests/integrated_provenance_tdd.rs` gets one `// KEEP-review (pnp-cli): <regression input>` marker above each of the 6 tests:
    - `slice_flag_disables_integrated_tier`: `--no-integrated-modules` ignored by `slice`.
    - `diagnose_lists_integrated_provenance`: provenance mislabelled or the integrated tier not loaded.
    - `dag_stages_sees_integrated_tier`: `dag stages` ignoring the integrated tier or the flag.
    - `config_schema_includes_integrated_module`: `config-schema` dropping integrated schemas or ignoring the flag.
    - `no_integrated_modules_empties_diagnose`: the flag leaving integrated modules loaded.
    - `diagnose_shows_external_shadowing_integrated`: external-shadows-integrated precedence or warning lost.
  - `// test-quality: determinism pin — <surface>` markers above:
    - `intermediate_png_output_is_deterministic`, `diagnostic_overlay_is_stable_and_composable` and `full_manifest_and_bundle_output_is_deterministic_via_cli` (`crates/pnp-cli/tests/visual_debug_intermediate_renderer_tdd.rs`)
    - `visual_debug_bundles_are_byte_deterministic` (`crates/pnp-cli/tests/visual_debug_agent_determinism_tdd.rs`)
    - `overlay_bundles_are_deterministic_across_runs` (`crates/pnp-cli/tests/visual_debug_overlays_tdd.rs`). This test also counts the compared PNGs and asserts the count is `> 0` after its `images/` loop.
    - `gcode_silhouette_is_deterministic` and `gcode_silhouette_bundle_is_deterministic` (`crates/pnp-cli/tests/visual_debug_gcode_silhouette_tdd.rs`)
    - `ac6_final_gcode_render_is_deterministic` (`crates/pnp-cli/tests/visual_debug_gcode_renderer_tdd.rs`). It already asserts `!images_a.is_empty()`, so its body is unchanged.
- Verify:
  - `cargo test -p pnp-cli --features integrated-classic-perimeters --test integrated_provenance_tdd` reports `6 passed`.
  - `cargo test -p pnp-cli --test visual_debug_intermediate_renderer_tdd --test visual_debug_agent_determinism_tdd --test visual_debug_overlays_tdd --test visual_debug_gcode_silhouette_tdd --test visual_debug_gcode_renderer_tdd` passes with 16 / 1 / 8 / 26 / 14.
  - `rg -c '// test-quality: determinism pin' crates/pnp-cli/tests` totals 9.
- Done when: AC-7 and AC-10 hold.

## Step 8: Census, ledger, gates

- Objective: account for the wave.
- Surface:
  - `docs/specs/test-quality-remediation-census.json`: regenerate only the `pnp-cli` array from `cargo metadata --no-deps --format-version 1`. Use the test-kind targets of package `pnp-cli`, sorted by name, each as `{"target": <name>, "required": <required-features or []>}`. That is 23 → 31 entries, with no target added or removed by this packet.
  - `docs/specs/test-quality-remediation-plan.md` §7: replace only the `| cli | open | … |` row with `| cli | done (row #27) | … |`. The row names the retired and merged `module_new` and `helpers_cmd` symbols, the survivors from the packet's survivor map, the Verification test commands, and the remaining gaps: scaffold compile coverage, the fall-through witness set, the three uncovered parameter-list mismatches, non-classic integrated provenance, the missing in-process capture-off observable, and the mojibake error text.
- Verify:
  - All Verification commands of `packet.spec.md`, including `cargo xtask check-test-quality --report crates/pnp-cli/src/module_new.rs crates/pnp-cli/src/helpers_cmd.rs crates/pnp-cli/tests` with 0 unwaived findings.
  - `rg -n '^\| cli \| done \(row #27\)' docs/specs/test-quality-remediation-plan.md` prints one line.
  - `git diff --stat docs/specs/test-quality-remediation-census.json` shows only that file, and the diff hunks touch only the `pnp-cli` array.
- Done when: AC-11 and AC-12 hold and every gate is green.
