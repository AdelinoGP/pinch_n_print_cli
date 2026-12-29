//! Immutable execution-plan contracts for the host scheduler.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use slicer_ir::{
    ActiveRegion, AnchoredEntity, CapabilityDerivedEventClosure, ConfigKey, ConfigValue,
    ConfigView, GlobalLayer, ModuleId, RegionKey, RegionPlan, ResolvedConfig, StageId,
};

use crate::manifest::DiagnosticLevel;
use crate::manifest::{LoadDiagnostic, LoadedModule};
use crate::region_split::{aggregate_region_splits, AggregatedRegionSplitEntry};

/// Canonical scheduler stage ordering for the live host path
/// (docs/04 §Fixed Stage Order). Modules discovered by
/// [`load_live_modules_for_plan`] are grouped and sorted in this
/// order; stages not present among the loaded modules are skipped.
pub const STAGE_ORDER: &[&str] = &[
    "PrePass::MeshAnalysis",
    "PrePass::LayerPlanning",
    "PrePass::RegionMapping",
    "PrePass::Slice",
    // SliceTransform runs on the just-sliced geometry, before any whole-print
    // consumer derives overhangs, shells or support from it.
    "PrePass::SliceTransform",
    // OverhangAnnotation derives overhang from the committed slices
    // (OrcaSlicer's `detect_overhangs_for_lift` diffs consecutive `lslices`),
    // so it runs strictly AFTER Slice — never re-slicing the mesh.
    "PrePass::OverhangAnnotation",
    "PrePass::ShellClassification",
    "PrePass::PaintSegmentation",
    "PrePass::SupportAnalysis",
    "PrePass::SupportGeometry",
    "PrePass::SeamPlanning",
    // SlicePostProcess runs last in the prepass: only Tier-2 consumers see it.
    "PrePass::SlicePostProcess",
    "Layer::PaintRegionAnnotation",
    "Layer::Perimeters",
    "Layer::PerimetersPostProcess",
    "Layer::Infill",
    "Layer::InfillPostProcess",
    "Layer::Support",
    "Layer::SupportPostProcess",
    "Layer::AnchoredEvents",
    "Layer::PathOptimization",
    "PostPass::LayerFinalization",
    "PostPass::GCodeEmit",
    "PostPass::GCodePostProcess",
    "PostPass::TextPostProcess",
];

/// Build the `Arc<ConfigView>` bound for one `LoadedModule` on the live
/// host/runtime path.
///
/// The per-module view is pre-filtered from the fully resolved config
/// (`ResolvedConfig::to_config_map`) to the module's declared
/// `config_schema.entries` keys (the canonical declared-read set per
/// docs/03 §host-boundary enforcement and docs/02 §pre-filtered config),
/// then frozen behind an `Arc` so downstream consumers cannot mutate the
/// view they see.
///
/// This is the ONLY supported construction path for live-runtime config
/// views; test fixtures may still use `ConfigView::from_map`, but
/// production planning (main.rs / runtime binding) must route through this
/// helper to stay contract-compliant.
#[must_use]
pub fn bind_module_config_view(
    module: &LoadedModule,
    resolved: &ResolvedConfig,
) -> Arc<ConfigView> {
    let mut declared: Vec<&str> = module
        .config_schema
        .entries
        .keys()
        .map(String::as_str)
        .collect();
    // Support-family selection is shared host-level config, not module tuning.
    if module
        .claims()
        .iter()
        .any(|claim| claim.starts_with("support-family:"))
    {
        for key in [SUPPORT_GENERATOR_CONFIG_KEY, SUPPORT_FAMILY_CONFIG_KEY] {
            if !declared.contains(&key) {
                declared.push(key);
            }
        }
    }
    Arc::new(project_declared_config_view(resolved, declared))
}

/// Project resolved values into an already-authorized module read set.
///
/// Shared by stage binding and native/WASM regional transports. Canonical
/// values replace stale legacy entries only for declared aliases; wildcard
/// declarations expand without granting any undeclared alias or canonical key.
#[must_use]
pub fn project_declared_config_view<'a>(
    resolved: &ResolvedConfig,
    declared_keys: impl IntoIterator<Item = &'a str>,
) -> ConfigView {
    let declared: Vec<&str> = declared_keys.into_iter().collect();
    // The resolved config is the single source of truth for every module
    // view: raw source keys that do not surface in `ResolvedConfig`
    // (declared fields, `to_config_map`'s per-field rendering, and the
    // `extensions` bucket) are invisible to modules by construction.
    let mut source = resolved.to_config_map();
    // Resolution stores canonical identities only. A module that declares a
    // legacy spelling still receives that declared read, without exposing it
    // to modules that did not declare it.
    for &declared_key in &declared {
        let canonical = slicer_config::canonical_config_key(declared_key);
        if canonical != declared_key {
            if let Some(value) = source.get(canonical).cloned() {
                source.insert(declared_key.to_owned(), value);
            }
        }
    }
    // Support `prefix:*` wildcard entries in the module's declared
    // config schema so per-object keys (e.g. `object_height:<uuid>`)
    // can be consumed by planners that only know a static schema.
    // A declared key of the form `<prefix>:*` expands to every source
    // key that begins with `<prefix>:`. Static declared keys continue
    // to require exact match (docs/03 §host-boundary enforcement;
    // docs/02 §pre-filtered config).
    let mut effective: Vec<String> = Vec::new();
    for &declared_key in &declared {
        if declared_key.ends_with(":*") {
            for src_key in source.keys() {
                if source_key_matches_declared(declared_key, src_key) {
                    effective.push(src_key.clone());
                }
            }
        } else {
            effective.push(declared_key.to_owned());
        }
    }
    ConfigView::from_declared(&source, effective.iter().map(String::as_str))
}

/// Returns true when `candidate` is satisfied by `declared_key`, treating a
/// trailing `:*` on `declared_key` as a `<prefix>:` wildcard; a static declared
/// key requires an exact match. Shared by [`project_declared_config_view`] (wildcard
/// expansion) and [`config_key_declared`] so the two stay in lockstep
/// (docs/03 §host-boundary enforcement).
fn source_key_matches_declared(declared_key: &str, candidate: &str) -> bool {
    if let Some(prefix) = declared_key.strip_suffix(":*") {
        candidate
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with(':'))
    } else {
        declared_key == candidate
    }
}

/// Structured failure parsing a user-facing JSON config source.
#[derive(Debug, Clone)]
pub enum ConfigSourceParseError {
    /// The input was not valid JSON.
    InvalidJson {
        /// Human-readable serde error.
        message: String,
    },
    /// The top-level JSON value was not an object.
    NotAnObject,
    /// A value under `key` could not be mapped to any `ConfigValue` variant.
    UnsupportedValue {
        /// Key carrying the unsupported value.
        key: String,
    },
}

impl std::fmt::Display for ConfigSourceParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidJson { message } => write!(f, "invalid JSON config: {message}"),
            Self::NotAnObject => {
                write!(
                    f,
                    "top-level JSON config must be an object of key→value pairs"
                )
            }
            Self::UnsupportedValue { key } => {
                write!(f, "config key '{key}' has an unsupported JSON value (only bool, number, string, and homogeneous arrays are allowed)")
            }
        }
    }
}

impl std::error::Error for ConfigSourceParseError {}

/// Parse a user-facing JSON config source into a raw
/// `HashMap<ConfigKey, ConfigValue>` ready to be fed to
/// [`bind_module_config_view`].
///
/// JSON types map as: `bool → Bool`, integer number → `Int`, non-integer
/// number → `Float` (subnormals normalised to `0.0`, matching the WIT
/// boundary), string → `String`, and array → `List` (recursed element-wise).
/// `null` and nested object values are rejected with `UnsupportedValue`,
/// because `ConfigValue` has no `null`/record representation and silent
/// coercion would contradict docs/03 §host-boundary enforcement.
pub fn parse_cli_config_source(
    json: &str,
) -> Result<HashMap<ConfigKey, ConfigValue>, ConfigSourceParseError> {
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|e| ConfigSourceParseError::InvalidJson {
            message: e.to_string(),
        })?;
    let object = match value {
        serde_json::Value::Object(m) => m,
        _ => return Err(ConfigSourceParseError::NotAnObject),
    };
    let mut out = HashMap::with_capacity(object.len());
    for (key, raw) in object {
        let value = json_to_config_value(&raw)
            .ok_or_else(|| ConfigSourceParseError::UnsupportedValue { key: key.clone() })?;
        out.insert(key, value);
    }
    Ok(out)
}

/// Returns true when `key` is satisfied by some entry in `declared`,
/// either as an exact match or via a `prefix:*` wildcard pattern that
/// [`bind_module_config_view`] also accepts. See that helper for the
/// full rationale (docs/03 §host-boundary enforcement).
fn config_key_declared(
    declared: &std::collections::BTreeMap<String, crate::manifest::ConfigFieldEntry>,
    key: &str,
) -> bool {
    declared
        .keys()
        .any(|declared_key| source_key_matches_declared(declared_key, key))
}

/// Config key selecting which perimeter-generator module wins the
/// `perimeter-generator` claim when more than one module declares it.
/// Mirrors OrcaSlicer's `wall_generator` setting (`"classic"` | `"arachne"`).
///
/// Read directly from the raw CLI/JSON config source at module-load time —
/// like `use_relative_e_distances` / `thumbnail_path`
/// (`docs/config/host-keys.toml` `[host_runtime]`) — rather than through
/// `ResolvedConfig`, because this selection has to happen before
/// `ResolvedConfig` is built (module loading / claim dedup runs first; see
/// `crates/slicer-runtime/src/run.rs`).
pub const WALL_GENERATOR_CONFIG_KEY: &str = "wall_generator";

/// Config key selecting whether the slice is a "spiral vase" print.
/// Canonical OrcaSlicer spelling (`PrintConfig.cpp`); the legacy
/// `spiral_vase` spelling resolves through `CONFIG_KEY_ALIASES` to this key.
/// When `true`, the classic perimeter generator
/// (`com.core.classic-perimeters`) is forced for the `perimeter-generator`
/// claim regardless of `wall_generator`, because Arachne's variable-width
/// walls are incompatible with spiral-vase mode (OrcaSlicer gates Arachne
/// dispatch on `!spiral_mode` in `LayerRegion.cpp`).
///
/// Read directly from the raw CLI/JSON config source at module-load time, like
/// [`WALL_GENERATOR_CONFIG_KEY`], because this selection has to happen before
/// `ResolvedConfig` is built (module loading / claim dedup runs first; see
/// `crates/slicer-runtime/src/run.rs`).
pub const SPIRAL_MODE_CONFIG_KEY: &str = "spiral_mode";

/// Default `wall_generator` value used when the config key is absent.
/// Keeps every existing golden/regression test slicing with
/// `classic-perimeters` unchanged (packet 112 Step 10).
pub use slicer_ir::resolved_config::DEFAULT_WALL_GENERATOR;

/// Config key selecting which fuzzy-skin noise generator module wins the
/// `claim:fuzzy-skin-generator` claim when more than one module declares it.
/// Mirrors OrcaSlicer's `fuzzy_skin_noise_type` setting (`classic` |
/// `perlin` | `billow` | `ridgedmulti` | `voronoi` | `ripple`).
///
/// Read from the typed selector channel (`slicer_config`'s
/// `IngestionOutcome.selector_values`, populated from the
/// `HOST_RUNTIME_KEYS` row with `selector = true`) at module-load dedup time,
/// before `ResolvedConfig` is built. Absent keeps `classic`
/// (`com.core.fuzzy-skin`); an unrecognised value is rejected loudly naming
/// the key, the value, and the six legal values (DIV-1; deliberately unlike
/// `wall_generator`'s silent classic fallback).
pub const FUZZY_SKIN_NOISE_TYPE_CONFIG_KEY: &str = "fuzzy_skin_noise_type";

