# 197 — Compute `object_skirt_offset` in the sequential clearance validator

Type: task
Status: open
Assignee: —
Blocked by: — (gated by packet `orca-feature-gaps_08_skirt-type-and-draft-shield-keys` implementation, which supplies per-object skirts and `draft_shield`, and by packet `orca-feature-gaps_57_sequential-print-clearance-validation`, which supplies the validator seam)
Map: ../map.md

## Question

Extend the sequential-print clearance validator with canonical
`Print::object_skirt_offset` (`src/libslic3r/Print.cpp`) so its horizontal margin
`S` is exact instead of pinned to the canonical default `0`.

Packet 57 computes `obj_distance` as
`0.5 * extruder_clearance_radius + S - 0.1` (or
`max(0.5 * MAX_OUTER_NOZZLE_DIAMETER, S) - 0.1` when every object is short), and
ships `S = 0` with a recorded divergence. That is canonical-correct **at
defaults** (`skirt_type = combined` makes `object_skirt_offset` return `(0, 0)`),
but wrong once per-object skirts exist.

### Canonical behaviour to port (re-derive at claim time)

- Gate: return `0` unless `skirt_loops > 0 && skirt_type == per-object`.
- All objects short: `S = skirt_distance + skirt_width`, where
  `skirt_width = skirt_flow().width() + (skirt_loops - 1) * skirt_flow().spacing()`.
- Else draft shield enabled, or `skirt_height * max_layer_height > nozzle_height`:
  `S = skirt_distance + line_width` (one wall, not the multi-loop width).
- Else if `skirt_distance + skirt_width > extruder_clearance_radius / 2`:
  `S = skirt_distance + skirt_width - extruder_clearance_radius / 2`.
- Else `0`.
- `margin_height` is dead in the oracle (no caller passes it); do not add a
  parameter for it.
- `skirt_flow()` depends on `initial_layer_line_width`, nozzle diameter and
  `skirt_first_layer_height()` (= `initial_layer_print_height`). The port's
  flow-width helpers live in the perimeter modules; decide whether the host
  replicates the width or the skirt module publishes it.

### In-tree anchors

- `skirt_type` and `draft_shield` are zero-occurrence today (`rg` under
  `crates/*/src` and `modules/core-modules/*/src`); packet 08 owns them.
- The validator lands with packet 57 in `crates/slicer-runtime`.
- `skirt-brim` (`modules/core-modules/skirt-brim`) already owns `skirt_height`,
  `skirt_loops`, `skirt_distance`, `line_width`, `initial_layer_print_height`.

### Authoring obligations

- Read the canonical function (file + function, no line numbers) and paste the
  port-vs-Orca differential into the Answer per Authoring Rule 8.
- One AC per branch, each at a non-default value: all-short, tall-skirt
  (`skirt_height * max_layer_height`), draft-shield, the `> R/2` third branch, and
  the gate (`skirt_type = combined` → 0).
- Resolved when the validator's margin follows each branch and packet 08's keys
  drive it, or when the branch is ruled unreachable in this port with a re-derived
  reason.

## Answer
