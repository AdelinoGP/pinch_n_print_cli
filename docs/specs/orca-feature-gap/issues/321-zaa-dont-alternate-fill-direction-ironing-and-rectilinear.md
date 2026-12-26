# 321 — `zaa_dont_alternate_fill_direction` in `top-surface-ironing` and `rectilinear-infill`

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Rule 9 deferral from packet `orca-feature-gaps_74_z-anti-aliasing` ([228](./228-author-packet-p93-z-anti-aliasing.md)).

- **Fact (re-derived):** `modules/core-modules/top-surface-ironing/src/lib.rs` leaves `_layer_index` unused (constant horizontal zigzag) and `modules/core-modules/rectilinear-infill/src/lib.rs` uses a constant angle across layers (alternating only `x_shift_units` sign). Canonical `Fill/Fill.cpp::Layer::make_ironing` also sets `dont_alternate_fill_direction` before reallocating the filler on pattern change.
- **Trigger to reopen:** If either module gains canonical `_layer_angle` (`0` / `FRAC_PI_2`) per-layer rotation.

## Answer
