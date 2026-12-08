// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Support/TreeSupportCommon.hpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------

//! Settings structs and radius/clearance formulas for canonical `TreeSupport3D`.

use std::f64::consts::{FRAC_PI_2, PI};

use slicer_ir::{ConfigValue, ConfigView};
use slicer_sdk::coords::mm_to_units;

use super::{round_up_divide_usize, CANONICAL_EPSILON_MM};

/// Raw parsed configuration values for the organic tree planner.
///
/// Missing keys fall back to their manifest defaults so partial `ConfigView`
/// test fixtures construct without failing.
#[derive(Clone, Debug, PartialEq)]
pub struct OrganicConfig {
    /// Maximum overhang angle in degrees (`tree_support_branch_angle_organic`, default `40.0`).
    pub branch_angle_organic_deg: f32,
    /// Preferred branch angle in degrees when not avoiding the model (`tree_support_angle_slow`, default `25.0`).
    pub angle_slow_deg: f32,
    /// Initial trunk/branch diameter in mm (`tree_support_branch_diameter_organic`, default `2.0`).
    pub branch_diameter_organic_mm: f32,
    /// Horizontal tip spacing on non-roof overhangs in mm (`tree_support_branch_distance_organic`, default `1.0`).
    pub branch_distance_organic_mm: f32,
    /// Branch tip diameter in mm (`tree_support_tip_diameter`, default `0.8`).
    pub tip_diameter_mm: f32,
    /// Top tip density percent magnitude (`tree_support_top_rate`, default `30.0` for `"30%"`).
    pub top_rate_percent: f64,
    /// Bottom Z distance between bottom support interface and model in mm (`support_bottom_z_distance`, default `0.2`).
    pub bottom_z_distance_mm: f32,
    /// Top interface line spacing in mm (`support_interface_spacing`, default `0.4`).
    pub interface_spacing_mm: f32,
}

impl Default for OrganicConfig {
    fn default() -> Self {
        Self {
            branch_angle_organic_deg: 40.0,
            angle_slow_deg: 25.0,
            branch_diameter_organic_mm: 2.0,
            branch_distance_organic_mm: 1.0,
            tip_diameter_mm: 0.8,
            top_rate_percent: 30.0,
            bottom_z_distance_mm: 0.2,
            interface_spacing_mm: 0.4,
        }
    }
}

fn read_f32_or(config: &ConfigView, key: &str, default: f32) -> f32 {
    match config.get(key) {
        Some(ConfigValue::Float(v)) if v.is_finite() => *v as f32,
        Some(ConfigValue::Int(v)) => *v as f32,
        _ => default,
    }
}

fn read_percent_magnitude_or(config: &ConfigView, key: &str, default: f64) -> f64 {
    match config.get(key) {
        Some(ConfigValue::Percent(v)) if v.is_finite() => *v,
        Some(ConfigValue::Float(v)) if v.is_finite() => *v,
        Some(ConfigValue::Int(v)) => *v as f64,
        Some(ConfigValue::FloatOrPercent { value, .. }) if value.is_finite() => *value,
        Some(ConfigValue::String(s)) => s
            .trim()
            .trim_end_matches('%')
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .unwrap_or(default),
        _ => default,
    }
}

impl OrganicConfig {
    /// Parse organic planner settings from a `ConfigView`, falling back to
    /// manifest defaults for any omitted key.
    #[must_use]
    pub fn from_config(config: &ConfigView) -> Self {
        let d = Self::default();
        Self {
            branch_angle_organic_deg: read_f32_or(
                config,
                "tree_support_branch_angle_organic",
                d.branch_angle_organic_deg,
            ),
            angle_slow_deg: read_f32_or(config, "tree_support_angle_slow", d.angle_slow_deg),
            branch_diameter_organic_mm: read_f32_or(
                config,
                "tree_support_branch_diameter_organic",
                d.branch_diameter_organic_mm,
            ),
            branch_distance_organic_mm: read_f32_or(
                config,
                "tree_support_branch_distance_organic",
                d.branch_distance_organic_mm,
            ),
            tip_diameter_mm: read_f32_or(config, "tree_support_tip_diameter", d.tip_diameter_mm),
            top_rate_percent: read_percent_magnitude_or(
                config,
                "tree_support_top_rate",
                d.top_rate_percent,
            )
            .max(1.0),
            bottom_z_distance_mm: read_f32_or(
                config,
                "support_bottom_z_distance",
                d.bottom_z_distance_mm,
            )
            .max(0.0),
            interface_spacing_mm: read_f32_or(
                config,
                "support_interface_spacing",
                d.interface_spacing_mm,
            )
            .max(0.0),
        }
    }
}

