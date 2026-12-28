//! Packet 67 SEMM choreography tests for `machine-gcode-emit`.
//!
//! Oracles: `OrcaSlicerDocumented/src/libslic3r/GCode/WipeTower2.cpp`
//! (`WipeTower2::toolchange_Unload`, `toolchange_Load`, `tool_change`,
//! `wait_for_temp_enabled`) and `WipeTower.cpp` (`wait_command`,
//! `flush_planner_queue_command`).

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

fn base_map() -> HashMap<String, ConfigValue> {
    HashMap::from([
        (
            "bed_temperature_initial_layer_single".into(),
            ConfigValue::Int(60),
        ),
        (
            "nozzle_temperature_initial_layer".into(),
            ConfigValue::Int(200),
        ),
        ("enable_prime_tower".into(), ConfigValue::Bool(true)),
        (
            "single_extruder_multi_material".into(),
            ConfigValue::Bool(true),
        ),
        ("enable_filament_ramming".into(), ConfigValue::Bool(true)),
        ("cooling_tube_retraction".into(), ConfigValue::Float(91.5)),
        ("cooling_tube_length".into(), ConfigValue::Float(5.0)),
        ("parking_pos_retraction".into(), ConfigValue::Float(92.0)),
        ("extra_loading_move".into(), ConfigValue::Float(-2.0)),
        (
            "high_current_on_filament_swap".into(),
            ConfigValue::Bool(false),
        ),
        ("wipe_tower_x".into(), ConfigValue::Float(10.0)),
        ("prime_tower_width".into(), ConfigValue::Float(60.0)),
        ("line_width".into(), ConfigValue::Float(0.4)),
        ("travel_speed".into(), ConfigValue::Float(120.0)),
    ])
}

fn view(overrides: &[(&str, ConfigValue)], tool_views: BTreeMap<u32, ConfigView>) -> ConfigView {
    let mut root = base_map();
    for (key, value) in overrides {
        root.insert((*key).to_string(), value.clone());
    }
    ConfigView::from_map(root).with_scoped_views(tool_views, BTreeMap::new())
}

fn tool_view(pairs: &[(&str, ConfigValue)]) -> ConfigView {
    ConfigView::from_map(
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), v.clone()))
            .collect(),
    )
}

