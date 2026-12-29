//! Configuration schema ownership and deterministic registry assembly.

#![warn(missing_docs)]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use slicer_ir::config_schema::{ConfigFieldEntry, VectorScope};
use slicer_ir::feedrate::{FeedrateConfig, SPEED_DENIED_SCOPES, SPEED_KEYS, SPEED_META};
use slicer_ir::resolved_config::{
    HostConfigKey, HostKeyMeta, HostRuntimeKey, ResolvedConfig, HOST_RUNTIME_KEYS, SCOPE_PRINT,
};
use slicer_ir::{ConfigKey, ConfigValue};

pub mod ingestion;
pub mod profile;
pub mod resolution;

pub use ingestion::{
    canonical_config_key, ConfigIngestionError, ConfigIngestor, ConfigScope, IngestionOutcome,
    IngestionWarning, LayerConfigRange, LayerRangeInput, LayerRangeLoadError, ScopeDelta,
    ScopedConfig, CONFIG_KEY_ALIASES,
};
pub use profile::{
    diff_profiles, import_orca_profile, import_orca_profile_chain, import_orca_profile_value,
    import_orca_profile_with_parents, layer_profiles, resolve_profile, resolve_profile_chain,
    resolve_profile_stack, validate_profile, CompatibilityPredicate, LayerRangeOverride,
    PnpProfile, PnpProfileRegistry, ProfileDiagnostic, ProfileDiagnosticSeverity, ProfileDiff,
    ProfileError, ProfileKind, ProfileLayer, ProfileOverrides, ProfileSettings, ProfileValidation,
    ProfileValueChange, ResolvedProfile, ToolProfileResolution, MAX_PROFILE_INHERITANCE_DEPTH,
    PNP_PROFILE_SCHEMA_VERSION,
};
#[cfg(feature = "starter-profiles")]
pub use profile::{starter_profiles, starter_profiles_json, STARTER_PROFILES_JSON};
pub use resolution::{
    query_z_grid, resolve_scope_stack, resolve_tool_topology, validate_nozzle_hrc_keys,
    ResolutionError, ResolutionTarget, ResolvedObjectLayerConfig, ToolTopology,
};

const HOST_PROVENANCE: &str = "host";
const SPEED_PROVENANCE: &str = "speed";
const RUNTIME_PROVENANCE: &str = "runtime";

const ALLOWED_DENIED_SCOPES: &[&str] = &[
    "global",
    "object",
    "layer_range",
    "modifier",
    "paint_semantic",
    "extruder",
    "tool",
];

const PER_REGION_SCOPES: &[&str] = &[
    "object",
    "layer_range",
    "modifier",
    "paint_semantic",
    "extruder",
    "tool",
];

/// A loaded module's configuration declaration.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ModuleDeclaration {
    /// Reverse-domain identifier of the declaring module.
    pub module_id: slicer_ir::ModuleId,
    /// Configuration schema contributed by the module.
    pub schema: slicer_ir::config_schema::ConfigSchema,
    /// Optional group identifying mutually exclusive module claims.
    pub claim_exclusive_group: Option<String>,
}

/// Owned UI metadata selected from a module declaration.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ModuleKeyMeta {
    /// Human-readable label for the setting.
    pub display: Option<String>,
    /// Help text for the setting.
    pub description: Option<String>,
    /// UI grouping hint.
    pub group: Option<String>,
    /// Unit displayed alongside the setting.
    pub unit: Option<String>,
    /// Search and taxonomy tags.
    pub tags: Vec<String>,
    /// Whether the setting is hidden from the ordinary settings view.
    pub advanced: bool,
}

impl ModuleKeyMeta {
    fn from_field(field: &ConfigFieldEntry) -> Self {
        Self {
            display: field.display.clone(),
            description: field.description.clone(),
            group: field.group.clone(),
            unit: field.unit.clone(),
            tags: field.tags.clone(),
            advanced: field.advanced,
        }
    }
}

/// A reconciled configuration key in the schema registry.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RegistryEntry {
    /// Canonical configuration key.
    pub key: String,
    /// Reconciled wire field type.
    pub field_type: String,
    /// Deterministically selected default value.
    pub default: Option<String>,
    /// Effective inclusive lower bound after intersection.
    pub min: Option<f64>,
    /// Effective inclusive upper bound after intersection.
    pub max: Option<f64>,
    /// Reconciled enum domain, when one is declared.
    pub values: Option<Vec<String>>,
    /// Union of scopes in which the key cannot be stated.
    pub denied_scopes: Vec<String>,
    /// Reconciled array explosion axis (ADR-0075).
    pub vector_scope: VectorScope,
    /// Whether the key is usable during claim selection.
    pub selector: bool,
    /// Whether the key is omitted from the resolved config block.
    ///
    /// Reconciled any-true-wins: a key is omitted if any host row or declaring
    /// module marks it `config_block = false`. The polarity is deliberate — a
    /// derived `Default` means "emitted".
    pub omit_from_config_block: bool,
    /// Key supplying the absolute base for relative values.
    pub base_key: Option<String>,
    /// Metadata supplied by the selected host declaration, if any.
    pub host_meta: Option<HostKeyMeta>,
    /// Metadata supplied by the alphabetically first module declaration, if any.
    pub module_meta: Option<ModuleKeyMeta>,
    /// Sorted provenance labels for every declaration contributing this entry.
    pub provenance: Vec<String>,
}

/// Host-side declaration channels used to build a registry.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HostChannels {
    /// Keys declared by `ResolvedConfig`.
    pub host_keys: Vec<HostConfigKey>,
    /// Keys declared by the feedrate table.
    pub speed_keys: Vec<HostConfigKey>,
    /// Const-safe keys declared by host runtime code.
    pub runtime_keys: Vec<HostRuntimeKey>,
}

impl HostChannels {
    /// Assemble the three live host declaration channels.
    #[must_use]
    pub fn from_live() -> Self {
        let host_keys = ResolvedConfig::host_config_keys();
        let speed_defaults = FeedrateConfig::default();
        let speed_keys = SPEED_KEYS
            .iter()
            .enumerate()
            .map(|(index, &(key, field))| {
                let mut probe = speed_defaults.clone();
                let speed_field = field(&mut probe);
                let default = speed_field.default_string();
                let meta = SPEED_META
                    .get(index)
                    .and_then(|maybe_meta| *maybe_meta)
                    .unwrap_or(HostKeyMeta::NONE);
                HostConfigKey {
                    key,
                    field_type: speed_field.wire_type(),
                    scope: SCOPE_PRINT,
                    default: Some(default),
                    meta,
                    denied_scopes: SPEED_DENIED_SCOPES[index],
                    vector_scope: VectorScope::None,
                }
            })
            .collect();

        Self {
            host_keys,
            speed_keys,
            runtime_keys: HOST_RUNTIME_KEYS.to_vec(),
        }
    }

    /// Construct host channels from explicitly supplied declaration parts.
    #[must_use]
    pub fn from_parts(
        host_keys: Vec<HostConfigKey>,
        speed_keys: Vec<HostConfigKey>,
        runtime_keys: Vec<HostRuntimeKey>,
    ) -> Self {
        Self {
            host_keys,
            speed_keys,
            runtime_keys,
        }
    }
}

/// Registry assembled together with non-fatal reconciliation diagnostics.
#[derive(Debug, Clone, PartialEq)]
pub struct AssemblyOutcome {
    /// Reconciled configuration entries.
    pub registry: ConfigSchemaRegistry,
    /// Warnings raised while reconciling declarations.
    pub warnings: Vec<RegistryWarning>,
}

