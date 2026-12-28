#![allow(missing_docs)]

use std::sync::Arc;

use sdk_layer_infill_guest::SdkLayerInfillModule;
use slicer_ir::{
    ConfigView, ExPolygon, ExtrusionPath3D, ExtrusionRole, GlobalLayer, LayerStageCommit, Point2,
    Point3WithWidth, Polygon, SemVer, SliceIR, SlicedRegion, StageId,
};
use slicer_runtime::instance_pool::{build_wasm_instance_pool, WasmArtifactMetadata};
use slicer_runtime::slice_postprocess_commit::{apply_slice_mutator_output, SliceMutatorStage};
use slicer_runtime::{
    Blackboard, CompiledModuleBuilder, CompiledModuleLive, LayerArena, LayerStageRunner,
    LoadedModuleBuilder, PrepassStageOutput, PrepassStageRunner, WasmInstancePool,
    WasmRuntimeDispatcher,
};
use slicer_sdk::builders::SupportOutputBuilder;
use slicer_sdk::error::ModuleError;
use slicer_sdk::native::NativePrepassResponse;
use slicer_sdk::native::{
    NativeLayerRequest, NativeLayerResponse, NativePrepassRequest, NativeStageEntry,
};
use slicer_sdk::prepass_builders::{
    LayerPlanOutput, MeshAnalysisOutput, SeamPlanningOutput, SlicePostProcessOutput,
    SupportGeometryOutput,
};
use slicer_sdk::prepass_types::{
    FacetAnnotation, FacetClass, LayerProposal, RegionLayerProposal, ScoredSeamCandidate,
    SeamPlanEntry, SeamReason, SupportPlanEntry, SurfaceGroupProposal,
};
use slicer_wasm_host::marshal::native::commit_native_prepass_response;

use crate::common::wasm_cache;
use slicer_sdk::test_support::fixtures::extrusion_path3d_base;

fn non_empty_slice() -> SliceIR {
    SliceIR {
        schema_version: SemVer {
            major: 1,
            minor: 0,
            patch: 0,
        },
        global_layer_index: 5,
        z: 1.0,
        regions: vec![SlicedRegion {
            object_id: "parity-object".to_string(),
            region_id: 0,
            polygons: vec![ExPolygon {
                contour: Polygon {
                    points: vec![
                        Point2 { x: 0, y: 0 },
                        Point2 { x: 10_000, y: 0 },
                        Point2 {
                            x: 10_000,
                            y: 10_000,
                        },
                    ],
                },
                holes: Vec::new(),
            }],
            ..Default::default()
        }],
    }
}

fn support_slice() -> SliceIR {
    let mut slice = non_empty_slice();
    slice.regions = vec![
        SlicedRegion {
            object_id: "support-object-a".to_string(),
            region_id: 7,
            ..slice.regions[0].clone()
        },
        SlicedRegion {
            object_id: "support-object-b".to_string(),
            region_id: 11,
            ..slice.regions[0].clone()
        },
    ];
    slice
}

fn support_path(x: f32) -> ExtrusionPath3D {
    ExtrusionPath3D {
        points: vec![
            Point3WithWidth {
                x,
                y: 0.0,
                z: 1.0,
                width: 0.4,
                flow_factor: 1.0,
                ..Default::default()
            },
            Point3WithWidth {
                x: x + 1.0,
                y: 0.0,
                z: 1.0,
                width: 0.4,
                flow_factor: 1.0,
                ..Default::default()
            },
        ],
        ..extrusion_path3d_base(ExtrusionRole::SupportMaterial)
    }
}

fn native_support_entry(_: &NativeLayerRequest) -> Result<NativeLayerResponse, ModuleError> {
    let mut support = SupportOutputBuilder::new();
    support.begin_region("support-object-a", 7, &[]);
    support.push_support_path(support_path(0.0))?;
    support.begin_region("support-object-b", 11, &[]);
    support.push_interface_path(support_path(10.0), true)?;
    support.push_raft_path(support_path(20.0))?;
    // exhaustive: test-only native layer response; every stage slot named explicitly by this parity fixture
    Ok(NativeLayerResponse {
        infill: None,
        perimeters: None,
        support: Some(slicer_sdk::native::NativeSupportOutput {
            output: support,
            collection: slicer_sdk::LayerCollectionBuilder::new(),
        }),
        path_optimization: None,
        anchored_events: None,
    })
}

fn module_id() -> slicer_ir::ModuleId {
    "com.test.sdk-layer-infill-parity".to_string()
}

/// Config for both legs of the parity pair. `custom_paint_case = "control"`
/// makes the guest call `output.begin_region(..)` before pushing, so the pushed
/// path carries an explicit origin on both legs. That is the parity surface the
/// custom-paint contract suite already pins across the wasm and native legs
/// (`crates/slicer-wasm-host/tests/contract/custom_paint_guest_output_fatal_tdd.rs`,
/// `LEGS`), and every core module that emits per-region output tags the same way
/// (all four infill modules call `begin_region`), so this is the representative
/// production shape.
///
/// The untagged-push contract is pinned separately by
/// `native_dispatch_matches_wasm_content_for_untagged_push`.
fn parity_config() -> ConfigView {
    ConfigView::from_map(std::collections::HashMap::from([(
        "custom_paint_case".to_string(),
        slicer_ir::ConfigValue::String("control".to_string()),
    )]))
}

