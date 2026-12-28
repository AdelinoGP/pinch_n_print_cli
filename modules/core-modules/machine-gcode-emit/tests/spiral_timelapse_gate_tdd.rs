#![allow(missing_docs)]

//! AC-7: canonical `GCode::process_layer` traditional time-lapse gate
//! `(is_i3_printer && !m_spiral_vase) || is_multi_extruder` (`GCode.cpp`).

use machine_gcode_emit::MachineGcodeEmit;
use slicer_ir::{ConfigValue, ConfigView, GCodeCommand};
use slicer_sdk::postpass_builders::GcodeOutputBuilder;
use slicer_sdk::traits::PostpassModule;

fn one_layer_commands() -> Vec<GCodeCommand> {
    vec![
        GCodeCommand::Raw {
            text: ";LAYER_CHANGE".into(),
        },
        GCodeCommand::Raw {
            text: ";Z:0.200".into(),
        },
        GCodeCommand::Raw {
            text: ";HEIGHT:0.200".into(),
        },
        GCodeCommand::Raw {
            text: "G1 X1".into(),
        },
    ]
}

fn run_timelapse(structure: &str, spiral_mode: Option<bool>, extruder_count: u32) -> Vec<String> {
    let mut fields = std::collections::HashMap::new();
    fields.insert(
        "bed_temperature_initial_layer_single".to_string(),
        ConfigValue::Int(60),
    );
    fields.insert(
        "nozzle_temperature_initial_layer".to_string(),
        ConfigValue::Int(200),
    );
    fields.insert(
        "time_lapse_gcode".to_string(),
        ConfigValue::String("M240".into()),
    );
    fields.insert(
        "printer_structure".to_string(),
        ConfigValue::String(structure.to_string()),
    );
    if let Some(spiral_mode) = spiral_mode {
        fields.insert("spiral_mode".to_string(), ConfigValue::Bool(spiral_mode));
    }
    let cfg = ConfigView::from_map(fields);
    let module = MachineGcodeEmit::from_config(&cfg).expect("from_config must succeed");
    let topology = slicer_sdk::host::ToolTopology {
        tool_count: extruder_count.max(1),
        extruder_count,
        filament_map: (0..extruder_count.max(1)).map(|_| 0).collect(),
    };
    slicer_sdk::host::with_tool_topology(topology, || {
        let mut output = GcodeOutputBuilder::new();
        module
            .run_gcode_postprocess(&one_layer_commands(), &mut output, &cfg)
            .expect("run_gcode_postprocess must succeed");
        output
            .commands()
            .iter()
            .filter_map(|command| match command {
                slicer_sdk::postpass_types::GcodeOutputCommand::Command(GCodeCommand::Raw {
                    text,
                }) if text.contains("M240") => Some(text.clone()),
                _ => None,
            })
            .collect()
    })
}

#[test]
fn spiral_mode_suppresses_timelapse_on_single_extruder_i3() {
    assert!(
        run_timelapse("i3", Some(true), 1).is_empty(),
        "spiral_mode=true on a single-extruder i3 printer must suppress M240"
    );
    assert_eq!(
        run_timelapse("i3", Some(false), 1),
        vec!["M240".to_string()],
        "spiral_mode=false on a single-extruder i3 printer must emit M240"
    );
    assert_eq!(
        run_timelapse("i3", None, 1),
        vec!["M240".to_string()],
        "absent spiral_mode defaults to false and must emit M240"
    );
}

#[test]
fn spiral_mode_does_not_suppress_timelapse_on_multi_extruder_i3() {
    assert_eq!(
        run_timelapse("i3", Some(true), 2),
        vec!["M240".to_string()],
        "is_multi_extruder keeps injecting M240 even with spiral_mode=true"
    );
}

#[test]
fn spiral_mode_is_irrelevant_on_non_i3_single_extruder() {
    for spiral in [Some(true), Some(false), None] {
        assert!(
            run_timelapse("corexy", spiral, 1).is_empty(),
            "non-i3 single-extruder corexy still suppresses M240 with spiral={spiral:?}"
        );
    }
}
