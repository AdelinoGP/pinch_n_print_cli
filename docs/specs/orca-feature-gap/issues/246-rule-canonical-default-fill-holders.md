# 246 — Rule whether the default fill holders adopt canonical's default patterns

Type: grilling
Status: resolved
Assignee: coordinator
Blocked by: — (needs packets `orca-feature-gaps_12_infill-pattern-holder-mapping` and `orca-feature-gaps_14_top-bottom-surface-keys` authored so the holders exist on paper; adoption itself waits on their implementation)
Map: ../map.md

## Question

Filed by [212](./212-reauthor-infill-holders.md) under Authoring Rule 9 (re-derived 2026-12-08 against the oracle `PrintConfig.cpp::PrintConfigDef::init_fff_params` and `crates/slicer-ir/src/resolved_config.rs`).

OrcaSlicer's defaults are `sparse_infill_pattern = crosshatch`, `internal_solid_infill_pattern = monotonic`, `bottom_surface_pattern = monotonic`, `top_surface_pattern = monotonicline`. This port defaults every `*_fill_holder` (and packet 12's new `internal_solid_fill_holder`) to `rectilinear-infill`. Once packets 12 and 14 ship the crosshatch / monotonic / monotonicline holders, should the default holders move to canonical's defaults? Doing so changes every default print and every perimeter/infill baseline; not doing so is a standing default-output divergence from canonical. This is a print-behaviour decision for the user (HITL).

## Answer

**Ruled (HITL, 2026-12-25): Yes — adopt canonical OrcaSlicer default fill holders in a dedicated cutover commit after packets `orca-feature-gaps_12_infill-pattern-holder-mapping` and `orca-feature-gaps_14_top-bottom-surface-keys` both land.**

- Defaults will move to `sparse_fill_holder = crosshatch-infill`, `internal_solid_fill_holder = monotonic-infill`, `bottom_fill_holder = monotonic-infill`, and `top_fill_holder = monotonic-line-infill`.
- Keeping the flip in a separate post-`_14` cutover commit isolates baseline and test-fixture churn from packets `_12` and `_14` themselves.
