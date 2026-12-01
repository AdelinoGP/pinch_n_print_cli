# Implementation Plan: scheduler

Every step changes test code only. A step that exposes a production defect stops and files the defect under Open questions; it does not fix the defect. Every cargo run tees to `target/test-output.log` under `set -o pipefail`. Read results from the log, never by re-running. Any `scheduler_integration` run is preceded by `cargo build -p pnp-cli`, because `pnp_cli_locator::pnp_cli_bin` panics on an absent or stale binary.

## Step 1: Baseline

- Objective: re-derive the counts the census and AC-11 reconcile against.
- Surface: none edited.
- Verify:
  1. `cargo xtask build-guests --check`, judged by exit code.
  2. `cargo build -p pnp-cli`
  3. `set -o pipefail; cargo test -p slicer-scheduler --lib --test scheduler_unit --test scheduler_integration --test scheduler_contract --test stage_order_tdd -- --list 2>&1 | tee target/test-output.log; grep -E '^[0-9]+ tests' target/test-output.log`
  4. `grep -c '#\[test\]'` on each edited file named in the packet's Census section.
  5. `git rev-parse HEAD > target/tqr22-base.sha`, then `git status --porcelain -- crates/slicer-scheduler docs/specs/test-quality-remediation-census.json`. That status must be empty; if it is not, record the pre-existing dirty paths so AC-N2 can discount them.
- Done when: the base SHA is recorded. If the five binary counts, the per-file `#[test]` counts, or the step-5 status differ from the packet's 2026-11-27 baseline (57 / 43 / 92 / 27 / 2; clean status), record the differences in `## Deviations`. Either way, create a `## Deviations` section at the end of `packet.spec.md` if it is absent, because Steps 6 and 8 always append to it. Keep a copy of the list output: `cp target/test-output.log target/tqr22-before.log`.

## Step 2: `manifest.rs` builder parameterization and `validation.rs` fold

- Objective: one identity helper for the `manifest::tests` fixtures; make the decorative setter observable; give the report test a warnings-only contrast.
- Surface:
  - `crates/slicer-scheduler/src/manifest.rs` `mod tests`:
    - Add `fn builder(id: &str, stage: &str, wasm: &str) -> LoadedModuleBuilder`. It sets `SemVer { 1, 0, 0 }`, `slicer_schema::TIER_LAYER` and `PathBuf::from(wasm)`.
    - Route `loaded_module_builder_round_trips_minimal_fields`, `loaded_module_builder_carries_optional_fields`, `synthetic_module` and `module_schema_fields_carry_a_preset_scope` through it. Keep each site's existing id, stage and wasm path.
    - In `loaded_module_builder_carries_optional_fields`, change `.placeholder_wasm(false)` to `.placeholder_wasm(true)` and add `assert!(module.placeholder_wasm)`.
  - `crates/slicer-scheduler/src/validation.rs` `mod tests` `report_groups_errors_and_warnings_by_severity`:
    - First, a warnings-only report (`push_warning(DeadWrites, NotImplemented)`) asserts `is_valid()`.
    - Then push one error (`CycleDetection`) and assert `!is_valid()`.
    - Assert `errors[0].pass == DagValidationPass::CycleDetection`, `errors[0].level == DiagnosticLevel::Error`, `warnings[0].pass == DagValidationPass::DeadWrites` and `warnings[0].level == DiagnosticLevel::Warning`. Import `crate::manifest::DiagnosticLevel`.
- Verify: `set -o pipefail; cargo test -p slicer-scheduler --lib -- manifest::tests validation::tests 2>&1 | tee target/test-output.log` reports `15 passed`.
- Done when: AC-5 and AC-6 hold.

## Step 3: `execution_plan.rs` support-family table

