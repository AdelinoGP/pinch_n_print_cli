// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/PrintRegion.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Pure region-mapping kernel — IR-only, no scheduler or runtime deps.
//!
//! Compiles a [`RegionMapIR`] from a committed [`LayerPlanIR`] and a
//! [`RegionMappingPlanProjection`] that supplies the precomputed
//! `(StageId, Vec<ModuleInvocation>)` pairs the slicer-runtime wrapper has
//! already extracted from the scheduler's plan.
//!
//! Scope: produce one `RegionPlan` per `(layer, region)` pair, snapshotting
//! the region's `ResolvedConfig` and listing the topo-sorted module
//! invocations. See docs/04_host_scheduler.md §"RegionMapIR Compilation"
//! and IR 5 in docs/02_ir_schemas.md.

use slicer_config::resolution::{
    resolve_scope_stack, resolved_target_key, ResolutionError, ResolutionTarget, ToolTopology,
};
use slicer_config::{ConfigSchemaRegistry, ExpansionContext, ScopedConfig};
use slicer_ir::slice_ir::AggregatedRegionSplitEntry;
use slicer_ir::{
    is_modifier_namespace_id, modifier_sub_region_id, modifier_sub_region_id_fits,
    region_split_registry::enumerate_canonical_chains, ConfigValue, LayerPlanIR, ModifierVolume,
    ModuleInvocation, ObjectId, ObjectMesh, PaintSemantic, PaintValue, RegionKey, RegionMapIR,
    RegionPlan, ResolvedConfig, StageId,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::algos::paint_segmentation::paint_variant_region_id;

/// Host config authority for per-layer layer-range re-resolution.
///
/// Production callers (the runtime's `commit_region_mapping_builtin`) supply
/// the assembled registry, the authored typed scopes, and the expansion
/// context so a region whose object carries an authored layer range covering
/// the layer's top print Z is re-resolved through
/// [`resolve_scope_stack`] with `ResolutionTarget::layer_top_z`. Compatibility
/// callers omit it and keep the precomputed per-target configs exactly.
#[derive(Clone, Copy)]
pub struct RegionResolutionAuthority<'a> {
    /// Registry the authored scopes were typed against.
    pub registry: &'a ConfigSchemaRegistry,
    /// Authored typed scopes, including per-object layer ranges.
    pub scoped: &'a ScopedConfig,
    /// Machine/tool context for automatic-value expansion.
    pub expansion: &'a ExpansionContext,
    /// Host-computed tool/extruder topology (ADR-0075), when the caller
    /// resolved one.
    ///
    /// A re-resolved region target names its selected tool; this maps that tool
    /// onto its physical extruder through `filament_map` so the extruder tier
    /// applies in the same order the runtime used for every precomputed target.
    /// `None` leaves the derivation to [`resolve_scope_stack`] itself.
    pub topology: Option<&'a ToolTopology>,
}

/// Default cap on `RegionMapIR` entry count per docs/04_host_scheduler.md.
pub use slicer_ir::DEFAULT_REGION_MAP_CAP;

/// Borrow projection of the scheduler plan fields consumed by the
/// region-mapping kernel. The slicer-runtime wrapper precomputes this
/// from the scheduler's `per_layer_stages` and `postpass_stages` fields
/// so the kernel remains IR-only and `slicer-core` does not acquire a
/// `slicer-scheduler` dep.
pub struct RegionMappingPlanProjection<'a> {
    /// Precomputed `(stage_id, module_invocations)` pairs, chaining
    /// `per_layer_stages` then `postpass_stages` in that order.
    pub stage_invocations: &'a [(StageId, Vec<ModuleInvocation>)],
}

/// Top contributing module/object for overflow diagnostics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopContributor {
    /// Object that contributed the most regions.
    pub object_id: String,
    /// Number of regions contributed by this object.
    pub region_count: usize,
    /// Number of layers this object appears on.
    pub layer_count: usize,
}

/// Structured region-mapping failure.
#[derive(Debug, Clone, PartialEq)]
pub enum RegionMappingError {
    /// `RegionMapIR` entry count exceeded the configured cap.
    CapExceeded {
        /// Computed entry count.
        entry_count: usize,
        /// Configured cap.
        cap: usize,
        /// Top contributing objects sorted by region_count descending.
        top_contributors: Vec<TopContributor>,
        /// Remediation hint.
        remediation: String,
    },
    /// `LayerPlanIR` contained duplicate `(layer_index, object_id, region_id)` keys.
    DuplicateRegionKey {
        /// The offending key.
        key: RegionKey,
    },
    /// A parent region id is too large for the modifier namespace payload.
    ModifierParentRegionIdOutOfRange {
        /// The parent region key whose modifier child could not be minted.
        key: RegionKey,
    },
    /// A `PaintValue::Scalar(_)` was encountered for a semantic that was
    /// declared in `aggregated_region_split` (i.e. opted into the region-split
    /// cross-product). Scalars cannot drive a discrete variant axis — the
    /// semantic must emit `Flag`/`ToolIndex`/`Custom` values when participating
    /// in region split. AC-N3.
    ScalarInRegionSplitFacetValue {
        /// Object whose `paint_data` carried the offending scalar.
        object_id: ObjectId,
        /// Semantic name (as declared in `[[region_split]]`) carrying the scalar.
        semantic: String,
        /// The offending scalar value, stored as `f32::to_bits()` so the
        /// enclosing enum can derive `Eq`. Reconstruct the float via
        /// [`RegionMappingError::scalar`] or `f32::from_bits(scalar_bits)`.
        scalar_bits: u32,
    },
    /// A layer range covered the layer's top Z, so the region's config was
    /// re-resolved through the typed scope stack with
    /// `ResolutionTarget::layer_top_z`, and that resolution failed.
    Resolution(ResolutionError),
}

impl RegionMappingError {
    /// Reconstructs the offending Scalar paint value when the error is
    /// `ScalarInRegionSplitFacetValue`. Returns `f32::NAN` for other variants
    /// (callers should match on the variant first).
    pub fn scalar(&self) -> f32 {
        match self {
            Self::ScalarInRegionSplitFacetValue { scalar_bits, .. } => f32::from_bits(*scalar_bits),
            _ => f32::NAN,
        }
    }
}

