//! Shared config-schema carriers for module declarations.

use std::collections::BTreeMap;

use crate::slice_ir::ConfigValue;

/// Helper for serde skip_serializing_if on bool.
fn is_false(b: &bool) -> bool {
    !*b
}

/// Which index axis an authored OrcaSlicer array on a scalar key explodes into
/// (ADR-0075).
///
/// Schema metadata only: it is reconciled by `slicer_config::assemble_registry`
/// across host and module declarers.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum VectorScope {
    /// Not a per-index vector.
    #[default]
    None,
    /// Per-filament / per-tool vector.
    Tool,
    /// Per-extruder (physical toolhead) vector.
    Extruder,
}

/// A single config field entry parsed from a module manifest `[config.schema]`
/// table entry.
///
/// Mirrors the fields defined in `docs/03_wit_and_manifest.md` § Config Field
/// Types Reference. The `type` field is required; all others are optional and
/// serialize as `null` when absent.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize)]
pub struct ConfigFieldEntry {
    /// Field type string — must be one of: `"bool"`, `"int"`, `"float"`,
    /// `"string"`, `"enum"`, `"float-list"`, `"string-list"`.
    pub field_type: String,
    /// Default value as a string representation.
    pub default: Option<String>,
    /// Parsed `default` for `"percent"` / `"float_or_percent"` field types,
    /// retained from `parse_percent_default` rather than discarded
    /// (packet 185 / DEV-100). `None` for every other field type. Skipped in
    /// serialization so the config-schema wire shape is unchanged.
    #[serde(skip)]
    pub parsed_default: Option<ConfigValue>,
    /// Minimum for int/float fields.
    pub min: Option<f64>,
    /// Maximum for int/float fields.
    pub max: Option<f64>,
    /// Step for int/float fields.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
    /// UI display name.
    pub display: Option<String>,
    /// UI tooltip / description.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// UI grouping hint.
    pub group: Option<String>,
    /// Unit hint (`"mm"`, `"ratio"`, `"degrees"`, `"mm/s"`, `"ms"`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// Whether this is an advanced setting (hidden by default).
    #[serde(skip_serializing_if = "is_false")]
    pub advanced: bool,
    /// Allowed values for `"enum"` fields.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub values: Option<Vec<String>>,
    /// Max length for `"string"` fields.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_length: Option<usize>,
    /// Min list length for list fields.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_list_length: Option<usize>,
    /// Max list length for list fields.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_list_length: Option<usize>,
    /// UI taxonomy tags for sub-tab filtering and search. Free-form strings;
    /// see `docs/03_wit_and_manifest.md` for conventions. Empty by default.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Whether this field is a selector.
    #[serde(default)]
    pub selector: bool,
    /// Base config key used to resolve relative values.
    #[serde(default)]
    pub base_key: Option<String>,
    /// Scopes in which this field is not statable.
    #[serde(default)]
    pub denied_scopes: Vec<String>,
    /// Whether this field is omitted from the resolved config block.
    /// Driven by the manifest's `config_block = false`; the default `false`
    /// here means the field is emitted. Skipped in serialization so the
    /// config-schema wire shape is unchanged.
    #[serde(skip)]
    pub omit_from_config_block: bool,
    /// Array explosion axis (ADR-0075). [`VectorScope::None`] means unstated.
    /// Skipped in serialization so the config-schema wire shape is unchanged.
    #[serde(default, skip)]
    pub vector_scope: VectorScope,
}

/// Full config schema for a module, holding all field entries.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize)]
pub struct ConfigSchema {
    /// Parsed field entries keyed by field name.
    pub entries: BTreeMap<String, ConfigFieldEntry>,
}

/// Legacy config-key spellings and the canonical key each resolves to.
///
/// This table is the single alias authority. It lives in `slicer-ir` because
/// the per-tool / per-extruder child views ([`crate::ConfigView::with_scoped_tiers`])
/// must resolve a module's declared legacy spelling against a tier source that
/// holds only the canonical name, and `slicer-config` depends on this crate
/// rather than the other way round. `slicer_config::CONFIG_KEY_ALIASES` and
/// `slicer_config::canonical_config_key` re-export it, so ingestion,
/// canonicalization and both-spellings conflict detection
/// (`slicer_scheduler::config_resolution::reject_alias_conflicts`) keep one
/// authority.
///
/// Entries are `(legacy, canonical)`. Supplying **both** spellings in one
/// source is rejected rather than silently resolved: with a `HashMap` source
/// there is no defined ordering between the two keys, so last-writer-wins
/// would make the resolved value depend on hash iteration order —
/// non-deterministic across runs.
pub const CONFIG_KEY_ALIASES: [(&str, &str); 3] = [
    ("first_layer_line_width", "initial_layer_line_width"),
    // Renamed to the canonical OrcaSlicer spelling (`PrintConfig.cpp`'s
    // `support_threshold_angle`); the old in-tree name stays accepted so
    // existing profiles and 3MF project settings keep resolving.
    ("support_overhang_angle", "support_threshold_angle"),
    // Adopted the canonical OrcaSlicer `spiral_mode` spelling (packet 25);
    // the old in-tree `spiral_vase` spelling resolves through this alias.
    ("spiral_vase", "spiral_mode"),
];

/// Resolve a legacy key spelling to its canonical key.
#[must_use]
pub fn canonical_config_key(key: &str) -> &str {
    for (legacy, canonical) in CONFIG_KEY_ALIASES {
        if key == legacy {
            return canonical;
        }
    }
    key
}
