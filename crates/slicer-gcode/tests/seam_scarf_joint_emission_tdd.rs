#![allow(missing_docs)]

//! Packet `orca-feature-gaps_31`: scarf/slope seam emission, seam-gap clipping,
//! loop/inward wipes, and role-based wipe speed at the emitter seam.
//!
//! Expected geometry, Z, E and F values are hand-derived from canonical
//! `GCode::extrude_loop` / `GCode::_extrude` (`GCode.cpp`),
//! `ExtrusionLoop::is_smooth` / `ExtrusionLoopSloped` (`ExtrusionEntity.cpp`),
//! and `WipePathHelpers.cpp` — never from capturing emitter output.

use std::collections::BTreeMap;
use std::f32::consts::PI as PI_F32;

use slicer_gcode::{DefaultGCodeEmitter, GCodeEmitError, GCodeEmitter};
use slicer_ir::{
    ConfigValue, ExtrusionPath3D, ExtrusionRole, FeedrateConfig, GCodeCommand, GCodeIR,
    LayerCollectionIR, Point3WithWidth, PrintEntity, RegionKey, ResolvedConfig, TravelRetract,
};
use slicer_sdk::test_support::fixtures::{extrusion_path3d_base, print_entity_base};

const WIDTH: f32 = 0.4;
const LAYER_Z: f32 = 0.4;
const HEIGHT: f32 = 0.2;
const FILAMENT_DIAMETER: f32 = 1.75;

fn filament_area() -> f32 {
    let radius = FILAMENT_DIAMETER * 0.5;
    PI_F32 * radius * radius
}

fn point(x: f32, y: f32, z: f32) -> Point3WithWidth {
    Point3WithWidth {
        x,
        y,
        z,
        width: WIDTH,
        flow_factor: 1.0,
        ..Default::default()
    }
}

fn point_width(x: f32, y: f32, z: f32, width: f32, overhang: Option<u8>) -> Point3WithWidth {
    Point3WithWidth {
        x,
        y,
        z,
        width,
        flow_factor: 1.0,
        overhang_quartile: overhang,
        ..Default::default()
    }
}

/// Counter-clockwise closed square loop `[0, size] × [0, size]`.
fn square_loop(size: f32, z: f32) -> Vec<Point3WithWidth> {
    vec![
        point(0.0, 0.0, z),
        point(size, 0.0, z),
        point(size, size, z),
        point(0.0, size, z),
        point(0.0, 0.0, z),
    ]
}

/// Clockwise closed square (hole winding) `[0, size] × [0, size]`.
fn hole_loop(size: f32, z: f32) -> Vec<Point3WithWidth> {
    vec![
        point(0.0, 0.0, z),
        point(0.0, size, z),
        point(size, size, z),
        point(size, 0.0, z),
        point(0.0, 0.0, z),
    ]
}

/// Counter-clockwise circle loop (perimeter ~ `2π * radius`).
fn circle_loop(radius: f32, segments: usize, z: f32, overhang: Option<u8>) -> Vec<Point3WithWidth> {
    let mut points = Vec::with_capacity(segments + 1);
    for i in 0..segments {
        let theta = 2.0 * PI_F32 * (i as f32) / (segments as f32);
        let x = radius + radius * theta.cos();
        let y = radius + radius * theta.sin();
        points.push(point_width(x, y, z, WIDTH, overhang));
    }
    let first = points[0];
    points.push(first);
    points
}

fn entity_with_region(
    entity_id: u64,
    role: ExtrusionRole,
    points: Vec<Point3WithWidth>,
    region_id: u64,
    order_lock: Option<u64>,
) -> PrintEntity {
    PrintEntity {
        entity_id,
        tool_index: 0,
        path: ExtrusionPath3D {
            points,
            role: role.clone(),
            order_lock,
            ..extrusion_path3d_base(role.clone())
        },
        region_key: RegionKey {
            region_id,
            global_layer_index: 0,
            object_id: "obj".to_string(),
            variant_chain: Vec::new(),
        },
        ..print_entity_base(role)
    }
}

fn entity(entity_id: u64, role: ExtrusionRole, points: Vec<Point3WithWidth>) -> PrintEntity {
    entity_with_region(entity_id, role, points, 1, None)
}

fn layer(index: u32, z: f32, entities: Vec<PrintEntity>) -> LayerCollectionIR {
    LayerCollectionIR {
        global_layer_index: index,
        z,
        ordered_entities: entities,
        ..Default::default()
    }
}

/// Base config with polyline simplification disabled so every fixture vertex,
/// ramp subdivision, and clip point is observable.
fn base_config(entries: &[(&str, ConfigValue)]) -> ResolvedConfig {
    let mut config = ResolvedConfig {
        gcode_resolution: 0.0,
        infill_resolution: 0.0,
        support_resolution: 0.0,
        min_segment_length: 0.0,
        initial_layer_print_height: f64::from(HEIGHT),
        ..ResolvedConfig::default()
    };
    for (key, value) in entries {
        config.extensions.insert((*key).to_owned(), value.clone());
    }
    config
}

fn emit_with(
    config: ResolvedConfig,
    feedrate: FeedrateConfig,
    layers: &[LayerCollectionIR],
) -> Result<GCodeIR, GCodeEmitError> {
    DefaultGCodeEmitter::new_with_config("pkt31-test".to_string(), feedrate)
        .with_resolved_config(config)
        .with_tool_configs(BTreeMap::new())
        .emit_gcode(layers)
}

fn emit(config: ResolvedConfig, layers: &[LayerCollectionIR]) -> Result<GCodeIR, GCodeEmitError> {
    emit_with(config, FeedrateConfig::default(), layers)
}

