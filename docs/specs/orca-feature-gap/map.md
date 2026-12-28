# Map: Close the OrcaSlicer FFF feature gap

Label: `wayfinder:map`

## Destination

Every FFF (non-SLA) OrcaSlicer *feature* Pinch 'n Print is still missing is
**closed** — each one either landed in the tree or consciously ruled out of
scope. Work is ordered **cheapest-first** (smallest diff before new geometry).

How a feature closes depends on its size, per the **Packets are for complex
implementation only** rule in Notes: small config-key work is **implemented
directly in its ticket's session**; only work needing new geometry, a new
IR/WIT field, a new module, or more than one session gets a **fully authored
two-file spec packet** under `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/`
(`packet.spec.md` + `implementation-plan.md`, governed by
`docs/spec_packets/README.md`, `docs/22_test_quality.md`, and this map's
Authoring Rules 1–6; `/spec-review --preflight` is optional).

The config keys are the *inventory* of the gap, not the deliverable. A key is
"covered" only when the behaviour OrcaSlicer attaches to it exists in this
tree and the key drives it, **and that behaviour equals canonical's** — read
from the designated oracle and shown equal against the installed OrcaSlicer on
synthetic models (Authoring Rule 8). Tests written from the implementer's own
reading of canonical are not evidence of covering a key: ticket 161 closed with
16/16 green and two parity bugs that only a comparison against canonical found.
A packet that declares keys in a manifest, pads
them into the CONFIG_BLOCK, and records the behaviour as a "gap" covers
nothing — see **Authoring rules** in Notes.

The map is done when every in-scope feature is either landed in the tree,
carried by an authored packet, or consciously ruled out of scope. Packet
implementation (`/swarm`) runs off-map, after; direct implementation does not.

## Notes

- **Frontier priority (user ruling, 2026-12-07): re-author before new authoring.** When choosing the next frontier ticket, take any *unblocked* Phase 2 re-authoring ticket ([209](issues/209-reauthor-prime-tower-stack.md)–[219](issues/219-reauthor-first-layer-and-slow-down-speeds.md)) ahead of every new packet-authoring ticket. Blocking is unchanged: a blocked re-authoring ticket stays blocked.
  - Unblocked now (updated 2026-12-26; `209`, `214`, `215`, `216`, `217`, `218`, `219` resolved): **none** — only two Phase 2 re-authoring tickets remain blocked below:
  - Still blocked:
    - [210](issues/210-reauthor-skirt-brim-and-placement-validation.md) waits on [197](issues/197-compute-object-skirt-offset-in-sequential-validator.md), [198](issues/198-implement-per-object-extruder-assignment.md);
    - [211](issues/211-reauthor-fuzzy-skin.md) waits on [187](issues/187-implement-canonical-fuzzy-skin-overhang-reversal.md).

    As each one unblocks, it goes ahead of new authoring.
  - Other tickets that consume packet 54 (`119`, `136`–`147`, `173`–`178`, `226`) also wait for its implementation.
- **⚠ RE-ALIGNMENT WAVE (narrowed 2026-11-26 by
  [156](issues/156-reconcile-map-notes-stale-warnings-and-remaining-open-tickets.md))
  — the Map Notes are now re-grounded (154/155 verdicts applied) and the open
  tickets' premises start from truth; what remains in flight is the set of open
  HITL rulings (125 resolved 2026-11-27 as ADR-0075; 127 and 128 ruled
  2026-11-30; 148 resolved 2026-12-02 as ADR-0077) and Phase 2 re-alignment of the 52
  pre-2026-11 draft packets — treat those draft packets as unverified until
  re-authored.** Original 2026-11-23 warning, now historical: treat pre-2026-11
  Notes, open
  tickets, and draft packets as unverified until re-grounded. This branch
  (`orca-feature-gaps`) paused on 2026-09-11 (`fb58aaf6`) while `origin/master`
  landed `config-scope-resolution` (ADRs 0067–0070), `layer-module-preparation`
  (ADRs 0066, 0071, 0073, 0074), `test-quality-remediation` (ADRs 0064–0065,
  `docs/22_test_quality.md`), `perf-vs-orca` (ADR-0072), `proptest-openrscad`
  (packets 01–14 on `master`; 15–17 still unlanded),
  and the 2026-11-05 two-file `<prefix>_<NN>_<name>/` packet standard
  (`docs/spec_packets/README.md`). User rulings (2026-11-23) govern the
  recovery wave (`151`–`160` plus `149` and `123`):
  1. **Two-phase sequencing:** Phase 1 runs now — branch merge-integrity &
     gates ([151](issues/151-audit-merge-residue-and-bring-branch-gates-green.md)),
     deep audit + rulings on non-rename "canonicity" branch commits
     ([152](issues/152-deep-audit-non-rename-branch-behaviour-commits.md) →
     [153](issues/153-rule-on-questionable-canonicity-and-superseded-branch-commits.md)),
     architectural re-grounding of config-scope and layer-prep/feedrate
     ([154](issues/154-reground-config-scope-assumptions-on-map-and-open-tickets.md),
     [155](issues/155-reground-layer-preparation-and-feedrate-on-map-and-open-tickets.md)
     → [156](issues/156-reconcile-map-notes-stale-warnings-and-remaining-open-tickets.md)),
     gap-inventory refresh ([149](issues/149-measure-resolvedconfig-blind-spot-in-gap-inventory.md)
     and [123](issues/123-audit-gap-source-key-set-completeness.md)), packet
     directory rename ([157](issues/157-rename-draft-packets-to-orca-feature-gaps-prefix.md)),
     and 52-packet drift/SOTA triage ([158](issues/158-triage-draft-packets-for-drift-and-phase2-batching.md)).
     **Phase 2** (eager SOTA 2-file re-authoring of the 52 draft packets,
     graduated by [160](issues/160-graduate-phase2-sota-packet-reauthoring-batches.md))
     is gated on [159](issues/159-gate-merge-closed-perf-and-proptest-into-branch.md).
     The branch-sync half of that gate is satisfied (PR #11, `4dcc2e32`), and
     **as of 2026-11-30 the upstream half is satisfied too**: `origin/master`
     now carries `proptest-openrscad` packets 15–17 (PR #12 plus the packet-17
     closure commits) and `docs/testing/proptest-rollout-evidence.md`;
     `orca-feature-gaps` merged `origin/master` as `823b44f4` (35 commits, check
     green, 49 guests rebuilt fresh). [159](issues/159-gate-merge-closed-perf-and-proptest-into-branch.md)
     was **resolved 2026-12-02**, so the gate is satisfied and Phase 2
     tickets 209–224 are unblocked on it.
  2. **Modern packet & quality standard (supersedes ticket 06's bare-number
     rule):** all draft and future packets use sequential prefix naming
     `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (eliminating the
     `_OLD/253` & `_OLD/254` collision), the two-file layout (`packet.spec.md`
     + `implementation-plan.md`), `docs/22_test_quality.md`, and Authoring
     Rules 1–6; `/spec-review --preflight` is optional.
  3. ~~**Branch code stays on `orca-feature-gaps` for now:** do not open an
     upstream PR to `master` as part of this wave.~~ **Superseded 2026-11-26.**
     The branch was merged to `master` as PR #11 (merge commit `4dcc2e32`),
     nine of nine checks green. Work continues on `orca-feature-gaps`
     fast-forwarded to `origin/master`, and lands by PR. The "no upstream PR"
     clause no longer binds anything. Phase 2's remaining gate is the upstream
     half of
     [159](issues/159-gate-merge-closed-perf-and-proptest-into-branch.md).
  4. **Older-LLM quality bar:** all pre-2026-11 tickets and draft packets were
     authored by earlier models; Phase 2 re-authoring tickets may freely
     redesign seams, fold/split packets, dissolve live/dead ones, or demote
     small items to direct implementation against current SOTA standards.

- **The post-merge ruling queue is filed (2026-11-26).**
  [153](issues/153-rule-on-questionable-canonicity-and-superseded-branch-commits.md)
  disposed every `questionable-for-ruling` and `superseded-by-master` commit
  from [152's audit](issues/152-asset-branch-behaviour-audit.md): the fifth fill
  role is adopted (DEV-208), claim-holder validation runs at every resolved
  scope, canonical flush fallbacks are implemented, the ADR-0072 speed floor
  admits 0 on the three AUTO keys, and the remainder is kept with recorded
  divergences. Two follow-ons are filed rather than folded into the merge:
  [162](issues/162-delete-production-dead-overlay-engine.md) deletes the
  production-dead overlay engine (`ResolvedConfig::overlay_onto` /
  `overlay_resolved`, reachable only from the `host_config: None` path)
  immediately after the merge, and
  [135](issues/135-author-packet-support-base-pattern-holder.md) owns the
  missing support base-pattern holder/algorithm seam while master's
  `support_base_pattern` declaration and `traditional-base-pattern` capability
  stay.
- **Domain:** 3D-printing slicer config/feature parity with OrcaSlicer. The gap
  source is `docs/ORCA_CONFIG_REFERENCE.md` — an upstream snapshot whose
  ✅/❌ "In Codebase" column is **hand-maintained and measurably wrong** (only
  the `Default` column is machine-read, by `xtask/src/gen_config_docs.rs`).
  Ticket 01 measured it: wrong on 66 of 574 FFF keys. **Never size anything off
  that column** — use ticket 01's asset, or re-derive.
- **The row set is incomplete too, and the snapshot is stale (ticket 123,
  2026-11-27).** 134 active FFF keys in `PrintConfigDef::init_common_params` +
  `init_fff_params` are absent from both the reference's feature tables and its
  cross-reference index: **39 existed before the recorded 2026-05-19 snapshot date** (the true
  row-set omissions) and **95 were added upstream after it** (staleness). The
  six absentees tickets 30 and 33 found are all in the second group, so they
  are not evidence the generator dropped existing rows. The reference records
  no source revision and its own coverage report does not reconcile (it claims
  814 `def.add` keys / ~740 documented / 167 unclassified against 646 unique
  table keys and 682 index keys). Use
  [123's asset](issues/123-asset-gap-source-key-set-completeness.md) as the
  mechanical inventory; the reference remains useful for defaults and
  descriptions, not as a completeness oracle. The 39 resolve to **16 clear
  gaps** (including ticket 93's `elefant_foot_layers_density`), **5
  already-carried keys, 6 input-shaping keys pending a ruling, 5 live keys, 3
  recorded divergences, 4 dead**; the 95 are a separate population.
  [166](issues/166-queue-pre-snapshot-source-omissions.md) queues the
  pre-snapshot set, [165](issues/165-audit-post-snapshot-upstream-additions.md)
  audits the post-snapshot set, and
  [167](issues/167-rule-on-input-shaping-divergence.md) rules on
  `DIV-267-4`.
- **Pinch 'n Print renamed Orca's keys — now being standardised away.**
  Ticket 07's ruling: **standardise to Orca's names**, not document. The rename
  workstream is tickets **99–107** (24 keys after ticket 105's re-adjudication
  and ticket 107's closure: 21 exact rows + 2 duplicate collapses —
  `infill_density` → `sparse_infill_density` and `infill_speed` →
  `sparse_infill_speed`; `infill_overlap` was re-adjudicated a PnP-specific
  decision point, not a duplicate, and stays — + `ironing_spacing_mm` —
  `resolution`
  was re-judged a **gap**, not a rename: canonical applies it as a
  generation-time *global* simplify, the host's `gcode_resolution` is emit-time
  and per-role, so the two are different decision points; the key now rides
  queue packet P51 and `gcode_resolution` stays PnP-specific); ticket 108
  (filed by ticket 10's authoring) adjudicates a possible 25th —
  `wipe_tower_speed` → `wipe_tower_max_purge_speed` — resolved by ticket 108
  with the canonical purge-speed cap. It **gates the queue by owner** — each
  packet ticket is blocked by the rename tickets that touch *its* owner (wired
  in ticket 100 after the original wiring was found to gate nothing: 09–98 were
  blocked only by the already-resolved 06). 20 packets touch no renamed owner
  and carry no gate. `03-asset-scoped-gap.md` remains the historical
  adjudication; each workstream ticket updates its own rows there. The 34
  Pinch-specific keys and the `raft_layers` 1→3 split (a strict superset — not
  a gap) stay untouched. The two narrowed ironing enums were reclassified as
  **gaps**: P14 +`ironing_type`, P15 +`support_ironing` (see Decisions so far).
- **A rename is not automatically mechanical — check the *value* format too.**
  Ticket 100 found `bed_shape` → `printable_area` changes how the value is
  spelled, not just the key: Orca writes the bed as point strings
  (`["0x0","250x0",…]`), this port as an interleaved float list. Adopting the
  name alone broke 3MF ingestion. Before closing a rename, resolve a real Orca
  3MF through it, not just the unit tests.
- **The deviation gate compares booleans as of ticket 100.** It did not before
  (`num_of` returned `None` for `toml::Value::Boolean`), so any pre-100 claim
  that a boolean default "matches Orca" was never actually checked. Re-verify
  rather than trust those.
- **A manifest `default =` is DEAD for any key that also exists as a
  host-declared key — checking the manifest proves nothing** (re-grounded by
  [154](issues/154-asset-config-scope-regrounding.md) § 1 against
  `config-scope-resolution` ADR-0067). The host declaration channels are
  `ResolvedConfig::host_config_keys()` and `HOST_RUNTIME_KEYS`
  (`crates/slicer-ir/src/resolved_config.rs`) plus `SPEED_KEYS`
  (`crates/slicer-ir/src/feedrate.rs`): `assemble_registry`
  (`crates/slicer-config/src/lib.rs`) takes the host default unconditionally —
  a module `default =` on such a key is documentation-only and warns
  `RegistryWarning::ModuleDefaultForHostKey` — and `seed_registry_defaults`
  (`crates/slicer-config/src/resolution.rs`) skips
  `ResolvedConfig::typed_field_keys()`, so the typed macro default reaches the
  module and the manifest's value is never consulted. **Retired for non-host
  module keys:** the old `ConfigBoundsIndex::schema_defaults` percent-only
  back-fill is gone from the production path (`run_slice_shared`,
  `crates/slicer-runtime/src/run.rs`, resolves through `resolve_scope_stack`);
  `seed_registry_defaults` now seeds every declared wire type into
  `ResolvedConfig.extensions`. Historical instance: `sparse_infill_speed`
  (three manifests said `100.0`, modules received `50.0`) — resolved by ticket
  114. **Consequence: every "default aligned to canonical" claim in tickets
  99–107 and packets 253–266 that was verified by reading a manifest is
  unverified for this class of key.** Not enumerated. Before asserting a default
  matches, compare the host channel's value (2026-09-01 grilling, Q11).
  **The same hazard reaches `docs/config/host-keys.toml`'s `[speeds]` table.**
  `speeds_match_feedrate_default`
  (`crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs`) locks those rows
  against the lived default. For 24 of 27 rows `FeedrateConfig::default()` *is*
  the live source (the registry seeds it); for the three keys that are also
  `ResolvedConfig` typed fields, `seed_registry_defaults` skips the seed and the
  typed field wins. The lock now resolves each row through
  `ResolvedConfig::typed_field_keys()` + `to_config_map()` first, so this class
  cannot recur silently. **Corrected 2026-11-27 by
  [164](issues/164-align-typed-wall-speed-defaults-and-decouple-the-speed-doc-lock.md):**
  `outer_wall_speed` and `inner_wall_speed` were documented at 60.0 but shipped
  50.0 in `ResolvedConfig`, and the old lock compared only
  `FeedrateConfig::default()` — so it was green while the slicer emitted
  50 mm/s. Both typed defaults are now canonical 60.0 (measured `F3000` →
  `F3600`; CONFIG_BLOCK 50 → 60), and the false-green is falsified by the new
  assertion. A leftover of the same bound class remains open as
  [169](issues/169-retire-invented-max-on-host-owned-wall-speeds.md).
- **Ticket 01's asset cannot see a key that lives only in `ResolvedConfig` — a
  false-negative class in the same direction as the ✅/❌ column it replaced.** Measured by
  ticket 96. Ticket 01's own Reproduction scrapes live keys from module `[config.schema]`
  manifests, `docs/config/host-keys.toml` and a `get_*`/`ConfigKey::from` literal sweep;
  **`ResolvedConfig`'s `cli "..."` / `cli_opt "..."` declarations
  (`crates/slicer-ir/src/resolved_config.rs`) are not a source.** A key that is CLI-bound,
  resolved host-side, read by a host algorithm and declared in no manifest therefore reads
  `live=no`, indistinguishable from a key that does not exist. **30 of the 73 `cli`/`cli_opt`
  keys are marked `live=no` in the asset** — an upper bound mixing original false negatives
  with post-2026-08-07 rot, which nobody has split. At least three are provably original
  (`mmu_segmented_region_max_width`, `mmu_segmented_region_interlocking_depth` and the beam
  bool all landed in `b18c00b3`, 2026-06-13, two months before the asset), and the first two
  are **ticket 98's entire key list**. [149](issues/149-measure-resolvedconfig-blind-spot-in-gap-inventory.md)
  measures it and carries the reproduction. Until it resolves, "the asset says `live=no`" is
  **not** evidence a key is unimplemented — check `ResolvedConfig` too.
- **A PnP-invented key name can hide a shipped canonical read site, and the rename pool
  never saw it.** Ticket 96 found `mmu_segmented_region_interlocking_beam` in
  `ResolvedConfig`; canonical has no such key — `PrintConfig.{cpp,hpp}` declare plain
  **`interlocking_beam`** as a `PrintObjectConfig` member, while
  `mmu_segmented_region_interlocking_depth` and `mmu_segmented_region_max_width` genuinely do
  carry that prefix. The invented spelling shipped one of the key's **two** canonical read
  sites (`multi_material_segmentation_by_painting`'s `!interlocking_beam` guard on
  `cut_segmented_layers`, implemented as `run_phase5_width_limit`) while the asset counted the
  key as a gap. It was never in tickets 99–108's 24-key rename pool because ticket 03 could
  only adjudicate renames it could see, and the note above is why it could not see this one.
  Packet 306 retires it to the canonical spelling, no alias. **Before treating a queue key as
  absent, grep for its behaviour, not only its name** — and when a PnP name is a canonical
  name with a plausible-looking prefix bolted on, suspect an invention rather than a
  convention.
- **Before correcting a tier-table owner away from a module, name the specific stage and
  check *that* stage's commit type. Never reason from another stage's limitation.**
  Ticket 96's first revision moved the whole interlocking pass to a host prepass built-in on
  the strength of "a guest module cannot write slices at all". That is a fact about
  `PrepassStageOutput` (`crates/slicer-core/src/stage_io.rs`), which has no `SliceIR` variant
  — it is true of the **prepass** seam only and says nothing about `Layer::SlicePostProcess`,
  which has `LayerStageCommit::SlicePostProcess { polygon_updates: Vec<(RegionKey,
  Vec<ExPolygon>)> }` (`crates/slicer-ir/src/stage_io.rs`) for precisely this. The user caught
  it. A second bad reason rode with it — "the algorithm is whole-object, not per-layer" —
  which conflated a global **analysis** phase with a per-layer **application** phase.
  Four seams carry cross-layer work, and the choice is decided by **who consumes the
  result**, not by whether the work is cross-layer
  ([155's asset](issues/155-asset-layer-prep-and-feedrate-regrounding.md) § A3):

  1. **Private `LayerPreparation::prepare_print`** (`crates/slicer-sdk/src/preparation.rs`;
     `[preparation]` manifest table) — a plan for **exactly one module**, published as
     opaque named pieces, read back only by that module's own Layer stage. No WIT record,
     no `LayerStageInput` field, no new stage. Shipped example: `LightningInfill::prepare_print`
     (`modules/core-modules/lightning-infill/src/preparation.rs`).
  2. **Public prepass IR** (`PrepassStageOutput`, `crates/slicer-core/src/stage_io.rs`) —
     when **more than one module**, or a host algorithm, consumes a whole-print analysis,
     or when it is a versioned cross-boundary contract. Live examples: `SeamPlanIR` →
     `LayerStageInput.seam_plan`, `SupportPlanIR` → `support_plan`, `SurfaceClassificationIR`
     → `surface_classification` (also read by `PrePass::OverhangAnnotation`), `RegionMapIR`,
     `LayerPlanIR`, `SupportGeometryIR`; specialist package `slicer:support-queries@1.0.0`
     + `exact-z-support-query`.
  3. **Host built-in prepass** (`run_builtin_stage`, `crates/slicer-runtime/src/prepass.rs`;
     `STAGE_ORDER` + the test-local `HOST_ONLY_STAGES`) — when the pass **mutates blackboard
     IR** and must finish before any consumer. Examples: `PrePass::Slice`, `OverhangAnnotation`,
     `ShellClassification` (`commit_shell_classification_builtin`, the clone-mutate-
     `replace_slice_ir` precedent), `SupportAnalysis`, `RegionMapping`.
  4. **PrePass slice-mutating module seams ([ADR-0077](../../adr/0077-prepass-slice-postprocess-seams-and-multi-mutator-ordering.md),
     ruled 2026-12-02 by [148](issues/148-rule-slice-mutating-pass-home.md);
     implemented by [`orca-feature-gaps_60_prepass-slice-postprocess-seams`](../../spec_packets/orca-feature-gaps_60_prepass-slice-postprocess-seams/packet.spec.md),
     authored in [225](issues/225-author-packet-prepass-slice-postprocess-seams-and-scheduler-ordering.md))**
     — Tier-2 `Layer::SlicePostProcess` is retired and replaced by **two
     whole-print PrePass module seams** sharing `slicer:prepass-slice-postprocess@1.0.0`
     (committing module-by-module via `Blackboard::replace_slice_ir`, with
     scheduler `IrWriteRead` self-cycle exemption for `SliceIR.regions.polygons`
     and manifest `after`/`before` soft ordering + `priority` tie-break matching
     `COMMUNITY_PRIORITY_FLOOR = 1000`):
     - **`PrePass::SliceTransform`** (immediately after `PrePass::Slice`, before
       `PrePass::OverhangAnnotation`, `PrePass::ShellClassification`,
       `PrePass::PaintSegmentation`, and `Support*`): core and community modules
       whose geometry edits must feed overhangs, bridges, shells, paint, and
       supports (`com.core.conical-overhang` → `com.core.slice-compensation`
       [coupled XY + EFC writing the optional un-EFC reference footprint
       `lslices_elfoot_uncompensated`] → `com.core.polyhole`). Syncs
       `region.infill_areas = region.polygons`; `classify_unsupported_bridge_areas`
       moves to `PrePass::ShellClassification` so bridges compute once after all
       `SliceTransform` modules.
     - **`PrePass::SlicePostProcess`** (final step of PrePass, after
       `PrePass::PaintSegmentation`, `Support*`, and `SeamPlanning`, before
       Tier-2 `Layer::Perimeters`): post-segmentation / pre-perimeter slice
       modifiers (`com.core.interlocking-beams` — whole-print directly, no
       `prepare_print` split — plus `path_z_updates` and post-analysis community
       modules). On commit, syncs `infill_areas = polygons` and automatically
       re-clips each object's layer-union `top_solid_fill`, `bottom_solid_fill`,
       `bridge_areas`, and `internal_solid_fill` onto updated sibling regions.
     - **Standing rule for the next slice-mutating pass:** ship it as a WASM
       module on `PrePass::SliceTransform` (if overhangs/bridges/shells/supports
       must observe the change) or `PrePass::SlicePostProcess` (if it runs after
       paint segmentation/supports) — never as a hardcoded host built-in, and
       never as a Tier-2 `Layer::SlicePostProcess` module.

  `LightningTreeIR` is **deleted** (ADR-0066 as amended 2026-10-20, ADR-0074;
  `TASK-577`); it is not an example of anything and must not be cited as one.
  `prepare_print` **plans**, it never mutates IR — slice-mutating features
  land on seam 4 (`PrePass::SliceTransform` or `PrePass::SlicePostProcess`),
  not on seam 3 host built-ins (seam 3 remains for structural host prepasses
  like `PrePass::Slice`, `OverhangAnnotation`, `ShellClassification`,
  `PaintSegmentation`, `SupportAnalysis`, and `RegionMapping`). **Watch the
  aggregate, not just each packet.** Tickets 94, 95 and 96 each proposed moving a queue key's
  owner from a module to the host, each with a plausible-looking case. 94's and 95's rest on
  different arguments and stand; 96's did not survive contact with the tree. The modular
  pipeline is this project's stated point (`docs/00_project_overview.md`), and it gets
  hollowed out one defensible-looking packet at a time — so a run of owner corrections in the
  same direction is itself evidence to re-examine, not a pattern to continue.
  Checklist before writing "the tier table's owner cannot work":
  1. Name the exact stage you are ruling out, not "a module".
  2. Read that stage's commit variant and ask whether it can express your output.
  3. If the blocker is cross-layer data, run the four-seam decision test above
     (who consumes the result — one module, several, or the host?) before
     concluding the whole pass is host-side.
  4. If two modules would collide on one stage, check narrow dotted write paths
     (`seam-placer`, `part-cooling`, `skirt-brim` all ship them) before re-homing either.
- **The scoped target is 407 queue keys** (03's 415 minus 04's 11 rulings plus
07's 2 reclassified ironing keys plus 99's 2 fan-scale keys — minus ticket
12's dead-in-canonical `brim_ears` ruling: **407**; the 406→407 step is
ticket 105's re-adjudication of `resolution` out of the rename pool into the
gap set; the 407→410 step is ticket 46's three source-missing
`*_filament_id` siblings; the 410→409 step is ticket 89 ruling P82's
`default_nozzle_volume_type` out of scope as preset-management machinery
(`default_bed_type` precedent); the 409→407 step is ticket 98 finding both
`mmu_segmented_region_*` keys already live as host built-ins (P91 dissolved);
per-key tier table in
  [`04-asset-tier-assignment.md`](issues/04-asset-tier-assignment.md), packet
  list in [`05-asset-packet-list.md`](issues/05-asset-packet-list.md). Size
  packets off those, never off the reference's ❌ column. **Updated 2026-12-04
  after [167](issues/167-rule-on-input-shaping-divergence.md) (+6),
  [166](issues/166-queue-pre-snapshot-source-omissions.md) (+21), and
  [165](issues/165-audit-post-snapshot-upstream-additions.md) (+59 = 57 new gaps
  + 2 newly carried reconciliations):** the re-derived scoped queue target is
  **493 keys** (`A=121, B=322, C=50, D=0, X=40`; 97 packets + 11 direct
  graduates). All 134 keys surfaced by ticket 123 are now dispositioned.
- **Execution override:** this map deliberately carries execution — packet
  *authoring* happens inside the map, not after it, and under the rule below so
  does the *implementation* of small config-key work. Only packeted
  implementation runs off-map.
- **Packets are for complex implementation only (user ruling, 2026-09-03).**
  A spec packet is ceremony worth paying for when the work is genuinely
  complex; it is dead weight on a key that needs declaring and wiring. So:
  - **Implement directly, in the ticket's own session** — no packet number, no
    `/spec-packet-generator`, no `/spec-review --preflight` — when the whole
    remaining work is declaring config keys in a manifest or `ResolvedConfig`
    and wiring them to a decision point that either already exists or is small
    enough to build in that same session. The ticket resolves with the commit;
    its answer names the keys, the decision points they now drive, and the
    tests that prove it.
  - **Author a packet** when the work needs new geometry, a new IR field, a WIT
    or schema change, a new module, a new claim seam, or is simply too large
    for one session. Roughly: the old Tier B/C work, not Tier A.
  - **The trigger is the code, not the key count.** A three-key ticket whose
    keys have no decision point anywhere in the tree can still need a packet
    (ticket 26 was sized "Tier A plumbing" and turned out to be three
    zero-occurrence keys); a twelve-key ticket that only declares can still go
    direct. Size the work at claim time, from the tree, not from the tier
    table.
  - **Re-derive the *owner* too, not just the size.** Ticket 27 found both P20
    keys assigned to `crates/slicer-gcode` on the strength of a neighbouring
    key's read site; `printer_structure` has no emitter behaviour whatever, and
    its real owner is `machine-gcode-emit`. Ticket 04's owner column was
    reviewed against canonical, not against *this tree's* module seams — check
    which module owns the decision point the key actually drives before
    declaring it anywhere.
  - **Authoring rules 1–6 below still bind direct work.** They govern what
    counts as *covering* a key, not what counts as a packet: no
    declaration-only keys, no `ORCA_CONFIG_PADDING` as evidence, the
    dead-in-canonical check per key, the PnP-way rule, and — standing in for
    the preflight gates — every key must end the session driving a
    behaviour-changing decision point with a test asserting that change at a
    non-default value.
  - **Retroactive on the open queue.** Tickets 26–98 are still titled "Author
    packet P<NN>"; read every one of them under this rule and re-size it at
    claim time. The title is a ledger fact that has rotted, not an
    instruction. Packets 253–274 already authored stay as they are.
- **Authoring rules — binding on every packet ticket (08–98), supersede
  anything earlier in this map or in ticket 02/04/05 that reads otherwise.**
  Adopted after review of packets 253–265 found most of them declaring keys
  as manifest stubs ("declared-with-gap") to satisfy a parity count: 263 has
  zero module reads for 10 keys, 261 zero for 2, 254 one live key of 13, 255
  one of 12, 257 one of 5. That is not what this map is for.
  1. **No declaration-only keys.** Every key in a packet must, by the end of
     the packet, drive a behaviour-changing decision point that the packet
     either builds or proves already live. The dispositions
     "declared-with-gap", "decision-point gap recorded", "declare + record
     the consumer", and any AC whose only evidence is default-path identity
     are **prohibited**. If the decision point does not exist, the packet
     builds it (and is re-tiered B/C in its ticket) — or the key is **left out
     of the packet** and returned to the queue as *unimplemented*, with the
     missing feature named in the tier table. A packet never counts a key it
     did not make work.
  2. **CONFIG_BLOCK padding is not parity.** `ORCA_CONFIG_PADDING`
     (`crates/slicer-gcode/src/serialize.rs`) is **not evidence**; adding or
     "correcting" a padding twin is never a packet deliverable, an AC, or
     evidence that a key is covered. Packets emit a key into the CONFIG_BLOCK
     only as a side effect of the key being live.
     **The table is load-bearing, not cosmetic — do not delete it.**
     Canonical `ConfigBase::load_from_gcode_file` (`Config.cpp`) *throws*
     `Slic3r::RuntimeError` when a CONFIG_BLOCK yields fewer than 80 key-value
     pairs, on the same delimited path this port emits. The counter increments
     only after `set_deserialize` returns, so a key canonical does not declare
     contributes nothing; the gate is therefore counted in **accepted pairs**,
     and `CONFIG_BLOCK_ACCEPTED_TARGET` (96) is the margin
     (`serialize.rs`, ticket 132). Padding must never name a key the assembled
     `ConfigSchemaRegistry` declares — those keys are emitted from the real
     effective value, so a hardcoded twin could only shadow it with a
     fabrication; the e2e canary enforces the disjointness. What padding still
     covers is the residual: keys nothing in-tree owns, at their canonical
     upstream defaults, each loadable by the loader.
     An earlier wording here called the table "cosmetic", which is false: for
     a residual key the hardcoded value is the only value a viewer or
     re-slicer sees.
     Ruling (2026-09-01 grilling, Q5): the table is **derived mechanically
     from the resolved config** rather than hardcoded, so a twin cannot drift
     from what the slicer did, while still clearing the 80-pair floor. Ticket
     132 applied that ruling: registry-declared twins were deleted and the
     residual list re-grounded.
  3. **Dead-in-canonical keys are out of scope, checked per key at
     authoring.** A key must have a read site inside OrcaSlicer's *slicing
     pipeline* (`libslic3r/`, not `ConfigManipulation.cpp`, GUI tooltips,
     preset plumbing, or an `IGNORE`/legacy-alias set). Keys that fail this
     go to **Out of scope** with the ticket-04/12 `brim_ears` precedent and
     shrink the queue count; they are never declared "for parity".
     **The precedent is narrower than it reads.** Ticket 12 ruled the
     `brim_ears` *bool* dead, and it still is. The ears *feature* is live —
     `Brim.cpp::make_brim_ears_auto`, reached through `brim_type ==
     btBrimEars` rather than the retired bool — and `brim_ears_max_angle` /
     `brim_ears_detection_length` are live with it. Rule out the **key** you
     verified dead, never the feature it used to reach: check what else
     reaches the behaviour before shrinking the count (2026-09-01 grilling,
     Q14(c)).
  4. **Implement the PnP way, not the Orca way.** The packet's design must
     satisfy the project goals in `docs/00_project_overview.md` (modular
     pipeline, community extensibility, config robustness) and use the
     mechanics this tree already has — in particular:
     - **Alternative behaviours become modules holding claims**, selected by
       the existing claim-holder keys and region overrides
       (`docs/03_wit_and_manifest.md` § Known claim IDs;
       `docs/01_system_architecture.md` § Claim System). An Orca enum whose
       values are different algorithms (`sparse_infill_pattern`,
       `top_surface_pattern`, `support_interface_pattern`,
       `fuzzy_skin_noise_type`, …) is *not* an enum to declare on one module
       and mark with-gap — it is a set of `claim:*` holders, one per shipped
       value, resolved through `*_fill_holder` / `module_overrides`. A packet
       may ship a subset of values; the unshipped values are unimplemented
       (rule 1), not declared.
       **Trigger test (2026-09-01 grilling, Q8):** this rule fires on
       *cross-module* algorithm selection — where the alternatives are
       separate implementations that must live in separate modules and be
       resolved through the claim seam. It does **not** fire on a module
       branching internally over a mode it implements itself. `seam_position`,
       `support_style`, `wall_sequence`, `retract_mode` and
       `wave_overhang_pattern` are the latter and stay as they are; they are
       not refactor targets, and rules 1–6 bind packet tickets, not
       already-merged tree code.
       **Holder-only, always (Q3):** the Orca enum is *never* declared as an
       input key — not even as a host-side alias mapping its string onto a
       holder name. Selection is by `*_fill_holder` / `module_overrides`
       alone. Consequences accepted with the ruling: an Orca 3MF setting
       `sparse_infill_pattern = gyroid` is silently dropped (the port has no
       opinion on keys it does not implement, and a "recognised but
       unimplemented" reject list is itself a form of declaration that
       drifts); and a holder naming no loaded module must **fail validation**
       rather than yield a silently hollow part.
       `validate_startup_dag_with_configured_holders`
       (`crates/slicer-scheduler/src/validation.rs`) now checks the configured
       holder against the full loaded module set and emits a fatal structured
       error; a matching module that does not declare the selected claim has
       its own error variant.
       **Extended 2026-12-02 by [ADR-0076](../../adr/0076-pattern-selection-is-holder-only-via-extension-keys.md)
       (160 ruling X3):** holder-only applies to *every* pattern axis,
       `support_base_pattern` and `fuzzy_skin_noise_type` included. New
       holder keys are `HOST_RUNTIME_KEYS` extensions, not typed
       `ResolvedConfig` fields. 153's "`support_base_pattern` stays declared"
       clause is superseded.
     - New decision points go where the architecture puts them (prepass IR,
       `SliceRegionView` metadata, `PostPass` claims, manifests + SDK) — not
       as host-side special cases or hardcoded module constants.
     - Where the port's architecture allows a *better* answer than canonical
       (a cleaner seam, a per-region override Orca lacks, a bug Orca carries),
       the packet takes it and records it as a **recorded divergence with
       rationale**, not as a gap. Improving on OrcaSlicer is in scope;
       reproducing its coupling is not.
  5. **Ticket 02's plumbing-key exemption is narrowed.** "Default matches +
     value reaches the consumer" is sufficient evidence *only* when the
     consumer is a live, behaviour-changing decision point. It is never a
     licence to add a consumer that does nothing.
  6. **Mandatory authoring & quality gates (updated 2026-11-23):** every
     packet's disposition table must list zero declaration-only keys, every key
     must have at least one AC asserting a behaviour change at a non-default
     value (plus a conservation/coverage assertion for geometric passes) verified
     by test, and every test AC must comply with `docs/22_test_quality.md`.
     `/spec-review --preflight` is **optional** (matching `docs/spec_packets/README.md`),
     but if run, a PASS on a packet violating these gates is not a PASS for
     this map.
  7. **Retroactive.** Pre-2026-11 draft packets (`253`–`307`) are queued for
     Phase 2 SOTA re-alignment into two-file `orca-feature-gaps_<NN>_<slug>/`
     packets under rules 1–6 and `docs/22_test_quality.md` (via
     [157](issues/157-rename-draft-packets-to-orca-feature-gaps-prefix.md),
     [158](issues/158-triage-draft-packets-for-drift-and-phase2-batching.md),
     [159](issues/159-gate-merge-closed-perf-and-proptest-into-branch.md), and
     [160](issues/160-graduate-phase2-sota-packet-reauthoring-batches.md))
     before `/swarm` activates any of them. Open packet tickets keep their key
     lists under rules 1–6.
  8. **Canonical-equivalence bar (added 2026-11-28 after the review of ticket
     161; binds every ticket claimed from now on and every Phase 2 packet —
     ticket 160 graduates none that lacks a Rule 8 plan).**
     - **Before coding:** read the named canonical function in the designated
       oracle (`D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`;
       re-derive the path and confirm the file exists — never the GUI-only
       `Orca(pnp_gui)` fork) and cite it by file + function. Never port from a
       ticket's prose, from memory, or from a neighbouring in-tree module's
       reading. If the source is opaque (a cast, an integer/float rule, a unit),
       write the arithmetic out in the ticket; 161 shipped a comment that
       misread `int(floor(x) + 0.5)` as rounding.
     - **To resolve:** a **live differential** against the installed
       `orca-slicer.exe` (`C:\Program Files\OrcaSlicer`) on synthetic models, run
       by the implementer, with the command, models, version, and a per-case
       port-vs-Orca table pasted into the ticket's Answer (packets: into the
       closure record at `/swarm` time — authoring a packet does not satisfy
       it). Presets come from the perf-vs-orca vendor tree
       (`target/orca-vendor`, `prepare_orca_vendor.ps1 -RepoRoot <abs path>`,
       version-gated against the installed cache); override the keys under test
       on the CLI (`--key value`, booleans as `--key=0`). Every behaviour-
       changing decision point needs a case at a non-default value, including
       each band boundary and unit conversion. Where the installed binary and
       the oracle source disagree, record both versions and file a ticket; do
       not pick silently.
     - **Permanent tests** follow `docs/22_test_quality.md` (non-self-referential
       oracle, boundary inputs, negative controls) with expected values
       hand-derived from the cited canonical formula, each test comment citing
       the oracle function. **No recorded Orca output / goldens** are committed;
       the differential is closure evidence, not a CI test.
  9. **Deferrals are tickets, not prose (added 2026-11-28).** Any "non-borrow",
     "out of scope", "post-snapshot", "separate packet", or "known divergence"
     statement in a ticket Answer or packet must name a **filed ticket** and
     carry a **fact re-derived at that moment** (a grep of the oracle and of the
     installed binary's CONFIG_BLOCK), never an assertion. A key that is in the
     oracle and the installed binary is not deferrable on "added after the
     snapshot" grounds. Declaration-only keys (rule 1) block `resolved`; an
     interim exception needs a ticket that names the key, the owner, and the
     condition that removes it (current: `slow_down_for_layer_cooling`,
     `slow_down_min_speed` in `part-cooling.toml` →
     [180](issues/180-author-packet-cooling-layer-slowdown-and-layer-time-model.md)).
     Work that needs a new module/seam or more than one session is a packet
     (Destination), whatever the ticket's title says.
- **The prime tower is a stub, and closing it is in scope at full canonical
  parity (user ruling, 2026-09-03, ticket 29).** This port's tower emits purge
  scan-lines only — no shell, brim, sparse infill, or idle-layer body — so every
  key that *selects* over that geometry (packet 255's ten with-gap keys, P02's
  framework / brim-width / infill-gap / flat-ironing keys, `wipe_tower_filament`)
  is blocked on building the body, not on config plumbing. Ticket 122 carries it.
  **Do not declare any of those keys anywhere in the meantime**, and do not
  re-derive the census — ticket 29 holds it, classified per body class.
  **Ticket 31 added `timelapse_type` to that set** (P24 dissolved): smooth mode
  is a tower-body selector — single-filament tower, a layer on every object
  layer, equalised depth, and an outer wall as the wipe target — so it lands
  with the body, not with config plumbing. Its one cross-module clause (the
  traditional-injection suppression in `DEV-168` (d)) lands there too.
- **Two-tier Extruder and Tool config model ruled (ADR-0075, ticket 125,
  2026-11-27) — do not build a separate ad-hoc per-tool axis.**
  Re-grounded by [154](issues/154-asset-config-scope-regrounding.md) § 3 and
  settled by [125](issues/125-rule-per-tool-config-model.md): the shipped
  `ConfigScope::Tool(u32)` sparse `ScopeDelta` / `resolve_scope_stack` /
  two-pass `ExpansionContext::tool_bases` mechanism (ADR-0068) is extended into
  a **two-tier hybrid model** (`ConfigScope::Extruder(u32)` + `ConfigScope::Tool(u32)`,
  precedence `Global < Object < LayerRange < Modifier < PaintSemantic < Extruder(e) < Tool(f)`,
  wire prefixes `extruder_config:<u32>:<key>` + `tool_config:<u32>:<key>`,
  `filament_map` linking tools to extruders with canonical unauthored fallback).
  Per-extruder and per-tool keys stay **scalar-typed** and opt into Orca array
  explosion via a reconciled `vector_scope = "tool" | "extruder" | "none"`
  schema attribute (`arr[0] → Global` only so tool-0 object/modifier overrides
  are never clobbered; `arr[1..] → scope(i)`; explicit prefix wins; empty `[]`
  warns and is unset). `filament_density` migrates immediately to scalar +
  `ConfigScope::Tool(u32)` with a `RegionMapIR` wire bump; `nozzle_diameter`
  promotes to `HOST_RUNTIME_KEYS`; `execute_region_mapping_inner` unifies
  unpainted tool identity (`paint chain → extensions["extruder"] → 0`);
  `tool_count` and `extruder_count` are computed host-side; and WIT gains
  `config-view.{for-tool,for-extruder,get-float-list,get-string-list}` +
  `host-services.{extruder-count,extruder-for-tool}`. Implementation is queued
  in [171](issues/171-author-packet-two-tier-extruder-and-tool-config-model.md)
  (gating `119`, `136`–`139`, `141`–`147`, and the Tier D follow-ons). Tier D
  triage [172](issues/172-triage-tier-d-per-filament-keys-into-packets.md) is
  **resolved 2026-11-27**: the 47 keys are dispositioned (see Decisions so
  far) and no key remains deferred. Until 171 lands, `coerce_scalar_list` still
  collapses Orca arrays to element 0,
  `execute_region_mapping_inner` ignores `extensions["extruder"]`, and
  `tool-count()` still returns 1 for core modules (`@filament`/`@printer` remain
  GUI preset-routing labels only).
- **Sequential printing (`print_sequence == ByObject`) is a missing *feature*,
  and its keys are scattered across three packets that cannot close alone.**
  Ticket 32 found `nozzle_height`'s only slicing-pipeline decision points inside
  canonical's `Print::sequential_print_clearance_valid` — which also reads all
  three `extruder_clearance_*` keys (P79 / ticket 86) and guards the mode
  `print_sequence` selects (P69 / ticket 76). This port has no sequential mode,
  no clearance model, and no per-object skirt grouping.
  [124 — Author packet — sequential printing (print-by-object) and toolhead
  clearance validation](issues/124-author-packet-sequential-printing-and-toolhead-clearance.md)
  owns the feature; tickets 76 and 86 carry a note to fold their keys in when
  claimed. **Ruled 2026-12-01: by-object emission is required — "validation only"
  is not an accepted scope.** The feature has two halves: packet
  `orca-feature-gaps_57_sequential-print-clearance-validation` (the pre-slice
  clearance gate) and [196](issues/196-implement-by-object-emission.md) (object-major
  emission, the loop inversion). **Both halves are implemented 2026-12-01** (packets
  57 and 58; the fail-closed interim is removed), and packet
  `orca-feature-gaps_59_inter-object-block-completeness` completed the
  inter-object block on 2026-12-01 (temperatures, `printing_by_object_gcode` with
  `current_object_idx`, per-tool `z_hop`, `retraction_length`/`retraction_speed`;
  ticket 199). Packet 05's exclusion test stays separate; residual carriers are
  [197](issues/197-compute-object-skirt-offset-in-sequential-validator.md),
  [198](issues/198-implement-per-object-extruder-assignment.md),
  [200](issues/200-per-instance-cooling-layer-time.md) (its text now also carries
  packet 58's cross-boundary fan-bump and per-instance fan-off outcomes) and, from
  packet 58's reviews, [201](issues/201-by-object-template-conditionals.md) and
  [202](issues/202-pathopt-end-of-layer-anchor-goes-stale.md); packet 59 added
  [203](issues/203-by-object-m624-skip-flush-mask.md) (M624 mask),
  [204](issues/204-by-object-multi-extruder-temperature-fan-out.md) (fan-out),
  [205](issues/205-by-object-boundary-second-lift.md) (second lift),
  [206](issues/206-by-object-boundary-toolchange-retract-pair.md) (toolchange
  retract pair) and
  [207](issues/207-machine-gcode-emit-layer-marker-by-object.md) (layer-marker
  warning).
- **The queue is only as complete as its source — ticket 123 measured it
  (2026-11-27).** Ticket 30 found two keys canonical's flush path reads
  (`flush_multiplier_fast`, `prime_volume_mode`) and ticket 33 four more, all
  absent from `docs/ORCA_CONFIG_REFERENCE.md`; all six are **post-snapshot
  additions** (2026-07), not snapshot-time omissions. The mechanical diff found
  **134** canonical FFF keys absent from both the reference's tables and its
  index: **39 pre-snapshot** (16 clear gaps, 5 carried, 6 input-shaping pending,
  5 live, 3 recorded divergences, 4 dead) and **95 post-snapshot**.
  [166](issues/166-queue-pre-snapshot-source-omissions.md) queues the
  pre-snapshot survivors and
  [165](issues/165-audit-post-snapshot-upstream-additions.md) audits the
  post-snapshot set. Until both land, "the queue is closed" is weaker than "the
  destination is reached".
- **The canonical oracle is `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`
  — and only that checkout (user ruling, 2026-09-03, ticket 33).** Two other
  OrcaSlicer trees sit beside this repo and neither is usable for a
  dead-in-canonical check under Authoring rule 3:
  - `D:\slicerProject\Orca(pnp_gui)` is the **GUI-only PnP fork**. Its HEAD is
    `pnp B7/F13: FFF pipeline removal — M2 CLOSE (native-slicing rip-out
    complete)`, and **73 of its 215 `libslic3r` `.cpp` files are gone** — all of
    `Fill/`, all of `Arachne/`, `GCode.cpp` and `GCode/`, `Brim.cpp`,
    `Feature/Interlocking/`, `FuzzySkin.cpp`. Grepping it for a slicing key
    returns the *declaration only*, which reads exactly like a dead key. Ticket
    33 hit this: `calib_flowrate_topinfill_special_order` shows zero read sites
    there and two live ones in `Fill/FillBase.cpp` and `Fill/FillPlanePath.cpp`
    in the real oracle. It is also older (`02.06.00.51` vs `02.08.01.55`).
  - `pinch_n_print_cli_2/OrcaSlicerDocumented` is content-identical to the
    canonical one at the time of writing, but is not the designated copy.
  **Never rule a key dead against a checkout you have not confirmed still has
  the pipeline file the key would be read in.** Re-derive the path at point of
  use; do not trust this note's spelling of it if the tree has moved.
- **`order_lock` is a geometry contract, not just an ordering flag — and its shipped
  implementation is narrower than its own ADR.** Surfaced by ticket 33. ADR-0062 says the
  host remaps local tags to global tags **"at every output boundary"** and enforces the
  invariant "at every mutation point"; the shipped
  `remap_infill_order_locks_from` / `next_global_infill_tag` / `validate_infill_order_locks`
  (`crates/slicer-runtime/src/layer_executor.rs`) walk `InfillRegion::sparse_infill` **only**,
  so no lock emitted on `solid_infill`, `ironing`, or `internal_bridge_infill` survives.
  Draft packet 275 (`docs/spec_packets/orca-feature-gaps_21_top-fill-order-and-calibration-order/`,
  `status: draft`, extension **unimplemented** as verified 2026-11-26) is scoped
  to close that as ADR conformance, not as an amendment — do not file an
  `ADR-AMENDED` deviation for it. ADR-0063 additionally makes locked paths **self-clipping**:
  the producer guarantees the whole swept footprint is in its legal domain, the linker
  neither clips nor links them, and it differences that footprint out of untagged fill of
  the same region. Any packet that emits a lock takes on both obligations; asserting them is
  not optional.
- **A passing module test does not prove a percent key reaches the guest in the
  right unit.** Ticket 34 measured it on `bridge_density`: manifest bounds checked
  a bare number as a **percent** while `ConfigView::get_abs_value`
  (`crates/slicer-ir/src/slice_ir.rs`) read a bare `Float` as a **fraction**, so
  canonical's `100.0` reached the guest as density 100 and only the percent
  string was correct (and strings skipped bounds). Module tests spell fractions,
  so they never see it. **Re-grounded by [154](issues/154-asset-config-scope-regrounding.md)
  § 4: half of this class is now fixed** — `type = "percent"` keys coerce bare
  `Int`/`Float` to `Percent` at ingest (`ConfigIngestor::coerce_value`,
  `crates/slicer-config/src/ingestion.rs`). **[128](issues/128-percent-key-numeric-spelling-units-mismatch.md)
  resolved 2026-11-30:** (a) `bridge_density` / `internal_bridge_density`
  re-typed `float_or_percent` → `percent` in `rectilinear-infill.toml` /
  `wave-overhangs.toml` (canonical `coPercent`) — `100` / `100.0` now coerce
  to `Percent` at ingest instead of reaching the guest 100× over-dense;
  (b) `check_extension_percent` now enforces `max` as well as `min`
  (`crates/slicer-config/src/resolution.rs`); (c) host `[speeds]`
  `initial_layer_travel_speed` and `wipe_speed` accept `%` spellings over
  `travel_speed` (`FeedrateConfig::from_raw_config`).
- **A module cannot read a key its own manifest does not declare.**
  `project_declared_config_view` → `ConfigView::from_declared`
  (`crates/slicer-scheduler/src/execution_plan.rs`, `crates/slicer-ir/src/slice_ir.rs`)
  whitelists by the module's `[config.schema]` keys (now always projected from a
  resolved `&ResolvedConfig`), so an undeclared key is filtered out. Found in
  `wave-overhangs` for `thick_bridges` (ticket 34) — silently, and a comment
  saying "profiles supply it" reads exactly like a working key. When checking
  whether a key is live, check the owner's manifest declares it, not just that
  the code reads it. **Re-grounded by [154](issues/154-asset-config-scope-regrounding.md)
  § 2: the silent-fallback half of this hazard is retired across core modules** —
  `seed_registry_defaults` materialises every declared default, fail-closed
  `ConfigView::require_*` (`ConfigReadError`) replaces `.unwrap_or(<literal>)`,
  and `guest_config_reads_are_declared` /
  `guest_config_literal_fallback_census_is_zero`
  (`crates/slicer-runtime/tests/contract/resolved_config_view_tdd.rs`) enforce
  both. Residual hazard: an external/community module that reads a key its
  manifest omits still falls back silently. Every new core-module read must
  declare the key in the owning manifest and use `require_*`.
- **A queue ticket's keys may not belong in one packet — or in a new packet at
  all.** Ticket 35 re-derived P28's three owners and got three different seams, none
  of them ticket 04's `infill modules`. Two of the keys were *operators on decisions
  another already-authored packet was building*, so they were **folded into those
  packets** (262a, 262b) rather than carried as a fourth; the third was implemented
  directly. Before authoring, check whether an existing draft packet already owns the
  decision the key modifies — `ls docs/spec_packets/` and read the neighbouring
  packet's Goal. A fold is cheaper than a packet and keeps the decision in one place;
  packets 253–266 are being re-authored anyway, so amending one costs little.
- **Internal-solid fill became a real fill domain in `71a4c832` (it was not
  before), and the object's rotation still does not survive loading.** Ticket 35
  measured both as structural absences; the first has since been fixed (ticket
  35's 2026-09-04 follow-up recorded it first; this Note was the stale artifact —
  re-verified 2026-11-26):
  - `SlicedRegion::internal_solid_fill` (`crates/slicer-ir/src/slice_ir.rs`) is a
    genuine fill bucket under the **five-way fill partition** `bridge > bottom >
    top > internal > sparse` (`sync_perimeter_infill_areas_into_slice`,
    `crates/slicer-runtime/src/region_partition.rs`): the old `top_solid_fill −
    top_solid_seed` marker is carved to empty by the partition and converted
    sparse islands (`minimum_sparse_infill_area`) survive in the bucket, which
    the `claim:top-fill` holders emit as `ExtrusionRole::InternalSolidInfill`
    (`rectilinear-infill`, `gyroid-infill`). What still stands from the old
    warning: the claim seam is **per region**, so canonical's per-polygon pattern
    overrides cannot be expressed as a second claim holder.
  - `ObjectMesh.transform` is `identity_transform()` for **every** loaded object
    (unchanged): `resolve_object` / `assemble_object`
    (`crates/slicer-model-io/src/loader.rs`) compose the 3MF build-item
    transform, bake it into mesh and paint vertices, and discard it. Canonical's
    `object->trafo()` has no counterpart to read, so any key deriving from object
    orientation needs a model-io change first, not a config declaration.
- **The CONFIG_BLOCK is parsed by OrcaSlicer, and it silently corrects what it
  cannot parse — so a wrong *spelling* is invisible, not loud.** Measured by
  ticket 112. The G-code viewer calls canonical `ConfigBase::load_from_gcode_file`
  (`Config.cpp`) with `ForwardCompatibilitySubstitutionRule::EnableSilent`, and
  under that rule `ConfigBase::set_deserialize_raw`'s fallback rescues any value
  a `coBool` or `coEnum` rejects: bools go through
  `ConfigHelpers::enum_looks_like_true_value` (which matches only `"enabled"` /
  `"on"`), enums are reset to `optdef->default_value`. Nothing is thrown, nothing
  is logged, and the pair still counts toward the ≥80 floor. Consequences this
  port is living with today: `ConfigOptionBool::deserialize` accepts only `"1"` /
  `"0"`, so **every word-form `true` emitted by `emit_config_kv`
  (`crates/slicer-gcode/src/serialize.rs`) reads back in OrcaSlicer as `false`**;
  and `wall_generator`, emitted as `format!("{:?}")`, resets to canonical's
  default because the keywords are lowercase. `SupportType::as_canonical_str`
  (`crates/slicer-ir/src/slice_ir.rs`) is the same bug already fixed for one enum.
  **Any packet that adds a CONFIG_BLOCK key owes a canonical *value* spelling, not
  just a canonical key name** — and note that canonical's `key_value_pairs`
  counter increments only for keys it *accepted*, so an unrecognised key buys no
  margin. Ticket 132 carries the fix; do not spot-fix one key ahead of it.
- **A canonical `min` / `max` is a GUI hint, not a validation rule — never cite
  one as evidence that canonical rejects a value.** Measured by ticket 113:
  `ConfigBase::set_deserialize` / `set_deserialize_raw` (`Config.cpp`) never
  consult `def->min` / `def->max`, the speed check in `Print::validate`
  (`Print.cpp`) is commented out ("Orca: disable the speed check for now as we
  don't cap the speed"), and the only consumer outside `PrintConfig.cpp` is the
  GUI spinner in `Field.cpp`. OrcaSlicer will load a negative speed from a file
  or CLI without complaint. This port **does** enforce bounds, so adopting a
  canonical range is a deliberate divergence to be recorded as one, not parity.
  Corollary from the same measurement: **no canonical speed key declares a
  `max`** — a `max` on a speed in a module manifest is a PnP invention, and
  twelve such rows were retired by ticket 113 ([133](issues/133-retire-invented-speed-maxima-on-module-owned-speeds.md)
  carries three more on module-owned speeds).
  **Check the manifest side too, not only `SPEED_BOUNDS`:** a module manifest's
  `min`/`max` still enters `ConfigBoundsIndex`'s intersection even when the key
  is host-owned (the host default wins, but the bounds do not), so a stale row
  silently narrows the host table. Ticket 169 removed the last three
  (`outer_wall_speed`, `inner_wall_speed`, `gap_infill_speed` in
  `classic-perimeters.toml`), which ticket 113 had retired and the 2026-10-19
  `origin/master` merge (`c70e1c0a`) reintroduced; a live-manifest test had
  pinned the regression as desired. When a host-owned key's bound is in
  question, assert against the live manifest **and** the host table.
- **Phase 2 speed/emitter packets design against ADR-0052 + ADR-0072 + ticket
  113's no-max rule + the per-key `0.0` AUTO floor (`70f00731`) — `perf-vs-orca`
  changed no feedrate contract** (ticket 155 § B5 falsified that premise; the
  only relevant commit is `70f00731`). The contract checklist is
  [155's asset](issues/155-asset-layer-prep-and-feedrate-regrounding.md) § B6;
  the load-bearing items: `role_base_speed_mm_per_s`'s match arms
  (`crates/slicer-gcode/src/emit.rs`) are the exhaustive list of roles that
  resolve a base (`InternalSolidInfill` resolves its own
  `internal_solid_infill_speed` since
  [133](issues/133-retire-invented-speed-maxima-on-module-owned-speeds.md);
  `WipeTower` is `min(wipe_tower_max_purge_speed, sparse_infill_speed)`);
  `SPEED_KEYS` / `SPEED_META` / `SPEED_BOUNDS` move in lockstep
  (`crates/slicer-ir/src/feedrate.rs`); `0.0` is the AUTO sentinel on exactly
  `outer_wall_speed` / `inner_wall_speed` / `gap_infill_speed` and must only be
  granted alongside an automatic-branch consumer; factors stay multipliers
  (clamp `0.05..=5.0`), never absolute mm/s; automatic speeds fail closed.
- **A shipped parity port can be live, tested, and still silently destroying
  geometry — "the key drives a behaviour change" is a weaker claim than it
  looks.** Ticket 98 measured it on Phase 5. `mmu_segmented_region_max_width`
  has three e2e gates and a full unit suite, and all of them assert only that
  the toolpath **differs** from the default slice. It does differ — because the
  pass erodes painted regions and hands the eroded area to nobody, so a
  `cube_4color` slice at `max_width = 2.0` loses 66% of its sparse infill and
  55% of its internal solid infill while walls more than double. Canonical does
  not lose it: its segmented regions are *overrides* on a parent `LayerRegion`
  covering the whole slice, so the interior falls back to the default filament,
  whereas this tree's regions are a **partition** and the equivalent fallback
  has to be written. Two standing consequences:
  1. **`assert_ne!(default, configured)` is a liveness gate, not a parity
     gate.** Preflight gate (b) — "a behaviour change at a non-default value" —
     is satisfied by a pass that corrupts the slice. When a key's decision
     point is geometric, the AC owes a **conservation or coverage** assertion
     (total region area, per-layer coverage) on top of the difference
     assertion.
  2. **When porting an override model onto a partition model, name where the
     unclaimed area goes.** Canonical's "the parent keeps whatever no extruder
     claims" has no counterpart here; it must become an explicit BASE
     re-derivation. Check this for every canonical pass that *subtracts* from a
     region set. [150](issues/150-phase5-width-limit-drops-area-instead-of-returning-it-to-base.md)
     fixed the Phase 5 instance; the standing rule still binds every new
     subtracting pass.
- **Skills every session should consult:** `/grilling` and `/domain-modeling`
  for decision tickets; `/spec-packet-generator` for authoring (two-file
  `orca-feature-gaps_<NN>_<slug>/` format per `docs/spec_packets/README.md` and
  `docs/22_test_quality.md`); `/spec-review <packet> --preflight` optionally
  for a cold re-check.
- **Repo rules that bind this effort** (`AGENTS.md` / `CLAUDE.md`): in-tree
  citations by symbol name + crate-qualified path, never bare line numbers;
  OrcaSlicer citations by file + function, never line numbers; ledger facts
  (next free packet number, next `DEV-###`, line counts) must be **re-derived
  at point of use**, never frozen into a ticket or packet.
- **Live ledger note (updated 2026-11-23):** ticket 06's bare-number packet
  allocation rule is **superseded** by `docs/spec_packets/README.md`'s
  `<prefix>_<NN>_<packet-name>/` convention (`orca-feature-gaps_<NN>_<slug>/`,
  migrated by [157](issues/157-rename-draft-packets-to-orca-feature-gaps-prefix.md)).
  Derive the next free `orca-feature-gaps_<NN>` number from disk at authoring
  time.

## Decisions so far

<!-- one line per resolved ticket: gist + link -->

- [01 — Build a mechanically verified FFF gap inventory](issues/01-verified-gap-inventory.md)
  — the real FFF gap is **419–481 keys, not ~640**; the hand-maintained ✅/❌
  column is wrong on 66 of 574 keys, and Pinch 'n Print uses an undocumented
  renamed key vocabulary (62 declared keys have no Orca counterpart), which is
  what makes the count a band rather than a number.
- [03 — Triage which verified-missing keys are not applicable at all](issues/03-nonapplicable-keys-triage.md)
  — **the queue must cover 414 keys** (405 after ticket 04's 11 additional
  out-of-scope rulings and ticket 07's 2 reclassified ironing keys). 42 ruled out of scope (print-host/preset,
  non-physical filament metadata, Bambu-proprietary, pellet, plater/GUI state);
  25 of the 62-key rename pool are genuine renames whose Orca key was a false
  gap, 34 are Pinch-specific, and 3 are *duplicate spellings of live keys*.
  Auto-set flags stay in scope as pipeline **outputs**; MMU toolchange physics
  stays in with no special sequencing.
- [02 — Set the canonical-parity evidence standard for gap packets](issues/02-parity-evidence-standard.md)
  — packets may assume the in-tree `OrcaSlicerDocumented/` checkout (readable,
  not runnable). Evidence is canonical function-read + described behaviour
  pinned by **invariant tests** — goldens are impossible here; porting
  OrcaSlicer's own `tests/fff_print/` assertions is acceptable with the
  attribution header. Plumbing keys need only default-matches-upstream +
  reaches-the-consumer. Unverifiable behaviour is surfaced to the human first
  and only filed as a `DEVIATION_LOG.md` row with their sign-off; never
  blocks. Boilerplate lives as the `parity-evidence` snippet in the
  spec-packet-generator skill.
- [04 — Define the cost rubric that makes "cheapest-first" decidable](issues/04-cost-tiering-rubric.md)
  — **A=119, B=226, C=15, D=47, X=11 — 407 keys in scope** (403 at 04's
  closure; +2 reclassified by ticket 07, +2 by ticket 99). Tier A = plumbing
  into an existing decision point (owner + decision point exist); B = new
  logic in an existing owner; C = new granular module at a new seam; D =
  deferred (per-filament config model); X = out of scope. Owners were
  **verified in code and adversarially reviewed against canonical OrcaSlicer
  five times until convergence** (~90 corrections): flow ratios, spiral,
  seam clipping and retraction are emission-time (host emitter
  `crates/slicer-gcode`); shell thickness is object-level planning;
  toolchange keys are emission-time not wipe-tower; 11 filament keys are
  global not per-filament; 11 keys ruled out of scope (dead-in-canonical 8,
  preset-management 3). 5 ResolvedConfig-only keys are Tier A
  manifest-declaration work. Tie-breaker: owning module. Full per-key table
  in [`04-asset-tier-assignment.md`](issues/04-asset-tier-assignment.md).
- [05 — Decide packet granularity and grouping](issues/05-packet-granularity.md)
  — **the queue is 91 packets (18 A, 67 B, 6 C; 358 keys)** (354 at 05's
  closure; P14 +`ironing_type` and P01 +`fan_max_speed`/`fan_min_speed` become
  mixed A/B — tickets 07/99 — P15 +`support_ironing` stays A). Grouping: owning
  module, then Orca UI section; tier is a purity check + queue-order key.
  Ceilings by tier: A ≤ 25, B ≤ 12, C ≤ 4 (split by sub-theme: Prime tower
  13+13, Retraction 10+10, Seam 8+8, Walls 9+9, interlocking 3+3). No merging
  of small groups (36 packets are ≤2 keys — packet 212 precedent). ADRs only
  for interlocking + mmu-segmented-region, authored inside the packet ticket.
  Full list in
  [`05-asset-packet-list.md`](issues/05-asset-packet-list.md) — the 91
  authoring tickets are cut from it. 47 D + 2 fog-blocked A keys
  (`filament_density`, `filament_diameter`) not packetized.
- [06 — Settle packet numbering and how this queue interleaves with live work](issues/06-queue-numbering-and-sequencing.md)
  — **one packet number at a time, allocated by directory existence, derived
  from disk at authoring time; no reserved block.** Derivation command:
  `ls -d docs/spec_packets/[0-9]*/ | sed ... | sort -n | tail -1`; next free =
  +1; letter suffixes only for re-splits (210a/b precedent). All packets born
  `status: draft`; activation is a `/swarm`-time act. Authoring proceeds in
  parallel with live packet work — no merge blocking; numbering decouples via
  Rule 1. (The entry's one-time "200–205 committed / in-flight" ledger fragment
  was removed by ticket 156: it was a frozen ledger fact and had rotted.)
  **Directory naming superseded 2026-11-30 by [157 — Rename the 52 draft
  packets](issues/157-rename-draft-packets-to-orca-feature-gaps-prefix.md):**
  every packet directory is `<prefix>_<NN>_<slug>/`; the 52 legacy drafts are
  `docs/spec_packets/orca-feature-gaps_01`–`_52` in queue order, with
  `legacy_id` recording the old directory and `P##` slot. The
  one-number-at-a-time, derive-from-disk allocation rule is unchanged.
- [07 — Document the Orca→Pinch alias map and retire the hand-maintained ❌ column](issues/07-alias-map-and-column-retirement.md)
  — **standardise to Orca's names, don't document; the alias map is
  eliminated, not maintained.** 26 mechanical renames (22 exact rows + 3
  duplicate collapses + `ironing_spacing_mm`) executed as workstream tickets
  **99–107**, gating the queue (08 blocked by all nine). Shape changes stay
  out of the rename: `raft_layers` 1→3 split is a strict superset (recorded
  divergence, no gap); the two narrowed enums are **gaps** — the shared
  `ironing_enabled` bool can't express `ironing_type`'s modes nor toggle the
  two Orca features independently → P14 +`ironing_type` (B), P15
  +`support_ironing` (A). 34 Pinch-specific keys untouched. ❌ column
  retirement ruled **out of scope** (tooling hygiene; queue never reads it).
- [99 — Rename part-cooling keys to Orca names](issues/99-rename-part-cooling-keys.md)
  — four renames merged, tree green on all gates. The rename **exposed a
  scale deviation**: Orca's `fan_max_speed`/`fan_min_speed` are percent
  (0–100) while Pinch's were raw 0–255, and `fan_min_speed` was declared but
  never read → reclassified as gap work, **P01 +`fan_max_speed`/`fan_min_speed`
  (Tier B)** — queue is now 407 keys, 358 in packets (18 A / 67 B / 6 C).
  Known pre-existing condition reported: guests appearing stale on a clean
  tree (unrelated to renames). **Explained by ticket 100:** the parity
  harness calls an artifact stale when the newest source mtime exceeds the
  artifact mtime, so any operation that rewrites sources without changing
  them (`git stash push`/`pop`, a branch switch) trips it while
  `build-guests --check`, which uses a different criterion, still passes.
  Rebuilding the guests clears it.
- [100 — Rename wipe-tower keys to Orca names](issues/100-rename-wipe-tower-keys.md)
  — four renames merged, but **the rename was not mechanical**.
  `bed_shape` → `printable_area` is a *value-format* divergence: Orca
  serialises the bed as point strings (`["0x0","250x0",…]`), this port as an
  interleaved float list, so adopting the name alone broke 3MF ingestion
  (`expected Float value, got String`). Resolved in-ticket with an input
  adapter (`slicer_ir::parse_orca_point_string`), not a representation change.
  Defaults aligned to Orca: `prime_volume` 10.0 → **45.0**,
  `enable_prime_tower` true → **false**. The rename also exposed that
  `gen-config-docs`' deviation gate **never compared any boolean default in the
  tree** (`num_of` returned `None` for bools); fixing it surfaced 8 bool
  deviations — 6 aligned (`enable_support` ×4 owners → false,
  `detect_thin_wall` → false, `slowdown_for_curled_perimeters` → true), and
  `precise_outer_wall` held at `false` as **DEV-204** because default-on
  reorders classic-perimeters' walls (a defect, not a spacing difference).
  Map wiring corrected: the queue gate the Notes claimed did not exist, so 67
  packet tickets were re-wired to gate on the rename tickets touching their
  owner; **P01 (ticket 08) is now the unblocked queue head**.
- [08 — Author packet P01 — Cooling / Notes — part-cooling](issues/08-author-packet-p01-cooling-notes-part-cooling.md)
  — **Badge reconciled by 156 (2026-11-26): discharged by the early-Sept re-authoring** — `cb410a79` (2026-09-02) builds the layer-time slowdown stage that `dont_slow_down_outer_wall` gates (AC-10/AC-11) instead of declaring it inert, and the 4 header/footer co-declarations are carried by AC-8's emission + template-suppression arms. Still `status: draft`; Phase 2 SOTA re-alignment owed (rule 7). Historical authoring record: Packet `docs/spec_packets/orca-feature-gaps_01_part-cooling-fan-scale-and-cooling-keys/`
  authored (`draft`), preflight **PASS**: percent-normalizes the two fan-scale
  keys, ports the canonical fan curve + role-fan/±1/threshold/re-timing
  semantics, co-declares the 4 header/footer keys into `machine-gcode-emit`
  for placeholder reachability, and records honest dispositions —
  `dont_slow_down_outer_wall` has no in-tree slowdown decision point (declared +
  emitted, gap recorded; the stage is future work). Grounding also found the
  snapshot's `overhang_fan_threshold` default (50%) contradicts a fresh
  canonical read (`95%`, `Overhang_threshold_bridge`) — packet follows the fresh
  read. Ledger fact: `OrcaSlicerDocumented/` is the **sibling**
  `..\pinch_n_print_cli\OrcaSlicerDocumented` in this clone, not in-tree; future
  tickets/packets must pin that path.
- [09 — Author packet P02 — Multimaterial / Prime tower (1/2) — wipe-tower](issues/09-author-packet-p02-multimaterial-prime-tower-wipe-tower.md)
  — **Badge reconciled by 156 (2026-11-26): discharged by the early-Sept re-authoring** — `58922e59` (2026-09-02) split the packet into `orca-feature-gaps_02_prime-tower-geometry-keys` (3 geometry keys + per-layer tower depth model) and `orca-feature-gaps_03_prime-tower-interface-and-ramming` (the 9 interface/ramming keys), replacing the declared-with-gap state the badge flagged; both remain `status: draft` and still owe Phase 2 SOTA re-alignment (rule 7). Historical authoring record: Packet `docs/spec_packets/254-prime-tower-keys-wipe-tower/` (pre-split) authored
  (`draft`), preflight **PASS**. Grounding found **only one of the 13 keys has
  a live decision point** (`prime_tower_infill_gap` → the tower's scan-line
  pitch, hardcoded `y += line_width` today); the packet wires that one
  (output-changing at defaults: 0.4 → 0.6 mm pitch) and records
  decision-point gaps for the other 12 (interface cluster, ramming,
  framework, brim/Auto, flat-ironing, skip-points travel-avoid — the last
  canonically a **plain bool**, not a point list). Six canonical coFloats/coInts
  keys declared scalar-global per ticket 04's ruling; per-filament model
  stays with the Tier-D fog. Percent-default threading into the CONFIG_BLOCK
  (packet-185 machinery) verified in code, not assumed. No deviation rows; no
  human sign-off consumed.
- [10 — Author packet P03 — Multimaterial / Prime tower (2/2) — wipe-tower](issues/10-author-packet-p03-multimaterial-prime-tower-wipe-tower.md)
  — **Badge reconciled by 156 (2026-11-26): discharged by the early-Sept re-authoring** — `36ae0757` (2026-09-02) re-authored the packet under rules 1–6 (the prior revision declared 12 keys and wired none readable; 7 kept, with the cone/rib/fillet/rotation/wall-type geometry in scope as behaviour); still `status: draft`, Phase 2 SOTA re-alignment owed (rule 7). Historical authoring record: Packet `docs/spec_packets/orca-feature-gaps_04_wipe-tower-geometry-keys/` authored
  (`draft`), preflight **PASS**. Grounding found one live decision point:
  `wipe_tower_extra_flow` wires to the purge scan-lines' hardcoded
  `flow_factor: 1.0` (identity at defaults); 10 keys declared-with-gaps
  (cone/rib/fillet/bridging/rotation/wall-type/flush/ramming/sparse — all
  canonically scalar, the Tier-D fog is *not* engaged); and one **alias
  finding**: host key `wipe_tower_speed` already implements canonical
  `wipe_tower_max_purge_speed` (defaults both 90) — excluded from the packet
  as a duplicate-spelling and filed as
  [108 — Adjudicate `wipe_tower_speed` → `wipe_tower_max_purge_speed`](issues/108-adjudicate-wipe-tower-speed-alias.md).
  P03 therefore covers 12 keys, not 13. Output change at defaults is exactly
  +2 CONFIG_BLOCK lines (the two percent defaults thread via packet-185);
  geometry byte-identical. No deviation rows; no human sign-off consumed.
- [101 — Rename path-optimization keys to Orca names](issues/101-rename-path-optimization-keys.md)
  — three renames merged (`retract_length` → `retraction_length`,
  `retract_speed` → `retraction_speed`, `travel_z_hop` → `z_hop`), tree green
  on all gates. **User ruling: align both mismatching defaults** —
  `retraction_speed` 25.0 → 30.0, `z_hop` 0.0 → 0.4 with canonical range
  [0, 5] adopted; deviation table stays at 27 rows (no new deviations).
  The wipe-tower-owned `retract_length` (host typed arm, 2.0, consumed by
  `retract_length_for_tool`) is a different key — canonical's toolchange
  retract is `retract_length_toolchange` (Tier B queue) — and stays.
  **Guest-artifact correction to ticket 99's note:** guest WASMs *do* embed
  config key names, so renames must rebuild guests (proven by byte-search).
  Two pre-existing reds repaired in-ticket: the core-module count test
  (22 → 23, packet 246's wave-overhangs) and the wire-version pin
  (1.0.0 → `CONFIG_SCHEMA_WIRE_VERSION` 1.1.0) plus the last
  `check-literals` violation; `slicer-sdk --doc` remains red at HEAD
  (13 doc examples missing `ExtrusionPath3D.order_lock`) — flagged to the map.
- [102 — Rename classic-perimeters and seam keys to Orca names](issues/102-rename-classic-perimeters-seam-keys.md)
  — three renames merged (`wall_count` → `wall_loops` across
  classic/arachne/wave + the host typed field,
  `smaller_perimeter_threshold_mm` → `small_perimeter_threshold`,
  `seam_mode` → `seam_position` on both seam modules), **defaults aligned to
  Orca by user ruling**: `wall_loops` 3 → 2 (host `ResolvedConfig` was
  already 2 — the tree was internally inconsistent at HEAD) and
  `small_perimeter_threshold` 0.8 → 0.0; deviation table stays at 27 rows.
  The rename **surfaced a pre-existing latent defect, fixed in-ticket**: the
  wasm dispatch escalated every module error — including the WIT contract's
  `fatal=false` "logs and continues" — into a layer-fatal, so activating the
  real aligned-seam path (the 3MF's `seam_position` finally reaching the
  placer under its new name) aborted every painted slice on the seam
  placer's designed code-6 degraded fallback. Non-fatal now logs-and-continues;
  the three test-guests' intentional-error witness channel flipped to
  `fatal` to keep the macro round-trip assertions meaningful under the
  corrected contract. Four test baselines updated to the Orca-aliged
  defaults with measured justification. Three follow-ups flagged to the
  fog: the seam plan never covering painted-variant regions (per-layer
  degraded fallbacks on any aligned painted slice — non-fatal today), the
  degraded warn not surfacing in slice degraded stats, and the persistent
  `slicer-sdk --doc` red. Gates green; guests rebuilt fresh.
- [108 — Adjudicate `wipe_tower_speed` → `wipe_tower_max_purge_speed`](issues/108-adjudicate-wipe-tower-speed-alias.md)
  — Q6(a) was implemented: the host key uses the canonical name and
  `DefaultGCodeEmitter::resolve_feedrate` caps wipe-tower paths at the lower of
  the configured maximum and `sparse_infill_speed`; canonical min-10 validation
  is deferred to ticket 113.
- [11 — Author packet P04 — Printer / Machine / Print volume — wipe-tower](issues/11-author-packet-p04-printer-machine-print-volume-wipe-tower.md)
  — **Badge reconciled by 156 (2026-11-26): discharged by the early-Sept re-authoring** — `616ff273` (2026-09-02) re-scoped the packet onto the real feature (object-footprint validation as a new `print-validator` core module at `PrePass::MeshAnalysis`) and `5dabd0ed` (2026-09-05) folded `start_end_points` in as the travel-path decision point; still `status: draft`, Phase 2 SOTA re-alignment owed (rule 7). Historical authoring record: Packet `docs/spec_packets/orca-feature-gaps_05_wipe-tower-bed-exclude-area/` authored
  (`draft`), preflight **PASS**. Grounding found `bed_exclude_area` is a true
  zero-occurrence gap whose canonical consumers **disagree on the value's
  geometry** (one polygon in `get_bed_excluded_area`, 4-point rectangles in
  `Model.cpp`, exactly-4 in `get_path_of_change_filament`) and that the wipe
  tower itself is never validated against it — the packet follows the validation
  consumer (`Print::validate`, fatal collision message) translated to the port's
  only live bed-validation decision point: the wipe-tower `run_finalization`
  4-corner check. Canonical's degenerate single-point default → **no manifest
  default** (no doc-15 deviation row, no CONFIG_BLOCK line at defaults);
  degenerate values decay to no-exclusion. Orca 3MF point-string ingest rides
  the ticket-100 adapter unchanged (`slicer_ir::parse_orca_point_string`) —
  zero host-side changes. The object-hull validation (canonical's fuller
  semantics) is recorded as a Tier-B/C gap, and the tier row's gcode-side half
  is deferred to the `printable_height` P18/P19 family.
- [12 — Author packet P05 — Others / Brim — skirt-brim](issues/12-author-packet-p05-others-brim-skirt-brim.md)
  — **Badge reconciled by 156 (2026-11-26): discharged by the early-Sept re-authoring** — `c6cbab2d` (2026-09-02) split the packet into `orca-feature-gaps_06_brim-type-and-object-gap` (per-object contour brim; `brim_type` outer/inner/both/none + `brim_object_gap`) and `orca-feature-gaps_07_brim-ears` (the ears anchor generator over `brim_ears_detection_length` / `brim_ears_max_angle`), replacing the declared-with-gap state the badge flagged (the efc-outline key rides the `brim_use_efc_outline` fog patch); both remain `status: draft`, Phase 2 SOTA re-alignment owed (rule 7). Historical authoring record: Packet `docs/spec_packets/257-brim-type-and-brim-keys/` (pre-split) authored
  (`draft`), preflight **PASS**. Scope ruling (user-confirmed): P05 covers
  **5 keys, not 6** — canonical's `brim_ears` bool is dead (declared in
  `PrintConfig.cpp`, no reads, no typed-struct member; ear physics live in
  `brim_type` modes `brim_ears`/`painted`) → dead-in-canonical out-of-scope;
  **queue 407 → 406**. Exactly one live decision point exists in-tree (the
  on/off gate in `SkirtBrim`); the packet wires `brim_type = "no_brim"`
  suppression (default-path identity + `brim_width` precedence pinned by
  invariant tests) and declares the other four keys with-gap, each with its
  canonical consumer pinned (`Brim.cpp::outer_inner_brim_area`,
  `make_brim_ears_auto`, `use_brim_efc_outline`). Manifest-declared defaults
  are canonical-identical — no deviation rows. CONFIG_BLOCK padding twins
  stay (module bool/int/float/enum manifest defaults don't thread into raw
  config; packet-254/255 precedent); explicit values reach the block once via
  `emit_config_kv` dedup (AC-5).
- [13 — Author packet P06 — Others / Skirt — skirt-brim](issues/13-author-packet-p06-others-skirt-skirt-brim.md)
  — **Badge reconciled by 156 (2026-11-26): discharged by the early-Sept re-authoring** — `2cff3ced` (2026-09-02) re-authored the packet so all five keys go live (the declared-with-gap pair included: per-object grouping and the `min_skirt_length` e-per-mm input are now behaviour the packet builds, per rule 1); still `status: draft`, Phase 2 SOTA re-alignment owed (rule 7). Historical authoring record: Packet `docs/spec_packets/orca-feature-gaps_08_skirt-type-and-draft-shield-keys/` authored
  (`draft`), preflight **PASS**. All 5 keys verified true zero-occurrence gaps.
  **Three wired** (decision points re-derived in code): `draft_shield` →
  skirt layer span extends to the full layer set (`Print::has_infinite_skirt`
  semantics), `single_loop_draft_shield` → innermost loop only on
  `global_layer_index > 0` (`GCode::generate_skirt`'s `!first_layer`), and
  `skirt_start_angle` → corner-nearest ring rotation of the first-layer
  first-emitted loop, with the start point's reachability to final G-code
  verified at authoring (ticket 100's lesson) — default −135° selects the
  existing corner, so default output is byte-identical. **Two
  declared-with-gap:** `skirt_type` (needs per-object skirt grouping;
  default `combined` matches today) and `min_skirt_length` (needs a
  per-filament e_per_mm model — Tier-D fog; default 0 = disabled). Two
  recorded divergences (packet-257 class): the port emits skirt loops
  innermost-first (canonical exports outermost-first), so canonical's
  rotated-start condition lands on the outermost wall there vs the innermost
  here; corner-nearest selection instead of mid-edge seating. No deviation
  rows; no `ORCA_CONFIG_PADDING` twins (AC-6 pins honest absence). Preflight
  corrected the Doc-Impact grep against a disk probe (the generated doc has
  no per-module headings — key-presence verification, 257's corrected form).
- [103 — Rename fuzzy-skin keys to Orca names](issues/103-rename-fuzzy-skin-keys.md)
  — adopted canonical `fuzzy_skin_thickness` / `fuzzy_skin_point_distance`
  without aliases, aligned defaults to 0.2 / 0.3 by user ruling, regenerated
  config docs with no new deviation rows, and left the next fuzzy-skin packet
  authoring ticket unblocked.
- [104 — Rename support/layer-planner keys to Orca names](issues/104-rename-support-layer-planner-keys.md)
  — `support_top_z_distance_mm` → `support_top_z_distance` (traditional +
  tree manifests, guests, host `SupportGeometryIR` field, prepass) and
  `first_layer_height` → `initial_layer_print_height` (layer-planner-default
  manifest + guest, host `ResolvedConfig` cli field + `to_config_map`,
  `region_mapping` overlay, emitter, stats, 13 fixture JSONs). The support
  rename reconnected two plumbing-disconnected spellings: the Orca name
  already existed host-side, and the module-view filter had kept it from
  reaching the planners — one explicit value now feeds both prepass and
  planner. Deviation triage (user ruling): manifest `first_layer_height`
  default 0.3 → **0.2** (canonical + host + live behaviour were already 0.2;
  doc-only change). Deviation count stays 27. Unblocks the 13 packet tickets
  gated on 104 (P11–P13, P29–P31, P68–P70, P72, P81–P83).
- [14 — Author packet P07 — Others / Fuzzy Skin — fuzzy-skin](issues/14-author-packet-p07-others-fuzzy-skin-fuzzy-skin.md)
  — **Badge reconciled by 156 (2026-11-26): discharged by the early-Sept re-authoring** — `8c6a2f99` (2026-09-01) split the packet into `orca-feature-gaps_09_fuzzy-skin-gate-and-mode-keys` (gate/mode keys) and `orca-feature-gaps_10_fuzzy-skin-noise-modules` (the rule-4 shape the badge demanded: `fuzzy_skin_noise_type` → `claim:fuzzy-skin-generator` held by six modules over a shared `fuzzy-skin-core` crate); both remain `status: draft`, Phase 2 SOTA re-alignment owed (rule 7). Historical authoring record: Packet `docs/spec_packets/259-fuzzy-skin-keys/` (pre-split) authored (`draft`),
  preflight **PASS**. Canonical read corrected the snapshot: `fuzzy_skin` is
  an **enum** (`none/external/hole/all/allwalls/disabled_fuzzy`, default
  `disabled_fuzzy`), not a bool — the master loop-selection switch
  (`should_fuzzify`'s `fuzzify_contours`/`fuzzify_holes`). **Two wired**:
  `fuzzy_skin` → the module's loop-selection gate (`external`/`all` → outer
  contour, `allwalls` → every loop, `none` → the per-vertex flag path,
  `hole` → inert) and `fuzzy_skin_first_layer` → the layer-0 pass-through
  gate. **Five declared-with-gap**: `fuzzy_skin_mode` (Arachne
  extrusion-line-only width semantics — the port is a `fuzzy_polyline`
  Polygon-path port), `fuzzy_skin_noise_type`/`octaves`/`persistence`/`scale`
  (libnoise coherent modules; the port's xorshift RNG is the `UniformNoise`
  (classic) analogue, so defaults are behaviorally faithful). Recorded
  divergence: the IR has no `LoopType::Hole` (hole boundaries are
  `LoopType::Outer` at `perimeter_index 0`), so `hole` is inert and `all`
  degrades to `external`. **Padding correction**: the preflight sweep found
  `fuzzy_skin`/`fuzzy_skin_mode` already in `ORCA_CONFIG_PADDING`
  (`crates/slicer-gcode/src/serialize.rs`); the `fuzzy_skin` value `"none"`
  contradicted the canonical default and is corrected to `"disabled_fuzzy"`
  (no entries gained/lost). Behavior changes (canonical-alignment, test
  fallout pre-baked): default `disabled_fuzzy` is inert (apply_to_all alone
  no longer fuzzes) and layer 0 passes through at default. No deviation rows;
  no human sign-off consumed.
- [105 — Rename host and infill-angle keys to Orca names](issues/105-rename-host-infill-angle-keys.md)
  — **one rename merged, one adjudication corrected** (both on this ticket).
  `infill_angle` → `infill_direction` verified exact against canonical
  (`Fill/Fill.cpp` `calculate_infill_rotation_angle`) and renamed across
  gyroid-infill + rectilinear-infill, host `ResolvedConfig` field/key,
  `region_mapping` overlay + lightning consumers, tests, and the dragon-curve
  community example (mirrors rectilinear's spellings by design) — defaults
  byte-identical 45.0, zero deviation rows, zero sign-off consumed. **The
  `gcode_resolution` → `resolution` row was re-adjudicated (human challenge,
  verified against canonical): a gap, not a rename** — canonical `resolution`
  is a generation-time **global** simplify (`PerimeterGenerator.cpp`
  `ex.simplify_p`, `Brim.cpp`, `Fill.cpp`, `Layer.cpp`, `PrintObjectSlice.cpp`,
  `Print.cpp`, `TreeSupport`) plus emit-side arc density (`GCodeWriter.cpp`);
  the host's `gcode_resolution` is emit-time and per-role
  (`tolerance_for_role`), so "exact" claimed parity the host doesn't implement
  (ironing-class finding). Records: 03 reclassified (rename pool 25 → 24;
  gap set 414 → **415**), tier **B** in 04, packet **P51** gains `resolution`
  in 05 — queue target **406 → 407**; `gcode_resolution` stays PnP-specific,
  unrenamed, deviation table stays 27 rows. Gates: gen-config-docs/check-literals/
  check/clippy clean; slicer-ir 20 binaries, slicer-core host-algos 599 tests,
  modules + slicer-gcode green, runtime e2e 136/136; all 44 guests rebuilt
  (slicer-ir sits in every guest's dependency closure).
- [106 — Rename ironing keys to Orca names](issues/106-rename-ironing-keys.md)
  — three renames merged, order respected so the two `ironing_spacing` spellings
  never crossed wires: `ironing_flow_rate` → `support_ironing_flow` and
  `ironing_spacing` → `support_ironing_spacing` (support-surface-ironing),
  `ironing_spacing_mm` → `ironing_spacing` (top-surface-ironing; manifest, module
  read sites, tests, benchy fixture + e2e embedded copies). **The rename surfaced
  a value-format deviation (user ruling — align):** canonical `support_ironing_flow`
  is coPercent default **10%** (`ConfigDef.cpp`), the port's 100.0 was consumed
  as a raw `flow_factor` multiplier (`emit.rs` — "1.0 normally; e.g. ~0.1 for
  ironing") → 100× nominal flow at defaults; the deviation gate is blind to it
  (`orca_defaults` parses the Default column with `parse::<f64>`, so `"10%"` never
  enters the comparison map). Aligned default → **0.10**, range [0.01, 1.0]
  (mirrors `ironing_flow`); parity-test config value updated to match. Deviation
  table stays 27 rows. All 44 guests rebuilt (the two ironing guests were the only
  stale ones). **Unblocks P14/P15 (tickets 21, 22).**
- [18 — Author packet P11 — Support / Interface — support-planner](issues/18-author-packet-p11-support-interface-support-planner.md)
  — **Badge reconciled by 156 (2026-11-26): discharged by the early-Sept re-authoring** — `f60e2d84` (2026-09-02) split the packet into `orca-feature-gaps_15_support-interface-spacing-and-loops` (the contact-loop pass + spacing corrections) and `orca-feature-gaps_16_support-interface-fill-claim-holders` (the `claim:support-interface-fill` dispatch the badge demanded — carries open `[BLOCK]` entries, do not activate); both remain `status: draft`, Phase 2 SOTA re-alignment owed (rule 7). Historical authoring record: Packet `docs/spec_packets/260-support-interface-keys/` (pre-split) authored (`draft`), preflight
  **PASS**. Grounding re-derived the tier picture: the tier-table owner `support-planner`
  (a claim held by the two planner modules) is a mis-attribution — the four keys'
  decision points live in `tree-support` + `traditional-support`, and the packet declares
  there (owner correction rides the closure). **Two keys wired + verified**: the two
  spacing keys are already declared + consumed in both modules (density formula
  canonically exact vs `SupportParameters`). Canonical read overturned the top default:
  Orca's `support_interface_spacing` is **0.5**, not 0.4 (port comment mis-derived; 238c
  had fixed bottom already) — **user ruling: align 0.4 → 0.5**, removing the two known
  doc-15 deviation rows (27 → 25, re-measured). Canonical has **no -1 sentinel** on
  `support_bottom_interface_spacing` (that sentinel belongs to
  `support_interface_bottom_layers`) — the port's negative-mirrors-top branch is a PnP
  extension; **user ruling: keep as recorded divergence** (AC-3 witness + AC-4
  `-1.0`-legal bounds arm). **Two keys zero-occurrence, re-adjudicated declared-with-gap**:
  `support_interface_pattern` (canonical `contact_fill_pattern` branch order pinned;
  sparse-density default resolves to `ipSupportBase`, a `FillSupportBase : FillRectilinear`
  filler at `spacing/density` — same rectilinear family as the port's scan-line, so
  default behavior is structurally faithful) and `support_interface_loop_pattern`
  (**coBool** default false — canonical type correction; `LoopInterfaceProcessor`
  `n_contact_loops` absent in-tree). No deviation rows; no CONFIG_BLOCK twins (none of the
  four keys in `SUPPORT_CONFIG_DEFAULTS`/`ORCA_CONFIG_PADDING`); both modules need the
  `toml` dev-dep for the guard tests.
- [19 — Author packet P12 — Support / Raft — support-planner](issues/19-author-packet-p12-support-raft-support-planner.md)
  — **Badge reconciled by 156 (2026-11-26): discharged by deletion-and-absorption** — `59f21d36` (2026-09-02) removed `docs/spec_packets/261-raft-keys/` entirely (declaration-with-gap prohibited by rule 1) and absorbed its two keys into packet 240's raft geometry (ACs migrated to the archived `docs/spec_packets/_OLD/240b-support-raft-module.md`); both keys are now **implemented** in `modules/core-modules/raft-default/` (`102719b6`, 2026-09-07). Historical authoring record: Packet `docs/spec_packets/261-raft-keys/` authored (`draft`), preflight **PASS**.
  Both keys (`raft_contact_distance` 0.1, `raft_expansion` 1.5) zero-occurrence,
  re-adjudicated **declared-with-gap**: no raft geometry generator exists in-tree (draft
  packet 240-support-raft's `com.core.raft-default` is unimplemented; `RaftPlan` carries
  only layer counts). Canonical consumers pinned: `SlicingParameters::SlicingParameters`
  (raft Z-gap → `gap_raft_object` → `object_print_z_min`; forced to 0 when
  `raft_z_gap == 0.0 || zero_topZ_contact`), `SupportMaterial::generate_contact_polygons`
  (layer_id==0 XY expansion), `TreeSupport3D::generate_raft_contact` /
  `finalize_raft_contact`, `GCode.cpp` `_print_z` warning; the "ignored for soluble
  interface" tooltip is **GUI-only** (`ConfigManipulation.cpp`), not a slicing branch.
  **Owner confirmed, narrowed**: `support-planner` is right, but only `tree-support-planner`
  has raft surface (raft config cluster + `RaftPlan` emission); `traditional-support-planner`
  has none — the packet declares in `tree-support-planner.toml` (canonical defaults +
  bounds, no deviation rows) and pins the traditional omission (AC-N2). No user rulings
  required. Packet-240 relationship recorded (its AC-5 wire-or-record input), not
  deferred. No CONFIG_BLOCK twins (`("raft_layers", "0")` in the padding list is the
  canonical layer-count key, not these two).
- [107 — Collapse infill duplicate spellings to Orca names](issues/107-collapse-infill-duplicate-spellings.md)
  — **two collapses merged, one pair re-adjudicated (user rulings).**
  `infill_density` → `sparse_infill_density` **canonical-percent everywhere**
  (20.0 [0,100] in all five manifests; modules divide by 100; `ResolvedConfig`
  field/key renamed with a new `extract_percent_float` input adapter so Orca
  3MF percent strings resolve — ticket-100 precedent; `get_abs_value` now
  resolves percent strings; new `resolve_percent_float` SDK helper; loader
  part-metadata preserves percent strings; the M3 fixture's 15%/40% overrides
  finally reach the modules). `infill_speed` → `sparse_infill_speed` with
  manifests aligned to canonical 100 (user ruling; live factor stays 1.0 =
  canonical 100 mm/s); host `FeedrateConfig.sparse_infill_speed` untouched;
  deviation table 27 → **26** (measured). **`infill_overlap` re-adjudicated
  NOT a duplicate** — canonical `infill_wall_overlap` (coPercent 15,
  `PerimeterGenerator.cpp` `inset -= infill_peri_overlap`) is already ported
  in classic-perimeters; the linker's 0.45 fraction-of-spacing post-pass is a
  PnP-invented second mechanism; kept live, 03's row updated, collapse count
  3 → 2, rename pool 25 → 24. Also: the persistent `slicer-sdk --doc` red
  (13 `order_lock` doctests) repaired in-ticket (fog cleared); one latent
  prepass bug fixed (0.999 → 99.9 at the `BridgeDepthLayer` thresholds);
  dragon-curve example renamed + wasm rebuilt; all gates green incl. full e2e
  136/136 and 44 guests rebuilt twice.

- [15 — Author packet P08 — Strength / Infill — infill modules](issues/15-author-packet-p08-strength-infill-infill-modules.md)
  — **Badge reconciled by 156 (2026-11-26): discharged by the early-Sept re-authoring** — `72fedac9` (2026-09-01) split the packet into `orca-feature-gaps_11_infill-angle-and-multiline-keys` (angle/multiline keys) and `orca-feature-gaps_12_infill-pattern-holder-mapping` (the claim-holder mapping + `gap_fill_target` post-pass the badge demanded); both remain `status: draft`, Phase 2 SOTA re-alignment owed (rule 7). Historical authoring record: Packet `docs/spec_packets/262-infill-pattern-keys/` (pre-split) authored (`draft`), preflight
  **PASS**. **Four keys wired (default-path identity), three declared-with-gap.**
  `solid_infill_direction` → the solid-role angle read in rectilinear + gyroid (sparse
  keeps `infill_direction`; 45 = 45); `sparse_infill_rotate_template` /
  `solid_infill_rotate_template` → per-layer angle from a comma-separated list cycled by
  layer index (canonical `calculate_infill_rotation_angle` list form; the metalanguage
  is declared-with-gap — falls back to base angle with a logged warn); `fill_multiline`
  → sparse-only multiline in rectilinear (canonical `multiline_fill` offset lists; base
  spacing × N, N copies at line-width offsets; gyroid/lightning with-gap — curve
  offsetting is Tier B+). **Pattern keys re-adjudicated with-gap**: the port's pattern
  IS module identity (3 of 26 canonical patterns; host selects via `*_fill_holder`) —
  `sparse_infill_pattern` (26 values, default crosshatch) and
  `internal_solid_infill_pattern` (8 top-fill values, default monotonic) declared
  with-gap, with two recorded behavior divergences at defaults (port rectilinear vs
  canonical crosshatch/monotonic). `gap_fill_target` with-gap: gates canonical's
  **fill-side** gap fill (`_create_gap_fill`), which the port lacks — its gap fill is
  the perimeter-side `process_classic` mechanism, which canonical's key does not gate
  either. 17 manifest tables (rectilinear 7, gyroid 7, lightning 3 — solid-key omission
  pinned AC-N2). **Padding correction**: `("sparse_infill_pattern", "grid")` →
  `"crosshatch"` (ticket-14 precedent). No deviation rows (block stays 26); no user
  rulings; ADR-0027 conformance stated. Unblocks P09/P10 (tickets 16/17) — same owner,
  different keys.

- [16 — Author packet P09 — Strength / Infill pattern-specific — infill modules](issues/16-author-packet-p09-strength-infill-pattern-specific-infill-modules.md)
  — **Badge reconciled by 156 (2026-11-26): discharged by the early-Sept re-authoring** — `72fedac9` (2026-09-01) re-authored the packet into exactly the demanded shape: three new `claim:sparse-fill` modules (`locked-zag-infill`, `lateral-lattice-infill`, `lateral-honeycomb-infill`) consuming the 10 keys; still `status: draft`, Phase 2 SOTA re-alignment owed (rule 7). Historical authoring record: Packet `docs/spec_packets/orca-feature-gaps_13_infill-pattern-specific-keys/` authored (`draft`),
  preflight **PASS**. **All 10 keys re-adjudicated declared-with-gap — a pure-declaration
  packet (zero module-source reads, zero behavior change at any value).** Canonical
  grounding pinned every decision point: six keys (`infill_lock_depth`, both densities,
  both widths, `skin_infill_depth`) are consumed only by `FillLockedZag::fill_surface_locked_zag`,
  `lateral_lattice_angle_1`/`2` only by `FillLateralLattice::fill_surface`,
  `infill_overhang_angle` only by `FillLateralHoneycomb::fill_surface` — all unshipped
  patterns — and `symmetric_infill_y_axis`, the one key with a live in-port decision point
  (the rectilinear scan-line generator), is canonical-activated only when the sparse pattern
  is zigzag/crosszag/lockedzag (`Fill.cpp` `Layer::make_fills` gate, verified verbatim;
  never `ipRectilinear`): wiring it would implement behavior canonical never activates for
  the port's patterns; the zigzag-family re-open condition rides the key's disposition. The
  10 tables land in `rectilinear-infill.toml` (canonical defaults/bounds; percent forms per
  107, width forms per the in-tree convention, bool for the symmetric key); guard is the
  net-new `infill_pattern_specific_config_schema_tdd.rs`, distinct from 262's guard (no file
  collision; shared-manifest append churn recorded as queue-order merge churn; `toml`
  dev-dep add-if-absent). Zero deviation rows (5 parseable float defaults match; `25%`/`100%`
  never enter the numeric comparison map; bool matches under the ticket-100 comparison —
  block stays at 26, re-measured); zero CONFIG_BLOCK padding twins (honest absence pinned by
  AC-4). No user rulings. **P10 (ticket 17) is now the unblocked queue head.**

- [17 — Author packet P10 — Strength / Top/bottom shells — infill modules](issues/17-author-packet-p10-strength-top-bottom-shells-infill-modules.md)
  — **Badge reconciled by 156 (2026-11-26): discharged by the early-Sept re-authoring** — `ed074f60` (2026-09-01) re-authored the packet so the pattern keys stop being module identity (claim-holder mapping per rule 4) and the density keys stand as wired; still `status: draft`, Phase 2 SOTA re-alignment owed (rule 7). Historical authoring record: Packet `docs/spec_packets/orca-feature-gaps_14_top-bottom-surface-keys/` authored (`draft`), preflight
  **PASS** (S0–S8 all green). **Two keys wired, two declared-with-gap.** Canonical
  grounding verified all four keys exist on `PrintRegionConfig` and re-derived the
  dispositions: **`top_surface_density` / `bottom_surface_density` (coPercent 100; top min
  0, bottom min 10) wired** into the rectilinear top/bottom solid spacing decision points
  (`solid_spacing = line_width / SOLID_DENSITY`, `SOLID_DENSITY = 1.0` — canonical
  `FillLine.cpp` `FillLine::_fill_surface_single`'s `line_spacing = flow.spacing() /
  density` shape), exposed-surface-only (canonical `group_fills` gives `stInternalSolid` a
  fixed `100.f`), with the canonical `density <= 0` skip wired as a `density > 0` gate on
  the top block (bottom gate provably inert under min 10) — defaults 100 → fraction 1.0 →
  byte-identical (AC-2), non-default values change spacing (AC-3). **`top_surface_pattern`
  / `bottom_surface_pattern` (coEnum, 8 values; defaults `monotonicline` / `monotonic`)
  declared-with-gap** — filler selection is module identity (packet 262's finding, unchanged
  for the surface roles); canonical's other pattern reads (extra-internal-solid-fill branch,
  `GCode.cpp` `_needSAFC`/`retract`) and the density keys' surface-expansion gates
  (`detect_surfaces_type`, `top_fill_replaces_inner_walls`) recorded, not wired. **One
  padding correction**: `("top_surface_pattern", "monotonic")` → `"monotonicline"` in
  `ORCA_CONFIG_PADDING` (ticket-14/262 precedent; the bottom twin already matches). The 4
  tables land in `rectilinear-infill.toml` only; gyroid's ADR-0027 opt-in solid path rides
  the sparse density (recorded divergence, not wired — wiring would change gyroid solid at
  defaults) and lightning is sparse-only; both omissions pinned (AC-N2). Guard is the
  net-new `top_bottom_surface_config_schema_tdd.rs` (distinct from 262/263's guards; `toml`
  dev-dep add-if-absent; shared-manifest append churn with 262/263 recorded as queue-order
  merge churn). Zero deviation rows (enum defaults never enter the numeric comparison map;
  `100%` fails `parse::<f64>` — block stays at 26, re-measured). No user rulings. Unblocks
  nothing downstream; **P13 (ticket 20) is the next unblocked queue head**. Two fog items
  graduated to Not yet specified (gyroid solid-density path; extra-internal-solid-fill
  machinery).

- [20 — Author packet P13 — Support / Support — support-planner](issues/20-author-packet-p13-support-support-support-planner.md)
  — **Badge reconciled by 156 (2026-11-26): discharged by the early-Sept re-authoring** — `7d51b82c` (2026-09-02) re-authored the packet under rules 1–7 so ten of the twelve keys go live (the five declared-with-gap keys included); still `status: draft`, Phase 2 SOTA re-alignment owed (rule 7). Historical authoring record: Packet `docs/spec_packets/orca-feature-gaps_17_support-support-keys/` authored (`draft`), preflight
  **PASS** (S0–S8 + AC + Doc-Impact green). Re-derivation split the 12 Tier-A keys into
  four states: **six already wired + canonical-faithful** (`support_object_xy_distance`
  0.35/[0,10] in both planner manifests + both clearance reads; `support_threshold_angle`
  30.0 host-typed + traditional-side declaration + alias, tree-side asymmetry recorded;
  `support_style` — tree-side 7-value enum with the **traditional-side string → enum type
  correction**; `support_type` — the family selector, functional via raw config but
  manifest-less, **now declared as the canonical 4-value enum in both planners** (global
  path enum-enforced; per-object tolerant fallback recorded); `support_expansion` 0.0
  wired; `support_threshold_overlap` 50% percent wired) — pinned, not changed; **one wired
  by the packet**: `enforce_support_layers` — decision point existed (`force_support =
  layer_id < enforce` branch; slicer-core arms already pinned the geometry) but
  `resolve_contact_params` hardcoded `0`; now reads the typed CLI field (default 0 →
  identity; tree-family `-0.15 × extrusion_width` nuance recorded); **five re-adjudicated
  declared-with-gap**: `raft_first_layer_expansion` (zero-occurrence; canonical default
  **2.0**, not the 3.0 of the older BBS comment — fresh read; tree planner only, AC-N2
  pins the traditional absence) + `support_bottom_z_distance` /
  `support_critical_regions_only` / `support_object_first_layer_gap` /
  `support_remove_small_overhang` (host-declared canonical defaults, zero read sites).
  Declare homes: 9 tables `tree-support-planner.toml`, 8 `traditional-support-planner.toml`
  (raft cluster, P12 precedent); owner correction recorded (decision points span host
  analysis + scheduler + planners); guards net-new ×3 + non-perturbation harness ×1
  (avoiding 253/260/261's planned filenames); integration arms in existing binaries.
  Deviation block stays 26 (all defaults canonical, re-measured); zero CONFIG_BLOCK twins;
  zero user rulings. No new fog graduated (traditional-raft fog's P13 reference now
  resolves to the declaration; the traditional-raft-handling question stays open).
   Unblocks nothing downstream; **P14 was the next unblocked queue head and is resolved below**.

- [21 — Author packet P14 — Quality / Ironing — top-surface-ironing](issues/21-author-packet-p14-quality-ironing-top-surface-ironing.md)
  — **Badge reconciled by 156 (2026-11-26): discharged** — the review's own "or" branch was taken: the exact relative angle is recorded as bounded divergence `DIV-266-B` (the layer-index fallback withdrawn as `DIV-266-A`), and `1361fcda` (2026-09-02) re-authored the packet in place; still `status: draft`, Phase 2 SOTA re-alignment owed (rule 7). Historical authoring record: Packet `docs/spec_packets/orca-feature-gaps_18_top-surface-ironing-keys/` authored as `draft`,
  preflight **PASS** (S0-S8, AC-command, and Doc Impact checks). Canonical
  grounding corrected the ticket's both-manifest premise: all four P14 keys are
  consumed only by top-surface ironing, so the packet replaces the top module's
  gate and leaves support-surface-ironing for P15. Exact canonical relative-angle
  parity is recorded as a bounded divergence (`DIV-266-B`): the base is the
  shared `infill_direction` input, exact for rectilinear-filled regions and off
  by `CORRECTION_ANGLE_DEG` for gyroid-filled ones; the earlier layer-index
  fallback was withdrawn (`DIV-266-A`).
- [22 — Author packet P15 — Support / Support ironing — support-surface-ironing](issues/22-author-packet-p15-support-support-ironing-support-surface-ironing.md)
  — the generated packet was discarded and its single atomic change was
  implemented directly in session. **P15 covers one key, not two.** `support_ironing`
  (canonical `coBool` false, `SupportParameters`' ctor →
  `generate_support_toolpaths`' `support_params.ironing && !top_contact_layer.empty()`
  gate) is **wired** by the support manifest and
  `SupportSurfaceIroning::from_config`: it replaces the PnP `ironing_enabled`
  bool that both ironing modules declare independently, per Q10(b). That bool is a
  two-way reachability bug, not just a name — an Orca config setting
  `support_ironing = 1` cannot enable support ironing at all, and a user
  enabling top-surface ironing silently gets support ironing too. Default
  `false` = current default = absent-key behaviour, so the default path is
  byte-identical; the change is at `true`, and reachability through the real
  host path is pinned by the support integrated-parity contract test.
  `support_ironing_pattern` is **returned to the queue as unimplemented**:
  a `coEnum` over `InfillPattern` feeding
  `Fill::new_from_type(support_params.ironing_pattern)` — holder-only under
  rule 4 / Q3(a), and this port has no support-ironing claim, no holder key,
  and no concentric filler (Tier C, not the Tier A it was tiered at). Records
  updated in 04 and 05; missing feature named. Two pre-existing divergences
  recorded, neither created here: **the port irons a different subject than
  canonical** (canonical irons the support top *contact* layer; this module
  gets only `&[SliceRegionView]` at `Layer::SupportPostProcess` and scan-fills
  every region polygon) and canonical's `top_interfaces` precondition is
  unexpressible — the first is graduated to the fog below. Q11(a)'s
  `ironing_speed` → `support_ironing_speed` rename was flagged, not folded in,
  and is filed as ticket 109. No user rulings, no deviation rows, no
  `ORCA_CONFIG_PADDING` edit.
- [23 — Author packet P16 — Quality / Wall generator — Arachne — arachne-perimeters](issues/23-author-packet-p16-quality-wall-generator-arachne-arachne-perimeters.md)
  — user chose direct closure over packet authoring because the production path
  was already live: `min_feature_size` is a canonical `percent` resolved against
  `nozzle_diameter` and passed to the widening strategy. Added
  `percent_min_feature_size_reaches_widening_threshold`, proving a `0.15 mm`
  strip emits at `25%` and is rejected at `50%` of a `0.4 mm` nozzle.
- [24 — Author packet P17 — Quality / Seam — seam-placer](issues/24-author-packet-p17-quality-seam-seam-placer.md)
  — user chose direct closure over packet authoring for the single
  `staggered_inner_seams` key. The seam-placer manifest and
  `SeamPlacer::from_config` now expose the canonical `false` default, and
  `run_wall_postprocess` shifts associated inner closed loops forward while
  preserving the outer seam, wall metadata, and unrelated contours. Focused
  geometry regressions cover interpolation, width clamping, wraparound,
  closure metadata, winding, and disjoint/nested wall ownership. Canonical
  candidate-local angle metadata is unavailable in the current IR, so the
  implementation records a deterministic outer-geometry approximation.
- [25 — Author packet P18 — Printer / Machine / Power / recovery — emitter](issues/25-author-packet-p18-printer-machine-power-recovery-emitter.md)
  — packet `docs/spec_packets/orca-feature-gaps_19_printer-machine-power-recovery-emitter/`
  authored as `draft`, preflight **PASS**. Re-derivation split the four scoped
  keys three ways: **`disable_m73` is Tier A plumbing** — the decision point is
  already live (`DefaultGCodeEmitter::emit_gcode`'s `if !self.resolved_config.disable_m73`
  gate around `crate::m73::inject_m73`, proven end-to-end by
  `crates/pnp-cli/tests/m73_progress_tdd.rs`); the packet declares it in
  `machine-gcode-emit.toml`, closing ticket 04's ResolvedConfig-only contract
  violation. **`emit_machine_limits_to_gcode` and `enable_power_loss_recovery`
  are Tier B** — both true zero-occurrence gaps; the packet builds the canonical
  machine envelope (`GCode::print_machine_envelope`) as the PnP scalar subset
  (M203 from `machine_max_speed_x/y/z/e` with RRF × 60, M204 P/T from
  `machine_max_acceleration_extruding`/`machine_max_acceleration_travel` with
  Marlin-legacy T = extruding, M205 from `machine_max_jerk_x/y/z/e` with RRF
  M566 × 60; flavor-gated to Marlin/Marlin2/RepRapFirmware; prepended ahead of
  `machine_start_gcode` via a postpass PrintStart rule change) and the recovery
  emission (`GCodeWriter::enable_power_loss_recovery`: `enable` → M413 S1 at the
  second emitted layer + M413 S0 at the end; `disable` → M413 S0 at the second
  emitted layer; `printer_configuration` → nothing; Marlin2 only). Missing
  envelope groups (M201, M204 R, M205 J, M593) and the Bambu M1003 form are
  recorded as divergences — the P47 fields and a Bambu flavor do not exist and
  are not invented. **`silent_mode` is returned to the queue as unimplemented**:
  canonical reads stride-2 normal/stealth `machine_max_*` pairs and PnP's scalar
  `Option<f32>` fields have no variant dimension; the missing per-variant
  machine-limit model is named in the tier table and filed as ticket 117. P18
  is now **mixed A/B, 3 keys**; the 04/05 assets are updated. No user rulings,
  no deviation rows, no `ORCA_CONFIG_PADDING` edit (AC-N3).
- [Key correction inventory — grilling rulings](issues/key-correction-inventory.md)
  — 26 rulings over the 140 in-scope rows of the 212-row key audit, in that
  file's `## Decisions — 2026-09-01` section. Five are map-level and are folded
  into the rules above: **Q3** holder-only (rule 4) removes ten
  algorithm-selecting enums from the declared-key set permanently and reshapes
  packets 262/264; **Q8** supplies rule 4's missing trigger test (cross-module
  selection, not in-module mode branching) and confirms rules 1–6 bind packet
  tickets, not merged tree code; **Q5** corrects rule 2's premise — the padding
  table is load-bearing, not cosmetic, because canonical *throws* below 80
  CONFIG_BLOCK pairs — and rules it derived rather than hardcoded; **Q14(c)**
  narrows the ticket-04/12 `brim_ears` precedent rule 3 cites, returning the
  ears feature to scope via `brim_type`; and the **dead-manifest-defaults**
  hazard (Q11) invalidates every manifest-verified default-alignment claim in
  tickets 99–107 and packets 253–266 for plain-typed keys.
  Key-level rulings of note: part-cooling converts to percent 0–100, fixing a
  live Orca-3MF ingestion bug (**Q4**); `slowdown_for_curled_perimeters` reverts
  to `false` — ticket 100 aligned it backwards (**Q9**); skirt/brim defaults
  align to 1 / 2 / 0 and `skirt_brim_enabled` retires (**Q14**); `apply_to_all`
  and `ironing_enabled` retire into `fuzzy_skin` / `ironing_type` +
  `support_ironing` (**Q10**); `wipe_tower_speed` renames and adopts canonical's
  cap semantic, closing ticket 108 (**Q6**). Eight in-scope key groups were left
  unruled and are listed in that section, as are four factual corrections to the
  audit itself.
  **Its eight "follow-up ticket needed: yes" rulings were never filed** — they
  sat as table rows inside an already-resolved ticket, on nobody's frontier.
  Filed 2026-09-02 (ticket 22's session) as **109–116**: 109 Q11(a)
  `support_ironing_speed` + `SPEED_KEYS` membership; 110 Q3(b) unmatched
  `*_fill_holder` must fail validation; 111 Q4(a)/(b) fan scale → percent and
  `overhang_fan_speed` absolute; 112 Q5 derive the CONFIG_BLOCK padding from the
  resolved config; 113 Q6(b) `FeedrateConfig` range validation; 114 Q11(b)
  `sparse_infill_speed` resolved default + `speed_factor` base; 115 Q13 retire
  `support_sharp_tails`; 116 Q15(a) document the `_mm` marker convention.
  **Verifying them against the tree corrected three of the inventory's own
  rationales**, so read that document's symbol claims as unverified until
  greped: (a) `resolve_held_claims`
  (`crates/slicer-scheduler/src/validation.rs`) does **not** "yield empty for
  every module" — it returns non-empty when the configured holder matches; the
  real gap is that nothing detects a holder naming a module no manifest matches;
  (b) Q11(b)'s "touches 3 infill modules" is not three of a kind —
  `rectilinear-infill` has **no** `BASE_SPEED` (gyroid and lightning do), so a
  two-module re-base would silently miss it; (c) the feedrate table is
  `SPEED_KEYS`, never `FEEDRATE_KEYS`. Ticket 110 is the load-bearing one: Q3(a)
  makes `*_fill_holder` the *only* selection channel for ten enums, and it
  Ticket 110 adds the holder-resolution safety net.

- [109 — Rename `ironing_speed` → `support_ironing_speed` and decide `SPEED_KEYS` membership](issues/109-rename-support-ironing-speed-and-decide-speed-keys-membership.md)
  — renamed the support module's PnP-specific normalization key, aligned its
  absent-key fallback to `30.0`, and kept it out of `SPEED_KEYS`: canonical has
  one global `ironing_speed`, while the support module owns its `speed_factor`.
- [110 — An unmatched `*_fill_holder` must fail validation](issues/110-unmatched-fill-holder-must-fail-validation.md)
  — startup validation now rejects a configured holder that matches no loaded
  module, and separately rejects a matching module that does not declare the
  selected claim; diagnostics include deterministic candidate module IDs.

- [26 — Close P19 — Printer / Machine / Print volume — emitter](issues/26-author-packet-p19-printer-machine-print-volume-emitter.md)
  — **first ticket closed by direct implementation instead of a packet**, under
  the new "Packets are for complex implementation only" rule. The ticket's "3
  keys, Tier A plumbing" sizing was wrong: all three keys had zero read sites,
  and the tree had no build-volume validation at all. `printable_height` is now
  live — `ResolvedConfig::printable_height` → `validate_printable_height`
  (`crates/slicer-model-io/src/loader.rs`) → called per object from `run_slice`,
  rejecting with the stable `EXCEEDS_PRINTABLE_HEIGHT` code, and emitted from the
  resolved config so it shadows the frozen `ORCA_CONFIG_PADDING` literal without
  editing the padding table. Default **250.0 deviates from canonical's 100.0**
  (user ruling, **DEV-167**): canonical's value is a preset fallback, and adopting
  it with a new hard rejection would newly fail every model over 100 mm tall.
  `extruder_printable_area` / `extruder_printable_height` were **returned to the
  queue as unimplemented** — inert single-extruder, their only canonical
  behaviour paths are multi-extruder wipe-tower ones — re-tiered A → B and
  pointed at ticket 28. Required promoting `slicer-model-io` to a real dependency
  of `slicer-runtime`. Verified: 8 validator tests, 2 slice-path wiring tests,
  `slicer-gcode` 16/16 green (CONFIG_BLOCK byte-stable), clippy + check-literals
  clean.

- [27 — Close P20 — Printer / Machine / Printer identity — emitter](issues/27-author-packet-p20-printer-machine-printer-identity-emitter.md)
  — **both keys closed with no packet; the tier table's owner for one of them was
  wrong.** `printer_structure` has no emitter behaviour at all: its only non-GUI,
  non-Bambu canonical footprint is
  `need_insert_timelapse_gcode_for_traditional` in `GCode::process_layer`, so it
  is declared as an enum on **`machine-gcode-emit`** (which owns this port's
  `time_lapse_gcode` injection site) and now suppresses time-lapse injection on
  non-i3 single-tool prints, verified end-to-end through the real guest. Three
  divergences filed as **DEV-168**: the `undefine` default does not suppress
  (canonical would — same "don't silently drop existing users' output" ruling as
  ticket 26), the `!spiral_vase` clause is unwirable (no spiral mode in this
  port), and `is_multi_extruder` is approximated by "the print performs a
  toolchange" because no extruder-count key reaches a `PostPass` module.
  `printer_model` needed **no code change** — a user value already beats the
  `Generic PNP Printer` synthesis in `serialize_config_block`, with both arms
  already pinned by tests; canonical's other reads are Bambu/Elegoo vendor
  branches in ticket 03's out-of-scope class. Also fixed a harness defect that
  would have blocked any future enum key on this module: the schema sweep in
  `machine_start_end_gcode_emission_tdd.rs` seeded enums with an empty-string
  sentinel, which is not a legal enum value.

- [28 — Author packet P21 — Extruder / Nozzle / MMU Hardware — wipe-tower](issues/28-author-packet-p21-extruder-nozzle-mmu-hardware-wipe-tower.md)
  — **not authored: P21 is Tier B+ feature work blocked on the per-tool config
  model.** All five MMU keys pass rule 3 (live in canonical) but only on the
  Type2 path: in the BBS `WipeTower` the constructor's assignment block and both
  `toolchange_Unload` / `toolchange_Load` bodies are `#if 0`, delegated to
  `change_filament_gcode` — a hook this port already has on `machine-gcode-emit`,
  so the port is at **Type1-equivalent parity today**. The live reads are
  `WipeTower2::toolchange_Unload` / `toolchange_Load`, selected by
  `Print::wipe_tower_type` (non-BBL default `type2`), gated on
  `single_extruder_multi_material` and `enable_filament_ramming` — **neither key
  exists in this tree** (`single_extruder_multi_material` is an
  `ORCA_CONFIG_PADDING` row only, which rule 2 rejects as evidence). Every use
  site multiplies a P21 key by a **Tier D** per-filament ramming value
  (`filament_cooling_moves` = 0 alone disables the only use of
  `cooling_tube_length`), so a packet today would be 100% declaration-only —
  prohibited by rule 1. Re-filed as
  [119 — Author packet P21 (re-filed)](issues/119-author-packet-p21-mmu-hardware-wipe-tower-refiled.md),
  which also **adopts** `extruder_printable_area` / `extruder_printable_height`
  (ticket 26's returned keys — the same missing subsystem seen from the extruder
  side: `nozzle_diameter` is a scalar `f32` in `ResolvedConfig`, not canonical's
  per-extruder vector). Both blocked on the new
  [118 — Inventory the port's per-tool config mechanism](issues/118-inventory-per-tool-config-mechanism.md).
  Owner hazard confirmed again (ticket 27's): the feature is wipe-tower's, the
  **seam is not** — `wipe-tower.toml` is `PostPass::LayerFinalization` geometry,
  and choreography is writer output interleaved with tower moves.

- [29 — Author packet P22 — Multimaterial / Filament for Features — wipe-tower](issues/29-author-packet-p22-multimaterial-filament-for-features-wipe-tower.md)
  — **P22 dissolved: the key's subject does not exist, so the map ruled the
  subject in scope instead.** `wipe_tower_filament` (1-based, `0` = auto) never
  touches the purge; it forces which filament prints the tower's **finish
  extrusions** — sparse infill, wall, brim — through
  `ToolOrdering::insert_wipe_tower_extruder` and
  `WipeTower2::first_toolchange_to_nonsoluble_nonsupport`. This port's tower is
  **purge-only**: `WipeTowerModule::generate_purge_paths` emits travel + purge
  lines + a prime entity per `ToolChange`, both module paths skip a layer whose
  `tool_changes` is empty, and every path is stamped `tool_index = tc.to_tool`.
  Distinct failure from ticket 28's — the Tier D per-filament fog is **not**
  engaged, because the forced branch short-circuits `filament_soluble` via the
  `set_extruder` masking. The ticket then took the **census once for every
  dependent packet** (body classes shell / infill / brim / idle layer, per-key
  table in the ticket), pinned canonical's body to `WipeTower2::finish_layer` +
  `plan_tower`'s top-down depth propagation, and established that **the port's
  seam can already carry it**: `run_finalization` receives all layers,
  `push_entity_with_priority` needs no toolchange anchor and takes an explicit
  `tool_index`, and no WIT/schema/IR change is implied — the single constraint
  being that intra-layer tool changes come only from `layer.tool_changes`
  (`crates/slicer-gcode/src/emit.rs`). **User ruling: the port grows a real tower
  body at full canonical parity**; purge-only is rejected as a design and no
  census key goes out of scope. All of it, including `wipe_tower_filament`, is
  carried by [122 — Author packet — prime tower body parity](issues/122-author-packet-prime-tower-body-parity.md).

- [30 — Author packet P23 — Multimaterial / Flush options — wipe-tower](issues/30-author-packet-p23-multimaterial-flush-options-wipe-tower.md)
  — **closed by direct implementation, no packet.** The "Tier B new logic" sizing
  did not survive the tree: `WipeTower::generate_purge_paths` already converted a
  purge volume into the scan-line box depth and the prime entity's length — the
  same arithmetic as canonical's `get_wipe_depth` — and ignored which tool change
  it served. `flush_volumes_matrix` (flat row-major `N*N`, indexed
  `[from_tool][to_tool]`, per canonical `WipeTower2::extract_wipe_volumes`) and
  `flush_multiplier` are now declared on `wipe-tower` and consumed by the new
  `WipeTower::purge_volume_for`. Unset, the matrix falls back to the flat
  `prime_volume`, so no existing print changes. Four divergences in `DEV-169` —
  the fallback (canonical zeroes the matrix unless `purge_in_prime_tower &&
  single_extruder_multi_material`, **neither key exists here**; both are P02), the
  multiplier not scaling the fallback, one scalar multiplier where canonical has a
  per-extruder `coFloats` (blocked on ticket 118), and no
  `filament_minimal_purge_on_wipe_tower` clamp (Tier D). 7 new tests.

- [31 — Author packet P24 — Others / Special mode — wipe-tower](issues/31-author-packet-p24-others-special-mode-wipe-tower.md)
  — **P24 dissolved; `timelapse_type` folded into ticket 122.** Third ticket in a
  row (28, 29, 31) whose keys turn out to be prime-tower-body work. Smooth mode
  (`tlSmooth`) is a body selector, not a timelapse toggle: it makes the tower
  exist for a single filament (`Print::has_wipe_tower` via
  `Print::enable_timelapse_print`), puts a tower layer on every object layer
  (`ToolOrdering`), floors and equalises every layer's depth to layer 0's
  (`WipeTower::plan_tower`), and makes `only_generate_out_wall` the per-layer
  deliverable (`WipeTower::generate`) — the wall *is* the surface the nozzle wipes
  on before each snapshot. All four are ticket 122's. The fifth read is the
  tempting one and was **deliberately not wired**: canonical suppresses the
  traditional injection when a tower has smooth timelapse enabled
  (`GCode::process_layer`'s outer `(!m_wipe_tower ||
  !m_wipe_tower->enable_timelapse_print())`), and doing that here — where no
  smooth wall exists and `machine-gcode-emit` cannot even observe that the tower
  module ran — would leave a smooth print with *no* timelapse mechanism at all.
  Recorded as clause (d) of `DEV-168` with ticket 122 as owner; no code change,
  no key declared, no packet number taken.

- [32 — Author packet P25 — Extruder / Nozzle / Nozzle — skirt-brim](issues/32-author-packet-p25-extruder-nozzle-nozzle-skirt-brim.md)
  — **P25 dissolved; `nozzle_height` folded into ticket 124.** Two findings. First,
  the owner is wrong: canonical's only non-GUI read outside
  `Print::is_all_objects_are_short` sits in a function *called*
  `Print::object_skirt_offset`, but that value never reaches skirt generation —
  neither `Print::_make_skirt` nor `_make_brim` calls it. Its `libslic3r/` caller
  is `Print::sequential_print_clearance_valid`; the rest are the GUI arranger. It
  is a clearance computation that accounts for per-object skirts, not a skirt
  computation. The ticket-27 lesson again. Second, both decision points
  `nozzle_height` drives sit inside a validator guarding
  `print_sequence == ByObject`, and this port has **neither**: `nozzle_height`,
  `extruder_clearance_radius`, `extruder_clearance_height_to_rod`, `skirt_type`
  and `draft_shield` have zero occurrences under `crates/`/`modules/`/`xtask/`,
  and `print_sequence` appears only as an `ORCA_CONFIG_PADDING` row (rule 2: not
  evidence). The key passes rule 3 — it is live in `libslic3r/` — so it stays in
  the queue, unimplemented. No key declared, no packet number taken, no code
  change, no deviation.

- [118 — Inventory the port's per-tool (filament / extruder) config mechanism](issues/118-inventory-per-tool-config-mechanism.md)
  — **A general per-tool mechanism already exists: `tool_config:<idx>:<key>`.**
  `resolve_per_tool_configs` (`crates/slicer-scheduler/src/config_resolution.rs`)
  yields a whole `ResolvedConfig` per tool, reaching all CLI-bound fields plus any
  module-manifest key, at precedence
  `global < per_object < per_paint_semantic < per_tool`. Per-stage inventory in
  [118's asset](issues/118-asset-per-tool-config-inventory.md). Four gaps, none of
  them the mechanism: nothing ingests an Orca `coFloats` vector *onto* that axis
  (and `extract_float_or_first` silently keeps element 0, so a two-filament 3MF
  loses filament 2's `filament_diameter`); `overlay_resolved` is a 29-of-83
  hand-written allowlist that silently drops the rest; the tool axis reaches
  geometry only via a `("material", ToolIndex(n))` paint chain; and no core module
  declares `filament_density`, so `tool-count()` is 1 everywhere. Three beliefs
  corrected — `@filament`/`@printer` are GUI preset labels with no runtime meaning,
  `tool-count` *is* reachable from a `PostPass` module (`host-services` is imported
  by `world gcode-postprocess-module`), and `nozzle_diameter` is an `extensions`
  scalar, not a `ResolvedConfig` field. Filed tickets 125 (the ruling) and 126 (the
  narrowing + a suspected precedence defect, read from code and not yet
  reproduced). No key declared, no code change.

- [33 — Author packet P26 — Calibration / Flow / Pressure advance calibration — infill modules](issues/33-author-packet-p26-calibration-flow-pressure-advance-calibration-infill-modules.md)
  — sizing rotted: `calib_flowrate_topinfill_special_order` is a **rider on a pattern
  family the port lacks**, not a declare-and-wire key. Packet 264 already ships
  `archimedean-chords-infill`; per user ruling the module stays with 264 and everything
  else went to **packet 275** (`docs/spec_packets/orca-feature-gaps_21_top-fill-order-and-calibration-order/`,
  draft, `PREFLIGHT PASS`): an SDK ordering kernel, the `order_lock` emission, the host
  widening, and `top_surface_fill_order` / `bottom_surface_fill_order` — two live keys
  absent from the gap source. Three corrections: the `Orca(pnp_gui)` checkout would have
  produced a **false dead-key ruling** (see the canonical-oracle Notes bullet); 3MF ingest
  is **not** a blocker (`parse_project_settings_json` ingests every key generically, no
  allowlist); and `order_lock` carries **geometry** semantics, not just ordering.

- [34 — Author packet P27 — Quality / Bridging — infill modules](issues/34-author-packet-p27-quality-bridging-infill-modules.md)
  — **closed by direct implementation, no packet.** `bridge_density`,
  `internal_bridge_density` and `thick_internal_bridges` were already live in
  `rectilinear-infill`; the gap was the second `claim:bridge-fill` holder,
  `wave-overhangs`, which read the **external** keys on internal bridges and read
  four bridge keys its manifest never declared — including
  `thick_bridges`, whose read could never fire because `ConfigView::from_declared`
  whitelists by the module's own schema. Five new tests, each a two-run comparison
  differing only in the key it names. Two findings filed rather than fixed:
  `gyroid-infill` fills bridges and solid surfaces at `sparse_infill_density`
  (ticket 127), and percent-typed keys are misread when spelled as a bare number
  (ticket 128).

- [35 — Author packet P28 — Strength / Advanced (Strength) — infill modules](issues/35-author-packet-p28-strength-advanced-strength-infill-modules.md)
  — **no new packet: two folds and one direct implementation.**
  `align_infill_direction_to_model` folded into packet **262a** (it adds the object
  rotation *after* the direction key and the rotate template that packet builds — and
  it first needs the rotation to survive loading at all);
  `detect_narrow_internal_solid_infill` folded into packet **262b** (it overrides the
  `internal_solid_infill_pattern` selection 262b builds, and must live inside the
  `claim:top-fill` holder because this port's claim seam is per region, not per
  polygon); `minimum_sparse_infill_area` **implemented in the ticket's session** in the
  host `PrePass::ShellClassification` pass, conservative against canonical because the
  port measures the sparse zone before the wall inset. Ticket 04's `infill modules`
  owner was wrong for two of the three.
  — **Follow-up (2026-09-04, user ruling):** the first landing rode
  `bottom_solid_fill` + a `bottom_shell_index` stamp; the same session then gave
  internal solid infill its own classification domain — the fill-stage partition
  now runs five-way precedence `bridge > bottom > top > internal > sparse`, the
  `claim:top-fill` holders emit the `internal_solid_fill` bucket as
  `InternalSolidInfill`, the linker boundary and `perimeter-region-view` gained
  `internal-solid-fill`, and the stamp (with its mixed-region divergence) is
  retired. Finding 2's "no internal-solid fill domain" is no longer true of the
  tree; 262b's DIV-8 seam statement survives (the claim seam is still per region,
  so the narrow split still lives inside the holder module).
- [111 — Convert the part-cooling fan scale to percent 0–100, and make `overhang_fan_speed` absolute](issues/111-convert-fan-scale-to-percent.md) — **confirm-and-amend on packet 253, which already owns the conversion; no code written.** Canonical declares all fan speeds percent 0–100, so the port's 0–255 scale is the divergence. Three rulings: percent→PWM converts **once per channel with three different formulas** (`set_fan` biases with 255.5, `set_additional_fan`/`set_exhaust_fan` truncate with 255.0), never one shared helper; `overhang_fan_speed` is **absolute**, gated by `overhang_fan_speed > base` (a `>` test that then replaces the base outright — not a `max` merge, not a fraction of `fan_max_speed`), so at the packet's own defaults the overhang branch does not even engage; and the 0–255→percent break is **accepted unmigrated** (user ruling, ticket-107 precedent) — >100 fails loudly at bounds check, 0–100 is silently reinterpreted. The sibling `slow_down_*` keys need no ticket: packet 253's AC-10/AC-11 already carry them. Corrected three contradictions in packet 253 (its `design.md` mandated a single shared converter against its own AC-2, preserved the percentage-of-max semantics the ruling rejected, and mis-stated the default overhang byte) and found one fixture whose premise inverts under absolute semantics rather than merely restating in percent. **Trap for any later fan work:** `fan_min_speed` was declaration-only — declared and schema-tested, never read by the module.
- [112 — Derive the CONFIG_BLOCK padding table from the resolved config](issues/112-derive-config-block-padding-from-resolved-config.md) — **decided, not executed; the premise inverted and the scope grew, so it filed a packet ticket instead.** The hardcoded padding table turned out to be the *correctly spelled* part; the resolved-config emission that shadows it is where values are silently corrupted (see the CONFIG_BLOCK Note above). Rulings: derive from **module manifest `[config.schema]` defaults** via `ConfigFieldEntry.default` (a string for every type, unlike the percent-only `parsed_default`) — and the map's "manifest default is dead" hazard **inverts** here, because a key with a `ResolvedConfig` field is already emitted and padding never fires for it; keep an explicit canonically-grounded floor list for the keys no module declares, pinned by a test that each entry is live in `PrintConfigDef` and declared by no module (that, not "nothing hardcoded", is the anti-drift property Q5 wanted); delete the canonical-unknown rows (`top_fill_pattern`, `support_material`, `outer_wall_direction`, `infill_first`, `extra_perimeters` — none of them a legacy alias, all silently dropped by canonical). Measured taxonomy of the 69 rows: **9 dead** (shadowed by `to_config_map`), **24 live and derivable**, **36 live with no in-tree owner**. **The ≥80 floor is not currently guaranteed:** canonical counts only *accepted* pairs, and the port's integration test counts *lines*, so it asserts the wrong quantity; the true accepted count is **unmeasured**. **Two ledger facts in the ticket body re-verified false:** `skirt_loops` / `skirt_distance` / `brim_width` were *not* realigned by Q14(a) (padding still reads 1/2/0 against manifests 6/3.0/8.0), and `support_raft_layers` is not in the table at all. Implementation handed to [132 — Author packet — the CONFIG_BLOCK is a contract with OrcaSlicer's reader](issues/132-author-packet-config-block-reader-contract.md).
- [113 — Add range validation to `FeedrateConfig`](issues/113-feedrate-config-range-validation.md) — **implemented directly; bounds now enforced for all 26 host speed keys.** The premise needed correcting first: canonical *declares* these bounds but never enforces them (see the GUI-hint Note above), so this is a deliberate divergence, ruled by the user as reject-the-slice. It was warranted — `read_speed` rejects nothing and `resolve_feedrate` applies no floor, so a configured `0` emitted `F0` and a negative emitted a negative feedrate. **14 of the 26 keys were already checked by accident** (a module manifest happened to declare a twin) and the other 12 by nothing at all; `ConfigBoundsIndex::from_modules` now seeds `slicer_ir::feedrate::speed_bounds()` so all 26 go through one seam with one error. Canonical's inclusive mins (`1`, `0` for the sentinel keys, `10` for `wipe_tower_max_purge_speed` — the bound ticket 108 called inexpressible) fit `NumericBounds` as-is, so the "`> 0` is inexpressible" problem dissolved. **Retired the invented `max = 300.0`** from 12 manifest rows. Three keys have no canonical counterpart (`thin_wall_speed`, `bottom_surface_speed`, `prime_tower_speed`). Six percent-form `ratio_over` keys are silently ignored by `read_speed` — handed to ticket 128, not fixed blind. Also found: `docs/15_config_keys_reference.md` was **already stale on HEAD** (`bridge_density` 120 vs 125), absorbed by this ticket's regen.
  - [36 — Author packet P29 — Quality / Line width — support-planner](issues/36-author-packet-p29-quality-line-width-support-planner.md) — **closed by direct implementation, no packet.** The tier table's `support-planner` owner was narrow: the key's decision points span the planner smoothing, both support renderers, and the host resolver. Both renderers read the key without declaring it — dead on the production path (`bind_module_config_view` whitelist), the ticket-34 shape — so the fix declares it in both manifests and aligns every site to the canonical auto chain (`support_material_flow` + `auto_extrusion_width`: value → `line_width` → nozzle; the `1.125×` factor is wall roles only). Retired the three misapplications of the wall auto to this key (renderer 0.45, planner 0.35, host 0-to-nozzle shortcut); default support width is now 0.4 everywhere, and the tree renderer's pitch test now pins the same Orca-measured 0.757 mm as the traditional one. No new deviation (canonical default is identically 0.0). Evidence: manifest guards, two geometry two-run comparisons, auto-chain unit tests at all four sites; contract 296/296, integration 345/345, e2e 144/144 green.
  - [37 — Author packet P30 — Support / Advanced (Support) — support-planner](issues/37-author-packet-p30-support-advanced-support-support-planner.md) — **closed by direct implementation, no packet**, after claim-time re-sizing. `bridge_no_support` now reaches `resolve_contact_params` from the typed `ResolvedConfig` field, and each `SlicedRegion::bridge_areas` reaches the existing bridge-removal decision point in `detect_support_contacts`; the producer regression compares the same bridge geometry with the flag off and on. `independent_support_layer_height`, `max_bridge_length`, and `support_base_pattern_spacing` were already covered by their existing packet work and needed no duplicate change. Q3's holder-only ruling removed the dead `support_base_pattern` enum declaration, object-metadata alias, planner field, and `traditional-base-pattern` capability label; the actual holder/module implementation is returned to [135](issues/135-author-packet-support-base-pattern-holder.md). (Update 2026-11-26 by 156: the declaration + capability were later restored by the master merge and ruled to **stay** by 153 — only object metadata drops the key; see 135's premise reconciliation.) Focused producer, core support-contact, model-I/O, and traditional-planner tests pass; workspace check, clippy, generated config docs, check-literals, and rebuilt guest freshness all pass.
  - [38 — Author packet P31 — Support / Support filament — support-planner](issues/38-author-packet-p31-support-support-filament-support-planner.md) — **closed without a new packet**: packet 172 already implemented `support_filament` / `support_interface_filament` parsing, 1-based-to-0-based rebasing, global runtime support/interface routing, 3MF metadata handling, and real-fixture G-code coverage. Claim-time grounding corrected the owner from support-planner to runtime entity assembly and the tier from new logic to already-live decision points; `TASK-210`/`TASK-211` are already recorded done.
  - [39 — Author packet P32 — Extruder / Nozzle / Extruder geometry / mapping — emitter](issues/39-author-packet-p32-extruder-nozzle-extruder-geometry-mapping-emitter.md) — **re-sized at claim time: not authorable now, one of seven keys already covered.** `extruder_colour` is **covered**: canonical's only pipeline read is the CONFIG_BLOCK alias to `filament_colour` (`GCode::append_full_config`); the port emits the directive in HEADER_BLOCK + CONFIG_BLOCK with the authored palette when supplied, pinned by `cube_4color_gcode_output_tdd`. The other six (`extruder_offset`, `extruder_type`, `master_extruder_id`, `physical_extruder_map`, `printer_extruder_id`, `printer_extruder_variant`) have **zero occurrences in the tree**, and their canonical decision points are per-extruder vectors or whole absent features (`GCode::point_to_gcode` offset subtraction + `WipeTowerIntegration::post_process_wipe_tower_moves` toolchange bridge moves; `ToolOrdering.cpp::build_filament_group_context` bowden/direct preferencing; the `FilamentGroup.cpp` grouping algorithm (`FilamentGroup::calc_group_by_kmedoids`); the physical T-map in `GCode::_do_export`'s reorder, placeholder seeds and `WipeTower`'s M104/M109 targets; `get_index_for_extruder_parameter` variant-array shape) — none of which exists here, so a packet would have to build the per-extruder config model itself, which is exactly what 125/126 rule on. **Re-filed as [136](issues/136-author-packet-p32-per-extruder-keys-refiled.md), blocked on 125** (which is blocked on 126) — the 28→119 pattern. Tier table + packet-list P32 rows annotate the re-file; no queue-count change (covered keys don't shrink the count, per P31's precedent).
  - [40 — Author packet P33 — Extruder / Nozzle / MMU Hardware — emitter](issues/40-author-packet-p33-extruder-nozzle-mmu-hardware-emitter.md) — **closed by direct implementation of one key; the other returned to the queue** (the ticket-22 shape). `grab_length` is **live**: the tier table's `crates/slicer-gcode (toolchange)` owner was wrong for this tree — the port computes the purge volume once, in `WipeTower::purge_volume_for` (`modules/core-modules/wipe-tower/src/lib.rs`, ticket 30's decision point), and the emitter only emits what the module produced. Declared on `wipe-tower.toml` (float, default 0, min 0 — canonical `coFloats` min 0 default `{0}`), and `purge_volume_for` now subtracts `grab_length × 2.4` (the `(diameter/2)^2*PI` cross-section both canonical read sites hardcode — `GCode.cpp` toolchange path, `Print.cpp` wipe-tower planning) clamped at 0, matching canonical's `std::max(0.f, wipe_volume - grab_purge_volume)`. 4 new tests (default identity, fallback + matrix reduction, zero clamp, emitted-geometry shrink); **DEV-170** records scalar-vs-per-extruder `coFloats` (the `flush_multiplier` precedent) and the fallback application. `start_end_points` is **returned to the queue as unimplemented**: canonical's only read site is `get_path_of_change_filament` (`GCode.cpp`), which computes the `travel_point_*` placeholders for `change_filament_gcode` from `start_end_points` + `bed_exclude_area` + object bounding boxes — and returns the safe default path when `bed_exclude_area.size() != 4`. `bed_exclude_area` is packet 256's scope (authored, **not implemented**), so wiring this key alone would be declaration-only (rule 1); the path computation also needs object bounding boxes at a seam reaching the postpass substitution (new `ResolvedConfig` fields or extensions + `travel_point_*` schema on `machine-gcode-emit`). Missing feature named in the tier table; re-file when 256 lands. P33 now covers 1 key. Gates: wipe-tower 36/36, `cube_4color_gcode_output_tdd` 9/9, clippy + check-literals + gen-config-docs clean, 46 guests rebuilt fresh.

  - [114 — `sparse_infill_speed`: align the `ResolvedConfig` default and re-base `speed_factor`](issues/114-sparse-infill-speed-resolved-default-and-speed-factor-base.md) — **resolved by direct implementation; the resolved default is now canonical 100 and the module-side factor base is retired, not re-based** (scope correction with measurement: the literal `value/100` reading double-counts, because `FeedrateConfig::from_raw_config` reads the same raw key the modules divide — gyroid/lightning with a configured 120 emitted 288 mm/s; only factor 1.0 emits the configured value). `ResolvedConfig.sparse_infill_speed` `50.0 → 100.0` (one value across manifests/ResolvedConfig/FeedrateConfig, and the CONFIG_BLOCK spelling stops being wrong-by-coincidence at 50); gyroid + lightning deleted `BASE_SPEED` and emit sparse paths at factor 1.0 (rectilinear's already-shipped host-owned contract); the lightning 1.6 (80/50) assertion re-pinned at 1.0; new pins: gyroid factor 1.0 at speed 200, slicer-ir default + `to_config_map` 100.0. **Step-4 proof: before/after default slice of the 20 mm box differs by exactly one line** (`; sparse_infill_speed = 50` → `= 100`), 686 sparse moves byte-identical at F6000. **Step-5 decision: retire `factor = module-key / private-constant` where the host reads the same key; keep ratio-of-two-keys factors (wave-overhangs self-cancels) and per-path modifiers.** The one same-shape survivor — `classic-perimeters`' outer/inner wall + gap-fill factors, whose own test pins 30/50 = 0.6 (a configured 30 emits 18 mm/s today) — filed as [134](issues/134-retire-classic-perimeters-speed-factor-bases.md). Gates: clippy + check-literals clean, slicer-ir + modules green, e2e 144/144, all 46 guests rebuilt. No deviation rows (default now matches canonical).

  - [41 — Author packet P34 — Extruder / Nozzle / Nozzle — emitter](issues/41-author-packet-p34-extruder-nozzle-nozzle-emitter.md) — **re-sized at claim time: not authorable now, all four keys re-filed, no packet, no code change** (the ticket-28/39 shape). All four keys zero-occurrence in the tree; canonical grounding puts every read site in `GCodeProcessor`, not slicing geometry — the HRC trio feeds the non-fatal `NOZZLE_HRC_CHECKER` post-export warning, and `nozzle_volume` feeds only Elegoo-`M6211` flush attribution. All four live in canonical (in scope); the tier table's emitter owner is wrong (no warning-list seam, no Elegoo seam, no per-tool vector ingestion in tree). **Re-filed as [137](issues/137-author-packet-p34-nozzle-keys-refiled.md), blocked on 125** (itself gated on 126); warning-vs-fatal divergence and Elegoo vendor-scope rulings ride the re-file. No queue-count change.

  - [42 — Author packet P35 — Extruder / Nozzle / Pressure advance — emitter](issues/42-author-packet-p35-extruder-nozzle-pressure-advance-emitter.md) — **closed by direct implementation of two keys; four returned to the queue** (the ticket-40/22 shape). `enable_pressure_advance` + `pressure_advance` are **live**: `ResolvedConfig` fields (canonical defaults, omitted from `to_config_map` — host-only emission control, P18/P96-AC-8 precedent) + `machine-gcode-emit.toml` declarations + host-emitter start/toolchange emission via the existing `GcodeFlavor::set_pressure_advance` helper (all five flavors; `pa < 0` guard; per-tool via the `tool_config:<idx>:` axis, vector ingest rides 125); 9 new tests, default path byte-identical, deviations stay 26, 46 guests rebuilt. The four `adaptive_*` keys are **unimplemented**: they need the AdaptivePAProcessor-style per-feature prediction (interpolators + `process_layer` post-pass + bridge/overhang arms + model validation) — missing feature named in the tier table, no packet number taken. P35 now covers 2 keys. Gates: workspace clippy + check-literals clean, `slicer-gcode` 17 binaries + `machine-gcode-emit` green, start/end + flavor CONFIG_BLOCK integration green. Pre-existing red noted: `check-deviations --check` (doc 07) fails on the clean tree too.

  - [43 — Author packet P36 — Extruder / Nozzle / Retraction (1/2) — emitter](issues/43-author-packet-p36-extruder-nozzle-retraction-emitter.md) — **authored as packet 276** (`docs/spec_packets/orca-feature-gaps_22_retraction-toolchange-restart-lift-emitter/`, `draft`), preflight **PASS** after one BLOCKED round (wrong 04 link, fictional bool placeholder arm, fictional second unretract site, nonexistent schema binary, multi-filter test commands — all fixed and re-verified). Tier B sizing survived (all ten keys zero-occurrence) but membership did not: **8 keys in, `retract_before_wipe` shed to P37** (ticket 44 — needs wipe moves), **`long_retractions_when_ec` returned to the queue** (no geometric decision point); scalar-global with DEV-171, vector model stays with ticket 125. Seven keys wire into `DefaultGCodeEmitter::emit_gcode` (toolchange length with per-tool override — one intended default change 2.0 → 10.0, restart extras via a toolchange-boundary set, deretraction `mm/s * 60`, lift bound/surface gating with strict-parse rejection); `long_retractions_when_cut` publishes via the module placeholder seam with a key-specific `1`/`0` guarantee (ADR-0050). 04/05 rows annotated (P36 → 8, P37 → 11). No code change.

  - [44 — Author packet P37 — Extruder / Nozzle / Retraction (2/2) — emitter](issues/44-author-packet-p37-extruder-nozzle-retraction-emitter.md) — **authored as packet 277** (`docs/spec_packets/orca-feature-gaps_23_retraction-wipe-travel-firmware-emitter/`, `draft`), preflight **PASS** after two S7 rounds (new-guard-binary home, then the Step 2/3 split the second round forced — both fixed and re-verified). Tier B sizing survived and membership held: **all 11 keys in, none shed, none returned** (all zero-occurrence as config-driven behaviour); the wipe trio lands as one new emission site (no wipe path exists today), and the `_cut`/`_ec` distances publish via the module placeholder seam (276's `_cut`-bool precedent, float spelling); scalar-global with DEV-172, vector model stays with ticket 125. Nine keys wire into `DefaultGCodeEmitter::emit_gcode` (travel gate — one intended default change, short travels newly skip retracts; layer-change gate; wipe emission + percent split; firmware `G10`/`G11` mode; hop-style arms with slope math + strict-parse rejection; Z-offset shift — second intended default change, slope-shaped default lift). 04 `_cut`/`_ec` rows narrowed to the placeholder seam, 05 P37 → packet 277. No code change. Preflight lesson recorded on the ticket: existing-binary guard cases need an edit-list home — splitting beats rationalizing.

  - [45 — Author packet P38 — Filament / Bed temperature — emitter](issues/45-author-packet-p38-filament-bed-temperature-emitter.md) — **re-sized at claim time: not authorable now, both keys re-filed, no packet, no code change** (the ticket-28/39 shape). Both keys zero-occurrence; canonical grounding puts every read site in `GCode` selection over absent vectors — the formula (`GCode::_print_first_layer_bed_temperature`, `GCode::process_layer`, `GCode::_do_export`) over per-filament `bed_temperature` vectors, the bed type (`GCode::get_highest_bed_temperature` plus the same three) over six Tier D plate-temperature vector pairs — so a packet today would be 100% declaration-only (rule 1). The tier table's emitter owner is additionally wrong for this tree (ticket-27 hazard): live bed-temperature emission is template-driven in `machine-gcode-emit` (`bed_temperature_initial_layer_single`), not in the host emitter. **Re-filed as [138](issues/138-author-packet-p38-bed-temperature-selection-refiled.md), blocked on 125** (itself gated on 126). Tier table + packet-list P38 rows annotate the re-file; no queue-count change.

  - [46 — Author packet P39 — Multimaterial / Filament for Features — emitter](issues/46-author-packet-p39-multimaterial-filament-for-features-emitter.md) — **closed by direct implementation of six keys; no packet** (human-grilled Q1–Q5: canonical `_id` names, full family, direct, paint wins, global only). Claim-time re-derivation: the 3 queued names are legacy aliases in the oracle (`PrintConfig.cpp` `handle_legacy` → `sparse_infill_filament_id` / `internal_solid_filament_id` / `outer_wall_filament_id`, coInt 0 = Default/inherit); the other 3 live members (`top/bottom_surface_filament_id`, `inner_wall_filament_id`) were never queued — absent from source, queue, and tree — so the **queue grows 407 → 410** (04/05/Notes updated). The tier-table emitter owner was wrong (ticket-27 hazard): all six are **live** in runtime entity assembly (`FeatureFilamentSelection` on `SupportToolSelection`, role→tool map porting `LayerTools::extruder`, resolved below every paint-derived source; runtime-only, no manifest/CONFIG_BLOCK work). 9 new tests (parser rebase/inherit/clamp + per-role routing + default identity + paint-wins); gates: lib 107/107, contract authored 4/4, integration support-identity 1/1, clippy + check-literals clean. No deviation rows, no packet number. Named limitations: legacy ingest spellings unused (no loader remap seam), out-of-range clamps per canonical (not the support reject), ThinWall/GapFill→outer and bridges→sparse are branch analogies.

  - [47 — Author packet P40 — Multimaterial / Flush options — emitter](issues/47-author-packet-p40-multimaterial-flush-options-emitter.md) — **closed by direct implementation of two keys; no packet** (claim-time re-sizing: both keys placeholder-only in canonical with zero tree occurrences, and the substitution seam already exists — a packet would be dead-weight ceremony). `filament_flush_temp` (coInts 0, max 1500) + `filament_flush_volumetric_speed` (coFloats 0.0, max 200) are **live** as scalar-global `ResolvedConfig` fields + `machine-gcode-emit` manifest rows, published as-is through the module's generic `[key]` sweep (no key-specific arm; int/float render canonically). Owner re-derived `crates/slicer-gcode` → `machine-gcode-emit` (ticket-27 hazard — canonical's reads are all `GCode.cpp` placeholder publication). 6 new tests (manifest guard, placeholder-render at ToolChange, ResolvedConfig default + round-trip); **DEV-171** (scalar-not-vector, 0-with-no-Tier-D-fallback, raw-not-plural names). Gates: machine-gcode-emit + slicer-ir + slicer-gcode (17 binaries) green, workspace clippy + check-literals + gen-config-docs clean, 46 guests rebuilt. Fast-purge branch stays out of the queue (05 P23 note).

  - [48 — Author packet P41 — Multimaterial / Multimaterial advanced — emitter](issues/48-author-packet-p41-multimaterial-multimaterial-advanced-emitter.md) — **re-sized at claim time: not authorable now, returned to the queue as unimplemented, no packet, no code change** (the ticket-28/39 shape). `support_object_skip_flush` is zero-occurrence in the tree and both canonical reads (`GCode.cpp` sequential-toolchange + by-layer extrusion loop) are riders on the exclude-object seam (`m_enable_exclude_object` + `M624` label codes — P44 / ticket 51 scope, still open), so wiring the bool alone would be declaration-only (rule 1). Passes rule 3 (live in `libslic3r/`, stays in scope). 04/05 rows annotate the return; sequences after (or folds into) P44 when ticket 51 lands (6→7 keys stays under the B ceiling). No new ticket (the `start_end_points` shape: blocker is one packet, not the per-tool model). No queue-count change.

  - [49 — Author packet P42 — Multimaterial / Ooze prevention — emitter](issues/49-author-packet-p42-multimaterial-ooze-prevention-emitter.md) — **re-sized at claim time: not authorable now, all four keys re-filed, no packet, no code change** (the ticket-28/39 shape). All four keys zero-occurrence as behaviour (the one `ORCA_CONFIG_PADDING` row is not evidence, rule 2); all pass rule 3 (live in `GCode.cpp` / `GCodeProcessor`, stay in scope). The ooze pair (`ooze_prevention` + `standby_temperature_delta`) needs per-filament nozzle-temp vectors the host cannot see — its only temp field is the unrelated `filament_flush_temp`, real nozzle temps are module-side, and the host emitter never emits `Temperature` commands; the preheat pair (`preheat_time` + `preheat_steps`) needs a `GCodeProcessor`-style backtrace injector with no port seam (no usage-block builder, no XL concept, no filament count). Owner stands as tiered (`crates/slicer-gcode`, emission-time). **Re-filed as [139](issues/139-author-packet-p42-ooze-prevention-refiled.md), blocked on 125** (itself gated on 126). Tier table + packet-list P42 rows annotate the re-file; no queue-count change.

  - [50 — Author packet P43 — Multimaterial / Prime tower — emitter](issues/50-author-packet-p43-multimaterial-prime-tower-emitter.md) — **split at claim time: one key live by direct implementation, one returned to the queue** (the ticket-40/42 shape, no packet). `manual_filament_change` is **live**: `ResolvedConfig` bool (canonical default false) + `to_config_map` arm for module visibility, serializer `; MANUAL_TOOL_CHANGE T<n>` tag line verbatim (`GCodeWriter::toolchange_prefix`), and `machine-gcode-emit` skipping the `FilamentChange` injection at 1-based count 1 only (`GCode.cpp` `m_toolchange_count == 1`); 6 new tests across three binaries plus a manifest guard; CONFIG_BLOCK gains exactly one default-false line (word-form-bool spelling rides ticket 132). The `GCodeProcessor` comment-analysis arm is analysis-only — noted, not deviated. `single_extruder_multi_material_priming` is **unimplemented**: all four canonical reads sit in Type2 priming-tower flows with no port subject (purge-only tower, ticket-29 census) — sequences after ticket 122, the same seat as `wipe_tower_filament`. 04/05 rows annotated; P43 now covers 1 key. Verification also surfaced a pre-existing HEAD regression (ticket 42's strict PA ingest rejects real 3MF vectors — 5 e2e reds), filed as [140](issues/140-e2e-pressure-advance-vector-ingest-regression.md), blocked on 125. No queue-count change.

  - [126 — Close `overlay_resolved`'s 29-of-83 field narrowing, and prove the precedence defect](issues/126-overlay-resolved-field-narrowing.md) — **closed by direct implementation, no packet; both parts proven by test then fixed outright.** Part 2 reproduces exactly through the full production stack (global 0.6 / paint 0.5 / tool silent on the key → region came out 0.6): the fix compares each overlay against its **resolution origin** (the global config), not against `ResolvedConfig::default()` and not against the base being overlaid (the ticket's alternative is wrong — the base already carries the paint value when the tool overlay composes, so it would still clobber). Same move fixes "override back to default" and the `extensions` blanket-merge clobber of per-object overrides. Part 1 closed structurally: `ResolvedConfig::overlay_onto` (`crates/slicer-ir/src/resolved_config.rs`) is emitted by the `declare_resolved_config!` macro itself (new `__drc_overlay_arms!`), one arm per declared field (73+3, re-derived), so no allowlist can drift again; the kernel threads the origin to all five composition sites. 6 new tests (4 kernel through the real scheduler resolvers, 2 macro drift guards incl. whole-struct `PartialEq` over every declared field). **Unblocks 125.** Incidental finding recorded on ticket 140: the failing set already moved — ticket 47's `filament_flush_*` strict scalars reject the same fixtures' `coFloats` lists before the PA keys do. Gates: slicer-ir + slicer-core (host-algos) + scheduler + runtime unit (89) + runtime integration (345) green, workspace clippy + check-literals clean, 46 guests rebuilt with `--check` exit 0. No key declared, no packet number.

  - [51 — Author packet P44 — Others / G-code output — emitter](issues/51-author-packet-p44-others-g-code-output-emitter.md) — **authored as packet 278** (`docs/spec_packets/orca-feature-gaps_24_gcode-output-emitter-modes/`, `draft`), preflight **PASS**. Claim-time re-derivation kept Tier B but changed membership and two owners: **5 keys in, `filename_format` returned to the queue, no code change.** Five keys zero-occurrence as behaviour (`exclude_object`, `gcode_comments`, `gcode_label_objects`, `reduce_infill_retraction` — the one hit is the padding row, rule 2); `gcode_flavor` only parsed + echoed, no flavor-dependent syntax. `filename_format` owner-corrected to host-export/CLI (an emitter never chooses filesystem paths; missing feature is placeholder-based output naming with no `--output`; natural host is open P84/P85, tickets 91/92). `reduce_infill_retraction` owner-corrected to `path-optimization-default` (packet-15/TASK-120d1 retract-policy precedent). `support_object_skip_flush` sequenced behind this packet's exclude-object seam, not folded (needs Bambu flavor + M624 + flush carrier; ticket 48's re-entry call). P44 now covers 5 keys; no queue-count change.

  - [52 — Author packet P45 — Others / Special mode — emitter](issues/52-author-packet-p45-others-special-mode-emitter.md) — **authored as packet 279** (`docs/spec_packets/orca-feature-gaps_25_spiral-vase-modes/`, `draft`), preflight **PASS** (S0–S8 clean). Claim-time re-derivation kept Tier B with all **5 keys in and one spelling adoption, no code change.** The four SpiralVase keys are zero-occurrence; `spiral_mode` is padding-only — but the tree already holds the same decision point under PnP spelling `spiral_vase` (scheduler classic-forcing dispatch + both perimeter manifests), so the packet adopts `spiral_mode` canonically with `spiral_vase` as fallback alias rather than building a second mechanism. Builds the emitter SpiralVase stage (Z-ramp, smoothing under cap, flow ramps, tiny-move removal), orchestration validation (copies/materials/relative-only), and the map's time-lapse `!spiral` fog obligation. Slicing beyond classic-forcing is a recorded non-borrow with an `[FWD]` re-check. P45 still covers 5 keys; no queue-count change.

  - [53 — Author packet P46 — Printer / Machine / Bed mesh — emitter](issues/53-author-packet-p46-printer-machine-bed-mesh-emitter.md) — **authored as packet 280** (`docs/spec_packets/orca-feature-gaps_26_bed-mesh-adaptive-placeholders/`, `draft`), preflight **PASS** (S8 carried as `D-280-ADR-0050-AMENDED`). Claim-time re-derivation kept Tier B with all **4 keys in, none shed, no code change.** All four zero-occurrence; owner-corrected `crates/slicer-gcode` → `machine-gcode-emit` (placeholder-publication precedent). Packet declares the inputs (`float-list`/`float`, canonical defaults) and computes the derived scalars (`adaptive_bed_mesh_min/max_x/_y`, `probe_count_x/_y`, `bed_mesh_algo`) as module site variables from the all-Move XY bbox — moves-bbox for first-layer-hull and scalar spellings for canonical vector-index are recorded divergences; absent `gcode_flavor` falls back to Marlin. P46 still covers 4 keys; no queue-count change.

  - [54 — Author packet P47 — Printer / Machine / Motion limits — emitter](issues/54-author-packet-p47-printer-machine-motion-limits-emitter.md) — **authored as packet 281** (`docs/spec_packets/orca-feature-gaps_27_machine-motion-limits-emitter/`, `draft`), preflight **PASS** after one HIGH round (fictional `--test scheduler_integration` binary → real `--test integration` aggregator; `emit_machine_limits_to_gcode` gate made an explicit reconciled FORWARD-DEP on draft packet 267). Tier B held with all **9 families (18 scalars) in, none shed, no code change**: 8 new scalar-global fields (first-wins ingest, DEV-173 — stealth variant stays with ticket 117, landed 2026-09-11 as the `MachineLimitPair` pattern: extend it at activation, don't reinvent), `M201` + `M204 R` + `M205 J` extending 267's builder (activation blocked on 267), min-rate estimator clamps, min-0 bounds with no maxima. P47 still covers 9 keys; no queue-count change.

  - [55 — Author packet P48 — Printer / Machine / Resonance — emitter](issues/55-author-packet-p48-printer-machine-resonance-emitter.md) — **authored as packet 282** (`docs/spec_packets/orca-feature-gaps_28_resonance-avoidance-emitter/`, `draft`), preflight **PASS**. Tier B held, all 3 keys in (all zero-occurrence; owner `crates/slicer-gcode` stands — canonical `GCode::_extrude` is emission-time feedrate adjustment, not placeholder publication). Scalar-global (canonical scalar, no ticket-125 model); DEV-174 is first collision-free (LOG max 171, drafts claim 171–173). No code change.

  - [56 — Author packet P49 — Printer / Machine / Timing — emitter](issues/56-author-packet-p49-printer-machine-timing-emitter.md) — **authored as packet 283** (`docs/spec_packets/orca-feature-gaps_29_printer-timing-emitter/`, `draft`), preflight **PASS** (S0–S8 clean; one self-review split of a 4-file behaviour step; one gate re-verify retraction of three wrong-file `N` greps). Tier B held with all **4 keys in, none shed, no code change**: per-`ToolChange` plain-sum time charge in the estimator (PnP simplification of the canonical conditional table — no extruder model to condition on, DEV-175(a)), `time_cost * total / 3600` printer-cost footer line gated on `> 0` (canonical has no printer-cost footer label, DEV-175(b)), negative rejection (DEV-175(c)), filament-cost total omitted with `filament_cost` Tier D (DEV-175(d)). `Option<f32>` machine-key shape (not 282's plain `f32`) keeps the CONFIG_BLOCK byte-stable at defaults. 04/05 rows unchanged; no new fog.

  - [57 — Author packet P50 — Quality / Bridging — emitter](issues/57-author-packet-p50-quality-bridging-emitter.md) — **closed without a packet and without a code change: the key was already live.** Claim-time re-sizing found `internal_bridge_flow` declared, consumed, and non-default-pinned in both `claim:bridge-fill` holders since ticket 34's direct implementation (`b33f25f6`) plus the host bridge-over-infill harvest. Owner corrected from `crates/slicer-gcode` to the infill modules — the emitter must not gain a role multiplier (E already scales via `point.flow_factor`; it would double-count), so the P54/P55 flow-ratio family excludes this key. Defaults aligned (`1.0`); bounds/thick-spacing nuances recorded as observations, not gaps. No packet number consumed; `bridge_infill_emission_tdd` 8/8 + wave internal-bridge arms 3/3 re-run green.

  - [58 — Author packet P51 — Quality / Precision — emitter](issues/58-author-packet-p51-quality-precision-emitter.md) — **authored as packet 284** (`docs/spec_packets/orca-feature-gaps_30_quality-precision-emitter/`, `draft`), preflight **PASS** (S0–S8 clean; one self-retraction of an S2 misread — DEV-176 appears only in the packet's own five files, absent from LOG and all other packets). Tier B held with both **keys in, none shed, no code change**: `resolution` lands once at emission as the effective-tolerance selection (arc off `max`, arc on `min(per_role, 0.2 * resolution)` — the PnP better seam over per-module plumbing, DEV-176(a)), arc fitting is emitter-side `Raw` `G2`/`G3` coalescing (serializer-side rejected on ADR-0063 blindness, new `Arc` variant rejected as blast radius, DEV-176(b)); `enable_arc_fitting` host-only omitted with the `0`/`1` spelling riding ticket 132 (DEV-176(d)), `resolution` emitted to shadow the stale padding `0.012` with live `0.01` (one intended default value change, table untouched); negative rejection is ticket-113 class (DEV-176(c)). Scalar-global is parity (canonical scalar pair — no ticket-125 model). Packet number `283` → `284` derived from disk; DEV-176 first collision-free (LOG max 171, drafts 172–175).

  - [59 — Author packet P52 — Quality / Seam (1/2) — emitter](issues/59-author-packet-p52-quality-seam-emitter.md) — **authored as packet 285** (`docs/spec_packets/orca-feature-gaps_31_seam-scarf-joint-emitter/`, `draft`), preflight **PASS** (S0–S8 clean after three gate rounds — round 1: fictional `SeamPlacer::run` corrected to the `LayerModule::run_wall_postprocess` trait-method impl, plus Step-1 edit-cap split, log-tee, overhang-bound, Doc-Impact, `to_config_map`, and viewer-role findings; round 2: host-only-omission vs padding-shadow impossibility and the scheduler-unreachable bounds exit; round 3 clean). Tier B held with all **8 keys in, none shed, no code change**: scarf/slope stage in `DefaultGCodeEmitter::emit_gcode` (overlap length = resolved `seam_gap`; P53 generalises additively), seven keys host-only omitted while `seam_gap` shadows its padding twin via a `to_config_map` arm (284 precedent); `has_scarf_joint_seam` wired as the port-side enable gate as deliberate divergence DEV-177(a) (canonical reads it only in the viewer path); `role_based_wipe_speed` as a reconciled FORWARD-DEP on draft 277's wipe `Move`; concentric Fill arm unimplemented DEV-177(b); emitter-gate bounds rejection DEV-177(c); spellings ride ticket 132. One intended default output change (live `seam_gap` clip, count unchanged); scarf inert at defaults. Packet number `284` → `285` derived from disk; DEV-177 first collision-free (LOG max 171, drafts 172–176). 04/05 rows unchanged.

  - [60 — Author packet P53 — Quality / Seam (2/2) — emitter](issues/60-author-packet-p53-quality-seam-emitter.md) — **authored as packet 286** (`docs/spec_packets/orca-feature-gaps_32_seam-slope-wipe-emitter/`, `draft`), preflight **PASS** (S0–S8 clean first round; S2's one `DEV-178` hit re-verified as the packet's own files, absent from the log). Tier B held with all **8 keys in, none shed, no code change**: slope ramp generalises 285's scarf stage additively (implementation sequences after 285 lands — activation-blocked); loop wipe is its own loop-end site with at-most-one-wipe precedence over draft 277's retract `Move` (no dep); `seam_slope_type` + `wipe_on_loops` shadow their padding twins via `to_config_map` arms, six keys host-only omitted, table untouched. One intended default CONFIG_BLOCK value change (live `wipe_on_loops` shadows the stale `"1"` twin). Packet number `285` → `286` derived from disk; DEV-178 first collision-free (LOG max 171, drafts 172–177). 04/05 rows unchanged; no new fog, nothing out of scope.

  - [61 — Author packet P54 — Quality / Walls and surfaces (1/2) — emitter](issues/61-author-packet-p54-quality-walls-and-surfaces-emitter.md) — **authored as packet 287** (`docs/spec_packets/orca-feature-gaps_33_walls-flow-ratios-emitter/`, `draft`), preflight **PASS** (S0–S8 clean first round; S2's one `DEV-179` hit re-verified as the packet's own files, absent from the log). Tier B held, owner stands, membership re-sized 9→8 with **no code change**: seven flow ratios zero-occurrence need a new role-gated E-multiplier stage in `DefaultGCodeEmitter::emit_gcode` (bottom-solid unconditional, six gated on the adopted `set_other_flow_ratios`, first-layer modifier excluding `Skirt`/`Brim`, overhang via point marking DEV-179(b), bounds rejection DEV-179(a), locked-path bypass per ADR-0062/0063); `is_infill_first` returned (wrong seam — orchestration ordering, ticket-27 hazard) and `max_travel_detour_distance` returned (no avoidance planner — declaration-only per rule 1), both unimplemented with missing features named, no new ticket (ticket-42 adaptive precedent). `set_other_flow_ratios` adopted P55→P54 as a split-boundary adjustment; P55 sheds it 9→8 with a backward dep. Canonical all-scalar — no ticket-125 model. Defaults identity, host-only omitted, no CONFIG_BLOCK change. Packet number `286` → `287` derived from disk; DEV-179 first collision-free (LOG max 171, drafts 172–178). 04/05 rows annotated (P54 9→8, P55 9→8; split line 8+8); no new fog, nothing out of scope.

  - [62 — Author packet P55 — Quality / Walls and surfaces (2/2) — emitter](issues/62-author-packet-p55-quality-walls-and-surfaces-emitter.md) — **authored as packet 288** (`docs/spec_packets/orca-feature-gaps_34_walls-flow-compensation-emitter/`, `draft`), preflight **PASS** (S0–S8 clean first round; S2's one `DEV-180` hit re-verified as the packet's own files, absent from the log). Tier B held, owner stands, membership re-sized 9→7+1 with **no code change**: five ratios + small-area pair need a role-gated E-multiplier plus a per-segment line-length correction in `DefaultGCodeEmitter::emit_gcode` (sparse/support/interface gated on draft-287's `set_other_flow_ratios` — backward FORWARD-DEP, never redeclared; print/top unconditional; small-area interpolation on solid roles with the pattern gate omitted DEV-180(c); `print_flow_ratio` floor `0.01` adopted exactly; bounds enforcement DEV-180(a); locked-path bypass per ADR-0062/0063); `reduce_crossing_wall` returned (no avoidance planner — declaration-only per rule 1, shared missing feature with ticket-61's detour key), unimplemented with the planner named, no new ticket (ticket-42 adaptive precedent). Canonical all-scalar — no ticket-125 model. Defaults identity, host-only omitted, no CONFIG_BLOCK change. Packet number `287` → `288` derived from disk; DEV-180 first collision-free (LOG max 171, drafts 172–179). 04/05 rows annotated (P55 8→7+1; split line 8+7+1); no new fog, nothing out of scope.

  - [63 — Author packet P56 — Speed / Acceleration — emitter](issues/63-author-packet-p56-speed-acceleration-emitter.md) — **authored as packet 289** (`docs/spec_packets/orca-feature-gaps_35_speed-acceleration-emitter/`, `draft`), preflight **PASS** (S0–S8 clean; S2's one `DEV-181` hit re-verified as the packet's own files, absent from the log). Tier B held, owner stands, membership held 11-in with **no code change**: all eleven live in canonical and zero-occurrence here — `set_acceleration`/`set_travel_acceleration` exist as unwired builders, `emit_gcode` emits no accel command — so the packet builds a per-entity selection stage (canonical precedence first-layer → bridge → sparse → internal-solid → outer → inner → top-surface → default, `> 0` fallthrough, `default = 0` master gate; travels via the separate-travel flavor gate; Klipper `ACCEL_TO_DECEL` suffix under the enable bool) rendered through the existing flavor arms, never forked. Scalar-global is a recorded simplification DEV-181(b) (canonical declares nine keys per-nozzle vector; model stays with ticket 125); bounds enforcement DEV-181(a); stateless restore DEV-181(c). Defaults NOT identity — default stream newly emits `M204 P500` / `M204 T10000` (intended, AC-2 pins it). Stream position follows draft 281's envelope (FORWARD-DEP). 04 tier rows corrected (estimator.rs → emission stage) + 05 P56 annotated (11-in at 289); no queue-count change; no new fog, nothing out of scope.

  - [64 — Author packet P57 — Speed / Advanced (Speed) — emitter](issues/64-author-packet-p57-speed-advanced-speed-emitter.md) — **authored as packet 290** (`docs/spec_packets/orca-feature-gaps_36_speed-advanced-emitter/`, `draft`), preflight **PASS** (S0–S8 clean; S2's one `DEV-182` hit re-verified as the packet's own files, absent from the log). Tier B held, owner stands but the seam corrected (estimator.rs does time-math only — the stage is a post-entity-loop retime), membership held 3-in with **no code change**: all three live in canonical and zero-occurrence here — no smoother, no marker blocks, no key spelling — so the packet builds an IR-native post-stage over `GCodeIR` moves (F-only retime, E conserved; skip list bridge + ironing + external-only gate over outer walls and `overhang_quartile`-marked points; segment splitting at the configured length with the trivial floor; slope `0` master gate so defaults are byte-identical, AC-2 pins it). Canonical scalarity IS held (all three scalar in `GCodeConfig` — no ticket-125 vector arm, unlike packets 276/277/279–289); bounds enforcement DEV-182(a); always-on markers DEV-182(b); IR-native port DEV-182(c); ADR-0062-conformant (speed-side). No deps (arc fitting is 284's scope, tooltip-only; spiral-279 position borrowed, shape not). Packet number `289` → `290` derived from disk; DEV-182 first collision-free (LOG max 171, drafts 172–181). 04 tier rows corrected (estimator.rs → post-loop smoothing stage) + 05 P57 annotated (3-in at 290); no queue-count change; no new fog, nothing out of scope.

  - [65 — Author packet P58 — Speed / Initial layer speed — emitter](issues/65-author-packet-p58-speed-initial-layer-speed-emitter.md) — **authored as packet 291** (`docs/spec_packets/orca-feature-gaps_37_slow-down-layers-initial-layer-speed/`, `draft`), preflight **PASS** (S0–S8 clean; S2's one `DEV-183` hit re-verified as the packet's own files, absent from the log). Tier B held, owner stands but the seam corrected (feedrate.rs is the speed table only — the arm is a per-entity blend in emit.rs over that table), membership held 1-in with **no code change**: the key is live in canonical and zero-occurrence here, so the packet declares it scalar-global (coInt scalar — canonical scalarity IS held, no ticket-125 vector arm, unlike packets 276/277/279–289) and builds the layer-gated `lerp(first, role, layer / N)` blend at the per-point `F` emission site over the live `FeedrateConfig` first-layer speeds (`run.rs` wiring — no new speed plumbing). Defaults ARE identity (`0`/`1` inert by the `> 1` gate, AC-2 pins both). No `u32` runtime bound exists to build (post-extraction values admit no representable violation — AC-N1 pins the `TypeMismatch` contract; the negative-`Int` wrap is shared pre-existing extractor context, DEV-183(a)); bottom/skirt/brim held flat as deliberate port divergences DEV-183(b) (canonical's `erBottomSurface` flatness falls out of the never-slow guard while this port's PnP-only `bottom_surface_speed` needs the explicit skip; no `erBrim` arm at the borrowed site so both hold flat); `#if 0` over-raft arm not borrowed, raft offset a comment (DEV-183(c)). Packet number `290` → `291` derived from disk; DEV-183 first collision-free (LOG max 171, drafts 172–182). 04 tier row corrected (feedrate.rs → per-entity blend in emit.rs) + 05 P58 annotated (1-in at 291); no queue-count change; no new fog, nothing out of scope.

  - [66 — Author packet P59 — Speed / Jerk (XY) — emitter](issues/66-author-packet-p59-speed-jerk-xy-emitter.md) — **authored as packet 292** (`docs/spec_packets/orca-feature-gaps_38_speed-jerk-xy-emitter/`, `draft`), preflight **PASS** (S0–S8 clean; S2's one `DEV-184` hit re-verified as the packet's own files, absent from the log). Tier B held, owner stands but the seam corrected (estimator.rs does time-math only — the stage is a per-entity jerk-selection stage in emit.rs reusing the existing `set_jerk_xy` / Marlin2-only `set_junction_deviation` arms), membership held 8-in with **no code change**: all eight live in canonical and zero-occurrence here — the two flavor builders exist unwired, `emit_gcode` emits no jerk command — so the packet declares all eight scalar-global and builds the per-entity selection (canonical precedence first-layer → outer → inner → top-surface → infill → default, `> 0` fallthrough, `default_jerk > 0` master gate; flat `travel_jerk` on every layer; first-layer `M205 J` under the Marlin2-only flavor gate; per-stream print/travel/JD change-dedup, 289 shape not a shared helper; no `M566` — no builder exists) rendered through the existing flavor arms, never forked. Scalar-global is a recorded simplification DEV-184(b) (canonical declares all eight per-nozzle vectors; model stays with ticket 125 — unlike packets 290/291); bounds enforcement DEV-184(a) (incl. the JD `max 0.3`); stateless restore + Marlin2-only JD DEV-184(c); named travel/Calib/`initial_layer_travel_jerk` non-borrows DEV-184(d). Defaults ARE identity — default stream emits no jerk line at all (intended, AC-2 pins it — the inverse of packet 289's emitting default). Stream position follows draft 281's envelope (FORWARD-DEP); 289 is position-adjacent only (no shared helper, no dep). Packet number `291` → `292` derived from disk; DEV-184 first collision-free (LOG max 171, drafts 172–183). 04 tier rows corrected (estimator.rs → per-entity selection stage in emit.rs) + 05 P59 annotated (8-in at 292); no queue-count change; no new fog, nothing out of scope.

  - [67 — Author packet P60 — Speed / Other layers speed — emitter](issues/67-author-packet-p60-speed-other-layers-speed-emitter.md) — **authored as packet 293** (`docs/spec_packets/orca-feature-gaps_39_speed-other-layers-emitter/`, `draft`), preflight **PASS** (S0–S8 clean; S2's one `DEV-185` hit re-verified as the packet's own files, absent from the log). Tier B held, owner stands with no seam correction, membership held 2-in with **no code change**: both keys live in canonical and zero-occurrence as behaviour here (`small_perimeter_speed` nowhere under `crates/`/`modules/`/`xtask/` outside map prose; `internal_solid_infill_speed` parse-only dead in `rectilinear-infill` while `resolve_feedrate` maps `InternalSolidInfill` to sparse) — so the packet declares internal-solid scalar-global (one `SPEED_KEYS` row + `ResolvedConfig` twin with `to_config_map` arm) and the small-perimeter pair (`ResolvedFloatOrPercent 50%`-over-outer + host `small_perimeter_threshold` twin) and builds the one-line reseat plus the loop-length gate at the per-entity `F` site wrapping 291's blend (threshold `> 0` + `is_loop()` + `is_closed()` + `length <= threshold * 2 * PI`, three value arms auto/absolute/percent, wall-loops-only). Scalar-global is a recorded simplification DEV-185(b) (both canonical per-nozzle vectors; model stays with ticket 125 — unlike packet 291); bounds enforcement DEV-185(a); host/module threshold twins deliberately separate + dead-tuple + `-1`-entry + guard/support-sibling non-borrows DEV-185(c). Defaults ARE near-identity — F stream byte-identical (100 == shadowed sparse 100; threshold 0 silences the gate), CONFIG_BLOCK +1 twin line (AC-2 pins both halves). No deps (291 is anchor-awareness, 289 position-adjacent only). Packet number `292` → `293` derived from disk; DEV-185 first collision-free (LOG max 171, drafts 172–184). 04 tier rows narrowed (feedrate.rs → reseat + gate in emit.rs) + 05 P60 annotated (2-in at 293); no queue-count change; no new fog, nothing out of scope.

  - [68 — Author packet P61 — Support / Support ironing — emitter](issues/68-author-packet-p61-support-support-ironing-emitter.md) — **no new packet: folded into draft packet 253** (ticket-35 precedent). Claim-time re-sizing: the tier-table `crates/slicer-gcode` owner was wrong — canonical's only two reads are `GCode::_do_export` header/footer (`if (support_air_filtration)` wrapping both `M106 P3` writes), so the real owner is `machine-gcode-emit`, where draft packet 253 already builds that emission; the gate wraps both emissions (load-bearing order). Packet 253 gains one declaration (AC-1b 19→20, bool `true`), one AC-8 `false`-silences-both arm, and one negative (AC-N1b); no packet number taken, no queue-count change; 253's preflight must re-run before it activates.

  - [69 — Author packet P62 — Cooling / Notes — tool-ordering](issues/69-author-packet-p62-cooling-notes-tool-ordering.md) — **re-sized at claim time: not authorable now, re-filed, no packet, no code change** (the ticket-28/39 shape). `max_layer_height` is live in canonical (`coFloats` vector, `0` = auto → `0.75 × nozzle_diameter[i]`, `ToolOrdering.cpp::calc_max_layer_height` + `Slicing.cpp::max_layer_height_from_nozzle` + `SlicingParameters::create_from_config`) but every consumer rides a missing subsystem: tower partitions need ticket 122's body (purge-only tower today; sequences after, not folded in — not a census key), skirt intermediate marking needs a z-gap skirt the port lacks (first-N-layers by count), the slicing envelope needs a variable profile the uniform planner lacks (canonical's own adaptive switch is commented out), and `Print.cpp::object_skirt_offset` is a named non-borrow (ticket-32 finding; live caller is ticket 124's validator). No per-extruder vector model (`nozzle_diameter` is an `extensions` scalar). **Re-filed as [141](issues/141-author-packet-p62-max-layer-height-tool-ordering-refiled.md), blocked on 122 + 125.** 04/05 rows annotated; no queue-count change. Also corrected the map Notes' oracle path: `ToolOrdering.cpp` lives under `src/libslic3r/GCode/`, not `src/libslic3r/`.

  - [70 — Author packet P63 — Extruder / Nozzle / Extruder geometry / mapping — tool-ordering](issues/70-author-packet-p63-extruder-nozzle-extruder-geometry-mapping-tool-ordering.md) — **re-sized at claim time: not authorable now, re-filed, no packet, no code change** (the ticket-28/39 shape). `extruder_ams_count` is a machine-inventory `coStrings` key (per-extruder `"<slots>#<count>"` tokens, default `{}`) whose live reads all sit in `ToolOrdering.cpp::build_filament_group_context` (group-slot capacity via `FilamentGroupUtils::calc_max_group_size` + machine filament inventory, `has_filament_switcher` override) feeding the absent `FilamentGroup.cpp` grouping scorer — the same subject as ticket 136's `master_extruder_id`; the `Print.cpp` gate entry is invalidation bookkeeping and `PrintApply`/`PresetBundle` are GUI/preset plumbing. Zero tree occurrences, no per-extruder vector model. **Re-filed as [142](issues/142-author-packet-p63-extruder-ams-count-refiled.md), blocked on 06 + 125** (fold candidate with 136 at claim time). 04/05 rows annotated; no queue-count change.

  - [71 — Author packet P64 — Extruder / Nozzle / Nozzle — tool-ordering](issues/71-author-packet-p64-extruder-nozzle-nozzle-tool-ordering.md) — **re-sized at claim time: not authorable now, re-filed, no packet, no code change** (the ticket-28/39 shape). `nozzle_volume_type` is a per-extruder `coEnums` machine-inventory key (default `nvtStandard`) whose live slicing reads all sit in the absent multi-nozzle grouping subject — `ToolOrdering.cpp::build_nozzle_groups` / `build_default_nozzle_list` nozzle-list builds plus the `add_volume_type_limits` unprintable-volume marking — feeding the same absent `FilamentGroup.cpp` scorer as tickets 136/142 (legacy migration spelling, `is_using_different_extruders` dirty-check, `update_values_to_printer_extruders` preset reshaping, `GCode.cpp` placeholder publication, gcode.3mf serialization, and `bbs_3mf.cpp` project IO are named non-borrows). Zero tree occurrences, no grouping engine, no per-extruder vector model. **Re-filed as [143](issues/143-author-packet-p64-nozzle-volume-type-tool-ordering-refiled.md), blocked on 06 + 125** (fold candidate with 136/142 at claim time; sibling `default_nozzle_volume_type` ruled out of scope by ticket 89/P82 — preset-management). 04/05 rows annotated; 136 carries the second fold pointer; no queue-count change.

  - [72 — Author packet P65 — Multimaterial / Flush options — tool-ordering](issues/72-author-packet-p65-multimaterial-flush-options-tool-ordering.md) — **authored as packet 294** (`docs/spec_packets/orca-feature-gaps_40_flush-into-purge-reuse-wipe-tower/`, `draft`), preflight **PASS** (S0–S8 clean; S2's one `DEV-186` hit re-verified as the packet's own files, absent from the log; S5/S6 verified against the tree with shape notes). Tier B held, owner stands but corrected (`tool-ordering` → `wipe-tower` — ordering ignores config and owns sequence only; the purge decision point is wipe-tower's; ticket-27/39/40 precedent), membership held 3-in with **no code change**: all three live in canonical and zero-occurrence here (no tree read, no padding twin, no prior packet) — so the packet declares all three scalar-global bools on `wipe-tower.toml` (canonical defaults `false`/`false`/`true`) and builds the per-toolchange wiping-volume subtraction in the depth path behind the grab-length clamp (bed-bounds follows via the same helper). Canonical per-object shape NOT held (DEV-186(a) scalar-global; object-config axis is the named future, explicitly not ticket 125); filament-assignment vetoes named non-borrow (DEV-186(b)); bridge roles never count (DEV-186(c)); order untouched (DEV-186(d)). No `ResolvedConfig`/host-keys/CONFIG_BLOCK change (honest absence, AC-N1). Packet number `293` → `294` derived from disk; DEV-186 first collision-free (LOG max 171, drafts 172–185). 04 tier rows corrected (owner + packet pointer) + 05 P65 annotated (3-in at 294); no queue-count change; no new fog, nothing out of scope.

  - [73 — Author packet P66 — Quality / Layer height — tool-ordering](issues/73-author-packet-p66-quality-layer-height-tool-ordering.md) — **authored as packet 295** (`docs/spec_packets/orca-feature-gaps_41_print-sequence-tool-ordering/`, `draft`), preflight **PASS** (S0–S8 clean after one S8 round). Tier B held, membership held 3-in with **no code change**: all three live in canonical (`PrintConfig.cpp` two `coInts` + one `coInt`; `ToolOrdering.cpp` first-layer sort + range records) and zero-occurrence here; owner corrected `tool-ordering` → `crates/slicer-gcode` emission stage (no `ToolOrdering` module exists; ticket-27/39/40 precedent). Scalar-global is parity (global lists, not 125's axis); `float-list` spelling DEV-187(a); grouping ranges DEV-187(b); area-ordered base DEV-187(c); bounds enforcement DEV-187(d). S8 fix: locked entities pinned at authored positions (first draft's "locks keep order by construction" contradicted ADR-0062's atomic-block clause), AC-6 covers it. Packet number `294` → `295` derived from disk; DEV-187 first collision-free (LOG max 171, drafts 172–186). 04 tier rows corrected + 05 P66 annotated (3-in at 295); no queue-count change; no new fog, nothing out of scope.

  - [74 — Author packet P67 — Support / Support filament — tool-ordering](issues/74-author-packet-p67-support-support-filament-tool-ordering.md) — **closed by direct implementation, no packet.** Re-sized at claim time: the tier-table `tool-ordering` owner was wrong (no ToolOrdering module exists); canonical fallback maps to the ticket-38 SupportToolSelection runtime seam. SupportToolSelection gains the canonical coBool default-true flag; colliding explicit body advances to the smallest non-interface tool, default profiles unchanged, wiping arm named non-borrow. Tests: parse-unit + parse-to-assemble at non-default false. Gates green; guests STALE pre-existing outside closure. 04/05 annotated; no count change; no new fog.

  - [75 — Author packet P68 — Cooling / Notes — layer-planner](issues/75-author-packet-p68-cooling-notes-layer-planner.md) — **re-sized at claim time: not authorable now, re-filed, no packet, no code change** (the ticket-28/39 shape — the max-side sibling of ticket 69/141, minus the tower consumer). `min_layer_height` is live in canonical (per-nozzle `coFloats`, default `{0.07}`) but its only live consumer is the variable-layer-height envelope + adaptive profile clamp (`Slicing.cpp::min_layer_height_from_nozzle` + `SlicingParameters::create_from_config`); the `GCode.cpp` read is commented out and the `Print.cpp` entry is invalidation bookkeeping. Zero tree occurrences (the one in-tree spelling is a plan-derived local, not the key); the port's planner is uniform-only with no per-extruder vector model, so a packet today would be 100% declaration-only (rule 1). **Re-filed as [144](issues/144-author-packet-p68-min-layer-height-refiled.md), blocked on 06 + 125** — kept separate from 141 (fold candidate at claim time) so it is not over-blocked behind 141's tower-body gate. 04/05 rows annotated; no queue-count change; no new fog, nothing out of scope.

  - [76 — Author packet P69 — Others / Special mode — layer-planner](issues/76-author-packet-p69-others-special-mode-layer-planner.md) — **split at claim time: `print_sequence` folded into ticket 124, `slicing_mode` authored as packet 296** (human-grilled Q1–Q2; no code change). `print_sequence` passes rule 3 (live in `Print.cpp`/`GCode.cpp`/`ToolOrdering.cpp`/`Brim.cpp`) but its only slicing meaning rides the sequential validator this port lacks — folds to 124, which already lists it. `slicing_mode` passes rule 3 (live in `PrintObjectSlice.cpp` switch → `MeshSlicingParams` fill rule) and is zero-occurrence here; owner corrected `layer-planner` → slicer-core prepass (no slicing behaviour in the layer-planner module — ticket-27 hazard; the union site is `slice_mesh_ex` fed by `execute_prepass_slice_single_layer_impl` via region-map `config_for`, the `slice_closing_radius` precedent). Packet `docs/spec_packets/orca-feature-gaps_42_slicing-mode-prepass/` authored as `draft`, preflight **PASS** (S0–S8 clean operator-verified; DEV-188 first collision-free). One key in, none shed; per-object shape held via the existing overlay (not ticket 125's axis); Regular-as-EvenOdd simplification DEV-188(a); strict rejection DEV-188(b); CONFIG_BLOCK honest absence (rides 132). 04/05 annotations ride the packet's Step 4; no queue-count change; no new fog, nothing out of scope.

  - [77 — Author packet P70 — Quality / Precision — layer-planner](issues/77-author-packet-p70-quality-precision-layer-planner.md) — **re-sized at claim time: not authorable now, re-filed, no packet, no code change** (the ticket-28/39 shape). `precise_z_height` is live in canonical (`PrintObjectConfig` coBool, default false; `Slicing.cpp::generate_object_layers` + `adjust_layer_series_to_align_object_height` last-5-layer redistribution clamped to the min/max envelope, called from `PrintObjectSlice.cpp`) and zero-occurrence here; the tier-table `layer-planner` owner stands (`layer-planner-default`'s `generate_object_layers` is the direct analog — no ticket-27 hazard). **User ruling (grilled Q1): re-file behind 141 + 144** rather than author now with a substitute clamp, since the clamp bounds are the feature's core semantic. Named non-borrows: the `Print.cpp` reslice-invalidation entry and the prime-tower warning (tower stub, ticket 122 owns). Per-object shape rides the existing overlay (packet-296 precedent), not ticket 125's axis. **Re-filed as [145](issues/145-author-packet-p70-precise-z-height-refiled.md), blocked on 141 + 144.** 04/05 rows annotated; no queue-count change; no new fog, nothing out of scope.
  - [78 — Author packet P71 — Quality / Overhangs — slice-prepass](issues/78-author-packet-p71-quality-overhangs-slice-prepass.md) — **Tier B held, owner confirmed, packet authored, no re-file.** All three keys live in canonical under one consumer, `PrintObject::apply_conical_overhang` (`PrintObjectSlice.cpp`, from `PrintObject::slice`): bool gate (default `false`), angle slope (default `55.0`, `== 90.0` early-return, `tan(angle) * layer_height` offset), hole-size guard (default `0.0` mm², small-covered-hole cut from the upper layer); zero-occurrence in this tree (20 doc-only hits, 0 code hits; the neighbour `OverhangAnnotation` stage only classifies). Owner corrected to this tree's host-prepass seam (kernel beside `overhang_annotation`, producer beside its sibling, between `Slice` and `OverhangAnnotation`, `replace_slice_ir` precedent — no ticket-27 hazard). Packet `docs/spec_packets/orca-feature-gaps_43_conical-overhang-slice-prepass/` authored (`draft`), **preflight PASS** (S0–S8, all tree-verified): 3 `ResolvedConfig` fields at canonical defaults, per-object via existing overlay (not ticket 125's axis), rule 4 does not fire, no range validation (GUI hints — no deviation), CONFIG_BLOCK side-effect only (bool spelling rides 132), zero declaration-only keys, no new deviations/ADRs/schema bump. 04/05 linkage is the implementer's Step 6; no queue-count change; no new fog, nothing out of scope.
  - [79 — Author packet P72 — Support / Tree supports — tree-support](issues/79-author-packet-p72-support-tree-supports-tree-support.md) — **Tier B held, owners confirmed, packet authored, no re-file.** All eight keys live in canonical and are zero-occurrence as behaviour here: the six organic params are read only by the unimplemented organic engine (`TreeSupportCommon.hpp` settings constructor; tip also by `TreeSupport3D.cpp` area generation), the two brim keys by the classic `TreeSupport::draw_circles` brim path this port never built (renderer emits no brim loops). Packet `docs/spec_packets/orca-feature-gaps_44_organic-tree-support-keys/` authored (`draft`), **preflight PASS** (S0–S8, all tree-verified): organic set resolves into the planner's effective fields behind the explicit-organic gate, brim stage in the renderer on the same gate (renderer newly declares `support_style` for the whitelist), classic styles byte-identical; three divergences in new **DEV-189** (params drive the substituted Strong engine; gate is explicit-organic only; `Print.cpp` validations ride 124); canonical scalarity held (no ticket-125 arm); no range rejection (saturate); no padding edits; rule 4 does not fire. 05 P72 annotated (8-in at 298); no queue-count change; no new fog, nothing out of scope.
  - [80 — Author packet P73 — Strength / Advanced (Strength) — object-level planning](issues/80-author-packet-p73-strength-advanced-strength-object-level-planning.md) — **Tier B held, owner confirmed but narrowed to the prepass seam, packet authored, no re-file.** All four keys live in canonical (`PrintObject.cpp::discover_vertical_shells` / `discover_horizontal_shells` / `combine_infill`; `check_layer_id_pattern` in `utils.cpp`) and are zero-occurrence as behaviour here (no live decision point, no draft packet owns the decision); the owner is a seam, not a module — the host prepass `commit_shell_classification_builtin` plus the rectilinear sparse emitter (ticket-36 precedent). Packet `docs/spec_packets/orca-feature-gaps_45_object-level-shell-infill-planning/` authored (`draft`), **preflight PASS** (S0–S8, all tree-verified; one S5 FAIL corrected — `ResolvedFloatOrPercent::get_abs_value` is fictional, the real resolver is `ConfigView::get_abs_value`; DEV-190 verified next-free; no hardcoded SemVer; ADR-0062/0063 conformance, not amendment): mode key drives a strict-parsed vertical-shell prepass stage (canonical default `ensure_all` — **one intended default output change**, AC-2 pins `none` as baseline), `extra_solid_infills` drives a `check_layer_id_pattern` port, the combination pair drives a sparse-grouping stage whose summed height rides a net-new `SlicedRegion.combined_infill_height` field + view accessor + one WIT line to the rectilinear sparse arm (walls keep original height); canonical scalarity held (no ticket-125 arm); no range rejection (ticket-113 rule; strict-parse mode rejection only, AC-N1); locked-path conformance pinned (AC-N2); CONFIG_BLOCK honest absence (rides 132); rule 4 does not fire. Three divergences in new **DEV-190** (no `stInternalVoid` tri-typing; `interface_shells` gate is P76's non-borrow; `Print.cpp` reslice-invalidation rides 124). No code change; no queue-count change; no new fog, nothing out of scope.
  - [81 — Author packet P74 — Strength / Top/bottom shells — object-level planning](issues/81-author-packet-p74-strength-top-bottom-shells-object-level-planning.md) — **Tier B held, owner confirmed but narrowed to the prepass seam, packet authored, no re-file.** Both keys live in canonical (`PrintObject.cpp::discover_horizontal_shells` top/bottom projection loops — count floor plus `||` thickness arms with the `EPSILON` margin; `PrintConfig.cpp` coFloat top `0.6` / bottom `0.0`) and are zero-occurrence as behaviour here (no live decision point — `resolve_shell_counts` reads only the count keys — no draft packet owns the decision; the `shell_thickness` hits in 299 are P73's `ensure_vertical_shell_thickness` mode, a different decision); the owner is a seam, not a module — the Pass-2 shadow walks fed by `resolve_shell_counts`' `config_for` reads (ticket-36 precedent). Packet `docs/spec_packets/orca-feature-gaps_46_top-bottom-shell-thickness/` authored (`draft`), **preflight PASS** (S0–S8, all tree-verified; DEV-191 verified next-free; no schema bump — no IR/WIT change; ADR-0062/0063 conformance, not amendment): thickness pair extends the count pair's walks with the canonical `||` arm (`0` = disabled = pre-packet shape); defaults ARE identity (AC-3 pins the flat fixture byte-identical — the inverse of 299's emitting default); canonical scalarity held (no ticket-125 arm); no range rejection (ticket-113 rule; negatives saturate); locked-path conformance pinned (AC-N1); CONFIG_BLOCK honest absence (rides 132); rule 4 does not fire. Three divergences in new **DEV-191** (infill-scatter non-borrow; spiral-gate non-borrow; reslice-invalidation rides 124). No code change; no queue-count change; no new fog, nothing out of scope.
  - [82 — Author packet P75 — Quality / Bridging — bridge-over-infill](issues/82-author-packet-p75-quality-bridging-bridge-over-infill.md) — **closed without a packet and without a code change: all three keys already live** (the ticket-57 shape). The feature landed off-map as bridge-parity packets 233/234/234a (`implemented`); the decision points are the host seam — prepass `gate_internal_bridge_sites` qualification + `InfillPostProcess` anchored construction — not a guest module. `dont_filter_internal_bridges` (bool `false` = canonical `ibfDisabled`) drives the 3/1 multiplier + partial-gate bypass; `internal_bridge_angle` (0.0 = automatic, [0,180]) drives the `determine_bridging_angle` override arm; `enable_extra_bridge_layer` (bool `false` = `eblDisabled`) drives the carrier-free duplicate pass. No packet number consumed; 04/05 rows annotated; no queue-count change.
  - [83 — Author packet P76 — Multimaterial / Multimaterial advanced — classic-perimeters](issues/83-author-packet-p76-multimaterial-multimaterial-advanced-classic-perimeters.md) — **Tier B held, owner confirmed but narrowed to the prepass seam, packet authored, no re-file.** The key lives in canonical's slicing pipeline (`PrintObject.cpp::detect_surfaces_type` same-region-vs-collective upper/lower arms plus the extra non-bridging bottom; `PrintConfig.cpp` coBool default `false`, print-object scope) and is zero-occurrence as behaviour here (the one `crates/` hit is the `ORCA_CONFIG_PADDING` spelling twin, rule 2 not evidence; no draft packet owns the decision — the 299/300 mentions are P76's handoff non-borrows); the owner is a seam, not a module — the Pass-1 neighbour-source gate fed by a `resolve_shell_counts`-pattern resolver read (ticket-36 precedent). Packet `docs/spec_packets/orca-feature-gaps_47_interface-shells-classic-perimeters/` authored (`draft`), **preflight PASS** (S0–S8, all tree-verified; DEV-192 verified next-free; no schema bump — no IR/WIT change; ADR-0062/0063 conformance, not amendment): the flag switches the neighbour source between same-timeline polys (`true` = self-standing, pre-packet shape) and the collective all-timelines union (`false` = canonical default); defaults ARE identity on single-body prints (AC-4 pins the one-timeline fixture byte-identical — inverse of 299's emitting default); canonical scalarity held (no ticket-125 arm); no range rejection (ticket-113 rule); locked-path conformance pinned (AC-N1); padding twin untouched, shadowed via the `to_config_map` arm (284–286 precedent, spellings ride 132); rule 4 does not fire. Four divergences in new **DEV-192** (spiral-conjunct + vertical-merge + perimeter-mask + reslice non-borrows). No code change; no queue-count change; no new fog, nothing out of scope.
  - [84 — Author packet P77 — Quality / Bridging — classic-perimeters](issues/84-author-packet-p77-quality-bridging-classic-perimeters.md) — **Tier B held, owner confirmed but narrowed to the prepass seam, packet authored, no re-file.** Both keys live in canonical's slicing pipeline (`PrintConfig.cpp` coFloat `bridge_angle` default `0` min 0 max 180 + coEnum `counterbore_hole_bridging` default `chbNone` spellings `none`/`partiallybridge`/`sacrificiallayer`; readers in `LayerRegion.cpp::process_external_surfaces` top + bottom custom-angle arms, `PerimeterGenerator.cpp::process_no_bridge` island separation + coverage + filled-vs-partial handling, `Layer.cpp` extra-fill recovery, `PrintObject.cpp` slice-union) and are zero-occurrence as behaviour here (the `bridge_angle` substring hits are all `internal_bridge_angle`; zero `counterbore` code hits); the owner is a seam, not a module — the host prepass `commit_shell_classification_builtin` (ticket-36 precedent). Packet `docs/spec_packets/orca-feature-gaps_48_bridge-angle-counterbore-classic-perimeters/` authored (`draft`), **preflight PASS** (S0–S8, all tree-verified; DEV-193 verified next-free; no schema bump — no IR/WIT change; ADR-0061/0062/0063 conformance, not amendment): `bridge_angle > 0` overwrites the detected external orientation verbatim (the live `internal_bridge_angle` arm's exact semantics; `0` = automatic = pre-packet shape) and the counterbore stage authors hole-bearing unsupported spans into `bridge_areas` (whole spans in `filled`, rims only in `partial`, `none` = pre-packet shape); defaults ARE identity (AC-5 pins both keys unset vs at-defaults byte-identical); unknown enum spellings fall back to `none` (the `flat_bridge_closing_join` precedent); neither key has a padding twin (honest absence, rides 132); rule 4 does not fire. Four divergences in new **DEV-193** (relative-angle + align-offset + slice-union + reslice non-borrows). No code change; no queue-count change; no new fog, nothing out of scope.
  - [85 — Author packet P78 — Filament / Bed temperature — print-orchestration](issues/85-author-packet-p78-filament-bed-temperature-print-orchestration.md) — **re-sized at claim time: not authorable now, folded into ticket 138, no packet, no code change** (the ticket-28/39/45 shape). `support_multi_bed_types` passes rule 3 (live: `PrintConfig.cpp` coBool default `false`; `Print::validate`'s filament-vs-plate arm, gated `is_BBL_printer() || support_multi_bed_types`) and is zero-occurrence in-tree — but it is a *gate over an absent selection domain* (`get_bed_temp_key(curr_bed_type)` vector lookup over six Tier D plate pairs), so Tier B does not hold standalone; a packet would be declaration-only (rule 1). Folded into 138 (now P38+P78, 3 keys, still blocked on 125); 04/05 rows annotated. No queue-count change.
  - [86 — Author packet P79 — Printer / Machine / Print volume — print-orchestration](issues/86-author-packet-p79-printer-machine-print-volume-print-orchestration.md) — **P79 dissolved; all three clearance keys folded into ticket 124, no packet, no code change** (the ticket-32 note's instruction, confirmed — no "why not"). All three pass rule 3 (live in `Print::sequential_print_clearance_valid`, `Print.cpp`; canonical defaults rod 40 / lid 120 / radius 40, min 0) and are zero-occurrence in-tree — but their only slicing meaning is the sequential validator this port lacks, which 124 already owns (mode + `nozzle_height` via ticket 32); a standalone packet would be declaration-only (rule 1). The TimelapsePosPicker rod/radius reads are a separable non-borrow (traditional-timelapse park positioning; no picker seam in this tree — not folded, not queue work). Adjacent finding for 124's authoring: `extruder_clearance_max_radius` is a legacy alias for the radius. 04/05 rows annotated. No queue-count change.
  - [87 — Author packet P80 — Quality / Walls and surfaces — print-orchestration](issues/87-author-packet-p80-quality-walls-and-surfaces-print-orchestration.md) — **P80 dissolved; the single key folded into ticket 124, no packet, no code change** (the ticket-32 note's instruction shape, confirmed — no "why not"). `extruder` passes rule 3 (live: `PrintConfig.cpp` coInt `0 = inherit`; `apply_to_print_region_config` + `normalize_fdm`, `PrintObject.cpp`) and is zero-occurrence as behaviour in-tree — but it only assigns objects/volumes to tools and fans out onto the six `*_filament_id` selectors ticket 46 already resolves at runtime, so a standalone packet would be declaration-only (rule 1). Ticket 124 (not 125) carries it — 125 rules the axis, 124's sequential-printing feature consumes the per-object identity. 04/05 rows annotated; 124's carried-keys list extended. No queue-count change.
  - [88 — Author packet P81 — Extruder / Nozzle / Extruder geometry / mapping — config-resolution](issues/88-author-packet-p81-extruder-nozzle-extruder-geometry-mapping-config-resolution.md) — **re-sized at claim time: not authorable now, all five re-filed, no packet, no code change** (the ticket-28/39 shape). All five pass rule 3 (live: per-extruder `extruder_variant_list` in `support_different_extruders` + `get_index_for_extruder`; per-filament-variant pair in `Print::get_filament_config_indx` / `update_filament_self_index_cache` / `get_filament_unprintable_flow`; per-process-variant pair in `Print::get_nozzle_config_index` — all `Print.cpp` / `PrintConfig.cpp`) and are zero-occurrence in-tree — but every live consumer resolves a vector slot onto a printer inventory this port lacks (no per-extruder machine model, no grouping engine, no variant index maps), so a packet would be declaration-only (rule 1). **Re-filed as [146](issues/146-author-packet-p81-variant-identity-refiled.md), blocked on 125** (fold candidates 136/142/143 at claim time). 04/05 rows annotated; no queue-count change.
  - [89 — Author packet P82 — Extruder / Nozzle / Nozzle — config-resolution](issues/89-author-packet-p82-extruder-nozzle-nozzle-config-resolution.md) — **closed as out of scope, no packet, no code change** (the ticket-04/12 `brim_ears` precedent under rule 3, applied to the key not a feature). `default_nozzle_volume_type` is the printer-profile side of the default/current nozzle-volume pair; every canonical read is `PresetBundle` seeding / GUI-plate volume-map composition (`load_selections`, `reset_default_nozzle_volume_type`, `get_default_nozzle_volume_types_for_filaments`), zero slicing-pipeline decision points — the `default_bed_type` / `default_filament_profile` preset-management class. 04 row re-tiered B → X, 05 P82 dissolved with no re-file; queue target **410 → 409**.
  - [90 — Author packet P83 — Multimaterial / Filament for Features — config-resolution](issues/90-author-packet-p83-multimaterial-filament-for-features-config-resolution.md) — **re-sized at claim time: not authorable now, both keys re-filed, no packet, no code change** (the ticket-28/39 shape). Both pass rule 3 (live: `filament_map` is the grouping engine's manual input *and* its auto-mode write-back output — `Extruder::extruder_id`, `Print::get_extruder_id`, the `fmmManual` / `fmmNozzleManual` direct wraps + multi-nozzle verification throw in `ToolOrdering::get_recommended_filament_maps`; `filament_map_mode` is the dispatch over those arms — `get_filament_map_mode` / `is_dynamic_group_reorder`, the static/dynamic branch, the `map_mode < fmmManual` write-back gate; `coInts {1}` / `coEnum` default `fmmAutoForFlush`) and are zero-occurrence in-tree — but every live consumer resolves a filament slot onto a per-extruder / nozzle inventory this port lacks (scalar `nozzle_diameter`, no nozzle list, no grouping scorer, no result table), so a packet would be declaration-only (rule 1). **Re-filed as [147](issues/147-author-packet-p83-filament-map-refiled.md), blocked on 125** (fold candidates 136/142/143/146 at claim time; 124 adjacent, not folded). 04/05 rows annotated; no queue-count change.

  - [91 — Author packet P84 — Others / G-code output — host-export](issues/91-author-packet-p84-others-g-code-output-host-export.md) — **closed by direct implementation, no packet** (the "Author packet" title is a rotted ledger fact; re-sized at claim time). `gcode_add_line_number` (`coBool` default `0`) is **in scope** under rule 3: its only behavioural canonical read is the export-time post-processor `gcode_add_line_number` (`PostProcessor.cpp`, called from `BackgroundSlicingProcess.cpp`) — live behaviour, not a tooltip / preset / IGNORE read site — and ticket 04's `host export orchestration` (`crates/slicer-runtime`) owner stands. Landed as a `[host_runtime]` key read at the export seam and applied as the last export step to `SliceOutcome::gcode_text`: every line of the whole artifact prefixed `N<line> ` from 1, newline-terminated; default `false` = byte-identical output. Host config schema + doc 15 updated (55 → 56 host keys). Three tests (helper unit, doc-lock, real-slice e2e). Two observations recorded, neither created here: enabling the key adds its CONFIG_BLOCK line (extensions bucket) and displaces one count-bounded padding row (block held at the ≥96 floor), and `build-guests --check` carries a **pre-existing** 5-crate guest-lock divergence at HEAD (reproduces with these changes stashed). No packet number, no queue-count change.

  - [92 — Author packet P85 — Others / Post-processing Scripts — host-export](issues/92-author-packet-p85-others-post-processing-scripts-host-export.md)
    — **closed by direct implementation, no packet** — the second host-export key in a
    row, at the seam ticket 91 built. `post_process` is a `[host_runtime]`
    `string-list` key read from the CLI/JSON config source; the configured commands
    run on the sibling `<output>.pp` working copy (canonical's own File-host name) and
    the rewritten text is folded back into `SliceOutcome::gcode_text`, with
    `gcode_add_line_number` applied afterwards — canonical's order in
    `BackgroundSlicingProcess::finalize_gcode` (scripts, then numbering), which is why
    this ticket had to compose the two keys rather than bolt the scripts on after the
    numbering. Empty default = byte-identical output; a run with no output file
    (stdout) fails loudly instead of skipping configured scripts. **Deliberate
    divergence: a `post_process` carried in *model* metadata (a 3MF's
    `project_settings.config`) is refused with a warning** — canonical would run it,
    which lets a downloaded model execute arbitrary host commands; only an explicit
    `--config` value is honoured. Filed as **DEV-206** with the three unported
    mechanism clauses (`SLIC3R_<KEY>` environment export, `.output_name` rename
    sidecar + `slicing_pipeline_plugin` step, canonical's Windows
    `CommandLineToArgvW`/`CreateProcess` launch semantics). The tier table's owner
    column held (host export orchestration) — no ticket-27 correction needed. No packet
    number, no queue-count change. 04 and 05 rows annotate the direct landing; **P86
    (ticket 93) is the queue head — the first Tier-C (new-module) packet.**
  - [93 — Author packet P86 — Quality / Precision — new: elefant-foot](issues/93-author-packet-p86-quality-precision-new-elefant-foot.md) — **Tier C held, owner confirmed and sharpened, packet authored, no re-file.** Both keys live in canonical under one primary consumer, `PrintObject::slice_volumes` (`PrintObjectSlice.cpp`): `raft_layers == 0` gate, `layer_id < layers` guard, `elfoot = efc - (efc / layers) * layer_id` taper, feeding the **width-limited variable inward offset** `elephant_foot_compensation` (`ElephantFootCompensation.cpp`) — not a uniform offset; it throttles the shrink where the contour is narrower than `min_contour_width` so thin features survive. Defaults coFloat `0.`/min `0` and coInt `1`/min `1`. Zero-occurrence here (sole hit is the `ORCA_CONFIG_PADDING` twin, rule 2 not evidence). Owner `new elefant-foot module` **confirmed** and sharpened to stage **`Layer::SlicePostProcess`** — which exists in `STAGE_ORDER`, merges into committed `SliceIR`, and **carries zero production modules today**; `elefant-foot` is its first occupant, with the ungated kernel beside `bridge_over_infill` in `slicer-core::algos` (the `gyroid-infill` guest-links-slicer-core precedent). Deliberately **not** packet 297's host-prepass shape: 297 needed the layer above, this reads only the layer's own footprint. Packet `docs/spec_packets/orca-feature-gaps_49_elefant-foot-slice-postprocess/` authored (`draft`), **preflight PASS** (S0–S8, tree-verified): no WIT/IR/host-service change, rule 4 does not fire (`[claims]` empty), zero declaration-only keys, five *re-declared* keys reaching the decision point (`support_raft_layers` gate + four width keys feeding `resolve_role_width`/`line_width_to_spacing`) which are **not** queue keys — no queue-count change, target stays 409. No range rejection beyond canonical `min` (the GUI `> 1` mm clamp is a ticket-113 GUI hint); CONFIG_BLOCK side-effect only, padding twin untouched (rides 132). One new deviation row, three clauses (later mutation seam; `lslices_elfoot_uncompensated` non-borrow; substituted 2D acceleration structure) — ID re-derived at write time. **The preflight sweep caught three authoring defects before closure**: canonical's `SCALED_EPSILON` implied reusable when this tree's is a file-private `i128` in `smooth_outward.rs`; a gate command whose desired no-match exit read as failure; and Step 6 naming `xtask/src/editions.rs` as an edit surface when core modules are discovered dynamically and `dist/editions.toml` names only the natively-integrated `hybrid` three. Two neighbouring canonical keys examined and left out (see fog). Ordering obligation handed to P88/ticket 95: canonical runs `_shrink_contour_holes` on the same expolygons *before* EFC. No code change.
  - [94 — Author packet P87 — Quality / Precision — new: polyhole](issues/94-author-packet-p87-quality-precision-new-polyhole.md) — **Tier C held as a packet, but the owner is corrected: host prepass built-in, not a module.** All three queue keys plus a fourth are live in canonical `PrintObject::_transform_hole_to_polyholes` (`PrintObject.cpp`), reached from `PrintObject::slice`, read **per region**; zero occurrences here, not even an `ORCA_CONFIG_PADDING` twin. Ticket 04's `new polyhole module` owner **cannot work**: the pass is **cross-layer** (a hole qualifies only if a match exists on a contiguous neighbour, and the twist index is the *absolute* layer index) and this tree's executor is **layer-major** (`execute_per_layer*` loops layers outer, `plan.per_layer_stages` inner, `crates/slicer-runtime/src/layer_executor.rs`), so no per-layer module stage and no barrier between per-layer stages can serve it — packet 297's reasoning verbatim. Corrected to `host:polyhole` on a new **host-only** stage `PrePass::PolyholeTransform` between `PrePass::Slice` and `PrePass::OverhangAnnotation`, on the `commit_shell_classification_builtin` precedent (clone `Vec<SliceIR>` → mutate across per-`(object_id, region_id)` timelines → `replace_slice_ir`). Rule 4 does not fire (scalar parameters of one pass, not competing algorithms); `[claims]` empty. Canonical's per-region gate is **reproduced, not flattened** — `RegionMapIR::config_for(&RegionKey)` gives each region its own interned `ResolvedConfig`. `hole_to_polyhole_max_edges` (coInt, min 3, default 50) rides as a **supporting non-queue key** — absent from the gap source, already flagged by 04/05, declared here only because the alternative is a rule-4-forbidden hardcoded constant — so **the target stays 409**. Packet `docs/spec_packets/orca-feature-gaps_50_polyhole-slice-prepass/` authored (`draft`), **preflight PASS** (S0–S8, 16/16 pre-existing symbols tree-verified): no WIT/IR/schema change, no guest WASM, ungated kernel beside `bridge_over_infill`. New-stage blast radius fully enumerated and bounded *because* the stage is host-only; `VALID_STAGES`, `STAGES`, the macro glue match, `stage_io.rs` and the `module_new` scaffold are all untouched, and the two neighbouring assertions (`dag_cli_integration.rs` containment, `builtin_producers_tdd.rs` producer count 7) hold only while the built-in mints no `Producer` — recorded so it is proven, not assumed. **The significant finding is a real ordering conflict with packet 303 — see fog.** The preflight sweep caught six authoring defects, four of them false-greens: two AC filters that matched no `module::fn` path and would have reported **0 tests as green**, one filter that missed the registered `mod` name, and two case-sensitive greps against capitalised text; every count AC now asserts `test result: ok. [1-9]`. No code change.
  - [95 — Author packet P88 — Quality / Precision — new: contour-compensation](issues/95-author-packet-p88-quality-precision-new-contour-compensation.md) — **Tier C held as a packet; owner corrected to a host prepass built-in, and ticket 93's ordering obligation dissolves rather than being honoured.** Both keys live in canonical `PrintObject::_shrink_contour_holes`, applied from the compensation block inside `PrintObject::slice_volumes` (`PrintObjectSlice.cpp`); both are `PrintObjectConfig` members (`PrintConfig.hpp`) — per **object**, not per region — `coFloat` default `0` with **neither `min` nor `max`** (no range borrowed, ticket 113). Canonical's slicing-time `extra_offset` path is dead (hardcoded `0.f`), so the whole behaviour is that one post-slice block. Zero code occurrences here beyond the two `ORCA_CONFIG_PADDING` twins. Ticket 04's `new contour-compensation module` owner **cannot work**, for three independently sufficient reasons: (a) `PrePass::OverhangAnnotation`, `ShellClassification`, `SupportAnalysis`, `SupportGeometry` and `LightningTreeGen` all read committed `SliceIR` **before** `Layer::SlicePostProcess`, so a module there leaves overhang bands, shell classification and all support geometry computed against the uncompensated outline on *every* layer at a user-chosen magnitude; (b) **a second coarse `SliceIR` mutator on that stage deadlocks the scheduler** — `dag.rs`'s `IrWriteRead` rule matches the write path *exactly*, so two modules each declaring `reads=["SliceIR"]`/`writes=["SliceIR"]` (packet 303's manifest) emit edges both ways and `validate_cycles` → `topological_sort` fails with `SchedulerError::CyclicDependency`; no pair in the tree does this today, `seam-placer` escaping it beside `fuzzy-skin` only via narrow writes; (c) canonical's positive-growth branch merges the whole **object's** layer and re-splits by region priority. Corrected to `host:xy_size_compensation` on a new host-only stage `PrePass::XySizeCompensation` between `PrePass::Slice` and `PrePass::OverhangAnnotation` (297's staging shape, 304's host-only registration shape). **Order-robust:** every `PrePass::` stage precedes every `Layer::` stage, so it runs before 303's elephant-foot whichever way the seam question is settled, and before 304's polyhole when registered ahead of it — no dependency on 303, no amendment. Packet `docs/spec_packets/orca-feature-gaps_51_xy-size-compensation-slice-prepass/` authored (`draft`), **preflight PASS** (S0–S8, tree-verified). Rule 4 does not fire; `[claims]` empty; no `Producer` minted; zero declaration-only keys; no supporting non-queue key — **target stays 409**. One deviation row, four clauses (unported painted-object suppressions and their warnings; no `PrintApply` region-assignment bbox growth; modifier footprints passed through uncompensated; serial where canonical is parallel). **The preflight sweep caught a blocking defect and a false-green class**: AC-10 named a test binary that does not exist (`--test contract` → `no test target named 'contract'`; `slicer-scheduler` prefixes its buckets `scheduler_*`, and CLAUDE.md's `unit|contract|executor|integration|e2e` list describes `slicer-runtime`), and twelve AC commands ended in `| tail -5`, which always exits 0 and prints `test result: ok. 0 passed` on a zero-match filter — every `cargo test` command now ends in `rg 'test result: ok\. [1-9]'`, verified to exit 1 on a misspelled filter. Also corrected: **`DEV-065` is cited in docs 01/03/04 and in `top-surface-ironing.toml` but was removed from `docs/DEVIATION_LOG.md`** by commit `16f10e60` — a pre-existing tree-wide dead pointer, noted not fixed. Two map corrections: canonical calls `apply_conical_overhang()` **before** the compensation block, not after (the fog patch had it the other way; nothing turns on it), and reason (b) sharpened the elephant-foot seam question enough to graduate it — see ticket 148. No code change.

  - [96 — Author packet P89 — Multimaterial / Multimaterial advanced (1/2) — new: interlocking](issues/96-author-packet-p89-multimaterial-multimaterial-advanced-new-interlocking.md) — **Tier C held as a packet, the queue's 3+3 split dissolved into one six-key packet, ticket 04's `new interlocking module` owner HELD, and a PnP-invented key name retired.** The 3+3 split is not implementable: canonical's enabling gate is one condition reading four keys — `!interlocking_beam || interlocking_beam_layer_count < 1 || interlocking_depth < 1 || interlocking_beam_width < EPSILON` (`InterlockingGenerator::generate_interlocking_structure`) — and `interlocking_depth` is a **P90** key, so a P89-only packet cannot open its own gate; `interlocking_orientation` threads through every function such a packet would author and `interlocking_boundary_avoidance` selects the whole `air_filtering` branch. **[97](issues/97-author-packet-p90-multimaterial-multimaterial-advanced-new-interlocking.md) is closed as dissolved** (ticket-31 / P24 precedent). **Seam: the microstructure and the outline rewrite are a guest module `interlocking-beams` on `Layer::SlicePostProcess`** — that stage's first-authored production occupant alongside packet 303 — backed by a host **analysis** built-in `host:interlocking_lattice` on a new host-only stage `PrePass::InterlockingLattice` that commits a new `InterlockingLatticeIR`. The split runs along canonical's own function boundary: `getShellVoxels` / `addBoundaryCells` need every layer (`skin = xor_ex(layers[n], layers[n-1])`) and are host; `generateMicrostructure`, `applyMicrostructureToOutlines`, `growBorderAreasPerpendicular` and `handleThinAreas` need only the layer's own polygons plus the cell set, and are the module. **This is an established idiom, not an exception** — `LightningTreeIR` is a global prepass product consumed by the per-layer guest `lightning-infill` through `LayerStageInput`; `SeamPlanIR`, `SupportPlanIR` and `SurfaceClassificationIR` are the same shape. `LayerStageCommit::SlicePostProcess { polygon_updates: Vec<(RegionKey, Vec<ExPolygon>)> }` (`crates/slicer-ir/src/stage_io.rs`) replaces a named region's polygons, which is precisely canonical's `slices.set(...)`, and the `RegionKey` carries the `variant_chain` that distinguishes the two interlocked material variants. Rule 4 fires **for** the module: the beam pattern is the swappable part and lives where a community fork can replace it. The module declares **narrow** `writes = ["SliceIR.regions.polygons"]` on the `seam-placer` / `part-cooling` precedent, so it is orderable against packet 303's coarse `elefant-foot` without amending 303 — AC-N6 asserts the pair validates, and that AC is the packet's one genuine risk. **`interlocking_beam` was already live under a PnP-invented name** — see Notes. Region-pair identity from `variant_chain`'s `("material", PaintValue::ToolIndex(n))`; per-region external-perimeter width from `resolve_role_width(ExtrusionRole::OuterWall, …)`. Canonical's `min`/`max` on five keys are ticket-113 GUI hints, none adopted. Packet `docs/spec_packets/orca-feature-gaps_52_interlocking-beams-slice-postprocess/` authored (`draft`), **preflight PASS**: rule 4 satisfied, `[claims]` empty, zero declaration-only keys, no supporting non-queue key — **target stays 409**. Cost stated rather than hidden: `InterlockingLatticeIR` is a new IR crossing the WIT boundary (schema constant, WIT record, `LayerStageInput` field, guest rebuild), which a host-only design would not need. Two deviation rows, one ADR. **A fourth finding falls out sideways and is filed as [149](issues/149-measure-resolvedconfig-blind-spot-in-gap-inventory.md)** — see Notes.

    **Authoring correction, recorded because the failure mode is reusable.** The first revision of this packet sited the *whole* pass as a host prepass built-in and led with "a guest module cannot write slices at all". That is a fact about `PrepassStageOutput` (`crates/slicer-core/src/stage_io.rs`), which has no `SliceIR` variant — it is true of the **prepass** seam only, and says nothing about `Layer::SlicePostProcess`, which has `polygon_updates` for exactly this purpose. A prepass-specific limitation was generalised to "guest modules" and then carried the whole owner correction. The second stated reason, "the algorithm is whole-object, not per-layer", conflated the algorithm's global **analysis** with its per-layer **application**; only the former is global. The user caught both. **Standing lesson: before correcting a tier-table owner away from a module, name the specific stage and check that stage's commit type — do not reason from another stage's limitation.** Tickets 94 and 95 rest on different arguments (a layer-major executor, and prepass consumers reading an uncompensated footprint) and are not disturbed by this correction; but the run of three consecutive module-to-host owner corrections is itself a signal worth watching, because the modular pipeline is the project's stated point and it is hollowed out one defensible-looking packet at a time.

    Preflight caught four authoring defects in the first revision — three wrong crate-of-origin citations (`PrepassStageOutput` is in `slicer-core`, `PrepassStageInput` in `slicer-wasm-host`, and `topological_sort` in `crates/slicer-scheduler/src/topology.rs` **not** `validation.rs`; that last one was inherited by copying packet 305's wording, **so 305 carries the same wrong pin**) and one `≤3 files per step` violation — and one more in the re-authored revision: the module manifest originally declared `reads = [..., "InterlockingLatticeIR"]`, but `validate_ir_reads` resolves every declared read against a writer at an **earlier stage** and a host built-in mints no module node, so the read would have been unsatisfiable. `lightning-infill` shows the correct shape: it consumes `LightningTreeIR` through `LayerStageInput` while declaring only `reads = ["SliceIR"]`. No code change.
  - [98 — Author packet P91 — Multimaterial / Multimaterial advanced — new: mmu-segmented-region](issues/98-author-packet-p91-multimaterial-multimaterial-advanced-new-mmu-segmented-region.md) — **both keys were already live; P91 dissolved, no packet, no module, queue target 409 → 407.** `mmu_segmented_region_max_width` and `mmu_segmented_region_interlocking_depth` are `cli`-bound `ResolvedConfig` fields (both default `0.0`, matching canonical's `coFloat` `0.`) driving the host built-in `run_phase5_width_limit` (`crates/slicer-core/src/algos/paint_segmentation/`) → `width_limit::cut_segmented_layers`, this tree's port of canonical `cut_segmented_layers` (`MultiMaterialSegmentation.cpp`), with e2e coverage at non-default values already shipping (`crates/slicer-runtime/tests/executor/cube_4color_phase5_tdd.rs` AC-5/AC-6/AC-7). Ticket 04's Tier-C "new mmu-segmented-region module" rows contradicted ticket 04's own "ResolvedConfig-only keys" special ruling; both corrected to A. The Tier-A residue — the keys were declared in **no** manifest and **not** in `docs/config/host-keys.toml` — was implemented directly in-session: two `[resolved_config]` rows plus two `resolved_num` arms in `host_keys_doc_lock_tdd.rs`, so the documented defaults are now locked to `ResolvedConfig::default()`, and `gen-config-docs` regenerated doc 15 (57 → 59 host keys). Two canonical divergences recorded as intended rather than gaps: negative values error here where canonical's `> 0.f` caller silently no-ops (the ticket-113 "canonical `min` is a GUI hint" class), and canonical's tooltip promises `interlocking_depth` is ignored when `max_width == 0` or `depth > max_width` while `cut_segmented_layers` implements neither clause — its `interlocking_cut_width` local is dead — so the port matches the code, not the tooltip. **One real defect found and filed as [150](issues/150-phase5-width-limit-drops-area-instead-of-returning-it-to-base.md).**
  - [115 — Retire `support_sharp_tails`: remove the field, hardcode `true`](issues/115-retire-support-sharp-tails.md) — **the key is retired and the behaviour frozen ON; out of scope as a queue key (dead in canonical, rule 3), queue count unchanged.** Q13's ruling executed with its own verification: canonical's frozen state confirmed against the designated oracle (`g_config_support_sharp_tails = true` in `libslic3r.h`; `PrintConfigDef::handle_legacy`'s obsolete-key `ignore` set lists `support_sharp_tails`; consumers in `SupportMaterial.cpp` / `TreeSupport.cpp`), the `ResolvedConfig` field deleted (declaration home only — it was in **no** module manifest), the doc row + doc-lock arm dropped (59 → 58 host keys), and `detect_support_contacts` gates its object-bottom exception on the new `SHARP_TAIL_OBJECT_BOTTOM_EXCEPTION: bool = true` constant (`crates/slicer-core/src/algos/overhang_annotation.rs`). The geometry change is verified by re-baselined tests in `support_overhang_detection_tdd.rs` (feature-gated `host-algos`): the pointed object-bottom profile now **emits** contacts with wholly default params, and the tiny-spot fixture moved off the object bottom with a new bracket asserting the bottom layer is exempt from the `-0.1 × fw` filter. **Scope correction recorded in the ticket:** the retired key gated the port's object-bottom branch only — canonical's ordinary-layer sharp-tail append (the `g_config_support_sharp_tails` block in `detect_overhangs`' `else if (auto_normal_support)` branch, walking `raw_slices` with the `area_thresh_well_supported` test and feeding `sharp_tails_height`) is **not modelled** here and freezing the constant does not model it. Production reach at defaults is confined to raft-bottomed objects (the committed stream skips global layer 0, so the gate's layer never enters detection without a raft). Audit survivor resolved: `bridge_no_support` is wired (P30, `e7404ff1`), `enforce_support_layers` stays owned by draft packet 265.
  - [116 — Document the `_mm` suffix as the PnP-provenance key marker](issues/116-document-the-mm-suffix-key-convention.md) — **documented, no code or count change.** `CLAUDE.md` § Config Key Naming Convention (mirrored in `AGENTS.md`) now rules `_mm` a PnP-provenance marker for invented dimensional keys with no canonical counterpart (four members, membership-by-rule) and `mm3_per_mm` a unit spelling, not the marker; `docs/03_wit_and_manifest.md` cross-refs it. Future sweeps must verify a canonical counterpart before stripping (104/106 positive precedent, these four negative).
  - [117 — `silent_mode`: needs a per-variant machine-limit model](issues/117-silent-mode-per-variant-machine-limit-model.md) — **closed by direct implementation, no packet** (grilled Q1–Q4, all recommended). The ten `machine_max_*` fields are now `Option<MachineLimitPair>` keeping both stride-2 `(normal, stealth)` entries (scalar/1-list duplicates, first pair wins, hard errors preserved); `silent_mode` (canonical default `false`, host-only, never in the CONFIG_BLOCK) selects the stealth entry in `EstimatorLimits::from_config`. Q1 corrected the ticket: the envelope keeps the normal entry (canonical `print_machine_envelope` reads `values[extruder * stride]` — draft packet 267 already specifies this), only the estimator switches. Flavor-agnostic selection is **DEV-207** (canonical gates on Marlin flavors; this seam carries no flavor). Equal-variant pairs keep the bare-value CONFIG_BLOCK spelling (byte-stable); distinct pairs emit the canonical comma pair. 04/05 rows graduate `silent_mode` to live (Tier B); packet 281's eight scalar fields untouched (DEV-173 stands — extend the pair pattern at activation).
- [122 — Author packet — prime tower body parity](issues/122-author-packet-prime-tower-body-parity.md) — **authored as packet 307** (`docs/spec_packets/orca-feature-gaps_20_prime-tower-body-parity/`, `draft`), preflight **PASS**. The body (finish_layer assembly, top-down depth planning, idle layers, tool selection, smooth mode + its suppression clause) lands in the existing `wipe-tower` module behind `PostPass::LayerFinalization`; **five keys in, none re-declared** — the three draft producers are consumed, not folded (254a depth/pitch/brim/framework, 254b interface, 255 wall primitives), landing order 254a → 254b → 255 → 307. No new module, no IR/WIT field, no ADR, no claim. **P22 and P24 are both carried by 307.** Two authoring findings: `timelapse_type`'s canonical spelling is `"0"`/`"1"` (`s_keys_map_TimelapseType`, *"using 0,1 to compatible with old files"*), so the packet carries an explicit ingest adapter (AC-14) rather than a silent Traditional fallback; and `farthest_point_timelapse` is a **second** live canonical key missing from the gap source, recorded in the fog for [123](issues/123-audit-gap-source-key-set-completeness.md). Queue target unchanged (all five keys were already in the 407).

- [151 — Audit merge residue and bring `orca-feature-gaps` branch gates green](issues/151-audit-merge-residue-and-bring-branch-gates-green.md)
  — **resolved after the PR #11 merge; all local gates green on the merged tree
  and every residue item dispositioned.** Verified at `5b9d6147` (`4dcc2e32`
  plus the ticket-163 docs commit): `build-guests --check` exit `0`,
  `check-literals` 0 violations, `check-fmt` 62/62, `clippy --workspace
  --all-targets -- -D warnings` exit `0`, `check-test-quality --report`
  0 findings. The workspace suite was not re-run locally; PR #11's recorded run
  (498 binaries, 5,926 passed, 0 failed) is on `14661406`, whose tree is
  byte-identical to the merge commit. Residue: the `overlay_resolved` deletion
  is ruled into [162](issues/162-delete-production-dead-overlay-engine.md)
  (production-dead; lands immediately after the merge); `resolve_config`
  (`crates/slicer-scheduler/src/config_resolution.rs`) proved to be a thin
  adapter over `resolve_scope_stack`, not a second engine; and
  `support_base_pattern` matches ticket 135's ruling (declaration + capability
  stay, object metadata drops the key, `support_base_pattern_spacing` live).
  The "stay on the branch, no upstream PR" clause is superseded by the merge.
- [153 — Rule on questionable "canonicity" and superseded branch commits](issues/153-rule-on-questionable-canonicity-and-superseded-branch-commits.md)
  — **every `questionable-for-ruling` and `superseded-by-master` item disposed;
  the three defects were fixed before the merge.** Fifth fill role adopted
  (DEV-208); claim-holder validation at every resolved scope; canonical flush
  fallbacks (`nozzle_temperature_range_high`,
  `filament_max_volumetric_speed`); the ADR-0072 speed floor admits 0 on the
  three AUTO keys; the rest kept with recorded divergences. Filed
  [162](issues/162-delete-production-dead-overlay-engine.md) (delete the
  production-dead overlay engine right after the merge, not inside it) and
  [135](issues/135-author-packet-support-base-pattern-holder.md) (master's
  `support_base_pattern` declaration and capability stay; the packet owns only
  the missing holder/algorithm seam).
- [162 — Delete the production-dead overlay-composition engine](issues/162-delete-production-dead-overlay-engine.md)
  — deleted `ResolvedConfig::overlay_onto`, `__drc_overlay_arms!`,
  `overlay_resolved`, all `host_config: None` overlay branches in
  `execute_region_mapping_inner`, and the dead `tool_configs` parameter from
  `prepass.rs` -> `commit_region_mapping_builtin` ->
  `execute_region_mapping_inner`; migrated the `H-REGIONMAP` precedence
  witness, the two `algo_region_mapping_tdd` precedence tests, and
  `region_mapping_paint_semantic_tdd` onto `ScopedConfig` +
  `resolve_scope_stack`.
- [154 — Re-ground config-scope assumptions (`ADRs 0067–0070`) across Map Notes and open tickets](issues/154-reground-config-scope-assumptions-on-map-and-open-tickets.md)
  — verified every config Map Note and tickets `125`/`128`/`132`/`140` against
  the merged tree (`8821b30f`) in
  [`154-asset-config-scope-regrounding.md`](issues/154-asset-config-scope-regrounding.md):
  manifest `default =` stays dead for all 3 host channels (retired for non-host
  module keys via `seed_registry_defaults`); `ConfigView::from_declared` still
  whitelists while `require_*` + contract gates retire silent core-module
  fallbacks; `ConfigScope::Tool` + `resolve_scope_stack` + `ExpansionContext::tool_bases`
  replace `resolve_per_tool_configs`/`overlay_resolved` (retiring `125`'s old
  overlay blocker while leaving vector explosion, unpainted-region
  `execute_region_mapping_inner` tool identity, module list/`tool-count()`
  surface, extruder axis, and `nozzle_diameter` home open); `128` narrows to
  mis-typed `bridge_density`/`internal_bridge_density`, skipped percent `max`
  bounds, and 2 remaining `[speeds]` keys (`initial_layer_travel_speed`,
  `wipe_speed`); `132` shrinks to a bounded audit/direct-fix (Half A and most
  of Half B already landed); `140` is ready to close (3/3 surviving e2e tests
  pass, 2 retired); Section 7 captures the authoritative Phase 2
  schema-registration checklist. Standing Map Note edits wait for
  [156](issues/156-reconcile-map-notes-stale-warnings-and-remaining-open-tickets.md).
- [155 — Re-ground layer-preparation and feedrate on Map Notes and open tickets](issues/155-reground-layer-preparation-and-feedrate-on-map-and-open-tickets.md)
  — **the map's flagship "analysis + apply" example is dead and a third seam has
  appeared.** `LightningTreeIR` has zero code occurrences; `PrePass::LightningTreeGen`
  is gone from `STAGE_ORDER`; `LayerStageInput` has no `lightning_tree_ir` field
  (`SeamPlanIR`/`SupportPlanIR` are the surviving public-prepass examples). The
  replacement rubric is four seams chosen by **consumer set**: private
  `LayerPreparation::prepare_print` (single-consumer plans, no WIT record) → public
  prepass IR → host built-in → `Layer::SlicePostProcess`. `prepare_print` **plans**
  and never mutates IR, so it cannot host a slice-mutating pass's application half
  and does not relieve the one-coarse-`SliceIR`-mutator constraint — that is 148's
  answer. `Layer::SlicePostProcess` has **zero** production occupants (measured);
  two other stages already host two modules each by narrow writes. ADR-0071 and
  ADR-0073 carry no stale premise into `260a`/`260b`/`265`/`298`/`256`/`307`
  (none mentions the symbols), though packet 306's two `LightningTreeIR` citations
  are dead and its seam should be re-derived against the new rubric before
  implementation. ADR-0072 shipped as specified; 133's premise stands; **134's
  defect stands but its default-path arithmetic is wrong** — the live emitter base
  is `ResolvedConfig`'s **50.0**, not `FeedrateConfig::default()`'s 60.0, so defaults
  emit F3000 not F3600, and `BASE_SPEED` must retire before any default moves to
  canonical 60. `perf-vs-orca` changed no feedrate contract (premise falsified;
  the only relevant commit is `70f00731`, the three-key `0.0` AUTO floor). Filed
  [164](issues/164-align-typed-wall-speed-defaults-and-decouple-the-speed-doc-lock.md):
  `outer_wall_speed`/`inner_wall_speed` are documented and canonical at 60 but ship
  50 with no deviation row, because the doc lock and the deviation gate both read
  `FeedrateConfig::default()` while the typed field wins. Standing Map Note edits
  still wait for [156](issues/156-reconcile-map-notes-stale-warnings-and-remaining-open-tickets.md);
  ready-to-paste prose is the asset's § A7.
- [156 — Reconcile Map Notes, stale `⚠` badges, and remaining open tickets against current `master`](issues/156-reconcile-map-notes-stale-warnings-and-remaining-open-tickets.md)
  — **the map is re-grounded: Notes rewritten per 154/155, 14 stale `⚠` badges
  reconciled against disk + git history, open-ticket premises updated, fog
  pruned, banner narrowed** (documentation-only). Highlights: the
  `internal_solid_fill` half of the transform Note was stale — it is a real
  five-way-partition fill domain since `71a4c832`; the deleted `LightningTreeIR`
  example replaced by the four-seam rubric; `resolve_per_tool_configs` /
  `overlay_resolved` retired from the Notes; packet **261 recorded as deleted**
  (`59f21d36`) with its keys live in `modules/core-modules/raft-default/`; the
  12 `125`-gated refiles carry the two-file packet standard; **132 demoted** to
  bounded audit/direct-fix and **140's** re-verify edge answered (ready to
  close); entry 37 annotated where it contradicts the post-merge tree.
- [133 — Retire the invented `max = 300.0` on the three module-owned speed keys](issues/133-retire-invented-speed-maxima-on-module-owned-speeds.md)
  — **decided and implemented directly; all three invented maxima retired**
  (canonical `init_fff_params` declares no speed maximum). `internal_solid_infill_speed`
  joins `SPEED_KEYS` and now drives `InternalSolidInfill` (default 100 = the old
  sparse alias's default, so the default path is byte-identical — measured: the
  only G-code delta is the CONFIG_BLOCK disclosure line 60 → 100, which
  pre-change misdisclosed the live base), `support_ironing_speed` /
  `wave_overhang_print_speed` stay module-owned (PnP-only ratio inputs) with
  their kept mins and no max. Measured behaviour change at non-default values:
  internal-solid moves flip `F7200` → `F12000` under `200`/`120`, and `350`
  now slices where the cap rejected it. The rectilinear default alignment closes
  one generated deviation row (29, re-derived).
- [123 — Audit the gap source's key set for completeness against upstream](issues/123-audit-gap-source-key-set-completeness.md)
  — **the row set is incomplete, and the six known absentees are stale-snapshot
  artifacts, not row-set omissions.** 134 active FFF keys are absent from both
  the feature tables and the index; **39 existed before the recorded 2026-05-19
  date** and **95 were added upstream after it**. The 39 resolve to **16 clear
  gaps** (infill/elefant 1, brim 2, wipe tower 3, travel accel/jerk 2,
  additional-fan placeholders 3, dynamic filament map 1, ZAA 4), **5
  already-carried keys** (fuzzy ripple 3
  → packet 259b/ticket 14, `part_cooling_fan_min_pwm` → 161,
  `has_filament_switcher` → 142), **6 input-shaping keys pending a ruling**
  (packet 267's `DIV-267-4` suppresses a feature rather than improving on
  canonical), **5 live keys**, **3 recorded divergences**, and **4 dead keys**.
  The reference's coverage report does not reconcile and it records no source
  revision. The 407 queue target is stale: +21 confirmed (+6 pending) from the
  pre-snapshot set, plus 165's 84 untriaged post-snapshot keys. Filed
  [165](issues/165-audit-post-snapshot-upstream-additions.md) (post-snapshot
  audit), [166](issues/166-queue-pre-snapshot-source-omissions.md) (queue
  segment), [167](issues/167-rule-on-input-shaping-divergence.md) (input-shaping
  ruling). Asset:
  [123-asset-gap-source-key-set-completeness.md](issues/123-asset-gap-source-key-set-completeness.md).
- [132 — The CONFIG_BLOCK is a contract with OrcaSlicer's reader](issues/132-author-packet-config-block-reader-contract.md)
  — **the gate now counts accepted pairs, and the padding table is disjoint
  from the registry.** Canonical's loader counts a pair only after
  `set_deserialize` returns, so the production block's 241 keys resolve to
  **184 accepted / 57 rejected** and the legacy typed projection to
  **96 / 16**; the old line-counted break left the legacy path at exactly 80
  accepted (zero real margin). `ORCA_CONFIG_REJECTED_KEYS` +
  `orca_config_key_is_loadable` pin the classification,
  `CONFIG_BLOCK_ACCEPTED_TARGET` (96) drives the break, and the canaries fail
  if either the rejected set or the padding/registry disjointness drifts.
  Padding went 68 → 57 rows: 35 registry-declared twins deleted, the
  `support_material` alias removed, 24 canonical neutral rows added so the
  residual table carries the floor plus margin by itself. `silent_mode`
  documented as the fifth `config_block = false` key; the e2e alias list is
  derived from `config_block_alias_rows()`; the enum audit found 0 value
  mismatches. Residual: the legacy entry point still has no registry
  projection (pipeline-API change, recorded not folded).
- [134 — Retire classic-perimeters' module-private wall-speed factor bases](issues/134-retire-classic-perimeters-speed-factor-bases.md)
  — **retired the module-side factor base; classic walls and gap fill now carry
  factor 1.0.** The host `FeedrateConfig` reads the same `outer_wall_speed` /
  `inner_wall_speed` / `gap_infill_speed` keys and selects them as role bases,
  so `speed / BASE_SPEED` multiplied every user-set speed twice. Deleted the
  two factor fields and their reads, the `configured_speed_factor` helper, the
  three `emit_walls` parameters, and the shared
  `slicer_core::perimeter_utils::BASE_SPEED` constant; contract tests re-pinned
  at 1.0. Measured on the 20 mm box: default emits **F3000** (unchanged —
  50/50 was already 1.0), explicit `30`/`45` now emit **F1800/F2700** (the
  retired contract pinned F1080/F2430), and the two runs carry the same 5315
  motion commands with F stripped. Clippy/fmt/literals/test-quality
  clean, guests fresh, both classic properties green. The manifest 30/45
  defaults stay dead for [164](issues/164-align-typed-wall-speed-defaults-and-decouple-the-speed-doc-lock.md),
  which is now unblocked; [168](issues/168-retire-remaining-host-owned-speed-factor-bases.md)
  owns the three same-shape survivors 114's inventory missed
  (`tree-support`, `traditional-support`, `top-surface-ironing`).
- [168 — Retire the remaining host-owned `BASE_SPEED` factors (support + top-surface ironing)](issues/168-retire-remaining-host-owned-speed-factor-bases.md)
  — **retired all three survivors; every role those modules emit is
  host-owned.** `role_base_speed_mm_per_s`
  (`crates/slicer-gcode/src/emit.rs`) selects `support_speed` for
  `SupportMaterial` and `support_interface_speed` for the interface roles in
  both support renderers, and `filament_ironing_speed` / `ironing_speed` for
  `Ironing`, so one neutral factor 1.0 is correct per role (no ratio needed).
  Deleted the private `BASE_SPEED` constants, the `support_speed` /
  `ironing_speed` module fields and reads, and top-surface-ironing's
  `ironing_speed()` accessor. `support-surface-ironing` keeps its factor:
  `support_ironing_speed` is module-owned and outside `SPEED_KEYS` (ticket
  109). Measured on `support_test_modifier_normal_in_tree.3mf` at
  `support_speed=25`, `support_interface_speed=40`, `ironing_speed=30` (both
  support families): before F750 / F1200 / F1080, after **F1500 / F2400 /
  F1800**. The interface arm was double-counted against the *body* key, so
  the defect was never a single-key rounding; the default ironing path was
  also wrong (20 mm/s emitted F480, now F1200) while support's 50/50 default
  stays byte-identical. New per-module e2e `F` pins, module suites, both tree
  properties, integrated parity, ironing/support e2e, workspace
  build/clippy/fmt/literals/test-quality and guest freshness all green. No
  deviation row; queue count unchanged.

- [164 — Align the two typed wall-speed defaults to canonical 60, and make the speed doc lock read the lived value](issues/164-align-typed-wall-speed-defaults-and-decouple-the-speed-doc-lock.md)
  — **both wall speeds now default to 60 mm/s and the doc lock can no longer
  go green on a default the slicer ignores.** Measured before: a default
  `20mm_cube.obj` slice emitted `F3000` (50 mm/s) on every outer- and inner-wall
  move and disclosed `50` in the CONFIG_BLOCK. The `ResolvedConfig` typed
  defaults (`to_config_map()` overlays the module source) moved 50 → 60, and
  the dead `classic-perimeters` manifest declarations moved 30/45 → 60.
  `speeds_match_feedrate_default` now resolves each `[speeds]` row through
  `ResolvedConfig::typed_field_keys()` + `to_config_map()` before falling back
  to `FeedrateConfig::default()`, so the typed field always wins the comparison;
  flipping the defaults back to 50 fails it with the key and both values
  (`host-keys.toml=60 != lived default=50`). After: `F3600` on both wall types,
  CONFIG_BLOCK 60, explicit 30/45 still `F1800`/`F2700`. Doc 15's generated
  deviation table drops 29 → 27 rows (the `45→60` and `30→60` entries vanish).
  The frozen `region_map_v3_0_0` fixture pins the two archived 50.0 values in
  its `archived_default`, with whole-struct equality retained. A pre-existing
  red left by 134 — `per_layer_config_speed_override` still asserted the
  retired 30/50 + 40/50 module division and failed at HEAD — was re-pinned at
  the neutral factor 1.0. The same probe surfaced
  [169](issues/169-retire-invented-max-on-host-owned-wall-speeds.md): the
  manifest's invented `max = 300.0` still rejects `outer_wall_speed = 400` where
  canonical accepts it. After that re-pin, the full runtime suite,
  `slicer-ir`, `slicer-gcode`, module suites, workspace
  build/clippy/fmt/literals/test-quality, `check-deviations --check`, and 49
  rebuilt guests with `--check` exit 0 are green.

- [169 — Retire the invented 300 mm/s max on the host-owned wall speeds](issues/169-retire-invented-max-on-host-owned-wall-speeds.md)
  — **the manifest rows were merge residue, and a live-manifest test was
  protecting them.** Ticket 113 had retired `max = 300.0` on the three
  host-owned speeds in `classic-perimeters.toml` (`f16c9ca5`); the 2026-10-19
  `origin/master` merge (`c70e1c0a`) brought them back, and
  `live_wall_speed_schema_admits_auto_zero_and_retains_numeric_bounds`
  (`crates/slicer-config/tests/resolver_validation_tdd.rs`) asserted the
  manifest **retains** a max and that `301.0` rejects, so the suite was green
  while `outer_wall_speed = 400` was rejected. Removed all **three** rows —
  the ticket named the two wall speeds, but `gap_infill_speed` sits in the
  same file, is host-owned the same way, has the same `(0.0, None)`
  `SPEED_BOUNDS` row, and has the same canonical shape (`coFloats`,
  `min = 1`, no max) — and inverted the test to assert the manifest declares
  no max and `400` resolves. Measured: before, `outer_wall_speed = 400` fails
  resolution with `[0, 300]`; after, 500 outer-wall moves at `F24000`, inner
  walls unchanged at `F3600`, default and volumetric-AUTO (`0.0` on both wall
  keys) G-code **byte-identical** before/after; `gap_infill_speed = 400`
  slices and discloses 400. New real-manifest bounds test; doc 15's three rows
  regenerate `[0.0, 300.0]` → `>= 0.0` with 27 deviation rows unchanged;
  `classic-perimeters-guest` rebuilt (manifest TOMLs are guest fingerprint
  inputs) and `--check` exit 0; clippy/fmt/literals/test-quality green.

- [150 — Phase 5 width-limiting deletes slice area instead of returning it to BASE](issues/150-phase5-width-limit-drops-area-instead-of-returning-it-to-base.md)
  — **fixed directly; no packet.** Two coupled defects: the driver wrote the
  eroded painted chains back without crediting BASE, and
  `input_expolygons_per_layer` was a flat region list rather than a union, so
  Clipper2 enlarged the BASE cells' holes instead of eroding the filled layer
  (at `max_width = 2.0` the pre-fix pass was even a G-code no-op). The driver
  now unions the layer cross-section, captures each `(object_id, base_region_id)`
  painted footprint before the kernel, and adds `painted_before - painted_after`
  to that BASE; modifier-annotated BASEs are skipped because they already carry
  the full contours. A debug-only per-object area-conservation assertion fails
  if Phase 5 drops area. Measured at `max_width = 0.5` on `cube_4color.3mf`:
  sparse infill 55.40 → 927.23 (default 1568.26), internal solid 69.55 → 164.50
  (default 198.07), total extrusion 2990.00 → 4984.65 (default 4593.32). New
  unit + e2e regression tests; existing Phase 5 gates and 214 `slicer-core`
  lib tests green; clippy/fmt/literals/test-quality clean.

- [135 — Author packet — support base-pattern holder](issues/135-author-packet-support-base-pattern-holder.md)
  — **packet authored: `orca-feature-gaps_53_support-base-pattern-holder`.**
  The seam is a `traditional-base-pattern:<value>` claim namespace, not a new
  config key: a holder declares `support-family:traditional` + its values and no
  `support-generator`, and `module_claims_match_active_region` filters it by the
  region's resolved `support_base_pattern`. Two holders ship
  (`traditional-support-body` for `default`/`rectilinear`/`hollow`/`lightning` at
  a constant `support_angle`; `traditional-support-body-grid` for
  `rectilinear-grid` at `support_angle + 90°` on odd layers); `traditional-support`
  drops `SupportBody` and keeps interface/raft. Canonical grounding:
  `SupportParameters::SupportParameters` selects `ipHoneycomb` only for
  `smpHoneycomb`, and `generate_support_toolpaths` extends the angle list to
  `{base_angle, support_angle + 90°}` only for `smpRectilinearGrid`, so the port
  currently implements grid semantics under every value, including the
  `rectilinear` default — the packet corrects that default (odd layers change from
  `support_angle + 90°` to `support_angle`) and records the measurement in its
  implementation plan. `hollow`/`lightning` are canonical warning-only
  degradations to the line filler; the warning itself is out of scope.
  `honeycomb` is the one unimplemented value and is returned as
  [170](issues/170-author-packet-honeycomb-support-body-holder.md); selecting it
  before that lands is a fatal
  `SchedulerError::UnmatchedSupportBasePatternHolder`, not a silent hole. The
  packet also accumulates anchored event collections across `Layer::Support`
  writers (today the second writer replaces the first) and records ADR-0059
  Ruling 5. Preflighted inline 11/11 (a cold reviewer was unavailable); no
  packet code has landed yet.

- [125 — Rule on the port's per-tool (filament / extruder) config model](issues/125-rule-per-tool-config-model.md)
  — **ruled (2026-11-27, HITL); formalized in [ADR-0075](../../adr/0075-two-tier-extruder-and-tool-config-model.md) and `GLOSSARY.md` (`Tool`, `Extruder`, `Filament map`).**
  Adopted a **two-tier hybrid sparse-scope model**: `ConfigScope::Extruder(u32)`
  + `ConfigScope::Tool(u32)` linked by `filament_map` (`Global < Object <
  LayerRange < Modifier < PaintSemantic < Extruder(e) < Tool(f)`, wire prefix
  `extruder_config:<u32>:<key>`, `"extruder"` in `ALLOWED_DENIED_SCOPES`), with
  explicit schema attribute `vector_scope = "none" | "tool" | "extruder"`
  driving Orca array explosion (`arr[0] → Global` only so tool-0 object/modifier
  overrides are never clobbered; `arr[1..] → scope(i)`; explicit prefix wins;
  empty `[]` warns and is unset; strict object/modifier ingest keeps rejecting
  arrays on scalar keys). `filament_map` converts 1-based Orca ints to 0-based
  with fatal bounds validation and canonical unauthored fallback (`extruder_count
  == 1` → all to `Extruder(0)`, else 1:1 validated). `tool_count` and
  `extruder_count` are computed host-side; `filament_density` migrates
  immediately to scalar + `ConfigScope::Tool(u32)` (bumping `RegionMapIR`);
  `nozzle_diameter` promotes to `HOST_RUNTIME_KEYS` (staying in `extensions`);
  `execute_region_mapping_inner` unifies unpainted tool identity (`paint chain →
  extensions["extruder"] → 0`); and WIT adds `config-view.{for-tool,for-extruder,
  get-float-list,get-string-list}` + `host-services.{extruder-count,
  extruder-for-tool}`. Graduated
  [171 — Author packet — two-tier Extruder and Tool config model](issues/171-author-packet-two-tier-extruder-and-tool-config-model.md)
  (re-gating `119`, `136`–`139`, `141`–`144`, `146`, `147`, and `145` transitively)
  and [172 — Triage Tier D per-filament keys into packets against ADR-0075](issues/172-triage-tier-d-per-filament-keys-into-packets.md)
  (blocked on `171`). No keys declared.

- [171 — Author packet — two-tier Extruder and Tool config model](issues/171-author-packet-two-tier-extruder-and-tool-config-model.md)
  — **packet authored: `orca-feature-gaps_54_two-tier-extruder-and-tool-config-model` (`status: draft`, 2026-11-27).**
  Two-file packet (`packet.spec.md` + `implementation-plan.md`, 6 ordered steps,
  10 positive + 5 negative ACs) implementing ADR-0075 across `slicer-ir`,
  `slicer-config`, `slicer-scheduler`, `slicer-core`, `slicer-schema` WIT,
  `slicer-wasm-host`, `slicer-macros`, `slicer-sdk`, `slicer-gcode`,
  `slicer-runtime`, and `machine-gcode-emit`. Key tree-grounded details:
  `ResolvedConfig::filament_density` migrates to `Option<f64>` (preserving
  absent `gcode_weight_grams` when unauthored) with a `RegionMapIR` major bump
  (`3.0.0` → `4.0.0`) and `LegacyResolvedConfig` backward decode; `filament_map`
  is declared here in `HOST_RUNTIME_KEYS` as the live indirection seam (leaving
  `filament_map_mode` + grouping engine to
  [147](issues/147-author-packet-p83-filament-map-refiled.md)); `slicer_ir::ConfigView`
  carries non-recursive pre-filtered `tool_views`/`extruder_views` hydrated on
  both WASM (`__slicer_adapt_config`) and native dispatch alongside a
  thread-local `ToolTopologyScope`; and `machine-gcode-emit` adopts
  `extruder_count() > 1`, closing `DEV-168` clause (c). Preflighted inline
  11/11; no packet code has landed yet (tickets `119`, `136`–`139`, `141`–`147`,
  and `172` await packet 54's `/swarm` implementation).

- [172 — Triage Tier D per-filament keys into packets against ADR-0075](issues/172-triage-tier-d-per-filament-keys-into-packets.md)
  — **Tier D emptied (2026-11-27): 47 keys re-verified against the oracle and
  the tree, then dispositioned; no config key declared, no production code
  changed.** 29 fold into existing packet tickets — 12 plate-temperature
  vectors into [138](issues/138-author-packet-p38-bed-temperature-selection-refiled.md)
  (P38+P78), `idle_temperature` into
  [139](issues/139-author-packet-p42-ooze-prevention-refiled.md) (P42), and the
  16 wipe-tower/SEMM values from ticket 28's fusion table into
  [119](issues/119-author-packet-p21-mmu-hardware-wipe-tower-refiled.md) (P21);
  3 form new
  [173](issues/173-author-packet-per-filament-nozzle-chamber-temperature.md)
  (P92: `nozzle_temperature` / `chamber_temperature` /
  `temperature_vitrification`); 14 go to direct-implementation tickets
  [174](issues/174-implement-filament-flow-adaptive-volumetric-speed.md)
  (flow/adaptive speed), [175](issues/175-implement-filament-shrinkage-compensation.md)
  (pre-slice shrink scale), [176](issues/176-implement-filament-soluble-support-classification.md)
  (soluble/support purge rules), [177](issues/177-implement-multi-filament-compatibility-validation.md)
  (compatibility validation + `has_tpu_in_first_layer`),
  [178](issues/178-implement-per-filament-ironing-overrides.md) (ironing
  overrides, sequenced after packet 266), and
  [179](issues/179-implement-filament-cost-statistics.md) (cost footer); and
  `filament_max_volumetric_speed` is already live (its stale D row corrected).
  All surviving keys are `vector_scope = tool` except `filament_cost`
  (whole-list). Notable corrections: `nozzle_temperature_range_high` is
  partially live (ticket 47 flush fallback); `filament_change_length` is
  Type1/estimate-side; `filament_ironing_inset` is second-order on packet 266;
  `filament_type`'s PETG branch is gated on the develop-only
  `has_filament_switcher`. Tier counts: A 119 → 121, B 228 → 273, D 47 → 0,
  in-scope unchanged at 409. Downstream: all seven new tickets are blocked on
   `171` (packet 54), `176` also on 122's packet, `178` on 266.

- [128 — Fix the units mismatch on `percent` / `float_or_percent` config keys](issues/128-percent-key-numeric-spelling-units-mismatch.md)
  — **closed by direct implementation (no packet).** 154's narrowed scope:
  `bridge_density`/`internal_bridge_density` re-typed `float_or_percent` →
  `percent` in `rectilinear-infill` + `wave-overhangs` (canonical
  `coPercent`; bare numbers now coerce to `Percent` at ingest, so `100`
  means 100% instead of reading 100× over-dense); `check_extension_percent`
  now enforces `max` as well as `min` (the `85%`-on-`[0,10]` test premise
  that relied on the skipped `max` corrected to `5%`, with a new
  `percent_max_bound_is_enforced` regression); and
  `initial_layer_travel_speed`/`wipe_speed` accept `%` spellings resolved
  against the resolved `travel_speed` in
  `FeedrateConfig::from_raw_config`. Docs regenerated (deviation count
   unchanged at 27), guests rebuilt, gates green.

- [161 — Port the canonical part-cooling model (`fan_min_speed`, layer-time interpolation, ramp)](issues/161-canonical-part-cooling-model.md)
  — **closed by direct implementation; the canonical `change_extruder_set_fan` curve is live.** `fan_max_speed`/`fan_min_speed` re-declared `percent` (defaults 100%/20%, canonical `coFloats`); `fan_min_speed` drives the interpolation floor and the `reduce_fan_stop_start_freq` idle for the first time. The layer-time band (ceiling / interpolation / base), the `full_fan_speed_layer` ramp, and the `part_cooling_fan_min_pwm` floor at `trunc(255.5 × p / 100)` are all pinned at their boundaries; the layer-time estimate is shared by geometry ÷ role base speed. Overhang is now canonical-absolute (`overhang_fan_speed > base` gates replacement; the old multiply is retired). **Reopened and corrected 2026-11-28:** review against the installed OrcaSlicer found the PWM floor compared in S instead of percent and the interpolation rounding where canonical truncates (both fixed, live differential in the ticket); the layer-slowdown/layer-time model and the role-fan family are carried by [180](issues/180-author-packet-cooling-layer-slowdown-and-layer-time-model.md) and [181](issues/181-author-packet-cooling-fan-decision-family-and-fanmover.md) — this should have been a packet. Authoring Rules 8–9 added.
- [149 — Measure ticket 01's `ResolvedConfig` blind spot in the gap inventory](issues/149-measure-resolvedconfig-blind-spot-in-gap-inventory.md)
  — **the blind spot is real but small: 7 of the ticket's 30 (upper bound) were
  live on 2026-08-07** (`mmu_segmented_region_max_width`,
  `mmu_segmented_region_interlocking_depth`, `filament_diameter`,
  `filament_density`, `machine_max_acceleration_extruding/_travel`,
  `disable_m73` — all `cli`/`cli_opt` declarations in `resolved_config.rs`
  before the asset date); the other 24 are post-gen rot. **The queue count is
  not wrong beyond ticket 98's fix**: only the two mmu keys were pure phantoms
  (already removed, 409 → 407); the other five were already special-ruled in
  ticket 04 as Tier A declaration work and remain owed but real gaps (the
  machine_max pair describe packet 267's missing emission, not missing keys).
  The probe needs a **fourth source** (`ResolvedConfig` `cli`/`cli_opt`
  declarations), not a fifth caveat. Current live inventory re-derived from
  `ConfigSchemaRegistry` + `resolved_config.rs` + manifests + SPEED_KEYS:
  **249 keys**, 78 of the asset's `live=no` rows now live, 9 `live=yes` rows
  gone as rename remnants — handed to ticket 158's triage.
- [157 — Rename the 52 draft packets to `orca-feature-gaps_01`–`52` and record legacy provenance](issues/157-rename-draft-packets-to-orca-feature-gaps-prefix.md)
  — **the 52 legacy draft packets now live at
  `docs/spec_packets/orca-feature-gaps_01`–`_52`, numbered in queue order; zero
  bare-number queue directories remain.** `git mv` preserved history for all
  52; each `packet.spec.md` carries `packet: orca-feature-gaps_<NN>_<slug>` and
  `legacy_id: <old dir> (<P##>)`. Full-name cross-references were rewritten in
  304 files (map, tickets, packet bodies, relative links); the link sweep found
  **zero markdown links to a legacy packet directory** and **17/17 links to
  the new directories resolve**. The `_OLD/253-…` and `_OLD/254-…` archive
  digests were not touched. Ticket 06's bare-number naming rule is marked
  superseded in this map and in its own answer; the derive-from-disk,
  no-reserved-block allocation rule still holds for the prefix (re-derive the
  next free `orca-feature-gaps_<NN>` at authoring time; do not trust a number
  recorded here). Asset:
  [157-asset-packet-provenance-map.md](issues/157-asset-packet-provenance-map.md).

- [179 — Implement filament cost statistics (direct)](issues/179-implement-filament-cost-statistics.md)
  — **closed by direct implementation (2026-11-30) with a Rule-8 live
  differential against installed OrcaSlicer 2.5.1; the `171` blocker dissolved
  at claim time and the ticket's own zero-cost AC wording was falsified and
  amended.** `filament_cost` (whole-list `HOST_RUNTIME_KEYS` `string-list` row,
  kept — no tool-scalar migration) now drives canonical's byte-exact
  `; filament cost = ` and `; total filament cost = ` lines in
  `filament_stats_comment_block` (`crates/slicer-gcode/src/m73.rs`), read from
  `config_source` at the `run.rs` export seam and threaded through
  `DefaultGCodeEmitter::with_filament_costs`. Canonical arithmetic
  (`filament_weight × filament_cost × 0.001`, unrounded total) and the nested
  `weight > 0 && cost > 0` guard are ported and live-diffed (preset 15.99 →
  `0.06`; 25 → `0.10`; 0 → line omitted); zero slots stay `0.00` (Orca case D
  falsified "a zero-cost tool is omitted": final bytes zero-fill). Default
  output byte-identical. **DEV-209** records the presence-guard divergence;
  the `!is_bbl_printers` totals family, the `is_BBL_printer` gate, the
  `GCodeProcessor::process_used_filament` rewrite and the wipe-tower share
  statistics are deferred to [183](issues/183-author-export-statistics-totals-family-and-stats-rewrite.md)
  (Rule 9, facts re-derived at filing). Verification also surfaced a
  pre-existing real-3MF ingest defect (`pnp_cli slice` on `cube_4color.3mf`
  fails at `fan_max_speed`: `expected Percent value, got String`, zero config,
  `build-guests --check` exit 0) which blocked the multi-tool e2e — filed as
  [184](issues/184-typed-config-resolution-rejects-real-wire-spellings.md)
  together with `filament_cost`'s numeric-list rejection. Gates: slicer-gcode
  19 binaries + pnp-cli m73 e2e 5/5 green, workspace clippy/literals/fmt/
  test-quality clean, guests fresh.
- [184 — Typed config resolution rejects real/canonical wire spellings](issues/184-typed-config-resolution-rejects-real-wire-spellings.md)
  — **closed by direct implementation (2026-11-30): `pnp_cli` slices a real
  Orca-exported 3MF again, and the multi-tool `filament_cost` e2e ticket 179 had
  to withdraw is restored green.** Item 1 was a four-defect chain, each
  canonical-grounded: `parse_percent`
  (`crates/slicer-config/src/ingestion.rs`) required a trailing `%` where
  canonical `ConfigOptionPercent::deserialize` makes it optional, so
  `fan_max_speed: ["100", …]` never typed and `validate_extension` rejected the
  unwrapped `String`; a `float_or_percent` literal `max` capped percent
  magnitudes (`overhang_reverse_threshold: 50%` on `[0, 10] mm`, canonical
  `max_literal` applies to the literal only) — fixed with a min-only
  `check_extension_percent_magnitude`; canonical's nullable `nil` sentinel
  (`filament_ironing_speed: ["nil", …]`) stayed a `List` and crashed
  `part-cooling` at finalization — an all-nil numeric declaration is now dropped
  as unset so the registry default applies. Item 2 retyped `filament_cost` from
  `string-list` to `float-list` (canonical `coFloats`; 179's row choice
  superseded) so numeric and Orca string wire both resolve. **Reconciled the
  e2e question:** on the stashed pre-fix tree
  `painted_cube_3mf_reaches_paint_segmentation` was **red** (no environmental
  delta); 179's session simply ran only the m73 binary. Gates: full slicer-config
  suite, pnp-cli m73 e2e 8/8, slicer-gcode m73 11/11, the full slicer-runtime
  e2e binary, workspace clippy/literals/fmt/test-quality, guests fresh. The e2e
  binary also surfaced a *second* pre-existing red — ticket 161's part-cooling
  declarations left two `ORCA_CONFIG_PADDING` rows shadowing registry keys
  (`fan_cooling_layer_time`, `reduce_fan_stop_start_freq`) — fixed by deleting
  the rows the table's own contract says must not exist. Rule 9: no new DEV
  row — the nil drop is a recorded leniency (no per-key nullability model), and
  140's vector honouring / 178's overrides still ride packet 54. Filed
  [185](issues/185-overhang-reverse-threshold-dead-read-and-bound.md) for the
  `overhang_reverse_threshold` dead read / tighter literal bound / wrong base
  that grounding defect 2 exposed.

- [185 — `overhang_reverse_threshold` is a dead advisory read with a tighter-than-canonical literal bound](issues/185-overhang-reverse-threshold-dead-read-and-bound.md)
  — **closed by Rule 1 removal (2026-11-30), not by declaring the feature:**
  canonical's `detect_steep_overhang` (`PerimeterGenerator.cpp`) needs a
  per-loop lower-footprint test in **both** perimeter generators, a
  contour/hole reversal split, the per-loop percent base, and the
  `overhang_reverse_internal_only` / fuzzy-skin arms — new geometry in two
  existing owners, so 185 exercised its own removal option. The
  `arachne-perimeters.toml` row, its `_overhang_reverse_threshold` read, and
  the reconcile-roster row are gone; the key is returned to the queue as
  unimplemented, not counted covered. The removed bound/default (port
  `0.0 mm` / max 10 vs canonical `50%` / `max_literal = 20`) are settled by
  removal; re-adding the key without the decision point is prohibited.
  The canonical feature, including the still-declaration-only
  `overhang_reverse_internal_only` and classic's unread
  `overhang_reverse`/`detect_overhang_wall`, is queued as
  [186](issues/186-author-packet-canonical-steep-overhang-wall-reversal.md);
  the Rule-1 interim exception is named there (key, owner, removal condition)
  per Rule 9.

- [127 — Rule on gyroid-infill's density for solid, top/bottom and bridge surfaces](issues/127-gyroid-bridge-and-solid-fill-density.md)
  — **closed by direct implementation (2026-11-30): gyroid keeps all four
  fill claims, and every role now carries canonical density and width.** The
  ruling separated the accepted ADR-0027 capability (gyroid as the *pattern*
  for top/bottom/bridge) from the defect (one `sparse_infill_density` shared
  by all roles). Exposed top/bottom and internal solid emit at 100% (canonical
  `group_fills` defaults and `stInternalSolid`'s fixed `100.f`); draft packet
  `orca-feature-gaps_14_top-bottom-surface-keys` was amended in place to
  declare `top_surface_density` / `bottom_surface_density` on gyroid and
  replace the constant when it lands. External bridges read `bridge_density`
  / `bridge_flow` / `thick_bridges`, internal bridges the internal triple,
  split on `internal_bridge_areas()` and emitting `InternalBridgeInfill`; the
  thick arm reuses canonical `LayerRegion::bridging_flow` through
  `canonical_bridging_flow`. Every role resolves its own declared width, so
  the four previously inert width declarations are live. The early
  `self.density <= 0` return, which suppressed solid roles at sparse density
  0, is gone. **DEV-115** updated (the divergence is the pattern, not the
  density); **ADR-0027** gained an addendum correcting Decision item 3.
  Verified by `cargo test -p gyroid-infill` (27 tests, 7 new), the runtime
  gyroid parity/claim/partition binaries, the default slice e2e, workspace
  clippy/literals/fmt/test-quality, `build-guests --check` exit 0, and a live
  `pnp_cli slice` with `top_fill_holder = "gyroid-infill"`. The fog patch
  "Gyroid solid-fill density semantics" is retired; the remaining
  top/bottom-density wiring is packet 14's, not a separate ticket.

- [186 — Author packet — canonical steep-overhang wall reversal](issues/186-author-packet-canonical-steep-overhang-wall-reversal.md)
  — **packet authored: `orca-feature-gaps_55_steep-overhang-wall-reversal`
  (`status: draft`, 2026-11-30; revised the same day after a
  `/spec-review --preflight` against the local OrcaSlicer source).** Two-file
  packet (`packet.spec.md` + `implementation-plan.md`, 5 ordered steps, 15
  positive + 3 negative ACs) closing the four-key family ticket 185 returned to
  the queue: canonical `detect_steep_overhang` / `traverse_loops` /
  `traverse_extrusions` / `reorient_perimeters` in **both** holders. Key
  decisions:
  - **One primitive.** A single shared `slicer-core` primitive does the
    canonical work, so the two holders can't drift on the formula.
  - **Width base.** Classic uses the role flow width. Arachne uses the
    emitted per-segment width, because canonical groups arachne paths by
    `path.width`.
  - **Lower footprint.** Canonical's `get_entire_polygons` bbox selection is
    ported verbatim. The per-object previous boundary is unioned before any
    offset.
  - **Arachne second arm.** The whole-wall threshold test plus arachne's
    `0.5 × nozzle` second arm is equivalent to canonical's two arms, so
    there is no path split.
  - **Per-island flags.** Steep flags are per island (canonical's per-`Surface`
    scope) and class-wide.
  - **Arachne detection coverage.** Arachne's class is the raw
    `is_contour_line`. Open lines take part as the hole class and are never
    reversed. All three `only_one_wall_top` push exits share one island flag
    set.
  - **Raft gate.** It joins the no-detect arm, and `g7_reverse` is removed.
  - **Internal-only.** It uses canonical's `erExternalPerimeter` presence,
    proxied by "outer loop with a supported portion" in the detect arm.
  - **Sparse boundary kept (no host change).** `annotate_overhangs`'
    ungrown `current \ previous` area makes "no overhang area" imply "never
    steep above `EPSILON`", and `region.overhang_areas()` tells "boundary
    absent" from "lower layer empty". The first draft's dense-boundary change
    was withdrawn because it rested on a false premise and would have changed
    wave-overhangs' anchoring.
  - **Manifest.** `overhang_reverse_threshold` is restored as canonical
    `float_or_percent` `50%`, min 0, literal max 20, percent magnitudes
    exempt.

  Rule 9 follow-ups:
  [187](issues/187-implement-canonical-fuzzy-skin-overhang-reversal.md)
  (fuzzy-skin forced reversal), [188](issues/188-bring-classic-perimeters-wall-direction-parity.md)
  (classic `wall_direction` base winding),
  [189](issues/189-implement-canonical-overhang-wall-geometric-split.md)
  (`erOverhangPerimeter` / overhang-flow split), and
  [190](issues/190-scope-arachne-two-line-winding-rule-per-island.md)
  (arachne two-line winding rule counted per region instead of per island).
  No code has landed; `/swarm` runs off-map.

- [180 — Author packet — layer slowdown and the canonical layer-time model](issues/180-author-packet-cooling-layer-slowdown-and-layer-time-model.md)
  — **packet authored: `orca-feature-gaps_56_cooling-layer-slowdown-and-layer-time-model`
  (`status: draft`, 2026-11-30; cold preflight PASS).** Two-file packet
  (`packet.spec.md` + `implementation-plan.md`, 18 ACs, 6 steps) porting
  canonical `CoolingBuffer::parse_layer_gcode`'s time model (3D segment length
  ÷ programmed feedrate; travel/retract/z-hop/G4 counted; `_WIPE` and gated
  external-perimeter lines non-adjustable; pre-first-extrusion moves zeroed;
  **no acceleration**) and `calculate_layer_slowdown` /
  `extruder_range_slow_down_non_proportional` /
  `new_feedrate_to_reach_time_stretch` (20 iterations, `×1.001` target,
  strict `>` skip, zero-min proportional arm, min-speed floor), feeding the
  existing fan curve the post-slowdown total. The finalization view gains
  travel, retract, speed-profile and annotation accessors (WIT 1.1.0 → 1.2.0);
  the mutation is composed per-point `SetPointSpeedFactors` (`f_new / base`)
  because a per-point profile replaces the scalar (ADR-0052) and the
  classifier writes profiles before part-cooling runs. Keys:
  `slow_down_for_layer_cooling`, `slow_down_min_speed`,
  `slow_down_layer_time` (+ canonical `max = 1000`), new
  `dont_slow_down_outer_wall`. Scope corrections: `slow_down_layers` stays
  with packet 37 (`GCode::_extrude`, not `CoolingBuffer`); packet 01's
  AC-10/AC-11 are superseded in substance and Phase 2 (158/160) dissolves it.
  Rule 9 follow-ups filed: [191](issues/191-fix-retract-unretract-feedrate-units.md)
  (retract `F` units), [192](issues/192-relax-cooling-slowdown-factor-clamp-and-f-rounding.md)
  (factor clamp / `F` rounding), [193](issues/193-accumulate-cooling-support-layer-flush.md)
  (support-layer flush), [194](issues/194-count-skirt-brim-wipe-tower-and-reconciled-travel-in-layer-time.md)
  (finalization order), [195](issues/195-dont-slow-down-outer-wall-overhang-perimeter-mapping.md)
  (overhang-perimeter mapping). No code has landed; `/swarm` runs off-map.

- [124 — Author packet — sequential printing (print-by-object) and toolhead clearance validation](issues/124-author-packet-sequential-printing-and-toolhead-clearance.md)
  — **feature scope includes by-object emission (ruled 2026-12-01); the earlier
  "validation only" framing is retired.** Two halves: packet
  `orca-feature-gaps_57_sequential-print-clearance-validation` **implemented**
  (cold preflight PASS, full review APPROVED WITH NOTES, Rule 8 differential
  11/11 against OrcaSlicer 2.5.0-beta), and
  [196](issues/196-implement-by-object-emission.md) / packet
  `orca-feature-gaps_58_by-object-emission` **implemented** (2026-12-01: four
  review rounds — the cold reviewers ran the real binary and caught dropped
  skirt/brim entities, cross-instance fan leaks and lost layer-change
  retracts — final full review APPROVED WITH NOTES with no closure-blocking
  findings; Rule 8 differential against OrcaSlicer 2.5.1 in the packet's closure
  record). The validator is
  host-side in `run_slice_shared` beside `validate_printable_height`, not a
  `PrePass::MeshAnalysis` module: the verdict's only consumer is the abort path, a
  mesh-analysis guest gets object ids plus `object-bounds` / `raycast-z-down` /
  `surface-normal-at` and no hull or order, and canonical puts the check in
  `Print::validate`. Five keys become live as `HOST_RUNTIME_KEYS` rows + a typed
  `ResolvedConfig::sequential_print_config()` accessor: `print_sequence`
  (`by layer`/`by object`), `nozzle_height` **2.5**, `extruder_clearance_radius`
  **40**, `_height_to_rod` **40**, `_height_to_lid` **120**; the Postcard layout is
  untouched and the `print_sequence` padding twin is deleted. Ported arithmetic:
  `d = max(2.0, S) − 0.1` (all objects short) else `0.5·R + S − 0.1`; round-join
  inflation at 0.1 mm arc tolerance; one `TooClose` per object at the first earlier
  overlap; vertical deflation `0.5·R + S`; lid/rod/`printable_height` limits with a
  strict Y-overlap test. The fail-closed interim is **removed** (2026-12-01): a
  validated by-object arrangement now emits object-major toolpaths (packet 58's
  emitter driver — `;OBJECT:` markers, inter-object transition to the next
  instance's placed XY bbox centre, per-instance layer count, prime tower forced
  off, row-level fan duty copied per instance). `S = 0` is exact at
  canonical defaults (per-object skirts and `draft_shield` do not exist) and is
  [197](issues/197-compute-object-skirt-offset-in-sequential-validator.md);
  `bed_exclude_area`'s hull test stays with packet
  `orca-feature-gaps_05_wipe-tower-bed-exclude-area`; per-object `extruder` is
  [198](issues/198-implement-per-object-extruder-assignment.md). Also folded into
  this session: `origin/master` merged at `823b44f4` (35 commits: belt work, wasm
  plugin host, proptest 15–17, test-quality), check green, 49 guests rebuilt fresh,
  `check-literals` (5 merge violations fixed) and `check-fmt` (6/62 packages)
  repaired, doc 15 regenerated. No code has landed; `/swarm` runs off-map.

- [199 — Complete the by-object inter-object block](issues/199-inter-object-block-completeness.md)
  — **implemented 2026-12-01 by packet
  `orca-feature-gaps_59_inter-object-block-completeness`.** The transition now
  emits canonical's full `finished_objects > 0` block: lift to
  `max_printed_z + z_hop(incoming tool)` (per-tool, via
  `tool_configs[*].extensions`), boundary retract at `retraction_length` 0.8 /
  `retraction_speed × 60`, first-layer bed and nozzle temperatures with
  `wait=false`, `custom_gcode_sets_temperature` suppression, bed writer-state
  de-dupe (Klipper starts at 0), and `printing_by_object_gcode` with
  `current_object_idx` (bound at every site as canonical persistent state).
  `machine-gcode-emit` owns the template half at the new
  `InjectionSite::ByObjectTransition` (splices before every `;OBJECT:` after the
  first); the emitter keeps the motion half. **M624 is consciously deferred**
  (no Bambu flavor, exclude-object/label-id model, or flush carrier) to
  [203](issues/203-by-object-m624-skip-flush-mask.md); the live differential
  also filed [205](issues/205-by-object-boundary-second-lift.md) (the second
  retract lift), [206](issues/206-by-object-boundary-toolchange-retract-pair.md)
  (toolchange retract pair), [207](issues/207-machine-gcode-emit-layer-marker-by-object.md)
  (118 pre-existing `ERR_MALFORMED_LAYER_MARKER` warnings; final G-code
  well-formed), and [204](issues/204-by-object-multi-extruder-temperature-fan-out.md)
  (multi-extruder fan-out is out of scope without ticket 198). Rule 8 live
  differential (OrcaSlicer 2.5.1): cases 1, 2, 3 and 5 agree on F/total retract,
  first lift, XY target, nozzle line, template, bed absence and Klipper bed sync;
  the recorded deltas are the wipe split (packet 23), second lift (205),
  `M625`/label block (203) and fan reset (200). Gates: workspace
  build/check/clippy, literals 0, fmt 62, test-quality 0, gen-config-docs and
  check-deviations `--check` exit 0, `build-guests --check` exit 0;
  `by_object_transition_tdd` 9, `by_object_emission_tdd` 18, e2e by-object 9,
  `slice_end_to_end` 42, integrated parity 1. Docs/03/15/01, `DEV-103`
  (five unreachable → four) and ADR-0050/0051 amended.
- [158 — Triage all 52 draft packets for architectural drift, SOTA quality gaps, and Phase 2 batching](issues/158-triage-draft-packets-for-drift-and-phase2-batching.md)
  — **no draft packet is activatable as written.** Severity: 14
  `architectural-redesign`, 28 `seam-update`, 6 mechanical, and 4
  dissolve/direct. 01, 39 and 40 dissolve wholly or partly. Eight demote to
  direct implementation, and six fold or merge. 14 systemic drift findings
  (S1–S14) and an 18-batch Phase 2 plan are in the
  [asset](issues/158-asset-packet-drift-triage.md). New hazard: bridge
  classification now runs in `PrePass::Slice`, so later slice mutators leave
  `bridge_areas` stale. 148 must cover this. New rulings are needed: X3
  (holder-only versus 153), X4 (organic substitute) and X5
  (`small_perimeter_threshold`). Filed
  [208](issues/208-wire-first-layer-speeds-into-emitter.md): the first-layer
  speeds are declared but never read.
- [160 — Graduate Phase 2 SOTA packet re-authoring batches](issues/160-graduate-phase2-sota-packet-reauthoring-batches.md)
  — **158's dispositions are approved wholesale, and Phase 2 is graduated
  into 16 tickets, all blocked by 159.**
  - **Authoring tickets:**
    [209](issues/209-reauthor-prime-tower-stack.md) prime tower ·
    [210](issues/210-reauthor-skirt-brim-and-placement-validation.md) skirt/brim + placement ·
    [211](issues/211-reauthor-fuzzy-skin.md) fuzzy skin ·
    [212](issues/212-reauthor-infill-holders.md) infill holders ·
    [213](issues/213-reauthor-support-and-tree-brim.md) support + tree brim ·
    [214](issues/214-reauthor-retraction-and-scarf-seam.md) retraction + scarf seam ·
    [215](issues/215-reauthor-motion-envelope-and-flow-ratios.md) motion + flow ·
    [216](issues/216-reauthor-gcode-output-and-postprocessing.md) output + post-processing ·
    [217](issues/217-reauthor-shell-prepass-and-slice-compensation.md) shell prepass + slice compensation (148) ·
    [218](issues/218-reauthor-interlocking-beams.md) interlocking (148) ·
    [219](issues/219-reauthor-first-layer-and-slow-down-speeds.md) first-layer speeds (absorbs 208).
  - **Direct-implementation tickets:**
    [220](issues/220-direct-emitter-speed-and-stats.md),
    [221](issues/221-direct-config-and-surface-keys.md),
    [222](issues/222-direct-wipe-tower-purge-and-tool-order.md),
    [223](issues/223-direct-bed-mesh-placeholders-and-slicing-mode.md),
    [224](issues/224-restore-canonical-narrow-island-classification.md).
  - **Rulings:**
    - **X3:** holder-only everywhere
      ([ADR-0076](../../adr/0076-pattern-selection-is-holder-only-via-extension-keys.md)).
      `support_base_pattern` is undeclared, and 153's clause is superseded.
    - **X4:** draft packet 44 is deleted. The organic keys belong to
      `support-generation-remediation_07`; the brim pair goes to 213.
    - **X5:** restore canonical narrow-island classification (224).
      `small_perimeter_threshold` returns to its canonical meaning as a speed
      radius (220).
  - **Routing:** 01's residual → 173; X2 `infill_shift_step` → 182.
  - **165/166 keys** stay out until their own tickets assign them.
- [159 — Gate: merge closed `perf-vs-orca` and `proptest-openrscad` into `orca-feature-gaps`](issues/159-gate-merge-closed-perf-and-proptest-into-branch.md)
  — **gate satisfied.** `origin/master` is an ancestor of HEAD.
  `cargo check --all-targets`, `build-guests --check`, `check-literals` and
  `check-fmt` all exit 0.
  The late-merge delta adds no ADRs and no stage changes. It does add:
  - `prepass-support-geometry@2.1.0`, with `print-plane-occupancy`;
  - `overhang-band-width-mm()`;
  - the plugin `gcode-postprocess-plugin` world;
  - the upstream belt-printer, IMEX multi-gantry and general flush-into keys.

  Pointers were added to 209, 210, 211, 213, 214, 215, 216 and 222.
- [148 — Rule the home of the slice-mutating passes](issues/148-rule-slice-mutating-pass-home.md)
  — **slice-mutating features (including core built-ins) are WASM modules on two PrePass seams; Tier-2 `Layer::SlicePostProcess` is retired ([ADR-0077](../../adr/0077-prepass-slice-postprocess-seams-and-multi-mutator-ordering.md)).**
  `PrePass::SliceTransform` (immediately after `PrePass::Slice`, before `OverhangAnnotation` / `ShellClassification` / `PaintSegmentation` / `Support*`) hosts `com.core.conical-overhang` → `com.core.slice-compensation` (coupled XY + EFC) → `com.core.polyhole` and pre-analysis community modules; `PrePass::SlicePostProcess` (last step of PrePass, before Tier-2 `Layer::Perimeters`) hosts `com.core.interlocking-beams` (whole-print directly, no `prepare_print` split), `path_z_updates`, and post-segmentation community modules. Both share whole-print `slicer:prepass-slice-postprocess@1.0.0`, commit module-by-module via `Blackboard::replace_slice_ir`, exempt same-stage `SliceIR.regions.polygons` pipelines from `IrWriteRead` self-cycles, and order via soft `after`/`before` hints + `priority` (`COMMUNITY_PRIORITY_FLOOR = 1000`). Canonical's `lslices_elfoot_uncompensated` is preserved via an optional un-EFC reference footprint on `SliceIR`; `classify_unsupported_bridge_areas` moves from `PrePass::Slice` into `PrePass::ShellClassification`; `PrePass::SlicePostProcess` re-clips sibling fill buckets (`top_solid_fill`, `bottom_solid_fill`, `bridge_areas`, `internal_solid_fill`) on commit; and `STAGE_ORDER` reconciles to `run_prepass`. Platform work is queued in [225 — Author packet: PrePass slice-postprocess seams, multi-mutator soft ordering, bridge relocation, and `STAGE_ORDER` reconciliation](issues/225-author-packet-prepass-slice-postprocess-seams-and-scheduler-ordering.md), gating [217](issues/217-reauthor-shell-prepass-and-slice-compensation.md) and [218](issues/218-reauthor-interlocking-beams.md). Added `Slice transform`, `Slice post-process`, and `Uncompensated reference footprint` to `GLOSSARY.md`.
- [167 — Rule on the input-shaping divergence (`DIV-267-4`) and its six keys](issues/167-rule-on-input-shaping-divergence.md)
  — **Implement & fold into [215](issues/215-reauthor-motion-envelope-and-flow-ratios.md) (`_19→_27`).** Retire draft `DIV-267-4`; add the six scalar-global `input_shaping_*` keys + canonical `GCodeWriter::set_input_shaping` (`GCodeWriter.cpp`) inside `GCode::print_machine_envelope` (`GCode.cpp`, outer gate `emit_machine_limits_to_gcode && (MarlinLegacy | Marlin2 | RRF)`, inner gate `input_shaping_emit && flavor != MarlinLegacy`), unblocking `215`.
- [166 — Queue the pre-snapshot source omissions surfaced by ticket 123](issues/166-queue-pre-snapshot-source-omissions.md)
  — **21 pre-snapshot keys dispositioned** ([asset](issues/166-asset-pre-snapshot-queue-plan.md)): 8 folded into existing tickets (`210` +`combine_brims`, `215` +`brim_flow_ratio` [owner corrected to `crates/slicer-gcode`] / `initial_layer_travel_acceleration` / `initial_layer_travel_jerk`, `209` +`filament_prime_volume` / `filament_cooling_before_tower` / `tool_change_on_wipe_tower`, `147` +`enable_filament_dynamic_map`), 8 filed across 3 new tickets ([226](issues/226-implement-additional-fan-template-placeholders.md) additional-fan placeholders, [227](issues/227-implement-elefant-foot-layers-density.md) `elefant_foot_layers_density`, [228](issues/228-author-packet-p93-z-anti-aliasing.md) `P93` Z Anti-Aliasing), and 5 carried keys reconciled (`211` ripple ×3, `161`/`181` `part_cooling_fan_min_pwm`, `142` `has_filament_switcher`).
- [165 — Audit upstream FFF additions after the 2026-05-19 gap-source snapshot](issues/165-audit-post-snapshot-upstream-additions.md)
  — **95 / 95 Table B keys dispositioned** ([asset](issues/165-asset-post-snapshot-upstream-additions.md), Oracle HEAD `3e1daccd`): 7 live, 4 carried (`212`, `217`, `181`), 24 Rule-3 dead (incl. 3 GIGA parallel-printhead keys), 3 clear-cut OOS (`plugins`, `slicing_pipeline_plugin`, `farthest_point_timelapse`), and **57 surviving in-scope gaps** (16 folded into `173`/`209`/`210`/`212`/`214`/`216`/`220`/`221`/`222`; 41 filed across 7 new tickets: [229](issues/229-implement-lightning-infill-angle-keys.md), [230](issues/230-implement-gyroid-optimized.md), [231](issues/231-author-packet-p94-top-surface-expansion.md) `P94`, [232](issues/232-implement-bedslinger-mass-load-accel-and-weight-limit.md), plus 2026-12-04 HITL cluster rulings: [233](issues/233-author-packet-p95-fast-purge-prime-volume-mode.md) `P95` fast-purge ×3, [234](issues/234-author-packet-p96-virtual-mixed-color-filament-mixer.md) `P96` virtual mixed-color ×8, and [235](issues/235-author-adr-and-packet-p97-multi-nozzle-hotend-changer-engine.md) `P97` 3-tier multi-nozzle engine ×20). Recommends replacing `docs/ORCA_CONFIG_REFERENCE.md` as `gen_config_docs` input with a generated `docs/config/orca-defaults.toml`. Scoped queue target re-derived to **493 keys**.
- [182 — Audit direct-implemented tickets for canonical equivalence (Rule 8)](issues/182-audit-direct-implemented-tickets-for-canonical-equivalence.md)
  — **41-item roster (40 direct-impl tickets + X2 `infill_shift_step`) risk-ranked and top tier live-diffed against installed OrcaSlicer 2.5.1** ([asset](issues/182-asset-direct-impl-canonical-equivalence-audit.md)). Parity confirmed on `#26`, `#42` (canonical itself hardcodes `M572 D0 S`), `#50`, and `#91` (canonical `PostProcessor.cpp` prefixes every line). **6 confirmed divergences filed under Rule 9:** [236](issues/236-fix-infill-shift-step-default-and-pattern-gate.md) (X2 `infill_shift_step`), [237](issues/237-fix-support-line-width-zero-expansion-bypass.md) (`#36` `expand_key` bypass), [238](issues/238-fix-wipe-speed-and-initial-layer-travel-speed-percent-ingestion.md) (`#128` `%` stripped on `wipe_speed`), [239](issues/239-fix-rectilinear-infill-hardcoded-nozzle-diameter.md) (`#34` hardcoded `0.4` nozzle), [240](issues/240-retire-residual-base-speed-in-support-surface-ironing.md) (`#22`/`#168` residual `BASE_SPEED = 50.0` → `F720`), [241](issues/241-fix-minimum-sparse-infill-area-post-wall-inset.md) (`#35` pre-wall-inset area).
- [225 — Author packet: PrePass slice-postprocess seams, multi-mutator soft ordering, bridge relocation, and `STAGE_ORDER` reconciliation](issues/225-author-packet-prepass-slice-postprocess-seams-and-scheduler-ordering.md)
  — **packet implemented: `orca-feature-gaps_60_prepass-slice-postprocess-seams` (`status: implemented`, 2026-12-13; authored 2026-12-06).** Two-file packet implementing all five ADR-0077 deliverables, zero keys. Grounding corrected the ticket: no `run_prepass` function exists (the prepass is a built-in sequence with module stages batched early/late, so `PrePass::SliceTransform` needs a single-stage runner placed inside the built-in sequence); the un-EFC footprint is carried on `SlicedRegion`, not `SliceIR` (323 literals in 123 files); bridge relocation is not a pure move (the classifier reads raw pre-closing slices) so Step 4 measures the delta and applies a canonical-direction rule; `STAGE_ORDER` disagrees with the driver only on `SeamPlanning` / `PaintSegmentation`. Unblocks 217, 218, and 231.
- [170 — Author packet — honeycomb traditional support body holder](issues/170-author-packet-honeycomb-support-body-holder.md)
  — **packet authored and rewritten against ADR-0076 + ADR-0025: `orca-feature-gaps_61_honeycomb-support-body-holder` (`status: draft`, rewritten 2026-12-07; self-contained, `Depends on: None`).** Defines the ADR-0076 holder-only `claim:support-base-fill` / `support_base_fill_holder` extension-key seam (undeclaring `support_base_pattern`, absorbing that slice of packet 53 / [213](issues/213-reauthor-support-and-tree-brim.md)), splits `traditional-support-body` out of `traditional-support`, adds pure `traditional-support-body-honeycomb` backed by a general ungated `slicer_core::fill_honeycomb` kernel, evolves `Layer::SupportPostProcess` to `slicer:layer-support-postprocess@2.0.0` (ADR-0028 Option 1b symmetry), and adds `support-linker` (`claim:support-link`) sharing `crates/slicer-path-connect` with `infill-linker` so `slicer-core` and all non-linker guests stay decoupled (ADR-0025). Canonical's bed-resting first-layer flange (`bottom_z < EPSILON`) is deferred uniformly across all traditional body holders to [242](issues/242-port-traditional-support-base-flange-first-layer.md).
- [181 — Author packet — part-cooling fan-decision family and the FanMover pass](issues/181-author-packet-cooling-fan-decision-family-and-fanmover.md)
  — **packet authored: `orca-feature-gaps_62_part-cooling-fan-family-and-fan-mover` (`status: draft`, 2026-12-07); implementation waits for packet 56.** The packet makes 12 keys live. It adds an `entity_id`-keyed `LayerCollectionIR.point_annotations` side table, with a WIT `push-point-annotation`, emitter roll-forward and an ADR, so the fan switches mid-path at canonical's `pre && cur` segment. `part-cooling` ports `change_extruder_set_fan`: the initial-layer override with its anchored ramp, the gates evaluated after the ramp (only the overhang request is `>`-gated), the auxiliary fan `M106 P2`, and the per-segment OVERHANG / INTERNAL_BRIDGE / SUPP_INTERFACE / IRONING requests with the `overhang_fan_threshold` overlap check. Perimeter producers also stamp `overhang_distance_mm` when the fan consumes it. FanMover becomes the first core `PostPass::TextPostProcess` module, `com.core.fan-mover`, a faithful port of a text pass that splits `G1` lines. Rule 9 tickets filed: [243](issues/243-overhang-fan-overlap-curl-term-and-section-vertices.md) (overlap curl term and section vertices), [244](issues/244-per-tool-part-cooling-fan-family-and-toolchange-reevaluation.md) (per-tool fan family and tool-change re-evaluation), [245](issues/245-machine-level-fan-gcode-housekeeping.md) (header zeroing, force-resume, flavor spellings, `max_additional_fan`). Notes were added to [173](issues/173-author-packet-per-filament-nozzle-chamber-temperature.md) and [189](issues/189-implement-canonical-overhang-wall-geometric-split.md).
- [212 — Re-author infill holders and pattern keys (packets 11(b), 12, 13, 14(b), 21)](issues/212-reauthor-infill-holders.md)
  — **7 packets generated (`status: draft`, 2026-12-10; all legacy files collapsed to the two-file layout):** in-place re-authors `orca-feature-gaps_12_infill-pattern-holder-mapping` (crosshatch/monotonic holders + `claim:internal-solid-fill`, known AC-7 `[FWD]` for `/swarm` per user ruling), `orca-feature-gaps_13_infill-pattern-specific-keys` (lateral-lattice/lateral-honeycomb/locked-zag + X2 `infill_shift_step`), `orca-feature-gaps_14_top-bottom-surface-keys` (six surface fillers holder-only + `center_of_surface_pattern`/`sparse_infill_smooth_factor`/`separated_infills`; internal solid uses canonical `erSolidInfill` snug box), `orca-feature-gaps_21_top-fill-order-and-calibration-order` (fill-order `enum` + `calib_flowrate_topinfill_special_order` + all-vector `order_lock` remap), and `orca-feature-gaps_11_infill-angle-and-multiline-keys` (`fill_multiline` + `align_infill_direction_to_model` + host-published `model_rotation_deg` in `HOST_RUNTIME_KEYS`, 12 readers with `concentric-infill` exempt); plus two `_12` split-offs: `orca-feature-gaps_63_infill-gap-fill` (`infill-gap-fill` + `gap_fill_target`) and `orca-feature-gaps_64_narrow-internal-solid-concentric` (narrow internal-solid split + `FillConcentricInternal` with canonical object-local `(0,0)` seam origin derived from `host::object_bounds` XY center via `Print.hpp::trafo_centered()`, `slicer:ir-handles@2.0.0` + `slicer:layer-infill-postprocess@2.0.0`). Rule 9 tickets filed: [246](issues/246-rule-canonical-default-fill-holders.md)–[267](issues/267-infill-gap-fill-exclude-narrow-internal-solid.md); coordination notes added to [214](issues/214-reauthor-retraction-and-scarf-seam.md), [221](issues/221-direct-config-and-surface-keys.md), and [236](issues/236-fix-infill-shift-step-default-and-pattern-gate.md).
- [213 — Re-author support base/interface/contacts and tree-support brim (packets 53, 15, 16, 17, tree brim pair)](issues/213-reauthor-support-and-tree-brim.md)
  — **5 packets generated (`status: draft`, 2026-12-10; all legacy files collapsed to the two-file layout):** in-place re-authors `orca-feature-gaps_53_support-base-pattern-holder` (shrunk to `traditional-support-body-grid` on packet 61's ADR-0076 `claim:support-base-fill` / `support_base_fill_holder` seam, retiring the old value-keyed selector), `orca-feature-gaps_16_support-interface-fill-claim-holders` (`claim:support-interface-fill` / `support_interface_fill_holder` with `traditional-support` as default rectilinear holder, `traditional-support-interface-grid`, and canonical constant `support_angle + 90°` interface angle), `orca-feature-gaps_15_support-interface-spacing-and-loops` (contact loops only: `support_interface_loop_pattern` + ungated `slicer_core::support_loops::contact_loops` with canonical `circle_distance - 1` unit cushion; X8 spacing default stays on 221 and `-1` mirror is host-side `BOTTOM_AUTO_BASES`), and `orca-feature-gaps_17_support-support-keys` (four keys: `support_critical_regions_only`, `support_remove_small_overhang` with `line_width_mm` dilation, `support_object_first_layer_gap`, `support_bottom_z_distance`; `enforce_support_layers: 0` pinned for 221 X9, `ORCA_CONFIG_PADDING` untouched); plus new `orca-feature-gaps_65_tree-support-brim` (classic-engine `tree_support_auto_brim` + `tree_support_brim_width` in `tree-support-planner`, brimming both fine circles and coarse quads per `TreeSupport::draw_circles`). Rule 9 tickets filed: [268](issues/268-support-interface-concentric-and-remaining-holders.md) (`ipConcentric`/`ipRectilinearInterlaced`/`ipSpiralInset` interface holders) and [269](issues/269-support-critical-regions-only-bottom-bridge-predicate.md) (`support_critical_regions_only` `PrintObject.cpp` `stBottomBridge` read); coordination note added to [221](issues/221-direct-config-and-surface-keys.md).

## Not yet specified

- **Part-cooling canonical parity — 180 authored, 181 next
  ([161](issues/161-canonical-part-cooling-model.md) reopened and re-resolved
  2026-11-28).** The port's fan curve was found to diverge from canonical (PWM
  floor unit and interpolation truncation — both fixed — plus no layer
  slowdown, no travel in the layer-time model, and an incomplete overhang/role
  fan family). [180](issues/180-author-packet-cooling-layer-slowdown-and-layer-time-model.md)
  is **resolved 2026-11-30** by packet
  `orca-feature-gaps_56_cooling-layer-slowdown-and-layer-time-model` (`draft`),
  which ports the canonical layer-time model and slowdown and files 191–195
  for its recorded divergences.
  [181](issues/181-author-packet-cooling-fan-decision-family-and-fanmover.md)
  (fan-decision family + FanMover) is now unblocked and authors packet 57;
  [182](issues/182-audit-direct-implemented-tickets-for-canonical-equivalence.md)
  audits the other direct-implemented tickets under Rule 8.

- **`is_thin_wall` flag drift under master-era config ([163](issues/163-explain-thin-wall-flag-drift-under-master-config.md)).**
  With `detect_thin_wall = true` and `small_perimeter_threshold = 0.8`, the
  merged branch differs from master's old perimeter-spatial baseline by 12
  point flags, although `classify_narrow_island` is unchanged. Now routed to
  [224](issues/224-restore-canonical-narrow-island-classification.md), which
  ports the canonical narrow-island test (160 ruling X5).

- **Post-audit code remediation of questionable "canonicity" and
  master-superseded commits on `orca-feature-gaps` — done 2026-11-26.**
  [152](issues/152-asset-branch-behaviour-audit.md) inventoried the roster,
  [153](issues/153-rule-on-questionable-canonicity-and-superseded-branch-commits.md)
  disposed every item, and the fixes landed before the PR #11 merge. The one
  deferred code deletion is
  [162](issues/162-delete-production-dead-overlay-engine.md), filed as its own
  post-merge ticket. Removed from the fog.

- **Upstreaming `orca-feature-gaps`'s landed code to `master` — done 2026-11-26.**
  PR #11 merged the branch as `4dcc2e32` (9/9 checks green) and the branch was
  fast-forwarded to `origin/master`. Removed from the fog; the 2026-11-23
  "keep it on the branch" ruling is superseded (see Notes ruling 3).

- **Canonical's ordinary-layer sharp-tail append is not modelled, and ticket 115's freeze
  does not model it.** Surfaced by ticket 115's scope correction. The retired
  `support_sharp_tails` key gated the port's *object-bottom* exception only.
  Canonical's `g_config_support_sharp_tails` test proper sits in
  `detect_overhangs`' (`SupportMaterial.cpp`) `else if (auto_normal_support)`
  branch: it walks `layerm->raw_slices`, classifies a slice as a sharp tail when
  it does not `overlaps` the eroded lower layer and its area is below
  `area_thresh_well_supported`, appends the result to `diff_polygons`, and
  accumulates `sharp_tails_height` for the extend-higher pass
  (`SupportMaterial.cpp` / `TreeSupport.cpp` — tree support reads
  `config_detect_sharp_tails` and the `is_auto && g_config_support_sharp_tails`
  entry). This port's `detect_support_contacts`
  (`crates/slicer-core/src/algos/overhang_annotation.rs`) has no `raw_slices`
  equivalent and no `sharp_tails_height` accumulator, and the tree-support
  planner passes `is_sharp_tail: false` unconditionally
  (`modules/core-modules/tree-support-planner/src/lib.rs`, `OverhangContext`).
  The fog is whether any FFF queue feature needs it: it changes where ordinary
  thin-tip contacts appear on non-bottom layers and how far tree support
  sharp-tail roofs extend upward. Ticketable when a packet touches
  ordinary-layer contact geometry or tree-support roof placement; not before,
  since no queue key reads it and freezing the constant ON is canonical's own
  state.

- **The time-lapse gate has two open clauses waiting on other work.** Surfaced by
  ticket 27, recorded as `DEV-168`. `machine-gcode-emit` now gates
  `time_lapse_gcode` on `printer_structure`, but canonical's gate is
  `(is_i3 && !spiral_vase) || is_multi_extruder` and this port can express
  neither trailing term: it has no spiral mode (`spiral_mode` is adopted by
  draft packet `orca-feature-gaps_25_spiral-vase-modes`, not yet implemented), and no
  extruder-count key reaches a `PostPass` module, so `is_multi_extruder` is
  approximated by "this print performs a toolchange". Draft packet
  `orca-feature-gaps_25_spiral-vase-modes` inherits the obligation to extend the gate when it
  lands; whether a printer-level
  extruder count should reach the postpass seam is a config-surface question for
  the extruder/nozzle packets. Fog until one of them picks it up.

- **Does the prepass seam plan emit one entry per painted variant?** Surfaced
  by ticket 102 (aligned painted slices take the `seam-placer` code-6 degraded
  fallback once per painted region per layer — walls preserved, local candidate
  chosen; one warn per region per layer, ~125 on cube_4color, non-fatal since
  the dispatch fix). Re-phrased by [155](issues/155-asset-layer-prep-and-feedrate-regrounding.md)
  § A6.2 (2026-11-26): the original *cause* — "the plan cannot represent painted
  variants" — **no longer holds**. `SeamPlanIR` entries are one per
  `(layer, object, region, variant_chain)` full identity with
  `duplicate_region_key` rejecting same-`RegionKey` duplicates
  (`crates/slicer-ir/src/slice_ir.rs`), and ADR-0073 extends full-chain identity
  to `SupportAnalysisIR::family_assignments`. What remains unmeasured is the
  **producer**: whether `PrePass::SeamPlanning` emits per-chain entries or only
  per base region (ticket 102 observed plan keys at `chain []`). Verify the
  producer first; the fix shape (plan per painted variant, or teach the placer to
  key the base region's plan entry) is geometry work — queue-sized, not a rename
  follow-up. Fog until a packet picks it up.
- **Degraded module errors don't surface in slice stats.** The wasm
  dispatch's `fatal=false` warn is a log line only; `SliceEventCollector`
  never hears it, so a slice carried entirely on degraded fallbacks still
  reports `degraded: false` / `non_fatal_error_count: 0`. Observability
  gap only (docs/09 §Required Events); pair it with the seam-plan fix
  above when that packets.

- **Object-footprint validation against `bed_exclude_area` — graduated into
  draft packet 256 (removed from the fog, 2026-11-26).** Surfaced by ticket 11:
  canonical `Print::validate` intersects each model volume's 2D convex hull with
  the exclusion polygon (fatal, `Print.cpp`); ticket 11's packet originally wired
  the wipe-tower rectangle instead and recorded the object-hull check as a gap.
  The "whether to build the object-side check, and where" question is now
  **decided**: `5dabd0ed`/`616ff273`'s re-authored `orca-feature-gaps_05_wipe-tower-bed-exclude-area`
  builds it as a new `print-validator` core module at `PrePass::MeshAnalysis`
  (fatal on object-footprint intrusion), folding `start_end_points` as the
  travel-path decision point. **Seam split settled 2026-11-30 by
  [124](issues/124-author-packet-sequential-printing-and-toolhead-clearance.md):**
  the sequential-clearance validator is host-side in `run_slice_shared` (packet
  `orca-feature-gaps_57_...`), because the exclusion polygon probe is a
  host-service-backed module decision while the hull-separation math has no guest
  surface. If packet 05 lands first, extend packet 57's pass with the exclusion
  polygon in the same pre-slice gate so the two validators do not drift.
- **How far the per-tool config axis must reach into geometry — graduated to
  tickets [171](issues/171-author-packet-two-tier-extruder-and-tool-config-model.md)
  and [172](issues/172-triage-tier-d-per-filament-keys-into-packets.md)
  (removed from fog, 2026-11-27).** Settled by
  [125 — Rule on the port's per-tool (filament / extruder) config model](issues/125-rule-per-tool-config-model.md)
  and [ADR-0075](../../adr/0075-two-tier-extruder-and-tool-config-model.md).
  [172](issues/172-triage-tier-d-per-filament-keys-into-packets.md) is resolved
  (Tier D emptied; see Decisions so far);
  [171](issues/171-author-packet-two-tier-extruder-and-tool-config-model.md)'s
  packet 54 is authored and awaits implementation.
- **Hole-loop identification in the wall IR.** Surfaced by ticket 14's
  authoring: canonical `fuzzy_skin = "hole"` / `"all"` (contour+hole) cannot
  be wired because `LoopType` has no `Hole` variant and classic-perimeters
  emits hole boundaries as `LoopType::Outer` at `perimeter_index 0` —
  indistinguishable from the contour. Packet 259 records `hole` as inert and
  `all` as degrading to `external`. Whether the IR gains a `LoopType::Hole`
  variant (or hole metadata on `WallLoop`) — and which consumers beyond
  fuzzy-skin would use it — is queue-sized IR work, not a queue packet;
  fog until a packet or IR effort picks it up.
- **Support-interface pattern dispatch and angle specialization.** Surfaced by
  ticket 18's authoring: canonical `support_interface_pattern` selects the
  interface filler through `SupportParameters`' `contact_fill_pattern` branch
  order (grid→`FillGrid`, interlaced→`FillRectilinear` with ±45° alternation,
  auto-with-zero-gap→`FillConcentric`, density>0.95→`FillRectilinear`, else
  `ipSupportBase` — a `FillSupportBase : FillRectilinear` filler) plus the
  per-pattern angles in `support_interface_angle()` (snug −45°, interlaced
  ±45°, grid = `base_angle`, auto/concentric = `interface_angle`). The port's
  interface generator is a single scan-line path with a universal 90°-per-layer
  alternation; the pre-split packet 260 (now `260a`/`260b`) declared the enum
  with-gap. The dispatch is now specced in `orca-feature-gaps_16_support-interface-fill-claim-holders`
  (`claim:support-interface-fill` concentric/grid/interlaced modules, split
  `f60e2d84`); the residual fog is the per-pattern `support_interface_angle()`
  semantics — check whether 260b carries them at its activation. Fog until then.
- **Contact-loop interface generation (`support_interface_loop_pattern`).**
  Surfaced by ticket 18's authoring: canonical's `LoopInterfaceProcessor`
  (`n_contact_loops = value ? 1 : 0` in `generate_support_toolpaths`,
  `SupportMaterial::has_contact_loops`) prints the top contact layer of
  supports as concentric loops; the port has no contact-loop generator at all
  (the pre-split packet 260 declared the coBool with-gap, default false). Picked
  up by `orca-feature-gaps_15_support-interface-spacing-and-loops` (split `f60e2d84`), which
  builds the contact-loop pass in both renderers — queue-sized geometry as it
  was, now owned. Fog retired to that packet (2026-11-26); verify at its
  activation.
- **Traditional-family raft handling is absent.** Surfaced by ticket 19's
  authoring: `traditional-support-planner` declares no raft keys and emits no
  `RaftPlan`, and `traditional-support` has no raft handling — raft is
  tree-family-only in this port (canonical supports raft for both families).
  (Updated 2026-11-26: packet 261 was **removed** — `59f21d36` absorbed its two
  keys into packet 240's raft work, and they are now implemented in
  `modules/core-modules/raft-default/` (`102719b6`), not declared in any planner
  manifest.) Whether the traditional family gains raft handling — and where the
  keys would be declared if it does — is a port-state question for the raft
  geometry work (archived packets `_OLD/240a-support-raft-substrate` /
  `_OLD/240b-support-raft-module`, both `implemented`) and for P13
  (`raft_first_layer_expansion`); fog until one of them picks it up.
- **Extra-internal-solid-fill machinery (`infill_only_where_needed`).** Surfaced
  by ticket 17's authoring: canonical `group_fills` produces an extra internal
  solid fill when internal voids exist and no `stInternalSolid` fill absorbed
  them, reading `top_surface_pattern` (monotonic/monotonicline → that pattern,
  else rectilinear) at fixed density 100. The port has no such pass (no
  `infill_only_where_needed` / `infill_every_layers` machinery). Whether the
  port gains the pass — and where — is queue-sized; fog until a packet picks it
  up.

- **Support ironing irons the wrong subject.** Surfaced by ticket 22's
  authoring: canonical irons the support **top contact (interface) layer**'s
  polygons — `generate_support_toolpaths` captures
  `top_contact_layer.polygons_to_extrude()` inside the `top_interfaces` arm and
  fills them at `erIroning`. The port's `support-surface-ironing` module runs at
  `Layer::SupportPostProcess`, and `LayerModule::run_support_postprocess`
  (`crates/slicer-sdk/src/traits.rs`) hands it only `&[SliceRegionView]` — there
  is no support-interface geometry at that seam to select — so it scan-fills
  every slice-region polygon it receives and pushes the result as support paths.
  Ticket 22's answer records this (`DIV-267-A`/`DIV-267-B`) rather than changing
  it: the direct implementation moves the gate's *key*, not the gate's
  *subject*, and rewriting the subject would change output for everyone already
  using the feature under a change whose claim is default-path identity. Closing
  it means carrying support contact/interface polygons across the WIT boundary
  to a `SupportPostProcess` module — an IR field plus a WIT accessor, so
  queue-sized geometry/contract work. Note this makes P15 a **key-parity**
  packet only; nobody should read the queue's `support_ironing` coverage as
  geometry parity. Fog until a packet picks it up; the neighbouring
  support-interface work (packet `orca-feature-gaps_16_support-interface-fill-claim-holders`)
  is the natural host, and the returned-to-queue `support_ironing_pattern`
  claim seam should be scoped with it.
- **Exact canonical relative ironing-angle parity.** The P14 packet's top module
   reads the shared `infill_direction` input as its base angle (packet 266,
   `DIV-266-B`), so the residual gap is the per-region rotation template
   canonical folds into the solid fill's own direction — the region view has no
   solid-infill direction or rotation-template metadata. Whether the IR gains
   the canonical base direction, and which other ironing consumers use it, is
   future IR/geometry work; fog until a packet picks it up.
- **The filament-change travel path (`start_end_points`) — picked up by draft
  packet 256 (fog retired, 2026-11-26).** Surfaced by ticket
  40's authoring: canonical's `get_path_of_change_filament` (`GCode.cpp`)
  computes the three `travel_point_*` placeholders for `change_filament_gcode`
  from `start_end_points` + `bed_exclude_area` + object bounding boxes, and
  returns the safe default path when `bed_exclude_area.size() != 4`. The key
  was returned to the queue as unimplemented (tier-table row annotated), because
  wiring it alone would be declaration-only until packet 256's
  `bed_exclude_area` implementation lands and the path computation needs object
  bounding boxes at a seam that reaches the postpass substitution. Packet 256's
  second re-author (`5dabd0ed`, 2026-09-05) **folded the key in as the
  travel-path decision point**, so the residual substitution-schema work is 256's
  scope at activation — re-check the tier-table row then.

- **`brim_use_efc_outline` is unblocked on one axis and still blocked on the other.**
  Surfaced by ticket 93. The key is currently `shed-to-queue` in
  [`key-correction-inventory.md`](issues/key-correction-inventory.md) as a packet-257
  rule-1 violation. It needs two things: elephant-foot geometry to exist, and the brim
  to follow the object contour. Packet 303 supplies the first. The second is ticket
  12's recorded bbox-vs-contour divergence — `skirt-brim`'s `generate_brim_entities`
  builds loops from a **bounding box**, so the object outline (compensated or not)
  never reaches the brim. Consequence: packet 303 deliberately stores no
  uncompensated footprint (canonical's `lslices_elfoot_uncompensated`) and **no
  observable behaviour differs** because of it. Owner stays `skirt-brim` per ticket
  04. The second axis is now specced: `orca-feature-gaps_06_brim-type-and-object-gap` (split
  `c6cbab2d`) builds the per-object contour brim. Fog until 257a and packet 303
  land; the re-file should fold into or sequence after them.


- **[214 — Re-author retraction emitter and scarf/slope seam](issues/214-reauthor-retraction-and-scarf-seam.md)** (2026-12-25) — Re-authored packets `_22`, `_23`, `_31`, `_32` into two-file SOTA format on ADR-0075 `HOST_RUNTIME_KEYS` + `VectorScope::{Extruder,Tool}`, zero new typed `ResolvedConfig` fields; Rule 9 deferrals filed as [286](issues/286-imex-gantry-switch-retraction-synthesis.md)–[288](issues/288-spiral-zhop-helical-moves-and-continuous-seam-overhang.md).
- **[216 — Re-author G-code output modes, arc fitting and PressureEqualizer](issues/216-reauthor-gcode-output-and-postprocessing.md)** (2026-12-25) — Re-authored packets `_24` (dropped live `gcode_flavor`, folded `gcode_skip_config_block`, keyed labels on packet 58 `;OBJECT:<id>`), `_25` (`spiral_vase` alias + `selector: true`), `_30` (`resolution` dissolved, `enable_arc_fitting` ArcFitter), and `_36` (`com.core.pressure-equalizer` on `PostPass::GCodePostProcess`); Rule 9 deferrals filed as [281](issues/281-strict-unknown-gcode-flavor-rejection.md)–[285](issues/285-arc-fitting-fanout-and-estimator-raw-g2-g3.md).
- **[217 — Re-author shell-classification prepass and slice compensation](issues/217-reauthor-shell-prepass-and-slice-compensation.md)** (2026-12-25) — Re-authored packets `_43`, `_45`, `_48` (`_48(b)` counterbore), `_49` (merged `_51` coupled XY + EFC), `_50`, and retired `_51` (`superseded_by: _49`) on ADR-0077 `PrePass::SliceTransform`; Rule 9 deferrals filed as [270](issues/270-prepass-slice-postprocess-per-region-config-view.md), [277](issues/277-counterbore-chbfilled-upper-layer-solid-support.md)–[280](issues/280-infill-combination-pattern-clearance-multiplier.md).
- **[218 — Re-author interlocking beams](issues/218-reauthor-interlocking-beams.md)** (2026-12-25) — Re-authored packet `_52` onto ADR-0077 `PrePass::SlicePostProcess` (`com.core.interlocking-beams`), fixing `DilationKernel` / `VoxelUtils::toGridCoord` oracle bugs and re-deriving the `interlocking_beam` rename blast radius; Rule 9 deferrals filed as [270](issues/270-prepass-slice-postprocess-per-region-config-view.md), [275](issues/275-interlocking-beams-physical-extruder-pair-check.md)–[276](issues/276-evaluate-post-interlock-seam-planning.md).
- **[219 — Re-author first-layer and slow-down speeds](issues/219-reauthor-first-layer-and-slow-down-speeds.md)** (2026-12-25) — Re-authored packet `_37` (absorbing [208](issues/208-wire-first-layer-speeds-into-emitter.md)) with `HOST_RUNTIME_KEYS` `slow_down_layers`, live `support_raft_layers` offset, and per-layer postpass travel feedrate; Rule 9 deferrals filed as [271](issues/271-per-extruder-initial-layer-speeds-vector-scope.md)–[274](issues/274-post-blend-filament-max-volumetric-speed-cap.md).
- **Infill architecture HITL rulings (2026-12-25):** [246](issues/246-rule-canonical-default-fill-holders.md) (adopt canonical defaults in dedicated post-`_14` cutover commit), [259](issues/259-connected-body-prepass-for-separated-infills.md) (union-find connected-body bboxes in host `PrePass::ShellClassification` + short ADR), [260](issues/260-sparse-role-holders-for-surface-fillers-and-smoothing.md) (extend the 5 packet-14 modules with `claim:sparse-fill`, `slicer_core::corner_smoothing` on sparse only, 50% density linker split), [261](issues/261-reversible-infill-linker-bypass.md) (keep order-lock bypass unless Rule 8 differential shows >5% travel regression), [264](issues/264-narrow-internal-solid-split-across-sibling-regions.md) (shared host fill-equivalence grouping pass for `264`/`249`/`251`).

- **[173 — Per-filament nozzle / chamber temperature (packet 66)](issues/173-author-packet-per-filament-nozzle-chamber-temperature.md)** (2026-12-26) — Authored two-file draft packet `orca-feature-gaps_66_per-filament-nozzle-chamber-temperature` (13 keys in `machine-gcode-emit.toml`, zero WIT/IR bump; retires `DIV-A` and dissolved packet `_01`; unblocked [209](issues/209-reauthor-prime-tower-stack.md)); Rule 9 deferrals filed as [289](issues/289-reconcile-gcode-flavor-temperature-formatting.md)–[291](issues/291-preview-metadata-vitrification-and-bed-type.md).
- **[215 — Re-author machine envelope, motion, input shaping & flow ratios](issues/215-reauthor-motion-envelope-and-flow-ratios.md)** (2026-12-26) — Re-authored `_27` (absorbing `_19` + 6 `input_shaping_*` keys, retiring `DIV-267-4`), `_33` (absorbing `_34` + `brim_flow_ratio`, PCHIP SAFC, deleting 9 padding twins), `_35`, and `_38` into two-file SOTA layout; Rule 9 deferrals filed as [292](issues/292-short-travel-acceleration-and-jerk-overrides.md)–[299](issues/299-machine-max-stride2-vector-scope-follow-up.md).
- **[209 — Re-author prime-tower stack](issues/209-reauthor-prime-tower-stack.md)** (2026-12-26) — Re-authored `_20` (absorbing `_02` + `05(b)` + `filament_prime_volume` + `tool_change_on_wipe_tower` + `wait_for_temp_on_wipe_tower`), `_03` (re-seamed onto existing `machine-gcode-emit` + packet 66), and `_04` into two-file SOTA layout (landing order `66 → 20 → 03 → 04`); Rule 9 deferrals filed as [290](issues/290-single-extruder-multi-material-gating.md), [302](issues/302-prime-tower-deferred-keys-and-mmu-load-unload.md).
- **[139 — Multimaterial ooze prevention (packet 71)](issues/139-author-packet-p42-ooze-prevention-refiled.md)** (2026-12-26) — Authored two-file draft packet `orca-feature-gaps_71_multimaterial-ooze-prevention` (5 keys on `HOST_RUNTIME_KEYS`, depends on `_54` + `_66`, reuses `estimate_print_with_elapsed`); Rule 9 deferrals filed as [290](issues/290-single-extruder-multi-material-gating.md), [300](issues/300-printer-notes-xl-m104-1-and-physical-extruder-map-preheat.md)–[301](issues/301-print-start-first-layer-extruder-temperatures-ooze-standby.md).
- **[138 — Bed-temperature formula & multi-bed gate (packet 70)](issues/138-author-packet-p38-bed-temperature-selection-refiled.md)** (2026-12-26) — Authored two-file draft packet `orca-feature-gaps_70_bed-temperature-selection-multi-bed-gate` (15 keys on `HOST_RUNTIME_KEYS`, `slicer-ir/src/bed_temp.rs` + pre-slice gate + layer-2 `M140` + `machine-gcode-emit`); Rule 9 deferrals filed as [289](issues/289-reconcile-gcode-flavor-temperature-formatting.md), [291](issues/291-preview-metadata-vitrification-and-bed-type.md), [294](issues/294-bambu-m1003-power-loss-recovery-and-vendor-bed-gate.md), [303](issues/303-retire-legacy-bed-temperature-initial-layer-single-manifest-key.md).

- **[119 — MMU hardware & wipe-tower keys (packet 67)](issues/119-author-packet-p21-mmu-hardware-wipe-tower-refiled.md)** (2026-12-26) — Authored two-file draft packet `orca-feature-gaps_67_mmu-hardware-wipe-tower` (24 active keys across `machine-gcode-emit` + `wipe-tower`, zero new modules/WIT/IR bumps; migrates `filament_minimal_purge_on_wipe_tower` to scalar `float` `vector_scope = "tool"`; closes `_20`'s `wait_for_temp_on_wipe_tower && !single_extruder_multi_material` guard; excludes Type1-only `filament_change_length`; landing order `66 → 20 → 03 → 04 → 67`); Rule 9 deferrals filed as [307](issues/307-filament-change-length-type1-dual-nozzle.md)–[311](issues/311-lift-semm-raw-commands-into-typed-gcode-command-variants.md).
- **[136 — Per-extruder identity, geometry & tool map (packet 68)](issues/136-author-packet-p32-per-extruder-keys-refiled.md)** (2026-12-26) — Authored two-file draft packet `orca-feature-gaps_68_per-extruder-identity-geometry-tool-map` (`extruder_offset` + `physical_extruder_map` on `HOST_RUNTIME_KEYS`, `printer_extruder_id` reconciled live, 3 FilamentGroup-only keys shed); Rule 9 deferrals filed as [304](issues/304-multi-nozzle-filament-grouping-and-extruder-variants.md)–[306](issues/306-wipe-tower-precool-physical-tool-target.md).

- **[137 — Extruder / nozzle HRC, type & volume keys (packet 69)](issues/137-author-packet-p34-nozzle-keys-refiled.md)** (2026-12-26) — Authored two-file draft packet `orca-feature-gaps_69_extruder-nozzle-keys` (`nozzle_hrc`, `nozzle_type`, `required_nozzle_HRC` on `HOST_RUNTIME_KEYS`, non-fatal `ProgressEventType::SliceWarning` bumping JSONL schema `1.5.0 → 1.6.0`, zero WIT/IR/guest changes); sheds `nozzle_volume` to [312](issues/312-per-extruder-nozzle-volume-flush-attribution.md).
- **[233 — Author packet P95 — Multimaterial / Prime tower — fast-purge (`prime_volume_mode`) (packet 72)](issues/233-author-packet-p95-fast-purge-prime-volume-mode.md)** (2026-12-26) — Authored two-file draft packet [`orca-feature-gaps_72_fast-purge-prime-volume-mode`](../../spec_packets/orca-feature-gaps_72_fast-purge-prime-volume-mode/packet.spec.md) (`status: draft`, 3 keys, zero declaration-only, zero `ORCA_CONFIG_PADDING` edits, all `config_block = false` matching `GCode.cpp::GCode::append_full_config` `banned_keys`). Co-declares `prime_volume_mode` (`Default`/`Saving`/`Fast`, `vector_scope = "none"`, `WHOLE_PRINT_ONLY`) across `wipe-tower` and `machine-gcode-emit`; declares `flush_multiplier_fast` (`float`, `1.2`, `min = 0.0`, **`vector_scope = "extruder"`** — oracle correction from ticket prose `"tool"`, indexed via `extruder_for_tool`) on `wipe-tower`; declares `filament_flush_temp_fast` (`int`, `0`, `[0, 1500]`, `vector_scope = "tool"`) on `machine-gcode-emit` driving canonical derived `[flush_temperatures]` / `[flush_temperatures[i]]` (`0` → `nozzle_temperature_range_high`). Oracle correction: `GCode.cpp` toolchange read site is `WipeTowerIntegration::append_tcr` (not `tool_change`). `Saving` overrides prime volume to `15.0` mm³ without altering `flush_multiplier`; `Default` stays byte-identical including `CONFIG_BLOCK`. Depends on packet `54` (`implemented`), packet `66` (`draft`), and recommended packet `20` (`draft`). Rule 9 deferrals filed as [315](issues/315-align-flush-multiplier-extruder-scope-and-multi-block-matrix.md), [316](issues/316-minimum-flush-extruder-reordering-and-predump-matrix-scaling.md), [317](issues/317-dual-channel-wipe-volume-and-tower-footprint-estimation.md), and [318](issues/318-multi-nozzle-variant-slot-flush-temp-fast-indexing.md).
- **[Packet 62 merged — Part-cooling fan family & `FanMover` (`db047754`)](../../spec_packets/orca-feature-gaps_62_part-cooling-fan-family-and-fan-mover/packet.spec.md)** (2026-12-26) — Implemented & merged to `master` (30 core modules): ADR-0080 `point_annotations` side table (`finalization-output-builder@1.4.0`), part-cooling fan overrides/ramps/auxiliary fan, perimeter overhang stamping, and `com.core.fan-mover` (`TextPostProcess`). Rule 8 live differential against OrcaSlicer 2.5.1 passed with zero unrecorded divergences (closing `[FWD]` without a new ticket).
- **[231 — Author packet P94 — Quality / Top surface — top-surface expansion (packet 73)](issues/231-author-packet-p94-top-surface-expansion.md)** (2026-12-26) — Authored two-file draft packet [`orca-feature-gaps_73_top-surface-expansion`](../../spec_packets/orca-feature-gaps_73_top-surface-expansion/packet.spec.md) (`status: draft`, 3 keys on `HOST_RUNTIME_KEYS`, zero declaration-only, zero `ORCA_CONFIG_PADDING` collisions, zero `SliceIR`/WIT bumps, byte-identical default `0.0`). Oracle corrections: `top_surface_expansion` is `coFloat` mm (not `coBool`), all 3 keys belong to `PrintRegionConfig` (`SCOPE_PRINT`), and `LayerRegion.cpp` has zero read sites (`PrintObject.cpp::detect_surfaces_type` + `PerimeterGenerator.cpp`). Adds ungated `crates/slicer-core/src/algos/top_surface_expansion.rs`, wires Pass-1 expansion in `PrePass::ShellClassification`, and wires `top_fill_replaces_inner_walls` in `classic-perimeters` & `arachne-perimeters`. Rule 9 deferrals filed as [319](issues/319-centralize-enum-domain-validation-in-validate-extension.md) and [320](issues/320-align-small-crack-threshold-and-arachne-bridge-exclusion.md).
- **[228 — Author packet P93 — Quality / Precision — Z Anti-Aliasing (ZAA) (packet 74)](issues/228-author-packet-p93-z-anti-aliasing.md)** (2026-12-26) — Authored two-file Tier-C draft packet [`orca-feature-gaps_74_z-anti-aliasing`](../../spec_packets/orca-feature-gaps_74_z-anti-aliasing/packet.spec.md) (`status: draft`, 4/4 `HOST_RUNTIME_KEYS` wired, zero declaration-only, zero padding twins): canonical `compute_slice_z` across all 7 `layer_sample_plane_z` sites, `zaa_dont_alternate_fill_direction` in `monotonic-infill`, and new `com.core.z-anti-aliasing` on `PostPass::LayerFinalization` (NOT `PrePass::SlicePostProcess::path_z_updates`). Embeds gating ADR design (`raycast-z-up-hit` / `raycast-z-up-hit-batch`, `finalization-layer-finalization@1.5.0` `SetContouredPathPoints` + `config-for-region`, volumetric `flow_factor`), records canonical `zaa_minimize_perimeter_height` tooltip-vs-code inversion (`35° < slope_degrees`), and files Rule 9 deferrals [321](issues/321-zaa-dont-alternate-fill-direction-ironing-and-rectilinear.md)–[325](issues/325-multi-instance-mesh-ir-validation-for-zaa.md).
- **[Packet 66 merged — Per-filament nozzle & chamber temperature (`a2e41166`)](../../spec_packets/orca-feature-gaps_66_per-filament-nozzle-chamber-temperature/packet.spec.md)** (2026-12-27) — Implemented & merged to `master` (13 keys in `machine-gcode-emit`, layer-2 per-tool transition in `crates/slicer-gcode/src/emit.rs`, `[key[i]]` vector-indexed placeholders, chamber & exhaust fan parity, `CONFIG_BLOCK` comma-separated bool-list fix from Rule 8 D10 against OrcaSlicer 2.5.1). Unblocks `_20`, `_03`, `_04`, `_67`, `_71`, `_72`. Rule 9 deferrals filed as [329](issues/329-reconcile-gcode-flavor-set-temperature-with-canonical.md), [330](issues/330-wire-semm-gating-on-layer2-and-non-tower-toolchange-m104.md), and [331](issues/331-expose-filament-vitrification-temperature-statistics-metadata.md).
- **[Packet 13 merged — Infill pattern-specific keys (`2dd8b467`)](../../spec_packets/orca-feature-gaps_13_infill-pattern-specific-keys/packet.spec.md)** (2026-12-27) — Implemented & merged to `master` (34 core modules): added `com.core.lateral-lattice-infill`, `com.core.lateral-honeycomb-infill`, and `com.core.locked-zag-infill` (`claim:sparse-fill` holders, all `wasm-guest`-enabled and verified under `pnp-wasm` `wasm32-unknown-unknown`), moved `infill_shift_step` from `rectilinear-infill` to `locked-zag-infill` (closing X2 / ticket 236), and recorded Rule 8 live differential against OrcaSlicer 2.5.1. Rule 9 deferral filed as [332](issues/332-gyroid-infill-property-tests-fill-expolygon-arity.md).
- **[Packet 70 merged — Bed-temperature formula & multi-bed gate (`4623c2f2`)](../../spec_packets/orca-feature-gaps_70_bed-temperature-selection-multi-bed-gate/packet.spec.md)** (2026-12-28) — Implemented & merged to `master`: 15 `HOST_RUNTIME_KEYS` (`curr_bed_type`, `bed_temperature_formula`, `support_multi_bed_types`, 12 plate vectors), `slicer-ir/src/bed_temp.rs`, pre-slice multi-bed gate, layer-2 `M140` transition & `machine-gcode-emit` plate selection/placeholders, verified alongside Packet `66` and `pnp-wasm` with 17-case Rule 8 differential against OrcaSlicer 2.5.1. Rule 9 deferrals already tracked as [289](issues/289-reconcile-gcode-flavor-temperature-formatting.md), [291](issues/291-preview-metadata-vitrification-and-bed-type.md), [294](issues/294-bambu-m1003-power-loss-recovery-and-vendor-bed-gate.md), and [303](issues/303-retire-legacy-bed-temperature-initial-layer-single-manifest-key.md).
- **[Packet 68 merged — Per-extruder identity, geometry & tool map (`a6913be0`)](../../spec_packets/orca-feature-gaps_68_per-extruder-identity-geometry-tool-map/packet.spec.md)** (2026-12-28) — Implemented & merged to `master`: `extruder_offset` and `physical_extruder_map` on `HOST_RUNTIME_KEYS` (81 rows), `DefaultGCodeEmitter` XY offset shifting + mid-layer continuity move + physical tool remapping, `CONFIG_BLOCK` reconstruction, and Rule 8 D1–D7 live differential against OrcaSlicer 2.5.1. Rule 9 deferrals already tracked as [300](issues/300-printer-notes-xl-m104-1-and-physical-extruder-map-preheat.md), [304](issues/304-multi-nozzle-filament-grouping-and-extruder-variants.md)–[306](issues/306-wipe-tower-precool-physical-tool-target.md).
- **[Packet 20 merged — Prime-tower body parity (`8cffe700`)](../../spec_packets/orca-feature-gaps_20_prime-tower-body-parity/packet.spec.md)** (2026-12-28) — Implemented & merged to `master` (absorbing `_02` + `05(b)` + `filament_prime_volume` + `tool_change_on_wipe_tower` + `wait_for_temp_on_wipe_tower`; unblocks `_03`, `_04`, `_67`, `_72`): backward-max tower depth planning, auto brim `-1`, framework/skip-points/smooth-timelapse parity, pre-toolchange tower travel, preheat/blocking temp wait, and 12-case Rule 8 live differential against OrcaSlicer 2.5.1. Rule 9 deferrals overlap [290](issues/290-single-extruder-multi-material-gating.md) and [302](issues/302-prime-tower-deferred-keys-and-mmu-load-unload.md).
- **[Packet 69 merged — Extruder / nozzle HRC & type compatibility (`913fc23a`)](../../spec_packets/orca-feature-gaps_69_extruder-nozzle-keys/packet.spec.md)** (2026-12-28) — Implemented & merged to `master`: `nozzle_hrc`, `nozzle_type`, `required_nozzle_HRC` on `HOST_RUNTIME_KEYS` (84 rows), `validate_nozzle_hrc_keys`, `ProgressEventType::SliceWarning` (JSONL schema `1.6.0`, wired into `pnp-wasm`), non-fatal `1000C002` HRC check in `slicer-runtime`, and Rule 8 D1–D7 live differential against OrcaSlicer 2.5.1 (`E3D` confirmed rejected by Orca 2.5.1). `nozzle_volume` deferral already tracked as [312](issues/312-per-extruder-nozzle-volume-flush-attribution.md).
- **[Packet 03 merged — Prime-tower interface, ironing & ramming (`23c14cfe`)](../../spec_packets/orca-feature-gaps_03_prime-tower-interface-and-ramming/packet.spec.md)** (2026-12-28) — Implemented & merged to `master` (zero new modules; re-seamed onto `wipe-tower` + `machine-gcode-emit`): 7 geometry/ramming/ironing keys on `wipe-tower`, 3 thermal/cooling keys on `machine-gcode-emit`, `DEV-222`..`DEV-225` recorded, and Rule 8 D1–D7 live differential against OrcaSlicer 2.5.1. Unblocks `_04` and `_67`.
- **[Packet 27 merged — Machine motion limits, PLR & input shaping (`08715c3b`)](../../spec_packets/orca-feature-gaps_27_machine-motion-limits-emitter/packet.spec.md)** (2026-12-28) — Implemented & merged to `master` (absorbing `_19` + 6 `input_shaping_*` keys, retiring `DIV-267-4`): 15 new `HOST_RUNTIME_KEYS` (99 rows total), `GcodeFlavor` `M205 J` / `M593` / `M413`, `DefaultGCodeEmitter::build_machine_envelope_commands`, `EstimatorLimits` min-rate floors, `DEV-226`, and 7-case Rule 8 live differential against OrcaSlicer 2.5.1. Rule 9 deferrals already tracked as [294](issues/294-bambu-m1003-power-loss-recovery-and-vendor-bed-gate.md), [299](issues/299-machine-max-stride2-vector-scope-follow-up.md).
- **[Packet 73 merged — Top-surface expansion (`422c5dbe`)](../../spec_packets/orca-feature-gaps_73_top-surface-expansion/packet.spec.md)** (2026-12-28) — Implemented & merged to `master`: 3 P94 `HOST_RUNTIME_KEYS` (102 rows total), ungated `slicer-core/src/algos/top_surface_expansion.rs`, Pass-1 `PrePass::ShellClassification` wiring, `only_one_wall_top` inner-wall replacement in `classic-perimeters` & `arachne-perimeters`, and Rule 8 D1–D7 live differential against OrcaSlicer 2.5.1. Rule 9 deferrals already tracked as [319](issues/319-centralize-enum-domain-validation-in-validate-extension.md), [320](issues/320-align-small-crack-threshold-and-arachne-bridge-exclusion.md).
- **[Packet 04 merged — Wipe-tower wall shapes, rotation & extra purge flow (`295f359c`)](../../spec_packets/orca-feature-gaps_04_wipe-tower-geometry-keys/packet.spec.md)** (2026-12-28) — Implemented & merged to `master` (completes prime-tower stack `66 → 20 → 03 → 04`): 7 geometry/wall/rotation/extra-flow keys on `wipe-tower`, removed `wipe_tower_rotation_angle` from `ORCA_CONFIG_PADDING`, `DEV-227`..`DEV-229` recorded, and Rule 8 D1–D7 live differential against OrcaSlicer 2.5.1.
- **[Packet 71 merged — Multimaterial ooze prevention (`24fb8206`)](../../spec_packets/orca-feature-gaps_71_multimaterial-ooze-prevention/packet.spec.md)** (2026-12-28) — Implemented & merged to `master`: 5 P42 `HOST_RUNTIME_KEYS` (107 rows total), `crates/slicer-gcode/src/ooze.rs` standby cooldown/restore + elapsed-time preheat backtrace injection, layer-2 inactive-extruder skip, and Rule 8 D1–D7 live differential against OrcaSlicer 2.5.1. Rule 9 deferrals already tracked as [290](issues/290-single-extruder-multi-material-gating.md), [300](issues/300-printer-notes-xl-m104-1-and-physical-extruder-map-preheat.md)–[301](issues/301-print-start-first-layer-extruder-temperatures-ooze-standby.md).
- **[Packet 33 merged — Walls flow ratios & SAFC emitter (`742b8692`)](../../spec_packets/orca-feature-gaps_33_walls-flow-ratios-emitter/packet.spec.md)** (2026-12-28) — Implemented & merged to `master` (absorbing `_34` + `brim_flow_ratio`, deleting 9 `ORCA_CONFIG_PADDING` twins): 17 `HOST_RUNTIME_KEYS` (124 rows total), `crates/slicer-gcode/src/flow_ratios.rs` + PCHIP `SmallAreaInfillFlowCompensator`, `DEV-230`..`DEV-231`, and Rule 8 D1–D7 live differential against OrcaSlicer 2.5.1.
- **[Packet 67 merged — MMU hardware & SEMM wipe-tower (`e1b6522fe`)](../../spec_packets/orca-feature-gaps_67_mmu-hardware-wipe-tower/packet.spec.md)** (2026-12-28) — Implemented & merged to `master`: 24 MMU/SEMM keys across `wipe-tower` and `machine-gcode-emit`, scalar `filament_minimal_purge_on_wipe_tower` (`vector_scope = "tool"`), SEMM unload/cooling/stamping/dwell/park/load choreography, `extruder_printable_area`/`extruder_printable_height` validation, `DEV-232`..`DEV-234`, and Rule 8 D1–D4 live differential.
- **[Packet 35 merged — Speed acceleration emitter (`9d88029c5`)](../../spec_packets/orca-feature-gaps_35_speed-acceleration-emitter/packet.spec.md)** (2026-12-28) — Implemented & merged to `master`: 12 acceleration / `accel_to_decel` `HOST_RUNTIME_KEYS` (136 rows total), `HostKeyMeta::base_key`, per-extruder canonical role/travel acceleration precedence, Klipper `ACCEL_TO_DECEL` & `set_accel_and_jerk`, `DEV-235`, and Rule 8 6-case live differential.
- **[Packet 38 merged — Speed jerk XY emitter (`bc91f2409`)](../../spec_packets/orca-feature-gaps_38_speed-jerk-xy-emitter/packet.spec.md)** (2026-12-28) — Implemented & merged to `master`: 9 per-extruder XY jerk + first-layer Marlin2 junction-deviation `HOST_RUNTIME_KEYS` (145 rows total), shared `last_jerk` state + Klipper `set_accel_and_jerk` reuse, `DEV-236`, and Rule 8 6-case live differential.
- **[Packet 72 merged — Fast-purge `prime_volume_mode` (`197501799`)](../../spec_packets/orca-feature-gaps_72_fast-purge-prime-volume-mode/packet.spec.md)** (2026-12-28) — Implemented & merged to `master`: `prime_volume_mode` (`Default`/`Saving`/`Fast`), per-extruder `flush_multiplier_fast`, per-tool `filament_flush_temp_fast` (`config_block = false`), `DEV-237`..`DEV-240`, and Rule 8 D1–D6 live differential.
- **[Packet 18 merged — Top-surface ironing keys (`a976cf806`)](../../spec_packets/orca-feature-gaps_18_top-surface-ironing-keys/packet.spec.md)** (2026-12-28) — Implemented & merged to `master`: replaced legacy `ironing_enabled` with canonical `ironing_type` (`no ironing`/`top`/`topmost`/`solid`), `ironing_angle`, `ironing_angle_fixed`, `ironing_inset`, and co-declared `infill_direction` in `top-surface-ironing`, plus Rule 8 live differential.
- **[Packet 14 merged — Top & bottom surface keys (`9f8d8b2ce`)](../../spec_packets/orca-feature-gaps_14_top-bottom-surface-keys/packet.spec.md)** (2026-12-28) — Implemented & merged to `master`: six new `claim:top-fill`/`bottom-fill`/`internal-solid-fill` holders (`monotonicline-infill`, `alignedrectilinear-infill`, `concentric-infill`, `hilbert-curve-infill`, `archimedean-chords-infill`, `octagram-spiral-infill`; 90 workspace packages total), `corner_smoothing`/`plane_path`/`shortest_path`/`variable_width` kernels, crosshatch `sparse_infill_smooth_factor` + `resolution`, `seam_gap` padding removal, `center_of_surface_pattern`, and 7-case Rule 8 live differential.
- **[Packet 74 merged — Z Anti-Aliasing (ZAA) (`807d34016`)](../../spec_packets/orca-feature-gaps_74_z-anti-aliasing/packet.spec.md)** (2026-12-28) — Implemented & merged to `master`: 4 `zaa_*` `HOST_RUNTIME_KEYS` (149 rows total), `raycast-z-up-hit` / `raycast-z-up-hit-batch`, `slicer:finalization-layer-finalization@1.5.0` (`SetContouredPathPoints`, `config-for-region`), `com.core.z-anti-aliasing` (41 core modules / 91 packages), ADR-0081, `zaa_dont_alternate_fill_direction` in `monotonic-infill`, and Rule 8 D1–D7 live differential (exact Orca 2.5.1 Z-range & E/L ratio parity).
- **[Packet 43 merged — Conical overhang slice prepass (`dc5068c51`)](../../spec_packets/orca-feature-gaps_43_conical-overhang-slice-prepass/packet.spec.md)** (2026-12-28) — Implemented & merged to `master`: shared `slice-postprocess-view.region-config` WIT/SDK/host/native accessor (unlocking `_49` & `_50`), ungated `conical_overhang` kernel, `com.core.conical-overhang` (`PrePass::SliceTransform`, 42 core modules / 92 packages), and Rule 8 C1–C6 live differential (exact +3.80 mm growth & hole-preservation parity).
- **[Packet 22 merged — Retraction toolchange, restart & Z-lift emitter (`782b625de`)](../../spec_packets/orca-feature-gaps_22_retraction-toolchange-restart-lift-emitter/packet.spec.md)** (2026-12-28) — Implemented & merged to `master`: 8 `HOST_RUNTIME_KEYS` (157 rows total), toolchange retract length, normal/toolchange restart extras, half-up `deretraction_speed`, inclusive `retract_lift_above`/`below`, `retract_lift_enforce` role gating, `[long_retraction_when_cut]` / `[long_retractions_when_cut]` placeholders in `machine-gcode-emit`, `DEV-241`, and Rule 8 live differential.
- **[Packet 25 merged — Spiral vase modes & `SpiralVase` post-stage (`ae6737e1c`)](../../spec_packets/orca-feature-gaps_25_spiral-vase-modes/packet.spec.md)** (2026-12-28) — Implemented & merged to `master`: 5 `HOST_RUNTIME_KEYS` (`spiral_mode` selector + legacy `spiral_vase` alias, `spiral_mode_smooth`, `spiral_mode_max_xy_smoothing`, `spiral_starting_flow_ratio`, `spiral_finishing_flow_ratio`; 162 rows total), `crates/slicer-gcode/src/spiral_vase.rs` post-stage, `Print::validate` preconditions in `slicer-scheduler/src/spiral_mode.rs`, classic-perimeter forcing, time-lapse gate extension in `machine-gcode-emit`, and Rule 8 live differential.
- **[Packet 24 merged — G-code output emitter modes & `exclude_object` (`be21b5577`)](../../spec_packets/orca-feature-gaps_24_gcode-output-emitter-modes/packet.spec.md)** (2026-12-28) — Implemented & merged to `master`: 4 `HOST_RUNTIME_KEYS` (`exclude_object`, `gcode_label_objects`, `gcode_comments`, `gcode_skip_config_block`; 166 rows total), flavor-specific exclusion markers (`EXCLUDE_OBJECT_*` / `M486`), `; OBJECT_START/END`, opt-in `; filament:` diagnostics, `gcode_skip_config_block`, `reduce_infill_retraction` in `path-optimization-default` with live `sparse_infill_area` enrichment, padding cleanup (`ironing_type`/`ironing_inset`/`reduce_infill_retraction`), and Rule 8 live differential.
- **[Packet 53 merged — Traditional support grid body holder (`4252c2d49`)](../../spec_packets/orca-feature-gaps_53_support-base-pattern-holder/packet.spec.md)** (2026-12-28) — Implemented & merged to `master`: `modules/core-modules/traditional-support-body-grid/` (`com.core.traditional-support-body-grid`, 43 core modules / 93 workspace packages) holding `claim:support-base-fill` with alternating `support_angle` / `support_angle + 90°` schedule, AC-N2 manifest census guard, and Rule 8 live differential (0.0° exact match on layers 1–3).
- **[Packet 48 merged — Counterbore hole bridging (`_48(b)`, `dbc95d6b3`)](../../spec_packets/orca-feature-gaps_48_bridge-angle-counterbore-classic-perimeters/packet.spec.md)** (2026-12-28) — Implemented & merged to `master`: `counterbore_hole_bridging` (`none`/`partiallybridge`/`sacrificiallayer`, 167 `HOST_RUNTIME_KEYS` total), `crates/slicer-core/src/algos/counterbore_bridge.rs` (`PerimeterGenerator::process_no_bridge`), `PrePass::ShellClassification` wiring, `DEV-242`, and Rule 8 live differential.
- **[Packet 23 merged — Retraction wipe, travel & firmware emitter (`da6979fe8`)](../../spec_packets/orca-feature-gaps_23_retraction-wipe-travel-firmware-emitter/packet.spec.md)** (2026-12-28) — Implemented & merged to `master`: 12 `HOST_RUNTIME_KEYS` (179 rows total), minimum-travel retract gate, layer-change retract, wipe retrace & `Wipe::calculateWipeRetractionLengths` split, firmware `G10`/`G11` override, `z_hop_types` + `travel_slope` diagonal lift, `z_offset` shift, cut/EC placeholders in `machine-gcode-emit`, `DEV-243`, and Rule 8 live differential.
- **[Packet 49 merged — Coupled XY + elephant-foot slice compensation (`5763eed09`)](../../spec_packets/orca-feature-gaps_49_elefant-foot-slice-postprocess/packet.spec.md)** (2026-12-28) — Implemented & merged to `master` (absorbing `_51`; visually approved): ungated `elephant_foot` & `xy_size_compensation` kernels, `com.core.slice-compensation` (`PrePass::SliceTransform`, 44 core modules / 94 packages), 4 compensation padding twins deleted, `DEV-244`, and exact Orca 2.5.1 Rule 8 differential.
- **[Packet 36 merged — Pressure equalizer post-pass (`1016f3de0`)](../../spec_packets/orca-feature-gaps_36_speed-advanced-emitter/packet.spec.md)** (2026-12-28) — Implemented & merged to `master`: `com.core.pressure-equalizer` (`PostPass::GCodePostProcess`, 45 core modules / 95 packages, first core module exporting `slicer:plugin-pages/pages@1.0.0`), `soft_order_declares_pair` in `slicer-scheduler/src/dag.rs`, `slicer:plugin-pages` in `xtask/src/wit_verify.rs`, and Rule 8 live differential.
- **[Packet 50 merged — Polyhole slice-transform (`4737799d4`)](../../spec_packets/orca-feature-gaps_50_polyhole-slice-prepass/packet.spec.md)** (2026-12-28) — Implemented & merged to `master` (visually approved): ungated `polyhole` kernel, `com.core.polyhole` (`PrePass::SliceTransform`, 46 core modules / 96 packages), dual `uncompensated_polygons` update, 2 polyhole padding twins deleted, `DEV-245`, and exact Orca 2.5.1 Rule 8 twisted-phase differential.
- **[Packet 63 merged — Infill gap fill (`f9c085558`)](../../spec_packets/orca-feature-gaps_63_infill-gap-fill/packet.spec.md)** (2026-12-28) — Implemented & merged to `master`: ungated `offset_open_polylines`, four additive `perimeter-region-view` accessors, `Layer::InfillPostProcess` soft-ordered self-cycle exemption, `com.core.infill-gap-fill` (47 core modules / 97 packages), `gap_fill_target` padding twin deleted, and visual-review follow-up (`3206a7a8c`) coupling solid-fill width to flow spacing in `rectilinear-infill` and `gyroid-infill`.
- **[Packet 37 merged — Slow-down layers & initial layer speed (`e64844203`)](../../spec_packets/orca-feature-gaps_37_slow-down-layers-initial-layer-speed/packet.spec.md)** (2026-12-28) — Implemented & merged to `master`: `slow_down_layers` host key (180 rows), canonical first-layer / over-raft speeds, linear ramp, layer-aware travel feedrate, `DEV-246`, and Rule 8 live differential.
- **[Packet 21 merged — Top fill order & calibration order (`c8741ce3b`)](../../spec_packets/orca-feature-gaps_21_top-fill-order-and-calibration-order/packet.spec.md)** (2026-12-28) — Implemented & merged to `master`: all-vector `order_lock` remap/validation, `SurfaceFillOrder` + `chain_polylines` kernels, `top_surface_fill_order` / `bottom_surface_fill_order` / `calib_flowrate_topinfill_special_order` across plane-path & concentric holders, and Rule 8 live differential.
- **[Packet 64 merged — Narrow internal solid concentric (`1579b57f1`)](../../spec_packets/orca-feature-gaps_64_narrow-internal-solid-concentric/packet.spec.md)** (2026-12-28) — Implemented & merged to `master` (visually approved): ungated `narrow_solid` split kernel + `fill_concentric_internal`, `InfillIR 1.3.0` (`narrow_internal_solid_fill`), `slicer:ir-handles@2.0.0` + `slicer:layer-infill-postprocess@2.0.0` across all holders & post-processors (`infill-linker` + `infill-gap-fill`), `EmptyAfterPreprocess` fix, and Rule 8 live differential.
- **Visual-review parity fixes landed (`9a6fdd140`, `aaed304f5`, `dc99d1f61`, `e006c5b7e`, `3206a7a8c`)** (2026-12-28) — Unioned non-exposed interior shell bands in `region_partition.rs` (eliminating Layer 7 diagonal stitches), removed double `-0.5*s` plane-path inset & added 45° outer-only corner lines + flow-spacing filter (Packet `14` parity), ported canonical `traverse_graph_generate_polylines` + `OrderLockAllocator` for `locked-zag-infill` (Packet `13` parity), added `SliceIR 4.12.0` full-width exposed top/bottom surfaces for `top-surface-ironing` (Packet `18` parity), and coupled solid-fill width to flow spacing in `rectilinear-infill` / `gyroid-infill` (Packet `63` parity).

## Out of scope

- **27 post-snapshot keys ruled out of scope by
  [165](issues/165-audit-post-snapshot-upstream-additions.md) (2026-12-04).**
  24 fail Authoring Rule 3 (zero slicing-pipeline read sites: 8 AMS drying metadata,
  3 GIGA parallel-printhead GUI tab helpers, 2 cooling-filter GUI flags, 1 auto-orient
  `fan_direction`, 1 `flashforge_serial_number`, 2 dead multi-nozzle stubs, 2 dead timing
  keys, plus 5 `banned_keys`/inert/GUI-only keys: `deretract_speed_extruder_change`,
  `filament_extruder_compatibility`, `filament_max_temperature_drop_when_ec`,
  `support_fast_purge_mode`, `use_3mf`); 2 plugin-infrastructure keys (`plugins`,
  `slicing_pipeline_plugin` — superseded by PnP's WASM module architecture, Rule 4);
  and 1 Bambu-proprietary camera timelapse key (`farthest_point_timelapse`, ticket 03/27
  precedent). Full per-key proof in
  [165-asset-post-snapshot-upstream-additions.md](issues/165-asset-post-snapshot-upstream-additions.md).
- **Seven source-omitted keys ruled non-work by
  [123](issues/123-audit-gap-source-key-set-completeness.md) (2026-11-27).**
  `ironing_expansion`, `enable_long_retraction_when_cut`, `preset_name` and
  `preset_names` have no read site in the slicing pipeline (GUI, legacy-master,
  or preset plumbing), so authoring rule 3 fails. `activate_air_filtration_during_print`
  and `activate_air_filtration_on_completion` are packet 253's recorded
  per-filament collapse (`DIV-A`), and `wipe_tower_type` is packet 307 /
  `DEV-201`'s deliberately unqueued single-tower union. The five live keys in
  Table A are covered, not out of scope; the five carried keys go to
  [166](issues/166-queue-pre-snapshot-source-omissions.md).
- **SLA printing** — the whole `## SLA Printing` section (Support/Material/Pad/
  Display/Exposure/Hollowing/Faded-layers). A different pipeline entirely, not an FFF feature
  gap. Ruled out at charting time by the effort's scope decision; returns only
  if the destination is redrawn.
- **42 FFF keys ruled out by class** in
  [03](issues/03-nonapplicable-keys-triage.md) — print-host / preset management
  (17), non-physical filament metadata (9), Bambu-proprietary hardware (8),
  pellet-extruder hardware (2), plater / GUI state (6). Per-key list and class
  assignment in [`03-asset-scoped-gap.md`](issues/03-asset-scoped-gap.md).
  *Physical* filament keys and auto-set flags were explicitly kept in scope.
- **12 keys ruled out** — 11 by ticket 04's adversarial reviews (user
ruling, dead-in-canonical / preset-management classes) plus ticket 89's
`default_nozzle_volume_type` (claim-time rule-3 ruling, preset-management) —
dead-in-canonical (OrcaSlicer never reads them in the pipeline):
`enable_timelapse` (superseded by `timelapse_type`), `allow_mix_temp`,
`wiping_volumes_extruders`, `tree_support_with_infill` (obsolete in
canonical's IGNORE set), `first_layer_sequence_choice` /
`other_layers_sequence_choice` (dead alternate spellings),
`support_chamber_temp_control` (GUI-only); preset-management (matching 03's
class): `printer_technology`, `printer_variant`, `flush_volumes_vector`,
`default_bed_type`; plus ticket 89's `default_nozzle_volume_type`
(preset-management — `PresetBundle` seeding / GUI-plate composition only,
`default_bed_type` precedent, claim-time ruling not user ruling). Per-key rows in
[`04-asset-tier-assignment.md`](issues/04-asset-tier-assignment.md).
- **Retiring the hand-maintained ❌ column of `docs/ORCA_CONFIG_REFERENCE.md`**
  (07 ruling) — replacing it with generated presence flags + a `--check` gate
  is tooling hygiene, not a queue prerequisite: the queue never reads the
  column (ticket 01's asset and the map Notes neutralise its 66-key error).
  Returns only if the destination is redrawn. The standardisation workstream
  (99–107) makes the vocabulary converge meanwhile, shrinking the column's
  remaining drift surface.
- **Standardising the 34 Pinch-specific keys or the `raft_layers` 1→3 split**
  (07 ruling) — the Pinch-specific keys have no Orca counterpart, and the raft
  split is a strict superset of Orca's single count; neither is a gap or a
  rename. The raft divergence is recorded in
  [`03-asset-scoped-gap.md`](issues/03-asset-scoped-gap.md)'s 07 update.
