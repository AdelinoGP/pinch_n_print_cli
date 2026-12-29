// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Slicing.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Deterministic resolution of typed configuration scope deltas.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use slicer_ir::slice_ir::cli_bool_spelling;
use slicer_ir::{ConfigResolutionError, ConfigValue, ResolvedConfig};

use crate::{
    canonical_config_key, expand_automatic_values, scope_denial_label, ConfigSchemaRegistry,
    ConfigScope, ExpansionContext, ExpansionError, RegistryEntry, ScopeDelta, ScopedConfig,
    CONFIG_KEY_ALIASES,
};

/// The object-level planning values needed to construct the shared Z grid.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedObjectLayerConfig {
    /// Stable object identifier.
    pub object_id: String,
    /// Object height in millimetres.
    pub object_height: f64,
    /// Effective ordinary layer height in millimetres.
    pub layer_height: f64,
    /// Effective first-layer height in millimetres.
    pub first_layer_height: f64,
    /// Number of support raft layers preceding model layers.
    pub support_raft_layers: u32,
    /// Explicit object-local model-layer top Zs, in millimetres.
    ///
    /// Empty means the uniform height formula applies; a non-empty list is the
    /// exact schedule produced by [`layer_top_zs`] over the object's composed
    /// layer-height profile.
    pub layer_z_tops: Vec<f64>,
}

/// Applicable typed scopes for one resolution query.
///
/// `Eq` is intentionally absent: [`Self::layer_top_z`] is an `f64`, which
/// implements only `PartialEq`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ResolutionTarget {
    /// Object whose object and modifier deltas apply.
    pub object_id: String,
    /// Applicable modifier identifiers in ascending priority order.
    pub modifier_ids: Vec<String>,
    /// Selected paint semantics. Resolution applies them in lexical order.
    pub paint_semantics: Vec<String>,
    /// Selected tool, when tool-specific configuration applies.
    pub tool_index: Option<u32>,
    /// Selected physical extruder (ADR-0075), when one is known.
    ///
    /// `None` with a selected tool asks [`resolve_scope_stack`] to derive the
    /// extruder from the resolved `filament_map` via [`ToolTopology`], so a
    /// caller never has to carry both tiers by hand. Supplying it skips the
    /// derivation.
    pub extruder_index: Option<u32>,
    /// Layer top print Z in millimetres, when resolution has a layer context.
    ///
    /// A layer-range delta applies only when this is `Some(z)` and the range's
    /// half-open world-Z interval `[min_z, max_z)` covers `z`. `None` means no
    /// layer context, so no layer-range delta ever applies.
    pub layer_top_z: Option<f64>,
}

const RESOLVED_TARGET_PREFIX: &str = "\0resolved-target:";

/// Encode the identity of one precomputed resolution target as the key used by
/// the host's resolved-config map.
///
/// The key covers `object_id`, `modifier_ids`, `paint_semantics`, and
/// `tool_index`. `layer_top_z` is intentionally excluded: the precomputed map
/// holds one config per non-spatial target, while a layer-range resolution is
/// performed directly through [`resolve_scope_stack`] rather than cached under
/// a second key.
///
/// Components are length-prefixed, so a delimiter inside an object id, modifier
/// id, or custom paint semantic cannot collide with the fields around it. The
/// leading NUL keeps target keys disjoint from ordinary object-id keys in the
/// same map. Callers must pass `modifier_ids` in ascending priority order and
/// `paint_semantics` in lexical order; the encoder preserves the order it
/// receives.
pub fn resolved_target_key(
    object_id: &str,
    modifier_ids: &[String],
    paint_semantics: &[String],
    tool_index: Option<u32>,
) -> String {
    if modifier_ids.is_empty() && paint_semantics.is_empty() && tool_index.is_none() {
        return object_id.to_owned();
    }
    let mut key = RESOLVED_TARGET_PREFIX.to_owned();
    append_key_part(&mut key, object_id);
    key.push('|');
    for modifier_id in modifier_ids {
        append_key_part(&mut key, modifier_id);
        key.push(',');
    }
    key.push('|');
    for semantic in paint_semantics {
        append_key_part(&mut key, semantic);
        key.push(',');
    }
    key.push('|');
    if let Some(tool_index) = tool_index {
        use std::fmt::Write as _;
        let _ = write!(key, "{tool_index}");
    }
    key
}

fn append_key_part(key: &mut String, value: &str) {
    use std::fmt::Write as _;
    let _ = write!(key, "{}:{value}", value.len());
}

/// One contiguous interval of an object's composed layer-height profile.
///
/// The segment covers `[z_start, z_end)` and supplies the layer height used
/// while the current layer top Z lies inside it.
#[derive(Clone, Debug, PartialEq)]
pub struct HeightProfileSegment {
    /// Inclusive lower world-Z bound in millimetres.
    pub z_start: f64,
    /// Exclusive upper world-Z bound in millimetres.
    pub z_end: f64,
    /// Layer height in millimetres applied inside this interval.
    pub height: f64,
}

/// Failure while resolving a typed configuration scope stack.
#[derive(Clone, Debug, PartialEq)]
pub enum ResolutionError {
    /// A delta could not be applied to its typed `ResolvedConfig` field.
    Application(ConfigResolutionError),
    /// Phase-B automatic-value expansion failed.
    Expansion(ExpansionError),
    /// An object height was absent, non-finite, zero, or negative.
    InvalidObjectHeight {
        /// Object carrying the invalid height.
        object_id: String,
        /// Invalid finite value, or `None` when the value was non-finite.
        value: Option<f64>,
    },
    /// An authored key is not statable at the scope carrying its value.
    ScopeDenied {
        /// Registry key denied at `scope`.
        key: String,
        /// Scope whose delta stated the denied key.
        scope: ConfigScope,
    },
    /// An authored `filament_map` entry names no physical extruder.
    ///
    /// Canonical OrcaSlicer's map is 1-based (``Print::get_filament_maps``,
    /// `coInts`), so `0` and any value above `extruder_count` are both invalid.
    InvalidFilamentMap {
        /// Zero-based position of the offending entry in the authored map.
        index: usize,
        /// The authored 1-based value.
        value: i64,
        /// Number of physical extruders the print declares.
        extruder_count: u32,
    },
    /// A multi-extruder print leaves some tool without a physical extruder.
    ///
    /// Raised when `tool_count > extruder_count > 1` and no `filament_map`
    /// links the extra tools, or when an authored map stops short of
    /// `tool_count` on a multi-extruder print. Falling back to extruder `0`
    /// would silently print a filament on the wrong nozzle.
    UnmappedMultiExtruderTools {
        /// Number of logical tools the print declares.
        tool_count: u32,
        /// Number of physical extruders the print declares.
        extruder_count: u32,
    },
    /// An authored `extruder_offset` is not a finite `"XxY"` point string.
    InvalidExtruderOffset {
        /// Scope whose delta stated the malformed offset.
        scope: ConfigScope,
        /// Raw authored value.
        value: String,
    },
    /// An authored `physical_extruder_map` entry is not a non-negative integer
    /// representable as a `u32`.
    InvalidPhysicalExtruderMap {
        /// Zero-based position of the offending entry in the authored map.
        index: usize,
        /// The offending numeric value (`-1` when the entry was not an integer
        /// at all, e.g. a non-numeric string).
        value: i64,
    },
    /// An authored `nozzle_type` is outside the canonical enum domain.
    InvalidNozzleType {
        /// Scope carrying the invalid value.
        scope: ConfigScope,
        /// Authored value that is not an accepted nozzle type.
        value: String,
    },
    /// An authored `nozzle_hrc` / `required_nozzle_HRC` is out of bounds.
    InvalidNozzleHrc {
        /// Config key carrying the invalid value.
        key: String,
        /// Scope carrying the invalid value.
        scope: ConfigScope,
        /// Authored value outside `NOZZLE_HRC_MIN..=NOZZLE_HRC_MAX`.
        value: i64,
    },
    /// An authored enum-valued host key carries a string outside its declared
    /// canonical domain (for example `ensure_vertical_shell_thickness`).
    InvalidEnumValue {
        /// Config key carrying the invalid value.
        key: String,
        /// Authored value outside the declared enum domain.
        value: String,
        /// Canonical accepted values.
        allowed: &'static [&'static str],
    },
}

impl fmt::Display for ResolutionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Application(error) => error.fmt(formatter),
            Self::Expansion(error) => error.fmt(formatter),
            Self::InvalidObjectHeight { object_id, value } => match value {
                Some(value) => write!(
                    formatter,
                    "object {object_id:?} height must be positive and finite, got {value}"
                ),
                None => write!(
                    formatter,
                    "object {object_id:?} height must be positive and finite"
                ),
            },
            Self::ScopeDenied { key, scope } => {
                write!(
                    formatter,
                    "config key {key:?} is denied at {} scope",
                    scope_denial_label(scope)
                )
            }
            Self::InvalidFilamentMap {
                index,
                value,
                extruder_count,
            } => write!(
                formatter,
                "filament_map[{index}] = {value} names no extruder; the map is 1-based and this print declares {extruder_count}"
            ),
            Self::UnmappedMultiExtruderTools {
                tool_count,
                extruder_count,
            } => write!(
                formatter,
                "{tool_count} tools cannot be mapped onto {extruder_count} extruders without filament_map"
            ),
            Self::InvalidExtruderOffset { scope, value } => write!(
                formatter,
                "extruder_offset at {} scope must be a finite \"XxY\" point, got {value:?}",
                scope_denial_label(scope)
            ),
            Self::InvalidPhysicalExtruderMap { index, value } => write!(
                formatter,
                "physical_extruder_map[{index}] = {value} must be a non-negative integer"
            ),
            Self::InvalidNozzleType { scope, value } => write!(
                formatter,
                "nozzle_type {value:?} at {} scope is not one of {:?}",
                scope_denial_label(scope),
                slicer_ir::resolved_config::NOZZLE_TYPE_VALUES
            ),
            Self::InvalidNozzleHrc { key, scope, value } => write!(
                formatter,
                "{key} = {value} at {} scope must be between {} and {}",
                scope_denial_label(scope),
                slicer_ir::resolved_config::NOZZLE_HRC_MIN,
                slicer_ir::resolved_config::NOZZLE_HRC_MAX
            ),
            Self::InvalidEnumValue { key, value, allowed } => write!(
                formatter,
                "{key} = {value:?} is not one of the accepted values {allowed:?}"
            ),
        }
    }
}

