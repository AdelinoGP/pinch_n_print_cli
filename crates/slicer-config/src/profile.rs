// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/PresetBundle.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Frontend-neutral PnP profiles, inheritance, diffing, and deterministic layering.
//!
//! The canonical document is `.pnp-profile.json` with `schema_version = "1.0.0"`.
//! This module is deliberately in-memory: it performs no filesystem or process I/O
//! and is suitable for native and `wasm32` frontends.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use slicer_ir::ConfigValue;

use crate::{
    resolve_scope_stack, ConfigSchemaRegistry, ExpansionContext, ResolutionTarget, ScopedConfig,
};

mod orca;

pub use orca::{
    import_orca_profile, import_orca_profile_chain, import_orca_profile_value,
    import_orca_profile_with_parents,
};

#[cfg(feature = "starter-profiles")]
mod starter;
#[cfg(feature = "starter-profiles")]
pub use starter::{starter_profiles, starter_profiles_json, STARTER_PROFILES_JSON};

/// Canonical PnP profile schema version.
pub const PNP_PROFILE_SCHEMA_VERSION: &str = "1.0.0";
/// Maximum number of single-parent inheritance edges followed by the resolver.
pub const MAX_PROFILE_INHERITANCE_DEPTH: usize = 16;

/// Typed settings or preserved values keyed by canonical snake_case config key.
pub type ProfileSettings = BTreeMap<String, Value>;

fn default_schema_version() -> String {
    PNP_PROFILE_SCHEMA_VERSION.to_owned()
}

/// The preset family a profile belongs to.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum ProfileKind {
    /// Machine and physical-extruder settings.
    Printer,
    /// Material and logical-tool settings.
    Filament,
    /// Print-process settings.
    #[default]
    Process,
}

impl ProfileKind {
    /// Return the canonical lowercase wire spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Printer => "printer",
            Self::Filament => "filament",
            Self::Process => "process",
        }
    }
}

impl fmt::Display for ProfileKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl FromStr for ProfileKind {
    type Err = ProfileError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "printer" | "machine" => Ok(Self::Printer),
            "filament" => Ok(Self::Filament),
            "process" | "print" => Ok(Self::Process),
            _ => Err(ProfileError::InvalidProfile(format!(
                "unknown profile kind {value:?}"
            ))),
        }
    }
}

/// A compatibility predicate preserved in its frontend-neutral JSON form.
///
/// Native profiles commonly use an array of profile IDs/names. Orca expression
/// strings and structured predicates are retained verbatim rather than being
/// evaluated with frontend-specific placeholder rules.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CompatibilityPredicate(pub Value);

impl CompatibilityPredicate {
    /// Build a predicate from profile IDs or names.
    #[must_use]
    pub fn from_names<I, S>(names: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self(Value::Array(
            names
                .into_iter()
                .map(|name| Value::String(name.into()))
                .collect(),
        ))
    }

    /// Return the wrapped JSON predicate.
    #[must_use]
    pub fn as_json(&self) -> &Value {
        &self.0
    }
}

impl From<Value> for CompatibilityPredicate {
    fn from(value: Value) -> Self {
        Self(value)
    }
}

/// One canonical `.pnp-profile.json` document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PnpProfile {
    /// Schema version; version `1.0.0` is the only version this engine resolves.
    #[serde(default = "default_schema_version")]
    pub schema_version: String,
    /// Stable, unique profile identifier.
    pub id: String,
    /// Human-readable profile name.
    pub name: String,
    /// Preset family, which also partitions inheritance lookup.
    pub kind: ProfileKind,
    /// Optional single parent ID or same-kind profile name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inherits: Option<String>,
    /// Optional printer compatibility predicate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compatible_printers: Option<CompatibilityPredicate>,
    /// Optional filament compatibility predicate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compatible_filaments: Option<CompatibilityPredicate>,
    /// Typed settings authored by this profile or inherited during resolution.
    #[serde(default)]
    pub settings: ProfileSettings,
    /// Settings belonging to absent modules or otherwise absent from the active
    /// registry. These round-trip verbatim and never enter slicing resolution.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub unknown_settings: ProfileSettings,
    /// Unrecognized top-level extension fields, preserved verbatim on round-trip.
    #[serde(default, flatten, skip_serializing_if = "BTreeMap::is_empty")]
    pub additional_fields: BTreeMap<String, Value>,
}

impl Default for PnpProfile {
    fn default() -> Self {
        Self {
            schema_version: default_schema_version(),
            id: String::new(),
            name: String::new(),
            kind: ProfileKind::Process,
            inherits: None,
            compatible_printers: None,
            compatible_filaments: None,
            settings: BTreeMap::new(),
            unknown_settings: BTreeMap::new(),
            additional_fields: BTreeMap::new(),
        }
    }
}

