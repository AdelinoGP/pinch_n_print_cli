# 210 — Re-author skirt/brim and placement validation (packets 06+07, 08, 05(a), 05(c))

Type: task
Status: open
Assignee: —
Blocked by: 159, 171 (packet 54: per-tool `filament_diameter`, multi-tool gate counts), 197, 198
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`.
Map: ../map.md

## Question

Graduated by [160](./160-graduate-phase2-sota-packet-reauthoring-batches.md)
(Phase 2 batch P2).

- **Merge `_07` into `_06`.** The per-object contour brim, `brim_object_gap`
  and the hull skirt are already live in `SkirtBrim::generate`; what remains
  is the `brim_type` dispatch, `auto_brim` included, plus ears. Keep packet
  58's `"brim"`/`"__skirt__"` sentinel contract. Solve the missing per-object
  config view for finalization modules.
- **`_08`.** Re-derive against the convex-hull skirt, not rectangle corners.
  `min_skirt_length` is already declared.
- **`_05(a)`.** Add the `bed_exclude_area` object test to packet 57's host
  validator (`slicer_runtime::sequential_print::validate_sequential_print_clearance`).
  No `print-validator` module.
- **`_05(c)`.** Host computation of `start_end_points` / `travel_point_*`.
- **X6.** Run a Rule 8 check of the `brim_object_gap` default (manifest 0.1
  vs oracle 0).
- File a ticket for `brim_ears_outer_only` under Rule 9.

Drift and padding twins: [158 asset](./158-asset-packet-drift-triage.md),
rows 05–08. Delete the superseded draft directories in the authoring commit.

**Late-merge delta ([159](./159-gate-merge-closed-perf-and-proptest-into-branch.md)):** skirt-brim now declares the belt keys, the belt brim and the first-layer belt-contact band (`9817f897`), and ignores `min_skirt_length` on tilted belts (`70778bda`).

- **Folded from [165](./165-audit-post-snapshot-upstream-additions.md) & [166](./166-queue-pre-snapshot-source-omissions.md) (2026-12-04):** add `combine_brims` (`06+07`, `coBool` `false`, `Brim::make_brim` / `Print::_make_brim`) and `brim_ears_outer_only` (`06+07`, `coBool` `false`, `Brim::outer_inner_brim_area` — closes this ticket's Rule 9 note). (`brim_flow_ratio` lives in [215](./215-reauthor-motion-envelope-and-flow-ratios.md), not here.)

## Answer
