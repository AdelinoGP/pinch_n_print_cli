//! Behavior-first tests for four-channel registry assembly and validation.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use slicer_config::{
    assemble_registry, HostChannels, ModuleDeclaration, RegistryLoadError, RegistryWarning,
};
use slicer_ir::config_schema::{ConfigFieldEntry, ConfigSchema, VectorScope};
use slicer_ir::resolved_config::{
    HostConfigKey, HostKeyMeta, HostRuntimeKey, ResolvedConfig, HOST_RUNTIME_KEYS,
};

fn field(field_type: &str) -> ConfigFieldEntry {
    ConfigFieldEntry {
        field_type: field_type.to_owned(),
        ..Default::default()
    }
}

fn field_with_default(field_type: &str, default: &str) -> ConfigFieldEntry {
    let mut entry = field(field_type);
    entry.default = Some(default.to_owned());
    entry
}

fn module(
    module_id: &str,
    fields: Vec<(&str, ConfigFieldEntry)>,
    claim_exclusive_group: Option<&str>,
) -> ModuleDeclaration {
    ModuleDeclaration {
        module_id: module_id.to_owned(),
        schema: ConfigSchema {
            entries: fields
                .into_iter()
                .map(|(key, entry)| (key.to_owned(), entry))
                .collect(),
        },
        claim_exclusive_group: claim_exclusive_group.map(str::to_owned),
    }
}

fn empty_host() -> HostChannels {
    HostChannels::from_parts(Vec::new(), Vec::new(), Vec::new())
}

// These are the seven manifests changed by packet 1's three declaration repairs.
// This targeted list is intentionally not a roster of registry keys; the census
// test derives the complete registry key set independently.
const REPAIRED_MANIFEST_NAMES: [&str; 7] = [
    "arachne-perimeters",
    "classic-perimeters",
    "gyroid-infill",
    "lightning-infill",
    "rectilinear-infill",
    "wave-overhangs",
    "traditional-support",
];

struct RepairedManifest {
    owner: String,
    module_id: String,
    schema: ConfigSchema,
}

fn repaired_manifest_paths() -> Vec<(String, PathBuf)> {
    let modules_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("modules/core-modules");
    REPAIRED_MANIFEST_NAMES
        .iter()
        .map(|name| {
            let owner = (*name).to_owned();
            let path = modules_dir.join(name).join(format!("{name}.toml"));
            assert!(
                path.is_file(),
                "repaired manifest {owner} is missing at {}",
                path.display()
            );
            (owner, path)
        })
        .collect()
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
        .unwrap_or_else(|| panic!("manifest {} has no string type for {key}", path.display()))
}

fn manifest_field_entry(value: &toml::Value, key: &str, path: &Path) -> ConfigFieldEntry {
    let mut entry = ConfigFieldEntry {
        field_type: manifest_field_type(value, key, path),
        ..Default::default()
    };
    let Some(field) = value.as_table() else {
        return entry;
    };

    entry.base_key = field.get("base_key").map(|base| {
        base.as_str()
            .unwrap_or_else(|| {
                panic!(
                    "manifest {} has non-string base_key for {key}",
                    path.display()
                )
            })
            .to_owned()
    });
    entry.values = field.get("values").map(|values| {
        values
            .as_array()
            .unwrap_or_else(|| panic!("manifest {} has non-array values for {key}", path.display()))
            .iter()
            .map(|value| {
                value
                    .as_str()
                    .unwrap_or_else(|| {
                        panic!(
                            "manifest {} has non-string enum value for {key}",
                            path.display()
                        )
                    })
                    .to_owned()
            })
            .collect()
    });
    entry
}

fn parse_repaired_manifests() -> Vec<RepairedManifest> {
    let manifests = repaired_manifest_paths()
        .into_iter()
        .map(|(owner, path)| {
            let text = fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
            let document: toml::Value = toml::from_str(&text)
                .unwrap_or_else(|error| panic!("cannot parse {}: {error}", path.display()));
            let module_id = document
                .get("module")
                .and_then(toml::Value::as_table)
                .and_then(|module| module.get("id"))
                .and_then(toml::Value::as_str)
                .unwrap_or_else(|| panic!("manifest {} has no module.id", path.display()))
                .to_owned();
            let schema = document
                .get("config")
                .and_then(toml::Value::as_table)
                .and_then(|config| config.get("schema"))
                .and_then(toml::Value::as_table)
                .unwrap_or_else(|| panic!("manifest {} has no config.schema", path.display()))
                .iter()
                .map(|(key, value)| (key.clone(), manifest_field_entry(value, key, &path)))
                .collect();
            RepairedManifest {
                owner,
                module_id,
                schema: ConfigSchema { entries: schema },
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(manifests.len(), REPAIRED_MANIFEST_NAMES.len());
    manifests
}

fn repaired_manifest<'a>(manifests: &'a [RepairedManifest], owner: &str) -> &'a RepairedManifest {
    manifests
        .iter()
        .find(|manifest| manifest.owner == owner)
        .unwrap_or_else(|| panic!("repaired manifest {owner} was not parsed"))
}

fn declared_owners(manifests: &[RepairedManifest], key: &str) -> BTreeSet<String> {
    let owners = manifests
        .iter()
        .filter(|manifest| manifest.schema.entries.contains_key(key))
        .map(|manifest| manifest.owner.clone())
        .collect::<BTreeSet<_>>();
    assert!(!owners.is_empty(), "no repaired manifest declares {key}");
    owners
}

fn repaired_field<'a>(manifest: &'a RepairedManifest, key: &str) -> &'a ConfigFieldEntry {
    manifest
        .schema
        .entries
        .get(key)
        .unwrap_or_else(|| panic!("{} does not declare {key}", manifest.owner))
}

fn parse_real_manifest(name: &str, keys: &[&str]) -> (ModuleDeclaration, toml::Value) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("modules/core-modules")
        .join(name)
        .join(format!("{name}.toml"));
    assert!(path.is_file(), "manifest {} is missing", path.display());
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    let document: toml::Value = toml::from_str(&text)
        .unwrap_or_else(|error| panic!("cannot parse {}: {error}", path.display()));
    let module_id = document
        .get("module")
        .and_then(toml::Value::as_table)
        .and_then(|module| module.get("id"))
        .and_then(toml::Value::as_str)
        .unwrap_or_else(|| panic!("manifest {} has no module.id", path.display()))
        .to_owned();
    let schema_table = document
        .get("config")
        .and_then(toml::Value::as_table)
        .and_then(|config| config.get("schema"))
        .and_then(toml::Value::as_table)
        .unwrap_or_else(|| panic!("manifest {} has no config.schema", path.display()));
    let schema = keys
        .iter()
        .map(|key| {
            let value = schema_table
                .get(*key)
                .unwrap_or_else(|| panic!("manifest {} does not declare {key}", path.display()));
            ((*key).to_owned(), manifest_field_entry(value, key, &path))
        })
        .collect();

    (
        ModuleDeclaration {
            module_id,
            schema: ConfigSchema { entries: schema },
            claim_exclusive_group: None,
        },
        document,
    )
}

fn manifest_numeric_default(document: &toml::Value, key: &str) -> Option<f64> {
    document
        .get("config")
        .and_then(toml::Value::as_table)
        .and_then(|config| config.get("schema"))
        .and_then(toml::Value::as_table)
        .and_then(|schema| schema.get(key))
        .and_then(toml::Value::as_table)
        .and_then(|field| field.get("default"))
        .and_then(toml::Value::as_float)
}

