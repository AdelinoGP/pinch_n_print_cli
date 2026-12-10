---
packet: test-quality-remediation_20_sdk-module-contracts
status: implemented
backlog_source: docs/specs/test-quality-remediation-plan.md
task_ids:
  - 'sdk/SDK (module-trait files)'
  - 'sdk/Prelude'
---

# test-quality-remediation_20_sdk-module-contracts

## Goal

Merge the per-field view and record tests into readback tests that cover every value the old tests used. Replace the length-only builder pushes with exact payload equality. Merge the `*_signature_matches_wit` tests into one waived compile witness per world. Keep the prelude witnesses and the coordinate-system pin with explicit markers. Record all of this in the census and the §7 `sdk` ledger row.

## Why

Plan §5.8 lists the slicer-sdk module-trait test files as a FIX item and the Prelude block as KEEP-review. Grounding against the tree found three kinds of false green in those files:

- **Single-field tests.** The tests in `crates/slicer-sdk/tests/layer_module_tdd.rs` from `test_12_slice_region_view_object_id` to `test_22_perimeter_region_view_infill_areas` each set every field and then check one, mostly with `len() == 1`.
- **Twin record tests.** The prepass record pairs (`test_03`/`test_03b`, `test_04`/`test_04b`, `test_07`/`test_07b`, `test_08`/`test_08b` in `crates/slicer-sdk/tests/prepass_module_tdd.rs`) check fields of struct literals the test built itself (docs/22 §2.7).
- **Length-only builder tests.** The postpass `push_*` tests (`test_05`…`test_11b` in `crates/slicer-sdk/tests/postpass_module_tdd.rs`) check `commands().len() == 1`, so a push that converts its arguments into the wrong `GcodeOutputCommand` variant or payload stays green.

The finalization accessor test `test_03_layer_collection_view_accessors` (`crates/slicer-sdk/tests/finalization_module_tdd.rs`) only uses empty collections. As a result, an `entity_count` or `tool_changes` that always returns zero or empty passes.

All four module-trait files share the same fix: read back the production builder or view with exact equality. That makes this one slice. Row #21 owns the builder/test-support files and depends on this packet.

## Scope

