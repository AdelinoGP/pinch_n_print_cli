//! Packet 66 (P92): per-filament thermal / chamber / vitrification / exhaust
//! placeholders and command emission in `machine-gcode-emit`.
//!
//! Oracles:
//! - `GCode.cpp::GCode::_do_export` (chamber `M191` / `M141`, exhaust `M106 P3`,
//!   `overall_chamber_temperature`, `min_vitrification_temperature`,
//!   `chamber_minimal_temperature`, `during_print_exhaust_fan_speed_num`).
//! - `GCodeWriter.cpp::GCodeWriter::set_chamber_temperature` (auxiliary-fan
//!   bracket spellings) and `GCodeWriter::set_exhaust_fan`
//!   (`(int)(speed / 100.0 * 255)` truncation).
//! - `GCode.cpp::GCode::set_extruder` / `WipeTowerIntegration::append_tcr`
//!   (`old_filament_temp` / `new_filament_temp`).

#![allow(missing_docs)]

use std::collections::{BTreeMap, HashMap};

use machine_gcode_emit::MachineGcodeEmit;
use slicer_ir::{ConfigValue, ConfigView, ExtrusionRole, GCodeCommand};
use slicer_sdk::host::test_support::{install_log_capture, take_log_messages};
use slicer_sdk::host::{with_tool_topology, LogLevel, ToolTopology};
use slicer_sdk::postpass_builders::GcodeOutputBuilder;
use slicer_sdk::postpass_types::GcodeOutputCommand;
use slicer_sdk::traits::PostpassModule;

fn two_tool_topology() -> ToolTopology {
    ToolTopology {
        tool_count: 2,
        extruder_count: 1,
        filament_map: vec![0, 0],
    }
}

fn single_tool_topology() -> ToolTopology {
    ToolTopology::single()
}

fn build_view(
    root_pairs: &[(&str, ConfigValue)],
    tools: &[(u32, &[(&str, ConfigValue)])],
) -> ConfigView {
    let mut root: HashMap<String, ConfigValue> = HashMap::new();
    root.insert(
        "bed_temperature_initial_layer_single".to_string(),
        ConfigValue::Int(60),
    );
    root.insert(
        "nozzle_temperature_initial_layer".to_string(),
        ConfigValue::Int(200),
    );
    for (key, value) in root_pairs {
        root.insert((*key).to_string(), value.clone());
    }
    let mut tool_views: BTreeMap<u32, ConfigView> = BTreeMap::new();
    for (tool, pairs) in tools {
        let mut fields: HashMap<String, ConfigValue> = HashMap::new();
        for (key, value) in *pairs {
            fields.insert((*key).to_string(), value.clone());
        }
        tool_views.insert(*tool, ConfigView::from_map(fields));
    }
    ConfigView::from_map(root).with_scoped_views(tool_views, BTreeMap::new())
}

fn run_with(
    view: &ConfigView,
    commands: &[GCodeCommand],
    topology: ToolTopology,
) -> GcodeOutputBuilder {
    let module = MachineGcodeEmit::from_config(view).expect("from_config must succeed");
    let mut output = GcodeOutputBuilder::new();
    with_tool_topology(topology, || {
        module
            .run_gcode_postprocess(commands, &mut output, view)
            .expect("run_gcode_postprocess must succeed")
    });
    output
}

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

fn raw_move() -> GCodeCommand {
    GCodeCommand::Move {
        x: Some(1.0),
        y: Some(2.0),
        z: Some(0.2),
        e: Some(0.1),
        f: Some(1800.0),
        role: ExtrusionRole::OuterWall,
    }
}

fn toolchange(from: u32, to: u32) -> GCodeCommand {
    GCodeCommand::ToolChange {
        after_entity_index: 0,
        from,
        to,
    }
}

/// Moves on tool 0 then tool 1, so both tools are in canonical's
/// `m_writer.extruders` set.
fn both_tools_used() -> Vec<GCodeCommand> {
    vec![raw_move(), toolchange(0, 1), raw_move()]
}

