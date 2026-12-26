# Implementation Plan: `orca-feature-gaps_37_slow-down-layers-initial-layer-speed`

Re-authored under ticket 219 (absorbs ticket 208). Follow steps strictly in order; capture every `cargo test` output to `target/test-output.log` and confirm `rg 'test result: ok\. [1-9]' target/test-output.log` (AGENTS.md §Test Discipline; never accept `0 tests` or truncated `tail` output).

## Step 1 — Declare `slow_down_layers` in `HOST_RUNTIME_KEYS` and doc lock

- **Objective:** Register `slow_down_layers` on the `extensions` carrier (no typed `ResolvedConfig` field, preserving frozen `RegionMapIR` Postcard layout), expose `ResolvedConfig::slow_down_layers(&self) -> u32`, mirror it in `docs/config/host-keys.toml`, lock it in `host_keys_doc_lock_tdd.rs`, and regenerate `docs/15_config_keys_reference.md`.
- **Preconditions:** Zero `slow_down_layers` declaration in `crates/` / `docs/config/host-keys.toml`; zero `ORCA_CONFIG_PADDING` twin in `crates/slicer-gcode/src/serialize.rs`.
- **Files allowed to edit:**
  - `crates/slicer-ir/src/resolved_config.rs` — add `HostRuntimeKey { key: "slow_down_layers", field_type: "int", scope: SCOPE_PRINT, default: Some("0"), meta: HostKeyMeta { min: Some(0.0), ..HostKeyMeta::NONE }, selector: false, denied_scopes: WHOLE_PRINT_ONLY_SCOPES, vector_scope: VectorScope::None }` to `HOST_RUNTIME_KEYS`; add `#[must_use] pub fn slow_down_layers(&self) -> u32` alongside `ResolvedConfig::resolution` reading `self.extensions.get("slow_down_layers")` (`ConfigValue::Int(v)` clamped `>= 0` as `u32`, else `0`). Do **not** set `omit_from_config_block: true`, and do **not** modify `omit_from_config_block_is_marked_on_exactly_the_five_keys`.
  - `docs/config/host-keys.toml` — add `slow_down_layers = { default = 0, type = "int", range = ">= 0", owner = "resolved_config.rs::HOST_RUNTIME_KEYS", note = "canonical coInt, default 0, min 0; linear ramp from initial_layer_* to role speed over the first N model layers (GCode.cpp::_extrude)" }` under `[host_runtime]`.
  - `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs` — assert `slow_down_layers` in `host_runtime_keys_match_constants` matching the `nozzle_diameter` / `filament_map` `HOST_RUNTIME_KEYS` pattern.
  - `docs/15_config_keys_reference.md` — **generated only** via `cargo xtask gen-config-docs` (never hand-edited).
- **Out of bounds:** `crates/slicer-gcode/src/serialize.rs` (`ORCA_CONFIG_PADDING`), `ResolvedConfig` struct fields (`declare_resolved_config!`).
- **Verification:**
  - `cargo xtask gen-config-docs && cargo xtask gen-config-docs --check`
  - `cargo test -p slicer-runtime --test unit host_runtime_keys_match_constants 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
  - `cargo test -p slicer-ir --lib omit_from_config_block_is_marked_on_exactly_the_five_keys 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
  - `cargo check -p slicer-ir -p slicer-config -p slicer-runtime --all-targets`
- **Exit condition:** Key declared in `HOST_RUNTIME_KEYS`, accessor compiles, doc lock and `gen-config-docs --check` pass, `omit_from_config_block` test untouched and green.

## Step 2 — Port canonical first-layer & `slow_down_layers` extrusion speed logic

