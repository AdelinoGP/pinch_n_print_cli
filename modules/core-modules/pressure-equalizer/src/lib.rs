// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/GCode/PressureEqualizer.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Canonical `PressureEqualizer` (`PostPass::GCodePostProcess`).
//!
//! Port of `GCode/PressureEqualizer.cpp`: limits how fast the *volumetric*
//! extrusion rate may change between consecutive extruding segments. The
//! limiter runs a backward pass (decelerate early enough before a slower
//! successor) and a forward pass (accelerate late enough after a slower
//! predecessor) over a sliding window, then rewrites the affected `Move`
//! commands with a lowered `F` and, when the change is non-trivial, splits a
//! long move into several shorter ones so the transition is spread over
//! distance instead of happening inside one segment.
//!
//! Differences from canonical, all recorded in the packet's divergence list:
//!
//! - The typed `GCodeCommand` stream replaces canonical's `GCodeReader` text
//!   re-parsing and its one-layer look-behind delay: the whole stream is
//!   visible at once and `Move.e` is always an absolute position, so `dE` is
//!   exact in both `M82` and `M83` serialization modes.
//! - `adjustable_flow` is always on. PnP has no `;_EXTRUDE_SET_SPEED`
//!   sequential-object dimmer blocks, so every non-skipped extrusion is
//!   adjustable and no `;_EXTRUDE_END` / `;_EXTRUDE_SET_SPEED` marker lines are
//!   emitted (the typed stream carries no in-band markers).
//! - The volumetric rate is computed without the filament cross-section
//!   (`A_filament * F * |dE| / |dXYZ|`). Every consumer divides by the same
//!   per-line rate, so a constant cross-section cancels exactly; per-tool
//!   `filament_diameter` vectors are not modeled.
//! - `extrusion_rate_smoothing_external_perimeter_only` admits
//!   `ExtrusionRole::OuterWall` and `ExtrusionRole::OverhangPerimeter`,
//!   matching canonical `adjust_volumetric_rate`'s `erExternalPerimeter` /
//!   `erOverhangPerimeter` gate.

#![warn(missing_docs)]
#![warn(unused_imports)]

use std::sync::atomic::{AtomicU64, Ordering};

use slicer_ir::{ConfigValue, ConfigView, ExtrusionRole, GCodeCommand};
use slicer_sdk::error::ModuleError;
use slicer_sdk::postpass_builders::{GcodeMoveCmd, GcodeOutputBuilder};
use slicer_sdk::traits::PostpassModule;

/// Canonical `max_look_back_limit`: how many lines back the limiter may walk.
const MAX_LOOK_BACK_LIMIT: usize = 128;

/// Canonical `max_ignored_gap_between_extruding_segments`, in mm.
///
/// A non-extruding XY travel shorter than this is treated as part of one
/// continuous extrusion (residual nozzle pressure survives it); a longer one
/// ends the segment.
const MAX_IGNORED_GAP_BETWEEN_EXTRUDING_SEGMENTS: f32 = 3.0;

/// Canonical `NON_TRIVIAL_RATE_DELTA`, in mm³/min.
///
/// Below this change the limiter emits a single move with a retimed `F`
/// instead of splitting it — a speed change smaller than this is invisible in
/// the printed part but not in the file size.
const NON_TRIVIAL_RATE_DELTA: f32 = 10.0;

/// Canonical `push_line_to_output` floor: 1 mm/s is the minimum feedrate, and
/// speed changes are quantized to whole mm/s.
const MIN_FEEDRATE_MM_MIN: f32 = 60.0;

/// Role the limiter never touches (canonical zeroes its slope in the
/// constructor so "don't regulate the pressure before and after ironing"
/// holds for both passes).
const fn is_ironing(role: &ExtrusionRole) -> bool {
    matches!(role, ExtrusionRole::Ironing)
}

/// Roles the limiter never retimes (canonical `adjust_volumetric_rate`'s
/// `erBridgeInfill` / `erIroning` skip list).
const fn is_never_adjustable(role: &ExtrusionRole) -> bool {
    matches!(role, ExtrusionRole::BridgeInfill | ExtrusionRole::Ironing)
}

/// Canonical `GCodeLine`: one command plus the volumetric-rate bookkeeping the
/// limiter needs. Positions are `[x, y, z, e, f]` in mm / mm·min⁻¹.
#[derive(Debug, Clone)]
struct Line {
    command: GCodeCommand,
    pos_start: [f32; 5],
    pos_end: [f32; 5],
    /// Axis found on the command: X, Y, Z, E. `F` is tracked in `pos_end[4]`.
    provided: [bool; 4],
    role: ExtrusionRole,
    /// Volumetric extrusion rate of this segment (canonical
    /// `volumetric_extrusion_rate`), mm³/min.
    rate: f32,
    rate_start: f32,
    rate_end: f32,
    modified: bool,
    slope_positive: f32,
    slope_negative: f32,
}

impl Line {
    /// A non-extruding line at the current position (travel, retract, raw,
    /// fan, temperature, toolchange, comment, `G92`, ...).
    fn other(command: &GCodeCommand, position: [f32; 5]) -> Self {
        Self {
            command: command.clone(),
            pos_start: position,
            pos_end: position,
            provided: [false; 4],
            role: ExtrusionRole::Custom(String::new()),
            rate: 0.0,
            rate_start: 0.0,
            rate_end: 0.0,
            modified: false,
            slope_positive: 0.0,
            slope_negative: 0.0,
        }
    }

