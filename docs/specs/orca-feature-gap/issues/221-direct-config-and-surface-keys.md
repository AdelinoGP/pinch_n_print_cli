# 221 — Direct: infill/surface/ironing/shell keys and support fixes (11(a), 14(a), 18, 46, 47, 48(a), X8, X9)

Type: task
Status: open
Assignee: —
Blocked by: 159
Map: ../map.md

## Question

Graduated by [160](./160-graduate-phase2-sota-packet-reauthoring-batches.md)
(direct batch D2). **Direct implementation, no packet**, under Rules 1–9
with a Rule 8 live differential. Each item can land on its own.

- **11(a).** `solid_infill_direction` + the two rotate templates (module-internal).
- **14(a).** The top/bottom surface density keys (rectilinear + gyroid `SOLID_DENSITY`).
- **18.** Ironing:
  - `ironing_type`, `ironing_angle`, `ironing_angle_fixed`, `ironing_inset`;
  - remove `ironing_pattern` (Q3);
  - record a decision on canonical `handle_legacy`'s negative-angle rewrite.
  - This unblocks 178.
- **46.** `top_shell_thickness` / `bottom_shell_thickness`.
- **47.** `interface_shells`.
- **48(a).** `bridge_angle`: overwrite after
  `update_external_bridge_orientation` (`determine_bridging_angle`).
- **X8.** The `support_interface_spacing` default 0.4 → canonical 0.5.
  Coordinate with `support-generation-remediation_07`.
- **X9.** `enforce_support_layers` is hardcoded to 0 in `resolve_contact_params`.

Every key that has an `ORCA_CONFIG_PADDING` twin must delete it (S4). Delete
the dissolved draft directories 18/46/47 in the landing commit.

Drift: [158 asset](./158-asset-packet-drift-triage.md).

- **Folded from [165](./165-audit-post-snapshot-upstream-additions.md) (2026-12-04):** add `top_layer_direction`, `bottom_layer_direction`, and `relative_bridge_angle` (retires `DEV-193(a)`).

## Answer