#[test]
fn repaired_conflicting_keys_agree_across_all_declarers() {
    let manifests = parse_repaired_manifests();
    let expected_bridge_owners = [
        "arachne-perimeters",
        "classic-perimeters",
        "gyroid-infill",
        "lightning-infill",
        "rectilinear-infill",
        "wave-overhangs",
    ]
    .into_iter()
    .map(String::from)
    .collect::<BTreeSet<_>>();
    let expected_initial_owners = [
        "arachne-perimeters",
        "classic-perimeters",
        "gyroid-infill",
        "lightning-infill",
        "rectilinear-infill",
    ]
    .into_iter()
    .map(String::from)
    .collect::<BTreeSet<_>>();
    let expected_support_owners = ["traditional-support"]
        .into_iter()
        .map(String::from)
        .collect::<BTreeSet<_>>();
    let expected_support_values = [
        "default",
        "grid",
        "snug",
        "organic",
        "tree_slim",
        "tree_strong",
        "tree_hybrid",
    ]
    .into_iter()
    .map(String::from)
    .collect::<Vec<_>>();

    assert_eq!(
        declared_owners(&manifests, "bridge_line_width"),
        expected_bridge_owners
    );
    assert_eq!(
        declared_owners(&manifests, "initial_layer_line_width"),
        expected_initial_owners
    );
    assert_eq!(
        declared_owners(&manifests, "support_style"),
        expected_support_owners
    );
    assert!(
        !repaired_manifest(&manifests, "wave-overhangs")
            .schema
            .entries
            .contains_key("initial_layer_line_width"),
        "wave-overhangs is bridge-only"
    );

    for owner in &expected_bridge_owners {
        let entry = repaired_field(repaired_manifest(&manifests, owner), "bridge_line_width");
        assert_eq!(entry.field_type, "float_or_percent", "bridge owner {owner}");
        assert_eq!(
            entry.base_key.as_deref(),
            Some("nozzle_diameter"),
            "bridge owner {owner}"
        );
    }
    for owner in &expected_initial_owners {
        let entry = repaired_field(
            repaired_manifest(&manifests, owner),
            "initial_layer_line_width",
        );
        assert_eq!(
            entry.field_type, "float_or_percent",
            "initial owner {owner}"
        );
        assert_eq!(
            entry.base_key.as_deref(),
            Some("nozzle_diameter"),
            "initial owner {owner}"
        );
    }

    let support_style = repaired_field(
        repaired_manifest(&manifests, "traditional-support"),
        "support_style",
    );
    assert_eq!(support_style.field_type, "enum");
    assert_eq!(
        support_style.values.as_ref(),
        Some(&expected_support_values)
    );

    let modules = manifests
        .iter()
        .map(|manifest| ModuleDeclaration {
            module_id: manifest.module_id.clone(),
            schema: manifest.schema.clone(),
            claim_exclusive_group: None,
        })
        .collect::<Vec<_>>();
    let outcome = assemble_registry(&modules, &empty_host()).unwrap_or_else(|error| {
        panic!("repaired real manifests must assemble without a type warning: {error:?}")
    });

    let bridge = outcome
        .registry
        .entry("bridge_line_width")
        .expect("assembled bridge declaration");
    assert_eq!(bridge.field_type, "float_or_percent");
    assert_eq!(bridge.base_key.as_deref(), Some("nozzle_diameter"));

    let initial = outcome
        .registry
        .entry("initial_layer_line_width")
        .expect("assembled initial-layer declaration");
    assert_eq!(initial.field_type, "float_or_percent");
    assert_eq!(initial.base_key.as_deref(), Some("nozzle_diameter"));

    let assembled_support_style = outcome
        .registry
        .entry("support_style")
        .expect("assembled support-style declaration");
    assert_eq!(assembled_support_style.field_type, "enum");
    assert_eq!(
        assembled_support_style.values.as_ref(),
        Some(&expected_support_values)
    );
}

#[test]
fn phase_b_support_line_width_declares_typed_nozzle_base() {
    let (module, document) = parse_real_manifest(
        "tree-support-planner",
        &["support_line_width", "nozzle_diameter"],
    );
    assert_eq!(
        manifest_numeric_default(&document, "support_line_width"),
        Some(0.0)
    );

    let module_field = module
        .schema
        .entries
        .get("support_line_width")
        .expect("support-line-width module declaration");
    assert_eq!(module_field.field_type, "float_or_percent");
    assert_eq!(module_field.base_key.as_deref(), Some("nozzle_diameter"));

    let outcome = assemble_registry(&[module], &HostChannels::from_live())
        .expect("real tree-support manifest must assemble");
    let entry = outcome
        .registry
        .entry("support_line_width")
        .expect("assembled support-line-width declaration");
    assert_eq!(entry.field_type, "float_or_percent");
    assert_eq!(entry.base_key.as_deref(), Some("nozzle_diameter"));
    assert_eq!(
        entry
            .default
            .as_deref()
            .and_then(|default| default.parse::<f64>().ok()),
        Some(0.0)
    );
}

#[test]
fn phase_b_speed_percent_family_declares_typed_outer_wall_base() {
    const SPEED_KEYS: [&str; 4] = [
        "overhang_1_4_speed",
        "overhang_2_4_speed",
        "overhang_3_4_speed",
        "overhang_4_4_speed",
    ];
    let (module, document) = parse_real_manifest(
        "overhang-classifier-default",
        &[
            "outer_wall_speed",
            "overhang_1_4_speed",
            "overhang_2_4_speed",
            "overhang_3_4_speed",
            "overhang_4_4_speed",
        ],
    );
    let host = HostChannels::from_live();
    let outcome = assemble_registry(std::slice::from_ref(&module), &host)
        .expect("real overhang manifest must assemble");

    for key in SPEED_KEYS {
        let module_entry = module
            .schema
            .entries
            .get(key)
            .expect("overhang module declaration");
        assert_eq!(module_entry.field_type, "float_or_percent", "module {key}");
        assert_eq!(
            module_entry.base_key.as_deref(),
            Some("outer_wall_speed"),
            "module {key} base"
        );
        assert_eq!(
            manifest_numeric_default(&document, key),
            Some(0.0),
            "module {key} default"
        );

        let host_row = host
            .speed_keys
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("host speed declaration {key}"));
        assert_eq!(
            host_row.meta.wire_type,
            Some("float_or_percent"),
            "host {key} wire type"
        );
        assert_eq!(
            host_row.meta.wire_type.unwrap_or(host_row.field_type),
            "float_or_percent",
            "effective host {key} wire type"
        );
        assert_eq!(
            host_row
                .default
                .as_deref()
                .and_then(|default| default.parse::<f64>().ok()),
            Some(0.0),
            "host {key} default"
        );

        let registry_entry = outcome
            .registry
            .entry(key)
            .expect("assembled overhang declaration");
        assert_eq!(
            registry_entry.field_type, "float_or_percent",
            "registry {key} type"
        );
        assert_eq!(
            registry_entry.base_key.as_deref(),
            Some("outer_wall_speed"),
            "registry {key} base"
        );
        assert_eq!(
            registry_entry
                .default
                .as_deref()
                .and_then(|default| default.parse::<f64>().ok()),
            Some(0.0),
            "registry {key} default"
        );
    }
}

fn host_key(key: &'static str, field_type: &'static str, default: &str) -> HostConfigKey {
    let mut row = ResolvedConfig::host_config_keys()
        .into_iter()
        .next()
        .expect("the live host channel has a seed row");
    row.key = key;
    row.field_type = field_type;
    row.default = Some(default.to_owned());
    row.meta = HostKeyMeta::NONE;
    row.denied_scopes = &[];
    row
}

fn runtime_key(
    key: &'static str,
    field_type: &'static str,
    default: Option<&'static str>,
) -> HostRuntimeKey {
    let mut row = HOST_RUNTIME_KEYS[0];
    row.key = key;
    row.field_type = field_type;
    row.default = default;
    row.meta = HostKeyMeta::NONE;
    row.selector = false;
    row.denied_scopes = &[];
    row
}

#[test]
fn default_precedence_host_then_alphabetical_first() {
    let alpha = module(
        "alpha-module",
        vec![("chosen", field_with_default("string", "alpha"))],
        None,
    );
    let beta = module(
        "beta-module",
        vec![("chosen", field_with_default("string", "beta"))],
        None,
    );

    let without_host = assemble_registry(&[beta.clone(), alpha.clone()], &empty_host())
        .expect("module-only defaults should reconcile");
    assert_eq!(
        without_host
            .registry
            .entry("chosen")
            .and_then(|entry| entry.default.as_deref()),
        Some("alpha")
    );

    let host = HostChannels::from_parts(
        vec![host_key("chosen", "string", "host")],
        Vec::new(),
        Vec::new(),
    );
    let with_host = assemble_registry(&[beta, alpha], &host).expect("host default should win");
    assert_eq!(
        with_host
            .registry
            .entry("chosen")
            .and_then(|entry| entry.default.as_deref()),
        Some("host")
    );
}

#[test]
fn claim_exclusive_divergent_default_emits_warning_naming_both_declarers() {
    let alpha = module(
        "alpha-module",
        vec![("wall_mode", field_with_default("string", "alpha"))],
        Some("wall-generator"),
    );
    let beta = module(
        "beta-module",
        vec![("wall_mode", field_with_default("string", "beta"))],
        Some("wall-generator"),
    );

    let outcome = assemble_registry(&[beta, alpha], &empty_host()).expect("claims can reconcile");
    assert!(outcome.warnings.iter().any(|warning| {
        matches!(
            warning,
            RegistryWarning::ClaimExclusiveDivergence {
                key,
                first_module,
                first_value,
                second_module,
                second_value,
            } if key == "wall_mode"
                && first_module == "alpha-module"
                && first_value == "alpha"
                && second_module == "beta-module"
                && second_value == "beta"
        )
    }));
}

