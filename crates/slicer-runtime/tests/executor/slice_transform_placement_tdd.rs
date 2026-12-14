//! Packet 60, Step 3, AC-3: slice-mutator stage placement.
//!
//! Drives the production prepass driver
//! (`execute_prepass_with_builtins_configured_instr`) with one stub module on
//! each new stage, then the production Tier-2 driver (`execute_per_layer`) with
//! a `Layer::Perimeters` stub, and asserts:
//!
//! - the observed `on_stage_start` order is `PrePass::Slice` →
//!   `PrePass::SliceTransform` → `PrePass::OverhangAnnotation` →
//!   `PrePass::ShellClassification` → `PrePass::SupportAnalysis` →
//!   `PrePass::SlicePostProcess`;
//! - `PrePass::OverhangAnnotation`, `PrePass::ShellClassification` and
//!   `PrePass::SupportAnalysis` derive their output from the *transformed*
//!   (shrunk) geometry;
//! - only `Layer::Perimeters` sees the later `SlicePostProcess` enlargement;
//!   every earlier reader's output stays inside the pre-enlargement extent.
//!
//! Fixture arithmetic: a ramp object has layer 0 (band z ∈ [0, 1] mm, sampled
//! at 0.5) at x ∈ [0, 10] mm and layer 1 (band z ∈ [1, 2] mm, sampled at 1.5)
//! at x ∈ [5, 15] mm (both y ∈ [0, 10]). The `SliceTransform` stub shrinks
//! every region polygon by 1 mm on both X sides (the polygons are axis-aligned
//! rectangles, so this is the exact uniform X inset): layer 0 → [1, 9], layer 1
//! → [6, 14]. The unsupported strip layer 1 over layer 0 is therefore
//! x ∈ [9, 14] × y ∈ [0, 10] = 50 mm². The `SlicePostProcess` stub then adds
//! 2 mm on layer 1's +X side → [6, 16], an extent no earlier reader may report.

#![allow(missing_docs)]

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use slicer_core::polygon_ops::expolygon_area;
use slicer_ir::{
    ActiveRegion, ConfigKey, ConfigValue, ExPolygon, GlobalLayer, IndexedTriangleSet, LayerPlanIR,
    LayerStageCommit, MeshIR, ModuleId, ObjectMesh, Point2, Point3, Polygon, RegionKey,
    RegionMapIR, RegionPlan, ResolvedConfig, SliceIR, SlicedRegion, StageId, Transform3d,
};
use slicer_runtime::{
    build_and_commit_layer_selection_index, execute_per_layer,
    execute_prepass_with_builtins_configured_instr, Blackboard, CompiledModule,
    CompiledModuleBuilder, CompiledModuleLive, CompiledStage, ConfigBoundsIndex, ExecutionPlan,
    LayerStageError, LayerStageInput, LayerStageRunner, Phase, PipelineInstrumentation,
    PrepassRunnerError, PrepassStageInput, PrepassStageOutput, PrepassStageRunner, SerialEdge,
    TierKind,
};

const OBJECT: &str = "obj";

// ---------------------------------------------------------------------------
// Geometry fixtures
// ---------------------------------------------------------------------------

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

/// Axis-aligned box triangle soup; winding matches the slicer fixtures.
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

/// One object: a 10×10×1 mm box at x ∈ [0, 10] with a 10×10×1 mm box at
/// x ∈ [5, 15] on top. Sliced at z = 0.5 and 1.5 mm.
fn ramp_mesh() -> MeshIR {
    let (mut vertices, mut indices) = box_triangles(0, (0.0, 0.0, 0.0), (10.0, 10.0, 1.0));
    let (upper_vertices, upper_indices) =
        box_triangles(vertices.len() as u32, (5.0, 0.0, 1.0), (15.0, 10.0, 2.0));
    vertices.extend(upper_vertices);
    indices.extend(upper_indices);

    let mut matrix = [0.0_f64; 16];
    matrix[0] = 1.0;
    matrix[5] = 1.0;
    matrix[10] = 1.0;
    matrix[15] = 1.0;

    MeshIR {
        objects: vec![ObjectMesh {
            id: OBJECT.to_string(),
            mesh: IndexedTriangleSet { vertices, indices },
            transform: Transform3d { matrix },
            ..ObjectMesh::default()
        }],
        ..MeshIR::default()
    }
}

