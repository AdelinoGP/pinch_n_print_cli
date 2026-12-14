#![allow(missing_docs)]

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use slicer_ir::{
    ActiveRegion, ConfigId, ConfigValue, ConfigView, GlobalLayer, RegionKey, RegionPlan, SemVer,
};
use slicer_scheduler::{
    build_execution_plan, CompiledModuleStatic, ConfigFieldEntry, ExecutionModuleBinding,
    ExecutionPlanRequest, LoadDiagnostic, LoadedModuleBuilder, SortedStageModules,
};

#[test]
fn freezes_sorted_stage_buckets_runtime_bindings_and_shared_ir_ownership() {
    let global_layers = Arc::new(vec![GlobalLayer {
        index: 0,
        z: 0.2,
        is_sync_layer: true,
        ..Default::default()
    }]);
    let region_plans = Arc::new(HashMap::from([(
        RegionKey {
            global_layer_index: 0,
            object_id: String::from("cube"),
            region_id: 7,
            variant_chain: Vec::new(),
        },
        RegionPlan {
            config: ConfigId::default(),
            stage_modules: HashMap::new(),
            paint_overrides: BTreeMap::new(),
        },
    )]));

    let prepass_module = bound_module(
        loaded_module(
            "com.example.mesh-analysis",
            "PrePass::MeshAnalysis",
            &["MeshIR.objects"],
            &["SurfaceClassificationIR.per_object"],
            true,
        ),
        config_view(&[("feature.prepass", ConfigValue::Bool(true))]),
        4,
    );
    let layer_module = bound_module(
        loaded_module(
            "com.example.perimeters",
            "Layer::Perimeters",
            &["SliceIR.regions"],
            &["PerimeterIR.regions.walls"],
            true,
        ),
        config_view(&[("walls", ConfigValue::Int(3))]),
        4,
    );
    let finalization_module = bound_module(
        loaded_module(
            "com.example.finalizer",
            "PostPass::LayerFinalization",
            &["LayerCollectionIR.layers"],
            &["LayerCollectionIR.finalized"],
            false,
        ),
        config_view(&[("emit-checkpoints", ConfigValue::Bool(false))]),
        4,
    );
    let postpass_module = bound_module(
        loaded_module(
            "com.example.text-post",
            "PostPass::TextPostProcess",
            &["GCodeIR.text"],
            &["GCodeIR.text"],
            false,
        ),
        config_view(&[("footer", ConfigValue::String(String::from("done")))]),
        4,
    );

    let request = ExecutionPlanRequest {
        sorted_stages: vec![
            sorted_stage("PrePass::RegionMapping", &[]),
            sorted_stage("PrePass::MeshAnalysis", &["com.example.mesh-analysis"]),
            sorted_stage("Layer::Perimeters", &["com.example.perimeters"]),
            sorted_stage("PostPass::LayerFinalization", &["com.example.finalizer"]),
            sorted_stage("PostPass::GCodeEmit", &[]),
            sorted_stage("PostPass::TextPostProcess", &["com.example.text-post"]),
        ],
        module_bindings: vec![
            prepass_module.clone(),
            layer_module.clone(),
            finalization_module.clone(),
            postpass_module.clone(),
        ],
        global_layers: Arc::clone(&global_layers),
        region_plans: Arc::clone(&region_plans),
    };

    let plan = build_execution_plan(&request, &mut Vec::<LoadDiagnostic>::new())
        .expect("execution plan builder should freeze validated order and bindings");

    assert_eq!(plan.prepass_stages.len(), 1);
    assert_eq!(plan.prepass_stages[0].stage_id, "PrePass::MeshAnalysis");
    assert_module(
        &plan.prepass_stages[0].modules[0],
        &prepass_module,
        &["MeshIR.objects"],
        &["SurfaceClassificationIR.per_object"],
    );

    // `build_execution_plan` auto-injects an empty `Layer::PaintRegionAnnotation`
    // stage so the host annotator runs before downstream stages need
    // segment_annotations (packet-64). Skip past it when locating the user-facing
    // stage under test.
    let perimeters_stage = plan
        .per_layer_stages
        .iter()
        .find(|s| s.stage_id == "Layer::Perimeters")
        .expect("plan must contain Layer::Perimeters");
    assert_module(
        &perimeters_stage.modules[0],
        &layer_module,
        &["SliceIR.regions"],
        &["PerimeterIR.regions.walls"],
    );

    let finalization_stage = plan
        .layer_finalization_stage
        .as_ref()
        .expect("layer finalization should be isolated into its own bucket");
    assert_eq!(finalization_stage.stage_id, "PostPass::LayerFinalization");
    assert_module(
        &finalization_stage.modules[0],
        &finalization_module,
        &["LayerCollectionIR.layers"],
        &["LayerCollectionIR.finalized"],
    );

    assert_eq!(plan.postpass_stages.len(), 1);
    assert_eq!(
        plan.postpass_stages[0].stage_id,
        "PostPass::TextPostProcess"
    );
    assert_module(
        &plan.postpass_stages[0].modules[0],
        &postpass_module,
        &["GCodeIR.text"],
        &["GCodeIR.text"],
    );

    assert!(Arc::ptr_eq(&plan.global_layers, &global_layers));
    assert!(Arc::ptr_eq(&plan.region_plans, &region_plans));
}

