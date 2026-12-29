//! Manifest schema guard for the skirt / draft-shield config keys.
//!
//! Parses the real `skirt-brim.toml` and pins the canonical shape of the seven
//! keys the packet declares (`skirt_type`, `min_skirt_length`,
//! `skirt_start_angle`, `draft_shield`, `single_loop_draft_shield`,
//! `filament_diameter`, `layer_height`). A mutation control proves the guard
//! rejects a missing or drifted entry and names the offending key.

#![allow(missing_docs)]

use toml::Value;

const MANIFEST_TOML: &str = include_str!("../skirt-brim.toml");

#[derive(Clone, Copy)]
enum ExpectedDefault {
    Bool(bool),
    Float(f64),
    Str(&'static str),
}

struct ExpectedKey {
    key: &'static str,
    field_type: &'static str,
    default: ExpectedDefault,
    values: Option<&'static [&'static str]>,
    min: Option<f64>,
    max: Option<f64>,
}

const EXPECTED_KEYS: &[ExpectedKey] = &[
    ExpectedKey {
        key: "skirt_type",
        field_type: "enum",
        default: ExpectedDefault::Str("combined"),
        values: Some(&["combined", "perobject"]),
        min: None,
        max: None,
    },
    ExpectedKey {
        key: "min_skirt_length",
        field_type: "float",
        default: ExpectedDefault::Float(0.0),
        values: None,
        min: Some(0.0),
        max: None,
    },
    ExpectedKey {
        key: "skirt_start_angle",
        field_type: "float",
        default: ExpectedDefault::Float(-135.0),
        values: None,
        min: Some(-180.0),
        max: Some(180.0),
    },
    ExpectedKey {
        key: "draft_shield",
        field_type: "enum",
        default: ExpectedDefault::Str("disabled"),
        values: Some(&["disabled", "enabled"]),
        min: None,
        max: None,
    },
    ExpectedKey {
        key: "single_loop_draft_shield",
        field_type: "bool",
        default: ExpectedDefault::Bool(false),
        values: None,
        min: None,
        max: None,
    },
    ExpectedKey {
        key: "filament_diameter",
        field_type: "float",
        default: ExpectedDefault::Float(1.75),
        values: None,
        min: Some(0.1),
        max: None,
    },
    ExpectedKey {
        key: "layer_height",
        field_type: "float",
        default: ExpectedDefault::Float(0.2),
        values: None,
        min: Some(0.01),
        max: None,
    },
];

fn parse_manifest() -> Value {
    MANIFEST_TOML
        .parse::<Value>()
        .expect("skirt-brim.toml must parse as TOML")
}

fn float_close(actual: f64, expected: f64) -> bool {
    (actual - expected).abs() <= 1.0e-9
}

fn check_number(
    key: &str,
    field: &str,
    value: Option<&Value>,
    expected: Option<f64>,
) -> Result<(), String> {
    match (value, expected) {
        (None, None) => Ok(()),
        (Some(actual), Some(want)) => {
            let Some(number) = actual
                .as_float()
                .or_else(|| actual.as_integer().map(|i| i as f64))
            else {
                return Err(format!("{key}: {field} must be a number, got {actual:?}"));
            };
            if float_close(number, want) {
                Ok(())
            } else {
                Err(format!("{key}: {field} must be {want}, got {number}"))
            }
        }
        (Some(actual), None) => Err(format!("{key}: {field} must be absent, got {actual:?}")),
        (None, Some(want)) => Err(format!("{key}: {field} must be {want}, but is absent")),
    }
}

fn validate_schema(manifest: &Value) -> Result<(), String> {
    let schema = manifest
        .get("config")
        .and_then(|config| config.get("schema"))
        .and_then(Value::as_table)
        .ok_or_else(|| "manifest is missing [config.schema]".to_string())?;
    for expected in EXPECTED_KEYS {
        let key = expected.key;
        let Some(entry) = schema.get(key) else {
            return Err(format!("{key}: missing [config.schema.{key}] table"));
        };
        let Some(table) = entry.as_table() else {
            return Err(format!("{key}: [config.schema.{key}] must be a table"));
        };
        let actual_type = table.get("type").and_then(Value::as_str);
        if actual_type != Some(expected.field_type) {
            return Err(format!(
                "{key}: type must be {:?}, got {:?}",
                expected.field_type, actual_type
            ));
        }
        match expected.default {
            ExpectedDefault::Bool(want) => {
                let actual = table.get("default").and_then(Value::as_bool);
                if actual != Some(want) {
                    return Err(format!("{key}: default must be {want}, got {actual:?}"));
                }
            }
            ExpectedDefault::Float(want) => {
                let actual = table
                    .get("default")
                    .and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64)));
                let Some(actual) = actual else {
                    return Err(format!("{key}: default must be numeric {want}"));
                };
                if !float_close(actual, want) {
                    return Err(format!("{key}: default must be {want}, got {actual}"));
                }
            }
            ExpectedDefault::Str(want) => {
                let actual = table.get("default").and_then(Value::as_str);
                if actual != Some(want) {
                    return Err(format!("{key}: default must be {want:?}, got {actual:?}"));
                }
            }
        }
        match expected.values {
            Some(want) => {
                let actual: Option<Vec<&str>> = table
                    .get("values")
                    .and_then(Value::as_array)
                    .map(|arr| arr.iter().filter_map(Value::as_str).collect());
                if actual.as_deref() != Some(want) {
                    return Err(format!("{key}: values must be {want:?}, got {actual:?}"));
                }
            }
            None => {
                if table.contains_key("values") {
                    return Err(format!("{key}: values must be absent"));
                }
            }
        }
        check_number(key, "min", table.get("min"), expected.min)?;
        check_number(key, "max", table.get("max"), expected.max)?;
        match table.get("display").and_then(Value::as_str) {
            Some(display) if !display.trim().is_empty() => {}
            _ => return Err(format!("{key}: display must be a non-empty string")),
        }
        if table.get("group").and_then(Value::as_str) != Some("Skirt/Brim") {
            return Err(format!(
                "{key}: group must be \"Skirt/Brim\", got {:?}",
                table.get("group").and_then(Value::as_str)
            ));
        }
    }
    Ok(())
}

