//! Packet 72 AC-1 manifest guard: `wipe-tower.toml` declares
//! `prime_volume_mode` and `flush_multiplier_fast` with canonical metadata.
//!
//! Oracle: `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp`
//! (`init_fff_params`, `s_keys_map_PrimeVolumeMode`) and
//! `Print.cpp::Print::_make_wipe_tower`.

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

const EXTRUDER_ONLY: &[&str] = &[
    "object",
    "layer_range",
    "modifier",
    "paint_semantic",
    "tool",
];

fn manifest() -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wipe-tower.toml");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "wipe-tower.toml must be readable at {}: {e}",
            path.display()
        )
    });
    text.parse::<Value>()
        .expect("wipe-tower.toml must parse as TOML")
}

fn schema_entry<'a>(manifest: &'a Value, key: &str) -> &'a Value {
    manifest
        .get("config")
        .and_then(|c| c.get("schema"))
        .and_then(|s| s.get(key))
        .unwrap_or_else(|| panic!("wipe-tower.toml is missing [config.schema.{key}]"))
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

fn assert_config_block_false(entry: &Value, key: &str) {
    assert_eq!(
        entry.get("config_block").and_then(Value::as_bool),
        Some(false),
        "{key}: config_block must be false (GCode::append_full_config banned_keys)"
    );
    assert!(
        entry.get("default").is_some(),
        "{key}: registry-seeded schema default required"
    );
}

#[test]
fn fast_purge_wipe_tower_manifest_keys_declared() {
    let m = manifest();

    let mode = schema_entry(&m, "prime_volume_mode");
    assert_eq!(
        mode.get("type").and_then(Value::as_str),
        Some("enum"),
        "prime_volume_mode: canonical coEnum"
    );
    assert_eq!(
        string_list(mode, "values"),
        vec!["Default", "Saving", "Fast"],
        "prime_volume_mode: canonical s_keys_map_PrimeVolumeMode domain"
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
        mode.get("advanced").and_then(Value::as_bool),
        Some(true),
        "prime_volume_mode: advanced key"
    );
    assert_config_block_false(mode, "prime_volume_mode");
    assert_eq!(
        string_list(mode, "denied_scopes"),
        WHOLE_PRINT_ONLY
            .iter()
            .map(|scope| (*scope).to_owned())
            .collect::<Vec<_>>(),
        "prime_volume_mode: whole-print only"
    );

    let fast = schema_entry(&m, "flush_multiplier_fast");
    assert_eq!(
        fast.get("type").and_then(Value::as_str),
        Some("float"),
        "flush_multiplier_fast: canonical coFloats scalar element"
    );
    assert_eq!(
        fast.get("default").and_then(Value::as_float),
        Some(1.2),
        "flush_multiplier_fast: canonical default 1.2"
    );
    assert_eq!(
        fast.get("min").and_then(Value::as_float),
        Some(0.0),
        "flush_multiplier_fast: non-negative min 0.0 (ticket 113 rule)"
    );
    assert_eq!(
        fast.get("vector_scope").and_then(Value::as_str),
        Some("extruder"),
        "flush_multiplier_fast: canonical extruder indexing (Print::_make_wipe_tower)"
    );
    assert_config_block_false(fast, "flush_multiplier_fast");
    assert_eq!(
        string_list(fast, "denied_scopes"),
        EXTRUDER_ONLY
            .iter()
            .map(|scope| (*scope).to_owned())
            .collect::<Vec<_>>(),
        "flush_multiplier_fast: extruder/global only (tool scope denied per AC-N1)"
    );
}
