//! Live-path (wasmtime-backed) execution plan building and module loading.
//!
//! These functions live here — in slicer-wasm-host — because they directly
//! construct `WasmEngine`, `WasmComponent`, and `WasmInstancePool` handles.
//! The pure-scheduling types (`CompiledModuleStatic`, `ExecutionPlan`, etc.)
//! live in `slicer-scheduler`, which has no wasmtime dependency.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use slicer_config::{
    assemble_registry, ConfigIngestionError, ConfigIngestor, ConfigSchemaRegistry, HostChannels,
    IngestionOutcome, LayerRangeInput, LayerRangeLoadError, ModuleDeclaration, RegistryLoadError,
    RegistryWarning,
};
use slicer_ir::{
    ConfigKey, ConfigValue, GlobalLayer, ModuleId, RegionKey, RegionPlan, ResolvedConfig, StageId,
};
use slicer_sdk::native::NativeStageEntry;

use slicer_scheduler::dag::{build_intra_stage_dag, Producer};
use slicer_scheduler::execution_plan::{
    bind_module_config_view, build_execution_plan, dedup_same_claim_modules_with_selectors,
    validate_support_family_pairing, ExecutionModuleBinding, ExecutionPlan, ExecutionPlanError,
    ExecutionPlanRequest, SortedStageModules, FUZZY_SKIN_NOISE_TYPE_CONFIG_KEY,
    SPIRAL_MODE_CONFIG_KEY, STAGE_ORDER, SUPPORT_FAMILY_CONFIG_KEY, SUPPORT_GENERATOR_CONFIG_KEY,
    WALL_GENERATOR_CONFIG_KEY,
};
use slicer_scheduler::manifest::{
    load_modules_from_roots_with_integrated, LoadDiagnostic, LoadError, LoadedModule,
};
use slicer_scheduler::topology::topological_sort;
use slicer_scheduler::validation::SchedulerError;
use slicer_scheduler::{
    effective_disabled_modules, global_effective_claim_holders, legacy_conflict_warnings,
    parse_claim_holders, parse_disabled_modules, region_overridden_claim_ids,
    seed_default_claim_holders, validate_disabled_modules, IntegratedModuleRegistration,
    ModuleLifecycleError, ModuleProvenance,
};

use crate::instance::{WasmComponent, WasmEngine};
use crate::pool::{
    build_wasm_instance_pool, InstancePoolError, WasmArtifactMetadata, WasmInstancePool,
};

/// Read a boolean selector value from the raw ingested delta.
fn selector_bool(value: &ConfigValue) -> Option<bool> {
    match value {
        ConfigValue::Bool(value) => Some(*value),
        ConfigValue::Int(0) => Some(false),
        ConfigValue::Int(1) => Some(true),
        ConfigValue::String(text) => slicer_ir::slice_ir::cli_bool_spelling(text),
        _ => None,
    }
}

/// Runtime bindings for one loaded module, minus its `ConfigView`.
///
/// Used by [`build_live_execution_plan`] to build per-module bindings
/// whose `Arc<ConfigView>` is ALWAYS synthesised through
/// [`slicer_scheduler::execution_plan::bind_module_config_view`] — modules can't supply
/// a hand-rolled `ConfigView` on this path, so the declared-read invariant is upheld
/// by construction.
#[derive(Debug, Clone)]
pub struct LiveModuleBinding {
    /// Loaded manifest/module metadata.
    pub module: LoadedModule,
    /// Planned WASM instance pool for the module.
    pub instance_pool: Arc<WasmInstancePool>,
    /// Compiled WASM component for runtime instantiation (optional for
    /// fixtures that don't exercise dispatch).
    pub wasm_component: Option<Arc<WasmComponent>>,
    /// Native entry point for an integrated module, when registered.
    pub native_entry: Option<NativeStageEntry>,
}

