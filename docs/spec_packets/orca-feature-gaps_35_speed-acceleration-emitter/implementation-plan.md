# Implementation Plan: `orca-feature-gaps_35_speed-acceleration-emitter`

Re-authored under [ticket 215](../../specs/orca-feature-gap/issues/215-reauthor-motion-envelope-and-flow-ratios.md) (adds `initial_layer_travel_acceleration` from [ticket 166](../../specs/orca-feature-gap/issues/166-queue-pre-snapshot-source-omissions.md), ADR-0075 `VectorScope::Extruder`, and `HostKeyMeta::base_key`). Follow steps in order; capture every `cargo test` output to `target/test-output.log` and confirm `rg 'test result: ok\. [1-9]' target/test-output.log`.

## Step 1 — Add `HostKeyMeta::base_key`, register 12 `HOST_RUNTIME_KEYS`, and lock docs

- **Objective:** Enable registry `base_key` + `expand_automatic_values` for host-runtime keys, register all 12 keys (`omit_from_config_block: false`, zero padding twins), update doc/census locks, and regenerate `docs/15_config_keys_reference.md`.
- **Files allowed to edit:**
  - `crates/slicer-ir/src/resolved_config.rs` — add `pub base_key: Option<&'static str>` to `HostKeyMeta` (`None` in `HostKeyMeta::NONE`); add all 12 `HostRuntimeKey` entries (10 per-extruder with `VectorScope::Extruder`, `EXTRUDER_CAPABLE_SCOPES`, `base_key` on the 4 `float_or_percent` keys; 2 Klipper flags with `VectorScope::None`, `WHOLE_PRINT_ONLY_SCOPES`).
  - `crates/slicer-config/src/lib.rs` — in `declaration_from_host_parts`, forward `base_key: meta.base_key.map(str::to_owned)` instead of `None`.
  - `docs/config/host-keys.toml`, `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs`, `crates/slicer-config/tests/registry_census_tdd.rs`.
  - `docs/15_config_keys_reference.md` — **generated only** via `cargo xtask gen-config-docs`.
- **Verification:**
  - `cargo xtask gen-config-docs && cargo xtask gen-config-docs --check`
  - `cargo test -p slicer-config --test automatic_value_expansion_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
  - `cargo test -p slicer-config --test scope_eligibility_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
  - `cargo test -p slicer-config --test registry_census_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
  - `cargo test -p slicer-runtime --test unit host_runtime_keys_match_constants 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
  - `cargo test -p slicer-ir --lib omit_from_config_block_is_marked_on_exactly_the_five_keys 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- **Exit condition:** Host-key `base_key` expansion works for all 4 percent keys; `EXTRUDER_CAPABLE_SCOPES` rejects object/modifier overrides; docs and census green.

## Step 2 — Extend `GcodeFlavor` for `ACCEL_TO_DECEL` and `set_accel_and_jerk`

- **Objective:** Add canonical Klipper `ACCEL_TO_DECEL` integer division (`accel * factor / 100`) and single-owner `GcodeFlavor::set_accel_and_jerk` (`GCodeWriter.cpp`, shared with packet 38).
- **Files allowed to edit:**
  - `crates/slicer-gcode/src/flavor.rs`
  - `crates/slicer-gcode/tests/gcode_flavor_dialect_tdd.rs`
- **Verification:**
  - `cargo test -p slicer-gcode --test gcode_flavor_dialect_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- **Exit condition:** Dialect tests pass for all 5 flavors, integer `ACCEL_TO_DECEL` rounding, `enable = false` omission, and combined Klipper line.

## Step 3 — Wire per-extruder acceleration selection into `DefaultGCodeEmitter`

- **Objective:** Implement canonical `GCode::_extrude` / `GCode::travel_to` acceleration selection (incl. `initial_layer_travel_acceleration`, machine-max clamping against `.normal`, change-dedup) in `DefaultGCodeEmitter` (`crates/slicer-gcode/src/emit.rs`). Ensure `with_extruder_configs` exists (reuse from packet 27 if landed first, else add it + wire in `crates/slicer-runtime/src/run.rs`).
- **Files allowed to edit:**
  - `crates/slicer-gcode/src/emit.rs`
  - `crates/slicer-runtime/src/run.rs` (only if `with_extruder_configs` not yet wired by packet 27)
- **Verification:**
  - `cargo check -p slicer-gcode -p slicer-runtime --all-targets`
  - `cargo clippy -p slicer-gcode -p slicer-runtime --all-targets -- -D warnings`
- **Exit condition:** Pure per-entity selection, travel accel gated on `default_acceleration > 0` and `supports_separate_travel_acceleration`, clamping and dedup active.

## Step 4 — Add `speed_accel_emission_tdd.rs`, re-baseline goldens with provenance, run all gates

- **Objective:** Cover AC-1 through AC-6 and AC-N1–AC-N2 (`docs/22_test_quality.md`). Because `default_acceleration = 500.0` changes default output on `marlin2` slices, inspect and re-baseline affected existing goldens/tests — **recording `git rev-parse HEAD`, uncommitted diff, build profile, features, and `CARGO_TARGET_DIR`** in the closure record (`docs/spec_packets/README.md` gotcha 9).
- **Files allowed to edit:**
  - `crates/slicer-gcode/tests/speed_accel_emission_tdd.rs` (new standalone test binary)
  - Affected golden/emitter tests surfaced by `cargo test -p slicer-gcode` / workspace run (never weaken production code)
- **Verification:**
  - `cargo test -p slicer-gcode --test speed_accel_emission_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
  - `cargo xtask gen-config-docs --check && cargo xtask check-literals && cargo xtask check-test-quality && cargo xtask check-fmt`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo xtask build-guests --check` (exit 0)
  - `cargo xtask test --summary --workspace` (delegated closure gate returning `FACT pass/fail`)
- **Exit condition:** All ACs, re-baselined goldens, and workspace gates green.

## Step 5 — Record deviations, update ledger, and execute Rule 8 live differential

- **Objective:** Record the re-derived `DEV-###` row in `docs/DEVIATION_LOG.md`, update `04-asset-tier-assignment.md` / `05-asset-packet-list.md`, and execute all 6 live differential cases in `packet.spec.md` § Rule 8 against `C:\Program Files\OrcaSlicer\orca-slicer.exe`.
- **Exit condition:** Differential table complete with zero unexplained mismatches; `packet.spec.md` marked `status: implemented`.
