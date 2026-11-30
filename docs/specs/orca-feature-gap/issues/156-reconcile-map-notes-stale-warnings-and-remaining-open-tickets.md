# 156 — Reconcile Map Notes, stale `⚠` badges, and remaining open tickets against current `master`

Type: task
Status: resolved
Assignee: wayfinder session (ses_de51cf379ffeXCgreWgr3qCBW1) — claimed 2026-11-26, resolved 2026-11-26
Blocked by: 154, 155 (both resolved 2026-11-26)
Map: ../map.md

## Question

Apply the verified re-grounding findings from [154 — Re-ground config-scope assumptions (`ADRs 0067–0070`) across Map Notes and open tickets](./154-reground-config-scope-assumptions-on-map-and-open-tickets.md) and [155 — Re-ground layer-preparation (`ADRs 0066/0071/0073/0074`) and feedrate (`ADR-0072`) across Map Notes and open tickets](./155-reground-layer-preparation-and-feedrate-on-map-and-open-tickets.md) to clean up [map.md](../map.md) and reconcile the remaining open tickets that were not directly re-grounded by `154` / `155`.

### Work items

1. **Rewrite or retire drifted standing Notes in `map.md`:**
   - Apply `154`'s verdicts to the four config Notes (dead manifest defaults, `ConfigView::from_declared`, per-tool config axis / `resolve_per_tool_configs`, percent-key units) and link `154`'s config-registration checklist for future packets.
   - Apply `155`'s verdicts to the cross-layer architecture Note (retiring the deleted `LightningTreeIR` example and citing `LayerPreparation::prepare_print` / ADR-0066 / ADR-0074) and feedrate/emitter Notes.
   - Check the `order_lock` Note (`remap_infill_order_locks_from`, `crates/slicer-runtime/src/layer_executor.rs`) and `ObjectMesh.transform` / `internal_solid_fill` Note against the merged tree (`71a4c832` already turned internal-solid fill into a five-way fill partition on this branch — verify whether that Note is now stale!).
   - Clean up the obsolete *"Live ledger note: 200–205 untracked"* paragraph.
2. **Fix stale `⚠ Correction required` badges and pre-split paths in `map.md` `## Decisions so far`:**
   - Git history shows packets `254a/b`, `255`, `256`, `257a/b`, `258`, `259a/b`, `260a/b`, `262a/b`, `263`–`266` were already re-authored/split in early Sept 2026 (and `261` removed), yet `## Decisions so far` still displays stale `⚠ Correction required` warnings and pre-split directory names (`254-prime-tower-keys-wipe-tower/`, `257-brim-type-and-brim-keys/`, `259-fuzzy-skin-keys/`, `260-support-interface-keys/`, `261-raft-keys/`, `262-infill-pattern-keys/`). Reconcile each entry accurately against disk and commit history (preserving the historical fact that those drafts still need Phase 2 SOTA re-alignment against current `master`, without misreporting their Sept re-authoring status).
