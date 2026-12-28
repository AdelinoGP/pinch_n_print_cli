//! AC-8 and AC-9 for packet 21's surface fill order and flow-calibration keys.
//!
//! The real registry is assembled from the committed core-module manifests
//! plus `HostChannels::from_live()`, using the same manifest TOML projection as
//! `surface_filler_keys_registry_tdd.rs` (duplicated because `slicer-config`
//! cannot depend on `slicer-scheduler`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use slicer_config::{
    assemble_registry, resolve_scope_stack, ConfigIngestionError, ConfigIngestor,
    ConfigSchemaRegistry, ConfigScope, ExpansionContext, HostChannels, ModuleDeclaration,
    RegistryWarning, ResolutionError, ResolutionTarget, ScopeDelta, ScopedConfig,
};
use slicer_ir::config_schema::{ConfigFieldEntry, ConfigSchema};
use slicer_ir::ConfigValue;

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

fn real_manifest_entries() -> Vec<(String, BTreeMap<String, ConfigFieldEntry>)> {
    let modules_dir = workspace_root().join("modules/core-modules");
    let mut paths = std::fs::read_dir(&modules_dir)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", modules_dir.display()))
        .map(|entry| entry.expect("module directory entry").path())
        .filter(|path| path.is_dir())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|stem| path.join(format!("{stem}.toml")).is_file())
        })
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

fn expansion() -> ExpansionContext {
    ExpansionContext {
        nozzle_diameter_mm: 0.4,
        ..ExpansionContext::default()
    }
}

fn declaring_modules(key: &str) -> Vec<String> {
    real_manifest_entries()
        .into_iter()
        .filter(|(_, entries)| entries.contains_key(key))
        .map(|(module_id, _)| module_id)
        .collect()
}

// ── AC-8 ───────────────────────────────────────────────────────────────────

#[test]
fn ac8_fill_order_keys_are_three_value_enums_and_calib_is_bool() {
    let (_registry, _warnings) = real_registry_with_warnings();
    let registry = real_registry();
    for key in ["top_surface_fill_order", "bottom_surface_fill_order"] {
        let entry = registry
            .entry(key)
            .unwrap_or_else(|| panic!("real registry must declare {key}"));
        assert_eq!(entry.field_type, "enum", "{key} field_type");
        assert_eq!(
            entry.values,
            Some(vec![
                "default".to_owned(),
                "outward".to_owned(),
                "inward".to_owned()
            ]),
            "{key} values"
        );
        assert_eq!(entry.default.as_deref(), Some("default"), "{key} default");
    }
    let calib = registry
        .entry("calib_flowrate_topinfill_special_order")
        .expect("real registry must declare calib_flowrate_topinfill_special_order");
    assert_eq!(calib.field_type, "bool");
    assert_eq!(calib.default.as_deref(), Some("false"));
}

#[test]
fn ac8_fill_order_and_calib_declaration_rosters() {
    for key in ["top_surface_fill_order", "bottom_surface_fill_order"] {
        assert_eq!(
            declaring_modules(key),
            vec![
                "com.core.archimedean-chords-infill".to_string(),
                "com.core.concentric-infill".to_string(),
                "com.core.octagram-spiral-infill".to_string(),
            ],
            "{key} declarers"
        );
        for module in [
            "com.core.rectilinear-infill",
            "com.core.gyroid-infill",
            "com.core.monotonic-infill",
            "com.core.monotonicline-infill",
            "com.core.alignedrectilinear-infill",
        ] {
            assert!(
                !declaring_modules(key).contains(&module.to_string()),
                "{module} must not declare {key}"
            );
        }
    }
    assert_eq!(
        declaring_modules("calib_flowrate_topinfill_special_order"),
        vec![
            "com.core.archimedean-chords-infill".to_string(),
            "com.core.hilbert-curve-infill".to_string(),
            "com.core.octagram-spiral-infill".to_string(),
        ],
        "calib_flowrate_topinfill_special_order declarers"
    );
}

