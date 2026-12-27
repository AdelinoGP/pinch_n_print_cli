// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: Support/SupportCommon.cpp (interface branch of
// generate_support_toolpaths), Support/SupportParameters.hpp,
// Fill/FillRectilinear.cpp::FillGrid
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Canonical `smipGrid` traditional support interface holder (ADR-0076).
//!
//! Holds `claim:support-interface-fill`, selected by the
//! `support_interface_fill_holder` host key (default `traditional-support`).
//! Emits raw, unlinked interface geometry matching canonical `smipGrid`:
//! `SupportParameters::support_interface_angle` returns `base_angle`
//! (`deg2rad(support_angle)`) and `FillGrid::fill_surface` draws the
//! `{0, π/2}` line pair, so every interface region gets two line families at
//! `support_angle` and `support_angle + 90°` on every layer at the shared
//! interface pitch. No body or raft paths are emitted (those belong to the
//! `claim:support-base-fill` body holders and `traditional-support`'s raft
//! arm). Honours `support_interface_loop_pattern` through packet 15's
//! `slicer_core::support_loops::contact_loops` kernel.

#![warn(missing_docs)]
#![warn(unused_imports)]

use std::f64::consts::FRAC_PI_2;

use slicer_ir::{ConfigView, ExPolygon, ExtrusionPath3D, ExtrusionRole, Point3WithWidth};
use slicer_sdk::builders::SupportOutputBuilder;
use slicer_sdk::config_predicates::required_percent_magnitude;
use slicer_sdk::error::ModuleError;
use slicer_sdk::slicer_module;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;
use slicer_sdk::LayerCollectionBuilder;

/// Canonical `#define SUPPORT_MATERIAL_MARGIN 1.5` (`Support/SupportCommon.cpp`):
/// the radial margin by which contact loops are clipped to the contact region.
const SUPPORT_MATERIAL_MARGIN_MM: f32 = 1.5;

/// Canonical `smipGrid` traditional support interface holder.
pub struct TraditionalSupportInterfaceGrid {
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
    /// Canonical `support_params.support_style != smsGrid` — whether interface
    /// regularization runs the `closing` + `smooth_outward` branch of
    /// `generate_interface_layers`' `regularize` lambda.
    smooth_supports: bool,
    /// Canonical `support_interface_loop_pattern`: when true, the top-interface
    /// contact layer is covered by scalloped contact loops and the scan fill is
    /// trimmed away from them (`LoopInterfaceProcessor::generate`,
    /// `Support/SupportCommon.cpp`).
    interface_loop_pattern: bool,
}

