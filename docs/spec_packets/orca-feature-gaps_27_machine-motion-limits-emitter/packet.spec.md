---
packet: orca-feature-gaps_27_machine-motion-limits-emitter
status: implemented
legacy_id: 281-machine-motion-limits-emitter (P47); absorbs 267 (P18)
backlog_source: docs/specs/orca-feature-gap/issues/215-reauthor-motion-envelope-and-flow-ratios.md
---

# Machine motion-limit envelope, input shaping, and power-loss recovery

## Goal

Port canonical `GCode::print_machine_envelope` (`GCode.cpp`), `GCodeWriter::set_input_shaping`, `GCodeWriter::set_junction_deviation`, and `GCodeWriter::enable_power_loss_recovery` (`GCodeWriter.cpp`) into `crates/slicer-gcode` as a single cohesive host-emitter implementation covering all P47 motion-limit keys, P18's remaining keys (`emit_machine_limits_to_gcode`, `enable_power_loss_recovery`), and the six input-shaping keys folded in by [ticket 167](../../specs/orca-feature-gap/issues/167-rule-on-input-shaping-divergence.md), plus minimum-rate floors in `EstimatorLimits` (`crates/slicer-gcode/src/estimator.rs`).

## Why

Legacy packets `orca-feature-gaps_19` (P18) and `orca-feature-gaps_27` (P47) carried multiple drifted and factually incorrect premises caught by ticket 158 (rows 19, 27) and re-verified against HEAD and `OrcaSlicerDocumented`:

1. **Fragmented envelope:** P18 and P47 split a single canonical function (`GCode::print_machine_envelope`) across two packets. Packet 19 is now `status: superseded` and folded here.
2. **Already-live keys misclassified:** `disable_m73` and `silent_mode` are already live in `ResolvedConfig` (`crates/slicer-ir/src/resolved_config.rs`), `silent_mode` already selects `.stealth` in `EstimatorLimits::from_config` (`crates/slicer-gcode/src/estimator.rs`), and `machine_max_acceleration_retracting` already exists in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`). Legacy packet 27's AC-N2 ("zero occurrences of `silent_mode`") was false.
3. **Frozen `RegionMapIR` layout (drift S8):** both drafts proposed adding typed `ResolvedConfig` fields via `declare_resolved_config!`, which mutates the frozen `RegionMapIR` Postcard layout. All new keys live in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`) with typed accessors, leaving `omit_from_config_block: false` (so `omit_from_config_block_is_marked_on_exactly_the_five_keys` stays green and untouched).
4. **Retired bounds seam (drift S3) and stale module defaults (drift S9):** legacy packet 19 targeted `ConfigBoundsIndex` and declared host keys inside `machine-gcode-emit.toml` (triggering `RegistryWarning::ModuleDefaultForHostKey`). Production validates via `assemble_registry` → `resolve_scope_stack` → `validate_extension` (`crates/slicer-config/src/resolution.rs`), and host keys are owned solely by `crates/slicer-ir/src/resolved_config.rs`.
5. **Canonical emission bugs in legacy drafts:**
   - **RRF jerk command:** canonical emits `M566 X%.2lf Y%.2lf Z%.2lf E%.2lf ; sets the jerk limits, mm/min` (multiplied by `60`) for `RepRapFirmware` — legacy drafts omitted `M566`.
   - **RRF vs legacy Marlin `M204`:** canonical emits `M204 P%d T%d` (no `R`) for `RepRapFirmware`, `M204 P%d R%d T%d` (`travel_acc = extruding`) for `Marlin` legacy, and `M204 P%d R%d T%d` (separate travel) for `Marlin2`.
   - **Junction deviation formatting & clamping:** `GcodeFlavor::set_junction_deviation` (`crates/slicer-gcode/src/flavor.rs`) currently emits `M205 J{}` without clamping; canonical emits `M205 J%.3f` clamped to `m_max_junction_deviation`, only when `Marlin2 && max_jd > 0 && jd > 0`. This helper is the **single owner** reused by packet 38 (`default_junction_deviation`).
   - **Inverted minimum-rate AC:** legacy packet 27 AC-4 claimed `machine_min_extruding_rate = 50` slows a 100 mm/s move down to 50 mm/s. A *minimum* rate is a floor: it raises a 20 mm/s move up to 50 mm/s (strictly *smaller* total time).
6. **Input shaping ruling ([ticket 167](../../specs/orca-feature-gap/issues/167-rule-on-input-shaping-divergence.md)):** legacy draft `DIV-267-4` is retired (no `DEVIATION_LOG.md` row); all six scalar-global `input_shaping_*` keys + `GCodeWriter::set_input_shaping` are folded in.
7. **Multi-extruder & IMEX delta (ticket 159, `a72bf524`):** canonical `MAX_LIMIT(OPT)` iterates over used physical extruders (`extruder_configs` from ADR-0075 / packet 54, plus active IMEX physical heads via `ImexPlan`, `crates/slicer-ir/src/imex.rs`) and takes the max of `.normal`.
8. **Quality drift (S2, S5, S6, S7):** legacy drafts reserved collided `DEV-###` IDs, lacked a Rule 8 live differential plan, used `| grep -E '^test result'` false-green commands, and included source-grep ACs.

## Scope

