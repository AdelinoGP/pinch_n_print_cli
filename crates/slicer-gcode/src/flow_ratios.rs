// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/GCode.cpp;
// src/libslic3r/GCode/SmallAreaInfillFlowCompensator.cpp;
// src/libslic3r/GCode/PchipInterpolatorHelper.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------

//! Extrusion flow-ratio multipliers and small-area infill flow compensation.
//!
//! Ports the flow-ratio block of canonical `GCode::_extrude` (`GCode.cpp`) and
//! `SmallAreaInfillFlowCompensator` / `PchipInterpolatorHelper`
//! (`SmallAreaInfillFlowCompensator.cpp`, `PchipInterpolatorHelper.cpp`).
//! The effective flow factor is multiplied into both the volumetric `E`
//! calculation and ADR-0072's `resolve_extrusion_feedrate` `flow_factor`
//! argument so explicit and automatic-volumetric speeds stay in sync.

use slicer_ir::resolved_config::DEFAULT_SMALL_AREA_INFILL_FLOW_COMPENSATION_MODEL;
use slicer_ir::{ConfigValue, ExtrusionRole, ResolvedConfig};

/// Config key for the SAFC model string.
pub const SMALL_AREA_INFILL_FLOW_COMPENSATION_MODEL_KEY: &str =
    "small_area_infill_flow_compensation_model";
/// Config key for the per-tool/per-filament flow ratio.
pub const FILAMENT_FLOW_RATIO_KEY: &str = "filament_flow_ratio";

const FLOW_RATIO_MIN: f64 = 0.0;
const FLOW_RATIO_MAX: f64 = 2.0;
const PRINT_FLOW_RATIO_MIN: f64 = 0.01;
const PRINT_FLOW_RATIO_MAX: f64 = 2.0;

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

fn parse_bool(key: &str, value: Option<&ConfigValue>, default: bool) -> Result<bool, String> {
    match value {
        None => Ok(default),
        Some(ConfigValue::Bool(value)) => Ok(*value),
        Some(other) => Err(format!(
            "config key '{key}': expected bool, got {}",
            variant_name(other)
        )),
    }
}

fn parse_ratio(
    key: &str,
    value: Option<&ConfigValue>,
    default: f64,
    min: f64,
    max: f64,
) -> Result<f64, String> {
    let value = match value {
        None => default,
        Some(ConfigValue::Float(value)) => *value,
        Some(ConfigValue::Int(value)) => *value as f64,
        Some(other) => {
            return Err(format!(
                "config key '{key}': expected float, got {}",
                variant_name(other)
            ))
        }
    };
    if !value.is_finite() || value < min || value > max {
        return Err(format!(
            "config key '{key}': value {value} is outside the allowed range [{min}, {max}]"
        ));
    }
    Ok(value)
}

/// The parsed flow-ratio configuration used at emission time.
///
/// All ratios default to their canonical values when the key is absent from
/// [`ResolvedConfig::extensions`] (bare emitter construction and tests without
/// resolved config keep the pre-packet identity behaviour). Authored values
/// are validated fail-closed, naming the offending key.
#[derive(Debug, Clone, PartialEq)]
pub struct FlowRatioConfig {
    print_flow_ratio: f64,
    filament_flow_ratio: f64,
    top_solid_infill_flow_ratio: f64,
    bottom_solid_infill_flow_ratio: f64,
    brim_flow_ratio: f64,
    set_other_flow_ratios: bool,
    outer_wall_flow_ratio: f64,
    inner_wall_flow_ratio: f64,
    overhang_flow_ratio: f64,
    sparse_infill_flow_ratio: f64,
    internal_solid_infill_flow_ratio: f64,
    gap_fill_flow_ratio: f64,
    support_flow_ratio: f64,
    support_interface_flow_ratio: f64,
    first_layer_flow_ratio: f64,
    small_area_infill_flow_compensation: bool,
    safc: Option<SmallAreaInfillFlowCompensator>,
}

