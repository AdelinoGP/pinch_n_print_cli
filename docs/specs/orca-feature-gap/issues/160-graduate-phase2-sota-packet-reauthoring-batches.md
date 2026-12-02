# 160 — Graduate Phase 2 SOTA packet re-authoring batches

Type: grilling
Status: resolved
Assignee: wayfinder session (2026-12-01) — claimed; grilling proceeds ahead of 159 by user ruling, graduated tickets carry `Blocked by: 159`
Blocked by: 158, 159 (123 resolved 2026-11-27; its pre-snapshot queue segment is 166 and its post-snapshot audit is 165 — neither gates the draft-packet batches, but read their findings before assigning keys)
Map: ../map.md

## Question

**Lock the final Phase 2 SOTA packet re-authoring plan — confirming packet batching, dissolves / folds / direct-implementation demotions, newly surfaced upstream keys from `123`/`165`/`166`, and any late delta from `159` — and graduate the concrete Phase 2 packet re-authoring tickets out of `map.md`'s `## Not yet specified`.**

Before grilling, read:
- [158](./158-triage-draft-packets-for-drift-and-phase2-batching.md)'s triage asset (`./158-asset-packet-drift-triage.md`)
- [123](./123-audit-gap-source-key-set-completeness.md)'s upstream completeness findings and its [asset](./123-asset-gap-source-key-set-completeness.md): the pre-snapshot 39 keys are queued by [166](./166-queue-pre-snapshot-source-omissions.md) and the post-snapshot 95 by [165](./165-audit-post-snapshot-upstream-additions.md). Fold a key into a Phase 2 packet only when that key's own queue ticket has assigned it there; do not absorb an open queue segment into the re-authoring plan.
- [159](./159-gate-merge-closed-perf-and-proptest-into-branch.md)'s late-merge delta from the final closure of `perf-vs-orca` and `proptest-openrscad`
- The current resolution state of open HITL rulings (`125`, `127`, `128`, `148`, `153`) so any still-open ruling is wired as a native `Blocked by:` edge on the exact Phase 2 batch tickets that depend on it.
- **158 update (2026-12-01).** 158 found three ruling needs that it did not
  file as tickets: **X3** (Rule 4 Q3 holder-only versus 153's
  `support_base_pattern` precedent; gates B4 and B5), **X4** (the
  organic-tree substitute keys; gates B18) and **X5** (the meaning of
  `small_perimeter_threshold`; gates the packet 39 residual and pairs with
  163). Decide here whether each becomes a grilling ticket or is settled in
  this session. Also route X2 and X6–X9 (asset §3).
  [208](./208-wire-first-layer-speeds-into-emitter.md) is already filed. B17
  must state whether packet 37 absorbs it.

### Decisions to settle with the human

1. **Approve per-packet dispositions from `158`:** confirm which legacy packets are dissolved (already live or dead-in-canonical), demoted to direct implementation (no packet), folded together, split, or kept as packets.
2. **Route missing canonical keys from `123`/`165`/`166`:** pre-snapshot keys are assigned by `166`, post-snapshot keys by `165`. When their surviving keys land in a Phase 2 batch, write the packet **once** with the complete key set; when they belong to a separate queue segment, keep them out of the Phase 2 packet.
3. **Lock the Phase 2 ticket batches & SOTA rewrite rubric:** confirm batch boundaries (2–4 closely related packets per session, 1 ticket each for major architectural redesigns like interlocking beams and prime tower body parity), confirm every batch ticket targets the modern 2-file `orca-feature-gaps_<NN>_<slug>/` layout (`packet.spec.md` + `implementation-plan.md`), `docs/22_test_quality.md`, Authoring Rules 1–6, and optional `/spec-review --preflight`.
4. **Wire blocking edges & clear the fog:** create the graduated Phase 2 batch tickets (and any direct-impl tickets), wire blocking edges onto any still-open rulings (`125`, `127`, `128`, `148`, `153`), and clear the graduated *"Phase 2 SOTA re-alignment of the 52 draft packets"* patch from `map.md`'s `## Not yet specified`.

### Obligations

- **Rules 8 and 9 gate graduation (2026-11-28).** Every graduated batch ticket's packet plan must name the oracle functions to read, the live-differential cases to run at `/swarm` closure, and a filed ticket for every deferral. See the map's Authoring Rules 8–9.

- **HITL ticket:** call `/grilling` and `/domain-modeling`. Never answer for the human.
- **Plan, don't do:** this session graduates the Phase 2 tickets; it does not rewrite packet files itself.
- Re-derive the next free ticket number from `docs/specs/orca-feature-gap/issues/` at claim time.

## Progress (2026-12-01, grilling round 1; the session stopped for a T3 restart because Bash was dead)

By user ruling, grilling proceeds ahead of 159; every graduated ticket carries
`Blocked by: 159`. 165 and 166 are open, so per this ticket's own rule their
keys stay out of the batches until those tickets assign them.

