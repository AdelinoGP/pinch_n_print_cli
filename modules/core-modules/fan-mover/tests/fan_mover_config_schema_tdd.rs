//! Manifest schema guard for fan-mover (packet 62 AC-13).
#![allow(missing_docs)]

use toml::Value;

fn manifest() -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fan-mover.toml");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("fan-mover.toml must be readable at {}: {e}", path.display()));
    text.parse::<Value>()
        .expect("fan-mover.toml must parse as TOML")
}

fn schema_entry<'a>(manifest: &'a Value, key: &str) -> &'a Value {
    manifest
        .get("config")
        .and_then(|c| c.get("schema"))
        .and_then(|s| s.get(key))
        .unwrap_or_else(|| panic!("fan-mover.toml is missing [config.schema.{key}]"))
}

#[test]
fn fan_mover_manifest_stage_and_ir_access() {
    let m = manifest();
    assert_eq!(
        m.get("module")
            .and_then(|module| module.get("id"))
            .and_then(Value::as_str),
        Some("com.core.fan-mover")
    );
    assert_eq!(
        m.get("stage")
            .and_then(|stage| stage.get("id"))
            .and_then(Value::as_str),
        Some("PostPass::TextPostProcess")
    );
    let reads: Vec<&str> = m
        .get("ir-access")
        .and_then(|a| a.get("reads"))
        .and_then(Value::as_array)
        .expect("reads")
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    let writes: Vec<&str> = m
        .get("ir-access")
        .and_then(|a| a.get("writes"))
        .and_then(Value::as_array)
        .expect("writes")
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(reads, vec!["GCodeIR"]);
    assert_eq!(writes, vec!["GCodeIR"]);
}

#[test]
fn fan_mover_declares_its_four_keys() {
    let m = manifest();
    let time = schema_entry(&m, "fan_speedup_time");
    assert_eq!(time.get("type").and_then(Value::as_str), Some("float"));
    assert_eq!(time.get("default").and_then(Value::as_float), Some(0.0));
    assert!(time.get("min").is_none() && time.get("max").is_none());

    let overhangs = schema_entry(&m, "fan_speedup_overhangs");
    assert_eq!(overhangs.get("type").and_then(Value::as_str), Some("bool"));
    assert_eq!(
        overhangs.get("default").and_then(Value::as_bool),
        Some(true)
    );

    let kickstart = schema_entry(&m, "fan_kickstart");
    assert_eq!(kickstart.get("type").and_then(Value::as_str), Some("float"));
    assert_eq!(
        kickstart.get("default").and_then(Value::as_float),
        Some(0.0)
    );
    assert_eq!(kickstart.get("min").and_then(Value::as_float), Some(0.0));

    let min_pwm = schema_entry(&m, "part_cooling_fan_min_pwm");
    let part_cooling_path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../part-cooling/part-cooling.toml");
    let part_cooling: Value = std::fs::read_to_string(&part_cooling_path)
        .expect("read part-cooling.toml")
        .parse()
        .expect("part-cooling.toml parses");
    let other = &part_cooling["config"]["schema"]["part_cooling_fan_min_pwm"];
    for field in ["type", "default", "min", "max", "display", "group"] {
        assert_eq!(
            min_pwm.get(field),
            other.get(field),
            "part_cooling_fan_min_pwm.{field} must be identical to part-cooling's"
        );
    }
}
