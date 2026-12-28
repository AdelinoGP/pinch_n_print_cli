# Implementation Plan: Coupled XY + elephant-foot compensation (`com.core.slice-compensation`)

**Ordering.** 0 (preflight & padding/key check) → 1 (ensure `slice-postprocess-view.region-config` from `_43` D1 exists) → 2 (ungated `elephant_foot` & `xy_size_compensation` kernels) → 3 (`com.core.slice-compensation` WASM module + delete 4 `ORCA_CONFIG_PADDING` twins) → 4 (executor tests incl. un-EFC footprint, paint split, modifier exclusion & soft ordering) → 5 (Rule 8 live differential, docs & closure gates).

Every `cargo test` tees to `target/test-output.log` with a non-zero pass count (`rg 'test result: ok\. [1-9]' target/test-output.log`). Rebuild guests via `cargo xtask build-guests` and verify `cargo xtask build-guests --check` exit code `0`.

**Canonical oracle to read before coding (Authoring Rule 8).** `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`:
- `src/libslic3r/PrintObjectSlice.cpp` — `PrintObject::slice_volumes`, `PrintObject::_shrink_contour_holes`
- `src/libslic3r/ElephantFootCompensation.cpp` — `elephant_foot_compensation`
- `src/libslic3r/PrintConfig.cpp` — `PrintConfigDef::init_fff_params`
Cite by file + function only, never line numbers.

## Rule 8 differential (closure evidence at `/swarm` time)

Compare `pnp_cli` against `C:\Program Files\OrcaSlicer\orca-slicer.exe` (version from G-code header) using `target/orca-vendor` presets (`--arrange=0` mandatory).

Synthetic 3MF models:
1. 20 × 20 × 2 mm block with a concentric 8 mm through-hole and a 2 mm-wide side rib.
2. Two overlapping/touching regions in one multi-material/multi-part object (10 mm squares overlapping by 2 mm).

Cases:
- Default (`0`, `1`, `0`, `0`) — unchanged footprints.
- `--elefant_foot_compensation 0.2 --elefant_foot_compensation_layers 3` — verify layer 0/1/2 taper, rib width reduction < 0.4 mm, layer 1 emits **no** spurious bridge/overhang lip.
- `--xy_contour_compensation 0.25 --xy_hole_compensation 0.25` — verify outer contour grows +0.25 mm/side and hole aperture grows +0.25 mm/side.
- Coupled: `--xy_contour_compensation 0.1 --xy_hole_compensation -0.1 --elefant_foot_compensation 0.2 --elefant_foot_compensation_layers 2` — verify EFC applies on top of post-XY footprint and `uncompensated_polygons` equals post-XY footprint.
- Raft: `--raft_layers 2 --elefant_foot_compensation 0.2 --xy_contour_compensation 0.1` — verify EFC disabled and XY still applied.

Paste command, versions, models, and port-vs-Orca table into closure record; file a ticket if binary and oracle disagree.

## Step 0: Preflight

- [x] Confirm the exact 4 padding twins in `crates/slicer-gcode/src/serialize.rs` (`xy_hole_compensation`, `xy_contour_compensation`, `elefant_foot_compensation`, `elefant_foot_compensation_layers`).
- [x] Confirm exact config-view key names for raft layers (`support_raft_layers` vs `raft_layers`), `slice_closing_radius`, and `outer_wall_line_width`.
- [x] Check whether `MeshObjectView.paint_layers` already exposes both MM-painted and fuzzy-skin-painted flags for canonical's XY suppression check (file Rule 9 follow-up ticket if not).
- [x] Check `slicer_core::polygon_ops::offset` sign convention for clockwise holes inside `ExPolygon` before writing `_shrink_contour_holes`.
- [x] Re-derive `max(DEV-*)` in `docs/DEVIATION_LOG.md`.

## Step 1: Ensure `slice-postprocess-view.region-config` exists

- [x] Reuse `_43` D1's `slice-postprocess-view.region-config` if already landed; otherwise implement `_43` Step 1 once here.

