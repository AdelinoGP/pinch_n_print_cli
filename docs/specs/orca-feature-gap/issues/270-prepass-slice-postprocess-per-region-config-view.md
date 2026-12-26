# 270 — Support per-region/per-object `config-view` on `PrePass::SliceTransform` / `PrePass::SlicePostProcess`

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Filed by [217](./217-reauthor-shell-prepass-and-slice-compensation.md) and [218](./218-reauthor-interlocking-beams.md) under Authoring Rule 9 (2026-12-25).

Canonical OrcaSlicer declares interlocking (`interlocking_beam*`, `interlocking_depth`, `interlocking_orientation`, `interlocking_boundary_avoidance`) and slice-compensation (`make_overhang_printable*`, `xy_*_compensation`, `elefant_foot_*`, `hole_to_polyhole*`) as `PrintObjectConfig` members (`PrintConfig.hpp`). Today `slicer:prepass-slice-postprocess@1.0.0` (`crates/slicer-schema/wit/deps/prepass-slice-postprocess/prepass-slice-postprocess.wit`) exposes only `regions: func() -> list<slice-region>;` plus a single global `config: config-view`.

Add an additive `region-config: func(key: region-key) -> option<config-view>;` (or per-object lookup) on `slice-postprocess-view`, backed by `RegionMapIR::config_for` (`ConfigScope::Object` / `resolve_scope_stack`), so packets `_43`, `_49`, `_50`, and `_52` honor per-object overrides (lands in `_43` Step 1 if not landed earlier).

## Answer
