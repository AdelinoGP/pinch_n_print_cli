//! Packet 60, Step 5, AC-14: `STAGE_ORDER` equals the real prepass order.
//!
//! Drives the production prepass driver with one module on every
//! module-targetable `PrePass::` stage and the host built-ins in between, then
//! asserts the observed `on_stage_start` sequence against the `PrePass::`
//! prefix of `STAGE_ORDER`.
//!
//! Module-targetable stages covered by stubs: `PrePass::LayerPlanning`,
//! `PrePass::SliceTransform`, `PrePass::SupportGeometry`,
//! `PrePass::SeamPlanning`, `PrePass::SlicePostProcess`. Host built-ins cover
//! `PrePass::MeshAnalysis`, `PrePass::RegionMapping`, `PrePass::Slice`,
//! `PrePass::OverhangAnnotation`, `PrePass::ShellClassification`,
//! `PrePass::PaintSegmentation` and `PrePass::SupportAnalysis`. Between them
//! the fixture exercises every `PrePass::` entry in `STAGE_ORDER`, so the
//! equality assertion is total rather than a subset check.

#![allow(missing_docs)]

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use slicer_ir::{
    ActiveRegion, ConfigKey, ConfigValue, GlobalLayer, IndexedTriangleSet, LayerPlanIR, MeshIR,
    ModuleId, ObjectMesh, Point3, ResolvedConfig, SeamPlanIR, StageId, SupportGeometryIR,
    Transform3d,
};
use slicer_runtime::{
    execute_prepass_with_builtins_configured_instr, Blackboard, CompiledModuleBuilder,
    CompiledModuleLive, CompiledStage, ConfigBoundsIndex, ExecutionPlan, Phase,
    PipelineInstrumentation, PrepassRunnerError, PrepassStageInput, PrepassStageOutput,
    PrepassStageRunner, SerialEdge, TierKind, STAGE_ORDER,
};

const OBJECT: &str = "obj";

/// A 10 × 10 × 2 mm box: both 1 mm layer bands sample inside solid material.
fn box_mesh() -> MeshIR {
    let mut vertices = Vec::new();
    for z in [0.0_f32, 2.0] {
        for (x, y) in [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)] {
            vertices.push(Point3 { x, y, z });
        }
    }
    let indices = vec![
        0, 2, 1, 0, 3, 2, // bottom
        4, 5, 6, 4, 6, 7, // top
        0, 1, 5, 0, 5, 4, 1, 2, 6, 1, 6, 5, 2, 3, 7, 2, 7, 6, 3, 0, 4, 3, 4, 7,
    ];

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

/// Two 1 mm bands: `GlobalLayer.z` is the band top; the slicer samples the
/// midpoint (0.5 and 1.5 mm).
fn two_layer_plan() -> LayerPlanIR {
    LayerPlanIR {
        global_layers: (0..2)
            .map(|index| GlobalLayer {
                index,
                z: (index + 1) as f32,
                active_regions: vec![ActiveRegion {
                    object_id: OBJECT.to_string(),
                    effective_layer_height: 1.0,
                    ..ActiveRegion::default()
                }],
                ..GlobalLayer::default()
            })
            .collect(),
        ..LayerPlanIR::default()
    }
}

fn compiled_stage(stage_id: &str, module_id: &str) -> CompiledStage {
    let module = CompiledModuleBuilder::new(module_id)
        .config_view(Arc::new(slicer_ir::ConfigView::from_map(HashMap::new())))
        .build();
    CompiledStage {
        stage_id: stage_id.to_string(),
        modules: vec![module],
    }
}

/// One module per module-targetable prepass stage. Only LayerPlanning and
/// SeamPlanning need to produce IR for the driver to reach the next stage;
/// the rest only need to record their `on_stage_start` entry.
struct FullPrepassStub;

