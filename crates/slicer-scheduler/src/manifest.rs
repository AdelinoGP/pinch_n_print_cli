//! Manifest ingestion contracts for the host scheduler.

// `LoadError` carries structured diagnostic fields (PathBuf, String payload, enum
// with named fields) which intentionally exceed the 128-byte threshold.  The large
// size is an acceptable trade-off for rich diagnostics at the boundary; boxing would
// complicate call-sites without real performance benefit.
#![allow(clippy::result_large_err)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use slicer_frontend::{
    CatalogPage, CatalogRegionSplit, ClaimCatalogEntry, ConfigSchemaDoc, FieldMetadata,
    FieldSchemaEntry, HostSchemaEntry, ModuleCatalogEntry, ModuleSchemaEntry, SchemaCapabilities,
    UiPlacement, VisibleIf,
};
use slicer_ir::resolved_config::HostConfigKey;
use slicer_ir::{ConfigValue, ModuleId, SemVer, StageId, VectorScope};
use toml::Value;

/// Filename of the per-bundle SHA-256 install audit record (UpstreamSyncMap ticket 11, P3.7).
///
/// Present only in installed plugin bundles; search-path modules omit it and are
/// treated as unverified (allowed to run). When present, every recorded file hash
/// must match on load or the module is refused as modified.
pub const PLUGIN_AUDIT_FILENAME: &str = ".pnp-audit.json";

/// One optional HTML plugin page declared in a module manifest (`[[pages]]`, P3.5).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PluginPageDeclaration {
    /// Stable page identifier passed to `slicer:plugin-pages/pages.page-data`.
    pub name: String,
    /// Human-readable page title shown in the host UI.
    pub title: String,
    /// Relative path inside the bundle under `pages/` (e.g. `"pages/status.html"`).
    pub entry: String,
}

pub use slicer_ir::config_schema::{ConfigFieldEntry, ConfigSchema};
pub use slicer_ir::slice_ir::RegionSplitValueType;

/// Wire-format version for the JSON emitted by [`build_config_schema_json`] and
/// consumed by `pnp_cli module config-schema`. Semver `"<major>.<minor>.<patch>"`;
/// consumers (e.g. `pinch_n_print_studio`) gate on the major. See
/// `docs/11_operational_governance_and_acceptance_gate.md` for bumping rules.
///
/// History: 1.0.0 module manifests only; 1.1.0 added the top-level `host`
/// array and per-field `scope`; 1.2.0 (SchemaBridgeMap ticket 10) made host
/// entries carry optional display metadata — `display`/`group`/`unit`/
/// `description`/`min`/`max`/`values`/`advanced` per entry, `null` where
/// un-annotated. Additive: a wire-1.1.0 consumer ignores the new fields.
/// 1.3.0 (owner decision 1) removes the retired per-field `validate` field.
/// 1.4.0 (UpstreamSyncMap ticket 27, S2) adds the top-level `capabilities`
/// object (`{"scad": bool}`), additive for wire-1.x consumers.
/// 1.5.0 (PnpModularFrontendMap ticket 04) adds the full `modules[]` catalog,
/// plus additive per-field metadata (`internal`, `required`, override
/// granularity, `value_labels`, `ui_placement`, `visible_if`). 1.6.0 (ticket
/// 05) adds module lifecycle state and the top-level `claims[]` table. Owned by
/// `slicer-frontend`; re-exported here for existing consumers.
pub const CONFIG_SCHEMA_WIRE_VERSION: &str = slicer_frontend::CONFIG_SCHEMA_WIRE_VERSION;

/// Build-time host capabilities advertised in `module config-schema` (wire 1.4.0+).
pub type ConfigSchemaCapabilities = SchemaCapabilities;

/// One declared region-split semantic a module cares about. Parsed from
/// a top-level `[[region_split]]` TOML array entry. See packet 92.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct RegionSplitDeclaration {
    /// The semantic name (e.g. `"material"`, `"fuzzy_skin"`).
    pub semantic: String,
    /// Dispatch priority; lower value = higher priority.
    pub priority: u32,
    /// Value-domain this semantic operates on.
    pub value_type: RegionSplitValueType,
}

/// How a module reached the registry (ADR-0056).
///
/// `External` modules were discovered on disk from the search-path tiers;
/// `Integrated` modules were compiled into the host binary and registered
/// from embedded manifest TOML with no on-disk `.wasm`. Provenance decides
/// dispatch (native vs WASM instantiation) downstream; scheduling, claims,
/// and config resolution never inspect it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModuleProvenance {
    /// Discovered on disk from a module search root (`.toml` + `.wasm` pair).
    External,
    /// Compiled into the host binary; manifest TOML was embedded via
    /// `include_str!` and registered through tier 5.
    Integrated,
}

/// Registration record for an integrated module (ADR-0056 tier 5).
///
/// Carries no dispatch information — only the embedded manifest text and an
/// origin label used in diagnostics and as the synthetic `wasm_path` value.
#[derive(Debug, Clone, Copy)]
pub struct IntegratedModuleRegistration {
    /// Embedded manifest TOML text (typically `include_str!`).
    pub manifest_toml: &'static str,
    /// Human-readable origin label (e.g. `"core-integrated"`); used as the
    /// `wasm_path`/`diagnostics_path` synthetic value and in shadow
    /// diagnostics.
    pub origin_label: &'static str,
}

/// Runtime module record produced by manifest ingestion.
///
/// Construction goes through [`LoadedModuleBuilder`] (call
/// [`LoadedModuleBuilder::new`] with the four manifest-derived identity
/// fields `id`, `version`, `stage` and `wasm_path`, set the optional ones
/// via chained setters, then call [`LoadedModuleBuilder::build`]). Field
/// reads from outside the crate go through the `pub fn` accessor methods
/// declared below.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedModule {
    /// Reverse-domain module identifier.
    pub(crate) id: ModuleId,
    /// Module semantic version.
    pub(crate) version: SemVer,
    /// Canonical scheduler stage identifier.
    pub(crate) stage: StageId,
    /// Declared IR access paths for reads.
    pub(crate) ir_reads: Vec<String>,
    /// Declared IR access paths for writes.
    pub(crate) ir_writes: Vec<String>,
    /// Claims held by this module.
    pub(crate) claims: Vec<String>,
    /// Claims required from other modules.
    pub(crate) requires_claims: Vec<String>,
    /// Explicit incompatibility declarations.
    pub(crate) incompatible_with: Vec<String>,
    /// Required peer modules.
    pub(crate) requires_modules: Vec<ModuleId>,
    /// Soft ordering: run after these same-stage modules when they are loaded
    /// (`compatibility.after`). Missing names are ignored.
    pub(crate) after: Vec<ModuleId>,
    /// Soft ordering: run before these same-stage modules when they are loaded
    /// (`compatibility.before`). Missing names are ignored.
    pub(crate) before: Vec<ModuleId>,
    /// Deterministic tie-break among modules with no edge between them
    /// (`module.priority`; lower runs first). Core ids default to `0`,
    /// community ids to `COMMUNITY_PRIORITY_FLOOR`.
    pub(crate) priority: u32,
    /// Minimum host version accepted by the module.
    pub(crate) min_host_version: SemVer,
    /// Inclusive minimum IR schema version.
    pub(crate) min_ir_schema: SemVer,
    /// Exclusive maximum IR schema version; `None` means no upper bound,
    /// which is what an in-process builder gets when `.max_ir_schema(..)` is
    /// never called. Manifest ingestion always lands `Some` because
    /// `compatibility.max-ir-schema` stays a required key.
    pub(crate) max_ir_schema: Option<SemVer>,
    /// Placeholder config schema payload.
    pub(crate) config_schema: ConfigSchema,
    /// Effective layer parallel safety used by the runtime.
    pub(crate) layer_parallel_safe: bool,
    /// Companion `.wasm` path for this manifest.
    ///
    /// Invariant: this names an on-disk file only when
    /// `provenance() == ModuleProvenance::External`. For integrated modules
    /// it carries the registration's origin label (ADR-0056).
    pub(crate) wasm_path: PathBuf,
    /// How this module reached the registry (ADR-0056). External modules
    /// were found on disk; integrated modules were compiled into the host.
    pub(crate) provenance: ModuleProvenance,
    /// True when the companion `.wasm` is a known placeholder (not a valid
    /// component-model binary). Modules with placeholder binaries are
    /// discoverable for manifest validation and plan construction, but
    /// runtime dispatch will skip them with a diagnostic rather than
    /// attempting component compilation.
    pub(crate) placeholder_wasm: bool,
    /// Region-split semantics this module declares (top-level `[[region_split]]`
    /// TOML entries). Empty when the module declares none. Declaring a
    /// semantic registers it in the cross-manifest aggregate at plan-build
    /// time; it does NOT by itself gate per-layer dispatch (see `paint_only`).
    /// See packet 92.
    pub region_splits: Vec<RegionSplitDeclaration>,
    /// True when this module opts into paint-only per-layer dispatch (top-level
    /// `paint_only = true` TOML key). Only paint-only modules populate
    /// [`Self::region_split_semantics`]; every other module — including one
    /// that declares `[[region_split]]` — stays dispatch-transparent and runs
    /// on every layer. `paint_only = true` requires at least one
    /// `[[region_split]]` declaration (`LoadErrorKind::PaintOnlyWithoutRegionSplit`).
    pub paint_only: bool,
    /// Pre-computed lookup set for the per-layer dispatch filter in
    /// `layer_executor.rs`. Exactly the declared `region_splits` semantic
    /// names when [`Self::paint_only`] is true, and empty otherwise
    /// (paint-transparent default: runs unconditionally). O(1) membership
    /// probe. See packet 92 and ADR-0071.
    pub region_split_semantics: std::collections::HashSet<String>,
    /// Optional plugin pages declared via `[[pages]]` (P3.5).
    pub(crate) pages: Vec<PluginPageDeclaration>,
    /// Human-readable module name (`module.display-name`).
    pub(crate) display_name: Option<String>,
    /// Module description (`module.description`).
    pub(crate) description: Option<String>,
    /// Module author (`module.author`).
    pub(crate) author: Option<String>,
    /// Module license (`module.license`).
    pub(crate) license: Option<String>,
    /// Whether frontends may toggle this module (`module.toggleable`).
    pub(crate) toggleable: bool,
    /// Whether this module starts enabled (`module.enabled-by-default`).
    pub(crate) enabled_by_default: bool,
    /// Keys explicitly declared overridable per region
    /// (`[config.overridable-per-region] keys = [...]`).
    pub(crate) overridable_per_region: Vec<String>,
    /// Keys explicitly declared overridable per layer
    /// (`[config.overridable-per-layer] keys = [...]`).
    pub(crate) overridable_per_layer: Vec<String>,
    /// Extra per-field metadata parsed from `[config.schema.<key>]`.
    pub(crate) field_metadata: BTreeMap<String, FieldMetadata>,
}

impl LoadedModule {
    /// Reverse-domain module identifier.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Module semantic version.
    pub fn version(&self) -> SemVer {
        self.version
    }

    /// Canonical scheduler stage identifier.
    pub fn stage(&self) -> &str {
        &self.stage
    }

    /// Declared IR access paths for reads.
    pub fn ir_reads(&self) -> &[String] {
        &self.ir_reads
    }

    /// Declared IR access paths for writes.
    pub fn ir_writes(&self) -> &[String] {
        &self.ir_writes
    }

    /// Claims held by this module.
    pub fn claims(&self) -> &[String] {
        &self.claims
    }

    /// Claims required from other modules.
    pub fn requires_claims(&self) -> &[String] {
        &self.requires_claims
    }

    /// Explicit incompatibility declarations.
    pub fn incompatible_with(&self) -> &[String] {
        &self.incompatible_with
    }

    /// Required peer modules.
    pub fn requires_modules(&self) -> &[ModuleId] {
        &self.requires_modules
    }

    /// Same-stage modules this module must run after when they are loaded.
    pub fn after(&self) -> &[ModuleId] {
        &self.after
    }

    /// Same-stage modules this module must run before when they are loaded.
    pub fn before(&self) -> &[ModuleId] {
        &self.before
    }

    /// Deterministic tie-break among modules with no edge between them.
    pub fn priority(&self) -> u32 {
        self.priority
    }

    /// Minimum host version accepted by the module.
    pub fn min_host_version(&self) -> SemVer {
        self.min_host_version
    }

    /// Inclusive minimum IR schema version.
    pub fn min_ir_schema(&self) -> SemVer {
        self.min_ir_schema
    }

    /// Exclusive maximum IR schema version; `None` means no upper bound (an
    /// in-process builder that never calls `.max_ir_schema(..)`).
    pub fn max_ir_schema(&self) -> Option<SemVer> {
        self.max_ir_schema
    }

    /// Placeholder config schema payload.
    pub fn config_schema(&self) -> &ConfigSchema {
        &self.config_schema
    }

    /// Config keys this module declared in its manifest, sorted lexically.
    pub fn config_keys(&self) -> Vec<String> {
        self.config_schema.entries.keys().cloned().collect()
    }

    /// Effective layer parallel safety used by the runtime.
    pub fn layer_parallel_safe(&self) -> bool {
        self.layer_parallel_safe
    }

    /// Companion `.wasm` path for this manifest.
    ///
    /// Names an on-disk file only when `provenance() == ModuleProvenance::External`;
    /// for integrated modules it carries the registration origin label.
    pub fn wasm_path(&self) -> &Path {
        &self.wasm_path
    }

    /// How this module reached the registry (ADR-0056).
    pub fn provenance(&self) -> ModuleProvenance {
        self.provenance
    }

    /// True when the companion `.wasm` is a known placeholder (not a valid
    /// component-model binary).
    pub fn placeholder_wasm(&self) -> bool {
        self.placeholder_wasm
    }

    /// Region-split declarations parsed from the manifest `[[region_split]]`
    /// array. Empty when the module declares none.
    pub fn region_splits(&self) -> &[RegionSplitDeclaration] {
        &self.region_splits
    }

    /// True when this module opted into paint-only per-layer dispatch
    /// (top-level `paint_only = true`). Requires at least one
    /// `[[region_split]]` declaration.
    pub fn paint_only(&self) -> bool {
        self.paint_only
    }

    /// Per-layer dispatch set. Exactly the declared region-split semantic
    /// names when [`Self::paint_only`] is true; empty otherwise (the module
    /// runs unconditionally). See ADR-0071.
    pub fn region_split_semantics(&self) -> &std::collections::HashSet<String> {
        &self.region_split_semantics
    }

    /// Optional plugin pages declared via `[[pages]]` (P3.5).
    pub fn pages(&self) -> &[PluginPageDeclaration] {
        &self.pages
    }

    /// Human-readable module name (`module.display-name`).
    pub fn display_name(&self) -> Option<&str> {
        self.display_name.as_deref()
    }

    /// Module description (`module.description`).
    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    /// Module author (`module.author`).
    pub fn author(&self) -> Option<&str> {
        self.author.as_deref()
    }

    /// Module license (`module.license`).
    pub fn license(&self) -> Option<&str> {
        self.license.as_deref()
    }

    /// Whether a frontend may offer an enable/disable toggle for this module.
    pub fn toggleable(&self) -> bool {
        self.toggleable
    }

    /// Whether this module is enabled without a request-level override.
    pub fn enabled_by_default(&self) -> bool {
        self.enabled_by_default
    }

    /// Keys explicitly declared overridable per region.
    pub fn overridable_per_region(&self) -> &[String] {
        &self.overridable_per_region
    }

    /// Keys explicitly declared overridable per layer.
    pub fn overridable_per_layer(&self) -> &[String] {
        &self.overridable_per_layer
    }

    /// Extra per-field metadata keyed by config key.
    pub fn field_metadata(&self) -> &BTreeMap<String, FieldMetadata> {
        &self.field_metadata
    }
}

/// Builder for [`LoadedModule`]. Required identity fields
/// (`id`, `version`, `stage`, `wasm_path`) are positional arguments to
/// [`LoadedModuleBuilder::new`]. Every other field has a safe empty/zero
/// default and is set via a chained `with_*`-style setter.
///
/// All setters consume `self` and return `Self`. Call [`Self::build`] to
/// produce the finished [`LoadedModule`].
#[must_use = "LoadedModuleBuilder must be finalized with .build()"]
#[derive(Debug, Clone)]
pub struct LoadedModuleBuilder {
    id: ModuleId,
    version: SemVer,
    stage: StageId,
    wasm_path: PathBuf,
    ir_reads: Vec<String>,
    ir_writes: Vec<String>,
    claims: Vec<String>,
    requires_claims: Vec<String>,
    incompatible_with: Vec<String>,
    requires_modules: Vec<ModuleId>,
    after: Vec<ModuleId>,
    before: Vec<ModuleId>,
    priority: u32,
    min_host_version: SemVer,
    min_ir_schema: SemVer,
    max_ir_schema: Option<SemVer>,
    config_schema: ConfigSchema,
    layer_parallel_safe: bool,
    placeholder_wasm: bool,
    provenance: ModuleProvenance,
    region_splits: Vec<RegionSplitDeclaration>,
    paint_only: bool,
    pages: Vec<PluginPageDeclaration>,
    display_name: Option<String>,
    description: Option<String>,
    author: Option<String>,
    license: Option<String>,
    toggleable: bool,
    enabled_by_default: bool,
    overridable_per_region: Vec<String>,
    overridable_per_layer: Vec<String>,
    field_metadata: BTreeMap<String, FieldMetadata>,
}

