# 259 — connected-body prepass for `separated_infills` and multi-body `center_of_surface_pattern = each_model`

Type: grilling
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Filed by [212](./212-reauthor-infill-holders.md) under Authoring Rule 9 while packets `orca-feature-gaps_14_top-bottom-surface-keys` and `orca-feature-gaps_21_top-fill-order-and-calibration-order` were being re-authored (2026-12-10).

Canonical `PrintObject::prepare_infill` (`PrintObject.cpp`) builds per-island body bounding boxes by union-find across layers when `separated_infills` is set or `center_of_surface_pattern == each_model`, and `infill_bounding_box` re-centres fills on them. The tree has no such pass, so packet 14 leaves `separated_infills` out and its `each_model` branch is inexact on multi-body objects. Which prepass or IR seam should carry the per-body boxes to fill modules (host prepass vs module-owned IR), and does it need an ADR? Then implement `separated_infills` and make `each_model` exact.

## Answer