/// Non-fatal diagnostic emitted while reconciling declarations.
#[derive(Debug, Clone, PartialEq)]
pub enum RegistryWarning {
    /// Mutually exclusive modules disagree on their selected defaults.
    ClaimExclusiveDivergence {
        /// Configuration key with divergent declarations.
        key: String,
        /// Alphabetically first module in the claim group.
        first_module: String,
        /// Default selected by the first module.
        first_value: String,
        /// Alphabetically later module in the claim group.
        second_module: String,
        /// Default selected by the later module.
        second_value: String,
    },
    /// Mutually exclusive modules disagree on their selected numeric bounds.
    ClaimExclusiveBoundsDivergence {
        /// Configuration key with divergent declarations.
        key: String,
        /// Alphabetically first module in the claim group.
        first_module: String,
        /// Inclusive lower bound declared by the first module.
        first_min: Option<f64>,
        /// Inclusive upper bound declared by the first module.
        first_max: Option<f64>,
        /// Alphabetically later module in the claim group.
        second_module: String,
        /// Inclusive lower bound declared by the later module.
        second_min: Option<f64>,
        /// Inclusive upper bound declared by the later module.
        second_max: Option<f64>,
    },
    /// Numeric bounds were intersected across declarations.
    BoundsIntersection {
        /// Configuration key whose bounds were intersected.
        key: String,
        /// Effective inclusive lower bound.
        effective_min: Option<f64>,
        /// Effective inclusive upper bound.
        effective_max: Option<f64>,
        /// Sorted provenance labels for the declarations.
        declarers: Vec<String>,
    },
    /// A module default is retained for documentation but cannot override a host default.
    ModuleDefaultForHostKey {
        /// Host-owned configuration key.
        key: String,
        /// Module whose default cannot become effective.
        module_id: String,
    },
}

/// A fatal error preventing construction of a valid schema registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistryLoadError {
    /// Declarations disagree on the wire field type.
    TypeDisagreement {
        /// Configuration key with the disagreement.
        key: String,
        /// Sorted provenance labels for all contributors.
        declarers: Vec<String>,
    },
    /// Enum declarations disagree on their exact value domain.
    EnumDomainDisagreement {
        /// Configuration key with the disagreement.
        key: String,
        /// Sorted provenance labels for all contributors.
        declarers: Vec<String>,
    },
    /// Declarations disagree on the array explosion axis (ADR-0075).
    VectorScopeDisagreement {
        /// Configuration key with the disagreement.
        key: String,
        /// Provenance of the authoritative declaration.
        first_provenance: String,
        /// Axis stated by the authoritative declaration.
        first: VectorScope,
        /// Provenance of the conflicting declaration.
        second_provenance: String,
        /// Conflicting axis.
        second: VectorScope,
    },
    /// A selector remains statable at one or more per-region scopes.
    SelectorStatablePerRegion {
        /// Selector key with an invalid eligibility policy.
        key: String,
    },
    /// A base key is not declared by any channel.
    BaseKeyMissing {
        /// Relative key requiring a base.
        key: String,
        /// Missing base key.
        base: String,
    },
    /// A base key is declared with a type that cannot supply an absolute value.
    BaseKeyNotPercentCompatible {
        /// Relative key requiring a base.
        key: String,
        /// Incompatible base key.
        base: String,
    },
    /// Base-key traversal found a dependency cycle.
    BaseKeyCycle {
        /// Relative key from which the cycle was discovered.
        key: String,
        /// First base key named by the dependent key.
        base: String,
    },
    /// A declaration names a scope outside the deny-list vocabulary.
    UnknownDeniedScope {
        /// Configuration key carrying the invalid scope.
        key: String,
        /// Unknown denied scope.
        scope: String,
    },
}

impl fmt::Display for RegistryLoadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TypeDisagreement { key, declarers } => {
                write!(formatter, "type disagreement for {key} ({declarers:?})")
            }
            Self::EnumDomainDisagreement { key, declarers } => {
                write!(
                    formatter,
                    "enum domain disagreement for {key} ({declarers:?})"
                )
            }
            Self::VectorScopeDisagreement {
                key,
                first_provenance,
                first,
                second_provenance,
                second,
            } => {
                write!(
                    formatter,
                    "vector_scope disagreement for {key}: {first_provenance} states \
                     {first:?}, {second_provenance} states {second:?}"
                )
            }
            Self::SelectorStatablePerRegion { key } => {
                write!(formatter, "selector {key} is statable per region")
            }
            Self::BaseKeyMissing { key, base } => {
                write!(formatter, "base key {base} for {key} is missing")
            }
            Self::BaseKeyNotPercentCompatible { key, base } => {
                write!(
                    formatter,
                    "base key {base} for {key} is not percent-compatible"
                )
            }
            Self::BaseKeyCycle { key, base } => {
                write!(formatter, "base-key cycle for {key} through {base}")
            }
            Self::UnknownDeniedScope { key, scope } => {
                write!(formatter, "unknown denied scope {scope} for {key}")
            }
        }
    }
}

impl std::error::Error for RegistryLoadError {}

/// The `denied_scopes` vocabulary label for a typed configuration scope.
///
/// Scope instances share their family's eligibility policy: every object,
/// modifier, paint-semantic name, and tool index is judged by its family.
pub(crate) fn scope_denial_label(scope: &ConfigScope) -> &'static str {
    match scope {
        ConfigScope::Global => "global",
        ConfigScope::Object(_) => "object",
        ConfigScope::LayerRange { .. } => "layer_range",
        ConfigScope::Modifier { .. } => "modifier",
        ConfigScope::PaintSemantic(_) => "paint_semantic",
        ConfigScope::Extruder(_) => "extruder",
        ConfigScope::Tool(_) => "tool",
    }
}

/// Deterministic registry of reconciled configuration declarations.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ConfigSchemaRegistry {
    entries: BTreeMap<String, RegistryEntry>,
}

impl ConfigSchemaRegistry {
    /// Return the registry keys statable at `scope`.
    ///
    /// The set is derived only from the reconciled `denied_scopes` of each
    /// entry: a scope denied by any declarer is denied for the key (ADR-0069
    /// union), and an absent denial means the key is statable at every scope.
    /// It is the only per-scope key roster the resolver consults, so it can
    /// never disagree with a hand-authored roster elsewhere.
    #[must_use]
    pub fn admission_set(&self, scope: &ConfigScope) -> BTreeSet<ConfigKey> {
        let label = scope_denial_label(scope);
        self.entries
            .values()
            .filter(|entry| !entry.denied_scopes.iter().any(|denied| denied == label))
            .map(|entry| entry.key.clone())
            .collect()
    }

