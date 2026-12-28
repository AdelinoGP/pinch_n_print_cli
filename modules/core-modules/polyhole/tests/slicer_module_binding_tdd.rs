//! Packet `orca-feature-gaps_50_polyhole-slice-prepass` module binding,
//! config-schema contract, and module-level disabled/dual-footprint tests.

use std::collections::{BTreeMap, HashMap};
use std::f64::consts::PI;
use std::path::{Path, PathBuf};

use polyhole::PolyholeModule;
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
    Path::new(env!("CARGO_MANIFEST_DIR")).join("polyhole.toml")
}

fn manifest_document() -> toml::Value {
    let text = std::fs::read_to_string(manifest_path()).expect("read polyhole.toml");
    toml::from_str(&text).expect("parse polyhole.toml")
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
    assemble_registry(
        &[ModuleDeclaration {
            module_id: "com.core.polyhole".to_owned(),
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

/// AC-1: manifest declares `PrePass::SliceTransform`, `after =
/// ["com.core.slice-compensation"]`, priority 300, empty holds/requires,
/// `reads`/`writes = ["SliceIR"]`, and the canonical keys at canonical defaults.
#[test]
fn manifest_declares_prepass_slice_transform_after_slice_compensation_and_canonical_keys() {
    let document = manifest_document();
    assert_eq!(document["module"]["id"].as_str(), Some("com.core.polyhole"));
    assert_eq!(
        document["stage"]["id"].as_str(),
        Some("PrePass::SliceTransform")
    );
    assert_eq!(document["module"]["priority"].as_integer(), Some(300));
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
        vec!["com.core.slice-compensation"]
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
        "hole_to_polyhole",
        "hole_to_polyhole_threshold",
        "hole_to_polyhole_twisted",
        "hole_to_polyhole_max_edges",
        "nozzle_diameter",
    ] {
        assert!(
            schema.contains_key(key),
            "config.schema must declare {key}: {:?}",
            schema.keys().collect::<Vec<_>>()
        );
    }
    assert_eq!(schema.len(), 5, "four polyhole keys plus nozzle_diameter");

    let outcome = assemble_registry(
        &[ModuleDeclaration {
            module_id: "com.core.polyhole".to_owned(),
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
                if key == "hole_to_polyhole"
                    || key == "hole_to_polyhole_threshold"
                    || key == "hole_to_polyhole_twisted"
                    || key == "hole_to_polyhole_max_edges"
        )),
        "four polyhole keys must not warn ModuleDefaultForHostKey: {:?}",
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
        resolved.extensions.get("hole_to_polyhole"),
        Some(&ConfigValue::Bool(false)),
        "hole_to_polyhole default is false"
    );
    assert_eq!(
        resolved.extensions.get("hole_to_polyhole_threshold"),
        Some(&ConfigValue::FloatOrPercent {
            value: 0.01,
            is_percent: false,
        }),
        "hole_to_polyhole_threshold default is 0.01 mm"
    );
    assert_eq!(
        resolved.extensions.get("hole_to_polyhole_twisted"),
        Some(&ConfigValue::Bool(true)),
        "hole_to_polyhole_twisted default is true"
    );
    assert_eq!(
        resolved.extensions.get("hole_to_polyhole_max_edges"),
        Some(&ConfigValue::Int(50)),
        "hole_to_polyhole_max_edges default is 50"
    );
    assert_eq!(
        resolved.extensions.get("nozzle_diameter"),
        Some(&ConfigValue::Float(0.4)),
        "nozzle_diameter default is 0.4"
    );

    let object_scope = ConfigScope::Object("obj_a".to_owned());
    let scoped = ScopedConfig {
        deltas: BTreeMap::from([(
            object_scope,
            ScopeDelta {
                values: BTreeMap::from([
                    ("hole_to_polyhole".to_owned(), ConfigValue::Bool(true)),
                    ("hole_to_polyhole_max_edges".to_owned(), ConfigValue::Int(6)),
                    (
                        "hole_to_polyhole_threshold".to_owned(),
                        ConfigValue::FloatOrPercent {
                            value: 5.0,
                            is_percent: true,
                        },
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
        object_resolved.extensions.get("hole_to_polyhole"),
        Some(&ConfigValue::Bool(true))
    );
    assert_eq!(
        object_resolved.extensions.get("hole_to_polyhole_max_edges"),
        Some(&ConfigValue::Int(6))
    );
    assert_eq!(
        object_resolved.extensions.get("hole_to_polyhole_threshold"),
        Some(&ConfigValue::FloatOrPercent {
            value: 5.0,
            is_percent: true,
        })
    );
}

/// Binding surface matches the manifest's prepass stage/world.
#[test]
fn binding_surface_matches_prepass_slice_transform_stage() {
    assert_eq!(
        PolyholeModule::__slicer_tier_id(),
        slicer_schema::TIER_PREPASS
    );
    assert_eq!(PolyholeModule::__slicer_trait_name(), "PrepassModule");
    assert_eq!(
        PolyholeModule::__slicer_stage_name(),
        "PrePass::SliceTransform"
    );
    assert_eq!(PolyholeModule::__slicer_stage_export_name(), "run");
    assert_eq!(
        PolyholeModule::__slicer_module_schema().stage_export,
        "slicer:prepass-slice-postprocess/slice-postprocess@1.0.0#run"
    );
    let exports = PolyholeModule::__slicer_wit_exports();
    assert!(exports.contains(&"slicer:prepass-slice-postprocess/slice-postprocess@1.0.0#run"));
}

fn point_mm(x_mm: f64, y_mm: f64) -> Point2 {
    Point2::from_mm(x_mm as f32, y_mm as f32)
}

fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(x0, y0),
                Point2::from_mm(x1, y0),
                Point2::from_mm(x1, y1),
                Point2::from_mm(x0, y1),
            ],
        },
        holes: Vec::new(),
    }
}

fn circular_plate() -> ExPolygon {
    let mut ring = Vec::new();
    for index in 0..32 {
        let angle = -2.0 * PI * index as f64 / 32.0;
        ring.push(point_mm(10.0 + 3.0 * angle.cos(), 10.0 + 3.0 * angle.sin()));
    }
    ExPolygon {
        contour: rect(0.0, 0.0, 20.0, 20.0).contour,
        holes: vec![Polygon { points: ring }],
    }
}

fn region_config(enabled: bool, twisted: bool, max_edges: i64) -> ConfigView {
    ConfigView::from_map(HashMap::from([
        ("hole_to_polyhole".to_owned(), ConfigValue::Bool(enabled)),
        (
            "hole_to_polyhole_threshold".to_owned(),
            ConfigValue::FloatOrPercent {
                value: 0.01,
                is_percent: false,
            },
        ),
        (
            "hole_to_polyhole_twisted".to_owned(),
            ConfigValue::Bool(twisted),
        ),
        (
            "hole_to_polyhole_max_edges".to_owned(),
            ConfigValue::Int(max_edges),
        ),
        ("nozzle_diameter".to_owned(), ConfigValue::Float(0.4)),
    ]))
}

fn build_view(enabled: bool) -> SlicePostProcessView {
    let layers = [(0_u32, 0.2_f32, true), (1_u32, 0.4_f32, false)];
    let mut regions = Vec::new();
    let mut region_configs = BTreeMap::new();
    for (layer, z, carry_uncompensated) in layers {
        let polygons = vec![circular_plate()];
        let key = RegionKey {
            global_layer_index: layer,
            object_id: "obj".to_owned(),
            region_id: 0,
            variant_chain: Vec::new(),
        };
        // exhaustive: fixture sets every SlicePostProcessRegionInput field.
        regions.push(SlicePostProcessRegionInput {
            key: key.clone(),
            z,
            polygons: polygons.clone(),
            infill_areas: polygons,
            uncompensated_polygons: if carry_uncompensated {
                Some(vec![circular_plate()])
            } else {
                None
            },
        });
        region_configs.insert(key, region_config(enabled, false, 50));
    }
    SlicePostProcessView {
        regions,
        region_configs,
    }
}

fn layer_plan() -> LayerPlanView {
    LayerPlanView {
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
    }
}

/// Module-level disabled gate: `hole_to_polyhole = false` emits zero
/// `set_polygons` and zero `set_uncompensated_polygons` calls.
#[test]
fn module_disabled_emits_zero_updates() {
    let module = PolyholeModule::from_config(&ConfigView::from_map(HashMap::new()))
        .expect("module construction");
    let mut output = SlicePostProcessOutput::new();
    module
        .run_slice_transform(
            &[],
            &layer_plan(),
            &mut output,
            &ConfigView::from_map(HashMap::new()),
            &build_view(false),
        )
        .expect("disabled run");
    assert!(
        output.polygon_updates().is_empty(),
        "disabled default must record zero set_polygons calls"
    );
    assert!(
        output.uncompensated_updates().is_empty(),
        "disabled default must record zero set_uncompensated_polygons calls"
    );
}

/// Enabled run emits `set_polygons` for both layers and, on layer 0's
/// uncompensated footprint, the matching `set_uncompensated_polygons` call.
#[test]
fn module_dual_update_on_uncompensated_footprint() {
    let module = PolyholeModule::from_config(&ConfigView::from_map(HashMap::new()))
        .expect("module construction");
    let mut output = SlicePostProcessOutput::new();
    module
        .run_slice_transform(
            &[],
            &layer_plan(),
            &mut output,
            &ConfigView::from_map(HashMap::new()),
            &build_view(true),
        )
        .expect("enabled run");
    assert_eq!(
        output.polygon_updates().len(),
        2,
        "both contiguous layers must be rewritten"
    );
    for (_, polygons) in output.polygon_updates() {
        assert_eq!(polygons.len(), 1);
        assert_eq!(polygons[0].holes.len(), 1);
        assert_eq!(
            polygons[0].holes[0].points.len(),
            12,
            "3 mm radius / 0.4 mm nozzle yields 12 polyhole edges"
        );
    }
    let uncompensated = output.uncompensated_updates();
    assert_eq!(
        uncompensated.len(),
        1,
        "only layer 0 carries an uncompensated footprint"
    );
    assert_eq!(uncompensated[0].0.global_layer_index, 0);
    assert_eq!(
        uncompensated[0].1,
        output.polygon_updates()[0].1,
        "layer 0 uncompensated footprint must receive the same polyhole"
    );

    // The threshold key may also arrive as a plain float.
    let view = {
        let mut view = build_view(true);
        let plain = ConfigView::from_map(HashMap::from([
            ("hole_to_polyhole".to_owned(), ConfigValue::Bool(true)),
            (
                "hole_to_polyhole_threshold".to_owned(),
                ConfigValue::Float(0.01),
            ),
            (
                "hole_to_polyhole_twisted".to_owned(),
                ConfigValue::Bool(false),
            ),
            (
                "hole_to_polyhole_max_edges".to_owned(),
                ConfigValue::Int(50),
            ),
            ("nozzle_diameter".to_owned(), ConfigValue::Float(0.4)),
        ]));
        for config in view.region_configs.values_mut() {
            *config = plain.clone();
        }
        view
    };
    let mut plain_output = SlicePostProcessOutput::new();
    module
        .run_slice_transform(
            &[],
            &layer_plan(),
            &mut plain_output,
            &ConfigView::from_map(HashMap::new()),
            &view,
        )
        .expect("plain float threshold run");
    assert_eq!(plain_output.polygon_updates().len(), 2);
}

/// Invalid key type is rejected at config ingestion.
#[test]
fn invalid_polyhole_key_type_rejected() {
    let schema_registry = registry();
    let mut ingestor = ConfigIngestor::new(&schema_registry);
    let map: HashMap<ConfigKey, ConfigValue> = HashMap::from([(
        "hole_to_polyhole_max_edges".to_owned(),
        ConfigValue::String("many".to_owned()),
    )]);
    let error = ingestor
        .ingest_flat(&map)
        .expect_err("string max_edges must fail ingestion");
    assert!(
        error.to_string().contains("hole_to_polyhole_max_edges"),
        "ingestion error must name the offending key: {error}"
    );
}