fn commit_fixture_region_map(blackboard: &mut Blackboard, slice: &SliceIR, config: &ConfigView) {
    use slicer_ir::{RegionKey, RegionMapIR, RegionPlan, ResolvedConfig};
    let mut map = RegionMapIR::default();
    let config = map.intern_config(ResolvedConfig {
        extensions: config
            .iter_entries()
            .map(|(key, value)| (key.to_owned(), value.clone()))
            .collect(),
        ..Default::default()
    });
    for region in &slice.regions {
        map.entries.insert(
            RegionKey {
                global_layer_index: slice.global_layer_index,
                object_id: region.object_id.clone(),
                region_id: region.region_id,
                variant_chain: region.variant_chain.clone(),
            },
            RegionPlan {
                config,
                ..Default::default()
            },
        );
    }
    blackboard
        .commit_region_map(Arc::new(map))
        .expect("commit exact fixture region map");
}

fn wasm_live<'a>(
    module: &'a slicer_runtime::CompiledModule,
) -> (CompiledModuleLive<'a>, Arc<slicer_runtime::WasmComponent>) {
    let loaded = LoadedModuleBuilder::new(
        module.module_id().as_str(),
        SemVer {
            major: 1,
            minor: 0,
            patch: 0,
        },
        "Layer::Infill",
        std::path::PathBuf::from("/dev/null"),
    )
    .min_host_version(SemVer {
        major: 0,
        minor: 1,
        patch: 0,
    })
    .min_ir_schema(SemVer {
        major: 1,
        minor: 0,
        patch: 0,
    })
    .max_ir_schema(SemVer {
        major: 2,
        minor: 0,
        patch: 0,
    })
    .layer_parallel_safe(true)
    .build();
    let pool = Arc::new(
        build_wasm_instance_pool(
            loaded.id(),
            loaded.stage(),
            loaded.layer_parallel_safe(),
            1,
            WasmArtifactMetadata {
                uses_shared_memory: false,
            },
        )
        .expect("build instance pool"),
    );
    let component = wasm_cache::compiled_guest("sdk-layer-infill-guest");
    let live = CompiledModuleLive::new(
        module.module_id(),
        pool,
        Some(Arc::clone(&component)),
        module.claims(),
        Arc::clone(module.config_view()),
    );
    (live, component)
}

fn run_pair() -> (LayerStageCommit, LayerStageCommit) {
    run_pair_with(parity_config(), non_empty_slice())
}

/// Two regions of one object, so "the last adapted region" (the wasm host's
/// untagged fallback) is distinguishable from the first region and from the
/// synthetic empty-origin bucket.
fn two_region_slice() -> SliceIR {
    let mut slice = non_empty_slice();
    let first = slice.regions[0].clone();
    slice.regions.push(SlicedRegion {
        region_id: 1,
        ..first
    });
    slice
}

fn run_pair_with(config: ConfigView, slice: SliceIR) -> (LayerStageCommit, LayerStageCommit) {
    let engine = wasm_cache::shared_engine();
    let dispatcher = WasmRuntimeDispatcher::new(Arc::clone(&engine));
    let wasm_module = CompiledModuleBuilder::new(module_id())
        .config_view(Arc::new(config.clone()))
        .build();
    let native_module = CompiledModuleBuilder::new(module_id())
        .config_view(Arc::new(config))
        .build();
    let (wasm_live, _component) = wasm_live(&wasm_module);
    let native_live = CompiledModuleLive::new(
        native_module.module_id(),
        WasmInstancePool::placeholder(),
        None,
        native_module.claims(),
        Arc::clone(native_module.config_view()),
    )
    .with_native_entry(SdkLayerInfillModule::__slicer_native_entry());
    let mut bb = Blackboard::new(Arc::new(slicer_ir::MeshIR::default()), 1);
    commit_fixture_region_map(&mut bb, &slice, wasm_module.config_view());
    let mut wasm_arena = LayerArena::new();
    let mut native_arena = LayerArena::new();
    wasm_arena.set_slice(slice.clone()).expect("set wasm slice");
    native_arena.set_slice(slice).expect("set native slice");
    let layer = GlobalLayer {
        index: 5,
        z: 1.0,
        ..Default::default()
    };
    let stage: StageId = "Layer::Infill".to_string();
    let wasm_index = crate::common::selection_for_module(
        &stage,
        &layer,
        &wasm_module,
        &bb,
        wasm_arena.slice(),
        None,
    )
    .expect("build wasm selection index");
    let native_index = crate::common::selection_for_module(
        &stage,
        &layer,
        &native_module,
        &bb,
        native_arena.slice(),
        None,
    )
    .expect("build native selection index");
    let mut wasm_input = crate::common::layer_input(
        &bb,
        &wasm_arena,
        wasm_index
            .selection_for(layer.index, wasm_module.module_id())
            .expect("bound wasm selection"),
    );
    let mut native_input = crate::common::layer_input(
        &bb,
        &native_arena,
        native_index
            .selection_for(layer.index, native_module.module_id())
            .expect("bound native selection"),
    );
    wasm_input.paint_regions = Some(());
    native_input.paint_regions = Some(());
    let wasm = LayerStageRunner::run_stage(&dispatcher, &stage, &layer, &wasm_live, wasm_input)
        .expect("wasm dispatch")
        .expect("wasm commit");
    let native =
        LayerStageRunner::run_stage(&dispatcher, &stage, &layer, &native_live, native_input)
            .expect("native dispatch")
            .expect("native commit");
    (wasm, native)
}

