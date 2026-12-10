//! Test guest: emits a seam-plan entry whose `variant_chain` is chosen by the
//! `custom_paint_case` config key (`control` | `custom`).
//! A case suffixed `+error` also returns a code-77 module error.

use slicer_ir::{ConfigView, PaintValue, Point3WithWidth};
use slicer_sdk::error::ModuleError;
use slicer_sdk::prepass_builders::SeamPlanningOutput;
use slicer_sdk::prepass_types::{LayerPlanView, MeshObjectView, SeamPlanEntry, SeamPlanningView};
use slicer_sdk::slicer_module;
use slicer_sdk::traits::PrepassModule;

pub struct CustomPaintSeamGuest;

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

#[slicer_module]
impl PrepassModule for CustomPaintSeamGuest {
    fn from_config(_config: &ConfigView) -> Result<Self, ModuleError> {
        Ok(Self)
    }

    fn run_seam_planning(
        &self,
        _objects: &[MeshObjectView],
        _layer_plan: &LayerPlanView,
        output: &mut SeamPlanningOutput,
        config: &ConfigView,
        _region_input: &SeamPlanningView,
    ) -> Result<(), ModuleError> {
        let (case, then_error) = case(config);
        let variant_chain = match case {
            "control" => control_chain(),
            "custom" => custom_chain(),
            other => return Err(unknown_case(other)),
        };
        output
            .push_seam_plan(SeamPlanEntry {
                global_layer_index: 0,
                object_id: "obj".to_string(),
                region_id: "7".to_string(),
                variant_chain,
                chosen_position: Point3WithWidth::default(),
                ..Default::default()
            })
            .map_err(|e| ModuleError::fatal(2, e))?;
        finish(then_error)
    }
}
