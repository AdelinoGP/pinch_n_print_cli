//! Packet `orca-feature-gaps_50_polyhole-slice-prepass` executor tests.
//!
//! - AC-5: dual replacement of `polygons` and `uncompensated_polygons` on an
//!   EFC-compensated layer, verified by downstream `PrePass::ShellClassification`.
//! - AC-6: per-region (`ConfigScope::Object`) isolation, soft ordering after
//!   `com.core.slice-compensation` (loaded and unloaded), and WASM == native
//!   dispatch parity.

#![allow(missing_docs)]

use std::collections::{BTreeMap, HashMap};
use std::f64::consts::PI;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use polyhole::PolyholeModule;
use slicer_config::{
    assemble_registry, resolve_scope_stack, ConfigIngestor, ConfigScope, ExpansionContext,
    HostChannels, ModuleDeclaration, ResolutionTarget,
};
use slicer_ir::config_schema::{ConfigFieldEntry, ConfigSchema};
use slicer_ir::{
    ActiveRegion, ConfigValue, ConfigView, ExPolygon, GlobalLayer, LayerPlanIR, MeshIR, Point2,
    Polygon, RegionKey, RegionMapIR, RegionPlan, ResolvedConfig, SemVer, SliceIR, SlicedRegion,
    StageId, CURRENT_SLICE_IR_SCHEMA_VERSION,
};
use slicer_runtime::slice_postprocess_commit::{apply_slice_mutator_output, SliceMutatorStage};
use slicer_runtime::{
    commit_shell_classification_builtin, Blackboard, CompiledModuleLive, PrepassStageInput,
    PrepassStageOutput, PrepassStageRunner, WasmRuntimeDispatcher,
};
use slicer_scheduler::{
    build_intra_stage_dag, load_module_from_paths, topological_sort, LoadedModuleBuilder, Producer,
};

use crate::common::integrated_parity_harness::{run_integrated_parity, IntegratedParitySpec};
use crate::common::prepass_input;

const MODULE_ID: &str = "com.core.polyhole";
const STAGE_ID: &str = "PrePass::SliceTransform";

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn semver(major: u32, minor: u32, patch: u32) -> SemVer {
    SemVer {
        major,
        minor,
        patch,
    }
}

fn point_mm(x_mm: f64, y_mm: f64) -> Point2 {
    Point2::from_mm(x_mm as f32, y_mm as f32)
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
        holes: Vec::new(),
    }
}

fn circular_hole(cx_mm: f64, cy_mm: f64, radius_mm: f64) -> Polygon {
    let mut points = Vec::new();
    for index in 0..32 {
        let angle = -2.0 * PI * index as f64 / 32.0;
        points.push(point_mm(
            cx_mm + radius_mm * angle.cos(),
            cy_mm + radius_mm * angle.sin(),
        ));
    }
    Polygon { points }
}

fn plate_with_hole(cx_mm: f64, cy_mm: f64, radius_mm: f64) -> ExPolygon {
    ExPolygon {
        contour: rect_mm(0.0, 0.0, 20.0, 20.0).contour,
        holes: vec![circular_hole(cx_mm, cy_mm, radius_mm)],
    }
}