#[test]
fn claim_exclusive_divergent_bounds_emit_warning_naming_both_declarers_and_values() {
    let mut alpha_field = field("float");
    alpha_field.min = Some(0.0);
    alpha_field.max = Some(10.0);
    let mut beta_field = field("float");
    beta_field.min = Some(2.0);
    beta_field.max = Some(8.0);

    let outcome = assemble_registry(
        &[
            module(
                "beta-module",
                vec![("bounded", beta_field)],
                Some("wall-generator"),
            ),
            module(
                "alpha-module",
                vec![("bounded", alpha_field)],
                Some("wall-generator"),
            ),
        ],
        &empty_host(),
    )
    .expect("claim-exclusive bounds can reconcile");
    assert!(outcome.warnings.iter().any(|warning| {
        matches!(
            warning,
            RegistryWarning::ClaimExclusiveBoundsDivergence {
                key,
                first_module,
                first_min,
                first_max,
                second_module,
                second_min,
                second_max,
            } if key == "bounded"
                && first_module == "alpha-module"
                && *first_min == Some(0.0)
                && *first_max == Some(10.0)
                && second_module == "beta-module"
                && *second_min == Some(2.0)
                && *second_max == Some(8.0)
        )
    }));
}

#[test]
fn bounds_intersection_reported_not_applied_silently() {
    let mut alpha_field = field("float");
    alpha_field.min = Some(0.0);
    alpha_field.max = Some(10.0);
    let mut beta_field = field("float");
    beta_field.min = Some(2.0);
    beta_field.max = Some(8.0);

    let outcome = assemble_registry(
        &[
            module("beta-module", vec![("bounded", beta_field)], None),
            module("alpha-module", vec![("bounded", alpha_field)], None),
        ],
        &empty_host(),
    )
    .expect("compatible bounds should reconcile");
    let entry = outcome.registry.entry("bounded").expect("bounded entry");
    assert_eq!(entry.min, Some(2.0));
    assert_eq!(entry.max, Some(8.0));
    assert!(outcome.warnings.iter().any(|warning| {
        matches!(
            warning,
            RegistryWarning::BoundsIntersection {
                key,
                effective_min,
                effective_max,
                declarers,
            } if key == "bounded"
                && *effective_min == Some(2.0)
                && *effective_max == Some(8.0)
                && declarers == &["alpha-module".to_owned(), "beta-module".to_owned()]
        )
    }));
}

#[test]
fn denied_scopes_union_across_declarers() {
    let mut alpha_field = field("string");
    alpha_field.denied_scopes = vec!["tool".to_owned(), "object".to_owned()];
    let mut beta_field = field("string");
    beta_field.denied_scopes = vec!["paint_semantic".to_owned()];

    let outcome = assemble_registry(
        &[
            module("beta-module", vec![("scoped", beta_field)], None),
            module("alpha-module", vec![("scoped", alpha_field)], None),
        ],
        &empty_host(),
    )
    .expect("known denied scopes should reconcile");
    assert_eq!(
        outcome
            .registry
            .entry("scoped")
            .expect("scoped entry")
            .denied_scopes,
        vec!["object", "paint_semantic", "tool"]
    );
}

#[test]
fn enum_domains_agree_and_reconcile() {
    let mut alpha_field = field("enum");
    alpha_field.values = Some(vec!["default".to_owned(), "alternate".to_owned()]);
    let mut beta_field = field("enum");
    beta_field.values = Some(vec!["default".to_owned(), "alternate".to_owned()]);

    let outcome = assemble_registry(
        &[
            module("beta-module", vec![("mode", beta_field)], None),
            module("alpha-module", vec![("mode", alpha_field)], None),
        ],
        &empty_host(),
    )
    .expect("equal enum domains should reconcile");
    assert_eq!(
        outcome
            .registry
            .entry("mode")
            .and_then(|entry| entry.values.clone()),
        Some(vec!["default".to_owned(), "alternate".to_owned()])
    );
}

#[test]
fn ui_metadata_is_advisory_with_host_then_alphabetical_precedence() {
    let mut host = host_key("labelled", "string", "host");
    let mut host_meta = HostKeyMeta::NONE;
    host_meta.display = Some("Host label");
    host_meta.group = Some("Host group");
    host.meta = host_meta;

    let mut alpha_field = field("string");
    alpha_field.display = Some("Alpha label".to_owned());
    alpha_field.group = Some("Alpha group".to_owned());
    let mut beta_field = field("string");
    beta_field.display = Some("Beta label".to_owned());
    beta_field.group = Some("Beta group".to_owned());

    let outcome = assemble_registry(
        &[
            module("beta-module", vec![("labelled", beta_field)], None),
            module("alpha-module", vec![("labelled", alpha_field)], None),
        ],
        &HostChannels::from_parts(vec![host], Vec::new(), Vec::new()),
    )
    .expect("metadata does not conflict");
    let entry = outcome.registry.entry("labelled").expect("labelled entry");
    assert_eq!(entry.host_meta, Some(host_meta));
    assert_eq!(
        entry
            .module_meta
            .as_ref()
            .and_then(|metadata| metadata.display.as_deref()),
        Some("Alpha label")
    );
    assert_eq!(
        entry
            .module_meta
            .as_ref()
            .and_then(|metadata| metadata.group.as_deref()),
        Some("Alpha group")
    );
}

#[test]
fn module_default_for_host_owned_key_documented_with_warning() {
    let host = HostChannels::from_parts(
        vec![host_key("host_owned", "string", "host")],
        Vec::new(),
        Vec::new(),
    );
    let module = module(
        "module-default",
        vec![("host_owned", field_with_default("string", "module"))],
        None,
    );

    let outcome = assemble_registry(&[module], &host).expect("host-owned default is non-fatal");
    assert_eq!(
        outcome
            .registry
            .entry("host_owned")
            .and_then(|entry| entry.default.as_deref()),
        Some("host")
    );
    assert!(outcome.warnings.iter().any(|warning| {
        matches!(
            warning,
            RegistryWarning::ModuleDefaultForHostKey { key, module_id }
                if key == "host_owned" && module_id == "module-default"
        )
    }));
}

#[test]
fn absent_host_default_remains_absent_when_module_supplies_default() {
    let mut host_row = host_key("host_owned_without_default", "string", "unused");
    host_row.default = None;
    let host = HostChannels::from_parts(vec![host_row], Vec::new(), Vec::new());
    let module = module(
        "module-default",
        vec![(
            "host_owned_without_default",
            field_with_default("string", "module"),
        )],
        None,
    );

    let outcome = assemble_registry(&[module], &host).expect("host-owned default is non-fatal");
    let entry = outcome
        .registry
        .entry("host_owned_without_default")
        .expect("host-owned entry with absent default");
    assert_eq!(entry.default, None);
    assert!(outcome.warnings.iter().any(|warning| {
        matches!(
            warning,
            RegistryWarning::ModuleDefaultForHostKey { key, module_id }
                if key == "host_owned_without_default" && module_id == "module-default"
        )
    }));
}

#[test]
fn provenance_names_every_contributor() {
    let host = host_key("all_sources", "float", "host");
    let speed = host_key("all_sources", "float", "speed");
    let runtime = runtime_key("all_sources", "float", Some("runtime"));
    let modules = vec![
        module("beta-module", vec![("all_sources", field("float"))], None),
        module("alpha-module", vec![("all_sources", field("float"))], None),
    ];
    let channels = HostChannels::from_parts(vec![host], vec![speed], vec![runtime]);

    let outcome = assemble_registry(&modules, &channels).expect("all channels agree");
    assert_eq!(
        outcome
            .registry
            .entry("all_sources")
            .expect("all-source entry")
            .provenance,
        vec![
            "alpha-module".to_owned(),
            "beta-module".to_owned(),
            "host".to_owned(),
            "runtime".to_owned(),
            "speed".to_owned(),
        ]
    );
}

/// Claim selection cannot shrink the registry-driven CONFIG_BLOCK (packet-06
/// AC-4). This projection fixture includes keys from two declarers; the
/// runtime wedge canary checks the claim-losing case against a real plan.
#[test]
fn config_block_map_projects_all_registered_declarers() {
    let host = host_key("host_owned", "float", "0.5");
    let modules = vec![
        module(
            "alpha-module",
            vec![
                ("alpha_key", field_with_default("float", "1")),
                ("shared_key", field_with_default("float", "2")),
            ],
            None,
        ),
        module(
            "beta-module",
            vec![
                ("beta_key", field_with_default("float", "3")),
                ("shared_key", field_with_default("float", "2")),
            ],
            None,
        ),
    ];
    let channels = HostChannels::from_parts(vec![host], Vec::new(), Vec::new());
    let registry = assemble_registry(&modules, &channels)
        .expect("distinct keys with defaults are non-fatal")
        .registry;

    // The resolution-side effective map is seeded the way the default run
    // resolves it: non-typed registry defaults land in `extensions`.
    let mut resolved = ResolvedConfig::default();
    for key in ["alpha_key", "beta_key", "shared_key", "host_owned"] {
        resolved.extensions.insert(
            key.to_owned(),
            slicer_ir::ConfigValue::Float(
                registry
                    .entry(key)
                    .and_then(|entry| entry.default.as_deref())
                    .and_then(|value| value.parse::<f64>().ok())
                    .expect("fixture default parses"),
            ),
        );
    }

    let projected = registry.config_block_map(&resolved);

    assert!(
        projected.contains_key("alpha_key"),
        "a live module's key must be projected"
    );
    assert!(
        projected.contains_key("shared_key"),
        "a key declared by a live module and a dropped one must be projected"
    );
    assert!(
        projected.contains_key("host_owned"),
        "a registered host-channel key must be projected"
    );
    assert!(
        projected.contains_key("beta_key"),
        "the second declarer's registered key must remain in the emitted block"
    );
}

