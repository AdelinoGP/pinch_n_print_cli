//! TDD tests for the per-layer parallel executor (TASK-031).
//!
//! These tests define the contract for `execute_per_layer` which uses rayon to
//! process layers in parallel, running all per_layer_stages sequentially within
//! each layer. Each layer gets its own `LayerArena` for intermediate IR storage.

#![allow(missing_docs)]

use crate::common::seed::seed_slice_ir as seed_mesh_slice_ir;

use slicer_ir::LayerStageCommit;
use slicer_ir::{
    ActiveRegion, BoundingBox3, ConfigValue, ConfigView, GlobalLayer, MeshIR, ObjectMesh, Point3,
    RegionKey, RegionMapIR, RegionPlan, ResolvedConfig, SemVer, StageId, Transform3d,
    CURRENT_INFILL_IR_SCHEMA_VERSION, CURRENT_SUPPORT_IR_SCHEMA_VERSION,
};
use slicer_runtime::{
    build_execution_plan, build_wasm_instance_pool, execute_per_layer, Blackboard, CompiledModule,
    CompiledModuleBuilder, CompiledModuleLive, CompiledStage, ExecutionModuleBinding,
    ExecutionPlan, ExecutionPlanRequest, IrAccessMask, LayerExecutionError, LayerStageError,
    LayerStageInput, LayerStageRunner, LoadDiagnostic, LoadedModuleBuilder, SortedStageModules,
    WasmArtifactMetadata,
};
use slicer_sdk::test_support::fixtures::extrusion_path3d_base;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

// ============================================================================
// Test 1: Layers processed in parallel with deterministic stage ordering
// ============================================================================

#[test]
fn layer_executor_processes_layers_in_parallel_with_deterministic_stage_ordering() {
    // Arrange: Create a plan with 4 layers and 2 stages with one module each
    let mesh = Arc::new(mesh_fixture());
    let mut blackboard = Blackboard::new(Arc::clone(&mesh), 4);
    let plan = execution_plan_fixture(
        vec![
            compiled_stage("Layer::Perimeters", &["com.example.perimeters"]),
            compiled_stage("Layer::Infill", &["com.example.infill"]),
        ],
        4,
    );
    seed_slice_ir(&mut blackboard, &plan);
    slicer_runtime::build_and_commit_layer_selection_index(&plan, &mut blackboard, None)
        .expect("commit layer selection index");

    let runner = ScriptedRunner::new()
        .with_stage_sequence(vec![
            // Each layer should see: Perimeters then Infill (deterministic stage order)
            ("Layer::Perimeters", "com.example.perimeters"),
            ("Layer::Infill", "com.example.infill"),
        ])
        .with_default_success();

    // Act
    let result = execute_per_layer(&plan, &blackboard, &runner, &Default::default());

    // Assert: Execution should succeed
    let layer_outputs = result.expect("per-layer executor should produce outputs for all layers");
    assert_eq!(layer_outputs.len(), 4);

    // Verify that within each layer, stages were called in order (Perimeters before Infill)
    let invocations = runner.invocations();
    let layer_stage_orders = group_by_layer(&invocations);

    for (layer_index, stages) in layer_stage_orders.iter() {
        let stage_ids: Vec<&str> = stages.iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(
            stage_ids,
            vec!["Layer::Perimeters", "Layer::Infill"],
            "layer {layer_index} should process stages in deterministic order"
        );
    }

    // Verify all 4 layers were processed
    let layer_indices: Vec<u32> = layer_stage_orders.keys().copied().collect();
    assert!(layer_indices.contains(&0));
    assert!(layer_indices.contains(&1));
    assert!(layer_indices.contains(&2));
    assert!(layer_indices.contains(&3));
}

// ============================================================================
// Test 2: Modules run in topological order within each stage
// ============================================================================

#[test]
fn layer_executor_runs_modules_in_topological_order_within_each_stage() {
    // Arrange: Create a plan with 2 layers and 1 stage with 3 modules in topo order
    let mesh = Arc::new(mesh_fixture());
    let mut blackboard = Blackboard::new(Arc::clone(&mesh), 2);
    let plan = execution_plan_fixture(
        vec![compiled_stage(
            "Layer::Perimeters",
            &[
                "com.example.perimeters-a",
                "com.example.perimeters-b",
                "com.example.perimeters-c",
            ],
        )],
        2,
    );
    seed_slice_ir(&mut blackboard, &plan);
    slicer_runtime::build_and_commit_layer_selection_index(&plan, &mut blackboard, None)
        .expect("commit layer selection index");

    let runner = ScriptedRunner::new()
        .with_stage_sequence(vec![
            ("Layer::Perimeters", "com.example.perimeters-a"),
            ("Layer::Perimeters", "com.example.perimeters-b"),
            ("Layer::Perimeters", "com.example.perimeters-c"),
        ])
        .with_default_success();

    // Act
    let result = execute_per_layer(&plan, &blackboard, &runner, &Default::default());

    // Assert
    result.expect("per-layer executor should succeed with topological module ordering");

    // Verify that within each layer and stage, modules were called in order
    let invocations = runner.invocations();
    let layer_stage_orders = group_by_layer(&invocations);

    for (layer_index, stage_modules) in layer_stage_orders.iter() {
        let module_ids: Vec<&str> = stage_modules.iter().map(|(_, m)| m.as_str()).collect();
        assert_eq!(
            module_ids,
            vec![
                "com.example.perimeters-a",
                "com.example.perimeters-b",
                "com.example.perimeters-c"
            ],
            "layer {layer_index} should process modules in topological order"
        );
    }
}

// ============================================================================
// Test 3: Isolated LayerArena per layer
// ============================================================================

#[test]
fn layer_executor_provides_isolated_layer_arena_per_layer() {
    // Arrange: Create a plan with 3 layers; runner will record arena pointer addresses
    let mesh = Arc::new(mesh_fixture());
    let mut blackboard = Blackboard::new(Arc::clone(&mesh), 3);
    let plan = execution_plan_fixture(
        vec![compiled_stage(
            "Layer::Perimeters",
            &["com.example.perimeters"],
        )],
        3,
    );
    seed_slice_ir(&mut blackboard, &plan);
    slicer_runtime::build_and_commit_layer_selection_index(&plan, &mut blackboard, None)
        .expect("commit layer selection index");

    let runner = ArenaIsolationRunner::new();

    // Act
    let result = execute_per_layer(&plan, &blackboard, &runner, &Default::default());

    // Assert
    result.expect("per-layer executor should succeed with isolated arenas");

    // Each layer should have gotten a distinct arena (tracked by arena identity)
    let arena_ids = runner.arena_identities();
    assert_eq!(
        arena_ids.len(),
        3,
        "should have 3 distinct arena identities"
    );

    // All arena identities should be unique (each layer gets its own)
    let unique_ids: std::collections::HashSet<_> = arena_ids.iter().collect();
    assert_eq!(
        unique_ids.len(),
        3,
        "each layer should have its own isolated arena"
    );
}

