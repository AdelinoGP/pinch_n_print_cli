// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/GCode.cpp;
// src/libslic3r/ExtrusionEntity.cpp;
// src/libslic3r/GCode/WipePathHelpers.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------

//! Scarf/slope seam emission, seam-gap loop clipping, and loop/inward wipe
//! helpers for [`crate::emit::DefaultGCodeEmitter`].
//!
//! Ports the seam/wife stages of canonical `GCode::extrude_loop` and
//! `GCode::_extrude` (`GCode.cpp`), `ExtrusionLoop::is_smooth` and
//! `ExtrusionLoopSloped` (`ExtrusionEntity.cpp`), and the wipe-path helpers
//! `wipe_offset_direction`, `offset_wipe_path_toward_support`, and
//! `wipe_on_loops_destination` (`GCode/WipePathHelpers.cpp`).

use std::f64::consts::PI;

use slicer_ir::{ConfigValue, ExtrusionRole, Point3WithWidth, ResolvedConfig};

/// Canonical `EPSILON` (`libslic3r.h`), millimetres.
const EPSILON_MM: f64 = 1e-4;
/// Canonical `slope_inner_outer_wall_gap` (`ExtrusionEntity.cpp`).
const SLOPE_INNER_OUTER_WALL_GAP: f64 = 0.4;
/// Canonical `miter_limit` (`WipePathHelpers.cpp`).
const MITER_LIMIT: f64 = 3.0;
/// Canonical `reversal_dot_threshold` (`WipePathHelpers.cpp`).
const REVERSAL_DOT_THRESHOLD: f64 = -0.99;
/// Canonical `min_support_alignment` (`WipePathHelpers.cpp`).
const MIN_SUPPORT_ALIGNMENT: f64 = 0.5;

/// Canonical `SeamScarfType` (`PrintConfig.hpp`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SeamSlopeType {
    /// `none` — scarf joints disabled.
    None,
    /// `external` — outer contours only (holes excluded).
    External,
    /// `all` — contours and holes (`seam_slope_inner_walls` adds inner walls).
    All,
}

/// A canonical `coFloatOrPercent` magnitude plus its literal-vs-percent flag.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct RatioValue {
    /// Magnitude (percent magnitude when `is_percent`, otherwise mm / mm-per-s).
    pub value: f64,
    /// Whether `value` is a percentage of its runtime base.
    pub is_percent: bool,
}

/// Parsed, validated seam/scarf/wipe configuration read from
/// `ResolvedConfig::extensions`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SeamScarfConfig {
    pub seam_slope_type: SeamSlopeType,
    pub seam_slope_conditional: bool,
    pub scarf_angle_threshold_deg: f64,
    pub scarf_overhang_threshold_pct: f64,
    pub scarf_joint_speed: RatioValue,
    pub scarf_joint_flow_ratio: f64,
    pub seam_slope_start_height: RatioValue,
    pub seam_slope_entire_loop: bool,
    pub seam_slope_min_length: f64,
    pub seam_slope_steps: i64,
    pub seam_slope_inner_walls: bool,
    pub seam_gap_mm: f64,
    pub role_based_wipe_speed: bool,
    pub wipe_on_loops: bool,
    pub wipe_before_external_loop: bool,
    pub wipe_inward: bool,
    pub wipe_inward_distance: RatioValue,
}

fn variant_name(value: &ConfigValue) -> &'static str {
    match value {
        ConfigValue::Bool(_) => "Bool",
        ConfigValue::Int(_) => "Int",
        ConfigValue::Float(_) => "Float",
        ConfigValue::String(_) => "String",
        ConfigValue::Percent(_) => "Percent",
        ConfigValue::FloatOrPercent { .. } => "FloatOrPercent",
        ConfigValue::List(_) => "List",
    }
}

fn parse_bool_extension(config: &ResolvedConfig, key: &str, default: bool) -> Result<bool, String> {
    match config.extensions.get(key) {
        None => Ok(default),
        Some(ConfigValue::Bool(value)) => Ok(*value),
        Some(ConfigValue::Int(0)) => Ok(false),
        Some(ConfigValue::Int(1)) => Ok(true),
        Some(ConfigValue::String(text)) => match text.trim() {
            "true" | "1" => Ok(true),
            "false" | "0" => Ok(false),
            other => Err(format!(
                "config key '{key}': expected Bool value, got String {other:?}"
            )),
        },
        Some(other) => Err(format!(
            "config key '{key}': expected Bool value, got {}",
            variant_name(other)
        )),
    }
}

fn parse_float_magnitude(
    config: &ResolvedConfig,
    key: &str,
    default: f64,
    min: f64,
    max: Option<f64>,
) -> Result<f64, String> {
    let value = match config.extensions.get(key) {
        None => default,
        Some(ConfigValue::Float(value)) => *value,
        Some(ConfigValue::Int(value)) => *value as f64,
        Some(ConfigValue::String(text)) => text.trim().parse::<f64>().map_err(|_| {
            format!("config key '{key}': expected Float value, got String {text:?}")
        })?,
        Some(other) => {
            return Err(format!(
                "config key '{key}': expected Float value, got {}",
                variant_name(other)
            ))
        }
    };
    if !value.is_finite() || value < min || max.is_some_and(|max| value > max) {
        let upper = max.map_or_else(|| "+inf".to_owned(), |max| max.to_string());
        return Err(format!(
            "config key '{key}': value {value} outside allowed range [{min}, {upper}]"
        ));
    }
    Ok(value)
}

fn parse_int_magnitude(
    config: &ResolvedConfig,
    key: &str,
    default: i64,
    min: i64,
    max: Option<i64>,
) -> Result<i64, String> {
    let value = match config.extensions.get(key) {
        None => default,
        Some(ConfigValue::Int(value)) => *value,
        Some(ConfigValue::Float(value)) if value.is_finite() && value.fract() == 0.0 => {
            *value as i64
        }
        Some(ConfigValue::String(text)) => text
            .trim()
            .parse::<i64>()
            .map_err(|_| format!("config key '{key}': expected Int value, got String {text:?}"))?,
        Some(other) => {
            return Err(format!(
                "config key '{key}': expected Int value, got {}",
                variant_name(other)
            ))
        }
    };
    if value < min || max.is_some_and(|max| value > max) {
        let upper = max.map_or_else(|| "+inf".to_owned(), |max| max.to_string());
        return Err(format!(
            "config key '{key}': value {value} outside allowed range [{min}, {upper}]"
        ));
    }
    Ok(value)
}

fn parse_percent_magnitude(
    config: &ResolvedConfig,
    key: &str,
    default: f64,
    min: f64,
    max: Option<f64>,
) -> Result<f64, String> {
    let value = match config.extensions.get(key) {
        None => default,
        Some(ConfigValue::Percent(value)) => *value,
        Some(ConfigValue::Float(value)) => *value,
        Some(ConfigValue::Int(value)) => *value as f64,
        Some(ConfigValue::FloatOrPercent { value, .. }) => *value,
        Some(ConfigValue::String(text)) => {
            let trimmed = text.trim();
            let number = trimmed.strip_suffix('%').unwrap_or(trimmed).trim();
            number.parse::<f64>().map_err(|_| {
                format!("config key '{key}': expected Percent value, got String {text:?}")
            })?
        }
        Some(other) => {
            return Err(format!(
                "config key '{key}': expected Percent value, got {}",
                variant_name(other)
            ))
        }
    };
    if !value.is_finite() || value < min || max.is_some_and(|max| value > max) {
        let upper = max.map_or_else(|| "+inf".to_owned(), |max| max.to_string());
        return Err(format!(
            "config key '{key}': value {value} outside allowed range [{min}, {upper}]"
        ));
    }
    Ok(value)
}

