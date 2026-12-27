//! Pure format-import normalization hooks.
//!
//! Archive and XML reading stays in `slicer-model-io`. Frontend-specific key or
//! enum spelling rules are supplied by the caller through this trait, keeping
//! those rules out of the shared format importer.

use std::collections::{BTreeMap, HashMap};

use slicer_ir::ConfigValue;

/// Pure key/value normalization applied while importing structured 3MF metadata.
pub trait ImportNormalization {
    /// Return the canonical key for an authored metadata key.
    fn normalize_key(&self, key: &str) -> String;
    /// Return the canonical value for an authored string value.
    ///
    /// `key` is the already-normalized key.
    fn normalize_value(&self, key: &str, value: &str) -> String;
}

/// Identity normalization used by the existing path-based APIs.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopImportNormalization;

impl ImportNormalization for NoopImportNormalization {
    fn normalize_key(&self, key: &str) -> String {
        key.to_string()
    }

    fn normalize_value(&self, _key: &str, value: &str) -> String {
        value.to_string()
    }
}

/// Normalize a string map, rebuilding it with normalized keys and values.
#[must_use]
pub fn normalize_string_map(
    values: &BTreeMap<String, String>,
    normalizer: &dyn ImportNormalization,
) -> BTreeMap<String, String> {
    values
        .iter()
        .map(|(key, value)| {
            let key = normalizer.normalize_key(key);
            let value = normalizer.normalize_value(&key, value);
            (key, value)
        })
        .collect()
}

/// Normalize a typed config map, including strings nested in lists.
#[must_use]
pub fn normalize_config_map(
    values: &HashMap<String, ConfigValue>,
    normalizer: &dyn ImportNormalization,
) -> HashMap<String, ConfigValue> {
    values
        .iter()
        .map(|(key, value)| {
            let key = normalizer.normalize_key(key);
            let value = normalize_config_value(&key, value, normalizer);
            (key, value)
        })
        .collect()
}

/// Normalize one typed config value without guessing scalar types.
#[must_use]
pub fn normalize_config_value(
    key: &str,
    value: &ConfigValue,
    normalizer: &dyn ImportNormalization,
) -> ConfigValue {
    match value {
        ConfigValue::String(value) => ConfigValue::String(normalizer.normalize_value(key, value)),
        ConfigValue::List(values) => ConfigValue::List(
            values
                .iter()
                .map(|value| normalize_config_value(key, value, normalizer))
                .collect(),
        ),
        other => other.clone(),
    }
}
