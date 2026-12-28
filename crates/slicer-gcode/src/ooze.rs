// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source paths: OrcaSlicerDocumented/src/libslic3r/GCode.cpp; OrcaSlicerDocumented/src/libslic3r/GCode/GCodeProcessor.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------

//! Multimaterial ooze prevention and the advance-preheat backtrace injector
//! (packet `orca-feature-gaps_71` / P42).
//!
//! Ports canonical `OozePrevention::pre_toolchange` / `post_toolchange` /
//! `_get_temp` (`GCode.cpp`) and the `GCodeProcessor::post_process`
//! `process_line_T` backtrace (`GCodeProcessor.cpp`, `ExportLines::insert_lines`).

use slicer_ir::GCodeCommand;

use crate::flavor::GcodeFlavor;

/// Resolved ooze-prevention settings read by the emitter.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OozeSettings {
    /// Canonical `ooze_prevention` (`coBool`, default `false`).
    pub enabled: bool,
    /// Canonical `standby_temperature_delta` (`coInt`, default `-5`).
    pub standby_temperature_delta: i64,
    /// Canonical `preheat_time` (`coFloat`, default `30.0`, seconds).
    pub preheat_time: f64,
    /// Canonical `preheat_steps` (`coInt`, default `1`, clamped `>= 1`).
    pub preheat_steps: i64,
}

/// Canonical `OozePrevention::_get_temp` (`GCode.cpp`): the first layer
/// (`layer_num <= 1`) or a zero/absent `nozzle_temperature` falls back to
/// `nozzle_temperature_initial_layer`.
pub fn active_nozzle_temp(
    on_first_layer: bool,
    nozzle_temp: Option<i64>,
    init_temp: Option<i64>,
) -> Option<i64> {
    match (on_first_layer, nozzle_temp) {
        (true, _) | (_, None) | (_, Some(0)) => init_temp,
        (false, Some(temp)) => Some(temp),
    }
}

/// Canonical `OozePrevention::pre_toolchange` (`GCode.cpp`): park the outgoing
/// extruder at its per-filament absolute `idle_temperature` (`idle_temp != 0`)
/// or at `active_temp + standby_delta` when the delta is non-zero. The emitted
/// `Raw` line carries the `;cooldown` marker used by the preheat backtrace.
///
/// Recorded safety clamp: canonical passes the signed `int` sum to an unsigned
/// parameter, which would wrap on a negative sum; this port clamps at `0`.
pub fn pre_toolchange_command(
    flavor: GcodeFlavor,
    outgoing: u32,
    idle_temp: i64,
    standby_delta: i64,
    active_temp: Option<i64>,
) -> Option<GCodeCommand> {
    let target = if idle_temp != 0 {
        idle_temp
    } else if standby_delta != 0 {
        (active_temp? + standby_delta).max(0)
    } else {
        return None;
    };
    let command = flavor
        .set_temperature(outgoing, target as f32, false)
        .trim_end_matches('\n')
        .to_string();
    Some(GCodeCommand::Raw {
        text: format!("{command} ;cooldown"),
    })
}

/// Canonical `OozePrevention::post_toolchange` (`GCode.cpp`) with the recorded
/// Rule 4 bugfix divergence: canonical restores the incoming extruder only
/// when `standby_temperature_delta != 0`, which leaves a tool parked through a
/// non-zero absolute `idle_temperature` permanently cold when the delta is
/// zero. This port restores whenever either the delta or the incoming
/// `idle_temperature` is non-zero, using a blocking `wait: true` command.
pub fn post_toolchange_command(
    incoming: u32,
    idle_temp: i64,
    standby_delta: i64,
    active_temp: Option<i64>,
) -> Option<GCodeCommand> {
    if standby_delta == 0 && idle_temp == 0 {
        return None;
    }
    let target = active_temp?;
    Some(GCodeCommand::Temperature {
        tool: incoming,
        celsius: target as f32,
        wait: true,
    })
}

/// Whether `cmd` is a start-of-print barrier that terminates a preheat
/// backtrace: an in-stream `G28`, `G29`, `PRINT_START`, or `START_PRINT`
/// command (case-insensitive leading command token; canonical
/// `ExportLines::insert_lines` `is_start_pos`).
pub fn is_start_barrier(cmd: &GCodeCommand) -> bool {
    let GCodeCommand::Raw { text } = cmd else {
        return false;
    };
    let Some(verb) = text.split_whitespace().next() else {
        return false;
    };
    ["G28", "G29", "PRINT_START", "START_PRINT"]
        .iter()
        .any(|barrier| verb.eq_ignore_ascii_case(barrier))
}

