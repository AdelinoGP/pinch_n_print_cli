# Implementation Plan: spiral-vase-modes (`orca-feature-gaps_25`)

## Before Step 1

Re-derive against the tree at implementation time:
- `CONFIG_KEY_ALIASES` in `crates/slicer-ir/src/config_schema.rs`.
- `ORCA_CONFIG_PADDING` and `ORCA_CONFIG_ALIAS_KEYS` in `crates/slicer-gcode/src/serialize.rs`.
- `HOST_RUNTIME_KEYS` in `crates/slicer-ir/src/resolved_config.rs`.
- `SPIRAL_VASE_CONFIG_KEY` in `crates/slicer-scheduler/src/execution_plan.rs` and its reader in `crates/slicer-wasm-host/src/execution_plan_live.rs`.

Every step leaves the tree compiling. Write new tests red-first (TDD) with hand-derived expected values citing `SpiralVase.cpp` / `Print.cpp` (`docs/22_test_quality.md`). Run every `cargo test` as `mkdir -p target && <cmd> 2>&1 | tee target/test-output.log` and confirm `rg 'test result: ok\. [1-9]' target/test-output.log`.

## Step 1: Canonical key, `CONFIG_KEY_ALIASES`, and padding cleanup

- Objective: register `spiral_mode` (as `selector: true`) plus the four SpiralVase keys in `HOST_RUNTIME_KEYS`, route legacy `spiral_vase` through `CONFIG_KEY_ALIASES`, and clean up `ORCA_CONFIG_PADDING` / `ORCA_CONFIG_ALIAS_KEYS`.
- Surface:
  - `crates/slicer-ir/src/config_schema.rs`: add `("spiral_vase", "spiral_mode")` to `CONFIG_KEY_ALIASES` (update array length).
  - `crates/slicer-ir/src/resolved_config.rs`: add `spiral_mode` (`bool`, `false`, `selector: true`, `denied_scopes: WHOLE_PRINT_ONLY_SCOPES`), `spiral_mode_smooth` (`bool`, `false`), `spiral_mode_max_xy_smoothing` (`float_or_percent`, `200%`, `min = 0`, `max = 1000`, `max_literal = 10`, `ratio_over = "nozzle_diameter"`), `spiral_starting_flow_ratio` (`float`, `0.0`, `0.0..=1.0`), `spiral_finishing_flow_ratio` (`float`, `0.0`, `0.0..=1.0`) to `HOST_RUNTIME_KEYS`, plus a `spiral_vase_config(&self)` accessor matching `ResolvedConfig::belt_config`.
  - `crates/slicer-gcode/src/serialize.rs`: **delete** `("spiral_mode", "0")` from `ORCA_CONFIG_PADDING` and remove `("spiral_mode", "spiral_vase")` from `ORCA_CONFIG_ALIAS_KEYS`.
  - `docs/config/host-keys.toml`: add the five keys under `[host_runtime]`.
- Tests:
  - `crates/slicer-config/tests/resolved_config_view_tdd.rs`: add `spiral_mode_alias` (AC-1 alias half, incl. both-spellings conflict via `reject_alias_conflicts`) and `spiral_mode_rejects_invalid_values` (AC-N1).
  - `crates/slicer-runtime/tests/e2e/slice_end_to_end_tdd.rs`: verify canary passes (AC-8).