impl PnpProfile {
    /// Construct a profile with the canonical schema version and no parent.
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        kind: ProfileKind,
        settings: ProfileSettings,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            kind,
            settings,
            ..Self::default()
        }
    }

    /// Validate identity, schema version, and parent spelling.
    pub fn validate(&self) -> Result<(), ProfileError> {
        if self.schema_version != PNP_PROFILE_SCHEMA_VERSION {
            return Err(ProfileError::InvalidProfile(format!(
                "profile '{}' has unsupported schema_version {:?}; expected {:?}",
                self.id, self.schema_version, PNP_PROFILE_SCHEMA_VERSION
            )));
        }
        if self.id.trim().is_empty() {
            return Err(ProfileError::InvalidProfile(
                "profile id must not be empty".to_owned(),
            ));
        }
        if self.name.trim().is_empty() {
            return Err(ProfileError::InvalidProfile(format!(
                "profile '{}' name must not be empty",
                self.id
            )));
        }
        if self.inherits.as_deref().is_some_and(str::is_empty) {
            return Err(ProfileError::InvalidProfile(format!(
                "profile '{}' has an empty inherits value",
                self.id
            )));
        }
        Ok(())
    }
}

/// Failures produced while parsing, resolving, validating, or layering profiles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileError {
    /// Input bytes were not valid JSON.
    InvalidJson(String),
    /// A profile document or operation argument was invalid.
    InvalidProfile(String),
    /// Two profiles in one registry used the same ID.
    DuplicateProfile(String),
    /// A requested root profile was not present.
    ProfileNotFound(String),
    /// An inheritance parent was not present in the same-kind registry.
    ParentMissing {
        /// Child requesting the absent parent.
        profile_id: String,
        /// Parent ID or name that could not be found.
        parent_id: String,
    },
    /// An inheritance cycle was found.
    Cycle {
        /// Cycle path in deterministic traversal order.
        chain: Vec<String>,
    },
    /// The inheritance chain exceeded [`MAX_PROFILE_INHERITANCE_DEPTH`].
    MaxDepthExceeded {
        /// Profile at which the guard fired.
        profile_id: String,
        /// Configured maximum edge count.
        max_depth: usize,
    },
    /// A parent belonged to a different preset family.
    KindMismatch {
        /// Child or requested profile ID.
        profile_id: String,
        /// Required preset family.
        expected: ProfileKind,
        /// Actual preset family.
        actual: ProfileKind,
    },
    /// Strict validation found keys absent from the active registry.
    UnknownSettings {
        /// Sorted unrecognized keys.
        keys: Vec<String>,
    },
    /// Registry-backed default or scoped resolution failed.
    Resolution(String),
}

impl ProfileError {
    /// Stable machine-readable error code used by frontend transports.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::InvalidJson(_) => "profile_invalid_json",
            Self::InvalidProfile(_) => "profile_invalid",
            Self::DuplicateProfile(_) => "profile_duplicate",
            Self::ProfileNotFound(_) => "profile_not_found",
            Self::ParentMissing { .. } => "profile_parent_missing",
            Self::Cycle { .. } => "profile_inheritance_cycle",
            Self::MaxDepthExceeded { .. } => "profile_max_depth",
            Self::KindMismatch { .. } => "profile_kind_mismatch",
            Self::UnknownSettings { .. } => "profile_unknown_settings",
            Self::Resolution(_) => "profile_resolution",
        }
    }
}

impl fmt::Display for ProfileError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidJson(message) => write!(formatter, "invalid profile JSON: {message}"),
            Self::InvalidProfile(message) => formatter.write_str(message),
            Self::DuplicateProfile(id) => write!(formatter, "duplicate profile id '{id}'"),
            Self::ProfileNotFound(id) => write!(formatter, "profile '{id}' was not found"),
            Self::ParentMissing {
                profile_id,
                parent_id,
            } => write!(
                formatter,
                "profile '{profile_id}' inherits missing parent '{parent_id}'"
            ),
            Self::Cycle { chain } => write!(
                formatter,
                "profile inheritance cycle detected: {}",
                chain.join(" -> ")
            ),
            Self::MaxDepthExceeded {
                profile_id,
                max_depth,
            } => write!(
                formatter,
                "profile '{profile_id}' exceeds maximum inheritance depth {max_depth}"
            ),
            Self::KindMismatch {
                profile_id,
                expected,
                actual,
            } => write!(
                formatter,
                "profile '{profile_id}' has kind '{actual}', expected '{expected}'"
            ),
            Self::UnknownSettings { keys } => {
                write!(formatter, "unknown profile settings: {}", keys.join(", "))
            }
            Self::Resolution(message) => write!(formatter, "profile resolution failed: {message}"),
        }
    }
}

