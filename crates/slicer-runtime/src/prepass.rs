//! PrePass execution contracts.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::sync::Arc;

pub use slicer_core::{
    FacetAnnotationRecord, FacetClassRecord, MeshAnalysisAuxiliary, PrepassStageOutput,
    SurfaceGroupRecord,
};
use slicer_ir::{ConfigKey, ConfigValue, ModuleId, ResolvedConfig, StageId, SupportPlanEntry};

/// Registry, scope stack, and machine/tool context required to expand
/// automatic config values and re-resolve a region's config for its layer.
///
/// Production entry points provide this authority. Compatibility entry points
/// omit it and therefore require their supplied configs to already be expanded.
#[derive(Clone, Copy)]
pub(crate) struct ConfigExpansionAuthority<'a> {
    pub(crate) registry: &'a slicer_config::ConfigSchemaRegistry,
    pub(crate) scoped: &'a slicer_config::ScopedConfig,
    pub(crate) expansion: &'a slicer_config::ExpansionContext,
    /// Host-computed tool/extruder topology (ADR-0075), when the caller
    /// resolved one. Region mapping re-resolves a covered target's extruder
    /// through it.
    pub(crate) topology: Option<&'a slicer_config::resolution::ToolTopology>,
    /// Host-computed topology plus the per-tool / per-extruder resolved configs
    /// the layer selection projects `config-view.for-tool` / `for-extruder`
    /// children from (ADR-0075).
    ///
    /// `None` leaves every selection on the single-tool machine with no child
    /// views, which is what a run with no two-tier authority must do.
    pub(crate) scoped_selection: Option<&'a slicer_wasm_host::selection::ScopedConfigSources>,
}

use crate::builtins::overhang_annotation_producer::{
    commit_overhang_annotation_builtin, OverhangAnnotationBuiltinError,
};
use crate::builtins::region_mapping_producer::{
    commit_region_mapping_builtin, RegionMappingBuiltinError,
};
use crate::instrumentation::{
    NoopInstrumentation, PipelineInstrumentation, StageInstrumentationGuard,
};
use crate::validation::ModuleAccessAudit;
use crate::{Blackboard, BlackboardError, BlackboardPrepassSlot, ExecutionPlan};
use slicer_core::algos::mesh_analysis::{execute_mesh_analysis, MeshAnalysisError};
use slicer_core::algos::support_geometry::SupportGeometryBuiltinError;
use slicer_wasm_host::{
    exact_z_query::ExactZQueryService,
    support_aggregation::{
        aggregate_support_plan_irs_degrading_with_attributed_diagnostics, SupportPlanProducer,
    },
    CompiledModuleLive, PrepassStageInput, PrepassStageRunner, WasmComponent, WasmInstancePool,
};

// PrepassStageRunner trait is now defined in slicer-wasm-host::traits and re-exported
// from slicer_runtime via the transitional re-exports block in lib.rs (P83 Step 4c+4d).
// The trait signature changed to take CompiledModuleLive<'_> + PrepassStageInput<'_>
// and return PrepassStageOutput (not a tuple with runtime_reads).

/// Structured prepass executor failures.
///
/// `Eq` is intentionally absent: variants carry sources such as
/// `RegionMappingBuiltinError` whose `RegionMappingError::Resolution` holds the
/// resolver's `ResolutionError`, which is `PartialEq` only.
#[derive(Debug, Clone, PartialEq)]
pub enum PrepassExecutionError {
    /// A stage started before one of its required prepass inputs existed.
    MissingRequiredPrepass {
        /// Stage that required the missing input.
        stage_id: StageId,
        /// Missing blackboard slot.
        slot: BlackboardPrepassSlot,
    },
    /// A module returned a fatal error.
    FatalModule {
        /// Stage being executed.
        stage_id: StageId,
        /// Module that failed.
        module_id: ModuleId,
        /// Stable human-readable detail.
        message: String,
    },
    /// A blackboard commit contract failed.
    Blackboard {
        /// Stage being committed.
        stage_id: StageId,
        /// Module whose commit failed.
        module_id: ModuleId,
        /// Underlying blackboard failure.
        source: BlackboardError,
    },
    /// The host-built-in `PrePass::MeshAnalysis` stage failed.
    MeshAnalysis {
        /// Underlying mesh-analysis failure.
        source: MeshAnalysisError,
    },
    /// The host-built-in `PrePass::RegionMapping` stage failed.
    RegionMapping {
        /// Underlying region-mapping failure.
        source: RegionMappingBuiltinError,
    },
    /// The host-built-in `PrePass::OverhangAnnotation` stage failed.
    OverhangAnnotation {
        /// Underlying overhang-annotation failure.
        source: OverhangAnnotationBuiltinError,
    },
    /// The host-built-in `PrePass::SupportGeometry` stage failed.
    SupportGeometry {
        /// Underlying support geometry failure.
        source: SupportGeometryBuiltinError,
    },
    /// The host-built-in `PrePass::Slice` stage failed.
    Slice {
        /// Underlying slice failure.
        source: slicer_core::algos::prepass_slice::LayerSliceError,
    },
    /// The host-built-in `PrePass::ShellClassification` stage failed.
    ShellClassification {
        /// Underlying shell-classification failure.
        source: crate::slice_postprocess_prepass::ShellClassificationError,
    },
    /// The host-built-in `PrePass::PaintSegmentation` stage (sub-step 15 / AC-14) failed.
    /// The source is stored as a message string because `PaintSegmentationError` does not
    /// implement `Clone + PartialEq + Eq` (required by the outer derive).
    PaintSegmentation {
        /// Human-readable description of the paint-segmentation failure.
        message: String,
    },
    /// Resolving an internally rebuilt scoped config failed.
    ConfigResolution {
        /// Scope whose overlay could not be resolved.
        scope: String,
        /// Stable resolver diagnostic.
        message: String,
    },
    /// Expanding a relative or sentinel automatic value failed.
    AutomaticValueExpansion {
        /// Scope whose merged config could not be expanded.
        scope: String,
        /// Diagnostic naming both the dependent key and its base key.
        message: String,
    },
}

