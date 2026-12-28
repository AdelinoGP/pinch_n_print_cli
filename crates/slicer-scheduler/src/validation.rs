//! Startup DAG validation contracts for the host scheduler.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use slicer_ir::{ModuleId, SemVer, StageId};

use crate::dag::ModuleNode;
use crate::manifest::{DiagnosticLevel, LoadedModule};

/// The five configured fill-role claim IDs registered by the scheduler.
pub const FILL_CLAIM_IDS: &[&str] = &[
    "claim:top-fill",
    "claim:bottom-fill",
    "claim:bridge-fill",
    "claim:sparse-fill",
    "claim:internal-solid-fill",
];

/// Support body/interface holder claims (ADR-0076, packets
/// orca-feature-gaps_61 and orca-feature-gaps_16).
///
/// Like `FILL_CLAIM_IDS`, these claims are per-region-configurable via
/// `ResolvedConfig::support_base_fill_holder` and
/// `ResolvedConfig::support_interface_fill_holder` and resolved at dispatch
/// time. They are exempt from global single-winner dedup and conflict
/// validation: multiple holder modules legitimately declare each claim and the
/// per-region resolver picks the active holder.
pub const SUPPORT_FILL_CLAIM_IDS: &[&str] =
    &["claim:support-base-fill", "claim:support-interface-fill"];

/// Per-claim configured holders — one module ID per fill-role claim.
///
/// Built from `ResolvedConfig.{top,bottom,bridge,sparse}_fill_holder` and
/// `ResolvedConfig::internal_solid_fill_holder` and passed to
/// `resolve_held_claims` to filter a module's declared `[claims].holds`
/// down to the set actually in effect for the current call.
#[derive(Debug, Clone)]
pub struct FillHolders<'a> {
    /// Module ID configured to hold `claim:top-fill`.
    pub top: &'a str,
    /// Module ID configured to hold `claim:bottom-fill`.
    pub bottom: &'a str,
    /// Module ID configured to hold `claim:bridge-fill`.
    pub bridge: &'a str,
    /// Module ID configured to hold `claim:sparse-fill`.
    pub sparse: &'a str,
    /// Module ID configured to hold `claim:internal-solid-fill`.
    pub internal_solid: &'a str,
}

impl<'a> FillHolders<'a> {
    /// Returns the configured module ID for the given fill claim, or `None` if
    /// the claim is not one of the configured fill-role claims.
    pub fn holder_for(&self, claim: &str) -> Option<&str> {
        match claim {
            "claim:top-fill" => Some(self.top),
            "claim:bottom-fill" => Some(self.bottom),
            "claim:bridge-fill" => Some(self.bridge),
            "claim:sparse-fill" => Some(self.sparse),
            "claim:internal-solid-fill" => Some(self.internal_solid),
            _ => None,
        }
    }
}

/// Returns true when `holder` (a config value, possibly a short name) refers
/// to the module identified by `module_id` (always a full ID with namespace).
///
/// Accepts both formats so user configs can use either form:
/// - Full module ID: `top_fill_holder = "com.core.rectilinear-infill"`
/// - Short name:     `top_fill_holder = "rectilinear-infill"`
///
/// Matching rule: exact match, OR strip the canonical built-in namespace
/// `com.core.` from `module_id` and compare against `holder`. The `com.core.`
/// prefix is reserved for built-in modules; community modules use their own
/// namespaces (`com.acme.foo`) and must be referenced by full ID in config
/// because no other short form is unambiguous. See
/// `docs/03_wit_and_manifest.md §"Holder identifier matching"`.
#[must_use]
pub fn module_id_matches_holder(module_id: &str, holder: &str) -> bool {
    if module_id == holder {
        return true;
    }
    module_id
        .strip_prefix("com.core.")
        .is_some_and(|short| short == holder)
}

/// Resolve the set of fill-role claims a module effectively holds for the
/// current call.
///
/// Inputs:
/// - `module_id` — short module name (e.g. `"rectilinear-infill"`). Matched
///   case-sensitively against `holders.holder_for(claim)`, except for
///   `claim:raft-fill`, which is held by the module that declares it.
/// - `declared` — raw `[claims].holds` array from the module manifest. Entries
///   that are not in `FILL_CLAIM_IDS` (e.g. `"infill-generator"`) are ignored
///   for fill-role purposes; `claim:raft-fill` is optional and manifest-
///   declared, while the five configured fill claims gate emission.
/// - `holders` — global (or per-region) configured holder per claim.
///
/// Output: the subset of declared fill-role claims that this module actually
/// holds in this scope. An empty slice means "this module holds nothing for
/// fill roles" — the SDK's `should_emit` convention then suppresses emission.
/// The optional `claim:raft-fill` claim is accepted from its declaring module;
/// the global conflict pass enforces that it has at most one holder.
///
/// Note: the empty-set "holds all" convention applied at the SDK boundary is
/// driven by whether `held_claims` was *populated at all*; this resolver is the
/// host-side population step, so an empty result here means a real "holds none".
pub fn resolve_held_claims(
    module_id: &str,
    declared: &[String],
    holders: &FillHolders<'_>,
) -> Vec<String> {
    declared
        .iter()
        .filter(|claim| {
            FILL_CLAIM_IDS.contains(&claim.as_str()) || claim.as_str() == "claim:raft-fill"
        })
        .filter(|claim| {
            claim.as_str() == "claim:raft-fill"
                || holders
                    .holder_for(claim)
                    .is_some_and(|h| module_id_matches_holder(module_id, h))
        })
        .cloned()
        .collect()
}

