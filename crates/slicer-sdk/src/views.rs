//! View types for reading IR data.
//!
//! These are read-only views that the host constructs and passes to modules.
//! Per docs/03_wit_and_manifest.md (ir-types.wit), view resources cannot be
//! constructed by modules.

use std::collections::HashMap;
use std::sync::Arc;

use slicer_ir::slice_ir::QuartileBand;
use slicer_ir::{
    ConfigView, ExPolygon, ExtrusionRole, ObjectId, PaintSemantic, PaintValue, Point3WithWidth,
    RegionId, RegionKey, SeamCandidate, SeamPosition, SurfaceClassificationIR, SurfaceGroup,
    WallLoop,
};

/// Structural support-plan view for `Layer::SupportPostProcess` modules.
///
/// Mirrors the support-plan query surface of
/// [`crate::traits::PaintRegionLayerView`] without requiring paint data
/// (ADR-0025 / `slicer:layer-support-postprocess@2.0.0`). Exposes the exact
/// `(object_id, region_id, ordered variant_chain)` lookup and the print-wide
/// [`Self::raft_plan`] accessor.
#[derive(Debug, Clone, Default)]
pub struct SupportPlanView {
    layer_index: u32,
    support_plan: Option<Arc<slicer_ir::SupportPlanIR>>,
}

impl SupportPlanView {
    /// Create an empty support-plan view for `layer_index`.
    pub fn new(layer_index: u32) -> Self {
        Self {
            layer_index,
            support_plan: None,
        }
    }

    /// Attach a committed `SupportPlanIR` to this view (host-only).
    #[doc(hidden)]
    pub fn with_support_plan(mut self, support_plan: Arc<slicer_ir::SupportPlanIR>) -> Self {
        self.support_plan = Some(support_plan);
        self
    }

    /// Layer index this view resolves structural support entries for.
    pub fn layer_index(&self) -> u32 {
        self.layer_index
    }

    /// Returns the full committed support plan, if any.
    pub fn support_plan(&self) -> Option<&Arc<slicer_ir::SupportPlanIR>> {
        self.support_plan.as_ref()
    }

    /// Returns the print-wide raft plan carried on the committed
    /// `SupportPlanIR`, if any. Layer-independent.
    pub fn raft_plan(&self) -> Option<&slicer_ir::RaftPlan> {
        self.support_plan
            .as_ref()
            .and_then(|plan| plan.raft_plan.as_ref())
    }

    /// Returns structural support entries for the exact
    /// `(layer, object_id, region_id, ordered variant_chain)` source matching
    /// this view's `layer_index`.
    ///
    /// The match is exact over the full source identity; a pair-only lookup is
    /// never a fallback.
    pub fn support_plan_entries_for(
        &self,
        object_id: &str,
        region_id: u64,
        variant_chain: &[(String, PaintValue)],
    ) -> Vec<&slicer_ir::SupportPlanEntry> {
        let Some(plan) = self.support_plan.as_ref() else {
            return Vec::new();
        };
        let mut entries: Vec<_> = plan
            .entries
            .iter()
            .filter(|entry| {
                entry.anchor_layer_index == self.layer_index
                    && entry.object_id == object_id
                    && entry.region_id == region_id
                    && entry.variant_chain.as_slice() == variant_chain
            })
            .collect();
        entries.sort_by_key(|entry| (entry.anchor_z, entry.global_layer_index));
        entries
    }
}

/// Read-only view of a slice region.
///
/// Matches WIT `resource slice-region-view` from ir-types.wit.
/// Host constructs these; modules cannot construct them.
#[derive(Debug, Clone)]
pub struct SliceRegionView {
    object_id: ObjectId,
    region_id: RegionId,
    polygons: Vec<ExPolygon>,
    infill_areas: Vec<ExPolygon>,
    effective_layer_height: f32,
    z: f32,
    has_nonplanar: bool,
    segment_annotations: HashMap<PaintSemantic, Vec<Vec<Option<PaintValue>>>>,
    /// Ordered (paint-semantic-name, value) pairs identifying this region's paint
    /// variant. Carries the painted FuzzySkin signal (`("fuzzy_skin", Flag(true))`)
    /// so perimeter generators can enable per-vertex jitter without reading
    /// FuzzySkin from `segment_annotations` (D14).
    variant_chain: Vec<(String, PaintValue)>,
    /// SurfaceClassificationIR-derived eligibility flag. Surfaces the documented
    /// `needs_support` signal from docs/02_ir_schemas.md into the support stage
    /// so generators can apply the default eligibility rules from
    /// docs/01_system_architecture.md when no support paint override applies.
    needs_support: bool,
    /// Minimum depth (0 = exposed) within the top shell zone for this region.
    /// `None` outside any top shell. Populated by `PrePass::ShellClassification`.
    top_shell_index: Option<u8>,
    /// Minimum depth within the bottom shell zone. `None` outside any bottom shell.
    bottom_shell_index: Option<u8>,
    /// Polygon-precise area to solid-fill from top shell projection.
    top_solid_fill: Vec<ExPolygon>,
    /// Polygon-precise area to solid-fill from bottom shell projection.
    bottom_solid_fill: Vec<ExPolygon>,
    /// Full-width exposed top surface polygons (canonical `stTop` slice
    /// surfaces, wall footprint included) before wall-inset fill partitioning.
    /// Empty on layers covered by an upper layer.
    top_surface_polygons: Vec<ExPolygon>,
    /// Full-width exposed bottom surface polygons (canonical `stBottom` slice
    /// surfaces, wall footprint included, bottom bridges excluded) before
    /// wall-inset fill partitioning. Empty on layers covered by a lower layer.
    bottom_surface_polygons: Vec<ExPolygon>,
    /// Polygon-precise area to solid-fill from internal fill projection.
    internal_solid_fill: Vec<ExPolygon>,
    /// True when this region is classified as a bridge region by SurfaceClassificationIR.
    /// Indicates the region needs BridgeInfill fill and cannot rely on support below.
    is_bridge: bool,
    /// Per-layer expanded bridge polygons (empty if not a bridge region).
    bridge_areas: Vec<ExPolygon>,
    /// Per-layer internal (over-sparse-infill) bridge polygons.
    /// Empty when this region has no internal bridge areas.
    internal_bridge_areas: Vec<ExPolygon>,
    /// Bridge line direction (degrees) per `internal_bridge_areas` polygon,
    /// index-aligned. Empty = fall back to `bridge_orientation_deg`.
    internal_bridge_angles_deg: Vec<f32>,
    /// Best bridge direction across all valid bridge regions (degrees).
    bridge_orientation_deg: f32,
    /// Sparse-only infill polygon after host-side fill partition.
    /// Empty before `Layer::Perimeters` commits; populated by the host's
    /// `sync_perimeter_infill_areas_into_slice` hook so each fill claim
    /// holder emits over a disjoint canonical polygon. See
    /// `crates/slicer-runtime/src/region_partition.rs`.
    sparse_infill_area: Vec<ExPolygon>,
    /// Summed height (mm) of the combined sparse-infill group emitted on this
    /// layer (`PrintObject::combine_infill`); `None` when uncombined.
    sparse_infill_height_mm: Option<f32>,
    /// Thick combined sparse intersection emitted at `sparse_infill_height_mm`.
    combined_sparse_infill_areas: Vec<ExPolygon>,
    /// Cleared sparse zones excluded from sparse emission (`stInternalVoid`).
    sparse_infill_void_areas: Vec<ExPolygon>,
    /// Raft-substrate fill polygons (packet 240a). Non-empty only on layers
    /// inside the positive-offset raft band (global layer indices
    /// `0..support_raft_layers-1`); empty on every model layer.
    raft_fill: Vec<ExPolygon>,
    /// Claim IDs held by the module that produced this region.
    /// Modules may only emit fill paths for roles they hold; empty means
    /// the module holds no fill claims for this region (suppresses all fill
    /// emission via `should_emit`).
    held_claims: Vec<String>,
    /// Overhang area polygons for this region, clipped exactly to the region
    /// footprint. Populated by the host populator from
    /// `SurfaceClassificationIR.overhang_areas` at this region's layer
    /// (ticket 142; previously flattened from the quartile bands).
    overhang_areas: Vec<ExPolygon>,
    /// Producer-resolved band width (mm) that the overhang-quartile thresholds
    /// are multiples of. `0.0` when no width was resolved.
    overhang_band_width_mm: f32,
    /// Quartile-banded overhang polygons for this region's layer, pre-filtered
    /// to overlap the region (packet 107). Preserves the per-quartile grouping
    /// that `overhang_areas` flattens away, for callers that need
    /// severity-aware handling (quartile 1 = least severe, 4 = most severe).
    overhang_quartile_polygons: Vec<QuartileBand>,
    /// Previous-layer slice boundary polygons, when a previous layer exists.
    prev_layer_boundary: Vec<ExPolygon>,
    /// Surface group resolved from `SurfaceClassificationIR` for this region's
    /// `nonplanar_surface` ID. `None` when no surface group applies.
    surface_group: Option<SurfaceGroup>,
    /// Per-region config view (packet 131). Host-populated at dispatch time
    /// (Step 3); `None` when no per-region config was derived.
    config: Option<ConfigView>,
}

