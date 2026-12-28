//! Packet `orca-feature-gaps_43_conical-overhang-slice-prepass` executor tests.
//!
//! - AC-7: per-object isolation through `slice-postprocess-view.region-config`
//!   (`ConfigScope::Object` via `resolve_scope_stack`) with WASM == native.
//! - AC-8: downstream visibility — `PrePass::OverhangAnnotation` and
//!   `PrePass::ShellClassification`'s relocated
//!   `classify_unsupported_bridges_in_slices` observe mutated layer-0 geometry.

#![allow(missing_docs)]

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use conical_overhang::ConicalOverhangModule;
use slicer_config::{
    assemble_registry, resolve_scope_stack, ConfigIngestor, ConfigScope, ExpansionContext,
    HostChannels, ModuleDeclaration, ResolutionTarget,
};
use slicer_core::polygon_ops::expolygon_area;
use slicer_ir::config_schema::{ConfigFieldEntry, ConfigSchema};
use slicer_ir::{
    ActiveRegion, ConfigValue, ConfigView, ExPolygon, GlobalLayer, IndexedTriangleSet, LayerPlanIR,
    MeshIR, ModuleId, ObjectLayerRef, ObjectMesh, Point2, Point3, Polygon, RegionKey, RegionMapIR,
    RegionPlan, ResolvedConfig, SemVer, SliceIR, SlicedRegion, StageId, Transform3d,
    CURRENT_SLICE_IR_SCHEMA_VERSION,
};
use slicer_runtime::slice_postprocess_commit::{apply_slice_mutator_output, SliceMutatorStage};
use slicer_runtime::{
    execute_prepass_with_builtins_configured_instr, Blackboard, CompiledModule,
    CompiledModuleBuilder, CompiledModuleLive, CompiledStage, ConfigBoundsIndex, ExecutionPlan,
    NoopInstrumentation, PrepassStageInput, PrepassStageOutput, PrepassStageRunner, WasmComponent,
    WasmInstancePool, WasmRuntimeDispatcher,
};
use slicer_sdk::native::NativeStageEntry;

use crate::common::integrated_parity_harness::{run_integrated_parity, IntegratedParitySpec};
use crate::common::{prepass_input, wasm_cache};

const MODULE_ID: &str = "com.core.conical-overhang";
const STAGE_ID: &str = "PrePass::SliceTransform";

// ── Geometry / IR fixtures ──────────────────────────────────────────────────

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

fn area_mm2(polygons: &[ExPolygon]) -> f64 {
    polygons.iter().map(expolygon_area).sum::<f64>() / (10_000.0 * 10_000.0)
}

fn x_extent_mm(polygons: &[ExPolygon]) -> Option<(f64, f64)> {
    let mut xs = polygons
        .iter()
        .flat_map(|poly| poly.contour.points.iter())
        .map(|point| point.x as f64 / 10_000.0);
    let first = xs.next()?;
    Some(xs.fold((first, first), |(lo, hi), x| (lo.min(x), hi.max(x))))
}

fn box_triangles(
    base_index: u32,
    (x0, y0, z0): (f32, f32, f32),
    (x1, y1, z1): (f32, f32, f32),
) -> (Vec<Point3>, Vec<u32>) {
    let vertices = vec![
        Point3 {
            x: x0,
            y: y0,
            z: z0,
        },
        Point3 {
            x: x1,
            y: y0,
            z: z0,
        },
        Point3 {
            x: x1,
            y: y1,
            z: z0,
        },
        Point3 {
            x: x0,
            y: y1,
            z: z0,
        },
        Point3 {
            x: x0,
            y: y0,
            z: z1,
        },
        Point3 {
            x: x1,
            y: y0,
            z: z1,
        },
        Point3 {
            x: x1,
            y: y1,
            z: z1,
        },
        Point3 {
            x: x0,
            y: y1,
            z: z1,
        },
    ];
    let b = base_index;
    #[rustfmt::skip]
    let indices = vec![
        b, b + 1, b + 2,   b, b + 2, b + 3,
        b + 4, b + 5, b + 6,   b + 4, b + 6, b + 7,
        b, b + 1, b + 5,   b, b + 5, b + 4,
        b + 1, b + 2, b + 6,   b + 1, b + 6, b + 5,
        b + 2, b + 3, b + 7,   b + 2, b + 7, b + 6,
        b + 3, b, b + 4,   b + 3, b + 4, b + 7,
    ];
    (vertices, indices)
}

