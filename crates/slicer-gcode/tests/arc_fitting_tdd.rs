#![allow(missing_docs)]

//! Packet `orca-feature-gaps_30_quality-precision-emitter`: `enable_arc_fitting`
//! `G2`/`G3` arc conversion in `DefaultGCodeEmitter`.
//!
//! Canonical references (`OrcaSlicerDocumented`):
//! - `GCode.cpp` `GCode::_extrude`: arc-fitting gate
//!   (`!enable_arc_fitting || fitting_result.empty() || spiral_mode || sloped ||
//!   z_contoured` → `G2`/`G3` disabled).
//! - `GCodeWriter.cpp` `GCodeWriter::extrude_arc_to_xy` / `GCodeG2G3Formatter`:
//!   `G2`/`G3 X.. Y.. I.. J.. E..` with relative I/J center offset.
//! - `ArcFitter.cpp` `ArcFitter::do_arc_fitting` / `Polyline.cpp`
//!   `Polyline::simplify_by_fitting_arc`: three-point circle fit bounded by
//!   the deviation tolerance and minimum arc-segment count.
//!
//! Fixtures are 64-segment circles plus a subsequent straight polyline. The
//! tests parse the serialized G-code itself, never an emitter-internal
//! expectation, so `E` conservation and arc geometry are measured against an
//! independent oracle.

use std::f32::consts::TAU;

use slicer_gcode::{DefaultGCodeEmitter, DefaultGCodeSerializer, GCodeEmitter, GCodeSerializer};
use slicer_ir::{
    ConfigValue, ExtrusionPath3D, ExtrusionRole, LayerCollectionIR, ObjectId, Point3WithWidth,
    PrintEntity, RegionKey, ResolvedConfig,
};
use slicer_sdk::test_support::fixtures::{extrusion_path3d_base, print_entity_base};

const CIRCLE_RADIUS_MM: f32 = 5.0;
const CIRCLE_CENTER_MM: f32 = 50.0;
const CIRCLE_SEGMENTS: usize = 64;
const LAYER_Z: f32 = 0.2;
const RESOLUTION_MM: f32 = 0.01;

fn p3w(x: f32, y: f32, z: f32) -> Point3WithWidth {
    Point3WithWidth {
        x,
        y,
        z,
        width: 0.4,
        flow_factor: 1.0,
        ..Default::default()
    }
}

/// 64-segment circle (closed with the explicit first-point repeat the IR
/// expects for loops), radius 10 mm, centered at (50, 50) mm.
fn circle_points() -> Vec<Point3WithWidth> {
    let mut points = Vec::with_capacity(CIRCLE_SEGMENTS + 1);
    for i in 0..CIRCLE_SEGMENTS {
        let angle = TAU * (i as f32) / (CIRCLE_SEGMENTS as f32);
        points.push(p3w(
            CIRCLE_CENTER_MM + CIRCLE_RADIUS_MM * angle.cos(),
            CIRCLE_CENTER_MM + CIRCLE_RADIUS_MM * angle.sin(),
            LAYER_Z,
        ));
    }
    points.push(points[0]);
    points
}

fn region_key() -> RegionKey {
    RegionKey {
        global_layer_index: 0,
        object_id: ObjectId::from("arc-fixture"),
        region_id: 0,
        variant_chain: Vec::new(),
    }
}

fn entity_with_id(
    entity_id: u64,
    points: Vec<Point3WithWidth>,
    role: ExtrusionRole,
) -> PrintEntity {
    PrintEntity {
        entity_id,
        path: ExtrusionPath3D {
            points,
            ..extrusion_path3d_base(role.clone())
        },
        region_key: region_key(),
        ..print_entity_base(role)
    }
}

/// Circle entity followed by a short straight subsequent polyline so the test
/// observes that `G1` moves after an arc stay E-synced.
fn circle_and_tail_layer() -> LayerCollectionIR {
    let circle = entity_with_id(1, circle_points(), ExtrusionRole::OuterWall);
    let tail = entity_with_id(
        2,
        vec![
            p3w(70.0, 50.0, LAYER_Z),
            p3w(72.0, 50.0, LAYER_Z),
            p3w(74.0, 50.0, LAYER_Z),
        ],
        ExtrusionRole::SparseInfill,
    );
    LayerCollectionIR {
        global_layer_index: 0,
        z: LAYER_Z,
        ordered_entities: vec![circle, tail],
        ..Default::default()
    }
}

