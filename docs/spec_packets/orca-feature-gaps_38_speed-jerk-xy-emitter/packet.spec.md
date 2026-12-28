---
packet: orca-feature-gaps_38_speed-jerk-xy-emitter
status: implemented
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

## Closure record — Rule 8 live differential

- **Port:** `pnp_cli 0.1.0` (`target/debug/pnp_cli.exe`), modules from
  `modules/core-modules`, `--no-default-module-paths --no-progress-events`,
  config JSON snake_case keys. Port config supplied the effective X1C machine
  preset limits (`machine_max_acceleration_x/y = 20000`, `z = 500`, `e = 5000`,
  `extruding = 20000`, `retracting = 5000`, `travel = 9000`,
  `machine_max_speed_x/y = 500`, `z = 20`, `e = 30`,
  `machine_max_jerk_x/y = 9`, `z = 3`, `e = 2.5`,
  `machine_max_junction_deviation = 0.01`) plus the per-case overrides. Cases
  2-3 raised `machine_max_jerk_x/y` to `20` on both engines so the 10 / 12 jerk
  values are not clamped by the X1C preset's `9`.
- **Oracle:** `C:\Program Files\OrcaSlicer\orca-slicer.exe`, installed version
  header `; generated by OrcaSlicer 2.5.1 on 2026-12-28`; presets from
  `target/orca-vendor/BBL` (`machine/Bambu Lab X1 Carbon 0.4 nozzle.json`,
  `machine/Bambu Lab H2D 0.4 nozzle.json`, `process/0.20mm Standard @BBL X1C.json`,
  `process/0.20mm Standard @BBL H2D.json`,
  `filament/Bambu PLA Basic @BBL X1C.json`,
  `filament/Bambu PLA Basic @BBL H2D.json`). Documented reference tree commit
  `3e1daccd7c567a0a3d2b5721841d30845f21307e`.
  Orca CLI overrides used dash keys (`--gcode-flavor`, `--default-jerk`,
  `--outer-wall-jerk`, `--inner-wall-jerk`, `--top-surface-jerk`,
  `--infill-jerk`, `--initial-layer-jerk`, `--travel-jerk`,
  `--initial-layer-travel-jerk "50%"`, `--default-junction-deviation`,
  `--machine-max-junction-deviation`, `--default-acceleration`,
  `--machine-max-jerk-x/y`, `--filament-map`, `--filament-map-mode Manual`).
- **Model:** `resources/20mm_cube.obj` (20 mm cube, 100 layers at 0.2 mm) for
  cases 1-5; a project-settings-stripped copy of `resources/cube_4color.3mf`
  (`cube_4color_noproj.3mf`, uncommitted) on the dual-nozzle H2D preset with
  four filaments for the multi-extruder case 6.
- **Artifacts (not committed):**
  `C:\Users\agpen\AppData\Local\Temp\opencode\orca-38\run_matrix38.py`,
  `summary38.json`, `probe_*`, and per-case `matrix/orca_<case>/plate_1.gcode`
  / `matrix/pnp_<case>/out.gcode`.
- **Orca command shape:** `orca-slicer.exe --slice 0 --load-settings
  "<machine>;<process>" --load-filaments "<filament>" --logfile <log>
  --outputdir <dir> [per-case overrides] <model>`.
- **Port command shape:** `pnp_cli.exe slice --model resources/20mm_cube.obj
  --config <per-case JSON> --module-dir modules/core-modules
  --no-default-module-paths --no-progress-events --output <out.gcode>`.

### Per-case table

