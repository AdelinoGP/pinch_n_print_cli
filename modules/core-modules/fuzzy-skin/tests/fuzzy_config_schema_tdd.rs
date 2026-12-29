//! AC-1 and AC-N3 (packet orca-feature-gaps_09): the `fuzzy-skin` manifest
//! declares the three canonical control keys (`fuzzy_skin`,
//! `fuzzy_skin_first_layer`, `fuzzy_skin_mode`), retires the PnP-invented
//! `apply_to_all` boolean, and the retirement is loud rather than silent.

use std::collections::{BTreeMap, HashMap};

use fuzzy_skin::FuzzySkinModule;
use slicer_config::{
    assemble_registry, ConfigIngestor, HostChannels, IngestionWarning, ModuleDeclaration,
};
use slicer_ir::config_schema::{ConfigFieldEntry, ConfigSchema};
use slicer_ir::ConfigValue;
use slicer_sdk::test_prelude::ConfigViewBuilder;
use slicer_sdk::traits::LayerModule;

const MANIFEST_SOURCE: &str = include_str!("../fuzzy-skin.toml");

fn manifest() -> toml::Value {
    toml::from_str(MANIFEST_SOURCE).expect("fuzzy-skin.toml must parse")
}

fn schema_table() -> toml::map::Map<String, toml::Value> {
    manifest()
        .get("config")
        .and_then(|config| config.get("schema"))
        .and_then(toml::Value::as_table)
        .expect("fuzzy-skin.toml must carry [config.schema]")
        .clone()
}

fn string_array(spec: &toml::Value, field: &str, key: &str) -> Vec<String> {
    spec.get(field)
        .and_then(toml::Value::as_array)
        .unwrap_or_else(|| panic!("{key}.{field} must be an array"))
        .iter()
        .map(|value| {
            value
                .as_str()
                .unwrap_or_else(|| panic!("{key}.{field} entries must be strings"))
                .to_string()
        })
        .collect()
}

fn assert_manifest_key(
    schema: &toml::map::Map<String, toml::Value>,
    key: &str,
    expected_type: &str,
    expected_default: toml::Value,
    expected_values: Option<&[&str]>,
    consumer_function: &str,
) {
    let spec = schema
        .get(key)
        .unwrap_or_else(|| panic!("fuzzy-skin.toml must declare [config.schema.{key}]"));
    assert_eq!(
        spec.get("type").and_then(toml::Value::as_str),
        Some(expected_type),
        "{key}.type"
    );
    assert_eq!(
        spec.get("default"),
        Some(&expected_default),
        "{key}.default"
    );
    if let Some(expected) = expected_values {
        let values = string_array(spec, "values", key);
        let expected: Vec<String> = expected.iter().map(|value| (*value).to_string()).collect();
        assert_eq!(
            values, expected,
            "{key}.values must be canonical's ordered enum"
        );
    }
    let display = spec
        .get("display")
        .and_then(toml::Value::as_str)
        .unwrap_or_else(|| panic!("{key} must declare a display name"));
    assert!(
        !display.trim().is_empty(),
        "{key}.display must be non-empty"
    );
    assert_eq!(
        spec.get("group").and_then(toml::Value::as_str),
        Some("Fuzzy Skin"),
        "{key}.group"
    );
    let description = spec
        .get("description")
        .and_then(toml::Value::as_str)
        .unwrap_or_else(|| panic!("{key} must declare a description"));
    assert!(
        description.contains(consumer_function),
        "{key}.description must name its canonical consumer function \
         {consumer_function:?}; got {description:?}"
    );
    let denied = string_array(spec, "denied_scopes", key);
    assert!(
        denied.iter().any(|scope| scope == "extruder")
            && denied.iter().any(|scope| scope == "tool"),
        "{key} is a PrintRegionConfig key and must deny the whole-print-ish \
         extruder and tool scopes; got {denied:?}"
    );
}

#[test]
fn manifest_declares_three_canonical_control_keys_and_removes_apply_to_all() {
    let schema = schema_table();
    assert_manifest_key(
        &schema,
        "fuzzy_skin",
        "enum",
        toml::Value::String("disabled_fuzzy".to_string()),
        Some(&[
            "none",
            "external",
            "hole",
            "all",
            "allwalls",
            "disabled_fuzzy",
        ]),
        "should_fuzzify",
    );
    assert_manifest_key(
        &schema,
        "fuzzy_skin_first_layer",
        "bool",
        toml::Value::Boolean(false),
        None,
        "should_fuzzify",
    );
    assert_manifest_key(
        &schema,
        "fuzzy_skin_mode",
        "enum",
        toml::Value::String("displacement".to_string()),
        Some(&["displacement", "extrusion", "combined"]),
        "fuzzy_extrusion_line",
    );
    assert!(
        !schema.contains_key("apply_to_all"),
        "the PnP-invented apply_to_all key must be removed from the manifest; \
         fuzzy_skin = \"allwalls\" is its canonical equivalent"
    );
    // The two pre-existing live keys stay declared unchanged.
    assert!(schema.contains_key("fuzzy_skin_thickness"));
    assert!(schema.contains_key("fuzzy_skin_point_distance"));
}

fn declared_entries_from_manifest() -> BTreeMap<String, ConfigFieldEntry> {
    let schema = schema_table();
    let mut entries = BTreeMap::new();
    for (key, spec) in schema {
        let table = spec
            .as_table()
            .unwrap_or_else(|| panic!("config.schema.{key} must be a table"));
        let field_type = table
            .get("type")
            .and_then(toml::Value::as_str)
            .unwrap_or_else(|| panic!("config.schema.{key}.type must be a string"))
            .to_string();
        let default = table.get("default").map(|value| match value {
            toml::Value::String(text) => text.clone(),
            other => other.to_string(),
        });
        let values = table
            .get("values")
            .and_then(toml::Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_owned))
                    .collect()
            });
        let denied_scopes = table
            .get("denied_scopes")
            .and_then(toml::Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        entries.insert(
            key,
            ConfigFieldEntry {
                field_type,
                default,
                values,
                denied_scopes,
                ..Default::default()
            },
        );
    }
    entries
}