/// Build the immutable `ExecutionPlan` used by the live host/runtime path.
///
/// For every `LiveModuleBinding`, the per-module `Arc<ConfigView>` is
/// synthesised via [`bind_module_config_view`] against `resolved` — the
/// fully resolved `ResolvedConfig` whose `to_config_map` is the single
/// source of truth for every module view (packet config-scope-resolution
/// Step 4a).
pub fn build_live_execution_plan(
    sorted_stages: Vec<SortedStageModules>,
    modules: Vec<LiveModuleBinding>,
    resolved: &ResolvedConfig,
    scoped: Option<&slicer_ir::ScopedConfigTiers>,
    global_layers: Arc<Vec<GlobalLayer>>,
    region_plans: Arc<HashMap<RegionKey, RegionPlan>>,
    diagnostics: &mut Vec<LoadDiagnostic>,
) -> Result<ExecutionPlan, ExecutionPlanError> {
    let module_bindings: Vec<ExecutionModuleBinding> = modules
        .into_iter()
        .map(|b| {
            // ADR-0075: a module's own bound view carries its declared-key
            // projection of the per-tool / per-extruder tier plus the topology,
            // so every leg (not only Layer, which also holds a
            // `LayerSelection`) can answer `config-view.for-tool` and
            // `host-services.tool-count` exactly. `with_scoped_tiers` projects
            // each child through the *declared* list the bound view was built
            // with, not through the keys that survived the root filter.
            let base = bind_module_config_view(&b.module, resolved);
            let config_view = match scoped {
                Some(tiers) => Arc::new(base.with_scoped_tiers(tiers)),
                None => base,
            };
            ExecutionModuleBinding {
                module: b.module,
                config_view,
            }
        })
        .collect();

    build_execution_plan(
        &ExecutionPlanRequest {
            sorted_stages,
            module_bindings,
            global_layers,
            region_plans,
        },
        diagnostics,
    )
}

/// Aggregated output of [`load_live_modules_for_plan`] ready to feed into
/// [`build_live_execution_plan`].
#[derive(Debug)]
pub struct LiveModuleLoadOutput {
    /// Per-module runtime bindings (one per discovered module, in the
    /// deterministic order produced by manifest discovery).
    pub bindings: Vec<LiveModuleBinding>,
    /// Canonical per-stage module order (topologically sorted within
    /// each stage, stages emitted in `STAGE_ORDER`).
    pub sorted_stages: Vec<SortedStageModules>,
    /// Non-fatal discovery diagnostics surfaced by `load_modules_from_roots`.
    pub diagnostics: Vec<LoadDiagnostic>,
    /// The shared [`WasmEngine`] used to compile all module components.
    ///
    /// Callers that need to instantiate compiled components at runtime
    /// (e.g. [`WasmRuntimeDispatcher`]) must use this same engine; creating
    /// a second engine would produce a different `wasmtime::Engine` instance
    /// and `wasmtime::Store::new` would reject components compiled by a
    /// different engine.
    pub engine: Arc<WasmEngine>,
}

/// Manifest-first live-loading result, including the single typed ingestion
/// outcome retained by runtime composition roots.
#[derive(Debug)]
pub struct ManifestFirstLiveLoadOutput {
    /// Loaded, claim-selected modules ready for execution-plan construction.
    pub live: LiveModuleLoadOutput,
    /// Registry-typed authored configuration and non-fatal ingestion warnings.
    pub ingestion: IngestionOutcome,
    /// The manifest-first config schema registry the ingestion typed against.
    ///
    /// Assembled from every discovered module's manifest, before claim dedup
    /// drops modules from dispatch, so resolution sees the same key set the
    /// ingestion did: a claim-losing module's keys stay declared and
    /// resolvable even though the module itself does not run.
    pub registry: ConfigSchemaRegistry,
    /// Opaque non-fatal diagnostics produced while reconciling declarations.
    pub registry_warnings: Vec<RegistryWarning>,
    /// Complete discovered catalog before disabled filtering and claim dedup.
    /// Runtime regional validation uses this to name disabled claim winners.
    pub discovered_modules: Vec<LoadedModule>,
    /// Explicit request/config disabled IDs (excluding default-disabled rows).
    pub disabled_modules: BTreeSet<String>,
}