fn assert_module(
    compiled: &CompiledModuleStatic,
    expected: &ExecutionModuleBinding,
    expected_reads: &[&str],
    expected_writes: &[&str],
) {
    assert_eq!(compiled.module_id(), expected.module.id());
    assert_eq!(compiled.ir_read_mask().paths, strings(expected_reads));
    assert_eq!(compiled.ir_write_mask().paths, strings(expected_writes));
    assert!(Arc::ptr_eq(compiled.config_view(), &expected.config_view));
}

fn bound_module(
    module: slicer_scheduler::LoadedModule,
    config_view: ConfigView,
    _host_parallelism: usize,
) -> ExecutionModuleBinding {
    // Ensure the module's declared `[config.schema]` covers every key the
    // fixture-built `ConfigView` exposes, so the plan-build declared-read
    // guardrail (`ExecutionPlanError::UndeclaredConfigKey`) doesn't reject
    // the synthetic fixture. This mirrors the production contract where
    // live views come from `bind_module_config_view(module, source)`.
    let mut schema = module.config_schema().clone();
    for key in config_view.keys() {
        schema.entries.insert(
            key.clone(),
            ConfigFieldEntry {
                field_type: "bool".to_string(),
                ..Default::default()
            },
        );
    }
    let module = LoadedModuleBuilder::new(
        module.id(),
        module.version(),
        module.stage(),
        String::new(),
        module.wasm_path().to_path_buf(),
    )
    .ir_reads(module.ir_reads().to_vec())
    .ir_writes(module.ir_writes().to_vec())
    .min_host_version(module.min_host_version())
    .layer_parallel_safe(module.layer_parallel_safe())
    .config_schema(schema)
    .build();

    ExecutionModuleBinding {
        module,
        config_view: Arc::new(config_view),
    }
}

fn sorted_stage(stage_id: &str, module_ids: &[&str]) -> SortedStageModules {
    SortedStageModules {
        stage_id: String::from(stage_id),
        module_ids: strings(module_ids),
    }
}

fn config_view(entries: &[(&str, ConfigValue)]) -> ConfigView {
    ConfigView::from_map(
        entries
            .iter()
            .map(|(key, value)| (String::from(*key), value.clone()))
            .collect(),
    )
}

