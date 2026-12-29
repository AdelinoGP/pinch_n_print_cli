//! Library entry point for one-shot slicing. Extracted from main.rs::HostCommands::Run.

/// Default for the `use_relative_e_distances` host config key (M83 relative-E)
/// when the user does not set it. Mirrored in `docs/config/host-keys.toml`
/// (`[host_runtime]`) and locked by `gcode_emit::host_keys_doc_lock`.
pub const DEFAULT_USE_RELATIVE_E_DISTANCES: bool = true;

/// Default for the `gcode_add_line_number` host config key when the user does
/// not set it. Canonical declares it `coBool` default `0` (`PrintConfig.cpp`)
/// and its only behavioural read is the export-time post-processor
/// `gcode_add_line_number` (`PostProcessor.cpp`). Read straight from the
/// CLI/JSON config source at this crate's export seam — no `ResolvedConfig`
/// field — so it is mirrored in `docs/config/host-keys.toml`
/// (`[host_runtime]`) and locked by the `host_keys_doc_lock` test.
pub const DEFAULT_GCODE_ADD_LINE_NUMBER: bool = false;

/// Default for the `post_process` host config key when the user does not set
/// it: no scripts, so the exported artifact is byte-identical. Canonical
/// declares it `coStrings` default `{}` (`PrintConfig.cpp`) and runs the listed
/// commands at export time (`PostProcessor.cpp::run_post_process_scripts`).
/// Read straight from the CLI/JSON config source at this crate's export seam —
/// no `ResolvedConfig` field — so it is mirrored in
/// `docs/config/host-keys.toml` (`[host_runtime]`) and locked by the
/// `host_keys_doc_lock` test.
pub const DEFAULT_POST_PROCESS: &[&str] = &[];

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
#[cfg(not(target_arch = "wasm32"))]
use std::process::{Command, Stdio};
use std::sync::{atomic::AtomicBool, Arc, Mutex};
use web_time::Instant;

use slicer_config::resolution::{
    query_z_grid, resolve_scope_stack, resolve_tool_topology, resolved_target_key,
    ResolutionTarget, ResolvedObjectLayerConfig, ToolTopology,
};
use slicer_config::{
    ConfigIngestor, ConfigSchemaRegistry, ConfigScope, ExpansionContext, IngestionWarning,
    RegistryWarning, ScopedConfig,
};
use slicer_ir::{
    ConfigKey, ConfigValue, LayerCollectionIR, MeshIR, ModifierKind, ResolvedConfig, StageId,
};
use slicer_sdk::traits::LayerPlanningObject;

/// Parse Orca-style 1-indexed support filament selections into the runtime's
/// 0-indexed tool selection. Missing, zero, invalid, and out-of-range values
/// retain the default tool 0 behavior.
///
/// Callers must pass a typed resolved config map, not the authored source map.
/// `tool_count` is the host-computed topology count (ADR-0075): the print's
/// tool count is authored evidence the config map cannot carry on its own, so
/// it is supplied by [`slicer_config::resolution::resolve_tool_topology`]
/// rather than guessed from one key's list length.
///
/// [`SupportToolSelection::tool_count`]: crate::layer_executor::SupportToolSelection::tool_count
pub fn parse_support_tool_selection<K>(
    config_source: &std::collections::HashMap<K, ConfigValue>,
    tool_count: u32,
) -> crate::layer_executor::SupportToolSelection
where
    K: std::borrow::Borrow<str> + Eq + std::hash::Hash,
{
    let rebase = |key: &str| match config_source.get(key) {
        Some(ConfigValue::Int(value)) if *value >= 1 => value
            .checked_sub(1)
            .and_then(|rebased| u32::try_from(rebased).ok())
            .unwrap_or(0),
        _ => 0,
    };
    // A topology always declares at least one tool.
    let tool_count = tool_count.max(1);
    // Canonical `support_interface_not_for_body` (`PrintConfig.cpp` coBool,
    // default true; `ToolOrdering::collect_extruders` + `GCode::process_layer`
    // in `ToolOrdering.cpp` / `GCode.cpp`). Bool wins; Int/String spellings
    // are honoured so an explicit false never silently decays to the default.
    let support_interface_not_for_body = match config_source.get("support_interface_not_for_body") {
        Some(ConfigValue::Bool(b)) => *b,
        Some(ConfigValue::Int(v)) => *v != 0,
        Some(ConfigValue::String(s)) if s.eq_ignore_ascii_case("true") || s == "1" => true,
        Some(ConfigValue::String(s)) if s.eq_ignore_ascii_case("false") || s == "0" => false,
        _ => true,
    };
    let support_tool = rebase("support_filament");
    let interface_tool = rebase("support_interface_filament");
    // Only an explicitly configured interface filament engages the gate
    // (canonical `process_layer` arms on a configured interface extruder; a
    // default profile must never change tool assignment). When the gate is
    // on, the body collides with the interface tool, and another tool
    // exists, advance the body to the smallest configured tool that is not
    // the interface tool. This is the PnP simplification of canonical's
    // `get_next_extruder` flush-volume ordering (no flush matrix exists here)
    // and deliberately ignores the `WipingExtrusions::mark_wiping_extrusions`
    // override arm, which has no port analogue (named non-borrow).
    let interface_explicit = matches!(
        config_source.get("support_interface_filament"),
        Some(ConfigValue::Int(v)) if *v >= 1
    );
    let support_tool = if support_interface_not_for_body
        && interface_explicit
        && support_tool == interface_tool
        && tool_count > 1
    {
        (0..tool_count)
            .find(|t| *t != interface_tool)
            .unwrap_or(support_tool)
    } else {
        support_tool
    };
    crate::layer_executor::SupportToolSelection {
        support_tool,
        interface_tool,
        support_interface_not_for_body,
        tool_count,
        feature_filaments: parse_feature_filament_selection(&config_source, tool_count),
    }
}

/// Parse the six canonical feature-filament selectors (`*_filament_id`,
/// coInt, default 0 = Default/inherit) into explicit 0-based tools.
///
/// A configured value N ≥ 1 selects tool N−1, clamped to the configured tool
/// count (the canonical `clamp_feature_filament_to_valid` shape — unlike the
/// support selectors above, which reject out-of-range values to tool 0, an
/// out-of-range explicit selector clamps to the last configured tool).
/// A 0, absent, negative, or non-`Int` spelling means inherit (`None`): the
/// existing paint/variant/spatial/modifier resolution decides, so a default
/// profile never changes any tool assignment.
fn parse_feature_filament_selection<K>(
    config_source: &std::collections::HashMap<K, ConfigValue>,
    tool_count: u32,
) -> crate::layer_executor::FeatureFilamentSelection
where
    K: std::borrow::Borrow<str> + Eq + std::hash::Hash,
{
    let selector = |key: &str| match config_source.get(key) {
        Some(ConfigValue::Int(value)) if *value >= 1 => {
            let rebased = u32::try_from(value.saturating_sub(1)).unwrap_or(u32::MAX);
            Some(rebased.min(tool_count.saturating_sub(1)))
        }
        _ => None,
    };
    crate::layer_executor::FeatureFilamentSelection {
        sparse: selector("sparse_infill_filament_id"),
        internal_solid: selector("internal_solid_filament_id"),
        top_surface: selector("top_surface_filament_id"),
        bottom_surface: selector("bottom_surface_filament_id"),
        inner_wall: selector("inner_wall_filament_id"),
        outer_wall: selector("outer_wall_filament_id"),
    }
}

/// Read the belt-printer configuration from the raw config source (ticket 10).
///
/// Delegates to [`ResolvedConfig::belt_config_from_source`] in `slicer-ir` —
/// the pre-resolution counterpart of [`ResolvedConfig::belt_config`], sharing
/// `parse_belt_config` so the two paths cannot disagree on defaults.
fn belt_config_from_source(
    source: &std::collections::HashMap<String, ConfigValue>,
) -> Result<slicer_ir::BeltConfig, slicer_ir::BeltConfigError> {
    ResolvedConfig::belt_config_from_source(source)
}

fn resolved_host_options(
    config: &ResolvedConfig,
    tool_count: u32,
) -> (bool, crate::layer_executor::SupportToolSelection) {
    let map = config.to_config_map();
    let relative = match map.get("use_relative_e_distances") {
        Some(ConfigValue::Bool(value)) => *value,
        _ => DEFAULT_USE_RELATIVE_E_DISTANCES,
    };
    (relative, parse_support_tool_selection(&map, tool_count))
}

/// Build the `(claim, holder)` list validated at startup. Explicit generic
/// holders replace the legacy selector for the same config scope; other
/// scopes retain their own legacy values so scoped typos still fail closed.
fn configured_fill_holders<'a>(
    default: &'a ResolvedConfig,
    targets: &'a BTreeMap<String, ResolvedConfig>,
) -> Vec<(&'a str, &'a str)> {
    let mut holders = Vec::new();
    push_configured_claim_holders(&mut holders, default, true);
    for config in targets.values() {
        push_configured_claim_holders(&mut holders, config, false);
    }
    holders
}

fn push_configured_claim_holders<'a>(
    holders: &mut Vec<(&'a str, &'a str)>,
    config: &'a ResolvedConfig,
    include_perimeter: bool,
) {
    let explicit: BTreeMap<&str, &str> = config.claim_holder_overrides().into_iter().collect();
    let mut legacy = vec![
        ("claim:top-fill", config.top_fill_holder.as_str()),
        ("claim:bottom-fill", config.bottom_fill_holder.as_str()),
        ("claim:bridge-fill", config.bridge_fill_holder.as_str()),
        ("claim:sparse-fill", config.sparse_fill_holder.as_str()),
        (
            "claim:internal-solid-fill",
            config.internal_solid_fill_holder(),
        ),
    ];
    if include_perimeter {
        legacy.push((
            "perimeter-generator",
            slicer_scheduler::legacy_perimeter_generator_holder(config),
        ));
    }
    if config.support_enabled {
        let support_family = config
            .extensions
            .get(slicer_scheduler::execution_plan::SUPPORT_FAMILY_CONFIG_KEY)
            .and_then(|value| match value {
                ConfigValue::String(value) => Some(value.as_str()),
                _ => None,
            });
        let support_type = config
            .extensions
            .get(slicer_scheduler::execution_plan::SUPPORT_GENERATOR_CONFIG_KEY)
            .and_then(|value| match value {
                ConfigValue::String(value) => Some(value.as_str()),
                _ => None,
            })
            .or(config.support_type.family_claim());
        let family =
            slicer_scheduler::execution_plan::select_support_family(support_family, support_type);
        if family == slicer_ir::SUPPORT_FAMILY_TRADITIONAL {
            legacy.push(("claim:support-base-fill", config.support_base_fill_holder()));
            legacy.push((
                "claim:support-interface-fill",
                config.support_interface_fill_holder(),
            ));
        }
    }
    for (claim, holder) in legacy {
        if !explicit.contains_key(claim) && !holder.is_empty() {
            push_claim_holder(holders, claim, holder);
        }
    }
    for (claim, holder) in explicit {
        push_claim_holder(holders, claim, holder);
    }
}

fn push_claim_holder<'a>(holders: &mut Vec<(&'a str, &'a str)>, claim: &'a str, holder: &'a str) {
    if !holders
        .iter()
        .any(|(known_claim, known_holder)| *known_claim == claim && *known_holder == holder)
    {
        holders.push((claim, holder));
    }
}

fn map_live_load_error(
    error: Box<slicer_wasm_host::LiveModuleLoadError>,
    search_roots: &[PathBuf],
) -> SliceRunError {
    if let slicer_wasm_host::LiveModuleLoadError::ModuleLifecycle(errors) = error.as_ref() {
        return SliceRunError::module_lifecycle(errors.clone());
    }
    SliceRunError::module_loading(format!(
        "failed to load modules from {} root(s) {:?}: {error}",
        search_roots.len(),
        search_roots
    ))
}

fn validate_regional_lifecycle(
    modules: &[crate::manifest::LoadedModule],
    disabled_modules: &std::collections::BTreeSet<String>,
    default: &ResolvedConfig,
    targets: &BTreeMap<String, ResolvedConfig>,
) -> Result<(), SliceRunError> {
    let mut errors =
        slicer_scheduler::validate_regional_claim_holders(modules, disabled_modules, default);
    for config in targets.values() {
        errors.extend(slicer_scheduler::validate_regional_claim_holders(
            modules,
            disabled_modules,
            config,
        ));
    }
    errors.sort_by_key(|error| error.to_string());
    errors.dedup_by(|left, right| left == right);
    if errors.is_empty() {
        Ok(())
    } else {
        Err(SliceRunError::module_lifecycle(errors))
    }
}

use crate::config_resolution::{validate_support_layer_heights, ConfigBoundsIndex};
use crate::dag::Producer;
#[cfg(not(target_arch = "wasm32"))]
use crate::execution_plan::parse_cli_config_source;
#[cfg(feature = "report")]
use crate::instrumentation::CompositeInstrumentation;
use crate::layer_executor::LayerProgressSink;
use crate::module_search_path::assemble_search_roots;
use crate::pipeline::{
    run_pipeline_with_instrumentation_authority, run_pipeline_with_raw_config_authority,
    PipelineConfig, PipelineStageRunners,
};
use crate::preparation_lifecycle::PreparationVisualCaptureError;
use crate::prepass::ConfigExpansionAuthority;
use crate::profiling_report::{ProfileAggregator, ProfileSummary};
use crate::progress_events::{
    JsonLinesEmitter, NullEmitter, ProgressError, ProgressEvent, ProgressEventEmitter,
    ProgressPhase, ProgressStatus, RuntimeProgressSink, SliceEventCollector, SliceWarning,
    NOZZLE_HRC_CHECKER_CODE, NOZZLE_HRC_CHECKER_MSG,
};
use crate::progress_instrumentation::{now_unix_ms, ProgressPipelineInstrumentation, ProgressTier};
#[cfg(feature = "report")]
use crate::report::{allocator as report_alloc, Collector};
use crate::travel_path::{compute_travel_path, object_world_xy_bounds, ObjectXyBounds};
use crate::validation::{
    validate_startup_dag_with_configured_holders, DagValidationPass, SchedulerError, StageDag,
};
use slicer_gcode::{
    estimate_print, CompatProfile, DefaultGCodeEmitter, DefaultGCodeSerializer, EstimatorLimits,
    GcodeFlavor,
};
use slicer_ir::resolved_config::resolve_support_line_width_mm;
use slicer_ir::sequential_print::PrintSequence;
use slicer_wasm_host::build_live_execution_plan;
use slicer_wasm_host::execution_plan_live::load_live_modules_for_plan_manifest_first;
use slicer_wasm_host::WasmRuntimeDispatcher;

fn typed_global_config(scoped: &ScopedConfig) -> std::collections::HashMap<ConfigKey, ConfigValue> {
    scoped
        .global()
        .into_iter()
        .flat_map(|delta| delta.iter())
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

pub(crate) const RESOLVED_PAINT_PREFIX: &str = "\0resolved-paint:";
const RESOLVED_TOOL_PREFIX: &str = "\0resolved-tool:";

fn ordered_subsets(values: &[String]) -> Vec<Vec<String>> {
    let mut subsets = vec![Vec::new()];
    for value in values {
        let additions: Vec<Vec<String>> = subsets
            .iter()
            .map(|subset| {
                let mut next = subset.clone();
                next.push(value.clone());
                next
            })
            .collect();
        subsets.extend(additions);
    }
    subsets
}

fn first_out_of_bounds_value(
    value: &ConfigValue,
    min: Option<f64>,
    max: Option<f64>,
) -> Option<f64> {
    let numeric = match value {
        ConfigValue::Float(value) => Some(*value),
        ConfigValue::Int(value) => Some(*value as f64),
        ConfigValue::FloatOrPercent {
            value,
            is_percent: false,
        } => Some(*value),
        ConfigValue::List(values) => {
            return values
                .iter()
                .find_map(|value| first_out_of_bounds_value(value, min, max));
        }
        _ => None,
    };
    numeric
        .filter(|value| min.is_some_and(|min| *value < min) || max.is_some_and(|max| *value > max))
}

fn validate_modifier_deltas(
    registry: &ConfigSchemaRegistry,
    scoped: &ScopedConfig,
) -> Result<(), SliceRunError> {
    for (scope, delta) in &scoped.deltas {
        if !matches!(scope, ConfigScope::Modifier { .. }) {
            continue;
        }
        for (key, value) in &delta.values {
            let Some(entry) = registry.entry(key.as_str()) else {
                continue;
            };
            if entry.denied_scopes.iter().any(|scope| scope == "modifier") {
                return Err(SliceRunError::config_ingestion(format!(
                    "modifier config ingestion failed: ScopeDenied {{ key: \"{key}\", scope: Modifier }}"
                )));
            }
            if let Some(value) = first_out_of_bounds_value(value, entry.min, entry.max) {
                return Err(SliceRunError::config_ingestion(format!(
                    "modifier config ingestion failed: BoundsViolation {{ key: \"{key}\", value: {value}, min: {:?}, max: {:?}, scope: Modifier }}",
                    entry.min, entry.max
                )));
            }
        }
    }
    Ok(())
}

fn merge_model_scopes(
    registry: &ConfigSchemaRegistry,
    scoped: &mut ScopedConfig,
    mesh: &MeshIR,
) -> Result<Vec<IngestionWarning>, SliceRunError> {
    // Model adapters preserve source spelling. Admit every model-authored
    // scope through the same registry boundary before merging authored deltas;
    // explicit flat-config entries retain precedence within each scope.
    let mut model_ingestor = ConfigIngestor::new(registry);
    for object in &mesh.objects {
        model_ingestor
            .ingest_delta(ConfigScope::Object(object.id.clone()), &object.config.data)
            .map_err(|error| {
                SliceRunError::config_ingestion(format!("object config ingestion failed: {error}"))
            })?;
        for modifier in &object.modifier_volumes {
            let scope = ConfigScope::Modifier {
                object_id: object.id.clone(),
                modifier_id: modifier.id.clone(),
            };
            let values = modifier
                .config_delta
                .fields
                .iter()
                .filter(|(key, value)| {
                    key.as_str() != "subtype"
                        && !matches!(value, ConfigValue::String(value) if value.is_empty())
                        && !matches!(value, ConfigValue::List(value) if value.is_empty())
                })
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect::<std::collections::HashMap<_, _>>();

            model_ingestor
                .ingest_delta(scope, &values)
                .map_err(|error| {
                    SliceRunError::config_ingestion(format!(
                        "modifier config ingestion failed: {error}"
                    ))
                })?;
        }
    }
    let model_outcome = model_ingestor.finish();
    validate_modifier_deltas(registry, &model_outcome.scoped)?;
    for (scope, delta) in model_outcome.scoped.deltas {
        let target = scoped.deltas.entry(scope).or_default();
        let explicit_keys: std::collections::BTreeSet<_> = target
            .values
            .keys()
            .map(|key| slicer_config::canonical_config_key(key).to_owned())
            .collect();
        for (key, value) in delta.values {
            let canonical = slicer_config::canonical_config_key(&key);
            if explicit_keys.contains(canonical) {
                continue;
            }
            target.values.entry(key).or_insert(value);
        }
    }

    Ok(model_outcome.warnings)
}

/// Publish each object's recorded model rotation into its `ConfigScope::Object`
/// delta as `model_rotation_deg` (packet 11).
///
/// Every object is written unconditionally, unrotated ones included, so a
/// global user statement never reaches an object. The returned scopes are the
/// authored statements this publication shadowed (the global delta first, then
/// each object delta that stated the key, in `mesh.objects` order) so the
/// caller can warn once per shadowed statement.
fn publish_model_rotation(scoped: &mut ScopedConfig, mesh: &MeshIR) -> Vec<ConfigScope> {
    let key = "model_rotation_deg";
    let mut shadowed = Vec::new();
    if scoped
        .deltas
        .get(&ConfigScope::Global)
        .is_some_and(|delta| delta.values.contains_key(key))
    {
        shadowed.push(ConfigScope::Global);
    }
    for object in &mesh.objects {
        let scope = ConfigScope::Object(object.id.clone());
        if scoped
            .deltas
            .get(&scope)
            .is_some_and(|delta| delta.values.contains_key(key))
        {
            shadowed.push(scope.clone());
        }
        scoped.deltas.entry(scope).or_default().values.insert(
            ConfigKey::from(key),
            ConfigValue::Float(object.model_rotation_z_deg),
        );
    }
    shadowed
}

struct RuntimeResolvedScopes {
    /// Host-computed tool/extruder topology (ADR-0075).
    topology: ToolTopology,
    default_config: ResolvedConfig,
    target_configs: std::collections::BTreeMap<String, ResolvedConfig>,
    /// One resolved config per logical tool, for `0..topology.tool_count`.
    tool_configs: std::collections::BTreeMap<u32, ResolvedConfig>,
    /// One resolved config per physical extruder, for `0..topology.extruder_count`.
    extruder_configs: std::collections::BTreeMap<u32, ResolvedConfig>,
    object_layer_configs: Vec<ResolvedObjectLayerConfig>,
    expansion_context: ExpansionContext,
    /// Packet 18 (BUG-06): the number of `resolve_scope_stack` calls actually
    /// performed through the two scope-resolution memos (seed context and
    /// expansion context), summed — a diagnostic that makes the
    /// contributable-composition bound observable. No threshold constant and
    /// no warning: `run.rs` has no channel to carry one, and surfacing it in
    /// production would be a new finding and a user decision (step-6 plan).
    /// Read by the AC-6 test `resolve_runtime_scopes_resolution_count_is_independent_of_delta_less_modifiers`.
    #[cfg(test)]
    resolved_target_count: usize,
}

/// The tool index an object-level `extruder` names, when it names one.
///
/// `extruder` is a 0-based host runtime key: it is used exactly, never rebased.
/// Reading it from the object's authored data here — rather than from a resolved
/// config — matches `slicer_core::algos::region_mapping::resolve_region_tool_index`,
/// which reads the same source: a region's tool identity is needed to *select*
/// the target config, so it cannot come from one. The authored value survives
/// resolution too — `extruder` is a `HOST_RUNTIME_KEYS` row, so the registry
/// declares it whether or not a module does, `merge_model_scopes`' strict
/// ingestion keeps it in the object delta, and the resolved target carries it in
/// `extensions["extruder"]` for `dispatch` / `LayerSelection` to read.
fn model_tool_reference(values: &std::collections::HashMap<String, ConfigValue>) -> Option<u32> {
    match values.get("extruder") {
        Some(ConfigValue::Int(tool)) if *tool >= 0 => u32::try_from(*tool).ok(),
        _ => None,
    }
}

/// Every tool index an object's paint references, unioned across BOTH paint
/// channels: the per-facet `facet_values` and the sub-facet `strokes`.
///
/// The union is load-bearing because the 3MF decoder's subdivided-colour
/// reset (`decode_facet_paint` in `slicer_model_io::loader`) clears a
/// subdivided facet's coarse per-facet dominant and leaves its tool only in
/// `strokes` — a reader that walks `facet_values` alone silently loses that
/// tool. This is the one definition every host reader uses (ADR-0075
/// referenced-tool resolution in `resolve_runtime_scopes`, the MMU wipe-tower
/// auto-enable via `paint_references_multiple_tools`), so the readers cannot
/// drift apart again.
fn painted_tool_indices(object: &slicer_ir::ObjectMesh) -> std::collections::BTreeSet<u32> {
    let mut tools = std::collections::BTreeSet::new();
    if let Some(paint_data) = &object.paint_data {
        for layer in &paint_data.layers {
            for value in layer.facet_values.iter().flatten() {
                if let slicer_ir::PaintValue::ToolIndex(tool) = value {
                    tools.insert(*tool);
                }
            }
            for stroke in &layer.strokes {
                if let slicer_ir::PaintValue::ToolIndex(tool) = &stroke.value {
                    tools.insert(*tool);
                }
            }
        }
    }
    tools
}

/// Every tool index a slice may print with, for the multi-bed compatibility
/// gate (`Print::validate`, `Print.cpp`).
///
/// Mirrors canonical `this->extruders()` semantics: objects default to tool 0
/// when no `extruder` is authored, modifiers contribute their `extruder`,
/// paint carries both channels, feature-filament selectors contribute when
/// set, and support uses the support/interface tools only when support is
/// enabled. An unreferenced filament slot is deliberately absent so a `0`
/// plate temperature on an unused tool never rejects the print.
fn collect_used_plate_validation_tools(
    objects: &[slicer_ir::ObjectMesh],
    support_tools: &crate::layer_executor::SupportToolSelection,
    support_enabled: bool,
) -> std::collections::BTreeSet<u32> {
    let mut tools = std::collections::BTreeSet::new();
    for object in objects {
        tools.insert(model_tool_reference(&object.config.data).unwrap_or(0));
        for modifier in &object.modifier_volumes {
            if let Some(tool) = model_tool_reference(&modifier.config_delta.fields) {
                tools.insert(tool);
            }
        }
        tools.extend(painted_tool_indices(object));
    }
    for tool in [
        support_tools.feature_filaments.sparse,
        support_tools.feature_filaments.internal_solid,
        support_tools.feature_filaments.top_surface,
        support_tools.feature_filaments.bottom_surface,
        support_tools.feature_filaments.inner_wall,
        support_tools.feature_filaments.outer_wall,
    ]
    .into_iter()
    .flatten()
    {
        tools.insert(tool);
    }
    if support_enabled {
        tools.insert(support_tools.support_tool);
        tools.insert(support_tools.interface_tool);
    }
    tools
}

/// Pre-slice `support_multi_bed_types` compatibility gate.
///
/// Ported from `Print::validate` (`Print.cpp`): when the user opts into
/// `support_multi_bed_types`, every used filament must support the active
/// `curr_bed_type`. The check reads the **other-layers** key
/// (`get_bed_temp_key(curr_bed_type)`), not the initial-layer key, and rejects
/// any used tool whose value is `0`. The vendor-identity arm
/// (`is_BBL_printer()`) is deliberately out of scope in this port.
fn validate_bed_plate_compatibility(
    default: &ResolvedConfig,
    per_tool: &BTreeMap<u32, ResolvedConfig>,
    objects: &[slicer_ir::ObjectMesh],
    support_tools: &crate::layer_executor::SupportToolSelection,
) -> Result<(), SliceRunError> {
    if default.extensions.get("support_multi_bed_types") != Some(&ConfigValue::Bool(true)) {
        return Ok(());
    }
    let bed_type = match default.extensions.get("curr_bed_type") {
        Some(ConfigValue::String(name)) => {
            match slicer_ir::bed_temp::BedType::parse_config_str(name) {
                Some(bed_type) => bed_type,
                None => return Ok(()),
            }
        }
        _ => return Ok(()),
    };
    let bed_temp_key = bed_type.temp_key();
    let used_tools =
        collect_used_plate_validation_tools(objects, support_tools, default.support_enabled);
    for tool in used_tools {
        let config = per_tool.get(&tool).unwrap_or(default);
        let temp = match config.extensions.get(bed_temp_key) {
            Some(ConfigValue::Int(value)) => Some(*value),
            _ => match default.extensions.get(bed_temp_key) {
                Some(ConfigValue::Int(value)) => Some(*value),
                _ => None,
            },
        };
        if temp == Some(0) {
            return Err(SliceRunError::config_resolution(format!(
                "Plate does not support filament {} on {} ({} = 0)",
                tool + 1,
                bed_type.as_config_str(),
                bed_temp_key
            )));
        }
    }
    Ok(())
}

/// Read an optional point-list config key from `config_source` as flat floats.
///
/// Returns `None` when the key is absent. A present-but-unparsable value
/// yields `Some(Vec::new())` so `compute_travel_path` treats it as malformed
/// and returns its canonical safe-default path instead of failing the slice.
fn read_optional_float_list(
    config_source: &std::collections::HashMap<String, ConfigValue>,
    key: &str,
) -> Option<Vec<f64>> {
    let value = config_source.get(key)?;
    match slicer_ir::resolved_config::extract_float_list(key, value) {
        Ok(values) => Some(values),
        Err(_) => Some(Vec::new()),
    }
}

/// Whether the model's paint references two or more distinct tool indices —
/// the condition for the MMU wipe-tower auto-enable in `run_slice_shared`.
/// Pure so the branch condition is unit-testable without a slice.
fn paint_references_multiple_tools(mesh: &slicer_ir::MeshIR) -> bool {
    let mut tools = std::collections::BTreeSet::new();
    for object in &mesh.objects {
        tools.extend(painted_tool_indices(object));
    }
    tools.len() >= 2
}

/// Correctness key for the scope-resolution memo (packet 18, BUG-06): one
/// field per `ResolutionTarget` field this call varies.
///
/// Do NOT key the memo on `resolved_target_key`: that encoder takes no
/// `extruder_index` and excludes `layer_top_z`, so `ResolutionTarget::default()`
/// and every `ResolutionTarget { extruder_index: Some(e), ..Default::default() }`
/// encode to the same key and all `topology.extruder_count` extruder lookups
/// would return `default_config` — the ADR-0075 tier collapses. `MemoKey` is a
/// correctness key, not the publication key: `target_configs` / `tool_configs` /
/// `extruder_configs` keep their `resolved_target_key` strings because the
/// enumeration loop always passes `extruder_index: None` and lets
/// `resolve_scope_stack` derive the extruder from `filament_map`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct MemoKey {
    object_id: String,
    /// Order-sensitive: modifier deltas apply in ascending priority order.
    modifier_ids: Vec<String>,
    /// Normalized sort-then-dedup exactly as `resolve_scope_stack` does.
    paint_semantics: Vec<String>,
    tool_index: Option<u32>,
    extruder_index: Option<u32>,
    /// `f64` is neither `Eq` nor `Hash`, and `layer_top_z` selects layer-range
    /// deltas, so it rides as bits and cannot be dropped.
    layer_top_z_bits: Option<u64>,
}

fn memo_key(target: &ResolutionTarget) -> MemoKey {
    let mut paint_semantics = target.paint_semantics.clone();
    paint_semantics.sort();
    paint_semantics.dedup();
    MemoKey {
        object_id: target.object_id.clone(),
        modifier_ids: target.modifier_ids.clone(),
        paint_semantics,
        tool_index: target.tool_index,
        extruder_index: target.extruder_index,
        layer_top_z_bits: target.layer_top_z.map(f64::to_bits),
    }
}

