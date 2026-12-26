# Implementation Plan: orca-feature-gaps_31_seam-scarf-joint-emitter

Execute steps in order. Keep zero new typed fields on `ResolvedConfig` (`RegionMapIR` layout untouched) and zero `GCodeIR` schema changes. Do **not** edit `machine-gcode-emit.toml`. Re-derive `DEV-###` and `HOST_RUNTIME_KEYS` counts from disk at point of use.

## Step 1 — Declare the 17 `HOST_RUNTIME_KEYS` rows, coordinate `seam_gap`, and delete padding twins

1. Re-check on disk whether `orca-feature-gaps_14_top-bottom-surface-keys` or `orca-feature-gaps_64_narrow-internal-solid-concentric` has already landed `seam_gap`.
   - If neither has landed: add `seam_gap` (`float_or_percent`, `base_key = "nozzle_diameter"`, `default = "10%"`, `min: Some(0.0)`, no `max`, `denied_scopes: &["tool"]`, `VectorScope::None`) to `HOST_RUNTIME_KEYS` in `crates/slicer-ir/src/resolved_config.rs` and delete `("seam_gap", "10%")` from `ORCA_CONFIG_PADDING` in `crates/slicer-gcode/src/serialize.rs`.
   - If either has landed: verify the registry entry matches identically, promote/strip module-level `default = "10%"` if moving to `HOST_RUNTIME_KEYS` (avoiding `ModuleDefaultForHostKey`), and confirm `("seam_gap", "10%")` is already absent from `ORCA_CONFIG_PADDING`.
2. Append the remaining 16 `HostRuntimeKey` entries from `packet.spec.md` § Key schema table to `HOST_RUNTIME_KEYS` in `crates/slicer-ir/src/resolved_config.rs` (`VectorScope::None`, zero `declare_resolved_config!` edits). Do **not** declare `has_scarf_joint_seam`.
3. Delete the 11 remaining active padding rows from `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`): `seam_slope_type`, `seam_slope_conditional`, `scarf_angle_threshold`, `scarf_overhang_threshold`, `scarf_joint_flow_ratio`, `seam_slope_entire_loop`, `seam_slope_min_length`, `seam_slope_steps`, `seam_slope_inner_walls`, `wipe_on_loops`, `wipe_before_external_loop`. Keep residual `("has_scarf_joint_seam", "0")`.
4. Add matching rows to `docs/config/host-keys.toml`, update `crates/slicer-config/tests/registry_census_tdd.rs` (re-derive `HOST_RUNTIME_KEYS.len()`), and update `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs`.
5. Run `cargo xtask gen-config-docs` and verify:
   - `cargo test -p slicer-config --test registry_census_tdd --test typed_scope_ingestion_tdd 2>&1 | tee target/test-output.log && rg 'test result: ok\. [1-9]' target/test-output.log`
   - `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock_tdd 2>&1 | tee target/test-output.log && rg 'test result: ok\. [1-9]' target/test-output.log`
   - `cargo test -p slicer-runtime --test e2e -- slice_end_to_end_tdd 2>&1 | tee target/test-output.log && rg 'test result: ok\. [1-9]' target/test-output.log`

## Step 2 — Read remaining oracle constants & build `seam_gap` clip, gates, and `ExtrusionLoopSloped` ramp (TDD)

1. Verify `slope_inner_outer_wall_gap` in `OrcaSlicerDocumented/src/libslic3r/ExtrusionEntity.cpp` and `wipe_on_loops_destination` / `offset_wipe_path_toward_support` in `src/libslic3r/GCode/WipePathHelpers.cpp` (cite by file + function name, never line numbers).
2. Create `crates/slicer-gcode/tests/seam_scarf_joint_emission_tdd.rs` with failing tests first:
   - `default_path_clips_gap_no_scarf` (AC-2)
   - `slope_type_and_inner_walls_gate` (AC-3)
   - `conditional_gates_smoothness_and_overhang` (AC-4)
   - `slope_ramp_geometry_and_z_mapping` (AC-5)
   - `out_of_range_and_unknown_enum_reject` (AC-N1)
   - `locked_paths_bypass_all_seam_transforms` (AC-N2)
3. Create a focused internal helper module `crates/slicer-gcode/src/scarf.rs` (wired via `mod scarf;` in `crates/slicer-gcode/src/lib.rs`) implementing:
   - `SeamScarfConfig` parsing and validation (strict `seam_slope_type` enum, bounds checks for all ranged keys naming the key).
   - `loop_is_smooth(points, angle_threshold_rad, min_arm_length_mm)` porting `ExtrusionLoop::is_smooth` (`ExtrusionEntity.cpp`).
   - `overhang_exceeds_threshold(points, threshold_pct)` using the documented `Point3WithWidth::overhang_quartile` conservative mapping.
   - `clip_loop_end_mm(points, clip_mm)` for non-sloped `seam_gap` loop clipping.
   - `build_sloped_loop(points, role, seam_gap_mm, cfg, height_delta_mm)` porting `ExtrusionLoopSloped` (recursive midpoint subdivision to `slope_max_segment_length`, `start_slope_ratio` clamped `<= 0.99`, `clip_end(seam_gap)`, `clip_front(2 * seam_gap)` / inner-wall ratio).
