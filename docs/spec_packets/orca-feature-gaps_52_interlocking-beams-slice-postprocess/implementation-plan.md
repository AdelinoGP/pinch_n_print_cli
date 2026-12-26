# Implementation Plan: orca-feature-gaps_52_interlocking-beams-slice-postprocess

Sequential, commit-sized steps implementing [`packet.spec.md`](packet.spec.md) on `PrePass::SlicePostProcess` ([ADR-0077](../../adr/0077-prepass-slice-postprocess-seams-and-multi-mutator-ordering.md)).

## Step 0 — Re-derive live state and read canonical oracle

- Re-derive every `mmu_segmented_region_interlocking_beam` site: `rg -n 'mmu_segmented_region_interlocking_beam' crates modules docs/config docs/03_wit_and_manifest.md`.
- Re-derive the exact `EPSILON` constant value in `OrcaSlicerDocumented/src/libslic3r/libslic3r.h` and confirm `PrintObjectSlice.cpp` / `InterlockingGenerator.cpp` / `VoxelUtils.{cpp,hpp}` have not changed from `packet.spec.md` §D2.
- Confirm `crates/slicer-ir/src/slice_ir.rs::mm_to_units` matches OrcaSlicer's `scaled()` behavior for `interlocking_beam_width`.
- Check `crates/slicer-gcode/src/serialize.rs` (`ORCA_CONFIG_PADDING`) still contains zero `interlocking*` rows.
- Check `cargo xtask build-guests --check` exit code before editing so any pre-existing staleness is known upfront.
- Confirm `next free DEV-###` is re-derived right before Step 6 (`rg -o '^\| DEV-[0-9]+' docs/DEVIATION_LOG.md | sort -u | tail -1`).

## Step 1 — Atomic rename: `mmu_segmented_region_interlocking_beam` → `interlocking_beam`

Straight rename with **no alias**, keeping `omit_from_config_block: true`, leaving `mmu_segmented_region_max_width` and `mmu_segmented_region_interlocking_depth` untouched:

1. `crates/slicer-ir/src/resolved_config.rs`:
   - Rename the `cli` key string and field from `mmu_segmented_region_interlocking_beam` to `interlocking_beam` (keeping `omit_from_config_block: true`).
   - Update the `to_config_map` comment mentioning `mmu_segmented_region_{max_width,interlocking_depth,interlocking_beam}`.
   - Update the exact roster assertion in `omit_from_config_block_is_marked_on_exactly_the_five_keys` (note: keep the pre-existing roster cardinality unchanged; swap only the renamed key).
2. `crates/slicer-ir/tests/resolved_config_eq_hash_cover_tdd.rs` and `crates/slicer-ir/tests/property_ir.rs`: update the match arm string literal.
3. `crates/slicer-ir/tests/region_map_versioned_decode_tdd.rs`: keep `LegacyResolvedConfig.mmu_segmented_region_interlocking_beam` **unchanged** (positional postcard decode of historical bytes!) and update only the `From<LegacyResolvedConfig> for ResolvedConfig` destination field name to `interlocking_beam`.
4. `crates/slicer-config/tests/resolved_config_view_tdd.rs`: update both roster arrays from `mmu_segmented_region_interlocking_beam` to `interlocking_beam`.
5. `crates/slicer-core/src/algos/paint_segmentation/mod.rs`: update `run_phase5_width_limit` and `interlocking_beam_true_skips_phase5_driver` (plus doc comments).
6. `crates/slicer-runtime/tests/executor/cube_4color_phase5_tdd.rs`: update the JSON override and comments.

Verify (AC-15 partial):
- `mkdir -p target && cargo test -p slicer-ir 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-config --test resolved_config_view_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-core --features host-algos --lib interlocking_beam_true_skips_phase5_driver 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test executor -- cube_4color_phase5 2>&1 | tee target/test-output.log`
- Confirm non-zero pass counts in `target/test-output.log` via `rg 'test result: ok\. [1-9]' target/test-output.log`.

## Step 2 — Scaffold `modules/core-modules/interlocking-beams` and manifest