/// Default `fuzzy_skin_noise_type` value used when the config key is absent.
pub use slicer_ir::resolved_config::DEFAULT_FUZZY_SKIN_NOISE_TYPE;

const PERIMETER_GENERATOR_CLAIM: &str = "perimeter-generator";
const CLASSIC_PERIMETERS_MODULE_ID: &str = "com.core.classic-perimeters";
const ARACHNE_PERIMETERS_MODULE_ID: &str = "com.core.arachne-perimeters";
const FUZZY_SKIN_GENERATOR_CLAIM: &str = "claim:fuzzy-skin-generator";
const FUZZY_SKIN_CLASSIC_MODULE_ID: &str = "com.core.fuzzy-skin";
const FUZZY_SKIN_PERLIN_MODULE_ID: &str = "com.core.perlin-fuzzy-skin";
const FUZZY_SKIN_BILLOW_MODULE_ID: &str = "com.core.billow-fuzzy-skin";
const FUZZY_SKIN_RIDGED_MULTI_MODULE_ID: &str = "com.core.ridged-multi-fuzzy-skin";
const FUZZY_SKIN_VORONOI_MODULE_ID: &str = "com.core.voronoi-fuzzy-skin";
const FUZZY_SKIN_RIPPLE_MODULE_ID: &str = "com.core.ripple-fuzzy-skin";

/// Config key selecting which support module wins the `support-generator`
/// claim when more than one module declares it. Mirrors OrcaSlicer's
/// `support_type` setting (`"normal(auto)"` | `"tree(auto)"` | manual
/// variants; legacy `"normal"`/`"tree"`/`"hybrid(auto)"` spellings can still
/// appear in old 3MF sidecars).
///
/// Read directly from the raw CLI/JSON config source at module-load time —
/// the same channel OrcaSlicer's raw `enable_support` reaches pnp through
/// (the GUI merges its translated config over the raw Orca config in the 3MF
/// sidecar; the raw `support_type` string rides along) — rather than through
/// `ResolvedConfig`, because this selection has to happen before
/// `ResolvedConfig` is built (module loading / claim dedup runs first; see
/// `crates/slicer-runtime/src/run.rs`).
pub const SUPPORT_GENERATOR_CONFIG_KEY: &str = "support_type";
/// Config key carrying the canonical per-region support family.
pub const SUPPORT_FAMILY_CONFIG_KEY: &str = "support_family";

const SUPPORT_GENERATOR_CLAIM: &str = "support-generator";
const SUPPORT_PLANNER_CLAIM: &str = "support-planner";

/// Resolve a raw `support_type` config value (`config_source.get("support_type")`,
/// e.g. `Some("tree(auto)")` — OrcaSlicer's spelling) to the module id it
/// selects for the `support-generator` claim. Values starting with `tree`
/// (`tree(auto)` / `tree(manual)`) or `hybrid` (the legacy `hybrid(auto)`
/// spelling — OrcaSlicer itself migrates it to `tree(auto)` at config load,
/// and a raw 3MF sidecar may still carry it) select
/// `com.core.tree-support`. Absent (`None`) and every other value fall back
/// to `com.core.traditional-support` — which is also the alphabetical first
/// winner, so an absent key keeps historical behaviour byte-for-byte.
/// Resolve canonical support-family selection, including legacy aliases.
/// `support_type`, when present, intentionally overrides the canonical value.
pub fn select_support_family(
    support_family: Option<&str>,
    support_type: Option<&str>,
) -> &'static str {
    slicer_ir::canonical_support_family(support_type.or(support_family))
}

/// Returns whether a module may receive an active region under support-family
/// dispatch. Modules without a support-family claim remain region-agnostic.
pub fn module_claims_match_active_region(claims: &[String], region: &ActiveRegion) -> bool {
    let mut has_support_family_claim = false;
    // An explicit generic support holder supersedes the legacy family gate;
    // `module_matches_active_region` subsequently checks the actual module ID.
    let generic_family_override = claims.iter().any(|claim| {
        (matches!(claim.as_str(), "support-generator" | "support-planner")
            || claim.starts_with("support-family:"))
            && region
                .resolved_config
                .claim_holder_override(claim)
                .is_some()
    });
    for claim in claims {
        let Some(family) = claim.strip_prefix("support-family:") else {
            continue;
        };
        has_support_family_claim = true;
        let support_family = region
            .resolved_config
            .extensions
            .get(SUPPORT_FAMILY_CONFIG_KEY)
            .and_then(|value| match value {
                ConfigValue::String(value) => Some(value.as_str()),
                _ => None,
            });
        // `support_type` remains a compatibility alias. `normal(auto)` is the
        // default enum value, so only an explicit legacy extension or a
        // non-default enum value overrides the canonical family (see
        // `SupportType::family_claim`).
        let support_type = region
            .resolved_config
            .extensions
            .get(SUPPORT_GENERATOR_CONFIG_KEY)
            .and_then(|value| match value {
                ConfigValue::String(value) => Some(value.as_str()),
                _ => None,
            })
            .or(region.resolved_config.support_type.family_claim());
        let selected = select_support_family(support_family, support_type);
        if family == selected || generic_family_override {
            return true;
        }
    }
    !has_support_family_claim
}

/// Full per-region module gate: `module_claims_match_active_region` plus the
/// ADR-0076 support fill-holder checks (packets orca-feature-gaps_61 and
/// orca-feature-gaps_16). Selection is per claim, not per module:
/// - a module declaring `claim:support-base-fill` receives the region only when
///   its `module_id` matches the region's effective
///   `support_base_fill_holder`;
/// - a module declaring `claim:support-interface-fill` receives the region only
///   when its `module_id` matches the region's effective
///   `support_interface_fill_holder`;
/// - a module declaring both must be named by both keys — it draws both;
/// - a module declaring neither is unaffected by either key.
///
/// An unselected holder therefore never receives sliced or free-air carrier
/// regions.
pub fn module_matches_active_region(
    module_id: &str,
    claims: &[String],
    region: &ActiveRegion,
) -> bool {
    if !module_claims_match_active_region(claims, region) {
        return false;
    }
    // Generic explicit holders are evaluated for every claim, not just the
    // legacy fill roles. `claim:authored-coloring` is a dynamic grant derived
    // from the winning fill holder, never an independently selectable role.
    for claim in claims {
        if claim == "claim:authored-coloring"
            || crate::validation::FILL_CLAIM_IDS.contains(&claim.as_str())
        {
            // Fill roles are filtered per claim by `resolve_held_claims`, so a
            // module that loses sparse-fill can still emit its top/bottom roles.
            continue;
        }
        if let Some(holder) = region.resolved_config.claim_holder_override(claim) {
            if !crate::validation::module_id_matches_holder(module_id, holder) {
                return false;
            }
        }
    }
    if claims
        .iter()
        .any(|claim| claim == "claim:support-base-fill")
    {
        let holder = region
            .resolved_config
            .claim_holder_override("claim:support-base-fill")
            .unwrap_or_else(|| region.resolved_config.support_base_fill_holder());
        if !crate::validation::module_id_matches_holder(module_id, holder) {
            return false;
        }
    }
    if claims
        .iter()
        .any(|claim| claim == "claim:support-interface-fill")
    {
        let holder = region
            .resolved_config
            .claim_holder_override("claim:support-interface-fill")
            .unwrap_or_else(|| region.resolved_config.support_interface_fill_holder());
        if !crate::validation::module_id_matches_holder(module_id, holder) {
            return false;
        }
    }
    true
}

/// Structured diagnostic for an incomplete support planner/renderer pair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupportFamilyPairingError {
    /// Family IDs that have a planner but no renderer.
    pub missing_renderers: Vec<String>,
    /// Family IDs that have a renderer but no planner.
    pub missing_planners: Vec<String>,
}

impl std::fmt::Display for SupportFamilyPairingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "support family pairing invalid: missing renderers {:?}, missing planners {:?}",
            self.missing_renderers, self.missing_planners
        )
    }
}

impl std::error::Error for SupportFamilyPairingError {}

/// Validate support family pairs, returning warnings for incomplete families.
///
/// Incomplete families are intentionally non-fatal: their regions simply have
/// no complete planner/renderer route and therefore produce no support plan.
pub fn validate_support_family_pairing(
    modules: &[LoadedModule],
) -> Result<Vec<SupportFamilyPairingError>, SupportFamilyPairingError> {
    use std::collections::BTreeSet;
    let mut planners = BTreeSet::new();
    let mut renderers = BTreeSet::new();
    for module in modules {
        for claim in module.claims() {
            if let Some(family) = claim.strip_prefix("support-family:") {
                if module.claims().iter().any(|c| c == "support-planner") {
                    planners.insert(family.to_string());
                }
                if module.claims().iter().any(|c| c == SUPPORT_GENERATOR_CLAIM) {
                    renderers.insert(family.to_string());
                }
            }
        }
    }
    let missing_renderers = planners.difference(&renderers).cloned().collect();
    let missing_planners = renderers.difference(&planners).cloned().collect();
    let error = SupportFamilyPairingError {
        missing_renderers,
        missing_planners,
    };
    if error.missing_renderers.is_empty() && error.missing_planners.is_empty() {
        Ok(Vec::new())
    } else {
        Ok(vec![error])
    }
}

/// Policy applied when a selector carries a value outside its option table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnknownSelectorPolicy {
    /// Keep the historical `wall_generator` behaviour: fall back to the
    /// rule's declared default module.
    FallbackToDefault,
    /// Reject loudly with [`ClaimSelectionError::UnknownSelectorValue`].
    Reject,
}

/// One `value -> module id` option of a selection-key-resolved claim.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClaimSelectorOption {
    /// Legal selector spelling (`wall_generator` value or noise-type enum).
    pub value: &'static str,
    /// Full manifest module id selected by that spelling.
    pub module_id: &'static str,
}

/// Registry entry resolving one claim from a typed selector config key at
/// module-load dedup time.
#[derive(Debug, Clone, Copy)]
pub struct ClaimSelectorRule {
    /// Claim ID resolved by this rule (e.g. `perimeter-generator`).
    pub claim_id: &'static str,
    /// Typed selector config key (e.g. `wall_generator`).
    pub config_key: &'static str,
    /// Value used when the key is absent.
    pub default_value: &'static str,
    /// Legal value-to-module table.
    pub options: &'static [ClaimSelectorOption],
    /// Unknown-value behaviour.
    pub unknown_policy: UnknownSelectorPolicy,
}

const PERIMETER_GENERATOR_OPTIONS: &[ClaimSelectorOption] = &[
    ClaimSelectorOption {
        value: "classic",
        module_id: CLASSIC_PERIMETERS_MODULE_ID,
    },
    ClaimSelectorOption {
        value: "arachne",
        module_id: ARACHNE_PERIMETERS_MODULE_ID,
    },
];

const FUZZY_SKIN_GENERATOR_OPTIONS: &[ClaimSelectorOption] = &[
    ClaimSelectorOption {
        value: "classic",
        module_id: FUZZY_SKIN_CLASSIC_MODULE_ID,
    },
    ClaimSelectorOption {
        value: "perlin",
        module_id: FUZZY_SKIN_PERLIN_MODULE_ID,
    },
    ClaimSelectorOption {
        value: "billow",
        module_id: FUZZY_SKIN_BILLOW_MODULE_ID,
    },
    ClaimSelectorOption {
        value: "ridgedmulti",
        module_id: FUZZY_SKIN_RIDGED_MULTI_MODULE_ID,
    },
    ClaimSelectorOption {
        value: "voronoi",
        module_id: FUZZY_SKIN_VORONOI_MODULE_ID,
    },
    ClaimSelectorOption {
        value: "ripple",
        module_id: FUZZY_SKIN_RIPPLE_MODULE_ID,
    },
];