- **Q1 — Dispositions:** **approved wholesale** as written in the 158 asset:
  - dissolve 01, 39 and 40 (40 becomes a direct parity fix);
  - demote 18, 26, 28, 29, 41, 42, 46 and 47 to direct implementation;
  - fold 02→20, 07→06, 19→27, 32→31 and 34→33, and merge 49 with 51;
  - split 05, 10, 11, 12, 14, 30, 44, 45 and 48.
- **Q2 — Ticket granularity:** **coarser batches**. Merge related 158 batches
  into fewer, larger tickets. *Next round:* propose the merged grouping, for
  example B6+B10 (retraction and seam), B7+B9 (motion and flow), B12+B13
  (shell prepass and slice compensation), and ask how the direct items in B11
  are grouped.
- **Q3 — X3/X4/X5:** **settle in this session**, not as separate tickets.
  *Next rounds:* X3 (holder-only versus 153's `support_base_pattern`) gets
  its own round because it is architectural; X4 and X5 can share one round.

## Answer

**Resolved 2026-12-02 (grilling, 3 rounds).** The user signed off on the
shared understanding.

1. **Dispositions.** [158's asset](./158-asset-packet-drift-triage.md) is
   approved wholesale.
2. **Upstream keys from 123/165/166.** 165 and 166 are open, so none of
   their keys enters a Phase 2 ticket until those tickets assign it.
3. **Batches: coarser grouping.** Every graduated ticket is `Blocked by: 159`;
   the late-merge delta folds into each brief.

   | Ticket | Members | Extra blockers |
   |---|---|---|
   | [209](./209-reauthor-prime-tower-stack.md) prime tower | 02→20, 03, 04, 05(b) | 171, 173 |
   | [210](./210-reauthor-skirt-brim-and-placement-validation.md) skirt/brim + placement | 06+07, 08, 05(a), 05(c), X6 | 171, 197, 198 |
   | [211](./211-reauthor-fuzzy-skin.md) fuzzy skin | 09, 10 | 187 (and packet 55 co-design) |
   | [212](./212-reauthor-infill-holders.md) infill holders | 11(b), 12, 13, 14(b), 21 | — |
   | [213](./213-reauthor-support-and-tree-brim.md) support + tree brim | 53 (re-authored), 15, 16, 17, tree brim pair | — |
   | [214](./214-reauthor-retraction-and-scarf-seam.md) retraction + scarf seam | 22, 23, 31+32 | 171 |
   | [215](./215-reauthor-motion-envelope-and-flow-ratios.md) motion + flow | 19→27, 35, 38, 33+34 | 171, 167 |
   | [216](./216-reauthor-gcode-output-and-postprocessing.md) output + post-processing | 24, 25, 30, 36 | — |
   | [217](./217-reauthor-shell-prepass-and-slice-compensation.md) shell prepass + slice compensation | 45, 48(b), 43, 49+51, 50 | **148** |
   | [218](./218-reauthor-interlocking-beams.md) interlocking | 52 | **148** |
   | [219](./219-reauthor-first-layer-and-slow-down-speeds.md) first-layer speeds | 37 + 208 (absorbed) | — |
   | [220](./220-direct-emitter-speed-and-stats.md) direct | 28, 29, 39 residual | 224 |
   | [221](./221-direct-config-and-surface-keys.md) direct | 11(a), 14(a), 18, 46, 47, 48(a), X8, X9 | — |
   | [222](./222-direct-wipe-tower-purge-and-tool-order.md) direct | 40 (X7), 41 | — |
   | [223](./223-direct-bed-mesh-placeholders-and-slicing-mode.md) direct | 26, 42 | — |
   | [224](./224-restore-canonical-narrow-island-classification.md) direct | X5 (answers 163) | — |

4. **Rulings.**
   - **X3: holder-only everywhere.** Recorded as
     [ADR-0076](../../../adr/0076-pattern-selection-is-holder-only-via-extension-keys.md).
     - Holder keys are `HOST_RUNTIME_KEYS` extensions.
     - `support_base_pattern` is undeclared, and 153's "stays declared"
       clause is superseded.
     - Packets 10, 12, 14, 16 and 53 follow this rule.
   - **X4: delete draft packet 44.** Its six organic keys are owned by
     `support-generation-remediation_07_organic-tree-engine`. The classic
     brim pair moves to 213.
   - **X5: port canonical `PerimeterGenerator` narrow-island classification
     verbatim** (224). `small_perimeter_threshold` returns to its canonical
     meaning, a small-perimeter speed radius (220).
5. **Routing.**
   - 01's residual goes to 173 (packet 01 is dissolved).
   - X2 (`infill_shift_step`) goes to 182.
   - 208 is absorbed by 219.
   - Notes were added to 153, 163, 173 and 182, and the map's Rule 4 was
     extended.
   - The Phase 2 patch is cleared from Not-yet-specified.

**Deletions.** Packet 44 was deleted on 2026-12-02 (`git rm`). The other
dissolved and demoted drafts stay until their owning ticket lands; each of
those tickets carries the `git rm` step:
- 01 → 173;
- 39, 28, 29 → 220;
- 18, 46, 47 → 221;
- 40, 41 → 222;
- 26, 42 → 223;
- folded and merged drafts are removed by their authoring tickets.
