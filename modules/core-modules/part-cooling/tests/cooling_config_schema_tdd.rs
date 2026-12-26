//! Manifest schema guard for part-cooling (relocated from slicer-runtime when
//! the host was decoupled from module crates).
//!
//! Asserts that `part-cooling.toml` declares the cooling config keys with
//! the expected types, defaults, and `Cooling` group. Parses the manifest TOML
//! directly (the host's `load_module_from_paths` loader is not a module
//! dependency), so this test is owned by the module that owns the manifest.

#![allow(missing_docs)]

use toml::Value;

fn manifest() -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("part-cooling.toml");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "part-cooling.toml must be readable at {}: {e}",
            path.display()
        )
    });
    text.parse::<Value>()
        .expect("part-cooling.toml must parse as TOML")
}

fn schema_entry<'a>(manifest: &'a Value, key: &str) -> &'a Value {
    manifest
        .get("config")
        .and_then(|c| c.get("schema"))
        .and_then(|s| s.get(key))
        .unwrap_or_else(|| panic!("part-cooling.toml is missing [config.schema.{key}]"))
}

fn assert_group_cooling(entry: &Value, key: &str) {
    assert_eq!(
        entry.get("group").and_then(Value::as_str),
        Some("Cooling"),
        "expected Cooling group for {key}"
    );
}

#[test]
fn int_keys_declared_with_defaults() {
    let m = manifest();
    for (key, default) in [
        ("close_fan_the_first_x_layers", 1),
        ("overhang_fan_speed", 100),
        ("full_fan_speed_layer", 0),
        ("part_cooling_fan_min_pwm", 0),
    ] {
        let entry = schema_entry(&m, key);
        assert_eq!(
            entry.get("type").and_then(Value::as_str),
            Some("int"),
            "expected int type for {key}"
        );
        assert_eq!(
            entry.get("default").and_then(Value::as_integer),
            Some(default),
            "incorrect default for {key}"
        );
        assert_group_cooling(entry, key);
    }
}

#[test]
fn percent_keys_declared_with_defaults() {
    let m = manifest();
    for (key, default) in [("fan_max_speed", "100%"), ("fan_min_speed", "20%")] {
        let entry = schema_entry(&m, key);
        assert_eq!(
            entry.get("type").and_then(Value::as_str),
            Some("percent"),
            "expected percent type for {key}"
        );
        assert_eq!(
            entry.get("default").and_then(Value::as_str),
            Some(default),
            "incorrect default for {key}"
        );
        assert_group_cooling(entry, key);
    }
}

#[test]
fn bool_keys_declared_with_defaults() {
    let m = manifest();
    for (key, default) in [
        ("enable_overhang_bridge_fan", true),
        ("slow_down_for_layer_cooling", true),
        ("dont_slow_down_outer_wall", false),
        ("reduce_fan_stop_start_freq", false),
    ] {
        let entry = schema_entry(&m, key);
        assert_eq!(
            entry.get("type").and_then(Value::as_str),
            Some("bool"),
            "expected bool type for {key}"
        );
        assert_eq!(
            entry.get("default").and_then(Value::as_bool),
            Some(default),
            "incorrect default for {key}"
        );
        assert_group_cooling(entry, key);
    }
}

#[test]
fn float_keys_declared_with_defaults() {
    let m = manifest();
    for (key, default) in [
        ("slow_down_min_speed", 10.0_f64),
        ("slow_down_layer_time", 5.0),
        ("fan_cooling_layer_time", 60.0),
    ] {
        let entry = schema_entry(&m, key);
        assert_eq!(
            entry.get("type").and_then(Value::as_str),
            Some("float"),
            "expected float type for {key}"
        );
        let parsed = entry
            .get("default")
            .and_then(Value::as_float)
            .unwrap_or_else(|| panic!("missing/non-float default for {key}"));
        assert!(
            (parsed - default).abs() < f64::EPSILON,
            "incorrect default for {key}: expected {default}, got {parsed}"
        );
        assert_group_cooling(entry, key);
    }
}

#[test]
fn float_bounds_match_canonical() {
    let m = manifest();
    // Canonical `PrintConfig.cpp`: `slow_down_layer_time` is coFloats with
    // [0, 1000]; `slow_down_min_speed` is coFloats with min = 0 and no max.
    let layer_time = schema_entry(&m, "slow_down_layer_time");
    assert_eq!(
        layer_time.get("max").and_then(Value::as_float),
        Some(1000.0),
        "slow_down_layer_time must declare max = 1000.0"
    );
    let min_speed = schema_entry(&m, "slow_down_min_speed");
    assert_eq!(
        min_speed.get("min").and_then(Value::as_float),
        Some(0.0),
        "slow_down_min_speed must declare min = 0.0"
    );
    assert!(
        min_speed.get("max").is_none(),
        "slow_down_min_speed must declare no max"
    );
}

