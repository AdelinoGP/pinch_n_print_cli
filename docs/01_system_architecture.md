# Pinch 'n Print — System Architecture

**What this covers:** the three pipeline tiers (PrePass, per-layer, PostPass),
what each stage reads and writes, who owns which data, the claim system, the
memory model, and the module search path.

**Who it's for:** contributors changing pipeline behaviour, module authors
deciding which stage to target, and reviewers checking a change against the
architecture.

**Prerequisites:** read `00_project_overview.md` first for the crate layout and
the vocabulary. IR struct fields are in `02_ir_schemas.md`; scheduler mechanics
(DAG validation, execution phases) are in `04_host_scheduler.md`.

## High-Level Architecture

```text
┌─────────────────────────────────────────────────────────────────┐
│                 FRONTEND / CLI CONSUMER                         │
│        Invokes `pnp_cli` and consumes stdout/stderr              │
│         Queries config schemas | Displays progress events        │
└─────────────────────────┬───────────────────────────────────────┘
                          │ CLI arguments; G-code stdout; JSONL stderr
┌─────────────────────────▼───────────────────────────────────────┐
│                     `pnp_cli` (Rust binary)                    │
│                                                                 │
│  ┌─────────────────┐  ┌──────────────────────────────────────┐  │
│  │ Module Registry │  │           Execution Scheduler        │  │
│  │                 │  │                                      │  │
│  │  .wasm files    │  │  1. Ingest manifests                 │  │
│  │  .toml manifests│  │  2. Build + validate DAG             │  │
│  │  Config schemas │  │  3. Freeze ExecutionPlan             │  │
│  │                 │  │  4. Execute (pre / parallel / post)  │  │
│  └─────────────────┘  └──────────────────────────────────────┘  │
│                                                                 │
│  ┌─────────────────────────────────────────────────────────┐    │
│  │                      BLACKBOARD                         │    │
│  │  MeshIR │ SurfaceClassIR │ LayerPlanIR │ RegionMapIR    │    │
│  │  (host-owned, modules receive scoped read/write views)  │    │
│  └─────────────────────────────────────────────────────────┘    │
│                                                                 │
│  ┌─────────────────────────────────────────────────────────┐    │
│  │              PER-LAYER EXECUTION                        │    │
│  │  One `LayerArena` per layer; stages run sequentially    │    │
│  │  within a layer, while layers fan out through rayon.    │    │
│  └─────────────────────────────────────────────────────────┘    │
│                                                                 │
│  ┌──────────────────┐  ┌──────────────────────────────────┐     │
│  │   Host Services  │  │      Per-Layer Arena Allocator   │     │
│  │  - Mesh raycasts │  │  Allocated per layer, freed after│     │
│  │  - Clipper ops   │  │  layer completes. No cross-layer │     │
│  │  - Logging       │  │  pointer aliasing possible.      │     │
│  │  - Timing        │  └──────────────────────────────────┘     │
│  └──────────────────┘                                           │
│                                                                 │
│  ┌─────────────────────────────────────────────────────────┐    │
│  │                  WASM INSTANCE POOLS                    │    │
│  │  parallel-safe modules: N instances (N = rayon threads) │    │
│  │  sequential modules:    1 instance  (serialized access) │    │
│  └─────────────────────────────────────────────────────────┘    │
└─────────────────────────────────────────────────────────────────┘
          │                                │
    Core Modules                    Community Modules
(.wasm + .toml manifest)         (.wasm + .toml manifest)
```

---

## Pipeline Tiers

Normative terminology is maintained in `../CONTEXT.md`; end-to-end edge-case
traces are maintained in:

- `10_scenario_traces.md`

### Tier 1 — PrePass (Sequential, Whole-Model)

Runs once before any layer is sliced. Results are written to the Blackboard and
become immutable during per-layer processing. Sub-facet paint strokes are
normalized into whole-triangle assignments at model-load time by
`split_triangle_strokes` in the host loader (`crates/slicer-model-io/src/loader.rs`);
the prepass `PrePass::MeshSegmentation` stage is retired (the loader's output is
the authoritative normalized form).

#### PrePass Stage Order

Twelve `PrePass::*` stages are declared in the following scheduler order. The retired
`PrePass::MeshSegmentation` is not among them: `split_triangle_strokes` in
`crates/slicer-model-io/src/loader.rs` already normalizes sub-facet paint
strokes at load time. Module-targetable stages run when a corresponding module
is loaded (`PrePass::LayerPlanning`, `PrePass::SliceTransform`,
`PrePass::SeamPlanning`, `PrePass::SlicePostProcess`, and the guest half of
`PrePass::SupportGeometry`); the host built-ins always run.

```text
1. PrePass::MeshAnalysis
2. PrePass::LayerPlanning
3. PrePass::RegionMapping        (host-built-in; cross-product variant expansion)
4. PrePass::Slice                (host-built-in; produces SliceIR)
5. PrePass::SliceTransform        (module; whole-print slice mutations before analysis)
6. PrePass::OverhangAnnotation   (host-built-in; runs AFTER Slice — derives overhang from the committed SliceIR)
7. PrePass::ShellClassification  (host-built-in; annotates the committed SliceIR)
8. PrePass::PaintSegmentation    (host-built-in; splits the annotated SliceIR into variant chains)
9. PrePass::SupportAnalysis      (host-built-in; shared host-owned support analysis)
10. PrePass::SupportGeometry      (host-built-in always runs; guest optional)
11. PrePass::SeamPlanning         (guest; runs when a seam-planner module is loaded)
12. PrePass::SlicePostProcess     (module; post-segmentation slice mutations, last in PrePass)
```

**Operational order:** `STAGE_ORDER` is the scheduler's validation and
plan-grouping order, and the runtime driver's `on_stage_start` stream matches
its `PrePass::` prefix. The runtime splits prepass execution around host-built-in
prerequisites: it runs stages that do not require `RegionMapIR`, commits region
mapping, slices the whole print, runs `PrePass::SliceTransform` against the
just-sliced geometry, then the dependent host built-ins, the late stages such as
seam planning, and `PrePass::SlicePostProcess` last. Lightning planning is
selected module preparation, not a host PrePass stage.

**Note (packet 178):** `PrePass::SeamPlanning` requires `SliceIR` and
`RegionMap` as prerequisites; the scheduler still routes it before `Layer::*`
dispatch but only after those products are committed.

`PrePass::SeamPlanning` reads per-region `SliceIR` polygons via `SeamPlanningView`
to compute the active-region `SeamPlanIR`. `SeamPlanningView` records are
projected deterministically in ascending
`(global_layer_index, object_id, region_id, variant_chain)` order — the full
`RegionKey` order, `variant_chain` last — and map iteration must not determine
seam-plan order: no map iteration may choose which record the planner sees
first (packet 178). Exactly one `SeamPlanIR.entries` record is produced per
active `(global_layer_index, object_id, region_id, variant_chain)` key.

`PrePass::LayerPlanning` and `PrePass::RegionMapping` produce the layer plan and
variant chains; `PrePass::Slice` (stage 4) produces `SliceIR`.
`PrePass::SliceTransform` (stage 5) is a whole-print module seam that runs
immediately after Slice and before every analysis consumer, so a module on it
mutates the polygons that overhang, shell, paint, support and seam analysis
read. Its commit replaces the updated regions' polygons and synchronizes
`infill_areas` for exactly those regions (`apply_slice_mutator_output` in
`crates/slicer-runtime/src/slice_postprocess_commit.rs`). Several modules may run
on the stage: the scheduler exempts mutual `SliceIR` read-modify-write pairs
from synthetic `IrWriteRead` edges and orders them by the manifest soft hints
(`compatibility.after` / `compatibility.before`) and the
`(module.priority, module id)` tie-break (`stage_allows_shared_path_chain` in
`crates/slicer-scheduler/src/dag.rs`).

`PrePass::OverhangAnnotation` (stage 6) runs **after Slice and SliceTransform**
and populates per-layer quartile band polygons into `SurfaceClassificationIR`
by diffing consecutive-layer `SliceIR` footprints (OrcaSlicer's
`detect_overhangs_for_lift` (`PrintObject.cpp`) shape) — never re-slicing the mesh — so Tier 2
consumers can read pre-classified overhang data without cross-layer access.
`PrePass::ShellClassification` (stage 7) refines the transformed `SliceIR` with
shell indices and polygon-precise top/bottom solid fill.
`PrePass::PaintSegmentation` (stage 8 in scheduler order) executes after
ShellClassification — it needs the annotated `SliceIR` — and writes
per-variant polygons back via `replace_slice_ir`. `PaintRegionIR` is deleted.
Seam paint is delivery-only: it does not participate in MMU or cell
decomposition. Seam-only inputs must still pass through the annotation writer
on every non-empty return path, including paths that otherwise return the
unchanged slice.
The executed support chain is `PrePass::SupportAnalysis` →
`PrePass::SupportGeometry` → family planning. `SupportAnalysisIR` is the
shared host-owned input for family planners; it carries the analysis products,
exact-Z information, and baseline feasible envelope. `SupportGeometry` runs
after analysis so it can consume the fully-split, colour-resolved `SliceIR`.
There is no obsolete grid-MST fallback in this chain: a missing or declined
family plan remains degraded rather than silently generating fallback filler.

`PrePass::SlicePostProcess` (stage 12) is the second whole-print module seam. It
runs after `PrePass::PaintSegmentation`, `PrePass::SupportAnalysis`,
`PrePass::SupportGeometry` and `PrePass::SeamPlanning`, immediately before
Tier 2, so only Tier-2 consumers see its changes. Its commit
(`apply_slice_mutator_output` with the `SlicePostProcess` stage semantics)
re-clips each updated region's `top_solid_fill`, `bottom_solid_fill`,
`bridge_areas` and `internal_solid_fill` from the pre-commit per-object layer
union onto the new polygons, then synchronizes `infill_areas`; untouched
regions stay byte-identical.

Bridge classification runs in `PrePass::ShellClassification`:
`classify_unsupported_bridge_areas` applies canonical `detect_surfaces_type`
(`PrintObject.cpp`)'s whole-set rule (`opening_ex(diff(current_raw, safety_offset(previous_raw)),
0.1 x external_perimeter_width)`) per region, against the committed slices after
`PrePass::SliceTransform`. Missing layers clear candidates;
an existing empty layer leaves the whole cross-section unsupported.
`ShellClassification` consumes the classified bridge areas plus previous-layer
contours and writes `bridge_orientation_deg`; empty classified areas leave the
existing orientation unchanged. The orientation cost minimizes
floating-edge normal cost, uses the minor principal axis for empty candidates,
and falls back to `0°` for degenerate geometry.

**Note:** `host:slice` and `host:shell_classification` are the host built-ins
backing `PrePass::Slice` and `PrePass::ShellClassification` respectively. Both
are PrePass stages; neither is a Layer-stage call. The producer definitions are
in `slicer_runtime::builtins::prepass_slice_producer`.

```text
PrePass::MeshSegmentation  [retired — loader does this work]
  Note: The host loader's `split_triangle_strokes` normalizes sub-facet paint
  strokes into whole-triangle `facet_values` at load time. No separate prepass
  stage is needed. The `PaintLayer.strokes` field on `MeshIR` is the
  OrcaSlicer-parity flat-leaf form consumed directly by paint-segmentation.