fn parse_ratio_value(
    config: &ResolvedConfig,
    key: &str,
    default_value: f64,
    default_is_percent: bool,
    min: f64,
    percent_max: Option<f64>,
) -> Result<RatioValue, String> {
    let (value, is_percent) = match config.extensions.get(key) {
        None => (default_value, default_is_percent),
        Some(ConfigValue::Float(value)) => (*value, false),
        Some(ConfigValue::Int(value)) => (*value as f64, false),
        Some(ConfigValue::Percent(value)) => (*value, true),
        Some(ConfigValue::FloatOrPercent { value, is_percent }) => (*value, *is_percent),
        Some(ConfigValue::String(text)) => {
            let trimmed = text.trim();
            let (magnitude_text, is_percent) = match trimmed.strip_suffix('%') {
                Some(percent) => (percent.trim(), true),
                None => (trimmed, false),
            };
            let value = magnitude_text.parse::<f64>().map_err(|_| {
                format!("config key '{key}': expected FloatOrPercent value, got String {text:?}")
            })?;
            (value, is_percent)
        }
        Some(other) => {
            return Err(format!(
                "config key '{key}': expected FloatOrPercent value, got {}",
                variant_name(other)
            ))
        }
    };
    if !value.is_finite() || value < min {
        return Err(format!(
            "config key '{key}': value {value} outside allowed range [{min}, +inf)"
        ));
    }
    if is_percent && percent_max.is_some_and(|max| value > max) {
        return Err(format!(
            "config key '{key}': percent value {value} outside allowed range [0, {}]",
            percent_max.unwrap_or(0.0)
        ));
    }
    Ok(RatioValue { value, is_percent })
}

fn parse_seam_gap(config: &ResolvedConfig, nozzle_diameter_mm: f64) -> Result<f64, String> {
    let key = "seam_gap";
    let value = match config.extensions.get(key) {
        None => 0.1 * nozzle_diameter_mm,
        Some(ConfigValue::Float(value)) => *value,
        Some(ConfigValue::Int(value)) => *value as f64,
        Some(ConfigValue::Percent(value)) => *value / 100.0 * nozzle_diameter_mm,
        Some(ConfigValue::FloatOrPercent { value, is_percent }) => {
            if *is_percent {
                *value / 100.0 * nozzle_diameter_mm
            } else {
                *value
            }
        }
        Some(ConfigValue::String(text)) => {
            let trimmed = text.trim();
            match trimmed.strip_suffix('%') {
                Some(percent) => {
                    let magnitude = percent.trim().parse::<f64>().map_err(|_| {
                        format!("config key '{key}': expected FloatOrPercent value, got String {text:?}")
                    })?;
                    magnitude / 100.0 * nozzle_diameter_mm
                }
                None => trimmed.parse::<f64>().map_err(|_| {
                    format!(
                        "config key '{key}': expected FloatOrPercent value, got String {text:?}"
                    )
                })?,
            }
        }
        Some(other) => {
            return Err(format!(
                "config key '{key}': expected FloatOrPercent value, got {}",
                variant_name(other)
            ))
        }
    };
    if !value.is_finite() || value < 0.0 {
        return Err(format!(
            "config key '{key}': value {value} outside allowed range [0, +inf)"
        ));
    }
    Ok(value)
}

/// Read the active nozzle diameter from the resolved extension carrier
/// (`nozzle_diameter`, canonical default 0.4 mm).
pub(crate) fn nozzle_diameter_mm(config: &ResolvedConfig) -> f64 {
    match config.extensions.get("nozzle_diameter") {
        Some(ConfigValue::Float(value)) if value.is_finite() && *value > 0.0 => *value,
        Some(ConfigValue::Int(value)) if *value > 0 => *value as f64,
        _ => 0.4,
    }
}

impl SeamScarfConfig {
    /// Parse and validate all seventeen seam/scarf/wipe keys from
    /// `ResolvedConfig::extensions`. Every failure names the offending key.
    pub(crate) fn from_resolved_config(config: &ResolvedConfig) -> Result<Self, String> {
        let nozzle_diameter_mm = nozzle_diameter_mm(config);
        let seam_slope_type = match config.extensions.get("seam_slope_type") {
            None => SeamSlopeType::None,
            Some(ConfigValue::String(text)) => match text.as_str() {
                "none" => SeamSlopeType::None,
                "external" => SeamSlopeType::External,
                "all" => SeamSlopeType::All,
                other => {
                    return Err(format!(
                        "config key 'seam_slope_type': unknown value {other:?} \
                         (expected one of: none, external, all)"
                    ))
                }
            },
            Some(other) => {
                return Err(format!(
                    "config key 'seam_slope_type': expected String value, got {}",
                    variant_name(other)
                ))
            }
        };
        Ok(Self {
            seam_slope_type,
            seam_slope_conditional: parse_bool_extension(config, "seam_slope_conditional", false)?,
            scarf_angle_threshold_deg: parse_int_magnitude(
                config,
                "scarf_angle_threshold",
                155,
                0,
                Some(180),
            )? as f64,
            scarf_overhang_threshold_pct: parse_percent_magnitude(
                config,
                "scarf_overhang_threshold",
                40.0,
                0.0,
                None,
            )?,
            scarf_joint_speed: parse_ratio_value(
                config,
                "scarf_joint_speed",
                100.0,
                true,
                1.0,
                None,
            )?,
            scarf_joint_flow_ratio: parse_float_magnitude(
                config,
                "scarf_joint_flow_ratio",
                1.0,
                0.0,
                Some(2.0),
            )?,
            seam_slope_start_height: parse_ratio_value(
                config,
                "seam_slope_start_height",
                0.0,
                false,
                0.0,
                None,
            )?,
            seam_slope_entire_loop: parse_bool_extension(config, "seam_slope_entire_loop", false)?,
            seam_slope_min_length: parse_float_magnitude(
                config,
                "seam_slope_min_length",
                20.0,
                0.0,
                None,
            )?,
            seam_slope_steps: parse_int_magnitude(config, "seam_slope_steps", 10, 1, None)?,
            seam_slope_inner_walls: parse_bool_extension(config, "seam_slope_inner_walls", false)?,
            seam_gap_mm: parse_seam_gap(config, nozzle_diameter_mm)?,
            role_based_wipe_speed: parse_bool_extension(config, "role_based_wipe_speed", true)?,
            wipe_on_loops: parse_bool_extension(config, "wipe_on_loops", false)?,
            wipe_before_external_loop: parse_bool_extension(
                config,
                "wipe_before_external_loop",
                false,
            )?,
            wipe_inward: parse_bool_extension(config, "wipe_inward", false)?,
            wipe_inward_distance: parse_ratio_value(
                config,
                "wipe_inward_distance",
                50.0,
                true,
                0.0,
                Some(100.0),
            )?,
        })
    }

