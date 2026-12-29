//! Packet 52 config tests: canonical interlocking keys are declared without
//! invented validation bounds (ticket 113), and the real core-module manifests
//! reconcile cleanly for the interlocking keys and co-declared wall-width
//! readers.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use slicer_config::{
    assemble_registry, resolve_scope_stack, ExpansionContext, HostChannels, ModuleDeclaration,
    RegistryWarning, ResolutionTarget, ScopeDelta, ScopedConfig,
};
use slicer_ir::config_schema::{ConfigFieldEntry, ConfigSchema, VectorScope};
use slicer_ir::{ConfigValue, VectorScope as IrVectorScope};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn core_module_manifest_paths() -> Vec<PathBuf> {
    let root = workspace_root().join("modules/core-modules");
    let mut paths: Vec<PathBuf> = fs::read_dir(&root)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", root.display()))
        .map(|entry| entry.expect("module dir entry").path())
        .filter(|path| path.is_dir())
        .map(|dir| {
            let stem = dir
                .file_name()
                .and_then(|name| name.to_str())
                .expect("UTF-8 module directory name");
            dir.join(format!("{stem}.toml"))
        })
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "core-module manifest scan found nothing");
    paths
}

fn parse_field_type(value: &toml::Value, key: &str, path: &Path) -> String {
    if let Some(text) = value.as_str() {
        return text.to_owned();
    }
    value
        .as_table()
        .and_then(|table| table.get("type"))
        .and_then(toml::Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| panic!("{}: {key} has no string type", path.display()))
}

fn default_string(value: &toml::Value) -> String {
    match value {
        toml::Value::String(text) => text.clone(),
        toml::Value::Integer(number) => number.to_string(),
        toml::Value::Float(number) => number.to_string(),
        toml::Value::Boolean(flag) => flag.to_string(),
        other => panic!("unsupported manifest default shape: {other:?}"),
    }
}

fn parse_field(value: &toml::Value, key: &str, path: &Path) -> ConfigFieldEntry {
    let mut entry = ConfigFieldEntry {
        field_type: parse_field_type(value, key, path),
        ..ConfigFieldEntry::default()
    };
    let Some(table) = value.as_table() else {
        return entry;
    };
    entry.default = table.get("default").map(default_string);
    entry.base_key = table
        .get("base_key")
        .and_then(toml::Value::as_str)
        .map(str::to_owned);
    entry.min = table
        .get("min")
        .and_then(toml::Value::as_float)
        .or_else(|| {
            table
                .get("min")
                .and_then(toml::Value::as_integer)
                .map(|value| value as f64)
        });
    entry.max = table
        .get("max")
        .and_then(toml::Value::as_float)
        .or_else(|| {
            table
                .get("max")
                .and_then(toml::Value::as_integer)
                .map(|value| value as f64)
        });
    entry.values = table.get("values").map(|values| {
        values
            .as_array()
            .expect("values array")
            .iter()
            .map(|item| item.as_str().expect("string enum value").to_owned())
            .collect()
    });
    entry.denied_scopes = table
        .get("denied_scopes")
        .and_then(toml::Value::as_array)
        .map(|values| {
            values
                .iter()
                .map(|item| item.as_str().expect("string denied scope").to_owned())
                .collect()
        })
        .unwrap_or_default();
    entry.selector = table
        .get("selector")
        .and_then(toml::Value::as_bool)
        .unwrap_or(false);
    entry.vector_scope = match table.get("vector_scope").and_then(toml::Value::as_str) {
        Some("extruder") => VectorScope::Extruder,
        Some("tool") => VectorScope::Tool,
        _ => VectorScope::None,
    };
    entry.omit_from_config_block = matches!(
        table.get("config_block").and_then(toml::Value::as_bool),
        Some(false)
    );
    entry
}

fn manifest_declarations() -> Vec<ModuleDeclaration> {
    core_module_manifest_paths()
        .into_iter()
        .map(|path| {
            let text = fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
            let document: toml::Value =
                toml::from_str(&text).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            let module_id = document["module"]["id"]
                .as_str()
                .unwrap_or_else(|| panic!("{}: missing module.id", path.display()))
                .to_owned();
            let schema_table = document
                .get("config")
                .and_then(|config| config.get("schema"))
                .and_then(toml::Value::as_table)
                .cloned()
                .unwrap_or_default();
            let entries: BTreeMap<String, ConfigFieldEntry> = schema_table
                .iter()
                .map(|(key, value)| (key.clone(), parse_field(value, key, &path)))
                .collect();
            ModuleDeclaration {
                module_id,
                schema: ConfigSchema { entries },
                claim_exclusive_group: None,
            }
        })
        .collect()
}

