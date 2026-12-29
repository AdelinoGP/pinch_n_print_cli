//! WIT/component-model host-side bindings and execution context.
//!
//! This module provides:
//! - WIT-bindgen-generated types and traits for the layer world
//! - `HostExecutionContext` — per-call execution state carrying config, IR views,
//!   output collectors, and a `ResourceTable` for host resource handle management
//! - Trait implementations bridging the generated WIT interface to real host data

#![cfg_attr(not(feature = "wasmtime"), allow(missing_docs))]

use std::collections::HashMap;
use std::sync::Arc;
#[cfg(feature = "wasmtime")]
use web_time::Instant;

use slicer_ir::MeshIR;
#[cfg(feature = "wasmtime")]
use wasmtime::component::{Resource, ResourceTable};

// ── Resource backing data structs ───────────────────────────────────────
// These are the actual data stored in the ResourceTable.
// The `bindgen!` `with` option maps WIT resource types to these structs.

/// Backing data for a `config-view` resource handle.
pub struct ConfigViewData {
    /// Config fields, pre-filtered to the module's declared reads.
    pub fields: HashMap<String, ConfigValueStorage>,
    /// Per-tool child field maps (ADR-0075), each already filtered through the
    /// same declared-read whitelist as `fields`.
    ///
    /// Empty on a child view, which is what makes `for-tool` non-recursive.
    pub tool_fields: std::collections::BTreeMap<u32, HashMap<String, ConfigValueStorage>>,
    /// Per-extruder child field maps (ADR-0075), same whitelisting rule.
    pub extruder_fields: std::collections::BTreeMap<u32, HashMap<String, ConfigValueStorage>>,
    /// Whether this view is a child: `for-tool` / `for-extruder` return `None`.
    pub flat: bool,
    /// Host-computed topology this view was projected from (ADR-0075).
    pub topology: slicer_ir::ConfigTopology,
}

impl ConfigViewData {
    /// Build a root view from `fields` with no child slots attached.
    #[must_use]
    pub fn new(fields: HashMap<String, ConfigValueStorage>) -> Self {
        Self {
            fields,
            tool_fields: std::collections::BTreeMap::new(),
            extruder_fields: std::collections::BTreeMap::new(),
            flat: false,
            topology: slicer_ir::ConfigTopology::default(),
        }
    }

    /// Build a flat child view over `fields`, the shape `for-tool` /
    /// `for-extruder` allocate.
    #[must_use]
    pub fn child(fields: HashMap<String, ConfigValueStorage>) -> Self {
        Self {
            fields,
            tool_fields: std::collections::BTreeMap::new(),
            extruder_fields: std::collections::BTreeMap::new(),
            flat: true,
            topology: slicer_ir::ConfigTopology::default(),
        }
    }
}

/// Reserved custom extrusion-role tag used to preserve PrimeTower through WIT boundaries.
pub const BUILTIN_EXTRUSION_ROLE_PRIME_TOWER_TAG: &str = "slicer.builtin/prime-tower@1";
/// Reserved custom extrusion-role tag used to preserve Skirt through WIT boundaries.
pub const BUILTIN_EXTRUSION_ROLE_SKIRT_TAG: &str = "slicer.builtin/skirt@1";
/// Reserved custom extrusion-role tag used to preserve Brim through WIT boundaries.
pub const BUILTIN_EXTRUSION_ROLE_BRIM_TAG: &str = "slicer.builtin/brim@1";
/// Reserved custom extrusion-role tag used to preserve InternalSolidInfill through
/// WIT boundaries (the WIT `extrusion-role` variant has no dedicated case).
pub const BUILTIN_EXTRUSION_ROLE_INTERNAL_SOLID_TAG: &str =
    "slicer.builtin/internal-solid-infill@1";
/// Reserved custom extrusion-role tag used to preserve `OverhangPerimeter`
/// through WIT boundaries (the WIT `extrusion-role` variant has no dedicated
/// case; ticket 189).
pub const BUILTIN_EXTRUSION_ROLE_OVERHANG_PERIMETER_TAG: &str =
    "slicer.builtin/overhang-perimeter@1";

/// Storage for a single config value on the host side.
#[derive(Debug, Clone)]
pub enum ConfigValueStorage {
    /// Boolean value.
    Bool(bool),
    /// 64-bit integer value.
    Int(i64),
    /// 64-bit float value.
    Float(f64),
    /// String value.
    Str(String),
    /// List of floats.
    FloatList(Vec<f64>),
    /// List of strings.
    StringList(Vec<String>),
    /// Percent value (raw percent number; caller must resolve against a base
    /// via `ConfigView::get_abs_value`, mirroring `slicer_ir::ConfigValue::Percent`).
    Percent(f64),
    /// Float-or-percent value, mirroring `slicer_ir::ConfigValue::FloatOrPercent`.
    FloatOrPercent {
        /// The literal numeric value.
        value: f64,
        /// Whether `value` should be interpreted as a percent of some base.
        is_percent: bool,
    },
}

/// Normalize subnormal `f64` values to `0.0` at the typed-config boundary.
///
/// Mirrors `crates/slicer-runtime/src/config_schema.rs::normalize_subnormal` so that
/// modules calling `config-view.get-float` over the WIT boundary observe the same
/// numeric semantics as values coming from the schema parser. Documented in
/// docs/05_module_sdk.md and exercised by `config_schema_tdd::*subnormal*`.
#[inline]
pub fn normalize_subnormal_boundary(value: f64) -> f64 {
    if value.is_subnormal() {
        0.0
    } else {
        value
    }
}

/// Convert a slicer-ir `ConfigView` into a host-side `ConfigViewData`.
///
/// Maps each `slicer_ir::ConfigValue` variant to its `ConfigValueStorage`
/// counterpart. `ConfigValue::List` is converted to `FloatList` if all
/// elements are `Float`, `StringList` if all are `String`, and falls back
/// to `Str` with a debug representation otherwise.
pub fn config_view_to_data(ir: &slicer_ir::ConfigView) -> ConfigViewData {
    config_view_to_data_inner(ir, false)
}

/// Convert an IR view into resource backing data, optionally as a flat child.
///
/// A root conversion carries the per-tool / per-extruder child maps through,
/// so `config-view.for-tool` has data to hand back. A child conversion drops
/// them: `for-tool` on a child must return `None` (ADR-0075).
fn config_view_to_data_inner(ir: &slicer_ir::ConfigView, flat: bool) -> ConfigViewData {
    let fields: HashMap<String, ConfigValueStorage> = ir
        .iter_entries()
        .map(|(k, v)| (k.to_string(), config_value_to_storage(v)))
        .collect();
    if flat {
        return ConfigViewData::child(fields);
    }
    let project = |view: &slicer_ir::ConfigView| -> HashMap<String, ConfigValueStorage> {
        view.iter_entries()
            .map(|(k, v)| (k.to_string(), config_value_to_storage(v)))
            .collect()
    };
    // Iterate the indices the view actually carries, not `0..count`: the child
    // maps are keyed by tool/extruder index, so a sparse map would otherwise
    // project nothing and `config-view.for-tool` would answer `none` for every
    // tool the view does have (ADR-0075).
    ConfigViewData {
        fields,
        tool_fields: ir
            .tool_view_indices()
            .filter_map(|index| Some((index, project(ir.for_tool(index)?))))
            .collect(),
        extruder_fields: ir
            .extruder_view_indices()
            .filter_map(|index| Some((index, project(ir.for_extruder(index)?))))
            .collect(),
        flat: false,
        topology: ir.topology().clone(),
    }
}

/// Convert a single `slicer_ir::ConfigValue` to host-side `ConfigValueStorage`.
pub fn config_value_to_storage(v: &slicer_ir::ConfigValue) -> ConfigValueStorage {
    match v {
        slicer_ir::ConfigValue::Bool(b) => ConfigValueStorage::Bool(*b),
        slicer_ir::ConfigValue::Int(i) => ConfigValueStorage::Int(*i),
        slicer_ir::ConfigValue::Float(f) => ConfigValueStorage::Float(*f),
        slicer_ir::ConfigValue::String(s) => ConfigValueStorage::Str(s.clone()),
        // Percent-typed values round-trip through the dedicated `Percent` /
        // `FloatOrPercent` `ConfigValueStorage` variants (packet 150), which
        // map to the WIT `percent-val` / `float-or-percent-val` cases in
        // `HostConfigView::get` below. This preserves the percent/absolute
        // distinction end-to-end so a guest module's `get_abs_value` sees a
        // real percent instead of a downgraded string.
        slicer_ir::ConfigValue::Percent(p) => ConfigValueStorage::Percent(*p),
        slicer_ir::ConfigValue::FloatOrPercent { value, is_percent } => {
            ConfigValueStorage::FloatOrPercent {
                value: *value,
                is_percent: *is_percent,
            }
        }
        slicer_ir::ConfigValue::List(items) => {
            // Attempt homogeneous float or string list.
            let all_float = items
                .iter()
                .all(|i| matches!(i, slicer_ir::ConfigValue::Float(_)));
            if all_float {
                return ConfigValueStorage::FloatList(
                    items
                        .iter()
                        .filter_map(|i| match i {
                            slicer_ir::ConfigValue::Float(f) => Some(*f),
                            _ => None,
                        })
                        .collect(),
                );
            }
            // A numeric list is `FloatList` on the wire whatever its elements
            // were spelled as: `1` and `1.0` are two spellings of one number
            // (ticket 131), and `ConfigView::get_float_list` accepts both on the
            // native leg. Without this arm an Int-element list (`filament_map`)
            // crossed as a debug `Str` and `config-view.get-float-list` answered
            // `none` on WASM while the native leg answered `Some` — an AC-9
            // parity break. Subnormals normalize here exactly as the native read
            // normalizes them.
            let all_numeric = items.iter().all(|i| {
                matches!(
                    i,
                    slicer_ir::ConfigValue::Float(_) | slicer_ir::ConfigValue::Int(_)
                )
            });
            if all_numeric {
                return ConfigValueStorage::FloatList(
                    items
                        .iter()
                        .filter_map(|i| match i {
                            slicer_ir::ConfigValue::Float(f) => {
                                Some(if f.is_subnormal() { 0.0 } else { *f })
                            }
                            slicer_ir::ConfigValue::Int(n) => Some(*n as f64),
                            _ => None,
                        })
                        .collect(),
                );
            }
            let all_string = items
                .iter()
                .all(|i| matches!(i, slicer_ir::ConfigValue::String(_)));
            if all_string {
                return ConfigValueStorage::StringList(
                    items
                        .iter()
                        .filter_map(|i| match i {
                            slicer_ir::ConfigValue::String(s) => Some(s.clone()),
                            _ => None,
                        })
                        .collect(),
                );
            }
            // Fallback: debug representation.
            ConfigValueStorage::Str(format!("{items:?}"))
        }
    }
}

/// Backing data for a `slice-region-view` resource handle.
pub struct SliceRegionData {
    /// Object ID this region belongs to.
    pub object_id: String,
    /// Region ID.
    pub region_id: String,
    /// Slice polygons (bindgen ExPolygon type).
    pub polygons: Vec<layer_perimeters::slicer::types::geometry::ExPolygon>,
    /// Infill areas.
    pub infill_areas: Vec<layer_perimeters::slicer::types::geometry::ExPolygon>,
    /// Layer height at this Z.
    pub effective_layer_height: f32,
    /// Z height.
    pub z: f32,
    /// Whether this region has non-planar surfaces.
    pub has_nonplanar: bool,
    /// Boundary paint data.
    pub segment_annotations:
        Vec<layer_perimeters::slicer::ir_handles::ir_handles::SegmentAnnotationsEntry>,
    /// Ordered (paint-semantic-name, value) pairs identifying this region's
    /// paint variant. Carries the painted FuzzySkin signal to the guest's
    /// `variant-chain()` accessor (D14: keeps FuzzySkin off segment_annotations).
    pub variant_chain: Vec<(
        String,
        layer_perimeters::slicer::ir_handles::ir_handles::PaintValue,
    )>,
    /// True when this region is support-eligible (from SurfaceClassificationIR).
    pub needs_support: bool,
    /// Minimum top-shell depth (0 = exposed) from PrePass::ShellClassification.
    pub top_shell_index: Option<u8>,
    /// Minimum bottom-shell depth (0 = exposed) from PrePass::ShellClassification.
    pub bottom_shell_index: Option<u8>,
    /// Polygon-precise top solid fill from shrinking-shadow projection.
    pub top_solid_fill: Vec<layer_perimeters::slicer::types::geometry::ExPolygon>,
    /// Full-width exposed top surface polygons (stTop) before wall-inset
    /// fill partitioning.
    pub top_surface_polygons: Vec<layer_perimeters::slicer::types::geometry::ExPolygon>,
    /// Polygon-precise bottom solid fill from shrinking-shadow projection.
    pub bottom_solid_fill: Vec<layer_perimeters::slicer::types::geometry::ExPolygon>,
    /// Full-width exposed bottom surface polygons (stBottom) before wall-inset
    /// fill partitioning.
    pub bottom_surface_polygons: Vec<layer_perimeters::slicer::types::geometry::ExPolygon>,
    /// Polygon-precise internal solid fill.
    pub internal_solid_fill: Vec<layer_perimeters::slicer::types::geometry::ExPolygon>,
    /// True when this region is classified as a bridge region.
    pub is_bridge: bool,
    /// Per-layer expanded bridge polygons (empty if not a bridge region).
    pub bridge_areas: Vec<layer_perimeters::slicer::types::geometry::ExPolygon>,
    /// Per-layer internal (over-sparse-infill) bridge polygons.
    pub internal_bridge_areas: Vec<layer_perimeters::slicer::types::geometry::ExPolygon>,
    /// Bridge line direction (degrees) per `internal_bridge_areas` polygon,
    /// index-aligned. Empty = fall back to `bridge_orientation_deg`.
    pub internal_bridge_angles_deg: Vec<f32>,
    /// Best bridge direction across all valid bridge regions (degrees).
    pub bridge_orientation_deg: f32,
    /// Sparse-only infill polygon after host-side fill partition.
    /// Populated by `sync_perimeter_infill_areas_into_slice` at `Layer::Perimeters`
    /// commit; empty before that hook runs.
    pub sparse_infill_area: Vec<layer_perimeters::slicer::types::geometry::ExPolygon>,
    /// Summed height (mm) of a combined sparse-infill group on this layer.
    pub sparse_infill_height_mm: Option<f32>,
    /// Thick combined sparse-infill intersection polygons.
    pub combined_sparse_infill_areas: Vec<layer_perimeters::slicer::types::geometry::ExPolygon>,
    /// Cleared sparse zones excluded from sparse emission.
    pub sparse_infill_void_areas: Vec<layer_perimeters::slicer::types::geometry::ExPolygon>,
    /// Raft-substrate fill polygons (packet 240a). Non-empty only on layers
    /// inside the positive-offset raft band.
    pub raft_fill: Vec<layer_perimeters::slicer::types::geometry::ExPolygon>,
    /// Fill-role claim IDs held by the module that produced this region.
    pub held_claims: Vec<String>,
    /// Overhang area polygons for this region, clipped exactly to the region
    /// footprint. Populated from `SurfaceClassificationIR.overhang_areas` at
    /// this region's global layer index (ticket 142; previously flattened from
    /// the quartile bands).
    pub overhang_areas: Vec<layer_perimeters::slicer::types::geometry::ExPolygon>,
    /// Producer-resolved band width (mm) behind the overhang-quartile
    /// thresholds. `0.0` when no width was resolved.
    pub overhang_band_width_mm: f32,
    /// Quartile-banded overhang polygons for this region's layer, pre-filtered to
    /// overlap the region (packet 107). Mirrors `overhang_areas` but preserves the
    /// per-quartile grouping for callers that need severity-aware handling.
    pub overhang_quartile_polygons:
        Vec<layer_perimeters::slicer::ir_handles::ir_handles::QuartileBand>,
    /// Previous-layer boundary contours for this region, pre-filtered to
    /// overlap and clipped against the region polygons.
    pub prev_layer_boundary: Vec<layer_perimeters::slicer::types::geometry::ExPolygon>,
    /// Surface group resolved from SurfaceClassificationIR. None when no group applies.
    pub surface_group: Option<layer_perimeters::slicer::ir_handles::ir_handles::SurfaceGroup>,
}

/// Backing data for a `perimeter-region-view` resource handle.
pub struct PerimeterRegionData {
    /// Object ID.
    pub object_id: String,
    /// Region ID.
    pub region_id: String,
    /// Wall loops.
    pub wall_loops: Vec<layer_perimeters::slicer::ir_handles::ir_handles::WallLoopView>,
    /// Infill areas after perimeter inset.
    pub infill_areas: Vec<layer_perimeters::slicer::types::geometry::ExPolygon>,
    /// Resolved seam position (populated from PerimeterIR after seam-placer runs).
    pub resolved_seam: Option<(Point3, u32)>,
    /// Seam candidates pushed by the `Layer::Perimeters` guest for this region
    /// (populated from `PerimeterIR.regions[].seam_candidates`). Read by
    /// `Layer::PerimetersPostProcess` consumers via the `seam-candidates`
    /// WIT accessor.
    pub seam_candidates: Vec<(Point3, f32)>,
    /// Partitioned sparse-infill polygons copied from the matching `SliceIR`
    /// region at dispatch time (ADR-0028 Change 2). Empty for stages that do
    /// not populate the partitioned view (only `Layer::InfillPostProcess`
    /// does today).
    pub sparse_infill_area: Vec<layer_perimeters::slicer::types::geometry::ExPolygon>,
    /// Partitioned top-solid fill polygons (see `sparse_infill_area`).
    pub top_solid_fill: Vec<layer_perimeters::slicer::types::geometry::ExPolygon>,
    /// Partitioned bottom-solid fill polygons (see `sparse_infill_area`).
    pub bottom_solid_fill: Vec<layer_perimeters::slicer::types::geometry::ExPolygon>,
    /// Partitioned internal-solid fill polygons (converted sparse islands; see
    /// `sparse_infill_area`).
    pub internal_solid_fill: Vec<layer_perimeters::slicer::types::geometry::ExPolygon>,
    /// Partitioned bridge polygons (see `sparse_infill_area`).
    pub bridge_areas: Vec<layer_perimeters::slicer::types::geometry::ExPolygon>,
    /// Raft-substrate fill polygons mirrored from the matching `SliceIR`
    /// region at dispatch time (packet 240a).
    pub raft_fill: Vec<layer_perimeters::slicer::types::geometry::ExPolygon>,
    /// Layer Z (mm) for this region: the matching `SliceIR.z`. `SlicedRegion`
    /// carries no `z`, so the dispatch threads the current layer's value in.
    pub z: f32,
    /// Canonical `flow.height()` for the matching `SlicedRegion`.
    pub effective_layer_height: f32,
    /// Top shell depth from the matching `SlicedRegion` (`None` = absent).
    pub top_shell_index: Option<u8>,
    /// Bottom shell depth from the matching `SlicedRegion` (`None` = absent).
    pub bottom_shell_index: Option<u8>,
    /// Host-computed tool index (ADR-0028 §Amendment): variant-chain material
    /// tool → `RegionMapIR` `extensions["extruder"]` → 0. Pinned in
    /// `crate::dispatch::resolve_region_tool_index`.
    pub tool_index: u32,
    /// `None` = this region owns its walls; `Some(base)` = this region is a
    /// virtual paint-variant sharing the base region's wall geometry
    /// (ADR-0028 §Amendment 2026-07-01).
    pub wall_source_region_id: Option<String>,
    /// Ordered (paint-semantic-name, value) pairs identifying this region's
    /// paint variant — part of the full region identity a guest forwards via
    /// `set-current-origin` / `begin_region`. Empty for the legacy
    /// single-variant flow.
    pub variant_chain: Vec<(
        String,
        layer_perimeters::slicer::ir_handles::ir_handles::PaintValue,
    )>,
}

/// Backing data for an `infill-output-builder` resource handle.
/// Actual output state is collected on the `HostExecutionContext` directly.
pub struct InfillOutputBuilderData;

/// Backing data for a `perimeter-output-builder` resource handle.
pub struct PerimeterOutputBuilderData;

/// Backing data for a `gcode-output-builder` resource handle.
pub struct GcodeOutputBuilderData;

/// Backing data for a `layer-collection-builder` resource handle.
///
/// Carries a per-call snapshot of the host-staged
/// `LayerCollectionIR.ordered_entities`, projected to
/// [`crate::dispatch::OrderedEntityView`] by
/// [`crate::dispatch::project_ordered_entities`] at
/// `push_layer_collection_builder` time. The snapshot is what
/// `HostLayerCollectionBuilder::get_ordered_entities` returns — repeated
/// reads from the same call hit this snapshot rather than the live arena.
///
/// The actual proposal (a permutation of `LayerCollectionIR.ordered_entities`
/// plus per-entity reversal flags) is stored on
/// `HostExecutionContext::layer_collection_proposal`.
pub struct LayerCollectionBuilderData {
    /// Snapshot of the host-staged `LayerCollectionIR.ordered_entities`
    /// captured at `push_layer_collection_builder` time.
    pub ordered_entities: Vec<crate::dispatch::OrderedEntityView>,
}

/// Global test-instrumentation counter incremented every time
/// `HostLayerCollectionBuilder::get_ordered_entities` is invoked. The
/// per-context `host_get_ordered_entities_call_count` field is reset by
/// `push_layer_collection_builder` so it cannot be observed from a host
/// integration test that runs `execute_per_layer` (the post-call context is
/// consumed internally). This static is the cross-call observation point used
/// by `macro_drain_invokes_host_get_ordered_entities_exactly_once`. Tests
/// MUST `.store(0, Ordering::SeqCst)` before exercising a layer call.
#[doc(hidden)]
pub static HOST_GET_ORDERED_ENTITIES_TOTAL_CALLS: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(0);

/// Backing data for a `support-output-builder` resource handle.
pub struct SupportOutputBuilderData;

/// Backing data for a `paint-region-layer-view` resource handle.
#[derive(Default)]
pub struct PaintRegionLayerData {
    /// Layer index.
    pub layer_index: u32,
    /// Regions by semantic key string.
    pub regions_by_semantic:
        HashMap<String, Vec<layer_perimeters::slicer::ir_handles::ir_handles::SemanticRegion>>,
    /// Custom regions by module ID.
    pub custom_regions:
        HashMap<String, Vec<layer_perimeters::slicer::ir_handles::ir_handles::SemanticRegion>>,
    /// Whether this layer belongs to the positive-offset raft band, copied
    /// from `GlobalLayer.is_raft`.
    pub is_raft: bool,
}

/// Backing data for a `support-query-view` resource handle
/// (`slicer:support-queries/support-queries@1.0.0`). Holds the structural
/// support reads relocated out of `paint-region-layer-view`, keyed by the
/// FULL origin `(object_id, region_id, variant_chain)` — the chain is an
/// ordered `(paint_semantic_name, value)` list and empty is an exact
/// identity for a genuinely chain-less source, never a wildcard.
#[derive(Default)]
pub struct SupportQueryViewData {
    /// Legacy segment carrier retained empty; structural plans use view
    /// entries (packet layer-module-preparation_01, W7a).
    pub support_plan_segments: HashMap<
        (String, String, Vec<(String, slicer_ir::PaintValue)>),
        Vec<Vec<layer_perimeters::slicer::types::geometry::Point3WithWidth>>,
    >,
    /// Structural support plan entries keyed by full origin, stored as raw
    /// `slicer_ir::SupportPlanEntry` records and projected to the per-world
    /// bindgen-generated `support-plan-entry-view` records on read.
    pub support_plan_entries: HashMap<
        (String, String, Vec<(String, slicer_ir::PaintValue)>),
        Vec<slicer_ir::SupportPlanEntry>,
    >,
    /// Configuration-only raft plan projected from `SupportPlanIR.raft_plan`.
    /// Layer-independent — unlike `support_plan_entries` this carries no
    /// per-layer filter, so every layer sees the same value.
    pub raft_plan: Option<slicer_ir::RaftPlan>,
}

// ── Bindgen: Per-stage worlds ──────────────────────────────────────────

#[allow(missing_docs)]
pub mod layer_perimeters {
    #[cfg(feature = "wasmtime")]
    wasmtime::component::bindgen!({
        path: "../slicer-schema/wit",
        world: "slicer:layer-perimeters/perimeters-module",
        imports: {
            default: trappable,
        },
        // Canonical definer: this mod is the type-identity root for the
        // shared dep interfaces AND the concrete resource backing structs
        // (ADR-0002 / packet 75). The five dep-interface aliases cannot
        // be expressed inside this mod (bindgen rejects self-references)
        // — every other stage world aliases this mod's generated types
        // via its own `with:` block. All 10 concrete resource
        // backing-struct bindings are listed here so the host's
        // `impl HostX for HostExecutionContext` block matches the
        // bindgen-generated trait signatures. The `interfaces not
        // referenced in target world` notice bindgen emits for the
        // resource keys this world does not consume is expected —
        // the resource types are still generated and aliased into the
        // other stage worlds via the shared `slicer:ir-handles/ir-handles`
        // and `slicer:config/config-types` interfaces.
        with: {
            "slicer:config/config-types.config-view": super::ConfigViewData,
            "slicer:ir-handles/ir-handles@2.0.0.slice-region-view": super::SliceRegionData,
            "slicer:ir-handles/ir-handles@2.0.0.perimeter-region-view": super::PerimeterRegionData,
            "slicer:ir-handles/ir-handles@2.0.0.infill-output-builder": super::InfillOutputBuilderData,
            "slicer:ir-handles/ir-handles@2.0.0.perimeter-output-builder": super::PerimeterOutputBuilderData,
            "slicer:ir-handles/ir-handles@2.0.0.gcode-output-builder": super::GcodeOutputBuilderData,
            "slicer:ir-handles/ir-handles@2.0.0.layer-collection-builder": super::LayerCollectionBuilderData,
            "slicer:ir-handles/ir-handles@2.0.0.support-output-builder": super::SupportOutputBuilderData,
            "slicer:ir-handles/ir-handles@2.0.0.paint-region-layer-view": super::PaintRegionLayerData,
        },
    });
    #[cfg(not(feature = "wasmtime"))]
    wit_bindgen::generate!({
        path: "../slicer-schema/wit",
        world: "slicer:layer-perimeters/perimeters-module",
        // Canonical definer: this mod is the type-identity root for the
        // shared dep interfaces AND the concrete resource backing structs
        // (ADR-0002 / packet 75). The five dep-interface aliases cannot
        // be expressed inside this mod (bindgen rejects self-references)
        // — every other stage world aliases this mod's generated types
        // via its own `with:` block. All 10 concrete resource
        // backing-struct bindings are listed here so the host's
        // `impl HostX for HostExecutionContext` block matches the
        // bindgen-generated trait signatures. The `interfaces not
        // referenced in target world` notice bindgen emits for the
        // resource keys this world does not consume is expected —
        // the resource types are still generated and aliased into the
        // other stage worlds via the shared `slicer:ir-handles/ir-handles`
        // and `slicer:config/config-types` interfaces.
        generate_all,
    });
    #[cfg(feature = "wasmtime")]
    pub use self::PerimetersModule as LayerModule;
}

#[allow(missing_docs)]
pub mod layer_perimeters_postprocess {
    #[cfg(feature = "wasmtime")]
    wasmtime::component::bindgen!({
        path: "../slicer-schema/wit",
        world: "slicer:layer-perimeters-postprocess/perimeters-postprocess-module",
        imports: {
            default: trappable,
        },
        with: {
            "slicer:types/geometry": super::layer_perimeters::slicer::types::geometry,
            "slicer:config/config-types": super::layer_perimeters::slicer::config::config_types,
            "slicer:common/host-services": super::layer_perimeters::slicer::common::host_services,
            "slicer:common/profiling": super::layer_perimeters::slicer::common::profiling,
            "slicer:common/module-errors": super::layer_perimeters::slicer::common::module_errors,
            "slicer:ir-handles/ir-handles@2.0.0": super::layer_perimeters::slicer::ir_handles::ir_handles,
        },
    });
    #[cfg(not(feature = "wasmtime"))]
    wit_bindgen::generate!({
        path: "../slicer-schema/wit",
        world: "slicer:layer-perimeters-postprocess/perimeters-postprocess-module",
        with: {
            "slicer:types/geometry": super::layer_perimeters::slicer::types::geometry,
            "slicer:config/config-types": super::layer_perimeters::slicer::config::config_types,
            "slicer:common/host-services": super::layer_perimeters::slicer::common::host_services,
            "slicer:common/profiling": super::layer_perimeters::slicer::common::profiling,
            "slicer:common/module-errors": super::layer_perimeters::slicer::common::module_errors,
            "slicer:ir-handles/ir-handles@2.0.0": super::layer_perimeters::slicer::ir_handles::ir_handles,
        },
        generate_all,
    });
    #[cfg(feature = "wasmtime")]
    pub use self::PerimetersPostprocessModule as LayerModule;
}

#[allow(missing_docs)]
pub mod layer_infill {
    #[cfg(feature = "wasmtime")]
    wasmtime::component::bindgen!({
        path: "../slicer-schema/wit",
        world: "slicer:layer-infill/infill-module",
        imports: {
            default: trappable,
        },
        with: {
            "slicer:types/geometry": super::layer_perimeters::slicer::types::geometry,
            "slicer:config/config-types": super::layer_perimeters::slicer::config::config_types,
            "slicer:common/host-services": super::layer_perimeters::slicer::common::host_services,
            "slicer:common/profiling": super::layer_perimeters::slicer::common::profiling,
            "slicer:common/module-errors": super::layer_perimeters::slicer::common::module_errors,
            "slicer:ir-handles/ir-handles@2.0.0": super::layer_perimeters::slicer::ir_handles::ir_handles,
            // Specialist query-view resources imported by this world; the
            // record types (`support-plan-entry-view` etc.) are generated
            // locally per world, only the resource backing structs are
            // shared (packet layer-module-preparation_01, W7a).
            "slicer:support-queries/support-queries@1.0.0.support-query-view":
                super::SupportQueryViewData,
        },
    });
    #[cfg(not(feature = "wasmtime"))]
    wit_bindgen::generate!({
        path: "../slicer-schema/wit",
        world: "slicer:layer-infill/infill-module",
        with: {
            "slicer:types/geometry": super::layer_perimeters::slicer::types::geometry,
            "slicer:config/config-types": super::layer_perimeters::slicer::config::config_types,
            "slicer:common/host-services": super::layer_perimeters::slicer::common::host_services,
            "slicer:common/profiling": super::layer_perimeters::slicer::common::profiling,
            "slicer:common/module-errors": super::layer_perimeters::slicer::common::module_errors,
            "slicer:ir-handles/ir-handles@2.0.0": super::layer_perimeters::slicer::ir_handles::ir_handles,
            // Specialist query-view resources imported by this world; the
            // record types (`support-plan-entry-view` etc.) are generated
            // locally per world, only the resource backing structs are
            // shared (packet layer-module-preparation_01, W7a).
        },
        generate_all,
    });
    #[cfg(feature = "wasmtime")]
    pub use self::InfillModule as LayerModule;
}

#[allow(missing_docs)]
pub mod layer_infill_postprocess {
    #[cfg(feature = "wasmtime")]
    wasmtime::component::bindgen!({
        path: "../slicer-schema/wit",
        world: "slicer:layer-infill-postprocess/infill-postprocess-module",
        imports: {
            default: trappable,
        },
        with: {
            "slicer:types/geometry": super::layer_perimeters::slicer::types::geometry,
            "slicer:config/config-types": super::layer_perimeters::slicer::config::config_types,
            "slicer:common/host-services": super::layer_perimeters::slicer::common::host_services,
            "slicer:common/profiling": super::layer_perimeters::slicer::common::profiling,
            "slicer:common/module-errors": super::layer_perimeters::slicer::common::module_errors,
            "slicer:ir-handles/ir-handles@2.0.0": super::layer_perimeters::slicer::ir_handles::ir_handles,
        },
    });
    #[cfg(not(feature = "wasmtime"))]
    wit_bindgen::generate!({
        path: "../slicer-schema/wit",
        world: "slicer:layer-infill-postprocess/infill-postprocess-module",
        with: {
            "slicer:types/geometry": super::layer_perimeters::slicer::types::geometry,
            "slicer:config/config-types": super::layer_perimeters::slicer::config::config_types,
            "slicer:common/host-services": super::layer_perimeters::slicer::common::host_services,
            "slicer:common/profiling": super::layer_perimeters::slicer::common::profiling,
            "slicer:common/module-errors": super::layer_perimeters::slicer::common::module_errors,
            "slicer:ir-handles/ir-handles@2.0.0": super::layer_perimeters::slicer::ir_handles::ir_handles,
        },
        generate_all,
    });
    #[cfg(feature = "wasmtime")]
    pub use self::InfillPostprocessModule as LayerModule;
}

#[allow(missing_docs)]
pub mod layer_support {
    #[cfg(feature = "wasmtime")]
    wasmtime::component::bindgen!({
        path: "../slicer-schema/wit",
        world: "slicer:layer-support/support-module",
        imports: {
            default: trappable,
        },
        with: {
            "slicer:types/geometry": super::layer_perimeters::slicer::types::geometry,
            "slicer:config/config-types": super::layer_perimeters::slicer::config::config_types,
            "slicer:common/host-services": super::layer_perimeters::slicer::common::host_services,
            "slicer:common/profiling": super::layer_perimeters::slicer::common::profiling,
            "slicer:common/module-errors": super::layer_perimeters::slicer::common::module_errors,
            "slicer:ir-handles/ir-handles@2.0.0": super::layer_perimeters::slicer::ir_handles::ir_handles,
            // Specialist support-query resource imported by this world
            // (packet layer-module-preparation_01, W7a).
            "slicer:support-queries/support-queries@1.0.0.support-query-view":
                super::SupportQueryViewData,
        },
    });
    #[cfg(not(feature = "wasmtime"))]
    wit_bindgen::generate!({
        path: "../slicer-schema/wit",
        world: "slicer:layer-support/support-module",
        with: {
            "slicer:types/geometry": super::layer_perimeters::slicer::types::geometry,
            "slicer:config/config-types": super::layer_perimeters::slicer::config::config_types,
            "slicer:common/host-services": super::layer_perimeters::slicer::common::host_services,
            "slicer:common/profiling": super::layer_perimeters::slicer::common::profiling,
            "slicer:common/module-errors": super::layer_perimeters::slicer::common::module_errors,
            "slicer:ir-handles/ir-handles@2.0.0": super::layer_perimeters::slicer::ir_handles::ir_handles,
            // Specialist support-query resource imported by this world
            // (packet layer-module-preparation_01, W7a).
        },
        generate_all,
    });
    #[cfg(feature = "wasmtime")]
    pub use self::SupportModule as LayerModule;
}

#[allow(missing_docs)]
pub mod layer_anchored_events {
    #[cfg(feature = "wasmtime")]
    wasmtime::component::bindgen!({
        path: "../slicer-schema/wit",
        world: "slicer:layer-anchored-events/anchored-events-module",
        imports: {
            default: trappable,
        },
        with: {
            "slicer:types/geometry": super::layer_perimeters::slicer::types::geometry,
            "slicer:config/config-types": super::layer_perimeters::slicer::config::config_types,
            "slicer:common/host-services": super::layer_perimeters::slicer::common::host_services,
            "slicer:common/profiling": super::layer_perimeters::slicer::common::profiling,
            "slicer:common/module-errors": super::layer_perimeters::slicer::common::module_errors,
            "slicer:ir-handles/ir-handles@2.0.0": super::layer_perimeters::slicer::ir_handles::ir_handles,
        },
    });
    #[cfg(not(feature = "wasmtime"))]
    wit_bindgen::generate!({
        path: "../slicer-schema/wit",
        world: "slicer:layer-anchored-events/anchored-events-module",
        with: {
            "slicer:types/geometry": super::layer_perimeters::slicer::types::geometry,
            "slicer:config/config-types": super::layer_perimeters::slicer::config::config_types,
            "slicer:common/host-services": super::layer_perimeters::slicer::common::host_services,
            "slicer:common/profiling": super::layer_perimeters::slicer::common::profiling,
            "slicer:common/module-errors": super::layer_perimeters::slicer::common::module_errors,
            "slicer:ir-handles/ir-handles@2.0.0": super::layer_perimeters::slicer::ir_handles::ir_handles,
        },
        generate_all,
    });
    #[cfg(feature = "wasmtime")]
    pub use self::AnchoredEventsModule as LayerModule;
}

#[allow(missing_docs)]
pub mod layer_support_postprocess {
    #[cfg(feature = "wasmtime")]
    wasmtime::component::bindgen!({
        path: "../slicer-schema/wit",
        world: "slicer:layer-support-postprocess/support-postprocess-module",
        imports: {
            default: trappable,
        },
        with: {
            "slicer:types/geometry": super::layer_perimeters::slicer::types::geometry,
            "slicer:config/config-types": super::layer_perimeters::slicer::config::config_types,
            "slicer:common/host-services": super::layer_perimeters::slicer::common::host_services,
            "slicer:common/profiling": super::layer_perimeters::slicer::common::profiling,
            "slicer:common/module-errors": super::layer_perimeters::slicer::common::module_errors,
            "slicer:ir-handles/ir-handles@2.0.0": super::layer_perimeters::slicer::ir_handles::ir_handles,
            "slicer:support-queries/support-queries@1.0.0.support-query-view":
                super::SupportQueryViewData,
        },
    });
    #[cfg(not(feature = "wasmtime"))]
    wit_bindgen::generate!({
        path: "../slicer-schema/wit",
        world: "slicer:layer-support-postprocess/support-postprocess-module",
        with: {
            "slicer:types/geometry": super::layer_perimeters::slicer::types::geometry,
            "slicer:config/config-types": super::layer_perimeters::slicer::config::config_types,
            "slicer:common/host-services": super::layer_perimeters::slicer::common::host_services,
            "slicer:common/profiling": super::layer_perimeters::slicer::common::profiling,
            "slicer:common/module-errors": super::layer_perimeters::slicer::common::module_errors,
            "slicer:ir-handles/ir-handles@2.0.0": super::layer_perimeters::slicer::ir_handles::ir_handles,        },
        generate_all,
    });
    #[cfg(feature = "wasmtime")]
    pub use self::SupportPostprocessModule as LayerModule;
}

