#![allow(missing_docs)]

//! Packet `orca-feature-gaps_25`: canonical `SpiralVase::process_layer`
//! (`SpiralVase.cpp`) behaviour, hand-derived oracles.
//!
//! The stage is driven directly with command layers whose extrusion deltas are
//! known exactly; the resulting stream is serialized in relative-E mode and
//! parsed as G1 lines so Z, XY and E assertions observe the emitted G-code.

use slicer_gcode::spiral_vase::SpiralVase;
use slicer_gcode::{DefaultGCodeSerializer, GCodeSerializer};
use slicer_ir::{ConfigValue, ExtrusionRole, GCodeCommand, GCodeIR, ResolvedConfig};

fn config(
    smooth: bool,
    max_xy_smoothing: Option<&str>,
    starting_flow: f32,
    finishing_flow: f32,
) -> ResolvedConfig {
    let mut cfg = ResolvedConfig::default();
    cfg.extensions.insert(
        "use_relative_e_distances".to_owned(),
        ConfigValue::Bool(true),
    );
    cfg.extensions
        .insert("spiral_mode".to_owned(), ConfigValue::Bool(true));
    cfg.extensions
        .insert("spiral_mode_smooth".to_owned(), ConfigValue::Bool(smooth));
    if let Some(value) = max_xy_smoothing {
        cfg.extensions.insert(
            "spiral_mode_max_xy_smoothing".to_owned(),
            ConfigValue::String(value.to_owned()),
        );
    }
    cfg.extensions.insert(
        "spiral_starting_flow_ratio".to_owned(),
        ConfigValue::Float(f64::from(starting_flow)),
    );
    cfg.extensions.insert(
        "spiral_finishing_flow_ratio".to_owned(),
        ConfigValue::Float(f64::from(finishing_flow)),
    );
    cfg
}

fn move_cmd(
    x: Option<f32>,
    y: Option<f32>,
    z: Option<f32>,
    e: Option<f32>,
    f: Option<f32>,
) -> GCodeCommand {
    GCodeCommand::Move {
        x,
        y,
        z,
        e,
        f,
        role: ExtrusionRole::OuterWall,
    }
}

/// Build one layer with an explicit canonical initial Z-only move, the entity's
/// first-point positioning move (e None), and one extrusion move per target
/// point. `e_cursor` carries absolute E across layers; each extrusion move
/// advances it by `e_per_move`.
fn layer_commands(
    first_point: (f32, f32),
    targets: &[(f32, f32)],
    z: f32,
    e_cursor: &mut f64,
    e_per_move: f32,
) -> Vec<GCodeCommand> {
    let mut commands = vec![
        move_cmd(None, None, Some(z), None, None),
        move_cmd(
            Some(first_point.0),
            Some(first_point.1),
            Some(z),
            None,
            Some(1800.0),
        ),
    ];
    for &(x, y) in targets {
        *e_cursor += f64::from(e_per_move);
        commands.push(move_cmd(
            Some(x),
            Some(y),
            Some(z),
            Some(*e_cursor as f32),
            Some(1800.0),
        ));
    }
    commands
}

#[derive(Debug, Clone, Copy)]
struct G1Line {
    x: Option<f32>,
    y: Option<f32>,
    z: Option<f32>,
    e: Option<f32>,
}

fn parse_g1_lines(gcode: &str) -> Vec<G1Line> {
    let mut lines = Vec::new();
    for raw in gcode.lines() {
        let line = raw.trim();
        if !line.starts_with("G1") && !line.starts_with("G0") {
            continue;
        }
        let mut parsed = G1Line {
            x: None,
            y: None,
            z: None,
            e: None,
        };
        for token in line.split_whitespace().skip(1) {
            let (axis, value) = token.split_at(1);
            let Ok(number) = value.parse::<f32>() else {
                continue;
            };
            match axis {
                "X" => parsed.x = Some(number),
                "Y" => parsed.y = Some(number),
                "Z" => parsed.z = Some(number),
                "E" => parsed.e = Some(number),
                _ => {}
            }
        }
        lines.push(parsed);
    }
    lines
}