impl FlowRatioConfig {
    /// Read and validate the flow-ratio keys from `config.extensions`.
    ///
    /// Malformed types, out-of-range values, and malformed SAFC model strings
    /// return an error naming the offending key.
    pub fn from_resolved_config(config: &ResolvedConfig) -> Result<Self, String> {
        let read = |key: &str, default: f64, min: f64, max: f64| {
            parse_ratio(key, config.extensions.get(key), default, min, max)
        };
        let print_flow_ratio = read(
            "print_flow_ratio",
            1.0,
            PRINT_FLOW_RATIO_MIN,
            PRINT_FLOW_RATIO_MAX,
        )?;
        let filament_flow_ratio =
            read(FILAMENT_FLOW_RATIO_KEY, 1.0, FLOW_RATIO_MIN, FLOW_RATIO_MAX)?;
        let top_solid_infill_flow_ratio = read(
            "top_solid_infill_flow_ratio",
            1.0,
            FLOW_RATIO_MIN,
            FLOW_RATIO_MAX,
        )?;
        let bottom_solid_infill_flow_ratio = read(
            "bottom_solid_infill_flow_ratio",
            1.0,
            FLOW_RATIO_MIN,
            FLOW_RATIO_MAX,
        )?;
        let brim_flow_ratio = read("brim_flow_ratio", 1.0, FLOW_RATIO_MIN, FLOW_RATIO_MAX)?;
        let set_other_flow_ratios = parse_bool(
            "set_other_flow_ratios",
            config.extensions.get("set_other_flow_ratios"),
            false,
        )?;
        let outer_wall_flow_ratio =
            read("outer_wall_flow_ratio", 1.0, FLOW_RATIO_MIN, FLOW_RATIO_MAX)?;
        let inner_wall_flow_ratio =
            read("inner_wall_flow_ratio", 1.0, FLOW_RATIO_MIN, FLOW_RATIO_MAX)?;
        let overhang_flow_ratio = read("overhang_flow_ratio", 1.0, FLOW_RATIO_MIN, FLOW_RATIO_MAX)?;
        let sparse_infill_flow_ratio = read(
            "sparse_infill_flow_ratio",
            1.0,
            FLOW_RATIO_MIN,
            FLOW_RATIO_MAX,
        )?;
        let internal_solid_infill_flow_ratio = read(
            "internal_solid_infill_flow_ratio",
            1.0,
            FLOW_RATIO_MIN,
            FLOW_RATIO_MAX,
        )?;
        let gap_fill_flow_ratio = read("gap_fill_flow_ratio", 1.0, FLOW_RATIO_MIN, FLOW_RATIO_MAX)?;
        let support_flow_ratio = read("support_flow_ratio", 1.0, FLOW_RATIO_MIN, FLOW_RATIO_MAX)?;
        let support_interface_flow_ratio = read(
            "support_interface_flow_ratio",
            1.0,
            FLOW_RATIO_MIN,
            FLOW_RATIO_MAX,
        )?;
        let first_layer_flow_ratio = read(
            "first_layer_flow_ratio",
            1.0,
            FLOW_RATIO_MIN,
            FLOW_RATIO_MAX,
        )?;
        let small_area_infill_flow_compensation = parse_bool(
            "small_area_infill_flow_compensation",
            config.extensions.get("small_area_infill_flow_compensation"),
            false,
        )?;
        let safc = if small_area_infill_flow_compensation {
            let model_text = match config
                .extensions
                .get(SMALL_AREA_INFILL_FLOW_COMPENSATION_MODEL_KEY)
            {
                None => DEFAULT_SMALL_AREA_INFILL_FLOW_COMPENSATION_MODEL.to_owned(),
                Some(ConfigValue::String(text)) => text.clone(),
                Some(ConfigValue::List(items)) => items
                    .iter()
                    .map(|item| match item {
                        ConfigValue::String(line) => Ok(line.as_str()),
                        other => Err(format!(
                            "config key '{SMALL_AREA_INFILL_FLOW_COMPENSATION_MODEL_KEY}': expected \
                             String or List<String>, got List containing {}",
                            variant_name(other)
                        )),
                    })
                    .collect::<Result<Vec<_>, _>>()?
                    .join("\n"),
                Some(other) => {
                    return Err(format!(
                        "config key '{SMALL_AREA_INFILL_FLOW_COMPENSATION_MODEL_KEY}': expected \
                         String, got {}",
                        variant_name(other)
                    ))
                }
            };
            Some(SmallAreaInfillFlowCompensator::from_model_text(
                &model_text,
            )?)
        } else {
            None
        };
        Ok(Self {
            print_flow_ratio,
            filament_flow_ratio,
            top_solid_infill_flow_ratio,
            bottom_solid_infill_flow_ratio,
            brim_flow_ratio,
            set_other_flow_ratios,
            outer_wall_flow_ratio,
            inner_wall_flow_ratio,
            overhang_flow_ratio,
            sparse_infill_flow_ratio,
            internal_solid_infill_flow_ratio,
            gap_fill_flow_ratio,
            support_flow_ratio,
            support_interface_flow_ratio,
            first_layer_flow_ratio,
            small_area_infill_flow_compensation,
            safc,
        })
    }

