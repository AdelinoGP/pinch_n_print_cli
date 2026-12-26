# Implementation Plan: quality-precision-emitter (`orca-feature-gaps_30`)

## Before Step 1

Re-derive against the tree at implementation time:
- Confirm `resolution` remains live via `ResolvedConfig::resolution()` (`crates/slicer-ir/src/resolved_config.rs`) and `slicer_sdk::contour_resolution::tolerance_units` (`crates/slicer-sdk/src/contour_resolution.rs`) — **do not** modify `tolerance_for_role` (`crates/slicer-gcode/src/serialize.rs`).
- Confirm `("enable_arc_fitting", "0")` is still in `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`).
- Confirm whether `has_fuzzy_skin` exists in `classic-perimeters` / `arachne-perimeters` today.

Every step leaves the tree compiling. Write new tests red-first (TDD) with hand-derived expected values citing `PerimeterGenerator.cpp` / `Polyline.cpp` / `GCode.cpp` (`docs/22_test_quality.md`). Run every `cargo test` as `mkdir -p target && <cmd> 2>&1 | tee target/test-output.log` and confirm `rg 'test result: ok\. [1-9]' target/test-output.log`.

## Step 1: Register `enable_arc_fitting` and delete its padding twin

- Objective: add `enable_arc_fitting` to `HOST_RUNTIME_KEYS` (zero new typed `ResolvedConfig` fields) and remove `("enable_arc_fitting", "0")` from `ORCA_CONFIG_PADDING`.
- Surface:
  - `crates/slicer-ir/src/resolved_config.rs`: add `enable_arc_fitting` (`bool`, default `false`, `SCOPE_PRINT`, `vector_scope: VectorScope::None`) to `HOST_RUNTIME_KEYS` and add `ResolvedConfig::enable_arc_fitting(&self) -> bool`.
  - `crates/slicer-gcode/src/serialize.rs`: **delete** `("enable_arc_fitting", "0")` from `ORCA_CONFIG_PADDING`. Leave `tolerance_for_role` untouched.
  - `docs/config/host-keys.toml`: add `enable_arc_fitting` under `[host_runtime]`.
- Tests:
  - `crates/slicer-config/tests/resolved_config_view_tdd.rs`: add `enable_arc_fitting_rejects_non_bool` (AC-N1).
  - `crates/slicer-runtime/tests/e2e/slice_end_to_end_tdd.rs`: confirm padding/registry disjointness canary passes (AC-6).
- Verify:
  - `cargo test -p slicer-config --test resolved_config_view_tdd -- enable_arc_fitting 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-runtime --test e2e -- slice_end_to_end_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-6 and AC-N1 pass, and `tolerance_for_role` is untouched.

## Step 2: Add `0.2 × resolution` tightening in both perimeter modules

- Objective: mirror canonical `PerimeterGenerator::process_classic` and `PerimeterGenerator::process_arachne` (`PerimeterGenerator.cpp`) in both perimeter modules.
- Surface:
  - `modules/core-modules/classic-perimeters/classic-perimeters.toml` and `modules/core-modules/arachne-perimeters/arachne-perimeters.toml`: declare `enable_arc_fitting` (`type = "bool"`, **no `default`** — S9).
  - `modules/core-modules/classic-perimeters/src/lib.rs` and `modules/core-modules/arachne-perimeters/src/lib.rs`: read `enable_arc_fitting` (default `false` if absent); compute `effective_resolution_mm = if enable_arc_fitting && !has_fuzzy_skin { 0.2 * resolution_mm } else { resolution_mm }` before calling `slicer_sdk::contour_resolution::tolerance_units` (preserving the `RESOLUTION_FLOOR_MM = 0.001` clamp).
- Fallout:
  - Rebuild guest WASM (`cargo xtask build-guests`).
- Tests:
  - New `modules/core-modules/classic-perimeters/tests/arc_fitting_tightening_tdd.rs` (AC-4, classic half).
  - New `modules/core-modules/arachne-perimeters/tests/arc_fitting_tightening_tdd.rs` (AC-4, arachne half).
- Verify:
  - `cargo xtask build-guests; cargo xtask build-guests --check; echo "exit=$?"`
  - `cargo test -p classic-perimeters --test arc_fitting_tightening_tdd 2>&1 | tee target/test-output.log`
  - `cargo test -p arachne-perimeters --test arc_fitting_tightening_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-4 passes for both modules (incl. floor clamp at `0.002` → `0.001`) and `build-guests --check` exits `0`.

## Step 3: Implement `ArcFitter` (`G2`/`G3`) and wire into `DefaultGCodeEmitter`

- Objective: add `crates/slicer-gcode/src/arc_fitter.rs` emitting E-conserving `G2`/`G3` `Raw` lines and hook it into `DefaultGCodeEmitter::emit_instance` (`crates/slicer-gcode/src/emit.rs`), bypassing when disabled, in `spiral_mode`, on travels, on `order_lock`, or on non-constant-Z moves.
- Surface:
  - `crates/slicer-gcode/src/arc_fitter.rs` (new, with `docs/ORCASLICER_ATTRIBUTION.md` header): circular-arc fitting within `resolution_mm` (porting `Polyline::simplify_by_fitting_arc` in `Polyline.cpp`), emitting `G2`/`G3 X Y I J E [F]` `GCodeCommand::Raw` strings formatted in the active relative (`M83`) or absolute (`M82`) E mode while advancing `state.e_position`.
  - `crates/slicer-gcode/src/lib.rs`: declare `mod arc_fitter;`.
  - `crates/slicer-gcode/src/emit.rs`: invoke `arc_fitter` inside `emit_instance` iff `enable_arc_fitting && !spiral_mode`, skipping `Custom("Travel")`, `order_lock.is_some()`, non-constant-Z, toolchange, and `E <= 0` segments.
  - Check `crates/slicer-gcode/src/estimator.rs`: confirm how `estimate_print` handles `Raw("G2 ...")` / `"G3 ..."` (file a follow-up ticket draft if ignored, or add arc-length parsing only if trivial).
- Tests:
  - New `crates/slicer-gcode/tests/arc_fitting_tdd.rs`: `default_path_emits_no_arcs` (AC-1), `arc_enabled_emits_g2_g3_and_conserves_e` (AC-2, both `M83` and `M82`), `arc_deviation_within_resolution` (AC-3), `bypass_guards_never_emit_arcs` (AC-5: `spiral_mode`, travel, `order_lock`, varying Z).
- Verify:
  - `cargo test -p slicer-gcode --test arc_fitting_tdd --test gcode_emit_per_role_tolerance_tdd --test gcode_emit_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-1, AC-2, AC-3, AC-5, and AC-N2 pass and `gcode_emit_per_role_tolerance_tdd` stays green unchanged.

## Step 4: Docs, gates, and Rule 8 live differential

- Objective: regenerate docs, run workspace gates, and record the Rule 8 live differential table against installed `C:\Program Files\OrcaSlicer\orca-slicer.exe`.
- Surface:
  - `cargo xtask gen-config-docs` (updates `docs/15_config_keys_reference.md`).
  - Annotate `docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md` and `05-asset-packet-list.md`.
- Verify:
  - `cargo check --workspace --all-targets`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo xtask check-literals`
  - `cargo xtask check-fmt`
  - `cargo xtask check-test-quality`
  - `cargo xtask gen-config-docs --check`
  - `cargo xtask build-guests --check` (exit `0`)
  - Execute the Rule 8 differential table in `packet.spec.md` and paste command, binary version, and per-case results into the closure record.
- Done when: all gates exit `0`, every AC passes with non-zero test count, and the Rule 8 differential table is recorded.
