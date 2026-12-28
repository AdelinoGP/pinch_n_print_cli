#![allow(missing_docs)]

//! TDD tests for packet 169 Step 2: Marlin-style simplified trapezoid print
//! time estimator + per-tool extruded volume accounting.
//!
//! Contract facts locked by these tests (mirroring `serialize.rs`):
//! - `GCodeIR` `Move.e` is ALWAYS an absolute E position; `ExtrusionMode`
//!   affects serialization only, never IR interpretation.
//! - `Retract`/`Unretract` are e-axis deltas (excluded from volume) that
//!   adjust the absolute-E accumulator.
//! - Estimator operates in mm (G-code space).

use std::collections::BTreeMap;

use slicer_gcode::{
    estimate_print, DefaultGCodeEmitter, EstimatorLimits, GCodeEmitter, PrintEstimate,
};
use slicer_ir::{
    ExtrusionPath3D, ExtrusionRole, GCodeCommand, GCodeIR, ObjectId, Point3WithWidth, PrintEntity,
    RegionKey, ResolvedConfig,
};
use slicer_sdk::test_support::fixtures::extrusion_path3d_base;
use slicer_sdk::test_support::fixtures::print_entity_base;

fn mv(x: f32, y: f32, e: Option<f32>, f: Option<f32>) -> GCodeCommand {
    GCodeCommand::Move {
        x: Some(x),
        y: Some(y),
        z: None,
        e,
        f,
        role: ExtrusionRole::OuterWall,
    }
}

fn ir_with(commands: Vec<GCodeCommand>) -> GCodeIR {
    GCodeIR {
        commands,
        ..Default::default()
    }
}

// ============================================================================
// Test 1: single straight 100 mm segment, analytic trapezoid
// ============================================================================

#[test]
fn trapezoid_single_segment_analytic() {
    let limits = EstimatorLimits {
        max_acceleration: 500.0,
        max_acceleration_travel: 500.0,
        jerk_xy: 9.0,
        ..Default::default()
    };
    // Three Move commands forming one straight 100 mm XY segment at F3000
    // (50 mm/s). The first Move only establishes position (no prior point).
    let ir = ir_with(vec![
        mv(0.0, 0.0, None, Some(3000.0)),
        mv(50.0, 0.0, None, None),
        mv(100.0, 0.0, None, None),
    ]);

    let est: PrintEstimate = estimate_print(&ir, &limits, &BTreeMap::new());

    // Analytic trapezoid: v = 50 mm/s, a = 500 mm/s², entry/exit junction
    // speed v_j = min(jerk_xy, v) = 9 mm/s, distance d = 100 mm.
    let v = 50.0_f64;
    let a = 500.0_f64;
    let vj = 9.0_f64;
    let d = 100.0_f64;
    let analytic = 2.0 * (v - vj) / a + (d - (v * v - vj * vj) / a) / v;

    assert!(
        (est.total_time_s - analytic).abs() <= 0.02 * analytic,
        "total_time_s = {} not within 2% of analytic {}",
        est.total_time_s,
        analytic
    );
    assert!(
        est.total_time_s > 2.0,
        "total_time_s = {} must be strictly > 2.0 s",
        est.total_time_s
    );
}

// ============================================================================
// Test 2: two-tool volume map + toolchange count
// ============================================================================

#[test]
fn two_tool_volume_map_and_toolchange_count() {
    let limits = EstimatorLimits::default();
    let ir = ir_with(vec![
        mv(0.0, 0.0, None, Some(3000.0)),
        // Tool 0 extrudes an absolute-E delta of 10.0 mm.
        mv(20.0, 0.0, Some(10.0), None),
        GCodeCommand::ToolChange {
            after_entity_index: 0,
            from: 0,
            to: 1,
        },
        // Tool 1 extrudes an absolute-E delta of 5.0 mm (10.0 -> 15.0).
        mv(20.0, 10.0, Some(15.0), None),
    ]);
    let diameters = BTreeMap::from([(0u32, 1.75f32), (1u32, 1.75f32)]);

    let est = estimate_print(&ir, &limits, &diameters);

    let area = std::f64::consts::PI * (1.75f64 / 2.0).powi(2);

    assert_eq!(
        est.extruded_volume_mm3.keys().copied().collect::<Vec<_>>(),
        vec![0u32, 1u32],
        "extruded_volume_mm3 must have exactly keys {{0, 1}}"
    );
    assert!(
        (est.extruded_volume_mm3[&0] - 10.0 * area).abs() < 1e-3,
        "tool 0 volume {} != {}",
        est.extruded_volume_mm3[&0],
        10.0 * area
    );
    assert!(
        (est.extruded_volume_mm3[&1] - 5.0 * area).abs() < 1e-3,
        "tool 1 volume {} != {}",
        est.extruded_volume_mm3[&1],
        5.0 * area
    );
    assert!((est.filament_length_mm[&0] - 10.0).abs() < 1e-6);
    assert!((est.filament_length_mm[&1] - 5.0).abs() < 1e-6);
    assert_eq!(est.toolchange_count, 1);
}

