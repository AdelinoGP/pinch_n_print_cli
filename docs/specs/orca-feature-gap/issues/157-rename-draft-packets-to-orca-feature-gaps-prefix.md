# 157 — Rename the 52 draft packets to `orca-feature-gaps_01`–`52` and record legacy provenance

Type: task
Status: resolved
Assignee: wayfinder session (ses_dd57883daffewtJzE0DZy1TCcH) — claimed & resolved 2026-11-30
Blocked by: —
Map: ../map.md

## Question

All 52 unimplemented draft packets under `docs/spec_packets/` (`253-*` through `307-*`) use the retired bare-number directory convention, and three of them (`253-part-cooling-fan-scale-and-cooling-keys`, `254a-prime-tower-geometry-keys`, `254b-prime-tower-interface-and-ramming`) **collide numerically** with already-archived master packets in `docs/spec_packets/_OLD/` (`253-build-guests-incremental-and-shared-target.md`, `254-exact-perimeter-spatial-queries.md`).

Execute a **pure structural rename and provenance migration** (no packet content rewrites yet — those run in Phase 2 after triage and the final master merge) to bring directory naming into compliance with `docs/spec_packets/README.md` (`<prefix>_<NN>_<packet-name>/`) using the user-selected prefix **`orca-feature-gaps`**:

1. **Derive the exact set of branch draft packets from disk** (`git diff --name-only --diff-filter=A origin/master..HEAD -- docs/spec_packets/` or listing `docs/spec_packets/[23][0-9][0-9]*`). Confirm the count at claim time (52 at filing, 2026-11-23).
2. **Assign sequential numbers `01` through `<N>` in clean dependency / domain-execution order:** `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (matching `proptest-openrscad_01_<slug>/` and `config-scope-resolution_01_<slug>/`, eliminating legacy gaps like missing `261` / `268`–`274` and `a`/`b` suffixes). Verify prerequisite ordering (e.g., prime-tower stack `254a → 254b → 255 → 307`, fuzzy-skin `259a → 259b`, support-interface `260a → 260b`, infill `262a → 262b`, slice-mutating passes).
3. **`git mv` every draft packet directory** to its new `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` path.
4. **Stamp provenance in front matter:** in each moved `packet.spec.md`, update `packet:` / id metadata to the new directory name and add `legacy_id:` recording both the historical directory id (e.g. `254a-prime-tower-geometry-keys`) and queue slot (`P02`), without modifying the body or converting 5-file → 2-file yet (Phase 2 owns the 2-file SOTA rewrite).
5. **Publish a provenance mapping table** (either in this ticket's `## Answer` or a linked `./157-asset-packet-provenance-map.md`) mapping `old dir ↔ queue slot ↔ new dir`, and update active cross-references in:
   - `docs/specs/orca-feature-gap/map.md` (including superseding ticket `06`'s bare-number directory allocation rule with the `orca-feature-gaps_<NN>_<slug>/` rule)
   - Open tickets under `docs/specs/orca-feature-gap/issues/` that cite any of the 52 packet directories
   - Cross-packet `prerequisites:` / `depends_on:` references inside the 52 moved packets
6. **Verify zero broken in-repo links** to the old `docs/spec_packets/253-`..`307-` paths in active (non-historical-record) references, and confirm `cargo xtask` / `docs/spec_packets/README.md` conventions are satisfied. Note that once assigned, numbers are stable: any packet dissolved in Phase 2 becomes `status: superseded` or archived without renumbering siblings.

### Obligations

- **Pure move + provenance only:** do not rewrite packet designs, ACs, or 5-file → 2-file layout here; keep the diff mechanically reviewable so [158 — Triage all 52 draft packets for architectural drift, SOTA quality gaps, and Phase 2 batching](./158-triage-draft-packets-for-drift-and-phase2-batching.md) can cite the clean new directory names.
- Re-derive every packet directory and reference from disk at claim time.

## Answer

**Done (2026-11-30; base `1bd16ba9` plus this ticket's claim edit).** All 52
legacy draft packets now live at `docs/spec_packets/orca-feature-gaps_01`–`_52`;
no bare-number queue directory remains.

### Numbering

Numbers `01`–`52` are assigned in **queue order** — the `P##` slots of
[05's packet list](./05-asset-packet-list.md) — so the directory order and the
cheapest-first execution order now agree. Split pairs stay consecutive
(`254a/254b` → `02/03`, `257a/257b` → `06/07`, `259a/259b` → `09/10`,
`262a/262b` → `11/12`, `260a/260b` → `15/16`). `307-prime-tower-body-parity`
(dissolved queue slots P22 + P24) is `_20`, after the prime-tower stack it
depends on: `254a → 254b → 255 → 307` is now `02 → 03 → 04 → 20`.
`orca-feature-gaps_53` and `_54` already existed and keep their numbers. At
resolution time the next free prefix number measured 55; re-derive it from
disk at the next authoring session rather than trusting that figure.

The full `old dir ↔ queue slot ↔ new dir` table is the
[provenance asset](./157-asset-packet-provenance-map.md).

### Mechanical changes

- **52 `git mv` renames** — every packet kept its file history. `_OLD/253-…`
  and `_OLD/254-…` archive digests are unrelated master artifacts and were not
  touched; the collision that motivated this ticket is gone because no queue
  directory uses a bare number.
- **Provenance front matter** in all 52 `packet.spec.md`: `packet:` now names
  the new directory, and `legacy_id: <old dir> (<P##>)` records the historical
  id and queue slot. The H1 was updated where it held the old directory id.
- **Cross-reference rewrite**: 304 files contained at least one full legacy
  directory name and were rewritten (map, open and resolved tickets, packet
  bodies, relative cross-packet links, `implementation-plan.md` links). Body
  prose, ACs and the 5-file layout are otherwise untouched — Phase 2 owns the
  two-file SOTA rewrite.
- **Ticket 06's rule superseded**: the map's 06 decision entry and 06's own
  answer now record that directory naming is `<prefix>_<NN>_<slug>/`; the
  derive-from-disk, one-number-at-a-time allocation rule still stands.

### Verification (measured this session)

| Check | Result |
|---|---|
| `ls -d docs/spec_packets/[0-9]*` (legacy queue dirs) | **0** |
| `orca-feature-gaps_*` directories | **54** = 52 renamed + `_53`, `_54` untouched |
| `packet:` field equals directory name | **54/54** |
| `legacy_id` present exactly once | **52/52** renamed packets |
| Markdown links targeting a legacy packet directory | **0** |
| Markdown links targeting a new packet directory resolving on disk | **17/17** |
| `git diff --check` | clean (exit 0) |
| Rust/source files changed | **0** — no build/clippy/literal/fmt gate is triggered by a docs-only move |

### Pre-existing conditions (not fixed here; Phase 2 owns body rewrites)

- 43 local markdown links inside legacy packet bodies are already one `..`
  short (`../specs/…` from `docs/spec_packets/<packet>/` resolves to
  `docs/spec_packets/specs/…`). None references a renamed directory and the
  rename neither created nor deepened them.
- Some AC commands grep strings such as `'303-elefant-foot'` in
  `04-asset-tier-assignment.md` / `05-asset-packet-list.md`, which never
  contained that shorthand — pre-existing false checks.
- Bare-number shorthand (`254a`, `299`, `267-precedent`) remains in body prose
  as historical language, per the "pure move + provenance only" obligation;
  the provenance asset resolves every such id.

### Unblocked

[158 — Triage all 52 draft packets](./158-triage-draft-packets-for-drift-and-phase2-batching.md)
now has all four blockers resolved (149, 154, 155, 157) and is on the frontier.
