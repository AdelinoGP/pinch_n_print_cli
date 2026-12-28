//! Conical overhang slice-transform module (`com.core.conical-overhang`).
//!
//! Implements `PrepassModule::run_slice_transform` for the
//! `PrePass::SliceTransform` stage. Reads each region's object-scoped config
//! through `SlicePostProcessView::region_config` and delegates the geometry to
//! the pure kernel `slicer_core::algos::conical_overhang::apply_conical_overhang`
//! (canonical `PrintObject::apply_conical_overhang`, `PrintObjectSlice.cpp`).

#![warn(missing_docs)]
#![warn(unused_imports)]

use std::collections::BTreeMap;

use slicer_core::algos::conical_overhang::{
    apply_conical_overhang, ConicalOverhangLayer, ConicalOverhangParams, ConicalOverhangRegion,
};
use slicer_ir::ConfigView;
use slicer_sdk::error::ModuleError;
use slicer_sdk::prepass_builders::SlicePostProcessOutput;
use slicer_sdk::prepass_types::{LayerPlanView, MeshObjectView, SlicePostProcessView};
use slicer_sdk::slicer_module;
use slicer_sdk::traits::PrepassModule;

/// Manifest key: per-object enable gate.
pub const MAKE_OVERHANG_PRINTABLE: &str = "make_overhang_printable";
/// Manifest key: maximum conical overhang angle in degrees.
pub const MAKE_OVERHANG_PRINTABLE_ANGLE: &str = "make_overhang_printable_angle";
/// Manifest key: covered-hole area guard in square millimetres.
pub const MAKE_OVERHANG_PRINTABLE_HOLE_SIZE: &str = "make_overhang_printable_hole_size";

/// Conical overhang slice-transform module.
pub struct ConicalOverhangModule;

type ObjectLayers = BTreeMap<u32, Vec<ConicalOverhangRegion>>;

#[slicer_module]
impl PrepassModule for ConicalOverhangModule {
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
        // Per-object params resolved from the object-scoped region config.
        // `ConfigScope::Object` with narrower scopes denied keeps every region
        // of one object on the same object-level values.
        let mut object_params: BTreeMap<String, (f64, f64)> = BTreeMap::new();
        let mut by_object: BTreeMap<String, ObjectLayers> = BTreeMap::new();

        for region in &regions.regions {
            let Some(region_config) = regions.region_config(&region.key) else {
                continue;
            };
            let enabled = region_config
                .require_bool(MAKE_OVERHANG_PRINTABLE)
                .map_err(|error| {
                    ModuleError::fatal(
                        1,
                        format!(
                            "conical-overhang: region '{}'/'{}': {error}",
                            region.key.object_id, region.key.region_id
                        ),
                    )
                })?;
            let angle_deg = region_config
                .require_float(MAKE_OVERHANG_PRINTABLE_ANGLE)
                .map_err(|error| {
                    ModuleError::fatal(
                        2,
                        format!(
                            "conical-overhang: region '{}'/'{}': {error}",
                            region.key.object_id, region.key.region_id
                        ),
                    )
                })?;
            let hole_size_mm2 = region_config
                .require_float(MAKE_OVERHANG_PRINTABLE_HOLE_SIZE)
                .map_err(|error| {
                    ModuleError::fatal(
                        3,
                        format!(
                            "conical-overhang: region '{}'/'{}': {error}",
                            region.key.object_id, region.key.region_id
                        ),
                    )
                })?;
            object_params
                .entry(region.key.object_id.clone())
                .or_insert((angle_deg, hole_size_mm2));
            by_object
                .entry(region.key.object_id.clone())
                .or_default()
                .entry(region.key.global_layer_index)
                .or_default()
                .push(ConicalOverhangRegion {
                    key: region.key.clone(),
                    polygons: region.polygons.clone(),
                    enabled,
                });
        }

        let layer_heights: BTreeMap<u32, f32> = layer_plan
            .layers
            .iter()
            .map(|entry| (entry.global_layer_index, entry.effective_layer_height))
            .collect();

        for (object_id, layers_by_index) in by_object {
            let Some(&(angle_deg, hole_size_mm2)) = object_params.get(&object_id) else {
                continue;
            };
            let layers: Vec<ConicalOverhangLayer> = layers_by_index
                .into_iter()
                .map(|(global_layer_index, regions)| ConicalOverhangLayer {
                    global_layer_index,
                    regions,
                })
                .collect();
            if layers.len() < 2 {
                continue;
            }
            // Canonical reads the object's `layer_height` config; the slice
            // contract carries it per layer in the layer plan. Use the
            // top-most layer's effective height as the object's regular layer
            // height (uniform prints match exactly; variable-layer-height
            // divergence is tracked in the packet closure record).
            let top_layer_index = layers
                .last()
                .map(|layer| layer.global_layer_index)
                .unwrap_or_default();
            let layer_height_mm = layer_heights
                .get(&top_layer_index)
                .or_else(|| {
                    layers
                        .iter()
                        .find_map(|layer| layer_heights.get(&layer.global_layer_index))
                })
                .copied()
                .unwrap_or(0.0);
            if !layer_height_mm.is_finite() || layer_height_mm <= 0.0 {
                continue;
            }
            let params = ConicalOverhangParams {
                angle_deg,
                layer_height_mm,
                hole_size_mm2,
            };
            for update in apply_conical_overhang(&layers, &params) {
                output
                    .set_polygons(update.key, update.polygons)
                    .map_err(|error| ModuleError::fatal(4, error))?;
            }
        }

        Ok(())
    }
}
