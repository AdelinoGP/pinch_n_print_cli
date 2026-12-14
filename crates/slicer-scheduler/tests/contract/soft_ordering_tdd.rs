//! Packet 60: manifest soft ordering (`compatibility.after` / `.before`).
//!
//! Covers AC-8 (a)-(d). Priority rejection (AC-8 (e)) lives in
//! `soft_ordering_manifest_tdd.rs` because it needs a staged manifest file.

#![allow(missing_docs)]

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use slicer_ir::{ResolvedConfig, SemVer};
use slicer_scheduler::dag::ModuleNode;
use slicer_scheduler::validation::{DagValidationRequest, StageDag};
use slicer_scheduler::{
    bind_module_config_view, build_execution_plan, build_intra_stage_dag, topological_sort,
    validate_startup_dag, DagValidationPass, DiagnosticLevel, ExecutionModuleBinding,
    ExecutionPlan, ExecutionPlanRequest, LoadDiagnostic, LoadedModule, LoadedModuleBuilder,
    Producer, SchedulerError, SortedStageModules,
};

fn semver(major: u32, minor: u32, patch: u32) -> SemVer {
    SemVer {
        major,
        minor,
        patch,
    }
}

fn module(id: &str, stage: &str, priority: u32, after: &[&str], before: &[&str]) -> LoadedModule {
    LoadedModuleBuilder::new(
        id,
        semver(1, 0, 0),
        stage,
        slicer_schema::TIER_PREPASS,
        PathBuf::from(format!("fixtures/{id}.wasm")),
    )
    .ir_reads(vec![String::from("SliceIR")])
    .ir_writes(vec![String::from("SliceIR")])
    .priority(priority)
    .after(after.iter().map(|s| (*s).to_string()).collect())
    .before(before.iter().map(|s| (*s).to_string()).collect())
    .min_host_version(semver(0, 1, 0))
    .min_ir_schema(semver(1, 0, 0))
    .max_ir_schema(semver(2, 0, 0))
    .layer_parallel_safe(true)
    .build()
}

fn nodes_for(modules: &[LoadedModule], stage: &str) -> Vec<ModuleNode> {
    let producers: Vec<&dyn Producer> = modules.iter().map(|m| m as &dyn Producer).collect();
    build_intra_stage_dag(stage.to_string(), &producers)
        .expect("intra-stage DAG construction should succeed")
}

fn order(modules: &[LoadedModule], stage: &str) -> Vec<String> {
    topological_sort(&nodes_for(modules, stage)).expect("acyclic DAG")
}

fn cycle_error(modules: &[LoadedModule], stage: &str) -> Option<Vec<String>> {
    // exhaustive: test builds the full six-field validation request.
    let request = DagValidationRequest {
        modules: modules.to_vec(),
        stage_dags: vec![StageDag {
            stage: stage.to_string(),
            nodes: nodes_for(modules, stage),
        }],
        host_ir_schema_version: semver(1, 0, 0),
        host_version: semver(0, 1, 0),
        claim_holders: Vec::new(),
        access_audits: Vec::new(),
    };
    let report = validate_startup_dag(&request);
    report
        .errors
        .iter()
        .filter(|diagnostic| diagnostic.pass == DagValidationPass::CycleDetection)
        .find_map(|diagnostic| match &diagnostic.detail {
            SchedulerError::CyclicDependency { cycle } => Some(cycle.clone()),
            _ => None,
        })
}

/// Plan-assembly stimulus for a module set: one sorted stage per declared
/// stage, one binding per module.
///
/// No global layers and no region plans — soft ordering depends on neither, so
/// an empty population keeps the stimulus minimal and the expectation
/// independent of layer or region machinery.
fn plan_request(modules: &[LoadedModule]) -> ExecutionPlanRequest {
    let mut modules_by_stage: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for module in modules {
        modules_by_stage
            .entry(module.stage().to_string())
            .or_default()
            .push(module.id().to_string());
    }
    let sorted_stages = modules_by_stage
        .into_iter()
        .map(|(stage_id, mut module_ids)| {
            module_ids.sort();
            SortedStageModules {
                stage_id,
                module_ids,
            }
        })
        .collect();
    let module_bindings = modules
        .iter()
        .map(|module| {
            // exhaustive: ExecutionModuleBinding has no Default; the module and its frozen view are the pair
            ExecutionModuleBinding {
                module: module.clone(),
                config_view: bind_module_config_view(module, &ResolvedConfig::default()),
            }
        })
        .collect();
    // exhaustive: ExecutionPlanRequest has no Default; every field is part of this stimulus
    ExecutionPlanRequest {
        sorted_stages,
        module_bindings,
        global_layers: Arc::new(Vec::new()),
        region_plans: Arc::new(HashMap::new()),
    }
}

