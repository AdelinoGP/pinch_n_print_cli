---
packet: orca-feature-gaps_71_multimaterial-ooze-prevention
status: implemented
---

# Multimaterial ooze prevention and preheat backtrace

## Goal

Close **P42** (re-filed ticket [139](../../specs/orca-feature-gap/issues/139-author-packet-p42-ooze-prevention-refiled.md)): all 5 ooze-prevention and preheat-backtrace keys (`ooze_prevention`, `standby_temperature_delta`, `preheat_time`, `preheat_steps`, and per-filament `idle_temperature`). Consuming the ADR-0075 two-tier seams shipped by implemented packet [`orca-feature-gaps_54_two-tier-extruder-and-tool-config-model`](../orca-feature-gaps_54_two-tier-extruder-and-tool-config-model/packet.spec.md) and the per-filament `nozzle_temperature` / `nozzle_temperature_initial_layer` keys specified by draft packet [`orca-feature-gaps_66_per-filament-nozzle-chamber-temperature`](../orca-feature-gaps_66_per-filament-nozzle-chamber-temperature/packet.spec.md), this packet:

1. Declares all 5 keys in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`) with canonical defaults, bounds, scopes, and `VectorScope` (zero declaration-only keys; zero edits to `ORCA_CONFIG_PADDING`).
2. Implements `OozePrevention` (`pre_toolchange` standby cooldown with `;cooldown` marker, `post_toolchange` blocking restore, and active-temperature resolution with layer-1 / zero-sentinel fallback) inside `crates/slicer-gcode` (`DefaultGCodeEmitter`).
3. Extends packet 66's layer-2 `second_layer_things_done` loop in `DefaultGCodeEmitter::emit_instance` (`crates/slicer-gcode/src/emit.rs`) to skip non-current extruders when `ooze_prevention` is enabled, matching `GCode::process_layer`.
4. Implements the time-indexed advance-preheat backtrace injector (with `;cooldown` suppression) in a new `crates/slicer-gcode/src/ooze.rs` helper called from `DefaultGCodeEmitter::emit_from_reconciled_layers` using the existing `estimate_print_with_elapsed` (`crates/slicer-gcode/src/estimator.rs`) cumulative timeline, keeping `M73` timestamps and `postpass_preserves_kinematics` exact.

## Why

- Ticket 49 deferred P42 (re-filed as ticket 139) because the tree lacked both a per-tool configuration model and any per-filament `nozzle_temperature` source. Packet 54 (`status: implemented`) now supplies `VectorScope::Tool`, `tool_configs`, and host-computed topology; packet 66 (`status: draft`) supplies `nozzle_temperature`, aligns `nozzle_temperature_initial_layer` to canonical `200`, and adds `DefaultGCodeEmitter::tool_extension_i64` plus the `second_layer_things_done` loop.
- All 5 keys are live in canonical OrcaSlicer's slicing pipeline (`OrcaSlicerDocumented/src/libslic3r/GCode.cpp` and `OrcaSlicerDocumented/src/libslic3r/GCode/GCodeProcessor.cpp`) — none is dead in canonical (Authoring Rule 3).
- `crates/slicer-gcode` already owns every dependency needed by both ooze prevention and the preheat backtrace: `DefaultGCodeEmitter::tool_configs`, `self.resolved_config`, `self.flavor` (`GcodeFlavor`), `GCodeCommand::{Temperature, ToolChange, Raw}`, and `estimate_print_with_elapsed` (cumulative elapsed seconds indexed 1:1 with `gcode_ir.commands`). Hosting the logic in `crates/slicer-gcode` avoids a WASM-side re-implementation of kinematics estimation and avoids `ModuleDefaultForHostKey` warnings or a fake dependency on `machine-gcode-emit`.
- Under ADR-0075 and `seed_registry_defaults` (`crates/slicer-config/src/resolution.rs`), registering the 5 keys in `HOST_RUNTIME_KEYS` automatically seeds `ResolvedConfig.extensions` on `default_resolved_config` and every `tool_configs[t]`, enforces min/max bounds and `denied_scopes`, and emits comma-separated `idle_temperature` arrays into `CONFIG_BLOCK` via `ConfigSchemaRegistry::config_block_map_with_scopes` (`crates/slicer-config/src/lib.rs`) when `tool_count > 1`. No new typed `ResolvedConfig` field, no WIT bump, no guest WASM edit, and no `RegionMapIR` version bump are required.
- Note on `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`): `ooze_prevention` is **not** a row in `ORCA_CONFIG_PADDING` (it appears only in the `viewer_consumed` banned list of `padding_never_fabricates_viewer_consumed_keys`), so no padding removal or edit is needed (Authoring Rule 2).

## Scope

- In:
  - `crates/slicer-ir/src/resolved_config.rs`: add the 5 P42 keys to `HOST_RUNTIME_KEYS` (and `host_key_vector_scope` if kept consistent with typed keys — `HOST_RUNTIME_KEYS` carries `vector_scope` directly).
  - `docs/config/host-keys.toml` and `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs`: add the 5 `[host_runtime]` rows and lock them against `HOST_RUNTIME_KEYS` (matching the `nozzle_diameter` / `filament_map` precedent).
  - `crates/slicer-gcode/src/ooze.rs` (new module, exported internally from `crates/slicer-gcode/src/lib.rs`): pure helpers for `OozeSettings`, `active_nozzle_temp`, `pre_toolchange_command`, `post_toolchange_command`, `cooldown_matches_tool`, `is_start_barrier`, and `inject_ooze_preheat`.
  - `crates/slicer-gcode/src/emit.rs`:
    - Re-use packet 66's `DefaultGCodeEmitter::tool_extension_i64` (and `tool_extension_bool` helper for `ooze_prevention`, reading `ConfigValue::Bool`).
    - In `emit_instance`'s `second_layer_things_done` loop (packet 66): skip tools `!= state.current_tool` when `ooze_prevention` is enabled.
    - Before each `GCodeCommand::ToolChange` in `emit_instance` (intra-layer and layer-boundary) and `emit_inter_object_block` (different-tool by-object transition): emit `pre_toolchange_command(from, on_first_layer)` when `ooze_prevention` is enabled.
    - Immediately after each `GCodeCommand::ToolChange` (and after its optional `pressure_advance_command_for_tool`): emit `post_toolchange_command(to, on_first_layer)` when `ooze_prevention` is enabled.
    - In `emit_from_reconciled_layers`, immediately after `estimate_print_with_elapsed` and **before** `inject_m73`: run `inject_ooze_preheat` (keeping `elapsed` synced 1:1 with `gcode_ir.commands` so `inject_m73` timestamps stay exact).
  - Regenerate `docs/15_config_keys_reference.md` via `cargo xtask gen-config-docs`.
  - Permanent unit/integration tests compliant with `docs/22_test_quality.md`.
- Out:
  - **`single_extruder_multi_material` gating** (Rule 9 deferral ticket draft returned with ticket 139 for sequential numbering; shared with packet 66 / ticket 119): `init_ooze_prevention`'s `&& !single_extruder_multi_material`, `GCode::process_layer`'s SEMM skip term, `GCodeProcessor::apply_config`'s `!m_single_extruder_multi_material`, and `Print::validate`'s prime-tower + SEMM hard error. With canonical default `false`, the gates reduce cleanly to `ooze_prevention` alone.
  - **`printer_notes` / `is_XL_printer` / `M104.1` dual-cache preheat command** (Rule 9 deferral ticket draft returned with ticket 139): canonical `PrintConfig.cpp::is_XL_printer` inspects `printer_notes` for `PRINTER_VENDOR_PRUSA3D` + `PRINTER_MODEL_XL`, and `GCodeProcessor::process_line_T` emits `M104.1 T<n> P<normal_s> [Q<stealth_s>] S<temp>`. In-tree has no `printer_notes` key and `EstimatorLimits` runs a single profile (no dual Normal/Stealth caches).
  - **`physical_extruder_map` tool remapping in preheat backtrace** (Rule 9 deferral ticket draft returned with ticket 139): distinct from ADR-0075's `filament_map`. Canonical `PrintConfig.cpp::init_fff_params` declares `physical_extruder_map` (`coInts`, default `{0}`); when absent/empty, `GCodeProcessor::process_line_T` uses `real_tool = tool_number`.
  - **`GCode::_print_first_layer_extruder_temperatures` at `PrintStart`** (Rule 9 deferral ticket draft returned with ticket 139): `machine-gcode-emit` runs `_print_first_layer_extruder_temperatures` at `InjectionSite::ByObjectTransition`, not at `InjectionSite::PrintStart` when custom `machine_start_gcode` omits `M104`/`M109`/`G10`. That missing `PrintStart` writer (including its `ooze_prevention` standby drop for non-initial extruders) is out of scope here.
  - **Bambu multi-nozzle `m_enable_pre_heating` usage-block builder & `run_second_pass_injection`**: in `OrcaSlicerDocumented/src/libslic3r/GCode/GCodeProcessor.cpp`, `m_filament_blocks` / `m_extruder_blocks` belong to Bambu's separate `enable_pre_heating` / `NOZZLE_CHANGE_*` pipeline, **not** to `ooze_prevention` / `preheat_time` / `preheat_steps`. Confirmed by reading `GCodeProcessor::post_process` directly; no usage-block builder is needed for P42.
  - **`GcodeFlavor::set_temperature` formatting reconciliation** (already tracked as packet 66's Rule 9 deferral): `crates/slicer-gcode/src/flavor.rs` emits `M104 T<tool> S<celsius>` / `M109 T<tool> S<celsius>` (or `G10 P<tool> S<celsius>` + `M116` on RRF) without `T` suppression or default comment.
  - **Wipe-tower `defer_temp_wait` (`wait_for_temp_on_wipe_tower`) suppression of `post_toolchange`**: owned by ticket [209](../../specs/orca-feature-gap/issues/209-reauthor-prime-tower-stack.md).
  - **Zero `ORCA_CONFIG_PADDING` edits** (Authoring Rule 2).

## Depends on

- [`orca-feature-gaps_54_two-tier-extruder-and-tool-config-model`](../orca-feature-gaps_54_two-tier-extruder-and-tool-config-model/packet.spec.md) (`status: implemented`) — supplies `VectorScope::Tool`, `TOOL_CAPABLE_SCOPES`, `WHOLE_PRINT_ONLY_SCOPES`, `per_tool_configs_map` over `0..topology.tool_count`, and `ConfigSchemaRegistry::config_block_map_with_scopes`.
- [`orca-feature-gaps_66_per-filament-nozzle-chamber-temperature`](../orca-feature-gaps_66_per-filament-nozzle-chamber-temperature/packet.spec.md) (`status: draft`, must land first) — supplies `nozzle_temperature`, aligns `nozzle_temperature_initial_layer` default to `200`, adds `DefaultGCodeEmitter::tool_extension_i64`, and adds the `second_layer_things_done` loop in `DefaultGCodeEmitter::emit_instance`.

## Design notes

<!-- snippet: parity-evidence -->
Parity evidence, per key: cite the canonical consumer (file + function) and describe its behaviour. Pin behaviour with invariant or property tests, or with ported `OrcaSlicerDocumented/tests/fff_print/` assertions (porting header per `docs/ORCASLICER_ATTRIBUTION.md`), never golden G-code. A plumbing key needs the canonical default plus a test that the value reaches its consumer. Behaviour that cannot be verified goes to the human first; only with their sign-off file a `docs/DEVIATION_LOG.md` row.

### Key disposition table (Authoring Rules 1, 3, 6)

Zero declaration-only keys. Every key below is registered in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`) and verified live in `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` (`init_fff_params`, `max_temp = 1500`):

