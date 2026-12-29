//! WASM guest shim for the pressure-equalizer module.
//!
//! Targets `slicer:root/gcode-postprocess-plugin` (not the stock
//! `gcode-postprocess-module` world) so one component exports **both**
//! `slicer:postpass-gcode-postprocess/gcode-postprocess.run` and
//! `slicer:plugin-pages/pages.page-data` — the Rule 4 + ticket 159 late-merge
//! delta. The `run` export adapts the WIT command stream to the SDK command
//! type, delegates to [`pressure_equalizer::PressureEqualizer`], and drains the
//! SDK output builder back into the WIT builder; the `pages` export serves the
//! module's `"status"` page.

wit_bindgen::generate!({
    path: "../../../../crates/slicer-schema/wit",
    world: "slicer:root/gcode-postprocess-plugin",
    generate_all,
});

use exports::slicer::plugin_pages::pages::Guest as PagesGuest;
use exports::slicer::postpass_gcode_postprocess::gcode_postprocess::Guest as PostprocessGuest;
use slicer::common::module_errors::ModuleError;
use slicer::config::config_types::{ConfigValue as WitConfigValue, ConfigView};
use slicer::postpass_gcode_postprocess::gcode_postprocess_types::{
    GcodeCommand, GcodeMoveCmd, GcodeOutputBuilder, RetractMode,
};
use slicer::types::geometry::ExtrusionRole as WitExtrusionRole;

use slicer_ir::{ConfigView as IrConfigView, ExtrusionRole};
use slicer_sdk::postpass_builders::GcodeOutputBuilder as SdkOutputBuilder;
use slicer_sdk::postpass_types::{GcodeCommand as SdkCommand, GcodeOutputCommand};
use slicer_sdk::traits::PostpassModule;

struct PressureEqualizerPlugin;

/// Map the SDK error onto the WIT error record.
fn error_out(error: slicer_sdk::error::ModuleError) -> ModuleError {
    ModuleError {
        code: error.code,
        message: error.message,
        fatal: error.fatal,
    }
}

/// Flatten a wit-bindgen `ConfigView` into an `slicer_ir::ConfigView`.
///
/// `#[slicer_module]` normally emits this adapter; this component binds the
/// plugin world by hand, so the root-level projection is reproduced here. The
/// pressure equalizer reads three scalar keys and never consults a child view.
fn adapt_config(wit_cfg: &ConfigView) -> IrConfigView {
    use std::collections::HashMap;
    let mut fields: HashMap<String, slicer_ir::ConfigValue> = HashMap::new();
    for key in wit_cfg.keys() {
        if let Some(value) = wit_cfg.get(&key) {
            let converted = match value {
                WitConfigValue::BoolVal(value) => slicer_ir::ConfigValue::Bool(value),
                WitConfigValue::IntVal(value) => slicer_ir::ConfigValue::Int(value),
                WitConfigValue::FloatVal(value) => slicer_ir::ConfigValue::Float(value),
                WitConfigValue::StringVal(value) => slicer_ir::ConfigValue::String(value),
                WitConfigValue::FloatList(values) => slicer_ir::ConfigValue::List(
                    values.into_iter().map(slicer_ir::ConfigValue::Float).collect(),
                ),
                WitConfigValue::StringList(values) => slicer_ir::ConfigValue::List(
                    values.into_iter().map(slicer_ir::ConfigValue::String).collect(),
                ),
                WitConfigValue::PercentVal(value) => slicer_ir::ConfigValue::Percent(value),
                WitConfigValue::FloatOrPercentVal(value) => {
                    slicer_ir::ConfigValue::FloatOrPercent {
                        value: value.value,
                        is_percent: value.is_percent,
                    }
                }
            };
            fields.insert(key, converted);
        }
    }
    IrConfigView::from_map(fields)
}

