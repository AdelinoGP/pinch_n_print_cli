//! Output builder types for writing IR data.
//!
//! These are mutable builders that modules use to produce output.
//! Per docs/03_wit_and_manifest.md, the host validates all writes against
//! declared ir-access.writes at call time.

use std::collections::HashMap;

use slicer_ir::{
    ExPolygon, ExtrusionPath3D, PaintSemantic, PaintValue, Point3, Point3WithWidth, SeamPosition,
    WallLoop,
};

/// Boundary paint map for a region: semantic -> per-polygon -> per-point paint values.
pub type SegmentAnnotationsMap = HashMap<PaintSemantic, Vec<Vec<Option<PaintValue>>>>;

/// Identifies the object, region, and paint variant that produced an output item.
///
/// The `variant_chain` is part of the identity: two regions sharing
/// `(object_id, region_id)` but differing in paint variant are distinct, so a
/// painted variant's output never merges into its sibling's bucket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegionOrigin {
    /// Mesh object identifier.
    pub object_id: String,
    /// Region identifier.
    pub region_id: u64,
    /// Ordered `(paint-semantic-name, value)` pairs identifying this region's
    /// paint variant. Empty for the legacy single-variant flow.
    pub variant_chain: Vec<(String, PaintValue)>,
}

/// Builder for infill output.
///
/// Matches WIT `resource infill-output-builder` from ir-types.wit.
/// Methods return Result<(), String> to match WIT error handling.
pub struct InfillOutputBuilder {
    sparse_paths: Vec<ExtrusionPath3D>,
    solid_paths: Vec<ExtrusionPath3D>,
    ironing_paths: Vec<ExtrusionPath3D>,
    raft_fill: Vec<Vec<ExPolygon>>,
    /// Narrow internal-solid polygon groups (canonical `split_solid_surface`
    /// narrow part) — one group per `push_narrow_internal_solid_fill` call.
    narrow_internal_solid_fill: Vec<Vec<ExPolygon>>,
    /// Explicit origin set by `begin_region` — the highest-precedence
    /// origin for per-region infill output pushes. Carries the full region
    /// identity (`object_id`, `region_id`, `variant_chain`); the macro drain
    /// forwards it to the
    /// WIT `set-current-origin` method. `None` means no explicit origin
    /// has been set for the current region; the host `touch_*` fallback
    /// chain remains as defence-in-depth.
    current_origin: Option<RegionOrigin>,
    /// Per-`push_sparse_path` origin tags, parallel to `sparse_paths`.
    sparse_path_origins: Vec<Option<RegionOrigin>>,
    /// Per-`push_solid_path` origin tags, parallel to `solid_paths`.
    solid_path_origins: Vec<Option<RegionOrigin>>,
    /// Per-`push_ironing_path` origin tags, parallel to `ironing_paths`.
    ironing_path_origins: Vec<Option<RegionOrigin>>,
    raft_fill_origins: Vec<Option<RegionOrigin>>,
    /// Per-`push_narrow_internal_solid_fill` origin tags, parallel to
    /// `narrow_internal_solid_fill`.
    narrow_internal_solid_fill_origins: Vec<Option<RegionOrigin>>,
}

impl InfillOutputBuilder {
    /// Create a new InfillOutputBuilder.
    pub fn new() -> Self {
        Self {
            sparse_paths: Vec::new(),
            solid_paths: Vec::new(),
            ironing_paths: Vec::new(),
            raft_fill: Vec::new(),
            narrow_internal_solid_fill: Vec::new(),
            current_origin: None,
            sparse_path_origins: Vec::new(),
            solid_path_origins: Vec::new(),
            ironing_path_origins: Vec::new(),
            raft_fill_origins: Vec::new(),
            narrow_internal_solid_fill_origins: Vec::new(),
        }
    }