| Key | Type | Scope | Default | Bounds | `vector_scope` | `denied_scopes` | Canonical read site (`OrcaSlicerDocumented`) | Non-default AC |
|---|---|---|---|---|---|---|---|---|
| `ooze_prevention` | `bool` | `SCOPE_PRINT` | `"false"` | — | `VectorScope::None` | `WHOLE_PRINT_ONLY_SCOPES` | `GCode.cpp::init_ooze_prevention`, `GCode::process_layer`, `GCode::set_extruder`, `GCode::_print_first_layer_extruder_temperatures`; `GCodeProcessor.cpp::GCodeProcessor::apply_config` | AC-2, AC-3, AC-4, AC-5, AC-N2 |
| `standby_temperature_delta` | `int` | `SCOPE_PRINT` | `"-5"` | `[-1500, 1500]` | `VectorScope::None` | `WHOLE_PRINT_ONLY_SCOPES` | `GCode.cpp::OozePrevention::pre_toolchange`, `OozePrevention::post_toolchange`, `GCode::_print_first_layer_extruder_temperatures` | AC-2, AC-N3 |
| `preheat_time` | `float` | `SCOPE_PRINT` | `"30.0"` | `[0.0, 120.0]` | `VectorScope::None` | `WHOLE_PRINT_ONLY_SCOPES` | `GCodeProcessor.cpp::GCodeProcessor::apply_config`, `GCodeProcessor::post_process` (`ExportLines::Backtrace`) | AC-5, AC-6, AC-N4 |
| `preheat_steps` | `int` | `SCOPE_PRINT` | `"1"` | `[1, 10]` | `VectorScope::None` | `WHOLE_PRINT_ONLY_SCOPES` | `GCodeProcessor.cpp::GCodeProcessor::apply_config` (clamped `>= 1`), `GCodeProcessor::post_process` (`ExportLines::insert_lines`) | AC-5, AC-6, AC-N1 |
| `idle_temperature` | `int` | `SCOPE_FILAMENT` | `"0"` | `[0, 1500]` | `VectorScope::Tool` | `TOOL_CAPABLE_SCOPES` | `GCode.cpp::OozePrevention::pre_toolchange`, `GCode::_print_first_layer_extruder_temperatures` | AC-3, AC-7, AC-N1 |

