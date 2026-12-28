# Support Families Plan Geometry Before Anchored Layer Execution

Status: accepted

Support generation is split into host-owned analysis, a selected strategy planner, and a matching layer renderer. `PrePass::SupportAnalysis` produces strategy-neutral support candidates, model occupancy, authored constraints, eligible termination surfaces, and a baseline feasible envelope; family planners selected per region consume that analysis and exact-Z cached host geometry queries, then emit one universal `SupportPlanIR` containing semantic `ExPolygon` body/interface regions, optional structural skeletons, stable cross-layer body and demand identities, declined-candidate reasons, and anchored planar entities. A support family is an atomic planner-renderer pair identified through role and `support-family:<id>` claims; missing or mismatched planner-renderer pairs produce a structured load warning; affected regions emit no support plan and slicing continues in degraded mode until the pair is completed. The host aggregates planner output, keys aggregation on declared identity, applies default-deny family ownership, enforces `MAX_BODY_EXTENT_UNITS`, and applies the documented own/foreign territory trim rule, then dispatches validated per-family plan entries to renderers; renderers generate nozzle-width paths into structured, attributed `SupportIR` entries. This decision amends ADR-0009's single-writer clause (line 71: "`support-planner` keeps sole ownership of `SupportPlanIR` (single-writer rule preserved)"): the host aggregator is the sole writer of the aggregated `SupportPlanIR`, and family planners emit only family-scoped entries for host aggregation.

Independent support heights use generic anchored entities without replacing global-layer ordering. A planar entity between model planes is anchored to the upper global layer, executes in ascending Z before that layer's ordinary model event, and is optimized and cooling-accounted independently; same-Z support joins the ordinary model event. A future atomic Z-spanning entity may extend outside its anchor layer's Z interval while still executing at that layer's normal position. Global layers remain the parallel worker and ordering barrier, each worker returns ordered event collections, and path validation follows each entity's declared planar or Z-spanning contract instead of the model-layer Z envelope. Rafts remain signed negative global-layer prefix entries rather than anchored entities. This design preserves layer-parallel generation, permits external support families without host algorithm changes, and avoids embedding traditional or tree propagation policy in generic analysis.

## Amendments

Ruling 1: `family_assignments` are minted per `RegionMap` region. Candidate-less regions receive their config-resolved family assignment. Emission semantics for candidate-less regions are deferred to planner-fidelity packets.

Ruling 2: (2026-09-04, packet `241b-support-plan-ownership-seam`) the decision clause "assigns deterministic routing cells" is superseded. The bbox-centroid routing-cell mechanism (`RoutingCell`, `routing_cell`, `ROUTING_CELL_SIZE`) is deleted; the constant survives renamed as `MAX_BODY_EXTENT_UNITS` (same `1 << 20`) backing a pure max-body-extent bound. Host aggregation (`union_same_family_entries` / `check_ownership`, `crates/slicer-wasm-host/src/support_aggregation.rs`) now keys merges on declared identity `(family_id, global_layer_index, object_id, region_id, anchor_z)` and enforces ownership default-deny: an entry is retained only if `SupportAnalysisIR::family_assignments[(object_id, region_id)]` equals the entry's `family_id` AND the producing module's manifest claims hold `support-family:<family_id>`; otherwise it is dropped with Warn code `1206`. Arrival-order arbitration is removed, so aggregation results are plan-order independent by construction. §6 invariant 15 therefore holds in full: every region that requires support has exactly one attributed plan entry, and regions that require no support carry a structured no-work/declined record — the emission semantics of that second half for candidate-less regions remain deferred by Ruling 1 above.

The routing-cell and positive-area drop-both wording in the original Decision
is superseded. Aggregation keys on declared identity, applies default-deny
family ownership, enforces `MAX_BODY_EXTENT_UNITS`, and applies the documented
own/foreign territory trim rule.

Ruling 3: (2026-09-23, perf-vs-orca ticket 14, DEV-174 repair) the extent
bound is measured **per body cross-section** (each role region), not across an
entry's combined envelope, and `MAX_BODY_EXTENT_UNITS` is recalibrated
`1 << 20` → `1 << 22` units (419.43 mm — larger than the diagonal of the
matched BBL X1C 256 mm bed). Ruling 2's constant was the deleted routing
cell's size and sat below legitimate fused support bodies: measured on
`tmp/base.stl` (matched-pair classic supports-on, 2026-09-23), 151 whole-layer
entries covering layers 108–258 were rejected — 172,181 code-1200 unmet
demands, the DEV-174 dropped band — with single body cross-sections up to
1,111,286 units (111.13 mm) and identity-aggregate spreads up to 1,113,301
units against the 1,048,576-unit cap. The producer contract
(`SupportPlanIR::duplicate_region_identity` (`crates/slicer-ir/src/slice_ir.rs`),
checked by `Blackboard::commit_support_plan` (`crates/slicer-runtime/src/blackboard.rs`))
admits exactly one entry per `(global_layer_index, object_id, region_id)`, so
an entry is an identity aggregate that legitimately packs many bodies;
measuring that aggregate as one body made the per-body bound unsatisfiable on
wide layers. The size-contract fixtures (`spans_cell` in
`crates/slicer-wasm-host/tests/contract/support_plan_validation.rs`, the
`OVERSIZE` crossings in
`modules/core-modules/tree-support-planner/tests/tree_family_tdd.rs` and
`modules/core-modules/traditional-support-planner/tests/traditional_family_tdd.rs`,
and the extent fixture in
`crates/slicer-runtime/tests/integration/support_family_routing.rs`)
recalibrate their cap-relative literals with the constant; their assertions
are unchanged.