#[test]
fn runtime_selector_flag_reaches_registry_entry_and_wall_generator_denials_are_retained() {
    let outcome = assemble_registry(&[], &HostChannels::from_live())
        .expect("the authored wall-generator selector is structurally valid");
    let entry = outcome
        .registry
        .entry("wall_generator")
        .expect("runtime selector entry");
    assert!(entry.selector);
    assert_eq!(entry.default.as_deref(), Some("classic"));
    assert_eq!(
        entry.denied_scopes,
        vec![
            "object",
            "layer_range",
            "modifier",
            "paint_semantic",
            "extruder",
            "tool"
        ]
    );
}

#[test]
fn selector_validation_accepts_wall_generator_host_row() {
    let outcome = assemble_registry(&[], &HostChannels::from_live());
    assert!(
        outcome.is_ok(),
        "wall_generator's six denials must permit loading"
    );
    let registry = outcome.expect("validated wall-generator host row").registry;
    assert_eq!(
        registry.entry("wall_generator").map(|entry| entry.selector),
        Some(true)
    );
}

#[test]
fn base_key_is_retained_after_valid_assembly() {
    let mut width = field("float_or_percent");
    width.base_key = Some("nozzle_diameter".to_owned());
    let nozzle = field("float");
    let outcome = assemble_registry(
        &[module(
            "width-module",
            vec![("width", width), ("nozzle_diameter", nozzle)],
            None,
        )],
        &empty_host(),
    )
    .expect("valid base metadata should assemble");
    assert_eq!(
        outcome
            .registry
            .entry("width")
            .and_then(|entry| entry.base_key.as_deref()),
        Some("nozzle_diameter")
    );
}

#[test]
fn type_disagreement_is_a_load_error() {
    let error = assemble_registry(
        &[
            module("beta-module", vec![("conflict", field("string"))], None),
            module("alpha-module", vec![("conflict", field("bool"))], None),
        ],
        &empty_host(),
    )
    .expect_err("different field types must be rejected");
    match error {
        RegistryLoadError::TypeDisagreement { key, declarers } => {
            assert_eq!(key, "conflict");
            assert_eq!(
                declarers,
                vec!["alpha-module".to_owned(), "beta-module".to_owned()]
            );
        }
        other => panic!("unexpected load error: {other:?}"),
    }
}

#[test]
fn enum_domain_disagreement_is_a_load_error() {
    let mut alpha_field = field("enum");
    alpha_field.values = Some(vec!["a".to_owned(), "b".to_owned()]);
    let mut beta_field = field("enum");
    beta_field.values = Some(vec!["a".to_owned(), "c".to_owned()]);
    let error = assemble_registry(
        &[
            module("beta-module", vec![("enum_conflict", beta_field)], None),
            module("alpha-module", vec![("enum_conflict", alpha_field)], None),
        ],
        &empty_host(),
    )
    .expect_err("different enum domains must be rejected");
    match error {
        RegistryLoadError::EnumDomainDisagreement { key, declarers } => {
            assert_eq!(key, "enum_conflict");
            assert_eq!(
                declarers,
                vec!["alpha-module".to_owned(), "beta-module".to_owned()]
            );
        }
        other => panic!("unexpected load error: {other:?}"),
    }
}

#[test]
fn selector_marked_per_region_statable_key_is_a_load_error() {
    let mut selector = field("string");
    selector.selector = true;
    let error = assemble_registry(
        &[module(
            "selector-module",
            vec![("bad_selector", selector)],
            None,
        )],
        &empty_host(),
    )
    .expect_err("an empty selector denial policy leaves every region statable");
    assert_eq!(
        error,
        RegistryLoadError::SelectorStatablePerRegion {
            key: "bad_selector".to_owned()
        }
    );
}

#[test]
fn base_key_missing_is_a_load_error() {
    let mut dependent = field("float_or_percent");
    dependent.base_key = Some("missing_base".to_owned());
    let error = assemble_registry(
        &[module(
            "dependent-module",
            vec![("dependent", dependent)],
            None,
        )],
        &empty_host(),
    )
    .expect_err("an undeclared base key must be rejected");
    assert_eq!(
        error,
        RegistryLoadError::BaseKeyMissing {
            key: "dependent".to_owned(),
            base: "missing_base".to_owned(),
        }
    );
}

#[test]
fn base_key_not_percent_compatible_is_a_load_error() {
    let mut dependent = field("float_or_percent");
    dependent.base_key = Some("text_base".to_owned());
    let error = assemble_registry(
        &[module(
            "dependent-module",
            vec![("dependent", dependent), ("text_base", field("string"))],
            None,
        )],
        &empty_host(),
    )
    .expect_err("a string cannot supply a percent base");
    assert_eq!(
        error,
        RegistryLoadError::BaseKeyNotPercentCompatible {
            key: "dependent".to_owned(),
            base: "text_base".to_owned(),
        }
    );
}

#[test]
fn base_key_cycle_is_a_load_error() {
    let mut first = field("float_or_percent");
    first.base_key = Some("second".to_owned());
    let mut second = field("float_or_percent");
    second.base_key = Some("first".to_owned());
    let error = assemble_registry(
        &[module(
            "cycle-module",
            vec![("first", first), ("second", second)],
            None,
        )],
        &empty_host(),
    )
    .expect_err("cyclic bases must be rejected");
    assert_eq!(
        error,
        RegistryLoadError::BaseKeyCycle {
            key: "first".to_owned(),
            base: "second".to_owned(),
        }
    );
}

#[test]
fn unknown_denied_scope_is_a_load_error() {
    let mut field_with_unknown_scope = field("string");
    field_with_unknown_scope.denied_scopes = vec!["galaxy".to_owned()];
    let error = assemble_registry(
        &[module(
            "scope-module",
            vec![("scoped", field_with_unknown_scope)],
            None,
        )],
        &empty_host(),
    )
    .expect_err("unknown denied scopes must be rejected");
    assert_eq!(
        error,
        RegistryLoadError::UnknownDeniedScope {
            key: "scoped".to_owned(),
            scope: "galaxy".to_owned(),
        }
    );
}

// ── ADR-0075: `vector_scope` reconciliation ────────────────────────────────

fn vector_field(field_type: &str, vector_scope: VectorScope) -> ConfigFieldEntry {
    let mut entry = field(field_type);
    entry.vector_scope = vector_scope;
    entry
}

#[test]
fn vector_scope_disagreement_is_fatal() {
    // Module against module, in either discovery order.
    let alpha = module(
        "alpha-module",
        vec![("per_index", vector_field("float", VectorScope::Tool))],
        None,
    );
    let beta = module(
        "beta-module",
        vec![("per_index", vector_field("float", VectorScope::Extruder))],
        None,
    );
    for order in [[alpha.clone(), beta.clone()], [beta.clone(), alpha.clone()]] {
        let error = assemble_registry(&order, &empty_host())
            .expect_err("two stated axes must not reconcile");
        assert_eq!(
            error,
            RegistryLoadError::VectorScopeDisagreement {
                key: "per_index".to_owned(),
                first_provenance: "alpha-module".to_owned(),
                first: VectorScope::Tool,
                second_provenance: "beta-module".to_owned(),
                second: VectorScope::Extruder,
            }
        );
    }

    // Module against a live host row that states an axis.
    let error = assemble_registry(
        &[module(
            "alpha-module",
            vec![("nozzle_diameter", vector_field("float", VectorScope::Tool))],
            None,
        )],
        &HostChannels::from_live(),
    )
    .expect_err("a module must not move the host nozzle axis");
    assert_eq!(
        error,
        RegistryLoadError::VectorScopeDisagreement {
            key: "nozzle_diameter".to_owned(),
            first_provenance: "runtime".to_owned(),
            first: VectorScope::Extruder,
            second_provenance: "alpha-module".to_owned(),
            second: VectorScope::Tool,
        }
    );

    // A host row's `none` is authoritative too: a module cannot turn a
    // normal/stealth pair into a per-extruder vector.
    let error = assemble_registry(
        &[module(
            "alpha-module",
            vec![(
                "machine_max_speed_x",
                vector_field("float", VectorScope::Extruder),
            )],
            None,
        )],
        &HostChannels::from_parts(
            vec![host_key("machine_max_speed_x", "float", "500")],
            Vec::new(),
            Vec::new(),
        ),
    )
    .expect_err("a module must not give a host scalar an axis");
    assert_eq!(
        error,
        RegistryLoadError::VectorScopeDisagreement {
            key: "machine_max_speed_x".to_owned(),
            first_provenance: "host".to_owned(),
            first: VectorScope::None,
            second_provenance: "alpha-module".to_owned(),
            second: VectorScope::Extruder,
        }
    );
}