fn position_of_raw(raws: &[String], expected: &str) -> usize {
    let matches: Vec<usize> = raws
        .iter()
        .enumerate()
        .filter_map(|(index, text)| (text == expected).then_some(index))
        .collect();
    assert_eq!(
        matches.len(),
        1,
        "expected exactly one {expected:?}, got {matches:?} in {raws:?}"
    );
    matches[0]
}

// ---------------------------------------------------------------------------
// AC-3: vector-indexed / derived placeholders
// ---------------------------------------------------------------------------

fn vector_placeholder_view() -> ConfigView {
    build_view(
        &[(
            "machine_start_gcode",
            ConfigValue::String(
                "[nozzle_temperature]|[nozzle_temperature[1]]|[temperature[1]]|\
                 [first_layer_temperature[1]]|[chamber_temperature[0]]|\
                 [chamber_temperature[1]]|[overall_chamber_temperature]|\
                 [chamber_minimal_temperature]|[chamber_minimal_temperature[1]]|\
                 [min_vitrification_temperature]|[during_print_exhaust_fan_speed_num[0]]|\
                 [during_print_exhaust_fan_speed_num[1]]"
                    .to_string(),
            ),
        )],
        &[
            (
                0,
                &[
                    ("nozzle_temperature", ConfigValue::Int(210)),
                    ("nozzle_temperature_initial_layer", ConfigValue::Int(205)),
                    ("chamber_temperature", ConfigValue::Int(35)),
                    ("chamber_minimal_temperature", ConfigValue::Int(25)),
                    ("temperature_vitrification", ConfigValue::Int(60)),
                    ("during_print_exhaust_fan_speed", ConfigValue::Int(40)),
                ],
            ),
            (
                1,
                &[
                    ("nozzle_temperature", ConfigValue::Int(240)),
                    ("nozzle_temperature_initial_layer", ConfigValue::Int(235)),
                    ("chamber_temperature", ConfigValue::Int(55)),
                    ("chamber_minimal_temperature", ConfigValue::Int(45)),
                    ("temperature_vitrification", ConfigValue::Int(90)),
                    ("during_print_exhaust_fan_speed", ConfigValue::Int(98)),
                ],
            ),
        ],
    )
}

#[test]
fn vector_and_derived_placeholders() {
    let view = vector_placeholder_view();
    let output = run_with(&view, &both_tools_used(), two_tool_topology());
    let raws = raw_texts(&output);
    let expected = "210|240|240|235|35|55|55|25|45|60|102|249";
    assert!(
        raws.iter().any(|text| text == expected),
        "vector and derived placeholders must resolve to {expected:?}, got {raws:?}"
    );
    assert!(
        !raws
            .iter()
            .any(|text| text.starts_with("M191") || text.starts_with("M141")),
        "chamber_minimal_temperature is placeholder-only and must emit no M191/M141: {raws:?}"
    );

    // Changing tool 0's vitrification temperature to 110 shifts the min to
    // tool 1's 90.
    let shifted = build_view(
        &[(
            "machine_start_gcode",
            ConfigValue::String("[min_vitrification_temperature]".to_string()),
        )],
        &[
            (0, &[("temperature_vitrification", ConfigValue::Int(110))]),
            (1, &[("temperature_vitrification", ConfigValue::Int(90))]),
        ],
    );
    let shifted_output = run_with(&shifted, &both_tools_used(), two_tool_topology());
    assert!(
        raw_texts(&shifted_output).contains(&"90".to_string()),
        "min vitrification must shift to 90 when tool 0 becomes 110, got {:?}",
        raw_texts(&shifted_output)
    );
}