fn serialize(commands: &[GCodeCommand]) -> String {
    let mut stream = vec![GCodeCommand::ExtrusionMode { absolute: false }];
    stream.extend(commands.iter().cloned());
    let ir = GCodeIR {
        commands: stream,
        ..Default::default()
    };
    DefaultGCodeSerializer::new()
        .serialize_gcode(&ir)
        .expect("serialization must succeed")
}

fn assert_close(actual: f32, expected: f32, context: &str) {
    assert!(
        (actual - expected).abs() <= 1e-4,
        "{context}: expected {expected}, got {actual}"
    );
}

/// AC-3: 3-layer square loop, side 10 mm, layer_height 0.2. Each layer has four
/// 10 mm extrusion segments (total 40 mm): factors 0.25, 0.5, 0.75, 1.0.
/// `SpiralVase::process_layer` replaces each layer's initial Z-only move with
/// `z - layer_height` (= previous layer print Z) and sets segment Z to
/// `z_prev + factor * layer_height`: layer 0 -> 0.05..0.20, layer 1 ->
/// 0.25..0.40, layer 2 -> 0.45..0.60.
#[test]
fn z_ramp_continuous() {
    let cfg = config(false, None, 0.0, 0.0);
    let mut stage = SpiralVase::new(cfg.spiral_vase_config().unwrap(), cfg.resolution());
    let mut e_cursor = 0.0_f64;
    let square = [(10.0, 0.0), (10.0, 10.0), (0.0, 10.0), (0.0, 0.0)];
    let mut emitted = Vec::new();
    for layer in 0..3u32 {
        let z = 0.2 * (layer + 1) as f32;
        let layer_cmds = layer_commands((0.0, 0.0), &square, z, &mut e_cursor, 1.0);
        stage.enable(true);
        emitted.extend(stage.process_layer(layer_cmds, layer == 2));
    }
    let lines = parse_g1_lines(&serialize(&emitted));
    let z_only: Vec<&G1Line> = lines
        .iter()
        .filter(|line| line.x.is_none() && line.y.is_none() && line.z.is_some())
        .collect();
    assert_eq!(z_only.len(), 3, "each layer emits one initial Z-only move");
    // AC-3: layer 1's initial Z equals layer 0's end Z; layer 2's initial Z
    // equals layer 1's end Z.
    let extruding: Vec<&G1Line> = lines.iter().filter(|line| line.e.is_some()).collect();
    assert_eq!(
        extruding.len(),
        16,
        "4 main extrusion moves x 3 layers + 4 transition clones"
    );
    let main_per_layer = 4usize;
    for layer in 0..3u32 {
        let layer_lines =
            &extruding[layer as usize * main_per_layer..(layer as usize + 1) * main_per_layer];
        let z_prev = 0.2 * layer as f32;
        for (index, line) in layer_lines.iter().enumerate() {
            let cumulative = 10.0 * (index + 1) as f32;
            let factor = cumulative / 40.0;
            let expected_z = z_prev + factor * 0.2;
            assert_close(
                line.z.expect("extrusion move carries Z"),
                expected_z,
                &format!("layer {layer} segment {index}"),
            );
        }
        let layer_end_z = layer_lines
            .last()
            .and_then(|line| line.z)
            .expect("layer end Z");
        if layer < 2 {
            let next_initial_z = z_only[(layer + 1) as usize]
                .z
                .expect("next layer initial Z");
            assert_close(
                next_initial_z,
                layer_end_z,
                &format!("layer {} initial Z == layer {layer} end Z", layer + 1),
            );
        }
    }
}