fn role_moves<'a>(gcode: &'a GCodeIR, role: &'a ExtrusionRole) -> Vec<&'a GCodeCommand> {
    gcode
        .commands
        .iter()
        .filter(|command| matches!(command, GCodeCommand::Move { role: r, .. } if r == role))
        .collect()
}

fn move_xyz(command: &GCodeCommand) -> (Option<f32>, Option<f32>, Option<f32>) {
    match command {
        GCodeCommand::Move { x, y, z, .. } => (*x, *y, *z),
        other => panic!("expected Move, got {other:?}"),
    }
}

fn move_e(command: &GCodeCommand) -> Option<f32> {
    match command {
        GCodeCommand::Move { e, .. } => *e,
        other => panic!("expected Move, got {other:?}"),
    }
}

fn retract_command(after_entity_index: u32) -> TravelRetract {
    TravelRetract {
        after_entity_index,
        length: 0.8,
        speed: 30.0,
        is_unretract: false,
        ..Default::default()
    }
}

fn unretract_command(after_entity_index: u32) -> TravelRetract {
    TravelRetract {
        after_entity_index,
        length: 0.8,
        speed: 30.0,
        is_unretract: true,
        ..Default::default()
    }
}

fn sloped_config(entries: &[(&str, ConfigValue)]) -> ResolvedConfig {
    let mut all = vec![
        (
            "seam_slope_type",
            ConfigValue::String("external".to_string()),
        ),
        ("seam_gap", ConfigValue::Float(0.0)),
    ];
    all.extend_from_slice(entries);
    base_config(&all)
}

// ── AC-2 ───────────────────────────────────────────────────────────────────

#[test]
fn default_path_clips_gap_no_scarf() {
    let config = base_config(&[]);
    let gcode = emit(
        config,
        &[layer(
            0,
            LAYER_Z,
            vec![entity(
                1,
                ExtrusionRole::OuterWall,
                square_loop(10.0, LAYER_Z),
            )],
        )],
    )
    .expect("default emission must succeed");
    let moves = role_moves(&gcode, &ExtrusionRole::OuterWall);
    assert_eq!(
        moves.len(),
        5,
        "unchanged move count for clipped square loop"
    );
    for command in &moves {
        let (_, _, z) = move_xyz(command);
        let z = z.expect("every move carries Z");
        assert!(
            (z - LAYER_Z).abs() < 1e-6,
            "default seam_slope_type=none must emit zero sloped Z moves, got z={z}"
        );
    }
    let (first_x, first_y, _) = move_xyz(moves[0]);
    let (last_x, last_y, _) = move_xyz(moves[4]);
    let gap = ((last_x.unwrap() - first_x.unwrap()).powi(2)
        + (last_y.unwrap() - first_y.unwrap()).powi(2))
    .sqrt();
    assert!(
        (gap - 0.04).abs() < 1e-5,
        "default 10% of 0.4 mm nozzle must clip 0.04 mm, got gap {gap}"
    );
    let wipe_moves = gcode
        .commands
        .iter()
        .filter(|command| {
            matches!(
                command,
                GCodeCommand::Move { role: ExtrusionRole::Custom(name), .. } if name == "Wipe"
            )
        })
        .count();
    assert_eq!(wipe_moves, 0, "default config emits zero loop wipes");
}

// ── AC-3 ───────────────────────────────────────────────────────────────────

fn loop_is_ramped(
    role: ExtrusionRole,
    points: Vec<Point3WithWidth>,
    layer_index: u32,
    entries: &[(&str, ConfigValue)],
) -> bool {
    let config = sloped_config(entries);
    let gcode = emit(
        config,
        &[layer(
            layer_index,
            LAYER_Z,
            vec![entity(1, role.clone(), points)],
        )],
    )
    .expect("slope gate fixture must emit");
    gcode.commands.iter().any(|command| match command {
        GCodeCommand::Move {
            role: move_role,
            z: Some(z),
            ..
        } => *move_role == role && (*z - LAYER_Z).abs() > 1e-6,
        _ => false,
    })
}

#[test]
fn slope_type_and_inner_walls_gate() {
    let contour = || square_loop(10.0, LAYER_Z);
    let hole = || hole_loop(6.0, LAYER_Z);
    let inner = || square_loop(8.0, LAYER_Z);

    assert!(!loop_is_ramped(
        ExtrusionRole::OuterWall,
        contour(),
        1,
        &[("seam_slope_type", ConfigValue::String("none".to_string()))]
    ));
    assert!(!loop_is_ramped(
        ExtrusionRole::OuterWall,
        hole(),
        1,
        &[("seam_slope_type", ConfigValue::String("none".to_string()))]
    ));
    assert!(!loop_is_ramped(
        ExtrusionRole::InnerWall,
        inner(),
        1,
        &[("seam_slope_type", ConfigValue::String("none".to_string()))]
    ));

    assert!(loop_is_ramped(
        ExtrusionRole::OuterWall,
        contour(),
        1,
        &[
            (
                "seam_slope_type",
                ConfigValue::String("external".to_string())
            ),
            ("seam_slope_inner_walls", ConfigValue::Bool(true)),
        ]
    ));
    assert!(!loop_is_ramped(
        ExtrusionRole::OuterWall,
        hole(),
        1,
        &[(
            "seam_slope_type",
            ConfigValue::String("external".to_string())
        )]
    ));
    assert!(!loop_is_ramped(
        ExtrusionRole::InnerWall,
        inner(),
        1,
        &[
            (
                "seam_slope_type",
                ConfigValue::String("external".to_string())
            ),
            ("seam_slope_inner_walls", ConfigValue::Bool(true)),
        ]
    ));

    let all_no_inner = [
        ("seam_slope_type", ConfigValue::String("all".to_string())),
        ("seam_slope_inner_walls", ConfigValue::Bool(false)),
    ];
    assert!(loop_is_ramped(
        ExtrusionRole::OuterWall,
        contour(),
        1,
        &all_no_inner
    ));
    assert!(loop_is_ramped(
        ExtrusionRole::OuterWall,
        hole(),
        1,
        &all_no_inner
    ));
    assert!(!loop_is_ramped(
        ExtrusionRole::InnerWall,
        inner(),
        1,
        &all_no_inner
    ));

    let all_with_inner = [
        ("seam_slope_type", ConfigValue::String("all".to_string())),
        ("seam_slope_inner_walls", ConfigValue::Bool(true)),
    ];
    assert!(loop_is_ramped(
        ExtrusionRole::OuterWall,
        contour(),
        1,
        &all_with_inner
    ));
    assert!(loop_is_ramped(
        ExtrusionRole::OuterWall,
        hole(),
        1,
        &all_with_inner
    ));
    assert!(loop_is_ramped(
        ExtrusionRole::InnerWall,
        inner(),
        1,
        &all_with_inner
    ));

    // Layer 0 never ramps, even with seam_slope_type=all.
    assert!(!loop_is_ramped(
        ExtrusionRole::OuterWall,
        contour(),
        0,
        &all_with_inner
    ));
}

