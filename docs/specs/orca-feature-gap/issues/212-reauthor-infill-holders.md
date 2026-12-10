# 212 — Re-author infill holders and pattern keys (packets 11(b), 12, 13, 14(b), 21)

Type: task
Status: resolved (2026-12-10)
Assignee: wayfinder session — claimed 2026-12-08
Blocked by: 159 (resolved 2026-12-02) — **unblocked; on the frontier (pushed 2026-12-07)**
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`.
Map: ../map.md

## Question

Graduated by [160](./160-graduate-phase2-sota-packet-reauthoring-batches.md)
(Phase 2 batch P4). Every pattern axis is **holder-only**
([ADR-0076](../../../adr/0076-pattern-selection-is-holder-only-via-extension-keys.md)).
No `*_pattern` → holder mapping and no reject lists. New holder keys are
`HOST_RUNTIME_KEYS` extensions.

- **`_11(b)`.** `fill_multiline` + `align_infill_direction_to_model`. A
  host-published `model_rotation_deg` must be in `HOST_RUNTIME_KEYS`.
  (`_11(a)` is direct implementation, in ticket 221.)
- **`_12`.** Split into three:
  - (a) crosshatch/monotonic holders;
  - (b) `infill-gap-fill` + `gap_fill_target`;
  - (c) narrow-solid detection.
  Re-check internal-solid → `claim:top-fill` after 127.
- **`_13`.** `skin_infill_density` as `percent`. `*_line_width` as
  `float_or_percent` + `base_key = "nozzle_diameter"`. Locked-zag declares
  `infill_shift_step` (see X2 in ticket 182).
- **`_14(b)`.** The six center/surface fillers, holder-only. (`_14(a)`, the
  density keys, is direct implementation in ticket 221.)
- **`_21`.** Fill-order keys as `enum`. Verify `"1"` bool ingestion.

Drift: [158 asset](./158-asset-packet-drift-triage.md), rows 11–14 and 21.

- **Folded from [165](./165-audit-post-snapshot-upstream-additions.md) (2026-12-04):** add `center_of_surface_pattern` (`_14(b)`/`_21` plane-path holders), `separated_infills`, and `sparse_infill_smooth_factor`; `top_surface_fill_order` & `bottom_surface_fill_order` reconciled in `04`/`05`.

## Answer

## Packet Queue

Session plan (2026-12-08, spec-packet-generator batch protocol, orchestrated
mode). Legacy drafts are re-authored **in place** (collapse to the two-file
layout, `git rm` the legacy `requirements.md` / `design.md` / `task-map.md` /
`preflight-report.md`); the two `_12` split-offs take the next free
`orca-feature-gaps_<NN>` numbers, re-derived from disk at authoring time.

| # | packet slug | goal (one sentence) | depends on | status | packet dir |
|---|-------------|---------------------|------------|--------|------------|
| 1 | infill-pattern-holder-mapping (`_12(a)`) | Ship crosshatch and monotonic fill holders, holder-only per ADR-0076, and settle which holder axis owns internal-solid fill after 127. | - | generated | `docs/spec_packets/orca-feature-gaps_12_infill-pattern-holder-mapping/` |
| 2 | infill-pattern-specific-keys (`_13`) | Ship lateral-lattice, lateral-honeycomb and locked-zag sparse holders with their own keys; resolve X2 (`infill_shift_step`). | #1 | generated | `docs/spec_packets/orca-feature-gaps_13_infill-pattern-specific-keys/` |
| 3 | infill-gap-fill (`_12(b)`) | Make gap fill a fill-side pass gated by `gap_fill_target`. | packet `orca-feature-gaps_60_prepass-slice-postprocess-seams` (implemented) | generated | `docs/spec_packets/orca-feature-gaps_63_infill-gap-fill/` |
| 4 | narrow-internal-solid-concentric (`_12(c)`) | Port canonical narrow internal-solid detection (concentric override inside the internal-solid holder). | #1 | generated | `docs/spec_packets/orca-feature-gaps_64_narrow-internal-solid-concentric/` |
| 5 | top-bottom-surface-keys (`_14(b)`) | Ship the six surface fillers holder-only, plus folded `center_of_surface_pattern`, `sparse_infill_smooth_factor`, `separated_infills`. | #1 | generated | `docs/spec_packets/orca-feature-gaps_14_top-bottom-surface-keys/` |
| 6 | top-fill-order-and-calibration-order (`_21`) | Fill-order keys as `enum` driving `order_lock` on center-based surface fills; extend order-lock remap to all infill vectors. | #5 | generated | `docs/spec_packets/orca-feature-gaps_21_top-fill-order-and-calibration-order/` |
| 7 | infill-angle-and-multiline-keys (`_11(b)`) | `fill_multiline` and `align_infill_direction_to_model` (host-published `model_rotation_deg` in `HOST_RUNTIME_KEYS`). | #1, #2 | generated | `docs/spec_packets/orca-feature-gaps_11_infill-angle-and-multiline-keys/` |

### Row #3 block record (2026-12-09)

Packet `orca-feature-gaps_63_infill-gap-fill` was written and went through two fix rounds. The third independent preflight verified every round-2 fix and independently re-derived the AC-14 and AC-15 values from canonical `Fill::_create_gap_fill` (`FillBase.cpp`); they match. **One blocking finding remains (B6, criteria):**

- **The flaw.** D4.3 assigns each *whole* linked segment to the ExPolygon containing its midpoint. `link_paths_without_offset` (`modules/core-modules/infill-linker/src/orchestrate.rs`) clips each region's segments against the *union* boundary of the wall-sharing group, so a clipped segment has no vertex on the shared A/B boundary.
- **The consequence.** In a modifier region B nested inside A, A's scan lines run straight through B and their midpoints fall in E_B. A's own portions then contribute no coverage, and gap fill prints over A's extruded line. That is the over-extrusion the round-2 B1 fix was meant to remove.
- **Why AC-15 misses it.** Its fixture places a vertex on the boundary at (0,0)→(5,0)→(10,0).
- **Fix.** Clip every same-role segment of the object to `E ⊕ b`, where `b` is the linker overlap band sized from `infill_overlap` and spacing (state `b` and its bound against AC-14 case 1's 0.16 mm gap). Build `C_E` from the clipped pieces, and skip E when no piece lies inside E. Rewrite AC-15 as a single segment (0,0)→(10,0), and add a nested-modifier ring case. Step 5's red variant becomes "midpoint assignment yields a spine inside A's line".

To unblock: one more author round on exactly B6, then an independent `/spec-review --preflight`.

### Row #2 block record (2026-12-09)

Packet `orca-feature-gaps_13_infill-pattern-specific-keys` was re-authored in place and went through two fix rounds. The third independent preflight confirmed every round-2 fix (F1–F5) against the oracle and independently re-derived the AC-4 segment counts (9 / 11 / 22) and the AC-7 `horiz_move` sequence. **One blocking finding remains (B1, criteria):**

- **The `+1` line can never be emitted.** On the odd-`gap_line` branch of canonical `fill_surface_by_lines` (`FillRectilinear.cpp`), the shift is always positive, so the extra line lands beyond `bbox.max`, outside every polygon. With the extended bbox's margin, the branch cannot change any emitted segment count.
- **AC-7 is therefore false as written.** It claims the count "includes the +1 … which the test triggers". A port that omits the `+1` passes, and a derivation that includes it is off by one. The branch is also unreachable at the stated density without skin density ≳ 51 %.
- **Fix.**
  - AC-7: drop the `+1` clause. Assert the count of lines intersecting the ring (equal across layers) plus the phase ≡ refpt.x′ + horiz_move (mod ls), naming the frame.
  - AC-1: assert the gap_line branches through a named private helper that returns `(x0, n_vlines)` in `fill_lines.rs` `mod tests`.
  - Non-blocking N1–N5 from that review: the ring hole in the AC-4 wording; explicit holders in AC-N2 so ticket 246 cannot invert the control; the AC-4 envelope `(W−2ls, W]`; the ±1-unit congruence tolerance.

To unblock: one more author round on exactly B1 (plus N1–N5), then an independent `/spec-review --preflight`.

### Row #1 block record (2026-12-09)

Packet `orca-feature-gaps_12_infill-pattern-holder-mapping` was re-authored in place and went through two fix rounds. The third independent preflight passed checklist items 1–7 and 9–11 and map Rules 1–9. It confirmed the round-2 fixes against the oracle (the `FillCrossHatch::_fill_surface_single` short drop, the `FillBase.hpp` `overlap(0.)` default, and the ADR-0025 intersection rule) and confirmed that the `MeshSourceGuard` placement is sound. **Two blocking findings remain (criteria, both false-green):**

- **B1 (AC-7).** The short-drop check only asserts that a fragment with `L > 0.8·s_flow` survives, so a module with no drop passes. The notched fixture must also produce a hand-derived fragment with `L' < 0.8·s_flow` that exists after the clip and before the drop, and the AC must assert that fragment is absent.
- **B2 (AC-12).** "Order locks compared structurally" is unchecked. `compare_segment` (`crates/slicer-runtime/tests/common/parity_invariants.rs`) compares only point count, role and points. Either add an explicit native-vs-WASM order-lock grouping check, or extend `compare_segment`.
- **Non-blocking items from that review:**
  - Add the extra Step 1 verify commands `gcode_header_thumbnail_config_blocks` and `host_keys_doc_lock`.
  - Fix the leftover "four" wording (`claims_controls.rs`, `property_scheduler_claims.rs`, the `FILL_CLAIM_IDS` doc in `validation.rs`, `docs/04_host_scheduler.md`).
  - Exempt ADR-0063 order-locked producers in the ADR-0025 amendment.
  - Correct Step 4's "also the linker's boundary" (ticket 254).
  - State that `HostUnavailable` → `ModuleError` is `fatal = true`.
  - Make the guard binding name consistent between the spec and the plan.
  - Renumber AC-12.

