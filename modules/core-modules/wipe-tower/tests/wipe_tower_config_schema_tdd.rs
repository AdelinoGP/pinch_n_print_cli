//! Packet 20 AC-1 manifest guard: `wipe-tower.toml` and
//! `machine-gcode-emit.toml` declare the prime-tower body keys with canonical
//! types, defaults, bounds, enum domains, vector scopes, and denied scopes.
//!
//! Oracle: `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp`
//! (`init_fff_params` / `WipeTower` / `timelapse_type`) and the packet 20
//! disposition table.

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

fn assert_float_key(
    m: &Value,
    key: &str,
    default: Option<f64>,
    min: Option<f64>,
    vector_scope: &str,
    denied_scopes: &[&str],
) {
    let entry = schema_entry(m, key);
    assert_eq!(
        entry.get("type").and_then(Value::as_str),
        Some("float"),
        "{key}: canonical type is float"
    );
    match default {
        Some(expected) => assert_eq!(
            entry.get("default").and_then(Value::as_float),
            Some(expected),
            "{key}: canonical default"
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
            "{key}: canonical min"
        ),
        None => assert!(
            entry.get("min").is_none(),
            "{key}: no min declared, got {:?}",
            entry.get("min")
        ),
    }
    assert_eq!(
        entry.get("vector_scope").and_then(Value::as_str),
        Some(vector_scope),
        "{key}: vector_scope"
    );
    assert_denied(entry, key, denied_scopes);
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
    assert_denied(entry, key, denied_scopes);
}

fn assert_int_key(
    m: &Value,
    key: &str,
    default: i64,
    min: Option<i64>,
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
            "{key}: no min declared, got {:?}",
            entry.get("min")
        ),
    }
    assert_eq!(
        entry.get("vector_scope").and_then(Value::as_str),
        Some(vector_scope),
        "{key}: vector_scope"
    );
    assert_denied(entry, key, denied_scopes);
}

fn assert_enum_key(
    m: &Value,
    key: &str,
    values: &[&str],
    default: &str,
    vector_scope: &str,
    denied_scopes: &[&str],
) {
    let entry = schema_entry(m, key);
    assert_eq!(
        entry.get("type").and_then(Value::as_str),
        Some("enum"),
        "{key}: canonical type is enum"
    );
    let declared: Vec<&str> = entry
        .get("values")
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("{key}: enum values array"))
        .iter()
        .map(|item| {
            item.as_str()
                .unwrap_or_else(|| panic!("{key}: enum values must be strings"))
        })
        .collect();
    assert_eq!(declared, values, "{key}: enum domain");
    assert_eq!(
        entry.get("default").and_then(Value::as_str),
        Some(default),
        "{key}: canonical default"
    );
    assert_eq!(
        entry.get("vector_scope").and_then(Value::as_str),
        Some(vector_scope),
        "{key}: vector_scope"
    );
    assert_denied(entry, key, denied_scopes);
}

fn assert_percent_key(m: &Value, key: &str, default: &str, min: i64, denied_scopes: &[&str]) {
    let entry = schema_entry(m, key);
    assert_eq!(
        entry.get("type").and_then(Value::as_str),
        Some("percent"),
        "{key}: canonical type is percent"
    );
    assert_eq!(
        entry.get("default").and_then(Value::as_str),
        Some(default),
        "{key}: canonical default"
    );
    assert_eq!(
        entry.get("min").and_then(Value::as_integer),
        Some(min),
        "{key}: canonical min"
    );
    assert_eq!(
        entry.get("unit").and_then(Value::as_str),
        Some("%"),
        "{key}: percent unit"
    );
    assert_eq!(
        entry.get("vector_scope").and_then(Value::as_str),
        Some("none"),
        "{key}: vector_scope"
    );
    assert_denied(entry, key, denied_scopes);
}

