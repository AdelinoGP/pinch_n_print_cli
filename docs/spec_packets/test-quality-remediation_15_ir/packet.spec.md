---
packet: test-quality-remediation_15_ir
status: implemented
backlog_source: docs/specs/test-quality-remediation-plan.md (§5.2; queue row #15; ir/RETIRE, ir/SCHED-IR, ir/SCHED)
---

# slicer-ir test-quality wave

## Goal

Every slicer-ir test that §5.2 names either proves something a plausible production defect would break or is retired with a named survivor. `CURRENT_SLICE_IR_SCHEMA_VERSION` gets exactly one literal pin.

## Why

The §5.2 audit flagged three kinds of problem in `crates/slicer-ir`.

- **Unfalsifiable tests.** These include an empty `#[test]` body, a test that asserts a `SemVer` it built itself, and a layer-contract test that only reads back fixture values.
- **Triplicated version pins.** The same `CURRENT_SLICE_IR_SCHEMA_VERSION` literal is pinned in three files. Each bump must edit all three, and they have already drifted: the doc block on `bridge_detector_schema_versions_are_constant_sourced` still says 4.9.
- **Weak oracles.** Several tests assert on hand-built scaffolding, or on values that equal the defaults, instead of on production behaviour.

All edits are test-only and all live in one crate, so this is one wave packet (plan §4).

## Scope

- In: the test code in these files:
  - `crates/slicer-ir/tests/ir_tests.rs`
  - `crates/slicer-ir/tests/ir_validation_tdd.rs`
  - `crates/slicer-ir/tests/extrusion_line_roundtrip.rs`
  - `crates/slicer-ir/tests/material_boundary_widening_tdd.rs`
  - `crates/slicer-ir/tests/paint_value_hash_tdd.rs`
  - `crates/slicer-ir/tests/fill_holder_cli_binding_tdd.rs`
  - `crates/slicer-ir/tests/entity_id_invariants_tdd.rs`
  - the `#[cfg(test)] mod config_value_percent_tests` in `crates/slicer-ir/src/slice_ir.rs`
- In: the `slicer-ir` key of `docs/specs/test-quality-remediation-census.json` and the `ir` row of plan §7.
- Out: every production item in `crates/slicer-ir/src/**`, including `validate_travel_anchors`, `LayerEntityIdGen`, `PaintValue`'s `Hash`/`PartialEq`, `ConfigView::get_abs_value` and the `WallBoundaryType` wire adapter.
- Out: `property_ir` and `property_ir_contracts`. They need `required-features = ["property_testing"]` and are owned by the proptest workstream.
- Out: the other `ir_tests.rs` serde roundtrips, such as `tests::test_wall_boundary_type`. They are not §5.2 items. This packet only names them as survivors.
- Out: the stale `4.8.0` prose in `crates/slicer-ir/tests/sliced_region_raft_fill_tdd.rs`. It is a comment, not a pin.

## Depends on

None. Rows #1–#14 export no symbols that this packet consumes.

## Design notes

### Item dispositions

Each disposition below was grounded against the tree on 2026-11-27.

| Plan item | Disposition | Evidence / action |
|---|---|---|
| RETIRE `test_infill_type` (`ir_tests.rs` `mod tests`) | FIX: retire | The body holds only comments (R2 empty body). `slicer_ir::slice_ir::InfillType` exists and is decoded by `frozen_region_map_3_0_0_fixture_decodes_unchanged_with_absent_extension_default` (`crates/slicer-ir/tests/region_map_versioned_decode_tdd.rs`). |
| RETIRE `slice_ir_schema_version_is_one_one_zero` (`ir_tests.rs`) | FIX: retire | It builds `SemVer {1,1,0}` and then asserts that same literal (scaffolding). It never reads a production constant. |
| RETIRE review `test_types_ids` (`ir_tests.rs` `mod tests`) | KEEP-review, narrowed | `ObjectId`, `ModuleId`, `RegionId` and `SurfaceGroupId` are used through `slicer_ir::` in other crates' compiled code and tests, and `ModifierId` is used by `crates/slicer-config/src/ingestion.rs`. Drop those five lines. `BridgeRegionId` and `OverhangRegionId` have no use outside `crates/slicer-ir/src`, so this test is the only compile check of their crate-root re-export and their `u64` alias shape. Keep those two bindings, typed against `u64` values, under a `// test-quality: compile witness` waiver. Regression it catches: dropping either re-export from `crates/slicer-ir/src/lib.rs`, or changing either alias's type. |
| RETIRE `flat_layer_contract_remains_unchanged` (`ir_validation_tdd.rs`) | FIX: retire | It asserts `z`, `len` and the default `global_layer_index` of a layer the test built itself. The surviving positive control for `validate_travel_anchors` is the repaired `unique_per_layer_and_resolvable` (SCHED below). The `make_layer` field set is still compiled by `dangling_travel_anchor_rejected`. |
| SCHED-IR schema-pin consolidation | FIX | The live pins are `schema_version_is_current` (`material_boundary_widening_tdd.rs`), `slice_ir_schema_version_is_4_10` (`extrusion_line_roundtrip.rs`; the plan's `_4_9` was renamed, see the queue block's resolved list) and `bridge_detector_schema_versions_are_constant_sourced` (`ir_tests.rs`). The last one is the authority: it pins the 4.10.0 literal and also checks that `SliceIR::default()` and `SurfaceClassificationIR::default()` take their version from the constants. Retire the other two. Correct the authority's doc block, which says `SemVer { 4, 9, 0 }`, to 4.10.0. Keep its exact `assert_eq!` against `SemVer { major: 4, minor: 10, patch: 0 }`. |
| SCHED-IR `material_boundary_widening_tdd.rs` roundtrip vs segments | FIX: merge plus strengthen | The roundtrip input sets of `three_transition_polygon_carries_three_segments`, `new_material_boundary_roundtrips` and `empty_segments_is_valid` merge into one table-driven `material_boundary_segments_roundtrip_postcard` covering 0, 2 and 3 segments. The 3-segment row keeps the cyclic `1→2→3→1` tools. The scaffolding check `segments.len() == 3` is dropped. `exterior_surface_and_interior_unchanged` is retired because `tests::test_wall_boundary_type` (`ir_tests.rs`) runs the same two postcard roundtrips. `old_single_tool_shape_deserializes_via_migration` gains one case for the adapter's precedence branch in the `From<WallBoundaryTypeWire> for WallBoundaryType` impl: a JSON payload with both a non-empty `segments` and an `adjacent_tool` must decode to the `segments` list. That branch is untested today. |
| SCHED-IR `paint_value_hash_tdd.rs` consistency | FIX: replace 4 with 2 | The three "equal values hash equal" tests pass under any deterministic `Hash`, including the float-equality impl that the file header says it guards against. `paint_value_hash_different_variants_differ` asserts a property the file itself calls "not guaranteed by contract". See the replacement tests below. |
| SCHED-IR `slice_ir.rs` `get_abs_value_*` / `get_float_on_*` | FIX: parameterize 15 into 4 | The module is `config_value_percent_tests`, not `tests`. See the table below. |
| SCHED-IR `fill_holder_cli_binding_tdd.rs` short-name vs CLI binding | FIX: strengthen plus retire 1 | See the notes below. |
| SCHED `entity_id_invariants_tdd.rs` | FIX | See the notes below. |

**`paint_value_hash_tdd.rs` replacements.**

- `paint_value_eq_is_bitwise_and_hash_agrees`:
  - `Scalar(1.5)`, `Scalar(2.5)` (with a `.clone()`) and `Custom("x")` pairs are equal and hash equal. This keeps every existing case.
  - `Scalar(f32::NAN)` equals itself and hashes equal. This is the reflexivity that `Eq` needs.
  - `Scalar(0.0)` and `Scalar(-0.0)` are unequal. This follows the bitwise `PartialEq` contract on `PaintValue` (`crates/slicer-ir/src/slice_ir.rs`).
  - Regression it catches: reverting either impl to float `==`. That makes NaN unequal and makes ±0 equal while their `to_bits` hashes differ.
- `paint_value_distinct_variants_are_unequal`: `Scalar(1.0)` vs `Flag(true)` (kept from the old test), `Flag(true)` vs `ToolIndex(1)`, and `ToolIndex(0)` vs `Custom("0")` are all unequal.

**`config_value_percent_tests` tables.** Parameterize the 15 tests into these 4:

| New test | Rows | Comparison |
|---|---|---|
| `get_abs_value_percent_resolves_against_positive_base` | `Percent(25)` and `FloatOrPercent{25, %}` at base 0.4 → 0.1 | Keeps the existing `< 1e-9` tolerance |
| `get_abs_value_exact_cases` | `FloatOrPercent` literal 1.2 at bases 0.4, 0.0 and −5.0; `Percent(25)` at bases 0.0 and −1.0 → `None`; `FloatOrPercent{25, %}` at base 0.0 → `None`; `Float(3.5)` at bases 0.0 and 100.0; `Int(7)` at bases 100.0 and 0.4; `Int(90)` == `Float(90.0)` == `Some(90.0)` at base 100.0; missing key → `None` | Exact `assert_eq!` as today, so no tolerance is loosened |
| `get_float_cases` | `Int(1)`, `Int(-3)`, `Percent` → `None`, `FloatOrPercent` % → `None`, `FloatOrPercent` literal 1.2 | Exact |
| `get_int_still_reads_int_and_rejects_float` | Unchanged | Unchanged |

Every table row carries a label that appears in its failure message. Update the module doc, because its claim that a `percent_zero_base` name filter selects these tests stops being true.

**`fill_holder_cli_binding_tdd.rs` changes.**

- `fill_holders_apply_from_cli_string_values` currently feeds `rectilinear-infill`, which is the default, to three of the four holders. Its value assertions therefore cannot detect a holder whose binding was dropped and left at the default. Give each holder a distinct non-default value. Use `lightning-infill` for `sparse_fill_holder` to absorb the short-name case, and use other `gyroid-infill`-style values for the rest so that crossed wiring also fails. Keep the `applied` assertion.
- Retire `fill_holder_short_name_is_accepted`. Its comment claims `module_id_matches_holder` behaviour, but it only exercises string storage, which the strengthened test already covers. Short-name matching lives in `crates/slicer-scheduler/src/validation.rs` `module_id_matches_holder`. Its survivors are `holder_matching_tdd::module_id_matches_holder_wave_overhangs` (`scheduler_contract`) and `multi_infill_holder_dispatch_tdd::module_id_matcher_accepts_full_and_short_names_for_com_core` (`slicer-runtime` `integration`).

**`entity_id_invariants_tdd.rs` changes.**

- Repair `unique_per_layer_and_resolvable`. Today it checks uniqueness and anchor membership on IDs the test typed in by hand.
  - The repaired test issues the three entity IDs from one `LayerEntityIdGen::new()` and anchors the two travels to issued IDs.
  - It asserts that the issued IDs are pairwise distinct and that `slicer_ir::validate_travel_anchors(&layer)` returns `Ok(())`.
  - It also asserts that a travel anchored to a further `gen.next()` value, never assigned to an entity, makes `validate_travel_anchors` return `Err`. This contrast stops a constant-`Ok` validator from passing.
- Merge `id_gen_no_collision_under_contention` into `id_gen_is_strictly_monotonic`:
  - The merged test uses 10 calls, the union of the old 5 and 10.
  - It asserts that the first ID is 1, that the sequence is strictly increasing and that all IDs are distinct.
  - It does not pin unit steps, because the documented contract on `LayerEntityIdGen::next` is "strictly-monotonic ID starting at 1".
  - Keep the file-scope `static_assertions::assert_not_impl_any!(slicer_ir::LayerEntityIdGen: Send, Sync);` byte-for-byte. It is a module item, not a test body.
- Keep `entity_id_round_trips_through_serde` unchanged.

### Survivor map (every retirement)

| Retired / merged test | File | Surviving coverage |
|---|---|---|
| `tests::test_infill_type` | `ir_tests.rs` | `frozen_region_map_3_0_0_fixture_decodes_unchanged_with_absent_extension_default` (`region_map_versioned_decode_tdd`) |
| `slice_ir_schema_version_is_one_one_zero` | `ir_tests.rs` | `bridge_detector_schema_versions_are_constant_sourced` (`ir_tests`) |
| `slice_ir_schema_version_is_4_10` | `extrusion_line_roundtrip.rs` | same authority |
| `schema_version_is_current` | `material_boundary_widening_tdd.rs` | same authority |
| `three_transition_polygon_carries_three_segments`, `new_material_boundary_roundtrips`, `empty_segments_is_valid` | `material_boundary_widening_tdd.rs` | `material_boundary_segments_roundtrip_postcard` (0, 2 and 3 segment rows) |
| `exterior_surface_and_interior_unchanged` | `material_boundary_widening_tdd.rs` | `tests::test_wall_boundary_type` (`ir_tests`) |
| `flat_layer_contract_remains_unchanged` | `ir_validation_tdd.rs` | repaired `unique_per_layer_and_resolvable` (positive `validate_travel_anchors` control); `dangling_travel_anchor_rejected` |
| 4 `paint_value_hash_*` tests | `paint_value_hash_tdd.rs` | `paint_value_eq_is_bitwise_and_hash_agrees`, `paint_value_distinct_variants_are_unequal` |
| 15 `config_value_percent_tests` fns | `src/slice_ir.rs` | the 4 tests in the table above (every input row kept) |
| `fill_holder_short_name_is_accepted` | `fill_holder_cli_binding_tdd.rs` | strengthened `fill_holders_apply_from_cli_string_values` (`lightning-infill` row); scheduler `module_id_matches_holder_wave_overhangs` |
| `id_gen_no_collision_under_contention` | `entity_id_invariants_tdd.rs` | merged `id_gen_is_strictly_monotonic` (10 calls); file-scope `assert_not_impl_any!` |

### Census (before → after)

The counts were derived on 2026-11-27. The implementer must re-derive them at the start of the work.

- **Targets.** `cargo metadata` lists 23 `slicer-ir` test targets. The committed census key lists 20, missing `property_ir`, `property_ir_contracts` and `region_map_versioned_decode_tdd`. After this packet the key lists all 23 live targets, with `"required": ["property_testing"]` on the two property targets. No target is added or removed.
- **`#[test]` counts per edited file:**

  | File | Before | After |
  |---|---|---|
  | `ir_tests.rs` | 49 | 47 |
  | `extrusion_line_roundtrip.rs` | 3 | 2 |
  | `material_boundary_widening_tdd.rs` | 6 | 2 |
  | `paint_value_hash_tdd.rs` | 4 | 2 |
  | `fill_holder_cli_binding_tdd.rs` | 3 | 2 |
  | `ir_validation_tdd.rs` | 3 | 2 |
  | `entity_id_invariants_tdd.rs` | 4 | 3 |
  | `src/slice_ir.rs` | 15 | 4 |

### Constraints

- Test-only. Any production defect found while implementing becomes an Open-question follow-up, not a fix.
- Canonical pins stay exact. The 4.10.0 `assert_eq!`, the 2.0.0 surface-classification pin and the `1e-9` percent tolerance are not loosened.
- <!-- snippet: wasm-staleness -->
  Feeds guest WASM: run `cargo xtask build-guests --check` after edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness). Editing the inline test module in `crates/slicer-ir/src/slice_ir.rs` changes every guest's content fingerprint (`input_fingerprint_bytes` in `xtask/src/build_guests.rs` hashes all of `src/`). Run `cargo xtask build-guests` after Step 5 so the tree is left fresh. No guest test is touched.

