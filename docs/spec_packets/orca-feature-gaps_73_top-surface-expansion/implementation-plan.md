# Implementation Plan: orca-feature-gaps_73_top-surface-expansion

Ordered steps for implementing [`packet.spec.md`](packet.spec.md). Preconditions: [`orca-feature-gaps_60_prepass-slice-postprocess-seams`](../orca-feature-gaps_60_prepass-slice-postprocess-seams/packet.spec.md) (`status: implemented`). Soft coordination with open direct ticket [221](../../specs/orca-feature-gap/issues/221-direct-config-and-surface-keys.md) (`top_surface_density`, item `14(a)`) and [`orca-feature-gaps_45_object-level-shell-infill-planning`](../orca-feature-gaps_45_object-level-shell-infill-planning/packet.spec.md) (shared edits in `crates/slicer-runtime/src/slice_postprocess_prepass.rs`). Capture every `cargo test` run with `mkdir -p target && <cmd> 2>&1 | tee target/test-output.log` and confirm non-zero passes (`rg 'test result: ok\. [1-9]' target/test-output.log`) per `AGENTS.md` §Test Discipline.

## Step 1: `HOST_RUNTIME_KEYS` declarations & bounds/reconciliation tests

1. Edit `crates/slicer-ir/src/resolved_config.rs` (`HOST_RUNTIME_KEYS`):
   - Add `top_surface_expansion` (`field_type: "float"`, `scope: SCOPE_PRINT`, `default: Some("0.0")`, `meta: HostKeyMeta { display: Some("Top surface expansion"), group: Some("Strength"), unit: Some("mm"), min: Some(0.0), ..HostKeyMeta::NONE }`, `selector: false`, `denied_scopes: &[]`, `vector_scope: VectorScope::None`).
   - Add `top_surface_expansion_margin` (`field_type: "float"`, `scope: SCOPE_PRINT`, `default: Some("0.0")`, `meta: HostKeyMeta { display: Some("Top expansion wall margin"), group: Some("Strength"), unit: Some("mm"), min: Some(0.0), max: Some(10.0), ..HostKeyMeta::NONE }`, `selector: false`, `denied_scopes: &[]`, `vector_scope: VectorScope::None`).
   - Add `top_surface_expansion_direction` (`field_type: "string"`, `scope: SCOPE_PRINT`, `default: Some("inward_and_outward")`, `meta: HostKeyMeta { display: Some("Top expansion direction"), group: Some("Strength"), values: &["inward_and_outward", "inward", "outward"], wire_type: Some("enum"), ..HostKeyMeta::NONE }`, `selector: false`, `denied_scopes: &[]`, `vector_scope: VectorScope::None`).
   - Confirm zero new typed fields on `ResolvedConfig` (`RegionMapIR` postcard layout unchanged) and zero edits to `ORCA_CONFIG_PADDING` / `ORCA_CONFIG_REJECTED_KEYS` in `crates/slicer-gcode/src/serialize.rs`.
2. Extend `crates/slicer-config/tests/registry_assembly_tdd.rs` with `top_surface_expansion_keys_reconcile` (AC-1: exact types, defaults, bounds, enum domain, `VectorScope::None`, `omit_from_config_block == false`, zero `ModuleDefaultForHostKey` warnings).
3. Extend `crates/slicer-scheduler/tests/integration/config_bounds_enforcement_tdd.rs` with `p94_top_surface_expansion_bounds` (AC-N2: negative `top_surface_expansion`, negative / `> 10.0` `top_surface_expansion_margin`, plus `ConfigScope::Object` override acceptance).
4. Verify:
   - `cargo test -p slicer-config --test registry_assembly_tdd -- top_surface_expansion 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd::p94_top_surface_expansion_bounds 2>&1 | tee target/test-output.log`

## Step 2: Pure ungated kernel `crates/slicer-core/src/algos/top_surface_expansion.rs`