/// Structured failure for live module loading on the production path.
#[derive(Debug)]
pub enum LiveModuleLoadError {
    /// Manifest discovery/ingestion failed fatally.
    Load(LoadError),
    /// A loaded module requires a module that was skipped during ingestion
    /// (packet 09 step 3, AC-2) and no valid lower-tier/integrated copy of
    /// that id loaded: a skip is only tolerable when nothing loaded names the
    /// skipped id in `compatibility.requires`, or a copy of the id loaded.
    SkippedRequiredModule {
        /// The skipped module's id.
        module_id: ModuleId,
        /// Sorted ids of the loaded modules that require it.
        required_by: Vec<ModuleId>,
        /// The ingestion failure that caused the skip.
        reason: LoadError,
    },
    /// Loaded config declarations could not be reconciled into one registry.
    Registry(RegistryLoadError),
    /// An authored config value could not be ingested according to the registry.
    ConfigIngestion(ConfigIngestionError),
    /// A selection-key-resolved claim rejected its selector value (for example
    /// an unrecognised `fuzzy_skin_noise_type`).
    ClaimSelection(slicer_scheduler::ClaimSelectionError),
    /// Authored layer ranges could not be ingested according to the registry.
    LayerRangeIngestion(LayerRangeLoadError),
    /// Support planner and renderer family claims do not form pairs.
    SupportFamilyPairing(slicer_scheduler::SupportFamilyPairingError),
    /// Generic module lifecycle validation failed closed.
    ModuleLifecycle(Vec<ModuleLifecycleError>),
    /// A stage's intra-stage DAG could not be built.
    Dag(SchedulerError),
    /// A stage's module set could not be topologically sorted (cycle).
    Cycle {
        /// Stage that carried the unresolved cycle.
        stage_id: StageId,
        /// Remaining module IDs that could not be ordered.
        unsorted: Vec<ModuleId>,
    },
    /// WASM instance pool planning rejected a module.
    InstancePool(InstancePoolError),
    /// A module's WASM artifact could not be loaded for live dispatch.
    Component {
        /// Module ID whose artifact could not be loaded.
        module_id: String,
        /// Human-readable cause of the artifact load failure.
        cause: String,
    },
    /// An integrated module has no registered native entry for its stage.
    NativeEntry {
        /// Module ID whose native entry is missing.
        module_id: String,
        /// Stage family that requires the entry.
        stage_id: String,
    },
}

impl std::fmt::Display for LiveModuleLoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Load(e) => write!(f, "module discovery failed: {e:?}"),
            Self::SkippedRequiredModule {
                module_id,
                required_by,
                reason,
            } => {
                let requirers = required_by
                    .iter()
                    .map(|id| format!("'{id}'"))
                    .collect::<Vec<_>>()
                    .join(", ");
                write!(
                    f,
                    "module '{module_id}' was skipped during manifest ingestion but is required by {requirers}: {}: {}",
                    reason.path.display(),
                    reason.message
                )
            }
            Self::Registry(e) => write!(f, "config registry assembly failed: {e}"),
            Self::ConfigIngestion(e) => write!(f, "config ingestion failed: {e}"),
            Self::ClaimSelection(e) => write!(f, "claim selection failed: {e}"),
            Self::LayerRangeIngestion(e) => write!(f, "layer range ingestion failed: {e}"),
            Self::SupportFamilyPairing(e) => write!(f, "{e}"),
            Self::ModuleLifecycle(errors) => {
                let messages = errors
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("; ");
                write!(f, "module lifecycle validation failed: {messages}")
            }
            Self::Dag(e) => write!(f, "intra-stage DAG construction failed: {e:?}"),
            Self::Cycle { stage_id, unsorted } => write!(
                f,
                "stage '{stage_id}' contains a dependency cycle; unsorted modules: {unsorted:?}"
            ),
            Self::InstancePool(e) => write!(f, "instance pool planning failed: {e:?}"),
            Self::Component { module_id, cause } => {
                write!(
                    f,
                    "module '{module_id}' WASM component load failed: {cause}"
                )
            }
            Self::NativeEntry {
                module_id,
                stage_id,
            } => write!(
                f,
                "integrated module '{module_id}' has no native entry for stage '{stage_id}'"
            ),
        }
    }
}

