# 224 — Restore canonical narrow-island classification in classic-perimeters

Type: task
Status: open
Assignee: —
Blocked by: 159
Map: ../map.md

## Question

Graduated by [160](./160-graduate-phase2-sota-packet-reauthoring-batches.md)
(direct batch D5, ruling X5). **Direct implementation, no packet**, under
Rules 1–9 with a Rule 8 live differential.

`classify_narrow_island` (`modules/core-modules/classic-perimeters/src/lib.rs`)
repurposes `small_perimeter_threshold` as an opening width, together with a
port-invented bbox `narrow_loop_length_threshold_mm`. Canonical
`PerimeterGenerator.cpp` (in the classic path, "judge whether it's narrow
but not too long island") uses no config key:

- `offset2_ex(expoly, -(ext_perimeter_width/2 + ext_min_spacing_smaller/2), +ext_min_spacing_smaller/2)`
  is empty, **and**
- `area < (ext_perimeter_width + ext_min_spacing_smaller) × scale_(narrow_loop_length_threshold)`,
  with the file constant `narrow_loop_length_threshold = 10`.

When both hold, the island uses `smaller_ext_perimeter_flow`. With the
port's default threshold of 0 the port's rule never fires, while canonical's
always runs. That is a likely default-output divergence (unmeasured).

**Ruling (160, X5): port it verbatim.**

- Stop reading `small_perimeter_threshold` here. Its canonical meaning is a
  speed radius, implemented in [220](./220-direct-emitter-speed-and-stats.md).
- Re-check whether `narrow_loop_length_threshold_mm` and
  `smaller_perimeter_line_width` survive, against canonical's
  `smaller_ext_perimeter_flow` source.
- Re-record the perimeter baselines with provenance.
- Answer [163](./163-explain-thin-wall-flag-drift-under-master-config.md)
  in the same session.

## Answer
