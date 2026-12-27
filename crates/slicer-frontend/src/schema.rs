//! Canonical schema and full module catalog wire types (`config-schema` 1.6.0).
//!
//! These types own the JSON shape emitted by `pnp_cli module config-schema`
//! and consumed by every frontend. The `1.6.0` document is additive over
//! `1.5.0`: `schema[]`, `host[]`, `capabilities`, and `modules[]` keep their
//! previous shape, module entries gain lifecycle state, and the new top-level
//! `claims[]` array advertises selectable role-claim holders.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Wire-format version of the canonical `config-schema` document.
///
/// History: `1.4.0` added `capabilities.scad`; `1.5.0` adds the full
/// `modules[]` catalog and additive per-field metadata (`internal`,
/// `required`, override granularity, `value_labels`, `ui_placement`,
/// `visible_if`); `1.6.0` adds module lifecycle state and `claims[]`.
pub const CONFIG_SCHEMA_WIRE_VERSION: &str = "1.6.0";

/// Build-time host capabilities advertised by `config-schema` (1.4.0+).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchemaCapabilities {
    /// Whether OpenSCAD ingestion is compiled into the host (`pnp-cli/scad`).
    #[serde(default)]
    pub scad: bool,
}

/// Typed UI placement hint for one config field (`ui_placement`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiPlacement {
    /// Target settings tab, e.g. `"Walls"` or `"Infill"`.
    pub tab: String,
    /// Optional section inside the tab.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    /// Optional group inside the section.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Ordering hint within the target placement (lower sorts first).
    #[serde(default)]
    pub order: i32,
}

impl UiPlacement {
    /// Build a placement targeting `tab` with default ordering.
    #[must_use]
    pub fn tab(tab: impl Into<String>) -> Self {
        Self {
            tab: tab.into(),
            section: None,
            group: None,
            order: 0,
        }
    }
}

/// Declarative conditional-visibility predicate (`visible_if`).
///
/// JSON shapes:
/// - `{"key": "wall_sequence", "eq": "InnerOuter"}`
/// - `{"key": "wall_sequence", "ne": "InnerOuter"}`
/// - `{"key": "pattern", "in": ["grid", "gyroid"]}`
/// - `{"key": "enable_support", "truthy": true}`
/// - `{"all": [ <predicate>, ... ]}`
/// - `{"any": [ <predicate>, ... ]}`
///
/// Unknown predicate objects are preserved verbatim as [`VisibleIf::Unknown`]
/// and evaluate to **visible** (`true`), so a newer writer's predicate can
/// never hide a setting from an older frontend.
#[derive(Debug, Clone, PartialEq)]
pub enum VisibleIf {
    /// Visible when `key` equals `value`.
    Eq {
        /// Config key inspected by the predicate.
        key: String,
        /// Expected value.
        value: Value,
    },
    /// Visible when `key` does not equal `value`.
    Ne {
        /// Config key inspected by the predicate.
        key: String,
        /// Value that hides the field.
        value: Value,
    },
    /// Visible when `key` is one of `values`.
    In {
        /// Config key inspected by the predicate.
        key: String,
        /// Allowed values.
        values: Vec<Value>,
    },
    /// Visible when `key` truthiness matches `value`.
    Truthy {
        /// Config key inspected by the predicate.
        key: String,
        /// Expected truthiness (`true` = truthy, `false` = falsy).
        value: bool,
    },
    /// Visible when every child predicate is visible.
    All(Vec<VisibleIf>),
    /// Visible when any child predicate is visible.
    Any(Vec<VisibleIf>),
    /// Unrecognized predicate, preserved verbatim and treated as visible.
    Unknown(Value),
}

