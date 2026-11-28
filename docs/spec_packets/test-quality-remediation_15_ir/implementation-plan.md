# Implementation Plan: ir

Every edit is test-only. Every test command starts with `set -o pipefail; mkdir -p target` and tees to `target/test-output.log`. Read results from the log; never re-run a test to see more output.

Before Step 1, record the per-file `#[test]` counts with `grep -c '#\[test\]' <file>`, plus the `-- --list` roster of each touched binary. Reconcile both at the close.

## Step 1: Consolidate the SliceIR version pins

- Objective: make `bridge_detector_schema_versions_are_constant_sourced` the single literal pin for `CURRENT_SLICE_IR_SCHEMA_VERSION`.
- Surface:
  - `crates/slicer-ir/tests/ir_tests.rs` `bridge_detector_schema_versions_are_constant_sourced`:
    - Change the doc-block item (b) to `SemVer { 4, 10, 0 }`.
    - Keep both exact `assert_eq!` pins and the (c)/(d) default-sourcing checks unchanged.
    - Add one doc line stating that this is the crate's sole `CURRENT_SLICE_IR_SCHEMA_VERSION` literal pin, and that a schema bump edits only it.
  - `crates/slicer-ir/tests/ir_tests.rs` `slice_ir_schema_version_is_one_one_zero`: delete it.
  - `crates/slicer-ir/tests/extrusion_line_roundtrip.rs` `slice_ir_schema_version_is_4_10`: delete it.
    - In the module doc, drop the "plus a lock on the `SliceIR` schema-version bump" clause.
  - `crates/slicer-ir/tests/material_boundary_widening_tdd.rs` `schema_version_is_current`: delete it.
    - Remove the `SemVer` and `CURRENT_SLICE_IR_SCHEMA_VERSION` imports if they become unused.
- Verify: `cargo test -p slicer-ir --test ir_tests -- bridge_detector_schema_versions_are_constant_sourced --exact 2>&1 | tee target/test-output.log` reports `1 passed`. Then `rg -c 'minor: 10' crates/slicer-ir/tests` prints only `ir_tests.rs:1`.
- Done when: AC-2 holds and the version-pin names in AC-1 report `0 tests`.

## Step 2: Retire and narrow the remaining `ir_tests.rs` / `ir_validation_tdd.rs` items

- Objective: remove the unfalsifiable tests and narrow `test_types_ids` to the only compile check it is responsible for.
- Surface:
  - `crates/slicer-ir/tests/ir_tests.rs` `tests::test_infill_type`: delete it.
  - `crates/slicer-ir/tests/ir_tests.rs` `tests::test_types_ids`:
    - Keep only `let _bridge_id: BridgeRegionId = 100_u64;` and `let _overhang_id: OverhangRegionId = 200_u64;`. The `u64` suffix pins the alias shape.
    - Precede the fn with `// test-quality: compile witness — sole compile check of the slicer_ir::BridgeRegionId / slicer_ir::OverhangRegionId root re-exports and their u64 alias shape`.
  - `crates/slicer-ir/tests/ir_validation_tdd.rs` `flat_layer_contract_remains_unchanged`: delete it.
- Verify: `cargo test -p slicer-ir --test ir_tests 2>&1 | tee target/test-output.log` and `cargo test -p slicer-ir --test ir_validation_tdd 2>&1 | tee target/test-output.log`. Both must be green, with 47 and 2 passed tests.
- Done when: AC-1 and AC-3 hold.

## Step 3: Merge the material-boundary roundtrips and cover adapter precedence

- Objective: one table-driven roundtrip test covering the union of segment-count inputs, plus coverage of the migration adapter's precedence branch.
- Surface: `crates/slicer-ir/tests/material_boundary_widening_tdd.rs`.
  - Replace `three_transition_polygon_carries_three_segments`, `new_material_boundary_roundtrips` and `empty_segments_is_valid` with `material_boundary_segments_roundtrip_postcard`.
    - It has labelled rows for 0 segments, for the 2-segment `0..5` / `5..10` input, and for the 3-segment `1..2` / `3..4` / `5..6` input with tools 1→2→3→1.
    - Each row runs `postcard::to_allocvec` then `postcard::from_bytes` and calls `assert_eq!` on the whole value.
    - Do not reintroduce a `segments.len()` assertion on the literal.
  - Delete `exterior_surface_and_interior_unchanged`. Its survivor is `tests::test_wall_boundary_type` in `ir_tests.rs`.
  - In `old_single_tool_shape_deserializes_via_migration`, add a second payload, `{"MaterialBoundary": {"segments": [{"point_range": {"start": 0, "end": 4}, "near_tool": 1, "far_tool": 3}], "adjacent_tool": 2}}`.
    - Assert that it decodes to exactly that `segments` list.
    - The expected value comes from the documented precedence comment in `From<WallBoundaryTypeWire> for WallBoundaryType` (`crates/slicer-ir/src/slice_ir.rs`): a non-empty `segments` wins.
- Verify: `cargo test -p slicer-ir --test material_boundary_widening_tdd 2>&1 | tee target/test-output.log` reports `2 passed`. Then `cargo test -p slicer-ir --test ir_tests -- tests::test_wall_boundary_type --exact 2>&1 | tee target/test-output.log` reports `1 passed`.
- Done when: AC-4 holds.

## Step 4: Replace the `PaintValue` hash tests with Eq/Hash contract tests

- Objective: tests that fail if `PaintValue`'s bitwise `PartialEq` or `Hash` reverts to float semantics.
- Surface: `crates/slicer-ir/tests/paint_value_hash_tdd.rs`.
  - Replace the four tests with `paint_value_eq_is_bitwise_and_hash_agrees` and `paint_value_distinct_variants_are_unequal`. The cases are listed in packet.spec.md Design notes.
  - Keep `hash_of`. Update the module doc so it states the Eq/Hash consistency contract.