/// Selection-key claim rules registered for load-time dedup resolution.
///
/// The `perimeter-generator` / `wall_generator` entry preserves its historical
/// fallback-to-classic unknown-value behaviour; the new
/// `claim:fuzzy-skin-generator` / `fuzzy_skin_noise_type` entry rejects unknown
/// values (DIV-1).
pub const CLAIM_SELECTOR_RULES: &[ClaimSelectorRule] = &[
    ClaimSelectorRule {
        claim_id: PERIMETER_GENERATOR_CLAIM,
        config_key: WALL_GENERATOR_CONFIG_KEY,
        default_value: DEFAULT_WALL_GENERATOR,
        options: PERIMETER_GENERATOR_OPTIONS,
        unknown_policy: UnknownSelectorPolicy::FallbackToDefault,
    },
    ClaimSelectorRule {
        claim_id: FUZZY_SKIN_GENERATOR_CLAIM,
        config_key: FUZZY_SKIN_NOISE_TYPE_CONFIG_KEY,
        default_value: DEFAULT_FUZZY_SKIN_NOISE_TYPE,
        options: FUZZY_SKIN_GENERATOR_OPTIONS,
        unknown_policy: UnknownSelectorPolicy::Reject,
    },
];

/// Error returned when selector-driven claim resolution fails loudly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClaimSelectionError {
    /// A selector carried a value outside its legal domain under a `Reject`
    /// rule. Names the key, the offending value, and every legal value.
    UnknownSelectorValue {
        /// Config key that was resolved.
        key: &'static str,
        /// Offending authored value.
        value: String,
        /// Legal values from the rule's option table, in declaration order.
        legal_values: Vec<&'static str>,
    },
    /// An explicitly authored selector named a module that is not among the
    /// loaded candidates for the claim.
    SelectedModuleUnavailable {
        /// Config key that was resolved.
        key: &'static str,
        /// Authored selector value.
        value: String,
        /// Module id the selector maps to.
        module_id: &'static str,
    },
}

impl std::fmt::Display for ClaimSelectionError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownSelectorValue {
                key,
                value,
                legal_values,
            } => write!(
                formatter,
                "invalid value '{value}' for config key '{key}'; expected one of: {}",
                legal_values.join(", ")
            ),
            Self::SelectedModuleUnavailable {
                key,
                value,
                module_id,
            } => write!(
                formatter,
                "config key '{key}' value '{value}' selects module '{module_id}', which is not among the loaded candidates for its claim"
            ),
        }
    }
}

impl std::error::Error for ClaimSelectionError {}

/// Look up the selection rule registered for `claim`, if any.
pub fn claim_selector_rule_for_claim(claim: &str) -> Option<&'static ClaimSelectorRule> {
    CLAIM_SELECTOR_RULES
        .iter()
        .find(|rule| rule.claim_id == claim)
}

fn selector_value_text(raw: Option<&ConfigValue>) -> Option<String> {
    match raw {
        Some(ConfigValue::String(value)) => Some(value.clone()),
        Some(ConfigValue::Bool(value)) => Some(value.to_string()),
        Some(ConfigValue::Int(value)) => Some(value.to_string()),
        Some(ConfigValue::Float(value)) => Some(value.to_string()),
        Some(ConfigValue::Percent(value)) => Some(format!("{value}%")),
        Some(ConfigValue::FloatOrPercent { value, is_percent }) => {
            if *is_percent {
                Some(format!("{value}%"))
            } else {
                Some(value.to_string())
            }
        }
        Some(ConfigValue::List(_)) | None => None,
    }
}

/// Resolve one selector rule's option table to a module id.
///
/// `None` selects the rule's `default_value`. An unrecognised value either
/// falls back to the default (`UnknownSelectorPolicy::FallbackToDefault`,
/// preserving `wall_generator`'s historical behaviour) or returns
/// [`ClaimSelectionError::UnknownSelectorValue`] naming the key, value, and
/// legal values (`Reject`, used by `fuzzy_skin_noise_type`).
pub fn resolve_claim_selector_value(
    rule: &ClaimSelectorRule,
    raw: Option<&ConfigValue>,
) -> Result<&'static str, ClaimSelectionError> {
    let requested = selector_value_text(raw);
    let requested = requested.as_deref();
    let default_module = rule
        .options
        .iter()
        .find(|option| option.value == rule.default_value)
        .map(|option| option.module_id)
        .unwrap_or(rule.options[0].module_id);
    match requested {
        None => Ok(default_module),
        Some(value) => {
            if let Some(option) = rule.options.iter().find(|option| option.value == value) {
                return Ok(option.module_id);
            }
            match rule.unknown_policy {
                UnknownSelectorPolicy::FallbackToDefault => Ok(default_module),
                UnknownSelectorPolicy::Reject => Err(ClaimSelectionError::UnknownSelectorValue {
                    key: rule.config_key,
                    value: value.to_owned(),
                    legal_values: rule.options.iter().map(|option| option.value).collect(),
                }),
            }
        }
    }
}

/// Enforce claim uniqueness across modules in the same stage.
///
/// For each `(stage, claim)` pair, resolves exactly one winning `module_id`
/// and drops the rest. Emits one `LoadDiagnostic` per dropped module so
/// operators can see which module "won" each claim. Modules with no
/// `claims.holds` entries are kept unchanged.
///
/// The winner is normally the alphabetically-first candidate. Two claims are
/// documented exceptions. The `perimeter-generator` claim (packet 112 Step
/// 10): when both `com.core.classic-perimeters` and
/// `com.core.arachne-perimeters` are candidates, the winner is resolved by
/// `wall_generator` (see [`wall_generator_preferred_module_id`]) instead —
/// this closes a production defect where the production loader called this
/// dedup with no config input and silently selected `arachne-perimeters`
/// (alphabetically first) with no way for a user's config to express intent,
/// and `incompatible-with` never fired because dedup runs before
/// `validate_startup_dag`. The `support-generator` claim (and the
/// family-scoped half of `support-planner`) is the second exception, but in
/// the opposite direction: it is **not deduplicated at all**. Packet 221
/// moved support-family selection from load time to dispatch time, where
/// [`module_claims_match_active_region`] picks a renderer/planner pair per
/// region from that region's resolved `support_family` / `support_type`.
/// Every family candidate must therefore survive this pass; collapsing them
/// to one winner would make the losing family undispatchable for any region
/// that selects it.
///
/// Consequence: the `support_type` argument threaded through
/// [`dedup_same_claim_modules_with_wall_generator`] no longer influences this
/// function's result. It is retained (as `_support_type`) rather than removed
/// because it is part of a `pub` signature that the production live-loader
/// `slicer_wasm_host::load_live_modules_for_plan_with_config` calls, and
/// because the same raw value is what the region-mapping pass later resolves
/// into `ResolvedConfig`. **There is no support_type-preferred-module branch
/// here any more — do not add one back.** An earlier revision selected
/// `com.core.tree-support` over `com.core.traditional-support` here (without
/// it, `tree-support` lost by alphabetical accident, `traditional` sorting
/// before `tree`); that selection now lives entirely in
/// [`select_support_family`] / [`module_claims_match_active_region`].
///
/// Matches docs/04 §2 "Global claim conflicts" (exactly one holder
/// globally per claim) and docs/10 §Glossary ("Exactly one holder per
/// (layer, object, region, claim) at execution"). Per-region scoping
/// is deferred to the region-mapping pass; at live-load time we only
/// enforce the global/stage constraint.
/// Test-only wrapper around [`dedup_same_claim_modules`] so integration
/// tests can exercise the claim dedup path without building a full
/// `LoadModulesReport`. Behaviour is identical to the private helper with
/// `wall_generator` and `support_type` absent (`None`), i.e.
/// [`DEFAULT_WALL_GENERATOR`] (`"classic"`) applies if a
/// `perimeter-generator` collision is present. `support_type` is inert here
/// (see above); support claims are never deduplicated. See
/// [`dedup_same_claim_modules_with_wall_generator`] for the config-aware
/// entry point the production live-loader uses.
#[doc(hidden)]
pub fn dedup_same_claim_modules_for_test(
    modules: &mut Vec<LoadedModule>,
    diagnostics: &mut Vec<LoadDiagnostic>,
) -> Vec<LoadedModule> {
    dedup_same_claim_modules(modules, diagnostics, None, false, None)
}

/// Config-aware claim dedup: identical to [`dedup_same_claim_modules_for_test`]
/// except `wall_generator` (the **typed** selector value decoded by
/// `slicer_config`'s ingestion from the global scope — see
/// `IngestionOutcome.selector_values` — rendered as a string, or `None` if the
/// key is absent), `spiral_vase` (the typed global value, or `false` if
/// absent) and `support_type` (the typed global value, or `None` if absent)
/// are threaded through. Callers pass values already produced by typed
/// ingestion; no caller re-reads the raw config source. Only
/// `wall_generator` / `spiral_vase` affect the outcome, resolving the
/// `perimeter-generator` claim; when `spiral_vase` is `true`, the classic
/// perimeter generator is forced for that claim regardless of
/// `wall_generator` (Arachne is incompatible with spiral-vase mode).
/// `support_type` is accepted but **unreachable** as a selector: support
/// claims are not deduplicated post-packet-221 (see
/// [`dedup_same_claim_modules_for_test`]'s doc comment). This compatibility
/// wrapper leaves `fuzzy_skin_noise_type` unset, so the new
/// `claim:fuzzy-skin-generator` rule selects its `classic` default; the
/// production live-loader uses [`dedup_same_claim_modules_with_selectors`].
pub fn dedup_same_claim_modules_with_wall_generator(
    modules: &mut Vec<LoadedModule>,
    diagnostics: &mut Vec<LoadDiagnostic>,
    wall_generator: Option<&str>,
    spiral_vase: bool,
    support_type: Option<&str>,
) -> Vec<LoadedModule> {
    dedup_same_claim_modules(
        modules,
        diagnostics,
        wall_generator,
        spiral_vase,
        support_type,
    )
}

/// Claim deduplication seam for a registry-typed `wall_generator` selector.
///
/// `wall_generator` should come from [`slicer_config::IngestionOutcome::selector_values`].
/// `spiral_vase` and `support_type` remain ordinary typed global values rather
/// than claim selectors. `fuzzy_skin_noise_type` is unset on this
/// compatibility entry point (default `classic`); production callers use
/// [`dedup_same_claim_modules_with_selectors`].
pub fn dedup_same_claim_modules_with_typed_wall_generator(
    modules: &mut Vec<LoadedModule>,
    diagnostics: &mut Vec<LoadDiagnostic>,
    wall_generator: Option<&ConfigValue>,
    spiral_vase: bool,
    support_type: Option<&str>,
) -> Vec<LoadedModule> {
    dedup_same_claim_modules_typed(
        modules,
        diagnostics,
        wall_generator,
        spiral_vase,
        support_type,
    )
}

fn dedup_same_claim_modules(
    modules: &mut Vec<LoadedModule>,
    diagnostics: &mut Vec<LoadDiagnostic>,
    wall_generator: Option<&str>,
    spiral_vase: bool,
    // Intentionally unused, and intentionally still in the signature. Support
    // renderers/planners are selected per region at dispatch time
    // (`module_claims_match_active_region`), never here — see this module's
    // `dedup_same_claim_modules_for_test` doc comment. Reading `support_type`
    // in this function would re-introduce the pre-221 mutual exclusion and
    // make one support family undispatchable.
    _support_type: Option<&str>,
) -> Vec<LoadedModule> {
    let wall_generator = wall_generator.map(|value| ConfigValue::String(value.to_owned()));
    dedup_same_claim_modules_typed(
        modules,
        diagnostics,
        wall_generator.as_ref(),
        spiral_vase,
        _support_type,
    )
}