/// Canonical `TreeSupport3D::InterfacePreference`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum InterfacePreference {
    /// Interface areas overwrite support body regions.
    #[default]
    InterfaceAreaOverwritesSupport,
    /// Support body overwrites interface areas.
    SupportAreaOverwritesInterface,
    /// Interface infill lines overwrite support infill.
    InterfaceLinesOverwriteSupport,
    /// Support infill lines overwrite interface lines.
    SupportLinesOverwriteInterface,
    /// Neither overwrites the other.
    Nothing,
}

/// Port of canonical `TreeSupport3D::TreeSupportMeshGroupSettings`.
#[derive(Clone, Debug)]
pub struct OrganicMeshGroupSettings {
    /// Nominal layer height in PnP scaled units (`1 unit = 100 nm`).
    pub layer_height: i64,
    /// Contour simplification tolerance in PnP scaled units (`0.025 mm`).
    pub resolution: i64,
    /// Minimum feature size in PnP scaled units (`0.1 mm`).
    pub min_feature_size: i64,
    /// Support body extrusion width in PnP scaled units.
    pub support_line_width: i64,
    /// Support roof/interface extrusion width in PnP scaled units.
    pub support_roof_line_width: i64,
    /// Whether top support interfaces (roofs) are enabled.
    pub support_roof_enable: bool,
    /// Configured number of top interface layers.
    pub support_roof_layers: usize,
    /// Whether bottom support interfaces (floors) are enabled.
    pub support_floor_enable: bool,
    /// Configured number of bottom interface layers.
    pub support_floor_layers: usize,
    /// Whether branches are restricted to land on the build plate (`support_on_build_plate_only`).
    pub support_material_buildplate_only: bool,
    /// Regular horizontal support-to-object clearance in PnP scaled units.
    pub support_xy_distance: i64,
    /// Reduced horizontal clearance near overhangs in PnP scaled units.
    pub support_xy_distance_overhang: i64,
    /// Vertical top Z distance in PnP scaled units.
    pub support_top_distance: i64,
    /// Vertical bottom Z distance in PnP scaled units.
    pub support_bottom_distance: i64,
    /// Center-to-center spacing for roof infill sampling (`support_interface_spacing + roof_line_width`).
    pub support_roof_line_distance: i64,
    /// Minimum roof island area in squared PnP units (`(1.0 mm)^2`).
    pub minimum_roof_area: f64,
    /// Minimum regular overhang area in squared PnP units (`0.0`).
    pub minimum_support_area: f64,
    /// Minimum bottom interface area in squared PnP units (`(1.0 mm)^2`).
    pub minimum_bottom_area: f64,
    /// Maximum branch angle in radians (`clamped to [0, pi/2 - EPSILON]`).
    pub support_tree_angle: f64,
    /// Preferred slow branch angle in radians (`clamped to [0, support_tree_angle - EPSILON]`).
    pub support_tree_angle_slow: f64,
    /// Target trunk/branch diameter in PnP scaled units.
    pub support_tree_branch_diameter: i64,
    /// Branch tip diameter in PnP scaled units (`clamped to [0, branch_diameter]`).
    pub support_tree_tip_diameter: i64,
    /// Branch flare angle in radians (`tree_support_branch_diameter_angle`).
    pub support_tree_branch_diameter_angle: f64,
    /// Horizontal tip spacing on regular overhangs in PnP scaled units.
    pub support_tree_branch_distance: i64,
    /// Top tip density rate (percent magnitude, e.g. `30.0`).
    pub support_tree_top_rate: f64,
    /// Canonical organic trunk base diameter (`7.5 mm`, i.e., `bp_radius = 3.75 mm`).
    pub support_tree_bp_diameter: i64,
    /// Max diameter increase allowed when merging to-model and to-buildplate branches (`1.0 mm`).
    pub support_tree_max_diameter_increase_by_merges_when_support_to_model: i64,
    /// Minimum vertical height before a non-roof to-model stub is pruned (`1.0 mm`).
    pub support_tree_min_height_to_model: i64,
    /// Raw configured `tree_support_wall_count` (`0` = canonical auto).
    pub support_wall_count_raw: u32,
    /// Effective wall loop count (`max(1, raw)`).
    pub support_wall_count: u32,
    /// Number of base-material top interface layers (`num_top_base_interface_layers`).
    pub num_top_base_interface_layers: usize,
}