    /// Canonical `GCodeLine::dist_xy2`.
    fn dist_xy2(&self) -> f32 {
        let dx = self.pos_end[0] - self.pos_start[0];
        let dy = self.pos_end[1] - self.pos_start[1];
        dx * dx + dy * dy
    }

    /// Canonical `GCodeLine::dist_xy`.
    fn dist_xy(&self) -> f32 {
        self.dist_xy2().sqrt()
    }

    /// Canonical `GCodeLine::dist_xyz`.
    fn dist_xyz(&self) -> f32 {
        let dz = self.pos_end[2] - self.pos_start[2];
        (self.dist_xy2() + dz * dz).sqrt()
    }

    /// Canonical `GCodeLine::feedrate`.
    fn feedrate(&self) -> f32 {
        self.pos_end[4]
    }

    /// Canonical `GCodeLine::extruding`: moving in XY while depositing.
    fn extruding(&self) -> bool {
        self.dist_xy2() > 0.0 && self.pos_end[3] > self.pos_start[3]
    }

    /// Canonical `GCodeLine::volumetric_correction_avg`, capped at 0.05..=1.
    fn volumetric_correction_avg(&self) -> f32 {
        let avg = 0.5 * (self.rate_start + self.rate_end) / self.rate;
        if avg < 0.05 {
            0.05
        } else {
            avg
        }
    }
}

/// Counters for the `slicer:plugin-pages` `"status"` page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LastRunStats {
    /// Extruding moves whose start or end volumetric rate was rewritten.
    pub smoothed_moves: u64,
    /// Extra `Move` commands the splitting produced (emitted − consumed).
    pub split_moves: u64,
}

static LAST_SMOOTHED_MOVES: AtomicU64 = AtomicU64::new(0);
static LAST_SPLIT_MOVES: AtomicU64 = AtomicU64::new(0);
/// Effective config of the most recent run, packed for the status page:
/// `[enabled as u64, slope bits, segment-length bits, external-only as u64]`.
static LAST_ENABLED: AtomicU64 = AtomicU64::new(0);
static LAST_SLOPE_BITS: AtomicU64 = AtomicU64::new(0);
static LAST_SEGMENT_LENGTH_BITS: AtomicU64 = AtomicU64::new(0);
static LAST_EXTERNAL_ONLY: AtomicU64 = AtomicU64::new(0);

/// Stats of the most recent `run_gcode_postprocess` call in this process.
///
/// The `slicer:plugin-pages/pages.page-data` export is a static function with
/// no module instance, so the counters live in process-wide atomics rather
/// than on [`PressureEqualizer`].
#[must_use]
pub fn last_run_stats() -> LastRunStats {
    LastRunStats {
        smoothed_moves: LAST_SMOOTHED_MOVES.load(Ordering::Relaxed),
        split_moves: LAST_SPLIT_MOVES.load(Ordering::Relaxed),
    }
}

fn record_run_stats(stats: LastRunStats) {
    LAST_SMOOTHED_MOVES.store(stats.smoothed_moves, Ordering::Relaxed);
    LAST_SPLIT_MOVES.store(stats.split_moves, Ordering::Relaxed);
}

fn status_json(enabled: bool, slope: f32, segment_length: f32, external_only: bool) -> String {
    let stats = last_run_stats();
    format!(
        "{{\"module\":\"com.core.pressure-equalizer\",\"enabled\":{enabled},\"slope\":{slope},\
         \"segment_length\":{segment_length},\"external_only\":{external_only},\
         \"last_run\":{{\"smoothed_moves\":{},\"split_moves\":{}}}}}",
        stats.smoothed_moves, stats.split_moves,
    )
}

/// Compact JSON for `slicer:plugin-pages/pages.page-data("status", _)`.
///
/// Reports the effective config of the **most recent** run in this process plus
/// that run's counters: the page export is static and has no module instance to
/// read a live config from.
#[must_use]
pub fn status_page_json() -> String {
    status_json(
        LAST_ENABLED.load(Ordering::Relaxed) != 0,
        f32::from_bits(LAST_SLOPE_BITS.load(Ordering::Relaxed) as u32),
        f32::from_bits(LAST_SEGMENT_LENGTH_BITS.load(Ordering::Relaxed) as u32),
        LAST_EXTERNAL_ONLY.load(Ordering::Relaxed) != 0,
    )
}

/// The PressureEqualizer module.
pub struct PressureEqualizer {
    /// Canonical `max_volumetric_extrusion_rate_slope`, mm³/s². `<= 0` disables
    /// the stage entirely.
    slope: f32,
    /// Canonical `m_max_volumetric_extrusion_rate_slope_positive`/`_negative`
    /// after the `* 60 * 60` conversion to mm³/min².
    slope_mm3_per_min2: f32,
    /// Canonical `m_max_segment_length`, mm.
    max_segment_length: f32,
    /// Canonical `m_extrusion_rate_smoothing_external_perimeter_only`.
    external_perimeter_only: bool,
}

impl PressureEqualizer {
    /// Whether the limiter will touch the stream at all.
    #[must_use]
    pub fn enabled(&self) -> bool {
        self.slope > 0.0
    }

    /// The effective configuration plus the last run's counters, as compact
    /// JSON for the `slicer:plugin-pages` `"status"` page.
    #[must_use]
    pub fn status_json(&self) -> String {
        status_json(
            self.enabled(),
            self.slope,
            self.max_segment_length,
            self.external_perimeter_only,
        )
    }

