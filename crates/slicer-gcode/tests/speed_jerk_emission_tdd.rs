#![allow(missing_docs)]

//! Packet 38: per-role / travel XY jerk and first-layer junction deviation.
//!
//! Oracles (cited by file + function, never line numbers):
//! - `GCode.cpp::GCode::_extrude` — role-gated XY jerk and Klipper
//!   `set_accel_and_jerk`.
//! - `GCode.cpp::GCode::travel_to` — layer-0 `initial_layer_travel_jerk` and
//!   layer-1+ `travel_jerk`.
//! - `GCode.cpp::GCode::process_layer` — first-layer `default_junction_deviation`.
//! - `GCodeWriter.cpp::GCodeWriter::set_jerk_xy`,
//!   `set_accel_and_jerk`, `set_junction_deviation`.

use std::collections::BTreeMap;

use slicer_gcode::{DefaultGCodeEmitter, GCodeEmitter, GcodeFlavor};
use slicer_ir::resolved_config::MachineLimitPair;
use slicer_ir::{
    ConfigValue, ExtrusionPath3D, ExtrusionRole, GCodeCommand, LayerCollectionIR, Point3WithWidth,
    PrintEntity, ResolvedConfig, TravelMove,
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

fn entity(id: u64, role: ExtrusionRole, tool: u32, z: f32) -> PrintEntity {
    let mut entity = PrintEntity {
        entity_id: id,
        path: ExtrusionPath3D {
            points: vec![point(0.0, 0.0, z), point(10.0, 0.0, z)],
            ..extrusion_path3d_base(role.clone())
        },
        ..print_entity_base(role)
    };
    entity.tool_index = tool;
    entity
}

/// One layer of single-path entities, ids 1..=roles.len().
fn layer(index: u32, roles: &[ExtrusionRole]) -> LayerCollectionIR {
    let z = 0.2 * (index + 1) as f32;
    let entities = roles
        .iter()
        .enumerate()
        .map(|(offset, role)| entity((offset + 1) as u64, role.clone(), 0, z))
        .collect();
    LayerCollectionIR {
        global_layer_index: index,
        z,
        ordered_entities: entities,
        ..Default::default()
    }
}

fn with_travel(mut layer: LayerCollectionIR, x: f32, y: f32) -> LayerCollectionIR {
    let entity_id = layer
        .ordered_entities
        .last()
        .map(|entity| entity.entity_id)
        .expect("travel anchor entity");
    layer.travel_moves.push(TravelMove {
        entity_id,
        x: Some(x),
        y: Some(y),
        ..Default::default()
    });
    layer
}

fn set_float(cfg: &mut ResolvedConfig, key: &str, value: f32) {
    cfg.extensions
        .insert(key.to_owned(), ConfigValue::Float(f64::from(value)));
}

fn jerk_config(overrides: &[(&str, f32)]) -> ResolvedConfig {
    let mut cfg = ResolvedConfig::default();
    for &(key, value) in overrides {
        set_float(&mut cfg, key, value);
    }
    cfg
}

fn emit_commands(
    layers: &[LayerCollectionIR],
    cfg: ResolvedConfig,
    flavor: GcodeFlavor,
) -> Vec<GCodeCommand> {
    DefaultGCodeEmitter::new("jerk-test".to_string())
        .with_resolved_config(cfg)
        .with_flavor(flavor)
        .emit_gcode(layers)
        .expect("emit must succeed")
        .commands
}

fn emit_commands_with_extruders(
    layers: &[LayerCollectionIR],
    cfg: ResolvedConfig,
    extruders: BTreeMap<u32, ResolvedConfig>,
    filament_map: Vec<u32>,
    flavor: GcodeFlavor,
) -> Vec<GCodeCommand> {
    DefaultGCodeEmitter::new("jerk-test".to_string())
        .with_resolved_config(cfg)
        .with_flavor(flavor)
        .with_extruder_configs(extruders)
        .with_filament_map(filament_map)
        .emit_gcode(layers)
        .expect("emit must succeed")
        .commands
}

fn is_jerk_line(text: &str) -> bool {
    text.starts_with("M205 X")
        || text.starts_with("M207 ")
        || text.starts_with("SET_VELOCITY_LIMIT SQUARE_CORNER_VELOCITY=")
        || text.starts_with("M566")
}

fn jerk_lines(commands: &[GCodeCommand]) -> Vec<String> {
    commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Raw { text } if is_jerk_line(text) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn junction_deviation_lines(commands: &[GCodeCommand]) -> Vec<String> {
    commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Raw { text } if text.starts_with("M205 J") => Some(text.clone()),
            _ => None,
        })
        .collect()
}

