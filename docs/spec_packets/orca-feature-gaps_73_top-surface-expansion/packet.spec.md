---
packet: orca-feature-gaps_73_top-surface-expansion
status: draft
backlog_source: docs/specs/orca-feature-gap/issues/231-author-packet-p94-top-surface-expansion.md
---

# Top-surface expansion (`PrePass::ShellClassification` + inner-wall replacement in classic & arachne perimeters)

## Goal

Ship OrcaSlicer's post-snapshot **top-surface expansion** feature (3 keys, `P94`, `PrintRegionConfig` / `SCOPE_PRINT`, `vector_scope = "none"`) with zero declaration-only keys (Rule 1), zero `ORCA_CONFIG_PADDING` edits (Rule 2), zero `SliceIR` / `RegionMapIR` / WIT schema bumps, and byte-identical default output (`top_surface_expansion = 0.0`):

1. Declare `top_surface_expansion` (`float`, default `0.0`, `min = 0.0`, unit `mm`), `top_surface_expansion_margin` (`float`, default `0.0`, `min = 0.0`, `max = 10.0`, unit `mm`), and `top_surface_expansion_direction` (`string` / wire `"enum"`, values `["inward_and_outward", "inward", "outward"]`, default `"inward_and_outward"`) once in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`).
2. Add a pure, ungated geometry kernel `crates/slicer-core/src/algos/top_surface_expansion.rs` (AGPLv3 porting header per `docs/ORCASLICER_ATTRIBUTION.md`) shared by host and `wasm32-unknown-unknown` guests:
   - `expand_top_surfaces`: canonical `PrintObject::detect_surfaces_type` top-surface expansion (per-island wall-band inset, `min_top` opening gate, miter grow, `inward_and_outward` / `inward` / `outward` filter, `margin` clamp, union original + subtract `bottom`).
   - `top_fill_replaces_inner_walls`: canonical `PerimeterGenerator.cpp` predicate (`top_shell_layers > 0 && top_surface_density > 0.0 && top_surface_expansion > 0.0`).
   - Classic & Arachne wall-over-top classification / clipping helpers (`classify_over_top`, `clip_inner_walls_over_top`-equivalent bead-pulled-back polyline clipper + closed-loop endpoint stitcher + `2 * perimeter_width` grazing tolerance).
3. Wire `expand_top_surfaces` into Pass 1 of `PrePass::ShellClassification` (`commit_shell_classification_builtin` / `compute_region_updates` in `crates/slicer-runtime/src/slice_postprocess_prepass.rs`), immediately after `apply_opening` on exposed depth-0 `top_diff` and **before** Pass 2 shadow propagation, `convert_small_sparse_islands`, and `gate_internal_bridge_sites`.
4. Wire `top_fill_replaces_inner_walls` inner-wall replacement into both `modules/core-modules/classic-perimeters/src/lib.rs` and `modules/core-modules/arachne-perimeters/src/lib.rs` when `only_one_wall_top` is enabled on non-topmost ledge regions.

## Why

1. **Oracle corrections to ticket 231 prose (Rule 8).** Reading `OrcaSlicerDocumented/src/libslic3r/` verbatim caught three factual errors in [231](../../specs/orca-feature-gap/issues/231-author-packet-p94-top-surface-expansion.md):
   - **`top_surface_expansion` is `coFloat` (default `0.0`, `min = 0.0`, mm), NOT `coBool` (`false`).** `PrintConfig.cpp` (`PrintConfigDef::init_fff_params`) and `PrintConfig.hpp` (`PrintRegionConfig`) both declare `ConfigOptionFloat`. Ticket 231's Rule 8 phrasing "`0` vs `1`" must be treated as `0.0` mm vs non-zero distance (e.g. `2.0` mm, matching `OrcaSlicerDocumented/tests/fff_print/test_perimeters.cpp`).
   - **Owning class is `PrintRegionConfig`, not `PrintObjectConfig`.** In PnP's `config-scope-resolution` model (ADR-0067–0070), all three keys use `scope: SCOPE_PRINT`, `denied_scopes: &[]`, `vector_scope: VectorScope::None` so per-object, modifier, and layer-range overrides resolve through `RegionMapIR::config_for(&RegionKey)`.
   - **`LayerRegion.cpp` has zero occurrences of `top_surface_expansion*`.** The actual slicing-pipeline read sites are `PrintObject.cpp` (`PrintObject::detect_surfaces_type`) and `PerimeterGenerator.cpp` (`top_fill_replaces_inner_walls`, `PerimeterGenerator::process_classic`, `PerimeterGenerator::process_arachne`, `clip_inner_walls_over_top`). `PrintObject.cpp` (`PrintObject::invalidate_state_by_config_options`) and `Preset.cpp` are GUI/cache invalidation only.
2. **Zero IR/WIT/postcard churn (S8).** Declaring the three keys in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`) backed by `ResolvedConfig.extensions` avoids altering `RegionMapIR`'s frozen postcard layout (matching packets `_45` and `_48`). Because `PrePass::ShellClassification` already reads `RegionMapIR::config_for` and both perimeter modules already receive the full resolved `ConfigView` (verified in `crates/slicer-wasm-host/src/marshal/in_.rs` and `crates/slicer-wasm-host/src/marshal/native.rs`), no WIT or `SliceIR` bump is needed.
3. **Post-packet-60 seam alignment (ADR-0077).** `commit_shell_classification_builtin` (`crates/slicer-runtime/src/slice_postprocess_prepass.rs`) already runs after `PrePass::SliceTransform` (packets `_43`, `_49`, `_50`), starts with relocated `classify_unsupported_bridges_in_slices`, and diffs Pass 1 bottom surfaces against `SliceIR::object_reference_footprint` (`crates/slicer-ir/src/slice_ir.rs`). Running top-surface expansion on Pass 1's exposed `top_diff` ensures:
   - Transformed geometry (conical overhang, XY/EFC compensation, polyhole) is already committed.
   - Pass 2 (`discover_horizontal_shells`) automatically projects the expanded `top_solid_seed` downward into underlying top-shell layers.
   - `top_solid_fill − internal_solid_fill` in `arachne-perimeters` (`modules/core-modules/arachne-perimeters/src/lib.rs`) automatically carries the expanded exposed top surface without adding a `SliceRegionView` field.
