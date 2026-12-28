// -----------------------------------------------------------------------------
// Ported from OrcaSlicer (AGPLv3). This file is an LLM-generated Rust port
// of the monotonic-line solid infill selection and emission in
// OrcaSlicerDocumented/src/libslic3r/Fill/FillRectilinear.cpp
// (FillMonotonicLines, fill_surface_by_lines) and FillBase.cpp
// (Fill::_layer_angle, Fill::fill_surface_extrusion).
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
//! Monotonicline solid infill holder for the `Layer::Infill` stage.
//!
//! Holds `claim:top-fill`, `claim:bottom-fill` and `claim:internal-solid-fill`
//! (ADR-0076). Each inset expolygon is emitted as separate two-point scan
//! lines in monotonic precedence, all sharing one order-lock tag (ADR-0062),
//! with the `dont_connect` branch of `fill_lines`' monotonic kernel.

#![warn(missing_docs)]
#![warn(unused_imports)]

use slicer_core::fill_lines::{fill_surface_by_lines, LinesParams};
use slicer_core::flow::{
    flow_to_width, line_width_to_spacing, resolve_role_width, RoleWidthContext,
};
use slicer_ir::{
    ConfigValue, ConfigView, ExPolygon, ExtrusionPath3D, ExtrusionRole, Point3WithWidth,
};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::error::ModuleError;
use slicer_sdk::slicer_module;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;
use slicer_sdk::OrderLockAllocator;

/// Module-local fatal error code: `object_bounds` returned `HostUnavailable`.
const ERR_OBJECT_BOUNDS_UNAVAILABLE: u32 = 1;
/// Module-local fatal error code: the order-lock allocator is exhausted.
const ERR_ORDER_LOCK_EXHAUSTED: u32 = 2;
/// Module-local fatal error code: the resolved width produced non-positive spacing.
const ERR_NEGATIVE_SPACING: u32 = 3;
/// Fallback layer height (mm) when the region carries none.
const DEFAULT_LAYER_HEIGHT_MM: f32 = 0.2;

/// Monotonicline solid infill generator.
pub struct MonotoniclineInfill {
    solid_infill_direction: f32,
    align_infill_direction_to_model: bool,
    model_rotation_deg: f32,
    width_context: RoleWidthContext,
}

fn solid_fill_role(shell_index: Option<u8>, exposed: ExtrusionRole) -> ExtrusionRole {
    match shell_index {
        Some(0) | None => exposed,
        Some(_) => ExtrusionRole::InternalSolidInfill,
    }
}

fn width_value(config: &ConfigView, key: &str) -> f32 {
    match config.get(key) {
        Some(ConfigValue::Float(w)) => *w as f32,
        Some(ConfigValue::Int(w)) => *w as f32,
        _ => 0.0,
    }
}

/// Per-role surface density fraction (canonical default 100 % until ticket 221).
fn surface_density(_role: &ExtrusionRole) -> f64 {
    1.0
}

