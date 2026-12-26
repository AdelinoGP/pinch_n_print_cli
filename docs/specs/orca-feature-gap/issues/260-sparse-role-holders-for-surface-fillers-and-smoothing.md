# 260 — sparse-role holders for the surface-only fillers and the sparse smoothing obligation

Type: grilling
Status: resolved
Assignee: coordinator
Blocked by: —
Map: ../map.md

## Question

Filed by [212](./212-reauthor-infill-holders.md) under Authoring Rule 9 while packets `orca-feature-gaps_14_top-bottom-surface-keys` and `orca-feature-gaps_21_top-fill-order-and-calibration-order` were being re-authored (2026-12-10).

Canonical allows alignedrectilinear, concentric, hilbertcurve, archimedeanchords and octagramspiral as **sparse** patterns too; packet 14 ships them as surface holders only. Canonical also applies `sparse_infill_smooth_factor` to sparse fill only — lightning and those patterns included (honeycomb when it ships). Decide which sparse holders ship, how they read `sparse_infill_smooth_factor` (and `fill_multiline` / model alignment per [256](./256-unshipped-sparse-patterns-must-read-multiline-and-alignment.md)), and how the plane-path chain-vs-connect split at density > 0.5 (`FillPlanePath::_fill_surface_single`) works under the infill-linker (ADR-0025).

## Answer

**Ruled (HITL, 2026-12-25): Extend the same 5 packet-14 surface modules to also declare `claim:sparse-fill` (no duplicate crates), wire `sparse_infill_smooth_factor` into `lightning-infill` and smoothable sparse holders via `slicer_core::corner_smoothing` on sparse output only, and use the 50% density linker split for plane-path fillers (`density <= 0.5` emits raw segments for `infill-linker` under ADR-0025; `density > 0.5` emits self-connected / order-locked paths).**

- Queued as a follow-up packet after `orca-feature-gaps_14_top-bottom-surface-keys` lands (also coordinating `fill_multiline` / model alignment per [256](./256-unshipped-sparse-patterns-must-read-multiline-and-alignment.md)).