/// Drive the real `build_execution_plan` seam over `modules` and return the
/// assembled plan plus every diagnostic it appended.
fn plan_for(modules: &[LoadedModule]) -> (ExecutionPlan, Vec<LoadDiagnostic>) {
    let mut diagnostics: Vec<LoadDiagnostic> = Vec::new();
    let plan = build_execution_plan(&plan_request(modules), &mut diagnostics).expect(
        "a soft-ordering declaration naming an unloaded or other-stage module must not fail plan assembly",
    );
    (plan, diagnostics)
}

fn compiled_module_ids(plan: &ExecutionPlan, stage: &str) -> Vec<String> {
    plan.prepass_stages
        .iter()
        .chain(plan.per_layer_stages.iter())
        .chain(plan.postpass_stages.iter())
        .find(|compiled| compiled.stage_id == stage)
        .map(|compiled| {
            compiled
                .modules
                .iter()
                .map(|module| module.module_id().clone())
                .collect()
        })
        .unwrap_or_default()
}

/// AC-8(a): `after` orders a module after its target whatever the ids and
/// priorities, including a transitive chain with inverted priorities.
#[test]
fn after_orders_by_declaration_not_priority() {
    let stage = "PrePass::SliceTransform";
    let a = module("com.example.a", stage, 3000, &[], &[]);
    let b = module("com.example.b", stage, 2000, &["com.example.a"], &[]);
    let c = module("com.example.c", stage, 1000, &["com.example.b"], &[]);

    assert_eq!(
        order(&[c.clone(), b.clone(), a.clone()], stage),
        vec![
            String::from("com.example.a"),
            String::from("com.example.b"),
            String::from("com.example.c"),
        ],
        "transitive after chain must win over inverted priorities"
    );
    assert_eq!(cycle_error(&[c, b, a], stage), None);
}

/// AC-8(a) second arm: `before` is the mirror declaration.
#[test]
fn before_orders_by_declaration() {
    let stage = "PrePass::SlicePostProcess";
    let first = module(
        "com.example.first",
        stage,
        3000,
        &[],
        &["com.example.second"],
    );
    let second = module("com.example.second", stage, 1000, &[], &[]);

    assert_eq!(
        order(&[second, first], stage),
        vec![
            String::from("com.example.first"),
            String::from("com.example.second"),
        ]
    );
}

/// AC-8(b): a soft-order name that is not loaded is ignored without error.
#[test]
fn after_unknown_module_is_ignored() {
    let stage = "PrePass::SliceTransform";
    let a = module("com.example.a", stage, 1000, &["not.loaded"], &[]);
    let b = module("com.example.b", stage, 2000, &[], &[]);

    assert_eq!(
        order(&[b, a], stage),
        vec![String::from("com.example.a"), String::from("com.example.b")],
        "the missing declaration must add no edge; priority decides"
    );
}

/// AC-8(c): a soft-order cycle between loaded modules is rejected with
/// `SchedulerError::CyclicDependency`.
#[test]
fn soft_order_cycle_is_rejected() {
    let stage = "PrePass::SliceTransform";
    let a = module("com.example.a", stage, 1000, &["com.example.b"], &[]);
    let b = module("com.example.b", stage, 2000, &["com.example.a"], &[]);

    let cycle = cycle_error(&[a, b], stage).expect("soft-order cycle must be reported");
    assert_eq!(
        cycle,
        vec![String::from("com.example.a"), String::from("com.example.b")]
    );
}

/// AC-8: a soft-order declaration naming a module on another stage is ignored
/// (soft ordering is intra-stage only).
#[test]
fn after_other_stage_is_ignored() {
    let stage = "PrePass::SliceTransform";
    let a = module("com.example.a", stage, 1000, &["com.example.other"], &[]);
    let other = module(
        "com.example.other",
        "PrePass::SupportGeometry",
        2000,
        &[],
        &[],
    );

    let producers: Vec<&dyn Producer> = vec![&a as &dyn Producer, &other as &dyn Producer];
    let nodes = build_intra_stage_dag(stage.to_string(), &producers)
        .expect("intra-stage DAG construction should succeed");
    assert!(
        nodes.iter().all(|node| node.edges_to.is_empty()),
        "a cross-stage after target must not create an intra-stage edge"
    );

    let (plan, diagnostics) = plan_for(&[a, other.clone()]);
    assert_eq!(
        compiled_module_ids(&plan, stage),
        vec![String::from("com.example.a")],
        "the ignored declaration must not move the declaring module out of its stage"
    );
    assert_eq!(
        compiled_module_ids(&plan, "PrePass::SupportGeometry"),
        vec![String::from("com.example.other")],
        "the named module must stay on its own stage"
    );
    // exhaustive: LoadDiagnostic has no Default; the one Info row under test is fully pinned
    assert_eq!(
        diagnostics,
        vec![LoadDiagnostic {
            level: DiagnosticLevel::Info,
            path: PathBuf::from("fixtures/com.example.a.wasm"),
            field: Some(String::from("compatibility.after")),
            message: String::from(
                "module 'com.example.a' on stage 'PrePass::SliceTransform' ignores soft-ordering \
                 declaration 'compatibility.after' targeting 'com.example.other' on different \
                 stage 'PrePass::SupportGeometry' (soft ordering is intra-stage only)",
            ),
        }],
        "a cross-stage after declaration must be reported once at Info, naming both modules and \
         both stages, and nothing above Info"
    );
}

