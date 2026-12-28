---
packet: orca-feature-gaps_74_z-anti-aliasing
status: implemented
backlog_source: docs/specs/orca-feature-gap/issues/228-author-packet-p93-z-anti-aliasing.md
---

# Z Anti-Aliasing (ZAA) (`compute_slice_z` + `monotonic-infill` direction + `PostPass::LayerFinalization` Z-contouring module)

## Goal

Ship OrcaSlicer's pre-snapshot **Z Anti-Aliasing (ZAA)** feature (4 keys, `P93`, `PrintRegionConfig` / `SCOPE_PRINT`, `vector_scope = "none"`) with zero declaration-only keys (Rule 1), zero `ORCA_CONFIG_PADDING` edits (Rule 2), and byte-identical default output (`zaa_enabled = false`):

1. Declare `zaa_enabled` (`bool`, default `false`), `zaa_min_z` (`float`, default `0.05`, `min = 0.0`, `max = 100.0`, unit `mm`), `zaa_minimize_perimeter_height` (`float`, default `35.0`, `min = 0.0`, `max = 90.0`, unit `deg`), and `zaa_dont_alternate_fill_direction` (`bool`, default `false`) once in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`) with `scope: SCOPE_PRINT`, `denied_scopes: &[]`, `vector_scope: VectorScope::None` (zero `RegionMapIR` postcard layout churn).
2. Wire canonical `compute_slice_z` (`PrintObjectSlice.cpp::compute_slice_z`) into `layer_sample_plane_z` / `batch_slice_objects_by_layer` (`crates/slicer-core/src/algos/prepass_slice.rs`) and propagate the resolved ZAA slice plane to all seven slice-plane readers (`prepass_slice.rs`, `region_mapping.rs`, `paint_segmentation/mod.rs`, `layer_executor.rs`, `support_analysis_producer.rs`, `region_partition.rs`).
3. Wire `zaa_dont_alternate_fill_direction` into `modules/core-modules/monotonic-infill/src/lib.rs` (and `modules/core-modules/monotonic-infill/monotonic-infill.toml`), the core fill module that alternates `layer_angle` by `layer_index % 2 == 1` (see D4 for the Rule 9 note on `rectilinear-infill` and `top-surface-ironing`).
4. Author and land the **gating ADR** (embedded below in § Gating ADR Design; file as `docs/adr/<next>-zaa-layer-finalization-and-raycast-up.md` during Step 0) granting:
   - `raycast-z-up-hit` / `raycast-z-up-hit-batch` on `slicer:common/host-services` (`crates/slicer-schema/wit/deps/common.wit`, `crates/slicer-wasm-host/src/host.rs`) returning `option<raycast-hit> { distance: f32, normal: point3 }`.
   - `SetContouredPathPoints` (or order-lock-safe subdivision contract on `SetPathPoints`) in `slicer:finalization-layer-finalization@1.5.0` (`crates/slicer-schema/wit/deps/finalization-layer-finalization/finalization-layer-finalization.wit`, `crates/slicer-sdk/src/traits.rs`) so `TopSolidInfill` entities stamped with `order_lock: Some(tag)` by `monotonic-infill` can be Z-contoured without triggering `FinalizationApplyError::LockedEntityGeometry`.
   - Optional per-region config projection (`FinalizationStageInput.region_map` + `config-for-region(region-key)` on `finalization-layer-finalization@1.5.0`) so multi-region / multi-object plates honor `zaa_*` overrides identically to canonical `PrintRegionConfig`.
5. Ship a new core WASM module `com.core.z-anti-aliasing` on **`PostPass::LayerFinalization`** (`crates/slicer-runtime/src/layer_finalization.rs`) backed by a pure, ungated kernel `crates/slicer-core/src/algos/z_anti_aliasing.rs` (AGPLv3 porting header per `docs/ORCASLICER_ATTRIBUTION.md`) that reproduces `ContourZ.cpp::Layer::make_contour_z` / `contour_extrusion_path` and encodes canonical `GCode.cpp`'s `(height + z_diff) / path.height` extrusion ratio directly into `Point3WithWidth.flow_factor` for non-ironing roles.

## Why

1. **Seam ruling: `PrePass::SlicePostProcess::path_z_updates` is the wrong seam for ZAA.**
   - Canonical `PrintObject::contour_z` (`PrintObject.cpp`) runs at step `posContouring` **after** `posPerimeters`, `posInfill`, and `posIroning`. It operates on generated `ExtrusionPath` toolpaths (`erTopSolidInfill`, `erIroning`, `erExternalPerimeter`, `erPerimeter`), **subdividing** segments longer than `resolution_mm = 0.1` mm, raycasting `+Z` against the object mesh (`sla::IndexedMesh::query_ray_hit`), modulating per-point Z and perimeter slope drop, and **pruning collinear points** (`Linef3::distance_to_infinite_squared < EPSILON * EPSILON`).
   - By contrast, `PrePass::SlicePostProcess` (`docs/adr/0077-prepass-slice-postprocess-seams-and-multi-mutator-ordering.md`, implemented by `docs/spec_packets/orca-feature-gaps_60_prepass-slice-postprocess-seams/packet.spec.md`) executes **before** `Layer::Perimeters` and `Layer::Infill`, when toolpaths do not exist yet; `crates/slicer-runtime/src/slice_postprocess_commit.rs` (`apply_slice_mutator_output`) explicitly has no toolpath Z carrier.
   - `PostPass::LayerFinalization` (`crates/slicer-runtime/src/layer_finalization.rs`, `slicer:finalization-layer-finalization@1.4.0`) already runs after all toolpath generation and linking, already binds `MeshIR` into `HostExecutionContext` (`crates/slicer-wasm-host/src/dispatch.rs::dispatch_finalization_call`), and already carries `EntityMutation::SetPathPoints(Vec<Point3WithWidth>)` (`crates/slicer-sdk/src/traits.rs`).
2. **Oracle findings caught verbatim from `OrcaSlicerDocumented/src/libslic3r/` (Rule 8).**
   - **`zaa_minimize_perimeter_height` tooltip contradicts its code.** `PrintConfig.cpp::PrintConfigDef::init_fff_params` tooltip says *"Affects perimeters with a slope less than this angle (degrees)"*, whereas `ContourZ.cpp::slope_from_normal` computes `std::acos(std::abs(n.z()))` (`0°` = flat horizontal top, `90°` = vertical wall) and `ContourZ.cpp::contour_extrusion_path` checks `minimize_perimeter_height_angle > 0 && minimize_perimeter_height_angle < slope_degrees`. It therefore fires on slopes **steeper** than the threshold (e.g., `45°` ramp fires at `35°`; `20°` ramp does **not**). PnP matches canonical's **code** (not the inverted tooltip) and verifies this in the Rule 8 differential matrix.
   - **`compute_slice_z` (`PrintObjectSlice.cpp::compute_slice_z`) rules:** iterates all printing regions of the object, takes `min(zaa_min_z)` across regions with `zaa_enabled == true`, always keeps midpoint `0.5 * (lo + hi)` for layer 0 (`i_layer == 0`), uses `lo + z_offset` for layers `>= 1`, and throws `RuntimeError("Bad min Z value")` when `slice_z` falls outside `[lo, hi]` beyond `is_approx`.
   - **Volumetric extrusion ratio (`GCode.cpp`, `Line.hpp::Line3::length`):** canonical `Line3::length()` IS 3D Euclidean length, matching `crates/slicer-gcode/src/emit.rs` (`distance = (dx * dx + dy * dy + dz * dz).sqrt()`). However, canonical multiplies `dE` by `(path.height + z_diff) / path.height` for every role **except** `erIroning` (which uses `1.0`), and throws `RuntimeError("GCode: very low z")` if `z < 0.1`. `crates/slicer-gcode/src/emit.rs` has no `z_diff` ratio multiplier today; encoding the ratio into `Point3WithWidth.flow_factor` inside `com.core.z-anti-aliasing` achieves exact volumetric equivalence with zero changes to `slicer-gcode`.
   - **`monotonic-infill` stamps `order_lock: Some(tag)` on `TopSolidInfill`** (`modules/core-modules/monotonic-infill/src/lib.rs`). Existing `EntityMutation::SetPathPoints` (`crates/slicer-sdk/src/traits.rs`) rejects mutating points on any entity where `order_lock.is_some()` with `FinalizationApplyError::LockedEntityGeometry`. Without the gating ADR's `SetContouredPathPoints` contract, ZAA would fail on every `monotonic-infill` top surface.
   - **Canonical `Layer::make_ironing` (`Fill/Fill.cpp`) quirk:** sets `f->dont_alternate_fill_direction` *before* its `if (f_pattern != ironing_params.pattern)` reallocation, which silently resets the flag to `false` on a freshly allocated filler. PnP's `top-surface-ironing` (`modules/core-modules/top-surface-ironing/src/lib.rs`) does not alternate direction at all today (`_layer_index` is unused); documented in D4 as a Rule 9 deferral.
   - **Canonical `ExtrusionPath::simplify` & `simplify_by_fitting_arc` (`ExtrusionEntity.cpp`)** return early when `path.z_contoured` is true, and `GCode.cpp` bypasses arc fitting (`G2`/`G3`) when `path.z_contoured` is true. PnP does not implement `enable_arc_fitting` (`ORCA_CONFIG_PADDING` only in `crates/slicer-gcode/src/serialize.rs`) and `PostPass::LayerFinalization` runs after per-layer optimization/simplification, so contoured points are never simplified away.
   - **Canonical `GCodeWriter::extrude_to_xyz` (`GCodeWriter.cpp`)** omits redundant `Z` tokens when quantized Z matches previous position. `crates/slicer-gcode/src/serialize.rs` emits `Z` on every `GCodeCommand::Move` with `z: Some(_)`; functionally identical for firmware (Rule 9 deferral for optional G-code compaction).
   - **No `ORCA_CONFIG_PADDING` or `ORCA_CONFIG_REJECTED_KEYS` collisions.** Verified in `crates/slicer-gcode/src/serialize.rs`: none of the four `zaa_*` keys appears in either table.
   - **No `slicer:mesh-queries` package exists in-tree.** Verified under `crates/slicer-schema/wit/deps/`: mesh queries live on `slicer:common/host-services` (`crates/slicer-schema/wit/deps/common.wit`), which currently provides `raycast-z-down`, `raycast-z-down-batch`, `surface-normal-at`, `surface-normal-at-batch`, and `object-bounds` — no `+Z` raycast returning `(distance, normal)`.

## Scope

- In:
  - 4 `HOST_RUNTIME_KEYS` declarations in `crates/slicer-ir/src/resolved_config.rs` (`zaa_enabled`, `zaa_min_z`, `zaa_minimize_perimeter_height`, `zaa_dont_alternate_fill_direction`), all with `scope: SCOPE_PRINT`, `denied_scopes: &[]`, `vector_scope: VectorScope::None`, `omit_from_config_block: false`.
  - Gating ADR landed as a standalone `docs/adr/<next>-*.md` (design below in § Gating ADR Design):
    - `raycast-z-up-hit` / `raycast-z-up-hit-batch` on `slicer:common/host-services` (`crates/slicer-schema/wit/deps/common.wit` + `crates/slicer-wasm-host/src/host.rs`).
    - `finalization-layer-finalization@1.5.0` additive `EntityMutation::SetContouredPathPoints(list<point3-with-width>)` (allowing Z + `flow_factor` modulation on `order_lock`-bearing entities once linking is complete, while preserving exact XY polyline containment/subdivision) + optional `config-for-region(region-key)` backed by `FinalizationStageInput.region_map`.
  - Canonical `compute_slice_z` offset in `crates/slicer-core/src/algos/prepass_slice.rs` (`batch_slice_objects_by_layer` + `layer_sample_plane_z_with_offset` / object-level ZAA min-Z helper) and propagation across all seven `layer_sample_plane_z` call sites.
  - `zaa_enabled` + `zaa_dont_alternate_fill_direction` wiring in `modules/core-modules/monotonic-infill/src/lib.rs` and `modules/core-modules/monotonic-infill/monotonic-infill.toml`.
  - Pure ungated kernel `crates/slicer-core/src/algos/z_anti_aliasing.rs` exported from `crates/slicer-core/src/algos/mod.rs` (no `#[cfg(feature = "host-algos")]` gate).
  - New core WASM module `modules/core-modules/z-anti-aliasing/` (`com.core.z-anti-aliasing`) running on `PostPass::LayerFinalization`, registered in `crates/slicer-runtime` / `crates/slicer-wasm-host` native & WASM module wiring and `xtask` guest list.