fn parse_manifest_schema() -> ConfigSchema {
    let path = workspace_root().join("modules/core-modules/polyhole/polyhole.toml");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    let document: toml::Value =
        toml::from_str(&text).unwrap_or_else(|error| panic!("parse {}: {error}", path.display()));
    let schema = document
        .get("config")
        .and_then(toml::Value::as_table)
        .and_then(|config| config.get("schema"))
        .and_then(toml::Value::as_table)
        .expect("polyhole.toml must declare [config.schema]");
    let mut entries = BTreeMap::new();
    for (key, value) in schema {
        let table = value.as_table().expect("schema key table");
        let field_type = table
            .get("type")
            .and_then(toml::Value::as_str)
            .expect("schema key type")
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

fn registry() -> slicer_config::ConfigSchemaRegistry {
    assemble_registry(
        &[ModuleDeclaration {
            module_id: MODULE_ID.to_owned(),
            schema: parse_manifest_schema(),
            claim_exclusive_group: None,
        }],
        &HostChannels::from_live(),
    )
    .expect("registry assembly")
    .registry
}

fn resolved_config_for(
    registry: &slicer_config::ConfigSchemaRegistry,
    object_id: Option<&str>,
    overrides: &[(&str, ConfigValue)],
) -> ResolvedConfig {
    let mut scoped = slicer_config::ScopedConfig::default();
    if let Some(object_id) = object_id {
        let delta: HashMap<String, ConfigValue> = overrides
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect();
        let mut ingestor = ConfigIngestor::new(registry);
        ingestor
            .ingest_delta(ConfigScope::Object(object_id.to_owned()), &delta)
            .expect("ingest object delta");
        scoped = ingestor.finish().scoped;
    }
    let expansion = ExpansionContext {
        nozzle_diameter_mm: 0.4,
        ..ExpansionContext::default()
    };
    let target = ResolutionTarget {
        object_id: object_id.unwrap_or_default().to_owned(),
        ..ResolutionTarget::default()
    };
    let resolved =
        resolve_scope_stack(registry, &scoped, &target, &expansion).expect("resolve object config");
    ResolvedConfig {
        line_width: 0.4,
        ..resolved
    }
}

fn module_config_view() -> Arc<ConfigView> {
    Arc::new(ConfigView::from_map(HashMap::from([
        ("hole_to_polyhole".to_owned(), ConfigValue::Bool(false)),
        (
            "hole_to_polyhole_threshold".to_owned(),
            ConfigValue::FloatOrPercent {
                value: 0.01,
                is_percent: false,
            },
        ),
        (
            "hole_to_polyhole_twisted".to_owned(),
            ConfigValue::Bool(true),
        ),
        (
            "hole_to_polyhole_max_edges".to_owned(),
            ConfigValue::Int(50),
        ),
        ("nozzle_diameter".to_owned(), ConfigValue::Float(0.4)),
    ])))
}

fn layer_plan_for_objects(objects: &[&str]) -> LayerPlanIR {
    let global_layers = (0..2_u32)
        .map(|index| GlobalLayer {
            index,
            z: 0.2 * f32::from(index as u8 + 1),
            active_regions: objects
                .iter()
                .map(|object_id| ActiveRegion {
                    object_id: (*object_id).to_owned(),
                    effective_layer_height: 0.2,
                    ..ActiveRegion::default()
                })
                .collect(),
            ..GlobalLayer::default()
        })
        .collect();
    let object_participation = objects
        .iter()
        .map(|object_id| {
            (
                (*object_id).to_owned(),
                (0..2_u32)
                    .map(|index| slicer_ir::ObjectLayerRef {
                        local_layer_index: index,
                        global_layer_index: index,
                        effective_layer_height: 0.2,
                    })
                    .collect(),
            )
        })
        .collect();
    LayerPlanIR {
        global_layers,
        object_participation,
        ..LayerPlanIR::default()
    }
}

fn run_prepass_leg(
    dispatcher: &WasmRuntimeDispatcher,
    stage: &StageId,
    live: &CompiledModuleLive<'_>,
    blackboard: &Blackboard,
) -> PrepassStageOutput {
    let input: PrepassStageInput<'_> = prepass_input(blackboard);
    PrepassStageRunner::run_stage(dispatcher, &stage.to_string(), live, input)
        .expect("prepass dispatch must succeed")
}

fn slice_updates(
    output: PrepassStageOutput,
) -> (
    Vec<(RegionKey, Vec<ExPolygon>)>,
    Vec<slicer_core::stage_io::SlicePathZUpdate>,
    Vec<(RegionKey, Vec<ExPolygon>)>,
) {
    match output {
        PrepassStageOutput::SlicePostProcess {
            polygon_updates,
            path_z_updates,
            uncompensated_updates,
        } => (polygon_updates, path_z_updates, uncompensated_updates),
        other => panic!("expected SlicePostProcess output, got {other:?}"),
    }
}

fn region_in_layer<'a>(slices: &'a [SliceIR], layer: u32, object_id: &str) -> &'a SlicedRegion {
    slices
        .iter()
        .find(|slice| slice.global_layer_index == layer)
        .expect("layer present")
        .regions
        .iter()
        .find(|region| region.object_id == object_id)
        .expect("region present")
}

