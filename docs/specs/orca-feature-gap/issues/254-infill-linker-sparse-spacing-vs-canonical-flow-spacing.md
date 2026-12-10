# 254 — infill-linker sparse clip and short-filter use `line_width / density` instead of canonical flow spacing

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Filed by [212](./212-reauthor-infill-holders.md) under Authoring Rule 9 (re-derived 2026-12-09 against the tree and oracle `Fill/FillRectilinear.cpp::FillRectilinear::fill_surface_by_lines`, `Fill/FillCrossHatch.cpp::FillCrossHatch::_fill_surface_single`, `Fill/FillBase.cpp::Fill::fill_surface`).

`RegionRecord::sparse_spacing_mm` (`modules/core-modules/infill-linker/src/orchestrate.rs`) is `line_width / density`, and the linker feeds that value to both its `for_infill_overlap` boundary clip and `remove_short_polylines`. Canonical clips at `(overlap − 0.5)·spacing` and filters short polylines at `0.8·spacing` where `spacing` is the **flow** spacing (density-independent), not the line pitch. At sparse densities the port's boundary and minimum length scale with `1/density`: at 20 % the port's short filter is ~1.8 mm against canonical's ~0.33 mm (computed by the packet-12 reviewer for `w = 0.45`, `h = 0.2`; unmeasured in a slice). This affects every sparse holder routed through the linker (today `rectilinear-infill`, `gyroid-infill`; packet `orca-feature-gaps_12_infill-pattern-holder-mapping` adds `crosshatch-infill`, whose canonical −0.5·spacing inset interacts with this clip). Confirm with a Rule 8 live differential on a sparse cube at 10 %, 20 % and 50 % density (short-segment survival and wall-gap distance), then fix the linker to flow spacing or record the divergence.

## Answer