fn loaded_module(
    id: &str,
    stage: &str,
    ir_reads: &[&str],
    ir_writes: &[&str],
    layer_parallel_safe: bool,
) -> slicer_scheduler::LoadedModule {
    LoadedModuleBuilder::new(
        id,
        semver(1, 0, 0),
        stage,
        String::new(),
        PathBuf::from(format!("fixtures/{id}.wasm")),
    )
    .ir_reads(strings(ir_reads))
    .ir_writes(strings(ir_writes))
    .min_host_version(semver(0, 1, 0))
    .min_ir_schema(semver(1, 0, 0))
    .max_ir_schema(semver(2, 0, 0))
    .layer_parallel_safe(layer_parallel_safe)
    .build()
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| String::from(*value)).collect()
}

fn semver(major: u32, minor: u32, patch: u32) -> SemVer {
    SemVer {
        major,
        minor,
        patch,
    }
}

// â”€â”€ Layer index budget tests â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

#[test]
fn layer_index_budget_boundaries() {
    use slicer_scheduler::{ExecutionPlanError, MAX_LAYER_INDEX};

    // Each row is (layer index, expected `LayerIndexBudgetExceeded` payload).
    // `None` must build a plan that carries the layer; `Some((layer_index,
    // budget))` must fail with exactly those field values. The production
    // check rejects `index >= MAX_LAYER_INDEX`, so both sides of the boundary
    // and both sides of the `u32` range are covered.
    let rows: [(u32, Option<(u32, u32)>); 4] = [
        (0, None),
        (MAX_LAYER_INDEX - 1, None),
        (MAX_LAYER_INDEX, Some((MAX_LAYER_INDEX, MAX_LAYER_INDEX))),
        (u32::MAX, Some((u32::MAX, MAX_LAYER_INDEX))),
    ];

    for (index, expected_payload) in rows {
        let request = ExecutionPlanRequest {
            sorted_stages: Vec::new(),
            module_bindings: Vec::new(),
            global_layers: Arc::new(vec![GlobalLayer {
                index,
                ..Default::default()
            }]),
            region_plans: Arc::new(HashMap::new()),
        };

        match (
            build_execution_plan(&request, &mut Vec::<LoadDiagnostic>::new()),
            expected_payload,
        ) {
            (Ok(plan), None) => {
                let carried: Vec<u32> =
                    plan.global_layers.iter().map(|layer| layer.index).collect();
                assert_eq!(
                    carried,
                    vec![index],
                    "layer row {index} must be accepted and carried into the plan"
                );
            }
            (
                Err(ExecutionPlanError::LayerIndexBudgetExceeded {
                    layer_index,
                    budget,
                }),
                Some((expected_index, expected_budget)),
            ) => {
                assert_eq!(
                    layer_index, expected_index,
                    "layer row {index} must report the offending index"
                );
                assert_eq!(
                    budget, expected_budget,
                    "layer row {index} must report the configured budget"
                );
            }
            (other, expected) => panic!(
                "layer row {index} must yield {}, got {other:?}",
                if expected.is_some() {
                    "LayerIndexBudgetExceeded"
                } else {
                    "Ok"
                }
            ),
        }
    }
}

#[test]
fn error_display_includes_layer_budget_remediation() {
    use slicer_scheduler::ExecutionPlanError;

    let err = ExecutionPlanError::LayerIndexBudgetExceeded {
        layer_index: 200_000,
        budget: 100_000,
    };
    let msg = err.to_string();
    assert!(msg.contains("200000"), "should include actual index: {msg}");
    assert!(msg.contains("100000"), "should include budget: {msg}");
    assert!(
        msg.contains("reduce layer count or increase layer height"),
        "should include the full remediation clause: {msg}"
    );
}

// â”€â”€ Region map cap tests â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

fn region_key(global_layer_index: u32, object_id: String, region_id: u64) -> RegionKey {
    RegionKey {
        global_layer_index,
        object_id,
        region_id,
        variant_chain: Vec::new(),
    }
}