/// WIT `extrusion-role` → IR `ExtrusionRole` (the identity the stock macro glue
/// applies; kept here because this component binds the plugin world itself).
fn wit_role_to_ir(role: &WitExtrusionRole) -> ExtrusionRole {
    match role {
        WitExtrusionRole::OuterWall => ExtrusionRole::OuterWall,
        WitExtrusionRole::InnerWall => ExtrusionRole::InnerWall,
        WitExtrusionRole::ThinWall => ExtrusionRole::ThinWall,
        WitExtrusionRole::TopSolidInfill => ExtrusionRole::TopSolidInfill,
        WitExtrusionRole::BottomSolidInfill => ExtrusionRole::BottomSolidInfill,
        WitExtrusionRole::SparseInfill => ExtrusionRole::SparseInfill,
        WitExtrusionRole::SupportMaterial => ExtrusionRole::SupportMaterial,
        WitExtrusionRole::SupportInterface => ExtrusionRole::SupportInterface,
        WitExtrusionRole::SupportBaseInterface => ExtrusionRole::SupportBaseInterface,
        WitExtrusionRole::Ironing => ExtrusionRole::Ironing,
        WitExtrusionRole::BridgeInfill => ExtrusionRole::BridgeInfill,
        WitExtrusionRole::InternalBridgeInfill => ExtrusionRole::InternalBridgeInfill,
        WitExtrusionRole::WipeTower => ExtrusionRole::WipeTower,
        WitExtrusionRole::Custom(name) if name == "slicer.builtin/prime-tower@1" => {
            ExtrusionRole::PrimeTower
        }
        WitExtrusionRole::Custom(name) if name == "slicer.builtin/skirt@1" => ExtrusionRole::Skirt,
        WitExtrusionRole::Custom(name) if name == "slicer.builtin/brim@1" => ExtrusionRole::Brim,
        WitExtrusionRole::Custom(name) if name == "slicer.builtin/internal-solid-infill@1" => {
            ExtrusionRole::InternalSolidInfill
        }
        WitExtrusionRole::Custom(name) if name == "slicer.builtin/overhang-perimeter@1" => {
            ExtrusionRole::OverhangPerimeter
        }
        WitExtrusionRole::Custom(name) => ExtrusionRole::Custom(name.clone()),
        WitExtrusionRole::GapFill => ExtrusionRole::GapFill,
        WitExtrusionRole::RaftInfill => ExtrusionRole::RaftInfill,
    }
}

/// IR `ExtrusionRole` → WIT `extrusion-role`.
fn ir_role_to_wit(role: &ExtrusionRole) -> WitExtrusionRole {
    match role {
        ExtrusionRole::OuterWall => WitExtrusionRole::OuterWall,
        ExtrusionRole::InnerWall => WitExtrusionRole::InnerWall,
        ExtrusionRole::ThinWall => WitExtrusionRole::ThinWall,
        ExtrusionRole::TopSolidInfill => WitExtrusionRole::TopSolidInfill,
        ExtrusionRole::BottomSolidInfill => WitExtrusionRole::BottomSolidInfill,
        ExtrusionRole::SparseInfill => WitExtrusionRole::SparseInfill,
        ExtrusionRole::SupportMaterial => WitExtrusionRole::SupportMaterial,
        ExtrusionRole::SupportInterface => WitExtrusionRole::SupportInterface,
        ExtrusionRole::SupportBaseInterface => WitExtrusionRole::SupportBaseInterface,
        ExtrusionRole::Ironing => WitExtrusionRole::Ironing,
        ExtrusionRole::BridgeInfill => WitExtrusionRole::BridgeInfill,
        ExtrusionRole::InternalBridgeInfill => WitExtrusionRole::InternalBridgeInfill,
        ExtrusionRole::WipeTower => WitExtrusionRole::WipeTower,
        ExtrusionRole::Custom(name) => WitExtrusionRole::Custom(name.clone()),
        ExtrusionRole::PrimeTower => {
            WitExtrusionRole::Custom(String::from("slicer.builtin/prime-tower@1"))
        }
        ExtrusionRole::Skirt => WitExtrusionRole::Custom(String::from("slicer.builtin/skirt@1")),
        ExtrusionRole::Brim => WitExtrusionRole::Custom(String::from("slicer.builtin/brim@1")),
        ExtrusionRole::InternalSolidInfill => {
            WitExtrusionRole::Custom(String::from("slicer.builtin/internal-solid-infill@1"))
        }
        ExtrusionRole::OverhangPerimeter => {
            WitExtrusionRole::Custom(String::from("slicer.builtin/overhang-perimeter@1"))
        }
        ExtrusionRole::GapFill => WitExtrusionRole::GapFill,
        ExtrusionRole::RaftInfill => WitExtrusionRole::RaftInfill,
    }
}

fn retract_mode_wit_to_ir(mode: &RetractMode) -> slicer_ir::RetractMode {
    match mode {
        RetractMode::Gcode => slicer_ir::RetractMode::Gcode,
        RetractMode::Firmware => slicer_ir::RetractMode::Firmware,
    }
}

fn retract_mode_ir_to_wit(mode: &slicer_ir::RetractMode) -> RetractMode {
    match mode {
        slicer_ir::RetractMode::Gcode => RetractMode::Gcode,
        slicer_ir::RetractMode::Firmware => RetractMode::Firmware,
    }
}