/// Validate configured claim-holder names against the loaded module manifests.
///
/// `configured_holders` contains `(claim, holder)` pairs. A holder must match a
/// loaded module using [`module_id_matches_holder`], and that module must
/// declare the selected claim. Candidate IDs in diagnostics are the loaded
/// modules that declare the requested claim, sorted for deterministic output.
pub fn validate_configured_claim_holders(
    modules: &[LoadedModule],
    configured_holders: &[(&str, &str)],
) -> Vec<SchedulerError> {
    configured_holders
        .iter()
        .filter_map(|&(claim, holder)| {
            let candidates: Vec<ModuleId> = modules
                .iter()
                .filter(|module| module.claims().iter().any(|declared| declared == claim))
                .map(|module| module.id().to_string())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            let matching_modules: Vec<&LoadedModule> = modules
                .iter()
                .filter(|module| module_id_matches_holder(module.id(), holder))
                .collect();

            if matching_modules.is_empty() {
                return Some(SchedulerError::UnmatchedClaimHolder {
                    claim: claim.to_string(),
                    holder: holder.to_string(),
                    candidates,
                });
            }

            if matching_modules
                .iter()
                .all(|module| !module.claims().iter().any(|declared| declared == claim))
            {
                let matched_modules: Vec<ModuleId> = matching_modules
                    .iter()
                    .map(|module| module.id().to_string())
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect();
                return Some(SchedulerError::ClaimHolderDoesNotDeclareClaim {
                    claim: claim.to_string(),
                    holder: holder.to_string(),
                    matched_modules,
                    candidates,
                });
            }

            None
        })
        .collect()
}

/// Structured scheduler error surfaced by DAG validation and DAG construction APIs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchedulerError {
    /// Placeholder variant used until validation logic is implemented.
    NotImplemented,
    /// A manifest declared an unknown scheduler stage.
    UnknownStage {
        /// Module that declared the invalid stage.
        module: ModuleId,
        /// Stage string read from the manifest.
        declared_stage: StageId,
    },
    /// Two modules claim the same capability in the same effective scope.
    ClaimConflict {
        /// Claim identifier in conflict.
        claim: String,
        /// First conflicting module.
        module_a: ModuleId,
        /// Second conflicting module.
        module_b: ModuleId,
        /// Scope in which the conflict was observed.
        scope: ConflictScope,
    },
    /// A configured claim holder does not match any loaded module.
    UnmatchedClaimHolder {
        /// Claim selected by the holder configuration.
        claim: String,
        /// Configured module ID or built-in short name.
        holder: String,
        /// Loaded modules that declare the selected claim.
        candidates: Vec<ModuleId>,
    },
    /// A configured holder matches loaded modules, but none declares the claim.
    ClaimHolderDoesNotDeclareClaim {
        /// Claim selected by the holder configuration.
        claim: String,
        /// Configured module ID or built-in short name.
        holder: String,
        /// Loaded modules matched by the holder identifier.
        matched_modules: Vec<ModuleId>,
        /// Loaded modules that declare the selected claim.
        candidates: Vec<ModuleId>,
    },
    /// Two modules were declared incompatible.
    IncompatibleModules {
        /// Module that declared the incompatibility.
        declared_by: ModuleId,
        /// Module matched by the incompatibility rule.
        conflicting: ModuleId,
        /// Human-readable explanation for the incompatibility.
        reason: String,
    },
    /// A required module or required capability could not be satisfied.
    MissingDependency {
        /// Module with the missing dependency.
        module: ModuleId,
        /// Missing module id or capability identifier.
        requires: ModuleId,
    },
    /// One stage DAG contains a cycle.
    CyclicDependency {
        /// Module ids that remain in the cycle.
        cycle: Vec<ModuleId>,
    },
    /// A module reads an IR field with no available upstream producer.
    UnfulfilledRead {
        /// Module performing the read.
        module: ModuleId,
        /// Missing IR field path.
        field: String,
        /// Optional remediation hint.
        suggestion: Option<String>,
    },
    /// A module requires an incompatible IR schema range.
    IrVersionIncompatible {
        /// Module with the incompatible requirement.
        module: ModuleId,
        /// IR contract or type name being checked.
        ir_type: String,
        /// Minimum required version.
        required: SemVer,
        /// Host-provided version.
        available: SemVer,
    },
    /// A module declares `min-host-version` newer than the running host.
    HostVersionIncompatible {
        /// Module with the incompatible requirement.
        module: ModuleId,
        /// Minimum host version the module requires.
        required: SemVer,
        /// Host version actually running.
        available: SemVer,
    },
    /// The exported runtime entrypoint does not match the declared stage.
    StageMismatch {
        /// Module with the mismatch.
        module: ModuleId,
        /// Stage declared in the manifest.
        declared_stage: StageId,
        /// Exported function that disagreed.
        exported_fn: String,
    },
    /// Two modules in the same stage both write the same field without ordering.
    WriteConflict {
        /// IR field path written by both modules.
        field: String,
        /// First conflicting module.
        module_a: ModuleId,
        /// Second conflicting module.
        module_b: ModuleId,
        /// Stage containing the conflict.
        stage: StageId,
        /// Whether a semantic read-after-write chain could order the pair.
        orderable: bool,
    },
    /// A module wrote an IR field that no downstream module consumes.
    DeadWrite {
        /// Module that performed the write.
        module: ModuleId,
        /// Dead IR field path.
        field: String,
    },
    /// Runtime access exceeded the module's declared manifest access mask.
    UndeclaredAccess {
        /// Module performing the undeclared access.
        module: ModuleId,
        /// Whether the access was a read or write.
        access: AccessKind,
        /// Access path that was not declared.
        path: String,
    },
    /// A module directly requires a module from a later scheduler stage.
    CrossStageDependency {
        /// Requesting module.
        module: ModuleId,
        /// Required module.
        requires: ModuleId,
        /// Requesting module stage.
        module_stage: StageId,
        /// Required module stage.
        required_stage: StageId,
    },
    /// A module transitively depends on a later scheduler stage.
    TransitiveStageDependency {
        /// Requesting module.
        module: ModuleId,
        /// Discovered dependency chain.
        path: Vec<ModuleId>,
        /// Requesting module stage.
        module_stage: StageId,
        /// Later stage found in the transitive closure.
        later_stage: StageId,
    },
}

/// Scope used when reporting claim conflicts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConflictScope {
    /// Conflict applies globally to the entire print.
    Global,
    /// Conflict applies after region-level filtering.
    Region {
        /// Object identifier participating in the conflict.
        object_id: String,
        /// Region identifier participating in the conflict.
        region_id: String,
        /// Optional global layer index used to pin the conflict.
        global_layer_index: Option<u32>,
    },
}