- Out:
  - `ORCA_CONFIG_PADDING` / `ORCA_CONFIG_REJECTED_KEYS` edits in `crates/slicer-gcode/src/serialize.rs`.
  - Repurposing or removing `PrePass::SlicePostProcess::path_z_updates` (deferred; see § Rule 9 Deferrals).
  - `zaa_dont_alternate_fill_direction` in `top-surface-ironing` (which does not alternate direction today) and `rectilinear-infill` (which holds a constant angle across layers and alternates only `x_shift` sign) — deferred; see § Rule 9 Deferrals.
  - Redundant-`Z` emission suppression in `crates/slicer-gcode/src/serialize.rs` (`GCodeWriter::extrude_to_xyz` compaction optimization) — deferred; see § Rule 9 Deferrals.
  - `Preset.cpp`, `ConfigManipulation.cpp`, `GUI_Factories.cpp`, and `Tab.cpp` UI/preset plumbing (no port counterpart).
  - Multi-instance objects with `zaa_enabled = true`: canonical `PrintObject::contour_z` throws `RuntimeError("ContourZ: unexpected number of instances")` when `instances.size() != 1`. PnP's `MeshIR` bakes per-object world transforms (`object_world_mesh`), so each object instance is addressed individually or explicitly rejected when un-split (see D3).

