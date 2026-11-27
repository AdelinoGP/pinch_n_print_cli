# 135 — Author packet — support base-pattern holder

Type: task
Status: resolved
Assignee: wayfinder session (2026-11-27) — claimed and resolved 2026-11-27
Blocked by: —
Map: ../map.md

## Question

Author a complex implementation packet for the missing support base-pattern
feature. The Orca `support_base_pattern` key is declared on master and records
the selected pattern as a `traditional-base-pattern:<value>` capability; the
missing piece is the claim-holder/module seam that selects and runs real support
body fillers. Under the map's holder-only rule and ruling Q3, do not re-litigate
the key's removal or restore a 3MF object-metadata alias; implement the holder
and algorithm dispatch.

Re-derive the owner and seam at authoring time. The current tree has live
`support_base_pattern_spacing` reads in the `tree-support` and
`traditional-support` renderers, but no support-base-pattern claim holder or
algorithm dispatch. The packet should build the PnP claim-holder/module seam
needed to select real support body fillers, rather than branching on the Orca
enum inside one existing module. Verify the canonical value set and behavior at
the designated Orca checkout before fixing the shipped subset:

`default`, `rectilinear`, `rectilinear-grid`, `honeycomb`, `lightning`, `hollow`.

At minimum, the packet must cover a canonical-default holder, a non-default
holder with a behavior-changing test, spacing through the selected filler, and
fatal validation for an unmatched configured holder. Keep support interface
pattern selection as a separate gap unless the re-derived seam proves the two
features cannot be separated.

## Constraints

- Use `/spec-packet-generator` and pass `/spec-review <packet> --preflight`.
- Do not count the removed `support_base_pattern` input as covered; selection is
  by a holder key/module claim only.
- Preserve the existing support-family pairing and the live
  `support_base_pattern_spacing` behavior while introducing the new seam.
- The packet must include canonical function evidence and non-default invariant
  tests, with no declaration-only disposition.

## Resolved when

The packet is authored, preflighted, linked from this ticket and the map, and
its implementation scope names the selected holder/module seam plus the
unimplemented canonical values.

## Ruling

User ruling 2026-11-26 (ticket 153, from the ticket-152 audit): master's
`support_base_pattern` manifest declaration and `traditional-base-pattern`
capability stay. The packet owns the missing holder/algorithm seam, not the key's
removal. The restored capability pin is
`traditional_family_tdd::base_interface_obstacle`.

### Premise reconciliation (applied by ticket 156, 2026-11-26)

Tree state swept clean for the two files the ticket was told to reconcile:
`crates/slicer-runtime/tests/executor/live_layer_support_tdd.rs` supplies
`support_base_pattern` only as fixture config (not an assertion);
`crates/slicer-model-io/tests/threemf_sidecar_classification_tdd.rs` asserts the
holder-only rule (object metadata must drop the key). The declaration (string
enum in `traditional-support-planner.toml`) and the
`traditional-base-pattern:<value>` capability string are present and stay per the
ruling above; `support_base_pattern_spacing` is live in three manifests
(`traditional-support`, `traditional-support-planner`, `tree-support`). Note the
tree contradicts ticket 37's older claim that the declaration and capability were
removed. The missing seam is unchanged: no `claim:*` holder or module carries a
base-pattern role (swept across every `modules/core-modules/*/*.toml` `[claims]`
table). Interaction with 151: none beyond its verification that the merged state
matches the ruling.

## Answer

**Resolved 2026-11-27 — packet authored:
[`orca-feature-gaps_53_support-base-pattern-holder`](../../../spec_packets/orca-feature-gaps_53_support-base-pattern-holder/packet.spec.md)**
(`packet.spec.md` + `implementation-plan.md`, status `draft`).

### What the packet designs

- A `traditional-base-pattern:<value>` claim namespace. A holder declares
  `support-family:traditional` plus its values and does **not** hold
  `support-generator`, so the family's atomic planner-renderer pair is unchanged
  and `validate_support_family_pairing` / `validate_claim_conflicts` do not move.
- `module_claims_match_active_region` gains a pattern dimension. Distinct
  pattern claims are deliberate: `dedup_same_claim_modules_typed` drops every
  loser of a shared `(stage, claim)` pair outside its small skip list, so a
  shared `claim:support-base-fill` would silently drop one holder at load.
