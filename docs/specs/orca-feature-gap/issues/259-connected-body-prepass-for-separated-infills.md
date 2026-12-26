# 259 — connected-body prepass for `separated_infills` and multi-body `center_of_surface_pattern = each_model`

Type: grilling
Status: resolved
Assignee: coordinator
Blocked by: —
Map: ../map.md

## Question

Filed by [212](./212-reauthor-infill-holders.md) under Authoring Rule 9 while packets `orca-feature-gaps_14_top-bottom-surface-keys` and `orca-feature-gaps_21_top-fill-order-and-calibration-order` were being re-authored (2026-12-10).

Canonical `PrintObject::prepare_infill` (`PrintObject.cpp`) builds per-island body bounding boxes by union-find across layers when `separated_infills` is set or `center_of_surface_pattern == each_model`, and `infill_bounding_box` re-centres fills on them. The tree has no such pass, so packet 14 leaves `separated_infills` out and its `each_model` branch is inexact on multi-body objects. Which prepass or IR seam should carry the per-body boxes to fill modules (host prepass vs module-owned IR), and does it need an ADR? Then implement `separated_infills` and make `each_model` exact.

## Answer

**Ruled (HITL, 2026-12-25): Compute union-find connected-body IDs + bounding boxes in host `PrePass::ShellClassification` (gated when `separated_infills` or `center_of_surface_pattern == each_model` is active), expose read-only via `SliceRegionView`, and record a short ADR.**

- Follows the map's 4-seam rule: multiple infill holders consume this whole-print topological analysis, so it belongs on an existing host prepass IR rather than a new WASM prepass stage.
- Zero runtime cost when neither `separated_infills` nor `each_model` is active.
- Follow-up implementation packet to be queued after packet `orca-feature-gaps_14_top-bottom-surface-keys` lands.
