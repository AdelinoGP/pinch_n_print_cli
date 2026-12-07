# 243 — Overhang-fan overlap: the curled-line term and section-boundary vertices

Type: task
Status: open
Assignee: —
Blocked by: — (gated by implementation of packet `orca-feature-gaps_62_part-cooling-fan-family-and-fan-mover`, which lands the per-segment overhang-fan decision this ticket refines)
Map: ../map.md

## Question

Filed by [181](./181-author-packet-cooling-fan-decision-family-and-fanmover.md) under Authoring Rule 9. Facts re-derived 2026-12-07 against oracle `OrcaSlicerDocumented` and the tree.

Packet 62 computes the overhang-fan overlap in `com.core.part-cooling` as `min(1 − d_i/w, 1 − d_{i+1}/w)` from the prepass-stamped `overhang_distance_mm`. Canonical `ExtrusionQualityEstimator::estimate_extrusion_quality` (`GCode/ExtrusionProcessor.hpp`) differs in two ways:

1. **Curled-line term.** With `slowdown_for_curled_perimeters`, canonical adds `artificial_distance_to_curled_lines` to both distances before computing `overlap`. `check_overhang_fan` (`GCode.cpp`, `GCode::_extrude`) then reads that overlap. The port computes curl only transiently inside `overhang-classifier-default` (ADR-0032) and never records it, so the fan's overlap omits it.
2. **Processed points.** Canonical evaluates the overlap on `new_points`, which include vertices inserted at speed-section boundaries. Detection runs whenever `need_overhang_detection` holds, including `enable_overhang_bridge_fan` with the overhang speed off. The port inserts those vertices only when `overhang-classifier-default` runs, which needs `overhang_annotations_consumed`. With the speed bands off, the fan therefore toggles at the original vertices.

Decide the owner and implement. Option A: the classifier publishes per-point curl and boundary vertices whenever the fan consumes them. Option B: part-cooling recomputes both. Under Rule 4, a decision belongs with the module that already owns the classification. Rule 8 differential: on a curled-perimeter model and on a wedge with the overhang speed off, compare the `M106` toggle segments against installed `orca-slicer.exe` at `slowdown_for_curled_perimeters = 1` and `overhang_fan_threshold = 25%`.

## Answer