impl fmt::Display for PrepassExecutionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingRequiredPrepass { stage_id, slot } => {
                write!(f, "stage {stage_id} requires committed prepass slot {slot}")
            }
            Self::FatalModule {
                stage_id,
                module_id,
                message,
            } => write!(
                f,
                "fatal prepass module failure in {stage_id} for {module_id}: {message}"
            ),
            Self::Blackboard {
                stage_id,
                module_id,
                source,
            } => write!(
                f,
                "blackboard commit failed in {stage_id} for {module_id}: {source}"
            ),
            Self::MeshAnalysis { source } => {
                write!(f, "built-in PrePass::MeshAnalysis failed: {source}")
            }
            Self::RegionMapping { source } => {
                write!(f, "built-in PrePass::RegionMapping failed: {source}")
            }
            Self::OverhangAnnotation { source } => {
                write!(f, "built-in PrePass::OverhangAnnotation failed: {source}")
            }
            Self::SupportGeometry { source } => {
                write!(f, "built-in PrePass::SupportGeometry failed: {source}")
            }
            Self::Slice { source } => {
                write!(f, "built-in PrePass::Slice failed: {source}")
            }
            Self::ShellClassification { source } => {
                write!(f, "built-in PrePass::ShellClassification failed: {source}")
            }
            Self::PaintSegmentation { message } => {
                write!(f, "built-in PrePass::PaintSegmentation failed: {message}")
            }
            Self::ConfigResolution { scope, message } => {
                write!(f, "config resolution failed for {scope}: {message}")
            }
            Self::AutomaticValueExpansion { scope, message } => {
                write!(f, "automatic value expansion failed for {scope}: {message}")
            }
        }
    }
}

impl std::error::Error for PrepassExecutionError {}

impl From<slicer_ir::PrepassRunnerError> for PrepassExecutionError {
    fn from(e: slicer_ir::PrepassRunnerError) -> Self {
        match e {
            slicer_ir::PrepassRunnerError::FatalModule {
                stage_id,
                module_id,
                message,
            } => Self::FatalModule {
                stage_id,
                module_id,
                message,
            },
            slicer_ir::PrepassRunnerError::Blackboard {
                stage_id,
                module_id,
                source,
            } => Self::Blackboard {
                stage_id,
                module_id,
                source,
            },
        }
    }
}

/// Executes the sequential Tier 1 prepass pipeline.
///
/// Returns collected runtime access audits for all user modules that executed.
/// Host built-ins (MeshAnalysis, RegionMapping) are not audited as they are
/// not subject to the module access contract.
pub fn execute_prepass(
    plan: &ExecutionPlan,
    blackboard: &mut Blackboard,
    runner: &dyn PrepassStageRunner,
    wasm_handles: &HashMap<
        ModuleId,
        (
            Arc<WasmInstancePool>,
            Option<Arc<WasmComponent>>,
            Option<slicer_sdk::native::NativeStageEntry>,
        ),
    >,
) -> Result<Vec<ModuleAccessAudit>, PrepassExecutionError> {
    execute_prepass_with_instrumentation(
        plan,
        blackboard,
        runner,
        &NoopInstrumentation,
        wasm_handles,
    )
}

/// Instrumented variant of [`execute_prepass`] that brackets each stage and
/// module dispatch via `instrumentation`. Identical semantics to
/// `execute_prepass` when `&NoopInstrumentation` is passed.
pub fn execute_prepass_with_instrumentation(
    plan: &ExecutionPlan,
    blackboard: &mut Blackboard,
    runner: &dyn PrepassStageRunner,
    instrumentation: &(dyn PipelineInstrumentation + Sync),
    wasm_handles: &HashMap<
        ModuleId,
        (
            Arc<WasmInstancePool>,
            Option<Arc<WasmComponent>>,
            Option<slicer_sdk::native::NativeStageEntry>,
        ),
    >,
) -> Result<Vec<ModuleAccessAudit>, PrepassExecutionError> {
    execute_prepass_with_instrumentation_collecting(
        plan,
        blackboard,
        runner,
        instrumentation,
        wasm_handles,
        None,
    )
}

