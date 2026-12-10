# 265 — minimum nozzle across extruders for concentric-internal Arachne parameters

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Filed by [212](./212-reauthor-infill-holders.md) under Authoring Rule 9 while packet `orca-feature-gaps_64_narrow-internal-solid-concentric` was being authored (2026-12-10).

Canonical `FillConcentricInternal::fill_surface_extrusion` (`Fill/FillConcentricInternal.cpp`) derives its Arachne minimum bead width, minimum feature size and filter deviation from the minimum `nozzle_diameter` across **all** extruders. Packet 64 reads the region's scalar `nozzle_diameter`, which differs only on multi-nozzle machines. Decide how a module sources the cross-extruder minimum under the ADR-0075 two-tier model (see [171](./171-author-packet-two-tier-extruder-and-tool-config-model.md)), then fix packet 64's reader (and packet 14's `concentric-infill`, which shares `concentric_arachne_params`) or record the divergence.

## Answer
