# Implementation Plan: top-bottom-surface-keys

## Ordering and shared rules

- Start only once `orca-feature-gaps_12_infill-pattern-holder-mapping` reads `status: implemented`. Re-derive this from its frontmatter. Land packet `orca-feature-gaps_21_top-fill-order-and-calibration-order` Steps 1–2 first, if possible. AC-14 needs them.
- `orca-feature-gaps_11_infill-angle-and-multiline-keys` Steps 1–4 (the two `HOST_RUNTIME_KEYS` rows, the per-region readers and `ResolvedConfig::align_infill_direction_to_model` / `ResolvedConfig::model_rotation_deg`) must land before AC-15, because the two alignment keys cannot be authored until they are host rows. Re-derive packet 11's exact field type and accessor names from its code and `crates/slicer-ir/src/resolved_config.rs` at Step 2; do not copy them from this plan. Its `fill_multiline` steps are independent.
- Re-derive these ledger facts at the point of use, and never quote them from this plan:
  - the module count asserted in `core_modules_directory_is_discoverable_and_all_load`;
  - ticket 221's status and its density declarations;
  - whether `ORCA_CONFIG_PADDING` still holds the `solid_infill_direction` and `seam_gap` rows;
  - the current `slicer-integrated-modules` tables;
  - each new key's canonical declaration in `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`) — the oracle is that source, never `docs/ORCA_CONFIG_REFERENCE.md`'s dated snapshot;
  - packet 11's and packet 64's reader/host field names and shared-helper signatures.
- Every step leaves the tree compiling. No step changes default output, because no default holder changes.
- `slicer-core` kernel edits feed every guest. Before interpreting any guest, dispatch or e2e failure, run `cargo xtask build-guests --check` and judge it by exit code: `0` fresh, `1` stale (rebuild), `3` infrastructure error.
- Tee every `cargo test` to `target/test-output.log`, read results from the file, and guard against zero-test greens with `rg 'test result: ok\. [1-9]' target/test-output.log`. `slicer-core` kernels are deliberately tested **without** `host-algos`, to prove they compile for guests.
- Before writing any hand-derived constant, read the canonical function named in `packet.spec.md` § OrcaSlicer references through a subagent. Cite it in the test comment (`docs/22_test_quality.md` §4).
- Every new test file follows `docs/22_test_quality.md`. Each new struct with five or more named fields (`PlanePathParams`) derives `Default`, so test literals use `..` FRU (`docs/21_data_defaults_and_fixtures.md`).

## Step 1: Geometry kernels