fn execute_prepass_with_instrumentation_collecting(
    plan: &ExecutionPlan,
    blackboard: &mut Blackboard,
    runner: &dyn PrepassStageRunner,
    instrumentation: &(dyn PipelineInstrumentation + Sync),
    wasm_handles: &HashMap<
        ModuleId,
        (
            Arc<WasmInstancePool>,
            Option<Arc<WasmComponent>>,
            Option<slicer_sdk::native::NativeStageEntry>,
        ),
    >,
    mut harvested_plan_entries: Option<&mut Vec<SupportPlanEntry>>,
) -> Result<Vec<ModuleAccessAudit>, PrepassExecutionError> {
    let mut audits = Vec::new();

    for stage in &plan.prepass_stages {
        ensure_stage_prerequisites(&stage.stage_id, blackboard)?;
        let mut support_plans = Vec::new();
        // Kept index-parallel with `support_plans`: element `i` is the audit
        // that belongs to the module which produced `support_plans[i]`, so an
        // aggregate diagnostic attributed to plan `i` lands on the audit of
        // the module actually at fault. `None` means that module produced no
        // audit, in which case the diagnostic must stay unattributed rather
        // than be pinned on some other module.
        let mut support_plan_audits: Vec<Option<usize>> = Vec::new();
        // Also index-parallel with `support_plans`: the manifest identity of
        // the module that wrote plan `i`. Support-region ownership is a
        // declared property checked at the merge point, so the aggregate needs
        // the producing module's id and claims, not just the plan contents.
        let mut support_plan_producers: Vec<SupportPlanProducer> = Vec::new();

        instrumentation.on_stage_start(&stage.stage_id, None);
        for module in &stage.modules {
            instrumentation.on_module_start(&stage.stage_id, None, module.module_id());
            // Build IR-typed borrow structs for the new slicer-wasm-host trait boundary.
            let (instance_pool, wasm_component, native_entry) = wasm_handles
                .get(module.module_id().as_str())
                .map(|(p, c, e)| (Arc::clone(p), c.clone(), *e))
                .unwrap_or_else(|| (WasmInstancePool::placeholder(), None, None));
            let mut live_module = CompiledModuleLive::new(
                module.module_id(),
                instance_pool,
                wasm_component,
                module.claims(),
                Arc::clone(module.config_view()),
            );
            if let Some(entry) = native_entry {
                live_module = live_module.with_native_entry(entry);
            }
            let input = PrepassStageInput {
                mesh: std::sync::Arc::clone(blackboard.mesh()),
                layer_plan: blackboard.layer_plan().cloned(),
                slice_ir: blackboard.slice_ir().cloned(),
                region_map: blackboard.region_map().cloned(),
                support_analysis: blackboard.support_analysis().cloned(),
                support_geometry: blackboard.support_geometry().cloned(),
                _phantom: std::marker::PhantomData,
            };
            let run_result = runner.run_stage(&stage.stage_id, &live_module, input);
            // Fuel/scope marks (ADR-0055), drained before `on_module_end` so
            // `--profile-verbose` still has this call's fold to attach to the
            // `module_complete` that `on_module_end` emits.
            instrumentation.on_module_profile(
                &stage.stage_id,
                None,
                module.module_id(),
                &runner.last_profile_marks(),
                runner.last_call_fuel(),
            );
            instrumentation.on_module_end(&stage.stage_id, None, module.module_id(), 0, 0);
            // Map PrepassRunnerError → PrepassExecutionError via the From impl.
            let output = match run_result {
                Ok(o) => o,
                Err(e) => {
                    instrumentation.on_module_error(
                        &stage.stage_id,
                        None,
                        module.module_id(),
                        &e.to_string(),
                        true,
                    );
                    instrumentation.on_stage_end(&stage.stage_id, None);
                    return Err(PrepassExecutionError::from(e));
                }
            };
            let runtime_reads: Vec<String> = runner.last_runtime_reads();
            let batch_calls: Vec<(String, u32)> = runner.last_batch_calls();
            let mut diagnostics: Vec<slicer_ir::Diagnostic> = runner.last_diagnostics();
            // Drain module log messages (already forwarded to the human `log`
            // facade inside the dispatcher; this clears the thread-local stash)
            // and forward each onto the structured stream as a `module_log`
            // event.
            for (level, message) in runner.last_log_messages() {
                instrumentation.on_module_log(
                    &stage.stage_id,
                    None,
                    module.module_id(),
                    &level,
                    &message,
                );
            }

            // Determine IR path before committing (output is moved into commit).
            let ir_path = ir_path_for_prepass_output(&output);

            let support_plan_output = matches!(
                (stage.stage_id.as_str(), &output),
                (
                    "PrePass::SupportGeometry",
                    PrepassStageOutput::SupportPlan(_)
                )
            );
            if support_plan_output {
                let PrepassStageOutput::SupportPlan(plan) = output else {
                    unreachable!("matched support plan output")
                };
                // Usually the only reference: take it instead of deep-copying.
                support_plans.push(Arc::unwrap_or_clone(plan));
                support_plan_audits.push(None);
                support_plan_producers.push(SupportPlanProducer {
                    module_id: module.module_id().to_string(),
                    claims: module.claims().to_vec(),
                });
            } else if let Err(e) = commit_stage_output(
                &stage.stage_id,
                module.module_id(),
                blackboard,
                output,
                &mut diagnostics,
            ) {
                instrumentation.on_module_error(
                    &stage.stage_id,
                    None,
                    module.module_id(),
                    &e.to_string(),
                    true,
                );
                instrumentation.on_stage_end(&stage.stage_id, None);
                return Err(e);
            }

            // Record runtime audit if the module produced output.
            // Always record the audit when there is a runtime_reads vector,
            // even if the output is None (read-performing modules that produce
            // no IR output still have their reads audited).
            if let Some(ir_path) = ir_path {
                let audit_index = audits.len();
                audits.push(ModuleAccessAudit {
                    module_id: module.module_id().to_owned(),
                    runtime_reads,
                    runtime_writes: vec![ir_path],
                    batch_calls,
                    diagnostics,
                });
                if support_plan_output {
                    if let Some(slot) = support_plan_audits.last_mut() {
                        *slot = Some(audit_index);
                    }
                }
            } else if !runtime_reads.is_empty() || !batch_calls.is_empty() {
                // Module performed reads but produced no output — still record audit.
                audits.push(ModuleAccessAudit {
                    module_id: module.module_id().to_owned(),
                    runtime_reads,
                    runtime_writes: Vec::new(),
                    batch_calls,
                    diagnostics,
                });
            }
        }
        if !support_plans.is_empty() {
            if let Some(entries) = harvested_plan_entries.as_deref_mut() {
                entries.extend(
                    support_plans
                        .iter()
                        .flat_map(|support_plan| support_plan.entries.iter().cloned()),
                );
            }
            // Serve the print planes the support analysis already sliced from
            // this blackboard's mesh instead of slicing them again (see
            // `ExactZQueryService::with_print_plane_occupancy` for why the
            // result is identical); every other plane is sliced as before.
            let exact_z = match (blackboard.support_analysis(), blackboard.slice_ir()) {
                (Some(analysis), Some(slices)) => ExactZQueryService::with_print_plane_occupancy(
                    Arc::clone(blackboard.mesh()),
                    Arc::clone(analysis),
                    slices,
                ),
                _ => ExactZQueryService::new(Arc::clone(blackboard.mesh())),
            };
            // Degrading policy: two families claiming one
            // `(layer, object, region)` is a planner defect, but it must not
            // discard every other retained entry and abort the prepass. The
            // first-arriving family keeps the region and the loser is reported
            // as a non-fatal 1202 diagnostic on the family writer's audit.
            let (plan, diagnostics) =
                aggregate_support_plan_irs_degrading_with_attributed_diagnostics(
                    support_plans,
                    support_plan_producers,
                    &exact_z,
                    blackboard.support_analysis().map(Arc::as_ref),
                );
            let aggregation_module = ModuleId::from("host:support_plan_aggregation");
            // The aggregate is a host-owned stage result, but its diagnostics
            // are per-family. Attach each one to the audit of the module that
            // produced the offending plan.
            //
            // This used to extend the LAST family writer's audit with the
            // whole flat vector, and `emit_host_support_diagnostics`
            // (slicer-runtime `run.rs`) names `audit.module_id` in the
            // resulting `module_error` event. So a traditional-planner
            // `NoRoute` decline (code 1201) was reported against
            // `com.core.tree-support-planner` -- a module whose sources do not
            // contain `NoRoute` at all. Two debugging sessions were spent in
            // the wrong crate because of it.
            //
            // Unattributable diagnostics go onto a host audit rather than onto
            // an arbitrary module: "the host said so" is honest, naming the
            // wrong module is not.
            let mut host_audit_index: Option<usize> = None;
            for entry in diagnostics {
                let target = entry
                    .plan_index
                    .and_then(|index| support_plan_audits.get(index).copied().flatten());
                let target = match target {
                    Some(index) => index,
                    None => *host_audit_index.get_or_insert_with(|| {
                        audits.push(ModuleAccessAudit {
                            module_id: aggregation_module.clone(),
                            runtime_reads: Vec::new(),
                            runtime_writes: Vec::new(),
                            batch_calls: Vec::new(),
                            diagnostics: Vec::new(),
                        });
                        audits.len() - 1
                    }),
                };
                audits[target].diagnostics.push(entry.diagnostic);
            }
            if let Err(e) = commit_stage_output(
                &stage.stage_id,
                &aggregation_module,
                blackboard,
                PrepassStageOutput::SupportPlan(Arc::new(plan)),
                &mut Vec::new(),
            ) {
                instrumentation.on_stage_end(&stage.stage_id, None);
                return Err(e);
            }
        }
        instrumentation.on_stage_end(&stage.stage_id, None);
    }

    Ok(audits)
}

/// Maps a prepass stage output variant to the canonical IR field path written.
fn ir_path_for_prepass_output(output: &PrepassStageOutput) -> Option<String> {
    match output {
        PrepassStageOutput::None => None,
        PrepassStageOutput::SurfaceClassification(_) => {
            Some(String::from("SurfaceClassificationIR"))
        }
        PrepassStageOutput::LayerPlan(_) => Some(String::from("LayerPlanIR")),
        PrepassStageOutput::SeamPlan(_) => Some(String::from("SeamPlanIR")),
        PrepassStageOutput::SupportPlan(_) => Some(String::from("SupportPlanIR")),
        PrepassStageOutput::RegionMap(_) => Some(String::from("RegionMapIR")),
        PrepassStageOutput::SupportGeometry(_) => Some(String::from("SupportGeometryIR")),
        // MeshAnalysisAuxiliary is auxiliary data, not a primary IR commit.
        PrepassStageOutput::MeshAnalysisAuxiliary(_) => None,
        // Both slice-mutator stages rewrite the committed SliceIR (packet 60, D2).
        PrepassStageOutput::SlicePostProcess { .. } => Some(String::from("SliceIR")),
    }
}

