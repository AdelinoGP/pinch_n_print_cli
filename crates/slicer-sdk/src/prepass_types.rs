//! Prepass stage types for SDK.
//!
//! These types correspond to the WIT definitions in docs/03_wit_and_manifest.md (world-prepass.wit).
//! They are used by PrepassModule implementations for mesh analysis and layer planning stages.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use slicer_ir::{ExPolygon, PaintSemantic, PaintValue, Point3WithWidth};

/// Type alias for object IDs (per ir-types.wit: `type object-id = string`).
pub type ObjectId = String;

/// Type alias for region IDs (per ir-types.wit: `type region-id = string`).
pub type RegionId = String;

/// Classification of mesh facets for surface analysis.
///
/// Per docs/03_wit_and_manifest.md (world-prepass.wit):
/// ```wit
/// enum facet-class { normal, near-horizontal, overhang, bridge, top-surface, bottom-surface }
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FacetClass {
    /// Normal surface with standard slope.
    #[default]
    Normal,
    /// Near-horizontal surface (close to build plate plane).
    NearHorizontal,
    /// Overhang surface requiring support consideration.
    Overhang,
    /// Bridge surface spanning between supports.
    Bridge,
    /// Top-facing surface (final layer for a region).
    TopSurface,
    /// Bottom-facing surface (first layer for a region).
    BottomSurface,
}

/// Annotation for a single mesh facet.
///
/// Per docs/03_wit_and_manifest.md (world-prepass.wit):
/// ```wit
/// record facet-annotation { facet-index: u32, slope-angle-deg: f32, classification: facet-class }
/// ```
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FacetAnnotation {
    /// Index of the facet in the mesh.
    pub facet_index: u32,
    /// Slope angle in degrees (0 = horizontal, 90 = vertical).
    pub slope_angle_deg: f32,
    /// Classification of the facet for processing decisions.
    pub classification: FacetClass,
}

/// Proposal for grouping related surface facets.
///
/// Per docs/03_wit_and_manifest.md (world-prepass.wit):
/// ```wit
/// record surface-group-proposal { facet-indices: list<u32>, z-min: f32, z-max: f32, shell-count: u32 }
/// ```
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SurfaceGroupProposal {
    /// Indices of facets belonging to this surface group.
    pub facet_indices: Vec<u32>,
    /// Minimum Z coordinate of the group.
    pub z_min: f32,
    /// Maximum Z coordinate of the group.
    pub z_max: f32,
    /// Number of shells (perimeters) for this group.
    pub shell_count: u32,
}

/// Proposal for a region's participation in a layer.
///
/// Per docs/03_wit_and_manifest.md (world-prepass.wit):
/// ```wit
/// record region-layer-proposal {
///     object-id: object-id, region-id: region-id,
///     effective-layer-height: f32,
///     is-catchup: bool, catchup-z-bottom: f32,
/// }
/// ```
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RegionLayerProposal {
    /// Object this region belongs to.
    pub object_id: ObjectId,
    /// Region identifier within the object.
    pub region_id: RegionId,
    /// Effective layer height for this region at this layer.
    pub effective_layer_height: f32,
    /// Whether this is a catch-up layer (adaptive layer height).
    pub is_catchup: bool,
    /// Bottom Z coordinate for catch-up layers.
    pub catchup_z_bottom: f32,
}

/// A read-only view of an object's mesh and paint data.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MeshObjectView {
    /// Unique identifier of the object.
    pub object_id: String,
    /// Mesh vertices as `[x, y, z]` coordinates.
    pub vertices: Vec<[f32; 3]>,
    /// Triangle indices (each triple indexes into `vertices`).
    pub triangles: Vec<[u32; 3]>,
    /// Paint layers associated with this object's mesh.
    pub paint_layers: Vec<PaintLayerView>,
}

/// A read-only view of a single paint layer on an object.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PaintLayerView {
    /// The paint semantic (e.g. "support_enforcer", "seam").
    pub semantic: String,
    /// Per-facet paint values, parallel to `MeshObjectView::triangles`.
    pub facet_values: Vec<Option<PaintValueView>>,
    /// Sub-facet paint strokes that need normalization.
    pub strokes: Vec<PaintStrokeView>,
}

