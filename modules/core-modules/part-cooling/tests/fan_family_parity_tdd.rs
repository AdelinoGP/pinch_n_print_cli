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
//! Packet 62: canonical part-cooling fan-decision family parity tests.
//!
//! Every expected value is hand-derived from the cited canonical formula
//! (`CoolingBuffer.cpp::apply_layer_cooldown`, `GCode.cpp::_extrude`
//! `check_overhang_fan`, `ExtrusionProcessor.hpp::estimate_extrusion_quality`).

#![allow(missing_docs)]

use std::collections::HashMap;

use part_cooling::PartCooling;
use slicer_ir::{
    ConfigValue, ConfigView, ExtrusionPath3D, ExtrusionRole, LayerAnnotation, LayerAnnotationKind,
    LayerCollectionIR, Point3WithWidth, PrintEntity, RegionKey,
};
use slicer_sdk::test_support::fixtures::{extrusion_path3d_base, print_entity_base};
use slicer_sdk::traits::{FinalizationModule, FinalizationOutputBuilder, LayerCollectionView};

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
            ConfigValue::Bool(false),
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

fn point(x: f32, y: f32, width: f32, overhang_distance_mm: Option<f32>) -> Point3WithWidth {
    Point3WithWidth {
        x,
        y,
        z: 0.2,
        width,
        overhang_distance_mm,
        ..Default::default()
    }
}

fn plain_points() -> Vec<Point3WithWidth> {
    vec![point(0.0, 0.0, 0.4, None), point(1.0, 0.0, 0.4, None)]
}

fn entity(entity_id: u64, role: ExtrusionRole, points: Vec<Point3WithWidth>) -> PrintEntity {
    PrintEntity {
        entity_id,
        path: ExtrusionPath3D {
            points,
            ..extrusion_path3d_base(role.clone())
        },
        role,
        tool_index: 0,
        region_key: RegionKey {
            global_layer_index: 0,
            object_id: "obj".to_string(),
            region_id: 0,
            variant_chain: Vec::new(),
        },
        ..print_entity_base(ExtrusionRole::OuterWall)
    }
}

fn view(index: u32, entities: Vec<PrintEntity>) -> LayerCollectionView {
    LayerCollectionView::new(LayerCollectionIR {
        global_layer_index: index,
        z: 0.2 * (index + 1) as f32,
        ordered_entities: entities,
        ..Default::default()
    })
}

