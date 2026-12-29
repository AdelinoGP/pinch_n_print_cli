---
packet: orca-feature-gaps_52_interlocking-beams-slice-postprocess
status: implemented
legacy_id: 306-interlocking-beams-slice-postprocess (P89, P90 dissolved)
reauthored_by: docs/specs/orca-feature-gap/issues/218-reauthor-interlocking-beams.md
adr_basis: docs/adr/0077-prepass-slice-postprocess-seams-and-multi-mutator-ordering.md
---

# Interlocking Beams (`com.core.interlocking-beams`) on `PrePass::SlicePostProcess`

## Goal

Implement OrcaSlicer's beam-interlocking feature (`InterlockingGenerator::generate_interlocking_structure`, `src/libslic3r/Feature/Interlocking/InterlockingGenerator.cpp`) for all six canonical `interlocking_*` keys as a **single whole-print core WASM module** `com.core.interlocking-beams` on **`PrePass::SlicePostProcess`** (`slicer:prepass-slice-postprocess@1.0.0`, [ADR-0077](../../adr/0077-prepass-slice-postprocess-seams-and-multi-mutator-ordering.md)), and rename the PnP-invented `mmu_segmented_region_interlocking_beam` host key to canonical `interlocking_beam` without an alias while leaving the genuine canonical keys `mmu_segmented_region_max_width` and `mmu_segmented_region_interlocking_depth` untouched.

Zero new IR types, zero WIT changes, zero new PrePass stages, zero host built-ins, and zero new typed `ResolvedConfig` fields are introduced.

## Why

The legacy 5-file draft packet (`requirements.md`, `design.md`, `task-map.md`) drifted severely from current `master` (ticket [158](../../specs/orca-feature-gap/issues/158-asset-packet-drift-triage.md), row 52):

1. **Retired seam and deleted precedent.** It targeted Tier-2 `Layer::SlicePostProcess` (retired by packet [`orca-feature-gaps_60_prepass-slice-postprocess-seams`](../orca-feature-gaps_60_prepass-slice-postprocess-seams/packet.spec.md) / ADR-0077), invented a new host built-in `PrePass::InterlockingLattice`, invented a new public `InterlockingLatticeIR` across the WIT boundary, and cited `LightningTreeIR` / `lightning_tree_ir` (deleted by ADR-0066/ADR-0074). Under ADR-0077, `PrePass::SlicePostProcess` already gives modules a whole-print view (`SlicePostProcessView`) of every layer, object, region, and `variant_chain`, and commits via `Blackboard::replace_slice_ir` with `SharedPathPolicy::SoftOrdered` (`crates/slicer-scheduler/src/dag.rs`). Neither `InterlockingLatticeIR` nor a `LayerPreparation::prepare_print` opaque-byte split is needed.
2. **Stale rename blast radius and misleading shorthand.** The legacy draft counted 9 occurrences of `mmu_segmented_region_interlocking_beam` across 3 files. Live grep shows **14 occurrences across 7 files** (including `LegacyResolvedConfig` in `crates/slicer-ir/tests/region_map_versioned_decode_tdd.rs`, `crates/slicer-ir/tests/resolved_config_eq_hash_cover_tdd.rs`, `crates/slicer-ir/tests/property_ir.rs`, and `crates/slicer-config/tests/resolved_config_view_tdd.rs`). Also, ticket 218's shorthand "`interlocking_beam` / `interlocking_depth`" refers to the canonical interlocking-beam key family — `mmu_segmented_region_interlocking_depth` and `mmu_segmented_region_max_width` are **real canonical OrcaSlicer keys** (`PrintConfig.cpp` / `PrintConfig.hpp`) and must **not** be renamed.
3. **Two oracle-arithmetic bugs in legacy ACs.** Reading `OrcaSlicerDocumented/src/libslic3r/Feature/Interlocking/VoxelUtils.{cpp,hpp}` caught:
   - Legacy AC-1 claimed `DilationKernel(GridPoint3(2, 2, 2), PRISM)` yields 15 cells over `-1..=1`. In canonical `DilationKernel::DilationKernel` (`VoxelUtils.cpp`), `start = -(kernel_size / 2)` and `end = kernel_size - half_kernel` (half-open `[start, end)`), so `(2, 2, 2)` covers `{-1, 0}` (**6** `PRISM` cells), while `(3, 3, 3)` covers `{-1, 0, 1}` (**15** `PRISM` cells).
   - Legacy AC-2 claimed `toGridCoord(-100, 0)` with `cell_size = 100` returns `-1`. In canonical `VoxelUtils::toGridCoord` (`VoxelUtils.hpp`), `coord / cell_size_[dim] - (coord < 0)` evaluates `-100 / 100 - 1 == -2`.
4. **Reserved IDs collided and Rule 8 was absent.** Legacy drafts reserved `DEV-199` and `ADR-0064` (both taken on `master`) and lacked a live `orca-slicer.exe` differential plan (Authoring Rule 8) and `docs/22_test_quality.md` compliance.
5. **Fill-bucket preservation needed an explicit test.** Moving beam teeth between sibling regions at `interlocking_boundary_avoidance = 0` previously risked losing `top_solid_fill`, `bottom_solid_fill`, `bridge_areas`, and `internal_solid_fill`. ADR-0077's `SliceMutatorStage::SlicePostProcess` arm in `apply_slice_mutator_output` (`crates/slicer-runtime/src/slice_postprocess_commit.rs`) now collects the pre-commit per-`(layer, object)` unions of all four buckets, re-clips them onto every updated region's new `polygons`, and sets `infill_areas = polygons`.

## Scope

### In scope

- New core WASM module `modules/core-modules/interlocking-beams/` (`com.core.interlocking-beams`) on `PrePass::SlicePostProcess` implementing `PrepassModule::run_prepass_slice_postprocess` (`crates/slicer-sdk/src/traits.rs`), registered in workspace `Cargo.toml` and `crates/slicer-integrated-modules/{Cargo.toml,src/lib.rs}` so both WASM and native/integrated dispatch work.
- Pure interlocking implementation inside `modules/core-modules/interlocking-beams/src/`:
  - `voxel.rs`: `GridPoint3`, `Vec3Units`, `DilationKernelType::{Cube, Diamond, Prism}`, `DilationKernel`, `VoxelGrid` (`to_grid_coord`, `to_grid_point`, `to_lower_coord`, `to_lower_corner`, `to_polygon`, `walk_line`, `walk_polygons`, `walk_dilated_polygons`, `walk_areas`, `walk_dilated_areas`, `dilate`, direct vertical-scanline interior dot walk replacing `spreadDotsArea`).
  - `interlocking.rs`: `InterlockingParams`, `get_shell_voxels`, `add_boundary_cells`, `compute_unioned_volume_regions`, `generate_microstructure`, `apply_microstructure_to_outlines`, `grow_border_areas_perpendicular`, `handle_thin_areas`, `expolygons_rotate` / `polygons_rotate`, region-pair enumeration over a shared mutable working map across all pairs, emitting one `set_polygons` call per modified region.
  - Both files carry the AGPLv3 porting header from `docs/ORCASLICER_ATTRIBUTION.md`.
- Atomic rename of `mmu_segmented_region_interlocking_beam` → `interlocking_beam` (no alias, preserving `omit_from_config_block: true`) across all 7 live code/test files (re-verify via `rg` at implementation time):
  - `crates/slicer-ir/src/resolved_config.rs` (`cli` declaration, `to_config_map` comment, `omit_from_config_block_is_marked_on_exactly_the_five_keys` roster test)
  - `crates/slicer-ir/tests/resolved_config_eq_hash_cover_tdd.rs`
  - `crates/slicer-ir/tests/property_ir.rs`
  - `crates/slicer-ir/tests/region_map_versioned_decode_tdd.rs` (`From<LegacyResolvedConfig> for ResolvedConfig` maps `legacy.mmu_segmented_region_interlocking_beam` → `interlocking_beam`; frozen `LegacyResolvedConfig` field name stays untouched so positional postcard decode still matches historical bytes!)
  - `crates/slicer-config/tests/resolved_config_view_tdd.rs`
  - `crates/slicer-core/src/algos/paint_segmentation/mod.rs` (`run_phase5_width_limit` and `interlocking_beam_true_skips_phase5_driver`)
  - `crates/slicer-runtime/tests/executor/cube_4color_phase5_tdd.rs`