impl VisibleIf {
    /// Parse a predicate from its JSON representation.
    ///
    /// Never fails: unrecognized shapes become [`VisibleIf::Unknown`].
    #[must_use]
    pub fn from_json(raw: &Value) -> Self {
        let Some(object) = raw.as_object() else {
            return VisibleIf::Unknown(raw.clone());
        };
        if let Some(all) = object.get("all").and_then(Value::as_array) {
            if object.len() == 1 {
                return VisibleIf::All(all.iter().map(VisibleIf::from_json).collect());
            }
        }
        if let Some(any) = object.get("any").and_then(Value::as_array) {
            if object.len() == 1 {
                return VisibleIf::Any(any.iter().map(VisibleIf::from_json).collect());
            }
        }
        let Some(key) = object.get("key").and_then(Value::as_str) else {
            return VisibleIf::Unknown(raw.clone());
        };
        if object.len() == 2 {
            if let Some(value) = object.get("eq") {
                return VisibleIf::Eq {
                    key: key.to_owned(),
                    value: value.clone(),
                };
            }
            if let Some(value) = object.get("ne") {
                return VisibleIf::Ne {
                    key: key.to_owned(),
                    value: value.clone(),
                };
            }
            if let Some(values) = object.get("in").and_then(Value::as_array) {
                return VisibleIf::In {
                    key: key.to_owned(),
                    values: values.clone(),
                };
            }
            if let Some(value) = object.get("truthy").and_then(Value::as_bool) {
                return VisibleIf::Truthy {
                    key: key.to_owned(),
                    value,
                };
            }
        }
        VisibleIf::Unknown(raw.clone())
    }

    /// Render the predicate back to its JSON representation.
    #[must_use]
    pub fn to_json(&self) -> Value {
        match self {
            VisibleIf::Eq { key, value } => {
                serde_json::json!({ "key": key, "eq": value })
            }
            VisibleIf::Ne { key, value } => {
                serde_json::json!({ "key": key, "ne": value })
            }
            VisibleIf::In { key, values } => {
                serde_json::json!({ "key": key, "in": values })
            }
            VisibleIf::Truthy { key, value } => {
                serde_json::json!({ "key": key, "truthy": value })
            }
            VisibleIf::All(children) => {
                let items: Vec<Value> = children.iter().map(VisibleIf::to_json).collect();
                serde_json::json!({ "all": items })
            }
            VisibleIf::Any(children) => {
                let items: Vec<Value> = children.iter().map(VisibleIf::to_json).collect();
                serde_json::json!({ "any": items })
            }
            VisibleIf::Unknown(raw) => raw.clone(),
        }
    }

    /// Evaluate visibility against a config-key lookup.
    ///
    /// Unknown predicates (and empty `all`/`any` groups) default to visible.
    /// A missing key is treated as non-matching for `eq`/`ne`/`in` and falsy
    /// for `truthy`.
    #[must_use]
    pub fn evaluate(&self, lookup: &dyn Fn(&str) -> Option<Value>) -> bool {
        match self {
            VisibleIf::All(children) => children.iter().all(|child| child.evaluate(lookup)),
            VisibleIf::Any(children) => {
                children.is_empty() || children.iter().any(|child| child.evaluate(lookup))
            }
            VisibleIf::Unknown(_) => true,
            VisibleIf::Eq { key, value } => {
                lookup(key).is_some_and(|actual| loose_eq(&actual, value))
            }
            VisibleIf::Ne { key, value } => {
                lookup(key).is_some_and(|actual| !loose_eq(&actual, value))
            }
            VisibleIf::In { key, values } => lookup(key)
                .is_some_and(|actual| values.iter().any(|candidate| loose_eq(&actual, candidate))),
            VisibleIf::Truthy { key, value } => {
                let actual = lookup(key).unwrap_or(Value::Null);
                truthy(&actual) == *value
            }
        }
    }
}

impl Serialize for VisibleIf {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.to_json().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for VisibleIf {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = Value::deserialize(deserializer)?;
        Ok(VisibleIf::from_json(&raw))
    }
}