impl Default for SliceRegionView {
    fn default() -> Self {
        Self {
            object_id: ObjectId::default(),
            region_id: RegionId::default(),
            polygons: Vec::new(),
            infill_areas: Vec::new(),
            effective_layer_height: 0.0,
            z: 0.0,
            has_nonplanar: false,
            segment_annotations: HashMap::new(),
            variant_chain: Vec::new(),
            // `needs_support: true` matches the pre-TASK-200e `new()` default
            // (see docs/02_ir_schemas.md §IR 2). Test fixtures that predate
            // the SurfaceClassificationIR wiring observe the prior
            // "all candidates eligible" behavior.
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
            prev_layer_boundary: Vec::new(),
            surface_group: None,
            config: None,
        }
    }
}

impl SliceRegionView {
    /// Construct the host-authoritative view for a sliced region.
    pub fn from_ir(region: &slicer_ir::SlicedRegion, z: f32, held_claims: Vec<String>) -> Self {
        Self {
            object_id: region.object_id.clone(),
            region_id: region.region_id,
            polygons: region.polygons.clone(),
            infill_areas: region.infill_areas.clone(),
            effective_layer_height: region.effective_layer_height,
            z,
            has_nonplanar: region.nonplanar_surface.is_some(),
            segment_annotations: region.segment_annotations.clone(),
            variant_chain: region.variant_chain.clone(),
            needs_support: true,
            top_shell_index: region.top_shell_index,
            bottom_shell_index: region.bottom_shell_index,
            top_solid_fill: region.top_solid_fill.clone(),
            bottom_solid_fill: region.bottom_solid_fill.clone(),
            top_surface_polygons: region.top_surface_polygons.clone(),
            bottom_surface_polygons: region.bottom_surface_polygons.clone(),
            internal_solid_fill: region.internal_solid_fill.clone(),
            is_bridge: region.is_bridge,
            bridge_areas: region.bridge_areas.clone(),
            internal_bridge_areas: region.internal_bridge_areas.clone(),
            internal_bridge_angles_deg: region.internal_bridge_angles_deg.clone(),
            bridge_orientation_deg: region.bridge_orientation_deg,
            sparse_infill_area: region.sparse_infill_area.clone(),
            sparse_infill_height_mm: region.sparse_infill_height_mm,
            combined_sparse_infill_areas: region.combined_sparse_infill_areas.clone(),
            sparse_infill_void_areas: region.sparse_infill_void_areas.clone(),
            raft_fill: region.raft_fill.clone(),
            held_claims,
            ..Self::default()
        }
    }

    /// Override the object ID (host-only, for testing).
    #[doc(hidden)]
    pub fn set_object_id(&mut self, object_id: impl Into<ObjectId>) {
        self.object_id = object_id.into();
    }

    /// Override the region ID (host-only, for testing).
    #[doc(hidden)]
    pub fn set_region_id(&mut self, region_id: RegionId) {
        self.region_id = region_id;
    }

    /// Override the slice polygons (host-only, for testing).
    #[doc(hidden)]
    pub fn set_polygons(&mut self, polygons: Vec<ExPolygon>) {
        self.polygons = polygons;
    }

    /// Override the infill areas (host-only, for testing).
    #[doc(hidden)]
    pub fn set_infill_areas(&mut self, infill_areas: Vec<ExPolygon>) {
        self.infill_areas = infill_areas;
    }

    /// Override the effective layer height (host-only, for testing).
    #[doc(hidden)]
    pub fn set_effective_layer_height(&mut self, effective_layer_height: f32) {
        self.effective_layer_height = effective_layer_height;
    }

    /// Override the Z height (host-only, for testing).
    #[doc(hidden)]
    pub fn set_z(&mut self, z: f32) {
        self.z = z;
    }

    /// Override the non-planar flag (host-only, for testing).
    #[doc(hidden)]
    pub fn set_has_nonplanar(&mut self, has_nonplanar: bool) {
        self.has_nonplanar = has_nonplanar;
    }

    /// Override the boundary paint map (host-only, for testing).
    #[doc(hidden)]
    pub fn set_segment_annotations(
        &mut self,
        segment_annotations: HashMap<PaintSemantic, Vec<Vec<Option<PaintValue>>>>,
    ) {
        self.segment_annotations = segment_annotations;
    }

    /// Override the paint variant chain (host-only, for testing).
    #[doc(hidden)]
    pub fn set_variant_chain(&mut self, variant_chain: Vec<(String, PaintValue)>) {
        self.variant_chain = variant_chain;
    }

    /// Override the `needs_support` eligibility flag (host-only, for testing).
    ///
    /// Per docs/02_ir_schemas.md §IR 2, the host populates this from
    /// `SurfaceClassificationIR.needs_support` for the region's object.
    /// Default constructors leave the flag `true` so callsites that predate the
    /// SurfaceClassificationIR wiring observe the prior "all candidates eligible"
    /// behavior.
    #[doc(hidden)]
    pub fn set_needs_support(&mut self, needs_support: bool) {
        self.needs_support = needs_support;
    }