## Key Disposition Table

All four keys live in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`), seeded into `ResolvedConfig.extensions` by `seed_registry_defaults` (`crates/slicer-config/src/resolution.rs`), and resolved per region via `RegionMapIR::config_for(&RegionKey)` (`crates/slicer-ir/src/slice_ir.rs`). None has an `ORCA_CONFIG_PADDING` twin in `crates/slicer-gcode/src/serialize.rs`.

| Key | Canonical Type | Wire Type | Default | Bounds | Scope | Decision point(s) | Padding twin | Disposition |
|---|---|---|---|---|---|---|---|---|
| `zaa_enabled` | `coBool` | `"bool"` | `"false"` | — | `SCOPE_PRINT`, `denied_scopes: &[]`, `vector_scope: None` | Master gate in `compute_slice_z` (`crates/slicer-core/src/algos/prepass_slice.rs`), fill-angle alternation gate in `modules/core-modules/monotonic-infill/src/lib.rs`, and region gate in `com.core.z-anti-aliasing` (`PostPass::LayerFinalization`) | none | wired |
| `zaa_min_z` | `coFloat` | `"float"` | `"0.05"` | `min = Some(0.0)`, `max = Some(100.0)` | `SCOPE_PRINT`, `denied_scopes: &[]`, `vector_scope: None` | Slice-plane offset `lo + min(zaa_min_z)` for layer `>= 1` (with `[lo, hi]` validation) in `compute_slice_z`; clamp bounds `max_up = zaa_min_z` and `min_down = -(height - zaa_min_z)` in `z_anti_aliasing.rs` (non-ironing roles) | none | wired |
| `zaa_minimize_perimeter_height` | `coFloat` | `"float"` | `"35.0"` | `min = Some(0.0)`, `max = Some(90.0)` | `SCOPE_PRINT`, `denied_scopes: &[]`, `vector_scope: None` | Perimeter slope-drop angle threshold (`angle > 0 && angle < slope_degrees` where `slope_degrees = acos(|n.z|) * 180 / π`) in `z_anti_aliasing.rs` | none | wired |
| `zaa_dont_alternate_fill_direction` | `coBool` | `"bool"` | `"false"` | — | `SCOPE_PRINT`, `denied_scopes: &[]`, `vector_scope: None` | Suppresses `FRAC_PI_2` odd-layer rotation when `zaa_enabled && zaa_dont_alternate_fill_direction` in `modules/core-modules/monotonic-infill/src/lib.rs` (mirroring `Fill/Fill.cpp::Layer::make_fills` + `Fill/FillBase.cpp::_infill_direction`) | none | wired |

**Declaration-only keys: 0.** Rule 4 does not fire: these four scalar parameters gate one Z-contouring module on `PostPass::LayerFinalization`, one slice-plane rule, and one existing fill-angle branch — no cross-module algorithm selection or new claim holder is introduced.

## Depends on

- Gating ADR (design below in § Gating ADR Design; landed in Step 0 of `implementation-plan.md`).
- Soft reference (already implemented): [`orca-feature-gaps_60_prepass-slice-postprocess-seams`](../orca-feature-gaps_60_prepass-slice-postprocess-seams/packet.spec.md) (`status: implemented`), which provides the `PrePass::SlicePostProcess` `path_z_updates` stub ruled **not** to be ZAA's carrier, and `compatibility.before` / `compatibility.after` soft ordering metadata (note: if `PostPass::LayerFinalization` soft ordering is not yet exempted from `IrWriteRead`, check `crates/slicer-scheduler/src/dag.rs` in Step 0).

## Gating ADR Design (`docs/adr/<next>-zaa-layer-finalization-and-raycast-up.md`)

Re-derive the next free ADR number from `docs/adr/` at implementation time (highest at authoring: `0080-entity-point-annotations-side-table.md`).

- **Decision 1 — Home of Z-contouring:** Place `com.core.z-anti-aliasing` on `PostPass::LayerFinalization`, **not** on `PrePass::SlicePostProcess` `path_z_updates`. `ContourZ.cpp::Layer::make_contour_z` mutates finalized toolpath `ExtrusionPath` entities (subdividing segments and pruning collinear points) after perimeters, fill, and ironing complete; `PrePass::SlicePostProcess` runs before toolpath generation.
- **Decision 2 — Additive `+Z` raycast-with-normal host service:** Add to `slicer:common/host-services` (`crates/slicer-schema/wit/deps/common.wit`):
  ```wit
  record raycast-hit {
      distance: f32,
      normal: point3,
  }
  raycast-z-up-hit: func(object-id: object-id, x: f32, y: f32, start-z: f32) -> option<raycast-hit>;
  raycast-z-up-hit-batch: func(requests: list<raycast-request>) -> list<option<raycast-hit>>;
  ```
  Implemented in `crates/slicer-wasm-host/src/host.rs` by generalizing `raycast_vertical_triangle` over ray direction sign (`-1.0` for `raycast-z-down`, `+1.0` for `raycast-z-up-hit`), returning the **nearest** hit with `distance >= -MESH_QUERY_EPSILON` and that triangle's unit normal from `triangle_unit_normal` (one BVH/mesh pass, no second `surface_normal_at` scan). Keep `raycast-z-down` and `surface-normal-at` byte-identical. Batch mode uses rayon matching `raycast_z_down_batch`.
- **Decision 3 — `finalization-layer-finalization@1.5.0` additive mutation & order-lock rule:**
  - Add `set-contoured-path-points(list<point3-with-width>)` to `entity-mutation` in `crates/slicer-schema/wit/deps/finalization-layer-finalization/finalization-layer-finalization.wit` (minor bump `1.4.0` → `1.5.0`), mirrored as `EntityMutation::SetContouredPathPoints(Vec<Point3WithWidth>)` in `crates/slicer-sdk/src/traits.rs`, `crates/slicer-wasm-host/src/host.rs`, `crates/slicer-wasm-host/src/dispatch.rs`, and `crates/slicer-macros/src/lib.rs`.
  - Unlike `SetPathPoints` (which rejects all `order_lock.is_some()` edits with `LockedEntityGeometry`), `SetContouredPathPoints` permits replacing points on an order-locked entity **only** when: (a) the list is non-empty (`>= 2` points), (b) loop closure matches `e.path.role.is_loop()`, (c) every new point's `(x, y)` lies within `1e-3` mm of an original segment (pure subdivision/collinearity edit, never shifting the XY sweep footprint), and (d) the start and end `(x, y)` match the original endpoints within `1e-3` mm. This preserves ADR-0062/0063 semantics (linking is already finished before `PostPass::LayerFinalization`).
- **Decision 4 — Per-region config projection into `PostPass::LayerFinalization`:**
  - Add `pub region_map: Option<Arc<RegionMapIR>>` to `FinalizationStageInput` (`crates/slicer-wasm-host` / `crates/slicer-runtime/src/layer_finalization.rs`), populated from `blackboard.region_map()` in `execute_layer_finalization_owned`. Existing test harnesses that leave it `None` fall back to the stage's whole-print `ConfigView`.
  - Add `config-for-region: func(key: region-key) -> option<config-view>` on `layer-finalization-output-builder` (or a read-only `region-config-view` parameter / method on `layer-collection-view`) in `slicer:finalization-layer-finalization@1.5.0`, allowing `com.core.z-anti-aliasing` to read per-object / per-region `zaa_enabled`, `zaa_min_z`, `zaa_minimize_perimeter_height`, and `zaa_dont_alternate_fill_direction` cleanly.
  - Because `slicer:common/host-services` changes additively, every guest WASM rebuilds via `cargo xtask build-guests` (verify `cargo xtask build-guests --check` exits `0`).
- **Decision 5 — Volumetric E-ratio encoded in `Point3WithWidth.flow_factor`:** Rather than adding a `z_contoured: bool` flag across `ExtrusionPath3D`, WIT, and `crates/slicer-gcode/src/emit.rs`, `com.core.z-anti-aliasing` multiplies `point.flow_factor` by `(layer_height + z_diff) / layer_height` for non-ironing roles (`OuterWall`, `InnerWall`, `TopSolidInfill`) and leaves `Ironing` at `1.0×`. Validate `nominal_z + z_diff >= 0.1` (canonical `"GCode: very low z"` guard).

## Design notes

### D1. `compute_slice_z` (`PrePass::Slice` & all seven `layer_sample_plane_z` callers)

Oracle: `PrintObjectSlice.cpp::compute_slice_z` and `PrintObjectSlice.cpp::new_layers`.

```text
// For an object at global layer index i (0-based), band [lo, hi] where:
//   hi = layer.z, lo = layer.z - effective_layer_height
zaa_active = any region r of object has config(r).zaa_enabled == true
z_offset   = min(config(r).zaa_min_z for r in object_regions if config(r).zaa_enabled)