- **In:**
  - Register 15 new keys in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`) and wire 1 existing key (`machine_max_acceleration_retracting`, already in `HOST_RUNTIME_KEYS`) — 16 keys driven by this packet, **zero** new typed `ResolvedConfig` fields, **zero** `ORCA_CONFIG_PADDING` twins (verified by `rg`), `omit_from_config_block: false` on every row:
    - Envelope & PLR (2): `emit_machine_limits_to_gcode`, `enable_power_loss_recovery`.
    - Input shaping (6, ticket 167): `input_shaping_emit`, `input_shaping_type`, `input_shaping_freq_x`, `input_shaping_freq_y`, `input_shaping_damp_x`, `input_shaping_damp_y`.
    - P47 machine limits (7 new + 1 existing `machine_max_acceleration_retracting`): `machine_max_acceleration_x`, `machine_max_acceleration_y`, `machine_max_acceleration_z`, `machine_max_acceleration_e`, `machine_max_junction_deviation`, `machine_min_extruding_rate`, `machine_min_travel_rate`. (`disable_m73` and `silent_mode` are already live — zero work.)
  - Typed accessors on `ResolvedConfig` (`crates/slicer-ir/src/resolved_config.rs`) reusing `extract_machine_limit_pair` for the `MachineLimitPair` keys and validating per-element bounds (`min >= 0.0`, and `<= 0.3` for `machine_max_junction_deviation`).
  - Single-owner `GcodeFlavor` helpers (`crates/slicer-gcode/src/flavor.rs`):
    - Update `set_junction_deviation(&self, jd: f32, max_jd: f32) -> Option<String>` to emit `M205 J{:.3}\n` clamped to `max_jd`, gated on `Marlin2 && max_jd > 0.0 && jd > 0.0`.
    - Add `set_input_shaping(&self, axis: char, damp: f32, freq: f32, shaper_type: &str) -> Result<Option<String>, String>` matching `GCodeWriter::set_input_shaping` (`GCodeWriter.cpp`), including the `Klipper` `SET_INPUT_SHAPER` arm for helper completeness.
    - Add `enable_power_loss_recovery(&self, mode: PowerLossRecoveryMode) -> Option<String>` matching `GCodeWriter::enable_power_loss_recovery` (`GCodeWriter.cpp`): `Marlin2` only (`M413 S1` / `M413 S0`).
  - Wire `extruder_configs: BTreeMap<u32, ResolvedConfig>` onto `DefaultGCodeEmitter` (`crates/slicer-gcode/src/emit.rs`, `with_extruder_configs`) from `per_extruder_configs_map` (`crates/slicer-runtime/src/run.rs`, landed by packet 54 / ADR-0075).
  - Emit canonical `GCode::print_machine_envelope` (`GCode.cpp`) in `DefaultGCodeEmitter::emit_from_reconciled_layers` (`crates/slicer-gcode/src/emit.rs`) with `MAX_LIMIT` over active physical extruders (including IMEX secondary physical heads when `imex_plan.active`). Envelope reads `.normal`; `EstimatorLimits::from_config` uses `.select(silent)`.
  - Emit `enable_power_loss_recovery` at the start of the second emitted layer (`"enable"` → `M413 S1`, `"disable"` → `M413 S0`) and end of print (`"enable"` → `M413 S0`), matching `GCode::process_layer` and `GCode::_do_export` (`GCode.cpp`).
  - Add `min_extruding_rate: f32` and `min_travel_rate: f32` to `EstimatorLimits` (`crates/slicer-gcode/src/estimator.rs`) and apply them as speed *floors* in `collect_segments` when `> 0.0`.
  - Add `[host_runtime]` rows to `docs/config/host-keys.toml`, update `host_runtime_keys_match_constants` (`crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs`), update `crates/slicer-config/tests/registry_census_tdd.rs`, and regenerate `docs/15_config_keys_reference.md` via `cargo xtask gen-config-docs`.
- **Out (Rule 9 deferrals — drafts provided in ticket 215 close record / coordinator reply):**
  - Bambu `M1003` power-loss recovery variant (`GcodeFlavor` has no Bambu variant).
  - Klipper calibration-tower callers of `GCodeWriter::set_input_shaping` (`GCode.cpp`).
  - Per-extruder `vector_scope = "extruder"` migration of `machine_max_*` (canonical stores stride-2 pairs across extruders in `printer_options_with_variant_2`; `extruder_configs` already handles per-extruder overrides when authored via `extruder_config:<e>:<key>`!).
  - `ORCA_CONFIG_PADDING` edits (`crates/slicer-gcode/src/serialize.rs`): zero padding twins exist for any key in this packet (verified by `rg`).

## Depends on

- **Satisfied:** `orca-feature-gaps_54_two-tier-extruder-and-tool-config-model` (`status: implemented`), which provides `per_extruder_configs_map` (`crates/slicer-runtime/src/run.rs`), `ConfigScope::Extruder(u32)`, and `VectorScope`.
- **Satisfied:** `ticket 167` (`status: resolved`, folds the six `input_shaping_*` keys in).
- **Hard blockers:** none.
- **Unblocks:** `orca-feature-gaps_35_speed-acceleration-emitter` and `orca-feature-gaps_38_speed-jerk-xy-emitter` (stream position after the envelope; `_38` reuses `GcodeFlavor::set_junction_deviation` and both reuse `with_extruder_configs`).

## Design notes

### Per-key parity table (Authoring Rules 1 and 5 — zero declaration-only keys)

All 15 new keys are `HOST_RUNTIME_KEYS` rows (`crates/slicer-ir/src/resolved_config.rs`), `omit_from_config_block: false`, zero `ORCA_CONFIG_PADDING` twins. `machine_max_acceleration_retracting` is already declared in `HOST_RUNTIME_KEYS` and wired here.

| Key | Canonical oracle (`PrintConfig.cpp` / `GCode.cpp` / `GCodeWriter.cpp`) | Canonical type / default / bounds | In-tree carrier (`HOST_RUNTIME_KEYS`) | Disposition |
|---|---|---|---|---|
| `emit_machine_limits_to_gcode` | `PrintConfigDef::init_fff_params`; `GCode::print_machine_envelope` outer gate | `coBool`, `true` | `bool`, `SCOPE_PRINTER`, `default: Some("true")`, `WHOLE_PRINT_ONLY_SCOPES`, `VectorScope::None` | **New, wired** |
| `enable_power_loss_recovery` | `PrintConfigDef::init_fff_params` (+ `handle_legacy` `"1"/"true"→"enable"`, `"0"/"false"→"disable"`); `GCode::process_layer` / `_do_export`; `GCodeWriter::enable_power_loss_recovery` | `coEnum`, `"printer_configuration"` (`printer_configuration \| enable \| disable`) | `string` (`wire_type: Some("enum")`), `SCOPE_PRINTER`, `default: Some("printer_configuration")`, `WHOLE_PRINT_ONLY_SCOPES`, `VectorScope::None` | **New, wired** |
| `input_shaping_emit` | `PrintConfigDef::init_fff_params`; `GCode::print_machine_envelope` inner gate | `coBool`, `false` | `bool`, `SCOPE_PRINTER`, `default: Some("false")`, `WHOLE_PRINT_ONLY_SCOPES`, `VectorScope::None` | **New, wired** (ticket 167) |
| `input_shaping_type` | `PrintConfigDef::init_fff_params`; `GCodeWriter::set_input_shaping` | `coEnum`, `"Default"` (`Default \| MZV \| ZV \| ZVD \| ZVDD \| ZVDDD \| EI \| EI2 \| 2HUMP_EI \| EI3 \| 3HUMP_EI \| DAA \| Disable`) | `string` (`wire_type: Some("enum")`), `SCOPE_PRINTER`, `default: Some("Default")`, `WHOLE_PRINT_ONLY_SCOPES`, `VectorScope::None` | **New, wired** (ticket 167) |
| `input_shaping_freq_x` | `PrintConfigDef::init_fff_params`; `GCodeWriter::set_input_shaping('X', ...)` | `coFloat`, `0.0`, `min: 0`, `max: 1000` | `float`, `SCOPE_PRINTER`, `default: Some("0.0")`, `min: Some(0.0)`, `max: Some(1000.0)`, `WHOLE_PRINT_ONLY_SCOPES`, `VectorScope::None` | **New, wired** (ticket 167) |
| `input_shaping_freq_y` | `PrintConfigDef::init_fff_params`; `GCodeWriter::set_input_shaping('Y', ...)` | `coFloat`, `0.0`, `min: 0`, `max: 1000` | `float`, `SCOPE_PRINTER`, `default: Some("0.0")`, `min: Some(0.0)`, `max: Some(1000.0)`, `WHOLE_PRINT_ONLY_SCOPES`, `VectorScope::None` | **New, wired** (ticket 167) |
| `input_shaping_damp_x` | `PrintConfigDef::init_fff_params`; `GCodeWriter::set_input_shaping('X', ...)` | `coFloat`, `0.1`, `min: 0`, `max: 1` | `float`, `SCOPE_PRINTER`, `default: Some("0.1")`, `min: Some(0.0)`, `max: Some(1.0)`, `WHOLE_PRINT_ONLY_SCOPES`, `VectorScope::None` | **New, wired** (ticket 167) |
| `input_shaping_damp_y` | `PrintConfigDef::init_fff_params`; `GCodeWriter::set_input_shaping('Y', ...)` | `coFloat`, `0.1`, `min: 0`, `max: 1` | `float`, `SCOPE_PRINTER`, `default: Some("0.1")`, `min: Some(0.0)`, `max: Some(1.0)`, `WHOLE_PRINT_ONLY_SCOPES`, `VectorScope::None` | **New, wired** (ticket 167) |
| `machine_max_acceleration_x` | `PrintConfigDef::init_fff_params`; `GCode::print_machine_envelope` (`M201 X`) | `coFloats`, `{1000, 1000}`, `min: 0`, `printer_options_with_variant_2` | `float-list`, `SCOPE_PRINTER`, `default: None`, `WHOLE_PRINT_ONLY_SCOPES`, `VectorScope::None` (parsed via `extract_machine_limit_pair`, element `>= 0`) | **New, wired** |
| `machine_max_acceleration_y` | same (`M201 Y`) | `coFloats`, `{1000, 1000}`, `min: 0`, `printer_options_with_variant_2` | same | **New, wired** |
| `machine_max_acceleration_z` | same (`M201 Z`) | `coFloats`, `{500, 200}`, `min: 0`, `printer_options_with_variant_2` | same | **New, wired** |
| `machine_max_acceleration_e` | same (`M201 E`) | `coFloats`, `{5000, 5000}`, `min: 0`, `printer_options_with_variant_2` | same | **New, wired** |
| `machine_max_acceleration_retracting` | same (`M204 R`) | `coFloats`, `{1500, 1250}`, `min: 0`, `printer_options_with_variant_2` | **Already in `HOST_RUNTIME_KEYS`** (`float-list`, `SCOPE_PRINTER`, `default: None`); add element `>= 0` check via accessor | **Existing, wired** |
| `machine_max_junction_deviation` | `PrintConfigDef::init_fff_params`; `GCode::print_machine_envelope` → `GCodeWriter::set_junction_deviation` | `coFloats`, `{0.01}`, `min: 0`, `max: 0.3`, `printer_options_with_variant_2` | `float-list`, `SCOPE_PRINTER`, `default: None`, `WHOLE_PRINT_ONLY_SCOPES`, `VectorScope::None` (element `0.0..=0.3`) | **New, wired** |
| `machine_min_extruding_rate` | `PrintConfigDef::init_fff_params` (M205 S); `EstimatorLimits` floor | `coFloats`, `{0, 0}`, `min: 0` | `float-list`, `SCOPE_PRINTER`, `default: None`, `WHOLE_PRINT_ONLY_SCOPES`, `VectorScope::None` (element `>= 0`) | **New, wired** |
| `machine_min_travel_rate` | `PrintConfigDef::init_fff_params` (M205 T); `EstimatorLimits` floor | `coFloats`, `{0, 0}`, `min: 0` | `float-list`, `SCOPE_PRINTER`, `default: None`, `WHOLE_PRINT_ONLY_SCOPES`, `VectorScope::None` (element `>= 0`) | **New, wired** |

Already-live siblings (no schema changes): `machine_max_acceleration_extruding`, `machine_max_acceleration_travel`, `machine_max_speed_x/y/z/e`, `machine_max_jerk_x/y/z/e` (all `Option<MachineLimitPair>` on `ResolvedConfig`, default `None`), plus `silent_mode` and `disable_m73`.

### Exact canonical arithmetic & flavor rules

Read from `OrcaSlicerDocumented/src/libslic3r/GCode.cpp::GCode::print_machine_envelope`, `GCode.cpp::GCode::process_layer`, `GCode.cpp::GCode::_do_export`, `GCodeWriter.cpp::GCodeWriter::set_junction_deviation`, `GCodeWriter.cpp::GCodeWriter::set_input_shaping`, and `GCodeWriter.cpp::GCodeWriter::enable_power_loss_recovery`:

1. **Outer envelope gate:**
   - `emit_machine_limits_to_gcode && matches!(flavor, GcodeFlavor::Marlin | GcodeFlavor::Marlin2 | GcodeFlavor::RepRapFirmware)`.
   - `Klipper` and `Repetier` never enter `print_machine_envelope`.
2. **Used physical extruders & `MAX_LIMIT` (including IMEX `a72bf524`):**
   - Collect physical extruder IDs used by the print:
     - When `imex_plan.active`, include all active physical head IDs (`imex_plan` primary + secondary carriages' physical IDs from `ImexPlan`, `crates/slicer-ir/src/imex.rs`).
     - Otherwise collect `extruder_for_tool(entity.tool_index)` across emitted entities (defaulting to `{0}` when empty).
   - For each `machine_max_*` limit, take the maximum of `pair.normal` across `extruder_configs.get(&e)` (falling back to `self.resolved_config` when an extruder has no override). `pair.stealth` is **never** read by `print_machine_envelope` — only by `EstimatorLimits::from_config` via `pair.select(silent_mode)`.
   - **Absent-pair behavior (recorded divergence):** because existing `ResolvedConfig::machine_max_*` fields default to `None` (no preset seeding), each envelope line (`M201`, `M203`, `M204`, `M205`/`M566`, `M205 J`) is emitted **only when all axes required for that line are `Some`**, keeping `ResolvedConfig::default()` byte-identical to pre-packet output. Canonical OrcaSlicer always has printer preset defaults populated, so live-differential cases always supply the full `machine_max_*` set.
3. **Exact line formats & rounding (order is canonical):**
   - `factor = if matches!(flavor, GcodeFlavor::RepRapFirmware) { 60.0 } else { 1.0 }`.
   - `M201`: `M201 X{x} Y{y} Z{z} E{e}` with `(val + 0.5) as i64` (matching canonical `int(val + 0.5)` for non-negative `val`).
   - `M203`: `M203 X{x} Y{y} Z{z} E{e}` with `(val * factor + 0.5) as i64`.
   - `M204`:
     - `travel_acc = if matches!(flavor, GcodeFlavor::Marlin) { extruding } else { travel }`.
     - `RepRapFirmware`: `M204 P{ext} T{trav} ; sets acceleration (P, T), mm/sec^2` (no `R`).
     - `Marlin2`: `M204 P{ext} R{ret} T{trav} ; sets acceleration (P, T) and retract acceleration (R), mm/sec^2`.
     - `Marlin`: `M204 P{ext} R{ret} T{trav}`.
   - `M205` / `M566`:
     - `RepRapFirmware`: `M566 X{x:.2} Y{y:.2} Z{z:.2} E{e:.2} ; sets the jerk limits, mm/min` (multiplied by `60.0`).
     - `Marlin` / `Marlin2`: `M205 X{x:.2} Y{y:.2} Z{z:.2} E{e:.2} ; sets the jerk limits, mm/sec`.
   - `M205 J` (via single-owner `GcodeFlavor::set_junction_deviation(max_jd, max_jd)`):
     - Only `Marlin2 && max_jd > 0.0 && jd > 0.0`: `M205 J{clamped:.3}` (note 3 decimal places).
   - `M593` (inner gate `input_shaping_emit && flavor != GcodeFlavor::Marlin`):
     - When `input_shaping_type == "Disable"`, force `axis = 'A', freq = 0.0, damp = 0.0, shaper_type = "Default"` (Marlin2 emits `M593 F0.00 D0.00`, RRF emits `M593 F0.00 S0.00`; skip Y call).
     - Otherwise call `set_input_shaping('X', damp_x, freq_x, type_str)`; if `flavor != RepRapFirmware`, also call `set_input_shaping('Y', damp_y, freq_y, "")`.
     - Format per flavor (`GCodeWriter::set_input_shaping`):
       - `Marlin2`: `M593 [X|Y] [F{freq:.2}] [D{damp:.3}]` (omit `F` if `freq == 0 && !disable`; omit `D` if `damp == 0 && !disable`; skip line if both omitted).
       - `RepRapFirmware`: `M593 [P"{type}"] [F{freq:.2}] [S{damp:.3}]` (omit `P` when empty, `"Default"`, or `"DAA"`).
       - `Klipper` (helper completeness only; unreachable from `print_machine_envelope`): `SET_INPUT_SHAPER [SHAPER_TYPE={type}] [SHAPER_FREQ_{X|Y}={freq:.2}] [DAMPING_RATIO_{X|Y}={damp:.3}]` (or both axes on `'A'`).
     - Invalid input (`freq < 0`, `damp < 0 || damp > 1`, invalid axis) returns `Err`, never silently ignored.
4. **Stream placement & IMEX:**
   - Envelope `Raw` commands are pushed in `DefaultGCodeEmitter::emit_from_reconciled_layers` (`crates/slicer-gcode/src/emit.rs`) right after `ExtrusionMode` and before `pressure_advance_command_for_tool` / layers (matching `machine_start_gcode_precedes_m73_and_extrusion_mode` in `modules/core-modules/machine-gcode-emit/tests/machine_gcode_emit_tdd.rs` so `machine-gcode-emit` still prepends `machine_start_gcode` ahead of everything). `imex::apply_imex_to_gcode` (`crates/slicer-ir/src/imex.rs`) runs after emission and must **not** duplicate envelope lines.
5. **Power-loss recovery (`GCode::process_layer`, `GCode::_do_export`, `GCodeWriter::enable_power_loss_recovery`):**
   - `GcodeFlavor::Marlin2` only (`"enable"` → `M413 S1`, `"disable"` → `M413 S0`, `"printer_configuration"` → nothing). All other flavors emit nothing (Bambu `M1003` deferred — Rule 9).
   - Placement: start of the **second** emitted layer (matching `!first_layer && !m_second_layer_things_done`), plus `M413 S0` after the last emitted layer when mode is `"enable"`. Track `second_layer_done: bool` in `EmitState` (print-wide so by-object multi-instance prints emit PLR once, not once per object — or match canonical per-object `process_layer`; note this explicitly when verifying by-object).
6. **Minimum-rate floors (`EstimatorLimits`, `crates/slicer-gcode/src/estimator.rs`):**
   - Add `pub min_extruding_rate: f32` and `pub min_travel_rate: f32` (default `0.0`), populated via `pair.select(silent)` (fallback `0.0`).
   - In `collect_segments`: for non-travel XY/Z moves, if `min_extruding_rate > 0.0`, clamp `v = v.max(min_extruding_rate as f64)` *before* `.min(cap)`. For travel moves, apply `min_travel_rate` identically. Wait: if `min_rate == 0.0`, behavior is identical to today.

## Acceptance criteria

- **AC-1. Machine envelope canonical order and flavor matrix (`M201`/`M203`/`M204`/`M205`/`M566`/`M205 J`):** with `emit_machine_limits_to_gcode = true` and all `machine_max_*` keys configured (e.g., accel X/Y/Z/E `1000/1000/500/5000`, extruding/retracting/travel `1500/1200/800`, speed X/Y/Z/E `500/500/12/120`, jerk X/Y/Z/E `10/10/0.2/2.5`, JD `0.05`):
  - `marlin2` emits `M201 X1000 Y1000 Z500 E5000`, `M203 X500 Y500 Z12 E120`, `M204 P1500 R1200 T800 ; sets acceleration (P, T) and retract acceleration (R), mm/sec^2`, `M205 X10.00 Y10.00 Z0.20 E2.50 ; sets the jerk limits, mm/sec`, `M205 J0.050` in that exact order.
  - `marlin` emits `M204 P1500 R1200 T1500` (travel falls back to extruding) and **no** `M205 J`.
  - `reprapfirmware` emits `M201` unscaled, `M203` ×60 (`X30000 Y30000 Z720 E7200`), `M204 P1500 T800 ; sets acceleration (P, T), mm/sec^2` (no `R`), `M566 X600.00 Y600.00 Z12.00 E150.00 ; sets the jerk limits, mm/min`, and **no** `M205 J`.
  - `klipper`, `repetier`, or `emit_machine_limits_to_gcode = false` emit **zero** envelope lines.
- **AC-2. Normal vs stealth split (ticket 117):** given `machine_max_acceleration_extruding = [1500, 600]` and `silent_mode = true`, the emitted envelope reads `M204 P1500 ...` (normal variant), while `EstimatorLimits::from_config` selects `600.0` (stealth variant).
- **AC-3. Multi-extruder `MAX_LIMIT` and IMEX envelope:** given two active physical extruders with `extruder_config:0:machine_max_speed_x = 300` and `extruder_config:1:machine_max_speed_x = 500`, the envelope emits `M203 X500` (max across used extruders). With `imex_plan.active` and two heads, the envelope appears once (not duplicated by `apply_imex_to_gcode`).
- **AC-4. Input shaping (ticket 167, Rule 6):**
  - Default `input_shaping_emit = false` leaves emitted G-code byte-identical.
  - `marlin2`, `input_shaping_emit = true`, `type = "MZV"`, `freq_x = 45.5`, `freq_y = 38.2`, `damp_x = 0.1`, `damp_y = 0.15` emits `M593 X F45.50 D0.100` then `M593 Y F38.20 D0.150`.
  - `reprapfirmware`, `type = "ZV"`, `freq_x = 40.0`, `damp_x = 0.1` emits a single `M593 P"ZV" F40.00 S0.100` (skips Y); `type = "Default"` or `"DAA"` omits `P`.
  - `type = "Disable"` emits `M593 F0.00 D0.00` (Marlin2) or `M593 F0.00 S0.00` (RRF) with no Y line.
  - `marlin` (legacy) or `emit_machine_limits_to_gcode = false` emits zero `M593` lines even when `input_shaping_emit = true`.
- **AC-5. `GcodeFlavor::set_junction_deviation` single owner:** `jd = 0.05, max_jd = 0.03` on `Marlin2` emits `M205 J0.030\n` (clamped); `jd = 0.0` or `max_jd = 0.0` or non-`Marlin2` returns `None`.
- **AC-6. Power-loss recovery (`M413`):** on a 2+ layer `marlin2` fixture: `"enable"` emits `M413 S1` at start of layer 2 and `M413 S0` after final layer; `"disable"` emits only `M413 S0` at start of layer 2; `"printer_configuration"` (default) emits zero `M413` lines. On `marlin` or `klipper`, `"enable"` emits zero `M413` lines. `"1"` / `"0"` legacy spellings ingest to `"enable"` / `"disable"` (matching `PrintConfigDef::handle_legacy`).
- **AC-7. Estimator minimum-rate floors:** a 100 mm extruding move at programmed 20 mm/s estimated with `machine_min_extruding_rate = 50` runs at 50 mm/s and reports strictly smaller `total_time_s` than `= 0` (exact analytic trapezoid delta); the same holds for a travel move under `machine_min_travel_rate`.
- **AC-8. Default identity & registry hygiene:** with default `ResolvedConfig` (`machine_max_* = None`, `input_shaping_emit = false`, `enable_power_loss_recovery = "printer_configuration"`), emitted G-code on the 20 mm-box fixture is byte-identical to pre-packet output; `omit_from_config_block_is_marked_on_exactly_the_five_keys` stays green untouched; `host_runtime_keys_match_constants` and `registry_census_tdd` pass.
- **AC-N1. Negative control — out-of-range & invalid domain rejection:** `machine_max_acceleration_x = -5`, `machine_max_junction_deviation = 0.35`, `input_shaping_freq_x = 1200`, `input_shaping_damp_y = 1.5`, `input_shaping_type = "BOGUS"`, and `enable_power_loss_recovery = "bogus"` are each rejected via the production `assemble_registry` → `resolve_scope_stack` / accessor path with an error naming the key.
- **AC-N2. Negative control — zero padding twins & no `M1003`:** `ORCA_CONFIG_PADDING` canary (`crates/slicer-runtime/tests/e2e/slice_end_to_end_tdd.rs`) passes (zero shadowing of registry keys); `enable_power_loss_recovery` never emits `M1003`.

## Verification

Every test run uses PowerShell `Tee-Object` and asserts a non-zero passing test count (`docs/22_test_quality.md`, AGENTS.md §Test Discipline):

- `cargo test -p slicer-gcode --test machine_envelope_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-gcode --test gcode_flavor_dialect_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-gcode --test estimator 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-runtime --test unit host_runtime_keys_match_constants 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-config --test registry_census_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-ir --lib omit_from_config_block_is_marked_on_exactly_the_five_keys 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo xtask gen-config-docs --check`
- `cargo xtask check-literals && cargo xtask check-test-quality && cargo xtask check-fmt`
- `cargo clippy --workspace --all-targets -- -D warnings`
- Closure gate: `cargo xtask build-guests --check` (exit 0) and `cargo xtask test --summary --workspace` (delegated, returning `FACT pass/fail`).

## Rule 8 live differential plan (executed at `/swarm` closure)

Using installed `C:\Program Files\OrcaSlicer\orca-slicer.exe` and `target/orca-vendor` presets (`prepare_orca_vendor.ps1`), slice a synthetic 20 mm × 20 mm × 4 mm box (≥2 layers) comparing port vs OrcaSlicer on:

1. Default (`input_shaping_emit=0`, `enable_power_loss_recovery=printer_configuration`, `emit_machine_limits_to_gcode=1`) under `marlin2` — confirm envelope lines (`M201`, `M203`, `M204 P R T`, `M205`, `M205 J`) match byte-for-format and zero `M593`/`M413`.
2. `gcode_flavor=marlin` — confirm `M204 T` equals `P`, zero `M205 J`, zero `M593`, zero `M413`.
3. `gcode_flavor=reprapfirmware` — confirm `M203` ×60, `M204 P T` (no `R`), `M566` ×60, single-line `M593 P"ZV" F40.00 S0.100` (no Y).
4. `gcode_flavor=marlin2`, `input_shaping_emit=1`, `input_shaping_type=MZV`, `freq_x=45.5`, `freq_y=38.2`, `damp_x=0.1`, `damp_y=0.15` — confirm X then Y `M593`.
5. `gcode_flavor=marlin2`, `input_shaping_emit=1`, `input_shaping_type=Disable` — confirm `M593 F0.00 D0.00` (no axis, no Y).
6. `emit_machine_limits_to_gcode=0` with `input_shaping_emit=1` — confirm zero envelope and zero `M593`.
7. `gcode_flavor=marlin2`, `enable_power_loss_recovery=enable` vs `disable` — confirm `M413 S1` + end `M413 S0` vs layer-2 `M413 S0` only.

Record exact CLI command, installed version, oracle commit (`3e1daccd7c567a0a3d2b5721841d30845f21307e` or current HEAD), and per-case table in the closure record. Do **not** commit Orca output or goldens.

## Doc impact

- `docs/config/host-keys.toml` — `[host_runtime]` rows for all 15 new keys.
- `docs/15_config_keys_reference.md` — regenerated via `cargo xtask gen-config-docs` (never hand-edited).
- `docs/DEVIATION_LOG.md` — record deviations (absent-pair omission vs preset-seeded Orca, no Bambu `M1003`, `machine_min_*` symmetric `.select(silent)`) using a re-derived `DEV-###` ID (`rg -o '^\| DEV-[0-9]{3}' docs/DEVIATION_LOG.md | sort -u | tail -1`).
- `docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md` & `05-asset-packet-list.md` — update P18/P47/input-shaping status at closure.