#[test]
fn wipe_tower_declares_prime_tower_body_keys() {
    let m = manifest("wipe-tower.toml");
    // Existing key picks up the packet-20 vector_scope/denied metadata.
    assert_bool_key(&m, "enable_prime_tower", false, "none", WHOLE_PRINT_ONLY);

    // Core `_20` keys.
    assert_float_key(
        &m,
        "wipe_tower_bridging",
        Some(10.0),
        None,
        "none",
        WHOLE_PRINT_ONLY,
    );
    assert_bool_key(
        &m,
        "wipe_tower_no_sparse_layers",
        false,
        "none",
        WHOLE_PRINT_ONLY,
    );
    assert_bool_key(
        &m,
        "prime_tower_skip_points",
        true,
        "none",
        WHOLE_PRINT_ONLY,
    );
    assert_int_key(
        &m,
        "wipe_tower_filament",
        0,
        Some(0),
        "none",
        WHOLE_PRINT_ONLY,
    );
    assert_enum_key(
        &m,
        "timelapse_type",
        &["traditional", "smooth"],
        "traditional",
        "none",
        WHOLE_PRINT_ONLY,
    );

    // Folded `_02` keys.
    assert_percent_key(&m, "prime_tower_infill_gap", "150%", 100, WHOLE_PRINT_ONLY);
    assert_float_key(
        &m,
        "prime_tower_brim_width",
        Some(3.0),
        Some(-1.0),
        "none",
        WHOLE_PRINT_ONLY,
    );
    assert_bool_key(
        &m,
        "prime_tower_enable_framework",
        false,
        "none",
        WHOLE_PRINT_ONLY,
    );

    // Host-owned `layer_height` co-declaration: no default (S9 prevents
    // RegistryWarning::ModuleDefaultForHostKey). Denied scopes are omitted on
    // purpose: other `layer_height` declarers allow per-layer height ranges and
    // the registry unions denials, so denying `layer_range` here would reject
    // every authored layer-height profile.
    let layer_height = schema_entry(&m, "layer_height");
    assert_eq!(
        layer_height.get("type").and_then(Value::as_str),
        Some("float"),
        "layer_height: host-co-declared float"
    );
    assert!(
        layer_height.get("default").is_none(),
        "layer_height: host-owned key must carry no module default, got {:?}",
        layer_height.get("default")
    );
    assert_eq!(
        layer_height.get("min").and_then(Value::as_float),
        Some(0.01),
        "layer_height: canonical min"
    );
    assert_eq!(
        layer_height.get("unit").and_then(Value::as_str),
        Some("mm"),
        "layer_height: unit"
    );
    assert_eq!(
        layer_height.get("vector_scope").and_then(Value::as_str),
        Some("none"),
        "layer_height: vector_scope"
    );

    // Folded `05(b)` key.
    let bed_exclude_area = schema_entry(&m, "bed_exclude_area");
    assert_eq!(
        bed_exclude_area.get("type").and_then(Value::as_str),
        Some("float-list"),
        "bed_exclude_area: canonical float-list"
    );
    assert!(
        bed_exclude_area.get("default").is_none(),
        "bed_exclude_area: must carry no default, got {:?}",
        bed_exclude_area.get("default")
    );
    assert_eq!(
        bed_exclude_area.get("vector_scope").and_then(Value::as_str),
        Some("none"),
        "bed_exclude_area: vector_scope"
    );
    assert_denied(bed_exclude_area, "bed_exclude_area", WHOLE_PRINT_ONLY);

    // Folded `166` keys.
    assert_float_key(
        &m,
        "filament_prime_volume",
        None,
        Some(1.0),
        "tool",
        TOOL_CAPABLE,
    );
    assert_bool_key(
        &m,
        "tool_change_on_wipe_tower",
        false,
        "none",
        WHOLE_PRINT_ONLY,
    );
}