#[test]
fn vector_and_derived_placeholders_out_of_bounds_warns_once() {
    let view = build_view(
        &[(
            "machine_start_gcode",
            ConfigValue::String("X[nozzle_temperature[5]]Y".to_string()),
        )],
        &[
            (0, &[("nozzle_temperature", ConfigValue::Int(210))]),
            (1, &[("nozzle_temperature", ConfigValue::Int(240))]),
        ],
    );
    install_log_capture();
    let output = run_with(&view, &both_tools_used(), two_tool_topology());
    let logs = take_log_messages();
    assert!(
        raw_texts(&output).contains(&"X[nozzle_temperature[5]]Y".to_string()),
        "out-of-bounds vector placeholder must pass through verbatim, got {:?}",
        raw_texts(&output)
    );
    let warnings: Vec<&str> = logs
        .iter()
        .filter(|(level, _)| *level == LogLevel::Warn)
        .map(|(_, message)| message.as_str())
        .filter(|message| message.contains("unresolved custom G-code placeholder"))
        .collect();
    assert_eq!(
        warnings.len(),
        1,
        "aggregated placeholder warning must fire once, got {warnings:?}"
    );
    assert!(
        warnings[0].contains("[nozzle_temperature[5]]"),
        "warning must name the unresolved vector token: {warnings:?}"
    );
}

// ---------------------------------------------------------------------------
// AC-4: toolchange filament temperature placeholders
// ---------------------------------------------------------------------------

fn toolchange_temp_view(tool1_other: i64) -> ConfigView {
    build_view(
        &[(
            "change_filament_gcode",
            ConfigValue::String("; [old_filament_temp]->[new_filament_temp]".to_string()),
        )],
        &[
            (
                0,
                &[
                    ("nozzle_temperature", ConfigValue::Int(210)),
                    ("nozzle_temperature_initial_layer", ConfigValue::Int(205)),
                ],
            ),
            (
                1,
                &[
                    ("nozzle_temperature", ConfigValue::Int(tool1_other)),
                    ("nozzle_temperature_initial_layer", ConfigValue::Int(235)),
                ],
            ),
        ],
    )
}

fn layer_markers(layers: u32) -> Vec<GCodeCommand> {
    let mut commands = Vec::new();
    for layer in 0..layers {
        let z = 0.2 * (layer + 1) as f32;
        commands.push(GCodeCommand::Raw {
            text: ";LAYER_CHANGE".to_string(),
        });
        commands.push(GCodeCommand::Raw {
            text: format!(";Z:{z}"),
        });
        commands.push(GCodeCommand::Raw {
            text: ";HEIGHT:0.2".to_string(),
        });
    }
    commands
}

fn toolchange_stream(layers: u32) -> Vec<GCodeCommand> {
    let mut commands = layer_markers(layers);
    commands.push(toolchange(0, 1));
    commands.push(raw_move());
    commands
}

#[test]
fn toolchange_filament_temp_placeholders() {
    let view = toolchange_temp_view(240);
    let layer1_raws = raw_texts(&run_with(&view, &toolchange_stream(1), two_tool_topology()));
    assert!(
        layer1_raws.contains(&"; 205->235".to_string()),
        "layer 1 must render initial-layer temps 205->235, got {layer1_raws:?}"
    );

    let layer2_raws = raw_texts(&run_with(&view, &toolchange_stream(2), two_tool_topology()));
    assert!(
        layer2_raws.contains(&"; 210->240".to_string()),
        "layer 2 must render other-layer temps 210->240, got {layer2_raws:?}"
    );

    // Tool 1's nozzle_temperature == 0 falls back to its initial-layer value.
    let fallback_view = toolchange_temp_view(0);
    let fallback_raws = raw_texts(&run_with(
        &fallback_view,
        &toolchange_stream(2),
        two_tool_topology(),
    ));
    assert!(
        fallback_raws.contains(&"; 210->235".to_string()),
        "zero nozzle_temperature must fall back to initial-layer 235, got {fallback_raws:?}"
    );
}