fn config(
    enable_arc_fitting: Option<bool>,
    use_relative_e: bool,
    resolution_mm: f32,
    extra: &[(&str, ConfigValue)],
) -> ResolvedConfig {
    let mut cfg = ResolvedConfig::default();
    if let Some(enabled) = enable_arc_fitting {
        cfg.extensions
            .insert("enable_arc_fitting".into(), ConfigValue::Bool(enabled));
    }
    cfg.extensions.insert(
        "use_relative_e_distances".into(),
        ConfigValue::Bool(use_relative_e),
    );
    cfg.extensions.insert(
        "resolution".into(),
        ConfigValue::Float(f64::from(resolution_mm)),
    );
    for (key, value) in extra {
        cfg.extensions.insert((*key).to_string(), value.clone());
    }
    cfg
}

fn emit(cfg: ResolvedConfig, relative: bool, rows: &[LayerCollectionIR]) -> String {
    let emitter = DefaultGCodeEmitter::new("arc-fitting-tdd".to_string())
        .with_resolved_config(cfg)
        .with_extrusion_mode(relative);
    let ir = emitter.emit_gcode(rows).expect("emit_gcode must succeed");
    DefaultGCodeSerializer::with_extrusion_mode(relative)
        .serialize_gcode(&ir)
        .expect("serialization must succeed")
}

// ── Independent G-code line parser ────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MotionKind {
    Rapid,
    Linear,
    ArcCw,
    ArcCcw,
}

#[derive(Debug, Clone, Copy)]
struct MotionLine {
    kind: MotionKind,
    x: Option<f32>,
    y: Option<f32>,
    z: Option<f32>,
    i: Option<f32>,
    j: Option<f32>,
    e: Option<f32>,
    f: Option<f32>,
}

fn parse_motion_lines(gcode: &str) -> Vec<MotionLine> {
    let mut out = Vec::new();
    for raw in gcode.lines() {
        let line = raw.trim();
        let (kind, rest) = if let Some(rest) = line.strip_prefix("G0 ") {
            (MotionKind::Rapid, rest)
        } else if let Some(rest) = line.strip_prefix("G1 ") {
            (MotionKind::Linear, rest)
        } else if let Some(rest) = line.strip_prefix("G2 ") {
            (MotionKind::ArcCw, rest)
        } else if let Some(rest) = line.strip_prefix("G3 ") {
            (MotionKind::ArcCcw, rest)
        } else {
            continue;
        };
        let mut motion = MotionLine {
            kind,
            x: None,
            y: None,
            z: None,
            i: None,
            j: None,
            e: None,
            f: None,
        };
        for token in rest.split_whitespace() {
            if token.starts_with(';') {
                break;
            }
            let Some((axis, value)) = token.split_at_checked(1) else {
                continue;
            };
            let Ok(number) = value.parse::<f32>() else {
                continue;
            };
            match axis {
                "X" => motion.x = Some(number),
                "Y" => motion.y = Some(number),
                "Z" => motion.z = Some(number),
                "I" => motion.i = Some(number),
                "J" => motion.j = Some(number),
                "E" => motion.e = Some(number),
                "F" => motion.f = Some(number),
                _ => {}
            }
        }
        out.push(motion);
    }
    out
}

fn total_extruded_e(lines: &[MotionLine], relative: bool) -> f64 {
    let mut total = 0.0_f64;
    let mut last_abs = 0.0_f64;
    for line in lines {
        let Some(e) = line.e else {
            continue;
        };
        let e = f64::from(e);
        if relative {
            total += e;
        } else {
            total += e - last_abs;
            last_abs = e;
        }
    }
    total
}

fn arc_lines(lines: &[MotionLine]) -> Vec<&MotionLine> {
    lines
        .iter()
        .filter(|line| matches!(line.kind, MotionKind::ArcCw | MotionKind::ArcCcw))
        .collect()
}

// ── AC-1: default path emits no arcs ──────────────────────────────────────

#[test]
fn default_path_emits_no_arcs() {
    let rows = [circle_and_tail_layer()];
    let default_gcode = emit(config(None, true, RESOLUTION_MM, &[]), true, &rows);
    let explicit_false = emit(config(Some(false), true, RESOLUTION_MM, &[]), true, &rows);
    assert_eq!(
        default_gcode, explicit_false,
        "absent enable_arc_fitting must be the default-false path byte for byte"
    );
    let lines = parse_motion_lines(&default_gcode);
    assert!(!lines.is_empty(), "fixture must emit motion lines");
    assert!(
        arc_lines(&lines).is_empty(),
        "enable_arc_fitting=false must emit zero G2/G3 lines; got {:?}",
        arc_lines(&lines)
    );
    assert!(
        lines
            .iter()
            .all(|line| matches!(line.kind, MotionKind::Rapid | MotionKind::Linear)),
        "default path must contain only linear/rapid motion"
    );
    // The 64-segment circle's vertices (plus tail) must produce more than a
    // minimal few-move stream under the default linear path.
    assert!(
        lines.len() >= CIRCLE_SEGMENTS / 2,
        "default linear circle fixture must emit many motion lines, got {}",
        lines.len()
    );
}

