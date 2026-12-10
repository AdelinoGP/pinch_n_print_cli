# Pinch 'n Print — Canonical Scenario Traces

**What this covers:** the four canonical end-to-end scenario traces — mixed
layer heights with catch-up, paint-heavy multi-material with overlaps,
mid-layer module failure, and planner-consuming tree support.

**Who it's for:** anyone implementing or validating host prepass, per-layer
dispatch, claim resolution, catch-up, or support-planning behavior.

**Prerequisites:** familiarity with the contract docs referenced below
(`02_ir_schemas.md`, `03_wit_and_manifest.md`, `05_module_sdk.md`).

This document is normative for the end-to-end behavior traces used in
architecture reviews and implementation validation.

Term definitions live in the project glossary at `../CONTEXT.md` (concept-level
vocabulary) and in the authoritative contract docs (`docs/02_ir_schemas.md`,
`docs/03_wit_and_manifest.md`, `docs/05_module_sdk.md`) for IR/WIT/SDK names.

---

## Scenario Trace 1 — Mixed Layer Heights + Catch-Up

### Inputs

- Object A: layer height `0.20 mm`, first layer `0.20 mm`, 1 mm tall
- Object B: layer height `0.30 mm`, first layer `0.30 mm`, 1 mm tall
- Shared claim: `claim:sparse-fill`
- Region overrides: none

### Planned global layers

- `Z = [0.20, 0.30, 0.50, 0.60, 0.70, 0.90]`
- Sync at `0.30` and `0.90`: origin = highest first-layer top (`0.30`),
  interval = LCM(0.20, 0.30) = `0.60` (docs/01 "Catch-Up Layer Semantics")

### Execution trace (first sync window)

1. `PrePass::LayerPlanning` marks `0.30` and `0.90` `is_sync_layer`.
2. At global layer `0.20`, Object A has its first layer; Object B is absent.
3. At global layer `0.30` (sync), Object A has no plane of its own, so it emits a
   catch-up layer with `catchup_z_bottom=0.20`, `effective_layer_height=0.10`,
   and restarts its grid there; Object B has its first layer (`0.30`).
4. A prints at `0.50` and `0.70`, B at `0.60`; each object is absent from the
   other's planes.
5. At global layer `0.90` (sync), both objects have a plane of their own; no
   catch-up is needed.
6. `PrePass::PaintSegmentation` projects paint polygons using authoritative global Z list.
7. `PrePass::RegionMapping` resolves one claim holder per active region.

### Expected outcomes

- No claim transitions across layers for same object.
- Catch-up metadata is present only where an object misses a sync plane.
- Each object's credited heights tile its band once (A: 0.2 + 0.1 + 0.2 + 0.2
  + 0.2 = 0.9).
- No per-layer recomputation of layer planning or claim resolution.

Pinned by `scenario_traces_tdd::scenario_1_mixed_heights_real_plan_syncs_with_one_origin_catchup`
(`crates/slicer-runtime/tests/e2e/scenario_traces_tdd.rs`).

---

## Scenario Trace 2 — Paint-Heavy Multi-Material + Overlaps

### Inputs

- Two tools (`T0`, `T1`) with `Material` paint.
- `FuzzySkin=true` on subset of outer perimeter segments.
- Overlapping `SupportEnforcer=true` and `SupportBlocker=true` in one zone.
- Custom semantic: `Custom(com.example.texture/roughness@1)`.

### Execution trace

1. The host loader normalizes sub-facet paint strokes into deterministic whole-triangle assignments at model-load (`split_triangle_strokes` in `crates/slicer-model-io/src/loader.rs`), before PrePass.
2. `PrePass::PaintSegmentation` writes per-variant polygons into `SliceIR` (via `replace_slice_ir` on the blackboard), carrying each semantic's `paint_order` for overlap resolution.
3. `PrePass::PaintSegmentation` writes `SlicedRegion.segment_annotations` (and per-variant geometry) directly into the committed `SliceIR` during prepass; the per-layer `Layer::PaintRegionAnnotation` stage is a reserved boundary whose host built-in is a no-op stub (`run_paint_annotation` in `crates/slicer-runtime/src/layer_executor.rs`).
4. `Layer::Perimeters` maps boundary paint to `WallLoop.feature_flags` and material boundaries.
5. `Layer::PerimetersPostProcess` applies perpendicular XY fuzzy perturbation only where `feature_flags.fuzzy_skin=true`.
6. `Layer::Support` applies support precedence: blocker over enforcer.

### Expected outcomes

- At overlap points, support is blocked (`SupportBlocker` wins).
- Material boundary segments include `WallBoundaryType::MaterialBoundary` where adjacent tool differs.
- Custom paint overlap uses highest `paint_order`; equal-order conflicting values are fatal.

---

## Scenario Trace 3 — Mid-Layer Module Failure

### Inputs

- `com.community.fuzzy-skin` in `Layer::PerimetersPostProcess`. <!-- VERIFY: the in-tree fuzzy-skin module is `com.core.fuzzy-skin`; the `com.community.*` id matches the synthetic module id used in `scenario_traces_tdd.rs`. -->
- Layer `42` contains malformed module output (`feature_flags` cardinality mismatch).

### Execution trace (non-fatal path)

