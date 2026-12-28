//! Behavior-first tests for registry-typed, scope-aware config ingestion.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use slicer_config::{
    assemble_registry, resolve_scope_stack, ConfigIngestionError, ConfigIngestor,
    ConfigSchemaRegistry, ConfigScope, ExpansionContext, HostChannels, IngestionWarning,
    ModuleDeclaration, ResolutionError, ResolutionTarget,
};
use slicer_ir::config_schema::{ConfigFieldEntry, ConfigSchema};
use slicer_ir::resolved_config::{ResolvedConfig, HOST_RUNTIME_KEYS};
use slicer_ir::ConfigValue;

struct ParsedManifest {
    module_id: String,
    field_types: BTreeMap<String, String>,
    field_values: BTreeMap<String, Vec<String>>,
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn manifest_paths() -> Vec<PathBuf> {
    let modules_dir = workspace_root().join("modules/core-modules");
    let mut paths = fs::read_dir(&modules_dir)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", modules_dir.display()))
        .map(|entry| {
            entry
                .unwrap_or_else(|error| panic!("cannot read module directory entry: {error}"))
                .path()
        })
        .filter(|path| path.is_dir())
        .map(|module_dir| {
            let stem = module_dir
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_else(|| panic!("module directory is not valid UTF-8: {module_dir:?}"));
            let manifest = module_dir.join(format!("{stem}.toml"));
            assert!(
                manifest.is_file(),
                "module directory {module_dir:?} has no same-stem manifest"
            );
            manifest
        })
        .collect::<Vec<_>>();
    paths.sort();
    assert!(
        !paths.is_empty(),
        "real core-module manifest census found no same-stem manifests"
    );
    paths
}

fn read_manifest(path: &Path) -> toml::Value {
    let text = fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("cannot read manifest {}: {error}", path.display()));
    toml::from_str(&text)
        .unwrap_or_else(|error| panic!("cannot parse manifest {}: {error}", path.display()))
}

fn manifest_module_id<'a>(document: &'a toml::Value, path: &Path) -> &'a str {
    document
        .get("module")
        .and_then(toml::Value::as_table)
        .and_then(|module| module.get("id"))
        .and_then(toml::Value::as_str)
        .unwrap_or_else(|| panic!("manifest {} has no string module.id", path.display()))
}

fn manifest_schema<'a>(
    document: &'a toml::Value,
    path: &Path,
) -> &'a toml::map::Map<String, toml::Value> {
    document
        .get("config")
        .and_then(toml::Value::as_table)
        .and_then(|config| config.get("schema"))
        .and_then(toml::Value::as_table)
        .unwrap_or_else(|| panic!("manifest {} has no [config.schema] table", path.display()))
}

fn manifest_field_type(value: &toml::Value, key: &str, path: &Path) -> String {
    if let Some(field_type) = value.as_str() {
        return field_type.to_owned();
    }

    value
        .as_table()
        .and_then(|field| field.get("type"))
        .and_then(toml::Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| {
            panic!(
                "manifest {} has no string type for config.schema.{key}",
                path.display()
            )
        })
}

fn parse_real_manifests() -> Vec<ParsedManifest> {
    manifest_paths()
        .into_iter()
        .map(|path| {
            let document = read_manifest(&path);
            let module_id = manifest_module_id(&document, &path).to_owned();
            let field_types = manifest_schema(&document, &path)
                .iter()
                .map(|(key, value)| (key.clone(), manifest_field_type(value, key, &path)))
                .collect();
            let field_values = manifest_schema(&document, &path)
                .iter()
                .filter_map(|(key, value)| {
                    let values = value
                        .as_table()
                        .and_then(|table| table.get("values"))
                        .and_then(toml::Value::as_array)?;
                    Some((
                        key.clone(),
                        values
                            .iter()
                            .filter_map(|item| item.as_str().map(str::to_owned))
                            .collect(),
                    ))
                })
                .collect();
            ParsedManifest {
                module_id,
                field_types,
                field_values,
            }
        })
        .collect()
}

fn host_field_types() -> BTreeMap<String, String> {
    let mut field_types = BTreeMap::new();
    for row in ResolvedConfig::host_config_keys() {
        field_types
            .entry(row.key.to_owned())
            .or_insert_with(|| row.field_type.to_owned());
    }
    for &(key, _) in slicer_ir::feedrate::SPEED_KEYS {
        let field_type = if key == "internal_bridge_speed"
            || matches!(
                key,
                "overhang_1_4_speed"
                    | "overhang_2_4_speed"
                    | "overhang_3_4_speed"
                    | "overhang_4_4_speed"
            ) {
            "float_or_percent"
        } else {
            "float"
        };
        field_types
            .entry(key.to_owned())
            .or_insert_with(|| field_type.to_owned());
    }
    for row in HOST_RUNTIME_KEYS {
        // The reconciled declaration type is the wire-type override when one
        // is set (`"enum"` over a `"string"` row, e.g. `curr_bed_type`),
        // matching `runtime_declaration` in `slicer-config`.
        let field_type = row.meta.wire_type.unwrap_or(row.field_type);
        field_types
            .entry(row.key.to_owned())
            .or_insert_with(|| field_type.to_owned());
    }
    field_types
}

fn real_registry() -> slicer_config::ConfigSchemaRegistry {
    let manifests = parse_real_manifests();
    let mut host_types = host_field_types();
    for manifest in &manifests {
        for (key, field_type) in &manifest.field_types {
            host_types
                .entry(key.clone())
                .or_insert_with(|| field_type.clone());
        }
    }

    let mut modules = manifests
        .into_iter()
        .map(|manifest| ModuleDeclaration {
            module_id: manifest.module_id,
            schema: ConfigSchema {
                entries: manifest
                    .field_types
                    .into_iter()
                    .map(|(key, field_type)| {
                        let field_type = host_types.get(&key).cloned().unwrap_or(field_type);
                        let values = manifest.field_values.get(&key).cloned();
                        (
                            key,
                            ConfigFieldEntry {
                                field_type,
                                values,
                                ..Default::default()
                            },
                        )
                    })
                    .collect(),
            },
            claim_exclusive_group: None,
        })
        .collect::<Vec<_>>();

    // The flat-wire scope fixture (`flat_wire_keys_decode_once_into_typed_scopes`)
    // authors Object/Modifier/PaintSemantic wire keys whose sub-keys
    // (`wall_loops`, `fuzzy_skin_point_dist`) no real core-module manifest
    // declares. Register them on a synthetic fixture module so warn-then-drop
    // ingestion retains them and the scoped deltas materialize; the test's
    // assertions are scope-shape assertions, not output blessings.
    modules.push(ModuleDeclaration {
        module_id: "scope-fixture".to_owned(),
        schema: ConfigSchema {
            entries: BTreeMap::from([
                (
                    "wall_loops".to_owned(),
                    ConfigFieldEntry {
                        field_type: "int".to_owned(),
                        ..Default::default()
                    },
                ),
                (
                    "fuzzy_skin_point_dist".to_owned(),
                    ConfigFieldEntry {
                        field_type: "float".to_owned(),
                        ..Default::default()
                    },
                ),
            ]),
        },
        claim_exclusive_group: None,
    });

    assemble_registry(&modules, &HostChannels::from_live())
        .unwrap_or_else(|error| panic!("real manifest registry failed to assemble: {error:?}"))
        .registry
}

/// Return every key the real registry declares with `field_type`.
///
/// The new non-finite guards below must exercise keys the assembled registry
/// really declares, so the declared keys are read from the registry itself
/// rather than hard-coded here.
fn declared_keys_with_type(registry: &ConfigSchemaRegistry, field_type: &str) -> Vec<String> {
    let mut keys = registry
        .keys()
        .filter(|key| {
            registry
                .entry(key)
                .is_some_and(|entry| entry.field_type == field_type)
        })
        .map(str::to_owned)
        .collect::<Vec<_>>();
    keys.sort();
    assert!(
        !keys.is_empty(),
        "real registry declares no {field_type} key; the non-finite guard cannot be exercised"
    );
    keys
}

