# 288 — Helical `z_hop_types = "spiral"` emission and continuous `seam_overhang` (mm) from `seam-placer`

Type: task
Status: open
Assignee: —
Blocked by: — (after `orca-feature-gaps_23` and `orca-feature-gaps_31` land)
Map: ../map.md

## Question

Filed by [214](./214-reauthor-retraction-and-scarf-seam.md) under Authoring Rule 9 (2026-12-25).

1. Canonical `GCodeWriter::eager_lift` / `travel_to_xyz` (`GCodeWriter.cpp`) emit helical spiral lift arcs gated by `spiral_lift_fits_printable_area` (packet `_23` parses `spiral` and falls back to normal vertical lift). Implement helical spiral lift + printable-area bounds check and retire the deviation row.
2. Canonical `SeamPlacer::place_seam` (`SeamPlacer.cpp`) emits continuous `seam_overhang` (mm) for `scarf_overhang_threshold` (packet `_31` conservatively approximates from `Point3WithWidth::overhang_quartile`). Publish continuous `seam_overhang` from `seam-placer`, switch `_31` to `seam_overhang < scarf_overhang_threshold * 0.01 * line_width`, and retire the deviation row.

## Answer
