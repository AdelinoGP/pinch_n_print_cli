//! Packet `orca-feature-gaps_26_bed-mesh-adaptive-placeholders` acceptance
//! suite: manifest declarations, adaptive bed-mesh math, flavor floor,
//! machine-start-G-code substitution, config rejection, and the serializer /
//! padding negative guard.
//!
//! Oracle: `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp`
//! (`PrintConfigDef::init_fff_params`) and `GCode.cpp` (`GCode::_do_export`).

#![allow(missing_docs)]

use std::collections::{BTreeMap, HashMap};

use machine_gcode_emit::{bed_mesh_algorithm, MachineGcodeEmit};
use slicer_config::{
    assemble_registry, resolve_scope_stack, ConfigScope, ExpansionContext, HostChannels,
    ModuleDeclaration, RegistryWarning, ResolutionError, ResolutionTarget, ScopeDelta,
    ScopedConfig,
};
use slicer_ir::config_schema::{ConfigFieldEntry, ConfigSchema, VectorScope};
use slicer_ir::resolved_config::ConfigResolutionError;
use slicer_ir::{ConfigValue, ConfigView, ExtrusionRole, GCodeCommand};
use slicer_sdk::host::test_support::{install_log_capture, take_log_messages};
use slicer_sdk::postpass_builders::GcodeOutputBuilder;
use slicer_sdk::postpass_types::GcodeOutputCommand;
use slicer_sdk::traits::PostpassModule;
use toml::Value as TomlValue;

const WHOLE_PRINT_ONLY: &[&str] = &[
    "object",
    "layer_range",
    "modifier",
    "paint_semantic",
    "extruder",
    "tool",
];

const ALL_TOKENS_TEMPLATE: &str = "MESH min=[adaptive_bed_mesh_min_x],[adaptive_bed_mesh_min_y] \
max=[adaptive_bed_mesh_max_x],[adaptive_bed_mesh_max_y] \
count=[bed_mesh_probe_count_x],[bed_mesh_probe_count_y] algo=[bed_mesh_algo]";

fn manifest() -> TomlValue {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("machine-gcode-emit.toml");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("manifest must be readable at {}: {e}", path.display()));
    text.parse::<TomlValue>()
        .unwrap_or_else(|e| panic!("{} must parse as TOML: {e}", path.display()))
}

fn schema_entry<'a>(manifest: &'a TomlValue, key: &str) -> &'a TomlValue {
    manifest
        .get("config")
        .and_then(|config| config.get("schema"))
        .and_then(|schema| schema.get(key))
        .unwrap_or_else(|| panic!("manifest is missing [config.schema.{key}]"))
}

fn denied_scopes(entry: &TomlValue, key: &str) -> Vec<String> {
    entry
        .get("denied_scopes")
        .and_then(TomlValue::as_array)
        .unwrap_or_else(|| panic!("{key}: denied_scopes must be an array"))
        .iter()
        .map(|item| {
            item.as_str()
                .unwrap_or_else(|| panic!("{key}: denied_scopes entries must be strings"))
                .to_owned()
        })
        .collect()
}

fn toml_default_to_wire(value: &TomlValue) -> String {
    match value {
        TomlValue::String(text) => text.clone(),
        TomlValue::Array(items) => items
            .iter()
            .map(|item| match item {
                TomlValue::String(text) => text.clone(),
                other => other.to_string(),
            })
            .collect::<Vec<_>>()
            .join(","),
        other => other.to_string(),
    }
}

