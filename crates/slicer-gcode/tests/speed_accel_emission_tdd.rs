#![allow(missing_docs)]

//! Packet `orca-feature-gaps_35_speed-acceleration-emitter` TDD coverage.
//!
//! Oracle: canonical `GCode::_extrude` / `GCode::travel_to` (`GCode.cpp`),
//! `GCodeWriter::set_acceleration_internal` (`GCodeWriter.cpp`), and
//! `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`) defaults. The config
//! registry side (AC-3 base_key expansion, AC-4 object-scope denial, AC-N2
//! bounds/domain rejections) is covered by `slicer-config`'s
//! `automatic_value_expansion_tdd` and `scope_eligibility_tdd` because
//! `slicer-gcode` has no config-resolver dependency.

use std::collections::BTreeMap;

use slicer_gcode::{
    DefaultGCodeEmitter, DefaultGCodeSerializer, GCodeEmitter, GCodeSerializer, GcodeFlavor,
};
use slicer_ir::resolved_config::MachineLimitPair;
use slicer_ir::{
    ConfigValue, ExtrusionPath3D, ExtrusionRole, GCodeCommand, GCodeIR, LayerCollectionIR,
    ObjectId, Point3WithWidth, PrintEntity, RegionKey, ResolvedConfig, TravelMove,
};
use slicer_sdk::test_support::fixtures::extrusion_path3d_base;
use slicer_sdk::test_support::fixtures::print_entity_base;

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

fn two_point_path() -> Vec<Point3WithWidth> {
    vec![point(0.0, 0.0, 0.2), point(10.0, 0.0, 0.2)]
}

fn entity(id: u64, role: ExtrusionRole, tool: u32) -> PrintEntity {
    PrintEntity {
        entity_id: id,
        path: ExtrusionPath3D {
            points: two_point_path(),
            ..extrusion_path3d_base(role.clone())
        },
        tool_index: tool,
        region_key: RegionKey {
            global_layer_index: 0,
            object_id: ObjectId::from("test-object"),
            region_id: 0u64,
            variant_chain: Vec::new(),
        },
        ..print_entity_base(role)
    }
}

fn overhang_marked_entity(id: u64, role: ExtrusionRole, tool: u32) -> PrintEntity {
    let mut entity = entity(id, role, tool);
    entity.path.points[0].overhang_quartile = Some(1);
    entity
}

fn travel(entity_id: u64, x: f32, y: f32) -> TravelMove {
    // exhaustive: fixture pins every TravelMove field.
    TravelMove {
        entity_id,
        x: Some(x),
        y: Some(y),
        z: None,
        f: None,
    }
}

fn layer(
    global_layer_index: u32,
    entities: Vec<PrintEntity>,
    travel_moves: Vec<TravelMove>,
) -> LayerCollectionIR {
    LayerCollectionIR {
        global_layer_index,
        z: 0.2 + 0.2 * global_layer_index as f32,
        ordered_entities: entities,
        travel_moves,
        ..Default::default()
    }
}

fn is_percent_acceleration_key(key: &str) -> bool {
    matches!(
        key,
        "bridge_acceleration"
            | "sparse_infill_acceleration"
            | "internal_solid_infill_acceleration"
            | "initial_layer_travel_acceleration"
    )
}

/// Set an acceleration value in the shape `resolve_scope_stack` would leave
/// in `extensions` (expanded `FloatOrPercent { is_percent: false }` for the
/// four percent-typed keys, plain `Float` for the six float keys).
fn set_accel(config: &mut ResolvedConfig, key: &str, value: f64) {
    let value = if is_percent_acceleration_key(key) {
        ConfigValue::FloatOrPercent {
            value,
            is_percent: false,
        }
    } else {
        ConfigValue::Float(value)
    };
    config.extensions.insert(key.to_owned(), value);
}

