//! Packet 67 AC-1 manifest guard: `wipe-tower.toml` and
//! `machine-gcode-emit.toml` declare the MMU hardware / SEMM choreography keys
//! with canonical types, defaults, bounds, vector scopes, and denied scopes.
//!
//! Oracle: `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp`
//! (`init_fff_params`) and the packet 67 key disposition table.

#![allow(missing_docs)]

use toml::Value;

const TOOL_CAPABLE: &[&str] = &["object", "layer_range", "modifier", "paint_semantic"];
const EXTRUDER_CAPABLE: &[&str] = &["object", "layer_range", "modifier", "paint_semantic"];
const WHOLE_PRINT_ONLY: &[&str] = &[
    "object",
    "layer_range",
    "modifier",
    "paint_semantic",
    "extruder",
    "tool",
];

fn manifest(relative: &str) -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("manifest must be readable at {}: {e}", path.display()));
    text.parse::<Value>()
        .unwrap_or_else(|e| panic!("{} must parse as TOML: {e}", path.display()))
}

fn schema_entry<'a>(m: &'a Value, key: &str) -> &'a Value {
    m.get("config")
        .and_then(|c| c.get("schema"))
        .and_then(|s| s.get(key))
        .unwrap_or_else(|| panic!("manifest is missing [config.schema.{key}]"))
}

fn schema_has(m: &Value, key: &str) -> bool {
    m.get("config")
        .and_then(|c| c.get("schema"))
        .and_then(|s| s.get(key))
        .is_some()
}

fn denied(entry: &Value, key: &str) -> Vec<String> {
    entry
        .get("denied_scopes")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| {
                    item.as_str()
                        .unwrap_or_else(|| panic!("{key}: denied_scopes entries must be strings"))
                        .to_owned()
                })
                .collect()
        })
        .unwrap_or_default()
}

fn assert_denied(entry: &Value, key: &str, expected: &[&str]) {
    assert_eq!(
        denied(entry, key),
        expected
            .iter()
            .map(|scope| (*scope).to_owned())
            .collect::<Vec<_>>(),
        "{key}: denied_scopes must be {expected:?}"
    );
}

fn assert_vector_scope(entry: &Value, key: &str, expected: &str) {
    assert_eq!(
        entry.get("vector_scope").and_then(Value::as_str),
        Some(expected),
        "{key}: vector_scope must be {expected}"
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
        "{key}: type"
    );
    assert_eq!(
        entry.get("default").and_then(Value::as_bool),
        Some(default),
        "{key}: default"
    );
    assert_vector_scope(entry, key, vector_scope);
    assert_denied(entry, key, denied_scopes);
}

fn assert_float_key(
    m: &Value,
    key: &str,
    default: Option<f64>,
    min: Option<f64>,
    max: Option<f64>,
    vector_scope: &str,
    denied_scopes: &[&str],
) {
    let entry = schema_entry(m, key);
    assert_eq!(
        entry.get("type").and_then(Value::as_str),
        Some("float"),
        "{key}: type"
    );
    match default {
        Some(expected) => assert_eq!(
            entry.get("default").and_then(Value::as_float),
            Some(expected),
            "{key}: default"
        ),
        None => assert!(
            entry.get("default").is_none(),
            "{key}: must carry no default, got {:?}",
            entry.get("default")
        ),
    }
    match min {
        Some(expected) => assert_eq!(
            entry.get("min").and_then(Value::as_float),
            Some(expected),
            "{key}: min"
        ),
        None => assert!(
            entry.get("min").is_none(),
            "{key}: no min declared, got {:?}",
            entry.get("min")
        ),
    }
    match max {
        Some(expected) => assert_eq!(
            entry.get("max").and_then(Value::as_float),
            Some(expected),
            "{key}: max"
        ),
        None => assert!(
            entry.get("max").is_none(),
            "{key}: no max declared, got {:?}",
            entry.get("max")
        ),
    }
    assert_vector_scope(entry, key, vector_scope);
    assert_denied(entry, key, denied_scopes);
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
        "{key}: type"
    );
    assert_eq!(
        entry.get("default").and_then(Value::as_integer),
        Some(default),
        "{key}: default"
    );
    match min {
        Some(expected) => assert_eq!(
            entry.get("min").and_then(Value::as_integer),
            Some(expected),
            "{key}: min"
        ),
        None => assert!(
            entry.get("min").is_none(),
            "{key}: no min declared, got {:?}",
            entry.get("min")
        ),
    }
    match max {
        Some(expected) => assert_eq!(
            entry.get("max").and_then(Value::as_integer),
            Some(expected),
            "{key}: max"
        ),
        None => assert!(
            entry.get("max").is_none(),
            "{key}: no max declared, got {:?}",
            entry.get("max")
        ),
    }
    assert_vector_scope(entry, key, vector_scope);
    assert_denied(entry, key, denied_scopes);
}