fn registry_from_manifest() -> slicer_config::ConfigSchemaRegistry {
    let module = ModuleDeclaration {
        module_id: "com.core.fuzzy-skin".to_string(),
        schema: ConfigSchema {
            entries: declared_entries_from_manifest(),
        },
        claim_exclusive_group: None,
    };
    assemble_registry(&[module], &HostChannels::from_live())
        .expect("fuzzy-skin manifest schema must assemble with live host channels")
        .registry
}

/// AC-N3 (chosen path: rejected as unknown-to-the-module): with `apply_to_all`
/// removed from the manifest, the registry does not declare it, so ingesting a
/// config that still supplies it emits an `UnrecognizedKey` diagnostic naming
/// the retired key and drops it instead of silently accepting it.
#[test]
fn retired_apply_to_all_is_rejected_as_unrecognized_key_with_diagnostic() {
    let registry = registry_from_manifest();
    assert!(
        registry.entry("apply_to_all").is_none(),
        "apply_to_all must not be registry-declared"
    );
    assert!(
        registry.entry("fuzzy_skin").is_some(),
        "fuzzy_skin must be registry-declared"
    );

    let source = HashMap::from([
        ("apply_to_all".to_string(), ConfigValue::Bool(true)),
        (
            "fuzzy_skin".to_string(),
            ConfigValue::String("external".to_string()),
        ),
    ]);
    let mut ingestor = ConfigIngestor::tolerant(&registry);
    ingestor
        .ingest_flat(&source)
        .expect("tolerant ingestion must retain warnings rather than abort");
    let outcome = ingestor.finish();

    let warning = outcome
        .warnings
        .iter()
        .find(|warning| meets_retired_key(warning))
        .unwrap_or_else(|| {
            panic!(
                "config supplying retired apply_to_all must surface an \
                 UnrecognizedKey diagnostic; got warnings: {:?}",
                outcome.warnings
            )
        });
    match warning {
        IngestionWarning::UnrecognizedKey { wire_key, key, .. } => {
            assert_eq!(wire_key, "apply_to_all");
            assert_eq!(key, "apply_to_all");
        }
        other => panic!("expected UnrecognizedKey for apply_to_all, got {other:?}"),
    }
    let retained_apply_to_all = outcome
        .scoped
        .global()
        .is_some_and(|delta| delta.values.contains_key("apply_to_all"));
    assert!(
        !retained_apply_to_all,
        "the retired apply_to_all key must be dropped, not retained into a delta"
    );
    assert_eq!(
        outcome
            .scoped
            .global()
            .and_then(|delta| delta.values.get("fuzzy_skin")),
        Some(&ConfigValue::String("external".to_string())),
        "the declared fuzzy_skin value in the same config must still ingest"
    );
}

fn meets_retired_key(warning: &IngestionWarning) -> bool {
    matches!(
        warning,
        IngestionWarning::UnrecognizedKey { wire_key, .. } if wire_key == "apply_to_all"
    )
}

/// AC-N3 (defensive module boundary): even a ConfigView built manually with
/// the retired key is rejected loudly by `from_config` rather than silently
/// ignoring it; and an old-only config lacking the declared keys fails its
/// required read instead of silently disabling fuzzing.
#[test]
fn from_config_rejects_retired_apply_to_all_and_old_only_shape() {
    let with_retired_key = ConfigViewBuilder::new()
        .float("fuzzy_skin_thickness", 0.2)
        .float("fuzzy_skin_point_distance", 0.3)
        .string("fuzzy_skin", "allwalls")
        .bool("fuzzy_skin_first_layer", true)
        .string("fuzzy_skin_mode", "displacement")
        .bool("apply_to_all", true)
        .build();
    let error = match FuzzySkinModule::from_config(&with_retired_key) {
        Ok(_) => panic!("a config view carrying apply_to_all must be rejected loudly"),
        Err(error) => error,
    };
    assert!(
        error.fatal,
        "the retired-key rejection must be fatal: {error:?}"
    );
    assert!(
        error.message.contains("apply_to_all") && error.message.contains("allwalls"),
        "the error must name apply_to_all and its allwalls replacement; got {:?}",
        error.message
    );

    let old_only = ConfigViewBuilder::new()
        .float("fuzzy_skin_thickness", 0.2)
        .float("fuzzy_skin_point_distance", 0.3)
        .bool("apply_to_all", true)
        .build();
    let error = match FuzzySkinModule::from_config(&old_only) {
        Ok(_) => panic!("an old-only config missing the canonical keys must be rejected"),
        Err(error) => error,
    };
    assert!(
        error.message.contains("apply_to_all") || error.message.contains("fuzzy_skin"),
        "the rejection must name the retired or missing key; got {:?}",
        error.message
    );

    // Sanity: the declared canonical config binds cleanly.
    let valid = ConfigViewBuilder::new()
        .float("fuzzy_skin_thickness", 0.2)
        .float("fuzzy_skin_point_distance", 0.3)
        .string("fuzzy_skin", "disabled_fuzzy")
        .bool("fuzzy_skin_first_layer", false)
        .string("fuzzy_skin_mode", "displacement")
        .build();
    FuzzySkinModule::from_config(&valid).expect("canonical config must bind");
}