    /// Publish this instance's effective config for the static `"status"` page.
    fn record_effective_config(&self) {
        LAST_ENABLED.store(u64::from(self.enabled()), Ordering::Relaxed);
        LAST_SLOPE_BITS.store(u64::from(self.slope.to_bits()), Ordering::Relaxed);
        LAST_SEGMENT_LENGTH_BITS.store(
            u64::from(self.max_segment_length.to_bits()),
            Ordering::Relaxed,
        );
        LAST_EXTERNAL_ONLY.store(u64::from(self.external_perimeter_only), Ordering::Relaxed);
    }

    /// Canonical `adjust_volumetric_rate`'s skip list, minus the
    /// `adjustable_flow` term (always true here; see the module docs).
    fn never_adjustable(&self, role: &ExtrusionRole) -> bool {
        is_never_adjustable(role)
            || (self.external_perimeter_only
                && !matches!(
                    role,
                    ExtrusionRole::OuterWall | ExtrusionRole::OverhangPerimeter
                ))
    }

    /// Build the [`Line`] array the limiter works on (canonical
    /// `PressureEqualizer::process_layer`'s line parser).
    fn parse_lines(&self, commands: &[GCodeCommand]) -> Vec<Line> {
        let mut position = [0.0f32; 5];
        let mut lines = Vec::with_capacity(commands.len());
        for command in commands {
            match command {
                GCodeCommand::Move {
                    x,
                    y,
                    z,
                    e,
                    f,
                    role,
                } => {
                    let mut line = Line::other(command, position);
                    let mut new_pos = position;
                    let mut changed = [false; 5];
                    for (axis, value) in [(0usize, x), (1, y), (2, z), (3, e), (4, f)] {
                        if let Some(value) = value {
                            if axis < 4 {
                                line.provided[axis] = true;
                            }
                            new_pos[axis] = *value;
                            changed[axis] = *value != position[axis];
                        }
                    }
                    line.role = role.clone();
                    // Canonical `PressureEqualizer::process_line`, `case 0/1`:
                    // `changed[3]` (E) decides retract / unretract / extrude;
                    // `Move.e` is an absolute position in both serialization
                    // modes, so this is the same arithmetic for `M82` and
                    // `M83` streams.
                    if changed[3]
                        && new_pos[3] > position[3]
                        && (changed[0] || changed[1] || changed[2])
                    {
                        // Changing direction / rate of extrude: `changed[4]` is
                        // not required, so a missing `F` inherits the previous
                        // feedrate, exactly like canonical's `m_current_pos[4]`.
                        // (A pure E increase is an unretract: no rate.)
                        let mut diff = [0.0f32; 4];
                        for axis in 0..4 {
                            diff[axis] = new_pos[axis] - position[axis];
                        }
                        let len2 = diff[0] * diff[0] + diff[1] * diff[1] + diff[2] * diff[2];
                        if len2 > 0.0 {
                            let rate = new_pos[4] * (diff[3] * diff[3] / len2).sqrt();
                            line.rate = rate;
                            line.rate_start = rate;
                            line.rate_end = rate;
                        }
                    }
                    line.pos_end = new_pos;
                    position = new_pos;
                    lines.push(line);
                }
                GCodeCommand::Raw { text } => {
                    // Canonical `case 92`: a logical position reset moves the E
                    // origin without moving the machine, so `dE` of the next
                    // extrude must be measured from the new value.
                    if let Some(axes) = parse_g92_axes(text) {
                        for (axis, value) in axes {
                            position[axis] = value;
                        }
                    }
                    let mut line = Line::other(command, position);
                    line.pos_end = position;
                    lines.push(line);
                }
                _ => lines.push(Line::other(command, position)),
            }
        }
        lines
    }

    /// Port of canonical `PressureEqualizer::process_layer`'s segment scan plus
    /// `adjust_volumetric_rate`.
    fn adjust(&self, lines: &mut [Line]) {
        if lines.len() < 2 {
            return;
        }
        let mut idx_end_current_extrusion = 0usize;
        while idx_end_current_extrusion < lines.len() {
            let Some(offset) = lines[idx_end_current_extrusion..]
                .iter()
                .position(Line::extruding)
            else {
                break;
            };
            let idx_begin_current_extrusion = idx_end_current_extrusion + offset;
            idx_end_current_extrusion = idx_begin_current_extrusion;

            loop {
                // End of the current continuous extrusion run.
                let just_after_end = lines[idx_end_current_extrusion..]
                    .iter()
                    .position(|line| !line.extruding())
                    .map(|offset| idx_end_current_extrusion + offset);
                match just_after_end {
                    Some(next) => {
                        idx_end_current_extrusion = next.saturating_sub(1);
                    }
                    None => idx_end_current_extrusion = lines.len() - 1,
                }
                let continuation =
                    self.advance_segment_beyond_small_gap(lines, idx_end_current_extrusion);
                if continuation > idx_end_current_extrusion {
                    idx_end_current_extrusion = continuation;
                    continue;
                }
                break;
            }

            for i in idx_begin_current_extrusion..idx_end_current_extrusion {
                let start = i.saturating_sub(MAX_LOOK_BACK_LIMIT);
                let start = start.max(idx_begin_current_extrusion);
                self.adjust_volumetric_rate(lines, start, i);
            }
            idx_end_current_extrusion += 1;
        }
    }

    /// Canonical `PressureEqualizer::advance_segment_beyond_small_gap`.
    fn advance_segment_beyond_small_gap(&self, lines: &[Line], idx_orig: usize) -> usize {
        let mut distance_traveled = 0.0f64;
        for idx in idx_orig + 1..lines.len() {
            if lines[idx].extruding() {
                return idx;
            }
            distance_traveled += f64::from(lines[idx].dist_xy());
            if distance_traveled > f64::from(MAX_IGNORED_GAP_BETWEEN_EXTRUDING_SEGMENTS) {
                return idx_orig;
            }
        }
        idx_orig
    }