impl OrganicMeshGroupSettings {
    /// Construct canonical organic mesh-group settings from PnP planner inputs.
    #[allow(clippy::too_many_arguments)]
    #[must_use]
    pub fn new(
        nominal_layer_height_mm: f32,
        support_line_width_mm: f32,
        roof_line_width_mm: f32,
        external_perimeter_width_mm: f32,
        support_object_xy_distance_mm: f32,
        top_z_distance_mm: f32,
        branch_diameter_angle_deg: f32,
        support_interface_top_layers: i32,
        num_top_base_interface_layers: i32,
        support_interface_bottom_layers: i32,
        support_on_build_plate_only: bool,
        tree_support_wall_count: u32,
        organic: &OrganicConfig,
    ) -> Self {
        let layer_height = mm_to_units(nominal_layer_height_mm.max(0.01)).max(1);
        let support_line_width = mm_to_units(support_line_width_mm.max(0.05)).max(1);
        let support_roof_line_width = mm_to_units(roof_line_width_mm.max(0.05)).max(1);
        let support_xy_distance = mm_to_units(support_object_xy_distance_mm.max(0.0));
        let ext_perim_half = mm_to_units((0.5 * external_perimeter_width_mm).max(0.0));
        let support_xy_distance_overhang = support_xy_distance.min(ext_perim_half);

        let support_roof_layers = support_interface_top_layers.max(0) as usize;
        let support_floor_layers = support_interface_bottom_layers.max(0) as usize;
        let num_top_base_interface_layers =
            (num_top_base_interface_layers.max(0) as usize).min(support_roof_layers);

        let support_tree_angle = (organic.branch_angle_organic_deg as f64)
            .to_radians()
            .clamp(0.0, FRAC_PI_2 - CANONICAL_EPSILON_MM);
        let support_tree_angle_slow = (organic.angle_slow_deg as f64)
            .to_radians()
            .clamp(0.0, (support_tree_angle - CANONICAL_EPSILON_MM).max(0.0));
        let support_tree_branch_diameter =
            mm_to_units(organic.branch_diameter_organic_mm.max(0.1)).max(2);
        let support_tree_tip_diameter =
            mm_to_units(organic.tip_diameter_mm.max(0.0)).clamp(0, support_tree_branch_diameter);
        let support_tree_branch_diameter_angle = (branch_diameter_angle_deg as f64)
            .to_radians()
            .clamp(0.0, FRAC_PI_2 - CANONICAL_EPSILON_MM);
        let support_tree_branch_distance =
            mm_to_units(organic.branch_distance_organic_mm.max(0.05)).max(1);

        let one_mm_units = mm_to_units(1.0) as f64;
        Self {
            layer_height,
            resolution: mm_to_units(0.025).max(1),
            min_feature_size: mm_to_units(0.1).max(1),
            support_line_width,
            support_roof_line_width,
            support_roof_enable: support_roof_layers > 0,
            support_roof_layers,
            support_floor_enable: support_floor_layers > 0,
            support_floor_layers,
            support_material_buildplate_only: support_on_build_plate_only,
            support_xy_distance,
            support_xy_distance_overhang,
            support_top_distance: mm_to_units(top_z_distance_mm.max(0.0)),
            support_bottom_distance: mm_to_units(organic.bottom_z_distance_mm.max(0.0)),
            support_roof_line_distance: mm_to_units(organic.interface_spacing_mm.max(0.0))
                + support_roof_line_width,
            minimum_roof_area: one_mm_units * one_mm_units,
            minimum_support_area: 0.0,
            minimum_bottom_area: one_mm_units * one_mm_units,
            support_tree_angle,
            support_tree_angle_slow,
            support_tree_branch_diameter,
            support_tree_tip_diameter,
            support_tree_branch_diameter_angle,
            support_tree_branch_distance,
            support_tree_top_rate: organic.top_rate_percent.max(1.0),
            support_tree_bp_diameter: mm_to_units(7.5),
            support_tree_max_diameter_increase_by_merges_when_support_to_model: mm_to_units(1.0),
            support_tree_min_height_to_model: mm_to_units(1.0),
            support_wall_count_raw: tree_support_wall_count,
            support_wall_count: tree_support_wall_count.max(1),
            num_top_base_interface_layers,
        }
    }
}

