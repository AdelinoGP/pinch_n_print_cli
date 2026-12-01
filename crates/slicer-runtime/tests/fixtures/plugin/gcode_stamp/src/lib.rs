//! Acceptance fixture Wasm plugin for UpstreamSyncMap ticket 11 (P3.3).
//!
//! Claims `PostPass::GCodePostProcess`: inserts `; PLUGIN-STAMP` immediately after
//! the first `;LAYER_CHANGE` command, and exports `slicer:plugin-pages/pages.page-data`
//! for the `"status"` page.

wit_bindgen::generate!({
    path: "../../../../../slicer-schema/wit",
    world: "slicer:root/gcode-postprocess-plugin",
    generate_all,
});

use exports::slicer::plugin_pages::pages::Guest as PagesGuest;
use exports::slicer::postpass_gcode_postprocess::gcode_postprocess::Guest as PostprocessGuest;
use slicer::common::module_errors::ModuleError;
use slicer::config::config_types::ConfigView;
use slicer::postpass_gcode_postprocess::gcode_postprocess_types::{
    GcodeCommand, GcodeOutputBuilder,
};

struct GcodeStampPlugin;

fn map_builder_err(e: String) -> ModuleError {
    ModuleError {
        code: 1,
        message: e,
        fatal: true,
    }
}

impl PostprocessGuest for GcodeStampPlugin {
    fn run(
        commands: Vec<GcodeCommand>,
        output: GcodeOutputBuilder,
        _config: ConfigView,
    ) -> Result<(), ModuleError> {
        let mut stamped = false;
        for cmd in commands {
            let is_layer_change = match &cmd {
                GcodeCommand::Raw(text) => text == ";LAYER_CHANGE",
                GcodeCommand::Comment(text) => text == "LAYER_CHANGE" || text == ";LAYER_CHANGE",
                _ => false,
            };
            match cmd {
                GcodeCommand::Move(m) => output.push_move(&m).map_err(map_builder_err)?,
                GcodeCommand::Retract(r) => output
                    .push_retract(r.length, r.speed, r.mode)
                    .map_err(map_builder_err)?,
                GcodeCommand::Unretract(r) => output
                    .push_unretract(r.length, r.speed, r.mode)
                    .map_err(map_builder_err)?,
                GcodeCommand::FanSpeed(f) => {
                    output.push_fan_speed(f.value).map_err(map_builder_err)?
                }
                GcodeCommand::Temperature(t) => output
                    .push_temperature(t.tool, t.celsius, t.wait)
                    .map_err(map_builder_err)?,
                GcodeCommand::ToolChange(tc) => output
                    .push_tool_change(tc.after_entity_index, tc.from_tool, tc.to_tool)
                    .map_err(map_builder_err)?,
                GcodeCommand::Comment(c) => output.push_comment(&c).map_err(map_builder_err)?,
                GcodeCommand::Raw(r) => output.push_raw(&r).map_err(map_builder_err)?,
            }
            if is_layer_change && !stamped {
                output.push_raw("; PLUGIN-STAMP").map_err(map_builder_err)?;
                stamped = true;
            }
        }
        Ok(())
    }
}

impl PagesGuest for GcodeStampPlugin {
    fn page_data(page_id: String, _request: String) -> Result<String, String> {
        match page_id.as_str() {
            "status" => Ok(r#"{"stamp_count":1,"stage":"PostPass::GCodePostProcess"}"#.to_string()),
            other => Err(format!("unknown page '{other}'")),
        }
    }
}

export!(GcodeStampPlugin);
