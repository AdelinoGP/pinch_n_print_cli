# Implementation Plan: Object-level shell and infill-combination planning

**Ordering.** 0 (preflight) → **Half A**: 1 (`HOST_RUNTIME_KEYS` + `check_layer_id_pattern` + vertical/horizontal shell modes in `commit_shell_classification_builtin`) → 2 (Half A tests & default-output re-baseline check) → **Half B**: 3 (`HOST_RUNTIME_KEYS` + `SlicedRegion` fields + `SliceIR` minor bump + `slice-region-view` WIT/SDK/host) → 4 (`combine_infill` grouping pass in `commit_shell_classification_builtin` + partition clip) → 5 (propagate to `rectilinear-infill`, `gyroid-infill`, `lightning-infill`, audit `wave-overhangs`) → 6 (Rule 8 live differential, docs & closure gates).

Half A touches no guest WASM and no IR schema. Half B modifies `crates/slicer-schema/wit/deps/ir-types.wit`, so every Tier-2 guest rebuilds via `cargo xtask build-guests` and freshness is checked by exit code (`0`).

**Canonical oracle to read before coding (Authoring Rule 8).** `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`:
- `src/libslic3r/PrintConfig.cpp` — `PrintConfigDef::init_fff_params`
- `src/libslic3r/PrintObject.cpp` — `PrintObject::discover_vertical_shells`, `PrintObject::discover_horizontal_shells`, `PrintObject::combine_infill`
- `src/libslic3r/utils.cpp` — `check_layer_id_pattern`
Cite by file + function only, never line numbers.

## Rule 8 differential (closure evidence at `/swarm` time)

Compare `pnp_cli` against `C:\Program Files\OrcaSlicer\orca-slicer.exe` (version from G-code header) using `target/orca-vendor` presets (`--arrange=0` mandatory).

Synthetic 3MF models:
1. Sloped wedge (45° top slope over sparse infill).
2. 5-layer 20 × 20 × 1.0 mm box (0.2 mm layers, 0.4 mm nozzle).
3. 8-layer 20 × 20 × 1.6 mm box (0.2 mm layers, 0.4 mm nozzle, 15% sparse infill).

Cases:
- Half A: `--ensure_vertical_shell_thickness ensure_all` vs `none` on wedge (compare solid-infill Z bands); `--extra_solid_infills 3` and `2#2` on 5-layer box (compare solid-infill layers).
- Half B: `--infill_combination=1 --infill_combination_max_layer_height=100%` vs `0.2` vs `--infill_combination=0` on 8-layer box (compare sparse-infill layer Zs, extrusion widths/heights, and unchanged wall layer heights).

Paste command, versions, models, and port-vs-Orca table into the closure record. Record any oracle/binary disagreement and file a ticket.

## Step 0: Preflight

- [ ] Confirm none of the 4 keys exists in `crates/slicer-gcode/src/serialize.rs` (`ORCA_CONFIG_PADDING`) or `crates/slicer-ir/src/resolved_config.rs` (`HOST_RUNTIME_KEYS`).
- [ ] Re-derive current `CURRENT_SLICE_IR_SCHEMA_VERSION` (`crates/slicer-ir/src/slice_ir.rs`) and `max(DEV-*)` (`docs/DEVIATION_LOG.md`).
- [ ] Verify whether ticket 221 (`top_shell_thickness`/`bottom_shell_thickness`, `interface_shells`) has touched `crates/slicer-runtime/src/slice_postprocess_prepass.rs` and reconcile cleanly.

## Step 1 (Half A): `HOST_RUNTIME_KEYS` + `extra_solid_infills` + `ensure_vertical_shell_thickness`

Files:
- `crates/slicer-ir/src/resolved_config.rs` (`HOST_RUNTIME_KEYS`: add both keys, zero struct-field changes)
- `crates/slicer-core/src/algos/shell_pattern.rs` (or module inside `crates/slicer-runtime/src/slice_postprocess_prepass.rs`) for `check_layer_id_pattern`
- `crates/slicer-runtime/src/slice_postprocess_prepass.rs` (`commit_shell_classification_builtin`)

