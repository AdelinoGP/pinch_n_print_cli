# 220 — Direct: resonance avoidance, printer timing, small-perimeter speed (packets 28, 29, 39 residual)

Type: task
Status: open
Assignee: —
Blocked by: 159, 224 (restores `small_perimeter_threshold` to its canonical meaning first)
Map: ../map.md

## Question

Graduated by [160](./160-graduate-phase2-sota-packet-reauthoring-batches.md)
(direct batch D1). **Direct implementation, no packet**, under Rules 1–9
with a Rule 8 live differential.

- **28.** Resonance avoidance in `resolve_extrusion_feedrate` /
  `feedrate_from_base_mm_per_s`. Port canonical's volumetric cap and
  `ref_speed` handling from `GCode::_extrude`.
- **29.** The `ToolChange` arm in `estimate_print*` plus the `time_cost`
  footer. Match canonical `GCodeProcessor::process_filament_change`,
  including the initial selection; no plain sum.
- **39 residual.** `small_perimeter_speed` with the canonical
  `small_perimeter_threshold` radius: loop length ≤ 2π·threshold
  (`GCode::extrude_loop`). Produce it as a perimeter-module
  `EntitySpeedProfile` factor (ADR-0052).
  `internal_solid_infill_speed` is already live.
- Delete the dissolved draft directory
  `docs/spec_packets/orca-feature-gaps_39_*`, and the 28/29 drafts, in the
  landing commit.

Drift: [158 asset](./158-asset-packet-drift-triage.md), rows 28, 29 and 39.

- **Folded from [165](./165-audit-post-snapshot-upstream-additions.md) (2026-12-04):** add `small_support_perimeter_speed` and `small_support_perimeter_threshold`.

## Answer