4. **Shared pure kernel prevents Classic/Arachne drift.** Putting both the Pass-1 expansion and the wall-over-top helpers in ungated `crates/slicer-core/src/algos/top_surface_expansion.rs` keeps both perimeter generators and the host prepass on one arithmetic definition.
5. **No `ORCA_CONFIG_PADDING` or `ORCA_CONFIG_REJECTED_KEYS` collisions.** Verified in `crates/slicer-gcode/src/serialize.rs`: none of the three keys has a padding twin or rejected-key entry.

## Scope

- In:
  - 3 `HOST_RUNTIME_KEYS` declarations in `crates/slicer-ir/src/resolved_config.rs` (`top_surface_expansion`, `top_surface_expansion_margin`, `top_surface_expansion_direction`), all with `scope: SCOPE_PRINT`, `denied_scopes: &[]`, `vector_scope: VectorScope::None`, `omit_from_config_block: false` (default — emitted in `CONFIG_BLOCK` only from live resolved values).
  - Pure ungated kernel `crates/slicer-core/src/algos/top_surface_expansion.rs` exported from `crates/slicer-core/src/algos/mod.rs` (no `#[cfg(feature = "host-algos")]` gate so WASM guests reuse it).
  - Pass-1 expansion hook in `crates/slicer-runtime/src/slice_postprocess_prepass.rs` (`compute_region_updates`, `resolve_opening_params` / companion resolver).
  - Inner-wall replacement under `only_one_wall_top` gated by `top_fill_replaces_inner_walls` in `modules/core-modules/classic-perimeters/src/lib.rs` and `modules/core-modules/arachne-perimeters/src/lib.rs`.
  - Five-way fill partition preservation test across `sync_perimeter_infill_areas_into_slice` (`crates/slicer-runtime/src/region_partition.rs`).
- Out:
  - Declaring `top_surface_density` or deleting its `("top_surface_density", "100%")` padding row in `crates/slicer-gcode/src/serialize.rs` — owned by open direct ticket [221](../../specs/orca-feature-gap/issues/221-direct-config-and-surface-keys.md) (item `14(a)`). This packet reads `top_surface_density` opportunistically when present, treating absent as `100.0` (canonical default; see D4).
  - `ORCA_CONFIG_PADDING` edits (`crates/slicer-gcode/src/serialize.rs`): none of the 3 P94 keys appears in `ORCA_CONFIG_PADDING` or `ORCA_CONFIG_REJECTED_KEYS`.
  - `Preset.cpp` and `PrintObject::invalidate_state_by_config_options` cache/GUI invalidation entries (no port counterpart).
  - `DEV-101` (`min_width_top_surface` percent-base disagreement between Classic and Arachne, tracked in `docs/DEVIATION_LOG.md`).
  - `validate_extension` enum-domain enforcement (`crates/slicer-config/src/resolution.rs` currently checks only `ConfigValue::String(_)` for `"string" | "enum"` — see D4 Rule 9 deferral).
  - `small_crack_threshold` Pass-1 top/bottom cleanup in `PrintObject::detect_surfaces_type` and Arachne `current_slices_bridges` exclusion (`D-152-TOP-AREA-SOURCE` in `docs/DEVIATION_LOG.md` — see D4 Rule 9 deferral).