impl LoadedModuleBuilder {
    /// Start a new builder from the four identity fields.
    pub fn new(
        id: impl Into<ModuleId>,
        version: SemVer,
        stage: impl Into<StageId>,
        wasm_path: impl Into<PathBuf>,
    ) -> Self {
        Self {
            id: id.into(),
            version,
            stage: stage.into(),
            wasm_path: wasm_path.into(),
            ir_reads: Vec::new(),
            ir_writes: Vec::new(),
            claims: Vec::new(),
            requires_claims: Vec::new(),
            incompatible_with: Vec::new(),
            requires_modules: Vec::new(),
            after: Vec::new(),
            before: Vec::new(),
            priority: 0,
            min_host_version: SemVer::default(),
            min_ir_schema: SemVer::default(),
            max_ir_schema: None,
            config_schema: ConfigSchema::default(),
            layer_parallel_safe: false,
            placeholder_wasm: false,
            provenance: ModuleProvenance::External,
            region_splits: Vec::new(),
            paint_only: false,
            pages: Vec::new(),
            display_name: None,
            description: None,
            author: None,
            license: None,
            toggleable: false,
            enabled_by_default: true,
            overridable_per_region: Vec::new(),
            overridable_per_layer: Vec::new(),
            field_metadata: BTreeMap::new(),
        }
    }

    /// Set declared IR-access read paths.
    pub fn ir_reads(mut self, reads: Vec<String>) -> Self {
        self.ir_reads = reads;
        self
    }

    /// Set declared IR-access write paths.
    pub fn ir_writes(mut self, writes: Vec<String>) -> Self {
        self.ir_writes = writes;
        self
    }

    /// Set claims held by this module.
    pub fn claims(mut self, claims: Vec<String>) -> Self {
        self.claims = claims;
        self
    }

    /// Set claims required from other modules.
    pub fn requires_claims(mut self, requires_claims: Vec<String>) -> Self {
        self.requires_claims = requires_claims;
        self
    }

    /// Set explicit incompatibility declarations.
    pub fn incompatible_with(mut self, incompatible_with: Vec<String>) -> Self {
        self.incompatible_with = incompatible_with;
        self
    }

    /// Set required peer modules.
    pub fn requires_modules(mut self, requires_modules: Vec<ModuleId>) -> Self {
        self.requires_modules = requires_modules;
        self
    }

    /// Set same-stage soft `after` ordering declarations.
    pub fn after(mut self, after: Vec<ModuleId>) -> Self {
        self.after = after;
        self
    }

    /// Set same-stage soft `before` ordering declarations.
    pub fn before(mut self, before: Vec<ModuleId>) -> Self {
        self.before = before;
        self
    }

    /// Set the deterministic tie-break priority (lower runs first).
    pub fn priority(mut self, priority: u32) -> Self {
        self.priority = priority;
        self
    }

    /// Set minimum host version accepted by the module.
    pub fn min_host_version(mut self, v: SemVer) -> Self {
        self.min_host_version = v;
        self
    }

    /// Set inclusive minimum IR schema version.
    pub fn min_ir_schema(mut self, v: SemVer) -> Self {
        self.min_ir_schema = v;
        self
    }

    /// Set exclusive maximum IR schema version. Stores `Some(v)`; the builder
    /// default is `None` (no upper bound), so only an explicit call places a
    /// bound.
    pub fn max_ir_schema(mut self, v: SemVer) -> Self {
        self.max_ir_schema = Some(v);
        self
    }

    /// Set the per-module config schema payload.
    pub fn config_schema(mut self, schema: ConfigSchema) -> Self {
        self.config_schema = schema;
        self
    }

    /// Set the effective layer-parallel safety flag.
    pub fn layer_parallel_safe(mut self, safe: bool) -> Self {
        self.layer_parallel_safe = safe;
        self
    }

    /// Mark the companion `.wasm` as a known placeholder.
    pub fn placeholder_wasm(mut self, placeholder: bool) -> Self {
        self.placeholder_wasm = placeholder;
        self
    }

    /// Set the module provenance (ADR-0056). Defaults to
    /// [`ModuleProvenance::External`].
    pub fn provenance(mut self, provenance: ModuleProvenance) -> Self {
        self.provenance = provenance;
        self
    }

    /// Set the region-split declarations parsed from `[[region_split]]`.
    ///
    /// The per-layer dispatch set is derived in [`Self::build`] from
    /// [`Self::paint_only`]: the declared semantics when paint_only is true,
    /// empty otherwise (paint-transparent default — the module runs on every
    /// layer).
    pub fn region_splits(mut self, splits: Vec<RegionSplitDeclaration>) -> Self {
        self.region_splits = splits;
        self
    }

    /// Opt this module into paint-only per-layer dispatch.
    ///
    /// When true, the built [`LoadedModule`] carries the declared
    /// region-split semantics in its dispatch set and the host skips the
    /// module on any layer whose regions carry none of them. Requires at
    /// least one `[[region_split]]` declaration; the manifest parser rejects
    /// an empty declaration set with
    /// [`LoadErrorKind::PaintOnlyWithoutRegionSplit`].
    pub fn paint_only(mut self, paint_only: bool) -> Self {
        self.paint_only = paint_only;
        self
    }

    /// Set the plugin page declarations parsed from `[[pages]]` (P3.5).
    pub fn pages(mut self, pages: Vec<PluginPageDeclaration>) -> Self {
        self.pages = pages;
        self
    }

    /// Set the human-readable module name (`module.display-name`).
    pub fn display_name(mut self, display_name: Option<String>) -> Self {
        self.display_name = display_name;
        self
    }

    /// Set the module description (`module.description`).
    pub fn description(mut self, description: Option<String>) -> Self {
        self.description = description;
        self
    }

    /// Set the module author (`module.author`).
    pub fn author(mut self, author: Option<String>) -> Self {
        self.author = author;
        self
    }

    /// Set the module license (`module.license`).
    pub fn license(mut self, license: Option<String>) -> Self {
        self.license = license;
        self
    }

    /// Set whether frontends may toggle this module.
    pub fn toggleable(mut self, toggleable: bool) -> Self {
        self.toggleable = toggleable;
        self
    }

    /// Set whether this module starts enabled.
    pub fn enabled_by_default(mut self, enabled_by_default: bool) -> Self {
        self.enabled_by_default = enabled_by_default;
        self
    }

    /// Set the keys explicitly declared overridable per region.
    pub fn overridable_per_region(mut self, keys: Vec<String>) -> Self {
        self.overridable_per_region = keys;
        self
    }

    /// Set the keys explicitly declared overridable per layer.
    pub fn overridable_per_layer(mut self, keys: Vec<String>) -> Self {
        self.overridable_per_layer = keys;
        self
    }

    /// Set extra per-field metadata parsed from `[config.schema.<key>]`.
    pub fn field_metadata(mut self, metadata: BTreeMap<String, FieldMetadata>) -> Self {
        self.field_metadata = metadata;
        self
    }

    /// Finalize into a [`LoadedModule`].
    pub fn build(self) -> LoadedModule {
        let region_split_semantics = if self.paint_only {
            self.region_splits
                .iter()
                .map(|declaration| declaration.semantic.clone())
                .collect()
        } else {
            std::collections::HashSet::new()
        };
        LoadedModule {
            id: self.id,
            version: self.version,
            stage: self.stage,
            ir_reads: self.ir_reads,
            ir_writes: self.ir_writes,
            claims: self.claims,
            requires_claims: self.requires_claims,
            incompatible_with: self.incompatible_with,
            requires_modules: self.requires_modules,
            after: self.after,
            before: self.before,
            priority: self.priority,
            min_host_version: self.min_host_version,
            min_ir_schema: self.min_ir_schema,
            max_ir_schema: self.max_ir_schema,
            config_schema: self.config_schema,
            layer_parallel_safe: self.layer_parallel_safe,
            wasm_path: self.wasm_path,
            provenance: self.provenance,
            placeholder_wasm: self.placeholder_wasm,
            region_splits: self.region_splits,
            paint_only: self.paint_only,
            region_split_semantics,
            pages: self.pages,
            display_name: self.display_name,
            description: self.description,
            author: self.author,
            license: self.license,
            toggleable: self.toggleable,
            enabled_by_default: self.enabled_by_default,
            overridable_per_region: self.overridable_per_region,
            overridable_per_layer: self.overridable_per_layer,
            field_metadata: self.field_metadata,
        }
    }
}

/// Diagnostic severity emitted during module discovery and ingestion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticLevel {
    /// Non-fatal informational message.
    Info,
    /// Non-fatal warning.
    Warning,
    /// Fatal error.
    Error,
}

/// Structured ingestion diagnostic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadDiagnostic {
    /// Diagnostic severity.
    pub level: DiagnosticLevel,
    /// File path associated with the diagnostic.
    pub path: PathBuf,
    /// Optional manifest field path associated with the issue.
    pub field: Option<String>,
    /// Human-readable diagnostic message.
    pub message: String,
}

/// Structured manifest ingestion error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadError {
    /// File path associated with the error.
    pub path: PathBuf,
    /// Optional manifest field path associated with the error.
    pub field: Option<String>,
    /// Stable machine-readable error kind.
    pub kind: LoadErrorKind,
    /// Human-readable error message.
    pub message: String,
}

/// Stable error classification for manifest ingestion failures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadErrorKind {
    /// Placeholder variant kept for red/green TDD compatibility.
    NotImplemented,
    /// The manifest or companion file could not be read.
    Io,
    /// The TOML document is syntactically invalid.
    TomlParse,
    /// The manifest shape or field types are invalid.
    Schema,
    /// The paired same-stem `.wasm` file is missing.
    MissingWasm,
    /// The manifest violates a semantic ingestion rule.
    Validation,
    /// Two `[[region_split]]` entries in the same manifest declared the same `semantic`.
    /// Carries both source line numbers if the parser can recover them.
    DuplicateRegionSplitSemantic {
        /// The duplicated semantic name.
        semantic: String,
        /// Line of the first declaration, if recoverable.
        first_line: Option<usize>,
        /// Line of the second (duplicate) declaration, if recoverable.
        second_line: Option<usize>,
    },
    /// `[[region_split]]` declared `value_type = "scalar"`. Architecturally
    /// forbidden (D13); see packet 92.
    ScalarValueTypeNotAllowedInRegionSplit {
        /// The offending semantic name.
        semantic: String,
    },
    /// A community semantic (not in `CORE_REGION_SPLIT_PRIORITIES`) was declared
    /// at a priority below `COMMUNITY_PRIORITY_FLOOR` (1000).
    CommunityPriorityBelowFloor {
        /// The offending semantic name.
        semantic: String,
        /// The priority value supplied in the manifest.
        given_priority: u32,
        /// The minimum allowed priority for community semantics.
        floor: u32,
    },
    /// A core semantic was declared at a priority other than its registered
    /// value in `CORE_REGION_SPLIT_PRIORITIES`.
    CorePriorityMismatch {
        /// The offending semantic name.
        semantic: String,
        /// The priority value supplied in the manifest.
        given_priority: u32,
        /// The expected priority for this core semantic.
        expected_priority: u32,
    },
    /// Top-level `paint_only = true` was declared with no `[[region_split]]`
    /// entry. Paint-only dispatch is meaningless without at least one
    /// semantic to filter on, and the host would otherwise skip the module on
    /// every layer. See ADR-0071.
    PaintOnlyWithoutRegionSplit,
    /// A `com.core.*` module declared `module.priority >= COMMUNITY_PRIORITY_FLOOR`.
    /// Core modules must sort before community modules.
    CorePriorityOutOfRange {
        /// The offending module id.
        module: String,
        /// The priority value supplied in the manifest.
        given_priority: u32,
        /// The exclusive upper bound for core priorities.
        floor: u32,
    },
    /// A community module declared `module.priority < COMMUNITY_PRIORITY_FLOOR`.
    CommunityPriorityOutOfRange {
        /// The offending module id.
        module: String,
        /// The priority value supplied in the manifest.
        given_priority: u32,
        /// The minimum allowed priority for community modules.
        floor: u32,
    },
    /// An installed plugin bundle's SHA-256 audit record did not match the files on disk (P3.7).
    AuditModified,
}

/// One external manifest that failed ingestion without aborting the scan.
///
/// A recoverable disk-tier failure lands here instead of returning `Err`:
/// the scan records an `Error`-level [`LoadDiagnostic`] and keeps going, so
/// one bad copy in a user-writable search root cannot break a slice that
/// would otherwise print (ADR-0056's first-root-wins premise). The three
/// ADR-mandated fatal kinds never land here — they still return `Err` (see
/// `is_adr_fatal_ingest_kind`), and so do integrated (tier-5) failures.
#[derive(Debug, Clone, PartialEq)]
pub struct SkippedModule {
    /// Path of the skipped manifest file.
    pub path: PathBuf,
    /// The declaring module id when the manifest parsed far enough to name
    /// itself, `None` otherwise (unreadable file, invalid TOML, or a missing
    /// or non-string `[module].id`). The fail-closed check in
    /// `crates/slicer-wasm-host/src/execution_plan_live.rs`
    /// (`load_live_modules_for_plan_manifest_first`) matches loaded modules'
    /// `compatibility.requires` against this id, so a skip that nothing can
    /// name stays a diagnostic only.
    pub module_id: Option<ModuleId>,
    /// The ingestion failure that caused the skip.
    pub reason: LoadError,
}

/// Result of scanning one or more module roots.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LoadModulesReport {
    /// Successfully loaded modules.
    pub modules: Vec<LoadedModule>,
    /// Structured diagnostics collected during discovery.
    pub diagnostics: Vec<LoadDiagnostic>,
    /// External manifests that failed ingestion without aborting the scan.
    ///
    /// Each row mirrors an `Error`-level entry in [`Self::diagnostics`]; the
    /// row exists on its own because the fail-closed check in
    /// `crates/slicer-wasm-host/src/execution_plan_live.rs` needs the skipped
    /// module's id to decide whether a loaded module requires it, and a
    /// diagnostic alone carries no id. Only recoverable failures land here:
    /// the ADR-mandated fatal kinds and integrated (tier-5) failures still
    /// return `Err` and produce no report at all.
    pub skipped: Vec<SkippedModule>,
}

/// Loads a single manifest and its paired `.wasm` path.
pub fn load_module_from_paths(
    manifest_path: &Path,
    wasm_path: &Path,
) -> Result<LoadedModule, LoadError> {
    ingest_manifest(manifest_path, wasm_path).map(|result| result.module)
}

/// Scans search roots and loads all discovered modules.
///
/// Equivalent to [`load_modules_from_roots_with_integrated`] with an empty
/// integrated registry (ADR-0056: tier 5 is appended beneath the disk tiers).
pub fn load_modules_from_roots(search_roots: &[PathBuf]) -> Result<LoadModulesReport, LoadError> {
    load_modules_from_roots_with_integrated(search_roots, &[])
}

/// Whether an ingestion failure kind is fatal by ADR rather than by
/// convention, and must therefore keep aborting the disk scan with
/// `Err(LoadError)` instead of being downgraded to an `Error` diagnostic
/// plus a [`SkippedModule`] row.
///
/// One arm per ADR clause:
/// - `LoadErrorKind::CorePriorityMismatch { .. }` and
///   `LoadErrorKind::CommunityPriorityBelowFloor { .. }` — ADR-0018 §Decision,
///   each of which says "a fatal `LoadErrorKind::…`". ADR-0018 spells the
///   first variant `CoreSemanticPriorityMismatch` while the live enum spells
///   it `CorePriorityMismatch`; the policy — core priorities are
///   registry-exact and a mismatch is fatal — is what binds.
/// - `LoadErrorKind::PaintOnlyWithoutRegionSplit` — ADR-0071 §Decision,
///   fail-closed because such a module "would be skipped on every layer".
///
/// `LoadErrorKind::CorePriorityOutOfRange` — the unrelated `module.priority`
/// range check — is deliberately not a member: it encodes module execution
/// order, not a region-split invariant, and no ADR clause marks it fatal.
/// Every other kind is recoverable: the manifest is still rejected (it never
/// becomes a loaded module) and the reason is still reported, but the scan
/// survives a bad copy.
fn is_adr_fatal_ingest_kind(kind: &LoadErrorKind) -> bool {
    matches!(
        kind,
        LoadErrorKind::CorePriorityMismatch { .. }
            | LoadErrorKind::CommunityPriorityBelowFloor { .. }
            | LoadErrorKind::PaintOnlyWithoutRegionSplit
    )
}

