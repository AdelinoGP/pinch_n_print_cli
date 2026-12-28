#![allow(missing_docs)]

//! Packet 27: machine motion-limit envelope, input shaping, and power-loss
//! recovery emitter.
//!
//! Oracles (cited by file + function, never line numbers):
//! - `GCode.cpp::GCode::print_machine_envelope` — envelope order, `MAX_LIMIT`
//!   over used extruders, `M201` / `M203` / `M204` / `M205` / `M566` / `M205 J`
//!   / `M593` flavor matrix.
//! - `GCodeWriter.cpp::GCodeWriter::set_junction_deviation`,
//!   `set_input_shaping`, `enable_power_loss_recovery`.
//! - `GCode.cpp::GCode::process_layer` / `_do_export` — layer-2 `M413 S1` and
//!   end-of-print `M413 S0` placement (only `enable` disables at the end).

use std::collections::{BTreeMap, BTreeSet};

use slicer_gcode::{DefaultGCodeEmitter, EstimatorLimits, GCodeEmitter, GcodeFlavor};
use slicer_ir::imex::{ImexHeadTransform, ImexSecondaryHead};
use slicer_ir::resolved_config::{MachineLimitPair, PowerLossRecoveryMode};
use slicer_ir::{
    ConfigValue, ExtrusionPath3D, ExtrusionRole, GCodeCommand, ImexPlan, ImexRole,
    LayerCollectionIR, ObjectId, Point3WithWidth, PrintEntity, RegionKey, ResolvedConfig,
};
use slicer_sdk::test_support::fixtures::{extrusion_path3d_base, print_entity_base};

fn point3_with_width(x: f32, y: f32, z: f32) -> Point3WithWidth {
    Point3WithWidth {
        x,
        y,
        z,
        width: 0.4,
        flow_factor: 1.0,
        ..Default::default()
    }
}

fn region_key_fixture() -> RegionKey {
    RegionKey {
        global_layer_index: 0,
        object_id: ObjectId::from("envelope-test-object"),
        region_id: 0u64,
        variant_chain: Vec::new(),
    }
}

fn entity_with_tool(points: Vec<Point3WithWidth>, id: u64, tool: u32) -> PrintEntity {
    let role = ExtrusionRole::OuterWall;
    let mut entity = PrintEntity {
        entity_id: id,
        path: ExtrusionPath3D {
            points,
            ..extrusion_path3d_base(role.clone())
        },
        region_key: region_key_fixture(),
        ..print_entity_base(role)
    };
    entity.tool_index = tool;
    entity
}

fn single_layer(tools: &[u32]) -> LayerCollectionIR {
    let entities = tools
        .iter()
        .enumerate()
        .map(|(index, &tool)| {
            entity_with_tool(
                vec![
                    point3_with_width(0.0, 0.0, 0.2),
                    point3_with_width(10.0, 0.0, 0.2),
                ],
                (index + 1) as u64,
                tool,
            )
        })
        .collect();
    LayerCollectionIR {
        global_layer_index: 0,
        z: 0.2,
        ordered_entities: entities,
        ..Default::default()
    }
}

fn two_layer_box() -> Vec<LayerCollectionIR> {
    (0..2)
        .map(|layer_index| LayerCollectionIR {
            global_layer_index: layer_index,
            z: 0.2 * (layer_index + 1) as f32,
            ordered_entities: vec![entity_with_tool(
                vec![
                    point3_with_width(0.0, 0.0, 0.2 * (layer_index + 1) as f32),
                    point3_with_width(10.0, 0.0, 0.2 * (layer_index + 1) as f32),
                ],
                (layer_index + 1) as u64,
                0,
            )],
            ..Default::default()
        })
        .collect()
}

fn pair(normal: f32, stealth: f32) -> Option<MachineLimitPair> {
    Some(MachineLimitPair { normal, stealth })
}

fn set_ext(cfg: &mut ResolvedConfig, key: &str, value: ConfigValue) {
    cfg.extensions.insert(key.to_owned(), value);
}

fn pair_list(value: f32) -> ConfigValue {
    ConfigValue::List(vec![
        ConfigValue::Float(f64::from(value)),
        ConfigValue::Float(f64::from(value)),
    ])
}