/// Run the host-built-in [`PrePass::MeshAnalysis`](execute_mesh_analysis)
/// stage and then [`execute_prepass`].
///
/// This is the prepass entry-point used by the real pipeline (docs/04
/// §Full Lifecycle — prepass block): the built-in commits
/// `SurfaceClassificationIR` into the blackboard before any user prepass
/// module runs. If a caller has already committed a surface
/// classification (e.g. an earlier integration test pre-seeded one) the
/// built-in step is skipped so commits remain exactly-once.
///
/// Returns collected runtime access audits from user prepass modules.
/// Host built-ins (MeshAnalysis, RegionMapping) are not audited as they are
/// not subject to the module access contract.
///
/// This is the backwards-compatible public entry point. It delegates to
/// [`execute_prepass_with_builtins_configured`] with empty per-object configs and
/// a default global config, which preserves the existing behaviour for all callers
/// that do not yet supply resolved configs (e.g. test helpers).
pub fn execute_prepass_with_builtins(
    plan: &ExecutionPlan,
    blackboard: &mut Blackboard,
    runner: &dyn PrepassStageRunner,
    wasm_handles: &HashMap<
        ModuleId,
        (
            Arc<WasmInstancePool>,
            Option<Arc<WasmComponent>>,
            Option<slicer_sdk::native::NativeStageEntry>,
        ),
    >,
) -> Result<Vec<ModuleAccessAudit>, PrepassExecutionError> {
    let empty_resolved: BTreeMap<String, ResolvedConfig> = BTreeMap::new();
    let default_resolved = ResolvedConfig::default();
    let empty_raw: HashMap<ConfigKey, ConfigValue> = HashMap::new();
    let empty_bounds = crate::ConfigBoundsIndex::empty();
    execute_prepass_with_builtins_configured(
        plan,
        blackboard,
        runner,
        &empty_resolved,
        &default_resolved,
        &empty_raw,
        &empty_bounds,
        wasm_handles,
    )
}

/// Like [`execute_prepass_with_builtins`] but threads per-object resolved configs
/// into the RegionMapping built-in so region plans carry live config values.
///
/// This compatibility entry point assumes supplied configs are already expanded.
/// Production callers use the crate-private authority-bearing variant below.
pub fn execute_prepass_with_builtins_configured(
    plan: &ExecutionPlan,
    blackboard: &mut Blackboard,
    runner: &dyn PrepassStageRunner,
    resolved_configs: &BTreeMap<String, ResolvedConfig>,
    default_resolved_config: &ResolvedConfig,
    raw_config_source: &HashMap<ConfigKey, ConfigValue>,
    bounds: &crate::ConfigBoundsIndex,
    wasm_handles: &HashMap<
        ModuleId,
        (
            Arc<WasmInstancePool>,
            Option<Arc<WasmComponent>>,
            Option<slicer_sdk::native::NativeStageEntry>,
        ),
    >,
) -> Result<Vec<ModuleAccessAudit>, PrepassExecutionError> {
    execute_prepass_with_builtins_configured_instr_authority(
        plan,
        blackboard,
        runner,
        resolved_configs,
        default_resolved_config,
        raw_config_source,
        bounds,
        &NoopInstrumentation,
        wasm_handles,
        None,
    )
}

/// Production configured-prepass path with automatic-value expansion authority.
pub(crate) fn execute_prepass_with_builtins_configured_authority(
    plan: &ExecutionPlan,
    blackboard: &mut Blackboard,
    runner: &dyn PrepassStageRunner,
    resolved_configs: &BTreeMap<String, ResolvedConfig>,
    default_resolved_config: &ResolvedConfig,
    raw_config_source: &HashMap<ConfigKey, ConfigValue>,
    bounds: &crate::ConfigBoundsIndex,
    wasm_handles: &HashMap<
        ModuleId,
        (
            Arc<WasmInstancePool>,
            Option<Arc<WasmComponent>>,
            Option<slicer_sdk::native::NativeStageEntry>,
        ),
    >,
    expansion_authority: ConfigExpansionAuthority<'_>,
) -> Result<Vec<ModuleAccessAudit>, PrepassExecutionError> {
    execute_prepass_with_builtins_configured_instr_authority(
        plan,
        blackboard,
        runner,
        resolved_configs,
        default_resolved_config,
        raw_config_source,
        bounds,
        &NoopInstrumentation,
        wasm_handles,
        Some(expansion_authority),
    )
}

/// Executes the configured prepass while exposing support entries harvested before
/// host aggregation so tests can observe invariant 15 per-region planner emission (packet-236).
pub fn execute_prepass_with_builtins_configured_collecting(
    plan: &ExecutionPlan,
    blackboard: &mut Blackboard,
    runner: &dyn PrepassStageRunner,
    resolved_configs: &BTreeMap<String, ResolvedConfig>,
    default_resolved_config: &ResolvedConfig,
    raw_config_source: &HashMap<ConfigKey, ConfigValue>,
    bounds: &crate::ConfigBoundsIndex,
    wasm_handles: &HashMap<
        ModuleId,
        (
            Arc<WasmInstancePool>,
            Option<Arc<WasmComponent>>,
            Option<slicer_sdk::native::NativeStageEntry>,
        ),
    >,
) -> Result<(Vec<ModuleAccessAudit>, Vec<SupportPlanEntry>), PrepassExecutionError> {
    let mut harvested = Vec::new();
    let audits = execute_prepass_with_builtins_configured_instr_collecting(
        plan,
        blackboard,
        runner,
        resolved_configs,
        default_resolved_config,
        raw_config_source,
        bounds,
        &NoopInstrumentation,
        wasm_handles,
        Some(&mut harvested),
        None,
    )?;
    Ok((audits, harvested))
}