PrePass::MeshAnalysis
  Input:  MeshIR (loaded STL/3MF/OBJ)
  Output: SurfaceClassificationIR
  Purpose: Classify facets (slope angle, overhang, bridge, top/bottom surface).
           Identify non-planar candidate surface groups.
           Detect bridge regions.

PrePass::LayerPlanning
  Input:  MeshIR + SurfaceClassificationIR + GlobalConfig
  Output: LayerPlanIR
  Purpose: Compute global Z-plane sequence.
           Resolve per-object / per-region layer heights (including modifiers).
           Assign non-planar shells to surface groups.
           Align mixed-height objects on sync planes (catch-up rows only
           where an object misses one; see "Catch-Up Layer Semantics").

PrePass::SliceTransform  [module-targetable; shared WIT package slicer:prepass-slice-postprocess@1.0.0]
  Input:  SliceIR (committed by PrePass::Slice)
          LayerPlanIR + RegionMapIR
          MeshObjectView + config
  Output: SliceIR (per-region polygon replacements, optional un-compensated footprint)
  Purpose: Whole-print pre-analysis slice mutations — conical overhangs, XY and
           elephant-foot compensation, polyhole conversion, pre-analysis community
           transforms. Runs immediately after PrePass::Slice and before
           OverhangAnnotation, ShellClassification, PaintSegmentation, SupportAnalysis,
           SupportGeometry and SeamPlanning, so every analysis consumer reads the
           transformed geometry. Commit replaces polygons and synchronizes infill_areas
           for exactly the updated regions. Several modules may run on the stage: the
           scheduler suppresses synthetic IrWriteRead edges between mutual SliceIR
           read-modify-write pairs and orders them by compatibility.after /
           compatibility.before and (module.priority, module id).

PrePass::SlicePostProcess  [module-targetable; same shared WIT package]
  Input:  SliceIR (post segmentation / paint)
          LayerPlanIR + RegionMapIR
          MeshObjectView + config
  Output: SliceIR (per-region polygon replacements, optional un-compensated footprint)
          path_z_updates are carried through the contract but have no SlicedRegion
          carrier yet; a non-empty list is rejected with a typed non-fatal diagnostic.
  Purpose: Post-segmentation slice mutations — interlocking beams, non-planar Z
           deformation, post-analysis community transforms. Runs last in PrePass,
           immediately before Tier 2. Commit re-clips top_solid_fill,
           bottom_solid_fill, bridge_areas and internal_solid_fill from the
           pre-commit per-object layer union onto each updated region's new
           polygons, then synchronizes infill_areas; untouched regions stay
           byte-identical. Only Tier-2 consumers see the change.

PrePass::OverhangAnnotation  [introduced P106; host built-in host:overhang_annotation; runs AFTER PrePass::Slice]
  Input:  SliceIR (committed by PrePass::Slice) + LayerPlanIR + SurfaceClassificationIR
   Output: SurfaceClassificationIR.overhang_quartile_polygons
           (HashMap<ObjectId, HashMap<u32, Vec<QuartileBand>>>)
           SurfaceClassificationIR.prev_layer_boundaries
           (HashMap<ObjectId, HashMap<u32, Vec<ExPolygon>>>)
  Purpose: For each object, take its per-layer footprints from the committed SliceIR and diff
           consecutive layers (current \ previous) — canonical detect_overhangs_for_lift
           (PrintObject.cpp), which diffs consecutive lslices; the object meshes are
           sliced exactly once (in PrePass::Slice), never re-sliced here. Partition each
           overhang footprint into 4 quartile bands (thresholds: line_width × {0.5, 1.0,
           1.5, 2.0}). Band 1 is closest to support; band 4 is the most overhanging edge.
           Consumers (perimeter modules, infill modules, seam modules) read these polygons via
           point-in-polygon without cross-layer access — the classification is pre-computed at
           PrePass time. See ADR-0012.

           Alongside overhang_quartile_polygons, the host built-in also populates
           SurfaceClassificationIR.prev_layer_boundaries from the previous layer's committed
           slice boundary (packet 193): for each layer, the previous layer's slice boundary
           contours are carried end to end (SurfaceClassificationIR → slice-region-view →
           perimeter stamping sites) so `expolygon_to_path3d` and the Arachne per-vertex
           loop can stamp the continuous signed `overhang_distance_mm` beside
            `overhang_quartile`. Both maps are keyed by object id first and GLOBAL layer index
            second; commit and marshal lookup use both keys, and consumers receive the
            object-selected inner layer map. The boundary is
           canonical's `unscaled_prev_layer` input — built from the previous layer's slice
           boundary, not its extrusion paths.

            `overhang-classifier-default` (PostPass::LayerFinalization) reads per-vertex `overhang_quartile` from LayerCollectionIR entities (propagated from these quartile bands) and emits `EntityMutation::SetPointSpeedFactors`: `overhang_quartile` is the gate for whether a point is an overhang at all, while the speed magnitude comes from in-module interpolation over the prepass-stamped distance to the previous layer's wall boundary (`overhang_distance_mm`). It no longer computes wall distances itself; that classification algorithm was superseded by this PrePass classifier (P106/P107, ADR-0031).

PrePass::RegionMapping  [host-built-in, not a module stage]
  Input:  LayerPlanIR + LoadedModules + ResolvedConfig + MeshIR.paint_data
  Output: RegionMapIR
  Purpose: For every (layer, object, region) triple, expand into one RegionPlan
           per canonical variant chain (cross-product over declared region-split
           semantics × distinct paint values present on that object). Each
           RegionPlan's config is the base config plus per-semantic overlays
           contributed by each semantic in the chain. Configs are interned via
           ConfigId. Pre-computed so per-layer hot path has zero config
           resolution work. See §"Variant-Chain Region Splitting" in this
           document, and `02_ir_schemas.md` §"IR 4 — RegionMapIR" for the
           RegionKey/RegionPlan shapes.

PrePass::PaintSegmentation
  Input:  MeshIR (with whole-triangle paint assignments normalized at load)
          SliceIR (committed by host:slice, after shell_classification)
          LayerPlanIR (authoritative global Z sequence)
          RegionMapIR (variant chains from RegionMapping)
  Output: SliceIR (per-variant SlicedRegion entries via replace_slice_ir)
  Purpose: For every layer Z and every region-split semantic, compute the 2D
           polygon regions that carry that semantic's paint value using
           OrcaSlicer-parity Voronoi-based segmentation. Writes per-variant
           polygons into SliceIR.regions via replace_slice_ir. Each
           SlicedRegion carries its variant_chain. PaintRegionIR is deleted.
           See `specs/_OLD/orca-paint-segmentation-parity.md` for the full
           7-phase algorithm (superseded spec, retained for the algorithm write-up).

PrePass::SupportAnalysis  [host-built-in; shared host-owned input]
  Input:  SliceIR + LayerPlanIR + SurfaceClassificationIR + RegionMapIR
  Output: SupportAnalysisIR
  Purpose: Exact-Z occupancy, blockers, eligible termination geometry,
           baseline feasible envelope, and deterministic family assignments.
           Results are immutable and cached by (object, region, physical Z).

PrePass::SupportGeometry  [host built-in always runs; guest optional]
  Input  (host built-in): LayerPlanIR + MeshIR
  Input  (guest, if a `support-planner` module is loaded):
                          MeshIR
                          SurfaceClassificationIR
                          LayerPlanIR
                          RegionMapIR
                          SupportGeometryIR (just committed by the host built-in)
                          SliceIR (per-variant regions from PaintSegmentation)
  Output (host built-in): SupportGeometryIR
  Output (guest):         SupportPlanIR
  Purpose: Phase 1 — the host built-in computes coarse support column outlines
           via plane-triangle intersection at support layer boundaries. Support
           layer height is controlled by `support_layer_height_mm`
           (default 0 = model layer height). Near model contact zones
           (`support_top_z_distance`), adds intermediate layers at model
           resolution so the top distance is honored precisely. Runs after
           `execute_prepass` so `LayerPlanIR` is always committed first.
           Phase 2 — when a `support-planner` guest is loaded, the host invokes
           it via the WIT `support-geometry` interface's `run` function
(`slicer:prepass-support-geometry@1.0.0`) after Phase 1's
           `SupportGeometryIR` is on the blackboard. The guest performs
           multi-layer organic tree-support planning: walks layers top-to-bottom,
           extracts contact points from overhang/bridge facets and SupportEnforcer
           paint, and propagates them through a per-layer Prim minimum spanning
            tree (simplified port of OrcaSlicer `TreeSupport::drop_nodes`). Emits
            per-(layer, object, region) branch geometry as `SupportPlanIR` that
            `Layer::Support` modules consume directly when present. When no
            support-planner module is installed only Phase 1 runs and
             no fallback filler is synthesized.

```

#### Variant-Chain Region Splitting

`variant_chain` is the ordered sequence of `(paint_semantic_name, paint_value)`
pairs that distinguishes a **painted variant** from its base region. Two regions
of the same object and base region with different variant chains are distinct
for module dispatch and configuration purposes. An empty chain identifies the
base (unpainted) region.

The chain is the discriminator that splits regions: `PrePass::RegionMapping`
enumerates every subset of declared region-split semantics × distinct paint
values present on the object, producing one `RegionPlan` per canonical chain.
`PrePass::PaintSegmentation` then computes the geometric polygons for each
variant chain via per-semantic Voronoi passes and geometric composition
(`intersection_ex` / `difference_ex`), writing the results into
`SliceIR.regions` via `replace_slice_ir`. Each `SlicedRegion` carries its
`variant_chain`; modules dispatch by matching against it. See
`docs/02_ir_schemas.md` for the `RegionKey.variant_chain` and
`SlicedRegion.variant_chain` field definitions, and `docs/03_wit_and_manifest.md`
for the `[[region_split]]` manifest declaration schema.

The chain order is the shared ascending `(priority, semantic name)` sequence:
`PrePass::RegionMapping` and paint composition both emit it, and selection and
exact-chain config lookup match it exactly, never re-sorting it. `H-REGIONMAP`
(`docs/testing/properties.md#h-regionmap`) covers it; ADR-0018's 2026-11-19
amendment records the decision.

#### Catch-Up Layer Semantics (Authoritative)

When objects have different layer heights, `PrePass::LayerPlanning`
(`com.core.layer-planner-default`, `merge_different_heights`) aligns them on
common **sync planes**. Between sync planes each object prints only at its own
planes; it is absent from planes that belong only to other objects.

**Who syncs.** An object syncs when its layers are uniform: it has no explicit
schedule, or its host-derived schedule (`query_z_grid` fills `layer_z_tops` for
every object) starts at `first_layer_height` and steps by `layer_height`
throughout (`ObjectPlan::syncs_as_uniform`). Objects with layer-range or
variable-height schedules have no single step and are exempt: they print at
their own planes only.

