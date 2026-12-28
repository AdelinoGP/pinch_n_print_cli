// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/GCode/SpiralVase.cpp;
// src/libslic3r/GCode/SpiralVase.hpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Canonical `SpiralVase` post-stage (`SpiralVase.cpp`).
//!
//! Ports `SpiralVase::process_layer` and the `SpiralVaseHelpers` polyline
//! distance helpers from OrcaSlicer. The stage runs on the emitted command
//! stream of one layer at a time, in layer order:
//!
//! - continuous Z-ramp: each extrusion segment's Z is
//!   `z_prev + (cumulative_xy_len / total_layer_xy_len) * layer_height`;
//! - first spiral layer flow ramp (`spiral_starting_flow_ratio` to `1.0`) and
//!   last-layer flat-Z transition layer (`1.0` down to
//!   `spiral_finishing_flow_ratio`);
//! - optional smooth spiral: XY interpolation towards the nearest point on the
//!   previous layer's polyline within `max_xy_dist_for_smoothing`, with E
//!   rescaled by `modified_dist_XY / dist_XY`;
//! - tiny-move and retraction filtering (`max(EPSILON, 2 * resolution)`).
//!
//! The port's IR carries absolute E positions (`GCodeCommand::Move::e`) while
//! canonical operates on relative-E G-code lines. The stage computes each
//! original relative delta, applies the canonical scaling to that delta, and
//! rewrites the emitted absolute position so the serializer's relative-E
//! output matches the canonical scaling.

use slicer_ir::resolved_config::ResolvedConfig;
use slicer_ir::{ExtrusionRole, GCodeCommand, SpiralVaseConfig};

/// Canonical `EPSILON` (`libslic3r.h`), in millimetres.
const EPSILON: f32 = 1e-4;

/// One XY vertex recorded for the previous/current layer polyline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpiralPoint {
    /// X coordinate in millimetres.
    pub x: f32,
    /// Y coordinate in millimetres.
    pub y: f32,
}

impl SpiralPoint {
    /// Construct a point from millimetre coordinates.
    #[must_use]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct ReaderState {
    x: f32,
    y: f32,
    z: f32,
}

fn distance(a: SpiralPoint, b: SpiralPoint) -> f32 {
    let dx = a.x - b.x;
    let dy = a.y - b.y;
    (dx * dx + dy * dy).sqrt()
}

fn subtract(a: SpiralPoint, b: SpiralPoint) -> SpiralPoint {
    SpiralPoint::new(a.x - b.x, a.y - b.y)
}

fn add(a: SpiralPoint, b: SpiralPoint) -> SpiralPoint {
    SpiralPoint::new(a.x + b.x, a.y + b.y)
}

fn scale(a: SpiralPoint, factor: f32) -> SpiralPoint {
    SpiralPoint::new(a.x * factor, a.y * factor)
}

fn dot(a: SpiralPoint, b: SpiralPoint) -> f32 {
    a.x * b.x + a.y * b.y
}

/// `SpiralVaseHelpers::nearest_point_on_line` (`SpiralVase.cpp`).
fn nearest_point_on_line(c: SpiralPoint, a: SpiralPoint, b: SpiralPoint) -> (SpiralPoint, f32) {
    let ab = subtract(b, a);
    let ca = subtract(c, a);
    let t = (dot(ca, ab) / dot(ab, ab)).clamp(0.0, 1.0);
    let closest = add(a, scale(ab, t));
    let dist = distance(c, closest);
    (closest, dist)
}

/// `SpiralVaseHelpers::nearest_point_on_lines` (`SpiralVase.cpp`).
fn nearest_point_on_lines(p: SpiralPoint, points: &[SpiralPoint]) -> (bool, SpiralPoint, f32) {
    if points.len() < 2 {
        return (false, SpiralPoint::new(0.0, 0.0), 0.0);
    }
    let mut min = f32::MAX;
    let mut closest = SpiralPoint::new(0.0, 0.0);
    let mut found = false;
    for window in points.windows(2) {
        let (current, current_dist) = nearest_point_on_line(p, window[0], window[1]);
        if current_dist < min {
            min = current_dist;
            closest = current;
            found = true;
        }
    }
    (found, closest, min)
}