impl std::fmt::Display for RegionMappingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CapExceeded {
                entry_count,
                cap,
                top_contributors,
                remediation,
            } => {
                write!(
                    f,
                    "region map has {entry_count} entries, exceeding cap of {cap}; "
                )?;
                if !top_contributors.is_empty() {
                    let contribs: Vec<String> = top_contributors
                        .iter()
                        .map(|c| {
                            format!(
                                "{}({} regions, {} layers)",
                                c.object_id, c.region_count, c.layer_count
                            )
                        })
                        .collect();
                    write!(f, "top contributors: {}; ", contribs.join(", "))?;
                }
                write!(f, "{remediation}")
            }
            Self::DuplicateRegionKey { key } => write!(
                f,
                "layer plan has duplicate active region (layer={}, object='{}', region={})",
                key.global_layer_index, key.object_id, key.region_id
            ),
            Self::ModifierParentRegionIdOutOfRange { key } => write!(
                f,
                "layer plan region cannot mint modifier sub-region id (layer={}, object='{}', region={})",
                key.global_layer_index, key.object_id, key.region_id
            ),
            Self::ScalarInRegionSplitFacetValue {
                object_id,
                semantic,
                scalar_bits,
            } => {
                let scalar = f32::from_bits(*scalar_bits);
                write!(
                    f,
                    "PaintValue::Scalar({scalar}) encountered for region-split semantic \
                     '{semantic}' on object '{object_id}'; region-split semantics must emit \
                     Flag/ToolIndex/Custom values (scalars cannot drive a discrete variant axis)"
                )
            }
            Self::Resolution(error) => {
                write!(f, "layer-range config resolution failed: {error}")
            }
        }
    }
}

impl std::error::Error for RegionMappingError {}

/// Groups `(object_id, global_layer_index)` pairs into the deterministic top
/// contributors required by `docs/04_host_scheduler.md` §RegionMapIR Memory
/// Budget Contract.
///
/// `region_count` is the number of `RegionPlan` entries the object contributed;
/// `layer_count` is the number of distinct layers those entries span (the
/// [`TopContributor`] field docs' meaning). Ordering is region count
/// descending, then layer count descending, then object id ascending, so the
/// diagnostic does not depend on `HashMap` iteration order. The list is
/// truncated to the five highest contributors.
fn collect_top_contributors<I>(pairs: I) -> Vec<TopContributor>
where
    I: IntoIterator<Item = (String, u32)>,
{
    let mut by_object: HashMap<String, (usize, BTreeSet<u32>)> = HashMap::new();
    for (object_id, layer_index) in pairs {
        let (region_count, layers) = by_object.entry(object_id).or_default();
        *region_count += 1;
        layers.insert(layer_index);
    }

    let mut contributors: Vec<TopContributor> = by_object
        .into_iter()
        .map(|(object_id, (region_count, layers))| TopContributor {
            object_id,
            region_count,
            layer_count: layers.len(),
        })
        .collect();
    contributors.sort_by(|a, b| {
        b.region_count
            .cmp(&a.region_count)
            .then_with(|| b.layer_count.cmp(&a.layer_count))
            .then_with(|| a.object_id.cmp(&b.object_id))
    });
    contributors.truncate(5);
    contributors
}

/// Build the `CapExceeded` error for a map that would exceed `cap` at
/// `next_entry_count` entries, naming the top contributing objects.
///
/// Shared by the per-insert guards around the variant-chain expansion and the
/// ticket-18 modifier sub-region minting (both run after the whole-plan
/// precheck, which stays where it is; a per-insert check can still trip when
/// cross-product or sub-region expansion pushes past the precheck's count).
fn cap_exceeded(
    entries: &HashMap<RegionKey, RegionPlan>,
    cap: usize,
    next_entry_count: usize,
) -> RegionMappingError {
    let top_contributors = collect_top_contributors(
        entries
            .keys()
            .map(|key| (key.object_id.clone(), key.global_layer_index)),
    );
    RegionMappingError::CapExceeded {
        entry_count: next_entry_count,
        cap,
        top_contributors,
        remediation: "reduce region granularity, raise cap, or split job".to_string(),
    }
}

/// Modifier indices in application order: ascending priority, and among equal
/// priorities the higher index first.
///
/// Last writer wins everywhere this order is applied (scope-stack composition,
/// modifier stamping, tool identity), and `ModifierVolume::priority` documents
/// "higher wins", so the last element of this order is the authoritative one.
fn ordered_modifier_indices(modifier_volumes: &[ModifierVolume]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..modifier_volumes.len()).collect();
    order.sort_by_key(|&index| (modifier_volumes[index].priority, std::cmp::Reverse(index)));
    order
}

/// Modifier ids in application order, restricted to the volumes whose delta
/// can contribute a config override.
///
/// The key covers the modifier volumes that can contribute: a volume whose
/// `config_delta` states no key cannot change a resolved config
/// ([`ConfigDelta::carries_overrides`]), so it costs no key. That is what makes
/// the precomputed map a function of the contributable composition rather than
/// of the authored volume count (packet 18, BUG-06), and this predicate must
/// match the producer's filter in `slicer_runtime::run::resolve_runtime_scopes`
/// — both sides of `resolved_target_key` drop the same volumes or lookups
/// miss.
///
/// `ordered_modifier_indices` is deliberately NOT filtered: it also drives
/// modifier stamping (`stamp_modifier_sub_region_configs`,
/// `stamp_pre_resolved_sub_region_configs`) and the `region_tool_identity`
/// walks, which must keep every binding volume — filtering there would drop
/// authored deltas instead of normalizing the key.
fn ordered_modifier_ids(modifier_volumes: &[ModifierVolume]) -> Vec<String> {
    ordered_modifier_indices(modifier_volumes)
        .into_iter()
        .filter(|&index| modifier_volumes[index].config_delta.carries_overrides())
        .map(|index| modifier_volumes[index].id.clone())
        .collect()
}

/// Canonical tool identity of one region (ADR-0075).
///
/// This is the single chain the host already resolves in
/// `crates/slicer-wasm-host/src/dispatch.rs`'s `resolve_region_tool_index` and
/// in `layer_executor`: a painted `material` tool wins, then the
/// highest-priority modifier's authored `extruder`, then the object's authored
/// `extruder`, then `0`. Values are 0-based and used exactly — never rebased
/// from Orca's 1-based filament spelling.
///
/// `modifiers` is the set whose footprint actually binds this region: a base
/// region passes `&[]`, so a modifier that does not cover the region cannot
/// shadow the object-level choice.
///
/// The return is never `None`: an unauthored region falls back to `Some(0)`,
/// matching `dispatch::resolve_region_tool_index` and `LayerSelection`. The
/// `Option` return type stays because every caller-side target lookup takes
/// `Option<u32>`, not because this function can answer "no tool".
///
/// A `Some(0)` answer is either *authored* (the paint chain named tool 0, or a
/// modifier/object wrote `extruder = 0`) or the *unauthored default* above. The
/// two are not interchangeable: [`resolved_target_config`] retries the
/// tool-less target key only for the unauthored default, so a region that names
/// a tool never silently inherits a tool-less config. [`region_tool_identity`]
/// carries that distinction; this function is the index alone.
pub fn resolve_region_tool_index(
    chain: &[(String, PaintValue)],
    object_config: &HashMap<String, ConfigValue>,
    modifiers: &[ModifierVolume],
) -> Option<u32> {
    region_tool_identity(chain, object_config, modifiers).tool_index
}

