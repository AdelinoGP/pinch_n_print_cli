# 225 — Author packet: PrePass slice-postprocess seams, multi-mutator soft ordering, bridge relocation, and `STAGE_ORDER` reconciliation

Type: task
Status: resolved
Assignee: wayfinder session — claimed and resolved 2026-12-06
Blocked by: —
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`.
Map: ../map.md

## Question

Graduated from [148 — Rule the home of the slice-mutating passes](./148-rule-slice-mutating-pass-home.md) (implementing [ADR-0077](../../../adr/0077-prepass-slice-postprocess-seams-and-multi-mutator-ordering.md)) and absorbing the map's `STAGE_ORDER` vs `run_prepass` fog patch. Gates [217 — Re-author shell-classification prepass and slice compensation (packets 45, 48(b), 43, 49+51, 50)](./217-reauthor-shell-prepass-and-slice-compensation.md) and [218 — Re-author interlocking beams (packet 52)](./218-reauthor-interlocking-beams.md).

Author one cohesive platform-seam two-file spec packet covering all five ADR-0077 deliverables:

1. **Two PrePass module seams & Tier-2 retirement.**
   - Retire Tier-2 `Layer::SlicePostProcess` (`slicer:layer-slice-postprocess@1.0.0`, `LayerStageCommit::SlicePostProcess`, its merge arm in `crates/slicer-runtime/src/layer_executor.rs`, and `dispatch-layer-slice-postprocess-guest`).
   - Add whole-print PrePass WIT package `slicer:prepass-slice-postprocess@1.0.0`, `PrepassStageOutput::SlicePostProcess` (carrying per-layer/per-region `polygon_updates`, `path_z_updates`, and optional un-EFC reference footprint updates), and two module-targetable PrePass stages:
     - `PrePass::SliceTransform` (immediately after `PrePass::Slice`, before `PrePass::OverhangAnnotation`), executing module-by-module and committing via `Blackboard::replace_slice_ir` with `region.infill_areas` synchronized to `region.polygons`.
     - `PrePass::SlicePostProcess` (final step of PrePass, after `PrePass::SeamPlanning` / `PrePass::SupportGeometry`, before Tier-2 `Layer::Perimeters`), executing module-by-module and committing via `Blackboard::replace_slice_ir`, syncing `region.infill_areas = region.polygons`, and automatically re-clipping each object's existing layer-union `top_solid_fill`, `bottom_solid_fill`, `bridge_areas`, and `internal_solid_fill` onto every updated sibling region's new `polygons` (mirroring `execute_paint_segmentation` in `crates/slicer-core/src/algos/paint_segmentation/mod.rs`).
   - Update `VALID_STAGES` (`crates/slicer-schema/src/lib.rs`), `HOST_ONLY_STAGES` (`crates/slicer-scheduler/tests/contract/stage_list_consistency_tdd.rs`), visual-debug taps, and replacement test guest(s) exercising multi-module composition on both stages.
2. **Scheduler multi-mutator soft ordering.**
   - In `crates/slicer-scheduler/src/dag.rs`, exempt same-stage read-modify-write pipelines targeting `SliceIR.regions.polygons` on `PrePass::SliceTransform` and `PrePass::SlicePostProcess` from bidirectional `EdgeReason::IrWriteRead` self-cycles.
   - In `crates/slicer-scheduler/src/{manifest.rs,dag.rs,topology.rs,validation.rs}`, add optional manifest soft-ordering hints (`after` / `before` module-id lists ignored without error when the named module is absent, still cycle-checked when present) plus an integer `priority` tie-breaker matching `COMMUNITY_PRIORITY_FLOOR` (`core < 1000`, `community >= 1000`, deterministic module-id tie-break).
3. **Relocate `classify_unsupported_bridge_areas` to `PrePass::ShellClassification`.**
   - Move `classify_unsupported_bridge_areas` out of `PrePass::Slice` (`crates/slicer-core/src/algos/prepass_slice.rs`) into `PrePass::ShellClassification` (`crates/slicer-runtime/src/slice_postprocess_prepass.rs`) so unsupported-bottom bridges are computed once from post-`PrePass::SliceTransform` slices, matching canonical `PrintObject::detect_surfaces_type` (`PrintObject.cpp`). Verify `slicing_mode` (ticket [223](./223-direct-bed-mesh-placeholders-and-slicing-mode.md)) and existing bridge tests remain intact.
4. **Canonical un-EFC reference footprint (`lslices_elfoot_uncompensated`).**
   - Add an optional un-EFC reference footprint on `SliceIR` (populated only on elephant-foot-compensated layers, `None` with zero overhead otherwise; readable and updatable through `slicer:prepass-slice-postprocess@1.0.0` so `com.core.slice-compensation` populates it and `com.core.polyhole` updates both printable polygons and the reference footprint).
   - Wire `PrePass::OverhangAnnotation` (`crates/slicer-runtime/src/builtins/overhang_annotation_producer.rs`), `PrePass::ShellClassification` (Pass 1 + `classify_unsupported_bridge_areas`), and `PrePass::SupportAnalysis` (`crates/slicer-runtime/src/builtins/support_analysis_producer.rs`) to read the un-EFC reference footprint when present and fall back to `region.polygons` when `None`.
5. **Reconcile `STAGE_ORDER` with `run_prepass` and update canonical docs.**
   - Make `STAGE_ORDER` (`crates/slicer-scheduler/src/execution_plan.rs`) match `run_prepass` (`crates/slicer-runtime/src/prepass.rs`) as the single ordering source of truth:
     `PrePass::MeshAnalysis` → `PrePass::LayerPlanning` → `PrePass::RegionMapping` → `PrePass::Slice` → `PrePass::SliceTransform` → `PrePass::OverhangAnnotation` → `PrePass::ShellClassification` → `PrePass::PaintSegmentation` → `PrePass::SupportAnalysis` → `PrePass::SupportGeometry` → `PrePass::SeamPlanning` → `PrePass::SlicePostProcess` → Tier 2 (`Layer::*`).
   - Update `docs/01_system_architecture.md`, `docs/02_ir_schemas.md`, `docs/03_wit_and_manifest.md`, and `docs/04_host_scheduler.md` to reflect ADR-0077 and the reconciled `STAGE_ORDER`.

Note: because this is a platform-seam packet (zero new OrcaSlicer config keys), Rule 8's live differential applies to default-slice invariance (zero regression against existing slices when no slice-mutating modules are active) and unit/contract tests verifying multi-mutator ordering, un-EFC reference footprint isolation, bridge recomputation after mutation, and fill-bucket re-clipping on `PrePass::SlicePostProcess`.

## Answer

**Packet authored: `orca-feature-gaps_60_prepass-slice-postprocess-seams` (`status: draft`, 2026-12-06).**

Two-file packet at `docs/spec_packets/orca-feature-gaps_60_prepass-slice-postprocess-seams/` (`packet.spec.md` + `implementation-plan.md`; 9 ordered steps, 0–8; 15 positive and 4 negative ACs). It implements all five ADR-0077 deliverables. Zero config keys are declared. The packet number was the next free `orca-feature-gaps_<NN>` at authoring time (re-derive before citing it as free).

Claim-time grounding against the tree corrected this ticket's wording in five places. Each changes what the implementer touches.

- **`run_prepass` is not a function.** The prepass is driven by `execute_prepass_with_builtins_configured_instr_collecting` (built-ins inline via `run_builtin_stage`) plus `execute_prepass_with_instrumentation_collecting` (module stages), split into *early* and *late* batches by `stage_requires_region_map`. `PrePass::SliceTransform` must run *inside* the built-in sequence (after the `PrePass::Slice` built-in), so neither batch can host it. The packet extracts a single-stage runner and excludes both new stages from the partition (D1).
- **The real disagreement with `STAGE_ORDER` is `SeamPlanning` and `PaintSegmentation` only**, and `stage_order_index` feeds cross-stage legality, unfulfilled-reads and dead-write validation, so the stale order is a validation hazard and not only a docs one (D7).
- **The un-EFC footprint goes on `SlicedRegion`, not `SliceIR`.** `SliceIR` has 323 struct literals across 123 files with no `..`; `SlicedRegion` is already a watched type with `..` in test literals. Semantics are unchanged: `None` except on compensated layers. The packet appends a one-line amendment to ADR-0077 Decision 4 at closure (D2).
- **Bridge relocation is not a pure move.** `classify_unsupported_bridge_areas` reads the object's *raw, pre-closing* cross-sections through `PrepassSliceCache`, and the committed `SliceIR` holds post-closing polygons. Canonical `PrintObject::detect_surfaces_type` diffs `layerm->slices` against `lower_layer->lslices`, both post-closing. The packet makes Step 4 *measure* the default-fixture delta first and sets the rule: invariant means merge; a delta must be shown to move toward installed Orca (Rule 8 table) and baselines update to canonical-correct output, never weakening the relocated classifier (D3).
- **Retirement is wide** (72 files outside `docs/` match `SlicePostProcess|slice-postprocess|slice_postprocess`, measured at authoring, tests included; they span schema, IR, SDK, macros, wasm-host, runtime, pnp-cli, a test guest and a bench), and the "nine `world-layer` stages" meta-test and layer-preparation enumerations pin counts that drop by one (D5). `crates/slicer-runtime/src/slice_postprocess.rs` is the retained paint-annotation shim and must not be deleted on the strength of its name.

Two facts are deliberately measured at implementation time because they require running the pipeline/validation against the edited tree: the default-fixture bridge delta (Step 4) and the cross-stage legality fallout of the new `STAGE_ORDER` (Step 5). Each has a stated decision rule, so neither is a deferral. (`path_z_updates` was verified directly against `crates/slicer-runtime/src/layer_executor.rs`: it validates region/polygon/vertex indices and discards `_z`.)

Deferrals named in the packet all carry filed tickets: [217](./217-reauthor-shell-prepass-and-slice-compensation.md), [218](./218-reauthor-interlocking-beams.md), [223](./223-direct-bed-mesh-placeholders-and-slicing-mode.md), [228](./228-author-packet-p93-z-anti-aliasing.md), [231](./231-author-packet-p94-top-surface-expansion.md).

**Verification of the authoring.** Cold preflight audit passed (2026-12-06) after patching 4 design gaps (`uncompensated_polygons` survival through `PrePass::PaintSegmentation`, transitive soft-ordering cycle hazard in the `IrWriteRead` exemption, `classify_unsupported_bridge_areas` placement at the start of `commit_shell_classification_builtin` before `convert_small_sparse_islands`, and `OverhangAnnotation` vs `ShellClassification` un-EFC reader alignment), fixing 2 wrong test paths, AC-1's `package_for_stage_id` vs `qualified_export_for_stage_id` assertion, AC-N4's filter syntax, missing `--features property_testing`, and the full `SlicedRegion` / `bridge_detector_tdd` / `slice_postprocess.rs` / `STAGES.len()` fallout lists. No test, build, or guest check was run (authoring only). Test file names in the ACs are proposals for new tests; the existing ones cited (`stage_order_tdd`, `stage_list_consistency_tdd`, `algo_prepass_slice_tdd`, `bridge_false_site_gating_tdd`, `bridge_detector_tdd`, `slicing_precision_integration_tdd`, `material_boundary_widening_tdd`, `native_dispatch_parity_seam_tdd`) exist on disk.

*Downstream note:* [217](./217-reauthor-shell-prepass-and-slice-compensation.md), [218](./218-reauthor-interlocking-beams.md) and [231](./231-author-packet-p94-top-surface-expansion.md) are unblocked for *authoring*, but the seams they author against exist only once packet `orca-feature-gaps_60_prepass-slice-postprocess-seams` reaches `status: implemented` (off-map `/swarm`), per the ticket 171 precedent.
