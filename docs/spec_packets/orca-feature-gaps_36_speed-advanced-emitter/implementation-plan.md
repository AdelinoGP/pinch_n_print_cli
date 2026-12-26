# Implementation Plan: speed-advanced-emitter / PressureEqualizer (`orca-feature-gaps_36`)

## Before Step 1

Re-derive against the tree at implementation time:
- Confirm `world gcode-postprocess-plugin` in `crates/slicer-schema/wit/root.wit` and `package slicer:plugin-pages@1.0.0` in `crates/slicer-schema/wit/deps/plugin-pages/plugin-pages.wit`.
- Confirm `crates/slicer-runtime/tests/fixtures/plugin/gcode_stamp/src/lib.rs` compiles and passes its plugin-pages contract.
- Check whether `build_intra_stage_dag` (`crates/slicer-scheduler/src/dag.rs`) honors `compatibility.before = ["com.core.machine-gcode-emit"]` on `PostPass::GCodePostProcess` cleanly alongside the existing postpass filter chain (do not guess — inspect and pin with a scheduler test in Step 2).
- Confirm `modules/core-modules/pressure-equalizer` does not exist yet and none of the three keys are in `ORCA_CONFIG_PADDING`.

Every step leaves the tree compiling. Write new tests red-first (TDD) with hand-derived expected values citing `PressureEqualizer.cpp` (`docs/22_test_quality.md`). Run every `cargo test` as `mkdir -p target && <cmd> 2>&1 | tee target/test-output.log` and confirm `rg 'test result: ok\. [1-9]' target/test-output.log`.

## Step 1: Scaffold `modules/core-modules/pressure-equalizer` on `gcode-postprocess-plugin`

- Objective: create the core module crate targeting `slicer:root/gcode-postprocess-plugin` (including `PostPass::GCodePostProcess` and `slicer:plugin-pages/pages@1.0.0`), declare all three keys in `pressure-equalizer.toml`, and register it in the workspace and integrated registry.
- Surface:
  - New `modules/core-modules/pressure-equalizer/`:
    - `Cargo.toml` (mirror `modules/core-modules/machine-gcode-emit/Cargo.toml`; no `slicer-core`).
    - `pressure-equalizer.toml`: id `com.core.pressure-equalizer`, `[stage] id = "PostPass::GCodePostProcess"`, `reads = ["GCodeIR"]`, `writes = ["GCodeIR"]`, `compatibility.before = ["com.core.machine-gcode-emit"]`, and `[config.schema]` for `max_volumetric_extrusion_rate_slope` (`float`, `0.0`, `min = 0.0`), `max_volumetric_extrusion_rate_slope_segment_length` (`float`, `3.0`, `min = 0.5`, `max = 5.0`), and `extrusion_rate_smoothing_external_perimeter_only` (`bool`, `false`).
    - `src/lib.rs`: implement `PostpassModule::run_gcode_postprocess` (pass-through stub in Step 1) and `wit-guest` component targeting `world: "slicer:root/gcode-postprocess-plugin"` (modeled on `crates/slicer-runtime/tests/fixtures/plugin/gcode_stamp/src/lib.rs`), exporting `slicer:plugin-pages/pages.page-data("status", ...)`.
    - `wit-guest/Cargo.toml` and `wit-guest/src/lib.rs`.
    - `tests/pressure_equalizer_config_schema_tdd.rs` (AC-1).
  - Workspace registration: root `Cargo.toml` members, `crates/slicer-integrated-modules/{Cargo.toml,src/lib.rs}` (matching `fan-mover` / `machine-gcode-emit`), `crates/pnp-cli/Cargo.toml`.
  - Core-module census updates: grep `rg -l 'com.core.machine-gcode-emit' crates/*/tests` and include `com.core.pressure-equalizer` exhaustively.
- Fallout:
  - Verify `cargo xtask build-guests` builds `pressure-equalizer.wasm` cleanly and `cargo xtask build-guests --check` exits `0`.
- Tests:
  - `modules/core-modules/pressure-equalizer/tests/pressure_equalizer_config_schema_tdd.rs` (AC-1).
  - `crates/slicer-scheduler/tests/contract/core_module_ir_access_contract_tdd.rs` (AC-N2).