// ── AC-4 ───────────────────────────────────────────────────────────────────

#[test]
fn conditional_gates_smoothness_and_overhang() {
    let smooth = |overhang| circle_loop(10.0, 64, LAYER_Z, overhang);
    let sharp = |overhang| {
        square_loop(10.0, LAYER_Z)
            .into_iter()
            .map(|mut p| {
                p.overhang_quartile = overhang;
                p
            })
            .collect::<Vec<_>>()
    };
    let conditional = [
        (
            "seam_slope_type",
            ConfigValue::String("external".to_string()),
        ),
        ("seam_slope_conditional", ConfigValue::Bool(true)),
        ("scarf_angle_threshold", ConfigValue::Int(155)),
        ("scarf_overhang_threshold", ConfigValue::Float(40.0)),
    ];
    assert!(
        loop_is_ramped(ExtrusionRole::OuterWall, smooth(Some(0)), 1, &conditional),
        "smooth loop with quartile 0 must ramp under conditional gate"
    );
    assert!(
        !loop_is_ramped(ExtrusionRole::OuterWall, sharp(Some(0)), 1, &conditional),
        "sharp 90-degree square must not ramp under conditional gate"
    );
    assert!(
        !loop_is_ramped(ExtrusionRole::OuterWall, smooth(Some(3)), 1, &conditional),
        "smooth loop with quartile 3 must not ramp at 40% overhang threshold"
    );

    let mut zero_threshold = conditional.to_vec();
    zero_threshold[3] = ("scarf_overhang_threshold", ConfigValue::Float(0.0));
    assert!(
        loop_is_ramped(
            ExtrusionRole::OuterWall,
            smooth(Some(3)),
            1,
            &zero_threshold
        ),
        "scarf_overhang_threshold = 0% disables the overhang gate"
    );

    let unconditional = [
        (
            "seam_slope_type",
            ConfigValue::String("external".to_string()),
        ),
        ("seam_slope_conditional", ConfigValue::Bool(false)),
    ];
    assert!(
        loop_is_ramped(ExtrusionRole::OuterWall, sharp(Some(3)), 1, &unconditional),
        "conditional=false ramps sharp and overhanging loops"
    );
}

// ── AC-5 ───────────────────────────────────────────────────────────────────

fn slope_for(entries: &[(&str, ConfigValue)]) -> GCodeIR {
    let config = sloped_config(entries);
    emit(
        config,
        &[layer(
            1,
            LAYER_Z,
            vec![entity(
                1,
                ExtrusionRole::OuterWall,
                square_loop(25.0, LAYER_Z),
            )],
        )],
    )
    .expect("ramp geometry fixture must emit")
}

fn loop_parameter_distance(x: f32, y: f32, size: f32) -> f32 {
    if y.abs() < 1e-3 {
        x.clamp(0.0, size)
    } else if (x - size).abs() < 1e-3 {
        size + y.clamp(0.0, size)
    } else if (y - size).abs() < 1e-3 {
        size * 3.0 - x.clamp(0.0, size)
    } else if x.abs() < 1e-3 {
        size * 4.0 - y.clamp(0.0, size)
    } else {
        0.0
    }
}

