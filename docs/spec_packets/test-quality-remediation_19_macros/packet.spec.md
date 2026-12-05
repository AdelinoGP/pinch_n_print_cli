---
packet: test-quality-remediation_19_macros
status: implemented
backlog_source: docs/specs/test-quality-remediation-plan.md (§5.7; queue row #19; macros/MACRO excluding drain_back_forwards_merge_ops, macros/BRITTLE)
---

# slicer-macros test-quality wave

## Goal

Every slicer-macros test that §5.7 names either produces production evidence, is a marked migration or compile guard with a named regression input, or is retired with a named survivor.

## Why

§5.7 audited `crates/slicer-macros/tests` and found four problems.

- **`#[module_test]` hook tests that prove nothing.**
  - `test_06_macro_generates_panic_handler` only shows that a body ran.
  - `test_14_state_isolation` resets its own static by hand and then asserts nothing.
  - `test_10_async_function_handling` asserts `!false`.
  - Several fixtures are decorative.
- **A variant-chain test that checks a local copy.** `custom_variant_chain_is_skipped_without_panicking` tests a test-local copy of the macro's conversion, not the macro output. Its source grep looks for a string that was never in `crates/slicer-macros/src/lib.rs`.
- **Self-referential determinism checks.** `binding_surface_tdd.rs` keeps a determinism test that compares two reads of one `&'static` const.
- **Hand-maintained world rosters in the glue guards.** The `all_worlds_glue_tdd.rs` guards have already drifted: `DELIVERED_WORLDS` and the layer delegation list both omit `Layer::AnchoredEvents`.

All edits are test-only and live in slicer-macros' own test targets, plus one doc comment in slicer-wasm-host that points at the retired file. Plan §4 therefore makes this one wave packet.

## Scope

- In: test code in these files:
  - `crates/slicer-macros/tests/module_test_tdd.rs`
  - `crates/slicer-macros/tests/variant_chain_boundary_tdd.rs` (deleted)
  - `crates/slicer-macros/tests/binding_surface_tdd.rs`
  - `crates/slicer-macros/tests/all_worlds_glue_tdd.rs`
  - `crates/slicer-macros/tests/postpass_text_glue_tdd.rs`
- In: the module doc comment of `crates/slicer-wasm-host/tests/contract/seam_plan_harvest_custom_paint_value_tdd.rs`. It names the deleted file as the home of `Custom`-rejection coverage. Only the comment changes.
- In: the `slicer-macros` key of `docs/specs/test-quality-remediation-census.json` and the `macros` row of plan §7.
- Out: `drain_back_forwards_merge_ops` (`crates/slicer-runtime/tests/executor/finalization_mutation_roundtrip_tdd.rs`). It is relocated to row #26.
- Out: any change to `crates/slicer-macros/src/lib.rs`, including `generate_module_test_impl` and the four divergent `PaintValue::Custom` conversion sites. These are recorded as follow-ups.
- Out: a `trybuild` or compile-fail harness, or any new dependency. This is an approved decision.
- Out: `slicer_module_tdd.rs` and `smoke.rs`, which are not §5.7 items.

## Depends on

None. Rows #1–#18 export no symbols that this packet consumes. Row #18 edits only a `#[cfg(test)]` module in `crates/slicer-schema/src/lib.rs`. This packet reads only the public `slicer_schema::STAGES` columns, which row #18 does not change.

## Design notes

### Item dispositions

Each disposition below was grounded against the tree on 2026-11-27.

| Plan item | Disposition | Evidence / action |
|---|---|---|
| MACRO policy assertions → compile tests (`test_10_async_function_handling`) | FIX: retire (approved decision) | The body is `let async_supported = false; assert!(!async_supported)`, a constant. No compile-fail harness is added. `generate_module_test_impl` (`crates/slicer-macros/src/lib.rs`) never inspects `input.sig.asyncness` or `input.sig.inputs`. It re-emits `fn #fn_name() #fn_output`, which drops `async` and the parameters. This is a follow-up, not scope. No other test claims the async policy. `test_12_parameterless_function_is_callable` stays as the waived positive compile witness. |
| MACRO real panic-hook evidence (`test_06_*`) | FIX: repair | See "Panic-hook evidence" below. |
| MACRO repair `test_14_state_isolation` | FIX: repair (fixture `test_14_fn_b_reads_state` retired) | The old claim was false: the macro never resets user statics. `reset_global_state` and `mock_host_teardown` (`crates/slicer-sdk/src/test_support/mod.rs`) clear only the per-thread log capture and mesh source. `install_log_capture` (`crates/slicer-sdk/src/host.rs` `test_support`) re-initialises the buffer, so a log-leak leg would be vacuous. The repaired test pins the one isolation path no other test covers: the `__SlicerTestGuard` `Drop` clears the mesh source while a panicking test unwinds. `test_05_macro_generates_mock_host_teardown` covers only normal return. See "State isolation" below. |
| MACRO review decorative fixtures | FIX: retire three, trim one, waive one | See the fixture-review table below. |
| MACRO `custom_variant_chain_is_skipped_without_panicking` → correct production boundary (resolve the direction first) | FALSIFIED premise → retire the file; follow-up | See "Variant-chain boundary" below. |
| MACRO `drain_back_forwards_merge_ops` | Relocated to row #26 | It lives in `crates/slicer-runtime/tests/executor/finalization_mutation_roundtrip_tdd.rs`. |
| MACRO `binding_surface_tdd.rs` determinism trim (keep the export-name pin) | FIX: retire | Not done on HEAD: commit `45ff0507` only deleted unused fixture helpers from this file. `typed_schema_exports_are_deterministic_across_invocations` compares two calls of `LayerInfillFixture::__slicer_module_schema()`, an accessor that returns `&Self::SLICER_MODULE_SCHEMA`. Equality is guaranteed by construction (a self-referential oracle). The `"slicer:layer-infill/infill@2.0.0#run"` pin it repeats survives in three places: `typed_schema_const_mirrors_string_accessors_for_layer_infill` (`stage_export` and `exports[0]`), `layer_module_wit_exports_only_detected_stage` and `binding_schema_json_captures_full_export_surface`. Retiring the test therefore loses no pin. |
| MACRO associated-const review (`typed_schema_associated_const_is_identical_to_accessor`) | KEEP-review, narrowed | Keep `assert_eq!(via_const, via_fn)`. Regression it catches: the macro emitting the accessor body as a second struct literal that drifts from `SLICER_MODULE_SCHEMA`. Delete the `std::ptr::eq` assertion: the Rust Reference (Constant items) does not guarantee that references to the same constant share an address, so that assertion pins unspecified compiler behaviour and catches no product defect. Correct the comment's "same const storage" claim to match. |
| BRITTLE `all_worlds_glue_tdd.rs` | KEEP-review plus roster derivation | See "Glue guards" below. |
| BRITTLE `postpass_text_glue_tdd.rs` and strengthening `macro_inline_wit_configures_typed_config_view_resource` | KEEP-review plus strengthening | See "Glue guards" below. |

### Panic-hook evidence (`test_06_*`)

`install_panic_handler` (`crates/slicer-sdk/src/test_support/mod.rs`) installs a hook that drains the captured logs. It prints each one to stderr as `[captured <level>] <msg>` and then delegates to the previous hook. Without that hook, a captured message is dropped silently by teardown. An uncaptured `host::log` prints `[<level>] <msg>` instead (`log` in `crates/slicer-sdk/src/host.rs`). The `[captured warn]` prefix is therefore produced only by the macro-installed hook.

- Fixture `test_06_fn_panic_handler`:
  - Mark it `#[module_test]` plus `#[should_panic(expected = "test_06 deliberate panic")]`. `generate_module_test_impl` forwards the fn attributes.
  - The body calls `host::log_warn("test_06_panic_marker")` and then panics with that message.
- Meta-test `test_06_macro_generates_panic_handler` runs the fixture in a child process, the same `std::env::current_exe()` pattern that `test_03_macro_generates_test_attribute` uses. The arguments are `test_06_fn_panic_handler --exact --nocapture --test-threads=1`. It asserts:
  - the child exited successfully;
  - stdout contains `1 passed`;
  - stderr contains `[captured warn] test_06_panic_marker`.
- The child process avoids the process-global panic-hook races that come from other `#[module_test]` fixtures, which call `install_panic_handler` concurrently in the parent harness.

### State isolation (`test_14_*`)

- Delete `TEST_14_STATE`. Delete fixture `test_14_fn_b_reads_state`: any check that it sees no mesh source cannot fail, because its own `reset_global_state` clears the source before the body runs.
- `test_14_fn_a_modifies_state`:
  - Mark it `#[module_test]` plus `#[should_panic(expected = "test_14 deliberate panic")]`.
  - It installs `DummyMeshSource`, sets a new **thread-local** flag `TEST_14_A_SAW_SOURCE` (`thread_local!` holding a `Cell<bool>`) to `mesh_source_installed()`, and panics.
  - The flag must be thread-local, not a process-global `AtomicBool`. The harness also runs this fixture standalone, as its own `should_panic` test, on another thread. A global flag could be set by that concurrent run, and the population check would then pass without the meta-test's own call. The meta-test calls the fixture in-process on its own thread, so only that call can set the meta-test's copy.
- `test_14_state_isolation`:
  - Reset this thread's `TEST_14_A_SAW_SOURCE`.
  - Assert that `std::panic::catch_unwind(test_14_fn_a_modifies_state)` is `Err`.
  - Assert this thread's `TEST_14_A_SAW_SOURCE`. This proves that this call installed a source.
  - Assert `!mesh_source_installed()` immediately after the unwind. This is the load-bearing assertion: the guard ran during unwinding.
- Delete the "TASK-041 … manually reset" comments.

### Fixture review (`module_test_tdd.rs`)

| Test (and its fixture) | Verdict | Regression input or survivor |
|---|---|---|
| `test_08_generated_test_compiles_and_runs` + `test_08_fn_compile_and_run` | Retire | The `5 + 7 == 12` arithmetic is decorative. The only thing it proves, that the body executes, is covered by `test_02_macro_preserves_function_body`. |
| `test_09_multiple_tests_coexist` + `test_09_fn_a/b/c` | Retire | Coexistence is a compile property. The other 9 `#[module_test]` fixtures left in the same module after this packet carry it: a macro that emitted a fixed-name module-level item would fail to compile the file. The run flags duplicate `test_02`. |
| `test_11_setup_teardown_order` + `test_11_fn_order_verification` | Retire | It asserts only that the body ran, as its own comment admits. Setup-before-body is covered by `test_04_macro_generates_mock_host_setup`, teardown-after-body by `test_05_macro_generates_mock_host_teardown`, and body execution by `test_02`. |
| `test_fn_body_preservation` (fixture of `test_02`) | Trim | Delete the decorative `let x = 1 + 1; assert_eq!(x, 2);`. Keep the flag store. |
| `test_13_result_return_type_supported` | KEEP-review, waived | It is the only coverage of `generate_module_test_impl`'s `has_return_type` branch. Bind `let expanded: fn() -> Result<(), TestError> = test_13_fn_result_return;` before calling it. Add `// test-quality: compile witness — sole check that #[module_test] preserves a Result return type (has_return_type branch of generate_module_test_impl)`. |
| `test_01`–`test_05`, `test_07`, `test_12` | Unchanged | Not §5.7 items beyond this review. `test_01` and `test_12` already carry compile-witness waivers. |

### Variant-chain boundary

The test's local `variant_chain_to_wit` mirrors only one of four divergent production `PaintValue::Custom` conversion sites, which follow three different directions:

| Production boundary (`crates/slicer-macros/src/lib.rs`) | What `Custom` does |
|---|---|
| `__slicer_ir_region_key_to_wit` (slice-postprocess drain) | The update is skipped (`None`) |
| `build_prepass_seam_planning_glue` | Fatal `ModuleError { code: 12 }`, "custom paint values cannot cross the WIT boundary as variant-chain identity" |
| `__slicer_ir_variant_chain_to_wit` in `build_prepass_support_geometry_glue` | Degrades to `ToolIndex(0)` |
| `__slicer_ir_variant_chain_to_wit` in `layer_stage_helpers` (a second, separate definition) | Degrades to `ToolIndex(0)` |

The test does not test any of them. All four live inside `#[cfg(target_arch = "wasm32")]` glue modules, so no native slicer-macros test can reach them.

The file's source grep asserts that a string is absent: "custom paint values are not valid variant-chain identity". `git log -S` shows that string only ever existed in this test file, never in `crates/slicer-macros/src/lib.rs`. Commit `03384ef1`, which added the test, says its intent was the seam-planning error path, not the skip path it mirrors.

The "correct production boundary" premise therefore cannot be met with test-only edits in this crate. Driving it would need a new seam-planning test guest plus a host dispatch test. Delete the file; the test protects nothing (ADR-0064). Rewrite the stale pointer in the `seam_plan_harvest_custom_paint_value_tdd.rs` module doc to say that guest-side `Custom` rejection has no native test and is tracked as a follow-up. Survivor: none. The retired test exercised no production code.

### Glue guards (BRITTLE, KEEP-review)

These files grep `crates/slicer-macros/src/lib.rs` because the glue they guard is `#[cfg(target_arch = "wasm32")]`. Native tests cannot compile it. The behavioural witnesses are the runtime round-trips in `crates/slicer-runtime/tests/contract/macro_all_worlds_roundtrip_tdd.rs` and `crates/slicer-runtime/tests/contract/macro_postpass_text_roundtrip_tdd.rs`. Correct the stale `crates/slicer-runtime/tests/<file>` paths in both module docs to `tests/contract/<file>`.

Each kept test gets a one-line `// KEEP-review (macros): <regression input>` marker, using the inputs below.

**`all_worlds_glue_tdd.rs`**

- Add the missing `Layer::AnchoredEvents` row to `DELIVERED_WORLDS`. Every value was verified on disk:
  - `glue_kind: "LayerAnchoredEvents"`
  - `builder: "build_layer_anchored_events_glue"`
  - `package: "layer-anchored-events"`
  - `interface: "anchored-events"`
  - `world: "anchored-events-module"`
  - `component: "__SlicerLayerAnchoredEventsComponent"`
- Add `delivered_worlds_match_wit_backed_stage_table`. It asserts that the set of `DELIVERED_WORLDS` `stage_id`s equals the `slicer_schema::STAGES` rows with a non-empty `wit_package`, which is 16 on HEAD. It also asserts that every row's `package`, `interface` and `world` equal that stage's `wit_dir`, `wit_interface` and `wit_world`. On HEAD the 15 existing rows match those columns exactly.
- Merge `macro_layer_stages_each_delegate_to_their_sdk_trait_method` and `macro_prepass_stages_each_delegate_to_their_sdk_trait_method` into a strengthened `macro_routes_supported_stages_into_trait_methods`:
  - For every WIT-backed `STAGES` row, assert that the source contains `<#self_ty as ::slicer_sdk::traits::{trait_name}>::{method}(`.
  - Keep the `run_support_geometry_with_analysis` alternate spelling for `PrePass::SupportGeometry`, and move its justification comment over verbatim.
  - The old test only checked that each trait path appeared once anywhere. The union of the old 8 layer and 4 prepass cases is a subset of the 16 derived rows, which add `run_anchored_events`, `run_finalization`, `run_gcode_postprocess` and `run_text_postprocess`. 15 delegation strings were verified present on HEAD directly; SupportGeometry is present under its `run_support_geometry_with_analysis` spelling.

KEEP-review markers and regression inputs:

| Test | Regression input |
|---|---|
| `macro_has_stage_dispatch_for_all_delivered_worlds` | A stage mapped to the wrong `StageGlueKind` in `resolve_stage_glue`, or a tier-trait fallback reintroduced |
| `macro_emits_world_builder_for_each_supported_world` | A per-stage builder deleted, or retired tier-world glue (`build_layer_world_glue`, `build_prepass_world_glue`) reintroduced. This is a migration-absence guard. |
| `macro_emits_wit_bindgen_generate_for_all_world_names` | A world loading a non-canonical WIT path or an unqualified `Guest` path |
| `macro_emits_export_registration_for_every_world_component` | A missing `export!`, or a second `fn run(` in a `Guest` impl |
| `macro_no_longer_emits_placeholder_shim_for_supported_worlds` | The `real_glue_world.is_some()` placeholder gate removed |
| `macro_groups_flat_paint_stroke_vertices_into_triangle_triplets` | The degenerate per-point triangle mapping reintroduced. This is a migration-absence guard. |
| `macro_finalization_covers_run_finalization` | The finalization `Guest` impl not routing to `run_finalization` |
| `macro_config_adapter_is_shared_across_worlds` | Per-world copies of `__slicer_adapt_config` replacing the shared preamble |

**`postpass_text_glue_tdd.rs`**

- Strengthen `macro_inline_wit_configures_typed_config_view_resource`. Both of its assertions are trivially true today, because `src.contains("include") && src.contains("config.wit")` and `|| src.contains("config.wit")` match any file that mentions `config.wit`. Replace them with three exact anchors:
  1. The macro source contains `include_str!("../../slicer-schema/wit/deps/config.wit")`. This is the canonical single-source include in `emit_world_preamble`.
  2. The canonical `crates/slicer-schema/wit/deps/config.wit`, read through `CARGO_MANIFEST_DIR`, declares `resource config-view` with `get-string: func(key: string) -> option<string>` and `keys: func() -> list<string>`. Normalise whitespace before matching, because the file aligns `keys:` with padding.
  3. The canonical `postpass-text-postprocess.wit` contains `use slicer:config/config-types.{config-view};` and the `config: config-view` run parameter.

  The behavioural survivor is `macro_authored_guest_round_trips_typed_config_string_value` (`slicer-runtime` `contract`).
- Tighten `macro_imports_config_value_from_config_types_interface` to the one live anchor, `use #ns_path as __SlicerWitConfigValue;`. Its first disjunct, `postpass_world::config_types::ConfigValue`, has 0 matches on HEAD and is dead text.
- KEEP-review markers:

  | Test | Regression input |
  |---|---|
  | `macro_emits_wit_bindgen_generate_for_postpass_text_world` | The canonical WIT path, the world preamble name, or the canonical package/interface/world/export declaration drifting |
  | `macro_wires_user_trait_into_run_text_postprocess_export` | `Guest::run` not forwarding `&module, &gcode_text, &ir_config` |
  | `macro_skips_placeholder_shim_for_postpass_text_stage` | A placeholder `#[export_name] -> i32 { 0 }` shim re-emitted for the text stage |

### Survivor map (every retirement or merge)

| Retired / merged | File | Surviving coverage |
|---|---|---|
| `test_10_async_function_handling` | `module_test_tdd.rs` | none needed (a constant assertion); `test_12_parameterless_function_is_callable` (positive compile witness); async/inputs handling recorded as a follow-up |
| `test_08_*` pair | `module_test_tdd.rs` | `test_02_macro_preserves_function_body` |
| `test_09_*` (4 fns) | `module_test_tdd.rs` | the remaining same-module `#[module_test]` fixtures (compile); `test_02` |
| `test_14_fn_b_reads_state` | `module_test_tdd.rs` | none needed (its check could not fail); the load-bearing post-unwind `!mesh_source_installed()` in `test_14_state_isolation`; `test_07_macro_generates_global_state_reset` (reset before body) |
| `test_11_*` pair | `module_test_tdd.rs` | `test_02`, `test_04_macro_generates_mock_host_setup`, `test_05_macro_generates_mock_host_teardown` |
| `custom_variant_chain_is_skipped_without_panicking` (file deleted) | `variant_chain_boundary_tdd.rs` | none: it exercised no production code; follow-up recorded |
| `typed_schema_exports_are_deterministic_across_invocations` | `binding_surface_tdd.rs` | `typed_schema_const_mirrors_string_accessors_for_layer_infill`, `layer_module_wit_exports_only_detected_stage`, `binding_schema_json_captures_full_export_surface` (export-name pin) |
| `std::ptr::eq` assertion | `binding_surface_tdd.rs` | the `assert_eq!(via_const, via_fn)` in the same test |
| `macro_layer_stages_each_delegate_to_their_sdk_trait_method`, `macro_prepass_stages_each_delegate_to_their_sdk_trait_method` | `all_worlds_glue_tdd.rs` | the strengthened `macro_routes_supported_stages_into_trait_methods` (16 derived rows, a superset) |

### Census (before → after)

The counts were derived on 2026-11-27 from `-- --list --format terse`, captured in `target/test-output-19.log`, and from `grep -c '^\s*#\[test\]'`. The implementer must re-derive them at the start of the work.

- **Targets.** The committed key lists 7 slicer-macros targets, which match the 7 live `cargo metadata` targets. Deleting `variant_chain_boundary_tdd.rs` removes the auto-discovered `variant_chain_boundary_tdd` target. It has no `[[test]]` stanza in `crates/slicer-macros/Cargo.toml`. After this packet the key lists 6 entries.
- **Per-file counts:**

  | File | `#[test]` before → after | `--list` roster before → after |
  |---|---|---|
  | `module_test_tdd.rs` | 14 → 10 | 29 → 19. The 15 `#[module_test]` fixtures drop to 9. |
  | `variant_chain_boundary_tdd.rs` | 1 → file deleted | 1 → target gone |
  | `binding_surface_tdd.rs` | 21 → 20 | 21 → 20 |
  | `all_worlds_glue_tdd.rs` | 11 → 10 | 11 → 10 |
  | `postpass_text_glue_tdd.rs` | 5 → 5 | 5 → 5 |
  | `crates/slicer-wasm-host/tests/contract/seam_plan_harvest_custom_paint_value_tdd.rs` | 2 → 2 (comment only) | unchanged |

### Constraints

- Test-only. `crates/slicer-macros/src/lib.rs` must be byte-identical to HEAD at the close: `git diff --quiet -- crates/slicer-macros/src`.
- No canonical pin is loosened. Every `infill@2.0.0#run` occurrence outside the retired test stays.
- Guest freshness: no guest source or `src/` file is edited, so guest fingerprints do not change. No guest test is touched, so `cargo xtask build-guests --check` is not a gate here. The AC-N1 and AC-N2 scratch mutations edit `crates/slicer-macros/src/lib.rs` only temporarily, and the content hash returns to HEAD after the revert.

## Acceptance criteria

All commands run from the workspace root after `set -o pipefail; mkdir -p target`.

- **AC-1** The retired `module_test_tdd` names no longer register, and the roster lists `19` tests:
  - `cargo test -p slicer-macros --test module_test_tdd -- --list --format terse 2>&1 | tee target/test-output.log`
  - `! grep -E '^test_(08|09|10|11)_' target/test-output.log` succeeds.
  - `grep -c ': test$' target/test-output.log` prints `19`.
  - `! grep -q 'test_14_fn_b_reads_state' target/test-output.log` succeeds.
- **AC-2** `test_06_macro_generates_panic_handler` asserts the child-process `[captured warn] test_06_panic_marker` stderr line, and passes. `test_06_fn_panic_handler` passes as a `should_panic` test:
  - `rg -q '\[captured warn\] test_06_panic_marker' crates/slicer-macros/tests/module_test_tdd.rs`
  - `cargo test -p slicer-macros --test module_test_tdd -- test_06_ 2>&1 | tee target/test-output.log` reports `2 passed`.
- **AC-3** `test_14_state_isolation` uses `catch_unwind`, asserts that the mesh source is cleared after the panicking fixture unwinds, and passes. `TEST_14_STATE` and `TEST_14_B_SAW_SOURCE` are gone, and the A flag is thread-local:
  - `! rg -q 'TEST_14_STATE\b|TEST_14_B_SAW_SOURCE' crates/slicer-macros/tests/module_test_tdd.rs`
  - `rg -q 'thread_local!' crates/slicer-macros/tests/module_test_tdd.rs`
  - `rg -q 'catch_unwind' crates/slicer-macros/tests/module_test_tdd.rs`
  - `cargo test -p slicer-macros --test module_test_tdd -- test_14_ 2>&1 | tee target/test-output.log` reports `2 passed`.
- **AC-4** The whole `module_test_tdd` target is green: `cargo test -p slicer-macros --test module_test_tdd 2>&1 | tee target/test-output.log` reports `19 passed; 0 failed`. `test_13_result_return_type_supported` carries a `// test-quality: compile witness` waiver: `rg -q 'test-quality: compile witness — sole check that #\[module_test\] preserves a Result' crates/slicer-macros/tests/module_test_tdd.rs`.
- **AC-5** `variant_chain_boundary_tdd` is gone and nothing points at it:
  - `test ! -e crates/slicer-macros/tests/variant_chain_boundary_tdd.rs`
  - `! rg -q 'variant_chain_boundary_tdd' crates` succeeds.
  - `cargo test -p slicer-macros --test variant_chain_boundary_tdd 2>&1 | tee target/test-output.log` fails with `no test target named`.
- **AC-6** `binding_surface_tdd` lists `20` tests, all passing, and no longer registers `typed_schema_exports_are_deterministic_across_invocations`. `typed_schema_associated_const_is_identical_to_accessor` keeps its value equality and has no `ptr::eq`:
  - `cargo test -p slicer-macros --test binding_surface_tdd 2>&1 | tee target/test-output.log` reports `20 passed`.
  - `! grep -q typed_schema_exports_are_deterministic_across_invocations target/test-output.log` succeeds.
  - `! rg -q 'ptr::eq' crates/slicer-macros/tests/binding_surface_tdd.rs` succeeds.
  - `rg -c 'infill@2\.0\.0#run' crates/slicer-macros/tests/binding_surface_tdd.rs` prints at least `4`.
- **AC-7** `all_worlds_glue_tdd` lists `10` tests, all passing, including `delivered_worlds_match_wit_backed_stage_table`. `DELIVERED_WORLDS` has a `Layer::AnchoredEvents` row:
  - `cargo test -p slicer-macros --test all_worlds_glue_tdd 2>&1 | tee target/test-output.log` reports `10 passed`.
  - `rg -q 'stage_id: "Layer::AnchoredEvents"' crates/slicer-macros/tests/all_worlds_glue_tdd.rs`
  - `cargo test -p slicer-macros --test all_worlds_glue_tdd -- delivered_worlds_match_wit_backed_stage_table --exact 2>&1 | tee target/test-output.log` reports `1 passed`.
- **AC-8** `postpass_text_glue_tdd` reports `5 passed`, and the two strengthened tests use exact anchors:
  - `rg -qF 'include_str!("../../slicer-schema/wit/deps/config.wit")' crates/slicer-macros/tests/postpass_text_glue_tdd.rs`
  - `rg -qF 'use #ns_path as __SlicerWitConfigValue;' crates/slicer-macros/tests/postpass_text_glue_tdd.rs`
  - `! rg -q 'postpass_world::config_types::ConfigValue' crates/slicer-macros/tests/postpass_text_glue_tdd.rs` succeeds.
  - `cargo test -p slicer-macros --test postpass_text_glue_tdd 2>&1 | tee target/test-output.log`
- **AC-9** Every kept glue guard carries its marker. `rg -c 'KEEP-review \(macros\)' crates/slicer-macros/tests/all_worlds_glue_tdd.rs` prints `8`, and the same command on `postpass_text_glue_tdd.rs` prints `3`.
- **AC-10** The production source is untouched: `git diff --quiet -- crates/slicer-macros/src` succeeds, and the wasm-host edit is comment-only: `git diff -U0 -- crates/slicer-wasm-host/tests/contract/seam_plan_harvest_custom_paint_value_tdd.rs | grep -E '^[+-][^+-]' | grep -vE '^[+-]//!'` prints nothing.
- **AC-11** The census key `slicer-macros` equals the live `cargo metadata` test-target set, 6 entries:
  ```
  cargo metadata --no-deps --format-version 1 | python -c "import json,sys; m=json.load(sys.stdin); live=sorted((t['name'],t.get('required-features') or []) for p in m['packages'] if p['name']=='slicer-macros' for t in p['targets'] if 'test' in t['kind']); c=sorted((e['target'],e['required']) for e in json.load(open('docs/specs/test-quality-remediation-census.json'))['slicer-macros']); sys.exit(live!=c or len(live)!=6)"
  ```
- **AC-12** The plan §7 row is updated: `grep -E '^\| macros \| done' docs/specs/test-quality-remediation-plan.md`
- **AC-N1** The repaired `test_06` rejects a missing panic hook.
  1. In a scratch edit that is not committed, delete the `::slicer_sdk::test_support::install_panic_handler();` line from the no-return-type branch of `generate_module_test_impl`.
  2. Run `cargo test -p slicer-macros --test module_test_tdd -- test_06_macro_generates_panic_handler --exact 2>&1 | tee target/test-output.log`. It must report `1 failed`.
  3. Revert the edit, then `git diff --quiet -- crates/slicer-macros/src`.
- **AC-N2** The repaired `test_14` rejects a teardown that does not run during unwinding.
  1. In a scratch edit that is not committed, empty the body of `__SlicerTestGuard`'s `drop` in the no-return-type branch.
  2. Run `cargo test -p slicer-macros --test module_test_tdd -- test_14_state_isolation --exact 2>&1 | tee target/test-output.log`. It must report `1 failed`.
  3. Revert the edit, then `git diff --quiet -- crates/slicer-macros/src`.
- **AC-N3** The roster derivation rejects a missing world. In a scratch edit, delete the `Layer::AnchoredEvents` row from `DELIVERED_WORLDS`. `cargo test -p slicer-macros --test all_worlds_glue_tdd -- delivered_worlds_match_wit_backed_stage_table --exact 2>&1 | tee target/test-output.log` must report `1 failed`. Restore the row, then re-run AC-7 and confirm it passes.

## Verification

- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality --report crates/slicer-macros/tests crates/slicer-wasm-host/tests/contract/seam_plan_harvest_custom_paint_value_tdd.rs`: 0 unwaived findings
- `set -o pipefail; cargo test -p slicer-macros --no-fail-fast 2>&1 | tee target/test-output.log`. Reconcile the binary count against the 6 remaining test targets plus the lib and doc-test binaries. `slicer-macros` has no gated targets. Its `slicer-sdk` dev-dependency enables `features = ["test"]`, so a bare `-p slicer-macros` run compiles every target.
- `set -o pipefail; cargo test -p slicer-runtime --test contract -- macro_authored_guest_round_trips_typed_config_string_value 2>&1 | tee target/test-output.log` reports `1 passed`. This is the behavioural survivor for the typed-config guard. It loads a guest: run `cargo xtask build-guests` first, as the plan's operational precondition requires, and judge any guest failure by `cargo xtask build-guests --check`'s exit code.

## Docs impact

- `docs/specs/test-quality-remediation-plan.md` §7 `macros` row (AC-12)
- `docs/specs/test-quality-remediation-census.json` `slicer-macros` key (AC-11)
- None for `docs/05_module_sdk.md` § `#[module_test]`. It documents setup, panic-handler installation and reset, which stay true. It makes no async claim.

## Open questions

- [FWD] Follow-up, not this packet: `generate_module_test_impl` (`crates/slicer-macros/src/lib.rs`) accepts `async fn` and fns with parameters, and silently drops both, emitting `fn #fn_name() #fn_output`. It should reject them with a `syn::Error` span. The approved decision adds no compile-fail harness, so this needs its own packet.
- [FWD] Follow-up, not this packet: the four macro `PaintValue::Custom` conversion sites disagree. Slice-postprocess `__slicer_ir_region_key_to_wit` skips the update, and seam planning returns fatal code 12. The two separate `__slicer_ir_variant_chain_to_wit` definitions, one in `build_prepass_support_geometry_glue` and one in `layer_stage_helpers`, both degrade to `ToolIndex(0)`. None has a test. Production evidence needs a seam-planning (or slice-postprocess) test guest that emits a `Custom` variant chain, plus a host dispatch assertion. That belongs with the wasm-host or runtime rows (#23 / #26) or a dedicated packet, and the direction to standardise on is a product decision.
- [FWD] If the AC-N1, AC-N2 or AC-N3 scratch mutation does not make its test fail, the repaired oracle is wrong. Redesign it; never weaken the mutation.
- [FWD] If `--nocapture` output ordering makes the AC-2 stderr assertion flaky on some platform, keep the child-process design and match on stderr only. Never fall back to an in-process `set_hook`.

## Deviations

Recorded at implementation. Where an item conflicts with the sections above, this section describes what was done.

- **Order of work.** Steps 1 to 8 were run as written, and AC-1 to AC-12 and AC-N1 to AC-N3 held on that tree. The user then asked for no gaps, so the items below followed.
- **Superseded scope.** The "Out" lines for `crates/slicer-macros/src/lib.rs`, `slicer_module_tdd.rs` and `smoke.rs`, the "Test-only" constraint and AC-10's `git diff --quiet -- crates/slicer-macros/src` no longer hold. `cargo xtask build-guests` is now a gate. The "Out: any new dependency" line is narrowed to external dependencies: the new `custom-paint-*` test guests are in-workspace crates and dev-dependencies of `slicer-wasm-host`. AC-11 names 6 targets; deleting `smoke.rs` leaves 5. AC-7 names 10 tests; `all_worlds_glue_tdd` now runs 14, adding the `Custom` paint source guards (waived with `// test-quality:`, not `KEEP-review`, so AC-9's counts of 8 and 3 still hold). The "Census (before → after)" table covers Steps 1 to 8 only.
- **Docs impact.** The "Docs impact" section is superseded for `docs/05_module_sdk.md`: it, `docs/02_ir_schemas.md` and `docs/03_wit_and_manifest.md` now document the rejected `#[module_test]` signatures or the `Custom` output rule. `docs/testing/proptest-rollout-evidence.md` notes the two deleted test files.
- **`#[module_test]` rejection.** `async`, parameters, generics, `where` clauses, `unsafe`, `const`, ABI, variadics and attribute arguments are now spanned compile errors (`expand_module_test`, `reject_unsupported_signature`), covered by native unit tests in `src/`. No compile-fail harness was added.
- **`PaintValue::Custom` (user decision: fatal on guest outputs).** Every guest-to-host conversion, wall feature flags included, returns `ModuleError { code: 12, fatal: true }` on the wasm and native legs. The rule lives in `slicer_sdk::paint_wire`. The WIT is unchanged. Behaviour is covered by `custom_paint_guest_output_fatal_tdd` with new `custom-paint-*` test guests. The support-plan query key and the three postprocess drains also have source guards; the postprocess worlds are driven behaviourally too, the query key is not (host views never carry `Custom`). The wasm perimeter drain converts the resolved-seam origin chain, without sending the seam, so both legs reject it. A paint error takes precedence over the module's own error in every stage except `Layer::Support`; both orders are tested on both legs. The four-site table above omits a fifth site, `__slicer_ir_paintvalue_to_wit`, which trapped on `unreachable!`.
- **Delegation guard.** As specified, `macro_routes_supported_stages_into_trait_methods` could not detect a lost wasm delegation, because every string also occurs in the native adapter. It now checks each leg separately.
- **Further test repairs.** `test_07_macro_generates_global_state_reset` had the cross-thread race described for `test_14`; it and the `test_02` / `test_04` meta-tests use thread-local flags. `test_20_all_documented_stages_covered_by_macro` and `typed_schema_covers_every_world` derive from `STAGES`. `macro_config_adapter_is_shared_across_worlds` now rejects per-world copies. The stage-to-glue mapping and the five `#[slicer_module]` rejection paths have native tests (`expand_slicer_module`). Unused crate-level `allow`s and stale comments were removed.
- **Further retirements and survivors.** `test_14_module_state_initialized`, `test_07_valid_impl_compiles_and_runs` and `test_09_result_types_handled_correctly`: `test_02_macro_preserves_impl_methods`. `test_01_macro_applies_to_layer_module_impl`: `test_03_macro_generates_entry_point`. `smoke_uses_placeholder_macros` (file `smoke.rs` deleted): `test_22_bare_attribute_keeps_plain_layer_composition` and `test_02_macro_preserves_function_body`.
- **Older failures found during validation, and fixed.** `host_bindgen_paths_target_shared_root` (stale hand-maintained count), `support_chain_reaches_planners_renderers_and_output` (fixture required defaults for host-owned `belt_*` keys), `paint_stroke_vertices_move_with_item_transform` (stale stroke fixture) and a renamed field in `whole_print_input_driver.rs`.
- **Open questions.** Resolved: the `#[module_test]` follow-up and the `Custom` guest-output follow-up. The AC-N redesign and AC-2 flakiness conditions did not arise.
- **Still open.** Host-to-guest conversion still turns `Custom` into `ToolIndex(0)` on wasm, while some native views pass it through, so a module echoing such a chain fails natively only. Three `preparation-test-fixtures` contract tests need the historical `target/preparation-pilot/plain-before.component.wasm`. Outside this packet: the wasm perimeter drain does not send `set_resolved_seam`; the finalization WIT `region-key` has no variant chain; neither leg drains segment-annotation updates; `slicer-model-io` applies the root-node subdivision check to `paint_color` only. `paint_semantic_custom_payload_roundtrip` and `paint_semantic_custom_empty_string_roundtrip` (`macro_all_worlds_roundtrip_tdd.rs`) compare test-local conversions only; their repair is planned in `test-quality-remediation_24_runtime-registration-and-merges`.