/// Canonical tool identity of one region, plus how it was authored (ADR-0075).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RegionToolIdentity {
    /// The 0-based tool index the region prints on; never `None` in practice
    /// (`Option` keeps the shape every caller-side target lookup takes).
    tool_index: Option<u32>,
    /// `true` when a painted `material` tool, a covering modifier's authored
    /// `extruder`, or the object's authored `extruder` supplied `tool_index`.
    /// `false` when nothing did, so `tool_index` is the unauthored default `0`.
    authored: bool,
}

fn region_tool_identity(
    chain: &[(String, PaintValue)],
    object_config: &HashMap<String, ConfigValue>,
    modifiers: &[ModifierVolume],
) -> RegionToolIdentity {
    let authored = |tool_index: u32| RegionToolIdentity {
        tool_index: Some(tool_index),
        authored: true,
    };
    for (semantic, value) in chain {
        if let ("material", PaintValue::ToolIndex(index)) = (semantic.as_str(), value) {
            return authored(*index);
        }
    }
    // Reversed application order: the first authored `extruder` met is the one
    // that survives the last-writer-wins composition above.
    for index in ordered_modifier_indices(modifiers).into_iter().rev() {
        if let Some(tool) = authored_extruder(&modifiers[index].config_delta.fields) {
            return authored(tool);
        }
    }
    // Unpainted identity is `material` → `extruder` → `0` (ADR-0075 In-scope).
    // The `0` matters: `dispatch::resolve_region_tool_index` and
    // `LayerSelection::resolve_region_tool_index_with_selection` both default to
    // tool 0, so returning `None` here would resolve this region's config from
    // the object tier while the geometry that carries the same region is
    // dispatched as tool 0 — a disagreement whenever `Tool(0)` or
    // `Extruder(filament_map(0))` carries deltas (a non-identity `filament_map`,
    // an explicit `tool_config:0:<key>`, or `extruder_config:0:<key>`).
    // `resolved_target_config` still falls back to the base config when the
    // runtime precomputed no tool-0 target, so a print with no per-tool tier
    // resolves exactly as before.
    if let Some(tool) = authored_extruder(object_config) {
        return authored(tool);
    }
    RegionToolIdentity {
        tool_index: Some(0),
        authored: false,
    }
}

/// Read an authored `extruder` as a 0-based tool index.
///
/// `extruder` is a host runtime `int` key with no default. A negative or
/// non-integer spelling names no tool, matching the paint and dispatch readers
/// of the same key.
fn authored_extruder(values: &HashMap<String, ConfigValue>) -> Option<u32> {
    match values.get("extruder") {
        Some(ConfigValue::Int(tool)) if *tool >= 0 => u32::try_from(*tool).ok(),
        _ => None,
    }
}

/// Bind one region to the config the runtime precomputed for its target.
///
/// The lookup key is [`resolved_target_key`] over `(object, modifiers, paint
/// semantics, tool index)`. When the map holds no entry for the region's tool
/// index and that index is the **unauthored default** `0` — no painted
/// `material` tool, no covering modifier's `extruder`, no object `extruder`, as
/// [`region_tool_identity`] reports — the same target is retried with
/// `tool_index: None` before the caller falls back to the base config. A
/// hand-built or partial target map that carries only the tool-less column
/// therefore still applies its paintable/modifier overrides, which is what the
/// pre-ADR-0075 unpainted path resolved.
///
/// The retry is deliberately restricted to the unauthored default: a region
/// that names a tool (even tool 0) must not inherit the tool-less target,
/// because that would hide a missing precompute for the tool it asked for.
/// Production is unaffected either way — `resolve_runtime_scopes` precomputes
/// the tool-less column *and* `Some(tool)` for every `0..tool_count`, so the
/// retry never fires on a real slice.
fn resolved_target_config<'a>(
    resolved_configs: &'a BTreeMap<String, ResolvedConfig>,
    object_id: &str,
    modifier_volumes: &[ModifierVolume],
    chain: &[(String, PaintValue)],
    tool: RegionToolIdentity,
) -> Option<&'a ResolvedConfig> {
    let modifier_ids = ordered_modifier_ids(modifier_volumes);
    let mut paint_semantics: Vec<String> =
        chain.iter().map(|(semantic, _)| semantic.clone()).collect();
    paint_semantics.sort();
    paint_semantics.dedup();
    let lookup = |tool_index: Option<u32>| {
        resolved_configs.get(&resolved_target_key(
            object_id,
            &modifier_ids,
            &paint_semantics,
            tool_index,
        ))
    };
    if let Some(config) = lookup(tool.tool_index) {
        return Some(config);
    }
    if tool.authored || tool.tool_index != Some(0) {
        return None;
    }
    lookup(None)
}

/// Resolve one target's config at the layer's top print Z.
///
/// When a layer-range authority is present, the object has authored layer
/// ranges, and at least one range covers `layer_top_z`, the target is resolved
/// through the same [`resolve_scope_stack`] the runtime used for every
/// precomputed target, with `ResolutionTarget::layer_top_z = Some(z)`. That
/// restores the canonical `global < object < layer range < modifier < paint
/// semantic < tool` precedence without a second resolution path. Otherwise the
/// precomputed map lookup is returned unchanged (`None` when the map has no
/// entry for this target), including [`resolved_target_config`]'s
/// unauthored-default retry of the tool-less key, so behaviour is
/// byte-identical to the no-authority path.
fn resolved_target_config_for_layer(
    host_config: Option<(&BTreeMap<String, ResolvedConfig>, &ResolvedConfig)>,
    authority: Option<RegionResolutionAuthority<'_>>,
    object_id: &str,
    modifier_volumes: &[ModifierVolume],
    chain: &[(String, PaintValue)],
    tool: RegionToolIdentity,
    layer_top_z: f32,
) -> Result<Option<ResolvedConfig>, RegionMappingError> {
    if let Some(authority) = authority {
        if authority.scoped.has_layer_ranges() {
            let layer_top_z = f64::from(layer_top_z);
            // Membership lives on `LayerConfigRange::covers` — the same
            // authority `resolve_scope_stack` uses — so this pre-check can
            // never disagree with the resolution it gates.
            let covered = authority
                .scoped
                .ranges_for(&object_id.to_owned())
                .iter()
                .any(|range| range.covers(layer_top_z));
            if covered {
                let modifier_ids = ordered_modifier_ids(modifier_volumes);
                let mut paint_semantics: Vec<String> =
                    chain.iter().map(|(semantic, _)| semantic.clone()).collect();
                paint_semantics.sort();
                paint_semantics.dedup();
                // ADR-0075: the selected tool prints on the extruder
                // `filament_map` names. The authority's topology is the map the
                // runtime already validated, so the region cannot disagree with
                // the precomputed targets about which nozzles exist.
                let extruder_index = authority.topology.and_then(|topology| {
                    tool.tool_index
                        .and_then(|tool_index| topology.extruder_for_tool(tool_index))
                });
                let target = ResolutionTarget {
                    object_id: object_id.to_owned(),
                    modifier_ids,
                    paint_semantics,
                    tool_index: tool.tool_index,
                    extruder_index,
                    layer_top_z: Some(layer_top_z),
                };
                return resolve_scope_stack(
                    authority.registry,
                    authority.scoped,
                    &target,
                    authority.expansion,
                )
                .map(Some)
                .map_err(RegionMappingError::Resolution);
            }
        }
    }
    Ok(host_config.and_then(|(configs, _)| {
        resolved_target_config(configs, object_id, modifier_volumes, chain, tool).cloned()
    }))
}

