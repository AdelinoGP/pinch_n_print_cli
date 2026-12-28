// -----------------------------------------------------------------------------
// Ported from OrcaSlicer (AGPLv3). This file is an LLM-generated Rust port
// of OrcaSlicerDocumented/src/libslic3r/Fill/FillCrossHatch.cpp
// (FillCrossHatch::_fill_surface_single, generate_infill_layers,
// generate_repeat_pattern, generate_transform_pattern, generate_one_cycle) and
// Fill/FillBase.cpp (Fill::fill_surface inset).
//
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Fill/FillCrossHatch.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Crosshatch sparse infill holder for the `Layer::Infill` stage.
//!
//! Holds `claim:sparse-fill` (ADR-0076) and emits raw `SparseInfill` paths
//! (ADR-0025). Pattern arithmetic runs at canonical 1 nm scale (`i64`/`f64`)
//! and is converted to port units only at emission; the pattern itself is a
//! function of `print_z` only.

#![warn(missing_docs)]
#![warn(unused_imports)]

use slicer_core::flow::{line_width_to_spacing, resolve_role_width, RoleWidthContext};
use slicer_core::polygon_ops::{clip_polylines, offset_with_miter_limit, OffsetJoinType};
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
/// Canonical 1 nm scale per millimetre (`scale_` at 1 nm units).
const NM_PER_MM: f64 = 1_000_000.0;
/// Port units per millimetre (1 unit = 100 nm).
const PORT_UNITS_PER_NM: f64 = 0.01;

/// Crosshatch sparse infill generator.
pub struct CrossHatchInfill {
    /// Infill density fraction (`sparse_infill_density` / 100).
    density: f32,
    /// Base infill angle in degrees.
    base_angle: f32,
    /// Resolved role-width inputs.
    width_context: RoleWidthContext,
    /// Sparse multiline count (`fill_multiline`, canonical `FillParams.multiline`).
    fill_multiline: i64,
    /// Canonical `align_infill_direction_to_model` (host key, default false).
    align_infill_direction_to_model: bool,
    /// Host-published per-object model rotation in degrees.
    model_rotation_deg: f32,
    /// Sparse infill corner smoothing fraction (`sparse_infill_smooth_factor` / 100).
    smooth_factor: f32,
    /// `resolution` in mm (already clamped to the canonical 0.001 mm floor).
    resolution_mm: f32,
}

fn width_value(config: &ConfigView, key: &str) -> f32 {
    match config.get(key) {
        Some(ConfigValue::Float(w)) => *w as f32,
        Some(ConfigValue::Int(w)) => *w as f32,
        _ => 0.0,
    }
}

type NmPoint = (i64, i64);

fn rotate_nm(p: NmPoint, cos_a: f64, sin_a: f64) -> NmPoint {
    let x = p.0 as f64;
    let y = p.1 as f64;
    (
        (cos_a * x - sin_a * y).round() as i64,
        (cos_a * y + sin_a * x).round() as i64,
    )
}

/// `Point.hpp::align_to_grid`: floor semantics for negatives.
fn align_to_grid(coord: i64, spacing: i64) -> i64 {
    if spacing == 0 {
        return coord;
    }
    if coord < 0 {
        ((coord - spacing + 1) / spacing) * spacing
    } else {
        (coord / spacing) * spacing
    }
}

/// `FillCrossHatch.cpp::generate_one_cycle`.
fn generate_one_cycle(progress: f64, period: f64) -> Vec<NmPoint> {
    let offset = progress * 1.0 / 8.0 * period;
    let xs = [
        0.25 * period - offset,
        0.25 * period + offset,
        0.75 * period - offset,
        0.75 * period + offset,
    ];
    let ys = [offset, offset, -offset, -offset];
    xs.iter()
        .zip(ys.iter())
        .map(|(&x, &y)| (x.round() as i64, y.round() as i64))
        .collect()
}

