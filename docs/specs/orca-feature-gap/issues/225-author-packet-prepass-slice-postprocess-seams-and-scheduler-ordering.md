# 225 — Author packet: PrePass slice-postprocess seams, multi-mutator soft ordering, bridge relocation, and `STAGE_ORDER` reconciliation

Type: task
Status: open
Assignee: —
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
