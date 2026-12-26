# Implementation Plan: Hole-to-polyhole (`com.core.polyhole`)

**Ordering.** 0 (preflight & padding check) → 1 (ensure `slice-postprocess-view.region-config` from `_43` D1 exists) → 2 (ungated `polyhole` kernel) → 3 (`com.core.polyhole` WASM module + delete 2 `ORCA_CONFIG_PADDING` twins) → 4 (executor tests incl. dual `uncompensated_polygons` update, soft ordering & WASM/native parity) → 5 (Rule 8 live differential, docs & closure gates).

Every `cargo test` tees to `target/test-output.log` with non-zero pass count (`rg 'test result: ok\. [1-9]' target/test-output.log`). Rebuild guests via `cargo xtask build-guests` and verify `cargo xtask build-guests --check` exit code `0`.

**Canonical oracle to read before coding (Authoring Rule 8).** `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`:
- `src/libslic3r/PrintObject.cpp` — `create_polyholes`, `PrintObject::_transform_hole_to_polyholes`
- `src/libslic3r/PrintObjectSlice.cpp` — `PrintObject::slice`
- `src/libslic3r/PrintConfig.cpp` — `PrintConfigDef::init_fff_params`
Cite by file + function only, never line numbers.

## Rule 8 differential (closure evidence at `/swarm` time)

Compare `pnp_cli` against `C:\Program Files\OrcaSlicer\orca-slicer.exe` (version from G-code header) using `target/orca-vendor` presets (`--arrange=0` mandatory).

Synthetic 3MF models:
1. 20 × 20 × 2 mm block with a 6 mm circular through-hole and a 6 mm square through-hole.
2. Same block with slight radial jitter (0.05 mm peak-to-peak).
3. Block with a 1-layer blind circular pocket at Z=0 (tests layer-0 rescue with EFC enabled).

Cases:
- Default (`--hole_to_polyhole=0`) — holes remain circular.
- `--hole_to_polyhole=1 --hole_to_polyhole_twisted=0 --hole_to_polyhole_max_edges=50` — circular hole converts to regular polygon (exact vertex count & circumscribed radius); square hole remains square.
- `--hole_to_polyhole=1 --hole_to_polyhole_twisted=1` — consecutive layers rotate in canonical 5-slot interleave.
- `--hole_to_polyhole=1 --hole_to_polyhole_max_edges=6` — hexagon cap.
- Coupled with `--elefant_foot_compensation 0.2` — verify layer 0 pocket converts and `uncompensated_polygons` holds the polyhole.

Paste command, versions, models, and port-vs-Orca table into closure record; file a ticket if binary and oracle disagree.

## Step 0: Preflight

- [ ] Confirm the 2 padding twins in `crates/slicer-gcode/src/serialize.rs` (`hole_to_polyhole`, `hole_to_polyhole_twisted`).
- [ ] Confirm `nozzle_diameter` config-view key shape (scalar vs list pending packet 54).
- [ ] Re-derive `max(DEV-*)` in `docs/DEVIATION_LOG.md`.

## Step 1: Ensure `slice-postprocess-view.region-config` exists

- [ ] Reuse `_43` D1's `slice-postprocess-view.region-config` if already landed; otherwise implement `_43` Step 1 once here.

## Step 2: Ungated `polyhole` kernel

Files:
- `crates/slicer-core/src/algos/polyhole.rs` (new, AGPLv3 porting header)
- `crates/slicer-core/src/algos/mod.rs` (ungated `pub mod polyhole;`)
- `crates/slicer-core/tests/algo_polyhole_tdd.rs` (ungated)

Tasks:
- [ ] Implement `create_polyholes` and `transform_holes_to_polyholes` matching canonical `PrintObject.cpp`, computing `hole_to_polyhole_threshold` directly against `mean_radius_mm` when `is_percent == true`.
- [ ] Support updating matching holes inside both `polygons` and `uncompensated_polygons` when present.
- [ ] Write AC-2, AC-3, AC-4, AC-N1..AC-N4 tests.
- [ ] Verify bare `cargo test -p slicer-core --test algo_polyhole_tdd` passes non-zero tests.

## Step 3: Core WASM module `com.core.polyhole` + delete padding twins

Files:
- `modules/core-modules/polyhole/{Cargo.toml,polyhole.toml,src/lib.rs}`
- `modules/core-modules/polyhole/tests/slicer_module_binding_tdd.rs`
- `crates/slicer-gcode/src/serialize.rs` (delete `hole_to_polyhole` and `hole_to_polyhole_twisted` rows!)
- Guest discovery / workspace registration matching sibling core modules.

Tasks:
- [ ] Manifest sets `[stage] id = "PrePass::SliceTransform"`, `[module] priority = 300`, `[compatibility] after = ["com.core.slice-compensation"]`, empty `holds`/`requires`, `reads`/`writes = ["SliceIR"]`, and declares all 4 keys at canonical defaults.
- [ ] Implement `PrepassModule::run_slice_transform`: read per-region config from `regions.region_config(&key)`, run `transform_holes_to_polyholes`, emit `set_polygons` and (when `uncompensated_polygons.is_some()` and modified) `set_uncompensated_polygons`.
- [ ] Delete the 2 `ORCA_CONFIG_PADDING` twins in `crates/slicer-gcode/src/serialize.rs` in the **same commit**.
- [ ] Run `cargo xtask build-guests && cargo xtask build-guests --check`.

## Step 4: Executor integration tests

Files:
- `crates/slicer-runtime/tests/executor/polyhole_tdd.rs` (register `mod` in `crates/slicer-runtime/tests/executor/main.rs`)

Tasks:
- [ ] AC-5: dual update of `polygons` and `uncompensated_polygons` on an EFC-compensated layer, verified by `PrePass::ShellClassification` downstream.
- [ ] AC-6: `ConfigScope::Object` isolation, soft ordering after `com.core.slice-compensation` (loaded and unloaded), and WASM == native parity.

## Step 5: Rule 8 differential, docs & closure gates

- [ ] Run Rule 8 live differential against `orca-slicer.exe` and record table.
- [ ] Run `cargo xtask gen-config-docs`, update tier/packet assets, append `DEV-###` row (re-derived) if needed.
- [ ] Run every command in `packet.spec.md` §Verification, then `cargo xtask test --summary --workspace`.
