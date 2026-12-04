# 232 — Implement bedslinger Y-axis mass-load acceleration cap and bed weight limit

Type: task
Status: open
Assignee: —
Blocked by: — (sequence after [215](./215-reauthor-motion-envelope-and-flow-ratios.md) `_35` acceleration emission)
Map: ../map.md

## Question

Filed by [165](./165-audit-post-snapshot-upstream-additions.md) (see [165 asset](./165-asset-post-snapshot-upstream-additions.md), Cluster 1b — general bedslinger physics/safety independent of multi-nozzle).

Implement the three post-snapshot bedslinger mass/force keys (Tier B, `crates/slicer-gcode` / `crates/slicer-runtime`, `vector_scope = "none"`):

| Key | Canonical Type | Default | Canonical Read Site (`OrcaSlicerDocumented` `3e1daccd`) |
|---|---|---|---|
| `machine_bed_mass_Y` | `coFloat` | `0.0` | `GCode.cpp::GCode::mass_load_limited_machine_acceleration` |
| `machine_max_force_Y` | `coFloat` | `0.0` | `GCode.cpp::GCode::mass_load_limited_machine_acceleration` |
| `machine_max_printed_mass` | `coFloat` | `0.0` | `GCode.cpp::GCode::do_export` (post-slice bed-load weight check) |

### Constraints & Acceptance

- Size at claim time (direct implementation vs packet per map Notes).
- Read `GCode.cpp::mass_load_limited_machine_acceleration` (`a_Y = F / (m_bed + m_printed)`) and `GCode.cpp::do_export` verbatim at claim time.
- Default `0.0` disables both caps/checks (byte-identical default output).
- **Rule 8 live differential** against installed `orca-slicer.exe` verifying progressive Y-acceleration reduction as printed mass increases and error/warning on exceeding `machine_max_printed_mass`.

## Answer
