# Implementation Plan: sdk-builders-and-test-support

Start only after row #20 (`test-quality-remediation_20_sdk-module-contracts`) has landed. It owns the `| sdk |` ledger row's first state and the 33-entry `slicer-sdk` census key.

The edits are test-only. Do not touch `crates/*/src`, any row-#20 file (`layer_module_tdd.rs`, `prepass_module_tdd.rs`, `postpass_module_tdd.rs`, `finalization_module_tdd.rs`, `smoke.rs`), or the census JSON.

Each step leaves the tree compiling. Run every cargo test command as `set -o pipefail; mkdir -p target; <cmd> 2>&1 | tee target/test-output.log` and read results from the log.

`packet.spec.md` §Design notes holds the survivor map, the merge rules and the exact names. It is the contract for every step.

## Step 1: Finalization builder twin and closure guard

- Objective: retire the twin speed-factor test and waive the closure migration guard.
- Surface:
  - `crates/slicer-sdk/tests/finalization_builder_tdd.rs`:
    - Delete `modify_entity_by_id_applies` and its `AC-2` banner comment. Leave `modify_entity_set_speed_factor_applies` unchanged, including its `speed_profiles.is_empty()` assertion.
    - Leave `modify_entity_set_point_speed_factors_upsert_replaces_row` unchanged.
    - Replace the stale module doc lines. These are the "Compile-fail with … is the EXPECTED state for Step 1A" sentence and `exit_condition_met = true`. The replacement says the enum-typed `EntityMutation`/`SortKey`/`SyntheticLayerData` API is the current API.
    - In the doc comment of `closure_api_is_fully_removed`, replace "This test FAILS NOW (Step 1A red-bar)…" with a present-tense description.
    - Directly above `#[test]`, add `// test-quality: migration guard — pins absence of the closure-typed FinalizationOutputBuilder bounds (F: FnOnce(&mut PrintEntity), F: Fn(&PrintEntity)) in crates/slicer-sdk/src/traits.rs until a compile-fail harness exists (docs/22 §2.5 use (a))`.
- Verify: `cargo test -p slicer-sdk --features test --test finalization_builder_tdd` (expect `18 passed`).
- Done when: 18 tests pass and `grep -c 'speed_profiles.is_empty()' crates/slicer-sdk/tests/finalization_builder_tdd.rs` ≥ `2`. The two hits are the speed-factor survivor and the length-mismatch test.

## Step 2: Tool-change consolidation

- Objective: make every `tool_change` argument falsifiable by whole-struct equality.
- Surface:
  - `crates/slicer-sdk/tests/test_support_tool_change_tdd.rs`:
    - Delete the four tests.
    - Add `tool_change_threads_every_argument_into_its_field`. It loops over the literal array `[(5, 0, 3), (0, 0, 1), (42, 0, 7), (11, 3, 7)]` and asserts `tool_change(a, f, t) == ToolChange { after_entity_index: a, from_tool: f, to_tool: t }`, with the input tuple in the failure message.
    - Import `slicer_ir::ToolChange`. `ToolChange` has three fields, so the literal is not a watched type.
  - `crates/slicer-sdk/tests/test_support_layer_collection_fixture_builder_tdd.rs` `add_tool_change_preserves_insertion_order`: replace the `len()`/`after_entity_index` assertions with `assert_eq!(ir.tool_changes, vec![tool_change(0, 0, 1), tool_change(3, 0, 2)])`.
- Verify: `cargo test -p slicer-sdk --features test --test test_support_tool_change_tdd --test test_support_layer_collection_fixture_builder_tdd` (expect `1 passed` and `5 passed`).
- Done when: both pass.

## Step 3: Config-view builder table

- Objective: put every `ConfigViewBuilder` setter, including `float_or_percent`, in one table, and merge the two overwrite tests.
- Surface:
  - `crates/slicer-sdk/tests/test_support_config_view_builder_tdd.rs`:
    - Delete `bool_true_value`, `bool_false_value`, `int_value`, `float_value`, `string_value`, `list_of_floats`, `list_empty` and `list_of_mixed_types`.
    - Add `each_setter_stores_its_config_value_variant`. It holds a literal array of `(&str, fn(ConfigViewBuilder) -> ConfigViewBuilder, ConfigValue)` rows; non-capturing closures coerce to `fn`. The rows are listed in `packet.spec.md` §Merge rules: the eight original inputs plus `float_or_percent("first_layer_line_width", 50.0, true)` and `float_or_percent("outer_wall_line_width", 0.42, false)`. For each row it builds from `ConfigViewBuilder::new()` and asserts `config.len() == 1` and `config.get(key) == Some(&expected)`, naming the key in the failure message.
    - Delete `overwrite_same_key` and `overwrite_bool_with_string`. Add `last_write_wins_across_variants` with both original sequences. Each sequence asserts the final value and `len() == 1`.
    - Update the file header to name the `float_or_percent` setter. "All five" becomes "every `ConfigViewBuilder` setter".
    - Leave `empty_builder_produces_empty_config` and `chaining_all_variants` unchanged.