fn region_plan() -> RegionPlan {
    RegionPlan {
        config: ConfigId::default(),
        stage_modules: HashMap::new(),
        paint_overrides: BTreeMap::new(),
    }
}

fn region_request(region_plans: Arc<HashMap<RegionKey, RegionPlan>>) -> ExecutionPlanRequest {
    ExecutionPlanRequest {
        sorted_stages: Vec::new(),
        module_bindings: Vec::new(),
        global_layers: Arc::new(Vec::new()),
        region_plans,
    }
}

/// Asserts one over-cap row is rejected with the exact computed entry count,
/// config cap and contributor list, then hands the same allocation back so the
/// caller can extend it.
fn assert_region_cap_rejected(
    entries: HashMap<RegionKey, RegionPlan>,
    expected_count: usize,
    expected_contributors: &[(&str, usize, usize)],
) -> HashMap<RegionKey, RegionPlan> {
    use slicer_scheduler::{ExecutionPlanError, DEFAULT_REGION_MAP_CAP};

    assert_eq!(
        entries.len(),
        expected_count,
        "region map row fixture must hold exactly {expected_count} entries"
    );
    let shared = Arc::new(entries);
    let outcome = build_execution_plan(
        &region_request(Arc::clone(&shared)),
        &mut Vec::<LoadDiagnostic>::new(),
    );
    match outcome {
        Err(ExecutionPlanError::RegionMapCapExceeded {
            entry_count,
            cap,
            top_contributors,
        }) => {
            assert_eq!(
                entry_count, expected_count,
                "region map row with {expected_count} entries must report the exact computed entry count"
            );
            assert_eq!(
                cap, DEFAULT_REGION_MAP_CAP,
                "region map row with {expected_count} entries must report the configured cap"
            );
            let actual: Vec<(&str, usize, usize)> = top_contributors
                .iter()
                .map(|contributor| {
                    (
                        contributor.object_id.as_str(),
                        contributor.region_count,
                        contributor.layer_count,
                    )
                })
                .collect();
            assert_eq!(
                actual, expected_contributors,
                "region map row with {expected_count} entries must name the top \
                 (object_id, region_count, layer_count) contributors in deterministic order"
            );
        }
        other => panic!(
            "region map row with {expected_count} entries must be rejected with RegionMapCapExceeded, got {other:?}"
        ),
    }
    Arc::try_unwrap(shared)
        .unwrap_or_else(|_| panic!("a rejected plan must not retain the region map"))
}

