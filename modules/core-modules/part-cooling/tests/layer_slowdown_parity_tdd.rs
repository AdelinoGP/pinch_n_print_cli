// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/GCode/CoolingBuffer.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Canonical cooling layer-time and slowdown parity tests (packet 56).
//!
//! Every expected value is hand-derived from the cited canonical formula;
//! each test comment names the oracle function.

#![allow(missing_docs)]

use std::collections::HashMap;

use part_cooling::{LayerTimeSegment, PartCooling};
use slicer_ir::{
    ConfigValue, ConfigView, EntitySpeedProfile, ExtrusionPath3D, ExtrusionRole, LayerAnnotation,
    LayerAnnotationKind, LayerCollectionIR, Point3WithWidth, PrintEntity, RetractMode, TravelMove,
    TravelRetract, ZHop,
};
use slicer_sdk::test_support::fixtures::{extrusion_path3d_base, print_entity_base};
use slicer_sdk::traits::{
    EntityMutation, FinalizationModule, FinalizationOutputBuilder, LayerCollectionView, MergeOp,
};

// ---------------------------------------------------------------------------
// Fixture helpers
// ---------------------------------------------------------------------------

/// All declared part-cooling keys at their canonical manifest defaults, then
/// the per-test overrides.
fn base_fields() -> HashMap<String, ConfigValue> {
    HashMap::from([
        ("fan_max_speed".to_string(), ConfigValue::Percent(100.0)),
        ("fan_min_speed".to_string(), ConfigValue::Percent(20.0)),
        (
            "close_fan_the_first_x_layers".to_string(),
            ConfigValue::Int(1),
        ),
        (
            "enable_overhang_bridge_fan".to_string(),
            ConfigValue::Bool(true),
        ),
        ("overhang_fan_speed".to_string(), ConfigValue::Int(100)),
        (
            "overhang_fan_threshold".to_string(),
            ConfigValue::String("95%".to_string()),
        ),
        ("initial_layer_fan_speed".to_string(), ConfigValue::Int(-1)),
        (
            "internal_bridge_fan_speed".to_string(),
            ConfigValue::Int(-1),
        ),
        (
            "support_material_interface_fan_speed".to_string(),
            ConfigValue::Int(-1),
        ),
        ("ironing_fan_speed".to_string(), ConfigValue::Int(-1)),
        (
            "additional_cooling_fan_speed".to_string(),
            ConfigValue::Int(0),
        ),
        ("auxiliary_fan".to_string(), ConfigValue::Bool(false)),
        (
            "reduce_fan_stop_start_freq".to_string(),
            ConfigValue::Bool(false),
        ),
        ("slow_down_layer_time".to_string(), ConfigValue::Float(5.0)),
        (
            "slow_down_for_layer_cooling".to_string(),
            ConfigValue::Bool(true),
        ),
        ("slow_down_min_speed".to_string(), ConfigValue::Float(10.0)),
        (
            "dont_slow_down_outer_wall".to_string(),
            ConfigValue::Bool(false),
        ),
        (
            "fan_cooling_layer_time".to_string(),
            ConfigValue::Float(60.0),
        ),
        ("full_fan_speed_layer".to_string(), ConfigValue::Int(0)),
        ("part_cooling_fan_min_pwm".to_string(), ConfigValue::Int(0)),
        ("outer_wall_speed".to_string(), ConfigValue::Float(60.0)),
        ("inner_wall_speed".to_string(), ConfigValue::Float(60.0)),
        ("thin_wall_speed".to_string(), ConfigValue::Float(30.0)),
        ("top_surface_speed".to_string(), ConfigValue::Float(100.0)),
        (
            "bottom_surface_speed".to_string(),
            ConfigValue::Float(100.0),
        ),
        ("sparse_infill_speed".to_string(), ConfigValue::Float(100.0)),
        (
            "internal_solid_infill_speed".to_string(),
            ConfigValue::Float(100.0),
        ),
        ("bridge_speed".to_string(), ConfigValue::Float(25.0)),
        (
            "internal_bridge_speed".to_string(),
            ConfigValue::FloatOrPercent {
                value: 37.5,
                is_percent: false,
            },
        ),
        ("support_speed".to_string(), ConfigValue::Float(80.0)),
        (
            "support_interface_speed".to_string(),
            ConfigValue::Float(80.0),
        ),
        ("gap_infill_speed".to_string(), ConfigValue::Float(30.0)),
        ("ironing_speed".to_string(), ConfigValue::Float(20.0)),
        (
            "filament_ironing_speed".to_string(),
            ConfigValue::Float(0.0),
        ),
        ("skirt_speed".to_string(), ConfigValue::Float(50.0)),
        (
            "wipe_tower_max_purge_speed".to_string(),
            ConfigValue::Float(90.0),
        ),
        ("prime_tower_speed".to_string(), ConfigValue::Float(90.0)),
        ("travel_speed".to_string(), ConfigValue::Float(120.0)),
        ("wipe_speed".to_string(), ConfigValue::Float(96.0)),
    ])
}

fn config(pairs: &[(&str, ConfigValue)]) -> ConfigView {
    let mut fields = base_fields();
    for (key, value) in pairs {
        fields.insert((*key).to_string(), value.clone());
    }
    ConfigView::from_map(fields)
}

fn module(pairs: &[(&str, ConfigValue)]) -> (PartCooling, ConfigView) {
    let cfg = config(pairs);
    let module = PartCooling::from_config(&cfg).expect("config must be valid");
    (module, cfg)
}

fn pt(x: f32, y: f32, z: f32) -> Point3WithWidth {
    Point3WithWidth {
        x,
        y,
        z,
        width: 0.4,
        ..Default::default()
    }
}

fn entity(id: u64, role: ExtrusionRole, points: Vec<Point3WithWidth>) -> PrintEntity {
    PrintEntity {
        entity_id: id,
        path: ExtrusionPath3D {
            points,
            ..extrusion_path3d_base(role.clone())
        },
        ..print_entity_base(role)
    }
}