/// Ramp mesh for AC-8: lower box x∈[0,10], y∈[0,10], z∈[0,1]; upper box
/// x∈[0,15], y∈[0,10], z∈[1,2]. Sliced at z=1.0 and z=2.0 the layers are
/// [0,10]² and [0,15]×[0,10] (5 mm unsupported strip over +X).
fn ramp_mesh() -> MeshIR {
    let (mut vertices, mut indices) = box_triangles(0, (0.0, 0.0, 0.0), (10.0, 10.0, 1.0));
    let (upper_vertices, upper_indices) =
        box_triangles(vertices.len() as u32, (0.0, 0.0, 1.0), (15.0, 10.0, 2.0));
    vertices.extend(upper_vertices);
    indices.extend(upper_indices);

    let mut matrix = [0.0_f64; 16];
    matrix[0] = 1.0;
    matrix[5] = 1.0;
    matrix[10] = 1.0;
    matrix[15] = 1.0;
    MeshIR {
        objects: vec![ObjectMesh {
            id: "ramp".to_string(),
            mesh: IndexedTriangleSet { vertices, indices },
            transform: Transform3d { matrix },
            ..ObjectMesh::default()
        }],
        ..MeshIR::default()
    }
}

fn single_object_layer_plan(object_id: &str, layer_height: f32) -> LayerPlanIR {
    let mut participation = Vec::new();
    let global_layers = (0..2)
        .map(|index| {
            participation.push(ObjectLayerRef {
                local_layer_index: index,
                global_layer_index: index,
                effective_layer_height: layer_height,
            });
            GlobalLayer {
                index,
                z: 1.0 + f32::from(index as u8),
                active_regions: vec![ActiveRegion {
                    object_id: object_id.to_string(),
                    effective_layer_height: layer_height,
                    ..ActiveRegion::default()
                }],
                ..GlobalLayer::default()
            }
        })
        .collect();
    LayerPlanIR {
        global_layers,
        object_participation: HashMap::from([(object_id.to_string(), participation)]),
        ..LayerPlanIR::default()
    }
}

fn run_config(enabled: Option<bool>, angle: f64) -> ResolvedConfig {
    let mut extensions = BTreeMap::new();
    if let Some(enabled) = enabled {
        extensions.insert(
            "make_overhang_printable".to_string(),
            ConfigValue::Bool(enabled),
        );
        extensions.insert(
            "make_overhang_printable_angle".to_string(),
            ConfigValue::Float(angle),
        );
        extensions.insert(
            "make_overhang_printable_hole_size".to_string(),
            ConfigValue::Float(0.0),
        );
    }
    ResolvedConfig {
        line_width: 0.4,
        top_shell_layers: 3,
        bottom_shell_layers: 1,
        support_enabled: true,
        support_threshold_angle: 80.0,
        bridge_no_support: false,
        extensions,
        ..ResolvedConfig::default()
    }
}