To unblock: one more author round on exactly B1, B2 and the non-blocking items, then an independent `/spec-review --preflight`. Rows #4, #5 and #7 depend on this row, and row #6 depends on #5, so they stay `pending`.

### Row #2 — generated (2026-12-09)

After the user authorised one extra round, the round-4 independent preflight returned **PASS** on all 11 checklist items and map Rules 1–9. It independently re-derived the AC-1 `(x0, n_vlines)` pairs and the AC-7 frame against canonical `fill_surface_by_lines` (`FillRectilinear.cpp`). Non-blocking items still open:
- **NB1:** AC-7's "equal across same-parity layers whatever the shift" reasoning is false in general, although the fixture gives 22 on all five layers. Assert a hand-derived count for each layer instead.
- **NB2:** pin the line width and layer height (0.45 / 0.2) in AC-4 and AC-7.
- **NB3:** state trunc semantics for `apply_horiz_move`, or use an even `ls`.

Implementation still waits on row #1.

### Row #3 — generated (2026-12-09)

After the user-authorised extra round fixed B6 with a clip to `E ⊕ b`, where `b = max(0, (infill_overlap − 0.5)·line_width)` mirrors `ExPolygonWithOffset::for_infill_overlap`, the round-4 independent preflight returned **PASS**. It independently re-derived AC-13 and both AC-15 cases against oracle HEAD `3e1daccd`.