#[allow(missing_docs)]
pub mod layer_path_optimization {
    #[cfg(feature = "wasmtime")]
    wasmtime::component::bindgen!({
        path: "../slicer-schema/wit",
        world: "slicer:layer-path-optimization/path-optimization-module",
        imports: {
            default: trappable,
        },
        with: {
            "slicer:types/geometry": super::layer_perimeters::slicer::types::geometry,
            "slicer:config/config-types": super::layer_perimeters::slicer::config::config_types,
            "slicer:common/host-services": super::layer_perimeters::slicer::common::host_services,
            "slicer:common/profiling": super::layer_perimeters::slicer::common::profiling,
            "slicer:common/module-errors": super::layer_perimeters::slicer::common::module_errors,
            "slicer:ir-handles/ir-handles@2.0.0": super::layer_perimeters::slicer::ir_handles::ir_handles,
        },
    });
    #[cfg(not(feature = "wasmtime"))]
    wit_bindgen::generate!({
        path: "../slicer-schema/wit",
        world: "slicer:layer-path-optimization/path-optimization-module",
        with: {
            "slicer:types/geometry": super::layer_perimeters::slicer::types::geometry,
            "slicer:config/config-types": super::layer_perimeters::slicer::config::config_types,
            "slicer:common/host-services": super::layer_perimeters::slicer::common::host_services,
            "slicer:common/profiling": super::layer_perimeters::slicer::common::profiling,
            "slicer:common/module-errors": super::layer_perimeters::slicer::common::module_errors,
            "slicer:ir-handles/ir-handles@2.0.0": super::layer_perimeters::slicer::ir_handles::ir_handles,
        },
        generate_all,
    });
    #[cfg(feature = "wasmtime")]
    pub use self::PathOptimizationModule as LayerModule;
}

#[allow(missing_docs)]
pub mod prepass_mesh_analysis {
    #[cfg(feature = "wasmtime")]
    wasmtime::component::bindgen!({
        path: "../slicer-schema/wit",
        world: "slicer:prepass-mesh-analysis/mesh-analysis-module",
        imports: {
            default: trappable,
        },
        with: {
            "slicer:types/geometry": super::layer_perimeters::slicer::types::geometry,
            "slicer:config/config-types": super::layer_perimeters::slicer::config::config_types,
            "slicer:common/host-services": super::layer_perimeters::slicer::common::host_services,
            "slicer:common/profiling": super::layer_perimeters::slicer::common::profiling,
            "slicer:common/module-errors": super::layer_perimeters::slicer::common::module_errors,
            "slicer:ir-handles/ir-handles@2.0.0": super::layer_perimeters::slicer::ir_handles::ir_handles,
        },
    });
    #[cfg(not(feature = "wasmtime"))]
    wit_bindgen::generate!({
        path: "../slicer-schema/wit",
        world: "slicer:prepass-mesh-analysis/mesh-analysis-module",
        with: {
            "slicer:types/geometry": super::layer_perimeters::slicer::types::geometry,
            "slicer:config/config-types": super::layer_perimeters::slicer::config::config_types,
            "slicer:common/host-services": super::layer_perimeters::slicer::common::host_services,
            "slicer:common/profiling": super::layer_perimeters::slicer::common::profiling,
            "slicer:common/module-errors": super::layer_perimeters::slicer::common::module_errors,
            "slicer:ir-handles/ir-handles@2.0.0": super::layer_perimeters::slicer::ir_handles::ir_handles,
        },
        generate_all,
    });
    #[cfg(feature = "wasmtime")]
    pub use self::slicer::prepass_mesh_analysis::mesh_analysis_types::{
        FacetAnnotation, FacetClass, HostMeshAnalysisOutput, MeshAnalysisOutput,
        SurfaceGroupProposal,
    };
    #[cfg(not(feature = "wasmtime"))]
    pub use self::slicer::prepass_mesh_analysis::mesh_analysis_types::{
        FacetAnnotation, FacetClass, MeshAnalysisOutput, SurfaceGroupProposal,
    };
    #[cfg(feature = "wasmtime")]
    pub use self::MeshAnalysisModule as PrepassModule;
}

#[allow(missing_docs)]
pub mod prepass_layer_planning {
    #[cfg(feature = "wasmtime")]
    wasmtime::component::bindgen!({
        path: "../slicer-schema/wit",
        world: "slicer:prepass-layer-planning/layer-planning-module",
        imports: {
            default: trappable,
        },
        with: {
            "slicer:types/geometry": super::layer_perimeters::slicer::types::geometry,
            "slicer:config/config-types": super::layer_perimeters::slicer::config::config_types,
            "slicer:common/host-services": super::layer_perimeters::slicer::common::host_services,
            "slicer:common/profiling": super::layer_perimeters::slicer::common::profiling,
            "slicer:common/module-errors": super::layer_perimeters::slicer::common::module_errors,
            "slicer:ir-handles/ir-handles@2.0.0": super::layer_perimeters::slicer::ir_handles::ir_handles,
        },
    });
    #[cfg(not(feature = "wasmtime"))]
    wit_bindgen::generate!({
        path: "../slicer-schema/wit",
        world: "slicer:prepass-layer-planning/layer-planning-module",
        with: {
            "slicer:types/geometry": super::layer_perimeters::slicer::types::geometry,
            "slicer:config/config-types": super::layer_perimeters::slicer::config::config_types,
            "slicer:common/host-services": super::layer_perimeters::slicer::common::host_services,
            "slicer:common/profiling": super::layer_perimeters::slicer::common::profiling,
            "slicer:common/module-errors": super::layer_perimeters::slicer::common::module_errors,
            "slicer:ir-handles/ir-handles@2.0.0": super::layer_perimeters::slicer::ir_handles::ir_handles,
        },
        generate_all,
    });
    #[cfg(feature = "wasmtime")]
    pub use self::slicer::prepass_layer_planning::layer_planning_types::{
        HostLayerPlanOutput, LayerPlanOutput, LayerProposal,
    };
    #[cfg(not(feature = "wasmtime"))]
    pub use self::slicer::prepass_layer_planning::layer_planning_types::{
        LayerPlanOutput, LayerProposal,
    };
    #[cfg(feature = "wasmtime")]
    pub use self::LayerPlanningModule as PrepassModule;
}

#[allow(missing_docs)]
pub mod prepass_seam_planning {
    #[cfg(feature = "wasmtime")]
    wasmtime::component::bindgen!({
        path: "../slicer-schema/wit",
        world: "slicer:prepass-seam-planning/seam-planning-module",
        imports: {
            default: trappable,
        },
        with: {
            "slicer:types/geometry": super::layer_perimeters::slicer::types::geometry,
            "slicer:config/config-types": super::layer_perimeters::slicer::config::config_types,
            "slicer:common/host-services": super::layer_perimeters::slicer::common::host_services,
            "slicer:common/profiling": super::layer_perimeters::slicer::common::profiling,
            "slicer:common/module-errors": super::layer_perimeters::slicer::common::module_errors,
            "slicer:ir-handles/ir-handles@2.0.0": super::layer_perimeters::slicer::ir_handles::ir_handles,
        },
    });
    #[cfg(not(feature = "wasmtime"))]
    wit_bindgen::generate!({
        path: "../slicer-schema/wit",
        world: "slicer:prepass-seam-planning/seam-planning-module",
        with: {
            "slicer:types/geometry": super::layer_perimeters::slicer::types::geometry,
            "slicer:config/config-types": super::layer_perimeters::slicer::config::config_types,
            "slicer:common/host-services": super::layer_perimeters::slicer::common::host_services,
            "slicer:common/profiling": super::layer_perimeters::slicer::common::profiling,
            "slicer:common/module-errors": super::layer_perimeters::slicer::common::module_errors,
            "slicer:ir-handles/ir-handles@2.0.0": super::layer_perimeters::slicer::ir_handles::ir_handles,
        },
        generate_all,
    });
    #[cfg(feature = "wasmtime")]
    pub use self::slicer::prepass_seam_planning::seam_planning_types::{
        HostSeamPlanningOutput, HostSeamPlanningView, SeamPlanEntry, SeamPlanningOutput,
        SeamPlanningRegionInput, SeamPlanningView,
    };
    #[cfg(not(feature = "wasmtime"))]
    pub use self::slicer::prepass_seam_planning::seam_planning_types::{
        SeamPlanEntry, SeamPlanningOutput, SeamPlanningRegionInput, SeamPlanningView,
    };
    pub use self::slicer::prepass_types::prepass_types::{
        MeshObjectView, PaintLayerView, PaintStrokeView, PaintValueView,
    };
    #[cfg(feature = "wasmtime")]
    pub use self::SeamPlanningModule as PrepassModule;
}

/// Shared world for `PrePass::SliceTransform` and `PrePass::SlicePostProcess`
/// (packet 60, D6): both stage ids instantiate this one binding.
#[allow(missing_docs)]
pub mod prepass_slice_postprocess {
    #[cfg(feature = "wasmtime")]
    wasmtime::component::bindgen!({
        path: "../slicer-schema/wit",
        world: "slicer:prepass-slice-postprocess/slice-postprocess-module",
        imports: {
            default: trappable,
        },
        with: {
            "slicer:types/geometry": super::layer_perimeters::slicer::types::geometry,
            "slicer:config/config-types": super::layer_perimeters::slicer::config::config_types,
            "slicer:common/host-services": super::layer_perimeters::slicer::common::host_services,
            "slicer:common/profiling": super::layer_perimeters::slicer::common::profiling,
            "slicer:common/module-errors": super::layer_perimeters::slicer::common::module_errors,
            "slicer:ir-handles/ir-handles@2.0.0": super::layer_perimeters::slicer::ir_handles::ir_handles,
            "slicer:prepass-types/prepass-types": super::prepass_seam_planning::slicer::prepass_types::prepass_types,
        },
    });
    #[cfg(not(feature = "wasmtime"))]
    wit_bindgen::generate!({
        path: "../slicer-schema/wit",
        world: "slicer:prepass-slice-postprocess/slice-postprocess-module",
        with: {
            "slicer:types/geometry": super::layer_perimeters::slicer::types::geometry,
            "slicer:config/config-types": super::layer_perimeters::slicer::config::config_types,
            "slicer:common/host-services": super::layer_perimeters::slicer::common::host_services,
            "slicer:common/profiling": super::layer_perimeters::slicer::common::profiling,
            "slicer:common/module-errors": super::layer_perimeters::slicer::common::module_errors,
            "slicer:ir-handles/ir-handles@2.0.0": super::layer_perimeters::slicer::ir_handles::ir_handles,
            "slicer:prepass-types/prepass-types": super::prepass_seam_planning::slicer::prepass_types::prepass_types,
        },
        generate_all,
    });
    #[cfg(feature = "wasmtime")]
    pub use self::slicer::prepass_slice_postprocess::slice_postprocess_types::{
        HostSlicePostprocessOutput, HostSlicePostprocessView, PathZUpdate, RegionKey,
        SlicePostprocessOutput, SlicePostprocessView, SliceRegion,
    };
    #[cfg(not(feature = "wasmtime"))]
    pub use self::slicer::prepass_slice_postprocess::slice_postprocess_types::{
        PathZUpdate, RegionKey, SlicePostprocessOutput, SlicePostprocessView, SliceRegion,
    };
    #[cfg(feature = "wasmtime")]
    pub use self::SlicePostprocessModule as PrepassModule;
}

#[allow(missing_docs)]
pub mod prepass_support_geometry {
    #[cfg(feature = "wasmtime")]
    wasmtime::component::bindgen!({
        path: "../slicer-schema/wit",
        world: "slicer:prepass-support-geometry/support-geometry-module",
        imports: {
            default: trappable,
        },
        with: {
            "slicer:types/geometry": super::layer_perimeters::slicer::types::geometry,
            "slicer:config/config-types": super::layer_perimeters::slicer::config::config_types,
            "slicer:common/host-services": super::layer_perimeters::slicer::common::host_services,
            "slicer:common/profiling": super::layer_perimeters::slicer::common::profiling,
            "slicer:common/module-errors": super::layer_perimeters::slicer::common::module_errors,
            "slicer:ir-handles/ir-handles@2.0.0": super::layer_perimeters::slicer::ir_handles::ir_handles,
            "slicer:prepass-types/prepass-types": super::prepass_seam_planning::slicer::prepass_types::prepass_types,
        },
    });
    #[cfg(not(feature = "wasmtime"))]
    wit_bindgen::generate!({
        path: "../slicer-schema/wit",
        world: "slicer:prepass-support-geometry/support-geometry-module",
        with: {
            "slicer:types/geometry": super::layer_perimeters::slicer::types::geometry,
            "slicer:config/config-types": super::layer_perimeters::slicer::config::config_types,
            "slicer:common/host-services": super::layer_perimeters::slicer::common::host_services,
            "slicer:common/profiling": super::layer_perimeters::slicer::common::profiling,
            "slicer:common/module-errors": super::layer_perimeters::slicer::common::module_errors,
            "slicer:ir-handles/ir-handles@2.0.0": super::layer_perimeters::slicer::ir_handles::ir_handles,
            "slicer:prepass-types/prepass-types": super::prepass_seam_planning::slicer::prepass_types::prepass_types,
        },
        generate_all,
    });
    #[cfg(feature = "wasmtime")]
    pub use self::slicer::prepass_support_geometry::support_geometry_types::{
        Diagnostic, HostSupportGeometryOutput, RaftPlan, RegionSegmentationView,
        RegionSegmentationViewEntry, SeverityLevel, SupportGeometryOutput, SupportGeometryView,
        SupportGeometryViewEntry, SupportPlanEntry,
    };
    #[cfg(not(feature = "wasmtime"))]
    pub use self::slicer::prepass_support_geometry::support_geometry_types::{
        Diagnostic, RaftPlan, RegionSegmentationView, RegionSegmentationViewEntry, SeverityLevel,
        SupportGeometryOutput, SupportGeometryView, SupportGeometryViewEntry, SupportPlanEntry,
    };
    #[cfg(feature = "wasmtime")]
    pub use self::SupportGeometryModule as PrepassModule;
}

// Re-export commonly used generated types for convenience.
#[cfg(feature = "wasmtime")]
pub use layer_anchored_events::LayerModule as LayerAnchoredEventsModule;
#[cfg(feature = "wasmtime")]
pub use layer_infill::LayerModule as LayerInfillModule;
#[cfg(feature = "wasmtime")]
pub use layer_infill_postprocess::LayerModule as LayerInfillPostprocessModule;
#[cfg(feature = "wasmtime")]
pub use layer_path_optimization::LayerModule as LayerPathOptimizationModule;
pub use layer_perimeters::exports::slicer::layer_perimeters::perimeters::ModuleError;
pub use layer_perimeters::slicer::config::config_types::ConfigValue;
pub use layer_perimeters::slicer::config::config_types::FloatOrPercent;
/// Re-exports of the layer-module WIT `wall-boundary-type` variant and its
/// `material-boundary-segment` payload record, aliased to avoid colliding with
/// `slicer_ir::WallBoundaryType` / `slicer_ir::MaterialBoundarySegment`.
pub use layer_perimeters::slicer::ir_handles::ir_handles::MaterialBoundarySegment as WitMaterialBoundarySegment;
/// Re-export of the layer-module WIT `retract-mode` variant. Used by host-side
/// `gcode-output-builder` handlers and `dispatch.rs` converters to forward the
/// `RetractMode` end-to-end across the guest→host boundary.
pub use layer_perimeters::slicer::ir_handles::ir_handles::RetractMode as WitRetractMode;
pub use layer_perimeters::slicer::ir_handles::ir_handles::WallBoundaryType as WitWallBoundaryType;
#[cfg(feature = "wasmtime")]
pub use layer_perimeters::slicer::ir_handles::ir_handles::{
    GcodeMoveCmd, HostPerimeterOutputBuilder, PaintSemantic, PaintValue, PriorInfillRegion,
    PriorSupportEntry, RegionKey, SeamCandidate, SeamPosition, SegmentAnnotationsEntry,
    SegmentAnnotationsPolygon, SemanticRegion, SupportRole as WitSupportRole, WallFeatureFlag,
    WallLoopType, WallLoopView,
};
#[cfg(not(feature = "wasmtime"))]
pub use layer_perimeters::slicer::ir_handles::ir_handles::{
    GcodeMoveCmd, PaintSemantic, PaintValue, PriorInfillRegion, PriorSupportEntry, RegionKey,
    SeamCandidate, SeamPosition, SegmentAnnotationsEntry, SegmentAnnotationsPolygon,
    SemanticRegion, SupportRole as WitSupportRole, WallFeatureFlag, WallLoopType, WallLoopView,
};
pub use layer_perimeters::slicer::types::geometry::{
    BoundingBox3, ExPolygon, ExtrusionPath3d, ExtrusionRole, Point2, Point3, Point3WithWidth,
    Polygon,
};
#[cfg(feature = "wasmtime")]
pub use layer_perimeters::LayerModule;
#[cfg(feature = "wasmtime")]
pub use layer_perimeters::LayerModule as LayerPerimetersModule;
#[cfg(feature = "wasmtime")]
pub use layer_perimeters_postprocess::LayerModule as LayerPerimetersPostprocessModule;
#[cfg(feature = "wasmtime")]
pub use layer_support::LayerModule as LayerSupportModule;
#[cfg(feature = "wasmtime")]
pub use layer_support_postprocess::LayerModule as LayerSupportPostprocessModule;
#[cfg(feature = "wasmtime")]
pub use prepass_layer_planning::PrepassModule as PrepassLayerPlanningModule;
#[cfg(feature = "wasmtime")]
pub use prepass_mesh_analysis::PrepassModule as PrepassMeshAnalysisModule;
#[cfg(feature = "wasmtime")]
pub use prepass_seam_planning::PrepassModule as PrepassSeamPlanningModule;
#[cfg(feature = "wasmtime")]
pub use prepass_slice_postprocess::PrepassModule as PrepassSlicePostprocessModule;
#[cfg(feature = "wasmtime")]
pub use prepass_support_geometry::PrepassModule as PrepassSupportGeometryModule;

// Keep the shared converter paths available until the per-stage dispatch
// callers move to their stage-specific generated modules.
pub use layer_perimeters as layer;
/// Compatibility facade re-exporting the prepass stage types under the old
/// monolithic `host::prepass::*` paths so `marshal/in_.rs` / `marshal/leaf.rs`
/// and the prepass test suites continue to resolve after the per-stage
/// bindgen migration (packet 164). The nested `slicer::types::geometry`,
/// `slicer::ir_handles::ir_handles`, and `slicer::prepass_types::prepass_types`
/// sub-trees mirror the bindgen-generated mod path so legacy qualified imports
/// like `prepass::slicer::types::geometry::SeamPoint3WithWidth` keep working.
#[allow(missing_docs)]
pub mod prepass {
    pub use super::layer_perimeters::slicer::ir_handles::ir_handles::PaintValue;
    pub use super::layer_perimeters::slicer::types::geometry::Point3;
#[cfg(feature = "wasmtime")]
    pub use super::prepass_layer_planning::{
        HostLayerPlanOutput, LayerPlanOutput, LayerPlanningModule, LayerProposal,
    };
#[cfg(not(feature = "wasmtime"))]
    pub use super::prepass_layer_planning::{
        LayerPlanOutput,
        LayerProposal,
    };
    pub use super::layer_perimeters::slicer::types::geometry::SeamPoint3WithWidth;
    pub use super::prepass_layer_planning::slicer::prepass_layer_planning::layer_planning_types::RegionLayerProposal;
#[cfg(feature = "wasmtime")]
    pub use super::prepass_mesh_analysis::{
        FacetAnnotation, FacetClass, HostMeshAnalysisOutput, MeshAnalysisModule, MeshAnalysisOutput,
        SurfaceGroupProposal,
    };
#[cfg(not(feature = "wasmtime"))]
    pub use super::prepass_mesh_analysis::{
        FacetAnnotation,
        FacetClass,
        MeshAnalysisOutput,
        SurfaceGroupProposal,
    };
#[cfg(feature = "wasmtime")]
    pub use super::prepass_seam_planning::{
        HostSeamPlanningOutput, HostSeamPlanningView, MeshObjectView, PaintLayerView,
        PaintStrokeView, PaintValueView, SeamPlanEntry, SeamPlanningModule, SeamPlanningOutput,
        SeamPlanningRegionInput, SeamPlanningView,
    };
#[cfg(not(feature = "wasmtime"))]
    pub use super::prepass_seam_planning::{
        MeshObjectView,
        PaintLayerView,
        PaintStrokeView,
        PaintValueView,
        SeamPlanEntry,
        SeamPlanningOutput,
        SeamPlanningRegionInput,
        SeamPlanningView,
    };
    pub use super::prepass_seam_planning::slicer::prepass_seam_planning::seam_planning_types::{
        ScoredSeamCandidate, SeamReason,
    };
#[cfg(feature = "wasmtime")]
    pub use super::prepass_support_geometry::{
        HostSupportGeometryOutput, SupportGeometryModule, SupportGeometryOutput, SupportPlanEntry,
    };
#[cfg(not(feature = "wasmtime"))]
    pub use super::prepass_support_geometry::{
        SupportGeometryOutput,
        SupportPlanEntry,
    };
    pub use super::prepass_support_geometry::slicer::prepass_support_geometry::support_geometry_types::{
        RaftPlan, RegionSegmentationView, RegionSegmentationViewEntry, SupportGeometryView,
        SupportGeometryViewEntry,
    };
    // `layer-plan-view` lives once, in the shared unversioned
    // `slicer:prepass-types` package (ADR-0002: one Rust type set). Both
    // seam-planning and support-geometry marshal the same record.
    pub use super::prepass_seam_planning::slicer::prepass_types::prepass_types::{
        LayerPlanView, LayerPlanViewEntry,
    };

    /// Nested re-export tree mirroring the bindgen-generated mod path so
    /// `prepass::slicer::types::geometry::SeamPoint3WithWidth` and
    /// `prepass::slicer::common::host_services` resolve for legacy test
    /// qualified imports.
    pub mod slicer {
        pub mod types {
            pub mod geometry {
                pub use super::super::super::super::layer_perimeters::slicer::types::geometry::SeamPoint3WithWidth;
            }
        }
        pub mod common {
            pub use super::super::super::layer_perimeters::slicer::common::{
                host_services, module_errors, profiling,
            };
        }
        pub mod ir_handles {
            pub use super::super::super::layer_perimeters::slicer::ir_handles::ir_handles::{
                PaintSemantic, SeamCandidate, SeamPosition,
            };
        }
        pub mod prepass_types {
            pub use super::super::super::prepass_seam_planning::slicer::prepass_types::prepass_types::*;
        }
    }
}

// ── Prepass resource backing data ──────────────────────────────────────

/// Backing data for prepass `mesh-analysis-output` resource.
pub struct MeshAnalysisOutputData;
/// Backing data for prepass `layer-plan-output` resource.
///
/// Proposals collected by `push_layer` calls during a WIT prepass invocation
/// are stored on `HostExecutionContext::layer_plan_proposals`.  This struct is
/// just a table entry so the resource-handle lifecycle works; the actual data
/// lives on the context.
pub struct LayerPlanOutputData;
/// Backing data for prepass `seam-planning-output` resource.
///
/// Seam-plan entries emitted by `push-seam-plan` during a WIT prepass
/// invocation are stored on `HostExecutionContext::seam_plan_entries`.
/// This struct is just a table-entry tag so the resource-handle lifecycle
/// works; the actual data lives on the context.
pub struct SeamPlanningOutputData;
/// Backing data for the prepass `seam-planning-view` resource.
pub struct SeamPlanningViewData {
    /// Active region inputs projected from the committed SliceIR.
    pub regions: Vec<prepass_seam_planning::SeamPlanningRegionInput>,
}
/// Table-entry tag for the prepass `slice-postprocess-output` builder.
///
/// Calls land on `HostExecutionContext::prepass_slice_*_updates`; this struct
/// only gives the resource handle a table entry.
pub struct SlicePostprocessOutputData;
/// Backing data for the prepass `slice-postprocess-view` resource.
pub struct SlicePostprocessViewData {
    /// Every committed region of the whole print, projected from `SliceIR`.
    pub regions: Vec<prepass_slice_postprocess::SliceRegion>,
    /// Per-region config views keyed by exact source `RegionKey`, projected
    /// from `RegionMapIR::config_for` and filtered to the invoking module's
    /// declared config keys. Unknown keys answer `None`.
    pub region_configs: std::collections::BTreeMap<slicer_ir::RegionKey, slicer_ir::ConfigView>,
}
/// Table-entry tag for the `support-geometry-output` builder resource.
///
/// The `SupportGeometry` prepass stage now passes a `support-geometry-output`
/// resource handle to the guest (mirroring `SeamPlanningOutput`); guest calls
/// to `push-support-plan-entry` append to `HostExecutionContext::support_plan_entries`.
pub struct SupportGeometryOutputData;

// ── Bindgen: Finalization module world ────────────────────────────────

/// Backing data for finalization `layer-collection-view` resource.
pub struct LayerCollectionViewData {
    /// Layer index.
    pub layer_index: u32,
    /// Z height.
    pub z: f32,
    /// Entity count.
    pub entity_count: u32,
    /// Tool changes observable by the guest through `tool-changes()`
    /// (docs/03 world-finalization.wit). Carried on the resource so
    /// the guest can consume real per-layer metadata rather than the
    /// previous empty-shell stub.
    pub tool_changes: Vec<(u32, u32, u32)>,
    /// Ordered print entities exposed by `ordered-entities()`.
    pub ordered_entities: Arc<Vec<slicer_ir::PrintEntity>>,
    /// Z hops exposed by `z-hops()`.
    pub z_hops: Vec<slicer_ir::ZHop>,
    /// Travel moves exposed by `travel-moves()`.
    pub travel_moves: Vec<slicer_ir::TravelMove>,
    /// Retract/unretract decisions exposed by `retracts()`.
    pub retracts: Vec<slicer_ir::TravelRetract>,
    /// Per-point speed profiles exposed by `speed-profiles()`.
    pub speed_profiles: Vec<slicer_ir::EntitySpeedProfile>,
    /// Layer annotations exposed by `annotations()`.
    pub annotations: Vec<slicer_ir::LayerAnnotation>,
}

impl LayerCollectionViewData {
    /// Build from a completed `LayerCollectionIR`. Tool-change triples
    /// are stored as `(after_entity_index, from_tool, to_tool)`.
    pub fn from_ir(ir: &slicer_ir::LayerCollectionIR) -> Self {
        Self::from_ir_shared(ir, Arc::new(ir.ordered_entities.clone()))
    }

    /// Build from a completed `LayerCollectionIR` using a caller-owned shared
    /// `ordered_entities` buffer (zero-clone fast path for finalization dispatch).
    pub fn from_ir_shared(
        ir: &slicer_ir::LayerCollectionIR,
        ordered_entities: Arc<Vec<slicer_ir::PrintEntity>>,
    ) -> Self {
        Self {
            layer_index: ir.global_layer_index,
            z: ir.z,
            entity_count: ordered_entities.len() as u32,
            tool_changes: ir
                .tool_changes
                .iter()
                .map(|t| (t.after_entity_index, t.from_tool, t.to_tool))
                .collect(),
            ordered_entities,
            z_hops: ir.z_hops.clone(),
            travel_moves: ir.travel_moves.clone(),
            retracts: ir.retracts.clone(),
            speed_profiles: ir.speed_profiles.clone(),
            annotations: ir.annotations.clone(),
        }
    }
}

/// Serializable entity mutation (mirrors WIT `entity-mutation` variant).
/// Used to carry guest-side mutation requests across the WIT boundary; the
/// host translates these into closures before forwarding to the SDK builder.
#[derive(Clone, Debug)]
pub enum WitEntityMutation {
    /// Set the `speed_factor` on the matched entity's path.
    SetSpeedFactor(f32),
    /// Set the per-point `flow_factor` on the matched entity's path.
    SetFlowFactor(f32),
    /// Replace all points on the matched entity's path (packet 191).
    SetPathPoints(Vec<Point3WithWidth>),
    /// Replace points on an order-locked entity with a Z-contouring
    /// subdivision (ADR-0081).
    SetContouredPathPoints(Vec<Point3WithWidth>),
    /// Carry a per-point speed factor vector for the matched entity (packet 189).
    SetPointSpeedFactors(Vec<f32>),
}

/// Sort key selector (mirrors WIT `sort-key` enum).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WitSortKey {
    /// Sort by (priority, entity_id) ascending — mirrors AC-3 expected ordering.
    ByPriorityAndEntityId,
    /// Sort by entity_id ascending.
    ByEntityId,
    /// Sort by (object_id, priority) — forward-looking for SequentialPrintOrder.
    ByObjectIdThenPriority,
}

/// Captured `finalization-output-builder` side effect emitted by a
/// guest during `run-finalization`. Stored by resource rep so the
/// post-call drain in `FinalizationStageRunner` can apply them.
#[derive(Clone, Debug)]
#[allow(missing_docs)]
pub enum FinalizationBuilderPush {
    // Ticket 47: guest-emitted annotation (comment/raw). Anchors and payload
    // travel inside the recorded `LayerAnnotation`.
    Annotation(u32, slicer_ir::LayerAnnotation),
    /// Guest requested `push-point-annotation(layer-index, entity-id,
    /// point-index, kind)` (packet 62, ADR-0080).
    PointAnnotation(u32, slicer_ir::EntityPointAnnotation),
    /// Guest requested `push-entity-to-layer(layer_index, path, tool_index, region_key)`.
    EntityToLayer {
        /// Layer index the entity was pushed to.
        layer_index: u32,
        /// Extrusion path content.
        path: slicer_ir::ExtrusionPath3D,
        /// Tool/extruder selector for the entity (explicit since the split).
        tool_index: u32,
        /// Region key for ordering / provenance (pure identity).
        region_key: slicer_ir::RegionKey,
    },
    /// Guest requested `push-entity-with-priority(layer_index, path, tool_index, region_key, priority)`.
    EntityToLayerWithPriority {
        /// Layer index the entity was pushed to.
        layer_index: u32,
        /// Extrusion path content.
        path: slicer_ir::ExtrusionPath3D,
        /// Tool/extruder selector for the entity (explicit since the split).
        tool_index: u32,
        /// Region key for ordering / provenance (pure identity).
        region_key: slicer_ir::RegionKey,
        /// Merge priority (lower = earlier in sorted output).
        priority: u32,
    },
    /// Guest requested `modify-entity(layer_index, entity_id, mutation)`.
    ModifyEntity {
        /// Layer index containing the entity to mutate.
        layer_index: u32,
        /// Stable entity identifier of the target entity.
        entity_id: u64,
        /// Serializable mutation to apply.
        mutation: WitEntityMutation,
    },
    /// Guest requested `sort-layer-by(layer_index, key)`.
    SortLayerBy {
        /// Layer index to sort.
        layer_index: u32,
        /// Key selector to use for the sort.
        key: WitSortKey,
    },
    /// Guest requested `insert-synthetic-layer-after(idx, layer_data)`.
    InsertSyntheticLayerAfter {
        /// Insert after this position in the outer `Vec<LayerCollectionIR>`.
        idx: u32,
        /// Z height of the new synthetic layer.
        z: f32,
        /// Extrusion paths to place into the new layer.
        paths: Vec<slicer_ir::ExtrusionPath3D>,
    },
    /// Guest requested `insert-synthetic-layer(z, paths)`.
    SyntheticLayer {
        /// Z height of the inserted synthetic layer.
        z: f32,
        /// Extrusion paths belonging to the synthetic layer.
        paths: Vec<slicer_ir::ExtrusionPath3D>,
    },
    /// Guest requested `insert-entity-at(layer_index, position, path, tool_index, region_key)`.
    InsertEntityAt {
        /// Layer index the entity is inserted into.
        layer_index: u32,
        /// Positional index within ordered_entities at which to insert.
        position: u32,
        /// Extrusion path content.
        path: slicer_ir::ExtrusionPath3D,
        /// Tool/extruder selector for the entity (explicit since the split).
        tool_index: u32,
        /// Region key for the new entity (pure identity).
        region_key: slicer_ir::RegionKey,
    },
    /// Guest requested `set-entity-order(layer_index, items)`.
    SetEntityOrder {
        /// Layer index whose entity order is being set.
        layer_index: u32,
        /// Permutation: items[new_position] = (original_position, reversed).
        items: Vec<(u32, bool)>,
    },
}

/// Backing data for finalization `finalization-output-builder` resource.
///
/// Captures every guest-side `push_entity_to_layer` /
/// `insert_synthetic_layer` call so the host can drain the recorded
/// effects after the typed `run-finalization` export returns (docs/03
/// world-finalization.wit). Order-preserving: entries are pushed in
/// the order the guest emitted them.
#[derive(Default)]
pub struct FinalizationOutputBuilderData {
    /// Captured push stream in guest-emission order.
    pub pushes: Vec<FinalizationBuilderPush>,
    /// Guest-emitted annotation stream (comment/raw, per layer) in
    /// emission order (ticket 47).
    pub annotations: Vec<(u32, slicer_ir::LayerAnnotation)>,
    /// Guest-emitted mid-path point annotation stream in emission order
    /// (packet 62, ADR-0080).
    pub point_annotations: Vec<(u32, slicer_ir::EntityPointAnnotation)>,
    /// Layer indices that have already been permuted via `set-entity-order`
    /// within this builder's lifetime. Used to enforce the packet-58 locked
    /// invariant "single permutation per layer per `run_finalization`
    /// invocation" (mirrors PathOptimization's contract on
    /// `layer-collection-builder`).
    pub permuted_layers: std::collections::HashSet<u32>,
}

#[allow(missing_docs)]
pub mod finalization_layer {
    #[cfg(feature = "wasmtime")]
    wasmtime::component::bindgen!({
        path: "../slicer-schema/wit",
        world: "slicer:finalization-layer-finalization/layer-finalization-module",
        imports: {
            default: trappable,
        },
        with: {
            // Reuse the layer world's geometry + config types (packet 75, Phase 3 / ADR-0002).
            "slicer:types/geometry": super::layer_perimeters::slicer::types::geometry,
            "slicer:config/config-types": super::layer_perimeters::slicer::config::config_types,
            "slicer:common/host-services": super::layer_perimeters::slicer::common::host_services,
            "slicer:common/profiling": super::layer_perimeters::slicer::common::profiling,
            "slicer:common/module-errors": super::layer_perimeters::slicer::common::module_errors,
            // See the identical note in the `prepass` bindgen! block above:
            // `host-services#generate-arachne-walls` (packet 112, Step 9A)
            // transitively pulls in `slicer:ir-handles/ir-handles`.
            "slicer:ir-handles/ir-handles@2.0.0": super::layer_perimeters::slicer::ir_handles::ir_handles,
        },
    });
    #[cfg(not(feature = "wasmtime"))]
    wit_bindgen::generate!({
        path: "../slicer-schema/wit",
        world: "slicer:finalization-layer-finalization/layer-finalization-module",
        with: {
            // Reuse the layer world's geometry + config types (packet 75, Phase 3 / ADR-0002).
            "slicer:types/geometry": super::layer_perimeters::slicer::types::geometry,
            "slicer:config/config-types": super::layer_perimeters::slicer::config::config_types,
            "slicer:common/host-services": super::layer_perimeters::slicer::common::host_services,
            "slicer:common/profiling": super::layer_perimeters::slicer::common::profiling,
            "slicer:common/module-errors": super::layer_perimeters::slicer::common::module_errors,
            // See the identical note in the `prepass` bindgen! block above:
            // `host-services#generate-arachne-walls` (packet 112, Step 9A)
            // transitively pulls in `slicer:ir-handles/ir-handles`.
            "slicer:ir-handles/ir-handles@2.0.0": super::layer_perimeters::slicer::ir_handles::ir_handles,
        },
        generate_all,
    });
}

#[cfg(feature = "wasmtime")]
pub use finalization_layer::LayerFinalizationModule;

// Per-stage world (packet 163): `layer-finalization-types` is now an
// *imported* interface in the new world, so its types live under the
// bindgen-generated `slicer::finalization_layer_finalization::layer_finalization_types`
// sub-path rather than at the world root. Re-export them under the
// `finalization_types` sub-module so the host impls can keep using the
// flat `fm::Type` form they had under the old monolithic
// `world-finalization.wit`. This is a *new* sub-module rather than
// re-exports at `host::*` because the layer world already re-exports
// `RegionKey` of its own at `host::RegionKey`, and bare re-exports
// would trigger `E0252` — keeping them inside `finalization_types` keeps
// the two `RegionKey`s in disjoint namespaces.
/// Re-exports of the per-stage finalization world's local types
/// interface (`slicer:finalization-layer-finalization/layer-finalization-types`).
///
/// Per packet 163, the per-stage finalization world
/// (`slicer:finalization-layer-finalization/layer-finalization-module`)
/// puts its `layer-finalization-types` interface under a deep
/// bindgen-generated sub-path rather than at the world root. This
/// sub-module re-exports those types at a stable `host::finalization_types::*`
/// path so the host impls and `dispatch.rs` can keep using the flat
/// `fm::Type` form they had under the old monolithic
/// `world-finalization.wit`. This is a *new* sub-module rather than
/// re-exports at `host::*` because the layer world already re-exports
/// `RegionKey` of its own at `host::RegionKey`, and bare re-exports
/// would trigger `E0252` — keeping them inside `finalization_types`
/// keeps the two `RegionKey`s in disjoint namespaces.
pub mod finalization_types {
    #[cfg(feature = "wasmtime")]
    pub use super::finalization_layer::slicer::finalization_layer_finalization::layer_finalization_types::{
        AnnotationKind, AnnotationView, EntityMutation, EntitySpeedProfileView,
        FinalizationOutputBuilder, HostFinalizationOutputBuilder, HostLayerCollectionView,
        LayerCollectionView, PaintValue, PrintEntityView, RegionKey, RetractModeView, SortKey,
        SyntheticLayerData, ToolChangeView, TravelMoveView, TravelRetractView, ZHopView,
    };
#[cfg(not(feature = "wasmtime"))]
    pub use super::finalization_layer::slicer::finalization_layer_finalization::layer_finalization_types::{
        AnnotationKind,
        AnnotationView,
        EntityMutation,
        EntitySpeedProfileView,
        FinalizationOutputBuilder,
        LayerCollectionView,
        PaintValue,
        PrintEntityView,
        RegionKey,
        RetractModeView,
        SortKey,
        SyntheticLayerData,
        ToolChangeView,
        TravelMoveView,
        TravelRetractView,
        ZHopView,
    };
    // The world-imports `Host` trait is generated inside the imported
    // `layer-finalization-types` interface (per packet 163, the world
    // now imports the local `-types` interface rather than declaring
    // its resources at the world root, so bindgen produces the trait
    // there).
    #[cfg(feature = "wasmtime")]
    pub use super::finalization_layer::slicer::finalization_layer_finalization::layer_finalization_types::Host;
}

// ── Bindgen: Postpass module world ────────────────────────────────────

/// Backing data for postpass `gcode-output-builder` resource (shared with layer world).
pub struct PostpassGcodeOutputBuilderData;