impl std::error::Error for ProfileError {}

impl From<serde_json::Error> for ProfileError {
    fn from(error: serde_json::Error) -> Self {
        Self::InvalidJson(error.to_string())
    }
}

/// Deterministic profile storage keyed by stable profile ID.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PnpProfileRegistry {
    profiles: BTreeMap<String, PnpProfile>,
}

impl PnpProfileRegistry {
    /// Build a registry, rejecting invalid documents and duplicate IDs.
    pub fn from_profiles(
        profiles: impl IntoIterator<Item = PnpProfile>,
    ) -> Result<Self, ProfileError> {
        let mut registry = Self::default();
        for profile in profiles {
            profile.validate()?;
            if registry.profiles.contains_key(&profile.id) {
                return Err(ProfileError::DuplicateProfile(profile.id));
            }
            registry.profiles.insert(profile.id.clone(), profile);
        }
        Ok(registry)
    }

    /// Insert or replace a profile, returning the previous document with its ID.
    ///
    /// Call [`PnpProfile::validate`] before insertion when accepting untrusted input.
    pub fn insert(&mut self, profile: PnpProfile) -> Option<PnpProfile> {
        self.profiles.insert(profile.id.clone(), profile)
    }

    /// Look up a profile by ID.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&PnpProfile> {
        self.profiles.get(id)
    }

    /// Iterate over profiles in stable ID order.
    pub fn values(&self) -> impl Iterator<Item = &PnpProfile> {
        self.profiles.values()
    }

    /// Return the number of stored profiles.
    #[must_use]
    pub fn len(&self) -> usize {
        self.profiles.len()
    }

    /// Return whether no profiles are stored.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.profiles.is_empty()
    }

    /// Resolve a profile's complete single-parent inheritance chain.
    pub fn resolve(&self, id_or_name: &str) -> Result<PnpProfile, ProfileError> {
        self.resolve_inner(id_or_name, None, &mut Vec::new(), 0)
    }

    fn find(
        &self,
        id_or_name: &str,
        expected_kind: Option<ProfileKind>,
    ) -> Result<Option<&PnpProfile>, ProfileError> {
        if let Some(profile) = self.profiles.get(id_or_name) {
            if let Some(expected) = expected_kind {
                if profile.kind != expected {
                    return Err(ProfileError::KindMismatch {
                        profile_id: profile.id.clone(),
                        expected,
                        actual: profile.kind,
                    });
                }
            }
            return Ok(Some(profile));
        }
        Ok(self.profiles.values().find(|profile| {
            profile.name == id_or_name
                && expected_kind.is_none_or(|expected| profile.kind == expected)
        }))
    }

    fn resolve_inner(
        &self,
        id_or_name: &str,
        expected_kind: Option<ProfileKind>,
        stack: &mut Vec<String>,
        depth: usize,
    ) -> Result<PnpProfile, ProfileError> {
        let Some(profile) = self.find(id_or_name, expected_kind)? else {
            return Err(match stack.last() {
                Some(profile_id) => ProfileError::ParentMissing {
                    profile_id: profile_id.clone(),
                    parent_id: id_or_name.to_owned(),
                },
                None => ProfileError::ProfileNotFound(id_or_name.to_owned()),
            });
        };
        if stack.iter().any(|id| id == &profile.id) {
            let mut chain = stack.clone();
            chain.push(profile.id.clone());
            return Err(ProfileError::Cycle { chain });
        }
        if depth > MAX_PROFILE_INHERITANCE_DEPTH {
            return Err(ProfileError::MaxDepthExceeded {
                profile_id: profile.id.clone(),
                max_depth: MAX_PROFILE_INHERITANCE_DEPTH,
            });
        }

        stack.push(profile.id.clone());
        let resolved = if let Some(parent) = profile.inherits.as_deref() {
            let mut base = self.resolve_inner(parent, Some(profile.kind), stack, depth + 1)?;
            overlay_profile(&mut base, profile);
            base
        } else {
            profile.clone()
        };
        stack.pop();
        Ok(resolved)
    }
}

fn overlay_profile(base: &mut PnpProfile, child: &PnpProfile) {
    base.settings.extend(child.settings.clone());
    base.unknown_settings.extend(child.unknown_settings.clone());
    base.additional_fields
        .extend(child.additional_fields.clone());
    base.schema_version = child.schema_version.clone();
    base.id = child.id.clone();
    base.name = child.name.clone();
    base.kind = child.kind;
    base.inherits = None;
    if child.compatible_printers.is_some() {
        base.compatible_printers = child.compatible_printers.clone();
    }
    if child.compatible_filaments.is_some() {
        base.compatible_filaments = child.compatible_filaments.clone();
    }
}