/// Packet 132 (AC-4) — bind a modifier's config delta to the modifier's
/// minted sub-region `RegionKey` instead of stamping the whole object.
///
/// This returns a `region_id → config` map that keeps the parent region's
/// config untouched while binding a pre-resolved modifier scope stack to a
/// *separate* config keyed by the minted sub-region id.
///
/// Concretely, given a base `infill_density = 0.15` and a modifier volume
/// carrying `infill_density = 0.40`:
/// * `map[base_region_id]`  → `base_config` (0.15, unchanged)
/// * `map[sub_region_id]`   → the runtime-pre-resolved modifier target (0.40)
fn stamp_pre_resolved_sub_region_configs(
    base_config: ResolvedConfig,
    mut sub_config: ResolvedConfig,
    modifier_volumes: &[ModifierVolume],
    base_region_id: u64,
    sub_region_id: u64,
) -> BTreeMap<u64, ResolvedConfig> {
    for index in ordered_modifier_indices(modifier_volumes) {
        let modifier = &modifier_volumes[index];
        match modifier.kind() {
            slicer_ir::ModifierKind::ParameterModifier => {}
            slicer_ir::ModifierKind::NegativePart => {}
            slicer_ir::ModifierKind::SupportEnforcer => continue,
            slicer_ir::ModifierKind::SupportBlocker => continue,
        }
        for (key, value) in &modifier.config_delta.fields {
            if key == "subtype"
                || matches!(value, ConfigValue::String(value) if value.is_empty())
                || matches!(value, ConfigValue::List(value) if value.is_empty())
            {
                continue;
            }
            sub_config.extensions.insert(key.clone(), value.clone());
        }
    }

    let mut map = BTreeMap::new();
    map.insert(base_region_id, base_config);
    map.insert(sub_region_id, sub_config);
    map
}

/// Compatibility adapter for callers that exercise modifier stamping without
/// the runtime's typed scope resolver. Production region mapping uses
/// [`stamp_pre_resolved_sub_region_configs`] instead.
pub fn stamp_modifier_sub_region_configs(
    base_config: ResolvedConfig,
    base_region_id: u64,
    sub_region_id: u64,
    modifier_volumes: &[ModifierVolume],
) -> BTreeMap<u64, ResolvedConfig> {
    let mut sub_config = base_config.clone();
    for index in ordered_modifier_indices(modifier_volumes) {
        let modifier = &modifier_volumes[index];
        match modifier.kind() {
            slicer_ir::ModifierKind::ParameterModifier => {}
            slicer_ir::ModifierKind::NegativePart => {}
            slicer_ir::ModifierKind::SupportEnforcer => continue,
            slicer_ir::ModifierKind::SupportBlocker => continue,
        }
        for (key, value) in &modifier.config_delta.fields {
            if key == "subtype"
                || matches!(value, ConfigValue::String(value) if value.is_empty())
                || matches!(value, ConfigValue::List(value) if value.is_empty())
            {
                continue;
            }
            sub_config.extensions.insert(key.clone(), value.clone());
        }
    }
    stamp_pre_resolved_sub_region_configs(
        base_config,
        sub_config,
        &[],
        base_region_id,
        sub_region_id,
    )
}

/// Slice and group parameter-modifier footprints for one object/layer pair.
///
/// Modifiers with the same footprint share one sub-region, so their deltas are
/// resolved together by [`stamp_modifier_sub_region_configs`]. Support
/// enforcer/blocker volumes stay on the paint annotation path and are not part
/// of this map.
fn modifier_footprint_groups(
    object: &ObjectMesh,
    layer_z: f32,
) -> Vec<(Vec<slicer_ir::ExPolygon>, Vec<ModifierVolume>)> {
    let mut groups: Vec<(Vec<slicer_ir::ExPolygon>, Vec<ModifierVolume>)> = Vec::new();
    for modifier in &object.modifier_volumes {
        match modifier.kind() {
            slicer_ir::ModifierKind::ParameterModifier => {}
            slicer_ir::ModifierKind::NegativePart => {}
            slicer_ir::ModifierKind::SupportEnforcer => continue,
            slicer_ir::ModifierKind::SupportBlocker => continue,
        }
        if modifier.mesh.vertices.is_empty() || modifier.mesh.indices.is_empty() {
            continue;
        }
        let footprint = crate::slice_mesh_ex(&modifier.mesh, &[layer_z])
            .into_iter()
            .next()
            .unwrap_or_default();
        if footprint.is_empty() {
            continue;
        }
        if let Some((_, modifiers)) = groups
            .iter_mut()
            .find(|(existing, _)| existing == &footprint)
        {
            modifiers.push(modifier.clone());
        } else {
            groups.push((footprint, vec![modifier.clone()]));
        }
    }
    groups
}

/// Serialize a `PaintSemantic` to its namespace key string for sort ordering.
///
/// Built-in variants serialize as `material`/`fuzzy_skin`/`support_enforcer`/
/// `support_blocker`; `Custom(s)` serializes as the raw `s`.
/// Inlined here to avoid a `slicer-scheduler` dep in `slicer-core`.
fn paint_semantic_namespace_key(s: &PaintSemantic) -> String {
    match s {
        PaintSemantic::Material => "material".to_string(),
        PaintSemantic::FuzzySkin => "fuzzy_skin".to_string(),
        PaintSemantic::SupportEnforcer => "support_enforcer".to_string(),
        PaintSemantic::SupportBlocker => "support_blocker".to_string(),
        PaintSemantic::Custom(name) => name.clone(),
    }
}