fn run_native_only() -> LayerStageCommit {
    let engine = wasm_cache::shared_engine();
    let dispatcher = WasmRuntimeDispatcher::new(Arc::clone(&engine));
    let native_module = CompiledModuleBuilder::new(module_id())
        .config_view(Arc::new(parity_config()))
        .build();
    let native_live = CompiledModuleLive::new(
        native_module.module_id(),
        WasmInstancePool::placeholder(),
        None,
        native_module.claims(),
        Arc::clone(native_module.config_view()),
    )
    .with_native_entry(SdkLayerInfillModule::__slicer_native_entry());
    let mut bb = Blackboard::new(Arc::new(slicer_ir::MeshIR::default()), 1);
    commit_fixture_region_map(&mut bb, &non_empty_slice(), native_module.config_view());
    let mut arena = LayerArena::new();
    arena
        .set_slice(non_empty_slice())
        .expect("set native slice");
    let layer = GlobalLayer {
        index: 5,
        z: 1.0,
        ..Default::default()
    };
    let stage: StageId = "Layer::Infill".to_string();
    let index = crate::common::selection_for_module(
        &stage,
        &layer,
        &native_module,
        &bb,
        arena.slice(),
        None,
    )
    .expect("build native selection index");
    let mut input = crate::common::layer_input(
        &bb,
        &arena,
        index
            .selection_for(layer.index, native_module.module_id())
            .expect("bound native selection"),
    );
    input.paint_regions = Some(());
    LayerStageRunner::run_stage(&dispatcher, &stage, &layer, &native_live, input)
        .expect("native dispatch")
        .expect("native commit")
}

#[test]
fn native_dispatch_matches_wasm_content() {
    let (wasm, native) = run_pair();
    let LayerStageCommit::Infill(infill) = &wasm else {
        panic!("expected an infill commit from the wasm leg, got {wasm:?}");
    };
    assert!(
        infill
            .regions
            .iter()
            .any(|region| !region.sparse_infill.is_empty()),
        "parity precondition: the fixture must commit at least one region with at \
         least one sparse-infill path"
    );
    // Pin what the tagged-origin fixture actually commits, so the full-commit
    // equality below is a comparison of real content rather than two
    // coincidentally-empty payloads.
    assert_eq!(infill.regions.len(), 1, "one tagged region expected");
    let region = &infill.regions[0];
    assert_eq!(region.object_id, "parity-object");
    assert_eq!(region.region_id, 0);
    assert!(
        !region.variant_chain.is_empty(),
        "the control case pushes a tagged chain, so the committed region must carry one"
    );
    assert_eq!(
        region.sparse_infill.len(),
        1,
        "one sparse-infill path expected"
    );
    let path = &region.sparse_infill[0];
    assert_eq!(
        path.points.len(),
        2,
        "the control case pushes a two-point path"
    );
    assert_eq!(path.role, ExtrusionRole::SparseInfill);
    assert_eq!(
        path.points[0].z, 1.0,
        "the pushed path must keep the region's z"
    );
    assert_eq!(
        wasm, native,
        "native and wasm legs must commit identical infill content for the same \
         tagged module output (region identity, variant chain, path geometry)"
    );
}

/// An untagged push (no `begin_region`) must land in the same region on both
/// legs. The wasm host tags it from the last slice-region view the macro glue
/// touched; the native leg reproduces that via
/// `native_untagged_origin_fallback`. Before that fallback the native leg
/// committed `object_id ""` plus a synthetic empty `InfillRaftRegion`.
#[test]
fn native_dispatch_matches_wasm_content_for_untagged_push() {
    let (wasm, native) = run_pair_with(ConfigView::default(), two_region_slice());
    let LayerStageCommit::Infill(infill) = &wasm else {
        panic!("expected an infill commit from the wasm leg, got {wasm:?}");
    };
    assert_eq!(
        infill.regions.len(),
        1,
        "the untagged witness push lands in exactly one region: {infill:?}"
    );
    let region = &infill.regions[0];
    assert_eq!(
        (region.object_id.as_str(), region.region_id),
        ("parity-object", 1),
        "the wasm host tags an untagged push with the LAST adapted slice region"
    );
    assert_eq!(region.sparse_infill.len(), 1, "one witness path expected");
    assert!(
        infill.raft_regions.is_empty(),
        "an untagged sparse push must not mint a synthetic raft region: {:?}",
        infill.raft_regions
    );
    assert_eq!(
        wasm, native,
        "native and wasm legs must commit identical infill content for the same          untagged module output"
    );
}