fn loose_eq(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(a), Value::Number(b)) => match (a.as_f64(), b.as_f64()) {
            (Some(x), Some(y)) => x == y,
            _ => a == b,
        },
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| loose_eq(x, y))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(key, value)| b.get(key).is_some_and(|other| loose_eq(value, other)))
        }
        _ => left == right,
    }
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|n| n != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// Optional per-field metadata parsed from a module manifest.
///
/// Stored beside the [`slicer_ir::config_schema::ConfigFieldEntry`] so the
/// canonical schema wire can report UI/routing metadata without widening the
/// guest-facing config entry itself.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct FieldMetadata {
    /// Preset scope (`"print"`, `"filament"`, `"printer"`). `None` means the
    /// historical `"print"` default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    /// Host-injected/internal field that frontends must not render as a normal
    /// setting (e.g. `slice_has_paint`).
    #[serde(default)]
    pub internal: bool,
    /// Whether the field is required by its declaring module.
    #[serde(default)]
    pub required: bool,
    /// Optional reference key for percent/ratio fields resolved at module
    /// runtime (OrcaSlicer `ratio_over` hint, distinct from host `base_key`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ratio_over: Option<String>,
    /// Explicit per-object override eligibility; `None` derives it from the
    /// field's `denied_scopes`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overridable_per_object: Option<bool>,
    /// Explicit per-region override eligibility.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overridable_per_region: Option<bool>,
    /// Explicit per-layer override eligibility.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overridable_per_layer: Option<bool>,
    /// Human-readable labels keyed by enum value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value_labels: Option<BTreeMap<String, String>>,
    /// Typed UI placement hint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui_placement: Option<UiPlacement>,
    /// Declarative conditional-visibility predicate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible_if: Option<VisibleIf>,
}

impl FieldMetadata {
    /// Resolve effective `(per_object, per_region, per_layer)` override
    /// eligibility, honoring explicit metadata first and the module's
    /// `[config.overridable-per-region]` / `[config.overridable-per-layer]`
    /// key lists and `denied_scopes` otherwise.
    #[must_use]
    pub fn override_granularity(
        &self,
        key: &str,
        denied_scopes: &[String],
        module_region_keys: &[String],
        module_layer_keys: &[String],
    ) -> (bool, bool, bool) {
        let denies = |scope: &str| denied_scopes.iter().any(|denied| denied == scope);
        let per_object = self
            .overridable_per_object
            .unwrap_or_else(|| !denies("object"));
        let per_region = self.overridable_per_region.unwrap_or_else(|| {
            module_region_keys.iter().any(|listed| listed == key) || !denies("object")
        });
        let per_layer = self.overridable_per_layer.unwrap_or_else(|| {
            module_layer_keys.iter().any(|listed| listed == key)
                || (!denies("object") && !denies("layer_range"))
        });
        (per_object, per_region, per_layer)
    }
}

/// One per-module config field on the wire (`schema[].fields[]`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FieldSchemaEntry {
    /// Config key name.
    pub key: String,
    /// Wire type string (`float`, `int`, `bool`, `string`, `enum`, ...).
    #[serde(rename = "type")]
    pub field_type: String,
    /// Default value rendered as a string.
    pub default: Option<String>,
    /// Minimum bound for numeric fields.
    pub min: Option<f64>,
    /// Maximum bound for numeric fields.
    pub max: Option<f64>,
    /// Step hint for numeric fields.
    pub step: Option<f64>,
    /// UI display label.
    pub display: Option<String>,
    /// UI tooltip / description.
    pub description: Option<String>,
    /// UI grouping hint.
    pub group: Option<String>,
    /// Unit hint.
    pub unit: Option<String>,
    /// Whether this is an advanced setting.
    pub advanced: bool,
    /// Allowed values for enum fields.
    pub values: Option<Vec<String>>,
    /// Maximum string length.
    pub max_length: Option<usize>,
    /// Minimum list length.
    pub min_list_length: Option<usize>,
    /// Maximum list length.
    pub max_list_length: Option<usize>,
    /// Free-form UI taxonomy tags.
    pub tags: Vec<String>,
    /// Preset scope (`print` / `filament` / `printer`).
    pub scope: String,
    /// True for host-injected/internal fields.
    pub internal: bool,
    /// True when the declaring module marks the field required.
    pub required: bool,
    /// Optional reference key for percent/ratio fields (`ratio_over` hint).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ratio_over: Option<String>,
    /// Whether the key may be overridden per object.
    pub overridable_per_object: bool,
    /// Whether the key may be overridden per region.
    pub overridable_per_region: bool,
    /// Whether the key may be overridden per layer.
    pub overridable_per_layer: bool,
    /// Enum value labels.
    pub value_labels: Option<BTreeMap<String, String>>,
    /// Typed UI placement hint.
    pub ui_placement: Option<UiPlacement>,
    /// Declarative conditional-visibility predicate.
    pub visible_if: Option<VisibleIf>,
}