    /// Effective `filament_flow_ratio` for `tool_config`: the per-tool overlay
    /// value when present (validated fail-closed), else the validated global
    /// value.
    pub fn filament_flow_ratio_for_tool(
        &self,
        tool_config: Option<&ResolvedConfig>,
    ) -> Result<f64, String> {
        parse_ratio(
            FILAMENT_FLOW_RATIO_KEY,
            tool_config.and_then(|config| config.extensions.get(FILAMENT_FLOW_RATIO_KEY)),
            1.0,
            FLOW_RATIO_MIN,
            FLOW_RATIO_MAX,
        )
        .map(|value| {
            if tool_config
                .and_then(|config| config.extensions.get(FILAMENT_FLOW_RATIO_KEY))
                .is_some()
            {
                value
            } else {
                self.filament_flow_ratio
            }
        })
    }

    /// Combined role multiplier: `print_flow_ratio * filament_flow_ratio *
    /// unconditional_role_ratio * gated_role_ratio * first_layer_mult`.
    ///
    /// Mirrors canonical `GCode::_extrude`'s mutually exclusive
    /// unconditional branch (`TopSolidInfill` / `BottomSolidInfill` / `Brim`),
    /// the `set_other_flow_ratios`-gated role branch (where
    /// `OverhangPerimeter` takes `overhang_flow_ratio` and wall roles take
    /// their wall ratios), and the first-layer modifier (layer 0, excluding
    /// `Brim` and `Skirt`, including `WipeTower`).
    pub fn role_flow_multiplier(
        &self,
        role: &ExtrusionRole,
        tool_filament_flow_ratio: f64,
        _is_overhang_point: bool,
        is_first_layer: bool,
    ) -> f64 {
        let unconditional_role_ratio = match role {
            ExtrusionRole::TopSolidInfill => self.top_solid_infill_flow_ratio,
            ExtrusionRole::BottomSolidInfill => self.bottom_solid_infill_flow_ratio,
            ExtrusionRole::Brim => self.brim_flow_ratio,
            _ => 1.0,
        };
        let gated_role_ratio = if self.set_other_flow_ratios {
            match role {
                // Canonical `GCode::_extrude`: `erOverhangPerimeter` takes
                // `overhang_flow_ratio`. Selection is role-based after the
                // ticket-189 geometric split; wall roles never take the
                // overhang ratio from per-point classifier marks.
                ExtrusionRole::OverhangPerimeter => self.overhang_flow_ratio,
                ExtrusionRole::OuterWall => self.outer_wall_flow_ratio,
                ExtrusionRole::InnerWall | ExtrusionRole::ThinWall => self.inner_wall_flow_ratio,
                ExtrusionRole::SparseInfill => self.sparse_infill_flow_ratio,
                ExtrusionRole::InternalSolidInfill => self.internal_solid_infill_flow_ratio,
                ExtrusionRole::GapFill => self.gap_fill_flow_ratio,
                ExtrusionRole::SupportMaterial => self.support_flow_ratio,
                ExtrusionRole::SupportInterface | ExtrusionRole::SupportBaseInterface => {
                    self.support_interface_flow_ratio
                }
                _ => 1.0,
            }
        } else {
            1.0
        };
        let first_layer_mult = if self.set_other_flow_ratios
            && is_first_layer
            && !matches!(role, ExtrusionRole::Brim | ExtrusionRole::Skirt)
        {
            self.first_layer_flow_ratio
        } else {
            1.0
        };
        self.print_flow_ratio
            * tool_filament_flow_ratio
            * unconditional_role_ratio
            * gated_role_ratio
            * first_layer_mult
    }

