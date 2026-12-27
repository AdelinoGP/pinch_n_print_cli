// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/PresetBundle.cpp and src/libslic3r/Preset.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! In-memory Orca vendor/user JSON profile adapter.

use serde_json::{Map, Value};

use super::{
    CompatibilityPredicate, PnpProfile, PnpProfileRegistry, ProfileError, ProfileKind,
    ProfileSettings, PNP_PROFILE_SCHEMA_VERSION,
};

/// Import one Orca `machine`, `filament`, or `process` JSON document.
///
/// A document with `inherits` requires its parent through
/// [`import_orca_profile_chain`] or [`import_orca_profile_with_parents`].
pub fn import_orca_profile(bytes: &[u8]) -> Result<PnpProfile, ProfileError> {
    let mut imported = import_orca_profile_chain(&[bytes])?;
    imported
        .pop()
        .ok_or_else(|| ProfileError::InvalidProfile("no Orca profile was imported".to_owned()))
}

/// Import and resolve an ordered set of Orca JSON documents in memory.
///
/// Parents may appear before or after children. Lookup accepts either the
/// canonical ID or the original same-kind Orca profile name, and every returned
/// document is inheritance-flattened in the same order as the input.
pub fn import_orca_profile_chain<B: AsRef<[u8]>>(
    documents: &[B],
) -> Result<Vec<PnpProfile>, ProfileError> {
    let parsed = documents
        .iter()
        .map(|bytes| parse_orca_profile(bytes.as_ref()))
        .collect::<Result<Vec<_>, _>>()?;
    let ids: Vec<String> = parsed.iter().map(|profile| profile.id.clone()).collect();
    let registry = PnpProfileRegistry::from_profiles(parsed)?;
    ids.iter()
        .map(|id| registry.resolve(id))
        .collect::<Result<Vec<_>, _>>()
}

/// Import one Orca JSON value by serializing it to the same byte-slice path.
pub fn import_orca_profile_value(value: &Value) -> Result<PnpProfile, ProfileError> {
    import_orca_profile(&serde_json::to_vec(value)?)
}

/// Import one Orca document against already parsed canonical parent profiles.
pub fn import_orca_profile_with_parents(
    bytes: &[u8],
    parents: &[PnpProfile],
) -> Result<PnpProfile, ProfileError> {
    let profile = parse_orca_profile(bytes)?;
    let mut registry = PnpProfileRegistry::from_profiles(parents.iter().cloned())?;
    if registry.get(&profile.id).is_some() {
        return Err(ProfileError::DuplicateProfile(profile.id));
    }
    let id = profile.id.clone();
    registry.insert(profile);
    registry.resolve(&id)
}

fn parse_orca_profile(bytes: &[u8]) -> Result<PnpProfile, ProfileError> {
    let value: Value = serde_json::from_slice(bytes)?;
    let object = value.as_object().ok_or_else(|| {
        ProfileError::InvalidProfile("Orca profile JSON must be an object".to_owned())
    })?;
    let kind = parse_kind(object.get("type"))?;
    let name = required_nonempty_string(object, "name")?;
    let setting_id = object
        .get("setting_id")
        .and_then(Value::as_str)
        .filter(|id| !id.trim().is_empty());
    let id = setting_id.map_or_else(|| slugify(&name), str::to_owned);
    let inherits = object
        .get("inherits")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|parent| !parent.is_empty())
        .map(str::to_owned);

    let mut compatible_printers = compatibility(object.get("compatible_printers"));
    if compatible_printers.is_none() {
        compatible_printers = compatibility(object.get("compatible_printers_condition"));
    }
    let mut compatible_filaments = compatibility(object.get("compatible_filaments"));
    if compatible_filaments.is_none() {
        compatible_filaments = compatibility(object.get("compatible_filaments_condition"));
    }

    let mut settings = ProfileSettings::new();
    if let Some(nested) = object.get("settings").and_then(Value::as_object) {
        import_settings(nested, &mut settings);
    }
    import_settings(object, &mut settings);

    let unknown_settings = object
        .get("unknown_settings")
        .and_then(Value::as_object)
        .map(|values| {
            values
                .iter()
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect()
        })
        .unwrap_or_default();

    let mut additional_fields = Map::new();
    for (key, value) in object {
        if is_provenance_metadata(key) {
            additional_fields.insert(key.clone(), value.clone());
        }
    }

    let profile = PnpProfile {
        schema_version: PNP_PROFILE_SCHEMA_VERSION.to_owned(),
        id,
        name,
        kind,
        inherits,
        compatible_printers,
        compatible_filaments,
        settings,
        unknown_settings,
        additional_fields: additional_fields.into_iter().collect(),
    };
    profile.validate()?;
    Ok(profile)
}