impl std::error::Error for ResolutionError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Application(error) => Some(error),
            Self::Expansion(error) => Some(error),
            Self::InvalidObjectHeight { .. } => None,
            Self::ScopeDenied { .. } => None,
            Self::InvalidFilamentMap { .. } => None,
            Self::UnmappedMultiExtruderTools { .. } => None,
            Self::InvalidExtruderOffset { .. } => None,
            Self::InvalidPhysicalExtruderMap { .. } => None,
            Self::InvalidNozzleType { .. } => None,
            Self::InvalidNozzleHrc { .. } => None,
            Self::InvalidEnumValue { .. } => None,
        }
    }
}

impl From<ConfigResolutionError> for ResolutionError {
    fn from(error: ConfigResolutionError) -> Self {
        Self::Application(error)
    }
}

impl From<ExpansionError> for ResolutionError {
    fn from(error: ExpansionError) -> Self {
        Self::Expansion(error)
    }
}

/// Validate the nozzle-hardness trio's authored enum/range domain across
/// `Global`, `Extruder(e)`, and `Tool(f)` deltas.
///
/// `nozzle_type` must be one of [`NOZZLE_TYPE_VALUES`]; `nozzle_hrc` and
/// `required_nozzle_HRC` must lie in `NOZZLE_HRC_MIN..=NOZZLE_HRC_MAX`.
/// `ConfigIngestor` types values but does not enforce `HostKeyMeta.values`
/// (enum domain) here, so this check keeps an unknown nozzle type or an
/// out-of-range hardness fatally rejected before slicing.
pub fn validate_nozzle_hrc_keys(scoped: &ScopedConfig) -> Result<(), ResolutionError> {
    use slicer_ir::resolved_config::{NOZZLE_HRC_MAX, NOZZLE_HRC_MIN, NOZZLE_TYPE_VALUES};

    for (scope, delta) in scoped.iter() {
        if !matches!(
            scope,
            ConfigScope::Global | ConfigScope::Extruder(_) | ConfigScope::Tool(_)
        ) {
            continue;
        }
        for (key, value) in delta.iter() {
            let key = canonical_config_key(key);
            match key {
                "nozzle_type" => {
                    if let ConfigValue::String(text) = value {
                        if !NOZZLE_TYPE_VALUES.contains(&text.as_str()) {
                            return Err(ResolutionError::InvalidNozzleType {
                                scope: scope.clone(),
                                value: text.clone(),
                            });
                        }
                    }
                }
                "nozzle_hrc" | "required_nozzle_HRC" => {
                    let authored = match value {
                        ConfigValue::Int(number) => Some(*number),
                        ConfigValue::Float(number)
                            if number.is_finite() && number.fract() == 0.0 =>
                        {
                            Some(*number as i64)
                        }
                        _ => None,
                    };
                    if let Some(number) = authored {
                        if !(NOZZLE_HRC_MIN..=NOZZLE_HRC_MAX).contains(&number) {
                            return Err(ResolutionError::InvalidNozzleHrc {
                                key: key.to_owned(),
                                scope: scope.clone(),
                                value: number,
                            });
                        }
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}

fn apply_delta(
    registry: &ConfigSchemaRegistry,
    config: &mut ResolvedConfig,
    scope: &ConfigScope,
    delta: Option<&ScopeDelta>,
) -> Result<(), ResolutionError> {
    let Some(delta) = delta else {
        return Ok(());
    };

    // Ingestion deliberately retains authored spellings. Reject ambiguity
    // within a scope before canonicalization; different scopes still override.
    for (legacy, canonical) in CONFIG_KEY_ALIASES {
        if delta.values.contains_key(legacy) && delta.values.contains_key(canonical) {
            return Err(ConfigResolutionError::TypeMismatch {
                key: format!("{canonical} and {legacy}"),
                expected: "one config key",
                actual: "both config keys supplied".to_owned(),
            }
            .into());
        }
    }

    // Eligibility gate: every authored key must be statable at the scope
    // carrying it. Scope instances share their family's policy, so `scope`
    // itself is the authority rather than a caller-supplied roster. The check
    // runs over the whole delta before the first mutation, so a denied key can
    // never leave a partially applied scope behind.
    let admission = registry.admission_set(scope);
    for (key, _) in delta.iter() {
        let key = canonical_config_key(key);
        // Host-injected canonical lightning widths are global transport
        // extensions, not authored module reads. The runtime computes them
        // before resolution and overwrites any global spelling with the raw
        // derivation. Every narrower scope remains denied by the wildcard's
        // admission set, so a region cannot override the object-canonical W.
        if matches!(scope, ConfigScope::Global) && key.starts_with("canonical_lightning_width:") {
            continue;
        }
        if !admission.contains(key) {
            return Err(ResolutionError::ScopeDenied {
                key: key.to_owned(),
                scope: scope.clone(),
            });
        }
    }

    for (key, value) in delta.iter() {
        let key = canonical_config_key(key);
        // Typed fields and extensions share the registry's numerical contract.
        // Validate before extraction, including before any unsigned conversion.
        validate_extension(registry, key, value)?;
        if key == "extruder_offset"
            && slicer_ir::resolved_config::parse_extruder_offset_xy(value).is_none()
        {
            let raw = match value {
                ConfigValue::String(text) => text.clone(),
                other => format!("{other:?}"),
            };
            return Err(ResolutionError::InvalidExtruderOffset {
                scope: scope.clone(),
                value: raw,
            });
        }
        if key == slicer_ir::resolved_config::CLAIM_HOLDERS_CONFIG_KEY {
            let merged = merge_claim_holder_values(config.extensions.get(key), value);
            config.extensions.insert(key.to_owned(), merged);
        } else if !config.apply_cli_key(key, value)? {
            config.extensions.insert(key.to_owned(), value.clone());
        }
    }
    Ok(())
}

/// Merge generic claim holders by claim ID rather than replacing the whole
/// list at each scope. A regional `claim:b=module-b` override therefore
/// inherits the global holder for `claim:a` and replaces only `claim:b`.
fn merge_claim_holder_values(
    inherited: Option<&ConfigValue>,
    authored: &ConfigValue,
) -> ConfigValue {
    use std::collections::BTreeMap;

    fn entries(value: Option<&ConfigValue>) -> Vec<&str> {
        match value {
            Some(ConfigValue::List(items)) => items
                .iter()
                .filter_map(|item| match item {
                    ConfigValue::String(text) => Some(text.as_str()),
                    _ => None,
                })
                .collect(),
            Some(ConfigValue::String(text)) => text.split(',').collect(),
            _ => Vec::new(),
        }
    }

    let mut merged: BTreeMap<&str, &str> = BTreeMap::new();
    for entry in entries(inherited)
        .into_iter()
        .chain(entries(Some(authored)))
    {
        if let Some((claim, holder)) = entry.split_once('=') {
            merged.insert(claim.trim(), holder.trim());
        }
    }
    ConfigValue::List(
        merged
            .into_iter()
            .map(|(claim, holder)| ConfigValue::String(format!("{claim}={holder}")))
            .collect(),
    )
}

/// Seed every seed-set registry default into the lowest-precedence layer.
///
/// A key is seeded only when all four hold:
///
/// - its key is exact (`prefix:*` wildcards are never materialized);
/// - it has a registry default;
/// - it is not a `selector` (a selector value travels as a selector value, not
///   as a delta);
/// - its canonical identity is not a `declare_resolved_config!` field. Typed
///   fields carry their own defaults through `ResolvedConfig::default()`, and a
///   seeded extension would shadow the typed value because `to_config_map`
///   merges `extensions` last.
///   `apply_cli_key` cannot test this because `plain` rows also return
///   `Ok(false)`; membership in `ResolvedConfig::typed_field_keys()` is the
///   authority.
///
/// Seeding iterates the registry's `BTreeMap` order and runs before Phase-B
/// expansion, so a seeded percent default expands exactly like an authored
/// value.
fn seed_registry_defaults(
    registry: &ConfigSchemaRegistry,
    config: &mut ResolvedConfig,
) -> Result<(), ResolutionError> {
    for key in registry.keys() {
        if key.contains('*') {
            continue;
        }
        let Some(entry) = registry.entry(key) else {
            continue;
        };
        if entry.selector {
            continue;
        }
        // Alias declarations must not seed a second extension identity that
        // diverges from the typed canonical field after scoped resolution.
        if ResolvedConfig::typed_field_keys().contains(&canonical_config_key(key)) {
            continue;
        }
        let Some(default) = entry.default.as_ref() else {
            continue;
        };
        let value = parse_registry_default(entry, default).map_err(|()| {
            // A declaration the registry cannot render is a manifest defect;
            // surfacing it keeps registry assembly loud instead of silently
            // dropping the key from every resolved config.
            ResolutionError::Application(ConfigResolutionError::TypeMismatch {
                key: key.to_owned(),
                expected: render_type_name(&entry.field_type),
                actual: format!("unrenderable default {default:?}"),
            })
        })?;
        validate_extension(registry, key, &value)?;
        // The seed enters below every authored scope: `or_insert` keeps an
        // authored value if one already claimed the slot.
        config.extensions.entry(key.to_owned()).or_insert(value);
    }
    Ok(())
}

/// Render a registry `default` wire string into the `ConfigValue` its declared
/// type requires.
fn parse_registry_default(entry: &RegistryEntry, default: &str) -> Result<ConfigValue, ()> {
    let trimmed = default.trim();
    match entry.field_type.as_str() {
        "bool" => match trimmed {
            "true" => Ok(ConfigValue::Bool(true)),
            "false" => Ok(ConfigValue::Bool(false)),
            _ => Err(()),
        },
        "int" => trimmed.parse::<i64>().map(ConfigValue::Int).map_err(|_| ()),
        "float" => trimmed
            .parse::<f64>()
            .map(ConfigValue::Float)
            .map_err(|_| ()),
        "string" | "enum" => Ok(ConfigValue::String(default.to_owned())),
        "percent" => {
            let magnitude = trimmed.strip_suffix('%').unwrap_or(trimmed);
            magnitude
                .trim()
                .parse::<f64>()
                .map(ConfigValue::Percent)
                .map_err(|_| ())
        }
        "float_or_percent" => {
            if let Some(magnitude) = trimmed.strip_suffix('%') {
                magnitude
                    .trim()
                    .parse::<f64>()
                    .map(|value| ConfigValue::FloatOrPercent {
                        value,
                        is_percent: true,
                    })
                    .map_err(|_| ())
            } else {
                trimmed
                    .parse::<f64>()
                    .map(|value| ConfigValue::FloatOrPercent {
                        value,
                        is_percent: false,
                    })
                    .map_err(|_| ())
            }
        }
        "int-list" => default
            .split(',')
            .map(|item| item.trim().parse::<i64>().map(ConfigValue::Int))
            .collect::<Result<Vec<_>, _>>()
            .map(ConfigValue::List)
            .map_err(|_| ()),
        "float-list" => default
            .split(',')
            .map(|item| item.trim().parse::<f64>().map(ConfigValue::Float))
            .collect::<Result<Vec<_>, _>>()
            .map(ConfigValue::List)
            .map_err(|_| ()),
        "string-list" => Ok(ConfigValue::List(if default.is_empty() {
            Vec::new()
        } else {
            default
                .split(',')
                .map(|item| ConfigValue::String(item.to_owned()))
                .collect()
        })),
        _ => Err(()),
    }
}

/// Failure deriving one object's canonical lightning width from raw inputs.
#[derive(Clone, Debug, PartialEq)]
pub enum CanonicalLightningWidthError {
    /// The registry cannot supply a required raw source or its default.
    MissingSource {
        /// Object whose width derivation failed.
        object_id: String,
        /// Required configuration key.
        key: String,
    },
    /// An authored or defaulted value has the wrong shape or numeric domain.
    InvalidInput {
        /// Object whose width derivation failed.
        object_id: String,
        /// Configuration key carrying the invalid value.
        key: String,
        /// Raw scope that supplied the value.
        scope: String,
        /// Typed reason the value cannot be used.
        detail: String,
    },
}

impl fmt::Display for CanonicalLightningWidthError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingSource { object_id, key } => write!(
                formatter,
                "object {object_id:?} has no raw {key} value or registry default"
            ),
            Self::InvalidInput {
                object_id,
                key,
                scope,
                detail,
            } => write!(
                formatter,
                "object {object_id:?} raw {key} at {scope} scope is invalid: {detail}"
            ),
        }
    }
}

impl std::error::Error for CanonicalLightningWidthError {}

fn canonical_width_invalid(
    object_id: &str,
    key: &str,
    scope: &str,
    detail: impl Into<String>,
) -> CanonicalLightningWidthError {
    CanonicalLightningWidthError::InvalidInput {
        object_id: object_id.to_owned(),
        key: key.to_owned(),
        scope: scope.to_owned(),
        detail: detail.into(),
    }
}

fn canonical_width_default(
    registry: &ConfigSchemaRegistry,
    object_id: &str,
    key: &str,
) -> Result<ConfigValue, CanonicalLightningWidthError> {
    let entry = registry
        .entry(key)
        .ok_or_else(|| CanonicalLightningWidthError::MissingSource {
            object_id: object_id.to_owned(),
            key: key.to_owned(),
        })?;
    let default =
        entry
            .default
            .as_deref()
            .ok_or_else(|| CanonicalLightningWidthError::MissingSource {
                object_id: object_id.to_owned(),
                key: key.to_owned(),
            })?;
    parse_registry_default(entry, default).map_err(|()| {
        canonical_width_invalid(
            object_id,
            key,
            "registry default",
            format!("unrenderable default {default:?}"),
        )
    })
}

/// Read one raw object-level source with `Global < Object` precedence. This
/// deliberately runs before automatic expansion so zero and percent sentinels
/// remain available to the canonical lightning formula.
fn canonical_width_owned_source(
    registry: &ConfigSchemaRegistry,
    scoped: &ScopedConfig,
    object_id: &str,
    key: &str,
) -> Result<(ConfigValue, String), CanonicalLightningWidthError> {
    let global = scoped
        .global()
        .and_then(|delta| delta.values.get(key))
        .map(|value| (value, "global"));
    let object = scoped
        .delta(&ConfigScope::Object(object_id.to_owned()))
        .and_then(|delta| delta.values.get(key))
        .map(|value| (value, "object"));
    if let Some((value, scope)) = object.or(global) {
        return Ok((value.clone(), scope.to_owned()));
    }
    Ok((
        canonical_width_default(registry, object_id, key)?,
        "registry default".to_owned(),
    ))
}

fn canonical_nozzle_number(
    object_id: &str,
    value: &ConfigValue,
    scope: &str,
) -> Result<f64, CanonicalLightningWidthError> {
    let number = match value {
        ConfigValue::Float(value) => *value,
        ConfigValue::Int(value) => *value as f64,
        ConfigValue::FloatOrPercent {
            value,
            is_percent: false,
        } => *value,
        ConfigValue::String(text) => text.trim().parse::<f64>().map_err(|_| {
            canonical_width_invalid(
                object_id,
                "nozzle_diameter",
                scope,
                format!("expected an absolute numeric nozzle, got {text:?}"),
            )
        })?,
        other => {
            return Err(canonical_width_invalid(
                object_id,
                "nozzle_diameter",
                scope,
                format!("expected an absolute numeric nozzle, got {other:?}"),
            ));
        }
    };
    if !number.is_finite() || number <= 0.0 {
        return Err(canonical_width_invalid(
            object_id,
            "nozzle_diameter",
            scope,
            format!("nozzle diameter must be positive and finite, got {number}"),
        ));
    }
    Ok(number)
}

/// Maximum raw nozzle over every configured physical extruder. Element zero
/// lives in `Global`; later Orca vector elements live in `Extruder(n)`.
/// Observed vector lengths and explicit extruder scopes retain configured but
/// unused indices. Logical tool and region overrides are intentionally outside
/// this object-level ruling (packet 05 Open Questions).
fn canonical_max_nozzle(
    registry: &ConfigSchemaRegistry,
    scoped: &ScopedConfig,
    object_id: &str,
) -> Result<f64, CanonicalLightningWidthError> {
    let global = scoped
        .global()
        .and_then(|delta| delta.values.get("nozzle_diameter"))
        .cloned()
        .map_or_else(
            || canonical_width_default(registry, object_id, "nozzle_diameter"),
            Ok,
        )?;
    let global_scope = if scoped
        .global()
        .is_some_and(|delta| delta.values.contains_key("nozzle_diameter"))
    {
        "global"
    } else {
        "registry default"
    };
    let (global_values, inherited) = match &global {
        ConfigValue::List(values) if values.is_empty() => {
            return Err(canonical_width_invalid(
                object_id,
                "nozzle_diameter",
                global_scope,
                "empty nozzle vectors carry no configured value",
            ));
        }
        ConfigValue::List(values) => (
            values
                .iter()
                .map(|value| canonical_nozzle_number(object_id, value, global_scope))
                .collect::<Result<Vec<_>, _>>()?,
            None,
        ),
        value => {
            let number = canonical_nozzle_number(object_id, value, global_scope)?;
            (vec![number], Some(number))
        }
    };
    let inherited = inherited.unwrap_or(global_values[0]);
    let mut indices = BTreeSet::from([0_u32]);
    indices.extend(0..u32::try_from(scoped.observed_extruder_vector_len).unwrap_or(u32::MAX));
    for scope in scoped.scopes() {
        if let ConfigScope::Extruder(index) = scope {
            indices.insert(*index);
        }
    }
    indices.extend(0..u32::try_from(global_values.len()).unwrap_or(u32::MAX));

    let mut maximum: f64 = 0.0;
    for index in indices {
        let explicit = scoped
            .delta(&ConfigScope::Extruder(index))
            .and_then(|delta| delta.values.get("nozzle_diameter"));
        let (value, scope) = match explicit {
            Some(value) => (value, "extruder"),
            None => {
                let inherited_value = global_values
                    .get(usize::try_from(index).unwrap_or(usize::MAX))
                    .copied()
                    .unwrap_or(inherited);
                maximum = maximum.max(inherited_value);
                continue;
            }
        };
        let number = canonical_nozzle_number(object_id, value, scope)?;
        maximum = maximum.max(number);
    }
    if !maximum.is_finite() || maximum <= 0.0 {
        return Err(canonical_width_invalid(
            object_id,
            "nozzle_diameter",
            "configured extruders",
            format!("maximum nozzle must be positive and finite, got {maximum}"),
        ));
    }
    Ok(maximum)
}

fn canonical_width_number(
    object_id: &str,
    key: &str,
    value: &ConfigValue,
    scope: &str,
    nozzle: f64,
) -> Result<f64, CanonicalLightningWidthError> {
    let (magnitude, is_percent) = match value {
        // Per-filament envelope parity with `validate_extension` /
        // `canonical_max_nozzle`: a scalar width may arrive as a one-element
        // `List`, whose element carries the value. Empty and multi-element
        // lists remain invalid inputs.
        ConfigValue::List(values) => match values.as_slice() {
            [single] => return canonical_width_number(object_id, key, single, scope, nozzle),
            _ => {
                return Err(canonical_width_invalid(
                    object_id,
                    key,
                    scope,
                    format!("expected a single numeric or percent width, got {value:?}"),
                ));
            }
        },
        ConfigValue::Float(value) => (*value, false),
        ConfigValue::Int(value) => (*value as f64, false),
        ConfigValue::Percent(value) => (*value, true),
        ConfigValue::FloatOrPercent { value, is_percent } => (*value, *is_percent),
        ConfigValue::String(text) => {
            let trimmed = text.trim();
            if let Some(percent) = trimmed.strip_suffix('%') {
                (
                    percent.trim().parse::<f64>().map_err(|_| {
                        canonical_width_invalid(
                            object_id,
                            key,
                            scope,
                            format!("invalid percent value {text:?}"),
                        )
                    })?,
                    true,
                )
            } else {
                (
                    trimmed.parse::<f64>().map_err(|_| {
                        canonical_width_invalid(
                            object_id,
                            key,
                            scope,
                            format!("invalid numeric value {text:?}"),
                        )
                    })?,
                    false,
                )
            }
        }
        other => {
            return Err(canonical_width_invalid(
                object_id,
                key,
                scope,
                format!("expected a numeric or percent width, got {other:?}"),
            ));
        }
    };
    if !magnitude.is_finite() {
        return Err(canonical_width_invalid(
            object_id,
            key,
            scope,
            format!("width magnitude must be finite, got {magnitude}"),
        ));
    }
    let resolved = if is_percent {
        magnitude / 100.0 * nozzle
    } else {
        magnitude
    };
    if !resolved.is_finite() || resolved < 0.0 {
        return Err(canonical_width_invalid(
            object_id,
            key,
            scope,
            format!("width must be finite and non-negative, got {resolved}"),
        ));
    }
    Ok(resolved)
}

/// Derive canonical lightning's one object-scoped width from raw, pre-expansion
/// inputs: positive sparse width, then positive line width, then `1.125 * N`,
/// where `N` is the maximum nozzle across all configured physical extruders.
///
/// Canonical references: `Fill/Lightning/Generator.cpp::Generator::Generator`
/// and `Flow.cpp::{auto_extrusion_width,new_from_config_width}` (ADR-0029).
pub fn canonical_lightning_width(
    registry: &ConfigSchemaRegistry,
    scoped: &ScopedConfig,
    object_id: &str,
) -> Result<f64, CanonicalLightningWidthError> {
    let nozzle = canonical_max_nozzle(registry, scoped, object_id)?;
    let (sparse, sparse_scope) =
        canonical_width_owned_source(registry, scoped, object_id, "sparse_infill_line_width")?;
    let (line, line_scope) =
        canonical_width_owned_source(registry, scoped, object_id, "line_width")?;
    let sparse = canonical_width_number(
        object_id,
        "sparse_infill_line_width",
        &sparse,
        &sparse_scope,
        nozzle,
    )?;
    let line = canonical_width_number(object_id, "line_width", &line, &line_scope, nozzle)?;
    let width = if sparse > 0.0 {
        sparse
    } else if line > 0.0 {
        line
    } else {
        1.125 * nozzle
    };
    if !width.is_finite() || width <= 0.0 {
        return Err(canonical_width_invalid(
            object_id,
            "canonical_lightning_width",
            "resolved",
            format!("resolved width must be positive and finite, got {width}"),
        ));
    }
    Ok(width)
}

fn render_type_name(field_type: &str) -> &'static str {
    match field_type {
        "bool" => "Bool",
        "int" => "Int",
        "float" => "Float",
        "string" | "enum" => "String",
        "percent" => "Percent",
        "float_or_percent" => "FloatOrPercent",
        "int-list" => "List<Int>",
        "float-list" => "List<Float>",
        "string-list" => "List<String>",
        _ => "registry-declared type",
    }
}

/// Validate one authored or seeded value against its registry declaration.
///
/// An undeclared key is retained untyped (the registry cannot type it); a
/// declared key must match the declared wire type and, for numeric types, its
/// declared `[min, max]` bounds. Percent-magnitude values check only the `min`
/// side, mirroring `slicer-scheduler`'s percent bounds rule: an absolute `max`
/// is expressed in the key's unit while a raw percent magnitude is only
/// meaningful once Phase B supplies its base.
fn validate_extension(
    registry: &ConfigSchemaRegistry,
    key: &str,
    value: &ConfigValue,
) -> Result<(), ResolutionError> {
    // Registry wildcard entries (`prefix:*`) govern concrete `prefix:<instance>`
    // keys; the wildcard's declaration types the instance value.
    let entry = registry.entry(key).or_else(|| {
        let (base, _) = key.rsplit_once(':')?;
        registry.entry(&format!("{base}:*"))
    });
    let Some(entry) = entry else {
        return Ok(());
    };

    // Per-filament envelope (canonical `coFloats`/`coInts`/`coStrings` wire):
    // a scalar-typed key may arrive as a `List` whose first element carries the
    // value — `extract_float_or_first`'s documented shape leniency. An empty
    // list stays a hard error (it falls through to the type arms below), and
    // list-typed declarations keep their `List` shape.
    let value = match value {
        ConfigValue::List(items) if !entry.field_type.ends_with("-list") => {
            items.first().map_or(value, |first| first)
        }
        other => other,
    };

    match entry.field_type.as_str() {
        "bool" => match value {
            ConfigValue::Bool(_) => Ok(()),
            // `extract_bool` accepts Int 0/1 as boolean; mirror that here.
            ConfigValue::Int(0 | 1) => Ok(()),
            // Canonical CLI bool spellings (canonical `normalize_cli_bool_value`
            // in `DynamicConfig::read_cli`): strict deserialization rejects
            // these at ingestion, which retains them untyped with a warning;
            // consumers apply this documented leniency.
            ConfigValue::String(text) if cli_bool_spelling(text).is_some() => Ok(()),
            other => Err(type_mismatch(key, "Bool", other)),
        },
        "int" => match value {
            ConfigValue::Int(number) => check_extension_scalar(key, *number as f64, entry, None),
            ConfigValue::Float(number) => {
                if number.is_finite() && number.fract() == 0.0 {
                    check_extension_scalar(key, *number, entry, None)
                } else {
                    Err(type_mismatch(key, "Int", value))
                }
            }
            other => Err(type_mismatch(key, "Int", other)),
        },
        "float" => match value {
            ConfigValue::Float(number) => check_extension_scalar(key, *number, entry, None),
            ConfigValue::Int(number) => check_extension_scalar(key, *number as f64, entry, None),
            // Canonical wire spellings: the nullable "nil" sentinel (canonical
            // `ConfigOptionFloatsNullable`) marks an absent value and needs no
            // bounds check; a percent-form magnitude (canonical
            // `ConfigOptionFloat::deserialize` parses the numeric prefix)
            // checks the `min` side only, mirroring `Percent` values below.
            ConfigValue::String(text) => {
                let trimmed = text.trim();
                if trimmed.eq_ignore_ascii_case("nil") {
                    Ok(())
                } else if let Some(percent) = trimmed.strip_suffix('%') {
                    match percent.trim().parse::<f64>() {
                        Ok(number) if number.is_finite() => {
                            check_extension_percent(key, number, entry)
                        }
                        _ => Err(type_mismatch(key, "Float", value)),
                    }
                } else {
                    match trimmed.parse::<f64>() {
                        Ok(number) if number.is_finite() => {
                            check_extension_scalar(key, number, entry, None)
                        }
                        _ => Err(type_mismatch(key, "Float", value)),
                    }
                }
            }
            other => Err(type_mismatch(key, "Float", other)),
        },
        "string" | "enum" => match value {
            ConfigValue::String(text) => {
                // `ensure_vertical_shell_thickness` is a strict canonical
                // enum: an unknown spelling must fail config validation with a
                // typed error naming the key, never silently decay at the
                // prepass consumer.
                if key == "ensure_vertical_shell_thickness"
                    && !slicer_ir::resolved_config::ENSURE_VERTICAL_SHELL_THICKNESS_VALUES
                        .contains(&text.as_str())
                {
                    return Err(ResolutionError::InvalidEnumValue {
                        key: key.to_owned(),
                        value: text.clone(),
                        allowed: slicer_ir::resolved_config::ENSURE_VERTICAL_SHELL_THICKNESS_VALUES,
                    });
                }
                // `slicing_mode` (packet orca-feature-gaps_42) rejects unknown
                // enum spellings at resolution with a TypeMismatch-family error
                // naming the key (DEV-256: canonical config parsing is lenient
                // here, this port is strict).
                if key == "slicing_mode"
                    && !slicer_ir::slice_ir::SLICING_MODE_VALUES.contains(&text.as_str())
                {
                    return Err(ResolutionError::Application(
                        ConfigResolutionError::TypeMismatch {
                            key: "slicing_mode".to_owned(),
                            expected: "SlicingMode (regular | even_odd | close_holes)",
                            actual: format!("{text:?}"),
                        },
                    ));
                }
                Ok(())
            }
            other => Err(type_mismatch(key, "String", other)),
        },
        "percent" => match value {
            ConfigValue::Percent(number) => check_extension_percent(key, *number, entry),
            other => Err(type_mismatch(key, "Percent", other)),
        },
        "float_or_percent" => match value {
            ConfigValue::FloatOrPercent {
                value: number,
                is_percent,
            } => {
                if *is_percent {
                    // Canonical `coFloatOrPercent` bounds are unit bounds
                    // (`max_literal`, `ratio_over` in `PrintConfig`), so the
                    // upper side only constrains the literal form: a percent
                    // magnitude's absolute equivalent is unknown until Phase B
                    // (`get_abs_value(base)`). Enforcing `max` against the raw
                    // magnitude rejected canonical's own default
                    // `overhang_reverse_threshold = 50%` on the then-declared
                    // `[0, 10]` mm row (wayfinder tickets 184/185; the key is
                    // now out of the manifest awaiting ticket 186).
                    check_extension_percent_magnitude(key, *number, entry)
                } else {
                    check_extension_scalar(key, *number, entry, None)
                }
            }
            ConfigValue::Float(number) => check_extension_scalar(key, *number, entry, None),
            ConfigValue::Int(number) => check_extension_scalar(key, *number as f64, entry, None),
            ConfigValue::Percent(number) => check_extension_percent_magnitude(key, *number, entry),
            other => Err(type_mismatch(key, "FloatOrPercent", other)),
        },
        "int-list" => match value {
            ConfigValue::List(items) => {
                for (index, item) in items.iter().enumerate() {
                    match item {
                        ConfigValue::Int(number) => {
                            check_extension_scalar(key, *number as f64, entry, Some(index))?
                        }
                        other => return Err(type_mismatch(key, "Int", other)),
                    }
                }
                Ok(())
            }
            other => Err(type_mismatch(key, "List", other)),
        },
        "float-list" => {
            // Packet orca-feature-gaps_41: the print-sequence lists are
            // non-negative tool-index lists. A negative entry rejects with a
            // TypeMismatch-family error naming the key (DEV-258(d)) rather
            // than the generic numeric OutOfRange, matching the accessor's
            // rejection contract.
            let reject_negative_sequence_entry =
                |number: f64, index: usize| -> Result<(), ResolutionError> {
                    if matches!(
                        key,
                        "first_layer_print_sequence" | "other_layers_print_sequence"
                    ) && (!number.is_finite() || number < 0.0)
                    {
                        return Err(ResolutionError::Application(
                            ConfigResolutionError::TypeMismatch {
                                key: key.to_owned(),
                                expected: "non-negative tool-index list",
                                actual: format!("Float({number}) at index {index}"),
                            },
                        ));
                    }
                    Ok(())
                };
            match value {
                ConfigValue::List(items) => {
                    for (index, item) in items.iter().enumerate() {
                        match item {
                            ConfigValue::Float(number) => {
                                reject_negative_sequence_entry(*number, index)?;
                                check_extension_scalar(key, *number, entry, Some(index))?
                            }
                            ConfigValue::Int(number) => {
                                reject_negative_sequence_entry(*number as f64, index)?;
                                check_extension_scalar(key, *number as f64, entry, Some(index))?
                            }
                            other => return Err(type_mismatch(key, "Float", other)),
                        }
                    }
                    Ok(())
                }
                // A bare scalar is accepted as a one-element list, matching the
                // extractors' scalar tolerance; the element index is 0.
                ConfigValue::Float(number) => {
                    reject_negative_sequence_entry(*number, 0)?;
                    check_extension_scalar(key, *number, entry, Some(0))
                }
                ConfigValue::Int(number) => {
                    reject_negative_sequence_entry(*number as f64, 0)?;
                    check_extension_scalar(key, *number as f64, entry, Some(0))
                }
                other => Err(type_mismatch(key, "List", other)),
            }
        }
        "string-list" => match value {
            ConfigValue::List(items) => {
                for item in items {
                    if !matches!(item, ConfigValue::String(_)) {
                        return Err(type_mismatch(key, "String", item));
                    }
                }
                Ok(())
            }
            ConfigValue::String(_) => Ok(()),
            other => Err(type_mismatch(key, "List", other)),
        },
        _ => Ok(()),
    }
}

fn check_extension_scalar(
    key: &str,
    value: f64,
    entry: &RegistryEntry,
    index: Option<usize>,
) -> Result<(), ResolutionError> {
    let in_range = value.is_finite()
        && entry.min.is_none_or(|min| value >= min)
        && entry.max.is_none_or(|max| value <= max);
    if in_range {
        Ok(())
    } else {
        Err(ResolutionError::Application(
            ConfigResolutionError::OutOfRange {
                key: key.to_owned(),
                value,
                min: entry.min,
                max: entry.max,
                index,
            },
        ))
    }
}

/// Bounds check for a `percent`-typed declaration, whose declared range is
/// itself in percent units — so both sides constrain the authored magnitude
/// (wayfinder ticket 128).
fn check_extension_percent(
    key: &str,
    value: f64,
    entry: &RegistryEntry,
) -> Result<(), ResolutionError> {
    if value.is_finite()
        && entry.min.is_none_or(|min| value >= min)
        && entry.max.is_none_or(|max| value <= max)
    {
        Ok(())
    } else {
        Err(ResolutionError::Application(
            ConfigResolutionError::OutOfRange {
                key: key.to_owned(),
                value,
                min: entry.min,
                max: entry.max,
                index: None,
            },
        ))
    }
}

/// Bounds check for a percent-authored magnitude on a `float_or_percent`
/// declaration, whose `min`/`max` are expressed in the key's absolute unit
/// (canonical `coFloatOrPercent`'s `ratio_over` / `max_literal`).
///
/// The absolute equivalent is only known after Phase-B expansion, so only the
/// `min` side is meaningful here — the same pre-expansion rule
/// `slicer-scheduler`'s `check_percent_scalar` documents for the legacy path.
fn check_extension_percent_magnitude(
    key: &str,
    value: f64,
    entry: &RegistryEntry,
) -> Result<(), ResolutionError> {
    if value.is_finite() && entry.min.is_none_or(|min| value >= min) {
        Ok(())
    } else {
        Err(ResolutionError::Application(
            ConfigResolutionError::OutOfRange {
                key: key.to_owned(),
                value,
                min: entry.min,
                max: entry.max,
                index: None,
            },
        ))
    }
}

fn type_mismatch(key: &str, expected: &'static str, value: &ConfigValue) -> ResolutionError {
    ResolutionError::Application(ConfigResolutionError::TypeMismatch {
        key: key.to_owned(),
        expected,
        actual: config_value_name(value).to_owned(),
    })
}

/// Host-computed tool and physical-extruder topology for one authored scope set.
///
/// ADR-0075 splits the print into two tiers: a **tool** is a logical filament
/// slot, an **extruder** is a physical toolhead, and `filament_map` (canonical
/// OrcaSlicer `coInts`, 1-based) links them. Both counts are derived here from
/// authored evidence only — explicit scope indices, the authored length of
/// per-tool / per-extruder arrays, model-referenced tool indices, and an
/// authored map — so no module manifest or `[config.schema]` whitelist can
/// change them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolTopology {
    /// Number of logical tools, at least `1`.
    pub tool_count: u32,
    /// Number of physical extruders, at least `1`.
    pub extruder_count: u32,
    /// Zero-based extruder index for the tool at the same position.
    ///
    /// Always [`Self::tool_count`] entries long, so a reader never has to
    /// second-guess a short map.
    pub filament_map: Vec<u32>,
}