**Sync grid.** Sync planes exist only when the syncing objects have at least
two distinct layer steps. Each step is reduced to whole 100 nm units
(`docs/08_coordinate_system.md`) so the interval is always defined:

- origin = the highest first-layer top among the syncing objects;
- interval = LCM of their steps (in 100 nm units);
- sync planes = `origin + k * interval`, `k >= 0` (object-local Z; the raft
  offset is added like any other plane).

**Catch-up and re-base.** When a sync plane falls strictly between an object's
previous row and its next own plane, the object emits one catch-up row at the
sync plane:

- `is_catchup_layer = true`
- `catchup_z_bottom` = the previous row's top
- `effective_layer_height` = sync Z − `catchup_z_bottom`

Its grid then restarts at the sync plane (next plane = sync + `layer_height`).
A plane is therefore credited only its own band; no band is credited twice.
Catch-up and re-based rows end on the canonical band-midpoint rule
(`generate_object_layers`, `Slicing.cpp`). Catch-ups below `min_layer_height`
are accepted.

**Sync marker.** A global layer is a sync layer (`GlobalLayer.is_sync_layer`,
WIT `layer-proposal.is-sync-layer`) when it sits on the sync grid and carries
rows of syncing objects with at least two distinct steps.

Example (docs/10 Scenario Trace 1): A steps 0.2 mm (first layer 0.2), B steps
0.3 mm (first layer 0.3). Origin 0.3, LCM 0.6, so sync planes sit at 0.3, 0.9,
1.5, … At 0.3 A has no plane, so it catches up `[0.2, 0.3]` and restarts at
0.5; both objects are native at 0.9. With equal first layers the grids already
meet on every sync plane and no catch-up is needed.

This differs from OrcaSlicer, which has no sync or catch-up layers (each object
prints at its own planes and G-code interleaves by `print_z`): the sync model
is a deliberate pnp design. Catch-up behavior is computed in
`PrePass::LayerPlanning` and is never recomputed in Tier 2.

### Tier 2 — Per-Layer (Parallel via rayon)

Each layer runs independently. Layers share no mutable state. PrePass outputs
on the Blackboard are read-only during this tier; each worker owns its
per-layer `LayerArena` and returns one `LayerCollectionIR`.

```text
Layer::PaintRegionAnnotation  [host hook; currently a no-op after PrePass annotation]
  Input:  SliceIR (current layer)
  Output: none in the host path
  Purpose: Reserved stage boundary retained in the plan for paint-annotation
           compatibility. `PrePass::PaintSegmentation` is the active producer
           of variant geometry and `segment_annotations`.

Layer::SlicePostProcess  [retired by packet 60 / ADR-0077]
  The Tier-2 slice-mutation seam is gone. Whole-print slice mutation lives in the
  PrePass seams PrePass::SliceTransform and PrePass::SlicePostProcess; no per-layer
  stage mutates SliceIR. See the PrePass stage blocks above.

Layer::Perimeters
   Input:  SliceIR (including paint data from PrePass::PaintSegmentation)
          PaintRegionLayerView (read-only, for paint-driven boundary detection)
  Output: PerimeterIR
   Purpose: Wall generation — `classic-perimeters` (fixed-width polygon
            offsetting) or `arachne-perimeters` (real variable-width Arachne
            pipeline: Voronoi → per-cell faithful graph construction (spine
            edges + interleaved rib edges after every transferred edge, not
            just at reflex corners) → per-node centrality + bead-count
            assignment + transition propagation → faithful `connectJunctions`
            quad-chain BeadingStrategy-driven toolpath generation, packets
            110-112 + 113a/b + 113c). Packet 113b's own "faithful
            `connectJunctions`" claim was incomplete — it stitched junction
            fans correctly but still walked a graph whose `next`/`prev`/`twin`
            pointers were copied verbatim from the raw per-cell Voronoi DCEL,
            which is topologically wrong for spine-walking at junctions
            (100% of outer-wall gcode segments failed to close on
            `resources/cube_4color.3mf`). Packet 113c replaced graph
            construction itself with a faithful per-cell port of OrcaSlicer's
            `constructFromPolygons`/`transferEdge`/`makeRib`, which is what
            actually closes M2's structural-parity claim — see
            the faithful graph-construction correction in
            `docs/DEVIATION_LOG.md`. The `wall_generator` config key
            (`classic` default | `arachne`) selects which module wins the
            shared `perimeter-generator` claim at module-load dedup time
            (packet 112; see the wall-generator selection record in
            docs/DEVIATION_LOG.md). `arachne-perimeters` itself runs as a
            WASM guest and cannot link the host-algos-gated Voronoi/
            SkeletalTrapezoidation/BeadingStrategy code directly, so it calls
            the real pipeline through a WIT host-service bridge,
            `generate-arachne-walls` (mirrors the existing `medial-axis`
            bridge; see the host-service bridge record).
           The perimeter module owns wall sequencing: it resolves the
           three-state `wall_sequence`, applies it to the finalized Arachne
           wall lines, and commits `PerimeterRegion.walls` in final print
           order. Later seam and path-optimization stages may optimize
           permitted travel, but must preserve that committed intra-region
           wall subsequence.
           Seam candidate collection.
           Thin-wall detection.
           Propagates segment_annotations from SlicedRegion polygon
           contour points onto WallLoop.feature_flags for each generated
           wall segment. Sets WallLoop.boundary_type to MaterialBoundary
           where adjacent material semantic regions are detected via
           PaintRegionLayerView.
           Commit side-effect: the host partitions the effective wall inset
           (`perimeter.infill_areas ∩ region.polygons`) into five canonical fill
           polygons (`bridge_areas`, `bottom_solid_fill`, `top_solid_fill`,
           `internal_solid_fill`, `sparse_infill_area`) via
           `sync_perimeter_infill_areas_into_slice`. Nonempty inset obeys
           `bridge > bottom > top > internal > sparse` (OrcaSlicer parity);
           empty inset with walls leaves all five roles empty; empty inset
           without walls preserves the original bridge and top-minus-bridge;
           a missing donor warns and keeps the PrePass roles; a rejected
           modifier split restores the entry-state slice. See
           `crates/slicer-runtime/src/region_partition.rs`,
           `docs/testing/properties.md#h-runtime-partition`, and
           `specs/_OLD/infill-fill-partition-plan.md` (superseded spec,
           retained for the partition write-up).

Layer::PerimetersPostProcess
  Input:  PerimeterIR (including feature_flags and boundary_type on WallLoops)
  Output: PerimeterIR (modified)
  Purpose: Seam placement and optimization.
           Bricklayer Z-shifting.
           Interlocking wall zigzag generation.
           Phase-alternated non-planar wall modulation.
           Smoothificator multi-pass outer wall expansion.
           FuzzySkin — reads WallLoop.feature_flags.fuzzy_skin per segment
           and applies perpendicular XY perturbation only to flagged segments.
           Unflagged segments on the same loop retain their original XY path.