- Verify: `cargo test -p slicer-sdk --features test --test test_support_config_view_builder_tdd` (expect `4 passed`).
- Done when: 4 tests pass.

## Step 4: Slice region view builder settables

- Objective: replace the length-only setter tests with exact readbacks, close the `internal_bridge_areas` hole, and widen last-write-wins to a `Vec` setter.
- Surface:
  - `crates/slicer-sdk/tests/test_support_slice_region_view_builder_setters_tdd.rs`:
    - Delete the eight `*_round_trip` tests and `full_setter_chain_threads_all_seven_fields`. Add `setter_chain_threads_all_eight_settable_fields`, with values per §Merge rules. Assert `top_solid_fill()`, `bottom_solid_fill()`, `bridge_areas()` and `internal_bridge_areas()` with `assert_eq!` against the `.as_slice()` of the vectors set; the four vectors differ pairwise. Assert the two shell indices by equality, `is_bridge()`, and `bridge_orientation_deg()` within `f32::EPSILON` of `45.0`.
    - In `unset_setters_leave_other_fields_at_default`:
      - Add `assert!(view.internal_bridge_areas().is_empty());` to the existing `is_bridge(true)` probe.
      - Add a second probe built with only `.internal_bridge_areas(vec![rect_polygon(20.0, 0.0, 6.0, 2.0)])`. It asserts that value by equality, then `bridge_areas().is_empty()`, `!is_bridge()`, and the remaining five defaults.
    - Delete `is_bridge_setter_is_idempotent` and `bridge_orientation_deg_last_write_wins`. Add `repeated_setter_calls_last_write_wins` with the four sequences in §Merge rules. The `bridge_areas` sequence asserts `bridge_areas() == second.as_slice()`.
    - Update the header from "7 new … setter methods" to "8".
    - Leave `default_builder_matches_baseline` unchanged.
  - `crates/slicer-sdk/tests/test_support_slice_region_view_builder_tdd.rs`:
    - Delete `builder_sets_object_id`, `builder_sets_region_id`, `builder_sets_z`, `builder_sets_effective_layer_height` and `builder_sets_has_nonplanar`. Add `builder_threads_every_scalar_setter`, with the values in §Merge rules.
    - Strengthen with exact `assert_eq!` against the pushed `square_polygon(...)` values:
      - `builder_add_polygon_adds_to_polygons`: `polygons() == [sq_a, sq_b]`;
      - `builder_add_infill_area_adds_independently`: `polygons() == [outer]`, `infill_areas() == [inner]`;
      - `infill_areas_default_to_polygons_when_none_added`: `infill_areas() == polygons()`, plus the length.
- Verify: `cargo test -p slicer-sdk --features test --test test_support_slice_region_view_builder_setters_tdd --test test_support_slice_region_view_builder_tdd` (expect `4 passed` and `8 passed`).
- Done when: both pass.

## Step 5: Perimeter builder IDs

- Objective: merge the two single-ID tests.
- Surface:
  - `crates/slicer-sdk/tests/test_support_perimeter_region_view_builder_tdd.rs`: delete `builder_sets_object_id` and `builder_sets_region_id`. Add `builder_sets_object_id_and_region_id`, which asserts `object_id() == "test-obj"` and `*region_id() == 42` on one builder chain. Change nothing else.
- Verify: `cargo test -p slicer-sdk --features test --test test_support_perimeter_region_view_builder_tdd` (expect `18 passed`).
- Done when: 18 tests pass.

## Step 6: RETIRE and §2 removals