    /// Canonical `PressureEqualizer::adjust_volumetric_rate`.
    ///
    /// Canonical keeps one `feedrate_per_extrusion_role` slot per extrusion
    /// role. Every role carries the same slope here (only ironing is zeroed),
    /// and each inner step writes the *current* line's rate into every slot, so
    /// the whole array collapses to a single scalar: the successor's
    /// `volumetric_extrusion_rate_start` on the backward pass and the
    /// predecessor's `volumetric_extrusion_rate_end` on the forward pass. The
    /// tests pin that equivalence on the canonical two-role fixture
    /// (`OuterWall` → `SparseInfill`).
    fn adjust_volumetric_rate(
        &self,
        lines: &mut [Line],
        first_line_idx: usize,
        last_line_idx: usize,
    ) {
        if last_line_idx.saturating_sub(first_line_idx) < 2 {
            return;
        }
        if last_line_idx == first_line_idx || !lines[last_line_idx].extruding() {
            return;
        }
        let slope = self.slope_mm3_per_min2;

        // ---- Backward pass: decelerate before a slower successor. ----
        let mut line_idx = last_line_idx;
        while line_idx != first_line_idx {
            let mut idx_prev = line_idx - 1;
            while !lines[idx_prev].extruding() && idx_prev != first_line_idx {
                idx_prev -= 1;
            }
            if !lines[idx_prev].extruding() {
                break;
            }
            // Don't decelerate before ironing.
            if is_ironing(&lines[line_idx].role) {
                line_idx = idx_prev;
                continue;
            }
            let rate_succ = lines[line_idx].rate_start;
            line_idx = idx_prev;
            let line = &mut lines[line_idx];
            // Canonical's skip branch resets its local `rate_end` to the line's
            // own value and then still evaluates `rate_start`, which is a no-op
            // for an unmodified segment (`rate_start == rate_end == rate`), so
            // skipping the whole block is equivalent.
            if !self.never_adjustable(&line.role) {
                if line.rate_end > rate_succ {
                    line.rate_end = rate_succ;
                    line.slope_negative = slope;
                    line.modified = true;
                }
                let rate_start = (line.rate_end * line.rate_end
                    + 2.0 * line.rate * line.dist_xyz() * slope / line.feedrate())
                .sqrt();
                if rate_start < line.rate_start {
                    line.rate_start = rate_start;
                    line.slope_negative = slope;
                    line.modified = true;
                }
            }
        }

        // ---- Forward pass: accelerate only after a slower predecessor. ----
        let mut line_idx = first_line_idx;
        while line_idx != last_line_idx {
            let mut idx_next = line_idx + 1;
            while !lines[idx_next].extruding() && idx_next != last_line_idx {
                idx_next += 1;
            }
            if !lines[idx_next].extruding() {
                break;
            }
            // Don't accelerate after ironing.
            if is_ironing(&lines[line_idx].role) {
                line_idx = idx_next;
                continue;
            }
            let rate_prec = lines[line_idx].rate_end;
            line_idx = idx_next;
            let line = &mut lines[line_idx];
            // See the backward pass: the skip branch is a no-op for an
            // unmodified segment, because `rate_start` already equals
            // `rate_end` and the recomputed end can only exceed it.
            if !self.never_adjustable(&line.role) {
                if line.rate_start > rate_prec {
                    line.rate_start = rate_prec;
                    line.slope_positive = slope;
                    line.modified = true;
                }
                let rate_end = (line.rate_start * line.rate_start
                    + 2.0 * line.rate * line.dist_xyz() * slope / line.feedrate())
                .sqrt();
                if rate_end < line.rate_end {
                    line.rate_end = rate_end;
                    line.slope_positive = slope;
                    line.modified = true;
                }
            }
        }
    }

    /// Emit one `Move` for `line` at `new_feedrate` (canonical
    /// `PressureEqualizer::push_line_to_output`, minus the
    /// `;_EXTRUDE_END` / `;_EXTRUDE_SET_SPEED` marker lines the typed stream
    /// does not carry).
    fn push_line_to_output(
        output: &mut GcodeOutputBuilder,
        line: &Line,
        new_feedrate: f32,
    ) -> Result<(), ModuleError> {
        // Canonical sanity check: 1 mm/s is the minimum feedrate, and speed
        // changes are quantized to whole mm/s to keep the file small.
        let new_feedrate = if new_feedrate < MIN_FEEDRATE_MM_MIN {
            MIN_FEEDRATE_MM_MIN
        } else {
            new_feedrate
        };
        let new_feedrate = (new_feedrate / 60.0).round() * 60.0;
        let cmd = GcodeMoveCmd::new(
            line.provided[0].then_some(line.pos_end[0]),
            line.provided[1].then_some(line.pos_end[1]),
            line.provided[2].then_some(line.pos_end[2]),
            Some(line.pos_end[3]),
            Some(new_feedrate),
            line.role.clone(),
        );
        output
            .push_move(cmd)
            .map_err(|message| ModuleError::fatal(1, message))
    }