fn assert_string_key(
    m: &Value,
    key: &str,
    default: Option<&str>,
    vector_scope: &str,
    denied_scopes: &[&str],
) {
    let entry = schema_entry(m, key);
    assert_eq!(
        entry.get("type").and_then(Value::as_str),
        Some("string"),
        "{key}: type"
    );
    match default {
        Some(expected) => assert_eq!(
            entry.get("default").and_then(Value::as_str),
            Some(expected),
            "{key}: default"
        ),
        None => assert!(
            entry.get("default").is_none(),
            "{key}: must carry no default, got {:?}",
            entry.get("default")
        ),
    }
    assert_vector_scope(entry, key, vector_scope);
    assert_denied(entry, key, denied_scopes);
}

const CANONICAL_RAMMING_PARAMETERS: &str = "120 100 6.6 6.8 7.2 7.6 7.9 8.2 8.7 9.4 9.9 10.0| 0.05 6.6 0.45 6.8 0.95 7.8 1.45 8.3 1.95 9.7 2.45 10 2.95 7.6 3.45 7.6 3.95 7.6 4.45 7.6 4.95 7.6";

#[test]
fn wipe_tower_declares_packet67_mmu_and_extruder_keys() {
    let m = manifest("wipe-tower.toml");

    assert_bool_key(
        &m,
        "single_extruder_multi_material",
        true,
        "none",
        WHOLE_PRINT_ONLY,
    );
    assert_string_key(
        &m,
        "filament_ramming_parameters",
        Some(CANONICAL_RAMMING_PARAMETERS),
        "tool",
        TOOL_CAPABLE,
    );
    assert_bool_key(
        &m,
        "filament_multitool_ramming",
        false,
        "tool",
        TOOL_CAPABLE,
    );
    assert_float_key(
        &m,
        "filament_multitool_ramming_volume",
        Some(10.0),
        Some(0.0),
        None,
        "tool",
        TOOL_CAPABLE,
    );
    assert_float_key(
        &m,
        "filament_multitool_ramming_flow",
        Some(10.0),
        Some(0.0),
        None,
        "tool",
        TOOL_CAPABLE,
    );
    assert_string_key(
        &m,
        "extruder_printable_area",
        None,
        "extruder",
        EXTRUDER_CAPABLE,
    );
    assert_float_key(
        &m,
        "extruder_printable_height",
        Some(0.0),
        Some(0.0),
        Some(1000.0),
        "extruder",
        EXTRUDER_CAPABLE,
    );

    // Migrated from `float-list` to ADR-0075 scalar `tool` scope.
    assert_float_key(
        &m,
        "filament_minimal_purge_on_wipe_tower",
        Some(15.0),
        Some(0.0),
        None,
        "tool",
        TOOL_CAPABLE,
    );
    assert_eq!(
        schema_entry(&m, "filament_minimal_purge_on_wipe_tower")
            .get("type")
            .and_then(Value::as_str),
        Some("float"),
        "filament_minimal_purge_on_wipe_tower must be a scalar float after migration"
    );

    // Excluded ticket-119 key (Rule 1 & Rule 3: zero WipeTower2.cpp read sites).
    assert!(
        !schema_has(&m, "filament_change_length"),
        "filament_change_length must not be declared in wipe-tower.toml"
    );
}