    /// Scarf start ratio from `seam_slope_start_height`, clamped below 1.0 to
    /// 0.99 (`GCode::extrude_loop`).
    pub(crate) fn start_slope_ratio(&self, height_delta_mm: f64) -> f64 {
        let mut ratio = if self.seam_slope_start_height.is_percent {
            self.seam_slope_start_height.value / 100.0
        } else if height_delta_mm > 0.0 {
            self.seam_slope_start_height.value / height_delta_mm
        } else {
            0.0
        };
        if ratio >= 1.0 {
            ratio = 0.99;
        }
        ratio.max(0.0)
    }

    /// `scarf_joint_speed` absolute cap for a role speed: `min(role_speed,
    /// get_abs_value(role_speed))` (`GCode::_extrude`).
    pub(crate) fn scarf_speed_cap_mm_s(&self, role_speed: f32) -> f32 {
        if !role_speed.is_finite() {
            return role_speed;
        }
        let cap = if self.scarf_joint_speed.is_percent {
            f64::from(role_speed) * self.scarf_joint_speed.value / 100.0
        } else {
            self.scarf_joint_speed.value
        };
        role_speed.min(cap as f32)
    }
}

/// Canonical `GCode::_extrude` mutually-exclusive sloped flow-ratio branch:
/// top/bottom/internal-bridge/brim branches are extended by ticket 215, while
/// this packet owns the `else if (sloped) scarf_joint_flow_ratio` branch.
pub(crate) fn sloped_flow_factor_multiplier(
    role: &ExtrusionRole,
    is_sloped: bool,
    cfg: &SeamScarfConfig,
) -> f64 {
    if !is_sloped {
        return 1.0;
    }
    match role {
        ExtrusionRole::OuterWall | ExtrusionRole::InnerWall => cfg.scarf_joint_flow_ratio,
        _ => 1.0,
    }
}

/// Effective wipe speed in mm/s (`Wipe::calculateWipeRetractionLengths` /
/// `Wipe::wipe`): active emitting role speed when `role_based_wipe_speed` is
/// true, else the configured `wipe_speed`, floored at 10 mm/s.
pub fn effective_wipe_speed_mm_s(
    role_speed_mm_s: f32,
    wipe_speed_mm_s: f32,
    role_based_wipe_speed: bool,
) -> f32 {
    let speed = if role_based_wipe_speed {
        role_speed_mm_s
    } else {
        wipe_speed_mm_s
    };
    speed.max(10.0)
}

/// A 2D line segment in millimetres for the printed-prefix wipe support.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Line2 {
    pub a: (f64, f64),
    pub b: (f64, f64),
}

/// Printed prefix of one region's perimeter sequence (`WipeInwardSupport`).
#[derive(Debug, Clone, Default)]
pub(crate) struct WipeInwardSupport {
    pub printed_lines: Vec<Line2>,
    pub inner_lines: Vec<Line2>,
}

impl WipeInwardSupport {
    /// Append one emitted perimeter entity's polyline, mirroring
    /// `WipeInwardSupport::append`.
    pub(crate) fn append(&mut self, points: &[Point3WithWidth], role: &ExtrusionRole) {
        let lines: Vec<Line2> = points
            .windows(2)
            .map(|pair| Line2 {
                a: (f64::from(pair[0].x), f64::from(pair[0].y)),
                b: (f64::from(pair[1].x), f64::from(pair[1].y)),
            })
            .collect();
        let is_inner = matches!(role, ExtrusionRole::InnerWall | ExtrusionRole::ThinWall);
        self.printed_lines.extend(lines.iter().copied());
        if is_inner {
            self.inner_lines.extend(lines);
        }
    }
}

fn point_xy(point: &Point3WithWidth) -> (f64, f64) {
    (f64::from(point.x), f64::from(point.y))
}

fn polyline_length_2d(points: &[(f64, f64)]) -> f64 {
    points
        .windows(2)
        .map(|pair| {
            let dx = pair[1].0 - pair[0].0;
            let dy = pair[1].1 - pair[0].1;
            (dx * dx + dy * dy).sqrt()
        })
        .sum()
}

/// Signed polygon area (positive for counter-clockwise contours, negative for
/// clockwise holes under the emitter's winding convention).
pub(crate) fn signed_area_2d(points: &[Point3WithWidth]) -> f64 {
    if points.len() < 3 {
        return 0.0;
    }
    let mut sum = 0.0;
    for pair in points.windows(2) {
        let (x0, y0) = point_xy(&pair[0]);
        let (x1, y1) = point_xy(&pair[1]);
        sum += x0 * y1 - x1 * y0;
    }
    let first = point_xy(&points[0]);
    let last = point_xy(&points[points.len() - 1]);
    if (first.0 - last.0).abs() > 1e-9 || (first.1 - last.1).abs() > 1e-9 {
        sum += last.0 * first.1 - first.0 * last.1;
    }
    sum * 0.5
}

fn next_idx_modulo(index: usize, len: usize) -> usize {
    (index + 1) % len
}

fn prev_idx_modulo(index: usize, len: usize) -> usize {
    (index + len - 1) % len
}

/// Port of canonical `ExtrusionLoop::is_smooth` (`ExtrusionEntity.cpp`):
/// returns false when any vertex arm angle is sharper than
/// `angle_threshold_rad` with arms at least `min_arm_length_mm` long.
pub(crate) fn loop_is_smooth(
    points: &[Point3WithWidth],
    angle_threshold_rad: f64,
    min_arm_length_mm: f64,
) -> bool {
    let mut unique: Vec<(f64, f64)> = points.iter().map(point_xy).collect();
    if unique.len() >= 2 && unique[0] == unique[unique.len() - 1] {
        unique.pop();
    }
    let n = unique.len();
    if n < 3 {
        return true;
    }
    let mut lengths = Vec::with_capacity(n);
    for i in 0..n - 1 {
        let dx = unique[i + 1].0 - unique[i].0;
        let dy = unique[i + 1].1 - unique[i].1;
        lengths.push((dx * dx + dy * dy).sqrt());
    }
    let closing_dx = unique[0].0 - unique[n - 1].0;
    let closing_dy = unique[0].1 - unique[n - 1].1;
    lengths.push(
        (closing_dx * closing_dx + closing_dy * closing_dy)
            .sqrt()
            .max(0.1),
    );

    let mut idx_prev = 0usize;
    let mut idx_curr = 0usize;
    let mut idx_next = 0usize;
    let mut distance_to_prev = 0.0_f64;
    let mut distance_to_next = 0.0_f64;

    let mut guard = 0usize;
    while distance_to_prev < min_arm_length_mm {
        idx_prev = prev_idx_modulo(idx_prev, n);
        distance_to_prev += lengths[idx_prev];
        guard += 1;
        if guard > n * 8 + 8 {
            break;
        }
    }

    for _ in 0..n {
        let mut guard = 0usize;
        while distance_to_prev - lengths[idx_prev] > min_arm_length_mm {
            distance_to_prev -= lengths[idx_prev];
            idx_prev = next_idx_modulo(idx_prev, n);
            guard += 1;
            if guard > n * 8 + 8 {
                break;
            }
        }
        let mut guard = 0usize;
        while distance_to_next < min_arm_length_mm {
            distance_to_next += lengths[idx_next];
            idx_next = next_idx_modulo(idx_next, n);
            guard += 1;
            if guard > n * 8 + 8 {
                break;
            }
        }
        let p0 = unique[idx_prev];
        let p1 = unique[idx_curr];
        let p2 = unique[idx_next];
        let v1 = (p0.0 - p1.0, p0.1 - p1.1);
        let v2 = (p2.0 - p1.0, p2.1 - p1.1);
        let cross = v1.0 * v2.1 - v1.1 * v2.0;
        let dot = v1.0 * v2.0 + v1.1 * v2.1;
        let a = cross.atan2(dot);
        let passes = if a > 0.0 {
            a >= angle_threshold_rad
        } else {
            a <= -angle_threshold_rad
        };
        if !passes {
            return false;
        }
        let curr_distance = lengths[idx_curr];
        idx_curr += 1;
        distance_to_prev += curr_distance;
        distance_to_next -= curr_distance;
    }
    true
}