Non-blocking items still open:
- **N1:** scope the AC-13 path count to E2, or state the region total of 2.
- **N2:** label the D6 `infill_overlap` canonical column as the analogous `infill_wall_overlap` extent; per ticket 105, `infill_overlap` is PnP-specific.
- **N3:** specify what happens when a source path's width is non-uniform.
- **N4:** clip each source path separately so its width carries over.

Implementation waits for packet `orca-feature-gaps_60_prepass-slice-postprocess-seams`.

### Row #1 — generated with a known AC-7 defect (user ruling, 2026-12-09)

After the user-authorised extra round, the round-4 independent preflight resolved B2 (order-lock parity in AC-11), confirmed the renumbering, and closed every non-blocking item. **One finding remains, B1′ (AC-7):** the short-drop check does not bound `L` from above, so a module dropping at the linker threshold still passes.

**User ruling:** accept packet 12 as generated with AC-7 recorded as a known false-green, to be fixed during `/swarm`. The defect and its worked fix (the rib fixture, `0.8·s_flow < L < min(0.8·ls, 0.8·w/d)`, `L = 1.0929`, `L' = 0.1929 mm`), plus the remaining "four"-wording fallout, are written into the packet's `## Open questions` as a `[FWD]`, so the implementer sees them in the packet itself.

### Row #4 — generated (2026-12-10)

Packet `orca-feature-gaps_64_narrow-internal-solid-concentric` went through three independent preflight rounds. On the seam-origin question, verifying the oracle (`Print.hpp::trafo_centered()`, `PrintObject.cpp` `m_center_offset = Point::new_scale(bbox_center.x(), bbox_center.y())`) proved canonical object-local `(0, 0)` IS the object's XY bounding-box center in world space, so `slicer_sdk::host::object_bounds(object_id)` provides exact canonical parity with zero new WIT/IR surface (and avoids a broken `ObjectMesh.transform` assumption on 3MF). Round 3 confirmed all round-2 findings resolved (`object_bounds` seam origin + `HostUnavailable` AC-N3, `layer-preparation.wit` include pin and `@1.0.0` hold, `seam_gap min = 0`, shared `variable_width::{clip_end, to_thick_polyline}` with `distance_mm`, and N-a–N-j). The two remaining mechanical round-3 blockers (B-1: opposite-origin flip run in AC-5; B-2: scoping `! rg` to `CURRENT_INFILL` in `docs/02_ir_schemas.md`) plus N-1–N-4 were patched directly in `packet.spec.md`. WIT ordering note: §64 majors `slicer:ir-handles` and `slicer:layer-infill-postprocess` to `@2.0.0`; §63 keeps `1.0.0` and defers to implementation-time ADR-0045 practice. Implementation waits on row #1.