- Scaffold via `cargo run --bin pnp_cli -- module new` targeting `PrePass::SlicePostProcess` (which already carries the `run_prepass_slice_postprocess` template in `crates/pnp-cli/src/module_new.rs`), OR copy the exact crate layout of `modules/core-modules/seam-planner-default/` (`Cargo.toml`, `wit-guest/Cargo.toml`, `interlocking-beams.toml`, `src/lib.rs`).
- Add `slicer-core = { path = "../../../crates/slicer-core" }` to `modules/core-modules/interlocking-beams/Cargo.toml` (same precedent as `classic-perimeters`, `gyroid-infill`, `rectilinear-infill`, `tree-support`).
- Author `modules/core-modules/interlocking-beams/interlocking-beams.toml` per `packet.spec.md` §D1:
  - `[module] id = "com.core.interlocking-beams"`, `priority = 0`.
  - `[stage] id = "PrePass::SlicePostProcess"`.
  - `[ir-access] reads = ["SliceIR"]`, `writes = ["SliceIR.regions.polygons"]`.
  - `[claims]` empty.
  - `[config.schema]`:
    - `interlocking_beam` (`type = "bool"`, **NO `default =`** — host-declared!).
    - `interlocking_beam_width` (`type = "float"`, `default = 0.8`, `unit = "mm"`).
    - `interlocking_beam_layer_count` (`type = "int"`, `default = 2`).
    - `interlocking_depth` (`type = "int"`, `default = 2`).
    - `interlocking_orientation` (`type = "float"`, `default = 22.5`, `unit = "deg"`).
    - `interlocking_boundary_avoidance` (`type = "int"`, `default = 2`).
    - `line_width` (`type = "float"`, **NO `default =`**).
    - `nozzle_diameter` (`type = "float"`, `vector_scope = "extruder"`, **NO `default =`**).
    - `outer_wall_line_width` (`type = "float_or_percent"`, `base_key = "nozzle_diameter"`, `default = 0`, `min = 0.0`, `max = 2.0`, matching `modules/core-modules/classic-perimeters/classic-perimeters.toml`).
- Register `"modules/core-modules/interlocking-beams"` in workspace `Cargo.toml`, and wire the optional feature + `INTEGRATED_MODULES` entry in `crates/slicer-integrated-modules/Cargo.toml` and `crates/slicer-integrated-modules/src/lib.rs` (mirroring `seam-planner-default`).
- Add `crates/slicer-config/tests/interlocking_config_tdd.rs` covering AC-N4 (out-of-range values accepted with no invented bounds) and zero `ModuleDefaultForHostKey` / `BoundsIntersection` warnings across `modules/core-modules/`.

Verify:
- `mkdir -p target && cargo test -p slicer-config --test interlocking_config_tdd 2>&1 | tee target/test-output.log`

## Step 3 — Implement pure voxel kernel (`src/voxel.rs`) with TDD unit tests

- Prepend the AGPLv3 porting header from `docs/ORCASLICER_ATTRIBUTION.md`.
- Implement in `modules/core-modules/interlocking-beams/src/voxel.rs` matching `OrcaSlicerDocumented/src/libslic3r/Feature/Interlocking/VoxelUtils.{hpp,cpp}`:
  - `GridPoint3`, `Vec3Units`, `DilationKernelType::{Cube, Diamond, Prism}`, `DilationKernel::new` (exact half-open `[start, end)` loop and integer truncation per `packet.spec.md` §D2.2).
  - `VoxelGrid`: `to_grid_coord` (`coord / size - i64::from(coord < 0)` per §D2.3), `to_grid_point`, `to_lower_coord`, `to_lower_corner`, `to_polygon`, `walk_line`, `walk_polygons`, `walk_dilated_polygons`, `walk_areas`, `walk_dilated_areas`, `dilate`.
  - Direct vertical-scanline interior dot walk inside `ExPolygon` (honoring holes) replacing `spreadDotsArea` (`FillRectilinear`).
- Write unit tests inside `modules/core-modules/interlocking-beams/tests/` (or `src/voxel.rs` `#[cfg(test)]`) for AC-1, AC-2, AC-3, AC-4 (all expected values hand-derived in `packet.spec.md` §D2).

Verify:
- `mkdir -p target && cargo test -p interlocking-beams 2>&1 | tee target/test-output.log`

## Step 4 — Implement interlocking algorithm (`src/interlocking.rs`) & `PrepassModule` entrypoint (`src/lib.rs`)

- Prepend the AGPLv3 porting header from `docs/ORCASLICER_ATTRIBUTION.md`.
- Implement in `modules/core-modules/interlocking-beams/src/interlocking.rs` matching `OrcaSlicerDocumented/src/libslic3r/Feature/Interlocking/InterlockingGenerator.cpp`:
  - `InterlockingParams` + canonical enabling gate (`!beam || beam_layer_count < 1 || depth < 1 || beam_width_mm < EPSILON_MM`).
  - `expolygons_rotate` / `polygons_rotate` about origin using `f64` sin/cos rounded to `i64` units.
  - `compute_unioned_volume_regions` using `IGNORED_GAP_UNITS = 1` (`100 nm` in canonical `InterlockingGenerator.hpp`).
  - `get_shell_voxels` and `add_boundary_cells` using `BTreeSet<GridPoint3>` (deterministic iteration) and `xor` + `opening_ex(..., cell_size.x / 2.0)`.
  - `generate_microstructure` with **explicit CCW winding restoration** after swapping `(x, y)` on Phase 1 contours (§D2.6).
  - `grow_border_areas_perpendicular` and `handle_thin_areas` using `ROUNDING_ERRORS_UNITS = 1` where non-zero closing/offset is required (§D2.5) and per-region `ExtrusionRole::OuterWall` width from `slicer_core::flow::resolve_role_width`.
  - `apply_microstructure_to_outlines` using `unapply_rotation = -rotation`, layer phase `(layer_nr / beam_layer_count) % 2`, `intersection_ex` / `difference_ex` / `union_ex`.
  - Multi-pair working-map driver: group `SlicePostProcessView.regions` by `object_id`, map sorted `global_layer_index` values to contiguous local layer indices `0..layer_count`, skip `MODIFIER_FOOTPRINT_REGION_ID` / `is_modifier_namespace_id`, pair distinct regions whose `("material", PaintValue::ToolIndex(n))` (default `0`) differ, mutate the working map sequentially across all pairs, emit **one** `set_polygons` call per region whose polygons changed.