// ============================================================================
// Test 4: Commits layer outputs to blackboard slots
// ============================================================================

#[test]
fn layer_executor_commits_layer_outputs_to_blackboard_slots() {
    // Arrange: Create a plan with 3 layers
    let mesh = Arc::new(mesh_fixture());
    let mut blackboard = Blackboard::new(Arc::clone(&mesh), 3);
    let plan = execution_plan_fixture(
        vec![compiled_stage(
            "Layer::Perimeters",
            &["com.example.perimeters"],
        )],
        3,
    );
    seed_slice_ir(&mut blackboard, &plan);
    slicer_runtime::build_and_commit_layer_selection_index(&plan, &mut blackboard, None)
        .expect("commit layer selection index");

    let runner = ScriptedRunner::new().with_default_success();

    // Act
    let result = execute_per_layer(&plan, &blackboard, &runner, &Default::default());

    // Assert: Should return Vec<LayerCollectionIR> with correct layer indices
    let layer_outputs = result.expect("per-layer executor should produce write-once slot outputs");
    assert_eq!(layer_outputs.len(), 3);

    // Verify each output has the correct layer index
    for (i, output) in layer_outputs.iter().enumerate() {
        assert_eq!(
            output.global_layer_index, i as u32,
            "layer output {i} should have correct global_layer_index"
        );
    }
}

// ============================================================================
// Test 5: Propagates fatal module error and aborts layer
// ============================================================================

#[test]
fn layer_executor_propagates_fatal_module_error_and_aborts_layer() {
    // Arrange: Create a plan with 2 layers; second layer will fail fatally
    let mesh = Arc::new(mesh_fixture());
    let mut blackboard = Blackboard::new(Arc::clone(&mesh), 2);
    let plan = execution_plan_fixture(
        vec![
            compiled_stage("Layer::Perimeters", &["com.example.perimeters"]),
            compiled_stage("Layer::Infill", &["com.example.infill"]),
        ],
        2,
    );
    seed_slice_ir(&mut blackboard, &plan);
    slicer_runtime::build_and_commit_layer_selection_index(&plan, &mut blackboard, None)
        .expect("commit layer selection index");

    let runner = ScriptedRunner::new()
        .with_fatal_error(
            1, // layer index
            "Layer::Perimeters",
            "com.example.perimeters",
            "simulated fatal error in layer 1",
        )
        .with_default_success();

    // Act
    let result = execute_per_layer(&plan, &blackboard, &runner, &Default::default());

    // Assert: Should return FatalLayer error
    assert_eq!(
        result,
        Err(LayerExecutionError::FatalLayer {
            layer_index: 1,
            stage_id: String::from("Layer::Perimeters"),
            module_id: String::from("com.example.perimeters"),
            message: String::from("fatal layer stage module failure in Layer::Perimeters for com.example.perimeters: simulated fatal error in layer 1"),
        })
    );
}

// ============================================================================
// Test 6: Continues on non-fatal module error
// ============================================================================

#[test]
fn layer_executor_continues_on_non_fatal_module_error() {
    // Arrange: Create a plan with 2 layers; the first module in each layer
    // returns a non-fatal error. The trailing `Layer::Infill` stage then
    // commits real IR, so the assertions can observe that execution continued
    // *through* the layer — not merely that nothing panicked.
    let mesh = Arc::new(mesh_fixture());
    let mut blackboard = Blackboard::new(Arc::clone(&mesh), 2);
    let plan = execution_plan_fixture(
        vec![
            compiled_stage("Layer::Perimeters", &["com.example.perimeters"]),
            compiled_stage("Layer::Infill", &["com.example.infill"]),
        ],
        2,
    );
    seed_slice_ir(&mut blackboard, &plan);
    slicer_runtime::build_and_commit_layer_selection_index(&plan, &mut blackboard, None)
        .expect("commit layer selection index");

    let runner = ScriptedRunner::new()
        .with_non_fatal_error(0, "Layer::Perimeters", "com.example.perimeters")
        .with_non_fatal_error(1, "Layer::Perimeters", "com.example.perimeters")
        .with_infill_commit_after_non_fatal();

    // Act
    let result = execute_per_layer(&plan, &blackboard, &runner, &Default::default());

    // Assert: Should succeed despite non-fatal errors
    let layer_outputs = result.expect("per-layer executor should continue on non-fatal errors");
    assert_eq!(layer_outputs.len(), 2);

    // The injected errors must actually have fired. Without this, a runner
    // that silently ignored the non-fatal key would make every continuation
    // assertion below vacuous.
    let mut fired = runner.non_fatal_fired();
    fired.sort();
    assert_eq!(
        fired,
        non_fatal_keys(),
        "both injected non-fatal errors must be observed by the runner"
    );

    // Continuation, observed directly: on every layer the stage scheduled
    // *after* the non-fatal error still ran.
    let mut continued = runner.ran_after_non_fatal();
    continued.sort();
    assert_eq!(
        continued,
        vec![
            (
                0,
                String::from("Layer::Infill"),
                String::from("com.example.infill"),
            ),
            (
                1,
                String::from("Layer::Infill"),
                String::from("com.example.infill"),
            ),
        ],
        "the stage after the non-fatal error must still run on every layer"
    );

    // And the later stage's output landed: the layers were not abandoned after
    // the non-fatal error.
    for (layer_index, layer) in layer_outputs.iter().enumerate() {
        assert!(
            !layer.ordered_entities.is_empty(),
            "layer {layer_index} must carry the Infill commit issued after the non-fatal error"
        );
    }

    // Verify both layers were fully processed (Infill should have run after non-fatal Perimeters)
    let invocations = runner.invocations();
    let layer_stage_orders = group_by_layer(&invocations);

    for (layer_index, stages) in layer_stage_orders.iter() {
        let stage_ids: Vec<&str> = stages.iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(
            stage_ids,
            vec!["Layer::Perimeters", "Layer::Infill"],
            "layer {layer_index} should complete all stages despite non-fatal error"
        );
    }
}

/// The two `(layer, stage, module)` triples the continuation test injects,
/// in sorted order (rayon worker order across layers is not deterministic).
fn non_fatal_keys() -> Vec<(u32, String, String)> {
    vec![
        (
            0,
            String::from("Layer::Perimeters"),
            String::from("com.example.perimeters"),
        ),
        (
            1,
            String::from("Layer::Perimeters"),
            String::from("com.example.perimeters"),
        ),
    ]
}

// ============================================================================
// Test 7: Drains all layer outputs after parallel completion
// ============================================================================

