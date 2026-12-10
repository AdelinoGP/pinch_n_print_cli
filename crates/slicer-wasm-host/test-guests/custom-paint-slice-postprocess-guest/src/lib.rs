//! Test guest: emits slice-postprocess updates whose `RegionKey.variant_chain`
//! or segment-annotation values are chosen by the `custom_paint_case` config
//! key (`control` | `polygons` | `path_z` | `annotation_key` |
//! `annotation_value`). A case suffixed `+error` also returns a code-77
//! module error.

use std::collections::HashMap;

use slicer_ir::{ConfigView, ExPolygon, PaintSemantic, PaintValue, Point2, Polygon, RegionKey};
use slicer_sdk::builders::SlicePostprocessBuilder;
use slicer_sdk::error::ModuleError;
use slicer_sdk::slicer_module;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;

pub struct CustomPaintSlicePostprocessGuest;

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

fn key(layer_index: u32, variant_chain: Vec<(String, PaintValue)>) -> RegionKey {
    RegionKey {
        global_layer_index: layer_index,
        object_id: "obj".to_string(),
        region_id: 7,
        variant_chain,
    }
}

/// One annotation per triangle vertex under a module-defined semantic. The
/// middle value is replaced by `PaintValue::Custom` when `custom_value`.
fn annotations(custom_value: bool) -> HashMap<PaintSemantic, Vec<Vec<Option<PaintValue>>>> {
    let middle = if custom_value {
        PaintValue::Custom("x".to_string())
    } else {
        PaintValue::ToolIndex(2)
    };
    HashMap::from([(
        PaintSemantic::Custom("probe".to_string()),
        vec![vec![Some(PaintValue::Flag(true)), Some(middle), None]],
    )])
}

fn triangle() -> Vec<ExPolygon> {
    vec![ExPolygon {
        contour: Polygon {
            points: vec![
                Point2 { x: 0, y: 0 },
                Point2 { x: 100, y: 0 },
                Point2 { x: 0, y: 100 },
            ],
        },
        holes: Vec::new(),
    }]
}

#[slicer_module]
impl LayerModule for CustomPaintSlicePostprocessGuest {
    fn from_config(_config: &ConfigView) -> Result<Self, ModuleError> {
        Ok(Self)
    }

    fn run_slice_postprocess(
        &self,
        layer_index: u32,
        _regions: &[SliceRegionView],
        _paint: &PaintRegionLayerView,
        output: &mut SlicePostprocessBuilder,
        config: &ConfigView,
    ) -> Result<(), ModuleError> {
        let (case, then_error) = case(config);
        let (polygon_chain, path_z_chain, annotation) = match case {
            "control" => (
                Some(control_chain()),
                Some(control_chain()),
                Some((control_chain(), false)),
            ),
            "polygons" => (Some(custom_chain()), None, None),
            "path_z" => (None, Some(custom_chain()), None),
            "annotation_key" => (None, None, Some((custom_chain(), false))),
            "annotation_value" => (None, None, Some((control_chain(), true))),
            other => return Err(unknown_case(other)),
        };
        if let Some(chain) = polygon_chain {
            output
                .set_polygons(key(layer_index, chain), triangle())
                .map_err(|e| ModuleError::fatal(2, e))?;
        }
        if let Some(chain) = path_z_chain {
            output
                .set_path_z(key(layer_index, chain), 0, 0, 0.2)
                .map_err(|e| ModuleError::fatal(3, e))?;
        }
        if let Some((chain, custom_value)) = annotation {
            output
                .set_segment_annotations(key(layer_index, chain), annotations(custom_value))
                .map_err(|e| ModuleError::fatal(4, e))?;
        }
        finish(then_error)
    }
}