    /// Set the explicit origin for the region the guest is currently
    /// iterating. The origin is attached to every subsequent per-item
    /// infill output push (`push_sparse_path`, `push_solid_path`,
    /// `push_ironing_path`) as a parallel `*_origins` entry, and is
    /// forwarded to the host via the WIT `set-current-origin` method by
    /// the macro drain.
    ///
    /// Pure setter — does not return `Result`. Call once per region before
    /// pushing that region's infill output. The host `touch_*` fallback
    /// chain remains as defence-in-depth when no explicit origin is set.
    pub fn begin_region(
        &mut self,
        object_id: &str,
        region_id: u64,
        variant_chain: &[(String, PaintValue)],
    ) {
        self.current_origin = Some(RegionOrigin {
            object_id: object_id.to_string(),
            region_id,
            variant_chain: variant_chain.to_vec(),
        });
    }

    /// Push a sparse infill path.
    pub fn push_sparse_path(&mut self, path: ExtrusionPath3D) -> Result<(), String> {
        self.sparse_paths.push(path);
        self.sparse_path_origins.push(self.current_origin.clone());
        Ok(())
    }

    /// Push a solid infill path.
    pub fn push_solid_path(&mut self, path: ExtrusionPath3D) -> Result<(), String> {
        self.solid_paths.push(path);
        self.solid_path_origins.push(self.current_origin.clone());
        Ok(())
    }

    /// Push an ironing path.
    pub fn push_ironing_path(&mut self, path: ExtrusionPath3D) -> Result<(), String> {
        self.ironing_paths.push(path);
        self.ironing_path_origins.push(self.current_origin.clone());
        Ok(())
    }

    /// Push a raft-fill polygon group.
    pub fn push_raft_fill(&mut self, polygons: Vec<ExPolygon>) -> Result<(), String> {
        self.raft_fill.push(polygons);
        self.raft_fill_origins.push(self.current_origin.clone());
        Ok(())
    }

    /// Push a narrow internal-solid polygon group.
    ///
    /// Canonical `split_solid_surface` (`Fill/Fill.cpp`) hands the narrow part
    /// of an internal-solid surface to `FillConcentricInternal`; this bucket
    /// publishes that exact area so `Layer::InfillPostProcess` consumers can
    /// exclude it from gap fill (packet 64 D6). Every post-process module
    /// re-emits it verbatim under ADR-0028's full re-emit contract.
    pub fn push_narrow_internal_solid_fill(
        &mut self,
        polygons: Vec<ExPolygon>,
    ) -> Result<(), String> {
        self.narrow_internal_solid_fill.push(polygons);
        self.narrow_internal_solid_fill_origins
            .push(self.current_origin.clone());
        Ok(())
    }

    /// Get all sparse paths (for testing).
    #[doc(hidden)]
    pub fn sparse_paths(&self) -> &[ExtrusionPath3D] {
        &self.sparse_paths
    }

    /// Get all solid paths (for testing).
    #[doc(hidden)]
    pub fn solid_paths(&self) -> &[ExtrusionPath3D] {
        &self.solid_paths
    }

    /// Get all ironing paths (for testing).
    #[doc(hidden)]
    pub fn ironing_paths(&self) -> &[ExtrusionPath3D] {
        &self.ironing_paths
    }

    /// Per-item origin tags for sparse paths (macro drain only).
    #[doc(hidden)]
    pub fn sparse_path_origins(&self) -> &[Option<RegionOrigin>] {
        &self.sparse_path_origins
    }

    /// Per-item origin tags for solid paths (macro drain only).
    #[doc(hidden)]
    pub fn solid_path_origins(&self) -> &[Option<RegionOrigin>] {
        &self.solid_path_origins
    }

    /// Per-item origin tags for ironing paths (macro drain only).
    #[doc(hidden)]
    pub fn ironing_path_origins(&self) -> &[Option<RegionOrigin>] {
        &self.ironing_path_origins
    }

    #[doc(hidden)]
    pub fn raft_fill(&self) -> &[Vec<ExPolygon>] {
        &self.raft_fill
    }

    #[doc(hidden)]
    pub fn raft_fill_origins(&self) -> &[Option<RegionOrigin>] {
        &self.raft_fill_origins
    }

