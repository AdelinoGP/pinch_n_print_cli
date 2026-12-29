#![allow(missing_docs)]

//! Gap-bridging tests for docs/01_system_architecture.md Â§"Module Access
//! Contract" (lines 268-276) combined with the authoritative Stage I/O
//! Contract table (lines 326-345).
//!
//! Docs state, normatively:
//!
//!   "All modules must declare complete IR access contracts in manifest
//!    `[ir-access].reads` / `[ir-access].writes`. ... Undeclared reads are
//!    forbidden. Host must deny access and return a fatal contract error.
//!    Undeclared writes are forbidden. Host must reject commit and return a
//!    fatal contract error."
//!
//! Yet every core module under `modules/core-modules/*` currently ships with
//! empty `[ir-access].reads` and `[ir-access].writes` lists â€” meaning every
//! runtime read or write those modules perform is, by the doc, an undeclared
//! access that the host should refuse.
//!
//! These tests lock down the authoritative stage-level expectations so that
//! once the manifests are corrected (and/or runtime enforcement is wired),
//! regressions are caught immediately. Until the manifests are fixed, these
//! tests fail and act as an executable specification of the deviation.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use slicer_ir::SemVer;
use slicer_scheduler::{load_module_from_paths, LoadedModule, LoadedModuleBuilder};

// â”€â”€ Stage â†’ required (reads, writes) contract from docs/01 â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
//
// Only the minimum-required sets are asserted; modules may declare
// additional scoped paths under the same root IR type. The test therefore
// checks "at least one declared path mentions each required IR root type",
// which is robust against refinement (e.g. `SliceIR.regions.polygons`
// counts as a `SliceIR` read).

fn required_contract_for_stage(
    stage: &str,
) -> Option<(&'static [&'static str], &'static [&'static str])> {
    match stage {
        // The host built-in `host:mesh_analysis` owns the
        // SurfaceClassificationIR write at this stage; a guest validator
        // (e.g. `com.core.print-validator`, packet 05) is an observation-only
        // module that may correctly declare `writes = []`.
        "PrePass::MeshAnalysis" => Some((&["MeshIR"], &[])),
        "PrePass::LayerPlanning" => {
            Some((&["MeshIR", "SurfaceClassificationIR"], &["LayerPlanIR"]))
        }
        "PrePass::SeamPlanning" => Some((
            &["MeshIR", "SurfaceClassificationIR", "LayerPlanIR"],
            &["SeamPlanIR"],
        )),
        "PrePass::PaintSegmentation" => Some((
            &["MeshIR", "SurfaceClassificationIR", "LayerPlanIR"],
            &["PaintRegionIR"],
        )),
        "Layer::Perimeters" => Some((&["SliceIR", "PaintRegionIR"], &["PerimeterIR"])),
        "Layer::PerimetersPostProcess" => Some((&["PerimeterIR"], &["PerimeterIR"])),
        "Layer::Infill" => Some((&["SliceIR"], &["InfillIR"])),
        "Layer::InfillPostProcess" => Some((&["InfillIR"], &["InfillIR"])),
        "Layer::Support" => Some((
            &["SliceIR", "SurfaceClassificationIR", "PaintRegionIR"],
            &["SupportIR"],
        )),
        "Layer::SupportPostProcess" => Some((&["SupportIR"], &["SupportIR"])),
        "Layer::PathOptimization" => Some((
            &["PerimeterIR", "InfillIR", "SupportIR"],
            &["LayerCollectionIR"],
        )),
        "PostPass::LayerFinalization" => Some((&["LayerCollectionIR"], &["LayerCollectionIR"])),
        _ => None,
    }
}

fn core_modules_root() -> PathBuf {
    let this_file = Path::new(env!("CARGO_MANIFEST_DIR"));
    this_file
        .join("..")
        .join("..")
        .join("modules")
        .join("core-modules")
        .canonicalize()
        .expect("modules/core-modules must exist")
}

