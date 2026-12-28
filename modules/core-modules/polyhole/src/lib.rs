//! Hole-to-polyhole slice-transform module (`com.core.polyhole`).
//!
//! Implements `PrepassModule::run_slice_transform` for the
//! `PrePass::SliceTransform` stage. Reads each region's object-scoped config
//! through `SlicePostProcessView::region_config` and delegates the geometry to
//! the pure kernel `slicer_core::algos::polyhole::transform_holes_to_polyholes`
//! (canonical `PrintObject::_transform_hole_to_polyholes`, `PrintObject.cpp`).

#![warn(missing_docs)]
#![warn(unused_imports)]

use std::collections::BTreeMap;

use slicer_core::algos::polyhole::{
    transform_holes_to_polyholes, PolyholeLayer, PolyholeParams, PolyholeRegion, PolyholeThreshold,
    DEFAULT_NOZZLE_DIAMETER_MM,
};
use slicer_ir::{ConfigValue, ConfigView};
use slicer_sdk::error::ModuleError;
use slicer_sdk::prepass_builders::SlicePostProcessOutput;
use slicer_sdk::prepass_types::{LayerPlanView, MeshObjectView, SlicePostProcessView};
use slicer_sdk::slicer_module;
use slicer_sdk::traits::PrepassModule;

/// Manifest key: per-object enable gate.
pub const HOLE_TO_POLYHOLE: &str = "hole_to_polyhole";
/// Manifest key: circularity tolerance (`float_or_percent`).
pub const HOLE_TO_POLYHOLE_THRESHOLD: &str = "hole_to_polyhole_threshold";
/// Manifest key: five-rotation interleave toggle.
pub const HOLE_TO_POLYHOLE_TWISTED: &str = "hole_to_polyhole_twisted";
/// Manifest key: upper edge-count cap.
pub const HOLE_TO_POLYHOLE_MAX_EDGES: &str = "hole_to_polyhole_max_edges";
/// Supporting host key: nozzle diameter in millimetres.
pub const NOZZLE_DIAMETER: &str = "nozzle_diameter";

/// Hole-to-polyhole slice-transform module.
pub struct PolyholeModule;

type ObjectLayers = BTreeMap<u32, PolyholeLayer>;

fn threshold_from_config(config: &ConfigView) -> Result<PolyholeThreshold, String> {
    match config.get(HOLE_TO_POLYHOLE_THRESHOLD) {
        Some(ConfigValue::FloatOrPercent { value, is_percent }) => Ok(PolyholeThreshold {
            value: *value,
            is_percent: *is_percent,
        }),
        Some(ConfigValue::Float(value)) => Ok(PolyholeThreshold {
            value: *value,
            is_percent: false,
        }),
        Some(ConfigValue::Int(value)) => Ok(PolyholeThreshold {
            value: *value as f64,
            is_percent: false,
        }),
        Some(ConfigValue::Percent(value)) => Ok(PolyholeThreshold {
            value: *value,
            is_percent: true,
        }),
        Some(ConfigValue::String(text)) => {
            let trimmed = text.trim();
            if let Some(magnitude) = trimmed.strip_suffix('%') {
                magnitude
                    .trim()
                    .parse::<f64>()
                    .map(|value| PolyholeThreshold {
                        value,
                        is_percent: true,
                    })
                    .map_err(|_| {
                        format!(
                            "'{HOLE_TO_POLYHOLE_THRESHOLD}' has malformed percent value {text:?}"
                        )
                    })
            } else {
                trimmed
                    .parse::<f64>()
                    .map(|value| PolyholeThreshold {
                        value,
                        is_percent: false,
                    })
                    .map_err(|_| {
                        format!(
                            "'{HOLE_TO_POLYHOLE_THRESHOLD}' has malformed numeric value {text:?}"
                        )
                    })
            }
        }
        Some(other) => Err(format!(
            "'{HOLE_TO_POLYHOLE_THRESHOLD}' has unsupported value {other:?}"
        )),
        None => Err(format!(
            "missing required key '{HOLE_TO_POLYHOLE_THRESHOLD}'"
        )),
    }
}

#[slicer_module]
impl PrepassModule for PolyholeModule {
    fn from_config(_config: &ConfigView) -> Result<Self, ModuleError> {
        Ok(Self)
    }

    fn run_slice_transform(
        &self,
        _objects: &[MeshObjectView],
        layer_plan: &LayerPlanView,
        output: &mut SlicePostProcessOutput,
        _config: &ConfigView,
        regions: &SlicePostProcessView,
    ) -> Result<(), ModuleError> {
        let layer_heights: BTreeMap<u32, f32> = layer_plan
            .layers
            .iter()
            .map(|entry| (entry.global_layer_index, entry.effective_layer_height))
            .collect();
        let mut by_object: BTreeMap<String, ObjectLayers> = BTreeMap::new();

        for region in &regions.regions {
            let Some(region_config) = regions.region_config(&region.key) else {
                continue;
            };
            let region_label = format!("'{}'/'{}'", region.key.object_id, region.key.region_id);
            let enabled = region_config
                .require_bool(HOLE_TO_POLYHOLE)
                .map_err(|error| {
                    ModuleError::fatal(1, format!("polyhole: region {region_label}: {error}"))
                })?;
            let threshold = threshold_from_config(region_config).map_err(|error| {
                ModuleError::fatal(2, format!("polyhole: region {region_label}: {error}"))
            })?;
            let twisted = region_config
                .require_bool(HOLE_TO_POLYHOLE_TWISTED)
                .map_err(|error| {
                    ModuleError::fatal(3, format!("polyhole: region {region_label}: {error}"))
                })?;
            let max_edges = region_config
                .require_int(HOLE_TO_POLYHOLE_MAX_EDGES)
                .map_err(|error| {
                    ModuleError::fatal(4, format!("polyhole: region {region_label}: {error}"))
                })?;
            let nozzle_diameter_mm = region_config
                .get_float(NOZZLE_DIAMETER)
                .unwrap_or(DEFAULT_NOZZLE_DIAMETER_MM);
            let params = PolyholeParams {
                enabled,
                threshold,
                twisted,
                max_edges,
                nozzle_diameter_mm,
                // Single-extruder fallback for `outer_wall_filament_id`.
                filament_id: 0,
            };
            let layer_height = layer_heights
                .get(&region.key.global_layer_index)
                .copied()
                .unwrap_or(0.0);
            let layer_entry = by_object
                .entry(region.key.object_id.clone())
                .or_default()
                .entry(region.key.global_layer_index)
                .or_insert_with(|| PolyholeLayer {
                    global_layer_index: region.key.global_layer_index,
                    print_z_mm: f64::from(region.z),
                    height_mm: f64::from(layer_height),
                    regions: Vec::new(),
                });
            layer_entry.regions.push(PolyholeRegion {
                key: region.key.clone(),
                polygons: region.polygons.clone(),
                uncompensated_polygons: region.uncompensated_polygons.clone(),
                params,
            });
        }

        for layers_by_index in by_object.into_values() {
            let layers: Vec<PolyholeLayer> = layers_by_index.into_values().collect();
            for update in transform_holes_to_polyholes(&layers) {
                output
                    .set_polygons(update.key.clone(), update.polygons)
                    .map_err(|error| ModuleError::fatal(5, error))?;
                if let Some(uncompensated) = update.uncompensated_polygons {
                    output
                        .set_uncompensated_polygons(update.key, uncompensated)
                        .map_err(|error| ModuleError::fatal(6, error))?;
                }
            }
        }

        Ok(())
    }
}
