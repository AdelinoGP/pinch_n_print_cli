# 228 — Author packet P93 — Quality / Precision — Z Anti-Aliasing (ZAA)

Type: task
Status: resolved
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

Authored two-file Tier-C spec packet [`orca-feature-gaps_74_z-anti-aliasing`](../../../spec_packets/orca-feature-gaps_74_z-anti-aliasing/packet.spec.md) (`status: draft`) + [`implementation-plan.md`](../../../spec_packets/orca-feature-gaps_74_z-anti-aliasing/implementation-plan.md).

### Key architectural ruling & canonical oracle findings

- **Seam ruling:** `PrePass::SlicePostProcess::path_z_updates` (`docs/adr/0077-prepass-slice-postprocess-seams-and-multi-mutator-ordering.md`) is **not** the carrier for ZAA. Canonical `PrintObject::contour_z` (`PrintObject.cpp`) runs at `posContouring` **after** perimeters, fill, and ironing, subdividing finalized `ExtrusionPath` toolpaths every `0.1` mm, raycasting `+Z` against the mesh (`sla::IndexedMesh::query_ray_hit`), and pruning collinear vertices (`ContourZ.cpp::contour_extrusion_path`). ZAA therefore lands as a new core WASM module `com.core.z-anti-aliasing` on **`PostPass::LayerFinalization`** (`crates/slicer-runtime/src/layer_finalization.rs`), backed by a pure ungated kernel `crates/slicer-core/src/algos/z_anti_aliasing.rs`.
- **Gating ADR design (embedded in `packet.spec.md` § Gating ADR Design; file as `docs/adr/<next>-zaa-layer-finalization-and-raycast-up.md` in Step 0):**
  1. Add `raycast-z-up-hit` / `raycast-z-up-hit-batch` (`option<raycast-hit> { distance: f32, normal: point3 }`) to `slicer:common/host-services` (`crates/slicer-schema/wit/deps/common.wit`, `crates/slicer-wasm-host/src/host.rs`) — no `slicer:mesh-queries` package exists in-tree.
  2. Bump `slicer:finalization-layer-finalization` `@1.4.0` → `@1.5.0` with `EntityMutation::SetContouredPathPoints` (permits Z + `flow_factor` modulation on `order_lock`-bearing `TopSolidInfill` entities stamped by `modules/core-modules/monotonic-infill/src/lib.rs` while enforcing `<= 1e-3` mm XY subdivision/endpoint preservation) and `config-for-region` backed by `FinalizationStageInput.region_map`.
  3. Encode canonical `GCode.cpp`'s `(path.height + z_diff) / path.height` extrusion ratio directly in `Point3WithWidth.flow_factor` for non-ironing roles (`1.0×` for `Ironing`); `Line.hpp::Line3::length` confirms canonical uses 3D Euclidean length, matching `crates/slicer-gcode/src/emit.rs`.
- **Oracle tooltip vs code contradiction:** `PrintConfig.cpp::PrintConfigDef::init_fff_params` tooltip for `zaa_minimize_perimeter_height` says *"slope less than this angle"*, whereas `ContourZ.cpp::slope_from_normal` + `ContourZ.cpp::contour_extrusion_path` computes `acos(|n.z|)` (`0°` = flat horizontal) and checks `minimize_perimeter_height_angle > 0 && minimize_perimeter_height_angle < slope_degrees` — triggering on slopes **steeper** than `35°` (e.g. `45°` ramp, not `20°` ramp). Packet matches canonical code and tests both sides in AC-6 and Rule 8 cases D2–D4.
- **Canonical `compute_slice_z` (`PrintObjectSlice.cpp::compute_slice_z`):** uses `min(zaa_min_z)` across ZAA-enabled regions, keeps layer 0 at midpoint `0.5 * (lo + hi)`, slices layers `>= 1` at `lo + z_offset` (validated within `[lo, hi]`), and propagates across all seven `layer_sample_plane_z` call sites.
- **Canonical `Layer::make_ironing` (`Fill/Fill.cpp`) quirk:** sets `dont_alternate_fill_direction` before its pattern-change reallocation (which resets the flag). PnP's `monotonic-infill` is the core module that currently alternates fill angle (`layer_index % 2 == 1`); `top-surface-ironing` and `rectilinear-infill` do not alternate direction today (deferred per Rule 9).
- **Zero declaration-only keys (Rule 1), zero `ORCA_CONFIG_PADDING` edits (Rule 2):** all 4 keys live in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`, `SCOPE_PRINT`, `denied_scopes: &[]`, `VectorScope::None`); none appears in `ORCA_CONFIG_PADDING` or `ORCA_CONFIG_REJECTED_KEYS` (`crates/slicer-gcode/src/serialize.rs`).
- **Rule 8 plan:** 7-case live differential matrix (D1–D7) against `C:\Program Files\OrcaSlicer\orca-slicer.exe` using `target/orca-vendor` presets across 20° ramp, 45° ramp, and flat slab synthetic models in `implementation-plan.md` Step 7.
- **Rule 9 deferrals (returned to orchestrator as unnumbered drafts):** (1) `zaa_dont_alternate_fill_direction` in `top-surface-ironing` / `rectilinear-infill`; (2) redundant-`Z` emission compaction in `crates/slicer-gcode/src/serialize.rs`; (3) `PrePass::SlicePostProcess::path_z_updates` disposition; (4) `enable_arc_fitting` ZAA bypass if arc fitting is later implemented; (5) multi-instance `MeshIR` ZAA rejection check.

