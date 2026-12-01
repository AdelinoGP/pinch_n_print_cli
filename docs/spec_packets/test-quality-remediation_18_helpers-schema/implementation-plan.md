# Implementation Plan: helpers-schema

Every edit is test-only. Every test command starts with `set -o pipefail; mkdir -p target` and tees to `target/test-output.log`. Read results from the log; never re-run a test to see more output.

Before Step 1, record two baselines and reconcile both at the close:
- the per-file `#[test]` counts, with `grep -c '#\[test\]' <file>`, for the four files in the packet's census table;
- the `-- --list` rosters of `slicer-helpers --lib`, `slicer-helpers --test decimate_tdd` and `slicer-schema --lib`.

Do not open `crates/slicer-helpers/benches/mesh_ops.rs` or `crates/slicer-helpers/tests/mesh_ops_bench_fixtures_tdd.rs` for writing. Both carry uncommitted user edits.

## Step 1: Retire and trim the slicer-helpers smoke tests

- Objective: remove the scaffolding-only smoke tests and keep the real default and limit pins.
- Surface: the `mod tests` in `crates/slicer-helpers/src/lib.rs`.
  - Delete `smoke_named_mesh_construction` and `smoke_step_warning_variants`.
  - In `smoke_all_types_accessible`:
    - Delete the two `RepairWarning` construct-and-`matches!` blocks.
    - Delete the five `StepLengthUnit` self-equality `assert_eq!` lines, and their comments.
    - Keep the `RepairStats::default()` pins, the `DecimateConfigBuilder` minimal-build pins and `assert_eq!(MAX_REPAIR_CAP_VERTICES, 256)`.
  - Keep `smoke_error_types_are_errors` unchanged.
  - Remove any `use` that becomes unused. The module uses `use super::*;`, so normally there is none to remove.
- Verify: `cargo test -p slicer-helpers --lib -- tests::smoke_all_types_accessible --exact 2>&1 | tee target/test-output.log` reports `1 passed`. Then `cargo test -p slicer-helpers --lib -- --list 2>&1 | tee target/test-output.log` lists no `smoke_named_mesh_construction` or `smoke_step_warning_variants`.
- Done when: AC-2 holds, and the AC-1 roster no longer lists the two smoke names.

## Step 2: Retire the decimate subset and the integration twin

- Objective: keep one tolerance-identity test that holds the union of cases, and keep one builder both-targets rejection test.
- Surface:
  - The `mod tests` in `crates/slicer-helpers/src/decimate.rs`: delete `dp_zero_tolerance_is_identity`. Leave `dp_non_positive_tolerance_is_identity` and `build_errors_when_both_targets_set` unchanged.
  - `crates/slicer-helpers/tests/decimate_tdd.rs`: delete `decimate_conflict_config_error`. Keep the `DecimateError` import, because `decimate_empty_mesh_error` still uses it.
- Verify:
  - `cargo test -p slicer-helpers --test decimate_tdd 2>&1 | tee target/test-output.log` reports `6 passed`.
  - `cargo test -p slicer-helpers --lib -- decimate::tests::build_errors_when_both_targets_set --exact 2>&1 | tee target/test-output.log` reports `1 passed`.
  - `cargo test -p pnp-cli --test helpers_cli -- decimate_conflicting_targets_clap_error --exact 2>&1 | tee target/test-output.log` reports `1 passed`.
- Done when: AC-1, AC-3 and AC-4 hold.

## Step 3: Derive the stage-table coverage

- Objective: replace `assert_eq!(STAGES.len(), 17)` with checks derived from the WIT package tree, as specified in the packet's "Stage-table derivation" section (items 1–6).
- Surface: the `mod tests` in `crates/slicer-schema/src/lib.rs`, `stage_table_has_one_entry_per_routed_export`.
  - Approach:
    - Collect `std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("wit/deps"))` entries that are directories, by name, into a `BTreeSet<String>`. Panic loudly if the read fails; never skip.
    - Derive the preparation exclusion from `PREPARATION_PACKAGE`: strip `"slicer:"`, then split at `'@'`.
    - Use a single `"support-queries"` literal with a one-line comment: shared host query interface, no stage row.
    - Read the package declaration with `lines().find_map(|l| l.trim().strip_prefix("package "))`, then `strip_suffix(';')`.
  - Every assertion message must name the offending stage id or directory. AC-N1 depends on the scratch directory's name appearing in the message.
  - Remove the per-tier count comment block.
  - Leave the other two tests in `mod tests`, and `preparation_identity_tests`, unchanged.
- Verify:
  - `cargo test -p slicer-schema --lib -- tests::stage_table_has_one_entry_per_routed_export --exact 2>&1 | tee target/test-output.log` reports `1 passed`.
  - Run AC-N1's scratch-directory check. Remove the directory afterwards and confirm it is gone.
  - Run `cargo xtask build-guests`. This edit changes the guest fingerprints.
  - `cargo xtask build-guests --check` exits `0`.
- Done when: AC-5, AC-N1 and AC-N2 hold, and the tree has no `zz-scratch-stage` directory.

## Step 4: Census, ledger and gates

- Objective: record the wave.
- Surface:
  - `docs/specs/test-quality-remediation-census.json`:
    - Regenerate only the `slicer-helpers` (7 entries) and `slicer-schema` (2 entries) keys from `cargo metadata --no-deps --format-version 1`, as `{target, required}` entries sorted by target.
    - Preserve every other key and the file's existing formatting style.
  - `docs/specs/test-quality-remediation-plan.md` §7: replace `| helpers | open | — | — | — | — |` with one concise row starting `| helpers | done`. The row lists:
    - **Retired/changed symbols:** `smoke_named_mesh_construction`, `smoke_step_warning_variants`, `dp_zero_tolerance_is_identity` and `decimate_conflict_config_error` retired; `smoke_all_types_accessible` trimmed.
    - **Surviving coverage:** see the survivor map in this packet.
    - **Validation:** `cargo test -p slicer-helpers --no-fail-fast`.
    - **Remaining gap:** the `StepWarning` / `StepLengthUnit` / `NamedMesh::name` behavioural gaps, and the `property_testing` targets, which are out of scope.
  - `docs/specs/test-quality-remediation-plan.md` §7: replace `| schema | open | — | — | — | — |` with one row starting `| schema | done`. The row lists:
    - **Retired/changed symbols:** the `STAGES.len() == 17` pin replaced by derived coverage in `stage_table_has_one_entry_per_routed_export`.
    - **Surviving coverage:** the derived test.
    - **Validation:** `cargo test -p slicer-schema --no-fail-fast`.
    - **Remaining gap:** the runtime `wit_drift_detection_tdd` 15-slug rosters (rows #24–#26).
- Verify:
  - AC-6 and AC-7 commands.
  - `cargo check --workspace --all-targets`.
  - `cargo clippy --workspace --all-targets -- -D warnings`.
  - `cargo xtask check-literals`.
  - `cargo xtask check-test-quality --report crates/slicer-helpers/src/lib.rs crates/slicer-helpers/src/decimate.rs crates/slicer-helpers/tests/decimate_tdd.rs crates/slicer-schema/src/lib.rs`: 0 findings.
  - `set -o pipefail; cargo test -p slicer-helpers --no-fail-fast 2>&1 | tee target/test-output.log`.
  - `set -o pipefail; cargo test -p slicer-schema --no-fail-fast 2>&1 | tee target/test-output.log`.
  - Reconcile the per-file `#[test]` counts and the binary counts against the packet's census section.
- Done when: every Verification item in packet.spec.md passes.