impl ToolTopology {
    /// Single-tool, single-extruder topology: tool 0 prints on extruder 0.
    ///
    /// The honest default for a context that carries no authored topology, and
    /// the shape canonical OrcaSlicer gives a one-nozzle machine.
    #[must_use]
    pub fn single() -> Self {
        Self {
            tool_count: 1,
            extruder_count: 1,
            filament_map: vec![0],
        }
    }
    /// Return the physical extruder for `tool_index`.
    ///
    /// `None` only for an index this topology does not model: a well-formed
    /// topology maps every tool below its own `tool_count`.
    #[must_use]
    pub fn extruder_for_tool(&self, tool_index: u32) -> Option<u32> {
        match self.filament_map.get(usize::try_from(tool_index).ok()?) {
            Some(extruder) => Some(*extruder),
            // Canonical `Print::get_extruder_id` degenerates to extruder 0 on a
            // single-nozzle machine, so an out-of-range tool still prints on
            // extruder 0 there.
            None if self.extruder_count == 1 => Some(0),
            None => None,
        }
    }
}

impl Default for ToolTopology {
    fn default() -> Self {
        Self::single()
    }
}

/// Canonical key of the 1-based tool → extruder map.
const FILAMENT_MAP_KEY: &str = "filament_map";

/// Derive the print's tool and extruder topology from authored evidence.
///
/// `referenced_tools` are the tool indices the model references (a paint chain
/// or an object's `extruder` extension); they raise `tool_count` because a
/// region on an unreferenced-by-config tool still has to resolve.
///
/// # Errors
///
/// Returns [`ResolutionError::InvalidFilamentMap`] when an authored map entry
/// names no extruder (the map is 1-based, so `0` and anything above
/// `extruder_count` is invalid) or when `filament_map` is not a list of
/// integers, and [`ResolutionError::UnmappedMultiExtruderTools`] when a
/// multi-extruder print leaves a tool without a physical extruder.
pub fn resolve_tool_topology(
    scoped: &ScopedConfig,
    referenced_tools: &[u32],
) -> Result<ToolTopology, ResolutionError> {
    let mut tool_count = 1_u32;
    let mut extruder_count = 1_u32;
    for scope in scoped.scopes() {
        match scope {
            ConfigScope::Tool(index) => tool_count = tool_count.max(index.saturating_add(1)),
            ConfigScope::Extruder(index) => {
                extruder_count = extruder_count.max(index.saturating_add(1));
            }
            _ => {}
        }
    }
    // An array's authored length is count evidence even when only element 0
    // reached a delta (a list-typed key keeps the whole array; element 0 of an
    // exploded key lands in `Global`).
    tool_count = tool_count.max(count_axis(scoped.observed_tool_vector_len));
    extruder_count = extruder_count.max(count_axis(scoped.observed_extruder_vector_len));
    for tool_index in referenced_tools {
        tool_count = tool_count.max(tool_index.saturating_add(1));
    }

    let Some(authored) = scoped
        .global()
        .and_then(|delta| delta.values.get(FILAMENT_MAP_KEY))
    else {
        return unauthored_topology(tool_count, extruder_count);
    };

    let authored = authored_filament_map(authored)?;
    tool_count = tool_count.max(count_axis(authored.len()));
    let mut filament_map = Vec::with_capacity(tool_slots(tool_count));
    for (index, value) in authored.iter().enumerate() {
        if *value < 1 || *value > i64::from(extruder_count) {
            return Err(ResolutionError::InvalidFilamentMap {
                index,
                value: *value,
                extruder_count,
            });
        }
        filament_map.push(u32::try_from(*value - 1).unwrap_or(0));
    }
    // Canonical falls back to extruder 0 for a tool past the authored map on a
    // single-nozzle machine, and has no sensible answer on a multi-nozzle one.
    if filament_map.len() < tool_slots(tool_count) {
        if extruder_count != 1 {
            return Err(ResolutionError::UnmappedMultiExtruderTools {
                tool_count,
                extruder_count,
            });
        }
        filament_map.resize(tool_slots(tool_count), 0);
    }

    Ok(ToolTopology {
        tool_count,
        extruder_count,
        filament_map,
    })
}