#[test]
fn flat_wire_keys_decode_once_into_typed_scopes() {
    let registry = real_registry();
    let flat = HashMap::from([
        (
            "layer_height".to_owned(),
            ConfigValue::String("0.2".to_owned()),
        ),
        (
            "object_height:obj-a".to_owned(),
            ConfigValue::String("0.3".to_owned()),
        ),
        (
            "object_config:obj-a:wall_loops".to_owned(),
            ConfigValue::String("3".to_owned()),
        ),
        (
            "paint_config:fuzzy_skin:fuzzy_skin_point_dist".to_owned(),
            ConfigValue::String("0.1".to_owned()),
        ),
        (
            "tool_config:1:retract_length".to_owned(),
            ConfigValue::String("2.0".to_owned()),
        ),
    ]);
    let modifier = HashMap::from([("wall_loops".to_owned(), ConfigValue::String("4".to_owned()))]);

    let mut ingestor = ConfigIngestor::new(&registry);
    ingestor
        .ingest_flat(&flat)
        .expect("flat wire keys should ingest");
    ingestor
        .ingest_delta(
            ConfigScope::Modifier {
                object_id: "obj-a".to_owned(),
                modifier_id: "mod-a".to_owned(),
            },
            &modifier,
        )
        .expect("modifier delta should ingest");
    let outcome = ingestor.finish();

    let scopes = outcome
        .scoped
        .deltas
        .keys()
        .cloned()
        .collect::<BTreeSet<_>>();
    assert_eq!(
        scopes,
        BTreeSet::from([
            ConfigScope::Global,
            ConfigScope::Object("obj-a".to_owned()),
            ConfigScope::Modifier {
                object_id: "obj-a".to_owned(),
                modifier_id: "mod-a".to_owned(),
            },
            ConfigScope::PaintSemantic("fuzzy_skin".to_owned()),
            ConfigScope::Tool(1),
        ])
    );

    for delta in outcome.scoped.deltas.values() {
        assert!(delta.values.keys().all(|key| {
            !key.starts_with("object_config:")
                && !key.starts_with("paint_config:")
                && !key.starts_with("tool_config:")
        }));
    }
    assert_eq!(
        outcome
            .scoped
            .global()
            .and_then(|delta| delta.values.get("object_height:obj-a")),
        Some(&ConfigValue::Float(0.3))
    );
}

#[test]
fn registry_types_the_five_authored_value_oracle_divergences() {
    let registry = real_registry();
    let authored = HashMap::from([
        (
            "skirt_loops".to_owned(),
            ConfigValue::String("1".to_owned()),
        ),
        ("brim_width".to_owned(), ConfigValue::String("0".to_owned())),
        (
            "filter_out_gap_fill".to_owned(),
            ConfigValue::String("0".to_owned()),
        ),
        (
            "tree_support_wall_count".to_owned(),
            ConfigValue::String("0".to_owned()),
        ),
        (
            "support_interface_bottom_layers".to_owned(),
            ConfigValue::String("0".to_owned()),
        ),
    ]);

    let mut ingestor = ConfigIngestor::new(&registry);
    ingestor
        .ingest_flat(&authored)
        .expect("real registry declarations should type authored strings");
    let outcome = ingestor.finish();
    let values = &outcome.scoped.global().expect("global delta").values;

    assert_eq!(values.get("skirt_loops"), Some(&ConfigValue::Int(1)));
    assert_eq!(values.get("brim_width"), Some(&ConfigValue::Float(0.0)));
    assert_eq!(
        values.get("filter_out_gap_fill"),
        Some(&ConfigValue::Float(0.0))
    );
    assert_eq!(
        values.get("tree_support_wall_count"),
        Some(&ConfigValue::Int(0))
    );
    assert_eq!(
        values.get("support_interface_bottom_layers"),
        Some(&ConfigValue::Int(0))
    );
    assert!(!values
        .values()
        .any(|value| matches!(value, ConfigValue::Bool(_))));
}

#[test]
fn unknown_key_warns_with_near_miss_and_is_dropped() {
    let registry = real_registry();
    let authored = HashMap::from([(
        "skrit_loops".to_owned(),
        ConfigValue::String("1".to_owned()),
    )]);

    let mut ingestor = ConfigIngestor::new(&registry);
    ingestor
        .ingest_flat(&authored)
        .expect("unknown keys remain ingestible");
    let outcome = ingestor.finish();

    // Warn-then-drop: the near-miss key appears in no scope delta.
    for (scope, delta) in outcome.scoped.iter() {
        assert!(
            !delta.values.contains_key("skrit_loops"),
            "scope {scope:?} must not carry the dropped key"
        );
    }
    assert_eq!(
        outcome.warnings,
        vec![IngestionWarning::UnrecognizedKey {
            wire_key: "skrit_loops".to_owned(),
            key: "skrit_loops".to_owned(),
            suggestion: Some("skirt_loops".to_owned()),
        }]
    );
}

#[test]
fn malformed_scope_key_is_rejected() {
    let registry = real_registry();
    let authored = HashMap::from([(
        "object_config:obj-a".to_owned(),
        ConfigValue::String("1".to_owned()),
    )]);
    let mut ingestor = ConfigIngestor::new(&registry);

    let error = ingestor
        .ingest_flat(&authored)
        .expect_err("missing canonical sub-key must be rejected");
    assert!(matches!(
        error,
        ConfigIngestionError::MalformedScopeKey { wire_key, .. }
            if wire_key == "object_config:obj-a"
    ));
}

#[test]
fn declared_value_type_mismatch_is_rejected() {
    let registry = real_registry();
    let authored = HashMap::from([(
        "skirt_loops".to_owned(),
        ConfigValue::String("one".to_owned()),
    )]);
    let mut ingestor = ConfigIngestor::new(&registry);

    let error = ingestor
        .ingest_flat(&authored)
        .expect_err("non-numeric integer sidecar must be rejected");
    assert!(matches!(
        error,
        ConfigIngestionError::TypeMismatch {
            key,
            expected,
            authored,
        } if key == "skirt_loops" && expected == "int" && authored == "one"
    ));
}

#[test]
fn non_finite_native_float_for_declared_float_is_rejected() {
    let registry = real_registry();
    let key = declared_keys_with_type(&registry, "float")
        .into_iter()
        .next()
        .expect("registry declares at least one float key");
    let authored = HashMap::from([(key.clone(), ConfigValue::Float(f64::NAN))]);
    let mut ingestor = ConfigIngestor::new(&registry);

    let error = ingestor
        .ingest_flat(&authored)
        .expect_err("a non-finite native float must be rejected for a declared float key");
    assert!(matches!(
        error,
        ConfigIngestionError::TypeMismatch {
            key: reported_key,
            expected,
            ..
        } if reported_key == key && expected == "float"
    ));
}

#[test]
fn non_finite_native_float_element_for_declared_float_list_is_rejected() {
    let registry = real_registry();
    let key = declared_keys_with_type(&registry, "float-list")
        .into_iter()
        .next()
        .expect("registry declares at least one float-list key");
    let authored = HashMap::from([(
        key.clone(),
        ConfigValue::List(vec![
            ConfigValue::Float(1.0),
            ConfigValue::Float(f64::INFINITY),
        ]),
    )]);
    let mut ingestor = ConfigIngestor::new(&registry);

    let error = ingestor
        .ingest_flat(&authored)
        .expect_err("a non-finite native float element must reject the whole list");
    assert!(matches!(
        error,
        ConfigIngestionError::TypeMismatch {
            key: reported_key,
            expected,
            ..
        } if reported_key == key && expected == "float-list"
    ));
}