/// Scans search roots and loads all discovered modules, then ingests the
/// integrated (natively compiled) module registry as search tier 5 beneath
/// the disk tiers (ADR-0056).
///
/// A disk manifest that fails ingestion no longer aborts the scan: except
/// for the ADR-mandated fatal kinds (`is_adr_fatal_ingest_kind`), the failure
/// is recorded as an `Error`-level diagnostic plus a [`SkippedModule`] row on
/// the returned report and scanning continues with the next manifest.
/// First-root-wins dedup by `module.id` is unchanged; when an external module
/// from any disk tier shadows an integrated module with the same id, a
/// provenance-aware shadow diagnostic is emitted naming the integrated loser.
/// Tier 5 keeps its hard `Err`: embedded TOML is a build-time invariant
/// (ADR-0056), not user input.
pub fn load_modules_from_roots_with_integrated(
    search_roots: &[PathBuf],
    integrated: &[IntegratedModuleRegistration],
) -> Result<LoadModulesReport, LoadError> {
    let mut report = LoadModulesReport::default();
    let mut seen_ids: std::collections::HashMap<ModuleId, ModuleProvenance> =
        std::collections::HashMap::new();

    #[cfg(not(target_arch = "wasm32"))]
    for root in search_roots {
        let manifest_paths = match discover_manifest_paths(root) {
            Ok(paths) => paths,
            Err(err) => {
                report.diagnostics.push(LoadDiagnostic {
                    level: DiagnosticLevel::Error,
                    path: err.path,
                    field: err.field,
                    message: err.message,
                });
                continue;
            }
        };
        for manifest_path in manifest_paths {
            let wasm_path = manifest_path.with_extension("wasm");
            let result = match ingest_manifest(&manifest_path, &wasm_path) {
                Ok(result) => result,
                Err(error) => {
                    // The three ADR-mandated fatal kinds stay fatal on disk,
                    // unamended (ADR-0018, ADR-0071); every other failure is
                    // diagnosed and skipped so one bad copy in a
                    // user-writable root cannot abort the scan.
                    if is_adr_fatal_ingest_kind(&error.kind) {
                        return Err(error);
                    }
                    report.diagnostics.push(LoadDiagnostic {
                        level: DiagnosticLevel::Error,
                        path: error.path.clone(),
                        field: error.field.clone(),
                        message: error.message.clone(),
                    });
                    report.skipped.push(SkippedModule {
                        path: manifest_path.clone(),
                        module_id: recover_declared_module_id(&manifest_path),
                        reason: error,
                    });
                    continue;
                }
            };

            if seen_ids.contains_key(&result.module.id) {
                report.diagnostics.push(LoadDiagnostic {
                    level: DiagnosticLevel::Warning,
                    path: manifest_path,
                    field: Some(String::from("module.id")),
                    message: format!(
                        "duplicate module id '{}' ignored because an earlier search root already provided it",
                        result.module.id
                    ),
                });
                report.diagnostics.extend(result.diagnostics);
                continue;
            }

            seen_ids.insert(result.module.id.clone(), result.module.provenance);
            report.diagnostics.extend(result.diagnostics);
            report.modules.push(result.module);
        }
    }

    #[cfg(target_arch = "wasm32")]
    if !search_roots.is_empty() {
        return Err(LoadError {
            path: search_roots[0].clone(),
            field: None,
            kind: LoadErrorKind::Io,
            message: "external module directories are unavailable in the integrated wasm transport"
                .to_owned(),
        });
    }

    // Tier 5: integrated modules registered from embedded manifest TOML.
    // No `.wasm` exists on disk; the synthetic path is the origin label.
    // Unlike a disk manifest, embedded TOML is a build-time invariant
    // (ADR-0056: integrated modules are version-locked to the host by
    // construction), so its ingestion failure stays fatal — the `?` below is
    // deliberate and must not gain the disk loop's diagnose-and-skip arm.
    for registration in integrated {
        let origin_path = PathBuf::from(registration.origin_label);
        let result = ingest_manifest_text(
            registration.manifest_toml,
            &origin_path,
            &origin_path,
            false,
            ModuleProvenance::Integrated,
        )?;

        if let Some(winner_provenance) = seen_ids.get(&result.module.id) {
            if *winner_provenance == ModuleProvenance::External {
                report.diagnostics.push(LoadDiagnostic {
                    level: DiagnosticLevel::Warning,
                    path: origin_path,
                    field: Some(String::from("module.id")),
                    message: format!(
                        "external module {id} shadows integrated module {id}",
                        id = result.module.id
                    ),
                });
            } else {
                report.diagnostics.push(LoadDiagnostic {
                    level: DiagnosticLevel::Warning,
                    path: origin_path,
                    field: Some(String::from("module.id")),
                    message: format!(
                        "duplicate module id '{}' ignored because an earlier search root already provided it",
                        result.module.id
                    ),
                });
            }
            report.diagnostics.extend(result.diagnostics);
            continue;
        }

        seen_ids.insert(result.module.id.clone(), result.module.provenance);
        report.diagnostics.extend(result.diagnostics);
        report.modules.push(result.module);
    }

    Ok(report)
}

#[derive(Debug)]
pub(crate) struct IngestedManifest {
    pub(crate) module: LoadedModule,
    diagnostics: Vec<LoadDiagnostic>,
}

/// A .wasm file is considered a placeholder if it contains only the 8-byte
/// WASM magic header (`\0asm\x01\x00\x00\x00`) with no sections.
/// These are produced by the repo scaffolding and cannot be compiled as
/// component-model binaries.
fn is_placeholder_wasm(wasm_path: &Path) -> bool {
    match fs::metadata(wasm_path) {
        Ok(meta) => meta.len() <= 8,
        Err(_) => false,
    }
}

fn ingest_manifest(manifest_path: &Path, wasm_path: &Path) -> Result<IngestedManifest, LoadError> {
    ensure_same_stem_wasm_exists(manifest_path, wasm_path)?;
    verify_bundle_audit(manifest_path, wasm_path)?;

    let manifest_text = fs::read_to_string(manifest_path).map_err(|error| LoadError {
        path: manifest_path.to_path_buf(),
        field: None,
        kind: LoadErrorKind::Io,
        message: format!("failed to read manifest: {error}"),
    })?;

    let placeholder_wasm = is_placeholder_wasm(wasm_path);
    ingest_manifest_text(
        &manifest_text,
        manifest_path,
        wasm_path,
        placeholder_wasm,
        ModuleProvenance::External,
    )
}

/// Best-effort recovery of the declaring module id from a manifest that
/// failed ingestion, for [`SkippedModule::module_id`]. Returns `Some` only
/// when the file is readable, the TOML parses, and `[module].id` is a
/// string — the manifest parsed far enough to name itself. Any failure
/// yields `None`, and a skip that nothing can name stays a diagnostic only.
/// This runs only on the scan loop's error arm, never on the success path.
fn recover_declared_module_id(manifest_path: &Path) -> Option<ModuleId> {
    let text = fs::read_to_string(manifest_path).ok()?;
    let root: Value = text.parse::<Value>().ok()?;
    root.get("module")?.get("id")?.as_str().map(String::from)
}

/// Core manifest ingestion over in-memory TOML text (ADR-0056).
///
/// Holds everything from TOML parse to [`LoadedModuleBuilder::build`]. The
/// disk wrapper [`ingest_manifest`] handles `ensure_same_stem_wasm_exists`,
/// `fs::read_to_string`, and `is_placeholder_wasm` before delegating here;
/// integrated-module ingestion (tier 5) calls this directly with
/// `placeholder_wasm = false`, `provenance = Integrated`, and the origin
/// label as both synthetic paths.
pub(crate) fn ingest_manifest_text(
    manifest_text: &str,
    diagnostics_path: &Path,
    wasm_path: &Path,
    placeholder_wasm: bool,
    provenance: ModuleProvenance,
) -> Result<IngestedManifest, LoadError> {
    let manifest_path = diagnostics_path;
    let root: Value = manifest_text.parse::<Value>().map_err(|error| LoadError {
        path: manifest_path.to_path_buf(),
        field: None,
        kind: LoadErrorKind::TomlParse,
        message: format!("failed to parse TOML manifest: {error}"),
    })?;

    let module_id = required_string(&root, manifest_path, "module.id")?;
    let version = required_semver(&root, manifest_path, "module.version")?;
    let stage = required_stage(&root, manifest_path, "stage.id")?;
    let mut diagnostics = Vec::new();
    let layer_parallel_safe = effective_parallel_safety(
        manifest_path,
        &stage,
        required_bool(&root, manifest_path, "hints.layer-parallel-safe")?,
        &mut diagnostics,
    );

    let parsed_schema = read_config_schema(&root, manifest_path)?;
    let config_schema = parsed_schema.schema;
    let field_metadata = parsed_schema.metadata;
    let overridable_per_region =
        read_overridable_keys(&root, manifest_path, "overridable-per-region")?;
    let overridable_per_layer =
        read_overridable_keys(&root, manifest_path, "overridable-per-layer")?;
    let display_name = optional_module_string(&root, manifest_path, "display-name")?;
    let description = optional_module_string(&root, manifest_path, "description")?;
    let author = optional_module_string(&root, manifest_path, "author")?;
    let license = optional_module_string(&root, manifest_path, "license")?;
    let toggleable =
        optional_bool(&root, manifest_path, "module.toggleable")?.unwrap_or_else(|| {
            provenance == ModuleProvenance::External || stage.contains("PostProcess")
        });
    let enabled_by_default =
        optional_bool(&root, manifest_path, "module.enabled-by-default")?.unwrap_or(true);
    let region_splits = parse_region_splits(&root, manifest_path)?;
    validate_region_splits(&region_splits, manifest_path)?;
    let pages = parse_and_validate_pages(&root, manifest_path, provenance)?;
    let paint_only = optional_bool(&root, manifest_path, "paint_only")?.unwrap_or(false);
    if paint_only && region_splits.is_empty() {
        return Err(LoadError {
            path: manifest_path.to_path_buf(),
            field: Some("paint_only".to_string()),
            kind: LoadErrorKind::PaintOnlyWithoutRegionSplit,
            message: "`paint_only = true` requires at least one `[[region_split]]` entry: \
                      a paint-only module with no declared semantics would be skipped on \
                      every layer (ADR-0071)"
                .to_string(),
        });
    }
    if placeholder_wasm {
        diagnostics.push(LoadDiagnostic {
            level: DiagnosticLevel::Warning,
            path: wasm_path.to_path_buf(),
            field: None,
            message: format!(
                "companion .wasm for '{}' is a placeholder ({} bytes); \
                 module will be skipped at runtime until a valid component is built",
                module_id,
                fs::metadata(wasm_path).map(|m| m.len()).unwrap_or(0)
            ),
        });
    }

    let priority = parse_module_priority(&root, manifest_path, &module_id)?;

    let module = LoadedModuleBuilder::new(module_id, version, stage, wasm_path.to_path_buf())
        .ir_reads(required_string_array(
            &root,
            manifest_path,
            "ir-access.reads",
        )?)
        .ir_writes(required_string_array(
            &root,
            manifest_path,
            "ir-access.writes",
        )?)
        .claims(validate_claim_ids(
            &required_string_array(&root, manifest_path, "claims.holds")?,
            manifest_path,
        )?)
        .requires_claims(required_string_array(
            &root,
            manifest_path,
            "claims.requires",
        )?)
        .incompatible_with(required_string_array(
            &root,
            manifest_path,
            "compatibility.incompatible-with",
        )?)
        .requires_modules(required_string_array(
            &root,
            manifest_path,
            "compatibility.requires",
        )?)
        .after(optional_string_array(
            &root,
            manifest_path,
            "compatibility.after",
        )?)
        .before(optional_string_array(
            &root,
            manifest_path,
            "compatibility.before",
        )?)
        .priority(priority)
        .min_host_version(required_semver(
            &root,
            manifest_path,
            "compatibility.min-host-version",
        )?)
        .min_ir_schema(required_semver(
            &root,
            manifest_path,
            "compatibility.min-ir-schema",
        )?)
        .max_ir_schema(required_semver(
            &root,
            manifest_path,
            "compatibility.max-ir-schema",
        )?)
        .config_schema(config_schema)
        .layer_parallel_safe(layer_parallel_safe)
        .placeholder_wasm(placeholder_wasm)
        .provenance(provenance)
        .region_splits(region_splits)
        .paint_only(paint_only)
        .pages(pages)
        .display_name(display_name)
        .description(description)
        .author(author)
        .license(license)
        .toggleable(toggleable)
        .enabled_by_default(enabled_by_default)
        .overridable_per_region(overridable_per_region)
        .overridable_per_layer(overridable_per_layer)
        .field_metadata(field_metadata)
        .build();

    Ok(IngestedManifest {
        module,
        diagnostics,
    })
}

/// Validates that all held claim IDs are known fill-role claims.
/// Unknown claim IDs cause a LoadError with kind Validation.
/// Fill-style claims (prefix `claim:`) are validated against FILL_CLAIM_IDS.
/// At manifest load time we accept any `claim:*` ID — the previous hardcoded
/// `RECOGNIZED_NONFILL_CLAIM_IDS` allowlist (containing just `"claim:ironing"`)
/// required every new non-fill claim to be added here, which silently rotted
/// against the actual set of holders declared in core-module manifests.
///
/// Typos in claim IDs are caught downstream by the DAG validator's
/// `MissingDependency` pass: a `requires`-side typo names a claim no module
/// holds, surfacing as a structured error at startup. A `holds`-side typo
/// (claim that nobody requires) is benign — the claim simply never fires.
///
/// Fill-role claims are still privileged: `FILL_CLAIM_IDS` defines the five
/// interchangeable roles (top, bottom, bridge, sparse, internal solid) that the dispatch
/// pipeline routes to fill modules. Non-fill claims are opaque labels.
fn validate_claim_ids(holds: &[String], _manifest_path: &Path) -> Result<Vec<String>, LoadError> {
    // No load-time gating beyond the `claim:` prefix convention. Anything
    // that doesn't start with `claim:` is a non-claim string (used by
    // legacy `holds` entries) and passes through; anything that does is
    // accepted as a potential holder. Catalog-wide validation happens in
    // `validate_startup_dag::validate_missing_dependencies`.
    Ok(holds.to_vec())
}

fn discover_manifest_paths(root: &Path) -> Result<Vec<PathBuf>, LoadError> {
    let mut manifests = Vec::new();
    let directory = fs::read_dir(root).map_err(|error| LoadError {
        path: root.to_path_buf(),
        field: None,
        kind: LoadErrorKind::Io,
        message: format!("failed to read module root: {error}"),
    })?;

    for entry in directory {
        let entry = entry.map_err(|error| LoadError {
            path: root.to_path_buf(),
            field: None,
            kind: LoadErrorKind::Io,
            message: format!("failed to enumerate module root entries: {error}"),
        })?;
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) == Some("toml") {
            // `Cargo.toml` lives beside a module manifest when the module is
            // also a Cargo crate (e.g. core-modules subdirs). It is not a
            // module manifest itself; the same guard exists in the
            // subdirectory branch below.
            if path.file_name().and_then(|n| n.to_str()) != Some("Cargo.toml") {
                manifests.push(path);
            }
        } else if path.is_dir() {
            // Scan one level of subdirectories for module manifests.
            // This supports the core-module layout where each module is a
            // subdirectory containing {stem}.toml + {stem}.wasm.
            if let Ok(sub_dir) = fs::read_dir(&path) {
                for sub_entry in sub_dir.flatten() {
                    let sub_path = sub_entry.path();
                    if sub_path.extension().and_then(|v| v.to_str()) == Some("toml")
                        && sub_path.file_name().and_then(|n| n.to_str()) != Some("Cargo.toml")
                    {
                        manifests.push(sub_path);
                    }
                }
            }
        }
    }

    manifests.sort();
    Ok(manifests)
}

fn ensure_same_stem_wasm_exists(manifest_path: &Path, wasm_path: &Path) -> Result<(), LoadError> {
    if wasm_path.is_file() {
        return Ok(());
    }

    Err(LoadError {
        path: manifest_path.to_path_buf(),
        field: Some(String::from("wasm_path")),
        kind: LoadErrorKind::MissingWasm,
        message: format!(
            "manifest requires a same-stem '.wasm' file beside it, but '{}' was not found",
            wasm_path.display()
        ),
    })
}

fn required_stage(
    root: &Value,
    manifest_path: &Path,
    field: &'static str,
) -> Result<StageId, LoadError> {
    if root.get("stage").is_none() {
        return Err(LoadError {
            path: manifest_path.to_path_buf(),
            field: Some(String::from("stage")),
            kind: LoadErrorKind::Schema,
            message: String::from(
                "missing required manifest section '[stage]' (page-only plugins are not supported in v1)",
            ),
        });
    }
    let stage = required_string(root, manifest_path, field)?;
    if known_stage_ids().contains(&stage.as_str()) {
        Ok(stage)
    } else {
        Err(LoadError {
            path: manifest_path.to_path_buf(),
            field: Some(String::from(field)),
            kind: LoadErrorKind::Validation,
            message: format!("unknown stage id '{stage}'"),
        })
    }
}