/// AC-4: smooth spiral interpolation and E rescaling, gated by the flag and
/// the `spiral_mode_max_xy_smoothing` cap (200% of 0.4 mm nozzle = 0.8 mm).
///
/// Previous layer polyline: (0,0) -> (0.4,0), last point (0.4,0).
/// Current layer: first point (0.4,0), moves to p1=(0.4,0.6) then p2=(1.0,0.6),
/// each 0.6 mm (total 1.2 mm): factors 0.5 and 1.0.
/// p1 nearest point on previous segment = (0.4,0), dist 0.6 < 0.8:
///   target = (0.4,0) * 0.5 + (0.4,0.6) * 0.5 = (0.4,0.3);
///   modified_dist from last_point (0.4,0) = 0.3; E scale = 0.3 / 0.6 = 0.5.
/// p2 nearest point = (0.4,0), dist = sqrt(0.6^2 + 0.6^2) = 0.848528 > 0.8:
///   unshifted (1.0, 0.6), E unscaled (1.0).
/// With cap 50% (0.2 mm) both vertices exceed the cap and stay unshifted.
#[test]
fn xy_smoothing_gated_by_flag_and_cap() {
    let previous = [(0.0, 0.0), (0.4, 0.0)];
    let current = [(0.4, 0.6), (1.0, 0.6)];

    let run = |smooth: bool, cap: Option<&str>| -> Vec<G1Line> {
        let cfg = config(smooth, cap, 0.0, 0.0);
        let mut stage = SpiralVase::new(cfg.spiral_vase_config().unwrap(), cfg.resolution());
        let mut e_cursor = 0.0_f64;
        let layer0 = layer_commands((10.0, 0.0), &previous, 0.2, &mut e_cursor, 1.0);
        let layer1 = layer_commands((0.4, 0.0), &current, 0.4, &mut e_cursor, 1.0);
        let mut emitted = Vec::new();
        stage.enable(true);
        emitted.extend(stage.process_layer(layer0, false));
        stage.enable(true);
        emitted.extend(stage.process_layer(layer1, false));
        parse_g1_lines(&serialize(&emitted))
            .into_iter()
            .filter(|line| line.e.is_some())
            .collect()
    };

    let smooth_default = run(true, None);
    // Layer 0 has 2 extrusion moves; layer 1's two moves follow.
    let layer1 = &smooth_default[2..4];
    assert_close(layer1[0].x.unwrap(), 0.4, "p1 smoothed X");
    assert_close(layer1[0].y.unwrap(), 0.3, "p1 smoothed Y");
    assert_close(layer1[0].e.unwrap(), 0.5, "p1 E rescaled by 0.3/0.6");
    assert_close(layer1[1].x.unwrap(), 1.0, "p2 beyond cap X unchanged");
    assert_close(layer1[1].y.unwrap(), 0.6, "p2 beyond cap Y unchanged");
    assert_close(layer1[1].e.unwrap(), 1.0, "p2 beyond cap E unscaled");

    let capped = run(true, Some("50%"));
    let capped_layer1 = &capped[2..4];
    assert_close(capped_layer1[0].x.unwrap(), 0.4, "cap 50% leaves p1 X");
    assert_close(capped_layer1[0].y.unwrap(), 0.6, "cap 50% leaves p1 Y");
    assert_close(capped_layer1[0].e.unwrap(), 1.0, "cap 50% leaves p1 E");
    assert_close(capped_layer1[1].x.unwrap(), 1.0, "cap 50% leaves p2 X");
    assert_close(capped_layer1[1].y.unwrap(), 0.6, "cap 50% leaves p2 Y");
    assert_close(capped_layer1[1].e.unwrap(), 1.0, "cap 50% leaves p2 E");

    let unsmoothed = run(false, None);
    let unsmoothed_layer1 = &unsmoothed[2..4];
    assert_close(unsmoothed_layer1[0].x.unwrap(), 0.4, "smooth=false p1 X");
    assert_close(unsmoothed_layer1[0].y.unwrap(), 0.6, "smooth=false p1 Y");
    assert_close(unsmoothed_layer1[0].e.unwrap(), 1.0, "smooth=false p1 E");
    assert_close(unsmoothed_layer1[1].x.unwrap(), 1.0, "smooth=false p2 X");
    assert_close(unsmoothed_layer1[1].y.unwrap(), 0.6, "smooth=false p2 Y");
    assert_close(unsmoothed_layer1[1].e.unwrap(), 1.0, "smooth=false p2 E");
}