// ── AC-7: per-object isolation through region-config ────────────────────────

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn parse_manifest_schema() -> ConfigSchema {
    let path = workspace_root().join("modules/core-modules/conical-overhang/conical-overhang.toml");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    let document: toml::Value =
        toml::from_str(&text).unwrap_or_else(|error| panic!("parse {}: {error}", path.display()));
    let schema = document
        .get("config")
        .and_then(toml::Value::as_table)
        .and_then(|config| config.get("schema"))
        .and_then(toml::Value::as_table)
        .expect("conical-overhang.toml must declare [config.schema]");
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

/// Resolve object-scoped configs through the real registry +
/// `resolve_scope_stack`: object A enables `make_overhang_printable` at 45°;
/// object B keeps the false default.
fn per_object_resolved_configs() -> (ResolvedConfig, ResolvedConfig) {
    let registry = assemble_registry(
        &[ModuleDeclaration {
            module_id: MODULE_ID.to_owned(),
            schema: parse_manifest_schema(),
            claim_exclusive_group: None,
        }],
        &HostChannels::from_live(),
    )
    .expect("registry assembly")
    .registry;
    let mut ingestor = ConfigIngestor::new(&registry);
    let mut delta = HashMap::new();
    delta.insert(
        "make_overhang_printable".to_owned(),
        ConfigValue::Bool(true),
    );
    delta.insert(
        "make_overhang_printable_angle".to_owned(),
        ConfigValue::Float(45.0),
    );
    ingestor
        .ingest_delta(ConfigScope::Object("obj_a".to_owned()), &delta)
        .expect("ingest object A delta");
    let outcome = ingestor.finish();
    let expansion = ExpansionContext {
        nozzle_diameter_mm: 0.4,
        ..ExpansionContext::default()
    };
    let object_a = resolve_scope_stack(
        &registry,
        &outcome.scoped,
        &ResolutionTarget {
            object_id: "obj_a".to_owned(),
            ..ResolutionTarget::default()
        },
        &expansion,
    )
    .expect("resolve object A");
    let object_b = resolve_scope_stack(
        &registry,
        &outcome.scoped,
        &ResolutionTarget {
            object_id: "obj_b".to_owned(),
            ..ResolutionTarget::default()
        },
        &expansion,
    )
    .expect("resolve object B");
    (object_a, object_b)
}

fn two_object_blackboard() -> Blackboard {
    let (config_a, config_b) = per_object_resolved_configs();
    let mut region_map = RegionMapIR::default();
    let config_a_id = region_map.intern_config(config_a);
    let config_b_id = region_map.intern_config(config_b);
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

    let make_layer = |global_layer_index: u32, z: f32| SliceIR {
        schema_version: CURRENT_SLICE_IR_SCHEMA_VERSION,
        global_layer_index,
        z,
        regions: vec![
            SlicedRegion {
                object_id: "obj_a".to_owned(),
                region_id: 0,
                polygons: vec![if global_layer_index == 0 {
                    rect_mm(0.0, 0.0, 10.0, 10.0)
                } else {
                    rect_mm(0.0, 0.0, 14.0, 10.0)
                }],
                infill_areas: vec![if global_layer_index == 0 {
                    rect_mm(0.0, 0.0, 10.0, 10.0)
                } else {
                    rect_mm(0.0, 0.0, 14.0, 10.0)
                }],
                effective_layer_height: 0.2,
                ..SlicedRegion::default()
            },
            SlicedRegion {
                object_id: "obj_b".to_owned(),
                region_id: 0,
                polygons: vec![if global_layer_index == 0 {
                    rect_mm(20.0, 0.0, 30.0, 10.0)
                } else {
                    rect_mm(20.0, 0.0, 34.0, 10.0)
                }],
                infill_areas: vec![if global_layer_index == 0 {
                    rect_mm(20.0, 0.0, 30.0, 10.0)
                } else {
                    rect_mm(20.0, 0.0, 34.0, 10.0)
                }],
                effective_layer_height: 0.2,
                ..SlicedRegion::default()
            },
        ],
    };

    let mut blackboard = Blackboard::new(Arc::new(MeshIR::default()), 2);
    blackboard
        .commit_layer_plan(Arc::new(LayerPlanIR {
            global_layers: vec![
                GlobalLayer {
                    index: 0,
                    z: 0.2,
                    active_regions: vec![
                        ActiveRegion {
                            object_id: "obj_a".to_owned(),
                            effective_layer_height: 0.2,
                            ..ActiveRegion::default()
                        },
                        ActiveRegion {
                            object_id: "obj_b".to_owned(),
                            effective_layer_height: 0.2,
                            ..ActiveRegion::default()
                        },
                    ],
                    ..GlobalLayer::default()
                },
                GlobalLayer {
                    index: 1,
                    z: 0.4,
                    active_regions: vec![
                        ActiveRegion {
                            object_id: "obj_a".to_owned(),
                            effective_layer_height: 0.2,
                            ..ActiveRegion::default()
                        },
                        ActiveRegion {
                            object_id: "obj_b".to_owned(),
                            effective_layer_height: 0.2,
                            ..ActiveRegion::default()
                        },
                    ],
                    ..GlobalLayer::default()
                },
            ],
            object_participation: HashMap::from([
                (
                    "obj_a".to_owned(),
                    vec![
                        ObjectLayerRef {
                            local_layer_index: 0,
                            global_layer_index: 0,
                            effective_layer_height: 0.2,
                        },
                        ObjectLayerRef {
                            local_layer_index: 1,
                            global_layer_index: 1,
                            effective_layer_height: 0.2,
                        },
                    ],
                ),
                (
                    "obj_b".to_owned(),
                    vec![
                        ObjectLayerRef {
                            local_layer_index: 0,
                            global_layer_index: 0,
                            effective_layer_height: 0.2,
                        },
                        ObjectLayerRef {
                            local_layer_index: 1,
                            global_layer_index: 1,
                            effective_layer_height: 0.2,
                        },
                    ],
                ),
            ]),
            ..LayerPlanIR::default()
        }))
        .expect("commit layer plan");
    blackboard
        .commit_region_map(Arc::new(region_map))
        .expect("commit region map");
    blackboard
        .commit_slice_ir(Arc::new(vec![make_layer(0, 0.2), make_layer(1, 0.4)]))
        .expect("commit slice ir");
    blackboard
}

fn module_config_view() -> Arc<ConfigView> {
    Arc::new(ConfigView::from_map(HashMap::from([
        (
            "make_overhang_printable".to_owned(),
            ConfigValue::Bool(false),
        ),
        (
            "make_overhang_printable_angle".to_owned(),
            ConfigValue::Float(55.0),
        ),
        (
            "make_overhang_printable_hole_size".to_owned(),
            ConfigValue::Float(0.0),
        ),
    ])))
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

fn region_polygons(blackboard: &Blackboard, object_id: &str, layer: u32) -> Vec<ExPolygon> {
    let slices = blackboard.slice_ir().expect("slice ir committed");
    slices
        .iter()
        .find(|slice| slice.global_layer_index == layer)
        .expect("layer present")
        .regions
        .iter()
        .find(|region| region.object_id == object_id)
        .expect("region present")
        .polygons
        .clone()
}

#[test]
fn conical_overhang_per_object_isolation() {
    let config = module_config_view();
    let stage: StageId = STAGE_ID.into();
    let mut bb_wasm = two_object_blackboard();
    let mut bb_native = two_object_blackboard();
    let baseline_layer0_b = region_polygons(&bb_wasm, "obj_b", 0);
    let baseline_layer1_b = region_polygons(&bb_wasm, "obj_b", 1);
    let baseline_layer1_a = region_polygons(&bb_wasm, "obj_a", 1);

    let (wasm_updates, native_updates) = run_integrated_parity(
        IntegratedParitySpec {
            module_id: MODULE_ID.into(),
            wasm_path: workspace_root()
                .join("modules/core-modules/conical-overhang/conical-overhang.wasm"),
            stage: STAGE_ID.into(),
            version: SemVer {
                major: 1,
                minor: 0,
                patch: 0,
            },
            min_ir_schema: SemVer {
                major: 1,
                minor: 0,
                patch: 0,
            },
            max_ir_schema: SemVer {
                major: 5,
                minor: 0,
                patch: 0,
            },
            tier: slicer_schema::TIER_PREPASS.into(),
            claims: Vec::new(),
            config: Arc::clone(&config),
            native_entry: ConicalOverhangModule::__slicer_native_entry(),
        },
        |dispatcher, native_live, wasm_live, _native_module, _wasm_module| {
            let wasm_output = run_prepass_leg(dispatcher, &stage, wasm_live, &bb_wasm);
            let native_output = run_prepass_leg(dispatcher, &stage, native_live, &bb_native);
            (slice_updates(wasm_output), slice_updates(native_output))
        },
    );

    // WASM == native dispatch match.
    assert_eq!(
        wasm_updates, native_updates,
        "WASM and native legs must produce identical slice-transform updates"
    );
    let (polygon_updates, path_z_updates, uncompensated_updates) = wasm_updates;
    assert!(path_z_updates.is_empty());
    assert!(uncompensated_updates.is_empty());

    // Only object A's lower layer changed.
    assert_eq!(
        polygon_updates.len(),
        1,
        "only object A layer 0 may be rewritten: {:?}",
        polygon_updates
            .iter()
            .map(|(key, _)| key)
            .collect::<Vec<_>>()
    );
    let (key, polygons) = &polygon_updates[0];
    assert_eq!(key.object_id, "obj_a");
    assert_eq!(key.global_layer_index, 0);
    let (_, max_x) = x_extent_mm(polygons).expect("updated polygons non-empty");
    assert!(
        (max_x - 13.8).abs() < 1.0e-4,
        "object A layer 0 must grow to X-max 13.8 mm (45° × 0.2 mm inset), got {max_x}"
    );

    // Commit both legs and verify byte-identity of object B and of object A's
    // untouched upper layer, and identical committed SliceIR across legs.
    for (blackboard, label) in [(&mut bb_wasm, "wasm"), (&mut bb_native, "native")] {
        apply_slice_mutator_output(
            blackboard,
            SliceMutatorStage::SliceTransform,
            polygon_updates.clone(),
            Vec::new(),
            Vec::new(),
        )
        .expect("commit slice mutator output");
        assert_eq!(
            region_polygons(blackboard, "obj_b", 0),
            baseline_layer0_b,
            "{label}: object B layer 0 must remain byte-identical"
        );
        assert_eq!(
            region_polygons(blackboard, "obj_b", 1),
            baseline_layer1_b,
            "{label}: object B layer 1 must remain byte-identical"
        );
        assert_eq!(
            region_polygons(blackboard, "obj_a", 1),
            baseline_layer1_a,
            "{label}: object A upper layer must remain unchanged"
        );
        let committed_a0 = region_polygons(blackboard, "obj_a", 0);
        let (_, committed_max_x) = x_extent_mm(&committed_a0).expect("object A layer 0 non-empty");
        assert!(
            (committed_max_x - 13.8).abs() < 1.0e-4,
            "{label}: committed object A layer 0 X-max must be 13.8 mm, got {committed_max_x}"
        );
        let slices = blackboard.slice_ir().expect("slice ir");
        let a0 = slices
            .iter()
            .find(|slice| slice.global_layer_index == 0)
            .unwrap()
            .regions
            .iter()
            .find(|region| region.object_id == "obj_a")
            .unwrap();
        assert_eq!(
            a0.infill_areas, a0.polygons,
            "{label}: commit side effect updates infill_areas for the rewritten region"
        );
    }
    assert_eq!(
        bb_wasm.slice_ir().expect("wasm slice ir"),
        bb_native.slice_ir().expect("native slice ir"),
        "committed SliceIR must match across WASM and native legs"
    );
}

// ── AC-8: downstream prepass visibility ─────────────────────────────────────

fn single_object_region_map(enabled: bool) -> RegionMapIR {
    let mut region_map = RegionMapIR::default();
    let config = region_map.intern_config(run_config(Some(enabled), 45.0));
    for global_layer_index in 0..2 {
        region_map.entries.insert(
            RegionKey {
                global_layer_index,
                object_id: "ramp".to_owned(),
                region_id: 0,
                variant_chain: Vec::new(),
            },
            RegionPlan {
                config,
                ..RegionPlan::default()
            },
        );
    }
    region_map
}

fn run_conical_case(enabled: bool) -> Blackboard {
    let mut blackboard = Blackboard::new(Arc::new(ramp_mesh()), 2);
    blackboard
        .commit_layer_plan(Arc::new(single_object_layer_plan("ramp", 1.0)))
        .expect("commit layer plan");
    blackboard
        .commit_region_map(Arc::new(single_object_region_map(enabled)))
        .expect("commit region map");

    let module_config = Arc::new(ConfigView::from_map(HashMap::from([
        (
            "make_overhang_printable".to_owned(),
            ConfigValue::Bool(enabled),
        ),
        (
            "make_overhang_printable_angle".to_owned(),
            ConfigValue::Float(45.0),
        ),
        (
            "make_overhang_printable_hole_size".to_owned(),
            ConfigValue::Float(0.0),
        ),
    ])));
    let module: CompiledModule = CompiledModuleBuilder::new(MODULE_ID)
        .config_view(module_config)
        .build();
    let plan = ExecutionPlan {
        prepass_stages: vec![CompiledStage {
            stage_id: STAGE_ID.to_owned(),
            modules: vec![module],
        }],
        ..ExecutionPlan::default()
    };
    let dispatcher = WasmRuntimeDispatcher::new(Arc::clone(&wasm_cache::shared_engine()));
    let mut handles: HashMap<
        ModuleId,
        (
            Arc<WasmInstancePool>,
            Option<Arc<WasmComponent>>,
            Option<NativeStageEntry>,
        ),
    > = HashMap::new();
    handles.insert(
        MODULE_ID.to_owned(),
        (
            WasmInstancePool::placeholder(),
            None,
            Some(ConicalOverhangModule::__slicer_native_entry()),
        ),
    );
    execute_prepass_with_builtins_configured_instr(
        &plan,
        &mut blackboard,
        &dispatcher,
        &BTreeMap::new(),
        &ResolvedConfig::default(),
        &HashMap::new(),
        &ConfigBoundsIndex::empty(),
        &NoopInstrumentation,
        &handles,
    )
    .expect("prepass driver with conical-overhang must succeed");
    blackboard
}

fn overhang_area_mm2(blackboard: &Blackboard, layer: u32) -> f64 {
    let surface = blackboard
        .surface_classification()
        .expect("SurfaceClassificationIR committed");
    surface
        .overhang_areas
        .get("ramp")
        .and_then(|by_layer| by_layer.get(&layer))
        .map_or(0.0, |polygons| area_mm2(polygons))
}

fn bridge_area_mm2(blackboard: &Blackboard, layer: u32) -> f64 {
    let slices = blackboard.slice_ir().expect("SliceIR committed");
    let layer = slices
        .iter()
        .find(|slice| slice.global_layer_index == layer)
        .expect("layer present");
    let region = layer
        .regions
        .iter()
        .find(|region| region.object_id == "ramp")
        .expect("ramp region");
    area_mm2(&region.bridge_areas)
}

#[test]
fn conical_overhang_feeds_downstream_prepasses() {
    let disabled = run_conical_case(false);
    let enabled = run_conical_case(true);

    // Guard the fixtures actually sliced to the expected two-layer ramp.
    let disabled_layer0 = region_polygons(&disabled, "ramp", 0);
    let disabled_layer1 = region_polygons(&disabled, "ramp", 1);
    assert_eq!(
        x_extent_mm(&disabled_layer0).map(|(lo, hi)| (lo.round(), hi.round())),
        Some((0.0, 10.0)),
        "disabled fixture layer 0 must be [0, 10]"
    );
    assert_eq!(
        x_extent_mm(&disabled_layer1).map(|(lo, hi)| (lo.round(), hi.round())),
        Some((0.0, 15.0)),
        "disabled fixture layer 1 must be [0, 15]"
    );

    // The mutation landed on layer 0: [0,10] grows to X-max 14 (upper [0,15]
    // inset by 1.0 mm at 45°/layer_height=1.0).
    let enabled_layer0 = region_polygons(&enabled, "ramp", 0);
    let (_, enabled_max_x) = x_extent_mm(&enabled_layer0).expect("enabled layer 0");
    assert!(
        (enabled_max_x - 14.0).abs() < 1.0e-3,
        "enabled layer 0 must grow to X-max 14.0 mm, got {enabled_max_x}"
    );

    // PrePass::OverhangAnnotation sees the mutated geometry. The disabled
    // overhang is the 5 mm × 10 mm strip = 50 mm². Enabled, the 1 mm inset
    // grows layer 0 by [10,14] × [1,9] (4 mm × 8 mm = 32 mm²) — inset in Y as
    // well as X — leaving 50 - 32 = 18 mm² of unsupported overhang.
    let disabled_overhang = overhang_area_mm2(&disabled, 1);
    let enabled_overhang = overhang_area_mm2(&enabled, 1);
    assert!(
        (disabled_overhang - 50.0).abs() < 0.05,
        "disabled overhang area must be the 5 mm × 10 mm strip = 50 mm^2, got {disabled_overhang:.4}"
    );
    assert!(
        (enabled_overhang - 18.0).abs() < 0.1,
        "enabled overhang area must shrink to the hand-derived 18 mm^2, got {enabled_overhang:.4}"
    );
    assert!(
        enabled_overhang < disabled_overhang,
        "OverhangAnnotation must report strictly smaller unsupported area when enabled"
    );

    // PrePass::ShellClassification's classify_unsupported_bridges_in_slices
    // sees the same mutation: the layer-1 unsupported-bottom bridge area drops.
    let disabled_bridge = bridge_area_mm2(&disabled, 1);
    let enabled_bridge = bridge_area_mm2(&enabled, 1);
    assert!(
        disabled_bridge > 40.0 && disabled_bridge < 50.5,
        "disabled bridge area must reflect the ~50 mm^2 unsupported strip, got {disabled_bridge:.4}"
    );
    assert!(
        enabled_bridge < disabled_bridge,
        "ShellClassification bridge area must be strictly smaller when enabled \
         (disabled={disabled_bridge:.4}, enabled={enabled_bridge:.4})"
    );
}