/// Computes the lowercase hex SHA-256 digest of a file on disk.
pub fn sha256_file_hex(path: &Path) -> Result<String, std::io::Error> {
    let bytes = fs::read(path)?;
    let digest = Sha256::digest(&bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    Ok(out)
}

#[derive(serde::Deserialize)]
struct BundleAuditRecord {
    schema_version: u32,
    files: BTreeMap<String, String>,
}

/// Verifies `.pnp-audit.json` if present beside `manifest_path` (P3.7).
///
/// Search-path modules have no audit record and pass as unverified. Installed
/// bundles carry `.pnp-audit.json` recording SHA-256 digests for `plugin.wasm`
/// (or the paired `.wasm`) and every page asset; any mismatch or missing file
/// refuses the module with [`LoadErrorKind::AuditModified`].
pub fn verify_bundle_audit(manifest_path: &Path, wasm_path: &Path) -> Result<(), LoadError> {
    let Some(bundle_dir) = manifest_path.parent() else {
        return Ok(());
    };
    let audit_path = bundle_dir.join(PLUGIN_AUDIT_FILENAME);
    if !audit_path.exists() {
        return Ok(());
    }

    let raw = fs::read_to_string(&audit_path).map_err(|e| LoadError {
        path: audit_path.clone(),
        field: None,
        kind: LoadErrorKind::AuditModified,
        message: format!("installed plugin bundle audit record is unreadable (modified): {e}"),
    })?;
    let record: BundleAuditRecord = serde_json::from_str(&raw).map_err(|e| LoadError {
        path: audit_path.clone(),
        field: None,
        kind: LoadErrorKind::AuditModified,
        message: format!("installed plugin bundle audit record is corrupt (modified): {e}"),
    })?;
    if record.schema_version != 1 {
        return Err(LoadError {
            path: audit_path,
            field: Some(String::from("schema_version")),
            kind: LoadErrorKind::AuditModified,
            message: format!(
                "installed plugin bundle audit record has unsupported schema_version {} (modified)",
                record.schema_version
            ),
        });
    }

    let wasm_name = wasm_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("plugin.wasm");
    if !record.files.contains_key(wasm_name) {
        return Err(LoadError {
            path: wasm_path.to_path_buf(),
            field: Some(String::from("wasm_path")),
            kind: LoadErrorKind::AuditModified,
            message: format!(
                "installed plugin bundle is modified: audit record does not cover '{wasm_name}'"
            ),
        });
    }

    for (rel_path, expected_hex) in &record.files {
        if !is_safe_bundle_relative_path(rel_path) {
            return Err(LoadError {
                path: audit_path,
                field: Some(rel_path.clone()),
                kind: LoadErrorKind::AuditModified,
                message: format!(
                    "installed plugin bundle is modified: unsafe relative path '{rel_path}' in audit record"
                ),
            });
        }
        let target = bundle_dir.join(rel_path);
        if has_symlink_component(bundle_dir, rel_path) {
            return Err(LoadError {
                path: target,
                field: Some(rel_path.clone()),
                kind: LoadErrorKind::AuditModified,
                message: format!(
                    "installed plugin bundle is modified: symlink not allowed at '{rel_path}'"
                ),
            });
        }
        let actual_hex = sha256_file_hex(&target).map_err(|e| LoadError {
            path: target.clone(),
            field: Some(rel_path.clone()),
            kind: LoadErrorKind::AuditModified,
            message: format!(
                "installed plugin bundle is modified: missing or unreadable audited file '{rel_path}': {e}"
            ),
        })?;
        if !actual_hex.eq_ignore_ascii_case(expected_hex.trim()) {
            return Err(LoadError {
                path: target,
                field: Some(rel_path.clone()),
                kind: LoadErrorKind::AuditModified,
                message: format!(
                    "installed plugin bundle is modified: SHA-256 mismatch for '{rel_path}' \
                     (expected {expected_hex}, got {actual_hex})"
                ),
            });
        }
    }

    Ok(())
}

fn is_safe_bundle_relative_path(rel: &str) -> bool {
    if rel.is_empty() || rel.starts_with('/') || rel.starts_with('\\') {
        return false;
    }
    let path = Path::new(rel);
    if path.is_absolute() {
        return false;
    }
    for comp in path.components() {
        match comp {
            std::path::Component::Normal(_) => {}
            _ => return false,
        }
    }
    true
}

fn has_symlink_component(root: &Path, rel: &str) -> bool {
    let mut cur = root.to_path_buf();
    for comp in Path::new(rel).components() {
        if let std::path::Component::Normal(part) = comp {
            cur.push(part);
            if let Ok(meta) = fs::symlink_metadata(&cur) {
                if meta.file_type().is_symlink() {
                    return true;
                }
            }
        }
    }
    false
}

fn parse_and_validate_pages(
    root: &Value,
    manifest_path: &Path,
    provenance: ModuleProvenance,
) -> Result<Vec<PluginPageDeclaration>, LoadError> {
    let Some(pages_val) = root.get("pages") else {
        return Ok(Vec::new());
    };
    let array = pages_val.as_array().ok_or_else(|| LoadError {
        path: manifest_path.to_path_buf(),
        field: Some(String::from("pages")),
        kind: LoadErrorKind::Schema,
        message: String::from("manifest field 'pages' must be a TOML array of tables ([[pages]])"),
    })?;

    let mut seen_names = std::collections::HashSet::new();
    let mut pages = Vec::with_capacity(array.len());
    for (idx, item) in array.iter().enumerate() {
        let table = item.as_table().ok_or_else(|| LoadError {
            path: manifest_path.to_path_buf(),
            field: Some(format!("pages[{idx}]")),
            kind: LoadErrorKind::Schema,
            message: format!("manifest entry 'pages[{idx}]' must be a TOML table"),
        })?;

        let read_nonempty = |key: &str| -> Result<String, LoadError> {
            let val = table
                .get(key)
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| LoadError {
                    path: manifest_path.to_path_buf(),
                    field: Some(format!("pages[{idx}].{key}")),
                    kind: LoadErrorKind::Schema,
                    message: format!(
                        "manifest entry 'pages[{idx}].{key}' must be a non-empty string"
                    ),
                })?;
            Ok(val.to_string())
        };

        let name = read_nonempty("name")?;
        let title = read_nonempty("title")?;
        let entry = read_nonempty("entry")?;

        if !seen_names.insert(name.clone()) {
            return Err(LoadError {
                path: manifest_path.to_path_buf(),
                field: Some(format!("pages[{idx}].name")),
                kind: LoadErrorKind::Validation,
                message: format!(
                    "duplicate plugin page name '{name}' in [[pages]]: each page name must be unique"
                ),
            });
        }

        let normalized_entry = entry.replace('\\', "/");
        if !is_safe_bundle_relative_path(&normalized_entry)
            || !normalized_entry.starts_with("pages/")
            || !normalized_entry.ends_with(".html")
        {
            return Err(LoadError {
                path: manifest_path.to_path_buf(),
                field: Some(format!("pages[{idx}].entry")),
                kind: LoadErrorKind::Validation,
                message: format!(
                    "plugin page entry '{entry}' must be a relative 'pages/*.html' path with no traversal"
                ),
            });
        }

        if provenance == ModuleProvenance::External {
            if let Some(bundle_dir) = manifest_path.parent() {
                if has_symlink_component(bundle_dir, &normalized_entry) {
                    return Err(LoadError {
                        path: manifest_path.to_path_buf(),
                        field: Some(format!("pages[{idx}].entry")),
                        kind: LoadErrorKind::Validation,
                        message: format!("plugin page entry '{entry}' must not traverse symlinks"),
                    });
                }
                let full_entry = bundle_dir.join(&normalized_entry);
                if !full_entry.is_file() {
                    return Err(LoadError {
                        path: manifest_path.to_path_buf(),
                        field: Some(format!("pages[{idx}].entry")),
                        kind: LoadErrorKind::Validation,
                        message: format!("plugin page entry '{entry}' does not exist in bundle"),
                    });
                }
            }
        }

        pages.push(PluginPageDeclaration {
            name,
            title,
            entry: normalized_entry,
        });
    }

    Ok(pages)
}

fn effective_parallel_safety(
    manifest_path: &Path,
    stage: &str,
    declared: bool,
    diagnostics: &mut Vec<LoadDiagnostic>,
) -> bool {
    if stage == "PostPass::LayerFinalization" {
        if declared {
            diagnostics.push(LoadDiagnostic {
                level: DiagnosticLevel::Warning,
                path: manifest_path.to_path_buf(),
                field: Some(String::from("hints.layer-parallel-safe")),
                message: String::from(
                    "PostPass::LayerFinalization modules are always serialized; normalizing layer-parallel-safe to false",
                ),
            });
        }
        false
    } else {
        declared
    }
}

/// Parses the optional top-level `[[region_split]]` TOML array into a
/// `Vec<RegionSplitDeclaration>`. Returns an empty vec when the key is absent.
/// Pre-checks for `value_type = "scalar"` before strict deserialization so
/// that the specific `ScalarValueTypeNotAllowedInRegionSplit` error is returned
/// instead of the generic `Schema` error that `toml-serde` would produce.
fn parse_region_splits(
    root: &Value,
    manifest_path: &Path,
) -> Result<Vec<RegionSplitDeclaration>, LoadError> {
    let Some(array) = root.get("region_split") else {
        return Ok(Vec::new());
    };

    let array = array.as_array().ok_or_else(|| LoadError {
        path: manifest_path.to_path_buf(),
        field: Some("region_split".to_string()),
        kind: LoadErrorKind::Schema,
        message: "`region_split` must be a TOML array of tables".to_string(),
    })?;

    // Pre-scan for `value_type = "scalar"` before strict deserialization.
    // If found, surface the specific architectural-rejection error variant
    // rather than the generic Schema error toml-serde would produce.
    for (idx, entry) in array.iter().enumerate() {
        if let Some(table) = entry.as_table() {
            if let Some(vt) = table.get("value_type").and_then(|v| v.as_str()) {
                if vt == "scalar" {
                    let semantic = table
                        .get("semantic")
                        .and_then(|s| s.as_str())
                        .unwrap_or("")
                        .to_string();
                    return Err(LoadError {
                        path: manifest_path.to_path_buf(),
                        field: Some(format!("region_split[{idx}].value_type")),
                        kind: LoadErrorKind::ScalarValueTypeNotAllowedInRegionSplit { semantic },
                        message: "value_type = \"scalar\" is architecturally forbidden (D13); \
                                  use \"flag\", \"tool_index\", or \"custom_string\" instead"
                            .to_string(),
                    });
                }
            }
        }
    }

    let mut result = Vec::with_capacity(array.len());
    for (idx, entry) in array.iter().enumerate() {
        let decl: RegionSplitDeclaration =
            entry
                .clone()
                .try_into()
                .map_err(|e: toml::de::Error| LoadError {
                    path: manifest_path.to_path_buf(),
                    field: Some(format!("region_split[{idx}]")),
                    kind: LoadErrorKind::Schema,
                    message: format!("failed to deserialize region_split entry: {e}"),
                })?;
        result.push(decl);
    }
    Ok(result)
}

/// Validates a parsed `Vec<RegionSplitDeclaration>` against the architectural
/// rules defined in packet 92:
/// 1. No two entries may share the same `semantic` (duplicate check).
/// 2. Community semantics (not in `CORE_REGION_SPLIT_PRIORITIES`) must have
///    `priority >= COMMUNITY_PRIORITY_FLOOR`.
/// 3. Core semantics must have the exact priority registered in
///    `CORE_REGION_SPLIT_PRIORITIES`.
///
/// Note: scalar `value_type` rejection is handled in [`parse_region_splits`]
/// before deserialization.
fn validate_region_splits(
    splits: &[RegionSplitDeclaration],
    manifest_path: &Path,
) -> Result<(), LoadError> {
    // --- 1. Duplicate semantic check ---
    let mut seen: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for (idx, decl) in splits.iter().enumerate() {
        if let Some(_prev_idx) = seen.insert(decl.semantic.as_str(), idx) {
            return Err(LoadError {
                path: manifest_path.to_path_buf(),
                field: Some("region_split".to_string()),
                kind: LoadErrorKind::DuplicateRegionSplitSemantic {
                    semantic: decl.semantic.clone(),
                    first_line: None,
                    second_line: None,
                },
                message: format!(
                    "duplicate region_split semantic '{}': each semantic may only appear once per manifest",
                    decl.semantic
                ),
            });
        }
    }

    // --- 2 & 3. Priority checks (community floor + core mismatch) ---
    for decl in splits {
        let core_priority = slicer_schema::CORE_REGION_SPLIT_PRIORITIES
            .iter()
            .find(|(name, _)| *name == decl.semantic.as_str())
            .map(|(_, p)| *p);

        match core_priority {
            Some(expected) => {
                // Core semantic: priority must exactly match the registered value.
                if decl.priority != expected {
                    return Err(LoadError {
                        path: manifest_path.to_path_buf(),
                        field: Some("region_split".to_string()),
                        kind: LoadErrorKind::CorePriorityMismatch {
                            semantic: decl.semantic.clone(),
                            given_priority: decl.priority,
                            expected_priority: expected,
                        },
                        message: format!(
                            "core semantic '{}' must have priority {}, but {} was declared",
                            decl.semantic, expected, decl.priority
                        ),
                    });
                }
            }
            None => {
                // Community semantic: priority must be >= floor.
                if decl.priority < slicer_schema::COMMUNITY_PRIORITY_FLOOR {
                    return Err(LoadError {
                        path: manifest_path.to_path_buf(),
                        field: Some("region_split".to_string()),
                        kind: LoadErrorKind::CommunityPriorityBelowFloor {
                            semantic: decl.semantic.clone(),
                            given_priority: decl.priority,
                            floor: slicer_schema::COMMUNITY_PRIORITY_FLOOR,
                        },
                        message: format!(
                            "community semantic '{}' priority {} is below the minimum floor of {}",
                            decl.semantic,
                            decl.priority,
                            slicer_schema::COMMUNITY_PRIORITY_FLOOR
                        ),
                    });
                }
            }
        }
    }

    Ok(())
}

struct ParsedConfigSchema {
    schema: ConfigSchema,
    metadata: BTreeMap<String, FieldMetadata>,
}

fn read_config_schema(root: &Value, manifest_path: &Path) -> Result<ParsedConfigSchema, LoadError> {
    let Some(schema) = get_value(root, "config.schema") else {
        return Ok(ParsedConfigSchema {
            schema: ConfigSchema::default(),
            metadata: BTreeMap::new(),
        });
    };

    let table = schema.as_table().ok_or_else(|| LoadError {
        path: manifest_path.to_path_buf(),
        field: Some(String::from("config.schema")),
        kind: LoadErrorKind::Schema,
        message: String::from("manifest field 'config.schema' must be a TOML table"),
    })?;

    let mut entries = BTreeMap::new();
    let mut metadata = BTreeMap::new();
    for (key, value) in table {
        let entry = parse_config_field_entry(key, value, manifest_path)?;
        entries.insert(key.clone(), entry);
        if let Some(field_table) = value.as_table() {
            let field_metadata = parse_field_metadata(key, field_table, manifest_path)?;
            if field_metadata != FieldMetadata::default() {
                metadata.insert(key.clone(), field_metadata);
            }
        }
    }

    Ok(ParsedConfigSchema {
        schema: ConfigSchema { entries },
        metadata,
    })
}

/// Parse optional `[module]` display metadata strings.
fn optional_module_string(
    root: &Value,
    manifest_path: &Path,
    key: &'static str,
) -> Result<Option<String>, LoadError> {
    let Some(value) = root.get("module").and_then(|module| module.get(key)) else {
        return Ok(None);
    };
    let text = value.as_str().ok_or_else(|| LoadError {
        path: manifest_path.to_path_buf(),
        field: Some(format!("module.{key}")),
        kind: LoadErrorKind::Schema,
        message: format!("manifest field 'module.{key}' must be a string"),
    })?;
    Ok(Some(text.to_owned()))
}