/// AC-5: first/last layer flow ramps. Three enabled layers, four 1.0 mm E
/// moves each. `SpiralVase::process_layer` scales transition-in (layer 0) by
/// `starting + factor * (1 - starting)` and appends a flat-Z transition layer
/// after layer 2 with `finishing + (1 - factor) * (1 - finishing)`.
/// With starting 0.5 / finishing 0.25:
///   layer 0 E factors: 0.625, 0.75, 0.875, 1.0;
///   transition E factors: 0.8125, 0.625, 0.4375, 0.25.
/// At default 0.0: layer 0 factors 0.25, 0.5, 0.75, 1.0 and transition factors
/// 0.75, 0.5, 0.25, 0.0 (matching `SpiralVase.cpp`, not a disabled ramp).
#[test]
fn flow_ramps_first_last_layers() {
    let square = [(10.0, 0.0), (10.0, 10.0), (0.0, 10.0), (0.0, 0.0)];
    let run = |starting: f32, finishing: f32| -> Vec<G1Line> {
        let cfg = config(false, None, starting, finishing);
        let mut stage = SpiralVase::new(cfg.spiral_vase_config().unwrap(), cfg.resolution());
        let mut e_cursor = 0.0_f64;
        let mut emitted = Vec::new();
        for layer in 0..3u32 {
            let z = 0.2 * (layer + 1) as f32;
            let layer_cmds = layer_commands((0.0, 0.0), &square, z, &mut e_cursor, 1.0);
            stage.enable(true);
            emitted.extend(stage.process_layer(layer_cmds, layer == 2));
        }
        parse_g1_lines(&serialize(&emitted))
            .into_iter()
            .filter(|line| line.e.is_some())
            .collect()
    };

    let ramped = run(0.5, 0.25);
    assert_eq!(ramped.len(), 16);
    let layer0: Vec<f32> = ramped[0..4].iter().map(|line| line.e.unwrap()).collect();
    let expected_in = [0.625_f32, 0.75, 0.875, 1.0];
    for (index, (actual, expected)) in layer0.iter().zip(expected_in).enumerate() {
        assert_close(*actual, expected, &format!("layer0 ramp segment {index}"));
    }
    assert!(
        layer0.windows(2).all(|pair| pair[1] > pair[0]),
        "starting flow ramp must be monotonically increasing: {layer0:?}"
    );
    let transition: Vec<f32> = ramped[12..16].iter().map(|line| line.e.unwrap()).collect();
    let expected_out = [0.8125_f32, 0.625, 0.4375, 0.25];
    for (index, (actual, expected)) in transition.iter().zip(expected_out).enumerate() {
        assert_close(
            *actual,
            expected,
            &format!("transition ramp segment {index}"),
        );
    }
    assert!(
        transition.windows(2).all(|pair| pair[1] < pair[0]),
        "finishing transition layer must be monotonically decreasing: {transition:?}"
    );
    // Transition layer is flat-Z at the last layer's print Z (0.6).
    for (index, line) in ramped[12..16].iter().enumerate() {
        assert_close(
            line.z.expect("transition line Z"),
            0.6,
            &format!("transition flat Z segment {index}"),
        );
        let (expected_x, expected_y) = square[index];
        assert_close(line.x.unwrap(), expected_x, "transition X");
        assert_close(line.y.unwrap(), expected_y, "transition Y");
    }

    let defaults = run(0.0, 0.0);
    let default_in: Vec<f32> = defaults[0..4].iter().map(|line| line.e.unwrap()).collect();
    for (index, (actual, expected)) in default_in
        .iter()
        .zip([0.25_f32, 0.5, 0.75, 1.0])
        .enumerate()
    {
        assert_close(
            *actual,
            expected,
            &format!("default starting ramp segment {index}"),
        );
    }
    let default_out: Vec<f32> = defaults[12..16]
        .iter()
        .map(|line| line.e.unwrap())
        .collect();
    for (index, (actual, expected)) in default_out
        .iter()
        .zip([0.75_f32, 0.5, 0.25, 0.0])
        .enumerate()
    {
        assert_close(
            *actual,
            expected,
            &format!("default finishing ramp segment {index}"),
        );
    }
}