- Objective: land the three ungated kernels, the two per-point-width primitives and the `clip_polylines` identity gate, each with its unit tests.
- Surface:
  - New `crates/slicer-core/src/corner_smoothing.rs`, with the porting header. Register `pub mod corner_smoothing;` in `crates/slicer-core/src/lib.rs`, without a `host-algos` gate. Port the functions listed in `packet.spec.md` § `slicer_core::corner_smoothing`, using `f64` and generic points (`[f64; 2]` or a local `Vec2d`). Add `#[cfg(test)] mod tests` for AC-2.
  - New `crates/slicer-core/src/plane_path.rs`, ungated, with the porting header: the types and `fill_plane_path` exactly as `packet.spec.md` specifies, plus `#[cfg(test)] mod tests` for AC-3.
  - `crates/slicer-core/src/shortest_path.rs`, ungated: `pub fn chain_points(points: &[Point2], start_near: Option<Point2>) -> Vec<usize>`, which is packet 64's signature. If packet 64 already created it, consume it unchanged and add only the AC-4 cases its tests lack. Otherwise create it, porting `chain_points` and `chain_segments_greedy`. Check first with `rg -n 'chain_segments_greedy|fn chain_points' crates modules`.
  - `slicer_core::variable_width::thick_polyline_to_extrusion_paths_2`: consumed from packet 64 if it has landed; otherwise create it exactly as packet 64 D4 specifies (tolerance 0.05 mm, width `w̄ + h·(1 − π/4)`), and packet 64 then consumes it.
  - `crates/slicer-core/src/fill_lines.rs` (packet 12): **no new function.** Verify the non-monotonic branch returns the raw vertical segments already — `FillRectilinear::fill_surface` overrides `Fill::fill_surface`, `fill_surface_by_lines` builds `ExPolygonWithOffset` at `−(0.5 − 0.45)·spacing` / `−0.5·spacing`, and the port emits the `OUTER_LOW`..`OUTER_HIGH` span for non-monotonic input. If packet 12's non-monotonic output does not have that span, stop and raise it in packet 12 rather than adding a second kernel here. `alignedrectilinear-infill` consumes it as-is at Step 3.
  - `crates/slicer-core/src/variable_width.rs` (packet 64's module, or created here if it has not landed): add `pub fn clip_end(thick: &mut ThickPolyline, distance_mm: f64)` porting `Polyline::clip_end` (`Polyline.cpp`) onto the per-point-width `ThickPolyline`, and `pub fn to_thick_polyline(line: &ExtrusionLine) -> ThickPolyline` porting `Arachne::to_thick_polyline` (`Arachne/utils/ExtrusionLine.hpp`: one point and one width per junction). `clip_end`'s distance argument is millimetres and the function converts it to `ThickPolyline`'s port units internally; the name `distance_mm` is the shared contract with packet 64, which calls the same function. Unit tests: a 3-point polyline clipped by half of its last segment ends at the midpoint with the last retained point's width; clipping past the first point leaves fewer than 2 points; a 3-junction `ExtrusionLine` yields 3 points with the junction widths in order. `clip_end`'s inserted terminal point takes the width of the retained point it was clipped toward — canonical leaves `width` untouched, so this is the port's stated choice for the per-point model, and it only affects the final width group (`thick_polyline_to_extrusion_paths_2`). If packet 64 already ships either function, consume it unchanged.
  - `crates/slicer-core/tests/polygon_ops_tdd.rs`: the fully-inside identity case already exists as `clip_polylines_line_fully_inside_returned_whole`; add the partial-clip identity case the plane-path source-order matching needs — a 3-point input whose middle vertex is inside and both ends outside returns a fragment containing that middle vertex bit-for-bit (no rounding, no reordering). If it fails, stop: queue row #6's source-order matching depends on it.
- New contract (exported by `slicer-core`):
  - `corner_smoothing::{CornerSmoother, sanitize_smooth_factor, smooth_polyline_corners, smooth_polylines_corners, smooth_polygons_corners}`;
  - `plane_path::{CenterOfSurface, PlanePathKind, PlanePathParams, PlanePathOutput, fill_plane_path}`;
  - `shortest_path::chain_points`;
  - `variable_width::{clip_end, to_thick_polyline}`;
  - shared with packet 64 (created by whichever lands first): `shortest_path::chain_points(&[Point2], Option<Point2>)`, `variable_width::{thick_polyline_to_extrusion_paths_2, clip_end, to_thick_polyline}`.
- Fallout: the guest rebuild only (every guest depends on `slicer-core`).
- Verify:
  - `cargo test -p slicer-core --lib corner_smoothing 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-core --lib plane_path 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-core --lib shortest_path 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-core --lib variable_width 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-core --test polygon_ops_tdd 2>&1 | tee target/test-output.log`
  - `cargo check -p slicer-core --target wasm32-unknown-unknown` (no `host-algos`)
- Done when: AC-2, AC-3 and AC-4 pass, the `clip_polylines` identity cases pass, and the wasm32 check compiles.

## Step 2: Module crates and manifests

- Objective: create the six crates as compiling modules with their manifests, and add `crosshatch-infill`'s two new tables, so the registry sees every key this packet declares.
- Surface:
  - Six new crates under `modules/core-modules/`: `monotonicline-infill`, `alignedrectilinear-infill`, `concentric-infill`, `hilbert-curve-infill`, `archimedean-chords-infill` and `octagram-spiral-infill`. Model each on packet 12's `monotonic-infill`: `Cargo.toml`, `src/lib.rs` with the porting header, the manifest named after its directory (`modules/core-modules/concentric-infill/concentric-infill.toml`), `wit-guest/{Cargo.toml,src/lib.rs}`, and a test file named after the crate with every hyphen replaced by an underscore plus `_tdd` — `monotonicline-infill` gives `tests/monotonicline_infill_tdd.rs`, `archimedean-chords-infill` gives `tests/archimedean_chords_infill_tdd.rs`. Add them to the root `Cargo.toml` workspace members.
  - Each manifest:
    - `[stage] Layer::Infill`, `reads = ["SliceIR"]`, `writes = ["InfillIR"]`;
    - `holds = ["claim:top-fill", "claim:bottom-fill", "claim:internal-solid-fill"]`;
    - `[config.schema]`: the base-key tables from `packet.spec.md` § Keys, plus:
      - `solid_infill_direction` on every module except `concentric-infill`, copying packet 12's table byte for byte;
      - `center_of_surface_pattern` on the three plane-path modules: `type = "enum"`, `values = ["each_surface", "each_model", "each_assembly"]`, `default = "each_surface"`, `group = "Infill"`, and a `description` naming `FillPlanePath::_fill_surface_single`;
      - `seam_gap` on `concentric-infill`: the table copied byte for byte from packet 64's holders if it has landed. Otherwise `type = "float_or_percent"`, `base_key = "nozzle_diameter"`, `default = "10%"`, `min = 0`, no `max`, `denied_scopes = ["tool"]`, and a `description` naming `Layer::make_fills` `loop_clipping`. `min = 0` is canonical (`PrintConfig.cpp` `PrintConfigDef::init_fff_params` declares `def->min = 0` on `seam_gap`), and `denied_scopes = ["tool"]` matches packet 64 D5 (canonical `PrintRegionConfig`). Packet 64 pins the same table (the spec's Open questions carry the annotation);
      - `resolution` on the plane-path modules, copying `classic-perimeters.toml`'s table;
      - `align_infill_direction_to_model` (`type = "bool"`) and `model_rotation_deg` (`type = "float"`) on the five modules other than `concentric-infill`, each a **reader table with no `default`** (S9: packet 11 declares the host rows, and a module `default` on a host key raises `RegistryWarning::ModuleDefaultForHostKey`), with a `description` naming `Layer::make_fills`' `params.angle += align_offset`.
  - `modules/core-modules/crosshatch-infill/crosshatch-infill.toml` (packet 12's module, declared here so AC-1's real-registry assertions run in this step's verify):
    - `sparse_infill_smooth_factor`: `type = "percent"`, `default = "0%"`, `min = 0`, `max = 100`, `group = "Infill"`, and a `description` naming `group_fills` and `FillCrossHatch::_fill_surface_single`;
    - `resolution`, copied from `classic-perimeters.toml`.
    - Step 6 adds only the read and the tests; it does not edit this manifest again. Until Step 6 lands, the key is declared but unread, which no registry gate rejects.
  - Each `from_config` reads its keys with `require_*`. Each module defines `surface_density(role) -> f64` returning `1.0`, as `packet.spec.md` § Density specifies. If ticket 221 has landed, instead add its density declarations here (copied exactly), read them in `surface_density`, and extend that module's AC with a non-default-density case.
  - `run_infill` emits nothing yet.
  - `crates/slicer-gcode/src/serialize.rs` `ORCA_CONFIG_PADDING`: delete `("seam_gap", "10%")` unless packet 64 already did, and delete `("solid_infill_direction", "45")` if it is still present. `rg -n 'seam_gap|solid_infill_direction' crates/slicer-gcode` for assertions naming the rows.
  - **Classify each new key by canonical declaration, not by the snapshot.** Read `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`) in `OrcaSlicerDocumented/src/libslic3r/` and confirm each key is added there: `center_of_surface_pattern` (`coEnum`), `seam_gap` (`coFloatOrPercent`, `min = 0`), `sparse_infill_smooth_factor` (`coPercent`, `[0, 100]`), `solid_infill_direction` (`coFloat`). `docs/ORCA_CONFIG_REFERENCE.md` is a dated snapshot (generated 2026-05-19) and lacks the first and third rows; that is staleness, **not** a rejection signal, and it never sends a canonical key to `ORCA_CONFIG_REJECTED_KEYS`. Those two `serialize` unit tests (`config_block_padding_rows_name_orca_loadable_keys`, `orca_config_rejected_keys_are_absent_from_the_reference`) only judge `ORCA_CONFIG_PADDING` rows and the entries of `ORCA_CONFIG_REJECTED_KEYS`; a registry declaration does not pass through them. Record the snapshot gap in the closure notes.
  - New `crates/slicer-config/tests/surface_filler_keys_registry_tdd.rs` (AC-1 registry half, AC-N2). `slicer-config` tests are standalone files, so check `crates/slicer-config/Cargo.toml` for `autotests` or `[[test]]` entries before relying on auto-discovery.