if !zaa_active || global_layer_index == 0 {
    slice_z = 0.5 * (lo + hi)   // existing layer_sample_plane_z
} else {
    slice_z = lo + z_offset
    if (slice_z < lo && !approx(slice_z, lo)) || (slice_z > hi && !approx(slice_z, hi)) {
        return Err(LayerSliceError::InvalidZaaMinZ { object_id, layer_index, z_offset, lo, hi })
    }
}
```

- **Default invariance:** When `zaa_enabled == false` for all regions (default), `layer_sample_plane_z_for_object` delegates directly to `layer_sample_plane_z(layer.z, band)` — bit-identical.
- **All seven call sites must agree** (so slicing, region mapping, paint segmentation, layer execution, and support occupancy never disagree on the sample plane):
  1. `crates/slicer-core/src/algos/prepass_slice.rs` (`batch_slice_objects_by_layer` — extend signature to accept `region_map: Option<&RegionMapIR>`)
  2. `crates/slicer-core/src/algos/prepass_slice.rs` (`execute_prepass_slice_single_layer_impl` — fallback when `cache` is `None`)
  3. `crates/slicer-core/src/algos/region_mapping.rs` (two calls inside region mapping)
  4. `crates/slicer-core/src/algos/paint_segmentation/mod.rs`
  5. `crates/slicer-runtime/src/layer_executor.rs`
  6. `crates/slicer-runtime/src/builtins/support_analysis_producer.rs`
  7. `crates/slicer-runtime/src/region_partition.rs`
- Note on `i_layer` indexing: in canonical `PrintObjectSlice.cpp::new_layers`, `i_layer` steps by 2 (`0, 2, 4, ...`), so `i_layer == 0` is **only** layer index `0` (first layer). Layer index `1` already uses `lo + z_offset`.
- Keep `layer_sample_plane_z(layer_z, effective_layer_height)` unchanged as a helper for layer 0 and ZAA-disabled callers; add a pure helper `zaa_slice_plane_z(layer_index, layer_z, effective_layer_height, zaa_min_z: Option<f32>) -> Result<f32, InvalidZaaMinZError>`.

### D2. `zaa_dont_alternate_fill_direction` in `monotonic-infill`

Oracle: `Fill/Fill.cpp::Layer::make_fills` and `Fill/FillBase.cpp::Fill::_infill_direction`.

- Declare `zaa_enabled` and `zaa_dont_alternate_fill_direction` in `modules/core-modules/monotonic-infill/monotonic-infill.toml` (matching `HOST_RUNTIME_KEYS` types/defaults; zero `ModuleDefaultForHostKey` warnings — remember `HOST_RUNTIME_KEYS` owns the authoritative default).
- In `modules/core-modules/monotonic-infill/src/lib.rs`:
  - Read `zaa_enabled` and `zaa_dont_alternate_fill_direction` via `config.require_bool(...)` (or resolved per-region if `config_resolution` supports bools — check `slicer_sdk::config_resolution::resolve_bool` at Step 3).
  - Canonical formula:
    ```rust
    let dont_alternate = zaa_enabled && zaa_dont_alternate_fill_direction;
    let layer_angle = if !dont_alternate && layer_index % 2 == 1 {
        std::f64::consts::FRAC_PI_2
    } else {
        0.0
    };
    ```
  - When `zaa_enabled == false`, `dont_alternate` is `false` even if `zaa_dont_alternate_fill_direction == true` (matching canonical `rcfg.zaa_enabled && rcfg.zaa_dont_alternate_fill_direction`).

### D3. Pure Z-contouring kernel (`crates/slicer-core/src/algos/z_anti_aliasing.rs`)

Oracle: `ContourZ.cpp::follow_slope_down`, `ContourZ.cpp::slope_from_normal`, `ContourZ.cpp::contour_extrusion_path`, `ContourZ.cpp::Layer::make_contour_z`, and `PrintObject.cpp::contour_z`.

- Pure, ungated module in `crates/slicer-core/src/algos/z_anti_aliasing.rs` (AGPLv3 porting header per `docs/ORCASLICER_ATTRIBUTION.md`), taking a trait/closure or pre-batched slice of `Option<RaycastHit>` so unit tests run analytically without a mesh or WASM host.
- **Eligible roles:** `OuterWall` (`erExternalPerimeter`), `InnerWall` (`erPerimeter`), `TopSolidInfill` (`erTopSolidInfill`), `Ironing` (`erIroning`). All other roles are untouched.
- **Eligible layers:** skip `layer_index == 0` (canonical `PrintObject::contour_z` loops `1..m_layers.size()` to avoid build-plate collision).
- **Subdivision:** `RESOLUTION_MM = 0.1` (canonical constant). For each segment `(p1, p2)` of length `length_mm`:
  - `num_segments = (length_mm / 0.1).ceil() as usize`. Skip segment if `num_segments == 0`.
  - Sample `i in 0..=num_segments` (note: emit `num_segments + 1` samples per segment; preserve `i == 0` corner vertices against collinearity pruning, matching canonical `ContourZ.cpp::contour_extrusion_path`).
  - Batch all raycast requests for a layer (or object) into one `raycast-z-up-hit-batch` call with `start_z = mesh_slice_z` (where `mesh_slice_z` is the object's ZAA slice plane from D1 — `lo + min(zaa_min_z)` — NOT `print_z`).
- **Z-offset & clamping arithmetic (per sample):**
  ```text
  // hit_up.distance is measured from mesh_slice_z along +Z
  // If miss, treat distance as large/no-hit so the far-guard zeroes d
  d = hit_up.distance - (print_z - slice_z)

  if is_ironing {
      max_up   = height
      min_down = -(height + 0.1)
  } else {
      max_up   = zaa_min_z
      min_down = -(height - zaa_min_z)
  }

  // Perimeter slope-height reduction (matches canonical CODE, not inverted tooltip!)
  if is_perimeter && hit_up.is_some() {
      n = normalize(hit_up.normal)
      slope_rad = acos(|n.z|.clamp(0.0, 1.0))
      slope_deg = slope_rad * 180.0 / PI
      if d > min_down && minimize_angle_deg > 0.0 && minimize_angle_deg < slope_deg {
          half_width = point_width / 2.0
          adjustment = -half_width * sin(slope_rad)   // always <= 0
          d = (d + adjustment).max(min_down)
      }
  }

  // Far-from-surface guard (not a top surface -> do not contour)
  if d < -height || d > max_up + 0.03 {
      d = 0.0
  }

  // Clamp to [min_down, max_up]
  d = d.clamp(min_down, max_up)

  // Never raise perimeters (prevents visible seams)
  if is_perimeter && d > 0.0 {
      d = 0.0
  }
  ```
- **Note on `was_contoured`:** If `|d| <= EPSILON` (`1e-5` mm) for every sample in a path, return `None` (leave entity completely untouched — zero point bloat, zero `flow_factor` rounding drift).
- **Collinearity pruning:** Canonical uses `Linef3::distance_to_infinite_squared(new_point, prev2, prev1) < EPSILON * EPSILON` when `contoured_points.len() >= 2 && i != 0`, replacing `contoured_points.last_mut()` in place. Preserve `i == 0` vertices so loops/corners do not collapse.
- **Safety floor & volumetric flow:**
  - `new_z = print_z + d`. If `new_z < 0.1`, return a structured error naming `(layer_index, entity_id, new_z)` (matching canonical `RuntimeError("GCode: very low z")` in `GCode.cpp`).
  - For non-ironing roles, multiply interpolated `base_flow_factor` by `((height + d) / height)`. Leave `Ironing` flow factor unchanged (`1.0×` multiplier).
  - Interpolate `width`, `flow_factor`, `overhang_quartile`, `dist_to_top_mm`, and `overhang_distance_mm` linearly/nearest along each subdivided segment.
  - For closed loops (`e.path.role.is_loop()`), ensure the final vertex's `(x, y)` equals the first vertex's `(x, y)` exactly (matching `EntityMutation::SetContouredPathPoints` closure check).
- **Units & coordinate basis:** `Point3WithWidth` stores millimetres (`f32`). All ZAA raycast, slope, and clamping math runs in `f64` mm and converts to `f32` only when constructing output `Point3WithWidth`.

### D4. Rule 9 Deferrals (unnumbered drafts returned to orchestrator)

1. **`zaa_dont_alternate_fill_direction` in `top-surface-ironing` and `rectilinear-infill`:** Verified in `modules/core-modules/top-surface-ironing/src/lib.rs` (`_layer_index` unused; constant horizontal zigzag) and `modules/core-modules/rectilinear-infill/src/lib.rs` (constant angle across layers; only `x_shift_units` sign alternates). Neither currently alternates fill direction, so neither has a direction-alternation branch to suppress. Re-open if either module gains canonical `_layer_angle` alternation (noting canonical `Fill/Fill.cpp::Layer::make_ironing` also has the pre-reallocation reset bug).
2. **Redundant `Z` token compaction in `crates/slicer-gcode/src/serialize.rs`:** Canonical `GCodeWriter::extrude_to_xyz` (`GCodeWriter.cpp`) omits `Z` on consecutive `G1` moves when quantized Z is unchanged. `crates/slicer-gcode/src/serialize.rs` emits `Z` whenever `z: Some(_)` is present — functionally valid G-code, slightly larger file size on ZAA prints.
3. **`PrePass::SlicePostProcess::path_z_updates` disposition:** `crates/slicer-runtime/src/slice_postprocess_commit.rs` carries and validates `path_z_updates` without a `SliceIR` carrier (packet 60 AC-8b). Since ZAA uses `PostPass::LayerFinalization`, `path_z_updates` currently has no consumer; decide in a follow-up ticket whether another non-planar feature claims it or it should be retired on a future `slicer:prepass-slice-postprocess@2.0.0`.
4. **Arc-fitting interaction (`enable_arc_fitting`):** Canonical `GCode.cpp` and `ExtrusionEntity.cpp::simplify_by_fitting_arc` bypass arcs/simplify when `path.z_contoured` is true. PnP lists `enable_arc_fitting` only in `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`); if arc fitting is ever implemented, it must skip ZAA-contoured entities.
5. **Multi-instance ZAA validation:** Canonical `PrintObject::contour_z` (`PrintObject.cpp`) throws `RuntimeError("ContourZ: unexpected number of instances")` when `m_model_object->instances.size() != 1`. Confirm multi-instance `MeshIR` handling in a follow-up if needed once `MeshIR` exposes object instance counts separately from baked world meshes.

## OrcaSlicer references

Oracle checkout: `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`. Cited by file + function only (zero line numbers).

- `src/libslic3r/PrintConfig.cpp` `PrintConfigDef::init_fff_params`: declares `zaa_enabled`, `zaa_minimize_perimeter_height`, `zaa_dont_alternate_fill_direction`, `zaa_min_z` (types, defaults, GUI min/max, tooltips — note tooltip vs code inversion on `zaa_minimize_perimeter_height`).
- `src/libslic3r/PrintObjectSlice.cpp` `compute_slice_z` and `new_layers`: min `zaa_min_z` across enabled regions, layer-0 midpoint exemption, `lo + z_offset` for layers `>= 1`, `[lo, hi]` bounds check throwing `"Bad min Z value"`.
- `src/libslic3r/PrintObject.cpp` `PrintObject::need_z_contouring` and `PrintObject::contour_z`: per-region enable scan, `posContouring` execution after ironing, skip layer 0, `ground_level_offset(-z)`, parallel `make_contour_z`.
- `src/libslic3r/ContourZ.cpp` `follow_slope_down`, `slope_from_normal`, `contour_extrusion_path`, `contour_extrusion_entity`, `Layer::make_contour_z`: eligible roles, `0.1` mm subdivision, `+Z` ray hit, `min_down`/`max_up` clamps (normal vs ironing), perimeter slope-drop condition `minimize_perimeter_height_angle < slope_degrees`, far-from-surface zeroing (`d < -height || d > max_up + 0.03`), perimeter `d > 0` zeroing, collinearity pruning preserving `i == 0`.
- `src/libslic3r/Fill/Fill.cpp` `Layer::make_fills` and `Layer::make_ironing`: sets `dont_alternate_fill_direction = rcfg.zaa_enabled && rcfg.zaa_dont_alternate_fill_direction` (including the pre-reallocation bug in `make_ironing`).
- `src/libslic3r/Fill/FillBase.cpp` `Fill::_infill_direction`: suppresses `this->_layer_angle(...)` when `this->dont_alternate_fill_direction` is true.
- `src/libslic3r/ExtrusionEntity.cpp` `ExtrusionPath::simplify` and `ExtrusionPath::simplify_by_fitting_arc`: early return when `z_contoured` is true.
- `src/libslic3r/GCode.cpp` (extrusion & travel emission for `z_contoured` paths) and `src/libslic3r/GCodeWriter.cpp` `GCodeWriter::extrude_to_xyz`: initial Z travel / reset Z travel, arc-fitting bypass, 3D `Line3::length()`, `(path.height + z_diff) / path.height` ratio for non-ironing roles, `z < 0.1` throw, redundant Z omission.
- `src/libslic3r/Line.hpp` `Line3::length`: confirms canonical uses 3D Euclidean segment length.

## Acceptance criteria

All tests follow `docs/22_test_quality.md`: independent hand-derived oracles, non-empty population assertions before loops, negative controls, and loud failures on missing fixtures. Test names are proposals; register any new file in an aggregated binary's `mod` list.

- **AC-1 (Config declarations & reconciliation):** All 4 `zaa_*` keys exist in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`) with exact types, defaults (`false`, `0.05`, `35.0`, `false`), bounds (`zaa_min_z`: `0..=100`, `zaa_minimize_perimeter_height`: `0..=90`), `SCOPE_PRINT`, `denied_scopes: &[]`, `VectorScope::None`, `omit_from_config_block == false`, zero `ModuleDefaultForHostKey` warnings, and zero entries in `ORCA_CONFIG_PADDING` / `ORCA_CONFIG_REJECTED_KEYS`. `cargo test -p slicer-config --test registry_assembly_tdd -- zaa_keys_reconcile`
- **AC-2 (`compute_slice_z` arithmetic & multi-region minimum):** Pure test of `zaa_slice_plane_z` and `batch_slice_objects_by_layer`: layer 0 stays at midpoint `0.5 * (lo + hi)` regardless of `zaa_enabled`; layer `>= 1` with `zaa_enabled = false` stays at midpoint; layer `>= 1` with two enabled regions (`zaa_min_z = 0.08` and `0.04`) slices at `lo + 0.04` (ignores a third disabled region with `0.01`); `zaa_min_z > hi - lo` returns `InvalidZaaMinZ` (negative control). `cargo test -p slicer-core --features host-algos --test algo_prepass_slice_tdd -- zaa_compute_slice_z`
- **AC-3 (All seven sample-plane readers agree):** On a two-layer sloped fixture with `zaa_enabled = true, zaa_min_z = 0.05, layer_height = 0.2`, `PrePass::Slice`, `region_mapping`, `paint_segmentation`, and `support_analysis_producer` sample the exact same `lo + 0.05` plane on layer 1 (not `lo + 0.10` midpoint). `cargo test -p slicer-runtime --test executor -- zaa_slice_plane_consistency`
- **AC-4 (`zaa_dont_alternate_fill_direction` in `monotonic-infill`):** On a 2-layer flat solid fixture (`layer_index = 0` and `1`), default (`zaa_enabled = false, zaa_dont_alternate_fill_direction = true`) still alternates by `FRAC_PI_2` (proving `zaa_enabled` gates the flag); `zaa_enabled = true, zaa_dont_alternate_fill_direction = true` keeps identical line orientation on layer 0 and layer 1 (angle delta `< 1e-4` rad); `zaa_enabled = true, zaa_dont_alternate_fill_direction = false` alternates by `FRAC_PI_2`. `cargo test -p monotonic-infill --test zaa_direction_tdd`
- **AC-5 (`raycast-z-up-hit` & `raycast-z-up-hit-batch`):** On a synthetic 45° ramp mesh (`n = (sin 45°, 0, cos 45°)`), raycast `+Z` from inside the ramp returns exact analytic `distance` and unit normal within `1e-4`, selects the **nearest** upward hit on a two-layer overhang/step fixture, returns `None` above the mesh, and batch results match singular calls element-for-element in input order across all host-service worlds. `cargo test -p slicer-wasm-host --test unit -- raycast_z_up_hit`
- **AC-6 (`z_anti_aliasing` kernel — exact canonical formulas & threshold boundary):** Hand-derived tests covering:
  - Shallow 20° ramp with `zaa_minimize_perimeter_height = 35°`: perimeter slope-drop does **not** trigger (`35 < 20` is false); `d` stays at raw `hit_dist - (print_z - slice_z)` clamped to `[-(height - min_z), 0.0]`.
  - Steep 45° ramp with `zaa_minimize_perimeter_height = 35°`: perimeter slope-drop **triggers** (`35 < 45` is true), subtracting `half_width * sin(45°)` clamped at `min_down`.
  - `zaa_minimize_perimeter_height = 0°` disables slope-drop even on a 45° ramp.
  - Top-solid-infill clamps to `[-(height - min_z), min_z]`, raising up to `+min_z` (never capped at `0.0` like perimeters).
  - Ironing clamps to `[-(height + 0.1), height]` and leaves `flow_factor` unchanged (`1.0×`).
  - Far-from-surface guard: `d < -height` or `d > max_up + 0.03` resets `d = 0.0`.
  - Perimeter positive-Z guard: `d > 0.0` clamps to `0.0`.
  - Subdivision & collinearity pruning: a `1.0` mm segment produces `<= 11` samples with `i == 0` preserved and interior collinear points collapsed.
  - Non-ironing volumetric E ratio: `flow_factor_out == flow_factor_in * (height + d) / height` within `1e-5`.
  - Layer 0 is skipped (empty mutation set).
  - `cargo test -p slicer-core --test algo_z_anti_aliasing_tdd`