/// A paint value that can represent a flag, scalar, or tool index.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PaintValueView {
    /// Kind discriminator: `"flag"`, `"scalar"`, or `"tool_index"`.
    pub kind: String,
    /// Flag value (when `kind == "flag"`).
    pub flag: Option<bool>,
    /// Scalar value (when `kind == "scalar"`).
    pub scalar: Option<f32>,
    /// Tool index value (when `kind == "tool_index"`).
    pub tool_index: Option<u32>,
}

/// A sub-facet paint stroke that needs to be resolved into whole-facet values.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PaintStrokeView {
    /// Stroke triangles as vertex positions `[[x,y,z]; 3]`.
    pub triangles: Vec<[[f32; 3]; 3]>,
    /// The paint semantic this stroke belongs to.
    pub semantic: String,
    /// The paint value this stroke carries.
    pub value: PaintValueView,
}

/// View of an object for paint segmentation, with transform and layer participation.
///
/// Used by `PrepassModule::run_paint_segmentation` to provide mesh geometry,
/// paint layer data, transform, and participating layer indices.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaintSegmentationObjectView {
    /// Unique identifier of the object.
    pub object_id: String,
    /// Mesh vertices as `[x, y, z]` coordinates.
    pub vertices: Vec<[f32; 3]>,
    /// Triangle indices (each triple indexes into `vertices`).
    pub triangles: Vec<[u32; 3]>,
    /// Paint layers associated with this object's mesh.
    pub paint_layers: Vec<PaintLayerView>,
    /// 4x4 column-major transform matrix.
    pub transform_matrix: [f64; 16],
    /// Global layer indices this object participates in.
    pub participating_layer_indices: Vec<u32>,
}

impl Default for PaintSegmentationObjectView {
    fn default() -> Self {
        Self {
            object_id: String::new(),
            vertices: Vec::new(),
            triangles: Vec::new(),
            paint_layers: Vec::new(),
            transform_matrix: [0.0; 16],
            participating_layer_indices: Vec::new(),
        }
    }
}

impl PaintSegmentationObjectView {
    /// Returns the object ID.
    pub fn object_id(&self) -> &str {
        &self.object_id
    }

    /// Returns the vertices.
    pub fn vertices(&self) -> &[[f32; 3]] {
        &self.vertices
    }

    /// Returns the triangles.
    pub fn triangles(&self) -> &[[u32; 3]] {
        &self.triangles
    }

    /// Returns the paint layers.
    pub fn paint_layers(&self) -> &[PaintLayerView] {
        &self.paint_layers
    }

    /// Returns the transform matrix.
    pub fn transform_matrix(&self) -> &[f64; 16] {
        &self.transform_matrix
    }

    /// Returns the participating layer indices.
    pub fn participating_layer_indices(&self) -> &[u32] {
        &self.participating_layer_indices
    }
}

/// Proposal for a complete layer in the slice plan.
///
/// Per docs/03_wit_and_manifest.md (world-prepass.wit):
/// ```wit
/// record layer-proposal { z: f32, active-regions: list<region-layer-proposal>, is-raft-prefix: bool, is-sync-layer: bool }
/// ```
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LayerProposal {
    /// Z coordinate of this layer.
    pub z: f32,
    /// Regions active at this layer.
    pub active_regions: Vec<RegionLayerProposal>,
    /// True if this layer belongs to the raft band (WIT `is-raft-prefix`).
    /// Raft-marked layers must form a contiguous prefix of the push sequence.
    #[serde(default)]
    pub is_raft: bool,
    /// True if this layer is a planner sync plane (WIT `is-sync-layer`),
    /// harvested into `GlobalLayer.is_sync_layer`.
    #[serde(default)]
    pub is_sync_layer: bool,
}

/// Reason tag for seam scoring (mirrors WIT `seam-reason`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SeamReason {
    /// Semantic tag describing why this candidate scored this way.
    pub tag: String,
}

/// One scored seam candidate from the prepass planner.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ScoredSeamCandidate {
    /// 3D position with extrusion width.
    pub position: Point3WithWidth,
    /// Numerical score (higher = better).
    pub score: f32,
    /// Human-readable reason for the score.
    pub reason: SeamReason,
}