- Verify:
  - `cargo xtask build-guests; cargo xtask build-guests --check; echo "exit=$?"`
  - `cargo test -p pressure-equalizer --test pressure_equalizer_config_schema_tdd 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-scheduler --test scheduler_contract -- core_module_ir_access_contract_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-1 and AC-N2 pass, `pressure-equalizer.wasm` embeds both `gcode-postprocess` and `plugin-pages`, and `build-guests --check` exits `0`.

## Step 2: Port `PressureEqualizer` algorithm and bounds

- Objective: implement the canonical `PressureEqualizer` forward/backward rate limiter, skip list, external-only gate (`OuterWall` today; ticket 189 adds `OverhangPerimeter`), segment splitting, and trivial-delta floor inside `modules/core-modules/pressure-equalizer/src/lib.rs`.
- Surface:
  - `modules/core-modules/pressure-equalizer/src/lib.rs` (with `docs/ORCASLICER_ATTRIBUTION.md` header citing `src/libslic3r/GCode/PressureEqualizer.cpp`):
    - Strict bounds/type validation in `from_config` (`slope >= 0.0`, `0.5 <= segment_length <= 5.0`, strict bool).
    - Master gate: when `slope <= 0.0`, re-emit every command verbatim (keeping `postpass_preserves_kinematics == true`).
    - Track `M82`/`M83` from `GcodeCommand::Raw` (bridged from `GCodeCommand::ExtrusionMode` by `crates/slicer-wasm-host/src/dispatch.rs`).
    - Convert `slope * 60.0 * 60.0` (mm³/s² → mm³/min²).
    - Skip travels (`Custom("Travel")`), retracts, unretracts, non-move commands, `BridgeInfill`, `Ironing`, and (when `external_only == true`) all roles except `OuterWall`.
    - Break look-back window across travel gaps `> 3.0` mm (`max_ignored_gap_between_extruding_segments`); cap look-back at `128` moves (`max_look_back_limit`).
    - Split moves per `PressureEqualizer::output_gcode_line`: `NON_TRIVIAL_RATE_DELTA = 10` (mm³/min), accel-then-decel peak check vs single-slope fallback, monotonic `(x, y, z, e)` interpolation conserving total `E` exactly.
    - Never modify `E` totals or non-move commands.
    - Return JSON status from `slicer:plugin-pages/pages.page-data("status", _)`.
  - Rebuild guest WASM (`cargo xtask build-guests`).
- Tests:
  - New `modules/core-modules/pressure-equalizer/tests/pressure_equalizer_tdd.rs`: `default_and_zero_slope_are_identity` (AC-2), `slope_limit_retimes_transition` (AC-3, both `M83` and `M82`), `skip_list_and_external_only_gate` (AC-4), `segment_length_and_trivial_floor` (AC-5), `rejects_out_of_range_and_bad_types` (AC-N1).
- Verify:
  - `cargo xtask build-guests; cargo xtask build-guests --check; echo "exit=$?"`
  - `cargo test -p pressure-equalizer 2>&1 | tee target/test-output.log`
- Done when: AC-2 through AC-5 and AC-N1 pass with hand-derived assertions, and `build-guests --check` exits `0`.

## Step 3: Native/WASM parity, `plugin-pages` contract, and estimator invalidation

- Objective: prove the real `pressure-equalizer.wasm` component matches native execution, invalidates the cached `GCodeEmit` estimate when active (without touching `postpass.rs` or `estimator.rs`), and serves `slicer:plugin-pages/pages.page-data`.
- Surface:
  - New `crates/slicer-runtime/tests/contract/integrated_parity_pressure_equalizer_tdd.rs` (registered in `crates/slicer-runtime/tests/contract/main.rs`): runs AC-3 stream through both native and WASM legs and verifies identical `GCodeIR` output plus `postpass_preserves_kinematics == false` when `slope > 0` and `true` when `slope == 0`.
  - New `crates/slicer-runtime/tests/contract/plugin_pages_pressure_equalizer_tdd.rs` (registered in `crates/slicer-runtime/tests/contract/main.rs`): invokes `crates/slicer-wasm-host/src/plugin_pages.rs` on `pressure-equalizer.wasm` for `"status"` (valid JSON) and an unknown page ID (`Err`) (AC-6).
- Verify:
  - `cargo test -p slicer-runtime --test contract -- integrated_parity_pressure_equalizer plugin_pages_pressure_equalizer 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-integrated-modules 2>&1 | tee target/test-output.log`
  - `cargo xtask dist --edition integrated --debug`
- Done when: AC-6 passes and a default `pnp_cli slice` is byte-identical to pre-module output.

## Step 4: Docs, gates, and Rule 8 live differential

- Objective: regenerate docs, run workspace gates, and record the Rule 8 live differential table against installed `C:\Program Files\OrcaSlicer\orca-slicer.exe`.
- Surface:
  - `cargo xtask gen-config-docs` (updates `docs/15_config_keys_reference.md`).
  - Annotate `docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md` and `05-asset-packet-list.md` to record owner `com.core.pressure-equalizer` (`PostPass::GCodePostProcess` / `gcode-postprocess-plugin`).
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
