# Implementation Plan: macros

Every edit is test-only. `crates/slicer-macros/src/lib.rs` must be byte-identical to HEAD after every step. The AC-N scratch mutations are reverted before the step closes. Every test command starts with `set -o pipefail; mkdir -p target` and tees to `target/test-output.log`. Read results from the log; never re-run a test to see more output.

Before Step 1, record two baselines and reconcile both at the close against the packet's census table:
- `cargo test -p slicer-macros --test <bin> -- --list --format terse` for `module_test_tdd`, `binding_surface_tdd`, `all_worlds_glue_tdd`, `postpass_text_glue_tdd` and `variant_chain_boundary_tdd`;
- `grep -c '^\s*#\[test\]'` for each of those files.

## Step 1: Retire the constant and decorative `#[module_test]` tests

- Objective: remove the tests that cannot fail for a macro defect, and trim the decorative lines.
- Surface: `crates/slicer-macros/tests/module_test_tdd.rs`.
  - Delete these tests, and each one's section banner:
    - `test_10_async_function_handling`, including its policy comment block
    - `test_08_generated_test_compiles_and_runs`, plus `test_08_fn_compile_and_run` and `TEST_08_RESULT`
    - `test_09_multiple_tests_coexist`, plus `test_09_fn_a`, `test_09_fn_b`, `test_09_fn_c` and the three `TEST_09_*_RAN` statics
    - `test_11_setup_teardown_order`, plus `test_11_fn_order_verification` and `TEST_11_ORDER`
  - In `test_fn_body_preservation`, delete `let x = 1 + 1; assert_eq!(x, 2);`.
  - In `test_13_result_return_type_supported`:
    - Bind `let expanded: fn() -> Result<(), TestError> = test_13_fn_result_return;` and call it through `expanded`.
    - Precede the fn with `// test-quality: compile witness — sole check that #[module_test] preserves a Result return type (has_return_type branch of generate_module_test_impl)`.
  - Drop `AtomicU32` from the `use` line if it becomes unused.
  - Keep the crate-level `#![allow(...)]` list unless clippy reports an unused lint allowance.
- Verify: `cargo test -p slicer-macros --test module_test_tdd 2>&1 | tee target/test-output.log` reports `20 passed`. Step 3 retires one more fixture, which brings it to 19.
- Done when: AC-1 holds.

## Step 2: Real panic-hook evidence for `test_06`