/// One host-declared config key on the wire (`host[]`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HostSchemaEntry {
    /// Config key name.
    pub key: String,
    /// Wire type string.
    #[serde(rename = "type")]
    pub field_type: String,
    /// Default value rendered as a string.
    pub default: Option<String>,
    /// Preset scope.
    pub scope: String,
    /// UI display label.
    pub display: Option<String>,
    /// UI grouping hint.
    pub group: Option<String>,
    /// Unit hint.
    pub unit: Option<String>,
    /// UI tooltip / description.
    pub description: Option<String>,
    /// Minimum bound.
    pub min: Option<f64>,
    /// Maximum bound.
    pub max: Option<f64>,
    /// Enum domain (empty array when unannotated).
    pub values: Vec<String>,
    /// Whether this is an advanced setting.
    pub advanced: bool,
    /// True for host-internal keys.
    pub internal: bool,
    /// True when required.
    pub required: bool,
    /// Whether the key may be overridden per object.
    pub overridable_per_object: bool,
    /// Whether the key may be overridden per region.
    pub overridable_per_region: bool,
    /// Whether the key may be overridden per layer.
    pub overridable_per_layer: bool,
    /// Enum value labels.
    pub value_labels: Option<BTreeMap<String, String>>,
    /// Typed UI placement hint.
    pub ui_placement: Option<UiPlacement>,
    /// Declarative conditional-visibility predicate.
    pub visible_if: Option<VisibleIf>,
}

/// One module's user-facing schema block (`schema[]`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ModuleSchemaEntry {
    /// Reverse-domain module identifier.
    pub module: String,
    /// Non-wildcard config fields.
    pub fields: Vec<FieldSchemaEntry>,
}

/// One plugin page declaration (`[[pages]]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogPage {
    /// Stable page identifier.
    pub name: String,
    /// Human-readable page title.
    pub title: String,
    /// Relative path under `pages/`.
    pub entry: String,
}

/// One region-split declaration (`[[region_split]]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogRegionSplit {
    /// Semantic name.
    pub semantic: String,
    /// Dispatch priority (lower runs first).
    pub priority: u32,
    /// Value domain (`flag`, `tool_index`, `custom_string`).
    pub value_type: String,
}

/// One selectable role claim in the top-level catalog (`claims[]`).
///
/// Frontends can build claim pickers entirely from this table; no frontend-
/// side holder or pattern roster is required.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaimCatalogEntry {
    /// Manifest claim identifier.
    pub claim_id: String,
    /// Human-readable role name.
    pub display_name: String,
    /// Module IDs that declare this claim, in deterministic lexical order.
    pub candidates: Vec<String>,
    /// Holder used when neither generic nor legacy config selects one.
    pub default_holder: String,
    /// Whether scoped config may choose a different holder per region.
    pub region_overridable: bool,
    /// Whether frontends should offer this claim as a user-selectable role.
    pub selectable: bool,
}