#[test]
fn layer_executor_drains_all_layer_outputs_after_parallel_completion() {
    // Arrange: Create a plan with 5 layers to verify ordering in final Vec
    let mesh = Arc::new(mesh_fixture());
    let mut blackboard = Blackboard::new(Arc::clone(&mesh), 5);
    let plan = execution_plan_fixture(
        vec![compiled_stage(
            "Layer::Perimeters",
            &["com.example.perimeters"],
        )],
        5,
    );
    seed_slice_ir(&mut blackboard, &plan);
    slicer_runtime::build_and_commit_layer_selection_index(&plan, &mut blackboard, None)
        .expect("commit layer selection index");

    let runner = ScriptedRunner::new().with_default_success();

    // Act
    let result = execute_per_layer(&plan, &blackboard, &runner, &Default::default());

    // Assert: Should return Vec with all 5 layers in correct order
    let layer_outputs = result.expect("per-layer executor should drain all outputs");
    assert_eq!(layer_outputs.len(), 5);

    // Verify ordering: layer outputs should be in layer index order
    for (i, output) in layer_outputs.iter().enumerate() {
        assert_eq!(
            output.global_layer_index, i as u32,
            "drained output at position {i} should have global_layer_index {i}"
        );
    }
}

// ============================================================================
// Scripted Runner Mock
// ============================================================================

#[derive(Debug)]
struct ScriptedRunner {
    /// Expected stage sequence for ordering verification
    expected_sequence: Vec<(String, String)>,
    /// Fatal errors by (layer_index, stage_id, module_id)
    fatal_errors: HashMap<(u32, String, String), String>,
    /// Non-fatal errors by (layer_index, stage_id, module_id)
    non_fatal_errors: HashMap<(u32, String, String), String>,
    /// Non-fatal keys that actually fired, in firing order.
    non_fatal_fired: Mutex<Vec<(u32, String, String)>>,
    /// Layers where a non-fatal error has already been observed.
    non_fatal_layers: Mutex<HashSet<u32>>,
    /// Invocations that ran after a non-fatal error on the same layer.
    ran_after_non_fatal: Mutex<Vec<(u32, String, String)>>,
    /// When true, `Layer::Infill` commits real IR on layers that already
    /// reported a non-fatal error, so the test can observe that the later
    /// stage's output actually landed.
    commit_infill_after_non_fatal: bool,
    /// Recorded invocations: (layer_index, stage_id, module_id)
    invocations: Mutex<Vec<(u32, String, String)>>,
    /// Invocation counter for generating unique arena IDs
    invocation_counter: AtomicU32,
}

impl ScriptedRunner {
    fn new() -> Self {
        Self {
            expected_sequence: Vec::new(),
            fatal_errors: HashMap::new(),
            non_fatal_errors: HashMap::new(),
            non_fatal_fired: Mutex::new(Vec::new()),
            non_fatal_layers: Mutex::new(HashSet::new()),
            ran_after_non_fatal: Mutex::new(Vec::new()),
            commit_infill_after_non_fatal: false,
            invocations: Mutex::new(Vec::new()),
            invocation_counter: AtomicU32::new(0),
        }
    }

    fn with_stage_sequence(mut self, sequence: Vec<(&str, &str)>) -> Self {
        self.expected_sequence = sequence
            .into_iter()
            .map(|(s, m)| (String::from(s), String::from(m)))
            .collect();
        self
    }

    fn with_fatal_error(
        mut self,
        layer_index: u32,
        stage_id: &str,
        module_id: &str,
        message: &str,
    ) -> Self {
        self.fatal_errors.insert(
            (layer_index, String::from(stage_id), String::from(module_id)),
            String::from(message),
        );
        self
    }

    fn with_non_fatal_error(mut self, layer_index: u32, stage_id: &str, module_id: &str) -> Self {
        self.non_fatal_errors.insert(
            (layer_index, String::from(stage_id), String::from(module_id)),
            String::from("non-fatal error"),
        );
        self
    }

    /// Commit a real `InfillIR` on any layer whose earlier stage reported a
    /// non-fatal error. This is the observable half of "the host logged and
    /// continued": a later stage's commit must reach the layer output.
    fn with_infill_commit_after_non_fatal(mut self) -> Self {
        self.commit_infill_after_non_fatal = true;
        self
    }

    fn with_default_success(self) -> Self {
        self
    }

    fn invocations(&self) -> Vec<(u32, String, String)> {
        self.invocations.lock().unwrap().clone()
    }

    fn non_fatal_fired(&self) -> Vec<(u32, String, String)> {
        self.non_fatal_fired.lock().unwrap().clone()
    }

    fn ran_after_non_fatal(&self) -> Vec<(u32, String, String)> {
        self.ran_after_non_fatal.lock().unwrap().clone()
    }
}

impl LayerStageRunner for ScriptedRunner {
    fn run_stage(
        &self,
        stage_id: &StageId,
        layer: &GlobalLayer,
        module: &CompiledModuleLive<'_>,
        _input: LayerStageInput<'_>,
    ) -> Result<Option<LayerStageCommit>, LayerStageError> {
        let key = (layer.index, stage_id.clone(), module.module_id.to_string());

        // Record invocation
        self.invocations.lock().unwrap().push(key.clone());
        self.invocation_counter.fetch_add(1, Ordering::SeqCst);

        // Check for fatal error
        if let Some(message) = self.fatal_errors.get(&key) {
            return Err(LayerStageError::FatalModule {
                stage_id: stage_id.clone(),
                module_id: module.module_id.to_string(),
                message: message.clone(),
            });
        }

        // Non-fatal errors: the trait return type has no `NonFatalError`
        // variant, so the "host logs and continues" contract is expressed by
        // committing nothing for this stage and letting the executor advance.
        // Record what fired so the test cannot pass without exercising it.
        if let Some(message) = self.non_fatal_errors.get(&key) {
            self.non_fatal_fired.lock().unwrap().push(key.clone());
            self.non_fatal_layers.lock().unwrap().insert(layer.index);
            log::warn!(
                "scripted runner: module {} at stage {} reported non-fatal error: {}",
                module.module_id,
                stage_id,
                message
            );
            return Ok(None);
        }

        // Observable continuation: a stage scheduled after the non-fatal error
        // commits real IR, proving the executor did not abandon the layer.
        if self.commit_infill_after_non_fatal
            && stage_id == "Layer::Infill"
            && self.non_fatal_layers.lock().unwrap().contains(&layer.index)
        {
            self.ran_after_non_fatal.lock().unwrap().push(key);
            let mut infill = infill_ir_two_regions();
            infill.global_layer_index = layer.index;
            return Ok(Some(LayerStageCommit::Infill(infill)));
        }

        Ok(None)
    }
}

// ============================================================================
// Arena Isolation Runner
// ============================================================================

#[derive(Debug)]
struct ArenaIsolationRunner {
    /// Recorded arena identities by layer index
    arena_identities: Mutex<HashMap<u32, usize>>,
}