    /// Canonical `PressureEqualizer::output_gcode_line`.
    ///
    /// Returns the number of `Move` commands emitted for this line.
    fn output_line(
        &self,
        output: &mut GcodeOutputBuilder,
        line: &mut Line,
    ) -> Result<usize, ModuleError> {
        if !line.modified {
            push_verbatim(output, &line.command)?;
            return Ok(if matches!(line.command, GCodeCommand::Move { .. }) {
                1
            } else {
                0
            });
        }

        let length = line.dist_xyz();
        let mut n_segments = if length > 0.0 {
            (length / self.max_segment_length).ceil() as usize
        } else {
            1
        }
        .max(1);

        // Orca: quantize the absolute volumetric-rate step to 1 mm³/min and
        // take the worst of start→end and the two peak arms.
        let mut delta = (line.rate_end - line.rate_start)
            .abs()
            .max((line.rate - line.rate_start).abs())
            .max((line.rate - line.rate_end).abs())
            .round();

        if n_segments == 1 || delta < NON_TRIVIAL_RATE_DELTA {
            let feedrate = line.feedrate() * line.volumetric_correction_avg();
            Self::push_line_to_output(output, line, feedrate)?;
            return Ok(1);
        }

        let original_feedrate = line.feedrate();
        // Update the initial and final feed rate values.
        line.pos_start[4] = line.rate_start * line.pos_end[4] / line.rate;
        line.pos_end[4] = line.rate_end * line.pos_end[4] / line.rate;

        let mut emitted = 0usize;
        // Handle the special case where both start & end rates are below the
        // original rate: an accel-then-decel movement can reach a higher print
        // speed in the middle.
        if line.rate > line.rate_start && line.rate > line.rate_end {
            let original_extrusion =
                f64::from(length) * f64::from(line.rate) / f64::from(original_feedrate);
            let min_steady_extrusion =
                original_extrusion * f64::from(self.max_segment_length) / f64::from(length);
            let max_sloped_extrusion = original_extrusion - min_steady_extrusion;
            let pow2 = |x: f64| x * x;
            let e_2 = pow2(f64::from(line.rate));
            let e0_2 = pow2(f64::from(line.rate_start));
            let e1_2 = pow2(f64::from(line.rate_end));
            let sp = f64::from(line.slope_positive);
            let sn = f64::from(line.slope_negative);
            let sloped_extrusion = if sp > 0.0 && sn > 0.0 {
                (e_2 - e0_2) / 2.0 / sp + (e_2 - e1_2) / 2.0 / sn
            } else {
                f64::INFINITY
            };

            let mut target_max_extrusion_rate = f64::from(line.rate);
            let mut feasible = max_sloped_extrusion > 0.0;
            if feasible && sloped_extrusion > max_sloped_extrusion {
                // Not enough length to accelerate to the original rate;
                // compute the actual feasible peak.
                target_max_extrusion_rate =
                    ((2.0 * max_sloped_extrusion * sp * sn + sn * e0_2 + sp * e1_2) / (sp + sn))
                        .sqrt();
                // Worst case: no room at all for accel-steady-decel — fall back
                // to the single-slope mode below.
                if target_max_extrusion_rate <= f64::from(line.rate_start)
                    || target_max_extrusion_rate <= f64::from(line.rate_end)
                {
                    feasible = false;
                }
            }

            if feasible {
                let peak = target_max_extrusion_rate as f32;
                // Trivial peak change: use the single-slope version instead.
                delta = (peak - line.rate_start)
                    .abs()
                    .min((peak - line.rate_end).abs())
                    .round();
                if delta >= NON_TRIVIAL_RATE_DELTA {
                    let target_max_feedrate = original_feedrate * peak / line.rate;
                    let t_acc = (f64::from(peak) - f64::from(line.rate_start)) / sp;
                    let l_acc = t_acc * f64::from(target_max_feedrate + line.pos_start[4]) / 2.0;
                    let t_dec = (f64::from(peak) - f64::from(line.rate_end)) / sn;
                    let l_dec = t_dec * f64::from(target_max_feedrate + line.pos_end[4]) / 2.0;

                    let pos_end_bak = line.pos_end;
                    let pos_start = line.pos_start;
                    let mut accel_end = line.pos_end;

                    // End of the accel slope (`pos_start` + `t = l_acc / l`),
                    // measured along the whole segment.
                    let t_acc_fraction = (l_acc / f64::from(length)) as f32;
                    for axis in 0..4 {
                        accel_end[axis] = pos_start[axis]
                            + (pos_end_bak[axis] - pos_start[axis]) * t_acc_fraction;
                        line.provided[axis] = true;
                    }
                    n_segments = if l_acc > 0.0 {
                        (l_acc / f64::from(self.max_segment_length)).ceil() as usize
                    } else {
                        1
                    }
                    .max(1);
                    // Canonical interpolates every emitted segment from the
                    // fixed accel-phase start toward the accel-phase end, with
                    // `t = i / nSegments` and the feedrate sampled at the
                    // segment centre.
                    for i in 1..=n_segments {
                        let t = i as f32 / n_segments as f32;
                        for axis in 0..4 {
                            line.pos_end[axis] =
                                pos_start[axis] + (accel_end[axis] - pos_start[axis]) * t;
                            line.provided[axis] = true;
                        }
                        let f = pos_start[4]
                            + (target_max_feedrate - pos_start[4]) * (i as f32 - 0.5)
                                / n_segments as f32;
                        Self::push_line_to_output(output, line, f)?;
                        emitted += 1;
                        line.pos_start = line.pos_end;
                    }

                    // End of the steady segment.
                    let t_steady = ((f64::from(length) - l_dec) / f64::from(length)) as f32;
                    for axis in 0..4 {
                        line.pos_end[axis] =
                            pos_start[axis] + (pos_end_bak[axis] - pos_start[axis]) * t_steady;
                    }
                    Self::push_line_to_output(output, line, target_max_feedrate)?;
                    emitted += 1;
                    line.pos_start = line.pos_end;

                    // Deccel slope, interpolated from the steady-segment end.
                    let mut decel_start = line.pos_end;
                    decel_start[4] = target_max_feedrate;
                    line.pos_start[4] = target_max_feedrate;
                    n_segments = if l_dec > 0.0 {
                        (l_dec / f64::from(self.max_segment_length)).ceil() as usize
                    } else {
                        1
                    }
                    .max(1);
                    for i in 1..=n_segments {
                        let t = i as f32 / n_segments as f32;
                        for axis in 0..4 {
                            line.pos_end[axis] =
                                decel_start[axis] + (pos_end_bak[axis] - decel_start[axis]) * t;
                        }
                        let f = decel_start[4]
                            + (pos_end_bak[4] - decel_start[4]) * (i as f32 - 0.5)
                                / n_segments as f32;
                        Self::push_line_to_output(output, line, f)?;
                        emitted += 1;
                        line.pos_start = line.pos_end;
                    }

                    // Finish the movement exactly on the original end point so
                    // the total E of the group is conserved bit-for-bit.
                    line.pos_end = pos_end_bak;
                    Self::push_line_to_output(output, line, pos_end_bak[4])?;
                    emitted += 1;
                    return Ok(emitted);
                }
            }
        }

        // ---- single_slope_fallback ----
        let accelerating = line.rate_start < line.rate_end;
        let feed_avg = 0.5 * (line.pos_start[4] + line.pos_end[4]);
        let max_slope = if accelerating {
            line.slope_positive
        } else {
            line.slope_negative
        };
        let t_total = if feed_avg > 0.0 {
            line.dist_xyz() / feed_avg
        } else {
            0.0
        };
        let t_acc = if max_slope > 0.0 {
            (line.rate_start - line.rate_end).abs() / max_slope
        } else {
            f32::INFINITY
        };
        let mut l_acc = length;
        let mut l_steady = 0.0f32;
        if t_acc < t_total {
            // Part of the segment need not be speed limited.
            l_acc = t_acc * feed_avg;
            l_steady = length - l_acc;
            if l_steady < 0.5 * self.max_segment_length {
                l_acc = length;
                l_steady = 0.0;
            } else if l_acc > 0.0 {
                n_segments = (l_acc / self.max_segment_length).ceil() as usize;
            }
        }
        n_segments = n_segments.max(1);

        let mut pos_start = line.pos_start;
        let mut pos_end = line.pos_end;
        let mut steady_end: Option<[f32; 4]> = None;
        if l_steady > 0.0 {
            // A steady feed segment will be emitted.
            if accelerating {
                // Prepare the final steady feed rate segment.
                let end2 = [pos_end[0], pos_end[1], pos_end[2], pos_end[3]];
                let t = l_acc / length;
                for axis in 0..4 {
                    pos_end[axis] = pos_start[axis] + (pos_end[axis] - pos_start[axis]) * t;
                    line.provided[axis] = true;
                }
                steady_end = Some(end2);
            } else {
                // Emit the steady feed rate segment first.
                let t = l_steady / length;
                for axis in 0..4 {
                    line.pos_end[axis] = pos_start[axis] + (pos_end[axis] - pos_start[axis]) * t;
                    line.provided[axis] = true;
                }
                Self::push_line_to_output(output, line, pos_start[4])?;
                emitted += 1;

                let new_pos_start_feedrate = pos_start[4];
                line.pos_start = line.pos_end;
                pos_start = line.pos_end;
                line.pos_start[4] = new_pos_start_feedrate;
                pos_start[4] = new_pos_start_feedrate;
            }
        }

        // Split the segment into pieces: every emitted segment interpolates
        // from the fixed split start toward the fixed split end, with the
        // feedrate sampled at the segment centre (`pos_start`/`pos_end` are the
        // locals canonical copied out before the loop).
        for i in 1..n_segments {
            let t = i as f32 / n_segments as f32;
            for axis in 0..4 {
                line.pos_end[axis] = pos_start[axis] + (pos_end[axis] - pos_start[axis]) * t;
                line.provided[axis] = true;
            }
            let f =
                pos_start[4] + (pos_end[4] - pos_start[4]) * (i as f32 - 0.5) / n_segments as f32;
            Self::push_line_to_output(output, line, f)?;
            emitted += 1;
            line.pos_start = line.pos_end;
        }

        match steady_end {
            Some(end2) if accelerating => {
                for axis in 0..4 {
                    line.pos_end[axis] = end2[axis];
                    line.provided[axis] = true;
                }
                Self::push_line_to_output(output, line, pos_end[4])?;
            }
            _ => {
                for axis in 0..4 {
                    line.pos_end[axis] = pos_end[axis];
                    line.provided[axis] = true;
                }
                Self::push_line_to_output(output, line, pos_end[4])?;
            }
        }
        emitted += 1;
        Ok(emitted)
    }
}

