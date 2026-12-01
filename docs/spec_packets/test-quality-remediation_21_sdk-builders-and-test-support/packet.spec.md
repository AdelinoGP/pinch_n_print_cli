---
packet: test-quality-remediation_21_sdk-builders-and-test-support
status: draft
backlog_source: docs/specs/test-quality-remediation-plan.md
task_ids:
  - 'sdk/SDK (builders)'
  - 'sdk/RETIRE'
  - 'sdk/§2'
  - 'sdk/Migration guards'
  - 'sdk/CROSS'
---

# test-quality-remediation_21_sdk-builders-and-test-support

## Goal

Merge the slicer-sdk builder and fixture tests into exact-readback tests that keep every case the old tests used. Retire the tests that cannot fail: the FRU-override, `Debug`, namespace and dirty-install tests. Keep the two source-grep migration guards with waivers. Record a KEEP-review verdict on the SDK simplify wrapper against its wasm-host twin. Update the §7 `sdk` ledger row.

## Why

Plan §5.8 lists the SDK builder items as FIX, the three RETIRE files and the mock-host `_a` test as FIX, the migration guards as KEEP, and CROSS as KEEP-review. Grounding against the working tree on 2026-11-27 found these false greens:

- **Twin test.** `modify_entity_by_id_applies` in `crates/slicer-sdk/tests/finalization_builder_tdd.rs` has the same body as `modify_entity_set_speed_factor_applies`. The survivor also asserts `speed_profiles.is_empty()`.
- **Single-field and length-only tests.**
  - The four `tool_change` tests each check two of the three fields. Only `(11, 3, 7)` has three distinct arguments.
  - The setter round trips in `crates/slicer-sdk/tests/test_support_slice_region_view_builder_setters_tdd.rs` compare `len()` only.
  - The `builder_sets_*` tests in the two view-builder files each set one field.
- **A field hole.** Neither the full-chain test nor the default-isolation test in the setters file covers `internal_bridge_areas`. A setter that writes `internal_bridge_areas` into `bridge_areas` passes both.
- **Tests that cannot fail.**
  - The three `*_composes_with_struct_update` tests assert the field they just overrode.
  - The three `*_debug_impl` tests check a derived `Debug` name.
  - `loop_type_namespace_distinct_from_extrusion_role` is `let _ = LoopType::Outer;`.
  - `_a_first_install_leaves_mesh_source_dirty` asserts nothing.

All of these files are SDK test-support and builder tests that no other row owns. Row #20 owns the module-trait files. That makes this one slice.

## Scope

- In: test code in these files under `crates/slicer-sdk/tests/`:
  - `finalization_builder_tdd.rs`
  - `test_support_tool_change_tdd.rs`
  - `test_support_layer_collection_fixture_builder_tdd.rs` (only `add_tool_change_preserves_insertion_order`)
  - `test_support_config_view_builder_tdd.rs`
  - `test_support_slice_region_view_builder_setters_tdd.rs`
  - `test_support_slice_region_view_builder_tdd.rs`
  - `test_support_perimeter_region_view_builder_tdd.rs`
  - `test_support_fixture_bases_tdd.rs`
  - `test_support_output_capture_tdd.rs`
  - `test_support_print_entity_tdd.rs`
  - `test_support_mock_host_isolation_tdd.rs`
  - `paint_region_transport_widening_tdd.rs` (doc comments and the guard waiver only)
  - `host_wrappers_tdd.rs` (markers only)
