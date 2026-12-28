//! Packet `orca-feature-gaps_43_conical-overhang-slice-prepass` module binding
//! and config-schema contract tests (AC-1, AC-N2, module-level disabled gate).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use conical_overhang::ConicalOverhangModule;
use slicer_config::{
    assemble_registry, resolve_scope_stack, ConfigIngestor, ConfigSchemaRegistry, ConfigScope,
    ExpansionContext, HostChannels, ModuleDeclaration, RegistryWarning, ResolutionTarget,
    ScopeDelta, ScopedConfig,
};
use slicer_ir::config_schema::{ConfigFieldEntry, ConfigSchema};
use slicer_ir::{ConfigKey, ConfigValue, ConfigView, ExPolygon, Point2, Polygon, RegionKey};
use slicer_sdk::prepass_builders::SlicePostProcessOutput;
use slicer_sdk::prepass_types::{
    LayerPlanView, LayerPlanViewEntry, SlicePostProcessRegionInput, SlicePostProcessView,
};
use slicer_sdk::traits::PrepassModule;

fn manifest_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("conical-overhang.toml")
}

fn manifest_document() -> toml::Value {
    let text = std::fs::read_to_string(manifest_path()).expect("read conical-overhang.toml");
    toml::from_str(&text).expect("parse conical-overhang.toml")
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
                denied_scopes,
                ..ConfigFieldEntry::default()
            },
        );
    }
    ConfigSchema { entries }
}