#[test]
fn slope_ramp_geometry_and_z_mapping() {
    // 100 mm perimeter loop, layer_z = 0.4, height_delta = 0.2.
    let steps10 = slope_for(&[
        ("seam_slope_min_length", ConfigValue::Float(20.0)),
        ("seam_slope_steps", ConfigValue::Int(10)),
    ]);
    let steps5 = slope_for(&[
        ("seam_slope_min_length", ConfigValue::Float(20.0)),
        ("seam_slope_steps", ConfigValue::Int(5)),
    ]);
    let moves10 = role_moves(&steps10, &ExtrusionRole::OuterWall);
    let moves5 = role_moves(&steps5, &ExtrusionRole::OuterWall);
    assert!(
        moves10.len() > moves5.len(),
        "steps=10 must emit more ramp moves than steps=5 ({} vs {})",
        moves10.len(),
        moves5.len()
    );

    // Every ramp segment on the starts path is <= slope_min_length / steps.
    let mut max_sloped_segment_10 = 0.0_f32;
    let mut max_sloped_segment_5 = 0.0_f32;
    for (moves, max_seg) in [
        (&moves10, &mut max_sloped_segment_10),
        (&moves5, &mut max_sloped_segment_5),
    ] {
        let mut prev = (0.0_f32, 0.0_f32);
        for command in moves.iter() {
            let (x, y, z) = move_xyz(command);
            let (x, y) = (x.unwrap(), y.unwrap());
            let z = z.unwrap();
            assert!(
                (0.2 - 1e-4..=0.4 + 1e-4).contains(&z),
                "sloped Z must stay in [0.2, 0.4], got {z}"
            );
            let seg = ((x - prev.0).powi(2) + (y - prev.1).powi(2)).sqrt();
            if z < LAYER_Z - 1e-5 && seg > 0.0 {
                *max_seg = max_seg.max(seg);
            }
            prev = (x, y);
        }
    }
    assert!(
        max_sloped_segment_10 <= 2.0 + 1e-4,
        "steps=10 max ramp segment must be <= 2.0 mm, got {max_sloped_segment_10}"
    );
    assert!(
        max_sloped_segment_5 <= 4.0 + 1e-4,
        "steps=5 max ramp segment must be <= 4.0 mm, got {max_sloped_segment_5}"
    );
    assert!(
        max_sloped_segment_10 < max_sloped_segment_5,
        "steps=10 must subdivide finer than steps=5 ({} vs {})",
        max_sloped_segment_10,
        max_sloped_segment_5
    );

    let mut saw_intermediate = false;
    for command in &moves10 {
        let (_, _, z) = move_xyz(command);
        let z = z.unwrap();
        if z > 0.2 + 1e-5 && z < 0.4 - 1e-5 {
            saw_intermediate = true;
        }
    }
    assert!(
        saw_intermediate,
        "Z ramp must interpolate strictly inside (0.2, 0.4)"
    );

    // (b) seam_slope_entire_loop ramps past the 20 mm min length, across the
    // full 100 mm perimeter.
    let entire = slope_for(&[
        ("seam_slope_min_length", ConfigValue::Float(20.0)),
        ("seam_slope_steps", ConfigValue::Int(10)),
        ("seam_slope_entire_loop", ConfigValue::Bool(true)),
    ]);
    let min_only = slope_for(&[
        ("seam_slope_min_length", ConfigValue::Float(20.0)),
        ("seam_slope_steps", ConfigValue::Int(10)),
        ("seam_slope_entire_loop", ConfigValue::Bool(false)),
    ]);
    let max_ramp_distance = |gcode: &GCodeIR| -> f32 {
        role_moves(gcode, &ExtrusionRole::OuterWall)
            .iter()
            .filter_map(|command| {
                let (x, y, z) = move_xyz(command);
                let z = z?;
                if z < LAYER_Z - 1e-5 {
                    Some(loop_parameter_distance(x?, y?, 25.0))
                } else {
                    None
                }
            })
            .fold(0.0_f32, f32::max)
    };
    let min_ramp = max_ramp_distance(&min_only);
    let entire_ramp = max_ramp_distance(&entire);
    assert!(
        min_ramp <= 20.0 + 1e-3,
        "default seam_slope_min_length=20 must ramp at most 20 mm, got {min_ramp}"
    );
    assert!(
        entire_ramp > 20.0 + 1.0,
        "seam_slope_entire_loop must ramp past 20 mm across the loop, got {entire_ramp}"
    );

    // (c) seam_slope_start_height starts the ramp at z = 0.3 (z_ratio = 0.5).
    for start_height in [
        ConfigValue::String("50%".to_string()),
        ConfigValue::Float(0.1),
    ] {
        let gcode = slope_for(&[("seam_slope_start_height", start_height)]);
        let moves = role_moves(&gcode, &ExtrusionRole::OuterWall);
        let (_, _, first_z) = move_xyz(moves[0]);
        assert!(
            (first_z.unwrap() - 0.3).abs() < 1e-4,
            "50%/0.1 mm start height must start at z=0.3, got {:?}",
            first_z
        );
    }
}

// ── AC-6 ───────────────────────────────────────────────────────────────────

fn extrusion_deltas(gcode: &GCodeIR, role: &ExtrusionRole) -> Vec<(f32, f32, f32, f32)> {
    let mut last_e = 0.0_f32;
    let mut out = Vec::new();
    for command in gcode.commands.iter() {
        if let GCodeCommand::Move {
            x: Some(x),
            y: Some(y),
            z: Some(z),
            e: Some(e_abs),
            role: move_role,
            ..
        } = command
        {
            if move_role != role {
                continue;
            }
            let delta = *e_abs - last_e;
            last_e = *e_abs;
            if delta != 0.0 {
                out.push((*x, *y, *z, delta));
            }
        }
    }
    out
}

#[test]
fn sloped_e_and_flow_ratio() {
    // 2×2 square, perimeter 8, steps=1 (slope max segment = 8), seam gap 0,
    // start height 0: destination (2,2) sits at cumulative ratio 0.5 with
    // d_xy = 2.0, e_ratio = 0.5.
    let run = |flow_ratio: f64| -> f32 {
        let config = sloped_config(&[
            ("seam_slope_steps", ConfigValue::Int(1)),
            ("scarf_joint_flow_ratio", ConfigValue::Float(flow_ratio)),
        ]);
        let gcode = emit(
            config,
            &[layer(
                1,
                LAYER_Z,
                vec![entity(
                    1,
                    ExtrusionRole::OuterWall,
                    square_loop(2.0, LAYER_Z),
                )],
            )],
        )
        .expect("sloped E fixture must emit");
        let deltas = extrusion_deltas(&gcode, &ExtrusionRole::OuterWall);
        deltas
            .iter()
            .find(|(x, y, z, _)| {
                (x - 2.0).abs() < 1e-4 && (y - 2.0).abs() < 1e-4 && (z - 0.3).abs() < 1e-4
            })
            .map(|(_, _, _, delta)| *delta)
            .unwrap_or_else(|| panic!("missing sloped segment to (2,2,0.3), got {deltas:?}"))
    };
    let e_08 = run(0.8);
    let e_10 = run(1.0);
    let expected_08 = 2.0_f64 * 0.4 * 0.2 * 0.8 * 0.5 / f64::from(filament_area());
    let expected_10 = 2.0_f64 * 0.4 * 0.2 * 1.0 * 0.5 / f64::from(filament_area());
    assert!(
        (f64::from(e_08) - expected_08).abs() < 1e-5,
        "sloped E delta must be 2.0*0.4*0.2*0.8*0.5/area = {expected_08}, got {e_08}"
    );
    assert!(
        (f64::from(e_10) - expected_10).abs() < 1e-5,
        "sloped E delta must scale with scarf_joint_flow_ratio=1.0 -> {expected_10}, got {e_10}"
    );
    let ratio = e_08 / e_10;
    assert!(
        (ratio - 0.8).abs() < 1e-4,
        "e_delta ratio must equal scarf_joint_flow_ratio 0.8, got {ratio}"
    );
}

