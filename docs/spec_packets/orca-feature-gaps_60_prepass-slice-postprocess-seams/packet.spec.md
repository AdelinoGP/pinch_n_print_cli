---
packet: orca-feature-gaps_60_prepass-slice-postprocess-seams
status: draft
---

# PrePass slice-postprocess seams, multi-mutator soft ordering, and `STAGE_ORDER` reconciliation

## Goal

Implement [ADR-0077](../../adr/0077-prepass-slice-postprocess-seams-and-multi-mutator-ordering.md): retire Tier-2 `Layer::SlicePostProcess` and replace it with two module-targetable whole-print PrePass stages, `PrePass::SliceTransform` and `PrePass::SlicePostProcess`, sharing one WIT package `slicer:prepass-slice-postprocess@1.0.0`. Let several modules mutate `SliceIR` on one stage without a scheduler cycle, via an `IrWriteRead` exemption plus manifest soft ordering. Carry canonical's un-compensated footprint (`lslices_elfoot_uncompensated`). Compute unsupported-bottom bridges once from post-transform slices. Re-clip fill buckets after a post-segmentation commit. Make `STAGE_ORDER` agree with the real prepass driver.

This packet ships **no module** and **no OrcaSlicer config key**. It is the platform gate for [217](../../specs/orca-feature-gap/issues/217-reauthor-shell-prepass-and-slice-compensation.md) (conical overhang, slice compensation, polyhole, XY compensation), [218](../../specs/orca-feature-gap/issues/218-reauthor-interlocking-beams.md) (interlocking beams) and [231](../../specs/orca-feature-gap/issues/231-author-packet-p94-top-surface-expansion.md).

## Why

ADR-0077 names four structural defects. Each is re-derived against the tree here.

1. **Stranded Tier-2 seam.** `Layer::SlicePostProcess` still has a `STAGES` row (`crates/slicer-schema/src/lib.rs`), a WIT package (`crates/slicer-schema/wit/deps/layer-slice-postprocess/layer-slice-postprocess.wit`), `LayerStageCommit::SlicePostProcess` (`crates/slicer-ir/src/stage_io.rs`), a merge arm in `crates/slicer-runtime/src/layer_executor.rs`, and a test guest. No production module under `modules/` declares it. It runs *after* every whole-print consumer of `SliceIR`, so overhangs, bridges, shells and supports never see a mutation made there.
2. **Single-mutator deadlock.** `build_intra_stage_dag` (`crates/slicer-scheduler/src/dag.rs`) emits `EdgeReason::IrWriteRead` for every writer/reader pair on a shared path. Two modules on one stage that both read and write `SliceIR` get edges in both directions, and `validate_cycles` (`crates/slicer-scheduler/src/validation.rs`) rejects them with `SchedulerError::CyclicDependency`. The only existing exemption is the hard-coded `is_postpass_filter_stage` branch for `PostPass::GCodePostProcess` / `PostPass::TextPostProcess`. `compatibility.requires` (`crates/slicer-scheduler/src/manifest.rs`, `requires_modules`) is a *hard* dependency, so there is no way to say "run after X if X is loaded".
3. **Bridges and `infill_areas` computed too early.** `execute_prepass_slice_single_layer_impl` (`crates/slicer-core/src/algos/prepass_slice.rs`) calls `classify_unsupported_bridge_areas` inside `PrePass::Slice` and seeds `infill_areas` from the same polygons. Any later mutation leaves both stale.
4. **Fill buckets lost on a late polygons-only commit.** The Tier-2 merge arm updates only `regions[ridx].polygons`. A post-paint pass that moves area between sibling regions drops `top_solid_fill`, `bottom_solid_fill`, `bridge_areas`, `internal_solid_fill`.
5. **Two orderings disagree.** `STAGE_ORDER` (`crates/slicer-scheduler/src/execution_plan.rs`) lists `PrePass::SeamPlanning` and `PrePass::PaintSegmentation` *before* `PrePass::RegionMapping` and `PrePass::Slice`. The real drivers (`execute_prepass_with_builtins_configured_instr_collecting`, `execute_prepass_with_instrumentation_collecting` in `crates/slicer-runtime/src/prepass.rs`) run `PaintSegmentation` after `ShellClassification`, and `SeamPlanning` (a guest stage whose `required_slots` include `RegionMap` and `SliceIR`) after every built-in. `stage_order_index` (`crates/slicer-scheduler/src/stage_order.rs`) feeds cross-stage legality, unfulfilled-reads and dead-write validation from `STAGE_ORDER`, so a stale order is a validation bug and not only a documentation bug.

**Two grounding corrections to ticket 225's wording.** Both change what the implementer must touch.

- Ticket 225 says "`run_prepass`" and "`VALID_STAGES`/`HOST_ONLY_STAGES`" as if each were one symbol. `run_prepass` is not a function in `crates/slicer-runtime/src/prepass.rs`. The orchestration lives in the two functions named above, and module-run stages are partitioned into an *early* and a *late* phase by `stage_requires_region_map`. The two new stages must be removed from that partition (Design note D1). `VALID_STAGES` is in `crates/slicer-schema/src/lib.rs`; `HOST_ONLY_STAGES` is a test-local const in `crates/slicer-scheduler/tests/contract/stage_list_consistency_tdd.rs`.
- Ticket 225 and ADR-0077 put the un-EFC footprint "on `SliceIR`". `SliceIR` has four fields and 323 struct literals across 123 files, none of which carry `..`. `SlicedRegion` is already a watched type whose test literals use `..` (`docs/21_data_defaults_and_fixtures.md`), and only a bounded set of production literals are exhaustive. This packet therefore carries the footprint on `SlicedRegion` (D2). That is a refinement of the ADR's carrier, not of its semantics, and Step 7 appends a one-line amendment to the ADR.