fn run(pairs: &[(&str, ConfigValue)], views: &[LayerCollectionView]) -> FinalizationOutputBuilder {
    let cfg = config(pairs);
    let module = PartCooling::from_config(&cfg).expect("config must be valid");
    let mut output = FinalizationOutputBuilder::new();
    module
        .run_finalization(views, &mut output, &cfg)
        .expect("run_finalization must succeed");
    output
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

fn point_annotations_for(
    output: &FinalizationOutputBuilder,
    layer: u32,
) -> Vec<(u64, u32, String)> {
    output
        .point_annotations()
        .iter()
        .filter(|(index, _)| *index == layer)
        .map(|(_, annotation)| {
            let text = match &annotation.kind {
                LayerAnnotationKind::Raw(text) => text.clone(),
                LayerAnnotationKind::Comment(text) => format!("; {text}"),
            };
            (annotation.entity_id, annotation.point_index, text)
        })
        .collect()
}

fn base40_pairs() -> Vec<(&'static str, ConfigValue)> {
    vec![
        ("fan_max_speed", ConfigValue::Percent(40.0)),
        ("close_fan_the_first_x_layers", ConfigValue::Int(0)),
    ]
}

// ---------------------------------------------------------------------------
// AC-5 initial-layer override and anchored ramp
// ---------------------------------------------------------------------------

#[test]
fn initial_layer_override_and_anchored_ramp() {
    let pairs = vec![
        ("initial_layer_fan_speed", ConfigValue::Int(30)),
        ("close_fan_the_first_x_layers", ConfigValue::Int(0)),
        ("full_fan_speed_layer", ConfigValue::Int(5)),
        ("fan_max_speed", ConfigValue::Percent(100.0)),
        ("overhang_fan_speed", ConfigValue::Int(100)),
    ];
    let role_for = |layer: u32| {
        if layer == 0 {
            ExtrusionRole::BridgeInfill
        } else {
            ExtrusionRole::OuterWall
        }
    };
    let views: Vec<LayerCollectionView> = (0..5)
        .map(|layer| {
            view(
                layer,
                vec![entity(layer as u64 + 1, role_for(layer), plain_points())],
            )
        })
        .collect();
    let output = run(&pairs, &views);

    // Canonical `apply_layer_cooldown` anchored ramp (t = layer / (full - 1),
    // target = fan_max = 100, anchor = 30):
    // layer 0 override = 30; layer 1 int(30 + .25*70 + .5) = 48;
    // layer 2 int(30 + .5*70 + .5) = 65; layer 3 int(30 + .75*70 + .5) = 83;
    // layer 4 (layer+1 == full) = 100. S = trunc(255.5 * p / 100):
    // 30 -> 76, 48 -> 122, 65 -> 166, 83 -> 212, 100 -> 255.
    for (layer, expected) in [
        (0u32, "M106 S76"),
        (1, "M106 S122"),
        (2, "M106 S166"),
        (3, "M106 S212"),
        (4, "M106 S255"),
    ] {
        let raws = raws_for_layer(output.annotations(), layer);
        assert!(
            raws.contains(&expected.to_string()),
            "layer {layer} expected {expected}: {raws:?}"
        );
    }
    // Override turns every role request off: layer 0 BridgeInfill pushes no
    // point annotation.
    assert!(
        point_annotations_for(&output, 0).is_empty(),
        "layer 0 override must suppress overhang/bridge requests: {:?}",
        point_annotations_for(&output, 0)
    );

    // Control: close_fan_the_first_x_layers = 1 ignores the override; layer 0
    // gets M107.
    let control_pairs = vec![
        ("initial_layer_fan_speed", ConfigValue::Int(30)),
        ("close_fan_the_first_x_layers", ConfigValue::Int(1)),
        ("full_fan_speed_layer", ConfigValue::Int(5)),
        ("fan_max_speed", ConfigValue::Percent(100.0)),
    ];
    let control_output = run(&control_pairs, &views[..1]);
    let raws = raws_for_layer(control_output.annotations(), 0);
    assert!(
        raws.contains(&"M107".to_string()),
        "close = 1 must keep layer 0 at M107: {raws:?}"
    );
}

// ---------------------------------------------------------------------------
// AC-6 internal bridge
// ---------------------------------------------------------------------------

#[test]
fn internal_bridge_speed_fallback_and_ungated_override() {
    let views = vec![view(
        1,
        vec![
            entity(1, ExtrusionRole::InternalBridgeInfill, plain_points()),
            entity(2, ExtrusionRole::OuterWall, plain_points()),
        ],
    )];

    // internal_bridge_fan_speed = -1 copies overhang (80) and its control:
    // 80 > base 40 -> S204 at point_index 1, restored to base 40 -> S102 at
    // the next entity's point_index 1.
    let mut pairs = base40_pairs();
    pairs.push(("overhang_fan_speed", ConfigValue::Int(80)));
    pairs.push(("internal_bridge_fan_speed", ConfigValue::Int(-1)));
    let output = run(&pairs, &views);
    assert_eq!(
        point_annotations_for(&output, 1),
        vec![
            (1, 1, "M106 S204".to_string()),
            (2, 1, "M106 S102".to_string()),
        ]
    );

    // internal_bridge_fan_speed = 10: canonical has no `>` gate here
    // (internal_bridge_fan_control = speed >= 0), so 10% -> S25.
    let mut pairs = base40_pairs();
    pairs.push(("overhang_fan_speed", ConfigValue::Int(80)));
    pairs.push(("internal_bridge_fan_speed", ConfigValue::Int(10)));
    let output = run(&pairs, &views);
    assert_eq!(
        point_annotations_for(&output, 1)[0],
        (1, 1, "M106 S25".to_string())
    );

    // overhang_fan_speed = 30 with -1: overhang_control = 30 > 40 is false and
    // the copied internal-bridge control is also false -> nothing pushed.
    let mut pairs = base40_pairs();
    pairs.push(("overhang_fan_speed", ConfigValue::Int(30)));
    pairs.push(("internal_bridge_fan_speed", ConfigValue::Int(-1)));
    let output = run(&pairs, &views);
    assert!(
        point_annotations_for(&output, 1).is_empty(),
        "30% overhang is not greater than the 40% base: {:?}",
        point_annotations_for(&output, 1)
    );
}

// ---------------------------------------------------------------------------
// AC-7 support interface and ironing requests
// ---------------------------------------------------------------------------

#[test]
fn support_interface_and_ironing_requests() {
    // support_material_interface_fan_speed = 0 on SupportBaseInterface:
    // percent_to_fan_s(0) = 0 -> M106 S0 (not M107).
    let mut pairs = base40_pairs();
    pairs.push(("support_material_interface_fan_speed", ConfigValue::Int(0)));
    let views = vec![view(
        1,
        vec![entity(
            1,
            ExtrusionRole::SupportBaseInterface,
            plain_points(),
        )],
    )];
    let output = run(&pairs, &views);
    assert_eq!(
        point_annotations_for(&output, 1),
        vec![(1, 1, "M106 S0".to_string())]
    );

    // ironing_fan_speed = 60 on Ironing: 60 -> trunc(255.5*.6) = 153.
    let mut pairs = base40_pairs();
    pairs.push(("ironing_fan_speed", ConfigValue::Int(60)));
    let views = vec![view(
        1,
        vec![entity(1, ExtrusionRole::Ironing, plain_points())],
    )];
    let output = run(&pairs, &views);
    assert_eq!(
        point_annotations_for(&output, 1),
        vec![(1, 1, "M106 S153".to_string())]
    );

    // Consecutive Ironing entities push one command, not two.
    let views = vec![view(
        1,
        vec![
            entity(1, ExtrusionRole::Ironing, plain_points()),
            entity(2, ExtrusionRole::Ironing, plain_points()),
        ],
    )];
    let output = run(&pairs, &views);
    assert_eq!(
        point_annotations_for(&output, 1),
        vec![(1, 1, "M106 S153".to_string())],
        "the second Ironing entity reuses the current percent and pushes nothing"
    );

    // Default -1 pushes nothing for both roles.
    let pairs = base40_pairs();
    let views = vec![view(
        1,
        vec![
            entity(1, ExtrusionRole::SupportBaseInterface, plain_points()),
            entity(2, ExtrusionRole::Ironing, plain_points()),
        ],
    )];
    let output = run(&pairs, &views);
    assert!(point_annotations_for(&output, 1).is_empty());
}

// ---------------------------------------------------------------------------
// AC-8 request priority: OVERHANG beats INTERNAL_BRIDGE
// ---------------------------------------------------------------------------

#[test]
fn request_priority_overhang_over_internal_bridge() {
    let mut pairs = base40_pairs();
    pairs.push(("overhang_fan_speed", ConfigValue::Int(90)));
    pairs.push(("internal_bridge_fan_speed", ConfigValue::Int(50)));
    pairs.push(("overhang_fan_threshold", ConfigValue::String("95%".into())));

    // Every distance 0.4 at width 0.4 -> 1 - d/w = 0; overlap 0; 95% check
    // (<= 0.05) true. InternalBridgeInfill forces `pre = true`, so segment 1
    // is OVERHANG: 90% -> trunc(255.5 * .9) = 229.
    let points = vec![
        point(0.0, 0.0, 0.4, Some(0.4)),
        point(1.0, 0.0, 0.4, Some(0.4)),
    ];
    let views = vec![view(
        1,
        vec![entity(1, ExtrusionRole::InternalBridgeInfill, points)],
    )];
    let output = run(&pairs, &views);
    assert_eq!(
        point_annotations_for(&output, 1),
        vec![(1, 1, "M106 S229".to_string())],
        "OVERHANG has priority over INTERNAL_BRIDGE"
    );

    // Control: every distance 0 -> 1 - d/w = 1; check false, so the
    // INTERNAL_BRIDGE request (50%) wins: trunc(255.5 * .5) = 127.
    let points = vec![
        point(0.0, 0.0, 0.4, Some(0.0)),
        point(1.0, 0.0, 0.4, Some(0.0)),
    ];
    let views = vec![view(
        1,
        vec![entity(1, ExtrusionRole::InternalBridgeInfill, points)],
    )];
    let output = run(&pairs, &views);
    assert_eq!(
        point_annotations_for(&output, 1),
        vec![(1, 1, "M106 S127".to_string())]
    );
}

// ---------------------------------------------------------------------------
// AC-9 overhang-wall threshold and pre && cur
// ---------------------------------------------------------------------------

fn wall_points() -> Vec<Point3WithWidth> {
    vec![
        point(0.0, 0.0, 0.4, Some(0.0)),
        point(1.0, 0.0, 0.4, Some(0.0)),
        point(2.0, 0.0, 0.4, Some(0.25)),
        point(3.0, 0.0, 0.4, Some(0.25)),
        point(4.0, 0.0, 0.4, Some(0.0)),
    ]
}

fn ac9_views() -> Vec<LayerCollectionView> {
    vec![view(
        1,
        vec![
            entity(1, ExtrusionRole::OuterWall, wall_points()),
            entity(2, ExtrusionRole::InnerWall, plain_points()),
        ],
    )]
}

#[test]
fn overhang_wall_threshold_pre_and_cur() {
    let mut pairs = base40_pairs();
    pairs.push(("overhang_fan_speed", ConfigValue::Int(100)));

    // Overlaps are 1, 0.375, 0.375, 0.375, 1 (canonical
    // `estimate_extrusion_quality`: min(1 - d_i/w, 1 - d_{i+1}/w)).
    // 50% (<= 0.5): checks F, T, T, T, F. pre && cur first true at i = 2:
    // on S255 at point_index 2, restore base 40 -> S102 at point_index 4.
    let mut threshold_50 = pairs.clone();
    threshold_50.push(("overhang_fan_threshold", ConfigValue::String("50%".into())));
    let output = run(&threshold_50, &ac9_views());
    assert_eq!(
        point_annotations_for(&output, 1),
        vec![
            (1, 2, "M106 S255".to_string()),
            (1, 4, "M106 S102".to_string()),
        ]
    );

    // 25% maps to `check_overhang_fan`: overlap <= 0.75 (canonical
    // `Overhang_threshold_2_4`), so 1, 0.375, 0.375, 0.375, 1 checks
    // F, T, T, T, F: identical to 50% on this fixture (packet AC-9's
    // "25% nothing is pushed" bullet contradicts the canonical mapping and
    // the packet's own check table; recorded under ## Deviations).
    let mut threshold_25 = pairs.clone();
    threshold_25.push(("overhang_fan_threshold", ConfigValue::String("25%".into())));
    let output = run(&threshold_25, &ac9_views());
    assert_eq!(
        point_annotations_for(&output, 1),
        vec![
            (1, 2, "M106 S255".to_string()),
            (1, 4, "M106 S102".to_string()),
        ]
    );

    // 0%: every check is is_external(role); OuterWall true, InnerWall false.
    // S255 lands at point_index 1; the following InnerWall gets only the
    // restore S102 at its point_index 1.
    let mut threshold_0 = pairs;
    threshold_0.push(("overhang_fan_threshold", ConfigValue::String("0%".into())));
    let output = run(&threshold_0, &ac9_views());
    assert_eq!(
        point_annotations_for(&output, 1),
        vec![
            (1, 1, "M106 S255".to_string()),
            (2, 1, "M106 S102".to_string()),
        ]
    );
}

#[test]
fn consecutive_overhang_entities_reassert_after_layer_base() {
    // The layer-duty `push_fan_speed` annotation is anchored at
    // `after_entity_index: 0` (emitted after the first entity). An overhang
    // request persists across entities canonically (`m_is_role_based_fan_on`),
    // so a second overhang entity must re-assert the overhang speed after that
    // base command. With threshold 0%, both outer walls are overhang.
    let mut pairs = base40_pairs();
    pairs.push(("overhang_fan_speed", ConfigValue::Int(100)));
    pairs.push(("overhang_fan_threshold", ConfigValue::String("0%".into())));
    let views = vec![view(
        1,
        vec![
            entity(1, ExtrusionRole::OuterWall, wall_points()),
            entity(2, ExtrusionRole::OuterWall, wall_points()),
        ],
    )];
    let output = run(&pairs, &views);
    assert_eq!(
        point_annotations_for(&output, 1),
        vec![
            (1, 1, "M106 S255".to_string()),
            (2, 1, "M106 S255".to_string()),
        ],
        "second overhang entity re-asserts S255 after the anchor-0 base command"
    );
}

// ---------------------------------------------------------------------------
// AC-10 constant arm without distances
// ---------------------------------------------------------------------------

#[test]
fn constant_arm_when_no_distances() {
    let mut pairs = base40_pairs();
    pairs.push(("close_fan_the_first_x_layers", ConfigValue::Int(0)));
    pairs.push(("overhang_fan_speed", ConfigValue::Int(100)));

    // Layer 0 OuterWall with every distance None and threshold 50% pushes
    // nothing.
    let mut threshold_50 = pairs.clone();
    threshold_50.push(("overhang_fan_threshold", ConfigValue::String("50%".into())));
    let views = vec![view(
        0,
        vec![entity(1, ExtrusionRole::OuterWall, plain_points())],
    )];
    let output = run(&threshold_50, &views);
    assert!(point_annotations_for(&output, 0).is_empty());

    // With 0%, the constant arm turns on for an external wall (OuterWall).
    let mut threshold_0 = pairs.clone();
    threshold_0.push(("overhang_fan_threshold", ConfigValue::String("0%".into())));
    let output = run(&threshold_0, &views);
    assert_eq!(
        point_annotations_for(&output, 0),
        vec![(1, 1, "M106 S255".to_string())]
    );

    // BridgeInfill on layer 0 is on for every segment (threshold irrelevant).
    let views = vec![view(
        0,
        vec![entity(1, ExtrusionRole::BridgeInfill, plain_points())],
    )];
    let output = run(&threshold_50, &views);
    assert_eq!(
        point_annotations_for(&output, 0),
        vec![(1, 1, "M106 S255".to_string())]
    );

    // Canonical `check_overhang_fan`: `erOverhangPerimeter` is always on,
    // independent of `overhang_fan_threshold` and even with no distance stamps.
    let views = vec![view(
        0,
        vec![entity(1, ExtrusionRole::OverhangPerimeter, plain_points())],
    )];
    let output = run(&threshold_50, &views);
    assert_eq!(
        point_annotations_for(&output, 0),
        vec![(1, 1, "M106 S255".to_string())],
        "OverhangPerimeter must always request the overhang fan (threshold 50%)"
    );
    let mut threshold_95 = pairs.clone();
    threshold_95.push(("overhang_fan_threshold", ConfigValue::String("95%".into())));
    let output = run(&threshold_95, &views);
    assert_eq!(
        point_annotations_for(&output, 0),
        vec![(1, 1, "M106 S255".to_string())],
        "OverhangPerimeter must always request the overhang fan (threshold 95%)"
    );
}

// ---------------------------------------------------------------------------
// AC-11 auxiliary fan
// ---------------------------------------------------------------------------

fn three_layers() -> Vec<LayerCollectionView> {
    (0..3)
        .map(|layer| {
            view(
                layer,
                vec![entity(1, ExtrusionRole::OuterWall, plain_points())],
            )
        })
        .collect()
}

#[test]
fn auxiliary_fan_channel() {
    let mut pairs = vec![
        ("fan_max_speed", ConfigValue::Percent(100.0)),
        ("close_fan_the_first_x_layers", ConfigValue::Int(1)),
        ("auxiliary_fan", ConfigValue::Bool(true)),
        ("additional_cooling_fan_speed", ConfigValue::Int(70)),
        ("part_cooling_fan_min_pwm", ConfigValue::Int(80)),
    ];
    let output = run(&pairs, &three_layers());

    // Layer 0 is inside the close window: additional = 0 (initial state -1)
    // -> M106 P2 S0. Layer 1: additional = 70 -> (int)(255.0*70/100) = 178,
    // with no min-PWM floor. Layer 2: unchanged -> no repeat.
    let l0 = raws_for_layer(output.annotations(), 0);
    let l1 = raws_for_layer(output.annotations(), 1);
    assert!(l0.contains(&"M106 P2 S0".to_string()), "{l0:?}");
    assert!(l1.contains(&"M106 P2 S178".to_string()), "{l1:?}");
    let layer2_anchor0: Vec<String> = output
        .annotations()
        .iter()
        .filter(|(layer, annotation)| {
            *layer == 2
                && annotation.after_entity_index == 0
                && matches!(&annotation.kind, LayerAnnotationKind::Raw(_))
        })
        .filter_map(|(_, annotation)| match &annotation.kind {
            LayerAnnotationKind::Raw(text) => Some(text.clone()),
            LayerAnnotationKind::Comment(_) => None,
        })
        .collect();
    assert!(
        !layer2_anchor0.iter().any(|raw| raw.starts_with("M106 P2")),
        "later layers must not repeat the auxiliary command: {layer2_anchor0:?}"
    );
    // Trailing M106 P2 S0 goes after the final M107 (last layer anchor MAX).
    let trailing: Vec<String> = output
        .annotations()
        .iter()
        .filter(|(layer, annotation)| {
            *layer == 2
                && annotation.after_entity_index == u32::MAX
                && matches!(&annotation.kind, LayerAnnotationKind::Raw(_))
        })
        .map(|(_, annotation)| match &annotation.kind {
            LayerAnnotationKind::Raw(text) => text.clone(),
            LayerAnnotationKind::Comment(text) => text.clone(),
        })
        .collect();
    assert_eq!(
        trailing,
        vec!["M107".to_string(), "M106 P2 S0".to_string()],
        "M107 then trailing M106 P2 S0"
    );

    // auxiliary_fan = false: no P2 line appears.
    pairs[2] = ("auxiliary_fan", ConfigValue::Bool(false));
    let output = run(&pairs, &three_layers());
    for layer in 0..3 {
        let raws = raws_for_layer(output.annotations(), layer);
        assert!(
            !raws.iter().any(|raw| raw.contains("P2")),
            "auxiliary_fan=false must emit no P2: {raws:?}"
        );
    }

    // fan_max_speed = 0%: still exactly one M107 and the P2 lines are
    // unchanged (layer 0 S0, layer 1 S178, trailing S0).
    pairs[0] = ("fan_max_speed", ConfigValue::Percent(0.0));
    pairs[2] = ("auxiliary_fan", ConfigValue::Bool(true));
    let output = run(&pairs, &three_layers());
    let all_raws: Vec<String> = output
        .annotations()
        .iter()
        .filter_map(|(_, annotation)| match &annotation.kind {
            LayerAnnotationKind::Raw(text) => Some(text.clone()),
            LayerAnnotationKind::Comment(_) => None,
        })
        .collect();
    assert_eq!(
        all_raws.iter().filter(|raw| raw.as_str() == "M107").count(),
        1,
        "fan_max_speed=0% keeps its single M107: {all_raws:?}"
    );
    assert!(all_raws.contains(&"M106 P2 S0".to_string()));
    assert!(all_raws.contains(&"M106 P2 S178".to_string()));
    assert_eq!(
        all_raws
            .iter()
            .filter(|raw| raw.as_str() == "M106 P2 S0")
            .count(),
        2,
        "layer 0 S0 plus the trailing S0: {all_raws:?}"
    );
}

// ---------------------------------------------------------------------------
// AC-N1 wrong key types
// ---------------------------------------------------------------------------

#[test]
fn rejects_wrong_key_types() {
    let views = vec![view(
        0,
        vec![entity(1, ExtrusionRole::OuterWall, plain_points())],
    )];
    let mut fields = base_fields();
    fields.insert(
        "overhang_fan_threshold".to_string(),
        ConfigValue::String("40%".to_string()),
    );
    assert!(
        PartCooling::from_config(&ConfigView::from_map(fields.clone())).is_err(),
        "invalid overhang_fan_threshold value must be rejected"
    );
    fields.insert(
        "overhang_fan_threshold".to_string(),
        ConfigValue::String("95%".to_string()),
    );
    fields.insert(
        "auxiliary_fan".to_string(),
        ConfigValue::String("yes".to_string()),
    );
    assert!(
        PartCooling::from_config(&ConfigView::from_map(fields)).is_err(),
        "auxiliary_fan = String(\"yes\") must be rejected"
    );
    let _ = views;
}

// ---------------------------------------------------------------------------
// AC-N2 no spurious commands
// ---------------------------------------------------------------------------

#[test]
fn no_commands_when_requests_inactive() {
    let mut points_with_distances = plain_points();
    points_with_distances[0].overhang_distance_mm = Some(0.0);
    points_with_distances[1].overhang_distance_mm = Some(0.0);
    let mut bridge_points = plain_points();
    bridge_points[0].overhang_distance_mm = Some(0.3);
    bridge_points[1].overhang_distance_mm = Some(0.3);
    let views = vec![view(
        1,
        vec![
            entity(1, ExtrusionRole::BridgeInfill, bridge_points.clone()),
            entity(2, ExtrusionRole::InternalBridgeInfill, bridge_points),
            entity(3, ExtrusionRole::OuterWall, points_with_distances),
        ],
    )];

    // enable_overhang_bridge_fan = false: every request inactive -> zero
    // point_annotations.
    let mut pairs = base40_pairs();
    pairs.push(("enable_overhang_bridge_fan", ConfigValue::Bool(false)));
    let output = run(&pairs, &views);
    assert!(
        output.point_annotations().is_empty(),
        "no point annotation may be emitted with the feature disabled: {:?}",
        output.point_annotations()
    );

    // Enabled but every control false (overhang 40 == base 40, internal
    // copied, supp/ironing -1): no annotation repeats the current percent.
    let mut pairs = base40_pairs();
    pairs.push(("overhang_fan_speed", ConfigValue::Int(40)));
    let output = run(&pairs, &views);
    assert!(
        output.point_annotations().is_empty(),
        "no annotation may repeat the current base percent: {:?}",
        output.point_annotations()
    );
}