- Verify: `cargo test -p slicer-ir --test paint_value_hash_tdd 2>&1 | tee target/test-output.log` reports `2 passed`. Then run the AC-N1 scratch mutation, check that the test fails, revert the mutation, and confirm the revert.
- Done when: AC-5 and AC-N1 hold.

## Step 5: Parameterize `config_value_percent_tests`

- Objective: turn the 15 near-identical accessor tests into 4 tests, keeping every input row and the existing comparison strictness.
- Surface: `crates/slicer-ir/src/slice_ir.rs` `#[cfg(test)] mod config_value_percent_tests`. Inside this module only:
  - Keep `view_with` and `get_int_still_reads_int_and_rejects_float`.
  - Add `get_abs_value_percent_resolves_against_positive_base` with `< 1e-9` rows.
  - Add `get_abs_value_exact_cases` with exact rows, including the `Int(90)` / `Float(90.0)` agreement row and the missing-key row on `ConfigView::new()`.
  - Add `get_float_cases`.
  - Each row has a `&str` label used in its assert message.
  - Rewrite the module doc so it lists the four tests and drops the `percent_zero_base` filter claim.
- Verify:
  - `cargo test -p slicer-ir --lib config_value_percent_tests 2>&1 | tee target/test-output.log` reports `4 passed`.
  - Run `cargo xtask build-guests`, because the `src/` edit changes guest fingerprints.
  - Then run `cargo xtask build-guests --check` and judge it by exit code. Only `0` is acceptable.
- Done when: AC-6 holds and `--check` exits 0.

## Step 6: Strengthen the fill-holder binding test

- Objective: make the CLI-binding value assertions distinguish a bound key from the default, and remove the test whose claim belongs to the scheduler.
- Surface: `crates/slicer-ir/tests/fill_holder_cli_binding_tdd.rs`.
  - In `fill_holders_apply_from_cli_string_values`, give each of the four holders a distinct non-default value, with `sparse_fill_holder` = `lightning-infill`. Assert each field equals its own input.
  - Delete `fill_holder_short_name_is_accepted`.
  - Add a module-doc sentence naming the scheduler survivors: `holder_matching_tdd` in `scheduler_contract`, and `multi_infill_holder_dispatch_tdd` in `slicer-runtime` `integration`.
- Verify:
  - `cargo test -p slicer-ir --test fill_holder_cli_binding_tdd 2>&1 | tee target/test-output.log` reports `2 passed`.
  - `cargo test -p slicer-scheduler --test scheduler_contract -- holder_matching_tdd 2>&1 | tee target/test-output.log` passes with a non-zero count.
- Done when: AC-7 holds and AC-9's scheduler survivor passes.

## Step 7: Repair the entity-id invariants

- Objective: drive `unique_per_layer_and_resolvable` through `LayerEntityIdGen` and `validate_travel_anchors`, and merge the two generator tests.
- Surface: `crates/slicer-ir/tests/entity_id_invariants_tdd.rs`.
  - `unique_per_layer_and_resolvable`:
    - Issue the entity IDs from one `LayerEntityIdGen::new()`.
    - Anchor the two travels to issued IDs and assert `validate_travel_anchors(&layer) == Ok(())`.
    - Assert the issued IDs are pairwise distinct.
    - Add a third travel anchored to `gen.next()`, an ID never assigned to an entity, and assert `validate_travel_anchors` returns `Err`.
    - Import `validate_travel_anchors`.
  - `id_gen_is_strictly_monotonic`: use 10 calls and keep the first-is-1, strictly-increasing and all-distinct assertions.
  - Delete `id_gen_no_collision_under_contention`.
  - Keep the `static_assertions::assert_not_impl_any!` line unchanged. Point its explanatory comment at the file-scope assertion instead of the deleted test.
  - Update the module-doc AC list.
- Verify: `cargo test -p slicer-ir --test entity_id_invariants_tdd 2>&1 | tee target/test-output.log` reports `3 passed`.
- Done when: AC-8 holds.

## Step 8: Census, ledger and gates

- Objective: record the wave.
- Surface:
  - `docs/specs/test-quality-remediation-census.json`:
    - Regenerate only the `slicer-ir` key from `cargo metadata --no-deps --format-version 1`, as 23 sorted `{target, required}` entries with `property_testing` on `property_ir` and `property_ir_contracts`.
    - Preserve every other key and the file's existing formatting style.
  - `docs/specs/test-quality-remediation-plan.md` §7: replace the `| ir | open | — | — | — | — |` row with one concise row that starts `| ir | done`. The row lists:
    - **Retired/changed symbols:** the Steps 1–7 changes.
    - **Surviving coverage:** see the survivor map in this packet.
    - **Validation:** `cargo test -p slicer-ir --no-fail-fast`.
    - **Remaining gap:** `property_testing` targets not in scope.
- Verify:
  - AC-10 and AC-11 commands.
  - `cargo check --workspace --all-targets`.
  - `cargo clippy --workspace --all-targets -- -D warnings`.
  - `cargo xtask check-literals`.
  - `cargo xtask check-test-quality --report crates/slicer-ir`: 0 unwaived findings in the touched files.
  - `set -o pipefail; cargo test -p slicer-ir --no-fail-fast 2>&1 | tee target/test-output.log`.
  - Reconcile the per-file `#[test]` counts against the packet's census table, and reconcile the binary count.
- Done when: every Verification item in packet.spec.md passes.
