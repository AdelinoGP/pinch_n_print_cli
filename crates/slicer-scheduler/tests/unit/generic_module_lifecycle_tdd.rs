#![allow(missing_docs)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use slicer_config::{ConfigScope, ScopeDelta, ScopedConfig};
use slicer_ir::resolved_config::CLAIM_HOLDERS_CONFIG_KEY;
use slicer_ir::{ConfigValue, SemVer};
use slicer_scheduler::{
    build_config_schema_doc_with_disabled_modules, dedup_same_claim_modules_with_lifecycle,
    global_effective_claim_holders, legacy_conflict_warnings, load_module_from_paths,
    parse_claim_holders, region_overridden_claim_ids, seed_default_claim_holders,
    validate_disabled_modules, LoadedModule, LoadedModuleBuilder, ModuleLifecycleError,
};

fn module(id: &str, stage: &str, claims: &[&str]) -> LoadedModule {
    LoadedModuleBuilder::new(
        id,
        SemVer {
            major: 1,
            minor: 0,
            patch: 0,
        },
        stage,
        PathBuf::from(format!("{id}.wasm")),
    )
    .claims(claims.iter().map(|claim| (*claim).to_owned()).collect())
    .toggleable(true)
    .build()
}

#[test]
fn optional_disable_keeps_catalog_entry_and_claim_table() {
    let modules = vec![
        module("com.example.a", "Layer::Infill", &["community-role"]),
        module("com.example.b", "Layer::Infill", &["community-role"]),
    ];
    let disabled = vec!["com.example.b".to_owned()];
    let doc =
        build_config_schema_doc_with_disabled_modules(&modules, Default::default(), &disabled);

    let disabled_entry = doc
        .modules
        .iter()
        .find(|entry| entry.id == "com.example.b")
        .expect("disabled module remains visible");
    assert!(!disabled_entry.enabled);
    assert!(disabled_entry.toggleable);
    assert!(disabled_entry.enabled_by_default);
    assert_eq!(doc.claims.len(), 1);
    let claim = &doc.claims[0];
    assert_eq!(claim.claim_id, "community-role");
    assert_eq!(claim.candidates, ["com.example.a", "com.example.b"]);
    assert_eq!(claim.default_holder, "com.example.a");
    assert!(claim.selectable);
    assert!(!claim.region_overridable);

    let errors =
        validate_disabled_modules(&modules, &disabled.into_iter().collect(), &BTreeMap::new());
    assert!(
        errors.is_empty(),
        "optional unused module toggles cleanly: {errors:?}"
    );
}

#[test]
fn disabled_active_claim_holder_fails_closed_with_structured_names() {
    let modules = vec![
        module("com.example.a", "Layer::Infill", &["claim:sparse-fill"]),
        module("com.example.b", "Layer::Infill", &["claim:sparse-fill"]),
    ];
    let active = BTreeMap::from([("claim:sparse-fill".to_owned(), "com.example.b".to_owned())]);
    let errors = validate_disabled_modules(
        &modules,
        &BTreeSet::from(["com.example.b".to_owned()]),
        &active,
    );

    assert!(errors.contains(&ModuleLifecycleError::DisabledClaimHolder {
        disabled_module: "com.example.b".to_owned(),
        claim: "claim:sparse-fill".to_owned(),
        configured_holder: "com.example.b".to_owned(),
    }));
    let serialized = serde_json::to_value(&errors).expect("structured error serializes");
    assert_eq!(
        serialized[0]["DisabledClaimHolder"]["disabled_module"],
        "com.example.b"
    );
    assert_eq!(
        serialized[0]["DisabledClaimHolder"]["claim"],
        "claim:sparse-fill"
    );
}

#[test]
fn disabled_ir_and_explicit_dependencies_name_both_modules() {
    let producer = module("com.example.producer", "Layer::Infill", &[]);
    let producer = LoadedModuleBuilder::new(
        producer.id(),
        producer.version(),
        producer.stage(),
        producer.wasm_path(),
    )
    .ir_writes(vec!["LayerCollectionIR.paths".to_owned()])
    .toggleable(true)
    .build();
    let consumer = LoadedModuleBuilder::new(
        "com.example.consumer",
        SemVer {
            major: 1,
            minor: 0,
            patch: 0,
        },
        "Layer::InfillPostProcess",
        PathBuf::from("consumer.wasm"),
    )
    .ir_reads(vec!["LayerCollectionIR.paths".to_owned()])
    .requires_modules(vec!["com.example.producer".to_owned()])
    .toggleable(true)
    .build();
    let modules = vec![producer, consumer];

    let errors = validate_disabled_modules(
        &modules,
        &BTreeSet::from(["com.example.producer".to_owned()]),
        &BTreeMap::new(),
    );
    assert!(
        errors.contains(&ModuleLifecycleError::DisabledRequiredModule {
            disabled_module: "com.example.producer".to_owned(),
            dependent_module: "com.example.consumer".to_owned(),
        })
    );
    assert!(errors.contains(&ModuleLifecycleError::DisabledIrProducer {
        disabled_module: "com.example.producer".to_owned(),
        dependent_module: "com.example.consumer".to_owned(),
        ir_path: "LayerCollectionIR.paths".to_owned(),
    }));
}

