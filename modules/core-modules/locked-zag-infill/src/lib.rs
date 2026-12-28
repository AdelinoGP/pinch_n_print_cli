// -----------------------------------------------------------------------------
// Ported from OrcaSlicer (AGPLv3). This file is an LLM-generated Rust port
// of OrcaSlicerDocumented/src/libslic3r/Fill/FillRectilinear.cpp
// (FillLockedZag::fill_surface_locked_zag, FillLockedZag::fill_surface_extrusion,
// FillRectilinear::fill_surface) and Fill/Fill.cpp (Layer::make_fills,
// group_fills).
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
//! Locked-zag sparse infill holder for the `Layer::Infill` stage.
//!
//! Holds `claim:sparse-fill` (ADR-0076) and emits raw `SparseInfill` paths
//! (ADR-0025). Each region resolves skin and skeleton zones per sparse
//! expolygon, fills them through `slicer_core::fill_lines` with the
//! extended-object-bbox grid and canonical `traverse_graph_generate_polylines`
//! contour locking, mirrors back when `symmetric_infill_y_axis` is on, and
//! clips to the unmirrored lock region. Each zone's connected canonical
//! polylines are emitted under one `OrderLockAllocator` tag (ADR-0062) so the
//! infill linker and path optimizer leave the contour-locked sequence intact.

#![warn(missing_docs)]
#![warn(unused_imports)]

use std::f64::consts::FRAC_PI_2;

use slicer_core::fill_lines::{fill_surface_by_lines, LinesParams};
use slicer_core::flow::{line_width_to_spacing, resolve_role_width, RoleWidthContext};
use slicer_core::polygon_ops::{
    clip_polylines, difference, intersection, offset_with_miter_limit, union_ex, OffsetJoinType,
};
use slicer_ir::slice_ir::BoundingBox2;
use slicer_ir::{
    ConfigValue, ConfigView, ExPolygon, ExtrusionPath3D, ExtrusionRole, Point2, Point3WithWidth,
};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::error::ModuleError;
use slicer_sdk::slicer_module;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;
use slicer_sdk::OrderLockAllocator;

/// Module-local fatal error code: `object_bounds` returned `HostUnavailable`.
const ERR_OBJECT_BOUNDS_UNAVAILABLE: u32 = 1;
/// Module-local fatal error code: the resolved width produced non-positive spacing.
const ERR_NEGATIVE_SPACING: u32 = 2;
/// Module-local fatal error code: the order-lock allocator is exhausted.
const ERR_ORDER_LOCK_EXHAUSTED: u32 = 3;
/// Canonical `Flow::auto_extrusion_width(frInfill, nozzle) = 1.125 * nozzle`.
const INFILL_AUTO_WIDTH_FACTOR: f32 = 1.125;
/// Canonical `scale_` at 1 nm per millimetre.
const NM_PER_MM: f64 = 1_000_000.0;