    /// Override the top shell index (host-only, for testing).
    ///
    /// `Some(0)` = exposed top surface; `Some(n)` = `n` layers below an
    /// exposed top within the shell zone; `None` = outside any top shell.
    /// Populated by `PrePass::ShellClassification`.
    #[doc(hidden)]
    pub fn set_top_shell_index(&mut self, top_shell_index: Option<u8>) {
        self.top_shell_index = top_shell_index;
    }

    /// Override the bottom shell index (host-only, for testing).
    ///
    /// `Some(0)` = exposed bottom surface; `Some(n)` = `n` layers above an
    /// exposed bottom within the shell zone; `None` = outside any bottom shell.
    #[doc(hidden)]
    pub fn set_bottom_shell_index(&mut self, bottom_shell_index: Option<u8>) {
        self.bottom_shell_index = bottom_shell_index;
    }

    /// Override the polygon-precise top solid fill area (host-only, for testing).
    #[doc(hidden)]
    pub fn set_top_solid_fill(&mut self, top_solid_fill: Vec<ExPolygon>) {
        self.top_solid_fill = top_solid_fill;
    }

    /// Override the polygon-precise bottom solid fill area (host-only, for testing).
    #[doc(hidden)]
    pub fn set_bottom_solid_fill(&mut self, bottom_solid_fill: Vec<ExPolygon>) {
        self.bottom_solid_fill = bottom_solid_fill;
    }

    /// Override the full-width exposed top surface polygons (host-only, for testing).
    #[doc(hidden)]
    pub fn set_top_surface_polygons(&mut self, top_surface_polygons: Vec<ExPolygon>) {
        self.top_surface_polygons = top_surface_polygons;
    }

    /// Override the full-width exposed bottom surface polygons (host-only, for testing).
    #[doc(hidden)]
    pub fn set_bottom_surface_polygons(&mut self, bottom_surface_polygons: Vec<ExPolygon>) {
        self.bottom_surface_polygons = bottom_surface_polygons;
    }

    /// Override the bridge classification flag (host-only, for testing).
    ///
    /// Per docs/02_ir_schemas.md §SurfaceClassificationIR, the host populates
    /// this from `ObjectSurfaceData.bridge_regions`. Default constructors leave
    /// the flag `false`.
    #[doc(hidden)]
    pub fn set_is_bridge(&mut self, is_bridge: bool) {
        self.is_bridge = is_bridge;
    }

    /// Override the bridge areas (host-only, for testing).
    #[doc(hidden)]
    pub fn set_bridge_areas(&mut self, bridge_areas: Vec<ExPolygon>) {
        self.bridge_areas = bridge_areas;
    }

    /// Override the internal bridge areas (host-only, for testing).
    #[doc(hidden)]
    pub fn set_internal_bridge_areas(&mut self, internal_bridge_areas: Vec<ExPolygon>) {
        self.internal_bridge_areas = internal_bridge_areas;
    }

    /// Override the per-polygon internal bridge angles (host-only, for testing).
    #[doc(hidden)]
    pub fn set_internal_bridge_angles_deg(&mut self, internal_bridge_angles_deg: Vec<f32>) {
        self.internal_bridge_angles_deg = internal_bridge_angles_deg;
    }

    /// Sets the internal solid fill polygons (the covered part of the shell
    /// shadow; `top_solid_fill − internal_solid_fill` is the exposed top).
    pub fn set_internal_solid_fill(&mut self, internal_solid_fill: Vec<ExPolygon>) {
        self.internal_solid_fill = internal_solid_fill;
    }

    /// Override the bridge orientation (host-only, for testing).
    #[doc(hidden)]
    pub fn set_bridge_orientation_deg(&mut self, bridge_orientation_deg: f32) {
        self.bridge_orientation_deg = bridge_orientation_deg;
    }

    /// Override the sparse-only infill polygon (host-only, for testing).
    ///
    /// Production code path: host writes this from
    /// `sync_perimeter_infill_areas_into_slice` at `Layer::Perimeters` commit.
    /// Tests can populate it directly to exercise infill modules in isolation.
    #[doc(hidden)]
    pub fn set_sparse_infill_area(&mut self, sparse_infill_area: Vec<ExPolygon>) {
        self.sparse_infill_area = sparse_infill_area;
    }

    /// Override the combined sparse-infill height (host-only, for testing).
    #[doc(hidden)]
    pub fn set_sparse_infill_height_mm(&mut self, height_mm: Option<f32>) {
        self.sparse_infill_height_mm = height_mm;
    }

    /// Override the combined sparse-infill thick areas (host-only, for testing).
    #[doc(hidden)]
    pub fn set_combined_sparse_infill_areas(&mut self, areas: Vec<ExPolygon>) {
        self.combined_sparse_infill_areas = areas;
    }

    /// Override the sparse void areas (host-only, for testing).
    #[doc(hidden)]
    pub fn set_sparse_infill_void_areas(&mut self, areas: Vec<ExPolygon>) {
        self.sparse_infill_void_areas = areas;
    }

    /// Override the raft-substrate fill polygons (host-only, for testing).
    #[doc(hidden)]
    pub fn set_raft_fill(&mut self, raft_fill: Vec<ExPolygon>) {
        self.raft_fill = raft_fill;
    }

    /// Override the resolved surface group (host-only, for testing).
    ///
    /// Production code path: the wasm-host marshal layer resolves
    /// `region.nonplanar_surface` against `SurfaceClassificationIR` (see
    /// `crates/slicer-wasm-host/src/marshal/in_.rs::sliced_region_to_data`).
    /// Tests that exercise non-planar-surface consumers directly (bypassing
    /// the WASM boundary) can populate it here (P108 T-074).
    #[doc(hidden)]
    pub fn set_surface_group(&mut self, surface_group: Option<SurfaceGroup>) {
        self.surface_group = surface_group;
    }

    /// Returns the SurfaceClassificationIR-derived support eligibility flag.
    ///
    /// Used by `Layer::Support` modules as the default-eligibility predicate when
    /// neither `SupportEnforcer` nor `SupportBlocker` paint applies; see
    /// docs/01_system_architecture.md and docs/02_ir_schemas.md.
    pub fn needs_support(&self) -> bool {
        self.needs_support
    }

    /// Derive support eligibility from the object's overhang footprints.
    ///
    /// The decision table is conservative: `classification is None`, a
    /// missing object entry, an empty `overhang_regions` list, or only empty
    /// `xy_footprint` lists all return `true` (absence of evidence is not a
    /// decline). The method returns `false` only when at least one non-empty
    /// footprint exists and every such footprint is disjoint from this
    /// region. Enforcer coverage is intentionally left to the support
    /// consumer.
    pub fn derive_needs_support(
        &self,
        surface_classification: Option<&SurfaceClassificationIR>,
    ) -> bool {
        let Some(object) = surface_classification
            .and_then(|classification| classification.per_object.get(&self.object_id))
        else {
            return true;
        };

        let non_empty_footprints = object
            .overhang_regions
            .iter()
            .filter(|overhang| !overhang.xy_footprint.is_empty());

        let mut found_non_empty_footprint = false;
        for overhang in non_empty_footprints {
            found_non_empty_footprint = true;
            if expolygons_intersect_area_positive(&self.polygons, &overhang.xy_footprint) {
                return true;
            }
        }

        !found_non_empty_footprint
    }