#[test]
fn vector_scope_unstated_declarers_take_the_stated_axis() {
    let stated = module(
        "beta-module",
        vec![("per_index", vector_field("float", VectorScope::Tool))],
        None,
    );
    let unstated = module("alpha-module", vec![("per_index", field("float"))], None);
    let outcome = assemble_registry(&[stated, unstated], &empty_host())
        .expect("an unstated axis does not disagree");
    assert_eq!(
        outcome
            .registry
            .entry("per_index")
            .expect("per_index reconciled")
            .vector_scope,
        VectorScope::Tool
    );

    let outcome = assemble_registry(
        &[module(
            "alpha-module",
            vec![("nozzle_diameter", field("float"))],
            None,
        )],
        &HostChannels::from_live(),
    )
    .expect("an unstated module axis takes the host axis");
    assert_eq!(
        outcome
            .registry
            .entry("nozzle_diameter")
            .expect("nozzle_diameter reconciled")
            .vector_scope,
        VectorScope::Extruder
    );
}

#[test]
fn live_host_channels_carry_the_adr_0075_vector_axes() {
    let channels = HostChannels::from_live();
    for key in ["nozzle_diameter", "filament_map"] {
        assert!(
            channels.runtime_keys.iter().any(|row| row.key == key),
            "{key} must be a live host runtime row"
        );
    }
    let registry = assemble_registry(&[], &channels)
        .expect("live host channels assemble")
        .registry;
    let keys_with = |axis: VectorScope| {
        registry
            .keys()
            .filter(|key| registry.entry(key).expect("listed key").vector_scope == axis)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        keys_with(VectorScope::Tool),
        [
            // P38 + P78 (packet 70): the 12 per-filament plate-temperature vectors.
            "cool_plate_temp",
            "cool_plate_temp_initial_layer",
            "eng_plate_temp",
            "eng_plate_temp_initial_layer",
            "filament_density",
            "filament_diameter",
            "filament_flow_ratio",
            "filament_flush_temp",
            "filament_flush_volumetric_speed",
            "filament_max_volumetric_speed",
            "hot_plate_temp",
            "hot_plate_temp_initial_layer",
            "idle_temperature",
            "long_retractions_when_cut",
            "nozzle_temperature_range_high",
            // Packet orca-feature-gaps_69: per-tool filament hardness requirement.
            "required_nozzle_HRC",
            // Packet orca-feature-gaps_23: per-tool wipe & cut/EC distance keys.
            "retract_after_wipe",
            "retraction_distances_when_cut",
            "retraction_distances_when_ec",
            "supertack_plate_temp",
            "supertack_plate_temp_initial_layer",
            "textured_cool_plate_temp",
            "textured_cool_plate_temp_initial_layer",
            "textured_plate_temp",
            "textured_plate_temp_initial_layer",
        ]
    );
    assert_eq!(
        keys_with(VectorScope::Extruder),
        [
            // Packet orca-feature-gaps_35: ten per-extruder acceleration keys.
            // Packet orca-feature-gaps_38: nine per-extruder jerk / JD keys.
            "bridge_acceleration",
            "default_acceleration",
            "default_jerk",
            "default_junction_deviation",
            "deretraction_speed",
            "enable_pressure_advance",
            // Packet 68: per-extruder XY offset.
            "extruder_offset",
            "infill_jerk",
            "initial_layer_acceleration",
            "initial_layer_jerk",
            "initial_layer_travel_acceleration",
            "initial_layer_travel_jerk",
            "inner_wall_acceleration",
            "inner_wall_jerk",
            "internal_solid_infill_acceleration",
            "nozzle_diameter",
            // Packet orca-feature-gaps_69: per-extruder nozzle material.
            "nozzle_type",
            "outer_wall_acceleration",
            "outer_wall_jerk",
            "pressure_advance",
            "retract_before_wipe",
            "retract_length",
            "retract_length_toolchange",
            "retract_lift_above",
            "retract_lift_below",
            "retract_lift_enforce",
            "retract_restart_extra",
            "retract_restart_extra_toolchange",
            "retract_when_changing_layer",
            "retraction_minimum_travel",
            "sparse_infill_acceleration",
            "top_surface_acceleration",
            "top_surface_jerk",
            "travel_acceleration",
            "travel_jerk",
            "travel_slope",
            "wipe",
            "wipe_distance",
            "z_hop_types",
        ]
    );
    let machine_pairs = registry
        .keys()
        .filter(|key| key.starts_with("machine_max_"))
        .count();
    assert!(
        machine_pairs >= 10,
        "the machine_max_* pairs must be present"
    );

    let nozzle = registry.entry("nozzle_diameter").expect("nozzle_diameter");
    assert_eq!(nozzle.field_type, "float");
    assert_eq!(nozzle.default.as_deref(), Some("0.4"));
    assert_eq!((nozzle.min, nozzle.max), (Some(0.01), Some(2.0)));
    assert_eq!(
        nozzle.denied_scopes,
        ["object", "layer_range", "modifier", "paint_semantic"]
    );

    let map = registry.entry("filament_map").expect("filament_map");
    assert_eq!(map.field_type, "int-list");
    assert_eq!(map.default, None);
    assert_eq!(map.vector_scope, VectorScope::None);
    assert_eq!(
        map.denied_scopes,
        [
            "object",
            "layer_range",
            "modifier",
            "paint_semantic",
            "extruder",
            "tool"
        ]
    );
}

/// Packet 66 (P92) AC-8: `machine-gcode-emit.toml` and `part-cooling.toml`
/// both declare `auxiliary_fan` with identical `type = "bool"`, `default =
/// false`, `vector_scope = "none"`; `assemble_registry` reconciles the shared
/// declaration instead of raising a type or vector-scope disagreement.
#[test]
fn shared_auxiliary_fan_reconciles() {
    fn manifest_declaration(name: &str) -> ModuleDeclaration {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join("modules/core-modules")
            .join(name)
            .join(format!("{name}.toml"));
        let text = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
        let document: toml::Value = toml::from_str(&text)
            .unwrap_or_else(|error| panic!("cannot parse {}: {error}", path.display()));
        let module_id = document
            .get("module")
            .and_then(toml::Value::as_table)
            .and_then(|module| module.get("id"))
            .and_then(toml::Value::as_str)
            .unwrap_or_else(|| panic!("manifest {} has no module.id", path.display()))
            .to_owned();
        let entry = document
            .get("config")
            .and_then(toml::Value::as_table)
            .and_then(|config| config.get("schema"))
            .and_then(toml::Value::as_table)
            .and_then(|schema| schema.get("auxiliary_fan"))
            .and_then(toml::Value::as_table)
            .unwrap_or_else(|| panic!("manifest {} has no auxiliary_fan", path.display()));
        let field_type = entry
            .get("type")
            .and_then(toml::Value::as_str)
            .expect("auxiliary_fan type")
            .to_owned();
        let default = entry
            .get("default")
            .and_then(toml::Value::as_bool)
            .expect("auxiliary_fan default")
            .to_string();
        // An omitted manifest `vector_scope` parses as `"none"` (see
        // `crates/slicer-scheduler/src/manifest.rs` schema parsing).
        let vector_scope = match entry
            .get("vector_scope")
            .and_then(toml::Value::as_str)
            .unwrap_or("none")
        {
            "none" => VectorScope::None,
            "tool" => VectorScope::Tool,
            "extruder" => VectorScope::Extruder,
            other => panic!("unknown vector_scope {other:?} for auxiliary_fan"),
        };
        let denied_scopes = entry
            .get("denied_scopes")
            .map(|scopes| {
                scopes
                    .as_array()
                    .expect("denied_scopes array")
                    .iter()
                    .map(|scope| {
                        scope
                            .as_str()
                            .expect("denied_scopes entry string")
                            .to_owned()
                    })
                    .collect()
            })
            .unwrap_or_default();
        ModuleDeclaration {
            module_id,
            schema: ConfigSchema {
                entries: std::collections::BTreeMap::from([(
                    "auxiliary_fan".to_owned(),
                    ConfigFieldEntry {
                        field_type,
                        default: Some(default),
                        denied_scopes,
                        vector_scope,
                        ..Default::default()
                    },
                )]),
            },
            claim_exclusive_group: None,
        }
    }

    let machine = manifest_declaration("machine-gcode-emit");
    let cooling = manifest_declaration("part-cooling");
    let outcome = assemble_registry(&[machine, cooling], &empty_host())
        .expect("identical auxiliary_fan declarations must reconcile");
    let entry = outcome
        .registry
        .entry("auxiliary_fan")
        .expect("auxiliary_fan must be registered");
    assert_eq!(entry.field_type, "bool");
    assert_eq!(entry.default.as_deref(), Some("false"));
    assert_eq!(entry.vector_scope, VectorScope::None);
    assert_eq!(
        entry.denied_scopes,
        [
            "object",
            "layer_range",
            "modifier",
            "paint_semantic",
            "extruder",
            "tool"
        ]
    );
}