#[test]
fn declared_percent_accepts_canonical_bare_magnitude_string() {
    // Canonical `coPercent` wire (`ConfigOptionPercent::deserialize`,
    // `Config.hpp`): the trailing `%` is optional, so a bare numeric string is
    // the same percent magnitude as the suffixed form. Orca's
    // `project_settings.config` writes percent keys bare (`fan_max_speed:
    // "100"`); before wayfinder ticket 184 this was rejected as
    // `expected Percent value, got String`, aborting every real 3MF.
    let registry = real_registry();
    let key = declared_keys_with_type(&registry, "percent")
        .into_iter()
        .next()
        .expect("registry declares at least one percent key");
    let authored = HashMap::from([(key.clone(), ConfigValue::String("100".to_owned()))]);
    let mut ingestor = ConfigIngestor::new(&registry);

    ingestor
        .ingest_flat(&authored)
        .expect("a bare numeric string is canonical percent wire");
    let outcome = ingestor.finish();

    assert_eq!(
        outcome
            .scoped
            .global()
            .and_then(|delta| delta.values.get(&key)),
        Some(&ConfigValue::Percent(100.0))
    );
    assert!(
        outcome.warnings.is_empty(),
        "a clean canonical coercion must not warn, got {:?}",
        outcome.warnings
    );
}

#[test]
fn tolerant_percent_vector_coerces_first_element_and_warns() {
    // The exact 3MF metadata shape ticket 184 measured: a scalar `percent`
    // declaration (part-cooling's `fan_max_speed`) receiving Orca's
    // per-filament `coFloats` vector of bare numeric strings.
    let registry = real_registry();
    let key = declared_keys_with_type(&registry, "percent")
        .into_iter()
        .next()
        .expect("registry declares at least one percent key");
    let authored_value = ConfigValue::List(vec![
        ConfigValue::String("100".to_owned()),
        ConfigValue::String("100".to_owned()),
    ]);
    let authored = HashMap::from([(key.clone(), authored_value)]);
    let mut ingestor = ConfigIngestor::tolerant(&registry);

    ingestor
        .ingest_flat(&authored)
        .expect("tolerant ingestion must type a canonical percent vector's first element");
    let outcome = ingestor.finish();

    assert_eq!(
        outcome
            .scoped
            .global()
            .and_then(|delta| delta.values.get(&key)),
        Some(&ConfigValue::Percent(100.0)),
        "first-element resolution must yield a typed percent, not the raw vector"
    );
    assert!(
        matches!(
            outcome.warnings.as_slice(),
            [IngestionWarning::UntypedValue { key: warned, .. }] if warned == &key
        ),
        "the per-filament envelope stays observable as one warning, got {:?}",
        outcome.warnings
    );
}

#[test]
fn nullable_nil_vector_is_unset_and_dropped() {
    // Canonical `ConfigOptionFloatsTempl<NULLABLE>::deserialize` / `is_nil`
    // (`Config.hpp`): `nil` items deserialize to NaN and an all-nil vector is
    // an unset option, not a value. Orca writes it for unset per-filament
    // overrides (`filament_ironing_speed: ["nil", ...]`); the key must fall
    // back to the registry default instead of reaching a reader as a vector
    // (wayfinder ticket 184).
    let registry = real_registry();
    let key = declared_keys_with_type(&registry, "float")
        .into_iter()
        .next()
        .expect("registry declares at least one float key");
    let authored = HashMap::from([(
        key.clone(),
        ConfigValue::List(vec![
            ConfigValue::String("nil".to_owned()),
            ConfigValue::String("nil".to_owned()),
        ]),
    )]);
    let mut ingestor = ConfigIngestor::tolerant(&registry);

    ingestor
        .ingest_flat(&authored)
        .expect("an all-nil nullable vector is an unset option, not a mismatch");
    let outcome = ingestor.finish();

    assert!(
        outcome
            .scoped
            .global()
            .is_none_or(|delta| !delta.values.contains_key(&key)),
        "an unset nil option must not enter the delta"
    );
    assert!(
        outcome.warnings.is_empty(),
        "canonical nil is a clean unset, not a warning, got {:?}",
        outcome.warnings
    );
}

#[test]
fn declared_float_or_percent_accepts_percent_variant() {
    let registry = real_registry();
    let key = declared_keys_with_type(&registry, "float_or_percent")
        .into_iter()
        .next()
        .expect("registry declares at least one float_or_percent key");
    let authored = HashMap::from([(key.clone(), ConfigValue::Percent(75.0))]);
    let mut ingestor = ConfigIngestor::new(&registry);

    ingestor
        .ingest_flat(&authored)
        .expect("a percent is representable by a float_or_percent declaration");
    let outcome = ingestor.finish();

    assert_eq!(
        outcome
            .scoped
            .global()
            .and_then(|delta| delta.values.get(&key)),
        Some(&ConfigValue::FloatOrPercent {
            value: 75.0,
            is_percent: true,
        })
    );
}

#[test]
fn declared_percent_accepts_percent_authored_float_or_percent_variant() {
    let registry = real_registry();
    let key = declared_keys_with_type(&registry, "percent")
        .into_iter()
        .next()
        .expect("registry declares at least one percent key");
    let authored = HashMap::from([(
        key.clone(),
        ConfigValue::FloatOrPercent {
            value: 75.0,
            is_percent: true,
        },
    )]);
    let mut ingestor = ConfigIngestor::new(&registry);

    ingestor
        .ingest_flat(&authored)
        .expect("a percent-authored float_or_percent is representable by a percent declaration");
    let outcome = ingestor.finish();

    assert_eq!(
        outcome
            .scoped
            .global()
            .and_then(|delta| delta.values.get(&key)),
        Some(&ConfigValue::Percent(75.0))
    );
}

#[test]
fn declared_float_accepts_canonical_percent_spelling_string() {
    // Canonical scalar wire (canonical `ConfigOptionFloat::deserialize`): a
    // numeric string parses with its optional trailing `%` ignored, yielding
    // the percent magnitude — the same spelling `ConfigView::get_float`'s
    // string branch accepts at the readers. Regression: a modifier delta
    // authored `sparse_sparse_infill_density = "40%"` (a real OrcaSlicer export's
    // percent wire) was rejected as `expected float, authored "40%"` by the
    // packet-08 registry-routed modifier ingestion.
    let registry = real_registry();
    let key = declared_keys_with_type(&registry, "float")
        .into_iter()
        .next()
        .expect("registry declares at least one float key");
    let values = HashMap::from([(key.clone(), ConfigValue::String("40%".to_owned()))]);
    let mut ingestor = ConfigIngestor::new(&registry);

    ingestor
        .ingest_delta(
            ConfigScope::Modifier {
                object_id: "obj-a".to_owned(),
                modifier_id: "mod-a".to_owned(),
            },
            &values,
        )
        .expect("a percent-spelled numeric string is canonical float wire");
    let outcome = ingestor.finish();

    let delta = outcome
        .scoped
        .deltas
        .get(&ConfigScope::Modifier {
            object_id: "obj-a".to_owned(),
            modifier_id: "mod-a".to_owned(),
        })
        .expect("modifier delta retained");
    assert_eq!(delta.values.get(&key), Some(&ConfigValue::Float(40.0)));
}

#[test]
fn strict_scalar_list_shape_is_rejected() {
    let registry = real_registry();
    let key = declared_keys_with_type(&registry, "int")
        .into_iter()
        .next()
        .expect("registry declares at least one scalar int key");
    let authored = HashMap::from([(
        key.clone(),
        ConfigValue::List(vec![ConfigValue::String("1".to_owned())]),
    )]);
    let mut ingestor = ConfigIngestor::new(&registry);

    let error = ingestor
        .ingest_flat(&authored)
        .expect_err("strict ingestion must reject a list for a scalar declaration");
    assert!(matches!(
        error,
        ConfigIngestionError::TypeMismatch {
            key: reported_key,
            expected,
            ..
        } if reported_key == key && expected == "int"
    ));
}

