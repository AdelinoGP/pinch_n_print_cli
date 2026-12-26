//! AC-10 registry bullets for the packet-11 infill alignment keys.
//!
//! The real registry is assembled from the committed core-module manifests
//! plus `HostChannels::from_live()`, using the same manifest TOML projection as
//! `fill_holder_axis_registry_tdd.rs` (duplicated because `slicer-config`
//! cannot depend on `slicer-scheduler`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use slicer_config::{
    assemble_registry, resolve_scope_stack, ConfigSchemaRegistry, ConfigScope, ExpansionContext,
    HostChannels, ModuleDeclaration, RegistryWarning, ResolutionError, ResolutionTarget,
    ScopeDelta, ScopedConfig,
};
use slicer_ir::config_schema::{ConfigFieldEntry, ConfigSchema};
use slicer_ir::{ConfigResolutionError, ConfigValue};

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

#[test]
fn ac10_align_infill_direction_to_model_is_bool_default_false_permissive() {
    let registry = real_registry();
    let entry = registry
        .entry("align_infill_direction_to_model")
        .expect("real registry must declare align_infill_direction_to_model");
    assert_eq!(entry.field_type, "bool");
    assert_eq!(entry.default.as_deref(), Some("false"));
    assert!(
        entry.denied_scopes.is_empty(),
        "align_infill_direction_to_model is permissive, denied scopes: {:?}",
        entry.denied_scopes
    );

    let resolved = resolve_scope_stack(
        &registry,
        &scoped([]),
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect("default config must resolve");
    assert!(!resolved.align_infill_direction_to_model());
    assert_eq!(resolved.model_rotation_deg(), 0.0);
}

#[test]
fn ac10_model_rotation_deg_is_unseeded_float_with_canonical_denials() {
    let registry = real_registry();
    let entry = registry
        .entry("model_rotation_deg")
        .expect("real registry must declare model_rotation_deg");
    assert_eq!(entry.field_type, "float");
    assert_eq!(
        entry.default, None,
        "model_rotation_deg must stay unseeded; the wire renders default null"
    );
    assert_eq!(
        entry.denied_scopes,
        ["layer_range", "modifier", "paint_semantic", "tool"],
        "model_rotation_deg keeps the object scope statable and denies the rest"
    );
}

#[test]
fn ac10_reader_manifests_carry_no_module_default_for_host_key() {
    let (_registry, warnings) = real_registry_with_warnings();
    for module in [
        "com.core.rectilinear-infill",
        "com.core.gyroid-infill",
        "com.core.lightning-infill",
        "com.core.crosshatch-infill",
        "com.core.monotonic-infill",
        "com.core.infill-linker",
    ] {
        assert!(
            !warnings.iter().any(|warning| matches!(
                warning,
                RegistryWarning::ModuleDefaultForHostKey { module_id, key }
                    if module_id == module
                        && (*key == "align_infill_direction_to_model"
                            || *key == "model_rotation_deg")
            )),
            "no ModuleDefaultForHostKey for the alignment host keys is allowed for {module}"
        );
    }
}

#[test]
fn ac10_model_rotation_deg_is_denied_in_a_modifier_scope() {
    let registry = real_registry();
    let error = resolve_scope_stack(
        &registry,
        &scoped([(
            ConfigScope::Modifier {
                object_id: "obj-1".to_owned(),
                modifier_id: "mod-1".to_owned(),
            },
            delta([("model_rotation_deg", ConfigValue::Float(30.0))]),
        )]),
        &ResolutionTarget {
            object_id: "obj-1".to_owned(),
            modifier_ids: vec!["mod-1".to_owned()],
            ..ResolutionTarget::default()
        },
        &expansion(),
    )
    .expect_err("model_rotation_deg must be denied in a modifier delta");
    assert!(
        matches!(
            &error,
            ResolutionError::ScopeDenied { key, scope: ConfigScope::Modifier { .. } } if key == "model_rotation_deg"
        ),
        "expected ScopeDenied naming model_rotation_deg, got {error:?}"
    );
}

#[test]
fn ac_n1_fill_multiline_bounds_and_declarations_reconcile() {
    let registry = real_registry();
    for value in [0_i64, 11_i64] {
        let error = resolve_scope_stack(
            &registry,
            &scoped([(
                ConfigScope::Global,
                delta([("fill_multiline", ConfigValue::Int(value))]),
            )]),
            &ResolutionTarget::default(),
            &expansion(),
        )
        .expect_err("fill_multiline must reject values outside [1, 10]");
        assert!(
            matches!(
                &error,
                ResolutionError::Application(
                    ConfigResolutionError::OutOfRange { key, .. }
                ) if key == "fill_multiline"
            ),
            "fill_multiline = {value} must be OutOfRange naming fill_multiline, got {error:?}"
        );
    }
    let error = resolve_scope_stack(
        &registry,
        &scoped([(
            ConfigScope::Global,
            delta([("fill_multiline", ConfigValue::String("abc".to_owned()))]),
        )]),
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect_err("a string is not an int");
    assert!(
        matches!(
            &error,
            ResolutionError::Application(ConfigResolutionError::TypeMismatch { key, .. })
                if key == "fill_multiline"
        ),
        "fill_multiline = \"abc\" must be TypeMismatch naming fill_multiline, got {error:?}"
    );

    // Every manifest that declares fill_multiline must carry the canonical
    // `int` table (default 1, [1, 10]); assemble_registry above already
    // succeeded, so no TypeDisagreement was raised. In this tree the packet-13
    // lateral and locked-zag modules are not present yet (deviation recorded
    // in packet.spec.md), so the five present declarers are listed explicitly.
    let mut declarers = Vec::new();
    for (module_id, entries) in real_manifest_entries() {
        if let Some(entry) = entries.get("fill_multiline") {
            assert_eq!(entry.field_type, "int", "{module_id}");
            assert_eq!(entry.default.as_deref(), Some("1"), "{module_id}");
            assert_eq!(entry.min, Some(1.0), "{module_id}");
            assert_eq!(entry.max, Some(10.0), "{module_id}");
            declarers.push(module_id);
        }
    }
    declarers.sort();
    assert_eq!(
        declarers,
        vec![
            "com.core.crosshatch-infill".to_owned(),
            "com.core.gyroid-infill".to_owned(),
            "com.core.infill-linker".to_owned(),
            "com.core.lightning-infill".to_owned(),
            "com.core.rectilinear-infill".to_owned(),
        ],
        "the present fill_multiline declarers must carry the identical table"
    );
    let entry = registry
        .entry("fill_multiline")
        .expect("real registry must declare fill_multiline");
    assert_eq!(entry.field_type, "int");
    assert_eq!(entry.default.as_deref(), Some("1"));
    assert_eq!(entry.min, Some(1.0));
    assert_eq!(entry.max, Some(10.0));
}

#[test]
fn ac10_align_infill_direction_to_model_wrong_type_is_a_type_mismatch() {
    let registry = real_registry();
    let error = resolve_scope_stack(
        &registry,
        &scoped([(
            ConfigScope::Global,
            delta([(
                "align_infill_direction_to_model",
                ConfigValue::String("maybe".to_owned()),
            )]),
        )]),
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect_err("a string is not a bool");
    assert!(
        matches!(
            &error,
            ResolutionError::Application(ConfigResolutionError::TypeMismatch { key, .. })
                if key == "align_infill_direction_to_model"
        ),
        "expected TypeMismatch naming align_infill_direction_to_model, got {error:?}"
    );
}