/// One entry in the global seam plan.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SeamPlanEntry {
    /// Global layer index for this seam plan entry.
    pub global_layer_index: u32,
    /// Object this entry belongs to.
    pub object_id: ObjectId,
    /// Region identifier within the object.
    pub region_id: RegionId,
    /// Ordered paint-variant identity for the active region.
    pub variant_chain: Vec<(String, slicer_ir::PaintValue)>,
    /// The chosen seam position for this region at this layer.
    pub chosen_position: Point3WithWidth,
    /// Wall index the chosen seam belongs to (0 = outermost).
    pub chosen_wall_index: u32,
    /// All scored candidates considered, including the chosen one.
    pub scored_candidates: Vec<ScoredSeamCandidate>,
}

/// One entry in the global support plan.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SupportPlanEntry {
    /// Global layer index for this support plan entry.
    /// The positive raft band occupies non-negative indices
    /// `0..support_raft_layers-1`, followed by model layers. Negative values
    /// are deterministic off-grid support identities, not raft markers.
    pub global_layer_index: i32,
    /// Object this entry belongs to.
    pub object_id: ObjectId,
    /// Region identifier within the object.
    pub region_id: RegionId,
    /// Support family selected for this entry.
    pub family_id: String,
    /// Planner demand identities represented by this entry.
    pub demand_ids: Vec<String>,
    /// Physical support body identities represented by this entry.
    pub body_ids: Vec<String>,
    /// Layer on which the support is anchored.
    pub anchor_layer_index: u32,
    /// Anchor height in canonical units.
    pub anchor_z: i64,
    /// Role-attributed analysis polygons.
    pub roles: Vec<slicer_ir::SupportPlanRoleRegion>,
    /// Optional branch skeleton.
    pub skeleton: Option<slicer_ir::SupportPlanSkeleton>,
    /// Capabilities required by the renderer.
    pub capabilities: Vec<String>,
    /// Producer provenance labels.
    pub provenance: Vec<String>,
    /// Structured reason when this candidate was declined.
    pub decline_reason: Option<slicer_ir::SupportPlanDeclineReason>,
    /// Ordered `(paint_semantic_name, value)` chain of the source region this
    /// entry was derived from. Empty is an exact identity for a genuinely
    /// chain-less source, never a wildcard.
    #[serde(default)]
    pub variant_chain: Vec<(String, PaintValue)>,
}

/// Configuration-only raft plan emitted by the support planner.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RaftPlan {
    /// Number of raft layers below the model.
    pub raft_layers: u32,
    /// Density of the first raft layer.
    pub raft_first_layer_density: f32,
    /// Number of base raft layers.
    pub base_raft_layers: u32,
    /// Number of interface raft layers.
    pub interface_raft_layers: u32,
}

/// Entry in the layer plan view, representing one layer's metadata.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LayerPlanViewEntry {
    /// Global layer index (0-based).
    pub global_layer_index: u32,
    /// Z coordinate of this layer in mm.
    pub z: f32,
    /// Effective layer height for this layer in mm.
    pub effective_layer_height: f32,
}

/// Read-only view of the committed LayerPlanIR layers.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LayerPlanView {
    /// Ordered list of layer entries (ascending by global_layer_index).
    pub layers: Vec<LayerPlanViewEntry>,
}

/// One active sliced region supplied to the seam planner.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SeamPlanningRegionInput {
    /// Global layer index.
    pub global_layer_index: u32,
    /// Object this region belongs to.
    pub object_id: ObjectId,
    /// Region identifier within the object.
    pub region_id: RegionId,
    /// Ordered paint-variant identity for the region.
    pub variant_chain: Vec<(String, PaintValue)>,
    /// Slice-plane Z in millimetres.
    pub z: f32,
    /// Effective layer height in millimetres.
    pub height: f32,
    /// Supplied region boundary polygons in IR coordinates.
    pub ex_polygons: Vec<ExPolygon>,
    /// Per-segment paint annotations in deterministic semantic order.
    pub segment_annotations: Vec<(PaintSemantic, Vec<Vec<Option<PaintValue>>>)>,
    /// Flow width used while scoring candidates, in millimetres.
    pub scoring_width: f32,
}

/// Read-only collection of active sliced regions for seam planning.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SeamPlanningView {
    /// Active regions in the whole print.
    pub regions: Vec<SeamPlanningRegionInput>,
}