impl std::error::Error for LiveModuleLoadError {}

impl From<LoadError> for LiveModuleLoadError {
    fn from(e: LoadError) -> Self {
        Self::Load(e)
    }
}
impl From<RegistryLoadError> for LiveModuleLoadError {
    fn from(e: RegistryLoadError) -> Self {
        Self::Registry(e)
    }
}
impl From<ConfigIngestionError> for LiveModuleLoadError {
    fn from(e: ConfigIngestionError) -> Self {
        Self::ConfigIngestion(e)
    }
}
impl From<SchedulerError> for LiveModuleLoadError {
    fn from(e: SchedulerError) -> Self {
        Self::Dag(e)
    }
}
impl From<InstancePoolError> for LiveModuleLoadError {
    fn from(e: InstancePoolError) -> Self {
        Self::InstancePool(e)
    }
}
impl From<SchedulerError> for Box<LiveModuleLoadError> {
    fn from(e: SchedulerError) -> Self {
        Box::new(LiveModuleLoadError::Dag(e))
    }
}
impl From<LoadError> for Box<LiveModuleLoadError> {
    fn from(e: LoadError) -> Self {
        Box::new(LiveModuleLoadError::Load(e))
    }
}

/// Discover all modules under `search_roots`, plan their WASM instance
/// pools, and produce canonical `STAGE_ORDER`-sorted bindings ready to
/// feed [`build_live_execution_plan`].
///
/// `host_parallelism` controls the pool size for `layer-parallel-safe`
/// modules; other modules use a serialised pool of size 1 per
/// `build_wasm_instance_pool`.
///
/// Equivalent to [`load_live_modules_for_plan_with_config`] with an empty
/// config source — the `perimeter-generator` claim (contested by
/// `com.core.classic-perimeters` / `com.core.arachne-perimeters`) resolves to
/// `DEFAULT_WALL_GENERATOR` (`"classic"`) rather than alphabetical order.
/// Callers that need to honor a user's `wall_generator` config (i.e. the
/// production `run_slice` path) MUST use
/// [`load_live_modules_for_plan_with_config`] instead.
pub fn load_live_modules_for_plan(
    search_roots: &[PathBuf],
    host_parallelism: usize,
) -> Result<LiveModuleLoadOutput, Box<LiveModuleLoadError>> {
    load_live_modules_for_plan_with_config(search_roots, host_parallelism, &HashMap::new())
}

/// Same as [`load_live_modules_for_plan`], except the `perimeter-generator`
/// claim collision between `com.core.classic-perimeters` and
/// `com.core.arachne-perimeters` is resolved by the `wall_generator` key in
/// `config_source` (`"classic"` | `"arachne"`, default `"classic"` when
/// absent — see `slicer_scheduler::execution_plan::WALL_GENERATOR_CONFIG_KEY`
/// / `DEFAULT_WALL_GENERATOR`) instead of alphabetical module-id order.
///
/// This is the entry point the production `run_slice` path
/// (`crates/slicer-runtime/src/run.rs`) uses so a user's config can express
/// intent; see docs/04 §2 "Global claim conflicts" and packet 112 Step 10 for
/// the production defect this closes (the two-arg `load_live_modules_for_plan`
/// silently selected `arachne-perimeters` — alphabetically first — with no
/// config input, and `incompatible-with` never fired because dedup runs
/// before `validate_startup_dag`).
pub fn load_live_modules_for_plan_with_config(
    search_roots: &[PathBuf],
    host_parallelism: usize,
    config_source: &HashMap<ConfigKey, ConfigValue>,
) -> Result<LiveModuleLoadOutput, Box<LiveModuleLoadError>> {
    load_live_modules_for_plan_profiled(search_roots, host_parallelism, config_source, false)
}

