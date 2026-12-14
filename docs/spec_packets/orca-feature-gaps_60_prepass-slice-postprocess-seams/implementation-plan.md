# Implementation Plan: PrePass slice-postprocess seams, soft ordering, and `STAGE_ORDER` reconciliation

**Ordering.** 0 (preflight, baseline) → 1 (scheduler: self-cycle exemption, soft ordering, tie-break) → 2 (WIT contract, stage rows, SDK/macro/host plumbing) → 3 (IR carrier, commits, driver placement, fill-bucket re-clip) → 4 (bridge relocation and un-EFC readers) → 5 (`STAGE_ORDER` reconciliation) → 6 (retire `Layer::SlicePostProcess`) → 7 (docs and ADR amendment) → 8 (closure evidence and gates).

Step 1 is first because it touches no guest and no IR, so it lands green on its own. Step 2 adds the new contract *beside* the retired one, so the tree keeps compiling until Step 6 deletes the old seam. Steps 2, 3 and 6 change guests or WIT: rebuild with `cargo xtask build-guests` before any runtime test and judge staleness by the `--check` exit code, never by `STALE:` lines. Step 4 is the only step that can move default output, so it measures before it merges.

Every step leaves the tree compiling. Every `cargo test` tees to `target/test-output.log`, and a run counts only with a non-zero pass count (`rg 'test result: ok\. [1-9]'`). Test files under an aggregated binary (`tests/contract/`, `tests/unit/`, `tests/integration/`, `tests/executor/`) need a `mod` line, and the run must name a filter that matches a test, because "0 tests" prints `ok`.

**Canonical functions to read before coding (Authoring Rule 8).** The oracle is `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`. Re-derive the path at claim time. It is a sibling checkout, so use the shell, because the workspace grep tool refuses paths outside the worktree.

- `src/libslic3r/PrintObjectSlice.cpp`: `PrintObject::slice_volumes` (compensation loop, `lslices_elfoot_uncompensated`, the final `lslices` store) and `PrintObject::apply_conical_overhang`.
- `src/libslic3r/PrintObject.cpp`: `PrintObject::detect_surfaces_type` and `PrintObject::_transform_hole_to_polyholes`.
- `src/libslic3r/TriangleMeshSlicer.cpp`: `make_expolygons` (where `closing_radius` is applied).
- `src/libslic3r/Feature/Interlocking/InterlockingGenerator.cpp`: `InterlockingGenerator::generate_interlocking_structure`.
- Cite by file and function only, never by line number.

## Rule 8 differential (closure evidence, not a CI test)

This packet has no config key, so the live differential has one job: confirm the direction of any default-output change that D3 permits, and nothing else. Port-vs-port invariance (AC-12, AC-13) is the main default-output evidence.

**Harness.** Reuse `target/scratch/orca-diff-58/` (`run_cases.py`, `make_models.py`) if it is still on disk, otherwise build the same harness. Write new evidence under `target/scratch/orca-diff-60/`. The installed binary is `C:\Program Files\OrcaSlicer\orca-slicer.exe`; read its version from the G-code header, because `--version` is rejected. Presets come from `target/orca-vendor` (`prepare_orca_vendor.ps1 -RepoRoot <abs path>`), version-gated against the installed cache.