/// Complete catalog entry for one loaded module (`modules[]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleCatalogEntry {
    /// Reverse-domain module identifier.
    pub id: String,
    /// Module version as `"major.minor.patch"`.
    pub version: String,
    /// Canonical scheduler stage identifier.
    pub stage: String,
    /// Registration provenance (`integrated` or `external`).
    pub provenance: String,
    /// Claims held by the module.
    pub claims: Vec<String>,
    /// Claims required from other modules.
    pub requires_claims: Vec<String>,
    /// Declared plugin pages.
    pub pages: Vec<CatalogPage>,
    /// Declared region-split semantics.
    pub region_splits: Vec<CatalogRegionSplit>,
    /// Whether the module is paint-only per-layer dispatch.
    pub paint_only: bool,
    /// Effective enabled state for the catalog's current lifecycle selection.
    #[serde(default = "default_module_enabled")]
    pub enabled: bool,
    /// Whether a frontend may offer an enable/disable toggle for this module.
    #[serde(default)]
    pub toggleable: bool,
    /// Whether the module is enabled when no request-level override exists.
    #[serde(default = "default_module_enabled")]
    pub enabled_by_default: bool,
    /// Human-readable module name.
    pub display_name: Option<String>,
    /// Module description.
    pub description: Option<String>,
    /// Module author.
    pub author: Option<String>,
    /// Module license.
    pub license: Option<String>,
}

const fn default_module_enabled() -> bool {
    true
}

impl Default for ModuleCatalogEntry {
    fn default() -> Self {
        Self {
            id: String::new(),
            version: String::new(),
            stage: String::new(),
            provenance: String::new(),
            claims: Vec::new(),
            requires_claims: Vec::new(),
            pages: Vec::new(),
            region_splits: Vec::new(),
            paint_only: false,
            enabled: true,
            toggleable: false,
            enabled_by_default: true,
            display_name: None,
            description: None,
            author: None,
            license: None,
        }
    }
}

/// Top-level canonical `config-schema` document (`1.6.0`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ConfigSchemaDoc {
    /// Wire version ([`CONFIG_SCHEMA_WIRE_VERSION`]).
    pub schema_version: String,
    /// Host build capabilities.
    pub capabilities: SchemaCapabilities,
    /// Per-module user-facing schema blocks (backward-compatible `1.x`).
    pub schema: Vec<ModuleSchemaEntry>,
    /// Host-declared config keys (backward-compatible `1.x`).
    pub host: Vec<HostSchemaEntry>,
    /// Full module catalog, including modules with no schema fields.
    pub modules: Vec<ModuleCatalogEntry>,
    /// Selectable role claims and their candidate holders.
    #[serde(default)]
    pub claims: Vec<ClaimCatalogEntry>,
}

impl ConfigSchemaDoc {
    /// Build a document stamped with the current canonical wire version.
    #[must_use]
    pub fn new(
        capabilities: SchemaCapabilities,
        schema: Vec<ModuleSchemaEntry>,
        host: Vec<HostSchemaEntry>,
        modules: Vec<ModuleCatalogEntry>,
    ) -> Self {
        Self {
            schema_version: CONFIG_SCHEMA_WIRE_VERSION.to_owned(),
            capabilities,
            schema,
            host,
            modules,
            claims: Vec::new(),
        }
    }

    /// Attach the selectable-claim table to this document.
    #[must_use]
    pub fn with_claims(mut self, claims: Vec<ClaimCatalogEntry>) -> Self {
        self.claims = claims;
        self
    }

    /// Apply request-level module disabling to the advertised catalog state.
    ///
    /// This changes visibility metadata only; the runtime performs the
    /// fail-closed dependency and active-claim validation before slicing.
    pub fn apply_disabled_modules<'a>(&mut self, disabled: impl IntoIterator<Item = &'a str>) {
        let disabled: std::collections::BTreeSet<&str> = disabled.into_iter().collect();
        for module in &mut self.modules {
            module.enabled = module.enabled_by_default && !disabled.contains(module.id.as_str());
        }
    }
}
