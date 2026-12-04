---
packet: test-quality-remediation_18_helpers-schema
status: implemented
backlog_source: docs/specs/test-quality-remediation-plan.md (§5.5, §5.6; queue row #18; helpers/RETIRE, helpers/DUP, schema/BRITTLE)
---

# slicer-helpers and slicer-schema test-quality wave

## Goal

The slicer-helpers smoke and decimate tests named by §5.5 are either retired with a named survivor or trimmed to their real pins. The slicer-schema stage-table test derives coverage and uniqueness for every tier from the on-disk WIT packages, and no longer pins `STAGES.len() == 17`.

## Why

§5.5 flags construct-and-read-back smoke tests in `crates/slicer-helpers/src/lib.rs`. These tests build a value in the test and then assert on that same value, so they check the test's own scaffolding (`docs/22_test_quality.md` §2.7). The same section flags self-equality lines (§2.8), a decimate tolerance test that is a strict subset of its neighbour, and an integration-test copy of the library's both-targets rejection test that is weaker than the library test.

§5.6 flags `stage_table_has_one_entry_per_routed_export` in `crates/slicer-schema/src/lib.rs`. Its only assertion is `assert_eq!(STAGES.len(), 17)`. That count goes stale silently: adding a per-stage WIT package without a `STAGES` row leaves it green. The derived coverage that exists today, `production_variants_match_world_layer_stages_exactly` (`crates/slicer-runtime/tests/contract/layer_stage_commit_stages_tdd.rs`), covers only the layer tier.

Both crates are small foundation crates, all their edits are test-only, and neither consumes the other's tests. Plan §4 therefore puts them in one queue row.

## Scope

- In: the test code in these files:
  - the `#[cfg(test)] mod tests` in `crates/slicer-helpers/src/lib.rs`
  - the `#[cfg(test)] mod tests` in `crates/slicer-helpers/src/decimate.rs`
  - `crates/slicer-helpers/tests/decimate_tdd.rs`
  - the `#[cfg(test)] mod tests` in `crates/slicer-schema/src/lib.rs`, `stage_table_has_one_entry_per_routed_export` only
- In: the `slicer-helpers` and `slicer-schema` keys of `docs/specs/test-quality-remediation-census.json`, and the `helpers` and `schema` rows of plan §7.
- Out: `crates/slicer-helpers/benches/mesh_ops.rs` and `crates/slicer-helpers/tests/mesh_ops_bench_fixtures_tdd.rs`. Both carry uncommitted user edits. Do not open them for writing. The census lists `mesh_ops_bench_fixtures_tdd` only as a target name.
- Out: `property_helpers` and `property_helper_controls`. They need `required-features = ["property_testing"]` and are owned by the proptest workstream.
- Out: `decimate_conflicting_targets_clap_error` (`crates/pnp-cli/tests/helpers_cli.rs`). It is the CLI survivor here and is only run. Its bare `.failure()` oracle belongs to row #27 (cli/DUP-MACRO-CLI-HELPERS).
- Out: every production item, including `VALID_STAGES`, the `STAGES` rows, `DecimateConfigBuilder::build`, `simplify_polyline_mm` and the `STAGES` doc comments.
- Out: the hand-maintained 15-slug arrays in `crates/slicer-runtime/tests/contract/wit_drift_detection_tdd.rs`, which omit `layer-anchored-events`. That file belongs to the runtime rows (#24–#26). See Open questions.

## Depends on

None. Rows #1–#17 export no symbols that this packet consumes.

## Design notes

### Item dispositions

Each disposition below was grounded against the tree on 2026-11-27.

| Plan item | Disposition | Evidence / action |
|---|---|---|
| helpers/RETIRE `smoke_named_mesh_construction` (`src/lib.rs`) | FIX: retire | It builds `NamedMesh { name, mesh }` and reads back the fields it set (scaffolding). Production-built `NamedMesh` values are exercised through `StepImportResult::meshes` in `import_step_single_solid`, `import_step_multi_solid` and `import_step_merge_components` (`crates/slicer-helpers/tests/import_step_tdd.rs`). |
| helpers/RETIRE `smoke_step_warning_variants` (`src/lib.rs`) | FIX: retire | It constructs four `StepWarning` values and `matches!`es each against itself. The import path's real warnings are pinned by `import_step_repair_applied` (`RepairApplied`) and `import_step_unknown_unit_warning` (`UnknownUnit`), both of which import `StepWarning` through the crate root. |
| helpers/RETIRE trim `smoke_all_types_accessible` (`src/lib.rs`) | FIX: trim | Delete the five `assert_eq!(StepLengthUnit::X, StepLengthUnit::X)` self-equality lines (R1 pattern). Also delete the two `RepairWarning` construct-and-`matches!` blocks, which are the same scaffolding pattern. Keep the `RepairStats::default()` field pins, the `DecimateConfigBuilder::new().target_ratio(0.5).build()` default pins and `assert_eq!(MAX_REPAIR_CAP_VERTICES, 256)`. The last one is the only test pin of the limit documented in `docs/13_slicer_helpers_crate.md` § Repair. Unit survivors: `import_step_single_solid` (`Millimetre`), `import_step_unit_metre` (`Metre`), `import_step_unknown_unit_warning` (`Unknown`) and `repair_large_cap_loop_warning` (`LargeCapLoop`, `crates/slicer-helpers/tests/repair_tdd.rs`). |
| helpers/RETIRE merge `dp_zero_tolerance_is_identity` + `dp_non_positive_tolerance_is_identity` (`src/decimate.rs`) | FIX: retire the subset | `dp_non_positive_tolerance_is_identity` already runs the identical 4-point input at `tol = 0.0` with the same bitwise `to_bits` assertions, and it adds `tol = -0.5`. The union of cases is therefore already in the survivor, so retiring `dp_zero_tolerance_is_identity` loses no case. |
| helpers/DUP `decimate_conflict_config_error` (`tests/decimate_tdd.rs`) vs `build_errors_when_both_targets_set` (`src/decimate.rs`) | FIX: retire the integration twin | Both call `DecimateConfigBuilder::new().target_count(400).target_ratio(0.5).build()`. The library test also asserts that the `InvalidConfig` message contains `"both"`, so it is strictly stronger. Separate CLI coverage exists: `decimate_conflicting_targets_clap_error` (`crates/pnp-cli/tests/helpers_cli.rs`) drives `pnp_cli mesh decimate --target-count 100 --target-ratio 0.5` and expects failure. That rejection comes from the clap `ArgGroup` in `crates/pnp-cli/src/main.rs`, not from the builder. Seven other `decimate_tdd` tests still compile the crate-root `DecimateConfigBuilder` / `DecimateError` re-exports. |
| schema/BRITTLE `stage_table_has_one_entry_per_routed_export` (`src/lib.rs`) | FIX: replace the count with derivation | Replace the body as described under "Stage-table derivation" below. Keep the test name, because it names the routed-export contract. |

### Stage-table derivation

The authority is the set of per-stage packages under `crates/slicer-schema/wit/deps/`, which the macros and host load directly (AGENTS.md §WIT/Type Changes Checklist). Read that directory through `env!("CARGO_MANIFEST_DIR")`. Do not add a dependency.

The new body of `stage_table_has_one_entry_per_routed_export` asserts the following. "WIT-backed rows" means the rows of `STAGES` with a non-empty `wit_package`.

1. **Nonempty population.** Every set below is built from a nonempty population (`docs/22_test_quality.md` §2.3).
2. **Uniqueness.** These values are pairwise distinct: `stage_id` and `method` over all rows; `wit_dir`, `wit_package`, `wit_world` and `qualified_export_for_stage_id(stage_id)` over WIT-backed rows. Check this by comparing each `BTreeSet`'s length with its population length.
3. **Every tier is covered.** Each of `TIER_LAYER`, `TIER_PREPASS`, `TIER_FINALIZATION` and `TIER_POSTPASS` is the `tier_id` of at least one WIT-backed row, and every row's `tier_id` is one of those four.
4. **Coverage against the WIT tree.** Take the set of subdirectory names of `wit/deps/`, minus the non-stage capability packages. It must equal the set of non-empty `wit_dir` values. The exclusions are:
   - the package directory named by `PREPARATION_PACKAGE`, derived by stripping the `slicer:` prefix and the `@` version;
   - `support-queries`, a shared host query interface with no stage row, written as a single named literal with a comment.

   Assert that each excluded directory exists, so a stale exclusion fails too. A new per-stage package without a `STAGES` row fails this check, and so does a deleted row.
5. **ABI/export contract.** For every WIT-backed row, the `package <id>;` declaration in `wit/deps/<wit_dir>/<wit_dir>.wit` equals `wit_package`, version included. Read it with the same one-line `strip_prefix("package ")` shape used by `crates/slicer-runtime/tests/contract/wit_drift_detection_tdd.rs`.
6. **Validator mirror.** `VALID_STAGES` holds the same set as the `STAGES` `stage_id` column and has the same length. The two lists are in different orders today (`VALID_STAGES` follows docs/04 STAGE_ORDER), so this check compares sets.

The literal `17`, the per-tier comment block and the stale "support-generation" wording are removed. On HEAD this derivation passes: 18 `wit/deps/` subdirectories, minus `layer-preparation` and `support-queries`, equal the 16 non-empty `wit_dir` values. Counted 2026-11-27 and re-derived by the test itself.

Rejected alternative: deriving the stage set from `STAGE_ORDER`. `slicer-schema` cannot depend on `slicer-scheduler`, which would invert the dependency graph. That partition is already pinned by `crates/slicer-scheduler/tests/contract/stage_list_consistency_tdd.rs`.

### Survivor map (every retirement)

| Retired / trimmed | File | Surviving coverage |
|---|---|---|
| `smoke_named_mesh_construction` | `crates/slicer-helpers/src/lib.rs` | `import_step_single_solid`, `import_step_multi_solid`, `import_step_merge_components` (`import_step_tdd`) |
| `smoke_step_warning_variants` | `crates/slicer-helpers/src/lib.rs` | `import_step_repair_applied`, `import_step_unknown_unit_warning` (`import_step_tdd`) |
| `smoke_all_types_accessible` self-equality and `RepairWarning` construct-match lines | `crates/slicer-helpers/src/lib.rs` | the trimmed `smoke_all_types_accessible`; `import_step_single_solid`, `import_step_unit_metre`, `import_step_unknown_unit_warning`; `repair_large_cap_loop_warning` (`repair_tdd`) |
| `dp_zero_tolerance_is_identity` | `crates/slicer-helpers/src/decimate.rs` | `dp_non_positive_tolerance_is_identity` (same input, `tol = 0.0` and `-0.5`) |
| `decimate_conflict_config_error` | `crates/slicer-helpers/tests/decimate_tdd.rs` | `build_errors_when_both_targets_set` (lib); `decimate_conflicting_targets_clap_error` (`pnp-cli` `helpers_cli`) |
| `STAGES.len() == 17` count pin | `crates/slicer-schema/src/lib.rs` | the derived `stage_table_has_one_entry_per_routed_export` |

### Census (before → after)

The counts were derived on 2026-11-27. The implementer must re-derive them at the start of the work.

- **Targets.** No target is added or removed. The committed census keys are stale against `cargo metadata --no-deps --format-version 1`:
  - `slicer-helpers`: 4 committed vs 7 live. The key is missing `mesh_ops_bench_fixtures_tdd` (`[]`), `property_helper_controls` (`["property_testing"]`) and `property_helpers` (`["property_testing"]`).
  - `slicer-schema`: 1 committed vs 2 live. The key is missing `dragon_curve_wit_snapshot_tdd` (`[]`).

  After this packet the keys list 7 and 2 entries.
- **`#[test]` counts per edited file** (`grep -c '#\[test\]'`):

  | File | Before | After |
  |---|---|---|
  | `crates/slicer-helpers/src/lib.rs` | 4 | 2 |
  | `crates/slicer-helpers/src/decimate.rs` | 9 | 8 |
  | `crates/slicer-helpers/tests/decimate_tdd.rs` | 7 | 6 |
  | `crates/slicer-schema/src/lib.rs` | 4 | 4 |

  The `slicer-helpers` `--lib` roster goes from 13 to 10. The `slicer-schema` `--lib` roster is unchanged at 6, which includes `crates/slicer-schema/src/preparation.rs`.

### Constraints

- Test-only. Any production defect found while implementing becomes an Open-question follow-up, not a fix.
- No pin is loosened. The `to_bits` identity checks, the `"both"` message check, the `MAX_REPAIR_CAP_VERTICES` pin and the `RepairStats` default pins stay exact.
- <!-- snippet: wasm-staleness -->
  Feeds guest WASM: run `cargo xtask build-guests --check` after edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness). Editing the inline test module in `crates/slicer-schema/src/lib.rs` changes the content fingerprint of every guest that depends on `slicer-schema` (`input_fingerprint_bytes` in `xtask/src/build_guests.rs` hashes all of `src/`). Run `cargo xtask build-guests` after Step 3 so the tree is left fresh. No guest test is touched.

## Acceptance criteria

All commands run from the workspace root after `set -o pipefail; mkdir -p target`.

- **AC-1** The retired names no longer register in the `slicer-helpers` lib harness, and the kept names do. Run `cargo test -p slicer-helpers --lib -- --list 2>&1 | tee target/test-output.log`. Then:
  - `! grep -E '(smoke_named_mesh_construction|smoke_step_warning_variants|dp_zero_tolerance_is_identity): test' target/test-output.log` succeeds.
  - `grep -cE '(smoke_all_types_accessible|smoke_error_types_are_errors|dp_non_positive_tolerance_is_identity|build_errors_when_both_targets_set): test' target/test-output.log` prints `4`.
  - The roster lists `10` tests.
- **AC-2** The trimmed `smoke_all_types_accessible` contains no `StepLengthUnit` or `RepairWarning` construct-and-compare line, and keeps the `MAX_REPAIR_CAP_VERTICES` pin. Check:
  - `! rg -q 'StepLengthUnit::|RepairWarning::' crates/slicer-helpers/src/lib.rs` succeeds. The `pub use` re-export lines name no variants, so on HEAD every match (9 lines) is in the test module.
  - `rg -q 'assert_eq!\(MAX_REPAIR_CAP_VERTICES, 256\)' crates/slicer-helpers/src/lib.rs`
  - `cargo test -p slicer-helpers --lib -- tests::smoke_all_types_accessible --exact 2>&1 | tee target/test-output.log` reports `1 passed`.
- **AC-3** `dp_non_positive_tolerance_is_identity` still runs both `simplify_polyline_mm(&pts, 0.0)` and `simplify_polyline_mm(&pts, -0.5)` with `to_bits` equality, and passes. `cargo test -p slicer-helpers --lib -- decimate::tests::dp_non_positive_tolerance_is_identity --exact 2>&1 | tee target/test-output.log` reports `1 passed`.
- **AC-4** `decimate_tdd` no longer registers `decimate_conflict_config_error` and lists `6` tests, all passing. The library and CLI survivors pass:
  - `cargo test -p slicer-helpers --test decimate_tdd 2>&1 | tee target/test-output.log` reports `6 passed`, and `! grep -q 'decimate_conflict_config_error' target/test-output.log` succeeds.
  - `cargo test -p slicer-helpers --lib -- decimate::tests::build_errors_when_both_targets_set --exact 2>&1 | tee target/test-output.log` reports `1 passed`.
  - `cargo test -p pnp-cli --test helpers_cli -- decimate_conflicting_targets_clap_error --exact 2>&1 | tee target/test-output.log` reports `1 passed`.
- **AC-5** `stage_table_has_one_entry_per_routed_export` derives coverage instead of pinning a count, and passes:
  - `! rg -q 'STAGES\.len\(\), 17' crates/slicer-schema/src/lib.rs` succeeds.
  - `rg -q 'CARGO_MANIFEST_DIR' crates/slicer-schema/src/lib.rs` succeeds (0 matches on HEAD), and `rg -c 'VALID_STAGES' crates/slicer-schema/src/lib.rs` prints at least `2` (1 on HEAD, the `pub const` declaration).
  - `cargo test -p slicer-schema --lib -- tests::stage_table_has_one_entry_per_routed_export --exact 2>&1 | tee target/test-output.log` reports `1 passed`.
- **AC-6** The census keys `slicer-helpers` and `slicer-schema` equal the live `cargo metadata` test-target sets, 7 and 2 entries:
  ```
  cargo metadata --no-deps --format-version 1 | python -c "import json,sys; m=json.load(sys.stdin); c=json.load(open('docs/specs/test-quality-remediation-census.json')); sys.exit(any(sorted((t['name'],t.get('required-features') or []) for p in m['packages'] if p['name']==k for t in p['targets'] if 'test' in t['kind'])!=sorted((e['target'],e['required']) for e in c[k]) for k in ('slicer-helpers','slicer-schema')))"
  ```
- **AC-7** The plan §7 rows are updated:
  - `grep -E '^\| helpers \| done' docs/specs/test-quality-remediation-plan.md`
  - `grep -E '^\| schema \| done' docs/specs/test-quality-remediation-plan.md`
- **AC-N1** The derived coverage rejects an unregistered stage package.
  1. Create a scratch directory `crates/slicer-schema/wit/deps/zz-scratch-stage/`. Do not commit it.
  2. Run `cargo test -p slicer-schema --lib -- tests::stage_table_has_one_entry_per_routed_export --exact 2>&1 | tee target/test-output.log`. It must report `1 failed`, with `zz-scratch-stage` in the failure message.
  3. Remove the directory and confirm it is gone: `test ! -e crates/slicer-schema/wit/deps/zz-scratch-stage`.
  4. Re-run the same command. It must report `1 passed`.
- **AC-N2** The derived coverage rejects a package-declaration mismatch, not only an unregistered directory.
  1. In a scratch edit that is not committed, change the version in the `package` line of `crates/slicer-schema/wit/deps/layer-infill/layer-infill.wit`.
  2. Run `cargo test -p slicer-schema --lib -- tests::stage_table_has_one_entry_per_routed_export --exact 2>&1 | tee target/test-output.log`. It must report `1 failed`, with `Layer::Infill` in the failure message.
  3. Restore the file and confirm it matches HEAD: `git diff --exit-code -- crates/slicer-schema/wit/deps/layer-infill/layer-infill.wit`.

## Verification

- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality --report crates/slicer-helpers/src/lib.rs crates/slicer-helpers/src/decimate.rs crates/slicer-helpers/tests/decimate_tdd.rs crates/slicer-schema/src/lib.rs`: 0 unwaived findings
- `cargo xtask build-guests --check`: exit 0, after the `cargo xtask build-guests` rebuild that Step 3 requires
- `set -o pipefail; cargo test -p slicer-helpers --no-fail-fast 2>&1 | tee target/test-output.log`. This covers `--lib` and the non-gated targets. Reconcile the binary count against the 5 non-gated test targets plus the lib and doc-test binaries. The two `property_testing` targets are out of scope.
- `set -o pipefail; cargo test -p slicer-schema --no-fail-fast 2>&1 | tee target/test-output.log`. Reconcile the count against the 2 test targets plus the lib and doc-test binaries.

## Docs impact

- `docs/specs/test-quality-remediation-plan.md` §7 `helpers` and `schema` rows (AC-7)
- `docs/specs/test-quality-remediation-census.json` `slicer-helpers` and `slicer-schema` keys (AC-6)
- No IR, WIT, schema or contract doc changes. The edits are test-only, and the `STAGES` table and WIT packages are unchanged.

## Open questions

- [FWD] Follow-up, not this packet: `canonical_stage_package_files_exist_on_disk` and `macro_stage_package_names_are_canonical` in `crates/slicer-runtime/tests/contract/wit_drift_detection_tdd.rs` hand-list 15 stage slugs, omitting `layer-anchored-events` (16 per-stage packages exist). They are the hand-maintained-roster pattern and should derive from `slicer_schema::STAGES`. They are owned by the runtime rows.
- [FWD] Follow-up, not this packet: the `VALID_STAGES` doc comment says it "Mirrors the `stage_id` column of [`STAGES`] in canonical order". The sets match, but the order does not. The `STAGES` doc comment says 15 rows carry a per-stage package, while 16 do. Both are production doc-comment fixes.
- [FWD] Gap, recorded and not fixed: no test exercises `StepWarning::MultipleComponents`, `StepWarning::UnsupportedSchema`, `StepLengthUnit::Inch` / `Micrometre` detection or the `NamedMesh::name` value through `import_step`. The retired smoke tests never covered them either; they only constructed the values.
- [FWD] Gate calibration, for row #28: `cargo xtask check-test-quality --report` reports 0 findings for `crates/slicer-helpers/src/lib.rs` on HEAD, even though it contains five `assert_eq!(StepLengthUnit::X, StepLengthUnit::X)` lines (measured 2026-11-27). The R1 token scan does not catch path-expression self-comparison.
- [FWD] Follow-up, not this packet: the `stage_and_world_lookups_are_consistent` comment "The other 15 stages" is stale (16 rows are WIT-backed); a comment-only fix is allowed in this packet's step that edits that file.
- [FWD] If AC-N1's scratch directory does not make the test fail, the coverage derivation is wrong. Redesign it; never weaken the negative control.

## Deviations

Recorded at implementation. Where an item conflicts with the sections above, this section describes what was done.

- **Amendment 1 (ledger drift).** `wit/deps/plugin-pages/` landed after authoring (commit `e5da8dca`). It is a host-invoked plugin capability export, not a pipeline stage. `stage_table_has_one_entry_per_routed_export` names it as a third exclusion, asserted to exist like the other two. The directory count in "Stage-table derivation" is stale by this one package.
- **Amendment 2.** The `STAGES` and `VALID_STAGES` doc comments and the `stage_and_world_lookups_are_consistent` comment were corrected (comment-only), which narrows the "Out: every production item" scope line. Neither list follows `STAGE_ORDER` exactly: both place `PrePass::PaintSegmentation` before `PrePass::SeamPlanning`, and `STAGES` is grouped by tier. The new comments therefore make no ordering claim for them.
- **G1.** `macro_stage_package_names_are_canonical`, `host_bindgen_uses_canonical_stage_package_names` and `canonical_stage_package_files_exist_on_disk` (`crates/slicer-runtime/tests/contract/wit_drift_detection_tdd.rs`) derive their rosters from `slicer_schema::STAGES` and assert a nonempty population. The host bindgen roster had the same omission and was not named in Open questions. This overrides the scope line that left that file to the runtime rows.
- **G2.** Five tests added to `crates/slicer-helpers/tests/import_step_tdd.rs` drive `import_step` for the `MultipleComponents` count and its absence, `Inch` and `Micrometre` detection and scaling, and `NamedMesh::name`. Each was observed failing against a perturbed expectation.
- **G3.** `StepWarning::UnsupportedSchema` is never constructed by production. `docs/13_slicer_helpers_crate.md` and the variant doc comment now say it is reserved. AP242 detection was not implemented. The `docs/13` decimate test table row naming the retired `decimate_conflict_config_error` was also replaced with the surviving coverage.
- **G4.** `decimate_conflicting_targets_clap_error` (`crates/pnp-cli/tests/helpers_cli.rs`) now requires exit code 2 and clap's argument-conflict message. The row #27 packet does not cover that file, so this overrides the scope line that assigned it there.
- **Open questions.** Resolved: the `wit_drift_detection_tdd` rosters (G1); the `VALID_STAGES` and `STAGES` doc comments and the "other 15 stages" comment (amendment 2); the `MultipleComponents`, `Inch` / `Micrometre` and `NamedMesh::name` test gaps (G2). Still open: `UnsupportedSchema` is never emitted and `NamedMesh::name` is never populated (feature decisions); the R1 path-expression gate calibration (row #28). The AC-N1 redesign condition did not arise.
- **Found during implementation, and fixed.** `repair_disjoint_cubes_warns_multiple_components` (`crates/slicer-helpers/tests/repair_tdd.rs`) now covers `RepairWarning::MultipleComponents`, which no test asserted. The stale per-stage migration wording in the `StageSpec` field docs, the per-stage lookup docs and the `stage_and_world_lookups_are_consistent` comments and message (`crates/slicer-schema/src/lib.rs`) was corrected (no behaviour change).
- **Closure review.** `stage_table_has_one_entry_per_routed_export` additionally requires `wit_dir` and `wit_package` to be both set or both empty, since a blank `wit_package` escaped the derived checks. `import_step_tdd` names the crate-root `NamedMesh` re-export, whose only compile witness was the retired `smoke_named_mesh_construction`. The `docs/13` test tables list the six added tests.
- **Follow-up after closure (user-requested; production changes, overriding the test-only constraint).**
  - `import_step_with_options` (`crates/slicer-helpers/src/import/step.rs`) orders meshes by shell entity id; `HashMap` order had made the `<stem>_<i>` outputs vary between runs.
  - `crates/slicer-helpers/src/import/step_meta.rs` (new) fills `NamedMesh::name`, emits `StepWarning::UnsupportedSchema` for AP242 headers, and rewrites doubled apostrophes, which had made the whole file fail to parse. This supersedes the G3 item and the "never emitted" and "never populated" notes above.
  - The R1 path self-comparison extension (row #28, Step 4) is implemented, and `test_layer_stage_output_equality` (row #24) is retired. This supersedes the "Still open" R1 note above.
  - The `property_testing` targets were run: `property_helper_controls` passes, and `H-HELPERS-SPLIT` passes through its registry command.
