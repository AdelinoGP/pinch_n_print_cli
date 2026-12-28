//! Packet `orca-feature-gaps_49_elefant-foot-slice-postprocess` executor tests.
//!
//! - AC-6: coupled EFC taper + ADR-0077 pre-EFC reference footprint, with no
//!   spurious layer-1 rim observed by OverhangAnnotation, ShellClassification
//!   and SupportAnalysis (with and without a PaintSegmentation split).
//! - AC-8: per-object isolation through `slice-postprocess-view.region-config`,
//!   `MODIFIER_FOOTPRINT_REGION_ID` exclusion, WASM == native parity, and soft
//!   ordering after `com.core.conical-overhang`.

#![allow(missing_docs)]

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use slice_compensation::SliceCompensationModule;
use slicer_core::polygon_ops::expolygon_area;
use slicer_ir::region_id::MODIFIER_FOOTPRINT_REGION_ID;
use slicer_ir::{
    ActiveRegion, ConfigValue, ConfigView, ExPolygon, FacetPaintData, GlobalLayer,
    IndexedTriangleSet, LayerPlanIR, MeshIR, ObjectLayerRef, ObjectMesh, PaintLayer, PaintSemantic,
    PaintValue, Point2, Point3, Polygon, RegionKey, RegionMapIR, RegionPlan, ResolvedConfig,
    SemVer, SliceIR, SlicedRegion, StageId, SurfaceClassificationIR, Transform3d,
    CURRENT_SLICE_IR_SCHEMA_VERSION,
};
use slicer_runtime::slice_postprocess_commit::{apply_slice_mutator_output, SliceMutatorStage};
use slicer_runtime::{
    execute_prepass_with_builtins_configured_instr, Blackboard, CompiledModule,
    CompiledModuleBuilder, CompiledModuleLive, CompiledStage, ConfigBoundsIndex, ExecutionPlan,
    NoopInstrumentation, PrepassStageInput, PrepassStageOutput, PrepassStageRunner,
    WasmInstancePool, WasmRuntimeDispatcher,
};
use slicer_sdk::native::NativeStageEntry;

use crate::common::integrated_parity_harness::{run_integrated_parity, IntegratedParitySpec};
use crate::common::{prepass_input, wasm_cache};

const MODULE_ID: &str = "com.core.slice-compensation";
const STAGE_ID: &str = "PrePass::SliceTransform";
const OBJECT: &str = "obj";

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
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

fn area_mm2(polygons: &[ExPolygon]) -> f64 {
    polygons.iter().map(expolygon_area).sum::<f64>() / 1.0e8
}

fn x_extent_mm(polygons: &[ExPolygon]) -> Option<(f64, f64)> {
    let mut xs = polygons
        .iter()
        .flat_map(|poly| poly.contour.points.iter())
        .map(|point| point.x as f64 / 10_000.0);
    let first = xs.next()?;
    Some(xs.fold((first, first), |(lo, hi), x| (lo.min(x), hi.max(x))))
}

fn identity() -> Transform3d {
    let mut matrix = [0.0_f64; 16];
    matrix[0] = 1.0;
    matrix[5] = 1.0;
    matrix[10] = 1.0;
    matrix[15] = 1.0;
    Transform3d { matrix }
}