impl Default for OrganicMeshGroupSettings {
    fn default() -> Self {
        Self::new(
            0.2,
            0.4,
            0.4,
            0.4,
            0.35,
            0.2,
            5.0,
            2,
            0,
            2,
            false,
            0,
            &OrganicConfig::default(),
        )
    }
}

/// Port of canonical `TreeSupport3D::TreeSupportSettings`.
#[derive(Clone, Debug)]
pub struct OrganicTreeSettings {
    /// Support line width in PnP scaled units.
    pub support_line_width: i64,
    /// Support roof line width in PnP scaled units.
    pub support_roof_line_width: i64,
    /// Center-to-center roof infill line spacing in PnP scaled units.
    pub support_roof_line_distance: i64,
    /// Nominal layer height in PnP scaled units.
    pub layer_height: i64,
    /// Nominal branch radius in PnP scaled units (`branch_diameter / 2`).
    pub branch_radius: i64,
    /// Tip radius in PnP scaled units (`tip_diameter / 2`).
    pub min_radius: i64,
    /// Maximum lateral move per layer in PnP scaled units (`tan(angle) * layer_height`).
    pub maximum_move_distance: i64,
    /// Slow/preferred lateral move per layer in PnP scaled units (`tan(angle_slow) * layer_height`).
    pub maximum_move_distance_slow: i64,
    /// Number of layers over which radius ramps from `min_radius` to `branch_radius`.
    pub tip_layers: usize,
    /// Radial flare per layer beyond `tip_layers`, in PnP scaled units/layer.
    pub branch_radius_increase_per_layer: f64,
    /// Maximum allowed radius increase when merging to-model and to-buildplate branches.
    pub max_to_model_radius_increase: i64,
    /// Minimum vertical distance-to-top (in layers) for non-roof to-model stubs.
    pub min_dtt_to_model: usize,
    /// Radius threshold up to which delayed radius catch-up operates (`== branch_radius`).
    pub increase_radius_until_radius: i64,
    /// Layer count corresponding to `increase_radius_until_radius` (`== tip_layers`).
    pub increase_radius_until_layer: usize,
    /// Whether branches may rest on model surfaces (`!support_material_buildplate_only`).
    pub support_rests_on_model: bool,
    /// Regular horizontal clearance in PnP scaled units.
    pub xy_distance: i64,
    /// Overhang minimum horizontal clearance in PnP scaled units.
    pub xy_min_distance: i64,
    /// Canonical organic trunk baseplate radius (`3.75 mm`, i.e., `7.5 mm` diameter).
    pub bp_radius: i64,
    /// Per-layer trunk widening toward `bp_radius` in PnP scaled units/layer.
    pub bp_radius_increase_per_layer: f64,
    /// Highest layer index below which trunk widening activates.
    pub layer_start_bp_radius: i32,
    /// Vertical top Z gap in layers (`round(support_top_distance / layer_height)`).
    pub z_distance_top_layers: usize,
    /// Vertical bottom Z gap in layers (`round(support_bottom_distance / layer_height)`).
    pub z_distance_bottom_layers: usize,
    /// Effective wall loop count (`>= 1`).
    pub support_wall_count: usize,
    /// Raw configured `tree_support_wall_count` (`0` = canonical auto double-wall sentinel).
    pub tree_support_wall_count_raw: u32,
    /// Contour simplification tolerance in PnP scaled units.
    pub resolution: i64,
    /// Minimum feature size in PnP scaled units.
    pub min_feature_size: i64,
    /// Interface precedence policy (`InterfaceAreaOverwritesSupport`).
    pub interface_preference: InterfacePreference,
    /// True when top Z distance is zero (`support_top_distance < 1e-4 mm`), widening `xy_min_distance >= 0.1 mm`.
    pub zero_top_z_gap: bool,
    /// Underlying mesh-group settings snapshot.
    pub settings: OrganicMeshGroupSettings,
}