    /// Small-area infill flow-compensation multiplier for one segment.
    ///
    /// Eligible roles are `InternalSolidInfill`, `TopSolidInfill`, and
    /// `BottomSolidInfill`; every other role (or an inactive SAFC) returns
    /// `1.0`.
    pub fn safc_multiplier(&self, role: &ExtrusionRole, segment_length_mm: f64) -> f64 {
        match &self.safc {
            Some(compensator)
                if matches!(
                    role,
                    ExtrusionRole::InternalSolidInfill
                        | ExtrusionRole::TopSolidInfill
                        | ExtrusionRole::BottomSolidInfill
                ) =>
            {
                compensator.flow_comp_model(segment_length_mm)
            }
            _ => 1.0,
        }
    }

    /// Effective flow factor for one point/move:
    /// `point_flow_factor * role_mult * safc_mult`.
    pub fn effective_flow_factor(
        &self,
        point_flow_factor: f64,
        role: &ExtrusionRole,
        tool_filament_flow_ratio: f64,
        is_overhang_point: bool,
        is_first_layer: bool,
        segment_length_mm: f64,
    ) -> f64 {
        point_flow_factor
            * self.role_flow_multiplier(
                role,
                tool_filament_flow_ratio,
                is_overhang_point,
                is_first_layer,
            )
            * self.safc_multiplier(role, segment_length_mm)
    }

    /// Whether small-area infill flow compensation is enabled.
    #[must_use]
    pub fn small_area_infill_flow_compensation_enabled(&self) -> bool {
        self.small_area_infill_flow_compensation
    }
}

/// Canonical one-ULP tolerance (`nearly_equal` in
/// `SmallAreaInfillFlowCompensator.cpp`).
fn nearly_equal(a: f64, b: f64) -> bool {
    a.next_down() <= b && a.next_up() >= b
}

/// Fritsch-Carlson monotone cubic Hermite (PCHIP) interpolator and model
/// validator ported from `SmallAreaInfillFlowCompensator.cpp` and
/// `PchipInterpolatorHelper.cpp`.
#[derive(Debug, Clone, PartialEq)]
pub struct SmallAreaInfillFlowCompensator {
    x: Vec<f64>,
    y: Vec<f64>,
    h: Vec<f64>,
    d: Vec<f64>,
}