enum TransitionCommand {
    Clone(GCodeCommand),
    MoveWithDelta {
        template: GCodeCommand,
        delta_e: f32,
    },
}

/// Stateful canonical `SpiralVase` post-stage.
///
/// Call [`SpiralVase::enable`] before every layer (mirroring
/// `SpiralVase::enable(bool)`), then feed the layer's commands to
/// [`SpiralVase::process_layer`] in emission order.
pub struct SpiralVase {
    smooth: bool,
    max_xy_dist_for_smoothing: f32,
    starting_flowrate: f32,
    finishing_flowrate: f32,
    use_relative_e_distances: bool,
    min_segment_length: f32,
    enabled: bool,
    transition_layer: bool,
    previous_layer: Option<Vec<SpiralPoint>>,
    reader: ReaderState,
    input_prev_e: f64,
    output_e_acc: f64,
}

impl SpiralVase {
    /// Create the post-stage from the resolved SpiralVase parameters.
    #[must_use]
    pub fn new(config: SpiralVaseConfig, resolution_mm: f32) -> Self {
        let resolution = resolution_mm.max(0.0);
        Self {
            smooth: config.smooth,
            max_xy_dist_for_smoothing: config.max_xy_smoothing_mm,
            starting_flowrate: config.starting_flow_ratio,
            finishing_flowrate: config.finishing_flow_ratio,
            use_relative_e_distances: config.use_relative_e_distances,
            min_segment_length: EPSILON.max(2.0 * resolution),
            enabled: false,
            transition_layer: false,
            previous_layer: None,
            reader: ReaderState::default(),
            input_prev_e: 0.0,
            output_e_acc: 0.0,
        }
    }

    /// Create the post-stage from a resolved config (parameters plus
    /// `resolution`).
    pub fn from_resolved_config(config: &ResolvedConfig) -> Result<Self, String> {
        Ok(Self::new(config.spiral_vase_config()?, config.resolution()))
    }

    /// Seed the absolute-E cursors used when the stage processes a slice
    /// stream whose earlier commands already advanced the serializer.
    #[must_use]
    pub fn with_e_origin(mut self, input_prev_e: f64, output_e_acc: f64) -> Self {
        self.input_prev_e = input_prev_e;
        self.output_e_acc = output_e_acc;
        self
    }

    /// Canonical `SpiralVase::enable`: `transition_layer` is true exactly on
    /// the first enabled layer after a disabled one.
    pub fn enable(&mut self, enabled: bool) {
        self.transition_layer = enabled && !self.enabled;
        self.enabled = enabled;
    }

