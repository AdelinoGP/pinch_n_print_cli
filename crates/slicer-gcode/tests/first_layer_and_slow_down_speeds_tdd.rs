#![allow(missing_docs)]

//! Packet `orca-feature-gaps_37`: canonical first-layer extrusion speeds, the
//! `slow_down_layers` linear ramp (`GCode::_extrude`, `GCode.cpp`), and
//! first-layer travel speed (`GCodeWriter.cpp`).
//!
//! Every expected `F` token is hand-derived from the cited canonical formulas
//! (`GCode.cpp::_extrude`, `libslic3r.h::lerp`, `GCodeWriter.cpp`) — never from
//! calling the emitter to produce its own oracle.

use std::collections::{BTreeMap, HashMap};

use slicer_config::{
    assemble_registry, resolve_scope_stack, ConfigScope, ExpansionContext, HostChannels,
    ResolutionError, ResolutionTarget, ScopeDelta, ScopedConfig,
};
use slicer_gcode::{reconcile_finalization_travel, DefaultGCodeEmitter, GCodeEmitter};
use slicer_ir::{
    ConfigResolutionError, ConfigValue, ExtrusionPath3D, ExtrusionRole, FeedrateConfig,
    GCodeCommand, GCodeIR, LayerCollectionIR, ObjectMesh, Point3WithWidth, PrintEntity, RegionKey,
    ResolvedConfig, TravelMove,
};
use slicer_sdk::test_support::fixtures::{extrusion_path3d_base, print_entity_base};

const WIDTH_MM: f32 = 0.4;
const HEIGHT_MM: f32 = 0.2;
const FLOW: f32 = 1.0;

fn point(x: f32, y: f32, z: f32) -> Point3WithWidth {
    Point3WithWidth {
        x,
        y,
        z,
        width: WIDTH_MM,
        flow_factor: FLOW,
        ..Default::default()
    }
}

fn role_entity(entity_id: u64, role: ExtrusionRole, layer_index: u32, z: f32) -> PrintEntity {
    let y = entity_id as f32 * 0.01;
    PrintEntity {
        entity_id,
        path: ExtrusionPath3D {
            points: vec![point(0.0, y, z), point(10.0, y, z)],
            ..extrusion_path3d_base(role.clone())
        },
        tool_index: 0,
        region_key: RegionKey {
            region_id: entity_id,
            global_layer_index: layer_index,
            object_id: "obj".to_string(),
            variant_chain: Vec::new(),
        },
        ..print_entity_base(role)
    }
}

fn layer_with(
    global_layer_index: u32,
    z: f32,
    ordered_entities: Vec<PrintEntity>,
) -> LayerCollectionIR {
    LayerCollectionIR {
        global_layer_index,
        z,
        ordered_entities,
        ..Default::default()
    }
}

fn config_with(entries: &[(&str, ConfigValue)]) -> ResolvedConfig {
    let mut config = ResolvedConfig::default();
    for (key, value) in entries {
        config.extensions.insert((*key).to_owned(), value.clone());
    }
    config
}

fn emitter_for(feedrate: FeedrateConfig, config: ResolvedConfig) -> DefaultGCodeEmitter {
    DefaultGCodeEmitter::new_with_config("pkt37-test".to_string(), feedrate)
        .with_resolved_config(config)
}

fn role_fs_at_z(gcode_ir: &GCodeIR, z: f32, role: &ExtrusionRole) -> Vec<f32> {
    gcode_ir
        .commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Move {
                f: Some(f),
                z: Some(move_z),
                role: move_role,
                ..
            } if (*move_z - z).abs() < 1e-6 && move_role == role => Some(*f),
            _ => None,
        })
        .collect()
}

fn assert_role_f(gcode_ir: &GCodeIR, z: f32, role: &ExtrusionRole, expected: f32) {
    let fs = role_fs_at_z(gcode_ir, z, role);
    assert_eq!(
        fs.len(),
        2,
        "fixture must emit two moves for {role:?} at z={z}, got {fs:?}"
    );
    assert!(
        fs.iter().all(|f| (*f - expected).abs() < 1e-3),
        "{role:?} at z={z} must emit F{expected}, got {fs:?}"
    );
}

fn travel_fs(gcode_ir: &GCodeIR) -> Vec<f32> {
    gcode_ir
        .commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Move {
                f: Some(f),
                role: ExtrusionRole::Custom(name),
                ..
            } if name == "Travel" => Some(*f),
            _ => None,
        })
        .collect()
}