## Scope

- In:
  - New WIT package `slicer:prepass-slice-postprocess@1.0.0` (types, view, output builder, `slice-postprocess-module` world), its SDK trait method(s), macro glue, `slicer-wasm-host` bindings/dispatch/marshalling, and native-dispatch parity.
  - `PrepassStageOutput::SlicePostProcess` (`crates/slicer-core/src/stage_io.rs`) and its commit arm.
  - Stage rows, `VALID_STAGES`, `STAGE_ORDER` reconciliation, and the two-stage prepass driver placement (D1).
  - Retirement of `Layer::SlicePostProcess` end to end, including the WIT package, `LayerStageCommit::SlicePostProcess`, the executor arm, the test guest, benches and docs.
  - Scheduler: `IrWriteRead` self-cycle exemption on the two stages, manifest `after` / `before` / `priority`, deterministic tie-break.
  - Optional un-compensated footprint on `SlicedRegion`, and its readers in `PrePass::OverhangAnnotation`, `PrePass::ShellClassification`, `PrePass::SupportAnalysis`.
  - Relocation of `classify_unsupported_bridge_areas` into `PrePass::ShellClassification`.
  - Fill-bucket re-clip on a `PrePass::SlicePostProcess` commit.
  - Two replacement test guests proving multi-module composition on both stages.
- Out:
  - Any slice-mutating *module* (`com.core.conical-overhang`, `com.core.slice-compensation`, `com.core.polyhole`, `com.core.interlocking-beams`): tickets 217 and 218.
  - `slicing_mode` and `slice_closing_radius` semantics: ticket [223](../../specs/orca-feature-gap/issues/223-direct-bed-mesh-placeholders-and-slicing-mode.md). This packet must not regress them (AC-12).
  - A seam-planning reorder behind `PrePass::SlicePostProcess`. ADR-0077 Consequences accept seams planned from pre-interlock boundaries.
  - Z-contouring (`zaa_*`): ticket [228](../../specs/orca-feature-gap/issues/228-author-packet-p93-z-anti-aliasing.md) decides whether `path_z_updates` is its carrier. This packet only *carries* `path_z_updates` through the contract and commit, as the ticket and ADR require, and AC-8 pins that carriage.

## Depends on

None. ADR-0077 is accepted. Blocks 217, 218 and 231.

## Design notes

<!-- snippet: parity-evidence -->
Parity evidence, per key: cite the canonical consumer (file + function) and describe its behaviour. Pin behaviour with invariant or property tests, or with ported `OrcaSlicerDocumented/tests/fff_print/` assertions (porting header per `docs/ORCASLICER_ATTRIBUTION.md`), never golden G-code. A plumbing key needs the canonical default plus a test that the value reaches its consumer. Behaviour that cannot be verified goes to the human first; only with their sign-off file a `docs/DEVIATION_LOG.md` row.

<!-- snippet: wasm-staleness -->
- Feeds guest WASM: run `cargo xtask build-guests --check` after edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness).

Zero config keys are declared, renamed or re-tiered. Authoring Rules 1–5 are vacuously met. Rule 6 is met by ACs that assert behaviour, not presence. Rule 8 applies to the one behaviour that can move default output (D3), and Rule 9 to every deferral below.

### D1. Where the two module stages run

The prepass is not one loop over `STAGE_ORDER`.

- `execute_prepass_with_builtins_configured_instr_collecting` runs host built-ins inline (`run_builtin_stage`) in a fixed sequence: `MeshAnalysis` → (early module batch, e.g. `LayerPlanning`) → `RegionMapping` → `Slice` → `OverhangAnnotation` → `ShellClassification` → `PaintSegmentation` → `SupportAnalysis` → `SupportGeometry` → (late module batch, e.g. `SeamPlanning`).
- Module-run stages from `plan.prepass_stages` are partitioned into those two batches by `stage_requires_region_map` over `required_slots`: early (no `RegionMap` slot) between `MeshAnalysis` and `RegionMapping`, late (with it) after `SupportGeometry`.

Placement the packet requires:

- **`PrePass::SliceTransform` modules run immediately after the `PrePass::Slice` built-in and before the `PrePass::OverhangAnnotation` built-in.** That position is inside the built-in sequence, so neither batch can host it. Extract a helper that runs the named stage's modules from `plan.prepass_stages` through the existing per-module loop of `execute_prepass_with_instrumentation_collecting` (so instrumentation, audits, `PrepassStageInput` construction and `commit_stage_output` are reused, not copied), and call it at this one point.
- **`PrePass::SlicePostProcess` modules run last**, after the late batch (which contains `SeamPlanning`), before `execute_prepass_with_builtins_configured_instr_collecting` returns.
- Both stages are excluded from the early/late partition. Give `required_slots` an arm for each (`SliceIR`, `LayerPlan`, `RegionMap`) so `ensure_stage_prerequisites` still guards them, and have the partition filter skip the two ids explicitly. Do not rely on `stage_requires_region_map` to keep them out of the late batch.
- Module-by-module commit already exists: the per-module loop calls `commit_stage_output` after each module, and `PrepassStageInput` already carries `slice_ir`. Module *N+1* therefore sees module *N*'s commit with no new plumbing. AC-2 proves it.