Note on `max_temp = 1500`: matches packet 66 and `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` `init_fff_params` (`standby_temperature_delta` uses `min = -max_temp`, `max = max_temp`; `idle_temperature` uses `min = 0`, `max = max_temp`).

### Owner & seam rationale (Authoring Rule 4)

- **Why `HOST_RUNTIME_KEYS` + `crates/slicer-gcode` (not a module manifest):** P42's consumer is the host G-code emitter (`DefaultGCodeEmitter`), which runs before `PostPass::GCodePostProcess` and owns `estimate_print_with_elapsed`, `GcodeFlavor`, `tool_configs`, and the `second_layer_things_done` loop (packet 66). Placing the 5 keys in `HOST_RUNTIME_KEYS` matches ticket 139's tiered owner (`crates/slicer-gcode`), avoids `RegistryWarning::ModuleDefaultForHostKey`, and works identically whether or not `machine-gcode-emit` is loaded.
- **Zero kinematic perturbation:** both `GCodeCommand::Temperature` and non-`G92` `GCodeCommand::Raw` commands (`;cooldown`, `; preheat T<n> time: <t>s`, `; removed M104`) are ignored by `estimate_print_with_elapsed` (`crates/slicer-gcode/src/estimator.rs`) and `kinematic_fingerprint` / `postpass_preserves_kinematics` (`crates/slicer-runtime/src/postpass.rs`). Therefore running `inject_ooze_preheat` after `estimate_print_with_elapsed` preserves print-time estimates and downstream postpass invariance checks.
- **Why before `inject_m73` (with synced `elapsed`):** `DefaultGCodeEmitter::emit_from_reconciled_layers` runs `estimate_print_with_elapsed` and then `inject_m73(&mut gcode_ir, &elapsed)` (`crates/slicer-gcode/src/m73.rs`), which indexes `elapsed[index]` 1:1 with `gcode_ir.commands` and prepends `M73 P0 R<total>` / `M73 Q0 S<total>` at index 0. Running `inject_ooze_preheat` between `estimate_print_with_elapsed` and `inject_m73` while splicing `insert_time` into `new_elapsed` at each insertion guarantees (1) `M73` timestamps stay 100% aligned, and (2) no preheat line can ever be placed ahead of the opening `M73 P0 R<total>` pair.
- **Why `machine_start_gcode` is automatically safe:** `machine-gcode-emit` prepends `machine_start_gcode` after `DefaultGCodeEmitter` finishes, so backtracing inside `DefaultGCodeEmitter`'s command stream can never walk past the start of the print body into `machine_start_gcode`. Any in-stream `G28` / `G29` / `PRINT_START` / `START_PRINT` line also terminates the backtrace (`is_start_barrier`).

### Exact algorithms and recorded divergences

#### 1. Active nozzle temperature (`OozePrevention::_get_temp`)

```rust
/// Canonical `OozePrevention::_get_temp` (`GCode.cpp`):
/// first layer (`layer_num <= 1`) or `nozzle_temperature == 0` falls back to
/// `nozzle_temperature_initial_layer`.
fn active_nozzle_temp(
    on_first_layer: bool,
    nozzle_temp: Option<i64>,
    init_temp: Option<i64>,
) -> Option<i64> {
    match (on_first_layer, nozzle_temp) {
        (true, _) | (_, None) | (_, Some(0)) => init_temp,
        (false, Some(t)) => Some(t),
    }
}
```

#### 2. `pre_toolchange` & `post_toolchange` (`GCode.cpp`)

- **`pre_toolchange(outgoing, on_first_layer)`:**
  - Read `idle = tool_extension_i64(outgoing, "idle_temperature").unwrap_or(0)`.
  - If `idle == 0`:
    - If `standby_delta != 0`:
      - If `let Some(base) = active_nozzle_temp(on_first_layer, nozzle_temp(outgoing), init_temp(outgoing))`:
        - `let target = (base + standby_delta).max(0);` *(recorded safety clamp: canonical passes `int` to `unsigned int`, which would wrap on negative sums)*
        - Emit `GCodeCommand::Raw { text: format!("{} ;cooldown", flavor.set_temperature(outgoing, target as f32, false).trim_end_matches('\n')) }`.
  - Else (`idle != 0`):
    - Emit `GCodeCommand::Raw { text: format!("{} ;cooldown", flavor.set_temperature(outgoing, idle as f32, false).trim_end_matches('\n')) }`.
