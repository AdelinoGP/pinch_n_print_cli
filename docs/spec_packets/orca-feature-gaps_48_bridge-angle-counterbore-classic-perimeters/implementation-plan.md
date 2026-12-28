# Implementation Plan: Counterbore hole bridging (`_48(b)`)

**Ordering.** 0 (preflight & oracle constants) → 1 (`HOST_RUNTIME_KEYS` entry) → 2 (counterbore classification helper) → 3 (wire into `commit_shell_classification_builtin` after `classify_unsupported_bridges_in_slices`) → 4 (unit & executor tests, incl. un-EFC footprint check) → 5 (Rule 8 live differential, docs & closure gates).

No WIT change and no guest WASM rebuild are required for this packet.

**Canonical oracle to read before coding (Authoring Rule 8).** `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`:
- `src/libslic3r/PerimeterGenerator.cpp` — `PerimeterGenerator::process_no_bridge`
- `src/libslic3r/PrintConfig.cpp` — `PrintConfigDef::init_fff_params`
- `src/libslic3r/PrintObject.cpp` — `PrintObject::detect_surfaces_type` (upper-layer `chbFilled` deferral check)
- `src/libslic3r/Layer.cpp` — `Layer::make_perimeters` (recovery deferral check)
Cite by file + function only, never line numbers.

## Rule 8 differential (closure evidence at `/swarm` time)

Compare `pnp_cli` against `C:\Program Files\OrcaSlicer\orca-slicer.exe` (version from G-code header) using `target/orca-vendor` presets (`--arrange=0` mandatory).

Synthetic 3MF models:
1. Stepped counterbore block: lower slab with 12 mm cavity, upper slab with 6 mm through-hole centered in the cavity (hole wall unsupported).
2. Supported-hole block: through-hole continuous from layer 0 through upper slab (hole wall supported).
3. Hole-free overhang ledge.

Cases:
- `--counterbore_hole_bridging none`
- `--counterbore_hole_bridging partiallybridge`
- `--counterbore_hole_bridging sacrificiallayer`

Compare layer bridge extrusion footprints, hole interior coverage (covered in `sacrificiallayer`, open in `partiallybridge` and `none`), and supported-hole invariance. Paste table into closure record; file a ticket if binary and oracle disagree.

## Step 0: Preflight

- [x] Read `BRIDGE_INFILL_MARGIN` definition in `OrcaSlicerDocumented` and confirm exact value in mm (convert using `slicer_ir::UNITS_PER_MM` / `mm_to_units()`).
- [x] Verify `counterbore_hole_bridging` has no `ORCA_CONFIG_PADDING` row (`crates/slicer-gcode/src/serialize.rs`) and confirm `bridge_angle` stays untouched here (ticket 221).
- [x] Confirm on a stepped-hole fixture what `classify_unsupported_bridges_in_slices` currently emits (expected: unsupported rim only, hole interior empty).
- [x] Re-derive `max(DEV-*)` in `docs/DEVIATION_LOG.md`.

## Step 1: `HOST_RUNTIME_KEYS` entry

Files: `crates/slicer-ir/src/resolved_config.rs` (`HOST_RUNTIME_KEYS`).

- [x] Add `counterbore_hole_bridging` (`field_type: "string"`, default `"none"`, object-capable `denied_scopes`).
- [x] Add AC-1 test (and confirm zero `ModuleDefaultForHostKey` warnings).

## Step 2: Counterbore algorithm

Files:
- `crates/slicer-core/src/algos/counterbore_bridge.rs` (new, with AGPLv3 porting header, ungated or `host-algos` matching `prepass_slice.rs` dependencies)
- `crates/slicer-core/src/algos/mod.rs`

- [x] Implement `sacrificiallayer` (`chbFilled`) and `partiallybridge` (`chbBridges`) branches faithfully from `PerimeterGenerator::process_no_bridge`, using `slicer_core::polygon_ops` primitives and `SliceIR::object_reference_footprint` as `lower_slices`.
- [x] Keep `bridge_anchor_offset = min(BRIDGE_INFILL_MARGIN, perimeter_spacing, ext_perimeter_width)`.

## Step 3: Wire into `commit_shell_classification_builtin`

Files: `crates/slicer-runtime/src/slice_postprocess_prepass.rs`.

- [x] Call the counterbore pass immediately after `classify_unsupported_bridges_in_slices` and before Pass 1/2 shell classification, `convert_small_sparse_islands`, `update_external_bridge_orientation`, and `gate_internal_bridge_sites`.
- [x] Resolve `counterbore_hole_bridging` per region via `RegionMapIR::config_for(&key)`.

## Step 4: Tests (AC-2 through AC-N2)

Files:
- Unit tests in `crates/slicer-runtime/src/slice_postprocess_prepass.rs` (or `crates/slicer-runtime/tests/unit/`)
- Executor tests in `crates/slicer-runtime/tests/executor/counterbore_bridging_tdd.rs` (registered with `mod` line in `crates/slicer-runtime/tests/executor/main.rs`)

- [x] Implement AC-2, AC-3, AC-4, AC-5, AC-6, AC-N1, AC-N2 following `docs/22_test_quality.md`.

## Step 5: Rule 8 differential, docs & closure gates

- [x] Run Rule 8 live differential against `orca-slicer.exe` and record table.
- [x] Run `cargo xtask gen-config-docs`, append `DEV-###` row (re-derived) for D3 deferrals, update tier/packet assets.
- [x] Run every verification command in `packet.spec.md` §Verification, then `cargo xtask test --summary --workspace`.
