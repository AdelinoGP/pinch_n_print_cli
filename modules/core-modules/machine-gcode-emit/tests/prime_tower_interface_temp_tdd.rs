//! Packet 03 (P02): prime-tower interface temperature, cooldown placement,
//! and `filament_cooling_before_tower` placeholder / cooling guard in
//! `machine-gcode-emit`.
//!
//! Oracles:
//! - `GCode.cpp::GCode::set_extruder` / `WipeTowerIntegration::append_tcr` /
//!   `append_tcr2` (`filament_tower_interface_print_temp`, `-1` →
//!   `nozzle_temperature_range_high`, `filament_cooling_before_tower` vector
//!   zeroing on contact / layer 0).
//! - `WipeTower2.cpp::tool_change` (interface `M109`, `!wait_for_temp_on_wipe_tower`
//!   guard, `enable_tower_interface_cooldown_during_tower` before-vs-after the
//!   wipe run).
//! - `WipeTower.cpp::toolchange_wipe_new` (`should_heating` guard).

#![allow(missing_docs)]

use std::collections::{BTreeMap, HashMap};

use machine_gcode_emit::MachineGcodeEmit;
use slicer_ir::{ConfigValue, ConfigView, ExtrusionRole, GCodeCommand};
use slicer_sdk::host::{with_tool_topology, ToolTopology};
use slicer_sdk::postpass_builders::GcodeOutputBuilder;
use slicer_sdk::postpass_types::GcodeOutputCommand;
use slicer_sdk::traits::PostpassModule;

fn two_tool_topology() -> ToolTopology {
    ToolTopology {
        tool_count: 2,
        extruder_count: 2,
        filament_map: vec![0, 1],
    }
}

fn build_view(root_pairs: &[(&str, ConfigValue)]) -> ConfigView {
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
    ConfigView::from_map(root).with_scoped_views(BTreeMap::new(), BTreeMap::new())
}

fn run_with(view: &ConfigView, commands: &[GCodeCommand]) -> GcodeOutputBuilder {
    let module = MachineGcodeEmit::from_config(view).expect("from_config must succeed");
    let mut output = GcodeOutputBuilder::new();
    with_tool_topology(two_tool_topology(), || {
        module
            .run_gcode_postprocess(commands, &mut output, view)
            .expect("run_gcode_postprocess must succeed")
    });
    output
}

#[derive(Debug, Clone, PartialEq)]
struct TempCmd {
    index: usize,
    tool: u32,
    celsius: f32,
    wait: bool,
}

