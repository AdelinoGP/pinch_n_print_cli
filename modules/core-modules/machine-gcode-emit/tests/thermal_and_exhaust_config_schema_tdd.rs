//! Packet 66 (P92) manifest guard: `machine-gcode-emit.toml` declares the
//! per-filament thermal, chamber, vitrification, and air-filtration keys with
//! canonical types, defaults, bounds, vector scopes, and denied scopes.
//!
//! Oracle: `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp`
//! (`init_fff_params` / `filament_options_with_variant`, `max_temp = 1500`).

#![allow(missing_docs)]

use toml::Value;

const TOOL_CAPABLE: &[&str] = &["object", "layer_range", "modifier", "paint_semantic"];
const WHOLE_PRINT_ONLY: &[&str] = &[
    "object",
    "layer_range",
    "modifier",
    "paint_semantic",
    "extruder",
    "tool",
];

fn manifest() -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("machine-gcode-emit.toml");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "machine-gcode-emit.toml must be readable at {}: {e}",
            path.display()
        )
    });
    text.parse::<Value>()
        .expect("machine-gcode-emit.toml must parse as TOML")
}

fn schema_entry<'a>(manifest: &'a Value, key: &str) -> &'a Value {
    manifest
        .get("config")
        .and_then(|c| c.get("schema"))
        .and_then(|s| s.get(key))
        .unwrap_or_else(|| panic!("machine-gcode-emit.toml is missing [config.schema.{key}]"))
}

fn denied(entry: &Value, key: &str) -> Vec<String> {
    entry
        .get("denied_scopes")
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("{key} must declare denied_scopes"))
        .iter()
        .map(|item| {
            item.as_str()
                .unwrap_or_else(|| panic!("{key}: denied_scopes entries must be strings"))
                .to_owned()
        })
        .collect()
}

fn assert_int_key(
    m: &Value,
    key: &str,
    default: i64,
    min: Option<i64>,
    max: Option<i64>,
    vector_scope: &str,
    denied_scopes: &[&str],
) {
    let entry = schema_entry(m, key);
    assert_eq!(
        entry.get("type").and_then(Value::as_str),
        Some("int"),
        "{key}: canonical type is int"
    );
    assert_eq!(
        entry.get("default").and_then(Value::as_integer),
        Some(default),
        "{key}: canonical default"
    );
    match min {
        Some(expected) => assert_eq!(
            entry.get("min").and_then(Value::as_integer),
            Some(expected),
            "{key}: canonical min"
        ),
        None => assert!(
            entry.get("min").is_none(),
            "{key}: canonical declares no min, got {:?}",
            entry.get("min")
        ),
    }
    match max {
        Some(expected) => assert_eq!(
            entry.get("max").and_then(Value::as_integer),
            Some(expected),
            "{key}: canonical max"
        ),
        None => assert!(
            entry.get("max").is_none(),
            "{key}: canonical declares no max, got {:?}",
            entry.get("max")
        ),
    }
    assert_eq!(
        entry.get("vector_scope").and_then(Value::as_str),
        Some(vector_scope),
        "{key}: vector_scope"
    );
    assert_eq!(
        denied(entry, key),
        denied_scopes
            .iter()
            .map(|scope| (*scope).to_owned())
            .collect::<Vec<_>>(),
        "{key}: denied_scopes"
    );
}

fn assert_bool_key(
    m: &Value,
    key: &str,
    default: bool,
    vector_scope: &str,
    denied_scopes: &[&str],
) {
    let entry = schema_entry(m, key);
    assert_eq!(
        entry.get("type").and_then(Value::as_str),
        Some("bool"),
        "{key}: canonical type is bool"
    );
    assert_eq!(
        entry.get("default").and_then(Value::as_bool),
        Some(default),
        "{key}: canonical default"
    );
    assert_eq!(
        entry.get("vector_scope").and_then(Value::as_str),
        Some(vector_scope),
        "{key}: vector_scope"
    );
    assert_eq!(
        denied(entry, key),
        denied_scopes
            .iter()
            .map(|scope| (*scope).to_owned())
            .collect::<Vec<_>>(),
        "{key}: denied_scopes"
    );
}

#[test]
fn nozzle_temperature_keys_declared_canonically() {
    let m = manifest();
    assert_int_key(
        &m,
        "nozzle_temperature",
        200,
        Some(0),
        Some(1500),
        "tool",
        TOOL_CAPABLE,
    );
    // Updated from the legacy scalar default 215 / max 300 to canonical 200 /
    // 1500 with `vector_scope = "tool"`.
    assert_int_key(
        &m,
        "nozzle_temperature_initial_layer",
        200,
        Some(0),
        Some(1500),
        "tool",
        TOOL_CAPABLE,
    );
}

#[test]
fn chamber_and_vitrification_keys_declared_canonically() {
    let m = manifest();
    assert_int_key(
        &m,
        "chamber_temperature",
        0,
        Some(0),
        Some(1500),
        "tool",
        TOOL_CAPABLE,
    );
    assert_int_key(
        &m,
        "chamber_minimal_temperature",
        0,
        Some(0),
        Some(1500),
        "tool",
        TOOL_CAPABLE,
    );
    assert_int_key(
        &m,
        "temperature_vitrification",
        100,
        None,
        None,
        "tool",
        TOOL_CAPABLE,
    );
}

#[test]
fn chamber_control_and_exhaust_fan_keys_declared_canonically() {
    let m = manifest();
    assert_bool_key(
        &m,
        "activate_chamber_temp_control",
        false,
        "tool",
        TOOL_CAPABLE,
    );
    assert_bool_key(&m, "support_air_filtration", true, "none", WHOLE_PRINT_ONLY);
    assert_bool_key(&m, "activate_air_filtration", false, "tool", TOOL_CAPABLE);
    assert_bool_key(
        &m,
        "activate_air_filtration_during_print",
        true,
        "tool",
        TOOL_CAPABLE,
    );
    assert_bool_key(
        &m,
        "activate_air_filtration_on_completion",
        true,
        "tool",
        TOOL_CAPABLE,
    );
    assert_int_key(
        &m,
        "during_print_exhaust_fan_speed",
        60,
        Some(0),
        Some(100),
        "tool",
        TOOL_CAPABLE,
    );
    assert_int_key(
        &m,
        "complete_print_exhaust_fan_speed",
        80,
        Some(0),
        Some(100),
        "tool",
        TOOL_CAPABLE,
    );
    assert_bool_key(&m, "auxiliary_fan", false, "none", WHOLE_PRINT_ONLY);
}
