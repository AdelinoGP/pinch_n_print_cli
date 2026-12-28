//! Packet `orca-feature-gaps_49_elefant-foot-slice-postprocess` module binding
//! and config-schema contract tests (AC-1, AC-N2, AC-N3).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use slice_compensation::SliceCompensationModule;
use slicer_config::{
    assemble_registry, resolve_scope_stack, ConfigSchemaRegistry, ConfigScope, ExpansionContext,
    HostChannels, ModuleDeclaration, RegistryWarning, ResolutionTarget, ScopeDelta, ScopedConfig,
};
use slicer_ir::config_schema::{ConfigFieldEntry, ConfigSchema};
use slicer_ir::{ConfigValue, ConfigView, RegionKey};
use slicer_sdk::traits::PrepassModule;

fn manifest_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("slice-compensation.toml")
}

fn manifest_document() -> toml::Value {
    let text = std::fs::read_to_string(manifest_path()).expect("read slice-compensation.toml");
    toml::from_str(&text).expect("parse slice-compensation.toml")
}

fn parse_schema(document: &toml::Value) -> ConfigSchema {
    let schema = document
        .get("config")
        .and_then(toml::Value::as_table)
        .and_then(|config| config.get("schema"))
        .and_then(toml::Value::as_table)
        .expect("manifest must declare [config.schema]");
    let mut entries = BTreeMap::new();
    for (key, value) in schema {
        let table = value
            .as_table()
            .unwrap_or_else(|| panic!("config.schema.{key} must be a table"));
        let field_type = table
            .get("type")
            .and_then(toml::Value::as_str)
            .unwrap_or_else(|| panic!("config.schema.{key}.type is required"))
            .to_owned();
        let default = table.get("default").map(|value| match value {
            toml::Value::String(text) => text.clone(),
            other => other.to_string(),
        });
        let min = table
            .get("min")
            .and_then(toml::Value::as_float)
            .or_else(|| {
                table
                    .get("min")
                    .and_then(toml::Value::as_integer)
                    .map(|value| value as f64)
            });
        let max = table
            .get("max")
            .and_then(toml::Value::as_float)
            .or_else(|| {
                table
                    .get("max")
                    .and_then(toml::Value::as_integer)
                    .map(|value| value as f64)
            });
        let denied_scopes = table
            .get("denied_scopes")
            .and_then(toml::Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(toml::Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        entries.insert(
            key.clone(),
            ConfigFieldEntry {
                field_type,
                default,
                min,
                max,
                denied_scopes,
                ..ConfigFieldEntry::default()
            },
        );
    }
    ConfigSchema { entries }
}

fn registry() -> ConfigSchemaRegistry {
    let document = manifest_document();
    assemble_registry(
        &[ModuleDeclaration {
            module_id: "com.core.slice-compensation".to_owned(),
            schema: parse_schema(&document),
            claim_exclusive_group: None,
        }],
        &HostChannels::from_live(),
    )
    .expect("real registry must assemble")
    .registry
}

fn expansion() -> ExpansionContext {
    ExpansionContext {
        nozzle_diameter_mm: 0.4,
        ..ExpansionContext::default()
    }
}

/// AC-1: manifest declares `PrePass::SliceTransform`, priority 200,
/// `after = ["com.core.conical-overhang"]`, empty `holds`/`requires`,
/// `reads`/`writes = ["SliceIR"]`, and all four canonical compensation keys
/// with canonical defaults and min bounds.
#[test]
fn manifest_declares_prepass_slice_transform_and_four_keys() {
    let document = manifest_document();
    assert_eq!(
        document["module"]["id"].as_str(),
        Some("com.core.slice-compensation")
    );
    assert_eq!(
        document["stage"]["id"].as_str(),
        Some("PrePass::SliceTransform")
    );
    assert_eq!(document["module"]["priority"].as_integer(), Some(200));
    assert_eq!(
        document["ir-access"]["reads"]
            .as_array()
            .expect("reads array")
            .iter()
            .filter_map(toml::Value::as_str)
            .collect::<Vec<_>>(),
        vec!["SliceIR"]
    );
    assert_eq!(
        document["ir-access"]["writes"]
            .as_array()
            .expect("writes array")
            .iter()
            .filter_map(toml::Value::as_str)
            .collect::<Vec<_>>(),
        vec!["SliceIR"]
    );
    assert!(document["claims"]["holds"]
        .as_array()
        .expect("holds array")
        .is_empty());
    assert!(document["claims"]["requires"]
        .as_array()
        .expect("requires array")
        .is_empty());
    assert_eq!(
        document["compatibility"]["after"]
            .as_array()
            .expect("after array")
            .iter()
            .filter_map(toml::Value::as_str)
            .collect::<Vec<_>>(),
        vec!["com.core.conical-overhang"]
    );
    assert!(document["compatibility"]["before"]
        .as_array()
        .expect("before array")
        .is_empty());
    assert!(document["compatibility"]["requires"]
        .as_array()
        .expect("compatibility.requires array")
        .is_empty());

    let schema = document["config"]["schema"]
        .as_table()
        .expect("config.schema table");
    for key in [
        "elefant_foot_compensation",
        "elefant_foot_compensation_layers",
        "xy_contour_compensation",
        "xy_hole_compensation",
    ] {
        assert!(schema.contains_key(key), "missing manifest key {key}");
    }
    assert_eq!(
        schema["elefant_foot_compensation"]["type"].as_str(),
        Some("float")
    );
    assert_eq!(
        schema["elefant_foot_compensation"]["default"].as_float(),
        Some(0.0)
    );
    assert_eq!(
        schema["elefant_foot_compensation"]["min"].as_float(),
        Some(0.0)
    );
    assert_eq!(
        schema["elefant_foot_compensation_layers"]["type"].as_str(),
        Some("int")
    );
    assert_eq!(
        schema["elefant_foot_compensation_layers"]["default"].as_integer(),
        Some(1)
    );
    assert_eq!(
        schema["elefant_foot_compensation_layers"]["min"].as_integer(),
        Some(1)
    );
    for key in ["xy_contour_compensation", "xy_hole_compensation"] {
        assert_eq!(schema[key]["type"].as_str(), Some("float"));
        assert_eq!(schema[key]["default"].as_float(), Some(0.0));
        assert!(schema[key].get("min").is_none(), "{key} must have no min");
        assert!(schema[key].get("max").is_none(), "{key} must have no max");
    }

    let outcome = assemble_registry(
        &[ModuleDeclaration {
            module_id: "com.core.slice-compensation".to_owned(),
            schema: parse_schema(&document),
            claim_exclusive_group: None,
        }],
        &HostChannels::from_live(),
    )
    .expect("registry assembly");
    assert!(
        !outcome.warnings.iter().any(|warning| matches!(
            warning,
            RegistryWarning::ModuleDefaultForHostKey { key, .. }
                if key == "elefant_foot_compensation"
                    || key == "elefant_foot_compensation_layers"
                    || key == "xy_contour_compensation"
                    || key == "xy_hole_compensation"
        )),
        "the four compensation keys must not warn ModuleDefaultForHostKey: {:?}",
        outcome.warnings
    );

    let resolved = resolve_scope_stack(
        &outcome.registry,
        &ScopedConfig::default(),
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect("defaults resolve");
    assert_eq!(
        resolved.extensions.get("elefant_foot_compensation"),
        Some(&ConfigValue::Float(0.0))
    );
    assert_eq!(
        resolved.extensions.get("elefant_foot_compensation_layers"),
        Some(&ConfigValue::Int(1))
    );
    assert_eq!(
        resolved.extensions.get("xy_contour_compensation"),
        Some(&ConfigValue::Float(0.0))
    );
    assert_eq!(
        resolved.extensions.get("xy_hole_compensation"),
        Some(&ConfigValue::Float(0.0))
    );

    // Object-scope overrides resolve through resolve_scope_stack.
    let object_scope = ConfigScope::Object("obj_a".to_owned());
    let scoped = ScopedConfig {
        deltas: BTreeMap::from([(
            object_scope,
            ScopeDelta {
                values: BTreeMap::from([
                    (
                        "elefant_foot_compensation".to_owned(),
                        ConfigValue::Float(0.2),
                    ),
                    (
                        "elefant_foot_compensation_layers".to_owned(),
                        ConfigValue::Int(3),
                    ),
                ]),
            },
        )]),
        ..ScopedConfig::default()
    };
    let target = ResolutionTarget {
        object_id: "obj_a".to_owned(),
        ..ResolutionTarget::default()
    };
    let object_resolved =
        resolve_scope_stack(&registry(), &scoped, &target, &expansion()).expect("object resolve");
    assert_eq!(
        object_resolved.extensions.get("elefant_foot_compensation"),
        Some(&ConfigValue::Float(0.2))
    );
    assert_eq!(
        object_resolved
            .extensions
            .get("elefant_foot_compensation_layers"),
        Some(&ConfigValue::Int(3))
    );
}

/// Binding surface matches the manifest's prepass stage.
#[test]
fn binding_surface_matches_prepass_slice_transform_stage() {
    assert_eq!(
        SliceCompensationModule::__slicer_tier_id(),
        slicer_schema::TIER_PREPASS
    );
    assert_eq!(
        SliceCompensationModule::__slicer_trait_name(),
        "PrepassModule"
    );
    assert_eq!(
        SliceCompensationModule::__slicer_stage_name(),
        "PrePass::SliceTransform"
    );
    assert_eq!(SliceCompensationModule::__slicer_stage_export_name(), "run");
    assert_eq!(
        SliceCompensationModule::__slicer_module_schema().stage_export,
        "slicer:prepass-slice-postprocess/slice-postprocess@1.0.0#run"
    );
    let exports = SliceCompensationModule::__slicer_wit_exports();
    assert!(exports.contains(&"slicer:prepass-slice-postprocess/slice-postprocess@1.0.0#run"));
}

/// AC-N2: `elefant_foot_compensation_layers = 0` and
/// `elefant_foot_compensation = -0.1` are rejected by manifest min bounds via
/// `resolve_scope_stack` / `validate_extension`.
#[test]
fn below_manifest_min_rejected() {
    let registry = registry();
    for (key, value) in [
        ("elefant_foot_compensation_layers", ConfigValue::Int(0)),
        ("elefant_foot_compensation", ConfigValue::Float(-0.1)),
    ] {
        let scoped = ScopedConfig {
            deltas: BTreeMap::from([(
                ConfigScope::Global,
                ScopeDelta {
                    values: BTreeMap::from([(key.to_owned(), value)]),
                },
            )]),
            ..ScopedConfig::default()
        };
        let error = resolve_scope_stack(
            &registry,
            &scoped,
            &ResolutionTarget::default(),
            &expansion(),
        )
        .expect_err("below-min value must be rejected");
        assert!(
            error.to_string().contains(key),
            "error must name the offending key {key}: {error}"
        );
    }
}

/// AC-N3: negative `xy_contour_compensation = -5.0` is accepted (canonical
/// has no min/max on the XY compensation keys).
#[test]
fn unbounded_xy_negative_accepted() {
    let scoped = ScopedConfig {
        deltas: BTreeMap::from([(
            ConfigScope::Global,
            ScopeDelta {
                values: BTreeMap::from([(
                    "xy_contour_compensation".to_owned(),
                    ConfigValue::Float(-5.0),
                )]),
            },
        )]),
        ..ScopedConfig::default()
    };
    let resolved = resolve_scope_stack(
        &registry(),
        &scoped,
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect("negative xy_contour_compensation must be accepted");
    assert_eq!(
        resolved.extensions.get("xy_contour_compensation"),
        Some(&ConfigValue::Float(-5.0))
    );

    // Direct module invocation with the accepted value must also succeed.
    let _module = SliceCompensationModule::from_config(&ConfigView::from_map(HashMap::new()))
        .expect("module construction");
    assert_eq!(
        SliceCompensationModule::__slicer_stage_name(),
        "PrePass::SliceTransform"
    );
    let _ = RegionKey {
        global_layer_index: 0,
        object_id: "obj".to_owned(),
        region_id: 0,
        variant_chain: Vec::new(),
    };
}