### D2. `PrepassStageOutput::SlicePostProcess` and the commit

The variant carries, per layer and region key (`RegionKey`: layer index, object id, region id, variant chain):

- `polygon_updates`: replacement `region.polygons`.
- `path_z_updates`: `(RegionKey, path_idx, vertex_idx, new_z)` as `LayerStageCommit::SlicePostProcess` carries today. Verified in `crates/slicer-runtime/src/layer_executor.rs` (`LayerStageCommit::SlicePostProcess` arm): today it validates region existence, `path_idx`, and `vertex_idx`, then discards `_z` without storing it (`SlicedRegion` has no path/Z container). Carry the field through the WIT, the SDK builder, and `PrepassStageOutput::SlicePostProcess`, validate the indices on commit, and reject any non-empty `path_z_updates` with a typed, non-fatal diagnostic so ticket 228 can wire a Z carrier without a WIT bump. Do not invent a Z carrier on `SlicedRegion`.
- `uncompensated_updates`: optional replacement for the region's un-compensated footprint (below).

Footprint carrier: `SlicedRegion` gains `uncompensated_polygons: Option<Vec<ExPolygon>>` (`#[serde(default)]`, `None` by default, no allocation on a default slice).

- Canonical `lslices_elfoot_uncompensated` is stored per layer for the first `elefant_foot_compensation_layers` layers only, and only when `elefant_foot_compensation > 0` and `raft_layers == 0` (`PrintObject::slice_volumes`, `PrintObjectSlice.cpp`). A region-level optional field reproduces "only on compensated layers, absent otherwise" with no extra state.
- The effective reference footprint of an object on a layer is the union of its regions' `uncompensated_polygons.as_ref().unwrap_or(&polygons)`. Expose it as one helper on the IR (`SliceIR::object_reference_footprint(&self, object_id)` or equivalent) so the three readers cannot diverge.
- **Preservation through `PrePass::PaintSegmentation`:** `PrePass::PaintSegmentation` runs *after* `PrePass::SliceTransform` and *before* `PrePass::SupportAnalysis`, and both `execute_paint_segmentation` (`crates/slicer-core/src/algos/paint_segmentation/mod.rs`) and `split_modifier_sub_regions_for_prepass` (`crates/slicer-runtime/src/region_partition.rs`) construct new sibling `SlicedRegion`s. Preserve `uncompensated_polygons` across those splits (if any source region on that object/layer carries `Some(...)`, carry or re-clip it onto the split regions so `SliceIR::object_reference_footprint` stays invariant for `PrePass::SupportAnalysis`; keep `None` when absent).
- `slice-region-view` in `ir-types.wit` (`slicer:ir-handles@1.0.0`) is **not** widened. The footprint is readable only through the new world's own view, so no existing layer world changes shape.
- `CURRENT_SLICE_IR_SCHEMA_VERSION` (`crates/slicer-ir/src/slice_ir.rs`, currently `4.10.0`) takes a minor bump for the additive field. Re-derive the current value at implementation time.

Commit (`Blackboard`, `crates/slicer-runtime/src/blackboard.rs`): clone the committed `Vec<SliceIR>`, apply the updates, call `replace_slice_ir`. `replace_slice_ir` already asserts no Tier-2 slot has been written.

- **After a `PrePass::SliceTransform` commit:** set `region.infill_areas = region.polygons.clone()` for every updated region, and for no other region.
- **After a `PrePass::SlicePostProcess` commit:** first take the **pre-commit** per-object layer unions of `top_solid_fill`, `bottom_solid_fill`, `bridge_areas`, `internal_solid_fill`, then re-clip each onto every updated sibling region's new `polygons`, then set `infill_areas = polygons`. Mirror the re-clip in `execute_paint_segmentation` (`crates/slicer-core/src/algos/paint_segmentation/mod.rs`), which already redistributes those buckets across sibling regions. Read that function before writing a second implementation, and extract the shared piece if it is separable. `sparse_infill_area` is not preserved by this step: it is derived later in Tier 2 from `infill_areas` and the buckets, and AC-6 pins that.

### D3. Relocating `classify_unsupported_bridge_areas` (the one default-output risk)

Today `classify_unsupported_bridge_areas` reads the object's **raw, pre-closing** cross-sections, current and previous (`PrepassSliceCache::raw_polygons` / `prev_raw_polygons`, built by `batch_slice_objects_by_layer` in `crates/slicer-core/src/algos/prepass_slice.rs` and passed in by `crates/slicer-runtime/src/builtins/prepass_slice_producer.rs`), clipped to `region.infill_areas`. `PrePass::ShellClassification` (`commit_shell_classification_builtin` in `crates/slicer-runtime/src/slice_postprocess_prepass.rs`) only has `SliceIR`, which holds post-closing `region.polygons`. A faithful relocation cannot read "raw" any more, because after a `SliceTransform` module runs there is no raw cross-section left to read.

Canonical `PrintObject::detect_surfaces_type` (`PrintObject.cpp`) diffs `layerm->slices` of the current layer against `lower_layer->lslices`, both produced by the slicer *after* `slice_closing_radius` is applied (`PrintObjectSlice.cpp`, `params_base.closing_radius`, consumed in `make_expolygons` in `TriangleMeshSlicer.cpp`), then opens the result by `layerm->flow(frExternalPerimeter).scaled_width() / 10`. `lower_layer->lslices` is the layer's *union* of regions and, on a compensated layer, is the un-compensated footprint. So the canonical inputs are the post-closing slices and the lower layer's reference footprint, which is what the relocated classifier can read.