/// AC-2: first-layer extrusion speed selection with `raft_layers == 0`, plus
/// the layer-1 negative control (base role speeds).
#[test]
fn first_layer_extrusion_speeds_match_canonical_selection() {
    let feedrate = FeedrateConfig {
        initial_layer_speed: 20.0,
        initial_layer_infill_speed: 40.0,
        outer_wall_speed: 60.0,
        inner_wall_speed: 70.0,
        thin_wall_speed: 55.0,
        sparse_infill_speed: 100.0,
        internal_solid_infill_speed: 90.0,
        top_surface_speed: 80.0,
        bottom_surface_speed: 100.0,
        gap_infill_speed: 35.0,
        skirt_speed: 50.0,
        ..Default::default()
    };
    let roles = [
        ExtrusionRole::OuterWall,
        ExtrusionRole::InnerWall,
        ExtrusionRole::ThinWall,
        ExtrusionRole::Brim,
        ExtrusionRole::BottomSolidInfill,
        ExtrusionRole::SparseInfill,
        ExtrusionRole::InternalSolidInfill,
        ExtrusionRole::TopSolidInfill,
        ExtrusionRole::GapFill,
        ExtrusionRole::Skirt,
    ];
    let layer_z = 0.2;
    let entities: Vec<PrintEntity> = roles
        .iter()
        .enumerate()
        .map(|(index, role)| role_entity(index as u64 + 1, role.clone(), 0, layer_z))
        .collect();
    let emitter = emitter_for(feedrate, ResolvedConfig::default());
    let gcode_ir = emitter
        .emit_gcode(&[layer_with(0, layer_z, entities)])
        .expect("first-layer emission must succeed");

    for role in [
        ExtrusionRole::OuterWall,
        ExtrusionRole::InnerWall,
        ExtrusionRole::ThinWall,
        ExtrusionRole::Brim,
    ] {
        assert_role_f(&gcode_ir, layer_z, &role, 1200.0);
    }
    for role in [
        ExtrusionRole::BottomSolidInfill,
        ExtrusionRole::SparseInfill,
        ExtrusionRole::InternalSolidInfill,
        ExtrusionRole::TopSolidInfill,
        ExtrusionRole::GapFill,
    ] {
        assert_role_f(&gcode_ir, layer_z, &role, 2400.0);
    }
    assert_role_f(&gcode_ir, layer_z, &ExtrusionRole::Skirt, 3000.0);

    // Negative control: layer 1 with slow_down_layers = 0 emits each role's
    // own base speed.
    let layer_z = 0.4;
    let entities: Vec<PrintEntity> = roles
        .iter()
        .enumerate()
        .map(|(index, role)| role_entity(index as u64 + 101, role.clone(), 1, layer_z))
        .collect();
    let gcode_ir = emitter
        .emit_gcode(&[layer_with(1, layer_z, entities)])
        .expect("layer-1 emission must succeed");
    for (role, expected) in [
        (ExtrusionRole::OuterWall, 3600.0),
        (ExtrusionRole::InnerWall, 4200.0),
        (ExtrusionRole::ThinWall, 3300.0),
        (ExtrusionRole::Brim, 3000.0),
        (ExtrusionRole::BottomSolidInfill, 6000.0),
        (ExtrusionRole::SparseInfill, 6000.0),
        (ExtrusionRole::InternalSolidInfill, 5400.0),
        (ExtrusionRole::TopSolidInfill, 4800.0),
        (ExtrusionRole::GapFill, 2100.0),
        (ExtrusionRole::Skirt, 3000.0),
    ] {
        assert_role_f(&gcode_ir, layer_z, &role, expected);
    }
}

/// AC-3: `Skirt` with `skirt_speed == 0` keeps the first-layer infill speed
/// (canonical overrides skirt speed only when `skirt_speed > 0.0`).
#[test]
fn first_layer_skirt_with_zero_skirt_speed_keeps_first_layer_infill_speed() {
    let feedrate = FeedrateConfig {
        initial_layer_infill_speed: 35.0,
        skirt_speed: 0.0,
        ..Default::default()
    };
    let layer = layer_with(0, 0.2, vec![role_entity(1, ExtrusionRole::Skirt, 0, 0.2)]);
    let emitter = emitter_for(feedrate, ResolvedConfig::default());
    let gcode_ir = emitter.emit_gcode(&[layer]).expect("emission must succeed");
    assert_role_f(&gcode_ir, 0.2, &ExtrusionRole::Skirt, 2100.0);
}

