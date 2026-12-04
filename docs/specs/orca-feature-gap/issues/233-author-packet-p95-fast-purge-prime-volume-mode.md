# 233 — Author packet P95 — Multimaterial / Prime tower — fast-purge (`prime_volume_mode`)

Type: task
Status: open
Assignee: —
Blocked by: 171 (packet 54 `vector_scope = "tool"`), 209 (prime-tower stack re-authoring)
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`.
Map: ../map.md

## Question

Filed by [165](./165-audit-post-snapshot-upstream-additions.md) per HITL ruling (2026-12-04, Cluster 1d: queue all three fast-purge keys together post-`171`/`209`; see [165 asset](./165-asset-post-snapshot-upstream-additions.md)).

Author a two-file Tier-B spec packet (`P95`) implementing OrcaSlicer's fast-purge / `prime_volume_mode` branch (3 keys, `modules/core-modules/wipe-tower` + `machine-gcode-emit`):

| Key | Canonical Type | Default | `vector_scope` | Canonical Read Sites (`OrcaSlicerDocumented` `3e1daccd`) |
|---|---|---|---|---|
| `prime_volume_mode` | `coEnum` (`Default`/`Saving`/`Fast`) | `Default` | `none` | `GCode.cpp::set_extruder`, `Print.cpp::_make_wipe_tower`, `GCode/ToolOrdering.cpp::prepare_flush_matrices`, `GCode/WipeTowerEstimate.cpp` |
| `flush_multiplier_fast` | `coFloats` | `{1.2}` | `tool` | `GCode/ToolOrdering.cpp::prepare_flush_matrices`, `reorder_extruders_for_minimum_flush_volume`, `Print.cpp::_make_wipe_tower` |
| `filament_flush_temp_fast` | `coInts` | `{0}` | `tool` | `GCode.cpp::set_extruder`, `update_placeholder_parser_with_variant_params`, `WipeTowerIntegration::tool_change` |

### Authoring Obligations

- Zero declaration-only keys (Rule 1); default `prime_volume_mode = Default` stays byte-identical.
- **Rule 8 plan:** live differential against installed `orca-slicer.exe` on a 2-tool plate comparing `Default` vs `Saving` vs `Fast` purge volumes and flush temperatures.
- Re-derive the next free `orca-feature-gaps_<NN>_<slug>` packet number from disk at claim time.

## Answer
