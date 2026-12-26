# Implementation Plan: orca-feature-gaps_74_z-anti-aliasing

Ordered steps for implementing [`packet.spec.md`](packet.spec.md). Capture every `cargo test` run with `mkdir -p target && <cmd> 2>&1 | tee target/test-output.log` and confirm non-zero passes (`rg 'test result: ok\. [1-9]' target/test-output.log`) per `AGENTS.md` §Test Discipline.

## Step 0: Grounding & gating ADR

1. Re-derive the highest ADR number in `docs/adr/` (at authoring: `0080-entity-point-annotations-side-table.md`) and write `docs/adr/<next>-zaa-layer-finalization-and-raycast-up.md` from `packet.spec.md` § Gating ADR Design.
2. Confirm how `PostPass::LayerFinalization` orders multiple modules (`com.core.z-anti-aliasing` vs `com.core.part-cooling`) in `crates/slicer-scheduler/src/dag.rs` and `crates/slicer-runtime/src/layer_finalization.rs`.
3. Capture the pre-change default-config motion-body G-code baseline for `resources/calicat.stl` (record `git rev-parse HEAD` and build profile for AC-9).
4. Check `modules/core-modules/` registration lists (`xtask`, `crates/slicer-runtime`, `crates/slicer-sdk/src/native.rs`) for adding a new core WASM module `com.core.z-anti-aliasing`.

## Step 1: `HOST_RUNTIME_KEYS` declarations & bounds tests

1. Edit `crates/slicer-ir/src/resolved_config.rs` (`HOST_RUNTIME_KEYS`):
   - `zaa_enabled`: `field_type: "bool"`, `scope: SCOPE_PRINT`, `default: Some("false")`, `denied_scopes: &[]`, `vector_scope: VectorScope::None`.
   - `zaa_min_z`: `field_type: "float"`, `scope: SCOPE_PRINT`, `default: Some("0.05")`, `meta: min: Some(0.0), max: Some(100.0), unit: Some("mm")`, `denied_scopes: &[]`, `vector_scope: VectorScope::None`.
   - `zaa_minimize_perimeter_height`: `field_type: "float"`, `scope: SCOPE_PRINT`, `default: Some("35.0")`, `meta: min: Some(0.0), max: Some(90.0), unit: Some("deg")`, `denied_scopes: &[]`, `vector_scope: VectorScope::None`.
   - `zaa_dont_alternate_fill_direction`: `field_type: "bool"`, `scope: SCOPE_PRINT`, `default: Some("false")`, `denied_scopes: &[]`, `vector_scope: VectorScope::None`.
   - Confirm zero new typed fields on `ResolvedConfig` and zero edits to `ORCA_CONFIG_PADDING` / `ORCA_CONFIG_REJECTED_KEYS` in `crates/slicer-gcode/src/serialize.rs`.
2. Add `zaa_keys_reconcile` in `crates/slicer-config/tests/registry_assembly_tdd.rs` (AC-1) and `p93_zaa_bounds` in `crates/slicer-scheduler/tests/integration/config_bounds_enforcement_tdd.rs` (AC-N2).
3. Verify:
   - `cargo test -p slicer-config --test registry_assembly_tdd -- zaa_keys_reconcile 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd::p93_zaa_bounds 2>&1 | tee target/test-output.log`

## Step 2: WIT & host-service seam (`raycast-z-up-hit` + `finalization-layer-finalization@1.5.0`)

1. Edit `crates/slicer-schema/wit/deps/common.wit`:
   - Add `record raycast-hit { distance: f32, normal: point3 }`, `raycast-z-up-hit`, and `raycast-z-up-hit-batch` to `interface host-services`.
2. Edit `crates/slicer-wasm-host/src/host.rs`:
   - Generalize `raycast_vertical_triangle` over ray direction sign (`-1.0` / `+1.0`) and add `raycast_z_up_hit_against` returning the nearest hit with `distance >= -MESH_QUERY_EPSILON` and its `triangle_unit_normal`.
   - Implement `raycast_z_up_hit` and rayon-backed `raycast_z_up_hit_batch` across all host-service world `Host` impls (matching `raycast_z_down` / `raycast_z_down_batch` structure).
   - Keep `raycast_z_down` and `surface_normal_at` behavior unchanged.
