# 228 — Author packet P93 — Quality / Precision — Z Anti-Aliasing (ZAA)

Type: task
Status: open
Assignee: —
Blocked by: — (soft reference: [225](./225-author-packet-prepass-slice-postprocess-seams-and-scheduler-ordering.md) if evaluating ADR-0077's `PrePass::SlicePostProcess` `path_z_updates`)
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`.
Map: ../map.md

## Question

Filed by [166](./166-queue-pre-snapshot-source-omissions.md) (see [166 asset](./166-asset-pre-snapshot-queue-plan.md)).

Author a two-file Tier-C spec packet (`P93`) implementing OrcaSlicer's **Z Anti-Aliasing (ZAA)** feature across its four pre-snapshot keys (`ConfigScope::Object`/region, `vector_scope = "none"`):

| Key | Canonical Type | Default | Canonical Read Sites (`OrcaSlicerDocumented` `3e1daccd`) |
|---|---|---|---|
| `zaa_enabled` | `coBool` | `false` | `PrintObjectSlice.cpp::compute_slice_z`, `ContourZ.cpp::contour_extrusion_path`, `Fill/Fill.cpp::make_fills` & `make_ironing`, `PrintObject.cpp` |
| `zaa_min_z` | `coFloat` | `0.05` mm | `PrintObjectSlice.cpp::compute_slice_z` (`z_offset`), `ContourZ.cpp::contour_extrusion_path` |
| `zaa_minimize_perimeter_height` | `coFloat` | `35.0` deg | `ContourZ.cpp::contour_extrusion_path` (`minimize_perimeter_height_angle`) |
| `zaa_dont_alternate_fill_direction` | `coBool` | `false` | `Fill/Fill.cpp::make_fills` & `make_ironing` (`dont_alternate_fill_direction`) |

### Authoring Obligations

- Ground the exact PnP architectural seam for non-planar Z-contouring (`PostPass::LayerFinalization` / toolpath-Z + `slicer:mesh-queries` vs ADR-0077's `PrePass::SlicePostProcess` `path_z_updates`) and author a gating ADR if a new WIT/IR surface is required.
- Zero declaration-only keys (Rule 1); byte-identical default `zaa_enabled = false`.
- **Rule 8 plan:** live differential against installed `orca-slicer.exe` on a sloped-surface synthetic model crossing `zaa_minimize_perimeter_height` (e.g. 20° vs 45° ramp) verifying per-segment Z modulation, `zaa_min_z` clamping, and `zaa_dont_alternate_fill_direction`.
- **Rule 9:** file a ticket for any deferred arm. Re-derive the next free `orca-feature-gaps_<NN>_<slug>` packet number from disk at claim time.

## Answer