/// Canonical topology when `filament_map` is unauthored.
fn unauthored_topology(
    tool_count: u32,
    extruder_count: u32,
) -> Result<ToolTopology, ResolutionError> {
    if extruder_count == 1 {
        return Ok(ToolTopology {
            tool_count,
            extruder_count,
            filament_map: vec![0; tool_slots(tool_count)],
        });
    }
    if tool_count > extruder_count {
        return Err(ResolutionError::UnmappedMultiExtruderTools {
            tool_count,
            extruder_count,
        });
    }
    Ok(ToolTopology {
        tool_count,
        extruder_count,
        filament_map: (0..tool_count).collect(),
    })
}

/// Decode an authored `filament_map` into its 1-based integer entries.
fn authored_filament_map(value: &ConfigValue) -> Result<Vec<i64>, ResolutionError> {
    let ConfigValue::List(items) = value else {
        return Err(filament_map_type_error(value));
    };
    items
        .iter()
        .map(|item| match item {
            ConfigValue::Int(entry) => Ok(*entry),
            // A JSON number array reaches ingestion as floats when the export
            // writes whole numbers through JSON's number type.
            ConfigValue::Float(entry) if entry.is_finite() && entry.fract() == 0.0 => {
                Ok(*entry as i64)
            }
            ConfigValue::String(text) => text
                .trim()
                .parse::<i64>()
                .map_err(|_| filament_map_type_error(item)),
            _ => Err(filament_map_type_error(item)),
        })
        .collect()
}

