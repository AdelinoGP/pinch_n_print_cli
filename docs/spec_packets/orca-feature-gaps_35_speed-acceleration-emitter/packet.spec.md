---
packet: orca-feature-gaps_35_speed-acceleration-emitter
status: implemented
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

## Implementation closure record (2026-12-28)

### Files changed

- `crates/slicer-ir/src/resolved_config.rs`: added `HostKeyMeta::base_key: Option<&'static str>` (`None` in `HostKeyMeta::NONE`), appended the 12 `HOST_RUNTIME_KEYS` rows (`accel_to_decel_enable`/`factor` with `WHOLE_PRINT_ONLY_SCOPES`, `VectorScope::None`; ten per-extruder accelerations with `EXTRUDER_CAPABLE_SCOPES`, `VectorScope::Extruder`; `base_key` on `bridge_acceleration`, `sparse_infill_acceleration`, `internal_solid_infill_acceleration`, `initial_layer_travel_acceleration`), and extended the in-file AC-1 host roster with the packet-35 keys plus pre-existing packet-69/70 drift (`nozzle_hrc`, `nozzle_type`, `required_nozzle_HRC`, `curr_bed_type`, `bed_temperature_formula`, `support_multi_bed_types`, 12 plate-temperature rows).
- `crates/slicer-config/src/lib.rs`: `declaration_from_host_parts` forwards `meta.base_key.map(str::to_owned)` into `Declaration::base_key`.
- `crates/slicer-gcode/src/flavor.rs`: `set_acceleration(&self, mm_s2, accel_to_decel_factor: Option<u32>)` adds Klipper `ACCEL_TO_DECEL=` integer division (`accel * factor / 100`); new `set_accel_and_jerk(&self, accel, jerk, accel_to_decel_factor, last_accel, last_jerk) -> Option<String>` matches `GCodeWriter::set_accel_and_jerk` with `jerk > 0.01` / `1e-4` dedup and `None` off Klipper.
- `crates/slicer-gcode/src/emit.rs`: `EmitState` carries `last_accel` / `last_travel_accel`; `DefaultGCodeEmitter` adds per-extruder config resolution (`extruder_for_tool` / `config_for_tool`), `GCode::_extrude` role precedence, `GCode::travel_to` layer-0/layer-1 selection, machine-max clamping against `.normal`, flavor-specific `GCodeWriter::set_acceleration_internal` emission, and travel acceleration at the start of each entity's explicit travel sequence and each `travel_to`-equivalent move (toolchange tower/continuity travel, inter-object travel). Klipper `accel_to_decel_factor` is `Some(factor)` iff enabled.
- `crates/slicer-gcode/tests/speed_accel_emission_tdd.rs` (new): AC-1, AC-2, AC-4 emitter half, AC-5, AC-6, AC-N1 (positive+negative control).
- `crates/slicer-gcode/tests/gcode_flavor_dialect_tdd.rs`: `set_acceleration(..., factor)` coverage for all five flavors, integer division, disable omission, and combined `set_accel_and_jerk`.
- `crates/slicer-config/tests/automatic_value_expansion_tdd.rs`: AC-3 live-registry expansion + absolute pass-through; AC-N2 negative/out-of-range/domain rejections naming the key. Also updated the negative-sentinel owner roster for pre-existing merged-packet rows (`filament_tower_interface_print_temp` packet 03; `initial_layer_fan_speed`, `internal_bridge_fan_speed`, `ironing_fan_speed`, `support_material_interface_fan_speed` packet 62; `lateral_lattice_angle_1/2` packet 13; `prime_tower_brim_width` packet 20/03) so the live census is green.
- `crates/slicer-config/tests/scope_eligibility_tdd.rs`: AC-4 live-registry object-scope denial + extruder-scope admission/expansion; AC-1 roster catch-up with the packet-35 rows.
- `crates/slicer-config/tests/registry_census_tdd.rs`: row count 84 -> 96, ordered key list, and a new canonical-shape/base-key/vector-scope test for all 12 rows.
- `crates/slicer-config/tests/registry_assembly_tdd.rs`: live vector-axis roster catch-up (`required_nozzle_HRC`, `extruder_offset`, `nozzle_type`, ten packet-35 per-extruder accelerations).
- `crates/slicer-config/tests/resolved_config_view_tdd.rs`: omitted-key roster catch-up (`support_interface_fill_holder`, pre-existing packet 16 drift).
- `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs`: locks the 12 `[host_runtime]` doc rows to `HOST_RUNTIME_KEYS` (type, default, `vector_scope`, `base_key`).
- `docs/config/host-keys.toml`, `docs/15_config_keys_reference.md` (regenerated via `cargo xtask gen-config-docs`; 548 module keys, 114 host keys, 32 Orca deviations).
- `docs/DEVIATION_LOG.md`: appended `DEV-226` (re-derived next free after `DEV-225`).
- `docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md` and `05-asset-packet-list.md`: P56 / acceleration rows updated to implemented with `initial_layer_travel_acceleration`.