/// Conservative overhang estimate for conditional scarf joints. Uses the
/// continuous `Point3WithWidth::overhang_distance_mm` when present, otherwise
/// maps `overhang_quartile` (0-3) to quarter-line-width steps and takes the
/// maximum over the loop. Returns true when `max_overhang >= threshold% *
/// line_width` (canonical disables scarf at that boundary).
pub(crate) fn overhang_exceeds_threshold(
    points: &[Point3WithWidth],
    line_width_mm: f64,
    threshold_pct: f64,
) -> bool {
    let threshold_mm = threshold_pct * 0.01 * line_width_mm;
    let mut max_overhang = 0.0_f64;
    for point in points {
        let overhang = match point.overhang_distance_mm {
            Some(distance) => f64::from(distance).max(0.0),
            None => {
                let quartile = point.overhang_quartile.map_or(0.0, |q| f64::from(q.min(3)));
                quartile * 0.25 * line_width_mm
            }
        };
        if overhang > max_overhang {
            max_overhang = overhang;
        }
    }
    max_overhang >= threshold_mm
}

/// One loop vertex with its original kept-point index (for per-point speed
/// profiles and annotations).
#[derive(Debug, Clone, Copy)]
pub(crate) struct LoopVertex {
    pub point: Point3WithWidth,
    pub original_index: usize,
}

/// One vertex in the loop emission plan.
#[derive(Debug, Clone, Copy)]
pub(crate) struct EmitVertex {
    pub point: Point3WithWidth,
    pub original_index: usize,
    /// True when the segment ending at this vertex belongs to an
    /// `ExtrusionPathSloped` ramp (applies `e_ratio`, scarf flow ratio and the
    /// scarf speed cap).
    pub sloped: bool,
    /// True for a path's leading travel-to-start vertex (no extrusion even
    /// when the previous output path ended elsewhere on the loop).
    pub zero_e: bool,
    pub e_ratio: f64,
    /// Sloped z ratio, `Some` only for ramp vertices.
    pub z_ratio: Option<f64>,
}

impl EmitVertex {
    pub(crate) fn flat(vertex: LoopVertex) -> Self {
        Self {
            point: vertex.point,
            original_index: vertex.original_index,
            sloped: false,
            zero_e: false,
            e_ratio: 1.0,
            z_ratio: None,
        }
    }
}

fn approx_xy(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() <= 1e-9 && (a.1 - b.1).abs() <= 1e-9
}

fn clip_polyline_end<T: Copy>(
    points: &mut Vec<T>,
    distance: f64,
    xy: impl Fn(&T) -> (f64, f64),
    interpolate: impl Fn(&T, &T, f64) -> T,
) {
    if !(distance > 0.0) {
        return;
    }
    let mut remaining = distance;
    while remaining > 0.0 {
        let Some(last) = points.pop() else {
            return;
        };
        let Some(prev) = points.last().copied() else {
            return;
        };
        let last_xy = xy(&last);
        let prev_xy = xy(&prev);
        let vx = prev_xy.0 - last_xy.0;
        let vy = prev_xy.1 - last_xy.1;
        let lsqr = vx * vx + vy * vy;
        if lsqr > remaining * remaining {
            let len = lsqr.sqrt();
            let t = remaining / len;
            points.push(interpolate(&last, &prev, t));
            return;
        }
        if lsqr <= EPSILON_MM * EPSILON_MM {
            continue;
        }
        remaining -= lsqr.sqrt();
    }
}

fn interpolate_loop_vertex(a: &LoopVertex, b: &LoopVertex, t: f64) -> LoopVertex {
    let t32 = t as f32;
    let mut point = b.point;
    point.x = (f64::from(a.point.x) + (f64::from(b.point.x) - f64::from(a.point.x)) * t) as f32;
    point.y = (f64::from(a.point.y) + (f64::from(b.point.y) - f64::from(a.point.y)) * t) as f32;
    point.width = a.point.width + (b.point.width - a.point.width) * t32;
    point.flow_factor = a.point.flow_factor + (b.point.flow_factor - a.point.flow_factor) * t32;
    let original_index = if t >= 0.5 {
        b.original_index
    } else {
        a.original_index
    };
    LoopVertex {
        point,
        original_index,
    }
}

/// Port of canonical `ExtrusionLoop::clip_end` / `Polyline::clip_end` for one
/// closed loop: trims `clip_mm` from the loop end (the closing repeat).
pub(crate) fn clip_loop_end_mm(vertices: &[LoopVertex], clip_mm: f64) -> Vec<LoopVertex> {
    let mut out = vertices.to_vec();
    if clip_mm <= 0.0 {
        return out;
    }
    let length = polyline_length_2d(&out.iter().map(|v| point_xy(&v.point)).collect::<Vec<_>>());
    if length <= clip_mm {
        out.clear();
        return out;
    }
    clip_polyline_end(
        &mut out,
        clip_mm,
        |v| (f64::from(v.point.x), f64::from(v.point.y)),
        |last, prev, t| {
            let mut new_point = last.point;
            let lx = f64::from(last.point.x);
            let ly = f64::from(last.point.y);
            let px = f64::from(prev.point.x);
            let py = f64::from(prev.point.y);
            new_point.x = (lx + (px - lx) * t) as f32;
            new_point.y = (ly + (py - ly) * t) as f32;
            LoopVertex {
                point: new_point,
                original_index: last.original_index,
            }
        },
    );
    out
}