Layer::Infill
  Input:  SliceIR (each region's five canonical pairwise-disjoint fill polygons —
                   bridge, bottom, top, internal, sparse — populated by the host
                   at Layer::Perimeters commit)
  Output: InfillIR
  Purpose: Infill pattern generation (rectilinear, gyroid, TPMS, lightning,
           lateral-lattice, lateral-honeycomb, locked-zag, crosshatch,
           monotonic, monotonicline, alignedrectilinear, concentric,
           hilbert-curve, archimedean-chords, octagram-spiral, etc.).
           Surface-filler holders: `monotonic-infill`, `monotonicline-infill`,
           `alignedrectilinear-infill`, `concentric-infill`,
           `hilbert-curve-infill`, `archimedean-chords-infill` and
           `octagram-spiral-infill` hold the top, bottom and internal-solid
           claims (packet 14); `concentric-infill`, `monotonicline-infill` and
           the three plane-path fillers are order-locked surface fills whose
           paths bypass the infill linker (locked surface fills pass through
           unchanged; the linker carves their swept footprint from untagged
           fill).
           Each fill claim holder reads exactly one of:
             claim:sparse-fill → SlicedRegion.sparse_infill_area → SparseInfill
             claim:top-fill    → SlicedRegion.top_solid_fill     → TopSolidInfill
             claim:bottom-fill → SlicedRegion.bottom_solid_fill  → BottomSolidInfill
             claim:internal-solid-fill → deep top_solid_fill (depth ≥ 1) and
                                         internal_solid_fill    → InternalSolidInfill
             claim:bridge-fill → SlicedRegion.bridge_areas       → BridgeInfill
             claim:raft-fill   → raft fill carrier (SlicedRegion.raft_fill)
                                 → RaftInfill; raft polygons are supplied by
                                  raft-default-module (ADR-0009;
                                  packet 240b-support-raft-module)
            No per-region role-pick; no polygon math in modules, except
            raft-default's deterministic footprint synthesis via the host hatch
            service (ADR-0009's role/claim reference).
            Internal bridges have one producer: the ShellClassification
            prepass writes `internal_bridge_areas` (also in `bridge_areas`)
            plus one angle per polygon (`internal_bridge_angles_deg`). The
            bridge holder emits `bridge_areas − internal_bridge_areas` at
            `bridge_orientation_deg` and each internal polygon as
            `InternalBridgeInfill` at its own angle.
            The wave-overhangs bridge holder subtracts `internal_bridge_areas`,
            emits anchor-first locked `BridgeInfill` waves over external areas,
            and uses unlocked rectilinear fallback for internal or
            non-generatable components without silently dropping coverage.

Layer::InfillPostProcess
  Input:  InfillIR
  Output: InfillIR (modified)
  Modules: `com.core.infill-linker` (holds `claim:infill-link`),
           `com.core.infill-gap-fill` (holds `claim:infill-gap-fill`, ordered
           after the linker by its `compatibility.after`; fill-side gap fill
           over the linked solid fill, gated by `gap_fill_target`).
  Purpose: Non-planar sine-wave infill modulation.
           Infill-wall interlocking.
            Infill-linker connects raw sparse segments into linked polylines.
            The host also consumes committed fill context and may emit
            `InternalBridgeInfill` regions while subtracting them from sparse
            infill. Internal bridge angle uses a length-weighted mean over a
            ±18° window, with a positive `internal_bridge_angle` override;
            anchor clustering and bridge-flow scan spacing are deterministic,
            and generated line count is invariant for identical inputs.

Layer::Support
  Input:  SliceIR
          SurfaceClassificationIR
          PaintRegionLayerView (read-only — SupportEnforcer and SupportBlocker semantics)
          SupportPlanIR (read-only, optional — only modules that declare the
                         read consume it; produced by PrePass::SupportGeometry)
  Output: SupportIR
  Purpose: Traditional or tree support geometry generation.
           Enforcer/blocker priority rules (applied in this order):
             1. SupportBlocker region → no support regardless of overhang angle
             2. SupportEnforcer region → support regardless of overhang angle
             3. Otherwise → support if overhang angle exceeds config threshold
           Planner-consuming tier (TASK-161): modules holding the `support-generator`
           claim that also declare `SupportPlanIR` as a read (e.g. `tree-support`)
            emit committed branch geometry directly when the plan is present;
            absent or declined plans produce no fallback filler. Modules whose algorithm
            is inherently per-layer (e.g. `traditional-support` with its scan-line
            fill) intentionally do not declare the read.
            Tree body regions emit configured concentric walls plus
            density-pitched interior fill; sub-pitch regions retain a center
            fill line, fill direction alternates by layer, and disconnected
            plan components are filled independently in plan-entry order.
            The renderer intentionally emits discrete planner role regions,
            not circle-and-chord centerline outlines. Slightly polygonal
            abutments are the accepted visual consequence; a human-gate defect
            triggers a follow-up.

Layer::SupportPostProcess
  Input:  SupportIR
          SupportPlanIR (read-only — declared by `support-linker` for
                         boundary reconstruction; packet orca-feature-gaps_61)
  Output: SupportIR (modified)
   Purpose: Support top surface ironing.
            Support interface density variation.
            Support body path linking (`support-linker`, claim:support-link —
            packet orca-feature-gaps_61, ADR-0025).
            Any future support geometry post-processing.

Layer::AnchoredEvents
   Input:  committed anchored-event collection and layer geometry
   Output: anchored entities in LayerCollectionIR
   Purpose: Execute anchored event bodies before path optimization.

Layer::PathOptimization
  Input:  PerimeterIR + InfillIR + SupportIR
  Output: LayerCollectionIR
  Purpose: Travel minimization.
           Retraction decision.
           Pressure advance smoothing.
           Sub-layer anti-aliasing DAG topological sort (collision-aware ordering).
```

#### Paint Propagation Contract (Authoritative)

Paint-dependent behavior follows this strict sequence:

1. `PrePass::PaintSegmentation` writes `SlicedRegion.segment_annotations` (and per-variant geometry) directly into the committed `SliceIR` during prepass — see `run_paint_annotation` in `crates/slicer-runtime/src/layer_executor.rs`, which is a no-op stub retained for plan wiring (the per-layer `Layer::PaintRegionAnnotation` stage is a reserved boundary; a WASM module claiming it runs instead of the host built-in).
2. `Layer::Perimeters` maps segment annotations into `WallLoop.feature_flags` and boundary metadata.
3. `Layer::PerimetersPostProcess` consumes `feature_flags` (for example `fuzzy_skin`) for selective effects.

If step 1 is skipped or fails non-fatally, later steps continue with empty/default paint annotations,
which is a correctness degradation. Modules should return fatal errors for unrecoverable paint annotation failures.

#### Paint Annotation Failure Semantics (Normative)

Failure classes:

- Fatal:
  - The paint-segmentation output (per-variant `SliceIR.regions[*]` / `SlicedRegion.variant_chain`) is unavailable for a layer that declares paint-dependent semantics. (Pre-Packet-95 this was phrased as "`PaintRegionIR` unavailable"; that type was deleted in Packet 95.)
  - Annotation cardinality cannot be made parallel to contour points.
  - Overlap resolution encounters equal-precedence conflicting paint values.
- Non-fatal (degraded allowed):
  - A point cannot be classified after all polygon edits due to numerical edge ambiguity.

Required fallback behavior for non-fatal cases:

- `segment_annotations` must still be present and cardinality-aligned with contour points.
- Unresolved points must use deterministic defaults:
  - `tool_index = 0`
  - `fuzzy_skin = false`
  - `support_enforcer = false`
  - `support_blocker = false`
- Host must emit a structured warning event and mark slice result as `degraded=true`.

Recommended error codes:

- `501` = `PAINT_REGION_MISSING`
- `502` = `PAINT_ANNOTATION_CARDINALITY_MISMATCH`
- `503` = `PAINT_PRECEDENCE_CONFLICT`
- `504` = `PAINT_POINT_UNRESOLVED_FALLBACK`

#### Non-Planar Z Envelope Rules

For any module that writes path Z in Tier 2:

- Lower bound: `layer.z`
- Upper bound: `layer.z + effective_layer_height`

Stages may not emit Z outside this envelope. Violations are treated as fatal contract errors.

#### Per-Layer Error Handling Rules

- `fatal = true`: abort entire slice immediately.
- `fatal = false`: continue with last valid IR state for that layer and stage.

Non-fatal mode is only for graceful degradation, never for contract or geometry-integrity failures.

#### Module Access Contract (Normative)

All modules must declare complete IR access contracts in manifest `[ir-access].reads` / `[ir-access].writes`.

Rules:

- Undeclared reads are forbidden. Host must deny access and return a fatal contract error.
- Undeclared writes are forbidden. Host must reject commit and return a fatal contract error.
- Modules may only read fields available from upstream stages in `STAGE_ORDER`.
- Blackboard access is least-privilege: each module receives a read/write mask derived strictly from manifest declarations.

Rationale:

- Prevents hidden coupling through implicit Blackboard reads.
- Makes DAG validation and compatibility analysis deterministic.

### Tier 3 — PostPass (Sequential, Whole-Print)

All PostPass stages run after all per-layer processing is complete.
The full `Vec<LayerCollectionIR>` is visible to every stage in this tier.
None of these stages may be parallelized.

```text
PostPass::LayerFinalization
  Input:  Vec<LayerCollectionIR> (all layers, mutable — may append entities or insert synthetic layers)
          Blackboard (immutable)
  Output: Vec<LayerCollectionIR> (modified in place)
  Purpose: Cross-layer features that require visibility of the full print
           before G-code can be emitted.
  Built-in modules:  WipeTower, Skirt/Brim, PartCooling
  Optional modules:  SequentialPrintOrder, MinLayerTimeEnforcer,
                     FlushVolumeCalculator, PrimeTower

PostPass::GCodeEmit  [host-built-in]
  Input:  Vec<LayerCollectionIR> (after LayerFinalization)
  Output: GCodeIR
  Purpose: Serialize ordered extrusion entities to structured G-code commands.
           Tool change / wipe tower sequencing.
           Fan speed and temperature scheduling.
           Machine-level start and end G-code (printer preamble / postamble)
           is module-owned (see machine start/end note below).

PostPass::GCodePostProcess
  Input:  GCodeIR
  Output: GCodeIR (modified)
  Purpose: Structured mutation of G-code commands.

PostPass::TextPostProcess  [last resort only]
  Input:   serialized G-code string
  Output:  serialized G-code string (modified)
  Purpose: Raw text mutation for features that cannot be expressed in GCodeIR.
           Single-threaded. Use sparingly.
```

`PostPass::GCodeEmit` has two orders: layer-major by default, and object-major
under `print_sequence = "by object"` with more than one object, where
`DefaultGCodeEmitter::emit_gcode_for` (`crates/slicer-gcode/src/emit.rs`) emits
each object instance's full height before the next, separated by an inter-object
transition (packet `orca-feature-gaps_58_by-object-emission`). The emitter owns
the transition's motion: the retract or toolchange, the lift and the travel. At
`PostPass::GCodePostProcess`, `machine-gcode-emit` completes the transition at
the incoming `;OBJECT:<id>` marker by splicing the bed and nozzle temperatures
and `printing_by_object_gcode` before it (packet
`orca-feature-gaps_59_inter-object-block-completeness`).

#### G-code Flavor Resolution (packet 171)

G-code flavor is resolved from configuration — the `gcode_flavor` config key
(`marlin | marlin2 | klipper | reprapfirmware | repetier`; default `marlin`) —
and applied by the slicer-gcode serializer only. The serializer is constructed
with a `GcodeFlavor` parsed from the resolved config, and the flavor-divergent
command arms (temperature, acceleration, jerk, pressure-advance) route through
the dialect layer in `crates/slicer-gcode/src/flavor.rs`. `GCodeIR` and the WIT
contracts remain flavor-independent — flavor is a serialization concern, never
an IR or guest concern, so no guest rebuild is involved. Serialized output is
deterministic from IR plus resolved configuration: the emitted bytes are a pure
function of `(GCodeIR, resolved config)`, where the flavor comes from config
only.

#### Stable Entity-ID Invariant (packet 39)

Entities and travels within `LayerCollectionIR` carry stable `u64 entity_id` values assigned at producer time by per-layer `LayerEntityIdGen` instances. `PostPass::LayerFinalization` may sort, insert, drop, or mutate entities without invalidating travel anchors — anchors reference IDs, not positional indices. The host validates `entity_id` resolution and rejects mutations that target unknown IDs (packet 39). See `docs/02_ir_schemas.md` IR 10 "Stable entity IDs" for the full contract.

#### Finalization Mutation API (packets 40 / 41)

`PostPass::LayerFinalization` holds the primary-responsibility role for layer mutation in the post-PrePass phase. Modules call serialisable mutation primitives: `push_entity_with_priority`, `modify_entity`, `sort_layer_by`, and `insert_synthetic_layer_after`. Packet 40 introduced the primitives; packet 41 made the mutation enums serialisable across the WIT boundary via `EntityMutation`, `SortKey`, and `SyntheticLayerData`. The closure-based draft from packet 40 is superseded by the enum-based API. See `docs/05_module_sdk.md` "Finalization mutation API".

#### PathOptimization Module Ordering (packet 33)

Nearest-neighbour entity ordering lives in the `path-optimization-default` module (packet 33). The host no longer carries an entity-ordering fallback — packet 18 is marked superseded. If no module calls `LayerCollectionBuilder::set_entity_order`, the host emits entities in the raw assembly order produced by `assemble_ordered_entities` (perimeters, then infill, then support per region, in `RegionMapIR` order). Modules that need NN ordering must explicitly request it; the host does not synthesise it.

#### Retract and Z-Hop Policy Ownership (packet 15)

`path-optimization-default` is the canonical owner of retract / no-retract policy and Z-hop planning for the `Layer::PathOptimization` stage. External travels (region-to-region or object-to-object) emit retract → travel → unretract; internal travels (within one connected region) emit travel only. Z-hop entries are deferred to the per-layer `z_hops` queue and matched at finalization. Every retract must be paired with a downstream unretract; mismatches are caught by validation at `LayerCollectionBuilder` commit.

#### Support Stage Paint Precedence (packet 13)

`Layer::Support` resolves paint-driven enforcement in this order before any geometric overhang test:

1. `PaintSemantic::SupportBlocker` region → no support, regardless of `needs_support` or overhang angle.
2. `PaintSemantic::SupportEnforcer` region → support is committed, regardless of `needs_support` or overhang angle.
3. Otherwise → fall through to the per-module algorithm (overhang angle threshold, planner consumption).

This makes paint semantics the highest authority on whether a region carries support; the geometric pass only runs when paint is silent.

#### MMU Tool-Index Propagation (packet 50b)

When `paint-segmentation` produces `PaintSemantic::Material` regions with `PaintValue::ToolIndex(n)`, the tool index is propagated end-to-end:

1. `Layer::Perimeters` writes `tool_index` onto `WallLoop.feature_flags` via paint annotation.
2. `Layer::PathOptimization`'s `assemble_ordered_entities` calls `dominant_tool_index()` on each entity's feature flags and stamps the dominant value into `RegionKey.region_id` (paint-derived regions reuse the `region_id` slot to carry tool index, since multi-material print regions are otherwise indistinguishable).
3. `PostPass::GCodeEmit` emits `GCodeCommand::ToolChange { from, to }` at each `region_id` transition, surfacing as `T{n}` in the serialized G-code.

The flow is purely data-driven; no module needs to opt in beyond declaring `paint-segmentation` reads on `Material` semantics.

#### Post-Finalization Travel Reconciliation (packet 20)

After `PostPass::LayerFinalization` commits, the host performs a second-pass travel reconciliation. Skirt, brim, wipe-tower, and prime-tower entities inserted by finalization modules have endpoints the per-layer `Layer::PathOptimization` pass could not have seen, so the host recomputes travel transitions against those new endpoints. The reconciliation is bounded:

- Only travel-move `entity_id` and endpoint XY are recomputed; **model extrusion entity ordering is invariant**.
- The reconciliation runs before `PostPass::GCodeEmit` so emit sees a consistent travel graph.
- Travel rejections (retract/unretract pairing, Z-hop matching) re-validate at this point; mismatches surface as fatal `RECONCILED_TRAVEL_INCONSISTENT` errors.

This phase has no module-visible surface; it is a host built-in tucked between `PostPass::LayerFinalization` and `PostPass::GCodeEmit`.

#### Ironing Relocation (packet 38-rev1)

Top-surface ironing runs at `Layer::Infill`, gated on `top_solid_fill` and ordered after infill via compatibility `requires`. Packet 38-rev1 had placed it at `PostPass::LayerFinalization` (not `Layer::InfillPostProcess`); that placement was superseded by the move to `Layer::Infill`.

#### Part Cooling Fan Modulation (packet 53)

Part cooling fan modulation lives in `PostPass::LayerFinalization`. The `PartCooling` module reads per-layer time budgets and target temperatures from `ResolvedConfig` (`fan_min_speed`, `fan_max_speed`, `slow_down_for_layer_cooling`, `min_layer_time`) and inserts `GCodeCommand::FanSpeed` entities at the appropriate layer transitions (packet 53).

#### Toolchange and Purge Integration (packet 58)

Multi-tool toolchanges flow through `GCodeCommand::ToolChange { from, to }` in the post-finalization stream. When `WipeTower` or `PrimeTower` is loaded, the finalization module that holds the corresponding claim inserts purge moves (extrude, wipe, position) between the `ToolChange` command and the next non-toolchange entity. Purge moves use `ExtrusionRole::WipeTower` or `ExtrusionRole::PrimeTower` so the per-role speed dispatch (packet 52) applies. Packet 58 wired this integration end-to-end; before this packet, toolchange G-code was emitted without coordinated purge moves. See `docs/02_ir_schemas.md` IR 11 for the `ToolChange` command shape.

#### Machine Start / End G-code Emission Boundary (packet 59)

Machine-level start and end G-code (printer preamble / postamble) is module-owned. A designated finalization module reads `machine_start_gcode` and `machine_end_gcode` from `ResolvedConfig` and emits the resulting commands before the first layer (start) and after the last layer (end). Packet 59 moved this from a host built-in to a module-owned contract; see `docs/03_wit_and_manifest.md` "Machine start / end G-code emission" for the manifest surface.

> **Retired description (packet 59, superseded by packet 186):** the original
> contract described brace-delimited macro expansion — the module "expands
> macros (`{first_layer_temperature}`, `{bed_temperature}`, `{filament_type}`,
> `{nozzle_diameter}`, `{tool_count}`, `{layer_count}`,
> `{print_time_estimate_s}`, `{x_max}`, `{y_max}`, `{z_max}`)". That shape is
> obsolete: the placeholder engine was rewritten in packet 186 and the
> resolvable domain is far narrower (see below). None of the ten listed names
> except `first_layer_temperature` and `nozzle_diameter` resolves today, and
> none of the remaining eight is a PnP config key (see
> `docs/DEVIATION_LOG.md` for the residual row).

#### Custom-G-code Placeholder Engine (packet 186)

`machine-gcode-emit`'s placeholder engine performs **single-pass square-bracket
substitution** over the start/end templates: `[key]` is replaced by the value
of the key, resolved from the module's own manifest-scoped `ConfigView`. The
placeholder domain is exactly the module's manifest-declared key set plus the
alias table — five manifest keys:
`machine_start_gcode`, `machine_end_gcode`,
`bed_temperature_initial_layer_single`, `nozzle_temperature_initial_layer`,
and `nozzle_diameter` — plus the `first_layer_temperature` alias of
`nozzle_temperature_initial_layer` (canonical's legacy alias; not a sixth
manifest key). No other names resolve.

Unresolved placeholders pass through **verbatim** (brackets included) and do
**not** fail the slice: the run returns `Ok` and the slice proceeds, with one
**aggregated warning** naming every unresolved key (sorted, deduplicated) and
every injection point that contributed one. The warn-and-pass policy is
architectural — a module's `ConfigView` is scoped to its own manifest, so
"unknown to `machine-gcode-emit`" is not "unknown to the slicer", and aborting
the slice would break composition. See `docs/adr/0050-custom-gcode-architecture.md`
for the aligned decision record.

---

## Data Dependency Matrix

This section is authoritative for stage-level IR contracts. If a module manifest
declares reads/writes that contradict this table, the manifest is incorrect.

### Stage I/O Contract (Reads and Writes)

| Stage                                    | Reads                                                              | Writes                                                              |
|------------------------------------------|--------------------------------------------------------------------|---------------------------------------------------------------------|
| `PrePass::MeshAnalysis`                  | `MeshIR`                                                           | `SurfaceClassificationIR`                                                                                |
| `PrePass::LayerPlanning`                 | `MeshIR`, `SurfaceClassificationIR`, global/object/modifier config | `LayerPlanIR`                                                                                            |
| `PrePass::OverhangAnnotation` (after Slice) | `SliceIR`, `LayerPlanIR`, `SurfaceClassificationIR`             | object-scoped `SurfaceClassificationIR.overhang_quartile_polygons` and `prev_layer_boundaries`, each keyed by object id then global layer index (introduced P106/P193)         |
| `PrePass::PaintSegmentation`             | `MeshIR`, `SurfaceClassificationIR`, `LayerPlanIR`                 | `SliceIR` (via `replace_slice_ir`; per-variant polygons)                                                 |
| `PrePass::RegionMapping` (host-built-in) | `LayerPlanIR`, loaded modules, resolved config                     | `RegionMapIR`                                                       |
| `PrePass::SupportAnalysis`              | `SliceIR`, `LayerPlanIR`, `SurfaceClassificationIR`, `RegionMapIR` | `SupportAnalysisIR` (host-owned, immutable, cached exact-Z results) |
| `PrePass::SupportGeometry` (optional)   | `MeshIR`, `LayerPlanIR`, `RegionMapIR`, `SupportGeometryIR`        | `SupportGeometryIR` (host-committed), `SupportPlanIR` (guest-emitted) |
| `PrePass::Slice` (host-built-in)            | `MeshIR`, `LayerPlanIR`, `RegionMapIR`                             | `SliceIR`                                                           |
| `PrePass::SliceTransform` (module seam)  | `SliceIR`, `LayerPlanIR`, `RegionMapIR`, `MeshIR`                  | `SliceIR` (per-region polygon replacements; `infill_areas` synced)  |
| `PrePass::SlicePostProcess` (module seam)| `SliceIR`, `LayerPlanIR`, `RegionMapIR`, `MeshIR`                  | `SliceIR` (polygon replacements; fill buckets re-clipped)           |
| `Layer::PaintRegionAnnotation` (host no-op) | `SliceIR` (current layer)                                      | none (reserved boundary; a WASM module claiming the stage runs instead of the host built-in) |
| `Layer::Perimeters`                      | `SliceIR`, `PaintRegionLayerView`                                  | `PerimeterIR` (`feature_flags`, seam candidates, boundary metadata) |
| `Layer::PerimetersPostProcess`           | `PerimeterIR`                                                      | `PerimeterIR` (seam/geometry refinements)                           |
| `Layer::Infill`                          | `SliceIR` (infill areas and context)                               | `InfillIR`                                                          |
| `Layer::InfillPostProcess`               | `InfillIR`, `PerimeterIR` (partitioned per-role fill polygons), `RegionMapIR` | `InfillIR` (linked sparse polylines from `com.core.infill-linker`; `com.core.infill-gap-fill` then re-emits them and appends fill-side `GapFill` chains) |
| `Layer::Support`                         | `SliceIR`, `SurfaceClassificationIR`, `PaintRegionLayerView`, `SupportPlanIR` (optional, declared per module) | `SupportIR`                                                         |
| `Layer::SupportPostProcess`              | `SupportIR`, `SupportPlanIR` (read-only structural view; declared by `support-linker`) | `SupportIR`                                                         |
| `Layer::AnchoredEvents`                  | `LayerCollectionIR` anchored-event context                          | `LayerCollectionIR`                                                 |
| `Layer::PathOptimization`                | `PerimeterIR`, `InfillIR`, `SupportIR`                             | `LayerCollectionIR`                                                 |
| `PostPass::LayerFinalization`            | `Vec<LayerCollectionIR>`, Blackboard IRs                           | `Vec<LayerCollectionIR>` (may insert synthetic layers)              |
| `PostPass::GCodeEmit` (host-built-in)    | `Vec<LayerCollectionIR>`                                           | `GCodeIR`                                                           |
| `PostPass::GCodePostProcess`             | `GCodeIR`                                                          | `GCodeIR`                                                           |
| `PostPass::TextPostProcess`              | serialized G-code text                                             | serialized g-code text                                              |

### Cross-Stage Dependency Matrix (Scheduler-Relevant)

`X` indicates the consumer stage depends on data written by the producer stage.

| Producer \ Consumer   | MeshAnalysis | LayerPlanning | PaintSegmentation | SupportGeometry | RegionMapping | Slice | SliceTransform | SlicePostProcess | Perimeters | Infill | Support | PathOptimization | LayerFinalization | GCodeEmit |
|-----------------------|--------------|---------------|-------------------|-----------------|---------------|-------|----------------|------------------|------------|--------|---------|------------------|-------------------|-----------|
| MeshAnalysis          |              | `X`           | `X`               | `X`             |               |       |                |                  |            |        | `X`     |                  |                   |           |
| LayerPlanning         |              |               | `X`               | `X`             | `X`           | `X`   | `X`            | `X`              |            |        |         |                  |                   |           |
| PaintSegmentation     |              |               |                   | `X`             |               |       |                | `X`              | `X`        |        | `X`     |                  |                   |           |
| SupportGeometry       |              |               |                   |                 |               |       |                |                  |            |        | `X`     |                  |                   |           |
| RegionMapping         |              |               |                   |                 |               | `X`   | `X`            | `X`              | `X`        | `X`    | `X`     | `X`              |                   |           |
| Slice                 |              |               |                   |                 |               |       | `X`            | `X`              | `X`        | `X`    | `X`     |                  |                   |           |
| SliceTransform        |              |               |                   |                 |               |       |                | `X`              | `X`        | `X`    | `X`     |                  |                   |           |
| SlicePostProcess      |              |               |                   |                 |               |       |                |                  | `X`        | `X`    | `X`     |                  |                   |           |
| Perimeters            |              |               |                   |                   |               |       |                  |            |        |         | `X`              |                   |           |
| PerimetersPostProcess |              |               |                   |                   |               |       |                  |            |        |         | `X`              |                   |           |
| Infill                |              |               |                   |                   |               |       |                  |            |        |         | `X`              |                   |           |
| InfillPostProcess     |              |               |                   |                   |               |       |                  |            |        |         | `X`              |                   |           |
| Support               |              |               |                   |                   |               |       |                  |            |        |         | `X`              |                   |           |
| SupportPostProcess    |              |               |                   |                   |               |       |                  |            |        |         | `X`              |                   |           |
| PathOptimization      |              |               |                   |                   |               |       |                  |            |        |         |                  | `X`               |           |
| LayerFinalization     |              |               |                   |                   |               |       |                  |            |        |         |                  |                   | `X`       |

Notes:

- `RegionMapping` dependencies are execution-context dependencies (module selection and config views), not geometry mutation.
- `Layer::Infill` may consume `SliceIR` areas derived after perimeter planning; scheduler treats this as a read dependency on current-layer staged state.
- `PostPass::TextPostProcess` intentionally bypasses structured IR and should not be used by modules that can express behavior through `GCodeIR`.

---

## Data Ownership Rules

These rules are enforced by the host at runtime. Violations trap the WASM module.

| Data                                          | Owner                             | Module Access                                                   |
|-----------------------------------------------|-----------------------------------|-----------------------------------------------------------------|
| `MeshIR`                                      | Host (permanent)                  | Query-only via host-services API (raycasts, normals, bounds)    |
| `SurfaceClassificationIR`                     | Host Blackboard                   | Read-only view                                                  |
| `LayerPlanIR`                                 | Host Blackboard                   | Read-only view                                                  |
| `SupportPlanIR`                               | Host Blackboard                   | Read-only view (only modules that declare the read see it)      |
| `RegionMapIR`                                 | Host Blackboard                   | Read-only view (own region only)                                |
| Per-layer IR (Slice, Perimeter, Infill, etc.) | Per-layer arena                   | Read view of previous stages; write builder for declared output |
| `LayerCollectionIR`                           | Per-layer arena → Host after join | Read-only in PostPass                                           |
| `GCodeIR`                                     | Host PostPass buffer              | Write builder (GCodePostProcess only)                           |

### Optional SCAD ingress (`slicer-scad`)

`slicer-scad` (`docs/scad/adapter.md`) is an optional, engine-opaque geometry
ingress: it converts self-contained OpenSCAD source into checked `ExPolygon`
contours or an `IndexedTriangleSet`. It does **not** own any of the data above.

- It returns geometry only. `ObjectMesh`/`MeshIR` assembly, source-derived
  identity, object IDs, bed placement and material/colour assignment stay with the
  host — `assemble_object` (`crates/slicer-model-io/src/loader.rs`) remains the
  assembly owner under `docs/02_ir_schemas.md` § `ObjectMesh` Assembly Contract.
- It is default-off. A default workspace build does not compile the engine or its
  native kernel, and the crate has no SDK, runtime or Proptest edge.
- Its output types are existing IR types, so nothing here introduces an IR, WIT or
  schema version change.

---

## Private prepared-plan storage and atomic publication

`PreparedOwnerStore` (`crates/slicer-wasm-host/src/preparation_store.rs`)
owns one print's opaque prepared-plan bytes under private owner authority tied
to the frozen artifact. Staging is invocation-local and owner-private: `put`
accepts a complete piece once per unique name, with no append or replacement.
Names are nonempty, exact case-sensitive UTF-8 strings; whitespace and control
characters are not trimmed or normalized. Retained bytes are immutable copies
owned by the store, not by a module value or read handle.

Any failed `put` irreversibly poisons that invocation's output, even if the
module catches the error and returns success. `PreparationTransaction::finish`
publishes the complete collection and ready marker atomically only after a
successful preparation and validation. Returned errors, traps, unwinding,
dropped unfinished output/transactions, and rejected validators publish
nothing; unfinished staging is cleared and remains unready. Successful empty
output is a ready-empty plan, distinct from not-ready. An original module or
trap failure takes precedence over poison without discarding the recorded
writer fault.

The pre-ready `prepare_with_publication` hook on `FrozenPreparationBinding`
(`crates/slicer-wasm-host/src/preparation_native.rs`) exposes a read-only
`StagedPreparation` description: owner, declared views, and piece names/lengths.
It neither exposes a ready plan nor defines diagnostic geometry. This
geometry-free validation hook is row 06's extension seam before the same
atomic publication transition.

Disposal returns `Busy` while preparation or active call/read guards remain.
Once disposal succeeds, stored name and payload bytes are cleared and old
plan/piece handles' fallible access fails with `AccessDenied`; captured piece
length metadata remains readable. Handles retain no payload copies. Reads
are owner-wide and cursorless, not region/layer restricted: each request uses
its own offset and maximum count, with no shared cursor. Returned byte vectors
belong to callers and are outside retained-store accounting.

`PreparedPlanMetadata` (`crates/slicer-wasm-host/src/preparation_store.rs`)
exposes redacted metadata: module identity, phase/readiness, names/lengths,
separate staged/retained payload-byte and UTF-8-name-byte totals, accepted
`put_calls`, successful `read_calls`, `requested_read_bytes`,
`returned_read_bytes`, and adapter-boundary `prepare_invocations`.
The phase's type is `PreparationPhase` (`Unready`, `Staging`, `Ready`,
`Disposed`), and readiness is derived from it — `ready()` is exactly the
`Ready` phase rather than a separate flag, so the two can never disagree.
Conversions and additions are checked; transfer accounting updates commit
together or not at all. Requested bytes count the original maximum, while
returned bytes count the EOF-clipped transfer. No raw payload dump is exposed.
These counters do not measure allocator overhead or peak memory. This storage
contract does not implement row-04 typed projections, row-05 scheduling,
cancellation or release orchestration, or row-06 diagnostic geometry.

---

### Frozen preparation ownership (Normative — TASK-574 row 5)

Artifact selection precedes preparation ownership. An external same-ID
override suppresses the paired integrated native registration **before claim
arbitration**. The frozen binding keeps module ID, version and a deterministic
opaque artifact identity derived from the actual selected artifact. That same
native prepare/ordinary pair or selected component serves both preparation
and ordinary calls; a selected external component has no native surrogate.

Each print has its own private store and one prepared owner per eligible
frozen binding, prepared exactly once. Even concurrent prints selecting the
same identities never share plan storage. Published bytes are immutable,
owner-private memory; neither module instances nor call-local read adapters
own the retained plan. Stores remain alive through all real module calls and
the applicable synthetic anchored-host closure, then dispose after active
guards quiesce.

Retained payload/name bytes and returned-read transfer bytes are logical
production gauges, not allocator overhead, process memory or peak-memory
measurements. Post-disposal retained bytes are zero; this does not assert a
process-memory peak (see `docs/16_slicer_report.md`).

### Lightning private preparation migration

The legacy path is retired.
Lightning planning runs inside the selected `com.core.lightning-infill` artifact during `prepare_print`,
from typed committed preparation inputs: regions, region configs, and layer plan.
It publishes one module-private `lightning-layer-{global_layer_index}` piece per schedule layer;
ordinary `Layer::Infill` consumers require and decode their own layer's piece with the module's decoder.
Deleted surfaces are the host `commit_lightning_tree_ir_builtin` producer, `PrePass::LightningTreeGen`
and its `STAGE_ORDER` entry, `BlackboardPrepassSlot::LightningTreeIR`, and `BlackboardError::LightningTreeGeneration`;
the public `LightningTreeIR`/`LightningTreeEntry`/`CURRENT_LIGHTNING_TREE_IR_SCHEMA_VERSION` types;
the `lightning-tree-segments` WIT method and whole `slicer:lightning-queries` package;
and SDK `lightning_tree_segments_for`/`with_lightning_tree_ir` accessors.
Plan types live only as module-private `KernelPlan`/`PlanEntry`, never public IR.
This is recorded behavioural equivalence to the pre-migration producer: ownership moves with no intended output change,
not a canonical-parity claim; the recorded Gate A/B outcomes remain unchanged.

## Memory Model

```text
Host process memory layout:

┌─────────────────────────────────────┐
│ Static allocations (program lifetime)│
│  - MeshIR (loaded once)              │
│  - ExecutionPlan (frozen at startup) │
│  - WasmInstancePools                 │
│  - Blackboard (PrePass outputs)      │
└─────────────────────────────────────┘

┌─────────────────────────────────────┐  ← allocated before layer loop
│ LayerCollectionIR slots             │
│  Vec<Option<LayerCollectionIR>>     │
│  Size: N_layers * ~avg_layer_size   │
│  Written once per slot (no mutex)   │
└─────────────────────────────────────┘

Per rayon thread (N threads, N ≤ CPU cores):
┌─────────────────────────────────────┐  ← allocated per layer, freed after
│ LayerArena (plain struct of        │
│  Option<IR> slots; see             │
│  `LayerArena` in                    │
│  crates/slicer-runtime/src/        │
│  blackboard.rs)                    │
│  SliceIR, PerimeterIR, InfillIR,    │
│  SupportIR (intermediate, discarded │
│  once LayerCollectionIR is built)   │
└─────────────────────────────────────┘

Per WASM instance:
┌─────────────────────────────────────┐
│ WASM linear memory                  │
│  Module's own working memory        │
│  No shared memory with host         │
│  IR data crosses boundary as        │
│  serialized structs, not pointers   │
└─────────────────────────────────────┘
```

---

## Inter-Process Communication (Host ↔ Frontend)

The host emits a line-delimited JSON event stream during slicing. **For the
authoritative event schema, ordering guarantees, and transport details, see
`09_progress_events.md`.** The always-on event types are `phase_start`,
`phase_complete`, `layer_start`, `layer_complete`, `module_error`,
`validation_error`, and `slice_complete`. Four more — `stage_start`,
`stage_complete`, `module_start`, and `module_complete` — appear only on the
instrumented stream (`slice --instrument-stderr`; see `17_agent_debugging.md`).
The runtime emitter is implemented in
`crates/slicer-runtime/src/progress_events.rs`.

The frontend can also query the loaded modules' config schemas (one entry per
module, per field — `{key, type, values, default, display, group}`). The CLI
subcommand and JSON shape are implemented in `crates/pnp-cli/src/main.rs`
(`module config-schema` subcommand) and documented in `03_wit_and_manifest.md`
§ "Module Manifest Schema (TOML)".

#### CLI Output Lifecycle and Cancellation (packet 174)

`pnp_cli slice` writes the output artifact only after a successful pipeline
completion: the slice arm writes the file only when `run_slice` returns `Ok`,
so a cancelled run must leave the output path absent. Cancellation is
cooperative — a shared `AtomicBool` flag set by the OS signal handler
(CTRL_C/CTRL_BREAK on Windows, SIGINT on unix) or, behind the opt-in
`--cancel-on-stdin-eof` flag, by stdin EOF; the runtime checks it at phase
boundaries and per layer and returns without completing the pipeline. A
cancelled run emits a `cancelled` JSONL progress event (never followed by
`slice_complete`) and exits with the distinct documented code 130. Because the
output write happens only on `Ok`, no partial G-code file can exist on cancel;
the CLI's `remove_file` of the output path in the cancel path is defensive
only. Any future streaming writer must revisit this guarantee — it cannot rely
on write-after-`Ok` to keep the output path absent on cancel.

---

## Claim System

> **Where each facet of the claim system lives.** This section owns the concept
> and the normative **Allowed Claim Transition Matrix** (below). The manifest
> `[claims]` declaration syntax and the full known-claim catalog (including the
> five fill-role claims) live in `docs/03_wit_and_manifest.md` § "Known claim
> IDs"; the fill-role claim-holder config keys are `ResolvedConfig` fields plus
> the `internal_solid_fill_holder` extension key in `docs/02_ir_schemas.md`;
> runtime claim resolution, the DAG validation passes,
> and `effective_claim_holders()` are authoritative in
> `docs/04_host_scheduler.md` § "Claim Resolution with Runtime Disable Rules".

Claims are named exclusive resource slots. They prevent two modules from both trying to generate perimeters (or infill, or supports) for the same region simultaneously.

The full known-claim catalog — including the five fill-role claims
(`claim:top-fill` … `claim:sparse-fill`, `claim:internal-solid-fill`), `claim:raft-fill`, `claim:ironing`,
and `claim:infill-link` — lives in `docs/03_wit_and_manifest.md` § "Known claim
IDs". The legacy blanket claim `infill-generator` is **deprecated since
2026-06-09**; in-tree infill modules declare the per-role claims
instead. The `perimeter-generator` claim is resolved by the `wall_generator`
config key (`classic` or `arachne`) rather than by alphabetical first-winner
dedup — see `docs/04_host_scheduler.md` § "Claim Resolution with Runtime
Disable Rules".

A module may declare `holds = ["<claim-id>"]`. Only one module per region may
hold a given claim. If two modules both hold the same claim globally and no
region override resolves the conflict, the host rejects the configuration at
startup with a precise error.

Region overrides allow different claim holders per region:

```toml
# In print config:
[[region_override]]
modifier_mesh = "vase_top_modifier.stl"
module_overrides = { "claim:sparse-fill" = "com.community.gyroid-infill" }
```

### Claim Conflict Resolution (Normative)

Resolution order:

1. Apply global enable/disable rules.
2. Apply object-level overrides.
3. Apply region-level overrides.
4. Validate uniqueness for every `(layer, object, region, claim)`. Per-region uniqueness for support is enforced at the support-plan commit seam — the host aggregation merge point — not here. Production constructs only `ConflictScope::Global` claim holders, so the schedule-time per-region pass has no region ids to work with at startup.

Determinism constraints:

- A claim holder must be stable across layers for the same `(object, claim)` unless the stage explicitly supports temporal transitions.
- If two overrides of equal precedence select different holders for the same key, startup validation fails.
- If no holder remains for a required claim, startup validation fails.

**Tested and enforced boundaries.** `validate_startup_dag`
(`crates/slicer-scheduler/src/validation.rs`) receives caller-supplied
`claim_holders`; it has no module-disable input of its own, so the effective
universe — modules, holder observations and stage DAG nodes — must already have
removed disabled, shadowed or unloaded modules. A retained consumer that still
requires a removed module or capability then fails with `MissingDependency`
rather than resurrecting the disabled candidate. Claim observations are compared
as typed `(object_id, region_id, global_layer_index)` values; `ConflictScope`
promises no delimiter grammar, so identity is never reassembled from a
concatenated key. The validator keys the four non-transitionable rows
(`perimeter-generator`, `seam-placer`, `layer-planner`, `mesh-analyzer`) on the
object alone — one holder across every layer **and** region of that object —
while ordinary and transition-capable claims are compared only inside one typed
scope. `support-planner` is deliberately not in that stable set: family-scoped
planners are retained per family and paired with their renderer at dispatch time
(see `docs/04_host_scheduler.md` § "Planner-Renderer Pairing"). Property
`H-CLAIMS` (`docs/testing/properties.md#h-claims`, evidence in
[proptest-scheduler-evidence.md](testing/proptest-scheduler-evidence.md)) models
these rules independently and pins the negative mutations; it covers the public
validator contract, not live per-region support aggregation.

