---
packet: orca-feature-gaps_35_speed-acceleration-emitter
status: draft
legacy_id: 289-speed-acceleration-emitter (P56)
backlog_source: docs/specs/orca-feature-gap/issues/215-reauthor-motion-envelope-and-flow-ratios.md
---

# Per-role and travel acceleration emission

## Goal

Port canonical `GCode::_extrude` (`GCode.cpp`) role-gated acceleration and `GCode::travel_to` (`GCode.cpp`) travel acceleration — including `initial_layer_travel_acceleration` folded from [ticket 166](../../specs/orca-feature-gap/issues/166-queue-pre-snapshot-source-omissions.md), ADR-0075 `VectorScope::Extruder`, registry-driven `base_key` percent expansion via `expand_automatic_values`, and Klipper's combined `SET_VELOCITY_LIMIT` (`GCodeWriter::set_accel_and_jerk`, `GCodeWriter.cpp`) — into `crates/slicer-gcode` and `crates/slicer-config`, and re-baseline affected default goldens with recorded provenance for the intended `default_acceleration = 500` output change.

## Why

Legacy packet `orca-feature-gaps_35` (P56) carried drifted premises caught by ticket 158 (row 35) and re-verified against HEAD and `OrcaSlicerDocumented`:

1. **Missing `base_key` forwarding for host keys:** `HostKeyMeta` (`crates/slicer-ir/src/resolved_config.rs`) has no `base_key` field yet, and `declaration_from_host_parts` (`crates/slicer-config/src/lib.rs`) hardcodes `base_key: None`. Adding `HostKeyMeta::base_key` and forwarding it unlocks `selected_base_key`, `validate_base_keys`, and `expand_automatic_values` (`crates/slicer-config/src/lib.rs`) natively for `bridge_acceleration`, `sparse_infill_acceleration`, `internal_solid_infill_acceleration`, and `initial_layer_travel_acceleration` (and packet 38's `initial_layer_travel_jerk`).
2. **Per-extruder model (ADR-0075 / drift S11):** canonical declares all ten acceleration keys as `coFloats` / `coFloatsOrPercents` indexed by `NOZZLE_CONFIG` (`get_nozzle_config_index`). Now that `orca-feature-gaps_54_two-tier-extruder-and-tool-config-model` is `implemented`, all ten use `VectorScope::Extruder` + `EXTRUDER_CAPABLE_SCOPES` (read from `extruder_configs.get(&extruder_for_tool(active_tool))`), never scalar-only fields.
3. **Frozen `RegionMapIR` layout (drift S8):** all 12 keys live in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`), `omit_from_config_block: false`, zero `ORCA_CONFIG_PADDING` twins (verified by `rg`).
4. **Missing `initial_layer_travel_acceleration` (ticket 166):** folded in from pre-snapshot omission triage (`base_key = "travel_acceleration"`, `VectorScope::Extruder`, `GCode::travel_to`).
5. **Klipper `ACCEL_TO_DECEL` & combined command:** `GcodeFlavor::set_acceleration` (`crates/slicer-gcode/src/flavor.rs`) omits `ACCEL_TO_DECEL=<accel * factor / 100>` and `GcodeFlavor` has no `set_accel_and_jerk` helper (shared with packet 38). Machine-max clamping (`machine_max_acceleration_extruding.normal`, `machine_max_acceleration_travel.normal`) was also missing.
6. **Unbudgeted default output change & provenance:** `default_acceleration = 500.0` is **not** identity — default `marlin2` slices newly emit `M204 P500` and `M204 T10000`. Legacy drafts omitted golden re-baselining with provenance (`git rev-parse HEAD`, dirty diff, profile, features, `CARGO_TARGET_DIR`).
7. **Quality drift (S2, S5, S6):** collided `DEV-181` reservation, missing Rule 8 plan, and false-green `| tail -5` commands.

## Scope

- **In:**
  - Add `pub base_key: Option<&'static str>` to `HostKeyMeta` (`crates/slicer-ir/src/resolved_config.rs`, `None` in `HostKeyMeta::NONE`) and forward `meta.base_key.map(str::to_owned)` in `declaration_from_host_parts` (`crates/slicer-config/src/lib.rs`).
  - Register **12** keys in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`), `omit_from_config_block: false`, zero `ORCA_CONFIG_PADDING` twins:
    - Print-wide Klipper flags (2): `accel_to_decel_enable`, `accel_to_decel_factor` (`WHOLE_PRINT_ONLY_SCOPES`, `VectorScope::None`).
    - Per-extruder accelerations (10, `EXTRUDER_CAPABLE_SCOPES`, `VectorScope::Extruder`): `default_acceleration`, `initial_layer_acceleration`, `inner_wall_acceleration`, `outer_wall_acceleration`, `top_surface_acceleration`, `travel_acceleration`, `bridge_acceleration` (`float_or_percent`, `base_key: Some("outer_wall_acceleration")`), `sparse_infill_acceleration` (`float_or_percent`, `base_key: Some("default_acceleration")`), `internal_solid_infill_acceleration` (`float_or_percent`, `base_key: Some("default_acceleration")`), `initial_layer_travel_acceleration` (`float_or_percent`, `base_key: Some("travel_acceleration")`, ticket 166).
  - Extend `GcodeFlavor` (`crates/slicer-gcode/src/flavor.rs`):
    - Add `accel_to_decel_factor: Option<u32>` support for Klipper (`ACCEL_TO_DECEL=<accel * factor / 100>` integer division matching `GCodeWriter::set_acceleration_internal`).
    - Add single-owner `set_accel_and_jerk(&self, accel: u32, jerk: f32, accel_to_decel_factor: Option<u32>, last_accel: &mut u32, last_jerk: &mut f32) -> Option<String>` matching `GCodeWriter::set_accel_and_jerk` (`GCodeWriter.cpp`), shared with packet 38.
  - Reuse `with_extruder_configs` / `extruder_for_tool` on `DefaultGCodeEmitter` (`crates/slicer-gcode/src/emit.rs`; added by packet 27 if implemented first, else here).
  - Emit per-entity print accel and per-travel travel accel with change-dedup (`last_accel`, `last_travel_accel`) and clamping against `machine_max_acceleration_extruding.normal` / `machine_max_acceleration_travel.normal`.
  - Update `docs/config/host-keys.toml`, `host_runtime_keys_match_constants`, `registry_census_tdd`, and regenerate `docs/15_config_keys_reference.md`.
  - Re-baseline affected default G-code goldens/tests with full provenance (`docs/spec_packets/README.md` gotcha 9).
- **Out (Rule 9 deferrals — drafts provided in ticket 215 close record / coordinator reply):**
  - Short-travel `bridge_acceleration` / `outer_wall_acceleration` overrides in `GCode::travel_to` (`travel.length() < scale_(retraction_minimum_travel)`).
  - `GCode::_do_export` calibration-PA-line `outer_wall_acceleration` arm.
  - `WipeTower::set_accelerations` (`WipeTower.cpp`; lands with prime-tower body packet `orca-feature-gaps_20_prime-tower-body-parity`).
  - `Print::validate` warn-and-cap acceleration diagnostics (port rejects out-of-range values per ticket 113).
  - `GCode.cpp::_extrude` `#if 0`-disabled `first_layer_acceleration_over_raft` branch (dead upstream).

## Depends on

- **Satisfied:** `orca-feature-gaps_54_two-tier-extruder-and-tool-config-model` (`status: implemented`), providing `ConfigScope::Extruder(u32)`, `VectorScope::Extruder`, `per_extruder_configs_map`, and `topology.filament_map`.
- **Stream-position sibling:** `orca-feature-gaps_27_machine-motion-limits-emitter` (envelope opens stream ahead of per-path `M204`; both share `with_extruder_configs` — packet 27 owns `with_extruder_configs` if landed first).
- **Shared helper sibling:** `orca-feature-gaps_38_speed-jerk-xy-emitter` (reuses `HostKeyMeta::base_key` and `GcodeFlavor::set_accel_and_jerk`).

## Design notes

### Per-key parity table (Authoring Rules 1 and 5 — zero declaration-only keys)

All 12 keys are `HOST_RUNTIME_KEYS` rows (`crates/slicer-ir/src/resolved_config.rs`), `omit_from_config_block: false`, zero `ORCA_CONFIG_PADDING` twins.

| Key | Type / Default / Bounds (`PrintConfig.cpp`) | `base_key` | Scope / `vector_scope` / `denied_scopes` | Canonical read site (`GCode.cpp` / `GCodeWriter.cpp`) |
|---|---|---|---|---|
| `accel_to_decel_enable` | `bool`, `true` | — | `SCOPE_PRINT` / `None` / `WHOLE_PRINT_ONLY_SCOPES` | `GCodeWriter::set_acceleration_internal`, `set_accel_and_jerk` |
| `accel_to_decel_factor` | `percent`, `50`, `min: 1`, `max: 100` | — | `SCOPE_PRINT` / `None` / `WHOLE_PRINT_ONLY_SCOPES` | same (`accel * factor / 100`) |
| `default_acceleration` | `float`, `500.0`, `min: 0.0` | — | `SCOPE_PRINT` / `Extruder` / `EXTRUDER_CAPABLE_SCOPES` | `GCode::_extrude` (master gate `> 0` + fallback), `GCode::travel_to` (master gate) |
| `initial_layer_acceleration` | `float`, `300.0`, `min: 0.0` | — | `SCOPE_PRINT` / `Extruder` / `EXTRUDER_CAPABLE_SCOPES` | `GCode::_extrude` (layer 0), `GCode::process_layer` |
| `inner_wall_acceleration` | `float`, `10000.0`, `min: 0.0` | — | `SCOPE_PRINT` / `Extruder` / `EXTRUDER_CAPABLE_SCOPES` | `GCode::_extrude` (`InnerWall | ThinWall`) |
| `outer_wall_acceleration` | `float`, `500.0`, `min: 0.0` | — | `SCOPE_PRINT` / `Extruder` / `EXTRUDER_CAPABLE_SCOPES` | `GCode::_extrude` (`OuterWall`) |
| `top_surface_acceleration` | `float`, `500.0`, `min: 0.0` | — | `SCOPE_PRINT` / `Extruder` / `EXTRUDER_CAPABLE_SCOPES` | `GCode::_extrude` (`TopSolidInfill`) |
| `travel_acceleration` | `float`, `10000.0`, `min: 0.0` | — | `SCOPE_PRINT` / `Extruder` / `EXTRUDER_CAPABLE_SCOPES` | `GCode::travel_to` (non-first-layer travels) |
| `bridge_acceleration` | `float_or_percent`, `"50%"`, `min: 0.0` | `"outer_wall_acceleration"` | `SCOPE_PRINT` / `Extruder` / `EXTRUDER_CAPABLE_SCOPES` | `GCode::_extrude` (`BridgeInfill | InternalBridgeInfill` or overhang-marked wall) |
| `sparse_infill_acceleration` | `float_or_percent`, `"100%"`, `min: 0.0` | `"default_acceleration"` | `SCOPE_PRINT` / `Extruder` / `EXTRUDER_CAPABLE_SCOPES` | `GCode::_extrude` (`SparseInfill`) |
| `internal_solid_infill_acceleration` | `float_or_percent`, `"100%"`, `min: 0.0` | `"default_acceleration"` | `SCOPE_PRINT` / `Extruder` / `EXTRUDER_CAPABLE_SCOPES` | `GCode::_extrude` (`InternalSolidInfill`) |
| `initial_layer_travel_acceleration` | `float_or_percent`, `"100%"`, `min: 0.0` | `"travel_acceleration"` | `SCOPE_PRINT` / `Extruder` / `EXTRUDER_CAPABLE_SCOPES` | `GCode::travel_to` (layer 0 travels; ticket 166) |

### Exact canonical arithmetic (`GCode.cpp::_extrude`, `GCode.cpp::travel_to`, `GCodeWriter.cpp`)

1. **Master gate & rounding:** if `default_acceleration <= 0.0`, emit **zero** acceleration commands on print or travel moves (`acceleration_i = 0`). Otherwise `acceleration_i = (acceleration + 0.5).floor() as u32`.
2. **Print-path precedence (`GCode::_extrude`, pure per-entity, no restore state needed):**
   1. `layer.global_layer_index == 0 && initial_layer_acceleration > 0.0` → `initial_layer_acceleration`
   2. `bridge_acceleration > 0.0 && (matches!(role, BridgeInfill | InternalBridgeInfill) || is_overhang_point)` → `bridge_acceleration` (matches `ExtrusionEntity.hpp::is_bridge`)
   3. `sparse_infill_acceleration > 0.0 && matches!(role, SparseInfill)` → `sparse_infill_acceleration`
   4. `internal_solid_infill_acceleration > 0.0 && matches!(role, InternalSolidInfill)` → `internal_solid_infill_acceleration`
   5. `outer_wall_acceleration > 0.0 && matches!(role, OuterWall)` → `outer_wall_acceleration`
   6. `inner_wall_acceleration > 0.0 && matches!(role, InnerWall | ThinWall)` → `inner_wall_acceleration`
   7. `top_surface_acceleration > 0.0 && matches!(role, TopSolidInfill)` → `top_surface_acceleration`
   8. Else (`BottomSolidInfill`, `GapFill`, support roles, `Skirt`, `Brim`, or any role whose key is `0.0`) → `default_acceleration`.
3. **Travel-path selection (`GCode::travel_to`, gated on `default_acceleration > 0.0`):**
   - On `layer.global_layer_index == 0`: if `initial_layer_travel_acceleration > 0.0`, select `initial_layer_travel_acceleration`, else `0` (suppress).
   - On `layer.global_layer_index > 0`: if `travel_acceleration > 0.0`, select `travel_acceleration`, else `0`.
   - Separate travel emission only where `GcodeFlavor::supports_separate_travel_acceleration()` is true (`Marlin2`, `RepRapFirmware` → `M204 T{a}`; `Repetier` → `M202 X{a} Y{a}`). On `Marlin` / `Klipper`, travel uses print accel dedup state (`last_accel`) or no separate command matching `GCodeWriter::set_acceleration_internal`.
4. **Machine-max clamping & dedup (`GCodeWriter::set_acceleration_internal`):**
   - Print accel clamped to `machine_max_acceleration_extruding.normal` when `Some` and `> 0`.
   - Travel accel clamped to `machine_max_acceleration_travel.normal` when `Some` and `> 0`.
   - `0` or equal to `last_value` emits nothing.
5. **Klipper `ACCEL_TO_DECEL` & combined command (`GCodeWriter::set_accel_and_jerk`):**
   - Exact integer division: `a2d = accel * accel_to_decel_factor / 100` (e.g. `500 * 50 / 100 = 250`, `301 * 50 / 100 = 150`).
   - Emit `ACCEL_TO_DECEL={a2d}` suffix iff `accel_to_decel_enable == true`.
   - Combined helper emits `SET_VELOCITY_LIMIT [ACCEL=... [ACCEL_TO_DECEL=...]] [SQUARE_CORNER_VELOCITY=...]\n`, or `None` if neither changed.
6. **Per-extruder lookup:** resolve active extruder via `extruder_for_tool(state.current_tool)` (`filament_map`), then read from `extruder_configs.get(&extruder).unwrap_or(&self.resolved_config)`.

## Acceptance criteria

- **AC-1. Default output change (intended):** with default config under `marlin2`, a mixed-role fixture (outer/inner walls, sparse, top-solid, travel) emits `M204 P500` on print paths (layer 0 uses `M204 P300` from `initial_layer_acceleration = 300`, layer 0 travel uses `M204 T10000` from `initial_layer_travel_acceleration = 100%` of `10000`) and `M204 T10000` on layer-1+ travels; affected goldens are re-baselined with recorded provenance (`HEAD`, diff, profile, features, `CARGO_TARGET_DIR`).
- **AC-2. Role precedence & fallthrough:** with `default_acceleration = 500` and distinct non-default values per role key, layer-0 print uses `initial_layer_acceleration`, layer-1+ matches the exact canonical 8-step order (incl. `BridgeInfill`/`InternalBridgeInfill` → bridge, `BottomSolidInfill`/`GapFill`/support/`Skirt`/`Brim` → default, any `0.0` arm → default), and layer-0 travel uses `initial_layer_travel_acceleration` (e.g. `"50%"` of `10000` → `5000`).
- **AC-3. Registry `base_key` + `expand_automatic_values`:** `"50%"` for `bridge_acceleration` with `outer_wall_acceleration = 800` expands to `400`; `"100%"` for `sparse_infill_acceleration` / `internal_solid_infill_acceleration` with `default_acceleration = 600` expands to `600`; `"50%"` for `initial_layer_travel_acceleration` with `travel_acceleration = 8000` expands to `4000`; absolute values emit verbatim.
- **AC-4. Per-extruder scoping (`VectorScope::Extruder`):** with `extruder_config:0:outer_wall_acceleration = 500` and `extruder_config:1:outer_wall_acceleration = 2000` (or array `[500, 2000]`), moves on extruder 0 emit `M204 P500` and moves on extruder 1 emit `M204 P2000`. Overriding `outer_wall_acceleration` on `object` scope is rejected by `EXTRUDER_CAPABLE_SCOPES` (`denied_scopes`).
- **AC-5. Flavor forms & machine-max clamping:** `Marlin` → `M204 S{a}`, `Marlin2`/`RepRapFirmware` → `M204 P{a}` / `M204 T{a}`, `Repetier` → `M201 X{a} Y{a}` / `M202 X{a} Y{a}`, `Klipper` → `SET_VELOCITY_LIMIT ACCEL={a} ACCEL_TO_DECEL={a * factor / 100}` (suffix omitted when `accel_to_decel_enable = false`). Print accel `5000` clamped to `machine_max_acceleration_extruding = 2000` emits `2000`.
- **AC-6. Change-dedup:** consecutive entities resolving to the same accel emit one `M204 P` line, not repeats; travels dedup independently on `last_travel_accel`.
- **AC-N1. Negative control — master gate `default_acceleration = 0`:** with `default_acceleration = 0` and all other accels set to non-default values, zero `M204` / `M201` / `M202` / `SET_VELOCITY_LIMIT` lines appear anywhere (print or travel).
- **AC-N2. Negative control — bounds & denied scopes:** any accel `-1`, `accel_to_decel_factor = 0` or `101`, `accel_to_decel_enable = "yes"`, or `object_config:...:outer_wall_acceleration` is rejected with an error naming the key.

## Verification

- `cargo test -p slicer-config --test automatic_value_expansion_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-config --test scope_eligibility_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-config --test registry_census_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-gcode --test speed_accel_emission_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-gcode --test gcode_flavor_dialect_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-runtime --test unit host_runtime_keys_match_constants 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-ir --lib omit_from_config_block_is_marked_on_exactly_the_five_keys 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo xtask gen-config-docs --check && cargo xtask check-literals && cargo xtask check-test-quality && cargo xtask check-fmt`
- `cargo clippy --workspace --all-targets -- -D warnings`
- Closure gate: `cargo xtask build-guests --check` (exit 0) and `cargo xtask test --summary --workspace` (delegated, returning `FACT pass/fail`).

## Rule 8 live differential plan (executed at `/swarm` closure)

Using installed `C:\Program Files\OrcaSlicer\orca-slicer.exe` and `target/orca-vendor` presets, slice a synthetic 20 mm box (≥2 layers, with bridge/infill/outer/inner/top roles) on:

1. Default under `marlin2` — confirm layer-0 `M204 P300`, layer-0 travel `M204 T10000`, layer-1+ `M204 P500` / `M204 P10000` (inner wall) / `M204 T10000`.
2. `bridge_acceleration=50%`, `outer_wall_acceleration=800`, `sparse_infill_acceleration=80%`, `default_acceleration=500`, `initial_layer_travel_acceleration=50%`, `travel_acceleration=8000` — confirm `400`, `400`, `4000`.
3. `default_acceleration=0` with non-zero role accels — confirm zero `M204` per-move lines.
4. `gcode_flavor=klipper`, `accel_to_decel_enable=1` vs `0`, `accel_to_decel_factor=50` — confirm `SET_VELOCITY_LIMIT ACCEL=... ACCEL_TO_DECEL=...` integer division vs no suffix.
5. `gcode_flavor=marlin` (legacy) — confirm `M204 S...` and no separate travel command.
6. Multi-extruder (`extruder_config:1:outer_wall_acceleration=2000` / array `[500, 2000]`) — confirm per-extruder switch.

Record exact CLI command, installed version, oracle commit, and per-case table in the closure record. Do **not** commit Orca output or goldens.

## Doc impact

- `docs/config/host-keys.toml` — `[host_runtime]` rows for all 12 keys.
- `docs/15_config_keys_reference.md` — regenerated via `cargo xtask gen-config-docs`.
- `docs/DEVIATION_LOG.md` — record deviations (reject-the-slice vs warn-and-cap, deferred travel overrides/Calib/wipe-tower) using a re-derived `DEV-###` ID.
- `docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md` & `05-asset-packet-list.md` — update P56 + `initial_layer_travel_acceleration` status at closure.