#[slicer_module]
impl LayerModule for TraditionalSupportInterfaceGrid {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        // Every key below is declared in
        // `traditional-support-interface-grid.toml`; the registry seeds its
        // default into every bound view, so absence is a contract violation.
        let enabled = config.require_bool("enable_support")?;
        let base_angle = config.require_float("support_angle")? as f32;
        let line_width = config.require_float("line_width")? as f32;
        let nozzle_diameter = config.require_float("nozzle_diameter")?;
        // Canonical auto rule (`Flow::support_material_flow`, `Flow.cpp`): a
        // non-positive `support_line_width` falls back to `line_width`, and a
        // non-positive `line_width` (Orca's auto `0`) to the nozzle diameter.
        let line_width = match line_width {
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
        let interface_loop_pattern = config.require_bool("support_interface_loop_pattern")?;
        Ok(Self {
            enabled,
            base_pattern_spacing_mm,
            base_angle,
            line_width,
            interface_flow_percent,
            top_interface_spacing_mm,
            bottom_interface_spacing_mm,
            smooth_supports,
            interface_loop_pattern,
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

        // Canonical `SupportParameters::support_interface_angle` smipGrid arm:
        // `base_angle = deg2rad(support_angle)`. `FillGrid::fill_surface`
        // (`Fill/FillRectilinear.cpp`) then emits the `{0, π/2}` multiline pair
        // relative to that angle; `FillGrid::_layer_angle` returns 0 so the grid
        // never rotates between layers.
        let base_angle_rad = (self.base_angle as f64).to_radians();
        let base_cos = base_angle_rad.cos();
        let base_sin = base_angle_rad.sin();
        let perp_angle_rad = base_angle_rad + FRAC_PI_2;
        let perp_cos = perp_angle_rad.cos();
        let perp_sin = perp_angle_rad.sin();
        let families = [(base_cos, base_sin), (perp_cos, perp_sin)];

        let mut off_grid_entities: Vec<slicer_ir::AnchoredEntity> = Vec::new();

        for region in regions {
            let z = region.z();
            let layer_height = if region.effective_layer_height() > 0.0 {
                region.effective_layer_height()
            } else {
                config.require_float("layer_height")? as f32
            };
            let (
                interface_width_mm,
                interface_flow_spacing_mm,
                _body_pitch_mm,
                top_interface_pitch_mm,
                bottom_interface_pitch_mm,
            ) = self.pitches_mm(layer_height)?;
            let top_interface_line_spacing = slicer_ir::mm_to_units(top_interface_pitch_mm);
            let bottom_interface_line_spacing = slicer_ir::mm_to_units(bottom_interface_pitch_mm);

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
                let plan_z_units = slicer_ir::mm_to_units(z);
                let off_grid = entry.anchor_z.abs_diff(plan_z_units)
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
                let regularized = slicer_core::support_regularize::regularize_entry_roles(
                    &entry.roles,
                    interface_flow_spacing_mm,
                    top_interface_pitch_mm,
                    bottom_interface_pitch_mm,
                    self.smooth_supports,
                );
                let rendered: Vec<(slicer_ir::SupportPlanRole, Vec<ExPolygon>)> = regularized
                    .unwrap_or_else(|| {
                        entry
                            .roles
                            .iter()
                            .map(|r| (r.role, r.regions.clone()))
                            .collect()
                    });
                let is_top_contact_layer = entry
                    .capabilities
                    .iter()
                    .any(|capability| capability == "support-top-contact");
                for (role, regions) in rendered.iter() {
                    let role = *role;
                    // Interface-only holder: body and raft roles belong to
                    // other writers (AC-N3).
                    if !matches!(
                        role,
                        slicer_ir::SupportPlanRole::TopInterface
                            | slicer_ir::SupportPlanRole::BaseInterface
                            | slicer_ir::SupportPlanRole::BottomInterface
                    ) {
                        continue;
                    }
                    let spacing = match role {
                        slicer_ir::SupportPlanRole::TopInterface
                        | slicer_ir::SupportPlanRole::BaseInterface => top_interface_line_spacing,
                        slicer_ir::SupportPlanRole::BottomInterface => {
                            bottom_interface_line_spacing
                        }
                        _ => unreachable!("non-interface role filtered above"),
                    };
                    let path_role = match role {
                        slicer_ir::SupportPlanRole::TopInterface
                        | slicer_ir::SupportPlanRole::BottomInterface => {
                            ExtrusionRole::SupportInterface
                        }
                        slicer_ir::SupportPlanRole::BaseInterface => {
                            ExtrusionRole::SupportBaseInterface
                        }
                        _ => unreachable!("non-interface role filtered above"),
                    };
                    // Canonical `LoopInterfaceProcessor::generate` at
                    // `n_contact_loops = 1`: only the top contact layer gets
                    // loops, and the interface scan fill is trimmed by the loop
                    // band. Off-grid anchored entries keep the plain fill.
                    let loop_residual: Option<Vec<ExPolygon>> = if role
                        == slicer_ir::SupportPlanRole::TopInterface
                        && self.interface_loop_pattern
                        && !off_grid
                        && is_top_contact_layer
                    {
                        let contact = slicer_core::support_loops::contact_loops(
                            regions,
                            interface_width_mm,
                            SUPPORT_MATERIAL_MARGIN_MM,
                        );
                        for loop_points in &contact.loops {
                            let path = ExtrusionPath3D {
                                points: loop_points
                                    .iter()
                                    .map(|point| Point3WithWidth {
                                        x: slicer_ir::units_to_mm(point.x),
                                        y: slicer_ir::units_to_mm(point.y),
                                        z: print_z_mm,
                                        width: interface_width_mm,
                                        flow_factor: 1.0,
                                        overhang_quartile: None,
                                        dist_to_top_mm: 0.0,
                                        overhang_distance_mm: None,
                                    })
                                    .collect(),
                                role: ExtrusionRole::SupportInterface,
                                speed_factor: 1.0,
                                tool_index: None,
                                order_lock: None,
                            };
                            let _ = output.push_interface_path(path, true);
                        }
                        Some(contact.residual)
                    } else {
                        None
                    };
                    let fill_regions = loop_residual.as_deref().unwrap_or(regions);
                    for expoly in fill_regions.iter() {
                        for &(cos_a, sin_a) in &families {
                            let paths = self.fill_expolygon(
                                expoly,
                                spacing,
                                cos_a,
                                sin_a,
                                print_z_mm,
                                1.0,
                                interface_width_mm,
                            );
                            if off_grid {
                                for mut path in paths {
                                    path.role = path_role.clone();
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
                                                z: slicer_ir::units_to_mm(entry.anchor_z),
                                                ..*point
                                            })
                                            .collect(),
                                        role: path.role.clone(),
                                    });
                                }
                                continue;
                            }
                            for mut path in paths {
                                match role {
                                    slicer_ir::SupportPlanRole::TopInterface => {
                                        path.role = ExtrusionRole::SupportInterface;
                                        let _ = output.push_interface_path(path, true);
                                    }
                                    slicer_ir::SupportPlanRole::BaseInterface => {
                                        path.role = ExtrusionRole::SupportBaseInterface;
                                        let _ = output.push_base_interface_path(path, true);
                                    }
                                    slicer_ir::SupportPlanRole::BottomInterface => {
                                        path.role = ExtrusionRole::SupportInterface;
                                        let _ = output.push_interface_path(path, false);
                                    }
                                    _ => {}
                                }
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

impl TraditionalSupportInterfaceGrid {
    /// Return `(interface width, interface flow spacing, body pitch, top pitch, bottom pitch)`
    /// from the shared canonical support-flow derivation.
    fn pitches_mm(&self, layer_height_mm: f32) -> Result<(f32, f32, f32, f32, f32), ModuleError> {
        let slicer_core::support_regularize::SupportPitches {
            interface_width_mm,
            interface_flow_spacing_mm,
            body_pitch_mm,
            top_pitch_mm,
            bottom_pitch_mm,
        } = slicer_core::support_fill::support_pitches(
            self.line_width,
            self.interface_flow_percent,
            self.base_pattern_spacing_mm,
            self.top_interface_spacing_mm,
            self.bottom_interface_spacing_mm,
            layer_height_mm,
        )
        .map_err(|error| ModuleError::non_fatal(333, error.to_string()))?;
        Ok((
            interface_width_mm,
            interface_flow_spacing_mm,
            body_pitch_mm,
            top_pitch_mm,
            bottom_pitch_mm,
        ))
    }

    /// Generate one line family for a single ExPolygon via the shared
    /// `slicer_core::support_fill::fill_rectilinear` kernel.
    #[allow(clippy::too_many_arguments)]
    fn fill_expolygon(
        &self,
        expoly: &ExPolygon,
        line_spacing: i64,
        cos_a: f64,
        sin_a: f64,
        z: f32,
        speed_factor: f32,
        path_width: f32,
    ) -> Vec<ExtrusionPath3D> {
        slicer_core::support_fill::fill_rectilinear(
            expoly,
            line_spacing,
            cos_a,
            sin_a,
            z,
            speed_factor,
            true,
            path_width,
        )
    }
}