/// Resolve one profile from a slice, looking parents up by ID or same-kind name.
pub fn resolve_profile(
    profiles: &[PnpProfile],
    id_or_name: &str,
) -> Result<PnpProfile, ProfileError> {
    PnpProfileRegistry::from_profiles(profiles.iter().cloned())?.resolve(id_or_name)
}

/// Resolve a child against already parsed parent profiles.
pub fn resolve_profile_chain(
    profile: &PnpProfile,
    parents: &[PnpProfile],
) -> Result<PnpProfile, ProfileError> {
    let mut profiles = parents.to_vec();
    profiles.push(profile.clone());
    resolve_profile(&profiles, &profile.id)
}

/// Severity attached to a non-fatal or strict profile diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProfileDiagnosticSeverity {
    /// The profile remains usable and unknown values are preserved.
    Warning,
    /// Strict validation rejected the profile.
    Error,
}

/// One structured profile diagnostic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileDiagnostic {
    /// Stable machine-readable diagnostic code.
    pub code: String,
    /// Diagnostic severity.
    pub severity: ProfileDiagnosticSeverity,
    /// Human-readable explanation.
    pub message: String,
    /// Config key associated with the diagnostic, when applicable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

impl ProfileDiagnostic {
    fn unknown_key(key: &str) -> Self {
        Self {
            code: "unknown_setting".to_owned(),
            severity: ProfileDiagnosticSeverity::Warning,
            message: format!(
                "profile setting '{key}' is absent from the active module catalog; preserving it and ignoring it during slicing"
            ),
            key: Some(key.to_owned()),
        }
    }
}

/// Result of registry-aware profile validation.
#[derive(Debug, Clone, PartialEq)]
pub struct ProfileValidation {
    /// Profile with unrecognized settings partitioned into `unknown_settings`.
    pub profile: PnpProfile,
    /// Non-fatal preservation diagnostics in stable key order.
    pub diagnostics: Vec<ProfileDiagnostic>,
}

/// Partition unknown settings, preserving them verbatim and warning non-fatally.
///
/// With `strict = true`, any unrecognized key instead returns
/// [`ProfileError::UnknownSettings`]. A preserved key whose module is now
/// registered becomes a live setting unless `settings` already supplies that
/// key; live values win and the stale preservation carrier is dropped.
pub fn validate_profile(
    profile: &PnpProfile,
    registry: &ConfigSchemaRegistry,
    strict: bool,
) -> Result<ProfileValidation, ProfileError> {
    profile.validate()?;
    let (settings, unknown_settings, diagnostics) = partition_settings(
        &profile.settings,
        &profile.unknown_settings,
        registry,
        strict,
    )?;
    let mut validated = profile.clone();
    validated.settings = settings;
    validated.unknown_settings = unknown_settings;
    Ok(ProfileValidation {
        profile: validated,
        diagnostics,
    })
}

fn registry_contains(registry: &ConfigSchemaRegistry, key: &str) -> bool {
    if registry.entry(key).is_some() {
        return true;
    }
    key.rsplit_once(':')
        .is_some_and(|(base, _)| registry.entry(&format!("{base}:*")).is_some())
}

fn partition_settings(
    settings: &ProfileSettings,
    preserved: &ProfileSettings,
    registry: &ConfigSchemaRegistry,
    strict: bool,
) -> Result<(ProfileSettings, ProfileSettings, Vec<ProfileDiagnostic>), ProfileError> {
    let mut known = ProfileSettings::new();
    let mut unknown = ProfileSettings::new();
    let mut unknown_keys = BTreeSet::new();
    for (key, value) in settings {
        if registry_contains(registry, key) {
            known.insert(key.clone(), value.clone());
        } else {
            unknown_keys.insert(key.clone());
            unknown.insert(key.clone(), value.clone());
        }
    }
    for (key, value) in preserved {
        if registry_contains(registry, key) {
            known.entry(key.clone()).or_insert(value.clone());
        } else {
            unknown_keys.insert(key.clone());
            unknown.entry(key.clone()).or_insert(value.clone());
        }
    }
    if strict && !unknown_keys.is_empty() {
        return Err(ProfileError::UnknownSettings {
            keys: unknown_keys.into_iter().collect(),
        });
    }
    let diagnostics = unknown_keys
        .into_iter()
        .map(|key| ProfileDiagnostic::unknown_key(&key))
        .collect();
    Ok((known, unknown, diagnostics))
}