    /// Whether the stage is currently enabled for the next layer.
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Transform one layer's command stream (canonical
    /// `SpiralVase::process_layer`).
    pub fn process_layer(
        &mut self,
        commands: Vec<GCodeCommand>,
        last_layer: bool,
    ) -> Vec<GCodeCommand> {
        if !self.enabled {
            return self.process_disabled_layer(commands);
        }

        // ── First pass: layer metrics (canonical clone of m_reader) ────────
        let mut metric_reader = self.reader;
        let mut metric_prev_e = self.input_prev_e;
        let mut total_layer_length = 0.0_f32;
        let mut layer_print_z: Option<f32> = None;
        for command in &commands {
            if let GCodeCommand::Move {
                x, y, z, e, role, ..
            } = command
            {
                if let Some(z_value) = z {
                    layer_print_z.get_or_insert(*z_value);
                }
                let is_travel = is_travel_role(role);
                let delta_e = if let Some(e_value) = e {
                    let delta = f64::from(*e_value) - metric_prev_e;
                    metric_prev_e = f64::from(*e_value);
                    delta
                } else {
                    0.0
                };
                if !is_travel && delta_e > 0.0 {
                    let target_x = x.unwrap_or(metric_reader.x);
                    let target_y = y.unwrap_or(metric_reader.y);
                    let dx = target_x - metric_reader.x;
                    let dy = target_y - metric_reader.y;
                    total_layer_length += (dx * dx + dy * dy).sqrt();
                }
                advance_reader(&mut metric_reader, x.as_ref(), y.as_ref(), z.as_ref());
            } else if let GCodeCommand::Raw { text } = command {
                if let Some(value) = parse_g92_e(text) {
                    metric_prev_e = value;
                }
            }
        }
        let layer_print_z = layer_print_z.unwrap_or(self.reader.z);
        // Canonical: `layer_height` accumulates the initial Z move's dist_Z;
        // `z -= layer_height` makes the layer start at the previous layer's Z.
        let layer_height = layer_print_z - self.reader.z;
        let z_start = layer_print_z - layer_height;

        // ── Second pass: transform the layer ───────────────────────────────
        let transition_in = self.transition_layer && self.use_relative_e_distances;
        let transition_out = last_layer && self.use_relative_e_distances;
        let mut reader = self.reader;
        let mut input_prev_e = self.input_prev_e;
        let mut out_e = self.output_e_acc;
        let mut len = 0.0_f32;
        let mut last_point = self
            .previous_layer
            .as_ref()
            .and_then(|points| points.last().copied())
            .unwrap_or(SpiralPoint::new(0.0, 0.0));
        let mut current_layer: Vec<SpiralPoint> = Vec::new();
        let mut new_gcode: Vec<GCodeCommand> = Vec::with_capacity(commands.len());
        let mut transition_gcode: Vec<TransitionCommand> = Vec::new();

        let has_existing_initial_z = commands.iter().any(|command| {
            matches!(
                command,
                GCodeCommand::Move {
                    x: None,
                    y: None,
                    z: Some(_),
                    e: None,
                    role,
                    ..
                } if !is_travel_role(role)
            )
        });
        let mut emitted_initial_z = has_existing_initial_z;

        for command in commands {
            let (orig_x, orig_y, orig_z) = match &command {
                GCodeCommand::Move { x, y, z, .. } => (*x, *y, *z),
                _ => (None, None, None),
            };
            match &command {
                GCodeCommand::Move {
                    x, y, z, e, role, ..
                } => {
                    let is_travel = is_travel_role(role);
                    let has_xy = x.is_some() || y.is_some();
                    let has_z = z.is_some();
                    let delta_e = if let Some(e_value) = e {
                        let delta = f64::from(*e_value) - input_prev_e;
                        input_prev_e = f64::from(*e_value);
                        delta
                    } else {
                        0.0
                    };
                    let target_x = x.unwrap_or(reader.x);
                    let target_y = y.unwrap_or(reader.y);
                    let dx = target_x - reader.x;
                    let dy = target_y - reader.y;
                    let dist_xy = (dx * dx + dy * dy).sqrt();

                    if !emitted_initial_z && !is_travel {
                        new_gcode.push(GCodeCommand::Move {
                            x: None,
                            y: None,
                            z: Some(z_start),
                            e: None,
                            f: None,
                            role: role.clone(),
                        });
                        emitted_initial_z = true;
                    }

                    if is_travel {
                        if has_xy {
                            // Canonical SpiralVase skips travel moves (G1 with
                            // X/Y and no positive E); the port's serializer
                            // renders Travel as G0, so drop it here too to keep
                            // the seam-blending behaviour.
                        } else if has_z {
                            let mut out = command.clone();
                            if let GCodeCommand::Move { z, e, .. } = &mut out {
                                *z = Some(z_start);
                                if e.is_some() {
                                    *e = Some(out_e as f32);
                                }
                            }
                            new_gcode.push(out);
                        } else {
                            if transition_out {
                                transition_gcode.push(TransitionCommand::Clone(command.clone()));
                            }
                            new_gcode.push(command);
                        }
                    } else {
                        let retracting = delta_e < 0.0;
                        let extruding = delta_e > 0.0;
                        if retracting || (extruding && dist_xy < self.min_segment_length) {
                            // Filtered retractions and tiny extrusion moves.
                        } else if has_z && !has_xy {
                            // Canonical initial/only-Z move: replace Z with the
                            // previous layer's end Z.
                            let mut out = command.clone();
                            if let GCodeCommand::Move { z, e, .. } = &mut out {
                                *z = Some(z_start);
                                if e.is_some() {
                                    *e = Some(out_e as f32);
                                }
                            }
                            new_gcode.push(out);
                        } else if has_xy {
                            if dist_xy > 0.0 && extruding {
                                len += dist_xy;
                                let factor = if total_layer_length > 0.0 {
                                    len / total_layer_length
                                } else {
                                    0.0
                                };
                                let mut scaled_delta = delta_e as f32;
                                if transition_in {
                                    let starting_e_factor = self.starting_flowrate
                                        + factor * (1.0 - self.starting_flowrate);
                                    scaled_delta *= starting_e_factor;
                                } else if transition_out {
                                    // Clone the pre-Z-ramp move into a separate
                                    // flat-Z transition layer (canonical appends
                                    // it after all main layers).
                                    let finishing_e_factor = self.finishing_flowrate
                                        + (1.0 - factor) * (1.0 - self.finishing_flowrate);
                                    transition_gcode.push(TransitionCommand::MoveWithDelta {
                                        template: command.clone(),
                                        delta_e: (delta_e as f32) * finishing_e_factor,
                                    });
                                }
                                let new_z = z_start + factor * layer_height;
                                let p = SpiralPoint::new(target_x, target_y);
                                let mut drop_line = false;
                                let mut out_x = *x;
                                let mut out_y = *y;
                                let mut out_e_delta = scaled_delta;
                                if self.smooth {
                                    current_layer.push(p);
                                    if let Some(previous_layer) = &self.previous_layer {
                                        let (found, nearest_point, nearest_dist) =
                                            nearest_point_on_lines(p, previous_layer);
                                        if found && nearest_dist < self.max_xy_dist_for_smoothing {
                                            let target = add(
                                                scale(nearest_point, 1.0 - factor),
                                                scale(p, factor),
                                            );
                                            let modified_dist_xy = distance(last_point, target);
                                            if modified_dist_xy < self.min_segment_length {
                                                drop_line = true;
                                            } else {
                                                out_x = Some(target.x);
                                                out_y = Some(target.y);
                                                out_e_delta *= modified_dist_xy / dist_xy;
                                                last_point = target;
                                            }
                                        } else {
                                            last_point = p;
                                        }
                                    }
                                }
                                if !drop_line {
                                    let new_e = out_e + f64::from(out_e_delta);
                                    let mut out = command.clone();
                                    if let GCodeCommand::Move { x, y, z, e, .. } = &mut out {
                                        if self.smooth {
                                            *x = out_x;
                                            *y = out_y;
                                        }
                                        *z = Some(new_z);
                                        *e = Some(new_e as f32);
                                    }
                                    out_e = new_e;
                                    new_gcode.push(out);
                                }
                            }
                            // Non-extruding or zero-length G1 moves with X/Y
                            // (including the entity's first-point positioning
                            // move) are skipped by canonical.
                        } else if transition_out {
                            transition_gcode.push(TransitionCommand::Clone(command.clone()));
                            new_gcode.push(command);
                        } else {
                            new_gcode.push(command);
                        }
                    }
                }
                GCodeCommand::Retract { .. } | GCodeCommand::Unretract { .. } => {
                    // Canonical drops retractions and unretractions (G1 E-only
                    // lines) inside enabled spiral layers.
                }
                GCodeCommand::Raw { .. } => {
                    if transition_out {
                        transition_gcode.push(TransitionCommand::Clone(command.clone()));
                    }
                    new_gcode.push(command);
                }
                _ => {
                    if transition_out {
                        transition_gcode.push(TransitionCommand::Clone(command.clone()));
                    }
                    new_gcode.push(command);
                }
            }
            // The canonical reader tracks the original input stream (including
            // dropped travel/retract lines), not the rewritten output.
            advance_reader(
                &mut reader,
                orig_x.as_ref(),
                orig_y.as_ref(),
                orig_z.as_ref(),
            );
        }
        self.reader = reader;
        self.input_prev_e = input_prev_e;
        self.previous_layer = Some(current_layer);
        if transition_out {
            for item in transition_gcode {
                match item {
                    TransitionCommand::Clone(command) => new_gcode.push(command),
                    TransitionCommand::MoveWithDelta {
                        mut template,
                        delta_e,
                    } => {
                        let new_e = out_e + f64::from(delta_e);
                        if let GCodeCommand::Move { e, .. } = &mut template {
                            *e = Some(new_e as f32);
                        }
                        out_e = new_e;
                        new_gcode.push(template);
                    }
                }
            }
        }
        self.output_e_acc = out_e;
        new_gcode
    }