impl OrganicTreeSettings {
    /// Construct canonical organic tree settings from `OrganicMeshGroupSettings`.
    #[must_use]
    pub fn new(settings: OrganicMeshGroupSettings) -> Self {
        let layer_height = settings.layer_height.max(1);
        let support_line_width = settings.support_line_width.max(1);
        let branch_radius = settings.support_tree_branch_diameter / 2;
        let min_radius = settings.support_tree_tip_diameter / 2;

        let maximum_move_distance = if settings.support_tree_angle < FRAC_PI_2 - 1e-6 {
            (libm::tan(settings.support_tree_angle) * layer_height as f64) as i64
        } else {
            i64::MAX / 4
        };
        let maximum_move_distance_slow = if settings.support_tree_angle_slow < FRAC_PI_2 - 1e-6 {
            (libm::tan(settings.support_tree_angle_slow) * layer_height as f64) as i64
        } else {
            i64::MAX / 4
        };

        let line_third = (support_line_width / 3).max(1);
        let tip_layers = ((branch_radius - min_radius).max(0) / line_third)
            .max(branch_radius / layer_height)
            .max(1) as usize;
        let branch_radius_increase_per_layer =
            libm::tan(settings.support_tree_branch_diameter_angle) * layer_height as f64;
        let max_to_model_radius_increase =
            settings.support_tree_max_diameter_increase_by_merges_when_support_to_model / 2;
        let min_dtt_to_model =
            round_up_divide_usize(settings.support_tree_min_height_to_model, layer_height);

        let increase_radius_until_radius = branch_radius;
        let increase_radius_until_layer = if increase_radius_until_radius <= branch_radius {
            if branch_radius > 0 {
                tip_layers * (increase_radius_until_radius / branch_radius) as usize
            } else {
                tip_layers
            }
        } else if branch_radius_increase_per_layer > 0.0 {
            ((increase_radius_until_radius - branch_radius) as f64
                / branch_radius_increase_per_layer) as usize
        } else {
            tip_layers
        };

        let bp_radius = settings.support_tree_bp_diameter / 2;
        let bp_radius_increase_per_layer =
            (libm::tan(0.7_f64) * layer_height as f64).min(0.5 * support_line_width as f64);
        let layer_start_bp_radius = if bp_radius_increase_per_layer > 0.0 {
            ((bp_radius - branch_radius) as f64 / bp_radius_increase_per_layer) as i32
        } else {
            0
        };

        let z_distance_top_layers =
            (settings.support_top_distance as f64 / layer_height as f64).round() as usize;
        let z_distance_bottom_layers =
            (settings.support_bottom_distance as f64 / layer_height as f64).round() as usize;

        let zero_top_z_gap = settings.support_top_distance < mm_to_units(1e-4);
        let mut xy_distance = settings.support_xy_distance;
        let mut xy_min_distance = settings
            .support_xy_distance
            .min(settings.support_xy_distance_overhang);
        if zero_top_z_gap {
            xy_min_distance = xy_min_distance.max(mm_to_units(0.1));
            xy_distance = xy_distance.max(xy_min_distance);
        }

        Self {
            support_line_width,
            support_roof_line_width: settings.support_roof_line_width,
            support_roof_line_distance: settings.support_roof_line_distance,
            layer_height,
            branch_radius,
            min_radius,
            maximum_move_distance,
            maximum_move_distance_slow,
            tip_layers,
            branch_radius_increase_per_layer,
            max_to_model_radius_increase,
            min_dtt_to_model,
            increase_radius_until_radius,
            increase_radius_until_layer,
            support_rests_on_model: !settings.support_material_buildplate_only,
            xy_distance,
            xy_min_distance,
            bp_radius,
            bp_radius_increase_per_layer,
            layer_start_bp_radius,
            z_distance_top_layers,
            z_distance_bottom_layers,
            support_wall_count: settings.support_wall_count as usize,
            tree_support_wall_count_raw: settings.support_wall_count_raw,
            resolution: settings.resolution,
            min_feature_size: settings.min_feature_size,
            interface_preference: InterfacePreference::InterfaceAreaOverwritesSupport,
            zero_top_z_gap,
            settings,
        }
    }

