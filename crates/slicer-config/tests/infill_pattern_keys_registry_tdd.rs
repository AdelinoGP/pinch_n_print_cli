//! AC-10 and AC-N1 for the infill pattern-specific keys packet.
//!
//! The real registry is assembled from the committed core-module manifests
//! plus `HostChannels::from_live()`, using the same manifest TOML projection as
//! `fill_holder_axis_registry_tdd.rs` (duplicated because `slicer-config` cannot
//! depend on `slicer-scheduler`).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use slicer_config::{
    assemble_registry, resolve_scope_stack, ConfigIngestor, ConfigSchemaRegistry, ConfigScope,
    ExpansionContext, HostChannels, ModuleDeclaration, RegistryWarning, ResolutionError,
    ResolutionTarget, ScopeDelta, ScopedConfig,
};
use slicer_ir::config_schema::{ConfigFieldEntry, ConfigSchema};
use slicer_ir::{ConfigKey, ConfigValue};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn parse_manifest_field(key: &str, value: &toml::Value) -> ConfigFieldEntry {
    if let Some(field_type) = value.as_str() {
        return ConfigFieldEntry {
            field_type: field_type.to_owned(),
            ..ConfigFieldEntry::default()
        };
    }
    let table = value
        .as_table()
        .unwrap_or_else(|| panic!("config.schema.{key} must be a string or a table"));
    let field_type = table
        .get("type")
        .and_then(toml::Value::as_str)
        .unwrap_or_else(|| panic!("config.schema.{key}.type is required"));
    let config_block = table
        .get("config_block")
        .and_then(toml::Value::as_bool)
        .unwrap_or(true);
    ConfigFieldEntry {
        field_type: field_type.to_owned(),
        default: table.get("default").map(manifest_default_to_wire),
        min: table.get("min").and_then(toml_value_as_f64),
        max: table.get("max").and_then(toml_value_as_f64),
        base_key: table
            .get("base_key")
            .and_then(toml::Value::as_str)
            .map(str::to_owned),
        values: table
            .get("values")
            .and_then(toml::Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(toml::Value::as_str)
                    .map(str::to_owned)
                    .collect()
            }),
        selector: table
            .get("selector")
            .and_then(toml::Value::as_bool)
            .unwrap_or(false),
        denied_scopes: table
            .get("denied_scopes")
            .and_then(toml::Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(toml::Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default(),
        omit_from_config_block: !config_block,
        ..ConfigFieldEntry::default()
    }
}

fn manifest_default_to_wire(value: &toml::Value) -> String {
    match value {
        toml::Value::String(text) => text.clone(),
        toml::Value::Array(items) => items
            .iter()
            .map(|item| match item {
                toml::Value::String(text) => text.clone(),
                other => other.to_string(),
            })
            .collect::<Vec<_>>()
            .join(","),
        other => other.to_string(),
    }
}

fn toml_value_as_f64(value: &toml::Value) -> Option<f64> {
    value
        .as_float()
        .or_else(|| value.as_integer().map(|int| int as f64))
}

/// Every `modules/core-modules/*/*.toml` schema entry, parsed through the same
/// TOML shape the scheduler's manifest parser consumes.
fn real_manifest_entries() -> Vec<(String, BTreeMap<String, ConfigFieldEntry>)> {
    let modules_dir = workspace_root().join("modules/core-modules");
    let mut paths = std::fs::read_dir(&modules_dir)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", modules_dir.display()))
        .map(|entry| entry.expect("module directory entry").path())
        .filter(|path| path.is_dir())
        .collect::<Vec<_>>();
    paths.sort();
    assert!(
        !paths.is_empty(),
        "real core-module manifest scan found no module directories"
    );

    let mut parsed = Vec::new();
    for path in paths {
        let stem = path
            .file_name()
            .and_then(|name| name.to_str())
            .expect("module directory name must be UTF-8");
        let manifest_path = path.join(format!("{stem}.toml"));
        let text = std::fs::read_to_string(&manifest_path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", manifest_path.display()));
        let document: toml::Value = toml::from_str(&text)
            .unwrap_or_else(|error| panic!("cannot parse {}: {error}", manifest_path.display()));
        let module_id = document
            .get("module")
            .and_then(toml::Value::as_table)
            .and_then(|module| module.get("id"))
            .and_then(toml::Value::as_str)
            .unwrap_or_else(|| panic!("manifest {} has no module.id", manifest_path.display()))
            .to_owned();
        let schema = document
            .get("config")
            .and_then(toml::Value::as_table)
            .and_then(|config| config.get("schema"))
            .and_then(toml::Value::as_table)
            .unwrap_or_else(|| {
                panic!(
                    "manifest {} has no [config.schema]",
                    manifest_path.display()
                )
            });
        let entries = schema
            .iter()
            .map(|(key, value)| (key.clone(), parse_manifest_field(key, value)))
            .collect();
        parsed.push((module_id, entries));
    }
    parsed
}

fn real_registry_with_warnings() -> (ConfigSchemaRegistry, Vec<RegistryWarning>) {
    let modules = real_manifest_entries()
        .into_iter()
        .map(|(module_id, entries)| ModuleDeclaration {
            module_id,
            schema: ConfigSchema { entries },
            ..ModuleDeclaration::default()
        })
        .collect::<Vec<_>>();

    let outcome = assemble_registry(&modules, &HostChannels::from_live())
        .unwrap_or_else(|error| panic!("real registry must assemble: {error:?}"));
    (outcome.registry, outcome.warnings)
}

fn real_registry() -> ConfigSchemaRegistry {
    real_registry_with_warnings().0
}

fn delta(entries: impl IntoIterator<Item = (&'static str, ConfigValue)>) -> ScopeDelta {
    ScopeDelta {
        values: entries
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    }
}

fn scoped(deltas: impl IntoIterator<Item = (ConfigScope, ScopeDelta)>) -> ScopedConfig {
    ScopedConfig {
        deltas: deltas.into_iter().collect(),
        ..ScopedConfig::default()
    }
}

fn expansion() -> ExpansionContext {
    ExpansionContext {
        nozzle_diameter_mm: 0.4,
        ..ExpansionContext::default()
    }
}

// ── AC-10 ──────────────────────────────────────────────────────────────────

#[test]
fn ac10_pattern_specific_keys_have_declared_types_defaults_and_bounds() {
    let registry = real_registry();
    // key, field_type, default, min, max, base_key
    let expected: [(&str, &str, &str, Option<f64>, Option<f64>, Option<&str>); 11] = [
        (
            "lateral_lattice_angle_1",
            "float",
            "-45.0",
            Some(-75.0),
            Some(75.0),
            None,
        ),
        (
            "lateral_lattice_angle_2",
            "float",
            "45.0",
            Some(-75.0),
            Some(75.0),
            None,
        ),
        (
            "infill_overhang_angle",
            "float",
            "60.0",
            Some(15.0),
            Some(75.0),
            None,
        ),
        (
            "skin_infill_depth",
            "float",
            "2.0",
            Some(0.0),
            Some(100.0),
            None,
        ),
        (
            "infill_lock_depth",
            "float",
            "1.0",
            Some(0.0),
            Some(100.0),
            None,
        ),
        (
            "skin_infill_density",
            "percent",
            "25%",
            Some(0.0),
            Some(100.0),
            None,
        ),
        (
            "skeleton_infill_density",
            "percent",
            "25%",
            Some(0.0),
            Some(100.0),
            None,
        ),
        (
            "skin_infill_line_width",
            "float_or_percent",
            "100%",
            Some(0.0),
            None,
            Some("nozzle_diameter"),
        ),
        (
            "skeleton_infill_line_width",
            "float_or_percent",
            "100%",
            Some(0.0),
            None,
            Some("nozzle_diameter"),
        ),
        ("symmetric_infill_y_axis", "bool", "false", None, None, None),
        (
            "infill_shift_step",
            "float",
            "0.4",
            Some(0.0),
            Some(10.0),
            None,
        ),
    ];
    for (key, field_type, default, min, max, base_key) in expected {
        let entry = registry
            .entry(key)
            .unwrap_or_else(|| panic!("real registry must declare {key}"));
        assert_eq!(entry.field_type, field_type, "{key} field_type");
        assert_eq!(
            entry.default.as_deref(),
            Some(default),
            "{key} declared default"
        );
        assert_eq!(entry.min, min, "{key} min");
        assert_eq!(entry.max, max, "{key} max");
        assert_eq!(entry.base_key.as_deref(), base_key, "{key} base_key");
    }
}

#[test]
fn ac10_unauthored_defaults_resolve_through_the_registry() {
    let registry = real_registry();
    let resolved = resolve_scope_stack(
        &registry,
        &scoped([]),
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect("default config must resolve");
    assert_eq!(
        resolved.extensions.get("skin_infill_density"),
        Some(&ConfigValue::Percent(25.0)),
        "skin_infill_density unauthored resolves to 25%"
    );
    assert_eq!(
        resolved.extensions.get("skeleton_infill_density"),
        Some(&ConfigValue::Percent(25.0)),
        "skeleton_infill_density unauthored resolves to 25%"
    );
    assert_eq!(
        resolved.extensions.get("skin_infill_line_width"),
        Some(&ConfigValue::FloatOrPercent {
            value: 0.4,
            is_percent: false,
        }),
        "skin_infill_line_width 100% resolves to 0.4 mm at nozzle 0.4"
    );
    assert_eq!(
        resolved.extensions.get("skeleton_infill_line_width"),
        Some(&ConfigValue::FloatOrPercent {
            value: 0.4,
            is_percent: false,
        }),
        "skeleton_infill_line_width 100% resolves to 0.4 mm at nozzle 0.4"
    );
    assert_eq!(
        resolved.extensions.get("infill_shift_step"),
        Some(&ConfigValue::Float(0.4)),
        "infill_shift_step resolves to canonical 0.4"
    );
}

#[test]
fn ac10_infill_shift_step_is_declared_by_locked_zag_only() {
    let declaring_modules: Vec<String> = real_manifest_entries()
        .into_iter()
        .filter(|(_, entries)| entries.contains_key("infill_shift_step"))
        .map(|(module_id, _)| module_id)
        .collect();
    assert_eq!(
        declaring_modules,
        vec!["com.core.locked-zag-infill".to_string()],
        "infill_shift_step must be declared by com.core.locked-zag-infill only"
    );

    let registry = real_registry();
    let entry = registry
        .entry("infill_shift_step")
        .expect("real registry must declare infill_shift_step");
    assert_eq!(
        entry.provenance,
        vec!["com.core.locked-zag-infill".to_string()],
        "registry provenance for infill_shift_step must name locked-zag-infill only"
    );
}

#[test]
fn ac10_new_modules_do_not_warn_module_default_for_host_key() {
    let (_registry, warnings) = real_registry_with_warnings();
    for module in [
        "com.core.lateral-lattice-infill",
        "com.core.lateral-honeycomb-infill",
        "com.core.locked-zag-infill",
    ] {
        assert!(
            !warnings.iter().any(|warning| matches!(
                warning,
                RegistryWarning::ModuleDefaultForHostKey { module_id, .. }
                    if module_id == module
            )),
            "no ModuleDefaultForHostKey is allowed for {module}: {warnings:?}"
        );
    }
}

// ── AC-N1 ──────────────────────────────────────────────────────────────────

fn resolve_authored_error(
    registry: &ConfigSchemaRegistry,
    key: &str,
    value: ConfigValue,
) -> ResolutionError {
    let mut ingestor = ConfigIngestor::new(registry);
    let mut map: HashMap<ConfigKey, ConfigValue> = HashMap::new();
    map.insert(key.to_owned(), value);
    ingestor
        .ingest_flat(&map)
        .unwrap_or_else(|error| panic!("{key} must ingest: {error:?}"));
    let outcome = ingestor.finish();
    resolve_scope_stack(
        registry,
        &outcome.scoped,
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect_err(&format!("{key} must be rejected"))
}

#[test]
fn ac_n1_out_of_range_values_are_rejected_naming_the_key() {
    let registry = real_registry();
    let cases: [(&str, ConfigValue); 6] = [
        ("lateral_lattice_angle_1", ConfigValue::Float(-80.0)),
        ("lateral_lattice_angle_2", ConfigValue::Float(80.0)),
        ("infill_overhang_angle", ConfigValue::Float(10.0)),
        (
            "skin_infill_density",
            ConfigValue::String("101%".to_owned()),
        ),
        ("skin_infill_depth", ConfigValue::Float(-1.0)),
        ("infill_shift_step", ConfigValue::Float(11.0)),
    ];
    for (key, value) in cases {
        let error = resolve_authored_error(&registry, key, value);
        assert!(
            matches!(
                &error,
                ResolutionError::Application(slicer_ir::ConfigResolutionError::OutOfRange {
                    key: rejected,
                    ..
                }) if rejected == key
            ),
            "{key} must be rejected as OutOfRange naming {key}, got {error:?}"
        );
    }
}

#[test]
fn ac_n1_wrong_typed_bool_is_rejected_naming_the_key() {
    let registry = real_registry();
    let error = resolve_scope_stack(
        &registry,
        &scoped([(
            ConfigScope::Global,
            delta([(
                "symmetric_infill_y_axis",
                ConfigValue::String("abc".to_owned()),
            )]),
        )]),
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect_err("symmetric_infill_y_axis = \"abc\" must be rejected");
    assert!(
        matches!(
            &error,
            ResolutionError::Application(slicer_ir::ConfigResolutionError::TypeMismatch {
                key,
                ..
            }) if key == "symmetric_infill_y_axis"
        ),
        "symmetric_infill_y_axis = \"abc\" must be TypeMismatch naming the key, got {error:?}"
    );
}
