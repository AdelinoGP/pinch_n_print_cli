# 241 — Evaluate `minimum_sparse_infill_area` on post-wall-inset infill area instead of gross slice area

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Filed by [182](./182-audit-direct-implemented-tickets-for-canonical-equivalence.md) under Authoring Rule 9 (auditing direct-impl ticket [35](./35-author-packet-p28-minimum-sparse-infill-area.md); see [182 asset](./182-asset-direct-impl-canonical-equivalence-audit.md) T5).

### Confirmed Divergence (Rule 8 Live Differential, OrcaSlicer 2.5.1 vs `pnp_cli`)

- **Canonical oracle (`OrcaSlicerDocumented` `3e1daccd`):**
  - `src/libslic3r/LayerRegion.cpp::LayerRegion::prepare_fill_surfaces`: compares each **post-wall-inset** internal infill island (`expansion_zones[1].expolygons`, i.e., after perimeter generation and top/bottom expansion) against `scale_(scale_(minimum_sparse_infill_area.value))`, converting islands with `area <= min_area` into `stInternalSolid`.
- **Current port (`crates/slicer-runtime/src/slice_postprocess_prepass.rs::convert_small_sparse_islands`):**
  - Evaluates the threshold during PrePass on the **gross pre-wall-inset** slice polygon area instead of the post-wall-inset sparse infill area.
- **Live differential (`pillar_5x5x6.stl` [gross `25 mm²`, post-2-wall `~11 mm²`], `wall_loops=2`, `sparse_infill_density=15%`, `top_shell_layers=2`, `bottom_shell_layers=2`, `minimum_sparse_infill_area=15`, Layer 15):**
  - **OrcaSlicer 2.5.1:** L15 types = `['Inner wall', 'Internal solid infill', 'Outer wall']` (converted to solid).
  - **Pinch 'n Print:** L15 types = `['Inner wall', 'Outer wall', 'Sparse infill']` (left sparse because `25 > 15`).

### Fix & Acceptance

- Move `minimum_sparse_infill_area` island conversion to operate on post-wall-inset sparse infill regions (after perimeter inset / before infill generation) so islands whose interior infill area is `<= minimum_sparse_infill_area` convert to `InternalSolidInfill`, matching `LayerRegion::prepare_fill_surfaces`.
- Verify via Rule-8 differential on `pillar_5x5x6.stl` (`minimum_sparse_infill_area = 15` → `Internal solid infill`; `= 0` → `Sparse infill`).

## Answer