/// AC-8: the `before` mirror of a cross-stage declaration is ignored the same
/// way, tagged `compatibility.before` so an author can find the declaration.
#[test]
fn before_other_stage_is_ignored() {
    let stage = "PrePass::SliceTransform";
    let other_stage = "PrePass::SupportGeometry";
    let a = module("com.example.a", stage, 1000, &[], &["com.example.other"]);
    let other = module("com.example.other", other_stage, 2000, &[], &[]);

    let producers: Vec<&dyn Producer> = vec![&a as &dyn Producer, &other as &dyn Producer];
    let nodes = build_intra_stage_dag(stage.to_string(), &producers)
        .expect("intra-stage DAG construction should succeed");
    assert!(
        nodes.iter().all(|node| node.edges_to.is_empty()),
        "a cross-stage before target must not create an intra-stage edge"
    );

    let (_, diagnostics) = plan_for(&[other, a]);
    // exhaustive: LoadDiagnostic has no Default; the one Info row under test is fully pinned
    assert_eq!(
        diagnostics,
        vec![LoadDiagnostic {
            level: DiagnosticLevel::Info,
            path: PathBuf::from("fixtures/com.example.a.wasm"),
            field: Some(String::from("compatibility.before")),
            message: format!(
                "module 'com.example.a' on stage '{stage}' ignores soft-ordering declaration \
                 'compatibility.before' targeting 'com.example.other' on different stage \
                 '{other_stage}' (soft ordering is intra-stage only)"
            ),
        }],
        "a cross-stage before declaration must be reported once at Info, naming both modules and \
         both stages, and nothing above Info"
    );
}

/// AC-8(b): a soft-order declaration naming a module that is not loaded at all
/// stays silent — this is the negative control for the cross-stage `Info`
/// report, because the two stimuli differ only in whether the named module is
/// loaded.
#[test]
fn cross_stage_report_is_scoped_to_loaded_targets() {
    let stage = "PrePass::SliceTransform";
    let loaded_peer = module(
        "com.example.other",
        "PrePass::SupportGeometry",
        2000,
        &[],
        &[],
    );
    let declaring_after = module(
        "com.example.declaring",
        stage,
        1000,
        &["com.example.other"],
        &[],
    );
    let unloaded_target = module("com.example.unbound", stage, 1500, &["not.loaded"], &[]);

    // Same stage, both loaded: the DAG carries the edge, so nothing is reported.
    let same_stage = module(
        "com.example.ordered",
        stage,
        1200,
        &["com.example.unbound"],
        &[],
    );
    let (_, same_stage_diagnostics) = plan_for(&[unloaded_target.clone(), same_stage]);
    assert!(
        same_stage_diagnostics.is_empty(),
        "an intra-stage declaration adds an edge and must append no diagnostic, got \
         {same_stage_diagnostics:?}"
    );

    // Same declaration, target loaded on another stage: exactly one Info row,
    // nothing above Info.
    let (_, loaded_diagnostics) = plan_for(&[declaring_after, loaded_peer]);
    assert_eq!(
        loaded_diagnostics
            .iter()
            .map(|diagnostic| diagnostic.level)
            .collect::<Vec<_>>(),
        vec![DiagnosticLevel::Info],
        "the loaded cross-stage target must produce exactly one Info row and nothing above Info, \
         got {loaded_diagnostics:?}"
    );

    // Same declaration, target unloaded: silent.
    let (_, unloaded_diagnostics) = plan_for(&[unloaded_target]);
    assert!(
        unloaded_diagnostics.is_empty(),
        "a declaration naming a module that is not loaded must stay below every diagnostic \
         level, got {unloaded_diagnostics:?}"
    );
}