/// AC-4: the master gate is `slow_down_layers > 1`; `0` and `1` emit identical
/// command streams.
#[test]
fn slow_down_layers_zero_and_one_are_identical() {
    let feedrate = FeedrateConfig {
        initial_layer_speed: 15.0,
        outer_wall_speed: 60.0,
        initial_layer_infill_speed: 25.0,
        sparse_infill_speed: 100.0,
        ..Default::default()
    };
    let mut layers = Vec::new();
    for layer_index in 0..=2u32 {
        let z = 0.2 + 0.2 * layer_index as f32;
        layers.push(layer_with(
            layer_index,
            z,
            vec![
                role_entity(
                    layer_index as u64 * 2 + 1,
                    ExtrusionRole::OuterWall,
                    layer_index,
                    z,
                ),
                role_entity(
                    layer_index as u64 * 2 + 2,
                    ExtrusionRole::SparseInfill,
                    layer_index,
                    z,
                ),
            ],
        ));
    }
    let emitter_zero = emitter_for(
        feedrate.clone(),
        config_with(&[("slow_down_layers", ConfigValue::Int(0))]),
    );
    let emitter_one = emitter_for(
        feedrate,
        config_with(&[("slow_down_layers", ConfigValue::Int(1))]),
    );
    let gcode_zero = emitter_zero
        .emit_gcode(&layers)
        .expect("slow_down_layers=0 emission must succeed");
    let gcode_one = emitter_one
        .emit_gcode(&layers)
        .expect("slow_down_layers=1 emission must succeed");
    assert_eq!(
        gcode_zero.commands, gcode_one.commands,
        "slow_down_layers 0 and 1 must be byte-identical command streams"
    );
    // Spot-check the shared stream's literal F values.
    assert_role_f(&gcode_zero, 0.2, &ExtrusionRole::OuterWall, 900.0);
    assert_role_f(&gcode_zero, 0.2, &ExtrusionRole::SparseInfill, 1500.0);
    assert_role_f(&gcode_zero, 0.4, &ExtrusionRole::OuterWall, 3600.0);
    assert_role_f(&gcode_zero, 0.4, &ExtrusionRole::SparseInfill, 6000.0);
    assert_role_f(&gcode_zero, 0.6, &ExtrusionRole::OuterWall, 3600.0);
    assert_role_f(&gcode_zero, 0.6, &ExtrusionRole::SparseInfill, 6000.0);
}

/// AC-5: the `slow_down_layers` linear ramp arithmetic in `f64` and `E`
/// conservation.
#[test]
fn slow_down_layers_linear_ramp_matches_lerp_and_conserves_e() {
    let feedrate = FeedrateConfig {
        initial_layer_speed: 10.0,
        outer_wall_speed: 50.0,
        initial_layer_infill_speed: 20.0,
        sparse_infill_speed: 100.0,
        ..Default::default()
    };
    let mut layers = Vec::new();
    for layer_index in 0..=4u32 {
        let z = 0.2 + 0.2 * layer_index as f32;
        layers.push(layer_with(
            layer_index,
            z,
            vec![
                role_entity(
                    layer_index as u64 * 2 + 1,
                    ExtrusionRole::OuterWall,
                    layer_index,
                    z,
                ),
                role_entity(
                    layer_index as u64 * 2 + 2,
                    ExtrusionRole::SparseInfill,
                    layer_index,
                    z,
                ),
            ],
        ));
    }
    let gcode_ramp = emitter_for(
        feedrate.clone(),
        config_with(&[("slow_down_layers", ConfigValue::Int(4))]),
    )
    .emit_gcode(&layers)
    .expect("ramped emission must succeed");
    let gcode_flat = emitter_for(
        feedrate,
        config_with(&[("slow_down_layers", ConfigValue::Int(0))]),
    )
    .emit_gcode(&layers)
    .expect("flat emission must succeed");

    // Hand-derived lerp(first, role, layer / 4) values.
    for (layer_index, outer_f, sparse_f) in [
        (0u32, 600.0, 1200.0),
        (1, 1200.0, 2400.0),
        (2, 1800.0, 3600.0),
        (3, 2400.0, 4800.0),
        (4, 3000.0, 6000.0),
    ] {
        let z = 0.2 + 0.2 * layer_index as f32;
        assert_role_f(&gcode_ramp, z, &ExtrusionRole::OuterWall, outer_f);
        assert_role_f(&gcode_ramp, z, &ExtrusionRole::SparseInfill, sparse_f);
    }

    let e_values = |gcode_ir: &GCodeIR| -> Vec<f32> {
        gcode_ir
            .commands
            .iter()
            .filter_map(|command| match command {
                GCodeCommand::Move { e: Some(e), .. } => Some(*e),
                _ => None,
            })
            .collect()
    };
    let ramp_e = e_values(&gcode_ramp);
    let flat_e = e_values(&gcode_flat);
    assert!(!ramp_e.is_empty(), "ramp fixture must extrude non-empty E");
    assert_eq!(
        ramp_e, flat_e,
        "speed changes must not alter extruded E (conservation)"
    );
}

