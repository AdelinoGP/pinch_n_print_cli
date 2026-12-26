//! Behavioral tests for the part-cooling `FinalizationModule`.
//!
//! Drives `run_finalization` against a real `FinalizationOutputBuilder` and
//! inspects the recorded fan-command annotations. Host G-code *rendering* of
//! these annotations is covered by slicer-runtime's emitter tests; here we test
//! the module's decision logic: first-layers disable, overhang bump, trailing
//! fan-off, the canonical base/ceiling/interpolation/ramp bands, and the
//! `fan_max_speed == 0` short-circuit.

#![allow(missing_docs)]

use part_cooling::PartCooling;
use slicer_ir::{
    ConfigValue, ConfigView, ExtrusionPath3D, ExtrusionRole, LayerAnnotationKind,
    LayerCollectionIR, Point3WithWidth, PrintEntity, RegionKey, SemVer,
};
use slicer_sdk::test_support::fixtures::extrusion_path3d_base;
use slicer_sdk::test_support::fixtures::print_entity_base;
use slicer_sdk::traits::{FinalizationModule, FinalizationOutputBuilder, LayerCollectionView};

// ---------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------

fn entity(role: ExtrusionRole) -> PrintEntity {
    let base = print_entity_base(role.clone());
    PrintEntity {
        entity_id: 1,
        path: ExtrusionPath3D {
            // Two coincident points: one zero-length extruding segment so the
            // per-segment request machine evaluates this role without adding
            // elapsed time to the layer estimate.
            points: vec![
                Point3WithWidth {
                    z: 0.2,
                    width: 0.4,
                    ..Default::default()
                },
                Point3WithWidth {
                    z: 0.2,
                    width: 0.4,
                    ..Default::default()
                },
            ],
            ..extrusion_path_base(role.clone())
        },
        region_key: RegionKey {
            global_layer_index: 0,
            object_id: "obj".to_string(),
            region_id: 0,
            variant_chain: Vec::new(),
        },
        ..base
    }
}

fn extrusion_path_base(role: ExtrusionRole) -> ExtrusionPath3D {
    ExtrusionPath3D {
        points: vec![Point3WithWidth::default()],
        ..extrusion_path3d_base(role)
    }
}

/// One entity with real 2-point geometry so the layer-time estimate sees a
/// non-zero path length. `length_mm` folds into a single 1D segment.
fn long_entity(role: ExtrusionRole, length_mm: f32) -> PrintEntity {
    let base = print_entity_base(role.clone());
    PrintEntity {
        entity_id: 1,
        path: ExtrusionPath3D {
            points: vec![
                Point3WithWidth {
                    x: 0.0,
                    y: 0.0,
                    z: 0.2,
                    width: 0.4,
                    ..Default::default()
                },
                Point3WithWidth {
                    x: length_mm,
                    y: 0.0,
                    z: 0.2,
                    width: 0.4,
                    ..Default::default()
                },
            ],
            ..extrusion_path_base(role.clone())
        },
        region_key: RegionKey {
            global_layer_index: 0,
            object_id: "obj".to_string(),
            region_id: 0,
            variant_chain: Vec::new(),
        },
        ..base
    }
}

fn layer_view(index: u32, roles: &[ExtrusionRole]) -> LayerCollectionView {
    let ir = LayerCollectionIR {
        schema_version: SemVer {
            major: 1,
            minor: 0,
            patch: 0,
        },
        global_layer_index: index,
        z: 0.2 * (index + 1) as f32,
        ordered_entities: roles.iter().cloned().map(entity).collect(),
        ..Default::default()
    };
    LayerCollectionView::new(ir)
}

fn layer_view_long(index: u32, role: ExtrusionRole, length_mm: f32) -> LayerCollectionView {
    let ir = LayerCollectionIR {
        schema_version: SemVer {
            major: 1,
            minor: 0,
            patch: 0,
        },
        global_layer_index: index,
        z: 0.2 * (index + 1) as f32,
        ordered_entities: vec![long_entity(role, length_mm)],
        ..Default::default()
    };
    LayerCollectionView::new(ir)
}