    /// Get all narrow internal-solid polygon groups (for testing).
    #[doc(hidden)]
    pub fn narrow_internal_solid_fill(&self) -> &[Vec<ExPolygon>] {
        &self.narrow_internal_solid_fill
    }

    /// Per-group origin tags for narrow internal-solid polygons (macro drain).
    #[doc(hidden)]
    pub fn narrow_internal_solid_fill_origins(&self) -> &[Option<RegionOrigin>] {
        &self.narrow_internal_solid_fill_origins
    }
}

impl Default for InfillOutputBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for InfillOutputBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InfillOutputBuilder")
            .field("sparse_paths", &self.sparse_paths.len())
            .field("solid_paths", &self.solid_paths.len())
            .field("ironing_paths", &self.ironing_paths.len())
            .field("current_origin", &self.current_origin)
            .finish()
    }
}

/// Builder for perimeter output.
///
/// Matches WIT `resource perimeter-output-builder` from ir-types.wit.
/// Methods return Result<(), String> to match WIT error handling.
///
/// ## Failure Modes
///
/// Every write method returns `Result<(), String>`. Callers **MUST** propagate
/// errors via `?` — silently ignoring a failed write produces an incomplete
/// perimeter IR that the host will reject at commit time.
///
/// ### Capacity limit
///
/// The builder enforces optional per-collection capacity limits set at
/// construction time via [`PerimeterOutputBuilder::with_capacity`]. When a
/// push exceeds its limit the method returns
/// `Err("builder at capacity: <collection> (limit=N)")`. The default
/// constructor ([`PerimeterOutputBuilder::new`]) sets no limits (unbounded).
///
/// ### Contract violation
///
/// The host validates structural invariants at commit time (feature-flag
/// cardinality, NaN rejection, seam-candidate validity — see
/// `docs/03_wit_and_manifest.md`). A module that emits structurally invalid
/// data will receive a host-side rejection, not a builder-side error.
/// Builders are a first line of defence for capacity; the host is the
/// second line for structural correctness.
pub struct PerimeterOutputBuilder {
    wall_loops: Vec<WallLoop>,
    /// Per-call infill areas (one entry per `set_infill_areas` call).
    /// Pre-fix this was a single `Vec<ExPolygon>` that got REPLACED on
    /// every call, which collapsed multi-region infill to a single marshal
    /// bucket — the "missing infill across internal painted regions"
    /// symptom on `resources/cube_4color.3mf`. Per-call accumulation is
    /// the SDK-side half of the marshal fix; the marshal layer
    /// (`marshal/out.rs`) drains one entry per call into the matching
    /// origin bucket.
    infill_areas: Vec<Vec<ExPolygon>>,
    seam_candidates: Vec<(Point3, f32)>,
    resolved_seam: Option<SeamPosition>,
    /// The region origin the `resolved_seam` was emitted for, captured from
    /// `current_origin` at `set_resolved_seam` call time. Mirrors the wasm leg
    /// where the host records `effective_perimeter_origin()` on
    /// `push_resolved_seam`.
    resolved_seam_origin: Option<RegionOrigin>,
    /// Rotated wall loops with seam at points[0], set by seam-placer.
    rotated_wall_loops: Vec<(Point3WithWidth, u32, WallLoop)>,
    max_wall_loops: Option<usize>,
    max_infill_areas: Option<usize>,
    max_seam_candidates: Option<usize>,
    max_rotated_wall_loops: Option<usize>,
    /// Explicit origin set by `begin_region` — the highest-precedence
    /// origin for per-region perimeter output pushes. Carries the full region
    /// identity (`object_id`, `region_id`, `variant_chain`); the macro drain
    /// forwards it
    /// to the WIT `set-current-origin` method. `None` means no explicit
    /// origin has been set for the current region; the host `touch_*`
    /// fallback chain remains as defence-in-depth.
    current_origin: Option<RegionOrigin>,
    /// Per-`push_wall_loop` origin tags, parallel to `wall_loops`.
    wall_loop_origins: Vec<Option<RegionOrigin>>,
    /// Per-`set_infill_areas` origin tags, parallel to `infill_areas`.
    infill_areas_origins: Vec<Option<RegionOrigin>>,
    /// Per-`push_seam_candidate` origin tags, parallel to `seam_candidates`.
    seam_candidate_origins: Vec<Option<RegionOrigin>>,
    /// Per-`push_reordered_wall_loop` origin tags, parallel to `rotated_wall_loops`.
    rotated_wall_loop_origins: Vec<Option<RegionOrigin>>,
}