Worked example — valid:

- Object A uses `com.core.gyroid-infill` for `claim:sparse-fill` globally.
- Region override on object top selects `com.community.tpms`.
- Result: deterministic because each region resolves to one holder and the holder does not change across layers.

Worked example — invalid:

- Layer-range override selects `com.core.gyroid-infill` for layers `0..49` and `com.community.tpms` for `47..99` on same object claim.
- Result: rejected unless stage contract explicitly allows per-layer claim transitions.

#### Allowed Claim Transition Matrix

Unless explicitly listed as transition-capable below, the claim holder must remain stable across all layers for one `(object_id, claim)`.

| Claim                 | Allowed per-layer transition | Notes                                                                                   |
|-----------------------|------------------------------|-----------------------------------------------------------------------------------------|
| `claim:sparse-fill`   | Yes                          | Region-local transitions allowed when layer-range overrides do not overlap ambiguously. |
| `support-generator`   | Yes                          | Allowed for planned support strategy shifts across geometry phases.                     |
| `support-planner`     | No                           | PrePass global planner must be unique and stable; multi-layer propagation requires a single holder. |
| `perimeter-generator` | No                           | Must remain stable to preserve wall continuity assumptions.                             |
| `seam-placer`         | No                           | Must remain stable for seam scoring consistency.                                        |
| `layer-planner`       | No                           | PrePass global planner must be unique and stable.                                       |
| `mesh-analyzer`       | No                           | Classification baseline must not vary across layers.                                    |