// ── AC-7 ───────────────────────────────────────────────────────────────────

#[test]
fn scarf_speed_caps_without_raising() {
    assert!(
        !slicer_ir::feedrate::SPEED_KEYS
            .iter()
            .any(|(key, _)| *key == "scarf_joint_speed"),
        "scarf_joint_speed must not join SPEED_KEYS"
    );
    let fs_for = |speed_value: ConfigValue| -> Vec<f32> {
        let config = sloped_config(&[("scarf_joint_speed", speed_value)]);
        let gcode = emit(
            config,
            &[layer(
                1,
                LAYER_Z,
                vec![entity(
                    1,
                    ExtrusionRole::OuterWall,
                    square_loop(4.0, LAYER_Z),
                )],
            )],
        )
        .expect("scarf speed fixture must emit");
        gcode
            .commands
            .iter()
            .filter_map(|command| match command {
                GCodeCommand::Move {
                    e: Some(_),
                    f: Some(f),
                    role: ExtrusionRole::OuterWall,
                    ..
                } => Some(*f),
                _ => None,
            })
            .collect()
    };
    for (value, expected_f) in [
        (ConfigValue::String("50%".to_string()), 1800.0_f32),
        (ConfigValue::String("20".to_string()), 1200.0_f32),
        (ConfigValue::String("200%".to_string()), 3600.0_f32),
    ] {
        let fs = fs_for(value.clone());
        assert!(!fs.is_empty(), "fixture must emit sloped extrusion moves");
        assert!(
            fs.iter().all(|f| (*f - expected_f).abs() < 1e-2),
            "scarf_joint_speed {value:?} must emit F{expected_f} on sloped moves, got {fs:?}"
        );
    }
}

// ── AC-8 ───────────────────────────────────────────────────────────────────

fn inner_wall_support() -> PrintEntity {
    // Inner wall concentric square inset 0.4 mm from the 10×10 outer wall.
    entity_with_region(
        1,
        ExtrusionRole::InnerWall,
        vec![
            point(0.4, 0.4, 0.2),
            point(9.6, 0.4, 0.2),
            point(9.6, 9.6, 0.2),
            point(0.4, 9.6, 0.2),
            point(0.4, 0.4, 0.2),
        ],
        1,
        None,
    )
}

fn outer_wall_at_z(z: f32) -> PrintEntity {
    entity_with_region(2, ExtrusionRole::OuterWall, square_loop(10.0, z), 1, None)
}

fn zero_e_outer_moves(gcode: &GCodeIR) -> Vec<(Option<f32>, Option<f32>, Option<f32>)> {
    gcode
        .commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Move {
                e: None,
                role: ExtrusionRole::OuterWall,
                ..
            } => Some(move_xyz(command)),
            _ => None,
        })
        .collect()
}

#[test]
fn loop_wipes_at_boundaries() {
    let layer_fixture = || layer(0, 0.2, vec![inner_wall_support(), outer_wall_at_z(0.2)]);

    // Default: neither loop wipe emits; outer loop emits only its first-point
    // zero-extrusion move.
    let baseline = emit(base_config(&[]), &[layer_fixture()]).expect("baseline emits");
    assert_eq!(
        zero_e_outer_moves(&baseline).len(),
        1,
        "both flags false emit no extra zero-extrusion outer-wall Move"
    );

    // wipe_on_loops: one extra inward zero-extrusion Move at the loop end.
    let wipe_on_loops = emit(
        base_config(&[("wipe_on_loops", ConfigValue::Bool(true))]),
        &[layer_fixture()],
    )
    .expect("wipe_on_loops emits");
    let outer_zero_e = zero_e_outer_moves(&wipe_on_loops);
    assert_eq!(
        outer_zero_e.len(),
        2,
        "wipe_on_loops must emit one post-loop inward zero-extrusion Move"
    );
    let (wx, wy, wz) = outer_zero_e[1];
    let (wx, wy) = (wx.unwrap(), wy.unwrap());
    let loop_vertices = square_loop(10.0, 0.2);
    assert!(
        wz.is_none(),
        "wipe_on_loops inward move must not change Z, got {wz:?}"
    );
    assert!(
        loop_vertices
            .iter()
            .all(|p| (p.x - wx).abs() > 1e-4 || (p.y - wy).abs() > 1e-4),
        "wipe_on_loops destination ({wx}, {wy}) must lie inward, off the loop vertices"
    );
    assert!(
        wx > 0.0 && wx < 1.0 && wy > 0.0 && wy < 1.0,
        "wipe_on_loops destination must be inward near the seam, got ({wx}, {wy})"
    );

    // wipe_before_external_loop: one zero-extrusion inward lead-in Move before
    // the loop, when two perimeters touch within nozzle_diameter.
    let wipe_before = emit(
        base_config(&[("wipe_before_external_loop", ConfigValue::Bool(true))]),
        &[layer_fixture()],
    )
    .expect("wipe_before emits");
    let outer_moves = role_moves(&wipe_before, &ExtrusionRole::OuterWall);
    let zero_e_count = outer_moves
        .iter()
        .filter(|command| move_e(command).is_none())
        .count();
    assert_eq!(
        zero_e_count, 2,
        "wipe_before_external_loop must emit one lead-in zero-extrusion Move"
    );
    let (lx, ly, _) = move_xyz(outer_moves[0]);
    let (lx, ly) = (lx.unwrap(), ly.unwrap());
    assert!(
        loop_vertices
            .iter()
            .all(|p| (p.x - lx).abs() > 1e-4 || (p.y - ly).abs() > 1e-4),
        "lead-in point ({lx}, {ly}) must be inward, not a loop vertex"
    );
    // Canonical placement at the CCW square seam: dist = min(0.4, 0.4)/2,
    // along the closing edge then rotated by -ccw_angle/3 = -30 degrees.
    let expected = (0.2_f32, 0.4 * (PI_F32 / 6.0).cos());
    assert!(
        (lx - expected.0).abs() < 1e-3 && (ly - expected.1).abs() < 1e-3,
        "lead-in must land at canonical inward point {expected:?}, got ({lx}, {ly})"
    );
    // The loop itself starts at the loop's first vertex after the lead-in.
    let (fox, foy, _) = move_xyz(outer_moves[1]);
    assert!(
        (fox.unwrap() - 0.0).abs() < 1e-4 && (foy.unwrap() - 0.0).abs() < 1e-4,
        "loop must start at (0,0) after the lead-in, got ({fox:?}, {foy:?})"
    );
}

