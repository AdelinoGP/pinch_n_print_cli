#![allow(missing_docs)]

use std::path::PathBuf;

use slicer_ir::{SemVer, CURRENT_SLICE_IR_SCHEMA_VERSION};
use slicer_runtime::{
    build_intra_stage_dag, validate_startup_dag, AccessKind, ClaimHolder, ConflictScope,
    DagValidationPass, DagValidationRequest, ModuleAccessAudit, Producer, SchedulerError, StageDag,
};

// test-quality: documented pass-count pin — the 14 DagValidationPass variants (crates/slicer-scheduler/src/validation.rs) must map 1..=14 with no gap or duplicate; a doc-comment-only renumber is not detected
#[test]
fn report_contract_exposes_all_fourteen_documented_validation_passes() {
    // Maps each variant to the "Pass N" number written in its doc comment
    // (`crates/slicer-scheduler/src/validation.rs`). What this actually
    // protects: a new variant is a compile error at the wildcard-free `match`,
    // and a duplicated or skipped number in this mapping fails the `1..=14`
    // assertion. The doc comments remain the source of the numbering and are
    // not read here, so a doc-only renumber is not detected — the waiver above
    // records that limit rather than claiming more.
    fn pass_number(pass: DagValidationPass) -> u32 {
        match pass {
            DagValidationPass::StageIdValidation => 1,
            DagValidationPass::GlobalClaimConflicts => 2,
            DagValidationPass::PerRegionClaimConflicts => 3,
            DagValidationPass::IncompatibilityDeclarations => 4,
            DagValidationPass::MissingDependencies => 5,
            DagValidationPass::IrVersionCompatibility => 6,
            DagValidationPass::CycleDetection => 7,
            DagValidationPass::WriteConflicts => 8,
            DagValidationPass::UnfulfilledReads => 9,
            DagValidationPass::DeadWrites => 10,
            DagValidationPass::UndeclaredAccess => 11,
            DagValidationPass::CrossStageDependencyLegality => 12,
            DagValidationPass::TransitiveDependencyLegality => 13,
            DagValidationPass::HostVersionCompatibility => 14,
        }
    }

    let numbers: Vec<u32> = [
        DagValidationPass::StageIdValidation,
        DagValidationPass::GlobalClaimConflicts,
        DagValidationPass::PerRegionClaimConflicts,
        DagValidationPass::IncompatibilityDeclarations,
        DagValidationPass::MissingDependencies,
        DagValidationPass::IrVersionCompatibility,
        DagValidationPass::CycleDetection,
        DagValidationPass::WriteConflicts,
        DagValidationPass::UnfulfilledReads,
        DagValidationPass::DeadWrites,
        DagValidationPass::UndeclaredAccess,
        DagValidationPass::CrossStageDependencyLegality,
        DagValidationPass::TransitiveDependencyLegality,
        DagValidationPass::HostVersionCompatibility,
    ]
    .iter()
    .map(|pass| pass_number(*pass))
    .collect();

    assert_eq!(numbers, (1..=14).collect::<Vec<u32>>());
}

#[test]
fn validates_claim_conflicts_for_global_and_per_region_resolution_contracts() {
    let stage = "Layer::Infill";
    let alpha = loaded_module("com.example.alpha", stage).with_claims(&["infill-generator"]);
    let beta = loaded_module("com.example.beta", stage).with_claims(&["infill-generator"]);
    let alpha_module = alpha.clone().build();
    let beta_module = beta.clone().build();
    // exhaustive: test fixture intentionally specifies the  boundary
    let request = DagValidationRequest {
        modules: vec![alpha_module, beta_module],
        stage_dags: vec![stage_dag(stage, &[alpha.clone(), beta.clone()])],
        host_ir_schema_version: semver(1, 0, 0),
        host_version: semver(0, 1, 0),
        claim_holders: vec![
            ClaimHolder {
                claim: String::from("infill-generator"),
                module_id: alpha.id.clone(),
                scope: ConflictScope::Global,
            },
            ClaimHolder {
                claim: String::from("infill-generator"),
                module_id: beta.id.clone(),
                scope: ConflictScope::Global,
            },
            ClaimHolder {
                claim: String::from("infill-generator"),
                module_id: alpha.id.clone(),
                scope: ConflictScope::Region {
                    object_id: String::from("cube"),
                    region_id: String::from("internal"),
                    global_layer_index: Some(0),
                },
            },
            ClaimHolder {
                claim: String::from("infill-generator"),
                module_id: beta.id.clone(),
                scope: ConflictScope::Region {
                    object_id: String::from("cube"),
                    region_id: String::from("internal"),
                    global_layer_index: Some(0),
                },
            },
        ],
        access_audits: Vec::new(),
    };

    let report = validate_startup_dag(&request);

    assert!(report.errors.iter().any(|diagnostic| {
        diagnostic.pass == DagValidationPass::GlobalClaimConflicts
            && matches!(
                diagnostic.detail,
                SchedulerError::ClaimConflict {
                    scope: ConflictScope::Global,
                    ..
                }
            )
    }));
    assert!(report.errors.iter().any(|diagnostic| {
        diagnostic.pass == DagValidationPass::PerRegionClaimConflicts
            && matches!(
                diagnostic.detail,
                SchedulerError::ClaimConflict {
                    scope: ConflictScope::Region { .. },
                    ..
                }
            )
    }));
}