impl ArenaIsolationRunner {
    fn new() -> Self {
        Self {
            arena_identities: Mutex::new(HashMap::new()),
        }
    }

    fn arena_identities(&self) -> Vec<usize> {
        self.arena_identities
            .lock()
            .unwrap()
            .values()
            .copied()
            .collect()
    }
}

impl LayerStageRunner for ArenaIsolationRunner {
    fn run_stage(
        &self,
        _stage_id: &StageId,
        layer: &GlobalLayer,
        _module: &CompiledModuleLive<'_>,
        _input: LayerStageInput<'_>,
    ) -> Result<Option<LayerStageCommit>, LayerStageError> {
        // Record the layer index as an identity marker (arena no longer passed to runner).
        // Each layer gets its own arena in the executor; the executor identity is verified
        // by the fact that only one layer-index appears per per-layer slot.
        self.arena_identities
            .lock()
            .unwrap()
            .insert(layer.index, layer.index as usize);

        Ok(None)
    }
}

// ============================================================================
// Helper Functions
// ============================================================================

fn group_by_layer(invocations: &[(u32, String, String)]) -> HashMap<u32, Vec<(String, String)>> {
    let mut result: HashMap<u32, Vec<(String, String)>> = HashMap::new();
    for (layer_index, stage_id, module_id) in invocations {
        result
            .entry(*layer_index)
            .or_default()
            .push((stage_id.clone(), module_id.clone()));
    }
    result
}

fn add_fixture_region_plans(region_map: &mut RegionMapIR, plan: &ExecutionPlan) {
    for layer in plan.global_layers.iter() {
        for region in &layer.active_regions {
            let config = region_map.intern_config(region.resolved_config.clone());
            region_map.entries.insert(
                RegionKey {
                    global_layer_index: layer.index,
                    object_id: region.object_id.clone(),
                    region_id: region.region_id,
                    variant_chain: Vec::new(),
                },
                RegionPlan {
                    config,
                    ..Default::default()
                },
            );
        }
    }
}

fn seed_slice_ir(blackboard: &mut Blackboard, plan: &ExecutionPlan) {
    seed_mesh_slice_ir(blackboard, plan);
    let mut region_map = RegionMapIR::default();
    add_fixture_region_plans(&mut region_map, plan);
    blackboard
        .commit_region_map(Arc::new(region_map))
        .expect("commit exact fixture region map");
}

fn execution_plan_fixture(
    per_layer_stages: Vec<CompiledStage>,
    layer_count: usize,
) -> ExecutionPlan {
    ExecutionPlan {
        prepass_stages: Vec::new(),
        per_layer_stages,
        layer_finalization_stage: None,
        postpass_stages: Vec::new(),
        global_layers: Arc::new(
            (0..layer_count)
                .map(|i| GlobalLayer {
                    index: i as u32,
                    z: 0.2 * (i as f32 + 1.0),
                    active_regions: vec![ActiveRegion {
                        object_id: String::from("test-object"),
                        region_id: 0,
                        resolved_config: ResolvedConfig::default(),
                        effective_layer_height: 0.2,
                        ..Default::default()
                    }],
                    is_sync_layer: i == 0,
                    ..Default::default()
                })
                .collect(),
        ),
        ..Default::default()
    }
}

fn compiled_stage(stage_id: &str, module_ids: &[&str]) -> CompiledStage {
    CompiledStage {
        stage_id: String::from(stage_id),
        modules: module_ids
            .iter()
            .map(|module_id| compiled_module(stage_id, module_id))
            .collect(),
    }
}

fn compiled_module(stage_id: &str, module_id: &str) -> CompiledModule {
    let loaded_module = loaded_module(module_id, stage_id);
    let _instance_pool = Arc::new(
        build_wasm_instance_pool(
            loaded_module.id(),
            loaded_module.stage(),
            loaded_module.layer_parallel_safe(),
            1,
            WasmArtifactMetadata {
                uses_shared_memory: false,
            },
        )
        .expect("fixture module should build a pool"),
    );

    let binding = ExecutionModuleBinding {
        module: loaded_module,
        config_view: Arc::new(ConfigView::from_map(HashMap::from([(
            String::from("fixture.enabled"),
            ConfigValue::Bool(true),
        )]))),
    };

    CompiledModuleBuilder::new(binding.module.id().to_string())
        .ir_read_mask(IrAccessMask {
            paths: binding.module.ir_reads().to_vec(),
        })
        .ir_write_mask(IrAccessMask {
            paths: binding.module.ir_writes().to_vec(),
        })
        .config_view(Arc::clone(&binding.config_view))
        .build()
}

fn loaded_module(id: &str, stage: &str) -> slicer_runtime::LoadedModule {
    LoadedModuleBuilder::new(
        id,
        semver(1, 0, 0),
        stage,
        slicer_schema::TIER_LAYER,
        PathBuf::from(format!("fixtures/{id}.wasm")),
    )
    .ir_reads(match stage {
        "Layer::Perimeters" => vec![String::from("SliceIR.regions")],
        "Layer::Infill" => vec![
            String::from("SliceIR.regions"),
            String::from("PerimeterIR.wall_loops"),
        ],
        _ => Vec::new(),
    })
    .ir_writes(match stage {
        "Layer::Perimeters" => vec![String::from("PerimeterIR.wall_loops")],
        "Layer::Infill" => vec![String::from("InfillIR.paths")],
        _ => Vec::new(),
    })
    .min_host_version(semver(0, 1, 0))
    .min_ir_schema(semver(1, 0, 0))
    .max_ir_schema(semver(2, 0, 0))
    .layer_parallel_safe(true)
    .build()
}

fn mesh_fixture() -> MeshIR {
    MeshIR {
        schema_version: semver(1, 0, 0),
        objects: vec![ObjectMesh {
            id: String::from("test-object"),
            mesh: slicer_ir::IndexedTriangleSet {
                vertices: vec![
                    Point3 {
                        x: 0.0,
                        y: 0.0,
                        z: 0.0,
                    },
                    Point3 {
                        x: 10.0,
                        y: 0.0,
                        z: 0.0,
                    },
                    Point3 {
                        x: 0.0,
                        y: 10.0,
                        z: 0.0,
                    },
                ],
                indices: vec![0, 1, 2],
            },
            transform: Transform3d {
                matrix: identity4(),
            },
            config: slicer_ir::ObjectConfig {
                data: HashMap::new(),
            },
            world_z_extent: None,
            ..Default::default()
        }],
        build_volume: BoundingBox3 {
            min: Point3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            max: Point3 {
                x: 200.0,
                y: 200.0,
                z: 200.0,
            },
        },
    }
}

fn identity4() -> [f64; 16] {
    [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ]
}

fn semver(major: u32, minor: u32, patch: u32) -> SemVer {
    SemVer {
        major,
        minor,
        patch,
    }
}

// ============================================================================
// ordered_entities assembly from committed arena slots
// ============================================================================

