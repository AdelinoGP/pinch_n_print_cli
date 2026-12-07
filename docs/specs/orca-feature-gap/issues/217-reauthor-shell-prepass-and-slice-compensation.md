# 217 — Re-author shell-classification prepass and slice compensation (packets 45, 48(b), 43, 49+51, 50)

Type: task
Status: open
Assignee: —
Blocked by: 225 (resolved 2026-12-06: packet `orca-feature-gaps_60_prepass-slice-postprocess-seams` authored — awaits `/swarm` implementation) (ADR-0077 platform seams: `PrePass::SliceTransform`, multi-mutator soft ordering, bridge relocation to `PrePass::ShellClassification`, and un-EFC reference footprint — 148 and 159 resolved)
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`.
Map: ../map.md

## Question

Graduated by [160](./160-graduate-phase2-sota-packet-reauthoring-batches.md)
(Phase 2 batch P9); slice-mutator placement updated by [148 — Rule the home of the slice-mutating passes](./148-rule-slice-mutating-pass-home.md) ([ADR-0077](../../../adr/0077-prepass-slice-postprocess-seams-and-multi-mutator-ordering.md)).

- **Split `_45`.**
  - Vertical shells + `extra_solid_infills` are prepass-only.
  - `infill_combination` needs a new `SlicedRegion` field, WIT and a
    `SliceIR` bump. Propagate it to every sparse holder, not only
    rectilinear.
- **`_48(b)`.** Counterbore hole bridging. Re-derive it against canonical
  `PerimeterGenerator::process_no_bridge` and against
  `classify_unsupported_bridge_areas` in its post-225 home
  (`PrePass::ShellClassification`). `bridge_angle` is handled in ticket 221.
- **`_43`, `_49` merged with `_51`, and `_50` — three core WASM modules on `PrePass::SliceTransform` (ADR-0077), NOT host built-ins and NOT Tier-2 `Layer::SlicePostProcess`.**
  - `com.core.conical-overhang` (`_43`): whole-print module on `PrePass::SliceTransform` (`slicer:prepass-slice-postprocess@1.0.0`).
  - `com.core.slice-compensation` (`_49` + `_51` coupled): whole-print module on `PrePass::SliceTransform`, soft-ordered `after = ["com.core.conical-overhang"]`. Merges XY contour/hole compensation and elephant-foot compensation into one coupled pass as canonical `PrintObject::slice_volumes` does, writing EFC-shrunk printable polygons alongside the ADR-0077 un-EFC reference footprint (`lslices_elfoot_uncompensated`) on EFC-compensated layers.
  - `com.core.polyhole` (`_50`): whole-print module on `PrePass::SliceTransform`, soft-ordered `after = ["com.core.slice-compensation"]`. Updates both printable polygons and the un-EFC reference footprint (matching canonical `PrintObject::_transform_hole_to_polyholes`).
  - Use `RegionMapIR::config_for` / module-scoped config views for per-object/per-region keys, not global raw reads.
- Use per-object wording on `ConfigScope::Object` / `resolve_scope_stack`
  / `denied_scopes`.

Drift: [158 asset](./158-asset-packet-drift-triage.md), rows 43, 45 and
48–51, plus S13.

## Answer