## Acceptance criteria

All commands run from the workspace root after `set -o pipefail; mkdir -p target`.

- **AC-1** The retired names no longer register, and each is absent from its binary's `--list` roster:
  - `test_infill_type` and `slice_ir_schema_version_is_one_one_zero` in `ir_tests`
  - `slice_ir_schema_version_is_4_10` in `extrusion_line_roundtrip`
  - `schema_version_is_current` and `exterior_surface_and_interior_unchanged` in `material_boundary_widening_tdd`
  - `flat_layer_contract_remains_unchanged` in `ir_validation_tdd`

  `cargo test -p slicer-ir --test ir_tests -- --list 2>&1 | tee target/test-output.log`, then `! grep -E '(test_infill_type|slice_ir_schema_version_is_one_one_zero): test' target/test-output.log`. Use the same pattern on the other three binaries with their names.
- **AC-2** `CURRENT_SLICE_IR_SCHEMA_VERSION` has exactly one literal pin: `rg -c 'minor: 10' crates/slicer-ir/tests` reports only `ir_tests.rs:1`, and no field-access pin remains: `! rg -n 'CURRENT_SLICE_IR_SCHEMA_VERSION\.(major|minor)' crates/slicer-ir/tests`. `bridge_detector_schema_versions_are_constant_sourced` passes, and its doc block reads `SemVer { 4, 10, 0 }` (`rg -q 'SemVer \{ 4, 10, 0 \}' crates/slicer-ir/tests/ir_tests.rs`). `cargo test -p slicer-ir --test ir_tests -- bridge_detector_schema_versions_are_constant_sourced --exact 2>&1 | tee target/test-output.log` reports `1 passed`.
- **AC-3** `tests::test_types_ids` passes, carries a `// test-quality: compile witness` waiver naming `BridgeRegionId` and `OverhangRegionId`, and binds no other alias: `! rg -n 'let _(obj|mod|module|surf_group|region)_id' crates/slicer-ir/tests/ir_tests.rs`. `cargo test -p slicer-ir --test ir_tests -- tests::test_types_ids --exact 2>&1 | tee target/test-output.log` reports `1 passed`.
- **AC-4** `material_boundary_widening_tdd` lists exactly `material_boundary_segments_roundtrip_postcard` and `old_single_tool_shape_deserializes_via_migration`, and both pass. The migration test includes a payload carrying both `segments` and `adjacent_tool`. `cargo test -p slicer-ir --test material_boundary_widening_tdd 2>&1 | tee target/test-output.log` reports `2 passed`.
- **AC-5** `paint_value_hash_tdd` lists exactly `paint_value_eq_is_bitwise_and_hash_agrees` and `paint_value_distinct_variants_are_unequal`, and both pass. The first asserts `PaintValue::Scalar(0.0) != PaintValue::Scalar(-0.0)` and asserts that two separately constructed `Scalar(f32::NAN)` values are equal (no `x == x` self-comparison). `cargo test -p slicer-ir --test paint_value_hash_tdd 2>&1 | tee target/test-output.log` reports `2 passed`.
- **AC-6** `config_value_percent_tests` holds exactly `get_abs_value_percent_resolves_against_positive_base`, `get_abs_value_exact_cases`, `get_float_cases` and `get_int_still_reads_int_and_rejects_float`, and all pass. `cargo test -p slicer-ir --lib config_value_percent_tests 2>&1 | tee target/test-output.log` reports `4 passed`.
- **AC-7** `fill_holder_cli_binding_tdd` reports `2 passed`, the four holder `ConfigValue::String` inputs are pairwise distinct (so crossed wiring fails), and no holder input feeds the default value: `! rg -q 'ConfigValue::String\("rectilinear-infill"' crates/slicer-ir/tests/fill_holder_cli_binding_tdd.rs`. The only remaining `rectilinear-infill` occurrences are the `fill_holders_default_to_rectilinear` assertions. `cargo test -p slicer-ir --test fill_holder_cli_binding_tdd 2>&1 | tee target/test-output.log`
- **AC-8** `entity_id_invariants_tdd` reports `3 passed`. `unique_per_layer_and_resolvable` calls `LayerEntityIdGen::new` and `validate_travel_anchors`, and asserts both the `Ok` and the dangling `Err` outcomes. The `assert_not_impl_any!(slicer_ir::LayerEntityIdGen: Send, Sync)` line is present: `rg -q 'assert_not_impl_any!\(slicer_ir::LayerEntityIdGen: Send, Sync\)' crates/slicer-ir/tests/entity_id_invariants_tdd.rs`. `cargo test -p slicer-ir --test entity_id_invariants_tdd 2>&1 | tee target/test-output.log`
- **AC-9** The survivors still pass:
  - `cargo test -p slicer-ir --test ir_tests -- tests::test_wall_boundary_type --exact 2>&1 | tee target/test-output.log` reports `1 passed`.
  - `cargo test -p slicer-ir --test region_map_versioned_decode_tdd -- frozen_region_map_3_0_0_fixture_decodes_unchanged_with_absent_extension_default --exact 2>&1 | tee target/test-output.log` reports `1 passed`.
  - `cargo test -p slicer-scheduler --test scheduler_contract -- holder_matching_tdd 2>&1 | tee target/test-output.log` reports a non-zero `passed` count.
