# 123 — Audit the gap source's key set for completeness against upstream

Type: research
Status: resolved
Assignee: wayfinder session (ses_de4a8692effegJ9mmdnPefysT7) — claimed 2026-11-27, resolved 2026-11-27
Blocked by: —
Map: ../map.md

## Question

**Is `docs/ORCA_CONFIG_REFERENCE.md`'s row set complete against upstream
OrcaSlicer, and if not, what is missing?**

Filed by ticket 30. Canonical's flush path reads two keys this map has never
heard of — `flush_multiplier_fast` and `prime_volume_mode`, both consumed by
`ToolOrdering::prepare_flush_matrices` on the `prime_volume_mode == pvmFast`
branch — and **neither appears anywhere in `docs/ORCA_CONFIG_REFERENCE.md`**.
They are therefore absent from ticket 03's scoped gap, from
[04's tier table](./04-asset-tier-assignment.md), and from every packet in
[05](./05-asset-packet-list.md).

This is a different defect from the one ticket 01 measured. Ticket 01 audited the
reference's hand-maintained ✅/❌ **"In Codebase" column** against this tree and
found it wrong on 66 of 574 FFF keys. It did not ask whether the **row set
itself** is complete against upstream — a key that is missing from the snapshot
has no column to be wrong.

**Why it matters to the destination.** The map's destination is that every FFF
OrcaSlicer feature this port is missing is closed. The queue is derived from the
snapshot. If the snapshot under-reports upstream, closing every remaining queue
ticket does not reach the destination, and nothing in the current map would
reveal that.

### What to do

Re-derive the key set from an OrcaSlicer checkout — `PrintConfigDef::init_fff_params`
(`PrintConfig.cpp`) is the enumeration, one `this->add("<key>", co<Type>)` per key —
and diff it against the snapshot's rows. Note that a local checkout may itself be
a different revision from whatever the snapshot was taken against; say which
revision the diff was taken at, and treat that revision as a ledger fact rather
than freezing it into the tier table.

For each key the diff surfaces, the answer should record:

- the key, its canonical type and default;
- whether it has a read site inside `libslic3r/`'s slicing pipeline — **authoring
  rule 3** applies unchanged, and a key that fails it is out of scope, never
  declared "for parity";
- which existing owner/packet it would belong to, if it survives rule 3.

Both confirmed instances so far are canonical's fast-purge branch, whose own
in-tree comment calls `flush_multiplier_fast` inert for the shipping fleet and
keeps it out of the g-code config block. The missing rows may skew toward keys
that are dead anyway — **or may not**; do not assume the sample generalises.

### Scoping

The *size* of this is unknown until the diff is run, and that is the point of
running it. Resolve this ticket with the diff and the per-key triage. If the
surviving set is large enough to need its own packets or its own queue segment,
say so and file those as separate tickets rather than absorbing them here — and
if the count moves, remember the scoped queue target (currently 407) is a
**ledger fact**: re-derive it, do not quote it.


### Four more confirmed absentees (ticket 33, 2026-09-03)

Ticket 33 hit the same gap from the other direction: it could not close
`calib_flowrate_topinfill_special_order` without a key that is not in the queue.
All four below are defined in canonical `PrintConfig.cpp` and read in the slicing
pipeline (so they pass authoring rule 3), and none appears anywhere in
`docs/ORCA_CONFIG_REFERENCE.md`:

| key | canonical read site | note |
| --- | --- | --- |
| `top_surface_fill_order` | `Fill/Fill.cpp`, gated on pattern ∈ {`ipConcentric`, `ipArchimedeanChords`, `ipOctagramSpiral`}; invalidation set in `PrintObject.cpp` | `coEnum` `default`/`outward`/`inward`. **Now implemented by packet 275** |
| `bottom_surface_fill_order` | same | same. **Now implemented by packet 275** |
| `separated_infills` | 8 read sites outside `PrintConfig`/`Preset` | untriaged |
| `center_of_surface_pattern` | 12 read sites outside `PrintConfig`/`Preset` | untriaged |

This raises the confirmed-absent count from ticket 30's two to six, and — unlike
the fast-purge pair — these are **not** dead-in-canonical, which weakens the
"the missing rows may skew toward keys that are dead anyway" hypothesis above.
Two of the six were only found because a ticket tripped over them; nobody diffed
for them. Treat that as evidence the row-set diff is worth running, not as the
result of one.

**Do not re-derive the two fill-order keys as new queue work** — packet 275 owns
them. The remaining two are untriaged and belong to this ticket's diff.

## Answer

**Resolved 2026-11-27. The reference's row set is not complete, and the six
known absentees are evidence of staleness, not of snapshot-time omissions.**
Full per-key evidence: [the asset](./123-asset-gap-source-key-set-completeness.md).

The diff was taken at canonical `HEAD 3e1daccd7c` (2026-09-15,
`nightly-builds-1078-g3e1daccd7c`) against the reference's recorded generation
date 2026-05-19. The reference records no source revision, so its source cannot
be reproduced exactly; every count below is a fact about the audit pin.

### 1. The row-set answer

- **134 active FFF keys** in `PrintConfigDef::init_common_params` +
  `init_fff_params` are absent from both the feature tables and the
  cross-reference index (raw textual diff 136; `adaptive_layer_height` and
  `spaghetti_detector` are commented out and excluded).
- **39 of them existed before the recorded snapshot date** — the true row-set
  omissions, Table A in the asset.
- **95 were added upstream after the snapshot** — staleness, Table B. This
  includes every one of the six known absentees: `flush_multiplier_fast` and
  `prime_volume_mode` (2026-07-09), `top_surface_fill_order` and
  `bottom_surface_fill_order` (2026-07-14), `separated_infills` and
  `center_of_surface_pattern` (2026-07-08). They are not evidence that the
  generator dropped rows that existed; they are evidence that a 2026-05-19
  snapshot is four months behind the audit pin.
- The reference's own coverage report does not reconcile: it claims 814
  `def.add` keys / ~740 documented / 167 unclassified, while its tables hold 646
  unique keys and its index 682. It records no exclusion rule and no source
  revision.

### 2. The 39 pre-snapshot omissions

| disposition | count | gist |
|---|---:|---|
| live in the port | 5 | two role-change G-code keys, `filament_extruder_id`, `wall_maximum_deviation`, `wall_maximum_resolution` — reference false negatives, not work |
| carried by an existing ticket/packet | 5 | three fuzzy-ripple keys (packet 259b; ticket 14's list needs them), `part_cooling_fan_min_pwm` (161), `has_filament_switcher` (142/P63) |
| recorded divergence | 3 | two per-filament air-filtration keys (packet 253 DIV-A), `wipe_tower_type` (307 / DEV-201) |
| dead in the slicing pipeline | 4 | `ironing_expansion` (GUI only), `enable_long_retraction_when_cut` (legacy master; feature keys are in 276/277), `preset_name` / `preset_names` (preset plumbing) |
| **clear gaps, no owner** | **16** | infill/elefant 1, brim 2, wipe tower 3, travel accel/jerk 2, additional-fan placeholders 3, dynamic filament map 1, ZAA 4 |
| **input shaping, pending ruling** | **6** | `input_shaping_emit/type/damp_x/damp_y/freq_x/freq_y`; packet 267 records `DIV-267-4` but the divergence suppresses a feature rather than improving on it |

The 16 clear gaps are listed with canonical read sites in Table A. The 5
carried keys are missing from the tree but already owned; they were never in
the queue count because they were never in the reference.

### 3. Queue-count consequence

The old **407** target is stale and must not be carried forward. The audit adds
**21 confirmed keys** (16 clear + 5 carried) plus **6 more if ticket 167 queues
input shaping**. The 95 post-snapshot keys are a separate population and are
not in that delta. [166](./166-queue-pre-snapshot-source-omissions.md) owns the
tiering, fold-or-packet decisions, and the re-derived target; do not quote a
new absolute number until it has re-derived one from
[04](./04-asset-tier-assignment.md) and [05](./05-asset-packet-list.md).

### 4. Follow-ons

- [165](./165-audit-post-snapshot-upstream-additions.md) — triage the 84
  untriaged post-snapshot keys (7 live, 2 carried by 275, 2 excluded by 05's
  P23 note are already classified).
- [166](./166-queue-pre-snapshot-source-omissions.md) — queue the 21 confirmed
  pre-snapshot keys and update the three carrying tickets.
- [167](./167-rule-on-input-shaping-divergence.md) — the HITL ruling on
  `DIV-267-4` and the six input-shaping keys.

### 5. Verification and gaps

Research only: no production code, manifest, or test changed; no build/test gate
applies. The key enumeration, the table/index parse, the first-appearance
history, and the read-site probe are reproducible from the asset's **Reproduce**
section; the audit's scratch dump is `target/scratch/123-all-triage.json`.
Gaps: (a) the reference's source revision is unrecorded, so "pre-snapshot" is a
commit-date boundary, not a proof the key was in the generator's input — the
2026-05-19 `part_cooling_fan_min_pwm` commit is the explicit boundary case;
(b) the bare-identifier read-site probe can miss a read reached through a
differently named member, so the 19 "no pipeline read found" post-snapshot keys
are a follow-on question, not a ruling; (c) the 16 clear gaps' owners are
signposts, not tiered decisions — 166 does that work.