- **`post_toolchange(incoming, on_first_layer)`:**
  - **Recorded Rule 4 divergence (bugfix over canonical):** canonical `OozePrevention::post_toolchange` checks **only** `gcodegen.config().standby_temperature_delta.value != 0`. If a user sets `standby_temperature_delta = 0` alongside a non-zero `idle_temperature[incoming]`, canonical cools the tool in `pre_toolchange` and then **never restores it** on return. This port checks:
    ```rust
    if standby_delta != 0 || idle_incoming != 0 {
        // emit GCodeCommand::Temperature { tool: incoming, celsius: target as f32, wait: true }
    }
    ```
    When `idle_incoming == 0 && standby_delta == 0`, both emit nothing (identical to canonical). When `standby_delta != 0`, both restore with `wait: true` (identical to canonical). When `standby_delta == 0 && idle_incoming != 0`, PnP avoids leaving the nozzle cold.
  - Note: in `emit_inter_object_block`, when `next_first_tool != state.current_tool`, the incoming object begins on its first layer (`on_first_layer = true`). Inside `emit_instance`:
    - At the layer-boundary `ToolChange`, `on_first_layer = summary.emitted_rows == 1`.
    - At an intra-layer `ToolChange`, `on_first_layer = summary.emitted_rows == 1`.
    - In the `second_layer_things_done` loop (`summary.emitted_rows == 2`, packet 66), when `ooze_prevention` is `true`, skip every tool `!= state.current_tool` (matching `GCode::process_layer`). Note that this loop runs immediately after `;HEIGHT:`, before any layer-boundary `ToolChange`, so `state.current_tool` is the extruder active entering layer 2.

#### 3. Preheat backtrace injector (`GCodeProcessor::post_process` & `ExportLines::insert_lines`)

- **Activation gate (`GCodeProcessor::apply_config`):**
  ```rust
  let filament_count = tool_configs.len().max(1);
  let enabled = ooze_prevention && preheat_time > 0.0 && filament_count > 1;
  ```
  (Note: `is_XL_printer` and `!single_extruder_multi_material` are Rule 9 deferrals listed in Out of scope.)
- **Step math (`ExportLines::Backtrace::time_step`):**
  - `let steps = preheat_steps.max(1) as usize;`
  - `let time_step = preheat_time / (steps as f64);`
  - For step `step_idx` in `0..steps`: `let backtrace_time_i = ((step_idx + 1) as f64) * time_step;`, `let time_threshold_i = t_now - backtrace_time_i;`.
- **Exact reverse-walk and insertion index invariant (matching `ExportLines::insert_lines`):**
  - Maintain `out: Vec<(GCodeCommand, f64)>` (emitted prefix + synced elapsed timestamps) and `current_layer_num: u32 = 0` (incremented on each `Raw { text } if text == ";LAYER_CHANGE"`).
  - On each `GCodeCommand::ToolChange { to, .. }` with cumulative time `t_now`:
    - Compute `target_temp = active_nozzle_temp(current_layer_num <= 1, nozzle_temp(to), init_temp(to))`. If `None` or `<= 0`, skip backtracing for this toolchange.
    - Initialize `rev_offset: usize = 0;` and `last_time_insertion: Option<f64> = None;`.
    - For `step_idx` in `0..steps`:
      - If `out.is_empty()` or `rev_offset >= out.len()`, break.
      - `let start_pos = out.len() - 1 - rev_offset;`
      - Walk `pos` downward from `start_pos`:
        - Stop when `out[pos].1 <= time_threshold_i`.
        - Stop when `out[pos].0` is `GCodeCommand::ToolChange { to: prev, .. }` with `prev == to` (previous occurrence of same toolchange command).
        - Stop when `is_start_barrier(&out[pos].0)` is `true` (`G28`, `G29`, `PRINT_START`, or `START_PRINT`, case-insensitive leading command token).
        - For each `Raw { text }` visited while walking backward (strictly while `out[pos].1 > time_threshold_i` and before stopping): if `cooldown_matches_tool(text, to)` is `true` (command verb `M104` or `G10`, `T` or `P` parameter equals `to`, and raw text contains `"cooldown"`), replace `out[pos].0` with `GCodeCommand::Raw { text: "; removed M104".to_string() }`.
        - Decrement `pos` (using `Option<usize>` / `checked_sub(1)` so reaching past index `0` represents canonical `m_lines.rend()`).
      - If `pos` is `None` (walked past index 0 — canonical `rev_it == m_lines.rend()`), **break without inserting**.
      - Let `stopped = pos.unwrap();`.
      - If `stopped` hit the same `ToolChange { to }` or `is_start_barrier`, **break without inserting**.
      - If `stopped != start_pos` and `last_time_insertion != Some(out[stopped].1)`:
        - `let insert_time = out[stopped].1;`
        - `let time_diff_s = (t_now - insert_time).round() as i64;`
        - `let text = format!("{} ; preheat T{} time: {}s", flavor.set_temperature(to, target_temp as f32, false).trim_end_matches('\n'), to, time_diff_s);`
        - `let insert_pos = stopped + 1;` (matches `rev_it.base()`).
        - `out.insert(insert_pos, (GCodeCommand::Raw { text }, insert_time));`
        - `rev_offset = out.len() - insert_pos;` (keeps next iteration's `start_pos == stopped`).
        - `last_time_insertion = Some(insert_time);`
    - Finally, push `(toolchange_cmd, t_now)` onto `out`.

## OrcaSlicer references

Read from `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` by file + function name (never line numbers):

- `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` `init_fff_params`: declares `ooze_prevention` (`coBool`, `false`), `standby_temperature_delta` (`coInt`, `-5`, `[-max_temp, max_temp]`), `preheat_time` (`coFloat`, `30.0`, `[0, 120]`), `preheat_steps` (`coInt`, `1`, `[1, 10]`, `comDevelop`), `idle_temperature` (`coInts`, `{0}`, `[0, max_temp]`), and `physical_extruder_map` (`coInts`, `{0}`).
- `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` `is_XL_printer`: checks `printer_notes` for `PRINTER_VENDOR_PRUSA3D` and `PRINTER_MODEL_XL` (deferred).
- `OrcaSlicerDocumented/src/libslic3r/GCode.cpp` `init_ooze_prevention`: `ooze_prevention.enable = ooze_prevention && !single_extruder_multi_material`.
- `OrcaSlicerDocumented/src/libslic3r/GCode.cpp` `OozePrevention::pre_toolchange`: `idle_temperature.get_at(extruder_id) == 0` uses `_get_temp() + standby_temperature_delta` (when `standby_temperature_delta != 0`), else absolute `idle_temperature.get_at(extruder_id)`; non-blocking, appends ` ;cooldown\n`.
- `OrcaSlicerDocumented/src/libslic3r/GCode.cpp` `OozePrevention::post_toolchange`: checks `standby_temperature_delta.value != 0` only and emits blocking `set_temperature(_get_temp(), true, id)` (recorded Rule 4 bugfix divergence: PnP also checks `idle_temperature != 0`).
- `OrcaSlicerDocumented/src/libslic3r/GCode.cpp` `OozePrevention::_get_temp`: returns `nozzle_temperature_initial_layer` when `layer == nullptr || layer->id() == 0 || nozzle_temperature == 0`, else `nozzle_temperature`.
- `OrcaSlicerDocumented/src/libslic3r/GCode.cpp` `GCode::process_layer`: skips non-current extruders in the 1st-to-2nd-layer nozzle transition when `single_extruder_multi_material || m_ooze_prevention.enable`.
- `OrcaSlicerDocumented/src/libslic3r/GCode.cpp` `GCode::set_extruder`: invokes `m_ooze_prevention.pre_toolchange(*this)` before toolchange and `m_ooze_prevention.post_toolchange(*this)` after (unless `defer_temp_wait`).
- `OrcaSlicerDocumented/src/libslic3r/GCode.cpp` `GCode::_print_first_layer_extruder_temperatures`: standby drop for non-initial extruders when custom start G-code omits nozzle temp (deferred with `PrintStart` writer).
- `OrcaSlicerDocumented/src/libslic3r/GCode/GCodeProcessor.cpp` `GCodeProcessor::apply_config`: clamps `m_preheat_steps >= 1`, sets `m_result.backtrace_enabled = ooze_prevention && m_preheat_time > 0 && (m_is_XL_printer || (!m_single_extruder_multi_material && filament_count > 1))`, and substitutes `nozzle_temperature_initial_layer` when `nozzle_temperature == 0`.
- `OrcaSlicerDocumented/src/libslic3r/GCode/GCodeProcessor.cpp` `ExportLines::Backtrace::time_step` & `ExportLines::insert_lines`: `time_step = time / steps`, reverse walk stopping at `time_threshold_i`, same `cmd`, `G28`/`G29`/`PRINT_START`/`START_PRINT`, or `rend()`, inserting at `rev_it.base()` and skipping when `rev_it == start_rev_it` or timestamp matches `last_time_insertion`.
- `OrcaSlicerDocumented/src/libslic3r/GCode/GCodeProcessor.cpp` `GCodeProcessor::post_process` (`process_line_T`): tracks `current_layer_id` from `;LAYER_CHANGE` (`> 1` picks `nozzle_temperature`, else `nozzle_temperature_initial_layer`), formats `"preheat T<real_tool> time: <rounded_s>s"`, and replaces matching `"cooldown"` `M104` lines with `"; removed M104\n"`.
- `OrcaSlicerDocumented/src/libslic3r/Print.cpp` `Print::validate`: rejects `ooze_prevention && single_extruder_multi_material` when wipe tower is enabled (deferred with `single_extruder_multi_material`).

## Acceptance criteria

All tests follow `docs/22_test_quality.md`: independent hand-derived expectations, no self-referential oracles, no vacuous loops, no silent skips, and test comments citing the canonical oracle function.

- **AC-1** Host-runtime declarations and doc-lock. `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`) declares all 5 P42 keys with exact types, scopes, defaults, bounds, `vector_scope`, and `denied_scopes` matching the Key disposition table; `docs/config/host-keys.toml` mirrors all 5 rows. `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock_tdd`
- **AC-2** Standby delta branch (`idle_temperature = 0`). With `ooze_prevention = true`, `standby_temperature_delta = -10`, `idle_temperature = 0`, tool 0 `(init=205, other=215)`, tool 1 `(init=230, other=240)`, and a toolchange `0 → 1` on layer 2 (and `1 → 0` on layer 1):
  - Layer-2 `0 → 1`: emits `M104 T0 S205 ;cooldown` before `ToolChange { from: 0, to: 1 }` and `Temperature { tool: 1, celsius: 240.0, wait: true }` (`M109`) after.
  - Layer-1 `1 → 0`: emits `M104 T1 S220 ;cooldown` before `ToolChange { from: 1, to: 0 }` and `Temperature { tool: 0, celsius: 205.0, wait: true }` after.
  - When tool 1 has `nozzle_temperature = 0`, layer-2 `1 → 0` falls back to `init=230` → `S220`.
  - `cargo test -p slicer-gcode --test ooze_prevention_tdd -- standby_delta_`