/// Whether a raw G-code line is a `;cooldown` standby command targeting
/// `tool`: the leading verb is `M104` or `G10`, the text contains `cooldown`,
/// and its `T` (or `P`) numeric parameter equals `tool`. Mirrors canonical
/// `process_line_T`'s `line_replacer` (`GCodeProcessor.cpp`).
pub fn cooldown_matches_tool(text: &str, tool: u32) -> bool {
    if !text.contains("cooldown") {
        return false;
    }
    let mut tokens = text.split_whitespace();
    let Some(verb) = tokens.next() else {
        return false;
    };
    if !(verb.eq_ignore_ascii_case("M104") || verb.eq_ignore_ascii_case("G10")) {
        return false;
    }
    for token in tokens {
        if token.starts_with(';') {
            break;
        }
        let parameter = token
            .strip_prefix('T')
            .or_else(|| token.strip_prefix('t'))
            .or_else(|| token.strip_prefix('P'))
            .or_else(|| token.strip_prefix('p'));
        if let Some(value) = parameter {
            if value.parse::<i64>().ok() == Some(i64::from(tool)) {
                return true;
            }
        }
    }
    false
}

/// Advance-preheat backtrace injector (canonical
/// `GCodeProcessor::post_process` `process_line_T` +
/// `ExportLines::insert_lines` + `ExportLines::Backtrace::time_step`).
///
/// `commands` and `elapsed` must be 1:1 (the cumulative timeline produced by
/// [`crate::estimator::estimate_print_with_elapsed`]); inserted preheat lines
/// splice the anchor's timestamp into `elapsed` so downstream `M73` timestamps
/// stay aligned. `tool_temps(tool, on_first_layer)` supplies the target nozzle
/// temperature; a `None` or non-positive value skips backtracing for that
/// toolchange.
pub fn inject_ooze_preheat(
    commands: &mut Vec<GCodeCommand>,
    elapsed: &mut Vec<f64>,
    settings: &OozeSettings,
    filament_count: usize,
    flavor: GcodeFlavor,
    tool_temps: impl Fn(u32, bool) -> Option<i64>,
) {
    let filament_count = filament_count.max(1);
    if !(settings.enabled && settings.preheat_time > 0.0 && filament_count > 1) {
        return;
    }
    let steps = settings.preheat_steps.max(1) as usize;
    let time_step = settings.preheat_time / (steps as f64);
    let mut out: Vec<(GCodeCommand, f64)> = Vec::with_capacity(commands.len());
    let mut current_layer_num: u32 = 0;
    for (index, command) in commands.drain(..).enumerate() {
        let t_now = elapsed.get(index).copied().unwrap_or(0.0);
        let is_layer_change = matches!(
            &command,
            GCodeCommand::Raw { text } if text == ";LAYER_CHANGE"
        );
        if is_layer_change {
            current_layer_num += 1;
            out.push((command, t_now));
            continue;
        }
        if let GCodeCommand::ToolChange { to, .. } = &command {
            let to = *to;
            let target = tool_temps(to, current_layer_num <= 1).filter(|temp| *temp > 0);
            if let Some(target_temp) = target {
                let mut rev_offset: usize = 0;
                let mut last_time_insertion: Option<f64> = None;
                for step_idx in 0..steps {
                    if out.is_empty() || rev_offset >= out.len() {
                        break;
                    }
                    let start_pos = out.len() - 1 - rev_offset;
                    let backtrace_time_i = ((step_idx + 1) as f64) * time_step;
                    let time_threshold_i = t_now - backtrace_time_i;
                    let mut pos = Some(start_pos);
                    let mut stopped: Option<usize> = None;
                    let mut hit_barrier = false;
                    while let Some(p) = pos {
                        if out[p].1 <= time_threshold_i {
                            stopped = Some(p);
                            break;
                        }
                        if let GCodeCommand::ToolChange { to: prev, .. } = &out[p].0 {
                            if *prev == to {
                                stopped = Some(p);
                                hit_barrier = true;
                                break;
                            }
                        }
                        if is_start_barrier(&out[p].0) {
                            stopped = Some(p);
                            hit_barrier = true;
                            break;
                        }
                        if let GCodeCommand::Raw { text } = &mut out[p].0 {
                            if cooldown_matches_tool(text, to) {
                                *text = "; removed M104".to_string();
                            }
                        }
                        pos = p.checked_sub(1);
                    }
                    // Walked past index 0 (canonical `rev_it == m_lines.rend()`):
                    // stop without inserting.
                    let Some(stopped) = stopped else {
                        break;
                    };
                    // Met the previous occurrence of the same toolchange or a
                    // start barrier: stop without inserting.
                    if hit_barrier {
                        break;
                    }
                    if stopped != start_pos && last_time_insertion != Some(out[stopped].1) {
                        let insert_time = out[stopped].1;
                        let time_diff_s = (t_now - insert_time).round() as i64;
                        let text = format!(
                            "{} ; preheat T{} time: {}s",
                            flavor
                                .set_temperature(to, target_temp as f32, false)
                                .trim_end_matches('\n'),
                            to,
                            time_diff_s
                        );
                        let insert_pos = stopped + 1;
                        out.insert(insert_pos, (GCodeCommand::Raw { text }, insert_time));
                        rev_offset = out.len() - insert_pos;
                        last_time_insertion = Some(insert_time);
                    }
                }
            }
        }
        out.push((command, t_now));
    }
    let (new_commands, new_elapsed) = out.into_iter().unzip();
    *commands = new_commands;
    *elapsed = new_elapsed;
}