    /// Iterate over registry keys in lexicographic order.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(String::as_str)
    }

    /// Look up one reconciled registry entry.
    #[must_use]
    pub fn entry(&self, key: &str) -> Option<&RegistryEntry> {
        self.entries.get(key)
    }

    /// Return the number of reconciled keys.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Return whether the registry contains no keys.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Project an effective resolved config into the resolved config block.
    ///
    /// A key of `resolved.to_config_map()` is emitted when either:
    ///
    /// - it is a registry entry without `omit_from_config_block`; or
    /// - it is a [`ResolvedConfig::typed_field_keys`] key with no registry
    ///   entry (today `infill_type`) — typed fields keep emitting because a
    ///   `plain` row binds to no config key and so has no registry entry.
    ///
    /// Retained unknown `extensions` keys are never emitted. The returned map
    /// is a `BTreeMap`, so emission order is deterministic and never depends on
    /// hash iteration.
    #[must_use]
    pub fn config_block_map(&self, resolved: &ResolvedConfig) -> BTreeMap<String, ConfigValue> {
        let effective = resolved.to_config_map();
        let mut block = BTreeMap::new();

        for (key, entry) in &self.entries {
            if entry.omit_from_config_block {
                continue;
            }
            if let Some(value) = effective.get(key) {
                block.insert(key.clone(), value.clone());
            }
        }
        for key in ResolvedConfig::typed_field_keys() {
            if self.entries.contains_key(*key) {
                continue;
            }
            if let Some(value) = effective.get(*key) {
                block.insert((*key).to_owned(), value.clone());
            }
        }

        block
    }

    /// Project the two-tier print into the resolved config block (ADR-0075).
    ///
    /// Builds on [`Self::config_block_map`] for the print-wide projection, then
    /// restores the authored per-index shape of every `vector_scope` key:
    ///
    /// - a [`VectorScope::Tool`] key becomes one `ConfigValue::List` entry per
    ///   tool when `topology.tool_count > 1`;
    /// - a [`VectorScope::Extruder`] key becomes one entry per extruder when
    ///   `topology.extruder_count > 1`.
    ///
    /// Each slot reads that index's own resolved config, falling back to the
    /// print-wide value and then to the previous slot. A single-tool,
    /// single-extruder print therefore renders byte-identically to
    /// [`Self::config_block_map`], which is the pre-ADR-0075 output.
    ///
    /// Canonical parity: `append_full_config` (`GCode.cpp`) writes the authored
    /// `coFloats` array, and `ConfigOptionFloats::serialize` renders it
    /// comma-separated — the shape this reconstruction reproduces.
    #[must_use]
    pub fn config_block_map_with_scopes(
        &self,
        default: &ResolvedConfig,
        extruders: &BTreeMap<u32, ResolvedConfig>,
        tools: &BTreeMap<u32, ResolvedConfig>,
        topology: &ToolTopology,
    ) -> BTreeMap<String, ConfigValue> {
        let mut block = self.config_block_map(default);
        let default_values = default.to_config_map();

        for (key, entry) in &self.entries {
            if entry.omit_from_config_block {
                continue;
            }
            let (count, scoped) = match entry.vector_scope {
                VectorScope::None => continue,
                VectorScope::Tool => (topology.tool_count, tools),
                VectorScope::Extruder => (topology.extruder_count, extruders),
            };
            if count <= 1 {
                continue;
            }
            let mut slots: Vec<Option<ConfigValue>> =
                Vec::with_capacity(usize::try_from(count).unwrap_or(0));
            let mut previous = default_values.get(key).cloned();
            for index in 0..count {
                let value = scoped
                    .get(&index)
                    .and_then(|config| config.to_config_map().get(key).cloned())
                    .or_else(|| previous.clone());
                if let Some(value) = &value {
                    previous = Some(value.clone());
                }
                slots.push(value);
            }
            // A `vector_scope` key that no tier resolved is absent from the
            // print, so it stays out of the block. Padding the slots with a
            // fabricated `0` would put `; filament_density = 0,0` in a
            // multi-tool header for a key the single-tool path omits — and a
            // bool key's placeholder would be a float.
            let Some(first) = slots.iter().flatten().next().cloned() else {
                continue;
            };
            // The wire shape is a comma-separated scalar per index, so a hole
            // is filled from its neighbours (leading holes from the first known
            // value, interior and trailing gaps from the last) rather than
            // shortened: the list length must stay the tool/extruder count.
            let mut filled: Vec<ConfigValue> = Vec::with_capacity(slots.len());
            let mut last = first;
            for slot in slots {
                match slot {
                    Some(value) => {
                        last = value.clone();
                        filled.push(value);
                    }
                    None => filled.push(last.clone()),
                }
            }
            block.insert(key.clone(), ConfigValue::List(filled));
        }

        block
    }
}

/// Machine- and tool-specific values used while expanding automatic settings.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ExpansionContext {
    /// Nozzle diameter in millimetres, or zero when it has not been supplied.
    pub nozzle_diameter_mm: f64,
    /// Absolute base values keyed first by tool index, then by config key.
    pub tool_bases: BTreeMap<u32, BTreeMap<String, f64>>,
    /// Absolute base values keyed first by extruder index, then by config key.
    ///
    /// The extruder tier sits below the tool tier (ADR-0075), so a per-tool
    /// base wins and a per-extruder base wins over the print-wide value: the
    /// lookup order in [`ExpansionResolver::required_base`] is tool, extruder,
    /// merged source, then [`ExpansionContext::nozzle_diameter_mm`].
    pub extruder_bases: BTreeMap<u32, BTreeMap<String, f64>>,
}

/// Failure raised while expanding a relative or automatic configuration value.
#[derive(Debug, Clone, PartialEq)]
pub enum ExpansionError {
    /// A relative value's declared base has no merged or contextual value.
    UnknownBaseKey {
        /// Key whose value requires expansion.
        key: String,
        /// Declared base key that could not be resolved.
        base_key: String,
    },
    /// A sentinel automatic value has no corresponding source value.
    MissingAutoBase {
        /// Key whose sentinel value requires expansion.
        key: String,
        /// Automatic source key that is absent.
        base_key: String,
    },
    /// A required base is zero, negative, or non-finite.
    NonPositiveBase {
        /// Key whose value requires expansion.
        key: String,
        /// Base key containing the invalid value.
        base_key: String,
        /// Invalid base value.
        value: f64,
    },
}

impl fmt::Display for ExpansionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownBaseKey { key, base_key } => {
                write!(formatter, "unknown base key {base_key} required by {key}")
            }
            Self::MissingAutoBase { key, base_key } => {
                write!(
                    formatter,
                    "automatic base key {base_key} required by {key} is missing"
                )
            }
            Self::NonPositiveBase {
                key,
                base_key,
                value,
            } => write!(
                formatter,
                "base key {base_key} required by {key} must be positive and finite, got {value}"
            ),
        }
    }
}

impl std::error::Error for ExpansionError {}

const BOTTOM_AUTO_BASES: [(&str, &str); 2] = [
    (
        "support_interface_bottom_layers",
        "support_interface_top_layers",
    ),
    (
        "support_bottom_interface_spacing",
        "support_interface_spacing",
    ),
];

struct ExpansionResolver<'a> {
    registry: &'a ConfigSchemaRegistry,
    source: BTreeMap<String, ConfigValue>,
    context: &'a ExpansionContext,
    tool_index: Option<u32>,
    extruder_index: Option<u32>,
    expanded: BTreeMap<String, ConfigValue>,
    visiting: BTreeSet<String>,
}