- **AC-7 (`SetContouredPathPoints` order-lock safety + negative controls):**
  - Accepting a valid subdivision-only Z/flow edit on an `order_lock: Some(42)` `TopSolidInfill` entity succeeds and updates points.
  - Rejecting an edit that shifts an interior or endpoint `(x, y)` off the original polyline by `> 1e-3` mm fails with a typed `FinalizationApplyError` leaving the entity untouched.
  - Rejecting an unclosed loop edit fails with `FinalizationApplyError::UnclosedLoop`.
  - `cargo test -p slicer-sdk --features test -- finalization_builder_tdd::contoured_path_points`
- **AC-8 (End-to-end `com.core.z-anti-aliasing` on `PostPass::LayerFinalization`, including multi-region `config-for-region`):**
  - On a synthetic two-object 45° ramp plate where object A has `zaa_enabled = true` and object B has `zaa_enabled = false`, object A's layer `>= 1` top/perimeter entities exhibit non-constant `point.z` inside `[print_z - (height - min_z), print_z + min_z]` and scaled `flow_factor`, while object B's entities remain completely flat at `print_z` (non-empty population assertions on both).
  - Both WASM and native dispatch produce identical `LayerCollectionIR` Z coordinates and `flow_factor` values.
  - `cargo test -p slicer-runtime --test executor -- zaa_layer_finalization_end_to_end` and `cargo test -p slicer-runtime --test contract -- native_dispatch_parity_seam_tdd::zaa_parity`
