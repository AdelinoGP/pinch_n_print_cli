// -----------------------------------------------------------------------------
// Ported from OrcaSlicer (AGPLv3). This file is an LLM-generated Rust port
// of the monotonic solid infill selection and emission in
// OrcaSlicerDocumented/src/libslic3r/Fill/Fill.cpp (group_fills,
// calculate_infill_rotation_angle), FillBase.cpp (_infill_direction,
// fill_surface_extrusion) and FillRectilinear.cpp (FillMonotonic).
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
//! Monotonic solid infill holder for the `Layer::Infill` stage.
//!
//! Holds `claim:top-fill`, `claim:bottom-fill` and `claim:internal-solid-fill`
//! (ADR-0076). Each expolygon is self-linked and self-clipped by the ungated
//! `slicer_core::fill_lines` kernel and emitted as one order-locked unit
//! (ADR-0062), so the infill linker and path optimizer leave the monotonic
//! sweep intact.

#![warn(missing_docs)]
#![warn(unused_imports)]

use slicer_core::fill_lines::{fill_surface_by_lines, LinesParams};
use slicer_core::flow::{
    flow_to_width, line_width_to_spacing, resolve_role_width, RoleWidthContext,
};
use slicer_core::narrow_solid::{split_solid_surface, NarrowSplit, SplitBranch};
use slicer_core::polygon_ops::union_ex;
use slicer_ir::{
    ConfigValue, ConfigView, ExPolygon, ExtrusionPath3D, ExtrusionRole, Point2, Point3WithWidth,
};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::concentric_internal::{fill_concentric_internal, ConcentricInternalParams};
use slicer_sdk::error::ModuleError;
use slicer_sdk::slicer_module;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;
use slicer_sdk::OrderLockAllocator;

/// Module-local fatal error code: `object_bounds` returned `HostUnavailable`.
const ERR_OBJECT_BOUNDS_UNAVAILABLE: u32 = 1;
/// Fallback layer height (mm) when the region carries none.
const DEFAULT_LAYER_HEIGHT_MM: f32 = 0.2;
/// Module-local fatal error code: the order-lock allocator is exhausted.
const ERR_ORDER_LOCK_EXHAUSTED: u32 = 2;
/// Module-local fatal error code: the resolved width produced non-positive spacing.
const ERR_NEGATIVE_SPACING: u32 = 3;
/// Module-local fatal error code: a percent `seam_gap` reached the module.
const ERR_SEAM_GAP_PERCENT: u32 = 4;
/// Module-local fatal error code: the Arachne wall generator failed.
const ERR_ARACHNE_FAILED: u32 = 5;

