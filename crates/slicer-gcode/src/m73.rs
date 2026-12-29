// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source paths: OrcaSlicerDocumented/src/libslic3r/GCode/GCodeProcessor.cpp; OrcaSlicerDocumented/src/libslic3r/GCode.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------

//! M73 progress injection and filament/time comment block for the G-code
//! serializer (packet 175, Step 2).

use crate::estimator::PrintEstimate;
use slicer_ir::{GCodeCommand, GCodeIR};

/// Inserts M73 progress pairs at layer boundaries and at the stream ends.
pub fn inject_m73(gcode_ir: &mut GCodeIR, elapsed_s: &[f64]) {
    let total = elapsed_s.last().copied().unwrap_or(0.0);
    if total <= 0.0 {
        return;
    }

    let total_min = (total / 60.0).round() as u32;
    let commands = std::mem::take(&mut gcode_ir.commands);
    let layer_changes = commands
        .iter()
        .filter(|command| {
            matches!(
                command,
                GCodeCommand::Raw { text } if text == ";LAYER_CHANGE"
            )
        })
        .count();
    let mut injected = Vec::with_capacity(commands.len() + 2 * (1 + layer_changes + 1));

    injected.push(GCodeCommand::Raw {
        text: format!("M73 P0 R{total_min}"),
    });
    injected.push(GCodeCommand::Raw {
        text: format!("M73 Q0 S{total_min}"),
    });

    let mut last_emitted = Some((0_u8, total_min));
    for (index, command) in commands.into_iter().enumerate() {
        let is_layer_change = matches!(
            &command,
            GCodeCommand::Raw { text } if text == ";LAYER_CHANGE"
        );
        injected.push(command);

        if is_layer_change {
            let elapsed = elapsed_s[index];
            let pct = ((elapsed / total) * 100.0).round().clamp(0.0, 100.0) as u8;
            let remaining_min = ((total - elapsed) / 60.0).round() as u32;
            if last_emitted != Some((pct, remaining_min)) {
                injected.push(GCodeCommand::Raw {
                    text: format!("M73 P{pct} R{remaining_min}"),
                });
                injected.push(GCodeCommand::Raw {
                    text: format!("M73 Q{pct} S{remaining_min}"),
                });
                last_emitted = Some((pct, remaining_min));
            }
        }
    }

    injected.push(GCodeCommand::Raw {
        text: "M73 P100 R0".to_string(),
    });
    injected.push(GCodeCommand::Raw {
        text: "M73 Q100 S0".to_string(),
    });
    gcode_ir.commands = injected;
}

/// Builds the filament and estimated-time comment block for a print estimate.
///
/// `filament_densities` is the per-filament `filament_density` list (Orca
/// `coFloats`), indexed by tool id like canonical `Extruder::filament_density`.
/// Empty means unconfigured, which omits the `filament used [g]` line entirely.
///
/// `filament_costs` is the per-filament `filament_cost` list (Orca `coFloats`,
/// money/kg), indexed the same way (`Extruder::filament_cost`). The
/// `; filament cost =` / `; total filament cost =` lines follow canonical
/// `DoExport::update_print_stats_and_format_filament_stats` (`GCode.cpp`):
/// a tool's cost `= filament_weight * filament_cost * 0.001` is appended only
/// under the nested guard `filament_weight > 0. && filament_cost > 0.`, skipped
/// tools keep their slot as `0.00` (canonical `append`'s zero gap fill), and
/// the line exists only when some tool passed the guard — so an unauthored or
/// all-zero cost list omits both lines (the canonical default `{ 0. }`).
pub fn filament_stats_comment_block(
    estimate: &PrintEstimate,
    filament_densities: &[f64],
    filament_costs: &[f64],
) -> Vec<GCodeCommand> {
    filament_stats_comment_block_with_time_cost(estimate, filament_densities, filament_costs, 0.0)
}