/// Packet 03 AC-2: `machine-gcode-emit.toml` and `wipe-tower.toml` co-declare
/// `enable_tower_interface_features` with identical type/default/vector_scope/
/// denied scopes so `assemble_registry` reconciles both declarations.
#[test]
fn shared_enable_tower_interface_features_reconciles() {
    fn interface_gate_declaration(name: &str) -> ModuleDeclaration {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join("modules/core-modules")
            .join(name)
            .join(format!("{name}.toml"));
        let text = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
        let document: toml::Value = toml::from_str(&text)
            .unwrap_or_else(|error| panic!("cannot parse {}: {error}", path.display()));
        let module_id = document
            .get("module")
            .and_then(toml::Value::as_table)
            .and_then(|module| module.get("id"))
            .and_then(toml::Value::as_str)
            .unwrap_or_else(|| panic!("manifest {} has no module.id", path.display()))
            .to_owned();
        let entry = document
            .get("config")
            .and_then(toml::Value::as_table)
            .and_then(|config| config.get("schema"))
            .and_then(toml::Value::as_table)
            .and_then(|schema| schema.get("enable_tower_interface_features"))
            .and_then(toml::Value::as_table)
            .unwrap_or_else(|| {
                panic!(
                    "manifest {} has no enable_tower_interface_features schema entry",
                    path.display()
                )
            });
        let field_type = entry
            .get("type")
            .and_then(toml::Value::as_str)
            .expect("enable_tower_interface_features type")
            .to_owned();
        let default = entry
            .get("default")
            .and_then(toml::Value::as_bool)
            .expect("enable_tower_interface_features default")
            .to_string();
        let vector_scope = match entry
            .get("vector_scope")
            .and_then(toml::Value::as_str)
            .unwrap_or("none")
        {
            "none" => VectorScope::None,
            "tool" => VectorScope::Tool,
            "extruder" => VectorScope::Extruder,
            other => panic!("unknown vector_scope {other:?} for enable_tower_interface_features"),
        };
        let denied_scopes = entry
            .get("denied_scopes")
            .and_then(toml::Value::as_array)
            .expect("enable_tower_interface_features denied_scopes")
            .iter()
            .map(|scope| {
                scope
                    .as_str()
                    .expect("denied_scopes entry string")
                    .to_owned()
            })
            .collect();
        ModuleDeclaration {
            module_id,
            schema: ConfigSchema {
                entries: std::collections::BTreeMap::from([(
                    "enable_tower_interface_features".to_owned(),
                    ConfigFieldEntry {
                        field_type,
                        default: Some(default),
                        denied_scopes,
                        vector_scope,
                        ..Default::default()
                    },
                )]),
            },
            claim_exclusive_group: None,
        }
    }

    let wipe = interface_gate_declaration("wipe-tower");
    let emit = interface_gate_declaration("machine-gcode-emit");
    let outcome = assemble_registry(&[wipe, emit], &empty_host())
        .expect("identical enable_tower_interface_features declarations must reconcile");
    let entry = outcome
        .registry
        .entry("enable_tower_interface_features")
        .expect("enable_tower_interface_features must be registered");
    assert_eq!(entry.field_type, "bool");
    assert_eq!(entry.default.as_deref(), Some("false"));
    assert_eq!(entry.vector_scope, VectorScope::None);
    assert_eq!(
        entry.denied_scopes,
        [
            "object",
            "layer_range",
            "modifier",
            "paint_semantic",
            "extruder",
            "tool"
        ]
    );
}

#[test]
fn selector_statable_per_extruder_is_rejected() {
    let mut selector = field("string");
    selector.selector = true;
    selector.denied_scopes = [
        "object",
        "layer_range",
        "modifier",
        "paint_semantic",
        "tool",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    let error = assemble_registry(
        &[module("selector-module", vec![("pick", selector)], None)],
        &empty_host(),
    )
    .expect_err("a selector statable per extruder must be rejected");
    assert_eq!(
        error,
        RegistryLoadError::SelectorStatablePerRegion {
            key: "pick".to_owned(),
        }
    );
}

/// Packet `orca-feature-gaps_73` AC-1: the three P94 top-surface expansion
/// keys reconcile across the live host channel and the two perimeter manifests
/// that co-declare the subset they read, with canonical types/defaults/bounds,
/// `SCOPE_PRINT`, empty denied scopes, `VectorScope::None`, emitted in
/// `CONFIG_BLOCK`, and zero `ModuleDefaultForHostKey` warnings.
#[test]
fn top_surface_expansion_keys_reconcile() {
    let keys = [
        "top_surface_expansion",
        "top_surface_expansion_margin",
        "top_surface_expansion_direction",
    ];
    let module_keys = ["top_shell_layers", "top_surface_expansion"];
    let (classic, _) = parse_real_manifest("classic-perimeters", &module_keys);
    let (arachne, _) = parse_real_manifest("arachne-perimeters", &module_keys);
    let outcome = assemble_registry(&[classic, arachne], &HostChannels::from_live())
        .expect("P94 declarations reconcile across host and perimeter manifests");

    let warnings: Vec<_> = outcome
        .warnings
        .iter()
        .filter(|warning| match warning {
            RegistryWarning::ModuleDefaultForHostKey { key, .. } => keys.contains(&key.as_str()),
            _ => false,
        })
        .collect();
    assert!(
        warnings.is_empty(),
        "P94 host keys must not trigger ModuleDefaultForHostKey: {warnings:?}"
    );

    for key in keys {
        let row = HOST_RUNTIME_KEYS
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
        assert_eq!(row.scope, slicer_ir::resolved_config::SCOPE_PRINT);
        assert_eq!(row.scope, "print");
        assert!(row.denied_scopes.is_empty());
        assert_eq!(row.vector_scope, VectorScope::None);
        assert!(!row.selector);
        assert!(!row.meta.omit_from_config_block);
    }

    let expansion = outcome
        .registry
        .entry("top_surface_expansion")
        .expect("top_surface_expansion registered");
    assert_eq!(expansion.field_type, "float");
    assert_eq!(expansion.default.as_deref(), Some("0.0"));
    assert_eq!(expansion.min, Some(0.0));
    assert_eq!(expansion.max, None);
    assert_eq!(expansion.denied_scopes, Vec::<String>::new());
    assert_eq!(expansion.vector_scope, VectorScope::None);
    assert!(!expansion.omit_from_config_block);

    let margin = outcome
        .registry
        .entry("top_surface_expansion_margin")
        .expect("top_surface_expansion_margin registered");
    assert_eq!(margin.field_type, "float");
    assert_eq!(margin.default.as_deref(), Some("0.0"));
    assert_eq!(margin.min, Some(0.0));
    assert_eq!(margin.max, Some(10.0));
    assert_eq!(margin.denied_scopes, Vec::<String>::new());
    assert_eq!(margin.vector_scope, VectorScope::None);
    assert!(!margin.omit_from_config_block);

    let direction = outcome
        .registry
        .entry("top_surface_expansion_direction")
        .expect("top_surface_expansion_direction registered");
    assert_eq!(direction.field_type, "enum");
    assert_eq!(direction.default.as_deref(), Some("inward_and_outward"));
    assert_eq!(
        direction.values,
        Some(vec![
            "inward_and_outward".to_owned(),
            "inward".to_owned(),
            "outward".to_owned(),
        ])
    );
    assert_eq!(direction.denied_scopes, Vec::<String>::new());
    assert_eq!(direction.vector_scope, VectorScope::None);
    assert!(!direction.omit_from_config_block);
}

// ── Packet 67: shared MMU/SEMM manifest declarations reconcile ─────────────

fn manifest_field_entry_with_metadata(
    value: &toml::Value,
    key: &str,
    path: &Path,
) -> ConfigFieldEntry {
    let mut entry = manifest_field_entry(value, key, path);
    let Some(field) = value.as_table() else {
        return entry;
    };
    entry.default = field.get("default").map(|default| match default {
        toml::Value::String(text) => text.clone(),
        toml::Value::Integer(number) => number.to_string(),
        toml::Value::Float(number) => number.to_string(),
        toml::Value::Boolean(flag) => flag.to_string(),
        other => panic!(
            "manifest {} has unsupported default shape for {key}: {other:?}",
            path.display()
        ),
    });
    let as_number = |number: &toml::Value| match number {
        toml::Value::Float(value) => Some(*value),
        toml::Value::Integer(value) => Some(*value as f64),
        _ => None,
    };
    entry.min = field.get("min").and_then(as_number);
    entry.max = field.get("max").and_then(as_number);
    entry.vector_scope = match field
        .get("vector_scope")
        .and_then(toml::Value::as_str)
        .unwrap_or("none")
    {
        "none" => VectorScope::None,
        "tool" => VectorScope::Tool,
        "extruder" => VectorScope::Extruder,
        other => panic!(
            "manifest {} has unknown vector_scope {other} for {key}",
            path.display()
        ),
    };
    entry.denied_scopes = field
        .get("denied_scopes")
        .and_then(toml::Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| {
                    item.as_str()
                        .unwrap_or_else(|| {
                            panic!(
                                "manifest {} has non-string denied_scopes for {key}",
                                path.display()
                            )
                        })
                        .to_owned()
                })
                .collect()
        })
        .unwrap_or_default();
    entry
}

