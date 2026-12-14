//! Test guest for `PrePass::SliceTransform` (packet 60, AC-2 fixture).
//!
//! For every region on the target layer (config `slice_guest_target_layer`,
//! default 0) it records the polygons it read as that region's
//! un-compensated footprint, then replaces the region's polygons with a known
//! 10 mm square at the origin. It logs how many regions the view held.

use slicer_ir::{ConfigView, ExPolygon, Point2, Polygon};
use slicer_sdk::error::ModuleError;
use slicer_sdk::host::{self, LogLevel};
use slicer_sdk::prepass_builders::SlicePostProcessOutput;
use slicer_sdk::prepass_types::{LayerPlanView, MeshObjectView, SlicePostProcessView};
use slicer_sdk::slicer_module;
use slicer_sdk::traits::PrepassModule;

pub struct DispatchPrepassSliceTransformGuest;

/// Side length of the replacement square, in millimetres.
pub const SQUARE_MM: f32 = 10.0;

/// The known replacement geometry: a counter-clockwise square at the origin.
pub fn known_square() -> Vec<ExPolygon> {
    let s = SQUARE_MM;
    vec![ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(0.0, 0.0),
                Point2::from_mm(s, 0.0),
                Point2::from_mm(s, s),
                Point2::from_mm(0.0, s),
            ],
        },
        holes: Vec::new(),
    }]
}

#[slicer_module]
impl PrepassModule for DispatchPrepassSliceTransformGuest {
    fn from_config(_config: &ConfigView) -> Result<Self, ModuleError> {
        Ok(Self)
    }

    fn run_slice_transform(
        &self,
        _objects: &[MeshObjectView],
        _layer_plan: &LayerPlanView,
        output: &mut SlicePostProcessOutput,
        config: &ConfigView,
        regions: &SlicePostProcessView,
    ) -> Result<(), ModuleError> {
        let target = config.get_int("slice_guest_target_layer").unwrap_or(0);
        host::log(
            LogLevel::Info,
            &format!("slice-transform read {} regions", regions.regions.len()),
        );
        for region in regions
            .regions
            .iter()
            .filter(|region| i64::from(region.key.global_layer_index) == target)
        {
            output
                .set_uncompensated_polygons(region.key.clone(), region.polygons.clone())
                .map_err(|e| ModuleError::fatal(2, e))?;
            output
                .set_polygons(region.key.clone(), known_square())
                .map_err(|e| ModuleError::fatal(2, e))?;
        }
        Ok(())
    }
}