    /// Canonical `TreeSupportSettings::getRadius(distance_to_top, elephant_foot_increases)`
    /// returning branch radius in PnP scaled units.
    #[must_use]
    pub fn get_radius(&self, distance_to_top: usize, elephant_foot_increases: f64) -> i64 {
        let base = if distance_to_top <= self.tip_layers {
            self.min_radius
                + ((self.branch_radius - self.min_radius) * distance_to_top as i64)
                    / self.tip_layers.max(1) as i64
        } else {
            self.branch_radius
                + ((distance_to_top - self.tip_layers) as f64
                    * self.branch_radius_increase_per_layer) as i64
        };
        let foot = (elephant_foot_increases
            * (self.bp_radius_increase_per_layer - self.branch_radius_increase_per_layer).max(0.0))
            as i64;
        base + foot
    }

    /// Canonical `TreeSupportSettings::recommendedMinRadius(layer_idx)` returning
    /// the buildplate trunk-widening minimum radius in PnP scaled units (`0` above `layer_start_bp_radius`).
    #[must_use]
    pub fn recommended_min_radius(&self, layer_idx: i32) -> i64 {
        let num_layers_widened = i64::from(self.layer_start_bp_radius) - i64::from(layer_idx);
        if num_layers_widened > 0 {
            self.branch_radius
                + (num_layers_widened as f64 * self.bp_radius_increase_per_layer) as i64
        } else {
            0
        }
    }

    /// Canonical `TreeSupport3D::getEffectiveDTT(settings, elem)`.
    #[must_use]
    pub fn get_effective_dtt(
        &self,
        effective_radius_height: usize,
        distance_to_top: usize,
    ) -> usize {
        if effective_radius_height < self.increase_radius_until_layer {
            distance_to_top.min(self.increase_radius_until_layer)
        } else {
            effective_radius_height
        }
    }

    /// Canonical `TreeSupport3D::support_element_radius`.
    #[must_use]
    pub fn support_element_radius(
        &self,
        effective_radius_height: usize,
        distance_to_top: usize,
        elephant_foot_increases: f64,
    ) -> i64 {
        self.get_radius(
            self.get_effective_dtt(effective_radius_height, distance_to_top),
            elephant_foot_increases,
        )
    }

    /// Canonical `TreeSupport3D::support_element_collision_radius`.
    #[must_use]
    pub fn support_element_collision_radius(
        &self,
        effective_radius_height: usize,
        elephant_foot_increases: f64,
    ) -> i64 {
        self.get_radius(effective_radius_height, elephant_foot_increases)
    }

    /// Canonical `SupportParameters::tree_branch_diameter_double_wall_area_scaled`
    /// converted to squared PnP units (`1 unit = 100 nm`).
    ///
    /// Note that `SupportPlanSkeleton.wall_counts` carries *extra* walls added on
    /// top of `tree_support_wall_count.max(1)` in `com.core.tree-support`:
    /// - `0` (canonical auto): extra wall `1` when area exceeds `0.25 * pi * (5.0 mm)^2`
    ///   or `print_z > 100.0 mm` (producing 2 total walls).
    /// - `>= 1`: `wall_counts` emits `0` so the renderer draws the exact configured count.
    #[must_use]
    pub fn double_wall_area_threshold_units2(tree_support_wall_count: u32) -> f64 {
        match tree_support_wall_count {
            0 => {
                let d5 = mm_to_units(5.0) as f64;
                0.25 * d5 * d5 * PI
            }
            1 => f64::MAX,
            _ => 0.1 / 10_000.0,
        }
    }
}