- Fallout: `crates/slicer-scheduler/tests/integration/manifest_ingestion_tdd.rs` `core_modules_directory_is_discoverable_and_all_load` count +6. Re-derive the count by running the test, and update its history comment. Grep for other real-module roster pins (`rg -n 'monotonic-infill' crates/*/tests`) and widen each one.
- Verify:
  - `cargo test -p slicer-scheduler --test scheduler_integration manifest_ingestion 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-config --test surface_filler_keys_registry_tdd 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-config --test registry_census_tdd 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-gcode --lib 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-runtime --test e2e slice_end_to_end 2>&1 | tee target/test-output.log` (AC-N3: padding/registry disjointness)
- Done when: AC-1, AC-N2 and AC-N3 pass.

## Step 3: `monotonicline-infill` and `alignedrectilinear-infill`

- Objective: the two `fill_lines`-based fillers.
- Surface:
  - `MonotoniclineInfill::run_infill`:
    - for each region, take the object-bbox centre via `slicer_sdk::host::object_bounds`, mapping `HostUnavailable` to `ModuleError::fatal` with a module-local named code;
    - for each held role and its polygons (as in `packet.spec.md` § Per-module notes), call `fill_surface_by_lines` with `monotonic: true`, `dont_connect: true`, `dont_adjust: false`, `density: surface_density(role)` and `angle = deg2rad(solid_infill_direction) + align_offset + layer_angle(layer_index)`, where `align_offset` is the AC-15 term (`deg2rad(model_rotation_deg)` when the alignment bool is set, else 0);
    - emit the paths in kernel order with one `OrderLockAllocator` tag per expolygon, at width `flow_to_width(units_to_mm(out.spacing_units), h)`, via `push_solid_path`.
  - `AlignedRectilinearInfill::run_infill`: the same object-centre and role loop, but calling `fill_surface_by_lines` with `monotonic: false`, `dont_connect: true`, `dont_adjust: false`, `density: surface_density(role)`, a constant `angle = deg2rad(solid_infill_direction) + align_offset`, and `order_lock: None`. **No new kernel**: the non-monotonic branch's raw segments span `OUTER_LOW`..`OUTER_HIGH` (the `−0.05·spacing` outer offset) and are exactly what this module emits. If packet 12's non-monotonic output turns out not to have that span, stop and raise it in packet 12; do not port a second line generator here.
  - Tests: AC-9, AC-10, AC-15's two arms and AC-16's two arms, with `MockHost::with_object_bounds` for the positive cases and a bare `MockHost::new()` for the `missing_object` case.