/// Instrumented version of [`execute_prepass_with_builtins_configured`] that
/// brackets each prepass stage and module (including host built-ins) via
/// `instrumentation`.
///
/// Made `pub` (rather than `pub(crate)`) so integration tests can observe the
/// host built-ins' stage-order trace (e.g. asserting `PrePass::
/// OverhangAnnotation` runs strictly after `PrePass::MeshAnalysis` /
/// `PrePass::LayerPlanning`) without needing the full `pipeline::run_pipeline*`
/// stack. See `crates/slicer-runtime/tests/executor/
/// prepass_overhang_annotation_stage_order_tdd.rs`.
pub fn execute_prepass_with_builtins_configured_instr(
    plan: &ExecutionPlan,
    blackboard: &mut Blackboard,
    runner: &dyn PrepassStageRunner,
    resolved_configs: &BTreeMap<String, ResolvedConfig>,
    default_resolved_config: &ResolvedConfig,
    raw_config_source: &HashMap<ConfigKey, ConfigValue>,
    bounds: &crate::ConfigBoundsIndex,
    instrumentation: &(dyn PipelineInstrumentation + Sync),
    wasm_handles: &HashMap<
        ModuleId,
        (
            Arc<WasmInstancePool>,
            Option<Arc<WasmComponent>>,
            Option<slicer_sdk::native::NativeStageEntry>,
        ),
    >,
) -> Result<Vec<ModuleAccessAudit>, PrepassExecutionError> {
    execute_prepass_with_builtins_configured_instr_authority(
        plan,
        blackboard,
        runner,
        resolved_configs,
        default_resolved_config,
        raw_config_source,
        bounds,
        instrumentation,
        wasm_handles,
        None,
    )
}

pub(crate) fn execute_prepass_with_builtins_configured_instr_authority(
    plan: &ExecutionPlan,
    blackboard: &mut Blackboard,
    runner: &dyn PrepassStageRunner,
    resolved_configs: &BTreeMap<String, ResolvedConfig>,
    default_resolved_config: &ResolvedConfig,
    raw_config_source: &HashMap<ConfigKey, ConfigValue>,
    bounds: &crate::ConfigBoundsIndex,
    instrumentation: &(dyn PipelineInstrumentation + Sync),
    wasm_handles: &HashMap<
        ModuleId,
        (
            Arc<WasmInstancePool>,
            Option<Arc<WasmComponent>>,
            Option<slicer_sdk::native::NativeStageEntry>,
        ),
    >,
    expansion_authority: Option<ConfigExpansionAuthority<'_>>,
) -> Result<Vec<ModuleAccessAudit>, PrepassExecutionError> {
    execute_prepass_with_builtins_configured_instr_collecting(
        plan,
        blackboard,
        runner,
        resolved_configs,
        default_resolved_config,
        raw_config_source,
        bounds,
        instrumentation,
        wasm_handles,
        None,
        expansion_authority,
    )
}