- **AC-10** The census key `slicer-ir` equals the live `cargo metadata` test-target set, 23 entries with `property_testing` on the two property targets: `cargo metadata --no-deps --format-version 1 | python -c "import json,sys; m=json.load(sys.stdin); live=sorted((t['name'],t.get('required-features') or []) for p in m['packages'] if p['name']=='slicer-ir' for t in p['targets'] if 'test' in t['kind']); c=sorted((e['target'],e['required']) for e in json.load(open('docs/specs/test-quality-remediation-census.json'))['slicer-ir']); sys.exit(live!=c)"`
- **AC-11** The plan §7 `ir` row is updated: `grep -E '^\| ir \| done' docs/specs/test-quality-remediation-plan.md`
- **AC-N1** The strengthened oracles reject the defects they name. In a scratch edit that is not committed, change `PaintValue`'s `PartialEq` `Scalar` arm to `a == b`. `paint_value_hash_tdd` must fail. Revert the edit, then confirm that the `impl PartialEq for PaintValue` body is back to HEAD: `! git diff -U0 -- crates/slicer-ir/src/slice_ir.rs | grep -q 'to_bits() == b.to_bits'`. Step 5's `config_value_percent_tests` hunk is the only diff allowed in that file. `cargo test -p slicer-ir --test paint_value_hash_tdd 2>&1 | tee target/test-output.log`