    /// Returns the minimum top-shell depth for this region.
    ///
    /// `Some(0)` indicates an exposed top surface; `Some(n)` indicates `n`
    /// layers below an exposed top within the configured top-shell zone;
    /// `None` indicates the region is outside any top shell. Used by the
    /// infill stage to determine whether to emit `TopSolidInfill`.
    pub fn top_shell_index(&self) -> Option<u8> {
        self.top_shell_index
    }

    /// Returns the minimum bottom-shell depth for this region.
    ///
    /// `Some(0)` indicates an exposed bottom surface; `Some(n)` indicates `n`
    /// layers above an exposed bottom within the configured bottom-shell zone;
    /// `None` indicates the region is outside any bottom shell.
    pub fn bottom_shell_index(&self) -> Option<u8> {
        self.bottom_shell_index
    }

    /// Returns the polygon-precise top solid fill area for this region.
    ///
    /// Empty when `top_shell_index()` is `None`. The shape is the
    /// shrinking-shadow projection from the exposed top down through the
    /// shell zone, computed in `PrePass::ShellClassification`.
    ///
    /// **Semantic shift after `Layer::Perimeters` commit.** The host's
    /// `sync_perimeter_infill_areas_into_slice`
    /// (`crates/slicer-runtime/src/region_partition.rs`) clips this polygon
    /// to `perimeter.infill_areas` and deduplicates it by precedence
    /// `bridge > bottom > top > internal > sparse`. So at Layer::Infill /
    /// Layer::InfillPostProcess stages this getter returns the
    /// **post-partition clipped** polygon (pairwise-disjoint with
    /// `bottom_solid_fill`, `internal_solid_fill`, `bridge_areas`, and
    /// `sparse_infill_area`). At earlier stages (PrePass,
    /// `PrePass::SliceTransform`, `PrePass::SlicePostProcess`,
    /// `Layer::Perimeters` before the commit
    /// hook) it returns the raw `PrePass::ShellClassification` projection.
    pub fn top_solid_fill(&self) -> &[ExPolygon] {
        &self.top_solid_fill
    }

    /// Returns the full-width exposed top surface polygons for this region
    /// (canonical `stTop` slice surfaces, wall footprint included).
    ///
    /// Unlike [`Self::top_solid_fill`], which is clipped to the perimeter wall
    /// inset by `sync_perimeter_infill_areas_into_slice` at `Layer::Perimeters`
    /// commit, these polygons keep the full slice footprint and exclude only
    /// the area covered by an upper layer. Empty on layers with no exposed top
    /// (and on pre-4.12.0 fixtures).
    pub fn top_surface_polygons(&self) -> &[ExPolygon] {
        &self.top_surface_polygons
    }

    /// Returns the full-width exposed bottom surface polygons for this region
    /// (canonical `stBottom` slice surfaces, wall footprint included, bottom
    /// bridges excluded).
    ///
    /// Unlike [`Self::bottom_solid_fill`], these polygons are not clipped to
    /// the perimeter wall inset. Empty on layers with no exposed bottom (and
    /// on pre-4.12.0 fixtures).
    pub fn bottom_surface_polygons(&self) -> &[ExPolygon] {
        &self.bottom_surface_polygons
    }

    /// Returns the polygon-precise internal solid fill area for this region.
    ///
    /// The dense-interior band mirror of `top_solid_fill`/`bottom_solid_fill`,
    /// populated by `PrePass::ShellClassification`.
    pub fn internal_solid_fill(&self) -> &[ExPolygon] {
        &self.internal_solid_fill
    }

    /// Returns the polygon-precise bottom solid fill area for this region.
    ///
    /// Empty when `bottom_shell_index()` is `None`.
    ///
    /// **Semantic shift after `Layer::Perimeters` commit** — see the matching
    /// note on [`Self::top_solid_fill`]. Post-partition this polygon is
    /// clipped to `perimeter.infill_areas` and deduped against
    /// `bridge_areas`.
    pub fn bottom_solid_fill(&self) -> &[ExPolygon] {
        &self.bottom_solid_fill
    }

    /// Returns true if this region was classified as a bridge region.
    ///
    /// Used by the infill stage to determine whether to emit `BridgeInfill`
    /// paths. Bridge regions cannot rely on support below and require
    /// a different fill strategy.
    pub fn is_bridge(&self) -> bool {
        self.is_bridge
    }

    /// Returns the object ID this region belongs to.
    pub fn object_id(&self) -> &ObjectId {
        &self.object_id
    }

    /// Returns the region ID.
    pub fn region_id(&self) -> &RegionId {
        &self.region_id
    }

    /// Returns the slice polygons for this region.
    pub fn polygons(&self) -> &[ExPolygon] {
        &self.polygons
    }

    /// Returns the infill areas for this region.
    pub fn infill_areas(&self) -> &[ExPolygon] {
        &self.infill_areas
    }

    /// Returns the effective layer height at this Z.
    pub fn effective_layer_height(&self) -> f32 {
        self.effective_layer_height
    }

    /// Returns the Z height of this region.
    pub fn z(&self) -> f32 {
        self.z
    }

    /// Returns true if this region has non-planar surfaces.
    pub fn has_nonplanar(&self) -> bool {
        self.has_nonplanar
    }

    /// Returns the boundary paint data for this region.
    ///
    /// Per-semantic, per-polygon, per-point paint values annotated by
    /// the paint-region-annotator (SlicePostProcess stage). Empty map
    /// if no paint data applies to this region.
    pub fn segment_annotations(&self) -> &HashMap<PaintSemantic, Vec<Vec<Option<PaintValue>>>> {
        &self.segment_annotations
    }

    /// Returns the region's paint variant chain as ordered
    /// `(paint_semantic_name, value)` pairs. Carries the painted FuzzySkin
    /// signal (`("fuzzy_skin", Flag(true))`); empty for the legacy
    /// single-variant flow.
    pub fn variant_chain(&self) -> &[(String, PaintValue)] {
        &self.variant_chain
    }

    /// Returns the per-layer expanded bridge polygons.
    ///
    /// Empty if this region is not classified as a bridge region.
    ///
    /// **Semantic shift after `Layer::Perimeters` commit** — see the note on
    /// [`Self::top_solid_fill`]. Post-partition this polygon is clipped to
    /// `perimeter.infill_areas`; it is the highest-precedence fill polygon so
    /// it is never deduped by another role.
    pub fn bridge_areas(&self) -> &[ExPolygon] {
        &self.bridge_areas
    }

    /// Returns the per-layer internal (over-sparse-infill) bridge polygons.
    ///
    /// Empty when this region has no internal bridge areas.
    pub fn internal_bridge_areas(&self) -> &[ExPolygon] {
        &self.internal_bridge_areas
    }

    /// Returns the bridge line directions (degrees), one per
    /// [`Self::internal_bridge_areas`] polygon. Empty when the host authored
    /// no per-polygon angles; see [`Self::internal_bridge_angle_deg`].
    pub fn internal_bridge_angles_deg(&self) -> &[f32] {
        &self.internal_bridge_angles_deg
    }

    /// Bridge line direction (degrees) for internal-bridge polygon `index`:
    /// its per-polygon angle when present, else [`Self::bridge_orientation_deg`].
    pub fn internal_bridge_angle_deg(&self, index: usize) -> f32 {
        self.internal_bridge_angles_deg
            .get(index)
            .copied()
            .unwrap_or(self.bridge_orientation_deg)
    }

