# 160 — Graduate Phase 2 SOTA packet re-authoring batches

Type: grilling
Status: open
Assignee: —
Blocked by: 158, 159 (123 resolved 2026-11-27; its pre-snapshot queue segment is 166 and its post-snapshot audit is 165 — neither gates the draft-packet batches, but read their findings before assigning keys)
Map: ../map.md

## Question

**Lock the final Phase 2 SOTA packet re-authoring plan — confirming packet batching, dissolves / folds / direct-implementation demotions, newly surfaced upstream keys from `123`/`165`/`166`, and any late delta from `159` — and graduate the concrete Phase 2 packet re-authoring tickets out of `map.md`'s `## Not yet specified`.**

Before grilling, read:
- [158](./158-triage-draft-packets-for-drift-and-phase2-batching.md)'s triage asset (`./158-asset-packet-drift-triage.md`)
- [123](./123-audit-gap-source-key-set-completeness.md)'s upstream completeness findings and its [asset](./123-asset-gap-source-key-set-completeness.md): the pre-snapshot 39 keys are queued by [166](./166-queue-pre-snapshot-source-omissions.md) and the post-snapshot 95 by [165](./165-audit-post-snapshot-upstream-additions.md). Fold a key into a Phase 2 packet only when that key's own queue ticket has assigned it there; do not absorb an open queue segment into the re-authoring plan.
- [159](./159-gate-merge-closed-perf-and-proptest-into-branch.md)'s late-merge delta from the final closure of `perf-vs-orca` and `proptest-openrscad`
- The current resolution state of open HITL rulings (`125`, `127`, `128`, `148`, `153`) so any still-open ruling is wired as a native `Blocked by:` edge on the exact Phase 2 batch tickets that depend on it.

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

## Answer