impl ExpansionResolver<'_> {
    fn expand_key(&mut self, key: &str) -> Result<Option<ConfigValue>, ExpansionError> {
        if let Some(value) = self.expanded.get(key) {
            return Ok(Some(value.clone()));
        }
        let Some(value) = self.source.get(key).cloned() else {
            return Ok(None);
        };

        // Registry construction rejects base-key cycles. The guard also keeps
        // this API total if a future registry source bypasses that validation.
        if !self.visiting.insert(key.to_owned()) {
            return Ok(Some(value));
        }

        let result = if key == "line_width" && is_plain_zero(&value) {
            ConfigValue::Float(1.125 * self.required_base(key, "nozzle_diameter")?)
        } else if key == "support_line_width" && is_plain_zero(&value) {
            ConfigValue::Float(self.required_base(key, "nozzle_diameter")?)
        } else if let Some((_, base_key)) = BOTTOM_AUTO_BASES
            .iter()
            .find(|(automatic_key, _)| *automatic_key == key && is_plain_minus_one(&value))
        {
            self.expand_key(base_key)?
                .ok_or_else(|| ExpansionError::MissingAutoBase {
                    key: key.to_owned(),
                    base_key: (*base_key).to_owned(),
                })?
        } else if let Some((percent, base_key)) = percent_magnitude(&value).and_then(|percent| {
            self.registry
                .entry(key)
                .and_then(|entry| entry.base_key.as_deref())
                .map(|base_key| (percent, base_key.to_owned()))
        }) {
            let base = self.required_base(key, &base_key)?;
            absolute_like(&value, percent / 100.0 * base)
        } else {
            value
        };

        self.visiting.remove(key);
        self.expanded.insert(key.to_owned(), result.clone());
        Ok(Some(result))
    }

    fn required_nozzle(&self, key: &str) -> Result<f64, ExpansionError> {
        validate_base(key, "nozzle_diameter", self.context.nozzle_diameter_mm)
    }

    fn required_base(&mut self, key: &str, base_key: &str) -> Result<f64, ExpansionError> {
        if let Some(value) = self
            .tool_index
            .and_then(|tool| self.context.tool_bases.get(&tool))
            .and_then(|bases| bases.get(base_key))
            .copied()
        {
            return validate_base(key, base_key, value);
        }

        // The extruder tier is the hardware default a tool inherits
        // (ADR-0075): `nozzle_diameter` is declared per extruder, so a
        // two-nozzle print expands `line_width = 0` against the active
        // extruder's nozzle.
        if let Some(value) = self
            .extruder_index
            .and_then(|extruder| self.context.extruder_bases.get(&extruder))
            .and_then(|bases| bases.get(base_key))
            .copied()
        {
            return validate_base(key, base_key, value);
        }

        if let Some(value) = self.expand_key(base_key)? {
            if let Some(value) = base_number(&value) {
                return validate_base(key, base_key, value);
            }
        } else if base_key == "nozzle_diameter" {
            return self.required_nozzle(key);
        }

        Err(ExpansionError::UnknownBaseKey {
            key: key.to_owned(),
            base_key: base_key.to_owned(),
        })
    }
}

fn percent_magnitude(value: &ConfigValue) -> Option<f64> {
    match value {
        ConfigValue::Percent(percent) => Some(*percent),
        ConfigValue::FloatOrPercent {
            value,
            is_percent: true,
        } => Some(*value),
        _ => None,
    }
}

fn absolute_number(value: &ConfigValue) -> Option<f64> {
    match value {
        ConfigValue::Float(value) => Some(*value),
        ConfigValue::Int(value) => Some(*value as f64),
        ConfigValue::FloatOrPercent {
            value,
            is_percent: false,
        } => Some(*value),
        _ => None,
    }
}

/// Base resolution's scalar view of a key's value: canonical vector wire
/// (`coFloats`/`coInts`-family — `nozzle_diameter` is `ConfigOptionFloats`,
/// `OrcaSlicerDocumented/src/libslic3r/PrintConfig.hpp`) reaches scalar
/// readers as a `List` whose first element carries the value, the same
/// documented shape leniency as typed reads' `envelope`
/// (`crates/slicer-ir/src/slice_ir.rs`). Per-tool bases are handled earlier
/// via [`ExpansionContext::tool_bases`].
fn base_number(value: &ConfigValue) -> Option<f64> {
    match value {
        ConfigValue::List(items) => items.first().and_then(absolute_number),
        other => absolute_number(other),
    }
}

fn absolute_like(original: &ConfigValue, value: f64) -> ConfigValue {
    match original {
        ConfigValue::FloatOrPercent { .. } => ConfigValue::FloatOrPercent {
            value,
            is_percent: false,
        },
        _ => ConfigValue::Float(value),
    }
}

fn is_plain_zero(value: &ConfigValue) -> bool {
    matches!(value, ConfigValue::Float(value) if *value == 0.0)
        || matches!(value, ConfigValue::Int(0))
        || matches!(
            value,
            ConfigValue::FloatOrPercent {
                value,
                is_percent: false,
            } if *value == 0.0
        )
}

fn is_plain_minus_one(value: &ConfigValue) -> bool {
    matches!(value, ConfigValue::Float(value) if *value == -1.0)
        || matches!(value, ConfigValue::Int(-1))
        || matches!(
            value,
            ConfigValue::FloatOrPercent {
                value,
                is_percent: false,
            } if *value == -1.0
        )
}

/// Base keys where `0.0` is the canonical OrcaSlicer "disabled / master gate"
/// sentinel (`min = 0.0`), so percentage dependents (e.g.
/// `initial_layer_travel_acceleration = 100%` over `travel_acceleration = 0`)
/// expand to `0.0` rather than failing as non-positive.
const ZERO_DISABLED_BASE_KEYS: &[&str] = &[
    "default_acceleration",
    "outer_wall_acceleration",
    "travel_acceleration",
    "default_jerk",
    "travel_jerk",
];

fn validate_base(key: &str, base_key: &str, value: f64) -> Result<f64, ExpansionError> {
    let valid = if ZERO_DISABLED_BASE_KEYS.contains(&base_key) {
        value.is_finite() && value >= 0.0
    } else {
        value.is_finite() && value > 0.0
    };
    if valid {
        Ok(value)
    } else {
        Err(ExpansionError::NonPositiveBase {
            key: key.to_owned(),
            base_key: base_key.to_owned(),
            value,
        })
    }
}

/// Expand relative and sentinel automatic values in a fully merged config.
///
/// Expansion is transactional: all replacements are resolved against the
/// original merged snapshot and committed only after every required base has
/// been found and validated.
///
/// `extruder_index` is the resolved physical extruder of `tool_index`
/// (ADR-0075), so a base key authored per extruder — `nozzle_diameter` — is
/// read from [`ExpansionContext::extruder_bases`] before the print-wide
/// fallbacks.
pub fn expand_automatic_values(
    registry: &ConfigSchemaRegistry,
    config: &mut ResolvedConfig,
    context: &ExpansionContext,
    tool_index: Option<u32>,
    extruder_index: Option<u32>,
) -> Result<(), ExpansionError> {
    let source = config.to_config_map().into_iter().collect();
    let mut resolver = ExpansionResolver {
        registry,
        source,
        context,
        tool_index,
        extruder_index,
        expanded: BTreeMap::new(),
        visiting: BTreeSet::new(),
    };

    let keys: Vec<String> = resolver.source.keys().cloned().collect();
    for key in keys {
        resolver.expand_key(&key)?;
    }

    let mut candidate = config.clone();
    for (key, expanded) in resolver.expanded {
        if resolver.source.get(&key) == Some(&expanded) {
            continue;
        }
        if let std::collections::btree_map::Entry::Occupied(mut entry) =
            candidate.extensions.entry(key.clone())
        {
            entry.insert(expanded);
            continue;
        }
        match candidate.apply_cli_key(&key, &expanded) {
            Ok(true) if key == "support_line_width" => {
                // The typed field retains float-or-percent provenance when it
                // is flattened. Shadow it with the normalized literal that
                // module ConfigViews must receive after expansion.
                candidate.extensions.insert(key, expanded);
            }
            Ok(true) => {}
            Ok(false) | Err(_) => {
                candidate.extensions.insert(key, expanded);
            }
        }
    }
    *config = candidate;
    Ok(())
}