- **Objective:** Implement canonical `GCode::_extrude` (`GCode.cpp`) first-layer selection, raft-prefix offset (`support_raft_layers`), `slow_down_layers` linear ramp, `BottomSolidInfill` / `Brim` rules, and post-branch `Skirt` override inside `DefaultGCodeEmitter` (`crates/slicer-gcode/src/emit.rs`), seated cleanly on the ADR-0072 seam (`resolve_extrusion_feedrate`).
- **Preconditions:** Step 1 green. Inspect `DefaultGCodeEmitter::resolve_extrusion_feedrate`, `role_base_speed_mm_per_s`, `feedrate_from_base_mm_per_s`, and `emit_instance` in `crates/slicer-gcode/src/emit.rs`.
- **Files allowed to edit:**
  - `crates/slicer-gcode/src/emit.rs` — add:
    1. `fn is_perimeter_role(role: &ExtrusionRole) -> bool` matching `ExtrusionEntity.hpp::is_perimeter` (`OuterWall | InnerWall | ThinWall`).
    2. `fn raft_layers_from_config(config: &ResolvedConfig) -> u32` reading `config.extensions.get("support_raft_layers")` (`ConfigValue::Int(v)` → `(*v).max(0) as u32`, default `0`, matching `extension_u32` in `crates/slicer-runtime/src/builtins/support_analysis_producer.rs`).
    3. `fn adjust_layer_speed_mm_per_s(...) -> f32` implementing the exact canonical arithmetic in `packet.spec.md` § Design notes (`f64` `lerp`, `first_layer_speed < speed` guard, `on_first_layer || object_layer_over_raft`, `BottomSolidInfill` / `Brim` rules, post-branch `Skirt` override when `skirt_speed > 0.0`).
    4. Thread `layer_index: u32` (from `layer.global_layer_index`) into `DefaultGCodeEmitter::resolve_extrusion_feedrate`, calling `adjust_layer_speed_mm_per_s` **after** `base_speed == 0.0` volumetric AUTO resolution and **before** `feedrate_from_base_mm_per_s`.
    5. Do **not** touch `E` computation, `serialize.rs`, or `estimator.rs` (the estimator automatically times the emitted `F` stream).
- **Out of bounds:** `crates/slicer-gcode/src/serialize.rs`, `crates/slicer-gcode/src/estimator.rs`, `modules/core-modules/part-cooling/` (packet 56 coordination is a separate follow-up ticket).
- **Verification:**
  - `cargo check -p slicer-gcode --all-targets`
  - `cargo clippy -p slicer-gcode --all-targets -- -D warnings`
- **Exit condition:** `slicer-gcode` builds and passes clippy cleanly with all targets compiled; `E` calculation untouched; ADR-0052 factor clamp applies only to `speed_factor`, never the blend ratio.

## Step 3 — Wire `initial_layer_travel_speed` across all layer-0 travel sites

- **Objective:** Implement canonical `GCodeWriter::{travel_to_xy, travel_to_xyz, _travel_to_z, _spiral_travel_to_z}` first-layer travel speed selection on layer 0, including reconciled skirt/brim/wipe-tower travels created in `postpass.rs`.
- **Preconditions:** Step 2 green. Inspect `GCodeEmitter::travel_feedrate_mm_per_min` (`crates/slicer-gcode/src/emit.rs`) and `execute_postpass_with_owned_capture` (`crates/slicer-runtime/src/postpass.rs`).
- **Files allowed to edit:**
  - `crates/slicer-gcode/src/emit.rs` — add default trait method `fn travel_feedrate_for_layer_mm_per_min(&self, _layer_index: u32) -> Option<f32> { self.travel_feedrate_mm_per_min() }` on `GCodeEmitter`; override it on `DefaultGCodeEmitter` to return `Some(self.feedrate_config.initial_layer_travel_speed * 60.0)` when `layer_index == 0` and `Some(self.feedrate_config.travel_speed * 60.0)` otherwise; call `self.travel_feedrate_for_layer_mm_per_min(layer.global_layer_index)` for z-hop up, z-hop down, and `tm.f.or_else(...)` in `emit_instance`. Leave `emit_by_object_transition` on `travel_speed` (never layer 0).
  - `crates/slicer-runtime/src/postpass.rs` — inside `execute_postpass_with_owned_capture`, compute `let travel_f = emitter.travel_feedrate_for_layer_mm_per_min(layer.global_layer_index);` per layer inside the `for layer in &mut reconciled_layers` loop instead of hoisting one print-wide `travel_f`.
- **Out of bounds:** `travel_speed_z` Z-hop precedence (separate Rule 9 follow-up ticket).
- **Verification:**
  - `cargo check -p slicer-gcode -p slicer-runtime --all-targets`
  - `cargo clippy -p slicer-gcode -p slicer-runtime --all-targets -- -D warnings`
- **Exit condition:** Layer-0 z-hops, `travel_moves` with `f: None`, and `reconcile_finalization_travel` inserts all emit `initial_layer_travel_speed * 60.0`; layer-1+ and `emit_by_object_transition` emit `travel_speed * 60.0`.

## Step 4 — Write new TDD suite and reconcile affected layer-0 fixtures

