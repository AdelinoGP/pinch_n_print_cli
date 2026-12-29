#![allow(missing_docs)]

//! Packet `orca-feature-gaps_39` (P60): canonical other-layers speeds at the
//! host emitter seam.
//!
//! `internal_solid_infill_speed` drives the dedicated `InternalSolidInfill`
//! role speed (`GCode::_extrude` in `GCode.cpp`, `PrintConfigDef::
//! init_fff_params` in `PrintConfig.cpp`) and `small_perimeter_speed` is the
//! loop-length-gated override inside `GCode::extrude_loop` (`GCode.cpp`) with
//! the `SMALL_PERIMETER_LENGTH` circumference conversion (`libslic3r.h`).
//!
//! Every expected `F` token is hand-derived from the cited canonical formulas:
//! mm/s × 60 × speed factor, with the factor at 1.0 unless stated. No expected
//! value is produced by calling the emitter as its own oracle.

use std::collections::{BTreeMap, HashMap};

use slicer_config::{
    assemble_registry, resolve_scope_stack, ConfigSchemaRegistry, ConfigScope, ExpansionContext,
    HostChannels, ResolutionError, ResolutionTarget, ScopeDelta, ScopedConfig,
};
use slicer_gcode::{
    config_block_padding_rows, DefaultGCodeEmitter, DefaultGCodeSerializer, GCodeEmitter,
    GCodeSerializer, GcodeFlavor, ThumbnailAwareSerializer,
};
use slicer_ir::feedrate::{SPEED_BOUNDS, SPEED_KEYS};
use slicer_ir::resolved_config::{HostKeyMeta, ResolvedFloatOrPercent, HOST_RUNTIME_KEYS};
use slicer_ir::{
    ConfigResolutionError, ConfigValue, ExtrusionPath3D, ExtrusionRole, FeedrateConfig,
    GCodeCommand, GCodeIR, LayerCollectionIR, Point3WithWidth, PrintEntity, RegionKey,
    ResolvedConfig, VectorScope,
};
use slicer_scheduler::config_resolution::{resolve_config, ConfigBoundsIndex};
use slicer_sdk::test_support::fixtures::{extrusion_path3d_base, print_entity_base};

const WIDTH_MM: f32 = 0.4;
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

/// Closed square loop of side `side` mm with the explicit closing repeat
/// (`ExtrusionPath3D::is_closed` convention). Planar length = `4 * side` mm.
fn closed_square_points(side: f32, z: f32) -> Vec<Point3WithWidth> {
    vec![
        point(0.0, 0.0, z),
        point(side, 0.0, z),
        point(side, side, z),
        point(0.0, side, z),
        point(0.0, 0.0, z),
    ]
}

fn open_path_points(length: f32, z: f32) -> Vec<Point3WithWidth> {
    vec![point(0.0, 0.0, z), point(length, 0.0, z)]
}

fn entity(
    id: u64,
    path_points: Vec<Point3WithWidth>,
    role: ExtrusionRole,
    layer: u32,
    _z: f32,
) -> PrintEntity {
    PrintEntity {
        entity_id: id,
        path: ExtrusionPath3D {
            points: path_points,
            ..extrusion_path3d_base(role.clone())
        },
        tool_index: 0,
        region_key: RegionKey {
            region_id: id,
            global_layer_index: layer,
            object_id: "obj".to_string(),
            variant_chain: Vec::new(),
        },
        ..print_entity_base(role)
    }
}

fn layer_with(index: u32, z: f32, entities: Vec<PrintEntity>) -> LayerCollectionIR {
    LayerCollectionIR {
        global_layer_index: index,
        z,
        ordered_entities: entities,
        ..Default::default()
    }
}

fn live_registry() -> ConfigSchemaRegistry {
    assemble_registry(&[], &HostChannels::from_live())
        .expect("live host channels must assemble")
        .registry
}

fn expansion() -> ExpansionContext {
    ExpansionContext {
        nozzle_diameter_mm: 0.4,
        ..ExpansionContext::default()
    }
}

