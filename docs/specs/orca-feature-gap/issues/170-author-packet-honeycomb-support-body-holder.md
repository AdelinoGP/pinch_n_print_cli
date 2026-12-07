# 170 — Author packet — honeycomb traditional support body holder

Type: task
Status: resolved
Assignee: wayfinder session (2026-12-06) — claimed and resolved
Blocked by: — (packet `orca-feature-gaps_53_support-base-pattern-holder` supplies the seam; wait for its implementation before `/swarm`)
Map: ../map.md

## Question

Author the honeycomb body-holder packet against the
`traditional-base-pattern:<value>` seam authored by
[135](./135-author-packet-support-base-pattern-holder.md) and
[`orca-feature-gaps_53_support-base-pattern-holder`](../../../spec_packets/orca-feature-gaps_53_support-base-pattern-holder/packet.spec.md).

Canonical `FillHoneycomb::_fill_surface_single` (`Fill/FillHoneycomb.cpp`) is the
only traditional support base pattern whose filler class differs from the line
filler. It emits open hex-wall polylines at cell pitch `spacing / density` (for
support: `support_base_pattern_spacing + flow spacing`), with no previous-layer
anchoring. The `_layer_angle` `idx % 3` 60° rotation is inert for support
because the support path never sets `Fill::layer_id`, so every support layer
uses the externally supplied `filler->angle`.

The packet must:

- Add a `Layer::Support` module holding
  `support-family:traditional` + `traditional-base-pattern:honeycomb` and
  **not** `support-generator`, exactly like the two holders in packet 53.
- Reuse `slicer_core::support_fill` where the hex kernel does not fit; add a
  hex-cell kernel where it does not, with closed/open path semantics matching
  canonical (open wall polylines, not closed loops).
- Include a non-default invariant test (hex cell pitch, open polylines, paths
  clipped to the plan body region), spacing through the filler, and no
  declaration-only disposition.
- Declare no `support_base_pattern` config key (holder-only, Q3); the existing
  planner declaration stays.
- Record the canonical evidence by function name, never line number.

## Constraints

- Use `/spec-packet-generator`; two-file layout, `docs/22_test_quality.md`,
  Authoring Rules 1–6.
- Packet number is the next free `orca-feature-gaps_NN` at claim time.
- ADR-0059 Ruling 5, as added by packet 53, is the governing claim contract.
- Do not add a tree/organic lightning holder; that is a separate family feature.

## Resolved when

The honeycomb holder packet is authored, preflighted, linked from this ticket
and the map, and its implementation plan names the hex kernel plus its
non-default invariant tests. `/swarm` waits for packet 53 to land.

## Answer

**Resolved 2026-12-06; rewritten 2026-12-07 against ADR-0076 and ADR-0025. Packet authored:
[`orca-feature-gaps_61_honeycomb-support-body-holder`](../../../spec_packets/orca-feature-gaps_61_honeycomb-support-body-holder/packet.spec.md)**
(`packet.spec.md` + `implementation-plan.md`, `status: draft`). Self-contained (`Depends on: None`).

### Design (rewritten to conform to ADR-0076 and ADR-0025)