fn filament_map_type_error(value: &ConfigValue) -> ResolutionError {
    ResolutionError::Application(ConfigResolutionError::TypeMismatch {
        key: FILAMENT_MAP_KEY.to_owned(),
        expected: "List<Int>",
        actual: config_value_name(value).to_owned(),
    })
}

/// Resolve and validate the authored global `physical_extruder_map`.
///
/// Returns an empty `Vec` when the key is unauthored (the serializer treats an
/// empty map as an identity no-op). Negative entries, non-integers, and values
/// that do not fit a `u32` fail with [`ResolutionError::InvalidPhysicalExtruderMap`].
pub fn resolve_physical_extruder_map(scoped: &ScopedConfig) -> Result<Vec<u32>, ResolutionError> {
    const KEY: &str = "physical_extruder_map";
    let Some(value) = scoped.global().and_then(|delta| delta.values.get(KEY)) else {
        return Ok(Vec::new());
    };
    match slicer_ir::resolved_config::parse_physical_extruder_map(value) {
        Ok(map) => Ok(map),
        Err(ConfigResolutionError::OutOfRange { value, index, .. }) => {
            Err(ResolutionError::InvalidPhysicalExtruderMap {
                index: index.unwrap_or(0),
                value: value as i64,
            })
        }
        Err(ConfigResolutionError::TypeMismatch { key, .. }) => {
            let index = key
                .split_once('[')
                .and_then(|(_, rest)| rest.trim_end_matches(']').parse::<usize>().ok())
                .unwrap_or(0);
            Err(ResolutionError::InvalidPhysicalExtruderMap { index, value: -1 })
        }
        Err(other) => Err(ResolutionError::Application(other)),
    }
}

