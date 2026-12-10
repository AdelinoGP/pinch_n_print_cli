# 257 — gyroid wave spacing uses resolved line width instead of canonical flow spacing

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Filed by [212](./212-reauthor-infill-holders.md) under Authoring Rule 9 while packet `orca-feature-gaps_11_infill-angle-and-multiline-keys` was being re-authored (2026-12-10).

`gyroid-infill` derives its wave spacing from the resolved line width for both its sparse and solid roles, where canonical `FillGyroid::_fill_surface_single` (`Fill/FillGyroid.cpp`) uses the flow `spacing` handed in by `Fill::fill_surface`. Ticket 127 does not cover this. Confirm with a Rule 8 live differential (gyroid sparse at 15 % and gyroid solid top surface, compare wave period), then fix to flow spacing or record the divergence. Same family as [254](./254-infill-linker-sparse-spacing-vs-canonical-flow-spacing.md).

## Answer
