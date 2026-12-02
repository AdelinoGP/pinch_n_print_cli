# 217 — Re-author shell-classification prepass and slice compensation (packets 45, 48(b), 43, 49+51, 50)

Type: task
Status: open
Assignee: —
Blocked by: 159, 148 (home of the slice-mutating passes, including finding 4: who recomputes `bridge_areas`/`infill_areas` after a slice mutation)
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`.
Map: ../map.md

## Question

Graduated by [160](./160-graduate-phase2-sota-packet-reauthoring-batches.md)
(Phase 2 batch P9).

- **Split `_45`.**
  - Vertical shells + `extra_solid_infills` are prepass-only.
  - `infill_combination` needs a new `SlicedRegion` field, WIT and a
    `SliceIR` bump. Propagate it to every sparse holder, not only
    rectilinear.
- **`_48(b)`.** Counterbore hole bridging. Re-derive it against canonical
  `PerimeterGenerator::process_no_bridge` and against the current
  `classify_unsupported_bridge_areas` inside `PrePass::Slice`.
  `bridge_angle` is handled in ticket 221.
- **`_43`, `_50`, and `_49` merged with `_51`.** Place them per 148's
  ruling. Merge EFC and XY compensation into one coupled pass, as canonical
  `PrintObject::slice_volumes` does. Use `RegionMapIR::config_for` for
  per-object keys, not global raw reads.
- Use per-object wording on `ConfigScope::Object` / `resolve_scope_stack`
  / `denied_scopes`.

Drift: [158 asset](./158-asset-packet-drift-triage.md), rows 43, 45 and
48–51, plus S13.

## Answer
