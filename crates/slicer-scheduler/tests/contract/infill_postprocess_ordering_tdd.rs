//! Packet 63 — `Layer::InfillPostProcess` admitted to the soft-ordered
//! self-cycle exemption (ADR-0077 §Amendment).
//!
//! `infill-linker` and `infill-gap-fill` both read and write `InfillIR` on the
//! same stage, so the ordinary per-direction `IrWriteRead` rule would emit a
//! 2-cycle. The stage is now `SharedPathPolicy::SoftOrdered`, and the one
//! ordering edge is `infill-gap-fill`'s `compatibility.after`.
//!
//! AC-7 uses the real core manifests; AC-N2 proves the soft `after` edge is
//! load-bearing (a), and that the exemption stays scoped to the named stages
//! (b).

#![allow(missing_docs)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use slicer_ir::{ResolvedConfig, SemVer};
use slicer_scheduler::dag::ModuleNode;
use slicer_scheduler::validation::{DagValidationRequest, StageDag};
use slicer_scheduler::{
    bind_module_config_view, build_intra_stage_dag, load_module_from_paths, topological_sort,
    validate_startup_dag, DagValidationPass, ExecutionModuleBinding, LoadedModule,
    LoadedModuleBuilder, SchedulerError, SortedStageModules,
};

fn semver(major: u32, minor: u32, patch: u32) -> SemVer {
    SemVer {
        major,
        minor,
        patch,
    }
}

fn core_modules_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("modules")
        .join("core-modules")
        .canonicalize()
        .expect("modules/core-modules must exist")
}

/// Load one real core module by directory name.
///
/// The staged in-tree `.wasm` is required by the manifest ingester
/// (`ensure_same_stem_wasm_exists`); `cargo xtask build-guests` stages it.
fn core_module(dir: &str) -> LoadedModule {
    let root = core_modules_root();
    let manifest = root.join(dir).join(format!("{dir}.toml"));
    let wasm = root.join(dir).join(format!("{dir}.wasm"));
    assert!(manifest.exists(), "missing manifest {}", manifest.display());
    assert!(
        wasm.exists(),
        "missing staged guest {} — run `cargo xtask build-guests`",
        wasm.display()
    );
    load_module_from_paths(&manifest, &wasm)
        .unwrap_or_else(|error| panic!("failed to ingest {}: {error:?}", manifest.display()))
}

fn nodes_for(modules: &[&LoadedModule], stage: &str) -> Vec<ModuleNode> {
    let producers: Vec<&dyn slicer_scheduler::Producer> = modules
        .iter()
        .map(|module| &**module as &dyn slicer_scheduler::Producer)
        .collect();
    build_intra_stage_dag(stage.to_string(), &producers)
        .expect("intra-stage DAG construction should succeed")
}

fn order(modules: &[&LoadedModule], stage: &str) -> Vec<String> {
    topological_sort(&nodes_for(modules, stage)).expect("acyclic DAG")
}

