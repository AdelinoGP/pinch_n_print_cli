---
packet: orca-feature-gaps_38_speed-jerk-xy-emitter
status: draft
legacy_id: 292-speed-jerk-xy-emitter (P59)
backlog_source: docs/specs/orca-feature-gap/issues/215-reauthor-motion-envelope-and-flow-ratios.md
---

# Per-role and travel XY jerk and first-layer junction deviation emission

## Goal

Port canonical `GCode::_extrude` (`GCode.cpp`) role-gated XY jerk, `GCode::travel_to` (`GCode.cpp`) travel jerk — including `initial_layer_travel_jerk` folded from [ticket 166](../../specs/orca-feature-gap/issues/166-queue-pre-snapshot-source-omissions.md) (closing the first-layer travel half of legacy `DEV-184(d)`) — and `GCode::process_layer` first-layer junction deviation into `crates/slicer-gcode`, with ADR-0075 `VectorScope::Extruder`, registry `base_key` expansion, **single-owner** junction deviation (`GcodeFlavor::set_junction_deviation` owned by packet 27), and Rule 9 deferral tickets for the remaining travel-jerk non-borrows.

## Why

Legacy packet `orca-feature-gaps_38` (P59) carried multiple drifted and factually wrong premises caught by ticket 158 (row 38) and re-verified against HEAD and `OrcaSlicerDocumented`:

1. **Wrong canonical `is_infill` role set:** legacy packet 38 mapped `infill_jerk` to `SparseInfill` only. Canonical `ExtrusionEntity.hpp::is_infill` matches **7 roles**: `erBridgeInfill`, `erInternalBridgeInfill`, `erInternalInfill` (`SparseInfill`), `erSolidInfill` (`InternalSolidInfill`), `erTopSolidInfill` (caught earlier by `is_top_surface` when `top_surface_jerk > 0`), `erBottomSurface` (`BottomSolidInfill`), and `erIroning`.
2. **Broken `GcodeFlavor::set_jerk_xy` formatting & threshold (`crates/slicer-gcode/src/flavor.rs`):** the existing helper formats `{:.0}` (truncating fractional jerk like `9.5` → `10`!) and omits canonical's `jerk < 0.01` skip threshold and `machine_max_jerk_x/y.normal` clamping (`GCodeWriter::set_jerk_xy`, `GCodeWriter.cpp`).
3. **Single owner for junction deviation (with packet 27):** `GcodeFlavor::set_junction_deviation` (`crates/slicer-gcode/src/flavor.rs`) must be one shared helper formatting `M205 J{:.3}\n`, clamped to `machine_max_junction_deviation.normal`, gated on `Marlin2 && max_jd > 0 && jd > 0`. Packet 38 reuses it for layer-0 `default_junction_deviation`; never fork a second helper.
4. **Missing `initial_layer_travel_jerk` (ticket 166):** folded in from pre-snapshot omission triage (`float_or_percent`, `base_key: Some("travel_jerk")`, `VectorScope::Extruder`), closing the first-layer travel half of legacy `DEV-184(d)`.
5. **Per-extruder model (ADR-0075 / drift S11):** all 9 keys use `VectorScope::Extruder` + `EXTRUDER_CAPABLE_SCOPES` (read via `extruder_configs.get(&extruder_for_tool(active_tool))`).
6. **Frozen `RegionMapIR` layout (drift S8) & Rule 9:** all 9 keys register in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`), `omit_from_config_block: false`, zero `ORCA_CONFIG_PADDING` twins. Remaining travel-jerk non-borrows have explicit Rule 9 deferral drafts (no silent prose deferrals).
7. **Quality drift (S2, S5, S6):** collided `DEV-184` reservation, missing Rule 8 plan, and false-green `| tail -5` commands.

## Scope

- **In:**
  - Register **9** keys in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`), all `SCOPE_PRINT`, `EXTRUDER_CAPABLE_SCOPES`, `VectorScope::Extruder`, `omit_from_config_block: false`, zero `ORCA_CONFIG_PADDING` twins: `default_jerk`, `default_junction_deviation`, `infill_jerk`, `initial_layer_jerk`, `inner_wall_jerk`, `outer_wall_jerk`, `top_surface_jerk`, `travel_jerk`, `initial_layer_travel_jerk` (`float_or_percent`, `default: Some("100%")`, `base_key: Some("travel_jerk")`, ticket 166).
  - Fix `GcodeFlavor::set_jerk_xy` (`crates/slicer-gcode/src/flavor.rs`): `jerk < 0.01` skip, floating-point formatting (no `{:.0}` truncation), clamp against `machine_max_jerk_x.normal` / `machine_max_jerk_y.normal` when configured and `> 0`.
  - Reuse packet 27's single-owner `GcodeFlavor::set_junction_deviation(&self, jd: f32, max_jd: f32)` and packet 35's `GcodeFlavor::set_accel_and_jerk` (Klipper combined command) and `HostKeyMeta::base_key`.
  - Emit per-entity XY jerk, per-travel XY jerk (layer-0 `initial_layer_travel_jerk`, layer-1+ `travel_jerk`), and layer-0 `default_junction_deviation` (Marlin2 only, once per first layer) in `DefaultGCodeEmitter` (`crates/slicer-gcode/src/emit.rs`), with print/travel change-dedup matching `GCodeWriter::set_jerk_xy` (`m_last_jerk`).
  - Update `docs/config/host-keys.toml`, `host_runtime_keys_match_constants`, `registry_census_tdd`, and regenerate `docs/15_config_keys_reference.md`.