fn discover_core_manifests() -> Vec<(String, LoadedModule)> {
    let root = core_modules_root();
    let mut out = Vec::new();
    for entry in std::fs::read_dir(&root).expect("read core-modules root") {
        let entry = entry.expect("dir entry");
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let stem = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap()
            .to_string();
        let manifest = path.join(format!("{stem}.toml"));
        let wasm = path.join(format!("{stem}.wasm"));
        if !manifest.exists() || !wasm.exists() {
            continue;
        }
        let loaded = load_module_from_paths(&manifest, &wasm)
            .unwrap_or_else(|e| panic!("failed to ingest {}: {:?}", manifest.display(), e));
        out.push((stem, loaded));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    assert!(
        !out.is_empty(),
        "expected at least one core module to be discovered under {}",
        root.display()
    );
    out
}

fn path_mentions_root(path: &str, root: &str) -> bool {
    // Accept exact root or any dot-prefixed refinement of it (e.g.
    // "SliceIR", "SliceIR.regions.polygons", or "SliceIR.regions.*").
    path == root || path.starts_with(&format!("{root}."))
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// Test 1 â€” every core module declares non-empty ir-access
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

#[test]
fn every_core_module_declares_non_empty_ir_access_per_docs_01() {
    let modules = discover_core_manifests();
    let mut offenders = Vec::new();

    for (stem, module) in &modules {
        // PostPass::TextPostProcess is explicitly documented as operating on
        // serialized text (docs/01 line 345), not on structured IR, and
        // therefore may legitimately declare empty ir-access.
        if module.stage() == "PostPass::TextPostProcess" {
            continue;
        }
        if module.ir_reads().is_empty() {
            offenders.push(format!(
                "{stem} (stage {}): empty ir-access.reads",
                module.stage()
            ));
        }
        // `PrePass::MeshAnalysis` is owned by the host built-in
        // `host:mesh_analysis`; a guest validator there commits nothing and
        // declares `writes = []` by contract (packet 05 `print-validator`).
        if module.ir_writes().is_empty() && module.stage() != "PrePass::MeshAnalysis" {
            offenders.push(format!(
                "{stem} (stage {}): empty ir-access.writes",
                module.stage()
            ));
        }
    }

    assert!(
        offenders.is_empty(),
        "docs/01_system_architecture.md Â§'Module Access Contract' requires every \
         module to declare complete IR access contracts. Offenders:\n  - {}",
        offenders.join("\n  - ")
    );
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// Test 2 â€” every core module's ir-access aligns with the Stage I/O Contract
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

#[test]
fn core_module_ir_access_covers_required_roots_from_stage_io_contract() {
    let modules = discover_core_manifests();
    let mut offenders: BTreeMap<String, Vec<String>> = BTreeMap::new();

    for (stem, module) in &modules {
        let Some((required_reads, required_writes)) = required_contract_for_stage(module.stage())
        else {
            // Unknown/unconstrained stage (e.g. TextPostProcess): skip.
            continue;
        };

        for root in required_reads {
            if !module
                .ir_reads()
                .iter()
                .any(|p| path_mentions_root(p, root))
            {
                offenders
                    .entry(stem.clone())
                    .or_default()
                    .push(format!("missing required read root '{}'", root));
            }
        }
        for root in required_writes {
            if !module
                .ir_writes()
                .iter()
                .any(|p| path_mentions_root(p, root))
            {
                offenders
                    .entry(stem.clone())
                    .or_default()
                    .push(format!("missing required write root '{}'", root));
            }
        }
    }

    assert!(
        offenders.is_empty(),
        "docs/01_system_architecture.md Â§'Stage I/O Contract' declares each \
         stage's minimum reads/writes. Core-module manifests must declare at \
         least those roots in `[ir-access]`. Offenders:\n{}",
        offenders
            .iter()
            .map(|(m, items)| format!("  {m}:\n    - {}", items.join("\n    - ")))
            .collect::<Vec<_>>()
            .join("\n")
    );
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// Test 3 â€” ir-access claims never leak across stage boundaries
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
//
// docs/01 Â§"Module Access Contract": "Modules may only read fields available
// from upstream stages in STAGE_ORDER." This test guards against future
// drift where a manifest author might accidentally add e.g. a `GCodeIR` read
// to a `Layer::Perimeters` module.

#[test]
fn core_module_reads_are_restricted_to_upstream_ir_root_set() {
    let modules = discover_core_manifests();
    let mut offenders = Vec::new();

    for (stem, module) in &modules {
        let allowed_upstream_roots: &[&str] = match module.stage() {
            "PrePass::MeshAnalysis" => &["MeshIR"],
            "PrePass::LayerPlanning" => &["MeshIR", "SurfaceClassificationIR"],
            "PrePass::SeamPlanning" => &["MeshIR", "SurfaceClassificationIR", "LayerPlanIR"],
            "PrePass::PaintSegmentation" => &["MeshIR", "SurfaceClassificationIR", "LayerPlanIR"],
            "Layer::Perimeters" => &[
                "SliceIR",
                "PaintRegionIR",
                "LayerPlanIR",
                "SurfaceClassificationIR",
                "RegionMapIR",
            ],
            "Layer::PerimetersPostProcess" => &["PerimeterIR", "RegionMapIR"],
            "Layer::Infill" => &["SliceIR", "PerimeterIR", "RegionMapIR"],
            // `PerimeterIR` is genuinely upstream here: the partitioned
            // per-role fill polygons an infill post-pass re-clips against
            // (`infill_areas`, `sparse_infill_area`, `top_solid_fill`,
            // `bottom_solid_fill`, `bridge_areas`) reach the module through
            // `PerimeterRegionView`. See the `Layer::InfillPostProcess` row of
            // the Stage I/O Contract table in docs/01_system_architecture.md.
            "Layer::InfillPostProcess" => &["InfillIR", "PerimeterIR", "RegionMapIR"],
            "Layer::Support" => &[
                "SliceIR",
                "SurfaceClassificationIR",
                "PaintRegionIR",
                "SupportPlanIR",
                "RegionMapIR",
            ],
            "Layer::SupportPostProcess" => &["SupportIR", "SupportPlanIR", "RegionMapIR"],
            "Layer::PathOptimization" => &["PerimeterIR", "InfillIR", "SupportIR", "RegionMapIR"],
            "PostPass::LayerFinalization" => &[
                "LayerCollectionIR",
                "LayerPlanIR",
                "SurfaceClassificationIR",
                "PaintRegionIR",
                "RegionMapIR",
            ],
            _ => continue,
        };

        for declared in module.ir_reads() {
            let ok = allowed_upstream_roots
                .iter()
                .any(|root| path_mentions_root(declared, root));
            if !ok {
                offenders.push(format!(
                    "{stem} (stage {}): read '{declared}' is not a declared upstream IR root {:?}",
                    module.stage(),
                    allowed_upstream_roots
                ));
            }
        }
    }

    assert!(
        offenders.is_empty(),
        "docs/01 Â§'Module Access Contract' forbids reads of non-upstream IR. Offenders:\n  - {}",
        offenders.join("\n  - ")
    );
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// Test 4 â€” seam-planner-default declares the PrePass::SeamPlanning contract
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

/// Verifies AC-4: the seam-planner-default module manifest declares the
/// correct prepass contract roots (reads: MeshIR, SurfaceClassificationIR,
/// LayerPlanIR; writes: SeamPlanIR) with no undeclared layer-stage writes.
#[test]
fn seam_planner_default_declares_prepass_contract_roots() {
    let modules = discover_core_manifests();

    let seam_planner = modules
        .iter()
        .find(|(stem, _)| stem.as_str() == "seam-planner-default");

    let Some((_, module)) = seam_planner else {
        panic!(
            "seam-planner-default not found under {}. \
             Is the module's .toml and .wasm present?",
            core_modules_root().display()
        )
    };

    assert_eq!(
        module.stage(),
        "PrePass::SeamPlanning",
        "seam-planner-default must declare stage = PrePass::SeamPlanning"
    );

    let required_reads = ["MeshIR", "SurfaceClassificationIR", "LayerPlanIR"];
    for root in &required_reads {
        assert!(
            module
                .ir_reads()
                .iter()
                .any(|p| path_mentions_root(p, root)),
            "seam-planner-default must declare read root '{}'",
            root
        );
    }

    assert!(
        module
            .ir_writes()
            .iter()
            .any(|p| path_mentions_root(p, "SeamPlanIR")),
        "seam-planner-default must declare write root 'SeamPlanIR'"
    );
}

// â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•
// Tests for TASK-124 / packet 24: narrow-write audit regression
// AC-5: seam-placer narrow manifest write PerimeterIR.resolved-seam validates
// AC-6: fallback when stage not instrumented â†’ coarse fallback without panic
// â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•

use slicer_scheduler::validation::{validate_startup_dag, DagValidationRequest, ModuleAccessAudit};

fn semver(major: u32, minor: u32, patch: u32) -> SemVer {
    SemVer {
        major,
        minor,
        patch,
    }
}

fn module_access_audit_base() -> ModuleAccessAudit {
    // Shared empty audit fixture; callers provide the observed access details.
    // exhaustive: this helper is the single construction point for the no-default base.
    ModuleAccessAudit {
        module_id: String::new(),
        runtime_reads: Vec::new(),
        runtime_writes: Vec::new(),
        batch_calls: Vec::new(),
        diagnostics: Vec::new(),
    }
}

fn dag_validation_request_base() -> DagValidationRequest {
    // Shared request fixture; callers provide modules and runtime audits.
    // exhaustive: this helper is the single construction point for the no-default base.
    DagValidationRequest {
        modules: Vec::new(),
        stage_dags: Vec::new(),
        host_ir_schema_version: semver(1, 0, 0),
        host_version: semver(0, 1, 0),
        claim_holders: Vec::new(),
        access_audits: Vec::new(),
    }
}

/// AC-5: seam-placer module with narrow manifest write "PerimeterIR.resolved-seam"
/// validates correctly when runtime audit contains only that narrow path.
///
/// The seam-placer module (seam-placer.toml) declares:
///   writes = ["PerimeterIR.resolved-seam", "PerimeterIR.regions.walls"]
/// During execution, it calls push_resolved_seam (records "PerimeterIR.resolved-seam")
/// and push_reordered_wall_loop (records "PerimeterIR.regions.walls").
/// validate_undeclared_access must accept both paths since they are declared.
#[test]
fn seam_placer_narrow_manifest_write_validates() {
    // Build a minimal DagValidationRequest with seam-placer and its audit
    let seam_placer = LoadedModuleBuilder::new(
        "com.core.seam-placer",
        semver(0, 1, 0),
        "Layer::PerimetersPostProcess",
        PathBuf::from("modules/core-modules/seam-placer/seam-placer.wasm"),
    )
    .ir_reads(vec!["PerimeterIR".into()])
    .ir_writes(vec![
        "PerimeterIR.resolved-seam".into(),
        "PerimeterIR.regions.walls".into(),
    ])
    .claims(vec!["seam-placer".into()])
    .min_host_version(semver(0, 1, 0))
    .min_ir_schema(semver(1, 0, 0))
    .max_ir_schema(semver(2, 0, 0))
    .layer_parallel_safe(true)
    .build();

    // Simulate runtime audit from seam-placer execution:
    // - push_resolved_seam â†’ records "PerimeterIR.resolved-seam"
    // - push_reordered_wall_loop â†’ records "PerimeterIR.regions.walls"
    let audit = ModuleAccessAudit {
        module_id: "com.core.seam-placer".into(),
        runtime_reads: vec!["PerimeterIR".into()],
        runtime_writes: vec![
            "PerimeterIR.resolved-seam".into(),
            "PerimeterIR.regions.walls".into(),
        ],
        ..module_access_audit_base()
    };

    let request = DagValidationRequest {
        modules: vec![seam_placer],
        access_audits: vec![audit],
        ..dag_validation_request_base()
    };

    let report = validate_startup_dag(&request);

    // Assert no undeclared-access errors for seam-placer
    let undeclared_errors: Vec<_> = report
        .errors
        .iter()
        .filter(|d| {
            matches!(
                d.detail,
                slicer_scheduler::SchedulerError::UndeclaredAccess { .. }
            )
        })
        .collect();

    assert!(
        undeclared_errors.is_empty(),
        "seam-placer narrow writes must not produce undeclared-access errors. Got: {:?}",
        undeclared_errors
    );
}

/// AC-6 variant: perimeter module writes coarse "PerimeterIR" path in runtime_writes
/// but manifest only declares narrow "PerimeterIR.resolved-seam".
/// validate_undeclared_access must flag this as an error (coarse path not declared).
#[test]
fn coarse_write_rejected_against_narrow_manifest() {
    let perimeter_module = LoadedModuleBuilder::new(
        "com.core.perimeter-gen",
        semver(0, 1, 0),
        "Layer::Perimeters",
        PathBuf::from("modules/core-modules/classic-perimeters/classic-perimeters.wasm"),
    )
    .ir_reads(vec!["SliceIR".into(), "PaintRegionIR".into()])
    // Only declares narrow path
    .ir_writes(vec!["PerimeterIR.resolved-seam".into()])
    .claims(vec!["perimeter-generator".into()])
    .min_host_version(semver(0, 1, 0))
    .min_ir_schema(semver(1, 0, 0))
    .max_ir_schema(semver(2, 0, 0))
    .layer_parallel_safe(true)
    .build();

    // Runtime audit contains coarse "PerimeterIR" (pre-fix fallback behavior)
    // This should be rejected since manifest only declares narrow "PerimeterIR.resolved-seam"
    let audit = ModuleAccessAudit {
        module_id: "com.core.perimeter-gen".into(),
        runtime_reads: vec!["SliceIR".into(), "PaintRegionIR".into()],
        runtime_writes: vec!["PerimeterIR".into()], // coarse - not declared
        ..module_access_audit_base()
    };

    let request = DagValidationRequest {
        modules: vec![perimeter_module],
        access_audits: vec![audit],
        ..dag_validation_request_base()
    };

    let report = validate_startup_dag(&request);

    // Assert there IS an undeclared-access error (coarse path not in manifest)
    let undeclared_errors: Vec<_> = report
        .errors
        .iter()
        .filter(|d| matches!(&d.detail, slicer_scheduler::SchedulerError::UndeclaredAccess { module, access, path }
            if module == "com.core.perimeter-gen" && *access == slicer_scheduler::AccessKind::Write && *path == "PerimeterIR"))
        .collect();

    assert!(
        !undeclared_errors.is_empty(),
        "coarse write 'PerimeterIR' not in narrow manifest must produce undeclared-access error. \
         Report errors: {:?}",
        report.errors
    );
}

/// Simulates perimeter module that only writes narrow "PerimeterIR.regions.walls"
/// (pre-fix instrumentation state). This should pass validation when declared.
#[test]
fn perimeter_narrow_write_audit() {
    let perimeter_module = LoadedModuleBuilder::new(
        "com.core.perimeter-gen",
        semver(0, 1, 0),
        "Layer::Perimeters",
        PathBuf::from("modules/core-modules/classic-perimeters/classic-perimeters.wasm"),
    )
    .ir_reads(vec!["SliceIR".into(), "PaintRegionIR".into()])
    .ir_writes(vec!["PerimeterIR.regions.walls".into()])
    .claims(vec!["perimeter-generator".into()])
    .min_host_version(semver(0, 1, 0))
    .min_ir_schema(semver(1, 0, 0))
    .max_ir_schema(semver(2, 0, 0))
    .layer_parallel_safe(true)
    .build();

    // Narrow runtime write matches manifest
    let audit = ModuleAccessAudit {
        module_id: "com.core.perimeter-gen".into(),
        runtime_reads: vec!["SliceIR".into()],
        runtime_writes: vec!["PerimeterIR.regions.walls".into()],
        ..module_access_audit_base()
    };

    let request = DagValidationRequest {
        modules: vec![perimeter_module],
        access_audits: vec![audit],
        ..dag_validation_request_base()
    };

    let report = validate_startup_dag(&request);

    let undeclared_errors: Vec<_> = report
        .errors
        .iter()
        .filter(|d| {
            matches!(
                d.detail,
                slicer_scheduler::SchedulerError::UndeclaredAccess { .. }
            )
        })
        .collect();

    assert!(
        undeclared_errors.is_empty(),
        "narrow write 'PerimeterIR.regions.walls' matching manifest must not error. Got: {:?}",
        undeclared_errors
    );
}

// ────────────────────────────────────────────────────────────────────────────
// Test 5 — reads match at root granularity, writes do not
// ────────────────────────────────────────────────────────────────────────────

/// Pins the deliberate asymmetry between read and write validation.
///
/// Runtime read labels are field-qualified and emitted by the host accessors in
/// `slicer-wasm-host`'s `host.rs`, not by the module body, and the generated
/// shim `__slicer_adapt_perimeter_regions` (`crates/slicer-macros/src/lib.rs`)
/// calls every accessor unconditionally when it materialises the SDK view. A
/// module that touches only `infill_areas()` therefore records the whole
/// `PerimeterIR.*` field set. Exact-string read matching is unsatisfiable by any
/// honest manifest under those labels, so a declared root authorises the root.
///
/// Writes are the opposite: a module names the fields it commits, narrowing is
/// achievable, and a narrow declaration must not authorise a coarse write.
#[test]
fn reads_match_at_root_granularity_writes_do_not() {
    let module = LoadedModuleBuilder::new(
        "com.test.granularity",
        semver(0, 1, 0),
        "Layer::PerimetersPostProcess",
        PathBuf::from("modules/core-modules/seam-placer/seam-placer.wasm"),
    )
    .ir_reads(vec!["PerimeterIR".into()])
    .ir_writes(vec!["PerimeterIR.resolved-seam".into()])
    .claims(vec!["seam-placer".into()])
    .min_host_version(semver(0, 1, 0))
    .min_ir_schema(semver(1, 0, 0))
    .max_ir_schema(semver(2, 0, 0))
    .layer_parallel_safe(true)
    .build();

    let audit = ModuleAccessAudit {
        module_id: "com.test.granularity".into(),
        // Field-qualified reads under a declared root: authorised.
        runtime_reads: vec![
            "PerimeterIR.infill-areas".into(),
            "PerimeterIR.wall-loops".into(),
            "PerimeterIR.config".into(),
        ],
        // A coarse write against a narrow declaration: NOT authorised.
        runtime_writes: vec!["PerimeterIR".into()],
        ..module_access_audit_base()
    };

    let report = validate_startup_dag(&DagValidationRequest {
        modules: vec![module],
        access_audits: vec![audit],
        ..dag_validation_request_base()
    });

    let undeclared: Vec<(&slicer_scheduler::AccessKind, &String)> = report
        .errors
        .iter()
        .filter_map(|d| match &d.detail {
            slicer_scheduler::SchedulerError::UndeclaredAccess { access, path, .. } => {
                Some((access, path))
            }
            _ => None,
        })
        .collect();

    assert_eq!(
        undeclared.len(),
        1,
        "expected exactly the coarse write to be flagged; got {undeclared:?}"
    );
    assert_eq!(*undeclared[0].0, slicer_scheduler::AccessKind::Write);
    assert_eq!(undeclared[0].1, "PerimeterIR");
}

/// A read whose IR root was never declared is still an error — root granularity
/// widens what a declaration covers, it does not disable the check.
#[test]
fn read_of_an_undeclared_root_is_still_flagged() {
    let module = LoadedModuleBuilder::new(
        "com.test.foreign-root",
        semver(0, 1, 0),
        "Layer::PerimetersPostProcess",
        PathBuf::from("modules/core-modules/seam-placer/seam-placer.wasm"),
    )
    .ir_reads(vec!["PerimeterIR".into()])
    .ir_writes(vec!["PerimeterIR.resolved-seam".into()])
    .claims(vec!["seam-placer".into()])
    .min_host_version(semver(0, 1, 0))
    .min_ir_schema(semver(1, 0, 0))
    .max_ir_schema(semver(2, 0, 0))
    .layer_parallel_safe(true)
    .build();

    let audit = ModuleAccessAudit {
        module_id: "com.test.foreign-root".into(),
        runtime_reads: vec!["GCodeIR.commands".into()],
        runtime_writes: Vec::new(),
        ..module_access_audit_base()
    };

    let report = validate_startup_dag(&DagValidationRequest {
        modules: vec![module],
        access_audits: vec![audit],
        ..dag_validation_request_base()
    });

    assert!(
        report.errors.iter().any(|d| matches!(
            &d.detail,
            slicer_scheduler::SchedulerError::UndeclaredAccess { access, path, .. }
                if *access == slicer_scheduler::AccessKind::Read && path == "GCodeIR.commands"
        )),
        "a read under an undeclared root must be flagged; report: {:?}",
        report.errors
    );
}

// ────────────────────────────────────────────────────────────────────────────────
// Packet 36 AC-N2: `com.core.pressure-equalizer` runs before
// `com.core.machine-gcode-emit` on `PostPass::GCodePostProcess` without a
// `CyclicDependency`.
//
// Both modules declare `reads = writes = ["GCodeIR"]`, so they are a mutual
// read-modify-write pair on a `CoreFirst` shared-path stage. `CoreFirst`'s
// lexical tie-break puts `machine-gcode-emit` first ("m" < "p"), which
// contradicts `pressure-equalizer`'s `compatibility.before`. The synthetic chain
// edge must therefore yield to the manifest soft order, or the two edges form a
// 2-cycle. The negative control below pins the lexical default.
// ────────────────────────────────────────────────────────────────────────────────

fn postpass_producer(id: &str, before: Vec<String>) -> LoadedModule {
    LoadedModuleBuilder::new(
        id,
        semver(1, 0, 0),
        "PostPass::GCodePostProcess",
        PathBuf::from(format!("modules/core-modules/{id}/placeholder.wasm")),
    )
    .ir_reads(vec!["GCodeIR".into()])
    .ir_writes(vec!["GCodeIR".into()])
    .before(before)
    .build()
}

#[test]
fn pressure_equalizer_runs_before_machine_gcode_emit_without_a_cycle() {
    use slicer_scheduler::{build_intra_stage_dag, topological_sort, Producer};

    let machine = postpass_producer("com.core.machine-gcode-emit", Vec::new());
    let equalizer = postpass_producer(
        "com.core.pressure-equalizer",
        vec!["com.core.machine-gcode-emit".to_string()],
    );
    let producers: Vec<&dyn Producer> = vec![&machine, &equalizer];
    let dag = build_intra_stage_dag("PostPass::GCodePostProcess".to_string(), &producers)
        .expect("intra-stage dag");
    let order = topological_sort(&dag).unwrap_or_else(|cycle| {
        panic!("the declared soft order must not create a cycle: {cycle:?}")
    });
    assert_eq!(
        order,
        vec![
            "com.core.pressure-equalizer".to_string(),
            "com.core.machine-gcode-emit".to_string(),
        ],
        "compatibility.before must win over the CoreFirst lexical tie-break"
    );

    // Negative control: with no declaration the lexical chain edge decides.
    let machine_only = postpass_producer("com.core.machine-gcode-emit", Vec::new());
    let equalizer_undeclared = postpass_producer("com.core.pressure-equalizer", Vec::new());
    let producers: Vec<&dyn Producer> = vec![&machine_only, &equalizer_undeclared];
    let dag = build_intra_stage_dag("PostPass::GCodePostProcess".to_string(), &producers)
        .expect("intra-stage dag");
    assert_eq!(
        topological_sort(&dag).expect("no cycle without a declaration"),
        vec![
            "com.core.machine-gcode-emit".to_string(),
            "com.core.pressure-equalizer".to_string(),
        ],
        "undeclared pairs fall back to the lexical CoreFirst order"
    );
}

#[test]
fn pressure_equalizer_manifest_declares_the_soft_order() {
    let manifest_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("modules")
        .join("core-modules")
        .join("pressure-equalizer")
        .join("pressure-equalizer.toml");
    let text = std::fs::read_to_string(&manifest_path)
        .unwrap_or_else(|e| panic!("read {}: {e}", manifest_path.display()));
    let manifest: toml::Value = text.parse().expect("pressure-equalizer.toml parses");
    let before: Vec<&str> = manifest["compatibility"]["before"]
        .as_array()
        .expect("compatibility.before array")
        .iter()
        .map(|value| value.as_str().expect("string entry"))
        .collect();
    assert_eq!(before, vec!["com.core.machine-gcode-emit"]);
    assert_eq!(
        manifest["stage"]["id"].as_str(),
        Some("PostPass::GCodePostProcess")
    );
}