- **AC-3** Absolute `idle_temperature` branch + Rule 4 bugfix divergence. With `ooze_prevention = true`, `standby_temperature_delta = 0`, `idle_temperature = [150, 170]`, tool 0 `other=215`, tool 1 `other=240`, toolchange `0 → 1` on layer 2:
  - Emits `M104 T0 S150 ;cooldown` before `ToolChange` (absolute value, NOT delta).
  - Emits `Temperature { tool: 1, celsius: 240.0, wait: true }` after `ToolChange` (Rule 4 bugfix: restores tool 1 even though `standby_temperature_delta == 0`).
  - With `idle_temperature = [0, 170]` and `standby_temperature_delta = -15`, outgoing tool 0 uses delta (`200`) while outgoing tool 1 uses absolute (`170`).
  - `cargo test -p slicer-gcode --test ooze_prevention_tdd -- idle_temperature_absolute_and_mixed`
- **AC-4** Layer-2 `second_layer_things_done` non-current-extruder skip. On a 2-tool slice with `tool_configs[0]` `(init=200, other=215)` and `tool_configs[1]` `(init=200, other=235)`, both tools used in `rows`, layer 2 entered on `state.current_tool = 0`:
  - With `ooze_prevention = false` (control): emits layer-2 `Temperature` for both tool 0 (`215`) and tool 1 (`235`).
  - With `ooze_prevention = true`: emits layer-2 `Temperature` for tool 0 (`215`) **only**; tool 1 is skipped.
  - `cargo test -p slicer-gcode --test gcode_emit_tdd -- second_layer_ooze_skips_inactive_extruder`
- **AC-5** Multi-step preheat backtrace timing and `;cooldown` suppression. On a synthetic 2-tool stream with known move durations (`t_now` at `ToolChange { from: 1, to: 0 }` = `90s`, prior `M104 T0 S150 ;cooldown` at `t = 70s`), `ooze_prevention = true`, `preheat_time = 30.0`, `preheat_steps = 2` (`time_step = 15s`, thresholds `75s` and `60s`), `nozzle_temperature[0] = 215`:
  - Emits two preheat lines: one at the move crossing `75s` and one at the move crossing `60s`, each formatted with `preheat T0 time: <rounded_diff>s` and `S215`.
  - Replaces the `;cooldown` line at `t = 70s` (inside the backtrace window `> 60s`) with `"; removed M104"`.
  - On layer 1 (`current_layer_num == 1`), preheat uses `nozzle_temperature_initial_layer` instead of `nozzle_temperature`.
  - `M73` timestamps in `inject_m73` stay identical to the non-preheat control run (synced `elapsed`).
  - `cargo test -p slicer-gcode --test ooze_prevention_tdd -- preheat_backtrace_multi_step_and_cooldown_removal`