/// One whole-print slice region supplied to a `PrePass::SliceTransform` or
/// `PrePass::SlicePostProcess` module (WIT `slice-region`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SlicePostProcessRegionInput {
    /// Exact region identity: layer, object, region and ordered variant chain.
    /// Pass it back unchanged to the output builder to address this region.
    pub key: slicer_ir::RegionKey,
    /// Slice-plane Z in millimetres.
    pub z: f32,
    /// Committed region polygons in IR coordinates.
    pub polygons: Vec<ExPolygon>,
    /// Committed region infill areas in IR coordinates.
    pub infill_areas: Vec<ExPolygon>,
    /// Un-compensated footprint, present only on layers a prior slice
    /// mutator recorded one for.
    pub uncompensated_polygons: Option<Vec<ExPolygon>>,
}

/// Read-only whole-print view of the committed `SliceIR` for slice-mutating
/// prepass modules: one flat list across every layer, object and region.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SlicePostProcessView {
    /// Every committed region in the print.
    pub regions: Vec<SlicePostProcessRegionInput>,
    /// Per-region resolved config (`ConfigScope::Object` via
    /// `resolve_scope_stack`), filtered to the invoking module's declared
    /// config keys. Empty by default so fixtures without regional config stay
    /// source-compatible via `..Default::default()`.
    #[serde(default)]
    pub region_configs: BTreeMap<slicer_ir::RegionKey, slicer_ir::ConfigView>,
}

impl SlicePostProcessView {
    /// Per-region resolved config for `key`, or `None` when the view has no
    /// entry for that exact region identity. Never falls back to another
    /// region's config.
    #[must_use]
    pub fn region_config(&self, key: &slicer_ir::RegionKey) -> Option<&slicer_ir::ConfigView> {
        self.region_configs.get(key)
    }
}

/// One vertex Z update emitted through `SlicePostProcessOutput::set_path_z`
/// (WIT `path-z-update`). Carried through the contract for ticket 228.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PathZUpdate {
    /// Exact region identity.
    pub key: slicer_ir::RegionKey,
    /// Path index within the region.
    pub path_index: u32,
    /// Vertex index within the path.
    pub vertex_index: u32,
    /// New Z in millimetres.
    pub z: f32,
}

/// One full source origin active for an `(object, layer)` pair.
///
/// A source origin is the exact `(region_id, ordered variant_chain)` identity:
/// two origins that differ only by ordered chain remain distinct and must
/// never be collapsed. `variant_chain` stays in committed order; empty is an
/// exact identity for a genuinely chain-less source, never a wildcard.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RegionSourceOrigin {
    /// Region identifier within the object.
    pub region_id: RegionId,
    /// Ordered `(paint_semantic_name, value)` chain of the source region.
    #[serde(default)]
    pub variant_chain: Vec<(String, PaintValue)>,
}

/// Entry in the region segmentation view, listing full source origins for one
/// (object, layer) pair.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RegionSegmentationViewEntry {
    /// Object this entry belongs to.
    pub object_id: ObjectId,
    /// Global layer index.
    pub layer_index: u32,
    /// Full source origins active for this object on this layer, ordered by
    /// complete identity. Chain members are never sorted or deduplicated.
    pub region_origins: Vec<RegionSourceOrigin>,
}

/// Read-only view of the committed RegionMapIR entries.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RegionSegmentationView {
    /// Ordered list of entries (ascending by (layer_index, object_id)).
    pub entries: Vec<RegionSegmentationViewEntry>,
    /// Per-full-source-origin support-family aliases resolved from the region
    /// config.
    pub region_support_configs: Vec<RegionSupportConfig>,
}

/// Support-family config aliases for one full source origin.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RegionSupportConfig {
    /// Object this region belongs to.
    pub object_id: ObjectId,
    /// Global layer index.
    pub layer_index: u32,
    /// Region identifier.
    pub region_id: RegionId,
    /// Ordered `(paint_semantic_name, value)` chain of the source origin this
    /// row describes. Each row represents exactly one full source origin.
    #[serde(default)]
    pub variant_chain: Vec<(String, PaintValue)>,
    /// Canonical family override, when configured.
    pub support_family: Option<String>,
    /// Orca-style family alias, when configured.
    pub support_type: Option<String>,
}

/// Entry in the support geometry view, listing coarse outlines for one support layer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SupportGeometryViewEntry {
    /// u32::MAX sentinel = intermediate model-resolution layer
    pub global_support_layer_index: u32,
    /// Object this entry belongs to.
    pub object_id: ObjectId,
    /// Region identifier within the object.
    pub region_id: RegionId,
    /// Ordered `(paint_semantic_name, value)` chain of the source region.
    /// Empty is an exact identity for a genuinely chain-less source, never a
    /// wildcard.
    #[serde(default)]
    pub variant_chain: Vec<(String, PaintValue)>,
    /// Coarse support outlines at this support layer boundary.
    pub outlines: Vec<slicer_ir::ExPolygon>,
}

