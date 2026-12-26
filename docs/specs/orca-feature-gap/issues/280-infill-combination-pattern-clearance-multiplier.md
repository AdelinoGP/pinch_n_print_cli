# 280 — Infill-combination pattern clearance multiplier under holder-only ADR-0076

Type: task
Status: open
Assignee: —
Blocked by: — (after `orca-feature-gaps_45_object-level-shell-infill-planning` lands)
Map: ../map.md

## Question

Filed by [217](./217-reauthor-shell-prepass-and-slice-compensation.md) under Authoring Rule 9 (2026-12-25).

Canonical `PrintObject::combine_infill` (`PrintObject.cpp`) selects `1.5×` vs `0.5×` `solid_infill_width` clearance offset based on `InfillPattern`, whereas PnP pattern selection is holder-only (ADR-0076). Either add an optional manifest clearance multiplier for `Layer::Infill` holders or record the conservative `1.5×` default in `docs/DEVIATION_LOG.md`.

## Answer