#[test]
fn native_dispatch_without_component() {
    let (wasm, _native) = run_pair();
    assert_eq!(
        run_native_only(),
        wasm,
        "the component-less native leg must commit the same content as the paired wasm leg"
    );
}

#[test]
fn native_support_dispatch_preserves_per_region_origins() {
    let engine = wasm_cache::shared_engine();
    let dispatcher = WasmRuntimeDispatcher::new(Arc::clone(&engine));
    let module = CompiledModuleBuilder::new("com.test.native-support-origins".to_string())
        .config_view(Arc::new(ConfigView::new()))
        .build();
    let live = CompiledModuleLive::new(
        module.module_id(),
        WasmInstancePool::placeholder(),
        None,
        module.claims(),
        Arc::clone(module.config_view()),
    )
    .with_native_entry(NativeStageEntry::Layer(native_support_entry));
    let mut blackboard = Blackboard::new(Arc::new(slicer_ir::MeshIR::default()), 1);
    commit_fixture_region_map(&mut blackboard, &support_slice(), module.config_view());
    let mut arena = LayerArena::new();
    arena.set_slice(support_slice()).expect("set support slice");
    let layer = GlobalLayer {
        index: 5,
        z: 1.0,
        ..Default::default()
    };
    let index = crate::common::selection_for_module(
        "Layer::Support",
        &layer,
        &module,
        &blackboard,
        arena.slice(),
        None,
    )
    .expect("build support selection index");
    let input = crate::common::layer_input(
        &blackboard,
        &arena,
        index
            .selection_for(layer.index, module.module_id())
            .expect("bound support selection"),
    );
    let commit = LayerStageRunner::run_stage(
        &dispatcher,
        &"Layer::Support".to_string(),
        &layer,
        &live,
        input,
    )
    .expect("native support dispatch")
    .expect("native support commit");

    let LayerStageCommit::Support(support) = commit else {
        panic!("expected support commit");
    };
    assert_eq!(support.entries.len(), 3);
    assert_eq!(support.entries[0].object_id, "support-object-a");
    assert_eq!(support.entries[0].region_id, 7);
    assert_eq!(support.entries[0].paths.len(), 1);
    assert_eq!(support.entries[1].object_id, "support-object-b");
    assert_eq!(support.entries[1].region_id, 11);
    assert_eq!(support.entries[1].paths.len(), 1);
    assert_eq!(support.entries[2].object_id, "support-object-b");
    assert_eq!(support.entries[2].region_id, 11);
    assert_eq!(support.entries[2].paths.len(), 1);
}

#[test]
fn native_prepass_commit_preserves_seam_candidate_reason() {
    let mut output = SeamPlanningOutput::new();
    output
        .push_seam_plan(SeamPlanEntry {
            global_layer_index: 3,
            object_id: "object".into(),
            region_id: "4".into(),
            chosen_position: Point3WithWidth::default(),
            scored_candidates: vec![ScoredSeamCandidate {
                reason: SeamReason {
                    tag: "sharp".into(),
                },
                ..Default::default()
            }],
            ..Default::default()
        })
        .unwrap();
    // exhaustive: test-only native prepass response; every stage slot named explicitly by this parity fixture
    let response = NativePrepassResponse {
        mesh_analysis: None,
        layer_plan: None,
        paint_segmentation: None,
        seam_planning: Some(output),
        slice_postprocess: None,
        support_geometry: None,
    };
    let slicer_core::PrepassStageOutput::SeamPlan(plan) =
        commit_native_prepass_response(&response, "PrePass::SeamPlanning").unwrap()
    else {
        panic!("expected seam plan");
    };
    assert_eq!(
        plan.entries[0].scored_candidates[0].reason,
        slicer_ir::SeamReason::Sharp
    );
}

#[test]
fn native_prepass_commit_rejects_invalid_region_id() {
    let mut output = SeamPlanningOutput::new();
    output
        .push_seam_plan(SeamPlanEntry {
            object_id: "object".into(),
            region_id: "not-a-number".into(),
            ..Default::default()
        })
        .unwrap();
    // exhaustive: test-only native prepass response; every stage slot named explicitly by this parity fixture
    let response = NativePrepassResponse {
        mesh_analysis: None,
        layer_plan: None,
        paint_segmentation: None,
        seam_planning: Some(output),
        slice_postprocess: None,
        support_geometry: None,
    };
    let error = commit_native_prepass_response(&response, "PrePass::SeamPlanning").unwrap_err();
    assert!(error.contains("invalid seam region id"));
}