| Case | OrcaSlicer 2.5.1 | Port `pnp_cli` | Verdict |
|---|---|---|---|
| 1 Default Marlin2 (`default_jerk=0`, `default_junction_deviation=0`) | Envelope only: `M205 X9.00 Y9.00 Z3.00 E2.50 ; sets the jerk limits, mm/sec`; `M205 J0.010`; zero per-move `M205 X/Y`, `M207`, `M566`, `SET_VELOCITY_LIMIT` | Identical 2-line output; zero per-move jerk lines | Match |
| 2 Role/travel map (`default_jerk=8`, `outer_wall_jerk=7`, `inner_wall_jerk=9`, `top_surface_jerk=6`, `infill_jerk=10`, `initial_layer_jerk=5`, `travel_jerk=12`, `initial_layer_travel_jerk=50%`, `machine_max_jerk_x/y=20`) | Layer 0 prints `X5` and layer-0 travels `X6`; layer 1+ Outer wall `X7`, Inner wall `X9`, Top surface `X6`, Sparse/Internal-solid/Internal-bridge `X10`, layer-1+ travels `X12`; Orca's extra `X8` at layer-2 start (process_layer reset), `X7` short-travel near Outer wall, and `Z3 E2.5` BBL writer suffix are present | Layer 0 prints `X5`, layer-0 IR travels `X6`; layer 1+ Outer wall `X7`, Inner wall `X9`, Top surface `X6`, Sparse/Internal-solid/Internal-bridge `X10`; BBL suffix absent (canonical non-BBL `M205 X{jx} Y{jy}`) | Match on the in-scope role→jerk map and layer-0 travel `6`; divergences explained by DEV-227 (path-start travel representation, deferred short-travel/process-layer arms, BBL suffix) |
| 2b Probe `initial_layer_jerk=0` (same role values) | `Bottom surface` blocks include `X10` from `infill_jerk` | `;TYPE:Bottom surface` emits `M205 X10 Y10` (live text check) | Match |
| 3 Fractional (`default_jerk=8`, `outer_wall_jerk=9.5`, `machine_max_jerk_x/y=20`) | `M205 X9.5 Y9.5 Z3 E2.5` emitted for Outer wall (fraction preserved) | `M205 X9.5 Y9.5` emitted for Outer wall | Match (fraction preserved; BBL suffix note as case 2) |
| 4 First-layer junction deviation (`marlin2`, `default_jerk=0`, `default_junction_deviation=0.05`, `machine_max_junction_deviation=0.1`) | `M205 J0.100` at envelope head (machine max) and `M205 J0.050` once on layer 0; no `J` line on layer 1+ | Identical three-line jerk/J output (`M205 X9.00...`, `M205 J0.100`, `M205 J0.050`); no `J` on layer 1+ | Match |
| 5 Klipper (`gcode_flavor=klipper`, `default_jerk=8`, `default_acceleration=500`) | `SET_VELOCITY_LIMIT ACCEL=500 ACCEL_TO_DECEL=250 SQUARE_CORNER_VELOCITY=9` combined commands plus `MINIMUM_CRUISE_RATIO=0.5` from the preset; jerk clamped to X1C `machine_max_jerk_x/y=9` | `SET_VELOCITY_LIMIT SQUARE_CORNER_VELOCITY=9` (jerk-only via the shared `set_accel_and_jerk` helper; all jerk values clamp to 9, dedup emits once) | Jerk half matches; `ACCEL=`/`ACCEL_TO_DECEL=` half is packet 35's acceleration emitter (not landed on this branch) — DEV-227 |
| 6 Multi-extruder (`cube_4color_noproj.3mf`, H2D dual-nozzle, 4 filaments, `filament_map=1,2,1,2` Manual, `outer_wall_jerk=[7,11]`; Orca CLI seven-variant `7,7,7,11,11,11,11`; `default_jerk=8`, `initial_layer_jerk=8`, `inner_wall_jerk=9`) | Per-tool Outer wall print jerk: T0/T2 (extruder 0) `X7`, T1/T3 (extruder 1) `X11` (with `Z3 E2.5` suffix); `filament_map = 1,2,1,2` | Per-tool Outer wall print jerk: T0/T2 `M205 X7 Y7`, T1/T3 `M205 X11 Y11`; travel lines `X12`; tool changes T0/T1/T2/T3 present | Match on per-extruder switch (BBL suffix note as case 2) |

All in-scope jerk/JD values match the live oracle; the recorded differences
are the explained DEV-227 deviations (path-start travel representation,
deferred process-layer/short-travel arms, BBL writer suffix, and packet 35's
unlanded acceleration half on Klipper). No unrecorded Orca output or goldens
were committed.

### Gate evidence (final run on 2026-12-28, all commands exit 0)