fn execute_prepass_with_builtins_configured_instr_collecting(
    plan: &ExecutionPlan,
    blackboard: &mut Blackboard,
    runner: &dyn PrepassStageRunner,
    resolved_configs: &BTreeMap<String, ResolvedConfig>,
    default_resolved_config: &ResolvedConfig,
    raw_config_source: &HashMap<ConfigKey, ConfigValue>,
    _bounds: &crate::ConfigBoundsIndex,
    instrumentation: &(dyn PipelineInstrumentation + Sync),
    wasm_handles: &HashMap<
        ModuleId,
        (
            Arc<WasmInstancePool>,
            Option<Arc<WasmComponent>>,
            Option<slicer_sdk::native::NativeStageEntry>,
        ),
    >,
    harvested_plan_entries: Option<&mut Vec<SupportPlanEntry>>,
    expansion_authority: Option<ConfigExpansionAuthority<'_>>,
) -> Result<Vec<ModuleAccessAudit>, PrepassExecutionError> {
    let region_authority = expansion_authority.map(|authority| {
        slicer_core::algos::region_mapping::RegionResolutionAuthority {
            registry: authority.registry,
            scoped: authority.scoped,
            expansion: authority.expansion,
            topology: authority.topology,
        }
    });
    run_builtin_stage(
        blackboard,
        instrumentation,
        "PrePass::MeshAnalysis",
        "host:mesh_analysis",
        |bb| bb.surface_classification().is_none(),
        |bb| {
            let ir = execute_mesh_analysis(bb.mesh().as_ref())
                .map_err(|source| PrepassExecutionError::MeshAnalysis { source })?;
            bb.commit_surface_classification(std::sync::Arc::new(ir))
                .map_err(|source| PrepassExecutionError::Blackboard {
                    stage_id: "PrePass::MeshAnalysis".to_string(),
                    module_id: "host:mesh_analysis".to_string(),
                    source,
                })
        },
    )?;
    // PrePass::SupportGeometry moved to the post-RegionMapping / post-Slice
    // phase below, since it now depends on SliceIR (Commit 4 will consume real
    // slice polygons via collect_polygons_at_z; Commit 2 keeps the stub).
    /// Select runtime-pre-resolved per-semantic configs for region-map metadata.
    fn build_paint_semantic_configs(
        blackboard: &Blackboard,
        resolved_configs: &BTreeMap<String, ResolvedConfig>,
    ) -> BTreeMap<slicer_ir::PaintSemantic, ResolvedConfig> {
        use crate::run::RESOLVED_PAINT_PREFIX;
        use slicer_ir::PaintSemantic;

        fn semantic_name(semantic: &PaintSemantic) -> &str {
            match semantic {
                PaintSemantic::Material => "material",
                PaintSemantic::FuzzySkin => "fuzzy_skin",
                PaintSemantic::SupportEnforcer => "support_enforcer",
                PaintSemantic::SupportBlocker => "support_blocker",
                PaintSemantic::Custom(name) => name,
            }
        }

        let mesh = blackboard.mesh();
        let mut present: Vec<PaintSemantic> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut record = |sem: PaintSemantic, present: &mut Vec<PaintSemantic>| {
            if seen.insert(format!("{sem:?}")) {
                present.push(sem);
            }
        };
        for obj in &mesh.objects {
            if let Some(pd) = &obj.paint_data {
                for layer in &pd.layers {
                    let has_any =
                        layer.facet_values.iter().any(|v| v.is_some()) || !layer.strokes.is_empty();
                    if has_any {
                        record(layer.semantic.clone(), &mut present);
                    }
                }
            }
            for mv in &obj.modifier_volumes {
                match mv.kind() {
                    slicer_ir::ModifierKind::ParameterModifier
                    | slicer_ir::ModifierKind::NegativePart => {}
                    slicer_ir::ModifierKind::SupportEnforcer => {
                        record(PaintSemantic::SupportEnforcer, &mut present)
                    }
                    slicer_ir::ModifierKind::SupportBlocker => {
                        record(PaintSemantic::SupportBlocker, &mut present)
                    }
                }
            }
        }
        present
            .into_iter()
            .filter_map(|semantic| {
                let mut key = RESOLVED_PAINT_PREFIX.to_owned();
                key.push_str(semantic_name(&semantic));
                resolved_configs
                    .get(&key)
                    .cloned()
                    .map(|config| (semantic, config))
            })
            .collect()
    }

    // Region-mapping runs after `PrePass::LayerPlanning` (user-or-none),
    // per the canonical `STAGE_ORDER` (docs/04_host_scheduler.md). The host
    // built-in fallbacks honor the guard-based fallback contract there.
    //
    // Phase-1: early stages that don't require RegionMap. The two slice-mutator
    // stages are excluded explicitly: `SliceTransform` runs inside the built-in
    // sequence after `PrePass::Slice`, and `SlicePostProcess` runs last.
    let early_stages: Vec<_> = plan
        .prepass_stages
        .iter()
        .filter(|s| {
            !is_slice_mutator_stage_id(&s.stage_id) && !stage_requires_region_map(&s.stage_id)
        })
        .collect();
    let mut audits = Vec::new();
    if !early_stages.is_empty() {
        let early_plan = ExecutionPlan {
            prepass_stages: early_stages.into_iter().cloned().collect(),
            ..plan.clone()
        };
        audits = execute_prepass_with_instrumentation(
            &early_plan,
            blackboard,
            runner,
            instrumentation,
            wasm_handles,
        )?;
    }
    // Region-mapping: needs LayerPlan; resolves per-paint-semantic config overlays
    // into RegionPlan.paint_overrides.
    //
    // `build_paint_semantic_configs` is computed *outside* the instrument
    // bracket (as it was before this refactor): it reads — never mutates — the
    // blackboard, so its placement cannot affect the byte snapshot, but keeping
    // it out of the bracket preserves the stage's wall-clock attribution exactly.
    let region_mapping_should_run =
        blackboard.layer_plan().is_some() && blackboard.region_map().is_none();
    let region_mapping_configs = if region_mapping_should_run {
        let expanded_default = default_resolved_config.clone();
        let expanded_objects = resolved_configs.clone();
        let paint_semantic_configs = build_paint_semantic_configs(blackboard, resolved_configs);
        Some((expanded_objects, expanded_default, paint_semantic_configs))
    } else {
        None
    };
    run_builtin_stage(
        blackboard,
        instrumentation,
        "PrePass::RegionMapping",
        "host:region_mapping",
        |_bb| region_mapping_should_run,
        |bb| {
            let (expanded_objects, expanded_default, paint_semantic_configs) =
                region_mapping_configs
                    .as_ref()
                    .expect("computed whenever region_mapping_should_run is true");
            commit_region_mapping_builtin(
                plan,
                bb,
                expanded_objects,
                expanded_default,
                paint_semantic_configs,
                region_authority,
            )
            .map_err(|source| PrepassExecutionError::RegionMapping { source })
        },
    )?;
    // PrePass::Slice — host built-in. Runs once RegionMap is committed
    // (needs per-region slice_closing_radius / shell counts via RegionPlan).
    run_builtin_stage(
        blackboard,
        instrumentation,
        "PrePass::Slice",
        "host:slice",
        |bb| bb.slice_ir().is_none() && bb.layer_plan().is_some() && bb.region_map().is_some(),
        |bb| {
            crate::builtins::prepass_slice_producer::commit_slice_builtin(bb)
                .map_err(|source| PrepassExecutionError::Slice { source })
        },
    )?;
    // PrePass::SliceTransform modules run on the just-sliced geometry, before
    // any whole-print consumer derives overhangs, shells or support from it.
    audits.extend(run_slice_mutator_stage(
        plan,
        "PrePass::SliceTransform",
        blackboard,
        runner,
        instrumentation,
        wasm_handles,
    )?);
    // PrePass::OverhangAnnotation — host built-in. Runs strictly AFTER Slice:
    // it derives each object's unsupported area from the committed SliceIR by
    // diffing consecutive-layer footprints (OrcaSlicer's
    // `detect_overhangs_for_lift`, `PrintObject.cpp:880-908`), never re-slicing
    // the mesh. Merges per-object `annotate_overhangs` output into a
    // replacement `SurfaceClassificationIR` via `replace_surface_classification`
    // for layer-tier consumers (perimeters, fuzzy-skin, infill).
    run_builtin_stage(
        blackboard,
        instrumentation,
        "PrePass::OverhangAnnotation",
        "host:overhang_annotation",
        |bb| {
            bb.slice_ir().is_some()
                && bb.layer_plan().is_some()
                && bb.surface_classification().is_some()
        },
        |bb| {
            commit_overhang_annotation_builtin(bb, raw_config_source)
                .map_err(|source| PrepassExecutionError::OverhangAnnotation { source })
        },
    )?;
    // PrePass::ShellClassification — host built-in. Refines the freshly
    // committed SliceIR with top_shell_index / bottom_shell_index and
    // polygon-precise top_solid_fill / bottom_solid_fill via the two-pass
    // OrcaSlicer algorithm.
    run_builtin_stage(
        blackboard,
        instrumentation,
        "PrePass::ShellClassification",
        "host:shell_classification",
        |bb| bb.slice_ir().is_some() && bb.region_map().is_some(),
        |bb| {
            crate::slice_postprocess_prepass::commit_shell_classification_builtin(bb)
                .map_err(|source| PrepassExecutionError::ShellClassification { source })
        },
    )?;
    // PrePass::PaintSegmentation — host built-in (sub-step 15 / AC-14).
    // Runs AFTER ShellClassification (needs annotated SliceIR) and BEFORE
    // SupportGeometry (support geometry reads the colour-resolved SliceIR).
    // Requires: slice_ir + region_map. Writes back via replace_slice_ir.
    run_builtin_stage(
        blackboard,
        instrumentation,
        "PrePass::PaintSegmentation",
        "host:paint_segmentation",
        |bb| bb.slice_ir().is_some() && bb.region_map().is_some(),
        |bb| {
            let mesh = bb.mesh().clone();
            let slice_ir = bb.slice_ir().expect("guarded by should_run").clone();
            let region_map = bb.region_map().expect("guarded by should_run").clone();
            let new_slice_ir = slicer_core::algos::paint_segmentation::execute_paint_segmentation(
                Arc::clone(&mesh),
                slice_ir,
                region_map,
            )
            .map_err(|e| PrepassExecutionError::PaintSegmentation {
                message: format!("{e:?}"),
            })?;
            let mut split_slices = new_slice_ir.as_ref().clone();
            for slice in &mut split_slices {
                crate::region_partition::split_modifier_sub_regions_for_prepass(
                    slice,
                    mesh.as_ref(),
                )
                .map_err(|message| PrepassExecutionError::PaintSegmentation { message })?;
            }
            // Modifier entries are derived before geometry exists, so the
            // region-map seam can provision all possible child configs. After
            // segmentation, retain only children that were actually
            // materialized with non-empty geometry; this prevents disjoint or
            // priority-shadowed modifiers from reaching support-family
            // dispatch as phantom active regions.
            if let Some(layer_plan) = bb.layer_plan().cloned() {
                let mut filtered_plan = (*layer_plan).clone();
                for layer in &mut filtered_plan.global_layers {
                    layer.active_regions.retain(|active| {
                        !slicer_ir::is_modifier_namespace_id(active.region_id)
                            || split_slices.iter().any(|slice| {
                                slice.global_layer_index == layer.index
                                    && slice.regions.iter().any(|region| {
                                        region.object_id == active.object_id
                                            && region.region_id == active.region_id
                                            && !region.polygons.is_empty()
                                    })
                            })
                    });
                }
                bb.replace_layer_plan(Arc::new(filtered_plan))
                    .map_err(|source| PrepassExecutionError::Blackboard {
                        stage_id: "PrePass::PaintSegmentation".to_string(),
                        module_id: "host:paint_segmentation".to_string(),
                        source,
                    })?;
            }
            bb.replace_slice_ir(Arc::new(split_slices))
                .map_err(|source| PrepassExecutionError::Blackboard {
                    stage_id: "PrePass::PaintSegmentation".to_string(),
                    module_id: "host:paint_segmentation".to_string(),
                    source,
                })
        },
    )?;
    // PrePass::SupportAnalysis — host built-in. Runs strictly AFTER Slice (it
    // derives candidates from committed SliceIR polygons) and BEFORE
    // SupportGeometry, matching the declared `STAGE_ORDER` position as closely
    // as the runtime flow allows.
    run_builtin_stage(
        blackboard,
        instrumentation,
        "PrePass::SupportAnalysis",
        "host:support_analysis",
        |bb| bb.support_analysis().is_none() && bb.slice_ir().is_some(),
        |bb| {
            crate::builtins::support_analysis_producer::commit_support_analysis_builtin(
                bb,
                default_resolved_config,
            )
            .map_err(|source| PrepassExecutionError::Blackboard {
                stage_id: "PrePass::SupportAnalysis".to_string(),
                module_id: "host:support_analysis".to_string(),
                source,
            })
        },
    )?;
    // PrePass::SupportGeometry — host built-in. Moved from the pre-RegionMap
    // position so it can consume SliceIR (Commit 4 will replace the
    // collect_polygons_at_z stub with real SliceIR reads). For Commit 2,
    // SupportGeometry still uses the stub; the relocation is structural.
    run_builtin_stage(
        blackboard,
        instrumentation,
        "PrePass::SupportGeometry",
        "host:support_geometry",
        |bb| {
            bb.support_geometry().is_none() && bb.layer_plan().is_some() && bb.slice_ir().is_some()
        },
        |bb| {
            crate::builtins::support_geometry_producer::commit_support_geometry_builtin(bb)
                .map_err(|source| PrepassExecutionError::SupportGeometry { source })
        },
    )?;
    // Phase-2: late stages that require RegionMap. The two slice-mutator
    // stages are excluded: SliceTransform ran inside the built-in sequence and
    // SlicePostProcess runs after this batch.
    let late_stages: Vec<_> = plan
        .prepass_stages
        .iter()
        .filter(|s| {
            !is_slice_mutator_stage_id(&s.stage_id) && stage_requires_region_map(&s.stage_id)
        })
        .collect();
    if !late_stages.is_empty() {
        let late_plan = ExecutionPlan {
            prepass_stages: late_stages.into_iter().cloned().collect(),
            ..plan.clone()
        };
        let late_audits = execute_prepass_with_instrumentation_collecting(
            &late_plan,
            blackboard,
            runner,
            instrumentation,
            wasm_handles,
            harvested_plan_entries,
        )?;
        audits.extend(late_audits);
    }
    // PrePass::SlicePostProcess modules run last: only Tier-2 consumers see
    // their mutations.
    audits.extend(run_slice_mutator_stage(
        plan,
        "PrePass::SlicePostProcess",
        blackboard,
        runner,
        instrumentation,
        wasm_handles,
    )?);
    Ok(audits)
}