fn dedup_same_claim_modules_typed(
    modules: &mut Vec<LoadedModule>,
    diagnostics: &mut Vec<LoadDiagnostic>,
    wall_generator: Option<&ConfigValue>,
    spiral_vase: bool,
    support_type: Option<&str>,
) -> Vec<LoadedModule> {
    dedup_same_claim_modules_typed_with_lifecycle(
        modules,
        diagnostics,
        wall_generator,
        None,
        spiral_vase,
        support_type,
        &BTreeMap::new(),
        &std::collections::BTreeSet::new(),
    )
    .expect("legacy claim dedup without fuzzy_skin_noise_type is infallible")
}

/// Claim deduplication with generic explicit holders and per-region overrides.
///
/// Global explicit holders choose the winner before legacy selectors. Claims
/// with a non-global override retain every candidate for regional dispatch.
/// Leaves `fuzzy_skin_noise_type` unset on the compatibility signature;
/// production callers use [`dedup_same_claim_modules_with_selectors`].
#[allow(clippy::too_many_arguments)]
pub fn dedup_same_claim_modules_with_lifecycle(
    modules: &mut Vec<LoadedModule>,
    diagnostics: &mut Vec<LoadDiagnostic>,
    wall_generator: Option<&ConfigValue>,
    spiral_vase: bool,
    support_type: Option<&str>,
    explicit_claim_holders: &BTreeMap<String, String>,
    region_overridden_claims: &std::collections::BTreeSet<String>,
) -> Vec<LoadedModule> {
    dedup_same_claim_modules_typed_with_lifecycle(
        modules,
        diagnostics,
        wall_generator,
        None,
        spiral_vase,
        support_type,
        explicit_claim_holders,
        region_overridden_claims,
    )
    .expect("legacy claim dedup without fuzzy_skin_noise_type is infallible")
}

/// Claim deduplication with every registered selection-key claim resolved.
///
/// `wall_generator` and `fuzzy_skin_noise_type` come from
/// [`slicer_config::IngestionOutcome::selector_values`]. Unlike the
/// compatibility wrappers, this entry point surfaces
/// [`ClaimSelectionError`] when a `Reject`-policy selector carries an
/// unrecognised value (`fuzzy_skin_noise_type = "bogus"`); the production
/// live-loader uses it.
#[allow(clippy::too_many_arguments)]
pub fn dedup_same_claim_modules_with_selectors(
    modules: &mut Vec<LoadedModule>,
    diagnostics: &mut Vec<LoadDiagnostic>,
    wall_generator: Option<&ConfigValue>,
    fuzzy_skin_noise_type: Option<&ConfigValue>,
    spiral_vase: bool,
    support_type: Option<&str>,
    explicit_claim_holders: &BTreeMap<String, String>,
    region_overridden_claims: &std::collections::BTreeSet<String>,
) -> Result<Vec<LoadedModule>, ClaimSelectionError> {
    dedup_same_claim_modules_typed_with_lifecycle(
        modules,
        diagnostics,
        wall_generator,
        fuzzy_skin_noise_type,
        spiral_vase,
        support_type,
        explicit_claim_holders,
        region_overridden_claims,
    )
}

#[allow(clippy::too_many_arguments)]
fn dedup_same_claim_modules_typed_with_lifecycle(
    modules: &mut Vec<LoadedModule>,
    diagnostics: &mut Vec<LoadDiagnostic>,
    wall_generator: Option<&ConfigValue>,
    fuzzy_skin_noise_type: Option<&ConfigValue>,
    spiral_vase: bool,
    // Support selection remains ordinary resolved config and does not enter
    // the selector channel unless a generic holder explicitly names it.
    _support_type: Option<&str>,
    explicit_claim_holders: &BTreeMap<String, String>,
    region_overridden_claims: &std::collections::BTreeSet<String>,
) -> Result<Vec<LoadedModule>, ClaimSelectionError> {
    use std::collections::BTreeMap;

    let mut sorted: Vec<LoadedModule> = std::mem::take(modules);
    sorted.sort_by(|a, b| a.id.cmp(&b.id));

    // ── Pass 1: collect (stage, claim) -> candidate module ids ──────────
    // `sorted` is already alphabetical by id, so each `candidate_ids` Vec
    // built below is too. Fill-role claims (packet 37) are excluded here —
    // see the rationale on the skip below in pass 3.
    let mut candidates_for: BTreeMap<(StageId, String), Vec<ModuleId>> = BTreeMap::new();
    for module in &sorted {
        for claim in &module.claims {
            if crate::validation::FILL_CLAIM_IDS.contains(&claim.as_str())
                || crate::validation::SUPPORT_FILL_CLAIM_IDS.contains(&claim.as_str())
                || claim.starts_with("support-family:")
            {
                continue;
            }
            candidates_for
                .entry((module.stage.clone(), claim.clone()))
                .or_default()
                .push(module.id.clone());
        }
    }

    // ── Pass 2: resolve exactly one winner per contested (stage, claim) ──
    // Computed BEFORE the per-module pass below so `perimeter-generator`
    // can be resolved by `wall_generator` config rather than by iteration
    // order (packet 112 Step 10 — see this function's doc comment).
    let mut winner_for: BTreeMap<(StageId, String), ModuleId> = BTreeMap::new();
    // Family-scoped support planners coexist per family (mirroring how
    // `support-generator` is retained per region); only planners without a
    // `support-family:` claim fall back to global alphabetical resolution.
    let family_scoped: std::collections::HashSet<ModuleId> = sorted
        .iter()
        .filter(|module| {
            module
                .claims
                .iter()
                .any(|claim| claim.starts_with("support-family:"))
        })
        .map(|module| module.id.clone())
        .collect();
    for ((stage, claim), candidate_ids) in &candidates_for {
        if candidate_ids.len() < 2 {
            continue; // sole holder; nothing to resolve
        }
        if let Some(explicit_holder) = explicit_claim_holders.get(claim) {
            if let Some(winner) = candidate_ids
                .iter()
                .find(|id| crate::validation::module_id_matches_holder(id, explicit_holder))
            {
                winner_for.insert((stage.clone(), claim.clone()), winner.clone());
                continue;
            }
        }
        if let Some(rule) = claim_selector_rule_for_claim(claim) {
            let raw = match rule.config_key {
                WALL_GENERATOR_CONFIG_KEY => wall_generator,
                FUZZY_SKIN_NOISE_TYPE_CONFIG_KEY => fuzzy_skin_noise_type,
                _ => None,
            };
            // Spiral-vase mode is incompatible with Arachne's variable-width
            // walls, so force the classic generator regardless of
            // `wall_generator` (OrcaSlicer gates Arachne dispatch on
            // `!spiral_mode`). Only the perimeter-generator rule carries this
            // fallback.
            let preferred = if rule.config_key == WALL_GENERATOR_CONFIG_KEY && spiral_vase {
                CLASSIC_PERIMETERS_MODULE_ID
            } else {
                resolve_claim_selector_value(rule, raw)?
            };
            if candidate_ids.iter().any(|id| id == preferred) {
                winner_for.insert((stage.clone(), claim.clone()), preferred.to_string());
                continue;
            }
            // Preferred module isn't actually among the candidates (e.g. a
            // community module reusing this claim name) — fall through to
            // the alphabetical default below for fallback-policy rules, or
            // fail loudly for an explicitly authored reject-policy selection.
            if rule.unknown_policy == UnknownSelectorPolicy::Reject && raw.is_some() {
                return Err(ClaimSelectionError::SelectedModuleUnavailable {
                    key: rule.config_key,
                    value: selector_value_text(raw).unwrap_or_default(),
                    module_id: preferred,
                });
            }
        }
        if claim == SUPPORT_GENERATOR_CLAIM {
            // Support renderers are selected per region. Retaining every family
            // candidate here is required for atomic planner/renderer dispatch.
            continue;
        }
        if claim == SUPPORT_PLANNER_CLAIM {
            // Support planners are selected per family, exactly like renderers
            // are selected per region. Family-scoped planners coexist; only
            // non-family planners are deduplicated alphabetically (fallback).
            let global_candidates: Vec<&ModuleId> = candidate_ids
                .iter()
                .filter(|id| !family_scoped.contains(*id))
                .collect();
            if global_candidates.len() < 2 {
                continue;
            }
            winner_for.insert((stage.clone(), claim.clone()), global_candidates[0].clone());
            continue;
        }
        // Default: alphabetically-first candidate wins (docs/04 §2 "Global
        // claim conflicts").
        winner_for.insert((stage.clone(), claim.clone()), candidate_ids[0].clone());
    }

    // ── Pass 3: keep every module whose claims all match their winner ───
    let mut kept: Vec<LoadedModule> = Vec::with_capacity(sorted.len());
    for module in sorted {
        let mut losing_claim: Option<(String, ModuleId)> = None;
        for claim in &module.claims {
            // Fill-role claims (packet 37) are per-region-configurable via
            // `ResolvedConfig.{top,bottom,bridge,sparse}_fill_holder` and resolved
            // at dispatch time in `slicer-wasm-host/src/dispatch.rs`. They must
            // NOT be deduplicated at startup: multiple modules legitimately
            // declare the same fill claim and the per-region resolver picks the
            // active holder. Without this skip, gyroid wins `claim:sparse-fill`
            // alphabetically and rectilinear (which holds all four) is dropped
            // whole, defeating any user config that names rectilinear for
            // top/bottom/bridge — see docs/04 §"Validation Passes".
            if crate::validation::FILL_CLAIM_IDS.contains(&claim.as_str())
                || crate::validation::SUPPORT_FILL_CLAIM_IDS.contains(&claim.as_str())
                || region_overridden_claims.contains(claim)
                || claim == SUPPORT_GENERATOR_CLAIM
                || (claim == SUPPORT_PLANNER_CLAIM && family_scoped.contains(&module.id))
            {
                continue;
            }
            let key = (module.stage.clone(), claim.clone());
            if let Some(winner) = winner_for.get(&key) {
                if winner != &module.id {
                    losing_claim = Some((claim.clone(), winner.clone()));
                    break;
                }
            }
        }
        if let Some((claim, winner)) = losing_claim {
            diagnostics.push(LoadDiagnostic {
                level: DiagnosticLevel::Info,
                path: module.wasm_path.clone(),
                field: Some(String::from("claims.holds")),
                message: format!(
                    "module '{id}' in stage '{stage}' dropped: claim '{claim}' \
                     already held by '{winner}' (first-winner dedup; docs/04 §2)",
                    id = module.id,
                    stage = module.stage,
                    claim = claim,
                    winner = winner,
                ),
            });
            continue;
        }
        kept.push(module);
    }

    Ok(kept)
}

fn json_to_config_value(raw: &serde_json::Value) -> Option<ConfigValue> {
    match raw {
        serde_json::Value::Bool(b) => Some(ConfigValue::Bool(*b)),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Some(ConfigValue::Int(i))
            } else if let Some(f) = n.as_f64() {
                let f = if f.is_subnormal() { 0.0 } else { f };
                Some(ConfigValue::Float(f))
            } else {
                None
            }
        }
        serde_json::Value::String(s) => Some(ConfigValue::String(s.clone())),
        serde_json::Value::Array(items) => {
            let mut converted = Vec::with_capacity(items.len());
            for item in items {
                converted.push(json_to_config_value(item)?);
            }
            Some(ConfigValue::List(converted))
        }
        serde_json::Value::Null | serde_json::Value::Object(_) => None,
    }
}