/// Push `command` through unchanged, mapping the WIT-only `ExtrusionMode` onto
/// its `M82`/`M83` raw line (the builder has no `ExtrusionMode` variant).
fn push_verbatim(
    output: &mut GcodeOutputBuilder,
    command: &GCodeCommand,
) -> Result<(), ModuleError> {
    let map = |message: String| ModuleError::fatal(1, message);
    match command {
        GCodeCommand::Move {
            x,
            y,
            z,
            e,
            f,
            role,
        } => output
            .push_move(GcodeMoveCmd::new(*x, *y, *z, *e, *f, role.clone()))
            .map_err(map),
        GCodeCommand::Retract {
            length,
            speed,
            mode,
        } => output.push_retract(*length, *speed, *mode).map_err(map),
        GCodeCommand::Unretract {
            length,
            speed,
            mode,
        } => output.push_unretract(*length, *speed, *mode).map_err(map),
        GCodeCommand::FanSpeed { value } => output.push_fan_speed(*value).map_err(map),
        GCodeCommand::Temperature {
            tool,
            celsius,
            wait,
        } => output.push_temperature(*tool, *celsius, *wait).map_err(map),
        GCodeCommand::ToolChange {
            after_entity_index,
            from,
            to,
        } => output
            .push_tool_change(*after_entity_index, *from, *to)
            .map_err(map),
        GCodeCommand::Comment { text } => output.push_comment(text.clone()).map_err(map),
        GCodeCommand::Raw { text } => output.push_raw(text.clone()).map_err(map),
        GCodeCommand::ExtrusionMode { absolute } => {
            // The serializer emits `M82\n` / `M83\n` for `ExtrusionMode`, and
            // `Raw` appends exactly one newline, so the raw form is the same
            // bytes and keeps the disabled path byte-identical.
            output
                .push_raw(if *absolute { "M82" } else { "M83" }.to_string())
                .map_err(map)
        }
    }
}