impl PerimeterOutputBuilder {
    /// Create a new PerimeterOutputBuilder with no capacity limits.
    pub fn new() -> Self {
        Self {
            wall_loops: Vec::new(),
            infill_areas: Vec::new(),
            seam_candidates: Vec::new(),
            resolved_seam: None,
            resolved_seam_origin: None,
            rotated_wall_loops: Vec::new(),
            max_wall_loops: None,
            max_infill_areas: None,
            max_seam_candidates: None,
            max_rotated_wall_loops: None,
            current_origin: None,
            wall_loop_origins: Vec::new(),
            infill_areas_origins: Vec::new(),
            seam_candidate_origins: Vec::new(),
            rotated_wall_loop_origins: Vec::new(),
        }
    }

    /// Create a builder with per-collection capacity limits.
    ///
    /// When a push exceeds its limit the method returns
    /// `Err("builder at capacity: <collection> (limit=N)")`.
    /// Pass `None` for any collection to leave it unbounded.
    pub fn with_capacity(
        max_wall_loops: Option<usize>,
        max_infill_areas: Option<usize>,
        max_seam_candidates: Option<usize>,
        max_rotated_wall_loops: Option<usize>,
    ) -> Self {
        Self {
            wall_loops: Vec::new(),
            infill_areas: Vec::new(),
            seam_candidates: Vec::new(),
            resolved_seam: None,
            resolved_seam_origin: None,
            rotated_wall_loops: Vec::new(),
            max_wall_loops,
            max_infill_areas,
            max_seam_candidates,
            max_rotated_wall_loops,
            current_origin: None,
            wall_loop_origins: Vec::new(),
            infill_areas_origins: Vec::new(),
            seam_candidate_origins: Vec::new(),
            rotated_wall_loop_origins: Vec::new(),
        }
    }

    /// Set the explicit origin for the region the guest is currently
    /// iterating. The origin is attached to every subsequent per-item
    /// perimeter output push (`push_wall_loop`, `set_infill_areas`,
    /// `push_seam_candidate`, `push_reordered_wall_loop`) as a parallel
    /// `*_origins` entry, and is forwarded to the host via the WIT
    /// `set-current-origin` method by the macro drain (Step 3).
    ///
    /// Pure setter — does not return `Result`. Call once per region before
    /// pushing that region's perimeter output. The host `touch_*` fallback
    /// chain remains as defence-in-depth when no explicit origin is set.
    pub fn begin_region(
        &mut self,
        object_id: &str,
        region_id: u64,
        variant_chain: &[(String, PaintValue)],
    ) {
        self.current_origin = Some(RegionOrigin {
            object_id: object_id.to_string(),
            region_id,
            variant_chain: variant_chain.to_vec(),
        });
    }

    /// Push a wall loop.
    pub fn push_wall_loop(&mut self, loop_: WallLoop) -> Result<(), String> {
        if let Some(limit) = self.max_wall_loops {
            if self.wall_loops.len() >= limit {
                return Err(format!("builder at capacity: wall_loops (limit={limit})"));
            }
        }
        self.wall_loops.push(loop_);
        self.wall_loop_origins.push(self.current_origin.clone());
        Ok(())
    }

    /// Append infill areas (per-call accumulation).
    ///
    /// Pre-fix this method REPLACED `self.infill_areas`, which meant a
    /// perimeters guest that called `set_infill_areas` once per region
    /// (the painted-slice / multi-region case) silently lost every region
    /// except the LAST in dispatch order — producing the visible "missing
    /// infill across internal painted regions" symptom on
    /// `resources/cube_4color.3mf`. The marshal layer (`marshal/out.rs`)
    /// now drains one entry per call into the matching origin bucket, so
    /// per-region infill areas survive the round trip end-to-end.
    pub fn set_infill_areas(&mut self, areas: Vec<ExPolygon>) -> Result<(), String> {
        if let Some(limit) = self.max_infill_areas {
            if areas.len() > limit {
                return Err(format!("builder at capacity: infill_areas (limit={limit})"));
            }
        }
        self.infill_areas.push(areas);
        self.infill_areas_origins.push(self.current_origin.clone());
        Ok(())
    }