// ---------------------------------------------------------------------------
// AC-5: chamber temperature emission, auxiliary fan, template suppression
// ---------------------------------------------------------------------------

fn chamber_view(tool1_activate: bool, auxiliary_fan: bool, start_gcode: &str) -> ConfigView {
    build_view(
        &[
            (
                "machine_start_gcode",
                ConfigValue::String(start_gcode.to_string()),
            ),
            ("machine_end_gcode", ConfigValue::String("END".to_string())),
            ("auxiliary_fan", ConfigValue::Bool(auxiliary_fan)),
        ],
        &[
            (
                0,
                &[
                    ("activate_chamber_temp_control", ConfigValue::Bool(false)),
                    ("chamber_temperature", ConfigValue::Int(30)),
                ],
            ),
            (
                1,
                &[
                    (
                        "activate_chamber_temp_control",
                        ConfigValue::Bool(tool1_activate),
                    ),
                    ("chamber_temperature", ConfigValue::Int(50)),
                ],
            ),
        ],
    )
}

#[test]
fn chamber_emission_bracket_and_suppression() {
    let m191 = "M191 S50 ;set chamber_temperature and wait for it to be reached";
    let m141 = "M141 S0;set chamber_temperature";

    let raws = raw_texts(&run_with(
        &chamber_view(true, false, "START"),
        &both_tools_used(),
        two_tool_topology(),
    ));
    let m191_at = position_of_raw(&raws, m191);
    let start_at = position_of_raw(&raws, "START");
    let end_at = position_of_raw(&raws, "END");
    let m141_at = position_of_raw(&raws, m141);
    assert!(
        m191_at < start_at && start_at < end_at && end_at < m141_at,
        "order must be M191 < START < END < M141, got {raws:?}"
    );
    assert!(
        !raws.iter().any(|text| text.contains("M106 P2")),
        "auxiliary_fan = false must emit zero P2 lines: {raws:?}"
    );

    // auxiliary_fan = true brackets M191 with the trailing-space P2 lines at
    // print start only (no P2 around end M141).
    let fan_raws = raw_texts(&run_with(
        &chamber_view(true, true, "START"),
        &both_tools_used(),
        two_tool_topology(),
    ));
    let m191_at = position_of_raw(&fan_raws, m191);
    assert_eq!(
        fan_raws[m191_at - 1],
        "M106 P2 S255 ",
        "P2 S255 must immediately precede M191: {fan_raws:?}"
    );
    assert_eq!(
        fan_raws[m191_at + 1],
        "M106 P2 S0 ",
        "P2 S0 must immediately follow M191: {fan_raws:?}"
    );
    let p2_count = fan_raws
        .iter()
        .filter(|text| text.contains("M106 P2"))
        .count();
    assert_eq!(
        p2_count, 2,
        "only the start M191 bracket carries P2: {fan_raws:?}"
    );

    // machine_start_gcode containing M191 S45 suppresses the synthesized start
    // M191, but end M141 S0 is still emitted (canonical checks start only).
    let template = "M191 S45\nSTART";
    let suppressed_raws = raw_texts(&run_with(
        &chamber_view(true, false, template),
        &both_tools_used(),
        two_tool_topology(),
    ));
    assert!(
        !suppressed_raws.iter().any(|text| text == m191),
        "template M191 must suppress synthesized M191, got {suppressed_raws:?}"
    );
    assert!(
        suppressed_raws.contains(&template.to_string()),
        "rendered start template must still emit: {suppressed_raws:?}"
    );
    assert!(
        suppressed_raws.contains(&m141.to_string()),
        "end M141 S0 must still emit when start template sets M191: {suppressed_raws:?}"
    );
}