fn parse_schema(document: &TomlValue) -> ConfigSchema {
    let schema = document
        .get("config")
        .and_then(|config| config.get("schema"))
        .and_then(TomlValue::as_table)
        .expect("manifest must declare [config.schema]");
    let mut entries = BTreeMap::new();
    for (key, value) in schema {
        let table = value
            .as_table()
            .unwrap_or_else(|| panic!("config.schema.{key} must be a table"));
        let field_type = table
            .get("type")
            .and_then(TomlValue::as_str)
            .unwrap_or_else(|| panic!("config.schema.{key}.type is required"))
            .to_owned();
        let default = table.get("default").map(toml_default_to_wire);
        let min = table.get("min").and_then(|value| {
            value
                .as_float()
                .or_else(|| value.as_integer().map(|integer| integer as f64))
        });
        let max = table.get("max").and_then(|value| {
            value
                .as_float()
                .or_else(|| value.as_integer().map(|integer| integer as f64))
        });
        let denied = table
            .get("denied_scopes")
            .and_then(TomlValue::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(TomlValue::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let vector_scope = match table.get("vector_scope").and_then(TomlValue::as_str) {
            Some("tool") => VectorScope::Tool,
            Some("extruder") => VectorScope::Extruder,
            _ => VectorScope::None,
        };
        let values = table
            .get("values")
            .and_then(TomlValue::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(TomlValue::as_str)
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            });
        entries.insert(
            key.clone(),
            ConfigFieldEntry {
                field_type,
                default,
                min,
                max,
                values,
                denied_scopes: denied,
                vector_scope,
                ..ConfigFieldEntry::default()
            },
        );
    }
    ConfigSchema { entries }
}

fn registry() -> slicer_config::ConfigSchemaRegistry {
    let document = manifest();
    let module_id = document
        .get("module")
        .and_then(|module| module.get("id"))
        .and_then(TomlValue::as_str)
        .expect("manifest module.id")
        .to_owned();
    let outcome = assemble_registry(
        &[ModuleDeclaration {
            module_id,
            schema: parse_schema(&document),
            claim_exclusive_group: None,
        }],
        &HostChannels::from_live(),
    )
    .expect("registry assembly");
    assert!(
        !outcome.warnings.iter().any(|warning| matches!(
            warning,
            RegistryWarning::ModuleDefaultForHostKey { key, .. }
                if matches!(
                    key.as_str(),
                    "bed_mesh_min"
                        | "bed_mesh_max"
                        | "bed_mesh_probe_distance"
                        | "adaptive_bed_mesh_margin"
                )
        )),
        "bed-mesh keys are module-owned and must not warn ModuleDefaultForHostKey: {:?}",
        outcome.warnings
    );
    outcome.registry
}

fn point(x: f64, y: f64) -> ConfigValue {
    ConfigValue::List(vec![ConfigValue::Float(x), ConfigValue::Float(y)])
}

fn base_config() -> HashMap<String, ConfigValue> {
    HashMap::from([
        (
            "nozzle_temperature_initial_layer".to_owned(),
            ConfigValue::Int(200),
        ),
        (
            "bed_temperature_initial_layer_single".to_owned(),
            ConfigValue::Int(60),
        ),
    ])
}

fn defaults_config(template: &str) -> HashMap<String, ConfigValue> {
    let mut config = base_config();
    config.insert(
        "machine_start_gcode".to_owned(),
        ConfigValue::String(template.to_owned()),
    );
    config.insert("bed_mesh_min".to_owned(), point(-99999.0, -99999.0));
    config.insert("bed_mesh_max".to_owned(), point(99999.0, 99999.0));
    config.insert("bed_mesh_probe_distance".to_owned(), point(50.0, 50.0));
    config.insert(
        "adaptive_bed_mesh_margin".to_owned(),
        ConfigValue::Float(0.0),
    );
    config
}

fn move_xy(x: f32, y: f32) -> GCodeCommand {
    GCodeCommand::Move {
        x: Some(x),
        y: Some(y),
        z: Some(0.2),
        e: Some(0.05),
        f: Some(1800.0),
        role: ExtrusionRole::OuterWall,
    }
}

/// Run the post-pass and return raw output bodies plus captured log texts.
fn render(
    config: HashMap<String, ConfigValue>,
    commands: &[GCodeCommand],
) -> (Vec<String>, Vec<String>) {
    install_log_capture();
    let view = ConfigView::from_map(config);
    let module = MachineGcodeEmit::from_config(&view).expect("from_config must succeed");
    let mut output = GcodeOutputBuilder::new();
    module
        .run_gcode_postprocess(commands, &mut output, &view)
        .expect("run_gcode_postprocess must succeed");
    let raws = output
        .commands()
        .iter()
        .filter_map(|command| match command {
            GcodeOutputCommand::Command(GCodeCommand::Raw { text }) => Some(text.clone()),
            _ => None,
        })
        .collect();
    let logs = take_log_messages()
        .into_iter()
        .map(|(_, message)| message)
        .collect();
    (raws, logs)
}

fn assert_no_unresolved(logs: &[String]) {
    assert!(
        logs.iter().all(|line| !line.contains("unresolved")),
        "derived bed-mesh placeholders must resolve without warnings: {logs:?}"
    );
}

// ---------------------------------------------------------------------------
// Schema declarations and defaults
// ---------------------------------------------------------------------------

#[test]
fn manifest_declares_bed_mesh_inputs() {
    let document = manifest();

    for (key, default) in [
        ("bed_mesh_min", vec![-99999.0, -99999.0]),
        ("bed_mesh_max", vec![99999.0, 99999.0]),
    ] {
        let entry = schema_entry(&document, key);
        assert_eq!(
            entry.get("type").and_then(TomlValue::as_str),
            Some("float-list"),
            "{key}: canonical coPoint is a two-element float-list"
        );
        let declared_default = entry
            .get("default")
            .and_then(TomlValue::as_array)
            .unwrap_or_else(|| panic!("{key}: expected array default"))
            .iter()
            .map(|item| {
                item.as_float()
                    .or_else(|| item.as_integer().map(|integer| integer as f64))
                    .unwrap_or_else(|| panic!("{key}: default entries must be numeric"))
            })
            .collect::<Vec<_>>();
        assert_eq!(declared_default, default, "{key}: canonical default");
        assert!(
            entry.get("min").is_none(),
            "{key}: canonical coPoint has no component min"
        );
        assert_eq!(
            entry.get("min_list_length").and_then(TomlValue::as_integer),
            Some(2),
            "{key}: two-element list"
        );
        assert_eq!(
            entry.get("max_list_length").and_then(TomlValue::as_integer),
            Some(2),
            "{key}: two-element list"
        );
        assert_eq!(
            denied_scopes(entry, key),
            WHOLE_PRINT_ONLY
                .iter()
                .map(|scope| (*scope).to_owned())
                .collect::<Vec<_>>(),
            "{key}: machine settings are whole-print only"
        );
    }

    let probe = schema_entry(&document, "bed_mesh_probe_distance");
    assert_eq!(
        probe.get("type").and_then(TomlValue::as_str),
        Some("float-list"),
        "bed_mesh_probe_distance: canonical coPoint"
    );
    let probe_default = probe
        .get("default")
        .and_then(TomlValue::as_array)
        .expect("bed_mesh_probe_distance default array")
        .iter()
        .map(|item| item.as_float().expect("float default"))
        .collect::<Vec<_>>();
    assert_eq!(probe_default, vec![50.0, 50.0]);
    assert_eq!(probe.get("min").and_then(TomlValue::as_float), Some(0.0));
    assert_eq!(
        probe.get("min_list_length").and_then(TomlValue::as_integer),
        Some(2)
    );
    assert_eq!(
        probe.get("max_list_length").and_then(TomlValue::as_integer),
        Some(2)
    );
    assert_eq!(
        denied_scopes(probe, "bed_mesh_probe_distance"),
        WHOLE_PRINT_ONLY
            .iter()
            .map(|scope| (*scope).to_owned())
            .collect::<Vec<_>>()
    );

    let margin = schema_entry(&document, "adaptive_bed_mesh_margin");
    assert_eq!(
        margin.get("type").and_then(TomlValue::as_str),
        Some("float"),
        "adaptive_bed_mesh_margin: canonical coFloat"
    );
    assert_eq!(
        margin.get("default").and_then(TomlValue::as_float),
        Some(0.0)
    );
    assert_eq!(margin.get("min").and_then(TomlValue::as_float), Some(0.0));
    assert_eq!(
        denied_scopes(margin, "adaptive_bed_mesh_margin"),
        WHOLE_PRINT_ONLY
            .iter()
            .map(|scope| (*scope).to_owned())
            .collect::<Vec<_>>()
    );

    // The real manifest defaults resolve through the shared registry/resolver.
    let resolved = resolve_scope_stack(
        &registry(),
        &ScopedConfig::default(),
        &ResolutionTarget::default(),
        &ExpansionContext::default(),
    )
    .expect("bed-mesh defaults must resolve");
    assert_eq!(
        resolved.extensions.get("bed_mesh_min"),
        Some(&point(-99999.0, -99999.0))
    );
    assert_eq!(
        resolved.extensions.get("bed_mesh_max"),
        Some(&point(99999.0, 99999.0))
    );
    assert_eq!(
        resolved.extensions.get("bed_mesh_probe_distance"),
        Some(&point(50.0, 50.0))
    );
    assert_eq!(
        resolved.extensions.get("adaptive_bed_mesh_margin"),
        Some(&ConfigValue::Float(0.0))
    );
}

// ---------------------------------------------------------------------------
// AC-1: default bounds follow small vs large moved bounding box
// ---------------------------------------------------------------------------

#[test]
fn defaults_small_large_bbox() {
    let small_commands = [
        move_xy(20.0, 30.0),
        // Incomplete XY moves must not participate in the bbox.
        GCodeCommand::Move {
            x: Some(999.0),
            y: None,
            z: Some(0.2),
            e: None,
            f: Some(9000.0),
            role: ExtrusionRole::OuterWall,
        },
        GCodeCommand::Move {
            x: None,
            y: Some(999.0),
            z: Some(0.2),
            e: None,
            f: Some(9000.0),
            role: ExtrusionRole::OuterWall,
        },
        move_xy(10.0, 20.0),
    ];
    let large_commands = [move_xy(200.0, 150.0), move_xy(0.0, 0.0)];

    let (small_raw, small_logs) = render(defaults_config(ALL_TOKENS_TEMPLATE), &small_commands);
    let (large_raw, large_logs) = render(defaults_config(ALL_TOKENS_TEMPLATE), &large_commands);
    assert_no_unresolved(&small_logs);
    assert_no_unresolved(&large_logs);

    // Small 10x10 box, 50 mm spacing -> ceil(10/50)+1 = 2 -> floor 3 per axis.
    assert_eq!(
        small_raw,
        vec!["MESH min=10,20 max=20,30 count=3,3 algo=bicubic".to_string()]
    );
    // Large 200x150 box -> ceil(200/50)+1 = 5, ceil(150/50)+1 = 4.
    assert_eq!(
        large_raw,
        vec!["MESH min=0,0 max=200,150 count=5,4 algo=bicubic".to_string()]
    );

    // Larger box counts are no smaller; algorithm is selected from the product.
    let parse_counts = |raw: &str| -> (i64, i64) {
        let token = raw
            .split("count=")
            .nth(1)
            .and_then(|tail| tail.split_whitespace().next())
            .expect("count pair present");
        let mut parts = token.split(',');
        let x = parts.next().expect("count x").parse().expect("int x");
        let y = parts.next().expect("count y").parse().expect("int y");
        (x, y)
    };
    let (small_x, small_y) = parse_counts(&small_raw[0]);
    let (large_x, large_y) = parse_counts(&large_raw[0]);
    assert!(large_x >= small_x && large_y >= small_y);
    assert_eq!(
        bed_mesh_algorithm(large_x, large_y),
        if large_x * large_y <= 6 {
            "lagrange"
        } else {
            "bicubic"
        }
    );
}

#[test]
fn empty_stream_emits_origin_degenerate_box_without_unresolved_tokens() {
    // Canonical `BoundingBoxf` over an empty point set stays at min = max =
    // (0, 0): bounds clamp to that degenerate box, counts stay at the minimum
    // 3 (Klipper raises to 4), and every derived token still resolves.
    let (raw, logs) = render(defaults_config(ALL_TOKENS_TEMPLATE), &[]);
    assert_no_unresolved(&logs);
    assert_eq!(
        raw,
        vec!["MESH min=0,0 max=0,0 count=3,3 algo=bicubic".to_string()]
    );

    let mut klipper = defaults_config(ALL_TOKENS_TEMPLATE);
    klipper.insert(
        "gcode_flavor".to_owned(),
        ConfigValue::String("klipper".to_owned()),
    );
    let (raw, logs) = render(klipper, &[GCodeCommand::FanSpeed { value: 128 }]);
    assert_no_unresolved(&logs);
    assert_eq!(
        raw,
        vec!["MESH min=0,0 max=0,0 count=4,4 algo=bicubic".to_string()]
    );
}

// ---------------------------------------------------------------------------
// AC-2: margin expands unclamped bounds by exactly the margin in mm
// ---------------------------------------------------------------------------

#[test]
fn margin_expands_bounds() {
    let mut config = defaults_config(ALL_TOKENS_TEMPLATE);
    config.insert(
        "adaptive_bed_mesh_margin".to_owned(),
        ConfigValue::Float(2.5),
    );
    let commands = [move_xy(10.0, 20.0), move_xy(20.0, 30.0)];
    let (raw, logs) = render(config, &commands);
    assert_no_unresolved(&logs);
    assert_eq!(
        raw,
        vec!["MESH min=7.5,17.5 max=22.5,32.5 count=3,3 algo=bicubic".to_string()]
    );
}

// ---------------------------------------------------------------------------
// AC-3: configured limits clamp each bound independently
// ---------------------------------------------------------------------------

#[test]
fn configured_bounds_clamp() {
    let mut config = base_config();
    config.insert(
        "machine_start_gcode".to_owned(),
        ConfigValue::String(ALL_TOKENS_TEMPLATE.to_owned()),
    );
    config.insert("bed_mesh_min".to_owned(), point(0.0, 10.0));
    config.insert("bed_mesh_max".to_owned(), point(100.0, 80.0));
    config.insert("bed_mesh_probe_distance".to_owned(), point(50.0, 50.0));
    config.insert(
        "adaptive_bed_mesh_margin".to_owned(),
        ConfigValue::Float(2.0),
    );
    // Moved bbox x [5, 120], y [-5, 60]; expanded by 2 -> x [3, 122], y [-7, 62].
    let commands = [move_xy(5.0, -5.0), move_xy(120.0, 60.0)];
    let (raw, logs) = render(config, &commands);
    assert_no_unresolved(&logs);
    // min_x = max(0, 3) = 3; min_y = max(10, -7) = 10;
    // max_x = min(100, 122) = 100; max_y = min(80, 62) = 62.
    assert_eq!(
        raw,
        vec!["MESH min=3,10 max=100,62 count=3,3 algo=bicubic".to_string()]
    );
}

// ---------------------------------------------------------------------------
// AC-4: probe-distance floor at 1.0 mm and per-axis minimum 3
// ---------------------------------------------------------------------------

#[test]
fn probe_distance_floor() {
    let commands = [move_xy(0.0, 0.0), move_xy(10.0, 10.0)];

    let mut floored = defaults_config(ALL_TOKENS_TEMPLATE);
    floored.insert("bed_mesh_probe_distance".to_owned(), point(0.25, 0.5));
    let (raw, logs) = render(floored, &commands);
    assert_no_unresolved(&logs);
    // Both distances floor to 1.0: ceil(10/1)+1 = 11 per axis.
    assert_eq!(
        raw,
        vec!["MESH min=0,0 max=10,10 count=11,11 algo=bicubic".to_string()]
    );

    let mut asymmetric = defaults_config(ALL_TOKENS_TEMPLATE);
    asymmetric.insert("bed_mesh_probe_distance".to_owned(), point(2.0, 0.25));
    let (raw, logs) = render(asymmetric, &commands);
    assert_no_unresolved(&logs);
    // X keeps 2.0: ceil(10/2)+1 = 6; Y floors to 1.0: 11.
    assert_eq!(
        raw,
        vec!["MESH min=0,0 max=10,10 count=6,11 algo=bicubic".to_string()]
    );

    let mut tiny = defaults_config(ALL_TOKENS_TEMPLATE);
    tiny.insert("bed_mesh_probe_distance".to_owned(), point(50.0, 50.0));
    let (raw, logs) = render(tiny, &[move_xy(0.0, 0.0), move_xy(0.5, 0.5)]);
    assert_no_unresolved(&logs);
    // ceil(0.5/50)+1 = 2 -> each axis stays at least 3.
    assert_eq!(
        raw,
        vec!["MESH min=0,0 max=0.5,0.5 count=3,3 algo=bicubic".to_string()]
    );

    let mut zero_distance = defaults_config(ALL_TOKENS_TEMPLATE);
    zero_distance.insert("bed_mesh_probe_distance".to_owned(), point(0.0, 50.0));
    let (raw, logs) = render(zero_distance, &commands);
    assert_no_unresolved(&logs);
    assert_eq!(
        raw,
        vec!["MESH min=0,0 max=10,10 count=11,3 algo=bicubic".to_string()]
    );
}

// ---------------------------------------------------------------------------
// AC-5: algorithm boundary and exact integer probe counts
// ---------------------------------------------------------------------------

#[test]
fn algorithm_boundary() {
    // Canonical `GCode::_do_export`: lagrange iff count product <= 6.
    assert_eq!(
        bed_mesh_algorithm(2, 3),
        "lagrange",
        "product 6 -> lagrange"
    );
    assert_eq!(
        bed_mesh_algorithm(1, 6),
        "lagrange",
        "product 6 -> lagrange"
    );
    assert_eq!(bed_mesh_algorithm(2, 4), "bicubic", "product 8 -> bicubic");
    assert_eq!(bed_mesh_algorithm(3, 3), "bicubic", "product 9 -> bicubic");

    // End-to-end, the canonical minimum-3 floor means every emitted product is
    // at least 9, so emitted placeholders select bicubic; pin exact counts.
    let (small_raw, small_logs) = render(
        defaults_config(ALL_TOKENS_TEMPLATE),
        &[move_xy(0.0, 0.0), move_xy(10.0, 10.0)],
    );
    assert_no_unresolved(&small_logs);
    assert_eq!(
        small_raw,
        vec!["MESH min=0,0 max=10,10 count=3,3 algo=bicubic".to_string()],
        "min-3 floor gives 3x3 = product 9 -> bicubic"
    );

    let (large_raw, large_logs) = render(
        defaults_config(ALL_TOKENS_TEMPLATE),
        &[move_xy(0.0, 0.0), move_xy(101.0, 101.0)],
    );
    assert_no_unresolved(&large_logs);
    assert_eq!(
        large_raw,
        vec!["MESH min=0,0 max=101,101 count=4,4 algo=bicubic".to_string()],
        "ceil(101/50)+1 = 4 per axis"
    );
}

// ---------------------------------------------------------------------------
// AC-6: Klipper per-axis floor 4 and missing-flavor Marlin fallback
// ---------------------------------------------------------------------------

#[test]
fn klipper_and_missing_flavor() {
    let commands = [move_xy(0.0, 0.0), move_xy(10.0, 10.0)];

    let mut klipper = defaults_config(ALL_TOKENS_TEMPLATE);
    klipper.insert(
        "gcode_flavor".to_owned(),
        ConfigValue::String("klipper".to_owned()),
    );
    let (raw, logs) = render(klipper, &commands);
    assert_no_unresolved(&logs);
    assert_eq!(
        raw,
        vec!["MESH min=0,0 max=10,10 count=4,4 algo=bicubic".to_string()],
        "Klipper raises 3x3 counts to at least 4 per axis"
    );

    let (raw, logs) = render(defaults_config(ALL_TOKENS_TEMPLATE), &commands);
    assert_no_unresolved(&logs);
    assert_eq!(
        raw,
        vec!["MESH min=0,0 max=10,10 count=3,3 algo=bicubic".to_string()],
        "absent gcode_flavor uses Marlin behavior without failing substitution"
    );

    let mut marlin2 = defaults_config(ALL_TOKENS_TEMPLATE);
    marlin2.insert(
        "gcode_flavor".to_owned(),
        ConfigValue::String("marlin2".to_owned()),
    );
    let (raw, logs) = render(marlin2, &commands);
    assert_no_unresolved(&logs);
    assert_eq!(
        raw,
        vec!["MESH min=0,0 max=10,10 count=3,3 algo=bicubic".to_string()],
        "non-Klipper flavor keeps the minimum-3 counts"
    );
}

// ---------------------------------------------------------------------------
// AC-7: machine_start_gcode resolves every derived token with no warning
// ---------------------------------------------------------------------------

#[test]
fn template_substitution_end_to_end() {
    let template = "START\n\
        X:[adaptive_bed_mesh_min_x],[adaptive_bed_mesh_min_y],[adaptive_bed_mesh_max_x],[adaptive_bed_mesh_max_y]\n\
        P:[bed_mesh_probe_count_x],[bed_mesh_probe_count_y]\n\
        A:[bed_mesh_algo]\n\
        RAW:[bed_mesh_min]\n\
        END";
    let mut config = defaults_config(template);
    config.insert(
        "adaptive_bed_mesh_margin".to_owned(),
        ConfigValue::Float(2.5),
    );
    let commands = [move_xy(-5.0, -5.0), move_xy(25.0, 15.0)];
    let (raw, logs) = render(config, &commands);

    assert_eq!(raw.len(), 1, "single machine_start_gcode raw block");
    let resolved = &raw[0];
    assert_eq!(
        resolved,
        "START\n\
         X:-7.5,-7.5,27.5,17.5\n\
         P:3,3\n\
         A:bicubic\n\
         RAW:[bed_mesh_min]\n\
         END"
    );
    assert!(
        !resolved.contains("[adaptive_bed_mesh_min_x]")
            && !resolved.contains("[adaptive_bed_mesh_min_y]")
            && !resolved.contains("[adaptive_bed_mesh_max_x]")
            && !resolved.contains("[adaptive_bed_mesh_max_y]")
            && !resolved.contains("[bed_mesh_probe_count_x]")
            && !resolved.contains("[bed_mesh_probe_count_y]")
            && !resolved.contains("[bed_mesh_algo]"),
        "every derived token must resolve: {resolved}"
    );
    assert!(
        logs.iter().all(|line| !line.contains("[adaptive_bed_mesh")
            && !line.contains("[bed_mesh_probe_count")
            && !line.contains("[bed_mesh_algo]")),
        "no unresolved warning may name a derived bed-mesh token: {logs:?}"
    );
    // The raw inputs are not published as placeholders; only the raw token
    // remains verbatim and warns.
    assert!(
        logs.iter()
            .any(|line| line.contains("unresolved") && line.contains("[bed_mesh_min]")),
        "raw [bed_mesh_min] must stay unresolved and warn: {logs:?}"
    );
}

// ---------------------------------------------------------------------------
// AC-N1: malformed point values / negative probe distance rejected
// ---------------------------------------------------------------------------

#[test]
fn malformed_point_type_rejected() {
    let registry = registry();
    let resolve_with = |key: &str, value: ConfigValue| -> ResolutionError {
        let scoped = ScopedConfig {
            deltas: BTreeMap::from([(
                ConfigScope::Global,
                ScopeDelta {
                    values: BTreeMap::from([(key.to_owned(), value)]),
                },
            )]),
            ..ScopedConfig::default()
        };
        resolve_scope_stack(
            &registry,
            &scoped,
            &ResolutionTarget::default(),
            &ExpansionContext::default(),
        )
        .expect_err("malformed bed-mesh value must be rejected")
    };

    // Non-list value for a point input rejects with TypeMismatch naming the key.
    let error = resolve_with("bed_mesh_min", ConfigValue::String("0,0".to_owned()));
    match error {
        ResolutionError::Application(ConfigResolutionError::TypeMismatch { key, .. }) => {
            assert_eq!(key, "bed_mesh_min");
        }
        other => panic!("expected TypeMismatch for bed_mesh_min, got {other:?}"),
    }

    // Non-numeric list element rejects with TypeMismatch naming the key.
    let error = resolve_with(
        "bed_mesh_max",
        ConfigValue::List(vec![
            ConfigValue::String("bad".to_owned()),
            ConfigValue::Float(10.0),
        ]),
    );
    match error {
        ResolutionError::Application(ConfigResolutionError::TypeMismatch { key, .. }) => {
            assert_eq!(key, "bed_mesh_max");
        }
        other => panic!("expected TypeMismatch for bed_mesh_max, got {other:?}"),
    }

    // Negative probe distance rejects through the declared component minimum.
    let error = resolve_with(
        "bed_mesh_probe_distance",
        ConfigValue::List(vec![ConfigValue::Float(-1.0), ConfigValue::Float(50.0)]),
    );
    match error {
        ResolutionError::Application(ConfigResolutionError::OutOfRange {
            key, min, index, ..
        }) => {
            assert_eq!(key, "bed_mesh_probe_distance");
            assert_eq!(min, Some(0.0));
            assert_eq!(index, Some(0));
        }
        other => panic!("expected OutOfRange for bed_mesh_probe_distance, got {other:?}"),
    }

    // The two-element shape itself is enforced at module config construction
    // (the resolver's float-list arm leaves list length to consumers).
    for (key, bad) in [
        (
            "bed_mesh_min",
            ConfigValue::List(vec![ConfigValue::Float(1.0)]),
        ),
        (
            "bed_mesh_max",
            ConfigValue::List(vec![
                ConfigValue::Float(1.0),
                ConfigValue::Float(2.0),
                ConfigValue::Float(3.0),
            ]),
        ),
        ("bed_mesh_probe_distance", ConfigValue::Float(50.0)),
    ] {
        let mut config = base_config();
        config.insert(key.to_owned(), bad);
        let view = ConfigView::from_map(config);
        let error = MachineGcodeEmit::from_config(&view)
            .err()
            .unwrap_or_else(|| panic!("{key}: malformed point must be rejected"));
        let message = error.to_string();
        assert!(
            message.contains("TypeMismatch") && message.contains(key),
            "{key}: error must name TypeMismatch and the key: {message}"
        );
    }
}

// ---------------------------------------------------------------------------
// AC-N2: no serializer / ORCA_CONFIG_PADDING row for the bed-mesh keys
// ---------------------------------------------------------------------------

// test-quality: migration guard — pins absence of bed-mesh serialization and
// ORCA_CONFIG_PADDING rows per packet 26 AC-N2 until a compile-witness guard exists
#[test]
fn no_serialize_padding_change() {
    const SERIALIZE_SOURCE: &str = include_str!("../../../../crates/slicer-gcode/src/serialize.rs");
    const COMPAT_ORCA_SOURCE: &str =
        include_str!("../../../../crates/slicer-gcode/src/compat/orca.rs");
    for key in [
        "bed_mesh_min",
        "bed_mesh_max",
        "bed_mesh_probe_distance",
        "adaptive_bed_mesh_margin",
    ] {
        assert!(
            !SERIALIZE_SOURCE.contains(key),
            "{key} must not appear in crates/slicer-gcode/src/serialize.rs"
        );
        assert!(
            !COMPAT_ORCA_SOURCE.contains(key),
            "{key} must not appear in ORCA_CONFIG_PADDING / compat/orca.rs"
        );
    }
    assert!(
        COMPAT_ORCA_SOURCE.contains("pub const ORCA_CONFIG_PADDING"),
        "compat/orca.rs must still define ORCA_CONFIG_PADDING"
    );
}