// ── AC-2: coalescing and E conservation ───────────────────────────────────

#[test]
fn arc_enabled_emits_g2_g3_and_conserves_e() {
    let rows = [circle_and_tail_layer()];
    let linear_gcode = emit(config(Some(false), true, RESOLUTION_MM, &[]), true, &rows);
    let linear_lines = parse_motion_lines(&linear_gcode);
    assert!(!linear_lines.is_empty(), "linear fixture must emit motion");

    for relative in [true, false] {
        let linear_gcode = emit(
            config(Some(false), relative, RESOLUTION_MM, &[]),
            relative,
            &rows,
        );
        let arc_gcode = emit(
            config(Some(true), relative, RESOLUTION_MM, &[]),
            relative,
            &rows,
        );
        let linear_lines = parse_motion_lines(&linear_gcode);
        let arc_motion = parse_motion_lines(&arc_gcode);
        assert!(
            !arc_lines(&arc_motion).is_empty(),
            "arc-enabled 64-segment circle must emit at least one G2/G3 \
             (relative={relative}); g-code:\n{arc_gcode}"
        );
        assert!(
            arc_motion.len() < linear_lines.len(),
            "arc fitting must strictly reduce motion lines (relative={relative}): \
             arc={} linear={}",
            arc_motion.len(),
            linear_lines.len()
        );

        // Subsequent G1 moves must still be present after the circle entity.
        let last_kind = arc_motion
            .iter()
            .rev()
            .find(|line| line.kind == MotionKind::Linear)
            .map(|line| line.kind);
        assert_eq!(
            last_kind,
            Some(MotionKind::Linear),
            "tail polyline G1 moves must survive after the arc-fitted circle \
             (relative={relative})"
        );

        let linear_e = total_extruded_e(&linear_lines, relative);
        let arc_e = total_extruded_e(&arc_motion, relative);
        assert!(linear_e > 0.0, "linear fixture must extrude positive E");
        assert!(
            (arc_e - linear_e).abs() <= 1e-3,
            "total extruded E must match the linear run within 1e-3 mm \
             (relative={relative}): arc={arc_e} linear={linear_e}"
        );

        // Explicit E-sync oracle: the final absolute E position (M82) and the
        // final cumulative E (M83) both match the linear run.
        if !relative {
            let arc_last_e = arc_motion
                .iter()
                .rev()
                .find_map(|line| line.e)
                .expect("arc run must carry E");
            let linear_last_e = linear_lines
                .iter()
                .rev()
                .find_map(|line| line.e)
                .expect("linear run must carry E");
            assert!(
                (f64::from(arc_last_e) - f64::from(linear_last_e)).abs() <= 1e-3,
                "M82 final absolute E must stay synced: arc={arc_last_e} linear={linear_last_e}"
            );
        }
    }
}

// ── AC-3: deviation bound against the emitted circle ──────────────────────

#[test]
fn arc_deviation_within_resolution() {
    let rows = [circle_and_tail_layer()];
    let gcode = emit(config(Some(true), true, RESOLUTION_MM, &[]), true, &rows);
    let motion = parse_motion_lines(&gcode);
    let arcs = arc_lines(&motion);
    assert!(
        !arcs.is_empty(),
        "fixture must emit at least one G2/G3 arc to verify deviation"
    );

    // Track the emitted XY position through motion lines to recover each
    // arc's start point, then derive (cx, cy, r) from (start, I, J).
    let mut current = (0.0_f32, 0.0_f32);
    let circle_vertices = circle_points();
    let mut checked_arcs = 0usize;
    for line in &motion {
        let start_xy = current;
        if let Some(x) = line.x {
            current.0 = x;
        }
        if let Some(y) = line.y {
            current.1 = y;
        }
        if !matches!(line.kind, MotionKind::ArcCw | MotionKind::ArcCcw) {
            continue;
        }
        let (Some(i), Some(j)) = (line.i, line.j) else {
            panic!("emitted arc must carry I and J: {line:?}");
        };
        let cx = f64::from(start_xy.0) + f64::from(i);
        let cy = f64::from(start_xy.1) + f64::from(j);
        let radius = (f64::from(i).powi(2) + f64::from(j).powi(2)).sqrt();
        assert!(radius > 0.0, "emitted arc radius must be positive");
        for vertex in &circle_vertices {
            let dist =
                ((f64::from(vertex.x) - cx).powi(2) + (f64::from(vertex.y) - cy).powi(2)).sqrt();
            let deviation = (dist - radius).abs();
            assert!(
                deviation <= f64::from(RESOLUTION_MM) + 1e-3,
                "vertex ({}, {}) deviates {deviation} mm from fitted circle \
                 center=({cx}, {cy}) radius={radius} (limit {} mm)",
                vertex.x,
                vertex.y,
                RESOLUTION_MM
            );
        }
        checked_arcs += 1;
    }
    assert!(checked_arcs > 0, "at least one arc must have been checked");
}

