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
  - *Coordination (added by [212](./212-reauthor-infill-holders.md), 2026-12-08):* packet `orca-feature-gaps_12_infill-pattern-holder-mapping` also declares `solid_infill_direction` on `monotonic-infill`. Both declarations must match exactly (`float`, default `45.0`, `[0, 360]`), and whichever lands first deletes the `("solid_infill_direction", "45")` row from `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`). Packets 12 and 13 also add `monotonic-infill` and `crosshatch-infill`, which must read the density and rotate-template keys this ticket implements.
  - *Coordination (added by [212](./212-reauthor-infill-holders.md), 2026-12-10):* packet `orca-feature-gaps_11_infill-angle-and-multiline-keys` adds the `align_infill_direction_to_model` term to every non-bridge fill angle. That term must stay **last**, after the rotate templates and the top/bottom direction override. Items 18 and 48(a) must apply the same alignment to `ironing_angle` and `bridge_angle`. Under `relative_bridge_angle`, the internal-bridge arm must not be aligned.
- **14(a).** The top/bottom surface density keys (rectilinear + gyroid `SOLID_DENSITY`).
  - *Coordination (added by [212](./212-reauthor-infill-holders.md), 2026-12-10):* packet `orca-feature-gaps_14_top-bottom-surface-keys` routes density in its six surface holders (`monotonicline`, `alignedrectilinear`, `concentric`, `hilbert-curve`, `archimedean-chords`, `octagram-spiral`) through one `surface_density(role)` function fixed at 1.0. This item adds the density key reads there, plus canonical's top `density <= 0` skip, the plane-path chain-vs-connect split above 50 % density, and concentric's below-100 % branch. If this item lands first, packet 14's Step 2 adds the reads instead.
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
  Coordinate with `support-generation-remediation_07`. *(Confirmed untouched by
  [213](./213-reauthor-support-and-tree-brim.md): packet 15 is loops-only.)*
- **X9.** `enforce_support_layers` is hardcoded to 0 in `resolve_contact_params`.
  *(Confirmed untouched by [213](./213-reauthor-support-and-tree-brim.md): packet
  17 pins the `0` severance with AC-N1 so this ticket can flip it cleanly.)*

Every key that has an `ORCA_CONFIG_PADDING` twin must delete it (S4). Delete
the dissolved draft directories 18/46/47 in the landing commit.

Drift: [158 asset](./158-asset-packet-drift-triage.md).

- **Folded from [165](./165-audit-post-snapshot-upstream-additions.md) (2026-12-04):** add `top_layer_direction`, `bottom_layer_direction`, and `relative_bridge_angle` (retires `DEV-193(a)`).

## Answer