3. Bump `crates/slicer-schema/wit/deps/finalization-layer-finalization/finalization-layer-finalization.wit` from `@1.4.0` to `@1.5.0` (and update `crates/slicer-schema/src/lib.rs` `STAGES` entry):
   - Add `set-contoured-path-points(list<point3-with-width>)` to `entity-mutation`.
   - Add `config-for-region: func(key: region-key) -> option<config-view>` on `finalization-output-builder` (or read-only accessor on `layer-collection-view`, matching bindgen ergonomics).
4. Thread `EntityMutation::SetContouredPathPoints` and `FinalizationStageInput.region_map: Option<Arc<RegionMapIR>>` through:
   - `crates/slicer-sdk/src/traits.rs` (including XY subdivision/endpoint tolerance validation `<= 1e-3` mm for `order_lock.is_some()` entities, AC-7).
   - `crates/slicer-wasm-host/src/host.rs` & `crates/slicer-wasm-host/src/dispatch.rs`.
   - `crates/slicer-macros/src/lib.rs`.
   - `crates/slicer-runtime/src/layer_finalization.rs` (populate `region_map` from `blackboard.region_map()`).
5. Add unit/contract tests:
   - `raycast_z_up_hit` in `crates/slicer-wasm-host/tests/unit/` (AC-5).
   - `finalization_builder_tdd::contoured_path_points` in `crates/slicer-sdk/tests/finalization_builder_tdd.rs` (AC-7).
6. Verify:
   - `cargo test -p slicer-wasm-host --test unit -- raycast_z_up_hit 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-sdk --features test -- finalization_builder_tdd::contoured_path_points 2>&1 | tee target/test-output.log`

## Step 3: Canonical `compute_slice_z` + `monotonic-infill` direction suppression

1. Edit `crates/slicer-core/src/algos/prepass_slice.rs`:
   - Add `zaa_slice_plane_z(layer_index, layer_z, effective_layer_height, zaa_min_z: Option<f32>) -> Result<f32, LayerSliceError>` (layer 0 and `None` return `layer_sample_plane_z`; layer `>= 1` with `Some(offset)` returns `lo + offset` validated against `[lo, hi]` with `is_approx` tolerance).
   - Add helper to compute an object's effective `Option<f32>` `zaa_min_z` (`min` across regions with `zaa_enabled == true`).
   - Update `batch_slice_objects_by_layer` to take `region_map: Option<&RegionMapIR>` (update callers in `crates/slicer-runtime/src/builtins/prepass_slice_producer.rs` and tests) and `execute_prepass_slice_single_layer_impl`.
2. Propagate the exact same `zaa_slice_plane_z` plane across the remaining five call sites of `layer_sample_plane_z`:
   - `crates/slicer-core/src/algos/region_mapping.rs` (both sites)
   - `crates/slicer-core/src/algos/paint_segmentation/mod.rs`
   - `crates/slicer-runtime/src/layer_executor.rs`
   - `crates/slicer-runtime/src/builtins/support_analysis_producer.rs`
   - `crates/slicer-runtime/src/region_partition.rs`
3. Edit `modules/core-modules/monotonic-infill/monotonic-infill.toml` and `modules/core-modules/monotonic-infill/src/lib.rs`:
   - Declare `zaa_enabled` and `zaa_dont_alternate_fill_direction`.
   - Suppress `FRAC_PI_2` odd-layer rotation when `zaa_enabled && zaa_dont_alternate_fill_direction`.
4. Add tests:
   - `zaa_compute_slice_z` in `crates/slicer-core/tests/algo_prepass_slice_tdd.rs` (AC-2).
   - `zaa_slice_plane_consistency` in `crates/slicer-runtime/tests/executor/` (AC-3).
   - `modules/core-modules/monotonic-infill/tests/zaa_direction_tdd.rs` (AC-4).
5. Verify:
   - `cargo test -p slicer-core --features host-algos --test algo_prepass_slice_tdd -- zaa_compute_slice_z 2>&1 | tee target/test-output.log`
   - `cargo test -p monotonic-infill --test zaa_direction_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-runtime --test executor -- zaa_slice_plane_consistency 2>&1 | tee target/test-output.log`

## Step 4: Pure Z-contouring kernel `z_anti_aliasing.rs`