/// Parse `[config.<section>] keys = [...]` (region/layer override key lists).
fn read_overridable_keys(
    root: &Value,
    manifest_path: &Path,
    section: &'static str,
) -> Result<Vec<String>, LoadError> {
    let Some(config) = root.get("config") else {
        return Ok(Vec::new());
    };
    let Some(value) = config.get(section) else {
        return Ok(Vec::new());
    };
    let field = format!("config.{section}");
    let table = value.as_table().ok_or_else(|| LoadError {
        path: manifest_path.to_path_buf(),
        field: Some(field.clone()),
        kind: LoadErrorKind::Schema,
        message: format!("manifest field '{field}' must be a TOML table"),
    })?;
    let Some(keys) = table.get("keys") else {
        return Ok(Vec::new());
    };
    let keys_field = format!("config.{section}.keys");
    let array = keys.as_array().ok_or_else(|| LoadError {
        path: manifest_path.to_path_buf(),
        field: Some(keys_field.clone()),
        kind: LoadErrorKind::Schema,
        message: format!("manifest field '{keys_field}' must be an array of strings"),
    })?;
    let mut out = Vec::with_capacity(array.len());
    for item in array {
        let key = item.as_str().ok_or_else(|| LoadError {
            path: manifest_path.to_path_buf(),
            field: Some(keys_field.clone()),
            kind: LoadErrorKind::Schema,
            message: format!("manifest field '{keys_field}' must be an array of strings"),
        })?;
        out.push(key.to_owned());
    }
    Ok(out)
}

fn parse_field_metadata(
    field_key: &str,
    table: &toml::map::Map<String, Value>,
    manifest_path: &Path,
) -> Result<FieldMetadata, LoadError> {
    let mut metadata = FieldMetadata::default();
    if let Some(value) = table.get("scope") {
        let scope = value.as_str().ok_or_else(|| {
            config_field_type_error(
                manifest_path,
                field_key,
                "scope",
                "one of \"print\", \"filament\" or \"printer\"",
            )
        })?;
        if !matches!(scope, "print" | "filament" | "printer") {
            return Err(config_field_type_error(
                manifest_path,
                field_key,
                "scope",
                "one of \"print\", \"filament\" or \"printer\"",
            ));
        }
        metadata.scope = Some(scope.to_owned());
    }
    let read_flag = |key: &'static str| -> Result<Option<bool>, LoadError> {
        let Some(value) = table.get(key) else {
            return Ok(None);
        };
        value
            .as_bool()
            .map(Some)
            .ok_or_else(|| config_field_type_error(manifest_path, field_key, key, "a boolean"))
    };
    metadata.internal = read_flag("internal")?.unwrap_or(false);
    metadata.required = read_flag("required")?.unwrap_or(false);
    if let Some(value) = table.get("ratio_over") {
        let ratio = value
            .as_str()
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .ok_or_else(|| {
                config_field_type_error(
                    manifest_path,
                    field_key,
                    "ratio_over",
                    "a non-empty string",
                )
            })?;
        metadata.ratio_over = Some(ratio.to_owned());
    }
    metadata.overridable_per_object = read_flag("overridable_per_object")?;
    metadata.overridable_per_region = read_flag("overridable_per_region")?;
    metadata.overridable_per_layer = read_flag("overridable_per_layer")?;

    if let Some(value) = table.get("value_labels") {
        let labels_table = value.as_table().ok_or_else(|| {
            config_field_type_error(
                manifest_path,
                field_key,
                "value_labels",
                "a table of string labels",
            )
        })?;
        let mut labels = BTreeMap::new();
        for (label_key, label_value) in labels_table {
            let label = label_value.as_str().ok_or_else(|| {
                config_field_type_error(
                    manifest_path,
                    field_key,
                    "value_labels",
                    "a table of string labels",
                )
            })?;
            labels.insert(label_key.clone(), label.to_owned());
        }
        metadata.value_labels = Some(labels);
    }

    if let Some(value) = table.get("ui_placement") {
        let ui_table = value.as_table().ok_or_else(|| {
            config_field_type_error(
                manifest_path,
                field_key,
                "ui_placement",
                "a table with required string 'tab' and optional 'section', 'group', 'order'",
            )
        })?;
        let tab = ui_table
            .get("tab")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|tab| !tab.is_empty())
            .ok_or_else(|| {
                LoadError {
                    path: manifest_path.to_path_buf(),
                    field: Some(format!("config.schema.{field_key}.ui_placement.tab")),
                    kind: LoadErrorKind::Schema,
                    message: format!(
                        "manifest field 'config.schema.{field_key}.ui_placement.tab' must be a non-empty string"
                    ),
                }
            })?
            .to_owned();
        let read_opt_string = |key: &str| -> Result<Option<String>, LoadError> {
            match ui_table.get(key) {
                None => Ok(None),
                Some(value) => value.as_str().map(|s| Some(s.to_owned())).ok_or_else(|| {
                    LoadError {
                        path: manifest_path.to_path_buf(),
                        field: Some(format!(
                            "config.schema.{field_key}.ui_placement.{key}"
                        )),
                        kind: LoadErrorKind::Schema,
                        message: format!(
                            "manifest field 'config.schema.{field_key}.ui_placement.{key}' must be a string"
                        ),
                    }
                }),
            }
        };
        let section = read_opt_string("section")?;
        let group = read_opt_string("group")?;
        let order = match ui_table.get("order") {
            None => 0,
            Some(value) => {
                let integer = value.as_integer().ok_or_else(|| LoadError {
                    path: manifest_path.to_path_buf(),
                    field: Some(format!("config.schema.{field_key}.ui_placement.order")),
                    kind: LoadErrorKind::Schema,
                    message: format!(
                        "manifest field 'config.schema.{field_key}.ui_placement.order' must be an integer"
                    ),
                })?;
                i32::try_from(integer).map_err(|_| LoadError {
                    path: manifest_path.to_path_buf(),
                    field: Some(format!("config.schema.{field_key}.ui_placement.order")),
                    kind: LoadErrorKind::Schema,
                    message: format!(
                        "manifest field 'config.schema.{field_key}.ui_placement.order' is out of range for i32"
                    ),
                })?
            }
        };
        metadata.ui_placement = Some(UiPlacement {
            tab,
            section,
            group,
            order,
        });
    }

    if let Some(value) = table.get("visible_if") {
        let json = toml_value_to_json(value).ok_or_else(|| {
            config_field_type_error(
                manifest_path,
                field_key,
                "visible_if",
                "a JSON-compatible predicate table",
            )
        })?;
        metadata.visible_if = Some(VisibleIf::from_json(&json));
    }

    Ok(metadata)
}

fn toml_value_to_json(value: &Value) -> Option<serde_json::Value> {
    match value {
        Value::String(text) => Some(serde_json::Value::String(text.clone())),
        Value::Integer(integer) => Some(serde_json::Value::from(*integer)),
        Value::Float(float) => serde_json::Number::from_f64(*float).map(serde_json::Value::Number),
        Value::Boolean(flag) => Some(serde_json::Value::Bool(*flag)),
        Value::Array(items) => items
            .iter()
            .map(toml_value_to_json)
            .collect::<Option<Vec<_>>>()
            .map(serde_json::Value::Array),
        Value::Table(table) => {
            let mut map = serde_json::Map::new();
            for (key, item) in table {
                map.insert(key.clone(), toml_value_to_json(item)?);
            }
            Some(serde_json::Value::Object(map))
        }
        Value::Datetime(_) => None,
    }
}

/// Parses a single `[config.schema.<key>]` entry from a TOML value.
///
/// Handles both the shorthand string form:
///   `wall_loops = "int"`
/// and the full table form:
///   `[config.schema.wall_loops]`
///   `type = "int"`
///   `default = 3`
///   `min = 1`
///   `max = 10`
///   `display = "Wall Count"`
///   `group = "Walls"`
fn parse_config_field_entry(
    field_key: &str,
    value: &toml::Value,
    manifest_path: &Path,
) -> Result<ConfigFieldEntry, LoadError> {
    // Handle shorthand: value is just a string like "int" or "float"
    if let Some(type_str) = value.as_str() {
        let parsed_default = if type_str == "percent" || type_str == "float_or_percent" {
            // Shorthand form carries no `default` — percent/float_or_percent
            // fields always need one (they're base-value-relative), so this
            // is rejected rather than silently defaulting to 0 (packet 150).
            Some(parse_percent_default(
                field_key,
                type_str,
                None,
                manifest_path,
            )?)
        } else {
            None
        };
        return Ok(ConfigFieldEntry {
            field_type: type_str.to_string(),
            parsed_default,
            ..Default::default()
        });
    }

    // Full table form
    let table = value.as_table().ok_or_else(|| LoadError {
        path: manifest_path.to_path_buf(),
        field: Some(format!("config.schema.{field_key}")),
        kind: LoadErrorKind::Schema,
        message: format!(
            "config.schema.{} must be a string (e.g. '\"int\"') or a table",
            field_key
        ),
    })?;

    let field_type = get_string(
        table,
        manifest_path,
        &format!("config.schema.{field_key}.type"),
        "type",
    )?;
    let default_value = table.get("default");
    let default = default_value.map(toml_default_to_wire);
    // Host-owned `float_or_percent` / `percent` keys may omit `default`: the
    // host channel owns the effective default and the module mirrors only the
    // schema shape (S9). A non-host key still requires a well-formed default.
    let host_owned = slicer_ir::resolved_config::ResolvedConfig::host_config_keys()
        .iter()
        .any(|row| row.key == field_key && row.field_type == field_type)
        || slicer_ir::resolved_config::HOST_RUNTIME_KEYS
            .iter()
            .any(|row| row.key == field_key && row.field_type == field_type)
        || slicer_ir::feedrate::SPEED_KEYS
            .iter()
            .any(|(key, _)| *key == field_key);
    // Retain the parsed percent default on the entry (packet 185 / DEV-100)
    // instead of discarding it, so the resolver can thread the
    // `Percent` / `FloatOrPercent` variant into `ResolvedConfig.extensions`.
    let parsed_default = if field_type == "percent" || field_type == "float_or_percent" {
        if default_value.is_none() && host_owned {
            None
        } else {
            Some(parse_percent_default(
                field_key,
                &field_type,
                default_value,
                manifest_path,
            )?)
        }
    } else {
        None
    };
    let min = get_float_opt(table, "min");
    let max = get_float_opt(table, "max");
    let step = get_float_opt(table, "step");
    let display = get_string_opt(table, "display");
    let description = get_string_opt(table, "description");
    let group = get_string_opt(table, "group");
    let unit = get_string_opt(table, "unit");
    let advanced = table
        .get("advanced")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let values = table.get("values").and_then(|v| {
        v.as_array().map(|arr| {
            arr.iter()
                .filter_map(|item| item.as_str().map(String::from))
                .collect()
        })
    });
    let max_length = table
        .get("max_length")
        .and_then(|v| v.as_integer().map(|i| i as usize));
    let min_list_length = table
        .get("min_list_length")
        .and_then(|v| v.as_integer().map(|i| i as usize));
    let max_list_length = table
        .get("max_list_length")
        .and_then(|v| v.as_integer().map(|i| i as usize));
    let selector = table
        .get("selector")
        .map(|value| {
            value.as_bool().ok_or_else(|| {
                config_field_type_error(manifest_path, field_key, "selector", "a boolean")
            })
        })
        .transpose()?
        .unwrap_or(false);
    let base_key = table
        .get("base_key")
        .map(|value| {
            value.as_str().map(String::from).ok_or_else(|| {
                config_field_type_error(manifest_path, field_key, "base_key", "a string")
            })
        })
        .transpose()?;
    // `ratio_over` is the OrcaSlicer hint for a percent field's relative base
    // resolved at module runtime (carried in `FieldMetadata::ratio_over` rather
    // than forcing host-side `expand_automatic_values` via `base_key`). If both
    // `base_key` and `ratio_over` are declared, they must agree.
    let ratio_over = table
        .get("ratio_over")
        .map(|value| {
            value
                .as_str()
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(String::from)
                .ok_or_else(|| {
                    config_field_type_error(
                        manifest_path,
                        field_key,
                        "ratio_over",
                        "a non-empty string",
                    )
                })
        })
        .transpose()?;
    if let (Some(base), Some(ratio)) = (base_key.as_deref(), ratio_over.as_deref()) {
        if base != ratio {
            return Err(LoadError {
                path: manifest_path.to_path_buf(),
                field: Some(format!("config.schema.{field_key}.ratio_over")),
                kind: LoadErrorKind::Schema,
                message: format!(
                    "config.schema.{field_key} declares both base_key = \"{base}\" and ratio_over = \"{ratio}\"; they must agree"
                ),
            });
        }
    }
    let denied_scopes = match table.get("denied_scopes") {
        Some(value) => {
            let values = value.as_array().ok_or_else(|| {
                config_field_type_error(
                    manifest_path,
                    field_key,
                    "denied_scopes",
                    "an array of strings",
                )
            })?;
            values
                .iter()
                .map(|item| {
                    item.as_str().map(String::from).ok_or_else(|| {
                        config_field_type_error(
                            manifest_path,
                            field_key,
                            "denied_scopes",
                            "an array of strings",
                        )
                    })
                })
                .collect::<Result<Vec<_>, _>>()?
        }
        None => Vec::new(),
    };
    let tags = table
        .get("tags")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| item.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    let vector_scope = match table.get("vector_scope") {
        Some(value) => match value.as_str() {
            Some("none") => VectorScope::None,
            Some("tool") => VectorScope::Tool,
            Some("extruder") => VectorScope::Extruder,
            _ => {
                return Err(config_field_type_error(
                    manifest_path,
                    field_key,
                    "vector_scope",
                    "one of \"none\", \"tool\" or \"extruder\"",
                ))
            }
        },
        None => VectorScope::None,
    };
    // A list field is already a whole vector; there is nothing to explode.
    if vector_scope != VectorScope::None && field_type.ends_with("-list") {
        return Err(config_field_type_error(
            manifest_path,
            field_key,
            "vector_scope",
            "\"none\" or absent on a list-typed field",
        ));
    }
    // `config_block = false` marks a field as omitted from the resolved
    // config block; absent means the field is emitted (the default).
    let config_block = table
        .get("config_block")
        .map(|value| {
            value.as_bool().ok_or_else(|| {
                config_field_type_error(manifest_path, field_key, "config_block", "a boolean")
            })
        })
        .transpose()?
        .unwrap_or(true);

    Ok(ConfigFieldEntry {
        field_type,
        default,
        parsed_default,
        min,
        max,
        step,
        display,
        description,
        group,
        unit,
        advanced,
        values,
        max_length,
        min_list_length,
        max_list_length,
        tags,
        selector,
        base_key,
        denied_scopes,
        omit_from_config_block: !config_block,
        vector_scope,
    })
}

fn config_field_type_error(
    manifest_path: &Path,
    field_key: &str,
    property: &str,
    expected: &str,
) -> LoadError {
    let field = format!("config.schema.{field_key}.{property}");
    LoadError {
        path: manifest_path.to_path_buf(),
        field: Some(field.clone()),
        kind: LoadErrorKind::Schema,
        message: format!("manifest field '{field}' must be {expected}"),
    }
}

/// Parses and validates a `[config.schema.<key>]` `default` for the
/// `"percent"` / `"float_or_percent"` field types (packet 150,
/// OrcaSlicer `coPercent` / `coFloatOrPercent` parity — D-104h) into the
/// [`ConfigValue`] it represents.
///
/// * `"percent"` requires a `"<number>%"` string default → `ConfigValue::Percent(n)`.
/// * `"float_or_percent"` accepts either a `"<number>%"` string
///   (→ `ConfigValue::FloatOrPercent { value: n, is_percent: true }`) or a
///   bare numeric literal (→ `is_percent: false`).
///
/// Returns a [`LoadError`] naming `field_key` and the expected form when the
/// default is missing or malformed. This intentionally never falls back to
/// `0` — a malformed percent default is a manifest bug, not a `0%`.
pub fn parse_percent_default(
    field_key: &str,
    field_type: &str,
    default_value: Option<&toml::Value>,
    manifest_path: &Path,
) -> Result<ConfigValue, LoadError> {
    let malformed = || {
        let expected = if field_type == "float_or_percent" {
            "a \"<number>%\" string or a bare numeric literal"
        } else {
            "a \"<number>%\" string"
        };
        LoadError {
            path: manifest_path.to_path_buf(),
            field: Some(format!("config.schema.{field_key}.default")),
            kind: LoadErrorKind::Schema,
            message: format!(
                "config.schema.{field_key} has a malformed default for type \"{field_type}\": \
                 expected {expected} (e.g. \"25%\"), got {default_value:?}"
            ),
        }
    };

    if let Some(percent_str) = default_value.and_then(|v| v.as_str()) {
        let trimmed = percent_str.trim();
        if let Some(num_str) = trimmed.strip_suffix('%') {
            // "<number>%" form → percent (or float_or_percent with is_percent: true).
            let n = num_str.trim().parse::<f64>().ok().ok_or_else(malformed)?;
            return Ok(match field_type {
                "percent" => ConfigValue::Percent(n),
                _ => ConfigValue::FloatOrPercent {
                    value: n,
                    is_percent: true,
                },
            });
        } else if field_type == "float_or_percent" {
            // Bare numeric string literal ("0.0") → float_or_percent, is_percent: false.
            let n = trimmed.parse::<f64>().ok().ok_or_else(malformed)?;
            return Ok(ConfigValue::FloatOrPercent {
                value: n,
                is_percent: false,
            });
        } else {
            // "percent" strictly requires a "<number>%" string.
            return Err(malformed());
        }
    }

    if field_type == "float_or_percent" {
        if let Some(n) =
            default_value.and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64)))
        {
            return Ok(ConfigValue::FloatOrPercent {
                value: n,
                is_percent: false,
            });
        }
    }

    Err(malformed())
}