fn empty_native_prepass_response() -> NativePrepassResponse {
    // exhaustive: empty native prepass response fixture; every stage slot explicitly None
    NativePrepassResponse {
        mesh_analysis: None,
        layer_plan: None,
        paint_segmentation: None,
        seam_planning: None,
        slice_postprocess: None,
        support_geometry: None,
    }
}

#[test]
fn native_prepass_commit_rejects_absent_layer_plan_output() {
    let error =
        commit_native_prepass_response(&empty_native_prepass_response(), "PrePass::LayerPlanning")
            .unwrap_err();
    assert!(error.contains("LayerPlanning"));
    assert!(error.contains("layer-plan output"));
}

#[test]
fn native_prepass_commit_rejects_absent_seam_plan_output() {
    let error =
        commit_native_prepass_response(&empty_native_prepass_response(), "PrePass::SeamPlanning")
            .unwrap_err();
    assert!(error.contains("SeamPlanning"));
    assert!(error.contains("seam-planning output"));
}

#[test]
fn native_prepass_commit_rejects_absent_support_plan_output() {
    let error = commit_native_prepass_response(
        &empty_native_prepass_response(),
        "PrePass::SupportGeometry",
    )
    .unwrap_err();
    assert!(error.contains("SupportGeometry"));
    assert!(error.contains("support-geometry output"));
}

#[test]
fn native_prepass_commit_rejects_absent_mesh_analysis_output() {
    let error =
        commit_native_prepass_response(&empty_native_prepass_response(), "PrePass::MeshAnalysis")
            .unwrap_err();
    assert!(error.contains("MeshAnalysis"));
    assert!(error.contains("mesh-analysis output"));
}

#[test]
fn native_paint_segmentation_commit_mirrors_wasm_leg() {
    let response = empty_native_prepass_response();
    let output = commit_native_prepass_response(&response, "PrePass::PaintSegmentation")
        .expect("paint segmentation is intentionally outputless");
    assert!(matches!(output, slicer_core::PrepassStageOutput::None));
}

#[test]
fn native_prepass_commit_preserves_layer_support_and_mesh_outputs() {
    let mut layers = LayerPlanOutput::new();
    layers
        .push_layer(LayerProposal {
            z: 0.2,
            active_regions: vec![RegionLayerProposal {
                object_id: "object".into(),
                region_id: "2".into(),
                effective_layer_height: 0.2,
                ..Default::default()
            }],
            is_raft: false,
            is_sync_layer: false,
        })
        .unwrap();
    let mut mesh = MeshAnalysisOutput::new();
    mesh.push_facet_annotation(
        "object".into(),
        FacetAnnotation {
            facet_index: 7,
            classification: FacetClass::Overhang,
            ..Default::default()
        },
    )
    .unwrap();
    mesh.push_surface_group(
        "object".into(),
        SurfaceGroupProposal {
            facet_indices: vec![7, 8],
            z_min: 0.1,
            z_max: 0.3,
            shell_count: 2,
        },
    )
    .unwrap();
    let mut support = SupportGeometryOutput::new();
    support
        // FRU: SDK SupportPlanEntry is Default-bearing; the base supplies this fixture's intended empty roles/capabilities/provenance, no decline, and the exact empty chain of its genuinely chain-empty source.
        .push_support_plan_entry(SupportPlanEntry {
            global_layer_index: 0,
            object_id: "object".into(),
            region_id: "2".into(),
            family_id: "tree".into(),
            demand_ids: vec!["demand".into()],
            body_ids: vec!["body".into()],
            anchor_layer_index: 0,
            anchor_z: 200,
            skeleton: Some(slicer_ir::SupportPlanSkeleton {
                points: vec![],
                wall_counts: vec![],
            }),
            ..Default::default()
        })
        .unwrap();
    // exhaustive: test-only native prepass response; every stage slot named explicitly by this parity fixture
    let response = NativePrepassResponse {
        mesh_analysis: Some(mesh),
        layer_plan: Some(layers),
        paint_segmentation: None,
        seam_planning: None,
        slice_postprocess: None,
        support_geometry: Some(support),
    };
    let slicer_core::PrepassStageOutput::LayerPlan(plan) =
        commit_native_prepass_response(&response, "PrePass::LayerPlanning").unwrap()
    else {
        panic!("expected layer plan");
    };
    assert_eq!(plan.global_layers.len(), 1);
    let participation = &plan.object_participation["object"];
    assert_eq!(participation.len(), 1);
    assert_eq!(participation[0].local_layer_index, 0);
    assert_eq!(participation[0].global_layer_index, 0);
    assert_eq!(participation[0].effective_layer_height, 0.2);
    let slicer_core::PrepassStageOutput::MeshAnalysisAuxiliary(analysis) =
        commit_native_prepass_response(&response, "PrePass::MeshAnalysis").unwrap()
    else {
        panic!("expected mesh analysis");
    };
    assert_eq!(analysis.facet_annotations.len(), 1);
    let (annotation_object, annotation) = &analysis.facet_annotations[0];
    assert_eq!(annotation_object, "object");
    assert_eq!(annotation.facet_index, 7);
    assert_eq!(annotation.slope_angle_deg, 0.0);
    assert_eq!(
        annotation.classification,
        slicer_core::FacetClassRecord::Overhang
    );
    let (group_object, group) = &analysis.surface_groups[0];
    assert_eq!(group_object, "object");
    assert_eq!(group.facet_indices, vec![7, 8]);
    assert_eq!(group.z_min, 0.1);
    assert_eq!(group.z_max, 0.3);
    assert_eq!(group.shell_count, 2);
    let slicer_core::PrepassStageOutput::SupportPlan(support) =
        commit_native_prepass_response(&response, "PrePass::SupportGeometry").unwrap()
    else {
        panic!("expected support plan");
    };
    assert_eq!(support.entries.len(), 1);
    let entry = &support.entries[0];
    assert_eq!(entry.global_layer_index, 0);
    assert_eq!(entry.object_id, "object");
    assert_eq!(entry.region_id, 2);
    assert_eq!(entry.roles.len(), 0);
    assert!(entry.skeleton.is_some());
}