fn parse_full_real_manifest(name: &str, keys: &[&str]) -> ModuleDeclaration {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("modules/core-modules")
        .join(name)
        .join(format!("{name}.toml"));
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    let document: toml::Value = toml::from_str(&text)
        .unwrap_or_else(|error| panic!("cannot parse {}: {error}", path.display()));
    let module_id = document
        .get("module")
        .and_then(toml::Value::as_table)
        .and_then(|module| module.get("id"))
        .and_then(toml::Value::as_str)
        .unwrap_or_else(|| panic!("manifest {} has no module.id", path.display()))
        .to_owned();
    let schema_table = document
        .get("config")
        .and_then(toml::Value::as_table)
        .and_then(|config| config.get("schema"))
        .and_then(toml::Value::as_table)
        .unwrap_or_else(|| panic!("manifest {} has no config.schema", path.display()));
    let schema = keys
        .iter()
        .map(|key| {
            let value = schema_table
                .get(*key)
                .unwrap_or_else(|| panic!("manifest {} does not declare {key}", path.display()));
            (
                (*key).to_owned(),
                manifest_field_entry_with_metadata(value, key, &path),
            )
        })
        .collect();
    ModuleDeclaration {
        module_id,
        schema: ConfigSchema { entries: schema },
        claim_exclusive_group: None,
    }
}

/// Packet 67 AC-1: the shared declarations (`single_extruder_multi_material`,
/// `enable_filament_ramming`, `wipe_tower_x`, `prime_tower_width`, and the
/// no-default host keys `line_width`, `travel_speed`) reconcile cleanly across
/// `wipe-tower` and `machine-gcode-emit` with zero new
/// `RegistryWarning::ModuleDefaultForHostKey` warnings, and the ADR-0075
/// vector scopes survive assembly.
#[test]
fn packet67_shared_mmu_declarations_reconcile_without_host_default_warnings() {
    let wipe = parse_full_real_manifest(
        "wipe-tower",
        &[
            "single_extruder_multi_material",
            "enable_filament_ramming",
            "wipe_tower_x",
            "prime_tower_width",
            "line_width",
            "filament_ramming_parameters",
            "filament_multitool_ramming",
            "filament_multitool_ramming_volume",
            "filament_multitool_ramming_flow",
            "extruder_printable_area",
            "extruder_printable_height",
            "filament_minimal_purge_on_wipe_tower",
        ],
    );
    let emit = parse_full_real_manifest(
        "machine-gcode-emit",
        &[
            "single_extruder_multi_material",
            "enable_filament_ramming",
            "wipe_tower_x",
            "prime_tower_width",
            "line_width",
            "travel_speed",
            "cooling_tube_retraction",
            "cooling_tube_length",
            "parking_pos_retraction",
            "extra_loading_move",
            "high_current_on_filament_swap",
            "filament_unloading_speed_start",
            "filament_unloading_speed",
            "filament_loading_speed_start",
            "filament_loading_speed",
            "filament_cooling_moves",
            "filament_cooling_initial_speed",
            "filament_cooling_final_speed",
            "filament_stamping_distance",
            "filament_stamping_loading_speed",
            "filament_toolchange_delay",
        ],
    );
    let outcome = assemble_registry(&[wipe, emit], &HostChannels::from_live())
        .expect("packet 67 manifests must reconcile");
    let new_host_default_warnings: Vec<_> = outcome
        .warnings
        .iter()
        .filter(|warning| {
            matches!(
                warning,
                RegistryWarning::ModuleDefaultForHostKey { module_id, .. }
                    if module_id == "com.core.machine-gcode-emit"
            )
        })
        .collect();
    assert!(
        new_host_default_warnings.is_empty(),
        "machine-gcode-emit must not add a module default for host keys line_width/travel_speed: {new_host_default_warnings:?}"
    );

    for shared in [
        "single_extruder_multi_material",
        "enable_filament_ramming",
        "wipe_tower_x",
        "prime_tower_width",
        "line_width",
        "travel_speed",
    ] {
        let entry = outcome
            .registry
            .entry(shared)
            .unwrap_or_else(|| panic!("assembled registry must contain {shared}"));
        assert!(
            entry.provenance.len() >= 2,
            "{shared}: expected module (and host where applicable) declarers in provenance, got {:?}",
            entry.provenance
        );
    }
    let entry = |key: &str| {
        outcome
            .registry
            .entry(key)
            .unwrap_or_else(|| panic!("assembled registry must contain {key}"))
    };
    assert_eq!(
        entry("single_extruder_multi_material").default.as_deref(),
        Some("true")
    );
    assert_eq!(entry("wipe_tower_x").vector_scope, VectorScope::None);
    assert!(
        entry("line_width").default.is_some(),
        "line_width default comes from the host channel"
    );
    assert!(
        entry("travel_speed").default.is_some(),
        "travel_speed default comes from the host speed channel"
    );
    assert_eq!(
        entry("filament_ramming_parameters").vector_scope,
        VectorScope::Tool
    );
    assert_eq!(
        entry("filament_minimal_purge_on_wipe_tower").vector_scope,
        VectorScope::Tool
    );
    assert_eq!(
        entry("extruder_printable_area").vector_scope,
        VectorScope::Extruder
    );
    assert_eq!(
        entry("extruder_printable_height").vector_scope,
        VectorScope::Extruder
    );
    assert_eq!(
        entry("filament_cooling_moves").vector_scope,
        VectorScope::Tool
    );
    assert!(
        !entry("extruder_printable_area")
            .denied_scopes
            .iter()
            .any(|scope| scope == "extruder" || scope == "tool"),
        "extruder-scoped keys remain statable per extruder"
    );
}

/// Parse the listed `[config.schema.<key>]` entries with every field
/// `assemble_registry` reads (type, default, bounds, enum domain, vector scope,
/// denied scopes, `omit_from_config_block`).
fn parse_full_manifest_entry_table(
    document: &toml::Value,
    keys: &[&str],
    path: &Path,
) -> ConfigSchema {
    let schema_table = document
        .get("config")
        .and_then(toml::Value::as_table)
        .and_then(|config| config.get("schema"))
        .and_then(toml::Value::as_table)
        .unwrap_or_else(|| panic!("manifest {} has no config.schema", path.display()));
    let entries = keys
        .iter()
        .map(|key| {
            let entry = schema_table
                .get(*key)
                .and_then(toml::Value::as_table)
                .unwrap_or_else(|| panic!("manifest {} has no {key}", path.display()));
            let field_type = entry
                .get("type")
                .and_then(toml::Value::as_str)
                .unwrap_or_else(|| panic!("{key}: missing type"))
                .to_owned();
            let default = entry.get("default").map(|value| match value {
                toml::Value::String(text) => text.clone(),
                other => other.to_string(),
            });
            let min = entry.get("min").and_then(|value| {
                value
                    .as_float()
                    .or_else(|| value.as_integer().map(|i| i as f64))
            });
            let max = entry.get("max").and_then(|value| {
                value
                    .as_float()
                    .or_else(|| value.as_integer().map(|i| i as f64))
            });
            let vector_scope = match entry
                .get("vector_scope")
                .and_then(toml::Value::as_str)
                .unwrap_or("none")
            {
                "none" => VectorScope::None,
                "tool" => VectorScope::Tool,
                "extruder" => VectorScope::Extruder,
                other => panic!("{key}: unknown vector_scope {other:?}"),
            };
            let denied_scopes = entry
                .get("denied_scopes")
                .and_then(toml::Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .map(|item| {
                            item.as_str()
                                .unwrap_or_else(|| panic!("{key}: denied scope must be string"))
                                .to_owned()
                        })
                        .collect()
                })
                .unwrap_or_default();
            let omit_from_config_block = entry
                .get("config_block")
                .and_then(toml::Value::as_bool)
                .map(|enabled| !enabled)
                .unwrap_or(false);
            let values = entry.get("values").map(|values| {
                values
                    .as_array()
                    .unwrap_or_else(|| panic!("{key}: values must be array"))
                    .iter()
                    .map(|value| {
                        value
                            .as_str()
                            .unwrap_or_else(|| panic!("{key}: enum value must be string"))
                            .to_owned()
                    })
                    .collect()
            });
            (
                (*key).to_owned(),
                ConfigFieldEntry {
                    field_type,
                    default,
                    min,
                    max,
                    values,
                    denied_scopes,
                    vector_scope,
                    omit_from_config_block,
                    ..Default::default()
                },
            )
        })
        .collect();
    ConfigSchema { entries }
}