/// AC-6: never-slow guard (`if first_layer_speed < speed`).
#[test]
fn never_slow_guard_does_not_raise_role_speed_toward_faster_first_layer() {
    let feedrate = FeedrateConfig {
        initial_layer_speed: 80.0,
        outer_wall_speed: 60.0,
        initial_layer_infill_speed: 25.0,
        gap_infill_speed: 20.0,
        ..Default::default()
    };
    let mut layers = Vec::new();
    for layer_index in 0..=2u32 {
        let z = 0.2 + 0.2 * layer_index as f32;
        layers.push(layer_with(
            layer_index,
            z,
            vec![
                role_entity(
                    layer_index as u64 * 2 + 1,
                    ExtrusionRole::OuterWall,
                    layer_index,
                    z,
                ),
                role_entity(
                    layer_index as u64 * 2 + 2,
                    ExtrusionRole::GapFill,
                    layer_index,
                    z,
                ),
            ],
        ));
    }
    let gcode_ir = emitter_for(
        feedrate,
        config_with(&[("slow_down_layers", ConfigValue::Int(3))]),
    )
    .emit_gcode(&layers)
    .expect("never-slow emission must succeed");

    assert_role_f(&gcode_ir, 0.2, &ExtrusionRole::OuterWall, 4800.0);
    assert_role_f(&gcode_ir, 0.2, &ExtrusionRole::GapFill, 1500.0);
    for z in [0.4, 0.6] {
        assert_role_f(&gcode_ir, z, &ExtrusionRole::OuterWall, 3600.0);
        assert_role_f(&gcode_ir, z, &ExtrusionRole::GapFill, 1200.0);
    }
}

/// AC-7: the blend ratio bypasses the ADR-0052 speed-factor clamp.
#[test]
fn deep_blend_bypasses_speed_factor_clamp() {
    let feedrate = FeedrateConfig {
        initial_layer_speed: 2.0,
        outer_wall_speed: 100.0,
        ..Default::default()
    };
    let layers = vec![
        layer_with(
            0,
            0.2,
            vec![role_entity(1, ExtrusionRole::OuterWall, 0, 0.2)],
        ),
        layer_with(
            1,
            0.4,
            vec![role_entity(2, ExtrusionRole::OuterWall, 1, 0.4)],
        ),
    ];
    let gcode_ir = emitter_for(
        feedrate,
        config_with(&[("slow_down_layers", ConfigValue::Int(4))]),
    )
    .emit_gcode(&layers)
    .expect("deep-blend emission must succeed");
    assert_role_f(&gcode_ir, 0.2, &ExtrusionRole::OuterWall, 120.0);
    assert_role_f(&gcode_ir, 0.4, &ExtrusionRole::OuterWall, 1590.0);
}