/// One changed value in a [`ProfileDiff`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileValueChange {
    /// Value in the base profile.
    pub base: Value,
    /// Value in the current profile.
    pub current: Value,
}

/// Deterministic difference between a current profile and its base.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProfileDiff {
    /// Keys present only in the current profile.
    pub added: ProfileSettings,
    /// Keys present only in the base profile, with their base values.
    pub removed: ProfileSettings,
    /// Keys present in both profiles with unequal JSON values.
    pub changed: BTreeMap<String, ProfileValueChange>,
}

impl ProfileDiff {
    /// Return whether the two profiles have identical combined settings.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && self.changed.is_empty()
    }
}

/// Diff current settings against base settings, including preserved unknown keys.
///
/// A key present in both `settings` and `unknown_settings` uses the live
/// `settings` value, matching the round-trip rule that live values win.
#[must_use]
pub fn diff_profiles(current: &PnpProfile, base: &PnpProfile) -> ProfileDiff {
    let current_values = combined_settings(current);
    let base_values = combined_settings(base);
    let mut diff = ProfileDiff::default();
    for (key, value) in &current_values {
        match base_values.get(key) {
            None => {
                diff.added.insert(key.clone(), value.clone());
            }
            Some(base_value) if base_value != value => {
                diff.changed.insert(
                    key.clone(),
                    ProfileValueChange {
                        base: base_value.clone(),
                        current: value.clone(),
                    },
                );
            }
            Some(_) => {}
        }
    }
    for (key, value) in &base_values {
        if !current_values.contains_key(key) {
            diff.removed.insert(key.clone(), value.clone());
        }
    }
    diff
}

fn combined_settings(profile: &PnpProfile) -> ProfileSettings {
    let mut values = profile.unknown_settings.clone();
    values.extend(profile.settings.clone());
    values
}

/// One half-open world-Z layer-range override.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LayerRangeOverride {
    /// Object identifier, or empty when the range applies to the selected object.
    #[serde(default)]
    pub object_id: String,
    /// Inclusive lower world-Z bound in millimetres.
    pub min_z: f64,
    /// Exclusive upper world-Z bound in millimetres.
    pub max_z: f64,
    /// Stable source-order tie breaker.
    #[serde(default)]
    pub source_index: u32,
    /// Settings applied when this range covers the requested layer top.
    #[serde(default)]
    pub settings: ProfileSettings,
}

impl LayerRangeOverride {
    /// Return whether `layer_top_z` lies in the half-open `[min_z, max_z)` range.
    #[must_use]
    pub fn covers(&self, layer_top_z: f64) -> bool {
        self.min_z <= layer_top_z && layer_top_z < self.max_z
    }
}

/// Project/request and spatial overrides applied above the three profile kinds.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProfileOverrides {
    /// Project-wide settings.
    #[serde(default)]
    pub project: ProfileSettings,
    /// Request-wide settings, applied after project settings at the same tier.
    #[serde(default)]
    pub request: ProfileSettings,
    /// Per-object settings keyed by object ID.
    #[serde(default)]
    pub per_object: BTreeMap<String, ProfileSettings>,
    /// Modifier-volume settings keyed by modifier ID.
    #[serde(default)]
    pub modifier_volumes: BTreeMap<String, ProfileSettings>,
    /// Layer-range overrides in authored order.
    #[serde(default)]
    pub layer_ranges: Vec<LayerRangeOverride>,
    /// Selected object for per-object, modifier, and layer-range projection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object_id: Option<String>,
    /// Selected modifier IDs in ascending precedence order. Empty selects all
    /// modifier volumes in lexical ID order.
    #[serde(default)]
    pub modifier_ids: Vec<String>,
    /// Selected layer top in world-Z millimetres. `None` applies no layer range.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer_top_z: Option<f64>,
}

/// One input to deterministic profile layering.
#[derive(Debug, Clone, PartialEq)]
pub enum ProfileLayer {
    /// Lowest-precedence registry defaults.
    RegistryDefaults(ProfileSettings),
    /// Resolved printer profile.
    Printer(PnpProfile),
    /// Resolved filament profile for one zero-based logical tool.
    Filament {
        /// Zero-based logical tool index.
        tool_index: u32,
        /// Resolved filament profile.
        profile: PnpProfile,
    },
    /// Resolved process profile.
    Process(PnpProfile),
    /// Project-wide overrides.
    Project(ProfileSettings),
    /// Request overrides, after project overrides.
    Request(ProfileSettings),
    /// Per-object overrides.
    PerObject {
        /// Object identifier used as a diagnostic label.
        object_id: String,
        /// Object settings.
        settings: ProfileSettings,
    },
    /// Modifier-volume overrides.
    ModifierVolume {
        /// Containing object identifier.
        object_id: String,
        /// Modifier identifier.
        modifier_id: String,
        /// Modifier settings.
        settings: ProfileSettings,
    },
    /// Highest-precedence layer-range override.
    LayerRange(LayerRangeOverride),
}