/// Read-only view of the committed SupportGeometryIR.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SupportGeometryView {
    /// Ordered list of entries (ascending by (global_support_layer_index, object_id, region_id)).
    pub entries: Vec<SupportGeometryViewEntry>,
}

/// A strategy-neutral support candidate supplied by host analysis.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SupportAnalysisCandidate {
    /// Stable candidate identifier.
    pub id: u64,
    /// Candidate geometry.
    pub geometry: Vec<ExPolygon>,
    /// Source object identity.
    pub object_id: ObjectId,
    /// Source region identity.
    pub region_id: RegionId,
    /// Source global layer index.
    pub global_layer_index: u32,
    /// Exact source height in canonical units.
    pub z_units: i64,
    /// Ordered `(paint_semantic_name, value)` chain of the source region.
    /// Empty is an exact identity for a genuinely chain-less source, never a
    /// wildcard.
    #[serde(default)]
    pub variant_chain: Vec<(String, PaintValue)>,
    /// Whether policy requires retaining this candidate.
    pub enforced: bool,
    /// Whether geometry blocks this candidate.
    pub blocked: bool,
}

/// Analysis geometry keyed by full support-layer source identity.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SupportAnalysisGeometryEntry {
    /// Support layer identity.
    pub global_support_layer_index: u32,
    /// Object identity.
    pub object_id: ObjectId,
    /// Region identity.
    pub region_id: RegionId,
    /// Ordered `(paint_semantic_name, value)` chain of the source region.
    /// Empty is an exact identity for a genuinely chain-less source, never a
    /// wildcard.
    #[serde(default)]
    pub variant_chain: Vec<(String, PaintValue)>,
    /// Analysis polygons.
    pub polygons: Vec<ExPolygon>,
}

/// Host-selected support family for one full source origin.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SupportFamilyAssignment {
    /// Object identity.
    pub object_id: ObjectId,
    /// Region identity.
    pub region_id: RegionId,
    /// Ordered `(paint_semantic_name, value)` chain of the source region.
    /// Empty is an exact identity for a genuinely chain-less source, never a
    /// wildcard.
    #[serde(default)]
    pub variant_chain: Vec<(String, PaintValue)>,
    /// Canonical family identity.
    pub family_id: String,
}

/// One object's model cross-section at one layer's print plane (`layer.z`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SupportAnalysisPlaneEntry {
    /// Model layer whose print plane this cross-section is taken at.
    pub global_support_layer_index: u32,
    /// Object identity.
    pub object_id: ObjectId,
    /// World-space cross-section polygons at `layer.z`.
    pub polygons: Vec<ExPolygon>,
}

/// Read-only strategy-neutral analysis supplied to support planners.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SupportAnalysisView {
    /// Candidates shared by support families.
    pub candidates: Vec<SupportAnalysisCandidate>,
    /// Model occupancy by full support-layer source identity, sampled at the
    /// layer **midpoint** (canonical `compute_slice_z`).
    pub model_occupancy: Vec<SupportAnalysisGeometryEntry>,
    /// Object-wide model occupancy at each layer's **print plane** (`layer.z`),
    /// the plane the host's exact-Z occupancy gate validates.
    pub print_plane_occupancy: Vec<SupportAnalysisPlaneEntry>,
    /// Termination surfaces by full support-layer source identity.
    pub termination_surfaces: Vec<SupportAnalysisGeometryEntry>,
    /// Shared host-derived settings.
    pub shared_settings: Vec<(String, String)>,
    /// Conservative feasible envelope.
    pub baseline_feasible_envelope: Vec<ExPolygon>,
    /// Per-object/per-region family assignments keyed by full source origin
    /// `(object_id, region_id, ordered variant_chain)`. Two regions that
    /// differ only by ordered chain receive independent assignments.
    pub family_assignments: Vec<SupportFamilyAssignment>,
    /// Support territory owned by each minted modifier sub-region, keyed by
    /// `(global_support_layer_index, object_id, region_id, variant_chain)`.
    /// The polygons are the modifier mesh's full cross-section at the layer Z,
    /// unclipped by the model. Base regions have no entry.
    pub support_territory: Vec<SupportAnalysisGeometryEntry>,
}