#[allow(missing_docs)]
pub mod postpass_gcode {
    #[cfg(feature = "wasmtime")]
    wasmtime::component::bindgen!({
        path: "../slicer-schema/wit",
        world: "slicer:postpass-gcode-postprocess/gcode-postprocess-module",
        imports: {
            default: trappable,
        },
        with: {
            // Reuse the layer world's geometry + config types (packet 75, Phase 3 / ADR-0002).
            "slicer:types/geometry": super::layer_perimeters::slicer::types::geometry,
            "slicer:config/config-types": super::layer_perimeters::slicer::config::config_types,
            "slicer:common/host-services": super::layer_perimeters::slicer::common::host_services,
            "slicer:common/profiling": super::layer_perimeters::slicer::common::profiling,
            "slicer:common/module-errors": super::layer_perimeters::slicer::common::module_errors,
            // See the identical note in the `prepass` bindgen! block above:
            // `host-services#generate-arachne-walls` (packet 112, Step 9A)
            // transitively pulls in `slicer:ir-handles/ir-handles`.
            "slicer:ir-handles/ir-handles@2.0.0": super::layer_perimeters::slicer::ir_handles::ir_handles,
        },
    });
    #[cfg(not(feature = "wasmtime"))]
    wit_bindgen::generate!({
        path: "../slicer-schema/wit",
        world: "slicer:postpass-gcode-postprocess/gcode-postprocess-module",
        with: {
            // Reuse the layer world's geometry + config types (packet 75, Phase 3 / ADR-0002).
            "slicer:types/geometry": super::layer_perimeters::slicer::types::geometry,
            "slicer:config/config-types": super::layer_perimeters::slicer::config::config_types,
            "slicer:common/host-services": super::layer_perimeters::slicer::common::host_services,
            "slicer:common/profiling": super::layer_perimeters::slicer::common::profiling,
            "slicer:common/module-errors": super::layer_perimeters::slicer::common::module_errors,
            // See the identical note in the `prepass` bindgen! block above:
            // `host-services#generate-arachne-walls` (packet 112, Step 9A)
            // transitively pulls in `slicer:ir-handles/ir-handles`.
            "slicer:ir-handles/ir-handles@2.0.0": super::layer_perimeters::slicer::ir_handles::ir_handles,
        },
        generate_all,
    });
}

#[cfg(feature = "wasmtime")]
pub use postpass_gcode::GcodePostprocessModule;

// Per-stage world (packet 163): `gcode-postprocess-types` is now an
// *imported* interface in the new world, so its types live under the
// bindgen-generated
// `slicer::postpass_gcode_postprocess::gcode_postprocess_types` sub-path
// rather than at the world root. Re-export them under the
// `postpass_types` sub-module so the host impls can keep using the
// flat `ppm::Type` form they had under the old monolithic
// `world-postpass.wit`. The layer world already re-exports
// `GcodeMoveCmd` and `GcodeRetractCmd` of its own at `host::*` from
// `slicer:ir-handles/ir-handles`, so bare re-exports here would
// trigger `E0252` — keeping them inside `postpass_types` keeps the
// two sets in disjoint namespaces.
/// Re-exports of the per-stage postpass (gcode) world's local types
/// interface (`slicer:postpass-gcode-postprocess/gcode-postprocess-types`).
///
/// Per packet 163, the per-stage postpass world
/// (`slicer:postpass-gcode-postprocess/gcode-postprocess-module`)
/// puts its `gcode-postprocess-types` interface under a deep
/// bindgen-generated sub-path rather than at the world root. This
/// sub-module re-exports those types at a stable
/// `host::postpass_types::*` path so the host impls and
/// `dispatch.rs` can keep using the flat `ppm::Type` form they had
/// under the old monolithic `world-postpass.wit`. The layer world
/// already re-exports `GcodeMoveCmd` and `GcodeRetractCmd` of its
/// own at `host::*` from `slicer:ir-handles/ir-handles`, so bare
/// re-exports here would trigger `E0252` — keeping them inside
/// `postpass_types` keeps the two sets in disjoint namespaces.
pub mod postpass_types {
    #[cfg(feature = "wasmtime")]
    pub use super::postpass_gcode::slicer::postpass_gcode_postprocess::gcode_postprocess_types::{
        GcodeCommand, GcodeFanSpeedCmd, GcodeMoveCmd, GcodeOutputBuilder, GcodeRetractCmd,
        GcodeTemperatureCmd, GcodeToolChangeCmd, HostGcodeOutputBuilder, RetractMode,
    };
    #[cfg(not(feature = "wasmtime"))]
    pub use super::postpass_gcode::slicer::postpass_gcode_postprocess::gcode_postprocess_types::{
        GcodeCommand, GcodeFanSpeedCmd, GcodeMoveCmd, GcodeOutputBuilder, GcodeRetractCmd,
        GcodeTemperatureCmd, GcodeToolChangeCmd, RetractMode,
    };
    // The world-imports `Host` trait is generated inside the imported
    // `gcode-postprocess-types` interface (per packet 163, the world
    // now imports the local `-types` interface rather than declaring
    // its resources at the world root, so bindgen produces the trait
    // there).
    #[cfg(feature = "wasmtime")]
    pub use super::postpass_gcode::slicer::postpass_gcode_postprocess::gcode_postprocess_types::Host;
}

#[allow(missing_docs)]
pub mod postpass_text {
    #[cfg(feature = "wasmtime")]
    wasmtime::component::bindgen!({
        path: "../slicer-schema/wit",
        world: "slicer:postpass-text-postprocess/text-postprocess-module",
        imports: {
            default: trappable,
        },
        with: {
            // Reuse the layer world's geometry + config types (packet 75, Phase 3 / ADR-0002).
            "slicer:types/geometry": super::layer_perimeters::slicer::types::geometry,
            "slicer:config/config-types": super::layer_perimeters::slicer::config::config_types,
            "slicer:common/host-services": super::layer_perimeters::slicer::common::host_services,
            "slicer:common/profiling": super::layer_perimeters::slicer::common::profiling,
            "slicer:common/module-errors": super::layer_perimeters::slicer::common::module_errors,
            // See the identical note in the `prepass` bindgen! block above:
            // `host-services#generate-arachne-walls` (packet 112, Step 9A)
            // transitively pulls in `slicer:ir-handles/ir-handles`.
            "slicer:ir-handles/ir-handles@2.0.0": super::layer_perimeters::slicer::ir_handles::ir_handles,
        },
    });
    #[cfg(not(feature = "wasmtime"))]
    wit_bindgen::generate!({
        path: "../slicer-schema/wit",
        world: "slicer:postpass-text-postprocess/text-postprocess-module",
        with: {
            // Reuse the layer world's geometry + config types (packet 75, Phase 3 / ADR-0002).
            "slicer:types/geometry": super::layer_perimeters::slicer::types::geometry,
            "slicer:config/config-types": super::layer_perimeters::slicer::config::config_types,
            "slicer:common/host-services": super::layer_perimeters::slicer::common::host_services,
            "slicer:common/profiling": super::layer_perimeters::slicer::common::profiling,
            "slicer:common/module-errors": super::layer_perimeters::slicer::common::module_errors,
            // See the identical note in the `prepass` bindgen! block above:
            // `host-services#generate-arachne-walls` (packet 112, Step 9A)
            // transitively pulls in `slicer:ir-handles/ir-handles`.
            "slicer:ir-handles/ir-handles@2.0.0": super::layer_perimeters::slicer::ir_handles::ir_handles,
        },
        generate_all,
    });
}

#[cfg(feature = "wasmtime")]
pub use postpass_text::TextPostprocessModule;

#[allow(missing_docs)]
pub mod plugin_pages {
    #[cfg(feature = "wasmtime")]
    wasmtime::component::bindgen!({
        path: "../slicer-schema/wit",
        world: "slicer:plugin-pages/plugin-pages",
    });
    #[cfg(not(feature = "wasmtime"))]
    wit_bindgen::generate!({
        path: "../slicer-schema/wit",
        world: "slicer:plugin-pages/plugin-pages",
        generate_all,
    });
}

#[cfg(feature = "wasmtime")]
pub use plugin_pages::PluginPages;

pub use crate::marshal::accumulators::{
    AnchoredEventsCollected, GcodeCommandCollected, GcodeOutputCollected, InfillOutputCollected,
    PerimeterOutputCollected, SlicePostprocessCollected, SupportOutputCollected,
};
pub use crate::marshal::out::{
    collect_postpass_output, convert_infill_output, convert_perimeter_output,
    convert_support_output, empty_infill_replacement, merge_slice_postprocess_into,
};
pub use crate::marshal::OriginId;

// ── Per-call execution context ──────────────────────────────────────────

/// Tracks the guest's linear-memory growth across a single dispatch call.
///
/// Installed as the `Store`'s `ResourceLimiter` so wasmtime invokes
/// [`memory_growing`](wasmtime::ResourceLimiter::memory_growing) on every
/// `memory.grow` (and once at instantiation to size the initial memory).
/// Components without a linear memory never trigger the callback, so both
/// fields remain 0 — the report treats `(0, 0)` as "no sample".
/// The dispatcher reads `current_bytes` / `peak_bytes` after the typed call
/// returns and forwards them to the report's `on_module_end` hook.
#[derive(Debug, Default)]
pub struct MemTracker {
    /// Linear-memory size in bytes as of the most recent grow notification.
    pub current_bytes: u64,
    /// Highwater mark observed across this dispatch call (in bytes).
    pub peak_bytes: u64,
}

#[cfg(feature = "wasmtime")]
impl wasmtime::ResourceLimiter for MemTracker {
    fn memory_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        self.current_bytes = desired as u64;
        if self.current_bytes > self.peak_bytes {
            self.peak_bytes = self.current_bytes;
        }
        Ok(true)
    }

    fn table_growing(
        &mut self,
        _current: usize,
        _desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        Ok(true)
    }
}

/// Per-WASM-call execution context used as the `wasmtime::Store` data.
///
/// Created fresh for each module invocation. Carries:
/// - A `ResourceTable` for managing WIT resource handle lifetimes
/// - Mutable output collectors that accumulate guest-emitted data
/// - Diagnostic sinks (log messages)
///
/// After the call returns, the dispatcher extracts collected outputs from
/// this context and integrates them into the pipeline state.
#[cfg(feature = "wasmtime")]
pub struct HostExecutionContext {
    /// Manifest write paths for finalization annotation authorization.
    pub(crate) finalization_ir_writes: Vec<String>,
    /// First denied annotation write, retained even if a guest ignores Err.
    pub(crate) finalization_write_denial: Option<String>,
    /// Resource handle table — manages lifetimes of host-provided resources.
    pub(crate) table: ResourceTable,
    /// Default-deny WASI execution state for foreign-language components.
    pub wasi: wasmtime_wasi::WasiCtx,
    /// Module identifier (from manifest).
    pub(crate) module_id: String,
    /// Monotonic clock start for profiling.
    start_time: Instant,
    /// Log messages emitted by the guest via host-services.log.
    pub(crate) log_messages: Vec<(String, String)>,

    // ── Output collectors ───────────────────────────────────────────
    /// Infill output collected during a call.
    pub(crate) infill_output: InfillOutputCollected,
    /// Perimeter output collected during a call.
    pub(crate) perimeter_output: PerimeterOutputCollected,
    /// Support output collected during a call.
    pub(crate) support_output: SupportOutputCollected,
    /// Anchored event collection collected during a call.
    pub(crate) anchored_events: AnchoredEventsCollected,
    /// GCode output collected during a call.
    pub(crate) gcode_output: GcodeOutputCollected,
    /// Slice postprocess output collected during a call.
    pub(crate) slice_postprocess_output: SlicePostprocessCollected,
    /// Identity of the perimeter-region-view most recently accessed by the
    /// guest. Used to tag pushed post-process output so the commit path can
    /// preserve per-region identity instead of flattening into one synthetic
    /// region. Reset to `None` between calls (HostExecutionContext is per-call).
    pub(crate) current_perimeter_region: Option<OriginId>,
    /// Identity of the slice-region-view most recently accessed by the guest.
    /// Used to tag support post-process output pushes so the commit path can
    /// preserve per-region identity (grouping + structured diagnostic on
    /// untagged pushes) rather than silently flattening.
    pub(crate) current_slice_region: Option<OriginId>,
    /// Highest-precedence explicit perimeter origin, set by the WIT
    /// `perimeter-output-builder.set-current-origin` method. When set,
    /// `effective_perimeter_origin` returns this before falling back to
    /// the `touch_*`-driven `current_perimeter_region` /
    /// `current_slice_region` chain. The fallback chain STAYS as
    /// defence-in-depth — guests that do not call `set-current-origin`
    /// (e.g. legacy guests, or stages where the explicit origin is not
    /// yet wired) continue to resolve origin via the LIFO `touch_*` path.
    pub(crate) explicit_perimeter_origin: Option<OriginId>,

    /// Layer proposals collected from `push_layer` calls during a prepass
    /// `run-layer-planning` invocation.  Empty for all non-prepass stages.
    /// Drained by the prepass dispatch path after the WIT call returns.
    pub(crate) layer_plan_proposals: Vec<prepass_layer_planning::LayerProposal>,

    /// Per-object facet annotations collected from `push-facet-annotation`
    /// calls during a prepass `run-mesh-analysis` invocation. Tuple is
    /// `(object_id, FacetAnnotation)`. Insertion order is preserved so
    /// a downstream harvest can build deterministic output. Empty for
    /// all non-MeshAnalysis stages and when the guest declines to emit
    /// annotations (e.g. the current production path where
    /// `SurfaceClassificationIR` is still produced by the host built-in;
    /// see `mesh_analysis::execute_mesh_analysis`).
    pub(crate) mesh_analysis_annotations: Vec<(String, prepass_mesh_analysis::FacetAnnotation)>,

    /// Per-object surface groups collected from `push-surface-group`
    /// calls during a prepass `run-mesh-analysis` invocation. Tuple is
    /// `(object_id, SurfaceGroupProposal)`; insertion order preserved.
    /// Empty for all non-MeshAnalysis stages.
    pub(crate) mesh_analysis_surface_groups:
        Vec<(String, prepass_mesh_analysis::SurfaceGroupProposal)>,

    /// Seam-plan entries collected during a prepass `run-seam-planning`
    /// invocation. Stored as raw `prepass_seam_planning::SeamPlanEntry` records so the
    /// harvest helper can convert them to `SeamPlanIR` without losing any field.
    /// Empty for all non-prepass stages.
    pub(crate) seam_plan_entries: Vec<prepass_seam_planning::SeamPlanEntry>,

    /// `set-polygons` calls collected from a `PrePass::SliceTransform` /
    /// `PrePass::SlicePostProcess` invocation, in call order.
    pub(crate) prepass_slice_polygon_updates: Vec<(
        prepass_slice_postprocess::RegionKey,
        Vec<prepass_slice_postprocess::slicer::types::geometry::ExPolygon>,
    )>,
    /// `set-uncompensated-polygons` calls, in call order.
    pub(crate) prepass_slice_uncompensated_updates: Vec<(
        prepass_slice_postprocess::RegionKey,
        Vec<prepass_slice_postprocess::slicer::types::geometry::ExPolygon>,
    )>,
    /// `set-path-z` calls, in call order.
    pub(crate) prepass_slice_path_z_updates: Vec<prepass_slice_postprocess::PathZUpdate>,

    /// Support-plan entries collected during a prepass
    /// `run-support-geometry` invocation. Stored as raw
    /// `prepass_support_geometry::SupportPlanEntry` records so the harvest helper can convert
    /// them to `SupportPlanIR` without losing any field. Empty for all
    /// non-prepass stages.
    pub(crate) support_plan_entries: Vec<prepass_support_geometry::SupportPlanEntry>,

    /// Optional raft plan collected during a prepass
    /// `run-support-geometry` invocation. At most one plan may be emitted per
    /// call.
    pub(crate) raft_plan: Option<prepass_support_geometry::RaftPlan>,

    /// Diagnostics emitted by the guest via `support-geometry-output.push-diagnostic`.
    /// Stored as `slicer_ir::Diagnostic` after WIT-to-IR conversion. Drained by the
    /// prepass dispatch path after the WIT call returns. Empty for all non-prepass stages.
    pub(crate) diagnostics: Vec<slicer_ir::Diagnostic>,

    /// Finalization builder pushes collected during a finalization
    /// `run-finalization` invocation. The host-side
    /// `HostFinalizationOutputBuilder::drop` moves the resource's
    /// captured `pushes` here just before the resource is released,
    /// so `FinalizationStageRunner` can drain them even after the
    /// guest has dropped the builder handle (docs/03
    /// world-finalization.wit §finalization-output-builder).
    pub(crate) finalization_pushes: Vec<FinalizationBuilderPush>,

    /// Snapshot of the `ordered_entities` of every `LayerCollectionIR` layer
    /// passed into the finalization stage for this invocation. Populated by
    /// `push_finalization_layer_view` so that `get_ordered_entities` can serve
    /// synchronous read-backs against the pre-apply layer state. The entries
    /// are shared `Arc`s with the corresponding `LayerCollectionViewData`, so
    /// capturing the snapshot never duplicates the entity list (ticket 74:
    /// the old full-`LayerCollectionIR` clone was ~2.8 s per module on a
    /// supports-on base slice and its free was another ~3.4 s).
    /// Empty for all non-finalization stages.
    pub(crate) finalization_layer_snapshot: Vec<(u32, Arc<Vec<slicer_ir::PrintEntity>>)>,

    /// Layer-collection ordering proposal captured during a
    /// `Layer::PathOptimization` call via
    /// `layer-collection-builder.set-entity-order`. `None` means the
    /// guest emitted no proposal and the host fallback ordering applies.
    /// Reset to `None` by `push_layer_collection_builder` so a single
    /// `HostExecutionContext` reused across two layer calls cannot leak
    /// a proposal between them.
    pub(crate) layer_collection_proposal: Option<Vec<(u32, bool)>>,

    /// Counter incremented at the top of `HostLayerCollectionBuilder::get_ordered_entities`,
    /// reset to `0` by `push_layer_collection_builder`. Exists to pin the macro-call-once
    /// contract — the macro drain MUST call `wit_resource.get_ordered_entities()` exactly
    /// once per `run-path-optimization` invocation; subsequent calls in the trait method
    /// hit the SDK-local cache instead of round-tripping to the WIT host.
    pub(crate) host_get_ordered_entities_call_count: u32,

    /// Runtime IR read paths accessed by the guest via WIT view methods
    /// during this call. Populated by instrumenting each view method to
    /// record the exact IR path (e.g. `SliceIR.regions.polygons`) when
    /// called. Extracted by the dispatcher and returned as part of
    /// `ModuleAccessAudit.runtime_reads`.
    pub(crate) runtime_reads: Vec<String>,
    /// One entry per **batched** host-service call: the IR path it read and how
    /// many items the batch carried. A batch records its IR once here rather
    /// than pushing N copies into `runtime_reads`, so the read set stays the
    /// answer to "which IR did this module touch" while the call count
    /// survives. Surfaces as `ModuleAccessAudit.batch_calls`.
    pub(crate) batch_calls: Vec<(String, u32)>,

    /// Runtime IR write paths accessed by the guest via WIT builder methods
    /// during this call. Populated by instrumenting each builder method to
    /// record the exact IR path (e.g. `PerimeterIR.regions.walls`) when
    /// called. Extracted by the dispatcher and returned as part of
    /// `ModuleAccessAudit.runtime_writes`.
    pub(crate) runtime_writes: Vec<String>,

    // ── Z envelope fields ─────────────────────────────────────────────
    /// Layer Z floor (lower bound of the Z envelope).
    layer_z: f32,
    /// Effective layer height (envelope height).
    effective_layer_height: f32,
    /// Bottom Z of catch-up layer, or `None` if not a catch-up layer.
    catchup_z_bottom: Option<f32>,
    /// Host-owned mesh IR used by mesh-query host services.
    pub(crate) mesh_ir: Option<Arc<MeshIR>>,
    /// Host-owned exact-Z support geometry service available to family planners.
    pub(crate) exact_z_query: Option<Arc<crate::exact_z_query::ExactZQueryService>>,
    /// Committed per-region config map for `config-for-region` (ADR-0081).
    pub(crate) region_map: Option<Arc<slicer_ir::RegionMapIR>>,
    /// Calling module's declared-read whitelist used to project per-region
    /// config views (ADR-0081).
    pub(crate) declared_config_keys: Vec<String>,

    /// Fill-role claim IDs held by `module_id` per `(object_id, region_id)`,
    /// resolved by `validation::resolve_held_claims` against the per-region
    /// `ResolvedConfig.{top,bottom,bridge,sparse}_fill_holder` keys before
    /// the WIT call. Looked up by `push_slice_regions` to populate
    /// `SliceRegionData.held_claims`. Empty for non-`Layer::Infill` calls
    /// (the WIT accessor returns the empty list, which the SDK convention
    /// treats as "holds all" — packet 36 / 12-rev1 behavior).
    pub(crate) held_claims_per_region: std::collections::HashMap<OriginId, Vec<String>>,

    /// Full-origin config authority for slice/perimeter resources. Indexed
    /// delivery explicitly includes invocation config for support carriers.
    pub(crate) config_fields_per_region:
        std::collections::HashMap<OriginId, HashMap<String, ConfigValueStorage>>,

    /// Whether region resources require explicit full-origin authority.
    pub(crate) indexed_delivery: bool,

    /// Source authority keyed by delivered resource handle. WIT may project
    /// unsupported Custom paint values; that must not change config identity.
    pub(crate) indexed_region_origins: HashMap<u32, OriginId>,

    /// Invocation config fields; only legacy non-indexed region access may
    /// fall back to these when no explicit region entry exists.
    pub(crate) default_config_fields: HashMap<String, ConfigValueStorage>,

    /// Canonical per-object lightning widths retained from root config views.
    /// Keyed by bare object id, without the transport prefix.
    pub(crate) canonical_lightning_widths: HashMap<String, f64>,

    /// Host-computed tool/extruder topology for this invocation (ADR-0075).
    ///
    /// Answers the `host-services` `tool-count` / `extruder-count` /
    /// `extruder-for-tool` accessors. It is authored-evidence derived and
    /// deliberately **not** read from any module's filtered config view, so a
    /// module that does not declare `filament_density` still learns the truth.
    /// Defaults to the single-tool, single-extruder machine.
    pub(crate) tool_topology: slicer_ir::ConfigTopology,

    /// Linear-memory tracker, installed as the store's `ResourceLimiter`
    /// to sample guest memory growth for the slicer report.
    pub(crate) mem_tracker: MemTracker,

    // ── Fuel profiling (ADR-0055) ────────────────────────────────────
    /// Whether the host is recording profile marks for this call. Answers the
    /// WIT `profiling.profile-enabled`, and gates the mark recorder so a guest
    /// that ignores that answer still costs almost nothing.
    ///
    /// Set by the dispatcher from `WasmEngine::profiling_enabled`; `false`
    /// unless the store was built by a profiling engine, in which case fuel is
    /// not metered at all and every sample would read zero.
    pub(crate) profiling_enabled: bool,

    /// Fuel consumed by the guest as of the most recent guest→host transition.
    ///
    /// Written by the store's `call_hook` (see `new_store` in
    /// `crates/slicer-wasm-host/src/instance.rs`) because that is the only place
    /// with both the store — which owns the fuel counter — and this context.
    /// `profile_mark` reads it back out; the hook fires immediately before the
    /// host method runs, so the value is current for that mark.
    pub(crate) host_entry_fuel: u64,

    /// Scope transitions recorded during this call, in emission order.
    /// Drained by the dispatcher into the runner traits' `last_profile_marks`.
    pub(crate) profile_marks: Vec<crate::profiling::ProfileMark>,

    /// Ids of the scopes currently open on this call's stack, innermost last.
    ///
    /// Kept live rather than reconstructed, so an `exit` that does not match
    /// the open scope can be dropped at the boundary instead of corrupting the
    /// recorded stream. `crate::profiling::fold_marks` re-derives the same
    /// stack when it folds, and tolerates a malformed stream anyway; this is
    /// the cheaper first line of defence.
    pub(crate) profile_stack: Vec<u32>,
}

#[cfg(feature = "wasmtime")]
impl wasmtime_wasi::WasiView for HostExecutionContext {
    fn ctx(&mut self) -> wasmtime_wasi::WasiCtxView<'_> {
        wasmtime_wasi::WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

/// Authorize the annotation operation using exact manifest membership.
pub fn check_finalization_annotation_write(
    module_id: &str,
    stage_id: &str,
    writes: &[String],
) -> Result<(), String> {
    check_finalization_write_path(module_id, stage_id, writes, "LayerCollectionIR.annotations")
}

/// Check that a finalization module's manifest declares `path` in
/// `[ir-access].writes`. Used for `LayerCollectionIR.point_annotations`
/// (ADR-0080) and shared with the annotation check.
pub fn check_finalization_write_path(
    module_id: &str,
    stage_id: &str,
    writes: &[String],
    path: &str,
) -> Result<(), String> {
    if writes.iter().any(|declared| declared == path) {
        return Ok(());
    }
    let mut sorted = writes.to_vec();
    sorted.sort();
    sorted.dedup();
    Err(format!(
        "module {module_id} stage {stage_id}: attempted write requested path {path}; manifest writes={sorted:?}"
    ))
}

/// Consuming builder for [`HostExecutionContext`].
///
/// Per spec §6.4 — required positional args are `module_id`, `layer_z`,
/// `effective_layer_height`; the two optional Z-envelope/mesh slots
/// (`catchup_z_bottom`, `mesh_ir`) are settable via fluent setters. All
/// per-call output accumulators default to `Default::default()` (i.e.
/// empty) and are mutated through accessors on the built context.
#[must_use = "HostExecutionContextBuilder yields a HostExecutionContext via .build()"]
#[cfg(feature = "wasmtime")]
pub struct HostExecutionContextBuilder {
    module_id: String,
    layer_z: f32,
    effective_layer_height: f32,
    catchup_z_bottom: Option<f32>,
    mesh_ir: Option<Arc<MeshIR>>,
    exact_z_query: Option<Arc<crate::exact_z_query::ExactZQueryService>>,
    region_map: Option<Arc<slicer_ir::RegionMapIR>>,
    declared_config_keys: Vec<String>,
}

#[cfg(feature = "wasmtime")]
impl HostExecutionContextBuilder {
    /// Start a builder with the three required identity fields.
    ///
    /// `layer_z` is the layer floor (lower Z bound). `effective_layer_height`
    /// is the envelope height. The catch-up bottom and mesh IR slots default
    /// to `None`; set them via [`Self::catchup_z_bottom`] / [`Self::mesh_ir`]
    /// before calling [`Self::build`] when needed.
    pub fn new(module_id: impl Into<String>, layer_z: f32, effective_layer_height: f32) -> Self {
        Self {
            module_id: module_id.into(),
            layer_z,
            effective_layer_height,
            catchup_z_bottom: None,
            mesh_ir: None,
            exact_z_query: None,
            region_map: None,
            declared_config_keys: Vec::new(),
        }
    }

    /// Set the catch-up layer's bottom Z. `Some` marks this call as a
    /// catch-up layer (the envelope floor becomes `catchup_z_bottom`
    /// instead of `layer_z`).
    pub fn catchup_z_bottom(mut self, v: Option<f32>) -> Self {
        self.catchup_z_bottom = v;
        self
    }

    /// Set the host-owned mesh IR for mesh-query host services.
    pub fn mesh_ir(mut self, v: Option<Arc<MeshIR>>) -> Self {
        self.mesh_ir = v;
        self
    }

    /// Set the exact-Z support geometry service for support family planning.
    pub fn exact_z_query(
        mut self,
        v: Option<Arc<crate::exact_z_query::ExactZQueryService>>,
    ) -> Self {
        self.exact_z_query = v;
        self
    }

    /// Set the committed region config map for `config-for-region`.
    pub fn region_map(mut self, v: Option<Arc<slicer_ir::RegionMapIR>>) -> Self {
        self.region_map = v;
        self
    }

    /// Set the calling module's declared-read whitelist for per-region configs.
    pub fn declared_config_keys(mut self, v: Vec<String>) -> Self {
        self.declared_config_keys = v;
        self
    }

    /// Finalize the builder into a fresh `HostExecutionContext`.
    pub fn build(self) -> HostExecutionContext {
        HostExecutionContext {
            finalization_ir_writes: Vec::new(),
            finalization_write_denial: None,
            table: ResourceTable::new(),
            wasi: wasmtime_wasi::WasiCtxBuilder::new().build(),
            module_id: self.module_id,
            start_time: Instant::now(),
            log_messages: Vec::new(),
            infill_output: InfillOutputCollected::default(),
            perimeter_output: PerimeterOutputCollected::default(),
            support_output: SupportOutputCollected::default(),
            anchored_events: AnchoredEventsCollected::default(),
            gcode_output: GcodeOutputCollected::default(),
            slice_postprocess_output: SlicePostprocessCollected::default(),
            current_perimeter_region: None,
            current_slice_region: None,
            explicit_perimeter_origin: None,
            layer_plan_proposals: Vec::new(),
            mesh_analysis_annotations: Vec::new(),
            mesh_analysis_surface_groups: Vec::new(),
            seam_plan_entries: Vec::new(),
            prepass_slice_polygon_updates: Vec::new(),
            prepass_slice_uncompensated_updates: Vec::new(),
            prepass_slice_path_z_updates: Vec::new(),
            support_plan_entries: Vec::new(),
            config_fields_per_region: HashMap::new(),
            indexed_delivery: false,
            indexed_region_origins: HashMap::new(),
            default_config_fields: HashMap::new(),
            canonical_lightning_widths: HashMap::new(),
            tool_topology: slicer_ir::ConfigTopology::single(),
            raft_plan: None,
            diagnostics: Vec::new(),
            finalization_pushes: Vec::new(),
            finalization_layer_snapshot: Vec::new(),
            layer_collection_proposal: None,
            host_get_ordered_entities_call_count: 0,
            runtime_reads: Vec::new(),
            batch_calls: Vec::new(),
            runtime_writes: Vec::new(),
            layer_z: self.layer_z,
            effective_layer_height: self.effective_layer_height,
            catchup_z_bottom: self.catchup_z_bottom,
            mesh_ir: self.mesh_ir,
            exact_z_query: self.exact_z_query,
            region_map: self.region_map,
            declared_config_keys: self.declared_config_keys,
            held_claims_per_region: std::collections::HashMap::new(),
            mem_tracker: MemTracker::default(),
            profiling_enabled: false,
            host_entry_fuel: 0,
            profile_marks: Vec::new(),
            profile_stack: Vec::new(),
        }
    }
}

#[cfg(feature = "wasmtime")]
impl HostExecutionContext {
    /// Install the exact manifest write set for a finalization call.
    pub fn with_finalization_ir_writes(mut self, writes: &[String]) -> Self {
        self.finalization_ir_writes = writes.to_vec();
        self
    }
    /// Module identifier (from manifest).
    pub fn module_id(&self) -> &str {
        &self.module_id
    }

    /// Log messages emitted by the guest via host-services.log.
    pub fn log_messages(&self) -> &[(String, String)] {
        &self.log_messages
    }

    /// Mutable handle to the log-messages collector.
    pub fn log_messages_mut(&mut self) -> &mut Vec<(String, String)> {
        &mut self.log_messages
    }

    /// Per-call infill output collector.
    pub fn infill_output(&self) -> &InfillOutputCollected {
        &self.infill_output
    }

    /// Mutable handle to the per-call infill output collector.
    pub fn infill_output_mut(&mut self) -> &mut InfillOutputCollected {
        &mut self.infill_output
    }

    /// Per-call perimeter output collector.
    pub fn perimeter_output(&self) -> &PerimeterOutputCollected {
        &self.perimeter_output
    }

    /// Mutable handle to the per-call perimeter output collector.
    pub fn perimeter_output_mut(&mut self) -> &mut PerimeterOutputCollected {
        &mut self.perimeter_output
    }

    /// Per-call support output collector.
    pub fn support_output(&self) -> &SupportOutputCollected {
        &self.support_output
    }

    /// Mutable handle to the per-call support output collector.
    pub fn support_output_mut(&mut self) -> &mut SupportOutputCollected {
        &mut self.support_output
    }

    /// Per-call anchored event collection.
    pub fn anchored_events(&self) -> &AnchoredEventsCollected {
        &self.anchored_events
    }

    /// Mutable handle to the per-call anchored event collection.
    pub fn anchored_events_mut(&mut self) -> &mut AnchoredEventsCollected {
        &mut self.anchored_events
    }

    /// Per-call GCode output collector.
    pub fn gcode_output(&self) -> &GcodeOutputCollected {
        &self.gcode_output
    }

    /// Mutable handle to the per-call GCode output collector.
    pub fn gcode_output_mut(&mut self) -> &mut GcodeOutputCollected {
        &mut self.gcode_output
    }

    /// Per-call slice-postprocess output collector.
    pub fn slice_postprocess_output(&self) -> &SlicePostprocessCollected {
        &self.slice_postprocess_output
    }

    /// Mutable handle to the per-call slice-postprocess output collector.
    pub fn slice_postprocess_output_mut(&mut self) -> &mut SlicePostprocessCollected {
        &mut self.slice_postprocess_output
    }

    /// Identity of the most recently accessed perimeter region (see field doc).
    pub fn current_perimeter_region(&self) -> Option<&OriginId> {
        self.current_perimeter_region.as_ref()
    }

    /// Override the current perimeter region origin (test/dispatch helper).
    pub fn set_current_perimeter_region(&mut self, origin: Option<OriginId>) {
        self.current_perimeter_region = origin;
    }

    /// Identity of the most recently accessed slice region (see field doc).
    pub fn current_slice_region(&self) -> Option<&OriginId> {
        self.current_slice_region.as_ref()
    }

    /// Override the current slice region origin (test/dispatch helper).
    pub fn set_current_slice_region(&mut self, origin: Option<OriginId>) {
        self.current_slice_region = origin;
    }

    /// Effective perimeter-output origin, with slice-region fallback for
    /// `Layer::Perimeters` guests.
    ///
    /// `PerimeterRegionView` does not exist at `Layer::Perimeters` stage —
    /// guests like `arachne-perimeters` and `classic-perimeters` consume
    /// `SliceRegionView` and write a fresh `PerimeterIR`. With no perimeter
    /// touch site, `current_perimeter_region` is `None`, and origin-tagged
    /// pushes (`push_wall_loop`, `set_infill_areas`, etc.) used to fall
    /// through to the "untagged" path in `convert_perimeter_output`, which
    /// emitted a single `PerimeterRegion` with `object_id = ""`. The host
    /// region-partition then missed the slice-side `(object_id, region_id)`
    /// HashMap lookup and skipped every region, leaving `sparse_infill_area`
    /// empty (the cube "no sparse infill" symptom).
    ///
    /// At `Layer::PerimetersPostProcess` (e.g. seam-placer) the guest reads
    /// `PerimeterRegionView`, `current_perimeter_region` is set, and the
    /// fallback is a no-op.
    pub(crate) fn effective_perimeter_origin(&self) -> Option<OriginId> {
        self.explicit_perimeter_origin
            .clone()
            .or_else(|| self.current_perimeter_region.clone())
            .or_else(|| self.current_slice_region.clone())
    }

    /// Layer proposals collected during a prepass `run-layer-planning` call.
    pub fn layer_plan_proposals(&self) -> &[prepass_layer_planning::LayerProposal] {
        &self.layer_plan_proposals
    }

    /// Mutable access to the layer proposals collector.
    pub fn layer_plan_proposals_mut(&mut self) -> &mut Vec<prepass_layer_planning::LayerProposal> {
        &mut self.layer_plan_proposals
    }

    /// Per-object facet annotations collected during `run-mesh-analysis`.
    pub fn mesh_analysis_annotations(&self) -> &[(String, prepass_mesh_analysis::FacetAnnotation)] {
        &self.mesh_analysis_annotations
    }

    /// Per-object surface groups collected during `run-mesh-analysis`.
    pub fn mesh_analysis_surface_groups(
        &self,
    ) -> &[(String, prepass_mesh_analysis::SurfaceGroupProposal)] {
        &self.mesh_analysis_surface_groups
    }

    /// Seam-plan entries collected during `run-seam-planning`.
    pub fn seam_plan_entries(&self) -> &[prepass_seam_planning::SeamPlanEntry] {
        &self.seam_plan_entries
    }

    /// Support-plan entries collected during `run-support-geometry`.
    pub fn support_plan_entries(&self) -> &[prepass_support_geometry::SupportPlanEntry] {
        &self.support_plan_entries
    }

    /// Optional raft plan collected during `run-support-geometry`.
    pub fn raft_plan(&self) -> Option<&prepass_support_geometry::RaftPlan> {
        self.raft_plan.as_ref()
    }

    /// Diagnostics emitted by the guest during the most recent prepass call.
    pub fn diagnostics(&self) -> &[slicer_ir::Diagnostic] {
        &self.diagnostics
    }

    /// Mutable access to the diagnostics collector.
    pub fn diagnostics_mut(&mut self) -> &mut Vec<slicer_ir::Diagnostic> {
        &mut self.diagnostics
    }

    /// Finalization builder pushes captured during `run-finalization`.
    pub fn finalization_pushes(&self) -> &[FinalizationBuilderPush] {
        &self.finalization_pushes
    }

    /// Layer-collection ordering proposal from `set-entity-order`, if any.
    pub fn layer_collection_proposal(&self) -> Option<&Vec<(u32, bool)>> {
        self.layer_collection_proposal.as_ref()
    }

    /// Runtime IR read paths recorded by view-method instrumentation.
    pub fn runtime_reads(&self) -> &[String] {
        &self.runtime_reads
    }

    /// Batched host-service calls made during this invocation, as
    /// `(ir_path, batch_size)` in call order.
    pub fn batch_calls(&self) -> &[(String, u32)] {
        &self.batch_calls
    }

    /// Turns profile-mark recording on for this call.
    ///
    /// The dispatcher calls this from the store-construction path when the
    /// engine meters fuel. Off by default, so a context built for a
    /// non-profiling run answers `profile-enabled` with `false` and records
    /// nothing even if a guest marks anyway.
    pub fn set_profiling_enabled(&mut self, enabled: bool) {
        self.profiling_enabled = enabled;
    }

    /// Whether profile-mark recording is on for this call.
    pub fn profiling_enabled(&self) -> bool {
        self.profiling_enabled
    }

    /// Scope transitions recorded during this invocation, in emission order.
    pub fn profile_marks(&self) -> &[crate::profiling::ProfileMark] {
        &self.profile_marks
    }

    /// Runtime IR write paths recorded by builder-method instrumentation.
    pub fn runtime_writes(&self) -> &[String] {
        &self.runtime_writes
    }

    /// Host-owned mesh IR used by mesh-query host services, if any.
    pub fn mesh_ir(&self) -> Option<&Arc<MeshIR>> {
        self.mesh_ir.as_ref()
    }

    /// Resource-limiter handle used by the wasmtime store.
    pub fn mem_tracker_mut(&mut self) -> &mut MemTracker {
        &mut self.mem_tracker
    }

    /// Read-only snapshot of the linear-memory tracker for reports.
    pub fn mem_tracker(&self) -> &MemTracker {
        &self.mem_tracker
    }

    /// Replace the per-region held-claim map. Called by the dispatcher after
    /// resolving each region's `ResolvedConfig.{top,bottom,bridge,sparse}_fill_holder`
    /// against the active module's manifest claims.
    pub fn set_held_claims_per_region(
        &mut self,
        map: std::collections::HashMap<OriginId, Vec<String>>,
    ) {
        self.held_claims_per_region = map;
    }