const MIXED_ROLES: &[ExtrusionRole] = &[
    ExtrusionRole::OuterWall,
    ExtrusionRole::InnerWall,
    ExtrusionRole::ThinWall,
    ExtrusionRole::TopSolidInfill,
    ExtrusionRole::BottomSolidInfill,
    ExtrusionRole::SparseInfill,
    ExtrusionRole::InternalSolidInfill,
    ExtrusionRole::BridgeInfill,
    ExtrusionRole::InternalBridgeInfill,
    ExtrusionRole::Ironing,
    ExtrusionRole::GapFill,
    ExtrusionRole::SupportMaterial,
    ExtrusionRole::Skirt,
    ExtrusionRole::Brim,
];

fn mixed_fixture() -> Vec<LayerCollectionIR> {
    vec![
        with_travel(layer(0, MIXED_ROLES), 5.0, 5.0),
        with_travel(layer(1, MIXED_ROLES), 6.0, 6.0),
    ]
}

// ============================================================================
// AC-1: default byte-identity
// ============================================================================

#[test]
fn ac1_default_config_emits_zero_jerk_lines_on_mixed_roles() {
    for flavor in [
        GcodeFlavor::Marlin,
        GcodeFlavor::Marlin2,
        GcodeFlavor::Klipper,
        GcodeFlavor::RepRapFirmware,
        GcodeFlavor::Repetier,
    ] {
        let commands = emit_commands(&mixed_fixture(), ResolvedConfig::default(), flavor);
        let moves = commands
            .iter()
            .filter(|command| matches!(command, GCodeCommand::Move { .. }))
            .count();
        assert!(moves > 0, "fixture must produce moves for {flavor:?}");
        assert_eq!(
            jerk_lines(&commands),
            Vec::<String>::new(),
            "default config must emit zero jerk lines on {flavor:?}"
        );
        assert_eq!(
            junction_deviation_lines(&commands),
            Vec::<String>::new(),
            "default config must emit zero junction deviation lines on {flavor:?}"
        );
    }

    // Explicitly spelling every canonical default must be byte-identical to
    // the bare default config (default_jerk = 0 master gate).
    let mut explicit = ResolvedConfig::default();
    for (key, value) in [
        ("default_jerk", 0.0),
        ("default_junction_deviation", 0.0),
        ("infill_jerk", 9.0),
        ("initial_layer_jerk", 9.0),
        ("inner_wall_jerk", 9.0),
        ("outer_wall_jerk", 9.0),
        ("top_surface_jerk", 9.0),
        ("travel_jerk", 12.0),
    ] {
        set_float(&mut explicit, key, value);
    }
    explicit.extensions.insert(
        "initial_layer_travel_jerk".to_owned(),
        ConfigValue::FloatOrPercent {
            value: 100.0,
            is_percent: true,
        },
    );
    let default_commands = emit_commands(
        &mixed_fixture(),
        ResolvedConfig::default(),
        GcodeFlavor::Marlin2,
    );
    let explicit_commands = emit_commands(&mixed_fixture(), explicit, GcodeFlavor::Marlin2);
    assert_eq!(default_commands, explicit_commands);
}

// ============================================================================
// AC-2: role precedence and canonical seven-role is_infill
// ============================================================================

#[test]
fn ac2_role_precedence_layer0_initial_and_fallbacks() {
    let cfg = jerk_config(&[
        ("default_jerk", 8.0),
        ("initial_layer_jerk", 5.0),
        ("outer_wall_jerk", 7.0),
        ("inner_wall_jerk", 9.0),
        ("top_surface_jerk", 6.0),
        ("infill_jerk", 10.0),
        ("travel_jerk", 12.0),
    ]);
    let layers = vec![
        layer(0, &[ExtrusionRole::OuterWall]),
        layer(
            1,
            &[
                ExtrusionRole::OuterWall,
                ExtrusionRole::InnerWall,
                ExtrusionRole::TopSolidInfill,
                ExtrusionRole::SparseInfill,
                ExtrusionRole::GapFill,
                ExtrusionRole::ThinWall,
                ExtrusionRole::SupportMaterial,
                ExtrusionRole::Skirt,
                ExtrusionRole::Brim,
            ],
        ),
    ];
    let commands = emit_commands(&layers, cfg, GcodeFlavor::Marlin2);
    assert_eq!(
        jerk_lines(&commands),
        vec![
            "M205 X5 Y5",   // layer 0: initial_layer_jerk beats OuterWall
            "M205 X7 Y7",   // OuterWall
            "M205 X9 Y9",   // InnerWall
            "M205 X6 Y6",   // TopSolidInfill
            "M205 X10 Y10", // SparseInfill
            "M205 X8 Y8",   // GapFill -> default_jerk
            "M205 X9 Y9",   // ThinWall -> inner_wall_jerk
            "M205 X8 Y8",   // SupportMaterial -> default_jerk
        ],
        "Skirt and Brim stay at default_jerk 8 and dedup with the preceding line"
    );
}