/// AC-8: raft-prefix offset via `support_raft_layers`.
#[test]
fn raft_layers_offset_slow_down_ramp_and_first_layer_speeds() {
    let feedrate = FeedrateConfig {
        initial_layer_speed: 10.0,
        initial_layer_infill_speed: 20.0,
        outer_wall_speed: 70.0,
        sparse_infill_speed: 80.0,
        initial_layer_travel_speed: 60.0,
        travel_speed: 120.0,
        ..Default::default()
    };
    let mut layers = Vec::new();
    for layer_index in 0..=5u32 {
        let z = 0.2 + 0.2 * layer_index as f32;
        let entity_id = layer_index as u64 + 1;
        let mut layer = layer_with(
            layer_index,
            z,
            vec![
                role_entity(entity_id * 2, ExtrusionRole::OuterWall, layer_index, z),
                role_entity(
                    entity_id * 2 + 1,
                    ExtrusionRole::SparseInfill,
                    layer_index,
                    z,
                ),
            ],
        );
        // exhaustive: fixture pins every TravelMove field.
        layer.travel_moves.push(TravelMove {
            entity_id: entity_id * 2,
            x: Some(5.0),
            y: Some(5.0),
            z: None,
            f: None,
        });
        layers.push(layer);
    }
    let emitter = emitter_for(
        feedrate,
        config_with(&[
            ("slow_down_layers", ConfigValue::Int(3)),
            ("support_raft_layers", ConfigValue::Int(2)),
        ]),
    );
    let gcode_ir = emitter
        .emit_gcode(&layers)
        .expect("raft-offset emission must succeed");

    let expected: [(f32, f32, f32, f32); 6] = [
        // (z, outer F, sparse F, travel F)
        (0.2, 600.0, 1200.0, 3600.0),
        (0.4, 4200.0, 4800.0, 7200.0),
        (0.6, 600.0, 1200.0, 7200.0),
        (0.8, 1800.0, 2400.0, 7200.0),
        (1.0, 3000.0, 3600.0, 7200.0),
        (1.2, 4200.0, 4800.0, 7200.0),
    ];
    for (z, outer_f, sparse_f, _) in expected {
        assert_role_f(&gcode_ir, z, &ExtrusionRole::OuterWall, outer_f);
        assert_role_f(&gcode_ir, z, &ExtrusionRole::SparseInfill, sparse_f);
    }
    let travel = travel_fs(&gcode_ir);
    assert_eq!(
        travel,
        expected.iter().map(|(_, _, _, f)| *f).collect::<Vec<_>>(),
        "each layer's travel move must use its layer-aware travel feedrate"
    );
}

/// AC-9: `BottomSolidInfill` and `Brim` are skipped by the `slow_down_layers`
/// ramp above the first layer.
#[test]
fn bottom_solid_infill_and_brim_skip_ramp_above_first_layer() {
    let feedrate = FeedrateConfig {
        initial_layer_infill_speed: 20.0,
        bottom_surface_speed: 100.0,
        skirt_speed: 50.0,
        ..Default::default()
    };
    let layers = vec![
        layer_with(
            0,
            0.2,
            vec![
                role_entity(1, ExtrusionRole::BottomSolidInfill, 0, 0.2),
                role_entity(2, ExtrusionRole::Brim, 0, 0.2),
            ],
        ),
        layer_with(
            1,
            0.4,
            vec![
                role_entity(3, ExtrusionRole::BottomSolidInfill, 1, 0.4),
                role_entity(4, ExtrusionRole::Brim, 1, 0.4),
            ],
        ),
    ];
    let gcode_ir = emitter_for(
        feedrate,
        config_with(&[("slow_down_layers", ConfigValue::Int(3))]),
    )
    .emit_gcode(&layers)
    .expect("divergence emission must succeed");
    assert_role_f(&gcode_ir, 0.2, &ExtrusionRole::BottomSolidInfill, 1200.0);
    assert_role_f(&gcode_ir, 0.2, &ExtrusionRole::Brim, 1800.0);
    assert_role_f(&gcode_ir, 0.4, &ExtrusionRole::BottomSolidInfill, 6000.0);
    assert_role_f(&gcode_ir, 0.4, &ExtrusionRole::Brim, 3000.0);
}

/// AC-10: ADR-0072 volumetric AUTO resolution runs before first-layer and
/// `slow_down_layers` speed adjustment.
#[test]
fn volumetric_auto_speed_resolves_before_first_layer_and_ramp() {
    let feedrate = FeedrateConfig {
        outer_wall_speed: 0.0,
        initial_layer_speed: 20.0,
        ..Default::default()
    };
    let mut config = ResolvedConfig {
        initial_layer_print_height: f64::from(HEIGHT_MM),
        ..Default::default()
    };
    config.extensions.insert(
        "filament_max_volumetric_speed".to_owned(),
        ConfigValue::Float(8.0),
    );
    config
        .extensions
        .insert("slow_down_layers".to_owned(), ConfigValue::Int(4));
    let mut layers = Vec::new();
    for layer_index in 0..=4u32 {
        let z = 0.2 + 0.2 * layer_index as f32;
        layers.push(layer_with(
            layer_index,
            z,
            vec![role_entity(
                layer_index as u64 + 1,
                ExtrusionRole::OuterWall,
                layer_index,
                z,
            )],
        ));
    }
    let gcode_ir = emitter_for(feedrate, config)
        .emit_gcode(&layers)
        .expect("automatic-speed emission must succeed");
    // 8.0 / (0.4 * 0.2 * 1.0) = 100 mm/s auto speed.
    assert_role_f(&gcode_ir, 0.2, &ExtrusionRole::OuterWall, 1200.0);
    // lerp(20, 100, 0.25) = 40 mm/s.
    assert_role_f(&gcode_ir, 0.4, &ExtrusionRole::OuterWall, 2400.0);
    assert_role_f(&gcode_ir, 1.0, &ExtrusionRole::OuterWall, 6000.0);
}