impl Default for OrganicTreeSettings {
    fn default() -> Self {
        Self::new(OrganicMeshGroupSettings::default())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use slicer_ir::{ConfigKey, ConfigValue, ConfigView};
    use slicer_sdk::coords::mm_to_units;

    use super::*;

    fn test_settings(organic: OrganicConfig) -> OrganicTreeSettings {
        let mg = OrganicMeshGroupSettings::new(
            0.2, 0.4, 0.4, 0.4, 0.35, 0.2, 5.0, 2, 0, 2, false, 0, &organic,
        );
        OrganicTreeSettings::new(mg)
    }

    #[test]
    fn canonical_clamps_angle_slow_and_tip_diameter() {
        let cfg = OrganicConfig {
            branch_angle_organic_deg: 30.0,
            angle_slow_deg: 55.0,
            branch_diameter_organic_mm: 2.0,
            tip_diameter_mm: 4.5,
            ..OrganicConfig::default()
        };
        let settings = test_settings(cfg);
        assert!(
            settings.settings.support_tree_angle_slow < settings.settings.support_tree_angle,
            "angle_slow ({}) must clamp strictly below branch_angle ({})",
            settings.settings.support_tree_angle_slow,
            settings.settings.support_tree_angle
        );
        assert_eq!(
            settings.min_radius, settings.branch_radius,
            "tip_diameter must clamp to branch_diameter"
        );
        assert!(settings.maximum_move_distance_slow <= settings.maximum_move_distance);
    }

    #[test]
    fn get_radius_ramps_tip_then_flares_and_widens_foot() {
        let settings = test_settings(OrganicConfig::default());
        assert_eq!(settings.min_radius, mm_to_units(0.4));
        assert_eq!(settings.branch_radius, mm_to_units(1.0));
        // tip_layers = max((10000 - 4000) / 1333, 10000 / 2000) = 5
        assert_eq!(settings.tip_layers, 5);
        assert_eq!(settings.get_radius(0, 0.0), settings.min_radius);
        assert_eq!(
            settings.get_radius(settings.tip_layers, 0.0),
            settings.branch_radius
        );

        let mid = settings.get_radius(2, 0.0);
        assert!(mid > settings.min_radius && mid < settings.branch_radius);

        let flared = settings.get_radius(settings.tip_layers + 10, 0.0);
        assert!(flared > settings.branch_radius);

        let widened = settings.get_radius(settings.tip_layers, 3.0);
        assert!(widened > settings.branch_radius);
    }

    #[test]
    fn recommended_min_radius_widens_near_build_plate() {
        let settings = test_settings(OrganicConfig::default());
        assert!(settings.recommended_min_radius(0) > settings.branch_radius);
        assert!(settings.recommended_min_radius(0) >= settings.recommended_min_radius(5));
        assert_eq!(
            settings.recommended_min_radius(settings.layer_start_bp_radius + 1),
            0
        );
    }

    #[test]
    fn effective_dtt_and_double_wall_threshold_match_canonical() {
        let settings = test_settings(OrganicConfig::default());
        assert_eq!(settings.get_effective_dtt(0, 2), 2);
        assert_eq!(
            settings.get_effective_dtt(0, settings.increase_radius_until_layer + 4),
            settings.increase_radius_until_layer
        );
        assert_eq!(
            settings.get_effective_dtt(settings.increase_radius_until_layer + 2, 10),
            settings.increase_radius_until_layer + 2
        );

        let thresh0 = OrganicTreeSettings::double_wall_area_threshold_units2(0);
        let expected0 = 0.25 * PI * (mm_to_units(5.0) as f64).powi(2);
        assert!((thresh0 - expected0).abs() < 1.0);
        assert_eq!(
            OrganicTreeSettings::double_wall_area_threshold_units2(1),
            f64::MAX
        );
        assert!(OrganicTreeSettings::double_wall_area_threshold_units2(2) < 1.0);
    }

    #[test]
    fn organic_config_parses_percent_float_int_and_absent_defaults() {
        let empty = ConfigView::from_map(HashMap::new());
        assert_eq!(OrganicConfig::from_config(&empty), OrganicConfig::default());

        let mut map = HashMap::<ConfigKey, ConfigValue>::new();
        map.insert("tree_support_top_rate".into(), ConfigValue::Percent(22.5));
        assert!(
            (OrganicConfig::from_config(&ConfigView::from_map(map)).top_rate_percent - 22.5).abs()
                < 1e-9
        );

        let mut map = HashMap::<ConfigKey, ConfigValue>::new();
        map.insert("tree_support_top_rate".into(), ConfigValue::Float(18.0));
        assert!(
            (OrganicConfig::from_config(&ConfigView::from_map(map)).top_rate_percent - 18.0).abs()
                < 1e-9
        );

        let mut map = HashMap::<ConfigKey, ConfigValue>::new();
        map.insert("tree_support_top_rate".into(), ConfigValue::Int(35));
        assert!(
            (OrganicConfig::from_config(&ConfigView::from_map(map)).top_rate_percent - 35.0).abs()
                < 1e-9
        );
    }
}