/// Canonical comparator for `PaintValue` per P93 requirements.md.
///
/// Ordering: `Flag(false) < Flag(true) < ToolIndex(0) < ToolIndex(1) < … < Custom(s_lex)`.
/// `Scalar` is rejected upstream (AC-N3) and never reaches this comparator.
fn paint_value_canonical_cmp(a: &PaintValue, b: &PaintValue) -> std::cmp::Ordering {
    fn discriminant_rank(v: &PaintValue) -> u8 {
        match v {
            PaintValue::Flag(_) => 0,
            PaintValue::Scalar(_) => 1,
            PaintValue::ToolIndex(_) => 2,
            PaintValue::Custom(_) => 3,
        }
    }
    match (a, b) {
        (PaintValue::Flag(x), PaintValue::Flag(y)) => x.cmp(y),
        (PaintValue::ToolIndex(x), PaintValue::ToolIndex(y)) => x.cmp(y),
        (PaintValue::Custom(x), PaintValue::Custom(y)) => x.cmp(y),
        (PaintValue::Scalar(x), PaintValue::Scalar(y)) => x.to_bits().cmp(&y.to_bits()),
        _ => discriminant_rank(a).cmp(&discriminant_rank(b)),
    }
}

/// Wrapper around `PaintValue` that implements `Ord` via the canonical
/// comparator so we can de-dup with `BTreeSet`. The wrapper exists purely
/// to satisfy the `BTreeSet` `Ord` bound; the underlying `PaintValue`'s
/// `Hash`/`Eq` semantics (used by `RegionKey`) are unchanged.
#[derive(Clone, Debug, PartialEq, Eq)]
struct OrdPaintValue(PaintValue);

impl PartialOrd for OrdPaintValue {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for OrdPaintValue {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        paint_value_canonical_cmp(&self.0, &other.0)
    }
}

/// Scan each object's `paint_data` for distinct `PaintValue`s per opted-in
/// region-split semantic (AC-2 / AC-N3).
///
/// Only semantics that appear as keys in `aggregated` are recorded — semantics
/// outside the region-split registry do not drive variant expansion. Objects
/// with no paint data, or no paint values matching `aggregated` keys, return an
/// empty inner map (which the chain enumerator treats as "no axes → empty chain").
///
/// Per-value ordering follows the canonical comparator in
/// `paint_value_canonical_cmp` so the chain enumeration is deterministic.
///
/// AC-N3: encountering `PaintValue::Scalar(_)` for an opted-in semantic is a
/// hard error (`RegionMappingError::ScalarInRegionSplitFacetValue`).
fn scan_paint_data(
    objects: &[ObjectMesh],
    aggregated: &BTreeMap<String, AggregatedRegionSplitEntry>,
) -> Result<HashMap<ObjectId, HashMap<String, Vec<PaintValue>>>, RegionMappingError> {
    let mut out: HashMap<ObjectId, HashMap<String, Vec<PaintValue>>> = HashMap::new();

    for obj in objects {
        let Some(paint_data) = obj.paint_data.as_ref() else {
            continue;
        };

        // Per-object accumulator: semantic-name → de-dup'd values
        // (BTreeSet keyed by the canonical comparator).
        let mut per_semantic: BTreeMap<String, BTreeSet<OrdPaintValue>> = BTreeMap::new();

        for layer in &paint_data.layers {
            let semantic_name = paint_semantic_namespace_key(&layer.semantic);
            // Skip semantics that did not opt into region split.
            if !aggregated.contains_key(&semantic_name) {
                continue;
            }
            for cell in &layer.facet_values {
                let Some(value) = cell else {
                    continue;
                };
                if let PaintValue::Scalar(s) = value {
                    return Err(RegionMappingError::ScalarInRegionSplitFacetValue {
                        object_id: obj.id.clone(),
                        semantic: semantic_name,
                        scalar_bits: s.to_bits(),
                    });
                }
                per_semantic
                    .entry(semantic_name.clone())
                    .or_default()
                    .insert(OrdPaintValue(value.clone()));
            }
            // The sub-facet `strokes` channel carries the same namespace key
            // as its layer (packet 02 step 4, AC-9): a subdivided-only paint
            // moves its values out of `facet_values` (the decoder's colour
            // reset) and leaves them only in `strokes`, so the axis must
            // expand from both channels or the object loses its tool axis.
            for stroke in &layer.strokes {
                let stroke_key = paint_semantic_namespace_key(&stroke.semantic);
                if !aggregated.contains_key(&stroke_key) {
                    continue;
                }
                if let PaintValue::Scalar(s) = &stroke.value {
                    return Err(RegionMappingError::ScalarInRegionSplitFacetValue {
                        object_id: obj.id.clone(),
                        semantic: stroke_key,
                        scalar_bits: s.to_bits(),
                    });
                }
                per_semantic
                    .entry(stroke_key)
                    .or_default()
                    .insert(OrdPaintValue(stroke.value.clone()));
            }
        }

        if per_semantic.is_empty() {
            continue;
        }

        let mut object_map: HashMap<String, Vec<PaintValue>> = HashMap::new();
        for (sem, set) in per_semantic {
            let values: Vec<PaintValue> = set.into_iter().map(|w| w.0).collect();
            object_map.insert(sem, values);
        }
        out.insert(obj.id.clone(), object_map);
    }

    Ok(out)
}

/// Execute the built-in `PrePass::RegionMapping` stage.
///
/// Iteration is stable: layers, active regions within a layer, and
/// module invocations within a stage are all visited in the order they
/// appear in their source `Vec`s, so repeated invocations over the same
/// inputs produce a `RegionMapIR` with identical content.
///
/// When `paint_regions` is `None`, the output is bit-identical to the
/// pre-packet path (invariant 9). With painting present, objects carrying a
/// registered semantic's values expand one entry per canonical variant chain;
/// the registry is exactly the set of semantics declared by loaded modules
/// (`aggregate_region_splits` in
/// `crates/slicer-scheduler/src/region_split.rs`; ADR-0071); with
/// `paint_semantic_configs` empty, every chain entry's resolved config stays
/// equal to the base's.
pub fn execute_region_mapping(
    layer_plan: &LayerPlanIR,
    projection: &RegionMappingPlanProjection<'_>,
    paint_semantic_configs: &BTreeMap<PaintSemantic, ResolvedConfig>,
    aggregated_region_split: &BTreeMap<String, AggregatedRegionSplitEntry>,
    objects: &[ObjectMesh],
) -> Result<RegionMapIR, RegionMappingError> {
    execute_region_mapping_with_cap(
        layer_plan,
        projection,
        paint_semantic_configs,
        aggregated_region_split,
        objects,
        DEFAULT_REGION_MAP_CAP,
    )
}