/// Same as [`load_live_modules_for_plan_with_config`], plus control over
/// whether the shared [`WasmEngine`] meters fuel (ADR-0055).
///
/// `profile` is the single switch that turns fuel-based module profiling on for
/// a whole run. It reaches the guest by two routes, both derived from this one
/// engine: `wasmtime::Config::consume_fuel` (so `store.get_fuel()` returns a
/// real reading) and `WasmEngine::profiling_enabled`, which
/// `WasmRuntimeDispatcher`'s store constructor copies onto every
/// `HostExecutionContext` as the answer to the WIT `profile-enabled` query.
/// Because both come from the engine, there is no second place a caller could
/// forget to flip.
///
/// Kept as a separate entry point rather than a fourth parameter on
/// [`load_live_modules_for_plan_with_config`] so the dozens of existing call
/// sites — none of which profile — stay untouched.
pub fn load_live_modules_for_plan_profiled(
    search_roots: &[PathBuf],
    host_parallelism: usize,
    config_source: &HashMap<ConfigKey, ConfigValue>,
    profile: bool,
) -> Result<LiveModuleLoadOutput, Box<LiveModuleLoadError>> {
    load_live_modules_for_plan_with_integrated(
        search_roots,
        host_parallelism,
        config_source,
        &[],
        profile,
        &[],
        &[],
    )
}

/// Same as [`load_live_modules_for_plan_profiled`], plus integrated-module
/// registrations (ADR-0056): embedded-manifest modules with no on-disk
/// `.wasm`, forming search tier 5 beneath the four search-path tiers.
///
/// Integrated modules flow through the identical ingestion/claims/DAG
/// pipeline; the only difference on this path is that a module whose
/// [`ModuleProvenance`] is `Integrated` skips component compilation — its
/// [`LiveModuleBinding`] gets `wasm_component: None` and
/// `compile_module_component` is never attempted for it (there is no `.wasm`
/// artifact to read).
///
/// Kept as a separate entry point rather than a fifth parameter on
/// [`load_live_modules_for_plan_profiled`] so existing call sites — none of
/// which register integrated modules — stay untouched.
pub fn load_live_modules_for_plan_with_integrated(
    search_roots: &[PathBuf],
    host_parallelism: usize,
    config_source: &HashMap<ConfigKey, ConfigValue>,
    layer_ranges: &[LayerRangeInput],
    profile: bool,
    integrated: &[IntegratedModuleRegistration],
    native_entries: &[(ModuleId, NativeStageEntry)],
) -> Result<LiveModuleLoadOutput, Box<LiveModuleLoadError>> {
    load_live_modules_for_plan_manifest_first(
        search_roots,
        host_parallelism,
        config_source,
        layer_ranges,
        profile,
        integrated,
        native_entries,
    )
    .map(|output| output.live)
}