/// Runtime access classification used by undeclared-access diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessKind {
    /// Runtime IR read.
    Read,
    /// Runtime IR write.
    Write,
}

/// One stage-local DAG supplied to the startup validator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageDag {
    /// Stage represented by these nodes.
    pub stage: StageId,
    /// Nodes for that stage.
    pub nodes: Vec<ModuleNode>,
}

/// One effective claim holder observation used by validation passes 2 and 3.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimHolder {
    /// Claim identifier being resolved.
    pub claim: String,
    /// Module selected as a holder in the given scope.
    pub module_id: ModuleId,
    /// Scope in which this holder is active.
    pub scope: ConflictScope,
}

/// Static or recorded runtime access summary for validation pass 11.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleAccessAudit {
    /// Module being audited.
    pub module_id: ModuleId,
    /// Runtime read paths requested by the module.
    pub runtime_reads: Vec<String>,
    /// Runtime write paths committed by the module.
    pub runtime_writes: Vec<String>,
    /// Batched host-service calls made by the module, as `(ir_path, batch_size)`.
    ///
    /// One entry per *batch* — a 4,000-item `raycast-z-down-batch` records
    /// `("MeshIR", 4000)`, not 4,000 entries. `runtime_reads` still gets exactly
    /// one `"MeshIR"` for that same call, so the read *set* is unchanged by
    /// batching while the read *volume* stays visible here. Recorded additively:
    /// not compared by scheduler validation, which only reads `runtime_reads`
    /// and `runtime_writes`. See ADR-0049.
    pub batch_calls: Vec<(String, u32)>,
    /// Typed diagnostics emitted by the module during prepass execution.
    /// FIFO order, preserved from guest emission. Not compared by scheduler
    /// validation — only runtime_reads and runtime_writes participate.
    pub diagnostics: Vec<slicer_ir::Diagnostic>,
}

/// Startup validation input spanning all 14 documented passes.
#[derive(Debug, Clone, PartialEq)]
pub struct DagValidationRequest {
    /// Loaded modules to validate.
    pub modules: Vec<LoadedModule>,
    /// Per-stage DAGs produced during phase 2.
    pub stage_dags: Vec<StageDag>,
    /// Host IR schema version available to loaded modules.
    pub host_ir_schema_version: SemVer,
    /// Host semver of the running host, checked against each module's
    /// declared `min-host-version` by pass 14.
    pub host_version: SemVer,
    /// Effective claim holder snapshots for global and region scopes.
    pub claim_holders: Vec<ClaimHolder>,
    /// Optional runtime/static access audits used by pass 11.
    pub access_audits: Vec<ModuleAccessAudit>,
}

/// One of the 14 startup DAG validation passes from the scheduler contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DagValidationPass {
    /// Pass 1.
    StageIdValidation,
    /// Pass 2.
    GlobalClaimConflicts,
    /// Pass 3.
    ///
    /// Production constructs only `ConflictScope::Global` claim holders and has no
    /// region ids available at startup, so this pass always runs on an empty set.
    /// Per-region claim uniqueness for support is enforced instead at the
    /// support-plan commit seam — host aggregation in
    /// `crates/slicer-wasm-host/src/support_aggregation.rs`.
    PerRegionClaimConflicts,
    /// Pass 4.
    IncompatibilityDeclarations,
    /// Pass 5.
    MissingDependencies,
    /// Pass 6.
    IrVersionCompatibility,
    /// Pass 7.
    CycleDetection,
    /// Pass 8.
    WriteConflicts,
    /// Pass 9.
    UnfulfilledReads,
    /// Pass 10.
    DeadWrites,
    /// Pass 11.
    UndeclaredAccess,
    /// Pass 12.
    CrossStageDependencyLegality,
    /// Pass 13.
    TransitiveDependencyLegality,
    /// Pass 14.
    HostVersionCompatibility,
}

/// One structured startup validation diagnostic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DagValidationDiagnostic {
    /// Validation pass that emitted the diagnostic.
    pub pass: DagValidationPass,
    /// Whether the diagnostic blocks execution.
    pub level: DiagnosticLevel,
    /// Structured scheduler error or warning payload.
    pub detail: SchedulerError,
}

/// Aggregated DAG validation output collected before surfacing diagnostics.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DagValidationReport {
    /// Fatal diagnostics that block execution.
    pub errors: Vec<DagValidationDiagnostic>,
    /// Warning diagnostics that do not block execution.
    pub warnings: Vec<DagValidationDiagnostic>,
}

impl DagValidationReport {
    /// Appends one fatal diagnostic to the report.
    pub fn push_error(&mut self, pass: DagValidationPass, detail: SchedulerError) {
        self.errors.push(DagValidationDiagnostic {
            pass,
            level: DiagnosticLevel::Error,
            detail,
        });
    }

    /// Appends one warning diagnostic to the report.
    pub fn push_warning(&mut self, pass: DagValidationPass, detail: SchedulerError) {
        self.warnings.push(DagValidationDiagnostic {
            pass,
            level: DiagnosticLevel::Warning,
            detail,
        });
    }

    /// Returns true when no fatal diagnostics were recorded.
    pub fn is_valid(&self) -> bool {
        self.errors.is_empty()
    }
}

/// Runs all 14 startup DAG validation passes and aggregates diagnostics.
pub fn validate_startup_dag(request: &DagValidationRequest) -> DagValidationReport {
    let mut report = DagValidationReport::default();
    let modules_by_id: BTreeMap<_, _> = request
        .modules
        .iter()
        .map(|module| (module.id.clone(), module))
        .collect();
    let stage_order = stage_order_index();

    validate_stage_ids(request, &stage_order, &mut report);
    validate_claim_conflicts(
        request,
        DagValidationPass::GlobalClaimConflicts,
        true,
        &mut report,
    );
    validate_claim_conflicts(
        request,
        DagValidationPass::PerRegionClaimConflicts,
        false,
        &mut report,
    );
    validate_incompatibilities(&modules_by_id, &mut report);
    validate_missing_dependencies(request, &modules_by_id, &mut report);
    validate_ir_versions(request, &mut report);
    validate_host_version(request, &mut report);
    validate_cycles(request, &mut report);
    validate_write_conflicts(request, &mut report);
    validate_unfulfilled_reads(request, &stage_order, &mut report);
    validate_dead_writes(request, &stage_order, &mut report);
    validate_undeclared_access(request, &modules_by_id, &mut report);
    validate_cross_stage_dependencies(&request.modules, &modules_by_id, &stage_order, &mut report);
    validate_transitive_dependencies(&request.modules, &modules_by_id, &stage_order, &mut report);

    report
}