/// Same as [`execute_region_mapping`] with a caller-supplied cap.
///
/// `objects` carries the per-object [`ObjectMesh`] data used to look up each
/// region's `modifier_volumes` and stamp their non-`subtype` `config_delta`
/// fields into `RegionPlan.config.extensions` (Packet 68). Pass `&[]` to
/// disable modifier stamping and preserve the pre-Packet-68 path (test
/// fixtures with no modifier data).
///
/// This entry point runs without a host config authority (`host_config: None`),
/// so each region keeps its `region.resolved_config` (plus modifier delta
/// extensions on minted sub-regions) and `paint_semantic_configs` populates
/// `RegionPlan.paint_overrides` metadata only. Scope-stack precedence
/// (`global < per_object < layer_range < modifier < per_paint_semantic <
/// per_tool`) is owned by [`resolve_scope_stack`] and supplied via
/// [`execute_region_mapping_inner`]'s `host_config` / `layer_range_authority`.
pub fn execute_region_mapping_with_cap(
    layer_plan: &LayerPlanIR,
    projection: &RegionMappingPlanProjection<'_>,
    paint_semantic_configs: &BTreeMap<PaintSemantic, ResolvedConfig>,
    aggregated_region_split: &BTreeMap<String, AggregatedRegionSplitEntry>,
    objects: &[ObjectMesh],
    cap: usize,
) -> Result<RegionMapIR, RegionMappingError> {
    execute_region_mapping_inner(
        layer_plan,
        projection,
        paint_semantic_configs,
        aggregated_region_split,
        objects,
        None,
        cap,
        // No layer-range authority on the standalone entry point.
        None,
    )
}

