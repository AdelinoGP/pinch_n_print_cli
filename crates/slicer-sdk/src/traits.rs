//! Module traits for SDK.
//!
//! The `LayerModule` trait is the core trait that per-layer module authors implement.
//! The `PrepassModule` trait is for prepass module authors (mesh analysis, layer planning).
//! The `FinalizationModule` trait is for layer finalization modules.
//! The `PostpassModule` trait is for postpass module authors (gcode and text postprocessing).
//! Per docs/05_module_sdk.md and docs/03_wit_and_manifest.md (world-layer.wit, world-prepass.wit, world-finalization.wit, world-postpass.wit).

use std::sync::Arc;

use crate::builders::{InfillOutputBuilder, PerimeterOutputBuilder, SupportOutputBuilder};
use crate::error::ModuleError;
use crate::layer_collection_builder::LayerCollectionBuilder;
use crate::postpass_builders::GcodeOutputBuilder;
use crate::postpass_types::GcodeCommand;
use crate::prepass_builders::{
    LayerPlanOutput, MeshAnalysisOutput, PaintSegmentationOutput, SeamPlanningOutput,
    SlicePostProcessOutput, SupportGeometryOutput,
};
use crate::prepass_types::{
    LayerPlanView, MeshObjectView, ObjectId, PaintSegmentationObjectView, RegionSegmentationView,
    SeamPlanningView, SlicePostProcessView, SupportAnalysisView, SupportGeometryView,
};
use crate::views::{PerimeterRegionView, SliceRegionView, SupportPlanView};
use slicer_ir::{
    ConfigView, EntitySpeedProfile, ExPolygon, ExtrusionPath3D, InfillRegion, LayerAnnotation,
    LayerAnnotationKind, LayerCollectionIR, PaintSemantic, PaintValue, Point3WithWidth,
    PrintEntity, RegionKey, SliceIR, SupportEntry, SupportPlanIR,
};

/// Support-paint policy for a per-region eligibility decision.
///
/// Computed from D14 `SlicedRegion.segment_annotations` queries.  Used by both
/// `tree-support` and `traditional-support` modules to honour SupportEnforcer
/// (force-on) and SupportBlocker (force-off) paint annotations, with
/// blocker > enforcer precedence (docs/10 §"Scenario Trace 2").
///
/// The canonical declaration lives in `slicer_ir::paint_policy`. Re-exported
/// here so the `slicer_sdk::traits::SupportPaintPolicy` path that the
/// consumer modules match on continues to resolve without source edits.
pub use slicer_ir::paint_policy::SupportPaintPolicy;

/// Paint region layer view.
///
/// In packet 95 the v1 PaintRegionIR/SemanticRegion types were deleted (D8).
/// Per-layer paint annotations now travel inline on `SliceIR.regions[*].segment_annotations`
/// (D14).  This view carries a reference to the current layer's `SliceIR` so
/// support modules can query enforcer/blocker policy via `paint_policy_for`.
#[derive(Debug, Clone)]
pub struct PaintRegionLayerView {
    layer_index: u32,
    support_plan: Option<Arc<SupportPlanIR>>,
    slice_ir: Option<Arc<SliceIR>>,
    is_raft: bool,
}

impl PaintRegionLayerView {
    /// Create a new PaintRegionLayerView (host-only, for testing).
    #[doc(hidden)]
    pub fn new(layer_index: u32) -> Self {
        Self {
            layer_index,
            support_plan: None,
            slice_ir: None,
            is_raft: false,
        }
    }

    /// Compatibility constructor — paint_regions argument is ignored; body is no-op (AC-16).
    #[doc(hidden)]
    #[allow(unused_variables)]
    pub fn with_paint_regions(layer_index: u32, _paint_regions: std::sync::Arc<()>) -> Self {
        Self {
            layer_index,
            support_plan: None,
            slice_ir: None,
            is_raft: false,
        }
    }

    /// Attach a committed `SupportPlanIR` to this layer view (host-only).
    #[doc(hidden)]
    pub fn with_support_plan(mut self, support_plan: Arc<SupportPlanIR>) -> Self {
        self.support_plan = Some(support_plan);
        self
    }

    /// Mark this layer as belonging to the positive-offset raft band
    /// (host-only). Copied from `GlobalLayer.is_raft`; never inferred from the
    /// layer index.
    #[doc(hidden)]
    pub fn with_is_raft(mut self, is_raft: bool) -> Self {
        self.is_raft = is_raft;
        self
    }

    /// Attach a committed `SliceIR` to this layer view (host-only).  Required
    /// for `paint_policy_for` to surface enforcer/blocker decisions.
    #[doc(hidden)]
    pub fn with_slice_ir(mut self, slice_ir: Arc<SliceIR>) -> Self {
        self.slice_ir = Some(slice_ir);
        self
    }

    /// Returns the layer index.
    pub fn layer_index(&self) -> u32 {
        self.layer_index
    }

    /// Returns the attached `SliceIR`, if any.  Hosts must call
    /// `with_slice_ir` before dispatching a support layer for paint annotations
    /// to be visible to module bodies.
    pub fn slice_ir(&self) -> Option<&Arc<SliceIR>> {
        self.slice_ir.as_ref()
    }

    /// Returns all semantics that have paint data on this layer.  Computed
    /// from `SliceIR.regions[*].segment_annotations` when a SliceIR is
    /// attached; empty otherwise.
    pub fn semantics_on_layer(&self) -> Vec<PaintSemantic> {
        let Some(slice) = self.slice_ir.as_ref() else {
            return Vec::new();
        };
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for region in &slice.regions {
            for (sem, perimeters) in &region.segment_annotations {
                if perimeters
                    .iter()
                    .any(|edges| edges.iter().any(|v| v.is_some()))
                    && seen.insert(sem.clone())
                {
                    out.push(sem.clone());
                }
            }
        }
        out
    }

    /// Returns the full committed support plan, if any.
    pub fn support_plan(&self) -> Option<&Arc<SupportPlanIR>> {
        self.support_plan.as_ref()
    }

    /// Returns the print-wide raft plan carried on the committed
    /// `SupportPlanIR`, if any. Layer-independent: the same value is returned
    /// on every layer.
    pub fn raft_plan(&self) -> Option<&slicer_ir::RaftPlan> {
        self.support_plan
            .as_ref()
            .and_then(|plan| plan.raft_plan.as_ref())
    }

    /// Whether this layer belongs to the positive-offset raft band
    /// (`GlobalLayer.is_raft`). A `Layer::Infill` module has no other way to
    /// tell a raft layer from a model layer.
    pub fn is_raft(&self) -> bool {
        self.is_raft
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

    /// Legacy branch-path view. Structural plans intentionally contain no
    /// printable paths, so this always returns an empty collection. The exact
    /// `(object_id, region_id, ordered variant_chain)` source is still part of
    /// the signature so callers carry full source identity.
    pub fn support_plan_segments_for(
        &self,
        _object_id: &str,
        _region_id: u64,
        _variant_chain: &[(String, PaintValue)],
    ) -> Vec<&ExtrusionPath3D> {
        Vec::new()
    }

    /// Compute the support paint policy for `expoly` at this layer.
    ///
    /// D14 contract: walks `SliceIR.regions[*]`; for any region whose
    /// polygon contains at least one vertex of the caller's `expoly`,
    /// classifies the region's `segment_annotations` via
    /// `slicer_core::paint_policy::support_eligibility`. Blocker wins
    /// over enforcer (docs/10 §"Scenario Trace 2").
    ///
    /// The per-region filter here is the **region-ownership** check
    /// ("which `SliceIR` cell does the caller's `expoly` belong to?")
    /// and is distinct from the paint-classification check inside
    /// `support_eligibility`. The filter uses the *caller's expoly
    /// contour vertices* as probes (NOT a single centroid of the
    /// caller's expoly) so that non-convex call-side expolies (e.g. an
    /// L-shape passed in as the caller's expoly) still match their
    /// owning region even when the expoly's vertex-mean centroid lies
    /// outside both the expoly and the region. The centroid probe was
    /// rejected for the region filter for the same reason it was
    /// rejected for paint classification in the packet body: it fails
    /// for non-convex expolies.
    ///
    /// Returns `DefaultEligible` when no SliceIR is attached, when no
    /// region covers `expoly`, or when no enforcer/blocker annotations
    /// are present.
    pub fn paint_policy_for(&self, expoly: &ExPolygon) -> SupportPaintPolicy {
        let Some(slice) = self.slice_ir.as_ref() else {
            return SupportPaintPolicy::DefaultEligible;
        };
        let mut blocked = false;
        let mut enforced = false;
        for region in &slice.regions {
            if !slicer_core::paint_policy::has_support_paint(&region.segment_annotations) {
                continue;
            }
            if !region_covers_expoly(&region.polygons, expoly) {
                continue;
            }
            match slicer_core::paint_policy::support_eligibility(
                &region.polygons,
                &region.segment_annotations,
            ) {
                SupportPaintPolicy::Blocked => {
                    blocked = true;
                    break;
                }
                SupportPaintPolicy::Enforced => enforced = true,
                SupportPaintPolicy::DefaultEligible => {}
            }
        }
        if blocked {
            SupportPaintPolicy::Blocked
        } else if enforced {
            SupportPaintPolicy::Enforced
        } else {
            SupportPaintPolicy::DefaultEligible
        }
    }
}

/// True if any vertex of `caller_expoly`'s contour lies inside one of
/// `region_polys`. The region-ownership predicate for
/// `paint_policy_for`. Tested against the caller's expoly contour
/// vertices (not its centroid) so that a non-convex call-side expoly
/// (e.g. an L-shape whose vertex-mean centroid lies in its own notch)
/// still matches the owning region.
///
/// Holes subtract from the region polygons; the caller expoly is treated
/// as a single closed contour (the consumer modules pass per-region
/// expolies that are cells of the slice, not expolies with holes).
fn region_covers_expoly(region_polys: &[ExPolygon], caller_expoly: &ExPolygon) -> bool {
    if region_polys.is_empty() {
        return false;
    }
    for vertex in &caller_expoly.contour.points {
        for ep in region_polys {
            if point_in_polygon_ring(&ep.contour.points, *vertex) {
                let mut in_hole = false;
                for hole in &ep.holes {
                    if point_in_polygon_ring(&hole.points, *vertex) {
                        in_hole = true;
                        break;
                    }
                }
                if !in_hole {
                    return true;
                }
            }
        }
    }
    false
}

/// Ray-cast point-in-polygon for a single closed ring. Boundary points
/// are treated as inside (consistent with the upstream point-in-polygon
/// helpers in `slicer-ir::polygon_predicate`). Used by
/// `region_covers_expoly` to disambiguate which `SliceIR` cell the
/// caller's `expoly` belongs to.
fn point_in_polygon_ring(ring: &[slicer_ir::Point2], pt: slicer_ir::Point2) -> bool {
    slicer_ir::polygon_predicate::point_in_ring_units_truncating(ring, pt.x, pt.y)
}

/// The core trait for per-layer modules.
///
/// Module authors implement this trait and annotate with `#[slicer_module]`.
/// `from_config` constructs one module value per stage call.
/// Per-print state belongs in the prepass tier + Blackboard (ADR-0029).
/// - Exactly one of the `run_*` methods should be implemented based on manifest stage
///
/// Stage-specific exports include `run_infill`, `run_perimeters`, and others.
pub trait LayerModule: Sized {
    /// Construct one module value for this stage call.
    ///
    /// Use this to validate config and initialize expensive resources.
    /// Returns Self on success, or a fatal ModuleError on failure.
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError>;

    /// Run infill generation for a layer.
    ///
    /// Per docs/03_wit_and_manifest.md (world-layer.wit):
    /// ```wit
    /// export run-infill: func(
    ///     layer-index: layer-idx,
    ///     regions: list<slice-region-view>,
    ///     paint: paint-region-layer-view,
    ///     output: infill-output-builder,
    ///     config: config-view,
    ///     region-input: seam-planning-view,
    /// ) -> result<_, module-error>;
    /// ```
    fn run_infill(
        &self,
        _layer_index: u32,
        _regions: &[SliceRegionView],
        _paint: &PaintRegionLayerView,
        _output: &mut InfillOutputBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        Ok(())
    }

    /// Run perimeter generation for a layer.
    ///
    /// Per docs/03_wit_and_manifest.md (world-layer.wit):
    /// ```wit
    /// export run-perimeters: func(
    ///     layer-index: layer-idx,
    ///     regions: list<slice-region-view>,
    ///     paint: paint-region-layer-view,
    ///     output: perimeter-output-builder,
    ///     config: config-view,
    /// ) -> result<_, module-error>;
    /// ```
    fn run_perimeters(
        &self,
        _layer_index: u32,
        _regions: &[SliceRegionView],
        _paint: &PaintRegionLayerView,
        _output: &mut PerimeterOutputBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        Ok(())
    }

    /// Run wall post-processing for a layer.
    ///
    /// Per docs/03_wit_and_manifest.md (world-layer.wit):
    /// ```wit
    /// export run-wall-postprocess: func(
    ///     layer-index: layer-idx,
    ///     regions: list<perimeter-region-view>,
    ///     output: perimeter-output-builder,
    ///     config: config-view,
    /// ) -> result<_, module-error>;
    /// ```
    fn run_wall_postprocess(
        &self,
        _layer_index: u32,
        _regions: &[PerimeterRegionView],
        _output: &mut PerimeterOutputBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        Ok(())
    }