/// Convert an authored axis length into a count.
fn count_axis(len: usize) -> u32 {
    u32::try_from(len).unwrap_or(u32::MAX)
}

/// Convert a tool count into the length of a [`ToolTopology::filament_map`].
fn tool_slots(count: u32) -> usize {
    usize::try_from(count).unwrap_or(usize::MAX)
}

/// Resolve all applicable deltas in canonical precedence order, then run Phase B.
///
/// Precedence is global, object, the layer-range deltas covering
/// [`ResolutionTarget::layer_top_z`], modifiers in target order, paint semantics
/// in lexical order, the physical extruder selected by `filament_map`, and
/// finally the selected tool: `Global < Object < LayerRange < Modifier <
/// PaintSemantic < Extruder(e) < Tool(f)` (ADR-0075). A delta's presence,
/// including a value equal to the default, is always an override.
///
/// Every delta is validated against the registry's admission set for its scope
/// before merge or expansion. A scope whose delta states a denied key is
/// rejected whole: `ResolvedConfig::default()` is local to this call, so no
/// partially resolved config can escape.
pub fn resolve_scope_stack(
    registry: &ConfigSchemaRegistry,
    scoped: &ScopedConfig,
    target: &ResolutionTarget,
    expansion: &ExpansionContext,
) -> Result<ResolvedConfig, ResolutionError> {
    let mut config = ResolvedConfig::default();

    // Global is the only scope that is not statable per region, so it is not a
    // member of the `denied_scopes` vocabulary and admits every key.
    apply_delta(registry, &mut config, &ConfigScope::Global, scoped.global())?;
    apply_delta(
        registry,
        &mut config,
        &ConfigScope::Object(target.object_id.clone()),
        scoped.delta(&ConfigScope::Object(target.object_id.clone())),
    )?;

    // Layer-range deltas sit between object and modifier. The stored order is
    // already `(min_z, max_z, source_index)` ascending, which is also
    // `range_index` order, so a plain forward scan is canonical.
    // `layer_top_z: None` means no layer context: no range ever applies.
    // Membership is `LayerConfigRange::covers`, the single authority the
    // runtime kernel shares, so the two cannot disagree.
    if let Some(layer_top_z) = target.layer_top_z {
        for range in scoped.ranges_for(&target.object_id) {
            if range.covers(layer_top_z) {
                apply_delta(registry, &mut config, &range.scope, Some(&range.delta))?;
            }
        }
    }

    for modifier_id in &target.modifier_ids {
        let scope = ConfigScope::Modifier {
            object_id: target.object_id.clone(),
            modifier_id: modifier_id.clone(),
        };
        apply_delta(registry, &mut config, &scope, scoped.delta(&scope))?;
    }

    let mut paint_semantics = target.paint_semantics.clone();
    paint_semantics.sort();
    paint_semantics.dedup();
    for semantic in paint_semantics {
        let scope = ConfigScope::PaintSemantic(semantic);
        apply_delta(registry, &mut config, &scope, scoped.delta(&scope))?;
    }

    let extruder_index = target_extruder_index(scoped, target)?;
    if let Some(extruder_index) = extruder_index {
        let scope = ConfigScope::Extruder(extruder_index);
        apply_delta(registry, &mut config, &scope, scoped.delta(&scope))?;
    }

    if let Some(tool_index) = target.tool_index {
        let scope = ConfigScope::Tool(tool_index);
        apply_delta(registry, &mut config, &scope, scoped.delta(&scope))?;
    }

    seed_registry_defaults(registry, &mut config)?;

    expand_automatic_values(
        registry,
        &mut config,
        expansion,
        target.tool_index,
        extruder_index,
    )?;
    // Canonical `DynamicPrintConfig::normalize_fdm` raises an explicitly-set
    // `resolution` below 1 µm to 1 µm ("Resolution will be above 1um"). Applied
    // here, after every scope has landed, so the value the appendix discloses and
    // the tolerance the perimeter modules apply are the same number. The key
    // rides in the `extensions` carrier (see `ResolvedConfig::resolution`).
    if config.resolution() < slicer_ir::RESOLUTION_FLOOR_MM {
        config.extensions.insert(
            "resolution".to_owned(),
            slicer_ir::ConfigValue::Float(f64::from(slicer_ir::RESOLUTION_FLOOR_MM)),
        );
    }
    Ok(config)
}

/// Resolve the physical extruder a target's selected tool prints on (ADR-0075).
///
/// An explicit [`ResolutionTarget::extruder_index`] is authoritative. Otherwise
/// the index is derived here from the resolved `filament_map`, in this order:
///
/// 1. no `tool_index` on the target → `None` (no tool, no extruder tier);
/// 2. no per-extruder statement anywhere in the authored scope set → `None`,
///    because a print with no extruder tier has nothing to apply there and must
///    resolve exactly as it did before the tier existed;
/// 3. otherwise [`resolve_tool_topology`] on this target's tool, which
///    re-derives the map on each call.
///
/// So the runtime does **not** generally pass `extruder_index`: its producers
/// pass `None` and the index is derived per resolution, which is what keeps the
/// cached target key tool-only (see the packet's Step 2 deviations). The
/// derivation runs only when step 2 holds, so a print without per-extruder
/// statements pays nothing.
fn target_extruder_index(
    scoped: &ScopedConfig,
    target: &ResolutionTarget,
) -> Result<Option<u32>, ResolutionError> {
    if target.extruder_index.is_some() {
        return Ok(target.extruder_index);
    }
    let Some(tool_index) = target.tool_index else {
        return Ok(None);
    };
    if !scoped.has_extruder_scope() {
        return Ok(None);
    }
    let topology = resolve_tool_topology(scoped, &[tool_index])?;
    Ok(topology.extruder_for_tool(tool_index))
}

/// Return the zero-based range index carried by a layer-range scope.
fn layer_range_index(scope: &ConfigScope) -> u32 {
    match scope {
        ConfigScope::LayerRange { range_index, .. } => *range_index,
        _ => 0,
    }
}

/// Validate one object-level planning height before it feeds a profile.
///
/// The variant is named for the object height because that is its first and
/// most common trigger; every height read here (object height, resolved
/// `layer_height`, resolved `first_layer_height`) obeys the same
/// finite-and-positive contract.
fn validate_height(object_id: &str, height: f64) -> Result<(), ResolutionError> {
    if height.is_finite() && height > 0.0 {
        return Ok(());
    }
    Err(ResolutionError::InvalidObjectHeight {
        object_id: object_id.to_owned(),
        value: height.is_finite().then_some(height),
    })
}

/// Compose one object's contiguous layer-height profile over `[0, object_height)`.
///
/// The composed profile follows canonical `layer_height_profile_from_ranges`
/// (`Slicing.cpp`): the fixed first-layer interval `[0, first_layer_height)` is
/// retained first, representing world Z `[raft_offset, raft_offset +
/// first_layer_height)`. Authored range endpoints are world-space Z millimetres;
/// subtracting `raft_offset` translates them onto the object-local profile axis.
/// Ranges below that axis are skipped or clamped at zero. Ranges then iterate in
/// ascending authored `(min_z, max_z, range_index)` order, so an earlier-starting
/// range keeps an overlap and trims
/// a later range's low edge to the last retained high. Uncovered gaps — and the
/// tail up to `object_height` — use the resolved base `layer_height`. Adjacent
/// equal-height segments are coalesced, so the result is the minimal exact
/// cover of the profile.
///
/// Only `layer_height` values are read; other range keys are precedence inputs
/// for [`resolve_scope_stack`], not profile geometry.
///
/// # Errors
///
/// Returns [`ResolutionError::InvalidObjectHeight`] when `object_height` is
/// absent, non-finite, zero, or negative, and likewise when the object's
/// resolved `layer_height` or `first_layer_height` is non-finite or
/// non-positive. Resolution failures of the base scope stack propagate
/// unchanged.
pub fn query_layer_height_profile(
    registry: &ConfigSchemaRegistry,
    scoped: &ScopedConfig,
    object_id: &str,
    object_height: f64,
    raft_offset: f64,
    expansion: &ExpansionContext,
) -> Result<Vec<HeightProfileSegment>, ResolutionError> {
    validate_height(object_id, object_height)?;

    // Resolve the object's base scalars through the production scope stack so
    // the profile can never disagree with `ResolvedObjectLayerConfig`.
    let config = resolve_scope_stack(
        registry,
        scoped,
        &ResolutionTarget {
            object_id: object_id.to_owned(),
            ..ResolutionTarget::default()
        },
        expansion,
    )?;
    validate_height(object_id, config.layer_height)?;
    validate_height(object_id, config.initial_layer_print_height)?;

    // Retained coverage: the synthetic first-layer interval first, then each
    // range's surviving portion. `coverage_high` is the end of the last
    // retained interval.
    let mut retained = vec![HeightProfileSegment {
        z_start: 0.0,
        z_end: config.initial_layer_print_height,
        height: config.initial_layer_print_height,
    }];
    let mut coverage_high = config.initial_layer_print_height;

    let mut ranges: Vec<(f64, f64, u32, f64)> = scoped
        .ranges_for(&object_id.to_owned())
        .iter()
        .filter_map(|range| match range.delta.values.get("layer_height") {
            Some(ConfigValue::Float(height)) if height.is_finite() && *height > 0.0 => Some((
                range.min_z,
                range.max_z,
                layer_range_index(&range.scope),
                *height,
            )),
            _ => None,
        })
        .collect();
    ranges.sort_by(|first, second| {
        first
            .0
            .total_cmp(&second.0)
            .then_with(|| first.1.total_cmp(&second.1))
            .then_with(|| first.2.cmp(&second.2))
    });

    for (min_z, max_z, _, height) in ranges {
        let min_z = (min_z - raft_offset).max(0.0);
        let max_z = max_z - raft_offset;
        if max_z <= 0.0 {
            continue;
        }
        // A range fully inside retained coverage contributes nothing; this is
        // also what stops a range at `0.0` from duplicating the synthetic
        // first-layer interval.
        if max_z <= coverage_high {
            continue;
        }
        // The low edge is trimmed to the last retained high, so an
        // earlier-starting range keeps the overlap.
        retained.push(HeightProfileSegment {
            z_start: min_z.max(coverage_high),
            z_end: max_z,
            height,
        });
        coverage_high = max_z;
    }

    Ok(fill_profile_gaps(
        retained,
        coverage_high,
        object_height,
        config.layer_height,
    ))
}