- **AC-9 (Byte-identical default `zaa_enabled = false`):** Full slice of `resources/calicat.stl` at default config produces byte-identical G-code SHA-256 against the pre-change baseline (same build profile, recorded `git rev-parse HEAD`). Note: the 4 newly declared `HOST_RUNTIME_KEYS` keys emit in `CONFIG_BLOCK` at their canonical defaults (`zaa_enabled = 0`, `zaa_min_z = 0.05`, `zaa_minimize_perimeter_height = 35`, `zaa_dont_alternate_fill_direction = 0`); compare the **motion/toolpath body** (everything outside `CONFIG_BLOCK`) byte-for-byte, and verify `CONFIG_BLOCK` contains the 4 live keys and zero padding twins.
- **AC-N1 (Low-Z safety guard):** A fixture whose nominal `print_z + d < 0.1` mm fails with the typed low-Z error naming `(layer_index, entity_id, z)` (canonical `"GCode: very low z"`). `cargo test -p slicer-core --test algo_z_anti_aliasing_tdd -- low_z_guard_rejects`
- **AC-N2 (Bounds validation):** Negative `zaa_min_z`, `zaa_min_z > 100.0`, negative `zaa_minimize_perimeter_height`, and `zaa_minimize_perimeter_height > 90.0` are rejected by config validation. `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd::p93_zaa_bounds`