- Objective: collapse the six one-input `support_type` tests into one row table that keeps the unknown fallback and asserts candidates and selection separately.
- Surface: `crates/slicer-scheduler/src/execution_plan.rs` `mod dedup_tests`:
  - Delete the six `support_type_*` tests named in the packet's survivor map.
  - Add `support_type_family_table_retains_both_holders_and_selects_family`, using the rows locked in the packet's Design notes.
  - For each row, build a fresh two-holder fixture: `loaded("com.core.traditional-support", "Layer::Support", &["support-generator", "support-family:traditional"])` and the tree twin.
  - Call `dedup_same_claim_modules(&mut modules, &mut diagnostics, None, false, row.support_type)`.
  - Assert that the sorted kept ids equal `["com.core.traditional-support", "com.core.tree-support"]` and that `diagnostics.is_empty()`.
  - Assert `super::select_support_family(row.support_family, row.support_type) == row.expected`. Every message includes the row's `{:?}`.
  - Leave `support_type_preferred_module_not_among_candidates_keeps_alphabetical_default` untouched.
- Verify: `set -o pipefail; cargo test -p slicer-scheduler --lib -- execution_plan::dedup_tests 2>&1 | tee target/test-output.log` reports `10 passed`.
- Done when: AC-1 holds.

## Step 4: unit bucket parameterization (`stage_canon_seam_support_tdd`, `execution_plan_tdd`)

- Objective: table-drive the accepted-stage and boundary families, keep the union of cases, and pin the full remediation text.
- Surface:
  - `crates/slicer-scheduler/tests/unit/stage_canon_seam_support_tdd.rs`:
    - Replace the three `*_module_is_not_unknown_stage` tests with `previously_dropped_stages_pass_stage_id_validation`. Its rows are `(module_id, stage, writes)`, carrying the three original triples. Each row asserts `unknown_stage_errors(&report).is_empty()` with a message that names the stage.
    - In `genuinely_unknown_stage_is_still_rejected`, replace the `matches!(.., UnknownStage { .. })` with an exact match on `module == "com.example.bogus"` and `declared_stage == "PrePass::NotARealStage"`.
  - `crates/slicer-scheduler/tests/unit/execution_plan_tdd.rs`:
    - Replace the four layer-index tests with `layer_index_budget_boundaries`. Replace the three region-cap tests with `region_map_cap_boundaries`, building the map once and extending it as the packet's Design notes lock.
    - In `error_display_includes_layer_budget_remediation`, replace the disjunction with `assert!(msg.contains("reduce layer count or increase layer height"))`.
    - In `error_display_includes_region_map_remediation`, replace it with three separate `contains` asserts for `reduce region granularity`, `raise cap` and `split job`.
    - Leave `layer_budget_check_preempts_module_binding_errors`, `layer_budget_reports_first_offending_layer_deterministically` and the remaining tests untouched.
- Verify: `set -o pipefail; cargo test -p slicer-scheduler --test scheduler_unit 2>&1 | tee target/test-output.log` reports `36 passed` (or the Step-1 baseline − 7).
- Done when: AC-2, AC-3 and AC-4 hold.

## Step 5: `manifest_ingestion_tdd` derived discovery and fixture classification

- Objective: remove the hand-maintained count and placeholder roster, and remove the silent skips.
- Surface: `crates/slicer-scheduler/tests/integration/manifest_ingestion_tdd.rs`:
  - Add `fn core_modules_root() -> PathBuf`, which panics with the path when `!is_dir()`. Replace all six inline roots and their `if !core_modules_root.is_dir() { return; }` guards:
    - `core_modules_directory_is_discoverable_and_all_load`
    - `core_module_ids_are_unique`
    - `core_finalization_modules_have_parallel_safe_false`
    - `core_modules_all_have_placeholder_wasm_flag_set`
    - `core_module_placeholder_warnings_include_module_ids`
    - `discovery_order_is_deterministic_across_repeated_scans`
  - `core_modules_directory_is_discoverable_and_all_load`: build the expected set from `std::fs::read_dir(root)`. For each immediate subdirectory, take every `*.toml` file whose name is not `Cargo.toml`. Compare it, as a sorted `Vec<PathBuf>`, against `report.modules.iter().map(|m| m.wasm_path().with_extension("toml"))`. Assert the expected set is nonempty first. Delete the `24` literal and its history comment. Keep the error-free diagnostics assertion and the five required-stage presence assertions.
  - `core_module_ids_are_unique`: a dedup-length check on `report.modules` can never fail, because the loader already drops duplicate ids with a warning. Derive the ids independently instead: reuse the Step-5 manifest scan, parse each manifest with `toml::from_str`, and read `["module"]["id"]` (`toml` is a normal dependency of `slicer-scheduler`). Assert that the scanned ids contain no duplicates (sorted, deduplicated length equals scanned length). Assert that the sorted scanned ids equal the sorted `report.modules` ids. Keep the existing no-duplicate-warning assertion.
  - `core_finalization_modules_have_parallel_safe_false`: assert that at least one `PostPass::LayerFinalization` module exists before the loop.
  - Rename `core_modules_all_have_placeholder_wasm_flag_set` to `core_modules_ship_real_component_wasm` and replace its `NON_PLACEHOLDER` roster with the preamble-byte check locked in the packet's Design notes, preceded by a nonempty assertion. Fold in the zero-placeholder-warning assertion, then delete `core_module_placeholder_warnings_include_module_ids`.