#[test]
fn validates_incompatibilities_missing_dependencies_and_ir_version_compatibility() {
    let stage = "Layer::Support";
    let alpha = loaded_module("com.example.alpha", stage)
        .with_incompatible_with(&["com.example.beta"])
        .with_requires_modules(&["com.example.missing"]);
    let beta = loaded_module("com.example.beta", stage);
    let gamma =
        loaded_module("com.example.gamma", stage).with_ir_range(semver(9, 0, 0), semver(10, 0, 0));
    // exhaustive: test fixture intentionally specifies the  boundary
    let request = DagValidationRequest {
        modules: vec![
            alpha.clone().build(),
            beta.clone().build(),
            gamma.clone().build(),
        ],
        stage_dags: vec![stage_dag(stage, &[alpha, beta, gamma])],
        host_ir_schema_version: semver(1, 0, 0),
        host_version: semver(0, 1, 0),
        claim_holders: Vec::new(),
        access_audits: Vec::new(),
    };

    let report = validate_startup_dag(&request);

    assert!(report.errors.iter().any(|diagnostic| {
        diagnostic.pass == DagValidationPass::IncompatibilityDeclarations
            && matches!(
                diagnostic.detail,
                SchedulerError::IncompatibleModules { .. }
            )
    }));
    assert!(report.errors.iter().any(|diagnostic| {
        diagnostic.pass == DagValidationPass::MissingDependencies
            && matches!(diagnostic.detail, SchedulerError::MissingDependency { .. })
    }));
    assert!(report.errors.iter().any(|diagnostic| {
        diagnostic.pass == DagValidationPass::IrVersionCompatibility
            && matches!(
                diagnostic.detail,
                SchedulerError::IrVersionIncompatible { .. }
            )
    }));
}

#[test]
fn module_requiring_newer_host_than_running_produces_host_version_incompatible_error() {
    let stage = "Layer::Support";
    let module = slicer_runtime::manifest::LoadedModuleBuilder::new(
        "com.example.future",
        semver(1, 0, 0),
        stage,
        String::new(),
        PathBuf::from("fixtures/com.example.future.wasm"),
    )
    .ir_writes(vec![String::from("SharedIR.placeholder")])
    .min_host_version(semver(99, 0, 0))
    .min_ir_schema(semver(1, 0, 0))
    .max_ir_schema(semver(2, 0, 0))
    .layer_parallel_safe(true)
    .build();
    let producers: Vec<&dyn Producer> = vec![&module];
    let nodes = build_intra_stage_dag(stage.to_string(), &producers).expect("dag should build");
    // exhaustive: test fixture intentionally specifies the  boundary
    let request = DagValidationRequest {
        modules: vec![module],
        stage_dags: vec![StageDag {
            stage: stage.to_string(),
            nodes,
        }],
        host_ir_schema_version: semver(1, 0, 0),
        host_version: semver(0, 1, 0),
        claim_holders: Vec::new(),
        access_audits: Vec::new(),
    };

    let report = validate_startup_dag(&request);

    assert!(report.errors.iter().any(|diagnostic| {
        diagnostic.pass == DagValidationPass::HostVersionCompatibility
            && matches!(
                diagnostic.detail,
                SchedulerError::HostVersionIncompatible { .. }
            )
    }));
}