// ── AC-9 ───────────────────────────────────────────────────────────────────

fn wipe_config(entries: &[(&str, ConfigValue)]) -> ResolvedConfig {
    let mut all = vec![
        ("wipe", ConfigValue::Bool(true)),
        ("wipe_distance", ConfigValue::Float(2.0)),
        ("wipe_inward", ConfigValue::Bool(true)),
        (
            "wipe_inward_distance",
            ConfigValue::String("50%".to_string()),
        ),
    ];
    all.extend_from_slice(entries);
    base_config(&all)
}

fn wipe_layer(with_inner_support: bool) -> LayerCollectionIR {
    let outer = PrintEntity {
        entity_id: 2,
        tool_index: 0,
        path: ExtrusionPath3D {
            points: square_loop(10.0, 0.2)
                .into_iter()
                .map(|mut p| {
                    p.width = 0.44;
                    p
                })
                .collect(),
            role: ExtrusionRole::OuterWall,
            ..extrusion_path3d_base(ExtrusionRole::OuterWall)
        },
        region_key: RegionKey {
            region_id: 1,
            global_layer_index: 0,
            object_id: "obj".to_string(),
            variant_chain: Vec::new(),
        },
        ..print_entity_base(ExtrusionRole::OuterWall)
    };
    let mut entities = Vec::new();
    if with_inner_support {
        entities.push(inner_wall_support());
    }
    entities.push(outer);
    let mut l = layer(0, 0.2, entities);
    let outer_index = (l.ordered_entities.len() - 1) as u32;
    l.retracts = vec![retract_command(outer_index), unretract_command(outer_index)];
    l
}