impl ProfileLayer {
    fn rank(&self) -> u8 {
        match self {
            Self::RegistryDefaults(_) => 0,
            Self::Printer(_) => 1,
            Self::Filament { .. } => 2,
            Self::Process(_) => 3,
            Self::Project(_) => 4,
            Self::Request(_) => 5,
            Self::PerObject { .. } => 6,
            Self::ModifierVolume { .. } => 7,
            Self::LayerRange(_) => 8,
        }
    }

    fn tool_index(&self) -> u32 {
        match self {
            Self::Filament { tool_index, .. } => *tool_index,
            _ => 0,
        }
    }

    fn label(&self) -> String {
        match self {
            Self::RegistryDefaults(_) => "registry_defaults".to_owned(),
            Self::Printer(profile) => format!("printer:{}", profile.id),
            Self::Filament {
                tool_index,
                profile,
            } => {
                format!("filament:{tool_index}:{}", profile.id)
            }
            Self::Process(profile) => format!("process:{}", profile.id),
            Self::Project(_) => "project".to_owned(),
            Self::Request(_) => "request".to_owned(),
            Self::PerObject { object_id, .. } => format!("object:{object_id}"),
            Self::ModifierVolume {
                object_id,
                modifier_id,
                ..
            } => format!("modifier:{object_id}:{modifier_id}"),
            Self::LayerRange(range) => format!(
                "layer_range:{}:{}:{}",
                range.object_id, range.min_z, range.max_z
            ),
        }
    }

    fn kind(&self) -> Option<ProfileKind> {
        match self {
            Self::Printer(profile) => Some(profile.kind),
            Self::Filament { profile, .. } => Some(profile.kind),
            Self::Process(profile) => Some(profile.kind),
            _ => None,
        }
    }

    fn expected_kind(&self) -> Option<ProfileKind> {
        match self {
            Self::Printer(_) => Some(ProfileKind::Printer),
            Self::Filament { .. } => Some(ProfileKind::Filament),
            Self::Process(_) => Some(ProfileKind::Process),
            _ => None,
        }
    }

    fn profile(&self) -> Option<&PnpProfile> {
        match self {
            Self::Printer(profile) | Self::Process(profile) => Some(profile),
            Self::Filament { profile, .. } => Some(profile),
            _ => None,
        }
    }
}

/// Effective settings for one logical tool.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ToolProfileResolution {
    /// Registry-known effective settings for this tool.
    pub settings: ProfileSettings,
    /// Preserved settings ignored during slicing for this tool.
    pub unknown_settings: ProfileSettings,
}

/// Fully layered profile output.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ResolvedProfile {
    /// Effective global settings, using filament tool zero when one is present.
    pub settings: ProfileSettings,
    /// All preserved unknown settings in canonical layer order.
    pub unknown_settings: ProfileSettings,
    /// Effective settings for every tool referenced by a filament layer.
    pub per_tool: BTreeMap<u32, ToolProfileResolution>,
    /// Non-fatal unknown-key diagnostics.
    pub diagnostics: Vec<ProfileDiagnostic>,
    /// Applied layer labels in canonical precedence order.
    pub applied_layers: Vec<String>,
}

#[derive(Debug, Clone)]
struct PreparedLayer {
    label: String,
    filament_tool: Option<u32>,
    settings: ProfileSettings,
    unknown_settings: ProfileSettings,
}

