# 264 — narrow internal-solid split across same-setting sibling regions

Type: grilling
Status: resolved
Assignee: coordinator
Blocked by: —
Map: ../map.md

## Question

Filed by [212](./212-reauthor-infill-holders.md) under Authoring Rule 9 while packet `orca-feature-gaps_64_narrow-internal-solid-concentric` was being authored (2026-12-10).

Canonical `group_fills` (`Fill/Fill.cpp`) unions same-setting `stInternalSolid` surfaces across regions before calling `split_solid_surface`. Packet 64 splits per region, so a strip on one side of a modifier boundary can be classed narrow even though the merged surface is wide. Decide whether to group across regions and on what key (the "same setting" equivalence), and where that grouping lives under ADR-0076 holder-only selection. Coordinate with [249](./249-locked-zag-cross-region-merge.md) and [251](./251-gap-fill-cross-region-surface-merge.md), which raise the same cross-region-merge question for locked-zag and gap fill.

## Answer

**Ruled (HITL, 2026-12-25): Solve cross-region merge at one shared host-side fill-equivalence grouping seam (keyed by effective tool + resolved holder ID + effective fill parameters: flow/width/density/angle), covering narrow-internal-solid (`264`), locked-zag (`249`), and gap-fill (`251`) together in a single follow-up packet.**

- Compatible with ADR-0076 holder-only selection because the resolved holder module ID is part of the equivalence key.
- Queued as one coordinated packet after `_12`, `_13`, `_63`, and `_64` land.