/// The resolved defaults seeded from `HOST_RUNTIME_KEYS` / canonical
/// `PrintConfig.cpp`: `default=500`, `initial_layer=300`,
/// `inner_wall=10000`, `outer_wall=500`, `top_surface=500`, `travel=10000`,
/// `bridge=50% of 500 = 250`, `sparse=100% of 500 = 500`,
/// `internal_solid=100% of 500 = 500`, `initial_layer_travel=100% of 10000 = 10000`,
/// `accel_to_decel_enable=true`, `accel_to_decel_factor=50`.
fn default_accel_config() -> ResolvedConfig {
    let mut config = ResolvedConfig::default();
    config
        .extensions
        .insert("accel_to_decel_enable".to_owned(), ConfigValue::Bool(true));
    config.extensions.insert(
        "accel_to_decel_factor".to_owned(),
        ConfigValue::Percent(50.0),
    );
    for (key, value) in [
        ("default_acceleration", 500.0),
        ("initial_layer_acceleration", 300.0),
        ("inner_wall_acceleration", 10000.0),
        ("outer_wall_acceleration", 500.0),
        ("top_surface_acceleration", 500.0),
        ("travel_acceleration", 10000.0),
        ("bridge_acceleration", 250.0),
        ("sparse_infill_acceleration", 500.0),
        ("internal_solid_infill_acceleration", 500.0),
        ("initial_layer_travel_acceleration", 10000.0),
    ] {
        set_accel(&mut config, key, value);
    }
    config
}

fn emitter(config: ResolvedConfig, flavor: GcodeFlavor) -> DefaultGCodeEmitter {
    DefaultGCodeEmitter::new("packet-35-test".to_string())
        .with_resolved_config(config)
        .with_flavor(flavor)
}

fn is_acceleration_line(text: &str) -> bool {
    text.starts_with("M204 ")
        || text.starts_with("M201 ")
        || text.starts_with("M202 ")
        || text.starts_with("SET_VELOCITY_LIMIT")
}