    /// Push a seam candidate.
    pub fn push_seam_candidate(&mut self, pos: Point3, score: f32) -> Result<(), String> {
        if let Some(limit) = self.max_seam_candidates {
            if self.seam_candidates.len() >= limit {
                return Err(format!(
                    "builder at capacity: seam_candidates (limit={limit})"
                ));
            }
        }
        self.seam_candidates.push((pos, score));
        self.seam_candidate_origins
            .push(self.current_origin.clone());
        Ok(())
    }

    /// Set the resolved seam position.
    pub fn set_resolved_seam(
        &mut self,
        point: Point3WithWidth,
        wall_index: u32,
    ) -> Result<(), String> {
        self.resolved_seam = Some(SeamPosition { point, wall_index });
        self.resolved_seam_origin = self.current_origin.clone();
        Ok(())
    }

    /// Push a wall loop with the seam at points[0] (rotated).
    ///
    /// Used by seam-placer during `Layer::PerimetersPostProcess` to commit
    /// seam-first wall loop geometry. The `pos` and `wall_index` are
    /// the resolved seam reference; the `rotated_loop` contains the
    /// wall loop with path.points[0] as the seam vertex.
    ///
    /// When the SDK builder is drained back to the WIT boundary, this
    /// emits via `perimeter-output-builder.push-reordered-wall-loop`.
    pub fn push_reordered_wall_loop(
        &mut self,
        pos: Point3WithWidth,
        wall_index: u32,
        loop_: WallLoop,
    ) -> Result<(), String> {
        if let Some(limit) = self.max_rotated_wall_loops {
            if self.rotated_wall_loops.len() >= limit {
                return Err(format!(
                    "builder at capacity: rotated_wall_loops (limit={limit})"
                ));
            }
        }
        self.rotated_wall_loops.push((pos, wall_index, loop_));
        self.rotated_wall_loop_origins
            .push(self.current_origin.clone());
        Ok(())
    }

    /// Get all wall loops (for testing).
    #[doc(hidden)]
    pub fn wall_loops(&self) -> &[WallLoop] {
        &self.wall_loops
    }

    /// Get the rotated wall loops (for testing).
    #[doc(hidden)]
    pub fn rotated_wall_loops(&self) -> &[(Point3WithWidth, u32, WallLoop)] {
        &self.rotated_wall_loops
    }

    /// Get the infill areas (for testing).
    ///
    /// Returns one slice per `set_infill_areas` call (a slice-of-slices).
    /// Pre-fix this returned a single `&[ExPolygon]` (the union/flatten of
    /// all per-call entries), which masked the per-region structure that
    /// the host marshal layer relies on for correct bucketing.
    #[doc(hidden)]
    pub fn infill_areas(&self) -> &[Vec<ExPolygon>] {
        &self.infill_areas
    }

    /// Get all seam candidates (for testing).
    #[doc(hidden)]
    pub fn seam_candidates(&self) -> &[(Point3, f32)] {
        &self.seam_candidates
    }

    /// Get the resolved seam (for testing).
    #[doc(hidden)]
    pub fn resolved_seam(&self) -> Option<&SeamPosition> {
        self.resolved_seam.as_ref()
    }

    /// Get the region origin the resolved seam was emitted for (for testing).
    #[doc(hidden)]
    pub fn resolved_seam_origin(&self) -> Option<&RegionOrigin> {
        self.resolved_seam_origin.as_ref()
    }

    /// Get the current explicit region origin (for testing).
    #[doc(hidden)]
    pub fn current_origin(&self) -> Option<&RegionOrigin> {
        self.current_origin.as_ref()
    }