## Verification

- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality --report crates/slicer-ir`: 0 unwaived findings in the touched files
- `cargo xtask build-guests --check`: exit 0, after the `cargo xtask build-guests` rebuild that Step 5 requires
- `set -o pipefail; cargo test -p slicer-ir --no-fail-fast 2>&1 | tee target/test-output.log`. This covers every non-gated target and `--lib`. The `property_testing` targets are out of scope. Reconcile the binary count against the 21 non-gated targets plus the lib and doc-test binaries.

## Docs impact

- `docs/specs/test-quality-remediation-plan.md` §7 `ir` row: `grep -E '^\| ir \| done' docs/specs/test-quality-remediation-plan.md`
- `docs/specs/test-quality-remediation-census.json` `slicer-ir` key (AC-10)
- No IR, WIT or contract doc changes, because the edits are test-only.

## Open questions

- [FWD] If renaming `bridge_detector_schema_versions_are_constant_sourced` to a version-authority name is wanted, it is a cosmetic follow-up. This packet keeps the name to avoid roster churn.
- [FWD] If AC-N1's scratch mutation does not fail, the replacement oracle is wrong. Redesign the test; never weaken the mutation.

## Deviations

- **Two files outside Scope were edited to clear `cargo xtask check-literals` (Verification).** The gate failed on violations that predated this packet: `sample_2x2_config` in the test module of `crates/slicer-ir/src/imex.rs` (commit a72bf524) and `make_extrusion_entity` in `modules/core-modules/wipe-tower/tests/wipe_tower_tdd.rs` (commit a501b234). The user approved fixing them as a separate change. Both now use a `..` rest; no field value changed.
- **`Hash` is not independently gated.** The Design notes say `paint_value_eq_is_bitwise_and_hash_agrees` catches a revert of either impl. Its hash assertions compare identically built values, so only a `PartialEq` revert is caught. The test comments say so.