fn box_mesh(paint_material: bool) -> MeshIR {
    let mut mesh = IndexedTriangleSet::default();
    for z in [0.0_f32, 0.8] {
        for (x, y) in [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)] {
            mesh.vertices.push(Point3 { x, y, z });
        }
    }
    mesh.indices.extend([
        0, 2, 1, 0, 3, 2, // bottom
        4, 5, 6, 4, 6, 7, // top
    ]);
    for k in 0..4_u32 {
        let a = k;
        let b = (k + 1) % 4;
        mesh.indices.extend([a, b, b + 4, a, b + 4, a + 4]);
    }
    if paint_material {
        // Painted arm: one open wall ring per layer matching that layer's
        // post-compensation footprint, all painted material tool 1, plus each
        // ring's painted bottom face (canonical bottom-face dominance).
        let mut mesh = IndexedTriangleSet::default();
        let mut facet_values = Vec::new();
        let paint = Some(PaintValue::ToolIndex(1));
        let rings = [
            (0.1_f32, 9.9_f32, 0.0_f32, 0.3_f32),
            (0.033_333_3, 9.966_667, 0.3, 0.5),
            (-0.033_333_3, 10.033_333, 0.5, 0.7),
            (-0.1, 10.1, 0.7, 0.9),
        ];
        for (lo, hi, z0, z1) in rings {
            let base = mesh.vertices.len() as u32;
            for z in [z0, z1] {
                for (x, y) in [(lo, lo), (hi, lo), (hi, hi), (lo, hi)] {
                    mesh.vertices.push(Point3 { x, y, z });
                }
            }
            for k in 0..4_u32 {
                let a = base + k;
                let b = base + (k + 1) % 4;
                mesh.indices.extend([a, b, b + 4, a, b + 4, a + 4]);
                facet_values.extend([paint.clone(), paint.clone()]);
            }
            mesh.indices
                .extend([base, base + 2, base + 1, base, base + 3, base + 2]);
            facet_values.extend([paint.clone(), paint.clone()]);
        }
        return MeshIR {
            objects: vec![ObjectMesh {
                id: OBJECT.to_owned(),
                mesh,
                transform: identity(),
                paint_data: Some(FacetPaintData {
                    layers: vec![PaintLayer {
                        semantic: PaintSemantic::Material,
                        facet_values,
                        strokes: Vec::new(),
                    }],
                }),
                ..ObjectMesh::default()
            }],
            ..MeshIR::default()
        };
    }
    MeshIR {
        objects: vec![ObjectMesh {
            id: OBJECT.to_owned(),
            mesh,
            transform: identity(),
            paint_data: None,
            ..ObjectMesh::default()
        }],
        ..MeshIR::default()
    }
}

fn four_layer_plan() -> LayerPlanIR {
    let global_layers = (0..4_u32)
        .map(|index| GlobalLayer {
            index,
            z: 0.2 * (index + 1) as f32,
            active_regions: vec![ActiveRegion {
                object_id: OBJECT.to_owned(),
                effective_layer_height: 0.2,
                ..ActiveRegion::default()
            }],
            ..GlobalLayer::default()
        })
        .collect();
    let participation: Vec<ObjectLayerRef> = (0..4_u32)
        .map(|index| ObjectLayerRef {
            local_layer_index: index,
            global_layer_index: index,
            effective_layer_height: 0.2,
        })
        .collect();
    LayerPlanIR {
        global_layers,
        object_participation: HashMap::from([(OBJECT.to_owned(), participation)]),
        ..LayerPlanIR::default()
    }
}

fn primary_extensions(
    xy_contour: f64,
    xy_hole: f64,
    elefant_foot: f64,
    elefant_foot_layers: i64,
) -> BTreeMap<String, ConfigValue> {
    BTreeMap::from([
        (
            "xy_contour_compensation".to_owned(),
            ConfigValue::Float(xy_contour),
        ),
        (
            "xy_hole_compensation".to_owned(),
            ConfigValue::Float(xy_hole),
        ),
        (
            "elefant_foot_compensation".to_owned(),
            ConfigValue::Float(elefant_foot),
        ),
        (
            "elefant_foot_compensation_layers".to_owned(),
            ConfigValue::Int(elefant_foot_layers),
        ),
    ])
}

fn run_config_with_extensions(extensions: BTreeMap<String, ConfigValue>) -> ResolvedConfig {
    ResolvedConfig {
        line_width: 0.4,
        top_shell_layers: 3,
        // One bottom shell keeps Pass 2's shrinking-shadow cascade out of layer 1.
        bottom_shell_layers: 1,
        support_enabled: true,
        support_threshold_angle: 80.0,
        bridge_no_support: false,
        extensions,
        ..ResolvedConfig::default()
    }
}