1. Create `crates/slicer-core/src/algos/top_surface_expansion.rs` with the AGPLv3 OrcaSlicer porting header (`docs/ORCASLICER_ATTRIBUTION.md`, citing `src/libslic3r/PrintObject.cpp::PrintObject::detect_surfaces_type` and `src/libslic3r/PerimeterGenerator.cpp::{top_fill_replaces_inner_walls,classify_over_top,clip_inner_walls_over_top}` without line numbers).
2. Export `pub mod top_surface_expansion;` from `crates/slicer-core/src/algos/mod.rs` with **no** `#[cfg(feature = "host-algos")]` gate so both host and `wasm32-unknown-unknown` guests import it.
3. Implement:
   - `TopSurfaceExpansionDirection` enum (`InwardAndOutward`, `Inward`, `Outward`) + `parse_direction(&str) -> Result<Self, InvalidExpansionDirectionError>` rejecting unknown spellings strictly (AC-N2).
   - `TopSurfaceExpansionParams` struct (`expansion_mm: f32`, `margin_mm: f32`, `direction: TopSurfaceExpansionDirection`, `top_shell_layers: u32`, `top_surface_density_pct: f64`, `wall_loops: u32`, `only_one_wall_top: bool`, `ext_perimeter_width_mm: f32`, `perimeter_spacing_mm: f32`, `top_solid_infill_width_mm: f32`).
   - `top_fill_replaces_inner_walls(top_shell_layers: u32, top_surface_density_pct: f64, top_surface_expansion_mm: f64) -> bool`.
   - `expand_top_surfaces(slice_polygons: &[ExPolygon], top: &[ExPolygon], bottom: &[ExPolygon], params: &TopSurfaceExpansionParams) -> Vec<ExPolygon>` using `slicer_core::polygon_ops::{offset, opening_ex, union, union_ex, intersection, difference}` and `slicer_ir::UNITS_PER_MM` / `mm_to_units()` where integer coordinates are touched (verify `island_top` bbox clip + `OffsetJoinType::Miter` limit `2.0` matching canonical `offset_ex_2`).
   - Wall-over-top helpers shared by Classic and Arachne:
     - `TopOverlap::{None, Partial, Full}` + `classify_points_over_top`.
     - `clip_polyline_over_top` (pulls cut back by `perimeter_width / 2.0`, clips open/closed variable-width `[Point2, width]` polylines against expanded top region, stitches pieces whose endpoints match within `1` internal unit / `SCALED_EPSILON`, returns kept lines vs `kept_over_top` bands using the `2.0 * perimeter_width` removed-length tolerance).
     - `measure_centerline_length_in_region` for Classic's `2.0 * perimeter_width` grazing check.
4. Create `crates/slicer-core/tests/algo_top_surface_expansion_tdd.rs` covering AC-2, AC-3, AC-4, AC-5, AC-N1, AC-N2 (`unknown_direction_rejected`), AC-N3, and AC-N4 with hand-derived analytic oracles (zero self-referential assertions per `docs/22_test_quality.md`).
5. Verify:
   - `cargo test -p slicer-core --test algo_top_surface_expansion_tdd 2>&1 | tee target/test-output.log` (bare `-p slicer-core`, proving the kernel compiles ungated).

## Step 3: Wire `expand_top_surfaces` into `PrePass::ShellClassification`

1. Edit `crates/slicer-runtime/src/slice_postprocess_prepass.rs`:
   - Add a companion resolver `resolve_top_surface_expansion_params(config: &ResolvedConfig, layer_height_mm: f32) -> Result<TopSurfaceExpansionParams, ShellClassificationError>` (reading `top_surface_expansion`, `top_surface_expansion_margin`, `top_surface_expansion_direction`, `top_shell_layers`, `wall_loops`, `only_one_wall_top`, optional `top_surface_density` defaulting to `100.0`, `resolve_external_perimeter_width_mm`, `inner_wall_line_width` → `line_width_to_spacing`, and `top_surface_line_width` → `line_width` fallback).
   - Resolve `effective_layer_height` from `snapshot[slice_idx]` / region and resolve per-region config for that layer's `RegionKey` (so `ConfigScope::LayerRange` and `ConfigScope::Object` overrides both work cleanly).
   - Inside `compute_region_updates` Pass 1, immediately after `top_diff = apply_opening(...)` and `bot_diff = apply_opening(...)`, when `k_top > 0 && !top_diff.is_empty()`:
     - Call `expand_top_surfaces(&r_polys, &top_diff, &bot_diff, &expansion_params)`.
     - Store the returned polygons in **both** `update.top_solid_seed` and `update.top_solid_fill` so Pass 2 (`discover_horizontal_shells`) projects the expanded top downward and depth-0 `internal_solid_fill` (`top_solid_fill − top_solid_seed`) excludes the expanded exposed top.
   - Propagate any invalid `top_surface_expansion_direction` string or `NegativeSpacingError` as a structured `ShellClassificationError` variant (never panic or silently fall back).
   - Verify `top_surface_expansion == 0.0` short-circuits before any Clipper2 work so default slices stay untouched.