**Cases (only if Step 4's measurement shows a delta).** A synthetic two-layer model whose layer 1 overhangs layer 0 by a known step, run with `slice_closing_radius` at `0`, the vendor default, and `0.1`. Orca side:

```text
orca-slicer.exe --slice 0
  --load-settings "<machine>;<process>" --load-filaments "<filament>"
  --slice_closing_radius <v> --arrange=0 --outputdir <dir> <model>.3mf
```

`--arrange=0` is mandatory. Compare the bridge-extrusion layer-1 extent between Orca and the port, per case, in a table pasted into the closure record: case, closing radius, Orca extent, port-before extent, port-after extent, verdict. A verdict of "moved toward Orca" supports the canonical-direction rule in D3; "moved away" blocks the merge and is a bug in the relocation. If the installed binary and the oracle source disagree, record both versions and file a ticket; do not choose silently.

## Step 0: Preflight facts and baseline

Re-derive these from the tree before editing, and write each answer into the closure record. Every one is a fact the design depends on, not an assumption.

- [ ] Run `rg -n 'SlicePostProcess|slice-postprocess|slice_postprocess' --glob '!docs/**' --glob '!target/**' --glob '!**/*.wasm'` and list every hit class. Confirm `rg -n 'Layer::SlicePostProcess' modules --glob '*.toml'` is empty (no production module declares the retired stage).
- [ ] Confirm `LayerStageCommit::SlicePostProcess` in `crates/slicer-runtime/src/layer_executor.rs` still only validates `(region, path_idx, vertex_idx)` and discards `_z` (verified at preflight; governs D2's "carry, validate indices, reject non-empty with a typed non-fatal diagnostic" branch).
- [ ] Confirm no test requires one `wit_package` per `STAGES` row and that `stage_by_method` stays unambiguous with two rows sharing one package: read `crates/slicer-schema/tests/export_for_stage_id_tdd.rs` and the `STAGES` accessors in `crates/slicer-schema/src/lib.rs`. Decide the two SDK method names (D5).
- [ ] Re-derive the `LoadErrorKind` variants that reject a below-floor community region-split priority and a core-priority mismatch (`CommunityPriorityBelowFloor`, `CorePriorityMismatch`, `crates/slicer-scheduler/src/manifest.rs`). Decide reuse versus one new kind (D4).
- [ ] List the tests that pin the layer-stage count or the layer-preparation stage enumeration: `rg -n 'TIER_LAYER' crates --glob '**/tests/**'` and `crates/slicer-runtime/tests/executor/layer_executor_tdd.rs`.
- [ ] Re-derive the current `CURRENT_SLICE_IR_SCHEMA_VERSION` and whether any frozen postcard fixture pins `SliceIR` or `SlicedRegion` (`rg -n 'SlicedRegion|SliceIR' crates/slicer-ir/tests/fixtures`).
- [ ] Confirm the two `topological_sort` functions (`crates/slicer-scheduler/src/topology.rs`, `crates/slicer-scheduler/src/validation.rs`) and decide whether they can merge.
- [ ] Read `execute_paint_segmentation` (`crates/slicer-core/src/algos/paint_segmentation/mod.rs`) and decide whether its bucket re-clip is separable.
- [ ] **Capture the baseline (README gotcha 9).** Before any edit: record `git rev-parse HEAD`, `git status --short`, and the build settings (profile, features, `CARGO_TARGET_DIR`). Run `cargo run --bin pnp_cli --release -- slice --input resources/calicat.stl --output target/scratch/orca-diff-60/baseline_calicat.gcode` and record its SHA-256. Write a test-support dump of the committed `Vec<SliceIR>` for `resources/calicat.stl` and `resources/cube_4color.3mf` at default config (digest per layer and region of `polygons`, `infill_areas`, `bridge_areas`, `is_bridge`, `bridge_orientation_deg`, the fill buckets) to `target/scratch/orca-diff-60/baseline_sliceir.*`. These two artifacts are the AC-12 / AC-13 "before".
- [ ] Run `cargo xtask build-guests --check` and `cargo check --workspace --all-targets` to prove the starting tree is clean. A failure here is pre-existing; stop and report it.

## Step 1: Scheduler — self-cycle exemption, soft ordering, tie-break (D4)

Covers AC-7, AC-8, AC-9, AC-N1 (scheduler half).

Files: `crates/slicer-scheduler/src/{dag.rs,instrumentation.rs,manifest.rs,topology.rs,validation.rs,execution_plan.rs}`; tests in `crates/slicer-scheduler/tests/{unit,contract}/` plus the property oracles.

Write the failing tests first.

- [ ] `slice_mutator_self_cycle_exemption` (`tests/unit/`): two `Producer`s on `PrePass::SliceTransform`, each reading and writing `SliceIR`, with ids chosen so lexical order and `(priority, id)` order differ. Assert no `CyclicDependency`, the order is by `(priority, id)`, and the order is identical for 1, 8 and 64 shuffles of input order.
- [ ] `self_cycle_exemption_is_stage_scoped` (`tests/unit/`): the same pair on `PrePass::SupportGeometry` still yields mutual edges and `validate_cycles` fails. This is the negative control that proves the exemption is not global.
- [ ] `soft_ordering` (`tests/contract/`): AC-8 (a) to (d), including a transitive soft-order chain (`B after A`, `C after B` with `C.priority < A.priority` schedules `A → B → C` without a spurious `IrWriteRead` cycle) and `after` naming a module on another stage (ignored, `Info`).
- [ ] `priority_tie_break`: AC-8 (d); and AC-8 (e): a `com.core.*` module with `priority = 1000` and a community module with `priority = 999` are each rejected at manifest load.
- [ ] A manifest fixture under `crates/slicer-scheduler/tests/fixtures/` for each rejection, following `region_split_manifests/community_below_floor.toml`.

Implement.

- [ ] Add a named predicate (for example `stage_allows_shared_path_chain(stage_id)`) true for `PrePass::SliceTransform`, `PrePass::SlicePostProcess`, `PostPass::GCodePostProcess`, `PostPass::TextPostProcess`. Replace the inline `is_postpass_filter_stage` in `build_intra_stage_dag` with it, and use it in `build_global_dag` and `compute_serial_edges_for_stage`. For the two PostPass stages the chain order stays "core first, then lexical" exactly as today; for the two PrePass stages do **not** emit a priority-ordered `IrWriteRead` edge before soft/explicit edges are resolved (otherwise transitive `after`/`before` chains with inverted priorities deadlock `validate_cycles`) — either suppress synthetic `IrWriteRead` edges between mutual RMW pairs on those two stages or orient the chain after sorting by `requires`/`after`/`before` edges (D4).
- [ ] Parse `compatibility.after`, `compatibility.before` (string arrays, default empty) and `module.priority` (unsigned integer) in `manifest.rs` beside `compatibility.requires`; carry them on `LoadedModule` and the execution-plan binding beside `requires_modules`. Validate priority against `COMMUNITY_PRIORITY_FLOOR`.
- [ ] Add soft edges in the intra-stage DAG builder: only when both ids are on the stage and loaded. They carry a new `EdgeReason` variant (or reuse `ExplicitRequires` with a flag) so `pnp_cli dag` output (`crates/slicer-scheduler/src/dag_cli.rs`) can show them. Decide at implementation and update `dag_cli` and its tests in the same step.
- [ ] Make both `topological_sort`s order their ready set by `(priority, module id)`. Priority must reach `ModuleNode`; add the field with a default so unrelated builders are untouched.
- [ ] Update the property-test oracles (`crates/slicer-scheduler/tests/common/property_scheduler_dag.rs`, `crates/slicer-scheduler/tests/common/property_scheduler_contracts/plan_controls.rs`) for the two stages only. Every other stage's expectation stays byte-identical.

Verification:

- `cargo test -p slicer-scheduler 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-scheduler --features property_testing --test property_scheduler --test property_scheduler_contracts 2>&1 | tee target/test-output.log`
- `cargo clippy -p slicer-scheduler --all-targets -- -D warnings`
- `cargo xtask check-literals`

## Step 2: WIT contract, stage rows, SDK, macros, host (D5, D6)

Covers AC-1 (new rows), AC-8b (builder carriage), AC-N4 groundwork.

Files: new `crates/slicer-schema/wit/deps/prepass-slice-postprocess/prepass-slice-postprocess.wit`; `crates/slicer-schema/src/lib.rs`; `crates/slicer-core/src/stage_io.rs`; `crates/slicer-sdk/src/{traits.rs,prepass_types.rs,prepass_builders.rs,prelude.rs,native.rs}`; `crates/slicer-macros/{build.rs,src/lib.rs}`; `crates/slicer-wasm-host/src/{host.rs,dispatch.rs,marshal/in_.rs,marshal/out.rs,marshal/native.rs}`; `crates/slicer-wasm-host/src/traits.rs` (runner shape if the stage input needs a field); `crates/pnp-cli/src/{module_new.rs,visual_debug.rs}`; `crates/slicer-wasm-host/test-guests/` and `xtask` guest registration.

Use `PrePass::SeamPlanning` as the template. Its touch-points are the checklist: the `.wit` file; `StageSpec` row; the `PrepassModule` trait method (`run_seam_planning`); the `StageGlueKind` mapping and `build_prepass_seam_planning_glue` in `slicer-macros`; the `"PrePass::SeamPlanning"` arms in `slicer-wasm-host` `dispatch.rs`; `host.rs` bindgen module (`prepass_seam_planning`); the `marshal` projection; and the `NativePrepassResponse` field.

- [ ] Write the WIT package per D6. Run the WIT/Type checklist in `AGENTS.md`: search every `wit_host.rs`, `dispatch.rs` and `wit_guest` module for the new types, and verify type identity across the component boundary (`list<…>` shapes must be the same in every file).
- [ ] Add two `STAGES` rows and two `VALID_STAGES` entries. Remove nothing yet. Update `stage_table_has_one_entry_per_routed_export` in `crates/slicer-schema/src/lib.rs` (`STAGES.len()` moves 17 → 19 here, then 19 → 18 in Step 6) and update the stale "15 carry a per-stage WIT package" doc comment at Step 6.
- [ ] Add `PrepassStageOutput::SlicePostProcess { polygon_updates, path_z_updates, uncompensated_updates }` (field shape per D2) and extend `ir_path_for_prepass_output` (`crates/slicer-runtime/src/prepass.rs`) so the audit records the written IR path.
- [ ] SDK: a `SlicePostProcessView` (whole-print read) and `SlicePostProcessOutput` builder, exported through `prelude`, with the two trait methods from Step 0. Default bodies return `Ok(())`.
- [ ] Macro glue for both stage ids mapping to one `StageGlueKind`, wasm and native arms.
- [ ] Host: bindgen module, dispatch arms for both stage ids, marshalling of the view in and the builder out, native parity.
- [ ] Two test guests, `dispatch-prepass-slice-transform-guest` and `dispatch-prepass-slice-postprocess-guest`, each a small module that shrinks or moves a known region and records what it read. Register them where `dispatch-layer-slice-postprocess-guest` is wired: `crates/slicer-runtime/tests/common/dispatch_fixture.rs` and the xtask guest discovery (re-derive how `cargo xtask build-guests` finds test guests). These are the AC-2/AC-3 fixtures.
- [ ] `cargo xtask build-guests`, then `cargo xtask build-guests --check` (exit `0`).
- [ ] Inspect `crates/slicer-runtime/tests/contract/wit_drift_detection_tdd.rs` for assertions that pin package names or versions, and extend them for the new package.

Tests (new):

- [ ] `slice_postprocess_builder` in `crates/slicer-sdk/tests/`: the builder records `set-polygons`, `set-uncompensated-polygons` and `set-path-z` calls verbatim.
- [ ] AC-1 assertions in `crates/slicer-schema/tests/` and `crates/slicer-scheduler/tests/contract/stage_list_consistency_tdd.rs` (the new ids are in `VALID_STAGES` and in `STAGE_ORDER`; Step 5 edits `STAGE_ORDER`, so for this step add the two ids at their final positions only if Step 5 is landing in the same change, otherwise assert subset-of-`STAGE_ORDER` after Step 5).

Verification:

- `cargo build --workspace`
- `cargo test -p slicer-schema -p slicer-sdk --features test 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-macros 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-wasm-host --test contract 2>&1 | tee target/test-output.log`
- `cargo xtask build-guests --check`

## Step 3: IR carrier, commits, driver placement, fill-bucket re-clip (D1, D2)

Covers AC-2, AC-3, AC-4, AC-5, AC-6, AC-8b (commit half), AC-N2, AC-N3.

Files: `crates/slicer-ir/src/slice_ir.rs`; `crates/slicer-runtime/src/{prepass.rs,blackboard.rs}`; a new commit module beside `crates/slicer-runtime/src/slice_postprocess_prepass.rs` (do not overload that file's shell-classification code); `crates/slicer-core/src/algos/paint_segmentation/mod.rs` only if the re-clip is extracted.

Write the failing tests first, against the Step 2 guests.

- [ ] `slice_postprocess_prepass_multi_module` (AC-2), `slice_transform_placement` (AC-3, asserting the instrumentation event order), `slice_transform_syncs_infill_areas` (AC-4).
- [ ] `slice_postprocess_fill_bucket_reclip` (AC-5) with hand-computed expected areas: choose a strip of exact millimetre dimensions so the expected intersection area is arithmetic, and write the arithmetic in the test comment. Include every bucket (`top_solid_fill`, `bottom_solid_fill`, `bridge_areas`, `internal_solid_fill`), and one bucket that is empty on region A so the empty case is covered.
- [ ] `slice_postprocess_reclip_negative_control` (AC-6): a test-only toggle that skips the re-clip; the test asserts the AC-5 containment invariant is violated. If a toggle is unwelcome in production code, build the negative control by calling the polygons-only merge path directly on the same fixture and asserting the leak.
- [ ] `slice_postprocess_unknown_region_key_is_rejected` (AC-N2), `slice_postprocess_path_z_carriage` (AC-8b).

Implement.

- [ ] Add `uncompensated_polygons: Option<Vec<ExPolygon>>` to `SlicedRegion` (`#[serde(default)]`), the object-reference-footprint helper (D2), and the schema minor bump. Update every production and bench literal (`rg -n 'SlicedRegion \{' crates modules --glob '!**/tests/**'`): `crates/slicer-ir/src/slice_ir.rs` constructors, `crates/slicer-core/src/algos/prepass_slice.rs`, `crates/slicer-core/src/algos/paint_segmentation/mod.rs` (5 production sites), `crates/slicer-runtime/src/layer_executor.rs`, `crates/slicer-runtime/benches/shell_classification.rs`, `crates/slicer-macros/src/lib.rs`, `crates/slicer-sdk/src/traits.rs`, `crates/slicer-wasm-host/src/{dispatch.rs,selection.rs,marshal/transport.rs,marshal/native.rs}`, and `modules/core-modules/lightning-infill/src/planning_input.rs`. Test literals already use `..`; run `cargo xtask check-literals` and fix any that do not. Update `bridge_detector_schema_versions_are_constant_sourced` (`crates/slicer-ir/tests/ir_tests.rs`, the crate's sole `CURRENT_SLICE_IR_SCHEMA_VERSION` literal pin) and the comment chain.
- [ ] Preserve `uncompensated_polygons` across `PrePass::PaintSegmentation` (`execute_paint_segmentation` in `crates/slicer-core/src/algos/paint_segmentation/mod.rs` and `split_modifier_sub_regions_for_prepass` in `crates/slicer-runtime/src/region_partition.rs`) so `SliceIR::object_reference_footprint` remains intact when `PrePass::SupportAnalysis` runs after paint/modifier splitting (D2).
- [ ] Commit helpers on `Blackboard` (or free functions taking `&mut Blackboard`) for the two stages, per D2: clone, apply, sync `infill_areas`, re-clip for `SlicePostProcess`, `replace_slice_ir`. Reject an unknown `RegionKey` with a typed error before mutating anything (AC-N2 requires the blackboard unchanged on failure).
- [ ] `commit_stage_output` (`crates/slicer-runtime/src/prepass.rs`) gains the `PrepassStageOutput::SlicePostProcess` arm and must know *which* of the two stages it is committing (it already receives `stage_id`). The bucket re-clip runs only for `PrePass::SlicePostProcess`.
- [ ] Driver placement per D1: extract the single-stage runner out of `execute_prepass_with_instrumentation_collecting`'s loop, call it after the `PrePass::Slice` built-in for `SliceTransform` and at the end for `SlicePostProcess`, add the `required_slots` arms, and exclude both ids from the early/late partition. Delete the stale `docs/04_host_scheduler.md:111-119` citation comment.
- [ ] Reuse, do not duplicate, `execute_paint_segmentation`'s bucket redistribution if Step 0 found it separable.

Verification:

- `cargo test -p slicer-ir 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test executor -- slice_ 2>&1 | tee target/test-output.log` (confirm a non-zero count)
- `cargo test -p slicer-core --features host-algos --test algo_prepass_slice_tdd 2>&1 | tee target/test-output.log`
- `cargo check --workspace --all-targets`
- `cargo xtask check-literals`

## Step 4: Bridge relocation and un-EFC readers (D3, D8)

Covers AC-10, AC-11, AC-12, AC-13. **This is the only step that can move default output.**

Files: `crates/slicer-core/src/algos/prepass_slice.rs`; `crates/slicer-runtime/src/builtins/prepass_slice_producer.rs`; `crates/slicer-runtime/src/slice_postprocess_prepass.rs`; `crates/slicer-runtime/src/builtins/{overhang_annotation_producer.rs,support_analysis_producer.rs}`; the existing tests that exercise bridge detection via `PrePass::Slice` or call `classify_unsupported_bridge_areas` directly (`crates/slicer-core/tests/algo_prepass_slice_tdd.rs`, `crates/slicer-core/tests/bridge_false_site_gating_tdd.rs`, `crates/slicer-runtime/tests/unit/bridge_detector_tdd.rs`).

**Measure before moving.**

- [ ] Add a test-support function that runs the pre-change classifier (raw inputs, as it is wired today) and the relocated classifier (post-closing `region.polygons` and the previous layer's reference footprint) over the same fixtures and reports per-region differences in `bridge_areas`, `is_bridge`, `bridge_orientation_deg`. Run it on `resources/calicat.stl` and `resources/cube_4color.3mf` at default config and at `slice_closing_radius = 0`. Paste the table into the closure record.
- [ ] Apply D3's rule. Invariant on every fixture: proceed. A delta: it is canonical-direction only if the Rule 8 table above says so. Otherwise stop and report.

Write the failing tests first.

- [ ] `uncompensated_footprint_readers` (AC-10), both arms. Hand-derive the expected rim: layer 0 shrunk by 0.2 mm against an unshrunk layer 1 leaves a 0.2 mm rim, so assert the reader outputs, not the fixture.
- [ ] `bridge_classification_after_slice_transform` (AC-11) with hand-computed `current − (lower ⊕ 1 unit)` and the `0.1 × external-perimeter width` opening, and `slice_leaves_bridges_unclassified` (AC-11, second half; this replaces the direct `classify_unsupported_bridge_areas` calls in `algo_prepass_slice_tdd.rs` at the lines that exercise the `PrePass::Slice` seeding path, and moves the classifier-unit tests to the new call site).

Implement.

- [ ] Stop calling `classify_unsupported_bridge_areas` from `execute_prepass_slice_single_layer_impl`. `PrePass::Slice` writes empty `bridge_areas` and `is_bridge == false`. Remove the now-unused `PrepassSliceCache::raw_polygons` / `prev_raw_polygons` plumbing and the matching `batch_slice_objects_by_layer` outputs *only if* nothing else reads them (`rg -n 'raw_polygons' crates`); otherwise leave them and record why.
- [ ] Call `classify_unsupported_bridge_areas` at the **start** of `commit_shell_classification_builtin` (before Pass 1/2 shell classification, `convert_small_sparse_islands` — which reads `region.bridge_areas` — and `update_external_bridge_orientation`), with the D3 inputs. Resolve `external_perimeter_width_mm` through `resolve_external_perimeter_width_mm` and `RegionMapIR::config_for`. Update `crates/slicer-runtime/tests/unit/bridge_detector_tdd.rs` for the relocated call site (do not silently drop its assertions).
- [ ] Wire the three readers to the reference footprint (D8) through the IR helper, never to ad-hoc unions.
- [ ] Update self-captured baselines to the canonical-correct output where the measurement shows a canonical-direction delta, and say so in the commit message. Never weaken the relocated classifier to reproduce the old output.

Verification:

- `cargo test -p slicer-core --features host-algos --test algo_prepass_slice_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test executor --test integration 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test e2e -- slicing_precision calicat 2>&1 | tee target/test-output.log`
- Re-run the calicat slice and compare SHA-256 against Step 0's baseline (AC-13).

## Step 5: `STAGE_ORDER` reconciliation (D7)

Covers AC-1 (order), AC-14.

- [ ] Write `prepass_stage_order_matches_stage_order` and the `crates/slicer-scheduler/tests/stage_order_tdd.rs` assertion first; both fail against the old order.
- [ ] Edit `STAGE_ORDER` to the ADR-0077 sequence with `Layer::SlicePostProcess` still present (Step 6 removes it), `PrePass::SliceTransform` after `PrePass::Slice`, and `PrePass::SlicePostProcess` last in PrePass.
- [ ] Run the scheduler suites. For every behavioural change in cross-stage legality, unfulfilled-reads or dead-writes, list the manifest and the rule. Fix a shipped manifest only if its declared access is wrong under the new order; do not restore the stale order.
- [ ] Update `crates/pnp-cli/src/visual_debug.rs` (which reads `STAGE_ORDER` positions) and the mirrored `LAYER_STAGE_ORDER` in `crates/pnp-cli/tests/visual_debug_typed_tap_capture_tdd.rs`.
- [ ] Add `PrePass::SliceTransform` and `PrePass::SlicePostProcess` to visual-debug taps (`crates/pnp-cli/src/visual_debug.rs`, the match near `"PrePass::MeshAnalysis" | "PrePass::SeamPlanning"`), as Blackboard-read slice taps.

Verification:

- `cargo test -p slicer-scheduler 2>&1 | tee target/test-output.log`
- `cargo test -p pnp-cli 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test visual_debug_blackboard_tap_tdd 2>&1 | tee target/test-output.log`

## Step 6: Retire `Layer::SlicePostProcess` (D5)

Covers AC-1 (absence), AC-N1.

- [ ] Delete in dependency order, compiling after each group: the guest (`crates/slicer-wasm-host/test-guests/dispatch-layer-slice-postprocess-guest`, its built `.component.wasm` if tracked, and its use in `crates/slicer-runtime/tests/common/dispatch_fixture.rs`); host dispatch and `host.rs` bindings; macro glue and `build.rs` entry; SDK builder, views, trait method and native arm; the `slice-postprocess-builder` resource in `ir-types.wit` and any `layer-preparation` world entry; `LayerStageCommit::SlicePostProcess` and its `stage_id` arm; the `layer_executor.rs` arms (apply, capture table, audit exclusion) and the unused imports; the `STAGES` / `VALID_STAGES` / `STAGE_ORDER` rows; `crates/pnp-cli/src/module_new.rs` and `visual_debug.rs` references; the bench in `crates/slicer-runtime/benches/wasm_modules.rs`.
- [ ] Keep `crates/slicer-runtime/src/slice_postprocess.rs` (paint-annotation shim). It intentionally retains its legacy `"Layer::SlicePostProcess"` progress-event stage-tag string literals; leave them untouched in this packet (not a Tier-2 execution seam).
- [ ] Update every test that pinned nine layer stages, `STAGES.len()` (`stage_table_has_one_entry_per_routed_export` in `crates/slicer-schema/src/lib.rs`: 19 → 18), or the layer-preparation enumeration (Step 0 list). Do not delete an assertion to get green; change the expected count with the reason in the comment.
- [ ] Add AC-N1 (`retired_layer_slice_postprocess_is_unknown_stage`).
- [ ] `cargo xtask build-guests`, then `--check` (exit `0`). The layer-preparation WIT changed, so every Tier-2 guest rebuilds.

Verification:

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo test -p slicer-wasm-host --test contract 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test contract --test executor 2>&1 | tee target/test-output.log`
- `rg -n 'Layer::SlicePostProcess|layer-slice-postprocess' --glob '!docs/**' --glob '!target/**' --glob '!**/*.wasm' --glob '!crates/slicer-runtime/src/slice_postprocess.rs'` returns only the AC-N1 test and the changelog-style comments you chose to keep.

## Step 7: Docs, ADR amendment, config docs

- [ ] Apply every "Docs impact" row in `packet.spec.md` and run its check command.
- [ ] Append the one-line carrier amendment to ADR-0077 Decision 4, and change its `Status` line to cite this packet.
- [ ] `cargo xtask gen-config-docs --check` (no key changed, so this must be clean).
- [ ] Update `docs/specs/orca-feature-gap/map.md` Notes ("PrePass slice-mutating module seams") only at closure, per the ledger-fact rule in `AGENTS.md`.

## Step 8: Closure evidence and gates

- [ ] Paste into the closure record: the Step 0 baseline provenance (HEAD, dirty state, build settings), the AC-12 delta table, the AC-13 SHA-256 pair, and, if Step 4 found a delta, the Rule 8 per-case table.
- [ ] `cargo build --workspace`, `cargo check --workspace --all-targets`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo xtask check-fmt`, `cargo xtask check-literals`, `cargo xtask check-test-quality --report`.
- [ ] `cargo xtask build-guests --check` (exit `0`).
- [ ] Every narrow command in `packet.spec.md` §Verification, each with a non-zero pass count.
- [ ] Only then: `cargo xtask test --summary --workspace`. Reconcile its binary count against the narrow runs; a count drop in a narrow run means that run was blind (AGENTS.md §Test Discipline).
- [ ] Append any divergence to `## Deviations` in `packet.spec.md`, and file a ticket for each deferral before closing (Authoring Rule 9): the deferrals this packet already names are tickets 217, 218, 223, 228 and 231.