#[test]
fn machine_gcode_emit_declares_and_reconciles_prime_tower_keys() {
    let wipe = manifest("wipe-tower.toml");
    let emit = manifest("../machine-gcode-emit/machine-gcode-emit.toml");

    assert_enum_key(
        &emit,
        "timelapse_type",
        &["traditional", "smooth"],
        "traditional",
        "none",
        WHOLE_PRINT_ONLY,
    );
    assert_bool_key(&emit, "enable_prime_tower", false, "none", WHOLE_PRINT_ONLY);
    assert_bool_key(
        &emit,
        "wait_for_temp_on_wipe_tower",
        false,
        "none",
        WHOLE_PRINT_ONLY,
    );

    // Co-declared keys must reconcile field-for-field in the registry
    // (`assemble_registry` rejects type/enum/vector-scope disagreement).
    for key in ["enable_prime_tower", "timelapse_type"] {
        let wipe_entry = schema_entry(&wipe, key);
        let emit_entry = schema_entry(&emit, key);
        assert_eq!(
            wipe_entry.get("type"),
            emit_entry.get("type"),
            "{key}: co-declared type must match"
        );
        assert_eq!(
            wipe_entry.get("default"),
            emit_entry.get("default"),
            "{key}: co-declared default must match"
        );
        assert_eq!(
            wipe_entry.get("values"),
            emit_entry.get("values"),
            "{key}: co-declared enum domain must match"
        );
        assert_eq!(
            deny_sets(wipe_entry),
            deny_sets(emit_entry),
            "{key}: co-declared denied scopes must match"
        );
        assert_eq!(
            wipe_entry.get("vector_scope"),
            emit_entry.get("vector_scope"),
            "{key}: co-declared vector_scope must match"
        );
    }
}

/// Packet 03 AC-1: the seven prime-tower interface / ramming / ironing keys
/// carry canonical types, defaults, bounds, vector scopes, and denied scopes.
#[test]
fn wipe_tower_declares_interface_ramming_and_ironing_keys() {
    let m = manifest("wipe-tower.toml");
    assert_bool_key(
        &m,
        "enable_tower_interface_features",
        false,
        "none",
        WHOLE_PRINT_ONLY,
    );
    assert_bool_key(
        &m,
        "enable_filament_ramming",
        true,
        "none",
        WHOLE_PRINT_ONLY,
    );
    assert_bool_key(
        &m,
        "prime_tower_flat_ironing",
        false,
        "none",
        WHOLE_PRINT_ONLY,
    );
    assert_float_key(
        &m,
        "filament_tower_interface_pre_extrusion_dist",
        Some(10.0),
        Some(0.0),
        "tool",
        TOOL_CAPABLE,
    );
    assert_float_key(
        &m,
        "filament_tower_interface_pre_extrusion_length",
        Some(0.0),
        Some(0.0),
        "tool",
        TOOL_CAPABLE,
    );
    assert_float_key(
        &m,
        "filament_tower_interface_purge_volume",
        Some(20.0),
        Some(0.0),
        "tool",
        TOOL_CAPABLE,
    );
    assert_float_key(
        &m,
        "filament_tower_ironing_area",
        Some(4.0),
        Some(0.0),
        "tool",
        TOOL_CAPABLE,
    );
}

/// Packet 03 AC-2 manifest half: `machine-gcode-emit.toml` declares the three
/// temperature/cooling keys and co-declares `enable_tower_interface_features`
/// identically to `wipe-tower.toml`.
#[test]
fn machine_gcode_emit_declares_interface_tower_keys_and_shared_gate() {
    let wipe = manifest("wipe-tower.toml");
    let emit = manifest("../machine-gcode-emit/machine-gcode-emit.toml");

    assert_int_key(
        &emit,
        "filament_tower_interface_print_temp",
        -1,
        Some(-1),
        "tool",
        TOOL_CAPABLE,
    );
    assert_bool_key(
        &emit,
        "enable_tower_interface_cooldown_during_tower",
        false,
        "none",
        WHOLE_PRINT_ONLY,
    );
    assert_float_key(
        &emit,
        "filament_cooling_before_tower",
        Some(10.0),
        None,
        "tool",
        TOOL_CAPABLE,
    );
    assert_bool_key(
        &emit,
        "enable_tower_interface_features",
        false,
        "none",
        WHOLE_PRINT_ONLY,
    );

    let wipe_entry = schema_entry(&wipe, "enable_tower_interface_features");
    let emit_entry = schema_entry(&emit, "enable_tower_interface_features");
    for field in ["type", "default", "values", "vector_scope"] {
        assert_eq!(
            wipe_entry.get(field),
            emit_entry.get(field),
            "enable_tower_interface_features: co-declared {field} must match"
        );
    }
    assert_eq!(
        deny_sets(wipe_entry),
        deny_sets(emit_entry),
        "enable_tower_interface_features: co-declared denied scopes must match"
    );
}