// ---------------------------------------------------------------------------
// Packet 60, AC-N4: `PrePass::SliceTransform` WASM vs native parity
// ---------------------------------------------------------------------------

/// The known replacement geometry the test guest writes: a 10 mm square.
fn slice_transform_square() -> Vec<ExPolygon> {
    let s = 10.0_f32;
    vec![ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(0.0, 0.0),
                Point2::from_mm(s, 0.0),
                Point2::from_mm(s, s),
                Point2::from_mm(0.0, s),
            ],
        },
        holes: Vec::new(),
    }]
}

/// One layer-0 region with a triangle, the shape the test guest replaces.
fn slice_transform_fixture() -> SliceIR {
    SliceIR {
        schema_version: slicer_ir::CURRENT_SLICE_IR_SCHEMA_VERSION,
        global_layer_index: 0,
        z: 0.2,
        regions: vec![SlicedRegion {
            object_id: "parity-object".to_string(),
            region_id: 0,
            polygons: vec![ExPolygon {
                contour: Polygon {
                    points: vec![
                        Point2::from_mm(0.0, 0.0),
                        Point2::from_mm(4.0, 0.0),
                        Point2::from_mm(0.0, 4.0),
                    ],
                },
                holes: Vec::new(),
            }],
            ..Default::default()
        }],
    }
}

/// Native mirror of `dispatch-prepass-slice-transform-guest`: record the read
/// polygons as the un-compensated footprint, then replace the polygons with
/// the 10 mm square. Same filter (`slice_guest_target_layer`, default 0).
fn native_slice_transform(
    req: &NativePrepassRequest,
    _planning: Option<&[slicer_sdk::traits::LayerPlanningObject]>,
) -> Result<NativePrepassResponse, ModuleError> {
    let target = req.config.get_int("slice_guest_target_layer").unwrap_or(0);
    let regions = req
        .slice_regions
        .as_ref()
        .expect("SliceTransform request carries the slice view");
    let mut output = SlicePostProcessOutput::new();
    for region in regions
        .regions
        .iter()
        .filter(|region| i64::from(region.key.global_layer_index) == target)
    {
        output
            .set_uncompensated_polygons(region.key.clone(), region.polygons.clone())
            .map_err(|error| ModuleError::fatal(2, error))?;
        output
            .set_polygons(region.key.clone(), slice_transform_square())
            .map_err(|error| ModuleError::fatal(2, error))?;
    }
    // exhaustive: test-only native prepass response; only the slice slot is populated by this leg.
    Ok(NativePrepassResponse {
        mesh_analysis: None,
        layer_plan: None,
        paint_segmentation: None,
        seam_planning: None,
        slice_postprocess: Some(output),
        support_geometry: None,
    })
}