/// Runs startup DAG validation and validates the configured claim-holder names
/// against the same loaded module set.
///
/// Holder selection is configuration data rather than a manifest declaration,
/// so it is supplied separately from [`DagValidationRequest`]. The diagnostics
/// are attached to the global claim-conflict pass because an invalid selection
/// cannot produce a valid claim route.
pub fn validate_startup_dag_with_configured_holders(
    request: &DagValidationRequest,
    configured_holders: &[(&str, &str)],
) -> DagValidationReport {
    let mut report = validate_startup_dag(request);
    for error in validate_configured_claim_holders(&request.modules, configured_holders) {
        report.push_error(DagValidationPass::GlobalClaimConflicts, error);
    }
    report
}

fn validate_stage_ids(
    request: &DagValidationRequest,
    stage_order: &BTreeMap<&'static str, usize>,
    report: &mut DagValidationReport,
) {
    for module in &request.modules {
        if !stage_order.contains_key(module.stage.as_str()) {
            report.push_error(
                DagValidationPass::StageIdValidation,
                SchedulerError::UnknownStage {
                    module: module.id.clone(),
                    declared_stage: module.stage.clone(),
                },
            );
        }
    }

    for stage_dag in &request.stage_dags {
        if !stage_order.contains_key(stage_dag.stage.as_str()) {
            let module = stage_dag
                .nodes
                .first()
                .map(|node| node.module_id.clone())
                .unwrap_or_else(|| String::from("<stage-dag>"));
            report.push_error(
                DagValidationPass::StageIdValidation,
                SchedulerError::UnknownStage {
                    module,
                    declared_stage: stage_dag.stage.clone(),
                },
            );
        }
    }
}

/// Typed identity of a claim-conflict group.
///
/// Claim scopes are compared as values, never as a concatenated string:
/// `ConflictScope` stores object and region ids as opaque text and promises no
/// delimiter grammar, so `region:{object}:{region}:{layer}` made
/// `(object "a:b", region "c")` and `(object "a", region "b:c")`
/// indistinguishable and lost the original identities when the reported scope
/// was re-parsed.
///
/// The four non-transitionable claims use [`ClaimScopeKey::Object`] because
/// `docs/01_system_architecture.md` §"Allowed Claim Transition Matrix" requires
/// one holder for an `(object_id, claim)` across every layer **and** region.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum ClaimScopeKey {
    /// Whole-print scope (global pass).
    Global,
    /// Object-wide stability key for the four non-transitionable claims.
    Object {
        /// Object identity as supplied by the caller.
        object_id: String,
    },
    /// One typed `(object, region, layer)` observation.
    Region {
        /// Object identity as supplied by the caller.
        object_id: String,
        /// Region identity as supplied by the caller.
        region_id: String,
        /// Optional global layer index.
        global_layer_index: Option<u32>,
    },
}

fn validate_claim_conflicts(
    request: &DagValidationRequest,
    pass: DagValidationPass,
    global_only: bool,
    report: &mut DagValidationReport,
) {
    const FAMILY_SCOPED_SUPPORT_CLAIMS: &[&str] = &[
        "support-generator",
        "support-planner",
        "support-family:traditional",
        "support-family:tree",
    ];
    let non_transitionable_claims: BTreeSet<&'static str> = [
        "perimeter-generator",
        "seam-placer",
        "layer-planner",
        "mesh-analyzer",
    ]
    .into_iter()
    .collect();

    let mut holders_by_claim: BTreeMap<(String, ClaimScopeKey), Vec<(ModuleId, ConflictScope)>> =
        BTreeMap::new();

    for holder in &request.claim_holders {
        let is_global = matches!(holder.scope, ConflictScope::Global);
        if is_global != global_only {
            continue;
        }

        let scope_key = if global_only {
            ClaimScopeKey::Global
        } else if non_transitionable_claims.contains(holder.claim.as_str()) {
            match &holder.scope {
                // Unreachable for the region pass; keeps the match total.
                ConflictScope::Global => ClaimScopeKey::Global,
                ConflictScope::Region { object_id, .. } => ClaimScopeKey::Object {
                    object_id: object_id.clone(),
                },
            }
        } else {
            match &holder.scope {
                // Unreachable for the region pass; keeps the match total.
                ConflictScope::Global => ClaimScopeKey::Global,
                ConflictScope::Region {
                    object_id,
                    region_id,
                    global_layer_index,
                } => ClaimScopeKey::Region {
                    object_id: object_id.clone(),
                    region_id: region_id.clone(),
                    global_layer_index: *global_layer_index,
                },
            }
        };

        holders_by_claim
            .entry((holder.claim.clone(), scope_key))
            .or_default()
            .push((holder.module_id.clone(), holder.scope.clone()));
    }

    // ── Packet 37 fill-role claim coverage check ────────────────────────
    // Every fill-role claim must have at least one holder or the print is
    // impossible to produce — emit MissingDependency for each uncovered ID.
    if global_only {
        for fill_claim in FILL_CLAIM_IDS {
            let has_holder = holders_by_claim
                .keys()
                .any(|(claim, _)| claim == *fill_claim);
            if !has_holder {
                report.push_error(
                    DagValidationPass::GlobalClaimConflicts,
                    SchedulerError::MissingDependency {
                        module: format!("fill-role-claim:{}", fill_claim),
                        requires: format!("no module holds {}", fill_claim),
                    },
                );
            }
        }
    }

    for ((claim, scope_key_value), observations) in holders_by_claim {
        let mut sorted_observations = observations;
        // Deduplicate by module id, keeping the first observation of each
        // holder. The sort is stable, so a holder observed in several scopes
        // (a permitted transition) deduplicates to its first observation.
        sorted_observations.sort_by(|left, right| left.0.cmp(&right.0));
        sorted_observations.dedup_by(|left, right| left.0 == right.0);
        if sorted_observations.len() < 2 {
            continue;
        }

        // Fill-role claims are per-region-configurable and intentionally
        // allow multiple global holders: at dispatch time the per-region
        // `ResolvedConfig.{top,bottom,bridge,sparse}_fill_holder` picks the
        // active module. The global conflict pass therefore exempts them
        // (docs/04 §"Validation Passes" — "A single module may hold multiple
        // fill-role claims … per-region overrides may transfer a fill-role
        // claim to a different module"). The per-region pass still flags
        // genuine collisions at the (layer, object, region) level.
        if global_only && FILL_CLAIM_IDS.contains(&claim.as_str()) {
            continue;
        }
        if global_only && SUPPORT_FILL_CLAIM_IDS.contains(&claim.as_str()) {
            continue;
        }
        if global_only && FAMILY_SCOPED_SUPPORT_CLAIMS.contains(&claim.as_str()) {
            continue;
        }

        for i in 0..sorted_observations.len() {
            for j in (i + 1)..sorted_observations.len() {
                let scope = match &scope_key_value {
                    ClaimScopeKey::Global => ConflictScope::Global,
                    ClaimScopeKey::Region {
                        object_id,
                        region_id,
                        global_layer_index,
                    } => ConflictScope::Region {
                        object_id: object_id.clone(),
                        region_id: region_id.clone(),
                        global_layer_index: *global_layer_index,
                    },
                    // An object-wide key has no single region of its own; the
                    // reported scope names the conflict inside the first
                    // holder's original region, pinned without a layer.
                    ClaimScopeKey::Object { object_id } => match &sorted_observations[i].1 {
                        ConflictScope::Region { region_id, .. } => ConflictScope::Region {
                            object_id: object_id.clone(),
                            region_id: region_id.clone(),
                            global_layer_index: None,
                        },
                        ConflictScope::Global => ConflictScope::Region {
                            object_id: object_id.clone(),
                            region_id: String::new(),
                            global_layer_index: None,
                        },
                    },
                };

                report.push_error(
                    pass,
                    SchedulerError::ClaimConflict {
                        claim: claim.clone(),
                        module_a: sorted_observations[i].0.clone(),
                        module_b: sorted_observations[j].0.clone(),
                        scope,
                    },
                );
            }
        }
    }
}

