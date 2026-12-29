#![allow(missing_docs)]

//! Packet `orca-feature-gaps_28` (P48): resonance avoidance feedrate
//! adjustment at parity with canonical `GCode::_extrude` (`GCode.cpp`).
//!
//! Every expected `F` token is hand-derived from the canonical arithmetic
//! (`70` / `120` mm/s defaults, midpoint `95`; lower half clamps via
//! `std::min(speed, min)`, upper half boosts to `max`, above-max bypasses,
//! non-`OuterWall` roles are untouched) — never from calling the emitter to
//! produce its own oracle.

use std::collections::BTreeMap;

use slicer_config::{
    assemble_registry, resolve_scope_stack, ConfigScope, ExpansionContext, HostChannels,
    ResolutionError, ResolutionTarget, ScopeDelta, ScopedConfig,
};
use slicer_gcode::{DefaultGCodeEmitter, GCodeEmitError, GCodeEmitter};
use slicer_ir::config_schema::VectorScope;
use slicer_ir::resolved_config::{HOST_RUNTIME_KEYS, SCOPE_PRINT, WHOLE_PRINT_ONLY_SCOPES};
use slicer_ir::{
    ConfigResolutionError, ConfigValue, ExtrusionPath3D, ExtrusionRole, FeedrateConfig,
    GCodeCommand, GCodeIR, LayerCollectionIR, Point3WithWidth, PrintEntity, RegionKey,
    ResolvedConfig,
};
use slicer_sdk::test_support::fixtures::{extrusion_path3d_base, print_entity_base};

const WIDTH_MM: f32 = 0.4;
const HEIGHT_MM: f32 = 0.2;

fn point(x: f32, y: f32, z: f32) -> Point3WithWidth {
    Point3WithWidth {
        x,
        y,
        z,
        width: WIDTH_MM,
        flow_factor: 1.0,
        ..Default::default()
    }
}