    /// Returns the best bridge direction across all valid bridge regions (degrees).
    pub fn bridge_orientation_deg(&self) -> f32 {
        self.bridge_orientation_deg
    }

    /// Returns the sparse-only infill polygon for this region.
    ///
    /// After `Layer::Perimeters` commit (or `Layer::PerimetersPostProcess`
    /// commit on the three arms that newly stage a perimeter), this is the
    /// precedence-dedup remainder: `perimeter.infill_areas −
    /// union(bridge_areas, bottom_solid_fill, top_solid_fill)`. Fill modules
    /// holding `claim:sparse-fill` emit `SparseInfill` paths over this
    /// polygon and no others. Empty at all earlier stages (PrePass,
    /// `PrePass::SliceTransform`, `PrePass::SlicePostProcess`) and when the
    /// entire wall-inset is covered by solid/bridge fill.
    pub fn sparse_infill_area(&self) -> &[ExPolygon] {
        &self.sparse_infill_area
    }

    /// Summed height (mm) of the combined sparse-infill group emitted on this
    /// layer, or `None` when uncombined.
    pub fn sparse_infill_height_mm(&self) -> Option<f32> {
        self.sparse_infill_height_mm
    }

    /// Thick combined sparse-intersection polygons emitted at
    /// [`Self::sparse_infill_height_mm`]; empty when uncombined.
    pub fn combined_sparse_infill_areas(&self) -> &[ExPolygon] {
        &self.combined_sparse_infill_areas
    }

    /// Cleared sparse zones excluded from sparse emission (`stInternalVoid`).
    pub fn sparse_infill_void_areas(&self) -> &[ExPolygon] {
        &self.sparse_infill_void_areas
    }

    /// Returns the raft-substrate fill polygons for this region. Non-empty
    /// only inside the positive-offset raft band (packet 240a).
    pub fn raft_fill(&self) -> &[ExPolygon] {
        &self.raft_fill
    }

    /// Override the held-claims set (host-only, for testing).
    ///
    /// Modules only emit fill paths for roles they hold. Empty means the
    /// module holds no fill-role claims and suppresses every fill role.
    #[doc(hidden)]
    pub fn set_held_claims(&mut self, held_claims: Vec<String>) {
        self.held_claims = held_claims;
    }

    /// Returns the set of fill-role claim IDs held by the module that
    /// produced this region.
    ///
    /// Used by the infill stage to gate path emission: a module may only
    /// emit TopSolidInfill if it holds `claim:top-fill`, etc.
    /// Empty means the module holds no fill claims for this region —
    /// `should_emit` returns false for all five fill roles.
    pub fn held_claims(&self) -> &[String] {
        &self.held_claims
    }

    /// Returns the overhang area polygons for this region, clipped exactly to
    /// the region footprint.
    ///
    /// Populated by the host populator from `SurfaceClassificationIR.overhang_areas`
    /// for this region's layer (ticket 142). Empty when the PrePass has not yet
    /// run `PrePass::OverhangAnnotation`, or when this region has no overlapping
    /// overhang polygons at its layer. Safe to call at any stage; callers must
    /// handle the empty case.
    pub fn overhang_areas(&self) -> &[ExPolygon] {
        &self.overhang_areas
    }

    /// Returns the producer-resolved band width (mm) behind the overhang
    /// quartile thresholds. `0.0` when no width was resolved.
    pub fn overhang_band_width_mm(&self) -> f32 {
        self.overhang_band_width_mm
    }

    /// Override the producer-resolved overhang band width (host-only, for
    /// testing).
    #[doc(hidden)]
    pub fn set_overhang_band_width_mm(&mut self, overhang_band_width_mm: f32) {
        self.overhang_band_width_mm = overhang_band_width_mm;
    }

    /// Override the overhang quartile polygons (host-only, for testing).
    #[doc(hidden)]
    pub fn set_overhang_quartile_polygons(&mut self, bands: Vec<QuartileBand>) {
        self.overhang_quartile_polygons = bands;
    }

    /// Override the flattened overhang area polygons (host-only, for testing).
    ///
    /// Production code populates `overhang_areas` from
    /// `SurfaceClassificationIR.overhang_areas` at the WASM
    /// marshal boundary (`crates/slicer-wasm-host/src/marshal/in_.rs`). Tests
    /// that exercise overhang consumers directly (bypassing the WASM
    /// boundary) can populate it here (P108 T-077).
    #[doc(hidden)]
    pub fn set_overhang_areas(&mut self, overhang_areas: Vec<ExPolygon>) {
        self.overhang_areas = overhang_areas;
    }

    /// Override the previous-layer slice boundary polygons (packet 193, AC-6).
    #[doc(hidden)]
    pub fn set_prev_layer_boundary(&mut self, polygons: Vec<ExPolygon>) {
        self.prev_layer_boundary = polygons;
    }

    /// Returns the quartile-banded overhang polygons for this region's layer,
    /// pre-filtered to overlap the region (packet 107).
    ///
    /// Preserves the per-quartile grouping (1 = least severe, 4 = most
    /// severe) that [`Self::overhang_areas`] flattens away. Empty under the
    /// same conditions as `overhang_areas`.
    pub fn overhang_quartile_polygons(&self) -> &[QuartileBand] {
        &self.overhang_quartile_polygons
    }

    /// Returns the previous-layer slice boundary polygons for this region.
    /// Empty when there is no previous layer or its boundary is unavailable.
    pub fn prev_layer_boundary(&self) -> &[ExPolygon] {
        &self.prev_layer_boundary
    }

    /// Returns the surface group resolved from `SurfaceClassificationIR` for
    /// this region's `nonplanar_surface` ID.
    ///
    /// `None` when this region has no associated surface group (the region is
    /// planar or the PrePass has not yet emitted surface classification data).
    pub fn surface_group(&self) -> Option<&SurfaceGroup> {
        self.surface_group.as_ref()
    }

    /// Returns the per-region config view for this region, if the host
    /// derived one at dispatch time (packet 131, Step 3). `None` otherwise.
    pub fn config(&self) -> Option<&ConfigView> {
        self.config.as_ref()
    }

    /// Override the per-region config view (host-only, for testing).
    #[doc(hidden)]
    pub fn set_config(&mut self, config: ConfigView) {
        self.config = Some(config);
    }