fn get_string(
    table: &toml::map::Map<String, toml::Value>,
    manifest_path: &Path,
    field: &str,
    key: &str,
) -> Result<String, LoadError> {
    get_string_opt(table, key).ok_or_else(|| LoadError {
        path: manifest_path.to_path_buf(),
        field: Some(field.to_string()),
        kind: LoadErrorKind::Schema,
        message: format!("config.schema.{key} is required",),
    })
}

fn get_string_opt(table: &toml::map::Map<String, toml::Value>, key: &str) -> Option<String> {
    table.get(key).and_then(|v| v.as_str().map(String::from))
}

/// Render a manifest `[config.schema.<key>]` `default` as the wire string.
///
/// `toml::Value::to_string()` is the *TOML document* serializer: on a string
/// value it emits the quoted literal (`"gcode"` becomes `"\"gcode\""` on the
/// wire), which every consumer then reads back as a value with literal quotes.
/// Scalars must be unwrapped to their bare text; array defaults render
/// comma-joined, matching how an Orca vector option deserializes a list.
fn toml_default_to_wire(value: &toml::Value) -> String {
    match value {
        toml::Value::String(s) => s.clone(),
        toml::Value::Array(items) => items
            .iter()
            .map(|item| match item {
                toml::Value::String(s) => s.clone(),
                other => other.to_string(),
            })
            .collect::<Vec<_>>()
            .join(","),
        other => other.to_string(),
    }
}

fn get_float_opt(table: &toml::map::Map<String, toml::Value>, key: &str) -> Option<f64> {
    table
        .get(key)
        .and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64)))
}

fn required_string(
    root: &Value,
    manifest_path: &Path,
    field: &'static str,
) -> Result<String, LoadError> {
    let value = get_value(root, field).ok_or_else(|| missing_field_error(manifest_path, field))?;
    value
        .as_str()
        .map(ToOwned::to_owned)
        .ok_or_else(|| type_error(manifest_path, field, "string"))
}

fn required_bool(
    root: &Value,
    manifest_path: &Path,
    field: &'static str,
) -> Result<bool, LoadError> {
    let value = get_value(root, field).ok_or_else(|| missing_field_error(manifest_path, field))?;
    value
        .as_bool()
        .ok_or_else(|| type_error(manifest_path, field, "bool"))
}

/// Read an optional boolean key by dotted path. Absent key → `Ok(None)`;
/// present with a non-boolean value → a `Schema` error naming the field.
fn optional_bool(
    root: &Value,
    manifest_path: &Path,
    field: &'static str,
) -> Result<Option<bool>, LoadError> {
    let Some(value) = get_value(root, field) else {
        return Ok(None);
    };
    value
        .as_bool()
        .map(Some)
        .ok_or_else(|| type_error(manifest_path, field, "bool"))
}

fn required_string_array(
    root: &Value,
    manifest_path: &Path,
    field: &'static str,
) -> Result<Vec<String>, LoadError> {
    let value = get_value(root, field).ok_or_else(|| missing_field_error(manifest_path, field))?;
    let items = value
        .as_array()
        .ok_or_else(|| type_error(manifest_path, field, "array of strings"))?;

    let mut values = Vec::with_capacity(items.len());
    for item in items {
        let Some(value) = item.as_str() else {
            return Err(type_error(manifest_path, field, "array of strings"));
        };
        values.push(value.to_owned());
    }

    Ok(values)
}

/// Read an optional string-array key. Absent key → empty list; present with a
/// non-array or non-string member → a `Schema` error naming the field.
fn optional_string_array(
    root: &Value,
    manifest_path: &Path,
    field: &'static str,
) -> Result<Vec<String>, LoadError> {
    if get_value(root, field).is_none() {
        return Ok(Vec::new());
    }
    required_string_array(root, manifest_path, field)
}

/// Parse and validate `module.priority`.
///
/// Core modules (`com.core.*`) must sort before community modules, so their
/// priority must be `< COMMUNITY_PRIORITY_FLOOR`; community modules must be
/// `>= COMMUNITY_PRIORITY_FLOOR`. Absent key defaults to `0` for core and the
/// floor for community.
fn parse_module_priority(
    root: &Value,
    manifest_path: &Path,
    module_id: &str,
) -> Result<u32, LoadError> {
    let is_core = module_id.starts_with("com.core.");
    let floor = slicer_schema::COMMUNITY_PRIORITY_FLOOR;
    let Some(value) = get_value(root, "module.priority") else {
        return Ok(if is_core { 0 } else { floor });
    };
    let Some(integer) = value.as_integer() else {
        return Err(type_error(
            manifest_path,
            "module.priority",
            "unsigned integer",
        ));
    };
    let Ok(priority) = u32::try_from(integer) else {
        return Err(type_error(
            manifest_path,
            "module.priority",
            "unsigned integer",
        ));
    };

    if is_core && priority >= floor {
        return Err(LoadError {
            path: manifest_path.to_path_buf(),
            field: Some(String::from("module.priority")),
            kind: LoadErrorKind::CorePriorityOutOfRange {
                module: module_id.to_owned(),
                given_priority: priority,
                floor,
            },
            message: format!(
                "core module '{module_id}' priority {priority} must be below the \
                 community floor of {floor}"
            ),
        });
    }
    if !is_core && priority < floor {
        return Err(LoadError {
            path: manifest_path.to_path_buf(),
            field: Some(String::from("module.priority")),
            kind: LoadErrorKind::CommunityPriorityOutOfRange {
                module: module_id.to_owned(),
                given_priority: priority,
                floor,
            },
            message: format!(
                "community module '{module_id}' priority {priority} is below the \
                 minimum floor of {floor}"
            ),
        });
    }

    Ok(priority)
}

fn required_semver(
    root: &Value,
    manifest_path: &Path,
    field: &'static str,
) -> Result<SemVer, LoadError> {
    let text = required_string(root, manifest_path, field)?;
    parse_semver(&text).ok_or_else(|| LoadError {
        path: manifest_path.to_path_buf(),
        field: Some(String::from(field)),
        kind: LoadErrorKind::Schema,
        message: format!(
            "manifest field '{field}' must be a semver string like '1.2.3'; got '{text}'"
        ),
    })
}

/// Parses a `"major.minor.patch"` string into a [`SemVer`]. Returns `None` on
/// any malformed input (wrong segment count, non-numeric segment).
pub fn parse_semver(text: &str) -> Option<SemVer> {
    let mut parts = text.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }

    Some(SemVer {
        major,
        minor,
        patch,
    })
}

fn get_value<'a>(root: &'a Value, field: &str) -> Option<&'a Value> {
    let mut current = root;
    for segment in field.split('.') {
        current = current.get(segment)?;
    }
    Some(current)
}

fn missing_field_error(manifest_path: &Path, field: &'static str) -> LoadError {
    LoadError {
        path: manifest_path.to_path_buf(),
        field: Some(String::from(field)),
        kind: LoadErrorKind::Schema,
        message: format!("manifest field '{field}' is required"),
    }
}

fn type_error(manifest_path: &Path, field: &'static str, expected: &str) -> LoadError {
    LoadError {
        path: manifest_path.to_path_buf(),
        field: Some(String::from(field)),
        kind: LoadErrorKind::Schema,
        message: format!("manifest field '{field}' must be {expected}"),
    }
}

fn known_stage_ids() -> &'static [&'static str] {
    crate::stage_order::known_stage_ids()
}

/// Preset scope of a module-manifest config field.
///
/// Always print. A module field describes how a slice is produced, which is a
/// print-preset concern; every one of the 171 manifest keys at this revision is
/// print-scoped, and the manifest has no way to say otherwise. Scope is emitted
/// anyway so a consumer reads one uniform field across the `schema` and `host`
/// halves rather than special-casing which array it came from.
///
/// If a module ever needs a filament- or printer-scoped key, that is a real
/// `scope` key on the field (§ Common per-field keys), not a `tags` entry —
/// `docs/03_wit_and_manifest.md` rules out namespaced tags, and scope is a
/// routing declaration rather than UI taxonomy.
fn module_field_scope() -> &'static str {
    slicer_ir::resolved_config::SCOPE_PRINT
}

/// Every host-declared config key, deduplicated by name.
///
/// Three declaration channels feed this: `ResolvedConfig`'s `cli`/`cli_opt`
/// DSL rows, `FeedrateConfig`'s speed table, and [`HOST_RUNTIME_KEYS`]. None
/// of them is a module manifest, so before wire version 1.1.0 none of them
/// appeared in `module config-schema` at all — leaving a consumer that treated
/// the reply as the whole key universe blind to 62 keys the slicer actually
/// reads. Since wire 1.2.0 (SchemaBridgeMap ticket 10) each entry also carries
/// optional display metadata (`display`/`group`/`unit`/`description`/`min`/
/// `max`/`values`/`advanced`), `null` where the declaring channel annotates
/// nothing; see [`HostKeyMeta`]. A key may also be declared by a module
/// manifest; that is not a conflict, and both entries are reported.
fn build_host_key_entries() -> Vec<HostSchemaEntry> {
    use slicer_ir::resolved_config::HostKeyMeta;

    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();

    let mut push = |key: &str,
                    field_type: &str,
                    scope: &str,
                    default: Option<String>,
                    meta: &HostKeyMeta,
                    denied_scopes: &[&str]| {
        if !seen.insert(key.to_string()) {
            return;
        }
        let wire_type = meta.wire_type.unwrap_or(field_type);
        let denied: Vec<String> = denied_scopes.iter().map(|s| (*s).to_owned()).collect();
        let (per_object, per_region, per_layer) =
            FieldMetadata::default().override_granularity(key, &denied, &[], &[]);
        out.push(HostSchemaEntry {
            key: key.to_owned(),
            field_type: wire_type.to_owned(),
            default,
            scope: scope.to_owned(),
            display: meta.display.map(str::to_owned),
            group: meta.group.map(str::to_owned),
            unit: meta.unit.map(str::to_owned),
            description: meta.description.map(str::to_owned),
            min: meta.min,
            max: meta.max,
            values: meta
                .values
                .iter()
                .map(|value| (*value).to_owned())
                .collect(),
            advanced: meta.advanced,
            internal: false,
            required: false,
            overridable_per_object: per_object,
            overridable_per_region: per_region,
            overridable_per_layer: per_layer,
            value_labels: None,
            ui_placement: None,
            visible_if: None,
        });
    };

    for hk in slicer_ir::resolved_config::ResolvedConfig::host_config_keys() {
        push(
            hk.key,
            hk.field_type,
            hk.scope,
            hk.default,
            &hk.meta,
            hk.denied_scopes,
        );
    }

    let speed_defaults = slicer_ir::FeedrateConfig::default();
    for (index, (key, field)) in slicer_ir::feedrate::SPEED_KEYS.iter().enumerate() {
        let mut probe = speed_defaults.clone();
        let speed_field = field(&mut probe);
        let meta = slicer_ir::feedrate::SPEED_META
            .get(index)
            .and_then(|m| m.as_ref())
            .unwrap_or(&HostKeyMeta::NONE);
        push(
            key,
            speed_field.wire_type(),
            slicer_ir::resolved_config::SCOPE_PRINT,
            Some(speed_field.default_string()),
            meta,
            &[],
        );
    }

    for row in slicer_ir::resolved_config::HOST_RUNTIME_KEYS {
        let host_key = HostConfigKey {
            key: row.key,
            field_type: row.field_type,
            scope: row.scope,
            default: row.default.map(|value| value.to_owned()),
            meta: row.meta,
            denied_scopes: row.denied_scopes,
            vector_scope: row.vector_scope,
        };
        push(
            host_key.key,
            host_key.field_type,
            host_key.scope,
            host_key.default,
            &host_key.meta,
            host_key.denied_scopes,
        );
    }

    out.sort_by(|a, b| a.key.cmp(&b.key));
    out
}

/// Build the documented config-schema JSON response from loaded modules.
///
/// Per `docs/01_system_architecture.md`, the config-schema query response
/// format is:
/// ```jsonc
/// {
///   "schema_version": "1.0.0",
///   "schema": [
///     {
///       "module": "com.community.tpms-infill",
///       "fields": [
///         {"key": "pattern", "type": "enum", "values": [...],
///          "default": "...", "display": "...", "group": "...",
///          "step": null, "description": null, "unit": null,
///          "advanced": false, "max_length": null,
///          "min_list_length": null, "max_list_length": null,
///          "tags": []}
///       ]
///     }
///   ]
/// }
/// ```
///
/// Every per-field key is always present: `Option<T>::None` → JSON `null`;
/// `bool` → JSON `true`/`false`; `Vec<T>` → JSON array (`[]` when empty).
/// The top-level `schema_version` is [`CONFIG_SCHEMA_WIRE_VERSION`].
///
/// Each field also carries `scope` (`"print"` / `"filament"` / `"printer"`),
/// the preset a GUI should persist the key into; see [`module_field_scope`].
///
/// Alongside `schema` the reply carries a top-level `host` array of
/// `{key, type, default, scope, display, group, unit, description, min, max,
/// values, advanced}` objects — the config keys pnp reads that no module
/// manifest declares. The display fields are additive from wire 1.2.0 and
/// `null` where the declaring channel annotates nothing. See
/// [`build_host_key_entries`]; wire version 1.1.0 added the array, 1.2.0 the
/// metadata.
///
/// Wildcard schema entries (`<prefix>:*`) are **excluded** from the wire:
/// they are runtime key-access declarations, not user-configurable fields
/// (see `is_wildcard_config_key`). A module whose schema consists solely of
/// wildcard entries is omitted entirely.
pub fn build_config_schema_json(modules: &[LoadedModule]) -> serde_json::Value {
    build_config_schema_json_with_capabilities(modules, ConfigSchemaCapabilities::default())
}

/// Build the typed canonical `config-schema` `1.6.0` document from loaded
/// modules and host-level build capabilities.
///
/// `schema[]` keeps the historical wildcard-filtered per-module field shape
/// (additive metadata only); `modules[]` carries the complete catalog,
/// including modules with zero user-facing fields.
pub fn build_config_schema_doc(
    modules: &[LoadedModule],
    capabilities: ConfigSchemaCapabilities,
) -> ConfigSchemaDoc {
    build_config_schema_doc_with_disabled_modules(modules, capabilities, &[])
}

/// Build the canonical catalog with request-level disabled module state.
///
/// Disabled modules are deliberately retained in `modules[]`; runtime
/// validation, not catalog construction, decides whether disabling them is a
/// fatal active-claim or dependency conflict.
pub fn build_config_schema_doc_with_disabled_modules(
    modules: &[LoadedModule],
    capabilities: ConfigSchemaCapabilities,
    disabled_modules: &[String],
) -> ConfigSchemaDoc {
    let schema_entries: Vec<ModuleSchemaEntry> = modules
        .iter()
        .filter(|m| {
            m.config_schema
                .entries
                .keys()
                .any(|key| !is_wildcard_config_key(key))
        })
        .map(|m| {
            let fields: Vec<FieldSchemaEntry> = m
                .config_schema
                .entries
                .iter()
                // Wildcard entries (`<prefix>:*`, docs/03 "Config-Key
                // Wildcard Syntax") declare runtime key-access patterns
                // (e.g. `object_height:<uuid>`), not user-facing settings.
                .filter(|(key, _)| !is_wildcard_config_key(key))
                .map(|(key, entry)| {
                    let metadata = m.field_metadata.get(key).cloned().unwrap_or_default();
                    let (per_object, per_region, per_layer) = metadata.override_granularity(
                        key,
                        &entry.denied_scopes,
                        &m.overridable_per_region,
                        &m.overridable_per_layer,
                    );
                    FieldSchemaEntry {
                        key: key.clone(),
                        field_type: entry.field_type.clone(),
                        default: entry.default.clone(),
                        min: entry.min,
                        max: entry.max,
                        step: entry.step,
                        display: entry.display.clone(),
                        description: entry.description.clone(),
                        group: entry.group.clone(),
                        unit: entry.unit.clone(),
                        advanced: entry.advanced,
                        values: entry.values.clone(),
                        max_length: entry.max_length,
                        min_list_length: entry.min_list_length,
                        max_list_length: entry.max_list_length,
                        tags: entry.tags.clone(),
                        scope: metadata
                            .scope
                            .clone()
                            .unwrap_or_else(|| module_field_scope().to_owned()),
                        internal: metadata.internal,
                        required: metadata.required,
                        ratio_over: metadata.ratio_over.clone(),
                        overridable_per_object: per_object,
                        overridable_per_region: per_region,
                        overridable_per_layer: per_layer,
                        value_labels: metadata.value_labels.clone(),
                        ui_placement: metadata.ui_placement.clone(),
                        visible_if: metadata.visible_if.clone(),
                    }
                })
                .collect();
            ModuleSchemaEntry {
                module: m.id.clone(),
                fields,
            }
        })
        .collect();

    let catalog_entries: Vec<ModuleCatalogEntry> = modules
        .iter()
        .map(|m| ModuleCatalogEntry {
            id: m.id.clone(),
            version: format!(
                "{}.{}.{}",
                m.version.major, m.version.minor, m.version.patch
            ),
            stage: m.stage.clone(),
            provenance: match m.provenance {
                ModuleProvenance::Integrated => "integrated",
                ModuleProvenance::External => "external",
            }
            .to_owned(),
            claims: m.claims.clone(),
            requires_claims: m.requires_claims.clone(),
            pages: m
                .pages
                .iter()
                .map(|page| CatalogPage {
                    name: page.name.clone(),
                    title: page.title.clone(),
                    entry: page.entry.clone(),
                })
                .collect(),
            region_splits: m
                .region_splits
                .iter()
                .map(|split| CatalogRegionSplit {
                    semantic: split.semantic.clone(),
                    priority: split.priority,
                    value_type: match split.value_type {
                        RegionSplitValueType::Flag => "flag",
                        RegionSplitValueType::ToolIndex => "tool_index",
                        RegionSplitValueType::CustomString => "custom_string",
                    }
                    .to_owned(),
                })
                .collect(),
            paint_only: m.paint_only,
            enabled: m.enabled_by_default && !disabled_modules.iter().any(|id| id == &m.id),
            toggleable: m.toggleable,
            enabled_by_default: m.enabled_by_default,
            display_name: m.display_name.clone(),
            description: m.description.clone(),
            author: m.author.clone(),
            license: m.license.clone(),
        })
        .collect();

    ConfigSchemaDoc::new(
        capabilities,
        schema_entries,
        build_host_key_entries(),
        catalog_entries,
    )
    .with_claims(build_claim_catalog(modules))
}

