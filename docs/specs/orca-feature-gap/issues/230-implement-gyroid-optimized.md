# 230 — Implement `gyroid_optimized` in `gyroid-infill` (direct)

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Filed by [165](./165-audit-post-snapshot-upstream-additions.md) (see [165 asset](./165-asset-post-snapshot-upstream-additions.md)).

Implement `gyroid_optimized` (`coBool`, default `false`, Tier B) directly in `modules/core-modules/gyroid-infill`.

### Canonical Read Sites (`OrcaSlicerDocumented` `3e1daccd`)

- `src/libslic3r/Fill/Fill.cpp` (`group_fills`, `Layer::make_fills`, `Layer::generate_sparse_infill_polylines_for_anchoring`)
- `src/libslic3r/Fill/FillGyroid.cpp::FillGyroid::_fill_surface_single`

### Constraints & Acceptance

- Read `FillGyroid.cpp::FillGyroid::_fill_surface_single` verbatim at claim time; self-contained wave-shape branch inside `gyroid-infill` with no IR/WIT change.
- Default `false` stays byte-identical; `gyroid_optimized = true` produces canonical optimized gyroid paths.
- **Rule 8 live differential** against installed `orca-slicer.exe` on a synthetic cube comparing `gyroid_optimized=0` vs `1`.

## Answer