fn layer(index: u32, z: f32, entities: Vec<PrintEntity>) -> LayerCollectionIR {
    LayerCollectionIR {
        global_layer_index: index,
        z,
        ordered_entities: entities,
        ..Default::default()
    }
}

fn layer_breakdown(module: &PartCooling, ir: LayerCollectionIR) -> (Vec<LayerTimeSegment>, f32) {
    let view = LayerCollectionView::new(ir);
    let units = module.layer_time_breakdown(&view);
    let total = units.iter().map(|unit| unit.time).sum();
    (units, total)
}

fn assert_close(actual: f32, expected: f32, context: &str) {
    let tolerance = 1e-5 * expected.abs().max(1.0);
    assert!(
        (actual - expected).abs() <= tolerance,
        "{context}: expected {expected}, got {actual}"
    );
}

fn run(
    cfg: &ConfigView,
    layers: &[LayerCollectionView],
) -> (PartCooling, FinalizationOutputBuilder) {
    let module = PartCooling::from_config(cfg).expect("config must be valid");
    let mut output = FinalizationOutputBuilder::new();
    module
        .run_finalization(layers, &mut output, cfg)
        .expect("run_finalization must succeed");
    (module, output)
}

struct FinalizationSnapshot {
    modify_ops: usize,
    annotations: Vec<(u32, LayerAnnotation)>,
}

fn run_and_apply(
    cfg: &ConfigView,
    ir_layers: &[LayerCollectionIR],
) -> (FinalizationSnapshot, Vec<LayerCollectionIR>) {
    let views: Vec<LayerCollectionView> = ir_layers
        .iter()
        .cloned()
        .map(LayerCollectionView::new)
        .collect();
    let (_, output) = run(cfg, &views);
    let snapshot = FinalizationSnapshot {
        modify_ops: point_speed_mutations(&output),
        annotations: output.annotations().to_vec(),
    };
    let mut applied = ir_layers.to_vec();
    output
        .apply_to(&mut applied)
        .expect("apply_to must succeed");
    (snapshot, applied)
}

fn profile_for(
    layers: &[LayerCollectionIR],
    layer_index: usize,
    entity_id: u64,
) -> Option<Vec<f32>> {
    layers[layer_index]
        .speed_profiles
        .iter()
        .find(|profile| profile.entity_id == entity_id)
        .map(|profile| profile.factors.clone())
}

fn assert_factors_close(actual: &[f32], expected: &[f32], context: &str) {
    assert_eq!(
        actual.len(),
        expected.len(),
        "{context}: factor vector length"
    );
    for (index, (got, want)) in actual.iter().zip(expected).enumerate() {
        let tolerance = 1e-5 * want.abs().max(1.0);
        assert!(
            (got - want).abs() <= tolerance,
            "{context}: factor[{index}] expected {want}, got {got}"
        );
    }
}

/// Asserts every recorded mutation is `SetPointSpeedFactors` and returns how
/// many `ModifyEntity` ops were recorded.
fn point_speed_mutations(output: &FinalizationOutputBuilder) -> usize {
    let mut count = 0;
    for op in output.merge_ops() {
        if let MergeOp::ModifyEntity { mutation, .. } = op {
            assert!(
                matches!(mutation, EntityMutation::SetPointSpeedFactors(_)),
                "only SetPointSpeedFactors mutations are allowed: {mutation:?}"
            );
            count += 1;
        }
    }
    count
}