    /// Run infill post-processing for a layer.
    ///
    /// Per docs/03_wit_and_manifest.md (world-layer.wit):
    /// ```wit
    /// export run-infill-postprocess: func(
    ///     layer-index: layer-idx,
    ///     regions: list<perimeter-region-view>,
    ///     prior-infill: list<prior-infill-region>,
    ///     output: infill-output-builder,
    ///     config: config-view,
    /// ) -> result<_, module-error>;
    /// ```
    ///
    /// `prior_infill` is a read-only snapshot of the `InfillIR` region
    /// buckets committed by `Layer::Infill` (ADR-0028 Option 1b). The
    /// output builder stays write-only; the module emits the COMPLETE
    /// replacement `InfillIR`, re-emitting buckets it did not transform.
    ///
    /// Because the output is a complete replacement set, emitting **nothing**
    /// is a verdict, not an absence: the host commits the empty replacement
    /// (no regions, no raft regions) and the prior `InfillIR` is superseded
    /// (ADR-0028 §Amendment 2026-09-29). A module that wants to pass a bucket
    /// through must re-emit it. Only a genuinely absent invocation — no module
    /// registered for the stage, a region-split skip, or a missing component —
    /// leaves the prior `InfillIR` in place.
    fn run_infill_postprocess(
        &self,
        _layer_index: u32,
        _regions: &[PerimeterRegionView],
        _prior_infill: &[InfillRegion],
        _output: &mut InfillOutputBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        Ok(())
    }

    /// Run support generation for a layer.
    ///
    /// Per docs/03_wit_and_manifest.md (world-layer.wit):
    /// ```wit
    /// export run-support: func(
    ///     layer-index: layer-idx,
    ///     regions: list<slice-region-view>,
    ///     paint: paint-region-layer-view,
    ///     output: support-output-builder,
    ///     config: config-view,
    /// ) -> result<_, module-error>;
    /// ```
    ///
    /// Documented eligibility precedence (docs/01_system_architecture.md
    /// §"Layer::Support" and docs/02_ir_schemas.md support precedence rules):
    /// 1. `PaintSemantic::SupportBlocker` → no support, even with enforcer.
    /// 2. `PaintSemantic::SupportEnforcer` → support generated regardless of
    ///    overhang and regardless of `needs_support`.
    /// 3. Default (no paint) → generate support iff
    ///    `SliceRegionView::needs_support()` is true (the
    ///    `SurfaceClassificationIR`-derived eligibility flag).
    fn run_support(
        &self,
        _layer_index: u32,
        _regions: &[SliceRegionView],
        _paint: &PaintRegionLayerView,
        _output: &mut SupportOutputBuilder,
        _collection: &mut LayerCollectionBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        Ok(())
    }

    /// Run support post-processing for a layer.
    ///
    /// Per docs/03_wit_and_manifest.md (layer-support-postprocess@2.0.0):
    /// ```wit
    /// export run-support-postprocess: func(
    ///     layer-index: layer-idx,
    ///     regions: list<slice-region-view>,
    ///     prior-support: list<prior-support-entry>,
    ///     support-queries: own<support-query-view>,
    ///     output: support-output-builder,
    ///     config: config-view,
    /// ) -> result<_, module-error>;
    /// ```
    ///
    /// `prior_support` is a read-only snapshot of the `SupportIR` entries
    /// committed by `Layer::Support` (ADR-0025). The output builder stays
    /// write-only; a module that transforms entries emits the COMPLETE
    /// replacement `SupportIR`, re-emitting entries it did not transform.
    /// Emitting nothing leaves the prior `SupportIR` in place.
    fn run_support_postprocess(
        &self,
        _layer_index: u32,
        _regions: &[SliceRegionView],
        _prior_support: &[SupportEntry],
        _support_queries: &SupportPlanView,
        _output: &mut SupportOutputBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        Ok(())
    }

    /// Run path optimization for a layer.
    ///
    /// Per docs/03_wit_and_manifest.md (world-layer.wit):
    /// ```wit
    /// export run-path-optimization: func(
    ///     layer-index: layer-idx,
    ///     regions: list<perimeter-region-view>,
    ///     output: gcode-output-builder,
    ///     collection: layer-collection-builder,
    ///     config: config-view,
    /// ) -> result<_, module-error>;
    /// ```
    fn run_path_optimization(
        &self,
        _layer_index: u32,
        _regions: &[PerimeterRegionView],
        _output: &mut GcodeOutputBuilder,
        _collection: &mut LayerCollectionBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        Ok(())
    }

    /// Run anchored-event generation for a global layer.
    ///
    /// The collection builder carries one atomic ordered-event proposal from
    /// the guest back to the host.
    fn run_anchored_events(
        &self,
        _layer_index: u32,
        _regions: &[SliceRegionView],
        _collection: &mut LayerCollectionBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        Ok(())
    }
}

/// The trait for prepass modules.
///
/// Module authors implement this trait for mesh analysis and layer planning stages.
/// `from_config` constructs one module value per stage call.
/// Per-print state belongs in the prepass tier + Blackboard (ADR-0029).
/// - `run_mesh_analysis` is for MeshAnalysis stage modules
/// - `run_layer_planning` is for LayerPlanning stage modules
///
/// Per docs/03_wit_and_manifest.md (world-prepass.wit), this maps to:
/// - `export run-mesh-analysis: func(objects, output, config) -> result<_, module-error>;`
/// - `export run-layer-planning: func(objects, output, config) -> result<_, module-error>;`
///
/// One layer-planning input after host-side object-scope resolution.
#[derive(Debug, Clone, PartialEq)]
pub struct LayerPlanningObject {
    /// Stable object identifier.
    pub object_id: ObjectId,
    /// Object height in millimeters.
    pub object_height: f64,
    /// Effective layer height for this object in millimeters.
    pub layer_height: f64,
    /// Effective first-layer height for this object in millimeters.
    pub first_layer_height: f64,
    /// Number of support raft layers preceding this object's model layers.
    pub support_raft_layers: u32,
    /// Host-derived object-local top Zs; empty preserves the uniform fallback.
    pub layer_zs: Vec<f64>,
}

/// Contract for modules that perform print-wide mesh analysis or layer planning.
pub trait PrepassModule: Sized {
    /// Construct one module value for this stage call.
    ///
    /// Use this to validate config and initialize expensive resources.
    /// Returns Self on success, or a fatal ModuleError on failure.
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError>;

    /// Run mesh analysis for the given objects.
    ///
    /// Per docs/03_wit_and_manifest.md (world-prepass.wit):
    /// ```wit
    /// export run-mesh-analysis: func(
    ///     objects: list<object-id>,
    ///     output: mesh-analysis-output,
    ///     config: config-view,
    /// ) -> result<_, module-error>;
    /// ```
    ///
    /// Default implementation does nothing. Override if your module targets MeshAnalysis stage.
    fn run_mesh_analysis(
        &self,
        _objects: &[ObjectId],
        _output: &mut MeshAnalysisOutput,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        Ok(())
    }

    /// Run layer planning for the given resolved per-object inputs.
    ///
    /// Per docs/03_wit_and_manifest.md (world-prepass.wit):
    /// ```wit
    /// export run-layer-planning: func(
    ///     objects: list<layer-planning-object>,
    ///     output: layer-plan-output,
    ///     config: config-view,
    /// ) -> result<_, module-error>;
    /// ```
    ///
    /// Default implementation does nothing. Override if your module targets LayerPlanning stage.
    fn run_layer_planning(
        &self,
        _objects: &[LayerPlanningObject],
        _output: &mut LayerPlanOutput,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        Ok(())
    }

    /// Run paint segmentation to project 3D painted facets into 2D per-layer regions.
    ///
    /// Receives objects with paint layers, transform matrices, and participating
    /// layer indices. Produces 2D polygon regions grouped by layer, semantic,
    /// object, value, and paint order. Default implementation does nothing.
    fn run_paint_segmentation(
        &self,
        _objects: &[PaintSegmentationObjectView],
        _output: &mut PaintSegmentationOutput,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        Ok(())
    }

    /// Run seam planning to compute optimal seam positions for each region.
    ///
    /// Uses facet annotations from `run_mesh_analysis` to score and select
    /// seam positions for each region. Receives the frozen layer plan so
    /// aligned seam modes can reason across the full layer stack.
    /// Default implementation does nothing.
    ///
    /// Per docs/03_wit_and_manifest.md (world-prepass.wit):
    /// ```wit
    /// export run-seam-planning: func(
    ///     objects: list<mesh-object-view>,
    ///     layer-plan: layer-plan-view,
    ///     output: seam-planning-output,
    ///     config: config-view,
    ///     region-input: seam-planning-view,
    /// ) -> result<_, module-error>;
    /// ```
    fn run_seam_planning(
        &self,
        _objects: &[MeshObjectView],
        _layer_plan: &LayerPlanView,
        _output: &mut SeamPlanningOutput,
        _config: &ConfigView,
        _region_input: &SeamPlanningView,
    ) -> Result<(), ModuleError> {
        Ok(())
    }

    /// `PrePass::SliceTransform`: rewrite committed slice geometry before
    /// paint segmentation (packet 60, ADR-0077). Shares the
    /// `slicer:prepass-slice-postprocess@1.0.0` world with
    /// [`run_prepass_slice_postprocess`](Self::run_prepass_slice_postprocess);
    /// the manifest `stage` selects which method runs. Default does nothing.
    ///
    /// ```wit
    /// run: func(
    ///     objects: list<mesh-object-view>,
    ///     layer-plan: layer-plan-view,
    ///     output: slice-postprocess-output,
    ///     config: config-view,
    ///     regions: slice-postprocess-view,
    /// ) -> result<_, module-error>;
    /// ```
    fn run_slice_transform(
        &self,
        _objects: &[MeshObjectView],
        _layer_plan: &LayerPlanView,
        _output: &mut SlicePostProcessOutput,
        _config: &ConfigView,
        _regions: &SlicePostProcessView,
    ) -> Result<(), ModuleError> {
        Ok(())
    }

    /// `PrePass::SlicePostProcess`: rewrite committed slice geometry after
    /// shell classification (packet 60, ADR-0077). Same WIT world and
    /// signature as [`run_slice_transform`](Self::run_slice_transform).
    /// Default does nothing.
    fn run_prepass_slice_postprocess(
        &self,
        _objects: &[MeshObjectView],
        _layer_plan: &LayerPlanView,
        _output: &mut SlicePostProcessOutput,
        _config: &ConfigView,
        _regions: &SlicePostProcessView,
    ) -> Result<(), ModuleError> {
        Ok(())
    }

    /// Run support geometry to compute multi-layer organic branch geometry.
    ///
    /// Propagates contact points from overhang/bridge facets and support-enforcer
    /// paint regions top-down through the layer stack, grouping and merging via
    /// per-layer minimum spanning trees. Emits branch segments that per-layer
    /// `Layer::Support` modules (notably `tree-support`) can consume directly.
    ///
    /// Per docs/03_wit_and_manifest.md (world-prepass.wit):
    /// ```wit
    /// export run-support-geometry: func(
    ///     objects: list<mesh-object-view>,
    ///     layer-plan: layer-plan-view,
    ///     region-segmentation: region-segmentation-view,
    ///     support-geometry: support-geometry-view,
    /// ) -> support-geometry-output;
    /// ```
    ///
    /// Corresponds to `PrePass::SupportGeometry`. Default implementation returns `unimplemented`.
    fn run_support_geometry(
        &self,
        _objects: &[MeshObjectView],
        _layer_plan: &LayerPlanView,
        _region_segmentation: &RegionSegmentationView,
        _support_geometry: &SupportGeometryView,
        _output: &mut SupportGeometryOutput,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        Err(ModuleError::from_str(
            "run_support_geometry is not implemented",
        ))
    }

    /// Run support geometry with host-owned strategy-neutral analysis.
    ///
    /// The compatibility method above remains available for direct SDK callers
    /// that have not yet adopted the analysis contract.
    fn run_support_geometry_with_analysis(
        &self,
        objects: &[MeshObjectView],
        layer_plan: &LayerPlanView,
        region_segmentation: &RegionSegmentationView,
        _support_analysis: &SupportAnalysisView,
        support_geometry: &SupportGeometryView,
        output: &mut SupportGeometryOutput,
        config: &ConfigView,
    ) -> Result<(), ModuleError> {
        self.run_support_geometry(
            objects,
            layer_plan,
            region_segmentation,
            support_geometry,
            output,
            config,
        )
    }
}

/// The trait for postpass modules.
///
/// Module authors implement this trait for gcode and text postprocessing stages.
/// `from_config` constructs one module value per stage call.
/// Per-print state belongs in the prepass tier + Blackboard (ADR-0029).
/// - `run_gcode_postprocess` is for GcodePostprocess stage modules
/// - `run_text_postprocess` is for TextPostprocess stage modules
///
/// Per docs/03_wit_and_manifest.md (world-postpass.wit), this maps to:
/// - `export run-gcode-postprocess: func(commands, output, config) -> result<_, module-error>;`
/// - `export run-text-postprocess: func(gcode-text, config) -> result<string, module-error>;`
pub trait PostpassModule: Sized {
    /// Construct one module value for this stage call.
    ///
    /// Use this to validate config and initialize expensive resources.
    /// Returns Self on success, or a fatal ModuleError on failure.
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError>;

    /// Run GCode postprocessing on the command list.
    ///
    /// Per docs/03_wit_and_manifest.md (world-postpass.wit):
    /// ```wit
    /// export run-gcode-postprocess: func(
    ///     commands: list<gcode-command>,
    ///     output: gcode-output-builder,
    ///     config: config-view,
    /// ) -> result<_, module-error>;
    /// ```
    ///
    /// Default implementation does nothing. Override if your module targets GcodePostprocess stage.
    fn run_gcode_postprocess(
        &self,
        _commands: &[GcodeCommand],
        _output: &mut GcodeOutputBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        Ok(())
    }

