//! Packet 60: multi-mutator PrePass stage ordering.
//!
//! Covers AC-7 (no self-cycle on `PrePass::SliceTransform` /
//! `PrePass::SlicePostProcess`, deterministic `(priority, module id)` order)
//! and AC-9 (the exemption is scoped to the two named PrePass stages and the
//! two PostPass filter stages).

#![allow(missing_docs)]

use std::path::PathBuf;

use slicer_ir::SemVer;
use slicer_scheduler::dag::{
    shared_path_policy, stage_allows_shared_path_chain, ModuleNode, SharedPathPolicy,
};
use slicer_scheduler::instrumentation::EdgeReason;
use slicer_scheduler::{
    build_intra_stage_dag, topological_sort, LoadedModule, LoadedModuleBuilder, Producer,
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

fn plain_module(id: &str, stage: &str, priority: u32) -> LoadedModule {
    LoadedModuleBuilder::new(
        id,
        semver(1, 0, 0),
        stage,
        PathBuf::from(format!("fixtures/{id}.wasm")),
    )
    .priority(priority)
    .min_host_version(semver(0, 1, 0))
    .min_ir_schema(semver(1, 0, 0))
    .max_ir_schema(semver(2, 0, 0))
    .layer_parallel_safe(true)
    .build()
}

fn sort_for(modules: &[LoadedModule], stage: &str) -> Result<Vec<String>, Vec<String>> {
    let producers: Vec<&dyn Producer> = modules.iter().map(|m| m as &dyn Producer).collect();
    let nodes = build_intra_stage_dag(stage.to_string(), &producers)
        .expect("intra-stage DAG construction should succeed");
    topological_sort(&nodes)
}

fn nodes_for(modules: &[LoadedModule], stage: &str) -> Vec<ModuleNode> {
    let producers: Vec<&dyn Producer> = modules.iter().map(|m| m as &dyn Producer).collect();
    build_intra_stage_dag(stage.to_string(), &producers)
        .expect("intra-stage DAG construction should succeed")
}

fn ir_write_read_edges(nodes: &[ModuleNode]) -> Vec<(String, String)> {
    let mut edges: Vec<(String, String)> = nodes
        .iter()
        .flat_map(|node| {
            node.edges_to
                .iter()
                .filter(|edge| {
                    edge.reasons
                        .iter()
                        .any(|reason| matches!(reason, EdgeReason::IrWriteRead { .. }))
                })
                .map(|edge| (node.module_id.clone(), edge.to.clone()))
        })
        .collect();
    edges.sort();
    edges
}

/// AC-7: two core-style modules that both read and write `SliceIR` on a
/// `SliceTransform` stage schedule without a cycle, in `(priority, module id)`
/// order, and identically across 1, 8 and 64 manifest load permutations.
#[test]
fn slice_mutator_self_cycle_exemption() {
    let stage = "PrePass::SliceTransform";
    let zeta = module("com.example.zeta", stage, 1000, &[], &[]);
    let alpha = module("com.example.alpha", stage, 2000, &[], &[]);

    // Lexical order (`alpha`, `zeta`) differs from `(priority, id)` order.
    for permutation_count in [1usize, 8, 64] {
        for permutation in 0..permutation_count {
            let modules = if permutation % 2 == 0 {
                vec![zeta.clone(), alpha.clone()]
            } else {
                vec![alpha.clone(), zeta.clone()]
            };
            let order = sort_for(&modules, stage).unwrap_or_else(|cycle| {
                panic!(
                    "mutual SliceIR read-modify-write on {stage} must not cycle; \
                     unsorted modules: {cycle:?} (permutation {permutation}/{permutation_count})"
                )
            });
            assert_eq!(
                order,
                vec![String::from("com.example.zeta"), String::from("com.example.alpha")],
                "expected (priority, id) order on {stage} (permutation {permutation}/{permutation_count})"
            );
        }
    }
}

/// AC-9: the exemption is stage-scoped. The same mutual pair on
/// `PrePass::SupportGeometry` still emits both `IrWriteRead` directions and
/// fails the topological sort.
#[test]
fn self_cycle_exemption_is_stage_scoped() {
    let stage = "PrePass::SupportGeometry";
    let a = module("com.example.a", stage, 1000, &[], &[]);
    let b = module("com.example.b", stage, 2000, &[], &[]);
    let modules = vec![a, b];

    let producers: Vec<&dyn Producer> = modules.iter().map(|m| m as &dyn Producer).collect();
    let nodes = build_intra_stage_dag(stage.to_string(), &producers)
        .expect("intra-stage DAG construction should succeed");
    let edge_reasons: Vec<&EdgeReason> = nodes
        .iter()
        .flat_map(|node| node.edges_to.iter())
        .flat_map(|edge| edge.reasons.iter())
        .collect();
    assert!(
        edge_reasons
            .iter()
            .filter(|reason| matches!(reason, EdgeReason::IrWriteRead { .. }))
            .count()
            >= 2,
        "SupportGeometry must keep both IrWriteRead directions, got {edge_reasons:?}"
    );
    assert!(
        topological_sort(&nodes).is_err(),
        "SupportGeometry mutual read-modify-write must still be a cycle"
    );
}

/// AC-8(d): priority only breaks ties between modules with no edge; equal
/// priorities fall back to module id.
#[test]
fn priority_tie_break() {
    let stage = "Layer::Perimeters";
    let high = plain_module("com.example.alpha", stage, 2000);
    let low = plain_module("com.example.zeta", stage, 1000);
    let order = sort_for(&[high, low], stage).expect("acyclic priority tie-break");
    assert_eq!(
        order,
        vec![
            String::from("com.example.zeta"),
            String::from("com.example.alpha")
        ],
        "lower priority must run first even when its id sorts later"
    );

    let equal_a = plain_module("com.example.a", stage, 1000);
    let equal_z = plain_module("com.example.z", stage, 1000);
    let order = sort_for(&[equal_z, equal_a], stage).expect("acyclic equal-priority tie-break");
    assert_eq!(
        order,
        vec![String::from("com.example.a"), String::from("com.example.z")],
        "equal priorities must fall back to module id"
    );
}

/// The shared-path gate names the chain stages (including
/// `Layer::SupportPostProcess`, where `support-linker` and
/// `support-surface-ironing` read-modify-write `SupportIR` with
/// `support-surface-ironing` explicitly requiring `support-linker`); every
/// other stage keeps the strict per-direction `IrWriteRead` rule (AC-9's
/// negative control at the predicate level).
#[test]
fn shared_path_gate_names_the_soft_ordered_stages() {
    for stage in [
        "PrePass::SliceTransform",
        "PrePass::SlicePostProcess",
        "Layer::SupportPostProcess",
        // Packet 63: `infill-linker` + `infill-gap-fill` read-modify-write
        // `InfillIR`, ordered by `infill-gap-fill`'s `compatibility.after`.
        "Layer::InfillPostProcess",
    ] {
        assert!(
            stage_allows_shared_path_chain(stage),
            "{stage} must allow the shared path chain"
        );
        assert_eq!(
            shared_path_policy(stage),
            SharedPathPolicy::SoftOrdered,
            "{stage} must suppress synthetic mutual edges"
        );
    }

    for stage in ["PostPass::GCodePostProcess", "PostPass::TextPostProcess"] {
        assert!(
            stage_allows_shared_path_chain(stage),
            "{stage} must allow the shared path chain"
        );
        assert_eq!(
            shared_path_policy(stage),
            SharedPathPolicy::CoreFirst,
            "{stage} must emit one core-first chain edge"
        );
    }

    for stage in [
        "PrePass::SupportGeometry",
        "PrePass::Slice",
        "Layer::Perimeters",
    ] {
        assert!(
            !stage_allows_shared_path_chain(stage),
            "{stage} must keep strict per-direction edges"
        );
        assert_eq!(shared_path_policy(stage), SharedPathPolicy::Strict);
    }
}

/// The PostPass chain order is unchanged by the shared-path refactor: exactly
/// one `IrWriteRead` edge, core modules first and then lexical by module id.
#[test]
fn postpass_chain_order_stays_core_first_then_lexical() {
    let stage = "PostPass::TextPostProcess";

    let core = module("com.core.late", stage, 500, &[], &[]);
    let community = module("com.example.early", stage, 1000, &[], &[]);
    assert_eq!(
        ir_write_read_edges(&nodes_for(&[core, community], stage)),
        vec![(
            String::from("com.core.late"),
            String::from("com.example.early")
        )],
        "a core module must run before a community module"
    );

    let zeta = module("com.example.zeta", stage, 1000, &[], &[]);
    let alpha = module("com.example.alpha", stage, 2000, &[], &[]);
    assert_eq!(
        ir_write_read_edges(&nodes_for(&[zeta, alpha], stage)),
        vec![(
            String::from("com.example.alpha"),
            String::from("com.example.zeta")
        )],
        "two community modules must chain lexically"
    );
}