/// Fill profile gaps with the base layer height and coalesce equal neighbours.
///
/// The retained segments are strictly ascending and non-overlapping; the
/// result covers `[0, max(object_height, coverage_high))` because a range may
/// extend past the object height and its retained interval is kept whole.
fn fill_profile_gaps(
    retained: Vec<HeightProfileSegment>,
    coverage_high: f64,
    object_height: f64,
    base_height: f64,
) -> Vec<HeightProfileSegment> {
    let target = object_height.max(coverage_high);
    let mut profile: Vec<HeightProfileSegment> = Vec::with_capacity(retained.len() + 1);
    let mut cursor = 0.0;

    for segment in retained {
        if segment.z_start > cursor {
            push_profile_segment(&mut profile, cursor, segment.z_start, base_height);
        }
        push_profile_segment(&mut profile, segment.z_start, segment.z_end, segment.height);
        cursor = segment.z_end;
    }
    if cursor < target {
        push_profile_segment(&mut profile, cursor, target, base_height);
    }
    profile
}

fn push_profile_segment(
    profile: &mut Vec<HeightProfileSegment>,
    z_start: f64,
    z_end: f64,
    height: f64,
) {
    if z_end <= z_start {
        return;
    }
    if let Some(last) = profile.last_mut() {
        if last.height == height && last.z_end == z_start {
            last.z_end = z_end;
            return;
        }
    }
    profile.push(HeightProfileSegment {
        z_start,
        z_end,
        height,
    });
}

/// Evaluate an object-local layer-top schedule from a composed profile.
///
/// The walk starts at Z=0 and repeatedly adds the height of the segment
/// containing a probe just **above** the current bottom (`z + 1e-9`), emitting
/// each new top while that layer's **midpoint** is still below
/// `object_height`. This is canonical `generate_object_layers` (`Slicing.cpp`),
/// which breaks its loop on `slice_z >= object_print_z_height` where
/// `slice_z = print_z + 0.5 × height`: an object whose height is not an exact
/// multiple of its layer height keeps a final layer whose print top overshoots
/// the object, exactly as canonical does (OrcaSlicer's 496th base layer with a
/// 99.2 top on a 99.1598 mm object).
///
/// Probing above the bottom (rather than testing the top itself against
/// `z_start <= z < z_end`) is what makes the walk cross a range boundary
/// exactly once. Canonical selects a layer's height from a probe inside the
/// layer for the same reason: `0.7 + 0.1` accumulates to `0.7999999999999999`,
/// one ULP below the `[0.4, 0.8)` end, so a half-open test on the top
/// re-selects the exhausted 0.1 mm segment and the object's final layer is
/// silently dropped. Probing past the boundary advances to the next segment,
/// whose height carries the schedule to the object top.
///
/// A probe outside every segment stops the walk defensively. The returned Zs
/// are object-local: no raft offset is applied here.
#[must_use]
pub fn layer_top_zs(segments: &[HeightProfileSegment], object_height: f64) -> Vec<f64> {
    const TOP_TOLERANCE: f64 = 1.0e-9;

    let mut tops = Vec::new();
    let mut z = 0.0;

    while let Some(segment) = segments.iter().find(|segment| {
        let probe = z + TOP_TOLERANCE;
        segment.z_start <= probe && probe < segment.z_end
    }) {
        // Profile construction never emits a non-positive height; a hand-built
        // list must not be able to hang the caller. `NaN <= 0.0` is false, so
        // the `is_nan` arm is required for a non-terminating guard.
        if segment.height.is_nan() || segment.height <= 0.0 {
            break;
        }
        // Canonical termination: the layer exists while its own slice plane
        // (the band midpoint) is strictly below the object height.
        let slice_z = z + 0.5 * segment.height;
        if slice_z >= object_height {
            break;
        }
        z += segment.height;
        tops.push(z);
    }

    tops
}

/// Resolve object planning inputs in object-id order for shared Z-grid construction.
///
/// All object heights are validated before any scope stack is resolved, so an
/// invalid height rejects the query atomically. Each record carries the
/// explicit object-local layer-top schedule derived from the object's composed
/// layer-height profile alongside the base scalars. All object configs resolve
/// before computing the shared raft offset, matching the guest's displacement
/// of every object by the highest raft top. Authored world-space range endpoints
/// are shifted by that offset before composition; the retained fixed first-layer
/// interval represents world Z `[raft_offset, raft_offset + first_layer_height)`.
pub fn query_z_grid(
    registry: &ConfigSchemaRegistry,
    scoped: &ScopedConfig,
    object_heights: &BTreeMap<String, f64>,
    expansion: &ExpansionContext,
) -> Result<Vec<ResolvedObjectLayerConfig>, ResolutionError> {
    for (object_id, object_height) in object_heights {
        if !object_height.is_finite() || *object_height <= 0.0 {
            return Err(ResolutionError::InvalidObjectHeight {
                object_id: object_id.clone(),
                value: object_height.is_finite().then_some(*object_height),
            });
        }
    }

    let configs = object_heights
        .iter()
        .map(|(object_id, object_height)| {
            let config = resolve_scope_stack(
                registry,
                scoped,
                &ResolutionTarget {
                    object_id: object_id.clone(),
                    ..ResolutionTarget::default()
                },
                expansion,
            )?;
            let support_raft_layers = support_raft_layers(&config)?;
            validate_height(object_id, config.layer_height)?;
            validate_height(object_id, config.initial_layer_print_height)?;
            Ok((object_id, *object_height, config, support_raft_layers))
        })
        .collect::<Result<Vec<_>, ResolutionError>>()?;

    // Mirror `raft_top` in modules/core-modules/layer-planner-default/src/lib.rs:
    // the guest adds this global displacement even to objects without a raft.
    let raft_offset = configs
        .iter()
        .filter(|(_, _, _, raft_layers)| *raft_layers > 0)
        .map(|(_, _, config, raft_layers)| {
            config.initial_layer_print_height
                + (f64::from(*raft_layers) - 1.0) * config.layer_height
        })
        .fold(0.0, f64::max);

    configs
        .into_iter()
        .map(|(object_id, object_height, config, support_raft_layers)| {
            let profile = query_layer_height_profile(
                registry,
                scoped,
                object_id,
                object_height,
                raft_offset,
                expansion,
            )?;

            Ok(ResolvedObjectLayerConfig {
                object_id: object_id.clone(),
                object_height,
                layer_height: config.layer_height,
                first_layer_height: config.initial_layer_print_height,
                support_raft_layers,
                layer_z_tops: layer_top_zs(&profile, object_height),
            })
        })
        .collect()
}

fn support_raft_layers(config: &ResolvedConfig) -> Result<u32, ResolutionError> {
    let Some(value) = config.extensions.get("support_raft_layers") else {
        return Ok(0);
    };

    match value {
        ConfigValue::Int(value) => u32::try_from(*value).map_err(|_| {
            ConfigResolutionError::OutOfRange {
                key: "support_raft_layers".to_owned(),
                value: *value as f64,
                min: Some(0.0),
                max: Some(f64::from(u32::MAX)),
                index: None,
            }
            .into()
        }),
        other => Err(ConfigResolutionError::TypeMismatch {
            key: "support_raft_layers".to_owned(),
            expected: "Int",
            actual: config_value_name(other).to_owned(),
        }
        .into()),
    }
}

fn config_value_name(value: &ConfigValue) -> &'static str {
    match value {
        ConfigValue::Bool(_) => "Bool",
        ConfigValue::Int(_) => "Int",
        ConfigValue::Float(_) => "Float",
        ConfigValue::String(_) => "String",
        ConfigValue::Percent(_) => "Percent",
        ConfigValue::FloatOrPercent { .. } => "FloatOrPercent",
        ConfigValue::List(_) => "List",
    }
}

#[cfg(test)]
mod tests {
    use super::resolved_target_key;

    #[test]
    fn target_key_encoding_is_stable() {
        assert_eq!(
            resolved_target_key(
                "object-1",
                &["m1".to_owned()],
                &["material".to_owned()],
                Some(2),
            ),
            "\0resolved-target:8:object-1|2:m1,|8:material,|2"
        );
    }

    #[test]
    fn target_key_without_scopes_is_the_object_id() {
        assert_eq!(resolved_target_key("object-1", &[], &[], None), "object-1");
    }

