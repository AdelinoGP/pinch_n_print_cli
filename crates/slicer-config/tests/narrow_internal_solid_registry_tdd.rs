//! Packet 64 AC-12: the `detect_narrow_internal_solid_infill` and `seam_gap`
//! registry declarations, their resolved values, and the `min = 0` bound.
//!
//! The registry is assembled from the committed core-module manifests plus
//! `HostChannels::from_live()`, using the same TOML projection as
//! `surface_filler_keys_registry_tdd.rs` (duplicated because `slicer-config`
//! cannot depend on `slicer-scheduler`). Directories without a manifest are
//! skipped: a gitignored `.wasm` artifact can leave an empty module directory
//! in a working tree.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use slicer_config::{
    assemble_registry, resolve_scope_stack, ConfigSchemaRegistry, ConfigScope, ExpansionContext,
    HostChannels, ModuleDeclaration, ResolutionTarget, ScopeDelta, ScopedConfig,
};
use slicer_ir::config_schema::{ConfigFieldEntry, ConfigSchema};
use slicer_ir::ConfigValue;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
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

fn parse_manifest_field(value: &toml::Value) -> ConfigFieldEntry {
    if let Some(field_type) = value.as_str() {
        return ConfigFieldEntry {
            field_type: field_type.to_owned(),
            ..ConfigFieldEntry::default()
        };
    }
    let table = value
        .as_table()
        .expect("config.schema entries must be a string or a table");
    let field_type = table
        .get("type")
        .and_then(toml::Value::as_str)
        .expect("config.schema.<key>.type is required");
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

/// Every manifest under `modules/core-modules` that has a `<stem>.toml`.
fn real_manifest_entries() -> Vec<(String, BTreeMap<String, ConfigFieldEntry>)> {
    let modules_dir = workspace_root().join("modules/core-modules");
    let mut paths = std::fs::read_dir(&modules_dir)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", modules_dir.display()))
        .map(|entry| entry.expect("module directory entry").path())
        .filter(|path| path.is_dir())
        .collect::<Vec<_>>();
    paths.sort();

    let mut parsed = Vec::new();
    for path in paths {
        let stem = path
            .file_name()
            .and_then(|name| name.to_str())
            .expect("module directory name must be UTF-8");
        let manifest_path = path.join(format!("{stem}.toml"));
        if !manifest_path.is_file() {
            // Artifact-only directory (a gitignored `.wasm` can outlive its
            // sources in a working tree).
            continue;
        }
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
            .map(|(key, value)| (key.clone(), parse_manifest_field(value)))
            .collect();
        parsed.push((module_id, entries));
    }
    assert!(
        parsed.len() > 3,
        "real core-module manifest scan found {} manifests",
        parsed.len()
    );
    parsed
}

fn real_registry() -> ConfigSchemaRegistry {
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
    outcome.registry
}

fn expansion(nozzle_diameter_mm: f64) -> ExpansionContext {
    ExpansionContext {
        nozzle_diameter_mm,
        ..ExpansionContext::default()
    }
}

fn delta<const N: usize>(entries: [(&str, ConfigValue); N]) -> ScopeDelta {
    let mut map = BTreeMap::new();
    for (key, value) in entries {
        map.insert(key.to_owned(), value);
    }
    ScopeDelta { values: map }
}

fn scoped(deltas: impl IntoIterator<Item = (ConfigScope, ScopeDelta)>) -> ScopedConfig {
    ScopedConfig {
        deltas: deltas.into_iter().collect(),
        ..ScopedConfig::default()
    }
}

/// `detect_narrow_internal_solid_infill` is a canonical `PrintObjectConfig`
/// bool: default `true`, denied at tool scope, declared identically by all three
/// internal-solid holders (no `TypeDisagreement` in `assemble_registry`).
#[test]
fn ac12_detect_narrow_internal_solid_infill_contract() {
    let registry = real_registry();
    let entry = registry
        .entry("detect_narrow_internal_solid_infill")
        .expect("the registry must declare detect_narrow_internal_solid_infill");
    assert_eq!(entry.field_type, "bool");
    assert_eq!(entry.default.as_deref(), Some("true"));
    assert_eq!(entry.min, None);
    assert_eq!(entry.max, None);
    assert_eq!(entry.denied_scopes, ["extruder", "tool"]);
}

/// `seam_gap` is a canonical `PrintRegionConfig` `coFloatOrPercent` with
/// `min = 0`, no `max`, based on the nozzle diameter, default `10%`.
///
/// The merged `denied_scopes` is the union over declarers: the three holders
/// deny `tool`, and `concentric-infill` (packet 14) also denies `extruder`.
#[test]
fn ac12_seam_gap_contract() {
    let registry = real_registry();
    let entry = registry
        .entry("seam_gap")
        .expect("the registry must declare seam_gap");
    assert_eq!(entry.field_type, "float_or_percent");
    assert_eq!(entry.base_key.as_deref(), Some("nozzle_diameter"));
    assert_eq!(entry.default.as_deref(), Some("10%"));
    assert_eq!(entry.min, Some(0.0));
    assert_eq!(entry.max, None);
    assert!(
        entry.denied_scopes.iter().any(|scope| scope == "tool"),
        "seam_gap must be denied at tool scope, got {:?}",
        entry.denied_scopes
    );
    for region_scope in ["object", "layer_range", "modifier", "paint_semantic"] {
        assert!(
            !entry
                .denied_scopes
                .iter()
                .any(|scope| scope == region_scope),
            "canonical reads seam_gap from PrintRegionConfig, so {region_scope} must stay statable"
        );
    }
}

/// The `10%` default is live: it expands against the nozzle diameter.
#[test]
fn ac12_seam_gap_default_expands_against_the_nozzle() {
    let registry = real_registry();
    for (nozzle, expected) in [(0.4, 0.04), (0.6, 0.06)] {
        // `nozzle_diameter` is declared by the manifests, so the expansion
        // resolves the base from the merged config (canonical reads the region's
        // own nozzle); the scope carries it explicitly.
        let resolved = resolve_scope_stack(
            &registry,
            &scoped([(
                ConfigScope::Global,
                delta([("nozzle_diameter", ConfigValue::Float(nozzle))]),
            )]),
            &ResolutionTarget::default(),
            &expansion(nozzle),
        )
        .expect("default config must resolve");
        let value = resolved
            .extensions
            .get("seam_gap")
            .expect("seam_gap must be seeded and expanded");
        let absolute = match value {
            ConfigValue::Float(value) => *value,
            ConfigValue::FloatOrPercent {
                value,
                is_percent: false,
            } => *value,
            other => panic!("expanded seam_gap must be absolute, got {other:?}"),
        };
        assert!(
            (absolute - expected).abs() < 1e-9,
            "10% of a {nozzle} mm nozzle must expand to {expected}, got {absolute}"
        );
    }
}

/// A negative `seam_gap` is rejected by the `min = 0` bound at object scope, not
/// clamped.
#[test]
fn ac12_seam_gap_minimum_rejects_a_negative_override() {
    let registry = real_registry();
    let error = resolve_scope_stack(
        &registry,
        &scoped([(
            ConfigScope::Object("obj-a".to_owned()),
            delta([("seam_gap", ConfigValue::Float(-0.1))]),
        )]),
        &ResolutionTarget {
            object_id: "obj-a".to_owned(),
            ..ResolutionTarget::default()
        },
        &expansion(0.4),
    );
    assert!(
        error.is_err(),
        "a negative seam_gap must be rejected by the min = 0 bound, not clamped"
    );
}

/// `detect_narrow_internal_solid_infill` is statable per object and defaults to
/// `true` elsewhere.
#[test]
fn ac12_detect_key_resolves_per_object() {
    let registry = real_registry();
    let scoped_config = scoped([(
        ConfigScope::Object("obj-a".to_owned()),
        delta([(
            "detect_narrow_internal_solid_infill",
            ConfigValue::Bool(false),
        )]),
    )]);

    let first = resolve_scope_stack(
        &registry,
        &scoped_config,
        &ResolutionTarget {
            object_id: "obj-a".to_owned(),
            ..ResolutionTarget::default()
        },
        &expansion(0.4),
    )
    .expect("the object override must resolve");
    assert_eq!(
        first.extensions.get("detect_narrow_internal_solid_infill"),
        Some(&ConfigValue::Bool(false)),
        "obj-a authors the split off"
    );

    let second = resolve_scope_stack(
        &registry,
        &scoped_config,
        &ResolutionTarget {
            object_id: "obj-b".to_owned(),
            ..ResolutionTarget::default()
        },
        &expansion(0.4),
    )
    .expect("the default must resolve for the other object");
    assert_eq!(
        second.extensions.get("detect_narrow_internal_solid_infill"),
        Some(&ConfigValue::Bool(true)),
        "obj-b keeps the canonical default"
    );
}