    fn process_disabled_layer(&mut self, commands: Vec<GCodeCommand>) -> Vec<GCodeCommand> {
        let need_rebase = (self.output_e_acc - self.input_prev_e).abs() > 1e-9;
        let mut reader = self.reader;
        let mut input_prev_e = self.input_prev_e;
        let mut out_e = self.output_e_acc;
        let mut output = if need_rebase {
            Vec::with_capacity(commands.len())
        } else {
            Vec::new()
        };
        for command in &commands {
            match command {
                GCodeCommand::Move { x, y, z, e, .. } => {
                    if need_rebase {
                        let mut rewritten = command.clone();
                        if let Some(e_value) = e {
                            let delta = f64::from(*e_value) - input_prev_e;
                            input_prev_e = f64::from(*e_value);
                            let new_e = out_e + delta;
                            if let GCodeCommand::Move { e, .. } = &mut rewritten {
                                *e = Some(new_e as f32);
                            }
                            out_e = new_e;
                        }
                        output.push(rewritten);
                    } else if let Some(e_value) = e {
                        input_prev_e = f64::from(*e_value);
                    }
                    advance_reader(&mut reader, x.as_ref(), y.as_ref(), z.as_ref());
                }
                GCodeCommand::Raw { text } => {
                    if let Some(value) = parse_g92_e(text) {
                        input_prev_e = value;
                        if need_rebase {
                            out_e = value;
                        }
                    }
                    if need_rebase {
                        output.push(command.clone());
                    }
                }
                _ => {
                    if need_rebase {
                        output.push(command.clone());
                    }
                }
            }
        }
        self.reader = reader;
        self.input_prev_e = input_prev_e;
        if need_rebase {
            self.output_e_acc = out_e;
            output
        } else {
            self.output_e_acc = input_prev_e;
            commands
        }
    }
}