/// Layer profiles in the canonical precedence order, independent of input order.
///
/// The order is `registry defaults → printer → filament(s) → process → project
/// → request → per-object → modifier volume → layer-range`. Filament vectors are
/// projected per zero-based tool; the global projection uses tool zero. Known
/// JSON `null` values unset a lower-precedence value, while unknown values,
/// including nulls, are preserved verbatim.
pub fn layer_profiles(
    registry: Option<&ConfigSchemaRegistry>,
    layers: &[ProfileLayer],
    strict: bool,
) -> Result<ResolvedProfile, ProfileError> {
    if strict && registry.is_none() {
        return Err(ProfileError::InvalidProfile(
            "strict profile validation requires a config schema registry".to_owned(),
        ));
    }
    let mut ordered = layers.to_vec();
    ordered.sort_by_key(|layer| (layer.rank(), layer.tool_index()));

    let mut prepared = Vec::with_capacity(ordered.len());
    let mut diagnostics = Vec::new();
    for layer in &ordered {
        if let (Some(actual), Some(expected)) = (layer.kind(), layer.expected_kind()) {
            if actual != expected {
                let profile = layer.profile().expect("kind implies profile");
                return Err(ProfileError::KindMismatch {
                    profile_id: profile.id.clone(),
                    expected,
                    actual,
                });
            }
        }
        let (settings, unknown_settings, mut layer_diagnostics) = match layer {
            ProfileLayer::Printer(profile)
            | ProfileLayer::Filament { profile, .. }
            | ProfileLayer::Process(profile) => {
                if profile.inherits.is_some() {
                    return Err(ProfileError::InvalidProfile(format!(
                        "layer profile '{}' must be inheritance-resolved before layering",
                        profile.id
                    )));
                }
                if let Some(registry) = registry {
                    let validated = validate_profile(profile, registry, strict)?;
                    (
                        validated.profile.settings,
                        validated.profile.unknown_settings,
                        validated.diagnostics,
                    )
                } else {
                    profile.validate()?;
                    (
                        profile.settings.clone(),
                        profile.unknown_settings.clone(),
                        profile
                            .unknown_settings
                            .keys()
                            .map(|key| ProfileDiagnostic::unknown_key(key))
                            .collect(),
                    )
                }
            }
            ProfileLayer::RegistryDefaults(settings)
            | ProfileLayer::Project(settings)
            | ProfileLayer::Request(settings) => {
                partition_optional_registry(settings, registry, strict)?
            }
            ProfileLayer::PerObject { settings, .. }
            | ProfileLayer::ModifierVolume { settings, .. } => {
                partition_optional_registry(settings, registry, strict)?
            }
            ProfileLayer::LayerRange(range) => {
                partition_optional_registry(&range.settings, registry, strict)?
            }
        };
        diagnostics.append(&mut layer_diagnostics);
        prepared.push(PreparedLayer {
            label: layer.label(),
            filament_tool: match layer {
                ProfileLayer::Filament { tool_index, .. } => Some(*tool_index),
                _ => None,
            },
            settings,
            unknown_settings,
        });
    }

    let (settings, _) = fold_prepared(&prepared, None, true);
    let mut unknown_settings = ProfileSettings::new();
    for layer in &prepared {
        merge_unknown(&mut unknown_settings, &layer.unknown_settings);
    }
    let tool_indices: BTreeSet<u32> = prepared
        .iter()
        .filter_map(|layer| layer.filament_tool)
        .collect();
    let mut per_tool = BTreeMap::new();
    for tool_index in tool_indices {
        let (tool_settings, tool_unknown) = fold_prepared(&prepared, Some(tool_index), false);
        per_tool.insert(
            tool_index,
            ToolProfileResolution {
                settings: tool_settings,
                unknown_settings: tool_unknown,
            },
        );
    }
    Ok(ResolvedProfile {
        settings,
        unknown_settings,
        per_tool,
        diagnostics,
        applied_layers: prepared.into_iter().map(|layer| layer.label).collect(),
    })
}

fn partition_optional_registry(
    settings: &ProfileSettings,
    registry: Option<&ConfigSchemaRegistry>,
    strict: bool,
) -> Result<(ProfileSettings, ProfileSettings, Vec<ProfileDiagnostic>), ProfileError> {
    if let Some(registry) = registry {
        partition_settings(settings, &ProfileSettings::new(), registry, strict)
    } else {
        Ok((settings.clone(), ProfileSettings::new(), Vec::new()))
    }
}

fn fold_prepared(
    layers: &[PreparedLayer],
    tool_index: Option<u32>,
    global: bool,
) -> (ProfileSettings, ProfileSettings) {
    let mut settings = ProfileSettings::new();
    let mut unknown = ProfileSettings::new();
    for layer in layers {
        if let Some(filament_tool) = layer.filament_tool {
            if global {
                if filament_tool != 0 {
                    continue;
                }
            } else if Some(filament_tool) != tool_index {
                continue;
            }
        }
        merge_known(&mut settings, &layer.settings);
        merge_unknown(&mut unknown, &layer.unknown_settings);
    }
    (settings, unknown)
}

fn merge_known(target: &mut ProfileSettings, source: &ProfileSettings) {
    for (key, value) in source {
        if value.is_null() {
            target.remove(key);
        } else {
            target.insert(key.clone(), value.clone());
        }
    }
}

fn merge_unknown(target: &mut ProfileSettings, source: &ProfileSettings) {
    target.extend(source.clone());
}