- **AC-6** Backtrace barrier stops. Backtracing stops cleanly without inserting ahead of:
  - an in-stream `G28` / `G29` / `PRINT_START` / `START_PRINT` command,
  - a previous `ToolChange` targeting the **same** tool `to`, or
  - stream start (`pos == None` / canonical `m_lines.rend()` when `t_now < backtrace_time_i`).
  - `cargo test -p slicer-gcode --test ooze_prevention_tdd -- preheat_backtrace_barriers`
- **AC-7** Full `run_slice` + multi-tool `CONFIG_BLOCK` integration. A 2-tool slice with `ooze_prevention = true`, `standby_temperature_delta = -10`, `idle_temperature = ["0", "160"]`, `preheat_time = 10.0`, `preheat_steps = 1`, `nozzle_temperature = ["210", "235"]`:
  - Emits `;cooldown` before toolchanges, blocking `M109` restores after toolchanges, and `; preheat T` before returning toolchanges (or asserts exact presence when print duration exceeds `preheat_time`).
  - `CONFIG_BLOCK` contains `; ooze_prevention = 1`, `; standby_temperature_delta = -10`, `; preheat_time = 10`, `; preheat_steps = 1`, and `; idle_temperature = 0,160`.
  - Default single-tool slice stays byte-silent on `;cooldown`, `; preheat`, `; removed M104`, and layer-2 `M104`.
  - `cargo test -p slicer-runtime --test integration -- ooze_prevention_end_to_end_tdd`
- **AC-N1** Bounds and scope-denial rejections. Out-of-range `preheat_steps = 0`, `preheat_steps = 11`, `preheat_time = -1.0`, `preheat_time = 121.0`, `standby_temperature_delta = -1501`, `idle_temperature = 1501`, and `tool_config:0:ooze_prevention = true` (denied scope) fail validation with typed errors naming the key. `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd::p42_ooze_prevention_bounds`
- **AC-N2** `ooze_prevention = false` silence. Even with non-default `standby_temperature_delta = -50`, `idle_temperature = [150, 160]`, `preheat_time = 60.0`, `preheat_steps = 3`, zero `;cooldown`, zero `; preheat`, zero `; removed M104`, and zero `post_toolchange` `Temperature { wait: true }` lines are emitted. `cargo test -p slicer-gcode --test ooze_prevention_tdd -- ooze_disabled_is_silent`
- **AC-N3** Both `standby_temperature_delta = 0` and `idle_temperature = 0`. With `ooze_prevention = true`, `standby_temperature_delta = 0`, and `idle_temperature = 0`, neither `pre_toolchange` nor `post_toolchange` emits any command. `cargo test -p slicer-gcode --test ooze_prevention_tdd -- zero_delta_and_zero_idle_is_silent`
- **AC-N4** Preheat gate negatives. With `ooze_prevention = true`, zero `; preheat` lines are emitted when either `preheat_time == 0.0` or `filament_count <= 1`. `cargo test -p slicer-gcode --test ooze_prevention_tdd -- preheat_gate_negatives`

## Verification