    /// Get the per-`push_wall_loop` origin tags (for testing).
    #[doc(hidden)]
    pub fn wall_loop_origins(&self) -> &[Option<RegionOrigin>] {
        &self.wall_loop_origins
    }

    /// Get the per-`set_infill_areas` origin tags (for testing).
    #[doc(hidden)]
    pub fn infill_areas_origins(&self) -> &[Option<RegionOrigin>] {
        &self.infill_areas_origins
    }

    /// Get the per-`push_seam_candidate` origin tags (for testing).
    #[doc(hidden)]
    pub fn seam_candidate_origins(&self) -> &[Option<RegionOrigin>] {
        &self.seam_candidate_origins
    }

    /// Get the per-`push_reordered_wall_loop` origin tags (for testing).
    #[doc(hidden)]
    pub fn rotated_wall_loop_origins(&self) -> &[Option<RegionOrigin>] {
        &self.rotated_wall_loop_origins
    }
}

impl Default for PerimeterOutputBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for PerimeterOutputBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PerimeterOutputBuilder")
            .field("wall_loops", &self.wall_loops.len())
            .field("infill_areas", &self.infill_areas.len())
            .field("seam_candidates", &self.seam_candidates.len())
            .field("resolved_seam", &self.resolved_seam.is_some())
            .field("rotated_wall_loops", &self.rotated_wall_loops.len())
            .finish()
    }
}

/// Builder for support output.
///
/// Matches WIT `resource support-output-builder` from ir-types.wit.
/// Methods return Result<(), String> to match WIT error handling.
pub struct SupportOutputBuilder {
    support_paths: Vec<ExtrusionPath3D>,
    interface_paths: Vec<(ExtrusionPath3D, bool)>, // (path, is_top_interface)
    raft_paths: Vec<ExtrusionPath3D>,
    max_support_paths: Option<usize>,
    max_interface_paths: Option<usize>,
    max_raft_paths: Option<usize>,
    current_origin: Option<RegionOrigin>,
    support_path_origins: Vec<Option<RegionOrigin>>,
    interface_path_origins: Vec<Option<RegionOrigin>>,
    raft_path_origins: Vec<Option<RegionOrigin>>,
}

impl SupportOutputBuilder {
    /// Create a new SupportOutputBuilder with no capacity limits.
    pub fn new() -> Self {
        Self {
            support_paths: Vec::new(),
            interface_paths: Vec::new(),
            raft_paths: Vec::new(),
            max_support_paths: None,
            max_interface_paths: None,
            max_raft_paths: None,
            current_origin: None,
            support_path_origins: Vec::new(),
            interface_path_origins: Vec::new(),
            raft_path_origins: Vec::new(),
        }
    }

    /// Create a builder with per-collection capacity limits.
    ///
    /// When a push exceeds its limit the method returns
    /// `Err("builder at capacity: <collection> (limit=N)")`.
    /// Pass `None` for any collection to leave it unbounded.
    ///
    /// `push_interface_path` and `push_base_interface_path` share the
    /// `interface_paths` collection, so `max_interface_paths` bounds both.
    pub fn with_capacity(
        max_support_paths: Option<usize>,
        max_interface_paths: Option<usize>,
        max_raft_paths: Option<usize>,
    ) -> Self {
        Self {
            support_paths: Vec::new(),
            interface_paths: Vec::new(),
            raft_paths: Vec::new(),
            max_support_paths,
            max_interface_paths,
            max_raft_paths,
            current_origin: None,
            support_path_origins: Vec::new(),
            interface_path_origins: Vec::new(),
            raft_path_origins: Vec::new(),
        }
    }