/// Module config view carrying the helper keys the module reads globally and
/// the declared-key whitelist used for per-region config projection.
fn module_config_view() -> Arc<ConfigView> {
    let mut fields: HashMap<String, ConfigValue> = HashMap::from([
        ("support_raft_layers".to_owned(), ConfigValue::Int(0)),
        ("slice_closing_radius".to_owned(), ConfigValue::Float(0.049)),
        ("layer_height".to_owned(), ConfigValue::Float(0.2)),
        ("line_width".to_owned(), ConfigValue::Float(0.4)),
        ("nozzle_diameter".to_owned(), ConfigValue::Float(0.4)),
        ("outer_wall_line_width".to_owned(), ConfigValue::Float(0.0)),
        (
            "initial_layer_line_width".to_owned(),
            ConfigValue::Float(0.0),
        ),
        (
            "xy_contour_compensation".to_owned(),
            ConfigValue::Float(0.0),
        ),
        ("xy_hole_compensation".to_owned(), ConfigValue::Float(0.0)),
        (
            "elefant_foot_compensation".to_owned(),
            ConfigValue::Float(0.0),
        ),
        (
            "elefant_foot_compensation_layers".to_owned(),
            ConfigValue::Int(1),
        ),
    ]);
    fields.insert("layer_height".to_owned(), ConfigValue::Float(0.2));
    Arc::new(ConfigView::from_map(fields))
}

// ── AC-6: coupled taper + uncompensated footprint end-to-end ───────────────

fn run_compensation_pipeline(paint_material: bool) -> Blackboard {
    let config = run_config_with_extensions(primary_extensions(0.1, 0.0, 0.2, 3));
    let mut region_map = RegionMapIR::default();
    let config_id = region_map.intern_config(config.clone());
    let chains: Vec<Vec<(String, PaintValue)>> = if paint_material {
        vec![
            Vec::new(),
            vec![("material".to_owned(), PaintValue::ToolIndex(1))],
        ]
    } else {
        vec![Vec::new()]
    };
    for layer in 0..4_u32 {
        for variant_chain in &chains {
            region_map.entries.insert(
                RegionKey {
                    global_layer_index: layer,
                    object_id: OBJECT.to_owned(),
                    region_id: 0,
                    variant_chain: variant_chain.clone(),
                },
                RegionPlan {
                    config: config_id,
                    ..RegionPlan::default()
                },
            );
        }
    }

    let layers: Vec<SliceIR> = (0..4_u32)
        .map(|index| SliceIR {
            schema_version: CURRENT_SLICE_IR_SCHEMA_VERSION,
            global_layer_index: index,
            z: 0.2 * (index + 1) as f32,
            regions: vec![SlicedRegion {
                object_id: OBJECT.to_owned(),
                region_id: 0,
                polygons: vec![rect_mm(0.0, 0.0, 10.0, 10.0)],
                infill_areas: vec![rect_mm(0.0, 0.0, 10.0, 10.0)],
                effective_layer_height: 0.2,
                ..SlicedRegion::default()
            }],
        })
        .collect();

    let mut blackboard = Blackboard::new(Arc::new(box_mesh(paint_material)), 4);
    blackboard
        .commit_layer_plan(Arc::new(four_layer_plan()))
        .expect("layer plan");
    blackboard
        .commit_region_map(Arc::new(region_map))
        .expect("region map");
    blackboard
        .commit_surface_classification(Arc::new(SurfaceClassificationIR::default()))
        .expect("surface classification");
    blackboard
        .commit_slice_ir(Arc::new(layers))
        .expect("slice ir");

    let module: CompiledModule = CompiledModuleBuilder::new(MODULE_ID)
        .config_view(module_config_view())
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
        String,
        (
            Arc<WasmInstancePool>,
            Option<Arc<slicer_runtime::WasmComponent>>,
            Option<NativeStageEntry>,
        ),
    > = HashMap::new();
    handles.insert(
        MODULE_ID.to_owned(),
        (
            WasmInstancePool::placeholder(),
            None,
            Some(SliceCompensationModule::__slicer_native_entry()),
        ),
    );
    let resolved_configs = BTreeMap::from([(OBJECT.to_owned(), config.clone())]);
    let raw_config_source = HashMap::from([("line_width".to_owned(), ConfigValue::Float(0.4))]);
    execute_prepass_with_builtins_configured_instr(
        &plan,
        &mut blackboard,
        &dispatcher,
        &resolved_configs,
        &config,
        &raw_config_source,
        &ConfigBoundsIndex::empty(),
        &NoopInstrumentation,
        &handles,
    )
    .expect("prepass driver with slice-compensation must succeed");
    blackboard
}