- Verify:
  1. `cargo xtask build-guests --check`, by exit code.
  2. `cargo build -p pnp-cli`
  3. `set -o pipefail; cargo test -p slicer-scheduler --test scheduler_integration -- manifest_ingestion_tdd 2>&1 | tee target/test-output.log` reports `22 passed`.
- Done when: AC-7 holds and `grep -n 'is_dir()' crates/slicer-scheduler/tests/integration/manifest_ingestion_tdd.rs` shows only the helper's panic guard.

## Step 6: `config_resolution_tdd` explicit config and `dag_cli_integration` merge

- Objective: make inheritance and alias assertions observable, and give the CLI tests exact contracts in place of mirrors and disjunctions.
- Surface:
  - `crates/slicer-scheduler/tests/integration/config_resolution_tdd.rs`:
    - `resolver_per_tool_overrides_global`: set global `retract_length` to a non-default value, for example `1.25`, and assert the tool-0 resolution equals that value. This proves the fallback is the configured global, not the default.
    - `resolver_per_object_overrides_global`: set global `top_shell_layers` to a non-default value, for example `6`, and assert that global and `obj-B` equal it.
    - `legacy_first_layer_line_width_alias_resolves` and `legacy_support_overhang_angle_alias_resolves`: resolve an empty source first and assert the baseline field differs from the input. If the `0.4` line-width input equals the baseline, use a non-coinciding value inside declared bounds.
    - Leave the other nine tests unchanged.
  - `crates/slicer-scheduler/tests/integration/dag_cli_integration.rs`:
    - `dag_stages_against_core_modules_returns_known_stages`: delete the local `if/else` tier mirror; call no `slicer_scheduler` function, because the CLI's tiers come from `stage_order::tier_of`, so comparing against it would be self-referential (docs/22 §2.1). Pin literal tiers by stage id from the JSON: `Layer::Infill` → `"per_layer"`, `PrePass::LayerPlanning` → `"prepass"`, `PostPass::LayerFinalization` → `"postpass"`. Each id must be present. Then assert every stage's `tier` is in the literal array `["prepass", "per_layer", "postpass"]`. The prefix→tier mapping itself, including `"unknown"`, stays pinned by the inline `dag_cli::tests::tier_prefix_mapping_is_correct`.
    - `dag_stage_layer_infill_returns_serial_edges_with_flat_reasons`: first measure, by printing `serial_edges` under `--nocapture` once.
      - Nonempty: assert `!edges.is_empty()`, then assert one pinned edge with `from == "com.core.raft-default"`, `reason == "ir_write_read: SliceIR"`, and `to` equal to one measured `Layer::Infill` peer (expected `com.core.gyroid-infill`). Keep the reason-shape loop after the nonempty assertion.
      - Empty: rename the test to `dag_stage_layer_infill_reports_its_core_modules`, delete the loop, and assert `modules` contains `com.core.gyroid-infill`.

      Record which outcome applied in `## Deviations`. Remove the temporary print.
    - `dag_depends_for_known_module_returns_global_edges`: replace `!up.is_empty() || !down.is_empty()` with an assertion that `downstream` contains an edge with `to == "com.core.infill-linker"`. `infill-linker` reads the `InfillIR` that gyroid writes, per their manifests. Keep the per-edge field-shape loop after a nonempty assertion.
    - `dag_stage_unknown_id_exits_nonzero` and `dag_depends_unknown_module_exits_nonzero`: replace `assert_ne!(.., Some(0))` with `assert_eq!(output.status.code(), Some(1), ..)`, with stderr in the message.
    - `dag_claims_returns_interchangeable_for_multi_holder_claims`: replace `holders.len() >= 2` with an exact equality: the sorted `claim:sparse-fill` holder ids equal `["com.core.gyroid-infill", "com.core.lightning-infill", "com.core.rectilinear-infill"]`. First re-verify that set with `grep -l 'claim:sparse-fill' modules/core-modules/*/*.toml`. If integrated-tier modules (the test omits `--no-integrated-modules`) add a holder, pin the measured superset and record it in `## Deviations`; do not fall back to `>=`.
