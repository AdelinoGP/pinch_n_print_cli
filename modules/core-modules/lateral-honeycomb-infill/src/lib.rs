// -----------------------------------------------------------------------------
// Ported from OrcaSlicer (AGPLv3). This file is an LLM-generated Rust port
// of OrcaSlicerDocumented/src/libslic3r/Fill/FillRectilinear.cpp
// (FillLateralHoneycomb::fill_surface) and Fill/FillBase.cpp (Fill::_infill_direction).
//
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Fill/FillRectilinear.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Lateral honeycomb sparse infill holder for the `Layer::Infill` stage.
//!
//! Holds `claim:sparse-fill` (ADR-0076) and emits raw `SparseInfill` paths
//! (ADR-0025). Single/double band classification and its density rescale are
//! computed with `f32` locals as canonical `FillLateralHoneycomb::fill_surface`
//! does, then swept through `fill_surface_by_multilines`.

#![warn(missing_docs)]
#![warn(unused_imports)]

use std::f64::consts::FRAC_PI_2;

use slicer_core::fill_lines::fill_surface_by_multilines;
use slicer_core::flow::{line_width_to_spacing, resolve_role_width, RoleWidthContext};
use slicer_ir::slice_ir::BoundingBox2;
use slicer_ir::{ConfigValue, ConfigView, ExtrusionPath3D, ExtrusionRole, Point2, Point3WithWidth};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::error::ModuleError;
use slicer_sdk::slicer_module;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;

/// Module-local fatal error code: `object_bounds` returned `HostUnavailable`.
const ERR_OBJECT_BOUNDS_UNAVAILABLE: u32 = 1;
/// Module-local fatal error code: the resolved width produced non-positive spacing.
const ERR_NEGATIVE_SPACING: u32 = 2;

/// Lateral honeycomb sparse infill generator.
pub struct LateralHoneycombInfill {
    /// Infill density fraction (`sparse_infill_density` / 100).
    density: f64,
    /// Base infill angle in degrees.
    base_angle: f32,
    /// Infill overhang angle in degrees (`infill_overhang_angle`).
    infill_overhang_angle: f32,
    /// Resolved role-width inputs.
    width_context: RoleWidthContext,
}

fn width_value(config: &ConfigView, key: &str) -> f32 {
    match config.get(key) {
        Some(ConfigValue::Float(w)) => *w as f32,
        Some(ConfigValue::Int(w)) => *w as f32,
        _ => 0.0,
    }
}

fn region_density_fraction(region: &SliceRegionView, key: &str, fallback: f64) -> f64 {
    region
        .config()
        .and_then(|config| config.get_abs_value(key, 100.0))
        .map(|value| value / 100.0)
        .unwrap_or(fallback)
}

fn region_width_value(region: &SliceRegionView, key: &str, fallback: f32) -> f32 {
    region
        .config()
        .and_then(|config| match config.get(key) {
            Some(ConfigValue::Float(w)) => Some(*w as f32),
            Some(ConfigValue::Int(w)) => Some(*w as f32),
            _ => None,
        })
        .unwrap_or(fallback)
}

