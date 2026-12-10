# 256 — unshipped canonical sparse patterns: `fill_multiline` and model-alignment obligations

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Filed by [212](./212-reauthor-infill-holders.md) under Authoring Rule 9 while packet `orca-feature-gaps_11_infill-angle-and-multiline-keys` was being re-authored (2026-12-10).

Packet 11 wires `fill_multiline` and `align_infill_direction_to_model` into every **shipped** sparse holder. Canonical also applies them in fill classes that have no PnP holder yet: `FillHoneycomb`, `Fill3DHoneycomb`, `FillTpmsD`, `FillTpmsFK`, `FillConcentric` (as sparse), `FillPlanePath` (as sparse), `FillAdaptive` (adaptive and support cubic, including its line-spacing factor), and `FillGrid` / `FillTriangles` / `FillStars` / `FillCubic` through their trapezoidal path. Decide per pattern whether a holder ships (link the owning ticket) and record, as an acceptance obligation on each, that the holder reads both keys with canonical semantics. No code change until a holder exists; this ticket is the binding record of the obligation.

## Answer