- Objective: delete the tests that cannot fail, and waive the Default witness.
- Surface:
  - `crates/slicer-sdk/tests/test_support_fixture_bases_tdd.rs`:
    - Delete `print_entity_base_composes_with_struct_update`, `wall_loop_base_composes_with_struct_update` and `ordered_entity_view_base_composes_with_struct_update`.
    - Drop imports that become unused: `PrintEntity`, `WallLoop`, `OrderedEntityView`.
    - Reword the header: remove the FRU claim and name the base-value tests.
  - `crates/slicer-sdk/tests/test_support_output_capture_tdd.rs`:
    - Delete `infill_capture_debug_impl`, `perimeter_capture_debug_impl` and `support_capture_debug_impl`.
    - Above `all_captures_implement_default`, add `// test-quality: compile witness — sole compile check that InfillOutputCapture, PerimeterOutputCapture and SupportOutputCapture implement Default (crates/slicer-sdk/src/test_support/capture.rs)`.
  - `crates/slicer-sdk/tests/test_support_print_entity_tdd.rs`:
    - Delete `loop_type_namespace_distinct_from_extrusion_role` and its comment.
    - Remove `LoopType` from the `slicer_ir` import.
    - Keep `use slicer_sdk::test_prelude::*;`, which is the `print_entity` export witness.
  - `crates/slicer-sdk/tests/test_support_mock_host_isolation_tdd.rs`:
    - Delete `_a_first_install_leaves_mesh_source_dirty`.
    - Rewrite the module doc so it describes only the self-contained install → assert `Some(7.0)` → reset → assert `None` contract of `_b_second_test_sees_cleared_state_after_reset`. Drop the "dirty test" pairing text.
    - Keep the `_b_` name.
- Verify: `cargo test -p slicer-sdk --features test --test test_support_fixture_bases_tdd --test test_support_output_capture_tdd --test test_support_print_entity_tdd --test test_support_mock_host_isolation_tdd` (expect `3`, `16`, `3`, `1 passed`), then `cargo clippy -p slicer-sdk --features test --all-targets -- -D warnings`, which catches unused imports.
- Done when: all four counts hold and clippy is clean.

## Step 7: Migration guard and stale comments in the paint transport file; CROSS markers

- Objective: correct the false `transport_widened` gating prose, waive the `contour_points` guard, and record the CROSS verdict.
- Surface:
  - `crates/slicer-sdk/tests/paint_region_transport_widening_tdd.rs`:
    - Rewrite the module doc and the comment block above `mod transport_round_trip_tests`. They should say both modules compile and run unconditionally, and that `ExPolygonView`/`PaintValueInput`/the widened `push_paint_region` exist in `slicer_sdk::prepass_builders`. Remove every `transport_widened` mention, including the `--features slicer-sdk/transport_widened` command line.
    - Remove the "RED state" sentences from the doc comments of `contour_points_api_is_fully_removed`, `sdk_paint_region_entry_carries_expolygon_view` and `sdk_push_paint_region_preserves_holes_and_typed_value`.
    - Above `contour_points_api_is_fully_removed`'s `#[test]`, add `// test-quality: migration guard — pins absence of the removed contour_points field/parameter in crates/slicer-sdk/src/prepass_builders.rs until a compile-fail harness exists (docs/22 §2.5 use (a))`.
    - Change no test body.
  - `crates/slicer-sdk/tests/host_wrappers_tdd.rs`: below each existing `KEEP-review (core-cross)` line on `simplify_polygon_drops_collinear_vertices` and `simplify_polygon_short_input_returned_as_is`, add `// KEEP-review (sdk-builders-and-test-support): native SDK simplify_polygon is a separate copy of the wasm-host simplify_polygon_collinear contract (crates/slicer-wasm-host/src/host.rs); keep both families — a native-path regression (collinear vertex retained / len<3 input altered) slips past the wasm-host tests`. Change no test body.
- Verify: `cargo test -p slicer-sdk --features test --test paint_region_transport_widening_tdd --test host_wrappers_tdd` (expect `3 passed` and `12 passed`), then the AC-7 greps.
- Done when: AC-7 holds.

## Step 8: Ledger and gates

- Objective: record the accounted deltas and pass the crate-wave exit gate.
- Surface:
  - `docs/specs/test-quality-remediation-plan.md` §7: edit the single `| sdk |` row in place. Row #20 leaves it as `partial (row #20 sdk-module-contracts)`.
    - State: `done (rows #20 sdk-module-contracts, #21 sdk-builders-and-test-support)`.
    - Retired/changed symbols: append the #21 retired/merged families and survivor names from the packet survivor map.
    - Surviving coverage: append a summary: exact builder/fixture readbacks, the closed `internal_bridge_areas` hole, the config-view and tool-change tables, the waived migration guards, the Default witness, and the CROSS simplify verdict.
    - Validation: append the thirteen-target `cargo test -p slicer-sdk --features test …` command from Verification.
    - Remaining gap: this packet's three `[FWD]` items plus row #20's three `[FWD]` items (`test_02_facet_class_enum_has_all_variants`; the uncalled `PrepassModule` stage methods; the `is_ok()`-only default-method tests), carried forward from the row as #20 leaves it.

    Store no frozen counts in the row. Do not touch the census JSON.