#[test]
fn ac2_canonical_seven_role_is_infill_set() {
    // top_surface_jerk = 0 falls TopSolidInfill through to infill_jerk.
    let cfg = jerk_config(&[
        ("default_jerk", 8.0),
        ("outer_wall_jerk", 7.0),
        ("inner_wall_jerk", 9.0),
        ("top_surface_jerk", 0.0),
        ("infill_jerk", 10.0),
    ]);
    let infill_roles = [
        ExtrusionRole::BridgeInfill,
        ExtrusionRole::InternalBridgeInfill,
        ExtrusionRole::SparseInfill,
        ExtrusionRole::InternalSolidInfill,
        ExtrusionRole::TopSolidInfill,
        ExtrusionRole::BottomSolidInfill,
        ExtrusionRole::Ironing,
    ];
    let mut roles = Vec::new();
    for role in infill_roles {
        roles.push(ExtrusionRole::OuterWall);
        roles.push(role);
    }
    let commands = emit_commands(&[layer(1, &roles)], cfg, GcodeFlavor::Marlin2);
    let expected: Vec<String> = (0..7)
        .flat_map(|_| ["M205 X7 Y7".to_string(), "M205 X10 Y10".to_string()])
        .collect();
    assert_eq!(
        jerk_lines(&commands),
        expected,
        "all seven canonical is_infill roles must use infill_jerk"
    );
}

#[test]
fn ac2_top_surface_zero_falls_through_to_default_when_infill_zero() {
    let cfg = jerk_config(&[
        ("default_jerk", 8.0),
        ("top_surface_jerk", 0.0),
        ("infill_jerk", 0.0),
    ]);
    let commands = emit_commands(
        &[layer(1, &[ExtrusionRole::TopSolidInfill])],
        cfg,
        GcodeFlavor::Marlin2,
    );
    assert_eq!(jerk_lines(&commands), vec!["M205 X8 Y8"]);
}

// ============================================================================
// AC-3: travel jerk and initial_layer_travel_jerk (ticket 166)
// ============================================================================

#[test]
fn ac3_layer0_travel_uses_initial_layer_travel_jerk_percent_and_later_travel_jerk() {
    let cfg = jerk_config(&[("default_jerk", 8.0), ("travel_jerk", 12.0)]);
    let layers = vec![
        with_travel(layer(0, &[ExtrusionRole::OuterWall]), 5.0, 5.0),
        with_travel(layer(1, &[ExtrusionRole::OuterWall]), 6.0, 6.0),
    ];
    let commands = emit_commands(&layers, cfg, GcodeFlavor::Marlin2);
    // `initial_layer_travel_jerk` is absent in the direct fixture; the
    // canonical 100% default resolves to travel_jerk (12). The explicit 50%
    // case below pins the expansion-to-6 leg.
    assert_eq!(
        jerk_lines(&commands),
        vec!["M205 X9 Y9", "M205 X12 Y12", "M205 X9 Y9", "M205 X12 Y12"]
    );

    let mut percent_cfg = jerk_config(&[("default_jerk", 8.0), ("travel_jerk", 12.0)]);
    percent_cfg.extensions.insert(
        "initial_layer_travel_jerk".to_owned(),
        ConfigValue::FloatOrPercent {
            value: 50.0,
            is_percent: true,
        },
    );
    let commands = emit_commands(&layers, percent_cfg, GcodeFlavor::Marlin2);
    assert_eq!(
        jerk_lines(&commands),
        vec!["M205 X9 Y9", "M205 X6 Y6", "M205 X9 Y9", "M205 X12 Y12"],
        "layer-0 travel uses 50% of travel_jerk = 6; layer-1+ travel uses 12"
    );
}