/// AC-N4: the real WASM `dispatch-prepass-slice-transform-guest` and a native
/// entry mirroring its builder calls must commit identical `SliceIR` through
/// the production `apply_slice_mutator_output` path.
#[test]
fn slice_postprocess_prepass_parity() {
    let slice = slice_transform_fixture();
    let engine = wasm_cache::shared_engine();
    let dispatcher = WasmRuntimeDispatcher::new(Arc::clone(&engine));

    let module_id = "com.test.slice-transform-parity".to_string();
    let config = ConfigView::default();
    let wasm_module = CompiledModuleBuilder::new(module_id.clone())
        .config_view(Arc::new(config.clone()))
        .build();
    let native_module = CompiledModuleBuilder::new(module_id)
        .config_view(Arc::new(config))
        .build();

    let component = wasm_cache::compiled_guest("dispatch-prepass-slice-transform-guest");
    let pool = Arc::new(
        build_wasm_instance_pool(
            wasm_module.module_id(),
            "PrePass::SliceTransform",
            true,
            1,
            WasmArtifactMetadata {
                uses_shared_memory: false,
            },
        )
        .expect("build instance pool"),
    );
    let wasm_live = CompiledModuleLive::new(
        wasm_module.module_id(),
        pool,
        Some(component),
        wasm_module.claims(),
        Arc::clone(wasm_module.config_view()),
    );
    let native_live = CompiledModuleLive::new(
        native_module.module_id(),
        WasmInstancePool::placeholder(),
        None,
        native_module.claims(),
        Arc::clone(native_module.config_view()),
    )
    .with_native_entry(NativeStageEntry::Prepass(native_slice_transform));

    let mut wasm_blackboard = Blackboard::new(Arc::new(slicer_ir::MeshIR::default()), 1);
    wasm_blackboard
        .commit_slice_ir(Arc::new(vec![slice.clone()]))
        .expect("commit wasm slice");
    let mut native_blackboard = Blackboard::new(Arc::new(slicer_ir::MeshIR::default()), 1);
    native_blackboard
        .commit_slice_ir(Arc::new(vec![slice.clone()]))
        .expect("commit native slice");

    let stage: StageId = "PrePass::SliceTransform".to_string();
    let wasm_output = PrepassStageRunner::run_stage(
        &dispatcher,
        &stage,
        &wasm_live,
        crate::common::prepass_input(&wasm_blackboard),
    )
    .expect("wasm prepass dispatch");
    let native_output = PrepassStageRunner::run_stage(
        &dispatcher,
        &stage,
        &native_live,
        crate::common::prepass_input(&native_blackboard),
    )
    .expect("native prepass dispatch");

    let PrepassStageOutput::SlicePostProcess {
        polygon_updates,
        path_z_updates,
        uncompensated_updates,
    } = wasm_output
    else {
        panic!("wasm leg must produce a slice-postprocess output, got {wasm_output:?}");
    };
    apply_slice_mutator_output(
        &mut wasm_blackboard,
        SliceMutatorStage::SliceTransform,
        polygon_updates,
        path_z_updates,
        uncompensated_updates,
    )
    .expect("wasm SliceTransform commit");

    let PrepassStageOutput::SlicePostProcess {
        polygon_updates,
        path_z_updates,
        uncompensated_updates,
    } = native_output
    else {
        panic!("native leg must produce a slice-postprocess output, got {native_output:?}");
    };
    apply_slice_mutator_output(
        &mut native_blackboard,
        SliceMutatorStage::SliceTransform,
        polygon_updates,
        path_z_updates,
        uncompensated_updates,
    )
    .expect("native SliceTransform commit");

    // The comparison is non-vacuous: both legs wrote the guest's known square
    // and preserved the read geometry as the un-compensated footprint.
    let committed = wasm_blackboard.slice_ir().expect("wasm SliceIR");
    let region = &committed[0].regions[0];
    assert_eq!(region.polygons, slice_transform_square());
    assert_eq!(
        region.infill_areas, region.polygons,
        "SliceTransform commit must sync infill_areas"
    );
    assert_eq!(
        region.uncompensated_polygons.as_deref(),
        Some(slice.regions[0].polygons.as_slice()),
        "the guest must record the read polygons as the un-compensated footprint"
    );

    assert_eq!(
        wasm_blackboard.slice_ir(),
        native_blackboard.slice_ir(),
        "WASM and native SliceTransform legs must commit identical SliceIR"
    );
}