fn raws_for_layer(annotations: &[(u32, LayerAnnotation)], layer: u32) -> Vec<String> {
    annotations
        .iter()
        .filter(|(index, _)| *index == layer)
        .filter_map(|(_, annotation)| match &annotation.kind {
            LayerAnnotationKind::Raw(text) => Some(text.clone()),
            LayerAnnotationKind::Comment(_) => None,
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Step 2: canonical line-time model
// ---------------------------------------------------------------------------

/// AC-7: pre-first-extrusion rule (`CoolingBuffer.cpp::parse_layer_gcode`
/// `layer_had_extrusion`).
#[test]
fn pre_first_extrusion_time_is_zero() {
    let (module, _) = module(&[("inner_wall_speed", ConfigValue::Float(60.0))]);

    // Fixture A: point 0 at the origin vs translated 100 mm along X.
    let points_a = vec![pt(0.0, 0.0, 0.0), pt(50.0, 0.0, 0.0), pt(50.0, 10.0, 0.0)];
    let points_b = vec![
        pt(100.0, 0.0, 0.0),
        pt(150.0, 0.0, 0.0),
        pt(150.0, 10.0, 0.0),
    ];
    let (units_a, total_a) = layer_breakdown(
        &module,
        layer(0, 0.0, vec![entity(1, ExtrusionRole::InnerWall, points_a)]),
    );
    let (units_b, total_b) = layer_breakdown(
        &module,
        layer(0, 0.0, vec![entity(1, ExtrusionRole::InnerWall, points_b)]),
    );
    // 50 mm + 10 mm at 60 mm/s = 1 s; both entry moves are zeroed.
    assert_close(total_a, 1.0, "origin entry move total");
    assert_close(total_b, 1.0, "translated entry move total");
    assert_close(total_a, total_b, "entry move translation invariance");
    assert_eq!(units_a[0].time, 0.0, "first entry move zeroed");
    assert_eq!(units_b[0].time, 0.0, "translated entry move zeroed");
    assert_eq!(units_a[0].time_max, 0.0);
    assert_eq!(units_b[0].time_max, 0.0);
    assert!(!units_a[0].adjustable);
    assert!(!units_b[0].adjustable);

    // Fixture B: two entities with no travel/retract records; the second is
    // translated 100 mm along the vector from the first entity's last point to
    // the second entity's point 0 ((50,0,0) -> (70,0,0) = +20 mm in X).
    let first = entity(
        1,
        ExtrusionRole::InnerWall,
        vec![pt(0.0, 0.0, 0.0), pt(50.0, 0.0, 0.0)],
    );
    let second_old = entity(
        2,
        ExtrusionRole::InnerWall,
        vec![pt(70.0, 0.0, 0.0), pt(90.0, 0.0, 0.0)],
    );
    let second_new = entity(
        2,
        ExtrusionRole::InnerWall,
        vec![pt(170.0, 0.0, 0.0), pt(190.0, 0.0, 0.0)],
    );
    let (_, old_total) = layer_breakdown(&module, layer(0, 0.0, vec![first.clone(), second_old]));
    let (_, new_total) = layer_breakdown(&module, layer(0, 0.0, vec![first, second_new]));
    // Old: 50/60 extrusion + 20/60 entry + 20/60 extrusion = 1.5 s.
    assert_close(old_total, 1.5, "fixture B old total");
    // New entry move is 120 mm: +100/60 s at base(role) * factor[0] = 60 * 1.
    assert_close(
        new_total,
        1.5 + 100.0 / 60.0,
        "fixture B translated entry total",
    );

    // Same solver output for fixture A: 1 s total, target 5.005, stretch
    // 4.005, min speed 10. nomin = 50 + 10 = 60, denom = 4.005 + 1 = 5.005,
    // new_feedrate = 60 / 5.005, factor = (60 / 5.005) / 60 = 1 / 5.005.
    let cfg = config(&[("inner_wall_speed", ConfigValue::Float(60.0))]);
    let ir_a = layer(
        0,
        0.0,
        vec![entity(
            1,
            ExtrusionRole::InnerWall,
            vec![pt(0.0, 0.0, 0.0), pt(50.0, 0.0, 0.0), pt(50.0, 10.0, 0.0)],
        )],
    );
    let ir_b = layer(
        0,
        0.0,
        vec![entity(
            1,
            ExtrusionRole::InnerWall,
            vec![
                pt(100.0, 0.0, 0.0),
                pt(150.0, 0.0, 0.0),
                pt(150.0, 10.0, 0.0),
            ],
        )],
    );
    let (_, applied_a) = run_and_apply(&cfg, &[ir_a]);
    let (_, applied_b) = run_and_apply(&cfg, &[ir_b]);
    let profile_a = profile_for(&applied_a, 0, 1).expect("origin layer slowed");
    let profile_b = profile_for(&applied_b, 0, 1).expect("translated layer slowed");
    assert_factors_close(
        &profile_a,
        &[1.0, 1.0 / 5.005, 1.0 / 5.005],
        "origin layer profile",
    );
    assert_factors_close(&profile_a, &profile_b, "entry-move translation invariance");

    // Fixture B translated: total 19/6 s, stretch 5.005 - 19/6 = 1.8383333,
    // nomin = (5/6)*60 + (1/3)*60 = 70, denom = 1.8383333 + 5/6 + 1/3 = 3.005,
    // new_feedrate = 70 / 3.005, factor = (70 / 3.005) / 60.
    let first = entity(
        1,
        ExtrusionRole::InnerWall,
        vec![pt(0.0, 0.0, 0.0), pt(50.0, 0.0, 0.0)],
    );
    let second_new = entity(
        2,
        ExtrusionRole::InnerWall,
        vec![pt(170.0, 0.0, 0.0), pt(190.0, 0.0, 0.0)],
    );
    let (_, applied_new) = run_and_apply(&cfg, &[layer(0, 0.0, vec![first, second_new])]);
    let expected_factor = (70.0 / 3.005) / 60.0;
    assert_factors_close(
        &profile_for(&applied_new, 0, 1).expect("fixture B entity 1 slowed"),
        &[1.0, expected_factor],
        "fixture B entity 1",
    );
    assert_factors_close(
        &profile_for(&applied_new, 0, 2).expect("fixture B entity 2 slowed"),
        &[1.0, expected_factor],
        "fixture B entity 2",
    );
}

/// AC-8: non-adjustable moves count time and are never slowed
/// (`CoolingBuffer.cpp::parse_layer_gcode` travels, retracts, hops, wipes).
#[test]
fn travel_retract_zhop_wipe_counted() {
    let (module, _) = module(&[
        ("inner_wall_speed", ConfigValue::Float(50.0)),
        ("wipe_speed", ConfigValue::Float(96.0)),
        ("travel_speed", ConfigValue::Float(120.0)),
    ]);
    let base_entity = entity(
        1,
        ExtrusionRole::InnerWall,
        vec![pt(0.0, 0.0, 0.0), pt(50.0, 0.0, 0.0)],
    );
    let wipe_entity = entity(
        2,
        ExtrusionRole::Custom("Wipe".to_string()),
        vec![pt(170.0, 0.0, 0.0), pt(218.0, 0.0, 0.0)],
    );

    let mut full = layer(0, 0.0, vec![base_entity.clone(), wipe_entity]);
    // exhaustive: TravelRetract is the watched fixture type; every field is pinned.
    full.retracts = vec![
        // exhaustive: TravelRetract fields are the fixture
        TravelRetract {
            after_entity_index: 0,
            length: 0.8,
            speed: 30.0,
            is_unretract: false,
            mode: RetractMode::Gcode,
        },
        // exhaustive: TravelRetract fields are the fixture
        TravelRetract {
            after_entity_index: 0,
            length: 0.8,
            speed: 30.0,
            is_unretract: true,
            mode: RetractMode::Gcode,
        },
    ];
    full.z_hops = vec![ZHop {
        after_entity_index: 0,
        hop_height: 0.4,
    }];
    // exhaustive: TravelMove fields are the fixture
    full.travel_moves = vec![TravelMove {
        entity_id: 1,
        x: Some(170.0),
        y: Some(0.0),
        z: None,
        f: Some(120.0),
    }];

    let (units, total) = layer_breakdown(&module, full);
    // 50/50 extrusion + 2*0.8/30 retract/unretract + 2*0.4/120 z-hop +
    // 120/120 travel + 48/96 wipe segment = 2.56 s.
    let expected = 50.0 / 50.0 + 2.0 * 0.8 / 30.0 + 2.0 * 0.4 / 120.0 + 120.0 / 120.0 + 48.0 / 96.0;
    assert_close(total, expected, "full non-adjustable fixture total");
    assert_close(expected, 2.56, "hand-derived total");
    for unit in &units {
        if unit.entity_index != 0 || unit.point_index == 0 {
            assert!(
                !unit.adjustable && !unit.slowed,
                "non-extruding / entry unit must not be adjustable or slowed: {unit:?}"
            );
        }
    }
    let wipe_segment = units
        .iter()
        .find(|unit| unit.entity_index == 1 && unit.point_index == 1)
        .expect("wipe segment unit");
    assert_close(wipe_segment.time, 48.0 / 96.0, "wipe segment time");
    assert_close(wipe_segment.original_feedrate, 96.0, "wipe feedrate");

    // Negative control: the extrusion-only layer is 1.0 s.
    let (_, base_total) = layer_breakdown(&module, layer(0, 0.0, vec![base_entity.clone()]));
    assert_close(base_total, 1.0, "extrusion-only control");

    // Firmware retract mode costs 0 (canonical parses only G0/G1/G2/G3).
    let mut firmware = layer(0, 0.0, vec![base_entity]);
    // exhaustive: TravelRetract fields are the fixture
    firmware.retracts = vec![
        // exhaustive: TravelRetract fields are the fixture
        TravelRetract {
            after_entity_index: 0,
            length: 0.8,
            speed: 30.0,
            is_unretract: false,
            mode: RetractMode::Firmware,
        },
        // exhaustive: TravelRetract fields are the fixture
        TravelRetract {
            after_entity_index: 0,
            length: 0.8,
            speed: 30.0,
            is_unretract: true,
            mode: RetractMode::Firmware,
        },
    ];
    let (firmware_units, firmware_total) = layer_breakdown(&module, firmware);
    assert_close(firmware_total, 1.0, "firmware retract adds 0");
    assert_eq!(firmware_units.len(), 2, "firmware retract emits no units");
}

/// AC-10: `G4` dwell from raw annotations
/// (`CoolingBuffer.cpp::parse_layer_gcode` `TYPE_G4`).
#[test]
fn g4_dwell_s_counts_p_only_zero() {
    let (module, _) = module(&[("inner_wall_speed", ConfigValue::Float(50.0))]);
    let base_entity = entity(
        1,
        ExtrusionRole::InnerWall,
        vec![pt(0.0, 0.0, 0.0), pt(50.0, 0.0, 0.0)],
    );
    let with_annotation = |raw: Option<&str>| {
        let mut l = layer(0, 0.0, vec![base_entity.clone()]);
        if let Some(text) = raw {
            l.annotations = vec![LayerAnnotation {
                after_entity_index: 0,
                kind: LayerAnnotationKind::Raw(text.to_string()),
            }];
        }
        l
    };

    let (_, base_total) = layer_breakdown(&module, with_annotation(None));
    assert_close(base_total, 1.0, "dwell negative control");

    let (units_s, total_s) = layer_breakdown(&module, with_annotation(Some("G4 S2")));
    assert_close(total_s, 3.0, "G4 S2 adds 2 s");
    assert!(
        units_s
            .iter()
            .any(|unit| (unit.time - 2.0).abs() <= 1e-6 && !unit.adjustable),
        "G4 S2 dwell unit present and non-adjustable: {units_s:?}"
    );

    let (_, total_p) = layer_breakdown(&module, with_annotation(Some("G4 P2000")));
    assert_close(total_p, 1.0, "G4 P2000 adds 0 (canonical npos arm)");
}

// ---------------------------------------------------------------------------
// Step 3: slowdown solver and composed mutations
// ---------------------------------------------------------------------------

/// AC-1: proportional arm (`slow_down_min_speed = 0`).
/// Oracle: `CoolingBuffer.cpp::extruder_range_slow_down_non_proportional`
/// (zero-min-speed arm) + `slow_down_proportional`.
#[test]
fn proportional_arm_min_speed_zero() {
    let cfg = config(&[
        ("inner_wall_speed", ConfigValue::Float(50.0)),
        ("slow_down_min_speed", ConfigValue::Float(0.0)),
    ]);
    let ir = layer(
        0,
        0.0,
        vec![entity(
            1,
            ExtrusionRole::InnerWall,
            vec![pt(0.0, 0.0, 0.0), pt(100.0, 0.0, 0.0)],
        )],
    );
    let (snapshot, applied) = run_and_apply(&cfg, &[ir]);
    assert_eq!(snapshot.modify_ops, 1);
    // 100 mm at 50 mm/s = 2 s; target = 5 * 1.001 = 5.005; stretch = 3.005.
    // rate = (2 + 3.005) / 2; time = 2 * rate = 5.005;
    // factor = feedrate / base = (100 / 5.005) / 50 = 2 / 5.005.
    let expected_factor = 2.0 / 5.005;
    let factors = profile_for(&applied, 0, 1).expect("slowed entity profile");
    assert_factors_close(
        &factors,
        &[1.0, expected_factor],
        "proportional arm factors",
    );
    let stretched_total = 100.0 / (50.0 * factors[1]);
    assert_close(stretched_total, 5.005, "proportional arm total");
}

/// AC-2: non-proportional solver over two feedrates.
/// Oracle: `CoolingBuffer.cpp::extruder_range_slow_down_non_proportional` +
/// `new_feedrate_to_reach_time_stretch`.
#[test]
fn non_proportional_solver_two_feedrates() {
    let cfg = config(&[
        ("top_surface_speed", ConfigValue::Float(100.0)),
        ("inner_wall_speed", ConfigValue::Float(50.0)),
        ("slow_down_min_speed", ConfigValue::Float(10.0)),
    ]);
    let ir = layer(
        0,
        0.0,
        vec![
            entity(
                1,
                ExtrusionRole::TopSolidInfill,
                vec![pt(0.0, 0.0, 0.0), pt(100.0, 0.0, 0.0)],
            ),
            entity(
                2,
                ExtrusionRole::InnerWall,
                vec![pt(100.0, 0.0, 0.0), pt(150.0, 0.0, 0.0)],
            ),
        ],
    );
    let (snapshot, applied) = run_and_apply(&cfg, &[ir]);
    assert_eq!(snapshot.modify_ops, 2);

    // Unit A: 100 mm at 100 mm/s (time 1 s). Unit B: 50 mm at 50 mm/s (time
    // 1 s). Total 2 s, target 5.005, stretch 3.005, min speed 10.
    // Step 1: band 100 mm/s (A) next=50; stretch_max(A to 50) = 1*(100/50-1)
    // = 1 < 3.005 -> A slows to 50 mm/s (time 2 s); stretch = 2.005.
    // Step 2: band 50 mm/s (A+B) next=0, limit=max(0,10)=10;
    // stretch_max = 2*(50/10-1) + 1*(50/10-1) = 8 + 4 = 12 >= 2.005.
    // new_feedrate_to_reach_time_stretch: nomin = 2*50 + 1*50 = 150,
    // denom = 2.005 + 2 + 1 = 5.005 -> 150 / 5.005 mm/s for both units.
    let new_feedrate = 150.0 / 5.005;
    assert_factors_close(
        &profile_for(&applied, 0, 1).expect("A slowed profile"),
        &[1.0, new_feedrate / 100.0],
        "unit A factors",
    );
    assert_factors_close(
        &profile_for(&applied, 0, 2).expect("B slowed profile"),
        &[1.0, new_feedrate / 50.0],
        "unit B factors",
    );
}

/// AC-3: `slow_down_min_speed` floor reached, already-slow unit untouched.
/// Oracle: `CoolingBuffer.cpp::slowdown_to_minimum_feedrate`;
/// `CoolingLine::adjustable()` is `time < time_max`.
#[test]
fn min_speed_floor_and_slow_units_untouched() {
    let cfg = config(&[
        ("inner_wall_speed", ConfigValue::Float(30.0)),
        ("outer_wall_speed", ConfigValue::Float(8.0)),
        ("slow_down_min_speed", ConfigValue::Float(20.0)),
        ("slow_down_layer_time", ConfigValue::Float(100.0)),
    ]);
    let ir = layer(
        0,
        0.0,
        vec![
            entity(
                1,
                ExtrusionRole::InnerWall,
                vec![pt(0.0, 0.0, 0.0), pt(60.0, 0.0, 0.0)],
            ),
            entity(
                2,
                ExtrusionRole::OuterWall,
                vec![pt(60.0, 0.0, 0.0), pt(76.0, 0.0, 0.0)],
            ),
        ],
    );

    // Entity A: 60 mm at 30 mm/s = 2 s, time_max = max(2, 60/20=3) = 3 s.
    // Entity B: 16 mm at 8 mm/s = 2 s, time_max = max(2, 16/20=0.8) = 2 s =
    // time -> non-adjustable.
    let (module, _) = module(&[
        ("inner_wall_speed", ConfigValue::Float(30.0)),
        ("outer_wall_speed", ConfigValue::Float(8.0)),
        ("slow_down_min_speed", ConfigValue::Float(20.0)),
        ("slow_down_layer_time", ConfigValue::Float(100.0)),
    ]);
    let units = module.layer_time_breakdown(&LayerCollectionView::new(ir.clone()));
    let b_segment = units
        .iter()
        .find(|unit| unit.entity_index == 1 && unit.point_index == 1)
        .expect("entity B segment");
    assert!(!b_segment.adjustable, "8 mm/s unit has time == time_max");
    assert_close(b_segment.time, 2.0, "entity B time");

    let (snapshot, applied) = run_and_apply(&cfg, &[ir]);
    assert_eq!(snapshot.modify_ops, 1);
    // Entity A slowed to exactly 20 mm/s: factor = 20 / 30.
    assert_factors_close(
        &profile_for(&applied, 0, 1).expect("A slowed profile"),
        &[1.0, 20.0 / 30.0],
        "floor-reached factors",
    );
    // Entity B keeps its scalar factor (no profile row).
    assert_eq!(
        profile_for(&applied, 0, 2),
        None,
        "already-slow unit must not be mutated"
    );
    assert_eq!(
        applied[0].ordered_entities[1].path.speed_factor, 1.0,
        "scalar factor unchanged"
    );
}

/// AC-4: `slow_down_layer_time = 8` at the `× 1.001` boundary.
/// Oracle: `CoolingBuffer.cpp::calculate_layer_slowdown` strict `total > target`.
#[test]
fn target_boundary_times_1_001() {
    let cfg = config(&[
        ("inner_wall_speed", ConfigValue::Float(50.0)),
        ("slow_down_layer_time", ConfigValue::Float(8.0)),
    ]);
    // 400 mm at 50 mm/s = 8.000 s; 400.5 mm = 8.010 s.
    let layers = vec![
        layer(
            0,
            0.0,
            vec![entity(
                1,
                ExtrusionRole::InnerWall,
                vec![pt(0.0, 0.0, 0.0), pt(400.0, 0.0, 0.0)],
            )],
        ),
        layer(
            1,
            0.0,
            vec![entity(
                2,
                ExtrusionRole::InnerWall,
                vec![pt(0.0, 0.0, 0.0), pt(400.5, 0.0, 0.0)],
            )],
        ),
    ];
    let (snapshot, applied) = run_and_apply(&cfg, &layers);
    assert_eq!(snapshot.modify_ops, 1, "only the 8.000 s layer");
    // Target = 8 * 1.001 = 8.008. 8.000 <= 8.008 -> slowed:
    // stretch = 0.008; limit = 10; stretch_max = 8*(50/10-1) = 32 >= 0.008;
    // nomin = 8*50 = 400, denom = 0.008 + 8 = 8.008 -> new = 400 / 8.008,
    // factor = (400 / 8.008) / 50 = 8 / 8.008 = 1 / 1.001.
    assert_factors_close(
        &profile_for(&applied, 0, 1).expect("8.000 s layer slowed"),
        &[1.0, (400.0 / 8.008) / 50.0],
        "boundary slowed factors",
    );
    assert_eq!(
        profile_for(&applied, 1, 2),
        None,
        "8.010 s > 8.008 s must not be mutated"
    );
}

/// AC-5: `dont_slow_down_outer_wall = true` excludes OuterWall; control
/// slows both. Oracle: `CoolingBuffer.cpp::parse_layer_gcode`
/// (`adjust_external` / `TYPE_EXTERNAL_PERIMETER`).
#[test]
fn outer_wall_exclusion_and_control() {
    let make_layers = || {
        vec![layer(
            0,
            0.0,
            vec![
                entity(
                    1,
                    ExtrusionRole::OuterWall,
                    vec![pt(0.0, 0.0, 0.0), pt(60.0, 0.0, 0.0)],
                ),
                entity(
                    2,
                    ExtrusionRole::InnerWall,
                    vec![pt(60.0, 0.0, 0.0), pt(180.0, 0.0, 0.0)],
                ),
            ],
        )]
    };

    // Exclusion on: OuterWall 60 mm at 60 mm/s = 1 s non-adjustable;
    // InnerWall 120 mm at 60 mm/s = 2 s, time_max = 120/10 = 12 s.
    // total 3, target 5.005, stretch 2.005; min 10.
    // limit = 10; stretch_max = 2*(60/10-1) = 10 >= 2.005;
    // nomin = 2*60 = 120, denom = 2.005 + 2 = 4.005 -> new = 120 / 4.005,
    // InnerWall factor = (120 / 4.005) / 60 = 2 / 4.005.
    let cfg_excluded = config(&[("dont_slow_down_outer_wall", ConfigValue::Bool(true))]);
    let (snapshot_excluded, applied_excluded) = run_and_apply(&cfg_excluded, &make_layers());
    assert_eq!(snapshot_excluded.modify_ops, 1);
    assert_eq!(
        profile_for(&applied_excluded, 0, 1),
        None,
        "OuterWall factors must stay unchanged"
    );
    assert_factors_close(
        &profile_for(&applied_excluded, 0, 2).expect("InnerWall absorbs stretch"),
        &[1.0, 2.0 / 4.005],
        "excluded outer wall factors",
    );

    // Control (flag false): both adjustable, total 3 s, stretch 2.005.
    // Both feedrates 60; limit = 10; stretch_max = 1*5 + 2*5 = 15 >= 2.005;
    // nomin = 1*60 + 2*60 = 180, denom = 2.005 + 1 + 2 = 5.005;
    // new = 180 / 5.005; factor = (180 / 5.005) / 60 = 3 / 5.005 for both.
    let cfg_control = config(&[("dont_slow_down_outer_wall", ConfigValue::Bool(false))]);
    let (snapshot_control, applied_control) = run_and_apply(&cfg_control, &make_layers());
    assert_eq!(snapshot_control.modify_ops, 2);
    assert_factors_close(
        &profile_for(&applied_control, 0, 1).expect("OuterWall slowed in control"),
        &[1.0, 3.0 / 5.005],
        "control outer wall factors",
    );
    assert_factors_close(
        &profile_for(&applied_control, 0, 2).expect("InnerWall slowed in control"),
        &[1.0, 3.0 / 5.005],
        "control inner wall factors",
    );
}

/// AC-6: `slow_down_for_layer_cooling = false` skips the solver and mutates
/// nothing; the fan sees the unstretched time.
/// Oracle: `CoolingBuffer.cpp::calculate_layer_slowdown`
/// (`cooling_slow_down_enabled`).
#[test]
fn slowdown_disabled_no_mutation() {
    let cfg = config(&[
        ("inner_wall_speed", ConfigValue::Float(50.0)),
        ("slow_down_for_layer_cooling", ConfigValue::Bool(false)),
        ("fan_max_speed", ConfigValue::Percent(100.0)),
    ]);
    let ir = layer(
        1,
        0.2,
        vec![entity(
            1,
            ExtrusionRole::InnerWall,
            vec![pt(0.0, 0.0, 0.0), pt(100.0, 0.0, 0.0)],
        )],
    );
    let (snapshot, applied) = run_and_apply(&cfg, &[ir]);
    assert_eq!(snapshot.modify_ops, 0);
    assert!(
        applied[0].speed_profiles.is_empty(),
        "no SetPointSpeedFactors when slowdown is disabled"
    );
    // 2 s < slow_down_layer_time (5 s) -> fan_max_speed 100% -> S255.
    let raws = raws_for_layer(&snapshot.annotations, 1);
    assert!(
        raws.contains(&"M106 S255".to_string()),
        "fan sees 2 s (S255): {raws:?}"
    );
}

/// AC-9: travel changes the decision.
/// Oracle: `CoolingBuffer.cpp::parse_layer_gcode` + `calculate_layer_slowdown`.
#[test]
fn travel_heavy_layer_not_slowed() {
    let cfg = config(&[
        ("inner_wall_speed", ConfigValue::Float(50.0)),
        ("travel_speed", ConfigValue::Float(120.0)),
    ]);
    let base_entity = || {
        entity(
            1,
            ExtrusionRole::InnerWall,
            vec![pt(0.0, 0.0, 0.0), pt(100.0, 0.0, 0.0)],
        )
    };

    // 2 s extrusion + 120 mm travel at 120 mm/s = 1 s ... use 480 mm for 4 s.
    let mut heavy = layer(0, 0.0, vec![base_entity()]);
    // exhaustive: TravelMove fields are the fixture
    heavy.travel_moves = vec![TravelMove {
        entity_id: 1,
        x: Some(580.0),
        y: Some(0.0),
        z: None,
        f: Some(120.0),
    }];
    let (snapshot_heavy, applied_heavy) = run_and_apply(&cfg, &[heavy]);
    assert_eq!(snapshot_heavy.modify_ops, 0);
    assert!(
        applied_heavy[0].speed_profiles.is_empty(),
        "2 s + 4 s travel = 6 s > 5.005 s: must not be slowed"
    );

    // Negative control: same layer without the travel is 2 s -> slowed.
    // Default slow_down_min_speed 10: nomin = 2*50 = 100, denom = 3.005 + 2
    // = 5.005 -> new = 100 / 5.005; factor = (100 / 5.005) / 50 = 2 / 5.005.
    let (snapshot_control, applied_control) =
        run_and_apply(&cfg, &[layer(0, 0.0, vec![base_entity()])]);
    assert_eq!(snapshot_control.modify_ops, 1);
    assert_factors_close(
        &profile_for(&applied_control, 0, 1).expect("control slowed"),
        &[1.0, 2.0 / 5.005],
        "travel negative control factors",
    );
}

/// AC-11: composition with an existing per-point profile and a scalar entity.
/// Oracle: `CoolingBuffer.cpp::extruder_range_slow_down_non_proportional` +
/// `slow_down_to_feedrate` (only units above the limit are touched).
#[test]
fn composes_with_existing_profile_and_scalar() {
    let cfg = config(&[]);

    // OuterWall base speed 60 mm/s. Profile [1, 1, 0.5, 0.5]:
    //   index 0 entry move (factor 1.0), index 1 at 60 mm/s (factor 1.0),
    //   indices 2 and 3 at 30 mm/s (factor 0.5).
    // Points: 180 mm + 15 mm + 15 mm -> times 3 s + 0.5 s + 0.5 s = 4 s.
    // Target 5.005, stretch 1.005, min 10.
    // Sorted: index 1 (60 mm/s) first, then indices 2,3 (30 mm/s).
    // Band 60: next = 30, limit = max(30, 10) = 30.
    // stretch_max = 3 * (60/30 - 1) = 3 >= 1.005 -> done:
    // nomin = 3 * 60 = 180, denom = 1.005 + 3 = 4.005 -> new = 180 / 4.005.
    // slow_down_to_feedrate(180/4.005) touches only index 1 (60 > new);
    // indices 2 and 3 at 30 mm/s stay unslowed and keep their stored 0.5.
    let mut profile_layer = layer(
        0,
        0.0,
        vec![entity(
            1,
            ExtrusionRole::OuterWall,
            vec![
                pt(0.0, 0.0, 0.0),
                pt(180.0, 0.0, 0.0),
                pt(195.0, 0.0, 0.0),
                pt(210.0, 0.0, 0.0),
            ],
        )],
    );
    profile_layer.speed_profiles = vec![EntitySpeedProfile {
        entity_id: 1,
        factors: vec![1.0, 1.0, 0.5, 0.5],
    }];
    let (snapshot_profile, applied_profile) = run_and_apply(&cfg, &[profile_layer]);
    assert_eq!(snapshot_profile.modify_ops, 1);
    let expected_profile = [1.0, (180.0 / 4.005) / 60.0, 0.5, 0.5];
    assert_factors_close(
        &profile_for(&applied_profile, 0, 1).expect("profile entity slowed"),
        &expected_profile,
        "composed profile factors",
    );
    assert_eq!(
        applied_profile[0].speed_profiles.len(),
        1,
        "the stored profile row is replaced, not duplicated"
    );

    // Scalar-only entity: OuterWall factor 0.8 -> 48 mm/s; two 24 mm segments
    // (0.5 s each, total 1 s). target 5.005, min 10;
    // time_max = 24/10 = 2.4 s, max_time = 4.8 <= 5.005 -> slow to minimum:
    // feedrate = 24 / 2.4 = 10 mm/s; factor = 10 / 60 = 1/6.
    // Index 0 (entry move) keeps the scalar 0.8.
    let scalar_entity = PrintEntity {
        entity_id: 2,
        path: ExtrusionPath3D {
            points: vec![pt(0.0, 0.0, 0.0), pt(24.0, 0.0, 0.0), pt(48.0, 0.0, 0.0)],
            speed_factor: 0.8,
            ..extrusion_path3d_base(ExtrusionRole::OuterWall)
        },
        ..print_entity_base(ExtrusionRole::OuterWall)
    };
    let scalar_layer = layer(0, 0.0, vec![scalar_entity]);
    let (snapshot_scalar, applied_scalar) = run_and_apply(&cfg, &[scalar_layer]);
    assert_eq!(snapshot_scalar.modify_ops, 1);
    assert_factors_close(
        &profile_for(&applied_scalar, 0, 2).expect("scalar entity slowed"),
        &[0.8, 10.0 / 60.0, 10.0 / 60.0],
        "scalar entity composed factors",
    );
    assert_eq!(
        applied_scalar[0].ordered_entities[0].path.speed_factor, 0.8,
        "scalar factor is preserved; the mutation is a point profile"
    );
}

/// AC-N1: no mutation when the target is already met; the fan sees the full
/// 6 s. Oracle: `CoolingBuffer.cpp::calculate_layer_slowdown` skip test.
#[test]
fn no_mutation_when_target_met() {
    let cfg = config(&[
        ("inner_wall_speed", ConfigValue::Float(50.0)),
        ("close_fan_the_first_x_layers", ConfigValue::Int(0)),
        ("fan_max_speed", ConfigValue::Percent(100.0)),
        ("fan_min_speed", ConfigValue::Percent(20.0)),
        ("enable_overhang_bridge_fan", ConfigValue::Bool(false)),
    ]);
    let ir = layer(
        0,
        0.0,
        vec![entity(
            1,
            ExtrusionRole::InnerWall,
            vec![pt(0.0, 0.0, 0.0), pt(300.0, 0.0, 0.0)],
        )],
    );
    let (snapshot, applied) = run_and_apply(&cfg, &[ir]);
    assert_eq!(snapshot.modify_ops, 0);
    assert!(applied[0].speed_profiles.is_empty());
    // Fan sees 6 s: t = (6 - 5) / (60 - 5) = 1/55;
    // percent = floor(t*20 + (1-t)*100) = floor(5420/55) = 98;
    // S = trunc(255.5 * 98 / 100) = 250.
    let raws = raws_for_layer(&snapshot.annotations, 0);
    assert!(
        raws.contains(&"M106 S250".to_string()),
        "fan must see 6 s (98% -> S250): {raws:?}"
    );
}

/// AC-12: the fan curve consumes the post-slowdown layer time.
/// Oracle: `CoolingBuffer.cpp::process_layer` passes `elapsed_time_total0`
/// into `apply_layer_cooldown`.
#[test]
fn fan_uses_post_slowdown_time() {
    let cfg = config(&[
        ("inner_wall_speed", ConfigValue::Float(50.0)),
        ("close_fan_the_first_x_layers", ConfigValue::Int(0)),
        ("fan_max_speed", ConfigValue::Percent(100.0)),
        ("fan_min_speed", ConfigValue::Percent(20.0)),
        ("enable_overhang_bridge_fan", ConfigValue::Bool(false)),
        ("slow_down_layer_time", ConfigValue::Float(5.0)),
        ("fan_cooling_layer_time", ConfigValue::Float(60.0)),
    ]);
    // 100 mm at 50 mm/s = 2 s, stretched to 5.005 s (factor 2 / 5.005).
    let ir = layer(
        0,
        0.0,
        vec![entity(
            1,
            ExtrusionRole::InnerWall,
            vec![pt(0.0, 0.0, 0.0), pt(100.0, 0.0, 0.0)],
        )],
    );
    let (snapshot, applied) = run_and_apply(&cfg, &[ir]);
    assert_factors_close(
        &profile_for(&applied, 0, 1).expect("slowed profile"),
        &[1.0, 2.0 / 5.005],
        "pre-fan slowdown factors",
    );
    // t = (5.005 - 5) / (60 - 5) = 0.005 / 55;
    // percent = floor(t*20 + (1-t)*100) = floor(99.9927) = 99;
    // S = trunc(255.5 * 99 / 100) = 252 (not S255).
    let raws = raws_for_layer(&snapshot.annotations, 0);
    assert!(
        raws.contains(&"M106 S252".to_string()),
        "fan must interpolate on the stretched 5.005 s: {raws:?}"
    );
    assert!(
        !raws.contains(&"M106 S255".to_string()),
        "fan must not see the unstretched 2 s (S255): {raws:?}"
    );
}

/// AC-N2: wrong key types are rejected fail-closed.
///
/// Deviation from the packet text: `ConfigView::require_bool` accepts the
/// canonical CLI bool spellings (`cli_bool_spelling`: `"yes"` is `true`) and
/// `require_float` accepts numeric strings (`"10"` is `10.0`), so the
/// non-coercible type strings are the rejected cases (see `packet.spec.md`
/// `## Deviations`).
#[test]
fn rejects_wrong_key_types() {
    let mut fields = base_fields();
    fields.insert(
        "dont_slow_down_outer_wall".to_string(),
        ConfigValue::String("maybe".to_string()),
    );
    let err = match PartCooling::from_config(&ConfigView::from_map(fields)) {
        Ok(_) => panic!("non-bool dont_slow_down_outer_wall must be rejected"),
        Err(error) => error,
    };
    assert!(
        err.message.contains("dont_slow_down_outer_wall"),
        "error names the key: {err:?}"
    );

    let mut fields = base_fields();
    fields.insert(
        "slow_down_min_speed".to_string(),
        ConfigValue::String("fast".to_string()),
    );
    let err = match PartCooling::from_config(&ConfigView::from_map(fields)) {
        Ok(_) => panic!("non-numeric slow_down_min_speed must be rejected"),
        Err(error) => error,
    };
    assert!(
        err.message.contains("slow_down_min_speed"),
        "error names the key: {err:?}"
    );

    // An integer for a bool key is also a genuine type mismatch.
    let mut fields = base_fields();
    fields.insert("dont_slow_down_outer_wall".to_string(), ConfigValue::Int(1));
    let err = match PartCooling::from_config(&ConfigView::from_map(fields)) {
        Ok(_) => panic!("Int dont_slow_down_outer_wall must be rejected"),
        Err(error) => error,
    };
    assert!(
        err.message.contains("dont_slow_down_outer_wall"),
        "error names the key: {err:?}"
    );
}

/// Canonical wire spellings accepted by `ConfigView::require_*` (ticket 131,
/// `cli_bool_spelling`) reach the new keys unchanged.
#[test]
fn accepts_canonical_wire_spellings_for_new_keys() {
    let mut fields = base_fields();
    fields.insert(
        "dont_slow_down_outer_wall".to_string(),
        ConfigValue::String("yes".to_string()),
    );
    fields.insert(
        "slow_down_min_speed".to_string(),
        ConfigValue::String("10".to_string()),
    );
    assert!(
        PartCooling::from_config(&ConfigView::from_map(fields)).is_ok(),
        "canonical CLI spellings must be accepted"
    );
}