fn layer_region_polygons(blackboard: &Blackboard, layer: u32) -> Vec<ExPolygon> {
    blackboard
        .slice_ir()
        .expect("SliceIR committed")
        .iter()
        .find(|slice| slice.global_layer_index == layer)
        .expect("layer present")
        .regions
        .iter()
        .filter(|region| region.object_id == OBJECT)
        .flat_map(|region| region.polygons.iter().cloned())
        .collect()
}

fn layer_reference_footprint(blackboard: &Blackboard, layer: u32) -> Vec<ExPolygon> {
    blackboard
        .slice_ir()
        .expect("SliceIR committed")
        .iter()
        .find(|slice| slice.global_layer_index == layer)
        .expect("layer present")
        .object_reference_footprint(OBJECT)
}

fn overhang_area_on_layer(blackboard: &Blackboard, layer: u32) -> f64 {
    blackboard
        .surface_classification()
        .and_then(|classification| classification.overhang_areas.get(OBJECT))
        .and_then(|layers| layers.get(&layer))
        .map_or(0.0, |polygons| area_mm2(polygons))
}

fn bridge_and_bottom_area_on_layer(blackboard: &Blackboard, layer: u32) -> f64 {
    blackboard
        .slice_ir()
        .expect("SliceIR committed")
        .iter()
        .find(|slice| slice.global_layer_index == layer)
        .expect("layer present")
        .regions
        .iter()
        .filter(|region| region.object_id == OBJECT)
        .map(|region| area_mm2(&region.bridge_areas) + area_mm2(&region.bottom_solid_fill))
        .sum()
}

fn support_candidate_area_on_layer(blackboard: &Blackboard, layer: u32) -> f64 {
    blackboard
        .support_analysis()
        .expect("SupportAnalysisIR committed")
        .candidates
        .iter()
        .filter(|candidate| candidate.source.global_layer_index == layer)
        .map(|candidate| area_mm2(&candidate.geometry))
        .sum()
}

fn assert_taper_and_footprint(blackboard: &Blackboard) {
    let efc = 0.2_f64;
    let layers = 3_u32;
    for layer in [0_u32, 1, 2, 3] {
        let polygons = layer_region_polygons(blackboard, layer);
        let (min_x, max_x) = x_extent_mm(&polygons).expect("non-empty layer polygons");
        let width = max_x - min_x;
        let expected_efc = if layer < layers {
            efc - (efc / f64::from(layers)) * f64::from(layer)
        } else {
            0.0
        };
        let expected_width = 10.2 - 2.0 * expected_efc;
        assert!(
            (width - expected_width).abs() <= 0.02,
            "layer {layer}: expected tapered width {expected_width:.4} mm, got {width:.4} (x range [{min_x:.4}, {max_x:.4}])"
        );
        let carriers: Vec<Option<Vec<ExPolygon>>> = blackboard
            .slice_ir()
            .expect("SliceIR committed")
            .iter()
            .find(|slice| slice.global_layer_index == layer)
            .expect("layer present")
            .regions
            .iter()
            .filter(|region| region.object_id == OBJECT)
            .map(|region| region.uncompensated_polygons.clone())
            .collect();
        if layer < layers {
            assert!(
                carriers.iter().any(|carrier| carrier.is_some()),
                "layer {layer}: must retain the per-region uncompensated carrier"
            );
            let footprint = layer_reference_footprint(blackboard, layer);
            let (fmin, fmax) = x_extent_mm(&footprint).expect("footprint polygons");
            assert!(
                (fmin + 0.1).abs() <= 0.02 && (fmax - 10.1).abs() <= 0.02,
                "layer {layer}: uncompensated footprint must be the post-XY 10.2 mm square, got [{fmin:.4}, {fmax:.4}]"
            );
            let footprint_area = area_mm2(&footprint);
            assert!(
                (footprint_area - 10.2 * 10.2).abs() <= 0.05,
                "layer {layer}: uncompensated footprint area must be 104.04 mm^2, got {footprint_area:.4}"
            );
        }
    }
    // Layer 3 is the first non-EFC layer: no uncompensated carrier at all.
    let layer3 = blackboard
        .slice_ir()
        .expect("SliceIR committed")
        .iter()
        .find(|slice| slice.global_layer_index == 3)
        .expect("layer 3");
    assert!(
        layer3
            .regions
            .iter()
            .all(|region| region.uncompensated_polygons.is_none()),
        "layer 3 must carry no EFC uncompensated_polygons"
    );
}