    /// Returns true if this module is allowed to emit `role` for this region.
    ///
    /// Mapping:
    /// - `TopSolidInfill`       ↔ `claim:top-fill`
    /// - `BottomSolidInfill`    ↔ `claim:bottom-fill`
    /// - `InternalSolidInfill`  ↔ `claim:internal-solid-fill`
    /// - `BridgeInfill`         ↔ `claim:bridge-fill`
    /// - `SparseInfill`         ↔ `claim:sparse-fill`
    /// - `RaftInfill`           ↔ `claim:raft-fill`
    ///
    /// Roles outside the five fill claims (walls, support, ironing, …) are
    /// always allowed — `should_emit` returns true for them.
    ///
    /// Convention: an empty `held_claims` means the module holds no fill
    /// claims for this region — `should_emit` returns `false` for all five
    /// fill roles. Production dispatch populates the set authoritatively via
    /// `validation::resolve_held_claims`; test fixtures must set the correct
    /// held_claims to match the module's manifest claims.
    pub fn should_emit(&self, role: ExtrusionRole) -> bool {
        let claim = match role {
            ExtrusionRole::TopSolidInfill => "claim:top-fill",
            ExtrusionRole::RaftInfill => "claim:raft-fill",
            ExtrusionRole::BottomSolidInfill => "claim:bottom-fill",
            ExtrusionRole::InternalSolidInfill => "claim:internal-solid-fill",
            ExtrusionRole::BridgeInfill | ExtrusionRole::InternalBridgeInfill => {
                "claim:bridge-fill"
            }
            ExtrusionRole::SparseInfill => "claim:sparse-fill",
            _ => return true,
        };
        // When held_claims is empty (dispatch resolved this module holds
        // nothing for this region), suppress all fill emission. Test fixtures
        // must set the correct held_claims to match the module's manifest
        // claims — see `infill_partitioned_input_tdd.rs` for examples.
        if self.held_claims.is_empty() {
            return false;
        }
        self.held_claims.iter().any(|c| c == claim)
    }
}

/// Read-only view of a perimeter region.
///
/// Matches WIT `resource perimeter-region-view` from ir-types.wit.
/// Host constructs these; modules cannot construct them.
#[derive(Debug, Clone, Default)]
pub struct PerimeterRegionView {
    object_id: ObjectId,
    region_id: RegionId,
    wall_loops: Vec<WallLoop>,
    infill_areas: Vec<ExPolygon>,
    seam_candidates: Vec<SeamCandidate>,
    /// Resolved seam position, if set by seam-placer during PerimetersPostProcess.
    resolved_seam: Option<SeamPosition>,
    /// Sparse-only infill polygon after host-side fill partition, mirrored
    /// from the corresponding `SliceRegionView` (ADR-0028 Change 2).
    sparse_infill_area: Vec<ExPolygon>,
    /// Polygon-precise area to solid-fill from top shell projection (ADR-0028).
    top_solid_fill: Vec<ExPolygon>,
    /// Polygon-precise area to solid-fill from bottom shell projection (ADR-0028).
    bottom_solid_fill: Vec<ExPolygon>,
    /// Partitioned internal-solid fill (converted sparse islands).
    internal_solid_fill: Vec<ExPolygon>,
    /// Per-layer expanded bridge polygons (empty if not a bridge region) (ADR-0028).
    bridge_areas: Vec<ExPolygon>,
    /// Raft-substrate fill polygons mirrored from the corresponding
    /// `SliceRegionView` (packet 240a).
    raft_fill: Vec<ExPolygon>,
    /// Layer Z in millimetres for this region (the matching `SliceIR.z`). The
    /// host threads the current layer's value in at dispatch; every other
    /// stage leaves it at `0.0` (packet 63).
    z: f32,
    /// Canonical `flow.height()` for this region, mirrored from
    /// `SliceRegionView.effective_layer_height` (packet 63).
    effective_layer_height: f32,
    /// Top shell depth for this region, mirrored from
    /// `SliceRegionView.top_shell_index` (packet 63).
    top_shell_index: Option<u8>,
    /// Bottom shell depth for this region, mirrored from
    /// `SliceRegionView.bottom_shell_index` (packet 63).
    bottom_shell_index: Option<u8>,
    /// Host-computed tool index: variant-chain material tool →
    /// `RegionMapIR.extensions["extruder"]` → `DEFAULT_TOOL(0)`
    /// (ADR-0028 §Amendment 2026-07-01).
    tool_index: u32,
    /// `None` = this region owns its walls; `Some(base)` = this region shares
    /// the base region's walls (ADR-0028 §Amendment 2026-07-01).
    wall_source_region_id: Option<RegionId>,
    /// Ordered `(paint-semantic-name, value)` pairs identifying this region's
    /// paint variant, mirrored from the corresponding `SliceRegionView`
    /// (full region identity for `begin_region` / `set-current-origin`).
    variant_chain: Vec<(String, PaintValue)>,
    /// Per-region config view (packet 131). Host-populated at dispatch time
    /// (Step 3); `None` when no per-region config was derived.
    config: Option<ConfigView>,
}

impl PerimeterRegionView {
    /// Construct the host-authoritative view for a perimeter region.
    pub fn from_ir(region: &slicer_ir::PerimeterRegion) -> Self {
        Self {
            object_id: region.object_id.clone(),
            region_id: region.region_id,
            wall_loops: region.walls.clone(),
            infill_areas: region.infill_areas.clone(),
            seam_candidates: region.seam_candidates.clone(),
            resolved_seam: region.resolved_seam.clone(),
            variant_chain: region.variant_chain.clone(),
            ..Self::default()
        }
    }

    /// Override the object ID (host-only, for testing).
    #[doc(hidden)]
    pub fn set_object_id(&mut self, object_id: impl Into<ObjectId>) {
        self.object_id = object_id.into();
    }

    /// Override the region ID (host-only, for testing).
    #[doc(hidden)]
    pub fn set_region_id(&mut self, region_id: RegionId) {
        self.region_id = region_id;
    }

    /// Override the wall loops (host-only, for testing).
    #[doc(hidden)]
    pub fn set_wall_loops(&mut self, wall_loops: Vec<WallLoop>) {
        self.wall_loops = wall_loops;
    }

    /// Override the infill areas (host-only, for testing).
    #[doc(hidden)]
    pub fn set_infill_areas(&mut self, infill_areas: Vec<ExPolygon>) {
        self.infill_areas = infill_areas;
    }

    /// Override the seam candidates (host-only, for testing).
    #[doc(hidden)]
    pub fn set_seam_candidates(&mut self, seam_candidates: Vec<SeamCandidate>) {
        self.seam_candidates = seam_candidates;
    }

    /// Override the resolved seam (host-only, for testing).
    #[doc(hidden)]
    pub fn set_resolved_seam(&mut self, resolved_seam: Option<SeamPosition>) {
        self.resolved_seam = resolved_seam;
    }

    /// Override the sparse infill area (host-only, for testing).
    #[doc(hidden)]
    pub fn set_sparse_infill_area(&mut self, sparse_infill_area: Vec<ExPolygon>) {
        self.sparse_infill_area = sparse_infill_area;
    }

    /// Override the raft-substrate fill polygons (host-only, for testing).
    #[doc(hidden)]
    pub fn set_raft_fill(&mut self, raft_fill: Vec<ExPolygon>) {
        self.raft_fill = raft_fill;
    }

    /// Override the top solid fill (host-only, for testing).
    #[doc(hidden)]
    pub fn set_top_solid_fill(&mut self, top_solid_fill: Vec<ExPolygon>) {
        self.top_solid_fill = top_solid_fill;
    }

    /// Override the bottom solid fill (host-only, for testing).
    #[doc(hidden)]
    pub fn set_bottom_solid_fill(&mut self, bottom_solid_fill: Vec<ExPolygon>) {
        self.bottom_solid_fill = bottom_solid_fill;
    }

    /// Override the bridge areas (host-only, for testing).
    #[doc(hidden)]
    pub fn set_bridge_areas(&mut self, bridge_areas: Vec<ExPolygon>) {
        self.bridge_areas = bridge_areas;
    }

