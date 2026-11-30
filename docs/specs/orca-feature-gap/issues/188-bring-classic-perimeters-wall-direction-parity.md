# 188 — Bring `classic-perimeters` to canonical `wall_direction` parity

Type: task
Status: open
Assignee: —
Blocked by: — (coordinate with packet `orca-feature-gaps_55_steep-overhang-wall-reversal`; the overhang reversal composes with the base direction)
Map: ../map.md

## Question

Canonical `traverse_loops` (`PerimeterGenerator.cpp`) normalises every closed
loop before `reorient_perimeters` runs:

- when `(wall_direction == CounterClockwise) == (loop.is_contour || loops.size() == 2)`
  it calls `make_counter_clockwise()`, otherwise `make_clockwise()`;
- holes therefore take the opposite direction from contours;
- `wall_direction` is `coEnum` (`PrintConfig.cpp`), default
  `CounterClockwise`.

`arachne-perimeters` reads and applies `wall_direction` (the G1 winding
normalisation in `build_walls`, packet 151). `classic-perimeters` has no
`wall_direction` declaration and no normalisation; it emits whatever winding
Clipper2's offset produces (`ExPolygon`'s invariant is contour CCW / holes CW,
which equals canonical's **default**). The overhang reversal in packet 55 adds
`reorient_perimeters`-style flips on top of that base, so today it is correct
only at the default `wall_direction`.

## Required outcome

1. Declare `wall_direction` on `classic-perimeters` (`enum`/`string`,
   `default = "counter_clockwise"`, canonical values) and read it in
   `run_perimeters`.
2. Normalise each emitted closed ring to the configured base direction before
   the overhang-reversal flip. Holes take the opposite direction. Preserve
   the `path.points` / `width_profile.widths` / `feature_flags` lockstep and
   the N+1 closing-repeat invariant.
3. Tests for `counter_clockwise` and `clockwise`, with the overhang reversal
   on and off, on a ring whose source winding is deliberately opposite the
   target. Assert emitted point order / signed area, not a config echo.
4. Rule 8 live differential against the installed `orca-slicer.exe` on a
   synthetic model with `wall_generator=classic`, both `wall_direction` values,
   in the closure record.
5. Manifest/default reconcile row and `docs/15_config_keys_reference.md`
   updates; `cargo xtask gen-config-docs --check`.

## Notes

- The base winding is a **pre-existing** gap exposed by the reversal work; do
  not fold it into packet 55's acceptance criteria.
- `wall_direction` is counted `live=yes` by the asset because
  `arachne-perimeters` reads it; the classic omission is a module behaviour
  gap, not a missing queue key.
- `docs/22_test_quality.md` applies; a source-grep assertion that the module
  reads the key is not sufficient.

## Answer

_(unresolved — implement directly or author a packet if the normalisation
needs a new seam.)_