/// AC-8 (packet `orca-feature-gaps_73`): native and WASM classic-perimeters
/// dispatch agree structurally on the ledge layer with `only_one_wall_top`
/// plus `top_surface_expansion = 2.0`.
#[test]
fn native_dispatch_parity_seam_tdd_top_surface_expansion_classic() {
    use crate::common::integrated_parity_harness::{run_integrated_parity, IntegratedParitySpec};
    use crate::common::parity_invariants::{assert_parity_structural, ParityTolerance};
    use classic_perimeters::ClassicPerimeters;

    let config = Arc::new(
        crate::common::classic_perimeters_baseline()
            .int("wall_loops", 3)
            .float("line_width", 0.4)
            .bool("only_one_wall_top", true)
            .int("top_shell_layers", 3)
            .float("top_surface_expansion", 2.0)
            .build(),
    );
    let ring = ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(-30.0, -30.0),
                Point2::from_mm(30.0, -30.0),
                Point2::from_mm(30.0, 30.0),
                Point2::from_mm(-30.0, 30.0),
            ],
        },
        holes: vec![Polygon {
            points: vec![
                Point2::from_mm(-27.0, -27.0),
                Point2::from_mm(-27.0, 27.0),
                Point2::from_mm(27.0, 27.0),
                Point2::from_mm(27.0, -27.0),
            ],
        }],
    };
    let outer = ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(-30.0, -30.0),
                Point2::from_mm(30.0, -30.0),
                Point2::from_mm(30.0, 30.0),
                Point2::from_mm(-30.0, 30.0),
            ],
        },
        holes: Vec::new(),
    };
    let slice = SliceIR {
        schema_version: SemVer {
            major: 1,
            minor: 0,
            patch: 0,
        },
        global_layer_index: 5,
        z: 5.0,
        regions: vec![SlicedRegion {
            object_id: "ledge-parity".to_string(),
            region_id: 0,
            polygons: vec![outer.clone()],
            infill_areas: vec![outer],
            top_shell_index: Some(0),
            top_solid_fill: vec![ring],
            ..Default::default()
        }],
    };
    let mut bb = Blackboard::new(Arc::new(slicer_ir::MeshIR::default()), 1);
    let mut wasm_arena = LayerArena::new();
    let mut native_arena = LayerArena::new();
    wasm_arena.set_slice(slice.clone()).expect("set wasm slice");
    native_arena.set_slice(slice).expect("set native slice");
    let layer = GlobalLayer {
        index: 5,
        z: 5.0,
        ..Default::default()
    };
    let stage: StageId = "Layer::Perimeters".to_string();
    let mut region_map = slicer_ir::RegionMapIR::default();
    let mut resolved = slicer_ir::ResolvedConfig {
        line_width: 0.4,
        wall_loops: 3,
        ..Default::default()
    };
    for (key, value) in config.iter_entries() {
        if !resolved
            .apply_cli_key(key, value)
            .expect("resolve fixture config")
        {
            resolved.extensions.insert(key.into(), value.clone());
        }
    }
    let config_id = region_map.intern_config(resolved);
    region_map.entries.insert(
        slicer_ir::RegionKey {
            global_layer_index: layer.index,
            object_id: "ledge-parity".to_string(),
            region_id: 0,
            variant_chain: Vec::new(),
        },
        slicer_ir::RegionPlan {
            config: config_id,
            ..Default::default()
        },
    );
    bb.commit_region_map(Arc::new(region_map))
        .expect("commit fixture region map");
    let (native_commit, wasm_commit): (LayerStageCommit, LayerStageCommit) = run_integrated_parity(
        IntegratedParitySpec {
            module_id: "com.core.classic-perimeters".to_string(),
            wasm_path: std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../modules/core-modules/classic-perimeters/classic-perimeters.wasm"),
            stage: stage.clone(),
            version: SemVer {
                major: 0,
                minor: 1,
                patch: 0,
            },
            min_ir_schema: SemVer {
                major: 1,
                minor: 0,
                patch: 0,
            },
            max_ir_schema: SemVer {
                major: 2,
                minor: 0,
                patch: 0,
            },
            tier: String::new(),
            claims: Vec::new(),
            config: Arc::clone(&config),
            native_entry: ClassicPerimeters::__slicer_native_entry(),
        },
        |dispatcher, native_live, wasm_live, native_module, wasm_module| {
            let wasm_index = crate::common::selection_for_module(
                &stage,
                &layer,
                wasm_module,
                &bb,
                wasm_arena.slice(),
                None,
            )
            .expect("build wasm selection index");
            let native_index = crate::common::selection_for_module(
                &stage,
                &layer,
                native_module,
                &bb,
                native_arena.slice(),
                None,
            )
            .expect("build native selection index");
            let wasm = LayerStageRunner::run_stage(
                dispatcher,
                &stage,
                &layer,
                wasm_live,
                crate::common::layer_input(
                    &bb,
                    &wasm_arena,
                    wasm_index
                        .selection_for(layer.index, wasm_module.module_id())
                        .expect("bound wasm selection"),
                ),
            )
            .expect("wasm dispatch")
            .expect("wasm commit");
            let native = LayerStageRunner::run_stage(
                dispatcher,
                &stage,
                &layer,
                native_live,
                crate::common::layer_input(
                    &bb,
                    &native_arena,
                    native_index
                        .selection_for(layer.index, native_module.module_id())
                        .expect("bound native selection"),
                ),
            )
            .expect("native dispatch")
            .expect("native commit");
            (native, wasm)
        },
    );
    assert_parity_structural(
        &native_commit,
        &wasm_commit,
        ParityTolerance::default(),
        0.4,
    )
    .expect("P94 structural parity native vs wasm for classic-perimeters");
}

/// Packet 74 AC-8: `com.core.z-anti-aliasing` native and WASM dispatch
/// produce identical `LayerCollectionIR` Z coordinates and `flow_factor`s on
/// a two-object ZAA-enabled/disabled ramp plate.
#[test]
fn zaa_parity() {
    use crate::common::zaa_fixture::{assert_zaa_layers, run_zaa_both_legs, zaa_fixture};

    let fixture = zaa_fixture();
    let (native, wasm) = run_zaa_both_legs(&fixture);
    assert_zaa_layers(&native, &wasm);
}