// ── AC-5: bypass guards ───────────────────────────────────────────────────

#[test]
fn bypass_guards_never_emit_arcs() {
    // (a) spiral_mode = true suppresses arc fitting entirely.
    let rows = [circle_and_tail_layer()];
    let spiral_cfg = |arc: bool| {
        config(
            Some(arc),
            true,
            RESOLUTION_MM,
            &[("spiral_mode", ConfigValue::Bool(true))],
        )
    };
    let spiral_off = emit(spiral_cfg(false), true, &rows);
    let spiral_on = emit(spiral_cfg(true), true, &rows);
    let spiral_motion = parse_motion_lines(&spiral_on);
    assert!(
        arc_lines(&spiral_motion).is_empty(),
        "spiral_mode=true must emit zero G2/G3 lines; got {:?}",
        arc_lines(&spiral_motion)
    );
    assert_eq!(
        spiral_off, spiral_on,
        "arc fitting under spiral_mode must be byte-identical to disabled"
    );

    // (b) travel moves stay G0 even with arc fitting enabled.
    let travel_entity = entity_with_id(
        1,
        circle_points(),
        ExtrusionRole::Custom("Travel".to_string()),
    );
    let travel_layer = [LayerCollectionIR {
        global_layer_index: 0,
        z: LAYER_Z,
        ordered_entities: vec![travel_entity],
        ..Default::default()
    }];
    let travel_on = emit(
        config(Some(true), true, RESOLUTION_MM, &[]),
        true,
        &travel_layer,
    );
    let travel_off = emit(
        config(Some(false), true, RESOLUTION_MM, &[]),
        true,
        &travel_layer,
    );
    let travel_motion = parse_motion_lines(&travel_on);
    assert!(!travel_motion.is_empty(), "travel fixture must emit moves");
    assert!(
        arc_lines(&travel_motion).is_empty(),
        "travel moves must never be arc-fitted; got {:?}",
        arc_lines(&travel_motion)
    );
    assert!(
        travel_motion
            .iter()
            .all(|line| line.kind == MotionKind::Rapid),
        "travel entity must stay G0; got {:?}",
        travel_motion.iter().map(|l| l.kind).collect::<Vec<_>>()
    );
    assert_eq!(
        travel_off, travel_on,
        "arc fitting on travel must be byte-identical to disabled"
    );

    // (c) order_lock entities bypass arc fitting.
    let mut locked_entity = entity_with_id(1, circle_points(), ExtrusionRole::OuterWall);
    locked_entity.path.order_lock = Some(7);
    let locked_layer = [LayerCollectionIR {
        global_layer_index: 0,
        z: LAYER_Z,
        ordered_entities: vec![locked_entity],
        ..Default::default()
    }];
    let locked_on = emit(
        config(Some(true), true, RESOLUTION_MM, &[]),
        true,
        &locked_layer,
    );
    let locked_off = emit(
        config(Some(false), true, RESOLUTION_MM, &[]),
        true,
        &locked_layer,
    );
    let locked_motion = parse_motion_lines(&locked_on);
    assert!(
        arc_lines(&locked_motion).is_empty(),
        "order_lock entity must emit zero G2/G3 lines; got {:?}",
        arc_lines(&locked_motion)
    );
    assert_eq!(
        locked_off, locked_on,
        "arc fitting on order_lock entity must be byte-identical to disabled"
    );

    // (d) non-constant-Z segments never produce arcs.
    let varying_z: Vec<Point3WithWidth> = circle_points()
        .into_iter()
        .enumerate()
        .map(|(index, mut point)| {
            point.z = LAYER_Z + 0.01 * (index as f32);
            point
        })
        .collect();
    let varying_entity = entity_with_id(1, varying_z, ExtrusionRole::OuterWall);
    let varying_layer = [LayerCollectionIR {
        global_layer_index: 0,
        z: LAYER_Z,
        ordered_entities: vec![varying_entity],
        ..Default::default()
    }];
    let varying_on = emit(
        config(Some(true), true, RESOLUTION_MM, &[]),
        true,
        &varying_layer,
    );
    let varying_motion = parse_motion_lines(&varying_on);
    assert!(
        arc_lines(&varying_motion).is_empty(),
        "non-constant-Z segments must emit zero G2/G3 lines; got {:?}",
        arc_lines(&varying_motion)
    );
    assert!(
        !varying_motion.is_empty(),
        "varying-Z fixture must still emit linear motion"
    );
}