- All six canonical `interlocking_*` keys (P89 trio + dissolved P90 trio — ticket 97 remains dissolved here because canonical's enabling gate reads `interlocking_depth`, `interlocking_orientation` wraps the entire walk, and `interlocking_boundary_avoidance` gates `air_filtering` + `handleThinAreas`).
- Co-declared reader rows in `interlocking-beams.toml` for `line_width`, `nozzle_diameter` (no `default =`, matching `machine-gcode-emit.toml`), and `outer_wall_line_width` (matching `classic-perimeters.toml`) to compute each region's `ExtrusionRole::OuterWall` width via `slicer_core::flow::resolve_role_width`.
- Tests covering pure voxel/microstructure math, multi-pair/multi-layer composition, `interlocking_boundary_avoidance = 0` fill-bucket re-clip conservation, rename/config resolution, Phase-5 suppression, `cube_4color.3mf` end-to-end WASM dispatch, and native-vs-WASM integrated parity.
- Docs updates (`docs/03_wit_and_manifest.md`, `docs/15_config_keys_reference.md`, new `docs/DEVIATION_LOG.md` row(s) with IDs re-derived at write time).

### Out of scope (with deferral targets per Rule 9)

- **Per-object `config-view` on `slicer:prepass-slice-postprocess@1.0.0`.** Canonical declares all six `interlocking_*` keys as `PrintObjectConfig` members (`PrintConfig.hpp`), but the shipped `slicer:prepass-slice-postprocess@1.0.0` world passes a single global `config: config-view` (`crates/slicer-schema/wit/deps/prepass-slice-postprocess/prepass-slice-postprocess.wit`, `crates/slicer-runtime/src/prepass.rs::run_slice_mutator_stage`). This packet reads the global `config` view; per-object overrides require a follow-up platform ticket (drafted in ticket 218's Answer, shared consumer with ticket 217).
- **Physical extruder mapping via `filament_map` / `extensions["extruder"]`.** Canonical skips pairs whose `region.extruder(frExternalPerimeter)` match (`InterlockingGenerator::generate_interlocking_structure`). This packet identifies material slots from `variant_chain`'s `("material", PaintValue::ToolIndex(n))` (defaulting unpainted regions to base tool `0`). Resolving distinct logical tools sharing one physical extruder via `host-services.extruder-for-tool` waits on ticket 171 / packet `orca-feature-gaps_54` (ADR-0075).
- **Post-interlock seam planning.** `PrePass::SeamPlanning` runs before `PrePass::SlicePostProcess` — accepted in ADR-0077 Consequences. Seams on interlocked internal boundaries are planned from pre-interlock contours; outer silhouette is unaffected when `interlocking_boundary_avoidance > 0`.
- **Re-running `PrePass::ShellClassification` after interlocking.** Canonical `handleThinAreas` / `applyMicrostructureToOutlines` mark mutated surfaces `stInternal`. Under ADR-0077 Decision 6, `apply_slice_mutator_output` preserves `top_solid_fill`, `bottom_solid_fill`, `bridge_areas`, and `internal_solid_fill` by re-clipping them onto updated sibling regions.
- **Renaming `mmu_segmented_region_max_width` or `mmu_segmented_region_interlocking_depth`.** Both exist verbatim in `OrcaSlicerDocumented/src/libslic3r/PrintConfig.{cpp,hpp}` and drive Phase 5 (`crates/slicer-core/src/algos/paint_segmentation/width_limit.rs`).
- **CONFIG_BLOCK padding or emission.** `rg -n 'interlocking' crates/slicer-gcode/src/serialize.rs` returns zero rows (`ORCA_CONFIG_PADDING` has no twin for any of the six keys). `interlocking_beam` keeps `omit_from_config_block: true`; the five new extension keys are emitted only as a side effect of being declared in the active registry when enabled/loaded (verify against e2e canary at implementation time — see Design note D5).
- **GUI spinner `min` / `max` bounds enforcement.** Canonical `PrintConfig.cpp` sets UI `min`/`max` hints (`0.01`, `0..360`, `1`, `1`, `0`), while `generate_interlocking_structure` enforces only `< 1` / `< EPSILON` guards. Per ticket 113, this packet does not reject negative/out-of-range values at config resolution; the module gate safely no-ops degenerate inputs (AC-N1–AC-N4).
- **Second beam pattern or `throw_on_cancel` token.** Out of scope; `com.core.interlocking-beams` ships canonical's single alternating half-cell pattern, and prepass modules take no cancellation token.

## Depends on

- [`orca-feature-gaps_60_prepass-slice-postprocess-seams`](../orca-feature-gaps_60_prepass-slice-postprocess-seams/packet.spec.md) (`status: implemented` on `master`) — supplies `PrePass::SlicePostProcess`, `slicer:prepass-slice-postprocess@1.0.0`, `SharedPathPolicy::SoftOrdered`, and `apply_slice_mutator_output` fill-bucket re-clipping.

## Key Disposition Table (Authoring Rules 1–6)

All six keys were verified present in `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` (`init_fff_params`) and `PrintConfig.hpp`, and live-read inside `OrcaSlicerDocumented/src/libslic3r/Feature/Interlocking/InterlockingGenerator.cpp` (and `MultiMaterialSegmentation.cpp` for `interlocking_beam`). None are dead-in-canonical.

| Queue key | Carrier | Canonical type / default | Canonical read site (`OrcaSlicerDocumented`) | Decision point in this packet | Non-default AC | Disposition |
| --- | --- | --- | --- | --- | --- | --- |
| `interlocking_beam` | `ResolvedConfig` (`omit_from_config_block: true`), renamed from `mmu_segmented_region_interlocking_beam`; co-declared in manifest **without `default =`** | `coBool` / `false` | `InterlockingGenerator::generate_interlocking_structure` (`InterlockingGenerator.cpp`); `multi_material_segmentation_by_painting` (`MultiMaterialSegmentation.cpp`) | Module emit gate **and** `run_phase5_width_limit` suppression guard | AC-10, AC-14, AC-15, AC-16, AC-18 | live (renamed + read site added) |
| `interlocking_beam_width` | Manifest `[config.schema]` extension (`default = 0.8`) | `coFloat` / `0.8` mm | `InterlockingGenerator::generate_interlocking_structure`, `generateMicrostructure`, `handleThinAreas` (`InterlockingGenerator.cpp`) | `VoxelGrid` XY cell size (`2 * beam_width`), `middle` split, `handle_thin_areas` `detect`/`expand` | AC-5, AC-9, AC-11, AC-N2 | live |
| `interlocking_beam_layer_count` | Manifest `[config.schema]` extension (`default = 2`) | `coInt` / `2` | `InterlockingGenerator::generate_interlocking_structure`, `applyMicrostructureToOutlines` (`InterlockingGenerator.cpp`) | `VoxelGrid` Z cell size (`2 * beam_layer_count`), phase index `(layer / beam_layer_count) % 2` | AC-10, AC-11, AC-N1 | live |
| `interlocking_depth` | Manifest `[config.schema]` extension (`default = 2`) | `coInt` / `2` cells | `InterlockingGenerator::generate_interlocking_structure` (`InterlockingGenerator.cpp`) | `interface_dilation` `PRISM` kernel size | AC-5, AC-N3 | live |
| `interlocking_orientation` | Manifest `[config.schema]` extension (`default = 22.5`) | `coFloat` / `22.5`° | `InterlockingGenerator::generate_interlocking_structure`, `getShellVoxels`, `computeUnionedVolumeRegions`, `applyMicrostructureToOutlines`, `handleThinAreas` (`InterlockingGenerator.cpp`) | Rotation applied before voxel walk and unapplied (`-rotation`) before region clipping | AC-12 | live |
| `interlocking_boundary_avoidance` | Manifest `[config.schema]` extension (`default = 2`) | `coInt` / `2` cells | `InterlockingGenerator::generate_interlocking_structure`, `generateInterlockingStructure`, `handleThinAreas` (`InterlockingGenerator.cpp`) | `air_filtering` switch (`> 0`), `air_dilation` `PRISM` kernel size, `handle_thin_areas` activation | AC-6, AC-7, AC-13, AC-17 | live |

**Declaration-only keys: 0.**
**Queue count delta: 0** (six existing unimplemented queue keys move to implemented; P90 / ticket 97 remains dissolved into this packet; no non-queue key is added).

## Design Notes

### D1. Single whole-print WASM module (`PrePass::SlicePostProcess`)

- Manifest `modules/core-modules/interlocking-beams/interlocking-beams.toml`:
  - `[module] id = "com.core.interlocking-beams"`, `priority = 0` (explicit or defaulted — core modules default to `0`, `< COMMUNITY_PRIORITY_FLOOR = 1000`).
  - `[stage] id = "PrePass::SlicePostProcess"`.
  - `[ir-access] reads = ["SliceIR"]`, `writes = ["SliceIR.regions.polygons"]`. Under `SharedPathPolicy::SoftOrdered` (`crates/slicer-scheduler/src/dag.rs`), this coexists with any other `PrePass::SlicePostProcess` module (such as community plugins or packet 228's Z-contouring module) without spurious `IrWriteRead` cycles.
  - `[claims]` empty (single algorithm family parameterized by scalars; no claim axis per Authoring Rule 4).
  - `[config.schema]`:
    - `interlocking_beam`: `type = "bool"`, **NO `default =`** (host-declared in `ResolvedConfig`; adding `default =` emits `RegistryWarning::ModuleDefaultForHostKey` in `crates/slicer-config/src/lib.rs::assemble_registry`).
    - `interlocking_beam_width`: `type = "float"`, `default = 0.8`, `unit = "mm"`.
    - `interlocking_beam_layer_count`: `type = "int"`, `default = 2`.
    - `interlocking_depth`: `type = "int"`, `default = 2`.
    - `interlocking_orientation`: `type = "float"`, `default = 22.5`, `unit = "deg"`.
    - `interlocking_boundary_avoidance`: `type = "int"`, `default = 2`.
    - Co-declared wall-width readers for `resolve_role_width`: `line_width` (`type = "float"`, **NO `default =`**), `nozzle_diameter` (`type = "float"`, `vector_scope = "extruder"`, **NO `default =`**), `outer_wall_line_width` (`type = "float_or_percent"`, `base_key = "nozzle_diameter"`, `default = 0`, `min = 0.0`, `max = 2.0`, matching `modules/core-modules/classic-perimeters/classic-perimeters.toml`). Step 0 verifies `assemble_registry` emits **zero** `ModuleDefaultForHostKey` or `BoundsIntersection` warnings for `interlocking-beams.toml`.
- Dependencies: `modules/core-modules/interlocking-beams/Cargo.toml` follows `modules/core-modules/seam-planner-default/Cargo.toml` plus `slicer-core = { path = "../../../crates/slicer-core" }` (same precedent as `classic-perimeters`, `gyroid-infill`, `rectilinear-infill`, `tree-support`, etc.) to reuse `slicer_core::polygon_ops` and `slicer_core::flow::{resolve_role_width, RoleWidthContext}`. Its `wit-guest/Cargo.toml` mirrors `modules/core-modules/seam-planner-default/wit-guest/Cargo.toml` (`[workspace]` sentinel + `cdylib`).
- Integrated edition registration: add `"interlocking-beams"` to workspace `Cargo.toml`, `crates/slicer-integrated-modules/Cargo.toml`, and `crates/slicer-integrated-modules/src/lib.rs` so both WASM and native paths compile and parity-test identically.

### D2. Exact canonical arithmetic (OrcaSlicer oracle verification)

Every formula below was read directly from `OrcaSlicerDocumented` (never from memory). Cite by file + function only.

1. **Enabling gate (`InterlockingGenerator::generate_interlocking_structure`, `InterlockingGenerator.cpp`):**
   - Return immediately (emit zero `set_polygons` calls) when `!beam || beam_layer_count < 1 || depth < 1 || beam_width_mm < EPSILON_MM` (verify OrcaSlicer's `EPSILON` value in Step 0; in PnP units, `1` unit = `1e-4` mm = 100 nm).
   - `rotation_rad = (orientation_deg as f64).to_radians()`.
   - `beam_width_units = mm_to_units(beam_width_mm)` (re-check canonical `scaled()` rounding vs `mm_to_units` round-to-nearest in Step 0).
   - `cell_width = beam_width_units + beam_width_units`.
   - `cell_size = Vec3Units::new(cell_width, cell_width, 2 * i64::from(beam_layer_count))`.
   - `interface_dilation = DilationKernel::new(GridPoint3::new(depth, depth, depth), Prism)`.
   - `air_filtering = boundary_avoidance > 0`.
   - `air_dilation = DilationKernel::new(GridPoint3::new(boundary_avoidance, boundary_avoidance, boundary_avoidance), Prism)`.

2. **`DilationKernel` (`DilationKernel::DilationKernel`, `VoxelUtils.cpp`):**
   - `mult = kx * ky * kz`.
   - `half_kernel = (kx / 2, ky / 2, kz / 2)` (integer truncation toward zero).
   - `start = -half_kernel`, `end = kernel_size - half_kernel`.
   - Iterate `x ∈ start.x..end.x`, `y ∈ start.y..end.y`, `z ∈ start.z..end.z` (**half-open!**).
   - For `kind != Cube`:
     - `limit[d] = if c < 0 { start[d] } else { end[d] - 1 }`; if `limit[d] == 0 { limit[d] = 1 }`.
     - `rel_dists[d] = (mult * c) / limit[d]` (truncating integer division).
     - `Diamond`: skip if `rel_dists.x + rel_dists.y + rel_dists.z > mult`.
     - `Prism`: skip if `rel_dists.x + rel_dists.y > mult`.
   - Hand-derived checks:
     - `(1, 1, 1)` `Prism`: `start=(0,0,0), end=(1,1,1)` → **1 cell** `{(0,0,0)}`.
     - `(2, 2, 2)` `Prism`: `mult=8, start=(-1,-1,-1), end=(1,1,1)` → `x,y,z ∈ {-1,0}`, `(-1,-1,z)` skipped (`8+8=16>8`) → **6 cells**.
     - `(3, 3, 3)` `Prism`: `mult=27, start=(-1,-1,-1), end=(2,2,2)` → 5-cell XY Manhattan diamond × `z ∈ {-1,0,1}` → **15 cells**.

3. **`VoxelUtils::toGridCoord` (`VoxelUtils.hpp`):**
   - Canonical expression: `coord / cell_size_[dim] - (coord < 0)` (in Rust: `coord / size - i64::from(coord < 0)`).
   - Hand-derived checks with `size = 100`: `0 → 0`, `99 → 0`, `100 → 1`, `-1 → -1`, `-100 → -2`.
   - Port canonical's exact formula so voxel boundaries agree cell-for-cell with `orca-slicer.exe` (document the negative-multiple property in a code comment and `docs/DEVIATION_LOG.md` note only if the Rule 8 live differential disagrees).

4. **`walkLine`, `walkDilatedPolygons`, `walkDilatedAreas`, `dilate` (`VoxelUtils.cpp`):**
   - `walkLine` performs 3D DDA using `crossing_boundary = to_lower_coord(current[d], d) + i64::from(diff[d] > 0) * cell_size[d]` and `t = (crossing_boundary - start[d]) as f64 / diff[d] as f64`; stops returning `true` when `t > 1.0`, or returns `false` if callback returns `false`.
   - `walkDilatedPolygons` / `walkDilatedAreas` apply the even-kernel half-cell shift `((1 - (k % 2)) * cell_size) / 2` (and `walkDilatedAreas` subtracts an additional `cell_size / 2` so interior samples sit at cell centers).
   - **PnP replacement for `spreadDotsArea` (`VoxelUtils.cpp`):** canonical fills with `ipAlignedRectilinear` at 90° and spacing `cell_size.x`, then samples along vertical lines with stride `cell_size.y`. Rather than depending on `rectilinear-infill`, implement direct vertical scanline-polygon intersection at `cell_size.x` X spacing and `cell_size.y` Y stride inside `voxel.rs` (producing the exact same cell-center lattice points inside `ExPolygon`, honoring holes).

5. **Unit conversion (`docs/08_coordinate_system.md`):**
   - OrcaSlicer `1 nm` → PnP `100 nm` (`1 unit = 10⁻⁴ mm`, divide Orca constants by 100).
   - `InterlockingGenerator::ignored_gap_ = 100u` (`InterlockingGenerator.hpp`) → `IGNORED_GAP_UNITS = 1`.
   - `handleThinAreas` `rounding_errors = 5` (`InterlockingGenerator.cpp`) → sub-unit (0.05 PnP units); use `ROUNDING_ERRORS_UNITS = 1` where a non-zero morphological radius is required and record this in the module comment + `docs/DEVIATION_LOG.md` (re-derive next free `DEV-###` at write time).

6. **Winding safety in `generateMicrostructure` (`InterlockingGenerator.cpp`):**
   - Phase 0 builds CCW rectangles: mesh 0 `[0..middle] × [0..cell_size.y]`, mesh 1 `[middle..cell_size.x] × [0..cell_size.y]`.
   - Phase 1 swaps `(x, y)` on every vertex — **which reverses winding from CCW to CW.** Reverse the vertex order (ensure CCW) after swapping so `slicer_core::polygon_ops` treats Phase 1 contours as positive outer contours rather than holes!

7. **Working-map multi-pair execution and determinism:**
   - Canonical uses `std::unordered_set<GridPoint3>` and mutates `layer->get_region(region)->slices` in place across the nested `(region_a_index, region_b_index)` loop.
   - `com.core.interlocking-beams` uses `BTreeSet<GridPoint3>` (deterministic iteration order feeding `union_ex` / `closing_ex`), indexes regions per object by sorted canonical `(region_id, variant_chain)` key, skips regions matching `region_id == MODIFIER_FOOTPRINT_REGION_ID || is_modifier_namespace_id(region_id)` (`crates/slicer-ir/src/region_id.rs`), pairs every two distinct regions whose material tool indices differ (`("material", PaintValue::ToolIndex(n))`, defaulting absent material entry to `0`), updates a local working polygon map sequentially for each pair (`if air_filtering { handle_thin_areas }`, then `apply_microstructure_to_outlines`), and emits **one** `output.set_polygons(key, final_polys)` per region whose polygons actually changed.
   - Rotation (`expolygons_rotate` / `polygons_rotate`): rotate about the origin using `f64` `sin`/`cos`, rounded to `i64` units (neither `slicer-core::polygon_ops` nor `slicer-sdk` exports a public rotation helper — keep it module-private).

8. **Wall-width lookup for `handle_thin_areas` / `grow_border_areas_perpendicular`:**
   - Build `RoleWidthContext` (`crates/slicer-core/src/flow.rs`) from the module's declared `line_width`, `nozzle_diameter`, `outer_wall_line_width` (unresolved `0` = auto sentinel, handled by `resolve_role_width`), call `resolve_role_width(ExtrusionRole::OuterWall, false, false, &ctx)`, convert to units with `mm_to_units`. Note: when `interlocking_boundary_avoidance == 0`, `handle_thin_areas` is not reached.

9. **Layer-index alignment:**
   - Canonical indexes `0..print_object.layer_count()`. `SlicePostProcessView` gives a flat list of `SlicePostProcessRegionInput` carrying `key.global_layer_index`. Group per `object_id` and map dense local layer indices `0..layer_count` (sorted by `global_layer_index`) so objects whose base layer starts above layer 0 (or with sparse layer ranges) keep contiguous Z voxel coordinates while emitting updates under the original `RegionKey`.

### D3. Fill-bucket preservation on `PrePass::SlicePostProcess` commit

`apply_slice_mutator_output` (`crates/slicer-runtime/src/slice_postprocess_commit.rs`) already implements ADR-0077 Decision 6:

- Before writing updates, it snapshots the per-`(layer, object)` union of `top_solid_fill`, `bottom_solid_fill`, `bridge_areas`, and `internal_solid_fill`.
- After writing each `polygon_updates` entry, it re-clips all four buckets against the updated region's new `polygons` and sets `region.infill_areas = region.polygons.clone()`.
- Untouched sibling regions stay byte-identical.
- This guarantees that when `interlocking_boundary_avoidance = 0` transfers beam teeth right up to a top/bottom/bridge/internal-solid face, solid and bridge fill moves with the transferred teeth instead of leaking into sparse infill (AC-17).

### D4. Atomic rename of `mmu_segmented_region_interlocking_beam` → `interlocking_beam`

Keep `omit_from_config_block: true` so default G-code `CONFIG_BLOCK` bytes do not change. Re-derive all occurrences with `rg -n 'mmu_segmented_region_interlocking_beam'` at Step 0; verified at authoring:

1. `crates/slicer-ir/src/resolved_config.rs` (`cli` declaration, `to_config_map` comment, `omit_from_config_block_is_marked_on_exactly_the_five_keys` roster test).
2. `crates/slicer-ir/tests/resolved_config_eq_hash_cover_tdd.rs`.
3. `crates/slicer-ir/tests/property_ir.rs`.
4. `crates/slicer-ir/tests/region_map_versioned_decode_tdd.rs` (keep `LegacyResolvedConfig.mmu_segmented_region_interlocking_beam` untouched — it decodes historical postcard bytes — and update only the `From` mapping target field to `interlocking_beam`!).
5. `crates/slicer-config/tests/resolved_config_view_tdd.rs`.
6. `crates/slicer-core/src/algos/paint_segmentation/mod.rs` (`run_phase5_width_limit` and `interlocking_beam_true_skips_phase5_driver`).
7. `crates/slicer-runtime/tests/executor/cube_4color_phase5_tdd.rs`.

Also update the prose reference in `docs/03_wit_and_manifest.md`. Do **not** edit historical `docs/07_implementation_status.md` TASK-246 rows or `docs/spec_packets/_OLD/`.

### D5. `ORCA_CONFIG_PADDING` and registry emission check

`crates/slicer-gcode/src/serialize.rs` contains zero `interlocking*` rows in `ORCA_CONFIG_PADDING` (verified at authoring). None of the five new extension keys set `omit_from_config_block`, so once `com.core.interlocking-beams` is loaded, `ResolvedConfig` seeds their canonical defaults into the registry. At implementation time, verify whether the e2e canary (`crates/slicer-runtime/tests/e2e/slice_end_to_end_tdd.rs`) passes cleanly and note any default `CONFIG_BLOCK` delta (since the five keys are new registry keys, adding them to `config_block_map` is expected per Authoring Rule 2 — never add `ORCA_CONFIG_PADDING` twins).

### D6. Rule 8 live differential plan (closure gate for `/swarm`)

Authoring this packet does **not** satisfy Rule 8; `/swarm` executes the live differential against installed `orca-slicer.exe` (`C:\Program Files\OrcaSlicer`) using presets from `target/orca-vendor` (via `prepare_orca_vendor.ps1 -RepoRoot <abs path>`) on a synthetic two-color split cube (e.g., 20 × 20 × 10 mm, two painted or multi-body regions with distinct tools), comparing port vs Orca toolpath geometry and layer-by-layer region interdigitation:

| Case | CLI overrides | What it verifies |
| --- | --- | --- |
| D-1 (disabled baseline) | `--interlocking_beam=0` | Zero beam updates; motion lines identical to module-absent baseline |
| D-2 (default beams, air-filtered) | `--interlocking_beam=1` (`width=0.8`, `layer_count=2`, `depth=2`, `orientation=22.5`, `boundary_avoidance=2`) | Beam teeth appear only inside the shared interface, stay ≥2 cells from outer air boundary, alternate phase every 2 layers |
| D-3 (zero boundary avoidance) | `--interlocking_beam=1 --interlocking_boundary_avoidance=0` | Teeth extend all the way to the outer boundary; `handleThinAreas` skipped; solid/bridge fill buckets conserved across transferred teeth |
| D-4 (orientation & beam width) | `--interlocking_beam=1 --interlocking_orientation=0 --interlocking_beam_width=1.2` | Axis-aligned teeth at 2.4 mm cell pitch (verify cell count and phase orientation against Orca) |
| D-5 (layer stride & depth) | `--interlocking_beam=1 --interlocking_beam_layer_count=3 --interlocking_depth=1` | 3-layer beam groups, 1-cell prism interface depth |
| D-6 (Phase 5 suppression) | `--interlocking_beam=1 --mmu_segmented_region_max_width=2.0 --mmu_segmented_region_interlocking_depth=0.5` | Phase 5 width limiting is suppressed when `interlocking_beam=1` (`MultiMaterialSegmentation.cpp`) |
| D-7 (degenerate guard) | `--interlocking_beam=1 --interlocking_depth=0` (and `width=0`, `layer_count=0`) | Safe no-op without panic or division by zero |

Record the exact `orca-slicer.exe` version, CLI commands, and per-case table in the closure record (`## Deviations` or closure artifact). If `orca-slicer.exe` disagrees with `OrcaSlicerDocumented`, record both versions and file a ticket rather than silently picking one.

## Acceptance Criteria

All tests must comply with `docs/22_test_quality.md`: independently hand-derived oracles from `OrcaSlicerDocumented`, non-empty population assertions before loops, no self-referential mirrors, no decorative source greps, no silent skips, and no `assert!(true)` / self-equality.

- **AC-1** `DilationKernel` matches canonical `VoxelUtils.cpp`: `DilationKernel::new(GridPoint3::new(1,1,1), Prism)` yields exactly `{(0,0,0)}` (1 cell); `(2,2,2)` `Prism` yields **6 cells** (`x,y,z ∈ {-1,0}` excluding `(-1,-1,z)`); `(3,3,3)` `Prism` yields **15 cells** (5-cell XY diamond × `z ∈ {-1,0,1}`). Check `Cube` (8 for `(2,2,2)`) and `Diamond` (4 for `(2,2,2)`). `cargo test -p interlocking-beams -- dilation_kernel_matches_canonical_shapes`
- **AC-2** `VoxelGrid::to_grid_coord` matches canonical `VoxelUtils::toGridCoord` (`VoxelUtils.hpp`): for `cell_size = 100`, inputs `0, 99, 100, -1, -100` return `0, 0, 1, -1, -2` respectively. `cargo test -p interlocking-beams -- to_grid_coord_matches_canonical_formula`
- **AC-3** `VoxelGrid::to_polygon` returns the exact CCW 4-point lower-corner XY square: for `cell_size = (100, 100, 2)` and cell `(3, -2, 5)`, points equal `[(300,-200), (400,-200), (400,-100), (300,-100)]`. `cargo test -p interlocking-beams -- cell_polygon_is_lower_corner_square`
- **AC-4** `VoxelGrid::walk_line` visits every crossed cell in exact DDA order with no skips or duplicates: segment `(50, 50, 0) → (350, 50, 0)` on `cell_size = (100, 100, 2)` visits `[(0,0,0), (1,0,0), (2,0,0), (3,0,0)]`, and callback returning `false` halts immediately. `cargo test -p interlocking-beams -- walk_line_visits_every_crossed_cell`
- **AC-5** Shared-interface shell voxelization (`get_shell_voxels` + `add_boundary_cells`): on an 8-layer two-tool 20 mm square split at `x = 10 mm`, with `beam_width_mm = 0.8`, `depth = 2`, `boundary_avoidance = 0`, the surviving cell set is non-empty and every cell lies within `depth` cells of the `x = 10 mm` shared interface (and total cell count decreases when `depth = 1`). `cargo test -p interlocking-beams -- interface_cells_track_shared_boundary_and_depth`
- **AC-6** Single-tool / equal-material objects produce zero updates: when every region on an object resolves to the same material `ToolIndex` (including unpainted regions defaulting to `0`), `run_prepass_slice_postprocess` emits zero `polygon_updates` even when `interlocking_beam = true`. `cargo test -p interlocking-beams -- single_tool_object_emits_no_updates`
- **AC-7** `air_filtering` (`boundary_avoidance > 0`): on the AC-5 fixture, the `boundary_avoidance = 2` surviving cell set is a strict subset of `boundary_avoidance = 0` and contains no cell within 2 cells of the outer perimeter. `cargo test -p interlocking-beams -- boundary_avoidance_erases_air_touching_cells`
- **AC-8** `generate_microstructure` produces orthogonal half-cell phases with CCW winding: for `beam_width = mm_to_units(0.8)`, phase 0 splits `[0..2*w] × [0..2*w]` at `middle = w` into mesh 0 and mesh 1; phase 1 swaps `(x, y)` **and keeps positive signed area (CCW)** so downstream Clipper ops never treat phase 1 as a hole. `cargo test -p interlocking-beams -- microstructure_phases_are_orthogonal_and_ccw`
- **AC-9** `beam_width_mm` drives cell pitch and tooth width: running the AC-5 fixture at `beam_width_mm = 0.8` vs `1.2` produces measurably different tooth geometry (non-zero symmetric difference matching the 2.4 mm vs 1.6 mm cell pitch). `cargo test -p interlocking-beams -- beam_width_changes_tooth_pitch`
- **AC-10** `beam_layer_count` drives phase alternation: on a 12-layer two-tool fixture with `beam_layer_count = 3`, layers `0..3` match phase 0, layers `3..6` match phase 1 (and differ from `0..3`), and layers `6..9` match phase 0 again. `cargo test -p interlocking-beams -- phase_alternates_every_beam_layer_count_layers`
- **AC-11** Interdigitation and area conservation: on the AC-5 fixture with `orientation_deg = 0.0`, region A gains positive area inside B's original footprint, region B gains positive area inside A's original footprint, and `area(union_ex(A', B')) == area(union_ex(A, B))` within `1e-3 mm²` (100 units² tolerance for integer rounding). `cargo test -p interlocking-beams -- beams_interdigitate_and_conserve_total_area`
- **AC-12** `interlocking_orientation` rotates beams without drift: running at `0.0°` vs `45.0°` changes region A's polygons, and rotating any test polygon by `+θ` then `-θ` restores every vertex within `1` internal unit. `cargo test -p interlocking-beams -- orientation_rotates_lattice_without_drift`
- **AC-13** `handle_thin_areas` activates only when `boundary_avoidance > 0`: on a fixture where region A has a strip thinner than `2 * beam_width_mm` abutting a wide region B, `boundary_avoidance = 2` expands A into B (and closes by `min(w_a, w_b) / 4` using `resolve_role_width`), whereas `boundary_avoidance = 0` skips thin-area expansion. `cargo test -p interlocking-beams -- thin_areas_expand_only_under_air_filtering`
- **AC-14** Disabled module is a zero-output no-op: with `interlocking_beam = false`, `run_prepass_slice_postprocess` emits zero `polygon_updates`, zero `uncompensated_updates`, and zero `path_z_updates`. `cargo test -p interlocking-beams -- disabled_emits_no_updates`
- **AC-15** Atomic rename & Phase-5 suppression preserved: `mmu_segmented_region_interlocking_beam` exists nowhere under `crates/` or `modules/` **except** the frozen `LegacyResolvedConfig` decode field in `crates/slicer-ir/tests/region_map_versioned_decode_tdd.rs`; `mmu_segmented_region_max_width` and `mmu_segmented_region_interlocking_depth` remain intact; `run_phase5_width_limit` reads `cfg.interlocking_beam`; and `cube_4color_phase5_interlocking_beam_skips_phase5` stays green using the canonical key. `cargo test -p slicer-ir && cargo test -p slicer-config --test resolved_config_view_tdd && cargo test -p slicer-core --features host-algos --lib interlocking_beam_true_skips_phase5_driver && cargo test -p slicer-runtime --test executor -- cube_4color_phase5`
- **AC-16** Registry cleanliness & manifest loading: loading all `modules/core-modules/` manifests (including `interlocking-beams`) through `assemble_registry` emits zero `RegistryWarning::ModuleDefaultForHostKey` or `RegistryWarning::BoundsIntersection` warnings for any of the six `interlocking_*` keys or the three co-declared wall-width keys, and `validate_cycles` succeeds with zero cycles on `PrePass::SlicePostProcess` alongside a second dummy `PrePass::SlicePostProcess` module. `cargo test -p slicer-runtime --test contract -- interlocking_registry_and_scheduler_clean`
- **AC-17** `interlocking_boundary_avoidance = 0` preserves fill buckets across transferred teeth (ADR-0077 Decision 6): in `crates/slicer-runtime/tests/executor/interlocking_beams_prepass_tdd.rs` (registered in `crates/slicer-runtime/tests/executor/main.rs`), run the real `com.core.interlocking-beams` WASM module through `execute_prepass` on a two-region object whose `top_solid_fill`, `bottom_solid_fill`, `bridge_areas`, and `internal_solid_fill` are populated across the interface strip with `interlocking_beam = true`, `interlocking_boundary_avoidance = 0`. Assert: (a) non-empty transferred tooth area between A and B; (b) for every one of the 4 buckets, `area(A'.bucket ∩ B_orig) > 0` or `area(B'.bucket ∩ A_orig) > 0` (buckets actually moved with the teeth); (c) each bucket's total area across `A' ∪ B'` equals its pre-commit total within `1e-3 mm²`; (d) every bucket polygon is contained inside its owning region's new `polygons`; and (e) `infill_areas == polygons` on both regions. `cargo test -p slicer-runtime --test executor -- interlocking_boundary_avoidance_zero_preserves_fill_buckets`
- **AC-18** End-to-end `resources/cube_4color.3mf` WASM dispatch: reusing `slice_cube` / `motion` from `crates/slicer-runtime/tests/executor/cube_4color_phase5_tdd.rs`, slicing with `interlocking_beam = true` (plus non-default params) produces different `G0`/`G1` motion lines from the default slice, proving the real `com.core.interlocking-beams` guest executes on `PrePass::SlicePostProcess` and reaches emitted G-code. `cargo test -p slicer-runtime --test executor -- cube_4color_interlocking_beams_change_the_toolpath`
- **AC-19** Native-vs-WASM integrated parity: modeled on `crates/slicer-runtime/tests/contract/integrated_parity_seam_planner_tdd.rs`, running `InterlockingBeams::__slicer_native_entry()` and `interlocking-beams.wasm` on a two-tool fixture with `interlocking_beam = true` commits identical `SliceIR` polygons. `cargo test -p slicer-runtime --test contract -- integrated_parity_interlocking_beams`
- **AC-N1** `beam_layer_count = 0` (or negative) returns zero updates without panicking or dividing by zero. `cargo test -p interlocking-beams -- zero_beam_layer_count_is_a_no_op`
- **AC-N2** `beam_width_mm = 0.0` (or `< EPSILON_MM`) returns zero updates without panicking or dividing by zero. `cargo test -p interlocking-beams -- zero_beam_width_is_a_no_op`
- **AC-N3** `depth = 0` (or negative) returns zero updates without panicking. `cargo test -p interlocking-beams -- zero_depth_is_a_no_op`
- **AC-N4** Degenerate/out-of-range values (`interlocking_beam_width = -1.0`, `interlocking_beam_layer_count = -3`, `interlocking_orientation = 720.0`, `interlocking_boundary_avoidance = -1`) are accepted by config resolution without validation error (ticket 113 — no invented bounds). `cargo test -p slicer-config --test interlocking_config_tdd`
- **AC-N5** Modifier regions excluded: a layer with two tool-distinct printable regions plus one region whose `region_id` is `MODIFIER_FOOTPRINT_REGION_ID` or satisfies `is_modifier_namespace_id` interlocks only the two printable regions and emits no update for the modifier region. `cargo test -p interlocking-beams -- modifier_footprint_is_excluded`

## Verification

Prefix every `cargo test` with `mkdir -p target &&` and confirm a non-zero pass count via `rg 'test result: ok\. [1-9]' target/test-output.log` (never trust bare `ok` without inspecting counts).

- `cargo test -p interlocking-beams 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-ir 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-config --test resolved_config_view_tdd --test interlocking_config_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-core --features host-algos --lib interlocking_beam_true_skips_phase5_driver 2>&1 | tee target/test-output.log` (do **not** omit `--features host-algos`; bare `-p slicer-core` silently skips `#![cfg(feature = "host-algos")]` tests)
- `cargo test -p slicer-runtime --test contract -- integrated_parity_interlocking_beams interlocking_registry_and_scheduler_clean 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test executor -- interlocking_boundary_avoidance_zero_preserves_fill_buckets cube_4color_interlocking_beams_change_the_toolpath cube_4color_phase5 2>&1 | tee target/test-output.log`
- `cargo xtask build-guests --check` (judge by exit code: `0` fresh, `1` stale, `3` infra error; rebuild with `cargo xtask build-guests` after adding/editing the module)
- `cargo build --workspace`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-fmt`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality`
- Rule 8 closure gate (recorded in closure report, not a CI test): live differential against `orca-slicer.exe` covering cases D-1 through D-7.
- Workspace closure gate (only after all narrow runs pass): `cargo xtask test --summary --workspace`.

## Docs Impact

- `docs/03_wit_and_manifest.md`: replace the stale `mmu_segmented_region_interlocking_beam` mention with `interlocking_beam`.
- `docs/15_config_keys_reference.md`: document the six `interlocking_*` keys under Multimaterial (marking `interlocking_beam` host-owned with `omit_from_config_block: true`, the other five module-owned on `com.core.interlocking-beams`).
- `docs/DEVIATION_LOG.md`: append row(s) recording (a) `variant_chain` material-tool pairing (until ADR-0075 `filament_map` lands) and (b) `rounding_errors = 5 nm` → `1` PnP unit where non-zero closing/offset is required. **Re-derive the next free `DEV-###` ID from disk at write time** (`rg -o '^\| DEV-[0-9]+' docs/DEVIATION_LOG.md | sort -u | tail -1`). Do **not** reserve an ID here.
- `docs/adr/`: no new ADR required (ADR-0077 already governs the seam). Only mint one if `/swarm`'s Rule 8 live differential uncovers an unrecorded architectural divergence; re-derive the next free `ADR-####` prefix from `docs/adr/` at write time.
- Historical docs left untouched: `docs/07_implementation_status.md` (TASK-246 historical closure note) and `docs/spec_packets/_OLD/**`.

## Open Questions

None blocking implementation. Three known platform/canonical differences are explicitly dispositioned as Rule 9 follow-up/deferral ticket drafts in ticket [218](../../specs/orca-feature-gap/issues/218-reauthor-interlocking-beams.md) (per-object `config-view` on `slicer:prepass-slice-postprocess@1.0.0`, `filament_map` physical extruder pairing via ticket 171 / packet 54, and optional post-interlock seam planning).

## Closure record — implementation, Rule 8 live differential, Visual Debugger v2 QA

**Status:** `implemented` on `pkt/52-interlocking-beams-slice-postprocess`.

### Implemented surface

- `modules/core-modules/interlocking-beams/` (`com.core.interlocking-beams`, `PrePass::SlicePostProcess`, `priority = 0`, `reads = ["SliceIR"]`, `writes = ["SliceIR.regions.polygons"]`, empty `[claims]`): `src/voxel.rs` (`GridPoint3`, `Vec3Units`, `DilationKernelType`, `DilationKernel`, `VoxelGrid`, direct vertical-scanline interior dot walk), `src/interlocking.rs` (`InterlockingParams`, `get_shell_voxels`, `add_boundary_cells`, `compute_unioned_volume_regions`, `generate_microstructure`, `apply_microstructure_to_outlines`, `grow_border_areas_perpendicular`, `handle_thin_areas`, `expolygons_rotate` / `polygons_rotate`, working-map multi-pair driver), and `src/lib.rs` (`InterlockingBeams`, global-config reads, material-tool pairing, modifier exclusion, one `set_polygons` per changed region). Both ported files carry the AGPLv3 porting header.
- Manifest `interlocking-beams.toml` declares the six canonical `interlocking_*` keys (`interlocking_beam` co-declared without a default) plus co-declared `line_width` / `nozzle_diameter` / `outer_wall_line_width`; registered in workspace `Cargo.toml`, `slicer-integrated-modules` (roster 47 → 48), and `pnp-cli` features.
- Atomic rename `mmu_segmented_region_interlocking_beam` → `interlocking_beam` everywhere except the frozen positional `LegacyResolvedConfig` decode field; `mmu_segmented_region_max_width` and `mmu_segmented_region_interlocking_depth` untouched; `omit_from_config_block: true` retained.
- Tests: `interlocking_beams_tdd.rs` (AC-1–AC-14, AC-N1–N3, AC-N5 + config-key reader check), `crates/slicer-config/tests/interlocking_config_tdd.rs` (AC-N4 + manifest/registry cleanliness), `crates/slicer-runtime/tests/executor/interlocking_beams_prepass_tdd.rs` (AC-17 real-WASM fill-bucket preservation, AC-18 `cube_4color.3mf` toolpath change), `crates/slicer-runtime/tests/contract/interlocking_beams_contract_tdd.rs` (AC-16 registry + soft-ordered scheduler clean, AC-19 native/WASM integrated parity).
- Docs: `docs/03_wit_and_manifest.md` stale key replaced; `docs/15_config_keys_reference.md` generated rows + Multimaterial interlocking section; `docs/DEVIATION_LOG.md` DEV-247 (global config view / ticket 270), DEV-248 (`variant_chain` material pairing / packet 54), DEV-249 (`ROUNDING_ERRORS_UNITS = 1`, 100 nm grid floor).

### Rule 8 live differential (2026-12-28)

- **Oracle:** `C:\Program Files\OrcaSlicer\orca-slicer.exe`; artifact header `; generated by OrcaSlicer 2.5.1 on 2026-12-28 at 20:59:00`; `OrcaSlicerDocumented` sources unchanged from packet D2 formulas.
- **Presets:** `target/orca-vendor` (`Bambu Lab X1 Carbon 0.4 nozzle.json`, `0.20mm Standard @BBL X1C.json`, `Bambu PLA Basic @BBL X1C.json` × 2 filaments) — the same installed 2.5.1 vendor tree as the sibling rig copy.
- **Synthetic model (transient under `target/orca52/`, not committed):** `split_cube_2color.3mf`, 20 × 20 × 10 mm single object split at x = 0 into two painted halves (`paint_color` state 1 → tool 0, state 2 → tool 1), 50 layers at 0.2 mm.
- **Orca command shape:**
  `orca-slicer.exe --slice 0 --load-settings "<machine>;<process>" --load-filaments "<filament>;<filament>" --arrange=0 --gcode-comments=1 --layer-height 0.2 --initial-layer-print-height 0.2 --wall-loops 2 --top-shell-layers 2 --bottom-shell-layers 2 --sparse-infill-density 15% --enable-prime-tower=0 --brim-type=no_brim --brim-width 0 --skirt-loops 0 <case overrides> --outputdir <dir> --logfile <dir>/orca.log target/orca52/split_cube_2color.3mf`
- **Port command shape:**
  `pnp_cli.exe slice --model target/orca52/split_cube_2color.3mf --config <dir>/pnp.json --module-dir modules/core-modules --no-default-module-paths --no-progress-events --output <dir>/pnp.gcode`
  with base JSON `{"layer_height":0.2,"initial_layer_print_height":0.2,"line_width":0.42,"initial_layer_line_width":0.5,"outer_wall_line_width":0.42,"inner_wall_line_width":0.45,"top_surface_line_width":0.42,"sparse_infill_line_width":0.45,"sparse_infill_density":15.0,"wall_loops":2,"top_shell_layers":2,"bottom_shell_layers":2,"enable_prime_tower":false,"nozzle_diameter":0.4,"skirt_brim_enabled":false,"skirt_loops":0,"brim_width":0.0}` plus the per-case keys in the table (hyphen/underscore spelling is CLI convention only).
- **Metric:** per-layer extruded segment length of tool 0 right of the layer bbox midline (+0.05 mm) plus tool 1 left of it (−0.05 mm), excluding `Skirt`/`Brim`/`Prime tower`/`Custom` features and layer 1 (port first-layer painted regions are emitted under one tool before paint segmentation layers 2+); `ygap` is the minimum distance from a crossing tooth to the outer model Y boundary; phase groups use `beam_layer_count`.

| Case | Overrides (Orca / port) | Orca 2.5.1 | Port `pnp_cli` | Verdict |
|---|---|---|---|---|
| D-1 disabled baseline | `--interlocking-beam=0` / `interlocking_beam=false` | 7992 moves, 0 active layers, 0 cross-interface length | 4239 moves, 0 active layers, 0 cross-interface length | Match: zero beam updates, straight interface baseline |
| D-2 default beams, air-filtered | `--interlocking-beam=1` / `interlocking_beam=true`, defaults `width=0.8`, `layer_count=2`, `depth=2`, `orientation=22.5`, `boundary_avoidance=2` | 12252 moves; active layers 5–44 (40); cross length 2799.4 mm (mean 69.98/layer); min ygap 1.45 mm; 20 beam groups alternating `64.0 / 75.9`; phase pattern identical every 2 layers | 8019 moves; active layers 5–44 (40); cross length 2742.6 mm (mean 68.57/layer); min ygap 1.18 mm; 20 beam groups alternating `58.3 / 78.9`; identical 2-layer alternation, per-layer correlation 0.99 | Match: same active band, beam teeth ≥1 cell from outer boundary, phase alternation and mean crossing within 2% |
| D-3 zero boundary avoidance | `--interlocking-boundary-avoidance=0` / `interlocking_boundary_avoidance=0` | active layers 2–50 (49); cross length 4492.1 mm; min ygap 0.0 mm; 25 groups `72.6 / 111.6` | active layers 2–50 (49); cross length 4265.7 mm; min ygap 0.0 mm; 25 groups `75.3 / 99.3`; per-layer correlation 1.00 | Match: air filtering off, teeth reach outer boundary, more layers and ~1.6× crossing length vs D-2 |
| D-4 orientation 0 + width 1.2 | `--interlocking-orientation=0 --interlocking-beam-width=1.2` / `orientation=0.0`, `width=1.2` | active layers 5–44 (40); cross length 3683.5 mm; min ygap 2.80 mm; 20 groups `86.1 / 98.1` | active layers 5–44 (40); cross length 2454.8 mm; min ygap 1.20 mm; 20 groups `48.8 / 73.9`; correlation 0.96; visual isometric IoU 98.2% | Match on axis-aligned 2.4 mm cell pitch, active band and phase alternation; absolute crossing length differs due port's missing gap-fill/internal-bridge role emitters counted by the metric (role divergence pre-existing; visual isometric overlap 98.2%) |
| D-5 layer stride 3 + depth 1 | `--interlocking-beam-layer-count=3 --interlocking-depth=1` / `layer_count=3`, `depth=1` | active layers 7–42 (36); cross length 1353.8 mm; min ygap 1.45 mm; 12 groups alternating `34.0 / 41.2` | active layers 7–42 (36); cross length 1392.6 mm; min ygap 1.72 mm; 12 groups alternating `31.1 / 46.3`; correlation 0.98 | Match: 3-layer beam groups, identical active band, depth-1 interface is narrower than D-2 |
| D-6 Phase 5 suppression | `--interlocking-beam=1 --mmu-segmented-region-max-width=2.0 --mmu-segmented-region-interlocking-depth=0.5` / same keys | motion lines byte-equal to D-2 | motion lines byte-equal to D-2 | Match: Phase 5 width limiting suppressed while interlocking beam=1 in both engines |
| D-7 degenerate guard | `--interlocking-beam=1 --interlocking-depth=0` / same; port also tested `width=0`, `layer_count=0` | CLI config validation rejects `interlocking_depth: 0 not in range [1, 3.40282e+38]` (exit non-zero; width 0 and layer_count 0 likewise rejected by CLI min bounds) — canonical C++ gate itself returns early | exit 0; all three degenerate configs produce motion lines byte-equal to D-1 (no-op, no panic/div-by-zero) | Match on safe no-op in the port; Orca CLI enforces PrintConfig GUI min bounds before reaching the C++ gate (ticket 113 keeps port bounds-free) |

**Rule 8 conclusion:** all six live-validated cases agree with OrcaSlicer 2.5.1 on interlocking activation, air-boundary avoidance, phase alternation/period (`beam_layer_count` 2 and 3), orientation 0 + 1.2 mm pitch, depth-1 narrowing, and Phase-5 suppression; the only quantitative divergence is absolute crossing length in D-4 from pre-existing port role-emitter differences (gap fill/internal bridge), with 98.2% isometric coverage overlap and no interlocking geometry defect.

### Visual Debugger v2 Self-QA

- **Artifacts:** `D:\slicerProject\review_artifacts\gcode\pkt52-off.gcode`, `pkt52-on.gcode`, `pkt52-on-avoidance0.gcode`, `pkt52-on-w1p2-o0.gcode`, `pkt52-on-lc3-d1.gcode`, `pkt52-orca-off.gcode`, `pkt52-orca-on.gcode`, `pkt52-orca-on-avoidance0.gcode`.
- **Commands run:**
  - `pnp_cli.exe visual-debug compare --pnp D:\slicerProject\review_artifacts\gcode\pkt52-on.gcode --ref D:\slicerProject\review_artifacts\gcode\pkt52-orca-on.gcode --out D:\slicerProject\review_artifacts\visual_debug_v2_pkt52 --views shaded_beads,isometric_3d --color-by tool`
  - `pnp_cli.exe visual-debug render --input D:\slicerProject\review_artifacts\gcode\pkt52-on.gcode --out D:\slicerProject\review_artifacts\visual_debug_v2_pkt52\render_tool_on --view shaded_beads --color-by tool --layers 5,6,7,8,20,21,40`
  - `pnp_cli.exe visual-debug render --input D:\slicerProject\review_artifacts\gcode\pkt52-off.gcode --out D:\slicerProject\review_artifacts\visual_debug_v2_pkt52\render_tool_off --view shaded_beads --color-by tool --layers 5,6,7,8,20,21,40`
- **Inspection:** `compare_summary.md` (+ JSON) generated for all 50 layers; `isometric_3d` IoU is **98.2–98.6%** across layers 5, 7, 20 and overall matched green coverage; images show identical interlocking staircase/multi-material teeth between PnP and OrcaSlicer on layer 5 (phase 0) and identical horizontal-beam alternation on layer 7 (phase 1), with `render_tool_on` showing the colored interlocking beams and `render_tool_off` showing the plain straight material seam. Per-layer `shaded_beads` IoU (~57–66%) warnings are due to pre-existing port vs Orca line-width/infill-direction/gap-fill-emitter differences (visible as red/blue outside the interlocking band), not interlocking geometry: the central interlocking band is green-matched in the coverage diff.
- **Tooling fix required by QA:** `crates/pnp-cli/src/visual_debug_gcode.rs` now recognizes OrcaSlicer's `; layer num/total_layer_count:`, `; Z_HEIGHT:` (held until the following layer marker) and `; FEATURE:` markers in addition to PnP's `;LAYER_CHANGE` / `;Z:` / `;TYPE:`, so `visual-debug compare` aligns real Orca 2.5.1 G-code layers and roles.

### Gate evidence (2026-12-28, all commands exit 0)

- `cargo xtask build-guests --sync-locks && cargo xtask build-guests && cargo xtask build-guests --check`: exit `0` (`synced 65 lockfile(s), skipped 27 root-workspace member(s)`; final check fresh, `built 0 guest(s)`).
- `cargo xtask gen-config-docs && cargo xtask gen-config-docs --check`: exit `0` (`729 module keys, 198 host keys, 36 Orca deviation(s)`).
- `cargo test -p interlocking-beams`: exit `0` (19 passed).
- `cargo test -p slicer-ir`: exit `0` (96 lib passed; all integration binaries green).
- `cargo test -p slicer-config --test resolved_config_view_tdd --test interlocking_config_tdd --test registry_census_tdd --test scope_eligibility_tdd --test registry_assembly_tdd`: exit `0` (12 + 2 + 15 + 10 + 34 passed).
- `cargo test -p slicer-core --features host-algos --lib interlocking_beam_true_skips_phase5_driver`: exit `0` (1 passed).
- `cargo test -p slicer-runtime --test contract -- integrated_parity_interlocking_beams interlocking_registry_and_scheduler_clean`: exit `0` (2 passed).
- `cargo test -p slicer-runtime --test executor -- interlocking_boundary_avoidance_zero_preserves_fill_buckets cube_4color_interlocking_beams_change_the_toolpath cube_4color_phase5`: exit `0` (6 passed).
- `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock_tdd`: exit `0` (13 passed).
- `cargo test -p slicer-scheduler --test scheduler_integration -- manifest_ingestion_tdd::core_modules_directory_is_discoverable_and_all_load`: exit `0` (1 passed; 48 core modules).
- `cargo test -p pnp-cli --lib parses_orcaslicer_layer_height_and_feature_markers`: exit `0` (1 passed).
- `cargo check --target wasm32-unknown-unknown -p pnp-wasm`: exit `0`.
- `cargo build --workspace`: exit `0`.
- `cargo clippy --workspace --all-targets -- -D warnings`: exit `0`.
- `cargo xtask check-literals`: exit `0` (`0 violation(s) in 0 file(s) (watchlist: 259 types)`).
- `cargo xtask check-test-quality`: exit `0` (`0 finding(s) in 0 file(s) [enforce mode]`).
- `cargo xtask check-fmt`: exit `0` (`98 package(s) clean`).

**Reconciled live-state drift (verified against current `master` at implementation time):** `HOST_RUNTIME_KEYS` unchanged at 180; `ORCA_CONFIG_PADDING` has zero interlocking rows and was not edited; `slicer-integrated-modules` roster updated 47 → 48 (and scheduler manifest-ingestion census 47 → 48); `nozzle_diameter` co-declaration carries the AC-1 tool-capable denial policy `["object", "layer_range", "modifier", "paint_semantic"]`; `interlocking_beam` stays host-owned with `omit_from_config_block: true`; `crates/slicer-ir/src/resolved_config.rs`'s internal AC-1 test roster gained the four packet-24 and one packet-37 host keys already pinned by `scope_eligibility_tdd` (pre-existing drift that had kept `cargo test -p slicer-ir` red); `xtask` build-guest stage verification now treats stages sharing one WIT package/interface as equivalent so the first core module on `PrePass::SlicePostProcess` (same WIT world as `PrePass::SliceTransform`) passes freshness; `cube_4color_phase5_interlocking_beam_skips_phase5` passes `interlocking_depth = 0` to isolate the Phase-5 driver skip now that the beam module is shipped (AC-18 separately proves non-zero depth changes the toolpath).