#[test]
fn module_compatible_with_running_host_produces_no_host_version_error() {
    let stage = "Layer::Support";
    let alpha = loaded_module("com.example.alpha", stage);
    // exhaustive: test fixture intentionally specifies the  boundary
    let request = DagValidationRequest {
        modules: vec![alpha.clone().build()],
        stage_dags: vec![stage_dag(stage, &[alpha])],
        host_ir_schema_version: semver(1, 0, 0),
        host_version: semver(0, 1, 0),
        claim_holders: Vec::new(),
        access_audits: Vec::new(),
    };

    let report = validate_startup_dag(&request);

    assert!(!report
        .errors
        .iter()
        .any(|diagnostic| { diagnostic.pass == DagValidationPass::HostVersionCompatibility }));
}

#[test]
fn validates_cycles_write_conflicts_unfulfilled_reads_and_dead_write_warnings() {
    let stage = "Layer::PerimetersPostProcess";
    let alpha = loaded_module("com.example.alpha", stage)
        .with_reads(&["PerimeterIR.regions.walls.beta"])
        .with_writes(&["PerimeterIR.regions.walls.shared"])
        .with_requires_modules(&["com.example.beta"]);
    let beta = loaded_module("com.example.beta", stage)
        .with_reads(&["PerimeterIR.regions.walls.alpha"])
        .with_writes(&["PerimeterIR.regions.walls.shared"])
        .with_requires_modules(&["com.example.alpha"]);
    let orphan_reader = loaded_module("com.example.orphan-reader", stage)
        .with_reads(&["PerimeterIR.regions.walls.never_written"])
        .with_writes(&[]);
    let dead_writer = loaded_module("com.example.dead-writer", stage)
        .with_reads(&[])
        .with_writes(&["PerimeterIR.regions.walls.unused"]);
    // exhaustive: test fixture intentionally specifies the  boundary
    let request = DagValidationRequest {
        modules: vec![
            alpha.clone().build(),
            beta.clone().build(),
            orphan_reader.clone().build(),
            dead_writer.clone().build(),
        ],
        stage_dags: vec![stage_dag(stage, &[alpha, beta, orphan_reader, dead_writer])],
        host_ir_schema_version: semver(1, 0, 0),
        host_version: semver(0, 1, 0),
        claim_holders: Vec::new(),
        access_audits: Vec::new(),
    };

    let report = validate_startup_dag(&request);

    assert!(report.errors.iter().any(|diagnostic| {
        diagnostic.pass == DagValidationPass::CycleDetection
            && matches!(diagnostic.detail, SchedulerError::CyclicDependency { .. })
    }));
    assert!(report.errors.iter().any(|diagnostic| {
        diagnostic.pass == DagValidationPass::WriteConflicts
            && matches!(diagnostic.detail, SchedulerError::WriteConflict { .. })
    }));
    assert!(report.errors.iter().any(|diagnostic| {
        diagnostic.pass == DagValidationPass::UnfulfilledReads
            && matches!(diagnostic.detail, SchedulerError::UnfulfilledRead { .. })
    }));
    assert!(report.warnings.iter().any(|diagnostic| {
        diagnostic.pass == DagValidationPass::DeadWrites
            && matches!(diagnostic.detail, SchedulerError::DeadWrite { .. })
    }));
}

#[test]
fn write_conflict_orderable_is_false_when_neither_module_reads_conflicting_field() {
    // Two modules write the same field but neither reads it.
    // Ordering cannot resolve this â€” neither can be ordered to transform the other.
    let stage = "Layer::PerimetersPostProcess";
    let alpha = loaded_module("com.example.alpha", stage)
        .with_writes(&["PerimeterIR.regions.walls.shared"]);
    let beta =
        loaded_module("com.example.beta", stage).with_writes(&["PerimeterIR.regions.walls.shared"]);
    // exhaustive: test fixture intentionally specifies the  boundary
    let request = DagValidationRequest {
        modules: vec![alpha.clone().build(), beta.clone().build()],
        stage_dags: vec![stage_dag(stage, &[alpha, beta])],
        host_ir_schema_version: semver(1, 0, 0),
        host_version: semver(0, 1, 0),
        claim_holders: Vec::new(),
        access_audits: Vec::new(),
    };

    let report = validate_startup_dag(&request);

    assert!(report.errors.iter().any(|diagnostic| {
        match &diagnostic.detail {
            SchedulerError::WriteConflict {
                field,
                module_a,
                module_b,
                stage: s,
                orderable,
            } => {
                field.as_str() == "PerimeterIR.regions.walls.shared"
                    && (*module_a == "com.example.alpha" || *module_b == "com.example.alpha")
                    && (*module_a == "com.example.beta" || *module_b == "com.example.beta")
                    && s == stage
                    && !*orderable
            }
            _ => false,
        }
    }));
}

