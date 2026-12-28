#![allow(missing_docs)]

//! Packet `orca-feature-gaps_71` (P42): multimaterial ooze prevention and the
//! advance-preheat backtrace.
//!
//! Canonical oracles: `OozePrevention::pre_toolchange` / `post_toolchange` /
//! `_get_temp` (`GCode.cpp`), `GCode::process_layer` (`GCode.cpp`), and the
//! `GCodeProcessor::post_process` `process_line_T` backtrace
//! (`GCodeProcessor.cpp`, `ExportLines::insert_lines`).

use std::collections::BTreeMap;

use slicer_gcode::ooze::{
    active_nozzle_temp, cooldown_matches_tool, inject_ooze_preheat, is_start_barrier,
    post_toolchange_command, pre_toolchange_command, OozeSettings,
};
use slicer_gcode::{DefaultGCodeEmitter, GCodeEmitter, GcodeFlavor};
use slicer_ir::{
    ConfigValue, ExtrusionPath3D, ExtrusionRole, GCodeCommand, GCodeIR, LayerCollectionIR,
    ObjectId, Point3WithWidth, PrintEntity, RegionKey, ResolvedConfig, ToolChange,
};
use slicer_sdk::test_support::fixtures::{extrusion_path3d_base, print_entity_base};

fn point(x: f32, y: f32, z: f32) -> Point3WithWidth {
    Point3WithWidth {
        x,
        y,
        z,
        width: 0.4,
        flow_factor: 1.0,
        ..Default::default()
    }
}

fn entity(id: u64, tool: u32, z: f32, x: f32) -> PrintEntity {
    PrintEntity {
        entity_id: id,
        path: ExtrusionPath3D {
            points: vec![point(x, 0.0, z), point(x + 1.0, 0.0, z)],
            ..extrusion_path3d_base(ExtrusionRole::OuterWall)
        },
        tool_index: tool,
        region_key: RegionKey {
            global_layer_index: 0,
            object_id: ObjectId::from("ooze-prevention-test"),
            region_id: 0,
            variant_chain: Vec::new(),
        },
        ..print_entity_base(ExtrusionRole::OuterWall)
    }
}

fn layer(index: u32, z: f32, tools: &[u32], first_id: u64) -> LayerCollectionIR {
    let entities = tools
        .iter()
        .enumerate()
        .map(|(position, &tool)| entity(first_id + position as u64, tool, z, position as f32 * 5.0))
        .collect();
    let tool_changes = tools
        .windows(2)
        .enumerate()
        .map(|(position, pair)| ToolChange {
            after_entity_index: position as u32,
            from_tool: pair[0],
            to_tool: pair[1],
        })
        .collect();
    LayerCollectionIR {
        global_layer_index: index,
        z,
        ordered_entities: entities,
        tool_changes,
        ..Default::default()
    }
}