- Verify:
  - `cargo test -p monotonicline-infill --test monotonicline_infill_tdd 2>&1 | tee target/test-output.log`
  - `cargo test -p alignedrectilinear-infill --test alignedrectilinear_infill_tdd 2>&1 | tee target/test-output.log`
  - `cargo test -p monotonicline-infill --test monotonicline_infill_tdd align 2>&1 | tee target/test-output.log`
  - `cargo test -p alignedrectilinear-infill --test alignedrectilinear_infill_tdd align 2>&1 | tee target/test-output.log`
  - the same two binaries with the `missing_object` filter (AC-16)
- Done when: AC-9, AC-10, AC-15's two arms and AC-16's two `fill_lines` arms pass.

## Step 4: The three plane-path fillers

- Objective: `hilbert-curve-infill`, `archimedean-chords-infill` and `octagram-spiral-infill`.
- Surface: each `run_infill`:
  - takes the object bbox via `object_bounds`, with the same fatal mapping (AC-16);
  - insets each role polygon by `−0.5·s` (`slicer_core::polygon_ops::offset_with_miter_limit`, Miter, limit 3, as packet 12's crosshatch does);
  - translates into the object-local frame;
  - builds `PlanePathParams`: `center` from `center_of_surface_pattern` for the exposed top and bottom polygons, and `CenterOfSurface::EachSurface` for every internal-solid polygon. There is no `internal_solid` flag: canonical's `align = (params.extrusion_role == erInternalInfill)` is the **sparse** role, so it is false for `erTopSolidInfill`, `erBottomSurface` and `erSolidInfill`; and `Layer::make_fills` copies `center_of_surface_pattern` into `FillParams` only for top/bottom, so internal solid keeps the `Each_Surface` default and takes the snug box. `direction_rad = deg2rad(solid_infill_direction) + align_offset` with the AC-15 term;
  - calls `fill_plane_path`, translates back, and emits one tag per fragment via `push_solid_path`.
- Tests: AC-6, AC-7, AC-15 and the three plane-path arms of AC-16.
- Verify:
  - `cargo test -p hilbert-curve-infill --test hilbert_curve_infill_tdd 2>&1 | tee target/test-output.log`
  - `cargo test -p archimedean-chords-infill --test archimedean_chords_infill_tdd 2>&1 | tee target/test-output.log`
  - `cargo test -p octagram-spiral-infill --test octagram_spiral_infill_tdd 2>&1 | tee target/test-output.log`
  - the same three binaries with the `align` filter (AC-15) and with the `missing_object` filter (AC-16)
- Done when: AC-6, AC-7, AC-15's three plane-path arms and AC-16's three plane-path arms pass.

## Step 5: `concentric-infill`

- Objective: the Arachne concentric filler.
- Surface:
  - `slicer_sdk::concentric_internal::concentric_arachne_params(min_spacing_mm, nozzle_mm, layer_height_mm, loops_count, wall_transition_length_mm) -> ArachneParams`:
    - Create-if-absent: if packet 64 has landed **with** this builder, consume it unchanged. If it has landed **without** it, add the builder beside `fill_concentric_internal` and re-point that function at it, leaving its fields, arithmetic and behaviour identical, then re-run packet 64's module tests to prove nothing changed. If this packet lands first, create it and packet 64 calls it. Neither packet owns it.
    - The returned `ArachneParams` carries `wall_sequence = WallSequence::InnerOuter` (packet 64's D4 table takes no wall-sequence argument; `InnerOuter` is `ArachneParams::default()`'s value in `crates/slicer-core/src/arachne/pipeline.rs`). AC-8 asserts it by name, so do not leave it at a different value "because concentric ignores it".
  - `ConcentricInfill::run_infill`:
    - Take the object bbox centre via `object_bounds` (`HostUnavailable` is fatal).
    - Per held role and inset expolygon:
      - offset by `+s/2` and compute `loops_count`;
      - call `generate_arachne_walls` with `concentric_arachne_params(s, nozzle, h, loops_count, 1.0·nozzle)`, and take the first tuple element only;
      - convert each returned `slicer_ir::ExtrusionLine` with `slicer_core::variable_width::to_thick_polyline` (canonical `Arachne::to_thick_polyline`): one point and one width per junction;
      - for a closed line, start it nearest the previous path's end (`start_at_index`, `last_pos` updated after every path, initially the object centre);
      - `slicer_core::variable_width::clip_end(seam_gap)`, where `≤ 0` clips nothing, and drop paths with fewer than 2 points (canonical `is_valid()`). The argument is millimetres; `clip_end` converts to the port units `ThickPolyline` stores;
      - under `Default`, reorder with `chain_points(first points, None)`, per expolygon;
      - convert widths with `thick_polyline_to_extrusion_paths_2`;
      - emit with one tag per expolygon.
    - A percent `seam_gap` reaching the module is a fatal `ModuleError`.
  - Tests: AC-8, including the `seam_gap` non-default cases and the two-expolygon lock/tag cases, plus AC-16's `concentric-infill` arm (bare `MockHost::new()`).
- Verify: `cargo test -p concentric-infill --test concentric_infill_tdd 2>&1 | tee target/test-output.log` and the same binary with the `missing_object` filter
- Done when: AC-8 and AC-16's `concentric-infill` arm pass.

## Step 6: Crosshatch corner smoothing

- Objective: make `sparse_infill_smooth_factor` live on packet 12's `crosshatch-infill`.
- Surface:
  - `modules/core-modules/crosshatch-infill/crosshatch-infill.toml`: **no edit here.** `sparse_infill_smooth_factor` (percent, `"0%"`, `[0, 100]`, `group = "Infill"`) and `resolution` are declared at Step 2, so AC-1's real-registry assertions can run in that step's verify. Confirm both tables are present and unchanged before wiring the read; if either is missing, fix Step 2 rather than re-declaring it here.
  - `CrossHatchInfill::from_config` / `run_infill`: read the key with `slicer_ir::ConfigView::require_abs_value("sparse_infill_smooth_factor", 100.0)` — `require_float` fails on a `ConfigValue::Percent`, because `ConfigView::get_float` returns `None` for it (`crates/slicer-ir/src/slice_ir.rs`) — then scale by `0.01`. After translating by `bb.min` and before the clip, call `slicer_core::corner_smoothing::smooth_polylines_corners(…, factor, scale_(resolution))` at the module's 1 nm scale. If packet 11's `multiline_fill` call already exists in `CrossHatchInfill::run_infill`, place the smoothing call before it, which is canonical's order. Do not declare `fill_multiline` or either alignment key here: packet 11 owns all three on this module.
  - Tests: AC-5 in `modules/core-modules/crosshatch-infill/tests/crosshatch_infill_tdd.rs`, test names containing `smooth`.
- Verify:
  - `cargo test -p crosshatch-infill --test crosshatch_infill_tdd 2>&1 | tee target/test-output.log` (the existing AC-7 tests of packet 12 stay green at factor 0)
- Done when: AC-5 passes, and packet 12's crosshatch tests are unchanged and green.

## Step 7: Registration, claim scope, parity and e2e

- Objective: integrate the six modules and prove them through dispatch.
- Surface:
  - `crates/slicer-integrated-modules/Cargo.toml` and `src/lib.rs`: six optional deps and features, `manifest_const!` and `integrated_registry!` entries, and the `#[cfg(not(feature = …))]` arms, following packet 12's entries.
  - `crates/pnp-cli/Cargo.toml`: six `integrated-…` passthrough features, one per module and named `integrated-` plus the crate name (`integrated-concentric-infill`), for `xtask/src/dist.rs` `verify_integrated_feature_coverage`.
  - `crates/slicer-runtime/tests/contract/native_infill_claim_resolution_tdd.rs`: the AC-11 arms.
  - New `crates/slicer-runtime/tests/contract/integrated_parity_surface_fillers_tdd.rs` (AC-12), with a `mod` line in `crates/slicer-runtime/tests/contract/main.rs`.
  - New `crates/slicer-runtime/tests/e2e/surface_filler_holders_tdd.rs` (AC-13, AC-14), with a `mod` line in `crates/slicer-runtime/tests/e2e/main.rs`.
  - `crates/slicer-scheduler/tests/integration/claim_holder_validation_tdd.rs`: the AC-N1 cases.
- Verify:
  - `cargo xtask build-guests; cargo xtask build-guests --check; echo "exit=$?"` (expect `0`)
  - `cargo test -p slicer-runtime --test contract native_infill_claim_resolution 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-runtime --test contract integrated_parity_surface_fillers 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-runtime --test e2e surface_filler_holders 2>&1 | tee target/test-output.log` (AC-14 needs packet 21 Steps 1–2)
  - `cargo test -p slicer-scheduler --test scheduler_integration claim_holder_validation 2>&1 | tee target/test-output.log`
- Done when: AC-11 to AC-16 and AC-N1 pass.

## Step 8: Docs, differential and closure

- Surface: every bullet in `packet.spec.md` § Docs impact; then `cargo xtask gen-config-docs`. Run the Rule 8 differential and paste its table into the closure record.
- Verify:
  - `cargo xtask gen-config-docs --check`
  - `cargo build --workspace`
  - `cargo check --workspace --all-targets`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo xtask check-fmt`, `cargo xtask check-literals`, `cargo xtask check-test-quality --report`
- Done when: every Verification item in `packet.spec.md` is green and the Rule 8 table is recorded.