    /// Look up the held-claim set for a specific region. Returns `&[]` when no
    /// entry exists (the SDK convention is that empty `held_claims` means the
    /// module holds no fill claims for this region, so emission is suppressed;
    /// see `slicer-sdk/src/views.rs`).
    pub fn held_claims_for(&self, origin: &OriginId) -> &[String] {
        self.held_claims_per_region
            .get(origin)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Replace the full-origin config map projected from indexed authority.
    pub fn set_config_fields_per_region(
        &mut self,
        map: std::collections::HashMap<OriginId, HashMap<String, ConfigValueStorage>>,
    ) {
        self.config_fields_per_region = map;
    }

    /// Set invocation fields, also used by legacy non-indexed region fallback.
    pub fn set_default_config_fields(&mut self, fields: HashMap<String, ConfigValueStorage>) {
        self.default_config_fields = fields;
    }

    /// Install the host-computed tool/extruder topology for this invocation.
    ///
    /// Every `host-services` topology accessor reads it, and it is what
    /// `config-view.for-tool` / `for-extruder` children are indexed against.
    pub fn set_scoped_config(&mut self, topology: slicer_ir::ConfigTopology) {
        self.tool_topology = topology;
    }

    /// Host-computed logical tool count (WIT `host-services.tool-count`).
    ///
    /// At least `1`: a context with no two-tier authority is a single-tool
    /// machine, never a zero-tool one.
    #[must_use]
    pub fn topology_tool_count(&self) -> u32 {
        self.tool_topology.tool_count.max(1)
    }

    /// Host-computed physical extruder count (WIT `host-services.extruder-count`).
    #[must_use]
    pub fn topology_extruder_count(&self) -> u32 {
        self.tool_topology.extruder_count.max(1)
    }

    /// Physical extruder printing `tool_index` (WIT
    /// `host-services.extruder-for-tool`).
    #[must_use]
    pub fn topology_extruder_for_tool(&self, tool_index: u32) -> Option<u32> {
        self.tool_topology.extruder_for_tool(tool_index)
    }

    /// Canonical lightning width retained for `object_id`, if this invocation
    /// carried one. Missing objects return `None`; a non-float transport value
    /// or conflicting values for the same object are recorded as `NaN` so
    /// requiring that object fails closed, matching native
    /// `canonical_widths_from_views`.
    #[must_use]
    pub fn canonical_lightning_width(&self, object_id: &str) -> Option<f64> {
        self.canonical_lightning_widths.get(object_id).copied()
    }

    /// WIT `config-view.get-float`: the scalar float for `key`, mirroring
    /// `slicer_ir::ConfigView::get_float` (integer elements read as floats, a
    /// literal non-percent `FloatOrPercent` yields its value).
    pub fn config_view_float(
        &mut self,
        view: &Resource<ConfigViewData>,
        key: &str,
    ) -> wasmtime::Result<Option<f64>> {
        let data = self.table.get(view)?;
        Ok(data.fields.get(key).and_then(|value| match value {
            ConfigValueStorage::Float(f) => Some(normalize_subnormal_boundary(*f)),
            ConfigValueStorage::FloatOrPercent {
                value,
                is_percent: false,
            } => Some(normalize_subnormal_boundary(*value)),
            ConfigValueStorage::Int(i) => Some(*i as f64),
            _ => None,
        }))
    }

    /// WIT `config-view.get-float-list`: the whole numeric vector for `key`.
    ///
    /// Mirrors `slicer_ir::ConfigView::get_float_list`: never the
    /// first-element envelope, and `none` for a scalar, an absent key, or a
    /// non-numeric element.
    pub fn config_view_float_list(
        &mut self,
        view: &Resource<ConfigViewData>,
        key: &str,
    ) -> wasmtime::Result<Option<Vec<f64>>> {
        let data = self.table.get(view)?;
        Ok(data.fields.get(key).and_then(|value| match value {
            ConfigValueStorage::FloatList(values) => Some(
                values
                    .iter()
                    .map(|f| normalize_subnormal_boundary(*f))
                    .collect(),
            ),
            _ => None,
        }))
    }

    /// WIT `config-view.get-string-list`: the whole string vector for `key`.
    ///
    /// Mirrors `slicer_ir::ConfigView::get_string_list`, including its empty
    /// list: `ConfigValue::List(vec![])` has no element to type, so
    /// `config_value_to_storage` reads it as `FloatList(vec![])` (the
    /// all-`Float` test holds vacuously) and the native getter answers
    /// `Some(vec![])` for it. Answering `none` here made the two legs disagree.
    pub fn config_view_string_list(
        &mut self,
        view: &Resource<ConfigViewData>,
        key: &str,
    ) -> wasmtime::Result<Option<Vec<String>>> {
        let data = self.table.get(view)?;
        Ok(data.fields.get(key).and_then(|value| match value {
            ConfigValueStorage::StringList(values) => Some(values.clone()),
            ConfigValueStorage::FloatList(values) if values.is_empty() => Some(Vec::new()),
            _ => None,
        }))
    }

    /// WIT `config-view.for-tool`: a flat child view for `tool_index`.
    ///
    /// `none` when this view carries no such slot — out of range, or already a
    /// child (a child is flat, so a module cannot walk tool → extruder → tool).
    pub fn config_view_for_tool(
        &mut self,
        view: &Resource<ConfigViewData>,
        tool_index: u32,
    ) -> wasmtime::Result<Option<Resource<ConfigViewData>>> {
        let child = {
            let data = self.table.get(view)?;
            if data.flat {
                return Ok(None);
            }
            data.tool_fields.get(&tool_index).cloned()
        };
        match child {
            Some(fields) => Ok(Some(self.table.push(ConfigViewData::child(fields))?)),
            None => Ok(None),
        }
    }

    /// WIT `config-view.for-extruder`: a flat child view for `extruder_index`.
    pub fn config_view_for_extruder(
        &mut self,
        view: &Resource<ConfigViewData>,
        extruder_index: u32,
    ) -> wasmtime::Result<Option<Resource<ConfigViewData>>> {
        let child = {
            let data = self.table.get(view)?;
            if data.flat {
                return Ok(None);
            }
            data.extruder_fields.get(&extruder_index).cloned()
        };
        match child {
            Some(fields) => Ok(Some(self.table.push(ConfigViewData::child(fields))?)),
            None => Ok(None),
        }
    }

    /// Clone explicit region authority for a fresh `ConfigViewData` resource.
    /// Missing indexed origins are inconsistent, never invocation defaults.
    pub(crate) fn config_fields_for(
        &self,
        origin: &OriginId,
    ) -> wasmtime::Result<HashMap<String, ConfigValueStorage>> {
        match self.config_fields_per_region.get(origin) {
            Some(fields) => Ok(fields.clone()),
            None if self.indexed_delivery => Err(wasmtime::Error::msg(format!(
                "internal consistency: indexed region has no full-origin config authority: {origin:?}"
            ))),
            None => Ok(self.default_config_fields.clone()),
        }
    }

    /// Returns the Z envelope floor for this layer.
    ///
    /// For catch-up layers the floor is `catchup_z_bottom`; otherwise it is `layer_z`.
    fn z_envelope_floor(&self) -> f32 {
        self.catchup_z_bottom.unwrap_or(self.layer_z)
    }

    /// Returns the Z envelope ceiling for this layer.
    fn z_envelope_ceiling(&self) -> f32 {
        self.z_envelope_floor() + self.effective_layer_height
    }

    /// Validates that `z` is within the Z envelope `[floor, ceiling]` (inclusive).
    ///
    /// Returns `Err` with a descriptive message on violation.
    fn check_z_envelope(&self, z: f32) -> Result<(), String> {
        let floor = self.z_envelope_floor();
        let ceiling = self.z_envelope_ceiling();
        if z < floor {
            Err(format!(
                "Z_ENVELOPE_VIOLATION: Z {} below layer.z floor {}",
                z, floor
            ))
        } else if z > ceiling {
            Err(format!(
                "Z_ENVELOPE_VIOLATION: Z {} above layer.z ceiling {}",
                z, ceiling
            ))
        } else {
            Ok(())
        }
    }

    /// Record a runtime IR write path accessed by the guest.
    pub fn record_write(&mut self, path: &'static str) {
        self.runtime_writes.push(String::from(path));
    }

    /// Push a config-view resource and return its handle.
    pub fn push_config_view(
        &mut self,
        data: ConfigViewData,
    ) -> wasmtime::Result<Resource<ConfigViewData>> {
        // A root view carries the topology it was projected from, so every leg
        // that hands a module its config also gives `host-services` the exact
        // counts (ADR-0075). A flat child never overrides them.
        if !data.flat && data.topology.tool_count > 0 {
            self.tool_topology = data.topology.clone();
        }
        if !data.flat {
            for (key, value) in &data.fields {
                let Some(object_id) =
                    key.strip_prefix(slicer_sdk::host::CANONICAL_LIGHTNING_WIDTH_PREFIX)
                else {
                    continue;
                };
                // Match native `canonical_widths_from_views`: wrong-typed
                // entries become NaN, and conflicting values across root
                // views for the same object also collapse to NaN so requiring
                // that object fails closed instead of last-write-winning.
                let width = match value {
                    ConfigValueStorage::Float(width) => normalize_subnormal_boundary(*width),
                    _ => f64::NAN,
                };
                if let Some(existing) = self.canonical_lightning_widths.get_mut(object_id) {
                    if existing.to_bits() != width.to_bits() {
                        *existing = f64::NAN;
                    }
                } else {
                    self.canonical_lightning_widths
                        .insert(object_id.to_owned(), width);
                }
            }
        }
        Ok(self.table.push(data)?)
    }

    /// Push a slice-region-view resource and return its handle.
    pub fn push_slice_region(
        &mut self,
        data: SliceRegionData,
    ) -> wasmtime::Result<Resource<SliceRegionData>> {
        Ok(self.table.push(data)?)
    }

    /// Push a perimeter-region-view resource and return its handle.
    pub fn push_perimeter_region(
        &mut self,
        data: PerimeterRegionData,
    ) -> wasmtime::Result<Resource<PerimeterRegionData>> {
        Ok(self.table.push(data)?)
    }

    /// Push an infill-output-builder resource and return its handle.
    pub fn push_infill_output_builder(
        &mut self,
    ) -> wasmtime::Result<Resource<InfillOutputBuilderData>> {
        Ok(self.table.push(InfillOutputBuilderData)?)
    }

    /// Push a perimeter-output-builder resource and return its handle.
    pub fn push_perimeter_output_builder(
        &mut self,
    ) -> wasmtime::Result<Resource<PerimeterOutputBuilderData>> {
        Ok(self.table.push(PerimeterOutputBuilderData)?)
    }

    /// Push a support-output-builder resource and return its handle.
    pub fn push_support_output_builder(
        &mut self,
    ) -> wasmtime::Result<Resource<SupportOutputBuilderData>> {
        Ok(self.table.push(SupportOutputBuilderData)?)
    }

    /// Push a gcode-output-builder resource and return its handle.
    pub fn push_gcode_output_builder(
        &mut self,
    ) -> wasmtime::Result<Resource<GcodeOutputBuilderData>> {
        Ok(self.table.push(GcodeOutputBuilderData)?)
    }

    /// Push a layer-collection-builder resource and return its handle.
    /// Resets `layer_collection_proposal` to `None` so a context reused
    /// across two `Layer::PathOptimization` calls cannot leak a stale
    /// proposal from the previous call. Resets the
    /// `host_get_ordered_entities_call_count` counter to `0` so each new
    /// `Layer::PathOptimization` invocation starts a fresh count for the
    /// macro-call-once contract test.
    ///
    /// The `ordered_entities` snapshot is captured by
    /// [`crate::dispatch::project_ordered_entities`] at dispatch time and
    /// stashed on the resource so the host-side
    /// `HostLayerCollectionBuilder::get_ordered_entities` impl can serve
    /// reads from it without re-touching the live arena.
    pub fn push_layer_collection_builder(
        &mut self,
        ordered_entities: Vec<crate::dispatch::OrderedEntityView>,
    ) -> wasmtime::Result<Resource<LayerCollectionBuilderData>> {
        self.layer_collection_proposal = None;
        self.anchored_events.collection = None;
        self.host_get_ordered_entities_call_count = 0;
        Ok(self
            .table
            .push(LayerCollectionBuilderData { ordered_entities })?)
    }

    /// Test-only accessor for the
    /// `host_get_ordered_entities_call_count` counter. Used by the
    /// host-side macro-call-once test to verify that the SDK macro
    /// drain hits the WIT host exactly once per
    /// `Layer::PathOptimization` invocation regardless of how many
    /// times the module's trait method is called.
    #[doc(hidden)]
    pub fn host_get_ordered_entities_call_count(&self) -> u32 {
        self.host_get_ordered_entities_call_count
    }

    /// Push a paint-region-layer-view resource and return its handle.
    pub fn push_paint_region_layer_view(
        &mut self,
        data: PaintRegionLayerData,
    ) -> wasmtime::Result<Resource<PaintRegionLayerData>> {
        Ok(self.table.push(data)?)
    }

    /// Push a support-query-view resource and return its handle.
    pub fn push_support_query_view(
        &mut self,
        data: SupportQueryViewData,
    ) -> wasmtime::Result<Resource<SupportQueryViewData>> {
        Ok(self.table.push(data)?)
    }

    // ── Prepass world resource pushers ──────────────────────────────

    /// Push a mesh-analysis-output resource (prepass world).
    pub fn push_mesh_analysis_output(
        &mut self,
    ) -> wasmtime::Result<Resource<prepass_mesh_analysis::MeshAnalysisOutput>> {
        let rep = self.table.push(MeshAnalysisOutputData)?;
        Ok(Resource::new_own(rep.rep()))
    }

    /// Push a layer-plan-output resource (prepass world).
    pub fn push_layer_plan_output(
        &mut self,
    ) -> wasmtime::Result<Resource<prepass_layer_planning::LayerPlanOutput>> {
        let rep = self.table.push(LayerPlanOutputData)?;
        Ok(Resource::new_own(rep.rep()))
    }

    /// Push a seam-planning-output resource (prepass world). The
    /// returned handle is what the host passes into
    /// `run-seam-planning`; guest calls to `push-seam-plan` go
    /// through `HostSeamPlanningOutput::push_seam_plan` below,
    /// which appends entries to `seam_plan_entries`.
    pub fn push_seam_planning_output(
        &mut self,
    ) -> wasmtime::Result<Resource<prepass_seam_planning::SeamPlanningOutput>> {
        let rep = self.table.push(SeamPlanningOutputData)?;
        Ok(Resource::new_own(rep.rep()))
    }

    /// Push a seam-planning-view resource containing the committed active
    /// SliceIR regions for the whole print.
    pub fn push_seam_planning_view(
        &mut self,
        data: SeamPlanningViewData,
    ) -> wasmtime::Result<Resource<prepass_seam_planning::SeamPlanningView>> {
        let rep = self.table.push(data)?;
        Ok(Resource::new_own(rep.rep()))
    }

    /// Push a prepass `slice-postprocess-output` builder resource. Guest
    /// `set-*` calls land on the `prepass_slice_*_updates` fields.
    pub fn push_prepass_slice_postprocess_output(
        &mut self,
    ) -> wasmtime::Result<Resource<prepass_slice_postprocess::SlicePostprocessOutput>> {
        let rep = self.table.push(SlicePostprocessOutputData)?;
        Ok(Resource::new_own(rep.rep()))
    }

    /// Push a prepass `slice-postprocess-view` resource holding the
    /// whole-print committed `SliceIR` projection.
    pub fn push_prepass_slice_postprocess_view(
        &mut self,
        data: SlicePostprocessViewData,
    ) -> wasmtime::Result<Resource<prepass_slice_postprocess::SlicePostprocessView>> {
        let rep = self.table.push(data)?;
        Ok(Resource::new_own(rep.rep()))
    }

    /// Push a `support-geometry-output` builder resource.
    ///
    /// The returned handle is what the host passes into
    /// `run-support-geometry`; guest calls to `push-support-plan-entry` go
    /// through `HostSupportGeometryOutput::push_support_plan_entry` below,
    /// which appends entries to `support_plan_entries`.
    pub fn push_support_geometry_output(
        &mut self,
    ) -> wasmtime::Result<Resource<prepass_support_geometry::SupportGeometryOutput>> {
        let rep = self.table.push(SupportGeometryOutputData)?;
        Ok(Resource::new_own(rep.rep()))
    }

    // ── Finalization world resource pushers ─────────────────────────

    /// Push a finalization-output-builder resource (finalization world).
    pub fn push_finalization_output_builder(
        &mut self,
    ) -> wasmtime::Result<Resource<finalization_types::FinalizationOutputBuilder>> {
        let rep = self.table.push(FinalizationOutputBuilderData::default())?;
        Ok(Resource::new_own(rep.rep()))
    }

    /// Push one `LayerCollectionView` resource built from a completed
    /// `LayerCollectionIR`. Returns the typed wit-bindgen handle so it
    /// can be forwarded into `call_run_finalization` as part of the
    /// `list<layer-collection-view>` parameter.
    ///
    /// Also captures the layer into `finalization_layer_snapshot` so that
    /// `get_ordered_entities` can serve synchronous read-backs against the
    /// pre-apply layer state during the finalization call.
    pub fn push_finalization_layer_view(
        &mut self,
        ir: &slicer_ir::LayerCollectionIR,
    ) -> wasmtime::Result<Resource<finalization_types::LayerCollectionView>> {
        let ordered_entities = Arc::new(ir.ordered_entities.clone());
        self.push_finalization_layer_view_shared(ir, ordered_entities)
    }

    /// Push one `LayerCollectionView` resource sharing a caller-owned
    /// `Arc<Vec<PrintEntity>>` so finalization dispatch avoids deep-cloning
    /// and dropping the full layer stack per module.
    pub fn push_finalization_layer_view_shared(
        &mut self,
        ir: &slicer_ir::LayerCollectionIR,
        ordered_entities: Arc<Vec<slicer_ir::PrintEntity>>,
    ) -> wasmtime::Result<Resource<finalization_types::LayerCollectionView>> {
        let data = LayerCollectionViewData::from_ir_shared(ir, ordered_entities);
        self.finalization_layer_snapshot
            .push((ir.global_layer_index, Arc::clone(&data.ordered_entities)));
        let rep = self.table.push(data)?;
        Ok(Resource::new_own(rep.rep()))
    }

    /// Drain captured pushes collected by the finalization output
    /// builder. Reads from `finalization_pushes` (populated by the
    /// builder's `drop` handler) rather than from the builder's
    /// resource-table entry, which wit-bindgen has already reclaimed
    /// by the time this function is called (guest owns the resource
    /// handle; dropping it moves captured data onto the context).
    pub fn drain_finalization_output_builder(&mut self) -> Vec<FinalizationBuilderPush> {
        std::mem::take(&mut self.finalization_pushes)
    }

    // ── Postpass world resource pushers ─────────────────────────────

    /// Push a gcode-output-builder resource (postpass world).
    pub fn push_postpass_gcode_output_builder(
        &mut self,
    ) -> wasmtime::Result<Resource<postpass_types::GcodeOutputBuilder>> {
        let rep = self.table.push(PostpassGcodeOutputBuilderData)?;
        Ok(Resource::new_own(rep.rep()))
    }
}

const MESH_QUERY_EPSILON: f32 = 1.0e-4;

#[cfg(feature = "wasmtime")]
fn object_not_found_error(service: &str, object_id: &str) -> wasmtime::Error {
    wasmtime::Error::msg(format!(
        "OBJECT_NOT_FOUND: host-service {service} could not find object '{object_id}'"
    ))
}

#[cfg(feature = "wasmtime")]
fn lookup_object_mesh<'a>(
    ctx: &'a HostExecutionContext,
    service: &str,
    object_id: &str,
) -> wasmtime::Result<Option<&'a slicer_ir::ObjectMesh>> {
    let Some(mesh_ir) = ctx.mesh_ir.as_ref() else {
        return Ok(None);
    };

    mesh_ir
        .objects
        .iter()
        .find(|object| object.id == object_id)
        .map(Some)
        .ok_or_else(|| object_not_found_error(service, object_id))
}

pub(crate) fn transform_mesh_point(
    transform: &slicer_ir::Transform3d,
    point: &slicer_ir::Point3,
) -> slicer_ir::Point3 {
    let matrix = &transform.matrix;
    if slicer_ir::Transform3d::is_all_zero_matrix(matrix) {
        return *point;
    }

    let x = f64::from(point.x);
    let y = f64::from(point.y);
    let z = f64::from(point.z);
    let transformed_x = matrix[0] * x + matrix[4] * y + matrix[8] * z + matrix[12];
    let transformed_y = matrix[1] * x + matrix[5] * y + matrix[9] * z + matrix[13];
    let transformed_z = matrix[2] * x + matrix[6] * y + matrix[10] * z + matrix[14];
    let transformed_w = matrix[3] * x + matrix[7] * y + matrix[11] * z + matrix[15];

    if transformed_w != 0.0 && transformed_w != 1.0 {
        return slicer_ir::Point3 {
            x: (transformed_x / transformed_w) as f32,
            y: (transformed_y / transformed_w) as f32,
            z: (transformed_z / transformed_w) as f32,
        };
    }

    slicer_ir::Point3 {
        x: transformed_x as f32,
        y: transformed_y as f32,
        z: transformed_z as f32,
    }
}

fn point3_to_array(point: slicer_ir::Point3) -> [f32; 3] {
    [point.x, point.y, point.z]
}

fn sub(left: [f32; 3], right: [f32; 3]) -> [f32; 3] {
    [left[0] - right[0], left[1] - right[1], left[2] - right[2]]
}

fn dot(left: [f32; 3], right: [f32; 3]) -> f32 {
    left[0] * right[0] + left[1] * right[1] + left[2] * right[2]
}

fn cross(left: [f32; 3], right: [f32; 3]) -> [f32; 3] {
    [
        left[1] * right[2] - left[2] * right[1],
        left[2] * right[0] - left[0] * right[2],
        left[0] * right[1] - left[1] * right[0],
    ]
}

fn triangle_vertices(
    object: &slicer_ir::ObjectMesh,
    triangle: &[u32],
) -> Option<[slicer_ir::Point3; 3]> {
    if triangle.len() != 3 {
        return None;
    }

    let a = object.mesh.vertices.get(triangle[0] as usize)?;
    let b = object.mesh.vertices.get(triangle[1] as usize)?;
    let c = object.mesh.vertices.get(triangle[2] as usize)?;
    Some([
        transform_mesh_point(&object.transform, a),
        transform_mesh_point(&object.transform, b),
        transform_mesh_point(&object.transform, c),
    ])
}

fn raycast_vertical_triangle(
    triangle: [slicer_ir::Point3; 3],
    x: f32,
    y: f32,
    start_z: f32,
) -> Option<f32> {
    raycast_vertical_triangle_distance(triangle, x, y, start_z, -1.0)
        .map(|distance| start_z - distance)
}

fn raycast_vertical_triangle_distance(
    triangle: [slicer_ir::Point3; 3],
    x: f32,
    y: f32,
    start_z: f32,
    direction_z: f32,
) -> Option<f32> {
    let origin = [x, y, start_z];
    let direction = [0.0, 0.0, direction_z];
    let a = point3_to_array(triangle[0]);
    let b = point3_to_array(triangle[1]);
    let c = point3_to_array(triangle[2]);
    let edge1 = sub(b, a);
    let edge2 = sub(c, a);
    let pvec = cross(direction, edge2);
    let det = dot(edge1, pvec);
    if det.abs() < MESH_QUERY_EPSILON {
        return None;
    }

    let inv_det = 1.0 / det;
    let tvec = sub(origin, a);
    let u = dot(tvec, pvec) * inv_det;
    if !(-MESH_QUERY_EPSILON..=1.0 + MESH_QUERY_EPSILON).contains(&u) {
        return None;
    }

    let qvec = cross(tvec, edge1);
    let v = dot(direction, qvec) * inv_det;
    if v < -MESH_QUERY_EPSILON || u + v > 1.0 + MESH_QUERY_EPSILON {
        return None;
    }

    let distance = dot(edge2, qvec) * inv_det;
    if distance < -MESH_QUERY_EPSILON {
        return None;
    }

    Some(distance.max(0.0))
}

fn triangle_unit_normal(triangle: [slicer_ir::Point3; 3]) -> Option<[f32; 3]> {
    let a = point3_to_array(triangle[0]);
    let b = point3_to_array(triangle[1]);
    let c = point3_to_array(triangle[2]);
    let edge1 = sub(b, a);
    let edge2 = sub(c, a);
    let normal = cross(edge1, edge2);
    let magnitude = dot(normal, normal).sqrt();
    if magnitude <= MESH_QUERY_EPSILON {
        return None;
    }

    Some([
        normal[0] / magnitude,
        normal[1] / magnitude,
        normal[2] / magnitude,
    ])
}

fn point_on_triangle(point: slicer_ir::Point3, triangle: [slicer_ir::Point3; 3]) -> bool {
    let a = point3_to_array(triangle[0]);
    let b = point3_to_array(triangle[1]);
    let c = point3_to_array(triangle[2]);
    let p = point3_to_array(point);
    let edge1 = sub(b, a);
    let edge2 = sub(c, a);
    let normal = cross(edge1, edge2);
    let normal_length = dot(normal, normal).sqrt();
    if normal_length <= MESH_QUERY_EPSILON {
        return false;
    }

    let ap = sub(p, a);
    let plane_distance = dot(normal, ap).abs() / normal_length;
    if plane_distance > MESH_QUERY_EPSILON {
        return false;
    }

    let d00 = dot(edge1, edge1);
    let d01 = dot(edge1, edge2);
    let d11 = dot(edge2, edge2);
    let d20 = dot(ap, edge1);
    let d21 = dot(ap, edge2);
    let denom = d00 * d11 - d01 * d01;
    if denom.abs() <= MESH_QUERY_EPSILON {
        return false;
    }

    let v = (d11 * d20 - d01 * d21) / denom;
    let w = (d00 * d21 - d01 * d20) / denom;
    let u = 1.0 - v - w;

    u >= -MESH_QUERY_EPSILON
        && v >= -MESH_QUERY_EPSILON
        && w >= -MESH_QUERY_EPSILON
        && u <= 1.0 + MESH_QUERY_EPSILON
        && v <= 1.0 + MESH_QUERY_EPSILON
        && w <= 1.0 + MESH_QUERY_EPSILON
}

// Shared bodies for the singular and batched geometry services.
//
// Each singular host service and its `-batch` counterpart must compute exactly
// the same thing; these are factored out so the two cannot drift apart. The
// mesh-query bodies additionally take an already-resolved `&ObjectMesh` rather
// than the host context, so the batched forms can run them concurrently: they
// borrow only the mesh and touch no host state.

fn ir_join(join: hs::OffsetJoinType) -> slicer_core::polygon_ops::OffsetJoinType {
    match join {
        hs::OffsetJoinType::Miter => slicer_core::polygon_ops::OffsetJoinType::Miter,
        hs::OffsetJoinType::Round => slicer_core::polygon_ops::OffsetJoinType::Round,
        hs::OffsetJoinType::Square => slicer_core::polygon_ops::OffsetJoinType::Square,
    }
}

fn ir_clip_op(op: hs::ClipOperation) -> slicer_core::polygon_ops::ClipOperation {
    match op {
        hs::ClipOperation::Union => slicer_core::polygon_ops::ClipOperation::Union,
        hs::ClipOperation::Intersection => slicer_core::polygon_ops::ClipOperation::Intersection,
        hs::ClipOperation::Difference => slicer_core::polygon_ops::ClipOperation::Difference,
        hs::ClipOperation::Xor => slicer_core::polygon_ops::ClipOperation::Xor,
    }
}

/// Total input vertices across a polygon set: the cost unit the batched
/// clipper-backed services estimate work in (see `crate::batch`).
fn expolygon_vertex_count(polygons: &[ExPolygon]) -> u64 {
    polygons
        .iter()
        .map(|p| {
            (p.contour.points.len() + p.holes.iter().map(|h| h.points.len()).sum::<usize>()) as u64
        })
        .sum()
}

/// Production native [`slicer_sdk::host::MeshSource`] backed by a `MeshIR`.
///
/// Answers `raycast_z_down`, `surface_normal_at` and `object_bounds` through
/// the same `*_against` helpers the WASM host services use, so native and WASM
/// dispatch answers are identical by construction.
pub struct NativeMeshSource {
    /// The mesh IR queried by object id.
    pub mesh: std::sync::Arc<slicer_ir::MeshIR>,
}

impl slicer_sdk::host::MeshSource for NativeMeshSource {
    fn raycast_z_down(&self, object_id: &str, x: f32, y: f32, start_z: f32) -> Option<f32> {
        let object = self
            .mesh
            .objects
            .iter()
            .find(|candidate| candidate.id == object_id)?;
        raycast_z_down_against(object, x, y, start_z)
    }

    fn surface_normal_at(
        &self,
        object_id: &str,
        x: f32,
        y: f32,
        z: f32,
    ) -> Option<slicer_ir::Point3> {
        let object = self
            .mesh
            .objects
            .iter()
            .find(|candidate| candidate.id == object_id)?;
        surface_normal_at_against(object, x, y, z)
    }

    fn raycast_z_up_hit(
        &self,
        object_id: &str,
        x: f32,
        y: f32,
        start_z: f32,
    ) -> Option<slicer_sdk::host::RaycastHit> {
        let object = self
            .mesh
            .objects
            .iter()
            .find(|candidate| candidate.id == object_id)?;
        raycast_z_up_hit_against(object, x, y, start_z).map(|hit| slicer_sdk::host::RaycastHit {
            distance: hit.distance,
            normal: hit.normal,
        })
    }

    fn object_bounds(&self, object_id: &str) -> Option<slicer_ir::BoundingBox3> {
        let object = self
            .mesh
            .objects
            .iter()
            .find(|candidate| candidate.id == object_id)?;
        object_bounds_against(object)
    }
}

pub(crate) fn raycast_z_down_against(
    object: &slicer_ir::ObjectMesh,
    x: f32,
    y: f32,
    start_z: f32,
) -> Option<f32> {
    let mut best_hit = None;
    for triangle in object.mesh.indices.as_chunks::<3>().0 {
        let Some(vertices) = triangle_vertices(object, triangle) else {
            continue;
        };
        let Some(hit_z) = raycast_vertical_triangle(vertices, x, y, start_z) else {
            continue;
        };
        if hit_z > start_z + MESH_QUERY_EPSILON {
            continue;
        }
        if best_hit.is_none_or(|current| hit_z > current) {
            best_hit = Some(hit_z);
        }
    }
    best_hit
}

/// Nearest upward (`+Z`) ray hit against an object mesh: distance from
/// `start_z` along `+Z` and the hit triangle's unit normal (ADR-0081).
#[derive(Debug, Clone, Copy)]
pub(crate) struct MeshRaycastHit {
    pub distance: f32,
    pub normal: slicer_ir::Point3,
}

pub(crate) fn raycast_z_up_hit_against(
    object: &slicer_ir::ObjectMesh,
    x: f32,
    y: f32,
    start_z: f32,
) -> Option<MeshRaycastHit> {
    let mut best_hit: Option<MeshRaycastHit> = None;
    for triangle in object.mesh.indices.as_chunks::<3>().0 {
        let Some(vertices) = triangle_vertices(object, triangle) else {
            continue;
        };
        let Some(distance) = raycast_vertical_triangle_distance(vertices, x, y, start_z, 1.0)
        else {
            continue;
        };
        let Some(normal) = triangle_unit_normal(vertices) else {
            continue;
        };
        let hit = MeshRaycastHit {
            distance,
            normal: slicer_ir::Point3 {
                x: normal[0],
                y: normal[1],
                z: normal[2],
            },
        };
        if best_hit.is_none_or(|current| distance < current.distance) {
            best_hit = Some(hit);
        }
    }
    best_hit
}

pub(crate) fn surface_normal_at_against(
    object: &slicer_ir::ObjectMesh,
    x: f32,
    y: f32,
    z: f32,
) -> Option<slicer_ir::Point3> {
    let query_point = slicer_ir::Point3 { x, y, z };
    for triangle in object.mesh.indices.as_chunks::<3>().0 {
        let Some(vertices) = triangle_vertices(object, triangle) else {
            continue;
        };
        if !point_on_triangle(query_point, vertices) {
            continue;
        }
        let Some(normal) = triangle_unit_normal(vertices) else {
            continue;
        };
        return Some(slicer_ir::Point3 {
            x: normal[0],
            y: normal[1],
            z: normal[2],
        });
    }
    None
}

#[cfg(feature = "wasmtime")]
fn raycast_z_down_mesh_query(
    ctx: &mut HostExecutionContext,
    object_id: &str,
    x: f32,
    y: f32,
    start_z: f32,
) -> wasmtime::Result<Option<f32>> {
    ctx.runtime_reads.push(String::from("MeshIR"));
    let Some(object) = lookup_object_mesh(ctx, "raycast-z-down", object_id)? else {
        return Ok(None);
    };
    Ok(raycast_z_down_against(object, x, y, start_z))
}

#[cfg(feature = "wasmtime")]
fn raycast_z_up_hit_mesh_query(
    ctx: &mut HostExecutionContext,
    object_id: &str,
    x: f32,
    y: f32,
    start_z: f32,
) -> wasmtime::Result<Option<slicer_sdk::host::RaycastHit>> {
    ctx.runtime_reads.push(String::from("MeshIR"));
    let Some(object) = lookup_object_mesh(ctx, "raycast-z-up-hit", object_id)? else {
        return Ok(None);
    };
    Ok(
        raycast_z_up_hit_against(object, x, y, start_z).map(|hit| slicer_sdk::host::RaycastHit {
            distance: hit.distance,
            normal: hit.normal,
        }),
    )
}

#[cfg(feature = "wasmtime")]
fn surface_normal_at_mesh_query(
    ctx: &mut HostExecutionContext,
    object_id: &str,
    x: f32,
    y: f32,
    z: f32,
) -> wasmtime::Result<Option<slicer_ir::Point3>> {
    ctx.runtime_reads.push(String::from("MeshIR"));
    let Some(object) = lookup_object_mesh(ctx, "surface-normal-at", object_id)? else {
        return Ok(None);
    };
    Ok(surface_normal_at_against(object, x, y, z))
}

#[cfg(feature = "wasmtime")]
fn object_bounds_mesh_query(
    ctx: &mut HostExecutionContext,
    object_id: &str,
) -> wasmtime::Result<slicer_ir::BoundingBox3> {
    ctx.runtime_reads.push(String::from("MeshIR"));
    // Missing mesh data and missing object both return OBJECT_NOT_FOUND.
    let mesh_ir = ctx
        .mesh_ir
        .as_ref()
        .ok_or_else(|| object_not_found_error("object-bounds", object_id))?;
    let object = mesh_ir
        .objects
        .iter()
        .find(|candidate| candidate.id == object_id)
        .ok_or_else(|| object_not_found_error("object-bounds", object_id))?;

    object_bounds_against(object).ok_or_else(|| {
        wasmtime::Error::msg(format!(
            "host-service object-bounds could not compute bounds for empty mesh '{object_id}'"
        ))
    })
}

pub(crate) fn object_bounds_against(
    object: &slicer_ir::ObjectMesh,
) -> Option<slicer_ir::BoundingBox3> {
    let mut vertices = object
        .mesh
        .vertices
        .iter()
        .map(|vertex| transform_mesh_point(&object.transform, vertex));
    let first_vertex = vertices.next()?;

    let mut min = first_vertex;
    let mut max = first_vertex;
    for vertex in vertices {
        min.x = min.x.min(vertex.x);
        min.y = min.y.min(vertex.y);
        min.z = min.z.min(vertex.z);
        max.x = max.x.max(vertex.x);
        max.y = max.y.max(vertex.y);
        max.z = max.z.max(vertex.z);
    }

    Some(slicer_ir::BoundingBox3 { min, max })
}

// ── Host trait implementations ──────────────────────────────────────────

use layer_perimeters::slicer::common::host_services as hs;
// Aliased to `prof` so it cannot be confused with `crate::profiling`, which is
// the host-side data model rather than the generated WIT bindings.
use layer_perimeters::slicer::common::profiling as prof;
use layer_perimeters::slicer::config::config_types as ct;
use layer_perimeters::slicer::ir_handles::ir_handles as ir;
use layer_perimeters::slicer::types::geometry as geo;

/// Test-only observation point for the decoded WIT input to the Arachne host
/// service. The capture happens before `ArachneParams` is constructed, so it
/// cannot observe a value reconstructed from module output.
#[doc(hidden)]
pub static HOST_ARACHNE_WALL_SEQUENCE_CAPTURE: std::sync::Mutex<Vec<hs::WallSequence>> =
    std::sync::Mutex::new(Vec::new());

// `module-errors` only contains a record (no functions/resources),
// so the generated Host trait is empty and requires a trivial impl.
// Now sourced from canonical slicer:common/module-errors package.
#[cfg(feature = "wasmtime")]
impl layer_perimeters::slicer::common::module_errors::Host for HostExecutionContext {}

#[cfg(feature = "wasmtime")]
impl geo::Host for HostExecutionContext {}

// ── Fuel profiling (ADR-0055) ───────────────────────────────────────────

#[cfg(feature = "wasmtime")]
impl crate::instance::FuelSampleSink for HostExecutionContext {
    fn record_host_entry_fuel(&mut self, consumed: u64) {
        self.host_entry_fuel = consumed;
    }
}

#[cfg(feature = "wasmtime")]
impl prof::Host for HostExecutionContext {
    fn profile_enabled(&mut self) -> wasmtime::Result<bool> {
        Ok(self.profiling_enabled)
    }

    fn profile_register(&mut self, name: String) -> wasmtime::Result<u32> {
        // Registration is answered even with profiling off: a guest sink is
        // free to build its id table up front and only then discover, via
        // `profile-enabled`, that it has nothing to report.
        Ok(crate::profiling::register_scope(&name))
    }

    fn profile_mark(&mut self, scope: u32, edge: prof::MarkEdge) -> wasmtime::Result<()> {
        if !self.profiling_enabled {
            return Ok(());
        }
        let edge = match edge {
            prof::MarkEdge::Enter => crate::profiling::MarkEdge::Enter,
            prof::MarkEdge::Exit => crate::profiling::MarkEdge::Exit,
        };
        match edge {
            crate::profiling::MarkEdge::Enter => self.profile_stack.push(scope),
            crate::profiling::MarkEdge::Exit => {
                // Drop an exit that does not close the innermost open scope.
                // Recording it would hand the fold a bracket sequence it cannot
                // interpret, and the cost of the enclosing scope would silently
                // absorb the mismatch.
                if self.profile_stack.last() != Some(&scope) {
                    return Ok(());
                }
                self.profile_stack.pop();
            }
        }
        // `host_entry_fuel` was refreshed by the store's `call_hook` on the way
        // into this very function, so it is the fuel reading for this mark.
        // Zero when fuel is not metered, which cannot happen here because
        // `profiling_enabled` implies it is.
        self.profile_marks.push(crate::profiling::ProfileMark {
            scope,
            edge,
            fuel: self.host_entry_fuel,
            wall_ns: self.start_time.elapsed().as_nanos() as u64,
        });
        Ok(())
    }
}

