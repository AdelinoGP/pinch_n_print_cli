// -----------------------------------------------------------------------------
// Ported from OrcaSlicer (AGPLv3). This file is an LLM-generated Rust port
// of the Archimedean Chords solid infill selection and emission in
// OrcaSlicerDocumented/src/libslic3r/Fill/FillPlanePath.cpp
// (FillPlanePath::_fill_surface_single, generate_archimedean_chords) and FillBase.cpp
// (Fill::fill_surface, Fill::fill_surface_extrusion).
//
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Fill/FillPlanePath.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Archimedean Chords solid infill holder for the `Layer::Infill` stage.
//!
//! Holds `claim:top-fill`, `claim:bottom-fill` and `claim:internal-solid-fill`
//! (ADR-0076). Calls the ungated `slicer_core::plane_path` kernel and emits one
//! order-lock tag per clipped fragment (ADR-0062). `center_of_surface_pattern`
//! applies only to exposed top and bottom polygons; internal-solid polygons
//! always use the snug `EachSurface` box.

#![warn(missing_docs)]
#![warn(unused_imports)]

use slicer_core::flow::{
    flow_to_width, line_width_to_spacing, resolve_role_width, RoleWidthContext,
};
use slicer_core::plane_path::{fill_plane_path, CenterOfSurface, PlanePathKind, PlanePathParams};
use slicer_core::surface_fill_order::SurfaceFillOrder;
use slicer_ir::{
    ConfigValue, ConfigView, ExPolygon, ExtrusionPath3D, ExtrusionRole, Point2, Point3WithWidth,
    Polygon,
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
/// Module-local fatal error code: an out-of-domain fill-order enum value.
const ERR_INVALID_FILL_ORDER: u32 = 4;
/// Fallback layer height (mm) when the region carries none.
const DEFAULT_LAYER_HEIGHT_MM: f32 = 0.2;
/// Canonical nanometres per millimetre.
const NM_PER_MM: f64 = 1_000_000.0;

/// Archimedean Chords solid infill generator.
pub struct ArchimedeanChordsInfill {
    solid_infill_direction: f32,
    align_infill_direction_to_model: bool,
    model_rotation_deg: f32,
    center_of_surface: CenterOfSurface,
    resolution_mm: f32,
    width_context: RoleWidthContext,
    top_surface_fill_order: SurfaceFillOrder,
    bottom_surface_fill_order: SurfaceFillOrder,
    calib_flowrate_topinfill_special_order: bool,
}

fn read_fill_order(config: &ConfigView, key: &str) -> Result<SurfaceFillOrder, ModuleError> {
    let raw = config.require_string(key)?;
    SurfaceFillOrder::from_key(raw).ok_or_else(|| {
        ModuleError::fatal(
            ERR_INVALID_FILL_ORDER,
            format!(
                "archimedean-chords-infill: invalid {key} value '{raw}'; expected default, outward or inward"
            ),
        )
    })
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

fn translate_ring(points: &[Point2], dx: i64, dy: i64) -> Vec<Point2> {
    points
        .iter()
        .map(|p| Point2 {
            x: p.x - dx,
            y: p.y - dy,
        })
        .collect()
}

fn translate_expolygon(expoly: &ExPolygon, dx: i64, dy: i64) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: translate_ring(&expoly.contour.points, dx, dy),
        },
        holes: expoly
            .holes
            .iter()
            .map(|hole| Polygon {
                points: translate_ring(&hole.points, dx, dy),
            })
            .collect(),
    }
}

fn add_ring(points: &[Point2], dx: i64, dy: i64) -> Vec<Point2> {
    points
        .iter()
        .map(|p| Point2 {
            x: p.x + dx,
            y: p.y + dy,
        })
        .collect()
}

fn add_expolygon(expoly: &ExPolygon, dx: i64, dy: i64) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: add_ring(&expoly.contour.points, dx, dy),
        },
        holes: expoly
            .holes
            .iter()
            .map(|hole| Polygon {
                points: add_ring(&hole.points, dx, dy),
            })
            .collect(),
    }
}

fn allocate_order_lock(locks: &mut OrderLockAllocator) -> Result<u64, ModuleError> {
    locks.allocate().ok_or_else(|| {
        ModuleError::fatal(
            ERR_ORDER_LOCK_EXHAUSTED,
            "archimedean-chords-infill: order-lock tag space exhausted",
        )
    })
}

