# 227 — Implement `elefant_foot_layers_density` solid-infill density adjustment (direct)

Type: task
Status: open
Assignee: —
Blocked by: 217 (`com.core.slice-compensation` owns `elefant_foot_compensation` / `elefant_foot_compensation_layers`; sequence after [221](./221-direct-config-and-surface-keys.md) item `14(a)`)
Map: ../map.md

## Question

Filed by [166](./166-queue-pre-snapshot-source-omissions.md) (see [166 asset](./166-asset-pre-snapshot-queue-plan.md)).

Implement `elefant_foot_layers_density` (`coPercent`, default `100%`, range `[50, 100]`, `ConfigScope::Object`, Tier B) directly in the solid-infill holder modules (`modules/core-modules/rectilinear-infill`, `modules/core-modules/gyroid-infill`).

### Canonical Read Sites (`OrcaSlicerDocumented` `3e1daccd`)

- `src/libslic3r/Fill/Fill.cpp` (`Layer::make_fills`: `f->print_object_config->elefant_foot_layers_density.get_abs_value(1.0)` scaling solid-infill density across the `elefant_foot_compensation_layers` band)
- `src/libslic3r/PrintObject.cpp::invalidate_state_by_config_options`

### Constraints & Acceptance

- Read `Fill/Fill.cpp::Layer::make_fills` verbatim at claim time to verify the exact layer-band, `elefant_foot_compensation > 0`, raft, and `bottom_surface_density` interaction.
- Default `100%` stays byte-identical; non-default `< 100%` widens bottom solid-infill spacing strictly within the EFC layer band; out-of-range values rejected.
- **Rule 8 live differential** against installed `orca-slicer.exe` on a synthetic cube comparing layer-0/1/2 solid-infill line spacing at `100%` vs `75%` with `elefant_foot_compensation = 0.2`, `elefant_foot_compensation_layers = 2`.

## Answer
