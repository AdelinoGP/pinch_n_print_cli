# 231 — Author packet P94 — Quality / Top surface — top-surface expansion

Type: task
Status: resolved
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

Authored two-file Tier-B draft spec packet [`orca-feature-gaps_73_top-surface-expansion`](../../../spec_packets/orca-feature-gaps_73_top-surface-expansion/packet.spec.md) ([`implementation-plan.md`](../../../spec_packets/orca-feature-gaps_73_top-surface-expansion/implementation-plan.md)), `status: draft` (next free number after `orca-feature-gaps_72_fast-purge-prime-volume-mode` on disk).

### Summary

- **Oracle corrections vs ticket prose (Rule 8, verified in `OrcaSlicerDocumented/src/libslic3r/`):**
  1. **`top_surface_expansion` is `coFloat` (default `0.0`, `min = 0.0`, unit `mm`), NOT `coBool` (`false`).** Both `PrintConfig.cpp` (`PrintConfigDef::init_fff_params`) and `PrintConfig.hpp` (`PrintRegionConfig`) declare `ConfigOptionFloat`. Rule 8 tests therefore sweep `0.0` mm vs non-zero distance (e.g. `2.0` mm), matching `OrcaSlicerDocumented/tests/fff_print/test_perimeters.cpp`.
  2. **Owning canonical class is `PrintRegionConfig`, not `PrintObjectConfig`.** In PnP, all three keys declare `scope: SCOPE_PRINT`, `denied_scopes: &[]`, `vector_scope: VectorScope::None` on `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`), resolving per region/object/layer-range via `RegionMapIR::config_for(&RegionKey)` with zero `RegionMapIR` postcard layout churn (S8).
  3. **`LayerRegion.cpp` has zero occurrences of `top_surface_expansion*`.** Real slicing-pipeline read sites are `PrintObject.cpp` (`PrintObject::detect_surfaces_type`) and `PerimeterGenerator.cpp` (`top_fill_replaces_inner_walls`, `PerimeterGenerator::process_classic`, `PerimeterGenerator::process_arachne`, `classify_over_top`, `clip_inner_walls_over_top`). `PrintObject.cpp` (`PrintObject::invalidate_state_by_config_options`) and `Preset.cpp` are GUI/cache invalidation only.
- **Dispositions (Rule 1 & Rule 2):** 3 keys declared once in `HOST_RUNTIME_KEYS`, zero declaration-only keys, zero `ORCA_CONFIG_PADDING` or `ORCA_CONFIG_REJECTED_KEYS` collisions/edits (`crates/slicer-gcode/src/serialize.rs`), zero `SliceIR`/WIT bumps, byte-identical default (`top_surface_expansion = 0.0`).
  - `top_surface_expansion` (`float`, `"0.0"`, `min = 0.0`) — wired.
  - `top_surface_expansion_margin` (`float`, `"0.0"`, `min = 0.0`, `max = 10.0`) — wired.
  - `top_surface_expansion_direction` (`string`, `wire_type = Some("enum")`, `["inward_and_outward", "inward", "outward"]`, `"inward_and_outward"`) — wired.
- **Seams & dependencies:**
  - Pure ungated kernel `crates/slicer-core/src/algos/top_surface_expansion.rs` shared by host and `wasm32-unknown-unknown` guests (`expand_top_surfaces`, `top_fill_replaces_inner_walls`, Classic/Arachne wall-over-top helpers).
  - Pass-1 hook in `PrePass::ShellClassification` (`commit_shell_classification_builtin` / `compute_region_updates`, `crates/slicer-runtime/src/slice_postprocess_prepass.rs`) aligned with `orca-feature-gaps_60_prepass-slice-postprocess-seams` (`status: implemented`), feeding Pass-2 shadow propagation and preserving `SliceIR::object_reference_footprint`.
  - Inner-wall replacement under `only_one_wall_top` gated by `top_fill_replaces_inner_walls` in `modules/core-modules/classic-perimeters/src/lib.rs` and `modules/core-modules/arachne-perimeters/src/lib.rs`, preserving the five-way fill partition in `crates/slicer-runtime/src/region_partition.rs`.
  - Soft coordination with open ticket [221](./221-direct-config-and-surface-keys.md) (item `14(a)`, `top_surface_density`; opportunistic read defaulting to `100.0` until `221` lands) and `orca-feature-gaps_45_object-level-shell-infill-planning` (shared file `slice_postprocess_prepass.rs`).
- **Rule 8 plan:** documented in `implementation-plan.md` Step 6 (synthetic models `step_with_ledge`, `raised_boss_lattice`, `narrow_sliver_ledge`; cases D1–D7 covering `classic` and `arachne` against `C:\Program Files\OrcaSlicer\orca-slicer.exe` and `target/orca-vendor` presets).
- **Rule 9 deferral drafts** returned in the handoff message for orchestrator ID assignment (not created as new issue files here): (1) central `entry.values` enum-domain enforcement in `crates/slicer-config/src/resolution.rs` (`validate_extension`); (2) `small_crack_threshold` Pass-1 cleanup & `D-152-TOP-AREA-SOURCE` bridge-exclusion alignment on bridge-adjacent ledges. Existing `DEV-101` (`min_width_top_surface` percent-base disagreement) and ticket `221` (`top_surface_density`) are cross-referenced.