/// One memoized resolver per expansion context (packet 18, BUG-06).
///
/// `resolve_scope_stack` is pure for fixed `(registry, scoped, expansion)`, so
/// a cache hit and a recomputation are indistinguishable; the memo makes each
/// distinct target cost exactly one resolution and counts the calls actually
/// performed. `resolve_runtime_scopes` constructs two instances — one over
/// `seed_context`, one over `expansion_context` — and must never merge them:
/// the same `MemoKey`s recur against both contexts, and a shared cache would
/// hand the final pass the seeded configs and defeat the Phase-B expansion
/// `build_expansion_context` exists to seed.
struct ScopeResolutionMemo<'a> {
    registry: &'a slicer_config::ConfigSchemaRegistry,
    scoped: &'a slicer_config::ScopedConfig,
    expansion: &'a slicer_config::ExpansionContext,
    cache: std::collections::HashMap<MemoKey, ResolvedConfig>,
    /// The number of `resolve_scope_stack` calls actually performed.
    #[cfg(test)]
    resolutions: usize,
}

impl<'a> ScopeResolutionMemo<'a> {
    fn new(
        registry: &'a slicer_config::ConfigSchemaRegistry,
        scoped: &'a slicer_config::ScopedConfig,
        expansion: &'a slicer_config::ExpansionContext,
    ) -> Self {
        Self {
            registry,
            scoped,
            expansion,
            cache: std::collections::HashMap::new(),
            #[cfg(test)]
            resolutions: 0,
        }
    }

    /// Resolve `target`, performing at most one `resolve_scope_stack` call per
    /// distinct `MemoKey`; `resolutions` counts the calls actually performed.
    /// The error mapping is byte-identical to the direct call sites.
    fn resolve(&mut self, target: &ResolutionTarget) -> Result<&ResolvedConfig, SliceRunError> {
        match self.cache.entry(memo_key(target)) {
            std::collections::hash_map::Entry::Occupied(entry) => Ok(entry.into_mut()),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let config =
                    resolve_scope_stack(self.registry, self.scoped, target, self.expansion)
                        .map_err(|error| {
                            SliceRunError::config_resolution(format!(
                                "config resolution failed: {error}"
                            ))
                        })?;
                #[cfg(test)]
                {
                    self.resolutions += 1;
                }
                Ok(entry.insert(config))
            }
        }
    }
}

fn resolve_runtime_scopes(
    registry: &slicer_config::ConfigSchemaRegistry,
    scoped: &mut ScopedConfig,
    mesh: &MeshIR,
) -> Result<RuntimeResolvedScopes, SliceRunError> {
    use std::collections::{BTreeMap, BTreeSet};

    // Packet 05 (MX-024): canonical lightning widths are transport extensions
    // consumed by `lightning-infill`, whose manifest is the only declaration
    // of the `canonical_lightning_width:*` wildcard. A module set without that
    // wildcard has no consumer and therefore no raw sources to derive from, so
    // skip derivation entirely; a minimal/custom module set succeeds cleanly.
    // When lightning IS loaded, derivation still runs and fails closed on
    // missing or invalid raw inputs.
    if registry.entry("canonical_lightning_width:*").is_some() {
        // Derive from the untouched raw scopes first, then install the complete
        // map as host-only global transport extensions. Every early and late
        // `resolve_scope_stack` call now carries the same object-canonical widths;
        // narrower authored scopes cannot override them. The raw global snapshot
        // used for emission is captured by callers before this function runs.
        let canonical_widths: BTreeMap<String, f64> = mesh
            .objects
            .iter()
            .map(|object| {
                let width = slicer_config::resolution::canonical_lightning_width(
                    registry, &*scoped, &object.id,
                )
                .map_err(|error| {
                    SliceRunError::config_resolution(format!(
                        "canonical lightning width derivation failed: {error}"
                    ))
                })?;
                Ok((object.id.clone(), width))
            })
            .collect::<Result<_, SliceRunError>>()?;
        let global = scoped.deltas.entry(ConfigScope::Global).or_default();
        global
            .values
            .retain(|key, _| !key.starts_with(slicer_sdk::host::CANONICAL_LIGHTNING_WIDTH_PREFIX));
        for (object_id, width) in canonical_widths {
            global.values.insert(
                format!(
                    "{}{object_id}",
                    slicer_sdk::host::CANONICAL_LIGHTNING_WIDTH_PREFIX
                ),
                ConfigValue::Float(width),
            );
        }
    }

    let configured_tools: BTreeSet<u32> = scoped
        .deltas
        .keys()
        .filter_map(|scope| match scope {
            ConfigScope::Tool(tool_index) => Some(*tool_index),
            _ => None,
        })
        .collect();
    // ADR-0075: a tool the model references has to resolve even when no
    // `tool_config:` statement exists for it — otherwise the region lookup finds
    // no target and silently inherits the print-wide config. Painting, a
    // per-object `extruder`, and a per-modifier `extruder` all reference a tool.
    let mut referenced_tools: BTreeSet<u32> = configured_tools.clone();
    let mut per_object: Vec<Vec<String>> = Vec::with_capacity(mesh.objects.len());
    for object in &mesh.objects {
        let mut paint_semantics = BTreeSet::new();
        if let Some(paint_data) = &object.paint_data {
            for layer in &paint_data.layers {
                if layer.facet_values.iter().any(Option::is_some) || !layer.strokes.is_empty() {
                    paint_semantics.insert(layer.semantic.key().to_owned());
                }
            }
        }
        let painted_tools = painted_tool_indices(object);
        for modifier in &object.modifier_volumes {
            match modifier.kind() {
                ModifierKind::SupportEnforcer => {
                    paint_semantics.insert("support_enforcer".to_owned());
                }
                ModifierKind::SupportBlocker => {
                    paint_semantics.insert("support_blocker".to_owned());
                }
                ModifierKind::ParameterModifier => {}
                ModifierKind::NegativePart => {}
            }
            referenced_tools.extend(model_tool_reference(&modifier.config_delta.fields));
        }
        referenced_tools.extend(painted_tools);
        referenced_tools.extend(model_tool_reference(&object.config.data));
        per_object.push(paint_semantics.into_iter().collect());
    }
    let referenced_tools: Vec<u32> = referenced_tools.into_iter().collect();
    let topology = resolve_tool_topology(scoped, &referenced_tools).map_err(|error| {
        SliceRunError::config_resolution(format!("config resolution failed: {error}"))
    })?;

    let seed_context = seed_expansion_context(registry, scoped)?;
    // Packet 18 (BUG-06): one memo per expansion context, never one shared
    // map — the same MemoKeys recur against seed_context here and
    // expansion_context in the final pass, and a shared cache would hand the
    // final pass the seeded configs.
    let mut seed_memo = ScopeResolutionMemo::new(registry, scoped, &seed_context);
    let preliminary_default = seed_memo.resolve(&ResolutionTarget::default())?.clone();
    // Pass 1: every tool and extruder resolved against the *seeded* context,
    // whose base maps are empty. Those configs supply the absolute base values
    // (`nozzle_diameter` per extruder, geometry per tool) that Pass 2 expands
    // every automatic value against.
    let mut preliminary_tools = BTreeMap::new();
    for tool_index in 0..topology.tool_count {
        let target = ResolutionTarget {
            tool_index: Some(tool_index),
            ..ResolutionTarget::default()
        };
        preliminary_tools.insert(tool_index, seed_memo.resolve(&target)?.clone());
    }
    let mut preliminary_extruders = BTreeMap::new();
    for extruder_index in 0..topology.extruder_count {
        let target = ResolutionTarget {
            extruder_index: Some(extruder_index),
            ..ResolutionTarget::default()
        };
        preliminary_extruders.insert(extruder_index, seed_memo.resolve(&target)?.clone());
    }
    let expansion_context = build_expansion_context(
        &preliminary_default,
        &preliminary_tools,
        &preliminary_extruders,
    )?;
    let mut memo = ScopeResolutionMemo::new(registry, scoped, &expansion_context);

    // Resolve every modifier once before composing target subsets. Parameter
    // modifiers are resolved again below as applicable target combinations;
    // support modifiers intentionally route through paint semantics, so this
    // pass still subjects their authored deltas to the same admission, typing,
    // and bounds contract. No resolved config escapes if any modifier fails.
    for object in &mesh.objects {
        for modifier in &object.modifier_volumes {
            // Packet 18 (BUG-06): a volume with no keys has none to admit,
            // type or bound, so the pass restricts to deltas that carry keys.
            if !modifier.config_delta.carries_overrides() {
                continue;
            }
            let target = ResolutionTarget {
                object_id: object.id.clone(),
                modifier_ids: vec![modifier.id.clone()],
                ..ResolutionTarget::default()
            };
            memo.resolve(&target)?;
        }
    }

    let mut default_config = memo.resolve(&ResolutionTarget::default())?.clone();

    let mut tool_configs = BTreeMap::new();
    for tool_index in 0..topology.tool_count {
        let target = ResolutionTarget {
            tool_index: Some(tool_index),
            ..ResolutionTarget::default()
        };
        tool_configs.insert(tool_index, memo.resolve(&target)?.clone());
    }
    let mut extruder_configs = BTreeMap::new();
    for extruder_index in 0..topology.extruder_count {
        let target = ResolutionTarget {
            extruder_index: Some(extruder_index),
            ..ResolutionTarget::default()
        };
        extruder_configs.insert(extruder_index, memo.resolve(&target)?.clone());
    }

    let mut target_configs = BTreeMap::new();
    for (object, paint_semantics) in mesh.objects.iter().zip(&per_object) {
        let mut modifiers: Vec<_> = object
            .modifier_volumes
            .iter()
            .enumerate()
            .filter(|(_, modifier)| {
                !matches!(
                    modifier.kind(),
                    ModifierKind::SupportEnforcer | ModifierKind::SupportBlocker
                )
            })
            // Packet 18, BUG-06: a volume whose delta states no key cannot
            // change a resolved config, so it contributes no target key — the
            // map is keyed by contributable composition, not authored volume
            // count. The consumer side applies the same predicate in
            // `slicer_core::algos::region_mapping::ordered_modifier_ids`, so
            // both sides of `resolved_target_key` drop the same volumes.
            .filter(|(_, modifier)| modifier.config_delta.carries_overrides())
            .map(|(index, modifier)| {
                (
                    modifier.priority,
                    std::cmp::Reverse(index),
                    modifier.id.clone(),
                )
            })
            .collect();
        modifiers.sort_by_key(|(priority, reverse_index, _)| (*priority, *reverse_index));
        let modifier_ids: Vec<String> = modifiers.into_iter().map(|(_, _, id)| id).collect();

        // Every tool the print declares has a precomputed target: a region's
        // tool identity (paint, modifier `extruder`, object `extruder`) is only
        // honoured when the map holds the matching key. `topology.tool_count`
        // already covers `configured_tools ∪ painted_tools ∪ referenced tools`,
        // so iterating it cannot miss one.
        let mut target_tools: Vec<Option<u32>> = vec![None];
        target_tools.extend((0..topology.tool_count).map(Some));
        for modifiers in ordered_subsets(&modifier_ids) {
            for paints in ordered_subsets(paint_semantics) {
                for &tool_index in &target_tools {
                    let target = ResolutionTarget {
                        object_id: object.id.clone(),
                        modifier_ids: modifiers.clone(),
                        paint_semantics: paints.clone(),
                        tool_index,
                        layer_top_z: None,
                        // ADR-0075: the physical extruder is derived from the
                        // resolved `filament_map` inside `resolve_scope_stack`,
                        // so the cached target key keeps its tool-index shape.
                        extruder_index: None,
                    };
                    let config = memo.resolve(&target)?.clone();
                    target_configs.insert(
                        resolved_target_key(&object.id, &modifiers, &paints, tool_index),
                        config,
                    );
                }
            }
        }
    }

    let paint_semantic_deltas: Vec<String> = scoped
        .deltas
        .keys()
        .filter_map(|scope| match scope {
            ConfigScope::PaintSemantic(semantic) => Some(semantic.clone()),
            _ => None,
        })
        .collect();
    for semantic in paint_semantic_deltas {
        let target = ResolutionTarget {
            paint_semantics: vec![semantic.clone()],
            ..ResolutionTarget::default()
        };
        // Packet 18 (BUG-06): route the paint-semantic prefix targets through
        // the same expansion-context memo as every other final-pass target, so
        // their resolutions are counted and deduplicated like the rest.
        let config = memo.resolve(&target)?.clone();
        target_configs.insert(format!("{RESOLVED_PAINT_PREFIX}{semantic}"), config);
    }
    for (&tool_index, config) in &tool_configs {
        target_configs.insert(
            format!("{RESOLVED_TOOL_PREFIX}{tool_index}"),
            config.clone(),
        );
    }

    // The layer stack spans `0..z_max` in world Z, the frame `PrePass::Slice`
    // cuts in. Canonical sizes it the same way: `PrintObject` keeps the
    // instance Z translation in its slicing transform (`PrintApply.cpp` resets
    // only XY) and `update_slicing_parameters` passes `ModelObject::max_z()`.
    // An object left above the plate (a project 3MF keeps its authored Z) is
    // therefore planned from the bed up, not from its own bottom; a sinking
    // object loses the part below the bed.
    let object_heights = mesh
        .objects
        .iter()
        .filter_map(|object| {
            object
                .world_z_extent
                .map(|(_z_min, z_max)| (object.id.clone(), f64::from(z_max)))
        })
        .collect();
    let object_layer_configs = query_z_grid(registry, scoped, &object_heights, &expansion_context)
        .map_err(|error| {
            SliceRunError::config_resolution(format!("config resolution failed: {error}"))
        })?;
    // Positional layer-planning contract (`validate_layer_planning_object_configs`):
    // object configs pair with `mesh.objects` index-wise at dispatch, so
    // restore mesh order here — the z-grid query iterates its sorted
    // object-height map and would otherwise swap pairs on multi-object prints.
    let mut object_layer_configs = object_layer_configs;
    let mesh_order: std::collections::HashMap<&str, usize> = mesh
        .objects
        .iter()
        .enumerate()
        .map(|(index, object)| (object.id.as_str(), index))
        .collect();
    object_layer_configs.sort_by_key(|config| {
        mesh_order
            .get(config.object_id.as_str())
            .copied()
            .unwrap_or(usize::MAX)
    });

    // Packet orca-feature-gaps_25: canonical `DynamicPrintConfig::normalize_fdm`
    // (`PrintConfig.cpp`) forces spiral-vase slicing options (`wall_loops = 1`,
    // `alternate_extra_wall = false`, `top_shell_layers = 0`,
    // `sparse_infill_density = 0`) before the SpiralVase post-stage runs.
    normalize_spiral_mode_configs(
        &mut default_config,
        &mut target_configs,
        &mut tool_configs,
        &mut extruder_configs,
    )?;

    // Packet 18 (BUG-06): sum the two memos' performed resolutions before the
    // contexts move into the result (the memos borrow them).
    #[cfg(test)]
    let resolved_target_count = seed_memo.resolutions + memo.resolutions;
    Ok(RuntimeResolvedScopes {
        topology,
        default_config,
        target_configs,
        tool_configs,
        extruder_configs,
        object_layer_configs,
        expansion_context,
        #[cfg(test)]
        resolved_target_count,
    })
}

/// Apply canonical `DynamicPrintConfig::normalize_fdm` spiral-mode overrides
/// (`PrintConfig.cpp`) to every resolved config tier.
///
/// When `spiral_mode` is enabled, canonical sets `wall_loops = 1`,
/// `alternate_extra_wall = false`, `top_shell_layers = 0`, and
/// `sparse_infill_density = 0` before slicing/emission so the print becomes a
/// single-wall vase and the SpiralVase post-stage has one loop per layer.
fn normalize_spiral_mode_configs(
    default_config: &mut ResolvedConfig,
    target_configs: &mut std::collections::BTreeMap<String, ResolvedConfig>,
    tool_configs: &mut std::collections::BTreeMap<u32, ResolvedConfig>,
    extruder_configs: &mut std::collections::BTreeMap<u32, ResolvedConfig>,
) -> Result<(), SliceRunError> {
    let spiral_mode = default_config
        .spiral_vase_config()
        .map_err(SliceRunError::config_resolution)?
        .enabled;
    let apply = |config: &mut ResolvedConfig| {
        // `spiral_mode` is a selector (its authored value travels in the
        // selector channel and selector defaults are not seeded by
        // `resolve_scope_stack`). Materialize the canonical default so every
        // module ConfigView and the CONFIG_BLOCK see the live setting.
        if !config.extensions.contains_key("spiral_mode") {
            config
                .extensions
                .insert("spiral_mode".to_owned(), ConfigValue::Bool(false));
        }
        if spiral_mode {
            config.wall_loops = 1;
            config.top_shell_layers = 0;
            config.sparse_infill_density = 0.0;
            config
                .extensions
                .insert("alternate_extra_wall".to_owned(), ConfigValue::Bool(false));
        }
    };
    apply(default_config);
    for config in target_configs.values_mut() {
        apply(config);
    }
    for config in tool_configs.values_mut() {
        apply(config);
    }
    for config in extruder_configs.values_mut() {
        apply(config);
    }
    Ok(())
}

/// Pre-slice spiral-vase validation (`Print::validate`, `Print.cpp` plus the
/// port's relative-E precondition). Called once per slice before any stage
/// runs so the fatal error names `spiral_mode`.
fn validate_spiral_mode_preconditions(
    config: &ResolvedConfig,
    objects: &[slicer_ir::ObjectMesh],
) -> Result<(), SliceRunError> {
    let spiral = config
        .spiral_vase_config()
        .map_err(SliceRunError::config_resolution)?;
    let sequential = config.sequential_print_config().map_err(|error| {
        SliceRunError::config_resolution(format!("sequential print config: {error}"))
    })?;
    slicer_scheduler::validate_spiral_mode_for_objects(
        spiral.enabled,
        spiral.use_relative_e_distances,
        sequential.print_sequence,
        objects,
    )
    .map_err(|error| SliceRunError::config_resolution(format!("{error}")))
}

/// Preserve the retained authored shape so each host key's declared DSL
/// extractor applies its documented leniency (for example,
/// `extract_float_or_first` reads index 0 of a per-filament list).
/// The matching `UntypedValue` warning is still surfaced by
/// `append_config_startup_diagnostics`, so the fallback remains observable.
/// Scheduler resolution in this composition root uses the retained
/// `ScopedConfig` directly. This transitional module/prepass transport is
/// therefore prefix-free: object, paint, tool and extruder scope prefixes were
/// decoded by the single manifest-first ingestion and are not forwarded for the
/// prepass compatibility adapter to decode again.
///
/// `SCOPED_PREFIXES` mirrors the wire prefixes `decode_wire_key`
/// (`crates/slicer-config/src/ingestion.rs`) recognises. That decoder spells
/// them inline rather than exporting a list, so a scope prefix added there must
/// be added here too — a missing one leaks raw scoped keys into the prefix-free
/// transport, and this module's `debug_assert` cannot catch it because it reads
/// the same list.
fn typed_module_config_source(
    source: &std::collections::HashMap<ConfigKey, ConfigValue>,
    typed_global: &std::collections::HashMap<ConfigKey, ConfigValue>,
) -> std::collections::HashMap<ConfigKey, ConfigValue> {
    const SCOPED_PREFIXES: [&str; 4] = [
        "object_config:",
        "paint_config:",
        "tool_config:",
        "extruder_config:",
    ];

    let mut compatibility: std::collections::HashMap<_, _> = source
        .iter()
        .filter(|(key, _)| !SCOPED_PREFIXES.iter().any(|prefix| key.starts_with(prefix)))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    for (key, value) in typed_global {
        compatibility.insert(key.clone(), value.clone());
    }
    debug_assert!(
        compatibility
            .keys()
            .all(|key| !SCOPED_PREFIXES.iter().any(|prefix| key.starts_with(prefix))),
        "module/prepass config transport must not contain raw scope prefixes"
    );
    compatibility
}

/// Build the seed `ExpansionContext` before any scope stack is resolved.
///
/// An authored `nozzle_diameter` always wins. When it is unauthored the
/// fallback comes from the assembled registry's reconciled default for the
/// key — never a code literal — so a registry-declared machine default (for
/// example the 0.4 mm default in seven-plus core-module manifests) reaches
/// expansion exactly like an authored value would.
fn seed_expansion_context(
    registry: &slicer_config::ConfigSchemaRegistry,
    scoped: &ScopedConfig,
) -> Result<ExpansionContext, SliceRunError> {
    let authored = scoped
        .global()
        .and_then(|delta| delta.values.get("nozzle_diameter"));
    let nozzle_diameter_mm = match authored {
        // An authored entry is authoritative: a non-absolute authored value
        // is still a hard error, never a silent fallback.
        Some(authored) => absolute_config_number(authored).ok_or_else(|| {
            SliceRunError::config_resolution(
                "automatic value expansion failed: unknown base key nozzle_diameter required by line_width"
                    .to_string(),
            )
        })?,
        None => registry_numeric_default(registry, "nozzle_diameter").ok_or_else(|| {
            SliceRunError::config_resolution(
                "automatic value expansion failed: unknown base key nozzle_diameter required by line_width"
                    .to_string(),
            )
        })?,
    };
    if !nozzle_diameter_mm.is_finite() || nozzle_diameter_mm <= 0.0 {
        return Err(SliceRunError::config_resolution(format!(
            "automatic value expansion failed: base key nozzle_diameter required by line_width must be positive and finite, got {nozzle_diameter_mm}"
        )));
    }

    Ok(ExpansionContext {
        nozzle_diameter_mm,
        tool_bases: std::collections::BTreeMap::new(),
        extruder_bases: std::collections::BTreeMap::new(),
    })
}

/// Render a registry entry's reconciled default as an absolute number.
///
/// The registry stores each declaration's default as its wire string; a
/// numeric key's fallback is that string parsed per the entry's declared field
/// type. Accepts exactly the shapes [`absolute_config_number`] accepts for an
/// authored value, so a fallback and an authored entry resolve identically.
/// Returns `None` when the key is undeclared, carries no default, or declares a
/// type that cannot supply an absolute number.
fn registry_numeric_default(
    registry: &slicer_config::ConfigSchemaRegistry,
    key: &str,
) -> Option<f64> {
    let entry = registry.entry(key)?;
    let default = entry.default.as_deref()?.trim();
    match entry.field_type.as_str() {
        "float" => default.parse::<f64>().ok(),
        "int" => default.parse::<i64>().ok().map(|value| value as f64),
        "float_or_percent" => default.parse::<f64>().ok(),
        _ => None,
    }
}