fn is_slice_mutator_stage_id(stage_id: &str) -> bool {
    matches!(
        stage_id,
        "PrePass::SliceTransform" | "PrePass::SlicePostProcess"
    )
}

/// Run the modules of one named `PrePass::SliceTransform` /
/// `PrePass::SlicePostProcess` stage through the existing per-stage loop.
///
/// The loop already brackets instrumentation, builds `PrepassStageInput`,
/// records audits and calls `commit_stage_output` after every module (so
/// module N+1 sees module N's commit). Selecting the stage's compiled bucket
/// and delegating keeps that single implementation authoritative.
fn run_slice_mutator_stage(
    plan: &ExecutionPlan,
    stage_id: &'static str,
    blackboard: &mut Blackboard,
    runner: &dyn PrepassStageRunner,
    instrumentation: &(dyn PipelineInstrumentation + Sync),
    wasm_handles: &HashMap<
        ModuleId,
        (
            Arc<WasmInstancePool>,
            Option<Arc<WasmComponent>>,
            Option<slicer_sdk::native::NativeStageEntry>,
        ),
    >,
) -> Result<Vec<ModuleAccessAudit>, PrepassExecutionError> {
    let stages: Vec<_> = plan
        .prepass_stages
        .iter()
        .filter(|stage| stage.stage_id == stage_id)
        .cloned()
        .collect();
    if stages.is_empty() {
        return Ok(Vec::new());
    }
    let stage_plan = ExecutionPlan {
        prepass_stages: stages,
        ..plan.clone()
    };
    execute_prepass_with_instrumentation_collecting(
        &stage_plan,
        blackboard,
        runner,
        instrumentation,
        wasm_handles,
        None,
    )
}

/// Run one host-built-in prepass stage behind the shared instrument bracket.
///
/// Owns the uniform bracket the six built-ins previously hand-rolled:
/// the `should_run` produce-guard, the `estimated_size` byte snapshot, and the
/// [`StageInstrumentationGuard`] start/finish pair. The stage's own work — and
/// its blackboard commit — lives in `execute`. Commit stays **in-stage**: the
/// built-ins commit inside their own functions (`commit_slice_ir`,
/// `replace_slice_ir`, `commit_region_map`, …), so they are deliberately not
/// routed through [`commit_stage_output`] (which serves the guest path). See
/// ADR-0001: `replace_slice_ir` has no `PrepassStageOutput` shape, so a single
/// commit path is infeasible.
///
/// On an `Err` from `execute`, `guard` is dropped without `finish`, matching the
/// prior inline behaviour (the `Drop` path emits `on_module_end`/`on_stage_end`
/// but no bytes event).
fn run_builtin_stage(
    blackboard: &mut Blackboard,
    instrumentation: &(dyn PipelineInstrumentation + Sync),
    stage_id: &'static str,
    module_id: &'static str,
    should_run: impl FnOnce(&Blackboard) -> bool,
    execute: impl FnOnce(&mut Blackboard) -> Result<(), PrepassExecutionError>,
) -> Result<(), PrepassExecutionError> {
    if should_run(blackboard) {
        let before = blackboard.estimated_size();
        let guard =
            StageInstrumentationGuard::start(instrumentation, stage_id, None, module_id, before);
        // Attribute this built-in's native `slicer_core::polygon_ops` marks to
        // `module_id` (ADR-0055). Built-ins run one at a time here, and any
        // rayon fan-out inside `execute` is nested within this bracket, so a
        // single owner is both sufficient and correct. Costs one relaxed atomic
        // load when profiling is off.
        let _native_owner = crate::profiling_report::NativeOwnerGuard::new(module_id);
        execute(blackboard)?;
        guard.finish(blackboard.estimated_size());
    }
    Ok(())
}