## Verification

Run each `cargo test` line as `mkdir -p target && <cmd> 2>&1 | tee target/test-output.log` and confirm non-zero pass count (`rg 'test result: ok\. [1-9]' target/test-output.log`).

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-fmt`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality`
- `cargo xtask gen-config-docs --check`
- `cargo xtask build-guests --check` (exit `0` after `cargo xtask build-guests`)
- `cargo test -p slicer-config --test registry_assembly_tdd -- zaa_keys_reconcile`
- `cargo test -p slicer-core --features host-algos --test algo_prepass_slice_tdd -- zaa_compute_slice_z`
- `cargo test -p slicer-core --test algo_z_anti_aliasing_tdd`
- `cargo test -p monotonic-infill --test zaa_direction_tdd`
- `cargo test -p slicer-wasm-host --test unit -- raycast_z_up_hit`
- `cargo test -p slicer-sdk --features test -- finalization_builder_tdd::contoured_path_points`
- `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd::p93_zaa_bounds`
- `cargo test -p slicer-runtime --test executor -- zaa_`
- `cargo test -p slicer-runtime --test contract -- native_dispatch_parity_seam_tdd::zaa_parity`
- Closure gate: `cargo xtask test --summary --workspace`

## Docs impact

- `docs/adr/<next>-zaa-layer-finalization-and-raycast-up.md`: gating ADR from § Gating ADR Design.
- `docs/03_wit_and_manifest.md`: document `raycast-z-up-hit` / `raycast-z-up-hit-batch` and `finalization-layer-finalization@1.5.0`.
- `docs/05_module_sdk.md`: document `SetContouredPathPoints` and `config-for-region`.
- `docs/15_config_keys_reference.md`: regenerated via `cargo xtask gen-config-docs`.
- `docs/specs/orca-feature-gap/map.md` & `issues/166-asset-pre-snapshot-queue-plan.md`: updated at closure.

## Open questions

None blocking authoring. At Step 0, verify the next free `docs/adr/<next>-*.md` number and confirm whether `crates/slicer-runtime/src/run.rs` / `crates/slicer-wasm-host/src/dispatch.rs` need any change to auto-load `com.core.z-anti-aliasing` alongside `com.core.part-cooling` on `PostPass::LayerFinalization`.


## Rule 8 Closure Record — live differential vs OrcaSlicer 2.5.1

Executed 2026-12-28 in `D:\slicerProject\pinch_n_print_cli_6` against
`C:\Program Files\OrcaSlicer\orca-slicer.exe` (output header
`; generated by OrcaSlicer 2.5.1 on 2026-12-28 at 10:48:48`) and the
`OrcaSlicerDocumented` oracle checkout at commit
`3e1daccd7c567a0a3d2b5721841d30845f21307e`. Presets staged in `target/orca-vendor` (BBL vendor version
`02.08.00.16`): `BBL/machine/Bambu Lab X1 Carbon 0.4 nozzle.json`,
`BBL/process/0.20mm Standard @BBL X1C.json`,
`BBL/filament/Bambu PLA Basic @BBL X1C.json`. Baseline PnP commit before this
packet: `f9372cb31`. Synthetic models and raw analyzer output stayed under
`target/scratch/orca-diff-74/` (never committed).

Orca command shape:

