//! Test guest: emits a support path whose region origin is chosen by the
//! `custom_paint_case` config key (`control` | `support` | `interface` |
//! `raft`).
//! A case suffixed `+error` also returns a code-77 module error.

use slicer_ir::{ConfigView, ExtrusionPath3D, ExtrusionRole, PaintValue, Point3WithWidth};
use slicer_sdk::builders::SupportOutputBuilder;
use slicer_sdk::error::ModuleError;
use slicer_sdk::layer_collection_builder::LayerCollectionBuilder;
use slicer_sdk::slicer_module;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;

pub struct CustomPaintSupportGuest;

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

fn path(z: f32, role: ExtrusionRole) -> ExtrusionPath3D {
    let point = |x: f32| Point3WithWidth {
        x,
        z,
        width: 0.4,
        flow_factor: 1.0,
        ..Default::default()
    };
    ExtrusionPath3D {
        points: vec![point(0.0), point(1.0)],
        role,
        speed_factor: 1.0,
        tool_index: None,
        order_lock: None,
    }
}

#[slicer_module]
impl LayerModule for CustomPaintSupportGuest {
    fn from_config(_config: &ConfigView) -> Result<Self, ModuleError> {
        Ok(Self)
    }

    fn run_support(
        &self,
        _layer_index: u32,
        regions: &[SliceRegionView],
        _paint: &PaintRegionLayerView,
        output: &mut SupportOutputBuilder,
        _collection: &mut LayerCollectionBuilder,
        config: &ConfigView,
    ) -> Result<(), ModuleError> {
        let region = regions
            .first()
            .ok_or_else(|| ModuleError::fatal(1, "no region"))?;
        let (object_id, region_id, z) = (region.object_id(), *region.region_id(), region.z());
        let (case, then_error) = case(config);
        let chain = match case {
            "control" => control_chain(),
            "support" | "interface" | "raft" => custom_chain(),
            other => return Err(unknown_case(other)),
        };
        output.begin_region(object_id, region_id, &chain);
        match case {
            "interface" => {
                output.push_interface_path(path(z, ExtrusionRole::SupportInterface), true)
            }
            "raft" => output.push_raft_path(path(z, ExtrusionRole::RaftInfill)),
            _ => output.push_support_path(path(z, ExtrusionRole::SupportMaterial)),
        }
        .map_err(|e| ModuleError::fatal(2, e))?;
        finish(then_error)
    }
}