- In: the `| sdk |` row of §7 in `docs/specs/test-quality-remediation-plan.md`.
- Out (row #20): `layer_module_tdd.rs`, `prepass_module_tdd.rs`, `postpass_module_tdd.rs`, `finalization_module_tdd.rs`, `smoke.rs`, and the `slicer-sdk` census key regeneration.
- Out: `docs/specs/test-quality-remediation-census.json`. This packet adds and removes no test target, so the `slicer-sdk` key it would write is identical to #20's post-state.
- Out: the wasm-host simplify tests in `crates/slicer-wasm-host/tests/contract/host_services_tdd.rs` (row #23).
- Out: any change under `crates/*/src`. A production defect found while implementing becomes an open question.

## Depends on

- `docs/spec_packets/test-quality-remediation_20_sdk-module-contracts/` (draft). This packet consumes no symbol from it. Implementation must wait for #20 to land, for two reasons:
  - Both packets edit the single `| sdk |` §7 row. #20 sets it to `partial (row #20 sdk-module-contracts)`, and this packet closes it.
  - AC-8 reads the 33-entry `slicer-sdk` census key that #20 writes.

## Design notes

### Item dispositions (grounded on the working tree, 2026-11-27)

| Plan item | Disposition | Evidence |
|---|---|---|
| `finalization_builder_tdd.rs` merge, preserving the `speed_profiles.is_empty()` distinction and the upsert row | FIX (retire the twin) | `modify_entity_by_id_applies` and `modify_entity_set_speed_factor_applies` build the same three entities, apply the same `EntityMutation::SetSpeedFactor(0.5)` to entity 2 and make the same per-entity assertions. Only the survivor asserts `layers[0].speed_profiles.is_empty()`: a whole-entity speed factor writes no `EntitySpeedProfile` row, unlike `SetPointSpeedFactors`. `modify_entity_set_point_speed_factors_upsert_replaces_row` (one row, second payload wins) stays unchanged. |
| Tool-change consolidation | FIX (merge into a table) | The four tests in `test_support_tool_change_tdd.rs` call `slicer_sdk::test_support::fixtures::tool_change` and assert subsets of fields. Three of the four inputs repeat `from_tool = 0`. In `test_support_layer_collection_fixture_builder_tdd.rs`, `add_tool_change_preserves_insertion_order` checks only `after_entity_index`. |
| Config-view builder table | FIX (merge into a table) | Each of the eight single-value tests in `test_support_config_view_builder_tdd.rs` exercises one `ConfigViewBuilder` setter. The two overwrite tests check last-write-wins. `ConfigViewBuilder::float_or_percent` (`crates/slicer-sdk/src/test_support/fixtures.rs`) has no test, although the file header claims "all five ConfigValue variants". |
| View-builder settables incl. last-write-wins | FIX (merge, strengthen to exact equality, close the hole) | Setters file: the eight `*_round_trip` tests plus `full_setter_chain_threads_all_seven_fields` check the four `Vec` fields by `len()` only. The chain and `unset_setters_leave_other_fields_at_default` both skip `internal_bridge_areas`. Last-write-wins is pinned only for the scalar `bridge_orientation_deg`. `test_support_slice_region_view_builder_tdd.rs`: five single-field `builder_sets_*` tests. The `add_polygon`/`add_infill_area`/auto-clone tests check `len()` only. |
| Perimeter builder both IDs | FIX (merge) | `builder_sets_object_id` and `builder_sets_region_id` in `test_support_perimeter_region_view_builder_tdd.rs` each set one ID. |
| "Perimeter builder `internal_bridge_areas` hole" | RELOCATED | `PerimeterRegionViewBuilder` and `PerimeterRegionView` (`crates/slicer-sdk/src/test_support/fixtures.rs`, `crates/slicer-sdk/src/views.rs`) have no `internal_bridge_areas` field or setter. The hole is in the `SliceRegionViewBuilder` setters file (row above) and is fixed there. |
| RETIRE `test_support_fixture_bases_tdd.rs` FRU-overridden-field assertions | FIX (retire 3) | `print_entity_base_composes_with_struct_update`, `wall_loop_base_composes_with_struct_update` and `ordered_entity_view_base_composes_with_struct_update` each assert only the field they set in the FRU literal. That holds for every base function that returns the named type. |
| RETIRE `test_support_output_capture_tdd.rs` debug_impl trio | FIX (retire 3; keep the rest) | `infill_capture_debug_impl`, `perimeter_capture_debug_impl` and `support_capture_debug_impl` check `format!("{cap:?}")` against a `#[derive(Debug, Default)]` name (`crates/slicer-sdk/src/test_support/capture.rs`). The plan's "capture/reset/drain" has no `reset`/`drain` API in `capture.rs`. It maps to the 15 push/accessor/replace tests, which stay unchanged. `all_captures_implement_default` is the Default witness and gets a compile-witness waiver. |
| RETIRE `test_support_print_entity_tdd.rs` namespace-distinct | FIX (retire 1) | `loop_type_namespace_distinct_from_extrusion_role` is `let _ = LoopType::Outer;` on a `slicer_ir` import. The export witness is `print_entity` reached through `slicer_sdk::test_prelude::*`. The three remaining tests in the file keep that witness. |
| §2 mock-host `_a`/`_b` | FIX (retire `_a`) | `_a_first_install_leaves_mesh_source_dirty` installs and returns, and asserts nothing. `_b_second_test_sees_cleared_state_after_reset` installs, checks `Some(7.0)`, resets, and checks `None` on its own thread. It does not depend on test order. |
| Migration guards `closure_api_is_fully_removed`, `contour_points_api_is_fully_removed` | KEEP (waiver + marker) | Both are source-grep guards (docs/22 §2.5 use (a)), and docs/22 §2.5 cites the first by name. They pass on HEAD: `crates/slicer-sdk/src/traits.rs` holds no `F: FnOnce(&mut PrintEntity)` or `F: Fn(&PrintEntity)`, and `crates/slicer-sdk/src/prepass_builders.rs` holds no `contour_points`. The repo has no compile-fail harness (#19 decision), so both stay until compile-fail equivalents exist. Their stale "RED state / FAILS NOW" doc comments are rewritten. |
| Stale `transport_widened` comments | FIX (comments only) | `paint_region_transport_widening_tdd.rs` says `transport_round_trip_tests` is gated behind `#[cfg(feature = "transport_widened")]`. No such attribute or feature exists: `crates/slicer-sdk/Cargo.toml` `[features]` has `test`, `property_testing` and `property_testing_scad`. All 3 tests are listed and run. |
| CROSS: SDK host wrappers vs wasm-host simplify | KEEP-review (marker) | `slicer_sdk::host::simplify_polygon` (`crates/slicer-sdk/src/host.rs`) has a native, non-`wasm32` copy of the collinear drop. The wasm-host implements the same contract separately in `simplify_polygon_collinear` (`crates/slicer-wasm-host/src/host.rs`). These are two implementations, so both test families stay. Core-cross (#13) already marked `simplify_polygon_drops_collinear_vertices` and `simplify_polygon_short_input_returned_as_is` against core `expolygons_simplify`. This packet adds a second marker that names the wasm-host twin. The wasm-host tests belong to #23. |

### Merge rules (never drop a covered field or input variant)

- **Tool change.** `tool_change_threads_every_argument_into_its_field` iterates a literal array of the four original inputs `(5, 0, 3)`, `(0, 0, 1)`, `(42, 0, 7)`, `(11, 3, 7)`. For each it asserts `tool_change(a, f, t) == ToolChange { after_entity_index: a, from_tool: f, to_tool: t }`. The independent oracle is the named literal, so a swap of any two parameters fails on `(11, 3, 7)`. `add_tool_change_preserves_insertion_order` asserts `ir.tool_changes == vec![tool_change(0, 0, 1), tool_change(3, 0, 2)]`.
- **Config view.**
  - `each_setter_stores_its_config_value_variant` iterates literal rows of `(key, fn(ConfigViewBuilder) -> ConfigViewBuilder, ConfigValue)`. For each row, the built config has `len() == 1` and `get(key) == Some(&expected)`. The rows are every original input plus two new `float_or_percent` rows:
    - `bool` `true`, `bool` `false`;
    - `int` `42`;
    - `float` `0.15`;
    - `string` `"grid"`;
    - `list` `[Float(1.0), Float(2.0)]`, `list` `[]`, `list` `[Int(1), String("two"), Bool(true)]`;
    - `float_or_percent(50.0, true)` and `float_or_percent(0.42, false)`, giving `ConfigValue::FloatOrPercent { value, is_percent }`.
  - `last_write_wins_across_variants` keeps both overwrite inputs: `int(1)` then `float(2.0)` gives `Float(2.0)`, and `bool(true)` then `string("hello")` gives `String("hello")`. Both have `len() == 1`.
  - `empty_builder_produces_empty_config` and `chaining_all_variants` stay unchanged.
- **Slice region setters.**
  - `setter_chain_threads_all_eight_settable_fields` sets all eight setters and asserts each with exact equality, using the original round-trip values:
    - `top_shell_index(Some(2))`, `bottom_shell_index(Some(3))`;
    - `top_solid_fill` = `[rect_polygon(0.0, 0.0, 4.0, 6.0)]`;
    - `bottom_solid_fill` = the original two-polygon vector;
    - `is_bridge(true)`;
    - `bridge_areas` = `[rect_polygon(0.0, 0.0, 10.0, 2.0)]`;
    - `internal_bridge_areas` = a different vector, e.g. `[rect_polygon(20.0, 0.0, 6.0, 2.0), rect_polygon(30.0, 0.0, 4.0, 2.0)]`;
    - `bridge_orientation_deg(45.0)`, checked within `f32::EPSILON`.

    The four `Vec` fields hold pairwise-different vectors, so a cross-wired setter fails.
  - `unset_setters_leave_other_fields_at_default` also asserts `internal_bridge_areas().is_empty()`. It gains a second probe that sets only `internal_bridge_areas` and asserts that `bridge_areas()` and the other six stay at default.
  - `repeated_setter_calls_last_write_wins` covers:
    - `bridge_orientation_deg` `15.0` then `90.0` gives `90.0`;
    - `is_bridge(true).is_bridge(true)` gives `true`, the original idempotency input;
    - `is_bridge(true).is_bridge(false)` gives `false`;
    - `bridge_areas(A).bridge_areas(B)` gives exactly `B`: replace, not append.
  - `default_builder_matches_baseline` (Invariant G) stays unchanged.
- **Slice region builder.**
  - `builder_threads_every_scalar_setter` sets `object_id("test-obj")`, `region_id(42)`, `z(1.2)`, `effective_layer_height(0.3)` and `has_nonplanar(true)`. Every value differs from the default. It asserts each with the original `f32::EPSILON` tolerance.
  - `builder_add_polygon_adds_to_polygons`, `builder_add_infill_area_adds_independently` and `infill_areas_default_to_polygons_when_none_added` move from `len()` to exact vector equality against the polygons pushed. The auto-clone test asserts `infill_areas() == polygons()`.
  - The other tests stay unchanged.
- **Perimeter builder.** `builder_sets_object_id_and_region_id` sets `object_id("test-obj")` and `region_id(42)` together and asserts both.
- **Markers.**
  - Every kept KEEP-review test carries a `// KEEP-review (sdk-builders-and-test-support):` line that names its regression input, in the core-cross marker style.
  - The two migration guards carry `// test-quality: migration guard — …` waivers. Each names the absent API and the missing compile-fail harness.
  - `all_captures_implement_default` carries `// test-quality: compile witness — …`.

### Survivor map

| Retired / merged test | File | Surviving coverage |
|---|---|---|
| `modify_entity_by_id_applies` | `finalization_builder_tdd.rs` | `modify_entity_set_speed_factor_applies` (same inputs and assertions, plus `speed_profiles.is_empty()`) |
| `tool_change_threads_after_entity_index_and_tool_index`, `tool_change_threads_from_tool_explicitly`, `tool_change_round_trip_varies_anchor`, `tool_change_round_trips_nonzero_from_tool` | `test_support_tool_change_tdd.rs` | `tool_change_threads_every_argument_into_its_field` |
| `bool_true_value`, `bool_false_value`, `int_value`, `float_value`, `string_value`, `list_of_floats`, `list_empty`, `list_of_mixed_types` | `test_support_config_view_builder_tdd.rs` | `each_setter_stores_its_config_value_variant` |
| `overwrite_same_key`, `overwrite_bool_with_string` | `test_support_config_view_builder_tdd.rs` | `last_write_wins_across_variants` |
| `top_shell_index_round_trip`, `top_solid_fill_round_trip`, `bottom_shell_index_round_trip`, `bottom_solid_fill_round_trip`, `is_bridge_round_trip`, `bridge_areas_round_trip`, `internal_bridge_areas_round_trip`, `bridge_orientation_deg_round_trip`, `full_setter_chain_threads_all_seven_fields` | `test_support_slice_region_view_builder_setters_tdd.rs` | `setter_chain_threads_all_eight_settable_fields` |
| `is_bridge_setter_is_idempotent`, `bridge_orientation_deg_last_write_wins` | `test_support_slice_region_view_builder_setters_tdd.rs` | `repeated_setter_calls_last_write_wins` |
| `builder_sets_object_id`, `builder_sets_region_id`, `builder_sets_z`, `builder_sets_effective_layer_height`, `builder_sets_has_nonplanar` | `test_support_slice_region_view_builder_tdd.rs` | `builder_threads_every_scalar_setter` |
| `builder_sets_object_id`, `builder_sets_region_id` | `test_support_perimeter_region_view_builder_tdd.rs` | `builder_sets_object_id_and_region_id` |
| `print_entity_base_composes_with_struct_update`, `wall_loop_base_composes_with_struct_update`, `ordered_entity_view_base_composes_with_struct_update` | `test_support_fixture_bases_tdd.rs` | Base values: `print_entity_base_has_safe_fixture_values`, `wall_loop_base_preserves_fields_and_maps_roles`, `ordered_entity_view_base_has_safe_fixture_values`. FRU compile witnesses: `..print_entity_base(` in `finalization_builder_tdd.rs` `make_entity`, `..wall_loop_base(` in `test_support_output_capture_tdd.rs` `dummy_wall_loop`, and the `ordered_entity_view_base` doctest in `crates/slicer-sdk/src/test_support/fixtures.rs` |
| `infill_capture_debug_impl`, `perimeter_capture_debug_impl`, `support_capture_debug_impl` | `test_support_output_capture_tdd.rs` | none needed: derived `Debug` (§2.8). `all_captures_implement_default` stays as the Default witness. |
| `loop_type_namespace_distinct_from_extrusion_role` | `test_support_print_entity_tdd.rs` | Export witness `print_entity` via `test_prelude::*`: `print_entity_round_trip_preserves_inputs`, `print_entity_uses_named_construction_for_outer_wall`, `print_entity_empty_points_still_constructs` |
| `_a_first_install_leaves_mesh_source_dirty` | `test_support_mock_host_isolation_tdd.rs` | `_b_second_test_sees_cleared_state_after_reset` |

Strengthened in place, names unchanged:

- `unset_setters_leave_other_fields_at_default`;
- `builder_add_polygon_adds_to_polygons`, `builder_add_infill_area_adds_independently`, `infill_areas_default_to_polygons_when_none_added`;
- `add_tool_change_preserves_insertion_order`.

Marker or waiver only:

- `closure_api_is_fully_removed`;
- `doc_grep_tests::contour_points_api_is_fully_removed`;
- `all_captures_implement_default`;
- `simplify_polygon_drops_collinear_vertices`, `simplify_polygon_short_input_returned_as_is`.

### Counts (`cargo test -p slicer-sdk --features test --test <target> -- --list`, "before" measured 2026-11-27)

| Target (= file stem) | `#[test]` before | `#[test]` after |
|---|---|---|
| `finalization_builder_tdd` | 19 | 18 |
| `test_support_tool_change_tdd` | 4 | 1 |
| `test_support_layer_collection_fixture_builder_tdd` | 5 | 5 |
| `test_support_config_view_builder_tdd` | 12 | 4 |
| `test_support_slice_region_view_builder_setters_tdd` | 13 | 4 |
| `test_support_slice_region_view_builder_tdd` | 12 | 8 |
| `test_support_perimeter_region_view_builder_tdd` | 19 | 18 |
| `test_support_fixture_bases_tdd` | 6 | 3 |
| `test_support_output_capture_tdd` | 19 | 16 |
| `test_support_print_entity_tdd` | 4 | 3 |
| `test_support_mock_host_isolation_tdd` | 2 | 1 |
| `paint_region_transport_widening_tdd` | 3 | 3 |
| `host_wrappers_tdd` | 12 | 12 |

Census `slicer-sdk` targets: this packet adds or removes none, so the count stays at #20's post-state. `cargo metadata --no-deps --format-version 1` reports 33 on 2026-11-27, and #20 writes that key from it. The census JSON is not edited.

### Invocation facts

- Every touched target except `paint_region_transport_widening_tdd` has `required-features = ["test"]` (`crates/slicer-sdk/Cargo.toml`). `paint_region_transport_widening_tdd` is auto-discovered and ungated.
- No touched file has a `#![cfg(feature` gate. Every command uses `--features test`.
- No guest, component or dispatch test is touched, and no file under `crates/slicer-sdk/src` changes. `cargo xtask build-guests --check` is therefore not a gate here.

## Acceptance criteria

All test commands run with `set -o pipefail; mkdir -p target` and end with `2>&1 | tee target/test-output.log`. Results are read from the log.

- **AC-1** `finalization_builder_tdd` passes with exactly 18 tests. `modify_entity_set_speed_factor_applies` still contains `speed_profiles.is_empty()`, and `modify_entity_set_point_speed_factors_upsert_replaces_row` passes unchanged. `cargo test -p slicer-sdk --features test --test finalization_builder_tdd 2>&1 | tee target/test-output.log` (expect `test result: ok. 18 passed`).
- **AC-2** `test_support_tool_change_tdd` has the single test `tool_change_threads_every_argument_into_its_field`, which compares against `ToolChange { after_entity_index, from_tool, to_tool }` literals for all four original inputs, including `(11, 3, 7)`. `add_tool_change_preserves_insertion_order` asserts whole-`ToolChange` equality. `cargo test -p slicer-sdk --features test --test test_support_tool_change_tdd --test test_support_layer_collection_fixture_builder_tdd 2>&1 | tee target/test-output.log` (expect `1 passed` and `5 passed`).
- **AC-3** `test_support_config_view_builder_tdd` passes with exactly 4 tests:
  - `empty_builder_produces_empty_config`
  - `chaining_all_variants`
  - `each_setter_stores_its_config_value_variant`, whose rows include `ConfigValue::FloatOrPercent { value: 50.0, is_percent: true }`
  - `last_write_wins_across_variants`

  `cargo test -p slicer-sdk --features test --test test_support_config_view_builder_tdd 2>&1 | tee target/test-output.log` (expect `4 passed`).
- **AC-4** `test_support_slice_region_view_builder_setters_tdd` passes with exactly 4 tests:
  - `default_builder_matches_baseline`
  - `unset_setters_leave_other_fields_at_default`
  - `setter_chain_threads_all_eight_settable_fields`
  - `repeated_setter_calls_last_write_wins`

  The chain test asserts `view.internal_bridge_areas()` equal to a vector that differs from the `bridge_areas` vector. `cargo test -p slicer-sdk --features test --test test_support_slice_region_view_builder_setters_tdd 2>&1 | tee target/test-output.log` (expect `4 passed`), then `grep -c 'internal_bridge_areas' crates/slicer-sdk/tests/test_support_slice_region_view_builder_setters_tdd.rs` ≥ `4`.
- **AC-5** `test_support_slice_region_view_builder_tdd` passes with 8 tests, including `builder_threads_every_scalar_setter`. `test_support_perimeter_region_view_builder_tdd` passes with 18 tests, including `builder_sets_object_id_and_region_id`. `cargo test -p slicer-sdk --features test --test test_support_slice_region_view_builder_tdd --test test_support_perimeter_region_view_builder_tdd 2>&1 | tee target/test-output.log` (expect `8 passed` and `18 passed`).
- **AC-6** The RETIRE and §2 targets pass with these counts:
  - `test_support_fixture_bases_tdd` 3;
  - `test_support_output_capture_tdd` 16, still listing `all_captures_implement_default`;
  - `test_support_print_entity_tdd` 3;
  - `test_support_mock_host_isolation_tdd` 1 (`_b_second_test_sees_cleared_state_after_reset`).

  `cargo test -p slicer-sdk --features test --test test_support_fixture_bases_tdd --test test_support_output_capture_tdd --test test_support_print_entity_tdd --test test_support_mock_host_isolation_tdd 2>&1 | tee target/test-output.log` (expect `3`, `16`, `3`, `1 passed`).
- **AC-7** Both migration guards still pass and carry waivers. `paint_region_transport_widening_tdd` no longer mentions `transport_widened`. Commands:
  - `cargo test -p slicer-sdk --features test --test paint_region_transport_widening_tdd --test finalization_builder_tdd 2>&1 | tee target/test-output.log` (expect `3 passed` and `18 passed`);
  - `grep -c 'transport_widened' crates/slicer-sdk/tests/paint_region_transport_widening_tdd.rs` = `0`;
  - `grep -c 'test-quality: migration guard' crates/slicer-sdk/tests/paint_region_transport_widening_tdd.rs crates/slicer-sdk/tests/finalization_builder_tdd.rs` = `1` per file;
  - `grep -c 'KEEP-review (sdk-builders-and-test-support)' crates/slicer-sdk/tests/host_wrappers_tdd.rs` ≥ `2`.
- **AC-8** The `slicer-sdk` census key still matches `cargo metadata`, which shows that this packet added or removed no target. The check below prints `OK`:

  ```bash
  cargo metadata --no-deps --format-version 1 > target/metadata-21.json
  python -c "import json;new=json.load(open('docs/specs/test-quality-remediation-census.json'));m=json.load(open('target/metadata-21.json'));pkg=[p for p in m['packages'] if p['name']=='slicer-sdk'][0];exp=sorted([{'target':t['name'],'required':t.get('required-features',[])} for t in pkg['targets'] if 'test' in t['kind']],key=lambda e:e['target']);assert sorted(new['slicer-sdk'],key=lambda e:e['target'])==exp and len(exp)==33,'sdk key mismatch';print('OK')"
  ```

- **AC-9** The §7 `sdk` ledger row records this packet, and there is exactly one such row. `grep -Eq '^\| sdk \| done .*sdk-builders-and-test-support' docs/specs/test-quality-remediation-plan.md` and `grep -c '^| sdk |' docs/specs/test-quality-remediation-plan.md` = `1`.
- **AC-N1** None of the 41 retired or merged names in the survivor map is listed any more. First run `cargo test -p slicer-sdk --features test --test finalization_builder_tdd --test test_support_tool_change_tdd --test test_support_config_view_builder_tdd --test test_support_slice_region_view_builder_setters_tdd --test test_support_slice_region_view_builder_tdd --test test_support_perimeter_region_view_builder_tdd --test test_support_fixture_bases_tdd --test test_support_output_capture_tdd --test test_support_print_entity_tdd --test test_support_mock_host_isolation_tdd -- --list 2>&1 | tee target/test-output.log`. Then this check prints nothing:

  ```bash
  for n in modify_entity_by_id_applies tool_change_threads_after_entity_index_and_tool_index tool_change_threads_from_tool_explicitly tool_change_round_trip_varies_anchor tool_change_round_trips_nonzero_from_tool bool_true_value bool_false_value int_value float_value string_value list_of_floats list_empty list_of_mixed_types overwrite_same_key overwrite_bool_with_string top_shell_index_round_trip top_solid_fill_round_trip bottom_shell_index_round_trip bottom_solid_fill_round_trip is_bridge_round_trip bridge_areas_round_trip internal_bridge_areas_round_trip bridge_orientation_deg_round_trip full_setter_chain_threads_all_seven_fields is_bridge_setter_is_idempotent bridge_orientation_deg_last_write_wins builder_sets_object_id builder_sets_region_id builder_sets_z builder_sets_effective_layer_height builder_sets_has_nonplanar print_entity_base_composes_with_struct_update wall_loop_base_composes_with_struct_update ordered_entity_view_base_composes_with_struct_update infill_capture_debug_impl perimeter_capture_debug_impl support_capture_debug_impl loop_type_namespace_distinct_from_extrusion_role _a_first_install_leaves_mesh_source_dirty; do grep -q "^$n: test" target/test-output.log && echo "STILL LISTED: $n"; done
  ```

  `builder_sets_object_id` and `builder_sets_region_id` each stand for two retired tests (slice and perimeter files), so the list has 39 entries for 41 retirements. As a control, `grep -c '^modify_entity_set_speed_factor_applies: test' target/test-output.log` = `1`, which shows the grep reads a populated roster.

## Verification

- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality --report crates/slicer-sdk/tests/finalization_builder_tdd.rs crates/slicer-sdk/tests/test_support_tool_change_tdd.rs crates/slicer-sdk/tests/test_support_layer_collection_fixture_builder_tdd.rs crates/slicer-sdk/tests/test_support_config_view_builder_tdd.rs crates/slicer-sdk/tests/test_support_slice_region_view_builder_setters_tdd.rs crates/slicer-sdk/tests/test_support_slice_region_view_builder_tdd.rs crates/slicer-sdk/tests/test_support_perimeter_region_view_builder_tdd.rs crates/slicer-sdk/tests/test_support_fixture_bases_tdd.rs crates/slicer-sdk/tests/test_support_output_capture_tdd.rs crates/slicer-sdk/tests/test_support_print_entity_tdd.rs crates/slicer-sdk/tests/test_support_mock_host_isolation_tdd.rs crates/slicer-sdk/tests/paint_region_transport_widening_tdd.rs crates/slicer-sdk/tests/host_wrappers_tdd.rs`, expecting `0 finding(s)`. The baseline on 2026-11-27 was `0 finding(s)`.
- `set -o pipefail; mkdir -p target; cargo test -p slicer-sdk --features test --test finalization_builder_tdd --test test_support_tool_change_tdd --test test_support_layer_collection_fixture_builder_tdd --test test_support_config_view_builder_tdd --test test_support_slice_region_view_builder_setters_tdd --test test_support_slice_region_view_builder_tdd --test test_support_perimeter_region_view_builder_tdd --test test_support_fixture_bases_tdd --test test_support_output_capture_tdd --test test_support_print_entity_tdd --test test_support_mock_host_isolation_tdd --test paint_region_transport_widening_tdd --test host_wrappers_tdd 2>&1 | tee target/test-output.log`, expecting thirteen `test result: ok.` lines whose passed counts match the "after" column above.

## Docs impact

none. The edits are test-only and change no IR, WIT, scheduler, claim, manifest, host-service or SDK contract. docs/22 §2.5 cites `closure_api_is_fully_removed` by name, and that test is kept. `docs/testing/proptest-foundation-evidence.md` names `_a_first_install_leaves_mesh_source_dirty` as part of a past measured run. It is a historical record and is not rewritten. The plan ledger row is AC-9.

## Open questions

- [FWD] `SliceRegionViewBuilder` setters `internal_bridge_angles_deg`, `sparse_infill_area`, `raft_fill`, `surface_group`, `overhang_areas`, `overhang_quartile_polygons`, `overhang_band_width_mm` and `previous_layer_boundary` have no readback test in either view-builder file. Likewise, `PerimeterRegionViewBuilder::raft_fill` and `add_seam_candidate` have none. No §5.8 item names them. Adding exact readbacks is left to a later audit or the final wave.
- [FWD] No test pins the SDK native `simplify_polygon` against the wasm-host `simplify_polygon_collinear` for equal output. A cross-crate equivalence pin would need a shared test home, which is out of scope here. Row #23 reviews the wasm-host side.
- [FWD] `transport_round_trip_tests::sdk_paint_region_entry_carries_expolygon_view` checks only the literal it built (§2.7). No §5.8 item names it, so only its stale doc comment changes.