## Closure record — Rule 8 live differential

- **Port:** `pnp_cli 0.1.0` (`target/debug/pnp_cli.exe`), modules from
  `modules/core-modules`, `--no-default-module-paths --no-progress-events`,
  config JSON snake_case keys. Port config supplied the effective X1C machine
  preset limits (`machine_max_acceleration_x/y = 20000`, `z = 500`, `e = 5000`,
  `extruding = 20000`, `retracting = 5000`, `travel = 9000`,
  `machine_max_speed_x/y = 500`, `z = 20`, `e = 30`,
  `machine_max_jerk_x/y = 9`, `z = 3`, `e = 2.5`,
  `machine_max_junction_deviation = 0.01`) plus the case overrides. The X1C
  preset file omits `machine_max_junction_deviation`, so canonical's
  `PrintConfigDef::init_fff_params` default `{0.01}` applies on the oracle too.
- **Oracle:** `C:\Program Files\OrcaSlicer\orca-slicer.exe`, installed
  version header `; generated by OrcaSlicer 2.5.1 on 2026-12-28`; presets from
  `target/orca-vendor/BBL` (`machine/Bambu Lab X1 Carbon 0.4 nozzle.json`,
  `process/0.20mm Standard @BBL X1C.json`,
  `filament/Bambu PLA Basic @BBL X1C.json`). Documented reference tree commit
  `3e1daccd7c567a0a3d2b5721841d30845f21307e`.
  Orca CLI overrides used dash keys (`--gcode-flavor`, `--input-shaping-emit=1`,
  `--input-shaping-type`, `--input-shaping-freq-x/y`,
  `--input-shaping-damp-x/y`, `--emit-machine-limits-to-gcode=0`,
  `--enable-power-loss-recovery enable|disable`).