Validation rule:

- If a claim is marked non-transitionable, any layer-varying holder selection is a startup validation error.

---

## Module Search Path

`pnp_cli` assembles module search roots from CLI flags, an env var, and
two platform defaults, in the priority order listed below. Within each disk
root the discovery contract is unchanged: `*.toml` manifests at the root
level or one subdirectory deep, each requiring a same-stem `*.wasm` companion.
Integrated modules are embedded manifest TOML registrations and have no
on-disk `.wasm`.
Assembly lives in `crates/slicer-scheduler/src/module_search_path.rs`
(`assemble_search_roots`); per-root scanning and intra-root `module.id`
deduplication live in `crates/slicer-scheduler/src/manifest.rs`
(`load_modules_from_roots`). Both are re-exported from `slicer_runtime::`, so
callers may reach them under either crate path.

### Priority tiers (highest first)

1. **`--module-dir <PATH>`** — CLI flag, repeatable; entries are taken in
   the order given on the command line.
2. **`SLICER_MODULE_PATH`** — env var, OS PATH-style list (split via
   `std::env::split_paths`). Entries are appended after all CLI dirs.
3. **`{config_dir}/modules/`** — resolved via
   `directories::ProjectDirs::from("", "", "modular-slicer").config_dir()`.
   On Linux this is `$XDG_CONFIG_HOME/modular-slicer/modules/` (typically
   `~/.config/modular-slicer/modules/`); on macOS,
   `~/Library/Application Support/modular-slicer/modules/`; on Windows,
   `%APPDATA%\modular-slicer\config\modules\`. Silently skipped if absent.
4. **`{executable_dir}/modules/`** — relative to the running binary via
    `std::env::current_exe()`. Silently skipped if absent.
5. **Tier 5: integrated modules** — embedded manifest TOML registrations (no on-disk
   `.wasm`), loaded last via `load_modules_from_roots_with_integrated` after
   the four disk tiers.

Tiers 3 and 4 are omitted entirely when `--no-default-module-paths` is
passed. Tiers 1 and 2 always apply.

### Canonical-path deduplication of roots

Before scanning, the assembled list is deduplicated by canonical absolute
path (`std::fs::canonicalize`; falls back to `std::path::absolute` for
paths that do not yet exist on disk). The first occurrence of each path
wins; later duplicates are dropped silently. This is a user-friendly
dedup, not a configuration error.

### Intra-root `module.id` deduplication

After roots are assembled, `load_modules_from_roots` walks them in order
and dedups discovered modules by `module.id`. The first root's module
wins, and later duplicates emit a `DiagnosticLevel::Warning` on stderr.
When an external (disk) module wins dedup over an integrated registration
with the same id, the warning reads `external module {id} shadows integrated
module {id}` (level `Warning`, field `module.id`). This is independent of
(and runs after) the canonical-path dedup above. When the integrated registry
is empty (the default), `load_modules_from_roots_with_integrated(roots, &[])`
is a strict identity with `load_modules_from_roots(roots)`.

Integrated and WASM dispatch share the SDK view-construction authority:
`SliceRegionView::from_ir` and `PerimeterRegionView::from_ir`. The WASM leg
adapts those shared SDK views to WIT resources, while the native leg consumes
the same views directly.

### Per-root scan failures are non-fatal

Tiers 3 and 4 pre-filter with `.is_dir()` before ever handing the path to
the scanner (see above). Tiers 1 and 2 do **not** get that pre-filter —
an explicit `--module-dir`/`SLICER_MODULE_PATH` entry is handed to the
scanner as-is. If a root then turns out to be unreadable (nonexistent,
permission denied, not a directory), `load_modules_from_roots` does not
abort the whole load: it records a `DiagnosticLevel::Error` diagnostic
naming that root and continues scanning the remaining roots. The load
only returns a hard `Err` when a *manifest file* discovered inside an
otherwise-readable root fails to ingest (malformed TOML, schema
violation, missing companion `.wasm`) — a different, per-file failure
class from a per-root scan failure.

### Per-root layout

Each loadable module directory must contain:

- `<module-name>.wasm` — compiled WASM component
- `<module-name>.toml` — manifest

Modules may live flat at the root or nested one level deep in
subdirectories (the layout used by `modules/core-modules/`). The scanner
recognises both; `Cargo.toml` files inside subdirectories are excluded.

### Producing the tier-4 layout: `cargo xtask dist`

`cargo xtask dist` is the canonical way to assemble the
`{executable_dir}/modules/` layout for shipping. It rebuilds every
core-module guest WASM, builds `pnp_cli` (release by default; `--debug`
opt-in), wipes `target/dist/<edition>/`, and stages:

```text
target/dist/<edition>/
├── pnp_cli[.exe]
└── modules/
    └── <module-name>/
        ├── <module-name>.toml
        └── <module-name>.wasm   (one subdir per staged core module)