/// Resolve registry defaults, profile inheritance, and all canonical layers.
///
/// Filament IDs are ordered by zero-based tool index. Spatial overrides are
/// projected using [`ProfileOverrides`]' object, modifier, and layer-top selectors.
pub fn resolve_profile_stack(
    registry: Option<&ConfigSchemaRegistry>,
    profiles: &PnpProfileRegistry,
    printer: Option<&str>,
    filaments: &[String],
    process: Option<&str>,
    overrides: &ProfileOverrides,
    strict: bool,
) -> Result<ResolvedProfile, ProfileError> {
    let mut layers = Vec::new();
    if let Some(registry) = registry {
        layers.push(ProfileLayer::RegistryDefaults(registry_defaults(registry)?));
    }
    if let Some(printer) = printer {
        layers.push(ProfileLayer::Printer(profiles.resolve(printer)?));
    }
    for (index, filament) in filaments.iter().enumerate() {
        let tool_index = u32::try_from(index).map_err(|_| {
            ProfileError::InvalidProfile("too many filament tools for a u32 index".to_owned())
        })?;
        layers.push(ProfileLayer::Filament {
            tool_index,
            profile: profiles.resolve(filament)?,
        });
    }
    if let Some(process) = process {
        layers.push(ProfileLayer::Process(profiles.resolve(process)?));
    }
    layers.push(ProfileLayer::Project(overrides.project.clone()));
    layers.push(ProfileLayer::Request(overrides.request.clone()));

    if let Some(object_id) = overrides.object_id.as_deref() {
        if let Some(settings) = overrides.per_object.get(object_id) {
            layers.push(ProfileLayer::PerObject {
                object_id: object_id.to_owned(),
                settings: settings.clone(),
            });
        }
    }

    if overrides.modifier_ids.is_empty() {
        for (modifier_id, settings) in &overrides.modifier_volumes {
            layers.push(ProfileLayer::ModifierVolume {
                object_id: overrides.object_id.clone().unwrap_or_default(),
                modifier_id: modifier_id.clone(),
                settings: settings.clone(),
            });
        }
    } else {
        for modifier_id in &overrides.modifier_ids {
            if let Some(settings) = overrides.modifier_volumes.get(modifier_id) {
                layers.push(ProfileLayer::ModifierVolume {
                    object_id: overrides.object_id.clone().unwrap_or_default(),
                    modifier_id: modifier_id.clone(),
                    settings: settings.clone(),
                });
            }
        }
    }

    let mut ranges: Vec<LayerRangeOverride> =
        overrides
            .layer_ranges
            .iter()
            .filter(|range| {
                overrides.object_id.as_deref().is_none_or(|object_id| {
                    range.object_id.is_empty() || range.object_id == object_id
                }) && overrides
                    .layer_top_z
                    .is_some_and(|layer_top_z| range.covers(layer_top_z))
            })
            .cloned()
            .collect();
    ranges.sort_by(|left, right| {
        left.min_z
            .total_cmp(&right.min_z)
            .then_with(|| left.max_z.total_cmp(&right.max_z))
            .then_with(|| left.source_index.cmp(&right.source_index))
    });
    layers.extend(ranges.into_iter().map(ProfileLayer::LayerRange));

    layer_profiles(registry, &layers, strict)
}

fn registry_defaults(registry: &ConfigSchemaRegistry) -> Result<ProfileSettings, ProfileError> {
    let expansion = ExpansionContext {
        nozzle_diameter_mm: 0.4,
        tool_bases: BTreeMap::new(),
        extruder_bases: BTreeMap::new(),
    };
    let resolved = resolve_scope_stack(
        registry,
        &ScopedConfig::default(),
        &ResolutionTarget::default(),
        &expansion,
    )
    .map_err(|error| ProfileError::Resolution(error.to_string()))?;
    Ok(resolved
        .to_config_map()
        .into_iter()
        .map(|(key, value)| (key, config_value_to_json(&value)))
        .collect())
}

fn config_value_to_json(value: &ConfigValue) -> Value {
    match value {
        ConfigValue::Bool(flag) => Value::Bool(*flag),
        ConfigValue::Int(integer) => Value::from(*integer),
        ConfigValue::Float(float) => serde_json::Number::from_f64(*float)
            .map(Value::Number)
            .unwrap_or(Value::Null),
        ConfigValue::String(text) => Value::String(text.clone()),
        ConfigValue::List(items) => Value::Array(items.iter().map(config_value_to_json).collect()),
        ConfigValue::Percent(percent) => Value::String(format!("{percent}%")),
        ConfigValue::FloatOrPercent { value, is_percent } => {
            if *is_percent {
                Value::String(format!("{value}%"))
            } else {
                serde_json::Number::from_f64(*value)
                    .map(Value::Number)
                    .unwrap_or(Value::Null)
            }
        }
    }
}
