# 276 — Evaluate seam planning against post-`PrePass::SlicePostProcess` boundaries

Type: research
Status: open
Assignee: —
Blocked by: — (after `orca-feature-gaps_52_interlocking-beams-slice-postprocess` lands)
Map: ../map.md

## Question

Filed by [218](./218-reauthor-interlocking-beams.md) under Authoring Rule 9 (2026-12-25).

ADR-0077 runs `PrePass::SeamPlanning` before `PrePass::SlicePostProcess`. After `_52` lands, measure against installed `orca-slicer.exe` whether `interlocking_boundary_avoidance == 0` exhibits noticeable seam-placement divergence on interlocked outer contours, and decide whether to keep ADR-0077 ordering or add a seam-reprojection pass.

## Answer
