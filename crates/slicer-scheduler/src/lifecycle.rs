//! Generic module lifecycle and role-claim holder resolution.
//!
//! The persisted representation uses the reserved `pnp_disabled_modules` and
//! `pnp_claim_holders` config keys. Claim holders are string-list entries of
//! the form `claim_id=module_id`; scoped entries naturally become per-region
//! overrides during normal config resolution.

use std::collections::{BTreeMap, BTreeSet};

use slicer_config::{ConfigScope, ScopedConfig};
use slicer_ir::resolved_config::CLAIM_HOLDERS_CONFIG_KEY;
use slicer_ir::{ConfigValue, ResolvedConfig};

use crate::execution_plan::{select_support_family, STAGE_ORDER};
use crate::manifest::LoadedModule;
use crate::validation::module_id_matches_holder;

/// Structured module-lifecycle validation failure.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub enum ModuleLifecycleError {
    /// A `pnp_claim_holders` entry was not `claim_id=module_id`.
    InvalidClaimHolderEntry {
        /// Authored entry that could not be parsed.
        entry: String,
    },
    /// A requested disabled module ID is not present in the catalog.
    UnknownDisabledModule {
        /// Unknown module ID.
        module_id: String,
    },
    /// A request attempted to toggle a module that declares itself fixed.
    ModuleNotToggleable {
        /// Non-toggleable module ID.
        module_id: String,
    },
    /// An active explicit or legacy claim selects a disabled module.
    DisabledClaimHolder {
        /// Disabled module selected by the claim.
        disabled_module: String,
        /// Active claim identifier.
        claim: String,
        /// Configured holder spelling.
        configured_holder: String,
    },
    /// An enabled module requires a claim whose only producer is disabled.
    DisabledRequiredClaim {
        /// Disabled claim producer.
        disabled_module: String,
        /// Enabled module requiring the claim.
        dependent_module: String,
        /// Required claim identifier.
        claim: String,
    },
    /// An enabled module explicitly requires a disabled peer module.
    DisabledRequiredModule {
        /// Disabled required module.
        disabled_module: String,
        /// Enabled dependent module.
        dependent_module: String,
    },
    /// Disabling a producer would leave an enabled IR reader unsatisfied.
    DisabledIrProducer {
        /// Disabled IR producer.
        disabled_module: String,
        /// Enabled IR reader.
        dependent_module: String,
        /// IR path that loses its producer.
        ir_path: String,
    },
}

impl std::fmt::Display for ModuleLifecycleError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidClaimHolderEntry { entry } => write!(
                formatter,
                "invalid pnp_claim_holders entry '{entry}'; expected claim_id=module_id"
            ),
            Self::UnknownDisabledModule { module_id } => {
                write!(formatter, "disabled module '{module_id}' is not in the module catalog")
            }
            Self::ModuleNotToggleable { module_id } => write!(
                formatter,
                "module '{module_id}' is not toggleable (module.toggleable = false)"
            ),
            Self::DisabledClaimHolder {
                disabled_module,
                claim,
                configured_holder,
            } => write!(
                formatter,
                "disabled module '{disabled_module}' is the active holder of claim '{claim}' (configured holder '{configured_holder}')"
            ),
            Self::DisabledRequiredClaim {
                disabled_module,
                dependent_module,
                claim,
            } => write!(
                formatter,
                "disabled module '{disabled_module}' is the only remaining holder of claim '{claim}' required by '{dependent_module}'"
            ),
            Self::DisabledRequiredModule {
                disabled_module,
                dependent_module,
            } => write!(
                formatter,
                "disabled module '{disabled_module}' is required by dependent module '{dependent_module}'"
            ),
            Self::DisabledIrProducer {
                disabled_module,
                dependent_module,
                ir_path,
            } => write!(
                formatter,
                "disabled module '{disabled_module}' produces IR path '{ir_path}' required by dependent module '{dependent_module}'"
            ),
        }
    }
}

impl std::error::Error for ModuleLifecycleError {}