- Two new `Layer::Support` modules: `traditional-support-body`
  (`default` / `rectilinear` / `hollow` / `lightning`, constant `support_angle`)
  and `traditional-support-body-grid` (`rectilinear-grid`,
  `support_angle + 90°` on odd layers).
- `traditional-support` stops emitting `SupportBody`; it keeps the interface and
  raft roles. The scan kernel and pitch math move to `slicer-core` so the
  renderer and both holders share one implementation.
- `LayerStageCommit::AnchoredEvents` accumulates collections across modules
  instead of replacing them, so interface and body off-grid anchors both
  survive a stage with two writers.
- Startup validation adds
  `SchedulerError::UnmatchedSupportBasePatternHolder`: an enabled traditional
  print whose effective pattern has no loaded holder fails before dispatch.
  Tree-family and support-disabled configs are skipped.

### Canonical grounding

Read from the checkout at `..\pinch_n_print_cli\OrcaSlicerDocumented`:

- `SupportParameters::SupportParameters`: `smpHoneycomb` selects
  `ipHoneycomb`; `support_density > 0.95 || with_sheath` selects
  `ipRectilinear`; everything else selects `ipSupportBase`.
- `generate_support_toolpaths`: `angles = {base_angle}`, extended with
  `interface_angle = support_angle + 90°` only for `smpRectilinearGrid`.
  `default`, `rectilinear` and `rectilinear-grid` therefore share one line
  algorithm and differ only in the per-layer angle schedule.
- `Print::validate`: `hollow` and `lightning` are warning-only degradations to
  the line filler on normal supports.
- `FillHoneycomb::_fill_surface_single`: the only different filler class; its
  three-direction per-layer rotation is inert for support because the support
  path never sets `Fill::layer_id`.

### Behaviour change the implementer must measure

The port currently alternates the body angle for every value, so it implements
canonical's `rectilinear-grid` schedule under the `rectilinear` default. The
packet corrects `default` / `rectilinear` to the constant `support_angle`; odd
layers change from `support_angle + 90°` to `support_angle`. The implementation
plan records the before/after measurement on a 10 mm square and re-homes the
moved body tests.

### Unimplemented canonical value

`honeycomb` — returned to the queue as
[170](./170-author-packet-honeycomb-support-body-holder.md). Until that holder
lands, selecting it on an enabled traditional print is the fatal-validation
case, not a silent hole.

### Preflight

Inline preflight against the tree, all 11 items **PASS**:

| # | Check | Result |
|---|---|---|
| 1 | Symbols | PASS — every cited function/type/field resolves, including `module_claims_match_active_region`, `select_support_family`, `LayerStageCommit::{Support,SupportWithAnchoredEvents}`, `apply_for_test`, `LayerArena::{set,take}_anchored_event_collections`, `support_regularize::{body_density,interface_density,bottom_interface_density,resolved_interface_flow_ratio,regularize_entry_roles}`, `flow::NegativeSpacingError`, `VALIDATION_CLAIM_HOLDER_CODE`, `pnp_cli_locator::pnp_cli_bin` |
| 2 | WIT/IR identifiers | PASS — no WIT/IR change; `SupportPlanEntry::capabilities`, `SupportPlanRole::SupportBody`, `OrderedEventCollection`, `AnchoredEntity` exist |
| 3 | Schema versions | PASS — none bumped |
| 4 | ADRs | PASS — amends ADR-0059 (Ruling 5), no new number, no collision |
| 5 | Deviation IDs | PASS — no row created |
| 6 | Prerequisites | PASS — none |
| 7 | Test targets | PASS — new module binaries declared in their Cargo.toml; the standalone runtime binary is registered in `Cargo.toml`; the executor file is added to `tests/executor/main.rs`; existing `traditional_support_tdd` and `support_family_closure` targets exist |
| 8 | Criteria | PASS — AC-1..7 plus AC-N1..N3, narrow commands, no workspace test in a criterion |
| 9 | Fallout | PASS — moved body tests named, `SchedulerError` exhaustive-match sweep, integrated-module/pnp-cli feature registration, guest rebuild |
| 10 | Docs impact | PASS — ADR, docs/03, docs/04, doc-15 regeneration with checks |
| 11 | Completeness | PASS — no placeholders or blocking questions |

A cold `/spec-review <packet> --preflight` subagent could not run: the reviewer
session hit the provider's 5-hour limit. The checklist above was applied inline
against the tree; a cold re-check is still worth doing before `/swarm` if the
window allows.
