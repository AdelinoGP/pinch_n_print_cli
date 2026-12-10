# 249 — Locked-zag skin/skeleton zoning across same-density regions

Type: task
Status: open
Assignee: —
Blocked by: — (after packet `orca-feature-gaps_13_infill-pattern-specific-keys` is implemented)
Map: ../map.md

## Question

Filed by [212](./212-reauthor-infill-holders.md) under Authoring Rule 9 (re-derived 2026-12-08 against oracle `Fill/Fill.cpp::group_fills`).

Canonical builds locked-zag's `lock_param` **layer-wide** in `group_fills` (`append_density_param` / `append_flow_param`), keyed by density and flow, so every region on the layer contributes to every other region's skin/skeleton zones, including regions with *different* densities (e.g. modifier sub-regions); the skeleton dilation therefore crosses region borders. Packet 13 resolves skin and skeleton per region. (Corrected 2026-12-09 after the packet-13 round-2 review: an earlier wording said canonical groups only regions with identical fill settings.) Decide whether to group across regions (and on which key) or record the divergence, with a Rule 8 differential on a modifier-split fixture. Coordinate with [251](./251-gap-fill-cross-region-surface-merge.md), which raises the same grouping question for gap fill.

## Answer
