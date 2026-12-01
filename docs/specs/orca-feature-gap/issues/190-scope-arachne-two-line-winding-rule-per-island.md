# 190 — Scope arachne's two-line winding rule per island

Type: task
Status: open
Assignee: —
Blocked by: — (coordinate with packet `orca-feature-gaps_55_steep-overhang-wall-reversal`, which makes the steep flags per island)
Map: ../map.md

## Question

Canonical `traverse_extrusions` (`PerimeterGenerator.cpp`) sets each closed
loop's base direction with
`(wall_direction == CounterClockwise) == (pg_extrusion.is_contour || pg_extrusions.size() == 2)`.
`pg_extrusions` holds the extrusions of **one** `Surface`, which is one
island: canonical runs `process_arachne`'s per-surface loop.

`arachne-perimeters` runs Arachne once on a whole `SliceRegionView`, which can
hold several same-colour islands. `build_walls` evaluates the same rule as
`is_contour_line || region_line_count == 2`, where `region_line_count` counts
the lines of the **region**. When one island of a multi-island region has
exactly two lines (one contour plus one thin-wall hole), canonical treats the
hole as running with the contour; the port does not, because the region
count is larger. The reverse also holds: two single-line islands give a
region count of 2 where canonical counts 1 per island.

## Required outcome

1. Count lines per island, using the same island assignment as packet 55's
   `island_of` (the region island whose contour contains the line's first
   point and none of whose holes do), and use that count in the winding term.
2. Apply the same per-island count to the thin-wall-hole ordering term
   (`!pg_extrusion.is_contour && pg_extrusions.size() == 2`) if the port
   mirrors it.
3. Tests: a two-island region where one island has exactly one contour and
   one hole line, and the other has three lines. Assert the emitted signed
   area per island for both `wall_direction` values.
4. Rule 8 live differential on a synthetic two-island model, recorded in the
   closure record.

## Notes

- Packet 55 deliberately keeps this term in the winding code only and does
  not use it as the steep class; this ticket does not change the steep
  class.
- `docs/22_test_quality.md` applies.

## Answer

_(unresolved)_