- Verify:
  - `cargo test -p slicer-config --test resolved_config_view_tdd -- spiral_mode 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-runtime --test e2e -- slice_end_to_end_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-N1 and AC-8 pass, `CONFIG_KEY_ALIASES` normalizes `spiral_vase` → `spiral_mode`, and supplying both spellings errors deterministically.

## Step 2: Selector forcing, perimeter reads, and `Print::validate` checks

- Objective: switch classic-forcing dispatch and perimeter manifests to canonical `spiral_mode` (via `CONFIG_KEY_ALIASES`), and add canonical `Print::validate` copy-count, region-compatibility, and relative-extrusion rejections.
- Surface:
  - `crates/slicer-scheduler/src/execution_plan.rs`: update `SPIRAL_VASE_CONFIG_KEY` (or replace with `SPIRAL_MODE_CONFIG_KEY = "spiral_mode"`).
  - `crates/slicer-wasm-host/src/execution_plan_live.rs`: read `spiral_mode` from `ingestion.selector_values` / resolved global scope and pass it into `dedup_same_claim_modules_with_typed_wall_generator`.
  - `crates/slicer-runtime/src/run.rs` (or scheduler pre-slice validation): reject `spiral_mode = true` when (a) `total_copies_count > 1 && print_sequence != ByObject`, (b) incompatible multi-material regions exist, or (c) `use_relative_e_distances == false` (before SpiralVase runs).
  - `modules/core-modules/classic-perimeters/{classic-perimeters.toml,src/lib.rs}` and `modules/core-modules/arachne-perimeters/{arachne-perimeters.toml,src/lib.rs}`: declare `spiral_mode` (no `default` — S9, host key!) and update `require_bool("spiral_vase")` reads to `spiral_mode` (legacy `spiral_vase` inputs still resolve via `CONFIG_KEY_ALIASES`).
- Fallout:
  - Update test fixtures passing `"spiral_vase"` only where they inspect raw manifest keys rather than going through `CONFIG_KEY_ALIASES`.
  - Rebuild guest WASM (`cargo xtask build-guests`).
- Tests:
  - `crates/slicer-scheduler/tests/contract/spiral_vase_arachne_dispatch_tdd.rs`: verify `spiral_mode` and aliased `spiral_vase` both force classic (AC-1).
  - `crates/slicer-scheduler/tests/integration/` (register in `main.rs` if new file): add `spiral_vase_modes` copy-count and multi-material checks (AC-2).
  - `crates/slicer-runtime/tests/integration/` (register in `main.rs` if new file): add `spiral_vase_modes` absolute-E rejection (AC-N2).
- Verify:
  - `cargo xtask build-guests; cargo xtask build-guests --check; echo "exit=$?"`
  - `cargo test -p slicer-scheduler --test scheduler_contract -- spiral_vase_arachne_dispatch 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-scheduler --test scheduler_integration -- spiral_vase_modes 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-runtime --test integration -- spiral_vase_modes 2>&1 | tee target/test-output.log`
- Done when: AC-1, AC-2, and AC-N2 pass and `build-guests --check` exits `0`.

## Step 3: `SpiralVase` post-stage in `crates/slicer-gcode`

- Objective: implement the canonical `SpiralVase::process_layer` algorithm (`SpiralVase.cpp`) as a pure stage invoked inside `DefaultGCodeEmitter::emit_gcode` (`crates/slicer-gcode/src/emit.rs`), before `PostPass::GCodePostProcess`.
- Surface:
  - `crates/slicer-gcode/src/spiral_vase.rs` (new, with `docs/ORCASLICER_ATTRIBUTION.md` header): Z-ramp (`z -= layer_height`, then `z + factor * layer_height`), tiny-move filter (`max(EPSILON, 2.0 * resolution)`), first/last-layer flow ramps (`starting_flowrate + factor * (1 - starting_flowrate)`, `finishing_flowrate + (1 - factor) * (1 - finishing_flowrate)` with flat-Z appended transition layer), and XY smoothing (`nearest_point_on_lines` within `max_xy_dist_for_smoothing`, E rescaling by `modified_dist_XY / dist_XY`).
  - `crates/slicer-gcode/src/lib.rs`: declare module `spiral_vase`.
  - `crates/slicer-gcode/src/emit.rs`: invoke `spiral_vase` when `spiral_mode == true` after layer lowering and before `EstimatorLimits::from_config`; ensure `arc_fitter` (packet 30) is skipped when `spiral_mode == true`.
- Tests:
  - New `crates/slicer-gcode/tests/spiral_vase_modes_tdd.rs`: `z_ramp_continuous` (AC-3), `xy_smoothing_gated_by_flag_and_cap` (AC-4), `flow_ramps_first_last_layers` (AC-5), `tiny_move_filter` (AC-6).
- Verify:
  - `cargo test -p slicer-gcode --test spiral_vase_modes_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-3 through AC-6 pass and default `spiral_mode = false` output is byte-identical.

## Step 4: Time-lapse `!spiral_mode` gate in `machine-gcode-emit`

- Objective: close the `!m_spiral_vase` clause documented in `modules/core-modules/machine-gcode-emit/src/lib.rs`.
- Surface:
  - `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`: declare `spiral_mode` (`type = "bool"`, **no `default`** — S9).
  - `modules/core-modules/machine-gcode-emit/src/lib.rs`: read `spiral_mode` (default `false` if absent) and update `structure_suppresses_timelapse` to match canonical `!( (is_i3 && !spiral_mode) || multi_tool )`.
- Tests:
  - New `modules/core-modules/machine-gcode-emit/tests/spiral_timelapse_gate_tdd.rs` (AC-7).
- Verify:
  - `cargo xtask build-guests; cargo xtask build-guests --check; echo "exit=$?"`
  - `cargo test -p machine-gcode-emit --test spiral_timelapse_gate_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-7 passes and `build-guests --check` exits `0`.

## Step 5: Docs, gates, and Rule 8 live differential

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
  - Execute the Rule 8 differential table in `packet.spec.md` (especially confirming default `0` flow-ratio semantics) and paste results into the closure record.
- Done when: all gates exit `0`, every AC passes with non-zero test count, and the Rule 8 differential table is recorded.