// ============================================================================
// Test 3: emit_gcode fills metadata.estimated_print_time_s
// ============================================================================

fn point3(x: f32, y: f32, z: f32) -> Point3WithWidth {
    Point3WithWidth {
        x,
        y,
        z,
        width: 0.4,
        flow_factor: 1.0,
        ..Default::default()
    }
}

fn entity_fixture(points: Vec<Point3WithWidth>) -> PrintEntity {
    PrintEntity {
        entity_id: 1,
        path: ExtrusionPath3D {
            points,
            ..extrusion_path3d_base(ExtrusionRole::OuterWall)
        },
        tool_index: 0,
        region_key: RegionKey {
            global_layer_index: 0,
            object_id: ObjectId::from("test-object"),
            region_id: 0u64,
            variant_chain: Vec::new(),
        },
        ..print_entity_base(ExtrusionRole::OuterWall)
    }
}

#[test]
fn metadata_estimated_time_filled() {
    let emitter = DefaultGCodeEmitter::new("1.0.0-test".to_string());
    let entity = entity_fixture(vec![
        point3(0.0, 0.0, 0.2),
        point3(200.0, 0.0, 0.2),
        point3(200.0, 200.0, 0.2),
    ]);
    let layer = slicer_ir::LayerCollectionIR {
        global_layer_index: 0,
        z: 0.2,
        ordered_entities: vec![entity],
        ..Default::default()
    };

    let gcode_ir = emitter.emit_gcode(&[layer]).expect("emit should succeed");

    assert!(
        gcode_ir.metadata.estimated_print_time_s > 0,
        "estimated_print_time_s must be > 0 for a non-empty move stream"
    );

    // Must equal the estimator's total rounded to whole seconds, using the
    // same limits (default ResolvedConfig -> all-None machine limits ->
    // EstimatorLimits::default()) and default 1.75 mm diameters.
    let limits = EstimatorLimits::from_config(&ResolvedConfig::default());
    let est = estimate_print(&gcode_ir, &limits, &BTreeMap::new());
    assert_eq!(
        gcode_ir.metadata.estimated_print_time_s,
        est.total_time_s.round() as u32,
        "metadata time {} != estimator total {} rounded",
        gcode_ir.metadata.estimated_print_time_s,
        est.total_time_s
    );
}

// ============================================================================
// Test 4: fallback defaults when machine limits absent
// ============================================================================

#[test]
fn fallback_defaults_when_machine_limits_absent() {
    // ResolvedConfig::default() leaves every machine-limit/jerk key None.
    let cfg = ResolvedConfig::default();
    assert!(cfg.machine_max_acceleration_extruding.is_none());
    assert!(cfg.machine_max_jerk_x.is_none());

    let limits = EstimatorLimits::from_config(&cfg);

    // Documented fallbacks.
    assert_eq!(limits.max_acceleration, 1500.0);
    assert_eq!(limits.max_acceleration_travel, 1500.0);
    assert_eq!(limits.max_speed_xy, 200.0);
    assert_eq!(limits.max_speed_z, 12.0);
    assert_eq!(limits.max_speed_e, 25.0);
    assert_eq!(limits.jerk_xy, 9.0);
    assert_eq!(limits.jerk_z, 0.2);
    assert_eq!(limits.jerk_e, 2.5);

    let ir = ir_with(vec![
        mv(0.0, 0.0, None, Some(3000.0)),
        mv(30.0, 0.0, Some(2.0), None),
    ]);
    let est = estimate_print(&ir, &limits, &BTreeMap::new());
    assert!(
        est.total_time_s > 0.0,
        "total_time_s must be > 0 with fallback limits, got {}",
        est.total_time_s
    );
}
#[test]
fn elapsed_time_tracks_command_boundaries() {
    use std::collections::BTreeMap;

    use slicer_gcode::estimator::{estimate_print_with_elapsed, EstimatorLimits};
    use slicer_ir::{ExtrusionRole, GCodeCommand, GCodeIR};

    let gcode_ir = GCodeIR {
        commands: vec![
            GCodeCommand::Move {
                x: Some(0.0),
                y: Some(0.0),
                z: Some(0.0),
                e: None,
                f: Some(60.0),
                role: ExtrusionRole::Custom("Travel".to_string()),
            },
            GCodeCommand::Comment {
                text: ";LAYER_CHANGE".to_string(),
            },
            GCodeCommand::Move {
                x: Some(10.0),
                y: Some(0.0),
                z: Some(0.0),
                e: None,
                f: None,
                role: ExtrusionRole::Custom("Travel".to_string()),
            },
            GCodeCommand::Move {
                x: Some(20.0),
                y: Some(0.0),
                z: Some(0.0),
                e: None,
                f: None,
                role: ExtrusionRole::Custom("Travel".to_string()),
            },
        ],
        ..Default::default()
    };

    let (estimate, elapsed) =
        estimate_print_with_elapsed(&gcode_ir, &EstimatorLimits::default(), &BTreeMap::new());

    assert_eq!(elapsed.len(), gcode_ir.commands.len());
    assert!(elapsed.windows(2).all(|window| window[0] <= window[1]));
    assert!((elapsed.last().copied().unwrap() - estimate.total_time_s).abs() < f64::EPSILON);
    assert_eq!(elapsed[0], 0.0);
    assert_eq!(elapsed[1], 0.0);
    assert!(elapsed[2] > 0.0);
}

