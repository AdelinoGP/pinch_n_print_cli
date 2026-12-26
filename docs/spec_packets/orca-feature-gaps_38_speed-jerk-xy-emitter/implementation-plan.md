# Implementation Plan: `orca-feature-gaps_38_speed-jerk-xy-emitter`

Re-authored under [ticket 215](../../specs/orca-feature-gap/issues/215-reauthor-motion-envelope-and-flow-ratios.md) (adds `initial_layer_travel_jerk` from [ticket 166](../../specs/orca-feature-gap/issues/166-queue-pre-snapshot-source-omissions.md), ADR-0075 `VectorScope::Extruder`, single-owner junction deviation from packet 27, and canonical 7-role `is_infill`). Follow steps in order; capture every `cargo test` output to `target/test-output.log` and confirm `rg 'test result: ok\. [1-9]' target/test-output.log`.

## Step 1 — Register 9 `HOST_RUNTIME_KEYS` and lock docs

- **Objective:** Register all 9 jerk/JD keys (`VectorScope::Extruder`, `EXTRUDER_CAPABLE_SCOPES`, `omit_from_config_block: false`, zero padding twins; `initial_layer_travel_jerk` uses `HostKeyMeta::base_key = Some("travel_jerk")` from packet 35), update doc/census locks, and regenerate `docs/15_config_keys_reference.md`.
- **Preconditions:** Confirm packet 35's `HostKeyMeta::base_key` landed (or add it here if implementing `_38` first).
- **Files allowed to edit:**
  - `crates/slicer-ir/src/resolved_config.rs`
  - `docs/config/host-keys.toml`
  - `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs`
  - `crates/slicer-config/tests/registry_census_tdd.rs`
  - `docs/15_config_keys_reference.md` — **generated only** via `cargo xtask gen-config-docs`.
- **Verification:**
  - `cargo xtask gen-config-docs && cargo xtask gen-config-docs --check`
  - `cargo test -p slicer-config --test automatic_value_expansion_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
  - `cargo test -p slicer-config --test scope_eligibility_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
  - `cargo test -p slicer-config --test registry_census_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
  - `cargo test -p slicer-runtime --test unit host_runtime_keys_match_constants 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
  - `cargo test -p slicer-ir --lib omit_from_config_block_is_marked_on_exactly_the_five_keys 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- **Exit condition:** All 9 keys registered, `initial_layer_travel_jerk` expands against `travel_jerk`, docs and census green.

## Step 2 — Fix `GcodeFlavor::set_jerk_xy` formatting, threshold, and clamping

- **Objective:** Update `GcodeFlavor::set_jerk_xy` (`crates/slicer-gcode/src/flavor.rs`) to match `GCodeWriter::set_jerk_xy` (`GCodeWriter.cpp`): skip `jerk < 0.01`, clamp X/Y against `machine_max_jerk_x.normal` / `machine_max_jerk_y.normal`, and emit floating-point values (no `{:.0}` truncation). Reuse packet 27's `set_junction_deviation` and packet 35's `set_accel_and_jerk` without forking.
- **Files allowed to edit:**
  - `crates/slicer-gcode/src/flavor.rs`
  - `crates/slicer-gcode/tests/gcode_flavor_dialect_tdd.rs`
- **Verification:**
  - `cargo test -p slicer-gcode --test gcode_flavor_dialect_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- **Exit condition:** All 5 flavor dialects match canonical; fractional values preserved; `< 0.01` suppressed; single-owner JD helper reused.

## Step 3 — Wire per-extruder jerk selection & layer-0 JD into `DefaultGCodeEmitter`

- **Objective:** Implement canonical `GCode::_extrude` (with 7-role `is_infill_role`), `GCode::travel_to` (incl. `initial_layer_travel_jerk`), shared `m_last_jerk` dedup, Klipper `set_accel_and_jerk`, and layer-0 `default_junction_deviation` (via packet 27's `set_junction_deviation`) in `DefaultGCodeEmitter` (`crates/slicer-gcode/src/emit.rs`).
- **Files allowed to edit:**
  - `crates/slicer-gcode/src/emit.rs`
- **Verification:**
  - `cargo check -p slicer-gcode -p slicer-runtime --all-targets`
  - `cargo clippy -p slicer-gcode -p slicer-runtime --all-targets -- -D warnings`
- **Exit condition:** Builds cleanly; default `default_jerk = 0.0` leaves stream byte-identical.

## Step 4 — Add `speed_jerk_emission_tdd.rs` and run all gates

- **Objective:** Cover AC-1 through AC-6 and AC-N1–AC-N2 (`docs/22_test_quality.md`).
- **Files allowed to edit:**
  - `crates/slicer-gcode/tests/speed_jerk_emission_tdd.rs` (new standalone test binary)
- **Verification:**
  - `cargo test -p slicer-gcode --test speed_jerk_emission_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
  - `cargo xtask gen-config-docs --check && cargo xtask check-literals && cargo xtask check-test-quality && cargo xtask check-fmt`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo xtask build-guests --check` (exit 0)
  - `cargo xtask test --summary --workspace` (delegated closure gate returning `FACT pass/fail`)
- **Exit condition:** Every AC and workspace gate green.

## Step 5 — Record deviations, update ledger, and execute Rule 8 live differential

- **Objective:** Record the re-derived `DEV-###` row in `docs/DEVIATION_LOG.md` (linking the filed Rule 9 ticket IDs for remaining travel-jerk non-borrows), update `04-asset-tier-assignment.md` / `05-asset-packet-list.md`, and execute all 6 live differential cases in `packet.spec.md` § Rule 8 against `C:\Program Files\OrcaSlicer\orca-slicer.exe`.
- **Exit condition:** Differential table complete with zero unexplained mismatches; `packet.spec.md` marked `status: implemented`.
