# Implementation Plan: `orca-feature-gaps_33_walls-flow-ratios-emitter`

Re-authored under [ticket 215](../../specs/orca-feature-gap/issues/215-reauthor-motion-envelope-and-flow-ratios.md) (absorbs `orca-feature-gaps_34`, `brim_flow_ratio` from ticket 166, per-filament `filament_flow_ratio` from ADR-0075 / packet 54, and `WipeTower::set_first_layer_flow_ratio`). Follow steps in order; capture every `cargo test` output to `target/test-output.log` and confirm `rg 'test result: ok\. [1-9]' target/test-output.log`.

## Step 1 — Register 17 `HOST_RUNTIME_KEYS`, delete 9 padding twins, and lock docs

- **Objective:** Register all 17 flow-ratio/SAFC keys in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`, zero typed `ResolvedConfig` fields, `omit_from_config_block: false`), delete the 9 shadowing `ORCA_CONFIG_PADDING` rows from `crates/slicer-gcode/src/serialize.rs`, update doc/census locks, and regenerate `docs/15_config_keys_reference.md`.
- **Files allowed to edit:**
  - `crates/slicer-ir/src/resolved_config.rs` — add all 17 `HostRuntimeKey` entries (`filament_flow_ratio` with `SCOPE_FILAMENT`, `TOOL_CAPABLE_SCOPES`, `VectorScope::Tool`; remaining 16 with `SCOPE_PRINT`, `WHOLE_PRINT_ONLY_SCOPES`, `VectorScope::None`; `print_flow_ratio` `min: Some(0.01), max: Some(2.0)`; other float ratios `min: Some(0.0), max: Some(2.0)`; `small_area_infill_flow_compensation_model` default set to canonical 10-pair newline-separated string).
  - `crates/slicer-gcode/src/serialize.rs` — remove the 9 `ORCA_CONFIG_PADDING` rows: `top_solid_infill_flow_ratio`, `print_flow_ratio`, `bottom_solid_infill_flow_ratio`, `first_layer_flow_ratio`, `outer_wall_flow_ratio`, `inner_wall_flow_ratio`, `gap_fill_flow_ratio`, `support_interface_flow_ratio`, `small_area_infill_flow_compensation`. Leave `is_infill_first`, `max_travel_detour_distance`, `reduce_crossing_wall`, and `scarf_joint_flow_ratio` untouched.
  - `docs/config/host-keys.toml` — add `[host_runtime]` rows for all 17 keys.
  - `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs` — assert all 17 keys in `host_runtime_keys_match_constants`.
  - `crates/slicer-config/tests/registry_census_tdd.rs` — update host-runtime census list.
  - `docs/15_config_keys_reference.md` — **generated only** via `cargo xtask gen-config-docs`.
- **Verification:**
  - `cargo xtask gen-config-docs && cargo xtask gen-config-docs --check`
  - `cargo test -p slicer-ir --lib omit_from_config_block_is_marked_on_exactly_the_five_keys 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
  - `cargo test -p slicer-gcode --lib serialize 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
  - `cargo test -p slicer-runtime --test unit host_runtime_keys_match_constants 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
  - `cargo test -p slicer-config --test registry_census_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
  - `cargo test -p slicer-runtime --test e2e wedge_per_region_config_delivery_structural_canary 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- **Exit condition:** 17 keys registered, 9 padding twins removed, padding canary and `CONFIG_BLOCK_ACCEPTED_TARGET` green, `omit_from_config_block` test untouched and green.

## Step 2 — Implement `flow_ratios.rs` (role multiplier + PCHIP SAFC)

- **Objective:** Create `crates/slicer-gcode/src/flow_ratios.rs` (with AGPLv3 attribution header citing `GCode.cpp` and `GCode/SmallAreaInfillFlowCompensator.cpp` per `docs/ORCASLICER_ATTRIBUTION.md`) implementing `FlowRatioConfig::from_resolved_config`, `SmallAreaInfillFlowCompensator` (Fritsch-Carlson PCHIP + strict validation), and `role_flow_multiplier`.
- **Files allowed to edit:**
  - `crates/slicer-gcode/src/flow_ratios.rs` (new)
  - `crates/slicer-gcode/src/lib.rs` (declare module)