- Verify: AC-8, AC-9 and AC-N1, then the full Verification list in `packet.spec.md`:
  - `cargo check --workspace --all-targets`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo xtask check-literals`
  - `cargo xtask check-test-quality --report` over the thirteen paths, expecting `0 finding(s)`
  - the thirteen-target test run
- Done when: every AC and every Verification command passes.

## FWD closure wave (post-closure, user-requested)

The original Out lines for the row-#20 module files and for `crates/*/src` are superseded here. Each step leaves the tree compiling and runs its cargo commands as `set -o pipefail; mkdir -p target; <cmd> 2>&1 | tee target/test-output.log`, reading results from the log.

## Step 9: Builder readbacks and production-driven paint entry

- Objective: close AC-10 and AC-12.
- Surface:
  - `crates/slicer-sdk/tests/test_support_slice_region_view_builder_setters_tdd.rs`: add `remaining_setters_round_trip_exact_values`. Build one view with `internal_bridge_angles_deg(vec![0.0, 90.0, 45.0])`, `sparse_infill_area([rect_polygon(1.0, 0.0, 2.0, 2.0)])`, `raft_fill([rect_polygon(2.0, 0.0, 3.0, 3.0)])`, `surface_group(SurfaceGroup { id: 9, facet_indices: vec![1, 2], z_min: 0.2, z_max: 0.4, area_mm2: 5.5, printable: true, shell_count: 2 })`, `overhang_areas([rect_polygon(3.0, 0.0, 4.0, 4.0)])`, `overhang_quartile_polygons(vec![QuartileBand { quartile: 1, polygons: vec![rect_polygon(4.0, 0.0, 1.0, 1.0)] }, QuartileBand { quartile: 4, polygons: vec![] }])`, `overhang_band_width_mm(2.5)`, `previous_layer_boundary([rect_polygon(5.0, 0.0, 2.0, 2.0)])`. Assert each with exact equality (`&[f32]`/slice as listed in AC-10, `surface_group() == Some(&group)`, band width within `f32::EPSILON`). Add a default probe on `SliceRegionViewBuilder::new().build()` asserting the same eight are empty/`None`/`0.0`. Import `SurfaceGroup` and `slicer_ir::slice_ir::QuartileBand`.
  - `crates/slicer-sdk/tests/test_support_perimeter_region_view_builder_tdd.rs`: add `remaining_setters_round_trip_exact_values` building `.raft_fill(vec![square_polygon(1.0, 1.0, 4.0)])` and `.add_seam_candidate(seam_candidate(Point3WithWidth { x: 1.0, y: 2.0, z: 0.3, width: 0.45, ..Default::default() }, 0.75, SeamReason::Sharp))`; assert `raft_fill() == raft.as_slice()` and `seam_candidates() == [candidate]`.
  - `crates/slicer-sdk/tests/paint_region_transport_widening_tdd.rs`: rewrite `sdk_paint_region_entry_carries_expolygon_view` to build the entry through `PaintSegmentationOutput::push_paint_region(3, "material", "o1", 7, PaintValueInput::ToolIndex(1), vec![poly.clone()])` and assert `regions()[0]`'s `layer_index`, `semantic`, `object_id`, `paint_order`, `value`, and `polygons == vec![poly]`. Delete the literal `PaintRegionEntry` construction.
- Verify: `cargo test -p slicer-sdk --features test --test test_support_slice_region_view_builder_setters_tdd --test test_support_perimeter_region_view_builder_tdd --test paint_region_transport_widening_tdd` (expect `5`, `19`, `3` passed) and `grep -c 'PaintRegionEntry {' crates/slicer-sdk/tests/paint_region_transport_widening_tdd.rs` = `0`.
- Done when: all three counts hold and the grep is 0.

## Step 10: FacetClass pin, prepass stage witnesses, default-method emptiness

- Objective: close AC-13, AC-14 and AC-15.
- Surface:
  - `crates/slicer-sdk/tests/prepass_module_tdd.rs`:
    - Rewrite `test_02_facet_class_enum_has_all_variants` to parse `../slicer-schema/wit/deps/prepass-mesh-analysis/prepass-mesh-analysis.wit` relative to `env!("CARGO_MANIFEST_DIR")`, extract the `enum facet-class` body, and compare the sorted variant names with the sorted names produced by an exhaustive `match` over `FacetClass` (six arms, kebab-case WIT names). Assert six variants and pairwise distinct names. Remove every `assert_eq!(<variant>, FacetClass::<variant>)`.
    - Add `prepass_stage_overrides_write_outputs`: a module overriding all four stage methods. `run_paint_segmentation` pushes one region carrying the first object id; `run_seam_planning` pushes a `SeamPlanEntry` (FRU from `Default`); `run_support_geometry` pushes a `SupportPlanEntry` (FRU from `Default`); `run_support_geometry_with_analysis` pushes a distinct `SupportPlanEntry` and increments its own counter. Call all four with non-empty inputs (`PaintSegmentationObjectView { object_id, ..Default::default() }`, `MeshObjectView`, `LayerPlanView`, `RegionSegmentationView`, `SupportGeometryView`, `SupportAnalysisView`) and assert each output plus each counter.
    - Add `support_geometry_defaults_error_and_analysis_delegates`: a minimal module's `run_support_geometry` and `run_support_geometry_with_analysis` both return `Err` whose message contains `not implemented`; a module overriding only `run_support_geometry` gets its override called by the default `run_support_geometry_with_analysis` (counter = 1).
    - Strengthen `test_12_default_implementations_exist`: pass one `ObjectId` and one `LayerPlanningObject` (all six fields, with an `// exhaustive:` waiver); assert `mesh_output.facet_annotations()`/`surface_groups()` and `layer_output.layers()` are empty after the default calls.
  - `crates/slicer-sdk/tests/layer_module_tdd.rs` `test_35_layer_module_defaults_do_not_panic`: pass one non-empty `SliceRegionView` and one `PerimeterRegionView` (built with the `test_support::fixtures` builders); keep `PaintRegionLayerView::new(0)`. After each default call assert the output builder is empty: infill sparse/solid/ironing/raft-fill, perimeter wall-loops/infill-areas/seam-candidates, slice-postprocess update accessors, support support/interface/raft paths, `LayerCollectionBuilder::get_ordered_entities()`/`proposal()`, and `GcodeOutputBuilder::commands()`.
  - `crates/slicer-sdk/tests/postpass_module_tdd.rs` `test_14_default_implementations_exist`: after the default gcode call with the existing one-command input, assert `gcode_output.commands().is_empty()`; keep the text passthrough assertion.
  - `crates/slicer-sdk/tests/finalization_module_tdd.rs` `test_06_default_run_finalization_does_not_panic`: pass one `LayerCollectionView::new(LayerCollectionIR { global_layer_index: 0, z: 0.2, ..Default::default() })`; after the default call assert `entity_pushes()`, `synthetic_layers()` and `annotations()` are empty, then `output.apply_to(&mut vec![original_ir])` is `Ok` and leaves the vector unchanged.
- Verify: `cargo test -p slicer-sdk --features test --test prepass_module_tdd --test layer_module_tdd --test postpass_module_tdd --test finalization_module_tdd` (expect `12`, `55`, `7`, `7` passed), then `cargo clippy -p slicer-sdk --features test --all-targets -- -D warnings`.
- Done when: all four counts hold and clippy is clean.

## Step 11: Cross-crate simplify pin

- Objective: close AC-11.
- Surface: `crates/slicer-wasm-host/src/host.rs`, inside the existing `#[cfg(test)] mod tests` at the end of the file. Add `sdk_native_simplify_polygon_matches_wasm_host_collinear_drop`. For five inputs (square with one collinear midpoint, square with two adjacent collinear points, collinear reversal spike, two-point input, already-minimal triangle), assert `slicer_sdk::host::simplify_polygon(&Polygon { points }, 0.0).points == simplify_polygon_collinear(Polygon { points }).points`; for the collinear-midpoint case also assert the literal four surviving `Point2` values. No visibility or behaviour change.
- Verify: `cargo test -p slicer-wasm-host --lib sdk_native_simplify_polygon_matches_wasm_host_collinear_drop` (expect `1 passed`).
- Done when: the test passes.

## Step 12: Ledger and gates

- Objective: close AC-16 and AC-N2 and re-run the closure gates.
- Surface: `docs/specs/test-quality-remediation-plan.md` §7 `| sdk |` row: append the closure wave to Retired/changed symbols and Surviving/new coverage, append the new validation commands, and replace the Remaining gap cell so it no longer lists the six closed items. Store no frozen counts.
- Verify: AC-16 greps, AC-N2 listing counts, then the full Verification list from `packet.spec.md` (original plus closure wave).
- Done when: every AC and every Verification command passes.
