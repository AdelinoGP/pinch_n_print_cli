//! Issue 189 emission tests: canonical `ExtrusionRole::OverhangPerimeter`
//! behavior at the G-code seam — `;TYPE:Overhang wall`, bridge-speed base,
//! first-layer perimeter speed, bridge acceleration, and role-based
//! `overhang_flow_ratio`.

#![allow(missing_docs)]

use slicer_gcode::{DefaultGCodeEmitter, DefaultGCodeSerializer, GCodeEmitter, GCodeSerializer};
use slicer_ir::{
    ConfigValue, ExtrusionPath3D, ExtrusionRole, FeedrateConfig, GCodeCommand, GCodeIR,
    LayerCollectionIR, Point3WithWidth, PrintEntity, RegionKey, ResolvedConfig,
};
use slicer_sdk::test_support::fixtures::{extrusion_path3d_base, print_entity_base};

const WIDTH_MM: f32 = 0.4;
const LAYER_HEIGHT: f32 = 0.2;
const SEGMENT_MM: f32 = 10.0;
const FILAMENT_DIAMETER_MM: f32 = 1.75;

fn point(x: f32, z: f32) -> Point3WithWidth {
    Point3WithWidth {
        x,
        y: 0.0,
        z,
        width: WIDTH_MM,
        flow_factor: 1.0,
        ..Default::default()
    }
}

fn entity(entity_id: u64, role: ExtrusionRole, layer_index: u32) -> PrintEntity {
    let z = 0.2 + 0.2 * layer_index as f32;
    PrintEntity {
        entity_id,
        tool_index: 0,
        path: ExtrusionPath3D {
            points: vec![point(0.0, z), point(SEGMENT_MM, z)],
            role: role.clone(),
            order_lock: None,
            ..extrusion_path3d_base(role.clone())
        },
        region_key: RegionKey {
            region_id: entity_id,
            global_layer_index: layer_index,
            object_id: "obj".to_string(),
            variant_chain: Vec::new(),
        },
        ..print_entity_base(role)
    }
}

fn layer(layer_index: u32, entities: Vec<PrintEntity>) -> LayerCollectionIR {
    LayerCollectionIR {
        global_layer_index: layer_index,
        z: 0.2 + 0.2 * layer_index as f32,
        ordered_entities: entities,
        ..Default::default()
    }
}

fn emitter(config: ResolvedConfig, feedrate: FeedrateConfig) -> DefaultGCodeEmitter {
    DefaultGCodeEmitter::new_with_config("issue-189-test".to_string(), feedrate)
        .with_resolved_config(config)
}

fn raw_texts(ir: &GCodeIR) -> Vec<String> {
    ir.commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Raw { text } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn extruding_moves(ir: &GCodeIR, role: &ExtrusionRole) -> Vec<(f32, f32)> {
    ir.commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Move {
                e: Some(e),
                f: Some(f),
                role: move_role,
                ..
            } if move_role == role && *e > 0.0 => Some((*e, *f)),
            _ => None,
        })
        .collect()
}

fn role_deltas(ir: &GCodeIR, role: &ExtrusionRole) -> Vec<f32> {
    let mut last_e = 0.0_f32;
    let mut deltas = Vec::new();
    for command in &ir.commands {
        if let GCodeCommand::Move {
            e: Some(e_absolute),
            role: move_role,
            ..
        } = command
        {
            let delta = *e_absolute - last_e;
            last_e = *e_absolute;
            if move_role == role && delta > 0.0 {
                deltas.push(delta);
            }
        }
    }
    deltas
}

fn percent_accel(key: &str, value: f64) -> ConfigValue {
    if matches!(
        key,
        "bridge_acceleration"
            | "sparse_infill_acceleration"
            | "internal_solid_infill_acceleration"
            | "initial_layer_travel_acceleration"
    ) {
        ConfigValue::FloatOrPercent {
            value,
            is_percent: false,
        }
    } else {
        ConfigValue::Float(value)
    }
}

fn filament_area() -> f32 {
    let radius = FILAMENT_DIAMETER_MM * 0.5;
    std::f32::consts::PI * radius * radius
}

fn expected_e(factor: f64) -> f64 {
    f64::from(SEGMENT_MM) * f64::from(WIDTH_MM) * f64::from(LAYER_HEIGHT) * factor
        / f64::from(filament_area())
}