// ============================================================================
// Test 6: silent_mode selects the stealth variant (wayfinder ticket 117)
// ============================================================================

fn silent_test_config(silent: bool) -> ResolvedConfig {
    use slicer_ir::ConfigValue;
    let mut cfg = ResolvedConfig::default();
    // Distinct normal/stealth pairs on single-field seams (no min() coupling).
    cfg.apply_cli_key(
        "machine_max_speed_z",
        &ConfigValue::List(vec![ConfigValue::Float(12.0), ConfigValue::Float(6.0)]),
    )
    .expect("pair list must be accepted");
    cfg.apply_cli_key(
        "machine_max_acceleration_extruding",
        &ConfigValue::List(vec![ConfigValue::Float(1500.0), ConfigValue::Float(750.0)]),
    )
    .expect("pair list must be accepted");
    // The time test below drives travel moves (no extrusion), which the
    // estimator caps with the *travel* acceleration — so it needs its own
    // distinct pair, or both estimates coincide.
    cfg.apply_cli_key(
        "machine_max_acceleration_travel",
        &ConfigValue::List(vec![ConfigValue::Float(1200.0), ConfigValue::Float(600.0)]),
    )
    .expect("pair list must be accepted");
    cfg.apply_cli_key(
        "machine_max_jerk_e",
        &ConfigValue::List(vec![ConfigValue::Float(2.5), ConfigValue::Float(1.0)]),
    )
    .expect("pair list must be accepted");
    cfg.apply_cli_key("silent_mode", &ConfigValue::Bool(silent))
        .expect("silent_mode must be accepted");
    cfg
}

#[test]
fn silent_mode_false_uses_normal_variant() {
    let limits = EstimatorLimits::from_config(&silent_test_config(false));
    assert_eq!(limits.max_speed_z, 12.0);
    assert_eq!(limits.max_acceleration, 1500.0);
    assert_eq!(limits.max_acceleration_travel, 1200.0);
    assert_eq!(limits.jerk_e, 2.5);
}

#[test]
fn silent_mode_true_uses_stealth_variant() {
    let limits = EstimatorLimits::from_config(&silent_test_config(true));
    assert_eq!(limits.max_speed_z, 6.0);
    assert_eq!(limits.max_acceleration, 750.0);
    assert_eq!(limits.max_acceleration_travel, 600.0);
    assert_eq!(limits.jerk_e, 1.0);
}

#[test]
fn silent_mode_without_configured_limits_keeps_fallbacks() {
    use slicer_ir::ConfigValue;
    let mut cfg = ResolvedConfig::default();
    cfg.apply_cli_key("silent_mode", &ConfigValue::Bool(true))
        .expect("silent_mode must be accepted");
    // Absent keys stay None, so stealth selection has nothing to select and
    // every field falls back to the estimator default.
    assert_eq!(
        EstimatorLimits::from_config(&cfg),
        EstimatorLimits::default()
    );
}

#[test]
fn silent_mode_changes_estimated_time_at_non_default_values() {
    // End-to-end through the real seam: the same move stream estimates slower
    // under stealth limits than under normal limits.
    let ir = ir_with(vec![
        mv(0.0, 0.0, None, Some(3000.0)),
        mv(100.0, 0.0, None, None),
    ]);
    let normal = EstimatorLimits::from_config(&silent_test_config(false));
    let stealth = EstimatorLimits::from_config(&silent_test_config(true));
    let t_normal = estimate_print(&ir, &normal, &BTreeMap::new()).total_time_s;
    let t_stealth = estimate_print(&ir, &stealth, &BTreeMap::new()).total_time_s;
    assert!(
        t_stealth > t_normal,
        "stealth limits must estimate slower: stealth={t_stealth} normal={t_normal}"
    );
}