#[test]
fn write_conflict_orderable_is_true_when_read_establishes_dag_edge() {
    // Module A writes field F; Module B reads F AND writes F.
    // B requires A's output (A -> B reachability), so ordering can resolve the conflict.
    let stage = "Layer::PerimetersPostProcess";
    let alpha = loaded_module("com.example.alpha", stage)
        .with_reads(&[])
        .with_writes(&["PerimeterIR.regions.walls.shared"]);
    let beta = loaded_module("com.example.beta", stage)
        .with_reads(&["PerimeterIR.regions.walls.shared"])
        .with_writes(&["PerimeterIR.regions.walls.shared"])
        .with_requires_modules(&["com.example.alpha"]);
    // exhaustive: test fixture intentionally specifies the  boundary
    let request = DagValidationRequest {
        modules: vec![alpha.clone().build(), beta.clone().build()],
        stage_dags: vec![stage_dag(stage, &[alpha, beta])],
        host_ir_schema_version: semver(1, 0, 0),
        host_version: semver(0, 1, 0),
        claim_holders: Vec::new(),
        access_audits: Vec::new(),
    };

    let report = validate_startup_dag(&request);

    // No WriteConflict error should be raised because the conflict is orderable
    assert!(!report.errors.iter().any(|diagnostic| {
        matches!(&diagnostic.detail, SchedulerError::WriteConflict { orderable, .. } if *orderable)
    }), "expected no orderable WriteConflict; orderable conflicts are not errors");
}