fn registry() -> ConfigSchemaRegistry {
    let document = manifest_document();
    let module_id = document
        .get("module")
        .and_then(|module| module.get("id"))
        .and_then(toml::Value::as_str)
        .expect("manifest module.id")
        .to_owned();
    assemble_registry(
        &[ModuleDeclaration {
            module_id,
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

/// AC-1: manifest declares `PrePass::SliceTransform`, priority 100, empty
/// `holds`/`requires`/`after`/`before`, `reads`/`writes = ["SliceIR"]`, and the
/// three canonical keys validated through `assemble_registry` →
/// `resolve_scope_stack` with no `ModuleDefaultForHostKey` warning.
#[test]
fn manifest_declares_prepass_slice_transform_and_canonical_keys() {
    let document = manifest_document();
    assert_eq!(
        document["module"]["id"].as_str(),
        Some("com.core.conical-overhang")
    );
    assert_eq!(
        document["stage"]["id"].as_str(),
        Some("PrePass::SliceTransform")
    );
    assert_eq!(document["module"]["priority"].as_integer(), Some(100));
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
    assert!(document["compatibility"]["after"]
        .as_array()
        .expect("after array")
        .is_empty());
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
    assert_eq!(
        schema.len(),
        3,
        "exactly the three P71 keys are declared: {:?}",
        schema.keys().collect::<Vec<_>>()
    );

    let outcome = assemble_registry(
        &[ModuleDeclaration {
            module_id: "com.core.conical-overhang".to_owned(),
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
                if key == "make_overhang_printable"
                    || key == "make_overhang_printable_angle"
                    || key == "make_overhang_printable_hole_size"
        )),
        "three P71 keys must not warn ModuleDefaultForHostKey: {:?}",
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
        resolved.extensions.get("make_overhang_printable"),
        Some(&ConfigValue::Bool(false)),
        "make_overhang_printable default is false"
    );
    assert_eq!(
        resolved.extensions.get("make_overhang_printable_angle"),
        Some(&ConfigValue::Float(55.0)),
        "make_overhang_printable_angle default is 55.0"
    );
    assert_eq!(
        resolved.extensions.get("make_overhang_printable_hole_size"),
        Some(&ConfigValue::Float(0.0)),
        "make_overhang_printable_hole_size default is 0.0"
    );

    // Object-scope overrides resolve through resolve_scope_stack.
    let object_scope = ConfigScope::Object("obj_a".to_owned());
    let scoped = ScopedConfig {
        deltas: BTreeMap::from([(
            object_scope,
            ScopeDelta {
                values: BTreeMap::from([
                    (
                        "make_overhang_printable".to_owned(),
                        ConfigValue::Bool(true),
                    ),
                    (
                        "make_overhang_printable_angle".to_owned(),
                        ConfigValue::Float(45.0),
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
        object_resolved.extensions.get("make_overhang_printable"),
        Some(&ConfigValue::Bool(true))
    );
    assert_eq!(
        object_resolved
            .extensions
            .get("make_overhang_printable_angle"),
        Some(&ConfigValue::Float(45.0))
    );
    assert_eq!(
        object_resolved
            .extensions
            .get("make_overhang_printable_hole_size"),
        Some(&ConfigValue::Float(0.0))
    );
}

/// AC-N2: wrong key types are rejected by `resolve_scope_stack` /
/// `validate_extension` (and at ingestion for the canonical CLI bool spelling).
#[test]
fn invalid_key_types_rejected() {
    let registry = registry();

    // `make_overhang_printable_angle = "steep"` is rejected by
    // resolve_scope_stack's validate_extension float arm.
    let angle = ScopedConfig {
        deltas: BTreeMap::from([(
            ConfigScope::Global,
            ScopeDelta {
                values: BTreeMap::from([(
                    "make_overhang_printable_angle".to_owned(),
                    ConfigValue::String("steep".to_owned()),
                )]),
            },
        )]),
        ..ScopedConfig::default()
    };
    let angle_error = resolve_scope_stack(
        &registry,
        &angle,
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect_err("angle string 'steep' must be rejected");
    assert!(
        angle_error
            .to_string()
            .contains("make_overhang_printable_angle"),
        "error must name the offending key: {angle_error}"
    );

    // Bool key with a non-bool value rejected by resolve_scope_stack's
    // validate_extension bool arm (Int 2 is not a boolean wire value).
    let flag = ScopedConfig {
        deltas: BTreeMap::from([(
            ConfigScope::Global,
            ScopeDelta {
                values: BTreeMap::from([(
                    "make_overhang_printable".to_owned(),
                    ConfigValue::Int(2),
                )]),
            },
        )]),
        ..ScopedConfig::default()
    };
    let flag_error =
        resolve_scope_stack(&registry, &flag, &ResolutionTarget::default(), &expansion())
            .expect_err("make_overhang_printable = 2 must be rejected");
    assert!(
        flag_error.to_string().contains("make_overhang_printable"),
        "error must name the offending key: {flag_error}"
    );

    // `make_overhang_printable = "yes"`: ingestion's strict bool parser accepts
    // only true/false/1/0, so the wrong-typed value is rejected up front.
    let mut ingestor = ConfigIngestor::new(&registry);
    let mut map: HashMap<ConfigKey, ConfigValue> = HashMap::new();
    map.insert(
        "make_overhang_printable".to_owned(),
        ConfigValue::String("yes".to_owned()),
    );
    let ingest_error = ingestor
        .ingest_flat(&map)
        .expect_err("make_overhang_printable = \"yes\" must fail ingestion");
    assert!(
        ingest_error.to_string().contains("make_overhang_printable"),
        "ingestion error must name the offending key: {ingest_error}"
    );
}

/// Binding surface matches the manifest's prepass stage/world.
#[test]
fn binding_surface_matches_prepass_slice_transform_stage() {
    assert_eq!(
        ConicalOverhangModule::__slicer_tier_id(),
        slicer_schema::TIER_PREPASS
    );
    assert_eq!(
        ConicalOverhangModule::__slicer_trait_name(),
        "PrepassModule"
    );
    assert_eq!(
        ConicalOverhangModule::__slicer_stage_name(),
        "PrePass::SliceTransform"
    );
    assert_eq!(ConicalOverhangModule::__slicer_stage_export_name(), "run");
    assert_eq!(
        ConicalOverhangModule::__slicer_module_schema().stage_export,
        "slicer:prepass-slice-postprocess/slice-postprocess@1.0.0#run"
    );
    let exports = ConicalOverhangModule::__slicer_wit_exports();
    assert!(exports.contains(&"slicer:prepass-slice-postprocess/slice-postprocess@1.0.0#run"));
}

fn rect_mm(x0: f32, y0: f32, x1: f32, y1: f32) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(x0, y0),
                Point2::from_mm(x1, y0),
                Point2::from_mm(x1, y1),
                Point2::from_mm(x0, y1),
            ],
        },
        holes: vec![],
    }
}

fn region_config(enabled: bool, angle: f64, hole_size: f64) -> ConfigView {
    ConfigView::from_map(HashMap::from([
        (
            "make_overhang_printable".to_owned(),
            ConfigValue::Bool(enabled),
        ),
        (
            "make_overhang_printable_angle".to_owned(),
            ConfigValue::Float(angle),
        ),
        (
            "make_overhang_printable_hole_size".to_owned(),
            ConfigValue::Float(hole_size),
        ),
    ]))
}

/// Module-level disabled gate: `make_overhang_printable = false` emits zero
/// `set_polygons` calls. Enabled with angle 45 grows layer 0's X-max to 13.8 mm.
#[test]
fn module_disabled_emits_zero_updates_and_enabled_grows_lower_layer() {
    let layers = [
        (0_u32, vec![rect_mm(0.0, 0.0, 10.0, 10.0)]),
        (1_u32, vec![rect_mm(0.0, 0.0, 14.0, 10.0)]),
    ];
    let build_view = |enabled: bool| {
        let regions = layers
            .iter()
            .map(|(layer, polygons)| SlicePostProcessRegionInput {
                key: RegionKey {
                    global_layer_index: *layer,
                    object_id: "obj".to_owned(),
                    region_id: 0,
                    variant_chain: Vec::new(),
                },
                z: (*layer as f32 + 1.0) * 0.2,
                polygons: polygons.clone(),
                infill_areas: polygons.clone(),
                ..SlicePostProcessRegionInput::default()
            })
            .collect::<Vec<_>>();
        let region_configs = regions
            .iter()
            .map(|region| (region.key.clone(), region_config(enabled, 45.0, 0.0)))
            .collect();
        SlicePostProcessView {
            regions,
            region_configs,
        }
    };
    let plan = LayerPlanView {
        layers: vec![
            LayerPlanViewEntry {
                global_layer_index: 0,
                z: 0.2,
                effective_layer_height: 0.2,
            },
            LayerPlanViewEntry {
                global_layer_index: 1,
                z: 0.4,
                effective_layer_height: 0.2,
            },
        ],
    };

    let module = ConicalOverhangModule::from_config(&ConfigView::from_map(HashMap::new()))
        .expect("module construction");
    let mut disabled_output = SlicePostProcessOutput::new();
    module
        .run_slice_transform(
            &[],
            &plan,
            &mut disabled_output,
            &ConfigView::from_map(HashMap::new()),
            &build_view(false),
        )
        .expect("disabled run");
    assert!(
        disabled_output.polygon_updates().is_empty(),
        "disabled default must record zero set_polygons calls"
    );

    let mut enabled_output = SlicePostProcessOutput::new();
    module
        .run_slice_transform(
            &[],
            &plan,
            &mut enabled_output,
            &ConfigView::from_map(HashMap::new()),
            &build_view(true),
        )
        .expect("enabled run");
    assert_eq!(
        enabled_output.polygon_updates().len(),
        1,
        "only layer 0 changes: {:?}",
        enabled_output.polygon_updates()
    );
    let (key, polygons) = &enabled_output.polygon_updates()[0];
    assert_eq!(key.global_layer_index, 0);
    let max_x = polygons
        .iter()
        .flat_map(|poly| poly.contour.points.iter())
        .map(|point| point.x)
        .max()
        .expect("updated polygons are non-empty");
    assert!(
        (max_x - 138_000).abs() <= 1,
        "layer 0 X-max must be 13.8 mm, got {max_x}"
    );
}