#[test]
fn ac3_zero_initial_layer_travel_jerk_suppresses_layer0_travel_jerk() {
    let mut cfg = jerk_config(&[("default_jerk", 8.0), ("travel_jerk", 12.0)]);
    set_float(&mut cfg, "initial_layer_travel_jerk", 0.0);
    let layers = vec![
        with_travel(layer(0, &[ExtrusionRole::OuterWall]), 5.0, 5.0),
        with_travel(layer(1, &[ExtrusionRole::OuterWall]), 6.0, 6.0),
    ];
    let commands = emit_commands(&layers, cfg, GcodeFlavor::Marlin2);
    assert_eq!(
        jerk_lines(&commands),
        vec!["M205 X9 Y9", "M205 X12 Y12"],
        "layer-0 travel emits no jerk line; layer 1's print 9 dedups against the layer-0 print and layer-1+ travel emits 12"
    );
}

#[test]
fn ac3_zero_travel_jerk_suppresses_layer1_travel_jerk() {
    let cfg = jerk_config(&[("default_jerk", 8.0), ("travel_jerk", 0.0)]);
    let layers = vec![
        with_travel(layer(1, &[ExtrusionRole::OuterWall]), 5.0, 5.0),
        with_travel(layer(2, &[ExtrusionRole::OuterWall]), 6.0, 6.0),
    ];
    let commands = emit_commands(&layers, cfg, GcodeFlavor::Marlin2);
    assert_eq!(
        jerk_lines(&commands),
        vec!["M205 X9 Y9"],
        "zero travel_jerk suppresses later-layer travel jerk"
    );
}

// ============================================================================
// AC-4: per-extruder scoping (VectorScope::Extruder)
// ============================================================================

#[test]
fn ac4_per_extruder_jerk_switches_with_filament_map() {
    let extruder0 = jerk_config(&[("default_jerk", 8.0), ("outer_wall_jerk", 7.0)]);
    let extruder1 = jerk_config(&[("default_jerk", 8.0), ("outer_wall_jerk", 11.0)]);
    let global = jerk_config(&[("default_jerk", 8.0), ("outer_wall_jerk", 9.0)]);
    let layers = vec![layer(1, &[ExtrusionRole::OuterWall]), {
        let mut second = LayerCollectionIR {
            global_layer_index: 2,
            z: 0.6,
            ..Default::default()
        };
        second
            .ordered_entities
            .push(entity(1, ExtrusionRole::OuterWall, 1, 0.6));
        second
    }];
    let commands = emit_commands_with_extruders(
        &layers,
        global,
        BTreeMap::from([(0, extruder0), (1, extruder1)]),
        vec![0, 1],
        GcodeFlavor::Marlin2,
    );
    assert_eq!(
        jerk_lines(&commands),
        vec!["M205 X7 Y7", "M205 X11 Y11"],
        "extruder 0 outer wall emits 7; layer-boundary tool change to extruder 1 emits 11"
    );
}

// ============================================================================
// AC-5: fractional formatting, threshold, clamping, flavor matrix, shared dedup
// ============================================================================

#[test]
fn ac5_fractional_jerk_formats_without_truncation() {
    let cfg = jerk_config(&[("default_jerk", 9.5)]);
    let commands = emit_commands(
        &[layer(1, &[ExtrusionRole::GapFill])],
        cfg,
        GcodeFlavor::Marlin2,
    );
    assert_eq!(jerk_lines(&commands), vec!["M205 X9.5 Y9.5"]);
}

#[test]
fn ac5_below_threshold_emits_nothing() {
    let cfg = jerk_config(&[("default_jerk", 0.005)]);
    let commands = emit_commands(
        &[layer(1, &[ExtrusionRole::GapFill])],
        cfg,
        GcodeFlavor::Marlin2,
    );
    assert!(jerk_lines(&commands).is_empty());
}