Rule: after relocation the classifier reads, per object and layer, the union of `region.polygons` for the current layer and the reference footprint of the previous layer (D2), and clips to `region.infill_areas` as today. Step 4 **measures** the delta against the pre-change classifier before the move is merged:

- If `bridge_areas`, `is_bridge` and `bridge_orientation_deg` are identical on every default-config fixture, the move is invariant and no baseline changes.
- If they differ (expected only where `slice_closing_radius > 0` changes a lower-layer edge), the change is in canonical's direction. It is not a regression to be hidden. Record the per-fixture delta, confirm the direction against the installed `orca-slicer.exe` per Authoring Rule 8, and update self-captured baselines to the canonical-correct output (AGENTS.md §Test Discipline). Never weaken the relocated implementation to reproduce the old raw-input output. If the installed binary and the oracle source disagree, record both and file a ticket.

The `PrepassSliceCache` raw-polygon plumbing, and the `external_perimeter_width_mm` resolution that `classify_unsupported_bridge_areas` takes, move with it: `resolve_external_perimeter_width_mm` is already callable from the shell-classification side through `RegionMapIR::config_for`. `update_external_bridge_orientation` already runs in `commit_shell_classification_builtin` and is unchanged.

### D4. Scheduler: self-cycle exemption and soft ordering

`IrWriteRead` edges are built in three places that must agree: `build_intra_stage_dag` and `build_global_dag` (`crates/slicer-scheduler/src/dag.rs`), and `compute_serial_edges_for_stage` (`crates/slicer-scheduler/src/instrumentation.rs`). `build_intra_stage_dag` already has the precedent: for `is_postpass_filter_stage` it emits one directed chain edge instead of a mutual pair, core ids first (`starts_with("com.core.")`), then lexical.

