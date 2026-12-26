//! AC-1, AC-N3 (and later AC-8) for the internal-solid holder axis.
//!
//! The real registry is assembled from the committed core-module manifests
//! plus `HostChannels::from_live()`, using the same manifest TOML projection as
//! `resolved_config_view_tdd.rs` (duplicated because `slicer-config` cannot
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

/// The real registry plus its reconciliation warnings.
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

// ── AC-1 ───────────────────────────────────────────────────────────────────

#[test]
fn ac1_internal_solid_fill_holder_is_a_string_registry_key_with_default() {
    let registry = real_registry();
    let entry = registry
        .entry("internal_solid_fill_holder")
        .expect("real registry must declare internal_solid_fill_holder");
    assert_eq!(entry.field_type, "string");
    assert_eq!(entry.default.as_deref(), Some("rectilinear-infill"));
}

#[test]
fn ac1_internal_solid_fill_holder_default_global_and_object_scopes() {
    let registry = real_registry();

    let default = resolve_scope_stack(
        &registry,
        &scoped([]),
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect("default config must resolve");
    assert_eq!(default.internal_solid_fill_holder(), "rectilinear-infill");

    let global = resolve_scope_stack(
        &registry,
        &scoped([(
            ConfigScope::Global,
            delta([(
                "internal_solid_fill_holder",
                ConfigValue::String("monotonic-infill".to_owned()),
            )]),
        )]),
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect("global holder must resolve");
    assert_eq!(global.internal_solid_fill_holder(), "monotonic-infill");

    let authored = scoped([
        (
            ConfigScope::Global,
            delta([(
                "internal_solid_fill_holder",
                ConfigValue::String("monotonic-infill".to_owned()),
            )]),
        ),
        (
            ConfigScope::Object("obj-a".to_owned()),
            delta([(
                "internal_solid_fill_holder",
                ConfigValue::String("crosshatch-infill".to_owned()),
            )]),
        ),
    ]);
    let obj_a = resolve_scope_stack(
        &registry,
        &authored,
        &ResolutionTarget {
            object_id: "obj-a".to_owned(),
            ..ResolutionTarget::default()
        },
        &expansion(),
    )
    .expect("object holder override must resolve");
    assert_eq!(obj_a.internal_solid_fill_holder(), "crosshatch-infill");

    let obj_b = resolve_scope_stack(
        &registry,
        &authored,
        &ResolutionTarget {
            object_id: "obj-b".to_owned(),
            ..ResolutionTarget::default()
        },
        &expansion(),
    )
    .expect("unscoped object must resolve");
    assert_eq!(
        obj_b.internal_solid_fill_holder(),
        "monotonic-infill",
        "the other object keeps the global override, not obj-a's value"
    );
}

// ── AC-N3 ──────────────────────────────────────────────────────────────────

#[test]
fn ac_n3_pattern_enums_are_dropped_and_holder_only_resolution_keeps_defaults() {
    let registry = real_registry();
    for key in ["sparse_infill_pattern", "internal_solid_infill_pattern"] {
        assert!(
            registry.entry(key).is_none(),
            "the real registry must not declare the Orca pattern enum {key} (ADR-0076)"
        );
    }

    let mut authored: HashMap<ConfigKey, ConfigValue> = HashMap::new();
    authored.insert(
        "sparse_infill_pattern".to_owned(),
        ConfigValue::String("crosshatch".to_owned()),
    );
    authored.insert(
        "internal_solid_infill_pattern".to_owned(),
        ConfigValue::String("monotonic".to_owned()),
    );
    authored.insert("sparse_infill_density".to_owned(), ConfigValue::Float(20.0));

    let mut ingestor = ConfigIngestor::new(&registry);
    ingestor
        .ingest_flat(&authored)
        .expect("authoring the Orca pattern enums must ingest without error");
    let outcome = ingestor.finish();
    for dropped in ["sparse_infill_pattern", "internal_solid_infill_pattern"] {
        assert!(
            outcome.warnings.iter().any(|warning| matches!(
                warning,
                slicer_config::IngestionWarning::UnrecognizedKey { wire_key, .. }
                    if wire_key == dropped
            )),
            "the undeclared pattern enum {dropped} must be warn-dropped: {:?}",
            outcome.warnings
        );
    }

    let resolved = resolve_scope_stack(
        &registry,
        &outcome.scoped,
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect("resolution after dropping the enums must succeed");
    assert_eq!(resolved.sparse_fill_holder, "rectilinear-infill");
    assert_eq!(resolved.internal_solid_fill_holder(), "rectilinear-infill");
}

// ── AC-1: solid_infill_direction ──────────────────────────────────────────

#[test]
fn ac1_solid_infill_direction_defaults_to_45_and_rejects_out_of_range() {
    let registry = real_registry();
    let resolved = resolve_scope_stack(
        &registry,
        &scoped([]),
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect("default config must resolve");
    assert_eq!(
        resolved.extensions.get("solid_infill_direction"),
        Some(&ConfigValue::Float(45.0)),
        "solid_infill_direction default is 45.0"
    );

    let error = resolve_scope_stack(
        &registry,
        &scoped([(
            ConfigScope::Global,
            delta([("solid_infill_direction", ConfigValue::Float(400.0))]),
        )]),
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect_err("400 is outside [0, 360]");
    assert!(
        matches!(
            &error,
            ResolutionError::Application(slicer_ir::ConfigResolutionError::OutOfRange { key, .. })
                if key == "solid_infill_direction"
        ),
        "400 must be rejected as OutOfRange naming solid_infill_direction, got {error:?}"
    );
}

// ── AC-8: no ModuleDefaultForHostKey for the new modules ──────────────────

#[test]
fn ac8_new_modules_do_not_warn_module_default_for_host_key() {
    let (_registry, warnings) = real_registry_with_warnings();
    for module in ["com.core.crosshatch-infill", "com.core.monotonic-infill"] {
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