- Verify:
  1. `cargo build -p pnp-cli`
  2. `set -o pipefail; cargo test -p slicer-scheduler --test scheduler_integration -- config_resolution_tdd dag_cli_integration 2>&1 | tee target/test-output.log`. `config_resolution_tdd` matches 13 tests (the filter does not match `config_resolution_paint_semantic_tdd`) and `dag_cli_integration` matches 10, so the run reports `23 passed`.
- Done when: AC-8 and AC-9 hold.

## Step 7: KEEP-review markers

- Objective: record the earn-their-keep verdicts for the retained route pair and the arc-tolerance pin, with assertions unchanged.
- Surface:
  - `crates/slicer-scheduler/tests/integration/config_bounds_enforcement_tdd.rs`:
    - Above `out_of_range_support_threshold_angle_is_rejected`: `// KEEP-review (scheduler): builder-fixture route; catches a ConfigFieldEntry min/max lost in ConfigBoundsIndex::from_modules`.
    - Above `manifest_declared_bound_rejects_out_of_range_value`: `// KEEP-review (scheduler): real-manifest route; catches traditional-support-planner [config.schema] bounds dropped by load_module_from_paths ingestion`.
  - `crates/slicer-scheduler/tests/contract/module_manifest_tdd.rs`, above `perimeter_modules_declare_arc_tolerance`: `// KEEP-review (scheduler): exact pin of the classic-perimeters perimeter_arc_tolerance declaration; default 0.0125 equals canonical RESOLUTION (libslic3r.h) and the ResolvedConfig default; never loosen`.
- Verify: the AC-10 greps, then `set -o pipefail; cargo test -p slicer-scheduler --test scheduler_contract -- module_manifest_tdd 2>&1 | tee target/test-output.log`, which reports `5 passed`.
- Done when: AC-10 holds.

## Step 8: Census, ledger, reconciliation and gates

- Objective: reconcile counts, refresh the crate's census key, update the ledger row, and pass the gates.
- Surface:
  - `docs/specs/test-quality-remediation-census.json`, key `slicer-scheduler`: replace the list with every `kind == ["test"]` target of package `slicer-scheduler` from `cargo metadata --no-deps --format-version 1`, as `{ "target": <name>, "required": <required-features or []> }`, sorted by name, in the file's existing two-space indentation. Edit no other key.
  - `docs/specs/test-quality-remediation-plan.md` §7, the `| scheduler | open | — | — | — | — |` row only, set to:
    - State: `done`.
    - Retired/changed symbols: the survivor-map symbols.
    - Surviving coverage: "survivor map in `docs/spec_packets/test-quality-remediation_22_scheduler/packet.spec.md`".
    - Validation: the Verification test command.
    - Remaining gap: the RegionMapCapExceeded tuple follow-up and the wrapper-bundling note.
- Verify:
  1. AC-11 roster run, compared against `target/tqr22-before.log`.
  2. The AC-N1 greps.
  3. The AC-12 commands.
  4. The full Verification list in `packet.spec.md`: `cargo xtask build-guests --check`, the full five-binary test run, `cargo check --workspace --all-targets`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo xtask check-literals`, and `cargo xtask check-test-quality --report` over the touched paths listed in Verification.
- Done when: AC-11, AC-12, AC-N1 and AC-N2 hold, every gate is clean, and any divergence from the planned deltas is explained in `## Deviations`.