#[slicer_module]
impl LayerModule for LateralHoneycombInfill {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        let density = config.require_abs_value("sparse_infill_density", 100.0)? / 100.0;
        let base_angle = config.require_float("infill_direction")? as f32;
        let nozzle_diameter = config.require_float("nozzle_diameter")?;
        let width_context = RoleWidthContext {
            line_width: width_value(config, "line_width"),
            nozzle_diameter: nozzle_diameter as f32,
            initial_layer_line_width: config
                .require_abs_value("initial_layer_line_width", nozzle_diameter)?
                as f32,
            sparse_infill_line_width: width_value(config, "sparse_infill_line_width"),
            ..RoleWidthContext::default()
        };
        Ok(Self {
            density,
            base_angle,
            infill_overhang_angle: config.require_float("infill_overhang_angle")? as f32,
            width_context,
        })
    }

    fn run_infill(
        &self,
        layer_index: u32,
        regions: &[SliceRegionView],
        _paint: &PaintRegionLayerView,
        output: &mut InfillOutputBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        let first_layer = layer_index == 0;
        for region in regions {
            output.begin_region(
                region.object_id(),
                *region.region_id(),
                region.variant_chain(),
            );
            if !region.should_emit(ExtrusionRole::SparseInfill) {
                continue;
            }
            let region_density =
                region_density_fraction(region, "sparse_infill_density", self.density);
            if region_density <= 0.0 || region.sparse_infill_area().is_empty() {
                continue;
            }
            let mut region_width_context = self.width_context;
            region_width_context.line_width = slicer_sdk::config_resolution::resolve_float(
                region,
                "line_width",
                self.width_context.line_width,
            );
            region_width_context.nozzle_diameter = region
                .config()
                .and_then(|c| c.get_float("nozzle_diameter"))
                .map(|value| value as f32)
                .unwrap_or(self.width_context.nozzle_diameter);
            region_width_context.initial_layer_line_width = region
                .config()
                .and_then(|c| {
                    c.get_abs_value(
                        "initial_layer_line_width",
                        f64::from(region_width_context.nozzle_diameter),
                    )
                })
                .map(|value| value as f32)
                .unwrap_or(self.width_context.initial_layer_line_width);
            region_width_context.sparse_infill_line_width = region_width_value(
                region,
                "sparse_infill_line_width",
                self.width_context.sparse_infill_line_width,
            );
            let sparse_width = resolve_role_width(
                ExtrusionRole::SparseInfill,
                first_layer,
                false,
                &region_width_context,
            );
            if sparse_width <= 0.0 {
                continue;
            }
            let layer_height = region.effective_layer_height();
            if layer_height <= 0.0 {
                continue;
            }
            let s_flow_mm = line_width_to_spacing(sparse_width, layer_height).map_err(|err| {
                ModuleError::fatal(
                    ERR_NEGATIVE_SPACING,
                    format!("lateral-honeycomb-infill: {err}"),
                )
            })?;
            let spacing_units = slicer_ir::mm_to_units(s_flow_mm);
            if spacing_units <= 0 {
                continue;
            }
            let bounds = slicer_sdk::host::object_bounds(region.object_id()).map_err(|err| {
                ModuleError::fatal(
                    ERR_OBJECT_BOUNDS_UNAVAILABLE,
                    format!(
                        "lateral-honeycomb-infill: object_bounds unavailable for {}: {err}",
                        region.object_id()
                    ),
                )
            })?;
            let bbox = BoundingBox2 {
                min: Point2::from_mm(bounds.min.x, bounds.min.y),
                max: Point2::from_mm(bounds.max.x, bounds.max.y),
            };
            let reference = Point2 {
                x: (bbox.min.x + bbox.max.x) / 2,
                y: (bbox.min.y + bbox.max.y) / 2,
            };
            let base_angle = slicer_sdk::config_resolution::resolve_float(
                region,
                "infill_direction",
                self.base_angle,
            ) as f64;
            let overhang_angle = slicer_sdk::config_resolution::resolve_float(
                region,
                "infill_overhang_angle",
                self.infill_overhang_angle,
            );
            let angle_rad = base_angle.to_radians();

            // FillLateralHoneycomb::fill_surface with canonical f32 locals.
            let multiline = 1.0_f32;
            let half_horizontal_period: f32 = 0.5_f32
                * (1.0_f32 * (2.0_f32 / 3.0_f32) + 2.0_f32 * (1.0_f32 / 3.0_f32))
                * s_flow_mm
                * multiline
                / region_density as f32;
            let vertical_period =
                3.0_f32 * half_horizontal_period / overhang_angle.to_radians().tan();
            if vertical_period == 0.0 || !vertical_period.is_finite() {
                continue;
            }
            let vertical_thirds_float = 3.0_f32 * region.z() / vertical_period;
            let vertical_thirds_int = vertical_thirds_float as i32;
            let single_line = (vertical_thirds_int + 1) % 3 != 0;
            let odd_layer = ((vertical_thirds_int + 1) / 3) % 2 != 0;
            let horizontal_offset = if odd_layer {
                half_horizontal_period
            } else {
                0.0
            };
            let reverse = layer_index % 2 == 1;
            for expoly in region.sparse_infill_area() {
                let lines = if single_line {
                    let single_density = region_density
                        * (1.0_f64
                            / (1.0_f64 * (2.0_f64 / 3.0_f64) + 2.0_f64 * (1.0_f64 / 3.0_f64)));
                    let sweeps = [(FRAC_PI_2, slicer_ir::mm_to_units(horizontal_offset))];
                    fill_surface_by_multilines(
                        expoly,
                        spacing_units,
                        single_density,
                        1,
                        angle_rad,
                        reference,
                        &sweeps,
                    )
                } else {
                    let double_density = region_density
                        * (2.0_f64
                            / (1.0_f64 * (2.0_f64 / 3.0_f64) + 2.0_f64 * (1.0_f64 / 3.0_f64)));
                    let horizontal_position = (1.0_f32
                        - (vertical_thirds_float - vertical_thirds_int as f32))
                        * half_horizontal_period;
                    let sweeps = [
                        (
                            FRAC_PI_2,
                            slicer_ir::mm_to_units(-horizontal_position + horizontal_offset),
                        ),
                        (
                            FRAC_PI_2,
                            slicer_ir::mm_to_units(horizontal_position + horizontal_offset),
                        ),
                    ];
                    fill_surface_by_multilines(
                        expoly,
                        spacing_units,
                        double_density,
                        1,
                        angle_rad,
                        reference,
                        &sweeps,
                    )
                };
                for mut polyline in lines {
                    if reverse {
                        polyline.reverse();
                    }
                    if polyline.len() < 2 {
                        continue;
                    }
                    let points: Vec<Point3WithWidth> = polyline
                        .into_iter()
                        .map(|p| {
                            let (x, y) = p.to_mm();
                            Point3WithWidth {
                                x,
                                y,
                                z: region.z(),
                                width: sparse_width,
                                flow_factor: 1.0,
                                overhang_quartile: None,
                                dist_to_top_mm: 0.0,
                                overhang_distance_mm: None,
                            }
                        })
                        .collect();
                    let _ = output.push_sparse_path(ExtrusionPath3D {
                        points,
                        role: ExtrusionRole::SparseInfill,
                        speed_factor: 1.0,
                        tool_index: None,
                        order_lock: None,
                    });
                }
            }
        }
        Ok(())
    }
}