3. **Reconcile the remaining non-config-scope open tickets against the current tree:**
   - [124 — Author packet — sequential printing (print-by-object) and toolhead clearance validation](./124-author-packet-sequential-printing-and-toolhead-clearance.md) — confirm premise still holds, update packet-standard obligations to the 2-file `orca-feature-gaps_<NN>_<slug>/` standard.
   - [127 — Rule on gyroid-infill's density for solid, top/bottom and bridge surfaces](./127-gyroid-bridge-and-solid-fill-density.md) — verify `modules/core-modules/gyroid-infill/src/lib.rs` still reads only `sparse_infill_density` after master merges.
   - [135 — Author packet — support base-pattern holder](./135-author-packet-support-base-pattern-holder.md) — explicitly reconcile the conflict with `support_base_pattern` references merged from `origin/master` (check `crates/slicer-runtime/tests/executor/live_layer_support_tdd.rs` and `crates/slicer-model-io/tests/threemf_sidecar_classification_tdd.rs`) and note any interaction with [151](./151-audit-merge-residue-and-bring-branch-gates-green.md).
   - [150 — Phase 5 width-limiting deletes slice area instead of returning it to BASE](./150-phase5-width-limit-drops-area-instead-of-returning-it-to-base.md) — verify `run_phase5_width_limit` (`crates/slicer-core/src/algos/paint_segmentation/mod.rs`) still exhibits the defect after `proptest-openrscad` / `perf-vs-orca` merges.
   - Check the 12 `125`-blocked refiled tickets (`119`, `136`–`147`): verify their `Blocked by:` headers are accurate (including `119` on `125`) and note the updated 2-file packet standard so nobody authors a legacy 5-file packet once `125` resolves.
4. **Prune/update `## Not yet specified` fog patches** that were solved, changed, or invalidated on `master` (e.g., seam-plan painted variants vs ADR-0073, `STAGE_ORDER` vs `155`, `internal_solid_fill` / `ObjectMesh.transform`).

### Obligations

- Do **not** resolve the substantive HITL rulings in `125`, `127`, `128`, or `148` — only update their stale premises, blocking edges, and Map Notes so each ticket starts from truth when claimed.
- Re-derive every path and symbol from disk at edit time.
- Resolved when `map.md` and the affected open tickets' headers/premise notes are updated and verified cleanly, with the staleness banner narrowed to reflect that Map Notes are now re-grounded while Phase 2 packet re-alignment and open rulings remain in flight.

## Answer

**Resolved 2026-11-26. Map Notes, Decisions-so-far badges, and the remaining
open tickets' premises are re-grounded against the merged tree; the staleness
banner is narrowed.** Documentation-only: no production code, manifest, or test
changed. Evidence: two read-only sweeps (tree facts; packet dirs + `git log`)
plus [154's asset](./154-asset-config-scope-regrounding.md) and
[155's asset](./155-asset-layer-prep-and-feedrate-regrounding.md); every path and
symbol re-derived at edit time.

### 1. Standing Notes (work item 1)

- **Manifest-`default=` hazard** — rewritten per 154 § 1 (three host channels;
  `RegistryWarning::ModuleDefaultForHostKey`; the `ConfigBoundsIndex::schema_defaults`
  explanation retired — `seed_registry_defaults` now seeds every wire type for
  non-host module keys), plus 155 § A7.2's appended `[speeds]` doc-lock sibling
  (two rows — `outer_wall_speed` / `inner_wall_speed` ship 50.0 vs documented
  60.0; ticket 164 owns it).
- **`ConfigView::from_declared`** — kept & narrowed per 154 § 2 (whitelist stands,
  projected from `&ResolvedConfig`; silent core-module fallbacks retired by
  `ConfigView::require_*` + the `resolved_config_view_tdd` contract gates).
- **Per-tool config axis** — rewritten per 154 § 3 (`ConfigScope::Tool(u32)` sparse
  `ScopeDelta`s, `resolve_scope_stack`, `ExpansionContext::tool_bases`; emitter
  reads 4 per-tool keys; `resolve_per_tool_configs` / `overlay_resolved` deleted);
  125's five open sub-questions named in place.
- **Percent-key units** — re-grounded per 154 § 4 (class half-fixed at ingest;
  `bridge_density` / `internal_bridge_density` mis-typing, skipped percent `max`,
  and 2 `[speeds]` keys remain — 128 narrowed).
- **Cross-layer owner Note** — 155 § A7.1's four-seam rubric pasted
  (`prepare_print` → public prepass IR → host built-in → `Layer::SlicePostProcess`);
  the deleted `LightningTreeIR` retired as an example; checklist item 3 rewritten
  as the four-seam decision test.
- **Feedrate/emitter** — new Notes bullet: the Phase-2 speed-packet contract
  (155 § B5/§ B6; the `perf-vs-orca`-changed-the-contract premise is falsified).
- **`order_lock` Note** — packet 275 recorded as `draft`/unimplemented (verified).
- **`internal_solid_fill` / `ObjectMesh.transform` Note** — first half was stale
  and is corrected: `71a4c832` made internal-solid fill a real five-way-partition
  fill domain (`sync_perimeter_infill_areas_into_slice`,
  `crates/slicer-runtime/src/region_partition.rs`; `claim:top-fill` holders emit
  `ExtrusionRole::InternalSolidInfill`). The per-region claim-seam caveat and the
  transform-baking hazard stand unchanged.
- The obsolete "200–205" ledger fragment in ticket 06's entry is removed (the
  named *"Live ledger note: 200–205 untracked"* paragraph no longer existed; the
  rotted parenthetical in the 06 entry was its remnant).

### 2. Decisions-so-far badges and pre-split paths (work item 2)

14 entries reconciled against disk + `git log`, each replacing its `⚠` lead-in
with the September disposition while preserving the historical authoring record
and the Phase-2 re-alignment still owed: **08** (253 re-author `cb410a79` builds
the slowdown stage `dont_slow_down_outer_wall` gates — AC-10/AC-11), **09**
(split `58922e59` → `orca-feature-gaps_02_prime-tower-geometry-keys` + `orca-feature-gaps_03_prime-tower-interface-and-ramming`),
**10** (255 re-author `36ae0757`, 7 keys kept), **11** (256 re-authors
`616ff273` + `5dabd0ed` — object-footprint validation as a `print-validator`
module, `start_end_points` folded), **12** (split `c6cbab2d` → `257a`/`257b`),
**13** (258 re-author `2cff3ced`, all five keys live), **14** (split `8c6a2f99`
→ `259a`/`259b`, the rule-4 noise-holder shape), **15** (split `72fedac9` →
`262a`/`262b`), **16** (263 re-author — three `claim:sparse-fill` modules),
**17** (264 re-author `ed074f60`), **18** (split `f60e2d84` → `260a`/`260b`),
**19** (**261 deleted** in `59f21d36`; keys implemented in
`modules/core-modules/raft-default/` by `102719b6`), **20** (265 re-author
`7d51b82c`, ten of twelve live), **21** (266 re-author `1361fcda`; the badge's
"record a divergence" branch = `DIV-266-B`). Entry **37** annotated: its
`support_base_pattern` removal claim contradicts the post-merge tree (153 ruled
the declaration + capability stay). Pre-split directory names now appear only as
explicitly-labelled historical mentions.

### 3. Remaining open tickets (work item 3)

- Premise updates, each sweep-verified: **124** (sequential printing entirely
  absent — `print_sequence` is padding-only), **127** (gyroid reads only
  `sparse_infill_density` + direction/width keys), **135** (declaration +
  capability stay per 153; the two named tests only fixture/assert-drop; ticket
  37's contradiction flagged), **150** (defect still present — eroded area
  dropped, never returned to base).
- Premise updates from the research assets: **125** (154 § 3 — `overlay_resolved`
  blocker retired; five sub-questions re-grounded), **128** (§ 4 — narrowed to
  three questions), **132** (§ 5 — demoted to bounded audit / direct-fix
  candidate), **133** (155 § B3 — three ADR-0072 constraints added),
  **134** (§ B4 — the F3000-not-F3600 correction, the AUTO branch to preserve,
  and the retire-`BASE_SPEED`-first ordering), **140** (§ 6 — ready to close;
  `Blocked by:` collapsed to `—` with the re-verify question answered),
  **148** (§ A4 — `LightningTreeGen` dropped; new finding 3b on `prepare_print`).
- All 12 `125`-gated refiles (**119**, **136–147**): `Blocked by:` headers
  verified accurate (resolved blockers collapsed; 145's transitive gating noted)
  and each gained the two-file `orca-feature-gaps_<NN>_<slug>/` packet-standard
  note. No substantive HITL ruling in 125/127/128/148 was touched.

### 4. Fog (work item 4)

Re-phrased per 155 § A6.2 (seam-plan painted variants — identity blocker gone,
producer emission unmeasured); graduated the object-footprint-validation patch
into draft 256 and retired the `start_end_points` patch (folded into 256 by
`5dabd0ed`); pointed `brim_use_efc_outline` at 257a + 303 and the two
support-interface patches at 260a/260b (angle semantics stays fog); updated the
traditional-raft patch for 261's removal + `raft-default`; re-grounded the
per-tool patch on `extensions["extruder"]`; cross-referenced the gyroid patch to
127; updated the time-lapse patch for packet 279. Banner narrowed: Notes are
re-grounded; open rulings and Phase 2 packet re-alignment remain in flight.

### Verification and gaps

Documentation-only — nothing to compile; no build/test gate applies and none was
run (none edits a check). All factual claims come from the two sweeps and the
154/155 assets, cited inline. Gaps: the September re-authorings' internal quality
was judged from commit history + packet goals, not re-preflighted (Phase 2's
job); entry 08's badge discharge rests on packet 253's AC-10/AC-11 text, not a
test run. One in-session editing mistake (time-lapse text spliced into the
gap-source fog patch) was caught and repaired the same session. No new tickets
surfaced sharp enough to file; the one sharp question (does `PrePass::SeamPlanning`
emit per-chain seam entries) deliberately stays fog per 155's recommendation.
Nothing was ruled out of scope.