- **Verification:**
  - `cargo check -p slicer-gcode --all-targets`
  - `cargo clippy -p slicer-gcode --all-targets -- -D warnings`
- **Exit condition:** Module compiles cleanly; PCHIP knots, interior monotonicity, >max_length return `1.0`, and malformed-model rejection match canonical `SmallAreaInfillFlowCompensator.cpp`.

## Step 3 — Wire `effective_flow_factor` into `emit.rs` and update overhang predicate

- **Objective:** Apply `effective_flow_factor = point.flow_factor * role_mult * safc_mult` in `DefaultGCodeEmitter::emit_instance` (`crates/slicer-gcode/src/emit.rs`) for both `e_delta` and `resolve_extrusion_feedrate` (ADR-0072), skipping `order_lock.is_some()` paths, and update `overhang_annotations_consumed` (`crates/slicer-sdk/src/config_predicates.rs`) for `set_other_flow_ratios && overhang_flow_ratio != 1.0`.
- **Preconditions:** Step 2 green. Inspect `DefaultGCodeEmitter::emit_instance`, `resolve_extrusion_feedrate` (`crates/slicer-gcode/src/emit.rs`), and `overhang_annotations_consumed` (`crates/slicer-sdk/src/config_predicates.rs`). Also check whether `classic-perimeters.toml` and `arachne-perimeters.toml` declare/read `set_other_flow_ratios` and `overhang_flow_ratio` (if not, avoid `RegistryWarning::ModuleDefaultForHostKey` by reading them without `default =`, or passing via host predicate — keep module manifests clean!).
- **Files allowed to edit:**
  - `crates/slicer-gcode/src/emit.rs`
  - `crates/slicer-sdk/src/config_predicates.rs` (plus unit tests in same module)
  - `modules/core-modules/classic-perimeters/classic-perimeters.toml` and `modules/core-modules/arachne-perimeters/arachne-perimeters.toml` only if needed to expose `set_other_flow_ratios`/`overhang_flow_ratio` to `overhang_annotations_consumed` without `default =`. (If edited, rebuild guests with `cargo xtask build-guests`.)
- **Verification:**
  - `cargo test -p slicer-sdk --lib config_predicates 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
  - `cargo check -p slicer-gcode -p slicer-sdk -p slicer-runtime --all-targets`
- **Exit condition:** `E` and ADR-0072 `flow_factor` both receive `effective_flow_factor`; `order_lock` bypasses scaling; overhang vertices stay stamped when `overhang_flow_ratio` is active.

## Step 4 — Add `flow_ratio_emission_tdd.rs` and run all gates

- **Objective:** Cover AC-1 through AC-7 and AC-N1–AC-N2 with independent hand-derived expectations (`docs/22_test_quality.md`). Include non-empty entity assertions before every loop and negative controls for bounds/malformed SAFC/`order_lock`.
- **Files allowed to edit:**
  - `crates/slicer-gcode/tests/flow_ratio_emission_tdd.rs` (new standalone test binary)
  - `crates/slicer-config/tests/` (if validating extension bounds through `assemble_registry` → `resolve_scope_stack`)
- **Verification:**
  - `cargo test -p slicer-gcode --test flow_ratio_emission_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
  - `cargo xtask gen-config-docs --check && cargo xtask check-literals && cargo xtask check-test-quality && cargo xtask check-fmt`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo xtask build-guests --check` (exit 0; run `cargo xtask build-guests` first if any perimeter manifest changed in Step 3)
  - `cargo xtask test --summary --workspace` (delegated closure gate returning `FACT pass/fail`)
- **Exit condition:** Every AC and gate passes with non-zero test counts.

## Step 5 — Record deviations, update ledger, and execute Rule 8 live differential

- **Objective:** Record the re-derived `DEV-###` row in `docs/DEVIATION_LOG.md`, update `04-asset-tier-assignment.md` / `05-asset-packet-list.md`, and execute all 7 live differential cases in `packet.spec.md` § Rule 8 against `C:\Program Files\OrcaSlicer\orca-slicer.exe`.
- **Exit condition:** Differential table complete with zero unexplained mismatches; `packet.spec.md` marked `status: implemented`.