    #[test]
    fn target_key_distinguishes_every_dimension() {
        let base = resolved_target_key("object-1", &[], &[], None);
        assert_ne!(
            base,
            resolved_target_key("object-1", &["m1".to_owned()], &[], None)
        );
        assert_ne!(
            base,
            resolved_target_key("object-1", &[], &["material".to_owned()], None)
        );
        assert_ne!(base, resolved_target_key("object-1", &[], &[], Some(0)));
    }

    #[test]
    fn target_key_preserves_component_order() {
        assert_ne!(
            resolved_target_key("object-1", &["a".to_owned(), "b".to_owned()], &[], None),
            resolved_target_key("object-1", &["b".to_owned(), "a".to_owned()], &[], None),
        );
    }

    #[test]
    fn target_key_length_prefix_prevents_delimiter_collisions() {
        // A naive `object|modifier` join would make these two keys equal.
        let object_contains_delimiter =
            resolved_target_key("object|1", &["a".to_owned()], &[], None);
        let modifier_contains_delimiter =
            resolved_target_key("object", &["1|a".to_owned()], &[], None);
        assert_ne!(object_contains_delimiter, modifier_contains_delimiter);
    }

    use super::{canonical_lightning_width, CanonicalLightningWidthError};
    use crate::{
        assemble_registry, ConfigIngestor, ConfigSchemaRegistry, ConfigScope, HostChannels,
        ModuleDeclaration, ScopedConfig,
    };
    use slicer_ir::config_schema::{ConfigFieldEntry, ConfigSchema, VectorScope};
    use slicer_ir::ConfigValue;
    use std::collections::HashMap;

    fn width_registry_with_sparse_default(sparse_default: Option<&str>) -> ConfigSchemaRegistry {
        let mut schema = ConfigSchema::default();
        for (key, field_type, default) in [
            ("nozzle_diameter", "float", Some("0.4")),
            ("line_width", "float", Some("0.0")),
            (
                "sparse_infill_line_width",
                "float_or_percent",
                sparse_default,
            ),
        ] {
            schema.entries.insert(
                key.to_owned(),
                ConfigFieldEntry {
                    field_type: field_type.to_owned(),
                    default: default.map(str::to_owned),
                    vector_scope: if key == "nozzle_diameter" {
                        VectorScope::Extruder
                    } else {
                        VectorScope::None
                    },
                    ..ConfigFieldEntry::default()
                },
            );
        }
        assemble_registry(
            &[ModuleDeclaration {
                module_id: "dev.pinch.test.canonical-lightning-width".to_owned(),
                schema,
                ..ModuleDeclaration::default()
            }],
            &HostChannels::from_parts(Vec::new(), Vec::new(), Vec::new()),
        )
        .expect("canonical-width fixture registry must be valid")
        .registry
    }

    fn width_registry() -> ConfigSchemaRegistry {
        width_registry_with_sparse_default(Some("0.0"))
    }

    fn ingested_scoped(
        registry: &ConfigSchemaRegistry,
        global: HashMap<String, ConfigValue>,
        objects: &[(&str, HashMap<String, ConfigValue>)],
    ) -> ScopedConfig {
        let mut ingestor = ConfigIngestor::tolerant(registry);
        ingestor
            .ingest_delta(ConfigScope::Global, &global)
            .expect("global fixture ingestion");
        for (object_id, values) in objects {
            ingestor
                .ingest_delta(ConfigScope::Object((*object_id).to_owned()), values)
                .expect("object fixture ingestion");
        }
        ingestor.finish().scoped
    }

    fn manual_scoped(scope: ConfigScope, key: &str, value: ConfigValue) -> ScopedConfig {
        ScopedConfig {
            deltas: std::collections::BTreeMap::from([(
                scope,
                crate::ScopeDelta {
                    values: std::collections::BTreeMap::from([(key.to_owned(), value)]),
                },
            )]),
            ..ScopedConfig::default()
        }
    }

    fn assert_width(scoped: &ScopedConfig, object_id: &str, expected: f64) {
        let actual = canonical_lightning_width(&width_registry(), scoped, object_id)
            .expect("canonical width derivation");
        assert!(
            (actual - expected).abs() <= 1.0e-12,
            "object {object_id}: expected {expected}, got {actual}"
        );
    }

    #[test]
    fn canonical_width_auto_percent_and_literal_match_canonical() {
        let auto = ingested_scoped(
            &width_registry(),
            HashMap::from([("nozzle_diameter".to_owned(), ConfigValue::Float(0.6))]),
            &[],
        );
        assert_width(&auto, "object", 0.675);

        let percent = ingested_scoped(
            &width_registry(),
            HashMap::from([
                ("nozzle_diameter".to_owned(), ConfigValue::Float(0.6)),
                (
                    "sparse_infill_line_width".to_owned(),
                    ConfigValue::FloatOrPercent {
                        value: 150.0,
                        is_percent: true,
                    },
                ),
            ]),
            &[],
        );
        assert_width(&percent, "object", 0.9);

        let literal = ingested_scoped(
            &width_registry(),
            HashMap::from([
                ("nozzle_diameter".to_owned(), ConfigValue::Float(0.6)),
                (
                    "sparse_infill_line_width".to_owned(),
                    ConfigValue::Float(0.5),
                ),
            ]),
            &[],
        );
        assert_width(&literal, "object", 0.5);
    }

    #[test]
    fn canonical_width_uses_mixed_and_configured_but_unused_extruders() {
        let mixed = ingested_scoped(
            &width_registry(),
            HashMap::from([(
                "nozzle_diameter".to_owned(),
                ConfigValue::List(vec![ConfigValue::Float(0.4), ConfigValue::Float(0.6)]),
            )]),
            &[],
        );
        assert_width(&mixed, "object", 0.675);
        assert!(
            mixed
                .delta(&ConfigScope::Extruder(1))
                .is_some_and(|delta| delta.values.contains_key("nozzle_diameter")),
            "the real ingestor must retain the second raw nozzle at Extruder(1)"
        );

        for (sparse, expected) in [
            (ConfigValue::Float(0.0), 0.9),
            (
                ConfigValue::FloatOrPercent {
                    value: 150.0,
                    is_percent: true,
                },
                1.2,
            ),
        ] {
            let unused = ingested_scoped(
                &width_registry(),
                HashMap::from([
                    (
                        "nozzle_diameter".to_owned(),
                        ConfigValue::List(vec![ConfigValue::Float(0.4), ConfigValue::Float(0.8)]),
                    ),
                    ("sparse_infill_line_width".to_owned(), sparse),
                ]),
                &[],
            );
            assert_width(&unused, "object", expected);
        }
    }

    #[test]
    fn canonical_width_literals_are_base_independent_and_object_values_win() {
        for nozzle in [0.4, 0.6, 0.8] {
            for (sparse, line) in [
                (ConfigValue::Float(0.5), ConfigValue::Float(0.0)),
                (ConfigValue::Float(0.0), ConfigValue::Float(0.5)),
            ] {
                let scoped = ingested_scoped(
                    &width_registry(),
                    HashMap::from([
                        ("nozzle_diameter".to_owned(), ConfigValue::Float(nozzle)),
                        ("sparse_infill_line_width".to_owned(), sparse),
                        ("line_width".to_owned(), line),
                    ]),
                    &[],
                );
                assert_width(&scoped, "object", 0.5);
            }
        }

        let scoped = ingested_scoped(
            &width_registry(),
            HashMap::from([("nozzle_diameter".to_owned(), ConfigValue::Float(0.6))]),
            &[(
                "object",
                HashMap::from([(
                    "sparse_infill_line_width".to_owned(),
                    ConfigValue::FloatOrPercent {
                        value: 150.0,
                        is_percent: true,
                    },
                )]),
            )],
        );
        assert_width(&scoped, "object", 0.9);
        assert_width(&scoped, "other-object", 0.675);
    }

    #[test]
    fn canonical_width_unwraps_single_element_list_and_rejects_other_lists() {
        let literal = manual_scoped(
            ConfigScope::Global,
            "sparse_infill_line_width",
            ConfigValue::List(vec![ConfigValue::String("0.5".to_string())]),
        );
        assert_width(&literal, "object", 0.5);

        let percent = manual_scoped(
            ConfigScope::Global,
            "sparse_infill_line_width",
            ConfigValue::List(vec![ConfigValue::FloatOrPercent {
                value: 150.0,
                is_percent: true,
            }]),
        );
        assert_width(&percent, "object", 0.6);

        for values in [
            Vec::new(),
            vec![ConfigValue::Float(0.5), ConfigValue::Float(0.6)],
        ] {
            let invalid = manual_scoped(
                ConfigScope::Global,
                "sparse_infill_line_width",
                ConfigValue::List(values),
            );
            assert!(matches!(
                canonical_lightning_width(&width_registry(), &invalid, "object"),
                Err(CanonicalLightningWidthError::InvalidInput { key, .. })
                    if key == "sparse_infill_line_width"
            ));
        }
    }

    #[test]
    fn canonical_width_rejects_invalid_and_absent_sources() {
        let wrong_type = manual_scoped(
            ConfigScope::Global,
            "sparse_infill_line_width",
            ConfigValue::Bool(true),
        );
        assert!(matches!(
            canonical_lightning_width(&width_registry(), &wrong_type, "object"),
            Err(CanonicalLightningWidthError::InvalidInput { key, .. })
                if key == "sparse_infill_line_width"
        ));

        let non_finite = manual_scoped(
            ConfigScope::Global,
            "line_width",
            ConfigValue::Float(f64::NAN),
        );
        assert!(canonical_lightning_width(&width_registry(), &non_finite, "object").is_err());

        let negative = manual_scoped(
            ConfigScope::Global,
            "sparse_infill_line_width",
            ConfigValue::Float(-0.1),
        );
        assert!(canonical_lightning_width(&width_registry(), &negative, "object").is_err());

        let bad_nozzle = manual_scoped(
            ConfigScope::Global,
            "nozzle_diameter",
            ConfigValue::Float(0.0),
        );
        assert!(matches!(
            canonical_lightning_width(&width_registry(), &bad_nozzle, "object"),
            Err(CanonicalLightningWidthError::InvalidInput { key, .. })
                if key == "nozzle_diameter"
        ));

        let absent = canonical_lightning_width(
            &width_registry_with_sparse_default(None),
            &ScopedConfig::default(),
            "object",
        );
        assert!(matches!(
            absent,
            Err(CanonicalLightningWidthError::MissingSource { key, .. })
                if key == "sparse_infill_line_width"
        ));
    }
}