    /// Override the internal-solid fill (host-only, for testing).
    #[doc(hidden)]
    pub fn set_internal_solid_fill(&mut self, internal_solid_fill: Vec<ExPolygon>) {
        self.internal_solid_fill = internal_solid_fill;
    }

    /// Override the layer Z (host-only, for testing).
    #[doc(hidden)]
    pub fn set_z(&mut self, z: f32) {
        self.z = z;
    }

    /// Override the effective layer height (host-only, for testing).
    #[doc(hidden)]
    pub fn set_effective_layer_height(&mut self, effective_layer_height: f32) {
        self.effective_layer_height = effective_layer_height;
    }

    /// Override the top shell index (host-only, for testing).
    #[doc(hidden)]
    pub fn set_top_shell_index(&mut self, top_shell_index: Option<u8>) {
        self.top_shell_index = top_shell_index;
    }

    /// Override the bottom shell index (host-only, for testing).
    #[doc(hidden)]
    pub fn set_bottom_shell_index(&mut self, bottom_shell_index: Option<u8>) {
        self.bottom_shell_index = bottom_shell_index;
    }

    /// Override the tool index (host-only, for testing).
    #[doc(hidden)]
    pub fn set_tool_index(&mut self, tool_index: u32) {
        self.tool_index = tool_index;
    }

    /// Override the wall-source region id (host-only, for testing).
    #[doc(hidden)]
    pub fn set_wall_source_region_id(&mut self, wall_source_region_id: Option<RegionId>) {
        self.wall_source_region_id = wall_source_region_id;
    }

    /// Returns the object ID this region belongs to.
    pub fn object_id(&self) -> &ObjectId {
        &self.object_id
    }

    /// Returns the region ID.
    pub fn region_id(&self) -> &RegionId {
        &self.region_id
    }

    /// Returns the wall loops for this region.
    pub fn wall_loops(&self) -> &[WallLoop] {
        &self.wall_loops
    }

    /// Returns the infill areas for this region.
    pub fn infill_areas(&self) -> &[ExPolygon] {
        &self.infill_areas
    }

    /// Returns the seam candidates for this region.
    pub fn seam_candidates(&self) -> &[SeamCandidate] {
        &self.seam_candidates
    }

    /// Returns the resolved seam position, if set by seam-placer.
    pub fn resolved_seam(&self) -> Option<&SeamPosition> {
        self.resolved_seam.as_ref()
    }

    /// Returns the sparse-only infill polygons after host-side fill
    /// partition, mirrored from the corresponding `SliceRegionView`.
    pub fn sparse_infill_area(&self) -> &[ExPolygon] {
        &self.sparse_infill_area
    }

    /// Returns the raft-substrate fill polygons mirrored from the
    /// corresponding `SliceRegionView` (packet 240a).
    pub fn raft_fill(&self) -> &[ExPolygon] {
        &self.raft_fill
    }

    /// Returns the polygon-precise top-shell solid-fill areas.
    pub fn top_solid_fill(&self) -> &[ExPolygon] {
        &self.top_solid_fill
    }

    /// Returns the polygon-precise bottom-shell solid-fill areas.
    pub fn bottom_solid_fill(&self) -> &[ExPolygon] {
        &self.bottom_solid_fill
    }

    /// Returns the partitioned internal-solid fill polygons (converted
    /// sparse islands).
    pub fn internal_solid_fill(&self) -> &[ExPolygon] {
        &self.internal_solid_fill
    }

    /// Returns the per-layer expanded bridge polygons (empty if not a
    /// bridge region).
    pub fn bridge_areas(&self) -> &[ExPolygon] {
        &self.bridge_areas
    }

    /// Returns this region's layer Z in millimetres (the matching
    /// `SliceIR.z`), or `0.0` on stages that do not populate it.
    pub fn z(&self) -> f32 {
        self.z
    }

    /// Returns this region's canonical `flow.height()`, or `0.0` on stages
    /// that do not populate it.
    pub fn effective_layer_height(&self) -> f32 {
        self.effective_layer_height
    }

    /// Returns this region's top shell depth (`None` outside any top shell).
    pub fn top_shell_index(&self) -> Option<u8> {
        self.top_shell_index
    }

    /// Returns this region's bottom shell depth (`None` outside any bottom
    /// shell).
    pub fn bottom_shell_index(&self) -> Option<u8> {
        self.bottom_shell_index
    }

    /// Returns the host-computed tool index for this region.
    pub fn tool_index(&self) -> u32 {
        self.tool_index
    }

    /// Returns the wall-source region id: `None` = this region owns its
    /// walls; `Some(base)` = this region shares the base region's walls.
    pub fn wall_source_region_id(&self) -> Option<&RegionId> {
        self.wall_source_region_id.as_ref()
    }

    /// Returns this region's ordered `(paint_semantic_name, value)` variant
    /// chain — the full region identity used when re-tagging output via
    /// `begin_region`. Empty for the legacy single-variant flow.
    pub fn variant_chain(&self) -> &[(String, PaintValue)] {
        &self.variant_chain
    }

    /// Override the variant chain (host-only, for testing).
    #[doc(hidden)]
    pub fn set_variant_chain(&mut self, variant_chain: Vec<(String, PaintValue)>) {
        self.variant_chain = variant_chain;
    }

    /// Returns the per-region config view for this region, if the host
    /// derived one at dispatch time (packet 131, Step 3). `None` otherwise.
    pub fn config(&self) -> Option<&ConfigView> {
        self.config.as_ref()
    }

    /// Override the per-region config view (host-only, for testing).
    #[doc(hidden)]
    pub fn set_config(&mut self, config: ConfigView) {
        self.config = Some(config);
    }
}

/// Read-only projection of a host-staged `LayerCollectionIR.ordered_entities`
/// entry, exposed to `Layer::PathOptimization` modules via
/// `LayerCollectionBuilder::get_ordered_entities`.
///
/// Mirrors WIT `record ordered-entity-view` from
/// `wit/deps/ir-types.wit`. Modules consume this snapshot to compute a
/// permutation proposal which they then submit through
/// `LayerCollectionBuilder::set_entity_order`.
#[derive(Debug, Clone, PartialEq)]
pub struct OrderedEntityView {
    /// Index of this entity in the host-staged ordering at snapshot time.
    pub original_index: u32,
    /// Resolved tool/extruder index (first-class selector since the
    /// region_id↔tool split; read this for the entity's tool, NOT
    /// `region_key.region_id`, which is now a pure region identity).
    pub tool_index: u32,
    /// Region key (layer / object / region triple) the entity belongs to.
    pub region_key: RegionKey,
    /// Extrusion role of the entity.
    pub role: ExtrusionRole,
    /// First point of the entity's path (with width / flow factor).
    pub start_point: Point3WithWidth,
    /// Last point of the entity's path (with width / flow factor).
    pub end_point: Point3WithWidth,
    /// Total number of points on the entity's path (including endpoints).
    pub point_count: u32,
    /// Optional stable ordering lock carried by the extrusion path.
    pub order_lock: Option<u64>,
}

