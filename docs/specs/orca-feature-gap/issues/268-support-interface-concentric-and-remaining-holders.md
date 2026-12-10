# 268 — Support interface fill holders for `ipConcentric`, `ipRectilinearInterlaced`, and `ipSpiralInset`

Type: task
Status: open
Assignee: —
Blocked by: — (after packet `orca-feature-gaps_16_support-interface-fill-claim-holders` lands `claim:support-interface-fill` / `support_interface_fill_holder`; coordinate with packet `orca-feature-gaps_64_narrow-internal-solid-concentric` and [258](./258-spiral-inset-surface-holder.md))
Map: ../map.md

## Question

Filed by [213](./213-reauthor-support-and-tree-brim.md) under Authoring Rule 9 while packet `orca-feature-gaps_16_support-interface-fill-claim-holders` was being re-authored (2026-12-10).

Packet 16 establishes the ADR-0076 `claim:support-interface-fill` / `support_interface_fill_holder` seam with `traditional-support` as the default rectilinear holder and ships `traditional-support-interface-grid` (`smipGrid`). Canonical `SupportParameters.hpp` also supports `ipConcentric`, `ipRectilinearInterlaced` (`±π/4` per-layer alternation), and `ipSpiralInset` on the support interface. Decide and ship the remaining holder-only modules on `claim:support-interface-fill` once the underlying fill kernels (`FillConcentric` / packet 64, `ipSpiralInset` / ticket 258) land, and verify with a Rule 8 live differential.

## Answer