impl SmallAreaInfillFlowCompensator {
    /// Parse and validate a model string (lines of `length_mm,factor`, optional
    /// trailing `;`, blank lines ignored).
    ///
    /// Errors name [`SMALL_AREA_INFILL_FLOW_COMPENSATION_MODEL_KEY`].
    pub fn from_model_text(text: &str) -> Result<Self, String> {
        let error = |detail: String| {
            format!("config key '{SMALL_AREA_INFILL_FLOW_COMPENSATION_MODEL_KEY}': {detail}")
        };
        let mut e_lengths: Vec<f64> = Vec::new();
        let mut flow_comps: Vec<f64> = Vec::new();
        for raw_line in text.lines() {
            let mut line = raw_line.trim();
            if let Some(stripped) = line.strip_suffix(';') {
                line = stripped.trim();
            }
            if line.is_empty() {
                continue;
            }
            let mut parts = line.split(',');
            let length_text = parts.next().unwrap_or("").trim();
            let factor_text = parts
                .next()
                .ok_or_else(|| error(format!("line {raw_line:?} is missing the flow factor")))?
                .trim();
            if parts.next().is_some() {
                return Err(error(format!(
                    "line {raw_line:?} has more than two comma-separated values"
                )));
            }
            if length_text.is_empty() || factor_text.is_empty() {
                return Err(error(format!("line {raw_line:?} has an empty value")));
            }
            let length = length_text
                .parse::<f64>()
                .map_err(|_| error(format!("line {raw_line:?} has a non-numeric length")))?;
            let factor = factor_text
                .parse::<f64>()
                .map_err(|_| error(format!("line {raw_line:?} has a non-numeric factor")))?;
            if !length.is_finite() || !factor.is_finite() {
                return Err(error(format!(
                    "line {raw_line:?} must contain finite numbers"
                )));
            }
            e_lengths.push(length);
            flow_comps.push(factor);
        }

        if e_lengths.len() < 2 {
            return Err(error(
                "model must contain at least two data points".to_owned(),
            ));
        }
        if !nearly_equal(e_lengths[0], 0.0) {
            return Err(error(format!(
                "first extrusion length must be 0, got {}",
                e_lengths[0]
            )));
        }
        for i in 1..e_lengths.len() {
            if nearly_equal(e_lengths[i], 0.0) {
                return Err(error(format!(
                    "only the first extrusion length can be 0, got {} at point {i}",
                    e_lengths[i]
                )));
            }
            if e_lengths[i] <= e_lengths[i - 1] {
                return Err(error(format!(
                    "extrusion lengths must be strictly increasing, got {} after {} at point {i}",
                    e_lengths[i],
                    e_lengths[i - 1]
                )));
            }
        }
        for i in 1..flow_comps.len() {
            if flow_comps[i] <= flow_comps[i - 1] {
                return Err(error(format!(
                    "flow compensation factors must strictly increase, got {} after {} at point {i}",
                    flow_comps[i],
                    flow_comps[i - 1]
                )));
            }
        }
        if !nearly_equal(*flow_comps.last().unwrap_or(&f64::NAN), 1.0) {
            return Err(error(format!(
                "final compensation factor must be 1.0, got {}",
                flow_comps.last().copied().unwrap_or(f64::NAN)
            )));
        }

        let n = e_lengths.len() - 1;
        let mut h = Vec::with_capacity(n);
        let mut delta = Vec::with_capacity(n);
        for i in 0..n {
            let h_i = e_lengths[i + 1] - e_lengths[i];
            h.push(h_i);
            delta.push((flow_comps[i + 1] - flow_comps[i]) / h_i);
        }
        let mut d = vec![0.0; n + 1];
        d[0] = delta[0];
        d[n] = delta[n - 1];
        for i in 1..n {
            if delta[i - 1] * delta[i] > 0.0 {
                let w1 = 2.0 * h[i] + h[i - 1];
                let w2 = h[i] + 2.0 * h[i - 1];
                d[i] = (w1 + w2) / (w1 / delta[i - 1] + w2 / delta[i]);
            } else {
                d[i] = 0.0;
            }
        }
        Ok(Self {
            x: e_lengths,
            y: flow_comps,
            h,
            d,
        })
    }

    /// Maximum modified line length: the last model knot.
    #[must_use]
    pub fn max_modified_length(&self) -> f64 {
        self.x.last().copied().unwrap_or(0.0)
    }

    /// Canonical `flow_comp_model`: `1.0` at zero length or beyond the last
    /// knot, otherwise the PCHIP interpolation at `line_length`.
    #[must_use]
    pub fn flow_comp_model(&self, line_length: f64) -> f64 {
        if line_length == 0.0 || line_length > self.max_modified_length() {
            return 1.0;
        }
        self.interpolate(line_length)
    }