/// Monotonic solid infill generator.
pub struct MonotonicInfill {
    /// Base solid infill angle in degrees (`solid_infill_direction`).
    solid_infill_direction: f32,
    /// Canonical `align_infill_direction_to_model` (host key, default false).
    align_infill_direction_to_model: bool,
    /// Host-published per-object model rotation in degrees.
    model_rotation_deg: f32,
    /// Z Anti-Aliasing master gate (`zaa_enabled`, canonical default false).
    zaa_enabled: bool,
    /// Suppress odd-layer fill-direction alternation while ZAA is enabled
    /// (`zaa_dont_alternate_fill_direction`, canonical default false).
    zaa_dont_alternate_fill_direction: bool,
    /// Resolved per-role width inputs.
    width_context: RoleWidthContext,
    /// Canonical `detect_narrow_internal_solid_infill`: split every
    /// internal-solid area into a normal part and a narrow part filled with
    /// `FillConcentricInternal`.
    detect_narrow_internal_solid_infill: bool,
    /// Canonical `seam_gap` in millimetres (canonical `Layer::make_fills`
    /// `loop_clipping`), applied to every concentric loop end.
    seam_gap: f64,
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

/// Read `detect_narrow_internal_solid_infill` per region (canonical reads
/// `layerm->region().config().detect_narrow_internal_solid_infill`), falling
/// back to the module-level value when the region carries no view. A non-bool
/// value is fatal and names the key (`ConfigView::require_bool`).
fn read_detect_narrow(region: &SliceRegionView, fallback: bool) -> Result<bool, ModuleError> {
    match region.config() {
        Some(view) if view.get("detect_narrow_internal_solid_infill").is_some() => {
            Ok(view.require_bool("detect_narrow_internal_solid_infill")?)
        }
        _ => Ok(fallback),
    }
}

/// Read `seam_gap` in millimetres, rejecting every percent spelling that
/// reaches a module (canonical `Layer::make_fills` passes the resolved absolute
/// millimetres).
fn read_seam_gap(config: &ConfigView) -> Result<f64, ModuleError> {
    if let Some(raw) = config.get("seam_gap") {
        let percent_error = || {
            ModuleError::fatal(
                ERR_SEAM_GAP_PERCENT,
                "monotonic-infill: seam_gap percent value reached the module; expected absolute millimetres after expansion",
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
            format!("monotonic-infill: invalid seam_gap: {err}"),
        )
    })
}

/// Per-region `seam_gap`, falling back to the module value.
fn read_region_seam_gap(region: &SliceRegionView, fallback: f64) -> Result<f64, ModuleError> {
    match region.config() {
        Some(view) if view.get("seam_gap").is_some() => read_seam_gap(view),
        _ => Ok(fallback),
    }
}

/// Fill the narrow part of one region with canonical `FillConcentricInternal`
/// (spec D4) and publish the bucket.
///
/// One order-lock tag per narrow ExPolygon: canonical
/// `FillConcentricInternal::no_sort()` is an atomic authored sequence
/// (ADR-0062). `seam_origin` is the object's XY bbox centre — canonical
/// `last_pos = (0, 0)` in the centred object frame — which the caller resolves
/// through `slicer_sdk::host::object_bounds` (spec D4, AC-N3). This fill
/// performs no host read.
#[allow(clippy::too_many_arguments)]
fn emit_concentric_narrow(
    seam_origin: Point2,
    narrow: &[ExPolygon],
    spacing_mm: f64,
    layer_height_mm: f64,
    nozzle_mm: f64,
    seam_gap_mm: f64,
    z: f32,
    locks: &mut OrderLockAllocator,
    output: &mut InfillOutputBuilder,
) -> Result<(), ModuleError> {
    if narrow.is_empty() {
        return Ok(());
    }
    for expolygon in narrow {
        let tag = locks.allocate().ok_or_else(|| {
            ModuleError::fatal(
                ERR_ORDER_LOCK_EXHAUSTED,
                "monotonic-infill: order-lock tag space exhausted",
            )
        })?;
        let params = ConcentricInternalParams {
            spacing_mm,
            layer_height_mm,
            nozzle_diameter_mm: nozzle_mm,
            loop_clipping_mm: seam_gap_mm,
            seam_origin,
            z,
        };
        let paths = fill_concentric_internal(expolygon, &params).map_err(|message| {
            ModuleError::fatal(
                ERR_ARACHNE_FAILED,
                format!("monotonic-infill: concentric internal fill failed: {message}"),
            )
        })?;
        for path in paths {
            let mut path = path;
            path.order_lock = Some(tag);
            let _ = output.push_solid_path(path);
        }
    }
    let _ = output.push_narrow_internal_solid_fill(narrow.to_vec());
    Ok(())
}

#[slicer_module]
impl LayerModule for MonotonicInfill {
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
            sparse_infill_line_width: width_value(config, "sparse_infill_line_width"),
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
            zaa_enabled: config.get_bool("zaa_enabled").unwrap_or(false),
            zaa_dont_alternate_fill_direction: config
                .get_bool("zaa_dont_alternate_fill_direction")
                .unwrap_or(false),
            width_context,
            detect_narrow_internal_solid_infill: config
                .require_bool("detect_narrow_internal_solid_infill")?,
            seam_gap: read_seam_gap(config)?,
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
            // Canonical `_layer_angle`: 0 on even layer ids, pi/2 on odd, and
            // suppressed while ZAA is enabled with
            // `zaa_dont_alternate_fill_direction` (canonical
            // `rcfg.zaa_enabled && rcfg.zaa_dont_alternate_fill_direction`).
            let zaa_enabled = slicer_sdk::config_resolution::resolve_bool(
                region,
                "zaa_enabled",
                self.zaa_enabled,
            );
            let dont_alternate = zaa_enabled
                && slicer_sdk::config_resolution::resolve_bool(
                    region,
                    "zaa_dont_alternate_fill_direction",
                    self.zaa_dont_alternate_fill_direction,
                );
            let layer_angle = if !dont_alternate && layer_index % 2 == 1 {
                std::f64::consts::FRAC_PI_2
            } else {
                0.0
            };
            let z = region.z();
            let layer_height = if region.effective_layer_height() > 0.0 {
                region.effective_layer_height()
            } else {
                DEFAULT_LAYER_HEIGHT_MM
            };