/// Packet 04 AC-1: the seven wall-shape / rotation / extra-flow keys carry
/// canonical types, defaults, bounds, enum domain, vector_scope `"none"` and
/// whole-print-only denied scopes; the three deferred keys are absent.
#[test]
fn wipe_tower_declares_wall_rotation_and_extra_flow_keys() {
    let m = manifest("wipe-tower.toml");

    // wipe_tower_wall_type
    assert_enum_key(
        &m,
        "wipe_tower_wall_type",
        &["rectangle", "cone", "rib"],
        "rib",
        "none",
        WHOLE_PRINT_ONLY,
    );

    // wipe_tower_cone_angle: default 30.0, [0, 90]
    assert_float_key(
        &m,
        "wipe_tower_cone_angle",
        Some(30.0),
        Some(0.0),
        "none",
        WHOLE_PRINT_ONLY,
    );
    assert_eq!(
        schema_entry(&m, "wipe_tower_cone_angle")
            .get("max")
            .and_then(Value::as_float),
        Some(90.0),
        "wipe_tower_cone_angle: canonical max"
    );

    // wipe_tower_rib_width: default 8.0, [0, 300]
    assert_float_key(
        &m,
        "wipe_tower_rib_width",
        Some(8.0),
        Some(0.0),
        "none",
        WHOLE_PRINT_ONLY,
    );
    assert_eq!(
        schema_entry(&m, "wipe_tower_rib_width")
            .get("max")
            .and_then(Value::as_float),
        Some(300.0),
        "wipe_tower_rib_width: canonical max"
    );

    // wipe_tower_extra_rib_length: default 0.0, max 300.0, no min
    assert_float_key(
        &m,
        "wipe_tower_extra_rib_length",
        Some(0.0),
        None,
        "none",
        WHOLE_PRINT_ONLY,
    );
    assert_eq!(
        schema_entry(&m, "wipe_tower_extra_rib_length")
            .get("max")
            .and_then(Value::as_float),
        Some(300.0),
        "wipe_tower_extra_rib_length: canonical max"
    );

    // wipe_tower_fillet_wall: default true
    assert_bool_key(&m, "wipe_tower_fillet_wall", true, "none", WHOLE_PRINT_ONLY);

    // wipe_tower_rotation_angle: default 0.0, no bounds
    assert_float_key(
        &m,
        "wipe_tower_rotation_angle",
        Some(0.0),
        None,
        "none",
        WHOLE_PRINT_ONLY,
    );
    let rotation = schema_entry(&m, "wipe_tower_rotation_angle");
    assert!(
        rotation.get("max").is_none(),
        "wipe_tower_rotation_angle: no max declared, got {:?}",
        rotation.get("max")
    );

    // wipe_tower_extra_flow: percent default "100%", [100, 300]
    assert_percent_key(&m, "wipe_tower_extra_flow", "100%", 100, WHOLE_PRINT_ONLY);
    assert_eq!(
        schema_entry(&m, "wipe_tower_extra_flow")
            .get("max")
            .and_then(Value::as_integer),
        Some(300),
        "wipe_tower_extra_flow: canonical max"
    );

    // AC-1 / AC-N3: the two still-deferred keys must not be declared here.
    // (`single_extruder_multi_material` became live in packet 67.)
    for deferred in ["purge_in_prime_tower", "wipe_tower_extra_spacing"] {
        assert!(
            m.get("config")
                .and_then(|config| config.get("schema"))
                .and_then(|schema| schema.get(deferred))
                .is_none(),
            "{deferred} is a Rule 9 deferral and must not appear in wipe-tower.toml"
        );
    }
}

fn deny_sets(entry: &Value) -> Vec<String> {
    let mut scopes: Vec<String> = entry
        .get("denied_scopes")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    scopes.sort();
    scopes
}
