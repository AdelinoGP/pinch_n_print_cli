# 267 — exclude narrow_internal_solid_fill polygons in infill-gap-fill

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Filed by [212](./212-reauthor-infill-holders.md) under Authoring Rule 9 while packet `orca-feature-gaps_64_narrow-internal-solid-concentric` was being re-authored (2026-12-10).

Packet 64 publishes `InfillRegion.narrow_internal_solid_fill` so `infill-gap-fill` (packet `orca-feature-gaps_63_infill-gap-fill`) can skip areas filled by `FillConcentricInternal`, matching canonical `FillConcentricInternal::fill_surface_extrusion` overriding `Fill::fill_surface_extrusion` and bypassing `Fill::_create_gap_fill`. Whichever of packets 63 and 64 lands second must wire `infill-gap-fill` to exclude `narrow_internal_solid_fill` polygons from gap-fill generation and verify with an integration test.

## Answer