#[test]
fn strict_ingestion_accepts_integral_float_for_declared_int() {
    // Real-wire regression: a committed OrcaSlicer/Bambu GUI export
    // (`resources/support_test_modifier_normal_in_tree_gui.3mf`) writes
    // `"fan_max_speed": 100.0` — JSON's number type has no integer variant, so
    // a whole-number setting arrives as a `Float`. `validate_extension` already
    // accepts a finite integral float as valid int wire; ingestion must
    // normalize it to `Int` so the fail-closed `require_int` readers in the
    // part-cooling guest can deliver the value instead of aborting the slice.
    let registry = real_registry();
    let key = declared_keys_with_type(&registry, "int")
        .into_iter()
        .next()
        .expect("registry declares at least one scalar int key");
    let authored = HashMap::from([(key.clone(), ConfigValue::Float(100.0))]);
    let mut ingestor = ConfigIngestor::new(&registry);

    ingestor
        .ingest_flat(&authored)
        .expect("a finite integral float is canonical int wire");
    let outcome = ingestor.finish();

    assert_eq!(
        outcome
            .scoped
            .global()
            .and_then(|delta| delta.values.get(&key)),
        Some(&ConfigValue::Int(100))
    );
    assert!(
        outcome.warnings.is_empty(),
        "an integral float for an int declaration is a clean coercion, got {:?}",
        outcome.warnings
    );
}

#[test]
fn strict_ingestion_rejects_non_integral_float_for_declared_int() {
    let registry = real_registry();
    let key = declared_keys_with_type(&registry, "int")
        .into_iter()
        .next()
        .expect("registry declares at least one scalar int key");
    let authored = HashMap::from([(key.clone(), ConfigValue::Float(1.5))]);
    let mut ingestor = ConfigIngestor::new(&registry);

    let error = ingestor
        .ingest_flat(&authored)
        .expect_err("a fractional float is not int wire");
    assert!(matches!(
        error,
        ConfigIngestionError::TypeMismatch {
            key: reported_key,
            expected,
            ..
        } if reported_key == key && expected == "int"
    ));
}

/// AC-5 (packet 08, BUG-20): an integral float outside the exactly
/// representable `i64` range is rejected instead of saturating. Rust's
/// float-to-int `as` cast saturates, so pre-fix an authored `1e30` became
/// `Int(i64::MAX)` and flowed on to a fail-closed `require_int` reader as if
/// the author had written it. The rejection reuses the sibling tests'
/// `TypeMismatch { expected: "int", .. }` family (D6).
#[test]
fn strict_ingestion_rejects_out_of_range_integral_float_for_declared_int() {
    let registry = real_registry();
    let key = declared_keys_with_type(&registry, "int")
        .into_iter()
        .next()
        .expect("registry declares at least one scalar int key");
    let authored = HashMap::from([(key.clone(), ConfigValue::Float(1e30))]);
    let mut ingestor = ConfigIngestor::new(&registry);

    let error = ingestor
        .ingest_flat(&authored)
        .expect_err("an out-of-range integral float must not saturate into an int");
    assert!(matches!(
        error,
        ConfigIngestionError::TypeMismatch {
            key: reported_key,
            expected,
            ..
        } if reported_key == key && expected == "int"
    ));
}

/// AC-N5 (packet 08, BUG-20 negative): the range boundary is exact in both
/// directions on the same fixture. `Float(-9223372036854775808.0)` is exactly
/// `-2^63` (the value at `i64::MIN`) and is accepted as `Int(i64::MIN)`;
/// `Float(9223372036854775808.0)` is exactly `2^63`, one representable step
/// above `i64::MAX`, and is rejected as in AC-5 — the bound is written with
/// the exact f64 powers of two because `i64::MAX as f64` rounds UP to `2^63`
/// and would accept the one value that still saturates. `Float(100.0)` keeps
/// its existing acceptance.
#[test]
fn strict_ingestion_int_float_range_boundary_is_exact() {
    let registry = real_registry();
    let key = declared_keys_with_type(&registry, "int")
        .into_iter()
        .next()
        .expect("registry declares at least one scalar int key");

    // Exactly -2^63: accepted as Int(i64::MIN).
    let authored = HashMap::from([(key.clone(), ConfigValue::Float(-9223372036854775808.0))]);
    let mut ingestor = ConfigIngestor::new(&registry);
    ingestor
        .ingest_flat(&authored)
        .expect("exactly -2^63 is representable as i64::MIN");
    let outcome = ingestor.finish();
    assert_eq!(
        outcome
            .scoped
            .global()
            .and_then(|delta| delta.values.get(&key)),
        Some(&ConfigValue::Int(i64::MIN)),
        "-2^63 must coerce to Int(i64::MIN), not saturate"
    );

    // Exactly 2^63: one representable step above i64::MAX, rejected.
    let authored = HashMap::from([(key.clone(), ConfigValue::Float(9223372036854775808.0))]);
    let mut ingestor = ConfigIngestor::new(&registry);
    let error = ingestor
        .ingest_flat(&authored)
        .expect_err("exactly 2^63 is one step above i64::MAX and must be rejected");
    assert!(matches!(
        error,
        ConfigIngestionError::TypeMismatch {
            key: reported_key,
            expected,
            ..
        } if reported_key == key && expected == "int"
    ));

    // 100.0 keeps its existing acceptance (the canonical JSON wire case).
    let authored = HashMap::from([(key.clone(), ConfigValue::Float(100.0))]);
    let mut ingestor = ConfigIngestor::new(&registry);
    ingestor
        .ingest_flat(&authored)
        .expect("100.0 is inside the range and stays canonical int wire");
    let outcome = ingestor.finish();
    assert_eq!(
        outcome
            .scoped
            .global()
            .and_then(|delta| delta.values.get(&key)),
        Some(&ConfigValue::Int(100))
    );
}

#[test]
fn strict_ingestion_accepts_numeric_bool_wire() {
    // Canonical numeric bool wire: `extract_bool` in
    // `crates/slicer-ir/src/resolved_config.rs` accepts an `Int` 0/1 as a
    // boolean, so ingestion normalizes it rather than letting the `Int`
    // survive to a fail-closed `require_bool` reader.
    let registry = real_registry();
    let key = declared_keys_with_type(&registry, "bool")
        .into_iter()
        .next()
        .expect("registry declares at least one bool key");
    let authored = HashMap::from([(key.clone(), ConfigValue::Int(1))]);
    let mut ingestor = ConfigIngestor::new(&registry);

    ingestor
        .ingest_flat(&authored)
        .expect("Int 1 is canonical bool wire");
    let outcome = ingestor.finish();

    assert_eq!(
        outcome
            .scoped
            .global()
            .and_then(|delta| delta.values.get(&key)),
        Some(&ConfigValue::Bool(true))
    );
    assert!(
        outcome.warnings.is_empty(),
        "a numeric bool is a clean coercion, got {:?}",
        outcome.warnings
    );
}

#[test]
fn tolerant_scalar_list_coerces_to_first_element_and_warns() {
    let registry = real_registry();
    let key = declared_keys_with_type(&registry, "int")
        .into_iter()
        .next()
        .expect("registry declares at least one scalar int key");
    let authored_value = ConfigValue::List(vec![ConfigValue::String("1".to_owned())]);
    let authored = HashMap::from([(key.clone(), authored_value.clone())]);
    let mut ingestor = ConfigIngestor::tolerant(&registry);

    ingestor
        .ingest_flat(&authored)
        .expect("tolerant ingestion should retain a representable scalar list");
    let outcome = ingestor.finish();

    // First-element resolution (canonical `get_at(0)`, docs/03 §placeholder
    // engine): the delivered value is the coerced scalar so the seeded/
    // extension value types against the declared scalar and a bound view
    // delivers it. The per-element List shape is a consumer-facing leniency
    // that lives on `ConfigView` accessors and host DSL extractors.
    assert_eq!(
        outcome
            .scoped
            .global()
            .and_then(|delta| delta.values.get(&key)),
        Some(&ConfigValue::Int(1))
    );
    assert_eq!(
        outcome.warnings,
        vec![IngestionWarning::UntypedValue {
            key,
            declared_type: "int".to_owned(),
            authored: "[String(\"1\")]".to_owned(),
        }]
    );
}