2. Add executor test `top_surface_expansion_shell_classification` in `crates/slicer-runtime/tests/executor/` (registering its `mod` line in `main.rs` if creating a new file) covering AC-6 (ledge growth, `internal_solid_fill` exclusion, Pass-2 propagation, `ConfigScope::Object` per-object isolation).
3. Verify:
   - `cargo test -p slicer-runtime --test executor -- top_surface_expansion_shell_classification 2>&1 | tee target/test-output.log`

## Step 4: Wire `top_fill_replaces_inner_walls` in `classic-perimeters` and `arachne-perimeters`

1. First check whether any existing unit-test `ConfigView` builders in `classic-perimeters`, `arachne-perimeters`, or `slicer-runtime` omit `top_surface_expansion` / `top_shell_layers` — use `.get_float("top_surface_expansion").unwrap_or(0.0)` and `.get_int("top_shell_layers").unwrap_or(3)` (or update shared test helpers if stricter `require_*` is preferred; confirm parity with existing `only_one_wall_top` tests in `crates/slicer-runtime/tests/contract/only_one_wall_top_tdd.rs`).
2. Read `top_surface_density` opportunistically (absent → `100.0`, ready for ticket `221` item `14(a)`).
3. Edit `modules/core-modules/classic-perimeters/src/lib.rs`:
   - On the `only_one_wall_top && matches!(top_shell, Some(n) if n > 0)` branch, call `slicer_core::algos::top_surface_expansion::top_fill_replaces_inner_walls(...)`.
   - When `false`: keep existing `split_top_surfaces` + separate emit unchanged.
   - When `true`: run wall onioning on the full region geometry, classify inner loops (`depth >= 1`) against `one_wall_top_region` with `classify_points_over_top` + `measure_centerline_length_in_region`, drop non-grazing inner loops over top, keep grazing loops (`< 2.0 * inner_wall_line_width`) in `one_wall_top_kept_bands`, reclaim `dropped_wall_bands − one_wall_top_region` into `infill_areas`, and withhold `one_wall_top_kept_bands` from top-fill coverage.
4. Edit `modules/core-modules/arachne-perimeters/src/lib.rs`:
   - Inside `emit_only_one_wall_top_second_pass`, call `slicer_core::algos::top_surface_expansion::top_fill_replaces_inner_walls(...)`.
   - When `false`: keep existing `not_top` re-onion path unchanged.
   - When `true`: call `generate_arachne_walls` on the full `wall_outline` (inside the outer wall), clip inner walls via `clip_polyline_over_top` (pulled back by `perimeter_width / 2.0`, stitched closed loops, `2.0 * perimeter_width` tolerance), exclude `kept_over_top` from `top_expolygons`, re-number `inset_idx += 1`, and publish `union(top_expolygons, inner_wall_inner_contour)` as `infill_areas`.
5. Add `modules/core-modules/classic-perimeters/tests/top_surface_expansion_tdd.rs` and `modules/core-modules/arachne-perimeters/tests/top_surface_expansion_tdd.rs` (AC-7, porting the `step_with_ledge` assertions from `OrcaSlicerDocumented/tests/fff_print/test_perimeters.cpp`, including the grazing-wall retention case).
6. Add executor test `top_surface_expansion_partition_invariant` (AC-8: five-way disjointness after `sync_perimeter_infill_areas_into_slice` in `crates/slicer-runtime/src/region_partition.rs`, plus WASM vs native parity check in `native_dispatch_parity_seam_tdd`).
7. Verify:
   - `cargo test -p classic-perimeters --test top_surface_expansion_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p arachne-perimeters --test top_surface_expansion_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-runtime --test executor -- top_surface_expansion 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-runtime --test contract -- only_one_wall_top_tdd native_dispatch_parity_seam_tdd 2>&1 | tee target/test-output.log`

## Step 5: Rebuild guest WASMs, regenerate docs, and run workspace gates

