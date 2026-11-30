# 187 — Implement canonical forced reversal for fuzzy-skin loops (`overhang_reverse` + `has_fuzzy_skin`)

Type: task
Status: open
Assignee: —
Blocked by: — (coordinate with packet `orca-feature-gaps_55_steep-overhang-wall-reversal`; the shared `SteepOverhangFlags` / `reorient_perimeters` seam lands there)
Map: ../map.md

## Question

Close the one canonical arm of the overhang-reversal family that packet
`orca-feature-gaps_55_steep-overhang-wall-reversal` deliberately leaves out:
a fuzzy-skin loop is forced steep **independently of the threshold**.

Canonical `traverse_loops` / `traverse_extrusions`
(`PerimeterGenerator.cpp`) run this inside the
`detect_overhang_wall && layer_id > raft_layers` branch:

- when `overhangs_reverse` (i.e. `overhang_reverse && layer_id % 2 == 1`) and
  the region `has_fuzzy_skin`, a contour loop sets
  `steep_overhang_contour = true`;
- a hole loop sets `steep_overhang_hole = true` only when
  `has_fuzzy_hole` is also true;
- the threshold test is skipped for that loop; `reorient_perimeters` then
  reverses every loop of the marked class, subject to
  `overhang_reverse_internal_only`.

The port cannot see `has_fuzzy_skin` from either perimeter generator today:
the fuzzy-skin feature is owned by the fuzzy-skin modules and their
`claim:fuzzy-skin-generator` holders, and `classic-perimeters` only knows the
painted per-region `variant_fuzzy` signal (`variant_chain`), while
`arachne-perimeters` does not wire that signal at all (D14). The global
`fuzzy_skin` gate is not declared in either perimeter manifest. This is a
**seam decision**, not a declaration: `has_fuzzy_skin` must either be projected
to the perimeter stage (a view field/predicate, or a `ConfigView` read of the
holder selection) or the fuzzy-skin module must reverse its own
post-perimeter loops on odd layers.

## Required outcome

1. Decide and record the seam under Authoring Rule 4 (the PnP way; no
   host-side special case, no invented config key).
2. Make `overhang_reverse=1` + `fuzzy_skin` (external/hole/all/allwalls) force
   reversal on odd layers independent of `overhang_reverse_threshold`, in both
   perimeter holders or in the module that actually owns the fuzzy loops.
3. Compose with `overhang_reverse_internal_only` using canonical's
   `erExternalPerimeter`-presence rule, not a blanket outer/inner test.
4. Tests: odd vs even layer; threshold value that would otherwise leave the
   loop un-reversed; `internal_only` on/off; the hole-only mode
   (`has_fuzzy_hole`); a negative control with `overhang_reverse=false`.
5. Rule 8 live differential against the installed `orca-slicer.exe` on a
   synthetic fuzzy-skin + overhang model, both holders, with the per-case table
   in the closure record. No recorded goldens.

## Notes

- The parent packet's `SteepOverhangFlags` helper and its
  `detect_overhang_wall` on/off arms are the composition point; do not
  duplicate the threshold logic.
- `docs/22_test_quality.md` applies: the direction assertion must be the
  observable (signed wall area / emitted point order), not a config echo.
- Rule 9: if the seam needs a new WIT field or view method, this ticket becomes
  a packet; name that outcome in the Answer rather than declaring a stub.

## Answer

_(unresolved — decide the seam and implement it, or re-file as a packet.)_