fn acceleration_commands(ir: &GCodeIR) -> Vec<String> {
    ir.commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Raw { text } if is_acceleration_line(text) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn emit(emitter: &DefaultGCodeEmitter, layers: &[LayerCollectionIR]) -> GCodeIR {
    emitter
        .emit_gcode(layers)
        .expect("packet-35 fixture must emit")
}

/// AC-1: default config under `marlin2` emits layer-0 `M204 P300`, layer-0
/// travel `M204 T10000`, and layer-1 `M204 P500` / `M204 P10000` (inner wall)
/// with change-dedup active (same-valued travels emit once).
#[test]
fn default_config_marlin2_emits_canonical_acceleration_sequence() {
    let layers = [
        layer(
            0,
            vec![
                entity(1, ExtrusionRole::OuterWall, 0),
                entity(2, ExtrusionRole::InnerWall, 0),
                entity(3, ExtrusionRole::SparseInfill, 0),
                entity(4, ExtrusionRole::TopSolidInfill, 0),
            ],
            vec![travel(4, 20.0, 20.0)],
        ),
        layer(
            1,
            vec![
                entity(5, ExtrusionRole::OuterWall, 0),
                entity(6, ExtrusionRole::InnerWall, 0),
                entity(7, ExtrusionRole::SparseInfill, 0),
                entity(8, ExtrusionRole::TopSolidInfill, 0),
            ],
            vec![travel(8, 30.0, 30.0)],
        ),
    ];

    let ir = emit(
        &emitter(default_accel_config(), GcodeFlavor::Marlin2),
        &layers,
    );
    assert_eq!(
        acceleration_commands(&ir),
        [
            "M204 P300",
            "M204 T10000",
            "M204 P500",
            "M204 P10000",
            "M204 P500",
        ]
        .map(str::to_owned)
    );

    // The Raw lines serialize on their own lines (no doubled newline).
    let output = DefaultGCodeSerializer::default()
        .serialize_gcode(&ir)
        .expect("serialize must succeed");
    let lines: Vec<&str> = output.lines().collect();
    for expected in ["M204 P300", "M204 T10000", "M204 P500", "M204 P10000"] {
        assert!(
            lines.contains(&expected),
            "expected exact serialized line `{expected}`, got lines:\n{output}"
        );
    }
}

/// AC-2: canonical 8-step print precedence with distinct values per role,
/// including `ThinWall -> inner`, `BridgeInfill`/`InternalBridgeInfill` and an
/// overhang-marked wall -> bridge, `BottomSolidInfill`/`GapFill`/support/
/// `Skirt`/`Brim` -> default; layer-0 print uses `initial_layer_acceleration`;
/// layer-0 travel uses `initial_layer_travel_acceleration` (50% -> 5000) and
/// layer-1 travel uses `travel_acceleration` (9000).
#[test]
fn role_precedence_and_travel_selection_match_canonical_order() {
    let mut config = default_accel_config();
    set_accel(&mut config, "default_acceleration", 500.0);
    set_accel(&mut config, "initial_layer_acceleration", 111.0);
    set_accel(&mut config, "outer_wall_acceleration", 777.0);
    set_accel(&mut config, "inner_wall_acceleration", 6666.0);
    set_accel(&mut config, "top_surface_acceleration", 888.0);
    set_accel(&mut config, "bridge_acceleration", 444.0);
    set_accel(&mut config, "sparse_infill_acceleration", 333.0);
    set_accel(&mut config, "internal_solid_infill_acceleration", 222.0);
    set_accel(&mut config, "travel_acceleration", 9000.0);
    set_accel(&mut config, "initial_layer_travel_acceleration", 5000.0);

    let layers = [
        layer(
            0,
            vec![entity(1, ExtrusionRole::OuterWall, 0)],
            vec![travel(1, 5.0, 5.0)],
        ),
        layer(
            1,
            vec![
                entity(2, ExtrusionRole::OuterWall, 0),
                entity(3, ExtrusionRole::ThinWall, 0),
                entity(4, ExtrusionRole::InnerWall, 0),
                entity(5, ExtrusionRole::TopSolidInfill, 0),
                entity(6, ExtrusionRole::BridgeInfill, 0),
                entity(7, ExtrusionRole::InternalBridgeInfill, 0),
                entity(8, ExtrusionRole::SparseInfill, 0),
                entity(9, ExtrusionRole::InternalSolidInfill, 0),
                entity(10, ExtrusionRole::BottomSolidInfill, 0),
                entity(11, ExtrusionRole::GapFill, 0),
                entity(12, ExtrusionRole::SupportMaterial, 0),
                entity(13, ExtrusionRole::Skirt, 0),
                entity(14, ExtrusionRole::Brim, 0),
                overhang_marked_entity(15, ExtrusionRole::OuterWall, 0),
            ],
            vec![travel(15, 25.0, 25.0)],
        ),
    ];

    let ir = emit(&emitter(config, GcodeFlavor::Marlin2), &layers);
    assert_eq!(
        acceleration_commands(&ir),
        [
            "M204 P111",
            "M204 T5000",
            "M204 P777",
            "M204 P6666",
            "M204 P888",
            "M204 P444",
            "M204 P333",
            "M204 P222",
            "M204 P500",
            "M204 P444",
            "M204 T9000",
        ]
        .map(str::to_owned)
    );
}

/// AC-2 zero-arm fallthrough: a role whose acceleration key is `0.0` falls
/// through to `default_acceleration`, and a `0.0` `initial_layer_acceleration`
/// falls through on layer 0 too.
#[test]
fn zero_role_acceleration_arms_fall_through_to_default() {
    let mut config = default_accel_config();
    set_accel(&mut config, "default_acceleration", 500.0);
    set_accel(&mut config, "initial_layer_acceleration", 0.0);
    set_accel(&mut config, "outer_wall_acceleration", 0.0);
    set_accel(&mut config, "top_surface_acceleration", 0.0);
    set_accel(&mut config, "bridge_acceleration", 0.0);
    set_accel(&mut config, "sparse_infill_acceleration", 0.0);
    set_accel(&mut config, "internal_solid_infill_acceleration", 0.0);

    let layers = [
        layer(0, vec![entity(1, ExtrusionRole::OuterWall, 0)], Vec::new()),
        layer(
            1,
            vec![
                entity(2, ExtrusionRole::OuterWall, 0),
                entity(3, ExtrusionRole::TopSolidInfill, 0),
                entity(4, ExtrusionRole::SparseInfill, 0),
                entity(5, ExtrusionRole::InternalSolidInfill, 0),
                overhang_marked_entity(6, ExtrusionRole::OuterWall, 0),
            ],
            Vec::new(),
        ),
    ];

    let ir = emit(&emitter(config, GcodeFlavor::Marlin2), &layers);
    assert_eq!(
        acceleration_commands(&ir),
        ["M204 P500".to_string()],
        "every zero arm must fall through to default_acceleration (500)"
    );
}

/// AC-2 travel suppression: a zero `initial_layer_travel_acceleration`
/// suppresses layer-0 travels only, while layer-1 emits `travel_acceleration`.
#[test]
fn zero_initial_layer_travel_acceleration_suppresses_only_first_layer() {
    let mut config = default_accel_config();
    set_accel(&mut config, "travel_acceleration", 9000.0);
    set_accel(&mut config, "initial_layer_travel_acceleration", 0.0);
    let layers = [
        layer(
            0,
            vec![entity(1, ExtrusionRole::OuterWall, 0)],
            vec![travel(1, 5.0, 5.0)],
        ),
        layer(
            1,
            vec![entity(2, ExtrusionRole::OuterWall, 0)],
            vec![travel(2, 7.0, 7.0)],
        ),
    ];
    let ir = emit(&emitter(config, GcodeFlavor::Marlin2), &layers);
    assert_eq!(
        acceleration_commands(&ir),
        ["M204 P300", "M204 P500", "M204 T9000"].map(str::to_owned),
        "layer-0 travel must be suppressed while layer-1 travel emits"
    );
}

/// Canonical rounding `(acceleration + 0.5).floor()` on fractional values.
#[test]
fn acceleration_rounding_uses_floor_plus_half() {
    let mut config = default_accel_config();
    set_accel(&mut config, "outer_wall_acceleration", 301.4);
    set_accel(&mut config, "inner_wall_acceleration", 301.5);
    let layers = [layer(
        1,
        vec![
            entity(1, ExtrusionRole::OuterWall, 0),
            entity(2, ExtrusionRole::InnerWall, 0),
        ],
        Vec::new(),
    )];
    let ir = emit(&emitter(config, GcodeFlavor::Marlin2), &layers);
    assert_eq!(
        acceleration_commands(&ir),
        ["M204 P301", "M204 P302"].map(str::to_owned),
        "301.4 rounds to 301 and 301.5 rounds up to 302"
    );
}

/// AC-4 emitter half: per-extruder configs selected by `filament_map` switch
/// acceleration between extruder 0 (`500`) and extruder 1 (`2000`).
#[test]
fn per_extruder_acceleration_switches_by_filament_map() {
    let mut extruder0 = default_accel_config();
    set_accel(&mut extruder0, "outer_wall_acceleration", 500.0);
    let mut extruder1 = default_accel_config();
    set_accel(&mut extruder1, "outer_wall_acceleration", 2000.0);
    let configs = BTreeMap::from([(0u32, extruder0), (1u32, extruder1)]);

    let emitter = emitter(default_accel_config(), GcodeFlavor::Marlin2)
        .with_extruder_configs(configs)
        .with_filament_map(vec![0, 1]);
    let layers = [
        layer(1, vec![entity(1, ExtrusionRole::OuterWall, 0)], Vec::new()),
        layer(2, vec![entity(2, ExtrusionRole::OuterWall, 1)], Vec::new()),
    ];
    let ir = emit(&emitter, &layers);
    assert_eq!(
        acceleration_commands(&ir),
        ["M204 P500", "M204 P2000"].map(str::to_owned)
    );
}

/// AC-5: flavor command forms for print acceleration, Klipper
/// `ACCEL_TO_DECEL` integer division and `enable = false` omission.
#[test]
fn acceleration_flavor_forms_and_klipper_accel_to_decel() {
    let single_outer_layer = [layer(
        1,
        vec![entity(1, ExtrusionRole::OuterWall, 0)],
        Vec::new(),
    )];
    for (flavor, expected) in [
        (GcodeFlavor::Marlin, "M204 S500"),
        (GcodeFlavor::Marlin2, "M204 P500"),
        (GcodeFlavor::RepRapFirmware, "M204 P500"),
        (GcodeFlavor::Repetier, "M201 X500 Y500"),
        (
            GcodeFlavor::Klipper,
            "SET_VELOCITY_LIMIT ACCEL=500 ACCEL_TO_DECEL=250",
        ),
    ] {
        let ir = emit(
            &emitter(default_accel_config(), flavor),
            &single_outer_layer,
        );
        assert_eq!(
            acceleration_commands(&ir),
            [expected.to_string()],
            "wrong acceleration form for {flavor:?}"
        );
    }

    // `accel_to_decel_enable = false` omits the suffix.
    let mut disabled = default_accel_config();
    disabled
        .extensions
        .insert("accel_to_decel_enable".to_owned(), ConfigValue::Bool(false));
    let ir = emit(
        &emitter(disabled, GcodeFlavor::Klipper),
        &single_outer_layer,
    );
    assert_eq!(
        acceleration_commands(&ir),
        ["SET_VELOCITY_LIMIT ACCEL=500".to_string()]
    );

    // Integer division: 301 * 50 / 100 = 150.
    let mut odd = default_accel_config();
    set_accel(&mut odd, "outer_wall_acceleration", 301.4);
    let ir = emit(&emitter(odd, GcodeFlavor::Klipper), &single_outer_layer);
    assert_eq!(
        acceleration_commands(&ir),
        ["SET_VELOCITY_LIMIT ACCEL=301 ACCEL_TO_DECEL=150".to_string()]
    );
}

/// AC-5 travel command forms: separate-travel flavors emit `M204 T` /
/// `M202`, while `Marlin` and `Klipper` reuse the print-form command and
/// shared `last_accel` state.
#[test]
fn travel_acceleration_flavor_forms_follow_set_acceleration_internal() {
    let layers = [layer(
        1,
        vec![entity(1, ExtrusionRole::OuterWall, 0)],
        vec![travel(1, 20.0, 20.0)],
    )];
    let mut config = default_accel_config();
    set_accel(&mut config, "travel_acceleration", 9000.0);

    for (flavor, expected) in [
        (GcodeFlavor::Marlin2, ["M204 P500", "M204 T9000"].as_slice()),
        (
            GcodeFlavor::RepRapFirmware,
            ["M204 P500", "M204 T9000"].as_slice(),
        ),
        (
            GcodeFlavor::Repetier,
            ["M201 X500 Y500", "M202 X9000 Y9000"].as_slice(),
        ),
        (GcodeFlavor::Marlin, ["M204 S500", "M204 S9000"].as_slice()),
        (
            GcodeFlavor::Klipper,
            [
                "SET_VELOCITY_LIMIT ACCEL=500 ACCEL_TO_DECEL=250",
                "SET_VELOCITY_LIMIT ACCEL=9000 ACCEL_TO_DECEL=4500",
            ]
            .as_slice(),
        ),
    ] {
        let ir = emit(&emitter(config.clone(), flavor), &layers);
        assert_eq!(
            acceleration_commands(&ir),
            expected
                .iter()
                .map(|line| (*line).to_owned())
                .collect::<Vec<_>>(),
            "wrong travel acceleration form for {flavor:?}"
        );
    }
}

/// AC-5 machine-max clamping: print accel clamps to
/// `machine_max_acceleration_extruding.normal` and travel accel clamps to
/// `machine_max_acceleration_travel.normal`.
#[test]
fn machine_max_acceleration_clamps_print_and_travel() {
    let mut config = default_accel_config();
    set_accel(&mut config, "outer_wall_acceleration", 5000.0);
    set_accel(&mut config, "travel_acceleration", 9000.0);
    config.machine_max_acceleration_extruding = Some(MachineLimitPair {
        normal: 2000.0,
        stealth: 1000.0,
    });
    config.machine_max_acceleration_travel = Some(MachineLimitPair {
        normal: 6000.0,
        stealth: 3000.0,
    });
    let layers = [layer(
        1,
        vec![entity(1, ExtrusionRole::OuterWall, 0)],
        vec![travel(1, 20.0, 20.0)],
    )];
    let ir = emit(&emitter(config, GcodeFlavor::Marlin2), &layers);
    assert_eq!(
        acceleration_commands(&ir),
        ["M204 P2000", "M204 T6000"].map(str::to_owned),
        "print and travel accelerations must clamp to the normal machine-max limits"
    );
}

/// AC-6 change-dedup: consecutive same-valued print/travel entries emit once;
/// print and separate-travel dedup states are independent; a later change
/// re-emits.
#[test]
fn change_dedup_is_independent_for_print_and_separate_travel() {
    let layers = [layer(
        1,
        vec![
            entity(1, ExtrusionRole::OuterWall, 0),
            entity(2, ExtrusionRole::OuterWall, 0),
            entity(3, ExtrusionRole::InnerWall, 0),
            entity(4, ExtrusionRole::OuterWall, 0),
        ],
        vec![travel(1, 10.0, 10.0), travel(2, 20.0, 20.0)],
    )];
    let ir = emit(
        &emitter(default_accel_config(), GcodeFlavor::Marlin2),
        &layers,
    );
    assert_eq!(
        acceleration_commands(&ir),
        ["M204 P500", "M204 T10000", "M204 P10000", "M204 P500"].map(str::to_owned),
        "consecutive duplicates must collapse; a value change re-emits"
    );
}

/// AC-N1 negative control: `default_acceleration = 0` suppresses every
/// acceleration command on all flavors even with non-zero role/travel values;
/// the same fixture with default `500` emits (positive control).
#[test]
fn zero_default_acceleration_master_gate_emits_nothing() {
    let mut gated = default_accel_config();
    set_accel(&mut gated, "default_acceleration", 0.0);
    set_accel(&mut gated, "initial_layer_acceleration", 300.0);
    set_accel(&mut gated, "inner_wall_acceleration", 7777.0);
    set_accel(&mut gated, "outer_wall_acceleration", 888.0);
    set_accel(&mut gated, "top_surface_acceleration", 999.0);
    set_accel(&mut gated, "bridge_acceleration", 444.0);
    set_accel(&mut gated, "sparse_infill_acceleration", 333.0);
    set_accel(&mut gated, "internal_solid_infill_acceleration", 222.0);
    set_accel(&mut gated, "travel_acceleration", 9000.0);
    set_accel(&mut gated, "initial_layer_travel_acceleration", 5000.0);

    let layers = [
        layer(
            0,
            vec![
                entity(1, ExtrusionRole::OuterWall, 0),
                entity(2, ExtrusionRole::BridgeInfill, 0),
            ],
            vec![travel(2, 5.0, 5.0)],
        ),
        layer(
            1,
            vec![
                entity(3, ExtrusionRole::OuterWall, 0),
                entity(4, ExtrusionRole::InnerWall, 0),
                entity(5, ExtrusionRole::SparseInfill, 0),
            ],
            vec![travel(5, 15.0, 15.0)],
        ),
    ];

    for flavor in [
        GcodeFlavor::Marlin,
        GcodeFlavor::Marlin2,
        GcodeFlavor::Klipper,
        GcodeFlavor::RepRapFirmware,
        GcodeFlavor::Repetier,
    ] {
        let ir = emit(&emitter(gated.clone(), flavor), &layers);
        assert!(
            acceleration_commands(&ir).is_empty(),
            "default_acceleration = 0 must emit zero acceleration commands on {flavor:?}, got {:?}",
            acceleration_commands(&ir)
        );
    }

    // Positive control: the identical fixture with default_acceleration = 500
    // does emit, so the negative control is not vacuous.
    let positive = emit(
        &emitter(default_accel_config(), GcodeFlavor::Marlin2),
        &layers,
    );
    assert!(
        !acceleration_commands(&positive).is_empty(),
        "positive control must emit acceleration commands"
    );
}