```text
"C:\Program Files\OrcaSlicer\orca-slicer.exe" --slice 0   --load-settings "target\orca-vendor\BBL\machine\Bambu Lab X1 Carbon 0.4 nozzle.json;target\orca-vendor\BBL\process .20mm Standard @BBL X1C.json"   --load-filaments "target\orca-vendor\BBLilament\Bambu PLA Basic @BBL X1C.json"   --arrange 0 --outputdir <dir> --layer-height=0.2 --initial-layer-print-height=0.2   --wall-loops=2 --top-shell-layers=3 --top-surface-pattern=monotonic   --line-width=0.45 --outer-wall-line-width=0.45 --inner-wall-line-width=0.45   --top-surface-line-width=0.45 --sparse-infill-line-width=0.45   [--zaa-enabled=N --zaa-min-z=X --zaa-minimize-perimeter-height=A    --zaa-dont-alternate-fill-direction=B] <model.stl>
```

Port command shape:

```text
target\debug\pnp_cli.exe slice --model <model.stl>   --module-dir modules/core-modules --no-default-module-paths   --config <case>.json --output <case>.gcode --no-progress-events
```

Port configs used `layer_height = 0.2`, `initial_layer_print_height = 0.2`,
`nozzle_diameter = 0.4`, `line_width = outer_wall_line_width =
inner_wall_line_width = top_surface_line_width =
sparse_infill_line_width = 0.45`, `wall_loops = 2`, `top_shell_layers = 3`,
`top_fill_holder = "monotonic-infill"`, plus the per-case `zaa_*` values.

Synthetic models (watertight ASCII STL, shifted to x=80, y=60 on the X1C
plate): **M1** `M1_ramp_20deg.stl` — 40 × 20 mm footprint, 2 mm base, top plane
rising at 20° from vertical (normal `|n.z| = cos 20°`) over x ∈ [0, 10] then
flat; **M2** `M2_ramp_45deg.stl` — same footprint, 45° top ramp; **M3**
`M3_flat_2mm.stl` — 30 × 30 × 2.0 mm slab (10 layers); **M4**
`M4_frustum.stl` — 40 × 20 mm base tapering to 20 × 10 mm at z = 5 mm (D5
slice-plane footprint probe).

| Case | Model | CLI / config overrides | OrcaSlicer 2.5.1 (measured) | PnP port (measured) | Verdict |
|---|---|---|---|---|---|
| D1 | M1 (20°) | `zaa_enabled=0` | 28 layers; every extrusion move Z = print_z, non-constant-Z layers = 0; layer-0 uncontoured | 28 layers; 0 non-constant-Z layers; layer-0 uncontoured; calicat default motion body SHA-256 identical to baseline | Baseline invariance ✓ |
| D2 | M1 (20°) | `zaa_enabled=1, zaa_min_z=0.05, zaa_minimize_perimeter_height=35` | 18 layers with Z modulation (layers 11–28); outer-wall Z range `print_z − 0.068 .. print_z`; min-d perimeter segment `E/L` ratio to D1 = 0.66 = `(0.2 − 0.068) / 0.2`; layer 1 flat | 18 layers with Z modulation; outer-wall Z range `print_z − 0.068 .. print_z`; min-d perimeter `E/L` ratio to D1 = 0.66; layer 1 flat | 20° < 35° → no slope-drop; exact Z-range and flow-ratio parity ✓ |
| D3 | M2 (45°) | `zaa_enabled=1, zaa_min_z=0.05, zaa_minimize_perimeter_height=35` | 50 layers modulated; outer-wall Z range `print_z − 0.084 .. print_z` (slope-drop active, clamped above `−(0.2−0.05) = −0.15`); layer-10 outer walls `2.116..2.200` | 49 layers modulated; outer-wall Z range `print_z − 0.084 .. print_z`; layer-10 outer walls `2.116..2.200` | 45° > 35° slope-drop triggers; matches canonical code (opposite of inverted tooltip) ✓ |
| D4 | M2 (45°) | `zaa_enabled=1, zaa_min_z=0.05, zaa_minimize_perimeter_height=0` | 0 non-constant-Z layers; outer/inner walls remain at `print_z` (2.200) | 0 non-constant-Z layers; outer/inner walls remain at `print_z` (2.200) | `angle == 0` disables slope-drop ✓ |
| D5 | M2 (45°) | `zaa_enabled=1, zaa_min_z=0.10, zaa_minimize_perimeter_height=35` | outer-wall drop `print_z − 0.034` (layer 10 `2.166..2.200`); D5b M4 layer-1 outer-wall bbox `38.55 × 19.05` at `zaa_min_z=0.05` → `38.35 × 18.95` at `0.10` (Δ = −0.20 × −0.10 mm) | outer-wall drop `print_z − 0.034` (layer 10 `2.166..2.200`); D5b M4 layer-1 bbox `38.55 × 19.05` → `38.35 × 18.95` (Δ identical) | `zaa_min_z` clamp + slice-plane shift ✓ (M2 has vertical sidewalls so footprint shift measured on M4) |
| D6 | M3 | `zaa_enabled=1, zaa_dont_alternate_fill_direction=0` | layer 1.8 internal-solid angle 45.0° → layer 2.0 top-surface angle 135.0° (90° alternation) | layer 1.8 internal-solid angle 45.0° → layer 2.0 top-surface angle 135.0° (90° alternation) | Alternation preserved with flag off ✓ |
| D6b | M3 | `zaa_enabled=1, zaa_dont_alternate_fill_direction=1` | layer 1.8 angle 45.0° → layer 2.0 angle 45.0° (constant) | layer 1.8 angle 45.0° → layer 2.0 angle 45.0° (constant) | Flag suppresses 90° rotation ✓ |
| D7 | M3 | `zaa_enabled=0, zaa_dont_alternate_fill_direction=1` | layer 1.8 angle 45.0° → layer 2.0 angle 135.0° (still alternates) | layer 1.8 angle 45.0° → layer 2.0 angle 135.0° (still alternates) | `zaa_enabled` gates the flag ✓ |

Tooltip-vs-code check: both OrcaSlicer 2.5.1 and PnP trigger perimeter
slope-drop on the 45° ramp (D3) and not on the 20° ramp (D2) at threshold 35°,
matching `ContourZ.cpp::contour_extrusion_path`'s
`minimize_perimeter_height_angle < slope_degrees` condition and contradicting
the `PrintConfig.cpp` tooltip's "slope less than this angle" wording.

Default invariance (AC-9): full default slice of `resources/calicat.stl`
before and after this packet has identical motion/toolpath body SHA-256
`3b4b1a9e024e48da2df3361b3500d061d9ae48f19127e5d72fce94792bd5ed10`
(everything outside `CONFIG_BLOCK`); `CONFIG_BLOCK` carries the four live keys
`zaa_enabled = 0`, `zaa_min_z = 0.05`, `zaa_minimize_perimeter_height = 35`,
`zaa_dont_alternate_fill_direction = 0` and zero padding twins.