Tasks:
- [ ] Register both keys in `HOST_RUNTIME_KEYS` with canonical defaults (`"ensure_all"`, `""`), enum validation on `ensure_vertical_shell_thickness`, and object-capable `denied_scopes`.
- [ ] Implement `check_layer_id_pattern` matching canonical `utils.cpp::check_layer_id_pattern`.
- [ ] Execute `extra_solid_infills` conversion before the `evstAll` bypass inside `commit_shell_classification_builtin`, after packet 60's `classify_unsupported_bridges_in_slices`.
- [ ] Gate vertical-shell projection and horizontal-shell scattering on `ensure_vertical_shell_thickness` (`none` / `ensure_critical_only` / `ensure_moderate` / `ensure_all`). Keep locked infill paths untouched.

## Step 2 (Half A): Tests & default re-baseline

- [ ] Add unit tests for AC-1, AC-2, AC-3, AC-N1, and locked-path invariance (Half A portion of AC-N3).
- [ ] Measure default-config delta across existing sloping-wall fixtures; re-baseline only canonical-direction deltas (AGENTS.md §Test Discipline).

## Step 3 (Half B): `HOST_RUNTIME_KEYS`, `SlicedRegion` carrier, `SliceIR` bump, WIT/SDK/host

Files:
- `crates/slicer-ir/src/resolved_config.rs` (`infill_combination`, `infill_combination_max_layer_height`)
- `crates/slicer-ir/src/slice_ir.rs` (`SlicedRegion` additive `#[serde(default)]` fields + `CURRENT_SLICE_IR_SCHEMA_VERSION` minor bump)
- `crates/slicer-ir/tests/ir_tests.rs` (`bridge_detector_schema_versions_are_constant_sourced` pin + JSON backward-decode test)
- `crates/slicer-schema/wit/deps/ir-types.wit` (`slice-region-view` additive accessors)
- `crates/slicer-sdk/src/views.rs`, `crates/slicer-wasm-host/src/{host.rs,dispatch.rs,marshal/in_.rs,marshal/native.rs}`
- `crates/slicer-runtime/tests/contract/wit_drift_detection_tdd.rs` (if pinning `slice-region-view`)

Tasks:
- [ ] Add both Half B keys to `HOST_RUNTIME_KEYS` (`false`, `"100%"`, `min = 0.0`).
- [ ] Add additive `#[serde(default)]` combined-sparse fields to `SlicedRegion` and update exhaustive production literals (`cargo xtask check-literals` for test literals).
- [ ] Expose read-only accessors on `slice-region-view`, SDK view, and WASM/native marshalling.
- [ ] Run `cargo xtask build-guests && cargo xtask build-guests --check`.

## Step 4 (Half B): `combine_infill` grouping pass & partition invariant

Files:
- `crates/slicer-runtime/src/slice_postprocess_prepass.rs` (`commit_shell_classification_builtin`, after `convert_small_sparse_islands`)
- `crates/slicer-runtime/src/region_partition.rs` (`sync_perimeter_infill_areas_into_slice`)

Tasks:
- [ ] Implement canonical `PrintObject::combine_infill` grouping pass using `RegionMapIR::config_for`, skipping `global_layer_index == 0`, preserving wall heights and locked infill paths.
- [ ] Clip combined sparse areas to wall inset `W` in `sync_perimeter_infill_areas_into_slice` keeping the five fill buckets disjoint.
- [ ] Add tests for AC-4, AC-5, AC-7, AC-N2, AC-N3.

## Step 5 (Half B): Propagate to every sparse `Layer::Infill` holder

Files:
- `modules/core-modules/rectilinear-infill/src/lib.rs`
- `modules/core-modules/gyroid-infill/src/lib.rs`
- `modules/core-modules/lightning-infill/src/{planning_input.rs,preparation.rs}`
- `modules/core-modules/wave-overhangs/src/lib.rs` (audit + regression test confirming non-scaling)

Tasks:
- [ ] Emit combined sparse areas using the combined height metadata (updating flow/volume calculation and skipping voided lower areas) while emitting uncombined remainders at `effective_layer_height`.
- [ ] Add AC-6 tests in all three sparse holders and verify `wave-overhangs`.
- [ ] Rebuild guests: `cargo xtask build-guests && cargo xtask build-guests --check`.

## Step 6: Rule 8 differential, docs & closure gates

- [ ] Run Rule 8 live differential against `orca-slicer.exe` and record table.
- [ ] Update `docs/02_ir_schemas.md`, `docs/03_wit_and_manifest.md`, run `cargo xtask gen-config-docs`, and append any `DEV-###` row (re-derived).
- [ ] Run all verification commands in `packet.spec.md` §Verification, then `cargo xtask test --summary --workspace`.