1. Rebuild guests: `cargo xtask build-guests` then `cargo xtask build-guests --check` (must exit `0`).
2. Regenerate docs: `cargo xtask gen-config-docs` then `cargo xtask gen-config-docs --check`.
3. Update `docs/specs/orca-feature-gap/issues/165-asset-post-snapshot-upstream-additions.md` rows #87–#89 at closure (and add any `DEV-###` rows to `docs/DEVIATION_LOG.md` with freshly re-derived `max(DEV-*)`).
4. Run full verification gates:
   - `cargo build --workspace`
   - `cargo check --workspace --all-targets`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo xtask check-fmt`
   - `cargo xtask check-literals`
   - `cargo xtask check-test-quality`
   - `cargo test -p slicer-runtime --test e2e -- slice_end_to_end 2>&1 | tee target/test-output.log`
   - Closure gate: `cargo xtask test --summary --workspace`

## Step 6: Rule 8 live differential against installed `orca-slicer.exe` (closure gate)

Run at `/swarm` closure (not during packet authoring) using `C:\Program Files\OrcaSlicer\orca-slicer.exe` and presets from `target/orca-vendor` (`BBL` / `OrcaFilamentLibrary`, prepared via `prepare_orca_vendor.ps1 -RepoRoot <abs path>`).

> **Note on key type:** `top_surface_expansion` is a **float distance in mm** (`coFloat`, default `0.0`), **not** a boolean. Use `--top-surface-expansion 0` vs `--top-surface-expansion 2.0` (never assume `0`/`1` boolean toggle semantics).

Synthetic models (generated transiently, never committed as golden G-code):
- **M1 (`step_with_ledge`):** 60 × 60 × 5 mm base with a 54 × 54 mm column up to `z = 10` mm (3 mm top ledge at `z = 5.0` mm, `layer_height = 0.2`, `initial_layer_print_height = 0.2`, `wall_loops = 3`, `sparse_infill_density = 15%`, `top_shell_layers = 3`, `bottom_shell_layers = 3`, `min_width_top_surface = 0`). Mirrors `OrcaSlicerDocumented/tests/fff_print/test_perimeters.cpp`.
- **M2 (`raised_boss_lattice`):** 60 × 60 × 5 mm base with a centered 20 × 20 mm raised boss (hole in top surface at `z = 5.0` mm) and a separate 10 × 10 mm raised rim separated by a 1.5 mm gap (separates `inward` vs `outward` growth).
- **M3 (`narrow_sliver_ledge`):** 60 × 60 × 5 mm base with a 57.2 × 57.2 mm column up to `z = 10` mm (leaving a narrow 1.4 mm ledge; with `wall_band ≈ 1.2` mm, exposed top strip `< 2 * top_solid_infill_width`).

Record the exact CLI invocation, installed OrcaSlicer version, `OrcaSlicerDocumented` oracle HEAD, model name, and per-case port-vs-Orca comparison table in the closure record. If the installed binary disagrees with `OrcaSlicerDocumented` (e.g. version skew), record **both** versions and file a ticket — do not pick silently.

| Case | Model | `wall_generator` | CLI overrides | Verified parity point |
|---|---|---|---|---|
| D1 | M1 | `classic` & `arachne` | `--top-surface-expansion 0 --top-surface-expansion-margin 0 --top-surface-expansion-direction inward_and_outward --only-one-wall-top=0` | Baseline default: ledge top-fill area and wall length match unexpanded baseline; all 3 keys emitted from live config |
| D2 | M1 | `classic` & `arachne` | `--top-surface-expansion 2.0 --top-surface-expansion-margin 0 --top-surface-expansion-direction inward_and_outward --only-one-wall-top=0` | Ledge top-solid-fill length/area increases strictly vs D1 (`> 0.5` mm length delta per canonical test); outer wall unchanged |
| D3 | M2 | `classic` | `--top-surface-expansion 2.0 --top-surface-expansion-direction inward` vs `outward` vs `inward_and_outward` | `inward` expands solely under raised interior boss; `outward` expands solely past outer edge across gap boundary inside island; `inward_and_outward` matches union of both |
| D4 | M1 | `classic` | `--top-surface-expansion 2.0 --top-surface-expansion-margin 0.5` vs `0.0` vs `10.0` | `0.5` mm pulls expanded top back from wall band by `0.5` mm; `10.0` mm clamps expansion completely off (matches D1) |
| D5 | M1 | `classic` & `arachne` | `--only-one-wall-top=1 --top-surface-expansion 0.0` vs `2.0` vs `--only-one-wall-top=0 --top-surface-expansion 2.0` | Ledge `z = 5.0` mm perimeter length orders strictly: `one_wall(2.0) < one_wall(0.0) < plain(2.0)` in both Classic and Arachne |
| D6 | M1 | `classic` & `arachne` | `--top-shell-layers 0 --top-surface-expansion 2.0` vs `0.0` (plus `--top-surface-density 0%` once ticket `221` lands) | Zero delta in perimeter length and fill length (expansion and wall replacement both gated off) |
| D7 | M3 | `classic` | `--top-surface-expansion 2.0 --top-surface-expansion-margin 0.0` vs `0.0` | Narrow exposed strip `< 2 * top_solid_infill_width` is skipped by `min_top` opening guard (matches unexpanded M3) |