/// Ensures all prerequisite IR artifacts are present on the blackboard
/// before a prepass stage is executed.
pub fn ensure_stage_prerequisites(
    stage_id: &StageId,
    blackboard: &Blackboard,
) -> Result<(), PrepassExecutionError> {
    for &slot in required_slots(stage_id) {
        let present = match slot {
            BlackboardPrepassSlot::SurfaceClassification => {
                blackboard.surface_classification().is_some()
            }
            BlackboardPrepassSlot::LayerPlan => blackboard.layer_plan().is_some(),
            BlackboardPrepassSlot::RegionMap => blackboard.region_map().is_some(),
            BlackboardPrepassSlot::SeamPlan => blackboard.seam_plan().is_some(),
            BlackboardPrepassSlot::SupportPlan => blackboard.support_plan().is_some(),
            BlackboardPrepassSlot::SliceIR => blackboard.slice_ir().is_some(),
            BlackboardPrepassSlot::SupportGeometry => blackboard.support_geometry().is_some(),
            BlackboardPrepassSlot::SupportAnalysis => blackboard.support_analysis().is_some(),
        };

        if !present {
            return Err(PrepassExecutionError::MissingRequiredPrepass {
                stage_id: stage_id.clone(),
                slot,
            });
        }
    }

    Ok(())
}

fn required_slots(stage_id: &StageId) -> &'static [BlackboardPrepassSlot] {
    match stage_id.as_str() {
        "PrePass::MeshAnalysis" => &[],
        "PrePass::LayerPlanning" => &[BlackboardPrepassSlot::SurfaceClassification],
        "PrePass::OverhangAnnotation" => &[
            BlackboardPrepassSlot::SurfaceClassification,
            BlackboardPrepassSlot::LayerPlan,
        ],
        "PrePass::SeamPlanning" => &[
            BlackboardPrepassSlot::LayerPlan,
            BlackboardPrepassSlot::SliceIR,
            BlackboardPrepassSlot::RegionMap,
        ],
        "PrePass::SupportGeometry" => &[
            BlackboardPrepassSlot::SurfaceClassification,
            BlackboardPrepassSlot::LayerPlan,
            BlackboardPrepassSlot::RegionMap,
            BlackboardPrepassSlot::SliceIR,
            BlackboardPrepassSlot::SupportGeometry,
        ],
        "PrePass::SupportAnalysis" => &[BlackboardPrepassSlot::SliceIR],
        "PrePass::SliceTransform" | "PrePass::SlicePostProcess" => &[
            BlackboardPrepassSlot::LayerPlan,
            BlackboardPrepassSlot::RegionMap,
            BlackboardPrepassSlot::SliceIR,
        ],
        "PrePass::RegionMapping" => &[BlackboardPrepassSlot::LayerPlan],
        // Host-only built-ins. `PrePass::Slice` does NOT self-list (it writes
        // SliceIR; no user-module satisfaction path exists). `PrePass::ShellClassification`
        // lists SliceIR among its reads.
        "PrePass::Slice" => &[
            BlackboardPrepassSlot::SurfaceClassification,
            BlackboardPrepassSlot::LayerPlan,
            BlackboardPrepassSlot::RegionMap,
        ],
        "PrePass::ShellClassification" => &[
            BlackboardPrepassSlot::SurfaceClassification,
            BlackboardPrepassSlot::LayerPlan,
            BlackboardPrepassSlot::RegionMap,
            BlackboardPrepassSlot::SliceIR,
        ],
        _ => &[],
    }
}

/// Returns true if a stage requires RegionMap as a prerequisite.
/// Used to split execution into early (pre-RegionMapping) and late (post-RegionMapping) phases.
fn stage_requires_region_map(stage_id: &StageId) -> bool {
    required_slots(stage_id).contains(&BlackboardPrepassSlot::RegionMap)
}

fn commit_stage_output(
    stage_id: &StageId,
    module_id: &ModuleId,
    blackboard: &mut Blackboard,
    output: PrepassStageOutput,
    diagnostics: &mut Vec<slicer_ir::Diagnostic>,
) -> Result<(), PrepassExecutionError> {
    if let PrepassStageOutput::SlicePostProcess {
        polygon_updates,
        path_z_updates,
        uncompensated_updates,
    } = output
    {
        let stage = match stage_id.as_str() {
            "PrePass::SliceTransform" => {
                crate::slice_postprocess_commit::SliceMutatorStage::SliceTransform
            }
            "PrePass::SlicePostProcess" => {
                crate::slice_postprocess_commit::SliceMutatorStage::SlicePostProcess
            }
            other => {
                return Err(PrepassExecutionError::FatalModule {
                    stage_id: stage_id.clone(),
                    module_id: module_id.clone(),
                    message: format!("slice-postprocess-output is not valid on stage '{other}'"),
                });
            }
        };
        return match crate::slice_postprocess_commit::apply_slice_mutator_output(
            blackboard,
            stage,
            polygon_updates,
            path_z_updates,
            uncompensated_updates,
        ) {
            Ok(commit_diagnostics) => {
                diagnostics.extend(commit_diagnostics);
                Ok(())
            }
            Err(error) => Err(PrepassExecutionError::FatalModule {
                stage_id: stage_id.clone(),
                module_id: module_id.clone(),
                message: error.to_string(),
            }),
        };
    }
    let result = match output {
        PrepassStageOutput::SlicePostProcess { .. } => unreachable!("handled above"),
        PrepassStageOutput::None => Ok(()),
        PrepassStageOutput::SurfaceClassification(ir) => {
            blackboard.commit_surface_classification(ir)
        }
        PrepassStageOutput::LayerPlan(ir) => blackboard.commit_layer_plan(ir),
        PrepassStageOutput::SeamPlan(ir) => blackboard.commit_seam_plan(ir),
        PrepassStageOutput::SupportPlan(ir) => blackboard.commit_support_plan(ir),
        PrepassStageOutput::RegionMap(ir) => blackboard.commit_region_map(ir),
        PrepassStageOutput::SupportGeometry(ir) => blackboard.commit_support_geometry(ir),
        // Mesh-analysis auxiliary pushes are surfaced for observability
        // but do not commit to the blackboard. The production
        // SurfaceClassificationIR slot is still owned by the host
        // built-in (`mesh_analysis::execute_mesh_analysis`); letting a
        // guest overwrite it here would require a conflict-resolution
        // design that is deliberately out of scope for STEP G.
        PrepassStageOutput::MeshAnalysisAuxiliary(_) => Ok(()),
    };

    result.map_err(|source| PrepassExecutionError::Blackboard {
        stage_id: stage_id.clone(),
        module_id: module_id.clone(),
        source,
    })
}