fn assert_no_spurious_rim(blackboard: &Blackboard) {
    let overhang = overhang_area_on_layer(blackboard, 1);
    assert!(
        overhang <= 1.0e-3,
        "OverhangAnnotation must report no spurious layer-1 rim, got {overhang:.4} mm^2"
    );
    let bridge_bottom = bridge_and_bottom_area_on_layer(blackboard, 1);
    assert!(
        bridge_bottom <= 1.0e-3,
        "ShellClassification must report no spurious layer-1 bridge/bottom rim, got {bridge_bottom:.4} mm^2"
    );
    let support = support_candidate_area_on_layer(blackboard, 1);
    assert!(
        support <= 1.0e-3,
        "SupportAnalysis must report no spurious layer-1 support rim, got {support:.4} mm^2"
    );
}

/// AC-6: coupled EFC taper + ADR-0077 un-EFC footprint, including downstream
/// OverhangAnnotation / ShellClassification / SupportAnalysis and the
/// PaintSegmentation split.
#[test]
fn slice_compensation_uncompensated_footprint_end_to_end() {
    let unpainted = run_compensation_pipeline(false);
    assert_taper_and_footprint(&unpainted);
    assert_no_spurious_rim(&unpainted);

    let painted = run_compensation_pipeline(true);
    // Precondition: paint segmentation really split layer 0 into material(1).
    let painted_split = painted
        .slice_ir()
        .expect("SliceIR committed")
        .iter()
        .find(|slice| slice.global_layer_index == 0)
        .expect("layer 0")
        .regions
        .iter()
        .any(|region| {
            region.object_id == OBJECT
                && region.variant_chain == vec![("material".to_owned(), PaintValue::ToolIndex(1))]
                && !region.polygons.is_empty()
        });
    assert!(
        painted_split,
        "fixture precondition: painted mesh must split layer 0 into a material(1) region"
    );
    assert_taper_and_footprint(&painted);
    assert_no_spurious_rim(&painted);
}

// ── AC-8: per-object isolation, modifier exclusion, WASM == native ─────────

fn key(layer: u32, object_id: &str, region_id: u64) -> RegionKey {
    RegionKey {
        global_layer_index: layer,
        object_id: object_id.to_owned(),
        region_id,
        variant_chain: Vec::new(),
    }
}

