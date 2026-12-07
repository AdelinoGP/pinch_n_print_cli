# 216 — Re-author G-code output modes, arc fitting and PressureEqualizer (packets 24, 25, 30, 36)

Type: task
Status: open
Assignee: —
Blocked by: 159 (resolved 2026-12-02) — **unblocked; on the frontier (pushed 2026-12-07)**
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`.
Map: ../map.md

## Question

Graduated by [160](./160-graduate-phase2-sota-packet-reauthoring-batches.md)
(Phase 2 batch P8).

- **`_24`.** Drop `gcode_flavor`, which is live.
  - Key object labels on packet 58's `;OBJECT:<id>` per-instance seam.
  - `support_object_skip_flush` stays with 203.
  - `reduce_infill_retraction` may land directly.
- **`_25`.** The SpiralVase post-stage.
  - Claim forcing goes through selector values.
  - The legacy spelling goes through `CONFIG_KEY_ALIASES`.
  - Verify any slicing-side changes canonical makes in spiral mode.
- **`_30`.** `resolution` is dissolved (already live at the canonical site).
  Author `enable_arc_fitting` only: the ArcFitter G2/G3 conversion plus the
  `0.2 × resolution` tightening in the perimeter modules.
- **`_36`.** Re-seat PressureEqualizer as a module-claimed
  `PostPass::GCodePostProcess` stage (Rule 4), not a host special case.

Drift: [158 asset](./158-asset-packet-drift-triage.md), rows 24, 25, 30 and 36.

**Late-merge delta ([159](./159-gate-merge-closed-perf-and-proptest-into-branch.md)):** upstream ticket 11 added the `gcode-postprocess-plugin` world plus `slicer:plugin-pages@1.0.0` (`e5da8dca`). PressureEqualizer (36) should target this module seam.

- **Folded from [165](./165-audit-post-snapshot-upstream-additions.md) (2026-12-04):** add `gcode_skip_config_block` (`coBool` `false`, Tier A, `GCode::_do_export` — eligible for direct impl).

## Answer