// ============================================================================
// Packet 27 AC-7: minimum-rate floors
// ============================================================================

fn limits_with_min_rates(min_extruding: f32, min_travel: f32) -> EstimatorLimits {
    use slicer_ir::ConfigValue;
    let mut cfg = ResolvedConfig::default();
    if min_extruding > 0.0 {
        cfg.extensions.insert(
            "machine_min_extruding_rate".to_owned(),
            ConfigValue::List(vec![
                ConfigValue::Float(f64::from(min_extruding)),
                ConfigValue::Float(f64::from(min_extruding)),
            ]),
        );
    }
    if min_travel > 0.0 {
        cfg.extensions.insert(
            "machine_min_travel_rate".to_owned(),
            ConfigValue::List(vec![
                ConfigValue::Float(f64::from(min_travel)),
                ConfigValue::Float(f64::from(min_travel)),
            ]),
        );
    }
    EstimatorLimits::from_config(&cfg)
}

fn one_hundred_mm_move(role: ExtrusionRole, e: Option<f32>) -> GCodeIR {
    ir_with(vec![
        GCodeCommand::Move {
            x: Some(0.0),
            y: Some(0.0),
            z: Some(0.2),
            e: None,
            f: Some(1200.0),
            role: ExtrusionRole::Custom("Travel".to_string()),
        },
        GCodeCommand::Move {
            x: Some(100.0),
            y: Some(0.0),
            z: Some(0.2),
            e,
            f: None,
            role,
        },
    ])
}

#[test]
fn min_extruding_rate_raises_slow_move_to_floor_with_strictly_smaller_time() {
    let ir = one_hundred_mm_move(ExtrusionRole::OuterWall, Some(1.0));
    let diameters = BTreeMap::new();

    // Programmed feedrate 1200 mm/min = 20 mm/s. Floor 50 mm/s raises it.
    let without_floor = estimate_print(&ir, &limits_with_min_rates(0.0, 0.0), &diameters);
    let with_floor = estimate_print(&ir, &limits_with_min_rates(50.0, 0.0), &diameters);
    assert_eq!(
        limits_with_min_rates(50.0, 0.0).min_extruding_rate,
        50.0,
        "from_config must read machine_min_extruding_rate"
    );
    assert!(
        with_floor.total_time_s < without_floor.total_time_s,
        "minimum rate is a floor: 20 mm/s raised to 50 mm/s must take less time \
         (with={}, without={})",
        with_floor.total_time_s,
        without_floor.total_time_s
    );

    // Exact analytic trapezoid at v = 50 mm/s, a = 1500 mm/s², jerk = 9 mm/s.
    let v = 50.0_f64;
    let a = 1500.0_f64;
    let vj = 9.0_f64;
    let d = 100.0_f64;
    let analytic = 2.0 * (v - vj) / a + (d - (v * v - vj * vj) / a) / v;
    assert!(
        (with_floor.total_time_s - analytic).abs() < 1e-9,
        "floored extruding time {} != analytic {}",
        with_floor.total_time_s,
        analytic
    );
}

#[test]
fn min_travel_rate_raises_slow_travel_to_floor_with_strictly_smaller_time() {
    let ir = one_hundred_mm_move(ExtrusionRole::Custom("Travel".to_string()), None);
    let diameters = BTreeMap::new();

    let without_floor = estimate_print(&ir, &limits_with_min_rates(0.0, 0.0), &diameters);
    let with_floor = estimate_print(&ir, &limits_with_min_rates(0.0, 50.0), &diameters);
    assert_eq!(
        limits_with_min_rates(0.0, 50.0).min_travel_rate,
        50.0,
        "from_config must read machine_min_travel_rate"
    );
    assert!(
        with_floor.total_time_s < without_floor.total_time_s,
        "travel floor must shorten a 20 mm/s travel move (with={}, without={})",
        with_floor.total_time_s,
        without_floor.total_time_s
    );

    // Travel acceleration is the default 1500 mm/s²; same trapezoid formula.
    let v = 50.0_f64;
    let a = 1500.0_f64;
    let vj = 9.0_f64;
    let d = 100.0_f64;
    let analytic = 2.0 * (v - vj) / a + (d - (v * v - vj * vj) / a) / v;
    assert!(
        (with_floor.total_time_s - analytic).abs() < 1e-9,
        "floored travel time {} != analytic {}",
        with_floor.total_time_s,
        analytic
    );
}

#[test]
fn zero_min_rates_leave_estimator_limits_unchanged() {
    let from_default = EstimatorLimits::from_config(&ResolvedConfig::default());
    assert_eq!(from_default.min_extruding_rate, 0.0);
    assert_eq!(from_default.min_travel_rate, 0.0);
    assert_eq!(from_default, EstimatorLimits::default());
}