/// Raw annotation bodies recorded for `layer`, in record order.
fn raws_for_layer(output: &FinalizationOutputBuilder, layer: u32) -> Vec<String> {
    output
        .annotations()
        .iter()
        .filter(|(l, _)| *l == layer)
        .filter_map(|(_, a)| match &a.kind {
            LayerAnnotationKind::Raw(s) => Some(s.clone()),
            LayerAnnotationKind::Comment(_) => None,
        })
        .collect()
}

/// Required declared keys (part-cooling.toml) seeded at their manifest
/// defaults when a test config omits them, mirroring the production
/// `seed_registry_defaults` step so per-test pairs remain the only overrides.
fn point_raws_for_layer(output: &FinalizationOutputBuilder, layer: u32) -> Vec<(u32, String)> {
    output
        .point_annotations()
        .iter()
        .filter(|(l, _)| *l == layer)
        .map(|(_, a)| {
            let text = match &a.kind {
                LayerAnnotationKind::Raw(text) => text.clone(),
                LayerAnnotationKind::Comment(text) => format!("; {text}"),
            };
            (a.point_index, text)
        })
        .collect()
}

fn seeded_config(config_pairs: &[(&str, ConfigValue)]) -> ConfigView {
    let mut fields = std::collections::HashMap::from([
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
    ]);
    for (key, value) in config_pairs {
        fields.insert((*key).to_string(), value.clone());
    }
    ConfigView::from_map(fields)
}

