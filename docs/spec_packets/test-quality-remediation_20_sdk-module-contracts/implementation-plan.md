# Implementation Plan: sdk-module-contracts

The edits are test-only. Do not touch `crates/*/src`, any row-#21 file, or any other test in `crates/slicer-sdk/tests/smoke.rs`.

Each step leaves the tree compiling. Run every cargo test command as `set -o pipefail; mkdir -p target; <cmd> 2>&1 | tee target/test-output.log` and read results from the log.

The survivor map, the merge rules and the exact names are in `packet.spec.md` §Design notes. That section is the contract for every step below.

## Step 1: Layer view accessors merge

- Objective: replace the eleven single-field view tests with two exact-readback tests.
- Surface:
  - `crates/slicer-sdk/tests/layer_module_tdd.rs`:
    - Delete `test_12_slice_region_view_object_id` through `test_18_slice_region_view_has_nonplanar`.
    - Add `slice_region_view_accessors_return_each_set_field`. It builds one `SliceRegionView::default()` and sets:
      - `object_id` `"obj-1"`;
      - `region_id` `42`;
      - `polygons` = `vec![support_test_square(0.0, 0.0, 1.0)]`;
      - `infill_areas` = `vec![support_test_square(2.0, 0.0, 1.0), support_test_square(4.0, 0.0, 1.0)]`;
      - `effective_layer_height` `0.25`;
      - `z` `1.5`;
      - `has_nonplanar` `true`.

      It then asserts `object_id() == "obj-1"`, `*region_id() == 42`, `polygons()`/`infill_areas()` equal to the exact vectors set, and `z()`/`effective_layer_height()` within `1e-6`. Finally it asserts `has_nonplanar()`, calls `set_has_nonplanar(false)`, and asserts `!has_nonplanar()`.
    - Delete `test_19_perimeter_region_view_object_id` through `test_22_perimeter_region_view_infill_areas`.
    - Add `perimeter_region_view_accessors_return_each_set_field`. It sets:
      - `object_id` `"obj-2"`;
      - `region_id` `99`;
      - one `WallLoop` built exactly as `test_21` built it (the `extrusion_path3d_base` / `wall_loop_base` FRU form);
      - one `ExPolygon` infill area that differs from an empty default, e.g. `support_test_square(1.0, 1.0, 1.0)`.

      It asserts `object_id()`, `*region_id()`, and `wall_loops()`/`infill_areas()` equal to the exact vectors set.
- Verify: `cargo test -p slicer-sdk --features test --test layer_module_tdd -- --exact slice_region_view_accessors_return_each_set_field` and `-- --exact perimeter_region_view_accessors_return_each_set_field` (each `1 passed`).
- Done when: both pass and the file no longer defines `test_12`…`test_22`.

## Step 2: Layer signature witness merge and `test_32` retirement

- Objective: collapse the eight layer signature tests into one waived compile witness, and remove the vacuous coexistence test.
- Surface:
  - `crates/slicer-sdk/tests/layer_module_tdd.rs`:
    - Delete the structs `InfillTestModule`, `PerimeterTestModule`, `PerimetersPostProcessTestModule`, `InfillPostprocessTestModule`, `SlicePostprocessTestModule`, `SupportTestModule`, `SupportPostprocessTestModule` and `PathOptimizationTestModule`, together with their eight `*_signature_matches_wit` tests.
    - Add `struct AllStagesLayerModule;`. Its `impl LayerModule` overrides `run_infill`, `run_perimeters`, `run_wall_postprocess`, `run_infill_postprocess`, `run_slice_postprocess`, `run_support`, `run_support_postprocess`, `run_path_optimization` and `run_anchored_events`, which are all nine stage methods of `LayerModule` in `crates/slicer-sdk/src/traits.rs`. Each override keeps the exact parameter types now in the file, uses `_`-prefixed parameters and an `Ok(())` body.
    - Add `#[test] fn layer_module_stage_signatures_match_wit`. It calls each method once. For the eight methods the deleted tests covered, it uses the same argument constructors those tests used. `run_anchored_events` is new and gets `(0, &[], &mut LayerCollectionBuilder::new(), &config)`. The constructors are: `PaintRegionLayerView::new(0)`, `InfillOutputBuilder::new()`, `PerimeterOutputBuilder::new()`, `SlicePostprocessBuilder::new()`, `SupportOutputBuilder::new()`, `GcodeOutputBuilder::new()`, `LayerCollectionBuilder::new()`, and empty `SliceRegionView`/`PerimeterRegionView` slices.
    - Put this waiver directly above the test: `// test-quality: compile witness — SDK-local check that all nine LayerModule stage methods (WIT exports infill.run, perimeters.run, perimeters-postprocess.run, infill-postprocess.run, slice-postprocess.run, support.run, support-postprocess.run, path-optimization.run, anchored-events.run) are implementable and callable with SDK-constructible arguments; no production code sits between call and impl, so argument observation would be scaffolding`.
    - Delete `ModuleA`, `ModuleB` and `test_32_multiple_implementations_coexist`.
    - Add `// test-quality: compile witness — sole compile check that slicer_sdk::prelude re-exports the LayerModule view/builder types` directly above `test_30_prelude_exports_all_types`. Leave its body unchanged.