fn ir_point3_to_layer(point: slicer_ir::Point3) -> Point3 {
    Point3 {
        x: point.x,
        y: point.y,
        z: point.z,
    }
}

fn ir_bounds_to_layer(bounds: slicer_ir::BoundingBox3) -> BoundingBox3 {
    BoundingBox3 {
        min: ir_point3_to_layer(bounds.min),
        max: ir_point3_to_layer(bounds.max),
    }
}

#[cfg(feature = "wasmtime")]
impl hs::Host for HostExecutionContext {
    fn log(&mut self, level: hs::LogLevel, message: String) -> wasmtime::Result<()> {
        let level_str = match level {
            hs::LogLevel::Trace => "trace",
            hs::LogLevel::Debug => "debug",
            hs::LogLevel::Info => "info",
            hs::LogLevel::Warn => "warn",
            hs::LogLevel::Error => "error",
        };
        self.log_messages.push((level_str.to_string(), message));
        Ok(())
    }

    fn raycast_z_down(
        &mut self,
        object_id: hs::ObjectId,
        x: f32,
        y: f32,
        start_z: f32,
    ) -> wasmtime::Result<Option<f32>> {
        raycast_z_down_mesh_query(self, &object_id, x, y, start_z)
    }

    fn surface_normal_at(
        &mut self,
        object_id: hs::ObjectId,
        x: f32,
        y: f32,
        z: f32,
    ) -> wasmtime::Result<Option<Point3>> {
        Ok(surface_normal_at_mesh_query(self, &object_id, x, y, z)?.map(ir_point3_to_layer))
    }

    fn raycast_z_up_hit(
        &mut self,
        object_id: hs::ObjectId,
        x: f32,
        y: f32,
        start_z: f32,
    ) -> wasmtime::Result<Option<hs::RaycastHit>> {
        Ok(
            raycast_z_up_hit_mesh_query(self, &object_id, x, y, start_z)?.map(|hit| {
                hs::RaycastHit {
                    distance: hit.distance,
                    normal: ir_point3_to_layer(hit.normal),
                }
            }),
        )
    }

    fn object_bounds(&mut self, object_id: hs::ObjectId) -> wasmtime::Result<BoundingBox3> {
        Ok(ir_bounds_to_layer(object_bounds_mesh_query(
            self, &object_id,
        )?))
    }

    fn clip_polygons(
        &mut self,
        subject: Vec<ExPolygon>,
        clip: Vec<ExPolygon>,
        op: hs::ClipOperation,
    ) -> wasmtime::Result<Vec<ExPolygon>> {
        let ir_subject = wit_to_ir_expolygons(&subject);
        let ir_clip = wit_to_ir_expolygons(&clip);
        let result = slicer_core::polygon_ops::clip_polygons(&ir_subject, &ir_clip, ir_clip_op(op));
        Ok(ir_to_wit_expolygons(&result))
    }

    fn offset_polygons(
        &mut self,
        polygons: Vec<ExPolygon>,
        delta_mm: f32,
        join: hs::OffsetJoinType,
        arc_tolerance_mm: f32,
        miter_limit: Option<f32>,
    ) -> wasmtime::Result<Vec<ExPolygon>> {
        let ir_polys = wit_to_ir_expolygons(&polygons);
        let result = match miter_limit {
            Some(miter_limit) => slicer_core::polygon_ops::offset_with_miter_limit(
                &ir_polys,
                delta_mm,
                ir_join(join),
                miter_limit,
                arc_tolerance_mm,
            ),
            None => slicer_core::polygon_ops::offset(
                &ir_polys,
                delta_mm,
                ir_join(join),
                arc_tolerance_mm,
            ),
        };
        Ok(ir_to_wit_expolygons(&result))
    }

    fn hatch_areas(
        &mut self,
        areas: Vec<ExPolygon>,
        spacing_mm: f32,
        angle_degrees: f32,
    ) -> wasmtime::Result<Vec<Polygon>> {
        let lines = slicer_core::polygon_ops::hatch_areas(
            &wit_to_ir_expolygons(&areas),
            spacing_mm,
            angle_degrees,
        );
        Ok(lines
            .into_iter()
            .map(|line| Polygon {
                points: vec![
                    Point2 {
                        x: line.start.x,
                        y: line.start.y,
                    },
                    Point2 {
                        x: line.end.x,
                        y: line.end.y,
                    },
                ],
            })
            .collect())
    }

    fn simplify_polygon(
        &mut self,
        polygon: Polygon,
        tolerance_mm: f32,
    ) -> wasmtime::Result<Polygon> {
        let ring = slicer_ir::Polygon {
            points: polygon
                .points
                .iter()
                .map(|p| slicer_ir::Point2 { x: p.x, y: p.y })
                .collect(),
        };
        let simplified = slicer_core::polygon_ops::simplify_polygon_mm(&ring, tolerance_mm);
        Ok(Polygon {
            points: simplified
                .points
                .iter()
                .map(|p| Point2 { x: p.x, y: p.y })
                .collect(),
        })
    }

    fn offset_polygons_batch(
        &mut self,
        requests: Vec<hs::OffsetRequest>,
    ) -> wasmtime::Result<Vec<Vec<ExPolygon>>> {
        let (results, _mode) = crate::batch::map_batch(
            &requests,
            |r| expolygon_vertex_count(&r.polygons),
            |r| {
                let ir_polys = wit_to_ir_expolygons(&r.polygons);
                let result = match r.miter_limit {
                    Some(miter_limit) => slicer_core::polygon_ops::offset_with_miter_limit(
                        &ir_polys,
                        r.delta_mm,
                        ir_join(r.join),
                        miter_limit,
                        r.arc_tolerance_mm,
                    ),
                    None => slicer_core::polygon_ops::offset(
                        &ir_polys,
                        r.delta_mm,
                        ir_join(r.join),
                        r.arc_tolerance_mm,
                    ),
                };
                ir_to_wit_expolygons(&result)
            },
        );
        Ok(results)
    }

    fn clip_polygons_batch(
        &mut self,
        requests: Vec<hs::ClipRequest>,
    ) -> wasmtime::Result<Vec<Vec<ExPolygon>>> {
        let (results, _mode) = crate::batch::map_batch(
            &requests,
            |r| expolygon_vertex_count(&r.subject) + expolygon_vertex_count(&r.clip),
            |r| {
                let ir_subject = wit_to_ir_expolygons(&r.subject);
                let ir_clip = wit_to_ir_expolygons(&r.clip);
                let op = ir_clip_op(r.op);
                let result = if op == slicer_core::polygon_ops::ClipOperation::Union
                    && ir_subject.len() + ir_clip.len()
                        > slicer_core::polygon_ops::DEFAULT_SPATIAL_UNION_CHUNK_SIZE
                {
                    slicer_core::polygon_ops::union_spatial_tree(&ir_subject, &ir_clip)
                } else {
                    slicer_core::polygon_ops::clip_polygons(&ir_subject, &ir_clip, op)
                };
                ir_to_wit_expolygons(&result)
            },
        );
        Ok(results)
    }

    fn simplify_polygon_batch(
        &mut self,
        requests: Vec<hs::SimplifyRequest>,
    ) -> wasmtime::Result<Vec<Polygon>> {
        let (results, _mode) = crate::batch::map_batch(
            &requests,
            |r| r.polygon.points.len() as u64,
            |r| {
                let ring = slicer_ir::Polygon {
                    points: r
                        .polygon
                        .points
                        .iter()
                        .map(|p| slicer_ir::Point2 { x: p.x, y: p.y })
                        .collect(),
                };
                let simplified =
                    slicer_core::polygon_ops::simplify_polygon_mm(&ring, r.tolerance_mm);
                Polygon {
                    points: simplified
                        .points
                        .iter()
                        .map(|p| Point2 { x: p.x, y: p.y })
                        .collect(),
                }
            },
        );
        Ok(results)
    }

    fn raycast_z_down_batch(
        &mut self,
        requests: Vec<hs::RaycastRequest>,
    ) -> wasmtime::Result<Vec<Option<f32>>> {
        // One audit entry for the whole batch rather than one per ray - see
        // `HostExecutionContext::batch_calls`.
        self.runtime_reads.push(String::from("MeshIR"));
        self.batch_calls
            .push((String::from("MeshIR"), requests.len() as u32));

        // Resolve every object first, on this thread. `lookup_object_mesh`
        // borrows the context immutably, so the fan-out below holds only shared
        // borrows. A missing object is an error in the singular form; keep that,
        // and raise the first one in request order so the failure does not
        // depend on scheduling.
        let mut resolved: Vec<Option<&slicer_ir::ObjectMesh>> = Vec::with_capacity(requests.len());
        for request in &requests {
            resolved.push(lookup_object_mesh(
                self,
                "raycast-z-down",
                &request.object_id,
            )?);
        }

        let items: Vec<(&hs::RaycastRequest, Option<&slicer_ir::ObjectMesh>)> =
            requests.iter().zip(resolved).collect();
        let (results, _mode) = crate::batch::map_batch(
            &items,
            |(_, object)| object.map_or(0, |o| (o.mesh.indices.len() / 3) as u64),
            |(request, object)| {
                object
                    .and_then(|o| raycast_z_down_against(o, request.x, request.y, request.start_z))
            },
        );
        Ok(results)
    }

    fn raycast_z_up_hit_batch(
        &mut self,
        requests: Vec<hs::RaycastRequest>,
    ) -> wasmtime::Result<Vec<Option<hs::RaycastHit>>> {
        self.runtime_reads.push(String::from("MeshIR"));
        self.batch_calls
            .push((String::from("MeshIR"), requests.len() as u32));

        let mut resolved: Vec<Option<&slicer_ir::ObjectMesh>> = Vec::with_capacity(requests.len());
        for request in &requests {
            resolved.push(lookup_object_mesh(
                self,
                "raycast-z-up-hit",
                &request.object_id,
            )?);
        }

        let items: Vec<(&hs::RaycastRequest, Option<&slicer_ir::ObjectMesh>)> =
            requests.iter().zip(resolved).collect();
        let (results, _mode) = crate::batch::map_batch(
            &items,
            |(_, object)| object.map_or(0, |o| (o.mesh.indices.len() / 3) as u64),
            |(request, object)| {
                object
                    .and_then(|o| {
                        raycast_z_up_hit_against(o, request.x, request.y, request.start_z)
                    })
                    .map(|hit| hs::RaycastHit {
                        distance: hit.distance,
                        normal: ir_point3_to_layer(hit.normal),
                    })
            },
        );
        Ok(results)
    }

    fn surface_normal_at_batch(
        &mut self,
        requests: Vec<hs::SurfaceNormalRequest>,
    ) -> wasmtime::Result<Vec<Option<Point3>>> {
        self.runtime_reads.push(String::from("MeshIR"));
        self.batch_calls
            .push((String::from("MeshIR"), requests.len() as u32));

        let mut resolved: Vec<Option<&slicer_ir::ObjectMesh>> = Vec::with_capacity(requests.len());
        for request in &requests {
            resolved.push(lookup_object_mesh(
                self,
                "surface-normal-at",
                &request.object_id,
            )?);
        }

        let items: Vec<(&hs::SurfaceNormalRequest, Option<&slicer_ir::ObjectMesh>)> =
            requests.iter().zip(resolved).collect();
        let (results, _mode) = crate::batch::map_batch(
            &items,
            |(_, object)| object.map_or(0, |o| (o.mesh.indices.len() / 3) as u64),
            |(request, object)| {
                object
                    .and_then(|o| surface_normal_at_against(o, request.x, request.y, request.z))
                    .map(ir_point3_to_layer)
            },
        );
        Ok(results)
    }

    fn medial_axis(
        &mut self,
        input: ExPolygon,
        min_width: f32,
        max_width: f32,
    ) -> wasmtime::Result<Result<Vec<geo::ThickPolyline>, String>> {
        let ir_input = crate::marshal::leaf::wit_to_ir_expolygon(&input);
        match slicer_core::medial_axis::medial_axis(&ir_input, min_width, max_width) {
            Ok(polylines) => {
                let wit_polylines: Vec<geo::ThickPolyline> = polylines
                    .into_iter()
                    .map(|tp| geo::ThickPolyline {
                        points: tp
                            .points
                            .into_iter()
                            .map(|p| geo::Point2WithWidth {
                                x: p.x,
                                y: p.y,
                                width: p.width,
                            })
                            .collect(),
                    })
                    .collect();
                Ok(Ok(wit_polylines))
            }
            Err(e) => Ok(Err(format!("{:?}", e))),
        }
    }

    fn generate_arachne_walls(
        &mut self,
        polygons: Vec<ExPolygon>,
        params: hs::ArachneParams,
    ) -> wasmtime::Result<Result<(Vec<ir::ExtrusionLine>, Vec<ir::ExtrusionLine>), String>> {
        let ir_polygons = wit_to_ir_expolygons(&polygons);
        HOST_ARACHNE_WALL_SEQUENCE_CAPTURE
            .lock()
            .expect("Arachne wall-sequence capture mutex poisoned")
            .push(params.wall_sequence);
        let core_params = slicer_core::arachne::pipeline::ArachneParams {
            optimal_width: params.optimal_width as f64,
            preferred_bead_width_outer: params.preferred_bead_width_outer as f64,
            max_bead_count: params.max_bead_count,
            distribution_count: params.distribution_count,
            transition_filter_dist: params.transition_filter_dist as f64,
            min_central_distance: params.min_central_distance as f64,
            min_length_factor: params.min_length_factor as f64,
            min_width: params.min_width as f64,
            print_thin_walls: params.print_thin_walls,
            min_feature_size: params.min_feature_size as f64,
            min_bead_width: params.min_bead_width as f64,
            layer_height: params.layer_height as f64,
            wall_transition_length: params.wall_transition_length as f64,
            wall_transition_angle: params.wall_transition_angle as f64,
            initial_layer_min_bead_width: params.initial_layer_min_bead_width as f64,
            outer_wall_offset: params.outer_wall_offset as f64,
            is_initial_layer: params.is_initial_layer,
            is_bottom_layer: params.is_bottom_layer,
            is_topmost_layer: params.is_topmost_layer,
            smallest_line_segment_squared: params.smallest_line_segment_squared as f64,
            allowed_error_distance_squared: params.allowed_error_distance_squared as f64,
            maximum_extrusion_area_deviation: params.maximum_extrusion_area_deviation as f64,
            wall_sequence: match params.wall_sequence {
                hs::WallSequence::InnerOuter => {
                    slicer_core::perimeter_utils::WallSequence::InnerOuter
                }
                hs::WallSequence::OuterInner => {
                    slicer_core::perimeter_utils::WallSequence::OuterInner
                }
                hs::WallSequence::InnerOuterInner => {
                    slicer_core::perimeter_utils::WallSequence::InnerOuterInner
                }
            },
        };

        let to_wit_lines = |lines: Vec<slicer_ir::ExtrusionLine>| -> Vec<ir::ExtrusionLine> {
            lines
                .into_iter()
                .map(|line| ir::ExtrusionLine {
                    junctions: line
                        .junctions
                        .into_iter()
                        .map(|j| ir::ExtrusionJunction {
                            p: Point3WithWidth {
                                x: j.p.x,
                                y: j.p.y,
                                z: j.p.z,
                                width: j.p.width,
                                flow_factor: j.p.flow_factor,
                                overhang_quartile: j.p.overhang_quartile,
                                dist_to_top_mm: j.p.dist_to_top_mm,
                                overhang_distance_mm: j.p.overhang_distance_mm,
                            },
                            perimeter_index: j.perimeter_index,
                        })
                        .collect(),
                    inset_idx: line.inset_idx,
                    is_odd: line.is_odd,
                    is_closed: line.is_closed,
                })
                .collect()
        };

        match slicer_core::arachne::pipeline::run_arachne_pipeline(
            &ir_polygons,
            &core_params,
            core_params.is_initial_layer,
        ) {
            Ok((toolpaths, inner_contour)) => {
                Ok(Ok((to_wit_lines(toolpaths), to_wit_lines(inner_contour))))
            }
            Err(e) => Ok(Err(format!("{:?}", e))),
        }
    }

    fn now_us(&mut self) -> wasmtime::Result<u64> {
        // Monotonic timestamp from per-call Instant. Deterministic within a
        // call (always increasing), but not across calls (each call starts a
        // fresh Instant). This matches the doc requirement for profiling use.
        Ok(self.start_time.elapsed().as_micros() as u64)
    }

    fn tool_count(&mut self) -> wasmtime::Result<u32> {
        Ok(self.topology_tool_count())
    }

    fn extruder_count(&mut self) -> wasmtime::Result<u32> {
        Ok(self.topology_extruder_count())
    }

    fn extruder_for_tool(&mut self, tool_index: u32) -> wasmtime::Result<Option<u32>> {
        Ok(self.topology_extruder_for_tool(tool_index))
    }

    fn canonical_lightning_width(
        &mut self,
        object_id: hs::ObjectId,
    ) -> wasmtime::Result<Option<f64>> {
        Ok(HostExecutionContext::canonical_lightning_width(
            self, &object_id,
        ))
    }
}

// ── WIT ↔ slicer-ir polygon conversion — moved to marshal/leaf.rs ─────
//
// Re-exported here so callers within this file and inner `mod` blocks that
// do `use super::*` continue to resolve them without a path change.
pub(crate) use crate::marshal::leaf::{
    convert_paint_value, ir_to_wit_expolygons, ir_to_wit_extrusion_path, ir_to_wit_extrusion_role,
    ir_to_wit_paint_layer_view, ir_to_wit_paint_semantic, ir_to_wit_paint_value,
    ir_to_wit_wall_loop, wit_to_ir_expolygons,
};
// Public re-exports to maintain the `host::X` path used by dispatch.rs and
// external callers.
pub use crate::marshal::leaf::{
    convert_extrusion_path, convert_extrusion_role, convert_layer_retract_mode,
    convert_wall_feature_flag, convert_wall_loop, convert_wall_loop_type,
};

/// Build an empty `PaintRegionLayerData` — paint annotations now live in
/// SliceIR segment_annotations (AC-16, packet 95 step 12/13).
/// This function is retained for call-site compatibility; Phase B removes it.
pub fn paint_region_ir_to_layer_data(_ir: &(), layer_index: u32) -> PaintRegionLayerData {
    PaintRegionLayerData {
        layer_index,
        ..Default::default()
    }
}

// ir_to_wit_paint_semantic, ir_to_wit_paint_value_view,
// ir_to_wit_paint_stroke_view, ir_to_wit_paint_layer_view moved to marshal/leaf.rs (packet 113).
// Re-exported above via pub(crate) use crate::marshal::leaf::*.

// object_mesh_to_wit_mesh_object_view, project_layer_plan_view,
// project_region_segmentation_view, project_support_geometry_view moved to
// marshal/in_.rs (packet 113, Step 7 / ADR-0021).
// Re-exported here so callers that import via `host::` continue to resolve.
pub use crate::marshal::in_::{
    object_mesh_to_wit_mesh_object_view, project_layer_plan_view, project_region_segmentation_view,
    project_support_geometry_view,
};

// sliced_region_to_data moved to marshal/in_.rs (packet 113, Step 7 / ADR-0021).
pub use crate::marshal::in_::{sliced_region_to_data, sliced_region_to_data_with_prepared};

// ir_to_wit_wall_loop_type, ir_to_wit_extrusion_role moved to marshal/leaf.rs (packet 113).
// Re-exported above via pub(crate) use crate::marshal::leaf::*.

#[cfg(test)]
#[cfg(feature = "wasmtime")]
mod region_origin_tests {
    use super::*;

    #[test]
    fn touch_slice_region_rejects_noncanonical_region_id_strings() {
        let mut ctx =
            HostExecutionContextBuilder::new("com.test.slice-origin".to_string(), 0.0, 0.2).build();
        let handle = ctx
            .push_slice_region(
                // exhaustive: rejects non-canonical region IDs with a fully specified fixture
                SliceRegionData {
                    object_id: "obj-1".to_string(),
                    region_id: "01".to_string(),
                    polygons: Vec::new(),
                    prev_layer_boundary: Vec::new(),
                    infill_areas: Vec::new(),
                    effective_layer_height: 0.2,
                    z: 0.2,
                    has_nonplanar: false,
                    segment_annotations: Vec::new(),
                    variant_chain: Vec::new(),
                    needs_support: true,
                    top_shell_index: None,
                    bottom_shell_index: None,
                    top_solid_fill: Vec::new(),
                    bottom_solid_fill: Vec::new(),
                    top_surface_polygons: Vec::new(),
                    bottom_surface_polygons: Vec::new(),
                    internal_solid_fill: Vec::new(),
                    is_bridge: false,
                    bridge_areas: Vec::new(),
                    internal_bridge_areas: Vec::new(),
                    internal_bridge_angles_deg: Vec::new(),
                    bridge_orientation_deg: 0.0,
                    sparse_infill_area: Vec::new(),
                    sparse_infill_height_mm: None,
                    combined_sparse_infill_areas: Vec::new(),
                    sparse_infill_void_areas: Vec::new(),
                    raft_fill: Vec::new(),
                    held_claims: Vec::new(),
                    overhang_areas: Vec::new(),
                    overhang_band_width_mm: 0.0,
                    overhang_quartile_polygons: Vec::new(),
                    surface_group: None,
                },
            )
            .expect("push slice region");

        let err = ctx
            .touch_slice_region(&handle)
            .expect_err("non-canonical region-id must be rejected");
        let message = err.to_string();

        assert!(
            message.contains("region-id") && message.contains("01"),
            "diagnostic must explain the rejected non-canonical region-id: {message}"
        );
    }

    #[test]
    fn touch_slice_region_rejects_the_host_staging_marker_region_id() {
        let mut ctx =
            HostExecutionContextBuilder::new("com.test.slice-origin-marker".to_string(), 0.0, 0.2)
                .build();
        let handle = ctx
            .push_slice_region(
                // exhaustive: rejects the host staging marker with a fully specified fixture
                SliceRegionData {
                    object_id: "obj-1".to_string(),
                    region_id: "18446744073709551615".to_string(),
                    polygons: Vec::new(),
                    prev_layer_boundary: Vec::new(),
                    infill_areas: Vec::new(),
                    effective_layer_height: 0.2,
                    z: 0.2,
                    has_nonplanar: false,
                    segment_annotations: Vec::new(),
                    variant_chain: Vec::new(),
                    needs_support: true,
                    top_shell_index: None,
                    bottom_shell_index: None,
                    top_solid_fill: Vec::new(),
                    bottom_solid_fill: Vec::new(),
                    top_surface_polygons: Vec::new(),
                    bottom_surface_polygons: Vec::new(),
                    internal_solid_fill: Vec::new(),
                    is_bridge: false,
                    bridge_areas: Vec::new(),
                    internal_bridge_areas: Vec::new(),
                    internal_bridge_angles_deg: Vec::new(),
                    bridge_orientation_deg: 0.0,
                    sparse_infill_area: Vec::new(),
                    sparse_infill_height_mm: None,
                    combined_sparse_infill_areas: Vec::new(),
                    sparse_infill_void_areas: Vec::new(),
                    raft_fill: Vec::new(),
                    held_claims: Vec::new(),
                    overhang_areas: Vec::new(),
                    overhang_band_width_mm: 0.0,
                    overhang_quartile_polygons: Vec::new(),
                    surface_group: None,
                },
            )
            .expect("push slice region");

        let err = ctx
            .touch_slice_region(&handle)
            .expect_err("the host staging marker must be rejected at the guest boundary");
        let message = err.to_string();

        assert!(
            message.contains("invalid region-id")
                && message.contains("MODIFIER_FOOTPRINT_REGION_ID"),
            "diagnostic must name the rejected staging marker: {message}"
        );
        assert!(
            ctx.current_slice_region.is_none(),
            "a rejected region-id must not record an origin: {message}"
        );
    }

    #[test]
    fn touch_perimeter_region_rejects_noncanonical_region_id_strings() {
        let mut ctx =
            HostExecutionContextBuilder::new("com.test.perimeter-origin".to_string(), 0.0, 0.2)
                .build();
        let handle = ctx
            .push_perimeter_region(
                // exhaustive: rejects non-canonical region IDs with a fully specified fixture
                PerimeterRegionData {
                    object_id: "obj-1".to_string(),
                    region_id: "01".to_string(),
                    wall_loops: Vec::new(),
                    infill_areas: Vec::new(),
                    resolved_seam: None,
                    seam_candidates: Vec::new(),
                    sparse_infill_area: Vec::new(),
                    top_solid_fill: Vec::new(),
                    bottom_solid_fill: Vec::new(),
                    internal_solid_fill: Vec::new(),
                    bridge_areas: Vec::new(),
                    raft_fill: Vec::new(),
                    z: 0.0,
                    effective_layer_height: 0.0,
                    top_shell_index: None,
                    bottom_shell_index: None,
                    tool_index: 0,
                    wall_source_region_id: None,
                    variant_chain: Vec::new(),
                },
            )
            .expect("push perimeter region");

        let err = ctx
            .touch_perimeter_region(&handle)
            .expect_err("non-canonical region-id must be rejected");
        let message = err.to_string();

        assert!(
            message.contains("region-id") && message.contains("01"),
            "diagnostic must explain the rejected non-canonical region-id: {message}"
        );
    }
}

// ir_to_wit_extrusion_path, ir_to_wit_wall_feature_flag, ir_to_wit_wall_loop moved to
// marshal/leaf.rs (packet 113). Re-exported above via pub(crate) use crate::marshal::leaf::*.

// perimeter_region_to_data moved to marshal/in_.rs (packet 113, Step 7 / ADR-0021).
pub use crate::marshal::in_::perimeter_region_to_data;

// ── Shared IR-level geometry helpers for all worlds ────────────────────

/// Clip polygons at the slicer-ir level using Clipper2.
pub fn ir_clip_polygons(
    subject: &[slicer_ir::ExPolygon],
    clip: &[slicer_ir::ExPolygon],
    op: slicer_core::polygon_ops::ClipOperation,
) -> Vec<slicer_ir::ExPolygon> {
    slicer_core::polygon_ops::clip_polygons(subject, clip, op)
}

/// Offset polygons at the slicer-ir level using Clipper2.
pub fn ir_offset_polygons(
    polys: &[slicer_ir::ExPolygon],
    delta_mm: f32,
    join: slicer_core::polygon_ops::OffsetJoinType,
) -> Vec<slicer_ir::ExPolygon> {
    slicer_core::polygon_ops::offset(polys, delta_mm, join, 0.0)
}

/// Simplify a polygon by removing collinear points.
pub fn ir_simplify_polygon(points: Vec<slicer_ir::Point2>) -> Vec<slicer_ir::Point2> {
    let mut pts = points;
    if pts.len() < 3 {
        return pts;
    }
    let mut changed = true;
    while changed {
        changed = false;
        let n = pts.len();
        if n < 3 {
            break;
        }
        let mut keep = vec![true; n];
        for i in 0..n {
            let a = &pts[i];
            let b = &pts[(i + 1) % n];
            let c = &pts[(i + 2) % n];
            let cross = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
            if cross == 0 {
                keep[(i + 1) % n] = false;
                changed = true;
            }
        }
        pts = pts
            .into_iter()
            .enumerate()
            .filter(|(i, _)| keep[*i])
            .map(|(_, p)| p)
            .collect();
    }
    pts
}

/// Parse a guest-supplied region-id string into its canonical `u64`.
///
/// The canonical form is a decimal `u64` with no leading zeros; any other
/// spelling is rejected as a fatal contract error. The spelling rule itself
/// is owned by `slicer_ir::parse_canonical_region_id`: both sides of the WIT
/// boundary need one rule (packet 09, INC-01), so the guest glue's
/// `__slicer_parse_region_id` delegates to the same parser and a spelling
/// verdict can never diverge across the boundary. This wrapper keeps the
/// host's namespace-range half — after the shared spelling check,
/// `slicer_ir::validate_guest_region_id` rejects the host's staging marker,
/// the one value no guest may supply. ADR-0003 does not forbid moving the
/// spelling rule into `slicer-ir`: the parser names no `wit_bindgen` type
/// (a `&str` -> `Result<u64, _>` decode), so it is not one of the per-world
/// conversions ADR-0003 keeps generated inside each guest. `dispatch.rs`'s
/// harvest cores call this wrapper rather than re-implementing the rule
/// (packet 75, Phase 2 / TASK-217).
pub(crate) fn parse_canonical_region_id(raw: &str) -> Result<u64, String> {
    let parsed = slicer_ir::parse_canonical_region_id(raw).map_err(|error| error.to_string())?;

    slicer_ir::validate_guest_region_id(parsed).map_err(|e| e.to_string())?;

    Ok(parsed)
}

#[cfg(feature = "wasmtime")]
impl ct::HostConfigView for HostExecutionContext {
    fn get(
        &mut self,
        self_: Resource<ConfigViewData>,
        key: String,
    ) -> wasmtime::Result<Option<ConfigValue>> {
        let data = self.table.get(&self_)?;
        Ok(data.fields.get(&key).map(|v| match v {
            ConfigValueStorage::Bool(b) => ConfigValue::BoolVal(*b),
            ConfigValueStorage::Int(i) => ConfigValue::IntVal(*i),
            ConfigValueStorage::Float(f) => ConfigValue::FloatVal(*f),
            ConfigValueStorage::Str(s) => ConfigValue::StringVal(s.clone()),
            ConfigValueStorage::FloatList(fl) => ConfigValue::FloatList(fl.clone()),
            ConfigValueStorage::StringList(sl) => ConfigValue::StringList(sl.clone()),
            ConfigValueStorage::Percent(p) => ConfigValue::PercentVal(*p),
            ConfigValueStorage::FloatOrPercent { value, is_percent } => {
                ConfigValue::FloatOrPercentVal(FloatOrPercent {
                    value: *value,
                    is_percent: *is_percent,
                })
            }
        }))
    }

    fn get_bool(
        &mut self,
        self_: Resource<ConfigViewData>,
        key: String,
    ) -> wasmtime::Result<Option<bool>> {
        let data = self.table.get(&self_)?;
        Ok(data.fields.get(&key).and_then(|v| match v {
            ConfigValueStorage::Bool(b) => Some(*b),
            _ => None,
        }))
    }

    fn get_float(
        &mut self,
        self_: Resource<ConfigViewData>,
        key: String,
    ) -> wasmtime::Result<Option<f64>> {
        let data = self.table.get(&self_)?;
        Ok(data.fields.get(&key).and_then(|v| match v {
            ConfigValueStorage::Float(f) => Some(normalize_subnormal_boundary(*f)),
            // Mirrors `slicer_ir::ConfigView::get_float`: a literal
            // `FloatOrPercent` (is_percent == false) yields its value, but a
            // bare `Percent` or a percent-flagged `FloatOrPercent` must NOT
            // leak out as a plain float — callers need `get_abs_value`.
            ConfigValueStorage::FloatOrPercent {
                value,
                is_percent: false,
            } => Some(normalize_subnormal_boundary(*value)),
            // Also mirrors it: a JSON integer is a valid float spelling and
            // must not vanish at the WIT boundary (ticket 131).
            ConfigValueStorage::Int(i) => Some(*i as f64),
            _ => None,
        }))
    }

    fn get_int(
        &mut self,
        self_: Resource<ConfigViewData>,
        key: String,
    ) -> wasmtime::Result<Option<i64>> {
        let data = self.table.get(&self_)?;
        Ok(data.fields.get(&key).and_then(|v| match v {
            ConfigValueStorage::Int(i) => Some(*i),
            _ => None,
        }))
    }

    fn get_string(
        &mut self,
        self_: Resource<ConfigViewData>,
        key: String,
    ) -> wasmtime::Result<Option<String>> {
        let data = self.table.get(&self_)?;
        Ok(data.fields.get(&key).and_then(|v| match v {
            ConfigValueStorage::Str(s) => Some(s.clone()),
            _ => None,
        }))
    }

    fn keys(&mut self, self_: Resource<ConfigViewData>) -> wasmtime::Result<Vec<String>> {
        let data = self.table.get(&self_)?;
        Ok(data.fields.keys().cloned().collect())
    }

    fn get_float_list(
        &mut self,
        self_: Resource<ConfigViewData>,
        key: String,
    ) -> wasmtime::Result<Option<Vec<f64>>> {
        self.config_view_float_list(&self_, &key)
    }

    fn get_string_list(
        &mut self,
        self_: Resource<ConfigViewData>,
        key: String,
    ) -> wasmtime::Result<Option<Vec<String>>> {
        self.config_view_string_list(&self_, &key)
    }

    fn for_tool(
        &mut self,
        self_: Resource<ConfigViewData>,
        tool_index: u32,
    ) -> wasmtime::Result<Option<Resource<ConfigViewData>>> {
        self.config_view_for_tool(&self_, tool_index)
    }

    fn for_extruder(
        &mut self,
        self_: Resource<ConfigViewData>,
        extruder_index: u32,
    ) -> wasmtime::Result<Option<Resource<ConfigViewData>>> {
        self.config_view_for_extruder(&self_, extruder_index)
    }

    fn drop(&mut self, rep: Resource<ConfigViewData>) -> wasmtime::Result<()> {
        self.table.delete(rep)?;
        Ok(())
    }
}

#[cfg(feature = "wasmtime")]
impl ct::Host for HostExecutionContext {}

#[cfg(feature = "wasmtime")]
impl HostExecutionContext {
    /// Record the region identity backed by the given slice-region-view resource
    /// as the currently-active slice origin. Subsequent pushes to the support
    /// output builder are tagged with this identity for identity-preserving commit.
    fn touch_slice_region(&mut self, self_: &Resource<SliceRegionData>) -> wasmtime::Result<()> {
        let data = self.table.get(self_)?;
        let rid = parse_canonical_region_id(&data.region_id).map_err(|reason| {
            wasmtime::Error::msg(format!(
                "slice-region-view '{}'/'{}' has invalid region-id: {reason}",
                data.object_id, data.region_id
            ))
        })?;
        self.current_slice_region = Some(OriginId {
            object_id: data.object_id.clone(),
            region_id: rid,
            variant_chain: data
                .variant_chain
                .iter()
                .map(|(name, value)| {
                    (
                        name.clone(),
                        crate::marshal::leaf::convert_paint_value(value),
                    )
                })
                .collect(),
        });
        Ok(())
    }
}

