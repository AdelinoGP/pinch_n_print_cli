//! AC-2, AC-4, AC-6, AC-8, AC-12, and AC-N1 for the resolved-config view
//! packet.
//!
//! The expected key sets below are derived from the assembled registry and from
//! `ResolvedConfig::typed_field_keys()` by iteration, never from a
//! hand-maintained literal key list, so a registry change fails these tests
//! loudly instead of being masked by a copied roster.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use slicer_config::{
    assemble_registry, resolve_scope_stack, ConfigIngestor, ConfigSchemaRegistry, ConfigScope,
    ExpansionContext, HostChannels, IngestionWarning, ModuleDeclaration, ResolutionError,
    ResolutionTarget, ScopeDelta, ScopedConfig,
};
use slicer_ir::config_schema::{ConfigFieldEntry, ConfigSchema};
use slicer_ir::resolved_config::ResolvedConfig;
use slicer_ir::{ConfigResolutionError, ConfigValue};

// ── Fixtures ───────────────────────────────────────────────────────────────

fn field(field_type: &str) -> ConfigFieldEntry {
    ConfigFieldEntry {
        field_type: field_type.to_owned(),
        ..ConfigFieldEntry::default()
    }
}

fn float_field(default: &str, min: Option<f64>, max: Option<f64>) -> ConfigFieldEntry {
    ConfigFieldEntry {
        field_type: "float".to_owned(),
        default: Some(default.to_owned()),
        min,
        max,
        ..ConfigFieldEntry::default()
    }
}

