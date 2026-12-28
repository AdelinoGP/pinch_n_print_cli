//! Coupled XY size + elephant-foot compensation module
//! (`com.core.slice-compensation`).
//!
//! Implements `PrepassModule::run_slice_transform` for the
//! `PrePass::SliceTransform` stage. Reads each region's object-scoped
//! compensation keys through `SlicePostProcessView::region_config` and
//! delegates the coupled per-layer geometry pass to the pure kernel
//! `slicer_core::algos::xy_size_compensation::apply_slice_compensation`
//! (canonical `PrintObject::slice_volumes` / `_shrink_contour_holes`,
//! `PrintObjectSlice.cpp`; elephant-foot kernel from
//! `ElephantFootCompensation.cpp`).

#![warn(missing_docs)]
#![warn(unused_imports)]

use std::collections::{BTreeMap, HashMap};

use slicer_core::algos::xy_size_compensation::{
    apply_slice_compensation, SliceCompensationLayer, SliceCompensationParams,
    SliceCompensationRegion,
};
use slicer_core::flow::{line_width_to_spacing, resolve_role_width, RoleWidthContext};
use slicer_ir::region_id::MODIFIER_FOOTPRINT_REGION_ID;
use slicer_ir::{ConfigView, ExtrusionRole};
use slicer_sdk::error::ModuleError;
use slicer_sdk::prepass_builders::SlicePostProcessOutput;
use slicer_sdk::prepass_types::{LayerPlanView, MeshObjectView, SlicePostProcessView};
use slicer_sdk::slicer_module;
use slicer_sdk::traits::PrepassModule;

/// Manifest key: elephant-foot compensation in millimetres.
pub const ELEFANT_FOOT_COMPENSATION: &str = "elefant_foot_compensation";
/// Manifest key: number of tapered elephant-foot layers.
pub const ELEFANT_FOOT_COMPENSATION_LAYERS: &str = "elefant_foot_compensation_layers";
/// Manifest key: XY outer-contour delta in millimetres.
pub const XY_CONTOUR_COMPENSATION: &str = "xy_contour_compensation";
/// Manifest key: XY hole-aperture delta in millimetres.
pub const XY_HOLE_COMPENSATION: &str = "xy_hole_compensation";

const SUPPORT_RAFT_LAYERS: &str = "support_raft_layers";
const SLICE_CLOSING_RADIUS: &str = "slice_closing_radius";
const LAYER_HEIGHT: &str = "layer_height";
const LINE_WIDTH: &str = "line_width";
const NOZZLE_DIAMETER: &str = "nozzle_diameter";
const OUTER_WALL_LINE_WIDTH: &str = "outer_wall_line_width";
const INITIAL_LAYER_LINE_WIDTH: &str = "initial_layer_line_width";

/// Coupled XY + elephant-foot slice-compensation module.
pub struct SliceCompensationModule;

#[derive(Debug, Clone, Copy)]
struct CompensationValues {
    xy_contour: f64,
    xy_hole: f64,
    elefant_foot: f64,
    elefant_foot_layers: u32,
}

struct ObjectLayers {
    values: CompensationValues,
    layers: BTreeMap<u32, Vec<SliceCompensationRegion>>,
}

fn fatal(code: u32, context: &str, error: impl std::fmt::Display) -> ModuleError {
    ModuleError::fatal(code, format!("slice-compensation: {context}: {error}"))
}

#[slicer_module]
impl PrepassModule for SliceCompensationModule {
    fn from_config(_config: &ConfigView) -> Result<Self, ModuleError> {
        Ok(Self)
    }