fn scoped_global(entries: &[(&str, ConfigValue)]) -> ScopedConfig {
    let values = entries
        .iter()
        .map(|(key, value)| ((*key).to_owned(), value.clone()))
        .collect::<BTreeMap<_, _>>();
    ScopedConfig {
        deltas: BTreeMap::from([(
            ConfigScope::Global,
            ScopeDelta {
                values: values.into_iter().collect(),
            },
        )]),
        ..ScopedConfig::default()
    }
}

fn resolved_with(entries: &[(&str, ConfigValue)]) -> ResolvedConfig {
    resolve_scope_stack(
        &live_registry(),
        &scoped_global(entries),
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect("fixture config must resolve against the live registry")
}

fn default_resolved() -> ResolvedConfig {
    resolve_scope_stack(
        &live_registry(),
        &ScopedConfig::default(),
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect("empty config must resolve host defaults")
}

fn emitter_for(feedrate: FeedrateConfig, resolved: ResolvedConfig) -> DefaultGCodeEmitter {
    DefaultGCodeEmitter::new_with_config("pkt39-test".to_string(), feedrate)
        .with_flavor(GcodeFlavor::Marlin2)
        .with_resolved_config(resolved)
}

fn move_fs_for_role(gcode_ir: &GCodeIR, role: &ExtrusionRole) -> Vec<f32> {
    gcode_ir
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
        .collect()
}

fn config_region(gcode: &str) -> &str {
    let start_marker = "; CONFIG_BLOCK_START\n";
    let end_marker = "; CONFIG_BLOCK_END";
    let start = gcode
        .find(start_marker)
        .expect("CONFIG_BLOCK start marker must exist")
        + start_marker.len();
    let end = gcode[start..]
        .find(end_marker)
        .expect("CONFIG_BLOCK end marker must exist")
        + start;
    &gcode[start..end]
}

/// AC-1: both keys are declared scalar-global with canonical defaults — the
/// internal-solid key as a `SPEED_KEYS` row with a resolved-config extension
/// twin (frozen `RegionMapIR` Postcard layout: no new typed field), and the
/// small-perimeter pair as host-runtime rows with `50%` / `0.0` defaults.
#[test]
fn schema_declares_both_keys() {
    // internal_solid_infill_speed: SPEED_KEYS table row, default 100, min 1.
    assert_eq!(
        FeedrateConfig::default().internal_solid_infill_speed,
        100.0_f32
    );
    let solid_index = SPEED_KEYS
        .iter()
        .position(|(key, _)| *key == "internal_solid_infill_speed")
        .expect("SPEED_KEYS must carry internal_solid_infill_speed");
    assert_eq!(
        SPEED_BOUNDS[solid_index],
        (1.0, None),
        "canonical internal_solid_infill_speed declares min 1 and no max"
    );

    let registry = live_registry();
    let solid = registry
        .entry("internal_solid_infill_speed")
        .expect("speed channel must register internal_solid_infill_speed");
    assert_eq!(solid.field_type, "float");
    assert_eq!(solid.default.as_deref(), Some("100"));
    assert_eq!(
        solid.max, None,
        "canonical internal_solid_infill_speed declares no max (min 1 lives in SPEED_BOUNDS)"
    );
    assert!(!solid.omit_from_config_block);
    assert_eq!(solid.vector_scope, VectorScope::None);
    assert_eq!(
        solid.denied_scopes,
        [
            "object",
            "layer_range",
            "modifier",
            "paint_semantic",
            "extruder",
            "tool"
        ],
        "speed keys are whole-print only"
    );
    assert!(
        !ResolvedConfig::FIELD_NAMES.contains(&"internal_solid_infill_speed"),
        "the ResolvedConfig twin rides extensions (frozen RegionMapIR Postcard layout)"
    );
    let default_map = default_resolved().to_config_map();
    assert_eq!(
        default_map.get("internal_solid_infill_speed"),
        Some(&ConfigValue::Float(100.0)),
        "the seeded speed twin reaches the resolved config map"
    );

    // small_perimeter_speed / small_perimeter_threshold: host-runtime rows.
    for (key, field_type, default, min) in [
        ("small_perimeter_speed", "float_or_percent", "50%", 0.0),
        ("small_perimeter_threshold", "float", "0.0", 0.0),
    ] {
        let row = HOST_RUNTIME_KEYS
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
        assert_eq!(row.field_type, field_type, "{key} wire type");
        assert_eq!(row.scope, "print", "{key} scope");
        assert_eq!(row.default, Some(default), "{key} default");
        assert_eq!(
            (row.meta.min, row.meta.max),
            (Some(min), None),
            "{key} canonical min and no max"
        );
        assert!(row.meta.omit_from_config_block, "{key} is host-only");
        assert!(row.denied_scopes.is_empty(), "{key} stays scope-permissive");
        assert_eq!(row.vector_scope, VectorScope::None, "{key} scalar-global");
        assert!(!row.selector, "{key} is not a selector");
        assert_ne!(
            row.meta,
            HostKeyMeta::NONE,
            "{key} carries display metadata"
        );

        let entry = registry
            .entry(key)
            .unwrap_or_else(|| panic!("registry must declare {key}"));
        assert_eq!(entry.field_type, field_type, "{key} registry type");
        assert_eq!(
            entry.default.as_deref(),
            Some(default),
            "{key} registry default"
        );
        assert_eq!(entry.min, Some(min), "{key} registry min");
        assert!(
            entry.omit_from_config_block,
            "{key} omitted from CONFIG_BLOCK"
        );
    }

    let resolved = default_resolved();
    assert_eq!(
        resolved.small_perimeter_speed(),
        ResolvedFloatOrPercent {
            value: 50.0,
            is_percent: true
        },
        "canonical default is 50% over outer_wall_speed"
    );
    assert_eq!(resolved.small_perimeter_threshold(), 0.0);
    let map = resolved.to_config_map();
    assert_eq!(
        map.get("small_perimeter_speed"),
        Some(&ConfigValue::FloatOrPercent {
            value: 50.0,
            is_percent: true
        })
    );
    assert_eq!(
        map.get("small_perimeter_threshold"),
        Some(&ConfigValue::Float(0.0))
    );
}

/// AC-2: the default stream is byte-identical to the pre-packet stream (every
/// F hand-derived from the default role table; the small-perimeter arm is inert
/// at threshold 0) and the CONFIG_BLOCK gains exactly the one honest
/// `internal_solid_infill_speed = 100` line while the small-perimeter pair
/// stays host-only omitted and no padding twin is shadowed.
#[test]
fn default_stream_is_byte_identical_plus_one_config_line() {
    let resolved = default_resolved();
    let emitter = emitter_for(FeedrateConfig::default(), resolved.clone());
    let z = 0.4;
    let layer = layer_with(
        1,
        z,
        vec![
            // One small closed wall loop: inert at threshold 0 (keeps F3600).
            entity(
                1,
                closed_square_points(3.0, z),
                ExtrusionRole::OuterWall,
                1,
                z,
            ),
            entity(
                2,
                open_path_points(10.0, z),
                ExtrusionRole::InternalSolidInfill,
                1,
                z,
            ),
            entity(
                3,
                open_path_points(10.0, z),
                ExtrusionRole::SparseInfill,
                1,
                z,
            ),
            entity(4, open_path_points(10.0, z), ExtrusionRole::OuterWall, 1, z),
        ],
    );
    let gcode_ir = emitter
        .emit_gcode(&[layer])
        .expect("default mixed-role fixture must emit");

    // outer_wall_speed 60 -> F3600; sparse 100 -> F6000; internal-solid 100
    // (its own key, same default as the old sparse shadow) -> F6000.
    assert_eq!(
        move_fs_for_role(&gcode_ir, &ExtrusionRole::OuterWall),
        vec![3600.0; 7],
        "closed square (5 moves) + open path (2 moves) both keep F3600: small-perimeter arm inert at threshold 0"
    );
    assert_eq!(
        move_fs_for_role(&gcode_ir, &ExtrusionRole::InternalSolidInfill),
        vec![6000.0; 2],
        "internal_solid_infill_speed default 100 -> F6000"
    );
    assert_eq!(
        move_fs_for_role(&gcode_ir, &ExtrusionRole::SparseInfill),
        vec![6000.0; 2],
        "sparse_infill_speed default 100 -> F6000"
    );
    assert!(
        !move_fs_for_role(&gcode_ir, &ExtrusionRole::OuterWall).contains(&900.0),
        "threshold 0 must not emit a small-perimeter F"
    );

    let block_map = live_registry().config_block_map(&resolved);
    assert_eq!(
        block_map.get("internal_solid_infill_speed"),
        Some(&ConfigValue::Float(100.0)),
        "the resolved map carries the internal-solid twin"
    );
    assert!(
        !block_map.contains_key("small_perimeter_speed")
            && !block_map.contains_key("small_perimeter_threshold"),
        "the host-only small-perimeter pair stays out of CONFIG_BLOCK"
    );
    for key in [
        "internal_solid_infill_speed",
        "small_perimeter_speed",
        "small_perimeter_threshold",
    ] {
        assert!(
            !config_block_padding_rows()
                .iter()
                .any(|(name, _)| *name == key),
            "{key} must not shadow a padding row"
        );
    }

    let serializer = ThumbnailAwareSerializer::new(
        Box::new(DefaultGCodeSerializer::default()),
        None,
        block_map.into_iter().collect(),
    );
    let text = serializer
        .serialize_gcode(&gcode_ir)
        .expect("serializer must accept the IR");
    let region = config_region(&text);
    assert_eq!(
        region
            .lines()
            .filter(|line| *line == "; internal_solid_infill_speed = 100")
            .count(),
        1,
        "CONFIG_BLOCK must carry internal_solid_infill_speed = 100 exactly once:\n{region}"
    );
    assert!(
        !region.contains("small_perimeter_speed") && !region.contains("small_perimeter_threshold"),
        "host-only small-perimeter pair must not appear in CONFIG_BLOCK:\n{region}"
    );
}

/// AC-3: internal-solid speeds are independent of sparse. At sparse 120 and
/// internal-solid default, internal-solid stays F6000 while sparse is F7200;
/// at internal-solid 80 it drops to F4800 and every other role's F is
/// unchanged.
#[test]
fn internal_solid_is_independent_of_sparse() {
    let z = 0.4;
    let layer = layer_with(
        1,
        z,
        vec![
            entity(
                1,
                open_path_points(10.0, z),
                ExtrusionRole::SparseInfill,
                1,
                z,
            ),
            entity(
                2,
                open_path_points(10.0, z),
                ExtrusionRole::InternalSolidInfill,
                1,
                z,
            ),
            entity(3, open_path_points(10.0, z), ExtrusionRole::OuterWall, 1, z),
            entity(
                4,
                open_path_points(10.0, z),
                ExtrusionRole::TopSolidInfill,
                1,
                z,
            ),
            entity(
                5,
                open_path_points(10.0, z),
                ExtrusionRole::BridgeInfill,
                1,
                z,
            ),
        ],
    );

    let raw_default_solid =
        HashMap::from([("sparse_infill_speed".to_string(), ConfigValue::Float(120.0))]);
    let first = emitter_for(
        FeedrateConfig::from_raw_config(&raw_default_solid),
        default_resolved(),
    )
    .emit_gcode(&[layer.clone()])
    .expect("first independence fixture must emit");

    assert_eq!(
        move_fs_for_role(&first, &ExtrusionRole::SparseInfill),
        vec![7200.0; 2],
        "sparse 120 mm/s -> F7200"
    );
    assert_eq!(
        move_fs_for_role(&first, &ExtrusionRole::InternalSolidInfill),
        vec![6000.0; 2],
        "internal-solid stays on its own default 100 mm/s -> F6000 (pre-packet sparse coupling broken)"
    );

    let raw_explicit_solid = HashMap::from([
        ("sparse_infill_speed".to_string(), ConfigValue::Float(120.0)),
        (
            "internal_solid_infill_speed".to_string(),
            ConfigValue::Float(80.0),
        ),
    ]);
    let second = emitter_for(
        FeedrateConfig::from_raw_config(&raw_explicit_solid),
        default_resolved(),
    )
    .emit_gcode(&[layer])
    .expect("second independence fixture must emit");

    assert_eq!(
        move_fs_for_role(&second, &ExtrusionRole::InternalSolidInfill),
        vec![4800.0; 2],
        "internal_solid_infill_speed 80 mm/s -> F4800"
    );
    for role in [
        ExtrusionRole::SparseInfill,
        ExtrusionRole::OuterWall,
        ExtrusionRole::TopSolidInfill,
        ExtrusionRole::BridgeInfill,
    ] {
        assert_eq!(
            move_fs_for_role(&second, &role),
            move_fs_for_role(&first, &role),
            "{role:?} F must be unchanged by internal_solid_infill_speed"
        );
    }
    assert_eq!(
        move_fs_for_role(&second, &ExtrusionRole::OuterWall),
        vec![3600.0; 2]
    );
    assert_eq!(
        move_fs_for_role(&second, &ExtrusionRole::TopSolidInfill),
        vec![6000.0; 2]
    );
    assert_eq!(
        move_fs_for_role(&second, &ExtrusionRole::BridgeInfill),
        vec![1500.0; 2]
    );
}

/// AC-4: the small-perimeter gate (threshold circumference `10 * 2 * PI` mm)
/// overrides closed wall loops only, with all three value arms (absolute,
/// auto-0, percent against the live outer-wall speed).
#[test]
fn small_perimeter_gate_and_resolution() {
    let z = 0.4;
    let resolved_absolute = resolved_with(&[
        ("small_perimeter_threshold", ConfigValue::Float(10.0)),
        ("small_perimeter_speed", ConfigValue::Float(15.0)),
    ]);
    let layer = layer_with(
        1,
        z,
        vec![
            // Small closed wall loops (perimeter 16 mm <= 62.83 mm gate): F900.
            entity(
                1,
                closed_square_points(4.0, z),
                ExtrusionRole::OuterWall,
                1,
                z,
            ),
            // Large closed wall loop (perimeter 80 mm > gate): role F3600.
            entity(
                2,
                closed_square_points(20.0, z),
                ExtrusionRole::OuterWall,
                1,
                z,
            ),
            entity(
                3,
                closed_square_points(4.0, z),
                ExtrusionRole::InnerWall,
                1,
                z,
            ),
            entity(
                4,
                closed_square_points(4.0, z),
                ExtrusionRole::ThinWall,
                1,
                z,
            ),
            entity(
                5,
                closed_square_points(20.0, z),
                ExtrusionRole::InnerWall,
                1,
                z,
            ),
            // Non-wall roles under the gate keep their role F.
            entity(
                6,
                open_path_points(5.0, z),
                ExtrusionRole::SparseInfill,
                1,
                z,
            ),
            entity(
                7,
                open_path_points(5.0, z),
                ExtrusionRole::BridgeInfill,
                1,
                z,
            ),
            entity(8, closed_square_points(4.0, z), ExtrusionRole::Skirt, 1, z),
            entity(9, closed_square_points(4.0, z), ExtrusionRole::Brim, 1, z),
            // Open short wall path is not a closed loop: keeps F3600.
            entity(10, open_path_points(5.0, z), ExtrusionRole::OuterWall, 1, z),
        ],
    );
    let ir = emitter_for(FeedrateConfig::default(), resolved_absolute)
        .emit_gcode(&[layer])
        .expect("absolute small-perimeter fixture must emit");

    let mut outer_expected = vec![900.0; 5];
    outer_expected.extend(vec![3600.0; 5]);
    outer_expected.extend(vec![3600.0; 2]);
    assert_eq!(
        move_fs_for_role(&ir, &ExtrusionRole::OuterWall),
        outer_expected,
        "small closed OuterWall -> F900, large loop -> F3600, short open path -> F3600"
    );
    let mut inner_expected = vec![900.0; 5];
    inner_expected.extend(vec![3600.0; 5]);
    assert_eq!(
        move_fs_for_role(&ir, &ExtrusionRole::InnerWall),
        inner_expected,
        "small closed InnerWall -> F900, large inner loop keeps F3600"
    );
    assert_eq!(
        move_fs_for_role(&ir, &ExtrusionRole::ThinWall),
        vec![900.0; 5],
        "small closed ThinWall -> F900 (thin_wall_speed 30 would be F1800)"
    );
    assert_eq!(
        move_fs_for_role(&ir, &ExtrusionRole::SparseInfill),
        vec![6000.0; 2],
        "short sparse path keeps its role F"
    );
    assert_eq!(
        move_fs_for_role(&ir, &ExtrusionRole::BridgeInfill),
        vec![1500.0; 2],
        "short bridge path keeps its role F"
    );
    assert_eq!(
        move_fs_for_role(&ir, &ExtrusionRole::Skirt),
        vec![3000.0; 5],
        "Skirt is not a wall perimeter role: keeps skirt_speed F3000"
    );
    assert_eq!(
        move_fs_for_role(&ir, &ExtrusionRole::Brim),
        vec![3000.0; 5],
        "Brim is not a wall perimeter role: keeps skirt_speed F3000"
    );

    // Auto arm: a zero magnitude selects outer_wall_speed * 0.5 (60 * 0.5 = 30
    // mm/s -> F1800).
    let small_loop_layer = || {
        layer_with(
            1,
            z,
            vec![entity(
                1,
                closed_square_points(4.0, z),
                ExtrusionRole::OuterWall,
                1,
                z,
            )],
        )
    };
    let auto = emitter_for(
        FeedrateConfig::default(),
        resolved_with(&[
            ("small_perimeter_threshold", ConfigValue::Float(10.0)),
            ("small_perimeter_speed", ConfigValue::Float(0.0)),
        ]),
    )
    .emit_gcode(&[small_loop_layer()])
    .expect("auto-arm fixture must emit");
    assert_eq!(
        move_fs_for_role(&auto, &ExtrusionRole::OuterWall),
        vec![1800.0; 5],
        "small_perimeter_speed 0 -> outer_wall_speed 60 * 0.5 * 60 = F1800"
    );

    // Percent arm: 50% of live outer_wall_speed 60 -> 30 mm/s -> F1800.
    let percent = emitter_for(
        FeedrateConfig::default(),
        resolved_with(&[
            ("small_perimeter_threshold", ConfigValue::Float(10.0)),
            (
                "small_perimeter_speed",
                ConfigValue::FloatOrPercent {
                    value: 50.0,
                    is_percent: true,
                },
            ),
        ]),
    )
    .emit_gcode(&[small_loop_layer()])
    .expect("percent-arm fixture must emit");
    assert_eq!(
        move_fs_for_role(&percent, &ExtrusionRole::OuterWall),
        vec![1800.0; 5],
        "50% of outer_wall_speed 60 -> F1800"
    );

    // Percent resolves against the *live* outer_wall_speed, not a frozen
    // default: outer_wall_speed 40 halves the derived small-loop F.
    let live_outer = emitter_for(
        FeedrateConfig {
            outer_wall_speed: 40.0,
            ..Default::default()
        },
        resolved_with(&[
            ("small_perimeter_threshold", ConfigValue::Float(10.0)),
            (
                "small_perimeter_speed",
                ConfigValue::FloatOrPercent {
                    value: 50.0,
                    is_percent: true,
                },
            ),
        ]),
    )
    .emit_gcode(&[small_loop_layer()])
    .expect("live-outer fixture must emit");
    assert_eq!(
        move_fs_for_role(&live_outer, &ExtrusionRole::OuterWall),
        vec![1200.0; 5],
        "50% of live outer_wall_speed 40 -> 20 mm/s -> F1200"
    );
}

/// AC-N1: out-of-range and non-numeric spellings are rejected at config
/// resolution with a stable error naming the key (ticket-113 reject-the-slice).
#[test]
fn out_of_range_values_reject() {
    let bounds =
        ConfigBoundsIndex::try_from_modules(std::iter::empty::<&slicer_scheduler::LoadedModule>())
            .expect("host-only bounds index must assemble");

    let resolve = |key: &str, value: ConfigValue| {
        let source = HashMap::from([(key.to_owned(), value)]);
        resolve_config(&source, &bounds, &ResolutionTarget::default(), &expansion())
    };

    for (key, value, label) in [
        (
            "internal_solid_infill_speed",
            ConfigValue::Float(-1.0),
            "internal-solid -1",
        ),
        (
            "internal_solid_infill_speed",
            ConfigValue::String("fast".to_owned()),
            "internal-solid non-numeric",
        ),
        (
            "small_perimeter_speed",
            ConfigValue::Float(-1.0),
            "small-perimeter speed -1",
        ),
        (
            "small_perimeter_speed",
            ConfigValue::FloatOrPercent {
                value: -5.0,
                is_percent: true,
            },
            "small-perimeter speed -5%",
        ),
        (
            "small_perimeter_speed",
            ConfigValue::String("fast".to_owned()),
            "small-perimeter speed non-numeric",
        ),
        (
            "small_perimeter_threshold",
            ConfigValue::Float(-1.0),
            "small-perimeter threshold -1",
        ),
    ] {
        let error =
            resolve(key, value).expect_err("out-of-range/non-numeric value must reject the slice");
        assert!(
            matches!(
                error,
                ResolutionError::Application(
                    ConfigResolutionError::OutOfRange {
                        key: ref error_key,
                        ..
                    } | ConfigResolutionError::TypeMismatch {
                        key: ref error_key,
                        ..
                    }
                ) if error_key == key
            ),
            "{label} must fail as OutOfRange/TypeMismatch naming {key}, got {error:?}"
        );
    }

    // The canonical floors are accepted: internal-solid 1, small speed 0,
    // threshold 0.
    for (key, value) in [
        ("internal_solid_infill_speed", ConfigValue::Float(1.0)),
        ("small_perimeter_speed", ConfigValue::Float(0.0)),
        ("small_perimeter_threshold", ConfigValue::Float(0.0)),
    ] {
        resolve(key, value)
            .unwrap_or_else(|error| panic!("{key} canonical minimum must resolve, got {error:?}"));
    }
}

/// AC-N2: threshold 0 silences the small-perimeter arm at any speed value.
#[test]
fn zero_threshold_silences_small_perimeter_arm() {
    let z = 0.4;
    let layer = layer_with(
        1,
        z,
        vec![entity(
            1,
            closed_square_points(0.5, z),
            ExtrusionRole::OuterWall,
            1,
            z,
        )],
    );
    let resolved = resolved_with(&[
        ("small_perimeter_threshold", ConfigValue::Float(0.0)),
        ("small_perimeter_speed", ConfigValue::Float(15.0)),
    ]);
    let ir = emitter_for(FeedrateConfig::default(), resolved)
        .emit_gcode(&[layer])
        .expect("zero-threshold fixture must emit");

    assert_eq!(
        move_fs_for_role(&ir, &ExtrusionRole::OuterWall),
        vec![3600.0; 5],
        "tiny closed wall loop keeps outer_wall_speed F3600 at threshold 0"
    );
    let all_fs: Vec<f32> = ir
        .commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Move { f: Some(f), .. } => Some(*f),
            _ => None,
        })
        .collect();
    assert!(
        !all_fs.contains(&900.0),
        "no small-perimeter F900 may appear anywhere at threshold 0, got {all_fs:?}"
    );
}