- **Objective:** Add permanent tests covering AC-1 through AC-12 and AC-N1 (all complying with `docs/22_test_quality.md`: hand-derived canonical expectations, non-empty population checks, negative controls, zero source-greps, zero silent skips), and reconcile existing `global_layer_index: 0` test fixtures whose assertions assumed layer 1+ speeds.
- **Preconditions:** Steps 1–3 green.
- **Files allowed to edit:**
  - `crates/slicer-gcode/tests/first_layer_and_slow_down_speeds_tdd.rs` (new; standalone integration binary — auto-discovered by Cargo). Cover AC-2 through AC-12, plus AC-N1 via `slicer_config` (or add AC-N1 in `crates/slicer-config/tests/` if `slicer-gcode` should not pull `slicer-config` into its dev-deps — check `crates/slicer-gcode/Cargo.toml` first!).
  - Affected existing `global_layer_index: 0` tests in `crates/slicer-gcode/tests/` (known: `gcode_feedrate_emission_tdd.rs`, `volumetric_auto_speed_tdd.rs`; inspect and update only those failing due to canonical layer-0 behaviour: `by_object_emission_tdd.rs`, `emit_tool_guard_tdd.rs`, `estimator.rs`, `gcode_emit_tdd.rs`, `gcode_emit_owned_parity_tdd.rs`, `gcode_emit_per_role_tolerance_tdd.rs`, `gcode_emit_travel_anchor_tdd.rs`, `gcode_toolchange_wrapping.rs`, `pressure_advance_emission_tdd.rs`, `property_gcode.rs`). Move non-first-layer tests to `global_layer_index: 1` or update layer-0 expectations to canonical values; **never weaken production code**.
  - Any `slicer-runtime` / `slicer-config` test asserting old layer-0 F values (e.g. `golden` / e2e tests) surfaced during Step 5's workspace run — verify each against canonical before updating.
- **Verification:**
  - `cargo test -p slicer-gcode --test first_layer_and_slow_down_speeds_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
  - `cargo test -p slicer-gcode --test gcode_feedrate_emission_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
  - `cargo test -p slicer-gcode --test volumetric_auto_speed_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
  - `cargo test -p slicer-gcode --all-targets 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
  - `cargo test -p slicer-runtime --test e2e wedge_per_region_config_delivery_structural_canary 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- **Exit condition:** Every AC-1–AC-12 and AC-N1–AC-N2 passes with non-zero test counts; `cargo test -p slicer-gcode --all-targets` is green.

## Step 5 — Deviation log, ledger annotations, and workspace gates

- **Objective:** Record the six divergences in `docs/DEVIATION_LOG.md`, update the queue ledger rows (`04-asset-tier-assignment.md`, `05-asset-packet-list.md`), and run every required workspace gate.
- **Preconditions:** Step 4 green. Re-derive the next free `DEV-###` ID via `rg -o '^\| DEV-[0-9]{3}' docs/DEVIATION_LOG.md | sort -u | tail -1` (never reuse legacy draft `DEV-183`).
- **Files allowed to edit:**
  - `docs/DEVIATION_LOG.md`
  - `docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md` (`slow_down_layers` row)
  - `docs/specs/orca-feature-gap/issues/05-asset-packet-list.md` (P58 section)
- **Verification:**
  - `cargo check --workspace --all-targets`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo xtask check-literals`
  - `cargo xtask check-test-quality`
  - `cargo xtask check-fmt`
  - `cargo xtask gen-config-docs --check`
  - `cargo xtask build-guests --check` (exit 0 required)
  - `cargo xtask test --summary --workspace` (closure gate; runs only after all narrow checks pass; delegate to a sub-agent returning `FACT pass/fail` per AGENTS.md §Test Discipline)
- **Exit condition:** Every gate exits 0; deviation row cites the re-derived ID; ledger rows point at the implemented packet.

## Step 6 — Rule 8 live differential against installed `orca-slicer.exe`

- **Objective:** Prove all seven synthetic cases in `packet.spec.md` § Rule 8 live differential plan match `C:\Program Files\OrcaSlicer\orca-slicer.exe` (using `target/orca-vendor` presets).
- **Preconditions:** Step 5 green.
- **Actions:** Run both `pnp_cli` and `orca-slicer.exe` on synthetic models (A), (B), and (C) with the seven CLI-override sets. Record exact command lines, OrcaSlicer version, and per-case port-vs-Orca `F` values in the closure record (`packet.spec.md` or ticket closure comment). Do **not** commit Orca outputs or goldens. If any mismatch surfaces, fix the canonical parity defect before closing; if binary and `OrcaSlicerDocumented` disagree, record both versions and file a ticket.
- **Exit condition:** Differential table complete with zero unexplained mismatches; `packet.spec.md` marked `status: implemented`.
