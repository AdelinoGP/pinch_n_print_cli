//! Static planning subsystem extracted from `slicer-runtime` (packet 85).
//!
//! Wasmtime-free: this crate hosts manifest ingestion, config resolution,
//! DAG construction + validation, execution-plan compilation, and DAG-CLI
//! introspection. Live-loading (anything that owns wasmtime artifacts) lives
//! in `slicer-wasm-host`.

#![warn(missing_docs)]

pub mod config_resolution;
pub mod dag;
pub mod dag_cli;
pub mod execution_plan;
pub mod instrumentation;
pub mod lifecycle;
pub mod manifest;
pub mod module_search_path;
pub mod preparation;
pub mod region_split;
pub mod spiral_mode;
pub mod stage_order;
pub mod topology;
pub mod validation;

// Flat re-exports mirroring the pre-P85 `slicer_runtime::*` shape so external
// callers can write `slicer_scheduler::ExecutionPlan` etc. without per-module
// qualifications.

pub use config_resolution::{
    paint_semantic_namespace_key, validate_support_layer_heights, BoundsDeclaration,
    ConfigBoundsIndex, ConfigResolutionError, UnknownSemanticWarning,
};
pub use dag::{
    build_global_dag, build_intra_stage_dag, BuiltinProducer, EdgeTo, GlobalEdge, ModuleNode,
    Producer,
};
pub use dag_cli::{
    run_dag_claims, run_dag_depends, run_dag_stage, run_dag_stages, ClaimOut, ClaimsOut,
    DependsOut, GlobalEdgeOut, ModuleOut, StageEdgeOut, StageOut, StageSummary, StagesOut,
};
pub use execution_plan::{
    bind_module_config_view, build_execution_plan, claim_selector_rule_for_claim,
    dedup_same_claim_modules_for_test, dedup_same_claim_modules_with_lifecycle,
    dedup_same_claim_modules_with_selectors, dedup_same_claim_modules_with_typed_wall_generator,
    dedup_same_claim_modules_with_wall_generator, parse_cli_config_source,
    resolve_claim_selector_value, select_support_family, validate_support_family_pairing,
    ClaimSelectionError, ClaimSelectorOption, ClaimSelectorRule, CompiledModuleBuilder,
    CompiledModuleStatic, CompiledStage, ConfigSourceParseError, ExecutionModuleBinding,
    ExecutionPlan, ExecutionPlanError, ExecutionPlanRequest, IrAccessMask, RegionMapContributor,
    SortedStageModules, SupportFamilyPairingError, UnknownSelectorPolicy, CLAIM_SELECTOR_RULES,
    DEFAULT_FUZZY_SKIN_NOISE_TYPE, DEFAULT_REGION_MAP_CAP, DEFAULT_WALL_GENERATOR,
    FUZZY_SKIN_NOISE_TYPE_CONFIG_KEY, MAX_LAYER_INDEX, REGION_MAP_TOP_CONTRIBUTORS, STAGE_ORDER,
    SUPPORT_FAMILY_CONFIG_KEY, WALL_GENERATOR_CONFIG_KEY,
};
pub use instrumentation::{compute_serial_edges_for_stage, EdgeReason, SerialEdge};
pub use lifecycle::{
    effective_claim_holders, effective_disabled_modules, global_effective_claim_holders,
    legacy_claim_holders, legacy_conflict_warnings, legacy_perimeter_generator_holder,
    parse_claim_holders, parse_disabled_modules, region_overridden_claim_ids,
    resolved_claim_holders, seed_default_claim_holders, validate_disabled_modules,
    validate_regional_claim_holders, LegacyClaimConflict, ModuleLifecycleError,
};
pub use manifest::{
    build_config_schema_doc, build_config_schema_doc_with_disabled_modules,
    build_config_schema_json, build_config_schema_json_with_capabilities, load_module_from_paths,
    load_modules_from_roots, load_modules_from_roots_with_integrated, sha256_file_hex,
    verify_bundle_audit, ConfigSchemaCapabilities, DiagnosticLevel, IntegratedModuleRegistration,
    LoadDiagnostic, LoadError, LoadErrorKind, LoadModulesReport, LoadedModule, LoadedModuleBuilder,
    ModuleProvenance, PluginPageDeclaration, RegionSplitDeclaration, SkippedModule,
    PLUGIN_AUDIT_FILENAME,
};
pub use manifest::{ConfigFieldEntry, ConfigSchema, RegionSplitValueType};
pub use module_search_path::{assemble_search_roots, SLICER_MODULE_PATH_ENV};
pub use region_split::AggregatedRegionSplitEntry;
pub use spiral_mode::{
    object_region_materials, validate_spiral_mode, validate_spiral_mode_for_objects,
    SpiralModeValidationError,
};
pub use topology::topological_sort;
pub use validation::{
    resolve_held_claims, validate_configured_claim_holders, validate_startup_dag,
    validate_startup_dag_with_configured_holders, AccessKind, ClaimHolder, ConflictScope,
    DagValidationDiagnostic, DagValidationPass, DagValidationReport, DagValidationRequest,
    FillHolders, ModuleAccessAudit, SchedulerError, StageDag, FILL_CLAIM_IDS,
    SUPPORT_FILL_CLAIM_IDS,
};