1. Create `crates/slicer-core/src/algos/z_anti_aliasing.rs` with the AGPLv3 porting header (`docs/ORCASLICER_ATTRIBUTION.md`, citing `src/libslic3r/ContourZ.cpp::{follow_slope_down,slope_from_normal,contour_extrusion_path,Layer::make_contour_z}` and `src/libslic3r/GCode.cpp` without line numbers). Export `pub mod z_anti_aliasing;` from `crates/slicer-core/src/algos/mod.rs` with **no** `#[cfg(feature = "host-algos")]` gate.
2. Implement exact canonical arithmetic from `packet.spec.md` § D3:
   - Eligible role filter (`OuterWall`, `InnerWall`, `TopSolidInfill`, `Ironing`).
   - `0.1` mm segment subdivision preserving `i == 0` corner vertices.
   - `min_down`/`max_up` clamps (normal vs ironing), perimeter slope-drop when `minimize_angle_deg > 0.0 && minimize_angle_deg < slope_degrees` (matching canonical code, NOT inverted tooltip), far-from-surface reset (`d < -height || d > max_up + 0.03`), perimeter `d > 0.0` clamping, collinearity pruning (`Linef3::distance_to_infinite_squared < EPSILON * EPSILON`).
   - `new_z < 0.1` typed safety error (`ZaaError::LowZ`).
   - Non-ironing `flow_factor *= (height + d) / height` modulation (`Ironing` untouched).
   - Closed-loop endpoint XY preservation.
   - `was_contoured` short-circuit returning `None` when every sample has `|d| <= EPSILON`.
3. Create `crates/slicer-core/tests/algo_z_anti_aliasing_tdd.rs` covering AC-6 and AC-N1 with hand-derived analytic expectations.
4. Verify:
   - `cargo test -p slicer-core --test algo_z_anti_aliasing_tdd 2>&1 | tee target/test-output.log`

## Step 5: New core WASM module `com.core.z-anti-aliasing`

1. Scaffold `modules/core-modules/z-anti-aliasing/` (`Cargo.toml`, `z-anti-aliasing.toml`, `src/lib.rs`):
   - `stage = "PostPass::LayerFinalization"`.
   - Declares `zaa_enabled`, `zaa_min_z`, `zaa_minimize_perimeter_height`, `zaa_dont_alternate_fill_direction` in `[config.schema]`.
   - `ir-access` reads/writes finalized `LayerCollectionIR`; soft-ordered `before = ["com.core.part-cooling"]`.
   - Implements `FinalizationModule::run_finalization`: skips `layer_index == 0`, checks per-region `config_for_region` (falling back to stage `config_view`), collects all raycast requests per layer into one `raycast-z-up-hit-batch` call at `mesh_slice_z = lo + min(zaa_min_z)`, runs `slicer_core::algos::z_anti_aliasing::contour_path`, and emits `EntityMutation::SetContouredPathPoints` only for entities where `was_contoured == true`.
2. Register `com.core.z-anti-aliasing` in the core module workspace members, guest build list (`xtask`), and native dispatch (`crates/slicer-sdk/src/native.rs` / runtime loader).
3. Add `zaa_layer_finalization_end_to_end` in `crates/slicer-runtime/tests/executor/` and `native_dispatch_parity_seam_tdd::zaa_parity` in `crates/slicer-runtime/tests/contract/` (AC-8).
4. Verify:
   - `cargo xtask build-guests && cargo xtask build-guests --check`
   - `cargo test -p slicer-runtime --test executor -- zaa_ 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-runtime --test contract -- native_dispatch_parity_seam_tdd::zaa_parity 2>&1 | tee target/test-output.log`

## Step 6: Workspace gates & AC-9 default invariance