fn travel_fixture_layer(layer_index: u32, z: f32) -> LayerCollectionIR {
    let first = role_entity(1, ExtrusionRole::OuterWall, layer_index, z);
    let second = role_entity(2, ExtrusionRole::OuterWall, layer_index, z);
    let mut layer = layer_with(layer_index, z, vec![first, second]);
    layer.z_hops.push(slicer_ir::ZHop {
        after_entity_index: 0,
        hop_height: 0.4,
    });
    // exhaustive: fixture pins every TravelMove field.
    layer.travel_moves.push(TravelMove {
        entity_id: 1,
        x: Some(5.0),
        y: Some(5.0),
        z: None,
        f: None,
    });
    // exhaustive: fixture pins every TravelMove field.
    layer.travel_moves.push(TravelMove {
        entity_id: 2,
        x: Some(8.0),
        y: Some(8.0),
        z: None,
        f: Some(1234.0),
    });
    layer
}

/// AC-11: `initial_layer_travel_speed` across layer-0 travel sites, including
/// reconciled finalization travels, the explicit-`f` preserve rule, and `%`
/// spelling through `FeedrateConfig::from_raw_config`.
#[test]
fn initial_layer_travel_speed_applies_to_all_layer_zero_travel_sites() {
    let feedrate = FeedrateConfig {
        initial_layer_travel_speed: 60.0,
        travel_speed: 150.0,
        ..Default::default()
    };
    let emitter = emitter_for(feedrate, ResolvedConfig::default());
    for (layer_index, z, expected) in [(0u32, 0.2f32, 3600.0f32), (1, 0.4, 9000.0)] {
        let layer = travel_fixture_layer(layer_index, z);
        let gcode_ir = emitter.emit_gcode(&[layer]).expect("emission must succeed");
        let travel = travel_fs(&gcode_ir);
        assert_eq!(
            travel,
            vec![expected, expected, expected, 1234.0],
            "layer {layer_index}: z-hop up, travel fallback, z-hop down use the \
             layer travel speed; explicit f is preserved"
        );
    }

    // Reconciled skirt->wall travel through the layer-aware trait method.
    for (layer_index, z, expected) in [(0u32, 0.2f32, 3600.0f32), (1, 0.4, 9000.0)] {
        let mut layer = layer_with(
            layer_index,
            z,
            vec![
                role_entity(11, ExtrusionRole::Skirt, layer_index, z),
                role_entity(12, ExtrusionRole::OuterWall, layer_index, z),
            ],
        );
        let travel_f = emitter.travel_feedrate_for_layer_mm_per_min(layer_index);
        reconcile_finalization_travel(&mut layer, travel_f);
        assert_eq!(
            layer.travel_moves.len(),
            1,
            "skirt->wall reconcile must insert one travel move"
        );
        let gcode_ir = emitter.emit_gcode(&[layer]).expect("emission must succeed");
        assert_eq!(travel_fs(&gcode_ir), vec![expected]);
    }

    // Percent spelling resolves over travel_speed: 50% of 160 = 80 mm/s.
    let raw: HashMap<String, ConfigValue> = HashMap::from([
        (
            "initial_layer_travel_speed".to_owned(),
            ConfigValue::FloatOrPercent {
                value: 50.0,
                is_percent: true,
            },
        ),
        ("travel_speed".to_owned(), ConfigValue::Float(160.0)),
    ]);
    let percent_emitter = emitter_for(
        FeedrateConfig::from_raw_config(&raw),
        ResolvedConfig::default(),
    );
    for (layer_index, z, expected) in [(0u32, 0.2f32, 4800.0f32), (1, 0.4, 9600.0)] {
        let mut layer = layer_with(
            layer_index,
            z,
            vec![role_entity(21, ExtrusionRole::OuterWall, layer_index, z)],
        );
        // exhaustive: fixture pins every TravelMove field.
        layer.travel_moves.push(TravelMove {
            entity_id: 21,
            x: Some(4.0),
            y: Some(4.0),
            z: None,
            f: None,
        });
        let gcode_ir = percent_emitter
            .emit_gcode(&[layer])
            .expect("percent emission must succeed");
        assert_eq!(travel_fs(&gcode_ir), vec![expected]);
    }
}