/// AC-6: tiny-move filter threshold `max(EPSILON, 2 * resolution)`.
/// With resolution 0.01 the threshold is 0.02 mm: the 0.01 mm move is dropped
/// while 0.02 and 0.05 mm moves survive. With resolution 0.03 the threshold is
/// 0.06 mm: 0.01, 0.02 and 0.05 mm moves are dropped while 10 mm moves survive.
#[test]
fn tiny_move_filter() {
    let first = (0.0, 0.0);
    let targets = [
        (10.0, 0.0),  // 10.00 mm keep
        (10.0, 0.01), // 0.01 mm drop at both resolutions
        (10.0, 0.06), // 0.05 mm keep at 0.01, drop at 0.03
        (10.0, 0.08), // 0.02 mm keep at 0.01, drop at 0.03
        (0.0, 0.08),  // 10.00 mm keep
    ];
    let run = |resolution: f32| -> Vec<G1Line> {
        let mut cfg = config(false, None, 0.0, 0.0);
        cfg.extensions.insert(
            "resolution".to_owned(),
            ConfigValue::Float(f64::from(resolution)),
        );
        let mut stage = SpiralVase::new(cfg.spiral_vase_config().unwrap(), cfg.resolution());
        let mut e_cursor = 0.0_f64;
        let layer = layer_commands(first, &targets, 0.2, &mut e_cursor, 1.0);
        stage.enable(true);
        parse_g1_lines(&serialize(&stage.process_layer(layer, true)))
            .into_iter()
            .filter(|line| line.e.is_some())
            .collect()
    };

    let default_res = run(0.01);
    assert_eq!(
        default_res.len(),
        4,
        "only the 0.01 mm segment is below max(1e-4, 2*0.01)=0.02 mm"
    );
    assert!(
        default_res
            .iter()
            .all(|line| (line.y.unwrap() - 0.01).abs() > 1e-4),
        "the (10, 0.01) tiny vertex must not be emitted"
    );
    let kept_ys: Vec<f32> = default_res.iter().map(|line| line.y.unwrap()).collect();
    assert_eq!(kept_ys, vec![0.0, 0.06, 0.08, 0.08]);

    let coarse_res = run(0.03);
    assert_eq!(
        coarse_res.len(),
        2,
        "max(1e-4, 2*0.03)=0.06 mm drops the 0.01, 0.02 and 0.05 mm moves"
    );
    let coarse_xs: Vec<f32> = coarse_res.iter().map(|line| line.x.unwrap()).collect();
    assert_eq!(coarse_xs, vec![10.0, 0.0]);
}

fn loop_layer(index: u32) -> slicer_ir::LayerCollectionIR {
    use slicer_ir::{
        ExtrusionPath3D, ExtrusionRole, LayerCollectionIR, Point3WithWidth, PrintEntity,
    };
    use slicer_sdk::test_support::fixtures::{extrusion_path3d_base, print_entity_base};

    let z = 0.2 * (index + 1) as f32;
    let point = |x: f32, y: f32| Point3WithWidth {
        x,
        y,
        z,
        width: 0.4,
        flow_factor: 1.0,
        ..Default::default()
    };
    let path = ExtrusionPath3D {
        points: vec![
            point(0.0, 0.0),
            point(10.0, 0.0),
            point(10.0, 10.0),
            point(0.0, 10.0),
            point(0.0, 0.0),
        ],
        ..extrusion_path3d_base(ExtrusionRole::OuterWall)
    };
    let entity = PrintEntity {
        entity_id: u64::from(index) + 1,
        path,
        tool_index: 0,
        ..print_entity_base(ExtrusionRole::OuterWall)
    };
    LayerCollectionIR {
        global_layer_index: index,
        z,
        ordered_entities: vec![entity],
        ..Default::default()
    }
}