#[test]
fn ac5_machine_max_clamping_per_flavor() {
    let mut cfg = jerk_config(&[("default_jerk", 15.0)]);
    cfg.machine_max_jerk_x = Some(MachineLimitPair {
        normal: 12.0,
        stealth: 12.0,
    });
    cfg.machine_max_jerk_y = Some(MachineLimitPair {
        normal: 10.0,
        stealth: 10.0,
    });
    let layers = [layer(1, &[ExtrusionRole::GapFill])];
    let marlin2 = emit_commands(&layers, cfg.clone(), GcodeFlavor::Marlin2);
    assert_eq!(jerk_lines(&marlin2), vec!["M205 X12 Y10"]);
    let repetier = emit_commands(&layers, cfg.clone(), GcodeFlavor::Repetier);
    assert_eq!(jerk_lines(&repetier), vec!["M207 X10"]);
    let klipper = emit_commands(&layers, cfg.clone(), GcodeFlavor::Klipper);
    assert_eq!(
        jerk_lines(&klipper),
        vec!["SET_VELOCITY_LIMIT SQUARE_CORNER_VELOCITY=10"]
    );
    let marlin = emit_commands(&layers, cfg.clone(), GcodeFlavor::Marlin);
    assert_eq!(jerk_lines(&marlin), vec!["M205 X12 Y10"]);
    let rrf = emit_commands(&layers, cfg, GcodeFlavor::RepRapFirmware);
    assert_eq!(jerk_lines(&rrf), vec!["M205 X12 Y10"]);
}

#[test]
fn ac5_shared_last_jerk_suppresses_duplicate_lines_across_print_and_travel() {
    let layers = vec![
        with_travel(layer(1, &[ExtrusionRole::GapFill]), 5.0, 5.0),
        with_travel(layer(2, &[ExtrusionRole::GapFill]), 6.0, 6.0),
    ];

    // travel_jerk == default_jerk: one line total across print and travel.
    let same = jerk_config(&[("default_jerk", 8.0), ("travel_jerk", 8.0)]);
    let commands = emit_commands(&layers, same, GcodeFlavor::Marlin2);
    assert_eq!(jerk_lines(&commands), vec!["M205 X8 Y8"]);

    // Different travel_jerk: print 8 -> travel 12 -> print 8 -> travel 12.
    // A separate print/travel dedup state would suppress the second print 8.
    let different = jerk_config(&[("default_jerk", 8.0), ("travel_jerk", 12.0)]);
    let commands = emit_commands(&layers, different, GcodeFlavor::Marlin2);
    assert_eq!(
        jerk_lines(&commands),
        vec!["M205 X8 Y8", "M205 X12 Y12", "M205 X8 Y8", "M205 X12 Y12"]
    );
}

#[test]
fn ac5_klipper_jerk_only_uses_set_accel_and_jerk() {
    let cfg = jerk_config(&[("default_jerk", 8.0)]);
    let commands = emit_commands(
        &[layer(1, &[ExtrusionRole::GapFill])],
        cfg,
        GcodeFlavor::Klipper,
    );
    assert_eq!(
        jerk_lines(&commands),
        vec!["SET_VELOCITY_LIMIT SQUARE_CORNER_VELOCITY=8"]
    );
    assert!(
        commands.iter().all(|command| !matches!(
            command,
            GCodeCommand::Raw { text } if text.starts_with("M566")
        )),
        "M566 is owned by packet 27's envelope, never this path"
    );
}

// ============================================================================
// AC-6: first-layer junction deviation (single owner)
// ============================================================================

fn jd_config() -> ResolvedConfig {
    let mut cfg = ResolvedConfig::default();
    // Isolate layer-0 process_layer output from packet 27's machine envelope.
    cfg.extensions.insert(
        "emit_machine_limits_to_gcode".to_owned(),
        ConfigValue::Bool(false),
    );
    set_float(&mut cfg, "default_jerk", 0.0);
    set_float(&mut cfg, "default_junction_deviation", 0.05);
    cfg.extensions.insert(
        "machine_max_junction_deviation".to_owned(),
        ConfigValue::List(vec![ConfigValue::Float(0.1), ConfigValue::Float(0.1)]),
    );
    cfg
}

#[test]
fn ac6_layer0_emits_junction_deviation_once_even_with_default_jerk_zero() {
    let layers = vec![
        layer(0, &[ExtrusionRole::OuterWall]),
        layer(1, &[ExtrusionRole::OuterWall]),
    ];
    let commands = emit_commands(&layers, jd_config(), GcodeFlavor::Marlin2);
    assert_eq!(jerk_lines(&commands), Vec::<String>::new());
    assert_eq!(junction_deviation_lines(&commands), vec!["M205 J0.050"]);
    let jd_at = commands
        .iter()
        .position(|command| matches!(command, GCodeCommand::Raw { text } if text == "M205 J0.050"))
        .expect("layer-0 junction deviation line");
    let second_layer_at = commands
        .iter()
        .enumerate()
        .filter(
            |(_, command)| matches!(command, GCodeCommand::Raw { text } if text == ";LAYER_CHANGE"),
        )
        .nth(1)
        .map(|(index, _)| index)
        .expect("second layer header");
    assert!(
        jd_at < second_layer_at,
        "junction deviation must be emitted on layer 0 only"
    );
}

