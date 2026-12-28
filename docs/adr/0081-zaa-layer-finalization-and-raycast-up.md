# ADR-0081 — Z Anti-Aliasing runs on `PostPass::LayerFinalization` over a `+Z` raycast-with-normal host service

<!-- filename: 0081-zaa-layer-finalization-and-raycast-up -->

## Status

Accepted (2026-12-28). Authored for packet
`orca-feature-gaps_74_z-anti-aliasing`.

## Context

OrcaSlicer's Z Anti-Aliasing (ZAA) contouring (`PrintObject::contour_z`,
`ContourZ.cpp::Layer::make_contour_z`) runs at step `posContouring`, after
perimeters, infill, and ironing have produced concrete `ExtrusionPath`
toolpaths. It subdivides segments longer than `0.1` mm, casts a `+Z` ray per
sample against the object mesh (needing both hit distance and triangle normal),
modulates each point's Z and perimeter slope drop, prunes collinear samples,
and lets `GCode.cpp` scale extrusion `dE` by `(path.height + z_diff) / path.height`
for every role except ironing.

`PrePass::SlicePostProcess::path_z_updates` runs before toolpaths exist and has
no toolpath Z carrier, so it is the wrong seam. `PostPass::LayerFinalization`
already runs after all toolpath generation/linking, already binds `MeshIR`
into the host context, and already carries entity point mutations. It lacks
three things ZAA needs:

1. a nearest-hit `+Z` raycast returning `(distance, normal)`;
2. a point-replacement mutation that is legal on `order_lock`-bearing entities
   when it only subdivides the existing XY polyline;
3. per-region config projection (`zaa_*` are print-scoped keys with per-region
   resolved values).

## Decision

### 1. Home of Z-contouring: `PostPass::LayerFinalization`

Ship `com.core.z-anti-aliasing` on `PostPass::LayerFinalization`, backed by the
pure ungated kernel `slicer_core::algos::z_anti_aliasing`. It runs before
`com.core.part-cooling` via soft `compatibility.before`, and skips layer `0`.
The canonical arithmetic lives in the kernel; the module only batches raycast
requests per layer, resolves per-region config, and emits mutations for paths
where `was_contoured` is true.

### 2. Additive `+Z` raycast-with-normal host service

Add to `slicer:common/host-services` (`crates/slicer-schema/wit/deps/common.wit`):

```wit
record raycast-hit {
    distance: f32,
    normal: point3,
}
raycast-z-up-hit: func(object-id: object-id, x: f32, y: f32, start-z: f32) -> option<raycast-hit>;
raycast-z-up-hit-batch: func(requests: list<raycast-request>) -> list<option<raycast-hit>>;
```

`crates/slicer-wasm-host/src/host.rs` generalizes
`raycast_vertical_triangle` over the ray direction sign and returns the
nearest hit with `distance >= -MESH_QUERY_EPSILON` together with
`triangle_unit_normal`. `raycast_z_down` and `surface_normal_at` are
unchanged. The batch form uses rayon and returns results in input order.
`NativeMeshSource` implements the same `raycast_z_up_hit` path so native and
WASM dispatch agree; the native finalization dispatch branches install the
thread-local mesh source guard around native finalization entries.

### 3. `finalization-layer-finalization@1.5.0` additive mutation and order-lock rule

Bump the package `1.4.0` → `1.5.0` and add
`set-contoured-path-points(list<point3-with-width>)` to `entity-mutation`,
mirrored as `EntityMutation::SetContouredPathPoints(Vec<Point3WithWidth>)` in
`crates/slicer-sdk/src/traits.rs`.

Unlike `SetPathPoints` (which rejects every `order_lock.is_some()` edit with
`LockedEntityGeometry`), `SetContouredPathPoints` permits replacing points on
an order-locked entity only when:

- the replacement has at least two points;
- loop closure matches `e.path.role.is_loop()` (closed loops must repeat their
  first point; an unclosed loop yields `FinalizationApplyError::UnclosedLoop`);
- every new point's `(x, y)` lies within `1e-3` mm of an original segment; and
- the start and end `(x, y)` match the original endpoints within `1e-3` mm.

Violating the XY containment rule returns
`FinalizationApplyError::ContouredGeometryChanged` and leaves the collection
untouched. Linking is already finished before `PostPass::LayerFinalization`, so
pure subdivision/collinearity edits preserve ADR-0062/0063 semantics.

### 4. Per-region config projection into `PostPass::LayerFinalization`

`FinalizationStageInput` gains `region_map: Option<Arc<RegionMapIR>>`,
populated from `blackboard.region_map()` in `execute_layer_finalization_owned`.
The `finalization-output-builder` resource gains:

```wit
config-for-region: func(key: region-key) -> option<config-view>;
```

The host projects `region_map.config_for(key)` through the calling module's
declared-read whitelist (`project_declared_config_view`) and returns a
freshly allocated `config-view` resource; an unknown region or absent map
returns `none`. The native transport carries the same projected map in
`NativeFinalizationRequest::region_configs`, and the SDK builder exposes
`FinalizationOutputBuilder::config_for_region(&RegionKey) -> Option<ConfigView>`.

### 5. Volumetric E-ratio encoded in `Point3WithWidth.flow_factor`

Rather than adding a `z_contoured` flag across IR, WIT, and `slicer-gcode`,
`com.core.z-anti-aliasing` multiplies each contoured point's interpolated
`flow_factor` by `(height + d) / height` for non-ironing roles
(`OuterWall`, `InnerWall`, `TopSolidInfill`) and leaves `Ironing` unchanged.
The kernel rejects `print_z + d < 0.1` mm with `ZaaError::LowZ`, matching
canonical `GCode.cpp`'s `RuntimeError("GCode: very low z")`.

## Consequences

- Default output is byte-identical: all four `zaa_*` keys default to disabled
  or their canonical defaults, the slice plane helper delegates to the
  existing midpoint when disabled, and the module emits no mutations.
- `zaa_*` are declared once in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`);
  the module manifests co-declare them without defaults, and no
  `ORCA_CONFIG_PADDING` or `ORCA_CONFIG_REJECTED_KEYS` entries are added.
- All seven slice-plane readers (`prepass_slice` batch + fallback,
  `region_mapping`, `paint_segmentation`, `layer_executor`,
  `support_analysis_producer`, `region_partition`) share the canonical
  `compute_slice_z` helper.
- Non-blocking follow-ups: `zaa_dont_alternate_fill_direction` for
  `top-surface-ironing` / `rectilinear-infill` (neither currently alternates
  angle), redundant-Z emission compaction in `slicer-gcode`, retirement of
  the unused `PrePass::SlicePostProcess::path_z_updates` carrier,
  arc-fitting bypass when arc fitting is implemented, and multi-instance ZAA
  validation.