/// AC-12: by-object emission gives each instance's layer 0 first-layer speeds
/// and leaves the inter-object transition on `travel_speed`.
#[test]
fn by_object_emission_applies_layer_zero_speeds_per_instance() {
    let feedrate = FeedrateConfig {
        initial_layer_speed: 20.0,
        outer_wall_speed: 60.0,
        initial_layer_travel_speed: 30.0,
        travel_speed: 150.0,
        ..Default::default()
    };
    let config = config_with(&[(
        "print_sequence",
        ConfigValue::String("by object".to_owned()),
    )]);
    let emitter = emitter_for(feedrate, config);

    let row0_z = 0.2;
    let row1_z = 0.4;
    let mut layer0 = layer_with(
        0,
        row0_z,
        vec![
            role_entity(1, ExtrusionRole::OuterWall, 0, row0_z),
            role_entity(2, ExtrusionRole::OuterWall, 0, row0_z),
        ],
    );
    // Assign each row entity to its owning instance.
    layer0.ordered_entities[0].region_key.object_id = "obj-a".to_string();
    layer0.ordered_entities[1].region_key.object_id = "obj-b".to_string();
    // exhaustive: fixture pins every TravelMove field.
    layer0.travel_moves.push(TravelMove {
        entity_id: 1,
        x: Some(3.0),
        y: Some(3.0),
        z: None,
        f: None,
    });
    // exhaustive: fixture pins every TravelMove field.
    layer0.travel_moves.push(TravelMove {
        entity_id: 2,
        x: Some(6.0),
        y: Some(6.0),
        z: None,
        f: None,
    });

    let mut layer1 = layer_with(
        1,
        row1_z,
        vec![
            role_entity(3, ExtrusionRole::OuterWall, 1, row1_z),
            role_entity(4, ExtrusionRole::OuterWall, 1, row1_z),
        ],
    );
    layer1.ordered_entities[0].region_key.object_id = "obj-a".to_string();
    layer1.ordered_entities[1].region_key.object_id = "obj-b".to_string();
    // exhaustive: fixture pins every TravelMove field.
    layer1.travel_moves.push(TravelMove {
        entity_id: 3,
        x: Some(9.0),
        y: Some(9.0),
        z: None,
        f: None,
    });
    // exhaustive: fixture pins every TravelMove field.
    layer1.travel_moves.push(TravelMove {
        entity_id: 4,
        x: Some(12.0),
        y: Some(12.0),
        z: None,
        f: None,
    });

    let objects = vec![
        ObjectMesh {
            id: "obj-a".to_string(),
            ..Default::default()
        },
        ObjectMesh {
            id: "obj-b".to_string(),
            ..Default::default()
        },
    ];
    let gcode_ir = emitter
        .emit_gcode_for(&[layer0, layer1], &objects)
        .expect("by-object emission must succeed");

    let outer_fs: Vec<f32> = gcode_ir
        .commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Move {
                f: Some(f),
                role: ExtrusionRole::OuterWall,
                ..
            } => Some(*f),
            _ => None,
        })
        .collect();
    assert_eq!(
        outer_fs.iter().filter(|f| **f == 1200.0).count(),
        4,
        "both objects' layer 0 must emit initial_layer_speed F1200: {outer_fs:?}"
    );
    assert_eq!(
        outer_fs.iter().filter(|f| **f == 3600.0).count(),
        4,
        "both objects' layer 1 must emit outer_wall_speed F3600: {outer_fs:?}"
    );

    let marker = gcode_ir
        .commands
        .iter()
        .position(
            |command| matches!(command, GCodeCommand::Raw { text } if text == ";OBJECT:obj-b"),
        )
        .expect("stream must contain ;OBJECT:obj-b");
    let travel_before: Vec<f32> = gcode_ir.commands[..marker]
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Move {
                f: Some(f),
                role: ExtrusionRole::Custom(name),
                ..
            } if name == "Travel" => Some(*f),
            _ => None,
        })
        .collect();
    assert_eq!(
        travel_before,
        vec![1800.0, 9000.0, 9000.0, 9000.0],
        "object A layer 0 travel F1800, layer 1 travel F9000, then transition lift/XY F9000"
    );
    let travel_after: Vec<f32> = gcode_ir.commands[marker..]
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Move {
                f: Some(f),
                role: ExtrusionRole::Custom(name),
                ..
            } if name == "Travel" => Some(*f),
            _ => None,
        })
        .collect();
    assert_eq!(
        travel_after,
        vec![1800.0, 9000.0],
        "object B layer 0 travel F1800, layer 1 travel F9000"
    );
}