### Acceptance criteria evidence

- **AC-1** `default_config_marlin2_emits_canonical_acceleration_sequence` (`speed_accel_emission_tdd`): default resolved config under `marlin2` emits `M204 P300`, `M204 T10000`, `M204 P500`, `M204 P10000`, `M204 P500` with dedup; serialized lines verified exact.
- **AC-2** `role_precedence_and_travel_selection_match_canonical_order`, `zero_role_acceleration_arms_fall_through_to_default`, `zero_initial_layer_travel_acceleration_suppresses_only_first_layer`, `acceleration_rounding_uses_floor_plus_half`: all eight precedence steps, overhang-marked wall -> bridge, `BottomSolidInfill`/`GapFill`/support/`Skirt`/`Brim` -> default, zero-arm fallthrough, layer-0/layer-1 travel selection (50% -> 5000, travel 9000), and rounding.
- **AC-3** `live_acceleration_percent_values_expand_against_declared_base_keys` (`slicer-config`): live `HostKeyMeta::base_key` registry rows expand `bridge_acceleration = 50%` of 800 -> 400, `sparse_infill_acceleration`/`internal_solid_infill_acceleration` 100% of 600 -> 600, `initial_layer_travel_acceleration = 50%` of 8000 -> 4000; absolute values pass through verbatim.
- **AC-4** `acceleration_object_scope_is_denied_while_extruder_scope_resolves` (`slicer-config`) + `per_extruder_acceleration_switches_by_filament_map` (`slicer-gcode`): object scope `ScopeDenied` naming `outer_wall_acceleration`; extruder scope resolves and expands bridge 50% of 2000 -> 1000; emitter switches `M204 P500` -> `M204 P2000` through `filament_map`/`extruder_configs`.
- **AC-5** `acceleration_flavor_forms_and_klipper_accel_to_decel`, `travel_acceleration_flavor_forms_follow_set_acceleration_internal`, `machine_max_acceleration_clamps_print_and_travel`: all five flavors print/travel forms, Klipper `ACCEL_TO_DECEL` `500*50/100=250` and `301*50/100=150`, suffix omitted when disabled, print 5000 clamped to 2000 and travel 9000 clamped to 6000.
- **AC-6** `change_dedup_is_independent_for_print_and_separate_travel`: consecutive duplicates collapse, print/travel dedup states independent, change re-emits.
- **AC-N1** `zero_default_acceleration_master_gate_emits_nothing`: all five flavors emit zero acceleration commands with `default_acceleration = 0`; positive control emits.
- **AC-N2** `live_acceleration_keys_reject_invalid_values_naming_the_key` + `acceleration_object_scope_is_denied_while_extruder_scope_resolves`: every acceleration `-1` rejected naming the key, `accel_to_decel_factor` `0`/`101` rejected, `accel_to_decel_enable` non-bool spelling rejected, object override rejected. Note: the authored AC-N2 fixture spelling `accel_to_decel_enable = "yes"` is a canonical CLI bool spelling (`slicer_ir::slice_ir::cli_bool_spelling` normalizes `yes -> true`) accepted across the registry (pinned by `slicer-scheduler`'s `config_bounds_enforcement_tdd`), so the rejecting fixture uses `"maybe"` to preserve canonical CLI-bool behavior.

### Verification results (closing tree)

- `cargo xtask gen-config-docs` then `cargo xtask gen-config-docs --check` — exit 0 (`548 module keys, 114 host keys, 32 Orca deviation(s)`).
- `cargo xtask build-guests --sync-locks && cargo xtask build-guests && cargo xtask build-guests --check` — exit 0 (51 lockfiles synced, 27 root-workspace members skipped; 68 guests rebuilt; final `--check` exit 0 fresh).
- `cargo build --workspace` — exit 0.
- `cargo check --workspace --all-targets` — exit 0.
- `cargo check --target wasm32-unknown-unknown -p pnp-wasm` — exit 0.
- `cargo clippy --workspace --all-targets -- -D warnings` — exit 0.
- `cargo xtask check-literals` — exit 0 (`0 violation(s) in 0 file(s) (watchlist: 241 types)`).
- `cargo xtask check-test-quality` — exit 0 (`0 finding(s) in 0 file(s) [enforce mode]`).
- `cargo xtask check-fmt` — exit 0 (`84 package(s) clean`).
- `cargo test -p slicer-gcode --test speed_accel_emission_tdd` — 11 passed, 0 failed.
- `cargo test -p slicer-gcode --test gcode_flavor_dialect_tdd` — 11 passed, 0 failed.
- `cargo test -p slicer-gcode` — all default test targets green (0 failed; `property_gcode` gated lane is not part of the default-feature invocation).
- `cargo test -p slicer-config` — all 17 test binaries green (`automatic_value_expansion_tdd` 13 passed; `scope_eligibility_tdd` 10 passed; `registry_census_tdd` 9 passed; `registry_assembly_tdd` 30 passed; `resolved_config_view_tdd` 9 passed).
- `cargo test -p slicer-ir --lib` — 96 passed, 0 failed (the requested legacy filter `omit_from_config_block_is_marked_on_exactly_the_five_keys` does not exist at HEAD; the live test is `omit_from_config_block_is_marked_on_the_declared_host_only_keys`, run via the full `--lib` suite and green).
- `cargo test -p slicer-runtime --test unit host_runtime_keys_match_constants` — 1 passed, 0 failed.
- `cargo test -p slicer-runtime --test integration` — 395 passed, 4 ignored, 14 failed; none touch acceleration: `coarse_support_pitch_emits_free_floating_extruding_rows` and support family tests (part-cooling `modify_entity`/tree wall geometry), `full_coverage_external_override_tdd` (module binding), `infill_partitioned_input_tdd` (7 tests: `fill_multiline` missing from module view), `manifest_default_reconcile_tdd` (2 tests: unclassified `enable_overhang_bridge_fan`/`overhang_fan_threshold`), `support_agg_rasterizer_tdd` (baseline wall leakage). All are pre-existing baseline drift from earlier merged packets, not default-golden M204 regressions.

### Default-output re-baseline provenance

- `git rev-parse HEAD` at implementation: `35cf32ce358ff9bc3534ba836b7030f870ddd788`.
- Uncommitted diff: this implementation's working-tree changes (the source/doc/test files listed above plus the new `speed_accel_emission_tdd.rs`); no other dirty files.
- Build profile: `dev` (`cargo build --workspace`).
- Features: default workspace features (`slicer-gcode` default `orca-compat`; no `--all-features`; `slicer-integrated-modules` not invoked with `--all-features`).
- `CARGO_TARGET_DIR`: unset (default `D:\slicerProject\pinch_n_print_cli_3\target`).
- Re-baseline disposition: no committed default-output G-code byte-golden required rewriting. The intended default `M204 P500`/`M204 T10000` change is newly pinned by `speed_accel_emission_tdd`; all pre-existing `slicer-gcode` and `slicer-config` tests stayed green unchanged (only config-registry oracles needed catch-up edits, listed above). Runtime integration failures observed are unrelated pre-existing drift (listed above), not acceleration output.

### Rule 8 live differential

- OrcaSlicer: installed `C:\Program Files\OrcaSlicer\orca-slicer.exe`, generated header `; generated by OrcaSlicer 2.5.1 on 2026-12-28`.
- Presets: `target/orca-vendor/BBL` — `machine/Bambu Lab A1 0.4 nozzle.json` + `process/0.20mm Standard @BBL A1.json` + `filament/Bambu PLA Basic @BBL A1.json` for cases 1-5; `machine/Bambu Lab H2D 0.4 nozzle.json` + `process/0.20mm Standard @BBL H2D.json` + `filament/Bambu PLA Basic @BBL H2D.json` + `target/scratch/orca-diff-68/two_tool.3mf` for case 6.
- Model (cases 1-5): `target/scratch/orca-diff-35/bridge_box.stl` (synthetic 15 mm tall box: 10x10x10 stem with 30x10x5 bridge slab; 75 layers; outer/inner/skirt/top/bottom/internal-solid/sparse + bridge roles).
- Driver/evidence: `target/scratch/orca-diff-35/run_diff35.py`, `diff35_results.json`, per-case `*_orca_cmd.txt`, `*_port_cmd.txt`, `orca_out/<tag>/plate_1.gcode`, `port_out/<tag>.gcode` (all under gitignored `target/`).
- Orca command shape: `orca-slicer.exe --slice 0 --load-settings <machine>;<process> --load-filaments <filament(s)> --arrange 0 --enable-prime-tower=0 --skirt-loops=1 --brim-width=0 --machine-start-gcode=START --machine-end-gcode=END --change-filament-gcode=CHANGE [--gcode-flavor=<flavor> + overrides] --outputdir <dir> <model>`.
- Port command shape: `target/debug/pnp_cli.exe slice --model <model> --module-dir modules/core-modules --no-default-module-paths --config <per-case JSON> --output <out.gcode> --no-progress-events`.
- Base overrides matched on both: `default_acceleration=500`, `initial_layer_acceleration=300`, `outer_wall_acceleration=500`, `inner_wall_acceleration=10000`, `top_surface_acceleration=500`, `travel_acceleration=10000`, `bridge_acceleration=50%`, `sparse_infill_acceleration=100%`, `internal_solid_infill_acceleration=100%`, `initial_layer_travel_acceleration=100%`, `accel_to_decel_enable=1`, `accel_to_decel_factor=50`, machine max accel extruding/travel/x/y/z `20000,20000` (four slots on H2D) and e `50000`. Both run with `skirt_loops=1`/`brim 0`.
- Harness notes: installed 2.5.1 `read_cli` collapses comma/repeated coFloats overrides (`--outer-wall-acceleration=500,2000` land as `500,500`); case 6 therefore patches the gitignored `target/orca-vendor/BBL/process/0.20mm Standard @BBL H2D.json` preset in place to a 7-slot `["500","2000",...]` vector for the run and restores it. Orca's `time_lapse_gcode` template emits indented `M204 S5000` lines outside the CONFIG_BLOCK; these are macro-template text inside `; SKIPPABLE_START`/`; SKIPPABLE_END` and are excluded from the per-move counts.

| Case | CLI / preset overrides | OrcaSlicer 2.5.1 measured | Port measured | Verdict |
|---|---|---|---|---|
| 1 default `marlin2` | base overrides above | pre-layer machine envelope `M201 X20000...` / `M204 P20000 R5000 T20000`; layer 0 `M204 P300`, `M204 T10000`; layer 1+ values `M204 P500`, `M204 P10000`, `M204 P250` (bridge 50% of 500), `M204 T10000`, `M204 T500` (short-travel outer override, 96 occurrences) | no machine envelope (packet 27 out of scope); layer 0 `M204 P300`, `M204 T10000`; layer 1+ values `M204 P500`, `M204 P10000`, `M204 P250`; single `M204 T10000` (dedup; no short-travel override) | Match on all implemented-scope values and layer-0 order. Divergence: Orca's `M204 T500` short-travel overrides are deferred (Scope Out / DEV-226); repeated `M204 T10000` is a consequence of that alternating travel value in Orca's writer |
| 2 percent bases | `outer_wall_acceleration=800`, `travel_acceleration=8000`, `bridge_acceleration=50%`, `sparse_infill_acceleration=80%`, `internal_solid_infill_acceleration=100%`, `initial_layer_travel_acceleration=50%`, `default_acceleration=500` | layer 0 `M204 P300`, `M204 T4000`; layer 1+ `M204 P800`, `M204 P400` (bridge 50% of 800 and sparse 80% of 500), `M204 P500`, `M204 P10000`, `M204 T800` (short-travel outer 800), `M204 T8000` | layer 0 `M204 P300`, `M204 T4000`; layer 1+ `M204 P800`, `M204 P400`, `M204 P500`, `M204 P10000`; `M204 T4000` only | Confirms `400`, `400`, `4000` exactly on both. Port shares percent expansion with Orca; missing `T800` short-travel (deferred) and no layer-1 explicit `TravelMove` row in this live stream so `T8000` is not re-emitted (unit AC-2 pins layer-1 `T9000`) |
| 3 `default_acceleration=0` | case 2 + `default_acceleration=0` (port uses absolute sparse/internal-solid 400 because a zero percent base is rejected by base-key expansion) | 0 per-move acceleration lines (only pre-layer machine envelope `M201`/`M204 P20000 R5000 T20000`); no `M204 S/T` after layer start | 0 acceleration lines total (no envelope in this packet) | Match: master gate suppresses every per-move `M204`; the pre-layer machine envelope is packet 27 / out of scope |
| 4a Klipper `accel_to_decel_enable=1`, factor 50 | `gcode_flavor=klipper`, base overrides | all accel lines `SET_VELOCITY_LIMIT ACCEL=... ACCEL_TO_DECEL=... MINIMUM_CRUISE_RATIO=0.5`: `300/150`, `500/250`, `250/125`, `10000/5000` (integer division by 2) | exact lines `SET_VELOCITY_LIMIT ACCEL=... ACCEL_TO_DECEL=...`: `300/150`, `500/250`, `250/125`, `10000/5000` (no `MINIMUM_CRUISE_RATIO` token) | Match on acceleration and integer-division relation; Orca 2.5.1 adds `MINIMUM_CRUISE_RATIO=0.5`, absent from the `GCodeWriter::set_acceleration_internal` snapshot and AC-5 exact form (recorded DEV-226) |
| 4b Klipper `accel_to_decel_enable=0` | 4a + `accel_to_decel_enable=0` | `SET_VELOCITY_LIMIT ACCEL=300`, `ACCEL=500`, `ACCEL=250`, `ACCEL=10000` (suffix omitted) | `SET_VELOCITY_LIMIT ACCEL=300`, `ACCEL=500`, `ACCEL=250`, `ACCEL=10000` (suffix omitted) | Match |
| 5 legacy `marlin` | `gcode_flavor=marlin`, base overrides | per-move `M204 S300`, `M204 S500`, `M204 S10000`, `M204 S250`; no `M204 T` per-move command (pre-layer envelope `M201`/`M204 P20000 R5000 T20000` only) | `M204 S300`, `M204 S500`, `M204 S10000`, `M204 S250`; no `M204 T` | Match |
| 6a multi-extruder scoped key | patched H2D process `outer_wall_acceleration=["500","2000",...]`; port `extruder_config:1:outer_wall_acceleration=2000` on `two_tool.3mf` (`filament_map=["2","1"]`, `physical_extruder_map=["1","0"]`) | `obj-a-tool0`: `M204 P2000`, `M204 P1000` (bridge 50% of 2000), `M204 P500`, `M204 P10000`, `M204 T10000`, `M204 T2000` (short-travel outer 2000); `obj-b-tool1`: `M204 P500`, `M204 P250` (bridge 50% of 500), `M204 P10000`, `M204 T10000`, `M204 T500` | tool 0: `M204 P2000`, `M204 P1000`, `M204 P500`, `M204 P10000`, `M204 T10000`; tool 1: `M204 P500`, `M204 P250`, `M204 P10000` | Match on the per-extruder switch (`P2000`/`P1000` vs `P250`/`P500`) and shared values; short-travel `T2000`/`T500` deferred |
| 6b multi-extruder array | same Orca; port `outer_wall_acceleration=[500,2000]` | same as 6a | identical to 6a (`tool 0 P2000/P1000`, `tool 1 P500/P250`) | Match; both config spellings reach the same per-extruder values |

Live-differential observations and divergences:

- Installed 2.5.1 Klipper adds `MINIMUM_CRUISE_RATIO=0.5` to every `SET_VELOCITY_LIMIT`; `GCodeWriter::set_acceleration_internal` in the captured OrcaSlicerDocumented source and this packet's AC-5 exact string do not. Port follows the captured canonical snapshot; recorded in DEV-226.
- Installed 2.5.1 `GCode::travel_to` emits short-travel `M204 T{outer_wall_acceleration}` overrides (T500, T800, T2000) after short outer-wall travels; this is explicitly deferred in the packet's Scope Out (`DEV-226`) and accounts for Orca's repeated long-travel `T10000` lines breaking dedup while the port keeps a single `T10000`.
- Installed 2.5.1 writes a pre-layer machine envelope (`M201`/`M204 P.. R.. T..`) even when `default_acceleration = 0`; the envelope is packet `orca-feature-gaps_27_machine-motion-limits-emitter` scope and not emitted by this packet.
- Port live streams encode most entity-to-entity travels as leading non-extruding first-point moves rather than `TravelMove` rows; travel acceleration fires on the explicit `TravelMove` / toolchange-travel / inter-object travel sites in `DefaultGCodeEmitter` (unit AC-1/AC-2/AC-6 pin layer-0 and layer-1 `M204 T` selection with explicit travel rows). Capturing short-travel and implicit leading-point travels is a Rule 9 follow-up candidate.

### Rule 9 deferral candidates (unnumbered; orchestrator assigns IDs)

1. **Short-travel `bridge_acceleration` / `outer_wall_acceleration` overrides in `GCode::travel_to`** (`travel.length() < scale_(retraction_minimum_travel)`, role external/overhang perimeter) — Scope Out, DEV-226; live Orca measured `M204 T500`/`T800`/`T2000`.
2. **`GCode::_do_export` calibration-PA-line `outer_wall_acceleration` arm** — Scope Out, DEV-226.
3. **`WipeTower::set_accelerations`** — Scope Out; lands with prime-tower body packet `orca-feature-gaps_20_prime-tower-body-parity`.
4. **`Print::validate` warn-and-cap acceleration diagnostics** — Scope Out; port rejects out-of-range values per ticket 113 / DEV-226.
5. **`#if 0`-disabled `first_layer_acceleration_over_raft` branch in `GCode::_extrude`** — dead upstream, Scope Out.
6. **Implicit leading-point travel acceleration** — port `LayerCollectionIR` encodes many entity-to-entity travels as the first non-extruding point of an entity rather than a `TravelMove` row; wiring travel-acceleration emission to those leading moves (and/or short-travel overrides) would close the live Rule 8 case 1/2/6 travel-count differences.
7. **Klipper `MINIMUM_CRUISE_RATIO=0.5` suffix** — installed 2.5.1 emits it; re-verify against target upstream revision and either include it or confirm the canonical snapshot (DEV-226).