- **Out (Rule 9 deferrals — drafts provided in ticket 215 close record / coordinator reply):**
  - Short-travel `outer_wall_jerk` override (`travel.length() < scale_(retraction_minimum_travel)` near `ExternalPerimeter` / `OverhangPerimeter` in `GCode::travel_to`).
  - `GCode::_do_export` calibration-PA-line `outer_wall_jerk` arm.
  - `Print::validate` jerk warnings (`== 1` artifact warning, machine-max exceedance list, Marlin+JD `ignore_jerk_validation` skip — port rejects out-of-range values per ticket 113).
  - Note: canonical `GCode::travel_to`'s `initial_layer_travel_jerk` arm is **no longer deferred** — it is **in scope** above via ticket 166.

## Depends on

- **Satisfied:** `orca-feature-gaps_54_two-tier-extruder-and-tool-config-model` (`status: implemented`), providing `ConfigScope::Extruder(u32)`, `VectorScope::Extruder`, `per_extruder_configs_map`, and `topology.filament_map`.
- **Reuses:** `orca-feature-gaps_27_machine-motion-limits-emitter` (single-owner `GcodeFlavor::set_junction_deviation`, `with_extruder_configs`, stream position after envelope) and `orca-feature-gaps_35_speed-acceleration-emitter` (`HostKeyMeta::base_key`, `GcodeFlavor::set_accel_and_jerk`).

## Design notes

### Per-key parity table (Authoring Rules 1 and 5 — zero declaration-only keys)

All 9 keys are `HOST_RUNTIME_KEYS` rows (`crates/slicer-ir/src/resolved_config.rs`), `SCOPE_PRINT`, `EXTRUDER_CAPABLE_SCOPES`, `VectorScope::Extruder`, `omit_from_config_block: false`, zero `ORCA_CONFIG_PADDING` twins.

| Key | Type / Default / Bounds (`PrintConfig.cpp`) | `base_key` | Canonical read site (`GCode.cpp` / `GCodeWriter.cpp`) |
|---|---|---|---|
| `default_jerk` | `float`, `0.0`, `min: 0.0` | — | `GCode::_extrude` / `travel_to` / `process_layer` (master gate `> 0` + fallback) |
| `default_junction_deviation` | `float`, `0.0`, `min: 0.0`, `max: 0.3` | — | `GCode::process_layer` (first layer, `Marlin2` only) → `set_junction_deviation` |
| `outer_wall_jerk` | `float`, `9.0`, `min: 0.0` | — | `GCode::_extrude` (`OuterWall`) |
| `inner_wall_jerk` | `float`, `9.0`, `min: 0.0` | — | `GCode::_extrude` (`InnerWall | ThinWall`) |
| `top_surface_jerk` | `float`, `9.0`, `min: 0.0` | — | `GCode::_extrude` (`TopSolidInfill`) |
| `infill_jerk` | `float`, `9.0`, `min: 0.0` | — | `GCode::_extrude` (`ExtrusionEntity.hpp::is_infill`: 7 roles) |
| `initial_layer_jerk` | `float`, `9.0`, `min: 0.0` | — | `GCode::_extrude` (layer 0), `GCode::process_layer` |
| `travel_jerk` | `float`, `12.0`, `min: 0.0` | — | `GCode::travel_to` (layer-1+ travels) |
| `initial_layer_travel_jerk` | `float_or_percent`, `"100%"`, `min: 0.0` | `"travel_jerk"` | `GCode::travel_to` (layer-0 travels; ticket 166) |

### Exact canonical arithmetic (`GCode.cpp::_extrude`, `GCode.cpp::travel_to`, `GCode.cpp::process_layer`, `GCodeWriter.cpp`)