#[cfg(feature = "wasmtime")]
impl ir::HostSliceRegionView for HostExecutionContext {
    fn object_id(&mut self, self_: Resource<SliceRegionData>) -> wasmtime::Result<String> {
        self.touch_slice_region(&self_)?;
        self.runtime_reads.push(String::from("SliceIR"));
        Ok(self.table.get(&self_)?.object_id.clone())
    }
    fn region_id(&mut self, self_: Resource<SliceRegionData>) -> wasmtime::Result<String> {
        self.touch_slice_region(&self_)?;
        self.runtime_reads.push(String::from("SliceIR"));
        Ok(self.table.get(&self_)?.region_id.clone())
    }
    fn polygons(&mut self, self_: Resource<SliceRegionData>) -> wasmtime::Result<Vec<ExPolygon>> {
        self.touch_slice_region(&self_)?;
        self.runtime_reads
            .push(String::from("SliceIR.regions.polygons"));
        Ok(self.table.get(&self_)?.polygons.clone())
    }
    fn infill_areas(
        &mut self,
        self_: Resource<SliceRegionData>,
    ) -> wasmtime::Result<Vec<ExPolygon>> {
        self.touch_slice_region(&self_)?;
        self.runtime_reads
            .push(String::from("SliceIR.regions.infill-areas"));
        Ok(self.table.get(&self_)?.infill_areas.clone())
    }
    fn effective_layer_height(
        &mut self,
        self_: Resource<SliceRegionData>,
    ) -> wasmtime::Result<f32> {
        self.runtime_reads.push(String::from("SliceIR"));
        Ok(self.table.get(&self_)?.effective_layer_height)
    }
    fn z(&mut self, self_: Resource<SliceRegionData>) -> wasmtime::Result<f32> {
        self.runtime_reads.push(String::from("SliceIR"));
        Ok(self.table.get(&self_)?.z)
    }
    fn has_nonplanar(&mut self, self_: Resource<SliceRegionData>) -> wasmtime::Result<bool> {
        self.runtime_reads.push(String::from("SliceIR"));
        Ok(self.table.get(&self_)?.has_nonplanar)
    }
    fn segment_annotations(
        &mut self,
        self_: Resource<SliceRegionData>,
    ) -> wasmtime::Result<Vec<SegmentAnnotationsEntry>> {
        self.runtime_reads.push(String::from("SliceIR"));
        Ok(self.table.get(&self_)?.segment_annotations.clone())
    }
    fn variant_chain(
        &mut self,
        self_: Resource<SliceRegionData>,
    ) -> wasmtime::Result<
        Vec<(
            String,
            layer_perimeters::slicer::ir_handles::ir_handles::PaintValue,
        )>,
    > {
        self.runtime_reads.push(String::from("SliceIR"));
        Ok(self.table.get(&self_)?.variant_chain.clone())
    }
    fn needs_support(&mut self, self_: Resource<SliceRegionData>) -> wasmtime::Result<bool> {
        self.runtime_reads.push(String::from("SliceIR"));
        Ok(self.table.get(&self_)?.needs_support)
    }
    fn top_shell_index(
        &mut self,
        self_: Resource<SliceRegionData>,
    ) -> wasmtime::Result<Option<u8>> {
        self.runtime_reads.push(String::from("SliceIR"));
        Ok(self.table.get(&self_)?.top_shell_index)
    }
    fn bottom_shell_index(
        &mut self,
        self_: Resource<SliceRegionData>,
    ) -> wasmtime::Result<Option<u8>> {
        self.runtime_reads.push(String::from("SliceIR"));
        Ok(self.table.get(&self_)?.bottom_shell_index)
    }
    fn top_solid_fill(
        &mut self,
        self_: Resource<SliceRegionData>,
    ) -> wasmtime::Result<Vec<layer_perimeters::slicer::types::geometry::ExPolygon>> {
        self.runtime_reads.push(String::from("SliceIR"));
        Ok(self.table.get(&self_)?.top_solid_fill.clone())
    }
    fn top_surface_polygons(
        &mut self,
        self_: Resource<SliceRegionData>,
    ) -> wasmtime::Result<Vec<layer_perimeters::slicer::types::geometry::ExPolygon>> {
        self.runtime_reads
            .push(String::from("SliceIR.regions.top-surface-polygons"));
        Ok(self.table.get(&self_)?.top_surface_polygons.clone())
    }
    fn bottom_surface_polygons(
        &mut self,
        self_: Resource<SliceRegionData>,
    ) -> wasmtime::Result<Vec<layer_perimeters::slicer::types::geometry::ExPolygon>> {
        self.runtime_reads
            .push(String::from("SliceIR.regions.bottom-surface-polygons"));
        Ok(self.table.get(&self_)?.bottom_surface_polygons.clone())
    }
    fn internal_solid_fill(
        &mut self,
        self_: Resource<SliceRegionData>,
    ) -> wasmtime::Result<Vec<layer_perimeters::slicer::types::geometry::ExPolygon>> {
        self.runtime_reads.push(String::from("SliceIR"));
        Ok(self.table.get(&self_)?.internal_solid_fill.clone())
    }
    fn bottom_solid_fill(
        &mut self,
        self_: Resource<SliceRegionData>,
    ) -> wasmtime::Result<Vec<layer_perimeters::slicer::types::geometry::ExPolygon>> {
        self.runtime_reads.push(String::from("SliceIR"));
        Ok(self.table.get(&self_)?.bottom_solid_fill.clone())
    }
    fn is_bridge(&mut self, self_: Resource<SliceRegionData>) -> wasmtime::Result<bool> {
        self.runtime_reads.push(String::from("SliceIR"));
        Ok(self.table.get(&self_)?.is_bridge)
    }
    fn bridge_areas(
        &mut self,
        self_: Resource<SliceRegionData>,
    ) -> wasmtime::Result<Vec<ExPolygon>> {
        self.runtime_reads
            .push(String::from("SliceIR.regions.bridge-areas"));
        Ok(self.table.get(&self_)?.bridge_areas.clone())
    }
    fn internal_bridge_areas(
        &mut self,
        self_: Resource<SliceRegionData>,
    ) -> wasmtime::Result<Vec<ExPolygon>> {
        self.runtime_reads
            .push(String::from("SliceIR.regions.internal-bridge-areas"));
        Ok(self.table.get(&self_)?.internal_bridge_areas.clone())
    }
    fn internal_bridge_angles_deg(
        &mut self,
        self_: Resource<SliceRegionData>,
    ) -> wasmtime::Result<Vec<f32>> {
        self.runtime_reads
            .push(String::from("SliceIR.regions.internal-bridge-angles-deg"));
        Ok(self.table.get(&self_)?.internal_bridge_angles_deg.clone())
    }
    fn bridge_orientation_deg(
        &mut self,
        self_: Resource<SliceRegionData>,
    ) -> wasmtime::Result<f32> {
        self.runtime_reads.push(String::from("SliceIR"));
        Ok(self.table.get(&self_)?.bridge_orientation_deg)
    }
    fn sparse_infill_area(
        &mut self,
        self_: Resource<SliceRegionData>,
    ) -> wasmtime::Result<Vec<ExPolygon>> {
        self.runtime_reads
            .push(String::from("SliceIR.regions.sparse-infill-area"));
        Ok(self.table.get(&self_)?.sparse_infill_area.clone())
    }
    fn sparse_infill_height_mm(
        &mut self,
        self_: Resource<SliceRegionData>,
    ) -> wasmtime::Result<Option<f32>> {
        self.runtime_reads
            .push(String::from("SliceIR.regions.sparse-infill-height-mm"));
        Ok(self.table.get(&self_)?.sparse_infill_height_mm)
    }
    fn combined_sparse_infill_areas(
        &mut self,
        self_: Resource<SliceRegionData>,
    ) -> wasmtime::Result<Vec<ExPolygon>> {
        self.runtime_reads
            .push(String::from("SliceIR.regions.combined-sparse-infill-areas"));
        Ok(self.table.get(&self_)?.combined_sparse_infill_areas.clone())
    }
    fn sparse_infill_void_areas(
        &mut self,
        self_: Resource<SliceRegionData>,
    ) -> wasmtime::Result<Vec<ExPolygon>> {
        self.runtime_reads
            .push(String::from("SliceIR.regions.sparse-infill-void-areas"));
        Ok(self.table.get(&self_)?.sparse_infill_void_areas.clone())
    }
    fn raft_fill(&mut self, self_: Resource<SliceRegionData>) -> wasmtime::Result<Vec<ExPolygon>> {
        self.runtime_reads
            .push(String::from("SliceIR.regions.raft-fill"));
        Ok(self.table.get(&self_)?.raft_fill.clone())
    }
    fn held_claims(&mut self, self_: Resource<SliceRegionData>) -> wasmtime::Result<Vec<String>> {
        self.runtime_reads.push(String::from("SliceIR"));
        Ok(self.table.get(&self_)?.held_claims.clone())
    }
    fn overhang_areas(
        &mut self,
        self_: Resource<SliceRegionData>,
    ) -> wasmtime::Result<Vec<ExPolygon>> {
        self.runtime_reads
            .push(String::from("SliceIR.regions.overhang-areas"));
        Ok(self.table.get(&self_)?.overhang_areas.clone())
    }
    fn overhang_band_width_mm(
        &mut self,
        self_: Resource<SliceRegionData>,
    ) -> wasmtime::Result<f32> {
        self.runtime_reads.push(String::from(
            "SurfaceClassificationIR.overhang-band-width-mm",
        ));
        Ok(self.table.get(&self_)?.overhang_band_width_mm)
    }
    fn overhang_quartile_polygons(
        &mut self,
        self_: Resource<SliceRegionData>,
    ) -> wasmtime::Result<Vec<layer_perimeters::slicer::ir_handles::ir_handles::QuartileBand>> {
        self.runtime_reads.push(String::from(
            "SurfaceClassificationIR.overhang-quartile-polygons",
        ));
        Ok(self.table.get(&self_)?.overhang_quartile_polygons.clone())
    }
    fn prev_layer_boundary(
        &mut self,
        self_: Resource<SliceRegionData>,
    ) -> wasmtime::Result<Vec<ExPolygon>> {
        self.runtime_reads
            .push(String::from("SurfaceClassificationIR.prev-layer-boundary"));
        Ok(self.table.get(&self_)?.prev_layer_boundary.clone())
    }
    fn surface_group(
        &mut self,
        self_: Resource<SliceRegionData>,
    ) -> wasmtime::Result<Option<layer_perimeters::slicer::ir_handles::ir_handles::SurfaceGroup>>
    {
        self.runtime_reads
            .push(String::from("SurfaceClassificationIR.surface-group"));
        Ok(self.table.get(&self_)?.surface_group.clone())
    }
    fn drop(&mut self, rep: Resource<SliceRegionData>) -> wasmtime::Result<()> {
        let handle = rep.rep();
        self.table.delete(rep)?;
        self.indexed_region_origins.remove(&handle);
        Ok(())
    }
    /// Declared-key-filtered config from full-origin delivery authority.
    /// Indexed resources without an explicit entry are rejected.
    fn config(
        &mut self,
        self_: Resource<SliceRegionData>,
    ) -> wasmtime::Result<Resource<ConfigViewData>> {
        self.runtime_reads.push(String::from("SliceIR.config"));
        let origin = {
            let data = self.table.get(&self_)?;
            OriginId {
                object_id: data.object_id.clone(),
                region_id: parse_canonical_region_id(&data.region_id)
                    .map_err(wasmtime::Error::msg)?,
                variant_chain: data
                    .variant_chain
                    .iter()
                    .map(|(name, value)| {
                        (
                            name.clone(),
                            crate::marshal::leaf::convert_paint_value(value),
                        )
                    })
                    .collect(),
            }
        };
        let origin = self
            .indexed_region_origins
            .get(&self_.rep())
            .unwrap_or(&origin);
        let fields = self.config_fields_for(origin)?;
        self.push_config_view(ConfigViewData::new(fields))
    }
}

#[cfg(feature = "wasmtime")]
impl HostExecutionContext {
    /// Record the region identity backed by the given perimeter-region-view
    /// resource as the currently-active one. Subsequent pushes to perimeter
    /// or infill output builders are tagged with this identity so the commit
    /// path can preserve per-region identity.
    fn touch_perimeter_region(
        &mut self,
        self_: &Resource<PerimeterRegionData>,
    ) -> wasmtime::Result<()> {
        let data = self.table.get(self_)?;
        let rid = parse_canonical_region_id(&data.region_id).map_err(|reason| {
            wasmtime::Error::msg(format!(
                "perimeter-region-view '{}'/'{}' has invalid region-id: {reason}",
                data.object_id, data.region_id
            ))
        })?;
        self.current_perimeter_region = Some(OriginId {
            object_id: data.object_id.clone(),
            region_id: rid,
            variant_chain: data
                .variant_chain
                .iter()
                .map(|(name, value)| {
                    (
                        name.clone(),
                        crate::marshal::leaf::convert_paint_value(value),
                    )
                })
                .collect(),
        });
        Ok(())
    }
}

#[cfg(feature = "wasmtime")]
impl ir::HostPerimeterRegionView for HostExecutionContext {
    fn object_id(&mut self, self_: Resource<PerimeterRegionData>) -> wasmtime::Result<String> {
        self.touch_perimeter_region(&self_)?;
        self.runtime_reads.push(String::from("PerimeterIR"));
        Ok(self.table.get(&self_)?.object_id.clone())
    }
    fn region_id(&mut self, self_: Resource<PerimeterRegionData>) -> wasmtime::Result<String> {
        self.touch_perimeter_region(&self_)?;
        self.runtime_reads.push(String::from("PerimeterIR"));
        Ok(self.table.get(&self_)?.region_id.clone())
    }
    fn wall_loops(
        &mut self,
        self_: Resource<PerimeterRegionData>,
    ) -> wasmtime::Result<Vec<WallLoopView>> {
        self.touch_perimeter_region(&self_)?;
        self.runtime_reads
            .push(String::from("PerimeterIR.wall-loops"));
        Ok(self.table.get(&self_)?.wall_loops.clone())
    }
    fn infill_areas(
        &mut self,
        self_: Resource<PerimeterRegionData>,
    ) -> wasmtime::Result<Vec<ExPolygon>> {
        self.touch_perimeter_region(&self_)?;
        self.runtime_reads
            .push(String::from("PerimeterIR.infill-areas"));
        Ok(self.table.get(&self_)?.infill_areas.clone())
    }
    fn resolved_seam(
        &mut self,
        self_: Resource<PerimeterRegionData>,
    ) -> wasmtime::Result<Option<layer_perimeters::slicer::ir_handles::ir_handles::SeamPosition>>
    {
        self.touch_perimeter_region(&self_)?;
        self.runtime_reads
            .push(String::from("PerimeterIR.resolved-seam"));
        let resolved = self.table.get(&self_)?.resolved_seam;
        match resolved {
            None => Ok(None),
            Some((pos, wall_index)) => Ok(Some(
                layer_perimeters::slicer::ir_handles::ir_handles::SeamPosition {
                    point: Point3WithWidth {
                        x: pos.x,
                        y: pos.y,
                        z: pos.z,
                        width: 0.0,
                        flow_factor: 1.0,
                        overhang_quartile: None,
                        dist_to_top_mm: 0.0,
                        overhang_distance_mm: None,
                    },
                    wall_index,
                },
            )),
        }
    }
    fn seam_candidates(
        &mut self,
        self_: Resource<PerimeterRegionData>,
    ) -> wasmtime::Result<Vec<layer_perimeters::slicer::ir_handles::ir_handles::SeamCandidate>>
    {
        self.touch_perimeter_region(&self_)?;
        self.runtime_reads
            .push(String::from("PerimeterIR.seam-candidates"));
        Ok(self
            .table
            .get(&self_)?
            .seam_candidates
            .iter()
            .map(
                |(pos, score)| layer_perimeters::slicer::ir_handles::ir_handles::SeamCandidate {
                    position: Point3 {
                        x: pos.x,
                        y: pos.y,
                        z: pos.z,
                    },
                    score: *score,
                },
            )
            .collect())
    }
    fn sparse_infill_area(
        &mut self,
        self_: Resource<PerimeterRegionData>,
    ) -> wasmtime::Result<Vec<ExPolygon>> {
        self.touch_perimeter_region(&self_)?;
        self.runtime_reads
            .push(String::from("PerimeterIR.sparse-infill-area"));
        Ok(self.table.get(&self_)?.sparse_infill_area.clone())
    }
    fn raft_fill(
        &mut self,
        self_: Resource<PerimeterRegionData>,
    ) -> wasmtime::Result<Vec<ExPolygon>> {
        self.touch_perimeter_region(&self_)?;
        self.runtime_reads
            .push(String::from("PerimeterIR.raft-fill"));
        Ok(self.table.get(&self_)?.raft_fill.clone())
    }
    fn z(&mut self, self_: Resource<PerimeterRegionData>) -> wasmtime::Result<f32> {
        self.touch_perimeter_region(&self_)?;
        self.runtime_reads.push(String::from("SliceIR"));
        Ok(self.table.get(&self_)?.z)
    }
    fn effective_layer_height(
        &mut self,
        self_: Resource<PerimeterRegionData>,
    ) -> wasmtime::Result<f32> {
        self.touch_perimeter_region(&self_)?;
        self.runtime_reads.push(String::from("SliceIR"));
        Ok(self.table.get(&self_)?.effective_layer_height)
    }
    fn top_shell_index(
        &mut self,
        self_: Resource<PerimeterRegionData>,
    ) -> wasmtime::Result<Option<u8>> {
        self.touch_perimeter_region(&self_)?;
        self.runtime_reads.push(String::from("SliceIR"));
        Ok(self.table.get(&self_)?.top_shell_index)
    }
    fn bottom_shell_index(
        &mut self,
        self_: Resource<PerimeterRegionData>,
    ) -> wasmtime::Result<Option<u8>> {
        self.touch_perimeter_region(&self_)?;
        self.runtime_reads.push(String::from("SliceIR"));
        Ok(self.table.get(&self_)?.bottom_shell_index)
    }
    fn top_solid_fill(
        &mut self,
        self_: Resource<PerimeterRegionData>,
    ) -> wasmtime::Result<Vec<ExPolygon>> {
        self.touch_perimeter_region(&self_)?;
        self.runtime_reads
            .push(String::from("PerimeterIR.top-solid-fill"));
        Ok(self.table.get(&self_)?.top_solid_fill.clone())
    }
    fn bottom_solid_fill(
        &mut self,
        self_: Resource<PerimeterRegionData>,
    ) -> wasmtime::Result<Vec<ExPolygon>> {
        self.touch_perimeter_region(&self_)?;
        self.runtime_reads
            .push(String::from("PerimeterIR.bottom-solid-fill"));
        Ok(self.table.get(&self_)?.bottom_solid_fill.clone())
    }
    fn internal_solid_fill(
        &mut self,
        self_: Resource<PerimeterRegionData>,
    ) -> wasmtime::Result<Vec<ExPolygon>> {
        self.touch_perimeter_region(&self_)?;
        self.runtime_reads
            .push(String::from("PerimeterIR.internal-solid-fill"));
        Ok(self.table.get(&self_)?.internal_solid_fill.clone())
    }
    fn bridge_areas(
        &mut self,
        self_: Resource<PerimeterRegionData>,
    ) -> wasmtime::Result<Vec<ExPolygon>> {
        self.touch_perimeter_region(&self_)?;
        self.runtime_reads
            .push(String::from("PerimeterIR.bridge-areas"));
        Ok(self.table.get(&self_)?.bridge_areas.clone())
    }
    fn tool_index(&mut self, self_: Resource<PerimeterRegionData>) -> wasmtime::Result<u32> {
        self.touch_perimeter_region(&self_)?;
        self.runtime_reads
            .push(String::from("PerimeterIR.tool-index"));
        Ok(self.table.get(&self_)?.tool_index)
    }
    fn wall_source_region_id(
        &mut self,
        self_: Resource<PerimeterRegionData>,
    ) -> wasmtime::Result<Option<String>> {
        self.touch_perimeter_region(&self_)?;
        self.runtime_reads
            .push(String::from("PerimeterIR.wall-source-region-id"));
        Ok(self.table.get(&self_)?.wall_source_region_id.clone())
    }
    fn variant_chain(
        &mut self,
        self_: Resource<PerimeterRegionData>,
    ) -> wasmtime::Result<
        Vec<(
            String,
            layer_perimeters::slicer::ir_handles::ir_handles::PaintValue,
        )>,
    > {
        self.touch_perimeter_region(&self_)?;
        self.runtime_reads
            .push(String::from("PerimeterIR.variant-chain"));
        Ok(self.table.get(&self_)?.variant_chain.clone())
    }
    fn drop(&mut self, rep: Resource<PerimeterRegionData>) -> wasmtime::Result<()> {
        let handle = rep.rep();
        self.table.delete(rep)?;
        self.indexed_region_origins.remove(&handle);
        Ok(())
    }
    /// Declared-key-filtered config from full-origin delivery authority.
    /// Indexed resources without an explicit entry are rejected.
    fn config(
        &mut self,
        self_: Resource<PerimeterRegionData>,
    ) -> wasmtime::Result<Resource<ConfigViewData>> {
        self.runtime_reads.push(String::from("PerimeterIR.config"));
        let origin = {
            let data = self.table.get(&self_)?;
            OriginId {
                object_id: data.object_id.clone(),
                region_id: parse_canonical_region_id(&data.region_id)
                    .map_err(wasmtime::Error::msg)?,
                variant_chain: data
                    .variant_chain
                    .iter()
                    .map(|(name, value)| {
                        (
                            name.clone(),
                            crate::marshal::leaf::convert_paint_value(value),
                        )
                    })
                    .collect(),
            }
        };
        let origin = self
            .indexed_region_origins
            .get(&self_.rep())
            .unwrap_or(&origin);
        let fields = self.config_fields_for(origin)?;
        self.push_config_view(ConfigViewData::new(fields))
    }
}

#[cfg(feature = "wasmtime")]
impl ir::HostInfillOutputBuilder for HostExecutionContext {
    fn push_sparse_path(
        &mut self,
        _self_: Resource<InfillOutputBuilderData>,
        path: ExtrusionPath3d,
    ) -> wasmtime::Result<Result<(), String>> {
        if let Some(z) = path.points.first().map(|p| p.z) {
            if let Err(e) = self.check_z_envelope(z) {
                return Ok(Err(e));
            }
        }
        let origin = self.effective_perimeter_origin();
        self.infill_output.sparse_paths.push(path);
        self.infill_output.sparse_path_origins.push(origin);
        self.record_write("InfillIR");
        Ok(Ok(()))
    }
    fn push_solid_path(
        &mut self,
        _self_: Resource<InfillOutputBuilderData>,
        path: ExtrusionPath3d,
    ) -> wasmtime::Result<Result<(), String>> {
        if let Some(z) = path.points.first().map(|p| p.z) {
            if let Err(e) = self.check_z_envelope(z) {
                return Ok(Err(e));
            }
        }
        let origin = self.effective_perimeter_origin();
        self.infill_output.solid_paths.push(path);
        self.infill_output.solid_path_origins.push(origin);
        self.record_write("InfillIR");
        Ok(Ok(()))
    }
    fn push_ironing_path(
        &mut self,
        _self_: Resource<InfillOutputBuilderData>,
        path: ExtrusionPath3d,
    ) -> wasmtime::Result<Result<(), String>> {
        if let Some(z) = path.points.first().map(|p| p.z) {
            if let Err(e) = self.check_z_envelope(z) {
                return Ok(Err(e));
            }
        }
        let origin = self.effective_perimeter_origin();
        self.infill_output.ironing_paths.push(path);
        self.infill_output.ironing_path_origins.push(origin);
        self.record_write("InfillIR");
        Ok(Ok(()))
    }
    fn push_raft_fill(
        &mut self,
        _self_: Resource<InfillOutputBuilderData>,
        polygons: Vec<ExPolygon>,
    ) -> wasmtime::Result<Result<(), String>> {
        let origin = self.effective_perimeter_origin();
        self.infill_output.raft_fill.push(polygons);
        self.infill_output.raft_fill_origins.push(origin);
        self.record_write("InfillIR");
        Ok(Ok(()))
    }
    fn push_narrow_internal_solid_fill(
        &mut self,
        _self_: Resource<InfillOutputBuilderData>,
        polygons: Vec<ExPolygon>,
    ) -> wasmtime::Result<Result<(), String>> {
        let origin = self.effective_perimeter_origin();
        self.infill_output.narrow_internal_solid_fill.push(polygons);
        self.infill_output
            .narrow_internal_solid_fill_origins
            .push(origin);
        self.record_write("InfillIR");
        Ok(Ok(()))
    }
    fn set_current_origin(
        &mut self,
        _self_: Resource<InfillOutputBuilderData>,
        object_id: String,
        region_id: String,
        variant_chain: Vec<(String, PaintValue)>,
    ) -> wasmtime::Result<Result<(), String>> {
        match region_id.parse::<u64>() {
            Ok(parsed) if parsed.to_string() == region_id => {
                self.explicit_perimeter_origin = Some(OriginId {
                    object_id,
                    region_id: parsed,
                    variant_chain: variant_chain
                        .iter()
                        .map(|(name, value)| (name.clone(), convert_paint_value(value)))
                        .collect(),
                });
                Ok(Ok(()))
            }
            _ => Ok(Err(format!("invalid canonical region-id: {region_id}"))),
        }
    }
    fn drop(&mut self, rep: Resource<InfillOutputBuilderData>) -> wasmtime::Result<()> {
        self.table.delete(rep)?;
        Ok(())
    }
}

#[cfg(feature = "wasmtime")]
impl ir::HostPerimeterOutputBuilder for HostExecutionContext {
    fn push_wall_loop(
        &mut self,
        _self_: Resource<PerimeterOutputBuilderData>,
        wall_loop: WallLoopView,
    ) -> wasmtime::Result<Result<(), String>> {
        if let Some(z) = wall_loop.path.points.first().map(|p| p.z) {
            if let Err(e) = self.check_z_envelope(z) {
                return Ok(Err(e));
            }
        }
        let origin = self.effective_perimeter_origin();
        self.perimeter_output.wall_loops.push(wall_loop);
        self.perimeter_output.wall_loop_origins.push(origin);
        self.record_write("PerimeterIR.regions.walls");
        Ok(Ok(()))
    }
    /// Set infill areas for this perimeter output builder, accumulating
    /// per-origin entries (one `set_infill_areas` call → one entry in
    /// `infill_areas` paired with one entry in `infill_areas_origins`).
    ///
    /// Pre-fix this method REPLACED a single `Vec<ExPolygon>`, which meant
    /// every perimeters guest that called `set_infill_areas` more than once
    /// per dispatch (the painted-slice / multi-region case) silently lost
    /// every region except the LAST in dispatch order — producing the
    /// "missing infill across internal painted regions" symptom on
    /// `resources/cube_4color.3mf`.
    ///
    /// No Z envelope check is needed here — `ExPolygon` carries no Z coordinate.
    /// Z validation for infill paths is performed in `push_sparse_path` and
    /// `push_solid_path` where the actual extrusion geometry is supplied.
    fn set_infill_areas(
        &mut self,
        _self_: Resource<PerimeterOutputBuilderData>,
        areas: Vec<ExPolygon>,
    ) -> wasmtime::Result<Result<(), String>> {
        let origin = self.effective_perimeter_origin();
        self.perimeter_output.infill_areas.push(areas);
        self.perimeter_output.infill_areas_origins.push(origin);
        Ok(Ok(()))
    }
    fn push_seam_candidate(
        &mut self,
        _self_: Resource<PerimeterOutputBuilderData>,
        pos: Point3,
        score: f32,
    ) -> wasmtime::Result<Result<(), String>> {
        if let Err(e) = self.check_z_envelope(pos.z) {
            return Ok(Err(e));
        }
        let origin = self.effective_perimeter_origin();
        self.perimeter_output.seam_candidates.push((pos, score));
        self.perimeter_output.seam_candidate_origins.push(origin);
        Ok(Ok(()))
    }
    fn push_resolved_seam(
        &mut self,
        _self_: Resource<PerimeterOutputBuilderData>,
        pos: Point3,
        wall_index: u32,
    ) -> wasmtime::Result<Result<(), String>> {
        if let Err(e) = self.check_z_envelope(pos.z) {
            return Ok(Err(e));
        }
        self.perimeter_output.resolved_seam = Some((pos, wall_index));
        self.perimeter_output.resolved_seam_origin = self.effective_perimeter_origin();
        self.record_write("PerimeterIR.resolved-seam");
        Ok(Ok(()))
    }
    fn push_reordered_wall_loop(
        &mut self,
        _self_: Resource<PerimeterOutputBuilderData>,
        pos: Point3WithWidth,
        _wall_index: u32,
        rotated_wall_loop: WallLoopView,
    ) -> wasmtime::Result<Result<(), String>> {
        // Z envelope check: pos.z must be within [layer_z, layer_z + effective_layer_height]
        if let Err(e) = self.check_z_envelope(pos.z) {
            return Ok(Err(e));
        }
        // Cardinality invariant: feature_flags.len() == rotated_wall_loop.path.points.len()
        if rotated_wall_loop.feature_flags.len() != rotated_wall_loop.path.points.len() {
            return Ok(Err(format!(
                "CARDINALITY_MISMATCH: feature_flags.len() {} != path.points.len() {}",
                rotated_wall_loop.feature_flags.len(),
                rotated_wall_loop.path.points.len()
            )));
        }
        let origin = self.effective_perimeter_origin();
        self.perimeter_output
            .rotated_wall_loops
            .push(rotated_wall_loop);
        self.perimeter_output.rotated_wall_loop_origins.push(origin);
        self.record_write("PerimeterIR.regions.walls");
        Ok(Ok(()))
    }
    fn set_current_origin(
        &mut self,
        _self_: Resource<PerimeterOutputBuilderData>,
        object_id: String,
        region_id: String,
        variant_chain: Vec<(String, PaintValue)>,
    ) -> wasmtime::Result<Result<(), String>> {
        match region_id.parse::<u64>() {
            Ok(parsed) if parsed.to_string() == region_id => {
                self.explicit_perimeter_origin = Some(OriginId {
                    object_id,
                    region_id: parsed,
                    variant_chain: variant_chain
                        .iter()
                        .map(|(name, value)| (name.clone(), convert_paint_value(value)))
                        .collect(),
                });
                Ok(Ok(()))
            }
            _ => Ok(Err(format!("invalid canonical region-id: {region_id}"))),
        }
    }
    fn drop(&mut self, rep: Resource<PerimeterOutputBuilderData>) -> wasmtime::Result<()> {
        self.table.delete(rep)?;
        Ok(())
    }
}

#[cfg(feature = "wasmtime")]
impl ir::HostGcodeOutputBuilder for HostExecutionContext {
    fn push_move(
        &mut self,
        _self_: Resource<GcodeOutputBuilderData>,
        cmd: GcodeMoveCmd,
    ) -> wasmtime::Result<Result<(), String>> {
        self.gcode_output
            .commands
            .push(GcodeCommandCollected::Move(cmd));
        Ok(Ok(()))
    }
    fn push_retract(
        &mut self,
        _self_: Resource<GcodeOutputBuilderData>,
        length: f32,
        speed: f32,
        mode: WitRetractMode,
    ) -> wasmtime::Result<Result<(), String>> {
        self.gcode_output
            .commands
            .push(GcodeCommandCollected::Retract {
                length,
                speed,
                mode: convert_layer_retract_mode(&mode),
            });
        Ok(Ok(()))
    }
    fn push_unretract(
        &mut self,
        _self_: Resource<GcodeOutputBuilderData>,
        length: f32,
        speed: f32,
        mode: WitRetractMode,
    ) -> wasmtime::Result<Result<(), String>> {
        self.gcode_output
            .commands
            .push(GcodeCommandCollected::Unretract {
                length,
                speed,
                mode: convert_layer_retract_mode(&mode),
            });
        Ok(Ok(()))
    }
    fn push_fan_speed(
        &mut self,
        _self_: Resource<GcodeOutputBuilderData>,
        value: u8,
    ) -> wasmtime::Result<Result<(), String>> {
        self.gcode_output
            .commands
            .push(GcodeCommandCollected::FanSpeed(value));
        Ok(Ok(()))
    }
    fn push_temperature(
        &mut self,
        _self_: Resource<GcodeOutputBuilderData>,
        tool: u32,
        celsius: f32,
        wait: bool,
    ) -> wasmtime::Result<Result<(), String>> {
        self.gcode_output
            .commands
            .push(GcodeCommandCollected::Temperature {
                tool,
                celsius,
                wait,
            });
        Ok(Ok(()))
    }
    fn push_tool_change(
        &mut self,
        _self_: Resource<GcodeOutputBuilderData>,
        after_entity_index: u32,
        from_tool: u32,
        to_tool: u32,
    ) -> wasmtime::Result<Result<(), String>> {
        self.gcode_output
            .commands
            .push(GcodeCommandCollected::ToolChange {
                after_entity_index,
                from_tool,
                to_tool,
            });
        Ok(Ok(()))
    }
    fn push_comment(
        &mut self,
        _self_: Resource<GcodeOutputBuilderData>,
        text: String,
    ) -> wasmtime::Result<Result<(), String>> {
        self.gcode_output
            .commands
            .push(GcodeCommandCollected::Comment(text));
        Ok(Ok(()))
    }
    fn push_raw(
        &mut self,
        _self_: Resource<GcodeOutputBuilderData>,
        text: String,
    ) -> wasmtime::Result<Result<(), String>> {
        self.gcode_output
            .commands
            .push(GcodeCommandCollected::Raw(text));
        Ok(Ok(()))
    }
    fn push_z_hop(
        &mut self,
        _self_: Resource<GcodeOutputBuilderData>,
        after_entity_index: u32,
        hop_height: f32,
    ) -> wasmtime::Result<Result<(), String>> {
        self.gcode_output
            .commands
            .push(GcodeCommandCollected::ZHop {
                after_entity_index,
                hop_height,
            });
        Ok(Ok(()))
    }
    fn drop(&mut self, rep: Resource<GcodeOutputBuilderData>) -> wasmtime::Result<()> {
        self.table.delete(rep)?;
        Ok(())
    }
}

#[cfg(feature = "wasmtime")]
impl ir::HostLayerCollectionBuilder for HostExecutionContext {
    fn set_entity_order(
        &mut self,
        self_: Resource<LayerCollectionBuilderData>,
        items: Vec<(u32, bool)>,
    ) -> wasmtime::Result<Result<(), String>> {
        self.table.get(&self_)?;
        if self.layer_collection_proposal.is_some() {
            return Ok(Err(
                "set-entity-order called twice within one run-path-optimization".into(),
            ));
        }
        self.layer_collection_proposal = Some(items);
        Ok(Ok(()))
    }
    fn get_ordered_entities(
        &mut self,
        self_: Resource<LayerCollectionBuilderData>,
    ) -> wasmtime::Result<Vec<ir::OrderedEntityView>> {
        self.host_get_ordered_entities_call_count =
            self.host_get_ordered_entities_call_count.saturating_add(1);
        HOST_GET_ORDERED_ENTITIES_TOTAL_CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let data = self.table.get(&self_)?;
        let views: Vec<ir::OrderedEntityView> = data
            .ordered_entities
            .iter()
            .map(|v| ir::OrderedEntityView {
                order_lock: v.order_lock,
                original_index: v.original_index,
                tool_index: v.tool_index,
                region_key: ir::RegionKey {
                    variant_chain: Vec::new(),
                    layer_index: v.region_key.global_layer_index as i32,
                    object_id: v.region_key.object_id.clone(),
                    region_id: v.region_key.region_id.to_string(),
                },
                role: ir_to_wit_extrusion_role(&v.role),
                start_point: Point3WithWidth {
                    x: v.start_point.x,
                    y: v.start_point.y,
                    z: v.start_point.z,
                    width: v.start_point.width,
                    flow_factor: v.start_point.flow_factor,
                    overhang_quartile: v.start_point.overhang_quartile,
                    dist_to_top_mm: v.start_point.dist_to_top_mm,
                    overhang_distance_mm: v.start_point.overhang_distance_mm,
                },
                end_point: Point3WithWidth {
                    x: v.end_point.x,
                    y: v.end_point.y,
                    z: v.end_point.z,
                    width: v.end_point.width,
                    flow_factor: v.end_point.flow_factor,
                    overhang_quartile: v.end_point.overhang_quartile,
                    dist_to_top_mm: v.end_point.dist_to_top_mm,
                    overhang_distance_mm: v.end_point.overhang_distance_mm,
                },
                point_count: v.point_count,
            })
            .collect();
        self.runtime_reads
            .push(String::from("LayerCollectionIR.ordered_entities"));
        Ok(views)
    }
    fn set_anchored_event_collection(
        &mut self,
        self_: Resource<LayerCollectionBuilderData>,
        collection: ir::OrderedEventCollection,
    ) -> wasmtime::Result<Result<(), String>> {
        self.table.get(&self_)?;
        self.anchored_events.collection = Some(
            crate::marshal::convert_anchored_events(&collection).map_err(wasmtime::Error::msg)?,
        );
        self.record_write("OrderedEventCollection");
        Ok(Ok(()))
    }
    fn drop(&mut self, rep: Resource<LayerCollectionBuilderData>) -> wasmtime::Result<()> {
        self.table.delete(rep)?;
        Ok(())
    }
}

#[cfg(feature = "wasmtime")]
impl ir::HostSupportOutputBuilder for HostExecutionContext {
    fn push_support_path(
        &mut self,
        _self_: Resource<SupportOutputBuilderData>,
        path: ExtrusionPath3d,
    ) -> wasmtime::Result<Result<(), String>> {
        if let Some(z) = path.points.first().map(|p| p.z) {
            if let Err(e) = self.check_z_envelope(z) {
                return Ok(Err(e));
            }
        }
        let origin = self
            .explicit_perimeter_origin
            .clone()
            .or_else(|| self.current_slice_region.clone());
        self.support_output.support_paths.push(path);
        self.support_output.support_path_origins.push(origin);
        self.record_write("SupportIR");
        Ok(Ok(()))
    }
    fn push_interface_path(
        &mut self,
        _self_: Resource<SupportOutputBuilderData>,
        path: ExtrusionPath3d,
        is_top_interface: bool,
    ) -> wasmtime::Result<Result<(), String>> {
        if let Some(z) = path.points.first().map(|p| p.z) {
            if let Err(e) = self.check_z_envelope(z) {
                return Ok(Err(e));
            }
        }
        let origin = self
            .explicit_perimeter_origin
            .clone()
            .or_else(|| self.current_slice_region.clone());
        self.support_output
            .interface_paths
            .push((path, is_top_interface));
        self.support_output.interface_path_origins.push(origin);
        self.record_write("SupportIR");
        Ok(Ok(()))
    }
    fn push_base_interface_path(
        &mut self,
        _self_: Resource<SupportOutputBuilderData>,
        path: ExtrusionPath3d,
        is_top_interface: bool,
    ) -> wasmtime::Result<Result<(), String>> {
        if let Some(z) = path.points.first().map(|p| p.z) {
            if let Err(e) = self.check_z_envelope(z) {
                return Ok(Err(e));
            }
        }
        let origin = self
            .explicit_perimeter_origin
            .clone()
            .or_else(|| self.current_slice_region.clone());
        self.support_output
            .interface_paths
            .push((path, is_top_interface));
        self.support_output.interface_path_origins.push(origin);
        self.record_write("SupportIR");
        Ok(Ok(()))
    }
    fn push_raft_path(
        &mut self,
        _self_: Resource<SupportOutputBuilderData>,
        path: ExtrusionPath3d,
    ) -> wasmtime::Result<Result<(), String>> {
        if let Some(z) = path.points.first().map(|p| p.z) {
            if let Err(e) = self.check_z_envelope(z) {
                return Ok(Err(e));
            }
        }
        let origin = self
            .explicit_perimeter_origin
            .clone()
            .or_else(|| self.current_slice_region.clone());
        self.support_output.raft_paths.push(path);
        self.support_output.raft_path_origins.push(origin);
        self.record_write("SupportIR");
        Ok(Ok(()))
    }
    fn set_current_origin(
        &mut self,
        _self_: Resource<SupportOutputBuilderData>,
        object_id: String,
        region_id: String,
        variant_chain: Vec<(String, PaintValue)>,
    ) -> wasmtime::Result<Result<(), String>> {
        match region_id.parse::<u64>() {
            Ok(parsed) if parsed.to_string() == region_id => {
                self.explicit_perimeter_origin = Some(OriginId {
                    object_id,
                    region_id: parsed,
                    variant_chain: variant_chain
                        .iter()
                        .map(|(name, value)| (name.clone(), convert_paint_value(value)))
                        .collect(),
                });
                Ok(Ok(()))
            }
            _ => Ok(Err(format!("invalid canonical region-id: {region_id}"))),
        }
    }
    fn drop(&mut self, rep: Resource<SupportOutputBuilderData>) -> wasmtime::Result<()> {
        self.table.delete(rep)?;
        Ok(())
    }
}

/// Borrow the canonical paint-semantic key for a WIT `PaintSemantic`.
/// The four built-in arms delegate to the IR registry, so this function
/// owns no spelling; the `Custom` arm reborrows the payload after rejecting
/// any name that collides with a built-in registry key.
#[cfg(feature = "wasmtime")]
fn wit_paint_semantic_key(semantic: &PaintSemantic) -> wasmtime::Result<&str> {
    match semantic {
        PaintSemantic::Material => Ok(slicer_ir::PaintSemantic::Material.key()),
        PaintSemantic::FuzzySkin => Ok(slicer_ir::PaintSemantic::FuzzySkin.key()),
        PaintSemantic::SupportEnforcer => Ok(slicer_ir::PaintSemantic::SupportEnforcer.key()),
        PaintSemantic::SupportBlocker => Ok(slicer_ir::PaintSemantic::SupportBlocker.key()),
        PaintSemantic::Custom(s) if slicer_ir::PaintSemantic::is_builtin_key(s) => {
            Err(wasmtime::Error::msg(format!(
                "paint semantic name {s:?} collides with a built-in registry key"
            )))
        }
        PaintSemantic::Custom(s) => Ok(s.as_str()),
    }
}

#[cfg(feature = "wasmtime")]
impl ir::HostPaintRegionLayerView for HostExecutionContext {
    fn get_regions(
        &mut self,
        self_: Resource<PaintRegionLayerData>,
        semantic: PaintSemantic,
    ) -> wasmtime::Result<Vec<SemanticRegion>> {
        let key = wit_paint_semantic_key(&semantic)?;
        let data = self.table.get(&self_)?;
        Ok(data
            .regions_by_semantic
            .get(key)
            .cloned()
            .unwrap_or_default())
    }
    fn get_custom_regions(
        &mut self,
        self_: Resource<PaintRegionLayerData>,
        module_id: String,
    ) -> wasmtime::Result<Vec<SemanticRegion>> {
        Ok(self
            .table
            .get(&self_)?
            .custom_regions
            .get(&module_id)
            .cloned()
            .unwrap_or_default())
    }
    fn layer_index(&mut self, self_: Resource<PaintRegionLayerData>) -> wasmtime::Result<i32> {
        Ok(self.table.get(&self_)?.layer_index as i32)
    }
    fn is_raft(&mut self, self_: Resource<PaintRegionLayerData>) -> wasmtime::Result<bool> {
        self.runtime_reads.push(String::from("LayerPlanIR"));
        Ok(self.table.get(&self_)?.is_raft)
    }
    fn drop(&mut self, rep: Resource<PaintRegionLayerData>) -> wasmtime::Result<()> {
        self.table.delete(rep)?;
        Ok(())
    }
}

#[cfg(feature = "wasmtime")]
impl ir::Host for HostExecutionContext {}