fn parse_full_real_declaration(name: &str, keys: &[&str]) -> ModuleDeclaration {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("modules/core-modules")
        .join(name)
        .join(format!("{name}.toml"));
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    let document: toml::Value = toml::from_str(&text)
        .unwrap_or_else(|error| panic!("cannot parse {}: {error}", path.display()));
    let module_id = document
        .get("module")
        .and_then(toml::Value::as_table)
        .and_then(|module| module.get("id"))
        .and_then(toml::Value::as_str)
        .unwrap_or_else(|| panic!("manifest {} has no module.id", path.display()))
        .to_owned();
    ModuleDeclaration {
        module_id,
        schema: parse_full_manifest_entry_table(&document, keys, &path),
        claim_exclusive_group: None,
    }
}

/// Packet 72 AC-1: co-declared `prime_volume_mode` reconciles across
/// `wipe-tower.toml` and `machine-gcode-emit.toml` with zero warnings, all
/// three fast-purge keys are omitted from `CONFIG_BLOCK`, and the vector axes
/// are canonical (`flush_multiplier_fast` = extruder, `filament_flush_temp_fast`
/// = tool).
#[test]
fn fast_purge_keys_reconcile() {
    let wipe = parse_full_real_declaration(
        "wipe-tower",
        &["prime_volume_mode", "flush_multiplier_fast"],
    );
    let emit = parse_full_real_declaration(
        "machine-gcode-emit",
        &["prime_volume_mode", "filament_flush_temp_fast"],
    );
    let outcome = assemble_registry(&[wipe, emit], &empty_host())
        .expect("fast-purge declarations must reconcile");
    assert!(
        outcome.warnings.is_empty(),
        "fast-purge co-declarations must reconcile with zero warnings: {:?}",
        outcome.warnings
    );

    let mode = outcome
        .registry
        .entry("prime_volume_mode")
        .expect("prime_volume_mode registered");
    assert_eq!(mode.field_type, "enum");
    assert_eq!(mode.default.as_deref(), Some("Default"));
    assert_eq!(
        mode.values,
        Some(vec![
            "Default".to_owned(),
            "Saving".to_owned(),
            "Fast".to_owned(),
        ])
    );
    assert_eq!(mode.vector_scope, VectorScope::None);
    assert!(mode.omit_from_config_block);
    assert_eq!(
        mode.denied_scopes,
        [
            "object",
            "layer_range",
            "modifier",
            "paint_semantic",
            "extruder",
            "tool"
        ]
    );

    let fast = outcome
        .registry
        .entry("flush_multiplier_fast")
        .expect("flush_multiplier_fast registered");
    assert_eq!(fast.field_type, "float");
    assert_eq!(fast.default.as_deref(), Some("1.2"));
    assert_eq!(fast.min, Some(0.0));
    assert_eq!(fast.max, None);
    assert_eq!(fast.vector_scope, VectorScope::Extruder);
    assert!(fast.omit_from_config_block);
    assert_eq!(
        fast.denied_scopes,
        [
            "object",
            "layer_range",
            "modifier",
            "paint_semantic",
            "tool"
        ]
    );

    let flush_fast = outcome
        .registry
        .entry("filament_flush_temp_fast")
        .expect("filament_flush_temp_fast registered");
    assert_eq!(flush_fast.field_type, "int");
    assert_eq!(flush_fast.default.as_deref(), Some("0"));
    assert_eq!(flush_fast.min, Some(0.0));
    assert_eq!(flush_fast.max, Some(1500.0));
    assert_eq!(flush_fast.vector_scope, VectorScope::Tool);
    assert!(flush_fast.omit_from_config_block);
    assert_eq!(
        flush_fast.denied_scopes,
        ["object", "layer_range", "modifier", "paint_semantic"]
    );
}

/// Packet `orca-feature-gaps_74` AC-1: the four P93 ZAA keys reconcile across
/// the live host channel and the two module manifests that co-declare them,
/// with canonical types/defaults/bounds, `SCOPE_PRINT`, empty denied scopes,
/// `VectorScope::None`, emitted in `CONFIG_BLOCK`, and zero
/// `ModuleDefaultForHostKey` warnings.
#[test]
fn zaa_keys_reconcile() {
    let keys = [
        "zaa_enabled",
        "zaa_min_z",
        "zaa_minimize_perimeter_height",
        "zaa_dont_alternate_fill_direction",
    ];
    let (monotonic, _) = parse_real_manifest(
        "monotonic-infill",
        &["zaa_enabled", "zaa_dont_alternate_fill_direction"],
    );
    let (zaa, _) = parse_real_manifest("z-anti-aliasing", &keys);
    let outcome = assemble_registry(&[monotonic, zaa], &HostChannels::from_live())
        .expect("P93 ZAA declarations reconcile across host and module manifests");

    let warnings: Vec<_> = outcome
        .warnings
        .iter()
        .filter(|warning| match warning {
            RegistryWarning::ModuleDefaultForHostKey { key, .. } => keys.contains(&key.as_str()),
            _ => false,
        })
        .collect();
    assert!(
        warnings.is_empty(),
        "ZAA host keys must not trigger ModuleDefaultForHostKey: {warnings:?}"
    );

    for key in keys {
        let row = HOST_RUNTIME_KEYS
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
        assert_eq!(row.scope, slicer_ir::resolved_config::SCOPE_PRINT);
        assert_eq!(row.scope, "print");
        assert!(row.denied_scopes.is_empty());
        assert_eq!(row.vector_scope, VectorScope::None);
        assert!(!row.selector);
        assert!(!row.meta.omit_from_config_block);
    }

    let enabled = outcome
        .registry
        .entry("zaa_enabled")
        .expect("zaa_enabled registered");
    assert_eq!(enabled.field_type, "bool");
    assert_eq!(enabled.default.as_deref(), Some("false"));
    assert!(enabled.denied_scopes.is_empty());
    assert_eq!(enabled.vector_scope, VectorScope::None);
    assert!(!enabled.omit_from_config_block);

    let min_z = outcome
        .registry
        .entry("zaa_min_z")
        .expect("zaa_min_z registered");
    assert_eq!(min_z.field_type, "float");
    assert_eq!(min_z.default.as_deref(), Some("0.05"));
    assert_eq!(min_z.min, Some(0.0));
    assert_eq!(min_z.max, Some(100.0));
    assert!(min_z.denied_scopes.is_empty());
    assert_eq!(min_z.vector_scope, VectorScope::None);
    assert!(!min_z.omit_from_config_block);

    let minimize = outcome
        .registry
        .entry("zaa_minimize_perimeter_height")
        .expect("zaa_minimize_perimeter_height registered");
    assert_eq!(minimize.field_type, "float");
    assert_eq!(minimize.default.as_deref(), Some("35.0"));
    assert_eq!(minimize.min, Some(0.0));
    assert_eq!(minimize.max, Some(90.0));
    assert!(minimize.denied_scopes.is_empty());
    assert_eq!(minimize.vector_scope, VectorScope::None);
    assert!(!minimize.omit_from_config_block);

    let dont_alt = outcome
        .registry
        .entry("zaa_dont_alternate_fill_direction")
        .expect("zaa_dont_alternate_fill_direction registered");
    assert_eq!(dont_alt.field_type, "bool");
    assert_eq!(dont_alt.default.as_deref(), Some("false"));
    assert!(dont_alt.denied_scopes.is_empty());
    assert_eq!(dont_alt.vector_scope, VectorScope::None);
    assert!(!dont_alt.omit_from_config_block);
}