// ---------- Test: passes 11/12 over a declared access audit ----------
/// Pins the `UndeclaredAccess` (pass 11) and `CrossStageDependencyLegality`
/// (pass 12) rules of `validate_startup_dag` on a `ModuleAccessAudit` supplied
/// as *input* to validation.
///
/// The audit below is a literal fixture, not dispatch evidence: it models what
/// a real `Layer::SlicePostProcess` dispatch of `earlier` would have recorded
/// through its WIT view calls. The test therefore claims exactly what it
/// checks: given these recorded accesses against these declared
/// `ir_reads`/`ir_writes`, validation must flag the undeclared ones. It makes
/// no claim that this host collected them.
#[test]
fn validates_undeclared_runtime_access_and_cross_stage_dependency_rules() {
    let earlier = loaded_module("com.example.earlier", "Layer::SlicePostProcess")
        .with_reads(&["MeshIR", "SliceIR.regions.polygons"])
        .with_writes(&["SliceIR"])
        .with_requires_modules(&["com.example.later"]);
    // `later` writes SurfaceClassificationIR - this creates the cross-stage
    // dependency that `earlier` (PrePass) depends on `later` (Layer), which
    // violates the topological order requirement.
    let later = loaded_module("com.example.later", "Layer::Support")
        .with_writes(&["SurfaceClassificationIR"]);

    // Input to `validate_startup_dag`, not evidence collected by it: the
    // runtime reads/writes a real `Layer::SlicePostProcess` dispatch of
    // `earlier` would have recorded.
    //
    // - reads: `MeshIR` and `SliceIR.regions.polygons` (both declared), plus
    //   `PaintRegionIR.regions.undeclared` (undeclared read -> must fire an
    //   error). The foreign root is deliberate: reads match at root
    //   granularity (`read_is_declared`,
    //   `crates/slicer-scheduler/src/validation.rs`) because the generated
    //   view shim over-reports field-qualified read labels, so a `SliceIR.*`
    //   path would be authorised here by the declared
    //   `SliceIR.regions.polygons` and fire nothing.
    // - writes: `SliceIR` (declared), plus `SliceIR.regions.undeclared_write`
    //   (undeclared write -> must fire an error; only the bare `SliceIR` root
    //   is declared).
    // exhaustive: test fixture intentionally specifies the full audit literal
    let earlier_audit = ModuleAccessAudit {
        module_id: earlier.id.clone(),
        runtime_reads: vec![
            String::from("MeshIR"),
            String::from("SliceIR.regions.polygons"),
            String::from("PaintRegionIR.regions.undeclared"),
        ],
        runtime_writes: vec![
            String::from("SliceIR"),
            String::from("SliceIR.regions.undeclared_write"),
        ],
        batch_calls: Vec::new(),
        diagnostics: Vec::new(),
    };
    // exhaustive: test fixture intentionally specifies the  boundary
    let request = DagValidationRequest {
        modules: vec![earlier.clone().build(), later.clone().build()],
        stage_dags: vec![
            stage_dag("Layer::SlicePostProcess", &[earlier.clone()]),
            stage_dag("Layer::Support", &[later]),
        ],
        host_ir_schema_version: semver(1, 0, 0),
        host_version: semver(0, 1, 0),
        claim_holders: Vec::new(),
        access_audits: vec![earlier_audit],
    };

    let report = validate_startup_dag(&request);

    // Pass 11 over the declared audit:
    // `earlier` reports reading `PaintRegionIR.regions.undeclared` at runtime but
    // declares no `PaintRegionIR` read in its `ir_reads` -> must fire
    // `UndeclaredAccess` for Read.
    assert!(
        report.errors.iter().any(|diagnostic| {
            diagnostic.pass == DagValidationPass::UndeclaredAccess
                && matches!(
                    diagnostic.detail,
                    SchedulerError::UndeclaredAccess {
                        access: AccessKind::Read,
                        path: ref p,
                        ..
                    } if p == "PaintRegionIR.regions.undeclared"
                )
        }),
        "undeclared read PaintRegionIR.regions.undeclared must produce UndeclaredAccess error"
    );
    // Also verify undeclared-write fires for the write-only path that wasn't declared.
    assert!(
        report.errors.iter().any(|diagnostic| {
            diagnostic.pass == DagValidationPass::UndeclaredAccess
                && matches!(
                    diagnostic.detail,
                    SchedulerError::UndeclaredAccess {
                        access: AccessKind::Write,
                        path: ref p,
                        ..
                    } if p == "SliceIR.regions.undeclared_write"
                )
        }),
        "undeclared write SliceIR.regions.undeclared_write must produce UndeclaredAccess error"
    );
    assert!(report.errors.iter().any(|diagnostic| {
        diagnostic.pass == DagValidationPass::CrossStageDependencyLegality
            && matches!(
                diagnostic.detail,
                SchedulerError::CrossStageDependency { .. }
            )
    }));
}

#[test]
fn validates_transitive_dependencies_that_reach_later_stages() {
    let alpha = loaded_module("com.example.alpha", "Layer::SlicePostProcess")
        .with_requires_modules(&["com.example.beta"]);
    let beta = loaded_module("com.example.beta", "PrePass::LayerPlanning")
        .with_requires_modules(&["com.example.gamma"]);
    let gamma = loaded_module("com.example.gamma", "Layer::Support");
    // exhaustive: test fixture intentionally specifies the  boundary
    let request = DagValidationRequest {
        modules: vec![
            alpha.clone().build(),
            beta.clone().build(),
            gamma.clone().build(),
        ],
        stage_dags: vec![
            stage_dag("Layer::SlicePostProcess", &[alpha]),
            stage_dag("PrePass::LayerPlanning", &[beta]),
            stage_dag("Layer::Support", &[gamma]),
        ],
        host_ir_schema_version: semver(1, 0, 0),
        host_version: semver(0, 1, 0),
        claim_holders: Vec::new(),
        access_audits: Vec::new(),
    };

    let report = validate_startup_dag(&request);

    assert!(report.errors.iter().any(|diagnostic| {
        diagnostic.pass == DagValidationPass::TransitiveDependencyLegality
            && matches!(
                diagnostic.detail,
                SchedulerError::TransitiveStageDependency { .. }
            )
    }));
}

fn stage_dag(stage: &str, modules: &[LoadedModuleBuilder]) -> StageDag {
    let loaded: Vec<_> = modules
        .iter()
        .cloned()
        .map(LoadedModuleBuilder::build)
        .collect();
    let producers: Vec<&dyn Producer> = loaded.iter().map(|m| m as &dyn Producer).collect();
    StageDag {
        stage: String::from(stage),
        nodes: build_intra_stage_dag(String::from(stage), &producers)
            .expect("fixture DAG should build"),
    }
}