#[test]
fn chamber_unused_tool_guard() {
    let view = build_view(
        &[
            (
                "machine_start_gcode",
                ConfigValue::String("START".to_string()),
            ),
            ("machine_end_gcode", ConfigValue::String("END".to_string())),
        ],
        &[
            (
                0,
                &[
                    ("activate_chamber_temp_control", ConfigValue::Bool(false)),
                    ("chamber_temperature", ConfigValue::Int(30)),
                ],
            ),
            (
                1,
                &[
                    ("activate_chamber_temp_control", ConfigValue::Bool(true)),
                    ("chamber_temperature", ConfigValue::Int(50)),
                ],
            ),
        ],
    );
    // Moves only on tool 0, no ToolChange to tool 1: tool 1 is configured to
    // activate the chamber but is unused, so no M191/M141 may appear.
    let raws = raw_texts(&run_with(&view, &[raw_move()], two_tool_topology()));
    assert!(
        !raws
            .iter()
            .any(|text| text.starts_with("M191") || text.starts_with("M141")),
        "unused tool 1 must not drive chamber emission: {raws:?}"
    );
}

#[test]
fn chamber_zero_temp_emits_nothing() {
    let view = build_view(
        &[
            (
                "machine_start_gcode",
                ConfigValue::String("START".to_string()),
            ),
            ("machine_end_gcode", ConfigValue::String("END".to_string())),
        ],
        &[
            (
                0,
                &[
                    ("activate_chamber_temp_control", ConfigValue::Bool(true)),
                    ("chamber_temperature", ConfigValue::Int(0)),
                ],
            ),
            (
                1,
                &[
                    ("activate_chamber_temp_control", ConfigValue::Bool(true)),
                    ("chamber_temperature", ConfigValue::Int(0)),
                ],
            ),
        ],
    );
    let raws = raw_texts(&run_with(&view, &both_tools_used(), two_tool_topology()));
    assert!(
        !raws
            .iter()
            .any(|text| text.starts_with("M191") || text.starts_with("M141")),
        "activate = true with chamber_temperature = 0 must emit zero M191/M141: {raws:?}"
    );
}

// ---------------------------------------------------------------------------
// AC-6: vitrification min over active tools only
// ---------------------------------------------------------------------------

#[test]
fn vitrification_uses_active_tools_only() {
    let view = build_view(
        &[(
            "machine_start_gcode",
            ConfigValue::String("V=[min_vitrification_temperature]".to_string()),
        )],
        &[
            (0, &[("temperature_vitrification", ConfigValue::Int(60))]),
            (1, &[("temperature_vitrification", ConfigValue::Int(100))]),
        ],
    );
    let both = raw_texts(&run_with(&view, &both_tools_used(), two_tool_topology()));
    assert!(
        both.contains(&"V=60".to_string()),
        "both tools used: min(60, 100) must be 60, got {both:?}"
    );

    // Switch to tool 1 before any Move: only tool 1 is used.
    let only_tool_1 = vec![toolchange(0, 1), raw_move()];
    let active = raw_texts(&run_with(&view, &only_tool_1, two_tool_topology()));
    assert!(
        active.contains(&"V=100".to_string()),
        "only tool 1 used: min over active tools must be 100, got {active:?}"
    );
}

// ---------------------------------------------------------------------------
// AC-7: exhaust fan per-tool gates and truncation
// ---------------------------------------------------------------------------