- In: test code in `crates/slicer-sdk/tests/layer_module_tdd.rs`, `crates/slicer-sdk/tests/prepass_module_tdd.rs`, `crates/slicer-sdk/tests/postpass_module_tdd.rs`, `crates/slicer-sdk/tests/finalization_module_tdd.rs`, and the single test `prelude_reexports_are_available` in `crates/slicer-sdk/tests/smoke.rs`.
- In: the `slicer-sdk` key of `docs/specs/test-quality-remediation-census.json`.
- In: the `| sdk |` row of §7 in `docs/specs/test-quality-remediation-plan.md`.
- Out (row #21): `finalization_builder_tdd.rs`, all `test_support_*_tdd.rs` files, `host_wrappers_tdd.rs`, the mock-host `_a`/`_b` pair, the migration guards, CROSS, and every `smoke.rs` test other than `prelude_reexports_are_available`.
- Out: tests in the four files that no §5.8 item names. These stay unchanged:
  - all `preparation_*` tests;
  - `slice_region_view_needs_support_*` and `slice_region_view_derive_needs_support_*`;
  - `test_01`…`test_05` in `layer_module_tdd.rs`;
  - `test_23`…`test_29`;
  - `set_entity_order_second_call_returns_err`;
  - `test_35_layer_module_defaults_do_not_panic`;
  - `layer_collection_builder_get_ordered_entities_reads_local_cache`;
  - `native_prepared_sidecar_calls_preparation_without_changing_ordinary_entry`;
  - prepass `test_01`, `test_02`, `test_12`, `test_13`;
  - postpass `test_01`, `test_14`;
  - finalization `test_01`, `test_06`.
- Out: any production change under `crates/*/src`. A production defect found while implementing becomes an open question.

## Depends on

None. Row #21 (`sdk-builders-and-test-support`) depends on this packet and consumes nothing from it.

## Design notes

### Item dispositions (grounded on the working tree, 2026-11-27)

| Plan item | Disposition | Evidence |
|---|---|---|
| View-contract groupings 12–22 (`layer_module_tdd.rs`) | FIX (merge) | `test_12`…`test_18` each check one `SliceRegionView` accessor. `test_19`…`test_22` each check one `PerimeterRegionView` accessor. The accessors are plain field reads in `crates/slicer-sdk/src/views.rs` (`SliceRegionView::object_id`/`polygons`/…, `PerimeterRegionView::wall_loops`/…). |
| Prepass constructor-vs-catch-up pairs | FIX (merge through the builders) | `test_03`/`03b`, `04`/`04b`, `07`/`07b`, `08`/`08b` only check fields of their own literals. `test_05`/`06`/`09` check only `len()` on the `MeshAnalysisOutput`/`LayerPlanOutput` readback (`crates/slicer-sdk/src/prepass_builders.rs`). |
| Postpass payload conversion | FIX (merge) | Each `GcodeOutputBuilder::push_*` (`crates/slicer-sdk/src/postpass_builders.rs`) builds a distinct `GcodeOutputCommand`. The tests check only `len()`. `test_02` is a tautological `matches!` on its own literals. `test_03` destructures its own literal. |
| Finalization accessors | FIX (strengthen in place) | `test_03` uses an empty `LayerCollectionIR`. `test_04`/`test_05` check `len()` and, for `test_05`, the z value only. Readbacks: `FinalizationOutputBuilder::entity_pushes`/`synthetic_layers` (`crates/slicer-sdk/src/traits.rs`). |
| `*_signature_matches_wit` argument threading | FALSIFIED premise → FIX as waived compile witnesses (merge per world) | Each test calls the test's own impl directly. No production code runs between the caller and the impl: the only non-test callers of these trait methods are macro glue in `crates/slicer-macros` and the runtime, and neither is in this crate. Checking the arguments would only check values the test built and handed to its own code (§2.7). These tests do earn their keep as SDK-local compile checks that each stage method they call can be implemented and called with SDK-constructible argument types. |
| Prelude `test_07`/`test_30`/`test_15`/`test_15b`/`test_14`/`test_14b` | KEEP-review (preserve, add waivers) | Resolved by file: `test_07` = `finalization_module_tdd.rs::test_07_prelude_exports_all_finalization_types`; `test_30` = `layer_module_tdd.rs::test_30_prelude_exports_all_types`; `test_15`/`test_15b` = `postpass_module_tdd.rs`; `test_14`/`test_14b` = `prepass_module_tdd.rs`. `layer_module_tdd.rs::test_07_run_perimeters_signature_matches_wit` is a signature test, not a prelude witness. |
| `test_32_multiple_implementations_coexist` | RETIRE | The file already holds many coexisting `LayerModule` impls (`TestModule`, `CustomModule`, `MinimalModule`, and others), so the binary failing to compile is the same check. The test body (`let _a`/`let _b`) asserts nothing. |
| `smoke.rs::prelude_reexports_are_available` | KEEP-review (tighten) | Kept: the `Point2::from_mm`/`to_mm` round trip and the `SCALING_FACTOR` pin. Removed: the tautological `assert!(matches!(role, ExtrusionRole::SparseInfill))` and its binding (§2.8). The `ExtrusionRole` prelude import is still used by `sample_path` in the same file. `let _: u64 = host::now_us();` gets a compile-witness waiver. |
| Coordinate-system constant pin | KEEP-review (marker) | `assert_eq!(SCALING_FACTOR, 10_000)` in `smoke.rs` is the only ungated pin of `slicer_sdk::coords::SCALING_FACTOR` itself (`crates/slicer-sdk/src/coords.rs`, the `as i64` cast of `slicer_ir::UNITS_PER_MM`). The other pins of that constant are in the `property_testing`-gated `slicer-ir` targets `property_ir`/`property_ir_contracts`. The IR-side units are also pinned, ungated, by `test_point2_coordinate_system` (`crates/slicer-ir/tests/ir_tests.rs`), but that test does not cover the SDK's derived constant. The independent oracle is `docs/08_coordinate_system.md`: 1 unit = 100 nm. The value stays exactly `10_000`. |

### Merge rules (never drop a covered field or input variant)

- **Merged view tests.**
  - Every field the absorbed tests asserted is asserted again with exact equality, and with values chosen so that a swap between two fields fails:
    - `polygons` and `infill_areas` hold different polygon sets of different lengths;
    - `z` and `effective_layer_height` hold different values.
  - `has_nonplanar` is checked in both states (`true`, then `false`), as `test_18` did.
  - Float comparisons keep the original `1e-6` tolerance.
  - Original values kept: `"obj-1"`/`42`/`1.5`/`0.25` for `SliceRegionView`, and `"obj-2"`/`99` for `PerimeterRegionView`.
- **Merged prepass tests.**
  - Every literal from the absorbed tests is pushed through the real builder, and the readback is compared to the full ordered expected slice. Derived `PartialEq` covers every field.
  - The cases kept are:
    - `FacetClass::Overhang`/`Bridge`/`Normal` annotations;
    - three surface groups;
    - both `is_catchup` states, including `catchup_z_bottom: 1.5`;
    - the single-region, two-region and empty-region layers.
  - Each `RegionLayerProposal` literal keeps its `// exhaustive:` waiver (`docs/21_data_defaults_and_fixtures.md`).
- **Merged postpass test.**
  - The test pushes every original input once, in order, and compares `commands()` to an expected `Vec<GcodeOutputCommand>` built from `GcodeCommand` literals. Those literals list every payload field of the eight builder-reachable `GcodeCommand` variants (`ExtrusionMode` has no push) plus `ZHop`, which replaces `test_02` as the variant witness.
  - It keeps `test_03`'s `y: None`/`InnerWall` move and `test_04`'s all-`None` move. `RetractMode::Gcode` stays on both retract and unretract.
  - It adds one extra `push_tool_change(5, 1, 2)`. The original `(0, 0, 1)` cannot tell `after_entity_index` from `from`, so a swap of those two would pass without it.
- **`test_04_gcode_move_cmd_has_required_fields`.** Strengthened to check that `GcodeMoveCmd::new(Some(10.0), Some(20.0), Some(0.3), Some(1.5), Some(1200.0), OuterWall)` equals the named-field literal. This catches a mix-up in the positional order of `new`. The all-`None` case stays.
- **Finalization.**
  - `test_03` keeps its empty view and adds a populated view: two `print_entity_base` entities with distinct `entity_id`, one `tool_change(3, 0, 2)`, and one `ZHop`. It checks `entity_count() == 2` and exact equality of `ordered_entities()`, `tool_changes()` and `z_hops()`.
  - `test_04` keeps its original push and adds a second push with distinct values (layer `3`, tool `1`, a different `RegionKey`). It checks exact equality of `entity_pushes()`.
  - `test_05` checks `synthetic_layers() == [(5.0, vec![path])]`.
- **Signature witnesses.** Each world's merged witness is one module struct that overrides the stage methods listed below with their exact trait signatures, plus one test that calls each listed method once with SDK-constructed arguments. It carries a `// test-quality: compile witness — …` waiver that names only the methods it calls, with their real WIT `<interface>.run` exports from `crates/slicer-schema/wit/deps/` (layer, all nine `LayerModule` stage methods: `infill`, `perimeters`, `perimeters-postprocess`, `infill-postprocess`, `slice-postprocess`, `support`, `support-postprocess`, `path-optimization`, and `anchored-events` via the added `run_anchored_events` override; prepass, only the two methods the deleted tests covered: `mesh-analysis`, `layer-planning`; postpass: `gcode-postprocess`, `text-postprocess`; finalization: `layer-finalization`). The test body no longer makes runtime claims beyond the calls themselves.
- **Markers.** Every kept KEEP-review test carries a `// KEEP-review (sdk-module-contracts):` line that names its regression input, matching the core-cross marker style.

### Survivor map

| Retired / merged test | File | Surviving coverage |
|---|---|---|
| `test_12_slice_region_view_object_id`, `test_13_slice_region_view_region_id`, `test_14_slice_region_view_polygons`, `test_15_slice_region_view_infill_areas`, `test_16_slice_region_view_z`, `test_17_slice_region_view_effective_layer_height`, `test_18_slice_region_view_has_nonplanar` | layer | `slice_region_view_accessors_return_each_set_field` |
| `test_19_perimeter_region_view_object_id`, `test_20_perimeter_region_view_region_id`, `test_21_perimeter_region_view_wall_loops`, `test_22_perimeter_region_view_infill_areas` | layer | `perimeter_region_view_accessors_return_each_set_field` |
| `test_06_run_infill_signature_matches_wit`, `test_07_run_perimeters_signature_matches_wit`, `test_08_run_wall_postprocess_signature_matches_wit`, `test_09_run_infill_postprocess_signature_matches_wit`, `test_10_run_slice_postprocess_signature_matches_wit`, `test_11_run_support_signature_matches_wit`, `test_33_run_support_postprocess_signature_matches_wit`, `test_34_run_path_optimization_signature_matches_wit` | layer | `layer_module_stage_signatures_match_wit` (struct `AllStagesLayerModule`) |
| `test_32_multiple_implementations_coexist` (+ `ModuleA`, `ModuleB`) | layer | The file's other `LayerModule` impls compiling together in one binary |
| `test_03_facet_annotation_has_required_fields`, `test_03b_facet_annotation_constructor`, `test_05_mesh_analysis_output_push_facet_annotation` | prepass | `mesh_analysis_output_preserves_pushed_facet_annotations` |
| `test_04_surface_group_proposal_has_required_fields`, `test_04b_surface_group_proposal_constructor`, `test_06_mesh_analysis_output_push_surface_group` | prepass | `mesh_analysis_output_preserves_pushed_surface_groups` |
| `test_07_region_layer_proposal_has_required_fields`, `test_07b_region_layer_proposal_catchup`, `test_08_layer_proposal_has_required_fields`, `test_08b_layer_proposal_constructor`, `test_09_layer_plan_output_push_layer` | prepass | `layer_plan_output_preserves_pushed_layer_proposals` |
| `test_10_run_mesh_analysis_signature_matches_wit`, `test_11_run_layer_planning_signature_matches_wit` | prepass | `prepass_module_stage_signatures_match_wit` (struct `AllStagesPrepassModule`) |
| `test_02_gcode_command_enum_has_all_variants`, `test_03_gcode_command_preserves_payload_fields`, `test_05_gcode_output_builder_push_move`, `test_06_gcode_output_builder_push_retract`, `test_06b_gcode_output_builder_push_unretract`, `test_07_gcode_output_builder_push_fan_speed`, `test_08_gcode_output_builder_push_temperature`, `test_09_gcode_output_builder_push_tool_change`, `test_10_gcode_output_builder_push_comment`, `test_11_gcode_output_builder_push_raw`, `test_11b_gcode_output_builder_push_z_hop` | postpass | `gcode_output_builder_converts_every_push_payload` |
| `test_12_run_gcode_postprocess_signature_matches_wit`, `test_13_run_text_postprocess_signature_matches_wit` | postpass | `postpass_module_stage_signatures_match_wit` (struct `AllStagesPostpassModule`) |

Strengthened in place, names unchanged:

- postpass `test_04_gcode_move_cmd_has_required_fields`;
- finalization `test_03_layer_collection_view_accessors`, `test_04_finalization_output_builder_push_entity` and `test_05_finalization_output_builder_insert_synthetic`;
- finalization `test_02_run_finalization_signature_matches_wit` (waiver only: it is already the only stage method in its world).

The text-postprocess default (input returned unchanged) stays covered by postpass `test_14_default_implementations_exist`.

### Counts (`cargo test … -- --list`, measured 2026-11-27 for "before")

| File / target | `#[test]` before | `#[test]` after |
|---|---|---|
| `layer_module_tdd` | 72 | 55 |
| `prepass_module_tdd` | 19 | 10 |
| `postpass_module_tdd` | 18 | 7 |
| `finalization_module_tdd` | 7 | 7 |
| `smoke` | 8 | 8 |

Census `slicer-sdk` target count:

- 28 entries before. No test target is added or removed by this packet.
- Refreshing from `cargo metadata --no-deps --format-version 1` gives 33 entries. The 5 extra entries are the pre-existing `property_testing`/`property_testing_scad` targets `property_harness`, `property_domains`, `property_domain_contracts`, `property_scripted`, `property_scripted_contracts`. This is drift since Wave 0, not a delta caused by this packet.

### Invocation facts

- `layer_module_tdd` and `smoke` have `required-features = ["test"]` (`crates/slicer-sdk/Cargo.toml`).
- `prepass_module_tdd`, `postpass_module_tdd` and `finalization_module_tdd` are ungated.
- None of the five files has a `#![cfg(feature` gate.
- Every command uses `--features test` for consistency.
- No guest, component or dispatch test is touched, and no file under `crates/slicer-sdk/src` changes. `cargo xtask build-guests --check` is therefore not a gate here.

## Acceptance criteria

All test commands run with `set -o pipefail; mkdir -p target` and end with `2>&1 | tee target/test-output.log`. Results are read from the log.

- **AC-1** The `layer_module_tdd` roster lists exactly 55 tests. It includes:
  - `slice_region_view_accessors_return_each_set_field`
  - `perimeter_region_view_accessors_return_each_set_field`
  - `layer_module_stage_signatures_match_wit`
  - `test_30_prelude_exports_all_types`

  Each of the three new tests passes as `1 passed` under `--exact`.

  `cargo test -p slicer-sdk --features test --test layer_module_tdd -- --list 2>&1 | tee target/test-output.log` (expect `55 tests,`), then `cargo test -p slicer-sdk --features test --test layer_module_tdd -- --exact slice_region_view_accessors_return_each_set_field 2>&1 | tee target/test-output.log` (and the same for the other two new names).
- **AC-2** The `prepass_module_tdd` roster lists exactly 10 tests. It includes:
  - `mesh_analysis_output_preserves_pushed_facet_annotations`
  - `mesh_analysis_output_preserves_pushed_surface_groups`
  - `layer_plan_output_preserves_pushed_layer_proposals`
  - `prepass_module_stage_signatures_match_wit`
  - `test_14_prelude_exports_all_prepass_types`
  - `test_14b_prelude_types_are_constructible`

  `layer_plan_output_preserves_pushed_layer_proposals` checks a `layers()` readback that contains a `RegionLayerProposal` with `is_catchup: true, catchup_z_bottom: 1.5`.

  `cargo test -p slicer-sdk --features test --test prepass_module_tdd 2>&1 | tee target/test-output.log` (expect `test result: ok. 10 passed`).
- **AC-3** The `postpass_module_tdd` roster lists exactly 7 tests. `gcode_output_builder_converts_every_push_payload` compares `commands()` with `assert_eq!` against an expected vector of 12 entries:
  - 3 `Move` commands;
  - `Retract` and `Unretract`, both `RetractMode::Gcode`;
  - `FanSpeed { value: 255 }`;
  - `Temperature { tool: 0, celsius: 210.0, wait: true }`;
  - `ToolChange` `(0, 0, 1)` and `(5, 1, 2)`;
  - `Comment`;
  - `Raw { text: "G28 ; home all axes" }`;
  - `ZHop { after_entity_index: 3, hop_height: 0.4 }`.

  `test_15_prelude_exports_all_postpass_types` and `test_15b_prelude_types_are_constructible` are still listed.

  `cargo test -p slicer-sdk --features test --test postpass_module_tdd 2>&1 | tee target/test-output.log` (expect `test result: ok. 7 passed`).
- **AC-4** `finalization_module_tdd` keeps 7 tests and all pass. `test_03_layer_collection_view_accessors` checks `entity_count() == 2` on the populated view, and `entity_count() == 0` on the empty view. `test_04_finalization_output_builder_push_entity` checks a two-element `entity_pushes()` slice by equality.

  `cargo test -p slicer-sdk --features test --test finalization_module_tdd 2>&1 | tee target/test-output.log` (expect `test result: ok. 7 passed`).
- **AC-5** `smoke` keeps 8 tests. `prelude_reexports_are_available` still contains `assert_eq!(SCALING_FACTOR, 10_000);` with a `KEEP-review (sdk-module-contracts)` marker, and no longer contains `matches!(role`.

  `cargo test -p slicer-sdk --features test --test smoke -- --exact prelude_reexports_are_available 2>&1 | tee target/test-output.log` (expect `1 passed`), then `grep -c 'SCALING_FACTOR, 10_000' crates/slicer-sdk/tests/smoke.rs` = `1` and `grep -c 'matches!(role' crates/slicer-sdk/tests/smoke.rs` = `0`.
- **AC-6** Every kept compile witness carries a waiver:
  - the four `*_stage_signatures_match_wit` tests plus finalization `test_02`;
  - `test_30`, `test_14`, `test_14b`, `test_15`, `test_15b` and finalization `test_07`.

  `grep -c 'test-quality: compile witness' <file>` gives at least: `layer_module_tdd.rs` 2, `prepass_module_tdd.rs` 3, `postpass_module_tdd.rs` 3, `finalization_module_tdd.rs` 2.
- **AC-7** The `slicer-sdk` key of `docs/specs/test-quality-remediation-census.json` holds exactly the 33 test targets `cargo metadata` reports, each with its `required-features`. Other crate keys are left to their own packets and are not checked against `HEAD` (sibling packets may refresh them first). The check below prints `OK`:

  ```bash
  cargo metadata --no-deps --format-version 1 > target/metadata-20.json
  python -c "import json;new=json.load(open('docs/specs/test-quality-remediation-census.json'));m=json.load(open('target/metadata-20.json'));pkg=[p for p in m['packages'] if p['name']=='slicer-sdk'][0];exp=sorted([{'target':t['name'],'required':t.get('required-features',[])} for t in pkg['targets'] if 'test' in t['kind']],key=lambda e:e['target']);assert sorted(new['slicer-sdk'],key=lambda e:e['target'])==exp and len(exp)==33,'sdk key mismatch';print('OK')"
  ```

- **AC-8** The §7 `sdk` ledger row records this packet. `grep -Eq '^\| sdk \| .*sdk-module-contracts' docs/specs/test-quality-remediation-plan.md`
- **AC-N1** None of the 46 retired names in the survivor map is listed any more, while the kept same-file names are still listed. `cargo test -p slicer-sdk --features test --test layer_module_tdd --test prepass_module_tdd --test postpass_module_tdd -- --list 2>&1 | tee target/test-output.log`, then the check below prints nothing:

  ```bash
  for n in test_12_slice_region_view_object_id test_13_slice_region_view_region_id test_14_slice_region_view_polygons test_15_slice_region_view_infill_areas test_16_slice_region_view_z test_17_slice_region_view_effective_layer_height test_18_slice_region_view_has_nonplanar test_19_perimeter_region_view_object_id test_20_perimeter_region_view_region_id test_21_perimeter_region_view_wall_loops test_22_perimeter_region_view_infill_areas test_06_run_infill_signature_matches_wit test_07_run_perimeters_signature_matches_wit test_08_run_wall_postprocess_signature_matches_wit test_09_run_infill_postprocess_signature_matches_wit test_10_run_slice_postprocess_signature_matches_wit test_11_run_support_signature_matches_wit test_33_run_support_postprocess_signature_matches_wit test_34_run_path_optimization_signature_matches_wit test_32_multiple_implementations_coexist test_03_facet_annotation_has_required_fields test_03b_facet_annotation_constructor test_05_mesh_analysis_output_push_facet_annotation test_04_surface_group_proposal_has_required_fields test_04b_surface_group_proposal_constructor test_06_mesh_analysis_output_push_surface_group test_07_region_layer_proposal_has_required_fields test_07b_region_layer_proposal_catchup test_08_layer_proposal_has_required_fields test_08b_layer_proposal_constructor test_09_layer_plan_output_push_layer test_10_run_mesh_analysis_signature_matches_wit test_11_run_layer_planning_signature_matches_wit test_02_gcode_command_enum_has_all_variants test_03_gcode_command_preserves_payload_fields test_05_gcode_output_builder_push_move test_06_gcode_output_builder_push_retract test_06b_gcode_output_builder_push_unretract test_07_gcode_output_builder_push_fan_speed test_08_gcode_output_builder_push_temperature test_09_gcode_output_builder_push_tool_change test_10_gcode_output_builder_push_comment test_11_gcode_output_builder_push_raw test_11b_gcode_output_builder_push_z_hop test_12_run_gcode_postprocess_signature_matches_wit test_13_run_text_postprocess_signature_matches_wit; do grep -q "^$n: test" target/test-output.log && echo "STILL LISTED: $n"; done
  ```

  As a control, `grep -c '^test_04_gcode_move_cmd_has_required_fields: test' target/test-output.log` = `1`, which shows the grep reads a populated roster.

## Verification

- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality --report crates/slicer-sdk/tests/layer_module_tdd.rs crates/slicer-sdk/tests/prepass_module_tdd.rs crates/slicer-sdk/tests/postpass_module_tdd.rs crates/slicer-sdk/tests/finalization_module_tdd.rs crates/slicer-sdk/tests/smoke.rs`, expecting `0 finding(s)`. The baseline on 2026-11-27 was also `0 finding(s)`.
- `set -o pipefail; mkdir -p target; cargo test -p slicer-sdk --features test --test layer_module_tdd --test prepass_module_tdd --test postpass_module_tdd --test finalization_module_tdd --test smoke 2>&1 | tee target/test-output.log`, expecting five `test result: ok.` lines with 55 / 10 / 7 / 7 / 8 passed.

## Docs impact

none. The edits are test-only and change no IR, WIT, scheduler, claim, manifest, host-service or SDK contract. The plan ledger row and the census are updated as AC-7/AC-8.

## Open questions

- [FWD] `test_02_facet_class_enum_has_all_variants` (`prepass_module_tdd.rs`) compares each variant with itself, which is close to an R1 tautology. No §5.8 item names it and the gate reports 0 findings, so this packet leaves it unchanged. Raise it for the final wave or a later audit.
- [FWD] `PrepassModule::run_paint_segmentation`, `run_seam_planning` and `run_support_geometry` (and `run_support_geometry_with_analysis`) in `crates/slicer-sdk/src/traits.rs` have no SDK test that implements or calls them. The prepass witness deliberately names only `run_mesh_analysis`/`run_layer_planning`. Adding witnesses for these needs `PaintSegmentationObjectView`, `MeshObjectView`, `LayerPlanView`, `SeamPlanningView`, `RegionSegmentationView`, `SupportGeometryView` and `SupportAnalysisView` constructors, which this packet has not grounded. Left to row #21 or a later audit.
- [FWD] The `test_35`/prepass `test_12`/postpass `test_14`/finalization `test_06` default-method tests check only `is_ok()` on empty input. No §5.8 item names them. Strengthening them, for example by checking that the output builders stay empty on non-empty input, is left to a later audit.