1. Regenerate config docs: `cargo xtask gen-config-docs && cargo xtask gen-config-docs --check`.
2. Compare `resources/calicat.stl` motion-body G-code (outside `CONFIG_BLOCK`) byte-for-byte against Step 0's baseline (AC-9); confirm the 4 live `zaa_*` keys appear in `CONFIG_BLOCK` with canonical defaults (`0`, `0.05`, `35`, `0`) and zero padding twins.
3. Run workspace verification:
   - `cargo build --workspace`
   - `cargo check --workspace --all-targets`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo xtask check-fmt`
   - `cargo xtask check-literals`
   - `cargo xtask check-test-quality`
   - `cargo xtask test --summary --workspace`

## Step 7: Rule 8 live differential against installed `orca-slicer.exe` (closure gate)

Run at `/swarm` closure using `C:\Program Files\OrcaSlicer\orca-slicer.exe` and presets from `target/orca-vendor` (`BBL` / `OrcaFilamentLibrary`, prepared via `prepare_orca_vendor.ps1 -RepoRoot <abs path>`).

Synthetic models (generated transiently in `target/scratch/orca-diff-74/`, never committed as golden G-code):
- **M1 (`ramp_20deg`):** 40 × 20 mm base, 10 mm tall block with a smooth **20°** top ramp (normal angle from vertical = `20°`, strictly below `35°` default `zaa_minimize_perimeter_height`). Layer height `0.2` mm, `initial_layer_print_height = 0.2` mm, `wall_loops = 2`, `top_shell_layers = 3`, `top_surface_pattern = monotonic`.
- **M2 (`ramp_45deg`):** identical footprint with a **45°** top ramp (normal angle from vertical = `45°`, strictly above `35°` default `zaa_minimize_perimeter_height`).
- **M3 (`multi_layer_flat_top`):** 30 × 30 × 2.0 mm flat slab (10 layers, verifies `zaa_dont_alternate_fill_direction` angle parity across adjacent layers).

> **Critical check (oracle vs tooltip):** On M1 (`20°`) vs M2 (`45°`) at `--zaa-minimize-perimeter-height 35`, canonical `ContourZ.cpp::contour_extrusion_path` triggers perimeter slope-drop on **M2 (`45°`)** and **NOT** on M1 (`20°`) — the opposite of the tooltip wording. Record the exact CLI invocation, installed OrcaSlicer version, `OrcaSlicerDocumented` oracle HEAD, and per-case port-vs-Orca measurements in the closure record. If the installed binary disagrees with `OrcaSlicerDocumented`, record **both** versions and file a ticket — do not pick silently.

| Case | Model | CLI overrides (OrcaSlicer / PnP) | Verified parity point |
|---|---|---|---|
| D1 | M1 (`20°`) | `--zaa-enabled=0` | Baseline: constant `Z` per layer on all `G1` moves; zero Z modulation; identical motion body vs pre-change build |
| D2 | M1 (`20°`) | `--zaa-enabled=1 --zaa-min-z 0.05 --zaa-minimize-perimeter-height 35` | Top-solid-infill `Z` modulates within `[print_z - 0.15, print_z + 0.05]`; perimeters clamp `d <= 0.0` with **no** `-half_width * sin(20°)` drop; layer 0 uncontoured (`Z = 0.2`); `dE` scales by `(0.2 + z_diff) / 0.2` on non-ironing |
| D3 | M2 (`45°`) | `--zaa-enabled=1 --zaa-min-z 0.05 --zaa-minimize-perimeter-height 35` | Perimeters trigger slope-drop (`-half_width * sin(45°)`) clamped to `-(height - 0.05) = -0.15`; compare per-segment `Z` range & drop magnitude vs D4 |
| D4 | M2 (`45°`) | `--zaa-enabled=1 --zaa-min-z 0.05 --zaa-minimize-perimeter-height 0` | Slope-drop **disabled** (`angle == 0`); perimeters stay higher than D3 on the same ramp face |
| D5 | M2 (`45°`) | `--zaa-enabled=1 --zaa-min-z 0.10 --zaa-minimize-perimeter-height 35` | Clamping window shifts to `[print_z - 0.10, print_z + 0.10]` and slice plane shifts from `lo + 0.05` to `lo + 0.10` (observable in layer-1 XY footprint) |
| D6 | M3 (`flat`) | `--zaa-enabled=1 --zaa-dont-alternate-fill-direction=0` vs `=1` | `=0` alternates `monotonic` infill direction by `90°` between adjacent layers; `=1` keeps constant orientation across adjacent layers |
| D7 | M3 (`flat`) | `--zaa-enabled=0 --zaa-dont-alternate-fill-direction=1` | Still alternates by `90°` (`zaa_enabled = false` gates `zaa_dont_alternate_fill_direction`) |
