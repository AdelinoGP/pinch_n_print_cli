# Implementation Plan: `orca-feature-gaps_27_machine-motion-limits-emitter`

Re-authored under [ticket 215](../../specs/orca-feature-gap/issues/215-reauthor-motion-envelope-and-flow-ratios.md) (absorbs `orca-feature-gaps_19` and [ticket 167](../../specs/orca-feature-gap/issues/167-rule-on-input-shaping-divergence.md)). Follow steps in order; capture every `cargo test` output to `target/test-output.log` and confirm `rg 'test result: ok\. [1-9]' target/test-output.log` (AGENTS.md §Test Discipline).

## Step 1 — Register the 15 new `HOST_RUNTIME_KEYS`, accessors, and doc lock

- **Objective:** Add all 15 new keys (`emit_machine_limits_to_gcode`, `enable_power_loss_recovery`, six `input_shaping_*`, seven new P47 `machine_max_*`/`machine_min_*`) to `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`) without touching `declare_resolved_config!` (preserving frozen `RegionMapIR` Postcard layout) or `ORCA_CONFIG_PADDING`.
- **Preconditions:** Confirm zero `ORCA_CONFIG_PADDING` twins in `crates/slicer-gcode/src/serialize.rs`. Confirm `machine_max_acceleration_retracting` already exists in `HOST_RUNTIME_KEYS`.
- **Files allowed to edit:**
  - `crates/slicer-ir/src/resolved_config.rs` — add 15 `HostRuntimeKey` entries (`omit_from_config_block: false`, `WHOLE_PRINT_ONLY_SCOPES`, `VectorScope::None`, `SCOPE_PRINTER`). Add `pub enum PowerLossRecoveryMode { PrinterConfiguration, Enable, Disable }` + `INPUT_SHAPER_TYPE_VALUES` constant + typed accessors (`emit_machine_limits_to_gcode`, `enable_power_loss_recovery` handling legacy `"1"/"true"→"enable"` and `"0"/"false"→"disable"`, `input_shaping_config`, `machine_max_acceleration_{x,y,z,e,retracting}`, `machine_max_junction_deviation`, `machine_min_{extruding,travel}_rate`), reusing `extract_machine_limit_pair` and enforcing per-element bounds (`>= 0.0`, `<= 0.3` for JD).
  - `docs/config/host-keys.toml` — add `[host_runtime]` rows for all 15 new keys.
  - `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs` — assert the 15 new keys in `host_runtime_keys_match_constants`.
  - `crates/slicer-config/tests/registry_census_tdd.rs` — update the host-runtime census list for the 15 new keys.
  - `docs/15_config_keys_reference.md` — **generated only** via `cargo xtask gen-config-docs`.
- **Out of bounds:** `crates/slicer-gcode/src/serialize.rs`, `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml` (drift S9), `omit_from_config_block_is_marked_on_exactly_the_five_keys`.
- **Verification:**
  - `cargo xtask gen-config-docs && cargo xtask gen-config-docs --check`
  - `cargo test -p slicer-ir --lib omit_from_config_block_is_marked_on_exactly_the_five_keys 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
  - `cargo test -p slicer-runtime --test unit host_runtime_keys_match_constants 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
  - `cargo test -p slicer-config --test registry_census_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- **Exit condition:** All 15 keys register, doc locks and census pass, `gen-config-docs --check` exits 0, `RegionMapIR` layout untouched.

## Step 2 — Update single-owner `GcodeFlavor` helpers

- **Objective:** Implement canonical `set_junction_deviation`, `set_input_shaping`, and `enable_power_loss_recovery` on `GcodeFlavor` (`crates/slicer-gcode/src/flavor.rs`).
- **Preconditions:** Step 1 green. Inspect existing `GcodeFlavor::set_junction_deviation` and `crates/slicer-gcode/tests/gcode_flavor_dialect_tdd.rs`.
- **Files allowed to edit:**
  - `crates/slicer-gcode/src/flavor.rs` —
    1. Change `set_junction_deviation(&self, jd: f32, max_jd: f32) -> Option<String>` to emit `M205 J{:.3}\n` clamped to `max_jd` only when `matches!(self, Self::Marlin2) && max_jd > 0.0 && jd > 0.0`.
    2. Add `set_input_shaping(&self, axis: char, damp: f32, freq: f32, shaper_type: &str) -> Result<Option<String>, String>` matching `GCodeWriter::set_input_shaping` (`GCodeWriter.cpp`), handling `Disable`, `Marlin2`, `RepRapFirmware`, and `Klipper` (`SET_INPUT_SHAPER` for helper completeness).
    3. Add `enable_power_loss_recovery(&self, mode: PowerLossRecoveryMode) -> Option<String>` emitting `M413 S1\n` / `M413 S0\n` for `Marlin2` only.
  - `crates/slicer-gcode/tests/gcode_flavor_dialect_tdd.rs` — update `junction_deviation_marlin2_only` call signature and add tests for clamping, `set_input_shaping` (Marlin2, RRF, `Disable`, `Default`/`DAA`, Klipper, invalid bounds), and `enable_power_loss_recovery`.
- **Verification:**
  - `cargo test -p slicer-gcode --test gcode_flavor_dialect_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- **Exit condition:** Single-owner helpers match canonical `GCodeWriter.cpp` formatting, clamping, and flavor gates; all dialect tests pass.

## Step 3 — Wire `extruder_configs`, `print_machine_envelope`, and PLR in `DefaultGCodeEmitter`

