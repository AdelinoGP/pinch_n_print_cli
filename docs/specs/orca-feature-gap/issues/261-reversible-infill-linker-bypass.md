# 261 — reversible infill-linker bypass for plane-path fragments

Type: grilling
Status: resolved
Assignee: coordinator
Blocked by: —
Map: ../map.md

## Question

Filed by [212](./212-reauthor-infill-holders.md) under Authoring Rule 9 while packets `orca-feature-gaps_14_top-bottom-surface-keys` and `orca-feature-gaps_21_top-fill-order-and-calibration-order` were being re-authored (2026-12-10).

Packet 14's plane-path fillers (hilbert-curve, archimedean-chords, octagram-spiral) put one order lock on each fragment purely to bypass the infill-linker. Order locks (ADR-0062/0063) also forbid reversal, which canonical's path planner allows for these fragments. Should there be a separate "skip the linker but stay reversible" marker? If yes, specify its IR/claim shape and amend ADR-0062 or ADR-0025; if no, record the divergence after a Rule 8 differential shows its effect on travel.

## Answer

**Ruled (HITL, 2026-12-25): Keep the order-lock bypass for now, measure the travel-distance delta in packet `orca-feature-gaps_14_top-bottom-surface-keys`'s Rule 8 live differential, and only introduce a dedicated `bypass_linker_reversible` IR/WIT flag (amending ADR-0062/ADR-0025) if travel regresses materially (>5%).**

- Avoids a speculative IR/WIT schema bump across infill modules before empirical travel impact is measured.
- If the Rule 8 differential shows <=5% travel delta, record the non-reversibility as a minor documented divergence at packet 14 closure.