1. Module returns `module-error { fatal=false, code=..., message=... }`.
2. Host emits `module_error` event with `status=non_fatal_error` for layer `42`.
3. Host keeps pre-stage `PerimeterIR` for this module invocation and continues downstream stages.
4. Slice completes with `degraded=true` in `slice_complete` summary.

### Execution trace (fatal path)

1. Module returns `fatal=true` or host contract validation fails.
2. Host emits `module_error` event with `status=fatal_error`.
3. Slice command aborts immediately; no further layer processing.

### Expected outcomes

- Non-fatal failures are never silent.
- Fatal failures never continue execution.
- Frontend can distinguish successful vs degraded vs aborted from emitted events.

---

## Scenario Trace 4 — Planner-Consuming Tree Support

### Inputs

- One overhanging object printed with `enable_support = true`.
- Module set installs both `tree-support-planner` (PrePass) and `tree-support`
  (Layer::Support). `traditional-support` is not installed for this scenario.
- `tree-support.toml` declares `SupportPlanIR` as a manifest read.

### Execution trace

1. `PrePass::MeshAnalysis` populates `SurfaceClassificationIR` (host built-in).
2. `PrePass::LayerPlanning` commits `LayerPlanIR`.
3. `PrePass::SupportGeometry` runs the tree-family planner; the host built-in commits `SupportGeometryIR` first, then the `tree-support-planner` guest emits `SupportPlanIR` via `run-support-geometry`:
   - `detect_overhangs` extracts contact points from overhang/bridge facets and
     `SupportEnforcer` paint regions (drops contacts inside `SupportBlocker`).
   - Top-down propagation (per-layer Prim MST merge-then-move, in
     `modules/core-modules/tree-support-planner/`) produces
     `SupportPlanIR.entries` keyed by `(global_layer_index, object_id, region_id)`.
4. Per-layer rayon tier runs.
5. `Layer::Support` for the `tree-support` module looks up
   `SupportPlanIR.entries` matching the current `(layer, object, region)`:
   - When entries exist: emit their `branch_segments` directly with
     `ExtrusionRole::SupportMaterial`; a missing entry means the demand was
     declined and nothing is emitted for that region (no fallback filler is
     synthesized — see the executed support chain in
     `01_system_architecture.md`).

### Expected outcomes

- The committed `SupportIR.support_paths` for the planner-driven layers match
  the planner's `branch_segments` byte-for-byte (≤ 1e-4 mm tolerance).
- Without a `support-planner` module installed, the same `tree-support`
  module emits no support paths for the region (degraded absence, not filler).
- Re-running the planner on the same fixture yields byte-identical
  `SupportPlanIR` (deterministic node ordering and MST tie-break).

### Negative cases (normative)

- Empty overhangs + no enforcer paint → `SupportPlanIR.entries` is empty and
  the planner returns `Ok(())` (no `ModuleError`).
- `PrePass::SupportGeometry` scheduled before `LayerPlanIR` is committed →
  `BlackboardError::MissingRequiredPrepass { slot: BlackboardPrepassSlot::LayerPlan }`
  (`crates/slicer-runtime/src/blackboard.rs`) aborts
  the prepass before any module runs.
- Two planner candidates (e.g. `tree-support-planner` and
  `traditional-support-planner`) both survive load: support-family claims are
  not deduplicated at load time. Per-region dispatch
  (`module_claims_match_active_region` in
  `crates/slicer-scheduler/src/execution_plan.rs`) picks the planner/renderer
  pair matching the region's resolved `support_family`; a region whose family
  has no complete pair produces no plan (degraded, not aborted).

---

## Compliance Checklist

A documentation or implementation update is compliant with this spec only if all are true:

- Uses glossary terms exactly as defined in `../CONTEXT.md` and the contract docs.
- Preserves deterministic claim-holder and overlap behavior.
- Preserves explicit degraded/fatal error semantics and event visibility.
- Keeps mixed-height catch-up behavior aligned with `LayerPlanIR` as source of truth.

## Scenario Validation Artifacts

Each scenario should be mapped to a runnable validation artifact:

- Scenario 1 → catch-up planning fixture + assertion on sync/catch-up metadata.
- Scenario 2 → paint overlap fixture + assertion on precedence and fuzzy/material propagation.
- Scenario 3 → failure-injection fixture + assertion on degraded/fatal event behavior.
- Scenario 4 → overhang fixture + `prepass_support_geometry_tdd` /
  `prepass_support_geometry_layer_plan_tdd` (positive, empty-overhang,
  missing-`LayerPlanIR`, dedup, determinism) and `live_layer_support_tdd`
  (plan-driven emission, fallback, traditional-support no-op), all under
  `crates/slicer-runtime/tests/executor/`. The scenario assertions themselves
  live in `crates/slicer-runtime/tests/e2e/scenario_traces_tdd.rs`.

Evidence files should be stored under:

- `docs/evidence/<release-id>/scenario-1-*`
- `docs/evidence/<release-id>/scenario-2-*`
- `docs/evidence/<release-id>/scenario-3-*`

<!-- VERIFY: `docs/evidence/` does not exist at the time of writing. The
     path is the prescribed location for the Architecture Acceptance Gate
     evidence (see `docs/11_operational_governance_and_acceptance_gate.md`);
     it will be created when evidence is first staged. -->

- `docs/evidence/<release-id>/scenario-4-*`
