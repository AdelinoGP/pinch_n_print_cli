# 239 — Read configured `nozzle_diameter` in `RectilinearInfill::from_config` instead of hardcoding `0.4`

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Filed by [182](./182-audit-direct-implemented-tickets-for-canonical-equivalence.md) under Authoring Rule 9 (auditing direct-impl ticket [34](./34-author-packet-p27-bridge-density-and-thick-bridges.md); see [182 asset](./182-asset-direct-impl-canonical-equivalence-audit.md) T2).

### Confirmed Divergence (Rule 8 Live Differential, OrcaSlicer 2.5.1 vs `pnp_cli`)

- **Canonical oracle (`OrcaSlicerDocumented` `3e1daccd`):**
  - `LayerRegion.cpp::LayerRegion::bridging_flow` & `Flow.cpp::Flow::bridging_flow`: computes thick-bridge flow and `%`-based `bridge_line_width` / `initial_layer_line_width` from the active extruder's configured `nozzle_diameter`.
- **Current port (`modules/core-modules/rectilinear-infill/src/lib.rs::RectilinearInfill::from_config`):**
  - Hardcodes `nozzle_diameter: 0.4` instead of reading `nozzle_diameter` from config, corrupting `%`-spelled widths and `canonical_bridging_flow` on any non-`0.4 mm` nozzle.
- **Live differential (`arch_bridge.stl`, `nozzle_diameter=0.6`, `layer_height=0.2`, `thick_bridges=1`, `bridge_flow=1.0`, `enable_support=0`):**
  - **OrcaSlicer 2.5.1:** `Bridge` average extrusion = **`0.11520 E/mm`** (`0.6 mm` nozzle cylinder).
  - **Pinch 'n Print:** `Bridge` average extrusion = **`0.05224 E/mm`** (`0.4 mm` nozzle cylinder — **2.2× under-extruded**).

### Fix & Acceptance

- Read `nozzle_diameter` from resolved config in `RectilinearInfill::from_config` (and audit sibling infill modules for any remaining hardcoded `0.4` nozzle constants).
- Add a non-default `nozzle_diameter = 0.6` bridge-flow + `%`-width test and verify via Rule-8 differential on `arch_bridge.stl`.

## Answer
