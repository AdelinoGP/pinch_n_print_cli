//! Packet `orca-feature-gaps_70` AC-6: `machine-gcode-emit` derives the
//! initial-layer bed temperature from the active plate (`curr_bed_type` +
//! `bed_temperature_formula` + `*_plate_temp_initial_layer` vectors), emits
//! canonical `M190` at `PrintStart` when the start template does not set a bed
//! temperature, and publishes the plate-selected placeholder values.
//!
//! Canonical oracles: `GCode::_do_export`, `GCode::_print_first_layer_bed_temperature`,
//! `GCode::get_highest_bed_temperature` and `custom_gcode_sets_temperature`
//! (`GCode.cpp`); `PrintConfig.cpp` `init_fff_params`.

#![allow(missing_docs)]

use machine_gcode_emit::MachineGcodeEmit;
use slicer_ir::{
    ConfigTopology, ConfigValue, ConfigView, ExtrusionRole, GCodeCommand, ScopedConfigTiers,
};
use slicer_sdk::postpass_builders::GcodeOutputBuilder;
use slicer_sdk::postpass_types::GcodeOutputCommand;
use slicer_sdk::traits::PostpassModule;
use std::collections::{BTreeMap, HashMap};
use toml::Value;

fn raw_texts(output: &GcodeOutputBuilder) -> Vec<String> {
    output
        .commands()
        .iter()
        .filter_map(|command| match command {
            GcodeOutputCommand::Command(GCodeCommand::Raw { text }) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn move_cmd(x: f32) -> GCodeCommand {
    GCodeCommand::Move {
        x: Some(x),
        y: Some(0.0),
        z: Some(0.2),
        e: Some(0.1),
        f: None,
        role: ExtrusionRole::OuterWall,
    }
}

fn raw(text: &str) -> GCodeCommand {
    GCodeCommand::Raw {
        text: text.to_string(),
    }
}

/// Minimal standalone fallback map: only the legacy scalar + nozzle.
fn standalone_config(extra: &[(&str, ConfigValue)]) -> ConfigView {
    let mut fields = HashMap::new();
    fields.insert(
        "bed_temperature_initial_layer_single".to_string(),
        ConfigValue::Int(60),
    );
    fields.insert(
        "nozzle_temperature_initial_layer".to_string(),
        ConfigValue::Int(215),
    );
    for (key, value) in extra {
        fields.insert((*key).to_string(), value.clone());
    }
    ConfigView::from_map(fields)
}

/// Two-tool High Temp Plate config: root (tool 0) initial 60 / other 55,
/// tool 1 initial 80 / other 75. `formula` selects bed_temperature_formula.
fn two_tool_plate_config(formula: &str, start_gcode: Option<&str>) -> ConfigView {
    let mut fields = HashMap::new();
    let mut insert = |key: &str, value: ConfigValue| {
        fields.insert(key.to_string(), value);
    };
    insert("bed_temperature_initial_layer_single", ConfigValue::Int(60));
    insert("nozzle_temperature_initial_layer", ConfigValue::Int(215));
    insert(
        "curr_bed_type",
        ConfigValue::String("High Temp Plate".to_string()),
    );
    insert(
        "bed_temperature_formula",
        ConfigValue::String(formula.to_string()),
    );
    insert("hot_plate_temp_initial_layer", ConfigValue::Int(60));
    insert("hot_plate_temp", ConfigValue::Int(55));
    if let Some(template) = start_gcode {
        insert(
            "machine_start_gcode",
            ConfigValue::String(template.to_string()),
        );
    }
    let root = ConfigView::from_map(fields);

    let mut tool0 = HashMap::new();
    tool0.insert(
        "hot_plate_temp_initial_layer".to_string(),
        ConfigValue::Int(60),
    );
    tool0.insert("hot_plate_temp".to_string(), ConfigValue::Int(55));
    let mut tool1 = HashMap::new();
    tool1.insert(
        "hot_plate_temp_initial_layer".to_string(),
        ConfigValue::Int(80),
    );
    tool1.insert("hot_plate_temp".to_string(), ConfigValue::Int(75));
    root.with_scoped_tiers(&ScopedConfigTiers {
        topology: ConfigTopology {
            tool_count: 2,
            extruder_count: 1,
            filament_map: vec![0, 0],
        },
        tools: BTreeMap::from([(0, tool0), (1, tool1)]),
        extruders: BTreeMap::new(),
    })
}

/// A stream that uses tool 0 then tool 1 on layer 1 and tool 0 on layer 2.
fn two_tool_stream() -> Vec<GCodeCommand> {
    vec![
        raw(";LAYER_CHANGE"),
        raw(";Z:0.2"),
        raw(";HEIGHT:0.2"),
        move_cmd(0.0),
        GCodeCommand::ToolChange {
            after_entity_index: 0,
            from: 0,
            to: 1,
        },
        move_cmd(1.0),
        raw(";LAYER_CHANGE"),
        raw(";Z:0.4"),
        raw(";HEIGHT:0.2"),
        move_cmd(2.0),
    ]
}

fn run_view(config: &ConfigView, commands: &[GCodeCommand]) -> GcodeOutputBuilder {
    let module = MachineGcodeEmit::from_config(config).expect("from_config must succeed");
    let mut output = GcodeOutputBuilder::new();
    module
        .run_gcode_postprocess(commands, &mut output, config)
        .expect("run_gcode_postprocess must succeed");
    output
}

/// AC-6: with plate keys present and `machine_start_gcode = "G28"`, Marlin
/// synthesizes `M190 S80` for `by_highest_temp` (max of tool 0/1 initial 60/80)
/// and `M190 S60` for `by_first_filament` (tool 0 initial 60), both before G28.
#[test]
fn print_start_synthesizes_m190_from_plate_selection() {
    for (formula, expected_temp) in [("by_highest_temp", 80), ("by_first_filament", 60)] {
        let config = two_tool_plate_config(formula, Some("G28"));
        let output = run_view(&config, &two_tool_stream());
        let texts = raw_texts(&output);
        let expected_m190 =
            format!("M190 S{expected_temp} ; set bed temperature and wait for it to be reached");
        let m190_at = texts
            .iter()
            .position(|text| *text == expected_m190)
            .unwrap_or_else(|| {
                panic!("{formula}: expected {expected_m190:?} in emitted raw stream {texts:?}")
            });
        let g28_at = texts
            .iter()
            .position(|text| text == "G28")
            .unwrap_or_else(|| panic!("{formula}: G28 must be emitted: {texts:?}"));
        assert!(
            m190_at < g28_at,
            "{formula}: synthesized M190 must precede machine_start_gcode: {texts:?}"
        );
        assert_eq!(
            texts.iter().filter(|text| text.starts_with("M190")).count(),
            1,
            "{formula}: exactly one synthesized M190: {texts:?}"
        );
    }
}

/// AC-6: Klipper skips the start-time bed-temperature sync, so no synthesized
/// `M190` is emitted even with plate keys present and a start template that
/// does not set the bed temperature.
#[test]
fn print_start_klipper_emits_no_synthesized_m190() {
    let mut fields = HashMap::new();
    fields.insert(
        "bed_temperature_initial_layer_single".to_string(),
        ConfigValue::Int(60),
    );
    fields.insert(
        "nozzle_temperature_initial_layer".to_string(),
        ConfigValue::Int(215),
    );
    fields.insert(
        "gcode_flavor".to_string(),
        ConfigValue::String("klipper".to_string()),
    );
    fields.insert(
        "curr_bed_type".to_string(),
        ConfigValue::String("High Temp Plate".to_string()),
    );
    fields.insert(
        "hot_plate_temp_initial_layer".to_string(),
        ConfigValue::Int(80),
    );
    fields.insert("hot_plate_temp".to_string(), ConfigValue::Int(75));
    fields.insert(
        "machine_start_gcode".to_string(),
        ConfigValue::String("G28".into()),
    );
    let config = ConfigView::from_map(fields);
    let output = run_view(&config, &two_tool_stream());
    let texts = raw_texts(&output);
    assert!(
        texts.iter().all(|text| !text.starts_with("M190")),
        "Klipper must not synthesize M190: {texts:?}"
    );
    assert!(texts.iter().any(|text| text == "G28"), "{texts:?}");
}

/// AC-6: when `machine_start_gcode` already contains
/// `M190 S[bed_temperature_initial_layer_single]`, only the template's own
/// substituted `M190 S80` is emitted (no duplicate synthesized line), and the
/// plate placeholders `[bed_temperature_initial_layer]`, `[bed_temperature]`,
/// `[first_layer_bed_temperature]` resolve from tool 0's plate entries.
#[test]
fn print_start_template_m190_suppresses_synthesis_and_plate_placeholders_resolve() {
    let template = "M190 S[bed_temperature_initial_layer_single]\n\
                    ; I=[bed_temperature_initial_layer] O=[bed_temperature] \
                    F=[first_layer_bed_temperature]";
    let config = two_tool_plate_config("by_highest_temp", Some(template));
    let output = run_view(&config, &two_tool_stream());
    let texts = raw_texts(&output);
    let all = texts.join("\n");
    let m190_lines: Vec<&str> = all
        .lines()
        .filter(|line| line.starts_with("M190"))
        .collect();
    assert_eq!(
        m190_lines,
        vec!["M190 S80"],
        "only the template's single substituted M190 S80 is emitted: {texts:?}"
    );
    assert!(
        all.contains("; I=60 O=55 F=60"),
        "plate placeholders must resolve to tool 0's values: {texts:?}"
    );
}

/// AC-6: minimal `ConfigView::from_map` (legacy scalar only, no plate keys)
/// keeps the pre-plate behaviour: no synthesized M190, and the legacy scalar
/// still feeds `[bed_temperature_initial_layer_single]`.
#[test]
fn standalone_fallback_without_plate_keys_keeps_legacy_scalar() {
    let config = standalone_config(&[(
        "machine_start_gcode",
        ConfigValue::String("M140 S[bed_temperature_initial_layer_single]".to_string()),
    )]);
    let output = run_view(&config, &[move_cmd(0.0)]);
    assert_eq!(
        raw_texts(&output),
        vec!["M140 S60".to_string()],
        "standalone fallback must not synthesize M190 and must keep scalar substitution"
    );
}

/// AC-1 (module half): `machine-gcode-emit.toml` co-declares the 14 read plate
/// keys without a `default` (avoiding `RegistryWarning::ModuleDefaultForHostKey`)
/// and keeps `bed_temperature_initial_layer_single` declared for compatibility.
#[test]
fn manifest_co_declares_plate_keys_without_defaults() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("machine-gcode-emit.toml");
    let text = std::fs::read_to_string(&path).expect("machine-gcode-emit.toml readable");
    let manifest: Value = toml::from_str(&text).expect("manifest parses");
    let schema = manifest["config"]["schema"]
        .as_table()
        .expect("[config.schema] table");
    for key in [
        "curr_bed_type",
        "bed_temperature_formula",
        "cool_plate_temp",
        "cool_plate_temp_initial_layer",
        "eng_plate_temp",
        "eng_plate_temp_initial_layer",
        "hot_plate_temp",
        "hot_plate_temp_initial_layer",
        "textured_plate_temp",
        "textured_plate_temp_initial_layer",
        "textured_cool_plate_temp",
        "textured_cool_plate_temp_initial_layer",
        "supertack_plate_temp",
        "supertack_plate_temp_initial_layer",
    ] {
        let entry = schema
            .get(key)
            .unwrap_or_else(|| panic!("manifest must co-declare {key}"))
            .as_table()
            .expect("table entry");
        assert!(
            !entry.contains_key("default"),
            "{key} must omit default to avoid ModuleDefaultForHostKey"
        );
    }
    assert!(
        schema.contains_key("bed_temperature_initial_layer_single"),
        "legacy scalar stays declared for standalone fixtures and CONFIG_BLOCK"
    );
    assert!(
        !schema.contains_key("support_multi_bed_types"),
        "support_multi_bed_types is host-only and not read by machine-gcode-emit"
    );
}