- On `PrePass::SliceTransform` and `PrePass::SlicePostProcess`, where *both* modules read and write the shared `SliceIR` path, suppress the bidirectional `IrWriteRead` self-cycle between that pair: do **not** emit a priority-ordered `IrWriteRead` edge before soft/explicit edges are resolved (otherwise a transitive chain `A → B → C` with `C.priority < A.priority` gets a spurious `C → A` back-edge and deadlocks `validate_cycles`). Instead, either omit synthetic `IrWriteRead` edges between mutual read-modify-write pairs on those two stages (letting `requires`/`after`/`before` edges plus `topological_sort`'s `(priority, module id)` tie-break determine the deterministic serial order) or orient the chain *after* sorting by `requires`/`after`/`before` edges. Generalise the existing `is_postpass_filter_stage` branch into a named predicate rather than adding a second hard-coded stage list, and apply the same rule consistently in all three builders (`build_intra_stage_dag`, `build_global_dag`, `compute_serial_edges_for_stage`).
- Manifest keys follow the existing kebab-case convention of `compatibility.requires` and `compatibility.min-host-version`: `compatibility.after` and `compatibility.before` (string arrays, default empty), and `module.priority` (unsigned integer). Parse beside `requires_modules` in `crates/slicer-scheduler/src/manifest.rs` and carry them on `LoadedModule` and the execution-plan binding next to `requires_modules`.
- `after` / `before` naming a module that is not loaded is ignored without error or warning above `Info`. When the named module *is* loaded, the edge is added and the stage is still cycle-checked by `validate_cycles`. A named module on a *different* stage is ignored with an `Info` diagnostic, because soft ordering is intra-stage only.
- `priority`: core modules (`com.core.` prefix, the existing precedent) must be `< COMMUNITY_PRIORITY_FLOOR` and community modules `>= COMMUNITY_PRIORITY_FLOOR` (`crates/slicer-schema/src/lib.rs`, `1000`). A violation is rejected at manifest load with the same `LoadErrorKind` family that rejects a below-floor region-split priority (`CommunityPriorityBelowFloor`, `CorePriorityMismatch`). Re-derive those names at Step 0; reuse them if their message text fits, otherwise add the narrowest new kind. Default when absent: core `0`, community `COMMUNITY_PRIORITY_FLOOR`.
- Tie-break: `topological_sort` in `crates/slicer-scheduler/src/topology.rs` drains `BTreeSet<ModuleId>` in lexical order, and `crates/slicer-scheduler/src/validation.rs` carries a second private `topological_sort`. Make both order the ready set by `(priority, module id)`. Priority is a *tie-breaker among modules with no edge between them*; it never overrides an edge. If both functions can share one implementation, merge them, because two sorts that can disagree is a standing hazard.
- The existing property tests pin the relation table (`crates/slicer-scheduler/tests/common/property_scheduler_dag.rs`, `crates/slicer-scheduler/tests/common/property_scheduler_contracts/plan_controls.rs`). Update their oracle deliberately for the two stages and keep every other stage's expectation byte-identical.

### D5. Retiring `Layer::SlicePostProcess`

No production module declares it, so retirement is mechanical but wide. Enumerate from the tree at Step 0 with `rg -n 'SlicePostProcess|slice-postprocess|slice_postprocess' --glob '!docs/**' --glob '!target/**'` and handle each hit class: `STAGES` / `VALID_STAGES` rows; `Layer::SlicePostProcess` in `STAGE_ORDER` and its neighbours in `execution_plan.rs`; `LayerStageCommit::SlicePostProcess` and the "nine `world-layer` stages" meta-test in `crates/slicer-ir/src/stage_io.rs` (it becomes eight); the executor arms in `crates/slicer-runtime/src/layer_executor.rs` (`apply`, the capture table, the audit exclusion); `slicer-wasm-host` dispatch, `host.rs` bindings and marshalling; `slicer-macros` glue and `build.rs`; SDK builders, views, traits and `native.rs`; `crates/pnp-cli/src/module_new.rs` and `crates/pnp-cli/src/visual_debug.rs`; the `slice-postprocess-builder` resource in `ir-types.wit`; the `layer-preparation` world list; the `dispatch-layer-slice-postprocess-guest` test guest; `crates/slicer-runtime/benches/wasm_modules.rs`; and docs. The layer-preparation enumerations that filter `tier_id == TIER_LAYER && !wit_package.is_empty()` shrink by one row, and any test that pins their count must change in the same step.

**Naming hazard.** `crates/slicer-runtime/src/slice_postprocess.rs` is the retained *paint-annotation* shim (`SlicePostProcessPaintAnnotation*` types, re-exported by `crates/slicer-runtime/src/lib.rs`, which also emits a legacy `"Layer::SlicePostProcess"` progress-event stage tag). It is **not** the Tier-2 seam and is not deleted by this packet. `crates/slicer-runtime/src/slice_postprocess_prepass.rs` holds `commit_shell_classification_builtin`. Do not delete or rename either on the strength of their names.

The existing SDK method for the retired stage is `run_slice_postprocess`. The new stages must not reuse that name for a different signature, and `stage_by_method` (`crates/slicer-schema/src/lib.rs`) must stay unambiguous. Pick two distinct method names (for example `run_slice_transform` and `run_prepass_slice_postprocess`) over one shared WIT world, and confirm in Step 0 that no test requires one `wit_package` per `STAGES` row.

### D6. WIT contract (`slicer:prepass-slice-postprocess@1.0.0`)

Model it on `crates/slicer-schema/wit/deps/prepass-seam-planning/prepass-seam-planning.wit`: a `*-types` interface, a `slice-postprocess` interface exporting `run`, and a `slice-postprocess-module` world importing `slicer:common/host-services`, `slicer:common/profiling`, `slicer:config/config-types`, `slicer:ir-handles/ir-handles@1.0.0` and `slicer:prepass-types/prepass-types`. `run` takes the mesh object views, `layer-plan-view`, a whole-print view, an output builder, and `config-view`.

- The **view** returns, per `(layer, object, region, variant-chain)`: `z`, `polygons`, `infill-areas`, `uncompensated-polygons: option<…>`, plus the layer's index. Whole-print means the module may read any layer. This is what conical overhang and interlocking need.
- The **output builder** has `set-polygons`, `set-uncompensated-polygons`, and `set-path-z`, each keyed by a region key and each returning `result<_, string>` like the retired `slice-postprocess-builder`.
- The package is new at `1.0.0`. Both stage ids use the one package and one world; the manifest `stage` field selects the placement. Re-derive at Step 0 how `qualified_export_for_stage_id` resolves two stage ids to one package.
- Native integrated dispatch must match the WASM path (`crates/slicer-sdk/src/native.rs` `NativeStageEntry`, the `NativePrepassResponse` shape in `crates/slicer-macros/src/lib.rs`), because core modules run native in the integrated edition and the parity suites compare the two.

### D7. `STAGE_ORDER` reconciliation

The authoritative PrePass order (ADR-0077 Decision 7): `MeshAnalysis` → `LayerPlanning` → `RegionMapping` → `Slice` → `SliceTransform` → `OverhangAnnotation` → `ShellClassification` → `PaintSegmentation` → `SupportAnalysis` → `SupportGeometry` → `SeamPlanning` → `SlicePostProcess` → `Layer::*`.

Consequences to check in Step 5, not assume:

- `stage_order_index` drives cross-stage legality, unfulfilled-reads and dead-write validation. Moving `SeamPlanning` and `PaintSegmentation` changes which writer/reader pairs are legal. Run the scheduler suites and list every behavioural difference. A newly illegal pairing in a shipped core manifest is a finding to fix in the manifest, not a reason to keep the stale order.
- `Layer::PaintRegionAnnotation` stays where it is, directly after `PrePass::SlicePostProcess`'s position in the Tier-2 list once `Layer::SlicePostProcess` is removed.
- Fix the stale comment in `execute_prepass_with_builtins_configured_instr_collecting` that cites `docs/04_host_scheduler.md:111-119`, and any test or doc that mirrors the old order (`crates/pnp-cli/tests/visual_debug_typed_tap_capture_tdd.rs` mirrors `STAGE_ORDER`'s `Layer::*` slice; `crates/slicer-scheduler/tests/stage_order_tdd.rs` and `crates/slicer-scheduler/tests/unit/execution_plan_tdd.rs` pin positions).

### D8. Un-EFC readers

When a region carries `uncompensated_polygons`, the three consumers read the object's reference footprint (D2) where canonical reads `lslices`, and fall back to `region.polygons` otherwise.

- `PrePass::OverhangAnnotation`: `crates/slicer-runtime/src/builtins/overhang_annotation_producer.rs` currently flattens `region.polygons` into a single `layer_footprints` series passed to `annotate_overhangs`. Canonical `PrintObject::detect_overhangs_for_lift` (`PrintObject.cpp`) diffs `layer.lslices` against `lower_layer.lslices` (both reference footprints), so feeding `SliceIR::object_reference_footprint` into `layer_footprints` matches canonical directly.
- `PrePass::ShellClassification` Pass 1 and the relocated bridge classifier: `commit_shell_classification_builtin`. Canonical `PrintObject::detect_surfaces_type` diffs the current layer's printable `layerm->slices` (`region.polygons`) against `lower_layer->lslices` (`object_reference_footprint` of the previous layer).
- `PrePass::SupportAnalysis`: `crates/slicer-runtime/src/builtins/support_analysis_producer.rs` (lower-layer contact diff against `object_reference_footprint`, while current-layer `model_occupancy` and printable polygons still read `region.polygons`). Because `PrePass::PaintSegmentation` runs between `SliceTransform` and `SupportAnalysis`, `uncompensated_polygons` must survive `PaintSegmentation` (D2).

## OrcaSlicer references

Read `OrcaSlicerDocumented/` (`D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`, a sibling checkout outside the workspace; use the shell, not the workspace grep tool) before coding. Cite by file and function only. Every name below was confirmed present in that tree while authoring.

- `src/libslic3r/PrintObjectSlice.cpp` `PrintObject::slice_volumes`: the coupled XY-contour/hole + elephant-foot compensation loop, the `lslices_elfoot_uncompensated` vector (sized by `elefant_foot_compensation_layers`, only when `elefant_foot_compensation > 0` and `raft_layers == 0`), the `chain_points` reorder, and the final `m_layers[i]->lslices = …` store. This is the oracle for D2.
- `src/libslic3r/PrintObjectSlice.cpp` `PrintObject::apply_conical_overhang`: ordering reference only (runs before the compensation loop).
- `src/libslic3r/PrintObject.cpp` `PrintObject::detect_surfaces_type`: oracle for D3. Read the `bottom_is_fully_supported` / `surface_type_bottom_other` logic, the `offset = flow(frExternalPerimeter).scaled_width() / 10` opening, and the `diff_ex(layerm_slices_surfaces, lower_layer->lslices, ApplySafetyOffset::Yes)` bottom computation.
- `src/libslic3r/PrintObject.cpp` `PrintObject::_transform_hole_to_polyholes`: ordering reference only (runs after EFC and updates both `layerm->slices` and `layer->lslices`).
- `src/libslic3r/Feature/Interlocking/InterlockingGenerator.cpp` `InterlockingGenerator::generate_interlocking_structure`: ordering reference only for `PrePass::SlicePostProcess`.

## Acceptance criteria

Test file names are proposals. A new file under an aggregated binary needs its `mod` line (README gotcha 4).

- **AC-1** The stage tables agree. `STAGES` and `VALID_STAGES` contain `PrePass::SliceTransform` and `PrePass::SlicePostProcess`, both resolving through `package_for_stage_id` to `slicer:prepass-slice-postprocess@1.0.0` (and `qualified_export_for_stage_id` to `slicer:prepass-slice-postprocess/slice-postprocess@1.0.0#run`), and contain no `Layer::SlicePostProcess`. `LayerStageCommit::stage_id` covers eight `world-layer` stages. `cargo test -p slicer-schema`, `cargo test -p slicer-ir` and `cargo test -p slicer-scheduler --test scheduler_contract -- stage_list_consistency`. The "nine `world-layer` stages" property is pinned by a meta-test whose name Step 0 re-derives (`rg -n 'stage_id\(\)' crates/slicer-ir`); it and the nine-per-layer-stage comments in `crates/slicer-runtime/tests/executor/layer_executor_tdd.rs` move to eight in the same step
- **AC-2** Module-by-module commit is observable. Two guest modules on `PrePass::SliceTransform`, the first replacing a region's polygons with a known square and the second recording the polygons it read, yield a second-module read equal to the first module's output, and the committed `SliceIR` equals the second module's write. The same holds on `PrePass::SlicePostProcess`. `cargo test -p slicer-runtime --test executor -- slice_postprocess_prepass_multi_module`
- **AC-3** Placement is correct. With a `SliceTransform` module that shrinks every polygon by a known amount, `PrePass::OverhangAnnotation`, `PrePass::ShellClassification` and `PrePass::SupportAnalysis` read the shrunk geometry. With a `SlicePostProcess` module that enlarges a region, `Layer::Perimeters` reads the enlarged geometry and no earlier stage did. The test asserts the observed order of stage entries from the instrumentation stream, not only the geometry. `cargo test -p slicer-runtime --test executor -- slice_transform_placement`
- **AC-4** `PrePass::SliceTransform` commit keeps `infill_areas` consistent. After a module changes `polygons`, `infill_areas == polygons` for every updated region, and a region the module did not touch is byte-identical. `cargo test -p slicer-runtime --test executor -- slice_transform_syncs_infill_areas`
- **AC-5** `PrePass::SlicePostProcess` commit re-clips fill buckets. Two sibling regions share a layer with `top_solid_fill`, `bottom_solid_fill`, `bridge_areas` and `internal_solid_fill` populated. A module moves a strip of area from region A to region B. Afterwards each bucket's area inside B's new `polygons` is the pre-commit bucket area intersected with B's new polygons (hand-computed from the strip dimensions), A's buckets lose exactly the strip, no bucket polygon lies outside its region's `polygons`, and `infill_areas == polygons`. `cargo test -p slicer-runtime --test executor -- slice_postprocess_fill_bucket_reclip`
- **AC-6** Negative control for AC-5. The same strip move with the re-clip step bypassed leaves a bucket polygon outside its region's `polygons`, so the AC-5 containment assertion fails. The test drives the real commit with a test-only toggle that skips re-clip and asserts the AC-5 invariant *is violated*. `cargo test -p slicer-runtime --test executor -- slice_postprocess_reclip_negative_control`
- **AC-7** Two core-style modules on `PrePass::SliceTransform` that both read and write `SliceIR` schedule without `CyclicDependency`, in `(priority, module id)` order, and the order is identical across 1, 8 and 64 permutations of manifest load order. `cargo test -p slicer-scheduler --test scheduler_unit -- slice_mutator_self_cycle_exemption`
- **AC-8** `after` / `before` / `priority`. (a) Module B declaring `after = ["A"]` runs after A whatever their ids and priorities, including a transitive chain (`B after A`, `C after B` with `C.priority < A.priority` schedules `A → B → C` with no spurious `IrWriteRead` cycle). (b) `after = ["not.loaded"]` is ignored with no error. (c) `after` on a *loaded* module that closes a cycle (`A after B`, `B after A`) fails with `SchedulerError::CyclicDependency`. (d) With no edge between them, a lower `priority` runs first, and equal priorities fall back to module id. (e) A core id with `priority >= 1000` and a community id with `priority < 1000` are each rejected at manifest load. `cargo test -p slicer-scheduler --test scheduler_contract -- soft_ordering` and `cargo test -p slicer-scheduler --test scheduler_unit -- priority_tie_break`
- **AC-8b** `path_z_updates` is carried, not silently dropped. A module that calls the builder's `set-path-z` produces a `PrepassStageOutput::SlicePostProcess` whose `path_z_updates` equals the call arguments through the WIT builder, the SDK builder and the output variant, and the commit validates the region/polygon/vertex indices and rejects a non-empty value with the typed non-fatal diagnostic (D2). `cargo test -p slicer-runtime --test executor -- slice_postprocess_path_z_carriage` and `cargo test -p slicer-sdk --features test -- slice_postprocess_builder`
- **AC-9** The exemption is scoped. A write/read pair on `PrePass::SupportGeometry` (or any stage other than the two named and the two PostPass filter stages) that shares a path still produces the mutual `IrWriteRead` edges and still fails `validate_cycles`. `cargo test -p slicer-scheduler --test scheduler_unit -- self_cycle_exemption_is_stage_scoped`
- **AC-10** The un-EFC footprint isolates correctly (including across `PrePass::PaintSegmentation`). A two-layer fixture where layer 0's region has `polygons` shrunk by 0.2 mm and `uncompensated_polygons = Some(original)` and layer 1's polygons equal the original: with the footprint present, `PrePass::OverhangAnnotation` flags no overhang, `PrePass::ShellClassification` classifies no bridge, and `PrePass::SupportAnalysis` (both with and without a `PrePass::PaintSegmentation` split on layer 0) finds no candidate on layer 1's lip. With `uncompensated_polygons = None` on the same fixture, all three flag the 0.2 mm rim. Both arms assert on the reader outputs. `cargo test -p slicer-runtime --test executor -- uncompensated_footprint_readers`
- **AC-11** Bridges are computed once, after the transform. With a `SliceTransform` module that removes an area under layer 1, `region.bridge_areas` on layer 1 reflects the *transformed* layer 0 (hand-computed `current − (lower ⊕ 1 unit)` then opened by `0.1 × external-perimeter width`). `PrePass::Slice` alone writes `is_bridge == false` and empty `bridge_areas` on every region. `cargo test -p slicer-runtime --test executor -- bridge_classification_after_slice_transform` and `cargo test -p slicer-core --features host-algos --test algo_prepass_slice_tdd -- slice_leaves_bridges_unclassified`
- **AC-12** Default-slice invariance. With no slice-mutating module loaded, the committed `Vec<SliceIR>` for `resources/calicat.stl` and `resources/cube_4color.3mf` at default config is unchanged for every field except `bridge_areas`, `is_bridge`, `bridge_orientation_deg`, and those match the pre-change values exactly when `slice_closing_radius == 0`. For `slice_closing_radius > 0` the Step 3 measurement and canonical confirmation govern (D3); the delta table is pasted into the closure record. The existing `slice_closing_radius` coverage stays green (`crates/slicer-core/tests/algo_prepass_slice_tdd.rs`, `crates/slicer-runtime/tests/e2e/slicing_precision_integration_tdd.rs`); no `slicing_mode` test exists yet (ticket 223), so this packet adds none. `cargo test -p slicer-core --features host-algos --test algo_prepass_slice_tdd` and `cargo test -p slicer-runtime --test e2e -- slicing_precision`
- **AC-13** Un-mutated output stays byte-identical. A full slice of `resources/calicat.stl` at default config produces G-code whose SHA-256 equals the pre-change build's (same binary flags, same `CARGO_TARGET_DIR`, recorded `git rev-parse HEAD`, README gotcha 9), *or* differs only in lines traceable to a D3-recorded canonical-direction bridge delta. `cargo run --bin pnp_cli --release -- slice --input resources/calicat.stl --output <out>` run before and after, compared in the closure record
- **AC-14** `STAGE_ORDER` equals the real order. The test records the sequence of `on_stage_start` events for a full prepass over a fixture with one module on every module-targetable PrePass stage and asserts it equals the filtered `STAGE_ORDER` PrePass prefix, with `PrePass::SliceTransform` between `PrePass::Slice` and `PrePass::OverhangAnnotation` and `PrePass::SlicePostProcess` last. `cargo test -p slicer-scheduler --test stage_order_tdd` and `cargo test -p slicer-runtime --test executor -- prepass_stage_order_matches_stage_order`
- **AC-N1** A module manifest declaring `stage = "Layer::SlicePostProcess"` is rejected by `validate_stage_ids` with `SchedulerError::UnknownStage` (`crates/slicer-scheduler/src/validation.rs`; the stage is retired, not aliased). `cargo test -p slicer-scheduler --lib -- retired_layer_slice_postprocess_is_unknown_stage`
- **AC-N2** A `PrePass::SlicePostProcess` module that writes a polygon update for a region key absent from the committed `SliceIR` fails the commit with a typed error naming the key, and leaves the blackboard's `SliceIR` unchanged. `cargo test -p slicer-runtime --test executor -- slice_postprocess_unknown_region_key_is_rejected`
- **AC-N3** The schema bump is recorded and old documents still decode. `CURRENT_SLICE_IR_SCHEMA_VERSION` is the next minor above its pre-change value (the pin `schema_version_is_current` in `crates/slicer-ir/tests/material_boundary_widening_tdd.rs` and its comment chain are updated in the same step, as every earlier SliceIR minor did), and a `serde_json` `SlicedRegion` document lacking `uncompensated_polygons` deserialises with `None`. `#[serde(default)]` does not rescue positional formats, so Step 0 also re-derives whether any frozen postcard fixture pins `SliceIR`/`SlicedRegion` and, if one does, leaves it untouched and adds a legacy decoder as `region_map_versioned_decode_tdd.rs` does for `RegionMapIR`. `cargo test -p slicer-ir`
- **AC-N4** WASM and native dispatch agree. The same `SliceTransform` module run through the WASM leg and the native leg commits identical `SliceIR`. `cargo test -p slicer-runtime --test contract -- native_dispatch_parity_seam_tdd::slice_postprocess_prepass_parity`

## Verification

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-fmt`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality --report`
- `cargo test -p slicer-schema 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-ir 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-scheduler 2>&1 | tee target/test-output.log` (and `cargo test -p slicer-scheduler --features property_testing --test property_scheduler --test property_scheduler_contracts 2>&1 | tee target/test-output.log`)
- `cargo test -p slicer-core --features host-algos --no-fail-fast 2>&1 | tee target/test-output.log` (the bare `-p slicer-core` form silently drops the arachne suite; AGENTS.md §Test Discipline)
- `cargo test -p slicer-sdk --features test 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-macros 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-wasm-host --test contract 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test unit --test contract --test executor --test integration 2>&1 | tee target/test-output.log` (run `--test e2e` last; reconcile binary counts against a later `--workspace` run per AGENTS.md)
- `cargo test -p pnp-cli 2>&1 | tee target/test-output.log`
- `cargo xtask gen-config-docs --check`
- `cargo xtask build-guests --check` (judge by exit code; rebuild with `cargo xtask build-guests` after any WIT, SDK, macro or guest change, then re-verify exit `0`)
- Closure gate, only after every narrow command above is green: `cargo xtask test --summary --workspace`

## Docs impact

- `docs/01_system_architecture.md`, `docs/04_host_scheduler.md`: the reconciled PrePass order, the two new stages, the Tier-2 retirement, soft ordering. Check: `rg -q 'PrePass::SliceTransform' docs/01_system_architecture.md docs/04_host_scheduler.md && ! rg -q 'Layer::SlicePostProcess' docs/04_host_scheduler.md`
- `docs/02_ir_schemas.md`: `SlicedRegion.uncompensated_polygons`, the schema minor bump, the removal of `LayerStageCommit::SlicePostProcess`, and `PrepassStageOutput::SlicePostProcess`. Check: `rg -q 'uncompensated_polygons' docs/02_ir_schemas.md`
- `docs/03_wit_and_manifest.md`: the new WIT package, `compatibility.after` / `compatibility.before` / `module.priority`, `VALID_STAGES`. Check: `rg -q 'prepass-slice-postprocess' docs/03_wit_and_manifest.md && rg -q 'compatibility.after|priority' docs/03_wit_and_manifest.md`
- `docs/05_module_sdk.md`: the new SDK method(s) and builder. Check: `rg -q 'slice_transform|prepass_slice_postprocess' docs/05_module_sdk.md`
- `docs/17_agent_debugging.md` and `docs/19_visual_debug.md`: the new stage ids as taps and diagnosis entry points. Check: `rg -q 'SliceTransform' docs/19_visual_debug.md`
- `crates/slicer-schema/wit/README.md`: remove the retired package, add the new one.
- `docs/adr/0077-prepass-slice-postprocess-seams-and-multi-mutator-ordering.md`: change `Status` from "Not yet implemented" to cite this packet, and append one line to Decision 4 recording that the footprint is carried on `SlicedRegion.uncompensated_polygons` (D2). Check: `rg -q 'orca-feature-gaps_60_prepass-slice-postprocess-seams' docs/adr/0077-*.md`
- `docs/specs/orca-feature-gap/map.md`: Notes entry "PrePass slice-mutating module seams" loses its "platform implementation queued" wording once implemented (ledger fact, edit at closure).

## Open questions

None blocking authoring. Two facts are deliberately measured at implementation time because they require running the pipeline/validation against the edited tree: the default-fixture bridge delta (D3, Step 4) and the cross-stage legality fallout of the new `STAGE_ORDER` (D7, Step 5). Each has a stated decision rule, so neither is a deferral.

## Deviations

None recorded.