fn temperature_commands(output: &GcodeOutputBuilder) -> Vec<TempCmd> {
    output
        .commands()
        .iter()
        .enumerate()
        .filter_map(|(index, command)| match command {
            GcodeOutputCommand::Command(GCodeCommand::Temperature {
                tool,
                celsius,
                wait,
            }) => Some(TempCmd {
                index,
                tool: *tool,
                celsius: *celsius,
                wait: *wait,
            }),
            _ => None,
        })
        .collect()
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

fn wipe_move(e: Option<f32>) -> GCodeCommand {
    GCodeCommand::Move {
        x: Some(10.0),
        y: Some(10.0),
        z: Some(0.4),
        e,
        f: Some(1800.0),
        role: ExtrusionRole::WipeTower,
    }
}

fn wipe_run_with_intervening_non_extruding() -> Vec<GCodeCommand> {
    vec![
        wipe_move(None),
        wipe_move(Some(0.1)),
        GCodeCommand::Comment {
            text: "path-optimization layer 0 regions=2 entities=4".to_string(),
        },
        wipe_move(None),
        GCodeCommand::Retract {
            length: 2.0,
            speed: 2400.0,
            mode: slicer_ir::RetractMode::Gcode,
        },
        wipe_move(Some(0.1)),
    ]
}

fn toolchange(from: u32, to: u32) -> GCodeCommand {
    GCodeCommand::ToolChange {
        after_entity_index: 0,
        from,
        to,
    }
}

fn wipe_move_indices(output: &GcodeOutputBuilder) -> Vec<usize> {
    output
        .commands()
        .iter()
        .enumerate()
        .filter_map(|(index, command)| match command {
            GcodeOutputCommand::Command(GCodeCommand::Move {
                role: ExtrusionRole::WipeTower,
                ..
            }) => Some(index),
            _ => None,
        })
        .collect()
}

fn interface_view(cooldown_during: bool, wait_for_temp: bool) -> ConfigView {
    build_view(&[
        ("enable_tower_interface_features", ConfigValue::Bool(true)),
        (
            "enable_tower_interface_cooldown_during_tower",
            ConfigValue::Bool(cooldown_during),
        ),
        (
            "wait_for_temp_on_wipe_tower",
            ConfigValue::Bool(wait_for_temp),
        ),
        (
            "nozzle_temperature",
            ConfigValue::List(vec![ConfigValue::Int(210), ConfigValue::Int(220)]),
        ),
        (
            "filament_tower_interface_print_temp",
            ConfigValue::List(vec![ConfigValue::Int(250), ConfigValue::Int(260)]),
        ),
    ])
}

/// AC-8: interface M109 + cooldown M104 placement relative to the wipe-tower
/// run, per tool, without splitting on intervening non-extruding moves.
#[test]
fn interface_temperature_and_cooldown_placement() {
    // Cooldown during tower (true): M109 250 then M104 210 immediately before
    // the first WipeTower move of the tool-0 run.
    let during_view = interface_view(true, false);
    let commands = [layer_markers(2), wipe_run_with_intervening_non_extruding()].concat();
    let during_output = run_with(&during_view, &commands);
    let temps = temperature_commands(&during_output);
    assert_eq!(
        temps.len(),
        2,
        "one M109 + one cooldown M104 for the whole run, got {temps:?}"
    );
    assert_eq!(
        (temps[0].tool, temps[0].celsius, temps[0].wait),
        (0, 250.0, true),
        "interface wait must precede cooldown"
    );
    assert_eq!(
        (temps[1].tool, temps[1].celsius, temps[1].wait),
        (0, 210.0, false),
        "cooldown targets base_temp 210"
    );
    let wipes = wipe_move_indices(&during_output);
    assert!(wipes.len() >= 4, "all wipe moves are re-emitted");
    assert!(
        temps[0].index < wipes[0] && temps[1].index < wipes[0],
        "cooldown_during_tower=true places both commands before the first wipe move: temps={temps:?} wipes={wipes:?}"
    );

    // Cooldown after tower (default false): M109 before the run, M104 after
    // the run's last move.
    let after_view = interface_view(false, false);
    let after_output = run_with(&after_view, &commands);
    let after_temps = temperature_commands(&after_output);
    assert_eq!(
        after_temps.len(),
        2,
        "intervening non-extruding move + retract must not split the run: got {after_temps:?}"
    );
    let after_wipes = wipe_move_indices(&after_output);
    let last_wipe = *after_wipes.last().expect("wipe moves re-emitted");
    assert_eq!(
        (
            after_temps[0].tool,
            after_temps[0].celsius,
            after_temps[0].wait
        ),
        (0, 250.0, true)
    );
    assert!(
        after_temps[0].index < after_wipes[0],
        "interface M109 must precede the run"
    );
    assert_eq!(
        (
            after_temps[1].tool,
            after_temps[1].celsius,
            after_temps[1].wait
        ),
        (0, 210.0, false)
    );
    assert!(
        after_temps[1].index > last_wipe,
        "cooldown_during_tower=false places M104 after the run's last move"
    );

    // Tool 1 reads its own per-tool nozzle_temperature 220 and interface temp
    // 260 after ToolChange(0 -> 1).
    let mut tool1_commands = layer_markers(2);
    tool1_commands.push(toolchange(0, 1));
    tool1_commands.extend(wipe_run_with_intervening_non_extruding());
    let tool1_output = run_with(&during_view, &tool1_commands);
    let tool1_temps = temperature_commands(&tool1_output);
    assert_eq!(tool1_temps.len(), 2, "tool 1 run temps: {tool1_temps:?}");
    assert_eq!(
        (
            tool1_temps[0].tool,
            tool1_temps[0].celsius,
            tool1_temps[0].wait
        ),
        (1, 260.0, true)
    );
    assert_eq!(
        (
            tool1_temps[1].tool,
            tool1_temps[1].celsius,
            tool1_temps[1].wait
        ),
        (1, 220.0, false)
    );

    // wait_for_temp_on_wipe_tower=true delegates the blocking wait to packet
    // 20's park wait (which resolves to the interface temperature), suppresses
    // the duplicate packet-03 wait:true, and keeps the cooldown wait:false.
    let wait_view = interface_view(true, true);
    let mut wait_commands = layer_markers(2);
    wait_commands.push(toolchange(1, 0));
    wait_commands.extend(wipe_run_with_intervening_non_extruding());
    let wait_output = run_with(&wait_view, &wait_commands);
    let wait_temps = temperature_commands(&wait_output);
    let wait_true: Vec<&TempCmd> = wait_temps.iter().filter(|cmd| cmd.wait).collect();
    let cooldown: Vec<&TempCmd> = wait_temps
        .iter()
        .filter(|cmd| !cmd.wait && cmd.celsius == 210.0)
        .collect();
    assert_eq!(
        wait_true.len(),
        1,
        "duplicate wait:true must be suppressed, leaving only packet 20's park wait: {wait_temps:?}"
    );
    assert_eq!(
        (wait_true[0].tool, wait_true[0].celsius, wait_true[0].wait),
        (0, 250.0, true),
        "park wait must block for the interface temperature"
    );
    assert_eq!(
        cooldown.len(),
        1,
        "cooldown wait:false must remain emitted: {wait_temps:?}"
    );
    assert_eq!(
        (cooldown[0].tool, cooldown[0].celsius, cooldown[0].wait),
        (0, 210.0, false)
    );
}

/// AC-9: `filament_tower_interface_print_temp = -1` resolves to
/// `nozzle_temperature_range_high(tool)`; equal to `nozzle_temperature` emits
/// nothing.
#[test]
fn interface_temp_sentinel_resolves_to_nozzle_range_high() {
    let view = build_view(&[
        ("enable_tower_interface_features", ConfigValue::Bool(true)),
        (
            "nozzle_temperature",
            ConfigValue::List(vec![ConfigValue::Int(200), ConfigValue::Int(200)]),
        ),
        (
            "filament_tower_interface_print_temp",
            ConfigValue::List(vec![ConfigValue::Int(-1), ConfigValue::Int(-1)]),
        ),
        (
            "nozzle_temperature_range_high",
            ConfigValue::List(vec![ConfigValue::Int(245), ConfigValue::Int(270)]),
        ),
    ]);
    let mut commands = layer_markers(2);
    commands.push(wipe_move(None));
    commands.push(wipe_move(Some(0.1)));
    commands.push(toolchange(0, 1));
    commands.push(wipe_move(None));
    commands.push(wipe_move(Some(0.1)));
    let output = run_with(&view, &commands);
    let wait_temps: Vec<TempCmd> = temperature_commands(&output)
        .into_iter()
        .filter(|cmd| cmd.wait)
        .collect();
    assert_eq!(
        wait_temps.len(),
        2,
        "one interface M109 per tool run: {wait_temps:?}"
    );
    assert_eq!(
        (
            wait_temps[0].tool,
            wait_temps[0].celsius,
            wait_temps[0].wait
        ),
        (0, 245.0, true),
        "tool 0 sentinel -1 resolves to its range high 245"
    );
    assert_eq!(
        (
            wait_temps[1].tool,
            wait_temps[1].celsius,
            wait_temps[1].wait
        ),
        (1, 270.0, true),
        "tool 1 sentinel -1 resolves to its range high 270"
    );

    // range_high == nozzle_temperature -> interface_temp == base_temp -> zero
    // commands.
    let equal_view = build_view(&[
        ("enable_tower_interface_features", ConfigValue::Bool(true)),
        (
            "nozzle_temperature",
            ConfigValue::List(vec![ConfigValue::Int(200), ConfigValue::Int(200)]),
        ),
        (
            "filament_tower_interface_print_temp",
            ConfigValue::List(vec![ConfigValue::Int(-1), ConfigValue::Int(-1)]),
        ),
        (
            "nozzle_temperature_range_high",
            ConfigValue::List(vec![ConfigValue::Int(200), ConfigValue::Int(200)]),
        ),
    ]);
    let equal_output = run_with(&equal_view, &commands);
    assert!(
        temperature_commands(&equal_output).is_empty(),
        "interface_temp == base_temp must emit zero Temperature commands, got {:?}",
        temperature_commands(&equal_output)
    );
}

/// AC-10: `filament_cooling_before_tower` dual read — template placeholder
/// (scalar and index-0 forms) and the post-first-layer M104 cooling guard.
#[test]
fn filament_cooling_before_tower_placeholder_and_m104_guard() {
    let cooling_list = ConfigValue::List(vec![ConfigValue::Float(12.0), ConfigValue::Float(0.0)]);
    // PrintStart template: scalar uses index 0 (12); index 1 is 0.
    let start_view = build_view(&[
        (
            "machine_start_gcode",
            ConfigValue::String(
                "C=[filament_cooling_before_tower] V=[filament_cooling_before_tower[1]]".into(),
            ),
        ),
        ("filament_cooling_before_tower", cooling_list.clone()),
    ]);
    let start_raws = raw_texts(&run_with(&start_view, &[wipe_move(None)]));
    assert!(
        start_raws.contains(&"C=12 V=0".to_string()),
        "machine_start_gcode must render [filament_cooling_before_tower]=12 and [1]=0, got {start_raws:?}"
    );

    // FilamentChange template: zeroed on layer 1 or when interface features
    // are on; raw per-tool values on layer 2 with the gate off.
    let change_template = "C=[filament_cooling_before_tower] V=[filament_cooling_before_tower[0]] W=[filament_cooling_before_tower[1]]";
    let layer1_view = build_view(&[
        (
            "change_filament_gcode",
            ConfigValue::String(change_template.into()),
        ),
        ("filament_cooling_before_tower", cooling_list.clone()),
    ]);
    let mut layer1_commands = layer_markers(1);
    layer1_commands.push(toolchange(0, 1));
    let layer1_raws = raw_texts(&run_with(&layer1_view, &layer1_commands));
    assert!(
        layer1_raws.contains(&"C=0 V=0 W=0".to_string()),
        "layer 1 FilamentChange must zero every cooling placeholder, got {layer1_raws:?}"
    );

    let interface_on_view = build_view(&[
        (
            "change_filament_gcode",
            ConfigValue::String(change_template.into()),
        ),
        ("filament_cooling_before_tower", cooling_list.clone()),
        ("enable_tower_interface_features", ConfigValue::Bool(true)),
    ]);
    let mut layer2_commands = layer_markers(2);
    layer2_commands.push(toolchange(0, 1));
    let interface_on_raws = raw_texts(&run_with(&interface_on_view, &layer2_commands));
    assert!(
        interface_on_raws.contains(&"C=0 V=0 W=0".to_string()),
        "enable_tower_interface_features=true must zero cooling placeholders on layer 2, got {interface_on_raws:?}"
    );

    let layer2_view = build_view(&[
        (
            "change_filament_gcode",
            ConfigValue::String(change_template.into()),
        ),
        ("filament_cooling_before_tower", cooling_list.clone()),
    ]);
    let layer2_raws = raw_texts(&run_with(&layer2_view, &layer2_commands));
    assert!(
        layer2_raws.contains(&"C=12 V=12 W=0".to_string()),
        "layer 2 with the gate off must render raw per-tool cooling values, got {layer2_raws:?}"
    );

    // M104 guard: layer >= 2, gate off, cooling > 0.0 at run entry.
    let guard_view = build_view(&[
        (
            "nozzle_temperature",
            ConfigValue::List(vec![ConfigValue::Int(210), ConfigValue::Int(220)]),
        ),
        ("filament_cooling_before_tower", cooling_list.clone()),
    ]);
    let mut tool0_commands = layer_markers(2);
    tool0_commands.push(wipe_move(None));
    tool0_commands.push(wipe_move(Some(0.1)));
    let tool0_output = run_with(&guard_view, &tool0_commands);
    let tool0_temps = temperature_commands(&tool0_output);
    assert_eq!(
        tool0_temps.len(),
        1,
        "tool 0 cooling=12 emits one run-entry M104: {tool0_temps:?}"
    );
    let first_wipe = wipe_move_indices(&tool0_output)[0];
    assert_eq!(
        (
            tool0_temps[0].tool,
            tool0_temps[0].celsius,
            tool0_temps[0].wait
        ),
        (0, 210.0, false)
    );
    assert!(
        tool0_temps[0].index < first_wipe,
        "cooling M104 must sit at run entry before the first wipe move"
    );

    // Tool 1 has cooling 0.0 -> emits nothing.
    let mut tool1_commands = layer_markers(2);
    tool1_commands.push(toolchange(0, 1));
    tool1_commands.push(wipe_move(None));
    tool1_commands.push(wipe_move(Some(0.1)));
    let tool1_output = run_with(&guard_view, &tool1_commands);
    assert!(
        temperature_commands(&tool1_output).is_empty(),
        "tool 1 cooling=0.0 must emit nothing, got {:?}",
        temperature_commands(&tool1_output)
    );

    // First layer suppresses the guard even with cooling > 0.0.
    let mut layer1_run = layer_markers(1);
    layer1_run.push(wipe_move(None));
    layer1_run.push(wipe_move(Some(0.1)));
    let layer1_run_output = run_with(&guard_view, &layer1_run);
    assert!(
        temperature_commands(&layer1_run_output).is_empty(),
        "layer 1 must suppress the cooling_before_tower M104, got {:?}",
        temperature_commands(&layer1_run_output)
    );
}

/// AC-N2: a stream with zero `ExtrusionRole::WipeTower` moves emits zero
/// `Temperature` commands from this logic even with the interface gates on.
#[test]
fn no_tower_moves_emit_no_interface_or_cooling_temperatures() {
    let view = build_view(&[
        ("enable_tower_interface_features", ConfigValue::Bool(true)),
        (
            "enable_tower_interface_cooldown_during_tower",
            ConfigValue::Bool(true),
        ),
        (
            "filament_tower_interface_print_temp",
            ConfigValue::List(vec![ConfigValue::Int(250), ConfigValue::Int(250)]),
        ),
        (
            "nozzle_temperature",
            ConfigValue::List(vec![ConfigValue::Int(210), ConfigValue::Int(220)]),
        ),
        (
            "filament_cooling_before_tower",
            ConfigValue::List(vec![ConfigValue::Float(12.0), ConfigValue::Float(12.0)]),
        ),
    ]);
    let mut commands = layer_markers(2);
    commands.push(GCodeCommand::Move {
        x: Some(1.0),
        y: Some(2.0),
        z: Some(0.4),
        e: Some(0.1),
        f: Some(1800.0),
        role: ExtrusionRole::OuterWall,
    });
    commands.push(toolchange(0, 1));
    commands.push(GCodeCommand::Move {
        x: Some(3.0),
        y: Some(4.0),
        z: Some(0.4),
        e: Some(0.1),
        f: Some(1800.0),
        role: ExtrusionRole::OuterWall,
    });
    let output = run_with(&view, &commands);
    assert!(
        temperature_commands(&output).is_empty(),
        "no WipeTower moves must produce zero Temperature commands, got {:?}",
        temperature_commands(&output)
    );
}