/// Derive the frontend claim picker table from manifest declarations.
fn build_claim_catalog(modules: &[LoadedModule]) -> Vec<ClaimCatalogEntry> {
    let mut candidates_by_claim: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for module in modules {
        for claim in module.claims() {
            let candidates = candidates_by_claim.entry(claim.clone()).or_default();
            if !candidates.iter().any(|id| id == module.id()) {
                candidates.push(module.id().to_owned());
            }
        }
    }

    candidates_by_claim
        .into_iter()
        .map(|(claim_id, mut candidates)| {
            candidates.sort();
            let default_holder = default_claim_holder(&claim_id, &candidates);
            let region_overridable = crate::validation::FILL_CLAIM_IDS.contains(&claim_id.as_str())
                || crate::validation::SUPPORT_FILL_CLAIM_IDS.contains(&claim_id.as_str())
                || claim_id.starts_with("support-family:")
                || (claim_id.starts_with("claim:")
                    && claim_id != "claim:authored-coloring"
                    && candidates.len() > 1);
            let selectable = candidates.len() > 1 && claim_id != "claim:authored-coloring";
            ClaimCatalogEntry {
                display_name: claim_display_name(&claim_id),
                claim_id,
                candidates,
                default_holder,
                region_overridable,
                selectable,
            }
        })
        .collect()
}

/// Resolve the legacy default for a claim, falling back to the deterministic
/// lexical candidate used by the scheduler's ordinary dedup path.
fn default_claim_holder(claim_id: &str, candidates: &[String]) -> String {
    let defaults = slicer_ir::ResolvedConfig::default();
    let preferred = match claim_id {
        "claim:top-fill" => Some(defaults.top_fill_holder.as_str()),
        "claim:bottom-fill" => Some(defaults.bottom_fill_holder.as_str()),
        "claim:bridge-fill" => Some(defaults.bridge_fill_holder.as_str()),
        "claim:sparse-fill" => Some(defaults.sparse_fill_holder.as_str()),
        "claim:internal-solid-fill" => Some(defaults.internal_solid_fill_holder()),
        "claim:support-base-fill" => Some(defaults.support_base_fill_holder()),
        "perimeter-generator" => Some("com.core.classic-perimeters"),
        "support-generator" => Some("com.core.traditional-support"),
        "support-planner" => Some("com.core.traditional-support-planner"),
        _ => None,
    };
    preferred
        .and_then(|holder| {
            candidates
                .iter()
                .find(|id| crate::validation::module_id_matches_holder(id, holder))
        })
        .or_else(|| candidates.first())
        .cloned()
        .unwrap_or_default()
}

/// Render a stable claim ID as a lightweight human-readable label.
fn claim_display_name(claim_id: &str) -> String {
    let role = claim_id.strip_prefix("claim:").unwrap_or(claim_id);
    let mut words = role
        .replace(['-', '_'], " ")
        .split_whitespace()
        .map(str::to_owned)
        .collect::<Vec<_>>()
        .join(" ");
    if let Some(first) = words.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    words
}

/// Build the documented config-schema JSON response from loaded modules and
/// host-level build capabilities (wire 1.6.0).
pub fn build_config_schema_json_with_capabilities(
    modules: &[LoadedModule],
    capabilities: ConfigSchemaCapabilities,
) -> serde_json::Value {
    serde_json::to_value(build_config_schema_doc(modules, capabilities))
        .expect("canonical config-schema document must serialize")
}

/// Returns `true` for config-schema keys in the `<prefix>:*` wildcard form
/// (docs/03_wit_and_manifest.md, "Config-Key Wildcard Syntax", Packet 76).
///
/// Wildcard keys declare runtime access patterns for dynamically-named keys
/// (`object_height:<uuid>`, `paint_config:<semantic>:<key>`); they have no
/// display/group/default and must not appear in the GUI-facing
/// `module config-schema` reply. Matching mirrors the declaration syntax
/// accepted by `execution_plan.rs::source_key_matches_declared`.
fn is_wildcard_config_key(key: &str) -> bool {
    key.ends_with(":*")
}