/// Builds the filament and estimated-time comment block, optionally appending
/// the PnP printer-cost footer line when `time_cost > 0`.
///
/// `time_cost` is the canonical `time_cost` scalar in money per hour. The
/// value follows canonical `GCode::update_print_estimated_stats` (`GCode.cpp`)
/// verbatim: `time_cost * (total_time_s / 3600.0)`, formatted to two decimals.
/// The `; printer cost =` label is PnP-invented — canonical prices the hour
/// into the stats-dialog total and emits no such footer label (DEV-260(b)).
/// The line is omitted at `time_cost <= 0.0`, so the default footer block and
/// every existing caller stay byte-identical.
pub fn filament_stats_comment_block_with_time_cost(
    estimate: &PrintEstimate,
    filament_densities: &[f64],
    filament_costs: &[f64],
    time_cost: f64,
) -> Vec<GCodeCommand> {
    // Per-tool filament weight in grams (canonical `filament_weight =
    // extruded_volume * filament_density * 0.001` in
    // `DoExport::update_print_stats_and_format_filament_stats`, `GCode.cpp`).
    // A short list falls back to the first entry rather than dropping the tool.
    let weight_grams = |tool: u32, volume_mm3: f64| -> f64 {
        let density = filament_densities
            .get(tool as usize)
            .or_else(|| filament_densities.first())
            .copied()
            .unwrap_or_default();
        volume_mm3 / 1000.0 * density
    };

    let lengths = estimate
        .filament_length_mm
        .values()
        .map(|value| format!("{value:.2}"))
        .collect::<Vec<_>>()
        .join(", ");
    let volumes = estimate
        .extruded_volume_mm3
        .values()
        .map(|value| format!("{:.2}", value / 1000.0))
        .collect::<Vec<_>>()
        .join(", ");

    let mut lines = vec![
        GCodeCommand::Raw {
            text: format!("; filament used [mm] = {lengths}"),
        },
        GCodeCommand::Raw {
            text: format!("; filament used [cm3] = {volumes}"),
        },
    ];

    if !filament_densities.is_empty() {
        // Each tool is priced with its own filament's density, canonical
        // `Extruder::filament_density`.
        let grams = estimate
            .extruded_volume_mm3
            .iter()
            .map(|(tool, value)| format!("{:.2}", weight_grams(*tool, *value)))
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(GCodeCommand::Raw {
            text: format!("; filament used [g] = {grams}"),
        });
    }

    if !filament_costs.is_empty() {
        // Canonical appends `filament_cost = filament_weight *
        // extruder.filament_cost() * 0.001` only under `filament_weight > 0. &&
        // filament_cost > 0.` and zero-fills the skipped tools' slots;
        // `; total filament cost =` accumulates exactly the appended (unrounded)
        // values (`DoExport::update_print_stats_and_format_filament_stats`,
        // `GCode.cpp`).
        let priced: Vec<f64> = estimate
            .extruded_volume_mm3
            .iter()
            .map(|(tool, value)| {
                let cost = filament_costs
                    .get(*tool as usize)
                    .or_else(|| filament_costs.first())
                    .copied()
                    .unwrap_or_default();
                let grams = weight_grams(*tool, *value);
                if grams > 0.0 && cost > 0.0 {
                    grams * cost * 0.001
                } else {
                    0.0
                }
            })
            .collect();
        if priced.iter().any(|value| *value > 0.0) {
            let values = priced
                .iter()
                .map(|value| format!("{value:.2}"))
                .collect::<Vec<_>>()
                .join(", ");
            lines.push(GCodeCommand::Raw {
                text: format!("; filament cost = {values}"),
            });
            let total: f64 = priced.iter().sum();
            lines.push(GCodeCommand::Raw {
                text: format!("; total filament cost = {total:.2}"),
            });
        }
    }

    if time_cost > 0.0 {
        // Canonical `GCode::update_print_estimated_stats`:
        // `total_cost += config.time_cost.getFloat() * (normal_print_time/3600.0)`.
        let printer_cost = time_cost * (estimate.total_time_s / 3600.0);
        lines.push(GCodeCommand::Raw {
            text: format!("; printer cost = {printer_cost:.2}"),
        });
    }

    lines.push(GCodeCommand::Raw {
        text: format!(
            "; estimated printing time (normal mode) = {}",
            format_time_dhms(estimate.total_time_s)
        ),
    });
    lines
}

fn format_time_dhms(s: f64) -> String {
    if s < 1.0 {
        return format!("{s:.2}s");
    }

    let days = (s / 86_400.0).floor() as u32;
    let hours = ((s % 86_400.0) / 3_600.0).floor() as u32;
    let minutes = ((s % 3_600.0) / 60.0).floor() as u32;
    let seconds = (s % 60.0).floor() as u32;
    let mut parts = Vec::new();
    if days != 0 {
        parts.push(format!("{days}d"));
    }
    if days != 0 || hours != 0 {
        parts.push(format!("{hours}h"));
    }
    if days != 0 || hours != 0 || minutes != 0 {
        parts.push(format!("{minutes}m"));
    }
    parts.push(format!("{seconds}s"));
    parts.join(" ")
}