### Row #5 — generated (2026-12-10)

Packet `orca-feature-gaps_14_top-bottom-surface-keys` went through three independent preflight rounds. Round 3 confirmed all round-2 findings resolved without regression: internal solid corrected to canonical `erSolidInfill` (`EachSurface` snug box + `intersection_pl`, deleting `PlanePathParams::internal_solid` and `InfillPolylineClipper`), `clip_end(..., distance_mm: f64)` aligned with §64, AC-15 base angle + four cases aligned with §11, AC-7 Octagram geometry fixed, AC-16 `HostUnavailable` added, and all N2–N10 + ADR-0076 addendum items resolved. The one remaining round-3 blocker (B1: AC-N2 enum fallback `"each_part"` → `EachSurface` at consumption rather than a non-existent `validate_extension` rejection) plus N1 (`real_registry()` projection) and N2 (`denied_scopes = ["tool"]` on `seam_gap`) were patched directly in `packet.spec.md` and `implementation-plan.md`. Implementation waits on row #1.

### Row #6 — generated (2026-12-10)

Packet `orca-feature-gaps_21_top-fill-order-and-calibration-order` went through three independent preflight rounds. Round 3 confirmed B1 (AC-3 reverses paths instead of rejecting a legal whole-block move per ADR-0062, plus positive whole-block move case), N-A–N-H, and Map Rules 1–9 PASS. The one remaining round-3 doc-impact blocker (N1: `docs/ORCA_CONFIG_REFERENCE.md` predates `top/bottom_surface_fill_order`, so Step 3 must not classify them into `ORCA_CONFIG_REJECTED_KEYS`) plus N4 (installed OrcaSlicer `02.08.01.55` carries all three keys) were patched directly in `packet.spec.md` and `implementation-plan.md`. Steps 1–2 depend on nothing and should land before rows #1, #4, #5 verify locked emission; Steps 3–6 wait on row #5.

### Row #7 — generated (2026-12-10)

Packet `orca-feature-gaps_11_infill-angle-and-multiline-keys` returned **PREFLIGHT PASS (0 failures)** on round 3 across all 11 checklist items and all round-2 findings (`multiline_min_arc_mm = 0` at `N = 1` + sub-`s` AC-8 case, AC-12 aligned with §14 AC-15, twelve-reader/five-holder/three-ticket counts, Rule 8 case 4 135° move direction, and N-A–N-H). The two low-severity hygiene notes (citing ticket 260 in place of "Queue row #5" for Rule 9, and renaming AC-12's fourth case to "Discrimination") were patched directly in `packet.spec.md`. Steps 1 and 9 wait on rows #1 and #2.

### Tickets filed under Rule 9

246–267: [246](./246-rule-canonical-default-fill-holders.md), [247](./247-bridge-and-void-solid-pattern-coupled-to-top-pattern.md), [248](./248-crosszag-and-zigzag-sparse-holders.md), [249](./249-locked-zag-cross-region-merge.md), [250](./250-rectilinear-infill-layer-alternation-and-anchor.md), [251](./251-gap-fill-cross-region-surface-merge.md), [252](./252-fill-side-gap-fill-tool-selection.md), [253](./253-support-postprocess-same-stage-ir-cycle.md), [254](./254-infill-linker-sparse-spacing-vs-canonical-flow-spacing.md), [255](./255-port-internal-bridge-angle-from-lower-sparse-direction.md), [256](./256-unshipped-sparse-patterns-must-read-multiline-and-alignment.md), [257](./257-gyroid-wave-spacing-uses-line-width-not-flow-spacing.md), [258](./258-spiral-inset-surface-holder.md), [259](./259-connected-body-prepass-for-separated-infills.md), [260](./260-sparse-role-holders-for-surface-fillers-and-smoothing.md), [261](./261-reversible-infill-linker-bypass.md), [262](./262-calibration-lock-on-linker-linked-top-fills.md), [263](./263-finalization-boundary-splits-order-lock-blocks.md), [264](./264-narrow-internal-solid-split-across-sibling-regions.md), [265](./265-min-nozzle-across-extruders-for-concentric-arachne.md), [266](./266-concentric-cross-expolygon-reorder.md), [267](./267-infill-gap-fill-exclude-narrow-internal-solid.md). Coordination notes added to [214](./214-reauthor-retraction-and-scarf-seam.md), [221](./221-direct-config-and-surface-keys.md), and [236](./236-fix-infill-shift-step-default-and-pattern-gate.md).