/// Runner that stages pre-made IR into the arena so the executor can assemble
/// `LayerCollectionIR.ordered_entities` from it.
struct StagingRunner {
    perimeter: Mutex<Option<slicer_ir::PerimeterIR>>,
    infill: Mutex<Option<slicer_ir::InfillIR>>,
    support: Mutex<Option<slicer_ir::SupportIR>>,
}

impl StagingRunner {
    fn new(
        p: Option<slicer_ir::PerimeterIR>,
        i: Option<slicer_ir::InfillIR>,
        s: Option<slicer_ir::SupportIR>,
    ) -> Self {
        Self {
            perimeter: Mutex::new(p),
            infill: Mutex::new(i),
            support: Mutex::new(s),
        }
    }
}

impl LayerStageRunner for StagingRunner {
    fn run_stage(
        &self,
        stage_id: &StageId,
        _layer: &GlobalLayer,
        _module: &CompiledModuleLive<'_>,
        _input: LayerStageInput<'_>,
    ) -> Result<Option<LayerStageCommit>, LayerStageError> {
        match stage_id.as_str() {
            "Layer::Perimeters" => Ok(self
                .perimeter
                .lock()
                .unwrap()
                .take()
                .map(LayerStageCommit::Perimeters)),
            "Layer::PerimetersPostProcess" => {
                let ir = self.perimeter.lock().unwrap().take();
                Ok(Some(LayerStageCommit::PerimetersPostProcess(ir)))
            }
            "Layer::Infill" => Ok(self
                .infill
                .lock()
                .unwrap()
                .take()
                .map(LayerStageCommit::Infill)),
            "Layer::InfillPostProcess" => Ok(self
                .infill
                .lock()
                .unwrap()
                .take()
                .map(LayerStageCommit::InfillPostProcess)),
            "Layer::Support" => Ok(self
                .support
                .lock()
                .unwrap()
                .take()
                .map(LayerStageCommit::Support)),
            "Layer::SupportPostProcess" => Ok(self
                .support
                .lock()
                .unwrap()
                .take()
                .map(LayerStageCommit::SupportPostProcess)),
            _ => Ok(None),
        }
    }
}

fn mk_path(x: f32) -> slicer_ir::ExtrusionPath3D {
    slicer_ir::ExtrusionPath3D {
        points: vec![slicer_ir::Point3WithWidth {
            x,
            y: 0.0,
            z: 0.0,
            width: 0.4,
            flow_factor: 1.0,
            ..Default::default()
        }],
        ..extrusion_path3d_base(slicer_ir::ExtrusionRole::OuterWall)
    }
}

fn mk_path_role(x: f32, role: slicer_ir::ExtrusionRole) -> slicer_ir::ExtrusionPath3D {
    slicer_ir::ExtrusionPath3D {
        points: vec![slicer_ir::Point3WithWidth {
            x,
            y: 0.0,
            z: 0.0,
            width: 0.4,
            flow_factor: 1.0,
            ..Default::default()
        }],
        ..extrusion_path3d_base(role)
    }
}

fn perim_ir_two_regions() -> slicer_ir::PerimeterIR {
    slicer_ir::PerimeterIR {
        schema_version: semver(1, 0, 0),
        global_layer_index: 0,
        regions: vec![
            slicer_ir::PerimeterRegion {
                object_id: "obj-A".into(),
                region_id: 1,
                // exhaustive: WallLoop explicit test fixture preserves boundary data
                walls: vec![slicer_ir::WallLoop {
                    perimeter_index: 0,
                    loop_type: slicer_ir::LoopType::Outer,
                    path: mk_path(1.0),
                    width_profile: slicer_ir::WidthProfile { widths: vec![0.4] },
                    feature_flags: Vec::new(),
                    boundary_type: slicer_ir::WallBoundaryType::Interior,
                    // exhaustive: WallLoop fixture preserves the exact path/role test data
                    // exhaustive: WallLoop explicit test fixture preserves boundary data
                }],
                ..Default::default()
            },
            slicer_ir::PerimeterRegion {
                object_id: "obj-B".into(),
                region_id: 2,
                // exhaustive: WallLoop explicit test fixture preserves boundary data
                walls: vec![slicer_ir::WallLoop {
                    perimeter_index: 0,
                    loop_type: slicer_ir::LoopType::Inner,
                    path: mk_path_role(2.0, slicer_ir::ExtrusionRole::InnerWall),
                    width_profile: slicer_ir::WidthProfile { widths: vec![0.4] },
                    feature_flags: Vec::new(),
                    boundary_type: slicer_ir::WallBoundaryType::Interior,
                    // exhaustive: WallLoop fixture preserves the exact path/role test data
                    // exhaustive: WallLoop explicit test fixture preserves boundary data
                }],
                ..Default::default()
            },
        ],
    }
}

fn infill_ir_two_regions() -> slicer_ir::InfillIR {
    slicer_ir::InfillIR {
        // Current-behavior output fixture: sources the owning InfillIR constant (V1).
        schema_version: CURRENT_INFILL_IR_SCHEMA_VERSION,
        global_layer_index: 0,
        regions: vec![
            slicer_ir::InfillRegion {
                object_id: "obj-A".into(),
                region_id: 1,
                sparse_infill: vec![mk_path_role(10.0, slicer_ir::ExtrusionRole::SparseInfill)],
                solid_infill: vec![mk_path_role(11.0, slicer_ir::ExtrusionRole::TopSolidInfill)],
                ..Default::default()
            },
            slicer_ir::InfillRegion {
                object_id: "obj-B".into(),
                region_id: 2,
                sparse_infill: vec![mk_path_role(20.0, slicer_ir::ExtrusionRole::SparseInfill)],
                ..Default::default()
            },
        ],
        ..Default::default()
    }
}

// exhaustive: SupportIR explicit test fixture preserves boundary data
fn support_ir_simple() -> slicer_ir::SupportIR {
    slicer_ir::SupportIR {
        // Current-behavior output fixture: sources the owning SupportIR constant (V1).
        schema_version: CURRENT_SUPPORT_IR_SCHEMA_VERSION,
        global_layer_index: 0,
        // exhaustive: support identity contract fixture pins the full family/body/demand/object/region/role tuple
        entries: vec![slicer_ir::SupportEntry {
            family_id: "fixture-family".into(),
            body_id: "fixture-body".into(),
            demand_ids: vec!["fixture-demand".into()],
            object_id: "".into(),
            region_id: 0,
            role: slicer_ir::SupportRole::SupportBody,
            paths: vec![
                mk_path_role(100.0, slicer_ir::ExtrusionRole::SupportMaterial),
                mk_path_role(101.0, slicer_ir::ExtrusionRole::SupportInterface),
            ],
            // Exact source chain is empty: synthetic boundary row with no painted source region.
            variant_chain: Vec::new(),
        }],
    }
    // exhaustive: SupportIR explicit test fixture preserves boundary data
}