- Objective: prove that `install_panic_handler` runs, by observing the hook's own `[captured warn]` drain output.
- Surface: `crates/slicer-macros/tests/module_test_tdd.rs`.
  - `test_06_fn_panic_handler`:
    - Mark it `#[module_test]`, then `#[should_panic(expected = "test_06 deliberate panic")]`.
    - The body calls `host::log_warn("test_06_panic_marker")`, then `panic!("test_06 deliberate panic")`.
  - `test_06_macro_generates_panic_handler`:
    - Spawn `std::process::Command::new(std::env::current_exe().unwrap())` with `["test_06_fn_panic_handler", "--exact", "--nocapture", "--test-threads=1"]`.
    - Assert that `status.success()` holds.
    - Assert that stdout contains `1 passed`.
    - Assert that stderr contains `[captured warn] test_06_panic_marker`.
    - Include both streams in the failure messages.
  - Replace the old "observable assertion is simply that the body runs" comments with one sentence explaining the `[captured` prefix (see the packet's design notes).
- Verify:
  - `cargo test -p slicer-macros --test module_test_tdd -- test_06_ 2>&1 | tee target/test-output.log` reports `2 passed`.
  - Then run AC-N1's scratch mutation. It must fail. Revert it, then check `git diff --quiet -- crates/slicer-macros/src`.
- Done when: AC-2 and AC-N1 hold.

## Step 3: Repair `test_14_state_isolation`

- Objective: replace the unasserted manual-reset test with a falsifiable check that the guard clears the mesh source during unwinding.
- Surface: `crates/slicer-macros/tests/module_test_tdd.rs`.
  - Delete `TEST_14_STATE` and the fixture `test_14_fn_b_reads_state`. Its check could not fail, because `reset_global_state` clears the source before its body runs.
  - Add a thread-local flag: `thread_local! { static TEST_14_A_SAW_SOURCE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }`. It must not be a global `AtomicBool`: the harness's standalone run of the fixture, on another thread, could otherwise satisfy the population check.
  - `test_14_fn_a_modifies_state`:
    - Mark it `#[module_test]`, then `#[should_panic(expected = "test_14 deliberate panic")]`.
    - The body calls `host_test_support::install_mesh_source(DummyMeshSource)`, sets this thread's `TEST_14_A_SAW_SOURCE` to `mesh_source_installed()`, then panics.
  - `test_14_state_isolation`:
    - Reset this thread's A flag.
    - Assert that `std::panic::catch_unwind(test_14_fn_a_modifies_state).is_err()`.
    - Assert this thread's A flag.
    - Assert `!mesh_source_installed()`.
    - Every assertion message names the seam it checks.
  - Delete the TASK-041 comments.
- Verify:
  - `cargo test -p slicer-macros --test module_test_tdd -- test_14_ 2>&1 | tee target/test-output.log` reports `2 passed`.
  - The full target reports `19 passed`.
  - Run AC-N2's scratch mutation. It must fail. Revert it, then check `git diff --quiet -- crates/slicer-macros/src`.
- Done when: AC-1, AC-3, AC-4 and AC-N2 hold.

## Step 4: Retire the variant-chain mirror test

- Objective: delete the test that checks a local copy rather than production, and fix the one pointer to it.
- Surface:
  - Delete `crates/slicer-macros/tests/variant_chain_boundary_tdd.rs`. The target is auto-discovered, so there is no `Cargo.toml` stanza to remove.
  - In the module doc of `crates/slicer-wasm-host/tests/contract/seam_plan_harvest_custom_paint_value_tdd.rs`, replace the final paragraph ("The IR-side `Custom`-rejection regression coverage lives in …"). The new text says that the macro guest-side `Custom` boundaries are `wasm32`-only glue with no native test, and that the gap is a recorded follow-up of `docs/spec_packets/test-quality-remediation_19_macros`. Change comments only.
- Verify:
  - `cargo check -p slicer-macros --all-targets` and `cargo check -p slicer-wasm-host --all-targets` pass.
  - The AC-5 and AC-10 commands pass.
- Done when: AC-5 holds.

## Step 5: binding-surface determinism and associated-const review

- Objective: remove the self-referential determinism test and the address-identity assertion on unspecified behaviour.
- Surface: `crates/slicer-macros/tests/binding_surface_tdd.rs`.
  - Delete `typed_schema_exports_are_deterministic_across_invocations`.
  - In `typed_schema_associated_const_is_identical_to_accessor`:
    - Delete the `std::ptr::eq` assertion and keep `assert_eq!(via_const, via_fn)`.
    - Rewrite the comment to say that the accessor must return a value equal to the const, so host paths that name only the function stay in sync. Note that address identity of a const reference is not guaranteed (Rust Reference, Constant items).
    - Add `// KEEP-review (macros): an accessor emitted as a separate, drifting struct literal`.
- Verify: `cargo test -p slicer-macros --test binding_surface_tdd 2>&1 | tee target/test-output.log` reports `20 passed`.
- Done when: AC-6 holds.

## Step 6: Derive the all-world roster and delegation

- Objective: stop the hand-maintained rosters drifting from `slicer_schema::STAGES`.
- Surface: `crates/slicer-macros/tests/all_worlds_glue_tdd.rs`.
  - Append the `Layer::AnchoredEvents` `DeliveredWorld` row. Its exact values are in the packet's "Glue guards" notes.
  - Add `delivered_worlds_match_wit_backed_stage_table`:
    - Collect the `stage_id` set of `slicer_schema::STAGES` rows with a non-empty `wit_package`. Assert it is nonempty and equals the `DELIVERED_WORLDS` `stage_id` set.
    - For each row, look up `slicer_schema::stage_by_id` and assert that `package == wit_dir`, `interface == wit_interface` and `world == wit_world`.
    - Messages name the stage id.
  - Rewrite `macro_routes_supported_stages_into_trait_methods`:
    - Iterate the WIT-backed `STAGES` rows. For each one, require `format!("<#self_ty as ::slicer_sdk::traits::{}>::{}(", s.trait_name, s.method)` in the source.
    - For `PrePass::SupportGeometry` only, also accept `run_support_geometry_with_analysis`. Move the existing justification comment over verbatim.
    - Assert that the iterated population is nonempty.
  - Delete `macro_layer_stages_each_delegate_to_their_sdk_trait_method` and `macro_prepass_stages_each_delegate_to_their_sdk_trait_method`, with their doc comments.
  - Add one `// KEEP-review (macros): <regression input>` line above each of the 8 tests listed in the packet's table.
  - Correct the module-doc path to `crates/slicer-runtime/tests/contract/macro_all_worlds_roundtrip_tdd.rs`.
- Verify:
  - `cargo test -p slicer-macros --test all_worlds_glue_tdd 2>&1 | tee target/test-output.log` reports `10 passed`.
  - Run AC-N3's scratch row deletion. It must fail. Restore the row.
- Done when: AC-7, AC-9 (all-worlds half) and AC-N3 hold.

## Step 7: Strengthen the postpass-text typed-config guards

- Objective: replace the trivially true disjunctions with exact canonical anchors.
- Surface: `crates/slicer-macros/tests/postpass_text_glue_tdd.rs`.
  - Rewrite `macro_inline_wit_configures_typed_config_view_resource` with the three anchors in the packet. Read the two canonical WIT files through `PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../slicer-schema/wit/deps/...")`. Use the same `fs::read_to_string(...).expect(...)` shape as `macro_emits_wit_bindgen_generate_for_postpass_text_world`, so a missing file fails loudly. Collapse runs of whitespace before matching the `config-view` accessor lines.
  - `macro_imports_config_value_from_config_types_interface`: assert only `src.contains("use #ns_path as __SlicerWitConfigValue;")`.
  - Add `// KEEP-review (macros): <regression input>` above the other 3 tests, as listed in the packet.
  - Correct the module-doc path to `crates/slicer-runtime/tests/contract/macro_postpass_text_roundtrip_tdd.rs`.
- Verify: `cargo test -p slicer-macros --test postpass_text_glue_tdd 2>&1 | tee target/test-output.log` reports `5 passed`.
- Done when: AC-8 and AC-9 hold.

## Step 8: Census, ledger and gates

- Objective: record the wave.
- Surface:
  - `docs/specs/test-quality-remediation-census.json`:
    - Regenerate only the `slicer-macros` key from `cargo metadata --no-deps --format-version 1`, as 6 `{target, required}` entries sorted by target. `variant_chain_boundary_tdd` is gone.
    - Preserve every other key and the file's existing formatting style.
  - `docs/specs/test-quality-remediation-plan.md` §7: replace `| macros | open | — | — | — | — |` with one concise row starting `| macros | done`. The row lists:
    - **Retired/changed symbols:** the Step 1–7 retirements and repairs.
    - **Surviving coverage:** see the survivor map in this packet.
    - **Validation:** `cargo test -p slicer-macros --no-fail-fast`.
    - **Remaining gap:** the `#[module_test]` async/inputs follow-up, the `PaintValue::Custom` guest-boundary follow-up, and `drain_back_forwards_merge_ops`, which was relocated to row #26.
- Verify:
  - AC-10, AC-11 and AC-12 commands.
  - `cargo check --workspace --all-targets`.
  - `cargo clippy --workspace --all-targets -- -D warnings`.
  - `cargo xtask check-literals`.
  - `cargo xtask check-test-quality --report crates/slicer-macros/tests crates/slicer-wasm-host/tests/contract/seam_plan_harvest_custom_paint_value_tdd.rs`: 0 unwaived findings.
  - `set -o pipefail; cargo test -p slicer-macros --no-fail-fast 2>&1 | tee target/test-output.log`.
  - Run `cargo xtask build-guests` (the operational precondition). Then run `set -o pipefail; cargo test -p slicer-runtime --test contract -- macro_authored_guest_round_trips_typed_config_string_value 2>&1 | tee target/test-output.log`, which must report `1 passed`.
  - Reconcile the per-file counts and the binary count against the packet's census section.
- Done when: every Verification item in packet.spec.md passes.