#[test]
fn skirt_manifest_declares_the_seven_keys_with_canonical_shapes() {
    let manifest = parse_manifest();
    if let Err(error) = validate_schema(&manifest) {
        panic!("skirt-brim.toml schema guard failed: {error}");
    }
}

fn schema_entry_mut<'a>(
    manifest: &'a mut Value,
    key: &str,
) -> &'a mut toml::map::Map<String, Value> {
    manifest
        .get_mut("config")
        .and_then(|config| config.get_mut("schema"))
        .and_then(Value::as_table_mut)
        .expect("[config.schema] must be a table")
        .get_mut(key)
        .unwrap_or_else(|| panic!("missing [config.schema.{key}]"))
        .as_table_mut()
        .unwrap_or_else(|| panic!("[config.schema.{key}] must be a table"))
}

#[test]
fn schema_guard_rejects_missing_or_drifted_entries_naming_the_key() {
    for expected in EXPECTED_KEYS {
        let key = expected.key;

        let mut removals = parse_manifest();
        removals
            .get_mut("config")
            .and_then(|config| config.get_mut("schema"))
            .and_then(Value::as_table_mut)
            .expect("[config.schema] must be a table")
            .remove(key)
            .unwrap_or_else(|| panic!("{key} must be removable"));
        let error = validate_schema(&removals).expect_err("removing a guarded key must fail");
        assert!(
            error.contains(key),
            "removal error must name {key}, got: {error}"
        );

        let mut type_drift = parse_manifest();
        schema_entry_mut(&mut type_drift, key)
            .insert("type".to_string(), Value::String("string".to_string()));
        let error = validate_schema(&type_drift).expect_err("type drift must fail");
        assert!(
            error.contains(key),
            "type-drift error must name {key}, got: {error}"
        );

        let mut default_drift = parse_manifest();
        let drifted_default = match expected.default {
            ExpectedDefault::Bool(value) => Value::Boolean(!value),
            ExpectedDefault::Float(value) => Value::Float(value + 1.0),
            ExpectedDefault::Str(value) => Value::String(format!("{value}-drifted")),
        };
        schema_entry_mut(&mut default_drift, key).insert("default".to_string(), drifted_default);
        let error = validate_schema(&default_drift).expect_err("default drift must fail");
        assert!(
            error.contains(key),
            "default-drift error must name {key}, got: {error}"
        );

        if expected.values.is_some() {
            let mut values_drift = parse_manifest();
            schema_entry_mut(&mut values_drift, key).insert(
                "values".to_string(),
                Value::Array(vec![Value::String("drifted".to_string())]),
            );
            let error = validate_schema(&values_drift).expect_err("values drift must fail");
            assert!(
                error.contains(key),
                "values-drift error must name {key}, got: {error}"
            );
        }

        let mut min_drift = parse_manifest();
        let drifted_min = Value::Float(expected.min.map_or(0.5, |min| min + 1.0));
        schema_entry_mut(&mut min_drift, key).insert("min".to_string(), drifted_min);
        let error = validate_schema(&min_drift).expect_err("min drift must fail");
        assert!(
            error.contains(key),
            "min-drift error must name {key}, got: {error}"
        );

        let mut max_drift = parse_manifest();
        let drifted_max = Value::Float(expected.max.map_or(1.0, |max| max + 1.0));
        schema_entry_mut(&mut max_drift, key).insert("max".to_string(), drifted_max);
        let error = validate_schema(&max_drift).expect_err("max drift must fail");
        assert!(
            error.contains(key),
            "max-drift error must name {key}, got: {error}"
        );

        let mut group_drift = parse_manifest();
        schema_entry_mut(&mut group_drift, key)
            .insert("group".to_string(), Value::String("Wrong".to_string()));
        let error = validate_schema(&group_drift).expect_err("group drift must fail");
        assert!(
            error.contains(key),
            "group-drift error must name {key}, got: {error}"
        );
    }
}