#[test]
fn region_map_cap_boundaries() {
    use slicer_scheduler::DEFAULT_REGION_MAP_CAP;

    // Build the cap-sized map exactly once; every row below reuses it. The
    // original fixture key shape is `(i / 10, obj-{i % 3}, i)`.
    let mut entries = HashMap::with_capacity(DEFAULT_REGION_MAP_CAP + 7);
    for i in 0..DEFAULT_REGION_MAP_CAP {
        entries.insert(
            region_key((i / 10) as u32, format!("obj-{}", i % 3), i as u64),
            region_plan(),
        );
    }
    assert_eq!(
        entries.len(),
        DEFAULT_REGION_MAP_CAP,
        "the (i / 10, obj-{{i % 3}}, i) key shape must stay collision-free, or the rows stop sitting on the cap"
    );

    // Row: exactly at the cap — accepted, and the whole map must reach the plan.
    let shared = Arc::new(entries);
    let at_cap = build_execution_plan(
        &region_request(Arc::clone(&shared)),
        &mut Vec::<LoadDiagnostic>::new(),
    );
    match at_cap {
        Ok(plan) => assert_eq!(
            plan.region_plans.len(),
            DEFAULT_REGION_MAP_CAP,
            "a plan at the cap must carry every region entry"
        ),
        Err(error) => panic!(
            "region map row with {DEFAULT_REGION_MAP_CAP} entries must be accepted, got {error:?}"
        ),
    }
    // The accepted plan held the other Arc clone; dropping it makes the map
    // uniquely owned again so the same allocation can be extended.
    let mut entries = Arc::try_unwrap(shared).unwrap_or_else(|_| {
        panic!("the accepted plan must release the region map before extension")
    });

    // Row: cap + 1 — one new region id (cap) with a distinct object id.
    let extra = entries.len();
    entries.insert(
        region_key(0, format!("overflow-obj-{extra}"), extra as u64),
        region_plan(),
    );
    // The base fixture spreads `cap` entries evenly over three objects and
    // `cap / 10` layers; each overflow object adds exactly one entry on layer 0.
    let per_object_regions = DEFAULT_REGION_MAP_CAP / 3;
    let per_object_layers = DEFAULT_REGION_MAP_CAP / 10;
    let overflow_zero = format!("overflow-obj-{DEFAULT_REGION_MAP_CAP}");
    let overflow_one = format!("overflow-obj-{}", DEFAULT_REGION_MAP_CAP + 1);
    let mut entries = assert_region_cap_rejected(
        entries,
        DEFAULT_REGION_MAP_CAP + 1,
        &[
            ("obj-0", per_object_regions, per_object_layers),
            ("obj-1", per_object_regions, per_object_layers),
            ("obj-2", per_object_regions, per_object_layers),
            (overflow_zero.as_str(), 1, 1),
        ],
    );

    // Row: cap + 7 — the same map extended by six more new region ids.
    while entries.len() < DEFAULT_REGION_MAP_CAP + 7 {
        let extra = entries.len();
        entries.insert(
            region_key(0, format!("overflow-obj-{extra}"), extra as u64),
            region_plan(),
        );
    }
    assert_region_cap_rejected(
        entries,
        DEFAULT_REGION_MAP_CAP + 7,
        &[
            ("obj-0", per_object_regions, per_object_layers),
            ("obj-1", per_object_regions, per_object_layers),
            ("obj-2", per_object_regions, per_object_layers),
            // Seven overflow objects tie at (1, 1), so the object-id tie-break
            // keeps the two lexicographically smallest and truncates the rest.
            (overflow_zero.as_str(), 1, 1),
            (overflow_one.as_str(), 1, 1),
        ],
    );
}

#[test]
fn error_display_includes_region_map_remediation() {
    use slicer_scheduler::{ExecutionPlanError, RegionMapContributor};

    let err = ExecutionPlanError::RegionMapCapExceeded {
        entry_count: 2000,
        cap: 1000,
        top_contributors: vec![
            RegionMapContributor {
                object_id: "cube".to_string(),
                region_count: 1500,
                layer_count: 20,
            },
            RegionMapContributor {
                object_id: "sphere".to_string(),
                region_count: 500,
                layer_count: 10,
            },
        ],
    };
    let msg = err.to_string();
    assert!(msg.contains("2000"), "should include entry count: {msg}");
    assert!(msg.contains("1000"), "should include cap: {msg}");
    assert!(
        msg.contains("top contributing (object_id, region_count, layer_count) tuples"),
        "should label the contributor list: {msg}"
    );
    assert!(
        msg.contains("(cube, 1500, 20)"),
        "should render each contributor as an (object_id, region_count, layer_count) tuple: {msg}"
    );
    assert!(
        msg.contains("(sphere, 500, 10)"),
        "should render every contributor tuple, not just the first: {msg}"
    );
    assert!(
        msg.contains("reduce region granularity"),
        "should include the region granularity hint: {msg}"
    );
    assert!(
        msg.contains("raise cap"),
        "should include the raise-cap hint: {msg}"
    );
    assert!(
        msg.contains("split job"),
        "should include the split-job hint: {msg}"
    );
}

// â”€â”€ Deterministic plan construction â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