#[test]
fn explicit_holder_wins_and_legacy_conflict_is_nonfatal_warning() {
    let modules = vec![
        module("com.example.a", "Layer::Infill", &["community-role"]),
        module("com.example.b", "Layer::Infill", &["community-role"]),
    ];
    let mut scoped = ScopedConfig::default();
    scoped.deltas.insert(
        ConfigScope::Global,
        ScopeDelta {
            values: BTreeMap::from([
                (
                    "top_fill_holder".to_owned(),
                    ConfigValue::String("com.example.a".to_owned()),
                ),
                (
                    CLAIM_HOLDERS_CONFIG_KEY.to_owned(),
                    ConfigValue::List(vec![
                        ConfigValue::String("community-role=com.example.b".to_owned()),
                        ConfigValue::String("claim:top-fill=com.example.b".to_owned()),
                    ]),
                ),
            ]),
        },
    );

    let effective = global_effective_claim_holders(&scoped).expect("valid holders");
    assert_eq!(effective["community-role"], "com.example.b");
    assert_eq!(effective["claim:top-fill"], "com.example.b");
    let warnings = legacy_conflict_warnings(&scoped, &modules);
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].claim, "claim:top-fill");
    assert_eq!(warnings[0].legacy_key, "top_fill_holder");
    assert_eq!(warnings[0].explicit_holder, "com.example.b");

    let explicit = parse_claim_holders(
        scoped
            .global()
            .and_then(|delta| delta.values.get(CLAIM_HOLDERS_CONFIG_KEY)),
    )
    .expect("valid explicit map");
    let mut candidates = modules.clone();
    let kept = dedup_same_claim_modules_with_lifecycle(
        &mut candidates,
        &mut Vec::new(),
        None,
        false,
        None,
        &explicit,
        &BTreeSet::new(),
    );
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].id(), "com.example.b");
}

#[test]
fn regional_override_retains_candidates_and_seeds_default_winner() {
    let modules = vec![
        module("com.example.a", "Layer::Infill", &["community-role"]),
        module("com.example.b", "Layer::Infill", &["community-role"]),
    ];
    let mut scoped = ScopedConfig::default();
    scoped.deltas.insert(
        ConfigScope::Object("object-a".to_owned()),
        ScopeDelta {
            values: BTreeMap::from([(
                CLAIM_HOLDERS_CONFIG_KEY.to_owned(),
                ConfigValue::List(vec![ConfigValue::String(
                    "community-role=com.example.b".to_owned(),
                )]),
            )]),
        },
    );
    let region_claims = region_overridden_claim_ids(&scoped).expect("valid regional map");
    assert!(region_claims.contains("community-role"));

    let mut candidates = modules.clone();
    let kept = dedup_same_claim_modules_with_lifecycle(
        &mut candidates,
        &mut Vec::new(),
        None,
        false,
        None,
        &BTreeMap::new(),
        &region_claims,
    );
    assert_eq!(kept.len(), 2, "regional candidates must both survive");
    seed_default_claim_holders(&mut scoped, &kept, &region_claims).expect("seed default");
    let global = global_effective_claim_holders(&scoped).expect("global default");
    assert_eq!(global["community-role"], "com.example.a");
}

#[test]
fn manifest_lifecycle_metadata_drives_default_catalog_state() {
    let temp = tempfile::tempdir().expect("manifest tempdir");
    let manifest = temp.path().join("optional.toml");
    let wasm = temp.path().join("optional.wasm");
    std::fs::write(
        &manifest,
        r#"
[module]
id = "com.example.default-off"
version = "1.0.0"
toggleable = true
enabled-by-default = false

[stage]
id = "PostPass::GCodePostProcess"

[ir-access]
reads = []
writes = []

[claims]
holds = []
requires = []

[compatibility]
incompatible-with = []
requires = []
min-host-version = "0.1.0"
min-ir-schema = "1.0.0"
max-ir-schema = "99.0.0"

[config.schema]

[hints]
layer-parallel-safe = false
"#,
    )
    .expect("write manifest");
    std::fs::write(&wasm, b"\0asm\x01\0\0\0").expect("write wasm");
    let module = load_module_from_paths(&manifest, &wasm).expect("manifest ingests");
    assert!(module.toggleable());
    assert!(!module.enabled_by_default());

    let doc = build_config_schema_doc_with_disabled_modules(&[module], Default::default(), &[]);
    assert!(!doc.modules[0].enabled);
    assert!(doc.modules[0].toggleable);
    assert!(!doc.modules[0].enabled_by_default);
}