#[slicer_module]
impl LayerModule for ArchimedeanChordsInfill {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        let solid_infill_direction = config.require_float("solid_infill_direction")? as f32;
        let nozzle_diameter = config.require_float("nozzle_diameter")?;
        let resolution = config.require_float("resolution")? as f32;
        let resolution_mm = if resolution.is_finite() {
            resolution.max(slicer_sdk::contour_resolution::RESOLUTION_FLOOR_MM)
        } else {
            slicer_sdk::contour_resolution::DEFAULT_RESOLUTION_MM
        };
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
        let top_surface_fill_order = read_fill_order(config, "top_surface_fill_order")?;
        let bottom_surface_fill_order = read_fill_order(config, "bottom_surface_fill_order")?;
        let calib_flowrate_topinfill_special_order =
            config.require_bool("calib_flowrate_topinfill_special_order")?;
        Ok(Self {
            solid_infill_direction,
            align_infill_direction_to_model: config
                .get_bool("align_infill_direction_to_model")
                .unwrap_or(false),
            model_rotation_deg: config
                .get_float("model_rotation_deg")
                .map(|value| value as f32)
                .unwrap_or(0.0),
            center_of_surface: CenterOfSurface::from_config(config),
            resolution_mm,
            width_context,
            top_surface_fill_order,
            bottom_surface_fill_order,
            calib_flowrate_topinfill_special_order,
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
                        "archimedean-chords-infill: object_bounds unavailable for {}: {err}",
                        region.object_id()
                    ),
                )
            })?;
            let center = Point2::from_mm(
                (bounds.min.x + bounds.max.x) / 2.0,
                (bounds.min.y + bounds.max.y) / 2.0,
            );
            let half_extent_nm = (
                (f64::from(bounds.max.x - bounds.min.x) * 0.5 * NM_PER_MM).round() as i64,
                (f64::from(bounds.max.y - bounds.min.y) * 0.5 * NM_PER_MM).round() as i64,
            );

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
            let direction_rad = f64::from(solid_infill_direction + align_offset).to_radians();
            let region_center = region
                .config()
                .and_then(|c| c.get_string("center_of_surface_pattern"))
                .map(CenterOfSurface::from_key)
                .unwrap_or(self.center_of_surface);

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
                                fill_order: SurfaceFillOrder,
                                flow_calib_special_order: bool,
                                output: &mut InfillOutputBuilder|
             -> Result<(), ModuleError> {
                if polys.is_empty() || !region.should_emit(role.clone()) {
                    return Ok(());
                }
                let width =
                    resolve_role_width(role.clone(), first_layer, false, &region_width_context);
                let spacing_mm = line_width_to_spacing(width, layer_height).map_err(|err| {
                    ModuleError::fatal(
                        ERR_NEGATIVE_SPACING,
                        format!("archimedean-chords-infill: {err}"),
                    )
                })?;
                let density = surface_density(&role);
                let center_mode = if matches!(
                    role,
                    ExtrusionRole::TopSolidInfill | ExtrusionRole::BottomSolidInfill
                ) {
                    region_center
                } else {
                    CenterOfSurface::EachSurface
                };
                // `polys` is already the host-partitioned fill polygon (the
                // wall inset that region_partition derives from the perimeter
                // stage). Clipping the generated path directly to it gives the
                // same centreline extent as rectilinear/monotonic fills and
                // avoids double-applying `Fill::fill_surface`'s half-spacing
                // inset, which would leave an unprinted ring at the inner wall.
                let out_width = flow_to_width(spacing_mm, layer_height);
                for expoly in polys {
                    let local = translate_expolygon(expoly, center.x, center.y);
                    let params = PlanePathParams {
                        spacing_mm: f64::from(spacing_mm),
                        density,
                        direction_rad,
                        resolution_mm: f64::from(self.resolution_mm),
                        object_half_extent_nm: half_extent_nm,
                        center: center_mode,
                        fill_order,
                        flow_calib_special_order,
                    };
                    let result = fill_plane_path(PlanePathKind::ArchimedeanChords, &local, &params);
                    let block_tag = if result.single_block && !result.fragments.is_empty() {
                        Some(allocate_order_lock(&mut locks)?)
                    } else {
                        None
                    };
                    for fragment in result.fragments {
                        if fragment.len() < 2 {
                            continue;
                        }
                        let tag = match block_tag {
                            Some(tag) => tag,
                            None => allocate_order_lock(&mut locks)?,
                        };
                        let world = add_expolygon(
                            &ExPolygon {
                                contour: Polygon { points: fragment },
                                holes: Vec::new(),
                            },
                            center.x,
                            center.y,
                        );
                        let points: Vec<Point3WithWidth> = world
                            .contour
                            .points
                            .into_iter()
                            .map(|p| {
                                let (x, y) = p.to_mm();
                                Point3WithWidth {
                                    x,
                                    y,
                                    z,
                                    width: out_width,
                                    flow_factor: 1.0,
                                    overhang_quartile: None,
                                    dist_to_top_mm: 0.0,
                                    overhang_distance_mm: None,
                                }
                            })
                            .collect();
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

            let exposed_top = region.top_shell_index() == Some(0);
            let exposed_bottom = region.bottom_shell_index() == Some(0);
            let top_role = solid_fill_role(region.top_shell_index(), ExtrusionRole::TopSolidInfill);
            let top_fill_order = if exposed_top {
                self.top_surface_fill_order
            } else {
                SurfaceFillOrder::Default
            };
            emit_set(
                region.top_solid_fill(),
                top_role,
                top_fill_order,
                exposed_top && self.calib_flowrate_topinfill_special_order,
                output,
            )?;
            let bottom_role = solid_fill_role(
                region.bottom_shell_index(),
                ExtrusionRole::BottomSolidInfill,
            );
            let bottom_fill_order = if exposed_bottom {
                self.bottom_surface_fill_order
            } else {
                SurfaceFillOrder::Default
            };
            emit_set(
                region.bottom_solid_fill(),
                bottom_role,
                bottom_fill_order,
                false,
                output,
            )?;
            emit_set(
                region.internal_solid_fill(),
                ExtrusionRole::InternalSolidInfill,
                SurfaceFillOrder::Default,
                false,
                output,
            )?;
        }
        Ok(())
    }
}