- Wire `#[slicer_module] impl PrepassModule for InterlockingBeams` (`run_prepass_slice_postprocess`) in `modules/core-modules/interlocking-beams/src/lib.rs`, reading the six `interlocking_*` keys plus `line_width` / `nozzle_diameter` / `outer_wall_line_width` from `config: &ConfigView`.
- Write unit tests for AC-5 through AC-14 and AC-N1 through AC-N3, AC-N5 (every loop preceded by non-empty assertion, every area/conservation check independently derived).

Verify:
- `mkdir -p target && cargo test -p interlocking-beams 2>&1 | tee target/test-output.log`

## Step 5 — Build guest WASM and add runtime integration, fill-bucket re-clip, e2e, and parity tests

- Rebuild guest artifacts: `cargo xtask build-guests` then `cargo xtask build-guests --check` (confirm exit code `0`).
- Add `crates/slicer-runtime/tests/executor/interlocking_beams_prepass_tdd.rs` (register `mod interlocking_beams_prepass_tdd;` in `crates/slicer-runtime/tests/executor/main.rs`):
  - **AC-17**: `interlocking_boundary_avoidance_zero_preserves_fill_buckets` — runs real `interlocking-beams.wasm` via `execute_prepass` on a two-region object with all four fill buckets (`top_solid_fill`, `bottom_solid_fill`, `bridge_areas`, `internal_solid_fill`) populated across the interface strip, asserting tooth transfer, bucket transfer across the interface, area conservation within `1e-3 mm²`, strict containment inside new `polygons`, and `infill_areas == polygons`.
  - **AC-18**: `cube_4color_interlocking_beams_change_the_toolpath` — reuses `slice_cube` and `motion` from `crates/slicer-runtime/tests/executor/cube_4color_phase5_tdd.rs` (or a shared helper; keep `cube_4color_phase5_tdd.rs` green).
- Add contract tests (check aggregator `mod` registration in `crates/slicer-runtime/tests/contract/main.rs`):
  - **AC-16**: `interlocking_registry_and_scheduler_clean` — asserts zero `ModuleDefaultForHostKey` / `BoundsIntersection` warnings and cycle-free scheduling on `PrePass::SlicePostProcess` alongside a second slice-postprocess module.
  - **AC-19**: `integrated_parity_interlocking_beams` — modeled on `crates/slicer-runtime/tests/contract/integrated_parity_seam_planner_tdd.rs`, asserting native and WASM dispatch commit identical `SliceIR` polygons.

Verify:
- `mkdir -p target && cargo test -p slicer-runtime --test contract -- integrated_parity_interlocking_beams interlocking_registry_and_scheduler_clean 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test executor -- interlocking_boundary_avoidance_zero_preserves_fill_buckets cube_4color_interlocking_beams_change_the_toolpath cube_4color_phase5 2>&1 | tee target/test-output.log`

## Step 6 — Docs, Rule 8 live differential, and closure gates

- Update `docs/03_wit_and_manifest.md` (replace stale `mmu_segmented_region_interlocking_beam` mention with `interlocking_beam`).
- Update `docs/15_config_keys_reference.md` (document all six `interlocking_*` keys under Multimaterial).
- Append `docs/DEVIATION_LOG.md` row(s) after re-deriving the next free `DEV-###` ID from disk (covering `variant_chain` material pairing until packet 54 / ADR-0075 and `rounding_errors = 5 nm` → `1` PnP unit where non-zero).
- Run the **Rule 8 live differential** against installed `orca-slicer.exe` (`C:\Program Files\OrcaSlicer`) covering cases D-1 through D-7 from `packet.spec.md` §D6, recording binary version, exact CLI commands, and per-case results in the closure report. (If OrcaSlicer disagrees with `OrcaSlicerDocumented`, record both and file a ticket.)
- Run all repository gates:
  - `cargo build --workspace`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo xtask check-fmt`
  - `cargo xtask check-literals`
  - `cargo xtask check-test-quality`
  - `cargo xtask build-guests --check` (exit `0`)
  - `cargo xtask test --summary --workspace`