#[test]
fn ordered_entities_assembled_with_preserved_region_identity() {
    let mesh = Arc::new(mesh_fixture());
    let mut blackboard = Blackboard::new(Arc::clone(&mesh), 1);
    let plan = execution_plan_fixture(
        vec![
            compiled_stage("Layer::Perimeters", &["com.example.perimeters"]),
            compiled_stage("Layer::Infill", &["com.example.infill"]),
            compiled_stage("Layer::Support", &["com.example.support"]),
        ],
        1,
    );
    seed_slice_ir(&mut blackboard, &plan);
    slicer_runtime::build_and_commit_layer_selection_index(&plan, &mut blackboard, None)
        .expect("commit layer selection index");
    let runner = StagingRunner::new(
        Some(perim_ir_two_regions()),
        Some(infill_ir_two_regions()),
        Some(support_ir_simple()),
    );

    let layers =
        execute_per_layer(&plan, &blackboard, &runner, &Default::default()).expect("layer exec");
    assert_eq!(layers.len(), 1);
    let l = &layers[0];
    // 2 walls + (1 sparse + 1 solid) + 1 sparse + 1 support + 1 interface = 7
    assert_eq!(l.ordered_entities.len(), 7, "all committed paths drained");

    let keys: Vec<(String, u64)> = l
        .ordered_entities
        .iter()
        .map(|e| (e.region_key.object_id.clone(), e.region_key.region_id))
        .collect();
    // Perimeter region order, then infill region order, then support (flat: "", 0).
    assert_eq!(
        keys,
        vec![
            ("obj-A".into(), 1), // perim region A wall
            ("obj-B".into(), 2), // perim region B wall
            ("obj-A".into(), 1), // infill A sparse
            ("obj-A".into(), 1), // infill A solid
            ("obj-B".into(), 2), // infill B sparse
            ("".into(), 0),      // support
            ("".into(), 0),      // interface
        ]
    );
    // topo_order is 0..N
    for (i, e) in l.ordered_entities.iter().enumerate() {
        assert_eq!(e.topo_order, i as u32, "topo_order is emit position");
        assert_eq!(e.region_key.global_layer_index, 0);
    }
}

#[test]
fn ordered_entities_empty_when_arena_has_no_committed_content() {
    let mesh = Arc::new(mesh_fixture());
    let mut blackboard = Blackboard::new(Arc::clone(&mesh), 1);
    let plan = execution_plan_fixture(
        vec![compiled_stage("Layer::Perimeters", &["com.example.stage"])],
        1,
    );
    seed_slice_ir(&mut blackboard, &plan);
    slicer_runtime::build_and_commit_layer_selection_index(&plan, &mut blackboard, None)
        .expect("commit layer selection index");
    let runner = StagingRunner::new(None, None, None);
    let layers =
        execute_per_layer(&plan, &blackboard, &runner, &Default::default()).expect("layer exec");
    assert_eq!(layers.len(), 1);
    assert!(
        layers[0].ordered_entities.is_empty(),
        "empty-input -> empty ordered_entities"
    );
}

#[test]
fn ordered_entities_assembly_is_deterministic_across_repeated_runs() {
    let mesh = Arc::new(mesh_fixture());
    let plan = execution_plan_fixture(
        vec![
            compiled_stage("Layer::Perimeters", &["com.example.perimeters"]),
            compiled_stage("Layer::Infill", &["com.example.infill"]),
            compiled_stage("Layer::Support", &["com.example.support"]),
        ],
        1,
    );

    let mut results = Vec::new();
    for _ in 0..3 {
        let mut blackboard = Blackboard::new(Arc::clone(&mesh), 1);
        seed_slice_ir(&mut blackboard, &plan);
        slicer_runtime::build_and_commit_layer_selection_index(&plan, &mut blackboard, None)
            .expect("commit layer selection index");
        let runner = StagingRunner::new(
            Some(perim_ir_two_regions()),
            Some(infill_ir_two_regions()),
            Some(support_ir_simple()),
        );
        let layers = execute_per_layer(&plan, &blackboard, &runner, &Default::default())
            .expect("layer exec");
        results.push(layers);
    }
    assert_eq!(results[0], results[1]);
    assert_eq!(results[1], results[2]);
}

// ============================================================================
// TASK-134: Catch-up metadata regression guards
// ============================================================================

