# 236 — Fix `infill_shift_step` default and restrict shift to canonical CrossZag/LockedZag patterns

Type: task
Status: open
Assignee: —
Blocked by: — **(to be absorbed by packet `orca-feature-gaps_13_infill-pattern-specific-keys`, re-authored by [212](./212-reauthor-infill-holders.md) 2026-12-08: the shift is removed from `rectilinear-infill` and declared only on `locked-zag-infill` at canonical default 0.4. Resolve this ticket at that packet's `/swarm` closure; do not fix it in parallel.)**
Map: ../map.md

## Question

Filed by [182](./182-audit-direct-implemented-tickets-for-canonical-equivalence.md) under Authoring Rule 9 (cross-cutting item X2 routed from [160](./160-graduate-phase2-sota-packet-reauthoring-batches.md); see [182 asset](./182-asset-direct-impl-canonical-equivalence-audit.md) T1).

### Confirmed Divergence (Rule 8 Live Differential, OrcaSlicer 2.5.1 vs `pnp_cli`)

- **Canonical oracle (`OrcaSlicerDocumented` `3e1daccd`):**
  - `PrintConfig.cpp::PrintConfigDef::init_fff_params`: `infill_shift_step` is `coFloat`, default **`0.4`** (range `0..10`).
  - `Fill/Fill.cpp::Layer::make_fills`: `infill_shift_step` shifts `params.horiz_move` **ONLY** when `surface_fill.params.pattern == ipCrossZag || surface_fill.params.pattern == ipLockedZag` (`±scale_(infill_shift_step) * (f->layer_id / 2)`). Plain rectilinear sparse infill and all solid/top/bottom fills are never shifted.
- **Current port (`modules/core-modules/rectilinear-infill/rectilinear-infill.toml` & `modules/core-modules/rectilinear-infill/src/lib.rs::RectilinearInfill::run_infill`):**
  - Manifest default is **`0.0`** (not `0.4`).
  - `RectilinearInfill::run_infill` applies `x_shift_units = mm_to_units(self.infill_shift_step) * if layer_index.is_multiple_of(2) { 1 } else { -1 }` to plain rectilinear `SparseInfill` AND `TopSolidInfill` / `BottomSolidInfill` / `InternalSolidInfill`.
- **Live differential (`cube_20x20x4.stl`, `layer_height=0.2`, `sparse_infill_pattern=rectilinear`, `sparse_infill_density=20%`, `infill_direction=0`, `infill_shift_step=0.4`):**
  - **OrcaSlicer 2.5.1:** L5 `Sparse infill` `xs = [119.858, 121.894, 123.929, 125.965]`; L7 `xs = [119.858, 121.894, 123.929, 125.965]` (**0.000 mm** shift).
  - **Pinch 'n Print:** L5 `Sparse infill` `xs = [116.084, 133.628]` vs L6 `xs = [116.372, 133.916]` (alternating X-shift applied to rectilinear and solid fills).

### Fix & Acceptance

- Remove the non-canonical `infill_shift_step` shift from `RectilinearInfill::run_infill` (and remove `infill_shift_step` from `rectilinear-infill.toml` under Authoring Rule 1 unless/until CrossZag/LockedZag holders exist in `#212`, or move its declaration exclusively to the CrossZag/LockedZag holders with default `0.4`).
- Update affected `rectilinear-infill` tests and verify via Rule-8 differential on `cube_20x20x4.stl` at `infill_shift_step = 0.4`.

## Answer