fn run(
    config_pairs: &[(&str, ConfigValue)],
    layers: &[LayerCollectionView],
) -> FinalizationOutputBuilder {
    let cfg = seeded_config(config_pairs);
    let module = PartCooling::from_config(&cfg).expect("config must be valid");
    let mut output = FinalizationOutputBuilder::new();
    module
        .run_finalization(layers, &mut output, &cfg)
        .expect("run_finalization must succeed");
    output
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn first_layers_disabled_then_fan_on() {
    let layers = vec![
        layer_view(0, &[ExtrusionRole::OuterWall]),
        layer_view(1, &[ExtrusionRole::OuterWall]),
        layer_view(2, &[ExtrusionRole::OuterWall]),
    ];
    let output = run(
        &[
            ("fan_max_speed", ConfigValue::Percent(100.0)),
            ("close_fan_the_first_x_layers", ConfigValue::Int(2)),
            ("enable_overhang_bridge_fan", ConfigValue::Bool(false)),
        ],
        &layers,
    );

    let l0 = raws_for_layer(&output, 0);
    assert!(
        l0.contains(&"M107".to_string()),
        "layer 0 must be fan-off (M107): {l0:?}"
    );
    assert!(
        !l0.iter().any(|s| s.starts_with("M106 S") && s != "M106 S0"),
        "layer 0 must not turn the fan on: {l0:?}"
    );
    let l1 = raws_for_layer(&output, 1);
    assert!(
        l1.contains(&"M107".to_string()),
        "layer 1 must be fan-off (M107): {l1:?}"
    );
    let l2 = raws_for_layer(&output, 2);
    assert!(
        l2.contains(&"M106 S255".to_string()),
        "layer 2 (>= close_fan_the_first_x_layers) must turn fan to max: {l2:?}"
    );
}

#[test]
fn trailing_fan_off_after_last_layer() {
    let layers = vec![
        layer_view(0, &[ExtrusionRole::OuterWall]),
        layer_view(1, &[ExtrusionRole::OuterWall]),
    ];
    let output = run(
        &[
            ("fan_max_speed", ConfigValue::Percent(100.0)),
            ("close_fan_the_first_x_layers", ConfigValue::Int(0)),
            ("enable_overhang_bridge_fan", ConfigValue::Bool(false)),
        ],
        &layers,
    );

    // The fan-off after the final layer is anchored after the last entity.
    let last_layer_off = output
        .annotations()
        .iter()
        .filter(|(l, _)| *l == 1)
        .any(|(_, a)| {
            a.after_entity_index == u32::MAX
                && matches!(&a.kind, LayerAnnotationKind::Raw(s) if s == "M107")
        });
    assert!(
        last_layer_off,
        "a trailing M107 (after_entity_index = u32::MAX) must close the print on the last layer"
    );
}

#[test]
fn overhang_region_bumps_fan() {
    // Canonical absolute semantics (ticket 111, Q4(b)): `overhang_fan_speed`
    // replaces the base outright iff `overhang > base`. With
    // `fan_max_speed = 50%` (S127) and `overhang_fan_speed = 100`, the bump
    // engages and emits S255.
    let layers = vec![layer_view(
        0,
        &[
            ExtrusionRole::OuterWall,
            ExtrusionRole::BridgeInfill,
            ExtrusionRole::OuterWall,
        ],
    )];
    let output = run(
        &[
            ("fan_max_speed", ConfigValue::Percent(50.0)),
            ("close_fan_the_first_x_layers", ConfigValue::Int(0)),
            ("enable_overhang_bridge_fan", ConfigValue::Bool(true)),
            ("overhang_fan_speed", ConfigValue::Int(100)),
        ],
        &layers,
    );

    let l0 = raws_for_layer(&output, 0);
    assert_eq!(
        l0,
        vec!["M106 S127".to_string(), "M107".to_string()],
        "layer duty S127 (50%) then trailing M107: {l0:?}"
    );
    // Packet 62: the BridgeInfill request switches at point_index 1 to the
    // overhang speed S255, and the next OuterWall restores S127 at its own
    // point_index 1 (per-segment point annotations, not whole-entity bumps).
    assert_eq!(
        point_raws_for_layer(&output, 0),
        vec![(1, "M106 S255".to_string()), (1, "M106 S127".to_string()),]
    );
}

#[test]
fn overhang_at_or_below_base_does_not_bump() {
    // Canonical `overhang_fan_control = overhang > base`: at
    // `overhang_fan_speed == fan_max_speed` the gate is false, so no bump is
    // emitted — the base is untouched.
    let layers = vec![layer_view(
        0,
        &[
            ExtrusionRole::OuterWall,
            ExtrusionRole::BridgeInfill,
            ExtrusionRole::OuterWall,
        ],
    )];
    let output = run(
        &[
            ("fan_max_speed", ConfigValue::Percent(100.0)),
            ("close_fan_the_first_x_layers", ConfigValue::Int(0)),
            ("enable_overhang_bridge_fan", ConfigValue::Bool(true)),
            ("overhang_fan_speed", ConfigValue::Int(100)),
        ],
        &layers,
    );

    let l0 = raws_for_layer(&output, 0);
    // Base S255 appears; the bump would also be S255 (same value), so the
    // distinguishing assertion is the annotation count: no extra bump
    // annotation beyond the base + restore pair is emitted. With the gate
    // false, the overhang start/end annotations still fire at base speed,
    // but they carry the same S255 — so assert the overhang entity does not
    // introduce a distinct bump value.
    assert!(
        l0.iter().all(|s| s == "M106 S255" || s == "M107"),
        "with overhang==base the gate must not change the fan value: {l0:?}"
    );
    assert!(
        point_raws_for_layer(&output, 0).is_empty(),
        "no per-segment command repeats the current base percent: {:?}",
        point_raws_for_layer(&output, 0)
    );
}

#[test]
fn overhang_fan_disabled_no_bump() {
    let layers = vec![layer_view(
        0,
        &[ExtrusionRole::OuterWall, ExtrusionRole::BridgeInfill],
    )];
    let output = run(
        &[
            ("fan_max_speed", ConfigValue::Percent(50.0)),
            ("close_fan_the_first_x_layers", ConfigValue::Int(0)),
            ("enable_overhang_bridge_fan", ConfigValue::Bool(false)),
            ("overhang_fan_speed", ConfigValue::Int(100)),
        ],
        &layers,
    );

    let l0 = raws_for_layer(&output, 0);
    assert!(
        !l0.contains(&"M106 S255".to_string()),
        "with enable_overhang_bridge_fan=false there must be no overhang bump: {l0:?}"
    );
    assert!(
        point_raws_for_layer(&output, 0).is_empty(),
        "disabled overhang requests push no point annotation: {:?}",
        point_raws_for_layer(&output, 0)
    );
}

#[test]
fn fan_max_speed_zero_emits_single_m107() {
    let layers = vec![
        layer_view(0, &[ExtrusionRole::OuterWall]),
        layer_view(1, &[ExtrusionRole::OuterWall]),
    ];
    let output = run(
        &[
            ("fan_max_speed", ConfigValue::Percent(0.0)),
            ("close_fan_the_first_x_layers", ConfigValue::Int(1)),
        ],
        &layers,
    );

    let all = output.annotations();
    assert_eq!(
        all.len(),
        1,
        "fan_max_speed=0% must emit exactly one annotation, got {}",
        all.len()
    );
    assert!(
        matches!(&all[0].1.kind, LayerAnnotationKind::Raw(s) if s == "M107"),
        "the single annotation must be M107"
    );
    assert_eq!(all[0].0, 0, "the M107 must land on the first layer");
}

#[test]
fn empty_layers_is_noop() {
    let layers: Vec<LayerCollectionView> = vec![];
    let output = run(&[("fan_max_speed", ConfigValue::Percent(100.0))], &layers);
    assert!(
        output.annotations().is_empty(),
        "no layers must produce no fan annotations"
    );
}

#[test]
fn interpolation_band_midpoint() {
    // slow_down=0, fan_cooling=100 → midpoint t=0.5 at layer_time 50s.
    // OuterWall 60 mm/s: length = 50 * 60 = 3000 mm.
    let layers = vec![layer_view_long(5, ExtrusionRole::OuterWall, 3000.0)];
    let output = run(
        &[
            ("fan_max_speed", ConfigValue::Percent(100.0)),
            ("fan_min_speed", ConfigValue::Percent(20.0)),
            ("close_fan_the_first_x_layers", ConfigValue::Int(0)),
            ("enable_overhang_bridge_fan", ConfigValue::Bool(false)),
            ("slow_down_layer_time", ConfigValue::Float(0.0)),
            ("fan_cooling_layer_time", ConfigValue::Float(100.0)),
        ],
        &layers,
    );
    // percent = floor(0.5*20 + 0.5*100) = 60 → S = trunc(255.5*60/100)=153
    let l5 = raws_for_layer(&output, 5);
    assert!(
        l5.contains(&"M106 S153".to_string()),
        "interpolation midpoint must emit S153 (60%): {l5:?}"
    );
}

#[test]
fn interpolation_band_truncates_not_rounds() {
    // Canonical `CoolingBuffer.cpp::apply_layer_cooldown` (`change_extruder_set_fan`):
    // `int(floor(t*min + (1-t)*max) + 0.5)` — the `+ 0.5` is truncated by the
    // int cast, so the percent is `floor(x)`, not `round(x)`.
    // slow_down=0, fan_cooling=100, layer_time 25s (OuterWall 60 mm/s × 25 s =
    // 1500 mm) → t = 0.25 exactly. min=22, max=100 → x = 5.5 + 75 = 80.5.
    // floor → 80% → S = trunc(255.5*0.80) = 204. A rounding implementation
    // would give 81% → S206.
    let layers = vec![layer_view_long(5, ExtrusionRole::OuterWall, 1500.0)];
    let output = run(
        &[
            ("fan_max_speed", ConfigValue::Percent(100.0)),
            ("fan_min_speed", ConfigValue::Percent(22.0)),
            ("close_fan_the_first_x_layers", ConfigValue::Int(0)),
            ("enable_overhang_bridge_fan", ConfigValue::Bool(false)),
            ("slow_down_layer_time", ConfigValue::Float(0.0)),
            ("fan_cooling_layer_time", ConfigValue::Float(100.0)),
        ],
        &layers,
    );
    let l5 = raws_for_layer(&output, 5);
    assert!(
        l5.contains(&"M106 S204".to_string()),
        "x=80.5 must truncate to 80% (S204), not round to 81% (S206): {l5:?}"
    );
    assert!(
        !l5.contains(&"M106 S206".to_string()),
        "rounded 81% (S206) is the pre-fix wrong answer: {l5:?}"
    );
}

#[test]
fn full_fan_speed_layer_ramp() {
    // close=2, full=6. Layer 3 → factor (3+1-2)/(6-2)=0.5 → 50% → S127.
    // Layer 5 → factor (5+1-2)/4=1.0 → ramp exits (5+1 !< 6) → 100% → S255.
    let layers = vec![
        layer_view(3, &[ExtrusionRole::OuterWall]),
        layer_view(5, &[ExtrusionRole::OuterWall]),
    ];
    let output = run(
        &[
            ("fan_max_speed", ConfigValue::Percent(100.0)),
            ("close_fan_the_first_x_layers", ConfigValue::Int(2)),
            ("full_fan_speed_layer", ConfigValue::Int(6)),
            ("enable_overhang_bridge_fan", ConfigValue::Bool(false)),
        ],
        &layers,
    );
    let l3 = raws_for_layer(&output, 3);
    assert!(
        l3.contains(&"M106 S127".to_string()),
        "layer 3 at ramp factor 0.5 must emit S127 (50%): {l3:?}"
    );
    let l5 = raws_for_layer(&output, 5);
    assert!(
        l5.contains(&"M106 S255".to_string()),
        "layer 5 at ramp factor 1.0 must emit S255 (100%): {l5:?}"
    );
}

#[test]
fn pwm_floor_raises_nonzero() {
    // Floor is a PERCENT (canonical GCodeWriter::set_fan): 20% fan with floor 80% -> S204 (trunc(255.5*0.8)); a raw-PWM reading would give S80.
    let layers = vec![layer_view_long(5, ExtrusionRole::OuterWall, 10.0)];
    let output = run(
        &[
            ("fan_max_speed", ConfigValue::Percent(20.0)),
            ("fan_min_speed", ConfigValue::Percent(20.0)),
            ("close_fan_the_first_x_layers", ConfigValue::Int(0)),
            ("enable_overhang_bridge_fan", ConfigValue::Bool(false)),
            ("slow_down_layer_time", ConfigValue::Float(5.0)),
            ("part_cooling_fan_min_pwm", ConfigValue::Int(80)),
        ],
        &layers,
    );
    let l5 = raws_for_layer(&output, 5);
    assert!(l5.contains(&"M106 S204".to_string()), "{l5:?}");
}

#[test]
fn pwm_floor_30_percent_is_s76() {
    // 20% fan (S51) with floor 30% -> S76. A floor compared against the already-converted S value (30 < 51) would leave S51.
    let layers = vec![layer_view_long(5, ExtrusionRole::OuterWall, 10.0)];
    let output = run(
        &[
            ("fan_max_speed", ConfigValue::Percent(20.0)),
            ("fan_min_speed", ConfigValue::Percent(20.0)),
            ("close_fan_the_first_x_layers", ConfigValue::Int(0)),
            ("enable_overhang_bridge_fan", ConfigValue::Bool(false)),
            ("slow_down_layer_time", ConfigValue::Float(5.0)),
            ("part_cooling_fan_min_pwm", ConfigValue::Int(30)),
        ],
        &layers,
    );
    let l5 = raws_for_layer(&output, 5);
    assert!(l5.contains(&"M106 S76".to_string()), "{l5:?}");
}

#[test]
fn pwm_floor_below_command_is_noop() {
    // 50% fan (S127) with floor 30% is above the floor -> unchanged S127.
    let layers = vec![layer_view_long(5, ExtrusionRole::OuterWall, 10.0)];
    let output = run(
        &[
            ("fan_max_speed", ConfigValue::Percent(50.0)),
            ("fan_min_speed", ConfigValue::Percent(20.0)),
            ("close_fan_the_first_x_layers", ConfigValue::Int(0)),
            ("enable_overhang_bridge_fan", ConfigValue::Bool(false)),
            ("slow_down_layer_time", ConfigValue::Float(5.0)),
            ("part_cooling_fan_min_pwm", ConfigValue::Int(30)),
        ],
        &layers,
    );
    let l5 = raws_for_layer(&output, 5);
    assert!(l5.contains(&"M106 S127".to_string()), "{l5:?}");
}

#[test]
fn reduce_fan_idle_at_min() {
    // reduce=true, fan_min=20, layer_time ≥ fan_cooling → base = 20% → S51.
    let layers = vec![layer_view_long(5, ExtrusionRole::OuterWall, 100000.0)];
    let output = run(
        &[
            ("fan_max_speed", ConfigValue::Percent(100.0)),
            ("fan_min_speed", ConfigValue::Percent(20.0)),
            ("close_fan_the_first_x_layers", ConfigValue::Int(0)),
            ("enable_overhang_bridge_fan", ConfigValue::Bool(false)),
            ("reduce_fan_stop_start_freq", ConfigValue::Bool(true)),
            ("fan_cooling_layer_time", ConfigValue::Float(60.0)),
        ],
        &layers,
    );
    let l5 = raws_for_layer(&output, 5);
    assert!(
        l5.contains(&"M106 S51".to_string()),
        "reduce idle must sit at fan_min 20% (S51): {l5:?}"
    );
}

/// AC-7 (MX-009): two overhang runs on one layer reuse a single cached event
/// speed, and the layer's annotation stream is exactly the duty, bump,
/// restore, bump, restore pair plus the trailing end-of-print M107.
#[test]
fn two_overhang_runs_on_one_layer_reuse_the_cached_event_speed() {
    let layers = vec![layer_view(
        0,
        &[
            ExtrusionRole::BridgeInfill,
            ExtrusionRole::OuterWall,
            ExtrusionRole::BridgeInfill,
            ExtrusionRole::OuterWall,
        ],
    )];
    let output = run(
        &[
            ("fan_max_speed", ConfigValue::Percent(50.0)),
            ("enable_overhang_bridge_fan", ConfigValue::Bool(true)),
            ("overhang_fan_speed", ConfigValue::Int(100)),
            ("close_fan_the_first_x_layers", ConfigValue::Int(0)),
        ],
        &layers,
    );

    let l0 = raws_for_layer(&output, 0);
    assert_eq!(
        l0,
        vec!["M106 S127".to_string(), "M107".to_string()],
        "layer duty S127 then trailing M107; the overhang runs live in point_annotations: {l0:?}"
    );

    // Two overhang runs on one layer alternate S255/S127 at each entity's
    // point_index 1 (packet 62 per-segment requests).
    assert_eq!(
        point_raws_for_layer(&output, 0),
        vec![
            (1, "M106 S255".to_string()),
            (1, "M106 S127".to_string()),
            (1, "M106 S255".to_string()),
            (1, "M106 S127".to_string()),
        ]
    );
}

/// AC-N1: a zero base speed still restores through the raw command
/// (`M106 S0`), not through `push_fan_speed`'s `M107` mapping.
#[test]
fn zero_base_speed_restore_stays_a_raw_m106_s0() {
    let layers = vec![layer_view(
        0,
        &[ExtrusionRole::BridgeInfill, ExtrusionRole::OuterWall],
    )];
    let output = run(
        &[
            ("fan_max_speed", ConfigValue::Percent(100.0)),
            ("close_fan_the_first_x_layers", ConfigValue::Int(0)),
            ("enable_overhang_bridge_fan", ConfigValue::Bool(true)),
            ("overhang_fan_speed", ConfigValue::Int(100)),
            ("reduce_fan_stop_start_freq", ConfigValue::Bool(false)),
            ("slow_down_layer_time", ConfigValue::Float(0.0)),
            ("fan_cooling_layer_time", ConfigValue::Float(0.0)),
        ],
        &layers,
    );

    let l0 = raws_for_layer(&output, 0);
    assert_eq!(
        l0,
        vec!["M107".to_string(), "M107".to_string()],
        "duty M107 (zero base) then trailing M107: {l0:?}"
    );
    assert_eq!(
        point_raws_for_layer(&output, 0),
        vec![(1, "M106 S255".to_string()), (1, "M106 S0".to_string()),],
        "bump S255 then raw restore M106 S0 (not M107)"
    );
}
