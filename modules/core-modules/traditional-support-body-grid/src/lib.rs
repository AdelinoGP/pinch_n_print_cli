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
//! Alternating-angle rectilinear-grid traditional support body holder
//! (ADR-0076).
//!
//! Holds `claim:support-base-fill` selected by the `support_base_fill_holder`
//! host key. Emits raw rectilinear scan-fill body paths at canonical
//! `smpRectilinearGrid` body angles — `support_angle` on even support layers
//! and `support_angle + 90°` on odd ones, matching canonical
//! `generate_support_toolpaths` (`Support/SupportCommon.cpp`) selecting
//! `angles[support_layer_id % angles.size()]` — for
//! `SupportPlanRole::SupportBody` regions via the shared
//! `slicer_core::support_fill::fill_rectilinear` kernel. Shallow raw-geometry
//! emitter: no inline linking (ADR-0025 — linking belongs to `support-linker`
//! at `Layer::SupportPostProcess`).

#![warn(missing_docs)]
#![warn(unused_imports)]

use slicer_ir::{ConfigView, ExtrusionRole};
use slicer_sdk::builders::SupportOutputBuilder;
use slicer_sdk::config_predicates::required_percent_magnitude;
use slicer_sdk::error::ModuleError;
use slicer_sdk::slicer_module;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;
use slicer_sdk::LayerCollectionBuilder;

/// Canonical `SCALED_EPSILON` equivalent at PnP's 100 nm/unit scale.
const CLOSING_EPSILON_MM: f64 = 0.0001;

/// Grid traditional support body holder: alternating-angle rectilinear
/// scan-fill for `SupportPlanRole::SupportBody` regions.
pub struct GridSupportBody {
    /// Whether support generation is enabled.
    enabled: bool,
    /// Canonical support base-pattern spacing in millimeters.
    base_pattern_spacing_mm: f32,
    /// Base support angle in degrees.
    base_angle: f32,
    /// Extrusion line width in millimeters.
    line_width: f32,
    /// Resolved interface flow ratio as a percentage.
    interface_flow_percent: f32,
    /// Configured top-interface line gap in millimeters.
    top_interface_spacing_mm: f32,
    /// Configured bottom-interface line gap in millimeters.
    bottom_interface_spacing_mm: f32,
    /// Whether interface regularization uses the `snug` smoothing branch.
    smooth_supports: bool,
}

