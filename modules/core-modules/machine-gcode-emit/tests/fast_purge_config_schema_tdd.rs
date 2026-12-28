//! Packet 72 AC-1 manifest guard: `machine-gcode-emit.toml` co-declares
//! `prime_volume_mode` and declares `filament_flush_temp_fast` with canonical
//! metadata.
//!
//! Oracle: `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp`
//! (`init_fff_params`) and `GCode.cpp::WipeTowerIntegration::append_tcr`.

#![allow(missing_docs)]

use toml::Value;

const WHOLE_PRINT_ONLY: &[&str] = &[
    "object",
    "layer_range",
    "modifier",
    "paint_semantic",
    "extruder",
    "tool",
];

const TOOL_CAPABLE: &[&str] = &["object", "layer_range", "modifier", "paint_semantic"];

fn manifest(relative: &str) -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("manifest must be readable at {}: {e}", path.display()));
    text.parse::<Value>()
        .unwrap_or_else(|e| panic!("{} must parse as TOML: {e}", path.display()))
}

fn schema_entry<'a>(manifest: &'a Value, key: &str) -> &'a Value {
    manifest
        .get("config")
        .and_then(|c| c.get("schema"))
        .and_then(|s| s.get(key))
        .unwrap_or_else(|| panic!("manifest is missing [config.schema.{key}]"))
}

fn string_list(entry: &Value, key: &str) -> Vec<String> {
    entry
        .get(key)
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("{key}: expected array"))
        .iter()
        .map(|item| {
            item.as_str()
                .unwrap_or_else(|| panic!("{key}: expected string entries"))
                .to_owned()
        })
        .collect()
}

#[test]
fn fast_purge_machine_gcode_emit_manifest_keys_declared() {
    let emit = manifest("machine-gcode-emit.toml");

    let mode = schema_entry(&emit, "prime_volume_mode");
    assert_eq!(
        mode.get("type").and_then(Value::as_str),
        Some("enum"),
        "prime_volume_mode: canonical coEnum"
    );
    assert_eq!(
        string_list(mode, "values"),
        vec!["Default", "Saving", "Fast"],
        "prime_volume_mode: canonical domain"
    );
    assert_eq!(
        mode.get("default").and_then(Value::as_str),
        Some("Default"),
        "prime_volume_mode: canonical default Default"
    );
    assert_eq!(
        mode.get("vector_scope").and_then(Value::as_str),
        Some("none"),
        "prime_volume_mode: global scalar"
    );
    assert_eq!(
        mode.get("config_block").and_then(Value::as_bool),
        Some(false),
        "prime_volume_mode: banned from CONFIG_BLOCK"
    );
    assert_eq!(
        string_list(mode, "denied_scopes"),
        WHOLE_PRINT_ONLY
            .iter()
            .map(|scope| (*scope).to_owned())
            .collect::<Vec<_>>(),
        "prime_volume_mode: whole-print only"
    );

    let fast = schema_entry(&emit, "filament_flush_temp_fast");
    assert_eq!(
        fast.get("type").and_then(Value::as_str),
        Some("int"),
        "filament_flush_temp_fast: canonical coInts"
    );
    assert_eq!(
        fast.get("default").and_then(Value::as_integer),
        Some(0),
        "filament_flush_temp_fast: canonical default 0"
    );
    assert_eq!(
        fast.get("min").and_then(Value::as_integer),
        Some(0),
        "filament_flush_temp_fast: canonical min 0"
    );
    assert_eq!(
        fast.get("max").and_then(Value::as_integer),
        Some(1500),
        "filament_flush_temp_fast: canonical max_temp 1500"
    );
    assert_eq!(
        fast.get("vector_scope").and_then(Value::as_str),
        Some("tool"),
        "filament_flush_temp_fast: per-filament vector"
    );
    assert_eq!(
        fast.get("config_block").and_then(Value::as_bool),
        Some(false),
        "filament_flush_temp_fast: banned from CONFIG_BLOCK"
    );
    assert_eq!(
        string_list(fast, "denied_scopes"),
        TOOL_CAPABLE
            .iter()
            .map(|scope| (*scope).to_owned())
            .collect::<Vec<_>>(),
        "filament_flush_temp_fast: tool-capable"
    );

    // Co-declared `prime_volume_mode` must agree field-for-field with
    // `wipe-tower.toml` so `assemble_registry` reconciles with zero warnings.
    let wipe = manifest("../wipe-tower/wipe-tower.toml");
    let wipe_mode = schema_entry(&wipe, "prime_volume_mode");
    for field in [
        "type",
        "default",
        "values",
        "vector_scope",
        "config_block",
        "denied_scopes",
    ] {
        assert_eq!(
            mode.get(field),
            wipe_mode.get(field),
            "co-declared prime_volume_mode {field} must match wipe-tower.toml"
        );
    }
}