/// Frozen runtime scheduling state shared read-only across worker threads.
#[derive(Debug, Clone)]
pub struct ExecutionPlan {
    /// Topologically sorted prepass stages excluding host-built-ins.
    pub prepass_stages: Vec<CompiledStage>,
    /// Topologically sorted per-layer stages excluding host-built-ins.
    pub per_layer_stages: Vec<CompiledStage>,
    /// Dedicated sequential finalization bucket.
    pub layer_finalization_stage: Option<CompiledStage>,
    /// Topologically sorted postpass stages excluding host-built-ins and finalization.
    pub postpass_stages: Vec<CompiledStage>,
    /// Frozen global layer schedule.
    pub global_layers: Arc<Vec<GlobalLayer>>,
    /// Frozen per-region execution plans.
    pub region_plans: Arc<HashMap<RegionKey, RegionPlan>>,
    /// Precomputed index for O(1) lookup of active regions per (layer, module).
    /// Key: (global_layer_index, module_id) → Value: slice of ActiveRegion.
    pub module_region_index: HashMap<(u32, ModuleId), Vec<ActiveRegion>>,
    /// Cross-manifest aggregate of `[[region_split]]` declarations.
    ///
    /// Community and core semantics enter via module declarations (packet 93,
    /// AC-1) — the aggregate is exactly the union of every loaded module's
    /// `[[region_split]]` entries, keyed by semantic with the first-seen
    /// priority/value-type and the declaring-module list. There is no implicit
    /// seeding: a semantic is in this map iff some loaded module declares it
    /// (ADR-0071). Chain expansion only materializes for objects that CARRY
    /// those semantics' paint values.
    pub aggregated_region_split: BTreeMap<String, AggregatedRegionSplitEntry>,
}

/// Scheduler metadata for one anchored invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnchoredInvocation {
    /// Global layer that owns this invocation's execution ordering.
    pub anchor_global_layer_index: u32,
    /// Capability-derived stage closure for the invocation.
    pub closure: CapabilityDerivedEventClosure,
    /// Provenance retained from the anchored entity.
    pub provenance: slicer_ir::AnchoredEntityProvenance,
    /// Whether this invocation may run concurrently with other layer work.
    pub layer_parallel_safe: bool,
}

impl AnchoredInvocation {
    /// Derive scheduling metadata from the entity's declared capabilities.
    pub fn from_entity(entity: &AnchoredEntity, layer_parallel_safe: bool) -> Self {
        Self {
            anchor_global_layer_index: entity.anchor_global_layer_index,
            closure: CapabilityDerivedEventClosure::derive(
                &entity.input_capabilities,
                &entity.output_capabilities,
            ),
            provenance: entity.provenance.clone(),
            layer_parallel_safe,
        }
    }
}

impl Default for ExecutionPlan {
    fn default() -> Self {
        Self {
            prepass_stages: Vec::new(),
            per_layer_stages: Vec::new(),
            layer_finalization_stage: None,
            postpass_stages: Vec::new(),
            global_layers: Arc::new(Vec::new()),
            region_plans: Arc::new(HashMap::new()),
            module_region_index: HashMap::new(),
            aggregated_region_split: BTreeMap::new(),
        }
    }
}

impl ExecutionPlan {
    /// Derive an anchored invocation without an event-kind or feature stage table.
    pub fn anchored_invocation(
        &self,
        entity: &AnchoredEntity,
        layer_parallel_safe: bool,
    ) -> AnchoredInvocation {
        AnchoredInvocation::from_entity(entity, layer_parallel_safe)
    }

    /// Build an ExecutionPlan with a precomputed module_region_index.
    #[cfg(test)]
    #[allow(dead_code)]
    pub(crate) fn build_with_index(
        prepass_stages: Vec<CompiledStage>,
        per_layer_stages: Vec<CompiledStage>,
        layer_finalization_stage: Option<CompiledStage>,
        postpass_stages: Vec<CompiledStage>,
        global_layers: Arc<Vec<GlobalLayer>>,
        region_plans: Arc<HashMap<RegionKey, RegionPlan>>,
    ) -> Self {
        // Build index for all Layer:: stages
        let mut module_region_index: HashMap<(u32, ModuleId), Vec<ActiveRegion>> = HashMap::new();
        for layer in global_layers.iter() {
            for stage in &per_layer_stages {
                for module in &stage.modules {
                    let key = (layer.index, module.module_id.clone());
                    let entry = module_region_index.entry(key).or_default();
                    entry.extend(
                        layer
                            .active_regions
                            .iter()
                            .filter(|region| {
                                module_claims_match_active_region(module.claims(), region)
                            })
                            .cloned(),
                    );
                }
            }
        }

        // exhaustive: test-only constructor must track every ExecutionPlan field
        ExecutionPlan {
            prepass_stages,
            per_layer_stages,
            layer_finalization_stage,
            postpass_stages,
            global_layers,
            region_plans,
            module_region_index,
            aggregated_region_split: BTreeMap::new(),
        }
    }
}

/// One compiled scheduler stage ready for direct runtime iteration.
#[derive(Debug, Clone)]
pub struct CompiledStage {
    /// Canonical scheduler stage identifier.
    pub stage_id: StageId,
    /// Topologically sorted module invocations for this stage.
    pub modules: Vec<CompiledModuleStatic>,
}

/// One loaded module bound to immutable runtime execution metadata.
///
/// Construction goes through [`CompiledModuleBuilder`]: pass the module id to
/// [`CompiledModuleBuilder::new`], then chain setters for the optional
/// fields and call [`CompiledModuleBuilder::build`]. Field reads from
/// outside the crate go through the `pub fn` accessor methods declared
/// below.
///
/// Wasmtime handles (`WasmInstancePool`, `WasmComponent`) are NOT stored here;
/// they live in `slicer-wasm-host::LiveModuleBinding` on the live path.
#[derive(Debug, Clone)]
pub struct CompiledModuleStatic {
    /// Reverse-domain module identifier.
    pub(crate) module_id: ModuleId,
    /// Frozen IR read access mask derived from the manifest.
    pub(crate) ir_read_mask: IrAccessMask,
    /// Frozen IR write access mask derived from the manifest.
    pub(crate) ir_write_mask: IrAccessMask,
    /// Frozen module-specific config view.
    pub(crate) config_view: Arc<ConfigView>,
    /// Frozen `[claims].holds` from the manifest. Used by the host's
    /// fill-role resolver (`validation::resolve_held_claims`) to compute the
    /// per-call effective held set for `Layer::Infill`.
    pub(crate) claims: Vec<String>,
    /// Module IDs this module explicitly depends on (manifest
    /// `requires_modules`). Carried through to runtime so
    /// `compute_serial_edges_from_compiled` can emit
    /// `EdgeReason::ExplicitRequires` rows alongside `IrWriteRead`.
    pub(crate) requires_modules: Vec<ModuleId>,
    /// Soft same-stage modules to run after (`compatibility.after`).
    pub(crate) after: Vec<ModuleId>,
    /// Soft same-stage modules to run before (`compatibility.before`).
    pub(crate) before: Vec<ModuleId>,
    /// Deterministic tie-break among modules with no edge between them.
    pub(crate) priority: u32,
    /// Pre-computed per-layer dispatch set. Empty for every module that did
    /// not opt into `paint_only = true` — including modules that declare
    /// `[[region_split]]` semantics (declaration activates the semantic in
    /// `aggregated_region_split`, but only paint-only dispatch gates
    /// invocation). Non-empty only when the module's manifest sets
    /// `paint_only = true`, in which case it is exactly the declared semantic
    /// names. Used by the per-layer host dispatch filter in
    /// `layer_executor.rs` (packet 92; ADR-0071).
    pub(crate) region_split_semantics: std::collections::HashSet<String>,
}

impl CompiledModuleStatic {
    /// Reverse-domain module identifier.
    pub fn module_id(&self) -> &ModuleId {
        &self.module_id
    }

    /// Frozen IR read access mask derived from the manifest.
    pub fn ir_read_mask(&self) -> &IrAccessMask {
        &self.ir_read_mask
    }

    /// Frozen IR write access mask derived from the manifest.
    pub fn ir_write_mask(&self) -> &IrAccessMask {
        &self.ir_write_mask
    }

    /// Frozen module-specific config view.
    pub fn config_view(&self) -> &Arc<ConfigView> {
        &self.config_view
    }

    /// Frozen `[claims].holds` from the manifest.
    pub fn claims(&self) -> &[String] {
        &self.claims
    }

    /// Module IDs this module explicitly depends on.
    pub fn requires_modules(&self) -> &[ModuleId] {
        &self.requires_modules
    }

    /// Soft same-stage modules this module runs after.
    pub fn after(&self) -> &[ModuleId] {
        &self.after
    }

    /// Soft same-stage modules this module runs before.
    pub fn before(&self) -> &[ModuleId] {
        &self.before
    }

    /// Deterministic tie-break among modules with no edge between them.
    pub fn priority(&self) -> u32 {
        self.priority
    }

    /// Pre-computed per-layer dispatch set. Empty for modules without
    /// `paint_only = true`; exactly the declared semantic names for
    /// paint-only modules.
    pub fn region_split_semantics(&self) -> &std::collections::HashSet<String> {
        &self.region_split_semantics
    }
}

/// Builder for [`CompiledModuleStatic`]. The module id is the only positional
/// argument to [`CompiledModuleBuilder::new`]; the remaining fields default to
/// empty/`None` and are set via chained `Self`-consuming setters.
///
/// Wasmtime handles (`WasmInstancePool`, `WasmComponent`) are NOT part of this
/// builder; they are carried separately in `slicer-wasm-host::LiveModuleBinding`.
#[must_use = "CompiledModuleBuilder must be finalized with .build()"]
#[derive(Debug, Clone)]
pub struct CompiledModuleBuilder {
    module_id: ModuleId,
    ir_read_mask: IrAccessMask,
    ir_write_mask: IrAccessMask,
    config_view: Arc<ConfigView>,
    claims: Vec<String>,
    requires_modules: Vec<ModuleId>,
    after: Vec<ModuleId>,
    before: Vec<ModuleId>,
    priority: u32,
    region_split_semantics: std::collections::HashSet<String>,
}

impl CompiledModuleBuilder {
    /// Start a new builder for the given module identifier.
    pub fn new(module_id: impl Into<ModuleId>) -> Self {
        Self {
            module_id: module_id.into(),
            ir_read_mask: IrAccessMask::default(),
            ir_write_mask: IrAccessMask::default(),
            config_view: Arc::new(ConfigView::default()),
            claims: Vec::new(),
            requires_modules: Vec::new(),
            after: Vec::new(),
            before: Vec::new(),
            priority: 0,
            region_split_semantics: std::collections::HashSet::new(),
        }
    }

    /// Set the frozen IR read access mask.
    pub fn ir_read_mask(mut self, mask: IrAccessMask) -> Self {
        self.ir_read_mask = mask;
        self
    }

    /// Set the frozen IR write access mask.
    pub fn ir_write_mask(mut self, mask: IrAccessMask) -> Self {
        self.ir_write_mask = mask;
        self
    }

    /// Set the frozen module-specific config view.
    pub fn config_view(mut self, view: Arc<ConfigView>) -> Self {
        self.config_view = view;
        self
    }

    /// Set the manifest-declared held claim ids.
    pub fn claims(mut self, claims: Vec<String>) -> Self {
        self.claims = claims;
        self
    }

    /// Set the manifest-declared required peer modules.
    pub fn requires_modules(mut self, requires_modules: Vec<ModuleId>) -> Self {
        self.requires_modules = requires_modules;
        self
    }

    /// Set the manifest-declared soft `after` ordering.
    pub fn after(mut self, after: Vec<ModuleId>) -> Self {
        self.after = after;
        self
    }

    /// Set the manifest-declared soft `before` ordering.
    pub fn before(mut self, before: Vec<ModuleId>) -> Self {
        self.before = before;
        self
    }

    /// Set the deterministic tie-break priority.
    pub fn priority(mut self, priority: u32) -> Self {
        self.priority = priority;
        self
    }

    /// Set the pre-computed per-layer dispatch set. Leave empty for a
    /// module that must run on every layer; only `paint_only = true`
    /// modules carry their declared semantic names here (ADR-0071).
    pub fn region_split_semantics(mut self, semantics: std::collections::HashSet<String>) -> Self {
        self.region_split_semantics = semantics;
        self
    }

