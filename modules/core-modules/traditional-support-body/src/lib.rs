// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: Support/SupportCommon.cpp (body branch of
// generate_support_toolpaths)
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Default constant-angle traditional support body holder (ADR-0076).
//!
//! Holds `claim:support-base-fill` selected by the `support_base_fill_holder`
//! host key (default). Emits raw constant-angle (`support_angle`) scan-fill
//! body paths for `SupportPlanRole::SupportBody` regions via the shared
//! `slicer_core::support_fill::fill_rectilinear` kernel. Shallow raw-geometry
//! emitter: no inline linking (ADR-0025 — linking belongs to `support-linker`
//! at `Layer::SupportPostProcess`).

#![warn(missing_docs)]
#![warn(unused_imports)]

use slicer_ir::{ConfigView, ExtrusionRole};
use slicer_sdk::builders::SupportOutputBuilder;
use slicer_sdk::error::ModuleError;
use slicer_sdk::slicer_module;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;
use slicer_sdk::LayerCollectionBuilder;

/// Default traditional support body holder: constant-angle rectilinear
/// scan-fill for `SupportPlanRole::SupportBody` regions.
pub struct TraditionalSupportBody {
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
impl LayerModule for TraditionalSupportBody {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        let enabled = config.require_bool("enable_support")?;
        let base_angle = config.require_float("support_angle")? as f32;
        let nozzle_diameter = config.require_float("nozzle_diameter")?;
        let raw_line_width = config.require_float("line_width")? as f32;
        // Canonical auto rule (`Flow::support_material_flow`): a non-positive
        // `support_line_width` falls back to `line_width`, and a non-positive
        // `line_width` to the nozzle diameter.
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

        // Canonical parity fix (packet orca-feature-gaps_61 step 4): constant
        // `support_angle` across ALL layers. The pre-split `traditional-support`
        // alternated +90° on odd layers; canonical `generate_support_toolpaths`
        // keeps `filler->angle = base_angle` constant for both rectilinear and
        // honeycomb. The alternating-grid variant belongs to ticket 213's
        // `traditional-support-body-grid`.
        let angle_rad = (self.base_angle as f64).to_radians();
        let cos_a = angle_rad.cos();
        let sin_a = angle_rad.sin();

        for region in regions {
            let z = region.z();
            let layer_height = if region.effective_layer_height() > 0.0 {
                region.effective_layer_height()
            } else {
                config.require_float("layer_height")? as f32
            };

            let pitches = slicer_core::support_fill::support_pitches(
                self.line_width,
                100.0,
                self.base_pattern_spacing_mm,
                0.0,
                0.0,
                layer_height,
            )
            .map_err(|e| ModuleError::non_fatal(333, e.to_string()))?;
            let line_spacing = slicer_ir::mm_to_units(pitches.body_pitch_mm);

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
                        let paths = slicer_core::support_fill::fill_rectilinear(
                            expoly,
                            line_spacing,
                            cos_a,
                            sin_a,
                            z,
                            1.0,
                            false,
                            self.line_width,
                        );
                        for mut path in paths {
                            path.role = ExtrusionRole::SupportMaterial;
                            let _ = output.push_support_path(path);
                        }
                    }
                }
            }
        }
        Ok(())
    }
}