// ── Specialist query-view host impls (packet
// layer-module-preparation_01, W7a) ───────────────────────────────────────
//
// The structural support reads relocated from
// `paint-region-layer-view` into the per-world specialist interface
// (`slicer:support-queries/support-queries@1.0.0`). Each importing world
// generates its own copy of the interface module, so the `Host` /
// `HostSupportQueryView` traits exist once per world; all worlds share the
// same backing struct (`SupportQueryViewData`) via the bindgen `with:`
// resource key.

#[cfg(feature = "wasmtime")]
impl layer_infill::slicer::support_queries::support_queries::Host for HostExecutionContext {}
#[cfg(feature = "wasmtime")]
impl layer_support::slicer::support_queries::support_queries::Host for HostExecutionContext {}
#[cfg(feature = "wasmtime")]
impl layer_support_postprocess::slicer::support_queries::support_queries::Host
    for HostExecutionContext
{
}

/// Convert an incoming WIT full-origin query into the IR-keyed form used by
/// the query-view backing maps: `(object_id, region_id, variant_chain)` with
/// each paint value mapped via `convert_paint_value`.
fn wit_chain_to_ir_key(
    object_id: String,
    region_id: String,
    variant_chain: Vec<(String, ir::PaintValue)>,
) -> (String, String, Vec<(String, slicer_ir::PaintValue)>) {
    (
        object_id,
        region_id,
        variant_chain
            .into_iter()
            .map(|(name, value)| (name, convert_paint_value(&value)))
            .collect(),
    )
}

/// Project a `slicer_ir::SupportPlanEntry` into a per-world
/// bindgen-generated `support-plan-entry-view` record. The record type is
/// generated once per stage world (infill and support worlds each emit
/// their own `slicer:support-queries/support-queries` module), so the
/// projection is macro-driven over the world's module path.
macro_rules! wit_support_plan_entry {
    ($($wit:ident)::+) => {
        |entry: &slicer_ir::SupportPlanEntry| -> Result<$($wit)::+::SupportPlanEntryView, String> {
            let skeleton = match entry.skeleton.as_ref() {
                Some(s) => {
                    // The paired-vector rule has one owner (slicer_ir): a
                    // mismatched skeleton is a typed error the guest sees at
                    // the call, never a host panic.
                    s.validate().map_err(|e| e.to_string())?;
                    Some($($wit)::+::SupportPlanViewSkeleton {
                        points: s
                            .points
                            .iter()
                            .map(|p| layer_perimeters::slicer::types::geometry::Point3 {
                                x: p.x,
                                y: p.y,
                                z: p.z,
                            })
                            .collect(),
                        wall_counts: s.wall_counts.clone(),
                    })
                }
                None => None,
            };
            Ok($($wit)::+::SupportPlanEntryView {
                global_layer_index: entry.global_layer_index,
                object_id: entry.object_id.clone(),
                region_id: entry.region_id.to_string(),
                family_id: entry.family_id.clone(),
                demand_ids: entry.demand_ids.clone(),
                body_ids: entry.body_ids.clone(),
                anchor_layer_index: entry.anchor_layer_index,
                anchor_z: entry.anchor_z,
                roles: entry
                    .roles
                    .iter()
                    .map(|role| $($wit)::+::SupportPlanViewRoleRegion {
                        role: match role.role {
                            slicer_ir::SupportPlanRole::SupportBody => {
                                $($wit)::+::SupportPlanViewRole::SupportBody
                            }
                            slicer_ir::SupportPlanRole::TopInterface => {
                                $($wit)::+::SupportPlanViewRole::TopInterface
                            }
                            slicer_ir::SupportPlanRole::BaseInterface => {
                                $($wit)::+::SupportPlanViewRole::BaseInterface
                            }
                            slicer_ir::SupportPlanRole::BottomInterface => {
                                $($wit)::+::SupportPlanViewRole::BottomInterface
                            }
                            slicer_ir::SupportPlanRole::RaftRelated => {
                                $($wit)::+::SupportPlanViewRole::RaftRelated
                            }
                        },
                        regions: ir_to_wit_expolygons(&role.regions),
                    })
                    .collect(),
                skeleton,
                capabilities: entry.capabilities.clone(),
                provenance: entry.provenance.clone(),
                decline_reason: entry.decline_reason.map(|reason| match reason {
                    slicer_ir::SupportPlanDeclineReason::DeclinedPolicy => {
                        $($wit)::+::SupportPlanViewDeclineReason::DeclinedPolicy
                    }
                    slicer_ir::SupportPlanDeclineReason::NoRoute => {
                        $($wit)::+::SupportPlanViewDeclineReason::NoRoute
                    }
                    slicer_ir::SupportPlanDeclineReason::Blocked => {
                        $($wit)::+::SupportPlanViewDeclineReason::Blocked
                    }
                    slicer_ir::SupportPlanDeclineReason::UnsupportedMode => {
                        $($wit)::+::SupportPlanViewDeclineReason::UnsupportedMode
                    }
                }),
            })
        }
    };
}

/// Project a `slicer_ir::RaftPlan` into a per-world bindgen-generated
/// `raft-plan-view` record. Print-wide configuration: identical on every
/// layer.
macro_rules! wit_raft_plan {
    ($($wit:ident)::+) => {
        |raft: &slicer_ir::RaftPlan| -> $($wit)::+::RaftPlanView {
            $($wit)::+::RaftPlanView {
                raft_layers: raft.raft_layers,
                raft_first_layer_density: raft.raft_first_layer_density,
                base_raft_layers: raft.base_raft_layers,
                interface_raft_layers: raft.interface_raft_layers,
            }
        }
    };
}

#[cfg(feature = "wasmtime")]
impl layer_infill::slicer::support_queries::support_queries::HostSupportQueryView
    for HostExecutionContext
{
    fn support_plan_segments(
        &mut self,
        self_: Resource<SupportQueryViewData>,
        object_id: String,
        region_id: String,
        variant_chain: Vec<(String, ir::PaintValue)>,
    ) -> wasmtime::Result<Vec<Vec<layer_perimeters::slicer::types::geometry::Point3WithWidth>>>
    {
        self.runtime_reads.push(String::from("SupportPlanIR"));
        let key = wit_chain_to_ir_key(object_id, region_id, variant_chain);
        Ok(self
            .table
            .get(&self_)?
            .support_plan_segments
            .get(&key)
            .cloned()
            .unwrap_or_default())
    }
    fn support_plan_entries(
        &mut self,
        self_: Resource<SupportQueryViewData>,
        object_id: String,
        region_id: String,
        variant_chain: Vec<(String, ir::PaintValue)>,
    ) -> wasmtime::Result<
        Vec<layer_infill::slicer::support_queries::support_queries::SupportPlanEntryView>,
    > {
        self.runtime_reads.push(String::from("SupportPlanIR"));
        let key = wit_chain_to_ir_key(object_id, region_id, variant_chain);
        match self.table.get(&self_)?.support_plan_entries.get(&key) {
            Some(entries) => entries
                .iter()
                .map(wit_support_plan_entry!(
                    layer_infill::slicer::support_queries::support_queries
                ))
                .collect::<Result<Vec<_>, String>>()
                .map_err(wasmtime::Error::msg),
            None => Ok(Vec::new()),
        }
    }
    fn raft_plan(
        &mut self,
        self_: Resource<SupportQueryViewData>,
    ) -> wasmtime::Result<
        Option<layer_infill::slicer::support_queries::support_queries::RaftPlanView>,
    > {
        self.runtime_reads.push(String::from("SupportPlanIR"));
        Ok(self
            .table
            .get(&self_)?
            .raft_plan
            .as_ref()
            .map(wit_raft_plan!(
                layer_infill::slicer::support_queries::support_queries
            )))
    }
    fn drop(&mut self, rep: Resource<SupportQueryViewData>) -> wasmtime::Result<()> {
        self.table.delete(rep)?;
        Ok(())
    }
}

#[cfg(feature = "wasmtime")]
impl layer_support::slicer::support_queries::support_queries::HostSupportQueryView
    for HostExecutionContext
{
    fn support_plan_segments(
        &mut self,
        self_: Resource<SupportQueryViewData>,
        object_id: String,
        region_id: String,
        variant_chain: Vec<(String, ir::PaintValue)>,
    ) -> wasmtime::Result<Vec<Vec<layer_perimeters::slicer::types::geometry::Point3WithWidth>>>
    {
        self.runtime_reads.push(String::from("SupportPlanIR"));
        let key = wit_chain_to_ir_key(object_id, region_id, variant_chain);
        Ok(self
            .table
            .get(&self_)?
            .support_plan_segments
            .get(&key)
            .cloned()
            .unwrap_or_default())
    }
    fn support_plan_entries(
        &mut self,
        self_: Resource<SupportQueryViewData>,
        object_id: String,
        region_id: String,
        variant_chain: Vec<(String, ir::PaintValue)>,
    ) -> wasmtime::Result<
        Vec<layer_support::slicer::support_queries::support_queries::SupportPlanEntryView>,
    > {
        self.runtime_reads.push(String::from("SupportPlanIR"));
        let key = wit_chain_to_ir_key(object_id, region_id, variant_chain);
        match self.table.get(&self_)?.support_plan_entries.get(&key) {
            Some(entries) => entries
                .iter()
                .map(wit_support_plan_entry!(
                    layer_support::slicer::support_queries::support_queries
                ))
                .collect::<Result<Vec<_>, String>>()
                .map_err(wasmtime::Error::msg),
            None => Ok(Vec::new()),
        }
    }
    fn raft_plan(
        &mut self,
        self_: Resource<SupportQueryViewData>,
    ) -> wasmtime::Result<
        Option<layer_support::slicer::support_queries::support_queries::RaftPlanView>,
    > {
        self.runtime_reads.push(String::from("SupportPlanIR"));
        Ok(self
            .table
            .get(&self_)?
            .raft_plan
            .as_ref()
            .map(wit_raft_plan!(
                layer_support::slicer::support_queries::support_queries
            )))
    }
    fn drop(&mut self, rep: Resource<SupportQueryViewData>) -> wasmtime::Result<()> {
        self.table.delete(rep)?;
        Ok(())
    }
}

#[cfg(feature = "wasmtime")]
impl layer_support_postprocess::slicer::support_queries::support_queries::HostSupportQueryView
    for HostExecutionContext
{
    fn support_plan_segments(
        &mut self,
        self_: Resource<SupportQueryViewData>,
        object_id: String,
        region_id: String,
        variant_chain: Vec<(String, ir::PaintValue)>,
    ) -> wasmtime::Result<Vec<Vec<layer_perimeters::slicer::types::geometry::Point3WithWidth>>>
    {
        self.runtime_reads.push(String::from("SupportPlanIR"));
        let key = wit_chain_to_ir_key(object_id, region_id, variant_chain);
        Ok(self
            .table
            .get(&self_)?
            .support_plan_segments
            .get(&key)
            .cloned()
            .unwrap_or_default())
    }
    fn support_plan_entries(
        &mut self,
        self_: Resource<SupportQueryViewData>,
        object_id: String,
        region_id: String,
        variant_chain: Vec<(String, ir::PaintValue)>,
    ) -> wasmtime::Result<
        Vec<layer_support_postprocess::slicer::support_queries::support_queries::SupportPlanEntryView>,
    >{
        self.runtime_reads.push(String::from("SupportPlanIR"));
        let key = wit_chain_to_ir_key(object_id, region_id, variant_chain);
        match self.table.get(&self_)?.support_plan_entries.get(&key) {
            Some(entries) => entries
                .iter()
                .map(wit_support_plan_entry!(
                    layer_support_postprocess::slicer::support_queries::support_queries
                ))
                .collect::<Result<Vec<_>, String>>()
                .map_err(wasmtime::Error::msg),
            None => Ok(Vec::new()),
        }
    }
    fn raft_plan(
        &mut self,
        self_: Resource<SupportQueryViewData>,
    ) -> wasmtime::Result<
        Option<layer_support_postprocess::slicer::support_queries::support_queries::RaftPlanView>,
    > {
        self.runtime_reads.push(String::from("SupportPlanIR"));
        Ok(self
            .table
            .get(&self_)?
            .raft_plan
            .as_ref()
            .map(wit_raft_plan!(
                layer_support_postprocess::slicer::support_queries::support_queries
            )))
    }
    fn drop(&mut self, rep: Resource<SupportQueryViewData>) -> wasmtime::Result<()> {
        self.table.delete(rep)?;
        Ok(())
    }
}

// The non-layer world host-services impls are generated inline in each
// world's mod block, calling through to the shared conversion+Clipper2
// infrastructure defined below the layer world's impls. The macro approach
// was abandoned due to Rust's qualified-path limitations in macro expansion.

// ── Prepass world host trait impls ─────────────────────────────────────

#[cfg(feature = "wasmtime")]
mod prepass_impls {
    use super::*;

    // Geometry, host-services, and module-errors types are all remapped onto
    // the layer world's types via `with:` in the bindgen! block (packet 114).
    // IR↔WIT converters (`wit_to_ir_expolygon`, `ir_to_wit_expolygon`,
    // `ir_point3_to_layer`, `ir_bounds_to_layer`) are reused via `use super::*`.

    // `pct` config-types `Host`/`HostConfigView` impls are the layer
    // world's (Phase 3 remap); reused via `use super::*`, not regenerated.

    // Prepass stage resources
    use super::prepass_layer_planning as plp;
    use super::prepass_mesh_analysis as pma;
    use super::prepass_seam_planning as psp;
    use super::prepass_slice_postprocess as pspp;
    use super::prepass_support_geometry as psg;

    /// Cheap identity check shared by every `slice-postprocess-output`
    /// call. The messages are the SDK's, so the native leg's
    /// `check_prepass_slice_postprocess_output` reports the same text.
    fn check_slice_postprocess_key(key: &pspp::RegionKey) -> Option<String> {
        key.object_id.is_empty().then(|| {
            String::from(slicer_sdk::paint_wire::SLICE_POSTPROCESS_EMPTY_OBJECT_ID_MESSAGE)
        })
    }

    impl pspp::HostSlicePostprocessOutput for HostExecutionContext {
        fn set_polygons(
            &mut self,
            _handle: Resource<pspp::SlicePostprocessOutput>,
            key: pspp::RegionKey,
            polygons: Vec<pspp::slicer::types::geometry::ExPolygon>,
        ) -> wasmtime::Result<Result<(), String>> {
            if let Some(reason) = check_slice_postprocess_key(&key) {
                return Ok(Err(reason));
            }
            self.prepass_slice_polygon_updates.push((key, polygons));
            Ok(Ok(()))
        }
        fn set_uncompensated_polygons(
            &mut self,
            _handle: Resource<pspp::SlicePostprocessOutput>,
            key: pspp::RegionKey,
            polygons: Vec<pspp::slicer::types::geometry::ExPolygon>,
        ) -> wasmtime::Result<Result<(), String>> {
            if let Some(reason) = check_slice_postprocess_key(&key) {
                return Ok(Err(reason));
            }
            self.prepass_slice_uncompensated_updates
                .push((key, polygons));
            Ok(Ok(()))
        }
        fn set_path_z(
            &mut self,
            _handle: Resource<pspp::SlicePostprocessOutput>,
            update: pspp::PathZUpdate,
        ) -> wasmtime::Result<Result<(), String>> {
            if let Some(reason) = check_slice_postprocess_key(&update.key) {
                return Ok(Err(reason));
            }
            if !update.z.is_finite() {
                return Ok(Err(String::from(
                    slicer_sdk::paint_wire::SLICE_POSTPROCESS_NON_FINITE_Z_MESSAGE,
                )));
            }
            self.prepass_slice_path_z_updates.push(update);
            Ok(Ok(()))
        }
        fn drop(&mut self, rep: Resource<pspp::SlicePostprocessOutput>) -> wasmtime::Result<()> {
            let typed: Resource<SlicePostprocessOutputData> = Resource::new_own(rep.rep());
            self.table.delete(typed)?;
            Ok(())
        }
    }

    impl pspp::HostSlicePostprocessView for HostExecutionContext {
        fn regions(
            &mut self,
            self_: Resource<pspp::SlicePostprocessView>,
        ) -> wasmtime::Result<Vec<pspp::SliceRegion>> {
            self.runtime_reads.push(String::from("SliceIR"));
            let typed: Resource<SlicePostprocessViewData> = Resource::new_own(self_.rep());
            Ok(self.table.get(&typed)?.regions.clone())
        }

        fn region_config(
            &mut self,
            self_: Resource<pspp::SlicePostprocessView>,
            key: pspp::RegionKey,
        ) -> wasmtime::Result<Option<Resource<ConfigViewData>>> {
            self.runtime_reads.push(String::from("SliceIR.config"));
            let ir_key = match parse_canonical_region_id(&key.region_id) {
                Ok(region_id) => slicer_ir::RegionKey {
                    global_layer_index: key.global_layer_index,
                    object_id: key.object_id.clone(),
                    region_id,
                    variant_chain: key
                        .variant_chain
                        .iter()
                        .map(|(semantic, value)| {
                            (
                                semantic.clone(),
                                crate::marshal::leaf::convert_paint_value(value),
                            )
                        })
                        .collect(),
                },
                Err(_) => return Ok(None),
            };
            let typed: Resource<SlicePostprocessViewData> = Resource::new_own(self_.rep());
            let config = self.table.get(&typed)?.region_configs.get(&ir_key).cloned();
            match config {
                Some(view) => Ok(Some(self.push_config_view(config_view_to_data(&view))?)),
                None => Ok(None),
            }
        }

        fn drop(&mut self, rep: Resource<pspp::SlicePostprocessView>) -> wasmtime::Result<()> {
            let typed: Resource<SlicePostprocessViewData> = Resource::new_own(rep.rep());
            self.table.delete(typed)?;
            Ok(())
        }
    }

    impl pma::HostMeshAnalysisOutput for HostExecutionContext {
        fn push_facet_annotation(
            &mut self,
            _handle: Resource<pma::MeshAnalysisOutput>,
            object_id: String,
            annotation: pma::FacetAnnotation,
        ) -> wasmtime::Result<Result<(), String>> {
            if object_id.is_empty() {
                return Ok(Err(String::from(
                    "mesh-analysis-output: object-id must be non-empty",
                )));
            }
            if !annotation.slope_angle_deg.is_finite() {
                return Ok(Err(format!(
                    "mesh-analysis-output: object '{}' facet {} has non-finite slope_angle_deg={}",
                    object_id, annotation.facet_index, annotation.slope_angle_deg
                )));
            }
            self.mesh_analysis_annotations.push((object_id, annotation));
            Ok(Ok(()))
        }
        fn push_surface_group(
            &mut self,
            _handle: Resource<pma::MeshAnalysisOutput>,
            object_id: String,
            group: pma::SurfaceGroupProposal,
        ) -> wasmtime::Result<Result<(), String>> {
            if object_id.is_empty() {
                return Ok(Err(String::from(
                    "mesh-analysis-output: object-id must be non-empty",
                )));
            }
            if !group.z_min.is_finite() || !group.z_max.is_finite() {
                return Ok(Err(format!(
                    "mesh-analysis-output: object '{}' surface group has non-finite z bounds (z_min={}, z_max={})",
                    object_id, group.z_min, group.z_max
                )));
            }
            if group.z_max < group.z_min {
                return Ok(Err(format!(
                    "mesh-analysis-output: object '{}' surface group has z_max={} < z_min={}",
                    object_id, group.z_max, group.z_min
                )));
            }
            self.mesh_analysis_surface_groups.push((object_id, group));
            Ok(Ok(()))
        }
        fn drop(&mut self, rep: Resource<pma::MeshAnalysisOutput>) -> wasmtime::Result<()> {
            let typed: Resource<MeshAnalysisOutputData> = Resource::new_own(rep.rep());
            self.table.delete(typed)?;
            Ok(())
        }
    }

    impl plp::HostLayerPlanOutput for HostExecutionContext {
        fn push_layer(
            &mut self,
            _handle: Resource<plp::LayerPlanOutput>,
            proposal: plp::LayerProposal,
        ) -> wasmtime::Result<Result<(), String>> {
            // Validate the proposal before collecting it.
            if !proposal.z.is_finite() || proposal.z < 0.0 {
                return Ok(Err(format!(
                    "layer-plan-output: invalid z={} (must be finite and non-negative)",
                    proposal.z
                )));
            }
            for r in &proposal.active_regions {
                if !r.effective_layer_height.is_finite() || r.effective_layer_height <= 0.0 {
                    return Ok(Err(format!(
                        "layer-plan-output: region '{}'/'{}'  has invalid effective_layer_height={} \
                         (must be finite and positive)",
                        r.object_id, r.region_id, r.effective_layer_height
                    )));
                }
            }
            self.layer_plan_proposals.push(proposal);
            Ok(Ok(()))
        }
        fn drop(&mut self, rep: Resource<plp::LayerPlanOutput>) -> wasmtime::Result<()> {
            let typed: Resource<LayerPlanOutputData> = Resource::new_own(rep.rep());
            self.table.delete(typed)?;
            Ok(())
        }
    }

    impl psp::HostSeamPlanningOutput for HostExecutionContext {
        fn push_seam_plan(
            &mut self,
            _handle: Resource<psp::SeamPlanningOutput>,
            entry: psp::SeamPlanEntry,
        ) -> wasmtime::Result<Result<(), String>> {
            // Validate before collecting. Empty object-id would corrupt
            // the RegionKey construction in the harvest helper.
            if entry.object_id.is_empty() {
                return Ok(Err(String::from(
                    "seam-planning-output: object-id must be non-empty",
                )));
            }
            if entry.region_id.is_empty() {
                return Ok(Err(String::from(
                    "seam-planning-output: region-id must be non-empty",
                )));
            }
            if !entry.chosen_position.x.is_finite()
                || !entry.chosen_position.y.is_finite()
                || !entry.chosen_position.z.is_finite()
            {
                return Ok(Err(String::from(
                    "seam-planning-output: chosen_position must have finite coordinates",
                )));
            }
            self.seam_plan_entries.push(entry);
            Ok(Ok(()))
        }
        fn drop(&mut self, rep: Resource<psp::SeamPlanningOutput>) -> wasmtime::Result<()> {
            let typed: Resource<SeamPlanningOutputData> = Resource::new_own(rep.rep());
            self.table.delete(typed)?;
            Ok(())
        }
    }

    impl psp::HostSeamPlanningView for HostExecutionContext {
        fn regions(
            &mut self,
            self_: Resource<psp::SeamPlanningView>,
        ) -> wasmtime::Result<Vec<psp::SeamPlanningRegionInput>> {
            self.runtime_reads.push(String::from("SliceIR"));
            let typed: Resource<SeamPlanningViewData> = Resource::new_own(self_.rep());
            Ok(self.table.get(&typed)?.regions.clone())
        }

        fn drop(&mut self, rep: Resource<psp::SeamPlanningView>) -> wasmtime::Result<()> {
            let typed: Resource<SeamPlanningViewData> = Resource::new_own(rep.rep());
            self.table.delete(typed)?;
            Ok(())
        }
    }

    impl psg::HostSupportGeometryOutput for HostExecutionContext {
        fn push_support_plan_entry(
            &mut self,
            _handle: Resource<psg::SupportGeometryOutput>,
            entry: psg::SupportPlanEntry,
        ) -> wasmtime::Result<Result<(), String>> {
            // Validate before collecting: an empty object-id/region-id would
            // corrupt the RegionKey construction in harvest_support_plan_ir.
            // Matches the sibling seam-planning-output / mesh-analysis-output
            // validators (the packet's "mirror seam-planning" instruction).
            if entry.object_id.is_empty() {
                return Ok(Err(String::from(
                    "support-geometry-output: object-id must be non-empty",
                )));
            }
            if entry.region_id.is_empty() {
                return Ok(Err(String::from(
                    "support-geometry-output: region-id must be non-empty",
                )));
            }
            self.support_plan_entries.push(entry);
            Ok(Ok(()))
        }
        fn push_raft_plan(
            &mut self,
            _handle: Resource<psg::SupportGeometryOutput>,
            plan: psg::RaftPlan,
        ) -> wasmtime::Result<Result<(), String>> {
            if self.raft_plan.is_some() {
                return Ok(Err(String::from(
                    "support-geometry-output: raft-plan may only be pushed once",
                )));
            }
            self.raft_plan = Some(plan);
            Ok(Ok(()))
        }
        fn push_diagnostic(
            &mut self,
            _handle: Resource<psg::SupportGeometryOutput>,
            d: psg::Diagnostic,
        ) -> wasmtime::Result<Result<(), String>> {
            let severity = match d.severity {
                psg::SeverityLevel::Trace => slicer_ir::DiagnosticSeverity::Trace,
                psg::SeverityLevel::Debug => slicer_ir::DiagnosticSeverity::Debug,
                psg::SeverityLevel::Info => slicer_ir::DiagnosticSeverity::Info,
                psg::SeverityLevel::Warn => slicer_ir::DiagnosticSeverity::Warn,
                psg::SeverityLevel::Error => slicer_ir::DiagnosticSeverity::Error,
            };
            self.diagnostics.push(slicer_ir::Diagnostic {
                severity,
                code: d.code,
                layer: d.layer,
                object_id: d.object_id,
                message: d.message,
            });
            Ok(Ok(()))
        }
        fn drop(&mut self, rep: Resource<psg::SupportGeometryOutput>) -> wasmtime::Result<()> {
            let typed: Resource<SupportGeometryOutputData> = Resource::new_own(rep.rep());
            self.table.delete(typed)?;
            Ok(())
        }
    }

    // The per-stage prepass `Host` trait impls for mesh-analysis / layer-planning
    // / seam-planning / seam-planning's prepass-types / support-geometry
    // / support-geometry's prepass-types import live in dispatch.rs (packet
    // 164 dispatch rewiring) — empty body, no methods, just the marker for
    // `add_to_linker` constraint.
}

// ── Finalization world host trait impls ────────────────────────────────

#[cfg(feature = "wasmtime")]
mod finalization_impls {
    // Per packet 163, the per-stage finalization world
    // (`slicer:finalization-layer-finalization/layer-finalization-module`)
    // puts its `layer-finalization-types` interface under a deep
    // bindgen-generated sub-path. The host crate re-exports those
    // types under `host::finalization_types::*` (above). `fm` aliases
    // that re-export namespace so the host trait impls below keep
    // using the `fm::Type` form they had under the old monolithic
    // `world-finalization.wit`.
    use super::finalization_types as fm;
    use super::*;
    use finalization_layer::slicer::finalization_layer_finalization::layer_finalization_types as fgeo;
    // `host-services` and `module-errors` are also remapped onto the layer
    // world's types via `with:` in the bindgen! block (packet 114).

    // `fct` config-types `Host`/`HostConfigView` impls are the layer
    // world's (Phase 3 remap); reused via `use super::*`, not regenerated.

    /// Host-to-guest finalization region key. `PaintValue::Custom` has no
    /// WIT case; the single owner `slicer_ir::paint_wire::degrade_paint_value`
    /// degrades it, as on every other view.
    fn finalization_region_key_ir_to_wit(key: &slicer_ir::RegionKey) -> fm::RegionKey {
        fm::RegionKey {
            layer_index: key.global_layer_index,
            object_id: key.object_id.clone(),
            region_id: key.region_id.to_string(),
            variant_chain: key
                .variant_chain
                .iter()
                .map(|(name, value)| {
                    let value = match slicer_ir::paint_wire::degrade_paint_value(value) {
                        slicer_ir::PaintValue::Flag(v) => fm::PaintValue::Flag(v),
                        slicer_ir::PaintValue::Scalar(v) => fm::PaintValue::Scalar(v),
                        slicer_ir::PaintValue::ToolIndex(v) => fm::PaintValue::ToolIndex(v),
                        slicer_ir::PaintValue::Custom(_) => {
                            unreachable!("degrade_paint_value maps every Custom value away")
                        }
                    };
                    (name.clone(), value)
                })
                .collect(),
        }
    }

    /// Guest-to-host finalization variant chain, order preserved.
    fn finalization_chain_wit_to_ir(
        chain: &[(String, fm::PaintValue)],
    ) -> Vec<(String, slicer_ir::PaintValue)> {
        chain
            .iter()
            .map(|(name, value)| {
                let value = match value {
                    fm::PaintValue::Flag(v) => slicer_ir::PaintValue::Flag(*v),
                    fm::PaintValue::Scalar(v) => slicer_ir::PaintValue::Scalar(*v),
                    fm::PaintValue::ToolIndex(v) => slicer_ir::PaintValue::ToolIndex(*v),
                };
                (name.clone(), value)
            })
            .collect()
    }

    /// Convert a wit-bindgen finalization-world `ExtrusionPath3d` record
    /// into the documented `slicer_ir::ExtrusionPath3D`.
    fn finalization_path_wit_to_ir(p: &fgeo::ExtrusionPath3d) -> slicer_ir::ExtrusionPath3D {
        slicer_ir::ExtrusionPath3D {
            points: p
                .points
                .iter()
                .map(|pt| slicer_ir::Point3WithWidth {
                    x: pt.x,
                    y: pt.y,
                    z: pt.z,
                    width: pt.width,
                    flow_factor: pt.flow_factor,
                    overhang_quartile: pt.overhang_quartile,
                    dist_to_top_mm: pt.dist_to_top_mm,
                    overhang_distance_mm: None,
                })
                .collect(),
            role: crate::marshal::leaf::convert_extrusion_role(&p.role),
            speed_factor: p.speed_factor,
            order_lock: p.order_lock,
            tool_index: p.tool_index,
        }
    }

    // finalization_role_wit_to_ir removed (packet 115); call site now uses convert_extrusion_role.

    impl fm::HostLayerCollectionView for HostExecutionContext {
        fn layer_index(
            &mut self,
            self_: Resource<fm::LayerCollectionView>,
        ) -> wasmtime::Result<u32> {
            self.runtime_reads.push(String::from("LayerCollectionIR"));
            let typed: Resource<LayerCollectionViewData> = Resource::new_borrow(self_.rep());
            let data = self.table.get(&typed)?;
            Ok(data.layer_index)
        }
        fn z(&mut self, self_: Resource<fm::LayerCollectionView>) -> wasmtime::Result<f32> {
            self.runtime_reads.push(String::from("LayerCollectionIR"));
            let typed: Resource<LayerCollectionViewData> = Resource::new_borrow(self_.rep());
            let data = self.table.get(&typed)?;
            Ok(data.z)
        }
        fn entity_count(
            &mut self,
            self_: Resource<fm::LayerCollectionView>,
        ) -> wasmtime::Result<u32> {
            self.runtime_reads.push(String::from("LayerCollectionIR"));
            let typed: Resource<LayerCollectionViewData> = Resource::new_borrow(self_.rep());
            let data = self.table.get(&typed)?;
            Ok(data.entity_count)
        }
        fn tool_changes(
            &mut self,
            self_: Resource<fm::LayerCollectionView>,
        ) -> wasmtime::Result<Vec<fm::ToolChangeView>> {
            self.runtime_reads.push(String::from("LayerCollectionIR"));
            let typed: Resource<LayerCollectionViewData> = Resource::new_borrow(self_.rep());
            let data = self.table.get(&typed)?;
            Ok(data
                .tool_changes
                .iter()
                .map(
                    |(after_entity_index, from_tool, to_tool)| fm::ToolChangeView {
                        after_entity_index: *after_entity_index,
                        from_tool: *from_tool,
                        to_tool: *to_tool,
                    },
                )
                .collect())
        }
        fn ordered_entities(
            &mut self,
            self_: Resource<fm::LayerCollectionView>,
        ) -> wasmtime::Result<Vec<fm::PrintEntityView>> {
            self.runtime_reads.push(String::from("LayerCollectionIR"));
            let typed: Resource<LayerCollectionViewData> = Resource::new_borrow(self_.rep());
            let data = self.table.get(&typed)?;
            Ok(data
                .ordered_entities
                .iter()
                .map(|entity| fm::PrintEntityView {
                    entity_id: entity.entity_id,
                    path: ir_to_wit_extrusion_path(&entity.path),
                    role: ir_to_wit_extrusion_role(&entity.role),
                    tool_index: entity.tool_index,
                    region_key: finalization_region_key_ir_to_wit(&entity.region_key),
                    topo_order: entity.topo_order,
                })
                .collect())
        }
        fn z_hops(
            &mut self,
            self_: Resource<fm::LayerCollectionView>,
        ) -> wasmtime::Result<Vec<fm::ZHopView>> {
            self.runtime_reads.push(String::from("LayerCollectionIR"));
            let typed: Resource<LayerCollectionViewData> = Resource::new_borrow(self_.rep());
            let data = self.table.get(&typed)?;
            Ok(data
                .z_hops
                .iter()
                .map(|z_hop| fm::ZHopView {
                    after_entity_index: z_hop.after_entity_index,
                    hop_height: z_hop.hop_height,
                })
                .collect())
        }
        fn travel_moves(
            &mut self,
            self_: Resource<fm::LayerCollectionView>,
        ) -> wasmtime::Result<Vec<fm::TravelMoveView>> {
            self.runtime_reads.push(String::from("LayerCollectionIR"));
            let typed: Resource<LayerCollectionViewData> = Resource::new_borrow(self_.rep());
            let data = self.table.get(&typed)?;
            Ok(data
                .travel_moves
                .iter()
                .map(|travel| fm::TravelMoveView {
                    entity_id: travel.entity_id,
                    x: travel.x,
                    y: travel.y,
                    z: travel.z,
                    f: travel.f,
                })
                .collect())
        }
        fn retracts(
            &mut self,
            self_: Resource<fm::LayerCollectionView>,
        ) -> wasmtime::Result<Vec<fm::TravelRetractView>> {
            self.runtime_reads.push(String::from("LayerCollectionIR"));
            let typed: Resource<LayerCollectionViewData> = Resource::new_borrow(self_.rep());
            let data = self.table.get(&typed)?;
            Ok(data
                .retracts
                .iter()
                .map(|retract| fm::TravelRetractView {
                    after_entity_index: retract.after_entity_index,
                    length: retract.length,
                    speed: retract.speed,
                    is_unretract: retract.is_unretract,
                    mode: match retract.mode {
                        slicer_ir::RetractMode::Gcode => fm::RetractModeView::Gcode,
                        slicer_ir::RetractMode::Firmware => fm::RetractModeView::Firmware,
                    },
                })
                .collect())
        }
        fn speed_profiles(
            &mut self,
            self_: Resource<fm::LayerCollectionView>,
        ) -> wasmtime::Result<Vec<fm::EntitySpeedProfileView>> {
            self.runtime_reads.push(String::from("LayerCollectionIR"));
            let typed: Resource<LayerCollectionViewData> = Resource::new_borrow(self_.rep());
            let data = self.table.get(&typed)?;
            Ok(data
                .speed_profiles
                .iter()
                .map(|profile| fm::EntitySpeedProfileView {
                    entity_id: profile.entity_id,
                    factors: profile.factors.clone(),
                })
                .collect())
        }
        fn annotations(
            &mut self,
            self_: Resource<fm::LayerCollectionView>,
        ) -> wasmtime::Result<Vec<fm::AnnotationView>> {
            self.runtime_reads.push(String::from("LayerCollectionIR"));
            let typed: Resource<LayerCollectionViewData> = Resource::new_borrow(self_.rep());
            let data = self.table.get(&typed)?;
            Ok(data
                .annotations
                .iter()
                .map(|annotation| fm::AnnotationView {
                    layer_index: data.layer_index,
                    after_entity_index: annotation.after_entity_index,
                    kind: match &annotation.kind {
                        slicer_ir::LayerAnnotationKind::Comment(text) => {
                            fm::AnnotationKind::Comment(text.clone())
                        }
                        slicer_ir::LayerAnnotationKind::Raw(text) => {
                            fm::AnnotationKind::Raw(text.clone())
                        }
                    },
                })
                .collect())
        }
        fn drop(&mut self, rep: Resource<fm::LayerCollectionView>) -> wasmtime::Result<()> {
            let typed: Resource<LayerCollectionViewData> = Resource::new_own(rep.rep());
            self.table.delete(typed)?;
            Ok(())
        }
    }

