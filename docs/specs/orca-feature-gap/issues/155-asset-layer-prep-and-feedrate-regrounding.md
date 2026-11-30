# 155 asset — Re-grounding `layer-module-preparation` (ADRs 0066/0071/0073/0074) and feedrate (`ADR-0072`) against the merged tree

Produced by [ticket 155](./155-reground-layer-preparation-and-feedrate-on-map-and-open-tickets.md).
Verified directly against the merged tree at **`9efb3050`** (`origin/master` `4dcc2e32` + tickets
`151`/`162`/`163`/`154`).

Every symbol, count and behaviour below was read from primary sources in the tree, or from the
designated canonical oracle `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` (re-derived at
claim time; the path still exists and still carries `src/libslic3r/PrintConfig.cpp`). Counts are
**ledger facts** — re-derive before relying on them after further commits.

This asset is **read-only research output**. It does not edit `map.md` and does not resolve tickets
`133`, `134`, or `148`; it supplies the premise corrections those tickets need.

---

## Executive summary — dispositions for [ticket 156](./156-reconcile-map-notes-stale-warnings-and-remaining-open-tickets.md)

| Target | Pre-realignment premise | Current tree reality (`9efb3050`) | Disposition |
| --- | --- | --- | --- |
| **Map Note — "analysis + apply" idiom is `LightningTreeIR` → `lightning-infill`** | A cross-layer pass decomposes into a public prepass IR consumed by a layer-stage guest through `LayerStageInput`. `LightningTreeIR` is the flagship example. | **Retired.** `LightningTreeIR` has **zero** occurrences under `crates/*/src` and `modules/*/src`. `PrePass::LightningTreeGen` is gone from `STAGE_ORDER`; `LayerStageInput` has no `lightning_tree_ir` field. `lightning-infill` now declares `[preparation]` and plans in `LightningInfill::prepare_print` (`modules/core-modules/lightning-infill/src/preparation.rs`). `SeamPlanIR`, `SupportPlanIR`, `SurfaceClassificationIR` **do** still ship as public prepass IRs consumed via `LayerStageInput` — the idiom survives, the example does not. | **Rewrite.** Keep the analysis+apply teaching; replace the worked example with a live one and add the new private-preparation seam. Exact text in [§ A7](#a7-exact-mapmd-notes-edits). |
| **Map Note — "Before correcting a tier-table owner away from a module…"** | Its checklist item 3 asks "does it decompose into analysis + apply"; its example is `LightningTreeIR → lightning-infill`. | Checklist items 1, 2 and 4 stand unchanged. Item 3's worked example is retired. A **third** seam now exists between "public prepass IR" and "host built-in": private `LayerPreparation::prepare_print`. | **Narrow** the example; widen the checklist to four seams ([§ A3](#a3-the-replacement-architectural-rubric)). |
| **Open ticket [148](./148-rule-slice-mutating-pass-home.md)** | Finding 3 lists `LightningTreeGen` among the prepass consumers that read committed `SliceIR`. | `PrePass::LightningTreeGen` does not exist. The list is now `OverhangAnnotation`, `ShellClassification`, `SupportAnalysis`, `SupportGeometry` — all four still run before `Layer::SlicePostProcess`, so the **argument stands** with one name removed. | **Update premise** (drop `LightningTreeGen`), keep the ticket open and HITL. [§ A4](#a4-ticket-148--premise-updates). |
| **Draft packet `orca-feature-gaps_52_interlocking-beams-slice-postprocess`** | Uses `LightningTreeIR` as its worked example for "how a prepass IR is registered end to end", and as the precedent for a prepass IR reaching a layer module without a declared read. | Both citations are **dead**: no `LightningTreeIR`, no `LayerStageInput.lightning_tree_ir`. The design's *seam choice* (`Layer::SlicePostProcess` + narrow writes) survives; its *IR precedent* does not. Worse, the lattice is single-consumer, so private `prepare_print` is now the cheaper seam by the rubric. | **Re-author Step 5 and AC-16**; re-justify the new public IR against `prepare_print`. [§ A5](#a5-packet-306--premise-updates). |
| **ADR-0071 (`[[region_split]]` vs `paint_only`)** | Packet 92's dispatch filter still gated dispatch on declaration presence. | **Landed and live.** `paint_only` is parsed (`LoadedModule::paint_only`), the fail-closed guard `LoadErrorKind::PaintOnlyWithoutRegionSplit` exists, `seed_core_region_splits` is gone, and the live predicate is `paint_allows_layer` (`crates/slicer-wasm-host/src/selection.rs`). **No core module sets `paint_only`** — correct, and load-bearing for `fuzzy_skin`'s `apply_to_all`. | **No Map Note change needed.** Record in 158 that the named draft packets carry no stale premise of this kind. |
| **ADR-0073 (full-chain identity)** | `SupportAnalysisIR::family_assignments` was keyed on `(object_id, region_id)`; specialist query packages were unversioned. | **Landed and live.** `family_assignments: BTreeMap<SupportSourceKey, String>` keyed on `(object_id, region_id, variant_chain)`; `SeamPlanIR`'s entries key on `RegionKey` including the chain; versioned `slicer:support-queries@1.0.0`. | **No Map Note change needed.** The seam-plan painted-variant fog patch's *identity blocker* is gone; whether the planner *emits* those entries was **not measured here** ([§ A6](#a6-adr-0071--adr-0073-effects-on-the-named-draft-packets)). |
| **Open ticket [133](./133-retire-invented-speed-maxima-on-module-owned-speeds.md)** | Three module-owned speed rows carry an invented `max = 300.0`; decide per key. | **Stands exactly.** All three rows still carry `max = 300.0`; none of the three keys is in `SPEED_KEYS`. Premise intact — **no change** beyond adding the ADR-0072 constraint ([§ B3](#b3-ticket-133--premise-updates)). |
| **Open ticket [134](./134-retire-classic-perimeters-speed-factor-bases.md)** | `speed / BASE_SPEED` double-counts; "right by coincidence against the host base 60.0", emitting `F = 60·60·1.0 = 3600`. | **Defect stands; arithmetic is wrong.** `BASE_SPEED = 50.0` and `configured_speed_factor` still divide by it. But the live emitter base is **50.0**, not `FeedrateConfig::default()`'s 60.0, because `FeedrateConfig::from_raw_config(&expanded_global_source)` reads `ResolvedConfig::to_config_map()`'s 50.0. Default output is **F3000**, not F3600. An AUTO branch (`speed == 0.0` ⇒ factor `1.0`) landed under ADR-0072. | **Premise correction required.** [§ B4](#b4-ticket-134--premise-updates). |
| **Map Note — "manifest `default =` is DEAD for a `ResolvedConfig` plain key"** | Written for module manifests. | **Stands** (ticket 154 re-grounded it). This ticket found a **sibling instance** on two rows of `docs/config/host-keys.toml`'s `[speeds]` table, where the doc lock mirrors `FeedrateConfig::default()` but the `ResolvedConfig` typed field wins. | **Add one sentence**, do not rewrite. [§ B2](#b2-the-doc-lock-misses-the-two-typed-speed-keys). Filed as [ticket 164](./164-align-typed-wall-speed-defaults-and-decouple-the-speed-doc-lock.md). |
| **`perf-vs-orca` changed the speed/emitter contract** (ticket 155's own premise) | — | **Falsified.** No `perf-vs-orca` commit touched `crates/slicer-gcode/src/emit.rs` or `crates/slicer-ir/src/feedrate.rs` with a feedrate semantics change. The only relevant emitter-adjacent commit is `70f00731 fix(feedrate): allow the ADR-0072 AUTO sentinel on three speed keys`, which is `config-scope-resolution` follow-up, not `perf-vs-orca`. | **Record the falsification**; the Phase-2 speed-packet checklist is [§ B6](#b6-what-every-phase-2-speed-packet-must-design-against). |

---

# Part A — `layer-module-preparation` (ADRs 0066, 0071, 0073, 0074)

## A1. What actually shipped

### A1.1 Private preparation is production, not a pilot

`LayerPreparation` is a real trait with one required method:

- `LayerPreparation::prepare_print(input: &PrintPreparationInput, output: &mut PreparedPlanOutput) -> Result<(), ModuleError>` (`crates/slicer-sdk/src/preparation.rs`). The doc comment states "there is no default", and a `compile_fail,E0046` doctest proves it.
- The WIT export is `prepare-print: func(input: print-preparation-input, output: prepared-plan-output) -> result<_, module-error>` (`crates/slicer-schema/wit/deps/layer-preparation/layer-preparation.wit`).
- A module opts in through a top-level `[preparation]` manifest table with `interface`, `input_reads`, and `views` (`modules/core-modules/lightning-infill/lightning-infill.toml`).
- Participation is decided by the committed selection index, not by stage: `docs/04_host_scheduler.md` records the predicate as `selection.invoke && !selection.targets.is_empty()`, and `crates/slicer-wasm-host/src/dispatch.rs` gates on `!selection.invoke`. **A preparation-capable module may therefore sit on any Layer stage**, not only `Layer::Infill`.
- The lifecycle (`crates/slicer-runtime/src/preparation_lifecycle.rs`, `PrintPreparationScope`) runs every required preparation once, for the whole print, after the relevant PrePass products are committed and **before any Layer invocation** (`docs/specs/layer-module-preparation-plan.md` § "Scheduling and input visibility").

**The plan is not IR.** `prepare_print` writes named opaque byte pieces through `PreparedPlanOutput`; the host retains bytes and hands fresh call-local views back to the same owner. There is **no** channel from `prepare_print` to the blackboard: `PrepassStageOutput` (`crates/slicer-core/src/stage_io.rs`) has no plan variant, and `prepare_print` cannot call `Blackboard::replace_slice_ir`.

`docs/07_implementation_status.md` records `TASK-577` as implemented (not a pilot); ADR-0066's "PILOT evidence only" paragraph describes the earlier `layer-module-preparation_02` capability pilot and is superseded in practice by `TASK-577`.

### A1.2 `LightningTreeIR` and its whole path are deleted

Measured with `rg` over the whole workspace at `9efb3050`:

| symbol | occurrences in `crates/*/src` + `modules/*/src` |
| --- | --- |
| `LightningTreeIR` | **0** |
| `LightningTreeEntry` | **0** |
| `LightningTreeGen` | **0** |

Still listed as `STAGE_ORDER` (`crates/slicer-scheduler/src/execution_plan.rs`) entries: `PrePass::MeshAnalysis`, `LayerPlanning`, `SeamPlanning`, `PaintSegmentation`, `RegionMapping`, `Slice`, `OverhangAnnotation`, `ShellClassification`, `SupportAnalysis`, `SupportGeometry`, then the Layer and PostPass stages. **There is no `PrePass::LightningTreeGen`.**

`LayerStageInput` (`crates/slicer-wasm-host/src/binding.rs`) carries `seam_plan`, `support_plan`, `region_map`, `slice`, `perimeter`, `layer_collection`, `surface_classification`, `prepared_regions`, `prepared_perimeter_source_regions`, `infill` — and **no** `lightning_tree_ir`.

`docs/02_ir_schemas.md` § "Lightning legacy IR retirement" and `docs/04_host_scheduler.md` § "Lightning selection-driven preparation" already record the deletion correctly. **The Map Note is the stale artifact here, not the docs.**

### A1.3 The public-prepass-IR idiom survives — minus its flagship

`PrepassStageOutput` (`crates/slicer-core/src/stage_io.rs`) variants, all live:

`SurfaceClassification(Arc<SurfaceClassificationIR>)`, `LayerPlan(Arc<LayerPlanIR>)`, `SeamPlan(Arc<SeamPlanIR>)`, `SupportPlan(Arc<SupportPlanIR>)`, `RegionMap(Arc<RegionMapIR>)`, `SupportGeometry(Arc<SupportGeometryIR>)`, `MeshAnalysisAuxiliary(Arc<MeshAnalysisAuxiliary>)`.

So three of the four examples in the stale Note still hold: `SeamPlanIR` and `SupportPlanIR` arrive on `LayerStageInput`; `SurfaceClassificationIR` arrives on `LayerStageInput` **and** is read by the host `PrePass::OverhangAnnotation`. What died is the fourth.

### A1.4 `Layer::SlicePostProcess` has zero production occupants

`rg -l 'id = "Layer::SlicePostProcess"' modules/` returns nothing. Per-stage module census over `modules/core-modules/*/*.toml`:

```
6  Layer::Infill
2  Layer::Perimeters
2  Layer::PerimetersPostProcess
2  Layer::Support
1  Layer::InfillPostProcess
1  Layer::PathOptimization
1  Layer::SupportPostProcess
1  PrePass::LayerPlanning
1  PrePass::SeamPlanning
2  PrePass::SupportGeometry
4  PostPass::LayerFinalization
1  PostPass::GCodePostProcess
```

Two stages already host two modules each (`Perimeters`, `PerimetersPostProcess`, `Support`, `SupportGeometry`) — both pairs by **narrow writes**, which is the mechanism ticket 148 needs.

---

## A2. The stale Map Note, clause by clause

The Note currently reads (map.md, "Checklist before writing 'the tier table's owner cannot work'", item 3, plus the preceding paragraph):

> … the established idiom for that shape is a prepass IR consumed by a layer-stage guest (`LightningTreeIR` → `lightning-infill` via `LayerStageInput`; likewise `SeamPlanIR`, `SupportPlanIR`, `SurfaceClassificationIR`), not a wholly host-side pass.

| clause | verdict |
| --- | --- |
| "the established idiom for that shape is a prepass IR consumed by a layer-stage guest" | **Still true for public IRs**; **no longer the only idiom** — private `prepare_print` now exists and is the default for single-consumer plans. |
| "`LightningTreeIR` → `lightning-infill` via `LayerStageInput`" | **False.** Symbol deleted; the module plans in `prepare_print` and reads its own private pieces. `LayerStageInput` has no such field. |
| "likewise `SeamPlanIR`, `SupportPlanIR`, `SurfaceClassificationIR`" | **True.** All three are live `PrepassStageOutput` variants and (for the first two) `LayerStageInput` fields. |
| "not a wholly host-side pass" | **Still the point**, but it now has a weaker competitor: a *host built-in* is correct when the pass mutates blackboard IR (see rubric seam 3), and that is not a violation of modularity. |

The checklist's items 1, 2 and 4 are unaffected by any ADR in the merge window and should stay:

1. name the exact stage, not "a module";
2. read that stage's commit variant and ask whether it can express your output;
3. *(rewrite — see § A3)*;
4. check narrow dotted write paths before re-homing a colliding module.

Item 2's wording "read that stage's commit variant" is worth keeping verbatim: it is exactly the check that packet 306's earlier revision failed (it applied a `PrepassStageOutput` limitation to a Layer stage).

---

## A3. The replacement architectural rubric

**The design question is not "is the work cross-layer?" but "who consumes the result, and is the result a plan or IR?"** Four seams exist. Pick the cheapest one that satisfies the consumer set.

### Seam 1 — private `LayerPreparation::prepare_print`

*Choose when:* the plan is consumed by **exactly one module** — its own owner — and the output is a **plan**, not IR.

*Shape:* `[preparation]` in the manifest (`interface`, `input_reads`, `views`); `prepare_print` publishes named opaque pieces; the same module's Layer-stage invocation opens them.

*Reads:* declaration-gated typed PrePass products (`layer_plan`, `slices`, `region_map`, shell/bridge/seam/support views) plus selected targets and the module's effective config. Declaration is the access check: an undeclared read is an error, not an empty option.

*Writes:* module-private byte pieces only. **No blackboard IR, no slice mutation, no WIT record.**

*Cost:* one trait impl, one manifest table, one decoder inside the module. **No** schema constant, **no** WIT record, **no** `LayerStageInput` field, **no** new stage.

*Shipped example:* `LightningInfill::prepare_print` (`modules/core-modules/lightning-infill/src/preparation.rs`), `[preparation] input_reads = ["layer_plan", "slices", "region_map"]`.

*Do not choose* when another module must read the plan, or when a host algorithm consumes it. There is no provider resolution and no shared catalog — by design (ADR-0066 § Why this shape).

### Seam 2 — public prepass IR

*Choose when:* the analysis is whole-print **and** at least one of:

- more than one module consumes it;
- it is a cross-boundary contract that needs a schema version (a WIT record with `schema_version`);
- a host algorithm consumes it.

*Shape:* a `PrepassStageOutput` variant in `crates/slicer-core/src/stage_io.rs`; a WIT record; a `LayerStageInput` field for layer-stage consumers; a versioned specialist query package when the consumer needs object-wide geometry rather than the full IR.

*Shipped examples:* `SeamPlanIR` → `LayerStageInput.seam_plan`; `SupportPlanIR` → `support_plan`; `SurfaceClassificationIR` → `surface_classification` **and** read by `PrePass::OverhangAnnotation`; `RegionMapIR`; `LayerPlanIR`; `SupportGeometryIR`. Specialist package: `slicer:support-queries@1.0.0` plus `exact-z-support-query` (`crates/slicer-schema/wit/deps/prepass-support-geometry/prepass-support-geometry.wit`).

*Cost:* schema constant, WIT record, host `bindgen!` + guest macro bindings, `LayerStageInput` field, and (today) a guest rebuild. Packet 306 prices this honestly as "the real cost of this design, and it is not small".

*Do not choose* for a single-consumer plan. That is seam 1's job, and seam 2 buys nothing the owner can use.

### Seam 3 — host built-in prepass

*Choose when:* the pass **mutates blackboard IR itself** (not a plan for a module) and must complete before any consumer starts.

*Shape:* `run_builtin_stage` in `crates/slicer-runtime/src/prepass.rs`; a `STAGE_ORDER` entry; a matching entry in the **test-local** `HOST_ONLY_STAGES` const (`crates/slicer-scheduler/tests/contract/stage_list_consistency_tdd.rs`) and **absence** from `slicer_schema::VALID_STAGES`.

*Shipped examples:* `PrePass::Slice`, `PrePass::OverhangAnnotation`, `PrePass::ShellClassification` (`commit_shell_classification_builtin`, `crates/slicer-runtime/src/slice_postprocess_prepass.rs` — the clone-mutate-`replace_slice_ir` precedent), `PrePass::SupportAnalysis`, `PrePass::RegionMapping`.

*Capability asymmetry — state it precisely:* `PrepassStageOutput` has **no `SliceIR` variant**, so a *module* prepass cannot mint or replace slices. A *host built-in* calls `Blackboard::replace_slice_ir` (`crates/slicer-runtime/src/blackboard.rs`) directly and can. That asymmetry is real, prepass-only, and says nothing about `Layer::SlicePostProcess`.

*Do not* generalise "a prepass cannot write slices" into "slice work is host-side". Ticket 96 was corrected for exactly that. The `replace_slice_ir` guard `LayerStageCommit`/`layer_outputs` debug assertion is about ordering, not permission.

### Seam 4 — `Layer::SlicePostProcess`

*Choose when:* the pass rewrites a layer's own footprint **per layer**, after every whole-print pass, and the result is that region's new polygons.

*Shape:* `LayerStageCommit::SlicePostProcess { polygon_updates: Vec<(RegionKey, Vec<ExPolygon>)>, path_z_updates }` (`crates/slicer-ir/src/stage_io.rs`), merged by replacing `existing.regions[ridx].polygons` in `crates/slicer-runtime/src/layer_executor.rs`.

*Hard constraint:* the stage tolerates **at most one coarse** `SliceIR` mutator. `EdgeReason::IrWriteRead` (`crates/slicer-scheduler/src/dag.rs`) fires when `reader.ir_reads()` **exactly** contains the writer's write path, so two modules each declaring `reads = ["SliceIR"]` / `writes = ["SliceIR"]` produce edges in both directions and `validate_cycles` (`crates/slicer-scheduler/src/validation.rs`) yields `SchedulerError::CyclicDependency`. A second occupant must declare narrow writes — `writes = ["SliceIR.regions.polygons"]` — on the `seam-placer` / `part-cooling` precedent, which is how `Layer::PerimetersPostProcess` already hosts two modules.

*Shipped occupants today:* **none.** Packet 303 (`elefant-foot`) and packet 306 (`interlocking-beams`) both propose the first.

### Decision test (use this ordering)

1. Does the result need to be read by anyone other than one module? **No → seam 1.** Yes → continue.
2. Is the result IR (slices, regions, plans the host itself consumes) rather than a private plan? **No → seam 1 or 2.** Yes → continue.
3. Must it complete before any module or host consumer runs, and does it mutate blackboard IR? **Yes → seam 3.** No → continue.
4. Is it a per-layer rewrite of a region's own footprint, after all whole-print work? **Yes → seam 4** (narrow writes if not the first occupant). No → the design does not fit any seam; stop and re-derive the pass.

Two rules that are not seams but bind all four:

- **Whole-print stays whole-print.** ADR-0029's Future-Reviewer Note survives ADR-0074 verbatim: do not move cross-layer tree generation into a per-layer module. Preparation plans once, before any `Layer::Infill` call (ADR-0074 decision 3). Splitting planning across per-layer invocations is a **strategy change**, not a relocation.
- **Equivalence ≠ parity.** A recorded-equivalence baseline says "ownership changed, output did not". It preserves every existing deviation and must never be written up as a parity result (ADR-0074 decision 4, repeated in its 2026-10-25 and 2026-11-02 amendments).

---

## A4. Ticket 148 — premise updates

Ticket 148 asks which seam the four canonical slice-mutating passes belong to. Its three findings need the following corrections before a human rules.

### Finding 1 — canonical order inversion (polyhole vs EFC): **unchanged**

`Layer::SlicePostProcess` still runs after every `PrePass::*` stage, so packet 303-then-304 still becomes 304-then-303. The `lone-first-layer rescue` argument is unaffected. **No edit needed.**

### Finding 2 — one coarse `SliceIR` mutator: **unchanged and still load-bearing**

Verified: `Layer::SlicePostProcess` has **zero** production occupants (§ A1.4), so no pair can collide today; the `seam-placer` narrow-write escape is real and precedented; `EdgeReason::IrWriteRead` exact-containment and `SchedulerError::CyclicDependency` are unchanged. **No edit needed.**

### Finding 3 — prepass consumers see uncompensated slices: **one name is stale**

The sentence

> `PrePass::OverhangAnnotation`, `ShellClassification`, `SupportAnalysis`, `SupportGeometry` and `LightningTreeGen` all read the committed `SliceIR` and all run **before** `Layer::SlicePostProcess`.

must drop `LightningTreeGen`. The remaining four all exist, all read committed slices, and all precede the stage — so the **argument** (canonical's shell classification and support generation see compensated slices; this port's would not) survives intact.

### New finding 3b — `prepare_print` cannot host the *application* half of any of these passes

The ticket asks directly whether `prepare_print` can host slice-mutating or interlocking work. Measured answer: **the analysis half yes, the application half no.**

- `prepare_print` receives `print-preparation-input` and writes `prepared-plan-output` — named opaque byte pieces. There is no IR commit channel (§ A1.1).
- So a slice-mutating pass **cannot** apply its result from preparation. It can only **plan** it.
- Application still lands either on `Layer::SlicePostProcess` (seam 4, with finding 2's narrow-write constraint) or in a **host built-in prepass** before the next consumer (seam 3, `Blackboard::replace_slice_ir`).
- Therefore `prepare_print` **does not** relieve the single-mutator DAG constraint. It only removes the *need for a new public IR* when the analysis has exactly one consumer.

This is the answer ticket 148's "what is the seam for" question needs: the seam is for **per-layer application of a plan**, and the plan may come from either a public prepass IR or the module's own private preparation.

---

## A5. Packet 306 — premise updates

`docs/spec_packets/orca-feature-gaps_52_interlocking-beams-slice-postprocess/` is a **five-file** packet (`packet.spec.md`, `implementation-plan.md`, `design.md`, `requirements.md`, `task-map.md`), not a two-file `orca-feature-gaps_<NN>_<slug>/` packet — ticket `157` owns that migration.

Two citations are dead:

1. **`design.md` § Inputs/Step 5** and `implementation-plan.md` Step 5 ask "how is a prepass IR registered end to end — schema constant, WIT record, `bindgen!` host side, guest macro side, `LayerStageInput` field — using `LightningTreeIR` as the worked example?". `LightningTreeIR` has zero code occurrences. Step 5 must pick a live worked example — `SeamPlanIR` (a `PrepassStageOutput` variant plus a `LayerStageInput` field) is the closest surviving shape to what 306 is building.
2. **`packet.spec.md` AC-16** justifies the absent declared read with "it arrives on `LayerStageInput` instead, exactly as `lightning-infill` receives `LightningTreeIR` while declaring only `reads = ["SliceIR"]`". That precedent is gone. The *contract* AC-16 pins — the lattice is not a declared read because a host built-in mints no module node — is still correct and is now best justified by `SeamPlanIR`, whose producer `PrePass::SeamPlanning` also mints no module node and which also arrives on `LayerStageInput`.

### The bigger question the packet must now answer

By § A3's decision test, the interlocking lattice is **single-consumer** (only `interlocking-beams` reads it) and is a **plan**, not IR the host consumes. That is seam 1, not seam 2. Seam 2 costs a schema constant, a WIT record, both bindings, a `LayerStageInput` field and a guest rebuild; seam 1 costs a `[preparation]` table and a decoder.

The counter-argument that would preserve seam 2 is the packet's own rule-4 rationale — "the beam pattern is the swappable part, so it lives in the module where a community fork can replace it". That argument favors keeping the **module**; it does not require the public IR. A fork that replaces the module can replace its private plan format too, because the plan never crosses a module boundary.

**Recommendation for ticket 158 (do not act here):** before 306 is implemented, re-derive its seam against § A3. If it moves to `prepare_print`, the packet shrinks by the whole new-IR step and `Layer::SlicePostProcess` still gets its first production occupant. This is exactly the "re-author under rules 1–6 and current SOTA" work Phase 2 was created for.

---

## A6. ADR-0071 / ADR-0073 effects on the named draft packets

The ticket names `260a`, `260b`, `265`, `298` (support) and `256`, `307` (prime-tower / bed-exclude). Measured: **none of the six mentions `variant_chain`, `family_assignments`, `region_split`, `paint_only`, or `prepare_print` anywhere in its five files.** They are not carrying a stale premise of the ADR-0071 or ADR-0073 kind. (They do say "paint" and "family" in ordinary prose — the grep was for the specific symbols.)

Two positive findings in the other direction:

### A6.1 `paint_only` is correct and load-bearing

- No module in `modules/core-modules/*/*.toml` sets `paint_only` — including the three that declare `[[region_split]]`: `classic-perimeters` (`material @ 100`, `tool_index`), `arachne-perimeters` (same), `fuzzy-skin` (`fuzzy_skin @ 200`, `flag`).
- The live filter is `paint_allows_layer` (`crates/slicer-wasm-host/src/selection.rs`): empty declaration set ⇒ always invoke. `module_invocation_allowed_on_layer`, named in ADR-0071's body, no longer exists — ADR-0071's own "Factual migration note (proptest-openrscad_08)" already records this, so **the ADR is not stale**.
- Consequence for draft packets: a new module that merely *wants* split regions declares `[[region_split]]` and filters internally; only a module that **must not run** on unpainted layers sets `paint_only = true`. No named draft packet conflicts.

### A6.2 The seam-plan painted-variant fog patch's blocker is gone

The fog patch filed by ticket `102` says the seam plan never covers painted-variant regions, so aligned painted slices degrade per layer. Two facts changed:

- `SeamPlanIR` entries are documented and tested as one per **`(layer, object, region, variant_chain)`** full identity, with `duplicate_region_key` rejecting same-`RegionKey` duplicates (`crates/slicer-ir/src/slice_ir.rs`). The IR admits painted variants; the identity blocker ticket 102 hit is removed.
- ADR-0073 §1 extends the same full-chain identity to `SupportAnalysisIR::family_assignments` (`BTreeMap<SupportSourceKey, String>`), admission (`try_aggregate_support_plans_with_policy`) and the exact-Z query key.

**Not measured here:** whether `PrePass::SeamPlanning` actually *emits* an entry per painted variant, or only per base region. That is one `rg`/test away but is a different ticket's question; this asset records only that the *stated cause* (identity cannot express the chain) no longer holds. The fog patch should be re-phrased as "verify the producer emits per-chain seam entries" rather than "the seam plan cannot represent painted variants".

---

## A7. Exact `map.md` Notes edits

Ticket 156 owns the edit. Two replacement blocks, plus one deletion.

### A7.1 Replace the third checklist item and its lead-in

**Delete** from the Note "Before correcting a tier-table owner away from a module…":

> The established idiom for that shape is a prepass IR consumed by a layer-stage guest (`LightningTreeIR` → `lightning-infill` via `LayerStageInput`; likewise `SeamPlanIR`, `SupportPlanIR`, `SurfaceClassificationIR`), not a wholly host-side pass.

**Insert** in its place:

> Four seams carry cross-layer work, and the choice is decided by **who consumes the result**, not by whether the work is cross-layer ([ticket 155's asset](./155-asset-layer-prep-and-feedrate-regrounding.md) § A3):
>
> 1. **Private `LayerPreparation::prepare_print`** (`crates/slicer-sdk/src/preparation.rs`; `[preparation]` manifest table) — a plan for **exactly one module**, published as opaque named pieces, read back only by that module's own Layer stage. No WIT record, no `LayerStageInput` field, no new stage. Shipped example: `LightningInfill::prepare_print` (`modules/core-modules/lightning-infill/src/preparation.rs`).
> 2. **Public prepass IR** (`PrepassStageOutput`, `crates/slicer-core/src/stage_io.rs`) — when **more than one module**, or a host algorithm, consumes a whole-print analysis, or when it is a versioned cross-boundary contract. Live examples: `SeamPlanIR` → `LayerStageInput.seam_plan`, `SupportPlanIR` → `support_plan`, `SurfaceClassificationIR` → `surface_classification` (also read by `PrePass::OverhangAnnotation`), `RegionMapIR`, `LayerPlanIR`, `SupportGeometryIR`; specialist package `slicer:support-queries@1.0.0` + `exact-z-support-query`.
> 3. **Host built-in prepass** (`run_builtin_stage`, `crates/slicer-runtime/src/prepass.rs`; `STAGE_ORDER` + the test-local `HOST_ONLY_STAGES`) — when the pass **mutates blackboard IR** and must finish before any consumer. Examples: `PrePass::Slice`, `OverhangAnnotation`, `ShellClassification` (`commit_shell_classification_builtin`, the clone-mutate-`replace_slice_ir` precedent), `SupportAnalysis`, `RegionMapping`.
> 4. **`Layer::SlicePostProcess`** (`LayerStageCommit::SlicePostProcess`, `crates/slicer-ir/src/stage_io.rs`) — a per-layer rewrite of a region's own footprint, after all whole-print work. **At most one coarse `SliceIR` mutator**: `EdgeReason::IrWriteRead` (`crates/slicer-scheduler/src/dag.rs`) fires on exact `ir_reads()` containment, so a second occupant must declare narrow writes (`writes = ["SliceIR.regions.polygons"]`) on the `seam-placer` / `part-cooling` precedent. **Zero production occupants today.**
>
> `LightningTreeIR` is **deleted** (ADR-0066 as amended 2026-10-20, ADR-0074; `TASK-577`); it is not an example of anything and must not be cited as one. `prepare_print` **plans**, it never mutates IR — the application half of any slice-mutating pass still lands on seam 3 or seam 4.

### A7.2 Add one bullet to the manifest-default hazard Note

Append to the Note beginning "**A manifest `default =` is DEAD for any plain-typed key that also exists as a `ResolvedConfig` field**":

> **The same hazard reaches `docs/config/host-keys.toml`'s `[speeds]` table — but only two rows.** `speeds_match_feedrate_default` (`crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs`) locks those rows against `FeedrateConfig::default()`. For 23 of 26 rows that *is* the live source (the registry seeds it); for the three keys that are also `ResolvedConfig` typed fields, `seed_registry_defaults` skips the seed and the typed field wins. Two of those three disagree with the doc row: `outer_wall_speed` and `inner_wall_speed` document and default at **60.0** in `FeedrateConfig::default()` but ship **50.0** in `ResolvedConfig`, so the live wall speed is 50 mm/s while canonical `PrintConfig.cpp` `init_fff_params` declares 60, and no deviation row exists. [Ticket 164](./164-align-typed-wall-speed-defaults-and-decouple-the-speed-doc-lock.md) owns the correction; [ticket 134](./134-retire-classic-perimeters-speed-factor-bases.md) must land first or with it.

### A7.3 Delete nothing else

`docs/02_ir_schemas.md`, `docs/04_host_scheduler.md`, `docs/01_system_architecture.md` and `docs/07_implementation_status.md` all already describe the retirement correctly. **Do not "fix" them.**

---

# Part B — Context-aware feedrate (ADR-0072)

## B1. What actually shipped

Verified symbol-by-symbol in `crates/slicer-gcode/src/emit.rs`:

| ADR-0072 clause | live symbol | verdict |
| --- | --- | --- |
| `resolve_feedrate(&self, role, speed_factor) -> Option<f32>` signature retained, body delegates | `DefaultGCodeEmitter::resolve_feedrate` | **as specified** |
| private `role_base_speed_mm_per_s` | present, context-free role dispatch | **as specified** |
| private `resolve_extrusion_feedrate(role, tool, speed_factor, width, height_delta, flow_factor) -> Result<f32, GCodeEmitError>` | present | **as specified** |
| one private `feedrate_from_base_mm_per_s` applying `clamp(0.05, 5.0)` and mm/s → mm/min | present; f64 multiply, round to 3 dp, narrow to f32 | **as specified** |
| zero configured role speed selects active-tool limit ÷ `width × height_delta × flow_factor` | present; reads `ResolvedConfig::filament_max_volumetric_speed` from the extension carrier | **as specified** |
| absent tool config falls back to global; present-but-invalid or present-zero fails closed | present, with explicit `GCodeEmitError::Emit` branches for non-finite factor, bad width, bad height, bad flow, bad derived `mm3_per_mm`, bad final `F` | **as specified** |
| explicit positive speeds remain uncapped by the automatic fallback | `if base_speed != 0.0 { return feedrate_from_base(...) }` short-circuit | **as specified** |
| `EntitySpeedProfile.factors` remain `Vec<f32>` multipliers, never absolute mm/s | unchanged; producers still emit factors | **as specified** |

**Role-dispatch details a speed packet must know** (`role_base_speed_mm_per_s`):

- `InternalSolidInfill` has **no** dedicated `FeedrateConfig` field and maps to `sparse_infill_speed`. The comment says so explicitly ("No dedicated internal-solid speed in `FeedrateConfig`; use the infill speed … Defaults match sparse, so cube output is unchanged").
- `WipeTower` is `min(wipe_tower_max_purge_speed, sparse_infill_speed)` — ticket 108's canonical cap.
- `Skirt` **and** `Brim` both map to `skirt_speed`; `RaftInfill` maps to `outer_wall_speed`.
- `Ironing` prefers `filament_ironing_speed` when it is `> 0.0`, else `ironing_speed`.
- `Custom("Travel" | "Wipe" | "GapInfill")` route to `travel_speed`, `wipe_speed`, `gap_infill_speed`; any other `Custom` falls back to `outer_wall_speed`.

## B2. The doc lock misses the two typed speed keys

This is the finding behind § A7.2, stated in full so ticket 134 can act on it.

**How the live value is actually chosen.** `assemble_registry` (`crates/slicer-config/src/lib.rs`) resolves each key's default as: host declaration wins, module declaration is documentation only (and emits `RegistryWarning::ModuleDefaultForHostKey`). Every `SPEED_KEYS` member is a host declaration (`crates/slicer-config/src/lib.rs` builds `speed_keys` from `SPEED_KEYS`), and the three keys that are also `declare_resolved_config!` typed fields are skipped by `seed_registry_defaults` (`crates/slicer-config/src/resolution.rs`), so their typed `ResolvedConfig` default wins instead. Therefore:

| source of the live value | keys | live == `host-keys.toml`? |
| --- | --- | --- |
| `ResolvedConfig` typed field (seeded-extension skip) | `outer_wall_speed`, `inner_wall_speed`, `sparse_infill_speed` | **no for two of three** |
| `FeedrateConfig::default()` through the registry seed | the other 23 `SPEED_KEYS` | yes |

`sparse_infill_speed` agrees on all three sites (typed 100.0, doc 100.0, `FeedrateConfig::default()` 100.0) — ticket 114 already aligned it. **The divergence is exactly two keys.**

**The chain for those two (all links verified at `9efb3050`):**

1. `ResolvedConfig` declares `cli "outer_wall_speed" outer_wall_speed: f32 = 50.0` and `cli "inner_wall_speed" inner_wall_speed: f32 = 50.0` (`crates/slicer-ir/src/resolved_config.rs`).
2. `ResolvedConfig::to_config_map` emits `"outer_wall_speed" => ConfigValue::Float(50.0)` and the same for `inner_wall_speed`.
3. `overlay_expanded_global` (`crates/slicer-runtime/src/run.rs`) clones the module config source and **inserts every `to_config_map()` pair over it**.
4. `DefaultGCodeEmitter::new_with_config(..., FeedrateConfig::from_raw_config(&expanded_global_source))` builds the emitter's table from that overlaid map. A comment there records the intent: "Wire the host `[speeds]` keys (Orca names, mm/s) from the raw config into the emitter's feedrate table; without this every F value was `FeedrateConfig::default()` scaled by module speed factors."
5. `FeedrateConfig::from_raw_config` iterates `SPEED_KEYS` and `read_speed`, which accepts `ConfigValue::Float` as `ResolvedFloatOrPercent { value, is_percent: false }` (`crates/slicer-ir/src/feedrate.rs`). 50.0 is accepted.
6. Therefore the emitter's `outer_wall_speed` and `inner_wall_speed` bases are **50.0**, not `FeedrateConfig::default()`'s 60.0.

**What the doc lock proves:** `speeds_match_feedrate_default` destructures `FeedrateConfig::default()` and compares each field to `docs/config/host-keys.toml` `[speeds]`. Both sides are 60.0 for these two keys. **The test passes while production runs 50.** `host-keys.toml`'s own header states the contract plainly — "Consumer: `crates/slicer-ir/src/feedrate.rs` `FeedrateConfig::default()`" — so the file is behaving as documented and the documentation's premise is what is wrong for two rows.

**Canonical (measured, `src/libslic3r/PrintConfig.cpp`, `init_fff_params`):** `outer_wall_speed`, `inner_wall_speed` and `gap_infill_speed` are each `coFloats`, `min = 1`, `nullable = true`, with defaults **60 / 60 / 30**. The port documents 60/60/30, defaults 50/50/30, and records no deviation row (87 rows in `docs/DEVIATION_LOG.md`; none names either key).

**Consequence, stated as a measurement caveat:** the 16.7 % wall-speed shortfall at defaults is **source-derived from the call chain above**, not observed in emitted G-code in this session. A one-slice `pnp_cli` run that greps the outer-wall `F` word would close that gap; ticket 164 should do it as its first act.

## B3. Ticket 133 — premise updates

**Premise stands unchanged.** Verified at `9efb3050`:

| key | manifest | `max` today | in `SPEED_KEYS`? |
| --- | --- | --- | --- |
| `internal_solid_infill_speed` | `modules/core-modules/rectilinear-infill/rectilinear-infill.toml` | `300.0` (min `1.0`, default `60.0`) | **no** |
| `support_ironing_speed` | `modules/core-modules/support-surface-ironing/support-surface-ironing.toml` | `300.0` (min `1.0`, default `30.0`) | **no** |
| `wave_overhang_print_speed` | `modules/core-modules/wave-overhangs/wave-overhangs.toml` | `300.0` (min `0.1`, default `2.0`) | **no** |

Add these ADR-0072 constraints to the ticket's decision list:

1. **`internal_solid_infill_speed` has no `FeedrateConfig` field to join.** Its role currently reads `sparse_infill_speed`. Joining `SPEED_KEYS` therefore requires **adding a `FeedrateConfig` field**, a `SPEED_KEYS` row, a `SPEED_META` row, a `SPEED_BOUNDS` row (positionally aligned; a const assertion fails the build on drift), and **changing `role_base_speed_mm_per_s`'s `InternalSolidInfill` arm** — otherwise the key reaches no decision point. That is a real behaviour change at non-default values, not a bounds edit.
2. **Do not grant the three keys the `0.0` AUTO floor casually.** The AUTO sentinel is per-key: exactly `outer_wall_speed`, `inner_wall_speed` and `gap_infill_speed` floor at `0.0`; every other `SPEED_BOUNDS` row floors at `1.0` (commit `70f00731`). The floor alone changes nothing at the emitter: `resolve_extrusion_feedrate` short-circuits on `base_speed != 0.0`, so a key with a `0.0` floor and no automatic branch reaches `feedrate_from_base_mm_per_s(0.0, factor)` and emits **`F0`**. **Grant `0.0` only alongside an automatic-branch consumer.**
3. **No `max` on a speed is canonical parity.** `PrintConfig.cpp` `init_fff_params` never declares a `max` on a speed key; the port's bounds are enforced (`check_extension_scalar` in `crates/slicer-config/src/resolution.rs`) where canonical's are not. Removing the `max` is the parity action; keeping one is a deliberate, recorded divergence.

## B4. Ticket 134 — premise updates

**Defect stands. Two arithmetic corrections and one new branch.**

### Still true (re-verified)

- `BASE_SPEED: f32 = 50.0` (`crates/slicer-core/src/perimeter_utils.rs`).
- `configured_speed_factor(speed) = speed / BASE_SPEED` for non-zero speeds (`modules/core-modules/classic-perimeters/src/lib.rs`).
- `from_config` reads `outer_wall_speed` / `inner_wall_speed` through `require_float`, and the manifest declares **dead** defaults `30.0` / `45.0` — dead in the map's documented sense, because both keys are `ResolvedConfig` typed fields, so `seed_registry_defaults` skips them and `to_config_map` supplies 50.0.
- The gap-fill site still calls `configured_speed_factor(gap_infill_speed)`.
- `speed_factor_from_config` (`modules/core-modules/classic-perimeters/tests/classic_perimeters_tdd.rs`) still asserts `30/50 = 0.6` and `60/50 = 1.2` as the module's output contract.

### Correction 1 — the default path is F3000, not F3600

The ticket says "`50 / 50 = 1.0` — right by coincidence against the host base 60.0 (`FeedrateConfig::default`), i.e. `F = 60·60·1.0 = 3600` (60 mm/s)". By § B2 the live base is **50.0**, so default output is `F = 50 × 60 × 1.0 = 3000` → **50 mm/s**. The coincidence is against **the same 50.0 on both sides**, not against a 60.0 host base. This matters because it is the reason the default path *looks* correct and no test catches the factor bug.

### Correction 2 — an AUTO branch landed, and the fix must preserve it

`configured_speed_factor` (`modules/core-modules/classic-perimeters/src/lib.rs`) now branches:

```
fn configured_speed_factor(speed: f32) -> f32 {
    if speed == 0.0 { 1.0 } else { speed / BASE_SPEED }
}
```

with the doc comment "AUTO selects the host's geometry-dependent base, not a zero multiplier. Keep positive configured-speed scaling and the emitter's clamp unchanged (ADR-0072)". So the ticket's step 1 ("wall and gap-fill paths carry factor `1.0`") must be read as **"carry factor 1.0 for the AUTO case and for configured positives alike"** — i.e. delete the `BASE_SPEED` division entirely and let `resolve_extrusion_feedrate` derive the automatic base. Deleting the division without keeping the 0.0 pass-through is fine (factor 1.0 is the same value), but the manifest `min` for these keys is now `0.0` and must not be raised back to `1.0` — `SPEED_BOUNDS` floors these three at `0.0` for exactly this reason.

### Correction 3 — the two "dead fallbacks" must be aligned or dropped *after* the default decision

Step 2 of the ticket ("align `from_config`'s dead fallbacks 30.0 / 45.0 to the canonical defaults the host actually ships (60.0 / 60.0)") contains a trap: the host does **not** ship 60.0. It ships **50.0** (§ B2). Aligning the manifest to 60.0 without also moving `ResolvedConfig` would change nothing at runtime (both manifest defaults are dead — `assemble_registry` gives the host declaration precedence and warns `RegistryWarning::ModuleDefaultForHostKey`) but would make the doc-vs-runtime gap worse, and would break the `50/50 = 1.0` coincidence the moment anyone also aligns `ResolvedConfig`. **The canonical alignment is a three-part change** — retire `BASE_SPEED`, align `ResolvedConfig`'s two field defaults to 60.0, align the two manifest defaults (dead until then) — and it interacts with [ticket 164](./164-align-typed-wall-speed-defaults-and-decouple-the-speed-doc-lock.md)'s deviation-row decision. Safest order: **retire `BASE_SPEED` first** (factor becomes 1.0 for every speed, so the default can move without a multiply-through), **then** align the defaults and record the deviation-table delta, which will be nonzero for the first time on these keys.

### Correction 4 — the legitimate-contrast note is still right

`wave-overhangs`' `speed_factor = wave_overhang_print_speed / bridge_speed` is a ratio of **two different keys** that self-cancels against the `BridgeInfill` base, and it fails closed on a non-finite or out-of-range factor (`ERR_SPEED_FACTOR`). It stays. Per-path modifiers stay.

---

## B5. `perf-vs-orca` did not change the speed/emitter contract

The ticket asks for "every speed/emitter contract change from ADR-0072 **and `perf-vs-orca`**". Measured:

- `git log --oneline --since=2026-09-01 -- crates/slicer-gcode/src/emit.rs crates/slicer-ir/src/feedrate.rs` returns fifteen commits. The only ones that change feedrate *semantics* are `bb1d2f27` (`config-scope-resolution` automatic values), `70f00731` (the AUTO-sentinel bounds fix) and the `config-scope-resolution` registry commits around them.
- `perf-vs-orca`'s commits on those two files are formatting only (`1905618e style(gcode): order emit.rs imports per rustfmt`, `e7b3c68e`'s incidental edit).
- `docs/specs/perf-vs-orca/map.md` contains no feedrate-contract decision; its one relevant sentence is a delta-audit claim that "no coordinate, feedrate, travel, skirt, brim or raft line moved".

**Conclusion:** the `perf-vs-orca` half of this ticket's premise is falsified. Phase 2 speed packets design against **ADR-0052 + ADR-0072 + ticket 113's no-max rule + commit `70f00731`'s per-key AUTO floor** — not against anything `perf-vs-orca` decided. Record this so a future ticket does not re-derive it.

---

## B6. What every Phase-2 speed packet must design against

Applies to `253`, `255`, `262b`, `263` (key packets that touch speed) and `282`–`285`, `289`–`293` (the speed/emitter family). Each row is a check to run at authoring time, not an assumption.

1. **A speed key is only live if it reaches `resolve_feedrate` / `resolve_extrusion_feedrate`.** Declaring it in a manifest and emitting it into the CONFIG_BLOCK covers nothing (authoring rule 1). `role_base_speed_mm_per_s`'s match arms are the exhaustive list of roles that resolve a base; a new key needs a new arm **or** a new `FeedrateConfig` field plus a `SPEED_KEYS` row.
2. **`SPEED_KEYS`, `SPEED_META` and `SPEED_BOUNDS` are positionally aligned.** A `SPEED_KEY_COUNT` const assertion fails the build on drift. Adding a key is a three-table edit in `crates/slicer-ir/src/feedrate.rs`, plus `docs/config/host-keys.toml` `[speeds]`, plus the exhaustive destructure in `speeds_match_feedrate_default`.
3. **No `max` on a speed.** Canonical `PrintConfig.cpp` `init_fff_params` declares none; the port enforces bounds where canonical does not, so any adopted `max` is a recorded divergence (ticket 113).
4. **`0.0` is the AUTO sentinel on exactly three keys today** (`outer_wall_speed`, `inner_wall_speed`, `gap_infill_speed`). A new key may take a `0.0` floor **only** if it also gains an automatic branch in `resolve_extrusion_feedrate`; otherwise `feedrate_from_base_mm_per_s(0.0, f)` emits `F0`.
5. **`InternalSolidInfill` currently aliases `sparse_infill_speed`.** Any packet carrying `internal_solid_infill_speed` (ticket 133) must add the field **and** retarget the arm, or the key stays inert.
6. **`WipeTower` is capped at `min(wipe_tower_max_purge_speed, sparse_infill_speed)`.** Packets `255`, `289`–`293` that touch wipe-tower speed design against ticket 108's cap, not a single key.
7. **Factors, never absolute mm/s.** `EntitySpeedProfile.factors` is `Vec<f32>` of multipliers; the clamp `(0.05, 5.0)` and the f64/3-dp conversion live in `feedrate_from_base_mm_per_s` and must not be bypassed. A packet that emits absolute speeds violates ADR-0052/0072.
8. **Automatic speeds fail closed.** Non-finite factor, non-positive/non-finite width, height delta, flow factor, derived `mm3_per_mm`, or final `F` are `GCodeEmitError::Emit`. Tests must assert the failure, not a clamp.
9. **A CONFIG_BLOCK key owes a canonical *value* spelling, not just a canonical name.** Bools are `1`/`0`, enums go through `translate_appendix_enum` (`crates/slicer-gcode/src/serialize.rs`); anything else is silently corrected by OrcaSlicer's `ConfigBase::load_from_gcode_file` and buys no margin toward the ≥80-pair floor.
10. **Percentage-form speed keys round-trip differently.** `internal_bridge_speed` is `ResolvedFloatOrPercent` resolved against `bridge_speed` by `resolve_internal_bridge_speed_mm`. A packet adding another `coFloatsOrPercents` speed must add that resolution, not read the raw number as mm/s.

---

## Open questions this ticket deliberately does not answer

- **Whether `PrePass::SeamPlanning` emits one entry per painted variant.** § A6.2 shows the IR can represent it; the producer was not traced. Re-phrase the fog patch accordingly rather than closing it.
- **Whether the four canonical slice-mutating passes move to `prepare_print`, a prepass built-in, or `Layer::SlicePostProcess`.** That is ticket `148`, HITL, and this asset supplies only the constraints.
- **The live-vs-documented wall-speed gap in emitted G-code.** § B2 is a source-derived call chain; a one-slice measurement belongs to ticket 134.
- **The scoped queue count.** Ticket `123` owns re-deriving the row set; the count is a ledger fact and was not re-derived here.
- **Any per-tool / per-filament speed model.** `outer_wall_speed`, `inner_wall_speed` and `gap_infill_speed` are canonical `coFloats` (per-extruder vectors) and the port carries them as scalars. That is the Tier-D fog and ticket `125`'s territory; no Phase-2 speed packet may assume a per-tool speed axis exists just because `ConfigScope::Tool` does.

---

## Ledger facts re-derived at the time of writing

Do not quote these forward without re-running the derivation.

| fact | value at `9efb3050` | derivation |
| --- | --- | --- |
| modules at `Layer::SlicePostProcess` | 0 | `rg -l 'id = "Layer::SlicePostProcess"' modules/` |
| `LightningTreeIR` code occurrences | 0 | `rg -c LightningTreeIR` over `crates/**/*.rs`, `modules/**/*.rs` |
| modules declaring `[preparation]` | 1 (`lightning-infill`) | `rg -l '^\[preparation\]' modules/core-modules/*/*.toml` |
| modules setting `paint_only` | 0 | `rg '^paint_only' modules/core-modules/*/*.toml` |
| `SPEED_KEYS` entries | 26 | `SPEED_KEY_COUNT` in `crates/slicer-ir/src/feedrate.rs` |
| `SPEED_BOUNDS` rows with a `0.0` floor | 3 | read of `SPEED_BOUNDS` |
| canonical default `outer_wall_speed` | 60 | `PrintConfig.cpp` `init_fff_params` (`ConfigOptionFloatsNullable{60}`) |
| port `ResolvedConfig` default `outer_wall_speed` | 50.0 | `declare_resolved_config!` row in `crates/slicer-ir/src/resolved_config.rs` |
| `FeedrateConfig::default()` `outer_wall_speed` | 60.0 | `impl Default for FeedrateConfig`, `crates/slicer-ir/src/feedrate.rs` |
