# Implementation Plan: Conical overhang (`com.core.conical-overhang`)

**Ordering.** 0 (preflight & oracle check) → 1 (`slice-postprocess-view.region-config` shared WIT/host/SDK extension) → 2 (ungated `conical_overhang` kernel) → 3 (`com.core.conical-overhang` WASM module + manifest + registration) → 4 (executor, per-object isolation & downstream-prepass integration tests) → 5 (Rule 8 live differential & docs) → 6 (closure gates).

Every `cargo test` tees to `target/test-output.log` and requires a non-zero pass count (`rg 'test result: ok\. [1-9]' target/test-output.log`). Test files under aggregated binaries (`crates/slicer-runtime/tests/executor/`) require a `mod` line in `main.rs`. Rebuild guests with `cargo xtask build-guests` after WIT/SDK/module changes and judge `cargo xtask build-guests --check` by exit code (`0` fresh, `1` stale, `3` infra error).

**Canonical oracle to read before coding (Authoring Rule 8).** `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`:
- `src/libslic3r/PrintObjectSlice.cpp` — `PrintObject::apply_conical_overhang`
- `src/libslic3r/PrintConfig.cpp` — `PrintConfigDef::init_fff_params`
- `src/libslic3r/PrintConfig.hpp` — `PrintObjectConfig`
Cite by file + function only, never line numbers.

## Rule 8 differential (closure evidence at `/swarm` time)

Compare `pnp_cli` against `C:\Program Files\OrcaSlicer\orca-slicer.exe` (version read from G-code header) using vendor presets from `target/orca-vendor` (`prepare_orca_vendor.ps1 -RepoRoot <abs path>`).

Synthetic 3MF models:
1. Two-step overhang block (layer 0 smaller than layer 1 by 4 mm on +X).
2. Plate with a covered 2 mm × 2 mm recessed hole under a solid cap.

Cases (`--arrange=0` mandatory):
- Default (`--make_overhang_printable=0`) — verify unchanged footprint.
- `--make_overhang_printable=1 --make_overhang_printable_angle=45 --make_overhang_printable_hole_size=0` — verify layer-0 X-max growth matches `upper_xmax - tan(45°) * layer_h` and hole closes.
- `--make_overhang_printable=1 --make_overhang_printable_angle=90` — verify no-op.
- `--make_overhang_printable=1 --make_overhang_printable_angle=45 --make_overhang_printable_hole_size=10` — verify covered hole preserved.
- Two-object model with `make_overhang_printable` overridden on object A only — verify object B untouched.

Record command, binary versions, models, and port-vs-Orca table in the closure record. If binary and oracle disagree, record both and file a ticket.

## Step 0: Preflight

- [ ] Verify none of `make_overhang_printable`, `make_overhang_printable_angle`, `make_overhang_printable_hole_size` exists in `crates/slicer-gcode/src/serialize.rs` (`ORCA_CONFIG_PADDING`) or `crates/slicer-ir/src/resolved_config.rs` (`HOST_RUNTIME_KEYS`).
- [ ] Check whether `slice-postprocess-view.region-config` already exists (in case `_49` or `_50` ran first); reuse it if present.
- [ ] Check `max(DEV-*)` across `docs/DEVIATION_LOG.md` before filing any divergence row (never trust a frozen ID).
- [ ] Confirm `cargo xtask build-guests --check` exits `0` before editing.

## Step 1: Shared `slice-postprocess-view.region-config` extension (D1)

Files:
- `crates/slicer-schema/wit/deps/prepass-slice-postprocess/prepass-slice-postprocess.wit`
- `crates/slicer-sdk/src/prepass_types.rs`
- `crates/slicer-wasm-host/src/{host.rs,dispatch.rs,marshal/in_.rs,marshal/native.rs}`
- `crates/slicer-runtime/src/prepass.rs` (only if `PrepassStageInput.region_map` is not yet forwarded to `dispatch.rs`)
- `crates/slicer-runtime/tests/contract/wit_drift_detection_tdd.rs` (if pinning this view)

