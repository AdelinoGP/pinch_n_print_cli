//! Test guest for `PrePass::SlicePostProcess` (packet 60, AC-3 / AC-8b
//! fixture).
//!
//! For every region on the target layer (config `slice_guest_target_layer`,
//! default 0) it moves the region's polygons by +1 mm in X. With
//! `slice_guest_emit_path_z = true` it also emits one `set_path_z` call
//! (path 0, vertex 0, the region's own Z) so path-Z carriage can be observed.
//! It logs how many regions the view held.

use slicer_ir::{ConfigView, ExPolygon, Polygon};
use slicer_sdk::coords::mm_to_units;
use slicer_sdk::error::ModuleError;
use slicer_sdk::host::{self, LogLevel};
use slicer_sdk::prepass_builders::SlicePostProcessOutput;
use slicer_sdk::prepass_types::{LayerPlanView, MeshObjectView, PathZUpdate, SlicePostProcessView};
use slicer_sdk::slicer_module;
use slicer_sdk::traits::PrepassModule;

pub struct DispatchPrepassSlicePostprocessGuest;

/// X translation applied to the target layer's regions, in millimetres.
pub const SHIFT_X_MM: f32 = 1.0;

fn shift_polygon(polygon: &Polygon, dx: i64) -> Polygon {
    Polygon {
        points: polygon
            .points
            .iter()
            .map(|p| {
                let mut moved = *p;
                moved.x += dx;
                moved
            })
            .collect(),
    }
}

/// `polygons` moved by [`SHIFT_X_MM`] in X.
pub fn shifted(polygons: &[ExPolygon]) -> Vec<ExPolygon> {
    let dx = mm_to_units(SHIFT_X_MM);
    polygons
        .iter()
        .map(|ep| ExPolygon {
            contour: shift_polygon(&ep.contour, dx),
            holes: ep.holes.iter().map(|h| shift_polygon(h, dx)).collect(),
        })
        .collect()
}

#[slicer_module]
impl PrepassModule for DispatchPrepassSlicePostprocessGuest {
    fn from_config(_config: &ConfigView) -> Result<Self, ModuleError> {
        Ok(Self)
    }

    fn run_prepass_slice_postprocess(
        &self,
        _objects: &[MeshObjectView],
        _layer_plan: &LayerPlanView,
        output: &mut SlicePostProcessOutput,
        config: &ConfigView,
        regions: &SlicePostProcessView,
    ) -> Result<(), ModuleError> {
        let target = config.get_int("slice_guest_target_layer").unwrap_or(0);
        let emit_path_z = config.get_bool("slice_guest_emit_path_z").unwrap_or(false);
        host::log(
            LogLevel::Info,
            &format!("slice-postprocess read {} regions", regions.regions.len()),
        );
        for region in regions
            .regions
            .iter()
            .filter(|region| i64::from(region.key.global_layer_index) == target)
        {
            output
                .set_polygons(region.key.clone(), shifted(&region.polygons))
                .map_err(|e| ModuleError::fatal(2, e))?;
            if emit_path_z {
                output
                    .set_path_z(PathZUpdate {
                        key: region.key.clone(),
                        path_index: 0,
                        vertex_index: 0,
                        z: region.z,
                    })
                    .map_err(|e| ModuleError::fatal(2, e))?;
            }
        }
        Ok(())
    }
}