- **Model:** `resources/20mm_cube.obj` (20 mm cube, 100 layers at 0.2 mm) —
  synthetic ≥2-layer box.
- **Artifacts (not committed):**
  `C:\Users\agpen\AppData\Local\Temp\opencode\orca-27\run_matrix27.py`,
  `summarize27.py`, `summary27.json`, `run_output.txt`, and per-case
  `matrix/orca_<case>/plate_1.gcode` / `matrix/pnp_<case>/out.gcode`.
- **Orca command shape:** `orca-slicer.exe --slice 0 --load-settings
  "<machine>;<process>" --load-filaments "<filament>" --logfile <log>
  --outputdir <dir> [per-case overrides] <model>`.
- **Port command shape:** `pnp_cli.exe slice --model resources/20mm_cube.obj
  --config <per-case JSON> --module-dir modules/core-modules
  --no-default-module-paths --no-progress-events --output <out.gcode>`.

### Per-case table

Envelope comparison isolates the canonical envelope block (`M201`, `M203`,
`M204`, `M205`/`M566`, `M205 J`, `M593`, `M413`/`M1003`) because the installed
X1C preset's start G-code and Bambu acceleration-control feature emit
unrelated later `M204 S/P/T` lines (owned by draft packets 35/38).

| Case | OrcaSlicer 2.5.1 | Port `pnp_cli` | Verdict |
|---|---|---|---|
| 1 Default Marlin2 (`emit_machine_limits_to_gcode=1`, `input_shaping_emit=0`, PLR `printer_configuration`) | `M201 X20000 Y20000 Z500 E5000`; `M203 X500 Y500 Z20 E30`; `M204 P20000 R5000 T9000 ; sets acceleration (P, T) and retract acceleration (R), mm/sec^2`; `M205 X9.00 Y9.00 Z3.00 E2.50 ; sets the jerk limits, mm/sec`; `M205 J0.010`; zero `M593`/`M413`/`M1003` | Byte-identical envelope block in identical order; zero `M593`/`M413`/`M1003` | Match (envelope block) |
| 2 Marlin legacy (`gcode_flavor=marlin`) | `M201`/`M203`/`M205` identical; `M204 P20000 R5000 T20000` (travel falls back to extruding); no `M205 J`; zero `M593`/`M413`/`M1003` | Byte-identical 4-line envelope block; no `M205 J`; zero `M593`/`M413`/`M1003` | Match |
| 3 RepRapFirmware + input shaping (`type=ZV`, `freq_x=40`, `damp_x=0.1`) | `M201` unscaled; `M203 X30000 Y30000 Z1200 E1800`; `M204 P20000 T9000 ; sets acceleration (P, T), mm/sec^2`; `M566 X540.00 Y540.00 Z180.00 E150.00 ; sets the jerk limits, mm/min`; single `M593 P"ZV" F40.00 S0.100` (no Y); no `M205 J` | Byte-identical 5-line block; single-line `M593`; zero `M413`/`M1003` | Match |
| 4 Marlin2 input shaping (`type=MZV`, `freq_x=45.5`, `freq_y=38.2`, `damp_x=0.1`, `damp_y=0.15`) | Envelope + `M593 X F45.50 D0.100`, then `M593 Y F38.20 D0.150` | Byte-identical 7-line block in identical order | Match |
| 5 Marlin2 input shaping `Disable` | Envelope + `M593 F0.00 D0.000` (axis and Y omitted; canonical `GCodeWriter::set_input_shaping` uses `setprecision(3)` for damping) | Byte-identical `M593 F0.00 D0.000` | Match (canonical three-decimal damping; AC-4/design-note shorthand `D0.00`/`S0.00` was a typo — live and source confirm `D0.000`/`S0.000`) |
| 6 `emit_machine_limits_to_gcode=0` + `input_shaping_emit=1` (`MZV`) | Zero envelope lines, zero `M593`, zero `M413`/`M1003` (later `M204 S/P/T` lines are the separate Bambu acceleration-control feature) | Zero envelope lines, zero `M593`/`M413`/`M1003` | Match |
| 7a Marlin2 PLR `enable` | `M1003 S1` at start of layer 2 (17 lines after the second `; CHANGE_LAYER` marker) and `M1003 S0` at line 11339 after layer 100's last extrusion move and before the preset `machine_end_gcode` moves (the last file `G1` at 11376 is end-gcode) | `M413 S1` at start of layer 2 (5 lines after second `;LAYER_CHANGE`) and `M413 S0` after final layer moves (`6315 > 6313`); zero `M1003` | Match on sequence/placement; spelling differs by BBL preset (`M1003` is the deferred Bambu arm; port emits canonical Marlin2 `M413`) |
| 7b Marlin2 PLR `disable` | Single `M1003 S0` at layer 2; no end line | Single `M413 S0` at layer 2; no end line; zero `M1003` | Match on sequence/placement; same BBL `M1003` spelling note |
| Extra probe: RRF `Disable` | `M593 F0.00 S0.000` | `M593 F0.00 S0.000` | Match |