Capture every `cargo test` run with `2>&1 | tee target/test-output.log` (AGENTS.md §Test Discipline).

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-fmt`
- `cargo xtask check-test-quality --report`
- `cargo xtask gen-config-docs --check`
- `cargo test -p slicer-gcode --test ooze_prevention_tdd --test gcode_emit_tdd --test by_object_emission_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test integration -- ooze_prevention_end_to_end_tdd gcode_header_thumbnail_config_blocks_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-gcode --lib -- padding_never_fabricates_viewer_consumed_keys 2>&1 | tee target/test-output.log`
- **Rule 8 live differential** against installed `C:\Program Files\OrcaSlicer\orca-slicer.exe` (presets from `target/orca-vendor`), executed at `/swarm` closure per `implementation-plan.md` Step 5.

## Docs impact

- `docs/config/host-keys.toml`: add the 5 P42 keys under `[host_runtime]`.
- `docs/15_config_keys_reference.md`: regenerate via `cargo xtask gen-config-docs`. Check: `cargo xtask gen-config-docs --check && rg -q 'ooze_prevention' docs/15_config_keys_reference.md && rg -q 'idle_temperature' docs/15_config_keys_reference.md`
- `docs/specs/orca-feature-gap/map.md` (orchestrator commit, outside concurrent authoring): mark ticket `139` resolved and record packet 71's `post_toolchange` Rule 4 bugfix divergence.

## Closure record

### Files changed

- `crates/slicer-ir/src/resolved_config.rs`: added the 5 P42 rows (`ooze_prevention`, `standby_temperature_delta`, `preheat_time`, `preheat_steps`, `idle_temperature`) to `HOST_RUNTIME_KEYS` with canonical defaults, bounds, scopes, `VectorScope`, and `denied_scopes`.
- `docs/config/host-keys.toml`: added the 5 `[host_runtime]` rows with matching type/default/range/`vector_scope`; regenerated `docs/15_config_keys_reference.md` via `cargo xtask gen-config-docs` (522 module keys, 102 host keys, 32 Orca deviations).
- `crates/slicer-gcode/src/ooze.rs` (new) + `crates/slicer-gcode/src/lib.rs`: `OozeSettings`, `active_nozzle_temp`, `pre_toolchange_command`, `post_toolchange_command`, `is_start_barrier`, `cooldown_matches_tool`, and `inject_ooze_preheat` with synced elapsed splicing.
- `crates/slicer-gcode/src/emit.rs`: `tool_extension_bool`, `global_extension_i64`, `global_extension_f64`, `ooze_settings`, `active_nozzle_temp_for`; layer-2 inactive-extruder skip; pre/post toolchange wiring at layer-boundary, intra-layer, and by-object boundary toolchanges; `inject_ooze_preheat` between `estimate_print_with_elapsed` and `inject_m73`.
- Tests: `crates/slicer-gcode/tests/ooze_prevention_tdd.rs` (new, 10 tests); `crates/slicer-gcode/tests/gcode_emit_tdd.rs::second_layer_ooze_skips_inactive_extruder`; `crates/slicer-runtime/tests/integration/ooze_prevention_end_to_end_tdd.rs` (new, 2 tests) + `main.rs`; `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs::p42_ooze_prevention_keys_match_host_runtime_declarations`; `crates/slicer-scheduler/tests/integration/config_bounds_enforcement_tdd.rs::p42_ooze_prevention_bounds`; `crates/slicer-config/tests/registry_census_tdd.rs` roster/count updated 79 → 84.
- `ORCA_CONFIG_PADDING` untouched; no `map.md` / `docs/07_implementation_status.md` edits; no numbered issue files allocated.

### Verification results (closing tree)

- `cargo build --workspace` — exit 0.
- `cargo check --workspace --all-targets` — exit 0.
- `cargo check --target wasm32-unknown-unknown -p pnp-wasm` — exit 0.
- `cargo clippy --workspace --all-targets -- -D warnings` — exit 0.
- `cargo xtask check-literals` — exit 0 (`0 violation(s) in 0 file(s) (watchlist: 240 types)`).
- `cargo xtask check-test-quality` — exit 0 (`0 finding(s) in 0 file(s) [enforce mode]`).
- `cargo xtask check-fmt` — exit 0 (`84 package(s) clean`).
- `cargo xtask gen-config-docs` and `cargo xtask gen-config-docs --check` — exit 0 (`OK: doc 15 generated sections current (522 module keys, 102 host keys, 32 Orca deviation(s))`); `rg -q ooze_prevention` and `rg -q idle_temperature` both match `docs/15_config_keys_reference.md`.
- `cargo xtask build-guests --sync-locks && cargo xtask build-guests && cargo xtask build-guests --check` — exit 0 (51 lockfiles synced, 78 guests built, final check exit 0).
- `cargo test -p slicer-gcode --test ooze_prevention_tdd --test gcode_emit_tdd --test by_object_emission_tdd` — 22 + 54 + 10 passed, 0 failed.
- `cargo test -p slicer-gcode --lib -- padding_never_fabricates_viewer_consumed_keys` — 1 passed.
- `cargo test -p slicer-config --test registry_census_tdd` — 8 passed.
- `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock_tdd` — 6 passed.
- `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd` — 38 passed.
- `cargo test -p slicer-runtime --test integration -- ooze_prevention_end_to_end_tdd gcode_header_thumbnail_config_blocks_tdd` — 28 passed (2 + 26).

### Rule 8 live differential against installed OrcaSlicer

- **Oracle binary:** `C:\Program Files\OrcaSlicer\orca-slicer.exe`, version `2.5.1`; artifact header `; generated by OrcaSlicer 2.5.1 on 2026-12-28 at 07:22:28`.
- **Presets:** `target/orca-vendor` staged by `prepare_orca_vendor.ps1 -RepoRoot D:\slicerProject\pinch_n_print_cli_6` (installed `BBL.opc` stamp `2.8.0.16` == vendor `BBL.json` version `02.08.00.16`). Scratch presets under the untracked `target/orca-vendor` tree:
  - `BBL/machine/P71 Dual 0.4 nozzle.json` — copy of `Bambu Lab H2D 0.4 nozzle.json` with identity `physical_extruder_map = ["0","1"]` (removes the H2D swap remap that is a Rule 9 deferral, so preheat/cooldown tool labels compare against port logical tools).
  - `BBL/process/P71 0.20mm Standard.json` — copy of `0.20mm Standard @BBL H2D.json` compatible with the scratch machine.
  - `BBL/filament/P71 H2D A.json` / `P71 H2D B.json` — copies of `Bambu PLA Basic @BBL H2D.json` with `nozzle_temperature = 210` / `235` and `nozzle_temperature_initial_layer = 200`.
  - Scratch files (not committed) were under `target/scratch/orca-diff-71/` (later removed by the disk guard's `target/` prune): `gen_models.py`, `run_diff71.py`, `diff71_results.json`, models `cube20.stl` (20×20×10 mm synthetic cube) and `two_tool.3mf` (two 20×20×10 mm cubes at x=30..50 and 70..90, model_settings extruders 1/2).
- **Orca command shape:**
  ```
  "C:\Program Files\OrcaSlicer\orca-slicer.exe" --slice 0 \
    --load-settings "target\orca-vendor\BBL\machine\P71 Dual 0.4 nozzle.json;target\orca-vendor\BBL\process\P71 0.20mm Standard.json" \
    --load-filaments "target\orca-vendor\BBL\filament\P71 H2D A.json[;target\orca-vendor\BBL\filament\P71 H2D B.json]" \
    --arrange 0 --enable-prime-tower=0 --single-extruder-multi-material=0 <case overrides> --outputdir <dir> <model>
  ```
- **Port command shape:**
  ```
  target\debug\pnp_cli.exe slice --model <model> --module-dir modules/core-modules \
    --no-default-module-paths --config <case>/config.json --output <case>/pnp.gcode --no-progress-events
  ```
  Port configs carry `enable_prime_tower = false`, `nozzle_temperature = ["210","235"]`, `nozzle_temperature_initial_layer = ["200","200"]`, the case ooze keys, and (D2–D5) the same speed keys as the Orca side except D5 port uses 40 mm/s vs Orca 16 mm/s to place the per-switch duration in the 15–30 s backtrace window on both engines.
- **Override rationale:** the stock BBL X1C/H2D process presets set `single_extruder_multi_material = 1`, which canonical `Print::validate` rejects with `ooze_prevention = 1`; both sides therefore use the canonical default `single_extruder_multi_material = 0` (out-of-scope deferral) and `enable_prime_tower = 0` so tower M104s do not confound the ooze comparison.

| Case | CLI overrides (both sides) | OrcaSlicer 2.5.1 measured | Port measured | Verdict |
|---|---|---|---|---|
| D1 | `ooze_prevention=0` | 0 cooldown, 0 preheat, 0 removed M104; layer-2 `M104 S210 T0` + `M104 S235 T1 ; set nozzle temperature` | 0 / 0 / 0; layer-2 `M104 T0 S210` + `M104 T1 S235` | Match |
| D2 | `ooze_prevention=1 --standby-temperature-delta -10`, idle `0,0` | 50 cooldowns (`T0 S190`×1, `T0 S200`×24, `T1 S225`×24, final-layer `T1 S0`×1); 52 preheat (1 step, 30–33 s); 0 removed; blocking `M109 S200 T1` / `M109 S210 T0` restores | 50 cooldowns (`T0 S190`×1, `T0 S200`×24, `T1 S225`×25); 50 preheat (1 step, 30–33 s); 0 removed; `M109 T1 S200` / `M109 T0 S210` restores | Match on delta branch and restore; formatting/comment difference is the deferred `set_temperature` item; Orca final-layer S0 line noted below |
| D3 | `ooze_prevention=1 --standby-temperature-delta 0`, idle `150,160` | 50 cooldowns (`T0 S150`×25, `T1 S160`×24, final-layer `T1 S0`×1); 52 preheat; 0 removed; **no blocking post-toolchange `M109`** (only start/template M109s) | 50 cooldowns (`T0 S150`×25, `T1 S160`×25); 50 preheat; 0 removed; blocking `M109 T0 S210` / `M109 T1 S235` after toolchanges | Absolute idle branch matches; blocking restore is the recorded **Rule 4 bugfix divergence** (PnP restores when delta=0 and idle≠0; canonical omits it) |
| D4 | `ooze_prevention=1 --standby-temperature-delta -15`, idle `0,170` | 50 cooldowns (`T0 S185`×1, `T0 S195`×24, `T1 S170`×24, final-layer `T1 S0`×1); 52 preheat; blocking restores present | 50 cooldowns (`T0 S185`×1, `T0 S195`×24, `T1 S170`×25); 50 preheat; blocking restores present | Mixed delta (tool 0) / absolute (tool 1) branch matches |
| D5 | `ooze_prevention=1 --preheat-time 30 --preheat-steps 2` | 36 cooldowns, 14 `; removed M104`, 104 preheat lines — two per switch at ~15 s and ~30 s anchors (e.g. `M104 S235 T1 ; preheat T1 time: 31s` / `16s`) | 7 cooldowns, 43 `; removed M104`, 100 preheat lines — two per switch at ~15 s and ~30 s anchors (e.g. `M104 T1 S235 ; preheat T1 time: 30s` / `15s`) | Two-step backtrace, per-switch preheat pairs, and in-window `;cooldown` suppression match in behaviour; absolute counts differ only because the two engines' tuned speeds place segment times differently around the 30 s window |
| D6 | `ooze_prevention=1 --preheat-time 0` | 50 cooldowns (`T0 S195`, `T0 S205`, `T1 S230`, plus final-layer `T1 S0`); 0 preheat; 0 removed; blocking restores present | 50 cooldowns (`T0 S195`, `T0 S205`, `T1 S230`); 0 preheat; 0 removed; blocking restores present | Standby active with preheat gate off matches |
| D7 | single-tool `ooze_prevention=1 --preheat-time 30` | 0 cooldown, 0 preheat, 0 removed | 0 cooldown, 0 preheat, 0 removed | Single-tool `filament_count <= 1` gate matches |

### Deviations and observations

- **Rule 4 bugfix (D3):** canonical `OozePrevention::post_toolchange` checks only `standby_temperature_delta != 0`, so with `standby_temperature_delta = 0` and non-zero incoming `idle_temperature` OrcaSlicer cools the tool and never restores it. PnP restores with blocking `wait: true` (`M109`). Pinned by `idle_temperature_absolute_and_mixed` and `active_nozzle_temp_selects_initial_or_other_by_layer`.
- **Formatting (deferred `GcodeFlavor::set_temperature`):** Orca writes `M104 S150 T0 ; set nozzle temperature ;cooldown` and `M109 S235 T1 ; set nozzle temperature and wait for it to be reached`; PnP writes `M104 T0 S150 ;cooldown` / `M109 T1 S235`. Values, tool ids, and ordering match. Same deferral noted by packet 66.
- **H2D `physical_extruder_map`:** stock H2D has `physical_extruder_map = ["1","0"]`; GCodeProcessor `process_line_T` remaps preheat/cooldown comparison and labels through it. Per packet Scope (Rule 9 deferral) PnP omits this key; the differential used a scratch H2D-derived machine with identity `["0","1"]` so the deferred remap does not mask ooze parity.
- **Final-layer `T1 S0` cooldown (Orca only, D2–D6):** Orca emits one trailing `M104 S0 T1 ; set nozzle temperature ;cooldown` at the final layer's last toolchange; PnP emits the normal per-tool cooldown on every switch (50 total on both sides, 25 per tool in PnP). Not a key-value difference in the packet's ooze logic; noted for a future toolchange/end-of-print parity ticket.
- **Orca preheat line count +2 (D2–D6):** Orca's H2D start-gcode/initial `T0` sequence triggers two start-region preheat insertions in addition to the 50 per-switch lines; PnP's emitter walk starts after the machine start template, which is the recorded `machine_start_gcode` safety property (no backtrace into start G-code). Not a per-switch parity difference.

### Rule 9 deferral candidates (returned unnumbered — orchestrator to assign IDs)

1. `single_extruder_multi_material` gating: `init_ooze_prevention`'s `&& !single_extruder_multi_material`, `GCode::process_layer`'s SEMM skip term, `GCodeProcessor::apply_config`'s `!m_single_extruder_multi_material`, and `Print::validate`'s ooze + SEMM + prime-tower hard error (shared with packet 66 / ticket 119).
2. `printer_notes` / `is_XL_printer` / `M104.1 T<n> P<normal_s> [Q<stealth_s>] S<temp>` dual-cache preheat command (`PrintConfig.cpp::is_XL_printer`, `GCodeProcessor::process_line_T`).
3. `physical_extruder_map` tool remapping in preheat/cooldown (`PrintConfig.cpp::init_fff_params`, `GCodeProcessor::process_line_T` preheat insertion and cooldown replacer).
4. `GCode::_print_first_layer_extruder_temperatures` at `PrintStart` (including its `ooze_prevention` standby drop for non-initial extruders when custom `machine_start_gcode` omits M104/M109/G10).
5. `GcodeFlavor::set_temperature` formatting reconciliation (already tracked as packet 66's deferral: S-before-T ordering, single-extruder T suppression, integer formatting, default `; set nozzle temperature` comment, ` ;cooldown` placement).
6. Orca final-layer `M104 S0 T1 ;cooldown` emission / end-of-print toolchange ordering observed live on D2–D6 (new observation; candidate for a small toolchange-lifecycle parity ticket).