#[test]
fn orca_profile_labels_overhang_wall_and_neutral_profile_names_the_role() {
    let config = ResolvedConfig {
        gcode_resolution: 0.0,
        min_segment_length: 0.0,
        ..ResolvedConfig::default()
    };
    let row = layer(
        1,
        vec![
            entity(1, ExtrusionRole::OuterWall, 1),
            entity(2, ExtrusionRole::OverhangPerimeter, 1),
            entity(3, ExtrusionRole::OuterWall, 1),
        ],
    );
    let ir = emitter(config.clone(), FeedrateConfig::default())
        .emit_gcode(&[row])
        .expect("emit");

    let texts = raw_texts(&ir);
    let labels: Vec<&str> = texts
        .iter()
        .map(String::as_str)
        .filter(|text| text.starts_with(";TYPE:"))
        .collect();
    assert_eq!(
        labels,
        vec![
            ";TYPE:Outer wall",
            ";TYPE:Overhang wall",
            ";TYPE:Outer wall"
        ],
        "Orca compatibility must emit ;TYPE:Overhang wall at role transitions"
    );

    let neutral = DefaultGCodeEmitter::new_with_config(
        "issue-189-test".to_string(),
        FeedrateConfig::default(),
    )
    .with_resolved_config(config)
    .with_compat_profile(slicer_gcode::CompatProfile::Neutral);
    let neutral_ir = neutral
        .emit_gcode(&[layer(
            1,
            vec![entity(1, ExtrusionRole::OverhangPerimeter, 1)],
        )])
        .expect("emit neutral");
    let neutral_texts = raw_texts(&neutral_ir);
    assert!(
        neutral_texts
            .iter()
            .any(|text| text == ";TYPE:OverhangPerimeter"),
        "neutral profile must label the role as ;TYPE:OverhangPerimeter, got {neutral_texts:?}"
    );
}

#[test]
fn consecutive_overhang_walls_emit_one_type_label() {
    let config = ResolvedConfig {
        gcode_resolution: 0.0,
        min_segment_length: 0.0,
        ..ResolvedConfig::default()
    };
    let row = layer(
        1,
        vec![
            entity(1, ExtrusionRole::OverhangPerimeter, 1),
            entity(2, ExtrusionRole::OverhangPerimeter, 1),
        ],
    );
    let ir = emitter(config, FeedrateConfig::default())
        .emit_gcode(&[row])
        .expect("emit");
    let count = raw_texts(&ir)
        .iter()
        .filter(|text| *text == ";TYPE:Overhang wall")
        .count();
    assert_eq!(
        count, 1,
        "two consecutive OverhangPerimeter entities must share one ;TYPE label"
    );
}

#[test]
fn overhang_perimeter_uses_bridge_speed_and_first_layer_perimeter_speed() {
    let config = ResolvedConfig {
        gcode_resolution: 0.0,
        min_segment_length: 0.0,
        ..ResolvedConfig::default()
    };
    let feedrate = FeedrateConfig {
        outer_wall_speed: 60.0,
        inner_wall_speed: 60.0,
        bridge_speed: 25.0,
        initial_layer_speed: 30.0,
        ..FeedrateConfig::default()
    };
    let layer1 = layer(1, vec![entity(1, ExtrusionRole::OverhangPerimeter, 1)]);
    let ir = emitter(config.clone(), feedrate.clone())
        .emit_gcode(&[layer1])
        .expect("emit");
    let moves = extruding_moves(&ir, &ExtrusionRole::OverhangPerimeter);
    assert_eq!(moves.len(), 1);
    assert!(
        (moves[0].1 - 1500.0).abs() < 1e-3,
        "erOverhangPerimeter must use bridge_speed 25 mm/s = F1500, got F{}",
        moves[0].1
    );

    let layer0 = layer(0, vec![entity(1, ExtrusionRole::OverhangPerimeter, 0)]);
    let ir0 = emitter(config, feedrate)
        .emit_gcode(&[layer0])
        .expect("emit");
    let moves0 = extruding_moves(&ir0, &ExtrusionRole::OverhangPerimeter);
    assert_eq!(moves0.len(), 1);
    assert!(
        (moves0[0].1 - 1800.0).abs() < 1e-3,
        "canonical is_perimeter includes erOverhangPerimeter, so layer 0 uses initial_layer_speed 30 mm/s = F1800, got F{}",
        moves0[0].1
    );
}