    /// Finalize into a [`CompiledModuleStatic`].
    pub fn build(self) -> CompiledModuleStatic {
        CompiledModuleStatic {
            module_id: self.module_id,
            ir_read_mask: self.ir_read_mask,
            ir_write_mask: self.ir_write_mask,
            config_view: self.config_view,
            claims: self.claims,
            requires_modules: self.requires_modules,
            after: self.after,
            before: self.before,
            priority: self.priority,
            region_split_semantics: self.region_split_semantics,
        }
    }
}

/// Minimal immutable IR access-mask representation for runtime planning.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize)]
pub struct IrAccessMask {
    /// Declared manifest access paths.
    pub paths: Vec<String>,
}

/// One already-sorted stage bucket supplied by validation/topology.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SortedStageModules {
    /// Canonical scheduler stage identifier.
    pub stage_id: StageId,
    /// Topologically sorted module identifiers for the stage.
    pub module_ids: Vec<ModuleId>,
}

/// One loaded module plus its config binding.
///
/// Wasmtime handles (`WasmInstancePool`, `WasmComponent`) are NOT stored here;
/// they live in `slicer-wasm-host::LiveModuleBinding` on the live path.
#[derive(Debug, Clone)]
pub struct ExecutionModuleBinding {
    /// Loaded manifest/module metadata.
    pub module: LoadedModule,
    /// Frozen config view bound for runtime execution.
    pub config_view: Arc<ConfigView>,
}

/// Immutable planning input assembled after validation and module loading.
#[derive(Debug, Clone)]
pub struct ExecutionPlanRequest {
    /// Already topologically sorted scheduler stages.
    pub sorted_stages: Vec<SortedStageModules>,
    /// Loaded modules and their runtime bindings.
    pub module_bindings: Vec<ExecutionModuleBinding>,
    /// Frozen global layer schedule.
    pub global_layers: Arc<Vec<GlobalLayer>>,
    /// Frozen per-region execution plans.
    pub region_plans: Arc<HashMap<RegionKey, RegionPlan>>,
}

/// Maximum allowed `GlobalLayer.index` value. Plans with layers at or above
/// this index are rejected per docs/02_ir_schemas.md and docs/12_architecture_gate_metrics.md.
pub const MAX_LAYER_INDEX: u32 = 100_000;

/// Default cap on `RegionMapIR` entry count per docs/04_host_scheduler.md.
pub use slicer_ir::DEFAULT_REGION_MAP_CAP;

/// How many contributing objects a `RegionMapCapExceeded` diagnostic names.
///
/// docs/04 §RegionMapIR Memory Budget Contract requires the *top* contributing
/// `(object_id, region_count, layer_count)` tuples. The bound keeps the
/// diagnostic actionable on a map that may hold millions of entries, while the
/// ordering (region count, then layer count, then object id) keeps it
/// deterministic.
pub const REGION_MAP_TOP_CONTRIBUTORS: usize =
    slicer_ir::region_map_contributors::DEFAULT_TOP_CONTRIBUTOR_LIMIT;

/// One object's share of a `RegionMapIR` overflow.
///
/// Reported in `ExecutionPlanError::RegionMapCapExceeded` so an operator can see
/// which objects produced the entries, per docs/04 §RegionMapIR Memory Budget
/// Contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegionMapContributor {
    /// Object whose region entries contributed to the map.
    pub object_id: String,
    /// Number of `RegionPlan` entries keyed by this object.
    pub region_count: usize,
    /// Number of distinct global layer indices those entries span.
    pub layer_count: usize,
}

impl std::fmt::Display for RegionMapContributor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "({}, {}, {})",
            self.object_id, self.region_count, self.layer_count
        )
    }
}

/// Structured planning failure for immutable execution-plan assembly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecutionPlanError {
    /// A sorted stage referenced a module with no runtime binding.
    MissingModuleBinding {
        /// Stage that referenced the missing binding.
        stage_id: StageId,
        /// Missing module identifier.
        module_id: ModuleId,
    },
    /// A runtime binding declared a stage inconsistent with the sorted stage input.
    StageMismatch {
        /// Bound module identifier.
        module_id: ModuleId,
        /// Stage implied by the sorted input.
        expected_stage: StageId,
        /// Stage declared by the loaded module.
        actual_stage: StageId,
    },
    /// Multiple runtime bindings targeted the same module id.
    DuplicateModuleBinding {
        /// Duplicate module identifier.
        module_id: ModuleId,
    },
    /// A `GlobalLayer.index` exceeds the documented budget (>= 100_000).
    LayerIndexBudgetExceeded {
        /// The offending layer index.
        layer_index: u32,
        /// The configured budget cap.
        budget: u32,
    },
    /// The `RegionMapIR` entry count exceeds the configured cap.
    RegionMapCapExceeded {
        /// Computed entry count.
        entry_count: usize,
        /// Configured cap.
        cap: usize,
        /// Highest-contributing objects, ordered by region count, then layer
        /// count, then object id, and truncated to
        /// [`REGION_MAP_TOP_CONTRIBUTORS`]. Required by the docs/04 §RegionMapIR
        /// Memory Budget Contract.
        top_contributors: Vec<RegionMapContributor>,
    },
    /// A module binding's `ConfigView` exposes a key that is not in the
    /// module's declared `[config.schema]` — a contract violation per
    /// docs/03 §host-boundary enforcement and docs/02 §pre-filtered config.
    /// Callers MUST route every per-module `ConfigView` through
    /// [`bind_module_config_view`] to avoid this error.
    UndeclaredConfigKey {
        /// Module whose `ConfigView` leaked an undeclared key.
        module_id: ModuleId,
        /// The offending undeclared key.
        key: String,
    },
}

impl std::fmt::Display for ExecutionPlanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingModuleBinding {
                stage_id,
                module_id,
            } => {
                write!(
                    f,
                    "stage '{stage_id}' references unknown module '{module_id}'"
                )
            }
            Self::StageMismatch {
                module_id,
                expected_stage,
                actual_stage,
            } => {
                write!(f, "module '{module_id}' declared stage '{actual_stage}' but was placed in '{expected_stage}'")
            }
            Self::DuplicateModuleBinding { module_id } => {
                write!(f, "duplicate runtime binding for module '{module_id}'")
            }
            Self::LayerIndexBudgetExceeded {
                layer_index,
                budget,
            } => {
                write!(
                    f,
                    "layer index {layer_index} exceeds budget (must be < {budget}); \
                     reduce layer count or increase layer height"
                )
            }
            Self::RegionMapCapExceeded {
                entry_count,
                cap,
                top_contributors,
            } => {
                let top = top_contributors
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                write!(
                    f,
                    "region map has {entry_count} entries, exceeding cap of {cap}; \
                     top contributing (object_id, region_count, layer_count) tuples: [{top}]; \
                     reduce region granularity, raise cap, or split job"
                )
            }
            Self::UndeclaredConfigKey { module_id, key } => {
                write!(
                    f,
                    "module '{module_id}' config view exposes undeclared key '{key}'; \
                     bind per-module ConfigView via bind_module_config_view() \
                     (see docs/03 §host-boundary enforcement)"
                )
            }
        }
    }
}

impl std::error::Error for ExecutionPlanError {}

/// Groups `RegionMapIR` entries by object and returns the
/// [`REGION_MAP_TOP_CONTRIBUTORS`] highest contributors.
///
/// Ordering is region count descending, then layer count descending, then object
/// id ascending; the last key makes the diagnostic deterministic when counts
/// tie. `layer_count` counts distinct `global_layer_index` values, so an object
/// that is painted on many layers ranks above one that is not at equal entry
/// counts.
fn region_map_top_contributors(
    region_plans: &HashMap<RegionKey, RegionPlan>,
) -> Vec<RegionMapContributor> {
    let pairs = region_plans
        .keys()
        .map(|key| (key.object_id.clone(), key.global_layer_index));
    slicer_ir::region_map_contributors::top_contributors_by_object(
        pairs,
        REGION_MAP_TOP_CONTRIBUTORS,
    )
    .into_iter()
    .map(|contributor| RegionMapContributor {
        object_id: contributor.object_id,
        region_count: contributor.region_count,
        layer_count: contributor.layer_count,
    })
    .collect()
}

