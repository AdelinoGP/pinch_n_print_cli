# 213 — Re-author support base/interface/contacts and tree-support brim (packets 53, 15, 16, 17, tree brim pair)

Type: task
Status: resolved (2026-12-10)
Assignee: wayfinder session — claimed 2026-12-10
Blocked by: 159 (resolved 2026-12-02) — **unblocked; on the frontier (pushed 2026-12-07)**
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`.
Map: ../map.md

## Question

Graduated by [160](./160-graduate-phase2-sota-packet-reauthoring-batches.md)
(Phase 2 batch P5).

- **Re-author draft packet `orca-feature-gaps_53_support-base-pattern-holder`
  holder-only** ([ADR-0076](../../../adr/0076-pattern-selection-is-holder-only-via-extension-keys.md)).
  Select through a support-base holder extension key, not value-keyed
  `traditional-base-pattern:<value>` claims. **Undeclare
  `support_base_pattern`** (153's "stays declared" clause is superseded).
  Keep its other findings:
  - multi-writer `Layer::Support` (accumulating `OrderedEventCollection`s);
  - the ADR-0059 Ruling 5 need;
  - the shared scan-fill kernel.
  - **2026-12-07 delta (packet 61 rewrite, [170](./170-author-packet-honeycomb-support-body-holder.md)):**
    draft packet `orca-feature-gaps_61_honeycomb-support-body-holder` now defines
    the ADR-0076 `claim:support-base-fill` / `support_base_fill_holder` seam,
    undeclares `support_base_pattern`, extracts `slicer_core::support_fill` +
    `traditional-support-body`, accumulates `AnchoredEvents`, and adds ADR-0059
    Ruling 5. When authoring 213, coordinate with packet 61: if packet 61 lands
    first, packet 53 shrinks to `traditional-support-body-grid` (or folds onto
    the same seam) and retires draft packet 53's obsolete selector design.
- **`_16`.** Interface fill holders on the same seam, holder-only.
- **`_15`.** Contact-loop generator. The spacing default 0.4→0.5 is X8,
  handled in ticket 221.
  - The bottom `-1` mirror is host-side (`BOTTOM_AUTO_BASES`).
  - Coordinate with `support-generation-remediation_07_organic-tree-engine`,
    which also declares `support_interface_spacing` on the tree planner.
- **`_17`.** The five host-declared support keys that have no readers.
  `enforce_support_layers` is X9, handled in ticket 221.
- **Tree-support brim pair.** `tree_support_auto_brim` and
  `tree_support_brim_width` (classic `TreeSupport::draw_circles`). The six
  organic keys are **not** here: they belong to
  `support-generation-remediation_07_organic-tree-engine`.
- **Draft packet `orca-feature-gaps_44_organic-tree-support-keys` was
  deleted** on 2026-12-02 under 160's ruling (`git rm`). Its brim design can be
  recovered from git history if useful.

Drift: [158 asset](./158-asset-packet-drift-triage.md), rows 15–17 and 44.

**Late-merge delta ([159](./159-gate-merge-closed-perf-and-proptest-into-branch.md)):** `prepass-support-geometry` is at 2.1.0 with `print-plane-occupancy` (t148). Both support planners declare the belt keys, and the belt support floor is in the modules (`cbb7cf58`).

## Answer

Resolved 2026-12-10. All five support/tree-brim packets are authored (`status: draft`, modern two-file `packet.spec.md` + `implementation-plan.md` layout; nine legacy `design.md`/`requirements.md`/`task-map.md` files removed via `git rm` from packets 15, 16, and 17) and passed two rounds of adversarial cold preflight (round 1 on Mistral DeepSeek caught inverted interface-angle logic in 16, unsatisfiable AC-3 in 53, `ORCA_CONFIG_PADDING` / `OverhangCluster` / line-width errors in 17, `t0`/`t1` & per-expolygon walk errors in 15, and an invented coarse-quad brim gate in 65; round 2 on Mistral GLM 5.3 passed 16, 17, 53, and 65 outright and caught one remaining blocker in 15 — the dropped 1-unit `SCALED_EPSILON` dedupe cushion — which was fixed along with AC-2's coordinate frame and structural bounds).

### Packets authored

- **`docs/spec_packets/orca-feature-gaps_53_support-base-pattern-holder/`** (re-authored in place, `Depends on` packet 61): shrinks to one holder-only module, `traditional-support-body-grid`, on packet 61's ADR-0076 `claim:support-base-fill` / `support_base_fill_holder` seam (`support_angle` on even layers, `support_angle + 90°` on odd layers, canonical `smpRectilinearGrid`). Records the old draft's value-keyed `traditional-base-pattern:<value>` selector as retired.
- **`docs/spec_packets/orca-feature-gaps_16_support-interface-fill-claim-holders/`** (re-authored in place, `Depends on` packet 61): establishes `claim:support-interface-fill` / `support_interface_fill_holder` (default `"traditional-support"` — the renderer stays the default rectilinear holder rather than being extracted), ships `traditional-support-interface-grid` (`smipGrid`, two families at base angle / +90°), and fixes the renderer's non-canonical interface layer alternation by holding interface roles at constant `support_angle + 90°` (fixing even layers; odd layers were already canonical).
- **`docs/spec_packets/orca-feature-gaps_15_support-interface-spacing-and-loops/`** (re-authored in place, `Depends on: None`): contact loops only — declares `support_interface_loop_pattern` on `traditional-support` and ports `LoopInterfaceProcessor::generate` at `n_contact_loops = 1` into ungated `slicer_core::support_loops::contact_loops` (preserving canonical's `circle_distance - 1` unit `SCALED_EPSILON` cushion and per-expolygon walk state). Defers `support_interface_spacing` `0.4 → 0.5` to [221](./221-direct-config-and-surface-keys.md) (X8), notes the `-1` mirror is live in host `BOTTOM_AUTO_BASES`, and explicitly overrides 213's `support-generation-remediation_07` coordination note (canonical tree engines have no contact loops).
- **`docs/spec_packets/orca-feature-gaps_17_support-support-keys/`** (re-authored in place, `Depends on: None`): wires the four keys that lack decision points — `support_critical_regions_only`, `support_remove_small_overhang` (per-layer component port with `line_width_mm` dilation and bounded divergence recorded against canonical 3-D `OverhangCluster`), `support_object_first_layer_gap`, and `support_bottom_z_distance` (traditional family; drops tree planner's redundant `default = 0.2`). Keeps `enforce_support_layers: 0` severed and pinned with AC-N1 for [221](./221-direct-config-and-surface-keys.md) (X9), and leaves `ORCA_CONFIG_PADDING` untouched.
- **`docs/spec_packets/orca-feature-gaps_65_tree-support-brim/`** (new, `Depends on: None`): classic-engine first-layer bed brim (`tree_support_auto_brim` and `tree_support_brim_width`) in `tree-support-planner`, porting `TreeSupport::draw_circles` including the `MIN/MAX_BRANCH_RADIUS_FIRST_LAYER` auto-clamp formula and brimming both fine circles and coarse quads (matching canonical). Organic tree keys stay with `support-generation-remediation_07_organic-tree-engine`.

### Cross-ticket impacts & Rule 9 follow-ups

- Filed [268](./268-support-interface-concentric-and-remaining-holders.md) (`ipConcentric`, `ipRectilinearInterlaced`, and `ipSpiralInset` holders on `claim:support-interface-fill`).
- Filed [269](./269-support-critical-regions-only-bottom-bridge-predicate.md) (`support_critical_regions_only` second canonical read in `PrintObject.cpp`'s `bottom_is_fully_supported` → `stBottomBridge` predicate).
- Coordination note added to [221](./221-direct-config-and-surface-keys.md) confirming X8 (`support_interface_spacing` 0.4→0.5) and X9 (`enforce_support_layers` severance) are untouched by packets 15 and 17.
- Ticket [135](./135-author-packet-support-base-pattern-holder.md)'s requested base-pattern seam is now split across packet 61 (seam + default + honeycomb), packet 53 (grid), and packet 16 (interface).
- Census coordination: only packets 61 and 16 add `HOST_RUNTIME_KEYS` rows (`host_runtime_rows_are_exact`); packets 15, 17, 53, and 65 add module-manifest keys only. `docs/15_config_keys_reference.md` should be regenerated after the last of 15/16/17/53/65 lands.