fn role_entity(
    entity_id: u64,
    role: ExtrusionRole,
    layer_index: u32,
    speed_factor: f32,
    y: f32,
) -> PrintEntity {
    let z = HEIGHT_MM * (layer_index + 1) as f32;
    PrintEntity {
        entity_id,
        path: ExtrusionPath3D {
            points: vec![point(0.0, y, z), point(10.0, y, z)],
            speed_factor,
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

fn layer_with_entities(layer_index: u32, entities: Vec<PrintEntity>) -> LayerCollectionIR {
    LayerCollectionIR {
        global_layer_index: layer_index,
        z: HEIGHT_MM * (layer_index + 1) as f32,
        ordered_entities: entities,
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

fn resonance_config(enabled: bool, min: f32, max: f32) -> ResolvedConfig {
    config_with(&[
        ("resonance_avoidance", ConfigValue::Bool(enabled)),
        (
            "min_resonance_avoidance_speed",
            ConfigValue::Float(f64::from(min)),
        ),
        (
            "max_resonance_avoidance_speed",
            ConfigValue::Float(f64::from(max)),
        ),
    ])
}

fn emitter_for(feedrate: FeedrateConfig, config: ResolvedConfig) -> DefaultGCodeEmitter {
    DefaultGCodeEmitter::new_with_config("pkt28-test".to_string(), feedrate)
        .with_resolved_config(config)
}

fn emitted_role_feedrates(gcode: &GCodeIR, role: &ExtrusionRole) -> Vec<f32> {
    let feedrates: Vec<f32> = gcode
        .commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Move {
                f: Some(f),
                role: move_role,
                ..
            } if move_role == role => Some(*f),
            _ => None,
        })
        .collect();
    assert!(
        !feedrates.is_empty(),
        "fixture must emit at least one {role:?} move"
    );
    feedrates
}

fn assert_role_feedrate(gcode: &GCodeIR, role: &ExtrusionRole, expected: f32) {
    let feedrates = emitted_role_feedrates(gcode, role);
    assert!(
        feedrates.iter().all(|f| (*f - expected).abs() < 1e-3),
        "{role:?} must emit F{expected}, got {feedrates:?}"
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

fn sample_outer_wall_layer() -> LayerCollectionIR {
    layer_with_entities(
        1,
        vec![role_entity(1, ExtrusionRole::OuterWall, 1, 1.0, 0.0)],
    )
}

/// AC-1: the three keys are declared as scalar-global host keys with canonical
/// types/defaults, whole-print-only denied scopes, extension accessors, and
/// registry seeding.
#[test]
fn schema_declares_three_keys() {
    let expected = [
        (
            "resonance_avoidance",
            "bool",
            "false",
            None,
            ConfigValue::Bool(false),
        ),
        (
            "min_resonance_avoidance_speed",
            "float",
            "70.0",
            Some(0.0),
            ConfigValue::Float(70.0),
        ),
        (
            "max_resonance_avoidance_speed",
            "float",
            "120.0",
            Some(0.0),
            ConfigValue::Float(120.0),
        ),
    ];
    let registry = live_registry();
    for (key, field_type, default, min, seeded) in expected {
        let row = HOST_RUNTIME_KEYS
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
        assert_eq!(row.field_type, field_type, "{key} field_type");
        assert_eq!(row.scope, SCOPE_PRINT, "{key} scope");
        assert_eq!(row.default, Some(default), "{key} default");
        assert_eq!(row.meta.min, min, "{key} min bound");
        assert_eq!(row.meta.max, None, "{key} max bound");
        assert_eq!(
            row.denied_scopes, WHOLE_PRINT_ONLY_SCOPES,
            "{key} must carry whole-print-only denied scopes"
        );
        assert_eq!(row.vector_scope, VectorScope::None, "{key} vector scope");
        assert!(!row.selector, "{key} is not a selector");
        assert!(
            !row.meta.omit_from_config_block,
            "{key} must remain in CONFIG_BLOCK"
        );

        let entry = registry
            .entry(key)
            .unwrap_or_else(|| panic!("assembled registry must include {key}"));
        assert_eq!(entry.field_type, field_type, "{key} registry type");
        assert_eq!(
            entry.default.as_deref(),
            Some(default),
            "{key} registry default"
        );
        assert_eq!(entry.min, min, "{key} registry min");
        assert_eq!(entry.max, None, "{key} registry max");
        assert_eq!(
            entry.denied_scopes, WHOLE_PRINT_ONLY_SCOPES,
            "{key} registry denied scopes"
        );

        let target = ResolutionTarget::default();
        let resolved =
            resolve_scope_stack(&registry, &ScopedConfig::default(), &target, &expansion())
                .expect("empty source must resolve host defaults");
        assert_eq!(
            resolved.extensions.get(key),
            Some(&seeded),
            "registry default must seed {key} into extensions"
        );
    }

    let defaults = ResolvedConfig::default();
    assert!(!defaults.resonance_avoidance().expect("default bool"));
    assert_eq!(
        defaults
            .min_resonance_avoidance_speed()
            .expect("default min"),
        70.0
    );
    assert_eq!(
        defaults
            .max_resonance_avoidance_speed()
            .expect("default max"),
        120.0
    );
    assert_eq!(
        defaults.resonance_avoidance_speeds().expect("default band"),
        (70.0, 120.0)
    );

    let configured = resonance_config(true, 65.0, 110.0);
    assert!(configured.resonance_avoidance().expect("configured bool"));
    assert_eq!(
        configured
            .resonance_avoidance_speeds()
            .expect("configured band"),
        (65.0, 110.0)
    );
}

/// AC-2: with the default config (`resonance_avoidance = false`) an OuterWall
/// emission is byte-identical to an explicit-off configuration and keeps the
/// pre-packet `outer_wall_speed * 60` feedrate.
#[test]
fn default_path_is_identity() {
    let feedrate = FeedrateConfig {
        outer_wall_speed: 80.0,
        sparse_infill_speed: 100.0,
        ..Default::default()
    };
    let layer = layer_with_entities(
        1,
        vec![
            role_entity(1, ExtrusionRole::OuterWall, 1, 1.0, 0.0),
            role_entity(2, ExtrusionRole::SparseInfill, 1, 1.0, 1.0),
        ],
    );
    let default_emitter = emitter_for(feedrate.clone(), ResolvedConfig::default());
    let explicit_off_emitter = emitter_for(feedrate, resonance_config(false, 70.0, 120.0));

    let default_gcode = default_emitter
        .emit_gcode(std::slice::from_ref(&layer))
        .expect("default emission must succeed");
    let explicit_off_gcode = explicit_off_emitter
        .emit_gcode(std::slice::from_ref(&layer))
        .expect("explicit-off emission must succeed");

    assert_eq!(
        default_gcode.commands, explicit_off_gcode.commands,
        "avoidance off must leave the emitted command stream byte-identical"
    );
    assert_role_feedrate(&default_gcode, &ExtrusionRole::OuterWall, 4800.0);
    assert_role_feedrate(&default_gcode, &ExtrusionRole::SparseInfill, 6000.0);
    assert_eq!(
        default_emitter.resolve_feedrate(&ExtrusionRole::OuterWall, 1.0),
        Some(4800.0),
        "off-by-default resolve_feedrate keeps 80 mm/s = F4800"
    );
}

/// AC-3: an OuterWall move whose factored speed is `80.0` (below the `95.0`
/// midpoint) clamps to `min = 70.0` via `std::min(speed, min)`.
#[test]
fn lower_half_clamps_to_min() {
    let layer = sample_outer_wall_layer();

    // Factored speed 80.0 from the role speed directly.
    let direct_emitter = emitter_for(
        FeedrateConfig {
            outer_wall_speed: 80.0,
            ..Default::default()
        },
        resonance_config(true, 70.0, 120.0),
    );
    let gcode = direct_emitter
        .emit_gcode(std::slice::from_ref(&layer))
        .expect("emission must succeed");
    assert_role_feedrate(&gcode, &ExtrusionRole::OuterWall, 4200.0);
    assert_eq!(
        direct_emitter.resolve_feedrate(&ExtrusionRole::OuterWall, 1.0),
        Some(4200.0),
        "80 mm/s in the lower half clamps to 70 mm/s = F4200"
    );

    // Same factored speed from a per-move speed factor: 160 * 0.5 = 80 mm/s.
    let factored_emitter = emitter_for(
        FeedrateConfig {
            outer_wall_speed: 160.0,
            ..Default::default()
        },
        resonance_config(true, 70.0, 120.0),
    );
    let factored_layer = layer_with_entities(
        1,
        vec![role_entity(1, ExtrusionRole::OuterWall, 1, 0.5, 0.0)],
    );
    let factored_gcode = factored_emitter
        .emit_gcode(&[factored_layer])
        .expect("factored emission must succeed");
    assert_role_feedrate(&factored_gcode, &ExtrusionRole::OuterWall, 4200.0);

    // Below min: `std::min(speed, min)` keeps the slower speed (never raises).
    let below_min_emitter = emitter_for(
        FeedrateConfig {
            outer_wall_speed: 60.0,
            ..Default::default()
        },
        resonance_config(true, 70.0, 120.0),
    );
    let below_gcode = below_min_emitter
        .emit_gcode(std::slice::from_ref(&layer))
        .expect("below-min emission must succeed");
    assert_role_feedrate(&below_gcode, &ExtrusionRole::OuterWall, 3600.0);
}

/// AC-4: an OuterWall move whose factored speed is `100.0` (upper half,
/// at/above the `95.0` midpoint) boosts to `max = 120.0`.
#[test]
fn upper_half_boosts_to_max() {
    let layer = sample_outer_wall_layer();
    let direct_emitter = emitter_for(
        FeedrateConfig {
            outer_wall_speed: 100.0,
            ..Default::default()
        },
        resonance_config(true, 70.0, 120.0),
    );
    let gcode = direct_emitter
        .emit_gcode(std::slice::from_ref(&layer))
        .expect("emission must succeed");
    assert_role_feedrate(&gcode, &ExtrusionRole::OuterWall, 7200.0);
    assert_eq!(
        direct_emitter.resolve_feedrate(&ExtrusionRole::OuterWall, 1.0),
        Some(7200.0),
        "100 mm/s in the upper half boosts to 120 mm/s = F7200"
    );

    // Same factored speed from a per-move speed factor: 200 * 0.5 = 100 mm/s.
    let factored_emitter = emitter_for(
        FeedrateConfig {
            outer_wall_speed: 200.0,
            ..Default::default()
        },
        resonance_config(true, 70.0, 120.0),
    );
    let factored_layer = layer_with_entities(
        1,
        vec![role_entity(1, ExtrusionRole::OuterWall, 1, 0.5, 0.0)],
    );
    let factored_gcode = factored_emitter
        .emit_gcode(&[factored_layer])
        .expect("factored emission must succeed");
    assert_role_feedrate(&factored_gcode, &ExtrusionRole::OuterWall, 7200.0);
}

/// Exact midpoint boundary: `speed == min + (max - min) / 2` (`95.0`) takes
/// the upper arm (canonical strict `<`), while `94.5` takes the lower arm.
#[test]
fn midpoint_boundary_takes_max_arm() {
    let layer = sample_outer_wall_layer();
    let boundary_emitter = emitter_for(
        FeedrateConfig {
            outer_wall_speed: 95.0,
            ..Default::default()
        },
        resonance_config(true, 70.0, 120.0),
    );
    let boundary_gcode = boundary_emitter
        .emit_gcode(std::slice::from_ref(&layer))
        .expect("boundary emission must succeed");
    assert_role_feedrate(&boundary_gcode, &ExtrusionRole::OuterWall, 7200.0);

    let just_below_emitter = emitter_for(
        FeedrateConfig {
            outer_wall_speed: 94.5,
            ..Default::default()
        },
        resonance_config(true, 70.0, 120.0),
    );
    let just_below_gcode = just_below_emitter
        .emit_gcode(std::slice::from_ref(&layer))
        .expect("just-below emission must succeed");
    assert_role_feedrate(&just_below_gcode, &ExtrusionRole::OuterWall, 4200.0);
}

/// AC-5: an OuterWall move whose factored speed is `130.0` (above `max = 120`)
/// is emitted unchanged.
#[test]
fn above_max_disables_avoidance() {
    let layer = sample_outer_wall_layer();
    let emitter = emitter_for(
        FeedrateConfig {
            outer_wall_speed: 130.0,
            ..Default::default()
        },
        resonance_config(true, 70.0, 120.0),
    );
    let gcode = emitter
        .emit_gcode(std::slice::from_ref(&layer))
        .expect("emission must succeed");
    assert_role_feedrate(&gcode, &ExtrusionRole::OuterWall, 7800.0);
    assert_eq!(
        emitter.resolve_feedrate(&ExtrusionRole::OuterWall, 1.0),
        Some(7800.0),
        "130 mm/s above max 120 mm/s stays F7800"
    );
}

/// AC-6: non-OuterWall moves are unchanged even when their factored speed
/// falls inside the resonant band, including `RaftInfill` (which shares
/// `outer_wall_speed` as its base) and `Custom("Wipe")`.
#[test]
fn non_outer_wall_unaffected() {
    let feedrate = FeedrateConfig {
        outer_wall_speed: 80.0,
        inner_wall_speed: 100.0,
        sparse_infill_speed: 80.0,
        gap_infill_speed: 80.0,
        wipe_speed: 100.0,
        ..Default::default()
    };
    let emitter = emitter_for(feedrate, resonance_config(true, 70.0, 120.0));
    let layer = layer_with_entities(
        1,
        vec![
            role_entity(1, ExtrusionRole::OuterWall, 1, 1.0, 0.0),
            role_entity(2, ExtrusionRole::InnerWall, 1, 1.0, 1.0),
            role_entity(3, ExtrusionRole::SparseInfill, 1, 1.0, 2.0),
            role_entity(4, ExtrusionRole::GapFill, 1, 1.0, 3.0),
            role_entity(5, ExtrusionRole::RaftInfill, 1, 1.0, 4.0),
        ],
    );
    let gcode = emitter
        .emit_gcode(&[layer])
        .expect("multi-role emission must succeed");

    assert_role_feedrate(&gcode, &ExtrusionRole::OuterWall, 4200.0);
    assert_role_feedrate(&gcode, &ExtrusionRole::InnerWall, 6000.0);
    assert_role_feedrate(&gcode, &ExtrusionRole::SparseInfill, 4800.0);
    assert_role_feedrate(&gcode, &ExtrusionRole::GapFill, 4800.0);
    assert_role_feedrate(&gcode, &ExtrusionRole::RaftInfill, 4800.0);
    assert_eq!(
        emitter.resolve_feedrate(&ExtrusionRole::Custom("Wipe".to_string()), 1.0),
        Some(6000.0),
        "Custom(\"Wipe\") at 100 mm/s must stay F6000"
    );
}

/// AC-N1: negative min/max speeds are rejected both by the production
/// registry resolver (`min = 0`) and by the emitter preflight.
#[test]
fn negative_speed_rejected() {
    let registry = live_registry();
    let target = ResolutionTarget::default();
    for (expected_key, negative) in [
        ("min_resonance_avoidance_speed", -1.0),
        ("max_resonance_avoidance_speed", -1.0),
    ] {
        let error = resolve_scope_stack(
            &registry,
            &scoped_single(expected_key, ConfigValue::Float(negative)),
            &target,
            &expansion(),
        )
        .expect_err("negative resonance speed must be rejected by min = 0");
        assert!(
            matches!(
                error,
                ResolutionError::Application(ConfigResolutionError::OutOfRange {
                    ref key,
                    ..
                }) if key == expected_key
            ),
            "Float(-1.0) for {expected_key} must fail as OutOfRange naming {expected_key}, got {error:?}"
        );
    }

    let layer = sample_outer_wall_layer();
    for (key, min, max) in [
        ("min_resonance_avoidance_speed", -1.0, 120.0),
        ("max_resonance_avoidance_speed", 70.0, -5.0),
    ] {
        let emitter = emitter_for(
            FeedrateConfig {
                outer_wall_speed: 80.0,
                ..Default::default()
            },
            resonance_config(true, min, max),
        );
        let error = emitter
            .emit_gcode(std::slice::from_ref(&layer))
            .expect_err("negative resonance speed must reject the slice");
        match error {
            GCodeEmitError::Config(message) => {
                assert!(
                    message.contains(key),
                    "error must name {key}, got {message:?}"
                );
                assert!(
                    message.contains("outside allowed range"),
                    "error must carry the stable range wording, got {message:?}"
                );
            }
            other => panic!("expected GCodeEmitError::Config naming {key}, got {other:?}"),
        }
    }
}

/// AC-N2: an inverted range (`min = 130 > max = 120`) resolves per-key in the
/// registry but is rejected by the emitter's cross-key validation.
#[test]
fn inverted_range_rejected() {
    let registry = live_registry();
    let target = ResolutionTarget::default();
    let mut scoped = ScopedConfig::default();
    scoped.deltas.insert(
        ConfigScope::Global,
        ScopeDelta {
            values: BTreeMap::from([
                ("resonance_avoidance".to_owned(), ConfigValue::Bool(true)),
                (
                    "min_resonance_avoidance_speed".to_owned(),
                    ConfigValue::Float(130.0),
                ),
                (
                    "max_resonance_avoidance_speed".to_owned(),
                    ConfigValue::Float(120.0),
                ),
            ]),
        },
    );
    let resolved = resolve_scope_stack(&registry, &scoped, &target, &expansion())
        .expect("each key is individually in range; the inverted pair fails at the emitter");
    let error = resolved
        .resonance_avoidance_speeds()
        .expect_err("min > max must be rejected");
    assert!(error.contains("min_resonance_avoidance_speed"));
    assert!(error.contains("max_resonance_avoidance_speed"));
    assert!(error.contains("must not exceed"));

    let emitter = emitter_for(
        FeedrateConfig {
            outer_wall_speed: 100.0,
            ..Default::default()
        },
        resonance_config(true, 130.0, 120.0),
    );
    let layer = sample_outer_wall_layer();
    let error = emitter
        .emit_gcode(std::slice::from_ref(&layer))
        .expect_err("inverted range must reject the slice");
    match error {
        GCodeEmitError::Config(message) => {
            assert!(message.contains("min_resonance_avoidance_speed"));
            assert!(message.contains("max_resonance_avoidance_speed"));
            assert!(message.contains("must not exceed"));
        }
        other => panic!("expected GCodeEmitError::Config for inverted range, got {other:?}"),
    }
    assert_eq!(
        emitter.resolve_feedrate(&ExtrusionRole::OuterWall, 1.0),
        None,
        "resolve_feedrate reports an invalid resonance band as None"
    );
}
