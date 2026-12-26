# 314 — Admit `support_base_pattern_spacing = 0.0` in `traditional-support-planner`

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Filed by packet `orca-feature-gaps_61_honeycomb-support-body-holder` under Authoring Rule 9
from its Rule 8 live differential.

Canonical `PrintConfig.cpp` declares `support_base_pattern_spacing` with `min = 0` (no
max); `traditional-support-planner.toml` intentionally narrows the schema to
`min = 0.1`, `max = 10.0`. The honeycomb body holder and `slicer_core::fill_honeycomb`
already handle the `0.0` boundary (density clamps to `1.0`, `distance = spacing`), and
OrcaSlicer 2.5.1 slices `support_base_pattern_spacing = 0.0` (measured body wall direction
`{−a}` only — the honeycomb collapses to parallel lines at cell pitch `2·s = 0.714 mm`,
matching AC-2's density-1.0 control).

PnP rejects `support_base_pattern_spacing = 0.0` at config resolution:

```
error: config resolution failed: config key 'support_base_pattern_spacing': value 0 outside allowed range [0.1, 10]
```

so the Rule 8 spacing-0.0 case cannot be compared through `pnp_cli slice`. Decide whether
to widen the planner schema to canonical `[0, ...]` (checking the `agg` rasterizer's
pixel-size math at `grid_resolution = spacing + s`) or to keep the intentional profile
bound and record the limitation in the config reference.

## Answer
