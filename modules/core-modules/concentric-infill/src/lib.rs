// -----------------------------------------------------------------------------
// Ported from OrcaSlicer (AGPLv3). This file is an LLM-generated Rust port
// of the Arachne concentric solid infill selection and emission in
// OrcaSlicerDocumented/src/libslic3r/Fill/FillConcentric.cpp
// (FillConcentric::_fill_surface_single, ThickPolylines overload),
// FillBase.cpp (Fill::fill_surface_arachne, Fill::fill_surface_extrusion) and
// Fill.cpp (Layer::make_fills loop_clipping).
//
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Fill/FillConcentric.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Concentric solid infill holder for the `Layer::Infill` stage.
//!
//! Holds `claim:top-fill`, `claim:bottom-fill` and `claim:internal-solid-fill`
//! (ADR-0076). Runs canonical's Arachne branch of
//! `FillConcentric::_fill_surface_single` over the shared
//! `slicer_sdk::concentric_internal::concentric_arachne_params` builder, clips
//! each path end by `seam_gap` (`slicer_core::variable_width::clip_end`),
//! reorders per inset expolygon with `chain_points`, and emits one order-lock
//! tag per inset expolygon (ADR-0062).

#![warn(missing_docs)]
#![warn(unused_imports)]

use slicer_core::flow::{line_width_to_spacing, resolve_role_width, RoleWidthContext};
use slicer_core::polygon_ops::{offset_with_miter_limit, OffsetJoinType};
use slicer_core::shortest_path::chain_points;
use slicer_core::surface_fill_order::SurfaceFillOrder;
use slicer_core::variable_width::{
    clip_end, thick_polyline_to_extrusion_paths_2, to_thick_polyline,
};
use slicer_ir::{
    ConfigValue, ConfigView, ExPolygon, ExtrusionPath3D, ExtrusionRole, Point2, Point3WithWidth,
    ThickPolyline, VariableWidthLines,
};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::concentric_internal::concentric_arachne_params;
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
/// Module-local fatal error code: a percent `seam_gap` reached the module.
const ERR_SEAM_GAP_PERCENT: u32 = 4;
/// Module-local fatal error code: the Arachne wall generator failed.
const ERR_ARACHNE_FAILED: u32 = 5;
/// Module-local fatal error code: an out-of-domain fill-order enum value.
const ERR_INVALID_FILL_ORDER: u32 = 6;
/// Fallback layer height (mm) when the region carries none.
const DEFAULT_LAYER_HEIGHT_MM: f32 = 0.2;

/// Concentric solid infill generator.
pub struct ConcentricInfill {
    seam_gap: f64,
    width_context: RoleWidthContext,
    top_surface_fill_order: SurfaceFillOrder,
    bottom_surface_fill_order: SurfaceFillOrder,
}