fn run(view: &ConfigView, commands: &[GCodeCommand]) -> GcodeOutputBuilder {
    let module = MachineGcodeEmit::from_config(view).expect("from_config must succeed");
    let mut output = GcodeOutputBuilder::new();
    with_tool_topology(two_tool_topology(), || {
        module
            .run_gcode_postprocess(commands, &mut output, view)
            .expect("run_gcode_postprocess must succeed")
    });
    output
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

fn wipe_move() -> GCodeCommand {
    GCodeCommand::Move {
        x: Some(11.0),
        y: Some(10.2),
        z: Some(0.2),
        e: Some(0.1),
        f: Some(1800.0),
        role: ExtrusionRole::WipeTower,
    }
}

fn toolchange(from: u32, to: u32) -> GCodeCommand {
    GCodeCommand::ToolChange {
        after_entity_index: 0,
        from,
        to,
    }
}

fn stream(from: u32, to: u32) -> Vec<GCodeCommand> {
    vec![toolchange(from, to), wipe_move(), wipe_move()]
}

fn approx(actual: f32, expected: f32, tol: f32) -> bool {
    (actual - expected).abs() <= tol
}

fn retracts(output: &GcodeOutputBuilder) -> Vec<(f32, f32)> {
    output
        .commands()
        .iter()
        .filter_map(|command| match command {
            GcodeOutputCommand::Command(GCodeCommand::Retract { length, speed, .. }) => {
                Some((*length, *speed))
            }
            _ => None,
        })
        .collect()
}

fn unretracts(output: &GcodeOutputBuilder) -> Vec<(f32, f32)> {
    output
        .commands()
        .iter()
        .filter_map(|command| match command {
            GcodeOutputCommand::Command(GCodeCommand::Unretract { length, speed, .. }) => {
                Some((*length, *speed))
            }
            _ => None,
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
struct MoveInfo {
    index: usize,
    x: f32,
    e: Option<f32>,
    f: Option<f32>,
}

/// Collect `ExtrusionRole::WipeTower` moves with their emitted relative-E
/// deltas (the serializer treats `Move.e` as an absolute-E anchor).
fn wipe_moves(output: &GcodeOutputBuilder) -> Vec<MoveInfo> {
    let mut e_acc = 0.0_f64;
    let mut moves = Vec::new();
    for (index, command) in output.commands().iter().enumerate() {
        let GcodeOutputCommand::Command(command) = command else {
            continue;
        };
        if let GCodeCommand::Move {
            x,
            e,
            f,
            role: ExtrusionRole::WipeTower,
            ..
        } = command
        {
            let delta = e.map(|absolute| {
                let difference = f64::from(absolute) - e_acc;
                e_acc = f64::from(absolute);
                difference as f32
            });
            moves.push(MoveInfo {
                index,
                x: x.unwrap_or(0.0),
                e: delta,
                f: *f,
            });
            continue;
        }
        match command {
            GCodeCommand::Move { e: Some(e), .. } => e_acc = f64::from(*e),
            GCodeCommand::Retract {
                length,
                mode: slicer_ir::RetractMode::Gcode,
                ..
            } => e_acc -= f64::from(*length),
            GCodeCommand::Unretract {
                length,
                mode: slicer_ir::RetractMode::Gcode,
                ..
            } => e_acc += f64::from(*length),
            _ => {}
        }
    }
    moves
}

fn is_original_wipe_move(movement: &MoveInfo) -> bool {
    approx(movement.x, 11.0, 1e-3) && movement.f.is_some_and(|f| approx(f, 1800.0, 1e-2))
}

fn semm_moves(output: &GcodeOutputBuilder) -> Vec<MoveInfo> {
    wipe_moves(output)
        .into_iter()
        .filter(|movement| !is_original_wipe_move(movement))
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

fn raw_index(output: &GcodeOutputBuilder, text: &str) -> Option<usize> {
    output.commands().iter().position(|command| {
        matches!(
            command,
            GcodeOutputCommand::Command(GCodeCommand::Raw { text: raw }) if raw == text
        )
    })
}

fn toolchange_index(output: &GcodeOutputBuilder) -> usize {
    output
        .commands()
        .iter()
        .position(|command| {
            matches!(
                command,
                GcodeOutputCommand::Command(GCodeCommand::ToolChange { .. })
            )
        })
        .expect("ToolChange must be re-emitted")
}

// ── AC-2: unload retraction ladder ─────────────────────────────────────────

#[test]
fn unload_retraction_ladder_at_defaults_scales_and_zero_tube() {
    const DEFAULTS: [(f32, f32); 4] = [
        (15.0, 6000.0),
        (55.3, 5400.0),
        (15.8, 2700.0),
        (7.9, 1620.0),
    ];

    let output = run(&view(&[], BTreeMap::new()), &stream(0, 1));
    let ladder = retracts(&output);
    assert_eq!(
        ladder.len(),
        5,
        "4 unload ladder retracts + park retract at defaults, got {ladder:?}"
    );
    for (index, (length, speed)) in DEFAULTS.iter().enumerate() {
        let (got_length, got_speed) = ladder[index];
        assert!(
            approx(got_length, *length, 1e-2) && approx(got_speed, *speed, 0.5),
            "ladder[{index}] expected ({length}, {speed}), got ({got_length}, {got_speed})"
        );
    }
    let (park_length, park_speed) = ladder[4];
    assert!(
        approx(park_length, -2.0, 1e-3) && approx(park_speed, 2000.0, 1e-3),
        "park retract expected (-2.0, 2000.0), got ({park_length}, {park_speed})"
    );

    // Tool 0 unloading_speed = 60 scales the three ladder feedrates for 0->1
    // while leaving lengths unchanged and tool 1 unaffected.
    let tool0_slow = BTreeMap::from([(
        0u32,
        tool_view(&[("filament_unloading_speed", ConfigValue::Float(60.0))]),
    )]);
    let scaled = run(&view(&[], tool0_slow.clone()), &stream(0, 1));
    let scaled_ladder = retracts(&scaled);
    for (index, (length, _speed)) in DEFAULTS.iter().enumerate() {
        let expected_speed = match index {
            0 => 6000.0,
            1 => 3600.0,
            2 => 1800.0,
            3 => 1080.0,
            _ => unreachable!(),
        };
        let (got_length, got_speed) = scaled_ladder[index];
        assert!(
            approx(got_length, *length, 1e-2) && approx(got_speed, expected_speed, 0.5),
            "tool 0 speed 60 ladder[{index}] expected ({length}, {expected_speed}), got ({got_length}, {got_speed})"
        );
    }
    let tool1_ladder = retracts(&run(&view(&[], tool0_slow), &stream(1, 0)));
    assert!(
        tool1_ladder[1].1.abs() - 5400.0 < 0.5,
        "tool 1 must keep the default 90 mm/s -> F5400, got {:?}",
        tool1_ladder
    );

    // Zero cooling-tube retraction and length omit the four-stage ladder;
    // only the park retract (92 - 0 - 0 / 2 = 92.0) remains.
    let zero_tube = run(
        &view(
            &[
                ("cooling_tube_retraction", ConfigValue::Float(0.0)),
                ("cooling_tube_length", ConfigValue::Float(0.0)),
            ],
            BTreeMap::new(),
        ),
        &stream(0, 1),
    );
    let zero_retracts = retracts(&zero_tube);
    assert_eq!(
        zero_retracts.len(),
        1,
        "zero tube settings must omit all four unload ladder retracts, got {zero_retracts:?}"
    );
    assert!(
        approx(zero_retracts[0].0, 92.0, 1e-3) && approx(zero_retracts[0].1, 2000.0, 1e-3),
        "only the parking retract remains: {zero_retracts:?}"
    );
}

// ── AC-3: cooling shuttle ──────────────────────────────────────────────────

#[test]
fn cooling_shuttle_accelerates_and_zero_cooling_moves_disables_it() {
    let output = run(
        &view(
            &[
                ("cooling_tube_length", ConfigValue::Float(5.0)),
                ("filament_cooling_moves", ConfigValue::Int(2)),
                ("filament_cooling_initial_speed", ConfigValue::Float(2.0)),
                ("filament_cooling_final_speed", ConfigValue::Float(5.0)),
            ],
            BTreeMap::new(),
        ),
        &stream(0, 1),
    );
    let cooling: Vec<MoveInfo> = semm_moves(&output)
        .into_iter()
        .filter(|movement| matches!(movement.e, Some(e) if approx(e.abs(), 5.0, 1e-3)))
        .collect();
    assert_eq!(
        cooling.len(),
        4,
        "2 cooling moves -> 4 strokes: {cooling:?}"
    );
    let expected_e = [5.0_f32, -5.0, 5.0, -5.0];
    // unload span xl = 10.4, xr = 69.6, x distance 59.2; speed_inc = 1.0;
    // filament speeds 2, 3, 4, 5 mm/s over 5 mm strokes -> x_speed = 59.2 /
    // (5 / s) = 11.84 * s, clamped to 50 mm/s.
    let expected_f = [1420.8_f32, 2131.2, 2841.6, 3000.0];
    let expected_x = [69.6_f32, 10.4, 69.6, 19.6];
    for (index, movement) in cooling.iter().enumerate() {
        assert!(
            approx(movement.e.unwrap(), expected_e[index], 1e-3),
            "cooling[{index}] E expected {}, got {:?}",
            expected_e[index],
            movement.e
        );
        assert!(
            approx(movement.f.unwrap(), expected_f[index], 0.2),
            "cooling[{index}] F expected {}, got {:?}",
            expected_f[index],
            movement.f
        );
        assert!(
            approx(movement.x, expected_x[index], 1e-2),
            "cooling[{index}] X expected {}, got {}",
            expected_x[index],
            movement.x
        );
    }

    let zero_moves = run(
        &view(
            &[
                ("cooling_tube_length", ConfigValue::Float(5.0)),
                ("filament_cooling_moves", ConfigValue::Int(0)),
                ("filament_cooling_initial_speed", ConfigValue::Float(2.0)),
                ("filament_cooling_final_speed", ConfigValue::Float(5.0)),
            ],
            BTreeMap::new(),
        ),
        &stream(0, 1),
    );
    assert!(
        semm_moves(&zero_moves)
            .iter()
            .all(|movement| !matches!(movement.e, Some(e) if approx(e.abs(), 5.0, 1e-3))),
        "filament_cooling_moves = 0 must emit zero cooling strokes"
    );
}

// ── AC-4: stamping between cooling moves ───────────────────────────────────

#[test]
fn stamping_between_cooling_moves_short_split_and_zero() {
    let stamping_view = |distance: f64| {
        view(
            &[
                ("filament_cooling_moves", ConfigValue::Int(2)),
                ("cooling_tube_length", ConfigValue::Float(5.0)),
                ("filament_cooling_initial_speed", ConfigValue::Float(2.0)),
                ("filament_cooling_final_speed", ConfigValue::Float(5.0)),
                ("filament_stamping_distance", ConfigValue::Float(distance)),
                ("filament_stamping_loading_speed", ConfigValue::Float(20.0)),
            ],
            BTreeMap::new(),
        )
    };

    // distance 1.0 -> stamping_dist_e = 1.0 + 2.5 = 3.5 <= 5: there-and-back.
    let short = run(&stamping_view(1.0), &stream(0, 1));
    let short_sequence: Vec<Option<f32>> = semm_moves(&short)
        .into_iter()
        .map(|movement| movement.e)
        .filter(|e| e.is_some_and(|value| !approx(value, 63.0, 0.5) && !approx(value, 9.0, 0.5)))
        .collect();
    let expected_sequence = [5.0_f32, -5.0, 1.75, 1.75, 5.0, -5.0];
    assert_eq!(
        short_sequence.len(),
        expected_sequence.len(),
        "stamping happens on i = 1 only, between the two cooling pairs: {short_sequence:?}"
    );
    for (index, (actual, expected)) in short_sequence
        .iter()
        .zip(expected_sequence.iter())
        .enumerate()
    {
        assert!(
            approx(actual.unwrap(), *expected, 1e-3),
            "sequence[{index}] expected {expected}, got {actual:?} (all: {short_sequence:?})"
        );
    }
    let stamping_moves: Vec<MoveInfo> = semm_moves(&short)
        .into_iter()
        .filter(|movement| movement.e.is_some_and(|e| approx(e, 1.75, 1e-3)))
        .collect();
    assert_eq!(stamping_moves.len(), 2);
    assert!(
        approx(stamping_moves[0].x, 20.9, 1e-2) && approx(stamping_moves[1].x, 10.4, 1e-2),
        "there-and-back endpoints: {:?}",
        stamping_moves
    );
    let stamping_retract: Vec<(f32, f32)> = retracts(&short)
        .into_iter()
        .filter(|(length, _)| approx(*length, 3.5, 1e-3))
        .collect();
    assert_eq!(stamping_retract.len(), 1, "one stamping retract");
    assert!(approx(stamping_retract[0].1, 5400.0, 0.5));

    // distance 4.0 -> stamping_dist_e = 6.5 > 5: 6.5 - 5 split branch.
    let long = run(&stamping_view(4.0), &stream(0, 1));
    let split_moves: Vec<MoveInfo> = semm_moves(&long)
        .into_iter()
        .filter(|movement| {
            movement.e.is_some_and(|e| {
                approx(e, 1.5, 1e-3)
                    || (approx(e, 5.0, 1e-3) && approx(movement.f.unwrap_or(0.0), 3600.0, 0.5))
            })
        })
        .collect();
    assert_eq!(
        split_moves.len(),
        2,
        "split branch emits a 1.5 mm and a 5.0 mm load move: {split_moves:?}"
    );
    assert!(
        approx(split_moves[0].x, 25.4, 1e-2) && approx(split_moves[0].f.unwrap(), 12000.0, 0.5),
        "first split move reaches stamping_turning_point short of the 200 mm/s clamp: {:?}",
        split_moves[0]
    );
    assert!(
        approx(split_moves[1].x, 10.4, 1e-2) && approx(split_moves[1].f.unwrap(), 3600.0, 0.5),
        "second split move returns to cent with travel_speed feedrate: {:?}",
        split_moves[1]
    );
    let splits_retract: Vec<(f32, f32)> = retracts(&long)
        .into_iter()
        .filter(|(length, _)| approx(*length, 6.5, 1e-3))
        .collect();
    assert_eq!(splits_retract.len(), 1);
    assert!(approx(splits_retract[0].1, 5400.0, 0.5));

    // distance 0.0 -> plenty of ladder/park retracts, zero stamping retract.
    let off = run(&stamping_view(0.0), &stream(0, 1));
    let off_retracts = retracts(&off);
    assert_eq!(
        off_retracts.len(),
        5,
        "4 ladder + park only: {off_retracts:?}"
    );
    assert!(
        off_retracts
            .iter()
            .all(|(length, _)| !approx(*length, 3.5, 1e-3) && !approx(*length, 6.5, 1e-3)),
        "distance 0.0 emits zero stamping retracts"
    );
}

// ── AC-5: dwell and cooling park sign ──────────────────────────────────────

#[test]
fn dwell_flavor_formatting_and_park_retract_sign() {
    let marlin = run(
        &view(
            &[("filament_toolchange_delay", ConfigValue::Float(1.5))],
            BTreeMap::new(),
        ),
        &stream(0, 1),
    );
    assert!(
        raw_texts(&marlin).iter().any(|text| text == "G4 S1.500"),
        "Marlin dwell must emit G4 S1.500, got {:?}",
        raw_texts(&marlin)
    );
    let klipper = run(
        &view(
            &[
                ("gcode_flavor", ConfigValue::String("klipper".into())),
                ("filament_toolchange_delay", ConfigValue::Float(1.5)),
            ],
            BTreeMap::new(),
        ),
        &stream(0, 1),
    );
    assert!(
        raw_texts(&klipper).iter().any(|text| text == "G4 P1500"),
        "Klipper dwell must emit G4 P1500, got {:?}",
        raw_texts(&klipper)
    );
    let no_dwell = run(
        &view(
            &[("filament_toolchange_delay", ConfigValue::Float(0.0))],
            BTreeMap::new(),
        ),
        &stream(0, 1),
    );
    assert!(
        raw_texts(&no_dwell)
            .iter()
            .all(|text| text != "G4 S1.500" && !text.starts_with("G4 P")),
        "0.0 delay emits no dwell: {:?}",
        raw_texts(&no_dwell)
    );

    // Defaults (91.5, 5.0, 92.0): e_park = -2.5 + 92.0 - 91.5 = -2.0.
    let default_park = retracts(&run(&view(&[], BTreeMap::new()), &stream(0, 1)));
    let last = *default_park.last().expect("park retract");
    assert!(
        approx(last.0, -2.0, 1e-3) && approx(last.1, 2000.0, 1e-3),
        "default park retract must be Retract {{ length: -2.0, speed: 2000.0 }}, got {last:?}"
    );
    // parking_pos_retraction = 100 -> e_park = -2.5 + 100 - 91.5 = 6.0.
    let parked = retracts(&run(
        &view(
            &[("parking_pos_retraction", ConfigValue::Float(100.0))],
            BTreeMap::new(),
        ),
        &stream(0, 1),
    ));
    let last = *parked.last().expect("park retract");
    assert!(
        approx(last.0, 6.0, 1e-3) && approx(last.1, 2000.0, 1e-3),
        "parking 100 -> Retract {{ length: 6.0, speed: 2000.0 }}, got {last:?}"
    );
}

// ── AC-6: load ladder and disable gate ─────────────────────────────────────

#[test]
fn load_ladder_phases_extra_loading_and_ramming_disable() {
    let load_views = || {
        BTreeMap::from([
            (
                0u32,
                tool_view(&[
                    ("filament_loading_speed_start", ConfigValue::Float(3.0)),
                    ("filament_loading_speed", ConfigValue::Float(28.0)),
                ]),
            ),
            (
                1u32,
                tool_view(&[
                    ("filament_loading_speed_start", ConfigValue::Float(4.0)),
                    ("filament_loading_speed", ConfigValue::Float(30.0)),
                ]),
            ),
        ])
    };

    let output = run(&view(&[], load_views()), &stream(0, 1));
    let unretracted = unretracts(&output);
    assert_eq!(unretracted.len(), 1, "one load unretract: {unretracted:?}");
    assert!(
        approx(unretracted[0].0, 18.0, 1e-3) && approx(unretracted[0].1, 240.0, 1e-3),
        "0.2 * 90 = 18 mm @ 60 * 4 mm/s = 240, got {:?}",
        unretracted[0]
    );
    let fast = semm_moves(&output)
        .into_iter()
        .find(|movement| movement.e.is_some_and(|e| approx(e, 63.0, 1e-3)))
        .expect("fast load move E63.0");
    let slow = semm_moves(&output)
        .into_iter()
        .find(|movement| movement.e.is_some_and(|e| approx(e, 9.0, 1e-3)))
        .expect("slow load move E9.0");
    assert!(
        approx(fast.x, 69.7, 1e-3) && approx(fast.f.unwrap(), 1697.14, 0.5),
        "fast load move reaches load_xr 69.7 at x-speed 59.4 / 2.1 = 28.286 mm/s -> F1700: {fast:?}"
    );
    assert!(
        approx(slow.x, 10.3, 1e-3) && approx(slow.f.unwrap(), 1188.0, 0.5),
        "slow load move returns to old_x 10.3 at F1188: {slow:?}"
    );
    let travel = semm_moves(&output)
        .into_iter()
        .rfind(|movement| movement.e.is_none())
        .expect("return travel to old_x");
    assert!(
        approx(travel.x, 10.3, 1e-3) && approx(travel.f.unwrap(), 7200.0, 0.5),
        "return travel must end at old_x 10.3 with travel_speed F7200: {travel:?}"
    );

    // extra_loading_move = 8.0 -> edist = 92 + 8 = 100 -> 20 / 70 / 10.
    let extra = run(
        &view(
            &[("extra_loading_move", ConfigValue::Float(8.0))],
            load_views(),
        ),
        &stream(0, 1),
    );
    let extra_unretract = unretracts(&extra);
    assert!(
        approx(extra_unretract[0].0, 20.0, 1e-3),
        "edist 100 -> unretract 20 mm, got {:?}",
        extra_unretract
    );
    assert!(semm_moves(&extra)
        .iter()
        .any(|movement| movement.e.is_some_and(|e| approx(e, 70.0, 1e-3))));
    assert!(semm_moves(&extra)
        .iter()
        .any(|movement| movement.e.is_some_and(|e| approx(e, 10.0, 1e-3))));

    // enable_filament_ramming = false omits unload/cooling/park/load entirely.
    let disabled = run(
        &view(
            &[("enable_filament_ramming", ConfigValue::Bool(false))],
            load_views(),
        ),
        &stream(0, 1),
    );
    assert!(retracts(&disabled).is_empty(), "no unload/park retracts");
    assert!(unretracts(&disabled).is_empty(), "no load unretracts");
    assert!(
        raw_texts(&disabled).is_empty(),
        "no trimpot/linear-advance/flush raw commands: {:?}",
        raw_texts(&disabled)
    );
    assert_eq!(
        wipe_moves(&disabled).len(),
        2,
        "only the two original wipe moves remain"
    );
    assert!(
        semm_moves(&disabled).is_empty(),
        "no SEMM moves when enable_filament_ramming=false"
    );
}

// ── AC-7: high-current trimpot & flavor branching ──────────────────────────

#[test]
fn trimpot_flavor_branching_and_high_current_gate() {
    let marlin = run(
        &view(
            &[("high_current_on_filament_swap", ConfigValue::Bool(true))],
            BTreeMap::new(),
        ),
        &stream(0, 1),
    );
    let marlin_raw = raw_texts(&marlin);
    assert_eq!(
        marlin_raw
            .iter()
            .filter(|text| *text == "M907 E750")
            .count(),
        1,
        "one M907 E750 before unload: {marlin_raw:?}"
    );
    assert_eq!(
        marlin_raw
            .iter()
            .filter(|text| *text == "M907 E550")
            .count(),
        1,
        "one M907 E550 after load: {marlin_raw:?}"
    );
    assert!(
        marlin_raw.iter().any(|text| text == "M900 K0"),
        "Marlin disable linear advance emits M900 K0"
    );
    let m907_750 = raw_index(&marlin, "M907 E750").expect("M907 E750");
    let m907_550 = raw_index(&marlin, "M907 E550").expect("M907 E550");
    let tc_index = toolchange_index(&marlin);
    let first_original_wipe = wipe_moves(&marlin)
        .into_iter()
        .find(is_original_wipe_move)
        .expect("original wipe move")
        .index;
    assert!(
        m907_750 < tc_index && tc_index < m907_550 && m907_550 < first_original_wipe,
        "ordering: 750 ({m907_750}) < ToolChange ({tc_index}) < 550 ({m907_550}) < wipe ({first_original_wipe})"
    );

    let rrf = run(
        &view(
            &[
                ("gcode_flavor", ConfigValue::String("reprapfirmware".into())),
                ("high_current_on_filament_swap", ConfigValue::Bool(true)),
            ],
            BTreeMap::new(),
        ),
        &stream(0, 1),
    );
    let rrf_raw = raw_texts(&rrf);
    assert!(
        rrf_raw.iter().any(|text| text == "M906 E750"),
        "{rrf_raw:?}"
    );
    assert!(
        rrf_raw.iter().any(|text| text == "M906 E550"),
        "{rrf_raw:?}"
    );
    assert!(
        rrf_raw.iter().all(|text| !text.starts_with("M907")),
        "RRF must spell trimpot as M906: {rrf_raw:?}"
    );
    assert!(
        rrf_raw.iter().any(|text| text == "M572 D0 S0"),
        "RRF disable linear advance names the old tool: {rrf_raw:?}"
    );

    let klipper = run(
        &view(
            &[
                ("gcode_flavor", ConfigValue::String("klipper".into())),
                ("high_current_on_filament_swap", ConfigValue::Bool(true)),
            ],
            BTreeMap::new(),
        ),
        &stream(0, 1),
    );
    let klipper_raw = raw_texts(&klipper);
    assert!(
        klipper_raw
            .iter()
            .all(|text| !text.starts_with("M907") && !text.starts_with("M906")),
        "Klipper emits neither M907 nor M906: {klipper_raw:?}"
    );
    assert!(
        klipper_raw
            .iter()
            .any(|text| text == "SET_PRESSURE_ADVANCE ADVANCE=0"),
        "Klipper disables pressure advance via SET_PRESSURE_ADVANCE ADVANCE=0: {klipper_raw:?}"
    );

    let default_false = run(&view(&[], BTreeMap::new()), &stream(0, 1));
    assert!(
        raw_texts(&default_false)
            .iter()
            .all(|text| !text.starts_with("M907") && !text.starts_with("M906")),
        "high_current_on_filament_swap=false emits no trimpot"
    );

    let semm_off = run(
        &view(
            &[
                ("high_current_on_filament_swap", ConfigValue::Bool(true)),
                ("single_extruder_multi_material", ConfigValue::Bool(false)),
            ],
            BTreeMap::new(),
        ),
        &stream(0, 1),
    );
    assert!(
        raw_texts(&semm_off)
            .iter()
            .all(|text| !text.starts_with("M907") && !text.starts_with("M906")),
        "single_extruder_multi_material=false suppresses SEMM trimpot even when high_current=true"
    );
}

// ── AC-8: single_extruder_multi_material gate & wait_for_temp closure ──────

#[test]
fn single_extruder_gate_and_wait_for_temp_enabled_closure() {
    let deferred_stream = {
        let mut commands = layer_markers(2);
        commands.push(toolchange(0, 1));
        commands.push(wipe_move());
        commands
    };
    let wait_temps = |output: &GcodeOutputBuilder| -> Vec<(u32, f32, bool)> {
        output
            .commands()
            .iter()
            .filter_map(|command| match command {
                GcodeOutputCommand::Command(GCodeCommand::Temperature {
                    tool,
                    celsius,
                    wait,
                }) => Some((*tool, *celsius, *wait)),
                _ => None,
            })
            .collect()
    };
    let nozzle = ConfigValue::List(vec![ConfigValue::Int(200), ConfigValue::Int(230)]);

    // SEMM false + wait_for_temp true -> deferred wait enabled, zero SEMM.
    let off = run(
        &view(
            &[
                ("single_extruder_multi_material", ConfigValue::Bool(false)),
                ("wait_for_temp_on_wipe_tower", ConfigValue::Bool(true)),
                ("high_current_on_filament_swap", ConfigValue::Bool(true)),
                ("filament_toolchange_delay", ConfigValue::Float(1.5)),
                ("nozzle_temperature", nozzle.clone()),
            ],
            BTreeMap::new(),
        ),
        &deferred_stream,
    );
    let temps = wait_temps(&off);
    assert_eq!(temps.len(), 2, "preheat + blocking wait: {temps:?}");
    assert_eq!(temps[0], (1, 230.0, false), "non-blocking preheat");
    assert_eq!(temps[1], (1, 230.0, true), "blocking wait for temp");
    assert!(retracts(&off).is_empty() && unretracts(&off).is_empty());
    let off_raw = raw_texts(&off);
    assert!(
        off_raw.iter().all(|text| {
            !text.starts_with("M90")
                && !text.starts_with("M40")
                && !text.starts_with("G4 S")
                && !text.starts_with("G4 P")
                && !text.starts_with("SET_PRESSURE_ADVANCE")
        }),
        "single_extruder_multi_material=false must emit zero SEMM raw commands: {off_raw:?}"
    );

    // SEMM true + wait_for_temp true -> canonical wait_for_temp_enabled is
    // false, so no deferred temperature wait is synthesized.
    let on = run(
        &view(
            &[
                ("wait_for_temp_on_wipe_tower", ConfigValue::Bool(true)),
                ("nozzle_temperature", nozzle),
            ],
            BTreeMap::new(),
        ),
        &deferred_stream,
    );
    assert!(
        wait_temps(&on).is_empty(),
        "single_extruder_multi_material=true suppresses the deferred wait: {:?}",
        wait_temps(&on)
    );
}

// ── AC-N2: disabled tower / zero ToolChange silence ────────────────────────

#[test]
fn disabled_tower_or_zero_toolchanges_emit_no_semm_commands() {
    let non_default = [
        ("high_current_on_filament_swap", ConfigValue::Bool(true)),
        ("cooling_tube_retraction", ConfigValue::Float(60.0)),
        ("cooling_tube_length", ConfigValue::Float(8.0)),
        ("parking_pos_retraction", ConfigValue::Float(100.0)),
        ("extra_loading_move", ConfigValue::Float(8.0)),
        ("filament_toolchange_delay", ConfigValue::Float(1.5)),
        ("filament_stamping_distance", ConfigValue::Float(4.0)),
        ("filament_stamping_loading_speed", ConfigValue::Float(20.0)),
        ("filament_cooling_moves", ConfigValue::Int(3)),
    ];

    let mut disabled_overrides = non_default.to_vec();
    disabled_overrides.push(("enable_prime_tower", ConfigValue::Bool(false)));
    let disabled = run(&view(&disabled_overrides, BTreeMap::new()), &stream(0, 1));
    assert!(retracts(&disabled).is_empty());
    assert!(unretracts(&disabled).is_empty());
    assert!(raw_texts(&disabled).is_empty());
    assert!(
        semm_moves(&disabled).is_empty(),
        "enable_prime_tower=false emits zero SEMM moves"
    );

    let no_toolchange = vec![wipe_move(), wipe_move()];
    let silent = run(&view(&non_default, BTreeMap::new()), &no_toolchange);
    assert!(retracts(&silent).is_empty());
    assert!(unretracts(&silent).is_empty());
    assert!(raw_texts(&silent).is_empty());
    assert_eq!(
        wipe_moves(&silent).len(),
        2,
        "zero ToolChange commands emits zero SEMM moves"
    );
    assert!(semm_moves(&silent).is_empty());
}