fn split_at_length_loop_vertices(
    vertices: &[LoopVertex],
    split_length: f64,
) -> (Vec<LoopVertex>, Vec<LoopVertex>) {
    if vertices.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let total = path_length_2d(vertices);
    if split_length <= 1e-9 {
        let (first, rest) = vertices.split_at(1);
        return (first.to_vec(), rest.to_vec());
    }
    if split_length >= total - 1e-9 {
        return (vertices.to_vec(), vec![vertices[vertices.len() - 1]]);
    }
    let mut acc = 0.0;
    for i in 0..vertices.len() - 1 {
        let a = vertices[i];
        let b = vertices[i + 1];
        let a_xy = point_xy(&a.point);
        let b_xy = point_xy(&b.point);
        let seg = ((b_xy.0 - a_xy.0).powi(2) + (b_xy.1 - a_xy.1).powi(2)).sqrt();
        if seg <= 1e-12 {
            continue;
        }
        if acc + seg >= split_length {
            let t = ((split_length - acc) / seg).clamp(0.0, 1.0);
            if t <= 1e-9 {
                return (vertices[..=i].to_vec(), vertices[i..].to_vec());
            }
            if t >= 1.0 - 1e-9 {
                return (vertices[..=i + 1].to_vec(), vertices[i + 1..].to_vec());
            }
            let split_point = interpolate_loop_vertex(&a, &b, t);
            let mut first = vertices[..=i].to_vec();
            first.push(split_point);
            let mut second = vec![split_point];
            second.extend_from_slice(&vertices[i + 1..]);
            return (first, second);
        }
        acc += seg;
    }
    (vertices.to_vec(), vec![vertices[vertices.len() - 1]])
}

fn subdivide_line(
    a: LoopVertex,
    b: LoopVertex,
    max_segment_length: f64,
    out: &mut Vec<LoopVertex>,
) {
    let a_xy = point_xy(&a.point);
    let b_xy = point_xy(&b.point);
    let length = ((b_xy.0 - a_xy.0).powi(2) + (b_xy.1 - a_xy.1).powi(2)).sqrt();
    if length <= max_segment_length || length <= 1e-12 {
        out.push(b);
        return;
    }
    let mid = interpolate_loop_vertex(&a, &b, 0.5);
    subdivide_line(a, mid, max_segment_length, out);
    subdivide_line(mid, b, max_segment_length, out);
}

#[derive(Debug, Clone)]
struct SlopedPath {
    points: Vec<LoopVertex>,
    sloped: bool,
    z_begin: f64,
    z_end: f64,
    e_begin: f64,
    e_end: f64,
}