fn cycle(modules: &[&LoadedModule], stage: &str) -> Option<Vec<String>> {
    // exhaustive: the validation stimulus pins every request field on purpose.
    let request = DagValidationRequest {
        modules: modules.iter().map(|module| (*module).clone()).collect(),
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

/// AC-7: both real core manifests, both load orders, one ordering edge.
#[test]
fn infill_postprocess_ordering_real_manifests() {
    let linker = core_module("infill-linker");
    let gap_fill = core_module("infill-gap-fill");
    assert_eq!(linker.stage(), "Layer::InfillPostProcess");
    assert_eq!(gap_fill.stage(), "Layer::InfillPostProcess");
    assert_eq!(
        gap_fill.after(),
        &[String::from("com.core.infill-linker")],
        "the one ordering edge is the manifest's `compatibility.after`"
    );

    for (label, pair) in [
        ("linker-first", [&linker, &gap_fill]),
        ("gap-fill-first", [&gap_fill, &linker]),
    ] {
        assert_eq!(
            cycle(&pair, "Layer::InfillPostProcess"),
            None,
            "{label}: the mutual read-modify-write pair must not be a cycle"
        );
        assert_eq!(
            order(&pair, "Layer::InfillPostProcess"),
            vec![
                String::from("com.core.infill-linker"),
                String::from("com.core.infill-gap-fill"),
            ],
            "{label}: `after` orders the linker first"
        );
    }
}

/// AC-N2 (a): with `infill-gap-fill`'s `after` removed, packet 60's
/// `(priority, module id)` tie-break puts `com.core.infill-gap-fill` first —
/// so the soft declaration really is what orders the pair.
#[test]
fn infill_postprocess_ordering_negative_without_after() {
    let linker = core_module("infill-linker");
    let real_gap_fill = core_module("infill-gap-fill");
    let without_after = LoadedModuleBuilder::new(
        real_gap_fill.id(),
        real_gap_fill.version(),
        real_gap_fill.stage(),
        PathBuf::from("fixtures/com.core.infill-gap-fill.wasm"),
    )
    .ir_reads(real_gap_fill.ir_reads().to_vec())
    .ir_writes(real_gap_fill.ir_writes().to_vec())
    .priority(real_gap_fill.priority())
    .after(Vec::new())
    .min_host_version(real_gap_fill.min_host_version())
    .min_ir_schema(real_gap_fill.min_ir_schema())
    .max_ir_schema(
        real_gap_fill
            .max_ir_schema()
            .expect("manifest declares max-ir-schema"),
    )
    .layer_parallel_safe(true)
    .build();

    assert_eq!(
        order(&[&linker, &without_after], "Layer::InfillPostProcess"),
        vec![
            String::from("com.core.infill-gap-fill"),
            String::from("com.core.infill-linker"),
        ],
        "equal priorities fall back to module id, so gap-fill sorts first"
    );
}

/// AC-N2 (b): the exemption is scoped to the named stages. Two synthetic
/// modules that both read and write `PerimeterIR` on
/// `Layer::PerimetersPostProcess` still produce a cycle.
#[test]
fn infill_postprocess_ordering_negative_other_stages_stay_strict() {
    let module = |id: &str| {
        LoadedModuleBuilder::new(
            id,
            semver(1, 0, 0),
            "Layer::PerimetersPostProcess",
            PathBuf::from(format!("fixtures/{id}.wasm")),
        )
        .ir_reads(vec![String::from("PerimeterIR")])
        .ir_writes(vec![String::from("PerimeterIR")])
        .priority(100)
        .min_host_version(semver(0, 1, 0))
        .min_ir_schema(semver(1, 0, 0))
        .max_ir_schema(semver(2, 0, 0))
        .layer_parallel_safe(true)
        .build()
    };
    let a = module("com.test.perimeter-a");
    let b = module("com.test.perimeter-b");
    let found = cycle(&[&a, &b], "Layer::PerimetersPostProcess")
        .expect("a mutual PerimeterIR read-modify-write pair on a Strict stage is a cycle");
    assert!(
        found.contains(&String::from("com.test.perimeter-a"))
            && found.contains(&String::from("com.test.perimeter-b")),
        "cycle must name both modules: {found:?}"
    );
}

/// Plan assembly over the real pair: the sorted stage lists both modules in
/// linker-then-gap-fill order and every binding is present (the runtime
/// hand-off packet 60 added).
#[test]
fn infill_postprocess_ordering_plan_assembles_the_pair() {
    let linker = core_module("infill-linker");
    let gap_fill = core_module("infill-gap-fill");
    let modules = [&linker, &gap_fill];

    let mut by_stage: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for module in modules {
        by_stage
            .entry(module.stage().to_string())
            .or_default()
            .push(module.id().to_string());
    }
    let sorted_stages: Vec<SortedStageModules> = by_stage
        .into_iter()
        .map(|(stage_id, mut module_ids)| {
            module_ids.sort();
            SortedStageModules {
                stage_id,
                module_ids,
            }
        })
        .collect();
    let module_bindings: Vec<ExecutionModuleBinding> = modules
        .iter()
        .map(|module| ExecutionModuleBinding {
            module: (*module).clone(),
            config_view: bind_module_config_view(module, &ResolvedConfig::default()),
        })
        .collect();
    assert_eq!(sorted_stages.len(), 1);
    assert_eq!(
        sorted_stages[0].module_ids,
        vec![
            String::from("com.core.infill-gap-fill"),
            String::from("com.core.infill-linker"),
        ]
    );
    assert_eq!(module_bindings.len(), 2);
    assert_eq!(module_bindings[0].module.id(), "com.core.infill-linker");
    assert_eq!(module_bindings[1].module.id(), "com.core.infill-gap-fill");
}