#[test]
fn plan_construction_is_deterministic_across_repeated_calls() {
    let mk_request = || {
        let module = bound_module(
            loaded_module("com.test.infill", "Layer::Infill", &[], &[], true),
            ConfigView::from_map(HashMap::new()),
            4,
        );
        ExecutionPlanRequest {
            sorted_stages: vec![sorted_stage("Layer::Infill", &["com.test.infill"])],
            module_bindings: vec![module],
            global_layers: Arc::new(vec![
                GlobalLayer {
                    index: 0,
                    z: 0.2,
                    ..Default::default()
                },
                GlobalLayer {
                    index: 1,
                    z: 0.4,
                    ..Default::default()
                },
            ]),
            region_plans: Arc::new(HashMap::new()),
        }
    };

    let plan_a = build_execution_plan(&mk_request(), &mut Vec::<LoadDiagnostic>::new()).unwrap();
    let plan_b = build_execution_plan(&mk_request(), &mut Vec::<LoadDiagnostic>::new()).unwrap();

    assert_eq!(plan_a.per_layer_stages.len(), plan_b.per_layer_stages.len());
    let infill_a = plan_a
        .per_layer_stages
        .iter()
        .find(|s| s.stage_id == "Layer::Infill")
        .expect("plan_a must contain Layer::Infill");
    let infill_b = plan_b
        .per_layer_stages
        .iter()
        .find(|s| s.stage_id == "Layer::Infill")
        .expect("plan_b must contain Layer::Infill");
    assert_eq!(
        infill_a.modules[0].module_id(),
        infill_b.modules[0].module_id(),
    );
    assert_eq!(plan_a.global_layers.len(), plan_b.global_layers.len());
}

// â”€â”€ Resource-bound enforcement / bounded-failure contracts â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

#[test]
fn layer_budget_check_preempts_module_binding_errors() {
    // Resource-bound failures must fire before coupling/binding failures so the
    // operator gets the actionable budget diagnostic per docs/12 Â§Resource Bounds.
    use slicer_scheduler::{ExecutionPlanError, MAX_LAYER_INDEX};

    let request = ExecutionPlanRequest {
        // Reference an unbound module â€” would normally surface MissingModuleBinding.
        sorted_stages: vec![sorted_stage("Layer::Infill", &["com.test.absent"])],
        module_bindings: Vec::new(),
        global_layers: Arc::new(vec![GlobalLayer {
            index: MAX_LAYER_INDEX,
            z: 0.2,
            ..Default::default()
        }]),
        region_plans: Arc::new(HashMap::new()),
    };

    match build_execution_plan(&request, &mut Vec::<LoadDiagnostic>::new())
        .expect_err("budget should preempt binding error")
    {
        ExecutionPlanError::LayerIndexBudgetExceeded { .. } => {}
        other => panic!("expected LayerIndexBudgetExceeded to preempt, got {other:?}"),
    }
}

#[test]
fn layer_budget_reports_first_offending_layer_deterministically() {
    use slicer_scheduler::{ExecutionPlanError, MAX_LAYER_INDEX};

    let request = ExecutionPlanRequest {
        sorted_stages: Vec::new(),
        module_bindings: Vec::new(),
        global_layers: Arc::new(vec![
            GlobalLayer {
                index: MAX_LAYER_INDEX,
                z: 0.0,
                ..Default::default()
            },
            GlobalLayer {
                index: MAX_LAYER_INDEX + 1,
                z: 0.2,
                ..Default::default()
            },
            GlobalLayer {
                index: u32::MAX,
                z: 0.4,
                ..Default::default()
            },
        ]),
        region_plans: Arc::new(HashMap::new()),
    };

    for _ in 0..5 {
        match build_execution_plan(&request, &mut Vec::<LoadDiagnostic>::new())
            .expect_err("must reject")
        {
            ExecutionPlanError::LayerIndexBudgetExceeded { layer_index, .. } => {
                assert_eq!(
                    layer_index, MAX_LAYER_INDEX,
                    "must report first offending layer in vector order, deterministically"
                );
            }
            other => panic!("expected LayerIndexBudgetExceeded, got {other:?}"),
        }
    }
}