fn scoped(
    deltas: impl IntoIterator<Item = (slicer_config::ConfigScope, ScopeDelta)>,
) -> ScopedConfig {
    ScopedConfig {
        deltas: deltas.into_iter().collect(),
        ..ScopedConfig::default()
    }
}

fn delta(entries: impl IntoIterator<Item = (&'static str, ConfigValue)>) -> ScopeDelta {
    ScopeDelta {
        values: entries
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    }
}

#[test]
fn interlocking_manifest_declares_canonical_defaults_and_degenerate_values_resolve() {
    let path =
        workspace_root().join("modules/core-modules/interlocking-beams/interlocking-beams.toml");
    let text = fs::read_to_string(&path).expect("read interlocking-beams.toml");
    let document: toml::Value = toml::from_str(&text).expect("parse manifest");
    let schema = &document["config"]["schema"];
    assert_eq!(
        schema["interlocking_beam_width"]["default"].as_float(),
        Some(0.8)
    );
    assert_eq!(
        schema["interlocking_beam_layer_count"]["default"].as_integer(),
        Some(2)
    );
    assert_eq!(
        schema["interlocking_depth"]["default"].as_integer(),
        Some(2)
    );
    assert_eq!(
        schema["interlocking_orientation"]["default"].as_float(),
        Some(22.5)
    );
    assert_eq!(
        schema["interlocking_boundary_avoidance"]["default"].as_integer(),
        Some(2)
    );
    assert!(
        schema["interlocking_beam"].get("default").is_none(),
        "host-owned interlocking_beam must not supply a module default"
    );
    assert!(schema["line_width"].get("default").is_none());
    assert!(schema["nozzle_diameter"].get("default").is_none());
    assert_eq!(
        schema["nozzle_diameter"]["vector_scope"].as_str(),
        Some("extruder")
    );
    assert_eq!(
        schema["outer_wall_line_width"]["base_key"].as_str(),
        Some("nozzle_diameter")
    );
    for key in [
        "interlocking_beam_width",
        "interlocking_beam_layer_count",
        "interlocking_depth",
        "interlocking_orientation",
        "interlocking_boundary_avoidance",
    ] {
        assert!(
            schema[key].get("min").is_none() && schema[key].get("max").is_none(),
            "{key} must accept out-of-range values without invented bounds"
        );
    }

    let declarations = manifest_declarations();
    assert!(declarations.len() > 1);
    let outcome = assemble_registry(&declarations, &HostChannels::from_live())
        .expect("real manifests must assemble");
    let registry = outcome.registry;

    let resolved = resolve_scope_stack(
        &registry,
        &scoped([(
            slicer_config::ConfigScope::Global,
            delta([
                ("interlocking_beam", ConfigValue::Bool(true)),
                ("interlocking_beam_width", ConfigValue::Float(-1.0)),
                ("interlocking_beam_layer_count", ConfigValue::Int(-3)),
                ("interlocking_orientation", ConfigValue::Float(720.0)),
                ("interlocking_boundary_avoidance", ConfigValue::Int(-1)),
            ]),
        )]),
        &ResolutionTarget::default(),
        &ExpansionContext {
            nozzle_diameter_mm: 0.4,
            ..ExpansionContext::default()
        },
    )
    .expect("degenerate interlocking values must resolve without validation errors");

    assert!(resolved.interlocking_beam);
    assert_eq!(
        resolved.extensions.get("interlocking_beam_width"),
        Some(&ConfigValue::Float(-1.0))
    );
    assert_eq!(
        resolved.extensions.get("interlocking_beam_layer_count"),
        Some(&ConfigValue::Int(-3))
    );
    assert_eq!(
        resolved.extensions.get("interlocking_orientation"),
        Some(&ConfigValue::Float(720.0))
    );
    assert_eq!(
        resolved.extensions.get("interlocking_boundary_avoidance"),
        Some(&ConfigValue::Int(-1))
    );
}

#[test]
fn core_manifests_reconcile_without_warnings_for_interlocking_and_wall_width_keys() {
    let declarations = manifest_declarations();
    assert!(declarations.len() > 1, "manifest scan must be non-vacuous");
    assert!(
        declarations
            .iter()
            .any(|declaration| declaration.module_id == "com.core.interlocking-beams"),
        "scanned manifests must include com.core.interlocking-beams"
    );
    let outcome = assemble_registry(&declarations, &HostChannels::from_live())
        .expect("all core-module manifests must reconcile");
    let baseline_declarations: Vec<ModuleDeclaration> = declarations
        .iter()
        .filter(|declaration| declaration.module_id != "com.core.interlocking-beams")
        .cloned()
        .collect();
    assert!(
        baseline_declarations.len() + 1 == declarations.len(),
        "baseline comparison must drop exactly the interlocking-beams declaration"
    );
    let baseline = assemble_registry(&baseline_declarations, &HostChannels::from_live())
        .expect("baseline manifests must reconcile");
    let watched = [
        "interlocking_beam",
        "interlocking_beam_width",
        "interlocking_beam_layer_count",
        "interlocking_depth",
        "interlocking_orientation",
        "interlocking_boundary_avoidance",
        "line_width",
        "nozzle_diameter",
        "outer_wall_line_width",
    ];
    let interlocking_only = [
        "interlocking_beam",
        "interlocking_beam_width",
        "interlocking_beam_layer_count",
        "interlocking_depth",
        "interlocking_orientation",
        "interlocking_boundary_avoidance",
    ];
    fn warning_key(warning: &RegistryWarning) -> Option<&str> {
        match warning {
            RegistryWarning::ModuleDefaultForHostKey { key, .. } => Some(key.as_str()),
            RegistryWarning::BoundsIntersection { key, .. } => Some(key.as_str()),
            _ => None,
        }
    }
    for key in watched {
        assert!(
            outcome.registry.entry(key).is_some(),
            "registry must contain {key}"
        );
        let with: Vec<&RegistryWarning> = outcome
            .warnings
            .iter()
            .filter(|warning| warning_key(warning) == Some(key))
            .collect();
        let without: Vec<&RegistryWarning> = baseline
            .warnings
            .iter()
            .filter(|warning| warning_key(warning) == Some(key))
            .collect();
        assert_eq!(
            with.len(),
            without.len(),
            "adding interlocking-beams must not add warnings for {key}: with {with:?} vs without {without:?}"
        );
        for warning in &with {
            match warning {
                RegistryWarning::ModuleDefaultForHostKey {
                    module_id: module, ..
                } => assert_ne!(
                    module, "com.core.interlocking-beams",
                    "interlocking-beams must not declare a default for host key {key}"
                ),
                RegistryWarning::BoundsIntersection {
                    effective_min,
                    effective_max,
                    ..
                } => {
                    let Some(RegistryWarning::BoundsIntersection {
                        effective_min: baseline_min,
                        effective_max: baseline_max,
                        ..
                    }) = without.iter().find(|warning| {
                        matches!(warning, RegistryWarning::BoundsIntersection { .. })
                    })
                    else {
                        panic!("{key}: unexpected BoundsIntersection added by interlocking-beams");
                    };
                    assert_eq!(
                        (effective_min, effective_max),
                        (baseline_min, baseline_max),
                        "{key}: interlocking-beams must not change the reconciled bounds"
                    );
                }
                _ => {}
            }
        }
        if interlocking_only.contains(&key) {
            assert!(
                with.is_empty(),
                "{key} must emit zero ModuleDefaultForHostKey/BoundsIntersection warnings, got {with:?}"
            );
        }
    }
    let beam = outcome
        .registry
        .entry("interlocking_beam")
        .expect("interlocking_beam registry entry");
    assert!(beam.omit_from_config_block);
    assert_eq!(beam.field_type, "bool");
    assert_eq!(beam.default.as_deref(), Some("false"));

    let nozzle = outcome
        .registry
        .entry("nozzle_diameter")
        .expect("nozzle_diameter registry entry");
    assert_eq!(nozzle.vector_scope, IrVectorScope::Extruder);
    assert_eq!(
        nozzle.denied_scopes,
        vec!["object", "layer_range", "modifier", "paint_semantic"]
    );

    let outer = outcome
        .registry
        .entry("outer_wall_line_width")
        .expect("outer_wall_line_width registry entry");
    assert_eq!(outer.base_key.as_deref(), Some("nozzle_diameter"));
    assert_eq!(outer.default.as_deref(), Some("0"));
}