/// AC-5: on a layer carrying `uncompensated_polygons = Some(...)`, the module
/// emits both `set_polygons` and `set_uncompensated_polygons` with the same
/// faceted polyhole, and downstream `PrePass::ShellClassification` sees the
/// consistent holes across layers 0 and 1.
#[test]
fn polyhole_updates_uncompensated_footprint() {
    let registry = registry();
    let resolved = resolved_config_for(
        &registry,
        Some("plate"),
        &[
            ("hole_to_polyhole", ConfigValue::Bool(true)),
            ("hole_to_polyhole_twisted", ConfigValue::Bool(false)),
        ],
    );
    let mut region_map = RegionMapIR::default();
    let config_id = region_map.intern_config(resolved);
    for layer in 0..2_u32 {
        region_map.entries.insert(
            RegionKey {
                global_layer_index: layer,
                object_id: "plate".to_owned(),
                region_id: 0,
                variant_chain: Vec::new(),
            },
            RegionPlan {
                config: config_id,
                ..RegionPlan::default()
            },
        );
    }

    let build_blackboard = || {
        let mut blackboard = Blackboard::new(Arc::new(MeshIR::default()), 2);
        blackboard
            .commit_layer_plan(Arc::new(layer_plan_for_objects(&["plate"])))
            .expect("commit layer plan");
        blackboard
            .commit_region_map(Arc::new(region_map.clone()))
            .expect("commit region map");
        let slices: Vec<SliceIR> = (0..2_u32)
            .map(|layer| SliceIR {
                schema_version: CURRENT_SLICE_IR_SCHEMA_VERSION,
                global_layer_index: layer,
                z: 0.2 * f32::from(layer as u8 + 1),
                regions: vec![SlicedRegion {
                    object_id: "plate".to_owned(),
                    region_id: 0,
                    polygons: vec![plate_with_hole(10.0, 10.0, 3.0)],
                    infill_areas: vec![plate_with_hole(10.0, 10.0, 3.0)],
                    effective_layer_height: 0.2,
                    uncompensated_polygons: if layer == 0 {
                        Some(vec![plate_with_hole(10.0, 10.0, 3.0)])
                    } else {
                        None
                    },
                    ..SlicedRegion::default()
                }],
            })
            .collect();
        blackboard
            .commit_slice_ir(Arc::new(slices))
            .expect("commit slice ir");
        blackboard
    };

    let mut bb_wasm = build_blackboard();
    let mut bb_native = build_blackboard();
    let baseline_b = region_in_layer(bb_wasm.slice_ir().expect("slice ir"), 0, "plate")
        .polygons
        .clone();

    let (wasm_updates, native_updates) = run_integrated_parity(
        IntegratedParitySpec {
            module_id: MODULE_ID.into(),
            wasm_path: workspace_root().join("modules/core-modules/polyhole/polyhole.wasm"),
            stage: STAGE_ID.into(),
            version: semver(1, 0, 0),
            min_ir_schema: semver(1, 0, 0),
            max_ir_schema: semver(5, 0, 0),
            tier: slicer_schema::TIER_PREPASS.into(),
            claims: Vec::new(),
            config: module_config_view(),
            native_entry: PolyholeModule::__slicer_native_entry(),
        },
        |dispatcher, native_live, wasm_live, _native_module, _wasm_module| {
            let wasm_output = run_prepass_leg(dispatcher, &STAGE_ID.into(), wasm_live, &bb_wasm);
            let native_output =
                run_prepass_leg(dispatcher, &STAGE_ID.into(), native_live, &bb_native);
            (slice_updates(wasm_output), slice_updates(native_output))
        },
    );
    assert_eq!(
        wasm_updates, native_updates,
        "WASM and native legs must produce identical dual-footprint updates"
    );
    let (polygon_updates, path_z_updates, uncompensated_updates) = wasm_updates;
    assert!(path_z_updates.is_empty());
    assert_eq!(
        polygon_updates.len(),
        2,
        "both contiguous layers rewrite polygons"
    );
    assert_eq!(
        uncompensated_updates.len(),
        1,
        "only layer 0 carries an uncompensated footprint"
    );
    assert_eq!(uncompensated_updates[0].0, polygon_updates[0].0);
    assert_eq!(
        uncompensated_updates[0].1, polygon_updates[0].1,
        "layer 0 polygons and uncompensated footprint must receive the same polyhole"
    );
    let faceted_hole = polygon_updates[0]
        .1
        .first()
        .expect("plate polygon")
        .holes
        .first()
        .expect("hole");
    assert_eq!(
        faceted_hole.points.len(),
        12,
        "3 mm radius / 0.4 mm nozzle yields a 12-gon"
    );
    assert_ne!(
        baseline_b[0].holes[0].points, faceted_hole.points,
        "fixture precondition: circular hole must differ from the polyhole"
    );

    for (blackboard, label) in [(&mut bb_wasm, "wasm"), (&mut bb_native, "native")] {
        apply_slice_mutator_output(
            blackboard,
            SliceMutatorStage::SliceTransform,
            polygon_updates.clone(),
            Vec::new(),
            uncompensated_updates.clone(),
        )
        .expect("commit slice mutator output");
        let slices = blackboard.slice_ir().expect("committed slice ir");
        let layer0 = region_in_layer(slices, 0, "plate");
        let layer1 = region_in_layer(slices, 1, "plate");
        let layer0_hole = &layer0.polygons[0].holes[0].points;
        assert_eq!(
            layer0
                .uncompensated_polygons
                .as_ref()
                .expect("layer 0 ref footprint")[0]
                .holes[0]
                .points,
            *layer0_hole,
            "{label}: layer 0 uncompensated hole must equal its faceted printable hole"
        );
        assert_eq!(
            layer1.polygons[0].holes[0].points, *layer0_hole,
            "{label}: untwisted layers 0 and 1 must carry the identical polyhole"
        );
        assert_eq!(
            layer0.infill_areas, layer0.polygons,
            "{label}: SliceTransform commit keeps infill_areas synced"
        );

        // Downstream ShellClassification reads the committed slices and the
        // layer-0 reference footprint; aligned polyholes leave no bridge.
        commit_shell_classification_builtin(blackboard)
            .expect("ShellClassification must accept the committed SliceIR");
        let classified = blackboard.slice_ir().expect("classified slices");
        let layer1_after = region_in_layer(classified, 1, "plate");
        assert!(
            !layer1_after.is_bridge,
            "{label}: layer 1 must not be classified as a bridge over aligned polyholes"
        );
        assert!(
            layer1_after.bridge_areas.is_empty(),
            "{label}: aligned polyholes must leave no bridge areas, got {:?}",
            layer1_after.bridge_areas
        );
        let layer0_after = region_in_layer(classified, 0, "plate");
        let layer0_after_hole = &layer0_after.polygons[0].holes[0].points;
        assert_eq!(
            layer1_after.polygons[0].holes[0].points, *layer0_after_hole,
            "{label}: ShellClassification must observe consistent holes on both layers"
        );
    }
    assert_eq!(
        bb_wasm.slice_ir().expect("wasm slice ir"),
        bb_native.slice_ir().expect("native slice ir"),
        "committed SliceIR must match across WASM and native legs"
    );
}