```

Because tier 4 of the search path resolves to `current_exe()/modules/`,
running `target/dist/<edition>/pnp_cli` with no `--module-dir` flags discovers all
staged modules automatically. Test-guests under
`crates/slicer-wasm-host/test-guests/` are filtered out — the bundle
contains shippable core modules only.

The wipe-then-stage step guarantees deleted or renamed core modules do
not linger in old dist bundles. Implementation lives in
`xtask/src/dist.rs` and reuses `build_guests::discover_guests` so the
shipped set tracks the same validated walk used by `cargo xtask
build-guests`.

The `--edition <developer|hybrid|integrated>` flag selects the distribution
edition and defaults to `developer`; each edition is written under
`target/dist/<edition>/`. The staged external set is the exact complement of
the edition's integrated set, and any violation of that disjointness is a
hard `dist` failure rather than a warning.

Edition selection is defined by the committed `dist/editions.toml` (schema
version 1), which provides the `developer`, `hybrid`, and `integrated` edition
keys through `integrate_all` and `integrated_modules`. The developer edition
sets `integrate_all = false` with no integrated modules, the hybrid edition
integrates exactly the modules named in its `integrated_modules` array, and
the integrated edition sets `integrate_all = true`. As of packet 205b the
integrated edition builds: every registered core module is integrated and
nothing is staged externally. The hybrid membership is finalized by profiling and lives only in this config. Every `integrated_modules` name is a module
directory name shared by `modules/core-modules/<name>`, its
`slicer-integrated-modules` Cargo feature, and the staged `<name>.wasm` and
`<name>.toml` stems. `xtask::editions::load_editions` reads and validates this
configuration before `cargo xtask dist` stages the selected layout.

The `dist/editions.toml` evidence block must record, for every Hybrid-integrated
module, its ADR-0055 guest-fuel result, profiling-off wall-clock result, model,
exact command, and measured run-to-run spread. Each integrated module is
enabled in `pnp-cli` through `integrated-<name>`, whose body delegates to
`slicer-integrated-modules/<name>`; the `integrated-` prefix is the only
transformation. `cargo xtask dist --plan` is a no-build command that emits one
tab-separated `<kind>\t<value>` record per line, with kinds `edition`, `out_dir`,
`features`, `integrated`, and `external`; output is sorted and has no header.

### Diagnostics

Setting `SLICER_DEBUG_PATHS=1` causes the host to print the assembled
roots on stderr in priority order before module discovery begins.


## Crate Responsibilities — `slicer-core`

`slicer-core` owns per-layer polygon-op primitives used across the pipeline.
Packet 103 added the following (each in its own module under `crates/slicer-core/src/`):
`offset2_ex` (two-step inset/outset for robust contour shrinkage) and
`keep_largest_contour_only` (post-clip island filter) in `polygon_ops.rs`,
`medial_axis` (skeleton extraction for thin-wall detection) in `medial_axis.rs`,
`polygon_tree`/`build_polygon_tree` (nested contour hierarchy builder) in `polygon_tree.rs`,
and the OrcaSlicer-faithful ray-cast API (`Vec2`, `Ray`, `RayHit`, `ray_to_polygons`,
`closest_point_on_segment`, `closest_point_on_polygons`) in `geometry.rs` (a single file,
not a directory). These are the canonical host-side implementations; guests must not duplicate them.

Packet 105 added two further modules to `crates/slicer-core/src/`:
`flow` (`line_width_to_spacing` — converts a nominal line width to the OrcaSlicer-parity
centre-to-centre wall spacing used during classic perimeter generation) and
`perimeter_utils` (`wall_sequence_reorder` — reorders a `Vec<WallLoop>` from
generation order into the configured `wall_sequence` print order:
`OuterInner`, `InnerOuter`, or `InnerOuterInner`). Per ADR-0011, perimeter modules
own wall sequencing; the in-module wall tree is discarded after `wall_sequence_reorder`
returns and the ordered `Vec<WallLoop>` is committed to `PerimeterIR`.

Packet 17 moved the shared area measures to `slicer_ir::polygon_measure` and the
region-map contributor aggregate to `slicer_ir::region_map_contributors`;
`slicer_core::polygon_ops` retains its public area paths as delegating wrappers.
For bridge flow, `slicer_core::flow::bridge_flow_factor` is the single owner of
the gyroid-infill, rectilinear-infill, and wave-overhangs thread-base/emitted-bead
derivation. Classic-perimeters and arachne-perimeters deliberately retain their
direct `bridging_flow` perimeter calls because their thread and bead semantics
differ from those infill sites.

Packet 110 added three further modules to `crates/slicer-core/src/`, laying the M2
real-Arachne foundations:
`voronoi` — thin wrapper around the `boostvoronoi` crate; `voronoi_from_segments`
builds a `HalfEdgeGraph` from input segments; host-algos gated (not available in WASM
guests). `skeletal_trapezoidation` — Orca-shaped half-edge graph
(`SkeletalTrapezoidationGraph`) built on top of `voronoi`'s output, carrying per-edge
`r_min`/`r_max`/`central` fields; also includes `discretize_parabolic_edge` for
converting parabolic Voronoi edges to polylines; host-algos gated. `arachne::preprocess`
— the 9-stage Arachne input-outline preprocessing pipeline (`preprocess_input_outline`)
ported from OrcaSlicer's `WallToolPaths.cpp`, plus `preprocess_per_color_inputs` for
MMU per-color boundary validation; NOT host-algos gated (pure polygon math).

Packet 111 added `beading` to `crates/slicer-core/src/`, completing the M2
BeadingStrategy stack: the `BeadingStrategy` trait (`beading/mod.rs`, carrying
`compute`, `optimal_bead_count`, `get_transition_thickness`, `optimal_thickness`)
plus five decorator strategies — `DistributedBeadingStrategy` (Gaussian-weighted
width distribution, the base of the chain), `RedistributeBeadingStrategy`
(preserves outer-wall width consistency), `WideningBeadingStrategy` (thin-feature
single-wall regime), `OuterWallInsetBeadingStrategy` (outer-wall toolpath offset),
and `LimitedBeadingStrategy` (max-bead-count cap with internal zero-width
sentinel bookkeeping, stripped before external output via a separate
`compute_and_strip` entry point — see the sentinel-strip decision in
`docs/DEVIATION_LOG.md`) — composed in that order by
`BeadingStrategyFactory::create_stack` (`beading/factory.rs`). Pure data in/out
(`thickness`/`bead_count` → `Beading`). Packet 112 wired the stack end-to-end through
`skeletal_trapezoidation::assign_bead_counts` and `arachne::generate_toolpaths`, and
Packet 113b tightened the topology with the quad/rib pass and faithful
`generateTransitionMids`/`applyTransitions` propagation, but its own
"faithful `connectJunctions`" claim did not actually cover graph
construction — the underlying `next`/`prev`/`twin` topology was still a
verbatim per-cell Voronoi DCEL copy, wrong for spine-walking at junctions.
Packet 113c superseded that with a faithful per-cell graph-construction
port (`constructFromPolygons`/`transferEdge`/`makeRib`) plus a real
quad-chain `connectJunctions` stitch in `generate_toolpaths.rs`, and is
what actually closes M2's structural-parity claim (see
the faithful graph-construction correction, which supersedes the earlier
topology records in `docs/DEVIATION_LOG.md`). M2 topology
chain complete — P110/P111/P112/P113a/P113b/P113c.

---

## `PostPass::LayerFinalization` Module Constraint

Modules declaring `stage = "PostPass::LayerFinalization"` must set:

```toml
[hints]
layer-parallel-safe = false   # enforced — the host emits a warning if true is set
```

The host instantiates exactly one WASM instance for finalization modules regardless of CPU count. These modules are never pooled.

---

## Seam-First Aligned Default and Continuous Wall Projection (packet 180)

`seam-placer` (stage `Layer::PerimetersPostProcess`) consumes the host-injected
`SeamPlanIR` produced by the `PrePass::SeamPlanning` stage (`seam-planner-default`)
and projects each planner target onto the final wall geometry. The default
`seam_position` for both modules is **`aligned`**, matching OrcaSlicer's canonical
`spAligned` default (see `docs/adr/0046-aligned-seam-in-seam-planning-prepass.md`
amendment recorded in the ADR itself).

The `aligned` mode performs **continuous projection** rather than vertex-only
snap: when the planner's target does not coincide with an existing wall-loop
vertex, `seam-placer::project_onto_wall_segment` projects it onto the nearest
point of the final wall segment, inserts a new point at parameter `t ∈ (0, 1)`,
interpolates `feature_flags` and `width_profile.widths` linearly from the
segment endpoints, and re-closes the loop. The parallel cardinality invariant
(`feature_flags.len() == path.points.len() == width_profile.widths.len()`) is
preserved after insertion.

When no `SeamPlanIR` entry matches an active region in aligned mode,
`seam-placer` emits `ModuleError::non_fatal(code: 6, message: "missing seam
plan entry (layer, object, region_id, variant_chain=[])")` and applies the
canonical local-candidate selection as a degraded fallback while preserving
all wall loops. Degenerate empty wall loops (no points) emit
`ModuleError::non_fatal(code: 7, ...)` without panicking and the empty loop
is preserved. The slice continues with degraded status. Wall preservation is
unconditional: every region's walls reach the output regardless of seam
state, missing plan, or degenerate geometry.

---

## Shared committed preparation input backing

`slicer_wasm_host::preparation::CommittedPreparationInputs::new`
(`crates/slicer-wasm-host/src/preparation_input.rs`) accepts the committed products:

```rust
new(
    mesh: Arc<MeshIR>, layers: Arc<LayerPlanIR>, slices: Arc<Vec<SliceIR>>,
    region_map: Arc<RegionMapIR>, surface: Option<Arc<SurfaceClassificationIR>>,
    seam: Option<Arc<SeamPlanIR>>, support_analysis: Option<Arc<SupportAnalysisIR>>,
    support_geometry: Option<Arc<SupportGeometryIR>>,
    support_plan: Option<Arc<SupportPlanIR>>,
)
```

The backing retains these original immutable Arc products without cloning their
contents; `canonical_bounded_batches`
(`crates/slicer-wasm-host/tests/contract/whole_print_input_tdd.rs`) instruments real
Arc identity. It contains no live Layer arenas or future output slot. Calls do
not copy per-layer whole prints: each batch materializes only requested records;
settings, envelope, and raft-plan metadata remain in the shared backing.

Presentation follows schedule order (increasing index, exact supplied Z), then
the full key `(global_layer_index, object_id, region_id, variant_chain)` under
native `PaintValue` total order: Flag < Scalar < ToolIndex < Custom, scalar
`total_cmp`, and exact Custom string order. Object maps sort by id, support
keyed maps by full key, and seam entries by full `RegionKey`. Plan entries sort
by signed global index/object/region/family, with original input index as the
deterministic tie-breaker. Carrier `entry_index` always refers to retained input
order, never a renumbered presentation ordinal.

Batch offset is an ordinal in this stable presentation: `offset == len` yields
an empty batch; `offset > len` returns `RangeError`. Count is clipped before
checked end arithmetic. There is no cursor. Support-analysis applies offset and
count independently to each sorted collection, without zip loss.
Owner vocabulary, requirements, and selection prevalidation belong to
`PreparationInputData::from_committed`
(`crates/slicer-wasm-host/src/preparation_input.rs`); runtime scheduling is not
part of this backing contract.