// ── AC-9 ───────────────────────────────────────────────────────────────────

fn ingest_object_value(
    registry: &ConfigSchemaRegistry,
    scope: ConfigScope,
    key: &str,
    value: ConfigValue,
) -> Result<ScopedConfig, ConfigIngestionError> {
    let mut ingestor = ConfigIngestor::new(registry);
    let mut values = std::collections::HashMap::new();
    values.insert(key.to_owned(), value);
    ingestor.ingest_delta(scope, &values)?;
    Ok(ingestor.finish().scoped)
}

fn resolve_for(
    registry: &ConfigSchemaRegistry,
    scoped: &ScopedConfig,
    object_id: &str,
    tool_index: Option<u32>,
) -> Result<slicer_ir::ResolvedConfig, ResolutionError> {
    resolve_scope_stack(
        registry,
        scoped,
        &ResolutionTarget {
            object_id: object_id.to_owned(),
            tool_index,
            ..ResolutionTarget::default()
        },
        &expansion(),
    )
}

#[test]
fn ac9_bool_one_ingests_per_object_and_resolves_true_false() {
    let registry = real_registry();
    let key = "calib_flowrate_topinfill_special_order";
    let scoped = ingest_object_value(
        &registry,
        ConfigScope::Object("A".to_owned()),
        key,
        ConfigValue::String("1".to_owned()),
    )
    .expect("\"1\" must ingest as bool");
    let a = resolve_for(&registry, &scoped, "A", None).expect("object A resolves");
    assert_eq!(
        a.extensions.get(key),
        Some(&ConfigValue::Bool(true)),
        "object A must resolve \"1\" to Bool(true)"
    );
    let b = resolve_for(&registry, &scoped, "B", None).expect("object B resolves");
    assert_eq!(
        b.extensions.get(key),
        Some(&ConfigValue::Bool(false)),
        "object B keeps the false default"
    );

    let scoped_zero = ingest_object_value(
        &registry,
        ConfigScope::Object("A".to_owned()),
        key,
        ConfigValue::String("0".to_owned()),
    )
    .expect("\"0\" must ingest as bool");
    let zero = resolve_for(&registry, &scoped_zero, "A", None).expect("object A resolves");
    assert_eq!(zero.extensions.get(key), Some(&ConfigValue::Bool(false)));
}

#[test]
fn ac9_yes_is_type_mismatch_naming_key() {
    let registry = real_registry();
    let key = "calib_flowrate_topinfill_special_order";
    let error = ingest_object_value(
        &registry,
        ConfigScope::Object("A".to_owned()),
        key,
        ConfigValue::String("yes".to_owned()),
    )
    .expect_err("\"yes\" is not a bool spelling");
    match error {
        ConfigIngestionError::TypeMismatch { key: named, .. } => {
            assert_eq!(named, key, "TypeMismatch must name the key");
        }
        other => panic!("expected TypeMismatch, got {other:?}"),
    }
}

#[test]
fn ac9_tool_scope_is_denied() {
    let registry = real_registry();
    let key = "calib_flowrate_topinfill_special_order";
    // Author the bool at Tool(0) directly (the scope policy is enforced by
    // resolution's admission set, not by ingestion).
    let scoped = ScopedConfig {
        deltas: BTreeMap::from([(
            ConfigScope::Tool(0),
            ScopeDelta {
                values: BTreeMap::from([(key.to_owned(), ConfigValue::Bool(true))]),
            },
        )]),
        ..ScopedConfig::default()
    };
    let error = resolve_for(&registry, &scoped, "A", Some(0))
        .expect_err("tool scope must be denied for calib_flowrate_topinfill_special_order");
    assert!(
        matches!(error, ResolutionError::ScopeDenied { .. }),
        "expected ScopeDenied, got {error:?}"
    );
}