/// AC-6: per-object config isolation through `slice-postprocess-view.region-config`
/// with WASM == native, plus soft ordering after `com.core.slice-compensation`
/// when that module is loaded and when it is absent.
#[test]
fn polyhole_per_region_and_ordering() {
    let registry = registry();
    let config_a = resolved_config_for(
        &registry,
        Some("obj_a"),
        &[
            ("hole_to_polyhole", ConfigValue::Bool(true)),
            ("hole_to_polyhole_max_edges", ConfigValue::Int(6)),
        ],
    );
    let config_b = resolved_config_for(&registry, Some("obj_b"), &[]);
    assert_eq!(
        config_b.extensions.get("hole_to_polyhole"),
        Some(&ConfigValue::Bool(false)),
        "object B must keep the false default"
    );

    let build_region_map = || {
        let mut region_map = RegionMapIR::default();
        let config_a_id = region_map.intern_config(config_a.clone());
        let config_b_id = region_map.intern_config(config_b.clone());
        for layer in 0..2_u32 {
            region_map.entries.insert(
                RegionKey {
                    global_layer_index: layer,
                    object_id: "obj_a".to_owned(),
                    region_id: 0,
                    variant_chain: Vec::new(),
                },
                RegionPlan {
                    config: config_a_id,
                    ..RegionPlan::default()
                },
            );
            region_map.entries.insert(
                RegionKey {
                    global_layer_index: layer,
                    object_id: "obj_b".to_owned(),
                    region_id: 0,
                    variant_chain: Vec::new(),
                },
                RegionPlan {
                    config: config_b_id,
                    ..RegionPlan::default()
                },
            );
        }
        region_map
    };

    let build_blackboard = || {
        let mut blackboard = Blackboard::new(Arc::new(MeshIR::default()), 2);
        blackboard
            .commit_layer_plan(Arc::new(layer_plan_for_objects(&["obj_a", "obj_b"])))
            .expect("commit layer plan");
        blackboard
            .commit_region_map(Arc::new(build_region_map()))
            .expect("commit region map");
        let slices: Vec<SliceIR> = (0..2_u32)
            .map(|layer| SliceIR {
                schema_version: CURRENT_SLICE_IR_SCHEMA_VERSION,
                global_layer_index: layer,
                z: 0.2 * f32::from(layer as u8 + 1),
                regions: vec![
                    SlicedRegion {
                        object_id: "obj_a".to_owned(),
                        region_id: 0,
                        polygons: vec![plate_with_hole(10.0, 10.0, 3.0)],
                        infill_areas: vec![plate_with_hole(10.0, 10.0, 3.0)],
                        effective_layer_height: 0.2,
                        ..SlicedRegion::default()
                    },
                    SlicedRegion {
                        object_id: "obj_b".to_owned(),
                        region_id: 0,
                        polygons: vec![plate_with_hole(10.0, 10.0, 3.0)],
                        infill_areas: vec![plate_with_hole(10.0, 10.0, 3.0)],
                        effective_layer_height: 0.2,
                        ..SlicedRegion::default()
                    },
                ],
            })
            .collect();
        blackboard
            .commit_slice_ir(Arc::new(slices))
            .expect("commit slice ir");
        blackboard
    };

    let mut bb_wasm = build_blackboard();
    let mut bb_native = build_blackboard();
    let baseline_b = region_in_layer(bb_wasm.slice_ir().expect("slice ir"), 0, "obj_b")
        .polygons
        .clone();

    let (wasm_updates, native_updates) = run_integrated_parity(
        IntegratedParitySpec {
            module_id: MODULE_ID.into(),
            wasm_path: workspace_root().join("modules/core-modules/polyhole/polyhole.wasm"),
            stage: STAGE_ID.into(),
            version: semver(1, 0, 0),
            min_ir_schema: semver(1, 0, 0),
            max_ir_schema: semver(5, 0, 0),
            tier: slicer_schema::TIER_PREPASS.into(),
            claims: Vec::new(),
            config: module_config_view(),
            native_entry: PolyholeModule::__slicer_native_entry(),
        },
        |dispatcher, native_live, wasm_live, _native_module, _wasm_module| {
            let wasm_output = run_prepass_leg(dispatcher, &STAGE_ID.into(), wasm_live, &bb_wasm);
            let native_output =
                run_prepass_leg(dispatcher, &STAGE_ID.into(), native_live, &bb_native);
            (slice_updates(wasm_output), slice_updates(native_output))
        },
    );
    assert_eq!(
        wasm_updates, native_updates,
        "WASM and native legs must produce identical per-object updates"
    );
    let (polygon_updates, path_z_updates, uncompensated_updates) = wasm_updates;
    assert!(path_z_updates.is_empty());
    assert!(uncompensated_updates.is_empty());
    assert_eq!(
        polygon_updates.len(),
        2,
        "only object A's two layers may be rewritten: {:?}",
        polygon_updates
            .iter()
            .map(|(key, _)| key.clone())
            .collect::<Vec<_>>()
    );
    for (key, polygons) in &polygon_updates {
        assert_eq!(key.object_id, "obj_a");
        let hole = &polygons[0].holes[0];
        assert_eq!(
            hole.points.len(),
            6,
            "object A's `hole_to_polyhole_max_edges = 6` must cap the polyhole to 6 vertices"
        );
    }

    for (blackboard, label) in [(&mut bb_wasm, "wasm"), (&mut bb_native, "native")] {
        apply_slice_mutator_output(
            blackboard,
            SliceMutatorStage::SliceTransform,
            polygon_updates.clone(),
            Vec::new(),
            Vec::new(),
        )
        .expect("commit slice mutator output");
        let slices = blackboard.slice_ir().expect("committed slice ir");
        assert_eq!(
            region_in_layer(slices, 0, "obj_b").polygons,
            baseline_b,
            "{label}: object B must remain byte-identical"
        );
        for layer in 0..2_u32 {
            assert_eq!(
                region_in_layer(slices, layer, "obj_a").polygons[0].holes[0]
                    .points
                    .len(),
                6,
                "{label}: object A layer {layer} must carry the capped hexagon"
            );
        }
    }
    assert_eq!(
        bb_wasm.slice_ir().expect("wasm slice ir"),
        bb_native.slice_ir().expect("native slice ir"),
        "committed SliceIR must match across WASM and native legs"
    );

    // ── Soft ordering after `com.core.slice-compensation` ──────────────────
    let manifest_path = workspace_root().join("modules/core-modules/polyhole/polyhole.toml");
    let polyhole_module =
        load_module_from_paths(&manifest_path, &manifest_path.with_extension("wasm"))
            .expect("real polyhole manifest must load");
    assert_eq!(polyhole_module.id(), MODULE_ID);
    assert_eq!(polyhole_module.stage(), STAGE_ID);
    assert_eq!(polyhole_module.priority(), 300);
    assert_eq!(
        polyhole_module.after(),
        &[String::from("com.core.slice-compensation")]
    );

    // Give the synthetic slice-compensation module a HIGHER priority number
    // (400 > 300) so only the declared `after` edge can order it first.
    let slice_compensation = LoadedModuleBuilder::new(
        "com.core.slice-compensation",
        semver(1, 0, 0),
        STAGE_ID,
        PathBuf::from("fixtures/com.core.slice-compensation.wasm"),
    )
    .ir_reads(vec![String::from("SliceIR")])
    .ir_writes(vec![String::from("SliceIR")])
    .priority(400)
    .min_host_version(semver(0, 1, 0))
    .min_ir_schema(semver(1, 0, 0))
    .max_ir_schema(semver(5, 0, 0))
    .layer_parallel_safe(false)
    .build();

    let producers: Vec<&dyn Producer> = vec![&polyhole_module, &slice_compensation];
    let nodes = build_intra_stage_dag(STAGE_ID.to_string(), &producers)
        .expect("intra-stage DAG for soft ordering");
    let order = topological_sort(&nodes).expect("acyclic soft-order DAG");
    assert_eq!(
        order,
        vec![
            String::from("com.core.slice-compensation"),
            String::from(MODULE_ID),
        ],
        "loaded com.core.slice-compensation must run before com.core.polyhole"
    );

    // When slice-compensation is not loaded, the missing `after` target is
    // ignored and polyhole stays schedulable on its own.
    let solo_producers: Vec<&dyn Producer> = vec![&polyhole_module];
    let solo_nodes = build_intra_stage_dag(STAGE_ID.to_string(), &solo_producers)
        .expect("intra-stage DAG without slice-compensation");
    let solo_order = topological_sort(&solo_nodes).expect("acyclic solo DAG");
    assert_eq!(solo_order, vec![String::from(MODULE_ID)]);
}