    /// Set the explicit origin for the region the guest is currently
    /// iterating. The origin is attached to every subsequent per-item
    /// support output push (`push_support_path`, `push_interface_path`,
    /// `push_raft_path`) as a parallel `*_origins` entry, and is
    /// forwarded to the host via the WIT `set-current-origin` method by
    /// the macro drain.
    ///
    /// Pure setter — does not return `Result`. Call once per region before
    /// pushing that region's support output. The host `touch_*` fallback
    /// chain remains as defence-in-depth when no explicit origin is set.
    pub fn begin_region(
        &mut self,
        object_id: &str,
        region_id: u64,
        variant_chain: &[(String, PaintValue)],
    ) {
        self.current_origin = Some(RegionOrigin {
            object_id: object_id.to_string(),
            region_id,
            variant_chain: variant_chain.to_vec(),
        });
    }

    /// Push a support path.
    pub fn push_support_path(&mut self, path: ExtrusionPath3D) -> Result<(), String> {
        if let Some(limit) = self.max_support_paths {
            if self.support_paths.len() >= limit {
                return Err(format!(
                    "builder at capacity: support_paths (limit={limit})"
                ));
            }
        }
        self.support_paths.push(path);
        self.support_path_origins.push(self.current_origin.clone());
        Ok(())
    }

    /// Push an interface path.
    pub fn push_interface_path(
        &mut self,
        path: ExtrusionPath3D,
        is_top_interface: bool,
    ) -> Result<(), String> {
        if let Some(limit) = self.max_interface_paths {
            if self.interface_paths.len() >= limit {
                return Err(format!(
                    "builder at capacity: interface_paths (limit={limit})"
                ));
            }
        }
        self.interface_paths.push((path, is_top_interface));
        self.interface_path_origins
            .push(self.current_origin.clone());
        Ok(())
    }

    /// Push a base-interface path.
    ///
    /// Shares the `interface_paths` / `interface_path_origins` collections
    /// with [`Self::push_interface_path`], so `max_interface_paths` bounds
    /// this push too — limiting only the other entry point would leave a
    /// one-call bypass.
    pub fn push_base_interface_path(
        &mut self,
        path: ExtrusionPath3D,
        is_top_interface: bool,
    ) -> Result<(), String> {
        if let Some(limit) = self.max_interface_paths {
            if self.interface_paths.len() >= limit {
                return Err(format!(
                    "builder at capacity: interface_paths (limit={limit})"
                ));
            }
        }
        self.interface_paths.push((path, is_top_interface));
        self.interface_path_origins
            .push(self.current_origin.clone());
        Ok(())
    }

    /// Push a raft path.
    pub fn push_raft_path(&mut self, path: ExtrusionPath3D) -> Result<(), String> {
        if let Some(limit) = self.max_raft_paths {
            if self.raft_paths.len() >= limit {
                return Err(format!("builder at capacity: raft_paths (limit={limit})"));
            }
        }
        self.raft_paths.push(path);
        self.raft_path_origins.push(self.current_origin.clone());
        Ok(())
    }

    /// Get all support paths (for testing).
    #[doc(hidden)]
    pub fn support_paths(&self) -> &[ExtrusionPath3D] {
        &self.support_paths
    }

    /// Get all interface paths (for testing).
    #[doc(hidden)]
    pub fn interface_paths(&self) -> &[(ExtrusionPath3D, bool)] {
        &self.interface_paths
    }

    /// Get all raft paths (for testing).
    #[doc(hidden)]
    pub fn raft_paths(&self) -> &[ExtrusionPath3D] {
        &self.raft_paths
    }

    #[doc(hidden)]
    pub fn current_origin(&self) -> Option<&RegionOrigin> {
        self.current_origin.as_ref()
    }
    #[doc(hidden)]
    pub fn support_path_origins(&self) -> &[Option<RegionOrigin>] {
        &self.support_path_origins
    }
    #[doc(hidden)]
    pub fn interface_path_origins(&self) -> &[Option<RegionOrigin>] {
        &self.interface_path_origins
    }
    #[doc(hidden)]
    pub fn raft_path_origins(&self) -> &[Option<RegionOrigin>] {
        &self.raft_path_origins
    }
}

impl Default for SupportOutputBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for SupportOutputBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SupportOutputBuilder")
            .field("support_paths", &self.support_paths.len())
            .field("interface_paths", &self.interface_paths.len())
            .field("raft_paths", &self.raft_paths.len())
            .finish()
    }
}