fn absolute_config_number(value: &ConfigValue) -> Option<f64> {
    match value {
        ConfigValue::Float(value) => Some(*value),
        ConfigValue::Int(value) => Some(*value as f64),
        ConfigValue::FloatOrPercent {
            value,
            is_percent: false,
        } => Some(*value),
        // Orca wire shape leniency, matching `extract_float_or_first`: a real
        // `project_settings.config` stores scalar options as JSON arrays of
        // strings (e.g. `["0.4"]`), so a list resolves through its first
        // element and a numeric string parses. A percent form stays
        // non-absolute and remains a hard error.
        ConfigValue::List(values) => values.first().and_then(absolute_config_number),
        ConfigValue::String(text) => text.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn build_expansion_context(
    global: &slicer_ir::ResolvedConfig,
    per_tool: &std::collections::BTreeMap<u32, slicer_ir::ResolvedConfig>,
    per_extruder: &std::collections::BTreeMap<u32, slicer_ir::ResolvedConfig>,
) -> Result<ExpansionContext, SliceRunError> {
    let global_values = global.to_config_map();
    let nozzle_diameter_mm = global_values
        .get("nozzle_diameter")
        .and_then(absolute_config_number)
        .ok_or_else(|| {
            SliceRunError::config_resolution(
                "automatic value expansion failed: unknown base key nozzle_diameter required by line_width"
                    .to_string(),
            )
        })?;
    if !nozzle_diameter_mm.is_finite() || nozzle_diameter_mm <= 0.0 {
        return Err(SliceRunError::config_resolution(format!(
            "automatic value expansion failed: base key nozzle_diameter required by line_width must be positive and finite, got {nozzle_diameter_mm}"
        )));
    }

    let bases_of = |config: &slicer_ir::ResolvedConfig| {
        config
            .to_config_map()
            .into_iter()
            .filter_map(|(key, value)| absolute_config_number(&value).map(|value| (key, value)))
            .collect::<std::collections::BTreeMap<String, f64>>()
    };
    let tool_bases = per_tool
        .iter()
        .map(|(&tool_index, config)| (tool_index, bases_of(config)))
        .collect();
    // ADR-0075 pass 2: the extruder tier's own absolute bases. `nozzle_diameter`
    // is declared per extruder, so `nozzle_diameter = ["0.4", "0.6"]` expands a
    // tool on extruder 1 against 0.6 mm even though the print-wide value is 0.4.
    let extruder_bases = per_extruder
        .iter()
        .map(|(&extruder_index, config)| (extruder_index, bases_of(config)))
        .collect();

    Ok(ExpansionContext {
        nozzle_diameter_mm,
        tool_bases,
        extruder_bases,
    })
}

fn overlay_expanded_global(
    source: &std::collections::HashMap<ConfigKey, ConfigValue>,
    expanded_global: &slicer_ir::ResolvedConfig,
) -> std::collections::HashMap<ConfigKey, ConfigValue> {
    let mut overlaid = source.clone();
    for (key, value) in expanded_global.to_config_map() {
        overlaid.insert(key, value);
    }
    overlaid
}

fn layer_planning_objects(object_layers: &[ResolvedObjectLayerConfig]) -> Vec<LayerPlanningObject> {
    object_layers
        .iter()
        .map(|object| {
            let object_id = object.object_id.clone();
            let object_height = object.object_height;
            let layer_height = object.layer_height;
            let first_layer_height = object.first_layer_height;
            let support_raft_layers = object.support_raft_layers;
            let layer_zs = object.layer_z_tops.clone();
            LayerPlanningObject {
                object_id,
                object_height,
                layer_height,
                first_layer_height,
                support_raft_layers,
                layer_zs,
            }
        })
        .collect()
}

fn append_config_startup_diagnostics(
    diagnostics: &mut Vec<crate::manifest::LoadDiagnostic>,
    registry_warnings: &[RegistryWarning],
    ingestion_warnings: &[IngestionWarning],
) {
    for warning in registry_warnings {
        diagnostics.push(crate::manifest::LoadDiagnostic {
            level: crate::manifest::DiagnosticLevel::Warning,
            path: PathBuf::from("<config-registry>"),
            field: None,
            message: format!("{warning:?}"),
        });
    }
    for warning in ingestion_warnings {
        diagnostics.push(crate::manifest::LoadDiagnostic {
            level: crate::manifest::DiagnosticLevel::Warning,
            path: PathBuf::from("<config-ingestion>"),
            field: None,
            message: format!("{warning:?}"),
        });
    }
}

fn emit_host_support_diagnostics(
    sink: &RuntimeProgressSink,
    slice_id: &str,
    audits: &[crate::ModuleAccessAudit],
) {
    for audit in audits {
        for diagnostic in &audit.diagnostics {
            if !matches!(diagnostic.code, 1200..=1202) {
                continue;
            }
            sink.record(ProgressEvent::module_error(
                slice_id.to_string(),
                ProgressPhase::Prepass,
                "PrePass::SupportGeometry".to_string(),
                diagnostic.layer.and_then(|layer| u32::try_from(layer).ok()),
                audit.module_id.clone(),
                now_unix_ms(),
                ProgressError {
                    code: diagnostic.code,
                    message: diagnostic.message.clone(),
                    fatal: false,
                    suggestion: None,
                    reason: None,
                },
            ));
        }
    }
}

/// Export behavior selected by the transport adapter.
///
/// This is separate from [`SliceRunOptions`] so adding a frontend export
/// contract does not churn every existing runtime fixture. The default keeps
/// the legacy `pnp_cli slice` behavior: Orca compatibility and no Preview IR
/// capture allocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SliceExportOptions {
    /// Frontend compatibility profile used by emitter and serializer.
    pub compat_profile: CompatProfile,
    /// Capture finalized structured layers for the caller's Preview IR builder.
    pub capture_preview: bool,
}

impl Default for SliceExportOptions {
    fn default() -> Self {
        Self {
            compat_profile: CompatProfile::Orca,
            capture_preview: false,
        }
    }
}

/// Validated runtime options derived from CLI arguments.
///
/// Hosted in `run` rather than a CLI module because the runtime library — not
/// the CLI — defines and consumes this contract. The `pnp_cli` binary builds
/// a `SliceRunOptions` value and hands it to [`run_slice`].
#[derive(Debug, Clone)]
pub struct SliceRunOptions {
    /// Pre-loaded mesh IR. Loaded by the caller (e.g., `pnp-cli`) before invoking `run_slice`.
    pub mesh: Arc<MeshIR>,
    /// Display label for the mesh source (file path, "<stdin>", etc.); used in the HTML report.
    pub model_label: String,
    /// Optional path to a JSON configuration file.
    pub config_path: Option<PathBuf>,
    /// Optional path to the output G-code file.
    pub output_path: Option<PathBuf>,
    /// Directories to search for additional modules, in CLI order.
    pub module_dirs: Vec<PathBuf>,
    /// When true, suppress the platform default module search paths.
    pub no_default_module_paths: bool,
    /// When true, disable the integrated-module tier entirely (ADR-0057).
    pub no_integrated_modules: bool,
    /// Optional path to a PNG thumbnail image for the G-code header.
    pub thumbnail: Option<PathBuf>,
    /// Optional path for an HTML slicer report. When the `report` feature is
    /// disabled, supplying a non-`None` value causes [`run_slice`] to return
    /// an error explaining the build was compiled without report support.
    pub report: Option<PathBuf>,
    /// Verbose report mode (per-layer-per-module rows).
    pub report_verbose: bool,
    /// When true, emit per-stage / per-module timing events on the stderr
    /// JSONL stream during the slice (schema version `"1.2.0"`).
    pub instrument_stderr: bool,
    /// When true, meter wasmtime fuel and collect scope marks, then emit one
    /// `profile_summary` event at slice end (ADR-0055).
    ///
    /// Separate from `instrument_stderr` because fuel metering costs
    /// throughput: a plain instrumented run must stay unaffected. Setting this
    /// also builds the shared `WasmEngine` with `consume_fuel`, which is what
    /// makes `profile-enabled` answer `true` to every guest.
    pub profile: bool,
    /// When true, additionally attach each dispatch call's own scope fold to
    /// its `module_complete` event. Requires `profile`; ignored without it.
    ///
    /// Mirrors `report_verbose`: aggregation is always the default because a
    /// benchy emits thousands of `module_complete` events, and this is the
    /// opt-in for finding one pathological layer.
    pub profile_verbose: bool,
    /// When true (the default for `pnp_cli slice`), emit the docs/09 core
    /// progress-event contract (phase/layer/validation/module_error/
    /// slice_complete) as JSONL on stderr. When false
    /// (`--no-progress-events`), nothing is written to stderr, though error
    /// aggregation still runs internally.
    pub progress_events: bool,
    /// Cooperative cancellation flag checked by the slicing pipeline.
    pub cancel_flag: Option<Arc<AtomicBool>>,
    /// Config values derived from the loaded model (e.g. the 3MF project's
    /// `filament_colour`) that seed `config_source` as defaults. An explicit
    /// `--config` key always wins over an override with the same name.
    pub config_overrides: std::collections::HashMap<String, ConfigValue>,
    /// Model-authored layer configuration ranges, parsed once by the caller.
    pub layer_ranges: Vec<slicer_config::LayerRangeInput>,
}

/// Quiet test baseline - `progress_events: false` deliberately differs from
/// `pnp_cli slice`'s CLI default (`true`); production callers set every field explicitly.
impl Default for SliceRunOptions {
    fn default() -> Self {
        Self {
            mesh: Arc::new(MeshIR::default()),
            model_label: String::new(),
            config_path: None,
            output_path: None,
            module_dirs: Vec::new(),
            no_default_module_paths: false,
            no_integrated_modules: false,
            thumbnail: None,
            report: None,
            report_verbose: false,
            instrument_stderr: false,
            profile: false,
            profile_verbose: false,
            progress_events: false,
            cancel_flag: None,
            config_overrides: std::collections::HashMap::new(),
            layer_ranges: Vec::new(),
        }
    }
}

/// Output produced by a successful `run_slice` call.
#[derive(Debug, Clone)]
pub struct SliceOutcome {
    /// The final G-code text.
    pub gcode_text: String,
    /// Number of layers sliced: `PrintMetadata.layer_count` from the final
    /// `GCodeIR` — the same value the `slice_stats` event reports. For a
    /// by-object print this sums per-instance rows, so it can exceed the
    /// global-layer count; `0` when no postpass stashed a final IR (a real
    /// slice always does, on both postpass exits).
    pub layer_count: u32,
    /// Wall-clock time of the pipeline in milliseconds.
    pub wallclock_ms: u64,
    /// Run-wide fuel/scope fold, present only when
    /// [`SliceRunOptions::profile`] was set (ADR-0055).
    ///
    /// Returned as well as emitted on the JSONL stream so `pnp_cli` can print
    /// its ranked table without parsing back the stream it just wrote.
    pub profile: Option<crate::profiling_report::ProfileSummary>,
    /// Non-fatal ingestion warnings (retained mode) raised while the authored
    /// configuration was ingested against the assembled registry — e.g.
    /// [`IngestionWarning::UnrecognizedKey`] for genuinely undeclared keys.
    /// In retained mode these keys still reach deltas and resolved config; the
    /// warn-to-drop flip (packet config-scope-resolution_06, Step 6b) consumes
    /// this list instead of dropping silently (docs/22 §4, AC-5).
    pub ingestion_warnings: Vec<IngestionWarning>,
    /// Non-fatal module lifecycle and claim-selection diagnostics, including
    /// explicit-versus-legacy holder conflict warnings.
    pub module_diagnostics: Vec<crate::manifest::LoadDiagnostic>,
    /// Finalized structured layers when `capture_preview` was requested.
    /// Transport adapters convert these into their versioned Preview IR document.
    pub preview_layers: Option<Vec<LayerCollectionIR>>,
    /// The `RegionMapIR` the prepass committed, when one was committed.
    ///
    /// The authoritative per-region resolved config for the slice that ran,
    /// exposed so a caller can observe per-layer values the emitted G-code does
    /// not carry (the emitter writes one config block per print, not per
    /// region). `None` when no prepass committed a region map.
    pub region_map: Option<Arc<slicer_ir::RegionMapIR>>,
    /// Non-fatal post-export compatibility warnings (canonical
    /// `GCodeProcessor::update_slice_warnings`), e.g. `NOZZLE_HRC_CHECKER`.
    pub slice_warnings: Vec<SliceWarning>,
}

/// Inputs needed to evaluate canonical `GCodeProcessor::update_slice_warnings`
/// without touching the resolved-config or topology maps after they move.
#[derive(Debug, Clone, PartialEq)]
pub struct NozzleHrcInputs {
    /// Print-wide scalar `nozzle_hrc`; `> 0` overrides every extruder's type.
    pub global_nozzle_hrc: i64,
    /// Per-extruder `nozzle_type` string (default `"undefine"`).
    pub extruder_types: BTreeMap<u32, String>,
    /// Per-tool `required_nozzle_HRC` requirement (default `0`).
    pub tool_required_hrc: BTreeMap<u32, i64>,
    /// Zero-based tool -> extruder map from `ToolTopology`.
    pub filament_map: Vec<u32>,
    /// Number of physical extruders the print declares.
    pub extruder_count: u32,
}

fn resolved_extension_int(config: &ResolvedConfig, key: &str) -> Option<i64> {
    match config.extensions.get(key) {
        Some(ConfigValue::Int(value)) => Some(*value),
        Some(ConfigValue::Float(value)) if value.is_finite() && value.fract() == 0.0 => {
            Some(*value as i64)
        }
        _ => None,
    }
}

/// Evaluate canonical `NOZZLE_HRC_CHECKER` (`GCodeProcessor::update_slice_warnings`,
/// `GCodeProcessor.cpp`) for the used filaments.
///
/// Effective hardness per extruder is `nozzle_hrc` when `> 0`, otherwise
/// `Print::get_hrc_by_nozzle_type(nozzle_type[e])`. Each used tool's
/// `required_nozzle_HRC` is compared against its mapped extruder with a strict
/// `<`; a zero hardness (unknown nozzle) never warns. Offending tool indices
/// are collected in ascending order into one warning.
pub fn evaluate_nozzle_hrc_warnings(
    used_tools: &[u32],
    inputs: &NozzleHrcInputs,
) -> Vec<SliceWarning> {
    let extruder_hrc: Vec<i64> = (0..inputs.extruder_count)
        .map(|extruder| {
            if inputs.global_nozzle_hrc > 0 {
                inputs.global_nozzle_hrc
            } else {
                let nozzle_type = inputs
                    .extruder_types
                    .get(&extruder)
                    .map_or("undefine", String::as_str);
                slicer_ir::resolved_config::hrc_for_nozzle_type(nozzle_type)
            }
        })
        .collect();

    let mut tools = used_tools.to_vec();
    tools.sort_unstable();
    tools.dedup();

    let mut params = Vec::new();
    for tool in tools {
        let filament_hrc = inputs.tool_required_hrc.get(&tool).copied().unwrap_or(0);
        let extruder_id = inputs
            .filament_map
            .get(usize::try_from(tool).unwrap_or(usize::MAX))
            .copied()
            .unwrap_or(0);
        let extruder_val = extruder_hrc
            .get(usize::try_from(extruder_id).unwrap_or(usize::MAX))
            .copied()
            .unwrap_or(0);
        if extruder_val != 0 && extruder_val < filament_hrc {
            params.push(tool.to_string());
        }
    }

    if params.is_empty() {
        return Vec::new();
    }
    vec![SliceWarning {
        level: 3,
        error_code: NOZZLE_HRC_CHECKER_CODE.to_string(),
        msg: NOZZLE_HRC_CHECKER_MSG.to_string(),
        params,
    }]
}

/// Machine-readable class of a [`SliceRunError`], chosen at the construction
/// site that knows which boundary failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SliceRunErrorKind {
    /// The model source could not be ingested into `MeshIR`.
    ModelIngestion,
    /// Authored configuration could not be ingested (parse, scope, or bounds).
    ConfigIngestion,
    /// Authored configuration was rejected while being resolved.
    ConfigResolution,
    /// Module discovery, manifest ingestion, or live loading failed.
    ModuleLoading,
    /// Generic module lifecycle or claim-holder validation failed closed.
    ModuleLifecycle,
    /// The execution plan or its DAG validation could not be assembled.
    PlanAssembly,
    /// A pipeline stage, prepass, or post-process step failed mid-run.
    Execution,
    /// A visual-capture request or capture step failed.
    VisualCapture,
    /// The class was genuinely lost at an error-collapse boundary.
    Internal,
}

/// Error returned by `run_slice`.
///
/// Wraps the underlying cause as a formatted string so the library does not
/// require `anyhow` as a public dependency, and carries a machine-readable
/// [`SliceRunErrorKind`] so callers can classify the failure without parsing
/// the message.
#[derive(Debug)]
pub struct SliceRunError {
    kind: SliceRunErrorKind,
    message: String,
    /// Optional structured cause preserved for frontend transports.
    details: Option<serde_json::Value>,
}

impl SliceRunError {
    /// Build an error of `kind` carrying the operator-facing `message`.
    pub fn new(kind: SliceRunErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            details: None,
        }
    }

    /// Attach structured error details without losing the display message.
    #[must_use]
    pub fn with_details(mut self, details: serde_json::Value) -> Self {
        self.details = Some(details);
        self
    }

    /// Structured cause supplied by the failing boundary, when available.
    #[must_use]
    pub fn details(&self) -> Option<&serde_json::Value> {
        self.details.as_ref()
    }

    /// The machine-readable class of this failure.
    pub fn kind(&self) -> SliceRunErrorKind {
        self.kind
    }

    /// The operator-facing message; identical to the pre-class text.
    pub fn message(&self) -> &str {
        &self.message
    }

    /// [`SliceRunErrorKind::ModelIngestion`].
    pub fn model_ingestion(message: impl Into<String>) -> Self {
        Self::new(SliceRunErrorKind::ModelIngestion, message)
    }

    /// [`SliceRunErrorKind::ConfigIngestion`].
    pub fn config_ingestion(message: impl Into<String>) -> Self {
        Self::new(SliceRunErrorKind::ConfigIngestion, message)
    }

    /// [`SliceRunErrorKind::ConfigResolution`].
    pub fn config_resolution(message: impl Into<String>) -> Self {
        Self::new(SliceRunErrorKind::ConfigResolution, message)
    }

    /// [`SliceRunErrorKind::ModuleLoading`].
    pub fn module_loading(message: impl Into<String>) -> Self {
        Self::new(SliceRunErrorKind::ModuleLoading, message)
    }

    /// [`SliceRunErrorKind::ModuleLifecycle`].
    pub fn module_lifecycle(errors: Vec<slicer_scheduler::ModuleLifecycleError>) -> Self {
        let message = errors
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; ");
        Self::new(SliceRunErrorKind::ModuleLifecycle, message)
            .with_details(serde_json::json!({ "errors": errors }))
    }

    /// [`SliceRunErrorKind::PlanAssembly`].
    pub fn plan_assembly(message: impl Into<String>) -> Self {
        Self::new(SliceRunErrorKind::PlanAssembly, message)
    }

    /// [`SliceRunErrorKind::Execution`].
    pub fn execution(message: impl Into<String>) -> Self {
        Self::new(SliceRunErrorKind::Execution, message)
    }

    /// [`SliceRunErrorKind::VisualCapture`].
    pub fn visual_capture(message: impl Into<String>) -> Self {
        Self::new(SliceRunErrorKind::VisualCapture, message)
    }

    /// [`SliceRunErrorKind::Internal`].
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(SliceRunErrorKind::Internal, message)
    }
}

impl std::fmt::Display for SliceRunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SliceRunError {}

impl From<String> for SliceRunError {
    fn from(s: String) -> Self {
        SliceRunError::internal(s)
    }
}

impl From<&str> for SliceRunError {
    fn from(s: &str) -> Self {
        SliceRunError::internal(s)
    }
}

impl From<SliceRunError> for PreparationVisualCaptureError {
    fn from(error: SliceRunError) -> Self {
        Self::Slice(error)
    }
}

/// Collapse a visual-capture failure back to the ordinary `SliceRunError`
/// surface for callers that did not request a visual capture.
fn into_slice_run_error(error: PreparationVisualCaptureError) -> SliceRunError {
    match error {
        PreparationVisualCaptureError::Slice(error) => error,
        other => SliceRunError::internal(other.to_string()),
    }
}

fn num_cpus_guess() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
}

/// Build the static-DAG snapshot that the HTML report renders in its
/// "Pipeline (DAG)" section. One `StageOut` per stage in canonical
/// `STAGE_ORDER` — empty stages are kept with `modules: []` so the
/// section mirrors the pipeline shape rather than only the populated
/// subset.
#[cfg(feature = "report")]
fn build_report_dag_snapshot(producers: &[&dyn Producer]) -> crate::report::ReportDagSnapshot {
    use slicer_scheduler::dag_cli::{
        run_dag_claims, run_dag_global_edges, run_dag_stage, StageOut,
    };
    use slicer_scheduler::execution_plan::STAGE_ORDER;
    use slicer_scheduler::stage_order::tier_of;

    let stages: Vec<StageOut> = STAGE_ORDER
        .iter()
        .map(|stage_id| {
            run_dag_stage(producers, &(*stage_id).to_string()).unwrap_or_else(|| StageOut {
                id: (*stage_id).to_string(),
                tier: tier_of(stage_id).to_string(),
                modules: Vec::new(),
                serial_edges: Vec::new(),
            })
        })
        .collect();

    crate::report::ReportDagSnapshot {
        stages,
        cross_stage_edges: run_dag_global_edges(producers),
        claims: Some(run_dag_claims(producers)),
    }
}

/// The slice-wide progress-event channel: one emitter, one collector, one
/// `slice_id`, constructed once per `run_slice` call (before validation) so
/// validation events and pipeline events share the same stream.
struct ProgressChannel {
    slice_id: String,
    sink: Arc<RuntimeProgressSink>,
}

/// Build the progress channel. `emit_to_stderr == false`
/// (`--no-progress-events`) swaps the JSONL stderr emitter for a
/// [`NullEmitter`]: the collector still aggregates error counts but nothing
/// reaches stderr.
fn build_progress_channel(
    emit_to_stderr: bool,
    collector: Option<Arc<Mutex<SliceEventCollector>>>,
    emitter_override: Option<Arc<dyn ProgressEventEmitter>>,
) -> ProgressChannel {
    let emitter_arc: Arc<dyn ProgressEventEmitter> = match emitter_override {
        Some(emitter) => emitter,
        None if emit_to_stderr => Arc::new(JsonLinesEmitter::new(std::io::stderr())),
        None => Arc::new(NullEmitter),
    };
    let collector = collector.unwrap_or_else(|| Arc::new(Mutex::new(SliceEventCollector::new())));
    let sink = Arc::new(RuntimeProgressSink::new(
        emitter_arc,
        Arc::clone(&collector),
    ));
    ProgressChannel {
        slice_id: format!("slice-{}", now_unix_ms()),
        sink,
    }
}

/// Select the pipeline execution path based on report and progress options.
///
/// This is the 4-way instrumentation fork originally in `main.rs`, now a
/// private helper inside `run.rs`. Uses the slice-wide `ProgressChannel`
/// built by [`run_slice`] before validation.
#[cfg(not(target_arch = "wasm32"))]
fn read_external_manifest(
    module: &slicer_scheduler::LoadedModule,
) -> Result<String, SliceRunError> {
    std::fs::read_to_string(module.wasm_path().with_extension("toml")).map_err(|error| {
        SliceRunError::module_loading(format!("selected manifest {}: {error}", module.id()))
    })
}

#[cfg(target_arch = "wasm32")]
fn read_external_manifest(
    module: &slicer_scheduler::LoadedModule,
) -> Result<String, SliceRunError> {
    Err(SliceRunError::module_loading(format!(
        "external module '{}' is unavailable in the integrated wasm transport",
        module.id()
    )))
}

fn freeze_selected_preparation_bindings(
    lifecycle: &crate::preparation_lifecycle::PrintPreparationScope,
    loaded: &slicer_wasm_host::execution_plan_live::LiveModuleLoadOutput,
    registrations: &[slicer_scheduler::IntegratedModuleRegistration],
    requested_views: &[crate::preparation_lifecycle::PreparationViewRequest],
) -> Result<(), PreparationVisualCaptureError> {
    use slicer_wasm_host::preparation::{freeze_native, freeze_wasm, NativePreparationArtifact};

    // Request shape first: empty/duplicate owner or view names are malformed
    // regardless of which modules happen to be selected.
    let mut seen_requests = std::collections::HashSet::new();
    for request in requested_views {
        if request.module_id.is_empty() {
            return Err(PreparationVisualCaptureError::InvalidRequest {
                detail: "empty preparation view owner module id".into(),
            });
        }
        if request.view.is_empty() {
            return Err(PreparationVisualCaptureError::InvalidRequest {
                detail: format!(
                    "empty preparation view name for owner '{}'",
                    request.module_id
                ),
            });
        }
        if !seen_requests.insert((request.module_id.clone(), request.view.clone())) {
            return Err(PreparationVisualCaptureError::InvalidRequest {
                detail: format!(
                    "duplicate preparation view '{}' for owner '{}'",
                    request.view, request.module_id
                ),
            });
        }
    }

    // Stable opaque fingerprint, not a security digest. Native identity covers
    // the actual linked executable, not ASLR-dependent function addresses.
    fn fingerprint(bytes: &[u8]) -> String {
        let hash = bytes.iter().fold(0xcbf29ce484222325_u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
        });
        format!("{hash:016x}")
    }
    let mut native_identity = None;
    let mut selected = Vec::new();
    for live in &loaded.bindings {
        let module = &live.module;
        if !slicer_schema::STAGES.iter().any(|stage| {
            stage.stage_id == module.stage() && stage.tier_id == slicer_schema::TIER_LAYER
        }) {
            continue;
        }
        let native = module.provenance() == slicer_scheduler::ModuleProvenance::Integrated;
        let manifest = if native {
            registrations
                .iter()
                .find_map(|registration| {
                    let value: toml::Value = registration.manifest_toml.parse().ok()?;
                    (value.get("module")?.get("id")?.as_str()? == module.id())
                        .then(|| registration.manifest_toml.to_owned())
                })
                .ok_or_else(|| {
                    SliceRunError::module_loading(format!(
                        "selected native manifest missing: {}",
                        module.id()
                    ))
                })?
        } else {
            read_external_manifest(module)?
        };
        let declaration = slicer_scheduler::preparation::parse_preparation_declaration(&manifest)
            .map_err(|error| {
            SliceRunError::module_loading(format!(
                "selected preparation declaration {}: {error}",
                module.id()
            ))
        })?;
        let (binding, artifact_identity) = if native {
            let entry = live.native_entry.ok_or_else(|| {
                SliceRunError::module_loading(format!(
                    "selected native entry missing: {}",
                    module.id()
                ))
            })?;
            let artifact = match lifecycle
                .prepared_native
                .iter()
                .find(|(id, _, _)| id == module.id())
            {
                Some((_, paired, schema)) => NativePreparationArtifact::Prepared {
                    entry: *paired,
                    schema: *schema,
                },
                None => NativePreparationArtifact::Plain(entry),
            };
            #[cfg(not(target_arch = "wasm32"))]
            if native_identity.is_none() {
                let executable =
                    std::env::current_exe()
                        .and_then(std::fs::read)
                        .map_err(|error| {
                            SliceRunError::module_loading(format!(
                                "selected native artifact identity: {error}"
                            ))
                        })?;
                native_identity = Some(fingerprint(&executable));
            }
            #[cfg(target_arch = "wasm32")]
            if native_identity.is_none() {
                native_identity = Some(fingerprint(
                    concat!("pnp-wasm-integrated", env!("CARGO_PKG_VERSION")).as_bytes(),
                ));
            }
            (
                freeze_native(module.id().into(), declaration, artifact),
                format!(
                    "native:{}:{}",
                    native_identity.as_ref().expect("native identity"),
                    fingerprint(manifest.as_bytes())
                ),
            )
        } else {
            let component = live.wasm_component.as_ref().ok_or_else(|| {
                SliceRunError::module_loading(format!(
                    "selected component missing: {}",
                    module.id()
                ))
            })?;
            let compiled = component
                .wasmtime_component()
                .serialize()
                .map_err(|error| {
                    SliceRunError::module_loading(format!(
                        "selected component identity {}: {error}",
                        module.id()
                    ))
                })?;
            (
                freeze_wasm(
                    module.id().into(),
                    declaration,
                    loaded.engine.wasmtime_engine().clone(),
                    component.wasmtime_component().clone(),
                    module.stage().into(),
                ),
                format!("wasm:{}", fingerprint(&compiled)),
            )
        };
        selected.push(crate::preparation_lifecycle::SelectedPreparationBinding {
            module_id: module.id().into(),
            module_version: module.version().to_string(),
            artifact_identity,
            consumer_stage: module.stage().into(),
            binding: binding.map_err(|error| {
                SliceRunError::module_loading(format!(
                    "freeze selected module {}: {error}",
                    module.id()
                ))
            })?,
        });
    }

    // Owner/view declaration resolution happens here, before `set_selected`
    // publishes the print selection and before any module invocation: the
    // frozen declarations are only reachable through these private bindings.
    for request in requested_views {
        let frozen = selected
            .iter()
            .find(|binding| binding.module_id == request.module_id)
            .ok_or_else(|| PreparationVisualCaptureError::UnknownOwner {
                module_id: request.module_id.clone(),
            })?;
        let declaration = frozen.binding.declaration().ok_or_else(|| {
            PreparationVisualCaptureError::UnsupportedOwner {
                module_id: request.module_id.clone(),
            }
        })?;
        if declaration.views().is_empty() {
            return Err(PreparationVisualCaptureError::UnsupportedOwner {
                module_id: request.module_id.clone(),
            });
        }
        if !declaration.views().iter().any(|view| view == &request.view) {
            return Err(PreparationVisualCaptureError::UnknownView {
                module_id: request.module_id.clone(),
                view: request.view.clone(),
            });
        }
    }

    lifecycle.set_selected(selected);
    Ok(())
}

/// Project the resolved two-tier config into the shape the layer selection
/// hands to `config-view.for-tool` / `for-extruder` (ADR-0075).
///
/// Each tier's `ResolvedConfig::to_config_map` is the raw source; the selection
/// re-filters it through the calling module's own declared-read whitelist, so
/// nothing undeclared can reach a child view.
fn scoped_selection_sources(
    topology: &ToolTopology,
    tool_configs: &BTreeMap<u32, ResolvedConfig>,
    extruder_configs: &BTreeMap<u32, ResolvedConfig>,
) -> slicer_ir::ScopedConfigTiers {
    let project = |configs: &BTreeMap<u32, ResolvedConfig>| {
        configs
            .iter()
            .map(|(index, config)| (*index, config.to_config_map()))
            .collect()
    };
    slicer_ir::ScopedConfigTiers {
        topology: slicer_ir::ConfigTopology {
            tool_count: topology.tool_count,
            extruder_count: topology.extruder_count,
            filament_map: topology.filament_map.clone(),
        },
        tools: project(tool_configs),
        extruders: project(extruder_configs),
    }
}

fn run_pipeline_fork(
    opts: &SliceRunOptions,
    channel: &ProgressChannel,
    config: PipelineConfig,
    config_source: &std::collections::HashMap<String, ConfigValue>,
    registry: &slicer_config::ConfigSchemaRegistry,
    scoped_config: &slicer_config::ScopedConfig,
    expansion_context: &ExpansionContext,
    topology: &ToolTopology,
    tool_configs: &BTreeMap<u32, ResolvedConfig>,
    extruder_configs: &BTreeMap<u32, ResolvedConfig>,
    profile: Option<&Arc<ProfileAggregator>>,
    lifecycle: &crate::preparation_lifecycle::PrintPreparationScope,
    #[cfg(feature = "report")] dag_snapshot: Option<crate::report::ReportDagSnapshot>,
) -> Result<crate::pipeline::PipelineOutput, SliceRunError> {
    let sink_arc = Arc::clone(&channel.sink);
    let scoped_selection = scoped_selection_sources(topology, tool_configs, extruder_configs);
    let expansion_authority = ConfigExpansionAuthority {
        registry,
        scoped: scoped_config,
        expansion: expansion_context,
        topology: Some(topology),
        scoped_selection: Some(&scoped_selection),
    };

    // Profiling needs the adapter even under `--no-progress-events`: it is the
    // only thing that sees every module bracket. Nothing reaches stderr in that
    // case — the channel's emitter is a `NullEmitter` — so the flag keeps its
    // meaning while `--profile --no-progress-events` still produces a summary
    // for the caller to print.
    let progress_pi = if opts.progress_events || profile.is_some() {
        let tier = if opts.instrument_stderr {
            ProgressTier::Instrumented
        } else {
            ProgressTier::Core
        };
        let sink_dyn: Arc<dyn LayerProgressSink + Send + Sync> =
            Arc::clone(&sink_arc) as Arc<dyn LayerProgressSink + Send + Sync>;
        let pi =
            ProgressPipelineInstrumentation::with_tier(sink_dyn, channel.slice_id.clone(), tier);
        // Profiling rides the progress adapter because that is where every
        // module bracket already lands. It is independent of `tier`: a
        // `--profile` run without `--instrument-stderr` still folds marks, it
        // just does not emit the per-module timing events.
        Some(match profile {
            Some(agg) => pi.with_profiling(Arc::clone(agg), opts.profile_verbose),
            None => pi,
        })
    } else {
        None
    };

    // The registry-driven CONFIG_BLOCK projection is computed once and handed
    // to every arm: the pre-resolved map is the effective config surface, so
    // the production path never falls back to the legacy raw overlay (which
    // leaked undeclared extension keys and the four `config_block = false`
    // keys). `registry` is only borrowed here, so the projection outlives each
    // call without changing any public signature.
    //
    // Claim selection affects dispatch, not the reconciled config schema.
    // Packet 06's projection emits effective values for every non-omitted
    // registered key, including keys declared only by a claim-losing module.
    //
    // ADR-0075: the two-tier projection restores the authored per-index shape
    // of every `vector_scope` key. A single-tool/single-extruder print renders
    // byte-identically to the plain registry projection.
    let config_block = registry.config_block_map_with_scopes(
        &config.default_resolved_config,
        extruder_configs,
        tool_configs,
        topology,
    );

    let result = match (opts.report.as_ref(), progress_pi.as_ref()) {
        #[cfg(feature = "report")]
        (Some(report_path), maybe_progress_pi) => {
            if let Some(parent) = report_path.parent() {
                if let Err(e) = std::fs::create_dir_all(parent) {
                    eprintln!(
                        "warning: failed to create report parent directory {}: {e}",
                        parent.display()
                    );
                }
            }
            report_alloc::enable();
            let report_collector = Arc::new(Collector::new_with_verbose(
                opts.model_label.clone(),
                opts.report_verbose,
            ));
            if let Some(snap) = dag_snapshot {
                report_collector.set_dag_snapshot(snap);
            }
            let r = if let Some(progress_pi) = maybe_progress_pi {
                let composite = CompositeInstrumentation::new(
                    progress_pi as &dyn crate::instrumentation::PipelineInstrumentation,
                    report_collector.as_ref()
                        as &dyn crate::instrumentation::PipelineInstrumentation,
                );
                run_pipeline_with_instrumentation_authority(
                    config,
                    config_source,
                    sink_arc.as_ref(),
                    &composite,
                    expansion_authority,
                    Some(&config_block),
                    Some(lifecycle),
                )
            } else {
                run_pipeline_with_instrumentation_authority(
                    config,
                    config_source,
                    sink_arc.as_ref(),
                    report_collector.as_ref(),
                    expansion_authority,
                    Some(&config_block),
                    Some(lifecycle),
                )
            };
            report_alloc::disable();
            if let Err(e) = report_collector.finish_and_render_to(report_path) {
                eprintln!("warning: failed to write slicer report: {e}");
            }
            r
        }
        #[cfg(not(feature = "report"))]
        (Some(_), _) => {
            return Err(SliceRunError::internal(
                "--report support not compiled (build with default features or --features report)"
                    .to_string(),
            ));
        }
        (None, Some(progress_pi)) => run_pipeline_with_instrumentation_authority(
            config,
            config_source,
            sink_arc.as_ref(),
            progress_pi,
            expansion_authority,
            Some(&config_block),
            Some(lifecycle),
        ),
        (None, None) => run_pipeline_with_raw_config_authority(
            config,
            config_source,
            sink_arc.as_ref(),
            expansion_authority,
            Some(&config_block),
            Some(lifecycle),
        ),
    };

    result.map_err(|e| {
        if opts
            .cancel_flag
            .as_ref()
            .is_some_and(|f| f.load(std::sync::atomic::Ordering::Relaxed))
        {
            channel.sink.record(ProgressEvent::cancelled(
                channel.slice_id.clone(),
                now_unix_ms(),
            ));
        }
        SliceRunError::internal(format!("{e}"))
    })
}

/// Whole-print statistics for the `slice_stats` progress event (packet 169).
///
/// Derived in [`run_slice`] from `slicer_gcode::estimate_print` over the
/// final postpass `GCodeIR` plus the resolved config
/// (`filament_density`, `initial_layer_print_height`).
#[derive(Debug, Clone, PartialEq)]
pub struct SliceStatsInputs {
    /// Estimated print time in whole seconds.
    pub gcode_prediction_seconds: u64,
    /// Estimated filament weight in grams; `None` when `filament_density`
    /// is not configured (the event key is then omitted entirely).
    pub gcode_weight_grams: Option<f64>,
    /// Total filament length across all tools, in mm.
    pub gcode_filament_length_mm: f64,
    /// Number of emitted layers (`GCodeIR.metadata.layer_count`).
    pub layer_count: u32,
    /// First layer height in mm (`ResolvedConfig.initial_layer_print_height`).
    pub first_layer_height_mm: f32,
    /// Extruded volume per extruder index, in mm³.
    pub extruded_volume_mm3: std::collections::BTreeMap<u32, f64>,
    /// Number of tool changes in the print.
    pub toolchange_count: u32,
}