Tasks:
- [ ] Add `region-config: func(key: region-key) -> option<config-view>;` to `resource slice-postprocess-view`.
- [ ] Project per-`RegionKey` `ConfigView`s from `RegionMapIR::config_for`, filtered to the invoking module's declared config keys.
- [ ] Add native `SlicePostProcessView::region_config(&self, key: &RegionKey) -> Option<&ConfigView>`.
- [ ] Add test `slice_postprocess_region_config_unknown_key` (AC-N3).
- [ ] Rebuild guests: `cargo xtask build-guests && cargo xtask build-guests --check`.

## Step 2: Ungated `conical_overhang` kernel (D2)

Files:
- `crates/slicer-core/src/algos/conical_overhang.rs` (new, with AGPLv3 OrcaSlicer porting header)
- `crates/slicer-core/src/algos/mod.rs` (ungated `pub mod conical_overhang;`)
- `crates/slicer-core/tests/algo_conical_overhang_tdd.rs` (new, NOT gated on `host-algos`)

Tasks:
- [ ] Implement `apply_conical_overhang` matching canonical `PrintObject::apply_conical_overhang` using `slicer_ir::UNITS_PER_MM` / `mm_to_units()` and `slicer_core::polygon_ops::{offset, union_ex, intersection_ex, difference_ex, xor}`.
- [ ] Implement tests for AC-2, AC-3, AC-4, AC-5, AC-6, AC-N1 with hand-computed expectations.
- [ ] Verify bare `cargo test -p slicer-core --test algo_conical_overhang_tdd` reports non-zero passes.

## Step 3: Core WASM module `com.core.conical-overhang` (D3)

Files:
- `modules/core-modules/conical-overhang/Cargo.toml`
- `modules/core-modules/conical-overhang/conical-overhang.toml`
- `modules/core-modules/conical-overhang/src/lib.rs`
- `modules/core-modules/conical-overhang/tests/slicer_module_binding_tdd.rs`
- Guest discovery / workspace registration as sibling core modules do (verify via `xtask/src/build_guests.rs` and `crates/slicer-runtime`).

Tasks:
- [ ] Implement `PrepassModule::run_slice_transform`: group regions by `(global_layer_index, object_id)`, resolve per-region params from `regions.region_config(&key)` (falling back to global `config` only if absent? No — require matching key from `region_config`, skipping only if `None`), call `slicer_core::algos::conical_overhang::apply_conical_overhang`, emit `output.set_polygons(key, polys)` only for changed regions.
- [ ] Manifest sets `[stage] id = "PrePass::SliceTransform"`, `[module] priority = 100`, empty `holds`/`requires`/`after`/`before`, `reads`/`writes = ["SliceIR"]`, and declares the 3 keys with canonical defaults (`false`, `55.0`, `0.0`).
- [ ] Add binding and invalid-type tests (AC-1, AC-N2).
- [ ] Run `cargo xtask build-guests && cargo xtask build-guests --check` (AC-9).

## Step 4: Integration tests (AC-7, AC-8)

Files:
- `crates/slicer-runtime/tests/executor/conical_overhang_tdd.rs` (registered with `mod` line in `crates/slicer-runtime/tests/executor/main.rs`)

Tasks:
- [ ] `conical_overhang_per_object_isolation` (AC-7): two-object print with `ConfigScope::Object` override on object A only; verify object B untouched and WASM == native.
- [ ] `conical_overhang_feeds_downstream_prepasses` (AC-8): verify `PrePass::ShellClassification` (`classify_unsupported_bridges_in_slices`) and `PrePass::OverhangAnnotation` observe mutated layer-0 geometry.

## Step 5: Docs & Rule 8 differential

- [ ] Execute Rule 8 live differential against `orca-slicer.exe` and record table in closure record.
- [ ] Update `docs/03_wit_and_manifest.md`, run `cargo xtask gen-config-docs`, update P71 rows in `docs/specs/orca-feature-gap/issues/{04-asset-tier-assignment,05-asset-packet-list}.md`.

## Step 6: Closure gates

- [ ] Run every command in `packet.spec.md` §Verification (non-zero pass count on every test log).
- [ ] Run `cargo xtask test --summary --workspace` last and reconcile binary counts.
- [ ] Record any divergence in `## Deviations` (re-deriving `max(DEV-*)`) and file a ticket for any deferral (Authoring Rule 9).