fn wipe_moves(gcode: &GCodeIR) -> Vec<(Option<f32>, Option<f32>, Option<f32>, Option<f32>)> {
    gcode
        .commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Move {
                role: ExtrusionRole::Custom(name),
                ..
            } if name == "Wipe" => {
                let (x, y, z) = move_xyz(command);
                Some((x, y, z, move_e(command)))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn wipe_inward_offsets_toward_inner_wall() {
    // 50% of actual outer wall width 0.44 mm = 0.22 mm inward shift.
    let gcode = emit(wipe_config(&[]), &[wipe_layer(true)]).expect("wipe_inward emits");
    let wipes = wipe_moves(&gcode);
    assert!(
        !wipes.is_empty(),
        "wipe_inward with earlier inner wall must emit an offset wipe path"
    );
    assert!(
        wipes.iter().all(|(_, _, z, e)| z.is_none() && e.is_none()),
        "wipe_inward loop-end wipe moves are zero-extrusion XY moves"
    );
    let (mx, my, _, _) = wipes[0];
    let (mx, my) = (mx.unwrap(), my.unwrap());
    assert!(
        (mx - 0.22).abs() < 1e-3 && (my - 0.22).abs() < 1e-3,
        "50% offset must start at miter corner (0.22, 0.22), got ({mx}, {my})"
    );
    // Along the bottom outer wall (y = 0), the offset wipe lies at y = 0.22.
    let along_bottom: Vec<_> = wipes
        .iter()
        .filter_map(|(x, y, _, _)| {
            let (x, y) = (x.unwrap(), y.unwrap());
            (x > 0.2 && x < 2.0).then_some((x, y))
        })
        .collect();
    assert!(
        !along_bottom.is_empty(),
        "offset wipe must follow the already printed bottom wall"
    );
    assert!(
        along_bottom.iter().all(|(_, y)| (y - 0.22).abs() < 1e-3),
        "wipe path must shift inward by 0.22 mm (50% * 0.44), got {along_bottom:?}"
    );

    // 100% and absolute 2.0 mm both clamp to the actual width 0.44 mm.
    for value in [
        ConfigValue::String("100%".to_string()),
        ConfigValue::Float(2.0),
    ] {
        let gcode = emit(
            wipe_config(&[("wipe_inward_distance", value.clone())]),
            &[wipe_layer(true)],
        )
        .expect("clamped wipe_inward emits");
        let wipes = wipe_moves(&gcode);
        assert!(
            !wipes.is_empty(),
            "clamped wipe path must exist for {value:?}"
        );
        let (mx, my, _, _) = wipes[0];
        assert!(
            (mx.unwrap() - 0.44).abs() < 1e-3 && (my.unwrap() - 0.44).abs() < 1e-3,
            "{value:?} must clamp to actual width 0.44 mm, got ({:?}, {:?})",
            mx,
            my
        );
    }

    // With no earlier inner wall printed, falls back to the un-offset wipe
    // path: identical to wipe_inward=false.
    let fallback = emit(wipe_config(&[]), &[wipe_layer(false)]).expect("fallback emits");
    let baseline = emit(
        base_config(&[
            ("wipe", ConfigValue::Bool(true)),
            ("wipe_distance", ConfigValue::Float(2.0)),
        ]),
        &[wipe_layer(false)],
    )
    .expect("baseline wipe emits");
    assert_eq!(
        fallback.commands, baseline.commands,
        "without inner-wall support wipe_inward must leave the wipe path un-offset"
    );
}

// ── AC-10 ──────────────────────────────────────────────────────────────────

#[test]
fn wipe_speed_and_coincidence() {
    let outer_only = || {
        let mut l = layer(0, 0.2, vec![outer_wall_at_z(0.2)]);
        l.retracts = vec![retract_command(0), unretract_command(0)];
        l
    };
    let feedrate_with_wipe = || FeedrateConfig {
        wipe_speed: 80.0,
        ..FeedrateConfig::default()
    };
    let wipe_fs = |role_based: bool| -> Vec<f32> {
        let config = base_config(&[
            ("wipe", ConfigValue::Bool(true)),
            ("wipe_distance", ConfigValue::Float(2.0)),
            ("role_based_wipe_speed", ConfigValue::Bool(role_based)),
        ]);
        let gcode = emit_with(config, feedrate_with_wipe(), &[outer_only()])
            .expect("retract wipe fixture emits");
        gcode
            .commands
            .iter()
            .filter_map(|command| match command {
                GCodeCommand::Move {
                    role: ExtrusionRole::Custom(name),
                    f: Some(f),
                    ..
                } if name == "Wipe" => Some(*f),
                _ => None,
            })
            .collect()
    };
    // Outer wall role speed 60 mm/s, wipe_speed 80 mm/s.
    let role_based_fs = wipe_fs(true);
    assert!(!role_based_fs.is_empty(), "wipe moves must be emitted");
    assert!(
        role_based_fs.iter().all(|f| (*f - 3600.0).abs() < 1e-2),
        "role_based_wipe_speed=true must use outer wall role speed 60 mm/s (F3600), got {role_based_fs:?}"
    );
    let fixed_fs = wipe_fs(false);
    assert!(
        fixed_fs.iter().all(|f| (*f - 4800.0).abs() < 1e-2),
        "role_based_wipe_speed=false must use FeedrateConfig::wipe_speed 80 mm/s (F4800), got {fixed_fs:?}"
    );

    // Coincidence: wipe_on_loops owns the loop-end wipe position and the
    // packet-23 retract retrace is suppressed.
    let mut loop_wipe_layer = layer(0, 0.2, vec![inner_wall_support(), outer_wall_at_z(0.2)]);
    loop_wipe_layer.retracts = vec![retract_command(1), unretract_command(1)];
    let config = base_config(&[
        ("wipe", ConfigValue::Bool(true)),
        ("wipe_distance", ConfigValue::Float(2.0)),
        ("wipe_on_loops", ConfigValue::Bool(true)),
    ]);
    let gcode = emit_with(config, feedrate_with_wipe(), &[loop_wipe_layer.clone()])
        .expect("coincidence fixture emits");
    assert!(
        wipe_moves(&gcode).is_empty(),
        "wipe_on_loops must suppress the duplicate retract wipe at the same boundary"
    );
    let outer_zero_e = zero_e_outer_moves(&gcode);
    assert_eq!(
        outer_zero_e.len(),
        2,
        "wipe_on_loops owns the single loop-end zero-extrusion Move"
    );
    let retract_count = gcode
        .commands
        .iter()
        .filter(|command| matches!(command, GCodeCommand::Retract { .. }))
        .count();
    assert_eq!(retract_count, 1, "exactly one plain retract remains");

    // Coincidence with wipe_inward: the inward wipe executes before the
    // retract and no second wipe retrace follows the retract.
    let config = base_config(&[
        ("wipe", ConfigValue::Bool(true)),
        ("wipe_distance", ConfigValue::Float(2.0)),
        ("wipe_inward", ConfigValue::Bool(true)),
        (
            "wipe_inward_distance",
            ConfigValue::String("50%".to_string()),
        ),
    ]);
    let gcode = emit_with(config, feedrate_with_wipe(), &[loop_wipe_layer])
        .expect("wipe_inward coincidence fixture emits");
    let retract_index = gcode
        .commands
        .iter()
        .position(|command| matches!(command, GCodeCommand::Retract { .. }))
        .expect("retract after outer wall");
    let wipe_indices: Vec<usize> = gcode
        .commands
        .iter()
        .enumerate()
        .filter_map(|(index, command)| match command {
            GCodeCommand::Move {
                role: ExtrusionRole::Custom(name),
                ..
            } if name == "Wipe" => Some(index),
            _ => None,
        })
        .collect();
    assert!(
        !wipe_indices.is_empty(),
        "wipe_inward must emit its inward wipe path"
    );
    assert!(
        wipe_indices.iter().all(|index| *index < retract_index),
        "wipe_inward owns the boundary; no retract wipe retrace may follow the retract"
    );
}

// ── AC-N1 ──────────────────────────────────────────────────────────────────

#[test]
fn out_of_range_and_unknown_enum_reject() {
    let cases: Vec<(&str, ConfigValue)> = vec![
        (
            "seam_slope_type",
            ConfigValue::String("diagonal".to_string()),
        ),
        ("scarf_angle_threshold", ConfigValue::Int(200)),
        ("scarf_joint_flow_ratio", ConfigValue::Float(3.0)),
        ("scarf_joint_speed", ConfigValue::Float(0.0)),
        ("scarf_overhang_threshold", ConfigValue::Float(-1.0)),
        ("seam_gap", ConfigValue::Float(-1.0)),
        ("seam_slope_steps", ConfigValue::Int(0)),
        ("seam_slope_min_length", ConfigValue::Float(-1.0)),
        ("seam_slope_start_height", ConfigValue::Float(-1.0)),
        ("wipe_inward_distance", ConfigValue::Float(-1.0)),
    ];
    for (key, value) in cases {
        let config = base_config(&[(key, value)]);
        let error = emit(
            config,
            &[layer(
                1,
                LAYER_Z,
                vec![entity(
                    1,
                    ExtrusionRole::OuterWall,
                    square_loop(10.0, LAYER_Z),
                )],
            )],
        )
        .expect_err("out-of-range/unknown seam config must reject");
        match error {
            GCodeEmitError::Config(message) => assert!(
                message.contains(key),
                "fatal error must name key '{key}', got: {message}"
            ),
            other => panic!("{key} must reject as Config error, got {other:?}"),
        }
    }
}

// ── AC-N2 ──────────────────────────────────────────────────────────────────

#[test]
fn locked_paths_bypass_all_seam_transforms() {
    let locked_points = vec![
        point(20.0, 20.0, LAYER_Z),
        point(30.0, 20.0, LAYER_Z),
        point(30.0, 30.0, LAYER_Z),
        point(20.0, 30.0, LAYER_Z),
        point(20.0, 20.0, LAYER_Z),
    ];
    let locked = entity_with_region(
        3,
        ExtrusionRole::OuterWall,
        locked_points.clone(),
        2,
        Some(7),
    );
    let mut unlocked_support = inner_wall_support();
    unlocked_support.entity_id = 1;
    for p in &mut unlocked_support.path.points {
        p.z = LAYER_Z;
    }
    let unlocked = outer_wall_at_z(LAYER_Z);
    let mut l = layer(1, LAYER_Z, vec![unlocked_support, locked, unlocked]);
    l.retracts = vec![retract_command(2), unretract_command(2)];
    let config = base_config(&[
        (
            "seam_slope_type",
            ConfigValue::String("external".to_string()),
        ),
        ("seam_slope_conditional", ConfigValue::Bool(false)),
        ("seam_slope_inner_walls", ConfigValue::Bool(true)),
        ("wipe", ConfigValue::Bool(true)),
        ("wipe_distance", ConfigValue::Float(2.0)),
        ("wipe_on_loops", ConfigValue::Bool(true)),
        ("wipe_before_external_loop", ConfigValue::Bool(true)),
        ("wipe_inward", ConfigValue::Bool(true)),
        (
            "wipe_inward_distance",
            ConfigValue::String("50%".to_string()),
        ),
    ]);
    let gcode = emit(config, &[l]).expect("mixed locked/unlocked layer emits");

    let locked_moves: Vec<&GCodeCommand> = gcode
        .commands
        .iter()
        .filter(|command| match command {
            GCodeCommand::Move {
                x: Some(x),
                y: Some(y),
                role: ExtrusionRole::OuterWall,
                ..
            } => *x >= 19.0 && *x <= 31.0 && *y >= 19.0 && *y <= 31.0,
            _ => false,
        })
        .collect();
    assert_eq!(
        locked_moves.len(),
        locked_points.len(),
        "order_lock path must emit exactly its original vertices, no clip/slope/wipes"
    );
    for (command, expected) in locked_moves.iter().zip(locked_points.iter()) {
        let (x, y, z) = move_xyz(command);
        assert!(
            (x.unwrap() - expected.x).abs() < 1e-6
                && (y.unwrap() - expected.y).abs() < 1e-6
                && (z.unwrap() - expected.z).abs() < 1e-6,
            "locked path must emit verbatim vertex ({}, {}, {}), got ({x:?}, {y:?}, {z:?})",
            expected.x,
            expected.y,
            expected.z
        );
    }
    assert!(
        gcode.commands.iter().all(|command| match command {
            GCodeCommand::Move {
                x: Some(x),
                y: Some(y),
                role: ExtrusionRole::Custom(name),
                ..
            } if name == "Wipe" => !(*x >= 19.0 && *x <= 31.0 && *y >= 19.0 && *y <= 31.0),
            _ => true,
        }),
        "locked path must not receive wipe_inward/wipe_on_loops moves"
    );

    // Adjacent unlocked loop (region 1, 0..10) applies the transforms: it has
    // sloped Z moves, a clipped seam gap, and loop wipes.
    let unlocked_moves: Vec<&GCodeCommand> = gcode
        .commands
        .iter()
        .filter(|command| match command {
            GCodeCommand::Move {
                x: Some(x),
                y: Some(y),
                role: ExtrusionRole::OuterWall,
                ..
            } => *x <= 11.0 && *y <= 11.0 && *x >= -1.0 && *y >= -1.0,
            _ => false,
        })
        .collect();
    assert!(
        unlocked_moves.iter().any(|command| {
            let (_, _, z) = move_xyz(command);
            z.is_some_and(|z| (z - LAYER_Z).abs() > 1e-5)
        }),
        "adjacent unlocked OuterWall loop must still ramp z"
    );
    assert!(
        gcode.commands.iter().any(|command| matches!(
            command,
            GCodeCommand::Move {
                role: ExtrusionRole::Custom(name),
                ..
            } if name == "Wipe"
        )) || zero_e_outer_moves(&gcode).len() > 2,
        "adjacent unlocked loop must still apply loop wipes"
    );
}