1. **Master gate:** if `default_jerk <= 0.0`, emit **zero** jerk commands (print or travel). Note: `default_junction_deviation` on layer 0 is **independent** of `default_jerk` in `GCode::process_layer` (it gates solely on `flavor == Marlin2 && default_junction_deviation > 0.0 && max_jd > 0.0`).
2. **Print-path precedence (`GCode::_extrude`, pure per-entity, no stateful restore):**
   1. `layer.global_layer_index == 0 && initial_layer_jerk > 0.0` → `initial_layer_jerk`
   2. `outer_wall_jerk > 0.0 && matches!(role, OuterWall)` → `outer_wall_jerk`
   3. `inner_wall_jerk > 0.0 && matches!(role, InnerWall | ThinWall)` → `inner_wall_jerk`
   4. `top_surface_jerk > 0.0 && matches!(role, TopSolidInfill)` → `top_surface_jerk`
   5. `infill_jerk > 0.0 && is_infill_role(role)` where `is_infill_role` matches canonical `ExtrusionEntity.hpp::is_infill`: `BridgeInfill | InternalBridgeInfill | SparseInfill | InternalSolidInfill | TopSolidInfill | BottomSolidInfill | Ironing`
   6. Else (`GapFill`, support roles, `Skirt`, `Brim`, or any `0.0` arm) → `default_jerk`.
3. **Travel-path selection (`GCode::travel_to`, gated on `default_jerk > 0.0`):**
   - `layer.global_layer_index == 0`: `initial_layer_travel_jerk` (if `> 0.0`, else `0.0` suppress).
   - `layer.global_layer_index > 0`: `travel_jerk` (if `> 0.0`, else `0.0` suppress).
4. **Canonical `GCodeWriter::set_jerk_xy` threshold, clamping, and formatting:**
   - Skip when `jerk < 0.01 || (jerk - last_jerk).abs() < 1e-4`.
   - Clamp `jerk_x` to `machine_max_jerk_x.normal` and `jerk_y` to `machine_max_jerk_y.normal` when configured and `> 0.0`.
   - `Marlin` / `Marlin2` / `RepRapFirmware`: `M205 X{jx} Y{jy}\n` (standard float formatting, no `{:.0}` truncation — note `GCodeWriter::set_jerk_xy` uses `std::ostringstream` default precision, NOT integer rounding).
   - `Repetier`: `M207 X{jx.min(jy)}\n`.
   - `Klipper`: `SET_VELOCITY_LIMIT SQUARE_CORNER_VELOCITY={jx.min(jy)}\n` (or combined via `set_accel_and_jerk` when acceleration also changes on the same move).
   - **Shared `m_last_jerk`:** canonical uses one `m_last_jerk` state variable for both print and travel jerk — mirror that (NOT separate print/travel dedup!).
5. **First-layer junction deviation (`GCode::process_layer`):**
   - Once on the first emitted layer (`layer.global_layer_index == 0`), call packet 27's single-owner `GcodeFlavor::set_junction_deviation(default_junction_deviation, max_jd)` where `max_jd` is `machine_max_junction_deviation.normal` (or `0.0` if unset — canonical returns empty string when `m_max_junction_deviation <= 0`). Emits `M205 J{:.3}\n` on `Marlin2` only.
   - Note divergence from legacy draft packet 38 AC-6: when `machine_max_junction_deviation` is unset (`0`), canonical `GCodeWriter::set_junction_deviation` emits **nothing** — tests checking AC-6 must configure `machine_max_junction_deviation` (e.g. `0.3` or `0.05`).

## Acceptance criteria

