# 278 — Suppress XY compensation on MM-painted and fuzzy-skin-painted objects (`PrePass::SliceTransform`)

Type: task
Status: open
Assignee: —
Blocked by: — (after `orca-feature-gaps_49_elefant-foot-slice-postprocess` lands)
Map: ../map.md

## Question

Filed by [217](./217-reauthor-shell-prepass-and-slice-compensation.md) under Authoring Rule 9 (2026-12-25).

Canonical `PrintObject::slice_volumes` (`PrintObjectSlice.cpp`) suppresses `xy_contour_compensation` / `xy_hole_compensation` with a critical warning when `filament_diameter.size() > 1 && is_mm_painted()` or `is_fuzzy_skin_painted()`. Because `PrePass::PaintSegmentation` runs after `PrePass::SliceTransform`, verify whether `MeshObjectView.paint_layers` carries both signals and wire suppression + diagnostic if present, or add the missing flag.

## Answer