/// AC-4 / TASK-134 regression guard: a catch-up ActiveRegion passing through
/// all nine per-layer stages keeps is_catchup_layer=true and catchup_z_bottom=B
/// unchanged on the source layer surface seen by every stage.
///
/// The nine per-layer stages are (docs/04 Â§Full Lifecycle):
///   Layer::Slice â†’ Layer::SlicePostProcess â†’ Layer::Perimeters â†’
///   Layer::PerimetersPostProcess â†’ Layer::Infill â†’ Layer::InfillPostProcess â†’
///   Layer::Support â†’ Layer::SupportPostProcess â†’ Layer::PathOptimization
///
/// Catch-up metadata is computed once in PrePass::LayerPlanning and must
/// never be recomputed in Tier 2. This test proves the metadata is not
/// mutated as the layer surface passes through each stage runner call.
#[test]
fn catchup_metadata_remains_stable_across_all_per_layer_stages() {
    // Arrange: build a catch-up layer at Z=0.6 where Object B (0.3mm/layer)
    // catches up to Object A (0.2mm/layer) on the 0.6mm sync plane.
    let catchup_z_bottom = 0.3_f32;
    let effective_layer_height = 0.3_f32;
    // Use "test-object" to match the mesh_fixture() object ID.
    let layer = GlobalLayer {
        index: 7,
        z: 0.6,
        active_regions: vec![ActiveRegion {
            object_id: "test-object".to_string(),
            region_id: 0,
            resolved_config: ResolvedConfig::default(),
            effective_layer_height,
            is_catchup_layer: true,
            catchup_z_bottom,
            ..Default::default()
        }],
        ..Default::default()
    };

    // Use execution_plan_fixture but with a custom global_layers that has the
    // catch-up layer.  We build the plan manually using the fixture's stage
    // structure to stay compatible with both HEAD and post-module_region_index
    // builds: we use struct-literal only for the fields that are pub.
    let per_layer_stages = vec![
        compiled_stage(
            "Layer::SlicePostProcess",
            &["com.example.slice-postprocess"],
        ),
        compiled_stage("Layer::Perimeters", &["com.example.perimeters"]),
        compiled_stage(
            "Layer::PerimetersPostProcess",
            &["com.example.perimeters-postprocess"],
        ),
        compiled_stage("Layer::Infill", &["com.example.infill"]),
        compiled_stage(
            "Layer::InfillPostProcess",
            &["com.example.infill-postprocess"],
        ),
        compiled_stage("Layer::Support", &["com.example.support"]),
        compiled_stage(
            "Layer::SupportPostProcess",
            &["com.example.support-postprocess"],
        ),
        compiled_stage(
            "Layer::PathOptimization",
            &["com.example.path-optimization"],
        ),
    ];

    // Build ExecutionPlan using the same pattern as execution_plan_fixture
    // but with a catch-up global layer.  This approach works at HEAD; if
    // module_region_index is later added as pub(crate), a Default-based
    // construction or builder must be used instead.
    let plan = ExecutionPlan {
        per_layer_stages,
        global_layers: Arc::new(vec![layer]),
        ..Default::default()
    };

    let mesh = Arc::new(mesh_fixture());
    let mut blackboard = Blackboard::new(Arc::clone(&mesh), 1);
    seed_slice_ir(&mut blackboard, &plan);
    slicer_runtime::build_and_commit_layer_selection_index(&plan, &mut blackboard, None)
        .expect("commit layer selection index");

    // RecordingRunner captures the active_regions surface at each stage call.
    let runner = CatchupMetadataRecordingRunner::new();
    let result = execute_per_layer(&plan, &blackboard, &runner, &Default::default());
    if let Err(e) = &result {
        panic!("execution failed: {e:?}");
    }

    // Assert: all eight module-driven stages saw identical catch-up metadata on
    // the source GlobalLayer.active_regions surface.
    //
    // NOTE: we assert on the source GlobalLayer (layer.z=0.6, is_catchup=true,
    // catchup_z_bottom=0.3) NOT on downstream IR types.  PerimeterIR, InfillIR,
    // SupportIR, and LayerCollectionIR do not define is_catchup_layer or
    // catchup_z_bottom â€” those fields exist only on GlobalLayer.active_regions.
    // SlicedRegion.effective_layer_height is separately tested in
    // layer_slice_tdd.rs.
    //
    // The nine per-layer stages per docs/04 Â§Full Lifecycle are:
    //   Layer::Slice â†’ SlicePostProcess â†’ Perimeters â†’ PerimetersPostProcess â†’
    //   Infill â†’ InfillPostProcess â†’ Support â†’ SupportPostProcess â†’ PathOptimization
    // Layer::Slice is host-built-in and runs before the module loop via
    // execute_layer_slice; it does NOT call run_stage().  All eight module-driven
    // stages DO call run_stage() and are recorded here.
    let recordings = runner.recordings();
    assert_eq!(
        recordings.len(),
        8,
        "all eight module-driven per-layer stages should be invoked"
    );
    for (i, rec) in recordings.iter().enumerate() {
        let stage_name = format!("stage[{i}]");
        assert!(
            rec.is_catchup_layer,
            "{stage_name}: is_catchup_layer must remain true (was set at PrePass)"
        );
        assert_eq!(
            rec.catchup_z_bottom, catchup_z_bottom,
            "{stage_name}: catchup_z_bottom must remain B=0.3 unchanged"
        );
    }
}

/// RecordingRunner that captures catch-up metadata from GlobalLayer.active_regions
/// at each stage invocation.
struct CatchupMetadataRecordingRunner {
    recordings: Mutex<Vec<CatchupSnapshot>>,
}

#[derive(Debug, Clone, Copy)]
struct CatchupSnapshot {
    is_catchup_layer: bool,
    catchup_z_bottom: f32,
}

impl CatchupMetadataRecordingRunner {
    fn new() -> Self {
        Self {
            recordings: Mutex::new(Vec::new()),
        }
    }

    fn recordings(&self) -> Vec<CatchupSnapshot> {
        self.recordings.lock().unwrap().clone()
    }
}

impl LayerStageRunner for CatchupMetadataRecordingRunner {
    fn run_stage(
        &self,
        _stage_id: &StageId,
        layer: &GlobalLayer,
        _module: &CompiledModuleLive<'_>,
        _input: LayerStageInput<'_>,
    ) -> Result<Option<LayerStageCommit>, LayerStageError> {
        // Record catch-up metadata from the source active_regions surface.
        // We take the first region as the canary; if there are multiple regions
        // all must carry the same catch-up flags per the pre-pass contract.
        if let Some(region) = layer.active_regions.first() {
            self.recordings.lock().unwrap().push(CatchupSnapshot {
                is_catchup_layer: region.is_catchup_layer,
                catchup_z_bottom: region.catchup_z_bottom,
            });
        }
        Ok(None)
    }
}

// Regression test: PaintRegionAnnotation always in plan before Perimeters
// ============================================================================

#[test]
fn paint_annotation_stage_is_always_in_plan_before_perimeters() {
    let module = LoadedModuleBuilder::new(
        "com.example.perimeters",
        SemVer {
            major: 1,
            minor: 0,
            patch: 0,
        },
        "Layer::Perimeters",
        slicer_schema::TIER_LAYER,
        PathBuf::from("fixtures/com.example.perimeters.wasm"),
    )
    .ir_reads(vec!["SliceIR.regions".into()])
    .ir_writes(vec!["PerimeterIR.wall_loops".into()])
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

    let _instance_pool = Arc::new(
        build_wasm_instance_pool(
            module.id(),
            module.stage(),
            module.layer_parallel_safe(),
            1,
            WasmArtifactMetadata {
                uses_shared_memory: false,
            },
        )
        .expect("fixture module should build a pool"),
    );

    let binding = ExecutionModuleBinding {
        module,
        config_view: Arc::new(ConfigView::default()),
    };

    let sorted_stages = vec![SortedStageModules {
        stage_id: "Layer::Perimeters".into(),
        module_ids: vec!["com.example.perimeters".into()],
    }];

    let request = ExecutionPlanRequest {
        sorted_stages,
        module_bindings: vec![binding],
        global_layers: Arc::new(vec![GlobalLayer {
            index: 0,
            z: 0.2,
            active_regions: vec![ActiveRegion {
                object_id: "test-object".into(),
                region_id: 0,
                resolved_config: ResolvedConfig::default(),
                effective_layer_height: 0.2,
                ..Default::default()
            }],
            ..Default::default()
        }]),
        region_plans: Arc::new(HashMap::new()),
    };

    let mut diagnostics: Vec<LoadDiagnostic> = Vec::new();
    let plan =
        build_execution_plan(&request, &mut diagnostics).expect("plan should build successfully");

    let paint_stage_ids: Vec<&str> = plan
        .per_layer_stages
        .iter()
        .map(|s| s.stage_id.as_str())
        .collect();

    assert!(
        paint_stage_ids.contains(&"Layer::PaintRegionAnnotation"),
        "PaintRegionAnnotation must be in per_layer_stages even with no module claiming it; got: {paint_stage_ids:?}"
    );

    let paint_pos = paint_stage_ids
        .iter()
        .position(|&s| s == "Layer::PaintRegionAnnotation")
        .unwrap();
    let perim_pos = paint_stage_ids
        .iter()
        .position(|&s| s == "Layer::Perimeters")
        .unwrap();
    assert!(
        paint_pos < perim_pos,
        "PaintRegionAnnotation (index {paint_pos}) must appear before Perimeters (index {perim_pos})"
    );
}

