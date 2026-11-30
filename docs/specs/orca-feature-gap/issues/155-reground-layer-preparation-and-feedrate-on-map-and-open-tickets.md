# 155 — Re-ground layer-preparation (`ADRs 0066/0071/0073/0074`) and feedrate (`ADR-0072`) across Map Notes and open tickets

Type: research
Status: resolved
Assignee: AdelinoGP (2026-11-26)
Blocked by: —
Map: ../map.md

## Question

**How did `origin/master`'s `layer-module-preparation` series (ADRs 0066, 0071, 0073, 0074) and context-aware feedrate amendment (`ADR-0072`) invalidate or reshape `map.md`'s standing architecture Notes, open tickets `133`, `134`, and `148`, and the cross-layer / speed draft packets?**

Two major non-config architectural shifts landed on `origin/master` while this map paused:

### Part A — `layer-module-preparation` (ADRs 0066, 0071, 0073, 0074)
- **Private whole-print preparation (`LayerPreparation::prepare_print`, `crates/slicer-sdk/src/preparation.rs`, ADR-0066)** and **lightning migration (`LightningInfill::prepare_print`, `modules/core-modules/lightning-infill/src/preparation.rs`, ADR-0074):** `LightningTreeIR` was retired; whole-print planning moved inside the consuming Layer module instead of a host prepass + public plan IR crossing WIT.
  - Check `map.md`'s standing Note *"Before correcting a tier-table owner away from a module…"* (which still teaches `LightningTreeIR → lightning-infill` as the cross-layer analysis+apply idiom) and define the replacement architectural rubric: when does cross-layer work use private `LayerPreparation::prepare_print`, when a public prepass IR, and when a host built-in?
  - Check open ticket [148 — Rule the home of the slice-mutating passes](./148-rule-slice-mutating-pass-home.md) (conical overhang `297`, XY size comp `305`, elephant foot `303`, polyhole `304`) and draft packet `orca-feature-gaps_52_interlocking-beams-slice-postprocess` (which explicitly copied the retired `LightningTreeIR` pattern): can `prepare_print` host slice-mutating or interlocking planning, or does `prepare_print` read slices read-only while `Layer::SlicePostProcess` still hits the single-mutator DAG cycle? Check `STAGE_ORDER` (`crates/slicer-scheduler/src/execution_plan.rs`) vs `run_prepass` (`crates/slicer-runtime/src/prepass.rs`) as well.
- **`[[region_split]]` vs `paint_only = true` (`crates/slicer-scheduler/src/manifest.rs`, ADR-0071)** and **full source variant-chain identity (`SupportAnalysisIR::family_assignments`, `crates/slicer-ir/src/slice_ir.rs`, ADR-0073):**
  - Check which standing Map Notes / fog patches (e.g., seam-plan painted variants, support packets `260a`/`260b`/`265`/`298`, prime-tower / bed-exclude packets `256`/`307`) are affected or unblocked by full variant-chain identity and `paint_only`.