/// Discover manifests before assembling their config registry, ingest authored
/// config once, select claims from typed values, and prepare live bindings.
///
/// Unlike the compatibility loader entry points, this composition-root seam
/// returns the typed ingestion result and opaque registry warnings alongside
/// the live module output so callers can retain them through plan binding and
/// config resolution.
///
/// When `layer_ranges` is non-empty, its typed world-Z ranges are ingested
/// through the same registry immediately after the flat config; a denied,
/// invalid, or conflicting range fails the load loudly instead of being
/// dropped.
///
/// Fail-closed rule (packet 09 step 3): after the scan returns, a skipped
/// module whose id a loaded module names in `compatibility.requires` fails
/// the load with [`LiveModuleLoadError::SkippedRequiredModule`] naming both,
/// so an operator can fix the TOML from the message alone — unless a valid
/// lower-tier or integrated copy of that same id loaded into `report.modules`,
/// in which case the slice proceeds and the skipped copy stays an `Error`
/// diagnostic on the report. The rule deliberately does not escalate an
/// unrequired skip — it stays an `Error` diagnostic on the report — and
/// integrated (tier-5) failures never reach this check because they are fatal
/// upstream in the scan itself.
pub fn load_live_modules_for_plan_manifest_first(
    search_roots: &[PathBuf],
    host_parallelism: usize,
    config_source: &HashMap<ConfigKey, ConfigValue>,
    layer_ranges: &[LayerRangeInput],
    profile: bool,
    integrated: &[IntegratedModuleRegistration],
    native_entries: &[(ModuleId, NativeStageEntry)],
) -> Result<ManifestFirstLiveLoadOutput, Box<LiveModuleLoadError>> {
    // Manifest discovery is deliberately independent of authored config.
    let mut report = load_modules_from_roots_with_integrated(search_roots, integrated)?;

    // Fail closed only when a loaded module names a skipped one in
    // `compatibility.requires` (packet 09 step 3, AC-2/AC-N2). Skips whose
    // manifest never named itself (`module_id: None`) cannot be required by
    // name and stay diagnostics only; an unrequired skip never escalates.
    let mut skipped_required: Vec<(ModuleId, Vec<ModuleId>, LoadError)> = Vec::new();
    for skip in &report.skipped {
        let Some(skip_id) = skip.module_id.clone() else {
            continue;
        };
        // A malformed higher-tier user copy of a module must not abort the
        // slice when a valid lower-tier or integrated copy with the same id
        // loaded; the skip's Error diagnostic remains on the report.
        if report.modules.iter().any(|m| m.id() == skip_id.as_str()) {
            continue;
        }
        let mut required_by: Vec<ModuleId> = report
            .modules
            .iter()
            .filter(|m| m.requires_modules().iter().any(|r| r == &skip_id))
            .map(|m| m.id().to_owned())
            .collect();
        if required_by.is_empty() {
            continue;
        }
        required_by.sort();
        skipped_required.push((skip_id, required_by, skip.reason.clone()));
    }
    // Deterministic: the first failure ordered by the skipped module id.
    skipped_required.sort_by(|a, b| a.0.cmp(&b.0));
    if let Some((module_id, required_by, reason)) = skipped_required.into_iter().next() {
        return Err(Box::new(LiveModuleLoadError::SkippedRequiredModule {
            module_id,
            required_by,
            reason,
        }));
    }

    let declarations = report
        .modules
        .iter()
        .map(|module| ModuleDeclaration {
            module_id: module.id().to_owned(),
            schema: module.config_schema().clone(),
            claim_exclusive_group: None,
        })
        .collect::<Vec<_>>();
    let assembly = assemble_registry(&declarations, &HostChannels::from_live())
        .map_err(|error| Box::new(LiveModuleLoadError::Registry(error)))?;
    let mut ingestor = ConfigIngestor::tolerant(&assembly.registry);
    ingestor
        .ingest_flat(config_source)
        .map_err(|error| Box::new(LiveModuleLoadError::ConfigIngestion(error)))?;
    if !layer_ranges.is_empty() {
        ingestor
            .ingest_layer_ranges(layer_ranges)
            .map_err(|error| Box::new(LiveModuleLoadError::LayerRangeIngestion(error)))?;
    }
    let mut ingestion = ingestor.finish();

    // Generic lifecycle resolution runs against the complete discovered
    // catalog, before disabled filtering or legacy claim dedup can hide the
    // evidence needed for a fail-closed diagnostic.
    let disabled_modules = parse_disabled_modules(
        config_source.get(slicer_ir::resolved_config::DISABLED_MODULES_CONFIG_KEY),
    );
    let active_claim_holders = global_effective_claim_holders(&ingestion.scoped)
        .map_err(|error| Box::new(LiveModuleLoadError::ModuleLifecycle(vec![error])))?;
    let region_overridden_claims = region_overridden_claim_ids(&ingestion.scoped)
        .map_err(|error| Box::new(LiveModuleLoadError::ModuleLifecycle(vec![error])))?;
    let lifecycle_errors =
        validate_disabled_modules(&report.modules, &disabled_modules, &active_claim_holders);
    if !lifecycle_errors.is_empty() {
        return Err(Box::new(LiveModuleLoadError::ModuleLifecycle(
            lifecycle_errors,
        )));
    }
    for conflict in legacy_conflict_warnings(&ingestion.scoped, &report.modules) {
        report.diagnostics.push(LoadDiagnostic {
            level: slicer_scheduler::DiagnosticLevel::Warning,
            path: PathBuf::new(),
            field: Some(slicer_ir::resolved_config::CLAIM_HOLDERS_CONFIG_KEY.to_owned()),
            message: conflict.to_string(),
        });
    }

    let discovered_modules = report.modules.clone();
    let effectively_disabled = effective_disabled_modules(&report.modules, &disabled_modules);
    report
        .modules
        .retain(|module| !effectively_disabled.contains(module.id()));

    validate_support_family_pairing(&report.modules)
        .map_err(|e| Box::new(LiveModuleLoadError::SupportFamilyPairing(e)))?;

    let wall_generator = ingestion.selector_values.get(WALL_GENERATOR_CONFIG_KEY);
    let fuzzy_skin_noise_type = ingestion
        .selector_values
        .get(FUZZY_SKIN_NOISE_TYPE_CONFIG_KEY);
    let global = ingestion.scoped.global();
    // Canonical `spiral_mode` (alias `spiral_vase` via `CONFIG_KEY_ALIASES`).
    // Authored canonical spelling arrives in `selector_values`; the legacy
    // alias keeps its authored key in the global delta, so scan the delta
    // through the same alias table when the selector channel has no entry.
    let spiral_mode = ingestion
        .selector_values
        .get(SPIRAL_MODE_CONFIG_KEY)
        .and_then(selector_bool)
        .or_else(|| {
            global.and_then(|delta| {
                delta.values.iter().find_map(|(key, value)| {
                    (slicer_config::canonical_config_key(key) == SPIRAL_MODE_CONFIG_KEY)
                        .then(|| selector_bool(value))
                        .flatten()
                })
            })
        })
        .unwrap_or(false);

    let support_type = global
        .and_then(|delta| delta.values.get(SUPPORT_GENERATOR_CONFIG_KEY))
        .and_then(|v| match v {
            ConfigValue::String(s) => Some(s.as_str()),
            _ => None,
        });

    let support_family = global
        .and_then(|delta| delta.values.get(SUPPORT_FAMILY_CONFIG_KEY))
        .and_then(|v| match v {
            ConfigValue::String(s) => Some(s.as_str()),
            _ => None,
        });
    let explicit_claim_holders = parse_claim_holders(global.and_then(|delta| {
        delta
            .values
            .get(slicer_ir::resolved_config::CLAIM_HOLDERS_CONFIG_KEY)
    }))
    .map_err(|error| Box::new(LiveModuleLoadError::ModuleLifecycle(vec![error])))?;

    // Explicit global holders win before legacy wall/support selectors;
    // claims with scoped overrides retain all candidates for regional dispatch.
    // The selector-driven rules cover both `wall_generator` and
    // `fuzzy_skin_noise_type`; an unknown noise type aborts the load loudly.
    let filtered_modules = dedup_same_claim_modules_with_selectors(
        &mut report.modules,
        &mut report.diagnostics,
        wall_generator,
        fuzzy_skin_noise_type,
        spiral_mode,
        support_type.or(support_family),
        &explicit_claim_holders,
        &region_overridden_claims,
    )
    .map_err(|error| Box::new(LiveModuleLoadError::ClaimSelection(error)))?;
    report.modules = filtered_modules;
    seed_default_claim_holders(
        &mut ingestion.scoped,
        &report.modules,
        &region_overridden_claims,
    )
    .map_err(|error| Box::new(LiveModuleLoadError::ModuleLifecycle(vec![error])))?;

    // Build per-stage topological orderings in canonical STAGE_ORDER.
    let module_producers: Vec<&dyn Producer> =
        report.modules.iter().map(|m| m as &dyn Producer).collect();
    let mut sorted_stages = Vec::new();
    for stage in STAGE_ORDER {
        let stage_id = (*stage).to_string();
        let nodes = build_intra_stage_dag(stage_id.clone(), &module_producers)
            .map_err(|e| -> Box<LiveModuleLoadError> { Box::new(LiveModuleLoadError::Dag(*e)) })?;
        if nodes.is_empty() {
            continue;
        }
        let module_ids =
            topological_sort(&nodes).map_err(|unsorted| LiveModuleLoadError::Cycle {
                stage_id: stage_id.clone(),
                unsorted,
            })?;
        sorted_stages.push(SortedStageModules {
            stage_id,
            module_ids,
        });
    }

    // Build per-module runtime bindings. The engine and every compiled
    // component are process-global and reused across loads: a debug-mode
    // compile of the 24 core modules is ~10 s, and the e2e bucket runs
    // hundreds of slices in one process (t114). Per-run isolation lives in
    // the instance pools and stores below, which are still created per load.
    let engine = crate::component_cache::shared_engine(profile);
    let diagnostics = report.diagnostics;
    let mut bindings = Vec::with_capacity(report.modules.len());
    for module in report.modules {
        let pool = build_wasm_instance_pool(
            module.id(),
            module.stage(),
            module.layer_parallel_safe(),
            host_parallelism,
            WasmArtifactMetadata::default(),
        )
        .map_err(|e| -> Box<LiveModuleLoadError> {
            Box::new(LiveModuleLoadError::InstancePool(e))
        })?;
        let instance_pool = Arc::new(pool);
        let native_entry = (module.provenance() == ModuleProvenance::Integrated)
            .then(|| {
                native_entries
                    .iter()
                    .find(|(id, _)| id == module.id())
                    .map(|(_, entry)| *entry)
            })
            .flatten();
        if module.provenance() == ModuleProvenance::Integrated && native_entry.is_none() {
            return Err(Box::new(LiveModuleLoadError::NativeEntry {
                module_id: module.id().to_string(),
                stage_id: module.stage().to_string(),
            }));
        }
        // ADR-0056: integrated modules carry no on-disk `.wasm` artifact;
        // dispatch for them is native, so component compilation is skipped.
        if module.provenance() == ModuleProvenance::Integrated {
            bindings.push(LiveModuleBinding {
                module,
                instance_pool,
                wasm_component: None,
                native_entry,
            });
            continue;
        }
        let wasm_component = compile_module_component(profile, &module)?;
        bindings.push(LiveModuleBinding {
            module,
            instance_pool,
            wasm_component: Some(wasm_component),
            native_entry,
        });
    }

    Ok(ManifestFirstLiveLoadOutput {
        live: LiveModuleLoadOutput {
            bindings,
            sorted_stages,
            diagnostics,
            engine,
        },
        ingestion,
        registry: assembly.registry,
        registry_warnings: assembly.warnings,
        discovered_modules,
        disabled_modules,
    })
}

/// Compile one module's `.wasm` into a `WasmComponent`, reusing the
/// process-global compiled copy when the file identity is unchanged.
fn compile_module_component(
    profile: bool,
    module: &LoadedModule,
) -> Result<Arc<WasmComponent>, Box<LiveModuleLoadError>> {
    if module.placeholder_wasm() {
        return Err(Box::new(LiveModuleLoadError::Component {
            module_id: module.id().to_owned(),
            cause: String::from("placeholder .wasm binary"),
        }));
    }

    let bytes = std::fs::read(module.wasm_path()).map_err(|e| {
        Box::new(LiveModuleLoadError::Component {
            module_id: module.id().to_owned(),
            cause: format!("failed to read .wasm: {e}"),
        })
    })?;

    crate::component_cache::cached_component(profile, module.wasm_path(), &bytes).map_err(|e| {
        Box::new(LiveModuleLoadError::Component {
            module_id: module.id().to_owned(),
            cause: format!("failed to compile component: {e}"),
        })
    })
}