/// Low-level kernel for region-map compilation.
///
/// Made `pub` so the slicer-runtime wrapper can call it directly with a host
/// config authority (`host_config = Some(...)`) without duplicating the logic.
/// (Minor deviation from AC-1's "private helpers" wording — recorded in
/// packet deviations.)
///
/// `layer_range_authority` carries the typed scopes and expansion context the
/// runtime used to precompute `host_config`. When supplied, a region whose
/// object has authored layer ranges covering the layer's top Z has its target
/// config re-resolved through [`resolve_scope_stack`] with
/// `ResolutionTarget::layer_top_z`; when omitted (or when no range covers the
/// layer) the precomputed lookup is used exactly.
pub fn execute_region_mapping_inner(
    layer_plan: &LayerPlanIR,
    projection: &RegionMappingPlanProjection<'_>,
    paint_semantic_configs: &BTreeMap<PaintSemantic, ResolvedConfig>,
    // P93: cross-product expansion of `(layer × ActiveRegion × variant_chain)`.
    // Keys are region-split semantic names declared by loaded modules; the
    // chain enumerator uses these as the canonical axis order. Pass an empty
    // map to preserve the pre-P93 single-variant flow.
    aggregated_region_split: &BTreeMap<String, AggregatedRegionSplitEntry>,
    objects: &[ObjectMesh],
    // Host config authority for `RegionPlan.config` (packet 76, 1a). The map
    // contains runtime-pre-resolved object/modifier/paint/tool target stacks.
    // When `None`, the module-emitted `region.resolved_config` is kept as the
    // base with no ad-hoc overlay composition.
    host_config: Option<(&BTreeMap<String, ResolvedConfig>, &ResolvedConfig)>,
    cap: usize,
    // Layer-range authority for per-layer re-resolution (packet
    // `config-scope-resolution_09`). `None` keeps the precomputed configs.
    layer_range_authority: Option<RegionResolutionAuthority<'_>>,
) -> Result<RegionMapIR, RegionMappingError> {
    // --- Cap check with top-contributor diagnostics (docs/04 normative memory budget) ----
    let entry_count = layer_plan
        .global_layers
        .iter()
        .fold(0usize, |total, layer| {
            total.saturating_add(layer.active_regions.len())
        });
    if entry_count > cap {
        let top_contributors =
            collect_top_contributors(layer_plan.global_layers.iter().flat_map(|layer| {
                let layer_index = layer.index;
                layer
                    .active_regions
                    .iter()
                    .map(move |region| (region.object_id.clone(), layer_index))
            }));
        let remediation = "reduce region granularity, raise cap, or split job".to_string();
        return Err(RegionMappingError::CapExceeded {
            entry_count,
            cap,
            top_contributors,
            remediation,
        });
    }

    // --- Precompute per-stage ModuleInvocation lists ------------------
    // These lists are identical across every region in this step
    // (we are not yet applying per-region config disables / claim
    // resolution). The wrapper has already extracted them from the
    // scheduler plan into the projection — clone to a local
    // Vec to preserve the rest of the kernel body verbatim.
    let stage_invocations: Vec<(StageId, Vec<ModuleInvocation>)> =
        projection.stage_invocations.to_vec();

    // --- P93 cross-product preflight: scan paint data + canonical axis order.
    // `aggregated_region_split` keys define which semantics drive expansion;
    // `scan_paint_data` produces the per-object value sets and rejects
    // `Scalar` values for opted-in semantics (AC-N3).
    let painting_variants_per_object = scan_paint_data(objects, aggregated_region_split)?;
    // Canonical axis sequence is ascending `(declared priority, semantic name)`
    // — the same sequence `canonical_variant_chain_order`
    // (`crates/slicer-scheduler/src/region_split.rs`) returns. The aggregate is
    // a semantic-name-keyed `BTreeMap`, so its raw iteration order is *name*
    // order and differs whenever declared priority disagrees with the name.
    // Compute the sequence locally: `slicer-core` must not depend on
    // `slicer-scheduler`, and this is not a call to that helper.
    let mut canonical_pairs: Vec<(u32, &String)> = aggregated_region_split
        .iter()
        .map(|(name, entry)| (entry.priority, name))
        .collect();
    canonical_pairs.sort();
    let canonical_order: Vec<String> = canonical_pairs
        .into_iter()
        .map(|(_, name)| name.clone())
        .collect();
    let empty_variants: HashMap<String, Vec<PaintValue>> = HashMap::new();

    // --- Build entries ------------------------------------------------
    let mut region_map_out = RegionMapIR::default();
    for layer in &layer_plan.global_layers {
        for region in &layer.active_regions {
            let mut stage_modules: HashMap<StageId, Vec<ModuleInvocation>> =
                HashMap::with_capacity(stage_invocations.len());
            for (sid, invs) in &stage_invocations {
                stage_modules.insert(sid.clone(), invs.clone());
            }

            // Select the per-region base config. With a host authority, the
            // host's per-object map (or its default) wins over the
            // module-emitted `region.resolved_config`; without one, the
            // module-emitted config is the base.
            let base_config = match host_config {
                Some((per_object, default)) => per_object
                    .get(&region.object_id)
                    .cloned()
                    .unwrap_or_else(|| default.clone()),
                None => region.resolved_config.clone(),
            };

            // Ticket 18 — bind each modifier's config delta to its minted
            // sub-region (packet 132's geometric counterpart). The Tier-2
            // split (`slicer_runtime::region_partition::split_modifier_footprints`)
            // mints a `SlicedRegion` per stampable modifier footprint; its id is
            // a pure function of `(base_region_id, object_id, footprint polygons)`
            // (FNV-1a in `slicer_ir::modifier_sub_region_id`), and the footprint
            // polygons are this modifier mesh's cross-section at the layer Z via
            // `crate::slice_mesh_ex` — the exact inputs
            // `slicer_runtime::layer_executor::stage_modifier_footprints` staged.
            // Re-deriving both here (same slice, same hash) reproduces the
            // Tier-2 ids byte-for-byte, so this entry's `RegionKey` matches the
            // arena region the pipeline will mint.
            //
            // Re-derivation is the only viable binding: region mapping runs in
            // prepass BEFORE `PrePass::Slice` and long before `Layer::Perimeters`
            // mints the sub-regions in the per-layer arena, so a binding carried
            // on the staged footprint cannot reach this kernel.
            //
            // Only the OWNING modifier's delta is stamped onto the base for its
            // entry (per-modifier group, priority-ascending last-writer-wins via
            // `stamp_modifier_sub_region_configs`); the region's own base
            // (empty-chain) entry keeps the pure base config (see the chain
            // fold below). Modifiers whose cross-sections hash to the same
            // sub-region id (identical geometry) share one entry and merge
            // their deltas. Support subtypes are skipped exactly as both
            // stamping functions and the staging site skip them, and empty
            // meshes have no cross-section.
            //
            // An entry may be minted for a layer where the Tier-2 split mints no
            // geometry (footprint non-empty but disjoint from the base region's
            // polygons) — an orphan RegionKey is harmless: no `SlicedRegion` ever
            // materialises it, so no consumer iterates its config.
            if !is_modifier_namespace_id(region.region_id) {
                if let Some(obj) = objects.iter().find(|o| o.id == region.object_id) {
                    let mut subs: Vec<(Vec<slicer_ir::ExPolygon>, Vec<&ModifierVolume>)> =
                        Vec::new();
                    for mv in &obj.modifier_volumes {
                        // Same skip rules as `stamp_modifier_sub_region_configs`
                        // and `stage_modifier_footprints`.
                        match mv.kind() {
                            slicer_ir::ModifierKind::ParameterModifier => {}
                            slicer_ir::ModifierKind::NegativePart => {}
                            slicer_ir::ModifierKind::SupportEnforcer => continue,
                            slicer_ir::ModifierKind::SupportBlocker => continue,
                        }
                        if mv.mesh.vertices.is_empty() || mv.mesh.indices.is_empty() {
                            continue;
                        }
                        // Modifier footprints are sampled on the same plane as
                        // the object cross-section (canonical `compute_slice_z`),
                        // or the Tier-2 ids derived here would not match the
                        // staged footprint.
                        let plane_z = crate::algos::prepass_slice::layer_sample_plane_z(
                            layer.z,
                            region.effective_layer_height,
                        );
                        let polygons = crate::slice_mesh_ex(&mv.mesh, &[plane_z])
                            .into_iter()
                            .next()
                            .unwrap_or_default();
                        if polygons.is_empty() {
                            continue;
                        }
                        if let Some((_, modifiers)) =
                            subs.iter_mut().find(|(existing, _)| existing == &polygons)
                        {
                            modifiers.push(mv);
                        } else {
                            subs.push((polygons, vec![mv]));
                        }
                    }
                    for (footprint, mvs) in subs {
                        if !modifier_sub_region_id_fits(region.region_id) {
                            return Err(RegionMappingError::ModifierParentRegionIdOutOfRange {
                                key: RegionKey {
                                    global_layer_index: layer.index,
                                    object_id: region.object_id.clone(),
                                    region_id: region.region_id,
                                    variant_chain: Vec::new(),
                                },
                            });
                        }
                        let sub_id = modifier_sub_region_id(region.region_id, &obj.id, &footprint);
                        if region_map_out.entries.len() >= cap {
                            return Err(cap_exceeded(
                                &region_map_out.entries,
                                cap,
                                region_map_out.entries.len() + 1,
                            ));
                        }
                        let modifiers: Vec<ModifierVolume> = mvs.into_iter().cloned().collect();
                        // ADR-0075: the sub-region's tool identity is the same
                        // chain the base path and the painted-modifier path
                        // resolve — no paint chain here (this is the unpainted
                        // leg), then the covering modifiers' authored
                        // `extruder`, then the object's. `obj` is the object's
                        // own mesh, the sibling paths' source for that value.
                        let sub_tool = region_tool_identity(&[], &obj.config.data, &modifiers);
                        let resolved_sub_config = resolved_target_config_for_layer(
                            host_config,
                            layer_range_authority,
                            &region.object_id,
                            &modifiers,
                            &[],
                            sub_tool,
                            layer.z,
                        )?
                        .unwrap_or_else(|| base_config.clone());
                        let sub_config = stamp_pre_resolved_sub_region_configs(
                            base_config.clone(),
                            resolved_sub_config,
                            &modifiers,
                            region.region_id,
                            sub_id,
                        )
                        .remove(&sub_id)
                        .expect(
                            "stamp_modifier_sub_region_configs always emits the sub-region entry",
                        );
                        let key = RegionKey {
                            global_layer_index: layer.index,
                            object_id: region.object_id.clone(),
                            region_id: sub_id,
                            variant_chain: Vec::new(),
                        };
                        let config = region_map_out.intern_config(sub_config);
                        if region_map_out
                            .entries
                            .insert(
                                key.clone(),
                                RegionPlan {
                                    config,
                                    stage_modules: stage_modules.clone(),
                                    paint_overrides: BTreeMap::new(),
                                },
                            )
                            .is_some()
                        {
                            return Err(RegionMappingError::DuplicateRegionKey { key });
                        }
                    }
                }
            }

            // ADR-0075: the region's tool identity needs the object's authored
            // `extruder`. The resolved object delta does keep it (a host runtime
            // key reaches `extensions["extruder"]`), but this kernel selects the
            // tool *before* any target config is looked up, so the authored value
            // is read from the mesh here as the selection source.
            let object_mesh = objects.iter().find(|object| object.id == region.object_id);
            let empty_object_config = HashMap::new();
            let object_config = object_mesh
                .map(|object| &object.config.data)
                .unwrap_or(&empty_object_config);
            let modifier_groups = if is_modifier_namespace_id(region.region_id) {
                Vec::new()
            } else {
                object_mesh
                    .map(|object| {
                        modifier_footprint_groups(
                            object,
                            crate::algos::prepass_slice::layer_sample_plane_z(
                                layer.z,
                                region.effective_layer_height,
                            ),
                        )
                    })
                    .unwrap_or_default()
            };

            // Enumerate canonical chains for this object. Objects absent from
            // `painting_variants_per_object` (no opted-in paint values) yield
            // exactly one chain: the empty subset, reproducing the pre-P93
            // single-variant flow.
            let variants_for_obj = painting_variants_per_object
                .get(&region.object_id)
                .unwrap_or(&empty_variants);
            let chains = enumerate_canonical_chains(variants_for_obj, &canonical_order);

            // `paint_semantic_configs` is keyed by `PaintSemantic`; the chain
            // fold below records matching semantics into
            // `RegionPlan.paint_overrides` in lexical namespace order.
            for chain in chains {
                // Modifier deltas are bound to the spatial child entries
                // below. Keeping every parent chain pure prevents a modifier
                // from leaking outside its footprint, including across paint
                // variants.
                //
                // The base region covers no modifier, so its tool identity is
                // the paint chain's `material` tool or the object's authored
                // `extruder` — the same pair `layer_executor` resolves, which is
                // what makes an unpainted per-object tool resolve its
                // `Tool(f)` scope here instead of inheriting the print default.
                let base_tool = region_tool_identity(&chain, object_config, &[]);
                let effective = resolved_target_config_for_layer(
                    host_config,
                    layer_range_authority,
                    &region.object_id,
                    &[],
                    &chain,
                    base_tool,
                    layer.z,
                )?
                .unwrap_or_else(|| base_config.clone());
                let mut paint_overrides: BTreeMap<PaintSemantic, ResolvedConfig> = BTreeMap::new();
                let mut configured: Vec<(&PaintSemantic, String)> = paint_semantic_configs
                    .keys()
                    .map(|sem| (sem, paint_semantic_namespace_key(sem)))
                    .collect();
                configured.sort_by(|a, b| a.1.cmp(&b.1));
                // One key per namespace spelling: the first in `BTreeMap` order,
                // matching the pre-change `find` behaviour for aliased variants.
                configured.dedup_by(|a, b| a.1 == b.1);
                for (sem_key, namespace) in &configured {
                    if !chain.iter().any(|(sem_name, _)| sem_name == namespace) {
                        continue;
                    }
                    if let Some(sem_cfg) = paint_semantic_configs.get(*sem_key) {
                        paint_overrides.insert((*sem_key).clone(), sem_cfg.clone());
                    }
                }

                // Painted regions receive a distinct parent id during paint
                // segmentation. Mint their modifier children from that id and
                // retain the chain on the child key, so the later prepass
                // splitter and config lookup address the same region.
                if !chain.is_empty() && !modifier_groups.is_empty() {
                    // Infallible by ordering: the modifier guard above runs
                    // for the same modifier groups, and its limit is strictly
                    // stricter than this mint's (a larger stride over the same
                    // 2^63 namespace), so any base that reaches here fits.
                    // `painted_variant_id_at_modifier_parent_limit_never_becomes_sentinel`
                    // pins that boundary.
                    let parent_region_id = paint_variant_region_id(region.region_id, &chain);
                    if !modifier_sub_region_id_fits(parent_region_id) {
                        return Err(RegionMappingError::ModifierParentRegionIdOutOfRange {
                            key: RegionKey {
                                global_layer_index: layer.index,
                                object_id: region.object_id.clone(),
                                region_id: parent_region_id,
                                variant_chain: chain.clone(),
                            },
                        });
                    }

                    for (footprint, modifiers) in &modifier_groups {
                        let sub_id =
                            modifier_sub_region_id(parent_region_id, &region.object_id, footprint);
                        // The sub-region is covered by these modifiers, so their
                        // authored `extruder` outranks the object's.
                        let child_tool = region_tool_identity(&chain, object_config, modifiers);
                        let resolved_child_config = resolved_target_config_for_layer(
                            host_config,
                            layer_range_authority,
                            &region.object_id,
                            modifiers,
                            &chain,
                            child_tool,
                            layer.z,
                        )?
                        .unwrap_or_else(|| base_config.clone());
                        let child_config = stamp_pre_resolved_sub_region_configs(
                            base_config.clone(),
                            resolved_child_config,
                            modifiers,
                            parent_region_id,
                            sub_id,
                        )
                        .remove(&sub_id)
                        .expect("modifier config helper always emits the child entry");

                        let key = RegionKey {
                            global_layer_index: layer.index,
                            object_id: region.object_id.clone(),
                            region_id: sub_id,
                            variant_chain: chain.clone(),
                        };
                        if region_map_out.entries.len() >= cap {
                            return Err(cap_exceeded(
                                &region_map_out.entries,
                                cap,
                                region_map_out.entries.len() + 1,
                            ));
                        }
                        let config = region_map_out.intern_config(child_config);
                        if region_map_out
                            .entries
                            .insert(
                                key.clone(),
                                RegionPlan {
                                    config,
                                    stage_modules: stage_modules.clone(),
                                    paint_overrides: paint_overrides.clone(),
                                },
                            )
                            .is_some()
                        {
                            return Err(RegionMappingError::DuplicateRegionKey { key });
                        }
                    }
                }

                let config_id = region_map_out.intern_config(effective);
                let plan_entry = RegionPlan {
                    config: config_id,
                    stage_modules: stage_modules.clone(),
                    paint_overrides,
                };

                let key = RegionKey {
                    global_layer_index: layer.index,
                    object_id: region.object_id.clone(),
                    region_id: region.region_id,
                    variant_chain: chain,
                };

                // Per-insert cap guard. Cross-product expansion may push the
                // entry count past `cap` even when the unexpanded precheck
                // above passed. Reuse the precheck's top-contributor shape.
                if region_map_out.entries.len() >= cap {
                    return Err(cap_exceeded(
                        &region_map_out.entries,
                        cap,
                        region_map_out.entries.len() + 1,
                    ));
                }

                if region_map_out
                    .entries
                    .insert(key.clone(), plan_entry)
                    .is_some()
                {
                    return Err(RegionMappingError::DuplicateRegionKey { key });
                }
            }
        }
    }

    Ok(region_map_out)
}