#[test]
fn duplicate_module_binding_rejected_with_stable_diagnostic() {
    use slicer_scheduler::ExecutionPlanError;

    let mk_binding = || {
        bound_module(
            loaded_module("com.test.dup", "Layer::Infill", &[], &[], true),
            ConfigView::from_map(HashMap::new()),
            2,
        )
    };
    let request = ExecutionPlanRequest {
        sorted_stages: vec![sorted_stage("Layer::Infill", &["com.test.dup"])],
        module_bindings: vec![mk_binding(), mk_binding()],
        global_layers: Arc::new(vec![]),
        region_plans: Arc::new(HashMap::new()),
    };

    for _ in 0..3 {
        match build_execution_plan(&request, &mut Vec::<LoadDiagnostic>::new())
            .expect_err("duplicate binding must be rejected")
        {
            ExecutionPlanError::DuplicateModuleBinding { module_id } => {
                assert_eq!(module_id.as_str(), "com.test.dup");
            }
            other => panic!("expected DuplicateModuleBinding, got {other:?}"),
        }
    }
}

// â”€â”€ Precomputed module-region index (TASK-131) â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

#[test]
fn resolve_active_regions_uses_precomputed_index() {
    // Build a plan with two modules and three regions spread across two layers.
    let global_layers = Arc::new(vec![
        GlobalLayer {
            index: 0,
            z: 0.2,
            active_regions: vec![active_region("cube", 1), active_region("cube", 2)],
            ..Default::default()
        },
        GlobalLayer {
            index: 1,
            z: 0.4,
            active_regions: vec![active_region("cube", 1)],
            ..Default::default()
        },
    ]);

    // Three region plans across two layers and two objects.
    let region_plans = Arc::new(HashMap::from([
        (
            RegionKey {
                global_layer_index: 0,
                object_id: "cube".into(),
                region_id: 1,
                variant_chain: Vec::new(),
            },
            RegionPlan {
                config: ConfigId::default(),
                stage_modules: HashMap::new(),
                paint_overrides: BTreeMap::new(),
            },
        ),
        (
            RegionKey {
                global_layer_index: 0,
                object_id: "cube".into(),
                region_id: 2,
                variant_chain: Vec::new(),
            },
            RegionPlan {
                config: ConfigId::default(),
                stage_modules: HashMap::new(),
                paint_overrides: BTreeMap::new(),
            },
        ),
        (
            RegionKey {
                global_layer_index: 1,
                object_id: "cube".into(),
                region_id: 1,
                variant_chain: Vec::new(),
            },
            RegionPlan {
                config: ConfigId::default(),
                stage_modules: HashMap::new(),
                paint_overrides: BTreeMap::new(),
            },
        ),
    ]));

    let mod_a = bound_module(
        loaded_module("mod.a", "Layer::Perimeters", &[], &[], true),
        ConfigView::from_map(HashMap::new()),
        4,
    );
    let mod_b = bound_module(
        loaded_module("mod.b", "Layer::Infill", &[], &[], true),
        ConfigView::from_map(HashMap::new()),
        4,
    );

    let request = ExecutionPlanRequest {
        sorted_stages: vec![
            sorted_stage("Layer::Perimeters", &["mod.a"]),
            sorted_stage("Layer::Infill", &["mod.b"]),
        ],
        module_bindings: vec![mod_a, mod_b],
        global_layers: Arc::clone(&global_layers),
        region_plans: Arc::clone(&region_plans),
    };

    let plan = build_execution_plan(&request, &mut Vec::<LoadDiagnostic>::new())
        .expect("plan should build");
    let perimeters_stage = plan
        .per_layer_stages
        .iter()
        .find(|s| s.stage_id == "Layer::Perimeters")
        .expect("plan must contain Layer::Perimeters");

    // mod.a on layer 0 â†’ 2 regions
    let layer0 = &global_layers[0];
    let result = plan.resolve_active_regions(layer0, &perimeters_stage.modules[0]);
    let region_keys: Vec<_> = result
        .iter()
        .map(|r| (r.object_id.clone(), r.region_id))
        .collect();
    assert_eq!(
        region_keys,
        &[("cube".into(), 1), ("cube".into(), 2)],
        "mod.a on layer 0 must find 2 regions"
    );

    // mod.a on layer 1 â†’ 1 region
    let layer1 = &global_layers[1];
    let result = plan.resolve_active_regions(layer1, &perimeters_stage.modules[0]);
    let region_keys: Vec<_> = result
        .iter()
        .map(|r| (r.object_id.clone(), r.region_id))
        .collect();
    assert_eq!(
        region_keys,
        &[("cube".into(), 1)],
        "mod.a on layer 1 must find 1 region"
    );
}