Ruling 4: (2026-10-11, packet `layer-module-preparation_01_shared-selection-prerequisite`)
the source-identity dimensions asserted by Rulings 2 and 3 are
**EXPLICITLY SUPERSEDED** by
[ADR-0073 — full-source variant-chain identity and versioned specialist query packages](./0073-full-source-variant-chain-identity-and-versioned-specialist-queries.md),
which records the implemented full-chain contract. The carried clauses and
their full-chain replacements, with every former dimension retained and the
ordered `variant_chain` added:

- Ruling 2's *"keys merges on declared identity
  `(family_id, global_layer_index, object_id, region_id, anchor_z)`"*
  is superseded by the merge key `(family_id, global_layer_index, object_id,
  region_id, variant_chain, anchor_z)`
  (`union_same_family_entries`, `crates/slicer-wasm-host/src/support_aggregation.rs`),
  and `family_assignments[(object_id, region_id)]`
  is superseded by `SupportAnalysisIR::family_assignments` keyed
  `(object_id, region_id, variant_chain)` via `SupportSourceKey`
  (`crates/slicer-ir/src/slice_ir.rs`).
- Ruling 3's *"admits exactly one entry per
  `(global_layer_index, object_id, region_id)`"* is superseded at the host
  admission seam by the full-source identity
  `(global_layer_index, object_id, region_id, variant_chain)`
  (`try_aggregate_support_plans_with_policy`, same crate): entries for two
  chain-differing regions of one object never collapse into one row. The
  chain-independent whole-plan duplicate guard
  (`SupportPlanIR::duplicate_region_identity` (`crates/slicer-ir/src/slice_ir.rs`),
  checked by `Blackboard::commit_support_plan` (`crates/slicer-runtime/src/blackboard.rs`))
  is unchanged as the prepass commit-seam invariant
  ([ADR-0073](./0073-full-source-variant-chain-identity-and-versioned-specialist-queries.md)).

**Amendment — 2026-10-13 (packet `layer-module-preparation_01_shared-selection-prerequisite`,
final-review remediation F3).** The sentence above describing the whole-plan
duplicate guard as "chain-independent … unchanged" is superseded by the
packet's own IR mandate (`duplicate_region_identity` includes the ordered
chain in the returned duplicate identity): `SupportPlanIR::duplicate_region_identity`
(`crates/slicer-ir/src/slice_ir.rs`) now returns a chain-bearing identity and
both `Blackboard::commit_support_plan` branches
(`crates/slicer-runtime/src/blackboard.rs`) enforce it, surfacing the typed
`BlackboardError::DuplicateSupportPlanEntry`. Genuine chain-empty sources keep
the prior pair-keyed collision semantics — empty chain is the exact identity
of a chain-less source, never a wildcard — so the guard gained the chain
dimension without reinterpreting the prepass commit-seam invariant. Evidence:
`support_plan_merge_rejects_duplicate_region_identity`
(`crates/slicer-runtime/tests/unit/blackboard_support_geometry_slot_tdd.rs`)
and the packet's AC-R8 chain-distinct witness. The unchanged-guard wording was
authored before the packet's IR mandate; it is corrected here explicitly rather
than silently rewritten.

Everything else in these clauses is **retained, not superseded**: default-deny
family ownership through `SupportAnalysisIR::family_assignments`
(`SupportSourceKey` is now the addressable key — `check_ownership`
(`crates/slicer-wasm-host/src/support_aggregation.rs`) admits an entry only
for the assigned family AND a holding `support-family:<family_id>` manifest
claim, warn code `1206` unchanged), the extent bound measured **per body
cross-section**, `MAX_BODY_EXTENT_UNITS = 1 << 22`, and the size-contract
fixtures listed in Ruling 3 with their assertions unchanged.

### Ruling 5 (packet orca-feature-gaps_61): `claim:support-base-fill` body writers selected via `support_base_fill_holder`

Traditional support body paths are written by holder modules selected through
the ADR-0076 `support_base_fill_holder` host runtime key (default
`traditional-support-body`; `traditional-support-body-grid` — packet
orca-feature-gaps_53, alternates `support_angle` / `support_angle + 90°` by
support layer parity — and `traditional-support-body-honeycomb` are sibling
holders), NOT by a value-keyed `support_base_pattern` enum (which is
undeclared). Body holders declare
`["support-family:traditional", "claim:support-base-fill"]` (not
`support-generator`), so swapping the holder never suppresses interface or raft
rendering by `traditional-support`. `claim:support-base-fill` is exempt from
global single-winner dedup/conflict and resolved per region (including free-air
carrier regions) via `module_matches_active_region`. Body-path linking runs at
`Layer::SupportPostProcess` under `claim:support-link` (`support-linker`),
sharing the `slicer-path-connect` engine with `infill-linker` (ADR-0025). The
shared first-layer bed flange remains tracked by ticket 242.

Interface-scoped writers join the same list (packet orca-feature-gaps_16):
`traditional-support` (default) and `traditional-support-interface-grid`
declare `["support-family:traditional", "claim:support-interface-fill"]` (the
grid holder carries no `support-generator`) and are selected per region by the
ADR-0076 `support_interface_fill_holder` host runtime key.
`claim:support-interface-fill` is exempt from global single-winner
dedup/conflict and resolved per region (including free-air carrier regions) via
`module_matches_active_region`; a module holding both fill claims must be named
by both holder keys.