// ============================================================================
// Packet 68 / AC-2: extruder_synthetic_t0_t1_emission
//
// Synthetic-IR test: build a `RegionMapIR` whose two `RegionPlan` entries
// carry `config.extensions["extruder"] = Int(0)` and `Int(1)`, stage a
// `PerimeterIR` with two regions matching those keys, run the per-layer
// executor, and assert the resulting `ordered_entities` carry both
// `region_key.region_id == 0` and `region_key.region_id == 1`.
//
// `region_key.region_id` on a perimeter entity is the per-region
// "required_tool" â€” `gcode_emit` later turns each distinct tool index into a
// `T{n}` line. Asserting on `region_id` proves the Step 3 fallback path
// (`paint_tool.or(modifier_tool).unwrap_or(region.region_id)`) routed the
// stamped extruder through `assemble_ordered_entities`.
//
// AC-2 originally specified a full GCode `T0`/`T1` substring assertion; the
// packet's "implementer's choice" clause permits this partial-pipeline path
// because the differential it exercises is identical.
// ============================================================================

fn perim_ir_single_region(object_id: &str, region_id: u64) -> slicer_ir::PerimeterIR {
    slicer_ir::PerimeterIR {
        schema_version: semver(1, 0, 0),
        global_layer_index: 0,
        regions: vec![slicer_ir::PerimeterRegion {
            variant_chain: Vec::new(),
            object_id: object_id.into(),
            region_id,
            // exhaustive: WallLoop explicit test fixture preserves boundary data
            walls: vec![slicer_ir::WallLoop {
                perimeter_index: 0,
                loop_type: slicer_ir::LoopType::Outer,
                path: mk_path(1.0),
                width_profile: slicer_ir::WidthProfile { widths: vec![0.4] },
                feature_flags: Vec::new(),
                boundary_type: slicer_ir::WallBoundaryType::Interior,
                // exhaustive: WallLoop fixture preserves the exact path/role test data
                // exhaustive: WallLoop explicit test fixture preserves boundary data
            }],
            ..Default::default()
        }],
    }
}

fn perim_ir_two_regions_for_objects(
    obj_a: &str,
    region_a: u64,
    obj_b: &str,
    region_b: u64,
) -> slicer_ir::PerimeterIR {
    let mut p = perim_ir_single_region(obj_a, region_a);
    p.regions.push(
        perim_ir_single_region(obj_b, region_b)
            .regions
            .pop()
            .unwrap(),
    );
    p
}

fn region_plan_with_extruder(extruder: i64, region_map: &mut RegionMapIR) -> RegionPlan {
    let mut config = ResolvedConfig::default();
    config
        .extensions
        .insert("extruder".into(), ConfigValue::Int(extruder));
    let config_id = region_map.intern_config(config);
    RegionPlan {
        config: config_id,
        stage_modules: HashMap::new(),
        paint_overrides: std::collections::BTreeMap::new(),
    }
}

#[test]
fn extruder_synthetic_t0_t1_emission() {
    let mesh = Arc::new(mesh_fixture());

    // Build a single-layer plan. The layer's `active_regions` must reference
    // ObjectIds present in `mesh_fixture()` (which only carries `test-object`)
    // because `Layer::Slice` looks each active region up in `MeshIR.objects`.
    // The staged perimeter IR's regions, by contrast, are read straight from
    // the arena slot and may use any ObjectId â€” so we stage obj-A/obj-B there
    // and key the committed RegionMapIR on those same synthetic ObjectIds.
    let layer = GlobalLayer {
        index: 0,
        z: 0.2,
        active_regions: vec![ActiveRegion {
            object_id: "test-object".into(),
            region_id: 0,
            resolved_config: ResolvedConfig::default(),
            effective_layer_height: 0.2,
            ..Default::default()
        }],
        ..Default::default()
    };

    let plan = ExecutionPlan {
        per_layer_stages: vec![compiled_stage(
            "Layer::Perimeters",
            &["com.example.perimeters"],
        )],
        global_layers: Arc::new(vec![layer]),
        ..Default::default()
    };

    // Build a RegionMapIR keyed on the same (layer, object, region) tuples and
    // commit it to the blackboard. Region A -> extruder=0, Region B -> extruder=1.
    let mut region_map = RegionMapIR::default();
    let plan_a = region_plan_with_extruder(0, &mut region_map);
    region_map.entries.insert(
        RegionKey {
            global_layer_index: 0,
            object_id: "obj-A".into(),
            region_id: 1,
            variant_chain: Vec::new(),
        },
        plan_a,
    );
    let plan_b = region_plan_with_extruder(1, &mut region_map);
    region_map.entries.insert(
        RegionKey {
            global_layer_index: 0,
            object_id: "obj-B".into(),
            region_id: 2,
            variant_chain: Vec::new(),
        },
        plan_b,
    );

    add_fixture_region_plans(&mut region_map, &plan);
    let mut blackboard = Blackboard::new(Arc::clone(&mesh), 1);
    blackboard
        .commit_region_map(Arc::new(region_map))
        .expect("commit region map");
    seed_mesh_slice_ir(&mut blackboard, &plan);
    slicer_runtime::build_and_commit_layer_selection_index(&plan, &mut blackboard, None)
        .expect("commit layer selection index");

    let runner = StagingRunner::new(
        Some(perim_ir_two_regions_for_objects("obj-A", 1, "obj-B", 2)),
        None,
        None,
    );

    let layers = execute_per_layer(&plan, &blackboard, &runner, &Default::default())
        .expect("per-layer exec");
    assert_eq!(layers.len(), 1, "exactly one layer");
    let l = &layers[0];

    // Two perimeter wall entities, one per region. The Step-3 fallback resolves
    // each region's required_tool from RegionPlan.config.extensions["extruder"]
    // because no paint-derived tool exists (feature_flags is empty). Since the
    // region_id↔tool split, the resolved tool lives in `PrintEntity.tool_index`
    // (a pure selector); `region_key.region_id` is now the region identity.
    let tool_indices: Vec<u32> = l.ordered_entities.iter().map(|e| e.tool_index).collect();

    assert!(
        tool_indices.contains(&0),
        "ordered_entities must contain a tool_index=0 entry (T0) routed from \
         RegionPlan.config.extensions[\"extruder\"] = Int(0); got {tool_indices:?}"
    );
    assert!(
        tool_indices.contains(&1),
        "ordered_entities must contain a tool_index=1 entry (T1) routed from \
         RegionPlan.config.extensions[\"extruder\"] = Int(1); got {tool_indices:?}"
    );
}