fn validate_incompatibilities(
    modules_by_id: &BTreeMap<ModuleId, &LoadedModule>,
    report: &mut DagValidationReport,
) {
    for module in modules_by_id.values() {
        for conflicting in &module.incompatible_with {
            if modules_by_id.contains_key(conflicting) {
                report.push_error(
                    DagValidationPass::IncompatibilityDeclarations,
                    SchedulerError::IncompatibleModules {
                        declared_by: module.id.clone(),
                        conflicting: conflicting.clone(),
                        reason: format!(
                            "module '{}' declares '{}' as incompatible",
                            module.id, conflicting
                        ),
                    },
                );
            }
        }
    }
}

fn validate_missing_dependencies(
    request: &DagValidationRequest,
    modules_by_id: &BTreeMap<ModuleId, &LoadedModule>,
    report: &mut DagValidationReport,
) {
    let available_claims: BTreeSet<String> = request
        .claim_holders
        .iter()
        .map(|holder| holder.claim.clone())
        .collect();

    for module in &request.modules {
        for required_module in &module.requires_modules {
            if !modules_by_id.contains_key(required_module) {
                report.push_error(
                    DagValidationPass::MissingDependencies,
                    SchedulerError::MissingDependency {
                        module: module.id.clone(),
                        requires: required_module.clone(),
                    },
                );
            }
        }

        for required_claim in &module.requires_claims {
            if !available_claims.contains(required_claim) {
                report.push_error(
                    DagValidationPass::MissingDependencies,
                    SchedulerError::MissingDependency {
                        module: module.id.clone(),
                        requires: required_claim.clone(),
                    },
                );
            }
        }
    }
}

fn validate_ir_versions(request: &DagValidationRequest, report: &mut DagValidationReport) {
    for module in &request.modules {
        // `max_ir_schema` is `Option<SemVer>`: `None` (the in-process builder
        // default) means no upper bound, so only an explicit `Some(max)` can
        // reject the host. `min_ir_schema` stays a plain `SemVer`.
        if semver_lt(request.host_ir_schema_version, module.min_ir_schema)
            || module
                .max_ir_schema
                .is_some_and(|max| !semver_lt(request.host_ir_schema_version, max))
        {
            report.push_error(
                DagValidationPass::IrVersionCompatibility,
                SchedulerError::IrVersionIncompatible {
                    module: module.id.clone(),
                    ir_type: String::from("host-ir-schema"),
                    required: module.min_ir_schema,
                    available: request.host_ir_schema_version,
                },
            );
        }
    }
}

fn validate_host_version(request: &DagValidationRequest, report: &mut DagValidationReport) {
    for module in &request.modules {
        if semver_lt(request.host_version, module.min_host_version) {
            report.push_error(
                DagValidationPass::HostVersionCompatibility,
                SchedulerError::HostVersionIncompatible {
                    module: module.id.clone(),
                    required: module.min_host_version,
                    available: request.host_version,
                },
            );
        }
    }
}

fn validate_cycles(request: &DagValidationRequest, report: &mut DagValidationReport) {
    for stage_dag in &request.stage_dags {
        if let Err(cycle) = crate::topology::topological_sort(&stage_dag.nodes) {
            report.push_error(
                DagValidationPass::CycleDetection,
                SchedulerError::CyclicDependency { cycle },
            );
        }
    }
}