fn standby_tool_pairs(
    tool_one_nozzle_temp_zero: bool,
) -> Vec<(u32, Vec<(&'static str, ConfigValue)>)> {
    vec![
        (
            0,
            vec![
                ("nozzle_temperature", ConfigValue::Int(215)),
                ("nozzle_temperature_initial_layer", ConfigValue::Int(205)),
                ("idle_temperature", ConfigValue::Int(0)),
            ],
        ),
        (
            1,
            vec![
                (
                    "nozzle_temperature",
                    ConfigValue::Int(if tool_one_nozzle_temp_zero { 0 } else { 240 }),
                ),
                ("nozzle_temperature_initial_layer", ConfigValue::Int(230)),
                ("idle_temperature", ConfigValue::Int(0)),
            ],
        ),
    ]
}

fn with_tool_pairs(
    pairs: &[(u32, Vec<(&'static str, ConfigValue)>)],
) -> BTreeMap<u32, ResolvedConfig> {
    pairs
        .iter()
        .map(|(tool, entries)| {
            let mut config = ResolvedConfig::default();
            for (key, value) in entries {
                config.extensions.insert((*key).to_string(), value.clone());
            }
            (*tool, config)
        })
        .collect()
}

fn standby_emitter(
    delta: i64,
    preheat_time: f64,
    tool_pairs: &[(u32, Vec<(&'static str, ConfigValue)>)],
) -> DefaultGCodeEmitter {
    let mut resolved = ResolvedConfig::default();
    resolved
        .extensions
        .insert("ooze_prevention".to_string(), ConfigValue::Bool(true));
    resolved.extensions.insert(
        "standby_temperature_delta".to_string(),
        ConfigValue::Int(delta),
    );
    resolved
        .extensions
        .insert("preheat_time".to_string(), ConfigValue::Float(preheat_time));
    resolved
        .extensions
        .insert("preheat_steps".to_string(), ConfigValue::Int(1));
    DefaultGCodeEmitter::new("packet-71-ooze".to_string())
        .with_resolved_config(resolved)
        .with_tool_configs(with_tool_pairs(tool_pairs))
}

fn toolchange_index(commands: &[GCodeCommand], from: u32, to: u32) -> usize {
    let indices: Vec<usize> = commands
        .iter()
        .enumerate()
        .filter_map(|(index, command)| match command {
            GCodeCommand::ToolChange { from: f, to: t, .. } if *f == from && *t == to => {
                Some(index)
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        indices.len(),
        1,
        "fixture must emit exactly one ToolChange {from}->{to}, got {indices:?}"
    );
    indices[0]
}

fn preheat_texts(commands: &[GCodeCommand]) -> Vec<String> {
    commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Raw { text } if text.contains("; preheat T") => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn raw_texts(commands: &[GCodeCommand]) -> Vec<String> {
    commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Raw { text } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

// ============================================================================
// AC-2: standby delta branch (`idle_temperature = 0`)
// ============================================================================

/// Canonical `OozePrevention::pre_toolchange` delta branch and
/// `post_toolchange` blocking restore (`GCode.cpp`).
#[test]
fn standby_delta_layer_two_0_to_1_and_layer_one_1_to_0() {
    let tool_pairs = standby_tool_pairs(false);
    // Layer 2 `0 -> 1` (layer-boundary change on the second layer):
    // outgoing tool 0 uses its other-layers temp 215 - 10 = 205; incoming
    // tool 1 restores to its other-layers temp 240 with `wait: true`.
    let emitter = standby_emitter(-10, 0.0, &tool_pairs);
    let commands = emitter
        .emit_gcode(&[layer(0, 0.2, &[0], 1), layer(1, 0.4, &[1], 2)])
        .expect("two-layer ooze emission must succeed")
        .commands;
    let index = toolchange_index(&commands, 0, 1);
    assert_eq!(
        commands[index - 1],
        GCodeCommand::Raw {
            text: "M104 T0 S205 ;cooldown".to_string()
        },
        "outgoing tool 0 must be parked at other-temp 215 - delta 10"
    );
    assert_eq!(
        commands[index + 1],
        GCodeCommand::Temperature {
            tool: 1,
            celsius: 240.0,
            wait: true
        },
        "incoming tool 1 must restore with blocking M109 at its other-layers temp"
    );

    // Layer 1 `1 -> 0` (intra-layer change after the layer-1 boundary change
    // to tool 1): first-layer temperatures select the initial-layer vector:
    // outgoing tool 1 = 230 - 10 = 220; incoming tool 0 restores to 205.
    let commands = emitter
        .emit_gcode(&[layer(0, 0.2, &[1, 0], 1)])
        .expect("first-layer ooze emission must succeed")
        .commands;
    let index = toolchange_index(&commands, 1, 0);
    assert_eq!(
        commands[index - 1],
        GCodeCommand::Raw {
            text: "M104 T1 S220 ;cooldown".to_string()
        },
        "layer-1 outgoing tool 1 must use initial-layer 230 - delta 10"
    );
    assert_eq!(
        commands[index + 1],
        GCodeCommand::Temperature {
            tool: 0,
            celsius: 205.0,
            wait: true
        },
        "layer-1 incoming tool 0 must restore to its initial-layer temp 205"
    );
}

/// Canonical `OozePrevention::_get_temp` zero-sentinel fallback: tool 1's
/// `nozzle_temperature = 0` selects `nozzle_temperature_initial_layer = 230`
/// on layer 2, so the delta branch parks it at 230 - 10 = 220.
#[test]
fn standby_delta_zero_nozzle_temp_falls_back_to_initial_layer() {
    let tool_pairs = standby_tool_pairs(true);
    let emitter = standby_emitter(-10, 0.0, &tool_pairs);
    let commands = emitter
        .emit_gcode(&[layer(0, 0.2, &[1], 1), layer(1, 0.4, &[0], 2)])
        .expect("zero-sentinel ooze emission must succeed")
        .commands;
    let index = toolchange_index(&commands, 1, 0);
    assert_eq!(
        commands[index - 1],
        GCodeCommand::Raw {
            text: "M104 T1 S220 ;cooldown".to_string()
        },
        "nozzle_temperature = 0 must fall back to initial-layer 230 before the delta"
    );
}

/// Recorded safety clamp in `pre_toolchange_command`: a negative delta larger
/// than the active temperature clamps the standby target at 0 instead of
/// wrapping through the unsigned canonical parameter.
#[test]
fn standby_delta_clamps_negative_target_at_zero() {
    let command = pre_toolchange_command(GcodeFlavor::Marlin, 0, 0, -300, Some(205));
    assert_eq!(
        command,
        Some(GCodeCommand::Raw {
            text: "M104 T0 S0 ;cooldown".to_string()
        })
    );
}

// ============================================================================
// AC-3: absolute `idle_temperature` branch + Rule 4 bugfix divergence
// ============================================================================

/// Canonical `OozePrevention::pre_toolchange` absolute branch and the
/// recorded Rule 4 bugfix: `post_toolchange` restores when the incoming
/// filament's `idle_temperature` is non-zero even if the print-wide standby
/// delta is zero (canonical `GCode.cpp` checks the delta alone and would
/// leave the tool cold).
#[test]
fn idle_temperature_absolute_and_mixed() {
    // Both tools have non-zero idle temperatures; standby delta is 0.
    let tool_pairs = vec![
        (
            0,
            vec![
                ("nozzle_temperature", ConfigValue::Int(215)),
                ("nozzle_temperature_initial_layer", ConfigValue::Int(205)),
                ("idle_temperature", ConfigValue::Int(150)),
            ],
        ),
        (
            1,
            vec![
                ("nozzle_temperature", ConfigValue::Int(240)),
                ("nozzle_temperature_initial_layer", ConfigValue::Int(230)),
                ("idle_temperature", ConfigValue::Int(170)),
            ],
        ),
    ];
    let emitter = standby_emitter(0, 0.0, &tool_pairs);
    let commands = emitter
        .emit_gcode(&[layer(0, 0.2, &[0], 1), layer(1, 0.4, &[1], 2)])
        .expect("absolute idle emission must succeed")
        .commands;
    let index = toolchange_index(&commands, 0, 1);
    assert_eq!(
        commands[index - 1],
        GCodeCommand::Raw {
            text: "M104 T0 S150 ;cooldown".to_string()
        },
        "idle_temperature is absolute, not a delta against 215"
    );
    assert_eq!(
        commands[index + 1],
        GCodeCommand::Temperature {
            tool: 1,
            celsius: 240.0,
            wait: true
        },
        "Rule 4 bugfix: a non-zero incoming idle_temperature restores with blocking wait"
    );

    // Mixed: tool 0 idle = 0 uses the delta branch (215 - 15 = 200), tool 1
    // idle = 170 uses the absolute branch.
    let mixed_pairs = vec![
        (
            0,
            vec![
                ("nozzle_temperature", ConfigValue::Int(215)),
                ("nozzle_temperature_initial_layer", ConfigValue::Int(205)),
                ("idle_temperature", ConfigValue::Int(0)),
            ],
        ),
        (
            1,
            vec![
                ("nozzle_temperature", ConfigValue::Int(240)),
                ("nozzle_temperature_initial_layer", ConfigValue::Int(230)),
                ("idle_temperature", ConfigValue::Int(170)),
            ],
        ),
    ];
    let emitter = standby_emitter(-15, 0.0, &mixed_pairs);
    let commands = emitter
        .emit_gcode(&[layer(0, 0.2, &[0], 1), layer(1, 0.4, &[1], 2)])
        .expect("mixed ooze emission 0->1 must succeed")
        .commands;
    let index = toolchange_index(&commands, 0, 1);
    assert_eq!(
        commands[index - 1],
        GCodeCommand::Raw {
            text: "M104 T0 S200 ;cooldown".to_string()
        },
        "tool 0 with idle_temperature 0 must use the delta branch 215 - 15 = 200"
    );

    let commands = emitter
        .emit_gcode(&[layer(0, 0.2, &[1], 1), layer(1, 0.4, &[0], 2)])
        .expect("mixed ooze emission 1->0 must succeed")
        .commands;
    let index = toolchange_index(&commands, 1, 0);
    assert_eq!(
        commands[index - 1],
        GCodeCommand::Raw {
            text: "M104 T1 S170 ;cooldown".to_string()
        },
        "tool 1 with idle_temperature 170 must use the absolute branch"
    );
}

// ============================================================================
// AC-5: multi-step preheat backtrace timing and `;cooldown` suppression
// ============================================================================

/// Canonical `ExportLines::insert_lines` / `Backtrace::time_step` and
/// `process_line_T` (`GCodeProcessor.cpp`): a 2-step 30 s backtrace has
/// thresholds 75 s and 60 s before the toolchange at 90 s, inserts preheat
/// lines at the crossing anchors (70 s and 60 s), replaces the `;cooldown`
/// line at 70 s with `; removed M104`, and selects the initial-layer temp on
/// layer 1.
#[test]
fn preheat_backtrace_multi_step_and_cooldown_removal() {
    let settings = OozeSettings {
        enabled: true,
        standby_temperature_delta: -5,
        preheat_time: 30.0,
        preheat_steps: 2,
    };
    let base_commands = vec![
        GCodeCommand::Raw {
            text: ";LAYER_CHANGE".to_string(),
        },
        GCodeCommand::Raw {
            text: ";LAYER_CHANGE".to_string(),
        },
        GCodeCommand::Raw {
            text: "G1 X10.0 Y0.0 E0.5 F1200".to_string(),
        },
        GCodeCommand::Raw {
            text: "M104 T0 S150 ;cooldown".to_string(),
        },
        GCodeCommand::Raw {
            text: "G1 X20.0 Y0.0 E1.0 F1200".to_string(),
        },
        GCodeCommand::ToolChange {
            after_entity_index: 0,
            from: 1,
            to: 0,
        },
    ];
    let base_elapsed = vec![0.0, 0.0, 60.0, 70.0, 80.0, 90.0];
    let mut commands = base_commands.clone();
    let mut elapsed = base_elapsed.clone();
    inject_ooze_preheat(
        &mut commands,
        &mut elapsed,
        &settings,
        2,
        GcodeFlavor::Marlin,
        |tool, on_first| match (tool, on_first) {
            (0, true) => Some(205),
            (0, false) => Some(215),
            _ => None,
        },
    );
    assert_eq!(
        preheat_texts(&commands),
        vec![
            "M104 T0 S215 ; preheat T0 time: 30s".to_string(),
            "M104 T0 S215 ; preheat T0 time: 20s".to_string(),
        ],
        "two preheat lines at the 60 s and 70 s anchors, each with the rounded elapsed diff"
    );
    let raws = raw_texts(&commands);
    assert_eq!(
        raws.iter()
            .filter(|text| text.as_str() == "; removed M104")
            .count(),
        1,
        "the in-window ;cooldown line at 70 s must be replaced exactly once: {raws:?}"
    );
    assert!(
        !raws.iter().any(|text| text.contains("cooldown")),
        "no ;cooldown marker may survive inside the backtrace window: {raws:?}"
    );
    assert_eq!(
        elapsed.len(),
        commands.len(),
        "elapsed must stay 1:1 with commands after splicing"
    );
    assert_eq!(
        elapsed.last().copied(),
        Some(90.0),
        "spliced preheat timestamps must not extend the timeline past the original last command"
    );

    // Layer 1 (`current_layer_num == 1` after the first `;LAYER_CHANGE`):
    // the same stream uses `nozzle_temperature_initial_layer` (205).
    let mut layer_one_commands = vec![
        GCodeCommand::Raw {
            text: ";LAYER_CHANGE".to_string(),
        },
        GCodeCommand::Raw {
            text: "G1 X10.0 Y0.0 E0.5 F1200".to_string(),
        },
        GCodeCommand::Raw {
            text: "M104 T0 S150 ;cooldown".to_string(),
        },
        GCodeCommand::Raw {
            text: "G1 X20.0 Y0.0 E1.0 F1200".to_string(),
        },
        GCodeCommand::ToolChange {
            after_entity_index: 0,
            from: 1,
            to: 0,
        },
    ];
    let mut layer_one_elapsed = vec![0.0, 60.0, 70.0, 80.0, 90.0];
    inject_ooze_preheat(
        &mut layer_one_commands,
        &mut layer_one_elapsed,
        &settings,
        2,
        GcodeFlavor::Marlin,
        |tool, on_first| match (tool, on_first) {
            (0, true) => Some(205),
            (0, false) => Some(215),
            _ => None,
        },
    );
    assert_eq!(
        preheat_texts(&layer_one_commands),
        vec![
            "M104 T0 S205 ; preheat T0 time: 30s".to_string(),
            "M104 T0 S205 ; preheat T0 time: 20s".to_string(),
        ],
        "layer 1 must preheat to nozzle_temperature_initial_layer"
    );

    // `inject_m73` timestamps stay identical to a non-preheat control run
    // because the splice copies each anchor's timestamp into `elapsed`.
    let mut control_commands = vec![
        GCodeCommand::Raw {
            text: ";LAYER_CHANGE".to_string(),
        },
        GCodeCommand::Raw {
            text: "G1 X10.0 Y0.0 E0.5 F1200".to_string(),
        },
        GCodeCommand::Raw {
            text: "M104 T0 S150 ;cooldown".to_string(),
        },
        GCodeCommand::Raw {
            text: "G1 X20.0 Y0.0 E1.0 F1200".to_string(),
        },
        GCodeCommand::ToolChange {
            after_entity_index: 0,
            from: 1,
            to: 0,
        },
        GCodeCommand::Raw {
            text: ";LAYER_CHANGE".to_string(),
        },
        GCodeCommand::Raw {
            text: "G1 X30.0 Y0.0 E1.5 F1200".to_string(),
        },
    ];
    let control_elapsed = vec![0.0, 60.0, 70.0, 80.0, 90.0, 100.0, 110.0];
    let mut treated_commands = control_commands.clone();
    let mut treated_elapsed = control_elapsed.clone();
    inject_ooze_preheat(
        &mut treated_commands,
        &mut treated_elapsed,
        &settings,
        2,
        GcodeFlavor::Marlin,
        |tool, on_first| match (tool, on_first) {
            (0, true) => Some(205),
            (0, false) => Some(215),
            _ => None,
        },
    );
    assert!(
        !preheat_texts(&treated_commands).is_empty(),
        "the treated M73 control stream must actually receive preheat lines"
    );
    let mut control_ir = GCodeIR {
        commands: std::mem::take(&mut control_commands),
        ..Default::default()
    };
    let mut treated_ir = GCodeIR {
        commands: std::mem::take(&mut treated_commands),
        ..Default::default()
    };
    slicer_gcode::inject_m73(&mut control_ir, &control_elapsed);
    slicer_gcode::inject_m73(&mut treated_ir, &treated_elapsed);
    let m73_lines = |ir: &GCodeIR| -> Vec<String> {
        ir.commands
            .iter()
            .filter_map(|command| match command {
                GCodeCommand::Raw { text } if text.starts_with("M73 ") => Some(text.clone()),
                _ => None,
            })
            .collect()
    };
    assert_eq!(
        m73_lines(&treated_ir),
        m73_lines(&control_ir),
        "M73 timestamps must be byte-identical with and without preheat insertion"
    );
}

// ============================================================================
// AC-6: backtrace barrier stops
// ============================================================================

/// Canonical `ExportLines::insert_lines` stops without inserting when the
/// reverse walk sees a start barrier (`G28` / `G29` / `PRINT_START` /
/// `START_PRINT`), an earlier toolchange to the same tool, or runs past the
/// first cached line (`m_lines.rend()`).
#[test]
fn preheat_backtrace_barriers() {
    let settings = OozeSettings {
        enabled: true,
        standby_temperature_delta: -5,
        preheat_time: 30.0,
        preheat_steps: 1,
    };
    let temperatures = |tool: u32, _on_first: bool| (tool == 0).then_some(215_i64);

    for barrier in [
        "G28 X0 Y0",
        "G29",
        "PRINT_START BED=60",
        "START_PRINT",
        "start_print",
    ] {
        let mut commands = vec![
            GCodeCommand::Raw {
                text: ";LAYER_CHANGE".to_string(),
            },
            GCodeCommand::Raw {
                text: barrier.to_string(),
            },
            GCodeCommand::Raw {
                text: "G1 X10.0 Y0.0 E0.5 F1200".to_string(),
            },
            GCodeCommand::ToolChange {
                after_entity_index: 0,
                from: 1,
                to: 0,
            },
        ];
        let mut elapsed = vec![0.0, 80.0, 85.0, 90.0];
        let original = commands.clone();
        inject_ooze_preheat(
            &mut commands,
            &mut elapsed,
            &settings,
            2,
            GcodeFlavor::Marlin,
            temperatures,
        );
        assert!(
            preheat_texts(&commands).is_empty(),
            "barrier {barrier:?} must stop the backtrace without inserting"
        );
        assert_eq!(
            commands, original,
            "barrier {barrier:?} must leave the command stream untouched"
        );
    }

    // A previous ToolChange targeting the same tool stops the backtrace.
    let mut commands = vec![
        GCodeCommand::Raw {
            text: ";LAYER_CHANGE".to_string(),
        },
        GCodeCommand::ToolChange {
            after_entity_index: 0,
            from: 1,
            to: 0,
        },
        GCodeCommand::Raw {
            text: "G1 X10.0 Y0.0 E0.5 F1200".to_string(),
        },
        GCodeCommand::ToolChange {
            after_entity_index: 1,
            from: 1,
            to: 0,
        },
    ];
    let mut elapsed = vec![0.0, 80.0, 85.0, 90.0];
    let original = commands.clone();
    inject_ooze_preheat(
        &mut commands,
        &mut elapsed,
        &settings,
        2,
        GcodeFlavor::Marlin,
        temperatures,
    );
    assert!(
        preheat_texts(&commands).is_empty(),
        "a previous ToolChange targeting the same tool must stop the backtrace"
    );
    assert_eq!(commands, original);

    // Negative control: a previous ToolChange to a different tool does not
    // stop the walk, so the same stream inserts a preheat line.
    let mut different_tool = vec![
        GCodeCommand::Raw {
            text: ";LAYER_CHANGE".to_string(),
        },
        GCodeCommand::ToolChange {
            after_entity_index: 0,
            from: 0,
            to: 1,
        },
        GCodeCommand::Raw {
            text: "G1 X10.0 Y0.0 E0.5 F1200".to_string(),
        },
        GCodeCommand::ToolChange {
            after_entity_index: 1,
            from: 1,
            to: 0,
        },
    ];
    let mut different_elapsed = vec![0.0, 80.0, 85.0, 90.0];
    inject_ooze_preheat(
        &mut different_tool,
        &mut different_elapsed,
        &settings,
        2,
        GcodeFlavor::Marlin,
        temperatures,
    );
    assert_eq!(
        preheat_texts(&different_tool).len(),
        1,
        "a previous ToolChange to a different tool must not stop the backtrace"
    );

    // Stream start: when `t_now` is earlier than the backtrace window the walk
    // reaches past index 0 (`m_lines.rend()`) and inserts nothing.
    let mut commands = vec![
        GCodeCommand::Raw {
            text: ";LAYER_CHANGE".to_string(),
        },
        GCodeCommand::ToolChange {
            after_entity_index: 0,
            from: 1,
            to: 0,
        },
    ];
    let mut elapsed = vec![0.0, 10.0];
    let original = commands.clone();
    inject_ooze_preheat(
        &mut commands,
        &mut elapsed,
        &settings,
        2,
        GcodeFlavor::Marlin,
        temperatures,
    );
    assert!(
        preheat_texts(&commands).is_empty(),
        "walking past the first cached line must not insert"
    );
    assert_eq!(commands, original);

    // Direct predicate checks for the helper semantics.
    assert!(is_start_barrier(&GCodeCommand::Raw {
        text: "g28".to_string()
    }));
    assert!(!is_start_barrier(&GCodeCommand::Raw {
        text: "G1 X0".to_string()
    }));
    assert!(cooldown_matches_tool("M104 T0 S150 ;cooldown", 0));
    assert!(!cooldown_matches_tool("M104 T1 S150 ;cooldown", 0));
    assert!(cooldown_matches_tool("G10 P1 S170 ;cooldown", 1));
    assert!(!cooldown_matches_tool("M104 T1 S170", 1));
    assert!(!cooldown_matches_tool("M109 T0 S200 ;cooldown", 0));
}

// ============================================================================
// AC-N2: `ooze_prevention = false` silence
// ============================================================================

/// Canonical `init_ooze_prevention` (`GCode.cpp`): the disabled key must keep
/// every standby/preheat/removal path silent even with non-default companion
/// values.
#[test]
fn ooze_disabled_is_silent() {
    let tool_pairs = standby_tool_pairs(false);
    let mut resolved = ResolvedConfig::default();
    resolved
        .extensions
        .insert("ooze_prevention".to_string(), ConfigValue::Bool(false));
    resolved.extensions.insert(
        "standby_temperature_delta".to_string(),
        ConfigValue::Int(-50),
    );
    resolved
        .extensions
        .insert("preheat_time".to_string(), ConfigValue::Float(60.0));
    resolved
        .extensions
        .insert("preheat_steps".to_string(), ConfigValue::Int(3));
    let emitter = DefaultGCodeEmitter::new("packet-71-ooze-disabled".to_string())
        .with_resolved_config(resolved)
        .with_tool_configs(with_tool_pairs(&tool_pairs));
    let commands = emitter
        .emit_gcode(&[
            layer(0, 0.2, &[0, 1], 1),
            layer(1, 0.4, &[1, 0], 3),
            layer(2, 0.6, &[0], 5),
        ])
        .expect("disabled ooze emission must succeed")
        .commands;
    let toolchanges = commands
        .iter()
        .filter(|command| matches!(command, GCodeCommand::ToolChange { .. }))
        .count();
    assert!(
        toolchanges > 0,
        "the fixture must emit at least one ToolChange for silence to be meaningful"
    );
    let raws = raw_texts(&commands);
    assert!(
        !raws.iter().any(|text| text.contains(";cooldown")),
        "disabled ooze must not emit ;cooldown: {raws:?}"
    );
    assert!(
        !raws.iter().any(|text| text.contains("; preheat T")),
        "disabled ooze must not emit ; preheat: {raws:?}"
    );
    assert!(
        !raws.iter().any(|text| text == "; removed M104"),
        "disabled ooze must not emit ; removed M104: {raws:?}"
    );
    let blocking = commands
        .iter()
        .filter(|command| matches!(command, GCodeCommand::Temperature { wait: true, .. }))
        .count();
    assert_eq!(
        blocking, 0,
        "disabled ooze must not emit any blocking post_toolchange restore"
    );
}

// ============================================================================
// AC-N3: both `standby_temperature_delta = 0` and `idle_temperature = 0`
// ============================================================================

/// Canonical `OozePrevention::pre_toolchange` (neither the delta nor the
/// absolute branch fires) and `post_toolchange` (`standby_temperature_delta
/// == 0`): both emit nothing.
#[test]
fn zero_delta_and_zero_idle_is_silent() {
    let tool_pairs = standby_tool_pairs(false);
    let emitter = standby_emitter(0, 0.0, &tool_pairs);
    let commands = emitter
        .emit_gcode(&[layer(0, 0.2, &[0, 1], 1), layer(1, 0.4, &[1, 0], 3)])
        .expect("zero delta/idle emission must succeed")
        .commands;
    let toolchanges = commands
        .iter()
        .filter(|command| matches!(command, GCodeCommand::ToolChange { .. }))
        .count();
    assert!(
        toolchanges > 0,
        "the fixture must emit at least one ToolChange for silence to be meaningful"
    );
    let raws = raw_texts(&commands);
    assert!(
        !raws.iter().any(|text| text.contains(";cooldown")),
        "zero delta and zero idle must not emit ;cooldown: {raws:?}"
    );
    assert!(
        !raws.iter().any(|text| text.contains("; preheat T")),
        "preheat_time 0 must not emit ; preheat: {raws:?}"
    );
    let blocking = commands
        .iter()
        .filter(|command| matches!(command, GCodeCommand::Temperature { wait: true, .. }))
        .count();
    assert_eq!(
        blocking, 0,
        "zero delta and zero idle must not emit any pre/post toolchange temperature"
    );
}

// ============================================================================
// AC-N4: preheat gate negatives
// ============================================================================

/// Canonical `GCodeProcessor::apply_config` gate:
/// `ooze_prevention && preheat_time > 0 && filament_count > 1`.
#[test]
fn preheat_gate_negatives() {
    let settings = |preheat_time: f64| OozeSettings {
        enabled: true,
        standby_temperature_delta: -5,
        preheat_time,
        preheat_steps: 2,
    };
    let base_commands = vec![
        GCodeCommand::Raw {
            text: ";LAYER_CHANGE".to_string(),
        },
        GCodeCommand::Raw {
            text: "G1 X10.0 Y0.0 E0.5 F1200".to_string(),
        },
        GCodeCommand::Raw {
            text: "G1 X20.0 Y0.0 E1.0 F1200".to_string(),
        },
        GCodeCommand::ToolChange {
            after_entity_index: 0,
            from: 1,
            to: 0,
        },
    ];
    let base_elapsed = vec![0.0, 60.0, 80.0, 90.0];
    let temperatures = |tool: u32, _on_first: bool| (tool == 0).then_some(215_i64);

    // Positive control: the same stream does emit preheat lines when enabled.
    let mut positive_commands = base_commands.clone();
    let mut positive_elapsed = base_elapsed.clone();
    inject_ooze_preheat(
        &mut positive_commands,
        &mut positive_elapsed,
        &settings(30.0),
        2,
        GcodeFlavor::Marlin,
        temperatures,
    );
    assert!(
        !preheat_texts(&positive_commands).is_empty(),
        "positive control must emit preheat lines so the negative cases are not vacuous"
    );

    for (preheat_time, filament_count) in [(0.0, 2), (30.0, 1), (30.0, 0)] {
        let mut commands = base_commands.clone();
        let mut elapsed = base_elapsed.clone();
        inject_ooze_preheat(
            &mut commands,
            &mut elapsed,
            &settings(preheat_time),
            filament_count,
            GcodeFlavor::Marlin,
            temperatures,
        );
        assert!(
            preheat_texts(&commands).is_empty(),
            "preheat_time={preheat_time}, filament_count={filament_count} must emit zero preheat lines"
        );
        assert_eq!(
            commands, base_commands,
            "preheat_time={preheat_time}, filament_count={filament_count} must leave commands untouched"
        );
        assert_eq!(
            elapsed, base_elapsed,
            "preheat_time={preheat_time}, filament_count={filament_count} must leave elapsed untouched"
        );
    }
}

/// Direct `active_nozzle_temp` oracle (`OozePrevention::_get_temp`): first
/// layer, absent, and zero other-layers values all select the initial-layer
/// temperature; a positive other-layers value wins on later layers.
#[test]
fn active_nozzle_temp_selects_initial_or_other_by_layer() {
    assert_eq!(active_nozzle_temp(true, Some(215), Some(205)), Some(205));
    assert_eq!(active_nozzle_temp(false, Some(0), Some(230)), Some(230));
    assert_eq!(active_nozzle_temp(false, None, Some(230)), Some(230));
    assert_eq!(active_nozzle_temp(false, Some(215), Some(205)), Some(215));
    assert_eq!(active_nozzle_temp(true, Some(215), None), None);
    // Direct post_toolchange gate pins the Rule 4 bugfix branch conditions.
    assert_eq!(
        post_toolchange_command(1, 170, 0, Some(240)),
        Some(GCodeCommand::Temperature {
            tool: 1,
            celsius: 240.0,
            wait: true
        })
    );
    assert_eq!(post_toolchange_command(1, 0, 0, Some(240)), None);
}