impl PrepassStageRunner for FullPrepassStub {
    fn run_stage(
        &self,
        stage: &StageId,
        _module: &CompiledModuleLive<'_>,
        _input: PrepassStageInput<'_>,
    ) -> Result<PrepassStageOutput, PrepassRunnerError> {
        match stage.as_str() {
            "PrePass::LayerPlanning" => {
                Ok(PrepassStageOutput::LayerPlan(Arc::new(two_layer_plan())))
            }
            "PrePass::SeamPlanning" => Ok(PrepassStageOutput::SeamPlan(Arc::new(
                SeamPlanIR::default(),
            ))),
            "PrePass::SliceTransform"
            | "PrePass::SupportGeometry"
            | "PrePass::SlicePostProcess" => Ok(PrepassStageOutput::None),
            other => panic!("unexpected module-targetable prepass stage {other}"),
        }
    }
}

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

#[test]
fn prepass_stage_order_matches_stage_order() {
    let mut blackboard = Blackboard::new(Arc::new(box_mesh()), 2);
    // Pre-seed the support-geometry slot so the host built-in skips it and the
    // module on the same stage is the one that records the entry (the built-in
    // runs before the late module batch in the driver).
    blackboard
        .commit_support_geometry(Arc::new(SupportGeometryIR {
            support_layer_height_mm: 1.0,
            support_top_z_distance: 0.1,
            ..SupportGeometryIR::default()
        }))
        .expect("pre-seed SupportGeometryIR");

    let plan = ExecutionPlan {
        prepass_stages: vec![
            compiled_stage("PrePass::LayerPlanning", "com.test.layer-planning"),
            compiled_stage("PrePass::SliceTransform", "com.test.slice-transform"),
            compiled_stage("PrePass::SupportGeometry", "com.test.support-geometry"),
            compiled_stage("PrePass::SeamPlanning", "com.test.seam-planning"),
            compiled_stage("PrePass::SlicePostProcess", "com.test.slice-postprocess"),
        ],
        ..ExecutionPlan::default()
    };

    let recorder = StageOrderRecorder::default();
    let resolved_configs: BTreeMap<String, ResolvedConfig> = BTreeMap::new();
    let raw_config: HashMap<ConfigKey, ConfigValue> = HashMap::new();
    execute_prepass_with_builtins_configured_instr(
        &plan,
        &mut blackboard,
        &FullPrepassStub,
        &resolved_configs,
        &ResolvedConfig::default(),
        &raw_config,
        &ConfigBoundsIndex::empty(),
        &recorder,
        &HashMap::new(),
    )
    .expect("full prepass driver must succeed");

    let observed: Vec<String> = recorder
        .starts
        .lock()
        .unwrap()
        .iter()
        .filter(|stage| stage.starts_with("PrePass::"))
        .cloned()
        .collect();
    let expected: Vec<String> = STAGE_ORDER
        .iter()
        .filter(|stage| stage.starts_with("PrePass::"))
        .map(|stage| (*stage).to_string())
        .collect();

    assert_eq!(
        observed, expected,
        "the prepass driver's on_stage_start sequence must equal the STAGE_ORDER \
         PrePass prefix"
    );

    // Explicit ADR-0077 position pins (redundant with the equality above, but
    // they name the contract in the failure output).
    let position = |stage: &str| {
        observed
            .iter()
            .position(|entry| entry == stage)
            .unwrap_or_else(|| panic!("stage {stage} missing from observed order {observed:?}"))
    };
    assert_eq!(
        position("PrePass::SliceTransform"),
        position("PrePass::Slice") + 1,
        "SliceTransform must sit immediately after PrePass::Slice"
    );
    assert_eq!(
        position("PrePass::OverhangAnnotation"),
        position("PrePass::SliceTransform") + 1,
        "OverhangAnnotation must read post-SliceTransform slices"
    );
    assert_eq!(
        position("PrePass::SlicePostProcess"),
        observed.len() - 1,
        "SlicePostProcess must be the last prepass stage"
    );
}