### Part B — Context-aware feedrate resolution (`ADR-0072`) & emitter/perf shifts
- `DefaultGCodeEmitter::resolve_feedrate` now delegates to `role_base_speed_mm_per_s` and `resolve_extrusion_feedrate` (`crates/slicer-gcode/src/emit.rs`), supporting zero-configured role speeds derived from live tool/width/height/flow context while keeping the factor contract.
  - Re-check open ticket [133 — Retire the invented `max = 300.0` on the three module-owned speed keys](./133-retire-invented-speed-maxima-on-module-owned-speeds.md) and open ticket [134 — Retire classic-perimeters' module-private wall-speed factor bases](./134-retire-classic-perimeters-speed-factor-bases.md) against `crates/slicer-gcode/src/emit.rs` and `modules/core-modules/classic-perimeters/src/lib.rs`: do their premises still hold, and did `perf-vs-orca` or `config-scope-resolution_10` already touch any of those sites?
  - Identify every speed/emitter contract change from ADR-0072 and `perf-vs-orca` that Phase 2 speed packets (`253`, `255`, `262b`, `263`, `282`–`285`, `289`–`293`) must design against.

### Deliverable

- A linked markdown asset (`./155-asset-layer-prep-and-feedrate-regrounding.md`) giving verified symbol-level answers for Part A and Part B, exact updates needed for `map.md` Notes, premise updates for open tickets `133`, `134`, and `148`, and an architecture checklist for [158 — Triage all 52 draft packets for architectural drift, SOTA quality gaps, and Phase 2 batching](./158-triage-draft-packets-for-drift-and-phase2-batching.md).
- **Read-only research ticket:** do not edit `map.md` or resolve `133`/`134`/`148` here.

### Obligations

- Cite in-tree code by symbol name + crate-qualified path; never bare line numbers.
- Re-derive every symbol and behaviour from the merged tree at claim time.

## Answer

**Resolved 2026-11-26 at `9efb3050`. Full evidence, symbol-level readings and exact
replacement prose: [`155-asset-layer-prep-and-feedrate-regrounding.md`](./155-asset-layer-prep-and-feedrate-regrounding.md).**

### Part A — the `layer-module-preparation` series

1. **The map's worked example is dead.** `LightningTreeIR` has **zero** occurrences
   under `crates/*/src` and `modules/*/src`; `PrePass::LightningTreeGen` is absent
   from `STAGE_ORDER`; `LayerStageInput` has no `lightning_tree_ir` field. The
   flagship "prepass-IR-to-layer-module" citation must be replaced — `SeamPlanIR`
   and `SupportPlanIR` are the surviving live examples.
2. **A third seam exists now.** Private `LayerPreparation::prepare_print`
   (ADR-0066/0074) publishes module-private plans for a **single consumer** with
   no WIT record and no `LayerStageInput` field. `lightning-infill` is the one
   production example. The replacement rubric is four seams, decided by **who
   consumes the result**: private `prepare_print` → public prepass IR → host
   built-in → `Layer::SlicePostProcess`.
3. **`prepare_print` plans; it never mutates IR.** It receives
   `print-preparation-input` and writes named opaque pieces. So it **cannot** host
   the application half of a slice-mutating pass, and does **not** relieve the
   one-coarse-`SliceIR`-mutator constraint on `Layer::SlicePostProcess`. That is
   ticket 148's answer to "what is the seam for".
4. **`Layer::SlicePostProcess` has zero production occupants today** — measured.
   Two other stages already host two modules each by narrow writes, which is the
   mechanism 148 needs.
5. **ADR-0071 and ADR-0073 carry no stale premise into the named draft packets.**
   None of `260a`, `260b`, `265`, `298`, `256`, `307` mentions `variant_chain`,
   `family_assignments`, `region_split`, or `paint_only`. `paint_only` is live,
   fail-closed, and set by no core module (correct — `fuzzy-skin`'s
   `apply_to_all` depends on it). The seam-plan painted-variant fog patch's
   *identity* blocker is gone (`SeamPlanIR` keys on full `RegionKey`); whether the
   producer emits per-chain entries was **not measured**.
6. **Packet 306 needs re-authoring before implementation.** Both its
   `LightningTreeIR` citations are dead, and by the new rubric the interlocking
   lattice is a single-consumer plan — `prepare_print` would drop its whole new-IR
   step. Recommended to ticket 158, not acted on here.

### Part B — ADR-0072

7. **ADR-0072 shipped as specified.** `resolve_feedrate` delegating to
   `role_base_speed_mm_per_s` + `feedrate_from_base_mm_per_s`, the private
   context-aware `resolve_extrusion_feedrate`, the `clamp(0.05, 5.0)`, the
   f64/3-dp conversion, and the fail-closed automatic branches all verified in
   `crates/slicer-gcode/src/emit.rs`.
8. **Ticket 133's premise stands unchanged** — all three invented `max = 300.0`
   rows still exist and none of the keys is in `SPEED_KEYS`. Added constraint:
   `internal_solid_infill_speed` has no `FeedrateConfig` field to join, so joining
   it is a behaviour change (new field + `SPEED_KEYS`/`SPEED_META`/`SPEED_BOUNDS`
   rows + a new `role_base_speed_mm_per_s` arm), not a bounds edit.
9. **Ticket 134's defect stands; its arithmetic does not.** The live emitter base
   is **50.0**, not `FeedrateConfig::default()`'s 60.0, so the default path emits
   **F3000**, not F3600 — the `50/50 = 1.0` coincidence is against the same 50 on
   both sides. An AUTO branch (`speed == 0.0` ⇒ factor `1.0`) landed under
   ADR-0072 and must be preserved. Aligning the default to canonical 60 **before**
   retiring `BASE_SPEED` would break the coincidence and emit 72 mm/s.
10. **A new two-key defect was found and filed as
    [ticket 164](./164-align-typed-wall-speed-defaults-and-decouple-the-speed-doc-lock.md).**
    `outer_wall_speed` and `inner_wall_speed` are documented, `FeedrateConfig`-defaulted
    and canonical-bound at 60, but `ResolvedConfig` ships 50 and `seed_registry_defaults`
    skips typed fields, so the pipeline runs 50 with no deviation row. The doc lock
    and the deviation gate both compare `FeedrateConfig::default()` and stay green.
    The other 24 `[speeds]` rows are correct — this is exactly two keys.
11. **`perf-vs-orca` did not change the speed/emitter contract** — the ticket's own
    premise is falsified. No `perf-vs-orca` commit touched `emit.rs` or
    `feedrate.rs` semantically; the only relevant change is `70f00731`
    (`config-scope-resolution` follow-up), which moved the `0.0` AUTO floor onto
    exactly three keys.

### What was left to others, per this ticket's own instructions

- `map.md` **Notes** were not edited — [ticket 156](./156-reconcile-map-notes-stale-warnings-and-remaining-open-tickets.md)
  owns the reconciliation. Ready-to-paste replacement prose is in the asset § A7.
- Tickets `133`, `134` and `148` were **not** resolved. Their premise corrections
  are the asset's § B3, § B4 and § A4; their `Blocked by:` gates now clear, so the
  next session can claim them directly.
- The map's Decisions-so-far index gained one line pointing here, because that is
  the map's resolution record rather than a Notes edit.

### Verification

Read-only research: no production code, test, manifest or doc outside this
ticket's own files was changed. Every symbol was re-derived with `rg` against the
working tree at `9efb3050`; every cited path was checked to exist; canonical
defaults were read from `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`
(`src/libslic3r/PrintConfig.cpp`, `init_fff_params`). The one claim that is
**source-derived rather than observed** — the 50 mm/s live wall speed — is labelled
as such in asset § B2 and is ticket 164's first act.