/// Parse the axis values of a `G92` line (`G92 E0`, `G92 X10 Y20`, ...).
fn parse_g92_axes(text: &str) -> Option<Vec<(usize, f32)>> {
    let trimmed = text.trim();
    let mut words = trimmed.split_whitespace();
    let head = words.next()?;
    if !head.eq_ignore_ascii_case("G92") {
        return None;
    }
    let mut axes = Vec::new();
    for word in words {
        let mut chars = word.chars();
        let axis = chars.next()?.to_ascii_uppercase();
        let index = match axis {
            'X' => 0,
            'Y' => 1,
            'Z' => 2,
            'E' => 3,
            _ => continue,
        };
        let rest = chars.as_str();
        // Canonical `case 92`: a missing value resets the axis to zero.
        let value = if rest.is_empty() {
            0.0
        } else {
            rest.parse::<f32>().ok()?
        };
        axes.push((index, value));
    }
    Some(axes)
}

/// `#[slicer_module]` is deliberately not used here.
///
/// The macro's wasm side can only emit the stock
/// `slicer:postpass-gcode-postprocess/gcode-postprocess-module` world, while this
/// module must be a `slicer:root/gcode-postprocess-plugin` component that exports
/// `slicer:plugin-pages/pages@1.0.0` too. Emitting both would produce two
/// component `export!` blocks in one cdylib. So the native entry below is spelled
/// out in the exact shape the macro generates for a `PostPass::GCodePostProcess`
/// module, and `wit-guest/src/lib.rs` owns the component's single `export!`.
impl PostpassModule for PressureEqualizer {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        let slope = config.require_float("max_volumetric_extrusion_rate_slope")? as f32;
        if !slope.is_finite() || slope < 0.0 {
            return Err(ModuleError::fatal(
                1,
                format!(
                    "config key 'max_volumetric_extrusion_rate_slope' must be finite and >= 0, got {slope}"
                ),
            ));
        }
        let segment_length =
            config.require_float("max_volumetric_extrusion_rate_slope_segment_length")? as f32;
        if !segment_length.is_finite() || !(0.5..=5.0).contains(&segment_length) {
            return Err(ModuleError::fatal(
                1,
                format!(
                    "config key 'max_volumetric_extrusion_rate_slope_segment_length' must be within 0.5..=5.0 mm, got {segment_length}"
                ),
            ));
        }
        // Strict variant check: canonical's `coBool` is a typed config value,
        // and a string spelling here would silently turn a typo ("yesplease")
        // into a truthy switch, so a non-bool variant is a config defect.
        let external_perimeter_only = match config
            .get("extrusion_rate_smoothing_external_perimeter_only")
        {
            Some(ConfigValue::Bool(value)) => *value,
            Some(other) => {
                return Err(ModuleError::fatal(
                    1,
                    format!(
                        "config key 'extrusion_rate_smoothing_external_perimeter_only' must be a bool, got {other:?}"
                    ),
                ))
            }
            None => {
                return Err(ModuleError::fatal(
                    1,
                    "config key 'extrusion_rate_smoothing_external_perimeter_only' is missing"
                        .to_string(),
                ))
            }
        };

        Ok(Self {
            slope,
            // Canonical `PressureEqualizer::PressureEqualizer`:
            // `slope (mm^3/s^2) * 60 * 60` → mm^3/min^2.
            slope_mm3_per_min2: slope * 60.0 * 60.0,
            max_segment_length: segment_length,
            external_perimeter_only,
        })
    }

    fn run_gcode_postprocess(
        &self,
        commands: &[GCodeCommand],
        output: &mut GcodeOutputBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        // Master gate (`slope <= 0`): the stage does not exist. Every command
        // is re-emitted verbatim, so `postpass_preserves_kinematics` stays true.
        if !self.enabled() {
            self.record_effective_config();
            for command in commands {
                push_verbatim(output, command)?;
            }
            record_run_stats(LastRunStats::default());
            return Ok(());
        }

        self.record_effective_config();
        let mut lines = self.parse_lines(commands);
        self.adjust(&mut lines);

        let mut stats = LastRunStats::default();
        for line in &mut lines {
            let emitted = self.output_line(output, line)?;
            if line.modified {
                stats.smoothed_moves += 1;
                let consumed = usize::from(matches!(line.command, GCodeCommand::Move { .. }));
                stats.split_moves += (emitted.saturating_sub(consumed)) as u64;
            }
        }
        record_run_stats(stats);
        Ok(())
    }
}