PLR placement is identical in structure on both engines: the transition sits
inside the second emitted layer's start block (ahead of the layer's motion) and
an enabled recovery is disabled after the final layer's extrusion moves.
The installed X1C preset is a Bambu Lab vendor preset, so `Print::is_BBL_printer`
selects canonical `GCodeWriter::enable_power_loss_recovery`'s `m_is_bbl_printers`
`M1003` branch; `target/orca-vendor` contains only BBL vendor presets, so the
non-BBL `M413` branch cannot be reached by an installed-oracle slice. The port
matches canonical `GCodeWriter::enable_power_loss_recovery` Marlin2 spelling
(`M413 S1`/`M413 S0`) and keeps the BBL `M1003` variant out as a Rule 9
deferral. All envelope lines, input-shaping lines, and RRF scaling matched the
live oracle byte-for-byte. Unrecorded divergences within packet scope: none.
Outside packet scope: Orca's later Bambu acceleration-control `M204 S/P/T`
lines (packets 35/38) and the deferred Bambu `M1003` PLR spelling.

### Gate evidence (final run on 2026-12-28, all commands exit 0)

- `cargo xtask gen-config-docs && cargo xtask gen-config-docs --check`: exit `0` (`522 module keys, 114 host keys, 32 Orca deviation(s)`).
- `cargo xtask build-guests --sync-locks && cargo xtask build-guests && cargo xtask build-guests --check`: exit `0` (`51 lockfile(s) synced, 27 root-workspace member(s) skipped; built 68 guest(s); --check fresh`).
- `cargo build --workspace`: exit `0`.
- `cargo check --workspace --all-targets`: exit `0`.
- `cargo check --target wasm32-unknown-unknown -p pnp-wasm`: exit `0` (warnings only from pre-existing `slicer-wasm-host` dead-code on the wasm target; exit 0).
- `cargo clippy --workspace --all-targets -- -D warnings`: exit `0`.
- `cargo xtask check-literals`: exit `0` (`0 violation(s) in 0 file(s) (watchlist: 241 types)`).
- `cargo xtask check-test-quality`: exit `0` (`0 finding(s) in 0 file(s) [enforce mode]`).
- `cargo xtask check-fmt`: exit `0` (`84 package(s) clean`).
- `cargo test -p slicer-gcode --test machine_envelope_tdd`: `19 passed; 0 failed`.
- `cargo test -p slicer-gcode --test gcode_flavor_dialect_tdd`: `12 passed; 0 failed`.
- `cargo test -p slicer-gcode --test estimator`: `12 passed; 0 failed`.
- `cargo test -p slicer-config --test machine_envelope_validation_tdd`: `4 passed; 0 failed`.
- `cargo test -p slicer-config --test registry_census_tdd`: `9 passed; 0 failed`.
- `cargo test -p slicer-ir --lib omit_from_config_block_is_marked_on_the_declared_host_only_keys`: `1 passed; 0 failed` (the packet's verification snippet named the pre-rename `..._exactly_the_five_keys`; the live test name is `..._declared_host_only_keys` and it passes untouched).
- `cargo test -p slicer-runtime --test unit host_runtime_keys_match_constants`: `1 passed; 0 failed`.
- `cargo test -p slicer-runtime --test e2e wedge_per_region_config_delivery_structural_canary`: `1 passed; 0 failed` (includes the `ORCA_CONFIG_PADDING` canary; zero shadowing of registry keys).
- `cargo test -p machine-gcode-emit --test machine_gcode_emit_tdd machine_start_gcode_precedes_m73_and_extrusion_mode`: `1 passed; 0 failed`.

### Rule 9 deferral candidates (unnumbered — coordinator assigns IDs)

1. **Bambu `M1003` power-loss-recovery variant** (`GCodeWriter::enable_power_loss_recovery` `m_is_bbl_printers` arm): `GcodeFlavor` has no Bambu variant; installed BBL presets emit `M1003 S1`/`S0` where the port emits Marlin2 `M413`.
2. **Klipper calibration-tower callers of `GCodeWriter::set_input_shaping`** (`GCode.cpp` calibration paths): the single-owner helper supports Klipper `SET_INPUT_SHAPER`, but the calibration-tower callers remain out of packet 27.
3. **Per-extruder `vector_scope = "extruder"` migration of `machine_max_*`**: canonical stores stride-2 pairs across extruders in `printer_options_with_variant_2`; `extruder_configs` already honours per-extruder overrides authored via `extruder_config:<e>:<key>`.
4. **`ORCA_CONFIG_PADDING` edits**: none needed — zero padding twins exist for any packet-27 key.
