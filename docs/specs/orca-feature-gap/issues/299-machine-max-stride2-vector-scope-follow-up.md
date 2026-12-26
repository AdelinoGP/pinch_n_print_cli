# 299 — Evaluate stride-2 `vector_scope = "extruder"` ingestion for `machine_max_*`

Type: task
Status: open
Assignee: —
Blocked by: — (after `orca-feature-gaps_27_machine-motion-limits-emitter` lands)
Map: ../map.md

## Question

Filed by [215](./215-reauthor-motion-envelope-and-flow-ratios.md) under Authoring Rule 9 (2026-12-26).

Decide whether `machine_max_*` (currently `Option<MachineLimitPair>` with `VectorScope::None` to preserve normal/stealth pairs) also needs registry array explosion for Orca's stride-2 multi-extruder vectors (`printer_options_with_variant_2`, `PrintConfig.cpp`).

## Answer