fn poly_bbox(pts: &[slicer_ir::Point2]) -> Option<(i64, i64, i64, i64)> {
    let first = pts.first()?;
    let mut min_x = first.x;
    let mut max_x = first.x;
    let mut min_y = first.y;
    let mut max_y = first.y;
    for p in &pts[1..] {
        if p.x < min_x {
            min_x = p.x;
        }
        if p.x > max_x {
            max_x = p.x;
        }
        if p.y < min_y {
            min_y = p.y;
        }
        if p.y > max_y {
            max_y = p.y;
        }
    }
    Some((min_x, min_y, max_x, max_y))
}

fn bboxes_strictly_overlap(a: (i64, i64, i64, i64), b: (i64, i64, i64, i64)) -> bool {
    a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3
}

/// Classifies `pt` relative to closed polygon `ring`:
/// - `1` if `pt` lies strictly inside `ring`
/// - `0` if `pt` lies on an edge or vertex of `ring`
/// - `-1` if `pt` lies strictly outside `ring`
fn point_in_ring(pt: slicer_ir::Point2, ring: &[slicer_ir::Point2]) -> i8 {
    let n = ring.len();
    if n < 3 {
        return -1;
    }
    let mut j = n - 1;
    for i in 0..n {
        let pi = ring[i];
        let pj = ring[j];
        if pi.x == pt.x && pi.y == pt.y {
            return 0;
        }
        let min_x = pi.x.min(pj.x);
        let max_x = pi.x.max(pj.x);
        let min_y = pi.y.min(pj.y);
        let max_y = pi.y.max(pj.y);
        if pt.x >= min_x && pt.x <= max_x && pt.y >= min_y && pt.y <= max_y {
            let cross = (pj.x as i128 - pi.x as i128) * (pt.y as i128 - pi.y as i128)
                - (pj.y as i128 - pi.y as i128) * (pt.x as i128 - pi.x as i128);
            if cross == 0 {
                return 0;
            }
        }
        j = i;
    }
    if slicer_ir::polygon_predicate::point_in_ring_units_strict(ring, pt.x, pt.y) {
        1
    } else {
        -1
    }
}

fn point_strictly_inside_expoly(
    pt: slicer_ir::Point2,
    expoly: &ExPolygon,
    bbox: (i64, i64, i64, i64),
) -> bool {
    if pt.x <= bbox.0 || pt.x >= bbox.2 || pt.y <= bbox.1 || pt.y >= bbox.3 {
        return false;
    }
    if point_in_ring(pt, &expoly.contour.points) <= 0 {
        return false;
    }
    for hole in &expoly.holes {
        if point_in_ring(pt, &hole.points) >= 0 {
            return false;
        }
    }
    true
}

/// Exact boolean equivalent of `!slicer_core::polygon_ops::intersection_ex(a, b).is_empty()`.
///
/// Rejects disjoint and boundary-touching-only `ExPolygon` pairs via a strict
/// axis-aligned bounding-box prefilter (`a.min_x < b.max_x`, etc.), then checks
/// for a strict-interior contour vertex witness in exact `i128` arithmetic
/// (strictly inside the outer contour and strictly outside every hole; boundary
/// hits return `0` and are never accepted as a witness). If bbox-overlapping
/// pairs exist and no strict-interior vertex witness is found (e.g., two
/// polygons crossing edge-over-edge with all vertices outside each other),
/// delegates the overlapping subset to `slicer_core::polygon_ops::intersection_ex`.
fn expolygons_intersect_area_positive(a: &[ExPolygon], b: &[ExPolygon]) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }

    let a_bboxes: Vec<Option<(i64, i64, i64, i64)>> =
        a.iter().map(|ep| poly_bbox(&ep.contour.points)).collect();
    let Some(a_union) = a_bboxes
        .iter()
        .flatten()
        .copied()
        .reduce(|u, bb| (u.0.min(bb.0), u.1.min(bb.1), u.2.max(bb.2), u.3.max(bb.3)))
    else {
        return false;
    };

    let mut b_candidates: Vec<(usize, (i64, i64, i64, i64))> = Vec::new();
    for (bi, ep_b) in b.iter().enumerate() {
        if let Some(bb_b) = poly_bbox(&ep_b.contour.points) {
            if bboxes_strictly_overlap(a_union, bb_b) {
                b_candidates.push((bi, bb_b));
            }
        }
    }
    if b_candidates.is_empty() {
        return false;
    }

    let mut overlapping_pairs: Vec<(usize, (i64, i64, i64, i64), usize, (i64, i64, i64, i64))> =
        Vec::new();
    for (ai, bb_a_opt) in a_bboxes.iter().enumerate() {
        let Some(bb_a) = *bb_a_opt else {
            continue;
        };
        for &(bi, bb_b) in &b_candidates {
            if bboxes_strictly_overlap(bb_a, bb_b) {
                overlapping_pairs.push((ai, bb_a, bi, bb_b));
            }
        }
    }
    if overlapping_pairs.is_empty() {
        return false;
    }

    // Pass 1: sampled contour vertices of B strictly inside A.
    for &(ai, bb_a, bi, _bb_b) in &overlapping_pairs {
        let ep_a = &a[ai];
        let ep_b = &b[bi];
        let pts = &ep_b.contour.points;
        if !pts.is_empty() {
            let step = (pts.len() / 8).max(1);
            for idx in (0..pts.len()).step_by(step) {
                if point_strictly_inside_expoly(pts[idx], ep_a, bb_a) {
                    return true;
                }
            }
        }
    }

    // Pass 2: sampled contour vertices of A strictly inside B.
    for &(ai, _bb_a, bi, bb_b) in &overlapping_pairs {
        let ep_a = &a[ai];
        let ep_b = &b[bi];
        let pts = &ep_a.contour.points;
        if !pts.is_empty() {
            let step = (pts.len() / 8).max(1);
            for idx in (0..pts.len()).step_by(step) {
                if point_strictly_inside_expoly(pts[idx], ep_b, bb_b) {
                    return true;
                }
            }
        }
    }

    // Pass 3: full scan of contour vertices of B in A, then A in B.
    for &(ai, bb_a, bi, _bb_b) in &overlapping_pairs {
        let ep_a = &a[ai];
        let ep_b = &b[bi];
        for &pt in &ep_b.contour.points {
            if point_strictly_inside_expoly(pt, ep_a, bb_a) {
                return true;
            }
        }
    }
    for &(ai, _bb_a, bi, bb_b) in &overlapping_pairs {
        let ep_a = &a[ai];
        let ep_b = &b[bi];
        for &pt in &ep_a.contour.points {
            if point_strictly_inside_expoly(pt, ep_b, bb_b) {
                return true;
            }
        }
    }

    // Fallback: Clipper2 boolean intersection on the overlapping subset only.
    let mut a_sub: Vec<ExPolygon> = Vec::new();
    let mut b_sub: Vec<ExPolygon> = Vec::new();
    let mut a_seen = vec![false; a.len()];
    let mut b_seen = vec![false; b.len()];
    for &(ai, _bb_a, bi, _bb_b) in &overlapping_pairs {
        if !a_seen[ai] {
            a_seen[ai] = true;
            a_sub.push(a[ai].clone());
        }
        if !b_seen[bi] {
            b_seen[bi] = true;
            b_sub.push(b[bi].clone());
        }
    }
    !slicer_core::polygon_ops::intersection_ex(&a_sub, &b_sub).is_empty()
}