    /// Run text postprocessing on the final GCode text.
    ///
    /// Per docs/03_wit_and_manifest.md (world-postpass.wit):
    /// ```wit
    /// export run-text-postprocess: func(
    ///     gcode-text: string,
    ///     config: config-view,
    /// ) -> result<string, module-error>;
    /// ```
    ///
    /// Default implementation returns the input unchanged. Override if your module targets TextPostprocess stage.
    fn run_text_postprocess(
        &self,
        gcode_text: &str,
        _config: &ConfigView,
    ) -> Result<String, ModuleError> {
        Ok(gcode_text.to_string())
    }
}

/// Read-only view of a completed layer for finalization modules.
///
/// Per docs/03_wit_and_manifest.md (world-finalization.wit):
/// ```wit
/// resource layer-collection-view {
///     layer-index:  func() -> layer-idx;
///     z:            func() -> f32;
///     entity-count: func() -> u32;
///     ordered-entities: func() -> list<print-entity-view>;
///     tool-changes: func() -> list<tool-change-view>;
///     z-hops: func() -> list<z-hop-view>;
/// }
/// ```
type OrderedEntitiesLoader = std::rc::Rc<dyn Fn() -> Vec<slicer_ir::PrintEntity>>;

/// The one source of a view's `ordered_entities` payload.
enum OrderedEntities {
    /// Materialized at construction.
    Ready(Vec<slicer_ir::PrintEntity>),
    /// Materialized on first read through `loader`, then cached.
    Lazy {
        loader: OrderedEntitiesLoader,
        cell: std::cell::OnceCell<Vec<slicer_ir::PrintEntity>>,
    },
}

/// Read-only view of a finalized layer collection passed to `FinalizationModule::run_finalization`.
///
/// Metadata (`layer_index`, `z`, `entity_count`, `tool_changes`, `z_hops`) is
/// immediately available; `ordered_entities()` may be backed by a lazy `OnceCell`
/// loader so modules that skip layers never cross the WIT boundary for unused payloads.
pub struct LayerCollectionView {
    layer_index: u32,
    z: f32,
    entity_count: u32,
    tool_changes: Vec<slicer_ir::ToolChange>,
    z_hops: Vec<slicer_ir::ZHop>,
    travel_moves: Vec<slicer_ir::TravelMove>,
    retracts: Vec<slicer_ir::TravelRetract>,
    speed_profiles: Vec<slicer_ir::EntitySpeedProfile>,
    annotations: Vec<slicer_ir::LayerAnnotation>,
    ordered_entities: OrderedEntities,
}

impl std::fmt::Debug for LayerCollectionView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LayerCollectionView")
            .field("layer_index", &self.layer_index)
            .field("z", &self.z)
            .field("entity_count", &self.entity_count)
            .field("tool_changes", &self.tool_changes)
            .field("z_hops", &self.z_hops)
            .field("travel_moves", &self.travel_moves)
            .field("retracts", &self.retracts)
            .field("speed_profiles", &self.speed_profiles)
            .field("annotations", &self.annotations)
            .field(
                "ordered_entities_loaded",
                &match &self.ordered_entities {
                    OrderedEntities::Ready(_) => true,
                    OrderedEntities::Lazy { cell, .. } => cell.get().is_some(),
                },
            )
            .finish()
    }
}

impl Clone for LayerCollectionView {
    fn clone(&self) -> Self {
        let ordered_entities = match &self.ordered_entities {
            OrderedEntities::Ready(entities) => OrderedEntities::Ready(entities.clone()),
            OrderedEntities::Lazy { loader, cell } => OrderedEntities::Lazy {
                loader: loader.clone(),
                cell: match cell.get() {
                    Some(entities) => std::cell::OnceCell::from(entities.clone()),
                    None => std::cell::OnceCell::new(),
                },
            },
        };
        Self {
            layer_index: self.layer_index,
            z: self.z,
            entity_count: self.entity_count,
            tool_changes: self.tool_changes.clone(),
            z_hops: self.z_hops.clone(),
            travel_moves: self.travel_moves.clone(),
            retracts: self.retracts.clone(),
            speed_profiles: self.speed_profiles.clone(),
            annotations: self.annotations.clone(),
            ordered_entities,
        }
    }
}

impl LayerCollectionView {
    /// Create a new LayerCollectionView wrapping a completed layer eagerly.
    #[doc(hidden)]
    pub fn new(layer: LayerCollectionIR) -> Self {
        let entity_count = layer.ordered_entities.len() as u32;
        Self {
            layer_index: layer.global_layer_index,
            z: layer.z,
            entity_count,
            tool_changes: layer.tool_changes,
            z_hops: layer.z_hops,
            travel_moves: layer.travel_moves,
            retracts: layer.retracts,
            speed_profiles: layer.speed_profiles,
            annotations: layer.annotations,
            ordered_entities: OrderedEntities::Ready(layer.ordered_entities),
        }
    }

    /// Attach the non-entity motion side tables to a lazily-built view.
    ///
    /// Used by the WASM glue after it reads the four WIT accessors eagerly;
    /// the native path goes through [`Self::new`], which fills them from the
    /// IR directly.
    #[doc(hidden)]
    pub fn with_motion_data(
        mut self,
        travel_moves: Vec<slicer_ir::TravelMove>,
        retracts: Vec<slicer_ir::TravelRetract>,
        speed_profiles: Vec<slicer_ir::EntitySpeedProfile>,
        annotations: Vec<slicer_ir::LayerAnnotation>,
    ) -> Self {
        self.travel_moves = travel_moves;
        self.retracts = retracts;
        self.speed_profiles = speed_profiles;
        self.annotations = annotations;
        self
    }

    /// Create a new LayerCollectionView whose `ordered_entities()` payload is
    /// materialized lazily on first access via `loader` and cached in a `OnceCell`.
    #[doc(hidden)]
    pub fn new_lazy<F>(
        layer_index: u32,
        z: f32,
        entity_count: u32,
        tool_changes: Vec<slicer_ir::ToolChange>,
        z_hops: Vec<slicer_ir::ZHop>,
        loader: F,
    ) -> Self
    where
        F: Fn() -> Vec<slicer_ir::PrintEntity> + 'static,
    {
        Self {
            layer_index,
            z,
            entity_count,
            tool_changes,
            z_hops,
            travel_moves: Vec::new(),
            retracts: Vec::new(),
            speed_profiles: Vec::new(),
            annotations: Vec::new(),
            ordered_entities: OrderedEntities::Lazy {
                loader: std::rc::Rc::new(loader),
                cell: std::cell::OnceCell::new(),
            },
        }
    }

    /// Returns the global layer index.
    pub fn layer_index(&self) -> u32 {
        self.layer_index
    }

    /// Returns the Z height of this layer.
    pub fn z(&self) -> f32 {
        self.z
    }

    /// Returns the number of extrusion entities in this layer.
    pub fn entity_count(&self) -> u32 {
        self.entity_count
    }

    /// Returns tool changes in this layer as (after_entity_index, from_tool, to_tool).
    pub fn tool_changes(&self) -> &[slicer_ir::ToolChange] {
        &self.tool_changes
    }

    /// Returns the ordered extrusion entities in this layer.
    pub fn ordered_entities(&self) -> &[slicer_ir::PrintEntity] {
        match &self.ordered_entities {
            OrderedEntities::Ready(entities) => entities.as_slice(),
            OrderedEntities::Lazy { loader, cell } => cell.get_or_init(|| loader()).as_slice(),
        }
    }

    /// Returns the Z hops in this layer.
    pub fn z_hops(&self) -> &[slicer_ir::ZHop] {
        &self.z_hops
    }

    /// Returns the travel moves anchored to this layer's entities.
    pub fn travel_moves(&self) -> &[slicer_ir::TravelMove] {
        &self.travel_moves
    }

    /// Returns the retract/unretract decisions anchored to this layer.
    pub fn retracts(&self) -> &[slicer_ir::TravelRetract] {
        &self.retracts
    }

    /// Returns the per-point speed profiles for this layer.
    pub fn speed_profiles(&self) -> &[slicer_ir::EntitySpeedProfile] {
        &self.speed_profiles
    }

    /// Returns the per-point speed factors for `entity_id`, if a profile row
    /// exists for it.
    pub fn speed_profile_for(&self, entity_id: u64) -> Option<&[f32]> {
        self.speed_profiles
            .iter()
            .find(|profile| profile.entity_id == entity_id)
            .map(|profile| profile.factors.as_slice())
    }

    /// Returns the layer annotations anchored to this layer.
    pub fn annotations(&self) -> &[slicer_ir::LayerAnnotation] {
        &self.annotations
    }
}

// ---------------------------------------------------------------------------
// FinalizationOutputBuilder — output builder for the finalization stage.
//
// Per docs/03_wit_and_manifest.md (world-finalization.wit):
//   resource finalization-output-builder {
//       push-entity-to-layer: func(layer-index, path, region-key) -> result<_, string>;
//       insert-synthetic-layer: func(z, paths) -> result<_, string>;
//   }
//
// Packet-40 extension: four new methods (`push_entity_with_priority`,
// `modify_entity`, `sort_layer_by`, `insert_synthetic_layer_after`) plus the
// merge applier `apply_to` that drives the full host-side merge sequence.
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Step-2 types: EntityMutation, SortKey, SyntheticLayerData
// These are the locked variant lists from packet 41. Step 3 will wire them
// into FinalizationOutputBuilder's API; for now they just need to exist and
// compile so that the SDK test file can import them.
// ---------------------------------------------------------------------------

/// A discrete mutation to apply to a `PrintEntity` during finalization merge.
#[derive(Debug, Clone)]
pub enum EntityMutation {
    /// Set the path-level speed factor for an entity.
    SetSpeedFactor(f32),
    /// Set the flow factor for every point on an entity's path.
    SetFlowFactor(f32),
    /// Replace all points on an entity's path (packet 191).
    SetPathPoints(Vec<Point3WithWidth>),
    /// Replace points on an entity's path with a Z-contouring subdivision
    /// (ADR-0081). Unlike [`EntityMutation::SetPathPoints`], this is legal on
    /// order-locked entities when the XY polyline is preserved (every new
    /// point within 1e-3 mm of an original segment and the endpoints match).
    SetContouredPathPoints(Vec<Point3WithWidth>),
    /// Set a per-point speed factor carrier for an entity (packet 189).
    ///
    /// The payload length must equal the target entity's point count; the
    /// applier rejects a mismatch atomically. Upsert semantics (ADR-0052):
    /// a repeat mutation for the same `entity_id` REPLACES the existing
    /// `EntitySpeedProfile` row rather than appending a second one.
    SetPointSpeedFactors(Vec<f32>),
}

/// Ordering key for sorting entities within a layer during finalization.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    /// Sort by priority first, then by entity id (stable tiebreak).
    ByPriorityAndEntityId,
    /// Sort by entity id only.
    ByEntityId,
    /// Sort by object id, then by priority within the same object.
    /// Resolves the per-entity object id via `PrintEntity.region_key.object_id`
    /// (PrintEntity carries no direct `object_id` field).
    ByObjectIdThenPriority,
}

/// A fully-formed synthetic layer ready to be inserted into the layer collection.
#[derive(Debug, Clone)]
pub struct SyntheticLayerData {
    /// Z coordinate of the synthetic layer (same unit system as the rest of the IR).
    pub z: f32,
    /// Extrusion paths that make up this synthetic layer.
    pub paths: Vec<ExtrusionPath3D>,
}

// Internal operation log — deferred until apply_to() is called.

/// A pending mutation recorded by the builder and applied in `apply_to`.
#[derive(Debug)]
pub enum MergeOp {
    /// Mutate a single entity by id.
    ModifyEntity {
        /// Layer index where the target entity lives.
        layer: u32,
        /// Stable entity identifier within that layer.
        entity_id: u64,
        /// Mutation to apply to the matched entity.
        mutation: EntityMutation,
    },
    /// Sort an entire layer's entity vec by a named key.
    SortLayer {
        /// Layer index whose entities are to be reordered.
        layer: u32,
        /// Sort key applied via stable sort.
        key: SortKey,
    },
    /// Insert a synthetic layer after `idx` in the outer Vec.
    InsertSynthLayer {
        /// Insert the synthetic layer immediately after this layer index.
        idx: u32,
        /// Minimal payload (`z` plus extrusion paths) used to construct the new layer.
        data: SyntheticLayerData,
    },
    /// Insert a new entity at a specific positional index within an existing layer.
    ///
    /// Entities at indices >= `position` shift right by 1. All positional
    /// after_entity_index references (ToolChange, ZHop, TravelRetract) with
    /// `after_entity_index >= position` are incremented by 1. Bounds-checked
    /// at apply_to time; out-of-bounds `position` returns Err atomically.
    InsertEntityAt {
        /// Global layer index of the target layer.
        layer: u32,
        /// Index at which to insert the new entity (0 = prepend).
        position: u32,
        /// Extrusion path for the new entity.
        path: ExtrusionPath3D,
        /// Tool/extruder selector for the new entity (explicit since the split).
        tool_index: u32,
        /// Region key for the new entity (pure identity).
        region_key: RegionKey,
    },
    /// Reorder all entities in a layer according to a permutation.
    ///
    /// `items[k] = (old_index, reversed)` means the entity originally at `old_index`
    /// moves to position `k`. The items must form a valid permutation of `0..N`
    /// where `N == ordered_entities.len()`. After reordering, all positional
    /// after_entity_index references are remapped through the inverse permutation.
    /// Validated atomically at apply_to time.
    SetEntityOrder {
        /// Global layer index of the target layer.
        layer: u32,
        /// Permutation: items[new_position] = (original_position, reversed).
        items: Vec<(u32, bool)>,
    },
}