fn validate_write_conflicts(request: &DagValidationRequest, report: &mut DagValidationReport) {
    const FAMILY_SCOPED_SUPPORT_CLAIMS: &[&str] = &[
        "support-generator",
        "support-planner",
        "support-family:traditional",
        "support-family:tree",
    ];
    let family_support_modules: BTreeSet<ModuleId> = request
        .claim_holders
        .iter()
        .filter(|holder| FAMILY_SCOPED_SUPPORT_CLAIMS.contains(&holder.claim.as_str()))
        .map(|holder| holder.module_id.clone())
        .collect();

    for stage_dag in &request.stage_dags {
        let reachability = compute_reachability(&stage_dag.nodes);
        for i in 0..stage_dag.nodes.len() {
            for j in (i + 1)..stage_dag.nodes.len() {
                let left = &stage_dag.nodes[i];
                let right = &stage_dag.nodes[j];
                let shared_fields = shared_paths(&left.ir_writes, &right.ir_writes);
                if shared_fields.is_empty() {
                    continue;
                }

                for field in shared_fields {
                    let left_transforms_right = right.ir_reads.contains(&field)
                        && can_reach(&reachability, &left.module_id, &right.module_id);
                    let right_transforms_left = left.ir_reads.contains(&field)
                        && can_reach(&reachability, &right.module_id, &left.module_id);
                    let aggregation_orderable = family_support_modules.contains(&left.module_id)
                        && family_support_modules.contains(&right.module_id)
                        && (field == "SupportPlanIR"
                            || field.starts_with("SupportPlanIR.")
                            || field == "SupportIR"
                            || field.starts_with("SupportIR."));
                    // Multi-mutator soft-ordered stages (the PrePass slice
                    // mutators, `Layer::SupportPostProcess` and
                    // `Layer::InfillPostProcess`) intentionally emit no
                    // synthetic `IrWriteRead` edge between a mutual RMW pair
                    // (D4). Their order is a validated tie-break over
                    // `requires` / `after` / `before` edges, so the pair is
                    // orderable rather than an unresolvable write conflict.
                    let mutual_rmw_on_slice_stage =
                        crate::dag::is_soft_ordered_mutator_stage(&stage_dag.stage)
                            && left.ir_reads.contains(&field)
                            && right.ir_reads.contains(&field);
                    let orderable = left_transforms_right
                        || right_transforms_left
                        || aggregation_orderable
                        || mutual_rmw_on_slice_stage;
                    if orderable {
                        continue;
                    }

                    // Neither module's read establishes an ordering over this field.
                    // Ordering cannot resolve this write-write conflict.
                    report.push_error(
                        DagValidationPass::WriteConflicts,
                        SchedulerError::WriteConflict {
                            field,
                            module_a: left.module_id.clone(),
                            module_b: right.module_id.clone(),
                            stage: stage_dag.stage.clone(),
                            orderable,
                        },
                    );
                }
            }
        }
    }
}

fn validate_unfulfilled_reads(
    request: &DagValidationRequest,
    stage_order: &BTreeMap<&'static str, usize>,
    report: &mut DagValidationReport,
) {
    let all_writers = writers_by_field(&request.stage_dags, stage_order);
    let modules_by_id: BTreeMap<_, _> = request
        .modules
        .iter()
        .map(|module| (module.id.clone(), module))
        .collect();

    for stage_dag in &request.stage_dags {
        let reachability = compute_reachability(&stage_dag.nodes);
        let current_stage_index = stage_order.get(stage_dag.stage.as_str()).copied();
        for node in &stage_dag.nodes {
            let Some(module) = modules_by_id.get(&node.module_id) else {
                continue;
            };

            for field in &module.ir_reads {
                let satisfied = all_writers.get(field).is_some_and(|writers| {
                    writers.iter().any(|(writer_stage, writer_id)| {
                        if writer_id == &module.id {
                            return false;
                        }

                        match (
                            current_stage_index,
                            stage_order.get(writer_stage.as_str()).copied(),
                        ) {
                            (Some(reader_index), Some(writer_index))
                                if writer_index < reader_index =>
                            {
                                true
                            }
                            (Some(_), Some(_)) if writer_stage == &module.stage => {
                                can_reach(&reachability, writer_id, &module.id)
                            }
                            _ => false,
                        }
                    })
                });

                if !satisfied {
                    report.push_error(
                        DagValidationPass::UnfulfilledReads,
                        SchedulerError::UnfulfilledRead {
                            module: module.id.clone(),
                            field: field.clone(),
                            suggestion: None,
                        },
                    );
                }
            }
        }
    }
}

fn validate_dead_writes(
    request: &DagValidationRequest,
    stage_order: &BTreeMap<&'static str, usize>,
    report: &mut DagValidationReport,
) {
    let all_readers = readers_by_field(&request.stage_dags, stage_order);

    for stage_dag in &request.stage_dags {
        let reachability = compute_reachability(&stage_dag.nodes);
        let current_stage_index = stage_order.get(stage_dag.stage.as_str()).copied();

        for node in &stage_dag.nodes {
            for field in &node.ir_writes {
                let consumed = all_readers.get(field).is_some_and(|readers| {
                    readers.iter().any(|(reader_stage, reader_id)| {
                        match (
                            current_stage_index,
                            stage_order.get(reader_stage.as_str()).copied(),
                        ) {
                            (Some(writer_index), Some(reader_index))
                                if writer_index < reader_index =>
                            {
                                true
                            }
                            (Some(_), Some(_)) if reader_stage == &stage_dag.stage => {
                                can_reach(&reachability, &node.module_id, reader_id)
                            }
                            _ => false,
                        }
                    })
                });

                if !consumed {
                    report.push_warning(
                        DagValidationPass::DeadWrites,
                        SchedulerError::DeadWrite {
                            module: node.module_id.clone(),
                            field: field.clone(),
                        },
                    );
                }
            }
        }
    }
}

/// The IR root of an access path — everything before the first `.`.
///
/// `"PerimeterIR.infill-areas"` and `"PerimeterIR"` share the root
/// `"PerimeterIR"`; `"SliceIR.regions.polygons"` has root `"SliceIR"`.
fn ir_root(path: &str) -> &str {
    path.split_once('.').map_or(path, |(root, _)| root)
}