#[derive(Clone)]
struct LoadedModuleBuilder {
    id: String,
    stage: String,
    ir_reads: Vec<String>,
    ir_writes: Vec<String>,
    claims: Vec<String>,
    incompatible_with: Vec<String>,
    requires_modules: Vec<String>,
    min_ir_schema: SemVer,
    max_ir_schema: SemVer,
}

impl LoadedModuleBuilder {
    fn with_reads(mut self, values: &[&str]) -> Self {
        self.ir_reads = strings(values);
        self
    }

    fn with_writes(mut self, values: &[&str]) -> Self {
        self.ir_writes = strings(values);
        self
    }

    fn with_claims(mut self, values: &[&str]) -> Self {
        self.claims = strings(values);
        self
    }

    fn with_incompatible_with(mut self, values: &[&str]) -> Self {
        self.incompatible_with = strings(values);
        self
    }

    fn with_requires_modules(mut self, values: &[&str]) -> Self {
        self.requires_modules = strings(values);
        self
    }

    fn with_ir_range(mut self, min: SemVer, max: SemVer) -> Self {
        self.min_ir_schema = min;
        self.max_ir_schema = max;
        self
    }

    fn build(self) -> slicer_runtime::LoadedModule {
        let id = self.id;
        slicer_runtime::manifest::LoadedModuleBuilder::new(
            id.clone(),
            semver(1, 0, 0),
            self.stage,
            String::new(),
            PathBuf::from(format!("fixtures/{id}.wasm")),
        )
        .ir_reads(self.ir_reads)
        .ir_writes(self.ir_writes)
        .claims(self.claims)
        .incompatible_with(self.incompatible_with)
        .requires_modules(self.requires_modules)
        .min_host_version(semver(0, 1, 0))
        .min_ir_schema(self.min_ir_schema)
        .max_ir_schema(self.max_ir_schema)
        .layer_parallel_safe(true)
        .build()
    }
}