- **AC-1. Default byte-identity:** with default config (`default_jerk = 0.0`, `default_junction_deviation = 0.0`), emitted G-code on a mixed-role fixture is byte-identical to pre-packet output (zero `M205`/`M207`/`M566`/`SET_VELOCITY_LIMIT` lines).
- **AC-2. Role precedence & canonical 7-role `is_infill`:** with `default_jerk = 8` and distinct values per role, layer-0 print emits `initial_layer_jerk`, layer-1+ matches `OuterWall` → outer, `InnerWall`/`ThinWall` → inner, `TopSolidInfill` → top (or falls to `infill_jerk` if `top_surface_jerk = 0`), `BridgeInfill`/`InternalBridgeInfill`/`SparseInfill`/`InternalSolidInfill`/`BottomSolidInfill`/`Ironing` → infill, and `GapFill`/support/`Skirt`/`Brim` → default.
- **AC-3. Travel jerk & `initial_layer_travel_jerk` (ticket 166):** with `default_jerk = 8`, `travel_jerk = 12`, and `initial_layer_travel_jerk = "50%"` (`expand_automatic_values` → `6.0`), layer-0 travels emit `M205 X6 Y6` and layer-1+ travels emit `M205 X12 Y12`.
- **AC-4. Per-extruder scoping (`VectorScope::Extruder`):** `extruder_config:0:outer_wall_jerk = 7` and `extruder_config:1:outer_wall_jerk = 11` (or array `[7, 11]`) emit `M205 X7 Y7` on extruder 0 and `M205 X11 Y11` on extruder 1; object-scope override is rejected by `EXTRUDER_CAPABLE_SCOPES`.
- **AC-5. Fractional formatting, `< 0.01` threshold, clamping, & flavor matrix:** `jerk = 9.5` emits `M205 X9.5 Y9.5` (not `10`); `jerk = 0.005` emits nothing; `jerk = 15.0` with `machine_max_jerk_x = 12.0, machine_max_jerk_y = 10.0` emits `M205 X12 Y10` (`Repetier` `M207 X10`, `Klipper` `SET_VELOCITY_LIMIT SQUARE_CORNER_VELOCITY=10`); shared `m_last_jerk` suppresses duplicate lines across print↔travel transitions. No `M566` is emitted here (owned by packet 27's envelope).
- **AC-6. First-layer junction deviation (single owner):** with `default_junction_deviation = 0.05` and `machine_max_junction_deviation = 0.1` on `marlin2`, layer 0 emits `M205 J0.050` (even when `default_jerk = 0`), layer 1+ emits no `J` line, `default_junction_deviation = 0.0` or unset `machine_max_junction_deviation` emits no `J` line, and non-`Marlin2` flavors emit no `J` line.
- **AC-N1. Negative control — master gate `default_jerk = 0`:** with `default_jerk = 0`, `default_junction_deviation = 0`, and all role/travel jerks non-zero, zero `M205`/`M207`/`SET_VELOCITY_LIMIT` lines appear anywhere.
- **AC-N2. Negative control — bounds & denied scopes:** any jerk `-1`, `default_junction_deviation = 0.31`, non-numeric spelling, or object-scope override is rejected with an error naming the key.

## Verification

- `cargo test -p slicer-gcode --test speed_jerk_emission_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-gcode --test gcode_flavor_dialect_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-config --test automatic_value_expansion_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-config --test scope_eligibility_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-config --test registry_census_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-runtime --test unit host_runtime_keys_match_constants 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-ir --lib omit_from_config_block_is_marked_on_exactly_the_five_keys 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo xtask gen-config-docs --check && cargo xtask check-literals && cargo xtask check-test-quality && cargo xtask check-fmt`
- `cargo clippy --workspace --all-targets -- -D warnings`
- Closure gate: `cargo xtask build-guests --check` (exit 0) and `cargo xtask test --summary --workspace` (delegated, returning `FACT pass/fail`).

## Rule 8 live differential plan (executed at `/swarm` closure)

Using installed `C:\Program Files\OrcaSlicer\orca-slicer.exe` and `target/orca-vendor` presets, slice a synthetic 20 mm box (≥2 layers, with outer/inner/top/bottom/sparse/internal-solid roles) on:

1. Default (`default_jerk=0`, `default_junction_deviation=0`) under `marlin2` — confirm zero per-move jerk lines.
2. `default_jerk=8`, `outer_wall_jerk=7`, `inner_wall_jerk=9`, `top_surface_jerk=6`, `infill_jerk=10`, `initial_layer_jerk=5`, `travel_jerk=12`, `initial_layer_travel_jerk=50%` — confirm exact `M205 X Y` sequence including `BottomSolidInfill` using `10` and layer-0 travel using `6`.
3. `default_jerk=8`, `outer_wall_jerk=9.5` — confirm fractional `M205 X9.5 Y9.5`.
4. `gcode_flavor=marlin2`, `default_jerk=0`, `default_junction_deviation=0.05`, `machine_max_junction_deviation=0.1` — confirm `M205 J0.050` on layer 0 only.
5. `gcode_flavor=klipper`, `default_jerk=8`, `default_acceleration=500` — confirm combined `SET_VELOCITY_LIMIT` command via `set_accel_and_jerk`.
6. Multi-extruder (`extruder_config:1:outer_wall_jerk=11` / array `[7, 11]`) — confirm per-extruder switch.

Record exact CLI command, installed version, oracle commit, and per-case table in the closure record. Do **not** commit Orca output or goldens.

## Doc impact

- `docs/config/host-keys.toml` — `[host_runtime]` rows for all 9 keys.
- `docs/15_config_keys_reference.md` — regenerated via `cargo xtask gen-config-docs`.
- `docs/DEVIATION_LOG.md` — record deviations (reject-the-slice vs warn-only, remaining travel-jerk non-borrows pointing to Rule 9 ticket IDs) using a re-derived `DEV-###` ID.
- `docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md` & `05-asset-packet-list.md` — update P59 + `initial_layer_travel_jerk` status at closure.