#[test]
fn overhang_perimeter_uses_bridge_acceleration() {
    let mut config = ResolvedConfig {
        gcode_resolution: 0.0,
        min_segment_length: 0.0,
        ..ResolvedConfig::default()
    };
    for (key, value) in [
        ("default_acceleration", 500.0),
        ("initial_layer_acceleration", 0.0),
        ("outer_wall_acceleration", 777.0),
        ("inner_wall_acceleration", 6666.0),
        ("top_surface_acceleration", 888.0),
        ("bridge_acceleration", 444.0),
        ("sparse_infill_acceleration", 333.0),
        ("internal_solid_infill_acceleration", 222.0),
        ("travel_acceleration", 9000.0),
        ("initial_layer_travel_acceleration", 5000.0),
    ] {
        config
            .extensions
            .insert(key.to_owned(), percent_accel(key, value));
    }
    let row = layer(
        1,
        vec![
            entity(1, ExtrusionRole::OverhangPerimeter, 1),
            entity(2, ExtrusionRole::OuterWall, 1),
        ],
    );
    let ir = emitter(config, FeedrateConfig::default())
        .with_flavor(slicer_gcode::GcodeFlavor::Marlin2)
        .emit_gcode(&[row])
        .expect("emit");
    let accelerations: Vec<String> = raw_texts(&ir)
        .into_iter()
        .filter(|text| text.starts_with("M204 P"))
        .collect();
    assert_eq!(
        accelerations,
        vec!["M204 P444", "M204 P777"],
        "OverhangPerimeter must use bridge_acceleration (444), OuterWall outer_wall_acceleration (777)"
    );
}

#[test]
fn overhang_perimeter_takes_role_based_overhang_flow_ratio() {
    let mut config = ResolvedConfig {
        gcode_resolution: 0.0,
        min_segment_length: 0.0,
        ..ResolvedConfig::default()
    };
    for (key, value) in [
        ("set_other_flow_ratios", ConfigValue::Bool(true)),
        ("overhang_flow_ratio", ConfigValue::Float(0.5)),
        ("outer_wall_flow_ratio", ConfigValue::Float(0.4)),
        ("inner_wall_flow_ratio", ConfigValue::Float(0.3)),
    ] {
        config.extensions.insert(key.to_owned(), value);
    }
    let row = layer(
        1,
        vec![
            entity(1, ExtrusionRole::OverhangPerimeter, 1),
            entity(2, ExtrusionRole::OuterWall, 1),
        ],
    );
    let ir = emitter(config, FeedrateConfig::default())
        .emit_gcode(&[row])
        .expect("emit");

    let overhang = role_deltas(&ir, &ExtrusionRole::OverhangPerimeter);
    assert_eq!(overhang.len(), 1);
    let expected_overhang = expected_e(0.5);
    assert!(
        (f64::from(overhang[0]) - expected_overhang).abs() < 1e-4,
        "overhang role must take overhang_flow_ratio 0.5 without a point-level quartile: expected E {expected_overhang}, got {}",
        overhang[0]
    );

    let outer = role_deltas(&ir, &ExtrusionRole::OuterWall);
    assert_eq!(outer.len(), 1);
    let expected_outer = expected_e(0.4);
    assert!(
        (f64::from(outer[0]) - expected_outer).abs() < 1e-4,
        "outer wall role must take outer_wall_flow_ratio 0.4: expected E {expected_outer}, got {}",
        outer[0]
    );
}

#[test]
fn orca_serializer_preserves_overhang_wall_label_text() {
    let config = ResolvedConfig {
        gcode_resolution: 0.0,
        min_segment_length: 0.0,
        ..ResolvedConfig::default()
    };
    let ir = emitter(config, FeedrateConfig::default())
        .emit_gcode(&[layer(
            1,
            vec![entity(1, ExtrusionRole::OverhangPerimeter, 1)],
        )])
        .expect("emit");
    let text = DefaultGCodeSerializer::default()
        .serialize_gcode(&ir)
        .expect("serialize");
    assert!(
        text.contains(";TYPE:Overhang wall\n"),
        "serialized output must contain ;TYPE:Overhang wall"
    );
}