    impl fm::HostFinalizationOutputBuilder for HostExecutionContext {
        // Ticket 47: the annotation relay. The SDK-side PartCooling
        // `push_fan_speed`/`push_annotation` stream becomes a drainable
        // carrier: the host records it here, the macro's WASM drain-back
        // (build_finalization_world_glue) replays it, and
        // `apply_finalization_pushes` merges it into the target layer — the
        // same path the native leg's `apply_to` already takes. Before this
        // method existed, the WIT channel was missing and the WASM drain-back
        // silently dropped `sdk_output.annotations()`, so the external leg
        // emitted zero fan commands while the integrated leg printed all of
        // them (t47 gate proof, integrated `M106 S255` × 279 + `M107` × 2).
        fn push_annotation(
            &mut self,
            self_: Resource<fm::FinalizationOutputBuilder>,
            annotation: fm::AnnotationView,
        ) -> wasmtime::Result<Result<(), String>> {
            if let Err(message) = check_finalization_annotation_write(
                &self.module_id,
                "PostPass::LayerFinalization",
                &self.finalization_ir_writes,
            ) {
                self.finalization_write_denial
                    .get_or_insert_with(|| message.clone());
                return Ok(Err(message));
            }
            let typed: Resource<FinalizationOutputBuilderData> = Resource::new_borrow(self_.rep());
            let data = self.table.get_mut(&typed)?;
            let kind = match annotation.kind {
                fm::AnnotationKind::Comment(text) => slicer_ir::LayerAnnotationKind::Comment(text),
                fm::AnnotationKind::Raw(text) => slicer_ir::LayerAnnotationKind::Raw(text),
            };
            data.annotations.push((
                annotation.layer_index,
                slicer_ir::LayerAnnotation {
                    after_entity_index: annotation.after_entity_index,
                    kind,
                },
            ));
            self.record_write("LayerCollectionIR.annotations");
            Ok(Ok(()))
        }
        fn push_point_annotation(
            &mut self,
            self_: Resource<fm::FinalizationOutputBuilder>,
            layer_index: u32,
            entity_id: u64,
            point_index: u32,
            kind: fm::AnnotationKind,
        ) -> wasmtime::Result<Result<(), String>> {
            if let Err(message) = check_finalization_write_path(
                &self.module_id,
                "PostPass::LayerFinalization",
                &self.finalization_ir_writes,
                "LayerCollectionIR.point_annotations",
            ) {
                self.finalization_write_denial
                    .get_or_insert_with(|| message.clone());
                return Ok(Err(message));
            }
            let typed: Resource<FinalizationOutputBuilderData> = Resource::new_borrow(self_.rep());
            let data = self.table.get_mut(&typed)?;
            let kind = match kind {
                fm::AnnotationKind::Comment(text) => slicer_ir::LayerAnnotationKind::Comment(text),
                fm::AnnotationKind::Raw(text) => slicer_ir::LayerAnnotationKind::Raw(text),
            };
            data.point_annotations.push((
                layer_index,
                slicer_ir::EntityPointAnnotation {
                    entity_id,
                    point_index,
                    kind,
                },
            ));
            self.record_write("LayerCollectionIR.point_annotations");
            Ok(Ok(()))
        }
        fn push_entity_to_layer(
            &mut self,
            self_: Resource<fm::FinalizationOutputBuilder>,
            layer_index: u32,
            path: fgeo::ExtrusionPath3d,
            tool_index: u32,
            region_key: fm::RegionKey,
        ) -> wasmtime::Result<Result<(), String>> {
            let typed: Resource<FinalizationOutputBuilderData> = Resource::new_borrow(self_.rep());
            let data = self.table.get_mut(&typed)?;
            let region_id = match super::parse_canonical_region_id(&region_key.region_id) {
                Ok(region_id) => region_id,
                Err(reason) => {
                    return Ok(Err(format!(
                        "finalization-output-builder: region '{}'/'{}' has invalid region-id: {reason}",
                        region_key.object_id, region_key.region_id
                    )));
                }
            };
            let ir_region_key = slicer_ir::RegionKey {
                global_layer_index: region_key.layer_index,
                object_id: region_key.object_id,
                region_id,
                variant_chain: finalization_chain_wit_to_ir(&region_key.variant_chain),
            };
            data.pushes.push(FinalizationBuilderPush::EntityToLayer {
                layer_index,
                path: finalization_path_wit_to_ir(&path),
                tool_index,
                region_key: ir_region_key,
            });
            Ok(Ok(()))
        }
        fn push_entity_with_priority(
            &mut self,
            self_: Resource<fm::FinalizationOutputBuilder>,
            layer_index: u32,
            path: fgeo::ExtrusionPath3d,
            tool_index: u32,
            region_key: fm::RegionKey,
            priority: u32,
        ) -> wasmtime::Result<Result<(), String>> {
            let typed: Resource<FinalizationOutputBuilderData> = Resource::new_borrow(self_.rep());
            let data = self.table.get_mut(&typed)?;
            let region_id = match super::parse_canonical_region_id(&region_key.region_id) {
                Ok(region_id) => region_id,
                Err(reason) => {
                    return Ok(Err(format!(
                        "finalization-output-builder: region '{}'/'{}' has invalid region-id: {reason}",
                        region_key.object_id, region_key.region_id
                    )));
                }
            };
            let ir_region_key = slicer_ir::RegionKey {
                global_layer_index: region_key.layer_index,
                object_id: region_key.object_id,
                region_id,
                variant_chain: finalization_chain_wit_to_ir(&region_key.variant_chain),
            };
            data.pushes
                .push(FinalizationBuilderPush::EntityToLayerWithPriority {
                    layer_index,
                    path: finalization_path_wit_to_ir(&path),
                    tool_index,
                    region_key: ir_region_key,
                    priority,
                });
            Ok(Ok(()))
        }
        fn modify_entity(
            &mut self,
            self_: Resource<fm::FinalizationOutputBuilder>,
            layer_index: u32,
            entity_id: u64,
            mutation: fm::EntityMutation,
        ) -> wasmtime::Result<Result<(), String>> {
            let typed: Resource<FinalizationOutputBuilderData> = Resource::new_borrow(self_.rep());
            let data = self.table.get_mut(&typed)?;
            let wit_mutation = match mutation {
                fm::EntityMutation::SetSpeedFactor(v) => WitEntityMutation::SetSpeedFactor(v),
                fm::EntityMutation::SetFlowFactor(v) => WitEntityMutation::SetFlowFactor(v),
                fm::EntityMutation::SetPathPoints(v) => WitEntityMutation::SetPathPoints(v),
                fm::EntityMutation::SetContouredPathPoints(v) => {
                    WitEntityMutation::SetContouredPathPoints(v)
                }
                fm::EntityMutation::SetPointSpeedFactors(v) => {
                    WitEntityMutation::SetPointSpeedFactors(v)
                }
            };
            data.pushes.push(FinalizationBuilderPush::ModifyEntity {
                layer_index,
                entity_id,
                mutation: wit_mutation,
            });
            Ok(Ok(()))
        }
        fn sort_layer_by(
            &mut self,
            self_: Resource<fm::FinalizationOutputBuilder>,
            layer_index: u32,
            key: fm::SortKey,
        ) -> wasmtime::Result<Result<(), String>> {
            let typed: Resource<FinalizationOutputBuilderData> = Resource::new_borrow(self_.rep());
            let data = self.table.get_mut(&typed)?;
            let wit_key = match key {
                fm::SortKey::ByPriorityAndEntityId => WitSortKey::ByPriorityAndEntityId,
                fm::SortKey::ByEntityId => WitSortKey::ByEntityId,
                fm::SortKey::ByObjectIdThenPriority => WitSortKey::ByObjectIdThenPriority,
            };
            data.pushes.push(FinalizationBuilderPush::SortLayerBy {
                layer_index,
                key: wit_key,
            });
            Ok(Ok(()))
        }
        fn insert_synthetic_layer_after(
            &mut self,
            self_: Resource<fm::FinalizationOutputBuilder>,
            idx: u32,
            layer_data: fm::SyntheticLayerData,
        ) -> wasmtime::Result<Result<(), String>> {
            let typed: Resource<FinalizationOutputBuilderData> = Resource::new_borrow(self_.rep());
            let data = self.table.get_mut(&typed)?;
            data.pushes
                .push(FinalizationBuilderPush::InsertSyntheticLayerAfter {
                    idx,
                    z: layer_data.z,
                    paths: layer_data
                        .paths
                        .iter()
                        .map(finalization_path_wit_to_ir)
                        .collect(),
                });
            Ok(Ok(()))
        }
        fn insert_synthetic_layer(
            &mut self,
            self_: Resource<fm::FinalizationOutputBuilder>,
            z: f32,
            paths: Vec<fgeo::ExtrusionPath3d>,
        ) -> wasmtime::Result<Result<(), String>> {
            let typed: Resource<FinalizationOutputBuilderData> = Resource::new_borrow(self_.rep());
            let data = self.table.get_mut(&typed)?;
            data.pushes.push(FinalizationBuilderPush::SyntheticLayer {
                z,
                paths: paths.iter().map(finalization_path_wit_to_ir).collect(),
            });
            Ok(Ok(()))
        }
        fn insert_entity_at(
            &mut self,
            self_: Resource<fm::FinalizationOutputBuilder>,
            layer_index: u32,
            position: u32,
            path: fgeo::ExtrusionPath3d,
            tool_index: u32,
            region_key: fm::RegionKey,
        ) -> wasmtime::Result<Result<(), String>> {
            let typed: Resource<FinalizationOutputBuilderData> = Resource::new_borrow(self_.rep());
            let data = self.table.get_mut(&typed)?;
            let region_id = match super::parse_canonical_region_id(&region_key.region_id) {
                Ok(region_id) => region_id,
                Err(reason) => {
                    return Ok(Err(format!(
                        "finalization-output-builder: region '{}'/'{}' has invalid region-id: {reason}",
                        region_key.object_id, region_key.region_id
                    )));
                }
            };
            let ir_region_key = slicer_ir::RegionKey {
                global_layer_index: region_key.layer_index,
                object_id: region_key.object_id,
                region_id,
                variant_chain: finalization_chain_wit_to_ir(&region_key.variant_chain),
            };
            data.pushes.push(FinalizationBuilderPush::InsertEntityAt {
                layer_index,
                position,
                path: finalization_path_wit_to_ir(&path),
                tool_index,
                region_key: ir_region_key,
            });
            Ok(Ok(()))
        }

        fn set_entity_order(
            &mut self,
            self_: Resource<fm::FinalizationOutputBuilder>,
            layer_index: u32,
            items: Vec<(u32, bool)>,
        ) -> wasmtime::Result<Result<(), String>> {
            let typed: Resource<FinalizationOutputBuilderData> = Resource::new_borrow(self_.rep());
            let data = self.table.get_mut(&typed)?;
            if !data.permuted_layers.insert(layer_index) {
                return Ok(Err(format!(
                    "set-entity-order called twice for layer {layer_index} within one run-finalization"
                )));
            }
            data.pushes
                .push(FinalizationBuilderPush::SetEntityOrder { layer_index, items });
            Ok(Ok(()))
        }

        fn get_ordered_entities(
            &mut self,
            self_: Resource<fm::FinalizationOutputBuilder>,
            layer_index: u32,
        ) -> wasmtime::Result<Vec<fm::PrintEntityView>> {
            // Returns the staged state of `layer_index`'s ordered_entities,
            // simulating every recorded push / insert / permutation against the
            // pre-apply snapshot captured by `push_finalization_output_builder`.
            // Packet-58 locked invariant: this read-back reflects both
            // pre-existing entities and in-flight builder actions. Priority
            // sorting is intentionally NOT simulated (that is `apply_to`'s job);
            // pushes are appended in record order.
            self.runtime_reads.push(String::from("LayerCollectionIR"));

            let mut staged: Vec<slicer_ir::PrintEntity> = self
                .finalization_layer_snapshot
                .iter()
                .find(|(index, _)| *index == layer_index)
                .map(|(_, entities)| entities.as_ref().clone())
                .unwrap_or_default();
            let mut next_id: u64 = staged.iter().map(|e| e.entity_id).max().unwrap_or(0) + 1;

            let typed: Resource<FinalizationOutputBuilderData> = Resource::new_borrow(self_.rep());
            let data = self.table.get(&typed)?;

            for op in &data.pushes {
                match op {
                    FinalizationBuilderPush::EntityToLayer {
                        layer_index: li,
                        path,
                        tool_index,
                        region_key,
                    }
                    | FinalizationBuilderPush::EntityToLayerWithPriority {
                        layer_index: li,
                        path,
                        tool_index,
                        region_key,
                        ..
                    } if *li == layer_index => {
                        staged.push(slicer_ir::PrintEntity {
                            entity_id: next_id,
                            path: path.clone(),
                            role: path.role.clone(),
                            tool_index: *tool_index,
                            region_key: region_key.clone(),
                            topo_order: 0,
                        });
                        next_id += 1;
                    }
                    FinalizationBuilderPush::InsertEntityAt {
                        layer_index: li,
                        position,
                        path,
                        tool_index,
                        region_key,
                    } if *li == layer_index => {
                        let pos = (*position as usize).min(staged.len());
                        staged.insert(
                            pos,
                            slicer_ir::PrintEntity {
                                entity_id: next_id,
                                path: path.clone(),
                                role: path.role.clone(),
                                tool_index: *tool_index,
                                region_key: region_key.clone(),
                                topo_order: 0,
                            },
                        );
                        next_id += 1;
                    }
                    FinalizationBuilderPush::SetEntityOrder {
                        layer_index: li,
                        items,
                    } if *li == layer_index => {
                        if items.len() != staged.len() {
                            continue;
                        }
                        let mut seen = vec![false; staged.len()];
                        let mut valid = true;
                        for &(idx, _) in items {
                            let i = idx as usize;
                            if i >= staged.len() || seen[i] {
                                valid = false;
                                break;
                            }
                            seen[i] = true;
                        }
                        if !valid {
                            continue;
                        }
                        let original = staged.clone();
                        staged = items
                            .iter()
                            .map(|&(old_idx, _)| original[old_idx as usize].clone())
                            .collect();
                    }
                    _ => {}
                }
            }

            let result: Vec<fm::PrintEntityView> = staged
                .iter()
                .map(|e| {
                    let path_wit = ir_to_wit_extrusion_path(&e.path);
                    let role_wit = ir_to_wit_extrusion_role(&e.role);
                    fm::PrintEntityView {
                        entity_id: e.entity_id,
                        path: path_wit,
                        role: role_wit,
                        tool_index: e.tool_index,
                        region_key: finalization_region_key_ir_to_wit(&e.region_key),
                        topo_order: e.topo_order,
                    }
                })
                .collect();
            Ok(result)
        }

        fn config_for_region(
            &mut self,
            self_: Resource<fm::FinalizationOutputBuilder>,
            key: fm::RegionKey,
        ) -> wasmtime::Result<Option<Resource<ConfigViewData>>> {
            // Resource handle must still exist; missing handle is a trap.
            {
                let typed: Resource<FinalizationOutputBuilderData> =
                    Resource::new_borrow(self_.rep());
                let _ = self.table.get(&typed)?;
            }
            let Some(region_map) = self.region_map.as_ref() else {
                return Ok(None);
            };
            let Ok(region_id) = slicer_ir::parse_canonical_region_id(&key.region_id) else {
                return Ok(None);
            };
            let ir_key = slicer_ir::RegionKey {
                global_layer_index: key.layer_index,
                object_id: key.object_id,
                region_id,
                variant_chain: finalization_chain_wit_to_ir(&key.variant_chain),
            };
            if !region_map.entries.contains_key(&ir_key) {
                return Ok(None);
            }
            self.runtime_reads.push(String::from("RegionMapIR"));
            let projected = slicer_scheduler::execution_plan::project_declared_config_view(
                region_map.config_for(&ir_key),
                self.declared_config_keys.iter().map(String::as_str),
            );
            let handle = self.table.push(config_view_to_data(&projected))?;
            Ok(Some(handle))
        }

        fn drop(&mut self, rep: Resource<fm::FinalizationOutputBuilder>) -> wasmtime::Result<()> {
            // Move captured pushes onto the HostExecutionContext before
            // the resource's storage is reclaimed, so the dispatch path
            // can drain them even after the guest drops its handle. The
            // annotation relay (ticket 47) rides the same stream so guest
            // emission order is preserved across both channels.
            let typed: Resource<FinalizationOutputBuilderData> = Resource::new_own(rep.rep());
            let mut data = self.table.delete(typed)?;
            for (layer_index, annotation) in data.annotations.drain(..) {
                self.finalization_pushes
                    .push(FinalizationBuilderPush::Annotation(layer_index, annotation));
            }
            for (layer_index, point_annotation) in data.point_annotations.drain(..) {
                self.finalization_pushes
                    .push(FinalizationBuilderPush::PointAnnotation(
                        layer_index,
                        point_annotation,
                    ));
            }
            self.finalization_pushes.append(&mut data.pushes);
            Ok(())
        }
    }

    impl fm::Host for HostExecutionContext {}

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn finalization_output_builder_rejects_noncanonical_region_id_strings() {
            let mut ctx =
                HostExecutionContextBuilder::new("com.test.finalization".to_string(), 0.0, 0.2)
                    .build();
            let handle = ctx
                .push_finalization_output_builder()
                .expect("push finalization output builder");

            let result =
                <HostExecutionContext as fm::HostFinalizationOutputBuilder>::push_entity_to_layer(
                    &mut ctx,
                    handle,
                    0,
                    fgeo::ExtrusionPath3d {
                        points: Vec::new(),
                        role: fgeo::ExtrusionRole::OuterWall,
                        speed_factor: 1.0,
                        tool_index: None,
                        order_lock: None,
                    },
                    0,
                    fm::RegionKey {
                        layer_index: 0,
                        object_id: "obj-1".to_string(),
                        region_id: "01".to_string(),
                        variant_chain: Vec::new(),
                    },
                )
                .expect("host call must succeed");

            let message = result.expect_err("non-canonical region-id must be rejected");
            assert!(
                message.contains("region-id") && message.contains("01"),
                "diagnostic must explain the rejected non-canonical region-id: {message}"
            );
        }
    }
}

// ── Postpass world host trait impls ───────────────────────────────────

#[cfg(feature = "wasmtime")]
mod postpass_impls {
    // Per packet 163, the per-stage postpass world
    // (`slicer:postpass-gcode-postprocess/gcode-postprocess-module`)
    // puts its `gcode-postprocess-types` interface under a deep
    // bindgen-generated sub-path. The host crate re-exports those
    // types under `host::postpass_types::*` (above). `ppm` aliases
    // that re-export namespace so the host trait impls below keep
    // using the `ppm::Type` form they had under the old monolithic
    // `world-postpass.wit`.
    use super::postpass_types as ppm;
    use super::*;

    // Geometry, host-services, and module-errors types are all remapped onto
    // the layer world's types via `with:` in the bindgen! block (packet 114).
    // IR↔WIT converters are reused via `use super::*`.

    // `ppct` config-types `Host`/`HostConfigView` impls are the layer
    // world's (Phase 3 remap); reused via `use super::*`, not regenerated.

    impl ppm::HostGcodeOutputBuilder for HostExecutionContext {
        fn push_move(
            &mut self,
            _: Resource<ppm::GcodeOutputBuilder>,
            cmd: ppm::GcodeMoveCmd,
        ) -> wasmtime::Result<Result<(), String>> {
            self.gcode_output
                .commands
                .push(GcodeCommandCollected::Move(GcodeMoveCmd {
                    x: cmd.x,
                    y: cmd.y,
                    z: cmd.z,
                    e: cmd.e,
                    f: cmd.f,
                    role: cmd.role,
                }));
            Ok(Ok(()))
        }
        fn push_retract(
            &mut self,
            _: Resource<ppm::GcodeOutputBuilder>,
            length: f32,
            speed: f32,
            mode: ppm::RetractMode,
        ) -> wasmtime::Result<Result<(), String>> {
            self.gcode_output
                .commands
                .push(GcodeCommandCollected::Retract {
                    length,
                    speed,
                    mode: crate::marshal::leaf::convert_postpass_retract_mode(&mode),
                });
            Ok(Ok(()))
        }
        fn push_unretract(
            &mut self,
            _: Resource<ppm::GcodeOutputBuilder>,
            length: f32,
            speed: f32,
            mode: ppm::RetractMode,
        ) -> wasmtime::Result<Result<(), String>> {
            self.gcode_output
                .commands
                .push(GcodeCommandCollected::Unretract {
                    length,
                    speed,
                    mode: crate::marshal::leaf::convert_postpass_retract_mode(&mode),
                });
            Ok(Ok(()))
        }
        fn push_fan_speed(
            &mut self,
            _: Resource<ppm::GcodeOutputBuilder>,
            value: u8,
        ) -> wasmtime::Result<Result<(), String>> {
            self.gcode_output
                .commands
                .push(GcodeCommandCollected::FanSpeed(value));
            Ok(Ok(()))
        }
        fn push_temperature(
            &mut self,
            _: Resource<ppm::GcodeOutputBuilder>,
            tool: u32,
            celsius: f32,
            wait: bool,
        ) -> wasmtime::Result<Result<(), String>> {
            self.gcode_output
                .commands
                .push(GcodeCommandCollected::Temperature {
                    tool,
                    celsius,
                    wait,
                });
            Ok(Ok(()))
        }
        fn push_tool_change(
            &mut self,
            _: Resource<ppm::GcodeOutputBuilder>,
            after_entity_index: u32,
            from_tool: u32,
            to_tool: u32,
        ) -> wasmtime::Result<Result<(), String>> {
            self.gcode_output
                .commands
                .push(GcodeCommandCollected::ToolChange {
                    after_entity_index,
                    from_tool,
                    to_tool,
                });
            Ok(Ok(()))
        }
        fn push_comment(
            &mut self,
            _: Resource<ppm::GcodeOutputBuilder>,
            text: String,
        ) -> wasmtime::Result<Result<(), String>> {
            self.gcode_output
                .commands
                .push(GcodeCommandCollected::Comment(text));
            Ok(Ok(()))
        }
        fn push_raw(
            &mut self,
            _: Resource<ppm::GcodeOutputBuilder>,
            text: String,
        ) -> wasmtime::Result<Result<(), String>> {
            self.gcode_output
                .commands
                .push(GcodeCommandCollected::Raw(text));
            Ok(Ok(()))
        }
        fn push_z_hop(
            &mut self,
            _: Resource<ppm::GcodeOutputBuilder>,
            after_entity_index: u32,
            hop_height: f32,
        ) -> wasmtime::Result<Result<(), String>> {
            self.gcode_output
                .commands
                .push(GcodeCommandCollected::ZHop {
                    after_entity_index,
                    hop_height,
                });
            Ok(Ok(()))
        }
        fn drop(&mut self, rep: Resource<ppm::GcodeOutputBuilder>) -> wasmtime::Result<()> {
            let typed: Resource<PostpassGcodeOutputBuilderData> = Resource::new_own(rep.rep());
            self.table.delete(typed)?;
            Ok(())
        }
    }

    impl ppm::Host for HostExecutionContext {}

    // convert_postpass_retract_mode moved to marshal/leaf.rs (packet 113, AC-1b).
    // convert_postpass_role removed (packet 115); call site now uses convert_extrusion_role.
}

// ── WIT→IR type conversion and validation — moved to marshal/leaf.rs ──
//
// validate_finite, convert_point, convert_extrusion_role, convert_layer_retract_mode,
// convert_extrusion_path, convert_wall_loop_type, convert_paint_value,
// convert_wall_feature_flag, convert_wall_loop (packet 113, ADR-0021).
// Re-exported above via pub / pub(crate) use crate::marshal::leaf::*.

// convert_infill_output moved to crate::marshal::out (packet 113, ADR-0021).
// Re-exported above via `pub use crate::marshal::out::convert_infill_output`.

// convert_support_output moved to crate::marshal::out (packet 113, ADR-0021).
// Re-exported above via `pub use crate::marshal::out::convert_support_output`.

// convert_perimeter_output moved to crate::marshal::out (packet 113, ADR-0021).
// Re-exported above via `pub use crate::marshal::out::convert_perimeter_output`.

// merge_slice_postprocess_into moved to crate::marshal::out (packet 113, ADR-0021).
// Re-exported above via `pub use crate::marshal::out::merge_slice_postprocess_into`.

#[cfg(test)]
#[cfg(feature = "wasmtime")]
mod tests {
    use super::*;

    /// Slice-region fallback: with only `current_slice_region` set (the
    /// `Layer::Perimeters` shape), the helper must surface that origin so
    /// origin-tagged pushes reach `convert_perimeter_output` with a non-empty
    /// `object_id`.
    #[test]
    fn effective_perimeter_origin_falls_back_to_slice_when_only_slice_set() {
        let mut ctx =
            HostExecutionContextBuilder::new("com.test.effective-perimeter-origin", 0.0, 0.2)
                .build();
        ctx.set_current_slice_region(Some(OriginId {
            object_id: "uuid".to_string(),
            region_id: 7,
            variant_chain: Vec::new(),
        }));

        assert_eq!(
            ctx.effective_perimeter_origin(),
            Some(OriginId {
                object_id: "uuid".to_string(),
                region_id: 7,
                variant_chain: Vec::new(),
            })
        );
    }

    /// At `Layer::PerimetersPostProcess` both origins are set; the perimeter
    /// origin is canonical and must win over the slice-region fallback.
    #[test]
    fn effective_perimeter_origin_prefers_perimeter_when_both_set() {
        let mut ctx =
            HostExecutionContextBuilder::new("com.test.effective-perimeter-origin", 0.0, 0.2)
                .build();
        ctx.set_current_slice_region(Some(OriginId {
            object_id: "slice-uuid".to_string(),
            region_id: 1,
            variant_chain: Vec::new(),
        }));
        ctx.set_current_perimeter_region(Some(OriginId {
            object_id: "perimeter-uuid".to_string(),
            region_id: 2,
            variant_chain: Vec::new(),
        }));

        assert_eq!(
            ctx.effective_perimeter_origin(),
            Some(OriginId {
                object_id: "perimeter-uuid".to_string(),
                region_id: 2,
                variant_chain: Vec::new(),
            })
        );
    }

    /// Outside any touch site neither origin is set; the helper must report
    /// `None` so the untagged path in `convert_perimeter_output` stays reachable.
    #[test]
    fn effective_perimeter_origin_is_none_when_neither_set() {
        let ctx = HostExecutionContextBuilder::new("com.test.effective-perimeter-origin", 0.0, 0.2)
            .build();

        assert_eq!(ctx.effective_perimeter_origin(), None);
    }

    /// Regression lock (packet 150): `ConfigValue::Percent` must survive the
    /// host→guest config-delivery boundary as a genuine percent, not be
    /// silently downgraded to a `Str("25%")` / `StringVal("25%")`. That
    /// downgrade defeated module-side `get_abs_value`, which needs to
    /// distinguish "this is a percent of some base" from "this is a plain
    /// string". Locks both hops: `slicer_ir::ConfigValue` →
    /// `ConfigValueStorage` (`config_value_to_storage`), and
    /// `ConfigValueStorage` → the WIT `config-value` the guest actually reads
    /// (`HostConfigView::get`, what `config-view.get` dispatches to).
    #[test]
    fn percent_config_value_round_trips_through_storage_and_wit_get() {
        use ct::HostConfigView as _;

        // Hop 1: slicer_ir::ConfigValue -> ConfigValueStorage.
        let storage = config_value_to_storage(&slicer_ir::ConfigValue::Percent(25.0));
        match storage {
            ConfigValueStorage::Percent(p) => {
                assert!((p - 25.0).abs() < f64::EPSILON, "expected 25.0, got {p}");
            }
            other => panic!(
                "expected ConfigValueStorage::Percent(25.0), got {other:?} \
                 (percent downgraded to Str? regression reintroduced)"
            ),
        }

        let fop_storage = config_value_to_storage(&slicer_ir::ConfigValue::FloatOrPercent {
            value: 42.0,
            is_percent: true,
        });
        match fop_storage {
            ConfigValueStorage::FloatOrPercent { value, is_percent } => {
                assert!(
                    (value - 42.0).abs() < f64::EPSILON,
                    "expected 42.0, got {value}"
                );
                assert!(is_percent, "expected is_percent: true");
            }
            other => panic!(
                "expected ConfigValueStorage::FloatOrPercent{{ value: 42.0, is_percent: true }}, \
                 got {other:?} (percent downgraded to Str? regression reintroduced)"
            ),
        }

        // Hop 2: ConfigValueStorage -> WIT config-value, via the exact getter
        // the guest's `config-view.get` dispatches to.
        let mut ctx =
            HostExecutionContextBuilder::new("com.test.percent-roundtrip", 0.0, 0.2).build();
        let mut fields = HashMap::new();
        fields.insert(
            "sparse_infill_density".to_string(),
            ConfigValueStorage::Percent(25.0),
        );
        let resource = ctx
            .table
            .push(ConfigViewData::new(fields))
            .expect("push config-view resource");

        let value = ctx
            .get(resource, "sparse_infill_density".to_string())
            .expect("get call succeeds")
            .expect("value present for known key");
        match value {
            ConfigValue::PercentVal(p) => {
                assert!((p - 25.0).abs() < f64::EPSILON, "expected 25.0, got {p}");
            }
            ConfigValue::StringVal(s) => panic!(
                "regression reintroduced: percent downgraded to StringVal({s:?}) \
                 instead of PercentVal(25.0)"
            ),
            _ => panic!("expected ConfigValue::PercentVal(25.0)"),
        }
    }

    #[test]
    fn layer_collection_view_data_from_ir_shared_restores_without_cloning() {
        let mut layer = slicer_ir::LayerCollectionIR {
            global_layer_index: 3,
            z: 0.6,
            // exhaustive: PrintEntity does not implement Default
            ordered_entities: vec![slicer_ir::PrintEntity {
                entity_id: 99,
                // exhaustive: ExtrusionPath3D does not implement Default
                path: slicer_ir::ExtrusionPath3D {
                    points: Vec::new(),
                    role: slicer_ir::ExtrusionRole::OuterWall,
                    speed_factor: 1.0,
                    tool_index: None,
                    order_lock: None,
                },
                role: slicer_ir::ExtrusionRole::OuterWall,
                tool_index: 0,
                region_key: slicer_ir::RegionKey {
                    global_layer_index: 3,
                    object_id: "obj".to_string(),
                    region_id: 1,
                    variant_chain: Vec::new(),
                },
                topo_order: 0,
            }],
            ..Default::default()
        };
        let original_ptr = layer.ordered_entities.as_ptr();
        let shared = Arc::new(std::mem::take(&mut layer.ordered_entities));
        {
            let mut ctx =
                HostExecutionContextBuilder::new("com.test.shared-view", 0.0, 0.2).build();
            let _res = ctx
                .push_finalization_layer_view_shared(&layer, Arc::clone(&shared))
                .expect("push shared view");
            assert_eq!(Arc::strong_count(&shared), 3);
        }
        let restored = Arc::try_unwrap(shared)
            .expect("dropping host context must release all Arc clones for zero-clone restore");
        assert_eq!(restored.as_ptr(), original_ptr);
        assert_eq!(restored.len(), 1);
        assert_eq!(restored[0].entity_id, 99);
    }

    /// Cross-crate pin: the native `slicer_sdk::host::simplify_polygon` arm
    /// and this host's `Host::simplify_polygon` impl must agree exactly at
    /// tolerance 0.0 (the exact collinear drop), including surviving vertex
    /// order. Each crate's own tests can stay green while the two paths drift
    /// apart; a native-path regression (collinear vertex retained, or a short
    /// input altered) fails here instead.
    #[test]
    fn sdk_native_simplify_polygon_matches_wasm_host_collinear_drop() {
        fn sdk_points(points: &[(i64, i64)]) -> Vec<(i64, i64)> {
            let polygon = slicer_sdk::host::simplify_polygon(
                &slicer_ir::Polygon {
                    points: points
                        .iter()
                        .map(|&(x, y)| slicer_ir::Point2 { x, y })
                        .collect(),
                },
                0.0,
            );
            polygon.points.iter().map(|p| (p.x, p.y)).collect()
        }

        fn host_points(points: &[(i64, i64)]) -> Vec<(i64, i64)> {
            let mut ctx = HostExecutionContextBuilder::new("test-mod", 0.0, 0.0).build();
            let polygon = hs::Host::simplify_polygon(
                &mut ctx,
                Polygon {
                    points: points.iter().map(|&(x, y)| Point2 { x, y }).collect(),
                },
                0.0,
            )
            .expect("host simplify_polygon must succeed");
            polygon.points.iter().map(|p| (p.x, p.y)).collect()
        }

        let cases: Vec<(&str, Vec<(i64, i64)>)> = vec![
            (
                "collinear midpoint dropped",
                vec![
                    (0, 0),
                    (50_000, 0),
                    (100_000, 0),
                    (100_000, 100_000),
                    (0, 100_000),
                ],
            ),
            (
                "two adjacent collinear points dropped",
                vec![
                    (0, 0),
                    (50_000, 0),
                    (100_000, 0),
                    (150_000, 0),
                    (150_000, 150_000),
                    (0, 150_000),
                ],
            ),
            (
                "collinear reversal spike middle dropped",
                vec![(0, 0), (100_000, 0), (50_000, 0), (50_000, 100_000)],
            ),
            (
                "length below three preserved",
                vec![(0, 0), (10_000, 10_000)],
            ),
            (
                "already minimal triangle preserved",
                vec![(0, 0), (100_000, 0), (0, 100_000)],
            ),
        ];

        for (label, points) in cases {
            assert_eq!(
                sdk_points(&points),
                host_points(&points),
                "case {label}: native SDK and wasm-host simplified polygons diverged"
            );
        }

        // Literal expected output for the primary case, so the pin is not only
        // an agreement of two implementations that could drift together.
        let primary = [
            (0, 0),
            (50_000, 0),
            (100_000, 0),
            (100_000, 100_000),
            (0, 100_000),
        ];
        assert_eq!(
            sdk_points(&primary),
            vec![(0, 0), (100_000, 0), (100_000, 100_000), (0, 100_000)]
        );
        assert_eq!(host_points(&primary), sdk_points(&primary));
    }

    /// Cross-crate pin at positive tolerances (packet 12, AC-10): the native
    /// `slicer_sdk::host::simplify_polygon` arm and this host's
    /// `Host::simplify_polygon` impl must agree vertex-for-vertex on a fixed
    /// ring table at four tolerances, and each ring carries one literal
    /// expected output so the pin is not merely two implementations agreeing.
    #[test]
    fn sdk_native_simplify_polygon_matches_wasm_host_rdp() {
        fn sdk_points(points: &[(i64, i64)], tolerance_mm: f32) -> Vec<(i64, i64)> {
            let polygon = slicer_sdk::host::simplify_polygon(
                &slicer_ir::Polygon {
                    points: points
                        .iter()
                        .map(|&(x, y)| slicer_ir::Point2 { x, y })
                        .collect(),
                },
                tolerance_mm,
            );
            polygon.points.iter().map(|p| (p.x, p.y)).collect()
        }

        fn host_points(points: &[(i64, i64)], tolerance_mm: f32) -> Vec<(i64, i64)> {
            let mut ctx = HostExecutionContextBuilder::new("test-mod", 0.0, 0.0).build();
            let polygon = hs::Host::simplify_polygon(
                &mut ctx,
                Polygon {
                    points: points.iter().map(|&(x, y)| Point2 { x, y }).collect(),
                },
                tolerance_mm,
            )
            .expect("host simplify_polygon must succeed");
            polygon.points.iter().map(|p| (p.x, p.y)).collect()
        }

        let rings: Vec<(&str, Vec<(i64, i64)>)> = vec![
            (
                "bump ring",
                vec![
                    (0, 0),
                    (50_000, 200),
                    (100_000, 0),
                    (100_000, 100_000),
                    (0, 100_000),
                ],
            ),
            (
                "densified square",
                vec![
                    (0, 0),
                    (25_000, 0),
                    (50_000, 0),
                    (75_000, 0),
                    (100_000, 0),
                    (100_000, 50_000),
                    (100_000, 100_000),
                    (50_000, 100_000),
                    (0, 100_000),
                    (0, 50_000),
                ],
            ),
            (
                "spiral",
                vec![
                    (0, 0),
                    (40_000, 0),
                    (40_000, 40_000),
                    (10_000, 40_000),
                    (10_000, 10_000),
                    (30_000, 10_000),
                    (30_000, 30_000),
                    (20_000, 30_000),
                    (20_000, 20_000),
                ],
            ),
            ("collapsing ring", vec![(0, 0), (10, 0), (10, 10), (0, 10)]),
        ];
        let tolerances = [0.00005f32, 0.001, 0.05, 1.0];

        for (label, ring) in &rings {
            for &tolerance_mm in &tolerances {
                assert_eq!(
                    sdk_points(ring, tolerance_mm),
                    host_points(ring, tolerance_mm),
                    "case {label} at tolerance_mm {tolerance_mm}: native SDK and wasm-host simplified polygons diverged"
                );
            }
        }

        // One literal expected output per ring, so the pin is not only an
        // agreement of two implementations that could drift together.
        assert_eq!(
            sdk_points(&rings[0].1, 0.05),
            vec![(0, 0), (100_000, 0), (100_000, 100_000), (0, 100_000)],
            "bump ring at 0.05 mm must retire the 200-unit bump"
        );
        assert_eq!(
            host_points(&rings[1].1, 0.05),
            vec![(0, 0), (100_000, 0), (100_000, 100_000), (0, 100_000)],
            "densified square at 0.05 mm must collapse to its four corners"
        );
        assert_eq!(
            sdk_points(&rings[2].1, 0.00005),
            rings[2].1,
            "spiral at 0.00005 mm (epsilon 0.5 units) must keep all nine vertices"
        );
        assert_eq!(
            host_points(&rings[3].1, 1.0),
            vec![(0, 0)],
            "collapsing ring at 1.0 mm must simplify to fewer than three vertices"
        );
    }

    #[test]
    fn canonical_lightning_width_host_service_reads_root_config_extensions() {
        let prefix = slicer_sdk::host::CANONICAL_LIGHTNING_WIDTH_PREFIX;
        let mut ctx = HostExecutionContextBuilder::new("canonical-width-host", 0.0, 0.2).build();
        let fields = HashMap::from([
            (format!("{prefix}a"), ConfigValueStorage::Float(0.675)),
            (format!("{prefix}b"), ConfigValueStorage::Float(0.9)),
            (
                format!("{prefix}wrong-type"),
                ConfigValueStorage::Str("0.5".to_owned()),
            ),
        ]);
        ctx.push_config_view(ConfigViewData::new(fields))
            .expect("root config view");

        assert_eq!(ctx.canonical_lightning_width("a"), Some(0.675));
        assert_eq!(ctx.canonical_lightning_width("b"), Some(0.9));
        assert_eq!(ctx.canonical_lightning_width("missing"), None);
        let wrong_type = ctx
            .canonical_lightning_width("wrong-type")
            .expect("wrong-typed transport entry records a fail-closed NaN");
        assert!(
            wrong_type.is_nan(),
            "non-float transport values must fail closed as NaN, got {wrong_type}"
        );
        assert_eq!(
            hs::Host::canonical_lightning_width(&mut ctx, "a".to_owned())
                .expect("WIT host call")
                .expect("width for object a"),
            0.675
        );

        // Flat children neither install nor override the invocation map.
        ctx.push_config_view(ConfigViewData::child(HashMap::from([(
            format!("{prefix}a"),
            ConfigValueStorage::Float(1.2),
        )])))
        .expect("child config view");
        assert_eq!(ctx.canonical_lightning_width("a"), Some(0.675));

        let other =
            HostExecutionContextBuilder::new("other-canonical-width-host", 0.0, 0.2).build();
        assert_eq!(
            other.canonical_lightning_width("a"),
            None,
            "one invocation's map must not leak into another"
        );
    }

    #[test]
    fn canonical_lightning_width_conflicting_root_views_fail_closed() {
        let prefix = slicer_sdk::host::CANONICAL_LIGHTNING_WIDTH_PREFIX;
        let mut ctx =
            HostExecutionContextBuilder::new("canonical-width-conflict", 0.0, 0.2).build();
        ctx.push_config_view(ConfigViewData::new(HashMap::from([
            (format!("{prefix}same"), ConfigValueStorage::Float(0.675)),
            (
                format!("{prefix}conflict"),
                ConfigValueStorage::Float(0.675),
            ),
            (
                format!("{prefix}wrong"),
                ConfigValueStorage::Str("0.5".to_owned()),
            ),
        ])))
        .expect("first root config view");
        ctx.push_config_view(ConfigViewData::new(HashMap::from([
            (format!("{prefix}same"), ConfigValueStorage::Float(0.675)),
            (format!("{prefix}conflict"), ConfigValueStorage::Float(0.9)),
            (format!("{prefix}wrong"), ConfigValueStorage::Float(1.0)),
            (format!("{prefix}new"), ConfigValueStorage::Float(0.5)),
        ])))
        .expect("second root config view");

        assert_eq!(
            ctx.canonical_lightning_width("same"),
            Some(0.675),
            "identical values across root views agree"
        );
        for object_id in ["conflict", "wrong"] {
            let width = ctx
                .canonical_lightning_width(object_id)
                .expect("conflicting entry recorded");
            assert!(
                width.is_nan(),
                "conflicting/wrong-typed entry for {object_id} must fail closed as NaN, got {width}"
            );
        }
        assert_eq!(ctx.canonical_lightning_width("new"), Some(0.5));

        // A flat child still cannot override or introduce root authority.
        ctx.push_config_view(ConfigViewData::child(HashMap::from([
            (format!("{prefix}same"), ConfigValueStorage::Float(1.4)),
            (
                format!("{prefix}new"),
                ConfigValueStorage::Str("x".to_owned()),
            ),
            (
                format!("{prefix}child-only"),
                ConfigValueStorage::Float(0.3),
            ),
        ])))
        .expect("flat child config view");
        assert_eq!(ctx.canonical_lightning_width("same"), Some(0.675));
        assert_eq!(ctx.canonical_lightning_width("new"), Some(0.5));
        assert_eq!(ctx.canonical_lightning_width("child-only"), None);
    }
}