/// Whether a runtime read is covered by a module's declared `[ir-access].reads`.
///
/// Reads match at **root granularity**, deliberately asymmetric with writes.
///
/// Runtime read labels are field-qualified (`"PerimeterIR.infill-areas"`,
/// `"SliceIR.regions.polygons"`) and are emitted by the guest-view accessors in
/// `slicer-wasm-host`'s `host.rs`, not by the module body. The generated shim
/// `__slicer_adapt_perimeter_regions` (`crates/slicer-macros/src/lib.rs`) calls
/// *every* accessor on the view unconditionally when it materialises the SDK
/// view, so `runtime_reads` over-reports: a module that only touches
/// `infill_areas()` still records the whole `PerimeterIR.*` field set. Three
/// further wrinkles compound this — four fill fields (`sparse-infill-area`,
/// `top-solid-fill`, `bottom-solid-fill`, `bridge-areas`) are SliceIR-sourced
/// but carry `PerimeterIR.*` labels, `view.config()` is presently always `None`
/// yet still records `PerimeterIR.config`, and the label vocabulary is kebab-case
/// while manifests are authored against IR root names.
///
/// Exact-string matching against that set is therefore unsatisfiable by any
/// honest manifest: it forces authors to enumerate accessor labels they do not
/// control and did not ask for. Declaring the root is the meaningful contract,
/// and it is what `docs/01_system_architecture.md`'s Stage I/O Contract table is
/// written in terms of.
///
/// Writes keep exact matching (see the `runtime_writes` loop below): a write is
/// a mutation of a specific field, a module names the fields it commits, and
/// narrowing there is both achievable and load-bearing — `coarse_write_rejected_against_narrow_manifest`
/// in `crates/slicer-scheduler/tests/contract/core_module_ir_access_contract_tdd.rs`
/// pins that a declared `PerimeterIR.resolved-seam` must NOT authorise a coarse
/// `PerimeterIR` write.
fn read_is_declared(declared: &[String], runtime_path: &str) -> bool {
    let root = ir_root(runtime_path);
    declared
        .iter()
        .any(|declared_path| ir_root(declared_path) == root)
}

fn validate_undeclared_access(
    request: &DagValidationRequest,
    modules_by_id: &BTreeMap<ModuleId, &LoadedModule>,
    report: &mut DagValidationReport,
) {
    for audit in &request.access_audits {
        let Some(module) = modules_by_id.get(&audit.module_id) else {
            continue;
        };

        for path in &audit.runtime_reads {
            if !read_is_declared(&module.ir_reads, path) {
                report.push_error(
                    DagValidationPass::UndeclaredAccess,
                    SchedulerError::UndeclaredAccess {
                        module: module.id.clone(),
                        access: AccessKind::Read,
                        path: path.clone(),
                    },
                );
            }
        }

        for path in &audit.runtime_writes {
            if !module.ir_writes.contains(path) {
                report.push_error(
                    DagValidationPass::UndeclaredAccess,
                    SchedulerError::UndeclaredAccess {
                        module: module.id.clone(),
                        access: AccessKind::Write,
                        path: path.clone(),
                    },
                );
            }
        }
    }
}

fn validate_cross_stage_dependencies(
    modules: &[LoadedModule],
    modules_by_id: &BTreeMap<ModuleId, &LoadedModule>,
    stage_order: &BTreeMap<&'static str, usize>,
    report: &mut DagValidationReport,
) {
    for module in modules {
        let Some(module_index) = stage_order.get(module.stage.as_str()).copied() else {
            continue;
        };

        for required_module in &module.requires_modules {
            let Some(required) = modules_by_id.get(required_module) else {
                continue;
            };
            let Some(required_index) = stage_order.get(required.stage.as_str()).copied() else {
                continue;
            };

            if required_index > module_index {
                report.push_error(
                    DagValidationPass::CrossStageDependencyLegality,
                    SchedulerError::CrossStageDependency {
                        module: module.id.clone(),
                        requires: required.id.clone(),
                        module_stage: module.stage.clone(),
                        required_stage: required.stage.clone(),
                    },
                );
            }
        }
    }
}

fn validate_transitive_dependencies(
    modules: &[LoadedModule],
    modules_by_id: &BTreeMap<ModuleId, &LoadedModule>,
    stage_order: &BTreeMap<&'static str, usize>,
    report: &mut DagValidationReport,
) {
    for module in modules {
        let Some(module_index) = stage_order.get(module.stage.as_str()).copied() else {
            continue;
        };

        let mut queue: VecDeque<Vec<ModuleId>> = module
            .requires_modules
            .iter()
            .cloned()
            .map(|required| vec![module.id.clone(), required])
            .collect();
        let mut visited_edges = BTreeSet::new();

        while let Some(path) = queue.pop_front() {
            let Some(current_id) = path.last() else {
                continue;
            };
            if !visited_edges.insert(path.clone()) {
                continue;
            }

            let Some(current) = modules_by_id.get(current_id) else {
                continue;
            };
            let Some(current_index) = stage_order.get(current.stage.as_str()).copied() else {
                continue;
            };

            if current_index > module_index {
                report.push_error(
                    DagValidationPass::TransitiveDependencyLegality,
                    SchedulerError::TransitiveStageDependency {
                        module: module.id.clone(),
                        path: path.clone(),
                        module_stage: module.stage.clone(),
                        later_stage: current.stage.clone(),
                    },
                );
                break;
            }

            let mut next_ids = current.requires_modules.clone();
            next_ids.sort();
            for next_id in next_ids {
                if path.contains(&next_id) {
                    continue;
                }
                let mut next_path = path.clone();
                next_path.push(next_id);
                queue.push_back(next_path);
            }
        }
    }
}

fn stage_order_index() -> BTreeMap<&'static str, usize> {
    crate::stage_order::stage_order_index()
}

fn semver_lt(left: SemVer, right: SemVer) -> bool {
    (left.major, left.minor, left.patch) < (right.major, right.minor, right.patch)
}

