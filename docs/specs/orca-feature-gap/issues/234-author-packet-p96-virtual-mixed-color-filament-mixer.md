# 234 — Author packet P96 — Multimaterial — virtual mixed-color filament mixer (`FilamentMixer`)

Type: task
Status: open
Assignee: —
Blocked by: 171 (packet 54 `vector_scope = "tool"`), 222 (tool ordering)
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`.
Map: ../map.md

## Question

Filed by [165](./165-audit-post-snapshot-upstream-additions.md) per HITL ruling (2026-12-04, Cluster 2: queue as 1 new Tier-C packet; see [165 asset](./165-asset-post-snapshot-upstream-additions.md)).

Author a two-file Tier-C spec packet (`P96`) implementing OrcaSlicer's **virtual mixed-color filament mixer** (`src/libslic3r/FilamentMixer.{hpp,cpp}`) — virtual color mixing on standard multi-material printers via alternating layers / split sub-layers and Fritsch-Carlson PCHIP Z-gradient curves (8 keys):

| Key | Canonical Type | Default | `vector_scope` | Canonical Read Sites (`OrcaSlicerDocumented` `3e1daccd`) |
|---|---|---|---|---|
| `enable_mixed_color_sublayer` | `coBool` | `false` | `none` | `GCode/ToolOrdering.cpp::resolve_mixed_filaments`, `Print.cpp::validate` |
| `filament_is_mixed` | `coBools` | `{false}` | `tool` | `FilamentMixer.cpp::validate_mixed_filament_params`, `ToolOrdering.cpp`, `Print.cpp`, `PrintApply.cpp` |
| `filament_mixed_components` | `coStrings` | `{""}` | `tool` | `FilamentMixer.cpp::validate_mixed_filament_params`, `ToolOrdering.cpp`, `Print.cpp`, `PrintApply.cpp` |
| `filament_mixed_gradient` | `coBools` | `{false}` | `tool` | `FilamentMixer.cpp::validate_mixed_filament_params`, `ToolOrdering.cpp`, `Print.cpp`, `PrintApply.cpp` |
| `filament_mixed_gradient_curve` | `coStrings` | `{""}` | `tool` | `FilamentMixer.cpp::validate_mixed_filament_params`, `ToolOrdering.cpp::resolve_mixed_filaments` |
| `filament_mixed_gradient_per_part` | `coBools` | `{false}` | `tool` | `ToolOrdering.cpp::collect_extruders`, `PrintApply.cpp::generate_print_object_regions` |
| `filament_mixed_gradient_range` | `coStrings` | `{""}` | `tool` | `FilamentMixer.cpp::validate_mixed_filament_params`, `ToolOrdering.cpp::resolve_mixed_filaments` |
| `filament_mixed_sublayer_ratios` | `coStrings` | `{""}` | `tool` | `FilamentMixer.cpp::validate_mixed_filament_params`, `ToolOrdering.cpp::resolve_mixed_filaments` |

### Authoring Obligations

- Ground the PnP architectural seam for sub-layer tool splitting and region-level PCHIP gradient evaluation; author a gating ADR if new IR/WIT fields are introduced.
- Zero declaration-only keys (Rule 1); default `filament_is_mixed = false` stays byte-identical.
- **Rule 8 plan:** live differential against installed `orca-slicer.exe` on a multi-layer cube with a mixed virtual filament (alternating layers, sublayer ratios, and Z-gradient curve) verifying per-layer tool assignment.
- Re-derive the next free `orca-feature-gaps_<NN>_<slug>` packet number from disk at claim time.

## Answer
