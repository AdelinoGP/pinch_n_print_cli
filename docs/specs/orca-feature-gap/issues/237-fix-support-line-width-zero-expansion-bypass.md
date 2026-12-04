# 237 — Fix `ExpansionResolver::expand_key` bypassing `support_line_width == 0 → line_width` canonical fallback

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Filed by [182](./182-audit-direct-implemented-tickets-for-canonical-equivalence.md) under Authoring Rule 9 (auditing direct-impl ticket [36](./36-author-packet-p29-support-line-width.md); see [182 asset](./182-asset-direct-impl-canonical-equivalence-audit.md) T3).

### Confirmed Divergence (Rule 8 Live Differential, OrcaSlicer 2.5.1 vs `pnp_cli`)

- **Canonical oracle (`OrcaSlicerDocumented` `3e1daccd`):**
  - `src/libslic3r/Flow.cpp::support_material_flow`: `(object->config().support_line_width.value > 0) ? object->config().support_line_width : object->config().line_width` — when `support_line_width == 0`, it falls back to `line_width` (and only if `line_width == 0` does `Flow::new_from_config_width` fall back to `auto_extrusion_width` / `nozzle_diameter`).
- **Current port (`crates/slicer-config/src/lib.rs::ExpansionResolver::expand_key` / `expand_automatic_values`):**
  - Intercepts `key == "support_line_width" && is_plain_zero(&value)` and overwrites it directly with `nozzle_diameter` (shadowing both `ResolvedConfig.support_line_width` and `extensions["support_line_width"]`) BEFORE `resolve_support_line_width_mm` (`crates/slicer-ir/src/resolved_config.rs`), `TraditionalSupport::from_config`, or `TreeSupport::from_config` ever run — rendering ticket `#36`'s canonical `0 → line_width → nozzle_diameter` fallback unreachable in production whenever `line_width != nozzle_diameter` (including Orca's default `0.42 mm`!).
- **Live differential (`overhang_t.stl`, `enable_support=1`, `support_line_width=0`, `line_width=0.50`, `nozzle_diameter=0.4`, `layer_height=0.2`):**
  - **OrcaSlicer 2.5.1:** `Support` average extrusion = **`0.04166 E/mm`** (exact `0.50 mm` line width: `0.50 × 0.20 / 2.4053 = 0.04157`).
  - **Pinch 'n Print:** `Support` average extrusion = **`0.03326 E/mm`** (exact `0.40 mm` nozzle width: `0.40 × 0.20 / 2.4053 = 0.03326`).

### Fix & Acceptance

- Update `ExpansionResolver::expand_key` (`crates/slicer-config/src/lib.rs`) so `support_line_width == 0` expands through `line_width` first (matching `Flow::support_material_flow`), falling back to `nozzle_diameter` only when `line_width == 0`.
- Add a non-self-referential integration test covering `support_line_width = 0, line_width = 0.50, nozzle_diameter = 0.4` and verify via Rule-8 differential.

## Answer