/// Locked-zag sparse infill generator.
pub struct LockedZagInfill {
    /// Sparse density fraction (`sparse_infill_density` / 100).
    density: f64,
    /// Base infill angle in degrees.
    base_angle: f32,
    /// Skin ring depth in millimetres.
    skin_infill_depth: f32,
    /// Skeleton/skin overlap depth in millimetres.
    infill_lock_depth: f32,
    /// Skin density fraction.
    skin_infill_density: f64,
    /// Skeleton density fraction.
    skeleton_infill_density: f64,
    /// Skin extrusion width in millimetres (auto arm already applied).
    skin_infill_line_width: f32,
    /// Skeleton extrusion width in millimetres (auto arm already applied).
    skeleton_infill_line_width: f32,
    /// Mirror the sparse expolygon about the object bbox centre x.
    symmetric_infill_y_axis: bool,
    /// Per-layer skin shift step in millimetres.
    infill_shift_step: f32,
    /// Resolved role-width inputs for the sparse flow spacing.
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

/// Canonical `Flow::new_from_config_width`: a percent resolves against the
/// nozzle, and a plain zero takes the `frInfill` auto width `1.125 * nozzle`.
fn resolve_locked_width(
    config: &ConfigView,
    key: &str,
    nozzle_mm: f64,
) -> Result<f32, ModuleError> {
    let raw = config.require_abs_value(key, nozzle_mm)? as f32;
    Ok(if raw <= 0.0 {
        INFILL_AUTO_WIDTH_FACTOR * nozzle_mm as f32
    } else {
        raw
    })
}

fn region_locked_width(region: &SliceRegionView, key: &str, nozzle_mm: f64, fallback: f32) -> f32 {
    match region
        .config()
        .and_then(|config| config.get_abs_value(key, nozzle_mm))
    {
        Some(value) => {
            let raw = value as f32;
            if raw <= 0.0 {
                INFILL_AUTO_WIDTH_FACTOR * nozzle_mm as f32
            } else {
                raw
            }
        }
        None => fallback,
    }
}

fn mirror_x(expoly: &ExPolygon, axis_x: i64) -> ExPolygon {
    let mirror_points = |points: &[Point2]| -> Vec<Point2> {
        points
            .iter()
            .map(|p| Point2 {
                x: 2 * axis_x - p.x,
                y: p.y,
            })
            .collect()
    };
    ExPolygon {
        contour: slicer_ir::Polygon {
            points: mirror_points(&expoly.contour.points),
        },
        holes: expoly
            .holes
            .iter()
            .map(|hole| slicer_ir::Polygon {
                points: mirror_points(&hole.points),
            })
            .collect(),
    }
}

/// Canonical `Layer::make_fills` `horiz_move` for `ipCrossZag` / `ipLockedZag`.
fn layer_horiz_move_nm(layer_index: u32, step_mm: f32) -> f32 {
    let step_nm = (f64::from(step_mm) * NM_PER_MM) as f32;
    let layer_id = i64::from(layer_index);
    let half_layers = (layer_id / 2) as f32;
    if layer_id % 2 == 0 {
        -step_nm * half_layers
    } else {
        step_nm * half_layers
    }
}

#[slicer_module]
impl LayerModule for LockedZagInfill {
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
            skin_infill_depth: config.require_float("skin_infill_depth")? as f32,
            infill_lock_depth: config.require_float("infill_lock_depth")? as f32,
            skin_infill_density: config.require_abs_value("skin_infill_density", 100.0)? / 100.0,
            skeleton_infill_density: config.require_abs_value("skeleton_infill_density", 100.0)?
                / 100.0,
            skin_infill_line_width: resolve_locked_width(
                config,
                "skin_infill_line_width",
                nozzle_diameter,
            )?,
            skeleton_infill_line_width: resolve_locked_width(
                config,
                "skeleton_infill_line_width",
                nozzle_diameter,
            )?,
            symmetric_infill_y_axis: config.require_bool("symmetric_infill_y_axis")?,
            infill_shift_step: config.require_float("infill_shift_step")? as f32,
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
        let layer_angle = if layer_index % 2 == 1 { FRAC_PI_2 } else { 0.0 };
        let mut locks = OrderLockAllocator::new();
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
            let sparse = region.sparse_infill_area();
            if region_density <= 0.0 || sparse.is_empty() {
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
                ModuleError::fatal(ERR_NEGATIVE_SPACING, format!("locked-zag-infill: {err}"))
            })?;
            let spacing_units = slicer_ir::mm_to_units(s_flow_mm);
            if spacing_units <= 0 {
                continue;
            }
            let bounds = slicer_sdk::host::object_bounds(region.object_id()).map_err(|err| {
                ModuleError::fatal(
                    ERR_OBJECT_BOUNDS_UNAVAILABLE,
                    format!(
                        "locked-zag-infill: object_bounds unavailable for {}: {err}",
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
            let skin_depth = slicer_sdk::config_resolution::resolve_float(
                region,
                "skin_infill_depth",
                self.skin_infill_depth,
            );
            let lock_depth = slicer_sdk::config_resolution::resolve_float(
                region,
                "infill_lock_depth",
                self.infill_lock_depth,
            );
            let skin_density =
                region_density_fraction(region, "skin_infill_density", self.skin_infill_density);
            let skeleton_density = region_density_fraction(
                region,
                "skeleton_infill_density",
                self.skeleton_infill_density,
            );
            let symmetric = slicer_sdk::config_resolution::resolve_bool(
                region,
                "symmetric_infill_y_axis",
                self.symmetric_infill_y_axis,
            );
            let shift_step = slicer_sdk::config_resolution::resolve_float(
                region,
                "infill_shift_step",
                self.infill_shift_step,
            );
            let nozzle_mm = f64::from(region_width_context.nozzle_diameter);
            let skin_width = region_locked_width(
                region,
                "skin_infill_line_width",
                nozzle_mm,
                self.skin_infill_line_width,
            );
            let skeleton_width = region_locked_width(
                region,
                "skeleton_infill_line_width",
                nozzle_mm,
                self.skeleton_infill_line_width,
            );
            let base_angle = slicer_sdk::config_resolution::resolve_float(
                region,
                "infill_direction",
                self.base_angle,
            ) as f64;
            let angle_rad = base_angle.to_radians() + layer_angle;
            let axis_x = reference.x;
            let lock_region = union_ex(sparse);
            if lock_region.is_empty() {
                continue;
            }
            let horiz_move_nm = layer_horiz_move_nm(layer_index, shift_step);
            let z = region.z();

            let emit_zone = |lines: Vec<Vec<Point2>>,
                             width: f32,
                             tag: u64,
                             output: &mut InfillOutputBuilder| {
                for polyline in lines {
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
                                z,
                                width,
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
                        order_lock: Some(tag),
                    });
                }
            };

            for expoly in sparse {
                let s = if symmetric {
                    mirror_x(expoly, axis_x)
                } else {
                    expoly.clone()
                };
                // FillLockedZag::fill_surface_locked_zag zone construction.
                let zig = offset_with_miter_limit(
                    std::slice::from_ref(&s),
                    -skin_depth,
                    OffsetJoinType::Miter,
                    3.0,
                    0.0,
                );
                let cross = difference(std::slice::from_ref(&s), &zig);
                let lock_and_zig = intersection(&lock_region, &zig);
                let locked = offset_with_miter_limit(
                    &lock_and_zig,
                    lock_depth,
                    OffsetJoinType::Miter,
                    3.0,
                    0.0,
                );
                let skeleton_area = intersection(&locked, std::slice::from_ref(&s));
                let skin_area = intersection(&lock_region, &cross);

                let fill_zone = |area: &[ExPolygon],
                                 density: f64,
                                 locked_zag: bool,
                                 horiz_move: f32|
                 -> Vec<Vec<Point2>> {
                    if density <= 0.0 {
                        return Vec::new();
                    }
                    let params = LinesParams {
                        spacing_units,
                        density,
                        angle_rad,
                        reference,
                        monotonic: false,
                        dont_connect: false,
                        dont_adjust: false,
                        pattern_shift_units: 0,
                        horiz_move_nm: horiz_move,
                        locked_zag,
                        contour_connect: true,
                        consistent_pattern: Some(bbox),
                    };
                    let mut lines: Vec<Vec<Point2>> = Vec::new();
                    for zone in area {
                        lines.extend(fill_surface_by_lines(zone, &params).polylines);
                    }
                    if symmetric {
                        for line in &mut lines {
                            for p in line.iter_mut() {
                                p.x = 2 * axis_x - p.x;
                            }
                        }
                    }
                    lines
                };

                let skeleton_lines = fill_zone(&skeleton_area, skeleton_density, true, 0.0);
                let skeleton_clipped = clip_polylines(&skeleton_lines, &lock_region);
                if !skeleton_clipped.is_empty() {
                    let tag = locks.allocate().ok_or_else(|| {
                        ModuleError::fatal(
                            ERR_ORDER_LOCK_EXHAUSTED,
                            "locked-zag-infill: order-lock tag space exhausted",
                        )
                    })?;
                    emit_zone(skeleton_clipped, skeleton_width, tag, output);
                }

                let skin_lines = fill_zone(&skin_area, skin_density, false, horiz_move_nm);
                let skin_clipped = clip_polylines(&skin_lines, &lock_region);
                if !skin_clipped.is_empty() {
                    let tag = locks.allocate().ok_or_else(|| {
                        ModuleError::fatal(
                            ERR_ORDER_LOCK_EXHAUSTED,
                            "locked-zag-infill: order-lock tag space exhausted",
                        )
                    })?;
                    emit_zone(skin_clipped, skin_width, tag, output);
                }
            }
        }
        Ok(())
    }
}
