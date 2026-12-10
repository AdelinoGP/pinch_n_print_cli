---
packet: test-quality-remediation_27_pnp-cli
status: implemented
backlog_source: docs/specs/test-quality-remediation-plan.md (queue row #27; cli/EMISSION, cli/BRITTLE, cli/CROSS, cli/DUP-MACRO-CLI-HELPERS, cli/RETIRE; plus the §5.11 EMISSION note's CLI rows `e2e_with_layers` / `e2e_output_to_file`)
---

# pnp-cli test-quality wave

## Goal

Every §5.12 pnp-cli item except FINAL WAVE has a grounded disposition. The CLI e2e tests run the real `pnp_cli slice` entry point. The visual-debug, search-path and support-preview tests stop leaning on brace counting and ambient or implicit assumptions. The `module new` and `mesh` helper unit tests are parameterized and honestly labelled as template-text checks, not compile checks.

## Why

pnp-cli is the last crate wave before #28 (final promotion). Grounding on HEAD found these false greens:

- `e2e_with_layers` (`crates/pnp-cli/tests/e2e_integration_tdd.rs`) ends in `let _ = output;`. Its `ExecutionPlan::default()` yields zero layers, so the `LayerCountEmitter` it builds is never asserted.
- `e2e_output_to_file` writes the file itself with `std::fs::write` and then reads it back.
- `e2e_model_load_error` repeats the library case `nonexistent_file_error` (`crates/slicer-model-io/tests/model_loader_tdd.rs`) against an ambient `/tmp` path.
- `ordinary_slice_has_no_tap_capture` (`crates/pnp-cli/tests/visual_debug_typed_tap_capture_tdd.rs`) brace-counts the bodies of `run_slice` and the `run_pipeline*` forwarders. On HEAD those bodies are one-line forwarders. Their shared callee `run_pipeline_until_preparation` (`crates/slicer-runtime/src/pipeline.rs`) does reach `execute_captured_stages_with_support_tools`, through `execute_preparation_visual_taps` and only on the visual completion. The grep therefore checks text the guarantee does not live in.
- `generated_lib_rs_stage_method_matches_shared_schema` (`crates/pnp-cli/src/module_new.rs` `mod tests`) asserts `lib.contains(spec.method)`. The generated test name `fn {fn_name}_succeeds()` satisfies that substring alone. For `Layer::AnchoredEvents`, `PrePass::SeamPlanning` and `PrePass::SupportGeometry`, `stage_fn_signature` falls through to `fn run(&self)`, and the test stays green anyway. A `fn {method}(` presence check still cannot see parameter-list mismatches (Open questions).

The items share one crate and one census key, so they form one packet (queue rule: one packet per crate wave).

## Scope

- In: test code in `crates/pnp-cli/tests/{e2e_integration_tdd,visual_debug_typed_tap_capture_tdd,module_search_path_tdd,support_preview_tdd,integrated_provenance_tdd,module_new_tdd,visual_debug_intermediate_renderer_tdd,visual_debug_agent_determinism_tdd,visual_debug_overlays_tdd,visual_debug_gcode_silhouette_tdd,visual_debug_gcode_renderer_tdd}.rs`; the `#[cfg(test)] mod tests` blocks of `crates/pnp-cli/src/module_new.rs` and `crates/pnp-cli/src/helpers_cmd.rs`; the `pnp-cli` key of `docs/specs/test-quality-remediation-census.json`; the `| cli |` row of the plan's §7 ledger.
- Out: any production change, including the scaffold signature defects and the mojibake error text recorded under Open questions. Also out: `crates/pnp-cli/src/main.rs` (`mod scad_placement_tests` belongs to `feature/proptest-openrscad`; this packet touches nothing in `main.rs`); FINAL WAVE (#28); `e2e_unsupported_format` and the other e2e rows not named in §5.12; the queue table and every other plan section.

## Depends on

None. Row #27 has no queue dependency and consumes no prior export.

## Design notes

### Item dispositions (grounded on HEAD)

| Plan item | Disposition | Evidence / action |
|---|---|---|
| EMISSION `e2e_with_layers` | FIX | Spawn `pnp_cli slice` on `resources/test_stl/ASCII/20mmbox-LF.stl` (vertex Z extent 0.0 to 20.0 mm) with `{"layer_height":1.0,"initial_layer_print_height":1.0}`. Assert that the `;LAYER_CHANGE` line count equals the Z extent of `load_model`'s mesh divided by 1.0. The oracle comes from the fixture geometry, not from the pipeline. |
| EMISSION `e2e_output_to_file` | FIX | Spawn `pnp_cli slice --output <tmp>/nested/deeper/test_output.gcode` with the parent directories absent. The binary itself must create the file (`main` calls `write_with_parents`, `crates/pnp-cli/src/io.rs`): nonempty, containing `;LAYER_CHANGE`, and stdout carries no `;LAYER_CHANGE`. The test-side `std::fs::write` is removed. |
| CROSS `e2e_model_load_error` | FIX (strengthen) | Use the CLI entry: `pnp_cli slice --model <tmp>/missing.stl --output <tmp>/out.gcode`. Expect exit code `1`, stderr containing `error: failed to load model` and `missing.stl`, and no `out.gcode`. The library-level twin survives as `nonexistent_file_error` (`crates/slicer-model-io/tests/model_loader_tdd.rs`). |
| BRITTLE typed-tap brace counting | FIX | Delete `function_body` and the source-grep half of `ordinary_slice_has_no_tap_capture`. Keep the test (it is packet 158's AC-N1 boundary). Its evidence becomes a snapshot of the slice's temp dir: after an ordinary `pnp_cli slice --output`, the set of created paths is exactly `{out.gcode}` (no `manifest.json`, no `images/`, no `.png`), and the G-code contains `;LAYER_CHANGE`. Rejected alternative: `syn`-based parsing. It needs a new dev-dependency and would still inspect forwarders, never the shared `run_pipeline_until_preparation`. No in-process capture counter exists (follow-up). |
| BRITTLE `module_search_path_tdd.rs` | FIX | Premise verified: `assemble_search_roots_with` (`crates/slicer-scheduler/src/module_search_path.rs`, re-exported as `slicer_runtime::module_search_path`) takes `env_value` as a parameter, and 7 of 8 tests use controlled tempdirs. The one ambient tautology left is `missing_platform_defaults_silently_skipped`: it loops `is_dir()` over output that the helper already filters by `is_dir()`, possibly empty. Repair: use a controlled CLI dir `a`. Assert `assemble_search_roots_with(&[a], None, true) == [a]`, assert the `false` result starts with `a` and has length ≤ 3, and require each trailing entry to be a real dir named `modules` that is either `current_exe().parent().join("modules")` or has a `modular-slicer` path component. Also fix the stale file doc, which calls the helper `pub(crate)`; it is `pub`. |
| BRITTLE `support_preview_tdd.rs` | FIX | Three assumptions become explicit. (a) `missing_input_errors_without_output` uses a missing path inside its own `TempDir` with a `!input.exists()` precondition, not the shared `target/does-not-exist-12345.3mf`. (b) `coordinates_are_mm_not_internal_units` asserts the matched emitted-point count is `> 0` before the closing `all(Vec::is_empty)` check, so that pair can no longer pass vacuously, and names its `1_000.0` mm bound as a `const` with its rationale (1 mm = 10⁴ units). (c) The bare `40` in `support_disabled_yields_empty_layers_exit_zero` and `sidecar_disables_support_without_config_file` becomes a named `FIXTURE_LAYER_COUNT` const. `support_disabled_yields_empty_layers_exit_zero` also cross-checks it against `prepared_context(false).plan.global_layers.len()`; `sidecar_disables_support_without_config_file` pins the emitted count to the const; `preview_json_schema_and_nonempty_support` asserts the support-enabled document reports the same count. |
| BRITTLE `integrated_provenance_tdd.rs` scope review | KEEP-review | All 6 tests kept, each with a `// KEEP-review (pnp-cli): <regression input>` marker. Invocation: `--features integrated-classic-perimeters` (`required-features`). At implementation the runtime built-in tier had grown from 1 to 19 modules (18 unconditional `slicer-integrated-modules` features in `crates/slicer-runtime/Cargo.toml` plus the gate), so `diagnose_lists_integrated_provenance`'s exact one-module oracle was corrected to the tier-independent contract: `modules_loaded` equals the array length, `com.core.classic-perimeters` appears exactly once, and every entry is `provenance: "integrated"` (see Deviations). |
| CROSS renderer/bundle determinism | KEEP-review | Kept: `typed_capture_is_deterministic`, `intermediate_png_output_is_deterministic`, `diagnostic_overlay_is_stable_and_composable`, `full_manifest_and_bundle_output_is_deterministic_via_cli`, `visual_debug_bundles_are_byte_deterministic`, `overlay_bundles_are_deterministic_across_runs`, `gcode_silhouette_is_deterministic`, `gcode_silhouette_bundle_is_deterministic`, `ac6_final_gcode_render_is_deterministic` (`crates/pnp-cli/tests/visual_debug_gcode_renderer_tdd.rs`; already guards `!images_a.is_empty()`). Each layer catches its own regression: renderer paint order, manifest field derivation, the `png_path` and viewport, the gcode-source path, and the `final_gcode` `filament_lines` render with warning and image-entry ordering. Each gets a `// test-quality: determinism pin — <surface>` marker (docs/22 §2.1). `overlay_bundles_are_deterministic_across_runs` also gets a nonempty guard on its `images/` loop (docs/22 §2.3). |
| CROSS AC/N1/N2 boundaries | KEEP-review | Keep one test per boundary; no cross-file merge. The existing `// ── AC-N<k> ──` section headers are the per-boundary markers. |
| DUP-MACRO-CLI-HELPERS `module_new.rs` | FIX | Template-vs-compiled: the inline and `module_new_tdd.rs` tests check generated text only. Nothing compiles a scaffold, and by static reading three templates do not match their SDK trait (Open questions). Changes: add `// test-quality: generated-source template check — template text is the product; does not prove the scaffold compiles` (docs/22 §2.5(b)) to each surviving inline test that asserts on generated text; add a module-doc paragraph in both files stating the distinction; parameterize and retire per the survivor map. Split `generated_lib_rs_stage_method_matches_shared_schema` in two, sharing one test-local `const SCAFFOLD_FALLTHROUGH_STAGES: [&str; 3] = ["Layer::AnchoredEvents", "PrePass::SeamPlanning", "PrePass::SupportGeometry"]`. (a) The positive test (name kept) asserts `fn {method}(` for every `STAGES` row outside that set. (b) The new `scaffold_fallthrough_stages_defect_witness` asserts that the set of `STAGES` ids whose generated lib.rs lacks `fn {method}(` equals exactly that set. It carries a `// test-quality: defect witness — stage_fn_signature fall-through to fn run(&self) (crates/pnp-cli/src/module_new.rs)` waiver, and its failure message says `defect fixed — shrink set, update §7 gap`. Both check method-name presence only. The three parameter-list mismatches (Open questions) keep the method name, so neither test sees them. They stay uncovered, because pinning them would need a signature parser, and are listed in the §7 gap. |
| DUP-MACRO-CLI-HELPERS `helpers_cmd.rs` | FIX | Parameterize the ladders. The two `derive_indexed_output_*` tests become `derive_indexed_output_cases`. The two `resolve_output_format_*` tests become `resolve_output_format_priority_ladder`, with four rungs: explicit, output extension, input extension, and error. The error rung asserts `Err` whose text starts with `could not determine output format for out_no_ext` and does not pin the mojibake tail. |
| RETIRE intermediate-renderer "final alias comparison" | FALSIFIED | No revision of `crates/pnp-cli/tests/visual_debug_intermediate_renderer_tdd.rs` reachable from any ref contains `alias` in any case. Check: `git rev-list --all -- <file>` piped to `git show <rev>:<file> \| grep -ci alias`, printing no non-zero count. Its two determinism tests are the CROSS KEEP rows above. Nothing to retire. |

### Survivor map

| Retired or merged | Survivor |
|---|---|
| `module_new::tests::manifest_prepass_stage`, `manifest_postpass_stage`, `manifest_finalization_stage` | `every_generated_manifest_stage_id_matches_the_shared_schema` (parses `[stage].id` for every `STAGES` row, including those three ids); `module_new_tdd` `stage_mesh_analysis` / `stage_gcode_postprocess` / `stage_layer_finalization_uses_its_per_stage_package` through `execute_in` |
| `lib_rs_default_stage`, `lib_rs_perimeter_stage`, `lib_rs_prepass_stage`, `lib_rs_postpass_stage` | new `lib_rs_names_struct_and_stage_method`, 4 rows (name, stage, struct, method), asserting `pub struct <S>` and `fn <method>(` (the union of all eight asserted strings, with the method check tightened from a bare substring) |
| `lib_rs_layer_stage_uses_layer_module_trait`, `lib_rs_prepass_stage_uses_prepass_module_trait`, `lib_rs_finalization_stage_uses_finalization_module_trait`, `lib_rs_postpass_stage_uses_postpass_module_trait` | new `lib_rs_stage_families_use_their_sdk_trait`, 14 literal (stage, trait) rows (8 + 3 + 1 + 2). The literal trait names stay an oracle independent of `STAGES`. |
| `helpers_cmd::tests::derive_indexed_output_with_extension`, `derive_indexed_output_without_extension` | `derive_indexed_output_cases` (both rows) |
| `resolve_output_format_priority_explicit_first`, `resolve_output_format_falls_back_to_input_extension` | `resolve_output_format_priority_ladder` (both rows plus the output-extension and error rungs) |
| `function_body` helper (not a test) | n/a; `ordinary_slice_has_no_tap_capture` stays |
| `LayerCountEmitter` (test-local type) | n/a; `e2e_with_layers` stays |

### Counts (before → after; `#[test]` fns per file, measured on HEAD at authoring)

| File | Before | After |
|---|---|---|
| `crates/pnp-cli/src/module_new.rs` `mod tests` | 34 | 26 |
| `crates/pnp-cli/src/helpers_cmd.rs` `mod tests` | 5 | 3 |
| `crates/pnp-cli/tests/e2e_integration_tdd.rs` | 8 | 8 |
| `crates/pnp-cli/tests/visual_debug_typed_tap_capture_tdd.rs` | 10 | 10 |
| `crates/pnp-cli/tests/module_search_path_tdd.rs` | 8 | 8 |
| `crates/pnp-cli/tests/support_preview_tdd.rs` | 12 | 12 |
| `crates/pnp-cli/tests/integrated_provenance_tdd.rs` | 6 | 6 |
| `crates/pnp-cli/tests/module_new_tdd.rs` | 26 | 26 |
| `crates/pnp-cli/tests/visual_debug_intermediate_renderer_tdd.rs` | 16 | 16 |
| `crates/pnp-cli/tests/visual_debug_agent_determinism_tdd.rs` | 1 | 1 |
| `crates/pnp-cli/tests/visual_debug_overlays_tdd.rs` | 8 | 8 |
| `crates/pnp-cli/tests/visual_debug_gcode_silhouette_tdd.rs` | 26 | 26 |
| `crates/pnp-cli/tests/visual_debug_gcode_renderer_tdd.rs` | 14 | 14 |

The `module_new.rs` after-count is 34 − 11 retired or merged + 2 merged survivors + 1 split-off witness = 26. It excludes the three `#[test]` strings inside the `generate_lib_rs` and `generate_basic_test` format templates. Test targets: 31 → 31, with `required-features` only on `integrated_provenance_tdd` (`integrated-classic-perimeters`) and `scad_cli_ingest` (`scad`). The committed census `pnp-cli` key lists 23 targets. The refresh rewrites it to the 31 that `cargo metadata` reports. This packet adds and removes no target.

### Invariants

- Test-only. No production line changes, including the defects this packet pins.
- Bin-module tests: `helpers_cmd` is a `mod` of the `pnp_cli` binary (`mod helpers_cmd;` in `crates/pnp-cli/src/main.rs`), so its tests run under `--bin pnp_cli`. `module_new` is a library module (`crates/pnp-cli/src/lib.rs`), so its tests run under `--lib`.
- Guest-dependent targets touched: `e2e_integration_tdd`, `visual_debug_typed_tap_capture_tdd`, `support_preview_tdd`, `integrated_provenance_tdd`, and the visual-debug determinism files load `modules/core-modules`.
<!-- snippet: wasm-staleness -->
- Feeds guest WASM: run `cargo xtask build-guests --check` after edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness). On 2026-11-26 the guests were stale from uncommitted working-tree edits. Implementation must start from a `--check` exit 0, and a rebuild is the operator's call, not this packet's.

## Acceptance criteria

Every command below runs as `set -o pipefail; mkdir -p target; <command> 2>&1 | tee target/test-output.log`. A zero-match filter (`0 passed`) is a failure.

- **AC-1** `e2e_with_layers` spawns `pnp_cli slice` on `20mmbox-LF.stl` with `layer_height` and `initial_layer_print_height` both `1.0`, exits 0, and the written G-code's `;LAYER_CHANGE` line count equals the fixture's `load_model` Z extent (20.0 mm) divided by 1.0. `let _ = output` and `LayerCountEmitter` are gone. `cargo test -p pnp-cli --test e2e_integration_tdd -- --exact e2e_with_layers`
- **AC-2** `e2e_output_to_file` has the binary create `<tmp>/nested/deeper/test_output.gcode` (parents absent beforehand). The file is nonempty and contains `;LAYER_CHANGE`, stdout contains no `;LAYER_CHANGE`, and the test body contains no `std::fs::write`. `cargo test -p pnp-cli --test e2e_integration_tdd -- --exact e2e_output_to_file`
- **AC-3** `e2e_model_load_error` runs `pnp_cli slice --model <tmp>/missing.stl --output <tmp>/out.gcode` and asserts exit code `1`, stderr containing `error: model file not found` and `missing.stl`, and `out.gcode` absent. `cargo test -p pnp-cli --test e2e_integration_tdd -- --exact e2e_model_load_error`; the library survivor still passes: `cargo test -p slicer-model-io --test model_loader_tdd -- --exact nonexistent_file_error`
- **AC-4** `fn function_body` no longer exists in `crates/pnp-cli/tests/visual_debug_typed_tap_capture_tdd.rs` (`rg -c 'fn function_body' <file>` exits 1). `ordinary_slice_has_no_tap_capture` asserts the created-path set is exactly `{out.gcode}` and the G-code contains `;LAYER_CHANGE`. `cargo test -p pnp-cli --test visual_debug_typed_tap_capture_tdd -- --exact ordinary_slice_has_no_tap_capture`
- **AC-5** `missing_platform_defaults_silently_skipped` asserts `assemble_search_roots_with(&[a], None, true) == vec![a]` and a `false`-mode result whose first entry is `a`. The target still lists 8 tests. `cargo test -p pnp-cli --test module_search_path_tdd` reports `8 passed`.
- **AC-6** `support_preview_tdd` lists 12 tests and passes. `FIXTURE_LAYER_COUNT` replaces every bare `40`, `missing_input_errors_without_output` no longer names `does-not-exist-12345`, and `coordinates_are_mm_not_internal_units` asserts a matched-point count `> 0`. `cargo test -p pnp-cli --test support_preview_tdd` reports `12 passed`.
- **AC-7** `integrated_provenance_tdd` passes 6 tests under its feature, and `rg -c 'KEEP-review \(pnp-cli\)' crates/pnp-cli/tests/integrated_provenance_tdd.rs` prints `6`. `cargo test -p pnp-cli --features integrated-classic-perimeters --test integrated_provenance_tdd` reports `6 passed`.
- **AC-8** `cargo test -p pnp-cli --lib module_new::tests -- --list` lists exactly 26 tests, including `lib_rs_names_struct_and_stage_method`, `lib_rs_stage_families_use_their_sdk_trait` and `scaffold_fallthrough_stages_defect_witness`. None of the eleven retired names in the survivor map appear. The run passes: `cargo test -p pnp-cli --lib module_new::tests` reports `26 passed`.
- **AC-N1** Method-name presence only. `generated_lib_rs_stage_method_matches_shared_schema` asserts `lib.contains(&format!("fn {}(", spec.method))` for every `STAGES` row outside `SCAFFOLD_FALLTHROUGH_STAGES`. `scaffold_fallthrough_stages_defect_witness` asserts that the set of ids failing that check equals exactly `["Layer::AnchoredEvents", "PrePass::SeamPlanning", "PrePass::SupportGeometry"]`, carries a `// test-quality: defect witness — …` waiver, and has a failure message containing `defect fixed — shrink set, update §7 gap`. A stage template that drops or gains its `fn {method}(` turns one of the two red. Parameter-list mismatches are not covered (Open questions). `cargo test -p pnp-cli --lib -- --exact module_new::tests::generated_lib_rs_stage_method_matches_shared_schema module_new::tests::scaffold_fallthrough_stages_defect_witness` reports `2 passed`. **Superseded by §Follow-up closure (2026-12-08):** `SCAFFOLD_FALLTHROUGH_STAGES` is gone, the positive check now covers every `STAGES` row, the witness asserts an empty fall-through set, and the parameter-list mismatches are covered by `module_new_scaffold_compile_tdd`.
- **AC-9** `cargo test -p pnp-cli --bin pnp_cli helpers_cmd::tests -- --list` lists exactly `derive_indexed_output_cases`, `format_from_extension_recognises_lowercase_and_uppercase` and `resolve_output_format_priority_ladder`. `cargo test -p pnp-cli --bin pnp_cli helpers_cmd::tests` reports `3 passed`.
- **AC-N2** `resolve_output_format_priority_ladder`'s error rung `resolve_output_format(None, Path::new("out_no_ext"), Some(Path::new("in_no_ext")))` returns `Err` whose text starts with `could not determine output format for out_no_ext`. It is proved by the AC-9 run.
- **AC-10** `rg -c '// test-quality: determinism pin' crates/pnp-cli/tests` totals 9 across `visual_debug_typed_tap_capture_tdd.rs` (1), `visual_debug_intermediate_renderer_tdd.rs` (3), `visual_debug_agent_determinism_tdd.rs` (1), `visual_debug_overlays_tdd.rs` (1), `visual_debug_gcode_silhouette_tdd.rs` (2) and `visual_debug_gcode_renderer_tdd.rs` (1). `overlay_bundles_are_deterministic_across_runs` asserts a compared-PNG count `> 0`. `cargo test -p pnp-cli --test visual_debug_overlays_tdd -- --exact overlay_bundles_are_deterministic_across_runs`
- **AC-11** `docs/specs/test-quality-remediation-census.json` key `pnp-cli` lists the 31 test targets from `cargo metadata --no-deps --format-version 1`, with `required` `["integrated-classic-perimeters"]` for `integrated_provenance_tdd`, `["scad"]` for `scad_cli_ingest` and `[]` for the rest. No other key changes (`git diff` touches only that key).
- **AC-12** The §7 ledger `cli` row is updated: `rg -n '^\| cli \| done \(row #27\)' docs/specs/test-quality-remediation-plan.md` prints one line. It names the retired and merged symbols, the survivors, the validation command and the remaining gaps (scaffold compile coverage and the three uncovered parameter-list mismatches, non-classic integrated provenance, no in-process capture-off observable).

## Verification

- `cargo xtask build-guests --check` exits `0` before any guest-dependent run (exit `1` is stale, `3` an infrastructure error; neither is clean).
- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality --report crates/pnp-cli/src/module_new.rs crates/pnp-cli/src/helpers_cmd.rs crates/pnp-cli/tests` reports 0 unwaived findings.
- `set -o pipefail; mkdir -p target; cargo test -p pnp-cli --test e2e_integration_tdd --test visual_debug_typed_tap_capture_tdd --test module_search_path_tdd --test support_preview_tdd --test module_new_tdd --test visual_debug_intermediate_renderer_tdd --test visual_debug_agent_determinism_tdd --test visual_debug_overlays_tdd --test visual_debug_gcode_silhouette_tdd --test visual_debug_gcode_renderer_tdd 2>&1 | tee target/test-output.log`
- `set -o pipefail; mkdir -p target; cargo test -p pnp-cli --features integrated-classic-perimeters --test integrated_provenance_tdd 2>&1 | tee target/test-output.log`
- `set -o pipefail; mkdir -p target; cargo test -p pnp-cli --lib module_new::tests 2>&1 | tee target/test-output.log` and `set -o pipefail; mkdir -p target; cargo test -p pnp-cli --bin pnp_cli helpers_cmd::tests 2>&1 | tee target/test-output.log`

## Docs impact

None. The changes are test-only and touch no IR, WIT, scheduler, claim, manifest, host-service or SDK contract. The plan's §7 row and census key are covered by AC-11 and AC-12.

## Open questions

- [CLOSED by follow-up, 2026-12-08] Scaffold compile defects (production; follow-up, not this packet). By static comparison of `stage_fn_signature` (`crates/pnp-cli/src/module_new.rs`) with `crates/slicer-sdk/src/traits.rs`, three generated trait impls cannot compile:
  - `run_infill` lacks `_paint: &PaintRegionLayerView`.
  - `run_infill_postprocess` lacks `_prior_infill: &[InfillRegion]`.
  - `run_gcode_postprocess` uses `GcodeCommandView`, which `crates/slicer-sdk/src` does not define.
  
  `Layer::AnchoredEvents`, `PrePass::SeamPlanning` and `PrePass::SupportGeometry` fall through to `fn run(&self)`. No test in this packet detects these three parameter-list mismatches: the method names are present, so AC-N1's presence check passes for them. They are recorded as uncovered in the §7 gap. A compiled-scaffold test belongs with the fix. When the fall-through fix lands, `SCAFFOLD_FALLTHROUGH_STAGES` and `scaffold_fallthrough_stages_defect_witness` must shrink with it.
- [CLOSED by follow-up, 2026-12-08] `resolve_output_format`'s error text and the `derive_indexed_output` doc comment (`crates/pnp-cli/src/helpers_cmd.rs`) contained double-encoded UTF-8 (`â€”`, `Â§`); the follow-up replaced all seven occurrences with `—`/`§`. AC-N2 still pins only the ASCII prefix.
- [FWD] AC-1's oracle (20 layers) is derived from geometry. Measured on implementation (2026-12-08, guests `--check` exit 0): the fixture's `load_model` world-space Z extent is 20.0 mm and the `pnp_cli slice` G-code carries exactly 20 `;LAYER_CHANGE` lines under `{"layer_height":1.0,"initial_layer_print_height":1.0}`. Keep deriving it from geometry, never from the pipeline's own output.
- [CLOSED by follow-up, 2026-12-08] AC-3 exercises the `Cmd::Slice` missing-path preflight; the follow-up adds `e2e_model_parse_error`, which runs an existing-but-unparseable model through the CLI and pins the loader mapping `error: failed to load model …`, exit 1, and no output. The library-level `nonexistent_file_error` (`crates/slicer-model-io/tests/model_loader_tdd.rs`) still covers `ModelLoadError::Io`.

## Deviations

- **AC-3 stderr text (measured, not relaxed).** The packet expected `error: failed to load model`, but `pnp_cli`'s `Cmd::Slice` arm (`crates/pnp-cli/src/main.rs`) rejects a nonexistent `--model` in its preflight with `error: model file not found: <path>` before `load_model` runs; the loader message is only reachable for a path that exists but fails to read/parse. The criterion and the test now pin the measured preflight text. Exit code `1`, the `missing.stl` name in stderr, and the absent output file are unchanged, and the in-process library twin `nonexistent_file_error` (`crates/slicer-model-io/tests/model_loader_tdd.rs`) still exercises `load_model` directly.
- **AC-7 integrated-provenance oracle (measured, pre-existing).** `diagnose_lists_integrated_provenance` asserted exactly one module and `modules_loaded == 1`. On this tree `crates/slicer-runtime/Cargo.toml` unconditionally enables 18 `slicer-integrated-modules` features, so with `--features integrated-classic-perimeters` the verb reports 19 modules, all `provenance: "integrated"` (measured `left: Number(19)` against the old `1`). The test now asserts `modules_loaded == modules.len()`, `com.core.classic-perimeters` exactly once, and every entry `integrated`. The other five tests and all six KEEP-review markers are unchanged; the test count stays six. No production change.

## Follow-up closure (2026-12-08)

All remaining §7 gaps for the `cli` row were closed after the packet's closure. The packet itself added no production change; the follow-up does, and it is recorded here so this packet is not read as a description of the current tree's limits.

- **Scaffold compile coverage.** `crates/pnp-cli/tests/module_new_scaffold_compile_tdd.rs` generates one scaffold per `STAGES` row into a temporary workspace and runs `cargo check --workspace --all-targets` for the host and `wasm32-unknown-unknown`. `stage_fn_signature` (`crates/pnp-cli/src/module_new.rs`) now arms all 17 stages: `Layer::AnchoredEvents`, `PrePass::SeamPlanning` and `PrePass::SupportGeometry` gained their trait methods (the fall-through set is empty and `scaffold_fallthrough_stages_defect_witness` asserts it), `run_infill` gained `_paint`, `run_infill_postprocess` gained `_prior_infill`, and `run_gcode_postprocess` takes `&[GcodeCommand]`. The generated manifest carries `slicer-schema`, `slicer-ir`, wasm-target `wit-bindgen`, and `crate-type = ["cdylib", "rlib"]` so the generated `tests/basic.rs` links.
- **In-process capture-off observable.** `slicer_runtime::capture_invocations` counts typed-tap capture executor entries (per-layer and blackboard), and `capture_off_observable_tdd` asserts an ordinary `run_slice` leaves it unchanged while direct executor entries move it.
- **CLI loader error.** `e2e_model_parse_error` pins exit 1, `error: failed to load model <path>`, and no output for an existing-but-unparseable model.
- **Encoding.** The seven `helpers_cmd.rs` mojibake occurrences were replaced; the error text now uses `—` and doc references use `§`.
- **Provenance.** The 19-module integrated oracle and `diagnose_shows_external_shadowing_integrated` together cover both `ModuleProvenance` variants and the `--no-integrated-modules` empty case; the §7 row records it as closed.
