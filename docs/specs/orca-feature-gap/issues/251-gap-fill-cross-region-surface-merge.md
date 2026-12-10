# 251 — Gap fill across same-setting sibling regions

Type: task
Status: open
Assignee: —
Blocked by: — (after packet `orca-feature-gaps_63_infill-gap-fill` is implemented)
Map: ../map.md

## Question

Filed by [212](./212-reauthor-infill-holders.md) under Authoring Rule 9 (re-derived 2026-12-08 against oracle `Fill/Fill.cpp::group_fills`).

Canonical `group_fills` merges surfaces of regions with identical fill settings before `Fill::_create_gap_fill` runs. Packet 63's `infill-gap-fill` works per region, so it can emit a gap-fill strip along the shared boundary of same-setting siblings (e.g. modifier sub-regions). Decide whether the pass groups across regions and on what key (object, tool, role, spacing, holder). Rule 8 differential on a modifier-split cube. Coordinate with [249](./249-locked-zag-cross-region-merge.md).

## Notes

- **2026-12-09: packet 63 now handles cross-region coverage** (ticket 212, round-2 preflight finding B1). Under ADR-0025's 2026-07-01 amendment, `infill-linker` union-links same-config wall-sharing siblings and gives each merged path to its majority-length region (`majority_owner`, `modules/core-modules/infill-linker/src/orchestrate.rs`). So a path in region A's bucket can physically cross region B. Packet 63's D4.3 therefore:
  - clips every same-role path of every region of the object to each ExPolygon `E ⊕ b`, where `b = max(0, (infill_overlap − 0.5)·line_width)` is the linker's own line-extent band;
  - builds coverage from the clipped pieces, so a line covers every ExPolygon it physically passes through, including a modifier nested in its parent (round-3 finding B6 replaced an earlier midpoint-assignment rule that lost such lines);
  - pins the result with AC-15, which asserts that no `GapFill` prints over a merged line.
- **What remains for this ticket:**
  - When `infill_overlap > 0.5`, a same-role line within `b` of an ExPolygon counts as its coverage, where canonical's per-expoly entity collection would ignore it. This is bounded by `b ≤ 0.5·line_width`.
  - The gap *domain* is still per region. Canonical `group_fills` unions the ExPolygons of same-parameter regions before `_create_gap_fill`. Packet 63 does not, so a strip along the shared boundary of two same-parameter siblings can still get gap fill on each side. The open questions are unchanged: whether to group the domain across regions, and on what key.

## Answer