- **Objective:** Expose `extruder_configs` on `DefaultGCodeEmitter`, emit canonical `GCode::print_machine_envelope` (incl. IMEX active physical heads and `M593`), and emit `M413` at second emitted layer and end-of-print.
- **Preconditions:** Step 2 green. Inspect `DefaultGCodeEmitter::emit_from_reconciled_layers`, `EmitState`, `emit_instance` (`crates/slicer-gcode/src/emit.rs`), `ImexPlan` (`crates/slicer-ir/src/imex.rs`), and `run_slice_shared` (`crates/slicer-runtime/src/run.rs`).
- **Files allowed to edit:**
  - `crates/slicer-gcode/src/emit.rs` — add `extruder_configs: BTreeMap<u32, ResolvedConfig>`, `filament_map: Vec<u32>`, and `pub fn with_extruder_configs(mut self, extruder_configs: BTreeMap<u32, ResolvedConfig>, filament_map: Vec<u32>) -> Self` (plus `fn extruder_for_tool(&self, tool: u32) -> u32`). Implement `fn build_machine_envelope_commands(&self, used_extruders: &BTreeSet<u32>) -> Result<Vec<GCodeCommand>, GCodeEmitError>` matching `packet.spec.md` § Design notes (outer gate, `MAX_LIMIT` over `.normal`, `M201`, `M203`, `M204`, `M205`/`M566`, `M205 J`, `M593`). Splice right after `ExtrusionMode` in `emit_from_reconciled_layers` (confirm `machine_start_gcode_precedes_m73_and_extrusion_mode` stays green). Add `emitted_layer_count: u32` / `second_layer_plr_done: bool` to `EmitState` to emit `M413` at layer 2 and end-of-print (`"enable"` → `M413 S0`).
  - `crates/slicer-runtime/src/run.rs` — pass `.with_extruder_configs(per_extruder_configs_map.clone(), topology.filament_map.clone())` when constructing `DefaultGCodeEmitter`.
- **Out of bounds:** `crates/slicer-ir/src/imex.rs` (verify `apply_imex_to_gcode` does not duplicate envelope commands; do not refactor IMEX).
- **Verification:**
  - `cargo check -p slicer-gcode -p slicer-runtime --all-targets`
  - `cargo clippy -p slicer-gcode -p slicer-runtime --all-targets -- -D warnings`
- **Exit condition:** `slicer-gcode` and `slicer-runtime` compile cleanly; default `ResolvedConfig` emits zero new lines.

## Step 4 — Add minimum-rate floors to `EstimatorLimits`

- **Objective:** Wire `machine_min_extruding_rate` and `machine_min_travel_rate` into `EstimatorLimits` (`crates/slicer-gcode/src/estimator.rs`) as speed floors.
- **Preconditions:** Step 3 green.
- **Files allowed to edit:**
  - `crates/slicer-gcode/src/estimator.rs` — add `pub min_extruding_rate: f32` and `pub min_travel_rate: f32` (default `0.0`), populate in `EstimatorLimits::from_config` via `select(silent)` (fallback `0.0`), and apply `v = v.max(min_rate)` before `.min(cap)` in `collect_segments` (non-travel → `min_extruding_rate`, travel → `min_travel_rate`).
- **Verification:**
  - `cargo test -p slicer-gcode --lib estimator 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- **Exit condition:** Floor semantics match analytic trapezoid expectation; `0.0` leaves estimates identical.

## Step 5 — Write `machine_envelope_tdd.rs` and run all gates

- **Objective:** Cover AC-1 through AC-8 and AC-N1–AC-N2 with independent hand-derived canonical assertions (`docs/22_test_quality.md`: no source greps, no silent skips, explicit negative controls, non-empty population checks).
- **Files allowed to edit:**
  - `crates/slicer-gcode/tests/machine_envelope_tdd.rs` (new standalone test binary)
  - `crates/slicer-gcode/tests/estimator.rs` (or unit tests inside `machine_envelope_tdd.rs` if `estimator.rs` test binary does not exist — check first)
  - `crates/slicer-config/tests/` (AC-N1 negative validation through `assemble_registry` → `resolve_scope_stack` / `validate_extension`)
- **Verification:**
  - `cargo test -p slicer-gcode --test machine_envelope_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
  - `cargo test -p slicer-runtime --test e2e wedge_per_region_config_delivery_structural_canary 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
  - `cargo test -p machine-gcode-emit --test machine_gcode_emit_tdd machine_start_gcode_precedes_m73_and_extrusion_mode 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
  - `cargo xtask check-literals && cargo xtask check-test-quality && cargo xtask check-fmt && cargo xtask gen-config-docs --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo xtask build-guests --check` (exit 0)
  - `cargo xtask test --summary --workspace` (delegated closure gate returning `FACT pass/fail`)
- **Exit condition:** Every AC and gate passes with non-zero test counts.

## Step 6 — Record deviations, update ledger, and execute Rule 8 live differential

- **Objective:** Record the re-derived `DEV-###` row in `docs/DEVIATION_LOG.md` (`rg -o '^\| DEV-[0-9]{3}' docs/DEVIATION_LOG.md | sort -u | tail -1`), update `04-asset-tier-assignment.md` / `05-asset-packet-list.md`, and execute all 7 live differential cases in `packet.spec.md` § Rule 8 against `C:\Program Files\OrcaSlicer\orca-slicer.exe`.
- **Exit condition:** Differential table complete with zero unexplained mismatches; `packet.spec.md` marked `status: implemented`.