fn exhaust_view(
    support_air_filtration: bool,
    activate: (bool, bool),
    during: (bool, bool),
    on_completion: (bool, bool),
) -> ConfigView {
    build_view(
        &[
            (
                "machine_start_gcode",
                ConfigValue::String("START".to_string()),
            ),
            ("machine_end_gcode", ConfigValue::String("END".to_string())),
            (
                "support_air_filtration",
                ConfigValue::Bool(support_air_filtration),
            ),
        ],
        &[
            (
                0,
                &[
                    ("activate_chamber_temp_control", ConfigValue::Bool(true)),
                    ("chamber_temperature", ConfigValue::Int(30)),
                    ("activate_air_filtration", ConfigValue::Bool(activate.0)),
                    (
                        "activate_air_filtration_during_print",
                        ConfigValue::Bool(during.0),
                    ),
                    (
                        "activate_air_filtration_on_completion",
                        ConfigValue::Bool(on_completion.0),
                    ),
                    ("during_print_exhaust_fan_speed", ConfigValue::Int(90)),
                    ("complete_print_exhaust_fan_speed", ConfigValue::Int(40)),
                ],
            ),
            (
                1,
                &[
                    ("activate_chamber_temp_control", ConfigValue::Bool(true)),
                    ("chamber_temperature", ConfigValue::Int(30)),
                    ("activate_air_filtration", ConfigValue::Bool(activate.1)),
                    (
                        "activate_air_filtration_during_print",
                        ConfigValue::Bool(during.1),
                    ),
                    (
                        "activate_air_filtration_on_completion",
                        ConfigValue::Bool(on_completion.1),
                    ),
                    ("during_print_exhaust_fan_speed", ConfigValue::Int(98)),
                    ("complete_print_exhaust_fan_speed", ConfigValue::Int(98)),
                ],
            ),
        ],
    )
}

#[test]
fn exhaust_fan_per_tool_gates_and_truncation() {
    let view = exhaust_view(true, (true, true), (true, false), (false, true));
    let raws = raw_texts(&run_with(&view, &both_tools_used(), two_tool_topology()));

    let start_p3 = "M106 P3 S229 ; enable exhaust fan ";
    let end_p3 = "M106 P3 S249 ; enable exhaust fan ";
    let start_p3_at = position_of_raw(&raws, start_p3);
    let end_p3_at = position_of_raw(&raws, end_p3);
    let m191 = "M191 S30 ;set chamber_temperature and wait for it to be reached";
    let m141 = "M141 S0;set chamber_temperature";
    let m191_at = position_of_raw(&raws, m191);
    let start_at = position_of_raw(&raws, "START");
    let end_at = position_of_raw(&raws, "END");
    let m141_at = position_of_raw(&raws, m141);

    assert!(
        m191_at < start_at && start_at < start_p3_at,
        "start M106 P3 must follow machine_start_gcode: {raws:?}"
    );
    assert!(
        end_at < m141_at && m141_at < end_p3_at,
        "end M106 P3 must follow machine_end_gcode and M141 S0: {raws:?}"
    );
    assert_eq!(
        start_p3, "M106 P3 S229 ; enable exhaust fan ",
        "start 90% must truncate to 229 (not round to 230)"
    );
    assert_eq!(
        end_p3, "M106 P3 S249 ; enable exhaust fan ",
        "end 98% must truncate to 249 (not 250 from the 255.5 bias)"
    );
}

#[test]
fn exhaust_gates_silence_both_ends() {
    let cases = [
        (
            "support_air_filtration = false",
            exhaust_view(false, (true, true), (true, true), (true, true)),
        ),
        (
            "activate_air_filtration = false on all used tools",
            exhaust_view(true, (false, false), (true, true), (true, true)),
        ),
    ];
    for (label, view) in cases {
        let raws = raw_texts(&run_with(&view, &both_tools_used(), two_tool_topology()));
        assert!(
            !raws.iter().any(|text| text.starts_with("M106 P3")),
            "{label}: must emit zero M106 P3 lines at both ends, got {raws:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// Single-tool default sanity (AC-9 single-tool half): no chamber/exhaust noise.
// ---------------------------------------------------------------------------

#[test]
fn single_tool_defaults_emit_no_thermal_or_exhaust_commands() {
    let view = build_view(&[], &[]);
    let raws = raw_texts(&run_with(&view, &[raw_move()], single_tool_topology()));
    for forbidden in ["M104", "M109", "M191", "M141", "M106 P2", "M106 P3"] {
        assert!(
            !raws.iter().any(|text| text.contains(forbidden)),
            "single-tool default slice must stay silent on {forbidden}, got {raws:?}"
        );
    }
}