/// `FillCrossHatch.cpp::generate_transform_pattern`.
fn generate_transform_pattern(
    inprogress: f64,
    direction: i32,
    ingrid_size: i64,
    inwidth: i64,
    inheight: i64,
) -> Vec<Vec<NmPoint>> {
    let grid_size = ingrid_size * 2;
    let progress = inprogress;
    let (mut width, mut height) = (inwidth, inheight);
    if direction < 0 {
        width = inheight;
        height = inwidth;
    }
    let one_cycle = generate_one_cycle(progress, grid_size as f64);

    let num_of_cycle = width / grid_size + 2;
    let mut odd_poly: Vec<NmPoint> = Vec::new();
    for i in 0..num_of_cycle {
        let shift = i * grid_size;
        for &(x, y) in &one_cycle {
            odd_poly.push((x + shift, y));
        }
    }

    let num_of_lines = height / grid_size + 2;
    let mut odd_polylines: Vec<Vec<NmPoint>> = Vec::new();
    for i in 0..num_of_lines {
        let shift = grid_size * i;
        odd_polylines.push(odd_poly.iter().map(|&(x, y)| (x, y + shift)).collect());
    }

    let mut out: Vec<Vec<NmPoint>> = odd_polylines.clone();
    for i in 0..odd_polylines.len() as i64 {
        // `Point(double, double)` rounds; grid_size is even so these are exact.
        let shift_x = (-0.5 * grid_size as f64).round() as i64;
        let shift_y = ((i as f64 + 0.5) * grid_size as f64).round() as i64;
        out.push(
            odd_poly
                .iter()
                .map(|&(x, y)| (x + shift_x, y + shift_y))
                .collect(),
        );
    }

    if direction < 0 {
        for poly in &mut out {
            for p in poly.iter_mut() {
                std::mem::swap(&mut p.0, &mut p.1);
            }
        }
    }
    out
}

/// `FillCrossHatch.cpp::generate_repeat_pattern`.
fn generate_repeat_pattern(
    direction: i32,
    grid_size: i64,
    inwidth: i64,
    inheight: i64,
) -> Vec<Vec<NmPoint>> {
    let (mut width, mut height) = (inwidth, inheight);
    if direction < 0 {
        width = inheight;
        height = inwidth;
    }
    let num_of_lines = height / grid_size + 1;
    let mut out: Vec<Vec<NmPoint>> = Vec::with_capacity(num_of_lines.max(0) as usize);
    for i in 0..num_of_lines {
        let y = grid_size * i;
        out.push(vec![(0, y), (width, y)]);
    }
    if direction < 0 {
        for poly in &mut out {
            for p in poly.iter_mut() {
                std::mem::swap(&mut p.0, &mut p.1);
            }
        }
    }
    out
}

/// `FillCrossHatch.cpp::generate_infill_layers`.
fn generate_infill_layers(
    mut z_height: f64,
    repeat_ratio: f64,
    grid_size: i64,
    width: i64,
    height: i64,
) -> Vec<Vec<NmPoint>> {
    let trans_layer_size = grid_size as f64 * 0.4;
    let repeat_layer_size = grid_size as f64 * repeat_ratio;
    z_height += repeat_layer_size / 2.0 + trans_layer_size;
    let period = trans_layer_size + repeat_layer_size;
    let remains = z_height - (z_height / period).floor() * period;
    let trans_z = remains - repeat_layer_size;

    // `int phase = fmod(z_height, period * 2) - (period - 1);`
    let phase = ((z_height % (period * 2.0)) - (period - 1.0)) as i64;
    let direction = if phase <= 0 { -1 } else { 1 };

    if trans_z < 0.0 {
        generate_repeat_pattern(direction, grid_size, width, height)
    } else {
        let progress = (trans_z % trans_layer_size) / trans_layer_size;
        if progress < 0.5 {
            generate_transform_pattern((progress + 0.1) * 2.0, direction, grid_size, width, height)
        } else {
            generate_transform_pattern((1.1 - progress) * 2.0, -direction, grid_size, width, height)
        }
    }
}

