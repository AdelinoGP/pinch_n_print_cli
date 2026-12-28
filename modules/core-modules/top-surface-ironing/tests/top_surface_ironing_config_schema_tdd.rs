//! AC-1 manifest guard: `top-surface-ironing.toml` declares the canonical
//! P14 keys (`ironing_type`, `ironing_angle`, `ironing_angle_fixed`,
//! `ironing_inset`) with exact types/defaults/bounds/values, co-declares
//! `infill_direction` byte-identically to `rectilinear-infill.toml`, and no
//! longer declares the legacy `ironing_enabled` gate.
//!
//! Oracle: `PrintRegionConfig` declarations in `PrintConfig.cpp` /
//! `PrintConfig.hpp` and `Layer::make_ironing` in `Fill/Fill.cpp`.

#![allow(missing_docs)]

use toml::Value;

fn manifest_text(relative: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("manifest must be readable at {}: {e}", path.display()))
}

fn manifest_value(relative: &str) -> Value {
    manifest_text(relative)
        .parse::<Value>()
        .unwrap_or_else(|e| panic!("{relative} must parse as TOML: {e}"))
}

fn schema_entry<'a>(m: &'a Value, key: &str) -> &'a Value {
    m.get("config")
        .and_then(|c| c.get("schema"))
        .and_then(|s| s.get(key))
        .unwrap_or_else(|| panic!("manifest is missing [config.schema.{key}]"))
}

fn require_display_group(entry: &Value, key: &str, group: &str) {
    let display = entry
        .get("display")
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("{key}: display must be a string"));
    assert!(
        !display.trim().is_empty(),
        "{key}: display must be non-empty"
    );
    assert_eq!(
        entry.get("group").and_then(Value::as_str),
        Some(group),
        "{key}: group must be {group}"
    );
}

/// Exact text of the `[config.schema.<key>]` table, from its header line up to
/// the next table header (trailing blank lines trimmed).
fn table_block(text: &str, key: &str) -> String {
    let header = format!("[config.schema.{key}]");
    let start = text
        .lines()
        .position(|line| line.trim() == header)
        .unwrap_or_else(|| panic!("no `{header}` table in manifest text"));
    let mut block = vec![text.lines().nth(start).expect("header line exists")];
    for line in text.lines().skip(start + 1) {
        if line.trim_start().starts_with('[') {
            break;
        }
        block.push(line);
    }
    block.join("\n").trim_end().to_owned()
}

#[test]
fn manifest_declares_exact_p14_schema() {
    let top = manifest_value("top-surface-ironing.toml");

    let ironing_type = schema_entry(&top, "ironing_type");
    assert_eq!(
        ironing_type.get("type").and_then(Value::as_str),
        Some("enum"),
        "ironing_type must be an enum"
    );
    assert_eq!(
        ironing_type.get("default").and_then(Value::as_str),
        Some("no ironing"),
        "ironing_type canonical default"
    );
    let values: Vec<&str> = ironing_type
        .get("values")
        .and_then(Value::as_array)
        .expect("ironing_type must declare values")
        .iter()
        .map(|value| {
            value
                .as_str()
                .expect("ironing_type enum values must be strings")
        })
        .collect();
    assert_eq!(
        values,
        vec!["no ironing", "top", "topmost", "solid"],
        "ironing_type canonical domain"
    );
    require_display_group(ironing_type, "ironing_type", "TopSurface");

    let ironing_angle = schema_entry(&top, "ironing_angle");
    assert_eq!(
        ironing_angle.get("type").and_then(Value::as_str),
        Some("float"),
        "ironing_angle must be a float"
    );
    assert_eq!(
        ironing_angle.get("default").and_then(Value::as_float),
        Some(0.0),
        "ironing_angle canonical default"
    );
    assert_eq!(
        ironing_angle.get("min").and_then(Value::as_float),
        Some(0.0),
        "ironing_angle canonical min"
    );
    assert_eq!(
        ironing_angle.get("max").and_then(Value::as_float),
        Some(359.0),
        "ironing_angle canonical max"
    );
    require_display_group(ironing_angle, "ironing_angle", "TopSurface");

    let ironing_angle_fixed = schema_entry(&top, "ironing_angle_fixed");
    assert_eq!(
        ironing_angle_fixed.get("type").and_then(Value::as_str),
        Some("bool"),
        "ironing_angle_fixed must be a bool"
    );
    assert_eq!(
        ironing_angle_fixed.get("default").and_then(Value::as_bool),
        Some(false),
        "ironing_angle_fixed canonical default"
    );
    require_display_group(ironing_angle_fixed, "ironing_angle_fixed", "TopSurface");

    let ironing_inset = schema_entry(&top, "ironing_inset");
    assert_eq!(
        ironing_inset.get("type").and_then(Value::as_str),
        Some("float"),
        "ironing_inset must be a float"
    );
    assert_eq!(
        ironing_inset.get("default").and_then(Value::as_float),
        Some(0.0),
        "ironing_inset canonical default"
    );
    assert_eq!(
        ironing_inset.get("min").and_then(Value::as_float),
        Some(0.0),
        "ironing_inset canonical min"
    );
    assert_eq!(
        ironing_inset.get("max").and_then(Value::as_float),
        Some(100.0),
        "ironing_inset canonical max"
    );
    require_display_group(ironing_inset, "ironing_inset", "TopSurface");
}

#[test]
fn infill_direction_matches_rectilinear_and_ironing_enabled_removed() {
    let top_text = manifest_text("top-surface-ironing.toml");
    let rectilinear_text = manifest_text("../rectilinear-infill/rectilinear-infill.toml");
    assert_eq!(
        table_block(&top_text, "infill_direction"),
        table_block(&rectilinear_text, "infill_direction"),
        "top manifest must co-declare [config.schema.infill_direction] byte-identically to rectilinear-infill"
    );

    let top = manifest_value("top-surface-ironing.toml");
    let schema = top
        .get("config")
        .and_then(|c| c.get("schema"))
        .expect("top manifest must carry [config.schema]");
    assert!(
        schema.get("ironing_enabled").is_none(),
        "top manifest must no longer declare ironing_enabled"
    );
    assert_eq!(
        schema_entry(&top, "infill_direction")
            .get("group")
            .and_then(Value::as_str),
        Some("Infill"),
        "infill_direction stays an Infill-owned supporting input"
    );
}
