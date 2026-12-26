# 328 — Lightning-infill sparse extrusion length diverges from OrcaSlicer 2.5.1

Type: question
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Filed by packet 11 (`orca-feature-gaps_11_infill-angle-and-multiline-keys`) at closure (2026-12-26), Rule 8 cases 1 and 2.

On the synthetic 20 × 20 × 10 mm cube at 20 % sparse infill, `infill_direction = 0`, OrcaSlicer 2.5.1 emitted sparse `Sparse infill` length 2076 mm at `fill_multiline = 1`, 2227 mm at N = 2, 427 mm at N = 3 and 131 mm at N = 10. The port (`lightning-infill`) emitted 4512 mm, 3452 mm, 2383 mm and 1605 mm respectively. On the holed plate at N = 2 the binary emitted 560 mm vs the port's 3425 mm (N = 1: 1785 vs 3111 mm).

The `fill_multiline` wiring itself is pinned by AC-6 (`supporting_radius = round(w·N/d)` = 45000 at N = 2 / 22500 at N = 1, and the multiline outline application), so the length gap is in the pre-existing lightning tree/radius geometry rather than the multiline key. It needs a separate parity audit against `FillLightning` / `Lightning::Generator`.

## Answer

Audit the port's lightning tree generator against canonical `FillLightning::_fill_surface_single` and `Lightning::Generator::Generator` (tree radius, pruning, root placement, outline smoothing), independent of packet 11's multiline key.