fn live_registry() -> slicer_config::ConfigSchemaRegistry {
    assemble_registry(&[], &HostChannels::from_live())
        .expect("static host channels must assemble")
        .registry
}

fn scoped_single(key: &str, value: ConfigValue) -> ScopedConfig {
    ScopedConfig {
        deltas: BTreeMap::from([(
            ConfigScope::Global,
            ScopeDelta {
                values: BTreeMap::from([(key.to_owned(), value)]),
            },
        )]),
        ..ScopedConfig::default()
    }
}

fn expansion() -> ExpansionContext {
    ExpansionContext {
        nozzle_diameter_mm: f64::from(WIDTH_MM),
        ..ExpansionContext::default()
    }
}

/// AC-N1: `slow_down_layers` registry validation rejects negative and
/// non-integer spellings, while the default seeds 0 and Int(3) resolves.
#[test]
fn slow_down_layers_registry_rejects_invalid_values_and_resolves_valid_ones() {
    let registry = live_registry();
    let entry = registry
        .entry("slow_down_layers")
        .expect("live registry must declare slow_down_layers");
    assert_eq!(entry.field_type, "int");
    assert_eq!(entry.default.as_deref(), Some("0"));
    assert_eq!(entry.min, Some(0.0));
    assert_eq!(entry.max, None);
    assert!(!entry.omit_from_config_block);
    assert_eq!(entry.vector_scope, slicer_ir::VectorScope::None);
    assert_eq!(
        entry.denied_scopes,
        [
            "object",
            "layer_range",
            "modifier",
            "paint_semantic",
            "extruder",
            "tool"
        ]
    );

    let target = ResolutionTarget::default();
    let default_resolved =
        resolve_scope_stack(&registry, &ScopedConfig::default(), &target, &expansion())
            .expect("empty source must resolve host defaults");
    assert_eq!(default_resolved.slow_down_layers(), 0);
    assert_eq!(
        default_resolved.extensions.get("slow_down_layers"),
        Some(&ConfigValue::Int(0)),
        "the registry default must seed slow_down_layers = 0 into extensions"
    );

    let valid = resolve_scope_stack(
        &registry,
        &scoped_single("slow_down_layers", ConfigValue::Int(3)),
        &target,
        &expansion(),
    )
    .expect("slow_down_layers = 3 must resolve");
    assert_eq!(valid.slow_down_layers(), 3);
    assert_eq!(
        valid.extensions.get("slow_down_layers"),
        Some(&ConfigValue::Int(3))
    );

    let error = resolve_scope_stack(
        &registry,
        &scoped_single("slow_down_layers", ConfigValue::Int(-1)),
        &target,
        &expansion(),
    )
    .expect_err("slow_down_layers = -1 must be rejected by min = 0");
    assert!(
        matches!(
            error,
            ResolutionError::Application(ConfigResolutionError::OutOfRange {
                ref key,
                ..
            }) if key == "slow_down_layers"
        ),
        "Int(-1) must fail as OutOfRange naming slow_down_layers, got {error:?}"
    );

    for (label, value) in [
        ("Float(2.5)", ConfigValue::Float(2.5)),
        ("String(\"3\")", ConfigValue::String("3".to_owned())),
        ("Bool(true)", ConfigValue::Bool(true)),
    ] {
        let error = resolve_scope_stack(
            &registry,
            &scoped_single("slow_down_layers", value),
            &target,
            &expansion(),
        )
        .expect_err("non-integer slow_down_layers spelling must be rejected");
        assert!(
            matches!(
                error,
                ResolutionError::Application(ConfigResolutionError::TypeMismatch {
                    ref key,
                    ..
                }) if key == "slow_down_layers"
            ),
            "{label} must fail as TypeMismatch naming slow_down_layers, got {error:?}"
        );
    }
}