/// Production end-of-slice emission path (packet 169 Step 3).
///
/// Records exactly one `slice_stats` event (when `stats` is `Some`, i.e. the
/// slice produced a G-code artifact — including degraded-but-successful
/// runs), strictly followed by exactly one `slice_complete` event built from
/// the sink's [`SliceEventCollector`] aggregate counts. `slice_complete`
/// status stays `Ok` even when degraded — "degraded success" is signalled by
/// the degraded flag plus `non_fatal_error_count` (docs/09 §Required Events).
///
/// Public so integration tests can assert the emitted JSONL stream from the
/// same code path `run_slice` uses in production.
pub fn emit_end_of_slice_events(
    sink: &RuntimeProgressSink,
    slice_id: &str,
    wallclock_ms: u64,
    stats: Option<SliceStatsInputs>,
) {
    if let Some(s) = stats {
        sink.record(ProgressEvent::slice_stats(
            slice_id.to_string(),
            now_unix_ms(),
            s.gcode_prediction_seconds,
            s.gcode_weight_grams,
            s.gcode_filament_length_mm,
            s.layer_count,
            s.first_layer_height_mm,
            s.extruded_volume_mm3,
            s.toolchange_count,
        ));
    }

    let (fatal, non_fatal, degraded) = {
        let collector = sink.collector();
        let c = collector
            .lock()
            .expect("slice event collector mutex poisoned");
        (c.fatal_count(), c.non_fatal_count(), c.is_degraded())
    };
    sink.record(ProgressEvent::slice_complete(
        slice_id.to_string(),
        now_unix_ms(),
        wallclock_ms,
        ProgressStatus::Ok,
        degraded,
        fatal,
        non_fatal,
    ));
}

/// Extensions for the ordinary entry points.
///
/// An integrated module that declares `[preparation]` cannot be frozen from a
/// plain artifact: `freeze_native` rejects it with `MissingExport`. The
/// generated prepared pairs therefore have to travel with every run that may
/// select such a module, not only with runs that explicitly ask for views. The
/// registry accessor returns an empty vector when the integrated
/// `lightning-infill` feature is off, so this stays inert in builds without
/// prepared integrated modules.
fn default_runtime_extensions() -> crate::preparation_lifecycle::SliceRuntimeExtensions {
    crate::preparation_lifecycle::SliceRuntimeExtensions::default()
        .with_prepared_native(slicer_integrated_modules::prepared_native_entries())
}

/// One-shot slice. Drives the pipeline end-to-end and returns the produced G-code.
///
/// Composes the 4-way instrumentation fork (report, progress, both, none)
/// internally based on `opts.report` and `opts.instrument_stderr`.
pub fn run_slice(opts: SliceRunOptions) -> Result<SliceOutcome, SliceRunError> {
    run_slice_with_runtime_extensions(opts, default_runtime_extensions())
}

/// Run the ordinary slice with print-private artifact registrations and hooks.
pub fn run_slice_with_runtime_extensions(
    opts: SliceRunOptions,
    extensions: crate::preparation_lifecycle::SliceRuntimeExtensions,
) -> Result<SliceOutcome, SliceRunError> {
    match run_slice_shared(
        opts,
        None,
        extensions,
        SliceCompletion::FullSlice,
        SliceExportOptions::default(),
        None,
    )
    .map_err(into_slice_run_error)?
    {
        SliceRunResult::FullSlice(outcome) => Ok(*outcome),
        SliceRunResult::PreparationOnly(_) | SliceRunResult::PreparationVisual(_) => {
            unreachable!("full slice requested")
        }
    }
}

/// Run one slice with explicit frontend export behavior.
///
/// RPC callers select `CompatProfile::Neutral` and `capture_preview: true`;
/// the legacy CLI can select either profile while leaving preview capture off.
pub fn run_slice_with_export_options(
    opts: SliceRunOptions,
    export: SliceExportOptions,
) -> Result<SliceOutcome, SliceRunError> {
    run_slice_with_export_options_and_emitter(opts, export, None)
}

/// Run one slice with explicit frontend export behavior and an injected
/// progress emitter.
///
/// The emitter replaces the default stderr JSONL sink when `Some`. Progress
/// events are still generated only when [`SliceRunOptions::progress_events`]
/// is enabled (or profiling requests the instrumentation adapter). Transport
/// adapters such as `pnp-wasm` use this to forward slice progress without
/// touching stdio.
///
/// # Errors
///
/// Returns any slice failure exactly as [`run_slice`] does.
pub fn run_slice_with_export_options_and_emitter(
    opts: SliceRunOptions,
    export: SliceExportOptions,
    progress_emitter: Option<Arc<dyn ProgressEventEmitter>>,
) -> Result<SliceOutcome, SliceRunError> {
    match run_slice_shared(
        opts,
        None,
        default_runtime_extensions(),
        SliceCompletion::FullSlice,
        export,
        progress_emitter,
    )
    .map_err(into_slice_run_error)?
    {
        SliceRunResult::FullSlice(outcome) => Ok(*outcome),
        SliceRunResult::PreparationOnly(_) | SliceRunResult::PreparationVisual(_) => {
            unreachable!("full slice requested")
        }
    }
}

/// Run the full validated startup and committed preparation prefix, snapshot
/// metadata, then dispose without entering any Layer or synthetic consumer.
pub fn run_slice_preparation_capture(
    opts: SliceRunOptions,
    extensions: crate::preparation_lifecycle::SliceRuntimeExtensions,
) -> Result<crate::preparation_lifecycle::PreparationCapture, SliceRunError> {
    match run_slice_shared(
        opts,
        None,
        extensions,
        SliceCompletion::PreparationOnly,
        SliceExportOptions::default(),
        None,
    )
    .map_err(into_slice_run_error)?
    {
        SliceRunResult::PreparationOnly(capture) => Ok(capture),
        SliceRunResult::FullSlice(_) | SliceRunResult::PreparationVisual(_) => {
            unreachable!("preparation capture requested")
        }
    }
}

/// Run one real prepared print and capture requested typed preparation views
/// plus selected-layer stage taps, through the shared startup prefix.
///
/// The requested views live on `extensions` (see
/// [`SliceRuntimeExtensions::with_preparation_views`]); `layers` and
/// `stage_taps` select the render/execution evidence. Preparation runs exactly
/// once: this facade never starts an independent preparation-only slice and a
/// second slice to compare output.
///
/// Request shape, owner/view declarations and layer/eligibility resolution all
/// fail closed before module invocation. Postpass taps are rejected explicitly
/// until the whole-print capture closure is forwarded (Step 13).
///
/// [`SliceRuntimeExtensions::with_preparation_views`]:
///     crate::preparation_lifecycle::SliceRuntimeExtensions::with_preparation_views
pub fn run_slice_preparation_visual_capture(
    opts: SliceRunOptions,
    extensions: crate::preparation_lifecycle::SliceRuntimeExtensions,
    layers: Vec<u32>,
    stage_taps: Vec<StageId>,
) -> Result<
    crate::preparation_lifecycle::PreparationVisualCapture,
    crate::preparation_lifecycle::PreparationVisualCaptureError,
> {
    validate_preparation_visual_request(&layers, &stage_taps)?;
    match run_slice_shared(
        opts,
        None,
        extensions,
        SliceCompletion::PreparationVisual { layers, stage_taps },
        SliceExportOptions::default(),
        None,
    )? {
        SliceRunResult::PreparationVisual(capture) => Ok(capture),
        SliceRunResult::FullSlice(_) | SliceRunResult::PreparationOnly(_) => {
            unreachable!("preparation visual capture requested")
        }
    }
}

/// Reject malformed visual requests before the slice starts.
///
/// Owner/view declaration and owner support are validated at freeze time
/// (`freeze_selected_preparation_bindings`), layer and eligibility resolution
/// after the committed selection. This function owns only request-shape and
/// tap-class checks, which need no scheduler state.
fn validate_preparation_visual_request(
    layers: &[u32],
    stage_taps: &[StageId],
) -> Result<(), PreparationVisualCaptureError> {
    use crate::preparation_lifecycle::PreparationVisualCaptureError as VisualError;

    if layers.is_empty() {
        return Err(VisualError::InvalidRequest {
            detail: "no global layer indices requested".into(),
        });
    }
    let mut seen_layers = std::collections::HashSet::new();
    for &global_layer_index in layers {
        if !seen_layers.insert(global_layer_index) {
            return Err(VisualError::InvalidRequest {
                detail: format!("duplicate global layer index {global_layer_index}"),
            });
        }
    }

    let mut seen_taps = std::collections::HashSet::new();
    for tap in stage_taps {
        if tap.is_empty() {
            return Err(VisualError::InvalidRequest {
                detail: "empty stage tap".into(),
            });
        }
        if !seen_taps.insert(tap.as_str()) {
            return Err(VisualError::InvalidRequest {
                detail: format!("duplicate stage tap '{tap}'"),
            });
        }
        if crate::layer_executor::POSTPASS_TAP_STAGE_IDS.contains(&tap.as_str()) {
            return Err(VisualError::Slice(SliceRunError::visual_capture(format!(
                "preparation visual capture: whole-print postpass tap '{tap}' is not forwarded by \
                 the Step 12 truncated capture path; Step 13 must route it through the existing \
                 whole-print closure (seam: crates/slicer-runtime/src/pipeline.rs::\
                 run_pipeline_until_preparation's postpass branch over \
                 crates/slicer-runtime/src/layer_executor.rs::execute_postpass_with_capture)"
            ))));
        }
        let known = crate::layer_executor::SUPPORTED_TAP_STAGE_IDS.contains(&tap.as_str())
            || crate::layer_executor::BLACKBOARD_TAP_STAGE_IDS.contains(&tap.as_str());
        if !known {
            return Err(VisualError::InvalidRequest {
                detail: format!("unsupported stage tap '{tap}'"),
            });
        }
    }
    Ok(())
}

enum SliceCompletion {
    FullSlice,
    PreparationOnly,
    PreparationVisual {
        layers: Vec<u32>,
        stage_taps: Vec<StageId>,
    },
}

enum SliceRunResult {
    FullSlice(Box<SliceOutcome>),
    PreparationOnly(crate::preparation_lifecycle::PreparationCapture),
    PreparationVisual(crate::preparation_lifecycle::PreparationVisualCapture),
}