4. Wire `scarf.rs` into `DefaultGCodeEmitter::emit_instance` (`crates/slicer-gcode/src/emit.rs`):
   - Validate upfront in `emit_gcode_for`.
   - Bypass completely when `entity.path.order_lock.is_some()`.
   - Emit sloped vertices directly into `GCodeCommand::Move { x, y, z: Some(lerp(layer_z - height_delta, layer_z, z_ratio)), e, f, role }`.
5. Verify:
   - `cargo test -p slicer-gcode --test seam_scarf_joint_emission_tdd 2>&1 | tee target/test-output.log && rg 'test result: ok\. [1-9]' target/test-output.log`

## Step 3 — Sloped E arithmetic, shared flow factor (ticket 215), and `scarf_joint_speed` cap (TDD)

1. Add failing tests to `crates/slicer-gcode/tests/seam_scarf_joint_emission_tdd.rs`:
   - `sloped_e_and_flow_ratio` (AC-6: exact 2D XY length × `e_ratio` × `scarf_joint_flow_ratio`)
   - `scarf_speed_caps_without_raising` (AC-7: `50%`, absolute `20`, `200%` never exceeds role speed)
2. In `crates/slicer-gcode/src/emit.rs` + `crates/slicer-gcode/src/scarf.rs`:
   - Add `sloped_flow_factor_multiplier(role, is_sloped, scarf_joint_flow_ratio)` structured as canonical `GCode::_extrude`'s mutually-exclusive flow-ratio branch so ticket `215` extends it directly without duplication.
   - Compute `e_delta` using **2D XY** segment length `d_xy` multiplied by `e_ratio * flow_factor` on sloped moves (no `dz` double-counting).
   - Cap sloped `OuterWall`/`InnerWall` speed via `min(role_speed, scarf_joint_speed_abs)` before `feedrate_from_base_mm_per_s` (ADR-0072). Do **not** add `scarf_joint_speed` to `SPEED_KEYS`.
3. Verify:
   - `cargo test -p slicer-gcode --test seam_scarf_joint_emission_tdd 2>&1 | tee target/test-output.log && rg 'test result: ok\. [1-9]' target/test-output.log`

## Step 4 — `wipe_before_external_loop`, `wipe_on_loops`, `wipe_inward`, and `role_based_wipe_speed` (TDD)

1. Add failing tests to `crates/slicer-gcode/tests/seam_scarf_joint_emission_tdd.rs`:
   - `loop_wipes_at_boundaries` (AC-8)
   - `wipe_inward_offsets_toward_inner_wall` (AC-9, verifying actual `paths.front().width` distinct from config default)
   - `wipe_speed_and_coincidence` (AC-10)
2. In `crates/slicer-gcode/src/scarf.rs` and `crates/slicer-gcode/src/emit.rs`:
   - Implement `wipe_before_external_loop_point` (touching-line test over layer perimeter entities).
   - Implement `wipe_on_loops_destination` (mirroring `WipePathHelpers.cpp`).
   - Implement emission-order `WipeInwardSupport` accumulator (inner walls + earlier printed walls per region) and `offset_wipe_path_toward_support` (clamping `min(requested, actual_outer_width)`).
   - Expose `effective_wipe_speed_mm_s(role_speed, wipe_speed, role_based_wipe_speed)` and wire it into packet `23`'s `calculate_wipe_retraction_lengths` (if packet `23` is landed; otherwise guard coincidence precedence via a layer-local flag that packet `23` consumes).
3. Verify:
   - `cargo test -p slicer-gcode --test seam_scarf_joint_emission_tdd --test gcode_emit_tdd 2>&1 | tee target/test-output.log && rg 'test result: ok\. [1-9]' target/test-output.log`

## Step 5 — Deviation row, fixture re-baseline (for live `seam_gap` 10% default), Rule 8 differential, and closure gates

1. Inspect any existing `crates/slicer-gcode` fixture diffs caused by default `seam_gap = 10%` clipping; update only fixtures whose exact measured delta equals the gap clip (document every fixture delta in closure notes).
2. Re-derive next free `DEV-###` in `docs/DEVIATION_LOG.md` and append one row documenting the `overhang_quartile` approximation for `scarf_overhang_threshold` (pending continuous `seam_overhang` follow-up ticket) and any `Layer::is_perimeter_compatible` finding.
3. Run the Rule 8 live differential against `orca-slicer.exe` (`C:\Program Files\OrcaSlicer`, presets from `target/orca-vendor`) on smooth cylinder + sharp cube models across all non-default cases and record binary version + table in closure notes (no committed goldens).
4. Run gates:
   - `cargo check --workspace --all-targets`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo xtask check-fmt`
   - `cargo xtask check-literals`
   - `cargo xtask check-test-quality`
   - `cargo xtask gen-config-docs --check`
   - `cargo test -p slicer-runtime --test e2e -- slice_end_to_end_tdd 2>&1 | tee target/test-output.log && rg 'test result: ok\. [1-9]' target/test-output.log`
   - Closure gate: `cargo xtask test --summary --workspace`
5. Update `packet.spec.md` front matter to `status: implemented` and append any `## Deviations`.