#[derive(Debug, Clone)]
struct Declaration {
    provenance: String,
    module_id: Option<String>,
    claim_exclusive_group: Option<String>,
    field_type: String,
    default: Option<String>,
    min: Option<f64>,
    max: Option<f64>,
    values: Option<Vec<String>>,
    denied_scopes: Vec<String>,
    vector_scope: VectorScope,
    selector: bool,
    omit_from_config_block: bool,
    base_key: Option<String>,
    host_meta: Option<HostKeyMeta>,
    module_meta: Option<ModuleKeyMeta>,
    is_host: bool,
}

/// Assemble a host-channel [`Declaration`] from the shared parts of a host
/// config row.
///
/// Both host row types derive their wire type, enum domain, bounds, denial
/// and omission flag from the row's [`HostKeyMeta`]; they differ in
/// provenance, default representation, and whether the key is a selector, which
/// the caller supplies together with the row's denial roster and array axis.
fn declaration_from_host_parts(
    provenance: &str,
    field_type: &'static str,
    default: Option<String>,
    selector: bool,
    meta: HostKeyMeta,
    denied_scopes: &[&str],
    vector_scope: VectorScope,
) -> Declaration {
    let field_type = meta.wire_type.unwrap_or(field_type);
    let values = if field_type == "enum" || !meta.values.is_empty() {
        Some(
            meta.values
                .iter()
                .map(|value| (*value).to_owned())
                .collect(),
        )
    } else {
        None
    };

    Declaration {
        provenance: provenance.to_owned(),
        module_id: None,
        claim_exclusive_group: None,
        field_type: field_type.to_owned(),
        default,
        min: meta.min,
        max: meta.max,
        values,
        denied_scopes: denied_scopes
            .iter()
            .map(|scope| (*scope).to_owned())
            .collect(),
        vector_scope,
        selector,
        omit_from_config_block: meta.omit_from_config_block,
        base_key: meta.base_key.map(str::to_owned),
        host_meta: Some(meta),
        module_meta: None,
        is_host: true,
    }
}

fn host_declaration(row: &HostConfigKey, provenance: &str) -> Declaration {
    declaration_from_host_parts(
        provenance,
        row.field_type,
        row.default.clone(),
        false,
        row.meta,
        row.denied_scopes,
        row.vector_scope,
    )
}

fn runtime_declaration(row: &HostRuntimeKey) -> Declaration {
    declaration_from_host_parts(
        RUNTIME_PROVENANCE,
        row.field_type,
        row.default.map(|value| value.to_owned()),
        row.selector,
        row.meta,
        row.denied_scopes,
        row.vector_scope,
    )
}

fn module_declaration(module: &ModuleDeclaration, field: &ConfigFieldEntry) -> Declaration {
    Declaration {
        provenance: module.module_id.clone(),
        module_id: Some(module.module_id.clone()),
        claim_exclusive_group: module.claim_exclusive_group.clone(),
        field_type: field.field_type.clone(),
        default: field.default.clone(),
        min: field.min,
        max: field.max,
        values: field.values.clone(),
        denied_scopes: field.denied_scopes.clone(),
        vector_scope: field.vector_scope,
        selector: field.selector,
        omit_from_config_block: field.omit_from_config_block,
        base_key: field.base_key.clone(),
        host_meta: None,
        module_meta: Some(ModuleKeyMeta::from_field(field)),
        is_host: false,
    }
}

fn add_declaration(
    declarations: &mut BTreeMap<String, Vec<Declaration>>,
    key: &str,
    declaration: Declaration,
) {
    declarations
        .entry(key.to_owned())
        .or_default()
        .push(declaration);
}