- Verify: `cargo test -p slicer-sdk --features test --test layer_module_tdd -- --list` (expect `55 tests,`), then `cargo test -p slicer-sdk --features test --test layer_module_tdd` (expect `55 passed`).
- Done when: both counts hold and `test_35_layer_module_defaults_do_not_panic` still passes unchanged.

## Step 3: Prepass record pairs routed through the builders

- Objective: replace the self-literal record pairs and the `len()`-only push tests with exact builder readbacks, and merge the two signature tests.
- Surface:
  - `crates/slicer-sdk/tests/prepass_module_tdd.rs`:
    - Delete `test_03`, `test_03b` and `test_05`. Add `mesh_analysis_output_preserves_pushed_facet_annotations`. It pushes three annotations through `MeshAnalysisOutput::push_facet_annotation`:
      - `("obj-1", {42, 45.0, Overhang})`;
      - `("obj-2", {100, 30.0, Bridge})`;
      - `("obj-1", {0, 45.0, Normal})`.

      It checks that each push returns `Ok(())`, and that `facet_annotations()` equals the ordered `Vec<(ObjectId, FacetAnnotation)>` of those three.
    - Delete `test_04`, `test_04b` and `test_06`. Add `mesh_analysis_output_preserves_pushed_surface_groups`. It pushes three groups through `push_surface_group`:
      - `("obj-1", {[1,2,3,4], 0.0, 10.5, 2})`;
      - `("obj-2", {[5,6,7], 1.0, 5.0, 3})`;
      - `("obj-1", {[0,1,2], 0.0, 5.0, 2})`.

      It checks the exact ordered `Vec<(ObjectId, SurfaceGroupProposal)>` readback of `surface_groups()`.
    - Delete `test_07`, `test_07b`, `test_08`, `test_08b` and `test_09`. Add `layer_plan_output_preserves_pushed_layer_proposals`. It pushes four `LayerProposal`s through `LayerPlanOutput::push_layer`:
      1. z `0.2` with `active_regions` = the `test_08` single region;
      2. z `0.4` with the two `test_08b` regions;
      3. z `0.2` with no regions (from `test_09`);
      4. z `0.6` with `active_regions` = the `test_07` non-catch-up proposal and the `test_07b` catch-up proposal (`is_catchup: true`, `catchup_z_bottom: 1.5`).

      All four use `is_raft: false`. The test checks that `layers()` equals the pushed vector.
    - Keep one `// exhaustive: …` waiver per `RegionLayerProposal` literal, so `cargo xtask check-literals` stays clean.
    - Replace `MeshAnalysisTestModule`/`LayerPlanningTestModule` and their tests with `struct AllStagesPrepassModule;`. It overrides `run_mesh_analysis` and `run_layer_planning`.
    - Add `prepass_module_stage_signatures_match_wit`. It calls both methods; the `LayerPlanningObject` literal keeps its `// exhaustive:` waiver. Give it this waiver: `// test-quality: compile witness — SDK-local check that PrepassModule::run_mesh_analysis and PrepassModule::run_layer_planning (WIT exports mesh-analysis.run, layer-planning.run) are implementable and callable with SDK-constructible arguments`. The waiver names only these two methods. The other PrepassModule stage methods are out of scope (see the packet's [FWD]).
    - Add compile-witness waivers above `test_14_prelude_exports_all_prepass_types` and `test_14b_prelude_types_are_constructible`, naming the prepass prelude re-exports. The second waiver also names their constructibility.
- Verify: `cargo test -p slicer-sdk --features test --test prepass_module_tdd` (expect `10 passed`).
- Done when: 10 tests pass.

## Step 4: Postpass payload conversion merge

- Objective: make every `GcodeOutputBuilder::push_*` conversion falsifiable by exact equality, and merge the two signature tests.
- Surface:
  - `crates/slicer-sdk/tests/postpass_module_tdd.rs`:
    - Delete `test_02`, `test_03`, `test_05`, `test_06`, `test_06b`, `test_07`, `test_08`, `test_09`, `test_10`, `test_11` and `test_11b`.
    - Add `gcode_output_builder_converts_every_push_payload`. It calls the following in order, checking `Ok(())` for each:
      1. `push_move(GcodeMoveCmd::new(Some(10.0), Some(20.0), Some(0.3), Some(1.5), Some(1200.0), ExtrusionRole::OuterWall))`
      2. `push_move(GcodeMoveCmd::new(Some(42.0), None, Some(0.2), Some(0.8), Some(1800.0), ExtrusionRole::InnerWall))`
      3. `push_move(GcodeMoveCmd::new(None, None, None, None, None, ExtrusionRole::InnerWall))`
      4. `push_retract(1.0, 30.0, RetractMode::Gcode)`
      5. `push_unretract(1.0, 30.0, RetractMode::Gcode)`
      6. `push_fan_speed(255)`
      7. `push_temperature(0, 210.0, true)`
      8. `push_tool_change(0, 0, 1)`
      9. `push_tool_change(5, 1, 2)`
      10. `push_comment("layer change".to_string())`
      11. `push_raw("G28 ; home all axes".to_string())`
      12. `push_z_hop(3, 0.4)`

      It then does `assert_eq!(builder.commands(), expected.as_slice())`. `expected` has 12 entries, one per push, written as `GcodeOutputCommand::Command(GcodeCommand::…)` literals that list every payload field, plus the final `GcodeOutputCommand::ZHop { after_entity_index: 3, hop_height: 0.4 }`.

    - Strengthen `test_04_gcode_move_cmd_has_required_fields`. Add `assert_eq!(GcodeMoveCmd::new(Some(10.0), Some(20.0), Some(0.3), Some(1.5), Some(1200.0), ExtrusionRole::OuterWall), cmd)` against the existing named-field literal `cmd`. Keep the all-`None` `cmd2` assertions.
    - Replace `GcodePostprocessTestModule`/`TextPostprocessTestModule` and their tests with `struct AllStagesPostpassModule;`. It overrides `run_gcode_postprocess` (body `Ok(())`) and `run_text_postprocess` (body `Ok(gcode_text.to_string())`).
    - Add `postpass_module_stage_signatures_match_wit`. It calls both methods with the deleted tests' inputs and carries a compile-witness waiver naming the WIT exports `gcode-postprocess.run` and `text-postprocess.run`.
    - Add compile-witness waivers above `test_15_prelude_exports_all_postpass_types` and `test_15b_prelude_types_are_constructible`.
- Verify: `cargo test -p slicer-sdk --features test --test postpass_module_tdd` (expect `7 passed`).
- Done when: 7 tests pass and `test_14_default_implementations_exist` is unchanged.

## Step 5: Finalization accessors strengthened

- Objective: make the `LayerCollectionView` and `FinalizationOutputBuilder` accessors fail on constant-empty or constant-zero implementations.
- Surface:
  - `crates/slicer-sdk/tests/finalization_module_tdd.rs`:
    - In `test_03_layer_collection_view_accessors`:
      - Keep the existing empty view and its four assertions.
      - Add a populated `LayerCollectionIR { global_layer_index: 7, z: 1.4, ordered_entities: vec![e1, e2], tool_changes: vec![tool_change(3, 0, 2)], z_hops: vec![ZHop { after_entity_index: 1, hop_height: 0.4 }], ..Default::default() }`. Here `e1`/`e2` are `PrintEntity { entity_id: 1, ..print_entity_base(ExtrusionRole::OuterWall) }` and `{ entity_id: 2, ..print_entity_base(ExtrusionRole::SparseInfill) }`, and `print_entity_base`/`tool_change` come from `slicer_sdk::test_support::fixtures`.
      - Assert `layer_index() == 7`, `z()` within `1e-6` of `1.4`, `entity_count() == 2`, and that `ordered_entities()`, `tool_changes()` and `z_hops()` equal the clones that went in.
    - In `test_04_finalization_output_builder_push_entity`, keep the original push. Add `push_entity_to_layer(3, path2, 1, RegionKey { global_layer_index: 3, object_id: "obj-2".into(), region_id: 5, variant_chain: Vec::new() })`, where `path2` uses role `ExtrusionRole::Skirt` or any role other than `WipeTower`. Assert `entity_pushes()` equals both `(layer, path, region_key)` tuples in order.
    - In `test_05_finalization_output_builder_insert_synthetic`, assert `builder.synthetic_layers() == [(5.0, vec![path])]`, using a clone of `path` taken before the push.
    - Add compile-witness waivers above `test_02_run_finalization_signature_matches_wit` (WIT export `layer-finalization.run`) and `test_07_prelude_exports_all_finalization_types`.
- Verify: `cargo test -p slicer-sdk --features test --test finalization_module_tdd` (expect `7 passed`).
- Done when: 7 tests pass.

## Step 6: Smoke prelude test tightened

- Objective: keep the coordinate-system pin and the real round trip, and remove the decorative assertion.
- Surface:
  - `crates/slicer-sdk/tests/smoke.rs` `prelude_reexports_are_available` only:
    - Delete `let role = ExtrusionRole::SparseInfill;` and `assert!(matches!(role, ExtrusionRole::SparseInfill));`.
    - Put `// test-quality: compile witness — host::now_us signature returns u64` directly above `let _: u64 = host::now_us();`.
    - Put `// KEEP-review (sdk-module-contracts): sole ungated pin of slicer_sdk::coords::SCALING_FACTOR (the derived as-i64 cast of slicer_ir::UNITS_PER_MM; property_ir/property_ir_contracts pin it only under property_testing) = 10_000 units/mm (1 unit = 100 nm, docs/08_coordinate_system.md); a broken cast or re-derivation would otherwise pass every default-feature run` directly above `assert_eq!(SCALING_FACTOR, 10_000);`.
    - Leave the `ExtrusionRole` import in place; `sample_path` still uses it.
- Verify: `cargo test -p slicer-sdk --features test --test smoke` (expect `8 passed`).
- Done when: AC-5 greps hold.

## Step 7: Census, ledger and gates

- Objective: record the accounted deltas and pass the crate-wave exit gate.
- Surface:
  - `docs/specs/test-quality-remediation-census.json`: replace only the `slicer-sdk` array. Build it from `cargo metadata --no-deps --format-version 1`: the `slicer-sdk` targets whose `kind` contains `test`, sorted by name, each written as `{"target": <name>, "required": <required-features or []>}` in the existing format. Expect 33 entries. Leave every other key byte-identical.
  - `docs/specs/test-quality-remediation-plan.md` §7: replace the `| sdk | open | — | — | — | — |` row with one row:
    - State: `partial (row #20 sdk-module-contracts)`.
    - Retired/changed symbols: name the merged/retired families and the survivor names from the packet survivor map.
    - Surviving coverage: summarise it, e.g. exact builder/view readbacks, waived per-world compile witnesses, preserved prelude witnesses, and the `SCALING_FACTOR` pin.
    - Validation: the five-target `cargo test -p slicer-sdk --features test …` command.
    - Remaining gap: `row #21 (builders, test-support RETIRE, mock-host §2, migration guards, CROSS)`.

    Store no frozen counts in the row.
- Verify: AC-7 and AC-8 commands, then the full Verification list in `packet.spec.md`:
  - `cargo check --workspace --all-targets`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo xtask check-literals`
  - `cargo xtask check-test-quality --report` over the five edited test files listed in `packet.spec.md` §Verification, expecting `0 finding(s)`
  - the five-target test run, expecting 55 / 10 / 7 / 7 / 8 passed
  - AC-N1
- Done when: every AC and every Verification command passes.