fn read_fill_order(config: &ConfigView, key: &str) -> Result<SurfaceFillOrder, ModuleError> {
    let raw = config.require_string(key)?;
    SurfaceFillOrder::from_key(raw).ok_or_else(|| {
        ModuleError::fatal(
            ERR_INVALID_FILL_ORDER,
            format!(
                "concentric-infill: invalid {key} value '{raw}'; expected default, outward or inward"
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

/// Read `seam_gap` in millimetres, rejecting every percent spelling that reaches
/// a module (canonical `Layer::make_fills` passes the resolved absolute mm; a
/// percent value here means the host expansion was bypassed).
fn read_seam_gap(config: &ConfigView) -> Result<f64, ModuleError> {
    if let Some(raw) = config.get("seam_gap") {
        let percent_error = || {
            ModuleError::fatal(
                ERR_SEAM_GAP_PERCENT,
                "concentric-infill: seam_gap percent value reached the module; expected absolute millimetres after expansion",
            )
        };
        match raw {
            ConfigValue::FloatOrPercent {
                is_percent: true, ..
            } => return Err(percent_error()),
            ConfigValue::Percent(_) => return Err(percent_error()),
            ConfigValue::String(text) if text.trim().ends_with('%') => return Err(percent_error()),
            _ => {}
        }
    }
    config.require_float("seam_gap").map_err(|err| {
        ModuleError::fatal(
            ERR_SEAM_GAP_PERCENT,
            format!("concentric-infill: invalid seam_gap: {err}"),
        )
    })
}

fn nearest_point_index(thick: &ThickPolyline, target: (f64, f64)) -> usize {
    let mut best_index = 0usize;
    let mut best_distance = f64::MAX;
    for (index, point) in thick.points.iter().enumerate() {
        let dx = point.x as f64 - target.0;
        let dy = point.y as f64 - target.1;
        let distance = dx * dx + dy * dy;
        if distance < best_distance {
            best_distance = distance;
            best_index = index;
        }
    }
    best_index
}

/// Order Arachne lines by `inset_idx` for a forced surface fill order
/// (canonical `FillConcentric::_fill_surface_single` Arachne overload:
/// `stable_sort` descending for `Outward`, ascending for `Inward`; `Default`
/// leaves the lines untouched). `0` is the outermost inset.
pub fn order_lines_by_inset(lines: &mut VariableWidthLines, order: SurfaceFillOrder) {
    match order {
        SurfaceFillOrder::Default => {}
        SurfaceFillOrder::Outward => {
            lines.sort_by_key(|line| std::cmp::Reverse(line.inset_idx));
        }
        SurfaceFillOrder::Inward => {
            lines.sort_by_key(|line| line.inset_idx);
        }
    }
}

/// `ThickPolyline::start_at_index`: rotate a closed line so it starts at
/// `index`, keeping the closing repeat.
fn start_at_index(thick: &mut ThickPolyline, index: usize) {
    let len = thick.points.len();
    if index == 0 || index + 1 == len {
        return;
    }
    let (Some(first), Some(last)) = (thick.points.first().copied(), thick.points.last().copied())
    else {
        return;
    };
    if first.x == last.x && first.y == last.y && first.width == last.width {
        thick.points.pop();
        thick.points.rotate_left(index);
        let first = thick.points[0];
        thick.points.push(first);
    }
}

#[slicer_module]
impl LayerModule for ConcentricInfill {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        let seam_gap = read_seam_gap(config)?;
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
        let top_surface_fill_order = read_fill_order(config, "top_surface_fill_order")?;
        let bottom_surface_fill_order = read_fill_order(config, "bottom_surface_fill_order")?;
        Ok(Self {
            seam_gap,
            width_context,
            top_surface_fill_order,
            bottom_surface_fill_order,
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
                        "concentric-infill: object_bounds unavailable for {}: {err}",
                        region.object_id()
                    ),
                )
            })?;
            let seam_origin = (
                f64::from(bounds.min.x + bounds.max.x) / 2.0,
                f64::from(bounds.min.y + bounds.max.y) / 2.0,
            );

            let seam_gap = match region.config() {
                Some(view) if view.get("seam_gap").is_some() => read_seam_gap(view)?,
                _ => self.seam_gap,
            };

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
            let nozzle_mm = f64::from(region_width_context.nozzle_diameter);

            let mut emit_set = |polys: &[ExPolygon],
                                role: ExtrusionRole,
                                fill_order: SurfaceFillOrder,
                                output: &mut InfillOutputBuilder|
             -> Result<(), ModuleError> {
                if polys.is_empty() || !region.should_emit(role.clone()) {
                    return Ok(());
                }
                let width =
                    resolve_role_width(role.clone(), first_layer, false, &region_width_context);
                let spacing_mm = line_width_to_spacing(width, layer_height).map_err(|err| {
                    ModuleError::fatal(ERR_NEGATIVE_SPACING, format!("concentric-infill: {err}"))
                })?;
                let spacing_units = slicer_ir::mm_to_units(spacing_mm);
                if spacing_units <= 0 {
                    return Ok(());
                }
                let density = surface_density(&role);
                let spacing_f64 = f64::from(spacing_mm) / density;
                // Canonical `Fill::fill_surface_arachne` inset: overlap (0) -
                // 0.5 * spacing, miter limit 3.
                let inset = offset_with_miter_limit(
                    polys,
                    -(0.5 * spacing_mm),
                    OffsetJoinType::Miter,
                    3.0,
                    0.0,
                );
                for inset_expoly in &inset {
                    let bbox = &inset_expoly.contour.points;
                    if bbox.is_empty() {
                        continue;
                    }
                    let (mut min_x, mut max_x) = (i64::MAX, i64::MIN);
                    let (mut min_y, mut max_y) = (i64::MAX, i64::MIN);
                    for p in bbox {
                        min_x = min_x.min(p.x);
                        max_x = max_x.max(p.x);
                        min_y = min_y.min(p.y);
                        max_y = max_y.max(p.y);
                    }
                    let loops_count =
                        ((max_x - min_x).max(max_y - min_y) / spacing_units + 1).max(1) as u32;
                    // Canonical re-grows the inset by min_spacing / 2.
                    let polygons = offset_with_miter_limit(
                        std::slice::from_ref(inset_expoly),
                        0.5 * spacing_mm,
                        OffsetJoinType::Miter,
                        3.0,
                        0.0,
                    );
                    if polygons.is_empty() {
                        continue;
                    }
                    let params = concentric_arachne_params(
                        spacing_f64,
                        nozzle_mm,
                        f64::from(layer_height),
                        loops_count,
                        nozzle_mm,
                    );
                    let (mut lines, _inner) = slicer_sdk::host::generate_arachne_walls(
                        &polygons, &params,
                    )
                    .map_err(|message| {
                        ModuleError::fatal(
                            ERR_ARACHNE_FAILED,
                            format!("concentric-infill: generate_arachne_walls failed: {message}"),
                        )
                    })?;
                    order_lines_by_inset(&mut lines, fill_order);

                    let mut last_pos = seam_origin;
                    let mut thick_paths: Vec<ThickPolyline> = Vec::new();
                    for line in &lines {
                        if line.junctions.is_empty() {
                            continue;
                        }
                        let mut thick = to_thick_polyline(line);
                        if line.is_closed {
                            let index = nearest_point_index(&thick, last_pos);
                            start_at_index(&mut thick, index);
                        }
                        if let Some(last) = thick.points.last() {
                            last_pos = (last.x as f64, last.y as f64);
                        }
                        thick_paths.push(thick);
                    }

                    let mut clipped: Vec<ThickPolyline> = Vec::new();
                    for mut thick in thick_paths {
                        clip_end(&mut thick, seam_gap);
                        if thick.points.len() >= 2 {
                            clipped.push(thick);
                        }
                    }
                    if clipped.is_empty() {
                        continue;
                    }
                    let order = if fill_order == SurfaceFillOrder::Default {
                        let first_points: Vec<Point2> = clipped
                            .iter()
                            .map(|thick| {
                                let p = thick.points[0];
                                Point2::from_mm(p.x, p.y)
                            })
                            .collect();
                        chain_points(&first_points, None)
                    } else {
                        // Forced order skips `reorder_by_shortest_traverse`.
                        (0..clipped.len()).collect()
                    };
                    let tag = locks.allocate().ok_or_else(|| {
                        ModuleError::fatal(
                            ERR_ORDER_LOCK_EXHAUSTED,
                            "concentric-infill: order-lock tag space exhausted",
                        )
                    })?;
                    for index in order {
                        let thick = &clipped[index];
                        let groups = thick_polyline_to_extrusion_paths_2(thick, 0.05, layer_height);
                        for group in groups {
                            if group.len() < 2 {
                                continue;
                            }
                            let points: Vec<Point3WithWidth> = group
                                .into_iter()
                                .map(|p| Point3WithWidth {
                                    x: p.x,
                                    y: p.y,
                                    z,
                                    width: p.width,
                                    flow_factor: 1.0,
                                    overhang_quartile: None,
                                    dist_to_top_mm: 0.0,
                                    overhang_distance_mm: None,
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
                }
                Ok(())
            };

            let top_role = solid_fill_role(region.top_shell_index(), ExtrusionRole::TopSolidInfill);
            let top_fill_order = if region.top_shell_index() == Some(0) {
                self.top_surface_fill_order
            } else {
                SurfaceFillOrder::Default
            };
            emit_set(region.top_solid_fill(), top_role, top_fill_order, output)?;
            let bottom_role = solid_fill_role(
                region.bottom_shell_index(),
                ExtrusionRole::BottomSolidInfill,
            );
            let bottom_fill_order = if region.bottom_shell_index() == Some(0) {
                self.bottom_surface_fill_order
            } else {
                SurfaceFillOrder::Default
            };
            emit_set(
                region.bottom_solid_fill(),
                bottom_role,
                bottom_fill_order,
                output,
            )?;
            emit_set(
                region.internal_solid_fill(),
                ExtrusionRole::InternalSolidInfill,
                SurfaceFillOrder::Default,
                output,
            )?;
        }
        Ok(())
    }
}