## Key Disposition Table

All three keys live in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`), seeded into `ResolvedConfig.extensions` by `seed_registry_defaults` (`crates/slicer-config/src/resolution.rs`), and resolved per region via `RegionMapIR::config_for(&RegionKey)` (`crates/slicer-ir/src/slice_ir.rs`). None has an `ORCA_CONFIG_PADDING` twin in `crates/slicer-gcode/src/serialize.rs`.

| Key | Canonical Type | Wire Type | Default | Bounds | Scope | Decision point(s) | Padding twin | Disposition |
|---|---|---|---|---|---|---|---|---|
| `top_surface_expansion` | `coFloat` | `"float"` | `"0.0"` | `min = Some(0.0)` | `SCOPE_PRINT`, `denied_scopes: &[]`, `vector_scope: None` | Expansion distance `d` & `> 0.0` gate in `expand_top_surfaces` (`PrePass::ShellClassification`); `top_fill_replaces_inner_walls` gate in `classic-perimeters` & `arachne-perimeters` | none | wired |
| `top_surface_expansion_margin` | `coFloat` | `"float"` | `"0.0"` | `min = Some(0.0)`, `max = Some(10.0)` | `SCOPE_PRINT`, `denied_scopes: &[]`, `vector_scope: None` | Wall-clearance inset `-margin` applied to `infill_region` in `expand_top_surfaces` | none | wired |
| `top_surface_expansion_direction` | `coEnum` (`TopSurfaceExpansionDirection`) | `"string"` with `wire_type: Some("enum")`, `values: &["inward_and_outward", "inward", "outward"]` | `"inward_and_outward"` | enum domain (3 values) | `SCOPE_PRINT`, `denied_scopes: &[]`, `vector_scope: None` | Direction filter (`expanded` vs `expanded ∩ outline` vs `expanded \ (outline \ island_top)`) in `expand_top_surfaces` | none | wired |

**Declaration-only keys: 0.** Rule 4 does not fire: these three scalar/enum parameters configure one surface-expansion algorithm inside the existing `PrePass::ShellClassification` seam and gate inner-wall replacement internally within the two existing perimeter modules — no cross-module algorithm selection or new claim holder is introduced (`docs/specs/orca-feature-gap/map.md` Authoring Rule 4 trigger test).

## Depends on

- [`orca-feature-gaps_60_prepass-slice-postprocess-seams`](../orca-feature-gaps_60_prepass-slice-postprocess-seams/packet.spec.md) (`status: implemented`): provides the post-transform `PrePass::ShellClassification` ordering, relocated `classify_unsupported_bridges_in_slices`, and `SliceIR::object_reference_footprint`.
- Soft coordination (not blocking):
  - Ticket [221](../../specs/orca-feature-gap/issues/221-direct-config-and-surface-keys.md) (item `14(a)`, `top_surface_density`): once landed, `top_surface_density == 0` automatically disables both `expand_top_surfaces` and `top_fill_replaces_inner_walls`.
  - Packets [`_43`](../orca-feature-gaps_43_conical-overhang-slice-prepass/packet.spec.md), [`_49`](../orca-feature-gaps_49_elefant-foot-slice-postprocess/packet.spec.md), [`_50`](../orca-feature-gaps_50_polyhole-slice-prepass/packet.spec.md): run ahead of `PrePass::ShellClassification` on `PrePass::SliceTransform`, so expanded top surfaces automatically see transformed slices.
  - Packet [`_45`](../orca-feature-gaps_45_object-level-shell-infill-planning/packet.spec.md) (Half A `ensure_vertical_shell_thickness` / `extra_solid_infills`): touches the same `crates/slicer-runtime/src/slice_postprocess_prepass.rs` file; sequence cleanly to avoid merge conflicts.

## Design notes

### D1. Pass-1 top-surface expansion algorithm (`PrePass::ShellClassification`)

Oracle: `PrintObject::detect_surfaces_type` (`OrcaSlicerDocumented/src/libslic3r/PrintObject.cpp`).

- **Units (`docs/08_coordinate_system.md`):** all public parameters and `polygon_ops` deltas are millimetres (`f32`/`f64`); coordinate scaling uses `slicer_ir::UNITS_PER_MM` / `mm_to_units()` where integer coordinates are touched. Never hardcode `10_000.0`.
- **Gate:** run `expand_top_surfaces` strictly when:
  ```text
  top_expansion_mm > 0.0
      && top_shell_layers > 0
      && top_surface_density_pct > 0.0
      && !top_diff.is_empty()
  ```
  When disabled (including default `top_surface_expansion = 0.0`), return `top_diff` untouched with zero extra Clipper2 calls (byte-identical default).
- **Wall-band width (canonical formula):**
  ```text
  wall_loops_eff = if only_one_wall_top { min(wall_loops, 1) } else { wall_loops }
  wall_band_mm = if wall_loops_eff == 0 {
      0.0
  } else {
      ext_perimeter_width_mm + perimeter_spacing_mm * (wall_loops_eff - 1) as f32
  }
  ```
  - `ext_perimeter_width_mm`: resolved via `slicer_core::algos::prepass_slice::resolve_external_perimeter_width_mm(config)` (auto-sentinel `0.0` → `config.line_width` → `0.4` mm).
  - `perimeter_spacing_mm`: `slicer_core::flow::line_width_to_spacing(inner_wall_width_mm, layer_height_mm)` (where `inner_wall_width_mm` falls back to `ext_perimeter_width_mm` when `inner_wall_line_width` is absent or `0.0`). On `NegativeSpacingError`, log a fatal/structured error or return `Err` (never silently substitute a magic width).
  - `min_top_mm`: resolved `top_surface_line_width` (falling back to `config.line_width` / `0.4` mm). Note canonical code uses `opening_ex(island_top, float(layerm->flow(frTopSolidInfill).scaled_width()))` — passed as the opening **radius**, which eliminates features narrower than `2 * top_solid_infill_width` (matching canonical's inline comment "~2 top-infill lines").
- **Per-island loop** (over `island` in `union_ex(slice_polygons)`):
  1. `infill_region = if wall_band_mm > 0.0 { offset(island, -wall_band_mm, OffsetJoinType::Miter, 0.0) } else { vec![island] }`. (Canonical `offset_ex` uses `Clipper2Lib::JoinType::Miter` default miter limit `2.0`, matching `slicer_core::polygon_ops::offset`.)
  2. `island_top = intersection(&top_diff, &infill_region)` (optionally pre-clipped to `island`'s inflated bbox for performance).
  3. **Minimum real-top guard:** if `opening_ex(&island_top, min_top_mm as f64, OffsetJoinType::Miter, 3.0).is_empty()`, `continue` (never flood a sliver section inward).
  4. **Expand:** `expanded = offset(&island_top, top_expansion_mm, OffsetJoinType::Miter, 0.0)`.
  5. **Direction filter** (when `direction != InwardAndOutward`):
     - Build `outline = union_ex` of each `ex.contour` in `island_top` with `holes: vec![]` (same outer edge, all holes filled).
     - `Inward`: `expanded = intersection(&expanded, &outline)` — keeps only growth into holes left by rising features.
     - `Outward`: `expanded = difference(&expanded, &difference(&outline, &island_top))` — keeps only growth past the outer edge (connecting distinct surfaces separated by gaps/lattices).
  6. **Wall-margin clamp:** `allowed = if margin_mm > 0.0 { offset(&infill_region, -margin_mm, OffsetJoinType::Miter, 0.0) } else { infill_region }`.
  7. Append `intersection(&expanded, &allowed)` to `grown`.
- **Combine:** `new_top = difference(&union(&top_diff, &grown), &bot_diff)`.
  - Original unexpanded `top_diff` is always unioned back in (expansion is strictly monotone except for excluding `bot_diff`).
  - Bottom surfaces are never claimed.
  - Because `new_top` is computed in Pass 1:
    - `update.top_solid_seed = Some(new_top.clone())` and `update.top_solid_fill = Some(new_top)` — so Pass 2 (`discover_horizontal_shells`) projects the expanded top surface downward to depths `1..k_top - 1`, and `internal_solid_fill` (`top_solid_fill − top_solid_seed`) excludes the expanded exposed surface on depth-0 layers.
    - `arachne-perimeters` (`difference_ex(region.top_solid_fill(), region.internal_solid_fill())`) and `classic-perimeters` (`region.top_solid_fill()`) both receive the expanded top automatically.
- **Per-region resolution note:** in `compute_region_updates`, resolve `top_expansion_mm`, `margin_mm`, `direction`, `wall_loops`, `only_one_wall_top`, `top_surface_density_pct`, `inner_wall_width_mm`, `top_surface_width_mm`, and `layer_height_mm` per `pos`/`slice_idx` (or from `region_map.config_for(&key)` for that layer's `RegionKey` — note existing `resolve_shell_counts` / `resolve_opening_params` read `timeline.first()`, so resolving per layer keeps layer-range overrides faithful too!). Also validate `top_surface_expansion_direction` strictly against the 3 canonical strings; reject any unrecognised value with a typed error naming the key (never silently default a bogus string).

### D2. Inner-wall replacement under `only_one_wall_top` (`classic-perimeters` & `arachne-perimeters`)

Oracle: `top_fill_replaces_inner_walls`, `PerimeterGenerator::process_classic`, `PerimeterGenerator::process_arachne`, and `clip_inner_walls_over_top` (`OrcaSlicerDocumented/src/libslic3r/PerimeterGenerator.cpp`).

- **Shared predicate** in `crates/slicer-core/src/algos/top_surface_expansion.rs`:
  ```rust
  pub fn top_fill_replaces_inner_walls(
      top_shell_layers: u32,
      top_surface_density_pct: f64,
      top_surface_expansion_mm: f64,
  ) -> bool {
      top_shell_layers > 0 && top_surface_density_pct > 0.0 && top_surface_expansion_mm > 0.0
  }
  ```
- **When `false` (default `top_surface_expansion == 0.0`):** keep both modules' **existing** `only_one_wall_top` behavior byte-identical (no regressions, preserves `only_one_wall_top_tdd.rs` and `classic_min_width_top_surface_tdd.rs`).
- **When `true` (`only_one_wall_top == true` on a non-topmost region with exposed top area):**
  - **Classic (`modules/core-modules/classic-perimeters/src/lib.rs`):**
    1. Keep the real full region geometry for wall onioning (`i = 0..wall_loops`) instead of splitting and re-onioning `non_top_portion` separately.
    2. Derive `one_wall_top_region = difference(outer_inset_region, non_top_portion)` (using the existing `split_top_surfaces` + `min_width_top_surface` gate result).
    3. For inner wall loops (`depth >= 1`, both contours and holes), classify loop vertices against `one_wall_top_region` (`TopOverlap::{None, Partial, Full}`):
       - `None`: keep loop.
       - `Full`: drop loop; add its wall band (`diff(offset(ccw, +spacing/2), offset(ccw, -spacing/2))`) to `dropped_wall_bands`.
       - `Partial`: measure intersection length of the loop centerline inside `one_wall_top_region`. If `< 2.0 * inner_wall_line_width`, keep the loop and record its band in `one_wall_top_kept_bands`; otherwise drop it and add its band to `dropped_wall_bands`.
    4. Reclaim `one_wall_top_reclaimed = difference(dropped_wall_bands, one_wall_top_region)` (minus any gap-fill area if gap fill runs) into emitted `infill_areas`, and withhold `one_wall_top_kept_bands` from top-fill coverage (matching canonical `process_classic`).
  - **Arachne (`modules/core-modules/arachne-perimeters/src/lib.rs`):**
    1. In `emit_only_one_wall_top_second_pass`, generate `inner_wall_tool_paths` over the **full** `wall_outline` (inside the outer wall) instead of `not_top = difference_ex(wall_outline, &top_expolygons)`.
    2. Run `clip_inner_walls_over_top` from `crates/slicer-core/src/algos/top_surface_expansion.rs`:
       - Expand `top_expolygons` by `+perimeter_width / 2.0` to pull the cut back so rounded bead ends do not overlap the top fill.
       - Classify each inner extrusion line's junctions (`TopOverlap::{None, Partial, Full}`): keep `None`, drop `Full`.
       - For `Partial`, clip the variable-width centerline against the pulled-back top region, stitch pieces sharing endpoints within `SCALED_EPSILON` (handling reversed/closed loops).
       - If `original_len - kept_len < 2.0 * perimeter_width`, keep the original line untouched and add its `offset(centerline, max_width / 2.0)` band to `kept_over_top`; otherwise emit the clipped pieces.
    3. Re-number `inset_idx += 1` before merging, exclude `kept_over_top` from `top_expolygons`, and compute `infill_areas` as `union(top_expolygons, inner_wall_inner_contour)` (matching canonical `process_arachne`).
- **Reading `top_shell_layers`, `top_surface_density`, and `top_surface_expansion` in perimeter modules:**
  - `top_shell_layers`: typed `ResolvedConfig` field (`u32`, default `3`), already present in `ConfigView` (verified in `crates/slicer-ir/src/resolved_config.rs`).
  - `top_surface_expansion`: declared in `HOST_RUNTIME_KEYS`, present in `ConfigView` (use `config.get_float("top_surface_expansion").unwrap_or(0.0)` or `require_float` after confirming all synthetic unit-test `ConfigView` builders — see Implementation Plan Step 3!).
  - `top_surface_density`: NOT yet declared (owned by open ticket `221` item `14(a)`); read `config.get("top_surface_density")` converting `Percent`/`Float` and treating absent as `100.0` until `221` lands.

### D3. Fill partition invariant (`region_partition.rs`)

Because `expand_top_surfaces` stays inside `infill_region` (and `margin`) and the `only_one_wall_top` replacement path widens `PerimeterIR.infill_areas` with the reclaimed inner-wall band, `sync_perimeter_infill_areas_into_slice` (`crates/slicer-runtime/src/region_partition.rs`) computes `top = (top_solid_fill ∩ W) − (bridge ∪ bottom)` without dropping expanded top area or violating the five-way disjointness invariant (`bridge_areas`, `bottom_solid_fill`, `top_solid_fill`, `internal_solid_fill`, `sparse_infill_area`). AC-8 verifies this explicitly end-to-end.

### D4. Canonical divergences / deferrals (Rule 9)

These are drafted as unnumbered deferral candidates in the ticket 231 closure reply for the orchestrator to assign issue IDs (no new issue files are created here):

1. **`validate_extension` enum-domain enforcement gap.** Verified in `crates/slicer-config/src/resolution.rs` (`validate_extension`, arm `"string" | "enum"`): the config validator currently verifies only `ConfigValue::String(_)` and does **not** check `entry.values`. Packet 73 validates `top_surface_expansion_direction` strictly inside the expansion parser (rejecting unknown strings with a typed error naming the key). A follow-up ticket should enforce `entry.values` centrally in `validate_extension`.
2. **`small_crack_threshold` Pass-1 cleanup & `D-152-TOP-AREA-SOURCE` bridge exclusion.** Canonical `PrintObject::detect_surfaces_type` runs `small_crack_threshold` cleanup before top-surface expansion, and `PerimeterGenerator::process_arachne` subtracts `current_slices_bridges` from `top_expolygons` before `only_one_wall_top` wall clipping. PnP's `PrePass::ShellClassification` has no `small_crack_threshold` pass, and `arachne-perimeters` still skips bridge exclusion (existing `D-152-TOP-AREA-SOURCE` in `docs/DEVIATION_LOG.md`). Any delta uncovered by the Rule 8 differential on bridge-adjacent ledges or thin cracks belongs in a follow-up ticket.
3. **`top_surface_density` `0%` gating coordination (already filed: ticket [221](../../specs/orca-feature-gap/issues/221-direct-config-and-surface-keys.md)).** Not a new deferral. Ticket `221` (item `14(a)`) owns declaring `top_surface_density` and deleting its `("top_surface_density", "100%")` row from `ORCA_CONFIG_PADDING`. Until `221` lands, absent `top_surface_density` defaults to `100.0` in both `PrePass::ShellClassification` and the perimeter modules.
4. **`Preset.cpp` / `PrintObject::invalidate_state_by_config_options` (out of scope, Rule 3).** GUI/cache invalidation only; no slicing-pipeline decision point in PnP.

## OrcaSlicer references

Oracle: `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` (cite file + function name only, never line numbers).

- `src/libslic3r/PrintConfig.hpp` (`TopSurfaceExpansionDirection`, `PrintRegionConfig`): confirms enum values and that all three keys belong to `PrintRegionConfig` with `top_surface_expansion` as `ConfigOptionFloat`.
- `src/libslic3r/PrintConfig.cpp` (`PrintConfigDef::init_fff_params`, `s_keys_map_TopSurfaceExpansionDirection`): defaults, units, `min`/`max` bounds, and enum string spellings (`inward_and_outward`, `inward`, `outward`).
- `src/libslic3r/PrintObject.cpp` (`PrintObject::detect_surfaces_type`): complete top-surface expansion algorithm (guards, `wall_band`, `infill_region`, `min_top` opening, miter offset, `outline`-based direction filtering, `margin` clamp, union with original + subtract `bottom`).
- `src/libslic3r/PerimeterGenerator.cpp` (`top_fill_replaces_inner_walls`, `PerimeterGenerator::process_classic`, `PerimeterGenerator::process_arachne`, `classify_over_top`, `clip_inner_walls_over_top`): inner-wall replacement gating, `2 * perimeter_width` grazing tolerance, bead-end `perimeter_width / 2` pull-back, closed-loop stitching, and `kept_over_top` / `one_wall_top_reclaimed` accounting.
- `src/libslic3r/PrintObject.cpp` (`PrintObject::invalidate_state_by_config_options`) & `src/libslic3r/Preset.cpp`: cache/preset plumbing only (out of scope).
- `tests/fff_print/test_perimeters.cpp`: `step_with_ledge` synthetic geometry and canonical assertions for `top_shell_layers = 0`, `top_surface_density = 0%`, and `only_one_wall_top` with `top_surface_expansion = 0.0` vs `2.0`.

## Acceptance criteria

All tests follow `docs/22_test_quality.md`: independent hand-derived oracles, non-empty population assertions before loops, negative controls, zero self-referential oracles, zero source-grep-only ACs, and non-zero pass-count verification.

- **AC-1** `HOST_RUNTIME_KEYS` declares `top_surface_expansion` (`"float"`, `"0.0"`, `min = Some(0.0)`), `top_surface_expansion_margin` (`"float"`, `"0.0"`, `min = Some(0.0)`, `max = Some(10.0)`), and `top_surface_expansion_direction` (`"string"`, `wire_type = Some("enum")`, `values = &["inward_and_outward", "inward", "outward"]`, `"inward_and_outward"`), all `SCOPE_PRINT`, `denied_scopes: &[]`, `VectorScope::None`, `omit_from_config_block: false`, with zero `ModuleDefaultForHostKey` warnings and zero `ORCA_CONFIG_PADDING` / `ORCA_CONFIG_REJECTED_KEYS` collisions. `RegionMapIR` postcard layout is unchanged. | `cargo test -p slicer-config --test registry_assembly_tdd -- top_surface_expansion 2>&1 | tee target/test-output.log`
- **AC-2** Disabled default invariance: with `top_surface_expansion = 0.0` (default), `expand_top_surfaces` returns the input unchanged and a full slice of `resources/calicat.stl` produces byte-identical G-code (excluding unchanged `CONFIG_BLOCK` new live keys — verified separately against explicit `0.0` vs unset). | `cargo test -p slicer-core --test algo_top_surface_expansion_tdd disabled_is_identity 2>&1 | tee target/test-output.log`
- **AC-3** Monotone expansion & wall-band clamp (hand-derived analytic oracle): on a 60 × 60 mm island with a concentric 20 × 20 mm exposed top annulus surrounding a 10 × 10 mm hole (wall band `W = 0.4 + 0.4 * 2 = 1.2` mm, `min_top = 0.4` mm), `top_surface_expansion = 2.0`, `margin = 0.0`, `direction = inward_and_outward` fills the 10 × 10 mm hole (area `= 100.0` mm² added inward) and expands outward by exactly `2.0` mm on each side (to `24 × 24` mm, bounded by `infill_region`), while subtracting any `bottom` mask verbatim. | `cargo test -p slicer-core --test algo_top_surface_expansion_tdd inward_and_outward_hand_derived_area 2>&1 | tee target/test-output.log`
- **AC-4** Direction selectivity on the same annulus fixture: `inward` adds area strictly inside the 10 × 10 mm hole and `0.0` mm² outside the 20 × 20 mm outer edge; `outward` adds area strictly outside the 20 × 20 mm outer edge and `0.0` mm² inside the 10 × 10 mm hole; `inward_and_outward` equals `union(inward, outward)`. | `cargo test -p slicer-core --test algo_top_surface_expansion_tdd direction_modes_partition_growth 2>&1 | tee target/test-output.log`
- **AC-5** Wall-margin clamp & `min_top` sliver guard: with `margin = 0.5` mm, no expanded polygon vertex lies closer than `wall_band + 0.5` mm (within 1 internal unit) to the island boundary; with `margin = 10.0` mm, grown area is `0.0` mm² (original top preserved); on a narrow exposed top strip of width `0.5` mm `< 2 * 0.4` mm (`min_top = 0.4` mm), `expand_top_surfaces` skips the island and returns the input unchanged. | `cargo test -p slicer-core --test algo_top_surface_expansion_tdd margin_and_min_top_guard 2>&1 | tee target/test-output.log`
- **AC-6** `PrePass::ShellClassification` integration & Pass-2 propagation: on a `step_with_ledge`-style stepped-top solid (60 × 60 × 5 mm base, 54 × 54 column to `z = 10` mm, `layer_height = 0.2` mm, `wall_loops = 3`, `top_shell_layers = 3`), `top_surface_expansion = 2.0` increases `top_solid_fill` area on the `z = 5.0` mm ledge layer vs `0.0` while keeping `internal_solid_fill` excluded from the expanded exposed top, propagates the expanded shadow into the lower top-shell layers (`z = 4.8`, `4.6` mm), and respects per-object overrides via `ConfigScope::Object` (`object A = 2.0`, `object B = 0.0` leaves B unchanged). | `cargo test -p slicer-runtime --test executor -- top_surface_expansion_shell_classification 2>&1 | tee target/test-output.log`
- **AC-7** Inner-wall replacement in **both** `classic-perimeters` and `arachne-perimeters` (ported from `OrcaSlicerDocumented/tests/fff_print/test_perimeters.cpp`): on the `step_with_ledge` fixture with `wall_loops = 3`, `min_width_top_surface = 0.0`, `top_shell_layers = 3`, ledge perimeter length satisfies `one_wall(expansion=2.0) < one_wall(expansion=0.0) < plain(only_one_wall_top=false)`, and a short grazing wall (`< 2 * perimeter_width` over top) is retained and withheld from the top-fill coverage. | `cargo test -p classic-perimeters --test top_surface_expansion_tdd && cargo test -p arachne-perimeters --test top_surface_expansion_tdd 2>&1 | tee target/test-output.log`
- **AC-8** Five-way fill partition invariant & WASM/native parity: after `sync_perimeter_infill_areas_into_slice` on the `step_with_ledge` fixture with `only_one_wall_top = true` and `top_surface_expansion = 2.0`, all five buckets (`bridge_areas`, `bottom_solid_fill`, `top_solid_fill`, `internal_solid_fill`, `sparse_infill_area`) remain pairwise disjoint with non-empty expanded `top_solid_fill`, and WASM and native dispatch produce identical results. | `cargo test -p slicer-runtime --test executor -- top_surface_expansion_partition_invariant && cargo test -p slicer-runtime --test contract -- native_dispatch_parity_seam_tdd 2>&1 | tee target/test-output.log`
- **AC-9** Ungated kernel & guest freshness: bare `cargo test -p slicer-core --test algo_top_surface_expansion_tdd` passes non-zero tests without `--features host-algos`, and `cargo xtask build-guests --check` exits `0`.
- **AC-N1** Guard gates (zero top fill): `top_shell_layers = 0` with `top_surface_expansion = 2.0` produces zero expansion and disables `top_fill_replaces_inner_walls`; `top_surface_density = 0.0` (exercised directly on `expand_top_surfaces` and `top_fill_replaces_inner_walls` until ticket `221` declares the key) likewise produces zero expansion and returns `false`. | `cargo test -p slicer-core --test algo_top_surface_expansion_tdd zero_top_fill_guards 2>&1 | tee target/test-output.log`
- **AC-N2** Bounds & enum rejection: `top_surface_expansion = -0.1`, `top_surface_expansion_margin = -0.1`, `top_surface_expansion_margin = 10.1` are rejected by `resolve_scope_stack` / config bounds; unknown `top_surface_expansion_direction = "sideways"` fails with a typed error naming the key rather than silently defaulting. | `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd::p94_top_surface_expansion_bounds && cargo test -p slicer-core --test algo_top_surface_expansion_tdd unknown_direction_rejected 2>&1 | tee target/test-output.log`
- **AC-N3** Negative control — disjoint island isolation: two separate 20 × 20 mm islands separated by a 1.0 mm gap, where island A has an exposed top surface and island B does not, expand island A **zero** distance into island B even when `top_surface_expansion = 5.0`. | `cargo test -p slicer-core --test algo_top_surface_expansion_tdd distinct_islands_never_bleed 2>&1 | tee target/test-output.log`
- **AC-N4** Negative control — bottom protection: a thin 1-layer membrane where `bottom` covers part of the expansion target never gains that `bottom` area inside `new_top`. | `cargo test -p slicer-core --test algo_top_surface_expansion_tdd bottom_surface_never_claimed 2>&1 | tee target/test-output.log`

## Verification

Run every `cargo test` with `mkdir -p target && <cmd>` and verify non-zero passes (`rg 'test result: ok\. [1-9]' target/test-output.log`).

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-fmt`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality`
- `cargo xtask gen-config-docs --check`
- `cargo xtask build-guests --check` (exit code `0`)
- `cargo test -p slicer-core --test algo_top_surface_expansion_tdd 2>&1 | tee target/test-output.log` (bare `-p slicer-core`, proving the kernel is ungated)
- `cargo test -p slicer-config --test registry_assembly_tdd -- top_surface_expansion 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd::p94_top_surface_expansion_bounds 2>&1 | tee target/test-output.log`
- `cargo test -p classic-perimeters --test top_surface_expansion_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p arachne-perimeters --test top_surface_expansion_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test executor -- top_surface_expansion 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test contract -- only_one_wall_top_tdd native_dispatch_parity_seam_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test e2e -- slice_end_to_end 2>&1 | tee target/test-output.log`
- Closure gate (only after narrow commands pass): `cargo xtask test --summary --workspace`

## Docs impact

- `docs/15_config_keys_reference.md`: regenerate via `cargo xtask gen-config-docs` (and verify `cargo xtask gen-config-docs --check`).
- `docs/DEVIATION_LOG.md`: cross-reference `DEV-101` / `D-152-TOP-AREA-SOURCE` if touched during implementation; record any newly uncovered Rule 9 divergence with a freshly re-derived `DEV-###` ID.
- `docs/specs/orca-feature-gap/issues/165-asset-post-snapshot-upstream-additions.md`: mark rows #87–#89 covered by packet `73` at implementation closure.

## Open questions

None blocking authoring. At `/swarm` closure, run the Rule 8 live differential against `C:\Program Files\OrcaSlicer\orca-slicer.exe` (see `implementation-plan.md`).