fn ramp_layer_plan() -> LayerPlanIR {
    LayerPlanIR {
        global_layers: vec![
            GlobalLayer {
                index: 0,
                z: 1.0,
                active_regions: vec![ActiveRegion {
                    object_id: OBJECT.to_string(),
                    effective_layer_height: 1.0,
                    ..ActiveRegion::default()
                }],
                ..GlobalLayer::default()
            },
            GlobalLayer {
                index: 1,
                z: 2.0,
                active_regions: vec![ActiveRegion {
                    object_id: OBJECT.to_string(),
                    effective_layer_height: 1.0,
                    ..ActiveRegion::default()
                }],
                ..GlobalLayer::default()
            },
        ],
        ..LayerPlanIR::default()
    }
}

/// The config every prepass reader resolves. Support on with a steep threshold
/// so the 5 mm unsupported strip is a support contact, and `bridge_no_support`
/// off so the bridge classification does not veto it.
fn run_config() -> ResolvedConfig {
    ResolvedConfig {
        line_width: 0.4,
        top_shell_layers: 3,
        bottom_shell_layers: 1,
        support_enabled: true,
        support_threshold_angle: 80.0,
        bridge_no_support: false,
        ..ResolvedConfig::default()
    }
}

fn ramp_region_map() -> RegionMapIR {
    let mut region_map = RegionMapIR::default();
    let config = region_map.intern_config(run_config());
    for global_layer_index in 0..2 {
        region_map.entries.insert(
            RegionKey {
                global_layer_index,
                object_id: OBJECT.to_string(),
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

fn key_for(layer: &SliceIR, region: &SlicedRegion) -> RegionKey {
    RegionKey {
        global_layer_index: layer.global_layer_index,
        object_id: region.object_id.clone(),
        region_id: region.region_id,
        variant_chain: region.variant_chain.clone(),
    }
}

/// The fixture's region is one axis-aligned rectangle (the slicer may emit
/// collinear intermediate corners); return its `(x0, y0, x1, y1)` in
/// millimetres so the stub transforms are arithmetic.
fn rectangle_bounds_mm(region: &SlicedRegion) -> (f32, f32, f32, f32) {
    assert_eq!(
        region.polygons.len(),
        1,
        "fixture precondition: one rectangle per region"
    );
    let points = &region.polygons[0].contour.points;
    let xs: Vec<f32> = points
        .iter()
        .map(|point| point.x as f32 / 10_000.0)
        .collect();
    let ys: Vec<f32> = points
        .iter()
        .map(|point| point.y as f32 / 10_000.0)
        .collect();
    let x0 = xs.iter().copied().fold(f32::MAX, f32::min);
    let x1 = xs.iter().copied().fold(f32::MIN, f32::max);
    let y0 = ys.iter().copied().fold(f32::MAX, f32::min);
    let y1 = ys.iter().copied().fold(f32::MIN, f32::max);
    (x0, y0, x1, y1)
}

// ---------------------------------------------------------------------------
// Stub modules and layer capture
// ---------------------------------------------------------------------------

/// `PrePass::SliceTransform` stub: shrink every region polygon by 1 mm on both
/// X sides. Captures the slices it was given so the test can prove it saw the
/// post-`PrePass::Slice` geometry.
#[derive(Default)]
struct ShrinkXTransform {
    seen: Mutex<Option<Vec<SliceIR>>>,
}

impl PrepassStageRunner for ShrinkXTransform {
    fn run_stage(
        &self,
        stage: &StageId,
        _module: &CompiledModuleLive<'_>,
        input: PrepassStageInput<'_>,
    ) -> Result<PrepassStageOutput, PrepassRunnerError> {
        assert_eq!(stage.as_str(), "PrePass::SliceTransform");
        let slices = input.slice_ir.expect("SliceTransform runs after Slice");
        *self.seen.lock().unwrap() = Some(slices.as_ref().clone());

        let polygon_updates = slices
            .iter()
            .flat_map(|layer| {
                layer.regions.iter().filter_map(|region| {
                    if region.polygons.is_empty() {
                        return None;
                    }
                    let (x0, y0, x1, y1) = rectangle_bounds_mm(region);
                    Some((
                        key_for(layer, region),
                        vec![rect_mm(x0 + 1.0, y0, x1 - 1.0, y1)],
                    ))
                })
            })
            .collect();

        Ok(PrepassStageOutput::SlicePostProcess {
            polygon_updates,
            path_z_updates: Vec::new(),
            uncompensated_updates: Vec::new(),
        })
    }
}

/// `PrePass::SlicePostProcess` stub: add 2 mm to layer 1's +X side. Captures
/// the slices it was given (post-transform, pre-enlargement).
#[derive(Default)]
struct EnlargeLayerOne {
    seen: Mutex<Option<Vec<SliceIR>>>,
}

impl PrepassStageRunner for EnlargeLayerOne {
    fn run_stage(
        &self,
        stage: &StageId,
        _module: &CompiledModuleLive<'_>,
        input: PrepassStageInput<'_>,
    ) -> Result<PrepassStageOutput, PrepassRunnerError> {
        assert_eq!(stage.as_str(), "PrePass::SlicePostProcess");
        let slices = input
            .slice_ir
            .expect("SlicePostProcess runs after SliceTransform");
        *self.seen.lock().unwrap() = Some(slices.as_ref().clone());

        let layer = slices
            .iter()
            .find(|layer| layer.global_layer_index == 1)
            .expect("fixture has layer 1");
        let region = layer
            .regions
            .iter()
            .find(|region| !region.polygons.is_empty())
            .expect("fixture region with polygons");
        let (x0, y0, x1, y1) = rectangle_bounds_mm(region);
        let polygon_updates = vec![(key_for(layer, region), vec![rect_mm(x0, y0, x1 + 2.0, y1)])];

        Ok(PrepassStageOutput::SlicePostProcess {
            polygon_updates,
            path_z_updates: Vec::new(),
            uncompensated_updates: Vec::new(),
        })
    }
}

#[derive(Default)]
struct MutatorStubs {
    transform: ShrinkXTransform,
    postprocess: EnlargeLayerOne,
}

impl PrepassStageRunner for MutatorStubs {
    fn run_stage(
        &self,
        stage: &StageId,
        module: &CompiledModuleLive<'_>,
        input: PrepassStageInput<'_>,
    ) -> Result<PrepassStageOutput, PrepassRunnerError> {
        match stage.as_str() {
            "PrePass::SliceTransform" => self.transform.run_stage(stage, module, input),
            "PrePass::SlicePostProcess" => self.postprocess.run_stage(stage, module, input),
            other => panic!("unexpected prepass stage {other}"),
        }
    }
}

#[derive(Debug, Clone)]
struct LayerCapture {
    layer: u32,
    regions: Vec<SlicedRegion>,
}

#[derive(Default)]
struct CapturePerimeters {
    seen: Mutex<Vec<LayerCapture>>,
}

impl LayerStageRunner for CapturePerimeters {
    fn run_stage(
        &self,
        stage: &StageId,
        layer: &GlobalLayer,
        _module: &CompiledModuleLive<'_>,
        input: LayerStageInput<'_>,
    ) -> Result<Option<LayerStageCommit>, LayerStageError> {
        assert_eq!(stage.as_str(), "Layer::Perimeters");
        let slice = input
            .slice
            .expect("Layer::Perimeters must receive the committed SliceIR");
        self.seen.lock().unwrap().push(LayerCapture {
            layer: layer.index,
            regions: slice.regions.clone(),
        });
        Ok(None)
    }
}

// ---------------------------------------------------------------------------
// Instrumentation recorder
// ---------------------------------------------------------------------------

#[derive(Default)]
struct StageOrderRecorder {
    starts: Mutex<Vec<StageId>>,
}

impl PipelineInstrumentation for StageOrderRecorder {
    fn on_phase_start(&self, _phase: Phase) {}
    fn on_phase_end(&self, _phase: Phase) {}
    fn on_stage_start(&self, stage: &StageId, _layer: Option<u32>) {
        self.starts.lock().unwrap().push(stage.clone());
    }
    fn on_stage_end(&self, _stage: &StageId, _layer: Option<u32>) {}
    fn on_module_start(&self, _stage: &StageId, _layer: Option<u32>, _module: &ModuleId) {}
    fn on_module_end(
        &self,
        _stage: &StageId,
        _layer: Option<u32>,
        _module: &ModuleId,
        _wasm_initial_bytes: u64,
        _wasm_peak_bytes: u64,
    ) {
    }
    fn on_layer_start(&self, _layer: u32, _z_mm: f32) {}
    fn on_layer_end(&self, _layer: u32) {}
    fn record_edges(&self, _stage: &StageId, _tier: TierKind, _edges: &[SerialEdge]) {}
}

fn plain_module(module_id: &str) -> CompiledModule {
    CompiledModuleBuilder::new(module_id)
        .config_view(Arc::new(slicer_ir::ConfigView::from_map(HashMap::new())))
        .build()
}

fn compiled_stage(stage_id: &str, module_id: &str) -> CompiledStage {
    CompiledStage {
        stage_id: stage_id.to_string(),
        modules: vec![plain_module(module_id)],
    }
}

// ---------------------------------------------------------------------------
// AC-3
// ---------------------------------------------------------------------------

#[test]
fn slice_transform_placement() {
    let mut blackboard = Blackboard::new(Arc::new(ramp_mesh()), 2);
    blackboard
        .commit_layer_plan(Arc::new(ramp_layer_plan()))
        .expect("commit layer plan");
    blackboard
        .commit_region_map(Arc::new(ramp_region_map()))
        .expect("commit region map");

    let prepass_plan = ExecutionPlan {
        prepass_stages: vec![
            compiled_stage("PrePass::SliceTransform", "com.test.shrink-x"),
            compiled_stage("PrePass::SlicePostProcess", "com.test.enlarge-layer-one"),
        ],
        ..ExecutionPlan::default()
    };

    let stubs = MutatorStubs::default();
    let recorder = StageOrderRecorder::default();
    let resolved_configs: BTreeMap<String, ResolvedConfig> = BTreeMap::new();
    let raw_config: HashMap<ConfigKey, ConfigValue> = HashMap::new();
    execute_prepass_with_builtins_configured_instr(
        &prepass_plan,
        &mut blackboard,
        &stubs,
        &resolved_configs,
        &run_config(),
        &raw_config,
        &ConfigBoundsIndex::empty(),
        &recorder,
        &HashMap::new(),
    )
    .expect("prepass driver must succeed");

    // --- observed stage-entry order from the instrumentation stream --------
    let starts = recorder.starts.lock().unwrap().clone();
    let position = |stage: &str| {
        starts
            .iter()
            .position(|start| start == stage)
            .unwrap_or_else(|| panic!("stage {stage} missing from observed order {starts:?}"))
    };
    let slice = position("PrePass::Slice");
    let transform = position("PrePass::SliceTransform");
    let overhang = position("PrePass::OverhangAnnotation");
    let shell = position("PrePass::ShellClassification");
    let support = position("PrePass::SupportAnalysis");
    let postprocess = position("PrePass::SlicePostProcess");
    assert!(
        slice < transform,
        "SliceTransform must run after PrePass::Slice: {starts:?}"
    );
    assert!(
        transform < overhang,
        "SliceTransform must run before OverhangAnnotation: {starts:?}"
    );
    assert!(
        overhang < shell,
        "OverhangAnnotation must run before ShellClassification: {starts:?}"
    );
    assert!(
        shell < support,
        "ShellClassification must run before SupportAnalysis: {starts:?}"
    );
    assert!(
        support < postprocess,
        "SupportAnalysis must run before SlicePostProcess: {starts:?}"
    );
    assert_eq!(
        starts.last().map(String::as_str),
        Some("PrePass::SlicePostProcess"),
        "SlicePostProcess must be the last prepass stage: {starts:?}"
    );

    // The transform stub saw the raw post-Slice geometry (layer 1 x ∈ [5, 15]),
    // not its own output.
    let transform_input = stubs
        .transform
        .seen
        .lock()
        .unwrap()
        .clone()
        .expect("SliceTransform input");
    let raw_layer_one = transform_input
        .iter()
        .find(|layer| layer.global_layer_index == 1)
        .expect("layer 1");
    assert_eq!(
        x_extent_mm(
            &raw_layer_one
                .regions
                .iter()
                .find(|region| !region.polygons.is_empty())
                .expect("non-empty layer 1 region")
                .polygons
        ),
        Some((5.0, 15.0)),
        "SliceTransform must receive PrePass::Slice's untouched geometry"
    );

    // The postprocess stub ran after the readers: it saw the shrink, not the
    // enlargement (`[6, 14]`, and layer 0 at `[1, 9]`).
    let postprocess_input = stubs
        .postprocess
        .seen
        .lock()
        .unwrap()
        .clone()
        .expect("SlicePostProcess input");
    let transformed_layer_one = postprocess_input
        .iter()
        .find(|layer| layer.global_layer_index == 1)
        .expect("layer 1");
    assert_eq!(
        x_extent_mm(
            &transformed_layer_one
                .regions
                .iter()
                .find(|region| !region.polygons.is_empty())
                .expect("non-empty layer 1 region")
                .polygons
        ),
        Some((6.0, 14.0)),
        "SlicePostProcess must see the SliceTransform shrink"
    );

    // --- PrePass::OverhangAnnotation reads the transformed geometry --------
    let classification = blackboard
        .surface_classification()
        .expect("SurfaceClassificationIR");
    let overhang_areas = classification
        .overhang_areas
        .get(OBJECT)
        .and_then(|by_layer| by_layer.get(&1))
        .expect("layer 1 overhang areas");
    assert!(
        (area_mm2(overhang_areas) - 50.0).abs() < 1.0e-3,
        "transformed overhang strip is x ∈ [9, 14] × y ∈ [0, 10] = 50 mm², got {:.4}",
        area_mm2(overhang_areas)
    );
    assert_eq!(
        x_extent_mm(overhang_areas).map(|(lo, hi)| (
            (lo * 1000.0).round() / 1000.0,
            (hi * 1000.0).round() / 1000.0
        )),
        Some((9.0, 14.0)),
        "overhang x extent must be the shrunk [9, 14], not the raw [10, 15]"
    );

    // --- PrePass::ShellClassification reads the transformed geometry -------
    let slices = blackboard.slice_ir().expect("SliceIR");
    let layer_one = slices
        .iter()
        .find(|layer| layer.global_layer_index == 1)
        .expect("layer 1") // exhaustive: fixture has exactly two layers
        .regions
        .iter()
        .find(|region| !region.polygons.is_empty())
        .expect("non-empty layer 1 region")
        .clone();
    assert!(
        layer_one.is_bridge,
        "the transformed 5 mm unsupported strip is a bridge"
    );
    let bridge_area = area_mm2(&layer_one.bridge_areas);
    assert!(
        (bridge_area - 49.999).abs() < 1.0e-2,
        "bridge must be the transformed [9, 14] × [0, 10] strip minus the 1-unit \
         safety offset / 0.04 mm opening ≈ 49.999 mm², got {bridge_area:.4}"
    );
    let (bridge_lo, bridge_hi) = x_extent_mm(&layer_one.bridge_areas).expect("bridge extent");
    assert!(
        (bridge_lo - 9.0001).abs() < 1.0e-3 && (bridge_hi - 14.0).abs() < 1.0e-3,
        "bridge x extent must be [9.0001, 14], got [{bridge_lo}, {bridge_hi}]"
    );

    // --- PrePass::SupportAnalysis reads the transformed geometry -----------
    let support_analysis = blackboard.support_analysis().expect("SupportAnalysisIR");
    let candidates: Vec<ExPolygon> = support_analysis
        .candidates
        .iter()
        .filter(|candidate| candidate.source.global_layer_index == 1)
        .flat_map(|candidate| candidate.geometry.iter().cloned())
        .collect();
    let candidate_area = area_mm2(&candidates);
    assert!(
        candidate_area > 25.0,
        "the transformed 50 mm² strip must be a support contact, got {candidate_area:.4} mm²"
    );
    let (candidate_lo, candidate_hi) = x_extent_mm(&candidates).expect("candidate extent");
    assert!(
        candidate_lo >= 8.99 && candidate_hi <= 14.01,
        "support candidates must stay inside the transformed [9, 14] strip, \
         got [{candidate_lo}, {candidate_hi}]"
    );

    // The SlicePostProcess commit did land: layer 1 is now [6, 16].
    assert_eq!(
        x_extent_mm(&layer_one.polygons),
        Some((6.0, 16.0)),
        "SlicePostProcess must enlarge layer 1 to x ∈ [6, 16]"
    );
    assert!(
        (area_mm2(&layer_one.polygons) - 100.0).abs() < 1.0e-3,
        "enlarged layer 1 is 10 mm × 10 mm = 100 mm², got {:.4}",
        area_mm2(&layer_one.polygons)
    );

    // No earlier reader saw the enlargement: every output above is bounded by
    // x = 14, while the postprocess extent reaches x = 16.
    for (label, polygons) in [
        ("overhang_areas", overhang_areas.as_slice()),
        ("bridge_areas", layer_one.bridge_areas.as_slice()),
        ("support_candidates", candidates.as_slice()),
    ] {
        let (_, hi) = x_extent_mm(polygons).expect("non-empty reader output");
        assert!(
            hi <= 14.01,
            "{label} must not contain the SlicePostProcess enlargement (x ≤ 14), got hi {hi}"
        );
    }

    // --- only Layer::Perimeters sees the enlarged geometry -----------------
    let committed_layers = blackboard
        .layer_plan()
        .expect("committed layer plan")
        .global_layers
        .clone();
    let layer_plan = ExecutionPlan {
        per_layer_stages: vec![compiled_stage("Layer::Perimeters", "com.test.perimeters")],
        global_layers: Arc::new(committed_layers),
        ..ExecutionPlan::default()
    };
    build_and_commit_layer_selection_index(&layer_plan, &mut blackboard, None)
        .expect("layer selection index");
    let capture = CapturePerimeters::default();
    execute_per_layer(&layer_plan, &blackboard, &capture, &HashMap::new())
        .expect("Layer::Perimeters must run");

    let captures = capture.seen.lock().unwrap().clone();
    let layer_one_capture = captures
        .iter()
        .find(|captured| captured.layer == 1)
        .expect("Layer::Perimeters must run on layer 1");
    assert_eq!(
        x_extent_mm(
            &layer_one_capture
                .regions
                .iter()
                .find(|region| !region.polygons.is_empty())
                .expect("non-empty captured region")
                .polygons
        ),
        Some((6.0, 16.0)),
        "Layer::Perimeters must read the SlicePostProcess-enlarged geometry"
    );
    let layer_zero_capture = captures
        .iter()
        .find(|captured| captured.layer == 0)
        .expect("Layer::Perimeters must run on layer 0");
    assert_eq!(
        x_extent_mm(
            &layer_zero_capture
                .regions
                .iter()
                .find(|region| !region.polygons.is_empty())
                .expect("non-empty captured region")
                .polygons
        ),
        Some((1.0, 9.0)),
        "Layer::Perimeters must read the SliceTransform-shrunk layer 0"
    );
}