- `cargo xtask gen-config-docs && cargo xtask gen-config-docs --check`: exit `0` (`548 module keys, 126 host keys, 32 Orca deviation(s)`).
- `cargo xtask build-guests --sync-locks && cargo xtask build-guests && cargo xtask build-guests --check`: exit `0` (`51 lockfile(s) synced, 27 root-workspace member(s) skipped; built 68 guest(s); --check fresh`).
- `cargo build --workspace`: exit `0`.
- `cargo check --workspace --all-targets`: exit `0`.
- `cargo check --target wasm32-unknown-unknown -p pnp-wasm`: exit `0` (pre-existing `slicer-wasm-host` dead-code warnings only).
- `cargo clippy --workspace --all-targets -- -D warnings`: exit `0`.
- `cargo xtask check-literals`: exit `0` (`0 violation(s) in 0 file(s) (watchlist: 243 types)`).
- `cargo xtask check-test-quality`: exit `0` (`0 finding(s) in 0 file(s) [enforce mode]`).
- `cargo xtask check-fmt`: exit `0` (`84 package(s) clean`).
- `cargo test -p slicer-gcode --test speed_jerk_emission_tdd`: `17 passed; 0 failed`.
- `cargo test -p slicer-gcode --test gcode_flavor_dialect_tdd`: `13 passed; 0 failed`.
- `cargo test -p slicer-config --test automatic_value_expansion_tdd`: `13 passed; 0 failed`.
- `cargo test -p slicer-config --test scope_eligibility_tdd`: `9 passed; 0 failed`.
- `cargo test -p slicer-config --test registry_census_tdd`: `10 passed; 0 failed`.
- `cargo test -p slicer-runtime --test unit host_runtime_keys_match_constants`: `1 passed; 0 failed`.
- `cargo test -p slicer-runtime --test unit packet38_speed_jerk_keys_match_host_runtime_declarations`: `1 passed; 0 failed`.
- `cargo test -p slicer-ir --lib omit_from_config_block_is_marked_on_the_declared_host_only_keys`: `1 passed; 0 failed` (the verification snippet's legacy name `..._exactly_the_five_keys` resolves to this test; it passes untouched).
- `cargo test -p slicer-gcode`: all 22 test binaries green (`speed_jerk_emission_tdd` included).

### Deviations from the authored plan

- **Test-roster repairs needed to run the packet's verification commands:**
  `crates/slicer-config/tests/automatic_value_expansion_tdd.rs`'s
  negative-sentinel owner census was red on master because packet 03's
  `filament_tower_interface_print_temp`, part-cooling's four `-1` fan-speed
  keys, `lateral_lattice_angle_{1,2}`, and `prime_tower_brim_width` were
  unclassified; each now has an explicit owner variant (classification rule
  unchanged). `crates/slicer-config/tests/scope_eligibility_tdd.rs`'s
  hand-maintained AC-1 roster was missing packet 27's 15 whole-print keys;
  those plus packet 38's 9 extruder-capable keys were added.
  `crates/slicer-ir/src/resolved_config.rs`'s in-crate AC-1 roster likewise
  gained packet 70's 3 whole-print + 12 tool-capable rows and packet 38's 9
  rows.
- **Generated doc refresh:** `docs/15_config_keys_reference.md` also picked up
  the pending `enable_power_loss_recovery` / `input_shaping_type` type
  rendering correction (`string`, matching `docs/config/host-keys.toml` and
  `HostRuntimeKey::field_type`), because the generated block was stale at
  HEAD.
- **Packet 35 preconditions:** `HostKeyMeta::base_key` (`crates/slicer-ir/src/resolved_config.rs`),
  its forwarding in `declaration_from_host_parts` (`crates/slicer-config/src/lib.rs`),
  and `GcodeFlavor::set_accel_and_jerk` (`crates/slicer-gcode/src/flavor.rs`)
  were added here because packet 35 is not yet on master; `set_accel_and_jerk`
  follows packet 35's authored signature and is shared for its later
  acceleration emitter.
- **Generated doc base-key column:** `xtask/src/gen_config_docs.rs`'s
  `host_table_rows` now forwards a host row's `base_key` so
  `initial_layer_travel_jerk`'s `base travel_jerk` renders in doc 15.

### Rule 9 deferral candidates (unnumbered — coordinator assigns IDs)

1. Short-travel `outer_wall_jerk` override in `GCode::travel_to`
   (`travel.length() < scale_(retraction_minimum_travel)` near
   `ExternalPerimeter` / `OverhangPerimeter`).
2. `GCode::_do_export` calibration-PA-line `outer_wall_jerk` arm.
3. `Print::validate` jerk warnings (`== 1` artifact warning, machine-max
   exceedance list, Marlin+JD `ignore_jerk_validation` skip; the port rejects
   out-of-range values at resolution per ticket 113).
4. Newly observed: `GCode::process_layer` first-layer pre-jerk
   (`initial_layer_jerk`) and second-layer `default_jerk` reset arms.
5. Newly observed: PnP IR path-start travel representation (`_extrude`'s
   `travel_to(first_point, role)` emitted as an intra-entity zero-E `Move`)
   and its travel-jerk/feedrate cadence alignment.
6. Newly observed: BBL `m_is_bbl_printers` `Z{m_max_jerk_z} E{m_max_jerk_e}`
   suffix on per-move `M205 X/Y` (packet 27 DEV-226 BBL-spelling analog).