/// Non-fatal conflict between an explicit generic holder and a legacy selector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyClaimConflict {
    /// Claim whose explicit winner takes precedence.
    pub claim: String,
    /// Winning explicit module ID.
    pub explicit_holder: String,
    /// Legacy config key that requested a different holder.
    pub legacy_key: String,
    /// Holder requested by the legacy selector.
    pub legacy_holder: String,
    /// Scope containing the conflicting authored values.
    pub scope: String,
}

impl std::fmt::Display for LegacyClaimConflict {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "claim '{claim}' uses explicit holder '{explicit}' from pnp_claim_holders, overriding {key}='{legacy}' in {scope}",
            claim = self.claim,
            explicit = self.explicit_holder,
            key = self.legacy_key,
            legacy = self.legacy_holder,
            scope = self.scope,
        )
    }
}

/// Parse the reserved disabled-module config value into a deterministic set.
#[must_use]
pub fn parse_disabled_modules(value: Option<&ConfigValue>) -> BTreeSet<String> {
    string_entries(value)
        .into_iter()
        .filter(|entry| !entry.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Parse explicit `claim_id=module_id` entries.
///
/// A scalar JSON object string is also accepted for hand-authored profiles;
/// the canonical persisted form remains the config-compatible string list.
pub fn parse_claim_holders(
    value: Option<&ConfigValue>,
) -> Result<BTreeMap<String, String>, ModuleLifecycleError> {
    let mut holders = BTreeMap::new();
    if let Some(ConfigValue::String(text)) = value {
        let trimmed = text.trim();
        if trimmed.starts_with('{') {
            return serde_json::from_str(trimmed).map_err(|_| {
                ModuleLifecycleError::InvalidClaimHolderEntry {
                    entry: trimmed.to_owned(),
                }
            });
        }
    }
    for entry in string_entries(value) {
        if entry.is_empty() {
            continue;
        }
        if entry.starts_with('{') {
            let object: BTreeMap<String, String> = serde_json::from_str(entry).map_err(|_| {
                ModuleLifecycleError::InvalidClaimHolderEntry {
                    entry: entry.to_owned(),
                }
            })?;
            holders.extend(object);
            continue;
        }
        let Some((claim, holder)) = entry.split_once('=') else {
            return Err(ModuleLifecycleError::InvalidClaimHolderEntry {
                entry: entry.to_owned(),
            });
        };
        let claim = claim.trim();
        let holder = holder.trim();
        if claim.is_empty() || holder.is_empty() {
            return Err(ModuleLifecycleError::InvalidClaimHolderEntry {
                entry: entry.to_owned(),
            });
        }
        holders.insert(claim.to_owned(), holder.to_owned());
    }
    Ok(holders)
}

/// Return explicit holders carried by an already resolved config.
#[must_use]
pub fn resolved_claim_holders(config: &ResolvedConfig) -> BTreeMap<String, String> {
    config
        .claim_holder_overrides()
        .into_iter()
        .map(|(claim, holder)| (claim.to_owned(), holder.to_owned()))
        .collect()
}

/// Resolve the legacy `perimeter-generator` holder from a resolved config,
/// matching [`crate::execution_plan::dedup_same_claim_modules_with_wall_generator`]:
/// `spiral_mode = true` forces `classic-perimeters`, otherwise the
/// `wall_generator` extension key (authored via `HOST_RUNTIME_KEYS`) takes
/// precedence over the default `ResolvedConfig::wall_generator` field.
#[must_use]
pub fn legacy_perimeter_generator_holder(config: &ResolvedConfig) -> &'static str {
    if matches!(
        config.extensions.get("spiral_mode"),
        Some(ConfigValue::Bool(true))
    ) {
        return "com.core.classic-perimeters";
    }
    match config.extensions.get("wall_generator") {
        Some(ConfigValue::String(value)) if value == "arachne" => "com.core.arachne-perimeters",
        Some(ConfigValue::String(value)) if value == "classic" => "com.core.classic-perimeters",
        _ => match config.wall_generator {
            slicer_ir::WallGenerator::Arachne => "com.core.arachne-perimeters",
            slicer_ir::WallGenerator::Classic => "com.core.classic-perimeters",
        },
    }
}

/// Resolve legacy holder selectors without applying generic overrides.
#[must_use]
pub fn legacy_claim_holders(config: &ResolvedConfig) -> BTreeMap<String, String> {
    let mut holders = BTreeMap::from([
        ("claim:top-fill".to_owned(), config.top_fill_holder.clone()),
        (
            "claim:bottom-fill".to_owned(),
            config.bottom_fill_holder.clone(),
        ),
        (
            "claim:bridge-fill".to_owned(),
            config.bridge_fill_holder.clone(),
        ),
        (
            "claim:sparse-fill".to_owned(),
            config.sparse_fill_holder.clone(),
        ),
        (
            "claim:internal-solid-fill".to_owned(),
            config.internal_solid_fill_holder().to_owned(),
        ),
        (
            "perimeter-generator".to_owned(),
            legacy_perimeter_generator_holder(config).to_owned(),
        ),
    ]);
    if config.support_enabled {
        let support_family =
            config
                .extensions
                .get("support_family")
                .and_then(|value| match value {
                    ConfigValue::String(value) => Some(value.as_str()),
                    _ => None,
                });
        let support_type = config
            .extensions
            .get("support_type")
            .and_then(|value| match value {
                ConfigValue::String(value) => Some(value.as_str()),
                _ => None,
            })
            .or(config.support_type.family_claim());
        if select_support_family(support_family, support_type)
            == slicer_ir::SUPPORT_FAMILY_TRADITIONAL
        {
            holders.insert(
                "claim:support-base-fill".to_owned(),
                config.support_base_fill_holder().to_owned(),
            );
        }
    }
    holders
}

/// Resolve effective holders, with explicit generic entries winning over all
/// legacy selectors.
#[must_use]
pub fn effective_claim_holders(config: &ResolvedConfig) -> BTreeMap<String, String> {
    let mut holders = legacy_claim_holders(config);
    holders.extend(resolved_claim_holders(config));
    holders
}

/// Build the global resolved view needed during manifest-first loading.
#[must_use]
pub fn global_resolved_config(scoped: &ScopedConfig) -> ResolvedConfig {
    let mut config = ResolvedConfig::default();
    if let Some(delta) = scoped.global() {
        for (key, value) in &delta.values {
            if key == "wall_generator" {
                if let ConfigValue::String(value) = value {
                    config.wall_generator = if value == "arachne" {
                        slicer_ir::WallGenerator::Arachne
                    } else {
                        slicer_ir::WallGenerator::Classic
                    };
                }
            }
            if !config.apply_cli_key(key, value).unwrap_or(false) {
                config.extensions.insert(key.clone(), value.clone());
            }
        }
    }
    config
}

/// Return global effective claim holders from manifest-first ingestion.
pub fn global_effective_claim_holders(
    scoped: &ScopedConfig,
) -> Result<BTreeMap<String, String>, ModuleLifecycleError> {
    let explicit = parse_claim_holders(
        scoped
            .global()
            .and_then(|delta| delta.values.get(CLAIM_HOLDERS_CONFIG_KEY)),
    )?;
    let mut holders = legacy_claim_holders(&global_resolved_config(scoped));
    holders.extend(explicit);
    Ok(holders)
}

/// Collect claim IDs with non-global overrides. The live loader retains all
/// candidates for these claims so per-region dispatch can select the winner.
pub fn region_overridden_claim_ids(
    scoped: &ScopedConfig,
) -> Result<BTreeSet<String>, ModuleLifecycleError> {
    let mut claims = BTreeSet::new();
    for (scope, delta) in scoped.iter() {
        if *scope == ConfigScope::Global {
            continue;
        }
        claims.extend(parse_claim_holders(delta.values.get(CLAIM_HOLDERS_CONFIG_KEY))?.into_keys());
    }
    Ok(claims)
}

/// Seed the ordinary default winner for claims that have regional overrides.
///
/// Legacy fill/support roles already have a default dispatch gate. Other
/// contested claims need one global winner in the inherited generic map;
/// without this seed, retaining candidates for a regional override would make
/// every candidate run in regions that have no override of their own.
pub fn seed_default_claim_holders(
    scoped: &mut ScopedConfig,
    modules: &[LoadedModule],
    region_overridden_claims: &BTreeSet<String>,
) -> Result<(), ModuleLifecycleError> {
    let global = global_resolved_config(scoped);
    let legacy = legacy_claim_holders(&global);
    let mut explicit = parse_claim_holders(
        scoped
            .global()
            .and_then(|delta| delta.values.get(CLAIM_HOLDERS_CONFIG_KEY)),
    )?;
    let mut changed = false;

    for claim in region_overridden_claims {
        if explicit.contains_key(claim)
            || crate::validation::FILL_CLAIM_IDS.contains(&claim.as_str())
            || crate::validation::SUPPORT_FILL_CLAIM_IDS.contains(&claim.as_str())
            || matches!(claim.as_str(), "support-generator" | "support-planner")
            || claim.starts_with("support-family:")
            || claim == "claim:authored-coloring"
        {
            continue;
        }
        let mut candidates: Vec<_> = modules
            .iter()
            .filter(|module| module.claims().iter().any(|held| held == claim))
            .collect();
        candidates.sort_by(|left, right| left.id().cmp(right.id()));
        let default_holder = legacy
            .get(claim)
            .and_then(|holder| {
                candidates
                    .iter()
                    .find(|module| module_id_matches_holder(module.id(), holder))
                    .copied()
            })
            .or_else(|| candidates.first().copied());
        if let Some(module) = default_holder {
            changed |= explicit
                .insert(claim.clone(), module.id().to_owned())
                .is_none();
        }
    }

    if changed {
        let value = ConfigValue::List(
            explicit
                .into_iter()
                .map(|(claim, holder)| ConfigValue::String(format!("{claim}={holder}")))
                .collect(),
        );
        scoped
            .deltas
            .entry(ConfigScope::Global)
            .or_default()
            .values
            .insert(CLAIM_HOLDERS_CONFIG_KEY.to_owned(), value);
    }
    Ok(())
}

/// Compute the effective disabled set, including modules that declare
/// `enabled-by-default = false`.
#[must_use]
pub fn effective_disabled_modules(
    modules: &[LoadedModule],
    explicitly_disabled: &BTreeSet<String>,
) -> BTreeSet<String> {
    modules
        .iter()
        .filter(|module| !module.enabled_by_default() || explicitly_disabled.contains(module.id()))
        .map(|module| module.id().to_owned())
        .chain(
            explicitly_disabled
                .iter()
                .filter(|id| !modules.iter().any(|module| module.id() == id.as_str()))
                .cloned(),
        )
        .collect()
}

/// Validate disabled modules against active claims and downstream dependencies.
///
/// The input module list is the complete discovered catalog, before claim
/// dedup or disabled-module filtering. All errors are returned so a frontend
/// can present the complete structured validation report.
#[must_use]
pub fn validate_disabled_modules(
    modules: &[LoadedModule],
    explicitly_disabled: &BTreeSet<String>,
    active_claim_holders: &BTreeMap<String, String>,
) -> Vec<ModuleLifecycleError> {
    let disabled = effective_disabled_modules(modules, explicitly_disabled);
    let mut errors = Vec::new();

    for module_id in explicitly_disabled {
        let Some(module) = modules.iter().find(|module| module.id() == module_id) else {
            errors.push(ModuleLifecycleError::UnknownDisabledModule {
                module_id: module_id.clone(),
            });
            continue;
        };
        if !module.toggleable() {
            errors.push(ModuleLifecycleError::ModuleNotToggleable {
                module_id: module_id.clone(),
            });
        }
    }

    for (claim, configured_holder) in active_claim_holders {
        for module in modules.iter().filter(|module| {
            disabled.contains(module.id())
                && module_id_matches_holder(module.id(), configured_holder)
        }) {
            if module.claims().iter().any(|held| held == claim) {
                errors.push(ModuleLifecycleError::DisabledClaimHolder {
                    disabled_module: module.id().to_owned(),
                    claim: claim.clone(),
                    configured_holder: configured_holder.clone(),
                });
            }
        }
    }

    for dependent in modules
        .iter()
        .filter(|module| !disabled.contains(module.id()))
    {
        for required in dependent.requires_modules() {
            if disabled.contains(required) {
                errors.push(ModuleLifecycleError::DisabledRequiredModule {
                    disabled_module: required.clone(),
                    dependent_module: dependent.id().to_owned(),
                });
            }
        }
        for required_claim in dependent.requires_claims() {
            let providers: Vec<_> = modules
                .iter()
                .filter(|module| module.claims().iter().any(|claim| claim == required_claim))
                .collect();
            let has_disabled_provider = providers
                .iter()
                .any(|module| disabled.contains(module.id()));
            let has_enabled_provider = providers
                .iter()
                .any(|module| !disabled.contains(module.id()));
            if has_disabled_provider && !has_enabled_provider {
                for provider in providers {
                    if disabled.contains(provider.id()) {
                        errors.push(ModuleLifecycleError::DisabledRequiredClaim {
                            disabled_module: provider.id().to_owned(),
                            dependent_module: dependent.id().to_owned(),
                            claim: required_claim.clone(),
                        });
                    }
                }
            }
        }

        for ir_path in dependent.ir_reads() {
            let disabled_producers: Vec<_> = modules
                .iter()
                .filter(|module| {
                    disabled.contains(module.id())
                        && module.id() != dependent.id()
                        && module
                            .ir_writes()
                            .iter()
                            .any(|written| ir_paths_overlap(written, ir_path))
                        && stage_precedes_or_equal(module.stage(), dependent.stage())
                })
                .collect();
            if disabled_producers.is_empty() {
                continue;
            }
            let enabled_producer_exists = modules.iter().any(|module| {
                !disabled.contains(module.id())
                    && module.id() != dependent.id()
                    && module
                        .ir_writes()
                        .iter()
                        .any(|written| ir_paths_overlap(written, ir_path))
                    && stage_precedes_or_equal(module.stage(), dependent.stage())
            });
            if !enabled_producer_exists {
                for producer in disabled_producers {
                    errors.push(ModuleLifecycleError::DisabledIrProducer {
                        disabled_module: producer.id().to_owned(),
                        dependent_module: dependent.id().to_owned(),
                        ir_path: ir_path.clone(),
                    });
                }
            }
        }
    }

    errors.sort_by_key(|error| error.to_string());
    errors.dedup_by(|left, right| left == right);
    errors
}

/// Validate only active-claim selections for one resolved regional config.
/// Dependency checks are global and run once during manifest-first loading.
#[must_use]
pub fn validate_regional_claim_holders(
    modules: &[LoadedModule],
    explicitly_disabled: &BTreeSet<String>,
    config: &ResolvedConfig,
) -> Vec<ModuleLifecycleError> {
    validate_disabled_modules(
        modules,
        explicitly_disabled,
        &effective_claim_holders(config),
    )
    .into_iter()
    .filter(|error| {
        matches!(
            error,
            ModuleLifecycleError::DisabledClaimHolder { .. }
                | ModuleLifecycleError::DisabledRequiredClaim { .. }
        )
    })
    .collect()
}

/// Emit non-fatal warnings when authored generic and legacy selectors conflict.
#[must_use]
pub fn legacy_conflict_warnings(
    scoped: &ScopedConfig,
    modules: &[LoadedModule],
) -> Vec<LegacyClaimConflict> {
    let global_explicit = scoped
        .global()
        .and_then(|delta| delta.values.get(CLAIM_HOLDERS_CONFIG_KEY))
        .and_then(|value| parse_claim_holders(Some(value)).ok())
        .unwrap_or_default();
    let mut warnings = Vec::new();

    for (scope, delta) in scoped.iter() {
        let mut explicit = global_explicit.clone();
        if let Ok(scoped_explicit) = parse_claim_holders(delta.values.get(CLAIM_HOLDERS_CONFIG_KEY))
        {
            explicit.extend(scoped_explicit);
        }
        let scope_name = format!("{scope:?}");
        for (claim, legacy_key, legacy_holder) in authored_legacy_holders(delta) {
            let Some(explicit_holder) = explicit.get(claim) else {
                continue;
            };
            if module_id_matches_holder(explicit_holder, &legacy_holder)
                || module_id_matches_holder(&legacy_holder, explicit_holder)
            {
                continue;
            }
            warnings.push(LegacyClaimConflict {
                claim: claim.to_owned(),
                explicit_holder: explicit_holder.clone(),
                legacy_key: legacy_key.to_owned(),
                legacy_holder,
                scope: scope_name.clone(),
            });
        }

        let support_family = string_value(delta.values.get("support_family"));
        let support_type = string_value(delta.values.get("support_type"));
        if support_family.is_none() && support_type.is_none() {
            continue;
        }
        let selected_family = select_support_family(support_family, support_type);
        for claim in ["support-generator", "support-planner"] {
            let Some(explicit_holder) = explicit.get(claim) else {
                continue;
            };
            let holder_matches_family = modules
                .iter()
                .find(|module| module_id_matches_holder(module.id(), explicit_holder))
                .is_some_and(|module| {
                    module
                        .claims()
                        .iter()
                        .any(|held| held.strip_prefix("support-family:") == Some(selected_family))
                });
            if !holder_matches_family {
                warnings.push(LegacyClaimConflict {
                    claim: claim.to_owned(),
                    explicit_holder: explicit_holder.clone(),
                    legacy_key: if support_type.is_some() {
                        "support_type"
                    } else {
                        "support_family"
                    }
                    .to_owned(),
                    legacy_holder: selected_family.to_owned(),
                    scope: scope_name.clone(),
                });
            }
        }
    }

    warnings.sort_by(|left, right| {
        (&left.scope, &left.claim, &left.legacy_key).cmp(&(
            &right.scope,
            &right.claim,
            &right.legacy_key,
        ))
    });
    warnings.dedup_by(|left, right| left == right);
    warnings
}

fn authored_legacy_holders(
    delta: &slicer_config::ScopeDelta,
) -> Vec<(&'static str, &'static str, String)> {
    let mut holders = Vec::new();
    for (claim, key) in [
        ("claim:top-fill", "top_fill_holder"),
        ("claim:bottom-fill", "bottom_fill_holder"),
        ("claim:bridge-fill", "bridge_fill_holder"),
        ("claim:sparse-fill", "sparse_fill_holder"),
        ("claim:internal-solid-fill", "internal_solid_fill_holder"),
        ("claim:support-base-fill", "support_base_fill_holder"),
    ] {
        if let Some(holder) = string_value(delta.values.get(key)) {
            holders.push((claim, key, holder.to_owned()));
        }
    }
    if let Some(wall_generator) = string_value(delta.values.get("wall_generator")) {
        holders.push((
            "perimeter-generator",
            "wall_generator",
            if wall_generator == "arachne" {
                "com.core.arachne-perimeters"
            } else {
                "com.core.classic-perimeters"
            }
            .to_owned(),
        ));
    }
    holders
}

fn string_value(value: Option<&ConfigValue>) -> Option<&str> {
    match value {
        Some(ConfigValue::String(value)) => Some(value),
        _ => None,
    }
}

fn string_entries(value: Option<&ConfigValue>) -> Vec<&str> {
    match value {
        Some(ConfigValue::List(items)) => items
            .iter()
            .filter_map(|item| match item {
                ConfigValue::String(text) => Some(text.trim()),
                _ => None,
            })
            .collect(),
        Some(ConfigValue::String(text)) => text.split(',').map(str::trim).collect(),
        _ => Vec::new(),
    }
}

fn ir_paths_overlap(left: &str, right: &str) -> bool {
    left == right
        || left
            .strip_prefix(right)
            .is_some_and(|rest| rest.starts_with('.'))
        || right
            .strip_prefix(left)
            .is_some_and(|rest| rest.starts_with('.'))
}

fn stage_precedes_or_equal(writer: &str, reader: &str) -> bool {
    let writer_index = STAGE_ORDER.iter().position(|stage| *stage == writer);
    let reader_index = STAGE_ORDER.iter().position(|stage| *stage == reader);
    match (writer_index, reader_index) {
        (Some(writer), Some(reader)) => writer <= reader,
        _ => false,
    }
}
