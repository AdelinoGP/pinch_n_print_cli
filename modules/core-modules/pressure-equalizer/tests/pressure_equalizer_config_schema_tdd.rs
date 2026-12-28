//! Manifest schema guard for `com.core.pressure-equalizer` (packet 36 AC-1).
//!
//! Pins the three canonical `PressureEqualizer` config keys against
//! `PrintConfig.cpp::PrintConfigDef::init_fff_params`: `coFloat`/`coBool` types,
//! canonical defaults, and the enforced bounds from the canonical GUI hints.
#![allow(missing_docs)]

use toml::Value;

fn manifest() -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("pressure-equalizer.toml");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "pressure-equalizer.toml must be readable at {}: {e}",
            path.display()
        )
    });
    text.parse::<Value>()
        .expect("pressure-equalizer.toml must parse as TOML")
}

fn schema_entry<'a>(manifest: &'a Value, key: &str) -> &'a Value {
    manifest
        .get("config")
        .and_then(|config| config.get("schema"))
        .and_then(|schema| schema.get(key))
        .unwrap_or_else(|| panic!("pressure-equalizer.toml is missing [config.schema.{key}]"))
}

#[test]
fn pressure_equalizer_manifest_stage_ir_access_and_ordering() {
    let manifest = manifest();
    assert_eq!(
        manifest
            .get("module")
            .and_then(|module| module.get("id"))
            .and_then(Value::as_str),
        Some("com.core.pressure-equalizer")
    );
    assert_eq!(
        manifest
            .get("stage")
            .and_then(|stage| stage.get("id"))
            .and_then(Value::as_str),
        Some("PostPass::GCodePostProcess")
    );
    let list = |section: &str, key: &str| -> Vec<String> {
        manifest
            .get(section)
            .and_then(|section| section.get(key))
            .and_then(Value::as_array)
            .unwrap_or_else(|| panic!("[{section}] {key} must be an array"))
            .iter()
            .map(|value| {
                value
                    .as_str()
                    .unwrap_or_else(|| panic!("[{section}] {key} entries must be strings"))
                    .to_string()
            })
            .collect()
    };
    assert_eq!(list("ir-access", "reads"), vec!["GCodeIR".to_string()]);
    assert_eq!(list("ir-access", "writes"), vec!["GCodeIR".to_string()]);
    // Canonical `GCode::_do_export` builds the equalizer before the output
    // stage, so the module must run ahead of the machine-gcode injector.
    assert_eq!(
        list("compatibility", "before"),
        vec!["com.core.machine-gcode-emit".to_string()]
    );
    assert_eq!(
        list("compatibility", "requires"),
        Vec::<String>::new(),
        "no module dependency: the ordering is a soft hint, not a requires edge"
    );
}

#[test]
fn pressure_equalizer_declares_its_three_canonical_keys() {
    let manifest = manifest();

    // Canonical `coFloat` default 0 (stage disabled), minimum 0.
    let slope = schema_entry(&manifest, "max_volumetric_extrusion_rate_slope");
    assert_eq!(slope.get("type").and_then(Value::as_str), Some("float"));
    assert_eq!(slope.get("default").and_then(Value::as_float), Some(0.0));
    assert_eq!(slope.get("min").and_then(Value::as_float), Some(0.0));
    assert!(
        slope.get("max").is_none(),
        "canonical declares no upper bound for the slope"
    );

    // Canonical `coFloat` default 3 mm, bounds 0.5..5.0 mm.
    let segment = schema_entry(
        &manifest,
        "max_volumetric_extrusion_rate_slope_segment_length",
    );
    assert_eq!(segment.get("type").and_then(Value::as_str), Some("float"));
    assert_eq!(segment.get("default").and_then(Value::as_float), Some(3.0));
    assert_eq!(segment.get("min").and_then(Value::as_float), Some(0.5));
    assert_eq!(segment.get("max").and_then(Value::as_float), Some(5.0));

    // Canonical `coBool` default false.
    let external = schema_entry(
        &manifest,
        "extrusion_rate_smoothing_external_perimeter_only",
    );
    assert_eq!(external.get("type").and_then(Value::as_str), Some("bool"));
    assert_eq!(
        external.get("default").and_then(Value::as_bool),
        Some(false)
    );
    assert!(
        external.get("min").is_none() && external.get("max").is_none(),
        "a bool key carries no numeric bounds"
    );

    let declared = manifest
        .get("config")
        .and_then(|config| config.get("schema"))
        .and_then(Value::as_table)
        .expect("config schema table");
    assert_eq!(
        declared.len(),
        3,
        "exactly the three canonical keys, no padding twins: {:?}",
        declared.keys().collect::<Vec<_>>()
    );
}