#[slicer_module]
impl LayerModule for MonotoniclineInfill {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        let solid_infill_direction = config.require_float("solid_infill_direction")? as f32;
        let nozzle_diameter = config.require_float("nozzle_diameter")?;
        let width_context = RoleWidthContext {
            line_width: width_value(config, "line_width"),
            nozzle_diameter: nozzle_diameter as f32,
            initial_layer_line_width: config
                .require_abs_value("initial_layer_line_width", nozzle_diameter)?
                as f32,
            top_surface_line_width: width_value(config, "top_surface_line_width"),
            internal_solid_infill_line_width: width_value(
                config,
                "internal_solid_infill_line_width",
            ),
            ..RoleWidthContext::default()
        };
        Ok(Self {
            solid_infill_direction,
            align_infill_direction_to_model: config
                .get_bool("align_infill_direction_to_model")
                .unwrap_or(false),
            model_rotation_deg: config
                .get_float("model_rotation_deg")
                .map(|value| value as f32)
                .unwrap_or(0.0),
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
        let mut locks = OrderLockAllocator::new();
        let first_layer = layer_index == 0;
        // Canonical `FillBase::_layer_angle`: 0 on even ids, pi/2 on odd.
        let layer_angle = if layer_index % 2 == 1 {
            std::f64::consts::FRAC_PI_2
        } else {
            0.0
        };

        for region in regions {
            output.begin_region(
                region.object_id(),
                *region.region_id(),
                region.variant_chain(),
            );
            let z = region.z();
            let layer_height = if region.effective_layer_height() > 0.0 {
                region.effective_layer_height()
            } else {
                DEFAULT_LAYER_HEIGHT_MM
            };
            let bounds = slicer_sdk::host::object_bounds(region.object_id()).map_err(|err| {
                ModuleError::fatal(
                    ERR_OBJECT_BOUNDS_UNAVAILABLE,
                    format!(
                        "monotonicline-infill: object_bounds unavailable for {}: {err}",
                        region.object_id()
                    ),
                )
            })?;
            let reference = slicer_ir::Point2 {
                x: slicer_ir::mm_to_units((bounds.min.x + bounds.max.x) / 2.0),
                y: slicer_ir::mm_to_units((bounds.min.y + bounds.max.y) / 2.0),
            };

            let solid_infill_direction = slicer_sdk::config_resolution::resolve_float(
                region,
                "solid_infill_direction",
                self.solid_infill_direction,
            );
            let align_offset = if slicer_sdk::config_resolution::resolve_bool(
                region,
                "align_infill_direction_to_model",
                self.align_infill_direction_to_model,
            ) {
                slicer_sdk::config_resolution::resolve_float(
                    region,
                    "model_rotation_deg",
                    self.model_rotation_deg,
                )
            } else {
                0.0
            };
            // Canonical adds align_offset to params.angle before
            // _infill_direction adds _layer_angle.
            let angle_rad =
                f64::from(solid_infill_direction + align_offset).to_radians() + layer_angle;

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

            let mut emit_set = |polys: &[ExPolygon],
                                role: ExtrusionRole,
                                output: &mut InfillOutputBuilder|
             -> Result<(), ModuleError> {
                if polys.is_empty() || !region.should_emit(role.clone()) {
                    return Ok(());
                }
                let width =
                    resolve_role_width(role.clone(), first_layer, false, &region_width_context);
                let spacing_mm = line_width_to_spacing(width, layer_height).map_err(|err| {
                    ModuleError::fatal(ERR_NEGATIVE_SPACING, format!("monotonicline-infill: {err}"))
                })?;
                let spacing_units = slicer_ir::mm_to_units(spacing_mm);
                let density = surface_density(&role);
                for expoly in polys {
                    let lines = fill_surface_by_lines(
                        expoly,
                        &LinesParams {
                            spacing_units,
                            density,
                            angle_rad,
                            reference,
                            monotonic: true,
                            dont_connect: true,
                            dont_adjust: false,
                            ..LinesParams::default()
                        },
                    );
                    if lines.polylines.is_empty() {
                        continue;
                    }
                    let tag = locks.allocate().ok_or_else(|| {
                        ModuleError::fatal(
                            ERR_ORDER_LOCK_EXHAUSTED,
                            "monotonicline-infill: order-lock tag space exhausted",
                        )
                    })?;
                    let adjusted_width =
                        flow_to_width(slicer_ir::units_to_mm(lines.spacing_units), layer_height);
                    for polyline in lines.polylines {
                        let mut points: Vec<Point3WithWidth> = Vec::with_capacity(polyline.len());
                        for p in polyline {
                            let (x, y) = p.to_mm();
                            points.push(Point3WithWidth {
                                x,
                                y,
                                z,
                                width: adjusted_width,
                                flow_factor: 1.0,
                                overhang_quartile: None,
                                dist_to_top_mm: 0.0,
                                overhang_distance_mm: None,
                            });
                        }
                        let path = ExtrusionPath3D {
                            points,
                            role: role.clone(),
                            speed_factor: 1.0,
                            tool_index: None,
                            order_lock: Some(tag),
                        };
                        let _ = output.push_solid_path(path);
                    }
                }
                Ok(())
            };

            let top_role = solid_fill_role(region.top_shell_index(), ExtrusionRole::TopSolidInfill);
            emit_set(region.top_solid_fill(), top_role, output)?;
            let bottom_role = solid_fill_role(
                region.bottom_shell_index(),
                ExtrusionRole::BottomSolidInfill,
            );
            emit_set(region.bottom_solid_fill(), bottom_role, output)?;
            emit_set(
                region.internal_solid_fill(),
                ExtrusionRole::InternalSolidInfill,
                output,
            )?;
        }
        Ok(())
    }
}