fn adapt_command(command: &GcodeCommand) -> SdkCommand {
    match command {
        GcodeCommand::Move(cmd) => SdkCommand::Move {
            x: cmd.x,
            y: cmd.y,
            z: cmd.z,
            e: cmd.e,
            f: cmd.f,
            role: wit_role_to_ir(&cmd.role),
        },
        GcodeCommand::Retract(cmd) => SdkCommand::Retract {
            length: cmd.length,
            speed: cmd.speed,
            mode: retract_mode_wit_to_ir(&cmd.mode),
        },
        GcodeCommand::Unretract(cmd) => SdkCommand::Unretract {
            length: cmd.length,
            speed: cmd.speed,
            mode: retract_mode_wit_to_ir(&cmd.mode),
        },
        GcodeCommand::FanSpeed(cmd) => SdkCommand::FanSpeed { value: cmd.value },
        GcodeCommand::Temperature(cmd) => SdkCommand::Temperature {
            tool: cmd.tool,
            celsius: cmd.celsius,
            wait: cmd.wait,
        },
        GcodeCommand::ToolChange(cmd) => SdkCommand::ToolChange {
            after_entity_index: cmd.after_entity_index,
            from: cmd.from_tool,
            to: cmd.to_tool,
        },
        GcodeCommand::Comment(text) => SdkCommand::Comment { text: text.clone() },
        GcodeCommand::Raw(text) => SdkCommand::Raw { text: text.clone() },
    }
}

fn drain(sdk: &SdkOutputBuilder, wit: &GcodeOutputBuilder) {
    for command in sdk.commands() {
        let _ = match command {
            GcodeOutputCommand::Command(SdkCommand::Move { x, y, z, e, f, role }) => {
                wit.push_move(&GcodeMoveCmd {
                    x: *x,
                    y: *y,
                    z: *z,
                    e: *e,
                    f: *f,
                    role: ir_role_to_wit(role),
                })
            }
            GcodeOutputCommand::Command(SdkCommand::Retract { length, speed, mode }) => {
                wit.push_retract(*length, *speed, retract_mode_ir_to_wit(mode))
            }
            GcodeOutputCommand::Command(SdkCommand::Unretract { length, speed, mode }) => {
                wit.push_unretract(*length, *speed, retract_mode_ir_to_wit(mode))
            }
            GcodeOutputCommand::Command(SdkCommand::FanSpeed { value }) => {
                wit.push_fan_speed(*value)
            }
            GcodeOutputCommand::Command(SdkCommand::Temperature {
                tool,
                celsius,
                wait,
            }) => wit.push_temperature(*tool, *celsius, *wait),
            GcodeOutputCommand::Command(SdkCommand::ToolChange {
                after_entity_index,
                from,
                to,
            }) => wit.push_tool_change(*after_entity_index, *from, *to),
            GcodeOutputCommand::Command(SdkCommand::Comment { text }) => wit.push_comment(text),
            GcodeOutputCommand::Command(SdkCommand::Raw { text }) => wit.push_raw(text),
            GcodeOutputCommand::Command(SdkCommand::ExtrusionMode { absolute }) => {
                wit.push_raw(if *absolute { "M82\n" } else { "M83\n" })
            }
            GcodeOutputCommand::ZHop {
                after_entity_index,
                hop_height,
            } => wit.push_z_hop(*after_entity_index, *hop_height),
        };
    }
}

impl PostprocessGuest for PressureEqualizerPlugin {
    fn run(
        commands: Vec<GcodeCommand>,
        output: GcodeOutputBuilder,
        config: ConfigView,
    ) -> Result<(), ModuleError> {
        let ir_config = adapt_config(&config);
        let module = pressure_equalizer::PressureEqualizer::from_config(&ir_config)
            .map_err(error_out)?;
        let sdk_commands: Vec<SdkCommand> = commands.iter().map(adapt_command).collect();
        let mut builder = SdkOutputBuilder::new();
        module
            .run_gcode_postprocess(&sdk_commands, &mut builder, &ir_config)
            .map_err(error_out)?;
        drain(&builder, &output);
        Ok(())
    }
}

impl PagesGuest for PressureEqualizerPlugin {
    fn page_data(page_id: String, _request: String) -> Result<String, String> {
        match page_id.as_str() {
            "status" => Ok(pressure_equalizer::status_page_json()),
            other => Err(format!("unknown page '{other}'")),
        }
    }
}

export!(PressureEqualizerPlugin);