#[test]
fn ir_access_declares_annotation_and_speed_profile_writes() {
    let m = manifest();
    let writes: Vec<&str> = m
        .get("ir-access")
        .and_then(|access| access.get("writes"))
        .and_then(Value::as_array)
        .expect("part-cooling.toml must declare [ir-access].writes")
        .iter()
        .map(|value| value.as_str().expect("writes entries must be strings"))
        .collect();
    assert!(
        writes.contains(&"LayerCollectionIR.annotations"),
        "writes must retain LayerCollectionIR.annotations: {writes:?}"
    );
    assert!(
        writes.contains(&"LayerCollectionIR.speed_profiles"),
        "writes must contain LayerCollectionIR.speed_profiles: {writes:?}"
    );
}

// ---------------------------------------------------------------------------
// Packet 62 AC-13: new fan-family keys and point_annotations write
// ---------------------------------------------------------------------------

#[test]
fn packet62_int_keys_declared_with_defaults_and_bounds() {
    let m = manifest();
    // Canonical `coInts` percent keys (PrintConfig.cpp):
    // initial_layer_fan_speed, internal_bridge_fan_speed,
    // support_material_interface_fan_speed, ironing_fan_speed: default -1,
    // bounds [-1, 100]; additional_cooling_fan_speed: default 0, bounds [0, 100].
    for (key, default, min, max) in [
        ("initial_layer_fan_speed", -1, -1, 100),
        ("internal_bridge_fan_speed", -1, -1, 100),
        ("support_material_interface_fan_speed", -1, -1, 100),
        ("ironing_fan_speed", -1, -1, 100),
        ("additional_cooling_fan_speed", 0, 0, 100),
    ] {
        let entry = schema_entry(&m, key);
        assert_eq!(
            entry.get("type").and_then(Value::as_str),
            Some("int"),
            "expected int type for {key}"
        );
        assert_eq!(
            entry.get("default").and_then(Value::as_integer),
            Some(default),
            "incorrect default for {key}"
        );
        assert_eq!(
            entry.get("min").and_then(Value::as_integer),
            Some(min),
            "incorrect min for {key}"
        );
        assert_eq!(
            entry.get("max").and_then(Value::as_integer),
            Some(max),
            "incorrect max for {key}"
        );
        assert_group_cooling(entry, key);
    }
}

#[test]
fn packet62_overhang_fan_threshold_and_auxiliary_fan_declared() {
    let m = manifest();
    let threshold = schema_entry(&m, "overhang_fan_threshold");
    assert_eq!(threshold.get("type").and_then(Value::as_str), Some("enum"));
    assert_eq!(
        threshold.get("default").and_then(Value::as_str),
        Some("95%")
    );
    let values: Vec<&str> = threshold
        .get("values")
        .and_then(Value::as_array)
        .expect("enum values")
        .iter()
        .map(|value| value.as_str().expect("string enum value"))
        .collect();
    assert_eq!(values, vec!["0%", "10%", "25%", "50%", "75%", "95%"]);
    assert_group_cooling(threshold, "overhang_fan_threshold");

    let auxiliary = schema_entry(&m, "auxiliary_fan");
    assert_eq!(auxiliary.get("type").and_then(Value::as_str), Some("bool"));
    assert_eq!(
        auxiliary.get("default").and_then(Value::as_bool),
        Some(false)
    );
    assert_group_cooling(auxiliary, "auxiliary_fan");
}

#[test]
fn packet62_ir_access_declares_point_annotations_write() {
    let m = manifest();
    let writes: Vec<&str> = m
        .get("ir-access")
        .and_then(|access| access.get("writes"))
        .and_then(Value::as_array)
        .expect("part-cooling.toml must declare [ir-access].writes")
        .iter()
        .map(|value| value.as_str().expect("writes entries must be strings"))
        .collect();
    assert!(
        writes.contains(&"LayerCollectionIR.point_annotations"),
        "writes must include LayerCollectionIR.point_annotations: {writes:?}"
    );
}

#[test]
fn packet62_perimeter_manifests_declare_identical_fan_keys() {
    let part_cooling = manifest();
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    for (dir, file) in [
        ("classic-perimeters", "classic-perimeters.toml"),
        ("arachne-perimeters", "arachne-perimeters.toml"),
    ] {
        let path = manifest_dir.join("..").join(dir).join(file);
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        let other: Value = text.parse().expect("perimeter manifest parses");
        for key in ["enable_overhang_bridge_fan", "overhang_fan_threshold"] {
            let a = schema_entry(&part_cooling, key).clone();
            let b = schema_entry(&other, key).clone();
            for field in ["type", "default", "values", "min", "max"] {
                assert_eq!(
                    a.get(field),
                    b.get(field),
                    "{dir} / {file}: {key}.{field} must be identical to part-cooling's"
                );
            }
        }
    }
}