/// Chronological resolve of a recorded (pre-insert) layer address by identity.
///
/// A guest records `layer`/`idx` fields as `global_layer_index` identities
/// against the layer view it was handed, so a recorded index addresses the row
/// it named before any synthetic insert. Each `InsertSynthLayer` shifts the
/// rows after its predecessor up by one, so `resolve` folds the recorded
/// predecessor identities in chronological order: an insert after predecessor
/// identity `p` moves a target currently at identity `cur` up by one exactly
/// when `cur > p`. This is a fold, not a count — the count form double-counts
/// as soon as two inserts precede one recorded identity, because a later
/// insert shifts the earlier insert's row too. Storing identities rather than
/// vec positions is what makes gapped and shared-index streams resolve
/// correctly: position and identity coincide only on dense streams.
#[derive(Debug, Default)]
pub(crate) struct RecordedLayerAddress {
    /// Predecessor `global_layer_index` identities of the synthetic rows
    /// applied so far, in order.
    inserted: Vec<u32>,
}

impl RecordedLayerAddress {
    /// Record that a synthetic row was inserted after the row with
    /// `global_layer_index == predecessor_identity`.
    pub(crate) fn note_insert(&mut self, predecessor_identity: u32) {
        self.inserted.push(predecessor_identity);
    }

    /// Resolve a recorded pre-insert identity to the row's current identity.
    /// Returns `None` when a chronological shift would overflow `u32`; callers
    /// treat that exactly like an unknown identity rather than wrapping to zero.
    pub(crate) fn resolve(&self, recorded: u32) -> Option<u32> {
        let mut cur = recorded;
        for &p in &self.inserted {
            if cur > p {
                cur = cur.checked_add(1)?;
            }
        }
        Some(cur)
    }
}

/// Priority-aware entity push record (Packet-40).
struct PriorityPush {
    layer_index: u32,
    path: ExtrusionPath3D,
    /// Tool/extruder selector for the pushed entity (explicit since the split).
    tool_index: u32,
    region_key: RegionKey,
    priority: u32,
}

/// Output builder for the finalization stage (Packet-40 extended form).
pub struct FinalizationOutputBuilder {
    /// Legacy pushes — backcompat accessor `entity_pushes()` returns this slice.
    entity_pushes: Vec<(u32, ExtrusionPath3D, RegionKey)>,
    /// Synthetic layer fragments from the old WIT-level `insert_synthetic_layer`.
    synthetic_layers: Vec<(f32, Vec<ExtrusionPath3D>)>,
    /// Priority-aware pushes from `push_entity_with_priority`.
    priority_pushes: Vec<PriorityPush>,
    /// Deferred operations applied by `apply_to`.
    merge_ops: Vec<MergeOp>,
    /// Per-layer annotations (raw GCode / comments) to splice into the emitted output.
    annotations: Vec<(u32, LayerAnnotation)>,
    /// Mid-path point annotations keyed by layer, entity id and point index,
    /// in push order.
    point_annotations: Vec<(u32, slicer_ir::EntityPointAnnotation)>,
    /// Layer indices already permuted via `set_entity_order` within this builder's
    /// lifetime. Enforces the packet-58 locked invariant "single permutation per
    /// layer per `run_finalization` invocation".
    permuted_layers: std::collections::HashSet<u32>,
    /// Host-backed per-region config resolver (ADR-0081). `None` until a
    /// host/macro attaches one; `config_for_region` then answers `None`.
    region_config_resolver: Option<Box<dyn Fn(&RegionKey) -> Option<ConfigView>>>,
}

/// Which `MergeOp` arm a [`FinalizationApplyError::LayerNotFound`] belongs to.
///
/// The two arms spell their layer-not-found message differently
/// (`insert_entity_at: layer N not found` vs `set_entity_order: layer N not
/// found`), so the op travels with the error and `Display` prints the arm's
/// own spelling — the distinction the untyped message already made is
/// preserved rather than collapsed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyOp {
    /// The `MergeOp::InsertEntityAt` arm.
    InsertEntityAt,
    /// The `MergeOp::SetEntityOrder` arm.
    SetEntityOrder,
}

impl std::fmt::Display for ApplyOp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApplyOp::InsertEntityAt => write!(f, "insert_entity_at"),
            ApplyOp::SetEntityOrder => write!(f, "set_entity_order"),
        }
    }
}

/// A typed failure of [`FinalizationOutputBuilder::apply_to`].
///
/// Each variant carries the fields its message interpolates, and `Display`
/// reproduces the wording the untyped string errors returned, so no
/// operator-visible text moves when the host seams format the error
/// (`finalization merge failed: {error}`). Three variants exist because
/// their failure reaches the caller without a formatted error of their
/// own: [`LockedEntityBlockViolation`](Self::LockedEntityBlockViolation)
/// (from `validate_locked_entity_order`),
/// [`AnnotationUnknownLayer`](Self::AnnotationUnknownLayer) (the annotation
/// merge's `ok_or`) and [`OrderLockRemap`](Self::OrderLockRemap) (the
/// `?` on `crate::order_lock::remap_order_locks_to_global`, whose message is
/// held verbatim because that helper owns tag validity).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FinalizationApplyError {
    /// `ModifyEntity` targeted an entity_id that is not in the layer.
    EntityNotFound {
        /// Global layer index of the target layer.
        layer: u32,
        /// The entity_id that was not found.
        entity_id: u64,
    },
    /// `SetPointSpeedFactors` payload length differs from the target
    /// entity's point count (ADR-0052: `factors.len()` MUST equal
    /// `path.points.len()`).
    PointCountMismatch {
        /// Global layer index of the target layer.
        layer: u32,
        /// The entity_id whose profile was rejected.
        entity_id: u64,
        /// The entity's point count — the length the payload must have.
        expected: usize,
        /// The payload length that was supplied.
        actual: usize,
    },
    /// `SetPathPoints` was given an empty point list.
    EmptyPathPoints {
        /// Global layer index of the target layer.
        layer: u32,
        /// The entity_id whose points were rejected.
        entity_id: u64,
    },
    /// `SetPathPoints` would leave a loop-role path unclosed.
    UnclosedLoop {
        /// Global layer index of the target layer.
        layer: u32,
        /// The entity_id whose loop was rejected.
        entity_id: u64,
    },
    /// `SetPathPoints` tried to change the geometry of an order-locked entity.
    LockedEntityGeometry {
        /// The entity_id whose locked geometry was targeted.
        entity_id: u64,
    },
    /// `SetContouredPathPoints` supplied points that leave the original XY
    /// polyline (or the wrong number of points) (ADR-0081).
    ContouredGeometryChanged {
        /// Global layer index of the target layer.
        layer: u32,
        /// The entity_id whose contour edit was rejected.
        entity_id: u64,
    },
    /// A `SortLayer` split or reordered a block of entities sharing an
    /// order-lock tag (ADR-0062: locked blocks stay contiguous and ordered).
    LockedEntityBlockViolation {
        /// The order-lock tag whose block was violated.
        tag: u64,
    },
    /// `InsertSynthLayer` targeted an index outside the layer vec.
    SyntheticLayerOutOfBounds {
        /// The requested insertion index.
        index: u32,
        /// The layer vec's length at apply time.
        layer_count: u32,
    },
    /// `renumber_rows_for_insert` would overflow a `global_layer_index`.
    LayerRowIndexOverflow {
        /// The index that cannot be incremented.
        global_layer_index: u32,
    },
    /// `InsertSynthLayer` would overflow the `u64` synthetic entity-id space.
    SyntheticEntityIdOverflow {
        /// The entity id that cannot be incremented.
        entity_id: u64,
    },
    /// The row at the insert position already shares its predecessor's
    /// `global_layer_index` (AC-17 shared-pair guard).
    SharedPairCollision {
        /// The shared `global_layer_index` value.
        global_layer_index: u32,
    },
    /// An op targeted a layer index that does not exist; `op` carries which
    /// arm's spelling the message uses.
    LayerNotFound {
        /// The layer index that was not found.
        layer: u32,
        /// Which op arm reported the miss.
        op: ApplyOp,
    },
    /// `InsertEntityAt` targeted a position beyond the layer's entity count.
    PositionOutOfBounds {
        /// Global layer index of the target layer.
        layer: u32,
        /// The requested insertion position.
        position: u32,
        /// The layer's entity count at apply time.
        entity_count: u32,
    },
    /// A `SetEntityOrder` permutation's length differs from the entity count.
    PermutationLengthMismatch {
        /// The entity count the permutation must have.
        expected: usize,
        /// The permutation length that was supplied.
        actual: usize,
    },
    /// A `SetEntityOrder` permutation index is outside `0..entity_count`.
    PermutationIndexOutOfRange {
        /// The out-of-range index.
        index: u32,
        /// The layer's entity count at apply time.
        entity_count: u32,
    },
    /// A `SetEntityOrder` permutation repeats an index.
    PermutationDuplicateIndex {
        /// The duplicated index.
        index: u32,
    },
    /// A recorded annotation targets a layer index that does not exist.
    AnnotationUnknownLayer {
        /// The layer index the annotation was keyed by.
        layer_index: u32,
    },
    /// A recorded point annotation targets an entity id that is not in the
    /// resolved target layer.
    PointAnnotationUnknownEntity {
        /// The layer index the point annotation was keyed by.
        layer: u32,
        /// The entity_id that was not found.
        entity_id: u64,
    },
    /// `remap_order_locks_to_global` rejected a tag; the message is held
    /// verbatim because that helper owns tag validity.
    OrderLockRemap(String),
}