/// Emitter hook wiring: `DefaultGCodeEmitter::emit_gcode` runs the SpiralVase
/// stage after layer lowering; default (`spiral_mode = false`) output is
/// byte-identical with and without the key explicitly false.
#[test]
fn emitter_hooks_spiral_stage_and_default_is_byte_identical() {
    use slicer_gcode::{DefaultGCodeEmitter, GCodeEmitter};

    let layers: Vec<_> = (0..3).map(loop_layer).collect();
    let emit = |cfg: ResolvedConfig| -> String {
        let ir = DefaultGCodeEmitter::new("spiral-test".to_string())
            .with_resolved_config(cfg)
            .emit_gcode(&layers)
            .expect("emit must succeed");
        DefaultGCodeSerializer::new()
            .serialize_gcode(&ir)
            .expect("serialize must succeed")
    };

    let baseline = emit(ResolvedConfig::default());
    let mut explicit_false = ResolvedConfig::default();
    explicit_false
        .extensions
        .insert("spiral_mode".to_owned(), ConfigValue::Bool(false));
    assert_eq!(
        baseline,
        emit(explicit_false),
        "spiral_mode=false must leave emitted output byte-identical"
    );

    let mut spiral_cfg = config(false, None, 0.0, 0.0);
    spiral_cfg.bottom_shell_layers = 1;
    let spiral_out = emit(spiral_cfg);
    let lines = parse_g1_lines(&spiral_out);
    let extruding: Vec<&G1Line> = lines.iter().filter(|line| line.e.is_some()).collect();
    // Layer 0 is the bottom shell (disabled): 4 extrusion lines at flat Z=0.2.
    // Layer 1 is enabled: 4 ramped lines 0.25..0.40.
    // Layer 2 is enabled + last: 4 main ramped lines 0.45..0.60 plus 4
    // flat-Z transition clones at Z=0.6.
    assert_eq!(extruding.len(), 4 + 4 + 4 + 4);
    for line in &extruding[0..4] {
        assert_close(line.z.unwrap(), 0.2, "disabled bottom layer stays flat");
    }
    let z_only: Vec<&G1Line> = lines
        .iter()
        .filter(|line| line.x.is_none() && line.y.is_none() && line.z.is_some())
        .collect();
    assert_eq!(
        z_only.len(),
        2,
        "one synthetic initial Z move per enabled layer"
    );
    assert_close(
        z_only[0].z.unwrap(),
        0.2,
        "layer 1 initial Z == layer 0 end Z",
    );
    assert_close(
        z_only[1].z.unwrap(),
        0.4,
        "layer 2 initial Z == layer 1 end Z",
    );
    let expected_layer1 = [0.25_f32, 0.30, 0.35, 0.40];
    for (index, expected) in expected_layer1.into_iter().enumerate() {
        assert_close(
            extruding[4 + index].z.unwrap(),
            expected,
            &format!("emitter layer 1 segment {index}"),
        );
    }
    let expected_layer2 = [0.45_f32, 0.50, 0.55, 0.60];
    for (index, expected) in expected_layer2.into_iter().enumerate() {
        assert_close(
            extruding[8 + index].z.unwrap(),
            expected,
            &format!("emitter layer 2 segment {index}"),
        );
    }
    for line in &extruding[12..16] {
        assert_close(line.z.unwrap(), 0.6, "transition clones stay flat at 0.6");
    }
}