#[test]
fn resolve_active_regions_returns_empty_when_module_has_no_regions() {
    // Module `mod.a` has no regions at any layer â†’ returns empty slice (not error).
    let global_layers = Arc::new(vec![GlobalLayer {
        index: 0,
        z: 0.2,
        active_regions: vec![], // no active regions
        ..Default::default()
    }]);

    let region_plans = Arc::new(HashMap::new()); // no region plans

    let mod_a = bound_module(
        loaded_module("mod.a", "Layer::Perimeters", &[], &[], true),
        ConfigView::from_map(HashMap::new()),
        4,
    );

    let request = ExecutionPlanRequest {
        sorted_stages: vec![sorted_stage("Layer::Perimeters", &["mod.a"])],
        module_bindings: vec![mod_a],
        global_layers: Arc::clone(&global_layers),
        region_plans,
    };

    let plan = build_execution_plan(&request, &mut Vec::<LoadDiagnostic>::new())
        .expect("plan should build");
    let perimeters_stage = plan
        .per_layer_stages
        .iter()
        .find(|s| s.stage_id == "Layer::Perimeters")
        .expect("plan must contain Layer::Perimeters");

    let result = plan.resolve_active_regions(&global_layers[0], &perimeters_stage.modules[0]);
    assert!(
        result.is_empty(),
        "empty result for module with no regions must be an empty slice, not an error"
    );
}

fn active_region(object_id: &str, region_id: u64) -> ActiveRegion {
    ActiveRegion {
        object_id: object_id.to_string(),
        region_id,
        effective_layer_height: 0.2,
        ..Default::default()
    }
}

// â”€â”€ PrePass::SeamPlanning stage order tests (TASK-159) â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

#[test]
fn prepass_seam_planning_stage_orders_after_paint_segmentation() {
    use slicer_scheduler::STAGE_ORDER;

    // ADR-0077 Decision 7: the authoritative prepass order. The real driver
    // runs PaintSegmentation after ShellClassification and SeamPlanning after
    // every built-in, so the previous (stale) order is deliberately updated.
    let expected = [
        "PrePass::MeshAnalysis",
        "PrePass::LayerPlanning",
        "PrePass::RegionMapping",
        "PrePass::Slice",
        "PrePass::SliceTransform",
        "PrePass::OverhangAnnotation",
        "PrePass::ShellClassification",
        "PrePass::PaintSegmentation",
        "PrePass::SupportAnalysis",
        "PrePass::SupportGeometry",
        "PrePass::SeamPlanning",
        "PrePass::SlicePostProcess",
    ];
    let mut previous = None;
    for stage in expected {
        let index = STAGE_ORDER
            .iter()
            .position(|&s| s == stage)
            .unwrap_or_else(|| panic!("STAGE_ORDER must contain {stage}"));
        if let Some(previous_index) = previous {
            assert!(
                index > previous_index,
                "{stage} (index {index}) must follow the previous prepass stage (index {previous_index})"
            );
        }
        previous = Some(index);
    }
}