- **ADR-0076 holder-only seam (absorbed from packet 53 / ticket 213):** registers `support_base_fill_holder` in `HOST_RUNTIME_KEYS` (default `"traditional-support-body"`, `omit_from_config_block: true`), undeclares `support_base_pattern` from `traditional-support-planner`, introduces `claim:support-base-fill` across dedup/conflict/dispatch (both `module_receives_slice_region` and free-air `support_carrier_regions`) and `configured_fill_holders` → `validate_startup_dag_with_configured_holders`, and accumulates `OrderedEventCollection`s in `LayerStageCommit::AnchoredEvents`. Ticket [213](./213-reauthor-support-and-tree-brim.md) retains `traditional-support-body-grid` and the remaining support batch (`_15`, `_16`, `_17`, tree-brim).
- **Shallow `Layer::Support` holders:** `traditional-support` drops `SupportPlanRole::SupportBody` emission (retaining interfaces and `RaftRelated`); new `traditional-support-body` (default constant-angle line holder) and `traditional-support-body-honeycomb` (pure honeycomb holder) both hold `["support-family:traditional", "claim:support-base-fill"]` and emit raw clipped segments/walls with no inline linking.
- **Shared geometry kernels:** `slicer_core::support_fill` extracts `fill_rectilinear` + `support_pitches`; ungated `slicer_core::fill_honeycomb::fill_honeycomb` provides a pattern-general pure honeycomb kernel (no inset or linking baked in) reusable by both traditional support and future `Layer::Infill` honeycomb.
- **ADR-0025-aligned `Layer::SupportPostProcess` `@2.0.0` + `support-linker`:** relocates `infill-linker`'s `graph.rs` / `connect.rs` into a narrow `crates/slicer-path-connect` crate (depends only on `slicer-ir`, keeping `slicer-core` and all non-linker guests decoupled); bumps `slicer:layer-support-postprocess` WIT to `@2.0.0` (ADR-0028 Option 1b symmetry: `prior-support-entry` + `support-query-view`); adds `support-linker` (`claim:support-link`) to link traditional `SupportBody` paths along their half-spacing-inset `SupportPlanIR` boundary via `chain_or_connect_infill(..., AnchorParams::solid())` and forward all other entries verbatim; orders `support-surface-ironing` after `support-linker` with `prior_support` pass-through.
- **Pure honeycomb on layer 0:** `traditional-support-body-honeycomb` has no `fill_rectilinear` fallback; canonical's bed-resting first-layer flange (`bottom_z < EPSILON`) is deferred uniformly across all traditional body holders to [242](./242-port-traditional-support-base-flange-first-layer.md).

### Canonical grounding (oracle HEAD `3e1daccd`, read 2026-12-06) — corrections to this ticket's premises

- The cell pitch is `distance = scale(s)/density` with `density = min(1, s / (support_base_pattern_spacing + s))`, so `distance = support_base_pattern_spacing + s`. The repeat is `2·distance`, and parallel walls come in pairs `s` apart.
- The `_layer_angle` `idx % 3` rotation is confirmed inert (`SupportCommon.cpp` sets `layer_id` only on the ironing filler). The pattern is **world-aligned** (`align_to_grid`), so walls coincide layer to layer.
- The direction is `support_angle + π/2` (`_infill_direction`), so wall directions are `{−a, 60°−a, 120°−a} mod 180°`.
- Canonical runs `connect_infill` / `chain_or_connect_infill` along the half-spacing-inset boundary (default anchors 1000/1000); in PnP this boundary linking lives in `support-linker` at `Layer::SupportPostProcess` (ADR-0025).
- `simplify(5·spacing)` passes unscaled mm onto scaled points (~1.8 nm < 100 nm unit), so exact collinear interior vertex removal is equivalent; `smooth_polyline_corners` and `multiline_fill` are no-ops at support defaults.
- **The first bed-resting support layer (`bottom_z < EPSILON`) is never honeycomb** in canonical; that base-flange branch applies to every pattern and is filed under Rule 9 as [242](./242-port-traditional-support-base-flange-first-layer.md).

### Rule 8

The differential plan is in `packet.spec.md` § OrcaSlicer references: block on four 3 mm legs; `support_base_pattern_spacing` ∈ {2.5, 1.0, 0.0}; `support_angle` ∈ {0, 30}; non-flange layers (`layer >= 1`) direction set, pair gap, cell pitch, layer-1 vs layer-5 alignment, linked path reduction, and body length ±2 %. Runs at `/swarm` closure.

### Preflight

Inline 11-point preflight verified against the tree (2026-12-07): every pre-existing symbol, WIT file (`ir-types.wit`, `layer-support-postprocess.wit`, `layer-preparation.wit`), `STAGES` row, `HOST_RUNTIME_KEYS` census/scope fallout, `LayerStageInput` / `NativeLayerRequest` / `SupportOutputBuilder` surfaces, `module_receives_slice_region` + `support_carrier_regions`, `validate_startup_dag_with_configured_holders`, and ADR-0025 / ADR-0059 / ADR-0076 conformance checked. No code changed and no tests ran.
