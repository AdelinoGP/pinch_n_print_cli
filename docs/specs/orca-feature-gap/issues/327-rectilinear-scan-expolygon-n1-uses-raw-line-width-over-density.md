# 327 — Rectilinear N=1 `scan_expolygon` spacing uses raw line width/density instead of flow spacing

Type: bug
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Filed by packet 11 (`orca-feature-gaps_11_infill-angle-and-multiline-keys`) at closure (2026-12-26), Rule 8 case 1.

The port's `rectilinear-infill` `scan_expolygon` N=1 path computes its line spacing as `mm_to_units(line_width / sparse_infill_density)` (raw width 0.45 / 0.2 = 2.25 mm). Canonical `Fill::fill_surface` / `FillRectilinear` space lines by the sparse flow spacing `line_width_to_spacing(width, layer_height) / density` (0.40708 / 0.2 = 2.035 mm at `line_width = sparse_infill_line_width = 0.45`, `layer_height = 0.2`). The N ≥ 2 `fill_surface_by_multilines` branch already uses flow spacing; only the N=1 `scan_expolygon` path keeps the raw-width formula.

Rule 8 case 1 measured the N=1 sparse leg-gap mode: OrcaSlicer 2.5.1 `2.04 mm` (2.035 rounded), port `2.25 mm`; at N=2 both sides pair at `0.41 mm` (0.407) with pair-centre period 4.07 mm.

## Answer

Align the N=1 rectilinear leg spacing with `line_width_to_spacing(sparse_width, layer_height) / density` (or document why the pre-packet N=1 output is intentionally frozen), and update AC-4's "default unchanged" evidence if the canonical fix changes baseline output.