#[cfg(test)]
mod tests {
    use super::{
        build_config_schema_json, build_config_schema_json_with_capabilities,
        effective_parallel_safety, parse_semver, ConfigFieldEntry, ConfigSchema,
        ConfigSchemaCapabilities, DiagnosticLevel, LoadErrorKind, LoadedModuleBuilder,
        CONFIG_SCHEMA_WIRE_VERSION,
    };
    use slicer_ir::{SemVer, VectorScope};
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};

    /// Identity block shared by every `manifest::tests` fixture: version 1.0.0
    /// at the layer tier. Each call site supplies only the fields that make it
    /// distinct.
    fn builder(id: &str, stage: &str, wasm: &str) -> LoadedModuleBuilder {
        LoadedModuleBuilder::new(
            id,
            SemVer {
                major: 1,
                minor: 0,
                patch: 0,
            },
            stage,
            PathBuf::from(wasm),
        )
    }

    #[test]
    fn parse_semver_accepts_three_part_versions() {
        let version = parse_semver("1.2.3").expect("valid semver should parse");
        assert_eq!(version.major, 1);
        assert_eq!(version.minor, 2);
        assert_eq!(version.patch, 3);
    }

    #[test]
    fn finalization_parallel_hint_is_normalized_and_warned() {
        let mut diagnostics = Vec::new();
        let effective = effective_parallel_safety(
            Path::new("fixture.toml"),
            "PostPass::LayerFinalization",
            true,
            &mut diagnostics,
        );

        assert!(!effective);
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].level, DiagnosticLevel::Warning);
    }

    #[test]
    fn loaded_module_builder_round_trips_minimal_fields() {
        let module = builder("com.test.module", "Layer::Perimeters", "fixtures/test.wasm").build();

        assert_eq!(module.id, "com.test.module");
        assert_eq!(module.version.major, 1);
        assert_eq!(module.stage, "Layer::Perimeters");
        assert_eq!(module.wasm_path, PathBuf::from("fixtures/test.wasm"));
        assert!(module.ir_reads.is_empty());
        assert!(module.ir_writes.is_empty());
        assert!(module.claims.is_empty());
        assert!(module.requires_modules.is_empty());
        assert_eq!(module.config_schema, ConfigSchema::default());
        assert!(!module.layer_parallel_safe);
        assert!(!module.placeholder_wasm);
    }

    #[test]
    fn loaded_module_builder_carries_optional_fields() {
        let module = builder("com.test.full", "Layer::Perimeters", "fixtures/full.wasm")
            .ir_reads(vec!["SliceIR".to_string()])
            .ir_writes(vec!["PerimeterIR".to_string()])
            .claims(vec!["perimeter-generator".to_string()])
            .requires_modules(vec!["com.test.helper".to_string()])
            .layer_parallel_safe(true)
            .placeholder_wasm(true)
            .build();

        assert_eq!(module.ir_reads, vec!["SliceIR".to_string()]);
        assert_eq!(module.ir_writes, vec!["PerimeterIR".to_string()]);
        assert_eq!(module.claims, vec!["perimeter-generator".to_string()]);
        assert_eq!(module.requires_modules, vec!["com.test.helper".to_string()]);
        assert!(module.layer_parallel_safe);
        assert!(module.placeholder_wasm);
    }

    #[test]
    fn config_schema_parser_reads_registry_fields_and_preserves_shorthand_defaults() {
        let full: toml::Value = toml::from_str(
            r#"
type = "float_or_percent"
default = "25%"
selector = true
base_key = "nozzle_diameter"
denied_scopes = ["object", "layer_range"]
"#,
        )
        .expect("valid config schema table");
        let entry =
            super::parse_config_field_entry("bridge_line_width", &full, Path::new("module.toml"))
                .expect("registry fields should parse");

        assert!(entry.selector);
        assert_eq!(entry.base_key.as_deref(), Some("nozzle_diameter"));
        assert_eq!(
            entry.denied_scopes,
            vec!["object".to_string(), "layer_range".to_string()]
        );

        let shorthand = toml::Value::String("int".to_string());
        let entry =
            super::parse_config_field_entry("wall_count", &shorthand, Path::new("module.toml"))
                .expect("shorthand config schema entry should parse");
        assert!(!entry.selector);
        assert_eq!(entry.base_key, None);
        assert!(entry.denied_scopes.is_empty());
    }

    #[test]
    fn config_schema_parser_rejects_malformed_registry_field_types() {
        for (field, source) in [
            ("selector", "type = \"string\"\nselector = \"true\"\n"),
            ("base_key", "type = \"float\"\nbase_key = false\n"),
            (
                "denied_scopes",
                "type = \"string\"\ndenied_scopes = [\"object\", 1]\n",
            ),
        ] {
            let value: toml::Value = toml::from_str(source).expect("valid TOML table");
            let error =
                super::parse_config_field_entry("test_key", &value, Path::new("module.toml"))
                    .expect_err("malformed registry field should be rejected");
            assert_eq!(error.kind, LoadErrorKind::Schema);
            let expected_field = format!("config.schema.test_key.{field}");
            assert_eq!(error.field.as_deref(), Some(expected_field.as_str()));
        }
    }

    fn synthetic_module(id: &str, schema: ConfigSchema) -> super::LoadedModule {
        builder(id, "Layer::Infill", "fixtures/synth.wasm")
            .config_schema(schema)
            .build()
    }

    /// SchemaBridgeMap ticket 11 (fork side): a TOML string default reached the
    /// wire as the quoted TOML literal (`"gcode"` became `"\"gcode\""`), because
    /// the extraction used `toml::Value::to_string()` — the document
    /// serializer, not a value renderer. The GUI deserializes the wire default
    /// verbatim, so every enum/string/percent control on its generated page
    /// opened at the zero value with a "does not parse" warning instead of the
    /// module's declared default. Scalars must arrive bare; list defaults as a
    /// comma-joined vector string.
    #[test]
    fn module_defaults_reach_the_wire_unquoted() {
        assert_eq!(
            super::toml_default_to_wire(&toml::Value::String("gcode".into())),
            "gcode",
            "a string default must not carry TOML quotes"
        );
        assert_eq!(
            super::toml_default_to_wire(&toml::Value::from(0.35)),
            "0.35"
        );
        assert_eq!(
            super::toml_default_to_wire(&toml::Value::Boolean(true)),
            "true"
        );

        // A list default renders the way an Orca vector option deserializes.
        assert_eq!(
            super::toml_default_to_wire(&toml::Value::Array(vec![
                toml::Value::Float(0.0),
                toml::Value::Float(1.24),
            ])),
            "0.0,1.24",
            "list defaults render comma-joined, not TOML-bracketed"
        );

        // End to end through the reply builder: an enum field's default is the
        // bare identifier a dropdown can select.
        let mut entries = std::collections::BTreeMap::new();
        entries.insert(
            "retract_mode".to_string(),
            ConfigFieldEntry {
                field_type: "enum".to_string(),
                default: Some("gcode".to_string()),
                values: Some(vec!["gcode".to_string(), "firmware".to_string()]),
                ..Default::default()
            },
        );
        let module = synthetic_module("com.test.quotes", ConfigSchema { entries });
        let json = build_config_schema_json(&[module]);
        assert_eq!(json["schema"][0]["fields"][0]["default"], "gcode");
    }

    #[test]
    fn config_schema_host_array_reports_every_host_declaration_channel() {
        let json = build_config_schema_json(&[]);
        let host = json["host"]
            .as_array()
            .expect("wire 1.1.0+ must always carry a top-level 'host' array");

        // One representative per declaration channel: a ResolvedConfig `cli`
        // row, a `cli_opt` row, a FeedrateConfig speed, and a [host_runtime]
        // key. Before wire 1.1.0 none of these appeared in the reply.
        for key in [
            "top_shell_layers",
            "arachne_min_feature_size",
            "bottom_surface_speed",
            "use_relative_e_distances",
        ] {
            assert!(
                host.iter().any(|e| e["key"] == key),
                "host array must report '{key}'"
            );
        }

        let by_key = |key: &str| {
            host.iter()
                .find(|e| e["key"] == key)
                .unwrap_or_else(|| panic!("missing host key '{key}'"))
                .clone()
        };

        // Types come from the declared Rust type, defaults from the live
        // Default impl — neither is restated on the wire.
        assert_eq!(by_key("top_shell_layers")["type"], "int");
        assert_eq!(by_key("top_shell_layers")["default"], "3");
        assert_eq!(by_key("bottom_surface_speed")["type"], "float");
        assert_eq!(by_key("use_relative_e_distances")["type"], "bool");

        // An unset `cli_opt` has no default, which is not the same as zero.
        assert_eq!(
            by_key("arachne_min_feature_size")["default"],
            serde_json::Value::Null
        );

        // Wire 1.2.0 (SchemaBridgeMap ticket 10): optional display metadata.
        // An annotated key carries label, group and range; an un-annotated
        // one reports nulls and the GUI falls back to the key name.
        let thin = by_key("thin_wall_speed");
        assert_eq!(thin["display"], "Thin Wall Speed");
        assert_eq!(thin["group"], "Speed");
        assert_eq!(thin["unit"], "mm/s");
        assert_eq!(thin["min"], 0.0);
        let travel = by_key("travel_speed");
        assert!(
            travel["display"].is_null(),
            "an identity-routed speed stays un-annotated"
        );
        assert!(travel["group"].is_null());

        // Scope routes the key to a preset list on the GUI side; getting it
        // wrong round-trips the key into the wrong preset file.
        assert_eq!(by_key("machine_max_jerk_x")["scope"], "printer");
        assert_eq!(by_key("filament_diameter")["scope"], "filament");
        assert_eq!(by_key("top_shell_layers")["scope"], "print");

        // Keys are unique and sorted, so a consumer can bisect and cannot
        // register the same key twice.
        let keys: Vec<&str> = host.iter().map(|e| e["key"].as_str().unwrap()).collect();
        let mut sorted = keys.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(keys, sorted, "host array must be sorted and deduplicated");
    }

    #[test]
    fn module_schema_fields_carry_a_preset_scope() {
        // A consumer registers keys from both halves of the reply; emitting
        // `scope` on module fields too means one read path, not two.
        let mut entries = BTreeMap::new();
        entries.insert(
            "spacing".to_string(),
            // exhaustive: asserts every ConfigFieldEntry field reaches the schema JSON.
            ConfigFieldEntry {
                field_type: "float".to_string(),
                default: Some("0.4".to_string()),
                tags: vec!["walls".to_string()],
                ..Default::default()
            },
        );

        let module = builder(
            "com.test.scoped",
            "Layer::Perimeters",
            "fixtures/scoped.wasm",
        )
        .config_schema(ConfigSchema { entries })
        .build();

        let json = build_config_schema_json(&[module]);
        assert_eq!(json["schema"][0]["fields"][0]["scope"], "print");
    }

    #[test]
    fn build_config_schema_json_emits_top_level_schema_version() {
        let json = build_config_schema_json(&[]);
        assert_eq!(
            json["schema_version"].as_str(),
            Some(CONFIG_SCHEMA_WIRE_VERSION),
            "top-level schema_version must equal CONFIG_SCHEMA_WIRE_VERSION"
        );
        assert_eq!(CONFIG_SCHEMA_WIRE_VERSION, "1.6.0");
        assert_eq!(json["capabilities"]["scad"].as_bool(), Some(false));
        assert!(
            json["schema"].is_array(),
            "top-level 'schema' must always be an array"
        );

        let with_scad = build_config_schema_json_with_capabilities(
            &[],
            ConfigSchemaCapabilities { scad: true },
        );
        assert_eq!(with_scad["capabilities"]["scad"].as_bool(), Some(true));
    }

    #[test]
    fn build_config_schema_json_emits_all_per_field_keys() {
        let mut entries = BTreeMap::new();
        entries.insert(
            "density".to_string(),
            // exhaustive: schema JSON test covers every wire field explicitly.
            ConfigFieldEntry {
                field_type: "float".to_string(),
                default: Some("0.15".to_string()),
                parsed_default: None,
                min: Some(0.0),
                max: Some(1.0),
                step: Some(0.05),
                display: Some("Density".to_string()),
                description: Some("Fraction of solid coverage".to_string()),
                group: Some("Pattern".to_string()),
                unit: Some("ratio".to_string()),
                advanced: true,
                values: None,
                max_length: None,
                min_list_length: None,
                max_list_length: None,
                tags: vec!["infill".to_string(), "advanced".to_string()],
                selector: false,
                base_key: None,
                denied_scopes: Vec::new(),
                omit_from_config_block: false,
                vector_scope: VectorScope::None,
            },
        );
        let module = synthetic_module("com.test.allkeys", ConfigSchema { entries });
        let json = build_config_schema_json(&[module]);

        let field = &json["schema"][0]["fields"][0];
        for key in [
            "key",
            "type",
            "default",
            "min",
            "max",
            "step",
            "display",
            "description",
            "group",
            "unit",
            "advanced",
            "values",
            "max_length",
            "min_list_length",
            "max_list_length",
            "tags",
        ] {
            assert!(
                field.get(key).is_some(),
                "per-field JSON must always include '{key}'"
            );
        }

        assert_eq!(field["key"], "density");
        assert_eq!(field["type"], "float");
        assert_eq!(field["unit"], "ratio");
        assert_eq!(field["advanced"], true);
        assert_eq!(field["step"], 0.05);
        assert_eq!(field["description"], "Fraction of solid coverage");
        assert!(field["values"].is_null());
        assert!(field["max_length"].is_null());
        assert_eq!(field["tags"], serde_json::json!(["infill", "advanced"]));
    }

    #[test]
    fn build_config_schema_json_emits_empty_tags_array_when_absent() {
        let mut entries = BTreeMap::new();
        entries.insert(
            "wall_loops".to_string(),
            ConfigFieldEntry {
                field_type: "int".to_string(),
                default: Some("3".to_string()),
                ..Default::default()
            },
        );
        let module = synthetic_module("com.test.notags", ConfigSchema { entries });
        let json = build_config_schema_json(&[module]);

        let field = &json["schema"][0]["fields"][0];
        assert!(field["tags"].is_array(), "tags must always be an array");
        assert_eq!(
            field["tags"].as_array().unwrap().len(),
            0,
            "absent tags must serialize as [], never null"
        );
        assert!(
            !field["tags"].is_null(),
            "tags must never be null even when empty"
        );

        assert!(field["unit"].is_null());
        assert!(field["description"].is_null());
        assert_eq!(field["advanced"], false);
    }

    /// Regression: wildcard schema entries (`<prefix>:*`, docs/03
    /// "Config-Key Wildcard Syntax") are runtime key-access declarations,
    /// not user-facing settings — they carry no display/group/default. The
    /// GUI adapter requires `display` and `group` to be strings on every
    /// wire field, so `layer-planner-default`'s `"layer_height:*"` /
    /// `"object_height:*"` shorthand entries made the entire live
    /// config-schema reply unparseable ("invalid type: null, expected a
    /// string"). Wildcard entries must be excluded from the wire.
    #[test]
    fn build_config_schema_json_excludes_wildcard_entries() {
        let mut entries = BTreeMap::new();
        entries.insert(
            "layer_height".to_string(),
            ConfigFieldEntry {
                field_type: "float".to_string(),
                default: Some("0.2".to_string()),
                display: Some("Layer Height".to_string()),
                group: Some("Layer Planning".to_string()),
                ..Default::default()
            },
        );
        // Wildcard shorthand as declared in layer-planner-default.toml:
        // `"layer_height:*" = "float"` — no display/group/default.
        entries.insert(
            "layer_height:*".to_string(),
            ConfigFieldEntry {
                field_type: "float".to_string(),
                ..Default::default()
            },
        );
        let module = synthetic_module("com.test.wildcard", ConfigSchema { entries });
        let json = build_config_schema_json(&[module]);

        let fields = json["schema"][0]["fields"].as_array().unwrap();
        assert_eq!(
            fields.len(),
            1,
            "wildcard entry must be excluded from the wire; got: {fields:?}"
        );
        assert_eq!(fields[0]["key"], "layer_height");
        assert!(
            fields[0]["display"].is_string() && fields[0]["group"].is_string(),
            "every emitted field must satisfy the wire contract's \
             string-typed display/group"
        );
    }

    /// A module whose `[config.schema]` consists solely of wildcard entries
    /// contributes no user-facing fields and must be omitted from the wire
    /// entirely (no `{"module": ..., "fields": []}` stub).
    #[test]
    fn build_config_schema_json_omits_wildcard_only_modules() {
        let mut entries = BTreeMap::new();
        entries.insert(
            "object_height:*".to_string(),
            ConfigFieldEntry {
                field_type: "float".to_string(),
                ..Default::default()
            },
        );
        let module = synthetic_module("com.test.wildcard-only", ConfigSchema { entries });
        let json = build_config_schema_json(&[module]);

        assert_eq!(
            json["schema"].as_array().unwrap().len(),
            0,
            "a wildcard-only module must not appear in the wire schema"
        );
    }

    fn metadata_manifest(schema_extra: &str) -> String {
        format!(
            r#"
[module]
id = "com.test.metadata"
version = "1.2.3"
display-name = "Metadata Module"
description = "metadata fixture"
author = "fixture-author"
license = "MIT"
[stage]
id = "Layer::Infill"
[ir-access]
reads = []
writes = []
[claims]
holds = []
requires = []
[compatibility]
incompatible-with = []
requires = []
min-host-version = "0.1.0"
min-ir-schema = "1.0.0"
max-ir-schema = "5.0.0"
[config.schema.width]
type = "float"
default = 0.5
{schema_extra}
[config.overridable-per-region]
keys = ["width"]
[config.overridable-per-layer]
keys = ["width"]
[hints]
layer-parallel-safe = true
"#
        )
    }

    #[test]
    fn manifest_parses_ratio_over_required_and_rich_field_metadata() {
        let text = metadata_manifest(
            r#"
internal = true
required = true
scope = "filament"
ratio_over = "nozzle_diameter"
value_labels = { auto = "Automatic", manual = "Manual" }
ui_placement = { tab = "Infill", section = "Pattern", group = "Width", order = 7 }
visible_if = { all = [ { key = "wall_sequence", eq = "InnerOuter" }, { any = [ { key = "enable_support", truthy = true }, { key = "mode", in = ["a", "b"] } ] } ] }
"#,
        );
        let ingested = super::ingest_manifest_text(
            &text,
            Path::new("fixture.toml"),
            Path::new("fixture.wasm"),
            false,
            super::ModuleProvenance::External,
        )
        .expect("metadata manifest must parse");
        let module = ingested.module;
        assert_eq!(module.display_name(), Some("Metadata Module"));
        assert_eq!(module.description(), Some("metadata fixture"));
        assert_eq!(module.author(), Some("fixture-author"));
        assert_eq!(module.license(), Some("MIT"));
        assert_eq!(module.overridable_per_region(), ["width".to_string()]);
        assert_eq!(module.overridable_per_layer(), ["width".to_string()]);
        let metadata = &module.field_metadata()["width"];
        assert_eq!(
            metadata.ratio_over.as_deref(),
            Some("nozzle_diameter"),
            "ratio_over must be parsed into FieldMetadata::ratio_over"
        );
        assert!(metadata.internal);
        assert!(metadata.required);
        assert_eq!(metadata.scope.as_deref(), Some("filament"));
        assert_eq!(metadata.value_labels.as_ref().unwrap()["auto"], "Automatic");
        let placement = metadata.ui_placement.as_ref().expect("ui_placement");
        assert_eq!(placement.tab, "Infill");
        assert_eq!(placement.section.as_deref(), Some("Pattern"));
        assert_eq!(placement.group.as_deref(), Some("Width"));
        assert_eq!(placement.order, 7);
        let visible = metadata.visible_if.as_ref().expect("visible_if");
        let lookup = |key: &str| match key {
            "wall_sequence" => Some(serde_json::json!("InnerOuter")),
            "enable_support" => Some(serde_json::json!(true)),
            _ => None,
        };
        assert!(visible.evaluate(&lookup));
        let hidden = |key: &str| match key {
            "wall_sequence" => Some(serde_json::json!("OuterInner")),
            "enable_support" => Some(serde_json::json!(false)),
            _ => None,
        };
        assert!(!visible.evaluate(&hidden));

        let json = build_config_schema_json(&[module]);
        assert_eq!(json["schema_version"], "1.6.0");
        let catalog = &json["modules"][0];
        assert_eq!(catalog["id"], "com.test.metadata");
        assert_eq!(catalog["version"], "1.2.3");
        assert_eq!(catalog["display_name"], "Metadata Module");
        assert_eq!(catalog["author"], "fixture-author");
        assert_eq!(catalog["license"], "MIT");
        let field = &json["schema"][0]["fields"][0];
        assert_eq!(field["internal"], true);
        assert_eq!(field["required"], true);
        assert_eq!(field["scope"], "filament");
        assert_eq!(field["overridable_per_object"], true);
        assert_eq!(field["overridable_per_region"], true);
        assert_eq!(field["overridable_per_layer"], true);
        assert_eq!(field["value_labels"]["auto"], "Automatic");
        assert_eq!(field["ui_placement"]["tab"], "Infill");
        assert_eq!(field["ui_placement"]["order"], 7);
        assert_eq!(
            field["visible_if"]["all"][0],
            serde_json::json!({ "key": "wall_sequence", "eq": "InnerOuter" })
        );
    }

    #[test]
    fn manifest_rejects_malformed_ratio_over_required_and_metadata() {
        let cases: [(&str, &str); 7] = [
            ("ratio_over", "ratio_over = \"\"\n"),
            (
                "ratio_over",
                "ratio_over = \"inner_wall_line_width\"\nbase_key = \"nozzle_diameter\"\n",
            ),
            ("required", "required = \"yes\"\n"),
            ("internal", "internal = 1\n"),
            ("scope", "scope = \"global\"\n"),
            ("ui_placement", "ui_placement = { section = \"Pattern\" }\n"),
            ("value_labels", "value_labels = [\"auto\"]\n"),
        ];
        for (expected_field, extra) in cases {
            let text = metadata_manifest(extra);
            let error = super::ingest_manifest_text(
                &text,
                Path::new("fixture.toml"),
                Path::new("fixture.wasm"),
                false,
                super::ModuleProvenance::External,
            )
            .expect_err("malformed metadata must be rejected");
            assert_eq!(
                error.kind,
                super::LoadErrorKind::Schema,
                "case {expected_field}: wrong error kind: {}",
                error.message
            );
            let field = error.field.unwrap_or_default();
            assert!(
                field.contains(expected_field),
                "case {expected_field}: error field '{field}' must name the malformed key"
            );
        }
    }

    #[test]
    fn real_core_manifests_parse_ratio_over_required_and_internal_flag() {
        let classic = super::ingest_manifest_text(
            include_str!(
                "../../../modules/core-modules/classic-perimeters/classic-perimeters.toml"
            ),
            Path::new("classic-perimeters.toml"),
            Path::new("classic-perimeters.wasm"),
            false,
            super::ModuleProvenance::Integrated,
        )
        .expect("classic-perimeters manifest must parse");
        let overlap_meta = &classic.module.field_metadata()["infill_wall_overlap"];
        assert_eq!(
            overlap_meta.ratio_over.as_deref(),
            Some("inner_wall_line_width"),
            "classic-perimeters ratio_over must parse into FieldMetadata::ratio_over"
        );
        assert!(
            classic.module.field_metadata()["slice_has_paint"].internal,
            "slice_has_paint must be marked internal = true"
        );
        let classic_json = build_config_schema_json(&[classic.module]);
        let slice_has_paint = classic_json["schema"][0]["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|field| field["key"] == "slice_has_paint")
            .expect("slice_has_paint field must exist");
        assert_eq!(slice_has_paint["internal"], true);

        let wipe = super::ingest_manifest_text(
            include_str!("../../../modules/core-modules/wipe-tower/wipe-tower.toml"),
            Path::new("wipe-tower.toml"),
            Path::new("wipe-tower.wasm"),
            false,
            super::ModuleProvenance::Integrated,
        )
        .expect("wipe-tower manifest must parse");
        let printable_area = &wipe.module.field_metadata()["printable_area"];
        assert!(
            printable_area.required,
            "wipe-tower printable_area required = true must parse"
        );
    }

    #[test]
    fn config_schema_1_5_0_emits_full_catalog_and_enriched_host_entries() {
        let mut entries = BTreeMap::new();
        entries.insert(
            "spacing".to_string(),
            ConfigFieldEntry {
                field_type: "float".to_string(),
                default: Some("0.4".to_string()),
                ..Default::default()
            },
        );
        let mut metadata = BTreeMap::new();
        metadata.insert(
            "spacing".to_string(),
            super::FieldMetadata {
                internal: true,
                required: true,
                ..Default::default()
            },
        );
        let module = builder("com.test.catalog", "Layer::Infill", "fixtures/cat.wasm")
            .provenance(super::ModuleProvenance::Integrated)
            .display_name(Some("Catalog Module".to_string()))
            .description(Some("catalog fixture".to_string()))
            .author(Some("author".to_string()))
            .license(Some("MIT".to_string()))
            .claims(vec!["claim:sparse-fill".to_string()])
            .requires_claims(vec!["claim:top-fill".to_string()])
            .pages(vec![super::PluginPageDeclaration {
                name: "status".to_string(),
                title: "Status".to_string(),
                entry: "pages/status.html".to_string(),
            }])
            .region_splits(vec![super::RegionSplitDeclaration {
                semantic: "material".to_string(),
                priority: 1000,
                value_type: super::RegionSplitValueType::Flag,
            }])
            .paint_only(true)
            .config_schema(ConfigSchema { entries })
            .field_metadata(metadata)
            .build();
        let json = build_config_schema_json(&[module]);
        assert_eq!(json["schema_version"], "1.6.0");
        let catalog = &json["modules"][0];
        assert_eq!(catalog["id"], "com.test.catalog");
        assert_eq!(catalog["version"], "1.0.0");
        assert_eq!(catalog["stage"], "Layer::Infill");
        assert_eq!(catalog["provenance"], "integrated");
        assert_eq!(catalog["claims"], serde_json::json!(["claim:sparse-fill"]));
        assert_eq!(
            catalog["requires_claims"],
            serde_json::json!(["claim:top-fill"])
        );
        assert_eq!(catalog["pages"][0]["name"], "status");
        assert_eq!(catalog["region_splits"][0]["semantic"], "material");
        assert_eq!(catalog["region_splits"][0]["value_type"], "flag");
        assert_eq!(catalog["paint_only"], true);
        assert_eq!(catalog["display_name"], "Catalog Module");
        assert_eq!(catalog["description"], "catalog fixture");
        assert_eq!(catalog["author"], "author");
        assert_eq!(catalog["license"], "MIT");

        let host = json["host"].as_array().expect("host array");
        for entry in host {
            for key in [
                "internal",
                "required",
                "overridable_per_object",
                "overridable_per_region",
                "overridable_per_layer",
                "value_labels",
                "ui_placement",
                "visible_if",
            ] {
                assert!(
                    entry.get(key).is_some(),
                    "host entry {} must carry '{key}'",
                    entry["key"]
                );
            }
        }
        let support_type: Vec<_> = host
            .iter()
            .filter(|entry| entry["key"] == "support_type")
            .collect();
        assert_eq!(
            support_type.len(),
            1,
            "support_type must be declared once on the host wire"
        );
        assert_eq!(support_type[0]["type"], "string");
        assert_eq!(
            support_type[0]["default"], "normal(auto)",
            "support_type default must be derived from the typed field"
        );
        assert!(
            slicer_ir::resolved_config::HOST_RUNTIME_KEYS
                .iter()
                .all(|row| row.key != "support_type"),
            "HOST_RUNTIME_KEYS must not shadow the typed support_type field"
        );
    }
}