impl std::fmt::Display for FinalizationApplyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EntityNotFound { layer, entity_id } => write!(
                f,
                "modify_entity: entity_id {entity_id} not found in layer {layer}"
            ),
            Self::PointCountMismatch {
                layer,
                entity_id,
                expected,
                actual,
            } => write!(
                f,
                "modify_entity: SetPointSpeedFactors length mismatch for entity_id {entity_id} \
                 in layer {layer}: got {actual} factors but the entity has {expected} points"
            ),
            Self::EmptyPathPoints { layer, entity_id } => write!(
                f,
                "modify_entity: SetPathPoints cannot use an empty point list for entity_id \
                 {entity_id} in layer {layer}"
            ),
            Self::UnclosedLoop { layer, entity_id } => write!(
                f,
                "modify_entity: SetPathPoints rejected an unclosed loop for entity_id \
                 {entity_id} in layer {layer}: a wall mutator dropped the closing repeat"
            ),
            Self::LockedEntityGeometry { entity_id } => write!(
                f,
                "modify_entity: locked entity_id {entity_id} geometry cannot change"
            ),
            Self::ContouredGeometryChanged { layer, entity_id } => write!(
                f,
                "modify_entity: SetContouredPathPoints rejected entity_id {entity_id} in layer \
                 {layer}: contour edit must stay within the original XY polyline"
            ),
            Self::LockedEntityBlockViolation { tag } => {
                write!(f, "locked entity block {tag} was split or reordered")
            }
            Self::SyntheticLayerOutOfBounds { index, layer_count } => write!(
                f,
                "insert_synthetic_layer: synthetic layer insert idx {index} out of bounds \
                 (layers.len() = {layer_count})"
            ),
            Self::LayerRowIndexOverflow { global_layer_index } => write!(
                f,
                "insert_synthetic_layer: layer row global_layer_index {global_layer_index} \
                 would overflow u32 when shifted for an insert"
            ),
            Self::SyntheticEntityIdOverflow { entity_id } => write!(
                f,
                "insert_synthetic_layer: synthetic entity id {entity_id} would overflow u64"
            ),
            Self::SharedPairCollision { global_layer_index } => write!(
                f,
                "insert_synthetic_layer: row at insert position already shares \
                 global_layer_index {global_layer_index} with its predecessor"
            ),
            Self::LayerNotFound { layer, op } => write!(f, "{op}: layer {layer} not found"),
            Self::PositionOutOfBounds {
                position,
                entity_count,
                ..
            } => write!(
                f,
                "position {position} out of bounds; layer has {entity_count} entities"
            ),
            Self::PermutationLengthMismatch { expected, actual } => write!(
                f,
                "invalid permutation: expected {expected} items, got {actual}"
            ),
            Self::PermutationIndexOutOfRange {
                index,
                entity_count,
            } => write!(
                f,
                "invalid permutation: index {index} out of range (layer has {entity_count} \
                 entities)"
            ),
            Self::PermutationDuplicateIndex { index } => write!(
                f,
                "invalid permutation: index {index} appears more than once"
            ),
            Self::AnnotationUnknownLayer { layer_index } => {
                write!(f, "annotation references unknown layer {layer_index}")
            }
            Self::PointAnnotationUnknownEntity { layer, entity_id } => write!(
                f,
                "point annotation references unknown entity {entity_id} in layer {layer}"
            ),
            Self::OrderLockRemap(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for FinalizationApplyError {}

/// Tolerance (mm) for checking that a contoured point stays on the original
/// XY polyline and that endpoints match (ADR-0081).
const CONTOUR_XY_TOLERANCE_MM: f32 = 1.0e-3;

/// Verify a `SetContouredPathPoints` replacement only subdivides / modulates
/// the original XY polyline: every new point lies within 1e-3 mm of an
/// original segment, and the first/last points match the original endpoints.
fn contour_preserves_polyline(
    original: &[Point3WithWidth],
    replacement: &[Point3WithWidth],
) -> bool {
    if original.is_empty() || replacement.len() < 2 {
        return false;
    }
    let tol_sq = CONTOUR_XY_TOLERANCE_MM * CONTOUR_XY_TOLERANCE_MM;
    let point_segment_dist_sq = |px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32| -> f32 {
        let dx = bx - ax;
        let dy = by - ay;
        let len_sq = dx * dx + dy * dy;
        let t = if len_sq > 0.0 {
            (((px - ax) * dx + (py - ay) * dy) / len_sq).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let cx = ax + dx * t;
        let cy = ay + dy * t;
        (px - cx) * (px - cx) + (py - cy) * (py - cy)
    };
    for p in replacement {
        let mut best = f32::INFINITY;
        if original.len() == 1 {
            let o = &original[0];
            best = (p.x - o.x) * (p.x - o.x) + (p.y - o.y) * (p.y - o.y);
        } else {
            for pair in original.windows(2) {
                let d = point_segment_dist_sq(p.x, p.y, pair[0].x, pair[0].y, pair[1].x, pair[1].y);
                if d < best {
                    best = d;
                }
            }
        }
        if best > tol_sq {
            return false;
        }
    }
    let first_orig = original.first().expect("non-empty original");
    let last_orig = original.last().expect("non-empty original");
    let first_new = replacement.first().expect("non-empty replacement");
    let last_new = replacement.last().expect("non-empty replacement");
    let endpoint = |a: &Point3WithWidth, b: &Point3WithWidth| {
        (a.x - b.x) * (a.x - b.x) + (a.y - b.y) * (a.y - b.y) <= tol_sq
    };
    endpoint(first_new, first_orig) && endpoint(last_new, last_orig)
}

fn validate_locked_entity_order(
    before: &[PrintEntity],
    after: &[PrintEntity],
) -> Result<(), FinalizationApplyError> {
    for start in 0..before.len() {
        let Some(tag) = before[start].path.order_lock else {
            continue;
        };
        if start > 0 && before[start - 1].path.order_lock == Some(tag) {
            continue;
        }
        let end = (start + 1..=before.len())
            .find(|&i| i == before.len() || before[i].path.order_lock != Some(tag))
            .unwrap_or(before.len());
        let ids: Vec<u64> = before[start..end].iter().map(|e| e.entity_id).collect();
        let positions: Vec<usize> = after
            .iter()
            .enumerate()
            .filter_map(|(i, e)| ids.contains(&e.entity_id).then_some(i))
            .collect();
        if positions.len() != ids.len()
            || !positions.windows(2).all(|w| w[1] == w[0] + 1)
            || !positions
                .iter()
                .enumerate()
                .all(|(i, &p)| after[p].entity_id == ids[i])
        {
            return Err(FinalizationApplyError::LockedEntityBlockViolation { tag });
        }
    }
    Ok(())
}

impl FinalizationOutputBuilder {
    /// Create a new FinalizationOutputBuilder.
    pub fn new() -> Self {
        Self {
            entity_pushes: Vec::new(),
            synthetic_layers: Vec::new(),
            priority_pushes: Vec::new(),
            merge_ops: Vec::new(),
            annotations: Vec::new(),
            point_annotations: Vec::new(),
            permuted_layers: std::collections::HashSet::new(),
            region_config_resolver: None,
        }
    }

    /// Attach a host-backed per-region config resolver (ADR-0081).
    #[doc(hidden)]
    pub fn with_region_config_resolver<F>(mut self, resolver: F) -> Self
    where
        F: Fn(&RegionKey) -> Option<ConfigView> + 'static,
    {
        self.region_config_resolver = Some(Box::new(resolver));
        self
    }

    /// Resolve the calling module's declared-read config view for the region
    /// identified by `key`, or `None` when unavailable (ADR-0081).
    #[must_use]
    pub fn config_for_region(&self, key: &RegionKey) -> Option<ConfigView> {
        self.region_config_resolver.as_ref().and_then(|f| f(key))
    }

    /// Append an extrusion path to an existing layer (legacy alias; priority = 0).
    ///
    /// This is preserved for backcompat. It delegates to `push_entity_with_priority`
    /// with priority = 0, which sorts to the front (lowest value = highest urgency).
    #[inline]
    pub fn push_entity_to_layer(
        &mut self,
        layer_index: u32,
        path: ExtrusionPath3D,
        tool_index: u32,
        region_key: RegionKey,
    ) -> Result<(), String> {
        // Keep the legacy slice intact so `entity_pushes()` callers remain correct.
        self.entity_pushes
            .push((layer_index, path.clone(), region_key.clone()));
        // Also record as a priority push so apply_to can include it in the merge.
        self.priority_pushes.push(PriorityPush {
            layer_index,
            path,
            tool_index,
            region_key,
            priority: 0,
        });
        Ok(())
    }

    /// Append an extrusion path to an existing layer with an explicit merge priority.
    ///
    /// Lower `priority` values sort earlier in the merged layer; equal priorities
    /// preserve insertion order (stable sort).
    ///
    /// Records to BOTH `entity_pushes` (legacy 3-tuple, for `entity_pushes()` backcompat)
    /// and `priority_pushes` (priority-aware record, for `apply_to`).
    pub fn push_entity_with_priority(
        &mut self,
        layer_index: u32,
        path: ExtrusionPath3D,
        tool_index: u32,
        region_key: RegionKey,
        priority: u32,
    ) -> Result<(), String> {
        // Mirror into the legacy slice so `entity_pushes()` returns ALL pushes.
        self.entity_pushes
            .push((layer_index, path.clone(), region_key.clone()));
        self.priority_pushes.push(PriorityPush {
            layer_index,
            path,
            tool_index,
            region_key,
            priority,
        });
        Ok(())
    }

    /// Record a discrete mutation to apply to a single `PrintEntity` (identified
    /// by `entity_id`) in `layer_index`.  The mutation is deferred and applied by
    /// `apply_to`; if the entity is not found at that time an error is returned.
    pub fn modify_entity(
        &mut self,
        layer_index: u32,
        entity_id: u64,
        mutation: EntityMutation,
    ) -> Result<(), String> {
        self.merge_ops.push(MergeOp::ModifyEntity {
            layer: layer_index,
            entity_id,
            mutation,
        });
        Ok(())
    }

    /// Record a sort key for an entire layer's entity vec.
    ///
    /// The layer is stable-sorted ascending by the named key during `apply_to`.
    pub fn sort_layer_by(&mut self, layer_index: u32, key: SortKey) -> Result<(), String> {
        self.merge_ops.push(MergeOp::SortLayer {
            layer: layer_index,
            key,
        });
        Ok(())
    }

    /// Record the insertion of a synthetic layer immediately after position `idx`
    /// in the outer `Vec<LayerCollectionIR>`.  Bounds checking is deferred to
    /// `apply_to`; the `LayerCollectionIR` is constructed from `data` at apply time.
    pub fn insert_synthetic_layer_after(
        &mut self,
        idx: u32,
        data: SyntheticLayerData,
    ) -> Result<(), String> {
        self.merge_ops.push(MergeOp::InsertSynthLayer { idx, data });
        Ok(())
    }

    /// Insert a new synthetic layer at an arbitrary Z (legacy WIT method).
    pub fn insert_synthetic_layer(
        &mut self,
        z: f32,
        paths: Vec<ExtrusionPath3D>,
    ) -> Result<(), String> {
        self.synthetic_layers.push((z, paths));
        Ok(())
    }

    /// Insert a new entity at a specific positional index within an existing layer.
    ///
    /// Records the operation as a deferred `MergeOp::InsertEntityAt`. Bounds
    /// validation (`position <= ordered_entities.len()`) and index-remap of
    /// ToolChange/ZHop/TravelRetract references are performed by `apply_to`.
    pub fn insert_entity_at(
        &mut self,
        layer_index: u32,
        position: u32,
        path: ExtrusionPath3D,
        tool_index: u32,
        region_key: RegionKey,
    ) -> Result<(), String> {
        self.merge_ops.push(MergeOp::InsertEntityAt {
            layer: layer_index,
            position,
            path,
            tool_index,
            region_key,
        });
        Ok(())
    }

    /// Return the staged ordered entities for `layer_index`, reflecting every
    /// push / insert / permutation recorded so far against the supplied
    /// `initial` layer set.
    ///
    /// This is the read-back side of the packet-58 locked invariant
    /// "`get-ordered-entities` reflects staged state". The method simulates
    /// the builder's recorded actions against the initial layer's
    /// `ordered_entities` without mutating either the builder or the layer:
    ///
    /// 1. `push_entity_*` calls are appended in record order (priority sorting
    ///    is intentionally NOT simulated — that is `apply_to`'s job).
    /// 2. `insert_entity_at` insertions are applied at the recorded position
    ///    (clamped to the current staged length).
    /// 3. `set_entity_order` permutations are applied when well-formed;
    ///    malformed proposals are skipped (they will fail at `apply_to` time).
    /// 4. Synthetic entities receive unique `entity_id` values monotonically
    ///    above the max id in the initial layer.
    pub fn get_ordered_entities(
        &self,
        layer_index: u32,
        initial: &[LayerCollectionIR],
    ) -> Vec<slicer_ir::PrintEntity> {
        let mut staged = initial
            .iter()
            .find(|l| l.global_layer_index == layer_index)
            .map(|l| l.ordered_entities.clone())
            .unwrap_or_default();

        let mut next_id: u64 = staged.iter().map(|e| e.entity_id).max().unwrap_or(0) + 1;

        let make_entity = |id: u64,
                           path: &ExtrusionPath3D,
                           tool_index: u32,
                           region_key: &RegionKey|
         -> slicer_ir::PrintEntity {
            slicer_ir::PrintEntity {
                entity_id: id,
                path: path.clone(),
                role: path.role.clone(),
                // Tool is an explicit selector; region_id stays a pure identity.
                tool_index,
                region_key: region_key.clone(),
                topo_order: 0,
            }
        };

        // 1. Replay pushes (push_entity_to_layer / push_entity_with_priority).
        //    `priority_pushes` mirrors every push and carries the explicit
        //    tool_index, so iterating it covers both methods in insertion order.
        for push in &self.priority_pushes {
            if push.layer_index == layer_index {
                staged.push(make_entity(
                    next_id,
                    &push.path,
                    push.tool_index,
                    &push.region_key,
                ));
                next_id += 1;
            }
        }

        // 2. Replay deferred merge_ops in record order.
        for op in &self.merge_ops {
            match op {
                MergeOp::InsertEntityAt {
                    layer,
                    position,
                    path,
                    tool_index,
                    region_key,
                } if *layer == layer_index => {
                    let pos = (*position as usize).min(staged.len());
                    staged.insert(pos, make_entity(next_id, path, *tool_index, region_key));
                    next_id += 1;
                }
                MergeOp::SetEntityOrder { layer, items } if *layer == layer_index => {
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

        staged
    }

    /// Reorder all entities in a layer according to a permutation.
    ///
    /// Records the operation as a deferred `MergeOp::SetEntityOrder`. Permutation
    /// validation and index-remap of ToolChange/ZHop/TravelRetract references are
    /// performed by `apply_to`. Returns `Err` if this layer has already been
    /// permuted within this builder's lifetime (packet-58 locked invariant:
    /// single permutation per layer per `run_finalization` invocation).
    pub fn set_entity_order(
        &mut self,
        layer_index: u32,
        items: Vec<(u32, bool)>,
    ) -> Result<(), String> {
        if !self.permuted_layers.insert(layer_index) {
            return Err(format!(
                "set_entity_order called twice for layer {layer_index} within one run-finalization"
            ));
        }
        self.merge_ops.push(MergeOp::SetEntityOrder {
            layer: layer_index,
            items,
        });
        Ok(())
    }

    /// Push a layer annotation (comment or raw GCode line).
    pub fn push_annotation(
        &mut self,
        layer_index: u32,
        annotation: LayerAnnotation,
    ) -> Result<(), String> {
        self.annotations.push((layer_index, annotation));
        Ok(())
    }

    /// Push a mid-path annotation anchored to `(entity_id, point_index)` on
    /// `layer_index` (ADR-0080).
    ///
    /// Layer and entity validation happen in [`Self::apply_to`], matching
    /// [`Self::push_annotation`]: an unknown layer yields
    /// [`FinalizationApplyError::AnnotationUnknownLayer`] and an unknown
    /// entity yields [`FinalizationApplyError::PointAnnotationUnknownEntity`].
    /// Annotations accumulate in push order.
    pub fn push_point_annotation(
        &mut self,
        layer_index: u32,
        entity_id: u64,
        point_index: u32,
        kind: LayerAnnotationKind,
    ) -> Result<(), String> {
        self.point_annotations.push((
            layer_index,
            slicer_ir::EntityPointAnnotation {
                entity_id,
                point_index,
                kind,
            },
        ));
        Ok(())
    }

    /// Get all recorded point annotations (for testing / WIT drain-back).
    #[doc(hidden)]
    pub fn point_annotations(&self) -> &[(u32, slicer_ir::EntityPointAnnotation)] {
        &self.point_annotations
    }

    /// Push a fan speed command as a raw GCode annotation.
    ///
    /// `value` 0 emits `M107`; any other value emits `M106 S{value}`.
    pub fn push_fan_speed(&mut self, layer_index: u32, value: u8) -> Result<(), String> {
        let text = if value == 0 {
            "M107".to_string()
        } else {
            format!("M106 S{}", value)
        };
        self.annotations.push((
            layer_index,
            LayerAnnotation {
                after_entity_index: 0,
                kind: LayerAnnotationKind::Raw(text),
            },
        ));
        Ok(())
    }

    /// Get all entity pushes (for testing / wit_host backcompat).
    ///
    /// Returns ALL pushes regardless of which recording method was used
    /// (`push_entity_to_layer` or `push_entity_with_priority`).  The priority
    /// field is an internal detail and is not exposed here.  Use `apply_to` for
    /// the authoritative priority-sorted merged result.
    #[doc(hidden)]
    pub fn entity_pushes(&self) -> &[(u32, ExtrusionPath3D, RegionKey)] {
        &self.entity_pushes
    }

    /// Get all synthetic layers (for testing).
    #[doc(hidden)]
    pub fn synthetic_layers(&self) -> &[(f32, Vec<ExtrusionPath3D>)] {
        &self.synthetic_layers
    }

    /// Get all annotations (for testing).
    #[doc(hidden)]
    pub fn annotations(&self) -> &[(u32, LayerAnnotation)] {
        &self.annotations
    }

    /// Get all priority-aware pushes as flat tuples
    /// `(layer_index, path, tool_index, region_key, priority)`.
    ///
    /// Includes ALL pushes regardless of recording method: `push_entity_to_layer` records
    /// at priority=0, `push_entity_with_priority` records at the given priority.
    /// Used by the slicer-macros drain-back loop to relay pushes across the WIT boundary
    /// with their correct tool index and priorities.
    #[doc(hidden)]
    pub fn priority_pushes(
        &self,
    ) -> impl Iterator<Item = (u32, &ExtrusionPath3D, u32, &RegionKey, u32)> {
        self.priority_pushes.iter().map(|p| {
            (
                p.layer_index,
                &p.path,
                p.tool_index,
                &p.region_key,
                p.priority,
            )
        })
    }

    /// Get all recorded merge operations (for drain-back in slicer-macros Step 5).
    ///
    /// Returns an iterator over all deferred `MergeOp` records in record order.
    /// The macro drain-back loop (Step 5) iterates over this to relay operations
    /// across the WIT boundary.
    #[doc(hidden)]
    pub fn merge_ops(&self) -> impl Iterator<Item = &MergeOp> {
        self.merge_ops.iter()
    }

    // -----------------------------------------------------------------------
    // apply_to — full host-side merge sequence
    // -----------------------------------------------------------------------

    /// Apply all recorded pushes and deferred operations to `layers`.
    ///
    /// Order of operations (matches packet-40 spec):
    /// 1. Append priority-aware entity pushes per layer, stamp entity_ids.
    /// 2. Stable-sort each modified layer by (effective_priority, original_index).
    /// 3. Apply the recorded `MergeOp`s in record order — `ModifyEntity`,
    ///    `SortLayer`, `InsertSynthLayer`, `InsertEntityAt` and `SetEntityOrder`
    ///    interleave exactly as the guest recorded them.
    ///
    /// Recorded-index rule: a `layer`/`idx` field is a pre-insert address — the
    /// guest recorded it against the layer view it was handed — so every arm
    /// resolves it through the inserts applied so far (`RecordedLayerAddress`)
    /// before looking a row up, and an `InsertSynthLayer` renumbers every
    /// subsequent row (`slicer_ir::layer_index::renumber_rows_for_insert`) so
    /// shifted row and entity-key identities move together without wrapping.
    /// Unknown or overflowing recorded identities use the arm's typed not-found
    /// error; `SortLayer` alone retains its pre-existing zero-mutation no-op.
    ///
    /// Failures are typed ([`FinalizationApplyError`]); each variant belongs to
    /// the op that produces it:
    /// - `ModifyEntity` → [`EntityNotFound`](FinalizationApplyError::EntityNotFound),
    ///   [`PointCountMismatch`](FinalizationApplyError::PointCountMismatch),
    ///   [`EmptyPathPoints`](FinalizationApplyError::EmptyPathPoints),
    ///   [`UnclosedLoop`](FinalizationApplyError::UnclosedLoop),
    ///   [`LockedEntityGeometry`](FinalizationApplyError::LockedEntityGeometry)
    /// - `SortLayer` →
    ///   [`LockedEntityBlockViolation`](FinalizationApplyError::LockedEntityBlockViolation)
    /// - `InsertSynthLayer` →
    ///   [`SyntheticLayerOutOfBounds`](FinalizationApplyError::SyntheticLayerOutOfBounds),
    ///   [`LayerRowIndexOverflow`](FinalizationApplyError::LayerRowIndexOverflow),
    ///   [`SharedPairCollision`](FinalizationApplyError::SharedPairCollision),
    ///   [`SyntheticEntityIdOverflow`](FinalizationApplyError::SyntheticEntityIdOverflow)
    /// - `InsertEntityAt` → [`LayerNotFound`](FinalizationApplyError::LayerNotFound)
    ///   with [`ApplyOp::InsertEntityAt`],
    ///   [`PositionOutOfBounds`](FinalizationApplyError::PositionOutOfBounds)
    /// - `SetEntityOrder` → [`LayerNotFound`](FinalizationApplyError::LayerNotFound)
    ///   with [`ApplyOp::SetEntityOrder`],
    ///   [`PermutationLengthMismatch`](FinalizationApplyError::PermutationLengthMismatch),
    ///   [`PermutationIndexOutOfRange`](FinalizationApplyError::PermutationIndexOutOfRange),
    ///   [`PermutationDuplicateIndex`](FinalizationApplyError::PermutationDuplicateIndex)
    /// - the annotation merge →
    ///   [`AnnotationUnknownLayer`](FinalizationApplyError::AnnotationUnknownLayer)
    /// - the order-lock remap → [`OrderLockRemap`](FinalizationApplyError::OrderLockRemap)
    pub fn apply_to(
        self,
        layers: &mut Vec<LayerCollectionIR>,
    ) -> Result<(), FinalizationApplyError> {
        // ---- Phase 1 & 2: push entities + priority sort per layer ----------
        //
        // We operate on each layer that has at least one priority_push.
        // (Legacy entity_pushes are ALSO in priority_pushes with priority=0.)
        // To avoid double-applying, entity_pushes is not iterated again here.

        // Group pushes by layer_index.
        // We need them ordered as (layer_index, original_insertion_index) so
        // that stable sort tiebreaks by insertion order.
        for push in &self.priority_pushes {
            // Find the target layer by global_layer_index.
            let layer = layers
                .iter_mut()
                .find(|l| l.global_layer_index == push.layer_index);
            let layer = match layer {
                Some(l) => l,
                None => continue, // layer not found → skip silently (matches dispatch.rs behaviour)
            };

            // Compute next entity_id = max existing + 1, or 1 if empty.
            let next_id = layer
                .ordered_entities
                .iter()
                .map(|e| e.entity_id)
                .max()
                .map(|m| m + 1)
                .unwrap_or(1);

            let role = push.path.role.clone();
            let new_entity = PrintEntity {
                entity_id: next_id,
                path: push.path.clone(),
                role,
                tool_index: push.tool_index,
                region_key: push.region_key.clone(),
                topo_order: layer.ordered_entities.len() as u32,
            };
            layer.ordered_entities.push(new_entity);
        }

        // Phase 2: stable-sort each layer that received priority pushes.
        //
        // Strategy: for each entity in ordered_entities, compute effective
        // priority = its role's default_priority() for pre-existing entities,
        // or the explicit priority for newly pushed entities.
        //
        // We need to know which entity_ids were just pushed and at what
        // priority.  Build a map from entity_id → explicit_priority for the
        // newly appended entities.
        //
        // Because max+1 id stamping can collide across layers (ids are
        // per-layer-local), we iterate per layer.

        // Build a lookup: (layer_index, entity_id) → explicit_priority, only
        // for priority_pushes entries that landed with explicit priorities.
        // Since entity_ids were assigned as max+1 per push sequentially,
        // we need to re-derive them.  Easiest: after the push phase the newly
        // appended entities are the LAST `priority_pushes_for_this_layer.len()`
        // entries in ordered_entities.
        //
        // Count how many pushes land per layer first, then sort.

        // Collect per-layer push counts.
        let mut push_counts: std::collections::HashMap<u32, Vec<u32>> =
            std::collections::HashMap::new();
        for push in &self.priority_pushes {
            push_counts
                .entry(push.layer_index)
                .or_default()
                .push(push.priority);
        }

        for layer in layers.iter_mut() {
            let Some(push_priorities) = push_counts.get(&layer.global_layer_index) else {
                continue;
            };

            let total = layer.ordered_entities.len();
            let n_pushed = push_priorities.len();
            let n_original = total.saturating_sub(n_pushed);

            // Build a parallel priority vec (one per entity).
            let mut priorities: Vec<u32> = Vec::with_capacity(total);
            for entity in layer.ordered_entities[..n_original].iter() {
                priorities.push(entity.role.default_priority());
            }
            for &p in push_priorities {
                priorities.push(p);
            }

            // Stable-sort by (priority, original_index) — Rust sort_by is stable.
            let mut indexed: Vec<(usize, u32)> = priorities
                .into_iter()
                .enumerate()
                .map(|(i, p)| (i, p))
                .collect();
            indexed.sort_by_key(|&(i, p)| (p, i));

            let mut sorted_entities: Vec<PrintEntity> =
                Vec::with_capacity(layer.ordered_entities.len());
            // We need to clone to reorder; swap-based reorder would be more
            // efficient but clone is clearer and correct.
            let mut scratch: Vec<Option<PrintEntity>> =
                layer.ordered_entities.drain(..).map(Some).collect();
            for (orig_idx, _priority) in indexed {
                sorted_entities.push(scratch[orig_idx].take().unwrap());
            }
            layer.ordered_entities = sorted_entities;
        }

        // ---- Phase 3: deferred MergeOps, in record order -------------------

        // Recorded layer addresses resolve through the inserts applied so far.
        let mut addr = RecordedLayerAddress::default();

        for op in self.merge_ops {
            match op {
                MergeOp::ModifyEntity {
                    layer: layer_idx,
                    entity_id,
                    mutation,
                } => match mutation {
                    // Packet 189: per-point speed carrier. This arm cannot share
                    // the scalar arms' shape — writing `layer.speed_profiles`
                    // needs the entity borrow released first, so we capture the
                    // layer index, read the point count in a scope that ends,
                    // validate, and only then upsert.
                    EntityMutation::SetPointSpeedFactors(v) => {
                        // A recorded layer index is a pre-insert address.
                        let Some(layer_idx) = addr.resolve(layer_idx) else {
                            return Err(FinalizationApplyError::EntityNotFound {
                                layer: layer_idx,
                                entity_id,
                            });
                        };
                        let Some(li) = layers
                            .iter()
                            .position(|l| l.global_layer_index == layer_idx)
                        else {
                            return Err(FinalizationApplyError::EntityNotFound {
                                layer: layer_idx,
                                entity_id,
                            });
                        };
                        let n = {
                            let Some(e) = layers[li]
                                .ordered_entities
                                .iter()
                                .find(|e| e.entity_id == entity_id)
                            else {
                                return Err(FinalizationApplyError::EntityNotFound {
                                    layer: layer_idx,
                                    entity_id,
                                });
                            };
                            e.path.points.len()
                        };
                        // The paired-vector length rule has one owner:
                        // EntitySpeedProfile::validate_for. Atomic: reject
                        // before any write, so nothing partial lands.
                        let profile = EntitySpeedProfile {
                            entity_id,
                            factors: v,
                        };
                        if let Err(mismatch) = profile.validate_for(n) {
                            return Err(FinalizationApplyError::PointCountMismatch {
                                layer: layer_idx,
                                entity_id,
                                expected: mismatch.right,
                                actual: mismatch.left,
                            });
                        }
                        // Upsert (ADR-0052): at most one row per entity_id.
                        let sp = &mut layers[li].speed_profiles;
                        match sp.iter_mut().find(|p| p.entity_id == entity_id) {
                            Some(p) => p.factors = profile.factors,
                            None => sp.push(profile),
                        }
                    }
                    mutation => {
                        // A recorded layer index is a pre-insert address.
                        let Some(layer_idx) = addr.resolve(layer_idx) else {
                            return Err(FinalizationApplyError::EntityNotFound {
                                layer: layer_idx,
                                entity_id,
                            });
                        };
                        let layer = layers
                            .iter_mut()
                            .find(|l| l.global_layer_index == layer_idx);
                        // If layer not found, treat as entity-not-found (entity_id error).
                        let entity = layer.and_then(|l| {
                            l.ordered_entities
                                .iter_mut()
                                .find(|e| e.entity_id == entity_id)
                        });
                        match entity {
                            Some(e) => match mutation {
                                EntityMutation::SetSpeedFactor(v) => {
                                    e.path.speed_factor = v;
                                }
                                EntityMutation::SetFlowFactor(v) => {
                                    for pt in e.path.points.iter_mut() {
                                        pt.flow_factor = v;
                                    }
                                }
                                EntityMutation::SetPathPoints(v) => {
                                    if v.is_empty() {
                                        return Err(FinalizationApplyError::EmptyPathPoints {
                                            layer: layer_idx,
                                            entity_id,
                                        });
                                    }
                                    // A loop role is only required to stay closed when
                                    // the entity was closed before this mutation. A
                                    // canonical overhang split emits legitimate open
                                    // `OuterWall`/`InnerWall` sub-spans; a point-inserting
                                    // finalization pass (overhang-classifier) may extend
                                    // those open spans without closing them.
                                    let was_closed = e.path.is_closed();
                                    if e.path.role.is_loop() && was_closed {
                                        let is_closed = match (v.first(), v.last()) {
                                            (Some(first), Some(last)) if v.len() >= 2 => {
                                                first.x == last.x && first.y == last.y
                                            }
                                            _ => false,
                                        };
                                        if !is_closed {
                                            return Err(FinalizationApplyError::UnclosedLoop {
                                                layer: layer_idx,
                                                entity_id,
                                            });
                                        }
                                    }
                                    if e.path.order_lock.is_some() && e.path.points != v {
                                        return Err(FinalizationApplyError::LockedEntityGeometry {
                                            entity_id,
                                        });
                                    }
                                    e.path.points = v;
                                }
                                EntityMutation::SetContouredPathPoints(v) => {
                                    if v.len() < 2 {
                                        return Err(FinalizationApplyError::EmptyPathPoints {
                                            layer: layer_idx,
                                            entity_id,
                                        });
                                    }
                                    if e.path.role.is_loop() {
                                        let is_closed = match (v.first(), v.last()) {
                                            (Some(first), Some(last)) => {
                                                first.x == last.x && first.y == last.y
                                            }
                                            _ => false,
                                        };
                                        if !is_closed {
                                            return Err(FinalizationApplyError::UnclosedLoop {
                                                layer: layer_idx,
                                                entity_id,
                                            });
                                        }
                                    }
                                    if !contour_preserves_polyline(&e.path.points, &v) {
                                        return Err(
                                            FinalizationApplyError::ContouredGeometryChanged {
                                                layer: layer_idx,
                                                entity_id,
                                            },
                                        );
                                    }
                                    e.path.points = v;
                                }
                                // Handled by the outer arm above.
                                EntityMutation::SetPointSpeedFactors(_) => unreachable!(),
                            },
                            None => {
                                return Err(FinalizationApplyError::EntityNotFound {
                                    layer: layer_idx,
                                    entity_id,
                                });
                            }
                        }
                    }
                },

                MergeOp::SortLayer {
                    layer: layer_idx,
                    key,
                } => {
                    // A recorded layer index is a pre-insert address. SortLayer
                    // retains its pre-existing unknown-layer zero-mutation no-op.
                    let Some(layer_idx) = addr.resolve(layer_idx) else {
                        continue;
                    };
                    if let Some(layer) = layers
                        .iter_mut()
                        .find(|l| l.global_layer_index == layer_idx)
                    {
                        let before = layer.ordered_entities.clone();
                        match key {
                            SortKey::ByPriorityAndEntityId => {
                                layer
                                    .ordered_entities
                                    .sort_by_key(|e| (e.role.default_priority(), e.entity_id));
                            }
                            SortKey::ByEntityId => {
                                layer.ordered_entities.sort_by_key(|e| e.entity_id);
                            }
                            SortKey::ByObjectIdThenPriority => {
                                layer.ordered_entities.sort_by(|a, b| {
                                    let key_a =
                                        (&a.region_key.object_id, a.role.default_priority());
                                    let key_b =
                                        (&b.region_key.object_id, b.role.default_priority());
                                    key_a.cmp(&key_b)
                                });
                            }
                        }
                        if let Err(error) =
                            validate_locked_entity_order(&before, &layer.ordered_entities)
                        {
                            layer.ordered_entities = before;
                            return Err(error);
                        }
                        // Packet-39 travel-anchor invariant: travel_moves reference
                        // entity_ids by value; sort only reorders entities in the vec,
                        // it does NOT re-aim travel_moves. The entity_ids themselves are
                        // preserved, so the anchor invariant is maintained automatically.
                    }
                    // Unknown or overflowing identities retain SortLayer's
                    // pre-existing zero-mutation no-op (the AC-16 documented exception).
                }
                MergeOp::InsertSynthLayer { idx, data } => {
                    // AC-16: a recorded idx is a pre-insert predecessor
                    // identity. Resolve it through the inserts applied so far,
                    // then find the row's current position by identity lookup.
                    let Some(resolved_identity) = addr.resolve(idx) else {
                        return Err(FinalizationApplyError::SyntheticLayerOutOfBounds {
                            index: idx,
                            layer_count: layers.len() as u32,
                        });
                    };
                    let Some(predecessor_pos) = layers
                        .iter()
                        .position(|l| l.global_layer_index == resolved_identity)
                    else {
                        // Unknown identity: fail closed with no mutation.
                        // AC-N1: the message still names the recorded idx and
                        // the layer count, preserving the 'synthetic' wording.
                        return Err(FinalizationApplyError::SyntheticLayerOutOfBounds {
                            index: idx,
                            layer_count: layers.len() as u32,
                        });
                    };
                    // Compute global max entity_id across all existing layers so that
                    // synth-layer IDs don't collide with any neighbor. Pre-validate
                    // every id with `checked_add(1)` before any row mutation, so an
                    // exhausted `u64` id space fails closed with the collection
                    // untouched.
                    let max_existing_id = layers
                        .iter()
                        .flat_map(|l| l.ordered_entities.iter().map(|e| e.entity_id))
                        .max()
                        .unwrap_or(0);
                    let path_count = data.paths.len();
                    let mut entity_ids = Vec::with_capacity(path_count);
                    if path_count > 0 {
                        let mut next_synth_id = max_existing_id.checked_add(1).ok_or(
                            FinalizationApplyError::SyntheticEntityIdOverflow {
                                entity_id: max_existing_id,
                            },
                        )?;
                        for index in 0..path_count {
                            entity_ids.push(next_synth_id);
                            if index + 1 < path_count {
                                next_synth_id = next_synth_id.checked_add(1).ok_or(
                                    FinalizationApplyError::SyntheticEntityIdOverflow {
                                        entity_id: next_synth_id,
                                    },
                                )?;
                            }
                        }
                    }
                    // The insertion index in the outer vec (post-insert) is
                    // the predecessor's current position + 1.
                    let insert_pos = predecessor_pos + 1;
                    // Renumber every subsequent row (and each entity region_key on
                    // it) BEFORE inserting: the shift takes a slice of pre-insert
                    // rows, and the returned index is stamped on the new row. The
                    // helper owns AC-17's shared-pair rejection before any write.
                    let global_layer_index = slicer_ir::layer_index::renumber_rows_for_insert(
                        layers.as_mut_slice(),
                        insert_pos,
                    )
                    .map_err(|e| match e {
                        slicer_ir::layer_index::LayerRowIndexError::Overflow {
                            global_layer_index,
                        } => FinalizationApplyError::LayerRowIndexOverflow { global_layer_index },
                        slicer_ir::layer_index::LayerRowIndexError::SharedPairCollision {
                            global_layer_index,
                        } => FinalizationApplyError::SharedPairCollision { global_layer_index },
                    })?;
                    let ordered_entities: Vec<PrintEntity> = data
                        .paths
                        .into_iter()
                        .zip(entity_ids)
                        .enumerate()
                        .map(|(topo_order, (path, entity_id))| {
                            let role = path.role.clone();
                            PrintEntity {
                                entity_id,
                                path,
                                role,
                                tool_index: 0,
                                region_key: RegionKey {
                                    global_layer_index,
                                    object_id: String::new(),
                                    region_id: 0,
                                    variant_chain: Vec::new(),
                                },
                                topo_order: topo_order as u32,
                            }
                        })
                        .collect();
                    let new_layer = LayerCollectionIR {
                        global_layer_index,
                        z: data.z,
                        ordered_entities,
                        ..Default::default()
                    };
                    layers.insert(insert_pos, new_layer);
                    addr.note_insert(resolved_identity);
                }

                MergeOp::InsertEntityAt {
                    layer: layer_idx,
                    position,
                    path,
                    tool_index,
                    mut region_key,
                } => {
                    // A recorded layer index is a pre-insert address.
                    let Some(layer_idx) = addr.resolve(layer_idx) else {
                        return Err(FinalizationApplyError::LayerNotFound {
                            layer: layer_idx,
                            op: ApplyOp::InsertEntityAt,
                        });
                    };
                    let layer = match layers
                        .iter_mut()
                        .find(|l| l.global_layer_index == layer_idx)
                    {
                        Some(l) => l,
                        None => {
                            return Err(FinalizationApplyError::LayerNotFound {
                                layer: layer_idx,
                                op: ApplyOp::InsertEntityAt,
                            });
                        }
                    };
                    let n = layer.ordered_entities.len();
                    if position as usize > n {
                        return Err(FinalizationApplyError::PositionOutOfBounds {
                            layer: layer_idx,
                            position,
                            entity_count: n as u32,
                        });
                    }
                    // Generate next entity_id = max existing + 1, or 1 if empty.
                    let next_id = layer
                        .ordered_entities
                        .iter()
                        .map(|e| e.entity_id)
                        .max()
                        .map(|m| m + 1)
                        .unwrap_or(1);
                    let role = path.role.clone();
                    // Packet 11 (BUG-08): the guest recorded `region_key` against
                    // the pre-insert layer view, so its `global_layer_index` may
                    // name the address before an earlier `InsertSynthLayer`
                    // shifted this row. Stamp the resolved row identity so the
                    // inserted entity agrees with every neighbor on the row.
                    region_key.global_layer_index = layer_idx;
                    let new_entity = PrintEntity {
                        entity_id: next_id,
                        path,
                        role,
                        tool_index,
                        region_key,
                        topo_order: position,
                    };
                    layer.ordered_entities.insert(position as usize, new_entity);
                    // Remap all positional after_entity_index references >= position.
                    for tc in layer.tool_changes.iter_mut() {
                        if tc.after_entity_index >= position {
                            tc.after_entity_index += 1;
                        }
                    }
                    for zh in layer.z_hops.iter_mut() {
                        if zh.after_entity_index >= position {
                            zh.after_entity_index += 1;
                        }
                    }
                    for tr in layer.retracts.iter_mut() {
                        if tr.after_entity_index >= position {
                            tr.after_entity_index += 1;
                        }
                    }
                }

                MergeOp::SetEntityOrder {
                    layer: layer_idx,
                    items,
                } => {
                    // A recorded layer index is a pre-insert address.
                    let Some(layer_idx) = addr.resolve(layer_idx) else {
                        return Err(FinalizationApplyError::LayerNotFound {
                            layer: layer_idx,
                            op: ApplyOp::SetEntityOrder,
                        });
                    };
                    let layer = match layers
                        .iter_mut()
                        .find(|l| l.global_layer_index == layer_idx)
                    {
                        Some(l) => l,
                        None => {
                            return Err(FinalizationApplyError::LayerNotFound {
                                layer: layer_idx,
                                op: ApplyOp::SetEntityOrder,
                            });
                        }
                    };
                    let n = layer.ordered_entities.len();
                    // Validate: items.len() must equal n.
                    if items.len() != n {
                        return Err(FinalizationApplyError::PermutationLengthMismatch {
                            expected: n,
                            actual: items.len(),
                        });
                    }
                    // Validate: items must be a permutation of 0..n.
                    let mut seen = vec![false; n];
                    for &(idx, _) in &items {
                        if idx as usize >= n {
                            return Err(FinalizationApplyError::PermutationIndexOutOfRange {
                                index: idx,
                                entity_count: n as u32,
                            });
                        }
                        if seen[idx as usize] {
                            return Err(FinalizationApplyError::PermutationDuplicateIndex {
                                index: idx,
                            });
                        }
                        seen[idx as usize] = true;
                    }
                    // Build the reordered entity vec.
                    // new_entities[k] = original_entities[items[k].0]
                    // Reversal (items[k].1 == true) is a no-op TODO for this packet.
                    let original = layer.ordered_entities.clone();
                    let new_entities: Vec<PrintEntity> = items
                        .iter()
                        .map(|&(old_idx, _reversed)| original[old_idx as usize].clone())
                        .collect();
                    // Build inverse permutation: inverse[old_idx] = new_idx.
                    let mut inverse = vec![0u32; n];
                    for (new_idx, &(old_idx, _)) in items.iter().enumerate() {
                        inverse[old_idx as usize] = new_idx as u32;
                    }
                    // Remap positional after_entity_index references.
                    for tc in layer.tool_changes.iter_mut() {
                        let old = tc.after_entity_index as usize;
                        if old < n {
                            tc.after_entity_index = inverse[old];
                        }
                    }
                    for zh in layer.z_hops.iter_mut() {
                        let old = zh.after_entity_index as usize;
                        if old < n {
                            zh.after_entity_index = inverse[old];
                        }
                    }
                    for tr in layer.retracts.iter_mut() {
                        let old = tr.after_entity_index as usize;
                        if old < n {
                            tr.after_entity_index = inverse[old];
                        }
                    }
                    layer.ordered_entities = new_entities;
                }
            }
        }

        // Merge guest-emitted annotations into target layers.
        for (layer_index, annotation) in &self.annotations {
            // AC-16: a recorded layer index is a pre-insert identity.
            let Some(resolved_identity) = addr.resolve(*layer_index) else {
                return Err(FinalizationApplyError::AnnotationUnknownLayer {
                    layer_index: *layer_index,
                });
            };
            let layer = layers
                .iter_mut()
                .find(|l| l.global_layer_index == resolved_identity)
                .ok_or(FinalizationApplyError::AnnotationUnknownLayer {
                    layer_index: resolved_identity,
                })?;
            layer.annotations.push(annotation.clone());
        }

        // Merge guest-emitted mid-path point annotations into target layers in
        // push order (ADR-0080). The layer validates like `annotations` above;
        // the entity id must name an entity in the resolved layer.
        for (layer_index, point_annotation) in &self.point_annotations {
            let Some(resolved_identity) = addr.resolve(*layer_index) else {
                return Err(FinalizationApplyError::AnnotationUnknownLayer {
                    layer_index: *layer_index,
                });
            };
            let layer = layers
                .iter_mut()
                .find(|l| l.global_layer_index == resolved_identity)
                .ok_or(FinalizationApplyError::AnnotationUnknownLayer {
                    layer_index: resolved_identity,
                })?;
            if !layer
                .ordered_entities
                .iter()
                .any(|entity| entity.entity_id == point_annotation.entity_id)
            {
                return Err(FinalizationApplyError::PointAnnotationUnknownEntity {
                    layer: resolved_identity,
                    entity_id: point_annotation.entity_id,
                });
            }
            layer.point_annotations.push(point_annotation.clone());
        }

        // Finalization is an output boundary for invocation-local lock tags.
        let mut next_global = layers
            .iter()
            .flat_map(|layer| layer.ordered_entities.iter())
            .filter_map(|entity| entity.path.order_lock)
            .filter(|tag| tag & (1 << 63) != 0)
            .map(|tag| tag & !(1 << 63))
            .max()
            .map_or(0, |max| max + 1);
        for layer in layers.iter_mut() {
            for entity in &mut layer.ordered_entities {
                // Per-entity remap: one-element slices keep this behaviour,
                // but a multi-path block minted by a finalization module is
                // still split per path here (ticket 263).
                crate::order_lock::remap_order_locks_to_global(
                    std::slice::from_mut(&mut entity.path),
                    &mut next_global,
                )
                .map_err(FinalizationApplyError::OrderLockRemap)?;
            }
        }

        Ok(())
    }
}

impl Default for FinalizationOutputBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for FinalizationOutputBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FinalizationOutputBuilder")
            .field("entity_pushes", &self.entity_pushes.len())
            .field("synthetic_layers", &self.synthetic_layers.len())
            .field("priority_pushes", &self.priority_pushes.len())
            .field("merge_ops", &self.merge_ops.len())
            .finish()
    }
}

/// The trait for finalization modules.
///
/// Module authors implement this trait for PostPass::LayerFinalization stage.
/// `from_config` constructs one module value per stage call.
/// Per-print state belongs in the prepass tier + Blackboard (ADR-0029).
/// Per docs/03_wit_and_manifest.md (world-finalization.wit):
/// - Modules receive read-only views of all completed layers
/// - Modules may append entities to existing layers or insert synthetic layers
/// - Modules are always serialized (never parallel)
///
/// Per docs/01_system_architecture.md:
/// - Modules must set `layer-parallel-safe = false` in hints
/// - Host instantiates exactly one WASM instance for finalization modules
pub trait FinalizationModule: Sized {
    /// Construct one module value for this stage call.
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError>;

    /// Run layer finalization across all completed layers.
    ///
    /// Per docs/03_wit_and_manifest.md (world-finalization.wit):
    /// ```wit
    /// export run-finalization: func(
    ///     layers: list<layer-collection-view>,
    ///     output: finalization-output-builder,
    ///     config: config-view,
    /// ) -> result<_, module-error>;
    /// ```
    fn run_finalization(
        &self,
        _layers: &[LayerCollectionView],
        _output: &mut FinalizationOutputBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        Ok(())
    }
}

#[cfg(test)]
mod paint_policy_tests {
    use super::*;
    use slicer_ir::{Point2, Polygon, SlicedRegion};
    use std::collections::HashMap;

    fn rect_expoly(x0: f32, y0: f32, x1: f32, y1: f32) -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2::from_mm(x0, y0),
                    Point2::from_mm(x1, y0),
                    Point2::from_mm(x1, y1),
                    Point2::from_mm(x0, y1),
                ],
            },
            holes: Vec::new(),
        }
    }

    /// Non-convex L-shape whose vertex-mean centroid lies inside its cut-out notch.
    fn l_shape_expoly() -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2::from_mm(0.0, 0.0),
                    Point2::from_mm(10.0, 0.0),
                    Point2::from_mm(10.0, 2.0),
                    Point2::from_mm(2.0, 2.0),
                    Point2::from_mm(2.0, 10.0),
                    Point2::from_mm(0.0, 10.0),
                ],
            },
            holes: Vec::new(),
        }
    }

    fn region_with(
        region_id: u64,
        polygons: Vec<ExPolygon>,
        segment_annotations: HashMap<PaintSemantic, Vec<Vec<Option<PaintValue>>>>,
    ) -> SlicedRegion {
        SlicedRegion {
            region_id,
            polygons,
            segment_annotations,
            ..Default::default()
        }
    }

    fn paint_map(
        entries: &[(PaintSemantic, Vec<Option<PaintValue>>)],
    ) -> HashMap<PaintSemantic, Vec<Vec<Option<PaintValue>>>> {
        let mut map = HashMap::new();
        for (sem, vals) in entries {
            map.insert(sem.clone(), vec![vals.clone()]);
        }
        map
    }

    #[test]
    fn paint_policy_honors_support_blocker_and_enforcer() {
        let region_poly = rect_expoly(0.0, 0.0, 20.0, 20.0);
        let probe = rect_expoly(5.0, 5.0, 15.0, 15.0);

        let blocker_slice = SliceIR {
            regions: vec![region_with(
                1,
                vec![region_poly.clone()],
                paint_map(&[(
                    PaintSemantic::SupportBlocker,
                    vec![Some(PaintValue::Flag(true))],
                )]),
            )],
            ..Default::default()
        };
        let view_blocked = PaintRegionLayerView::new(0).with_slice_ir(Arc::new(blocker_slice));
        assert_eq!(
            view_blocked.paint_policy_for(&probe),
            SupportPaintPolicy::Blocked
        );

        let enforcer_slice = SliceIR {
            regions: vec![region_with(
                2,
                vec![region_poly],
                paint_map(&[(
                    PaintSemantic::SupportEnforcer,
                    vec![Some(PaintValue::Flag(true))],
                )]),
            )],
            ..Default::default()
        };
        let view_enforced = PaintRegionLayerView::new(0).with_slice_ir(Arc::new(enforcer_slice));
        assert_eq!(
            view_enforced.paint_policy_for(&probe),
            SupportPaintPolicy::Enforced
        );
    }

    #[test]
    fn paint_policy_blocker_overrides_enforcer_across_mixed_regions() {
        let big = rect_expoly(0.0, 0.0, 30.0, 30.0);
        let probe = rect_expoly(5.0, 5.0, 10.0, 10.0);

        // Unpainted region first, then enforcer, then fuzzy-only, then blocker:
        // blocker must still win regardless of ordering or interleaved unpainted regions.
        let slice = SliceIR {
            regions: vec![
                region_with(1, vec![big.clone()], HashMap::new()),
                region_with(
                    2,
                    vec![big.clone()],
                    paint_map(&[(
                        PaintSemantic::SupportEnforcer,
                        vec![Some(PaintValue::Flag(true))],
                    )]),
                ),
                region_with(
                    3,
                    vec![big.clone()],
                    paint_map(&[(PaintSemantic::FuzzySkin, vec![Some(PaintValue::Flag(true))])]),
                ),
                region_with(
                    4,
                    vec![big],
                    paint_map(&[(
                        PaintSemantic::SupportBlocker,
                        vec![Some(PaintValue::Flag(true))],
                    )]),
                ),
            ],
            ..Default::default()
        };
        let view = PaintRegionLayerView::new(0).with_slice_ir(Arc::new(slice));
        assert_eq!(view.paint_policy_for(&probe), SupportPaintPolicy::Blocked);
    }

    #[test]
    fn paint_policy_matches_non_convex_l_shape_probe() {
        let l_region = l_shape_expoly();
        // Probe strictly inside the L-shape arm, whose own centroid lies in the notch (4, 4).
        let l_probe = ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2::from_mm(0.5, 0.5),
                    Point2::from_mm(9.5, 0.5),
                    Point2::from_mm(9.5, 1.5),
                    Point2::from_mm(1.5, 1.5),
                    Point2::from_mm(1.5, 9.5),
                    Point2::from_mm(0.5, 9.5),
                ],
            },
            holes: Vec::new(),
        };
        let slice = SliceIR {
            regions: vec![region_with(
                10,
                vec![l_region],
                paint_map(&[(
                    PaintSemantic::SupportEnforcer,
                    vec![Some(PaintValue::Flag(true))],
                )]),
            )],
            ..Default::default()
        };
        let view = PaintRegionLayerView::new(0).with_slice_ir(Arc::new(slice));
        assert_eq!(
            view.paint_policy_for(&l_probe),
            SupportPaintPolicy::Enforced
        );

        // Probe inside the cut-out notch (not covered by the L-shape) must stay DefaultEligible.
        let notch_probe = rect_expoly(4.0, 4.0, 8.0, 8.0);
        assert_eq!(
            view.paint_policy_for(&notch_probe),
            SupportPaintPolicy::DefaultEligible
        );
    }

    #[test]
    fn paint_policy_unpainted_and_non_support_annotations_stay_default_eligible() {
        let region_poly = rect_expoly(0.0, 0.0, 20.0, 20.0);
        let probe = rect_expoly(5.0, 5.0, 15.0, 15.0);

        let slice = SliceIR {
            regions: vec![
                region_with(1, vec![region_poly.clone()], HashMap::new()),
                region_with(
                    2,
                    vec![region_poly.clone()],
                    paint_map(&[
                        (PaintSemantic::FuzzySkin, vec![Some(PaintValue::Flag(true))]),
                        (
                            PaintSemantic::Material,
                            vec![Some(PaintValue::ToolIndex(1))],
                        ),
                    ]),
                ),
                region_with(
                    3,
                    vec![region_poly],
                    paint_map(&[
                        (PaintSemantic::SupportBlocker, vec![None, None]),
                        (PaintSemantic::SupportEnforcer, vec![None]),
                    ]),
                ),
            ],
            ..Default::default()
        };
        let view = PaintRegionLayerView::new(0).with_slice_ir(Arc::new(slice));
        assert_eq!(
            view.paint_policy_for(&probe),
            SupportPaintPolicy::DefaultEligible
        );
    }

    #[test]
    fn layer_collection_view_new_lazy_loads_once_on_first_entities_access() {
        let calls = std::rc::Rc::new(std::cell::Cell::new(0usize));
        let calls_clone = std::rc::Rc::clone(&calls);
        let view = LayerCollectionView::new_lazy(7, 1.4, 2, Vec::new(), Vec::new(), move || {
            calls_clone.set(calls_clone.get() + 1);
            // exhaustive: PrintEntity does not implement Default
            vec![slicer_ir::PrintEntity {
                entity_id: 42,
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
                    global_layer_index: 7,
                    object_id: "obj".to_string(),
                    region_id: 1,
                    variant_chain: Vec::new(),
                },
                topo_order: 0,
            }]
        });

        assert_eq!(view.layer_index(), 7);
        assert!((view.z() - 1.4).abs() < f32::EPSILON);
        assert_eq!(view.entity_count(), 2);
        assert!(view.tool_changes().is_empty());
        assert!(view.z_hops().is_empty());
        assert_eq!(
            calls.get(),
            0,
            "metadata reads must not trigger ordered_entities loader"
        );

        let first = view.ordered_entities();
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].entity_id, 42);
        assert_eq!(calls.get(), 1);

        let second = view.ordered_entities();
        assert_eq!(second.len(), 1);
        assert_eq!(
            calls.get(),
            1,
            "OnceCell must cache ordered_entities across repeated reads"
        );
    }

    fn counted_lazy_view(calls: &std::rc::Rc<std::cell::Cell<usize>>) -> LayerCollectionView {
        let calls_clone = std::rc::Rc::clone(calls);
        LayerCollectionView::new_lazy(7, 1.4, 2, Vec::new(), Vec::new(), move || {
            calls_clone.set(calls_clone.get() + 1);
            // exhaustive: PrintEntity does not implement Default
            vec![slicer_ir::PrintEntity {
                entity_id: 42,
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
                    global_layer_index: 7,
                    object_id: "obj".to_string(),
                    region_id: 1,
                    variant_chain: Vec::new(),
                },
                topo_order: 0,
            }]
        })
    }

    #[test]
    fn layer_collection_view_clone_carries_a_loaded_payload() {
        let calls = std::rc::Rc::new(std::cell::Cell::new(0usize));
        let view = counted_lazy_view(&calls);
        assert_eq!(view.ordered_entities().len(), 1);
        assert_eq!(calls.get(), 1);

        let clone = view.clone();
        assert_eq!(clone.ordered_entities().len(), 1);
        assert_eq!(
            calls.get(),
            1,
            "a clone of a loaded view must serve the carried payload, not re-run the loader"
        );
        assert!(
            format!("{view:?}").contains("ordered_entities_loaded: true"),
            "original must report loaded: {view:?}"
        );
        assert!(
            format!("{clone:?}").contains("ordered_entities_loaded: true"),
            "clone must report loaded: {clone:?}"
        );
    }

    #[test]
    fn layer_collection_view_clone_before_load_reads_independently() {
        let calls = std::rc::Rc::new(std::cell::Cell::new(0usize));
        let view = counted_lazy_view(&calls);
        let clone = view.clone();
        assert!(
            format!("{view:?}").contains("ordered_entities_loaded: false"),
            "original must report unloaded before any read: {view:?}"
        );
        assert!(
            format!("{clone:?}").contains("ordered_entities_loaded: false"),
            "clone must report unloaded before any read: {clone:?}"
        );

        assert_eq!(view.ordered_entities().len(), 1);
        assert_eq!(clone.ordered_entities().len(), 1);
        assert_eq!(
            calls.get(),
            2,
            "a pre-load clone owns its own empty cache, so each view runs the loader once"
        );
    }
}