/// Native dispatch entry for the integrated tier (the shape `#[slicer_module]`
/// emits for a `PostPass::GCodePostProcess` module; absent from guest builds,
/// where `slicer_sdk::native` is compiled out).
impl PressureEqualizer {
    #[cfg(not(feature = "wasm-guest"))]
    #[doc(hidden)]
    pub fn __slicer_native_entry() -> slicer_sdk::native::NativeStageEntry {
        slicer_sdk::native::NativeStageEntry::Postpass(Self::__slicer_native_postpass_entry)
    }

    #[cfg(not(feature = "wasm-guest"))]
    fn __slicer_native_postpass_entry(
        req: &slicer_sdk::native::NativePostpassRequest,
    ) -> Result<slicer_sdk::native::NativePostpassResponse, ModuleError> {
        let commands = match &req.input {
            slicer_sdk::native::NativePostpassInput::Gcode(commands) => commands,
            slicer_sdk::native::NativePostpassInput::Text(_) => {
                return Err(ModuleError::fatal(
                    1,
                    "native postpass request has the wrong input variant".to_string(),
                ))
            }
        };
        let module = <Self as PostpassModule>::from_config(&req.config)?;
        let mut output = GcodeOutputBuilder::new();
        <Self as PostpassModule>::run_gcode_postprocess(
            &module,
            commands,
            &mut output,
            &req.config,
        )?;
        Ok(slicer_sdk::native::NativePostpassResponse::Gcode(
            output.commands().to_vec(),
        ))
    }
}

#[cfg(all(test, not(feature = "wasm-guest")))]
mod status_tests {
    use std::collections::HashMap;

    use super::*;

    fn config(slope: f64) -> ConfigView {
        ConfigView::from_map(HashMap::from([
            (
                "max_volumetric_extrusion_rate_slope".to_string(),
                ConfigValue::Float(slope),
            ),
            (
                "max_volumetric_extrusion_rate_slope_segment_length".to_string(),
                ConfigValue::Float(3.0),
            ),
            (
                "extrusion_rate_smoothing_external_perimeter_only".to_string(),
                ConfigValue::Bool(false),
            ),
        ]))
    }

    fn extrude(x: f32, e: f32, f: f32) -> GCodeCommand {
        GCodeCommand::Move {
            x: Some(x),
            y: Some(0.0),
            z: Some(0.2),
            e: Some(e),
            f: Some(f),
            role: ExtrusionRole::OuterWall,
        }
    }

    /// The `"status"` page counters and payload. This lives in the lib's own
    /// test binary because the counters are process-wide atomics: an
    /// integration-test binary running several fixtures in parallel would race
    /// them.
    #[test]
    fn external_only_gate_admits_overhang_perimeter_and_skips_other_roles() {
        let cfg = ConfigView::from_map(HashMap::from([
            (
                "max_volumetric_extrusion_rate_slope".to_string(),
                ConfigValue::Float(5.0),
            ),
            (
                "max_volumetric_extrusion_rate_slope_segment_length".to_string(),
                ConfigValue::Float(3.0),
            ),
            (
                "extrusion_rate_smoothing_external_perimeter_only".to_string(),
                ConfigValue::Bool(true),
            ),
        ]));
        let module = PressureEqualizer::from_config(&cfg).expect("config");
        assert!(
            !module.never_adjustable(&ExtrusionRole::OuterWall),
            "erExternalPerimeter is adjustable in external-only mode"
        );
        assert!(
            !module.never_adjustable(&ExtrusionRole::OverhangPerimeter),
            "erOverhangPerimeter is included in canonical external-only mode"
        );
        assert!(
            module.never_adjustable(&ExtrusionRole::InnerWall),
            "inner wall is excluded from external-only mode"
        );
        assert!(
            module.never_adjustable(&ExtrusionRole::SparseInfill),
            "infill is excluded from external-only mode"
        );
    }

    #[test]
    fn status_json_reports_the_last_run() {
        let commands = vec![
            extrude(10.0, 1.0, 3000.0),
            extrude(20.0, 2.0, 3000.0),
            extrude(21.0, 2.1, 600.0),
            extrude(22.0, 2.2, 600.0),
        ];
        let module = PressureEqualizer::from_config(&config(5.0)).expect("config");
        let mut output = GcodeOutputBuilder::new();
        module
            .run_gcode_postprocess(&commands, &mut output, &config(5.0))
            .expect("run");

        let stats = last_run_stats();
        assert_eq!(stats.smoothed_moves, 2, "two OuterWall moves are retimed");
        assert_eq!(stats.split_moves, 6, "each retimed move becomes four");

        let json = status_page_json();
        let parsed: serde_json::Value =
            serde_json::from_str(&json).expect("the status page must be valid JSON");
        assert_eq!(parsed["module"], "com.core.pressure-equalizer");
        assert_eq!(parsed["enabled"], true);
        assert_eq!(parsed["slope"], 5.0);
        assert_eq!(parsed["segment_length"], 3.0);
        assert_eq!(parsed["external_only"], false);
        assert_eq!(parsed["last_run"]["smoothed_moves"], 2);
        assert_eq!(parsed["last_run"]["split_moves"], 6);
        assert_eq!(module.status_json(), json);
    }
}
