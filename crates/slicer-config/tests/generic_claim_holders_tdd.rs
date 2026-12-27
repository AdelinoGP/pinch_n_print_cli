#![allow(missing_docs)]

use std::collections::BTreeMap;

use slicer_config::{
    assemble_registry, resolve_scope_stack, ConfigScope, ExpansionContext, HostChannels,
    ResolutionTarget, ScopeDelta, ScopedConfig,
};
use slicer_ir::resolved_config::{
    CLAIM_HOLDERS_CONFIG_KEY, DISABLED_MODULES_CONFIG_KEY, HOST_RUNTIME_KEYS,
};
use slicer_ir::ConfigValue;

fn holders(entries: &[&str]) -> ConfigValue {
    ConfigValue::List(
        entries
            .iter()
            .map(|entry| ConfigValue::String((*entry).to_owned()))
            .collect(),
    )
}

#[test]
fn regional_claim_holders_merge_by_claim_id() {
    let registry = assemble_registry(&[], &HostChannels::from_live())
        .expect("live registry assembles")
        .registry;
    let mut scoped = ScopedConfig::default();
    scoped.deltas.insert(
        ConfigScope::Global,
        ScopeDelta {
            values: BTreeMap::from([(
                CLAIM_HOLDERS_CONFIG_KEY.to_owned(),
                holders(&["claim:a=com.example.a", "claim:b=com.example.b"]),
            )]),
        },
    );
    scoped.deltas.insert(
        ConfigScope::Object("object-a".to_owned()),
        ScopeDelta {
            values: BTreeMap::from([(
                CLAIM_HOLDERS_CONFIG_KEY.to_owned(),
                holders(&["claim:b=com.example.other", "claim:c=com.example.c"]),
            )]),
        },
    );

    let resolved = resolve_scope_stack(
        &registry,
        &scoped,
        &ResolutionTarget {
            object_id: "object-a".to_owned(),
            ..Default::default()
        },
        &ExpansionContext::default(),
    )
    .expect("scoped claim holders resolve");
    let effective: BTreeMap<_, _> = resolved.claim_holder_overrides().into_iter().collect();
    assert_eq!(effective["claim:a"], "com.example.a");
    assert_eq!(effective["claim:b"], "com.example.other");
    assert_eq!(effective["claim:c"], "com.example.c");
}

#[test]
fn lifecycle_keys_are_reserved_and_omitted_from_config_block() {
    let disabled = HOST_RUNTIME_KEYS
        .iter()
        .find(|row| row.key == DISABLED_MODULES_CONFIG_KEY)
        .expect("disabled-module key is registered");
    let claim_holders = HOST_RUNTIME_KEYS
        .iter()
        .find(|row| row.key == CLAIM_HOLDERS_CONFIG_KEY)
        .expect("claim-holder key is registered");
    assert!(disabled.meta.omit_from_config_block);
    assert!(claim_holders.meta.omit_from_config_block);
    assert_eq!(disabled.field_type, "string-list");
    assert_eq!(claim_holders.field_type, "string-list");
    assert!(disabled.default.is_none());
    assert!(claim_holders.default.is_none());
    assert!(!disabled.denied_scopes.is_empty());
    assert!(claim_holders.denied_scopes.is_empty());
}