fn is_travel_role(role: &ExtrusionRole) -> bool {
    matches!(role, ExtrusionRole::Custom(name) if name == "Travel")
}

fn advance_reader(reader: &mut ReaderState, x: Option<&f32>, y: Option<&f32>, z: Option<&f32>) {
    if let Some(value) = x {
        reader.x = *value;
    }
    if let Some(value) = y {
        reader.y = *value;
    }
    if let Some(value) = z {
        reader.z = *value;
    }
}

/// E accumulator state at the end of an already-emitted command stream,
/// mirroring the serializer's seed rule (`Move { e }` anchors, `G92 E` resets,
/// `Retract`/`Unretract` deltas replayed).
#[must_use]
pub fn emitted_e_accumulator(commands: &[GCodeCommand]) -> f64 {
    let mut trailing: Vec<f64> = Vec::new();
    let mut base = 0.0_f64;
    for command in commands.iter().rev() {
        match command {
            GCodeCommand::Move { e: Some(value), .. } => {
                base = f64::from(*value);
                break;
            }
            GCodeCommand::Retract {
                length,
                mode: slicer_ir::RetractMode::Gcode,
                ..
            } => trailing.push(-f64::from(*length)),
            GCodeCommand::Unretract {
                length,
                mode: slicer_ir::RetractMode::Gcode,
                ..
            } => trailing.push(f64::from(*length)),
            GCodeCommand::Raw { text } => {
                if let Some(value) = parse_g92_e(text) {
                    base = value;
                    break;
                }
            }
            _ => {}
        }
    }
    let mut accumulator = base;
    for delta in trailing.into_iter().rev() {
        accumulator += delta;
    }
    accumulator
}

fn parse_g92_e(text: &str) -> Option<f64> {
    let trimmed = text.trim();
    if !trimmed.starts_with("G92") {
        return None;
    }
    for token in trimmed.split_whitespace().skip(1) {
        if let Some(rest) = token.strip_prefix('E') {
            if let Ok(value) = rest.parse::<f64>() {
                return Some(value);
            }
        }
    }
    None
}