fn ring_points_nm(
    ring: &slicer_ir::Polygon,
    center_nm: (i64, i64),
    cos_a: f64,
    sin_a: f64,
) -> Vec<NmPoint> {
    ring.points
        .iter()
        .map(|p| {
            // Port unit = 100 nm exactly.
            let nm = (p.x * 100 - center_nm.0, p.y * 100 - center_nm.1);
            rotate_nm(nm, cos_a, sin_a)
        })
        .collect()
}

#[slicer_module]
impl LayerModule for CrossHatchInfill {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        let density = config.require_abs_value("sparse_infill_density", 100.0)? as f32 / 100.0;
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
            width_context,
            fill_multiline: config.require_int("fill_multiline")?,
            align_infill_direction_to_model: config
                .get_bool("align_infill_direction_to_model")
                .unwrap_or(false),
            model_rotation_deg: config
                .get_float("model_rotation_deg")
                .map(|value| value as f32)
                .unwrap_or(0.0),
            smooth_factor: if config.get("sparse_infill_smooth_factor").is_some() {
                (config.require_abs_value("sparse_infill_smooth_factor", 100.0)? * 0.01) as f32
            } else {
                0.0
            },
            resolution_mm: {
                let resolution = config.get_float("resolution").unwrap_or(0.01) as f32;
                if resolution.is_finite() {
                    resolution.max(slicer_sdk::contour_resolution::RESOLUTION_FLOOR_MM)
                } else {
                    slicer_sdk::contour_resolution::DEFAULT_RESOLUTION_MM
                }
            },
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
            let region_density = slicer_sdk::config_resolution::resolve_percent_float(
                region,
                "sparse_infill_density",
                self.density,
            );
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
                ModuleError::fatal(ERR_NEGATIVE_SPACING, format!("crosshatch-infill: {err}"))
            })?;
            let fill_multiline = slicer_sdk::config_resolution::resolve_int(
                region,
                "fill_multiline",
                self.fill_multiline,
            )
            .max(1) as u32;
            let base_angle = slicer_sdk::config_resolution::resolve_float(
                region,
                "infill_direction",
                self.base_angle,
            ) as f64
                + if slicer_sdk::config_resolution::resolve_bool(
                    region,
                    "align_infill_direction_to_model",
                    self.align_infill_direction_to_model,
                ) {
                    slicer_sdk::config_resolution::resolve_float(
                        region,
                        "model_rotation_deg",
                        self.model_rotation_deg,
                    ) as f64
                } else {
                    0.0
                };

            let bounds = slicer_sdk::host::object_bounds(region.object_id()).map_err(|err| {
                ModuleError::fatal(
                    ERR_OBJECT_BOUNDS_UNAVAILABLE,
                    format!(
                        "crosshatch-infill: object_bounds unavailable for {}: {err}",
                        region.object_id()
                    ),
                )
            })?;
            let center_nm = (
                (((bounds.min.x + bounds.max.x) as f64 / 2.0) * NM_PER_MM).round() as i64,
                (((bounds.min.y + bounds.max.y) as f64 / 2.0) * NM_PER_MM).round() as i64,
            );

            // Canonical `fill_surface`: inset each expolygon by
            // `-0.5 * spacing` (`overlap = 0`, miter limit 3).
            let inset = offset_with_miter_limit(
                region.sparse_infill_area(),
                -0.5 * s_flow_mm,
                OffsetJoinType::Miter,
                3.0,
                0.0,
            );
            let angle_rad = base_angle.to_radians();
            let cos_a = angle_rad.cos();
            let sin_a = angle_rad.sin();
            let z_nm = f64::from(region.z()) * NM_PER_MM;

            // Density-adjusted 1 nm line spacing. Canonical
            // `FillCrossHatch::_fill_surface_single` divides the density by
            // `multiline` first; the 1.08 gate and `repeat_ratio` keep reading
            // the unadjusted density.
            let spacing_nm = f64::from(s_flow_mm) * NM_PER_MM;
            let density_adjusted = region_density as f64 / f64::from(fill_multiline);
            let mut ls = (spacing_nm / density_adjusted) as i64;
            if region_density < 0.999 {
                ls = (ls as f64 * 1.08) as i64;
            }
            if ls <= 0 {
                continue;
            }
            let repeat_ratio = if region_density < 0.3 {
                (1.0 - (-5.0 * region_density as f64).exp()).clamp(0.2, 1.0)
            } else {
                1.0
            };
            let min_length_units = 0.8 * f64::from(s_flow_mm) * 10_000.0;

            for expoly in &inset {
                // Rotate the inset expolygon about the object-bbox centre at
                // canonical 1 nm scale.
                // Canonical `_fill_surface_single` rotates the expolygon by -infill_angle.
                let contour = ring_points_nm(&expoly.contour, center_nm, cos_a, -sin_a);
                if contour.is_empty() {
                    continue;
                }
                let mut min_x = i64::MAX;
                let mut max_x = i64::MIN;
                let mut min_y = i64::MAX;
                let mut max_y = i64::MIN;
                for &(x, y) in &contour {
                    min_x = min_x.min(x);
                    max_x = max_x.max(x);
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                }
                let mut bb_min_x = align_to_grid(min_x, ls * 4);
                let mut bb_min_y = align_to_grid(min_y, ls * 4);
                // `bb.merge(align_to_grid(bb.min, ...))`: aligned <= min.
                bb_min_x = bb_min_x.min(min_x);
                bb_min_y = bb_min_y.min(min_y);
                let width = max_x - bb_min_x;
                let height = max_y - bb_min_y;

                let local = generate_infill_layers(z_nm, repeat_ratio, ls, width, height);
                // Shift by bb.min at canonical 1 nm scale, then round the
                // corners of the transition layers (canonical
                // `FillCrossHatch::_fill_surface_single` calls
                // `smooth_polylines_corners` here; repeat layers are straight
                // and stay unchanged).
                let mut nm_polylines: Vec<Vec<Point2>> = local
                    .iter()
                    .map(|poly| {
                        poly.iter()
                            .map(|&(x, y)| Point2 {
                                x: x + bb_min_x,
                                y: y + bb_min_y,
                            })
                            .collect()
                    })
                    .collect();
                let smooth_factor = slicer_sdk::config_resolution::resolve_percent_float(
                    region,
                    "sparse_infill_smooth_factor",
                    self.smooth_factor,
                );
                slicer_core::corner_smoothing::smooth_polylines_corners(
                    &mut nm_polylines,
                    f64::from(smooth_factor),
                    f64::from(self.resolution_mm) * NM_PER_MM,
                    0.0,
                );
                // Rotate back about the centre, translate to world, and convert
                // to port units only at emission.
                let mut world_polylines: Vec<Vec<Point2>> = Vec::with_capacity(nm_polylines.len());
                for poly in &nm_polylines {
                    let mut pts = Vec::with_capacity(poly.len());
                    for p in poly {
                        let shifted = (p.x, p.y);
                        let back = rotate_nm(shifted, cos_a, sin_a);
                        let world = (back.0 + center_nm.0, back.1 + center_nm.1);
                        pts.push(Point2 {
                            x: (world.0 as f64 * PORT_UNITS_PER_NM).round() as i64,
                            y: (world.1 as f64 * PORT_UNITS_PER_NM).round() as i64,
                        });
                    }
                    world_polylines.push(pts);
                }
                if fill_multiline > 1 {
                    slicer_core::fill_lines::multiline_fill(
                        &mut world_polylines,
                        fill_multiline,
                        f64::from(s_flow_mm),
                    );
                }
                let clipped = clip_polylines(&world_polylines, std::slice::from_ref(expoly));
                for polyline in clipped {
                    let len: f64 = polyline
                        .windows(2)
                        .map(|pair| {
                            let dx = (pair[1].x - pair[0].x) as f64;
                            let dy = (pair[1].y - pair[0].y) as f64;
                            (dx * dx + dy * dy).sqrt()
                        })
                        .sum();
                    if len < min_length_units {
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
                    if points.len() < 2 {
                        continue;
                    }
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