#[test]
fn tolerant_malformed_scope_key_is_still_rejected() {
    let registry = real_registry();
    let authored = HashMap::from([(
        "object_config:obj-a".to_owned(),
        ConfigValue::String("1".to_owned()),
    )]);
    let mut ingestor = ConfigIngestor::tolerant(&registry);

    let error = ingestor
        .ingest_flat(&authored)
        .expect_err("tolerant ingestion must not soften malformed scope keys");
    assert!(matches!(
        error,
        ConfigIngestionError::MalformedScopeKey { wire_key, .. }
            if wire_key == "object_config:obj-a"
    ));
}

#[test]
fn tolerant_non_finite_declared_float_is_still_rejected() {
    let registry = real_registry();
    let key = declared_keys_with_type(&registry, "float")
        .into_iter()
        .next()
        .expect("registry declares at least one float key");
    let authored = HashMap::from([(key.clone(), ConfigValue::Float(f64::NAN))]);
    let mut ingestor = ConfigIngestor::tolerant(&registry);

    let error = ingestor
        .ingest_flat(&authored)
        .expect_err("tolerant ingestion must not soften non-finite declared floats");
    assert!(matches!(
        error,
        ConfigIngestionError::TypeMismatch {
            key: reported_key,
            expected,
            ..
        } if reported_key == key && expected == "float"
    ));
}

/// Residual-red session: canonical bed-point wire (canonical
/// `ConfigOptionPoints::deserialize`) — "XxY" point strings decode into the
/// flat bed-pair model at strict ingestion, with no warning. Flat floats stay
/// pinned verbatim by `resolved_config_view_tdd`'s AC-12.
#[test]
fn float_list_bed_point_wire_deserializes_to_flat_pairs() {
    let registry = real_registry();
    let authored = HashMap::from([(
        "printable_area".to_owned(),
        ConfigValue::List(vec![
            ConfigValue::String("0x0".to_owned()),
            ConfigValue::String("250x0".to_owned()),
            ConfigValue::String("250x210".to_owned()),
            ConfigValue::String("0x210".to_owned()),
        ]),
    )]);

    let mut strict = ConfigIngestor::new(&registry);
    strict
        .ingest_flat(&authored)
        .expect("canonical ConfigOptionPoints wire must decode as flat pairs");
    let outcome = strict.finish();

    assert_eq!(
        outcome
            .scoped
            .global()
            .and_then(|delta| delta.values.get("printable_area")),
        Some(&ConfigValue::List(vec![
            ConfigValue::Float(0.0),
            ConfigValue::Float(0.0),
            ConfigValue::Float(250.0),
            ConfigValue::Float(0.0),
            ConfigValue::Float(250.0),
            ConfigValue::Float(210.0),
            ConfigValue::Float(0.0),
            ConfigValue::Float(210.0),
        ])),
        "XxY point strings must deserialize into the flat bed-pair model"
    );
    assert!(
        outcome.warnings.is_empty(),
        "clean coercion raises no warnings, got {:?}",
        outcome.warnings
    );
}

#[test]
fn tolerant_tri_state_string_is_retained_and_strict_mode_rejects_it() {
    let registry = real_registry();
    let key = declared_keys_with_type(&registry, "bool")
        .into_iter()
        .next()
        .expect("registry declares at least one bool key");
    let authored = HashMap::from([(key.clone(), ConfigValue::String("disabled".to_owned()))]);

    let mut strict = ConfigIngestor::new(&registry);
    let error = strict
        .ingest_flat(&authored)
        .expect_err("strict ingestion must reject the tri-state spelling");
    assert!(matches!(
        error,
        ConfigIngestionError::TypeMismatch {
            key: reported_key,
            expected,
            authored,
        } if reported_key == key && expected == "bool" && authored == "disabled"
    ));

    let mut tolerant = ConfigIngestor::tolerant(&registry);
    tolerant
        .ingest_flat(&authored)
        .expect("tolerant ingestion should retain the tri-state spelling");
    let outcome = tolerant.finish();

    assert_eq!(
        outcome
            .scoped
            .global()
            .and_then(|delta| delta.values.get(&key)),
        Some(&ConfigValue::String("disabled".to_owned()))
    );
    assert_eq!(
        outcome.warnings,
        vec![IngestionWarning::UntypedValue {
            key,
            declared_type: "bool".to_owned(),
            authored: "disabled".to_owned(),
        }]
    );
}

// ADR-0075 `vector_scope` array explosion.

/// Author an Orca per-index array the way `project_settings.config` writes it:
/// a JSON array of numeric strings.
fn vector(items: &[&str]) -> ConfigValue {
    ConfigValue::List(
        items
            .iter()
            .map(|item| ConfigValue::String((*item).to_owned()))
            .collect(),
    )
}

fn expansion() -> ExpansionContext {
    ExpansionContext {
        nozzle_diameter_mm: 0.4,
        ..ExpansionContext::default()
    }
}

/// AC-2: an authored array on a `VectorScope::Tool` / `VectorScope::Extruder`
/// scalar key explodes into the index scopes: element 0 stays global, elements
/// `1..N` become `Tool(i)` / `Extruder(i)`.
#[test]
fn vector_scope_explosion_splits_orca_arrays_across_scopes() {
    let registry = real_registry();
    let authored = HashMap::from([
        // Per-extruder (canonical `coFloats`).
        ("nozzle_diameter".to_owned(), vector(&["0.4", "0.6"])),
        ("retract_length".to_owned(), vector(&["2.0", "3.0"])),
        // Per-filament (canonical `coFloats`).
        ("filament_diameter".to_owned(), vector(&["1.75", "2.85"])),
        // Per-filament, now declared as a scalar `float` in every scope: the
        // array explodes exactly like `filament_diameter` and its length is
        // still count evidence for the host topology.
        (
            "filament_density".to_owned(),
            ConfigValue::List(vec![ConfigValue::Float(1.24), ConfigValue::Float(1.27)]),
        ),
    ]);

    let mut ingestor = ConfigIngestor::tolerant(&registry);
    ingestor
        .ingest_flat(&authored)
        .expect("tolerant ingestion explodes a canonical per-index array");
    let outcome = ingestor.finish();
    let global = &outcome
        .scoped
        .global()
        .expect("the exploded element 0 is a global value")
        .values;

    assert_eq!(
        global.get("nozzle_diameter"),
        Some(&ConfigValue::Float(0.4)),
        "element 0 is the print-wide default, not an extruder-0 override"
    );
    assert_eq!(global.get("retract_length"), Some(&ConfigValue::Float(2.0)));
    assert_eq!(
        global.get("filament_diameter"),
        Some(&ConfigValue::Float(1.75))
    );
    assert_eq!(
        global.get("filament_density"),
        Some(&ConfigValue::Float(1.24)),
        "the scalar density inherits the print-wide default from element 0"
    );

    let extruder_one = &outcome
        .scoped
        .delta(&ConfigScope::Extruder(1))
        .expect("nozzle_diameter and retract_length explode onto Extruder(1)")
        .values;
    assert_eq!(
        extruder_one.get("nozzle_diameter"),
        Some(&ConfigValue::Float(0.6))
    );
    assert_eq!(
        extruder_one.get("retract_length"),
        Some(&ConfigValue::Float(3.0))
    );
    assert!(!extruder_one.contains_key("filament_diameter"));

    let tool_one = &outcome
        .scoped
        .delta(&ConfigScope::Tool(1))
        .expect("filament_diameter explodes onto Tool(1)")
        .values;
    assert_eq!(
        tool_one.get("filament_diameter"),
        Some(&ConfigValue::Float(2.85))
    );
    assert_eq!(
        tool_one.get("filament_density"),
        Some(&ConfigValue::Float(1.27)),
        "the scalar density explodes onto Tool(1) like any per-filament key"
    );

    // Element 0 never fabricates a `Tool(0)` / `Extruder(0)` override, which
    // is what keeps an object or modifier statement on tool 0 intact.
    assert_eq!(outcome.scoped.delta(&ConfigScope::Tool(0)), None);
    assert_eq!(outcome.scoped.delta(&ConfigScope::Extruder(0)), None);

    assert_eq!(outcome.scoped.observed_tool_vector_len, 2);
    assert_eq!(outcome.scoped.observed_extruder_vector_len, 2);
    assert!(
        outcome.warnings.is_empty(),
        "a clean explosion raises no warning, got {:?}",
        outcome.warnings
    );
}