fn loaded_module(id: &str, stage: &str) -> LoadedModuleBuilder {
    // exhaustive: test fixture intentionally specifies the  boundary
    LoadedModuleBuilder {
        id: String::from(id),
        stage: String::from(stage),
        ir_reads: Vec::new(),
        ir_writes: vec![String::from("SharedIR.placeholder")],
        claims: Vec::new(),
        incompatible_with: Vec::new(),
        requires_modules: Vec::new(),
        min_ir_schema: semver(1, 0, 0),
        max_ir_schema: semver(2, 0, 0),
    }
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

// ============================================================================
// All-modules IR-schema window smoke (B1 regression)
//
// Loads the on-disk core-module manifests (without requiring a built .wasm),
// constructs a LoadedModule per manifest reflecting the declared min/max
// ir-schema windows, then runs validate_startup_dag with
// host_ir_schema_version = CURRENT_SLICE_IR_SCHEMA_VERSION. Asserts zero
// IrVersionCompatibility errors.
//
// Catches the next schema bump: any manifest whose `max-ir-schema` falls
// behind the host version will produce an IrVersionIncompatible error here.
// ============================================================================

fn parse_semver_from_toml(value: &str) -> SemVer {
    let parts: Vec<&str> = value.split('.').collect();
    assert_eq!(
        parts.len(),
        3,
        "expected MAJOR.MINOR.PATCH semver, got '{value}'"
    );
    SemVer {
        major: parts[0].parse().expect("major"),
        minor: parts[1].parse().expect("minor"),
        patch: parts[2].parse().expect("patch"),
    }
}

fn core_modules_root() -> PathBuf {
    // CARGO_MANIFEST_DIR is the slicer-runtime crate root at test compile time.
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .join("modules")
        .join("core-modules")
}

#[test]
fn all_core_module_manifests_accept_current_host_ir_schema() {
    use std::fs;

    let root = core_modules_root();
    assert!(
        root.is_dir(),
        "core-modules directory missing at {}",
        root.display()
    );

    let mut modules = Vec::new();
    for entry in fs::read_dir(&root).expect("read core-modules dir") {
        let entry = entry.expect("read entry");
        let module_dir = entry.path();
        if !module_dir.is_dir() {
            continue;
        }
        let module_name = entry.file_name().to_string_lossy().into_owned();
        let manifest = module_dir.join(format!("{module_name}.toml"));
        if !manifest.is_file() {
            continue;
        }
        let text = fs::read_to_string(&manifest).expect("read manifest");
        let toml: toml::Value = text.parse().expect("parse manifest TOML");

        let module_id = toml["module"]["id"]
            .as_str()
            .expect("module.id")
            .to_string();
        let stage = toml["stage"]["id"].as_str().expect("stage.id").to_string();
        let min_ir = parse_semver_from_toml(
            toml["compatibility"]["min-ir-schema"]
                .as_str()
                .expect("compatibility.min-ir-schema"),
        );
        let max_ir = parse_semver_from_toml(
            toml["compatibility"]["max-ir-schema"]
                .as_str()
                .expect("compatibility.max-ir-schema"),
        );

        modules.push(
            slicer_runtime::manifest::LoadedModuleBuilder::new(
                module_id.clone(),
                semver(1, 0, 0),
                stage,
                String::new(),
                PathBuf::from(format!("fixtures/{module_id}.wasm")),
            )
            .ir_writes(vec![String::from("SharedIR.placeholder")])
            .min_host_version(semver(0, 1, 0))
            .min_ir_schema(min_ir)
            .max_ir_schema(max_ir)
            .layer_parallel_safe(true)
            .build(),
        );
    }

    assert!(
        modules.len() >= 19,
        "expected at least 19 core module manifests, found {}",
        modules.len()
    );

    // exhaustive: test fixture intentionally specifies the  boundary
    let request = DagValidationRequest {
        modules,
        stage_dags: Vec::new(),
        host_ir_schema_version: CURRENT_SLICE_IR_SCHEMA_VERSION,
        host_version: semver(0, 1, 0),
        claim_holders: Vec::new(),
        access_audits: Vec::new(),
    };

    let report = validate_startup_dag(&request);
    let ir_errors: Vec<_> = report
        .errors
        .iter()
        .filter(|d| d.pass == DagValidationPass::IrVersionCompatibility)
        .collect();
    assert!(
        ir_errors.is_empty(),
        "expected zero IrVersionCompatibility errors against host_ir_schema_version = {:?}; got {} errors: {:#?}",
        CURRENT_SLICE_IR_SCHEMA_VERSION,
        ir_errors.len(),
        ir_errors
    );
}

// ============================================================================
// P110 AC-N2: arachne-perimeters declares `incompatible-with =
// ["com.core.classic-perimeters"]` in its manifest because both modules
// hold the `perimeter-generator` claim for `Layer::Perimeters` and would
// otherwise compete to produce `PerimeterIR` for the same stage. A DAG that
// loads both must fail startup DAG validation via the
// IncompatibilityDeclarations pass.
// ============================================================================

#[test]
fn dag_rejects_arachne_and_classic_coexistence() {
    let stage = "Layer::Perimeters";
    let arachne = loaded_module("com.core.arachne-perimeters", stage)
        .with_reads(&["SliceIR", "PaintRegionIR"])
        .with_writes(&["PerimeterIR"])
        .with_claims(&["perimeter-generator"])
        .with_incompatible_with(&["com.core.classic-perimeters"]);
    let classic = loaded_module("com.core.classic-perimeters", stage)
        .with_reads(&["SliceIR", "PaintRegionIR"])
        .with_writes(&["PerimeterIR"])
        .with_claims(&["perimeter-generator"]);
    // exhaustive: test fixture intentionally specifies the  boundary
    let request = DagValidationRequest {
        modules: vec![arachne.clone().build(), classic.clone().build()],
        stage_dags: vec![stage_dag(stage, &[arachne, classic])],
        host_ir_schema_version: semver(1, 0, 0),
        host_version: semver(0, 1, 0),
        claim_holders: Vec::new(),
        access_audits: Vec::new(),
    };

    let report = validate_startup_dag(&request);

    assert!(
        report.errors.iter().any(|diagnostic| {
            diagnostic.pass == DagValidationPass::IncompatibilityDeclarations
                && matches!(diagnostic.detail, SchedulerError::IncompatibleModules { .. })
        }),
        "expected IncompatibleModules error (IncompatibilityDeclarations pass) when both \
         com.core.arachne-perimeters and com.core.classic-perimeters are loaded together; got: {:#?}",
        report.errors
    );
}