fn sorted_provenance(declarations: &[Declaration]) -> Vec<String> {
    declarations
        .iter()
        .map(|declaration| declaration.provenance.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn validate_denied_scopes(
    key: &str,
    declarations: &[Declaration],
) -> Result<(), RegistryLoadError> {
    for declaration in declarations {
        for scope in &declaration.denied_scopes {
            if !ALLOWED_DENIED_SCOPES.contains(&scope.as_str()) {
                return Err(RegistryLoadError::UnknownDeniedScope {
                    key: key.to_owned(),
                    scope: scope.clone(),
                });
            }
        }
    }
    Ok(())
}

fn validate_selectors(key: &str, declarations: &[Declaration]) -> Result<(), RegistryLoadError> {
    for declaration in declarations {
        if declaration.selector
            && PER_REGION_SCOPES.iter().any(|scope| {
                !declaration
                    .denied_scopes
                    .iter()
                    .any(|denied| denied == scope)
            })
        {
            return Err(RegistryLoadError::SelectorStatablePerRegion {
                key: key.to_owned(),
            });
        }
    }
    Ok(())
}

/// Reconcile the array explosion axis of one key (ADR-0075).
///
/// A host declaration is authoritative, including [`VectorScope::None`]: every
/// other host declaration must match it, and a module may only leave the axis
/// unstated or repeat it. Module-only keys require all stated axes to agree. A
/// module's [`VectorScope::None`] is always "unstated".
fn reconcile_vector_scope(
    key: &str,
    declarations: &[Declaration],
) -> Result<VectorScope, RegistryLoadError> {
    let authority = declarations
        .iter()
        .find(|declaration| declaration.is_host)
        .or_else(|| {
            declarations
                .iter()
                .find(|declaration| declaration.vector_scope != VectorScope::None)
        });
    let Some(authority) = authority else {
        return Ok(VectorScope::None);
    };
    let conflict = declarations.iter().find(|declaration| {
        declaration.vector_scope != authority.vector_scope
            && (declaration.is_host || declaration.vector_scope != VectorScope::None)
    });
    match conflict {
        Some(conflict) => Err(RegistryLoadError::VectorScopeDisagreement {
            key: key.to_owned(),
            first_provenance: authority.provenance.clone(),
            first: authority.vector_scope,
            second_provenance: conflict.provenance.clone(),
            second: conflict.vector_scope,
        }),
        None => Ok(authority.vector_scope),
    }
}

fn effective_bound<I>(values: I, maximum: bool) -> Option<f64>
where
    I: IntoIterator<Item = Option<f64>>,
{
    values.into_iter().flatten().fold(None, |current, value| {
        Some(match current {
            None => value,
            Some(previous) if maximum => previous.max(value),
            Some(previous) => previous.min(value),
        })
    })
}

fn selected_base_key(
    declarations: &[Declaration],
    module_declarations: &[&Declaration],
) -> Option<String> {
    declarations
        .iter()
        .find(|declaration| declaration.is_host)
        .and_then(|declaration| declaration.base_key.clone())
        .or_else(|| {
            module_declarations
                .iter()
                .find_map(|declaration| declaration.base_key.clone())
        })
}

fn selected_values(
    declarations: &[Declaration],
    module_declarations: &[&Declaration],
) -> Option<Vec<String>> {
    declarations
        .iter()
        .find(|declaration| declaration.is_host)
        .and_then(|declaration| declaration.values.clone())
        .or_else(|| {
            module_declarations
                .iter()
                .find_map(|declaration| declaration.values.clone())
        })
}

fn validate_base_keys(entries: &BTreeMap<String, RegistryEntry>) -> Result<(), RegistryLoadError> {
    for (key, entry) in entries {
        let Some(base) = entry.base_key.as_ref() else {
            continue;
        };
        let Some(base_entry) = entries.get(base) else {
            return Err(RegistryLoadError::BaseKeyMissing {
                key: key.clone(),
                base: base.clone(),
            });
        };
        if !matches!(base_entry.field_type.as_str(), "float" | "float_or_percent") {
            return Err(RegistryLoadError::BaseKeyNotPercentCompatible {
                key: key.clone(),
                base: base.clone(),
            });
        }
    }

    for (key, entry) in entries {
        let Some(initial_base) = entry.base_key.as_ref() else {
            continue;
        };
        let mut visited = BTreeSet::from([key.clone()]);
        let mut current = initial_base.as_str();
        loop {
            if !visited.insert(current.to_owned()) {
                return Err(RegistryLoadError::BaseKeyCycle {
                    key: key.clone(),
                    base: initial_base.clone(),
                });
            }
            let Some(next) = entries
                .get(current)
                .and_then(|base_entry| base_entry.base_key.as_deref())
            else {
                break;
            };
            current = next;
        }
    }

    Ok(())
}

fn claim_exclusive_warnings(
    key: &str,
    modules: &[&Declaration],
    warnings: &mut Vec<RegistryWarning>,
) {
    for (first_index, first) in modules.iter().enumerate() {
        for second in modules.iter().skip(first_index + 1) {
            if first.claim_exclusive_group.is_none()
                || first.claim_exclusive_group != second.claim_exclusive_group
            {
                continue;
            }
            let first_module = first
                .module_id
                .clone()
                .unwrap_or_else(|| first.provenance.clone());
            let second_module = second
                .module_id
                .clone()
                .unwrap_or_else(|| second.provenance.clone());

            if let (Some(first_value), Some(second_value)) =
                (first.default.as_ref(), second.default.as_ref())
            {
                if first_value != second_value {
                    warnings.push(RegistryWarning::ClaimExclusiveDivergence {
                        key: key.to_owned(),
                        first_module: first_module.clone(),
                        first_value: first_value.clone(),
                        second_module: second_module.clone(),
                        second_value: second_value.clone(),
                    });
                }
            }

            if first.min != second.min || first.max != second.max {
                warnings.push(RegistryWarning::ClaimExclusiveBoundsDivergence {
                    key: key.to_owned(),
                    first_module,
                    first_min: first.min,
                    first_max: first.max,
                    second_module,
                    second_min: second.min,
                    second_max: second.max,
                });
            }
        }
    }
}

/// Assemble the deterministic registry from all host and module channels.
///
/// Host declarations are considered before module declarations. Module
/// declarations are sorted by module id before defaults, metadata, warnings,
/// and provenance are selected, so caller or filesystem order cannot change
/// the result.
pub fn assemble_registry(
    modules: &[ModuleDeclaration],
    host: &HostChannels,
) -> Result<AssemblyOutcome, RegistryLoadError> {
    let mut declarations: BTreeMap<String, Vec<Declaration>> = BTreeMap::new();

    for row in &host.host_keys {
        add_declaration(
            &mut declarations,
            row.key,
            host_declaration(row, HOST_PROVENANCE),
        );
    }
    for row in &host.speed_keys {
        add_declaration(
            &mut declarations,
            row.key,
            host_declaration(row, SPEED_PROVENANCE),
        );
    }
    for row in &host.runtime_keys {
        add_declaration(&mut declarations, row.key, runtime_declaration(row));
    }

    let mut sorted_modules: Vec<&ModuleDeclaration> = modules.iter().collect();
    sorted_modules.sort_by(|first, second| first.module_id.cmp(&second.module_id));
    for module in sorted_modules {
        for (key, field) in &module.schema.entries {
            add_declaration(&mut declarations, key, module_declaration(module, field));
        }
    }

    let mut entries = BTreeMap::new();
    let mut warnings = Vec::new();

    for (key, key_declarations) in declarations {
        validate_denied_scopes(&key, &key_declarations)?;
        validate_selectors(&key, &key_declarations)?;

        let Some(first_declaration) = key_declarations.first() else {
            continue;
        };
        let provenance = sorted_provenance(&key_declarations);
        if key_declarations
            .iter()
            .any(|declaration| declaration.field_type != first_declaration.field_type)
        {
            return Err(RegistryLoadError::TypeDisagreement {
                key,
                declarers: provenance,
            });
        }

        if first_declaration.field_type == "enum" {
            let expected_values = first_declaration.values.as_ref();
            if key_declarations
                .iter()
                .any(|declaration| declaration.values.as_ref() != expected_values)
            {
                return Err(RegistryLoadError::EnumDomainDisagreement {
                    key,
                    declarers: provenance,
                });
            }
        }

        let vector_scope = reconcile_vector_scope(&key, &key_declarations)?;

        let module_declarations: Vec<&Declaration> = key_declarations
            .iter()
            .filter(|declaration| !declaration.is_host)
            .collect();
        let host_declaration = key_declarations
            .iter()
            .find(|declaration| declaration.is_host);

        let effective_min = effective_bound(
            key_declarations.iter().map(|declaration| declaration.min),
            true,
        );
        let effective_max = effective_bound(
            key_declarations.iter().map(|declaration| declaration.max),
            false,
        );
        if key_declarations
            .iter()
            .filter(|declaration| declaration.min.is_some() || declaration.max.is_some())
            .count()
            > 1
        {
            warnings.push(RegistryWarning::BoundsIntersection {
                key: key.clone(),
                effective_min,
                effective_max,
                declarers: provenance.clone(),
            });
        }

        if host_declaration.is_some() {
            for module in &module_declarations {
                if module.default.is_some() {
                    warnings.push(RegistryWarning::ModuleDefaultForHostKey {
                        key: key.clone(),
                        module_id: module
                            .module_id
                            .clone()
                            .unwrap_or_else(|| module.provenance.clone()),
                    });
                }
            }
        }
        claim_exclusive_warnings(&key, &module_declarations, &mut warnings);

        let default = match host_declaration {
            Some(declaration) => declaration.default.clone(),
            None => module_declarations
                .first()
                .and_then(|declaration| declaration.default.clone()),
        };
        let host_meta = host_declaration.and_then(|declaration| declaration.host_meta);
        let module_meta = module_declarations
            .first()
            .and_then(|declaration| declaration.module_meta.clone());
        let denied_scopes = ALLOWED_DENIED_SCOPES
            .iter()
            .filter(|scope| {
                key_declarations.iter().any(|declaration| {
                    declaration
                        .denied_scopes
                        .iter()
                        .any(|denied| denied == *scope)
                })
            })
            .map(|scope| (*scope).to_owned())
            .collect();

        entries.insert(
            key.clone(),
            RegistryEntry {
                key,
                field_type: first_declaration.field_type.clone(),
                default,
                min: effective_min,
                max: effective_max,
                values: selected_values(&key_declarations, &module_declarations),
                denied_scopes,
                vector_scope,
                selector: key_declarations
                    .iter()
                    .any(|declaration| declaration.selector),
                omit_from_config_block: key_declarations
                    .iter()
                    .any(|declaration| declaration.omit_from_config_block),
                base_key: selected_base_key(&key_declarations, &module_declarations),
                host_meta,
                module_meta,
                provenance,
            },
        );
    }

    validate_base_keys(&entries)?;

    Ok(AssemblyOutcome {
        registry: ConfigSchemaRegistry { entries },
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// Packet 48 (`_48(b)`) AC-1: `counterbore_hole_bridging` is declared in
    /// `HOST_RUNTIME_KEYS` as a string-backed enum (canonical default `"none"`,
    /// object-capable), reconciles through `assemble_registry`, and seeds/resolves
    /// through `resolve_scope_stack` without a `ResolvedConfig` struct field.
    #[test]
    fn host_runtime_keys_counterbore_hole_bridging_reconciles() {
        let row = HOST_RUNTIME_KEYS
            .iter()
            .find(|row| row.key == "counterbore_hole_bridging")
            .expect("HOST_RUNTIME_KEYS must declare counterbore_hole_bridging");
        assert_eq!(row.field_type, "string");
        assert_eq!(row.scope, SCOPE_PRINT);
        assert_eq!(row.default, Some("none"));
        assert!(!row.selector);
        assert!(row.denied_scopes.is_empty(), "must be object-capable");
        assert_eq!(row.vector_scope, VectorScope::None);
        assert_eq!(
            row.meta.values,
            ["none", "partiallybridge", "sacrificiallayer"]
        );
        assert_eq!(row.meta.wire_type, Some("enum"));

        let outcome = assemble_registry(&[], &HostChannels::from_live())
            .expect("live channel registry must assemble");
        let warnings: Vec<_> = outcome
            .warnings
            .iter()
            .filter(|warning| {
                matches!(
                    warning,
                    RegistryWarning::ModuleDefaultForHostKey { key, .. }
                        if key == "counterbore_hole_bridging"
                )
            })
            .collect();
        assert!(
            warnings.is_empty(),
            "host key must not trigger ModuleDefaultForHostKey: {warnings:?}"
        );
        let entry = outcome
            .registry
            .entry("counterbore_hole_bridging")
            .expect("counterbore_hole_bridging registered");
        assert_eq!(entry.field_type, "enum");
        assert_eq!(entry.default.as_deref(), Some("none"));
        assert_eq!(
            entry.values,
            Some(vec![
                "none".to_owned(),
                "partiallybridge".to_owned(),
                "sacrificiallayer".to_owned(),
            ])
        );
        assert!(entry.denied_scopes.is_empty());
        assert_eq!(entry.vector_scope, VectorScope::None);

        // Registry default seeds `"none"`; an object-scoped override wins.
        let target = resolution::ResolutionTarget {
            object_id: "obj".to_owned(),
            ..resolution::ResolutionTarget::default()
        };
        let scoped_default = ScopedConfig::default();
        let resolved = resolve_scope_stack(
            &outcome.registry,
            &scoped_default,
            &target,
            &ExpansionContext::default(),
        )
        .expect("default resolution");
        assert_eq!(
            resolved.extensions.get("counterbore_hole_bridging"),
            Some(&ConfigValue::String("none".to_owned()))
        );

        let mut ingestor = ConfigIngestor::tolerant(&outcome.registry);
        ingestor
            .ingest_delta(
                ConfigScope::Object("obj".to_owned()),
                &HashMap::from([(
                    "counterbore_hole_bridging".to_owned(),
                    ConfigValue::String("sacrificiallayer".to_owned()),
                )]),
            )
            .expect("object override ingestion");
        let scoped = ingestor.finish().scoped;
        let resolved = resolve_scope_stack(
            &outcome.registry,
            &scoped,
            &target,
            &ExpansionContext::default(),
        )
        .expect("object override resolution");
        assert_eq!(
            resolved.extensions.get("counterbore_hole_bridging"),
            Some(&ConfigValue::String("sacrificiallayer".to_owned()))
        );
    }

    /// Packet orca-feature-gaps_45 AC-1 / AC-4: the four shell and
    /// infill-combination keys are `HOST_RUNTIME_KEYS` extension rows (no
    /// `ResolvedConfig` typed field, so the frozen `RegionMapIR` postcard
    /// layout is unchanged), reconcile through `assemble_registry`, seed their
    /// canonical defaults, and accept object-scoped overrides.
    #[test]
    fn host_runtime_keys_packet45_shell_and_combination_reconcile() {
        let rows = HOST_RUNTIME_KEYS;
        let expected = [
            ("ensure_vertical_shell_thickness", "string", "ensure_all"),
            ("extra_solid_infills", "string", ""),
            ("infill_combination", "bool", "false"),
            (
                "infill_combination_max_layer_height",
                "float_or_percent",
                "100%",
            ),
        ];
        for (key, field_type, default) in expected {
            let row = rows
                .iter()
                .find(|row| row.key == key)
                .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
            assert_eq!(row.field_type, field_type, "{key} field_type");
            assert_eq!(row.scope, SCOPE_PRINT, "{key} scope");
            assert_eq!(row.default, Some(default), "{key} default");
            assert!(!row.selector, "{key} is not a selector");
            assert!(row.denied_scopes.is_empty(), "{key} must be object-capable");
            assert_eq!(row.vector_scope, VectorScope::None, "{key} vector_scope");
            assert!(
                !ResolvedConfig::FIELD_NAMES.contains(&key),
                "{key} must stay in extensions, not a typed ResolvedConfig field"
            );
            assert!(
                !ResolvedConfig::typed_field_keys().contains(&key),
                "{key} must stay in extensions, not a typed ResolvedConfig field"
            );
        }
        let mode_row = rows
            .iter()
            .find(|row| row.key == "ensure_vertical_shell_thickness")
            .expect("ensure_vertical_shell_thickness row");
        assert_eq!(
            mode_row.meta.values,
            [
                "none",
                "ensure_critical_only",
                "ensure_moderate",
                "ensure_all"
            ]
        );
        assert_eq!(mode_row.meta.wire_type, Some("enum"));
        let height_row = rows
            .iter()
            .find(|row| row.key == "infill_combination_max_layer_height")
            .expect("infill_combination_max_layer_height row");
        assert_eq!(height_row.meta.min, Some(0.0));
        assert_eq!(height_row.meta.base_key, Some("nozzle_diameter"));

        let outcome = assemble_registry(&[], &HostChannels::from_live())
            .expect("live channel registry must assemble");
        let entry = outcome
            .registry
            .entry("ensure_vertical_shell_thickness")
            .expect("ensure_vertical_shell_thickness registered");
        assert_eq!(entry.field_type, "enum");
        assert_eq!(entry.default.as_deref(), Some("ensure_all"));
        assert_eq!(
            entry.values,
            Some(vec![
                "none".to_owned(),
                "ensure_critical_only".to_owned(),
                "ensure_moderate".to_owned(),
                "ensure_all".to_owned(),
            ])
        );
        assert!(entry.denied_scopes.is_empty());
        let combination = outcome
            .registry
            .entry("infill_combination")
            .expect("infill_combination registered");
        assert_eq!(combination.default.as_deref(), Some("false"));
        let height = outcome
            .registry
            .entry("infill_combination_max_layer_height")
            .expect("infill_combination_max_layer_height registered");
        assert_eq!(height.default.as_deref(), Some("100%"));
        assert_eq!(height.min, Some(0.0));
        assert_eq!(height.base_key.as_deref(), Some("nozzle_diameter"));

        let target = resolution::ResolutionTarget {
            object_id: "obj".to_owned(),
            ..resolution::ResolutionTarget::default()
        };
        let expansion = ExpansionContext {
            nozzle_diameter_mm: 0.4,
            ..ExpansionContext::default()
        };
        let resolved = resolve_scope_stack(
            &outcome.registry,
            &ScopedConfig::default(),
            &target,
            &expansion,
        )
        .expect("default resolution");
        assert_eq!(
            resolved.extensions.get("ensure_vertical_shell_thickness"),
            Some(&ConfigValue::String("ensure_all".to_owned()))
        );
        assert_eq!(
            resolved.extensions.get("extra_solid_infills"),
            Some(&ConfigValue::String(String::new()))
        );
        assert_eq!(
            resolved.extensions.get("infill_combination"),
            Some(&ConfigValue::Bool(false))
        );
        assert_eq!(
            resolved
                .extensions
                .get("infill_combination_max_layer_height"),
            Some(&ConfigValue::FloatOrPercent {
                value: 0.4,
                is_percent: false,
            })
        );

        let mut ingestor = ConfigIngestor::tolerant(&outcome.registry);
        ingestor
            .ingest_delta(
                ConfigScope::Object("obj".to_owned()),
                &HashMap::from([
                    (
                        "ensure_vertical_shell_thickness".to_owned(),
                        ConfigValue::String("none".to_owned()),
                    ),
                    (
                        "extra_solid_infills".to_owned(),
                        ConfigValue::String("2#2".to_owned()),
                    ),
                    ("infill_combination".to_owned(), ConfigValue::Bool(true)),
                    (
                        "infill_combination_max_layer_height".to_owned(),
                        ConfigValue::FloatOrPercent {
                            value: 0.2,
                            is_percent: false,
                        },
                    ),
                ]),
            )
            .expect("object override ingestion");
        let scoped = ingestor.finish().scoped;
        let resolved = resolve_scope_stack(&outcome.registry, &scoped, &target, &expansion)
            .expect("object override resolution");
        assert_eq!(
            resolved.extensions.get("ensure_vertical_shell_thickness"),
            Some(&ConfigValue::String("none".to_owned()))
        );
        assert_eq!(
            resolved.extensions.get("extra_solid_infills"),
            Some(&ConfigValue::String("2#2".to_owned()))
        );
        assert_eq!(
            resolved.extensions.get("infill_combination"),
            Some(&ConfigValue::Bool(true))
        );
        assert_eq!(
            resolved
                .extensions
                .get("infill_combination_max_layer_height"),
            Some(&ConfigValue::FloatOrPercent {
                value: 0.2,
                is_percent: false,
            })
        );
    }

    /// Packet orca-feature-gaps_46 AC-1: `top_shell_thickness` (default 0.6)
    /// and `bottom_shell_thickness` (default 0.0) are `HOST_RUNTIME_KEYS`
    /// extension rows (frozen `RegionMapIR` Postcard layout untouched),
    /// reconcile through `assemble_registry`, seed their canonical defaults,
    /// accept object-scoped overrides, and deny extruder/tool scopes.
    #[test]
    fn host_runtime_keys_packet46_shell_thickness_reconcile() {
        let rows = HOST_RUNTIME_KEYS;
        for (key, default) in [
            ("top_shell_thickness", "0.6"),
            ("bottom_shell_thickness", "0.0"),
        ] {
            let row = rows
                .iter()
                .find(|row| row.key == key)
                .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
            assert_eq!(row.field_type, "float", "{key} field_type");
            assert_eq!(row.scope, SCOPE_PRINT, "{key} scope");
            assert_eq!(row.default, Some(default), "{key} default");
            assert_eq!(row.meta.min, Some(0.0), "{key} min");
            assert_eq!(row.meta.max, None, "{key} max");
            assert_eq!(row.meta.unit, Some("mm"), "{key} unit");
            assert_eq!(row.meta.group, Some("Strength"), "{key} group");
            assert!(!row.selector, "{key} is not a selector");
            assert_eq!(
                row.denied_scopes,
                ["extruder", "tool"],
                "{key} must stay object/region capable and deny extruder/tool"
            );
            assert_eq!(row.vector_scope, VectorScope::None, "{key} vector_scope");
            assert!(
                !row.meta.omit_from_config_block,
                "{key} stays emitted in CONFIG_BLOCK"
            );
            assert!(
                !ResolvedConfig::FIELD_NAMES.contains(&key),
                "{key} must stay in extensions, not a typed ResolvedConfig field"
            );
            assert!(
                !ResolvedConfig::typed_field_keys().contains(&key),
                "{key} must stay in extensions, not a typed ResolvedConfig field"
            );
        }

        let outcome = assemble_registry(&[], &HostChannels::from_live())
            .expect("live channel registry must assemble");
        for (key, default) in [
            ("top_shell_thickness", 0.6),
            ("bottom_shell_thickness", 0.0),
        ] {
            let entry = outcome
                .registry
                .entry(key)
                .unwrap_or_else(|| panic!("{key} registered"));
            assert_eq!(entry.field_type, "float");
            assert_eq!(entry.min, Some(0.0));
            assert_eq!(entry.max, None);
            assert_eq!(
                entry.default.as_deref().and_then(|v| v.parse::<f64>().ok()),
                Some(default),
                "{key} registry default"
            );
            assert_eq!(
                entry.denied_scopes,
                ["extruder", "tool"],
                "{key} registry denied_scopes"
            );
        }

        let target = resolution::ResolutionTarget {
            object_id: "obj".to_owned(),
            ..resolution::ResolutionTarget::default()
        };
        let resolved = resolve_scope_stack(
            &outcome.registry,
            &ScopedConfig::default(),
            &target,
            &ExpansionContext::default(),
        )
        .expect("default resolution");
        assert_eq!(
            resolved.extensions.get("top_shell_thickness"),
            Some(&ConfigValue::Float(0.6))
        );
        assert_eq!(
            resolved.extensions.get("bottom_shell_thickness"),
            Some(&ConfigValue::Float(0.0))
        );
        assert_eq!(resolved.top_shell_thickness(), 0.6);
        assert_eq!(resolved.bottom_shell_thickness(), 0.0);

        let mut ingestor = ConfigIngestor::tolerant(&outcome.registry);
        ingestor
            .ingest_delta(
                ConfigScope::Object("obj".to_owned()),
                &HashMap::from([
                    ("top_shell_thickness".to_owned(), ConfigValue::Float(1.2)),
                    ("bottom_shell_thickness".to_owned(), ConfigValue::Float(0.4)),
                ]),
            )
            .expect("object override ingestion");
        let scoped = ingestor.finish().scoped;
        let resolved = resolve_scope_stack(
            &outcome.registry,
            &scoped,
            &target,
            &ExpansionContext::default(),
        )
        .expect("object override resolution");
        assert_eq!(resolved.top_shell_thickness(), 1.2);
        assert_eq!(resolved.bottom_shell_thickness(), 0.4);

        let scoped_target = resolution::ResolutionTarget {
            object_id: "obj".to_owned(),
            tool_index: Some(0),
            extruder_index: Some(1),
            ..resolution::ResolutionTarget::default()
        };
        for scope in [ConfigScope::Extruder(1), ConfigScope::Tool(0)] {
            let denied = ScopedConfig {
                deltas: std::collections::BTreeMap::from([(
                    scope.clone(),
                    ScopeDelta {
                        values: std::collections::BTreeMap::from([(
                            "top_shell_thickness".to_owned(),
                            ConfigValue::Float(1.2),
                        )]),
                    },
                )]),
                ..Default::default()
            };
            let error = resolve_scope_stack(
                &outcome.registry,
                &denied,
                &scoped_target,
                &ExpansionContext::default(),
            )
            .expect_err("top_shell_thickness must deny extruder and tool scopes");
            assert!(
                matches!(
                    error,
                    ResolutionError::ScopeDenied { ref key, .. } if key == "top_shell_thickness"
                ),
                "expected ScopeDenied naming top_shell_thickness, got {error:?}"
            );
        }
    }
}