/// AC-1 baseline: every `machine_max_*` key configured with distinct values
/// per axis so a mixed-axis or scaled-axis regression is observable.
fn full_machine_limits() -> ResolvedConfig {
    let mut cfg = ResolvedConfig {
        machine_max_acceleration_extruding: pair(1500.0, 1500.0),
        machine_max_acceleration_travel: pair(800.0, 800.0),
        machine_max_speed_x: pair(500.0, 500.0),
        machine_max_speed_y: pair(500.0, 500.0),
        machine_max_speed_z: pair(12.0, 12.0),
        machine_max_speed_e: pair(120.0, 120.0),
        machine_max_jerk_x: pair(10.0, 10.0),
        machine_max_jerk_y: pair(10.0, 10.0),
        machine_max_jerk_z: pair(0.2, 0.2),
        machine_max_jerk_e: pair(2.5, 2.5),
        ..ResolvedConfig::default()
    };
    set_ext(&mut cfg, "machine_max_acceleration_x", pair_list(1000.0));
    set_ext(&mut cfg, "machine_max_acceleration_y", pair_list(1000.0));
    set_ext(&mut cfg, "machine_max_acceleration_z", pair_list(500.0));
    set_ext(&mut cfg, "machine_max_acceleration_e", pair_list(5000.0));
    set_ext(
        &mut cfg,
        "machine_max_acceleration_retracting",
        ConfigValue::Float(1200.0),
    );
    set_ext(&mut cfg, "machine_max_junction_deviation", pair_list(0.05));
    cfg
}

fn motion_lines(commands: &[GCodeCommand]) -> Vec<String> {
    commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Raw { text }
                if [
                    "M201", "M203", "M204", "M205", "M566", "M593", "M413", "M1003",
                ]
                .iter()
                .any(|prefix| text.starts_with(prefix)) =>
            {
                Some(text.clone())
            }
            _ => None,
        })
        .collect()
}