/// Builds the immutable runtime execution plan.
///
/// Validates documented resource-bound contracts before assembling the plan:
/// - Every `GlobalLayer.index` must be `< 100_000` (docs/02_ir_schemas.md).
/// - `RegionMapIR` entry count must not exceed `DEFAULT_REGION_MAP_CAP` (docs/04_host_scheduler.md).
pub fn build_execution_plan(
    request: &ExecutionPlanRequest,
    diagnostics: &mut Vec<LoadDiagnostic>,
) -> Result<ExecutionPlan, ExecutionPlanError> {
    // ── Layer budget check ──────────────────────────────────────────
    for layer in request.global_layers.iter() {
        if layer.index >= MAX_LAYER_INDEX {
            return Err(ExecutionPlanError::LayerIndexBudgetExceeded {
                layer_index: layer.index,
                budget: MAX_LAYER_INDEX,
            });
        }
    }

    // ── Region map cap check ────────────────────────────────────────
    let region_count = request.region_plans.len();
    if region_count > DEFAULT_REGION_MAP_CAP {
        return Err(ExecutionPlanError::RegionMapCapExceeded {
            entry_count: region_count,
            cap: DEFAULT_REGION_MAP_CAP,
            top_contributors: region_map_top_contributors(&request.region_plans),
        });
    }

    let mut bindings_by_module_id = HashMap::with_capacity(request.module_bindings.len());
    for binding in &request.module_bindings {
        let module_id = binding.module.id.clone();
        // ── Declared-read guard (docs/03 §host-boundary enforcement) ──
        // Every key visible through the bound ConfigView must appear in
        // the module's declared `[config.schema]`. This is the invariant
        // upheld by `bind_module_config_view`; enforce it at plan-build
        // time so any caller bypassing the helper still fails closed.
        for key in binding.config_view.keys() {
            let support_family_module = binding
                .module
                .claims()
                .iter()
                .any(|claim| claim.starts_with("support-family:"));
            if !config_key_declared(&binding.module.config_schema.entries, &key)
                && !(support_family_module
                    && (key == SUPPORT_GENERATOR_CONFIG_KEY || key == SUPPORT_FAMILY_CONFIG_KEY))
            {
                return Err(ExecutionPlanError::UndeclaredConfigKey { module_id, key });
            }
        }
        if bindings_by_module_id
            .insert(module_id.clone(), binding)
            .is_some()
        {
            return Err(ExecutionPlanError::DuplicateModuleBinding { module_id });
        }
    }

    let mut prepass_stages = Vec::new();
    let mut per_layer_stages = Vec::new();
    let mut layer_finalization_stage = None;
    let mut postpass_stages = Vec::new();

    // ── Cross-stage soft-ordering diagnostics (packet 60, D4) ───────────
    // `compatibility.after` / `.before` are intra-stage only (docs/04
    // §Fixed Stage Order): `build_intra_stage_dag` adds an edge only when both
    // module ids share a stage. A declaration naming a module loaded on a
    // *different* stage therefore changes nothing, and this pass records why,
    // at `Info` — the declaring author needs to see it, but it is never a
    // warning or an error. A declaration naming a module that is not loaded at
    // all stays silent (AC-8(b)).
    //
    // Declarers are visited in `module_id` order so the appended diagnostics do
    // not depend on `HashMap` iteration order.
    let mut soft_order_declarers: Vec<&ExecutionModuleBinding> =
        request.module_bindings.iter().collect();
    soft_order_declarers.sort_by(|a, b| a.module.id.cmp(&b.module.id));
    for binding in soft_order_declarers {
        for (field, targets) in [
            ("compatibility.after", &binding.module.after),
            ("compatibility.before", &binding.module.before),
        ] {
            for target_id in targets {
                let Some(target) = bindings_by_module_id.get(target_id) else {
                    continue;
                };
                if target.module.stage == binding.module.stage {
                    // Same stage: the DAG carries the edge, so there is no
                    // ignored declaration to report.
                    continue;
                }
                diagnostics.push(LoadDiagnostic {
                    level: DiagnosticLevel::Info,
                    path: binding.module.wasm_path.clone(),
                    field: Some(String::from(field)),
                    message: format!(
                        "module '{}' on stage '{}' ignores soft-ordering declaration '{}' \
                         targeting '{}' on different stage '{}' (soft ordering is intra-stage \
                         only)",
                        binding.module.id,
                        binding.module.stage,
                        field,
                        target.module.id,
                        target.module.stage,
                    ),
                });
            }
        }
    }

    for sorted_stage in &request.sorted_stages {
        let mut modules = Vec::with_capacity(sorted_stage.module_ids.len());

        for module_id in &sorted_stage.module_ids {
            let binding = bindings_by_module_id.get(module_id).ok_or_else(|| {
                ExecutionPlanError::MissingModuleBinding {
                    stage_id: sorted_stage.stage_id.clone(),
                    module_id: module_id.clone(),
                }
            })?;

            if binding.module.stage != sorted_stage.stage_id {
                return Err(ExecutionPlanError::StageMismatch {
                    module_id: binding.module.id.clone(),
                    expected_stage: sorted_stage.stage_id.clone(),
                    actual_stage: binding.module.stage.clone(),
                });
            }

            modules.push(CompiledModuleStatic {
                module_id: binding.module.id.clone(),
                ir_read_mask: IrAccessMask {
                    paths: binding.module.ir_reads.clone(),
                },
                ir_write_mask: IrAccessMask {
                    paths: binding.module.ir_writes.clone(),
                },
                config_view: Arc::clone(&binding.config_view),
                claims: binding.module.claims.clone(),
                requires_modules: binding.module.requires_modules.clone(),
                after: binding.module.after.clone(),
                before: binding.module.before.clone(),
                priority: binding.module.priority,
                // Dispatch transparency is derived from `paint_only`, not from
                // the mere presence of `[[region_split]]` declarations: a
                // module may declare a semantic (activating it in the
                // aggregate) while still running on every layer. Only a
                // `paint_only = true` manifest gates invocation by layer
                // (ADR-0071). `LoadedModule.region_split_semantics` already
                // encodes that split (empty unless paint_only), so the
                // propagation is a plain clone.
                region_split_semantics: binding.module.region_split_semantics.clone(),
            });
        }

        if modules.is_empty() {
            continue;
        }

        let compiled_stage = CompiledStage {
            stage_id: sorted_stage.stage_id.clone(),
            modules,
        };

        if sorted_stage.stage_id.starts_with("PrePass::") {
            prepass_stages.push(compiled_stage);
        } else if sorted_stage.stage_id.starts_with("Layer::") {
            per_layer_stages.push(compiled_stage);
        } else if sorted_stage.stage_id == "PostPass::LayerFinalization" {
            layer_finalization_stage = Some(compiled_stage);
        } else if sorted_stage.stage_id.starts_with("PostPass::") {
            postpass_stages.push(compiled_stage);
        }
    }

    // Always-on host built-in: Layer::PaintRegionAnnotation must appear in the
    // per-layer plan even when no WASM module claims it, so the host annotator
    // runs before downstream stages (Perimeters, Infill, etc.) need segment_annotations.
    let paint_stage_id = "Layer::PaintRegionAnnotation".to_string();
    if !per_layer_stages
        .iter()
        .any(|s| s.stage_id == paint_stage_id)
    {
        // Insert before the first stage in STAGE_ORDER that comes after
        // PaintRegionAnnotation (Perimeters, then any later Layer stage).
        let insert_at = per_layer_stages
            .iter()
            .position(|s| {
                s.stage_id == "Layer::Perimeters"
                    || s.stage_id == "Layer::PerimetersPostProcess"
                    || s.stage_id == "Layer::Infill"
                    || s.stage_id == "Layer::InfillPostProcess"
                    || s.stage_id == "Layer::Support"
                    || s.stage_id == "Layer::SupportPostProcess"
                    || s.stage_id == "Layer::PathOptimization"
            })
            .unwrap_or(per_layer_stages.len());
        per_layer_stages.insert(
            insert_at,
            CompiledStage {
                stage_id: paint_stage_id,
                modules: Vec::new(),
            },
        );
    }

    // ── Precompute module_region_index for O(1) resolve_active_regions ──
    let mut module_region_index: HashMap<(u32, ModuleId), Vec<ActiveRegion>> = HashMap::new();
    for layer in request.global_layers.iter() {
        for stage in &request.sorted_stages {
            if !stage.stage_id.starts_with("Layer::") {
                continue;
            }
            for module_id in &stage.module_ids {
                // Only index for modules that are actually bound
                if bindings_by_module_id.contains_key(module_id) {
                    let entry = module_region_index
                        .entry((layer.index, module_id.clone()))
                        .or_default();
                    let module = bindings_by_module_id
                        .get(module_id)
                        .expect("module binding checked above");
                    entry.extend(
                        layer
                            .active_regions
                            .iter()
                            .filter(|region| {
                                module_claims_match_active_region(module.module.claims(), region)
                            })
                            .cloned(),
                    );
                }
            }
        }
    }

    // ── Cross-manifest aggregate of [[region_split]] declarations ─────
    // Computed once at plan-build time so the host's `PrePass::RegionMapping`
    // builtin can deterministically reference module declarations without
    // re-walking the manifest set. AC-1 / packet 93. The aggregate is exactly
    // the declared union: no core semantics are seeded implicitly — a semantic
    // exists iff a loaded module declares it (ADR-0071).
    let modules_for_agg: Vec<LoadedModule> = request
        .module_bindings
        .iter()
        .map(|b| b.module.clone())
        .collect();
    let aggregated_region_split = aggregate_region_splits(&modules_for_agg, diagnostics);

    Ok(ExecutionPlan {
        prepass_stages,
        per_layer_stages,
        layer_finalization_stage,
        postpass_stages,
        global_layers: Arc::clone(&request.global_layers),
        region_plans: Arc::clone(&request.region_plans),
        module_region_index,
        aggregated_region_split,
    })
}

impl ExecutionPlan {
    /// O(1) lookup of active regions for a (layer, module) pair via precomputed index.
    pub fn resolve_active_regions(
        &self,
        layer: &GlobalLayer,
        module: &CompiledModuleStatic,
    ) -> &[ActiveRegion] {
        self.module_region_index
            .get(&(layer.index, module.module_id.clone()))
            .map(|v: &Vec<ActiveRegion>| v.as_slice())
            .unwrap_or(&[])
    }
}

#[cfg(test)]
mod dedup_tests {
    use std::path::PathBuf;

    use slicer_ir::SemVer;

    use super::dedup_same_claim_modules;
    use crate::manifest::{ConfigFieldEntry, LoadDiagnostic, LoadedModule, LoadedModuleBuilder};

    fn loaded(id: &str, stage: &str, holds: &[&str]) -> LoadedModule {
        LoadedModuleBuilder::new(
            id,
            SemVer {
                major: 0,
                minor: 1,
                patch: 0,
            },
            stage,
            PathBuf::from(format!("fixtures/{id}.wasm")),
        )
        .claims(holds.iter().map(|s| (*s).to_string()).collect())
        .min_host_version(SemVer {
            major: 0,
            minor: 1,
            patch: 0,
        })
        .min_ir_schema(SemVer {
            major: 1,
            minor: 0,
            patch: 0,
        })
        .max_ir_schema(SemVer {
            major: 2,
            minor: 0,
            patch: 0,
        })
        .layer_parallel_safe(true)
        .build()
    }

    #[test]
    fn same_claim_same_stage_defaults_to_classic_wall_generator_and_emits_diagnostic() {
        // Regression guard for the pre-2026-04 Benchy MVP failure mode:
        // classic-perimeters and arachne-perimeters both held
        // `perimeter-generator` in `Layer::Perimeters` and both committed
        // to the arena, producing a `LayerArenaError::SlotAlreadyOccupied`
        // masked as the generic string "arena commit failed".
        //
        // Packet 112 Step 10: with no `wall_generator` config supplied
        // (`None`), the winner must be `classic-perimeters` — the documented
        // [`DEFAULT_WALL_GENERATOR`] — NOT whichever module happens to sort
        // first alphabetically. Before this fix, `arachne-perimeters` won by
        // alphabetical accident with no way for a user's config to override
        // it, and this silently changed production behaviour the moment
        // `arachne-perimeters` became functional.
        let mut modules = vec![
            loaded(
                "com.core.classic-perimeters",
                "Layer::Perimeters",
                &["perimeter-generator"],
            ),
            loaded(
                "com.core.arachne-perimeters",
                "Layer::Perimeters",
                &["perimeter-generator"],
            ),
        ];
        let mut diagnostics: Vec<LoadDiagnostic> = Vec::new();
        let kept = dedup_same_claim_modules(&mut modules, &mut diagnostics, None, false, None);

        assert_eq!(kept.len(), 1, "exactly one holder survives per claim");
        assert_eq!(kept[0].id, "com.core.classic-perimeters");
        assert_eq!(diagnostics.len(), 1);
        assert!(diagnostics[0].message.contains("perimeter-generator"));
        assert!(diagnostics[0]
            .message
            .contains("com.core.classic-perimeters"));
        assert!(diagnostics[0]
            .message
            .contains("com.core.arachne-perimeters"));
    }

    #[test]
    fn wall_generator_config_selects_arachne_despite_default_classic() {
        // Packet 112 Step 10: an explicit `wall_generator = "arachne"` must
        // flip the winner even though classic is the documented default.
        let mut modules = vec![
            loaded(
                "com.core.classic-perimeters",
                "Layer::Perimeters",
                &["perimeter-generator"],
            ),
            loaded(
                "com.core.arachne-perimeters",
                "Layer::Perimeters",
                &["perimeter-generator"],
            ),
        ];
        let mut diagnostics: Vec<LoadDiagnostic> = Vec::new();
        let kept =
            dedup_same_claim_modules(&mut modules, &mut diagnostics, Some("arachne"), false, None);

        assert_eq!(kept.len(), 1, "exactly one holder survives per claim");
        assert_eq!(kept[0].id, "com.core.arachne-perimeters");
        assert_eq!(diagnostics.len(), 1);
        assert!(diagnostics[0]
            .message
            .contains("com.core.arachne-perimeters"));
    }

