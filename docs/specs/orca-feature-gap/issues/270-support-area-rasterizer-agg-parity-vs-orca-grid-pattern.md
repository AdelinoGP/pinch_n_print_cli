# 270 — Close the `support_area_rasterizer = "agg"` support-area parity gap against canonical `SupportGridPattern`

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Filed by packet `orca-feature-gaps_61_honeycomb-support-body-holder` under Authoring Rule 9
from its Rule 8 live differential (installed `orca-slicer.exe` 2.5.1 vs `pnp_cli slice`).

The honeycomb holder and linker match canonical on the honeycomb-specific invariants
(wall direction set, paired-wall gap `s`, cell pitch `2·(spacing + s)`, layer-1/layer-5
world alignment, and boundary linking strictly reducing path runs), but the Rule 8 fixture
(20 × 20 × 10 mm block on four 3 × 3 mm corner legs, non-flange body layers 1–11) still
shows a per-layer body extrusion-length deficit against OrcaSlicer on every case.

Setup: Orca process uses `support_type = normal(auto)`, `support_base_pattern = honeycomb`,
`support_style = grid`, `support_line_width = 0.4`, `line_width = 0.4`, `layer_height = 0.2`,
`nozzle_diameter = 0.4`, `support_object_xy_distance = 0.35`, `filament_shrink = 100%`,
`independent_support_layer_height = 0`, `precise_z_height = 0`. PnP uses the same geometry
keys with `support_base_fill_holder = "traditional-support-body-honeycomb"` and
`support_area_rasterizer = "agg"` (the canonical grid-rasterizer mode; the default
`legacy_semantic` is further off — 19.644 mm body span vs Orca's 22.856 mm at spacing 2.5).

Measured per-layer body extrusion length (identical on every body layer 1–11):

| spacing | angle | OrcaSlicer (mm) | PnP `agg` linked (mm) | Δ |
|---|---|---|---|---|
| 2.5 | 0° | 256.22 | 235.36 | −8.1% |
| 2.5 | 30° | 318.45 | 236.57 | −25.7% |
| 1.0 | 0° | 427.89 | 415.13 | −3.0% |
| 1.0 | 30° | 460.48 | 408.74 | −11.2% |

Observed area/geometry symptoms:
- At `support_angle = 0`, the axis-aligned support body bounding boxes match
  (22.856 vs 22.859 mm at spacing 2.5; 21.714 vs 21.716 mm at spacing 1.0), yet
  PnP's 60°/120° wall lines are shorter (e.g. spacing 1.0: 135.9 mm vs 163.7 mm,
  −17.0%), consistent with larger trim cut-outs around the four object legs or a
  different support-grid trimming mask.
- At `support_angle = 30`, OrcaSlicer's support body bounding box is rotated
  (26.1 × 27.6 mm at spacing 2.5; 23.5 × 23.6 mm at spacing 1.0) and carries
  boundary-connector segments at 120°/0°, while PnP `agg` keeps the axis-aligned
  22.859 × 22.859 / 21.716 × 21.716 mm box with only 0°/180° connectors. The
  canonical `SupportGridPattern` rotation by `support_angle` (and its boundary
  topology) is not reproduced.

## Answer