            // Object-bbox centre: canonical `Fill::_infill_direction` takes
            // the object bounding-box centre as the pattern reference point.
            let bounds = slicer_sdk::host::object_bounds(region.object_id()).map_err(|err| {
                ModuleError::fatal(
                    ERR_OBJECT_BOUNDS_UNAVAILABLE,
                    format!(
                        "monotonic-infill: object_bounds unavailable for {}: {err}",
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
            let solid_infill_direction = solid_infill_direction
                + if slicer_sdk::config_resolution::resolve_bool(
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
            let angle_rad = f64::from(solid_infill_direction).to_radians() + layer_angle;

            // ── Packet 64: narrow internal-solid split (canonical
            // `group_fills` → `split_solid_surface`, `Fill/Fill.cpp`) ────────
            //
            // The split domain is `union_ex` of every polygon this holder emits
            // as `InternalSolidInfill`: the top and bottom buckets when their
            // shell index ≥ 1, plus the whole internal-solid bucket. Monotonic
            // is line-based in canonical, and its scan lines run along
            // `angle_rad` (`solid_infill_direction` + the per-layer alternation,
            // packet 12). Exposed depth-0 shells are never split.
            let internal_role = ExtrusionRole::InternalSolidInfill;
            let top_role = solid_fill_role(region.top_shell_index(), ExtrusionRole::TopSolidInfill);
            let bottom_role = solid_fill_role(
                region.bottom_shell_index(),
                ExtrusionRole::BottomSolidInfill,
            );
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

            let detect_narrow =
                read_detect_narrow(region, self.detect_narrow_internal_solid_infill)?;
            let narrow_split: Option<(NarrowSplit, f64)> = if detect_narrow
                && region.should_emit(internal_role.clone())
            {
                let mut domain: Vec<ExPolygon> = Vec::new();
                if top_role == internal_role {
                    domain.extend(region.top_solid_fill().iter().cloned());
                }
                if bottom_role == internal_role {
                    domain.extend(region.bottom_solid_fill().iter().cloned());
                }
                domain.extend(region.internal_solid_fill().iter().cloned());
                if domain.is_empty() {
                    None
                } else {
                    let width = resolve_role_width(
                        internal_role.clone(),
                        first_layer,
                        false,
                        &region_width_context,
                    );
                    let spacing_mm = line_width_to_spacing(width, layer_height).map_err(|err| {
                        ModuleError::fatal(ERR_NEGATIVE_SPACING, format!("monotonic-infill: {err}"))
                    })?;
                    let split = split_solid_surface(
                        &union_ex(&domain),
                        f64::from(spacing_mm),
                        SplitBranch::LineBased {
                            line_direction_rad: angle_rad,
                        },
                    );
                    if split.narrow.is_empty() {
                        None
                    } else {
                        Some((split, f64::from(spacing_mm)))
                    }
                }
            } else {
                None
            };
            let internal_replaced = narrow_split.is_some();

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
                    ModuleError::fatal(ERR_NEGATIVE_SPACING, format!("monotonic-infill: {err}"))
                })?;
                let spacing_units = slicer_ir::mm_to_units(spacing_mm);
                for expoly in polys {
                    let lines = fill_surface_by_lines(
                        expoly,
                        &LinesParams {
                            spacing_units,
                            density: 1.0,
                            angle_rad,
                            reference,
                            monotonic: true,
                            dont_connect: false,
                            dont_adjust: false,
                            pattern_shift_units: 0,
                            horiz_move_nm: 0.0,
                            locked_zag: false,
                            contour_connect: false,
                            consistent_pattern: None,
                        },
                    );
                    if lines.polylines.is_empty() {
                        continue;
                    }
                    let tag = locks.allocate().ok_or_else(|| {
                        ModuleError::fatal(
                            ERR_ORDER_LOCK_EXHAUSTED,
                            "monotonic-infill: order-lock tag space exhausted",
                        )
                    })?;
                    let adjusted_spacing_mm = slicer_ir::units_to_mm(lines.spacing_units);
                    let adjusted_width = flow_to_width(adjusted_spacing_mm, layer_height);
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

            // Top shells: depth 0 is TopSolidInfill, depth >= 1 internal solid.
            if !(internal_replaced && top_role == internal_role) {
                emit_set(region.top_solid_fill(), top_role.clone(), output)?;
            }

            if !(internal_replaced && bottom_role == internal_role) {
                emit_set(region.bottom_solid_fill(), bottom_role.clone(), output)?;
            }

            if let Some((split, spacing_mm)) = narrow_split.as_ref() {
                // Packet 64 D3: monotonic is self-clipping, so the normal part
                // goes straight to `fill_surface_by_lines`, which applies
                // canonical's own `ExPolygonWithOffset` inset. All three
                // sources share one role, so the normal part is emitted once
                // over the union-derived `normal`.
                emit_set(&split.normal, ExtrusionRole::InternalSolidInfill, output)?;

                let seam_gap = read_region_seam_gap(region, self.seam_gap)?;
                // Reuse the object bbox already resolved above for the fill
                // reference: canonical `last_pos = (0, 0)` in the centred
                // object frame is its centre in world millimetres.
                let seam_origin = reference;
                emit_concentric_narrow(
                    seam_origin,
                    &split.narrow,
                    *spacing_mm,
                    f64::from(layer_height),
                    f64::from(region_width_context.nozzle_diameter),
                    seam_gap,
                    z,
                    &mut locks,
                    output,
                )?;
            } else {
                // Converted islands / internal bucket always use InternalSolidInfill.
                emit_set(
                    region.internal_solid_fill(),
                    ExtrusionRole::InternalSolidInfill,
                    output,
                )?;
            }
        }
        Ok(())
    }
}