/// A selector row must deny every per-region scope, or registry assembly
/// rejects it.
fn selector_field(default: &str) -> ConfigFieldEntry {
    ConfigFieldEntry {
        field_type: "string".to_owned(),
        default: Some(default.to_owned()),
        selector: true,
        denied_scopes: [
            "object",
            "layer_range",
            "modifier",
            "paint_semantic",
            "extruder",
            "tool",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect(),
        ..ConfigFieldEntry::default()
    }
}

/// A registry exercising all four seed-set membership rules:
///
/// - `seeded_float`: exact, defaulted, not a selector, not a typed field → seeded;
/// - `seeded_percent`: exact, defaulted, `float_or_percent` with a base → seeded
///   and covered by Phase-B expansion;
/// - `seeded_no_default`: exact but defaultless → not seeded;
/// - `seeded_selector`: exact, defaulted, selector → not seeded;
/// - `prefix:*`: a wildcard with a default → not seeded.
///
/// `line_width` and `nozzle_diameter` are declared so the typed-skip rule and
/// the percent base have real registry fixtures.
fn fixture_registry() -> ConfigSchemaRegistry {
    assemble_registry(
        &[ModuleDeclaration {
            module_id: "dev.pinch.test.resolved-config-view".to_owned(),
            schema: ConfigSchema {
                entries: BTreeMap::from([
                    (
                        "seeded_float".to_owned(),
                        float_field("1.5", Some(0.0), Some(10.0)),
                    ),
                    (
                        "seeded_percent".to_owned(),
                        ConfigFieldEntry {
                            field_type: "float_or_percent".to_owned(),
                            default: Some("50%".to_owned()),
                            base_key: Some("nozzle_diameter".to_owned()),
                            min: Some(0.0),
                            ..ConfigFieldEntry::default()
                        },
                    ),
                    ("seeded_no_default".to_owned(), field("string")),
                    ("seeded_selector".to_owned(), selector_field("classic")),
                    ("prefix:*".to_owned(), float_field("2.0", None, None)),
                    (
                        "nozzle_diameter".to_owned(),
                        float_field("0.4", Some(0.0), Some(2.0)),
                    ),
                    ("line_width".to_owned(), field("float")),
                    ("vocab_bool".to_owned(), field("bool")),
                ]),
            },
            ..ModuleDeclaration::default()
        }],
        &HostChannels::from_live(),
    )
    .expect("fixture registry must assemble")
    .registry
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

// ── AC-2 ───────────────────────────────────────────────────────────────────

/// AC-2: an extension key declared as `float` with bounds accepts authored
/// values in global/object/paint/tool scopes; the effective value is the
/// registry-typed `ConfigValue::Float`; an explicit value equal to the default
/// is still a real override over a non-default lower scope; a wrong variant is
/// rejected as `TypeMismatch`.
#[test]
fn extensions_are_typed_bounded_and_presence_preserving() {
    let registry = fixture_registry();

    let resolved = resolve_scope_stack(
        &registry,
        &scoped([
            (
                ConfigScope::Global,
                delta([("seeded_float", ConfigValue::Float(2.5))]),
            ),
            (
                ConfigScope::Object("obj-a".to_owned()),
                delta([("seeded_float", ConfigValue::Float(4.0))]),
            ),
            (
                ConfigScope::PaintSemantic("material".to_owned()),
                delta([("seeded_float", ConfigValue::Float(3.0))]),
            ),
            (
                ConfigScope::Tool(1),
                delta([("seeded_float", ConfigValue::Float(6.0))]),
            ),
        ]),
        &ResolutionTarget {
            object_id: "obj-a".to_owned(),
            paint_semantics: vec!["material".to_owned()],
            tool_index: Some(1),
            ..ResolutionTarget::default()
        },
        &expansion(),
    )
    .expect("in-bounds typed extensions must resolve");

    assert_eq!(
        resolved.extensions.get("seeded_float"),
        Some(&ConfigValue::Float(6.0)),
        "the selected tool is the highest-precedence scope"
    );

    // Presence preservation: the object scope authors the registry default
    // (1.5) over a non-default global scope (2.0). Value comparison must not
    // treat it as "no override".
    let authored_default = resolve_scope_stack(
        &registry,
        &scoped([
            (
                ConfigScope::Global,
                delta([("seeded_float", ConfigValue::Float(2.0))]),
            ),
            (
                ConfigScope::Object("obj-a".to_owned()),
                delta([("seeded_float", ConfigValue::Float(1.5))]),
            ),
        ]),
        &ResolutionTarget {
            object_id: "obj-a".to_owned(),
            ..ResolutionTarget::default()
        },
        &expansion(),
    )
    .expect("an authored default must resolve");
    assert_eq!(
        authored_default.extensions.get("seeded_float"),
        Some(&ConfigValue::Float(1.5)),
        "presence in the higher scope, not value comparison, decides"
    );

    // A wrong variant for the declared type is an atomic rejection.
    let error = resolve_scope_stack(
        &registry,
        &scoped([(
            ConfigScope::Global,
            delta([("seeded_float", ConfigValue::String("nope".to_owned()))]),
        )]),
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect_err("a wrong variant must reject");
    match error {
        ResolutionError::Application(ConfigResolutionError::TypeMismatch {
            key,
            expected,
            actual,
        }) => {
            assert_eq!(key, "seeded_float");
            assert_eq!(expected, "Float");
            assert_eq!(actual, "String");
        }
        other => panic!("expected Application(TypeMismatch), got {other:?}"),
    }
}

/// Residual-red session: canonical wire spellings that tolerant ingestion
/// retains untyped must validate at resolution and land in `extensions`
/// verbatim — the nullable "nil" sentinel (canonical
/// `ConfigOptionFloatsNullable`), a percent-form magnitude (within the
/// declared percent bounds), CLI bool spellings (canonical
/// `normalize_cli_bool_value`), and the
/// per-filament `List` envelope (`extract_float_or_first` shape leniency).
/// Non-vocabulary garbage keeps AC-2's rejection.
#[test]
fn extensions_accept_canonical_wire_vocabulary() {
    let registry = fixture_registry();
    for (key, value) in [
        ("seeded_float", ConfigValue::String("nil".to_owned())),
        ("seeded_float", ConfigValue::String("5%".to_owned())),
        (
            "seeded_float",
            ConfigValue::List(vec![ConfigValue::Float(2.5)]),
        ),
        ("vocab_bool", ConfigValue::String("disabled".to_owned())),
        ("vocab_bool", ConfigValue::String("enabled".to_owned())),
    ] {
        let resolved = resolve_scope_stack(
            &registry,
            &scoped([(ConfigScope::Global, delta([(key, value.clone())]))]),
            &ResolutionTarget::default(),
            &expansion(),
        )
        .unwrap_or_else(|error| panic!("{key} = {value:?} must resolve: {error:?}"));
        assert_eq!(
            resolved.extensions.get(key),
            Some(&value),
            "{key} = {value:?} must land in extensions verbatim"
        );
    }
}

// ── AC-4 ───────────────────────────────────────────────────────────────────

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every `modules/core-modules/*/*.toml` schema entry, parsed through the same
/// TOML shape the scheduler's manifest parser consumes. Duplicated here because
/// `slicer-config` cannot depend on `slicer-scheduler` (the dependency runs the
/// other way), and a projection that dropped a field would silently diverge
/// from production assembly.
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

/// The real registry: live host channels plus every core-module manifest.
fn real_registry() -> ConfigSchemaRegistry {
    let modules = real_manifest_entries()
        .into_iter()
        .map(|(module_id, entries)| ModuleDeclaration {
            module_id,
            schema: ConfigSchema { entries },
            ..ModuleDeclaration::default()
        })
        .collect::<Vec<_>>();

    assemble_registry(&modules, &HostChannels::from_live())
        .unwrap_or_else(|error| panic!("real registry must assemble: {error:?}"))
        .registry
}

/// AC-4: `config_block_map` projects the effective config onto the registry.
///
/// The expected key set is computed by registry iteration: registry entries
/// without `omit_from_config_block` plus typed fields with no registry entry,
/// restricted to keys that have an effective value. Retained unknown extension
/// keys are never emitted, and the four explicit exclusions stay absent.
#[test]
fn config_block_map_is_registry_driven() {
    let registry = real_registry();

    // Non-default global config: the mmu keys are set, `thumbnail_path` is a
    // runtime-row extension, and one undeclared key is retained.
    let mut resolved = ResolvedConfig {
        mmu_segmented_region_max_width: 1.5,
        mmu_segmented_region_interlocking_depth: 0.5,
        ..ResolvedConfig::default()
    };
    resolved.extensions.insert(
        "thumbnail_path".to_owned(),
        ConfigValue::String("/tmp/plate.png".to_owned()),
    );
    // The host-computed belt lift (ticket 10) is a runtime-row extension too.
    resolved
        .extensions
        .insert("belt_z_shift".to_owned(), ConfigValue::Float(73.25));
    resolved
        .extensions
        .insert("undeclared_extension".to_owned(), ConfigValue::Float(9.0));

    let map = registry.config_block_map(&resolved);
    let effective = resolved.to_config_map();
    let typed = ResolvedConfig::typed_field_keys();

    let mut expected = BTreeMap::new();
    for key in registry.keys() {
        let entry = registry.entry(key).expect("key came from the registry");
        if entry.omit_from_config_block {
            continue;
        }
        if let Some(value) = effective.get(key) {
            expected.insert(key.to_owned(), value.clone());
        }
    }
    for key in typed {
        if registry.entry(key).is_some() {
            continue;
        }
        if let Some(value) = effective.get(*key) {
            expected.insert((*key).to_owned(), value.clone());
        }
    }
    assert_eq!(
        map, expected,
        "config_block_map must equal the registry-driven projection"
    );

    // Concrete, independently stated properties so a bug in the generic
    // projection above cannot pass both checks.
    for key in [
        "belt_z_shift",
        "mmu_segmented_region_max_width",
        "mmu_segmented_region_interlocking_depth",
        "interlocking_beam",
        "thumbnail_path",
    ] {
        assert!(
            effective.contains_key(key),
            "{key} must carry an effective value the projection could have emitted"
        );
        assert!(
            registry
                .entry(key)
                .is_some_and(|entry| entry.omit_from_config_block),
            "{key} must be a registry entry with omit_from_config_block"
        );
        assert!(
            !map.contains_key(key),
            "{key} must be absent through config_block = false"
        );
    }

    let omitted = registry
        .keys()
        .filter(|key| {
            registry
                .entry(key)
                .is_some_and(|entry| entry.omit_from_config_block)
        })
        .collect::<BTreeSet<_>>();
    assert_eq!(
        omitted,
        [
            "bed_exclude_area",
            "belt_z_shift",
            "filament_flush_temp_fast",
            "flush_multiplier_fast",
            "fuzzy_skin_layers_between_ripple_offset",
            "fuzzy_skin_noise_type",
            "fuzzy_skin_octaves",
            "fuzzy_skin_persistence",
            "fuzzy_skin_ripple_offset",
            "fuzzy_skin_ripples_per_layer",
            "fuzzy_skin_scale",
            "interlocking_beam",
            "mmu_segmented_region_interlocking_depth",
            "mmu_segmented_region_max_width",
            "model_rotation_deg",
            "pnp_claim_holders",
            "pnp_disabled_modules",
            "prime_volume_mode",
            "silent_mode",
            "small_perimeter_speed",
            "small_perimeter_threshold",
            "start_end_points",
            "support_base_fill_holder",
            "support_interface_fill_holder",
            "thumbnail_path",
        ]
        .into_iter()
        .collect::<BTreeSet<_>>(),
        "exactly the twenty-five declared keys carry config_block = false"
    );

    assert!(
        effective.contains_key("undeclared_extension"),
        "the retained unknown key must be present in the effective map"
    );
    assert!(
        !map.contains_key("undeclared_extension"),
        "a retained unknown extension key must never be emitted"
    );

    assert!(
        registry.entry("infill_type").is_none(),
        "fixture assumption: infill_type has no registry entry"
    );
    assert_eq!(
        map.get("infill_type"),
        effective.get("infill_type"),
        "a typed field with no registry entry must be projected at its effective value"
    );
    assert!(
        map.contains_key("infill_type"),
        "infill_type must be emitted through typed_field_keys()"
    );
    assert_eq!(
        map.get("support_type"),
        effective.get("support_type"),
        "a typed value with a registry entry must be projected from to_config_map()"
    );
}

// ── AC-8 ───────────────────────────────────────────────────────────────────

/// AC-8: any resolution of the fixture registry carries every exact registry
/// key that has a default. Percent defaults pass through Phase B; wildcards,
/// defaultless entries, selectors, and typed fields seed nothing.
#[test]
fn every_resolved_config_carries_every_exact_registry_key() {
    let registry = fixture_registry();
    let resolved = resolve_scope_stack(
        &registry,
        &ScopedConfig::default(),
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect("an empty scope stack must still resolve through seeding");

    let map = resolved.to_config_map();
    let typed = ResolvedConfig::typed_field_keys();

    let mut seeded = 0;
    for key in registry.keys() {
        let entry = registry.entry(key).expect("key came from the registry");
        if key.ends_with(":*") {
            assert!(
                !resolved.extensions.contains_key(key),
                "wildcard {key} must not seed a concrete extension"
            );
            continue;
        }
        if entry.selector {
            assert!(
                !resolved.extensions.contains_key(key),
                "selector {key} must not be seeded"
            );
            continue;
        }
        if typed.contains(&key) {
            continue;
        }
        let Some(default) = entry.default.as_deref() else {
            assert!(
                !map.contains_key(key),
                "{key} has no default and must not be seeded"
            );
            continue;
        };
        seeded += 1;
        assert!(
            map.contains_key(key),
            "{key} has registry default {default:?} and must appear in the effective map"
        );
    }
    assert!(seeded > 0, "fixture must exercise the seed set");

    // The seeded percent default passed through Phase B: 50% of the 0.4 nozzle.
    assert_eq!(
        map.get("seeded_percent"),
        Some(&ConfigValue::FloatOrPercent {
            value: 0.2,
            is_percent: false,
        }),
        "a seeded percent default with a base must be expanded, not left relative"
    );

    // Seeded values are registry-typed.
    assert_eq!(
        resolved.extensions.get("seeded_float"),
        Some(&ConfigValue::Float(1.5))
    );
    assert_eq!(
        resolved.extensions.get("nozzle_diameter"),
        Some(&ConfigValue::Float(0.4))
    );

    // Typed fields carry their own defaults through `ResolvedConfig::default()`;
    // `line_width` is never shadowed by a seeded extension and its auto-zero
    // expands through the seeded nozzle base.
    assert!(
        !resolved.extensions.contains_key("line_width"),
        "a typed field must not be seeded into extensions"
    );
    assert_eq!(
        map.get("line_width"),
        Some(&ConfigValue::Float(1.125 * 0.4)),
        "the typed line_width auto-zero expands against the seeded nozzle \
         (the typed field is `f64`, so the product is exact)"
    );

    // Exempt documented shadow: the typed support_line_width auto-zero expands
    // and `expand_automatic_values` mirrors the normalized literal into
    // extensions, shadowing the typed field in `to_config_map`.
    assert_eq!(
        resolved.extensions.get("support_line_width"),
        Some(&ConfigValue::Float(0.4)),
        "the documented support_line_width expansion shadow must be exercised"
    );

    // Apart from that shadow, no extension may be a typed field or a selector.
    for key in resolved.extensions.keys() {
        if key == "support_line_width" {
            continue;
        }
        assert!(
            !typed.contains(&key.as_str()),
            "extension {key} shadows a declare_resolved_config! field"
        );
        assert!(
            !registry.entry(key).is_some_and(|entry| entry.selector),
            "selector {key} must not be seeded into extensions"
        );
    }

    // The fixture assumptions that make the wildcard rule observable.
    assert!(
        registry
            .entry("prefix:*")
            .is_some_and(|entry| entry.default.is_some()),
        "fixture assumption: prefix:* carries a default"
    );
    assert!(
        !map.keys().any(|key| key.ends_with(":*")),
        "no wildcard key may reach the effective map"
    );
    assert!(
        !resolved.extensions.contains_key("seeded_no_default"),
        "a defaultless entry must not be seeded"
    );
}

// ── AC-N1 ──────────────────────────────────────────────────────────────────

/// AC-N1: an extension value outside its declared `min`/`max` rejects the whole
/// resolution through `ResolutionError::Application(OutOfRange)` naming the key
/// and authored value; no `ResolvedConfig` is yielded.
#[test]
fn out_of_bounds_extension_is_rejected_atomically() {
    let registry = fixture_registry();

    let error = resolve_scope_stack(
        &registry,
        &scoped([
            (
                ConfigScope::Global,
                delta([("seeded_float", ConfigValue::Float(4.0))]),
            ),
            (
                ConfigScope::Object("obj-a".to_owned()),
                delta([("seeded_float", ConfigValue::Float(11.0))]),
            ),
        ]),
        &ResolutionTarget {
            object_id: "obj-a".to_owned(),
            ..ResolutionTarget::default()
        },
        &expansion(),
    )
    .expect_err("an out-of-range extension must reject the whole resolution");

    match error {
        ResolutionError::Application(ConfigResolutionError::OutOfRange {
            key,
            value,
            min,
            max,
            index,
        }) => {
            assert_eq!(key, "seeded_float");
            assert_eq!(value, 11.0);
            assert_eq!(min, Some(0.0));
            assert_eq!(max, Some(10.0));
            assert_eq!(index, None);
        }
        other => panic!("expected Application(OutOfRange), got {other:?}"),
    }
}

// ── AC-6 ───────────────────────────────────────────────────────────────────

/// AC-6: against a registry that declares `skirt_loops` (the live
/// skirt-brim manifest), an authored flat `skrit_loops = "1"` warns exactly
/// once with the near-miss suggestion and is dropped from every scope delta
/// and from the resolved config. The declared near-miss key is authored in the
/// same flat ingestion so the drop is observed against a live delta rather
/// than over an empty one.
#[test]
fn unknown_key_warns_once_and_is_dropped_from_deltas_and_resolution() {
    let registry = real_registry();
    assert!(
        registry.entry("skirt_loops").is_some(),
        "fixture assumption: the live registry declares skirt_loops \
         (modules/core-modules/skirt-brim/skirt-brim.toml)"
    );

    let mut authored = HashMap::new();
    authored.insert(
        "skrit_loops".to_owned(),
        ConfigValue::String("1".to_owned()),
    );
    authored.insert(
        "skirt_loops".to_owned(),
        ConfigValue::String("2".to_owned()),
    );

    let mut ingestor = ConfigIngestor::new(&registry);
    ingestor
        .ingest_flat(&authored)
        .expect("flat authored config must decode");
    let outcome = ingestor.finish();

    // Exactly one warning: the misspelling only.
    assert_eq!(
        outcome.warnings.len(),
        1,
        "exactly one UnrecognizedKey is expected, got {:?}",
        outcome.warnings
    );
    match &outcome.warnings[0] {
        IngestionWarning::UnrecognizedKey {
            wire_key,
            key,
            suggestion,
        } => {
            assert_eq!(wire_key, "skrit_loops");
            assert_eq!(key, "skrit_loops");
            assert_eq!(suggestion.as_deref(), Some("skirt_loops"));
        }
        other => panic!("expected UnrecognizedKey for skrit_loops, got {other:?}"),
    }

    // The dropped key appears in no scope delta; the declared near-miss retains
    // its coerced value in the global delta.
    for (scope, delta) in outcome.scoped.iter() {
        assert!(
            !delta.values.contains_key("skrit_loops"),
            "scope {scope:?} must not carry the dropped key"
        );
    }
    let global = outcome
        .scoped
        .global()
        .expect("the declared near-miss key must land in the global delta");
    assert_eq!(
        global.values.get("skirt_loops"),
        Some(&ConfigValue::Int(2)),
        "the retained declared key keeps its coerced value"
    );

    // Resolution of the ingestion outcome yields no trace of the dropped key.
    let resolved = resolve_scope_stack(
        &registry,
        &outcome.scoped,
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect("resolution with a dropped unknown key must succeed");
    assert!(
        !resolved.extensions.contains_key("skrit_loops"),
        "the dropped key must not reach extensions"
    );
    assert!(
        !resolved.to_config_map().contains_key("skrit_loops"),
        "the dropped key must not reach the effective config map"
    );
    assert_eq!(
        resolved.extensions.get("skirt_loops"),
        Some(&ConfigValue::Int(2)),
        "the declared near-miss key stays part of the effective config"
    );
}

// ── AC-12 ──────────────────────────────────────────────────────────────────

/// AC-12: every registered host-consumed key survives the warn-to-drop flip —
/// authored values ingest with zero `UnrecognizedKey` warnings, land in the
/// global scope delta, and reach the resolved `to_config_map()` at their
/// authored value. The roster is the packet-06 Step-2a registered set
/// (`HOST_RUNTIME_KEYS`, defaults all `None`); each key is checked to be a
/// live registry entry before ingestion, so a de-registration fails the test
/// instead of silently skipping the key.
#[test]
fn host_consumed_keys_survive_the_drop() {
    let registry = real_registry();
    let authored: HashMap<String, ConfigValue> = [
        (
            "gcode_flavor".to_owned(),
            ConfigValue::String("klipper".to_owned()),
        ),
        (
            "printer_model".to_owned(),
            ConfigValue::String("fakesaurus".to_owned()),
        ),
        (
            "filament_colour".to_owned(),
            ConfigValue::List(vec![ConfigValue::String("red".to_owned())]),
        ),
        (
            "extruder_colour".to_owned(),
            ConfigValue::List(vec![ConfigValue::String("navy".to_owned())]),
        ),
        (
            "filament_cost".to_owned(),
            ConfigValue::List(vec![ConfigValue::Float(31.5)]),
        ),
        (
            "printable_area".to_owned(),
            ConfigValue::List(vec![
                ConfigValue::Float(250.0),
                ConfigValue::Float(0.0),
                ConfigValue::Float(250.0),
                ConfigValue::Float(210.0),
            ]),
        ),
        (
            "support_type".to_owned(),
            ConfigValue::String("tree(auto)".to_owned()),
        ),
        (
            "support_family".to_owned(),
            ConfigValue::String("tree".to_owned()),
        ),
        (
            "thumbnails".to_owned(),
            ConfigValue::String("300x300".to_owned()),
        ),
        (
            "machine_max_acceleration_retracting".to_owned(),
            ConfigValue::List(vec![ConfigValue::Float(1000.0)]),
        ),
        ("extruder".to_owned(), ConfigValue::Int(0)),
    ]
    .into_iter()
    .collect();
    assert_eq!(
        authored.len(),
        11,
        "the AC-12 roster must cover all eleven registered host-consumed keys"
    );
    for key in authored.keys() {
        assert!(
            registry.entry(key).is_some(),
            "fixture assumption: {key} is a registered host key"
        );
    }

    let mut ingestor = ConfigIngestor::new(&registry);
    ingestor
        .ingest_flat(&authored)
        .expect("registered host-consumed values must decode");
    let outcome = ingestor.finish();

    // Every registered host key ingests without an UnrecognizedKey.
    assert!(
        outcome.warnings.is_empty(),
        "no warning may be raised for registered host keys, got {:?}",
        outcome.warnings
    );

    // All eleven values land in the global scope delta and in the resolved
    // `to_config_map()`, at their authored value.
    let global = outcome
        .scoped
        .global()
        .expect("host-consumed keys are global-scope");
    let resolved = resolve_scope_stack(
        &registry,
        &outcome.scoped,
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect("resolution over the authored host keys must succeed");
    let effective = resolved.to_config_map();
    for (key, value) in &authored {
        assert_eq!(
            global.values.get(key),
            Some(value),
            "{key} must survive ingestion into the global scope delta"
        );
        assert_eq!(
            effective.get(key),
            Some(value),
            "{key} must survive resolution into to_config_map()"
        );
    }
}

// ── Packet orca-feature-gaps_24: G-code output mode host keys ──────────────

/// AC-N1: the four G-code output-mode host-runtime keys are declared in the
/// live registry, reject non-bool values at validation
/// (`assemble_registry` → `resolve_scope_stack` → `validate_extension`) with a
/// typed `TypeMismatch` naming the key, and seed their canonical defaults.
///
/// Canonical CLI bool spellings (`"true"`, `"yes"`, `"on"`, `"1"`, ...) are
/// accepted across the registry by `cli_bool_spelling` (pinned by packet 35 /
/// packet 66), so the rejecting fixture uses `"maybe"` — not a canonical bool
/// spelling — while still naming the key. A wrong non-string variant is also
/// rejected.
#[test]
fn gcode_output_modes_reject_invalid_bools() {
    let registry = real_registry();
    let keys = [
        "exclude_object",
        "gcode_label_objects",
        "gcode_comments",
        "gcode_skip_config_block",
    ];
    for key in keys {
        let entry = registry
            .entry(key)
            .unwrap_or_else(|| panic!("fixture assumption: {key} is a registered host key"));
        assert_eq!(entry.field_type, "bool", "{key} must be declared bool");

        for invalid in [
            ConfigValue::String("maybe".to_owned()),
            ConfigValue::Float(1.0),
        ] {
            let error = resolve_scope_stack(
                &registry,
                &scoped([(ConfigScope::Global, delta([(key, invalid.clone())]))]),
                &ResolutionTarget::default(),
                &expansion(),
            )
            .expect_err("a non-bool value must reject at validation");
            match error {
                ResolutionError::Application(ConfigResolutionError::TypeMismatch {
                    key: got_key,
                    expected,
                    actual,
                }) => {
                    assert_eq!(got_key, key, "error must name the offending key");
                    assert_eq!(expected, "Bool", "{key} expected type");
                    assert_eq!(
                        actual,
                        match invalid {
                            ConfigValue::String(_) => "String",
                            ConfigValue::Float(_) => "Float",
                            _ => unreachable!("fixture only supplies two invalid shapes"),
                        },
                        "{key} actual type"
                    );
                }
                other => panic!("expected Application(TypeMismatch), got {other:?}"),
            }
        }
    }

    // Canonical defaults seed through the same assemble → resolve → validate
    // path (no authored values anywhere).
    let resolved = resolve_scope_stack(
        &registry,
        &ScopedConfig::default(),
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect("an empty scope stack must resolve the live registry defaults");
    for (key, expected) in [
        ("exclude_object", false),
        ("gcode_label_objects", true),
        ("gcode_comments", false),
        ("gcode_skip_config_block", false),
    ] {
        assert_eq!(
            resolved.extensions.get(key),
            Some(&ConfigValue::Bool(expected)),
            "{key} canonical default in extensions"
        );
        assert_eq!(
            resolved.to_config_map().get(key),
            Some(&ConfigValue::Bool(expected)),
            "{key} canonical default in the effective config map"
        );
    }
    assert_eq!(resolved.exclude_object(), Ok(false));
    assert_eq!(resolved.gcode_label_objects(), Ok(true));
    assert_eq!(resolved.gcode_comments(), Ok(false));
    assert_eq!(resolved.gcode_skip_config_block(), Ok(false));
}

/// Regression: the serialization-only `flat_bridge_closing_join` carrier must not
/// reappear in `CONFIG_BLOCK`.
///
/// The carrier row keeps the Postcard field order of the frozen `RegionMapIR`
/// 3.0.0 fixture without re-registering the retired key. `to_config_map` and
/// `typed_field_keys` are checked in
/// `crates/slicer-ir/tests/resolved_config_defaults_tdd.rs`; this test covers the
/// **block** map, including the unregistered-typed-key fallback that a plain row
/// would have fed.
#[test]
fn config_block_omits_the_serialization_only_carrier() {
    const RETIRED_KEY: &str = "flat_bridge_closing_join";
    let registry = real_registry();
    let resolved = ResolvedConfig::default();

    let block = registry.config_block_map(&resolved);
    assert!(
        !block.contains_key(RETIRED_KEY),
        "CONFIG_BLOCK must not emit the retired carrier key; got {:?}",
        block.keys().collect::<Vec<_>>()
    );
    assert!(
        !resolved.to_config_map().contains_key(RETIRED_KEY),
        "the effective config map must not carry the retired key"
    );

    // The ordinary plain fields still flow through both channels, so the
    // exclusion is specific to the carrier row kind rather than a global change.
    let typed = ResolvedConfig::typed_field_keys();
    for ordinary in ["wall_generator", "infill_type", "support_type"] {
        assert!(
            typed.contains(&ordinary),
            "{ordinary} must remain a typed field key"
        );
        assert!(
            block.contains_key(ordinary),
            "{ordinary} must still be emitted into CONFIG_BLOCK"
        );
    }
}

// ── Packet orca-feature-gaps_30: enable_arc_fitting validation ─────────────

/// AC-N1: `enable_arc_fitting` is declared `bool` in the live registry and
/// rejects non-bool values through `assemble_registry` → `resolve_scope_stack`
/// → `validate_extension`, naming the key. Its canonical default is `false`,
/// seeded as a bool extension and exposed through `ResolvedConfig::enable_arc_fitting`.
///
/// Reconciles the AC's literal `"yes"` fixture with the registry-wide CLI
/// bool spelling policy (`cli_bool_spelling` accepts `"yes"` for every bool
/// key; see the packet 35 / packet 66 / packet 24 precedents). Non-canonical
/// strings and wrong typed variants are rejected; strict ingestion rejects
/// `"yes"` as well.
#[test]
fn enable_arc_fitting_rejects_non_bool() {
    let registry = live_host_registry();
    let entry = registry
        .entry("enable_arc_fitting")
        .expect("enable_arc_fitting must be a registered host key");
    assert_eq!(entry.field_type, "bool", "enable_arc_fitting must be bool");

    for invalid in [
        ConfigValue::String("maybe".to_owned()),
        ConfigValue::Float(1.0),
    ] {
        let error = resolve_scope_stack(
            &registry,
            &scoped([(
                ConfigScope::Global,
                delta([("enable_arc_fitting", invalid.clone())]),
            )]),
            &ResolutionTarget::default(),
            &expansion(),
        )
        .expect_err("a non-bool value must reject at validation");
        match error {
            ResolutionError::Application(ConfigResolutionError::TypeMismatch {
                key,
                expected,
                actual,
            }) => {
                assert_eq!(
                    key, "enable_arc_fitting",
                    "error must name the offending key"
                );
                assert_eq!(expected, "Bool");
                assert_eq!(
                    actual,
                    match invalid {
                        ConfigValue::String(_) => "String",
                        ConfigValue::Float(_) => "Float",
                        _ => unreachable!("fixture supplies two invalid shapes"),
                    }
                );
            }
            other => panic!("expected Application(TypeMismatch), got {other:?}"),
        }
    }

    // Strict ingestion rejects `"yes"` as a bool value; its acceptance through
    // tolerant validation is the registry-wide CLI spelling policy.
    let mut ingestor = ConfigIngestor::new(&registry);
    let ingest = ingestor.ingest_flat(&HashMap::from([(
        "enable_arc_fitting".to_owned(),
        ConfigValue::String("yes".to_owned()),
    )]));
    assert!(
        ingest.is_err(),
        "strict ingestion must reject the untyped `yes` string"
    );

    // Canonical default seeds as Bool(false).
    let resolved = resolve_scope_stack(
        &registry,
        &ScopedConfig::default(),
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect("empty stack must resolve live defaults");
    assert_eq!(
        resolved.extensions.get("enable_arc_fitting"),
        Some(&ConfigValue::Bool(false)),
        "enable_arc_fitting default must seed as Bool(false)"
    );
    assert!(!resolved.enable_arc_fitting());

    // Explicit true resolves and reaches the accessor.
    let enabled = resolve_scope_stack(
        &registry,
        &scoped([(
            ConfigScope::Global,
            delta([("enable_arc_fitting", ConfigValue::Bool(true))]),
        )]),
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect("explicit bool true must resolve");
    assert!(enabled.enable_arc_fitting());
}

// ── Ticket 128 ───────────────────────────────────────────────────────────────

/// Percent keys enforce `max` as well as `min`: a `200%` value against a
/// `max = 125.0` bound must be rejected, not silently accepted. Regression
/// for the `check_extension_percent` min-only check.
#[test]
fn percent_max_bound_is_enforced() {
    let registry = assemble_registry(
        &[ModuleDeclaration {
            module_id: "dev.pinch.test.percent-max".to_owned(),
            schema: ConfigSchema {
                entries: BTreeMap::from([(
                    "bounded_percent".to_owned(),
                    ConfigFieldEntry {
                        field_type: "percent".to_owned(),
                        default: Some("100%".to_owned()),
                        min: Some(10.0),
                        max: Some(125.0),
                        ..ConfigFieldEntry::default()
                    },
                )]),
            },
            ..ModuleDeclaration::default()
        }],
        &HostChannels::from_live(),
    )
    .expect("percent-max fixture must assemble")
    .registry;

    // Over-max rejects.
    let error = resolve_scope_stack(
        &registry,
        &scoped([(
            ConfigScope::Global,
            delta([("bounded_percent", ConfigValue::Percent(200.0))]),
        )]),
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect_err("200% against max 125 must reject");
    match error {
        ResolutionError::Application(ConfigResolutionError::OutOfRange {
            key,
            value,
            min,
            max,
            ..
        }) => {
            assert_eq!(key, "bounded_percent");
            assert_eq!(value, 200.0);
            assert_eq!(min, Some(10.0));
            assert_eq!(max, Some(125.0));
        }
        other => panic!("expected Application(OutOfRange), got {other:?}"),
    }

    // In-range resolves and lands verbatim.
    let resolved = resolve_scope_stack(
        &registry,
        &scoped([(
            ConfigScope::Global,
            delta([("bounded_percent", ConfigValue::Percent(100.0))]),
        )]),
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect("100% against max 125 must resolve");
    assert_eq!(
        resolved.extensions.get("bounded_percent"),
        Some(&ConfigValue::Percent(100.0))
    );

    // The pre-existing min check still fires.
    let error = resolve_scope_stack(
        &registry,
        &scoped([(
            ConfigScope::Global,
            delta([("bounded_percent", ConfigValue::Percent(5.0))]),
        )]),
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect_err("5% against min 10 must reject");
    assert!(matches!(
        error,
        ResolutionError::Application(ConfigResolutionError::OutOfRange { .. })
    ));
}

// ── Packet orca-feature-gaps_42: slicing_mode resolution ───────────────────

#[test]
fn slicing_mode_object_override_reaches_resolved_config() {
    let registry = live_host_registry();

    let resolved = resolve_scope_stack(
        &registry,
        &scoped([(
            ConfigScope::Object("obj-a".to_owned()),
            delta([(
                "slicing_mode",
                ConfigValue::String("close_holes".to_owned()),
            )]),
        )]),
        &ResolutionTarget {
            object_id: "obj-a".to_owned(),
            ..ResolutionTarget::default()
        },
        &expansion(),
    )
    .expect("object-scope slicing_mode override must resolve");
    assert_eq!(
        resolved.slicing_mode(),
        Ok(slicer_ir::SlicingMode::CloseHoles),
        "the per-object overlay must preserve the non-default slicing_mode"
    );
    assert_eq!(
        resolved.extensions.get("slicing_mode"),
        Some(&ConfigValue::String("close_holes".to_owned()))
    );

    let default_resolved = resolve_scope_stack(
        &registry,
        &scoped(std::iter::empty()),
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect("empty scope stack must resolve");
    assert_eq!(
        default_resolved.slicing_mode(),
        Ok(slicer_ir::SlicingMode::Regular),
        "an untouched config must resolve the canonical regular default"
    );
}

#[test]
fn slicing_mode_unknown_value_is_rejected_at_resolution() {
    let registry = live_host_registry();
    let error = resolve_scope_stack(
        &registry,
        &scoped([(
            ConfigScope::Global,
            delta([("slicing_mode", ConfigValue::String("diagonal".to_owned()))]),
        )]),
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect_err("unknown slicing_mode must be rejected at resolution");
    match &error {
        ResolutionError::Application(ConfigResolutionError::TypeMismatch { key, .. }) => {
            assert_eq!(key, "slicing_mode");
        }
        other => panic!("expected a TypeMismatch-family error naming slicing_mode, got {other:?}"),
    }
    assert!(
        error.to_string().contains("slicing_mode"),
        "rejection must name the key, got {error}"
    );
}

// ── Packet orca-feature-gaps_25: spiral_mode alias and validation ──────────

fn live_host_registry() -> ConfigSchemaRegistry {
    assemble_registry(&[], &HostChannels::from_live())
        .expect("live host channels must assemble")
        .registry
}

#[test]
fn spiral_mode_alias_resolves_to_canonical_and_rejects_conflict() {
    let registry = live_host_registry();

    assert_eq!(
        slicer_config::canonical_config_key("spiral_vase"),
        "spiral_mode",
        "legacy spiral_vase must route through CONFIG_KEY_ALIASES"
    );

    for authored_key in ["spiral_mode", "spiral_vase"] {
        let mut ingestor = ConfigIngestor::tolerant(&registry);
        ingestor
            .ingest_flat(&HashMap::from([(
                authored_key.to_owned(),
                ConfigValue::Bool(true),
            )]))
            .expect("a single spiral spelling must ingest");
        let resolved = resolve_scope_stack(
            &registry,
            &ingestor.finish().scoped,
            &ResolutionTarget::default(),
            &expansion(),
        )
        .unwrap_or_else(|error| panic!("{authored_key}: resolve must succeed, got {error:?}"));
        assert_eq!(
            resolved.extensions.get("spiral_mode"),
            Some(&ConfigValue::Bool(true)),
            "{authored_key}: authored value must resolve to canonical spiral_mode"
        );
        assert!(
            !resolved.extensions.contains_key("spiral_vase"),
            "{authored_key}: legacy spelling must not survive into resolved extensions"
        );
    }

    // Supplying both spellings in one source is rejected deterministically.
    let mut ingestor = ConfigIngestor::tolerant(&registry);
    ingestor
        .ingest_flat(&HashMap::from([
            ("spiral_mode".to_owned(), ConfigValue::Bool(true)),
            ("spiral_vase".to_owned(), ConfigValue::Bool(false)),
        ]))
        .expect("both spellings ingest; conflict is detected at resolution");
    let error = resolve_scope_stack(
        &registry,
        &ingestor.finish().scoped,
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect_err("supplying both spiral_mode and spiral_vase must reject");
    let message = error.to_string();
    assert!(
        message.contains("spiral_mode") && message.contains("spiral_vase"),
        "conflict error must name both spellings, got {message}"
    );
    match error {
        ResolutionError::Application(ConfigResolutionError::TypeMismatch { key, .. }) => {
            assert_eq!(key, "spiral_mode and spiral_vase");
        }
        other => panic!("expected alias TypeMismatch conflict, got {other:?}"),
    }
}

#[test]
fn spiral_mode_rejects_invalid_values() {
    let registry = live_host_registry();
    let invalid_cases = [
        ("spiral_mode", ConfigValue::String("yes".to_owned())),
        ("spiral_starting_flow_ratio", ConfigValue::Float(1.5)),
        ("spiral_finishing_flow_ratio", ConfigValue::Float(-0.1)),
        (
            "spiral_mode_max_xy_smoothing",
            ConfigValue::String("abc".to_owned()),
        ),
    ];

    for (key, value) in invalid_cases {
        let mut ingestor = ConfigIngestor::new(&registry);
        let ingest = ingestor.ingest_flat(&HashMap::from([(key.to_owned(), value.clone())]));
        let rejection = match ingest {
            Err(error) => Some(error.to_string()),
            Ok(()) => resolve_scope_stack(
                &registry,
                &ingestor.finish().scoped,
                &ResolutionTarget::default(),
                &expansion(),
            )
            .err()
            .map(|error| error.to_string()),
        };
        let message = rejection.unwrap_or_else(|| {
            panic!("{key}={value:?} must be rejected, but resolution accepted it")
        });
        assert!(
            message
                .to_ascii_lowercase()
                .contains(&key.to_ascii_lowercase()),
            "rejection for {key}={value:?} must name the key, got {message}"
        );
    }

    // Direct validate_extension coverage for a non-numeric float-or-percent
    // spelling (bypasses ingestion coercion).
    let error = resolve_scope_stack(
        &registry,
        &scoped([(
            ConfigScope::Global,
            delta([(
                "spiral_mode_max_xy_smoothing",
                ConfigValue::String("abc".to_owned()),
            )]),
        )]),
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect_err("validate_extension must reject a non-numeric smoothing cap");
    assert!(
        error.to_string().contains("spiral_mode_max_xy_smoothing"),
        "validate_extension rejection must name the key, got {error:?}"
    );

    for (key, value) in [
        ("spiral_starting_flow_ratio", 1.5_f64),
        ("spiral_finishing_flow_ratio", -0.1_f64),
    ] {
        let error = resolve_scope_stack(
            &registry,
            &scoped([(
                ConfigScope::Global,
                delta([(key, ConfigValue::Float(value))]),
            )]),
            &ResolutionTarget::default(),
            &expansion(),
        )
        .expect_err("validate_extension must reject out-of-range spiral flow ratios");
        assert!(
            error.to_string().contains(key),
            "range rejection must name {key}, got {error:?}"
        );
    }
}

// ── Packet orca-feature-gaps_41: print-sequence resolution ────────────────

#[test]
fn print_sequence_defaults_and_roundtrip_resolve() {
    let registry = live_host_registry();
    let default_resolved = resolve_scope_stack(
        &registry,
        &scoped(std::iter::empty()),
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect("empty scope stack must resolve");
    assert_eq!(
        default_resolved
            .extensions
            .get("first_layer_print_sequence"),
        Some(&ConfigValue::List(vec![ConfigValue::Float(0.0)])),
        "registry seeding must materialize the canonical [0] first-layer default"
    );
    assert_eq!(
        default_resolved
            .extensions
            .get("other_layers_print_sequence"),
        Some(&ConfigValue::List(vec![ConfigValue::Float(0.0)])),
        "registry seeding must materialize the canonical [0] other-layer default"
    );
    assert_eq!(
        default_resolved
            .extensions
            .get("other_layers_print_sequence_nums"),
        Some(&ConfigValue::Int(0)),
        "registry seeding must materialize the canonical 0 repeat count"
    );
    assert_eq!(default_resolved.first_layer_print_sequence(), Ok(vec![0]));
    assert_eq!(default_resolved.other_layers_print_sequence(), Ok(vec![0]));
    assert_eq!(default_resolved.other_layers_print_sequence_nums(), Ok(0));

    let resolved = resolve_scope_stack(
        &registry,
        &scoped([(
            ConfigScope::Global,
            delta([
                (
                    "first_layer_print_sequence",
                    ConfigValue::List(vec![ConfigValue::Float(1.0), ConfigValue::Float(0.0)]),
                ),
                (
                    "other_layers_print_sequence",
                    ConfigValue::List(vec![ConfigValue::Float(1.0), ConfigValue::Float(0.0)]),
                ),
                ("other_layers_print_sequence_nums", ConfigValue::Int(2)),
            ]),
        )]),
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect("valid print-sequence values must resolve");
    assert_eq!(resolved.first_layer_print_sequence(), Ok(vec![1, 0]));
    assert_eq!(resolved.other_layers_print_sequence(), Ok(vec![1, 0]));
    assert_eq!(resolved.other_layers_print_sequence_nums(), Ok(2));
}

#[test]
fn print_sequence_negative_entry_rejected_at_resolution() {
    let registry = live_host_registry();
    for key in ["first_layer_print_sequence", "other_layers_print_sequence"] {
        let error = resolve_scope_stack(
            &registry,
            &scoped([(
                ConfigScope::Global,
                delta([(
                    key,
                    ConfigValue::List(vec![ConfigValue::Float(-1.0), ConfigValue::Float(0.0)]),
                )]),
            )]),
            &ResolutionTarget::default(),
            &expansion(),
        )
        .expect_err("a negative print-sequence entry must reject at resolution");
        match &error {
            ResolutionError::Application(ConfigResolutionError::TypeMismatch {
                key: error_key,
                ..
            }) => {
                assert_eq!(error_key, key);
            }
            other => panic!("expected a TypeMismatch-family error naming {key}, got {other:?}"),
        }
        assert!(
            error.to_string().contains(key),
            "rejection must name the key, got {error}"
        );
    }

    // The three keys are print-wide: an object-scope statement is denied.
    let object_target = ResolutionTarget {
        object_id: "obj".to_owned(),
        ..ResolutionTarget::default()
    };
    let error = resolve_scope_stack(
        &registry,
        &scoped([(
            ConfigScope::Object("obj".to_owned()),
            delta([(
                "first_layer_print_sequence",
                ConfigValue::List(vec![ConfigValue::Float(1.0), ConfigValue::Float(0.0)]),
            )]),
        )]),
        &object_target,
        &expansion(),
    )
    .expect_err("print-sequence keys are whole-print only");
    match error {
        ResolutionError::ScopeDenied { key, .. } => {
            assert_eq!(key, "first_layer_print_sequence");
        }
        other => panic!("expected ScopeDenied for object-scope print sequence, got {other:?}"),
    }
}