    fn run_slice_transform(
        &self,
        _objects: &[MeshObjectView],
        layer_plan: &LayerPlanView,
        output: &mut SlicePostProcessOutput,
        config: &ConfigView,
        regions: &SlicePostProcessView,
    ) -> Result<(), ModuleError> {
        let mut by_object: BTreeMap<String, ObjectLayers> = BTreeMap::new();

        for region in &regions.regions {
            // The modifier-footprint staging marker is host-internal
            // bookkeeping, never printable geometry: skip it entirely.
            if region.key.region_id == MODIFIER_FOOTPRINT_REGION_ID {
                continue;
            }
            let Some(region_config) = regions.region_config(&region.key) else {
                continue;
            };
            let xy_contour = region_config
                .require_float(XY_CONTOUR_COMPENSATION)
                .map_err(|error| {
                    fatal(
                        1,
                        &format!(
                            "region '{}'/'{}' {}",
                            region.key.object_id, region.key.region_id, XY_CONTOUR_COMPENSATION
                        ),
                        error,
                    )
                })?;
            let xy_hole = region_config
                .require_float(XY_HOLE_COMPENSATION)
                .map_err(|error| {
                    fatal(
                        2,
                        &format!(
                            "region '{}'/'{}' {}",
                            region.key.object_id, region.key.region_id, XY_HOLE_COMPENSATION
                        ),
                        error,
                    )
                })?;
            let elefant_foot = region_config
                .require_float(ELEFANT_FOOT_COMPENSATION)
                .map_err(|error| {
                    fatal(
                        3,
                        &format!(
                            "region '{}'/'{}' {}",
                            region.key.object_id, region.key.region_id, ELEFANT_FOOT_COMPENSATION
                        ),
                        error,
                    )
                })?;
            let elefant_foot_layers = region_config
                .require_int(ELEFANT_FOOT_COMPENSATION_LAYERS)
                .map_err(|error| {
                    fatal(
                        4,
                        &format!(
                            "region '{}'/'{}' {}",
                            region.key.object_id,
                            region.key.region_id,
                            ELEFANT_FOOT_COMPENSATION_LAYERS
                        ),
                        error,
                    )
                })?;
            let values = CompensationValues {
                xy_contour,
                xy_hole,
                elefant_foot,
                elefant_foot_layers: u32::try_from(elefant_foot_layers.max(0)).unwrap_or(0),
            };
            let object = by_object
                .entry(region.key.object_id.clone())
                .or_insert_with(|| ObjectLayers {
                    values,
                    layers: BTreeMap::new(),
                });
            object
                .layers
                .entry(region.key.global_layer_index)
                .or_default()
                .push(SliceCompensationRegion {
                    key: region.key.clone(),
                    polygons: region.polygons.clone(),
                });
        }

        if by_object.is_empty() {
            return Ok(());
        }

        let raft_layers = config
            .get_int(SUPPORT_RAFT_LAYERS)
            .map(|value| value.max(0) as u32)
            .unwrap_or(0);
        let slice_closing_radius = config.get_float(SLICE_CLOSING_RADIUS).unwrap_or(0.049);
        let config_layer_height = config.get_float(LAYER_HEIGHT).unwrap_or(0.2) as f32;

        let legacy_line_width = config
            .get_float(LINE_WIDTH)
            .filter(|width| *width > 0.0)
            .unwrap_or(0.0) as f32;
        let nozzle_diameter = config
            .get_float(NOZZLE_DIAMETER)
            .map(|value| value as f32)
            .unwrap_or(if legacy_line_width > 0.0 {
                legacy_line_width
            } else {
                0.4
            });
        let outer_wall_line_width = config
            .get_abs_value(OUTER_WALL_LINE_WIDTH, f64::from(nozzle_diameter))
            .unwrap_or(0.0) as f32;
        let initial_layer_line_width = config
            .get_abs_value(INITIAL_LAYER_LINE_WIDTH, f64::from(nozzle_diameter))
            .unwrap_or(0.0) as f32;
        let width_context = RoleWidthContext {
            line_width: legacy_line_width,
            nozzle_diameter,
            outer_wall_line_width,
            initial_layer_line_width,
            ..RoleWidthContext::default()
        };

        let layer_heights: HashMap<u32, f32> = layer_plan
            .layers
            .iter()
            .map(|entry| (entry.global_layer_index, entry.effective_layer_height))
            .collect();

        for object in by_object.into_values() {
            let values = object.values;
            let efc_layers = values.elefant_foot_layers;
            for (layer_index, region_list) in object.layers {
                let efc_active = raft_layers == 0
                    && values.elefant_foot > 0.0
                    && efc_layers > 0
                    && layer_index < efc_layers;
                let min_contour_width_mm = if efc_active {
                    let layer_height = layer_heights
                        .get(&layer_index)
                        .copied()
                        .filter(|height| *height > 0.0)
                        .unwrap_or(config_layer_height);
                    let width_mm = resolve_role_width(
                        ExtrusionRole::OuterWall,
                        layer_index == 0,
                        false,
                        &width_context,
                    );
                    let spacing_mm = line_width_to_spacing(width_mm, layer_height)
                        .map_err(|error| fatal(5, "outer-wall flow spacing", error))?;
                    f64::from(width_mm) + f64::from(spacing_mm)
                } else {
                    // Unused when EFC is inactive; keep a positive placeholder.
                    0.757
                };

                let layer = SliceCompensationLayer {
                    global_layer_index: layer_index,
                    regions: region_list,
                };
                let params = SliceCompensationParams {
                    xy_contour_compensation: values.xy_contour,
                    xy_hole_compensation: values.xy_hole,
                    elefant_foot_compensation: values.elefant_foot,
                    elefant_foot_compensation_layers: efc_layers,
                    raft_layers,
                    min_contour_width_mm,
                    slice_closing_radius_mm: slice_closing_radius,
                };
                for update in apply_slice_compensation(&[layer], &params) {
                    if let Some(uncompensated) = update.uncompensated_polygons {
                        output
                            .set_uncompensated_polygons(update.key.clone(), uncompensated)
                            .map_err(|error| fatal(6, "set_uncompensated_polygons", error))?;
                    }
                    if let Some(polygons) = update.polygons {
                        output
                            .set_polygons(update.key, polygons)
                            .map_err(|error| fatal(7, "set_polygons", error))?;
                    }
                }
            }
        }

        Ok(())
    }
}
