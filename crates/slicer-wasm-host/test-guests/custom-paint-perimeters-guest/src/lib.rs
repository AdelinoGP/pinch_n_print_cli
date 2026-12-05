//! Test guest: emits perimeter output carrying a `PaintValue` in the place
//! chosen by the `custom_paint_case` config key (`control` | `wall_origin` |
//! `infill_areas_origin` | `seam_candidate_origin` | `rotated_origin` |
//! `wall_flag` | `rotated_wall_flag` | `resolved_seam_origin` |
//! `resolved_seam_control` | `rotated_only`). A case suffixed `+error` also returns a code-77
//! module error.

use std::collections::HashMap;

use slicer_ir::{
    ConfigView, ExPolygon, ExtrusionPath3D, ExtrusionRole, LoopType, PaintValue, Point2, Point3,
    Point3WithWidth, Polygon, WallBoundaryType, WallFeatureFlags, WallLoop, WidthProfile,
};
use slicer_sdk::builders::PerimeterOutputBuilder;
use slicer_sdk::error::ModuleError;
use slicer_sdk::slicer_module;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;

pub struct CustomPaintPerimetersGuest;

/// The chain the `control` case emits: one value of every representable kind.
fn control_chain() -> Vec<(String, PaintValue)> {
    vec![
        ("density".to_string(), PaintValue::Scalar(0.5)),
        ("fuzzy_skin".to_string(), PaintValue::Flag(true)),
        ("material".to_string(), PaintValue::ToolIndex(2)),
    ]
}

/// A chain holding the one value the WIT `paint-value` variant cannot carry.
fn custom_chain() -> Vec<(String, PaintValue)> {
    vec![("material".to_string(), PaintValue::Custom("x".to_string()))]
}

/// The requested case, and whether the module also fails: a case ending in
/// `+error` emits that case's output and then returns the module's own error.
fn case(config: &ConfigView) -> (&str, bool) {
    let case = config.get_string("custom_paint_case").unwrap_or("control");
    match case.strip_suffix("+error") {
        Some(case) => (case, true),
        None => (case, false),
    }
}

fn finish(then_error: bool) -> Result<(), ModuleError> {
    if then_error {
        return Err(ModuleError::fatal(77, "custom-paint guest failure"));
    }
    Ok(())
}

fn unknown_case(case: &str) -> ModuleError {
    ModuleError::fatal(1, format!("unknown custom_paint_case: {case}"))
}

fn wall(z: f32, custom: HashMap<String, PaintValue>) -> WallLoop {
    let point = |x: f32, y: f32| Point3WithWidth {
        x,
        y,
        z,
        width: 0.4,
        flow_factor: 1.0,
        ..Default::default()
    };
    let flags = WallFeatureFlags {
        custom,
        ..Default::default()
    };
    // exhaustive: WallLoop has no Default
    WallLoop {
        perimeter_index: 0,
        loop_type: LoopType::Outer,
        path: ExtrusionPath3D {
            points: vec![point(0.0, 0.0), point(1.0, 0.0)],
            role: ExtrusionRole::OuterWall,
            speed_factor: 1.0,
            tool_index: None,
            order_lock: None,
        },
        width_profile: WidthProfile {
            widths: vec![0.4, 0.4],
        },
        feature_flags: vec![flags.clone(), flags],
        boundary_type: WallBoundaryType::ExteriorSurface,
    }
}

fn control_flags() -> HashMap<String, PaintValue> {
    control_chain().into_iter().collect()
}

fn custom_flags() -> HashMap<String, PaintValue> {
    custom_chain().into_iter().collect()
}

fn square() -> Vec<ExPolygon> {
    vec![ExPolygon {
        contour: Polygon {
            points: vec![
                Point2 { x: 0, y: 0 },
                Point2 { x: 100, y: 0 },
                Point2 { x: 100, y: 100 },
                Point2 { x: 0, y: 100 },
            ],
        },
        holes: Vec::new(),
    }]
}

#[slicer_module]
impl LayerModule for CustomPaintPerimetersGuest {
    fn from_config(_config: &ConfigView) -> Result<Self, ModuleError> {
        Ok(Self)
    }

    fn run_perimeters(
        &self,
        _layer_index: u32,
        regions: &[SliceRegionView],
        _paint: &PaintRegionLayerView,
        output: &mut PerimeterOutputBuilder,
        config: &ConfigView,
    ) -> Result<(), ModuleError> {
        let region = regions
            .first()
            .ok_or_else(|| ModuleError::fatal(1, "no region"))?;
        let (object_id, region_id, z) = (region.object_id(), *region.region_id(), region.z());
        let fail = |e: String| ModuleError::fatal(2, e);
        let seam = Point3 { x: 0.0, y: 0.0, z };
        let rotated_at = Point3WithWidth {
            z,
            width: 0.4,
            flow_factor: 1.0,
            ..Default::default()
        };
        let (case, then_error) = case(config);
        match case {
            "control" => {
                output.begin_region(object_id, region_id, &control_chain());
                output
                    .push_wall_loop(wall(z, control_flags()))
                    .map_err(fail)?;
                output.set_infill_areas(square()).map_err(fail)?;
            }
            "wall_origin" => {
                output.begin_region(object_id, region_id, &custom_chain());
                output
                    .push_wall_loop(wall(z, HashMap::new()))
                    .map_err(fail)?;
            }
            "infill_areas_origin" => {
                output.begin_region(object_id, region_id, &custom_chain());
                output.set_infill_areas(square()).map_err(fail)?;
            }
            "seam_candidate_origin" => {
                output.begin_region(object_id, region_id, &custom_chain());
                output.push_seam_candidate(seam, 1.0).map_err(fail)?;
            }
            "rotated_origin" => {
                output.begin_region(object_id, region_id, &custom_chain());
                output
                    .push_reordered_wall_loop(rotated_at, 0, wall(z, HashMap::new()))
                    .map_err(fail)?;
            }
            "wall_flag" => {
                output.begin_region(object_id, region_id, &control_chain());
                output
                    .push_wall_loop(wall(z, custom_flags()))
                    .map_err(fail)?;
            }
            "rotated_wall_flag" => {
                output.begin_region(object_id, region_id, &control_chain());
                output
                    .push_reordered_wall_loop(rotated_at, 0, wall(z, custom_flags()))
                    .map_err(fail)?;
            }
            "resolved_seam_control" => {
                // A representable chain: the resolved seam must reach the
                // committed perimeter on both legs, not only natively.
                output.begin_region(object_id, region_id, &control_chain());
                output
                    .push_wall_loop(wall(z, control_flags()))
                    .map_err(fail)?;
                let at = Point3WithWidth {
                    x: 1.0,
                    y: 0.0,
                    ..rotated_at
                };
                output.set_resolved_seam(at, 0).map_err(fail)?;
            }
            "rotated_only" => {
                // Only a reordered wall loop: still perimeter output on both
                // legs, never an empty commit.
                output.begin_region(object_id, region_id, &control_chain());
                output
                    .push_reordered_wall_loop(rotated_at, 0, wall(z, control_flags()))
                    .map_err(fail)?;
            }
            "resolved_seam_origin" => {
                output.begin_region(object_id, region_id, &custom_chain());
                output.set_resolved_seam(rotated_at, 0).map_err(fail)?;
            }
            other => return Err(unknown_case(other)),
        }
        finish(then_error)
    }
}