/// AC-2: an explicit `tool_config:` statement outranks the array element for
/// the same tool, in either ingestion order, and an object override on tool 0
/// survives the explosion.
#[test]
fn vector_scope_explosion_keeps_explicit_overrides_and_tool_zero_regions() {
    let registry = real_registry();

    // `ingest_flat` walks the wire keys in sorted order, so the array is
    // ingested before `tool_config:1:...` here: exploded first, explicit last.
    let mut ingestor = ConfigIngestor::tolerant(&registry);
    ingestor
        .ingest_flat(&HashMap::from([
            ("filament_diameter".to_owned(), vector(&["1.75", "2.85"])),
            (
                "object_config:obj-a:filament_diameter".to_owned(),
                ConfigValue::String("2.0".to_owned()),
            ),
            (
                "tool_config:1:filament_diameter".to_owned(),
                ConfigValue::String("9.99".to_owned()),
            ),
        ]))
        .expect("explicit scope keys and a per-filament array coexist");
    let outcome = ingestor.finish();

    let value = |scope: ConfigScope| {
        outcome
            .scoped
            .delta(&scope)
            .and_then(|delta| delta.values.get("filament_diameter"))
            .cloned()
    };
    assert_eq!(value(ConfigScope::Global), Some(ConfigValue::Float(1.75)));
    assert_eq!(
        value(ConfigScope::Tool(1)),
        Some(ConfigValue::Float(9.99)),
        "an explicit tool_config:1 statement beats the array element"
    );
    assert_eq!(
        value(ConfigScope::Object("obj-a".to_owned())),
        Some(ConfigValue::Float(2.0)),
        "an object override on tool 0 is never clobbered by array element 0"
    );
    assert_eq!(value(ConfigScope::Tool(0)), None);

    // The reverse order — explicit first, array second — must reach the same
    // state: provenance, not insertion order, decides the winner.
    let mut explicit_first = ConfigIngestor::tolerant(&registry);
    explicit_first
        .ingest_delta(
            ConfigScope::Tool(1),
            &HashMap::from([(
                "filament_diameter".to_owned(),
                ConfigValue::String("9.99".to_owned()),
            )]),
        )
        .expect("an explicit tool delta is a plain authored statement");
    explicit_first
        .ingest_flat(&HashMap::from([(
            "filament_diameter".to_owned(),
            vector(&["1.75", "2.85"]),
        )]))
        .expect("the array must not overwrite the explicit tool statement");
    let reversed = explicit_first.finish();

    assert_eq!(
        reversed
            .scoped
            .delta(&ConfigScope::Tool(1))
            .and_then(|delta| delta.values.get("filament_diameter")),
        Some(&ConfigValue::Float(9.99)),
        "the explicit statement wins whatever order the authoring produced"
    );
    assert_eq!(
        reversed
            .scoped
            .global()
            .and_then(|delta| delta.values.get("filament_diameter")),
        Some(&ConfigValue::Float(1.75))
    );
}

