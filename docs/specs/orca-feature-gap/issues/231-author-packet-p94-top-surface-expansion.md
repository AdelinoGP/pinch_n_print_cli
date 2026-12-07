# 231 — Author packet P94 — Quality / Top surface — top-surface expansion

Type: task
Status: open
Assignee: —
Blocked by: 217, 225 (225 resolved 2026-12-06: packet `orca-feature-gaps_60_prepass-slice-postprocess-seams` authored — awaits `/swarm` implementation; `PrePass::ShellClassification` and ADR-0077 slice-transform/shell ordering)
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`.
Map: ../map.md

## Question

Filed by [165](./165-audit-post-snapshot-upstream-additions.md) (see [165 asset](./165-asset-post-snapshot-upstream-additions.md)).

Author a two-file Tier-B spec packet (`P94`) implementing OrcaSlicer's post-snapshot **top-surface expansion** feature (3 keys, `ConfigScope::Object`, `vector_scope = "none"`):

| Key | Canonical Type | Default | Canonical Read Sites (`OrcaSlicerDocumented` `3e1daccd`) |
|---|---|---|---|
| `top_surface_expansion` | `coBool` | `false` | `PrintObject.cpp`, `LayerRegion.cpp`, `PerimeterGenerator.cpp` |
| `top_surface_expansion_direction` | `coEnum` | canonical default | `PrintObject.cpp`, `LayerRegion.cpp`, `PerimeterGenerator.cpp` |
| `top_surface_expansion_margin` | `coFloat` | canonical default | `PrintObject.cpp`, `LayerRegion.cpp`, `PerimeterGenerator.cpp` |

### Authoring Obligations

- Read the canonical `top_surface_expansion*` implementation in `OrcaSlicerDocumented/src/libslic3r/` verbatim at claim time (`PrePass::ShellClassification` + inner-wall replacement in perimeters).
- Zero declaration-only keys (Rule 1); byte-identical default `top_surface_expansion = false`.
- **Rule 8 plan:** live differential against installed `orca-slicer.exe` on a stepped-top synthetic model comparing top-surface area and inner-wall trim with `top_surface_expansion = 0` vs `1` and non-default margin/direction.
- Re-derive the next free `orca-feature-gaps_<NN>_<slug>` packet number from disk at claim time.

## Answer