fn lerp_f64(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

fn path_length_2d(vertices: &[LoopVertex]) -> f64 {
    polyline_length_2d(
        &vertices
            .iter()
            .map(|v| point_xy(&v.point))
            .collect::<Vec<_>>(),
    )
}

fn add_slope(
    slice: &[LoopVertex],
    ratio_begin: f64,
    ratio_end: f64,
    seam_gap_mm: f64,
    slope_max_segment_length: f64,
    starts: &mut Vec<SlopedPath>,
    ends: &mut Vec<SlopedPath>,
) {
    if slice.is_empty() {
        return;
    }
    let mut detailed_poly = Vec::new();
    detailed_poly.push(slice[0]);
    for pair in slice.windows(2) {
        subdivide_line(
            pair[0],
            pair[1],
            slope_max_segment_length.max(1e-9),
            &mut detailed_poly,
        );
    }
    starts.push(SlopedPath {
        points: detailed_poly.clone(),
        sloped: true,
        z_begin: ratio_begin,
        z_end: ratio_end,
        e_begin: ratio_begin,
        e_end: ratio_end,
    });
    let mut end_ratio = ratio_end;
    if (ratio_end - 1.0).abs() < 1e-6 && seam_gap_mm > 0.0 {
        let seg_length = path_length_2d(&detailed_poly);
        if seg_length > seam_gap_mm {
            let keep_length = seg_length - seam_gap_mm;
            let (trimmed, _) = split_at_length_loop_vertices(&detailed_poly, keep_length);
            detailed_poly = trimmed;
            end_ratio = lerp_f64(ratio_begin, ratio_end, keep_length / seg_length);
        } else {
            detailed_poly.clear();
        }
    }
    if !detailed_poly.is_empty() {
        ends.push(SlopedPath {
            points: detailed_poly,
            sloped: true,
            z_begin: 1.0,
            z_end: 1.0,
            e_begin: 1.0 - ratio_begin,
            e_end: 1.0 - end_ratio,
        });
    }
}

fn clip_sloped_end(ends: &mut Vec<SlopedPath>, distance: f64) {
    let mut clip_dist = distance;
    while clip_dist > 0.0 && !ends.is_empty() {
        let last = ends.last_mut().expect("ends non-empty");
        let len = path_length_2d(&last.points);
        if len <= clip_dist {
            ends.pop();
            clip_dist -= len;
        } else {
            clip_polyline_end(
                &mut last.points,
                clip_dist,
                |v| (f64::from(v.point.x), f64::from(v.point.y)),
                |last, prev, t| {
                    let mut new_point = last.point;
                    let lx = f64::from(last.point.x);
                    let ly = f64::from(last.point.y);
                    let px = f64::from(prev.point.x);
                    let py = f64::from(prev.point.y);
                    new_point.x = (lx + (px - lx) * t) as f32;
                    new_point.y = (ly + (py - ly) * t) as f32;
                    LoopVertex {
                        point: new_point,
                        original_index: last.original_index,
                    }
                },
            );
            break;
        }
    }
}

fn clip_sloped_front(starts: &mut Vec<SlopedPath>, distance: f64, role: &ExtrusionRole) {
    let mut clip_dist = distance;
    if matches!(role, ExtrusionRole::InnerWall) {
        let slope_path_length: f64 = starts.iter().map(|p| path_length_2d(&p.points)).sum();
        clip_dist = slope_path_length * SLOPE_INNER_OUTER_WALL_GAP;
    }
    while distance > 0.0 && !starts.is_empty() {
        let first = starts.first_mut().expect("starts non-empty");
        let len = path_length_2d(&first.points);
        if len <= clip_dist {
            starts.remove(0);
            clip_dist -= len;
        } else {
            first.points.reverse();
            clip_polyline_end(
                &mut first.points,
                clip_dist,
                |v| (f64::from(v.point.x), f64::from(v.point.y)),
                |last, prev, t| {
                    let mut new_point = last.point;
                    let lx = f64::from(last.point.x);
                    let ly = f64::from(last.point.y);
                    let px = f64::from(prev.point.x);
                    let py = f64::from(prev.point.y);
                    new_point.x = (lx + (px - lx) * t) as f32;
                    new_point.y = (ly + (py - ly) * t) as f32;
                    LoopVertex {
                        point: new_point,
                        original_index: last.original_index,
                    }
                },
            );
            first.points.reverse();
            break;
        }
    }
}

/// Port of canonical `ExtrusionLoopSloped::ExtrusionLoopSloped` +
/// `clip_slope` for one closed loop, returning the flattened emission plan
/// (starts, flat middle paths, overlapping ends) with per-vertex z/e ratios.
pub(crate) fn build_sloped_loop(
    vertices: &[LoopVertex],
    role: &ExtrusionRole,
    seam_gap_mm: f64,
    cfg: &SeamScarfConfig,
    height_delta_mm: f64,
) -> Vec<EmitVertex> {
    if vertices.is_empty() {
        return Vec::new();
    }
    let loop_length = path_length_2d(vertices);
    let slope_min_length = if cfg.seam_slope_entire_loop {
        loop_length
    } else {
        cfg.seam_slope_min_length.min(loop_length)
    };
    let slope_steps = cfg.seam_slope_steps.max(1) as f64;
    let slope_max_segment_length = slope_min_length / slope_steps;
    let start_slope_ratio = cfg.start_slope_ratio(height_delta_mm);

    let mut starts: Vec<SlopedPath> = Vec::new();
    let mut flat_paths: Vec<SlopedPath> = Vec::new();
    let mut ends: Vec<SlopedPath> = Vec::new();
    let mut remaining_length = slope_min_length;
    let mut start_ratio = start_slope_ratio;
    let mut processed = false;

    if remaining_length > 0.0 {
        let path_len = loop_length;
        if path_len > remaining_length {
            let (slope_path, flat_path) = split_at_length_loop_vertices(vertices, remaining_length);
            add_slope(
                &slope_path,
                start_ratio,
                1.0,
                seam_gap_mm,
                slope_max_segment_length,
                &mut starts,
                &mut ends,
            );
            if flat_path.len() >= 2 {
                flat_paths.push(SlopedPath {
                    points: flat_path,
                    sloped: false,
                    z_begin: 1.0,
                    z_end: 1.0,
                    e_begin: 1.0,
                    e_end: 1.0,
                });
            }
        } else {
            remaining_length -= path_len;
            let end_ratio = lerp_f64(1.0, start_slope_ratio, remaining_length / slope_min_length);
            add_slope(
                vertices,
                start_ratio,
                end_ratio,
                seam_gap_mm,
                slope_max_segment_length,
                &mut starts,
                &mut ends,
            );
            start_ratio = end_ratio;
        }
        processed = true;
    }
    if !processed {
        flat_paths.push(SlopedPath {
            points: vertices.to_vec(),
            sloped: false,
            z_begin: 1.0,
            z_end: 1.0,
            e_begin: 1.0,
            e_end: 1.0,
        });
    }
    let _ = start_ratio;

    clip_sloped_end(&mut ends, seam_gap_mm);
    clip_sloped_front(&mut starts, seam_gap_mm * 2.0, role);

    let mut out = Vec::new();
    for path in starts.iter().chain(flat_paths.iter()).chain(ends.iter()) {
        if path.points.is_empty() {
            continue;
        }
        let first = path.points[0];
        let first_xy = point_xy(&first.point);
        let duplicate_first = out
            .last()
            .is_some_and(|vertex: &EmitVertex| approx_xy(point_xy(&vertex.point), first_xy));
        if !duplicate_first {
            out.push(EmitVertex {
                point: first.point,
                original_index: first.original_index,
                sloped: false,
                zero_e: true,
                e_ratio: 1.0,
                z_ratio: path.sloped.then_some(path.z_begin),
            });
        }
        let total_len = path_length_2d(&path.points);
        let mut path_len = 0.0;
        for pair in path.points.windows(2) {
            let a_xy = point_xy(&pair[0].point);
            let b_xy = point_xy(&pair[1].point);
            let line_len = ((b_xy.0 - a_xy.0).powi(2) + (b_xy.1 - a_xy.1).powi(2)).sqrt();
            if line_len < EPSILON_MM {
                continue;
            }
            path_len += line_len;
            let ratio = if total_len > 0.0 {
                (path_len / total_len).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let (z_ratio, e_ratio) = if path.sloped {
                (
                    lerp_f64(path.z_begin, path.z_end, ratio),
                    lerp_f64(path.e_begin, path.e_end, ratio),
                )
            } else {
                (1.0, 1.0)
            };
            out.push(EmitVertex {
                point: pair[1].point,
                original_index: pair[1].original_index,
                sloped: path.sloped,
                zero_e: false,
                e_ratio,
                z_ratio: path.sloped.then_some(z_ratio),
            });
        }
    }
    out
}

// ── Wipe helpers ───────────────────────────────────────────────────────────

fn rotate_around(point: (f64, f64), center: (f64, f64), angle: f64) -> (f64, f64) {
    let s = angle.sin();
    let c = angle.cos();
    let dx = point.0 - center.0;
    let dy = point.1 - center.1;
    (center.0 + c * dx - s * dy, center.1 + s * dx + c * dy)
}

/// Canonical `Point::ccw_angle` (`Point.cpp`).
fn ccw_angle(center: (f64, f64), p1: (f64, f64), p2: (f64, f64)) -> f64 {
    let a1 = (p1.0 - center.0).atan2(p1.1 - center.1);
    let a2 = (p2.0 - center.0).atan2(p2.1 - center.1);
    let angle = a1 - a2;
    if angle <= 0.0 {
        angle + 2.0 * PI
    } else {
        angle
    }
}

/// Canonical `sample_path_at_distance` (`WipePathHelpers.cpp`).
pub(crate) fn sample_path_at_distance(
    points: &[(f64, f64)],
    forward: bool,
    target: f64,
) -> (f64, f64) {
    if points.is_empty() {
        return (0.0, 0.0);
    }
    let mut remaining = target;
    let mut result = if forward {
        points[0]
    } else {
        points[points.len() - 1]
    };
    if forward {
        for i in 0..points.len().saturating_sub(1) {
            if remaining <= 0.0 {
                break;
            }
            let cur = points[i];
            let next = points[i + 1];
            let seg = ((next.0 - cur.0).powi(2) + (next.1 - cur.1).powi(2)).sqrt();
            if seg < EPSILON_MM {
                continue;
            }
            if remaining <= seg {
                let ratio = remaining / seg;
                return (
                    cur.0 + ratio * (next.0 - cur.0),
                    cur.1 + ratio * (next.1 - cur.1),
                );
            }
            remaining -= seg;
            result = next;
        }
    } else {
        for i in (1..points.len()).rev() {
            if remaining <= 0.0 {
                break;
            }
            let cur = points[i];
            let next = points[i - 1];
            let seg = ((next.0 - cur.0).powi(2) + (next.1 - cur.1).powi(2)).sqrt();
            if seg < EPSILON_MM {
                continue;
            }
            if remaining <= seg {
                let ratio = remaining / seg;
                return (
                    cur.0 + ratio * (next.0 - cur.0),
                    cur.1 + ratio * (next.1 - cur.1),
                );
            }
            remaining -= seg;
            result = next;
        }
    }
    result
}

/// Canonical `wipe_on_loops_destination` (`WipePathHelpers.cpp`).
pub(crate) fn wipe_on_loops_destination(
    points: &[(f64, f64)],
    nozzle_diam_scaled_equiv_mm: f64,
    is_ccw: bool,
    is_hole: bool,
) -> Option<(f64, f64)> {
    if points.len() < 2 || nozzle_diam_scaled_equiv_mm <= 0.0 {
        return None;
    }
    let total_length = polyline_length_2d(points);
    let sample_distance = nozzle_diam_scaled_equiv_mm.min(total_length * 0.25);
    let mut a = sample_path_at_distance(points, true, sample_distance);
    let mut b = sample_path_at_distance(points, false, sample_distance);
    let seam_start = points[0];
    if approx_xy(a, b) || approx_xy(a, seam_start) || approx_xy(b, seam_start) {
        return None;
    }
    let reverse_turn = is_hole == is_ccw;
    if reverse_turn {
        std::mem::swap(&mut a, &mut b);
    }
    let mut angle = ccw_angle(seam_start, a, b) / 3.0;
    let angle_epsilon = 0.01;
    if angle < angle_epsilon || angle > 2.0 * PI / 3.0 - angle_epsilon {
        return None;
    }
    if reverse_turn {
        angle *= -1.0;
    }
    let sample = sample_path_at_distance(
        points,
        true,
        (0.2 * nozzle_diam_scaled_equiv_mm).min(sample_distance),
    );
    Some(rotate_around(sample, seam_start, angle))
}

/// Canonical `wipe_offset_direction` (`WipePathHelpers.cpp`).
pub(crate) fn wipe_offset_direction(is_ccw: bool, is_hole: bool) -> i32 {
    let loop_inside = if is_ccw { 1 } else { -1 };
    if is_hole {
        -loop_inside
    } else {
        loop_inside
    }
}

fn point_segment_distance(point: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let vx = b.0 - a.0;
    let vy = b.1 - a.1;
    let l2 = vx * vx + vy * vy;
    if l2 <= 1e-18 {
        return ((point.0 - a.0).powi(2) + (point.1 - a.1).powi(2)).sqrt();
    }
    let t = (((point.0 - a.0) * vx + (point.1 - a.1) * vy) / l2).clamp(0.0, 1.0);
    let proj = (a.0 + t * vx, a.1 + t * vy);
    ((point.0 - proj.0).powi(2) + (point.1 - proj.1).powi(2)).sqrt()
}

fn point_lines_distance(point: (f64, f64), lines: &[Line2]) -> f64 {
    lines
        .iter()
        .map(|line| point_segment_distance(point, line.a, line.b))
        .fold(f64::INFINITY, f64::min)
}

fn nearest_point_on_lines(point: (f64, f64), lines: &[Line2]) -> Option<(f64, f64)> {
    let mut best = f64::INFINITY;
    let mut best_point = None;
    for line in lines {
        let vx = line.b.0 - line.a.0;
        let vy = line.b.1 - line.a.1;
        let l2 = vx * vx + vy * vy;
        let t = if l2 <= 1e-18 {
            0.0
        } else {
            (((point.0 - line.a.0) * vx + (point.1 - line.a.1) * vy) / l2).clamp(0.0, 1.0)
        };
        let proj = (line.a.0 + t * vx, line.a.1 + t * vy);
        let d = ((point.0 - proj.0).powi(2) + (point.1 - proj.1).powi(2)).sqrt();
        if d < best {
            best = d;
            best_point = Some(proj);
        }
    }
    best_point
}

/// Canonical `wipe_before_external_loop` pre-move point from
/// `GCode::extrude_loop`.
pub(crate) fn wipe_before_external_loop_point(
    points: &[Point3WithWidth],
    width_front_mm: f64,
    nozzle_diam_mm: f64,
    region_perimeter_polylines: &[Vec<(f64, f64)>],
) -> Option<(f64, f64)> {
    if points.len() < 2 || region_perimeter_polylines.len() <= 1 {
        return None;
    }
    let current = point_xy(&points[0]);
    let previous = point_xy(&points[1]);
    let mut next = point_xy(&points[points.len() - 1]);
    if approx_xy(next, current) {
        if points.len() < 3 {
            return None;
        }
        next = point_xy(&points[points.len() - 2]);
    }
    let area = signed_area_2d(points);
    let is_full_loop_ccw = area > 0.0;
    let is_hole_loop = area < 0.0;
    let swap_or_negate = if is_hole_loop {
        !is_full_loop_ccw
    } else {
        is_full_loop_ccw
    };
    let mut a = next;
    let mut b = previous;
    if swap_or_negate {
        std::mem::swap(&mut a, &mut b);
    }
    let mut angle = ccw_angle(current, a, b) / 3.0;
    if swap_or_negate {
        angle *= -1.0;
    }
    let vec_dist = (next.0 - current.0, next.1 - current.1);
    let vec_norm = (vec_dist.0 * vec_dist.0 + vec_dist.1 * vec_dist.1).sqrt();
    if vec_norm <= EPSILON_MM {
        return None;
    }
    let dist = 0.5 * nozzle_diam_mm.min(width_front_mm);
    let along = (
        current.0 + vec_dist.0 * (2.0 * dist / vec_norm),
        current.1 + vec_dist.1 * (2.0 * dist / vec_norm),
    );
    let pt = rotate_around(along, current, angle);

    let mut touching = 0usize;
    for polyline in region_perimeter_polylines {
        let has_touch = polyline
            .windows(2)
            .any(|pair| point_segment_distance(pt, pair[0], pair[1]) <= nozzle_diam_mm);
        if has_touch {
            touching += 1;
            if touching > 1 {
                break;
            }
        }
    }
    (touching > 1).then_some(pt)
}

fn build_offset_polyline(
    original: &[(f64, f64)],
    dir: i32,
    offset_dist: f64,
) -> Option<(Vec<(f64, f64)>, usize)> {
    if original.len() < 2 {
        return None;
    }
    let mut source: Vec<(f64, f64)> = Vec::new();
    for point in original {
        if source.last().is_none_or(|last| !approx_xy(*last, *point)) {
            source.push(*point);
        }
    }
    if source.len() < 2 {
        return None;
    }
    for i in 1..source.len().saturating_sub(1) {
        let v_prev = (source[i].0 - source[i - 1].0, source[i].1 - source[i - 1].1);
        let v_next = (source[i + 1].0 - source[i].0, source[i + 1].1 - source[i].1);
        let n_prev = (v_prev.0 * v_prev.0 + v_prev.1 * v_prev.1).sqrt();
        let n_next = (v_next.0 * v_next.0 + v_next.1 * v_next.1).sqrt();
        if n_prev <= 1e-18 || n_next <= 1e-18 {
            return None;
        }
        let dot = (v_prev.0 * v_next.0 + v_prev.1 * v_next.1) / (n_prev * n_next);
        if dot < REVERSAL_DOT_THRESHOLD {
            return None;
        }
    }
    let offset_segment = |a: (f64, f64), b: (f64, f64)| -> ((f64, f64), (f64, f64)) {
        let v = (b.0 - a.0, b.1 - a.1);
        let len = (v.0 * v.0 + v.1 * v.1).sqrt();
        let perp = if len > EPSILON_MM {
            (
                -v.1 * f64::from(dir) * offset_dist / len,
                v.0 * f64::from(dir) * offset_dist / len,
            )
        } else {
            (0.0, 0.0)
        };
        ((a.0 + perp.0, a.1 + perp.1), (b.0 + perp.0, b.1 + perp.1))
    };
    let mut result = Vec::with_capacity(source.len());
    let mut first_join_index = 0usize;
    let mut l_prev = offset_segment(source[0], source[1]);
    result.push(l_prev.0);
    for i in 1..source.len() - 1 {
        let l_next = offset_segment(source[i], source[i + 1]);
        let prev_v = (source[i].0 - source[i - 1].0, source[i].1 - source[i - 1].1);
        let next_v = (source[i + 1].0 - source[i].0, source[i + 1].1 - source[i].1);
        let prev_len = (prev_v.0 * prev_v.0 + prev_v.1 * prev_v.1).sqrt();
        let next_len = (next_v.0 * next_v.0 + next_v.1 * next_v.1).sqrt();
        let previous = (prev_v.0 / prev_len, prev_v.1 / prev_len);
        let next = (next_v.0 / next_len, next_v.1 / next_len);
        let denominator = 1.0 + previous.0 * next.0 + previous.1 * next.1;
        let mut need_bevel = denominator <= 1e-9;
        let mut pt = source[i];
        if !need_bevel {
            let previous_normal = (-previous.1, previous.0);
            let next_normal = (-next.1, next.0);
            let miter = (
                (previous_normal.0 + next_normal.0) * f64::from(dir) * offset_dist / denominator,
                (previous_normal.1 + next_normal.1) * f64::from(dir) * offset_dist / denominator,
            );
            if (miter.0 * miter.0 + miter.1 * miter.1).sqrt() > MITER_LIMIT * offset_dist {
                need_bevel = true;
            } else {
                pt = (source[i].0 + miter.0, source[i].1 + miter.1);
            }
        }
        if need_bevel {
            if result.last().is_none_or(|last| !approx_xy(*last, l_prev.1)) {
                result.push(l_prev.1);
            }
            if result.last().is_none_or(|last| !approx_xy(*last, l_next.0)) {
                result.push(l_next.0);
            }
        } else {
            result.push(pt);
        }
        if i == 1 {
            first_join_index = result.len().saturating_sub(1);
        }
        l_prev = l_next;
    }
    result.push(l_prev.1);
    Some((result, first_join_index))
}

fn clip_polyline_end_simple(points: &mut Vec<(f64, f64)>, distance: f64) {
    if distance <= 0.0 {
        return;
    }
    let length = polyline_length_2d(points);
    let mut remaining = distance.min(length);
    while remaining > 0.0 {
        let Some(last) = points.pop() else {
            return;
        };
        let Some(prev) = points.last().copied() else {
            return;
        };
        let vx = prev.0 - last.0;
        let vy = prev.1 - last.1;
        let seg = (vx * vx + vy * vy).sqrt();
        if seg > remaining && seg > EPSILON_MM {
            let t = remaining / seg;
            points.push((last.0 + vx * t, last.1 + vy * t));
            return;
        }
        remaining -= seg;
    }
}

/// Port of canonical `offset_wipe_path_toward_support` (`WipePathHelpers.cpp`)
/// sufficient for the printed-prefix inward wipe: builds the offset candidate
/// toward earlier inner-wall support, validates material-side support against
/// the printed prefix and current wall, clips to `max_wipe_length`, and
/// returns the executable destinations after `wipe_start`.
pub(crate) fn offset_wipe_path_toward_support(
    loop_points: &[(f64, f64)],
    seam_start: (f64, f64),
    seam_end: (f64, f64),
    wipe_start: (f64, f64),
    preferred_dir: i32,
    offset_dist: f64,
    max_wipe_length: f64,
    support: &WipeInwardSupport,
    max_support_distance: f64,
) -> Option<Vec<(f64, f64)>> {
    if loop_points.len() < 2
        || support.inner_lines.is_empty()
        || offset_dist <= EPSILON_MM
        || max_wipe_length <= EPSILON_MM
        || max_support_distance <= EPSILON_MM
    {
        return None;
    }
    let original = loop_points.to_vec();
    let mut wrapped = Vec::new();
    if approx_xy(seam_start, seam_end) {
        let mut closing_index = original.len();
        while closing_index > 0 && approx_xy(original[closing_index - 1], seam_start) {
            closing_index -= 1;
        }
        if closing_index == 0 {
            return None;
        }
        wrapped.push(original[closing_index - 1]);
    } else {
        wrapped.push(seam_end);
    }
    wrapped.extend(original.iter().copied());

    let support_direction = nearest_point_on_lines(seam_end, &support.inner_lines)
        .map(|nearest| (nearest.0 - seam_end.0, nearest.1 - seam_end.1))?;
    let support_distance = (support_direction.0.powi(2) + support_direction.1.powi(2)).sqrt();
    if support_distance <= EPSILON_MM {
        return None;
    }
    let support_unit = (
        support_direction.0 / support_distance,
        support_direction.1 / support_distance,
    );

    let mut all_support_lines = support.printed_lines.clone();
    let current_lines: Vec<Line2> = loop_points
        .windows(2)
        .map(|pair| Line2 {
            a: pair[0],
            b: pair[1],
        })
        .collect();
    all_support_lines.extend(current_lines.iter().copied());
    let tolerance = f64::max(4.0 * EPSILON_MM, 0.1 * max_support_distance);

    let validate = |actual_path: &[(f64, f64)]| -> bool {
        if actual_path.len() < 2 {
            return false;
        }
        if point_lines_distance(wipe_start, &support.inner_lines)
            > MITER_LIMIT * max_support_distance + tolerance
        {
            return false;
        }
        let connector = (
            actual_path[1].0 - actual_path[0].0,
            actual_path[1].1 - actual_path[0].1,
        );
        let connector_len = (connector.0.powi(2) + connector.1.powi(2)).sqrt();
        if connector_len <= EPSILON_MM {
            return false;
        }
        let alignment = (connector.0 / connector_len) * support_unit.0
            + (connector.1 / connector_len) * support_unit.1;
        if alignment < MIN_SUPPORT_ALIGNMENT {
            return false;
        }
        for pair in actual_path.windows(2) {
            let mid = (0.5 * (pair[0].0 + pair[1].0), 0.5 * (pair[0].1 + pair[1].1));
            for sample in [pair[0], mid, pair[1]] {
                if point_lines_distance(sample, &all_support_lines)
                    > max_support_distance + tolerance
                {
                    return false;
                }
            }
        }
        let mut previous = wipe_start;
        for &point in actual_path.iter().skip(1) {
            if approx_xy(previous, point) {
                return false;
            }
            previous = point;
        }
        true
    };

    let candidate_for = |dir: i32| -> Option<Vec<(f64, f64)>> {
        let (offset_points, first_join_index) = build_offset_polyline(&wrapped, dir, offset_dist)?;
        if first_join_index == 0 || first_join_index >= offset_points.len() {
            return None;
        }
        let mut actual_path = Vec::with_capacity(offset_points.len() - first_join_index + 1);
        actual_path.push(wipe_start);
        actual_path.extend(offset_points.into_iter().skip(first_join_index));
        let actual_length = polyline_length_2d(&actual_path);
        if actual_length > max_wipe_length {
            clip_polyline_end_simple(&mut actual_path, actual_length - max_wipe_length);
        }
        if validate(&actual_path) {
            Some(actual_path[1..].to_vec())
        } else {
            None
        }
    };

    if let Some(candidate) = candidate_for(preferred_dir) {
        return Some(candidate);
    }
    if let Some(candidate) = candidate_for(-preferred_dir) {
        return Some(candidate);
    }
    // Direct inward fallback: short move from the extrusion end toward support.
    let direct_offset = offset_dist.min(support_distance);
    if direct_offset <= EPSILON_MM {
        return None;
    }
    let destination = (
        seam_end.0 + support_unit.0 * direct_offset,
        seam_end.1 + support_unit.1 * direct_offset,
    );
    if approx_xy(destination, wipe_start) {
        return None;
    }
    let actual_path = vec![wipe_start, destination];
    validate(&actual_path).then_some(vec![destination])
}