fn parse_kind(value: Option<&Value>) -> Result<ProfileKind, ProfileError> {
    let kind = value.and_then(Value::as_str).ok_or_else(|| {
        ProfileError::InvalidProfile("Orca profile type must be a string".to_owned())
    })?;
    match kind {
        "machine" | "printer" => Ok(ProfileKind::Printer),
        "filament" => Ok(ProfileKind::Filament),
        "process" | "print" => Ok(ProfileKind::Process),
        _ => Err(ProfileError::InvalidProfile(format!(
            "unsupported Orca profile type {kind:?}"
        ))),
    }
}

fn required_nonempty_string(
    object: &Map<String, Value>,
    key: &str,
) -> Result<String, ProfileError> {
    object
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| {
            ProfileError::InvalidProfile(format!("Orca profile {key} must be a non-empty string"))
        })
}

fn compatibility(value: Option<&Value>) -> Option<CompatibilityPredicate> {
    match value {
        None | Some(Value::Null) => None,
        Some(Value::Array(items)) if items.is_empty() => None,
        Some(Value::String(text)) if text.trim().is_empty() => None,
        Some(value) => Some(CompatibilityPredicate(value.clone())),
    }
}

fn import_settings(object: &Map<String, Value>, settings: &mut ProfileSettings) {
    for (key, value) in object {
        if is_orca_metadata(key) || key == "settings" {
            continue;
        }
        if let Some(normalized) = normalize_setting(value) {
            settings.insert(key.clone(), normalized);
        } else {
            settings.remove(key);
        }
    }
}

fn is_mapped_metadata(key: &str) -> bool {
    matches!(
        key,
        "type"
            | "name"
            | "inherits"
            | "setting_id"
            | "compatible_printers"
            | "compatible_printers_condition"
            | "compatible_filaments"
            | "compatible_filaments_condition"
            | "unknown_settings"
            | "schema_version"
            | "id"
            | "kind"
    )
}

fn is_orca_metadata(key: &str) -> bool {
    is_mapped_metadata(key) || is_provenance_metadata(key)
}

fn is_provenance_metadata(key: &str) -> bool {
    matches!(
        key,
        "from"
            | "instantiation"
            | "filament_id"
            | "renamed_from"
            | "compatible_prints"
            | "compatible_prints_condition"
            | "m_excluded_from"
    )
}

fn normalize_setting(value: &Value) -> Option<Value> {
    match value {
        Value::Null => None,
        Value::String(text) if text.trim() == "nil" => None,
        Value::Array(items) => {
            let mut normalized: Vec<Value> = items
                .iter()
                .filter(|item| !is_nil(item))
                .map(normalize_scalar)
                .collect();
            match normalized.len() {
                0 => None,
                1 => normalized.pop(),
                _ => Some(Value::Array(normalized)),
            }
        }
        _ => Some(normalize_scalar(value)),
    }
}

fn is_nil(value: &Value) -> bool {
    value
        .as_str()
        .is_some_and(|text| text.trim().eq_ignore_ascii_case("nil"))
}

fn normalize_scalar(value: &Value) -> Value {
    let Value::String(text) = value else {
        return value.clone();
    };
    let trimmed = text.trim();
    if trimmed.eq_ignore_ascii_case("true") {
        return Value::Bool(true);
    }
    if trimmed.eq_ignore_ascii_case("false") {
        return Value::Bool(false);
    }
    if let Ok(integer) = trimmed.parse::<i64>() {
        return Value::from(integer);
    }
    if let Ok(float) = trimmed.parse::<f64>() {
        if float.is_finite() {
            if let Some(number) = serde_json::Number::from_f64(float) {
                return Value::Number(number);
            }
        }
    }
    Value::String(text.clone())
}

fn slugify(name: &str) -> String {
    let mut slug = String::with_capacity(name.len());
    let mut separator = false;
    for character in name.chars() {
        if character.is_ascii_alphanumeric() {
            if separator && !slug.is_empty() {
                slug.push('-');
            }
            separator = false;
            slug.push(character.to_ascii_lowercase());
        } else {
            separator = true;
        }
    }
    let slug = slug.trim_matches('-').to_owned();
    if slug.is_empty() {
        "orca-profile".to_owned()
    } else {
        slug
    }
}