    #[test]
    fn wall_generator_unrecognized_value_falls_back_to_classic_default() {
        // An unrecognized `wall_generator` string (typo, unsupported value)
        // must not panic or drop both candidates — it falls back to the
        // documented default rather than silently keeping neither.
        let mut modules = vec![
            loaded(
                "com.core.classic-perimeters",
                "Layer::Perimeters",
                &["perimeter-generator"],
            ),
            loaded(
                "com.core.arachne-perimeters",
                "Layer::Perimeters",
                &["perimeter-generator"],
            ),
        ];
        let mut diagnostics: Vec<LoadDiagnostic> = Vec::new();
        let kept =
            dedup_same_claim_modules(&mut modules, &mut diagnostics, Some("bogus"), false, None);

        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].id, "com.core.classic-perimeters");
    }

    #[test]
    fn support_type_family_table_retains_both_holders_and_selects_family() {
        // Survivor of the six one-input `support_type_*` tests: support
        // renderers are selected per region by family claim, so dedup retains
        // BOTH family holders for every spelling, while `select_support_family`
        // maps each spelling (and the canonical `support_family`) onto the
        // canonical vocabulary. Rows: (support_family, support_type, expected).
        let rows: &[(Option<&str>, Option<&str>, &str)] = &[
            (None, None, "traditional"),
            (None, Some("tree(auto)"), "tree"),
            (None, Some("tree(manual)"), "tree"),
            (None, Some("hybrid(auto)"), "tree"),
            (None, Some("normal(auto)"), "traditional"),
            (None, Some("bogus"), "traditional"),
            (Some("tree"), None, "tree"),
            // `support_type` overrides the canonical value, per
            // `select_support_family`'s doc comment.
            (Some("tree"), Some("normal(auto)"), "traditional"),
        ];

        for &(support_family, support_type, expected_family) in rows {
            let row = (support_family, support_type, expected_family);
            let mut modules = vec![
                loaded(
                    "com.core.traditional-support",
                    "Layer::Support",
                    &["support-generator", "support-family:traditional"],
                ),
                loaded(
                    "com.core.tree-support",
                    "Layer::Support",
                    &["support-generator", "support-family:tree"],
                ),
            ];
            let mut diagnostics: Vec<LoadDiagnostic> = Vec::new();
            let kept =
                dedup_same_claim_modules(&mut modules, &mut diagnostics, None, false, support_type);

            let mut kept_ids: Vec<&str> = kept.iter().map(|module| module.id.as_str()).collect();
            kept_ids.sort_unstable();
            assert_eq!(
                kept_ids,
                vec!["com.core.traditional-support", "com.core.tree-support"],
                "both family holders must survive dedup for row {row:?}"
            );
            assert!(
                diagnostics.is_empty(),
                "no dedup diagnostics expected for row {row:?}, got {diagnostics:?}"
            );
            assert_eq!(
                super::select_support_family(support_family, support_type),
                expected_family,
                "family selection mismatch for row {row:?}"
            );
        }
    }

    #[test]
    fn support_type_preferred_module_not_among_candidates_keeps_alphabetical_default() {
        // A community module reusing the claim name is not in the preferred
        // set. Support renderers are selected per region by family claim, so
        // dedup retains BOTH candidates; the community module carries no
        // family claim and is therefore region-agnostic, while the core
        // traditional holder is selected for traditional regions.
        let mut modules = vec![
            loaded(
                "com.community.fancy-support",
                "Layer::Support",
                &["support-generator"],
            ),
            loaded(
                "com.core.traditional-support",
                "Layer::Support",
                &["support-generator", "support-family:traditional"],
            ),
        ];
        let mut diagnostics: Vec<LoadDiagnostic> = Vec::new();
        let kept = dedup_same_claim_modules(
            &mut modules,
            &mut diagnostics,
            None,
            false,
            Some("tree(auto)"),
        );

        assert_eq!(
            kept.len(),
            2,
            "both support-generator candidates survive per claim"
        );
        assert!(diagnostics.is_empty());
        assert_eq!(
            super::select_support_family(None, Some("tree(auto)")),
            "tree",
            "tree(auto) resolves the tree family"
        );
    }

    #[test]
    fn different_stages_same_claim_name_do_not_collide() {
        // Claims are scoped by stage: two modules can legitimately both
        // declare the same claim name across different stages.
        let mut modules = vec![
            loaded("mod.a", "Layer::Perimeters", &["x"]),
            loaded("mod.b", "Layer::Infill", &["x"]),
        ];
        let mut diagnostics = Vec::new();
        let kept = dedup_same_claim_modules(&mut modules, &mut diagnostics, None, false, None);
        assert_eq!(kept.len(), 2);
        assert!(diagnostics.is_empty());
    }

    #[test]
    fn modules_with_no_claims_are_always_kept() {
        let mut modules = vec![
            loaded("mod.a", "Layer::Perimeters", &[]),
            loaded("mod.b", "Layer::Perimeters", &[]),
        ];
        let mut diagnostics = Vec::new();
        let kept = dedup_same_claim_modules(&mut modules, &mut diagnostics, None, false, None);
        assert_eq!(kept.len(), 2);
        assert!(diagnostics.is_empty());
    }

    #[test]
    fn bind_config_view_expands_prefix_wildcard_entries() {
        // Regression guard for planner-specific per-object config keys.
        // `layer-planner-default.toml` declares `"object_height:*"`, and
        // the bound ConfigView must preserve every matching source key
        // that was explicitly provided to the host/runtime plan builder.
        // After packet 6a the binding reads the fully resolved config, so
        // the per-object keys must ride through `extensions` (they are not
        // declared `ResolvedConfig` fields) into `to_config_map`.
        use slicer_ir::{ConfigValue, ResolvedConfig};

        let mut module = loaded("planner", "PrePass::LayerPlanning", &[]);
        module.config_schema.entries.insert(
            "object_height:*".to_string(),
            ConfigFieldEntry {
                field_type: "float".to_string(),
                ..Default::default()
            },
        );
        module.config_schema.entries.insert(
            "layer_height".to_string(),
            ConfigFieldEntry {
                field_type: "float".to_string(),
                ..Default::default()
            },
        );

        let mut resolved = ResolvedConfig::default();
        resolved
            .extensions
            .insert("object_height:abc".into(), ConfigValue::Float(48.0));
        resolved
            .extensions
            .insert("object_height:xyz".into(), ConfigValue::Float(12.5));
        resolved
            .extensions
            .insert("layer_height".into(), ConfigValue::Float(0.2));
        resolved
            .extensions
            .insert("unrelated_key".into(), ConfigValue::Float(1.0));

        let view = super::bind_module_config_view(&module, &resolved);
        let mut keys: Vec<String> = view.keys().to_vec();
        keys.sort();
        assert_eq!(
            keys,
            vec![
                "layer_height".to_string(),
                "object_height:abc".to_string(),
                "object_height:xyz".to_string(),
            ],
            "declared `object_height:*` must expand to every matching source key",
        );
    }

    #[test]
    fn config_key_declared_accepts_exact_and_wildcard() {
        use std::collections::BTreeMap;
        let mut declared: BTreeMap<String, ConfigFieldEntry> = BTreeMap::new();
        declared.insert(
            "layer_height".into(),
            ConfigFieldEntry {
                field_type: "float".to_string(),
                ..Default::default()
            },
        );
        declared.insert(
            "object_height:*".into(),
            ConfigFieldEntry {
                field_type: "float".to_string(),
                ..Default::default()
            },
        );

        assert!(super::config_key_declared(&declared, "layer_height"));
        assert!(super::config_key_declared(&declared, "object_height:a"));
        assert!(super::config_key_declared(
            &declared,
            "object_height:long-uuid"
        ));
        assert!(!super::config_key_declared(&declared, "object_height"));
        assert!(!super::config_key_declared(&declared, "random_key"));
    }

    #[test]
    fn canonical_benchy_core_modules_keep_all_infill_holders_under_fill_claim_dedup() {
        // The legacy `infill-generator` claim was retired from
        // every infill manifest in favour of packet-37's four granular
        // fill-role claims (`claim:{top,bottom,bridge,sparse}-fill`). Those
        // are per-region-configurable and intentionally exempt from startup
        // dedup. The remaining non-fill claims (support-generator) keep the
        // first-winner-wins behaviour; `perimeter-generator` resolves by
        // `wall_generator` (packet 112 Step 10) — `None` here defaults to
        // classic.
        let mut modules = vec![
            loaded(
                "com.core.arachne-perimeters",
                "Layer::Perimeters",
                &["perimeter-generator"],
            ),
            loaded(
                "com.core.classic-perimeters",
                "Layer::Perimeters",
                &["perimeter-generator"],
            ),
            loaded(
                "com.core.gyroid-infill",
                "Layer::Infill",
                &["claim:sparse-fill"],
            ),
            loaded(
                "com.core.lightning-infill",
                "Layer::Infill",
                &["claim:sparse-fill"],
            ),
            loaded(
                "com.core.rectilinear-infill",
                "Layer::Infill",
                &[
                    "claim:top-fill",
                    "claim:bottom-fill",
                    "claim:bridge-fill",
                    "claim:sparse-fill",
                    "claim:internal-solid-fill",
                ],
            ),
            loaded(
                "com.core.traditional-support",
                "Layer::Support",
                &["support-generator", "support-family:traditional"],
            ),
            loaded(
                "com.core.tree-support",
                "Layer::Support",
                &["support-generator", "support-family:tree"],
            ),
        ];
        let mut diagnostics = Vec::new();
        let kept = dedup_same_claim_modules(&mut modules, &mut diagnostics, None, false, None);

        let ids: Vec<&str> = kept.iter().map(|m| m.id.as_str()).collect();
        // All three infill modules survive — per-region resolution picks the
        // active holder per (object, region). Perimeters collapse to one
        // holder per stage; support renderers are selected per region by
        // family claim, so BOTH family holders survive.
        assert_eq!(
            ids,
            [
                "com.core.classic-perimeters",
                "com.core.gyroid-infill",
                "com.core.lightning-infill",
                "com.core.rectilinear-infill",
                "com.core.traditional-support",
                "com.core.tree-support",
            ]
        );
        // One drop: arachne-perimeters (loses to classic, the default
        // wall_generator). tree-support is retained alongside
        // traditional-support. Fill-role drops are NOT emitted.
        assert_eq!(diagnostics.len(), 1);
        assert!(diagnostics.iter().all(|d| !d.message.contains("fill")));
    }
}

#[cfg(test)]
mod region_map_cap_tests {
    use std::collections::{BTreeMap, HashMap};

    use slicer_ir::{ConfigId, RegionKey, RegionPlan};

    use super::{region_map_top_contributors, RegionMapContributor, REGION_MAP_TOP_CONTRIBUTORS};

    fn region_plan() -> RegionPlan {
        RegionPlan {
            config: ConfigId::default(),
            stage_modules: HashMap::new(),
            paint_overrides: BTreeMap::new(),
        }
    }

    fn insert_object(
        map: &mut HashMap<RegionKey, RegionPlan>,
        object_id: &str,
        per_layer: &[(u32, usize)],
    ) {
        let mut region_id = 0u64;
        for &(layer, count) in per_layer {
            for _ in 0..count {
                map.insert(
                    RegionKey {
                        global_layer_index: layer,
                        object_id: object_id.to_string(),
                        region_id,
                        variant_chain: Vec::new(),
                    },
                    region_plan(),
                );
                region_id += 1;
            }
        }
    }

    #[test]
    fn top_contributors_order_deterministically_and_truncate() {
        // Six objects: one wins on region count, one ties on region count but
        // spans more layers, one ties on both and loses on object id, and three
        // single-entry objects exercise the object-id tie-break plus the
        // top-N truncation.
        let mut map = HashMap::new();
        insert_object(&mut map, "gamma", &[(0, 5)]);
        insert_object(&mut map, "beta", &[(0, 2), (1, 1)]);
        insert_object(&mut map, "alpha", &[(0, 3)]);
        insert_object(&mut map, "delta", &[(0, 1)]);
        insert_object(&mut map, "epsilon", &[(0, 1)]);
        insert_object(&mut map, "zeta", &[(0, 1)]);
        assert_eq!(map.len(), 5 + 3 + 3 + 1 + 1 + 1);

        let contributors = region_map_top_contributors(&map);
        assert_eq!(
            contributors,
            vec![
                RegionMapContributor {
                    object_id: "gamma".to_string(),
                    region_count: 5,
                    layer_count: 1,
                },
                RegionMapContributor {
                    object_id: "beta".to_string(),
                    region_count: 3,
                    layer_count: 2,
                },
                RegionMapContributor {
                    object_id: "alpha".to_string(),
                    region_count: 3,
                    layer_count: 1,
                },
                RegionMapContributor {
                    object_id: "delta".to_string(),
                    region_count: 1,
                    layer_count: 1,
                },
                RegionMapContributor {
                    object_id: "epsilon".to_string(),
                    region_count: 1,
                    layer_count: 1,
                },
            ],
            "contributors must order by region count, then layer count, then object id, \
             and truncate to {REGION_MAP_TOP_CONTRIBUTORS}"
        );
        assert_eq!(contributors.len(), REGION_MAP_TOP_CONTRIBUTORS);
        assert!(
            !contributors.iter().any(|c| c.object_id == "zeta"),
            "the sixth object must be truncated from the diagnostic"
        );
    }
}
