//! AC-1 and AC-N2 for packet 14's surface filler keys.
//!
//! The real registry is assembled from the committed core-module manifests
//! plus `HostChannels::from_live()`, using the same manifest TOML projection as
//! `resolved_config_view_tdd.rs` (duplicated because `slicer-config` cannot
//! depend on `slicer-scheduler`).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use slicer_config::{
    assemble_registry, resolve_scope_stack, ConfigIngestor, ConfigSchemaRegistry, ExpansionContext,
    HostChannels, ModuleDeclaration, RegistryWarning, ResolutionTarget, ScopedConfig,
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

fn expansion() -> ExpansionContext {
    ExpansionContext {
        nozzle_diameter_mm: 0.4,
        ..ExpansionContext::default()
    }
}

fn default_resolved(registry: &ConfigSchemaRegistry) -> slicer_ir::ResolvedConfig {
    resolve_scope_stack(
        registry,
        &ScopedConfig::default(),
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect("default config must resolve")
}

#[test]
fn ac1_center_of_surface_pattern_is_enum_with_three_values_and_default() {
    let registry = real_registry();
    let entry = registry
        .entry("center_of_surface_pattern")
        .expect("real registry must declare center_of_surface_pattern");
    assert_eq!(entry.field_type, "enum");
    assert_eq!(
        entry.values,
        Some(vec![
            "each_surface".to_owned(),
            "each_model".to_owned(),
            "each_assembly".to_owned()
        ])
    );
    assert_eq!(entry.default.as_deref(), Some("each_surface"));
}

#[test]
fn ac1_sparse_infill_smooth_factor_is_bounded_percent_with_zero_default() {
    let registry = real_registry();
    let entry = registry
        .entry("sparse_infill_smooth_factor")
        .expect("real registry must declare sparse_infill_smooth_factor");
    assert_eq!(entry.field_type, "percent");
    assert_eq!(entry.default.as_deref(), Some("0%"));
    assert_eq!(entry.min, Some(0.0));
    assert_eq!(entry.max, Some(100.0));

    let resolved = default_resolved(&registry);
    assert_eq!(
        resolved.extensions.get("sparse_infill_smooth_factor"),
        Some(&ConfigValue::Percent(0.0)),
        "seeded resolved default must be ConfigValue::Percent(0.0)"
    );
}

#[test]
fn ac1_seam_gap_table_and_resolved_absolute_millimetres() {
    let registry = real_registry();
    let entry = registry
        .entry("seam_gap")
        .expect("real registry must declare seam_gap");
    assert_eq!(entry.field_type, "float_or_percent");
    assert_eq!(entry.base_key.as_deref(), Some("nozzle_diameter"));
    assert_eq!(entry.default.as_deref(), Some("10%"));
    assert_eq!(entry.min, Some(0.0));
    assert_eq!(entry.max, None);
    assert_eq!(entry.denied_scopes, ["extruder", "tool"]);

    let resolved = default_resolved(&registry);
    let value = resolved
        .extensions
        .get("seam_gap")
        .expect("seam_gap must be seeded and expanded");
    match value {
        ConfigValue::Float(value) => {
            assert!(
                (value - 0.04).abs() < 1e-9,
                "10% of 0.4 mm = 0.04, got {value}"
            );
        }
        ConfigValue::FloatOrPercent {
            value,
            is_percent: false,
        } => {
            assert!(
                (value - 0.04).abs() < 1e-9,
                "10% of 0.4 mm = 0.04, got {value}"
            );
        }
        other => panic!("expanded seam_gap must be an absolute value, got {other:?}"),
    }
    assert!(
        resolved
            .extensions
            .contains_key("center_of_surface_pattern"),
        "default enum key must be seeded"
    );
}

#[test]
fn ac1_alignment_reader_tables_carry_no_module_default_and_no_host_warning() {
    let (registry, warnings) = real_registry_with_warnings();
    for key in ["align_infill_direction_to_model", "model_rotation_deg"] {
        let entry = registry
            .entry(key)
            .unwrap_or_else(|| panic!("real registry must declare {key}"));
        assert!(
            !warnings.iter().any(|warning| matches!(
                warning,
                RegistryWarning::ModuleDefaultForHostKey { key: warned, .. } if warned == key
            )),
            "no ModuleDefaultForHostKey naming {key}: {warnings:?}"
        );
        for (module_id, entries) in real_manifest_entries() {
            if let Some(field) = entries.get(key) {
                assert_eq!(
                    field.default, None,
                    "{module_id} must have no `default` key for host key {key}"
                );
            }
        }
        let _ = entry;
    }
    let align = registry
        .entry("align_infill_direction_to_model")
        .expect("align key");
    assert_eq!(align.field_type, "bool");
    let rotation = registry
        .entry("model_rotation_deg")
        .expect("model rotation key");
    assert_eq!(rotation.field_type, "float");

    let declarers: Vec<String> = real_manifest_entries()
        .into_iter()
        .filter(|(_, entries)| entries.contains_key("align_infill_direction_to_model"))
        .map(|(module_id, _)| module_id)
        .collect();
    for module in [
        "com.core.monotonicline-infill",
        "com.core.alignedrectilinear-infill",
        "com.core.hilbert-curve-infill",
        "com.core.archimedean-chords-infill",
        "com.core.octagram-spiral-infill",
    ] {
        assert!(
            declarers.contains(&module.to_owned()),
            "{module} must declare the alignment reader tables"
        );
    }
    assert!(
        !declarers.contains(&"com.core.concentric-infill".to_owned()),
        "concentric-infill must not declare the alignment reader tables"
    );
}

#[test]
fn ac1_solid_direction_reconciles_and_surface_pattern_keys_stay_undeclared() {
    let registry = real_registry();
    let entry = registry
        .entry("solid_infill_direction")
        .expect("real registry must declare solid_infill_direction");
    assert_eq!(entry.field_type, "float");
    let default: f64 = entry
        .default
        .as_deref()
        .expect("solid_infill_direction has default")
        .parse()
        .expect("float default");
    assert!((default - 45.0).abs() < 1e-9);
    assert_eq!(entry.min, Some(0.0));
    assert_eq!(entry.max, Some(360.0));
    for key in ["top_surface_pattern", "separated_infills"] {
        assert!(
            registry.entry(key).is_none(),
            "{key} must not be declared by the registry"
        );
    }
}

#[test]
fn ac_n2_holder_only_surface_pattern_keys_ingest_and_leave_default_holders() {
    let registry = real_registry();
    let mut map: HashMap<ConfigKey, ConfigValue> = HashMap::new();
    map.insert(
        "top_surface_pattern".into(),
        ConfigValue::String("concentric".to_owned()),
    );
    map.insert(
        "bottom_surface_pattern".into(),
        ConfigValue::String("hilbertcurve".to_owned()),
    );
    let mut ingestor = ConfigIngestor::new(&registry);
    ingestor
        .ingest_flat(&map)
        .expect("holder-only pattern keys must ingest without error");
    let outcome = ingestor.finish();
    let resolved = resolve_scope_stack(
        &registry,
        &outcome.scoped,
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect("holder-only surface pattern keys must resolve");
    assert_eq!(resolved.top_fill_holder, "rectilinear-infill");
    assert_eq!(resolved.bottom_fill_holder, "rectilinear-infill");
}

#[test]
fn ac_n2_unknown_center_of_surface_pattern_value_resolves_without_error() {
    let registry = real_registry();
    let mut map: HashMap<ConfigKey, ConfigValue> = HashMap::new();
    map.insert(
        "center_of_surface_pattern".into(),
        ConfigValue::String("each_part".to_owned()),
    );
    let mut ingestor = ConfigIngestor::new(&registry);
    ingestor
        .ingest_flat(&map)
        .expect("enum key accepts any string at ingestion");
    let outcome = ingestor.finish();
    let resolved = resolve_scope_stack(
        &registry,
        &outcome.scoped,
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect("unknown enum value must resolve and default at consumption");
    assert_eq!(
        resolved.extensions.get("center_of_surface_pattern"),
        Some(&ConfigValue::String("each_part".to_owned()))
    );
}