/// AC-2: `machine_max_*` keeps its canonical stride-2 `(normal, stealth)` pair
/// decoding — it is not a per-index vector and must never explode.
#[test]
fn vector_scope_explosion_keeps_machine_limit_pair_stride_two_decoding() {
    let registry = real_registry();
    let mut ingestor = ConfigIngestor::tolerant(&registry);
    ingestor
        .ingest_flat(&HashMap::from([(
            "machine_max_acceleration_extruding".to_owned(),
            vector(&["500", "1000"]),
        )]))
        .expect("a machine limit pair is a whole list, not a vector");
    let outcome = ingestor.finish();

    assert_eq!(
        outcome
            .scoped
            .global()
            .and_then(|delta| delta.values.get("machine_max_acceleration_extruding")),
        Some(&ConfigValue::List(vec![
            ConfigValue::Float(500.0),
            ConfigValue::Float(1000.0)
        ])),
        "the pair stays one global list value"
    );
    assert_eq!(outcome.scoped.delta(&ConfigScope::Tool(1)), None);
    assert_eq!(outcome.scoped.delta(&ConfigScope::Extruder(1)), None);
    assert_eq!(outcome.scoped.observed_tool_vector_len, 0);
    assert_eq!(outcome.scoped.observed_extruder_vector_len, 0);
    assert!(outcome.warnings.is_empty());

    let resolved = resolve_scope_stack(
        &registry,
        &outcome.scoped,
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect("the pair resolves into its typed field");
    assert_eq!(
        resolved
            .machine_max_acceleration_extruding
            .map(|pair| (pair.normal, pair.stealth)),
        Some((500.0, 1000.0)),
        "stride-2 normal/stealth decoding is unchanged"
    );
}

/// AC-N2: `extruder_config:` wire keys decode like `tool_config:`, a
/// whole-print-only key is denied at extruder scope, and strict ingestion keeps
/// rejecting an array on a scalar key.
#[test]
fn extruder_wire_and_strict_rejections() {
    let registry = real_registry();

    for wire_key in [
        "extruder_config",
        "extruder_config:0",
        "extruder_config:zero:nozzle_diameter",
    ] {
        let mut ingestor = ConfigIngestor::tolerant(&registry);
        let error = ingestor
            .ingest_flat(&HashMap::from([(
                wire_key.to_owned(),
                ConfigValue::String("1".to_owned()),
            )]))
            .expect_err("a malformed extruder scope key is fatal even in tolerant mode");
        assert_eq!(
            error,
            ConfigIngestionError::MalformedScopeKey {
                wire_key: wire_key.to_owned(),
                expected: "extruder_config:<u32>:<key>".to_owned(),
            },
            "{wire_key} must be rejected as a malformed scope key"
        );
    }

    // `disable_m73` is whole-print-only: statable globally, never per extruder.
    let mut ingestor = ConfigIngestor::tolerant(&registry);
    ingestor
        .ingest_flat(&HashMap::from([(
            "extruder_config:0:disable_m73".to_owned(),
            ConfigValue::String("true".to_owned()),
        )]))
        .expect("ingestion types the value; scope admission is the resolver's");
    let outcome = ingestor.finish();
    assert_eq!(
        outcome
            .scoped
            .delta(&ConfigScope::Extruder(0))
            .and_then(|delta| delta.values.get("disable_m73")),
        Some(&ConfigValue::Bool(true))
    );
    assert_eq!(
        resolve_scope_stack(
            &registry,
            &outcome.scoped,
            &ResolutionTarget {
                extruder_index: Some(0),
                ..ResolutionTarget::default()
            },
            &expansion(),
        )
        .expect_err("a whole-print-only key cannot be stated per extruder"),
        ResolutionError::ScopeDenied {
            key: "disable_m73".to_owned(),
            scope: ConfigScope::Extruder(0),
        }
    );

    // Strict mode (object and modifier deltas) still rejects an array.
    let mut strict = ConfigIngestor::new(&registry);
    let error = strict
        .ingest_flat(&HashMap::from([(
            "nozzle_diameter".to_owned(),
            vector(&["0.4", "0.6"]),
        )]))
        .expect_err("strict ingestion must not explode a per-index array");
    assert!(matches!(
        error,
        ConfigIngestionError::TypeMismatch { key, expected, .. }
            if key == "nozzle_diameter" && expected == "float"
    ));
}

/// AC-N3: an empty array on a `vector_scope` key warns and leaves the key unset
/// instead of fabricating a `0` default or panicking.
#[test]
fn empty_vector_scope_array_warns_and_unsets() {
    let registry = real_registry();
    let mut ingestor = ConfigIngestor::tolerant(&registry);
    ingestor
        .ingest_flat(&HashMap::from([
            ("nozzle_diameter".to_owned(), ConfigValue::List(Vec::new())),
            ("filament_density".to_owned(), ConfigValue::List(Vec::new())),
        ]))
        .expect("an empty per-index array is a warning, not a failure");
    let outcome = ingestor.finish();

    assert_eq!(
        outcome.warnings,
        vec![
            IngestionWarning::UntypedValue {
                key: "filament_density".to_owned(),
                declared_type: "float".to_owned(),
                authored: "[]".to_owned(),
            },
            IngestionWarning::UntypedValue {
                key: "nozzle_diameter".to_owned(),
                declared_type: "float".to_owned(),
                authored: "[]".to_owned(),
            },
        ]
    );
    assert!(
        outcome.scoped.deltas.is_empty(),
        "an empty vector leaves both keys unset, got {:?}",
        outcome.scoped.deltas
    );
    assert_eq!(outcome.scoped.observed_tool_vector_len, 0);
    assert_eq!(outcome.scoped.observed_extruder_vector_len, 0);
}

/// AC-1 (packet 68): `extruder_offset` is declared as a per-extruder
/// `vector_scope` key, so tolerant ingestion explodes the canonical
/// `coPoints` array `["0x0", "18x-2.5"]` with element 0 global and element 1
/// on `Extruder(1)`.
#[test]
fn extruder_offset_explodes_per_extruder() {
    let registry = real_registry();
    let mut ingestor = ConfigIngestor::tolerant(&registry);
    ingestor
        .ingest_flat(&HashMap::from([(
            "extruder_offset".to_owned(),
            vector(&["0x0", "18x-2.5"]),
        )]))
        .expect("tolerant ingestion must explode the canonical extruder_offset array");
    let outcome = ingestor.finish();

    let global = &outcome
        .scoped
        .global()
        .expect("element 0 lands in the global delta")
        .values;
    assert_eq!(
        global.get("extruder_offset"),
        Some(&ConfigValue::String("0x0".to_owned())),
        "element 0 is the print-wide default, not an Extruder(0) override"
    );
    let extruder_one = &outcome
        .scoped
        .delta(&ConfigScope::Extruder(1))
        .expect("element 1 explodes onto Extruder(1)")
        .values;
    assert_eq!(
        extruder_one.get("extruder_offset"),
        Some(&ConfigValue::String("18x-2.5".to_owned()))
    );
    assert_eq!(outcome.scoped.delta(&ConfigScope::Extruder(0)), None);
    assert_eq!(outcome.scoped.observed_extruder_vector_len, 2);
    assert!(
        outcome.warnings.is_empty(),
        "a clean explosion raises no warning, got {:?}",
        outcome.warnings
    );
}

/// AC-1 (packet 69): the nozzle hardness trio carries its ADR-0075 vector
/// axes — `nozzle_type` explodes per extruder and `required_nozzle_HRC` per
/// tool, with element 0 landing in `Global`.
#[test]
fn nozzle_hrc_trio_explodes_per_scope() {
    let registry = real_registry();
    let mut ingestor = ConfigIngestor::tolerant(&registry);
    ingestor
        .ingest_flat(&HashMap::from([
            (
                "nozzle_type".to_owned(),
                vector(&["brass", "hardened_steel"]),
            ),
            ("required_nozzle_HRC".to_owned(), vector(&["10", "50"])),
            ("nozzle_hrc".to_owned(), ConfigValue::String("0".to_owned())),
        ]))
        .expect("the nozzle hardness trio ingests");
    let outcome = ingestor.finish();
    let value = |scope: ConfigScope, key: &str| {
        outcome
            .scoped
            .delta(&scope)
            .and_then(|delta| delta.values.get(key))
            .cloned()
    };

    assert_eq!(
        value(ConfigScope::Global, "nozzle_type"),
        Some(ConfigValue::String("brass".to_owned())),
        "element 0 of `nozzle_type` stays global"
    );
    assert_eq!(
        value(ConfigScope::Extruder(1), "nozzle_type"),
        Some(ConfigValue::String("hardened_steel".to_owned())),
        "element 1 of `nozzle_type` lands in Extruder(1)"
    );
    assert_eq!(
        value(ConfigScope::Global, "required_nozzle_HRC"),
        Some(ConfigValue::Int(10)),
        "element 0 of `required_nozzle_HRC` stays global"
    );
    assert_eq!(
        value(ConfigScope::Tool(1), "required_nozzle_HRC"),
        Some(ConfigValue::Int(50)),
        "element 1 of `required_nozzle_HRC` lands in Tool(1)"
    );
    assert_eq!(
        value(ConfigScope::Global, "nozzle_hrc"),
        Some(ConfigValue::Int(0)),
        "the scalar `nozzle_hrc` stays global"
    );
    assert_eq!(outcome.scoped.observed_extruder_vector_len, 2);
    assert_eq!(outcome.scoped.observed_tool_vector_len, 2);
}

/// Packet orca-feature-gaps_22 AC-N2: `retract_lift_above` / `retract_lift_below`
/// declare canonical's `min = 0` bound (`PrintConfigDef::init_fff_params` first
/// registration), so a negative authored value is rejected by
/// `validate_extension` with an `OutOfRange` error naming the key.
#[test]
fn lift_bounds_reject_negative() {
    let registry = real_registry();
    for (key, bad) in [
        ("retract_lift_above", -1.0_f64),
        ("retract_lift_below", -0.5_f64),
    ] {
        let mut ingestor = ConfigIngestor::tolerant(&registry);
        ingestor
            .ingest_flat(&HashMap::from([(key.to_owned(), ConfigValue::Float(bad))]))
            .expect("tolerant ingestion types the float; bounds are the resolver's");
        let outcome = ingestor.finish();
        let error = resolve_scope_stack(
            &registry,
            &outcome.scoped,
            &ResolutionTarget::default(),
            &expansion(),
        )
        .expect_err("a negative lift bound must be rejected");
        match &error {
            ResolutionError::Application(slicer_ir::ConfigResolutionError::OutOfRange {
                key: reported,
                min,
                ..
            }) => {
                assert_eq!(reported, key, "bounds error must name {key}");
                assert_eq!(*min, Some(0.0), "{key} must enforce canonical min 0");
            }
            other => panic!("expected OutOfRange naming {key}, got {other:?}"),
        }
        assert!(
            error.to_string().contains(key),
            "bounds error display must name {key}: {error}"
        );
    }

    // Zero and positive values pass the bound.
    for value in [0.0_f64, 5.0] {
        let mut ingestor = ConfigIngestor::tolerant(&registry);
        ingestor
            .ingest_flat(&HashMap::from([(
                "retract_lift_above".to_owned(),
                ConfigValue::Float(value),
            )]))
            .expect("non-negative lift bound ingests");
        let outcome = ingestor.finish();
        let resolved = resolve_scope_stack(
            &registry,
            &outcome.scoped,
            &ResolutionTarget::default(),
            &expansion(),
        )
        .expect("a non-negative lift bound resolves");
        assert_eq!(
            resolved.extensions.get("retract_lift_above"),
            Some(&ConfigValue::Float(value))
        );
    }
}

/// Packet orca-feature-gaps_22 AC-8: ADR-0075 tolerant array explosion splits
/// `retract_length_toolchange` (per-extruder) and `long_retractions_when_cut`
/// (per-tool) with element 0 global only and element 1 on the index scope.
#[test]
fn retraction_and_cut_vector_keys_explode_per_scope() {
    let registry = real_registry();
    let mut ingestor = ConfigIngestor::tolerant(&registry);
    ingestor
        .ingest_flat(&HashMap::from([
            (
                "retract_length_toolchange".to_owned(),
                vector(&["15.0", "6.0"]),
            ),
            (
                "long_retractions_when_cut".to_owned(),
                vector(&["false", "true"]),
            ),
        ]))
        .expect("tolerant ingestion explodes both canonical arrays");
    let outcome = ingestor.finish();
    assert!(
        outcome.warnings.is_empty(),
        "clean array explosion raises no warnings, got {:?}",
        outcome.warnings
    );

    let value = |scope: ConfigScope, key: &str| {
        outcome
            .scoped
            .delta(&scope)
            .and_then(|delta| delta.values.get(key))
            .cloned()
    };
    assert_eq!(
        value(ConfigScope::Global, "retract_length_toolchange"),
        Some(ConfigValue::Float(15.0)),
        "element 0 of retract_length_toolchange stays global"
    );
    assert_eq!(
        value(ConfigScope::Extruder(1), "retract_length_toolchange"),
        Some(ConfigValue::Float(6.0)),
        "element 1 of retract_length_toolchange lands in Extruder(1)"
    );
    assert_eq!(
        value(ConfigScope::Tool(0), "retract_length_toolchange"),
        None,
        "element 0 never fabricates a Tool(0) override"
    );
    assert_eq!(
        value(ConfigScope::Extruder(0), "retract_length_toolchange"),
        None,
        "element 0 never fabricates an Extruder(0) override"
    );

    assert_eq!(
        value(ConfigScope::Global, "long_retractions_when_cut"),
        Some(ConfigValue::Bool(false)),
        "element 0 of long_retractions_when_cut stays global"
    );
    assert_eq!(
        value(ConfigScope::Tool(1), "long_retractions_when_cut"),
        Some(ConfigValue::Bool(true)),
        "element 1 of long_retractions_when_cut lands in Tool(1)"
    );
    assert_eq!(
        value(ConfigScope::Tool(0), "long_retractions_when_cut"),
        None,
        "element 0 never fabricates a Tool(0) override"
    );
    assert_eq!(outcome.scoped.observed_extruder_vector_len, 2);
    assert_eq!(outcome.scoped.observed_tool_vector_len, 2);
}

/// Packet orca-feature-gaps_23 AC-N2: `wipe_distance`, `travel_slope`,
/// `retraction_distances_when_cut`, and `retraction_distances_when_ec`
/// declare canonical bounds, so out-of-range authored values fail
/// `validate_extension` with an `OutOfRange` error naming the key.
#[test]
fn retraction_bounds_reject() {
    let registry = real_registry();
    for (key, bad, expected_min, expected_max) in [
        ("wipe_distance", -0.5_f64, Some(0.0), None),
        ("travel_slope", 0.0, Some(1.0), Some(90.0)),
        ("travel_slope", 95.0, Some(1.0), Some(90.0)),
        ("retraction_distances_when_cut", 5.0, Some(10.0), Some(18.0)),
        (
            "retraction_distances_when_cut",
            25.0,
            Some(10.0),
            Some(18.0),
        ),
        ("retraction_distances_when_ec", -1.0, Some(0.0), Some(10.0)),
        ("retraction_distances_when_ec", 15.0, Some(0.0), Some(10.0)),
    ] {
        let mut ingestor = ConfigIngestor::tolerant(&registry);
        ingestor
            .ingest_flat(&HashMap::from([(key.to_owned(), ConfigValue::Float(bad))]))
            .expect("tolerant ingestion types the float; bounds are the resolver's");
        let outcome = ingestor.finish();
        let error = resolve_scope_stack(
            &registry,
            &outcome.scoped,
            &ResolutionTarget::default(),
            &expansion(),
        )
        .expect_err("an out-of-range retraction value must be rejected");
        match &error {
            ResolutionError::Application(slicer_ir::ConfigResolutionError::OutOfRange {
                key: reported,
                min,
                max,
                ..
            }) => {
                assert_eq!(reported, key, "bounds error must name {key}");
                assert_eq!(*min, expected_min, "{key} min");
                assert_eq!(*max, expected_max, "{key} max");
            }
            other => panic!("expected OutOfRange naming {key}, got {other:?}"),
        }
        assert!(
            error.to_string().contains(key),
            "bounds error display must name {key}: {error}"
        );
    }

    // Boundary values inside the canonical ranges resolve.
    for (key, good) in [
        ("wipe_distance", 0.0_f64),
        ("wipe_distance", 2.0),
        ("travel_slope", 1.0),
        ("travel_slope", 90.0),
        ("retraction_distances_when_cut", 10.0),
        ("retraction_distances_when_cut", 18.0),
        ("retraction_distances_when_ec", 0.0),
        ("retraction_distances_when_ec", 10.0),
    ] {
        let mut ingestor = ConfigIngestor::tolerant(&registry);
        ingestor
            .ingest_flat(&HashMap::from([(key.to_owned(), ConfigValue::Float(good))]))
            .expect("in-range retraction value ingests");
        let outcome = ingestor.finish();
        let resolved = resolve_scope_stack(
            &registry,
            &outcome.scoped,
            &ResolutionTarget::default(),
            &expansion(),
        )
        .unwrap_or_else(|error| panic!("{key}={good} must resolve, got {error:?}"));
        assert_eq!(
            resolved.extensions.get(key),
            Some(&ConfigValue::Float(good)),
            "{key}={good} must resolve unchanged"
        );
    }
}

/// Packet orca-feature-gaps_23 AC-9: ADR-0075 tolerant array explosion splits
/// the per-tool `retract_after_wipe` and `retraction_distances_when_cut`
/// vectors with element 0 global only and element 1 on Tool(1).
#[test]
fn retraction_wipe_tool_vectors_explode_per_scope() {
    let registry = real_registry();
    let mut ingestor = ConfigIngestor::tolerant(&registry);
    ingestor
        .ingest_flat(&HashMap::from([
            ("retract_after_wipe".to_owned(), vector(&["50", "25"])),
            (
                "retraction_distances_when_cut".to_owned(),
                vector(&["18.0", "14.0"]),
            ),
            (
                "retraction_distances_when_ec".to_owned(),
                vector(&["10.0", "6.0"]),
            ),
        ]))
        .expect("tolerant ingestion explodes the per-tool arrays");
    let outcome = ingestor.finish();
    assert!(
        outcome.warnings.is_empty(),
        "clean array explosion raises no warnings, got {:?}",
        outcome.warnings
    );

    let value = |scope: ConfigScope, key: &str| {
        outcome
            .scoped
            .delta(&scope)
            .and_then(|delta| delta.values.get(key))
            .cloned()
    };
    assert_eq!(
        value(ConfigScope::Global, "retract_after_wipe"),
        Some(ConfigValue::Percent(50.0)),
        "element 0 of retract_after_wipe stays global"
    );
    assert_eq!(
        value(ConfigScope::Tool(1), "retract_after_wipe"),
        Some(ConfigValue::Percent(25.0)),
        "element 1 of retract_after_wipe lands in Tool(1)"
    );
    assert_eq!(
        value(ConfigScope::Tool(0), "retract_after_wipe"),
        None,
        "element 0 never fabricates a Tool(0) override"
    );
    assert_eq!(
        value(ConfigScope::Extruder(1), "retract_after_wipe"),
        None,
        "a Tool-vector element never lands in Extruder(1)"
    );

    for (key, global, tool_one) in [
        ("retraction_distances_when_cut", 18.0, 14.0),
        ("retraction_distances_when_ec", 10.0, 6.0),
    ] {
        assert_eq!(
            value(ConfigScope::Global, key),
            Some(ConfigValue::Float(global)),
            "element 0 of {key} stays global"
        );
        assert_eq!(
            value(ConfigScope::Tool(1), key),
            Some(ConfigValue::Float(tool_one)),
            "element 1 of {key} lands in Tool(1)"
        );
        assert_eq!(
            value(ConfigScope::Tool(0), key),
            None,
            "element 0 never fabricates a Tool(0) override for {key}"
        );
        assert_eq!(
            value(ConfigScope::Extruder(0), key),
            None,
            "element 0 never fabricates an Extruder(0) override for {key}"
        );
    }
    assert_eq!(outcome.scoped.observed_tool_vector_len, 2);
    assert_eq!(outcome.scoped.observed_extruder_vector_len, 0);
}
