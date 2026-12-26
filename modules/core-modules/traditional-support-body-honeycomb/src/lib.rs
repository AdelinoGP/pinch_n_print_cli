// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: Fill/FillHoneycomb.cpp::_fill_surface_single,
// Support/SupportCommon.cpp (body branch of generate_support_toolpaths)
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Pure honeycomb traditional support body holder (ADR-0076).
//!
//! Holds `claim:support-base-fill`. Emits raw, unlinked clipped honeycomb
//! walls for every `SupportPlanRole::SupportBody` region via the shared
//! `slicer_core::fill_honeycomb` kernel. Applies canonical's `closing_ex` +
//! half-spacing inset before calling the kernel; no inline linking (ADR-0025 —
//! linking belongs to `support-linker` at `Layer::SupportPostProcess`) and no
//! `fill_rectilinear` fallback (bed flange is ticket 242).

#![warn(missing_docs)]
#![warn(unused_imports)]

use slicer_ir::{ConfigView, ExtrusionPath3D, ExtrusionRole, Point3WithWidth};
use slicer_sdk::builders::SupportOutputBuilder;
use slicer_sdk::error::ModuleError;
use slicer_sdk::slicer_module;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;
use slicer_sdk::LayerCollectionBuilder;

/// Pure honeycomb traditional support body holder.
pub struct TraditionalSupportBodyHoneycomb {
    /// Whether support generation is enabled.
    enabled: bool,
    /// Canonical support base-pattern spacing in millimeters.
    base_pattern_spacing_mm: f32,
    /// Base support angle in degrees.
    base_angle: f32,
    /// Extrusion line width in millimeters.
    line_width: f32,
}

#[slicer_module]
impl LayerModule for TraditionalSupportBodyHoneycomb {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        let enabled = config.require_bool("enable_support")?;
        let base_angle = config.require_float("support_angle")? as f32;
        let nozzle_diameter = config.require_float("nozzle_diameter")?;
        let raw_line_width = config.require_float("line_width")? as f32;
        let line_width = match raw_line_width {
            w if w > 0.0 => w,
            _ if nozzle_diameter > 0.0 => nozzle_diameter as f32,
            _ => 0.4,
        };
        let line_width = config
            .get_abs_value("support_line_width", nozzle_diameter)
            .or_else(|| config.get_int("support_line_width").map(|v| v as f64))
            .map(|width| {
                if width > 0.0 {
                    width as f32
                } else {
                    line_width
                }
            })
            .filter(|width| *width > 0.0)
            .unwrap_or(line_width);
        let base_pattern_spacing_mm = config.require_float("support_base_pattern_spacing")? as f32;
        Ok(Self {
            enabled,
            base_pattern_spacing_mm,
            base_angle,
            line_width,
        })
    }

    fn run_support(
        &self,
        layer_index: u32,
        regions: &[SliceRegionView],
        paint: &PaintRegionLayerView,
        output: &mut SupportOutputBuilder,
        _anchored_collection: &mut LayerCollectionBuilder,
        config: &ConfigView,
    ) -> Result<(), ModuleError> {
        if !self.enabled {
            return Ok(());
        }

        let base_angle_rad = (self.base_angle as f64).to_radians();

        for region in regions {
            let z = region.z();
            let layer_height = if region.effective_layer_height() > 0.0 {
                region.effective_layer_height()
            } else {
                config.require_float("layer_height")? as f32
            };

            // Canonical `SupportParameters`: flow spacing s and density
            // min(1, s / (support_base_pattern_spacing + s)).
            let s_mm = slicer_core::flow::line_width_to_spacing(self.line_width, layer_height)
                .map_err(|e| ModuleError::non_fatal(333, e.to_string()))?;
            let density = (s_mm / (self.base_pattern_spacing_mm + s_mm)).min(1.0) as f64;
            let spacing_units = slicer_ir::mm_to_units(s_mm);

            let planned_entries = paint.support_plan_entries_for(
                region.object_id().as_str(),
                *region.region_id(),
                region.variant_chain(),
            );
            if planned_entries.is_empty() {
                continue;
            }

            for entry in planned_entries.iter().filter(|entry| {
                entry.anchor_layer_index == layer_index && entry.decline_reason.is_none()
            }) {
                if entry.family_id != "traditional" {
                    continue;
                }
                output.begin_region(
                    region.object_id(),
                    *region.region_id(),
                    region.variant_chain(),
                );
                for role_region in &entry.roles {
                    if role_region.role != slicer_ir::SupportPlanRole::SupportBody {
                        continue;
                    }
                    for expoly in &role_region.regions {
                        // Canonical `Fill::fill_surface` pre-processing:
                        // closing_ex(SCALED_EPSILON) then inset by
                        // overlap - 0.5*s (overlap = 0 -> -0.5*s).
                        // SCALED_EPSILON ≈ 1 unit = 0.0001 mm at PnP scale.
                        let closed = slicer_core::polygon_ops::closing_ex(
                            std::slice::from_ref(expoly),
                            0.0001_f64,
                            slicer_core::polygon_ops::OffsetJoinType::Square,
                        );
                        let inset = slicer_core::polygon_ops::offset(
                            &closed,
                            -0.5 * s_mm,
                            slicer_core::polygon_ops::OffsetJoinType::Square,
                            0.0,
                        );
                        for inset_expoly in &inset {
                            let polylines = slicer_core::fill_honeycomb::fill_honeycomb(
                                inset_expoly,
                                spacing_units,
                                density,
                                base_angle_rad,
                            );
                            for polyline in polylines {
                                let points: Vec<Point3WithWidth> = polyline
                                    .iter()
                                    .map(|p| Point3WithWidth {
                                        x: slicer_ir::units_to_mm(p.x),
                                        y: slicer_ir::units_to_mm(p.y),
                                        z,
                                        width: self.line_width,
                                        flow_factor: 1.0,
                                        overhang_quartile: None,
                                        dist_to_top_mm: 0.0,
                                        overhang_distance_mm: None,
                                    })
                                    .collect();
                                if points.len() >= 2 {
                                    let _ = output.push_support_path(ExtrusionPath3D {
                                        points,
                                        role: ExtrusionRole::SupportMaterial,
                                        speed_factor: 1.0,
                                        tool_index: None,
                                        order_lock: None,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
}