#[test]
fn ac6_junction_deviation_clamps_zero_and_flavor_gate() {
    let layers = [layer(0, &[ExtrusionRole::OuterWall])];

    let mut clamped = jd_config();
    clamped.extensions.insert(
        "machine_max_junction_deviation".to_owned(),
        ConfigValue::List(vec![ConfigValue::Float(0.03), ConfigValue::Float(0.03)]),
    );
    let commands = emit_commands(&layers, clamped, GcodeFlavor::Marlin2);
    assert_eq!(junction_deviation_lines(&commands), vec!["M205 J0.030"]);

    let mut zero_jd = jd_config();
    set_float(&mut zero_jd, "default_junction_deviation", 0.0);
    let commands = emit_commands(&layers, zero_jd, GcodeFlavor::Marlin2);
    assert!(junction_deviation_lines(&commands).is_empty());

    let mut unset_max = jd_config();
    unset_max
        .extensions
        .remove("machine_max_junction_deviation");
    let commands = emit_commands(&layers, unset_max, GcodeFlavor::Marlin2);
    assert!(
        junction_deviation_lines(&commands).is_empty(),
        "unset machine_max_junction_deviation (0) emits no M205 J"
    );

    for flavor in [
        GcodeFlavor::Marlin,
        GcodeFlavor::Klipper,
        GcodeFlavor::RepRapFirmware,
        GcodeFlavor::Repetier,
    ] {
        let commands = emit_commands(&layers, jd_config(), flavor);
        assert!(
            junction_deviation_lines(&commands).is_empty(),
            "non-Marlin2 flavor {flavor:?} must emit no M205 J"
        );
    }
}

// ============================================================================
// AC-N1: master gate default_jerk = 0
// ============================================================================

#[test]
fn ac_n1_default_jerk_zero_suppresses_all_jerk_commands_even_with_role_values() {
    let non_zero_roles = [
        ("initial_layer_jerk", 5.0),
        ("outer_wall_jerk", 7.0),
        ("inner_wall_jerk", 9.0),
        ("top_surface_jerk", 6.0),
        ("infill_jerk", 10.0),
        ("travel_jerk", 12.0),
        ("initial_layer_travel_jerk", 6.0),
    ];
    for flavor in [
        GcodeFlavor::Marlin,
        GcodeFlavor::Marlin2,
        GcodeFlavor::Klipper,
        GcodeFlavor::RepRapFirmware,
        GcodeFlavor::Repetier,
    ] {
        let mut cfg = jerk_config(&non_zero_roles);
        set_float(&mut cfg, "default_jerk", 0.0);
        let commands = emit_commands(&mixed_fixture(), cfg, flavor);
        assert_eq!(
            jerk_lines(&commands),
            Vec::<String>::new(),
            "default_jerk = 0 must suppress print and travel jerk on {flavor:?}"
        );
        assert!(junction_deviation_lines(&commands).is_empty());
    }
}

// ============================================================================
// AC-N2: bounds and non-numeric spelling (object-scope denial is covered by
// `scope_eligibility_tdd` / `automatic_value_expansion_tdd`)
// ============================================================================

#[test]
fn ac_n2_invalid_values_are_rejected_naming_the_key() {
    let layers = [layer(0, &[ExtrusionRole::OuterWall])];
    for (key, value) in [
        ("default_jerk", ConfigValue::Float(-1.0)),
        ("outer_wall_jerk", ConfigValue::Float(-1.0)),
        ("default_junction_deviation", ConfigValue::Float(0.31)),
        (
            "default_jerk",
            ConfigValue::String("not-a-number".to_owned()),
        ),
        (
            "initial_layer_travel_jerk",
            ConfigValue::String("nope".to_owned()),
        ),
    ] {
        let mut cfg = ResolvedConfig::default();
        cfg.extensions.insert(key.to_owned(), value);
        let error = DefaultGCodeEmitter::new("jerk-test".to_string())
            .with_resolved_config(cfg)
            .with_flavor(GcodeFlavor::Marlin2)
            .emit_gcode(&layers)
            .expect_err("invalid jerk value must be rejected");
        let rendered = error.to_string();
        assert!(rendered.contains(key), "error must name {key}: {rendered}");
    }
}