#[slicer_module]
impl LayerModule for GridSupportBody {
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
        let interface_flow_percent = required_percent_magnitude(config, "support_interface_flow")?;
        let top_interface_spacing_mm = config.require_float("support_interface_spacing")? as f32;
        let bottom_interface_spacing_mm =
            config.require_float("support_bottom_interface_spacing")? as f32;
        let smooth_supports = config
            .require_string("support_style")?
            .eq_ignore_ascii_case("snug");
        Ok(Self {
            enabled,
            base_pattern_spacing_mm,
            base_angle,
            line_width,
            interface_flow_percent,
            top_interface_spacing_mm,
            bottom_interface_spacing_mm,
            smooth_supports,
        })
    }

    fn run_support(
        &self,
        layer_index: u32,
        regions: &[SliceRegionView],
        paint: &PaintRegionLayerView,
        output: &mut SupportOutputBuilder,
        anchored_collection: &mut LayerCollectionBuilder,
        config: &ConfigView,
    ) -> Result<(), ModuleError> {
        if !self.enabled {
            return Ok(());
        }

        // Canonical `generate_support_toolpaths` (`Support/SupportCommon.cpp`):
        // for `smpRectilinearGrid` the body angle list is
        // `{ base_angle, support_angle + 90° }` and the filler takes
        // `angles[support_layer_id % angles.size()]`. `layer_index` is the
        // global support layer index (raft layers occupy leading indices), so
        // its parity is the canonical selector.
        let angle_rad = (self.base_angle as f64).to_radians()
            + (layer_index % 2) as f64 * std::f64::consts::FRAC_PI_2;
        let cos_a = angle_rad.cos();
        let sin_a = angle_rad.sin();
        let mut off_grid_entities: Vec<slicer_ir::AnchoredEntity> = Vec::new();

        for region in regions {
            let z = region.z();
            let layer_height = if region.effective_layer_height() > 0.0 {
                region.effective_layer_height()
            } else {
                config.require_float("layer_height")? as f32
            };

            let pitches = slicer_core::support_fill::support_pitches(
                self.line_width,
                self.interface_flow_percent,
                self.base_pattern_spacing_mm,
                self.top_interface_spacing_mm,
                self.bottom_interface_spacing_mm,
                layer_height,
            )
            .map_err(|e| ModuleError::non_fatal(333, e.to_string()))?;
            let line_spacing = slicer_ir::mm_to_units(pitches.body_pitch_mm);
            let s_mm = slicer_core::flow::line_width_to_spacing(self.line_width, layer_height)
                .map_err(|e| ModuleError::non_fatal(333, e.to_string()))?;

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
                    return Err(ModuleError::non_fatal(
                        333,
                        format!(
                            "traditional support family-attribution mismatch: {}",
                            entry.family_id
                        ),
                    ));
                }
                if !entry.roles.iter().any(|role| !role.regions.is_empty()) {
                    return Err(ModuleError::non_fatal(
                        334,
                        "traditional support plan-required: no planned polygon",
                    ));
                }
                let off_grid = entry.anchor_z.abs_diff(slicer_ir::mm_to_units(z))
                    > slicer_ir::AnchoredGeometryContract::COORDINATE_TOLERANCE_UNITS as u64;
                let print_z_mm = if off_grid {
                    slicer_ir::units_to_mm(entry.anchor_z)
                } else {
                    z
                };
                output.begin_region(
                    region.object_id(),
                    *region.region_id(),
                    region.variant_chain(),
                );
                let rendered = slicer_core::support_regularize::regularize_entry_roles(
                    &entry.roles,
                    pitches.interface_flow_spacing_mm,
                    pitches.top_pitch_mm,
                    pitches.bottom_pitch_mm,
                    self.smooth_supports,
                )
                .unwrap_or_else(|| {
                    entry
                        .roles
                        .iter()
                        .map(|role| (role.role, role.regions.clone()))
                        .collect()
                });
                for (role, role_regions) in rendered.iter() {
                    if *role != slicer_ir::SupportPlanRole::SupportBody {
                        continue;
                    }
                    for expoly in role_regions {
                        // Canonical `Fill::fill_surface` pre-processing:
                        // closing_ex(SCALED_EPSILON) then inset by
                        // overlap - 0.5*s (overlap = 0 -> -0.5*s).
                        let closed = slicer_core::polygon_ops::closing_ex(
                            std::slice::from_ref(expoly),
                            CLOSING_EPSILON_MM,
                            slicer_core::polygon_ops::OffsetJoinType::Square,
                        );
                        let inset = slicer_core::polygon_ops::offset(
                            &closed,
                            -0.5 * s_mm,
                            slicer_core::polygon_ops::OffsetJoinType::Square,
                            0.0,
                        );
                        for inset_expoly in &inset {
                            let paths = slicer_core::support_fill::fill_rectilinear(
                                inset_expoly,
                                line_spacing,
                                cos_a,
                                sin_a,
                                print_z_mm,
                                1.0,
                                false,
                                self.line_width,
                            );
                            for mut path in paths {
                                path.role = ExtrusionRole::SupportMaterial;
                                if off_grid {
                                    off_grid_entities.push(slicer_ir::AnchoredEntity {
                                        local_id: off_grid_entities.len() as u64,
                                        anchor_global_layer_index: entry.anchor_layer_index,
                                        geometry: slicer_ir::AnchoredGeometryContract::Planar {
                                            z: entry.anchor_z,
                                        },
                                        input_capabilities: vec!["support.plan".to_string()],
                                        output_capabilities: vec!["extrusion.paths".to_string()],
                                        provenance: slicer_ir::AnchoredEntityProvenance {
                                            requesting_feature: "support-stage".to_string(),
                                            source_plan_entry: format!(
                                                "{}:{}:{}",
                                                entry.object_id,
                                                entry.region_id,
                                                entry.body_ids.first().cloned().unwrap_or_default()
                                            ),
                                        },
                                        path_points: path
                                            .points
                                            .iter()
                                            .map(|point| slicer_ir::Point3WithWidth {
                                                z: print_z_mm,
                                                ..*point
                                            })
                                            .collect(),
                                        role: path.role.clone(),
                                    });
                                    continue;
                                }
                                output
                                    .push_support_path(path)
                                    .map_err(|message| ModuleError::fatal(2, message))?;
                            }
                        }
                    }
                }
            }
        }
        if !off_grid_entities.is_empty() {
            anchored_collection
                .set_anchored_event_collection(slicer_ir::OrderedEventCollection {
                    anchor_global_layer_index: layer_index,
                    events: off_grid_entities,
                    runtime_hooks: slicer_ir::AnchoredEventRuntimeHooks::default(),
                })
                .map_err(|e| ModuleError::non_fatal(336, e))?;
        }
        Ok(())
    }
}