/// The own/foreign split of one object's support territory at one layer,
/// as seen by one support family. See
/// [`SupportAnalysisView::territory_partition`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TerritoryPartition {
    /// Territory of the sub-regions assigned to the querying family.
    pub own: Vec<ExPolygon>,
    /// Territory of the sub-regions assigned to any other family.
    pub foreign: Vec<ExPolygon>,
}

impl SupportAnalysisView {
    /// Family of one full source origin, when the host assigned one.
    ///
    /// The lookup is exact over `(object_id, region_id, ordered
    /// variant_chain)`; a pair-only match is never a fallback.
    pub fn family_of(
        &self,
        object_id: &str,
        region_id: &str,
        variant_chain: &[(String, PaintValue)],
    ) -> Option<&str> {
        self.family_assignments
            .iter()
            .find(|assignment| {
                assignment.object_id == object_id
                    && assignment.region_id == region_id
                    && assignment.variant_chain.as_slice() == variant_chain
            })
            .map(|assignment| assignment.family_id.as_str())
    }

    /// Territory owned by one full source origin at one layer, or `None` when
    /// the origin is a base region (holds no territory) or the layer carries
    /// none. The lookup is exact over
    /// `(object_id, layer, region_id, ordered variant_chain)`.
    pub fn region_territory(
        &self,
        object_id: &str,
        layer: u32,
        region_id: &str,
        variant_chain: &[(String, PaintValue)],
    ) -> Option<&[ExPolygon]> {
        self.support_territory
            .iter()
            .find(|entry| {
                entry.object_id == object_id
                    && entry.global_support_layer_index == layer
                    && entry.region_id == region_id
                    && entry.variant_chain.as_slice() == variant_chain
            })
            .map(|entry| entry.polygons.as_slice())
    }

    /// Split one object's territory at one layer into the parts owned by
    /// `family_id` and the parts owned by other families. Pure collection: no
    /// geometry is computed, so both host and guest can consume it and apply
    /// their own clipping. Every entry is classified by its exact full source
    /// origin `(object_id, region_id, ordered variant_chain)`.
    ///
    /// Returns `None` when the object carries no territory at that layer, so a
    /// consumer can tell "no modifier here" apart from "everything is foreign".
    ///
    /// Clip rule shared by every consumer (planners and host aggregation):
    /// a base-region body keeps `roles - inflate(foreign, clearance)`; a
    /// sub-region body keeps `roles ∩ own`. The clearance is applied on the
    /// base side only, so the two families never touch.
    pub fn territory_partition(
        &self,
        object_id: &str,
        layer: u32,
        family_id: &str,
    ) -> Option<TerritoryPartition> {
        let mut partition = TerritoryPartition::default();
        let mut found = false;
        for entry in self.support_territory.iter().filter(|entry| {
            entry.object_id == object_id && entry.global_support_layer_index == layer
        }) {
            found = true;
            let owned = self.family_of(object_id, &entry.region_id, &entry.variant_chain)
                == Some(family_id);
            let bucket = if owned {
                &mut partition.own
            } else {
                &mut partition.foreign
            };
            bucket.extend(entry.polygons.iter().cloned());
        }
        found.then_some(partition)
    }
}

/// Severity level for a diagnostic message.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DiagnosticSeverity {
    /// Trace-level diagnostic (finest granularity).
    Trace,
    /// Debug-level diagnostic.
    Debug,
    /// Informational diagnostic.
    #[default]
    Info,
    /// Warning diagnostic.
    Warn,
    /// Error diagnostic.
    Error,
}

/// A typed diagnostic record emitted by a prepass module.
///
/// Per docs/adr/0010-typed-diagnostic-channel.md:
/// ```wit
/// record diagnostic {
///     severity: diagnostic-severity,
///     code: u32,
///     layer: option<i32>,
///     object-id: option<string>,
///     message: string,
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Diagnostic {
    /// Severity level of the diagnostic.
    pub severity: DiagnosticSeverity,
    /// Numeric error/warning code (e.g. 1003 for support-planning failure).
    pub code: u32,
    /// Optional layer index. The positive raft band is non-negative; negative
    /// values remain available for deterministic off-grid support identities.
    pub layer: Option<i32>,
    /// Optional object identifier.
    pub object_id: Option<String>,
    /// Human-readable diagnostic message.
    pub message: String,
}