fn lines_with_prefix(commands: &[GCodeCommand], prefix: &str) -> Vec<String> {
    commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Raw { text } if text.starts_with(prefix) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn emit_single(
    layer: LayerCollectionIR,
    cfg: ResolvedConfig,
    flavor: GcodeFlavor,
) -> Vec<GCodeCommand> {
    DefaultGCodeEmitter::new("envelope-test".to_string())
        .with_resolved_config(cfg)
        .with_flavor(flavor)
        .emit_gcode(&[layer])
        .expect("emit must succeed")
        .commands
}

// ============================================================================
// AC-1: canonical order and flavor matrix
// ============================================================================

#[test]
fn ac1_marlin2_envelope_exact_order_and_format() {
    let commands = emit_single(
        single_layer(&[0]),
        full_machine_limits(),
        GcodeFlavor::Marlin2,
    );
    assert_eq!(
        motion_lines(&commands),
        vec![
            "M201 X1000 Y1000 Z500 E5000",
            "M203 X500 Y500 Z12 E120",
            "M204 P1500 R1200 T800 ; sets acceleration (P, T) and retract acceleration (R), mm/sec^2",
            "M205 X10.00 Y10.00 Z0.20 E2.50 ; sets the jerk limits, mm/sec",
            "M205 J0.050",
        ]
    );
    let mode_at = commands
        .iter()
        .position(|command| matches!(command, GCodeCommand::ExtrusionMode { .. }))
        .expect("ExtrusionMode must open the stream before M73 prepend");
    assert!(
        matches!(
            commands.get(mode_at + 1),
            Some(GCodeCommand::Raw { text }) if text == "M201 X1000 Y1000 Z500 E5000"
        ),
        "envelope must sit immediately after ExtrusionMode"
    );
}

#[test]
fn ac1_marlin_legacy_uses_extruding_as_travel_and_omits_junction_deviation() {
    let commands = emit_single(
        single_layer(&[0]),
        full_machine_limits(),
        GcodeFlavor::Marlin,
    );
    assert_eq!(
        motion_lines(&commands),
        vec![
            "M201 X1000 Y1000 Z500 E5000",
            "M203 X500 Y500 Z12 E120",
            "M204 P1500 R1200 T1500",
            "M205 X10.00 Y10.00 Z0.20 E2.50 ; sets the jerk limits, mm/sec",
        ]
    );
}

#[test]
fn ac1_reprapfirmware_scales_speed_and_jerk_and_omits_r_and_junction_deviation() {
    let commands = emit_single(
        single_layer(&[0]),
        full_machine_limits(),
        GcodeFlavor::RepRapFirmware,
    );
    assert_eq!(
        motion_lines(&commands),
        vec![
            "M201 X1000 Y1000 Z500 E5000",
            "M203 X30000 Y30000 Z720 E7200",
            "M204 P1500 T800 ; sets acceleration (P, T), mm/sec^2",
            "M566 X600.00 Y600.00 Z12.00 E150.00 ; sets the jerk limits, mm/min",
        ]
    );
}

#[test]
fn ac1_klipper_repetier_and_gate_off_emit_zero_envelope_lines() {
    for (flavor, mut cfg) in [
        (GcodeFlavor::Klipper, full_machine_limits()),
        (GcodeFlavor::Repetier, full_machine_limits()),
        (GcodeFlavor::Marlin2, full_machine_limits()),
    ] {
        if flavor == GcodeFlavor::Marlin2 {
            set_ext(
                &mut cfg,
                "emit_machine_limits_to_gcode",
                ConfigValue::Bool(false),
            );
            // Even with input shaping requested, the outer gate suppresses M593.
            set_ext(&mut cfg, "input_shaping_emit", ConfigValue::Bool(true));
        }
        let commands = emit_single(single_layer(&[0]), cfg, flavor);
        let envelope: Vec<_> = motion_lines(&commands)
            .into_iter()
            .filter(|line| !line.starts_with("M413"))
            .collect();
        assert!(
            envelope.is_empty(),
            "flavor {flavor:?} must emit zero envelope lines, got {envelope:?}"
        );
    }
}

// ============================================================================
// AC-2: normal vs stealth split
// ============================================================================

#[test]
fn ac2_envelope_reads_normal_while_estimator_selects_stealth() {
    let mut cfg = full_machine_limits();
    cfg.machine_max_acceleration_extruding = pair(1500.0, 600.0);
    cfg.silent_mode = true;
    let commands = emit_single(single_layer(&[0]), cfg.clone(), GcodeFlavor::Marlin2);
    let m204 = lines_with_prefix(&commands, "M204");
    assert_eq!(
        m204,
        vec!["M204 P1500 R1200 T800 ; sets acceleration (P, T) and retract acceleration (R), mm/sec^2"],
        "envelope always reads the normal variant"
    );
    let limits = EstimatorLimits::from_config(&cfg);
    assert_eq!(
        limits.max_acceleration, 600.0,
        "EstimatorLimits::from_config selects the stealth variant under silent_mode"
    );
}

// ============================================================================
// AC-3: multi-extruder MAX_LIMIT and IMEX
// ============================================================================

#[test]
fn ac3_multi_extruder_envelope_takes_max_normal_across_used_extruders() {
    let global = ResolvedConfig {
        machine_max_speed_y: pair(500.0, 500.0),
        machine_max_speed_z: pair(12.0, 12.0),
        machine_max_speed_e: pair(120.0, 120.0),
        ..ResolvedConfig::default()
    };
    let extruder0 = ResolvedConfig {
        machine_max_speed_x: pair(300.0, 300.0),
        ..ResolvedConfig::default()
    };
    let extruder1 = ResolvedConfig {
        machine_max_speed_x: pair(500.0, 500.0),
        ..ResolvedConfig::default()
    };

    let emitter = DefaultGCodeEmitter::new("envelope-test".to_string())
        .with_resolved_config(global)
        .with_flavor(GcodeFlavor::Marlin2)
        .with_extruder_configs(BTreeMap::from([(0, extruder0), (1, extruder1)]))
        .with_filament_map(vec![0, 1]);
    let ir = emitter
        .emit_gcode(&[single_layer(&[0, 1])])
        .expect("emit must succeed");
    assert_eq!(
        lines_with_prefix(&ir.commands, "M203"),
        vec!["M203 X500 Y500 Z12 E120"],
        "M203 must take the max normal speed across both used extruders"
    );
}

#[test]
fn ac3_imex_envelope_appears_once_for_active_physical_heads() {
    let global = ResolvedConfig {
        machine_max_speed_y: pair(500.0, 500.0),
        machine_max_speed_z: pair(12.0, 12.0),
        machine_max_speed_e: pair(120.0, 120.0),
        ..ResolvedConfig::default()
    };
    let extruder0 = ResolvedConfig {
        machine_max_speed_x: pair(300.0, 300.0),
        ..ResolvedConfig::default()
    };
    let extruder1 = ResolvedConfig {
        machine_max_speed_x: pair(500.0, 500.0),
        ..ResolvedConfig::default()
    };

    let plan = ImexPlan {
        active: true,
        mode_name: "copy".to_string(),
        primary_tool: 0,
        secondary_heads: vec![ImexSecondaryHead {
            grid_index: 1,
            physical_tool: 1,
            role: ImexRole::Copy,
            transform: ImexHeadTransform::Copy { dx: 100.0, dy: 0.0 },
        }],
        active_physical_tools: BTreeSet::from([0, 1]),
        ..ImexPlan::disabled()
    };
    let emitter = DefaultGCodeEmitter::new("envelope-test".to_string())
        .with_resolved_config(global)
        .with_flavor(GcodeFlavor::Marlin2)
        .with_extruder_configs(BTreeMap::from([(0, extruder0), (1, extruder1)]))
        .with_filament_map(vec![0, 1])
        .with_imex_plan(plan);
    let ir = emitter
        .emit_gcode(&[single_layer(&[0])])
        .expect("IMEX emit must succeed");
    let m203 = lines_with_prefix(&ir.commands, "M203");
    assert_eq!(
        m203,
        vec!["M203 X500 Y500 Z12 E120"],
        "IMEX envelope must appear exactly once and include active physical heads"
    );
}

// ============================================================================
// AC-4: input shaping (ticket 167)
// ============================================================================

#[test]
fn ac4_default_input_shaping_disabled_emits_zero_m593() {
    let commands = emit_single(
        single_layer(&[0]),
        full_machine_limits(),
        GcodeFlavor::Marlin2,
    );
    assert!(
        lines_with_prefix(&commands, "M593").is_empty(),
        "default input_shaping_emit=false must emit zero M593 lines"
    );
}

fn shaping_config() -> ResolvedConfig {
    let mut cfg = full_machine_limits();
    set_ext(&mut cfg, "input_shaping_emit", ConfigValue::Bool(true));
    set_ext(
        &mut cfg,
        "input_shaping_type",
        ConfigValue::String("MZV".to_string()),
    );
    set_ext(&mut cfg, "input_shaping_freq_x", ConfigValue::Float(45.5));
    set_ext(&mut cfg, "input_shaping_freq_y", ConfigValue::Float(38.2));
    set_ext(&mut cfg, "input_shaping_damp_x", ConfigValue::Float(0.1));
    set_ext(&mut cfg, "input_shaping_damp_y", ConfigValue::Float(0.15));
    cfg
}

#[test]
fn ac4_marlin2_input_shaping_emits_x_then_y() {
    let commands = emit_single(single_layer(&[0]), shaping_config(), GcodeFlavor::Marlin2);
    assert_eq!(
        lines_with_prefix(&commands, "M593"),
        vec!["M593 X F45.50 D0.100", "M593 Y F38.20 D0.150"],
        "Marlin2 must emit X then Y M593 with 2-decimal freq and 3-decimal damping"
    );
}

#[test]
fn ac4_reprapfirmware_single_line_and_omits_p_for_default_and_daa() {
    let mut cfg = shaping_config();
    set_ext(
        &mut cfg,
        "input_shaping_type",
        ConfigValue::String("ZV".to_string()),
    );
    set_ext(&mut cfg, "input_shaping_freq_x", ConfigValue::Float(40.0));
    let commands = emit_single(single_layer(&[0]), cfg.clone(), GcodeFlavor::RepRapFirmware);
    assert_eq!(
        lines_with_prefix(&commands, "M593"),
        vec!["M593 P\"ZV\" F40.00 S0.100"],
        "RRF must emit one line, skip Y, and include P\"ZV\""
    );

    for shaper_type in ["Default", "DAA"] {
        set_ext(
            &mut cfg,
            "input_shaping_type",
            ConfigValue::String(shaper_type.to_string()),
        );
        let commands = emit_single(single_layer(&[0]), cfg.clone(), GcodeFlavor::RepRapFirmware);
        assert_eq!(
            lines_with_prefix(&commands, "M593"),
            vec!["M593 F40.00 S0.100"],
            "RRF {shaper_type} must omit P"
        );
    }
}

#[test]
fn ac4_disable_type_emits_zero_parameters_without_axis_or_y() {
    let mut cfg = shaping_config();
    set_ext(
        &mut cfg,
        "input_shaping_type",
        ConfigValue::String("Disable".to_string()),
    );
    // Disable normalizes the parameters, so configured freq/damp must not leak.
    set_ext(&mut cfg, "input_shaping_freq_x", ConfigValue::Float(45.5));
    set_ext(&mut cfg, "input_shaping_damp_y", ConfigValue::Float(0.4));
    let marlin2 = emit_single(single_layer(&[0]), cfg.clone(), GcodeFlavor::Marlin2);
    assert_eq!(
        lines_with_prefix(&marlin2, "M593"),
        vec!["M593 F0.00 D0.000"],
        "Marlin2 Disable drops axis and Y and forces zero freq/damp"
    );
    let rrf = emit_single(single_layer(&[0]), cfg, GcodeFlavor::RepRapFirmware);
    assert_eq!(
        lines_with_prefix(&rrf, "M593"),
        vec!["M593 F0.00 S0.000"],
        "RRF Disable drops P and Y and forces zero freq/damp"
    );
}

#[test]
fn ac4_marlin_legacy_emits_zero_m593_even_when_enabled() {
    let commands = emit_single(single_layer(&[0]), shaping_config(), GcodeFlavor::Marlin);
    assert!(
        lines_with_prefix(&commands, "M593").is_empty(),
        "Marlin legacy must emit zero M593 lines even when input_shaping_emit=true"
    );
}

// ============================================================================
// AC-6: power-loss recovery (M413)
// ============================================================================

fn plr_config(mode: &str) -> ResolvedConfig {
    let mut cfg = ResolvedConfig::default();
    set_ext(
        &mut cfg,
        "enable_power_loss_recovery",
        ConfigValue::String(mode.to_string()),
    );
    cfg
}

fn emit_two_layers(cfg: ResolvedConfig, flavor: GcodeFlavor) -> Vec<GCodeCommand> {
    DefaultGCodeEmitter::new("plr-test".to_string())
        .with_resolved_config(cfg)
        .with_flavor(flavor)
        .emit_gcode(&two_layer_box())
        .expect("emit must succeed")
        .commands
}

fn layer_change_indices(commands: &[GCodeCommand]) -> Vec<usize> {
    commands
        .iter()
        .enumerate()
        .filter_map(|(index, command)| match command {
            GCodeCommand::Raw { text } if text == ";LAYER_CHANGE" => Some(index),
            _ => None,
        })
        .collect()
}

fn raw_index(commands: &[GCodeCommand], text: &str) -> Option<usize> {
    commands
        .iter()
        .position(|command| matches!(command, GCodeCommand::Raw { text: raw } if raw == text))
}

#[test]
fn ac6_power_loss_recovery_enable_disable_and_default_on_marlin2() {
    let enable = emit_two_layers(plr_config("enable"), GcodeFlavor::Marlin2);
    assert_eq!(
        lines_with_prefix(&enable, "M413"),
        vec!["M413 S1", "M413 S0"],
        "enable must emit S1 at layer 2 and S0 after the final layer"
    );
    let layer_changes = layer_change_indices(&enable);
    assert_eq!(layer_changes.len(), 2);
    let s1_at = raw_index(&enable, "M413 S1").expect("M413 S1 present");
    assert!(
        s1_at > layer_changes[1],
        "M413 S1 must follow layer 2's ;LAYER_CHANGE"
    );
    let s0_at = raw_index(&enable, "M413 S0").expect("M413 S0 present");
    let last_move = enable
        .iter()
        .rposition(|command| matches!(command, GCodeCommand::Move { .. }))
        .expect("layers must emit moves");
    assert!(
        s0_at > last_move,
        "M413 S0 must be emitted after the final layer's moves"
    );
    assert!(
        lines_with_prefix(&enable, "M1003").is_empty(),
        "M413 path must never emit Bambu M1003"
    );

    let disable = emit_two_layers(plr_config("disable"), GcodeFlavor::Marlin2);
    assert_eq!(
        lines_with_prefix(&disable, "M413"),
        vec!["M413 S0"],
        "disable must emit only the layer-2 M413 S0"
    );
    let disable_layers = layer_change_indices(&disable);
    let disable_at = raw_index(&disable, "M413 S0").expect("layer-2 M413 S0 present");
    assert!(
        disable_at > disable_layers[1],
        "disable's M413 S0 must sit at the start of layer 2"
    );
    assert!(
        lines_with_prefix(&disable, "M1003").is_empty(),
        "M413 path must never emit Bambu M1003"
    );

    let default = emit_two_layers(plr_config("printer_configuration"), GcodeFlavor::Marlin2);
    assert!(
        lines_with_prefix(&default, "M413").is_empty(),
        "printer_configuration must emit zero M413 lines"
    );
    let bare_default = emit_two_layers(ResolvedConfig::default(), GcodeFlavor::Marlin2);
    assert!(
        lines_with_prefix(&bare_default, "M413").is_empty(),
        "absent enable_power_loss_recovery defaults to printer_configuration"
    );
}

#[test]
fn ac6_power_loss_recovery_marlin_and_klipper_emit_nothing() {
    for flavor in [GcodeFlavor::Marlin, GcodeFlavor::Klipper] {
        let commands = emit_two_layers(plr_config("enable"), flavor);
        assert!(
            lines_with_prefix(&commands, "M413").is_empty(),
            "{flavor:?} must emit zero M413 lines"
        );
        assert!(lines_with_prefix(&commands, "M1003").is_empty());
    }
}

#[test]
fn ac6_power_loss_recovery_legacy_spellings_normalize_in_accessor() {
    for (spelling, expected) in [
        ("enable", PowerLossRecoveryMode::Enable),
        ("1", PowerLossRecoveryMode::Enable),
        ("true", PowerLossRecoveryMode::Enable),
        ("disable", PowerLossRecoveryMode::Disable),
        ("0", PowerLossRecoveryMode::Disable),
        ("false", PowerLossRecoveryMode::Disable),
        (
            "printer_configuration",
            PowerLossRecoveryMode::PrinterConfiguration,
        ),
    ] {
        let cfg = plr_config(spelling);
        assert_eq!(
            cfg.enable_power_loss_recovery().unwrap(),
            expected,
            "legacy spelling {spelling:?} must normalize to {expected:?}"
        );
    }
    let mut legacy_enable = plr_config("1");
    legacy_enable.extensions.insert(
        "enable_power_loss_recovery".to_owned(),
        ConfigValue::String("1".into()),
    );
    let commands = emit_two_layers(legacy_enable, GcodeFlavor::Marlin2);
    assert_eq!(
        lines_with_prefix(&commands, "M413"),
        vec!["M413 S1", "M413 S0"],
        "legacy \"1\" must emit the same enabled sequence"
    );
}

// ============================================================================
// AC-8 / AC-N1 / AC-N2: default identity, accessor validation, no M1003
// ============================================================================

#[test]
fn ac8_default_config_emits_no_new_motion_lines_and_matches_explicit_defaults() {
    let default_commands = emit_two_layers(ResolvedConfig::default(), GcodeFlavor::Marlin2);
    assert!(
        motion_lines(&default_commands).is_empty(),
        "default ResolvedConfig must emit no envelope, M593, M413, or M1003 lines, got {:?}",
        motion_lines(&default_commands)
    );

    let mut explicit = ResolvedConfig::default();
    set_ext(
        &mut explicit,
        "emit_machine_limits_to_gcode",
        ConfigValue::Bool(true),
    );
    set_ext(
        &mut explicit,
        "enable_power_loss_recovery",
        ConfigValue::String("printer_configuration".to_string()),
    );
    set_ext(
        &mut explicit,
        "input_shaping_emit",
        ConfigValue::Bool(false),
    );
    set_ext(
        &mut explicit,
        "input_shaping_type",
        ConfigValue::String("Default".to_string()),
    );
    set_ext(
        &mut explicit,
        "input_shaping_freq_x",
        ConfigValue::Float(0.0),
    );
    set_ext(
        &mut explicit,
        "input_shaping_freq_y",
        ConfigValue::Float(0.0),
    );
    set_ext(
        &mut explicit,
        "input_shaping_damp_x",
        ConfigValue::Float(0.1),
    );
    set_ext(
        &mut explicit,
        "input_shaping_damp_y",
        ConfigValue::Float(0.1),
    );
    let explicit_commands = emit_two_layers(explicit, GcodeFlavor::Marlin2);
    assert_eq!(
        default_commands, explicit_commands,
        "default and explicitly-defaulted host keys must emit byte-identical command streams"
    );
}

#[test]
fn ac_n1_accessors_reject_out_of_range_and_invalid_enum_values_naming_the_key() {
    let mut cfg = ResolvedConfig::default();
    cfg.extensions
        .insert("machine_max_acceleration_x".to_owned(), pair_list(-5.0));
    let error = cfg
        .machine_max_acceleration_x()
        .expect_err("negative acceleration must reject");
    assert!(error.contains("machine_max_acceleration_x"), "{error}");

    cfg.extensions
        .insert("machine_max_junction_deviation".to_owned(), pair_list(0.35));
    let error = cfg
        .machine_max_junction_deviation()
        .expect_err("junction deviation 0.35 must reject");
    assert!(error.contains("machine_max_junction_deviation"), "{error}");

    cfg.extensions.insert(
        "input_shaping_freq_x".to_owned(),
        ConfigValue::Float(1200.0),
    );
    let error = cfg
        .input_shaping_config()
        .expect_err("input_shaping_freq_x 1200 must reject");
    assert!(error.contains("input_shaping_freq_x"), "{error}");
    cfg.extensions
        .insert("input_shaping_freq_x".to_owned(), ConfigValue::Float(0.0));

    cfg.extensions
        .insert("input_shaping_damp_y".to_owned(), ConfigValue::Float(1.5));
    let error = cfg
        .input_shaping_config()
        .expect_err("input_shaping_damp_y 1.5 must reject");
    assert!(error.contains("input_shaping_damp_y"), "{error}");
    cfg.extensions
        .insert("input_shaping_damp_y".to_owned(), ConfigValue::Float(0.1));

    cfg.extensions.insert(
        "input_shaping_type".to_owned(),
        ConfigValue::String("BOGUS".to_owned()),
    );
    let error = cfg
        .input_shaping_config()
        .expect_err("unknown input_shaping_type must reject");
    assert!(error.contains("input_shaping_type"), "{error}");

    cfg.extensions.insert(
        "enable_power_loss_recovery".to_owned(),
        ConfigValue::String("bogus".to_owned()),
    );
    let error = cfg
        .enable_power_loss_recovery()
        .expect_err("unknown enable_power_loss_recovery must reject");
    assert!(error.contains("enable_power_loss_recovery"), "{error}");
}

#[test]
fn accessors_report_canonical_defaults_when_extensions_are_empty() {
    let cfg = ResolvedConfig::default();
    assert!(cfg.emit_machine_limits_to_gcode().unwrap());
    assert_eq!(
        cfg.enable_power_loss_recovery().unwrap(),
        PowerLossRecoveryMode::PrinterConfiguration
    );
    let shaping = cfg.input_shaping_config().unwrap();
    assert!(!shaping.emit);
    assert_eq!(shaping.shaper_type, "Default");
    assert_eq!(shaping.freq_x, 0.0);
    assert_eq!(shaping.freq_y, 0.0);
    assert_eq!(shaping.damp_x, 0.1);
    assert_eq!(shaping.damp_y, 0.1);
    assert!(cfg.machine_max_acceleration_x().unwrap().is_none());
    assert!(cfg.machine_max_acceleration_retracting().unwrap().is_none());
    assert!(cfg.machine_max_junction_deviation().unwrap().is_none());
    assert!(cfg.machine_min_extruding_rate().unwrap().is_none());
    assert!(cfg.machine_min_travel_rate().unwrap().is_none());
}

#[test]
fn ac5_envelope_uses_clamped_three_decimal_junction_deviation_on_marlin2() {
    let mut cfg = ResolvedConfig::default();
    set_ext(&mut cfg, "machine_max_junction_deviation", pair_list(0.05));
    let marlin2 = emit_single(single_layer(&[0]), cfg.clone(), GcodeFlavor::Marlin2);
    assert_eq!(lines_with_prefix(&marlin2, "M205 J"), vec!["M205 J0.050"]);
    let marlin = emit_single(single_layer(&[0]), cfg, GcodeFlavor::Marlin);
    assert!(lines_with_prefix(&marlin, "M205 J").is_empty());
    let mut zero = ResolvedConfig::default();
    set_ext(&mut zero, "machine_max_junction_deviation", pair_list(0.0));
    let zero_commands = emit_single(single_layer(&[0]), zero, GcodeFlavor::Marlin2);
    assert!(
        lines_with_prefix(&zero_commands, "M204").is_empty(),
        "absent other limits must omit M201/M203/M204/M205 entirely"
    );
    assert!(lines_with_prefix(&zero_commands, "M205 J").is_empty());
}