    /// Canonical PCHIP evaluation (`PchipInterpolatorHelper::interpolate`).
    fn interpolate(&self, xi: f64) -> f64 {
        let Some(&front) = self.x.first() else {
            return 1.0;
        };
        let Some(&back) = self.x.last() else {
            return 1.0;
        };
        if xi <= front {
            return self.y[0];
        }
        if xi >= back {
            return self.y[self.y.len() - 1];
        }
        let index = self.x.partition_point(|&value| value < xi);
        let i = index - 1;
        let h_i = self.h[i];
        let t = (xi - self.x[i]) / h_i;
        let t2 = t * t;
        let t3 = t2 * t;
        let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
        let h10 = t3 - 2.0 * t2 + t;
        let h01 = -2.0 * t3 + 3.0 * t2;
        let h11 = t3 - t2;
        h00 * self.y[i] + h10 * h_i * self.d[i] + h01 * self.y[i + 1] + h11 * h_i * self.d[i + 1]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config_with(entries: &[(&str, ConfigValue)]) -> ResolvedConfig {
        let mut config = ResolvedConfig::default();
        for (key, value) in entries {
            config.extensions.insert((*key).to_owned(), value.clone());
        }
        config
    }

    #[test]
    fn canonical_model_knots_and_out_of_range_lengths_match_pchip() {
        let comp = SmallAreaInfillFlowCompensator::from_model_text(
            DEFAULT_SMALL_AREA_INFILL_FLOW_COMPENSATION_MODEL,
        )
        .expect("canonical default model must parse");
        assert_eq!(comp.max_modified_length(), 10.0);
        assert_eq!(comp.flow_comp_model(0.0), 1.0);
        assert_eq!(comp.flow_comp_model(0.2), 0.4444);
        assert_eq!(comp.flow_comp_model(2.0), 0.8889);
        assert_eq!(comp.flow_comp_model(10.0), 1.0);
        assert_eq!(comp.flow_comp_model(12.0), 1.0);
        // Hand-computed Fritsch-Carlson Hermite value at 0.5 mm: interior of
        // the [0.4, 0.6] interval, not the linear midpoint (0.6602).
        let value = comp.flow_comp_model(0.5);
        assert!(
            (value - 0.6663822828063748).abs() < 1e-12,
            "PCHIP at 0.5 mm must equal the Hermite evaluation, got {value}"
        );
        assert!(value > 0.6145 && value < 0.7059);
    }

    #[test]
    fn trailing_semicolon_and_blank_lines_are_accepted() {
        let comp = SmallAreaInfillFlowCompensator::from_model_text("\n0,0;\n 0.5,0.5 ;\n\n10,1;\n")
            .expect("semicolon-terminated lines must parse");
        assert_eq!(comp.flow_comp_model(0.5), 0.5);
        assert_eq!(comp.flow_comp_model(11.0), 1.0);
    }

    #[test]
    fn malformed_models_fail_closed_naming_the_key() {
        let cases = [
            ("0.1,0\n10,1", "first extrusion length must be 0"),
            ("0,0\n0.5,0.5\n0.5,1", "strictly increasing"),
            ("0,0\n0.5,0.5\n0.2,1", "strictly increasing"),
            ("0,0\n1,0.5\n2,0.5", "strictly increase"),
            ("0,0\n10,0.9", "final compensation factor must be 1.0"),
            ("0,0\nabc,1", "non-numeric"),
            ("0,0\n5", "missing the flow factor"),
            ("0,0", "at least two data points"),
        ];
        for (model, needle) in cases {
            let error = SmallAreaInfillFlowCompensator::from_model_text(model)
                .expect_err("malformed model must be rejected");
            assert!(
                error.contains(SMALL_AREA_INFILL_FLOW_COMPENSATION_MODEL_KEY),
                "error must name the model key, got {error}"
            );
            assert!(
                error.contains(needle),
                "error must explain {needle:?}, got {error}"
            );
        }
    }

    #[test]
    fn role_multipliers_follow_canonical_precedence_and_gating() {
        let config = config_with(&[
            ("print_flow_ratio", ConfigValue::Float(0.8)),
            ("filament_flow_ratio", ConfigValue::Float(0.9)),
            ("top_solid_infill_flow_ratio", ConfigValue::Float(0.5)),
            ("bottom_solid_infill_flow_ratio", ConfigValue::Float(0.7)),
            ("brim_flow_ratio", ConfigValue::Float(0.6)),
            ("set_other_flow_ratios", ConfigValue::Bool(true)),
            ("outer_wall_flow_ratio", ConfigValue::Float(0.4)),
            ("inner_wall_flow_ratio", ConfigValue::Float(0.3)),
            ("overhang_flow_ratio", ConfigValue::Float(0.2)),
            ("first_layer_flow_ratio", ConfigValue::Float(0.5)),
        ]);
        let ratios = FlowRatioConfig::from_resolved_config(&config).expect("valid ratios");
        let close = |actual: f64, expected: f64| {
            assert!(
                (actual - expected).abs() < 1e-12,
                "expected {expected}, got {actual}"
            );
        };
        // Unconditional ratio applies only to its role; first layer compounds
        // except for Brim and Skirt.
        close(
            ratios.role_flow_multiplier(&ExtrusionRole::TopSolidInfill, 0.9, false, true),
            0.8 * 0.9 * 0.5 * 0.5,
        );
        close(
            ratios.role_flow_multiplier(&ExtrusionRole::Brim, 0.9, false, true),
            0.8 * 0.9 * 0.6,
        );
        close(
            ratios.role_flow_multiplier(&ExtrusionRole::Skirt, 0.9, false, true),
            0.8 * 0.9,
        );
        // OverhangPerimeter takes overhang_flow_ratio; a point-level
        // classifier mark on OuterWall does not override the role ratio.
        close(
            ratios.role_flow_multiplier(&ExtrusionRole::OverhangPerimeter, 0.9, false, false),
            0.8 * 0.9 * 0.2,
        );
        close(
            ratios.role_flow_multiplier(&ExtrusionRole::OuterWall, 0.9, true, false),
            0.8 * 0.9 * 0.4,
        );
        close(
            ratios.role_flow_multiplier(&ExtrusionRole::OuterWall, 0.9, false, false),
            0.8 * 0.9 * 0.4,
        );
        close(
            ratios.role_flow_multiplier(&ExtrusionRole::InnerWall, 0.9, false, false),
            0.8 * 0.9 * 0.3,
        );
        // WipeTower has no role ratio but receives first_layer_flow_ratio.
        close(
            ratios.role_flow_multiplier(&ExtrusionRole::WipeTower, 0.9, false, true),
            0.8 * 0.9 * 0.5,
        );
        close(
            ratios.role_flow_multiplier(&ExtrusionRole::WipeTower, 0.9, false, false),
            0.8 * 0.9,
        );
    }

    #[test]
    fn gated_ratios_are_ignored_when_master_gate_is_false() {
        let config = config_with(&[
            ("set_other_flow_ratios", ConfigValue::Bool(false)),
            ("outer_wall_flow_ratio", ConfigValue::Float(0.4)),
            ("overhang_flow_ratio", ConfigValue::Float(0.2)),
            ("first_layer_flow_ratio", ConfigValue::Float(0.5)),
        ]);
        let ratios = FlowRatioConfig::from_resolved_config(&config).expect("valid ratios");
        assert_eq!(
            ratios.role_flow_multiplier(&ExtrusionRole::OuterWall, 1.0, true, true),
            1.0
        );
    }

    #[test]
    fn out_of_range_and_mistyped_ratios_fail_closed_naming_the_key() {
        let cases = [
            (
                "print_flow_ratio",
                ConfigValue::Float(0.0),
                "print_flow_ratio",
            ),
            (
                "print_flow_ratio",
                ConfigValue::Float(2.1),
                "print_flow_ratio",
            ),
            (
                "outer_wall_flow_ratio",
                ConfigValue::Float(-0.1),
                "outer_wall_flow_ratio",
            ),
            (
                "set_other_flow_ratios",
                ConfigValue::String("yes".to_owned()),
                "set_other_flow_ratios",
            ),
            (
                "small_area_infill_flow_compensation",
                ConfigValue::Int(1),
                "small_area_infill_flow_compensation",
            ),
        ];
        for (key, value, expected_key) in cases {
            let error = FlowRatioConfig::from_resolved_config(&config_with(&[(key, value)]))
                .expect_err("invalid flow ratio config must fail");
            assert!(
                error.contains(expected_key),
                "error must name {expected_key}, got {error}"
            );
        }
    }

    #[test]
    fn malformed_model_fails_through_from_resolved_config_naming_the_key() {
        let config = config_with(&[
            (
                "small_area_infill_flow_compensation",
                ConfigValue::Bool(true),
            ),
            (
                SMALL_AREA_INFILL_FLOW_COMPENSATION_MODEL_KEY,
                ConfigValue::String("0.5,0\n10,1".to_owned()),
            ),
        ]);
        let error = FlowRatioConfig::from_resolved_config(&config)
            .expect_err("malformed model must fail through the config seam");
        assert!(
            error.contains(SMALL_AREA_INFILL_FLOW_COMPENSATION_MODEL_KEY),
            "error must name the model key, got {error}"
        );
    }
}