## Step 2: Ungated pure kernels

Files:
- `crates/slicer-core/src/algos/elephant_foot.rs` (new, AGPLv3 porting header)
- `crates/slicer-core/src/algos/xy_size_compensation.rs` (new, AGPLv3 porting header)
- `crates/slicer-core/src/algos/mod.rs` (ungated `pub mod` lines)
- `crates/slicer-core/tests/algo_elephant_foot_tdd.rs` (ungated)
- `crates/slicer-core/tests/algo_xy_size_compensation_tdd.rs` (ungated)

Tasks:
- [x] Port `elephant_foot_compensation` using `slicer_ir::UNITS_PER_MM` / `mm_to_units()` and `slicer_core::polygon_ops`.
- [x] Port `_shrink_contour_holes` and coupled single-/multi-region layer logic, skipping `MODIFIER_FOOTPRINT_REGION_ID` (`crates/slicer-ir/src/region_id.rs`).
- [x] Write AC-2, AC-3, AC-4 tests with hand-computed expectations.
- [x] Verify bare `cargo test -p slicer-core --test algo_elephant_foot_tdd --test algo_xy_size_compensation_tdd` passes non-zero tests.

## Step 3: Core WASM module `com.core.slice-compensation` + delete padding twins

Files:
- `modules/core-modules/slice-compensation/{Cargo.toml,slice-compensation.toml,src/lib.rs}`
- `modules/core-modules/slice-compensation/tests/{slicer_module_binding_tdd.rs,slice_compensation_tdd.rs}`
- `crates/slicer-gcode/src/serialize.rs` (delete the 4 `ORCA_CONFIG_PADDING` rows!)
- Guest discovery / workspace registration matching sibling core modules.

Tasks:
- [x] Manifest sets `[stage] id = "PrePass::SliceTransform"`, `[module] priority = 200`, `[compatibility] after = ["com.core.conical-overhang"]`, empty `holds`/`requires`, `reads`/`writes = ["SliceIR"]`, and declares all 4 keys at canonical defaults and `min` bounds.
- [x] Implement `PrepassModule::run_slice_transform`: read per-region config from `regions.region_config(&key)`, resolve `min_contour_width` via `slicer_core::flow::{resolve_role_width, line_width_to_spacing}` (returning fatal `ModuleError` on `NegativeSpacingError`), run coupled XY + EFC pass, emit `set_uncompensated_polygons` on EFC layers and `set_polygons` on mutated regions.
- [x] Delete the 4 `ORCA_CONFIG_PADDING` twins in `crates/slicer-gcode/src/serialize.rs` in the **same commit**.
- [x] Write AC-1, AC-5, AC-7, AC-N1, AC-N2, AC-N3 tests.
- [x] Run `cargo xtask build-guests && cargo xtask build-guests --check`.

## Step 4: Executor integration tests

Files:
- `crates/slicer-runtime/tests/executor/slice_compensation_tdd.rs` (register `mod` in `crates/slicer-runtime/tests/executor/main.rs`)

Tasks:
- [x] AC-6: coupled taper + `uncompensated_polygons` + zero spurious rim in `OverhangAnnotation`, `ShellClassification` (`classify_unsupported_bridges_in_slices`), and `SupportAnalysis` (with and without `PaintSegmentation` split).
- [x] AC-8: `ConfigScope::Object` isolation, `MODIFIER_FOOTPRINT_REGION_ID` exclusion, soft ordering after `com.core.conical-overhang` (when both loaded and when conical overhang unloaded), and WASM == native parity.

## Step 5: Rule 8 differential, docs & closure gates

- [x] Run Rule 8 live differential against `orca-slicer.exe` and record table.
- [x] Run `cargo xtask gen-config-docs`, update tier/packet assets (`_51` superseded by `_49`), append `DEV-###` row (re-derived) if needed.
- [x] Run all verification commands in `packet.spec.md` §Verification, then `cargo xtask test --summary --workspace`.