#[test]
fn machine_gcode_emit_declares_packet67_semm_and_hardware_keys() {
    let m = manifest("../machine-gcode-emit/machine-gcode-emit.toml");

    // Gate + five P21 hardware keys.
    assert_bool_key(
        &m,
        "single_extruder_multi_material",
        true,
        "none",
        WHOLE_PRINT_ONLY,
    );
    assert_float_key(
        &m,
        "cooling_tube_retraction",
        Some(91.5),
        Some(0.0),
        None,
        "none",
        WHOLE_PRINT_ONLY,
    );
    assert_float_key(
        &m,
        "cooling_tube_length",
        Some(5.0),
        Some(0.0),
        None,
        "none",
        WHOLE_PRINT_ONLY,
    );
    assert_float_key(
        &m,
        "parking_pos_retraction",
        Some(92.0),
        Some(0.0),
        None,
        "none",
        WHOLE_PRINT_ONLY,
    );
    assert_float_key(
        &m,
        "extra_loading_move",
        Some(-2.0),
        None,
        None,
        "none",
        WHOLE_PRINT_ONLY,
    );
    assert_bool_key(
        &m,
        "high_current_on_filament_swap",
        false,
        "none",
        WHOLE_PRINT_ONLY,
    );

    // Ten Tier D per-tool SEMM keys.
    assert_float_key(
        &m,
        "filament_unloading_speed_start",
        Some(100.0),
        Some(0.0),
        None,
        "tool",
        TOOL_CAPABLE,
    );
    assert_float_key(
        &m,
        "filament_unloading_speed",
        Some(90.0),
        Some(0.0),
        None,
        "tool",
        TOOL_CAPABLE,
    );
    assert_float_key(
        &m,
        "filament_loading_speed_start",
        Some(3.0),
        Some(0.0),
        None,
        "tool",
        TOOL_CAPABLE,
    );
    assert_float_key(
        &m,
        "filament_loading_speed",
        Some(28.0),
        Some(0.0),
        None,
        "tool",
        TOOL_CAPABLE,
    );
    assert_int_key(
        &m,
        "filament_cooling_moves",
        4,
        Some(0),
        Some(20),
        "tool",
        TOOL_CAPABLE,
    );
    assert_float_key(
        &m,
        "filament_cooling_initial_speed",
        Some(2.2),
        Some(0.0),
        None,
        "tool",
        TOOL_CAPABLE,
    );
    assert_float_key(
        &m,
        "filament_cooling_final_speed",
        Some(3.4),
        Some(0.0),
        None,
        "tool",
        TOOL_CAPABLE,
    );
    assert_float_key(
        &m,
        "filament_stamping_distance",
        Some(0.0),
        Some(0.0),
        None,
        "tool",
        TOOL_CAPABLE,
    );
    assert_float_key(
        &m,
        "filament_stamping_loading_speed",
        Some(0.0),
        Some(0.0),
        None,
        "tool",
        TOOL_CAPABLE,
    );
    assert_float_key(
        &m,
        "filament_toolchange_delay",
        Some(0.0),
        Some(0.0),
        None,
        "tool",
        TOOL_CAPABLE,
    );

    // Co-declarations: identical to their owners.
    assert_bool_key(
        &m,
        "enable_filament_ramming",
        true,
        "none",
        WHOLE_PRINT_ONLY,
    );
    assert_float_key(
        &m,
        "wipe_tower_x",
        Some(10.0),
        Some(0.0),
        Some(300.0),
        "none",
        &[],
    );
    assert_float_key(
        &m,
        "prime_tower_width",
        Some(60.0),
        Some(1.0),
        Some(100.0),
        "none",
        &[],
    );
    // Host-owned keys: no module default, no bounds.
    assert_float_key(&m, "line_width", None, None, None, "none", &[]);
    assert_float_key(&m, "travel_speed", None, None, None, "none", &[]);

    assert!(
        !schema_has(&m, "filament_change_length"),
        "filament_change_length must not be declared in machine-gcode-emit.toml"
    );
}

/// Both manifests must state the shared keys identically: type, default
/// string, bounds, vector scope, and denied scopes.
#[test]
fn wipe_tower_and_machine_gcode_emit_shared_declarations_match() {
    let wipe = manifest("wipe-tower.toml");
    let emit = manifest("../machine-gcode-emit/machine-gcode-emit.toml");
    for key in [
        "single_extruder_multi_material",
        "enable_filament_ramming",
        "wipe_tower_x",
        "prime_tower_width",
    ] {
        let a = schema_entry(&wipe, key);
        let b = schema_entry(&emit, key);
        for field in [
            "type",
            "default",
            "min",
            "max",
            "vector_scope",
            "denied_scopes",
        ] {
            assert_eq!(
                a.get(field),
                b.get(field),
                "shared key {key}: field {field} must match between wipe-tower and machine-gcode-emit"
            );
        }
    }
}
