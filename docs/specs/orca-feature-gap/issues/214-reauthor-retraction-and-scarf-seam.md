# 214 — Re-author retraction emitter and scarf/slope seam (packets 22, 23, 31+32)

Type: task
Status: open
Assignee: —
Blocked by: 159, 171 (packet 54: `vector_scope` for per-filament retraction keys)
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`.
Map: ../map.md

## Question

Graduated by [160](./160-graduate-phase2-sota-packet-reauthoring-batches.md)
(Phase 2 batch P6).

- **`_22` and `_23`.** Use per-filament `coFloats` through ADR-0075
  `vector_scope`, not scalar `ResolvedConfig` fields. Use extensions and
  the live per-tool pattern (`tool_extension_f32`,
  `retract_length_for_tool`). Preserve packet 58's by-object Z-hop
  semantics.
- **Merge `_32` into `_31`** as one dedicated scarf/slope packet:
  - The canonical gate is `seam_slope_type`, not the viewer-only
    `has_scarf_joint_seam`.
  - No invented `seam_gap` overlap.
  - Weigh a Rule 4 loop-transform module seam.
  - Specify how per-point Z maps into `GCodeIR`.
  - The canonical flow factor (the `GCode::_extrude` sloped branch) is
    shared with ticket 215.

- *Coordination (added by [212](./212-reauthor-infill-holders.md), 2026-12-10):* packets `orca-feature-gaps_14_top-bottom-surface-keys` and `orca-feature-gaps_64_narrow-internal-solid-concentric` declare `seam_gap` on their fill modules (`float_or_percent`, ratio over `nozzle_diameter`, default `10%`, no min/max), and whichever lands first deletes the `("seam_gap", "10%")` `ORCA_CONFIG_PADDING` row. Any wall-side `seam_gap` reader here must declare an identical table, or, if it promotes the key to a host key, remove the module declarations in the same change.

Drift: [158 asset](./158-asset-packet-drift-triage.md), rows 22, 23, 31 and 32.

**Late-merge delta ([159](./159-gate-merge-closed-perf-and-proptest-into-branch.md)):** IMEX multi-gantry (`a72bf524`: `imex_*`, `printer_extruder_id`) changes toolchange semantics; account for gantry switches in the retraction/toolchange design.

- **Folded from [165](./165-audit-post-snapshot-upstream-additions.md) (2026-12-04):** add `retract_after_wipe` (`vector_scope = tool`), `wipe_inward`, and `wipe_inward_distance`.

## Answer