fn compute_reachability(nodes: &[ModuleNode]) -> BTreeMap<ModuleId, BTreeSet<ModuleId>> {
    let adjacency: BTreeMap<ModuleId, Vec<ModuleId>> = nodes
        .iter()
        .map(|node| {
            (
                node.module_id.clone(),
                node.edges_to.iter().map(|e| e.to.clone()).collect(),
            )
        })
        .collect();
    let mut reachability = BTreeMap::new();

    for node in nodes {
        let mut visited = BTreeSet::new();
        let mut queue: VecDeque<ModuleId> = adjacency
            .get(&node.module_id)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .collect();

        while let Some(current) = queue.pop_front() {
            if !visited.insert(current.clone()) {
                continue;
            }
            if let Some(next_nodes) = adjacency.get(&current) {
                for next in next_nodes {
                    queue.push_back(next.clone());
                }
            }
        }

        reachability.insert(node.module_id.clone(), visited);
    }

    reachability
}

fn can_reach(
    reachability: &BTreeMap<ModuleId, BTreeSet<ModuleId>>,
    from: &ModuleId,
    to: &ModuleId,
) -> bool {
    reachability
        .get(from)
        .is_some_and(|reachable| reachable.contains(to))
}

fn shared_paths(left: &[String], right: &[String]) -> Vec<String> {
    let right_set: BTreeSet<_> = right.iter().cloned().collect();
    left.iter()
        .filter(|path| right_set.contains(*path))
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn writers_by_field(
    stage_dags: &[StageDag],
    stage_order: &BTreeMap<&'static str, usize>,
) -> BTreeMap<String, Vec<(StageId, ModuleId)>> {
    let mut writers = BTreeMap::new();

    for stage_dag in sorted_stage_dags(stage_dags, stage_order) {
        for node in &stage_dag.nodes {
            for field in &node.ir_writes {
                writers
                    .entry(field.clone())
                    .or_insert_with(Vec::new)
                    .push((stage_dag.stage.clone(), node.module_id.clone()));
            }
        }
    }

    writers
}

fn readers_by_field(
    stage_dags: &[StageDag],
    stage_order: &BTreeMap<&'static str, usize>,
) -> BTreeMap<String, Vec<(StageId, ModuleId)>> {
    let mut readers = BTreeMap::new();

    for stage_dag in sorted_stage_dags(stage_dags, stage_order) {
        for node in &stage_dag.nodes {
            for field in &node.ir_reads {
                readers
                    .entry(field.clone())
                    .or_insert_with(Vec::new)
                    .push((stage_dag.stage.clone(), node.module_id.clone()));
            }
        }
    }

    readers
}

fn sorted_stage_dags<'a>(
    stage_dags: &'a [StageDag],
    stage_order: &BTreeMap<&'static str, usize>,
) -> Vec<&'a StageDag> {
    let mut sorted: Vec<_> = stage_dags.iter().collect();
    sorted.sort_by_key(|stage_dag| {
        (
            stage_order
                .get(stage_dag.stage.as_str())
                .copied()
                .unwrap_or(usize::MAX),
            stage_dag.stage.clone(),
        )
    });
    sorted
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use slicer_ir::SemVer;

    use super::{DagValidationPass, DagValidationReport, DagValidationRequest, SchedulerError};
    use crate::manifest::{DiagnosticLevel, LoadedModuleBuilder};

    fn semver(major: u32, minor: u32, patch: u32) -> SemVer {
        SemVer {
            major,
            minor,
            patch,
        }
    }

    /// AC-N1 (packet 60): `Layer::SlicePostProcess` is retired, so a manifest
    /// declaring it must be rejected by stage-id validation with the typed
    /// `SchedulerError::UnknownStage`, not silently accepted.
    #[test]
    fn retired_layer_slice_postprocess_is_unknown_stage() {
        let module = LoadedModuleBuilder::new(
            "com.test.retired-slice-postprocess",
            semver(1, 0, 0),
            "Layer::SlicePostProcess",
            PathBuf::from("fixtures/retired-slice-postprocess.wasm"),
        )
        .min_host_version(semver(0, 1, 0))
        .min_ir_schema(semver(1, 0, 0))
        .max_ir_schema(semver(2, 0, 0))
        .layer_parallel_safe(true)
        .build();
        // exhaustive: test fixture names every request field it validates.
        let request = DagValidationRequest {
            modules: vec![module],
            stage_dags: Vec::new(),
            host_ir_schema_version: semver(1, 0, 0),
            host_version: semver(0, 1, 0),
            claim_holders: Vec::new(),
            access_audits: Vec::new(),
        };

        let mut report = DagValidationReport::default();
        super::validate_stage_ids(&request, &super::stage_order_index(), &mut report);

        let (pass, module, declared_stage) = report
            .errors
            .iter()
            .find_map(|diagnostic| match &diagnostic.detail {
                SchedulerError::UnknownStage {
                    module,
                    declared_stage,
                } => Some((diagnostic.pass, module.clone(), declared_stage.clone())),
                _ => None,
            })
            .expect("the retired stage id must be rejected as UnknownStage");
        assert_eq!(pass, DagValidationPass::StageIdValidation);
        assert_eq!(module, "com.test.retired-slice-postprocess");
        assert_eq!(declared_stage, "Layer::SlicePostProcess");
    }

    #[test]
    fn report_groups_errors_and_warnings_by_severity() {
        // Warnings-only contrast first: a report that carries only warnings
        // must still be valid. Without this leg the test cannot catch
        // `is_valid` treating warnings as fatal.
        let mut report = DagValidationReport::default();
        report.push_warning(
            DagValidationPass::DeadWrites,
            SchedulerError::NotImplemented,
        );

        assert!(
            report.is_valid(),
            "a warnings-only report must not block execution"
        );
        assert!(report.errors.is_empty());
        assert_eq!(report.warnings.len(), 1);

        // One error flips the report invalid.
        report.push_error(
            DagValidationPass::CycleDetection,
            SchedulerError::NotImplemented,
        );

        assert!(
            !report.is_valid(),
            "a report carrying an error must block execution"
        );
        assert_eq!(report.errors.len(), 1);
        assert_eq!(report.warnings.len(), 1);
        assert_eq!(report.errors[0].pass, DagValidationPass::CycleDetection);
        assert_eq!(report.errors[0].level, DiagnosticLevel::Error);
        assert_eq!(report.warnings[0].pass, DagValidationPass::DeadWrites);
        assert_eq!(report.warnings[0].level, DiagnosticLevel::Warning);
    }
}