/// Test-support entry point that lets callers inspect the same collector used
/// by [`run_slice`], including when the pipeline returns an error.
#[doc(hidden)]
pub fn run_slice_with_collector(
    opts: SliceRunOptions,
    collector: Option<Arc<Mutex<SliceEventCollector>>>,
) -> Result<SliceOutcome, SliceRunError> {
    match run_slice_shared(
        opts,
        collector,
        default_runtime_extensions(),
        SliceCompletion::FullSlice,
        SliceExportOptions::default(),
        None,
    )
    .map_err(into_slice_run_error)?
    {
        SliceRunResult::FullSlice(outcome) => Ok(*outcome),
        SliceRunResult::PreparationOnly(_) | SliceRunResult::PreparationVisual(_) => {
            unreachable!("full slice requested")
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn read_config_path(
    path: &Path,
) -> Result<std::collections::HashMap<String, ConfigValue>, PreparationVisualCaptureError> {
    let text = std::fs::read_to_string(path).map_err(|error| {
        PreparationVisualCaptureError::Slice(SliceRunError::config_ingestion(format!(
            "failed to read --config file: {error}"
        )))
    })?;
    parse_cli_config_source(&text).map_err(|error| {
        PreparationVisualCaptureError::Slice(SliceRunError::config_ingestion(format!(
            "failed to parse --config: {error}"
        )))
    })
}

#[cfg(target_arch = "wasm32")]
fn read_config_path(
    path: &Path,
) -> Result<std::collections::HashMap<String, ConfigValue>, PreparationVisualCaptureError> {
    Err(PreparationVisualCaptureError::Slice(
        SliceRunError::config_ingestion(format!(
            "config path '{}' requires filesystem access; pass config values in memory",
            path.display()
        )),
    ))
}

fn run_slice_shared(
    opts: SliceRunOptions,
    collector: Option<Arc<Mutex<SliceEventCollector>>>,
    extensions: crate::preparation_lifecycle::SliceRuntimeExtensions,
    completion: SliceCompletion,
    export: SliceExportOptions,
    progress_emitter: Option<Arc<dyn ProgressEventEmitter>>,
) -> Result<SliceRunResult, PreparationVisualCaptureError> {
    let t0 = Instant::now();
    let channel = build_progress_channel(opts.progress_events, collector, progress_emitter);
    let (extension_registrations, anchored_entities, lifecycle) = extensions.into_run_parts(
        opts.instrument_stderr || opts.report.is_some() || opts.profile,
        matches!(
            &completion,
            SliceCompletion::PreparationOnly | SliceCompletion::PreparationVisual { .. }
        ),
    );
    let mut visual_completion = match &completion {
        SliceCompletion::PreparationVisual { layers, stage_taps } => {
            Some(crate::pipeline::PreparationVisualCompletion {
                layers: layers.clone(),
                stage_taps: stage_taps.clone(),
                parts: None,
                error: None,
            })
        }
        SliceCompletion::FullSlice | SliceCompletion::PreparationOnly => None,
    };

    // Fuel-based profiling (ADR-0055). The aggregator's existence is the single
    // switch: nothing downstream records anything without it. The native sink
    // is installed here too so host built-ins report under the same
    // `polygon_ops::*` vocabulary the guests use — with wall-clock only, since
    // native code is not fuel-metered.
    let profile = opts.profile.then(|| {
        if !crate::profiling_report::begin_native_profiling() {
            eprintln!(
                "warning: another slicer-core profiling sink is already installed; \
                 host built-in attribution will be unavailable this run"
            );
        }
        Arc::new(ProfileAggregator::new())
    });

    // Mesh is pre-loaded by the caller (see SliceRunOptions::mesh).
    let mesh_ir = Arc::clone(&opts.mesh);

    // Parse user-facing JSON config (empty map when not supplied).
    let mut config_source = match opts.config_path.as_ref() {
        Some(path) => read_config_path(path)?,
        None => std::collections::HashMap::new(),
    };

    // Seed model-derived config (e.g. the 3MF project's filament_colour) as
    // defaults: only fill keys the user did not set explicitly via --config.
    //
    // `post_process` is deliberately excluded. It names host commands to run
    // against the exported artifact, and a 3MF carries the full print config in
    // `project_settings.config`, so honouring it from a model file would let a
    // downloaded model execute arbitrary commands on the slicing machine.
    // Canonical runs the model's value; only an explicit `--config` value is
    // honoured here (deliberate divergence, DEV-206).
    for (key, value) in &opts.config_overrides {
        if key == "post_process" {
            if !config_source.contains_key(key) {
                eprintln!(
                    "warning: ignoring post_process from model metadata; set it in the slice config file instead"
                );
            }
            continue;
        }
        config_source
            .entry(key.clone())
            .or_insert_with(|| value.clone());
    }

    // Seed `<plate>` metadata from a 3MF model when the caller did not already
    // supply it via `--config` or `config_overrides` (ticket 09, P1.0).
    #[cfg(not(target_arch = "wasm32"))]
    let model_path = Path::new(&opts.model_label);
    #[cfg(not(target_arch = "wasm32"))]
    if model_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("3mf"))
        && model_path.is_file()
    {
        if let Some(plate_meta) = slicer_model_io::read_3mf_plate_metadata(model_path) {
            for (key, value) in plate_meta {
                if key == "imex_parallel_mode" || key == "imex_head_filament_map" {
                    config_source
                        .entry(key)
                        .or_insert_with(|| ConfigValue::String(value));
                }
            }
        }
    }

    // IMEX / iXex multi-gantry validation & planning (ticket 09, P1.0–P1.2).
    // Runs before config resolution so non-identity `imex_head_filament_map` or
    // unsupported `Span` (S) roles fail loudly before slicing starts, and so
    // `{imex_mode}`, `{imex_mode_index}`, `{imex_mode_gcode}` expand inside
    // `machine_start_gcode` and other custom G-code templates.
    let imex_plan = {
        let imex_cfg = ResolvedConfig::imex_config_from_source(&config_source)
            .map_err(|e| SliceRunError::config_ingestion(format!("{e}")))?;
        let plate_mode = match config_source.get("imex_parallel_mode") {
            Some(ConfigValue::String(s)) => s.clone(),
            _ => String::new(),
        };
        let plate_head_map = match config_source.get("imex_head_filament_map") {
            Some(ConfigValue::String(s)) => s.clone(),
            _ => String::new(),
        };
        let bed_shape: Vec<f64> = match config_source
            .get("printable_area")
            .or_else(|| config_source.get("bed_shape"))
        {
            Some(ConfigValue::List(items)) => {
                let mut coords = Vec::with_capacity(items.len() * 2);
                for v in items {
                    match v {
                        ConfigValue::Float(f) => coords.push(*f),
                        ConfigValue::Int(i) => coords.push(*i as f64),
                        ConfigValue::String(s) => {
                            if let Some((x, y)) = slicer_ir::parse_orca_point_string(s) {
                                coords.push(x);
                                coords.push(y);
                            } else if let Ok(f) = s.trim().parse::<f64>() {
                                coords.push(f);
                            }
                        }
                        _ => {}
                    }
                }
                coords
            }
            _ => Vec::new(),
        };
        let plan =
            slicer_ir::imex::resolve_imex_plan(&imex_cfg, &plate_mode, &plate_head_map, &bed_shape)
                .map_err(|e| SliceRunError::config_resolution(format!("{e}")))?;
        for w in &plan.warnings {
            eprintln!("warning: {w}");
        }
        if plan.active {
            for tpl_key in [
                "machine_start_gcode",
                "machine_end_gcode",
                "filament_start_gcode",
                "filament_end_gcode",
                "change_filament_gcode",
            ] {
                if let Some(ConfigValue::String(raw)) = config_source.get(tpl_key).cloned() {
                    let expanded = slicer_ir::imex::expand_imex_placeholders(&raw, &plan);
                    config_source.insert(tpl_key.to_string(), ConfigValue::String(expanded));
                }
            }
        }
        plan
    };

    // Belt printers (ticket 10, P2.2): rotate the plate into the slicing frame
    // and lift it so the belt floor starts at Z = 0. This must happen before
    // config resolution — `resolve_runtime_scopes` bakes per-object heights
    // and layer Z tops from the mesh extents. The lift is host-computed and
    // published as `belt_z_shift` (overwriting any stray user value) so the
    // emitter's back-transform and the belt-floor-aware modules read the same
    // frame. `belt_printer = 0` is a no-op.
    let mesh_ir = {
        let belt = belt_config_from_source(&config_source)
            .map_err(|e| SliceRunError::config_ingestion(format!("{e}")))?;
        // A raft is a stack of flat layers under the part; on a belt the first
        // slicing layers are tilted planes that meet the belt only along a
        // strip, so a raft has nothing to stand on. Upstream refuses it in
        // Print::validate and the GUI resets it; refuse it here by name.
        if belt.belt_printer {
            let raft = match config_source.get("support_raft_layers") {
                Some(ConfigValue::Int(n)) => *n,
                Some(ConfigValue::Float(f)) => *f as i64,
                _ => 0,
            };
            if raft > 0 {
                return Err(SliceRunError::config_ingestion(format!(
                    "support_raft_layers={raft}: rafts are not available on belt printers (belt_printer=1)"
                ))
                .into());
            }
        }
        if belt.belt_printer {
            let mut owned = (*mesh_ir).clone();
            if belt.purge_tower_enabled {
                let bed_shape: Vec<f64> = match config_source
                    .get("printable_area")
                    .or_else(|| config_source.get("bed_shape"))
                {
                    Some(ConfigValue::List(items)) => items
                        .iter()
                        .filter_map(|v| match v {
                            ConfigValue::Float(f) => Some(*f),
                            ConfigValue::Int(i) => Some(*i as f64),
                            _ => None,
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                let purge_vol = match config_source
                    .get("prime_volume")
                    .or_else(|| config_source.get("wipe_tower_purge_volume"))
                {
                    Some(ConfigValue::Float(f)) => *f as f32,
                    Some(ConfigValue::Int(i)) => *i as f32,
                    _ => 10.0,
                };
                let lh = match config_source.get("layer_height") {
                    Some(ConfigValue::Float(f)) => *f as f32,
                    _ => 0.2,
                };
                let _ = slicer_ir::belt::inject_belt_purge_prism(
                    &mut owned, &belt, &bed_shape, purge_vol, lh,
                );
            }
            let z_shift = slicer_ir::belt::apply_forward_transform(&mut owned, &belt);
            config_source.insert(
                "belt_z_shift".to_string(),
                ConfigValue::Float(f64::from(z_shift)),
            );
            Arc::new(owned)
        } else {
            mesh_ir
        }
    };

    // Insert thumbnail_path into config_source when --thumbnail is supplied.
    if let Some(ref thumb_path) = opts.thumbnail {
        #[cfg(target_arch = "wasm32")]
        return Err(PreparationVisualCaptureError::Slice(SliceRunError::config_ingestion(
            format!("thumbnail '{}' requires filesystem access, which is unavailable in the wasm transport", thumb_path.display()),
        )));
        #[cfg(not(target_arch = "wasm32"))]
        config_source.insert(
            "thumbnail_path".to_string(),
            ConfigValue::String(thumb_path.to_string_lossy().to_string()),
        );
    }

    // Seed the host-injected `slice_has_paint` gate (classic-perimeters.toml
    // `[config.schema.slice_has_paint]`, "Slice contains painted regions
    // (host-injected)"): the module manifest declares this key expecting the
    // host to populate it, but nothing ever did, so `medial_axis_enabled`'s
    // painted-slice gate (added 2026-06-24 for exactly this boostvoronoi
    // instability) was permanently inert — `_config.get_bool("slice_has_paint")`
    // always saw `None` and fell back to `false` regardless of actual paint
    // data. Set `true` whenever any object in the mesh carries paint data;
    // never overrides an explicit user-supplied value.
    if mesh_ir.objects.iter().any(|o| o.paint_data.is_some())
        && !config_source.contains_key("slice_has_paint")
    {
        config_source.insert("slice_has_paint".to_string(), ConfigValue::Bool(true));
    }

    // MMU wipe-tower auto-enable (diagnose 2026-06-24, gap #3). OrcaSlicer turns
    // on a prime/wipe tower automatically for multi-tool prints so colour
    // transitions are purged off-part. Mirror that: if the model paints >= 2
    // distinct tool indices and the user did NOT explicitly set
    // `enable_prime_tower`, enable it. Single-colour / unpainted prints keep the
    // default (false) and are unaffected. (The wipe-tower module is fully
    // implemented and wired; it was simply gated off by the resolved-config
    // default of `false` with no auto-enable signal.)
    if !config_source.contains_key("enable_prime_tower")
        && paint_references_multiple_tools(&mesh_ir)
    {
        config_source.insert("enable_prime_tower".to_string(), ConfigValue::Bool(true));
    }

    // Filament-change travel path (packet 05 / `start_end_points`): on a
    // multi-tool slice the host computes canonical
    // `GCode.cpp::get_path_of_change_filament` from `start_end_points`,
    // `bed_exclude_area` and every object's world-space XY bounds, then seeds
    // the six `travel_point_*` keys into `config_source` (the
    // `slice_has_paint` host-injected-key pattern). `machine-gcode-emit`
    // declares those keys, so its existing `config.keys()` placeholder sweep
    // resolves them without a third lookup source (ADR-0050 §2). Single-tool
    // prints get no injection and stay byte-identical.
    if paint_references_multiple_tools(&mesh_ir) {
        let object_xy_bounds: Vec<ObjectXyBounds> = mesh_ir
            .objects
            .iter()
            .filter_map(object_world_xy_bounds)
            .collect();
        let start_end_points = read_optional_float_list(&config_source, "start_end_points");
        let bed_exclude_area = read_optional_float_list(&config_source, "bed_exclude_area");
        let points = compute_travel_path(
            start_end_points.as_deref(),
            bed_exclude_area.as_deref(),
            &object_xy_bounds,
        );
        for (key, value) in [
            ("travel_point_1_x", points[0].0),
            ("travel_point_1_y", points[0].1),
            ("travel_point_2_x", points[1].0),
            ("travel_point_2_y", points[1].1),
            ("travel_point_3_x", points[2].0),
            ("travel_point_3_y", points[2].1),
        ] {
            config_source.insert(key.to_string(), ConfigValue::Float(value));
        }
    }

    // Discover and plan every module under --module-dir.
    let search_roots = assemble_search_roots(&opts.module_dirs, opts.no_default_module_paths);
    // Config-aware loader: resolves the `perimeter-generator` claim
    // collision (classic-perimeters vs arachne-perimeters) via the user's
    // `wall_generator` config key rather than alphabetical module-id order
    // (packet 112 Step 10 — see `load_live_modules_for_plan_with_config`'s
    // doc comment for the production defect this closes).
    // `opts.profile` reaches every guest through this one engine: it turns on
    // `consume_fuel` *and* is what `profile-enabled` answers with.
    let (mut integrated_regs, mut native_entries) = if opts.no_integrated_modules {
        (Vec::new(), Vec::new())
    } else {
        (
            slicer_integrated_modules::integrated_registrations(),
            slicer_integrated_modules::native_entries(),
        )
    };
    // Suppress only the selected extension's same-ID built-in pair. Claim
    // overlap belongs to the scheduler's config-aware arbitration below.
    let extension_modules =
        slicer_scheduler::load_modules_from_roots_with_integrated(&[], &extension_registrations)
            .map_err(|error| {
                SliceRunError::module_loading(format!("invalid extension registration: {error:?}"))
            })?;
    let builtins = slicer_scheduler::load_modules_from_roots_with_integrated(&[], &integrated_regs)
        .map_err(|error| {
            SliceRunError::module_loading(format!("invalid integrated registration: {error:?}"))
        })?;
    let extension_winners = slicer_scheduler::load_modules_from_roots_with_integrated(
        &search_roots,
        &extension_registrations,
    )
    .map_err(|error| {
        SliceRunError::module_loading(format!("extension provenance discovery: {error:?}"))
    })?;
    let suppressed: std::collections::HashSet<_> = builtins
        .modules
        .iter()
        .filter(|builtin| {
            extension_winners
                .modules
                .iter()
                .filter(|winner| {
                    extension_modules
                        .modules
                        .iter()
                        .any(|candidate| candidate.id() == winner.id())
                })
                .any(|extension| builtin.id() == extension.id())
        })
        .map(|module| module.id().to_owned())
        .collect();
    integrated_regs.retain(|registration| {
        let manifest: toml::Value = registration
            .manifest_toml
            .parse()
            .expect("validated manifest");
        !suppressed.contains(
            manifest["module"]["id"]
                .as_str()
                .expect("validated module id"),
        )
    });
    native_entries.retain(|(id, _)| !suppressed.contains(id));
    integrated_regs.extend(extension_registrations);
    native_entries.extend(
        lifecycle
            .prepared_native
            .iter()
            .map(|(id, entry, _)| (id.clone(), entry.stage)),
    );
    let manifest_first = load_live_modules_for_plan_manifest_first(
        &search_roots,
        num_cpus_guess(),
        &config_source,
        &opts.layer_ranges,
        opts.profile,
        &integrated_regs,
        &native_entries,
    )
    .map_err(|error| map_live_load_error(error, &search_roots))?;
    let discovered_modules = manifest_first.discovered_modules.clone();
    let disabled_modules = manifest_first.disabled_modules.clone();
    let registry_warnings = manifest_first.registry_warnings;
    let mut ingestion_warnings = manifest_first.ingestion.warnings;
    let mut scoped_config = manifest_first.ingestion.scoped;
    let typed_global_config = typed_global_config(&scoped_config);
    let mut loaded = manifest_first.live;
    // Resolution runs against the same manifest-first registry that typed the
    // authored deltas. Claim dedup drops a module from dispatch only, never
    // from the config schema, so a claim-losing module's keys stay declared
    // and resolvable instead of failing `admission_set` as undeclared.
    let registry = manifest_first.registry;
    ingestion_warnings.extend(merge_model_scopes(
        &registry,
        &mut scoped_config,
        mesh_ir.as_ref(),
    )?);
    for scope in publish_model_rotation(&mut scoped_config, mesh_ir.as_ref()) {
        log::warn!(
            target: "slicer_runtime::run",
            "authored model_rotation_deg statement in {scope:?} is shadowed by the host-published per-object rotation"
        );
    }
    append_config_startup_diagnostics(
        &mut loaded.diagnostics,
        &registry_warnings,
        &ingestion_warnings,
    );
    for diag in &loaded.diagnostics {
        eprintln!(
            "{level:?}: {path}: {msg}",
            level = diag.level,
            path = diag.path.display(),
            msg = diag.message,
        );
    }

    let config_bounds = ConfigBoundsIndex::try_from_modules(
        loaded.bindings.iter().map(|b| &b.module),
    )
    .map_err(|error| {
        SliceRunError::module_loading(format!("config registry assembly failed: {error}"))
    })?;
    let RuntimeResolvedScopes {
        topology,
        default_config: mut default_resolved_config,
        target_configs: mut resolved_configs_map,
        tool_configs: per_tool_configs_map,
        // ADR-0075: the per-extruder tier feeds the CONFIG_BLOCK's
        // `vector_scope = Extruder` reconstruction below.
        extruder_configs: per_extruder_configs_map,
        object_layer_configs,
        expansion_context,
        // Packet 18 (BUG-06): diagnostic only — no threshold or warning channel.
        #[cfg(test)]
            resolved_target_count: _,
    } = resolve_runtime_scopes(&registry, &mut scoped_config, mesh_ir.as_ref())?;
    // Packet orca-feature-gaps_25: canonical `Print::validate` spiral-vase
    // preconditions (copies, region compatibility, relative E).
    validate_spiral_mode_preconditions(&default_resolved_config, &mesh_ir.objects)?;
    // Packet 68: canonical 0-based logical-extruder -> physical-tool map,
    // validated fatally (negative / non-integer entries). Empty when unauthored.
    let physical_extruder_map = slicer_config::resolution::resolve_physical_extruder_map(
        &scoped_config,
    )
    .map_err(|error| SliceRunError::config_resolution(format!("physical_extruder_map: {error}")))?;
    validate_regional_lifecycle(
        &discovered_modules,
        &disabled_modules,
        &default_resolved_config,
        &resolved_configs_map,
    )?;
    validate_support_layer_heights(&resolved_configs_map)
        .map_err(|e| SliceRunError::config_resolution(format!("{e}")))?;
    slicer_config::resolution::validate_nozzle_hrc_keys(&scoped_config)
        .map_err(|e| SliceRunError::config_resolution(format!("{e}")))?;

    // Build-volume height gate. Canonical rejects the same condition in
    // `Print::validate` (`Print.cpp`); here it runs on the object's world-space
    // Z extent before slicing. Per-object config wins so a per-object
    // `printable_height` override is honoured, falling back to the global value.
    // The object's empty target (no modifier / paint / tool) is keyed by the
    // object id itself in the pre-resolved target map.
    for object in &mesh_ir.objects {
        let printable_height = resolved_configs_map
            .get(object.id.as_str())
            .unwrap_or(&default_resolved_config)
            .printable_height;
        slicer_model_io::loader::validate_printable_height(object, printable_height)
            .map_err(|e| SliceRunError::config_resolution(format!("{e}")))?;
    }

    // Sequential-print mode (`print_sequence = "by object"`). Canonical runs
    // `Print::sequential_print_clearance_valid` from `Print::validate`; the port
    // equivalent is `crate::sequential_print::validate_sequential_print_clearance`.
    // A validated arrangement now reaches the emitter's object-major driver
    // (`emit_gcode_for` in `crates/slicer-gcode/src/emit.rs`, packet 58).
    // `prepare_prepass_context` deliberately does not run this gate: it drives
    // prepass capture, not model G-code emission.
    let sequential = default_resolved_config
        .sequential_print_config()
        .map_err(|error| {
            SliceRunError::config_resolution(format!("sequential print config: {error}"))
        })?;
    crate::sequential_print::validate_sequential_print_clearance(&mesh_ir.objects, &sequential)
        .map_err(|error| SliceRunError::config_resolution(format!("{error}")))?;

    // Prime tower off under by-object printing. Canonical
    // `DynamicPrintConfig::normalize_fdm_2` (`src/libslic3r/PrintConfig.cpp`) clears
    // `enable_prime_tower` for `print_sequence == by object && num_objects > 1`
    // (suppressed only by smooth timelapse / wrapping detection, neither of which
    // this port models), because a tower sits inside the swept area of the
    // sequential toolhead. The multi-filament auto-enable above mutates the
    // authored source before resolution, so this override has to run after
    // `resolve_runtime_scopes` and before `layer_planning_objects` and the
    // pipeline; the wipe-tower module reads `enable_prime_tower` and returns early
    // when false, which retires the tower entities and the emitter's
    // `MissingToolchangePurge` guard together.
    //
    // Divergence 10 (packet 58): canonical counts **model objects**, while the port
    // counts `MeshIR.objects` (one per 3MF build item, i.e. per instance) — the same
    // quantity its by-object driver keys on.
    if sequential.print_sequence == PrintSequence::ByObject && mesh_ir.objects.len() > 1 {
        default_resolved_config.enable_prime_tower = false;
        for config in resolved_configs_map.values_mut() {
            config.enable_prime_tower = false;
        }
    }

    let module_config_source = typed_module_config_source(&config_source, &typed_global_config);
    let expanded_global_source =
        overlay_expanded_global(&module_config_source, &default_resolved_config);
    let layer_planning_objects = layer_planning_objects(&object_layer_configs);
    let dag_modules: Vec<crate::manifest::LoadedModule> =
        loaded.bindings.iter().map(|b| b.module.clone()).collect();

    // Static-DAG snapshot for the HTML report's "Pipeline (DAG)" section.
    // Captured here so it can borrow the same `dag_producers` slice the
    // validator builds below; the snapshot itself stores owned strings so
    // it can outlive that borrow.
    #[cfg(feature = "report")]
    let mut dag_snapshot: Option<crate::report::ReportDagSnapshot> = None;

    // 14-pass startup DAG validation, bracketed by phase_start/phase_complete
    // (validation) on the progress stream (docs/09 §Required Events). Fatal
    // failures emit a validation_error + phase_complete(fatal_error) before
    // bailing; advisories/warnings stay human-readable on stderr (the
    // validation_error wire event is fatal-only by construction).
    {
        use slicer_ir::CURRENT_SLICE_IR_SCHEMA_VERSION;

        let vstart = Instant::now();
        channel.sink.record(ProgressEvent::phase_start(
            channel.slice_id.clone(),
            ProgressPhase::Validation,
            now_unix_ms(),
        ));
        // Emit the fatal-failure triple (validation_error + fatal
        // phase_complete) for a given stable code/message. The caller bails
        // immediately afterwards.
        let emit_validation_failure = |code: u32, message: &str| {
            channel.sink.record(ProgressEvent::validation_error(
                channel.slice_id.clone(),
                now_unix_ms(),
                ProgressError {
                    code,
                    message: message.to_string(),
                    fatal: true,
                    suggestion: None,
                    reason: None,
                },
            ));
            channel.sink.record(ProgressEvent::phase_complete(
                channel.slice_id.clone(),
                ProgressPhase::Validation,
                now_unix_ms(),
                vstart.elapsed().as_millis() as u64,
                ProgressStatus::FatalError,
            ));
        };

        let mut dag_producers: Vec<&dyn Producer> = crate::runtime_builtins();
        dag_producers.extend(loaded.bindings.iter().map(|b| &b.module as &dyn Producer));

        #[cfg(feature = "report")]
        if opts.report.is_some() {
            dag_snapshot = Some(build_report_dag_snapshot(&dag_producers));
        }

        let mut stage_dags: Vec<StageDag> = Vec::with_capacity(loaded.sorted_stages.len());
        for stage_entry in &loaded.sorted_stages {
            match crate::dag::build_intra_stage_dag(stage_entry.stage_id.clone(), &dag_producers) {
                Ok(nodes) => stage_dags.push(StageDag {
                    stage: stage_entry.stage_id.clone(),
                    nodes,
                }),
                Err(err) => {
                    let msg = format!(
                        "intra-stage DAG construction failed for {}: {err:?}",
                        stage_entry.stage_id
                    );
                    emit_validation_failure(
                        crate::progress_events::VALIDATION_DAG_CONSTRUCTION_CODE,
                        &msg,
                    );
                    return Err(PreparationVisualCaptureError::Slice(
                        SliceRunError::plan_assembly(msg),
                    ));
                }
            }
        }

        // Build global-scope ClaimHolder entries from each loaded module's
        // declared claims. Generic claims with regional candidates retained
        // are represented by their default winner only; configured-holder
        // validation separately checks every regional override.
        let mut generic_claims = std::collections::BTreeSet::new();
        for config in std::iter::once(&default_resolved_config).chain(resolved_configs_map.values())
        {
            generic_claims.extend(
                config
                    .claim_holder_overrides()
                    .into_iter()
                    .map(|(claim, _)| claim.to_owned()),
            );
        }
        let legacy_defaults = slicer_scheduler::legacy_claim_holders(&default_resolved_config);
        let mut default_winners: BTreeMap<String, String> = BTreeMap::new();
        for claim in &generic_claims {
            let mut candidates: Vec<_> = dag_modules
                .iter()
                .filter(|module| module.claims().iter().any(|held| held == claim))
                .collect();
            candidates.sort_by(|left, right| left.id().cmp(right.id()));
            let winner = default_resolved_config
                .claim_holder_override(claim)
                .map(str::to_owned)
                .or_else(|| legacy_defaults.get(claim).cloned())
                .or_else(|| candidates.first().map(|module| module.id().to_owned()));
            if let Some(winner) = winner {
                default_winners.insert(claim.clone(), winner);
            }
        }
        let mut claim_holders = Vec::new();
        for module in &dag_modules {
            for claim in module.claims() {
                if generic_claims.contains(claim)
                    && default_winners.get(claim).is_some_and(|winner| {
                        !crate::validation::module_id_matches_holder(module.id(), winner)
                    })
                {
                    continue;
                }
                claim_holders.push(crate::validation::ClaimHolder {
                    claim: claim.clone(),
                    module_id: module.id().to_string(),
                    scope: crate::validation::ConflictScope::Global,
                });
            }
        }
        let host_version = crate::manifest::parse_semver(env!("CARGO_PKG_VERSION"))
            .expect("slicer-runtime CARGO_PKG_VERSION must be valid semver");
        let request = crate::validation::DagValidationRequest {
            modules: dag_modules.clone(),
            stage_dags,
            host_ir_schema_version: CURRENT_SLICE_IR_SCHEMA_VERSION,
            host_version,
            claim_holders,
            access_audits: Vec::new(),
        };
        let configured_fill_holders =
            configured_fill_holders(&default_resolved_config, &resolved_configs_map);
        let report =
            validate_startup_dag_with_configured_holders(&request, &configured_fill_holders);

        let holder_errors: Vec<_> = report
            .errors
            .iter()
            .filter(|diagnostic| {
                matches!(
                    &diagnostic.detail,
                    SchedulerError::UnmatchedClaimHolder { .. }
                        | SchedulerError::ClaimHolderDoesNotDeclareClaim { .. }
                )
            })
            .collect();
        if !holder_errors.is_empty() {
            let detail = holder_errors
                .iter()
                .map(|diagnostic| format!("{:?}", diagnostic.detail))
                .collect::<Vec<_>>()
                .join("; ");
            let msg = format!("startup DAG claim-holder validation failed: {detail}");
            emit_validation_failure(crate::progress_events::VALIDATION_CLAIM_HOLDER_CODE, &msg);
            return Err(PreparationVisualCaptureError::Slice(
                SliceRunError::plan_assembly(msg),
            ));
        }

        let version_errors: Vec<_> = report
            .errors
            .iter()
            .filter(|d| {
                matches!(
                    d.pass,
                    DagValidationPass::IrVersionCompatibility
                        | DagValidationPass::HostVersionCompatibility
                )
            })
            .collect();
        if !version_errors.is_empty() {
            let detail = version_errors
                .iter()
                .map(|d| format!("{:?}", d.detail))
                .collect::<Vec<_>>()
                .join("; ");
            let msg = format!("startup DAG version-compatibility validation failed: {detail}");
            emit_validation_failure(crate::progress_events::VALIDATION_VERSION_COMPAT_CODE, &msg);
            return Err(PreparationVisualCaptureError::Slice(
                SliceRunError::plan_assembly(msg),
            ));
        }

        for diag in &report.errors {
            if matches!(
                diag.pass,
                DagValidationPass::IrVersionCompatibility
                    | DagValidationPass::HostVersionCompatibility
            ) {
                continue;
            }
            eprintln!(
                "warning: startup DAG advisory ({:?}): {:?}",
                diag.pass, diag.detail
            );
        }
        for warning in &report.warnings {
            eprintln!(
                "warning: startup DAG ({:?}): {:?}",
                warning.pass, warning.detail
            );
        }

        channel.sink.record(ProgressEvent::phase_complete(
            channel.slice_id.clone(),
            ProgressPhase::Validation,
            now_unix_ms(),
            vstart.elapsed().as_millis() as u64,
            ProgressStatus::Ok,
        ));
    }

    freeze_selected_preparation_bindings(
        &lifecycle,
        &loaded,
        &integrated_regs,
        lifecycle.preparation_views(),
    )?;

    // Build wasm_handles side-table before consuming bindings.
    let wasm_handles: std::collections::HashMap<
        slicer_ir::ModuleId,
        (
            Arc<slicer_wasm_host::WasmInstancePool>,
            Option<Arc<slicer_wasm_host::WasmComponent>>,
            Option<slicer_sdk::native::NativeStageEntry>,
        ),
    > = loaded
        .bindings
        .iter()
        .map(|b| {
            (
                b.module.id().to_string(),
                (
                    Arc::clone(&b.instance_pool),
                    b.wasm_component.clone(),
                    b.native_entry,
                ),
            )
        })
        .collect();

    // ADR-0075: every leg — PrePass, PostPass and finalization, not only Layer,
    // which also caches a `LayerSelection` — must see the host-computed topology
    // and the per-tool / per-extruder child views. The projection therefore runs
    // before the plan binds each module's declared-filtered config view, and the
    // same value feeds every `ConfigExpansionAuthority` below.
    let scoped_selection =
        scoped_selection_sources(&topology, &per_tool_configs_map, &per_extruder_configs_map);

    let plan = build_live_execution_plan(
        loaded.sorted_stages,
        loaded.bindings,
        &default_resolved_config,
        Some(&scoped_selection),
        Arc::new(Vec::new()),
        Arc::new(std::collections::HashMap::new()),
        &mut loaded.diagnostics,
    )
    .map_err(|e| SliceRunError::plan_assembly(format!("failed to build execution plan: {e}")))?;

    let engine = Arc::clone(&loaded.engine);
    let flavor = match expanded_global_source.get("gcode_flavor") {
        Some(ConfigValue::String(value)) => GcodeFlavor::from_config_str(value),
        _ => GcodeFlavor::Marlin,
    };
    let (relative, support_tools) =
        resolved_host_options(&default_resolved_config, topology.tool_count);
    // Pre-slice multi-bed compatibility gate (`Print::validate`, `Print.cpp`):
    // runs before any pipeline execution, mirroring `validate_printable_height`
    // and `validate_sequential_print_clearance`.
    validate_bed_plate_compatibility(
        &default_resolved_config,
        &per_tool_configs_map,
        &mesh_ir.objects,
        &support_tools,
    )
    .map_err(PreparationVisualCaptureError::Slice)?;
    // Canonical `gcode_add_line_number` (`PrintConfig.cpp` coBool default 0).
    // `extract_bool` also accepts an `Int` 0/1, the hand-written-JSON spelling
    // `is_declared_bool_key` cannot classify; an absent or mistyped value keeps
    // the default, matching the sibling read above.
    let gcode_add_line_number = match config_source.get("gcode_add_line_number") {
        Some(value) => slicer_ir::resolved_config::extract_bool("gcode_add_line_number", value)
            .unwrap_or(DEFAULT_GCODE_ADD_LINE_NUMBER),
        None => DEFAULT_GCODE_ADD_LINE_NUMBER,
    };
    // Canonical `post_process` (`PrintConfig.cpp` coStrings): commands run
    // against the exported artifact after the file exists
    // (`PostProcessor.cpp::run_post_process_scripts`). Each script rewrites the
    // file in place, so the export must produce one — a stdout-only run has no
    // file to hand them, and silently skipping configured scripts is worse than
    // saying so.
    let post_process_scripts = parse_post_process_scripts(&config_source)?;
    if !post_process_scripts.is_empty() && opts.output_path.is_none() {
        return Err(PreparationVisualCaptureError::Slice(SliceRunError::config_ingestion(
            "post_process requires an output file: the configured scripts rewrite the exported G-code in place, so this run needs --output".to_string(),
        )));
    }
    // Canonical `filament_cost` (`PrintConfig.cpp` coFloats, default `{ 0. }`,
    // money/kg) is a whole-list per-filament price read as
    // `filament_cost.get_at(m_id)` by `Extruder::filament_cost` (`Extruder.cpp`)
    // and consumed only by the export statistics
    // (`DoExport::update_print_stats_and_format_filament_stats`, `GCode.cpp`).
    // A present-but-unparseable list keeps the unauthored shape (empty), so the
    // cost footer lines stay omitted exactly as at defaults.
    let filament_costs = match config_source.get("filament_cost") {
        Some(value) => slicer_ir::resolved_config::extract_float_list("filament_cost", value)
            .unwrap_or_default(),
        None => Vec::new(),
    };
    // ADR-0075: `nozzle_diameter` is a host runtime key resolved per extruder.
    // The expansion context already carries the print-wide absolute value the
    // registry seeded, so this seam reads that instead of re-parsing the raw
    // authored spelling — the list shape `["0.4", "0.6"]` has no single scalar
    // answer at the source map, and the raw read silently produced `0.4` for it.
    let nozzle_diameter_mm = expansion_context.nozzle_diameter_mm as f32;
    // Canonical `Flow::support_material_flow` fallback chain: authored value →
    // object `line_width` → nozzle diameter.
    let support_line_width_mm = resolve_support_line_width_mm(
        default_resolved_config.support_line_width,
        default_resolved_config.line_width as f32,
        nozzle_diameter_mm,
    );

    // Packet 169 Step 3: capture the estimator inputs the slice_stats event
    // needs before `default_resolved_config` / `per_tool_configs_map` are
    // moved into the pipeline config. Tool diameters mirror the emitter's own
    // `tool_configs` map (the estimator defaults missing tools to 1.75 mm).
    let estimator_limits = EstimatorLimits::from_config(&default_resolved_config);
    let stats_tool_diameters: std::collections::BTreeMap<u32, f32> = per_tool_configs_map
        .iter()
        .map(|(&tool, cfg)| (tool, cfg.filament_diameter))
        .collect();
    let stats_first_layer_height_mm = default_resolved_config.initial_layer_print_height as f32;
    // The print-wide density is captured before `default_resolved_config` moves
    // into the pipeline config; the per-tool values stay in
    // `per_tool_configs_map` (ADR-0075).
    let stats_global_filament_density = default_resolved_config.filament_density;
    // Packet orca-feature-gaps_69: capture the nozzle-hardness inputs before
    // `default_resolved_config` / the per-tier maps move into the pipeline.
    let nozzle_hrc_inputs = NozzleHrcInputs {
        global_nozzle_hrc: resolved_extension_int(&default_resolved_config, "nozzle_hrc")
            .unwrap_or(0),
        extruder_types: per_extruder_configs_map
            .iter()
            .map(|(&extruder, config)| {
                let nozzle_type = match config.extensions.get("nozzle_type") {
                    Some(ConfigValue::String(value)) => value.clone(),
                    _ => "undefine".to_owned(),
                };
                (extruder, nozzle_type)
            })
            .collect(),
        tool_required_hrc: per_tool_configs_map
            .iter()
            .map(|(&tool, config)| {
                (
                    tool,
                    resolved_extension_int(config, "required_nozzle_HRC").unwrap_or(0),
                )
            })
            .collect(),
        filament_map: topology.filament_map.clone(),
        extruder_count: topology.extruder_count,
    };

    let pipeline_config = PipelineConfig {
        cancel_flag: opts.cancel_flag.clone(),
        mesh_ir,
        plan,
        runners: PipelineStageRunners {
            prepass: Box::new(
                WasmRuntimeDispatcher::new(Arc::clone(&engine))
                    .with_layer_planning_objects(layer_planning_objects),
            ),
            layer: Box::new(crate::preparation_lifecycle::PreparedLayerStageRunner::new(
                Box::new(WasmRuntimeDispatcher::new(Arc::clone(&engine))),
                WasmRuntimeDispatcher::new(Arc::clone(&engine)),
                Arc::clone(&lifecycle),
            )),
            finalization: Box::new(WasmRuntimeDispatcher::new(Arc::clone(&engine))),
            postpass: Box::new(WasmRuntimeDispatcher::new(Arc::clone(&engine))),
            emitter: Box::new(
                // Wire the host `[speeds]` keys (Orca names, mm/s) from the
                // raw config into the emitter's feedrate table; without this
                // every F value was FeedrateConfig::default() scaled by module
                // speed factors.
                DefaultGCodeEmitter::new_with_config(
                    concat!("pnp_cli ", env!("CARGO_PKG_VERSION")).into(),
                    slicer_ir::FeedrateConfig::from_raw_config(&expanded_global_source),
                )
                .with_extrusion_mode(relative)
                .with_resolved_config(default_resolved_config.clone())
                .with_tool_configs(per_tool_configs_map.clone())
                .with_extruder_configs(per_extruder_configs_map.clone())
                .with_filament_map(topology.filament_map.clone())
                .with_filament_costs(filament_costs)
                .with_flavor(flavor)
                .with_compat_profile(export.compat_profile)
                .with_preview_capture(export.capture_preview)
                .with_imex_plan(imex_plan.clone()),
            ),
            serializer: Box::new(
                DefaultGCodeSerializer::with_extrusion_mode(relative)
                    .with_flavor(flavor)
                    .with_compat_profile(export.compat_profile)
                    .with_support_line_width(support_line_width_mm)
                    .with_physical_extruder_map(if imex_plan.active {
                        Vec::new()
                    } else {
                        physical_extruder_map
                    })
                    .with_filament_map(topology.filament_map.clone())
                    .with_manual_filament_change(default_resolved_config.manual_filament_change)
                    .with_imex_mode_gcode(
                        (imex_plan.active && !imex_plan.mode_gcode.trim().is_empty()).then(|| {
                            slicer_ir::imex::expand_imex_placeholders(
                                &imex_plan.mode_gcode,
                                &imex_plan,
                            )
                        }),
                    ),
            ),
        },
        support_tools,
        resolved_configs: Arc::new(resolved_configs_map),
        default_resolved_config: Arc::new(default_resolved_config),
        bounds: Arc::new(config_bounds),
        wasm_handles,
        anchored_entities,
    };

    // Run the pipeline through the 4-way instrumentation fork.
    let pipeline_result = if matches!(completion, SliceCompletion::PreparationOnly) {
        crate::pipeline::run_pipeline_until_preparation(
            pipeline_config,
            &expanded_global_source,
            channel.sink.as_ref(),
            &crate::instrumentation::NoopInstrumentation,
            Some(ConfigExpansionAuthority {
                registry: &registry,
                scoped: &scoped_config,
                expansion: &expansion_context,
                topology: Some(&topology),
                scoped_selection: Some(&scoped_selection),
            }),
            None,
            Some(lifecycle.as_ref()),
            true,
            true,
            None,
        )
        .map_err(|error| SliceRunError::internal(error.to_string()))
    } else if matches!(completion, SliceCompletion::PreparationVisual { .. }) {
        crate::pipeline::run_pipeline_until_preparation(
            pipeline_config,
            &expanded_global_source,
            channel.sink.as_ref(),
            &crate::instrumentation::NoopInstrumentation,
            Some(ConfigExpansionAuthority {
                registry: &registry,
                scoped: &scoped_config,
                expansion: &expansion_context,
                topology: Some(&topology),
                scoped_selection: Some(&scoped_selection),
            }),
            None,
            Some(lifecycle.as_ref()),
            true,
            false,
            visual_completion.as_mut(),
        )
        .map_err(|error| SliceRunError::internal(error.to_string()))
    } else {
        run_pipeline_fork(
            &opts,
            &channel,
            pipeline_config,
            &expanded_global_source,
            &registry,
            &scoped_config,
            &expansion_context,
            &topology,
            &per_tool_configs_map,
            &per_extruder_configs_map,
            profile.as_ref(),
            lifecycle.as_ref(),
            #[cfg(feature = "report")]
            dag_snapshot,
        )
        .map(Some)
    };

    // Fold the host built-ins' native marks in and stop recording, on both the
    // success and the failure path: leaving the sink recording would let a
    // later profiling-off run in the same process accumulate silently.
    let profile_summary: Option<ProfileSummary> = profile.as_ref().map(|agg| {
        crate::profiling_report::end_native_profiling(agg);
        agg.finish()
    });

    // Report the human channel's suppressed module-log repeats before
    // returning, on both the success and the failure path. `forward_module_logs`
    // collapses identical `(level, message)` pairs to one emission so a
    // per-call module warn cannot drown stderr; this is where the occurrence
    // counts land. The `--instrument-stderr` `module_log` stream is unaffected —
    // it carries every occurrence.
    slicer_wasm_host::dispatch::emit_module_log_repeat_summary();

    if matches!(completion, SliceCompletion::FullSlice) {
        // The pipeline joins module calls and synthetic host work before return.
        // Cleanup belongs to the run, not the lifetime of an outlet-held Arc.
        let cleanup = lifecycle.dispose_after_run();
        if pipeline_result.is_ok() {
            cleanup.map_err(|error| SliceRunError::internal(error.to_string()))?;
        }
        // Preserve an original failed/cancelled pipeline outcome even if cleanup
        // reports an invariant violation.
    }

    let pipeline_output = if let Some(visual) = visual_completion.as_mut() {
        match pipeline_result {
            Ok(Some(_)) => {
                let _ = lifecycle.dispose_after_run();
                return Err(PreparationVisualCaptureError::Slice(
                    SliceRunError::visual_capture(
                        "preparation visual capture: pipeline completed a non-visual output",
                    ),
                ));
            }
            Ok(None) => {
                if let Some(error) = visual.error.take() {
                    let _ = lifecycle.dispose_after_run();
                    return Err(error);
                }
                let parts = visual.parts.take().unwrap_or_default();
                let capture = lifecycle.capture_visual_and_dispose(
                    &visual.layers,
                    parts.executed_stage_ids,
                    parts.executed_layer_indices,
                    parts.captures,
                );
                match capture {
                    Ok(capture) => return Ok(SliceRunResult::PreparationVisual(capture)),
                    Err(error) => {
                        let _ = lifecycle.dispose_after_run();
                        return Err(error);
                    }
                }
            }
            Err(error) => {
                let typed = visual.error.take();
                // The projection sidecar is populated only by the host's own
                // projection validator, so a module error/trap/cancellation
                // never reaches it; the original typed/pipeline outcome wins.
                let projection =
                    lifecycle
                        .take_first_projection_failure()
                        .map(|(module_id, view, reason)| {
                            PreparationVisualCaptureError::ProjectionRejected {
                                module_id,
                                view,
                                reason,
                            }
                        });
                // Best-effort cleanup; the original typed/projection outcome wins.
                let _ = lifecycle.dispose_after_run();
                return Err(typed
                    .or(projection)
                    .unwrap_or(PreparationVisualCaptureError::Slice(error)));
            }
        }
    } else {
        let Some(pipeline_output) = pipeline_result? else {
            let capture = lifecycle
                .snapshot_and_dispose()
                .map_err(|error| SliceRunError::internal(error.to_string()))?;
            return Ok(SliceRunResult::PreparationOnly(capture));
        };
        pipeline_output
    };

    // Host support aggregation diagnostics are collected with the prepass
    // audit, but must also enter the slice event channel so a successful run
    // is visibly degraded to progress consumers.
    emit_host_support_diagnostics(
        &channel.sink,
        &channel.slice_id,
        &pipeline_output.prepass_audits,
    );

    let wallclock_ms = t0.elapsed().as_millis() as u64;

    // slice_stats + slice_complete (packet 169 Step 3): slice_stats is
    // emitted whenever the slice produced a G-code artifact (including
    // degraded-but-successful runs), strictly before the success-only,
    // exactly-once slice_complete (docs/09 §Required Events). On fatal
    // failure the stream ends at the error event with neither. Reuse the
    // `PrintEstimate` already computed by `DefaultGCodeEmitter` when
    // `GCodePostProcess` proved kinematic invariance and the estimator inputs
    // match; otherwise fall back to full `estimate_print`.
    let cached_estimate = crate::postpass::take_final_gcode_estimate();
    // Packet 02 step 6: take the final GCodeIR once — `take_final_gcode_ir`
    // is a take(), so a second call would return None. `SliceOutcome.layer_count`
    // and the slice_stats computation both read `PrintMetadata.layer_count`
    // from this one owned value; 0 when the stash is empty
    // (`stash_final_gcode_ir` runs on both postpass exits, so a real slice
    // never hits the 0 case).
    let final_ir = crate::postpass::take_final_gcode_ir();
    let preview_layers = crate::postpass::take_final_preview_layers();
    let layer_count = final_ir.as_ref().map_or(0, |ir| ir.metadata.layer_count);
    let mut used_tools: Vec<u32> = Vec::new();
    let stats = final_ir.map(|ir| {
        let estimate = match cached_estimate {
            Some((est, limits, diameters))
                if limits == estimator_limits && diameters == stats_tool_diameters =>
            {
                est
            }
            _ => estimate_print(&ir, &estimator_limits, &stats_tool_diameters),
        };
        // Canonical `m_used_filaments.total_volumes_per_filament` keys are the
        // tools that actually extruded; `filament_length_mm` is a `BTreeMap`
        // keyed by logical tool index, so filtering preserves ascending order.
        used_tools = estimate
            .filament_length_mm
            .iter()
            .filter(|(_, length)| **length > 0.0)
            .map(|(tool, _)| *tool)
            .collect();
        // Weight is summed per tool, each priced with its own filament's
        // density (canonical `Extruder::filament_density` reads
        // `filament_density.get_at(m_id)` in `Extruder.cpp`). ADR-0075 keeps the
        // per-filament values on the tool tier, so the density comes from
        // `tool_configs[t]` and falls back to the print-wide scalar. When
        // neither is configured there is no weight at all — never `0` and never
        // a fabricated default density.
        let global_density = stats_global_filament_density;
        let density_configured = global_density.is_some()
            || per_tool_configs_map
                .values()
                .any(|config| config.filament_density.is_some());
        let weight_grams = density_configured.then(|| {
            estimate
                .extruded_volume_mm3
                .iter()
                .map(|(tool, volume)| {
                    let density = per_tool_configs_map
                        .get(tool)
                        .and_then(|config| config.filament_density)
                        .or(global_density);
                    density.map_or(0.0, |density| (volume / 1000.0) * density)
                })
                .sum::<f64>()
        });
        SliceStatsInputs {
            gcode_prediction_seconds: estimate.total_time_s.round() as u64,
            // Weight only when filament_density (g/cm³) is configured; the
            // event key is omitted otherwise (never 0, never null). The
            // serializer's header default density is deliberately not used.
            gcode_weight_grams: weight_grams,
            gcode_filament_length_mm: estimate.filament_length_mm.values().sum(),
            layer_count: ir.metadata.layer_count,
            first_layer_height_mm: stats_first_layer_height_mm,
            extruded_volume_mm3: estimate.extruded_volume_mm3,
            toolchange_count: estimate.toolchange_count,
        }
    });
    // `profile_summary` precedes `slice_stats` / `slice_complete`: the
    // terminal events stay terminal, so a consumer that stops reading at
    // `slice_complete` never misses the profile (ADR-0055).
    if let Some(summary) = profile_summary.as_ref() {
        channel.sink.record(ProgressEvent::profile_summary(
            channel.slice_id.clone(),
            now_unix_ms(),
            wallclock_ms,
            summary.clone(),
        ));
    }
    // Packet orca-feature-gaps_69: non-fatal post-export hardware compatibility
    // warnings (canonical `GCodeProcessor::update_slice_warnings`). Emitted
    // strictly before `emit_end_of_slice_events` so `slice_stats` /
    // `slice_complete` stay terminal, and printed to stderr even under
    // `--no-progress-events`.
    let slice_warnings = evaluate_nozzle_hrc_warnings(&used_tools, &nozzle_hrc_inputs);
    for warning in &slice_warnings {
        eprintln!(
            "warning: [{}] {} (filaments: {})",
            warning.error_code,
            warning.msg,
            warning.params.join(", ")
        );
        channel.sink.record(ProgressEvent::slice_warning(
            channel.slice_id.clone(),
            now_unix_ms(),
            warning.clone(),
        ));
    }
    emit_end_of_slice_events(&channel.sink, &channel.slice_id, wallclock_ms, stats);

    // Canonical's export steps, in canonical order
    // (`BackgroundSlicingProcess::finalize_gcode`): the configured
    // `post_process` scripts rewrite the exported artifact first, then
    // `gcode_add_line_number` numbers it. Both work on the artifact rather than
    // the file the caller writes, so the `--output` file and the stdout path
    // receive identical bytes; both are off by default, so the emitted bytes of
    // a config that sets neither key are unchanged.
    let gcode_text = if post_process_scripts.is_empty() {
        pipeline_output.gcode_text
    } else {
        let output_path = opts.output_path.as_ref().ok_or_else(|| {
            SliceRunError::config_ingestion(
                "post_process requires an output file: the configured scripts rewrite the exported G-code in place, so this run needs --output".to_string(),
            )
        })?;
        run_post_process_scripts(
            &pipeline_output.gcode_text,
            output_path,
            &post_process_scripts,
        )?
    };
    let gcode_text = if gcode_add_line_number {
        add_line_numbers(&gcode_text)
    } else {
        gcode_text
    };

    Ok(SliceRunResult::FullSlice(Box::new(SliceOutcome {
        gcode_text,
        layer_count,
        wallclock_ms,
        profile: profile_summary,
        ingestion_warnings,
        module_diagnostics: loaded.diagnostics.clone(),
        preview_layers,
        region_map: pipeline_output.region_map,
        slice_warnings,
    })))
}

/// Canonical `gcode_add_line_number` (`PostProcessor.cpp`): prefix **every**
/// exported line with `N<line> `, numbered from 1 in file order. Canonical
/// rewrites the exported file line by line, so the whole artifact is covered
/// (header, comments, and CONFIG_BLOCK included) and the result ends with a
/// newline. The port emits `\n`-only G-code, so [`str::lines`] reproduces
/// canonical's `std::getline` split exactly.
fn add_line_numbers(text: &str) -> String {
    let mut out = String::new();
    for (index, line) in text.lines().enumerate() {
        out.push('N');
        out.push_str(&(index + 1).to_string());
        out.push(' ');
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Parse the `post_process` host config key from the raw CLI/JSON config
/// source: the canonical `coStrings` spelling (`["cmd1", "cmd2"]`) and the
/// single-command string form.
///
/// Entries come back unsplit: canonical splits each one on `\r`/`\n` at run
/// time (one entry may pack several commands), so that split lives in
/// [`run_post_process_scripts`].
fn parse_post_process_scripts(
    config_source: &std::collections::HashMap<String, ConfigValue>,
) -> Result<Vec<String>, SliceRunError> {
    match config_source.get("post_process") {
        None => Ok(Vec::new()),
        Some(ConfigValue::String(script)) => Ok(vec![script.clone()]),
        Some(ConfigValue::List(items)) => items
            .iter()
            .enumerate()
            .map(|(index, item)| match item {
                ConfigValue::String(script) => Ok(script.clone()),
                _ => Err(SliceRunError::config_ingestion(format!(
                    "post_process entry {index} must be a string"
                ))),
            })
            .collect(),
        Some(_) => Err(SliceRunError::config_ingestion(
            "post_process must be a string or a list of strings".to_string(),
        )),
    }
}

/// Run the configured `post_process` scripts over a working copy of the
/// exported artifact and return the rewritten text.
///
/// Canonical (`PostProcessor.cpp::run_post_process_scripts`) hands each script
/// a file path — for a file export, `<output>.pp`, a copy next to the artifact
/// — and treats a non-zero exit or a file the script deleted as fatal. The port
/// keeps that shape: the caller writes `output_path` itself, so the scripts
/// work on the sibling `<output>.pp` working copy and the result is folded back
/// into the artifact both export paths carry.
#[cfg(not(target_arch = "wasm32"))]
fn run_post_process_scripts(
    text: &str,
    output_path: &Path,
    scripts: &[String],
) -> Result<String, SliceRunError> {
    let working_copy = post_process_working_copy_path(output_path);
    if let Some(parent) = working_copy.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| {
                SliceRunError::execution(format!(
                    "failed to create the output directory for post-processing: {e}"
                ))
            })?;
        }
    }
    std::fs::write(&working_copy, text).map_err(|e| {
        SliceRunError::execution(format!(
            "failed to write the post-processing working copy {}: {e}",
            working_copy.display()
        ))
    })?;

    let rewritten = (|| -> Result<String, SliceRunError> {
        for entry in scripts {
            for script in entry.split(['\r', '\n']) {
                let script = script.trim();
                if script.is_empty() {
                    continue;
                }
                run_post_process_script(script, &working_copy, output_path)?;
            }
        }
        std::fs::read_to_string(&working_copy).map_err(|e| {
            SliceRunError::execution(format!(
                "post-processing left {} unreadable: {e}",
                working_copy.display()
            ))
        })
    })();

    // Canonical removes the copy on failure and the caller removes it on
    // success; here both happen in one place.
    let _ = std::fs::remove_file(&working_copy);
    rewritten
}

#[cfg(target_arch = "wasm32")]
fn run_post_process_scripts(
    _text: &str,
    _output_path: &Path,
    _scripts: &[String],
) -> Result<String, SliceRunError> {
    Err(SliceRunError::config_ingestion(
        "post_process scripts are unavailable in the integrated wasm transport",
    ))
}

/// Canonical names a file export's working copy `<path>.pp`
/// (`PostProcessor.cpp::run_post_process_scripts`), so scripts never touch the
/// file the caller keeps.
#[cfg(not(target_arch = "wasm32"))]
fn post_process_working_copy_path(output_path: &Path) -> PathBuf {
    let mut path = output_path.as_os_str().to_os_string();
    path.push(".pp");
    PathBuf::from(path)
}

/// Run one configured command with the working-copy path appended as the final
/// argument, mirroring canonical's `run_script`: `$SHELL -c "<script> '<path>'"`
/// on POSIX, `cmd /C` on Windows. `SLIC3R_PP_HOST` /
/// `SLIC3R_PP_OUTPUT_NAME` carry the post-process values canonical exports to
/// the script's environment.
#[cfg(not(target_arch = "wasm32"))]
fn run_post_process_script(
    script: &str,
    working_copy: &Path,
    output_path: &Path,
) -> Result<(), SliceRunError> {
    #[cfg(windows)]
    let mut command = {
        use std::os::windows::process::CommandExt;
        let mut command = Command::new("cmd");
        // `raw_arg` keeps the command line verbatim: the entry is a command
        // line, and the working-copy path is appended as one quoted argument.
        command
            .raw_arg("/C")
            .raw_arg(format!("{script} \"{}\"", working_copy.display()));
        command
    };
    #[cfg(not(windows))]
    let mut command = {
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_string());
        let mut command = Command::new(shell);
        command
            .arg("-c")
            .arg(format!("{script} {}", shell_quote(working_copy)));
        command
    };

    let output = command
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::piped())
        .env("SLIC3R_PP_HOST", "File")
        .env("SLIC3R_PP_OUTPUT_NAME", output_path)
        .output()
        .map_err(|e| {
            SliceRunError::execution(format!(
                "failed to start post-processing script {script}: {e}"
            ))
        })?;

    if !output.status.success() {
        let code = output.status.code().unwrap_or(-1);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let mut message = format!(
            "Post-processing script {script} on file {} failed.\nError code: {code}",
            working_copy.display()
        );
        if !stderr.is_empty() {
            message.push_str(&format!("\nOutput:\n{stderr}"));
        }
        return Err(SliceRunError::execution(message));
    }
    if !working_copy.exists() {
        return Err(SliceRunError::execution(format!(
            "Post-processing script {script} failed.\nThe script deleted or renamed {} instead of modifying it in place.",
            working_copy.display()
        )));
    }
    Ok(())
}

/// Quote `path` for a POSIX shell (`'` becomes `'\''`), the escaping canonical
/// `run_script` applies to the path it appends.
#[cfg(all(not(windows), not(target_arch = "wasm32")))]
fn shell_quote(path: &Path) -> String {
    let mut quoted = String::from("'");
    for character in path.to_string_lossy().chars() {
        if character == '\'' {
            quoted.push_str("'\\''");
        } else {
            quoted.push(character);
        }
    }
    quoted.push('\'');
    quoted
}

/// Assembled scheduler/runtime context after prepass execution, ready for a
/// bounded per-layer closure (e.g.
/// [`crate::layer_executor::execute_captured_stages`]).
///
/// Built by [`prepare_prepass_context`]; used by `pnp-cli`'s visual-debug
/// command (packet 158) so it does not have to duplicate module loading,
/// config resolution, and plan construction to run a typed-tap capture.
pub struct PrepassContext {
    /// Execution plan with `global_layers` promoted from the
    /// prepass-committed `LayerPlanIR` (mirrors `run_pipeline_core`'s Step 2b).
    pub plan: crate::ExecutionPlan,
    /// Blackboard after prepass execution.
    pub blackboard: crate::Blackboard,
    /// Per-module wasmtime handles, keyed by `ModuleId`.
    pub wasm_handles: std::collections::HashMap<
        slicer_ir::ModuleId,
        (
            Arc<slicer_wasm_host::WasmInstancePool>,
            Option<Arc<slicer_wasm_host::WasmComponent>>,
            Option<slicer_sdk::native::NativeStageEntry>,
        ),
    >,
    /// Dispatcher ready to run per-layer (Tier 2) stages against the same
    /// `wasmtime::Engine` used for prepass.
    pub layer_runner: WasmRuntimeDispatcher,
    /// The global fallback [`slicer_ir::ResolvedConfig`] this context resolved
    /// (the same value `run_slice` passes to prepass).
    ///
    /// Exposed for printer-level keys a caller needs but no stage output
    /// carries — `printable_area` for visual-debug's `frame: "plate"` viewport
    /// being the first. Per-object overlays are irrelevant to those keys: the
    /// bed is a property of the printer, not of any object on it.
    pub default_resolved_config: Arc<slicer_ir::ResolvedConfig>,
    /// Per-tool resolved configs this context produced, keyed by tool index
    /// (the same `resolve_runtime_scopes` result `run_slice` hands to the
    /// emitter's `with_tool_configs`). Retained rather than discarded so the
    /// visual-debug model `PostPass::GCodeEmit` seam can consume the normal
    /// resolver's map instead of re-resolving (or silently defaulting) it.
    pub tool_configs: std::collections::BTreeMap<u32, slicer_ir::ResolvedConfig>,
    /// Per-extruder resolved configs this context produced, keyed by extruder
    /// index (ADR-0075). The physical tier below [`Self::tool_configs`]; kept
    /// alongside it so a caller reading the two-tier topology never has to
    /// re-resolve a nozzle-specific value.
    pub extruder_configs: std::collections::BTreeMap<u32, slicer_ir::ResolvedConfig>,
}

/// Load modules, resolve config, build the live execution plan, and run
/// prepass — the shared prefix of [`run_slice`] up through Tier 1, factored
/// out so callers that only need a bounded Tier 2 closure (typed tap
/// capture, packet 158) do not have to duplicate it.
///
/// Deliberately narrower than `run_slice`'s setup: it skips the 14-pass
/// startup DAG validation, thumbnail/CONFIG_BLOCK wiring, relative-E and
/// MMU wipe-tower heuristics, and `validate_support_layer_heights` — none of
/// which affect per-layer arena commits or the gcode-emission handoff this
/// entry point serves. Per-tool configs are still resolved (they are part of
/// `resolve_runtime_scopes` and are retained on [`PrepassContext`] for the
/// emitter handoff).
///
/// # Errors
///
/// Returns [`SliceRunError`] if module loading, config resolution, plan
/// construction, or prepass execution fails.
pub fn prepare_prepass_context(
    mesh_ir: Arc<MeshIR>,
    mut config_source: std::collections::HashMap<String, ConfigValue>,
    layer_ranges: Vec<slicer_config::LayerRangeInput>,
    module_dirs: &[PathBuf],
    no_default_module_paths: bool,
    no_integrated_modules: bool,
) -> Result<PrepassContext, SliceRunError> {
    // Seed the host-injected `slice_has_paint` gate (mirrors `run_slice`):
    // set `true` whenever any object carries paint data, never overriding
    // an explicit user-supplied value.
    if mesh_ir.objects.iter().any(|o| o.paint_data.is_some())
        && !config_source.contains_key("slice_has_paint")
    {
        config_source.insert("slice_has_paint".to_string(), ConfigValue::Bool(true));
    }

    let search_roots = assemble_search_roots(module_dirs, no_default_module_paths);
    let integrated_registrations = if no_integrated_modules {
        Vec::new()
    } else {
        slicer_integrated_modules::integrated_registrations()
    };
    let native_entries = if no_integrated_modules {
        Vec::new()
    } else {
        slicer_integrated_modules::native_entries()
    };
    let manifest_first = load_live_modules_for_plan_manifest_first(
        &search_roots,
        num_cpus_guess(),
        &config_source,
        &layer_ranges,
        false,
        &integrated_registrations,
        &native_entries,
    )
    .map_err(|error| map_live_load_error(error, &search_roots))?;
    let discovered_modules = manifest_first.discovered_modules.clone();
    let disabled_modules = manifest_first.disabled_modules.clone();
    let registry_warnings = manifest_first.registry_warnings;
    let mut ingestion_warnings = manifest_first.ingestion.warnings;
    let mut scoped_config = manifest_first.ingestion.scoped;
    let typed_global_config = typed_global_config(&scoped_config);
    let mut loaded = manifest_first.live;
    // Resolution runs against the same manifest-first registry that typed the
    // authored deltas. Claim dedup drops a module from dispatch only, never
    // from the config schema, so a claim-losing module's keys stay declared
    // and resolvable instead of failing `admission_set` as undeclared.
    let registry = manifest_first.registry;
    ingestion_warnings.extend(merge_model_scopes(
        &registry,
        &mut scoped_config,
        mesh_ir.as_ref(),
    )?);
    for scope in publish_model_rotation(&mut scoped_config, mesh_ir.as_ref()) {
        log::warn!(
            target: "slicer_runtime::run",
            "authored model_rotation_deg statement in {scope:?} is shadowed by the host-published per-object rotation"
        );
    }
    append_config_startup_diagnostics(
        &mut loaded.diagnostics,
        &registry_warnings,
        &ingestion_warnings,
    );

    for diag in &loaded.diagnostics {
        eprintln!(
            "{level:?}: {path}: {msg}",
            level = diag.level,
            path = diag.path.display(),
            msg = diag.message,
        );
    }

    let config_bounds = ConfigBoundsIndex::try_from_modules(
        loaded.bindings.iter().map(|b| &b.module),
    )
    .map_err(|error| {
        SliceRunError::module_loading(format!("config registry assembly failed: {error}"))
    })?;
    let RuntimeResolvedScopes {
        topology,
        default_config: default_resolved_config,
        target_configs: resolved_configs_map,
        tool_configs: per_tool_configs_map,
        extruder_configs: per_extruder_configs_map,
        object_layer_configs,
        expansion_context,
        // Packet 18 (BUG-06): diagnostic only — no threshold or warning channel.
        #[cfg(test)]
            resolved_target_count: _,
    } = resolve_runtime_scopes(&registry, &mut scoped_config, mesh_ir.as_ref())?;
    // Packet orca-feature-gaps_25: canonical `Print::validate` spiral-vase
    // preconditions (copies, region compatibility, relative E).
    validate_spiral_mode_preconditions(&default_resolved_config, &mesh_ir.objects)?;
    validate_regional_lifecycle(
        &discovered_modules,
        &disabled_modules,
        &default_resolved_config,
        &resolved_configs_map,
    )?;
    let module_config_source = typed_module_config_source(&config_source, &typed_global_config);
    let expanded_global_source =
        overlay_expanded_global(&module_config_source, &default_resolved_config);
    let layer_planning_objects = layer_planning_objects(&object_layer_configs);

    let wasm_handles: std::collections::HashMap<
        slicer_ir::ModuleId,
        (
            Arc<slicer_wasm_host::WasmInstancePool>,
            Option<Arc<slicer_wasm_host::WasmComponent>>,
            Option<slicer_sdk::native::NativeStageEntry>,
        ),
    > = loaded
        .bindings
        .iter()
        .map(|b| {
            (
                b.module.id().to_string(),
                (
                    Arc::clone(&b.instance_pool),
                    b.wasm_component.clone(),
                    b.native_entry,
                ),
            )
        })
        .collect();

    // ADR-0075: the same tier projection the first driver installs, resolved
    // before the plan so this fork's PrePass / PostPass / finalization modules
    // also get the host-computed topology and child views.
    let scoped_selection =
        scoped_selection_sources(&topology, &per_tool_configs_map, &per_extruder_configs_map);

    let mut plan = build_live_execution_plan(
        loaded.sorted_stages,
        loaded.bindings,
        &default_resolved_config,
        Some(&scoped_selection),
        Arc::new(Vec::new()),
        Arc::new(std::collections::HashMap::new()),
        &mut loaded.diagnostics,
    )
    .map_err(|e| SliceRunError::plan_assembly(format!("failed to build execution plan: {e}")))?;

    let engine = Arc::clone(&loaded.engine);
    let prepass_runner = WasmRuntimeDispatcher::new(Arc::clone(&engine))
        .with_layer_planning_objects(layer_planning_objects);
    let mut blackboard = crate::Blackboard::new(Arc::clone(&mesh_ir), 0);
    crate::prepass::execute_prepass_with_builtins_configured_authority(
        &plan,
        &mut blackboard,
        &prepass_runner,
        &resolved_configs_map,
        &default_resolved_config,
        &expanded_global_source,
        &config_bounds,
        &wasm_handles,
        ConfigExpansionAuthority {
            registry: &registry,
            scoped: &scoped_config,
            expansion: &expansion_context,
            topology: Some(&topology),
            scoped_selection: Some(&scoped_selection),
        },
    )
    .map_err(|e| SliceRunError::execution(format!("prepass failed: {e}")))?;

    crate::layer_executor::promote_global_layers(&mut plan, &blackboard);
    crate::layer_executor::build_and_commit_layer_selection_index(
        &plan,
        &mut blackboard,
        Some(&scoped_selection),
    )
    .map_err(|e| {
        SliceRunError::plan_assembly(format!("layer selection construction failed: {e}"))
    })?;

    let layer_runner = WasmRuntimeDispatcher::new(Arc::clone(&engine));

    Ok(PrepassContext {
        plan,
        blackboard,
        wasm_handles,
        layer_runner,
        default_resolved_config: Arc::new(default_resolved_config),
        tool_configs: per_tool_configs_map,
        extruder_configs: per_extruder_configs_map,
    })
}

#[cfg(test)]
mod tests {
    use super::{
        add_line_numbers, emit_host_support_diagnostics, evaluate_nozzle_hrc_warnings,
        parse_feature_filament_selection, parse_post_process_scripts, parse_support_tool_selection,
        resolve_support_line_width_mm, run_post_process_scripts, typed_module_config_source,
        NozzleHrcInputs,
    };
    use slicer_ir::resolved_config::ResolvedFloatOrPercent;
    use slicer_ir::{ConfigValue, Diagnostic, DiagnosticSeverity, ResolvedConfig};
    use slicer_scheduler::validation::ModuleAccessAudit;
    use std::collections::{BTreeMap, HashMap};
    use std::sync::{Arc, Mutex};

    #[test]
    fn add_line_numbers_prefixes_every_line_from_one() {
        // Canonical `gcode_add_line_number`: every line — comments, commands,
        // and blanks alike — prefixed `N<line> ` from 1, newline-terminated.
        assert_eq!(
            add_line_numbers("; header\nG1 X0 Y0\n\nG1 X1\n"),
            "N1 ; header\nN2 G1 X0 Y0\nN3 \nN4 G1 X1\n"
        );
        // An unterminated final line gains a newline, matching canonical's
        // `getline` + `"\n"` write loop; empty input stays empty.
        assert_eq!(add_line_numbers("G28"), "N1 G28\n");
        assert_eq!(add_line_numbers(""), "");
    }

    /// The module/prepass transport is prefix-free: every raw scope prefix the
    /// ingestion decoder (`decode_wire_key`) decodes must be dropped here, not
    /// forwarded for the prepass compatibility adapter to decode a second time.
    ///
    /// The extruder tier is the one that regresses silently: this filter and its
    /// `debug_assert` read the same list, so a prefix missing from both leaks
    /// straight through with no debug-build complaint.
    #[test]
    fn typed_module_config_source_drops_every_scope_prefix() {
        let source = HashMap::from([
            ("sparse_infill_density".to_string(), ConfigValue::Float(0.2)),
            (
                "object_config:obj-a:wall_loops".to_string(),
                ConfigValue::Int(5),
            ),
            (
                "paint_config:fuzzy_skin:wall_loops".to_string(),
                ConfigValue::Int(6),
            ),
            (
                "tool_config:1:line_width".to_string(),
                ConfigValue::Float(0.65),
            ),
            (
                "extruder_config:0:nozzle_diameter".to_string(),
                ConfigValue::Float(0.6),
            ),
        ]);
        let typed_global = HashMap::from([("line_width".to_string(), ConfigValue::Float(0.45))]);

        let compatibility = typed_module_config_source(&source, &typed_global);

        assert_eq!(
            compatibility.get("sparse_infill_density"),
            Some(&ConfigValue::Float(0.2)),
            "an ordinary global key must still reach the module transport"
        );
        assert_eq!(
            compatibility.get("line_width"),
            Some(&ConfigValue::Float(0.45)),
            "the typed global overlay must still reach the module transport"
        );
        assert!(
            !compatibility.contains_key("extruder_config:0:nozzle_diameter"),
            "extruder-scope keys must never cross the prefix-free transport; got {compatibility:?}"
        );
        for leaked in ["object_config:", "paint_config:", "tool_config:"] {
            assert!(
                !compatibility.keys().any(|key| key.starts_with(leaked)),
                "{leaked}* must stay out of the module transport; got {:?}",
                compatibility.keys().collect::<Vec<_>>()
            );
        }
    }

    /// Script text that appends `marker` to the file path the runner appends as
    /// its final argument, in each platform shell's spelling.
    #[cfg(windows)]
    fn appending_script(marker: &str) -> String {
        format!("echo {marker}>>")
    }

    #[cfg(not(windows))]
    fn appending_script(marker: &str) -> String {
        format!("printf '{marker}\\n' >>")
    }

    #[test]
    fn post_process_scripts_parse_string_list_and_reject_other_shapes() {
        let mut source = HashMap::new();
        assert!(
            parse_post_process_scripts(&source).unwrap().is_empty(),
            "an absent key means no scripts"
        );

        source.insert(
            "post_process".to_string(),
            ConfigValue::String("run-me.sh".to_string()),
        );
        assert_eq!(
            parse_post_process_scripts(&source).unwrap(),
            vec!["run-me.sh".to_string()]
        );

        source.insert(
            "post_process".to_string(),
            ConfigValue::List(vec![
                ConfigValue::String("first.sh".to_string()),
                ConfigValue::String("second.sh".to_string()),
            ]),
        );
        assert_eq!(
            parse_post_process_scripts(&source).unwrap(),
            vec!["first.sh".to_string(), "second.sh".to_string()]
        );

        source.insert("post_process".to_string(), ConfigValue::Bool(true));
        assert!(
            parse_post_process_scripts(&source).is_err(),
            "a non-list, non-string value must be rejected"
        );

        source.insert(
            "post_process".to_string(),
            ConfigValue::List(vec![ConfigValue::Int(3)]),
        );
        assert!(
            parse_post_process_scripts(&source).is_err(),
            "a non-string list entry must be rejected"
        );
    }

    #[test]
    fn post_process_scripts_rewrite_the_working_copy_and_clean_up() {
        let dir = tempfile::tempdir().expect("temp dir");
        let output = dir.path().join("artifact.gcode");

        // One entry packing two commands across a newline, wrapped in blank
        // lines: canonical splits each entry on `\r`/`\n` and skips the empties.
        let scripts = vec![format!(
            "\n{}\n{}\n",
            appending_script("POST_PROCESSED"),
            appending_script("SECOND_LINE")
        )];

        let rewritten = run_post_process_scripts("G1 X0 Y0\n", &output, &scripts)
            .expect("the working-copy rewrite must succeed");

        let mut lines = rewritten.lines();
        assert_eq!(lines.next(), Some("G1 X0 Y0"));
        assert_eq!(lines.next(), Some("POST_PROCESSED"));
        assert_eq!(
            lines.next(),
            Some("SECOND_LINE"),
            "one entry's newline-separated commands must run in order"
        );
        assert_eq!(lines.next(), None);

        assert!(
            !dir.path().join("artifact.gcode.pp").exists(),
            "the working copy must not survive the run"
        );
        assert!(
            !output.exists(),
            "the runner works on the copy; writing `output` stays the caller's job"
        );
    }

    #[test]
    fn post_process_script_failure_is_fatal_and_removes_the_working_copy() {
        let dir = tempfile::tempdir().expect("temp dir");
        let output = dir.path().join("artifact.gcode");
        let scripts = vec!["definitely-not-a-real-command-pnp-92".to_string()];

        let error = run_post_process_scripts("G1 X0 Y0\n", &output, &scripts)
            .expect_err("a script that cannot run must fail the slice");
        assert!(
            error
                .message()
                .contains("definitely-not-a-real-command-pnp-92"),
            "the failure must name the script, got: {}",
            error.message()
        );
        assert!(
            !dir.path().join("artifact.gcode.pp").exists(),
            "a failed run must not leave the working copy behind"
        );
    }

    #[test]
    fn post_process_script_deleting_the_artifact_is_fatal() {
        #[cfg(windows)]
        let scripts = vec!["del".to_string()];
        #[cfg(not(windows))]
        let scripts = vec!["rm".to_string()];

        let dir = tempfile::tempdir().expect("temp dir");
        let output = dir.path().join("artifact.gcode");
        let error = run_post_process_scripts("G1 X0 Y0\n", &output, &scripts)
            .expect_err("a script that deletes the artifact must fail the slice");
        assert!(
            error.message().contains("deleted"),
            "the failure must say the artifact was deleted, got: {}",
            error.message()
        );
    }

    #[test]
    fn support_line_width_resolution_handles_mm_percent_and_auto() {
        assert_eq!(
            resolve_support_line_width_mm(
                ResolvedFloatOrPercent {
                    value: 0.42,
                    is_percent: false
                },
                0.4,
                0.4,
            ),
            0.42
        );
        assert_eq!(
            resolve_support_line_width_mm(
                ResolvedFloatOrPercent {
                    value: 50.0,
                    is_percent: true
                },
                0.4,
                0.4,
            ),
            0.2
        );
        // Canonical auto (`Flow::support_material_flow`): 0 resolves to
        // `line_width`, not the nozzle.
        assert_eq!(
            resolve_support_line_width_mm(
                ResolvedFloatOrPercent {
                    value: 0.0,
                    is_percent: false
                },
                0.5,
                0.4,
            ),
            0.5
        );
        // Orca's auto `line_width` of 0 resolves on to the nozzle diameter.
        assert_eq!(
            resolve_support_line_width_mm(
                ResolvedFloatOrPercent {
                    value: 0.0,
                    is_percent: false
                },
                0.0,
                0.4,
            ),
            0.4
        );
    }

    #[test]
    fn model_object_strings_are_typed_before_production_resolution() {
        let registry = nozzle_registry(Some("0.4"));
        let mut scoped = global_nozzle(Some(0.4));
        let mesh = slicer_ir::MeshIR {
            // exhaustive: ObjectMesh has no Default; empty geometry isolates config admission.
            objects: vec![slicer_ir::ObjectMesh {
                id: "object".into(),
                mesh: slicer_ir::IndexedTriangleSet {
                    vertices: Vec::new(),
                    indices: Vec::new(),
                },
                transform: slicer_ir::Transform3d { matrix: [0.0; 16] },
                config: slicer_ir::ObjectConfig {
                    data: HashMap::from([(
                        "nozzle_diameter".into(),
                        ConfigValue::String("0.6".into()),
                    )]),
                },
                modifier_volumes: Vec::new(),
                paint_data: None,
                world_z_extent: Some((0.0, 1.0)),
                model_rotation_z_deg: 0.0,
            }],
            ..Default::default()
        };
        super::merge_model_scopes(&registry, &mut scoped, &mesh).unwrap();
        let resolved = super::resolve_runtime_scopes(&registry, &mut scoped, &mesh)
            .expect("runtime must ingest model strings before resolving typed keys");
        assert_eq!(
            resolved.target_configs["object"].to_config_map()["nozzle_diameter"],
            ConfigValue::Float(0.6)
        );
        assert_eq!(
            scoped
                .delta(&slicer_config::ConfigScope::Object("object".into()))
                .unwrap()
                .values
                .len(),
            1,
            "model ingestion must not manufacture defaults"
        );
    }

    #[test]
    fn publish_model_rotation_overwrites_and_is_ungated() {
        use slicer_config::{ConfigScope, ScopeDelta};
        let registry =
            slicer_config::assemble_registry(&[], &slicer_config::HostChannels::from_live())
                .expect("live host channels registry must assemble")
                .registry;

        let mesh_with = |a_rotation: f64, b_rotation: f64| slicer_ir::MeshIR {
            objects: vec![
                slicer_ir::ObjectMesh {
                    id: "a".into(),
                    model_rotation_z_deg: a_rotation,
                    ..Default::default()
                },
                slicer_ir::ObjectMesh {
                    id: "b".into(),
                    model_rotation_z_deg: b_rotation,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        // Shadowed fixture: the user states model_rotation_deg globally and in
        // object a's delta; the host publication overwrites both per object.
        let mesh = mesh_with(30.0, 0.0);
        let mut scoped = slicer_config::ScopedConfig::default();
        scoped.deltas.insert(
            ConfigScope::Global,
            ScopeDelta {
                values: std::collections::BTreeMap::from([(
                    "model_rotation_deg".to_owned(),
                    ConfigValue::Float(99.0),
                )]),
            },
        );
        scoped.deltas.insert(
            ConfigScope::Object("a".into()),
            ScopeDelta {
                values: std::collections::BTreeMap::from([(
                    "model_rotation_deg".to_owned(),
                    ConfigValue::Float(99.0),
                )]),
            },
        );
        super::merge_model_scopes(&registry, &mut scoped, &mesh).unwrap();
        let shadowed = super::publish_model_rotation(&mut scoped, &mesh);
        assert_eq!(
            shadowed,
            vec![ConfigScope::Global, ConfigScope::Object("a".into()),],
            "one scope per shadowed authored statement, global then object order"
        );
        let resolved = super::resolve_runtime_scopes(&registry, &mut scoped, &mesh)
            .expect("published per-object rotation must resolve");
        assert_eq!(resolved.target_configs["a"].model_rotation_deg(), 30.0);
        assert_eq!(resolved.target_configs["b"].model_rotation_deg(), 0.0);
        assert!(
            !resolved.target_configs["a"].align_infill_direction_to_model(),
            "publication is ungated; the alignment gate defaults off"
        );
        assert!(!resolved.target_configs["b"].align_infill_direction_to_model());

        // Clean fixture: no authored model_rotation_deg anywhere.
        let clean_mesh = mesh_with(-15.0, 7.5);
        let mut clean_scoped = slicer_config::ScopedConfig::default();
        super::merge_model_scopes(&registry, &mut clean_scoped, &clean_mesh).unwrap();
        let clean_shadowed = super::publish_model_rotation(&mut clean_scoped, &clean_mesh);
        assert!(clean_shadowed.is_empty());
        let clean_resolved =
            super::resolve_runtime_scopes(&registry, &mut clean_scoped, &clean_mesh)
                .expect("clean publication must resolve");
        assert_eq!(
            clean_resolved.target_configs["a"].model_rotation_deg(),
            -15.0
        );
        assert_eq!(clean_resolved.target_configs["b"].model_rotation_deg(), 7.5);
    }

    /// AC-5/AC-N3 fixture builder (packet 18, BUG-06): one object, one tool,
    /// no paint data, `n` delta-less `ParameterModifier` volumes. Written once
    /// here and reused by the AC-6 resolution-count test in step 6.
    fn mesh_with_delta_less_modifiers(n: usize) -> slicer_ir::MeshIR {
        let modifier_volumes = (0..n)
            .map(|index| {
                slicer_ir::ModifierVolume::new(
                    format!("mod-{index}"),
                    slicer_ir::IndexedTriangleSet::default(),
                    slicer_ir::ConfigDelta::default(),
                    0,
                    slicer_ir::ModifierKind::ParameterModifier,
                )
            })
            .collect();
        slicer_ir::MeshIR {
            objects: vec![slicer_ir::ObjectMesh {
                id: "object".into(),
                modifier_volumes,
                world_z_extent: Some((0.0, 1.0)),
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    /// Ingest a fixture mesh and resolve its runtime scopes — the same
    /// merge-then-resolve path `run_slice` takes. Shared with step 6.
    fn resolve_fixture(
        registry: &slicer_config::ConfigSchemaRegistry,
        mesh: &slicer_ir::MeshIR,
    ) -> super::RuntimeResolvedScopes {
        let mut scoped = global_nozzle(Some(0.4));
        super::merge_model_scopes(registry, &mut scoped, mesh)
            .expect("fixture ingestion must succeed");
        super::resolve_runtime_scopes(registry, &mut scoped, mesh)
            .expect("fixture resolution must succeed")
    }

    #[test]
    fn runtime_canonical_width_map_reaches_every_resolved_config() {
        let registry = nozzle_registry(Some("0.4"));
        let mut ingestor = slicer_config::ConfigIngestor::tolerant(&registry);
        ingestor
            .ingest_delta(
                slicer_config::ConfigScope::Global,
                &HashMap::from([
                    (
                        "nozzle_diameter".to_owned(),
                        ConfigValue::List(vec![ConfigValue::Float(0.4), ConfigValue::Float(0.6)]),
                    ),
                    (
                        "sparse_infill_line_width".to_owned(),
                        ConfigValue::FloatOrPercent {
                            value: 150.0,
                            is_percent: true,
                        },
                    ),
                ]),
            )
            .expect("global canonical-width fixture");
        ingestor
            .ingest_delta(
                slicer_config::ConfigScope::Object("b".to_owned()),
                &HashMap::from([(
                    "sparse_infill_line_width".to_owned(),
                    ConfigValue::Float(0.5),
                )]),
            )
            .expect("object canonical-width fixture");
        let mut scoped = ingestor.finish().scoped;
        let mesh = slicer_ir::MeshIR {
            objects: vec![
                slicer_ir::ObjectMesh {
                    id: "a".to_owned(),
                    world_z_extent: Some((0.0, 1.0)),
                    ..Default::default()
                },
                slicer_ir::ObjectMesh {
                    id: "b".to_owned(),
                    world_z_extent: Some((0.0, 1.0)),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let resolved = super::resolve_runtime_scopes(&registry, &mut scoped, &mesh)
            .expect("runtime canonical-width resolution");
        assert!(
            resolved.extruder_configs.len() >= 2,
            "the fixture must exercise both physical extruders"
        );

        let assert_config = |config: &ResolvedConfig| {
            for (object_id, expected) in [("a", 0.9), ("b", 0.5)] {
                let key = format!(
                    "{}{object_id}",
                    slicer_sdk::host::CANONICAL_LIGHTNING_WIDTH_PREFIX
                );
                match config.extensions.get(&key) {
                    Some(ConfigValue::Float(actual)) if (actual - expected).abs() <= 1.0e-12 => {}
                    other => panic!("{key}: expected {expected}, got {other:?}"),
                }
            }
        };
        assert_config(&resolved.default_config);
        let late = slicer_config::resolve_scope_stack(
            &registry,
            &scoped,
            &slicer_config::ResolutionTarget {
                object_id: "a".to_owned(),
                layer_top_z: Some(0.1),
                ..Default::default()
            },
            &resolved.expansion_context,
        )
        .expect("late layer-time resolution carries the same transport map");
        assert_config(&late);
        let wildcard = format!("{}*", slicer_sdk::host::CANONICAL_LIGHTNING_WIDTH_PREFIX);
        let projected = slicer_scheduler::execution_plan::project_declared_config_view(
            &late,
            [wildcard.as_str()],
        );
        for (object_id, expected) in [("a", 0.9), ("b", 0.5)] {
            let key = format!(
                "{}{object_id}",
                slicer_sdk::host::CANONICAL_LIGHTNING_WIDTH_PREFIX
            );
            match projected.get_float(&key) {
                Some(actual) if (actual - expected).abs() <= 1.0e-12 => {}
                other => panic!("projected {key}: expected {expected}, got {other:?}"),
            }
        }

        let mut checked = 0_usize;
        for config in resolved
            .target_configs
            .values()
            .chain(resolved.tool_configs.values())
            .chain(resolved.extruder_configs.values())
        {
            assert_config(config);
            checked += 1;
        }
        assert!(checked > 0, "the transport assertion must not be vacuous");

        let block = registry.config_block_map(&resolved.default_config);
        assert!(
            block
                .keys()
                .all(|key| !key.starts_with(slicer_sdk::host::CANONICAL_LIGHTNING_WIDTH_PREFIX)),
            "transport-only extensions must not leak into CONFIG_BLOCK: {block:?}"
        );
    }

    /// AC-5 (packet 18, BUG-06): the resolved-target map is keyed by
    /// contributable composition, not by authored volume count. A modifier
    /// whose `config_delta` states no key cannot change a resolved config
    /// ([`slicer_ir::ConfigDelta::carries_overrides`]), so enumerating a
    /// target for every subset that includes it stored `2^n` configs that all
    /// resolve identically. One object, one tool, no paint data: the map must
    /// hold exactly three keys — the object key, the `\0resolved-target:` key
    /// for tool 0, and the `\0resolved-tool:0` key — for any delta-less
    /// modifier count.
    #[test]
    fn resolve_runtime_scopes_drops_delta_less_modifier_combinations() {
        let expected_tool_target =
            slicer_config::resolution::resolved_target_key("object", &[], &[], Some(0));
        for n in [4_usize, 8, 12] {
            let resolved = resolve_fixture(
                &nozzle_registry(Some("0.4")),
                &mesh_with_delta_less_modifiers(n),
            );
            let keys: Vec<&String> = resolved.target_configs.keys().collect();
            assert_eq!(
                keys.len(),
                3,
                "n = {n}: delta-less modifiers must not multiply the target map; got {} keys {keys:?}",
                keys.len()
            );
            assert!(
                keys.iter().any(|key| key.as_str() == "object"),
                "n = {n}: the object key must be present; got {keys:?}"
            );
            assert!(
                keys.iter().any(|key| **key == expected_tool_target),
                "n = {n}: the tool-0 resolved-target key must be present; got {keys:?}"
            );
            assert!(
                keys.iter().any(|key| key.as_str() == "\0resolved-tool:0"),
                "n = {n}: the tool-prefix key must be present; got {keys:?}"
            );
        }
    }

    fn declare_canonical_width_test_keys(schema: &mut slicer_ir::config_schema::ConfigSchema) {
        use slicer_ir::config_schema::{ConfigFieldEntry, VectorScope};

        if let Some(nozzle) = schema.entries.get_mut("nozzle_diameter") {
            nozzle.vector_scope = VectorScope::Extruder;
        }
        for (key, field_type) in [
            ("line_width", "float"),
            ("sparse_infill_line_width", "float_or_percent"),
            ("canonical_lightning_width:*", "float"),
        ] {
            schema.entries.insert(
                key.to_owned(),
                ConfigFieldEntry {
                    field_type: field_type.to_owned(),
                    default: (key != "canonical_lightning_width:*").then(|| "0.0".to_owned()),
                    ..ConfigFieldEntry::default()
                },
            );
        }
    }

    /// Registry fixture for the AC-N3 carrying modifier: declares
    /// `nozzle_diameter` and `minimum_sparse_infill_area`. Undeclared keys are
    /// warn-then-dropped at ingestion (`ConfigIngestor::prepare_entry`) and
    /// denied by `apply_delta`'s admission gate, so the key the carrying
    /// modifier states must be declared here or the fixture cannot exercise
    /// the filter at all.
    fn modifier_carry_registry() -> slicer_config::ConfigSchemaRegistry {
        use slicer_config::{HostChannels, ModuleDeclaration};
        use slicer_ir::config_schema::{ConfigFieldEntry, ConfigSchema};

        let mut schema = ConfigSchema::default();
        for (key, default) in [
            ("nozzle_diameter", "0.4"),
            ("minimum_sparse_infill_area", "15"),
        ] {
            schema.entries.insert(
                key.to_owned(),
                ConfigFieldEntry {
                    field_type: "float".to_owned(),
                    default: Some(default.to_owned()),
                    ..ConfigFieldEntry::default()
                },
            );
        }
        declare_canonical_width_test_keys(&mut schema);
        slicer_config::assemble_registry(
            &[ModuleDeclaration {
                module_id: "dev.pinch.test.modifier-carry".to_owned(),
                schema,
                ..ModuleDeclaration::default()
            }],
            &HostChannels::from_parts(Vec::new(), Vec::new(), Vec::new()),
        )
        .expect("modifier-carry fixture registry must be valid")
        .registry
    }

    /// AC-N3 (packet 18, BUG-06): a modifier whose delta carries keys is never
    /// filtered, and only a delta-less modifier is key-free. One object, one
    /// tool, no paint data: eleven delta-less `ParameterModifier` volumes, one
    /// delta-less `NegativePart` volume, and one `ParameterModifier` whose
    /// `config_delta` states `minimum_sparse_infill_area = 0.0` must produce
    /// exactly five keys — two modifier subsets (empty, {carrying}) × two tool
    /// columns (tool-less, tool 0), plus the tool-prefix key — and the key
    /// built from the carrying modifier must resolve its delta.
    ///
    /// AC-N3 fixture (packet 18, BUG-06): one object, one tool, no paint data,
    /// eleven delta-less `ParameterModifier` volumes, one delta-less
    /// `NegativePart` volume, and one `ParameterModifier` whose `config_delta`
    /// states `minimum_sparse_infill_area = 0.0`. Shared with the AC-6
    /// resolution-count test; the `SupportEnforcer` variant is built by the
    /// AC-N3 test itself.
    fn ac_n3_five_key_mesh() -> slicer_ir::MeshIR {
        let mut modifier_volumes: Vec<slicer_ir::ModifierVolume> = (0..11)
            .map(|index| {
                slicer_ir::ModifierVolume::new(
                    format!("delta-less-{index}"),
                    slicer_ir::IndexedTriangleSet::default(),
                    slicer_ir::ConfigDelta::default(),
                    0,
                    slicer_ir::ModifierKind::ParameterModifier,
                )
            })
            .collect();
        modifier_volumes.push(slicer_ir::ModifierVolume::new(
            "negative-part".into(),
            slicer_ir::IndexedTriangleSet::default(),
            slicer_ir::ConfigDelta::default(),
            0,
            slicer_ir::ModifierKind::NegativePart,
        ));
        modifier_volumes.push(slicer_ir::ModifierVolume::new(
            "carrying".into(),
            slicer_ir::IndexedTriangleSet::default(),
            slicer_ir::ConfigDelta {
                fields: HashMap::from([(
                    "minimum_sparse_infill_area".to_owned(),
                    ConfigValue::Float(0.0),
                )]),
            },
            0,
            slicer_ir::ModifierKind::ParameterModifier,
        ));
        slicer_ir::MeshIR {
            objects: vec![slicer_ir::ObjectMesh {
                id: "object".into(),
                modifier_volumes,
                world_z_extent: Some((0.0, 1.0)),
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    /// The delta-less `NegativePart` stays in the fixture: its explicit
    /// no-key assertion and the `SupportEnforcer` paint-axis assertion (the
    /// nine-key extension of this same test) are asserted below, in step 6,
    /// which owns the memo and the resolution count.
    #[test]
    fn resolve_runtime_scopes_keeps_delta_carrying_modifier_targets() {
        let mesh = ac_n3_five_key_mesh();
        let resolved = resolve_fixture(&modifier_carry_registry(), &mesh);
        let carrying = vec!["carrying".to_owned()];
        let no_modifiers: Vec<String> = Vec::new();
        let expected_keys: std::collections::BTreeSet<String> = [
            slicer_config::resolution::resolved_target_key("object", &no_modifiers, &[], None),
            slicer_config::resolution::resolved_target_key("object", &no_modifiers, &[], Some(0)),
            slicer_config::resolution::resolved_target_key("object", &carrying, &[], None),
            slicer_config::resolution::resolved_target_key("object", &carrying, &[], Some(0)),
            "\0resolved-tool:0".to_owned(),
        ]
        .into_iter()
        .collect();
        let actual_keys: std::collections::BTreeSet<String> =
            resolved.target_configs.keys().cloned().collect();
        assert_eq!(
            actual_keys, expected_keys,
            "eleven delta-less parameter modifiers and one delta-less NegativePart must contribute no key; only the carrying modifier's two subsets x two tool columns plus the tool-prefix key remain"
        );

        for tool_index in [None, Some(0)] {
            let key = slicer_config::resolution::resolved_target_key(
                "object",
                &carrying,
                &[],
                tool_index,
            );
            let config = resolved
                .target_configs
                .get(&key)
                .expect("the carrying modifier's target must be precomputed");
            assert_eq!(
                config.minimum_sparse_infill_area, 0.0,
                "the key built from the carrying modifier must resolve its delta (tool column {tool_index:?})"
            );
        }

        // (iii) Step 6 (packet 18, BUG-06): a SupportEnforcer is dropped from
        // `modifiers` by kind, so its id reaches no key's modifier segment,
        // but it still inserts "support_enforcer" into paint_semantics, which
        // ordered_subsets enumerates: two modifier subsets x two paint subsets
        // x two tool columns, plus the tool-prefix key = nine keys.
        let mut enforcer_mesh = ac_n3_five_key_mesh();
        enforcer_mesh.objects[0]
            .modifier_volumes
            .push(slicer_ir::ModifierVolume::new(
                "enforcer".into(),
                slicer_ir::IndexedTriangleSet::default(),
                slicer_ir::ConfigDelta::default(),
                0,
                slicer_ir::ModifierKind::SupportEnforcer,
            ));
        let enforcer_resolved = resolve_fixture(&modifier_carry_registry(), &enforcer_mesh);
        let enforcer_paint = vec!["support_enforcer".to_owned()];
        let no_paints: Vec<String> = Vec::new();
        let mut expected_nine: std::collections::BTreeSet<String> =
            std::collections::BTreeSet::new();
        for modifiers in [&no_modifiers, &carrying] {
            for paints in [&no_paints, &enforcer_paint] {
                for tool_index in [None, Some(0)] {
                    expected_nine.insert(slicer_config::resolution::resolved_target_key(
                        "object", modifiers, paints, tool_index,
                    ));
                }
            }
        }
        expected_nine.insert("\0resolved-tool:0".to_owned());
        let actual_nine: std::collections::BTreeSet<String> =
            enforcer_resolved.target_configs.keys().cloned().collect();
        assert_eq!(
            actual_nine, expected_nine,
            "a SupportEnforcer contributes its paint axis but no modifier segment: two modifier subsets x two paint subsets x two tool columns plus the tool-prefix key = nine keys"
        );

        // The paint segment (between the second and third `|` of a
        // `\0resolved-target:` key) carries the single length-prefixed
        // `16:support_enforcer,` entry in exactly four of the nine keys.
        fn paint_segment(key: &str) -> &str {
            key.split('|').nth(2).unwrap_or("")
        }
        let with_enforcer_paint = actual_nine
            .iter()
            .filter(|key| paint_segment(key).contains("16:support_enforcer,"))
            .count();
        assert_eq!(
            with_enforcer_paint, 4,
            "exactly the four keys whose paint subset is support_enforcer must carry its paint segment; got {actual_nine:?}"
        );

        // (b) The delta-less NegativePart's id appears in no key, and the
        // SupportEnforcer's id appears in no key's modifier segment (the
        // segment between the first and second `|` of a `\0resolved-target:`
        // key) — support kinds are filtered out of `modifiers` before
        // ordered_subsets.
        for key in &actual_nine {
            assert!(
                !key.contains("negative-part"),
                "the delta-less NegativePart is key-free; got {key}"
            );
            let modifier_segment = key.split('|').nth(1).unwrap_or("");
            assert!(
                !modifier_segment.contains("enforcer"),
                "a SupportEnforcer is filtered out of `modifiers` by kind, so its id reaches no modifier segment; got {key}"
            );
        }
    }

    /// AC-6 (packet 18, BUG-06): the memo makes the resolution cost
    /// independent of the delta-less modifier count.
    /// `RuntimeResolvedScopes::resolved_target_count` — the number of
    /// `resolve_scope_stack` calls actually performed, summed over the seed
    /// and expansion contexts — must be equal for the `n = 4 / 8 / 12`
    /// fixtures of AC-5, and for the five-key AC-N3 fixture strictly greater
    /// than that value and no more than twice it.
    #[test]
    fn resolve_runtime_scopes_resolution_count_is_independent_of_delta_less_modifiers() {
        let count_for = |n: usize| {
            let resolved = resolve_fixture(
                &nozzle_registry(Some("0.4")),
                &mesh_with_delta_less_modifiers(n),
            );
            assert_eq!(
                resolved.target_configs.len(),
                3,
                "n = {n}: the target map stays at three keys (AC-5)"
            );
            resolved.resolved_target_count
        };
        let counts: Vec<usize> = [4_usize, 8, 12].into_iter().map(count_for).collect();
        assert_eq!(
            counts[0], counts[1],
            "n = 4 vs n = 8: the resolution count must not grow with the delta-less modifier count; got {counts:?}"
        );
        assert_eq!(
            counts[1], counts[2],
            "n = 8 vs n = 12: the resolution count must not grow with the delta-less modifier count; got {counts:?}"
        );

        let five_key = resolve_fixture(&modifier_carry_registry(), &ac_n3_five_key_mesh());
        let base = counts[0];
        assert!(
            five_key.resolved_target_count > base,
            "the five-key AC-N3 fixture must perform strictly more resolutions than the three-key fixtures ({} vs {base})",
            five_key.resolved_target_count
        );
        assert!(
            five_key.resolved_target_count <= 2 * base,
            "the five-key AC-N3 fixture must perform no more than twice the three-key count ({} vs 2 x {base})",
            five_key.resolved_target_count
        );
    }

    /// Registry fixture declaring `nozzle_diameter` and, when `wildcard` is
    /// set, the `canonical_lightning_width:*` transport wildcard — but none of
    /// the raw width sources `canonical_lightning_width` derives from.
    fn lightning_gate_registry(wildcard: bool) -> slicer_config::ConfigSchemaRegistry {
        use slicer_config::{HostChannels, ModuleDeclaration};
        use slicer_ir::config_schema::{ConfigFieldEntry, ConfigSchema};

        let mut schema = ConfigSchema::default();
        schema.entries.insert(
            "nozzle_diameter".to_owned(),
            ConfigFieldEntry {
                field_type: "float".to_owned(),
                default: Some("0.4".to_owned()),
                ..ConfigFieldEntry::default()
            },
        );
        if wildcard {
            schema.entries.insert(
                "canonical_lightning_width:*".to_owned(),
                ConfigFieldEntry {
                    field_type: "float".to_owned(),
                    ..ConfigFieldEntry::default()
                },
            );
        }
        slicer_config::assemble_registry(
            &[ModuleDeclaration {
                module_id: "dev.pinch.test.lightning-gate".to_owned(),
                schema,
                ..ModuleDeclaration::default()
            }],
            &HostChannels::from_parts(Vec::new(), Vec::new(), Vec::new()),
        )
        .expect("lightning-gate fixture registry must be valid")
        .registry
    }

    /// Packet 05 (MX-024): canonical lightning width derivation is gated on the
    /// `canonical_lightning_width:*` registry wildcard. Without it (no
    /// lightning module loaded) a minimal registry missing the raw width
    /// sources resolves cleanly and carries no transport keys; with it the
    /// same missing sources fail closed with the derivation error.
    #[test]
    fn resolve_runtime_scopes_gates_canonical_lightning_width_on_wildcard_entry() {
        let mesh = mesh_with_delta_less_modifiers(0);
        let resolved = resolve_fixture(&lightning_gate_registry(false), &mesh);
        let prefix = slicer_sdk::host::CANONICAL_LIGHTNING_WIDTH_PREFIX;
        assert!(
            resolved
                .default_config
                .extensions
                .keys()
                .all(|key| !key.starts_with(prefix)),
            "lightning-absent registry must not receive canonical width transport keys: {:?}",
            resolved
                .default_config
                .extensions
                .keys()
                .collect::<Vec<_>>()
        );
        assert!(
            !resolved.target_configs.is_empty(),
            "the fixture must resolve at least one target config"
        );
        assert!(
            resolved
                .target_configs
                .values()
                .all(|config| config.extensions.keys().all(|key| !key.starts_with(prefix))),
            "no target config may carry canonical width transport keys without the wildcard"
        );

        let mut scoped = global_nozzle(Some(0.4));
        let error =
            match super::resolve_runtime_scopes(&lightning_gate_registry(true), &mut scoped, &mesh)
            {
                Ok(_) => panic!(
                    "a lightning-declaring registry without raw width sources must fail closed"
                ),
                Err(error) => error,
            };
        assert!(
            error
                .message()
                .contains("canonical lightning width derivation failed"),
            "error must name the canonical lightning width derivation, got: {}",
            error.message()
        );
    }

    /// AC-9 (packet 02 step 4): paint-derived tool discovery reads BOTH paint
    /// channels. A subdivided-only Material paint moves its tool out of
    /// `facet_values` (the decoder's colour reset clears the per-facet state)
    /// and leaves it only in `strokes`, so every host reader must union the
    /// two channels or silently lose the tool — ADR-0075 referenced-tool
    /// resolution, the MMU wipe-tower auto-enable, and the region-split
    /// Material axis all read this union.
    #[test]
    fn subdivided_only_paint_tools_are_discovered_by_host_readers() {
        fn strokes_only_object(id: &str, tools: &[u32]) -> slicer_ir::ObjectMesh {
            slicer_ir::ObjectMesh {
                id: id.into(),
                paint_data: Some(slicer_ir::FacetPaintData {
                    layers: vec![slicer_ir::PaintLayer {
                        semantic: slicer_ir::PaintSemantic::Material,
                        facet_values: vec![None],
                        strokes: tools
                            .iter()
                            .map(|tool| slicer_ir::PaintStroke {
                                triangles: vec![[slicer_ir::Point3::default(); 3]],
                                semantic: slicer_ir::PaintSemantic::Material,
                                value: slicer_ir::PaintValue::ToolIndex(*tool),
                            })
                            .collect(),
                    }],
                }),
                ..Default::default()
            }
        }

        fn resolve_tool_count(mesh: &slicer_ir::MeshIR) -> u32 {
            let registry = nozzle_registry(Some("0.4"));
            let mut scoped = global_nozzle(Some(0.4));
            super::merge_model_scopes(&registry, &mut scoped, mesh).unwrap();
            super::resolve_runtime_scopes(&registry, &mut scoped, mesh)
                .expect("strokes-only paint must resolve")
                .topology
                .tool_count
        }

        // Two-tool strokes-only object: the union must see both tools.
        let object = strokes_only_object("object", &[0, 2]);
        assert_eq!(
            super::painted_tool_indices(&object),
            std::collections::BTreeSet::from([0, 2]),
            "painted_tool_indices must union facet_values with stroke values"
        );
        let mesh = slicer_ir::MeshIR {
            objects: vec![object],
            ..Default::default()
        };
        assert!(
            super::paint_references_multiple_tools(&mesh),
            "the wipe-tower predicate must see both stroke-carried tools"
        );
        assert_eq!(
            resolve_tool_count(&mesh),
            3,
            "tools 0 and 2 must lift tool_count 1 -> 3 with no tool_config: statement"
        );

        // Single-tool control keeps ONLY ToolIndex(1): resolve_tool_topology
        // starts at tool_count = 1 and raises via referenced_tool.saturating_add(1),
        // so a lone ToolIndex(0) would leave the count at 1 and assert nothing
        // about the union; {1} makes the union lift it 1 -> 2 while the
        // multi-tool predicate stays false.
        let object = strokes_only_object("object", &[1]);
        assert_eq!(
            super::painted_tool_indices(&object),
            std::collections::BTreeSet::from([1])
        );
        let mesh = slicer_ir::MeshIR {
            objects: vec![object],
            ..Default::default()
        };
        assert!(!super::paint_references_multiple_tools(&mesh));
        assert_eq!(resolve_tool_count(&mesh), 2);
    }

    #[test]
    fn public_scope_resolution_uses_tool_index_for_tool_placeholders() {
        use slicer_config::{assemble_registry, HostChannels, ModuleDeclaration};
        use slicer_ir::config_schema::{ConfigFieldEntry, ConfigSchema};

        let mut schema = ConfigSchema::default();
        schema.entries.insert(
            "nozzle_diameter".to_owned(),
            ConfigFieldEntry {
                field_type: "float".to_owned(),
                ..ConfigFieldEntry::default()
            },
        );
        schema.entries.insert(
            "outer_wall_line_width".to_owned(),
            ConfigFieldEntry {
                field_type: "float_or_percent".to_owned(),
                base_key: Some("nozzle_diameter".to_owned()),
                ..ConfigFieldEntry::default()
            },
        );
        let registry = assemble_registry(
            &[ModuleDeclaration {
                module_id: "dev.pinch.test.scope-maps".to_owned(),
                schema,
                ..ModuleDeclaration::default()
            }],
            &HostChannels::from_parts(Vec::new(), Vec::new(), Vec::new()),
        )
        .expect("scope-maps fixture registry must be valid")
        .registry;
        let context = slicer_config::ExpansionContext {
            nozzle_diameter_mm: 0.4,
            tool_bases: std::collections::BTreeMap::from([(
                1u32,
                std::collections::BTreeMap::from([("nozzle_diameter".to_owned(), 0.6)]),
            )]),
            ..slicer_config::ExpansionContext::default()
        };

        let mut ingestor = slicer_config::ConfigIngestor::new(&registry);
        ingestor
            .ingest_delta(
                slicer_config::ConfigScope::Global,
                &HashMap::from([(
                    "outer_wall_line_width".to_owned(),
                    ConfigValue::Percent(150.0),
                )]),
            )
            .unwrap();
        let scoped = ingestor.finish().scoped;
        let resolve = |target| {
            slicer_config::resolve_scope_stack(&registry, &scoped, &target, &context).unwrap()
        };
        let global = resolve(slicer_config::ResolutionTarget::default());
        let object = resolve(slicer_config::ResolutionTarget {
            object_id: "obj".to_owned(),
            ..Default::default()
        });
        let tool = resolve(slicer_config::ResolutionTarget {
            tool_index: Some(1),
            ..Default::default()
        });

        let width = |config: &slicer_ir::ResolvedConfig, label: &str| match config
            .to_config_map()
            .get("outer_wall_line_width")
        {
            Some(ConfigValue::FloatOrPercent {
                value,
                is_percent: false,
            }) => *value,
            other => panic!("{label}: expected absolute FloatOrPercent, got {other:?}"),
        };
        assert!(
            (width(&global, "global") - 0.6).abs() <= 1e-12,
            "global must expand 150% of the 0.4 merged base"
        );
        assert!(
            (width(&object, "object") - 0.6).abs() <= 1e-12,
            "object must expand 150% of the 0.4 merged base"
        );
        assert!(
            (width(&tool, "tool 1") - 0.9).abs() <= 1e-12,
            "tool 1 must expand 150% of its 0.6 tool base; deleting the \
             resolver's tool context would use the global base"
        );
    }

    #[test]
    fn resolved_host_options_use_authored_boolean_and_tool_strings() {
        let registry =
            slicer_config::assemble_registry(&[], &slicer_config::HostChannels::from_live())
                .unwrap()
                .registry;
        let mut ingestor = slicer_config::ConfigIngestor::new(&registry);
        ingestor
            .ingest_delta(
                slicer_config::ConfigScope::Global,
                &HashMap::from([
                    (
                        "use_relative_e_distances".into(),
                        ConfigValue::String("0".into()),
                    ),
                    ("support_filament".into(), ConfigValue::String("2".into())),
                    (
                        "support_interface_filament".into(),
                        ConfigValue::String("3".into()),
                    ),
                    ("filament_density".into(), ConfigValue::Float(1.24)),
                ]),
            )
            .unwrap();
        let outcome = ingestor.finish();
        assert!(
            outcome.warnings.is_empty(),
            "host keys must be recognized by the live registry"
        );
        let config = slicer_config::resolve_scope_stack(
            &registry,
            &outcome.scoped,
            &slicer_config::ResolutionTarget::default(),
            &slicer_config::ExpansionContext {
                nozzle_diameter_mm: 0.4,
                ..Default::default()
            },
        )
        .unwrap();
        let (relative, tools) = super::resolved_host_options(&config, 3);
        assert!(!relative, "authored string 0 must select absolute E");
        assert_eq!(tools.support_tool, 1);
        assert_eq!(tools.interface_tool, 2);
        assert_eq!(tools.tool_count, 3);
    }

    #[test]
    fn configured_fill_holders_include_scoped_overrides() {
        let default = ResolvedConfig::default();
        let mut targets = BTreeMap::new();
        let mut object_scoped = ResolvedConfig {
            top_fill_holder: "com.example.missing".to_string(),
            ..ResolvedConfig::default()
        };
        object_scoped.extensions.insert(
            "internal_solid_fill_holder".to_string(),
            ConfigValue::String("com.example.missing-internal-solid".to_string()),
        );
        targets.insert("object:obj-a".to_string(), object_scoped);
        let pairs = super::configured_fill_holders(&default, &targets);
        assert!(
            pairs.iter().any(|(claim, holder)| {
                *claim == "claim:top-fill" && *holder == "com.example.missing"
            }),
            "an object-scoped holder override must be validated: {pairs:?}"
        );
        assert!(
            pairs.iter().any(|(claim, holder)| {
                *claim == "claim:internal-solid-fill"
                    && *holder == "com.example.missing-internal-solid"
            }),
            "an object-scoped internal-solid holder override must be validated: {pairs:?}"
        );
        assert!(
            pairs.iter().any(|(claim, holder)| {
                *claim == "claim:internal-solid-fill" && *holder == "rectilinear-infill"
            }),
            "the default internal-solid holder must be validated: {pairs:?}"
        );
        assert_eq!(
            pairs
                .iter()
                .filter(|(claim, holder)| {
                    *claim == "claim:top-fill" && *holder == default.top_fill_holder.as_str()
                })
                .count(),
            1,
            "the global holder must appear exactly once"
        );
    }

    #[test]
    fn feature_filament_selectors_are_declared_host_keys() {
        // Ticket 152 (A-2d8d71c1): the six `*_filament_id` keys were read by
        // `parse_feature_filament_selection` but declared nowhere, so the
        // ingestor warn-dropped every authored value and the feature could
        // never fire in production. This goes through the live registry and
        // the real resolution path, not a hand-built map.
        let registry =
            slicer_config::assemble_registry(&[], &slicer_config::HostChannels::from_live())
                .unwrap()
                .registry;
        let mut ingestor = slicer_config::ConfigIngestor::new(&registry);
        let mut source: HashMap<String, ConfigValue> = HashMap::new();
        for (index, key) in [
            "sparse_infill_filament_id",
            "internal_solid_filament_id",
            "top_surface_filament_id",
            "bottom_surface_filament_id",
            "inner_wall_filament_id",
            "outer_wall_filament_id",
        ]
        .iter()
        .enumerate()
        {
            source.insert((*key).to_string(), ConfigValue::Int(index as i64 + 1));
        }
        // The tool count is supplied explicitly below; `filament_density` is
        // only here so the fixture carries a configured host key. It is a
        // scalar since ADR-0075 — the authored per-filament vector lives on the
        // tool tier, not on this key.
        source.insert("filament_density".into(), ConfigValue::Float(1.24));
        ingestor
            .ingest_delta(slicer_config::ConfigScope::Global, &source)
            .unwrap();
        let outcome = ingestor.finish();
        assert!(
            outcome.warnings.is_empty(),
            "the six *_filament_id selectors must be recognized host keys: {:?}",
            outcome.warnings
        );
        let config = slicer_config::resolve_scope_stack(
            &registry,
            &outcome.scoped,
            &slicer_config::ResolutionTarget::default(),
            &slicer_config::ExpansionContext {
                nozzle_diameter_mm: 0.4,
                ..Default::default()
            },
        )
        .unwrap();
        let (_, tools) = super::resolved_host_options(&config, 6);
        assert_eq!(tools.feature_filaments.sparse, Some(0));
        assert_eq!(tools.feature_filaments.internal_solid, Some(1));
        assert_eq!(tools.feature_filaments.top_surface, Some(2));
        assert_eq!(tools.feature_filaments.bottom_surface, Some(3));
        assert_eq!(tools.feature_filaments.inner_wall, Some(4));
        assert_eq!(tools.feature_filaments.outer_wall, Some(5));
    }

    #[test]
    fn expanded_global_overlay_feeds_feedrate_config() {
        use super::overlay_expanded_global;
        // The raw source still carries the unexpanded overhang percent
        // placeholder; the host-expanded global carries the absolute value.
        let mut raw = HashMap::new();
        raw.insert("outer_wall_speed".to_string(), ConfigValue::Float(60.0));
        raw.insert("overhang_1_4_speed".to_string(), ConfigValue::Percent(25.0));
        let mut expanded = slicer_ir::ResolvedConfig {
            outer_wall_speed: 60.0,
            ..slicer_ir::ResolvedConfig::default()
        };
        expanded
            .extensions
            .insert("overhang_1_4_speed".to_owned(), ConfigValue::Float(15.0));
        let overlaid = overlay_expanded_global(&raw, &expanded);
        let feed = slicer_ir::FeedrateConfig::from_raw_config(&overlaid);
        assert_eq!(
            feed.overhang_1_4_speed, 15.0,
            "the expanded overlay must deliver absolute overhang mm/s"
        );
        // Without the overlay the percent placeholder keeps the 0.0 default.
        let feed_raw = slicer_ir::FeedrateConfig::from_raw_config(&raw);
        assert_eq!(
            feed_raw.overhang_1_4_speed, 0.0,
            "a raw percent placeholder must not leak into the feedrate table"
        );
    }

    #[test]
    fn parse_support_tool_selection_rebases_valid_orca_filament_indices() {
        let absent = HashMap::<String, ConfigValue>::new();
        let selection = parse_support_tool_selection(&absent, 1);
        assert_eq!(selection.support_tool, 0);
        assert_eq!(selection.interface_tool, 0);

        let mut zero = HashMap::new();
        zero.insert("enable_support".to_string(), ConfigValue::Bool(false));
        zero.insert("support_filament".to_string(), ConfigValue::Int(0));
        zero.insert(
            "support_interface_filament".to_string(),
            ConfigValue::Int(0),
        );
        let selection = parse_support_tool_selection(&zero, 1);
        assert_eq!(selection.support_tool, 0);
        assert_eq!(selection.interface_tool, 0);

        let mut configured = HashMap::new();
        configured.insert("enable_support".to_string(), ConfigValue::Bool(true));
        configured.insert("support_filament".to_string(), ConfigValue::Int(2));
        configured.insert(
            "support_interface_filament".to_string(),
            ConfigValue::Int(3),
        );
        let selection = parse_support_tool_selection(&configured, 3);
        assert_eq!(selection.support_tool, 1);
        assert_eq!(selection.interface_tool, 2);
    }

    #[test]
    fn parse_support_tool_selection_rejects_invalid_or_out_of_range_indices() {
        let mut invalid = HashMap::new();
        invalid.insert("support_filament".to_string(), ConfigValue::Int(-1));
        invalid.insert(
            "support_interface_filament".to_string(),
            ConfigValue::Int(i64::from(u32::MAX) + 2),
        );
        let selection = parse_support_tool_selection(&invalid, 1);
        assert_eq!(selection.support_tool, 0);
        assert_eq!(selection.interface_tool, 0);

        let mut extreme = HashMap::new();
        extreme.insert("support_filament".to_string(), ConfigValue::Int(i64::MAX));
        extreme.insert(
            "support_interface_filament".to_string(),
            ConfigValue::Int(i64::MIN),
        );
        let selection = parse_support_tool_selection(&extreme, 1);
        assert_eq!(selection.support_tool, 0);
        assert_eq!(selection.interface_tool, 0);
    }

    #[test]
    fn support_interface_not_for_body_defaults_true_and_advances_colliding_body() {
        // Absent key means canonical default true; a default profile never
        // changes assignment (both tools 0, single tool).
        let absent = HashMap::<String, ConfigValue>::new();
        let selection = parse_support_tool_selection(&absent, 1);
        assert!(selection.support_interface_not_for_body);
        assert_eq!(selection.support_tool, 0);

        // Explicit false is honoured (all spellings) and never advances.
        for value in [
            ConfigValue::Bool(false),
            ConfigValue::Int(0),
            ConfigValue::String("false".to_string()),
            ConfigValue::String("0".to_string()),
        ] {
            let mut cfg = HashMap::new();
            cfg.insert(
                "filament_density".to_string(),
                ConfigValue::List(vec![ConfigValue::Float(1.24), ConfigValue::Float(1.24)]),
            );
            cfg.insert("support_filament".to_string(), ConfigValue::Int(2));
            cfg.insert(
                "support_interface_filament".to_string(),
                ConfigValue::Int(2),
            );
            cfg.insert("support_interface_not_for_body".to_string(), value);
            let selection = parse_support_tool_selection(&cfg, 2);
            assert!(!selection.support_interface_not_for_body);
            assert_eq!(selection.support_tool, 1);
            assert_eq!(selection.interface_tool, 1);
        }

        // Default true with an explicitly configured colliding interface and
        // another tool available advances the body to the smallest
        // non-interface tool.
        let mut colliding = HashMap::new();
        colliding.insert(
            "filament_density".to_string(),
            ConfigValue::List(vec![ConfigValue::Float(1.24), ConfigValue::Float(1.24)]),
        );
        colliding.insert("support_filament".to_string(), ConfigValue::Int(2));
        colliding.insert(
            "support_interface_filament".to_string(),
            ConfigValue::Int(2),
        );
        let selection = parse_support_tool_selection(&colliding, 2);
        assert!(selection.support_interface_not_for_body);
        assert_eq!(selection.interface_tool, 1);
        assert_eq!(selection.support_tool, 0);

        // No advancement when the interface was never explicitly configured,
        // even on a multi-tool machine with colliding tools.
        let mut implicit = HashMap::new();
        implicit.insert(
            "filament_density".to_string(),
            ConfigValue::List(vec![ConfigValue::Float(1.24), ConfigValue::Float(1.24)]),
        );
        let selection = parse_support_tool_selection(&implicit, 2);
        assert_eq!(selection.support_tool, 0);

        // No advancement on a single-tool machine.
        let mut single = HashMap::new();
        single.insert("support_filament".to_string(), ConfigValue::Int(2));
        single.insert(
            "support_interface_filament".to_string(),
            ConfigValue::Int(2),
        );
        let selection = parse_support_tool_selection(&single, 1);
        assert_eq!(selection.support_tool, 1);
    }

    #[test]
    fn parse_feature_filament_selection_rebases_configured_one_based_indices() {
        let absent = HashMap::<String, ConfigValue>::new();
        let selection = parse_feature_filament_selection(&absent, 1);
        assert_eq!(selection.sparse, None);
        assert_eq!(selection.internal_solid, None);
        assert_eq!(selection.top_surface, None);
        assert_eq!(selection.bottom_surface, None);
        assert_eq!(selection.inner_wall, None);
        assert_eq!(selection.outer_wall, None);

        // Three configured tools; every key carries a 1-based Orca index.
        let mut configured = HashMap::new();
        configured.insert(
            "filament_density".to_string(),
            ConfigValue::List(vec![
                ConfigValue::Float(1.24),
                ConfigValue::Float(1.24),
                ConfigValue::Float(1.24),
            ]),
        );
        configured.insert("sparse_infill_filament_id".to_string(), ConfigValue::Int(2));
        configured.insert(
            "internal_solid_filament_id".to_string(),
            ConfigValue::Int(3),
        );
        configured.insert("top_surface_filament_id".to_string(), ConfigValue::Int(1));
        configured.insert(
            "bottom_surface_filament_id".to_string(),
            ConfigValue::Int(3),
        );
        configured.insert("inner_wall_filament_id".to_string(), ConfigValue::Int(2));
        configured.insert("outer_wall_filament_id".to_string(), ConfigValue::Int(1));
        let selection = parse_support_tool_selection(&configured, 3);
        assert_eq!(selection.tool_count, 3);
        let features = selection.feature_filaments;
        assert_eq!(features.sparse, Some(1));
        assert_eq!(features.internal_solid, Some(2));
        assert_eq!(features.top_surface, Some(0));
        assert_eq!(features.bottom_surface, Some(2));
        assert_eq!(features.inner_wall, Some(1));
        assert_eq!(features.outer_wall, Some(0));
    }

    #[test]
    fn parse_feature_filament_selection_zero_and_invalid_mean_inherit() {
        // Canonical 0 = Default: inherit, never an explicit tool — so the
        // parser yields `None`, and so do absent, negative, and non-`Int`
        // spellings (the support-selector precedent maps those to tool 0;
        // here tool 0 must stay reachable only as an explicit `1`).
        let mut zero = HashMap::new();
        zero.insert("sparse_infill_filament_id".to_string(), ConfigValue::Int(0));
        zero.insert(
            "outer_wall_filament_id".to_string(),
            ConfigValue::Float(2.0),
        );
        zero.insert(
            "inner_wall_filament_id".to_string(),
            ConfigValue::String("2".to_string()),
        );
        zero.insert("top_surface_filament_id".to_string(), ConfigValue::Int(-1));
        let selection = parse_feature_filament_selection(&zero, 3);
        assert_eq!(selection.sparse, None);
        assert_eq!(selection.outer_wall, None);
        assert_eq!(selection.inner_wall, None);
        assert_eq!(selection.top_surface, None);
        assert_eq!(selection.internal_solid, None);
        assert_eq!(selection.bottom_surface, None);
    }

    #[test]
    fn parse_feature_filament_selection_clamps_explicit_index_to_tool_count() {
        // Canonical `clamp_feature_filament_to_valid`: an explicit index past
        // the last configured tool clamps to it instead of rejecting.
        let mut clamped = HashMap::new();
        clamped.insert(
            "filament_density".to_string(),
            ConfigValue::List(vec![ConfigValue::Float(1.24), ConfigValue::Float(1.24)]),
        );
        clamped.insert("sparse_infill_filament_id".to_string(), ConfigValue::Int(9));
        clamped.insert(
            "outer_wall_filament_id".to_string(),
            ConfigValue::Int(i64::MAX),
        );
        let selection = parse_support_tool_selection(&clamped, 2);
        assert_eq!(selection.tool_count, 2);
        assert_eq!(selection.feature_filaments.sparse, Some(1));
        assert_eq!(selection.feature_filaments.outer_wall, Some(1));

        // A single-tool machine folds every explicit selector onto tool 0.
        let mut single = HashMap::new();
        single.insert(
            "bottom_surface_filament_id".to_string(),
            ConfigValue::Int(4),
        );
        let selection = parse_feature_filament_selection(&single, 1);
        assert_eq!(selection.bottom_surface, Some(0));
    }

    #[test]
    fn host_support_warning_reaches_degraded_slice_collector() {
        let collector = Arc::new(Mutex::new(
            crate::progress_events::SliceEventCollector::new(),
        ));
        let sink = crate::progress_events::RuntimeProgressSink::new(
            Arc::new(crate::progress_events::NullEmitter),
            Arc::clone(&collector),
        );
        // exhaustive: no Default impl for ModuleAccessAudit; audit fixture pins every access-audit field
        let audit = ModuleAccessAudit {
            module_id: "support-geometry".into(),
            runtime_reads: Vec::new(),
            runtime_writes: Vec::new(),
            batch_calls: Vec::new(),
            // exhaustive: no Default impl for Diagnostic; audit fixture pins the full diagnostic shape
            diagnostics: vec![Diagnostic {
                severity: DiagnosticSeverity::Warn,
                code: 1200,
                layer: None,
                object_id: None,
                message: "support demand unmet".into(),
            }],
        };

        emit_host_support_diagnostics(&sink, "slice", &[audit]);

        let collector = collector.lock().unwrap();
        assert!(collector.is_degraded());
        assert_eq!(collector.non_fatal_count(), 1);
        assert_eq!(collector.events()[0].error.as_ref().unwrap().code, 1200);
        assert_eq!(
            collector.events()[0].error.as_ref().unwrap().message,
            "support demand unmet"
        );
    }

    #[test]
    fn host_duplicate_support_diagnostic_reaches_degraded_slice_collector() {
        let collector = Arc::new(Mutex::new(
            crate::progress_events::SliceEventCollector::new(),
        ));
        let sink = crate::progress_events::RuntimeProgressSink::new(
            Arc::new(crate::progress_events::NullEmitter),
            Arc::clone(&collector),
        );
        // exhaustive: no Default impl for ModuleAccessAudit; audit fixture pins every access-audit field
        let audit = ModuleAccessAudit {
            module_id: "support-geometry".into(),
            runtime_reads: Vec::new(),
            runtime_writes: Vec::new(),
            batch_calls: Vec::new(),
            // exhaustive: no Default impl for Diagnostic; audit fixture pins the full diagnostic shape
            diagnostics: vec![Diagnostic {
                severity: DiagnosticSeverity::Warn,
                code: 1202,
                layer: Some(7),
                object_id: Some("body-1".into()),
                message: "duplicate support region rejected".into(),
            }],
        };

        emit_host_support_diagnostics(&sink, "slice", &[audit]);

        let collector = collector.lock().unwrap();
        assert!(collector.is_degraded());
        assert_eq!(collector.non_fatal_count(), 1);
        let error = collector.events()[0].error.as_ref().unwrap();
        assert_eq!(error.code, 1202);
        assert_eq!(error.message, "duplicate support region rejected");
        assert_eq!(error.fatal, false);
    }

    // ── Step 6a: seed_expansion_context nozzle_diameter fallback ────────────

    /// Registry fixture declaring one module-manifest `nozzle_diameter` with the
    /// given default — the same channel `assemble_registry` reads from
    /// `modules/core-modules/*/*.toml` on the live path.
    fn nozzle_registry(default: Option<&str>) -> slicer_config::ConfigSchemaRegistry {
        use slicer_config::{HostChannels, ModuleDeclaration};
        use slicer_ir::config_schema::{ConfigFieldEntry, ConfigSchema};

        let mut schema = ConfigSchema::default();
        schema.entries.insert(
            "nozzle_diameter".to_owned(),
            ConfigFieldEntry {
                field_type: "float".to_owned(),
                default: default.map(str::to_owned),
                ..ConfigFieldEntry::default()
            },
        );
        declare_canonical_width_test_keys(&mut schema);
        slicer_config::assemble_registry(
            &[ModuleDeclaration {
                module_id: "dev.pinch.test.seed-expansion".to_owned(),
                schema,
                ..ModuleDeclaration::default()
            }],
            &HostChannels::from_parts(Vec::new(), Vec::new(), Vec::new()),
        )
        .expect("seed-expansion fixture registry must be valid")
        .registry
    }

    fn global_nozzle(value: Option<f64>) -> slicer_config::ScopedConfig {
        let mut scoped = slicer_config::ScopedConfig::default();
        if let Some(value) = value {
            scoped.deltas.insert(
                slicer_config::ConfigScope::Global,
                slicer_config::ScopeDelta {
                    values: std::collections::BTreeMap::from([(
                        "nozzle_diameter".to_owned(),
                        ConfigValue::Float(value),
                    )]),
                },
            );
        }
        scoped
    }

    /// Residual-red session: `absolute_config_number` applies the Orca wire
    /// shape leniency `extract_float_or_first` documents — a per-filament
    /// `List` resolves through its first element and a numeric string parses —
    /// while percent forms stay non-absolute and an empty envelope carries no
    /// value.
    #[test]
    fn absolute_config_number_accepts_orca_wire_shapes() {
        use slicer_ir::ConfigValue;
        assert_eq!(
            super::absolute_config_number(&ConfigValue::List(vec![ConfigValue::String(
                "0.4".to_owned()
            )])),
            Some(0.4)
        );
        assert_eq!(
            super::absolute_config_number(&ConfigValue::List(vec![ConfigValue::Float(0.6)])),
            Some(0.6)
        );
        assert_eq!(
            super::absolute_config_number(&ConfigValue::String(" 0.5 ".to_owned())),
            Some(0.5)
        );
        assert_eq!(
            super::absolute_config_number(&ConfigValue::String("50%".to_owned())),
            None,
            "percent forms are not absolute"
        );
        assert_eq!(
            super::absolute_config_number(&ConfigValue::List(vec![])),
            None,
            "an empty envelope carries no value"
        );
    }

    /// Exit condition 1: an authored value must keep winning over the
    /// registry default. Deleting the authored branch and always reading the
    /// registry would resolve 0.4 here and fail this assertion.
    #[test]
    fn seed_expansion_context_prefers_authored_nozzle_over_registry_default() {
        let registry = nozzle_registry(Some("0.4"));
        let context = super::seed_expansion_context(&registry, &global_nozzle(Some(0.7)))
            .expect("authored nozzle_diameter must seed the expansion context");
        assert_eq!(
            context.nozzle_diameter_mm, 0.7,
            "an authored nozzle_diameter must win over the registry default"
        );
    }

    /// Exit condition 2: the unauthored fallback must be derived from the
    /// assembled registry, never a pasted 0.4 literal. The fixture declares a
    /// non-0.4 default (0.55) so a hardcoded literal fails this assertion.
    #[test]
    fn seed_expansion_context_falls_back_to_registry_default() {
        let registry = nozzle_registry(Some("0.55"));
        let context = super::seed_expansion_context(&registry, &global_nozzle(None))
            .expect("unauthored nozzle_diameter must fall back to the registry default");
        assert_eq!(
            context.nozzle_diameter_mm, 0.55,
            "the fallback must be the registry-declared default, not a code literal"
        );
    }

    /// A registry that declares no default seeds nothing: the missing-base
    /// error is preserved instead of inventing a value.
    #[test]
    fn seed_expansion_context_errors_when_registry_declares_no_default() {
        let registry = nozzle_registry(None);
        let error = super::seed_expansion_context(&registry, &global_nozzle(None))
            .expect_err("absent authored value and absent registry default must error");
        assert!(
            error.message().contains("nozzle_diameter"),
            "the missing-base error must name nozzle_diameter, got {error:?}"
        );
    }

    // ── Packet orca-feature-gaps_69: NOZZLE_HRC_CHECKER evaluator ──────────

    fn hrc_inputs(global_hrc: i64, extruder_type: &str, required: i64) -> NozzleHrcInputs {
        // exhaustive: single-extruder fixture pins every NozzleHrcInputs field for the canonical warning comparison.
        NozzleHrcInputs {
            global_nozzle_hrc: global_hrc,
            extruder_types: BTreeMap::from([(0, extruder_type.to_owned())]),
            tool_required_hrc: BTreeMap::from([(0, required)]),
            filament_map: vec![0],
            extruder_count: 1,
        }
    }

    /// AC-2: the canonical hardness table and the strict-`<` / zero-hardness
    /// boundaries of `GCodeProcessor::update_slice_warnings`.
    #[test]
    fn nozzle_hrc_hardness_lookup_and_strict_boundary() {
        use slicer_ir::resolved_config::hrc_for_nozzle_type;

        for (nozzle_type, expected) in [
            ("undefine", 0),
            ("brass", 2),
            ("stainless_steel", 20),
            ("hardened_steel", 55),
            ("tungsten_carbide", 85),
        ] {
            assert_eq!(
                hrc_for_nozzle_type(nozzle_type),
                expected,
                "{nozzle_type} hardness"
            );
        }
        assert_eq!(
            hrc_for_nozzle_type("titanium"),
            0,
            "unknown nozzle_type falls back to 0 (canonical catch fallback)"
        );
        assert_eq!(
            hrc_for_nozzle_type("E3D"),
            0,
            "E3D is absent from canonical PrintConfig's registered enum"
        );

        for (nozzle_type, below, equal) in [
            ("brass", 3, 2),
            ("stainless_steel", 21, 20),
            ("hardened_steel", 56, 55),
        ] {
            let warnings = evaluate_nozzle_hrc_warnings(&[0], &hrc_inputs(0, nozzle_type, below));
            assert_eq!(
                warnings.len(),
                1,
                "{nozzle_type} hardness must be strictly below requirement {below}"
            );
            assert_eq!(warnings[0].level, 3);
            assert_eq!(warnings[0].error_code, "1000C002");
            assert_eq!(
                warnings[0].msg,
                "the_actual_nozzle_hrc_smaller_than_the_required_nozzle_hrc"
            );
            assert_eq!(warnings[0].params, vec!["0".to_string()]);

            assert!(
                evaluate_nozzle_hrc_warnings(&[0], &hrc_inputs(0, nozzle_type, equal)).is_empty(),
                "{nozzle_type} equality must not warn"
            );
        }

        assert!(
            evaluate_nozzle_hrc_warnings(&[0], &hrc_inputs(0, "tungsten_carbide", 85)).is_empty(),
            "tungsten_carbide 85 vs required 85 must not warn"
        );
        assert_eq!(
            evaluate_nozzle_hrc_warnings(&[0], &hrc_inputs(0, "tungsten_carbide", 86)).len(),
            1,
            "tungsten_carbide 85 vs required 86 must warn"
        );

        assert!(
            evaluate_nozzle_hrc_warnings(&[0], &hrc_inputs(0, "undefine", 85)).is_empty(),
            "unknown hardness (0) must never warn even against required 85"
        );
        assert!(
            evaluate_nozzle_hrc_warnings(&[0], &hrc_inputs(0, "undefine", 500)).is_empty(),
            "unknown hardness (0) must never warn even at the max requirement"
        );
    }

    /// AC-3: scalar `nozzle_hrc > 0` overrides `nozzle_type` in both
    /// directions; 0 falls back to the type lookup.
    #[test]
    fn nozzle_hrc_scalar_overrides_nozzle_type() {
        assert!(
            evaluate_nozzle_hrc_warnings(&[0], &hrc_inputs(55, "brass", 50)).is_empty(),
            "nozzle_hrc = 55 raises brass (2) above required 50"
        );

        let warnings = evaluate_nozzle_hrc_warnings(&[0], &hrc_inputs(20, "hardened_steel", 50));
        assert_eq!(warnings.len(), 1);
        assert_eq!(
            warnings[0].params,
            vec!["0".to_string()],
            "nozzle_hrc = 20 lowers hardened_steel (55) below required 50"
        );

        assert!(
            evaluate_nozzle_hrc_warnings(&[0], &hrc_inputs(0, "hardened_steel", 50)).is_empty(),
            "nozzle_hrc = 0 falls back to nozzle_type hardness"
        );
    }

    /// AC-4: per-tool requirement routed through `filament_map` to the
    /// per-extruder hardness; only used tools participate.
    #[test]
    fn nozzle_hrc_multi_extruder_and_unused_tool() {
        // exhaustive: two-extruder fixture pins every NozzleHrcInputs field for filament_map routing.
        let inputs = NozzleHrcInputs {
            global_nozzle_hrc: 0,
            extruder_types: BTreeMap::from([
                (0, "brass".to_owned()),
                (1, "hardened_steel".to_owned()),
            ]),
            tool_required_hrc: BTreeMap::from([(0, 50), (1, 50)]),
            filament_map: vec![0, 1],
            extruder_count: 2,
        };

        let both = evaluate_nozzle_hrc_warnings(&[0, 1], &inputs);
        assert_eq!(both.len(), 1);
        assert_eq!(both[0].level, 3);
        assert_eq!(both[0].error_code, "1000C002");
        assert_eq!(
            both[0].msg,
            "the_actual_nozzle_hrc_smaller_than_the_required_nozzle_hrc"
        );
        assert_eq!(
            both[0].params,
            vec!["0".to_string()],
            "only brass tool 0 is below 50"
        );

        assert!(
            evaluate_nozzle_hrc_warnings(&[1], &inputs).is_empty(),
            "unused tool 0 (the only offending tool) must not warn"
        );

        let reversed = NozzleHrcInputs {
            filament_map: vec![1, 0],
            ..inputs.clone()
        };
        let routed = evaluate_nozzle_hrc_warnings(&[0, 1], &reversed);
        assert_eq!(
            routed.len(),
            1,
            "tool 1 maps to brass extruder 0 through the swapped filament_map"
        );
        assert_eq!(routed[0].params, vec!["1".to_string()]);

        // Unsorted/duplicate caller input still yields ascending unique params.
        let duplicated = evaluate_nozzle_hrc_warnings(&[1, 0, 0], &inputs);
        assert_eq!(duplicated.len(), 1);
        assert_eq!(duplicated[0].params, vec!["0".to_string()]);
    }
}