fn per_object_blackboard() -> Blackboard {
    let config_a = run_config_with_extensions(primary_extensions(0.1, 0.0, 0.2, 3));
    let config_b = run_config_with_extensions(primary_extensions(0.0, 0.0, 0.0, 1));
    let mut region_map = RegionMapIR::default();
    let config_a_id = region_map.intern_config(config_a);
    let config_b_id = region_map.intern_config(config_b);
    for layer in 0..2_u32 {
        region_map.entries.insert(
            key(layer, "obj_a", 0),
            RegionPlan {
                config: config_a_id,
                ..RegionPlan::default()
            },
        );
        region_map.entries.insert(
            key(layer, "obj_b", 0),
            RegionPlan {
                config: config_b_id,
                ..RegionPlan::default()
            },
        );
    }
    let make_layer = |layer: u32| SliceIR {
        schema_version: CURRENT_SLICE_IR_SCHEMA_VERSION,
        global_layer_index: layer,
        z: 0.2 * (layer + 1) as f32,
        regions: vec![
            SlicedRegion {
                object_id: "obj_a".to_owned(),
                region_id: 0,
                polygons: vec![rect_mm(0.0, 0.0, 10.0, 10.0)],
                infill_areas: vec![rect_mm(0.0, 0.0, 10.0, 10.0)],
                effective_layer_height: 0.2,
                ..SlicedRegion::default()
            },
            SlicedRegion {
                object_id: "obj_b".to_owned(),
                region_id: 0,
                polygons: vec![rect_mm(20.0, 0.0, 30.0, 10.0)],
                infill_areas: vec![rect_mm(20.0, 0.0, 30.0, 10.0)],
                effective_layer_height: 0.2,
                ..SlicedRegion::default()
            },
        ],
    };
    let global_layers = (0..2_u32)
        .map(|index| GlobalLayer {
            index,
            z: 0.2 * (index + 1) as f32,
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
        })
        .collect();
    let participation = |_object: &str| {
        (0..2_u32)
            .map(|index| ObjectLayerRef {
                local_layer_index: index,
                global_layer_index: index,
                effective_layer_height: 0.2,
            })
            .collect::<Vec<_>>()
    };
    let plan = LayerPlanIR {
        global_layers,
        object_participation: HashMap::from([
            ("obj_a".to_owned(), participation("obj_a")),
            ("obj_b".to_owned(), participation("obj_b")),
        ]),
        ..LayerPlanIR::default()
    };
    let mut blackboard = Blackboard::new(Arc::new(MeshIR::default()), 2);
    blackboard
        .commit_layer_plan(Arc::new(plan))
        .expect("commit layer plan");
    blackboard
        .commit_region_map(Arc::new(region_map))
        .expect("commit region map");
    blackboard
        .commit_slice_ir(Arc::new(vec![make_layer(0), make_layer(1)]))
        .expect("commit slice ir");
    blackboard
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

fn object_polygons(blackboard: &Blackboard, object_id: &str, layer: u32) -> Vec<ExPolygon> {
    blackboard
        .slice_ir()
        .expect("slice ir committed")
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

/// AC-8: per-object isolation through `slice-postprocess-view.region-config`
/// with WASM == native parity.
#[test]
fn slice_compensation_per_object_isolation_wasm_native_parity() {
    let stage: StageId = STAGE_ID.into();
    let mut bb_wasm = per_object_blackboard();
    let mut bb_native = per_object_blackboard();
    let baseline_b0 = object_polygons(&bb_wasm, "obj_b", 0);
    let baseline_b1 = object_polygons(&bb_wasm, "obj_b", 1);

    let (wasm_updates, native_updates) = run_integrated_parity(
        IntegratedParitySpec {
            module_id: MODULE_ID.into(),
            wasm_path: workspace_root()
                .join("modules/core-modules/slice-compensation/slice-compensation.wasm"),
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
            config: module_config_view(),
            native_entry: SliceCompensationModule::__slicer_native_entry(),
        },
        |dispatcher, native_live, wasm_live, _native_module, _wasm_module| {
            let wasm_output = run_prepass_leg(dispatcher, &stage, wasm_live, &bb_wasm);
            let native_output = run_prepass_leg(dispatcher, &stage, native_live, &bb_native);
            (slice_updates(wasm_output), slice_updates(native_output))
        },
    );

    assert_eq!(
        wasm_updates, native_updates,
        "WASM and native legs must produce identical slice-transform updates"
    );
    let (polygon_updates, path_z_updates, uncompensated_updates) = wasm_updates;
    assert!(path_z_updates.is_empty());
    assert!(
        polygon_updates
            .iter()
            .all(|(key, _)| key.object_id == "obj_a"),
        "only object A may be rewritten: {:?}",
        polygon_updates
            .iter()
            .map(|(key, _)| key)
            .collect::<Vec<_>>()
    );
    assert_eq!(
        polygon_updates.len(),
        2,
        "both object A layers must be rewritten"
    );
    assert!(
        uncompensated_updates
            .iter()
            .all(|(key, _)| key.object_id == "obj_a"),
        "uncompensated footprint updates must be confined to object A"
    );
    assert_eq!(
        uncompensated_updates.len(),
        2,
        "object A layers 0 and 1 must emit uncompensated footprints"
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
        assert_eq!(
            object_polygons(blackboard, "obj_b", 0),
            baseline_b0,
            "{label}: object B layer 0 must remain byte-identical"
        );
        assert_eq!(
            object_polygons(blackboard, "obj_b", 1),
            baseline_b1,
            "{label}: object B layer 1 must remain byte-identical"
        );
        let a0 = object_polygons(blackboard, "obj_a", 0);
        let (min_x, max_x) = x_extent_mm(&a0).expect("object A layer 0 non-empty");
        assert!(
            (min_x - 0.1).abs() <= 0.02 && (max_x - 9.9).abs() <= 0.02,
            "{label}: object A layer 0 must apply XY+EFC to [0.1, 9.9], got [{min_x:.4}, {max_x:.4}]"
        );
        let footprint = blackboard
            .slice_ir()
            .expect("slice ir")
            .iter()
            .find(|slice| slice.global_layer_index == 0)
            .expect("layer 0")
            .regions
            .iter()
            .find(|region| region.object_id == "obj_a")
            .expect("obj_a region")
            .uncompensated_polygons
            .clone()
            .expect("object A layer 0 uncompensated footprint");
        let (fmin, fmax) = x_extent_mm(&footprint).expect("footprint non-empty");
        assert!(
            (fmin + 0.1).abs() <= 0.02 && (fmax - 10.1).abs() <= 0.02,
            "{label}: object A layer 0 uncompensated footprint must be post-XY 10.2 mm square, got [{fmin:.4}, {fmax:.4}]"
        );
    }
    assert_eq!(
        bb_wasm.slice_ir().expect("wasm slice ir"),
        bb_native.slice_ir().expect("native slice ir"),
        "committed SliceIR must match across WASM and native legs"
    );
}

/// AC-8: `MODIFIER_FOOTPRINT_REGION_ID` is excluded from processing and from
/// single-/multi-region classification.
#[test]
fn slice_compensation_modifier_footprint_excluded() {
    let config = run_config_with_extensions(primary_extensions(0.1, 0.0, 0.0, 1));
    let mut region_map = RegionMapIR::default();
    let config_id = region_map.intern_config(config);
    for region_id in [0_u64, MODIFIER_FOOTPRINT_REGION_ID] {
        region_map.entries.insert(
            key(0, OBJECT, region_id),
            RegionPlan {
                config: config_id,
                ..RegionPlan::default()
            },
        );
    }
    let layer = SliceIR {
        schema_version: CURRENT_SLICE_IR_SCHEMA_VERSION,
        global_layer_index: 0,
        z: 0.2,
        regions: vec![
            SlicedRegion {
                object_id: OBJECT.to_owned(),
                region_id: 0,
                polygons: vec![rect_mm(0.0, 0.0, 10.0, 10.0)],
                infill_areas: vec![rect_mm(0.0, 0.0, 10.0, 10.0)],
                effective_layer_height: 0.2,
                ..SlicedRegion::default()
            },
            SlicedRegion {
                object_id: OBJECT.to_owned(),
                region_id: MODIFIER_FOOTPRINT_REGION_ID,
                polygons: vec![rect_mm(2.0, 2.0, 8.0, 8.0)],
                infill_areas: vec![rect_mm(2.0, 2.0, 8.0, 8.0)],
                effective_layer_height: 0.2,
                ..SlicedRegion::default()
            },
        ],
    };
    let plan = LayerPlanIR {
        global_layers: vec![GlobalLayer {
            index: 0,
            z: 0.2,
            active_regions: vec![ActiveRegion {
                object_id: OBJECT.to_owned(),
                effective_layer_height: 0.2,
                ..ActiveRegion::default()
            }],
            ..GlobalLayer::default()
        }],
        ..LayerPlanIR::default()
    };
    let mut blackboard = Blackboard::new(Arc::new(MeshIR::default()), 1);
    blackboard
        .commit_layer_plan(Arc::new(plan))
        .expect("commit layer plan");
    blackboard
        .commit_region_map(Arc::new(region_map))
        .expect("commit region map");
    blackboard
        .commit_slice_ir(Arc::new(vec![layer]))
        .expect("commit slice ir");

    let module: CompiledModule = CompiledModuleBuilder::new(MODULE_ID)
        .config_view(module_config_view())
        .build();
    let live = CompiledModuleLive::new(
        module.module_id(),
        WasmInstancePool::placeholder(),
        None,
        module.claims(),
        Arc::clone(module.config_view()),
    )
    .with_native_entry(SliceCompensationModule::__slicer_native_entry());
    let dispatcher = WasmRuntimeDispatcher::new(Arc::clone(&wasm_cache::shared_engine()));
    let output = run_prepass_leg(&dispatcher, &STAGE_ID.into(), &live, &blackboard);
    let (polygon_updates, path_z_updates, uncompensated_updates) = slice_updates(output);
    assert!(path_z_updates.is_empty());
    assert!(
        uncompensated_updates.is_empty(),
        "zero EFC must emit no uncompensated footprints"
    );
    assert_eq!(
        polygon_updates.len(),
        1,
        "only the normal region may be updated, got {:?}",
        polygon_updates
            .iter()
            .map(|(key, _)| key)
            .collect::<Vec<_>>()
    );
    let (update_key, polygons) = &polygon_updates[0];
    assert_eq!(update_key.region_id, 0);
    assert_ne!(update_key.region_id, MODIFIER_FOOTPRINT_REGION_ID);
    let (min_x, max_x) = x_extent_mm(polygons).expect("updated polygons non-empty");
    assert!(
        (min_x + 0.1).abs() <= 1.0e-3 && (max_x - 10.1).abs() <= 1.0e-3,
        "normal region must be handled as single-region XY +0.1, got [{min_x:.4}, {max_x:.4}]"
    );
}

/// AC-8 (implementation plan): soft ordering after `com.core.conical-overhang`
/// when both modules are loaded and when conical overhang is unloaded.
#[test]
fn slice_compensation_soft_order_after_conical_overhang() {
    use slicer_scheduler::manifest::load_module_from_paths;
    use slicer_scheduler::Producer;
    use slicer_scheduler::{build_intra_stage_dag, topological_sort};

    let modules_dir = workspace_root().join("modules/core-modules");
    let conical_path = modules_dir.join("conical-overhang/conical-overhang.toml");
    let conical_wasm = modules_dir.join("conical-overhang/conical-overhang.wasm");
    let comp_path = modules_dir.join("slice-compensation/slice-compensation.toml");
    let comp_wasm = modules_dir.join("slice-compensation/slice-compensation.wasm");
    let comp =
        load_module_from_paths(&comp_path, &comp_wasm).expect("load slice-compensation module");
    let conical =
        load_module_from_paths(&conical_path, &conical_wasm).expect("load conical-overhang module");

    assert_eq!(comp.priority(), 200);
    assert_eq!(comp.after(), ["com.core.conical-overhang".to_owned()]);

    let sort = |modules: &[slicer_scheduler::LoadedModule]| -> Vec<String> {
        let producers: Vec<&dyn Producer> = modules
            .iter()
            .map(|module| module as &dyn Producer)
            .collect();
        let nodes = build_intra_stage_dag(STAGE_ID.to_owned(), &producers)
            .expect("intra-stage DAG construction");
        topological_sort(&nodes).expect("soft ordering must not cycle")
    };

    for order in [
        vec![conical.clone(), comp.clone()],
        vec![comp.clone(), conical.clone()],
    ] {
        assert_eq!(
            sort(&order),
            vec![
                "com.core.conical-overhang".to_owned(),
                "com.core.slice-compensation".to_owned(),
            ],
            "slice-compensation must run after conical-overhang regardless of load order"
        );
    }

    assert_eq!(
        sort(&[comp]),
        vec!["com.core.slice-compensation".to_owned()],
        "unloading conical-overhang must ignore the soft `after` declaration without error"
    );
}
