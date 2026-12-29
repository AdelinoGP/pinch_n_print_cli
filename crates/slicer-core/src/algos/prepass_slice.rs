// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Slicing.cpp
// Additional portion (bridge-orientation detection, `detect_bridging_direction_deg`
// and `floating_edges_of_gated_area`): src/libslic3r/BridgeDetector.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Pre-pass slicing algorithms.
//!
//! Produces `SliceIR` for a single layer by slicing object meshes at a given Z.

use std::collections::HashMap;
use std::fmt;

use crate::polygon_ops::{
    clip_polylines, difference, intersection, offset, opening_ex, OffsetJoinType,
};
use crate::slice_mesh_ex;
use crate::slice_mesh_ex_with_mode;
use crate::triangle_mesh_slicer::{apply_slice_closing_radius, close_holes_in_expolygons};
use slicer_ir::{
    ConfigValue, ExPolygon, GlobalLayer, IndexedTriangleSet, MeshIR, ObjectId, ObjectMesh, Point2,
    Polygon, RegionKey, RegionMapIR, ResolvedConfig, SliceIR, SlicedRegion, SlicingMode,
    CURRENT_SLICE_IR_SCHEMA_VERSION,
};

use slicer_ir::BlackboardError;

/// Structured failures for the host built-in `PrePass::Slice` stage.
#[derive(Debug, Clone, PartialEq)]
pub enum LayerSliceError {
    /// A layer referenced an `ObjectId` that is not present in `MeshIR`.
    UnknownObject {
        /// Layer that referenced the unknown object.
        layer_index: u32,
        /// The missing object identifier.
        object_id: ObjectId,
    },
    /// Canonical `compute_slice_z` rejected `lo + zaa_min_z` because it falls
    /// outside the layer band `[lo, hi]` (`RuntimeError("Bad min Z value")`).
    InvalidZaaMinZ {
        /// Object whose enabled region carried the offending `zaa_min_z`.
        object_id: ObjectId,
        /// Layer index whose band was violated.
        layer_index: u32,
        /// The offending `zaa_min_z` offset (mm).
        z_offset: f32,
        /// Layer band bottom (mm).
        lo: f32,
        /// Layer band top (mm).
        hi: f32,
    },
    /// `commit_slice_builtin` could not commit the produced Vec — typically
    /// because `PrePass::Slice` was committed twice for the same print.
    Blackboard(BlackboardError),
    /// `PrePass::Slice` was invoked before `PrePass::LayerPlanning` committed
    /// `LayerPlanIR`.
    MissingLayerPlan,
    /// The region's resolved config carried an invalid `slicing_mode` value.
    InvalidSlicingMode {
        /// Object whose region config carried the invalid value.
        object_id: ObjectId,
        /// Structured rejection message naming the key and bad value.
        message: String,
    },
}

impl fmt::Display for LayerSliceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownObject {
                layer_index,
                object_id,
            } => write!(
                f,
                "PrePass::Slice at layer {layer_index} references unknown object '{object_id}'"
            ),
            Self::InvalidZaaMinZ {
                object_id,
                layer_index,
                z_offset,
                lo,
                hi,
            } => write!(
                f,
                "Bad min Z value: zaa_min_z {z_offset} mm puts object '{object_id}' layer \
                 {layer_index} slice plane outside [{lo}, {hi}]"
            ),
            Self::Blackboard(inner) => write!(f, "PrePass::Slice blackboard error: {inner}"),
            Self::MissingLayerPlan => write!(
                f,
                "PrePass::Slice ran before PrePass::LayerPlanning committed LayerPlanIR"
            ),
            Self::InvalidSlicingMode { object_id, message } => write!(
                f,
                "PrePass::Slice object '{object_id}' has an invalid slicing_mode: {message}"
            ),
        }
    }
}

/// Error from the pure [`zaa_slice_plane_z`] helper.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InvalidZaaMinZError {
    /// The offending `zaa_min_z` offset (mm).
    pub z_offset: f32,
    /// Layer band bottom (mm).
    pub lo: f32,
    /// Layer band top (mm).
    pub hi: f32,
}

impl fmt::Display for InvalidZaaMinZError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Bad min Z value: zaa_min_z {} mm outside layer band [{}, {}]",
            self.z_offset, self.lo, self.hi
        )
    }
}

impl std::error::Error for InvalidZaaMinZError {}

impl From<BlackboardError> for LayerSliceError {
    fn from(value: BlackboardError) -> Self {
        Self::Blackboard(value)
    }
}

impl std::error::Error for LayerSliceError {}

// ============================================================================
// Internal geometry helpers
// ============================================================================

/// A copy of `object`'s mesh with its transform baked into every vertex, so it
/// is sliced in world/global space.
///
/// `PrePass::Slice` must slice world-space geometry: the whole-set bridge
/// classifier diffs one world-space cross-section against the next, and
/// `PrePass::OverhangAnnotation` derives its overhang bands from these slices —
/// slicing local-space here would desync the two for any non-identity transform
/// (e.g. slicing a translated object at a global-space layer Z would miss the
/// mesh entirely). For an identity transform this is a vertex-wise copy, so
/// slice output is bit-identical.
///
/// Public because `PrePass::SupportAnalysis` takes the same world-space
/// cross-section at each layer's print plane for
/// `SupportAnalysisIR::print_plane_occupancy`; the exact-Z query service the
/// host gate validates with uses the identical transform.
pub fn object_world_mesh(object: &ObjectMesh) -> IndexedTriangleSet {
    IndexedTriangleSet {
        vertices: object
            .mesh
            .vertices
            .iter()
            .map(|p| crate::transform_point3(&object.transform.matrix, *p))
            .collect(),
        indices: object.mesh.indices.clone(),
    }
}

// ============================================================================
// classify_unsupported_bridge_areas
// ============================================================================

/// Canonical OrcaSlicer's unsupported-bottom classification.
///
/// `PrintObject::detect_surfaces_type` labels **every** bottom area the layer
/// below does not cover as `stBottomBridge`:
///
/// ```text
/// bottom = opening_ex(
///     diff_ex(slices, lower_slices, ApplySafetyOffset::Yes),
///     external_perimeter_width / 10)
/// ```
///
/// This function applies that rule to the region's whole unsupported bottom
/// set. `current_raw` and `previous_raw` are this object's raw (pre-closing)
/// cross-sections; `region.infill_areas` is the region's printable area at this
/// stage, as in canonical's per-region slice. A missing previous layer
/// (`previous_raw == None`) is canonical's `lower_layer == nullptr` case: the
/// bottom is `stBottom`, never a bridge, so any existing candidates are
/// cleared.
///
/// `external_perimeter_width_mm` must be positive; callers resolve it through
/// [`resolve_external_perimeter_width_mm`].
pub fn classify_unsupported_bridge_areas(
    region: &mut SlicedRegion,
    current_raw: &[ExPolygon],
    previous_raw: Option<&[ExPolygon]>,
    external_perimeter_width_mm: f32,
) {
    let bridged = match previous_raw {
        None => Vec::new(),
        Some(previous_raw) => {
            // Canonical `ApplySafetyOffset::Yes`: inflate the lower set by one
            // unit so boundary-coincident material is not labelled a bridge.
            let safety_offset = offset(
                previous_raw,
                SCALED_EPSILON_MM,
                OffsetJoinType::Square,
                SAFETY_OFFSET_ARC_TOLERANCE_MM,
            );
            let unsupported = difference(current_raw, &safety_offset);
            if unsupported.is_empty() {
                Vec::new()
            } else {
                // Clip to this region's printable area, then apply canonical's
                // opening. Every component that survives is kept in full.
                let unsupported_in_region = intersection(&unsupported, &region.infill_areas);
                if unsupported_in_region.is_empty() {
                    Vec::new()
                } else {
                    opening_ex(
                        &unsupported_in_region,
                        0.1 * external_perimeter_width_mm as f64,
                        OffsetJoinType::Miter,
                        BRIDGE_OPENING_MITER_LIMIT,
                    )
                }
            }
        }
    };

    region.is_bridge = !bridged.is_empty();
    region.bridge_areas = bridged;
}

/// Whole-print unsupported-bottom classification over committed slices
/// (packet 60, D3).
///
/// Runs [`classify_unsupported_bridge_areas`] on every region of `slices`
/// with canonical `PrintObject::detect_surfaces_type`'s inputs: the current
/// layer's printable slices (the union of the object's `region.polygons`, i.e.
/// post-`slice_closing_radius` geometry, canonical `layerm->slices`) against
/// the previous layer's reference footprint
/// ([`SliceIR::object_reference_footprint`], canonical `lower_layer->lslices`),
/// clipped to `region.infill_areas`.
///
/// `slices` must be in layer-plan order, one entry per global layer, as
/// `PrePass::Slice` commits them; "previous layer" is the preceding entry. An
/// object absent from the preceding entry (or the first entry) is canonical's
/// `lower_layer == nullptr` case and is never a bridge.
///
/// The external-perimeter width comes from the region's `RegionMapIR` entry
/// through [`resolve_external_perimeter_width_mm`]; a region with no entry
/// (or no map) takes [`DEFAULT_LINE_WIDTH_MM`], the same fallback
/// `PrePass::Slice` used before the relocation.
pub fn classify_unsupported_bridges_in_slices(
    slices: &mut [SliceIR],
    region_map: Option<&RegionMapIR>,
) {
    use rayon::prelude::*;

    // Immutable per-layer inputs, built before any write so the per-layer
    // classification below reads only this snapshot and is order-independent.
    // `current_by_layer[i]` is the union input of layer `i`'s printable slices
    // per object; `footprint_by_layer[i]` is layer `i`'s reference footprint.
    let mut current_by_layer: Vec<HashMap<ObjectId, Vec<ExPolygon>>> =
        Vec::with_capacity(slices.len());
    let mut footprint_by_layer: Vec<HashMap<ObjectId, Vec<ExPolygon>>> =
        Vec::with_capacity(slices.len());
    for slice in slices.iter() {
        let mut current: HashMap<ObjectId, Vec<ExPolygon>> = HashMap::new();
        for region in &slice.regions {
            current
                .entry(region.object_id.clone())
                .or_default()
                .extend(region.polygons.iter().cloned());
        }
        let footprint = current
            .keys()
            .map(|object_id| {
                (
                    object_id.clone(),
                    slice.object_reference_footprint(object_id),
                )
            })
            .collect();
        current_by_layer.push(current);
        footprint_by_layer.push(footprint);
    }

    slices.par_iter_mut().enumerate().for_each(|(i, slice)| {
        let global_layer_index = slice.global_layer_index;
        let previous = i.checked_sub(1).map(|prev| &footprint_by_layer[prev]);
        for region in &mut slice.regions {
            let external_perimeter_width_mm = region_map
                .and_then(|rm| {
                    let key = RegionKey {
                        global_layer_index,
                        object_id: region.object_id.clone(),
                        region_id: region.region_id,
                        variant_chain: region.variant_chain.clone(),
                    };
                    rm.entries
                        .contains_key(&key)
                        .then(|| resolve_external_perimeter_width_mm(rm.config_for(&key)))
                })
                .unwrap_or(DEFAULT_LINE_WIDTH_MM);
            let current = current_by_layer[i]
                .get(&region.object_id)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let lower = previous
                .and_then(|map| map.get(&region.object_id))
                .map(Vec::as_slice);
            classify_unsupported_bridge_areas(region, current, lower, external_perimeter_width_mm);
        }
    });
}

// ============================================================================
// detect_bridging_direction_deg
// ============================================================================

/// Growth applied to the raw anchors before floating-edge extraction.
///
/// Canonical OrcaSlicer expands anchors by `SCALED_EPSILON`, where canonical
/// `EPSILON` = 1e-4 mm == exactly 1 internal unit (1 unit = 100 nm). The
/// polyline-difference below is expressed as an intersection against the
/// complement of the grown anchors via [`clip_polylines`], which pre-inflates
/// its clip universe by 1 unit — shrinking the anchor holes back by 1 unit.
/// Growing by two extra units makes the NET anchor growth exactly 2 units
/// (200 nm).
///
/// The invariant that matters is canonical's `anchor_growth > safety_offset`:
/// canonical grows by 100 nm while
/// [`classify_unsupported_bridge_areas`] inflates the lower set by
/// `ClipperSafetyOffset` = 10 nm, a 10:1 ratio that leaves every classified
/// anchor edge 90 nm *strictly inside* the grown anchors. Here both quantities
/// are expressed in the same constant, so the growth must be strictly greater
/// than the one-unit [`SCALED_EPSILON_MM`] safety offset; otherwise the
/// anchor-adjacent boundary of `bridge_areas` lands exactly *on* the grown
/// anchor boundary, `clip_polylines` keeps that on-boundary span (which it
/// must, to honour AC-5's "collinear with a clip edge counts as inside"), and
/// the 20 mm anchor edges of a Calicat-style bridge are scored as floating
/// candidates that outvote the genuine span — flipping
/// `bridge_orientation_deg` from canonical 90° to 0° (Calicat Z=3.2 and
/// layers 63..75, packet 60 Step 4 regression).
///
/// Two NET units is also the fixpoint on Calicat: at one NET unit Z=3.2 keeps
/// 32 floating candidates and scores 0°, while at two it scores canonical 90°
/// (matching OrcaSlicer's `;TYPE:Bridge` rows) and layers 63..75 drop from 8
/// candidates to 4. Those four are the square rim's own sides, where
/// `sum|dx| == sum|dy|` exactly, so their winner is decided by ADR-0061's
/// smallest-quantized-angle tie-break (0°) rather than by this growth. A third
/// unit (`4.0e-4`) was measured and changes neither those layers nor
/// Z=3.2's 90°, so this stays at the smallest value satisfying the invariant.
const BRIDGE_ANCHOR_GROWTH_MM: f32 = 3.0e-4;

/// Quantization key multiplier for candidate-normal dedup, matching
/// canonical's `ceil(atan2(n.y, n.x) * 1000.0)` (radians x 1000, ceiled).
const ORIENTATION_QUANTIZATION_SCALE: f64 = 1000.0;

/// Canonical covariance threshold for the axis-aligned principal-component
/// shortcut (canonical `EPSILON` = 1e-4, mirrored as-is).
const COVARIANCE_AXIS_ALIGNED_EPSILON: f64 = 1e-4;

/// Extract the floating (non-anchored) boundary segments of a gated bridge
/// area, as canonical's polyline-difference of the overhang boundary against
/// `expand(anchors, SCALED_EPSILON)`.
///
/// `gated_area` is the already-differenced overhang area
/// (`difference(to_cover, anchors)`); `anchors` are the RAW, unexpanded
/// anchor polygons. Boundary segments lying on an anchor boundary are inside
/// the 1-unit growth and are absorbed; everything else is returned as
/// directed `(from, to)` segments following contour winding.
///
/// `pub` as part of this crate's algo surface (like its neighbors) so tests
/// can observe candidate counts directly.
pub fn floating_edges_of_gated_area(
    gated_area: &[ExPolygon],
    anchors: &[ExPolygon],
) -> Vec<(Point2, Point2)> {
    // Boundary rings (outer contours + holes) as closed polylines.
    let mut rings: Vec<Vec<Point2>> = Vec::new();
    for ex in gated_area {
        for poly in std::iter::once(&ex.contour).chain(ex.holes.iter()) {
            if poly.points.len() >= 2 {
                let mut ring = poly.points.clone();
                ring.push(poly.points[0]);
                rings.push(ring);
            }
        }
    }
    if rings.is_empty() {
        return Vec::new();
    }

    let grown_anchors = offset(anchors, BRIDGE_ANCHOR_GROWTH_MM, OffsetJoinType::Miter, 0.0);
    let kept: Vec<Vec<Point2>> = if grown_anchors.is_empty() {
        rings
    } else {
        // Polyline-difference against the grown anchors, expressed as an
        // intersection with their complement inside a generous bounding box
        // (`clip_polylines` performs open-path intersection only).
        let mut min = Point2 {
            x: i64::MAX,
            y: i64::MAX,
        };
        let mut max = Point2 {
            x: i64::MIN,
            y: i64::MIN,
        };
        for ring in &rings {
            for p in ring {
                min.x = min.x.min(p.x);
                min.y = min.y.min(p.y);
                max.x = max.x.max(p.x);
                max.y = max.y.max(p.y);
            }
        }
        const PAD_UNITS: i64 = 10_000; // 1 mm
        let bbox = ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2 {
                        x: min.x - PAD_UNITS,
                        y: min.y - PAD_UNITS,
                    },
                    Point2 {
                        x: max.x + PAD_UNITS,
                        y: min.y - PAD_UNITS,
                    },
                    Point2 {
                        x: max.x + PAD_UNITS,
                        y: max.y + PAD_UNITS,
                    },
                    Point2 {
                        x: min.x - PAD_UNITS,
                        y: max.y + PAD_UNITS,
                    },
                ],
            },
            holes: vec![],
        };
        let complement = difference(&[bbox], &grown_anchors);
        if complement.is_empty() {
            return Vec::new();
        }
        clip_polylines(&rings, &complement)
    };

    let mut segments = Vec::new();
    for polyline in &kept {
        for w in polyline.windows(2) {
            if w[0] != w[1] {
                segments.push((w[0], w[1]));
            }
        }
    }
    segments
}

/// Convert a direction vector to degrees in the half-open range [0, 180).
fn direction_deg(dx: f64, dy: f64) -> f32 {
    dy.atan2(dx).to_degrees().rem_euclid(180.0) as f32
}

/// Canonical empty-candidate fallback: principal components of the overhang
/// area via triangle-fan signed-area moment accumulation (each contour fanned
/// from its first point, every fan triangle weighted by the sign of
/// `cross(p1 - p0, p2 - p1)`). Returns the MINOR axis as degrees in [0, 180).
/// Fully-degenerate input (signed area <= 0) falls back to canonical `{1, 0}`
/// -> 0.0 degrees.
fn principal_minor_axis_deg(overhang: &[ExPolygon]) -> f32 {
    let mut area = 0.0_f64;
    let (mut mx, mut my) = (0.0_f64, 0.0_f64);
    let (mut ixx, mut iyy, mut ixy) = (0.0_f64, 0.0_f64, 0.0_f64);

    for ex in overhang {
        for poly in std::iter::once(&ex.contour).chain(ex.holes.iter()) {
            let pts = &poly.points;
            if pts.len() < 3 {
                continue;
            }
            let p0 = (pts[0].x as f64, pts[0].y as f64);
            for w in pts.windows(2).skip(1) {
                let p1 = (w[0].x as f64, w[0].y as f64);
                let p2 = (w[1].x as f64, w[1].y as f64);
                let signed_double_area =
                    (p1.0 - p0.0) * (p2.1 - p1.1) - (p1.1 - p0.1) * (p2.0 - p1.0);
                let a = 0.5 * signed_double_area;
                if a == 0.0 {
                    continue;
                }
                let sx = p0.0 + p1.0 + p2.0;
                let sy = p0.1 + p1.1 + p2.1;
                area += a;
                mx += a * sx / 3.0;
                my += a * sy / 3.0;
                ixx += a / 12.0 * (sx * sx + p0.0 * p0.0 + p1.0 * p1.0 + p2.0 * p2.0);
                iyy += a / 12.0 * (sy * sy + p0.1 * p0.1 + p1.1 * p1.1 + p2.1 * p2.1);
                ixy += a / 12.0 * (sx * sy + p0.0 * p0.1 + p1.0 * p1.1 + p2.0 * p2.1);
            }
        }
    }

    if area <= 0.0 {
        return 0.0; // canonical fully-degenerate fallback: {1, 0}.
    }

    let cx = mx / area;
    let cy = my / area;
    let cxx = ixx / area - cx * cx;
    let cyy = iyy / area - cy * cy;
    let cxy = ixy / area - cx * cy;

    if cxy.abs() < COVARIANCE_AXIS_ALIGNED_EPSILON {
        // Axis-aligned shortcut: diagonal variances sorted larger-first; the
        // MINOR axis is the smaller-variance axis.
        let minor = if cxx <= cyy { (1.0, 0.0) } else { (0.0, 1.0) };
        direction_deg(minor.0, minor.1)
    } else {
        // Closed-form 2x2 eigendecomposition, eigenpairs sorted major-first;
        // take the MINOR eigenvector (smaller eigenvalue).
        let half_trace = 0.5 * (cxx + cyy);
        let half_diff = 0.5 * (cxx - cyy);
        let root = (half_diff * half_diff + cxy * cxy).sqrt();
        let lambda_minor = half_trace - root;
        // Eigenvector candidates for lambda_minor; pick the stabler one.
        let a = (cxy, lambda_minor - cxx);
        let b = (lambda_minor - cyy, cxy);
        let (vx, vy) = if a.0 * a.0 + a.1 * a.1 >= b.0 * b.0 + b.1 * b.1 {
            a
        } else {
            b
        };
        let len = vx.hypot(vy);
        if len == 0.0 {
            0.0 // numerically isotropic: canonical {1, 0}.
        } else {
            direction_deg(vx / len, vy / len)
        }
    }
}

/// Bridge-orientation detection: a faithful port of canonical OrcaSlicer's
/// active inline `detect_bridging_direction` overload pair declared in
/// `BridgeDetector.hpp` (the active call path is `LayerRegion::
/// process_external_surfaces`, `LayerRegion.cpp`), polygons-overload feeding
/// the lines-overload scoring.
///
/// Pipeline: `overhang = difference(to_cover, anchors)`; floating edges =
/// [`floating_edges_of_gated_area`]; candidate normals are the RIGHT normal
/// `(dy, -dx)` of each floating edge, unit-normalized and deduped by the
/// quantization key `ceil(atan2(n.y, n.x) * 1000)` keeping the first-seen
/// normal per key. Cost of a candidate is the sum of `|edge . n|` over ALL
/// floating edges with the edge vector UNNORMALIZED (cost embeds edge
/// length). The winner is the minimal-cost candidate; exact-cost ties resolve
/// to the SMALLEST quantized-angle key (ADR-0061, intentional deterministic
/// divergence from canonical's hash-iteration order). The returned direction
/// is the winning normal flipped — `dir = (n.y, -n.x)`, parallel to the
/// winning floating edge — converted once to degrees mod 180 in [0, 180).
///
/// Empty candidate sets fall back to the principal-component minor axis of
/// the overhang area; fully-degenerate input yields canonical `{1, 0}` ->
/// 0.0 degrees (never NaN, never panics).
///
/// Pure and deterministic. Consumed by
/// [`update_external_bridge_orientation`] during `PrePass::ShellClassification`.
pub fn detect_bridging_direction_deg(to_cover: &[ExPolygon], anchors: &[ExPolygon]) -> f32 {
    // Clipper2 boolean ops with an empty clip set do not reliably return the
    // subject, so short-circuit the no-anchor case.
    let overhang = if anchors.is_empty() {
        to_cover.to_vec()
    } else {
        difference(to_cover, anchors)
    };
    let floating = floating_edges_of_gated_area(&overhang, anchors);

    // Candidate set: right normal (dy, -dx) of each floating edge,
    // unit-normalized, deduped by quantized angle (first-seen wins).
    let mut edges: Vec<(f64, f64)> = Vec::with_capacity(floating.len());
    let mut candidates: Vec<(i64, f64, f64)> = Vec::new();
    // First-seen dedup by key; the set only replaces the linear `any` scan,
    // so `candidates` keeps the identical order and contents.
    let mut seen_keys: std::collections::HashSet<i64> =
        std::collections::HashSet::with_capacity(floating.len());
    for (from, to) in &floating {
        let dx = (to.x - from.x) as f64;
        let dy = (to.y - from.y) as f64;
        let len = dx.hypot(dy);
        if len == 0.0 {
            continue;
        }
        edges.push((dx, dy));
        let nx = dy / len;
        let ny = -dx / len;
        // Canonicalize negative zero so atan2 takes its (+0, -1) -> +pi
        // branch rather than -pi; keeps every quantization key on the
        // canonical (-pi, pi] atan2 range. Required by ADR-0061's
        // "Key-space well-definedness" section: under the smallest-key
        // tie-break, signed-zero keys would order geometrically identical
        // normals 2*pi apart and invert tie outcomes.
        let nx = if nx == 0.0 { 0.0 } else { nx };
        let ny = if ny == 0.0 { 0.0 } else { ny };
        let key = (ny.atan2(nx) * ORIENTATION_QUANTIZATION_SCALE).ceil() as i64;
        if seen_keys.insert(key) {
            candidates.push((key, nx, ny));
        }
    }

    if candidates.is_empty() {
        return principal_minor_axis_deg(&overhang);
    }

    let (_, nx, ny) = min_cost_bridging_candidate(&edges, &candidates);

    // Return direction = winning normal flipped: parallel to the winning
    // floating edge, in degrees mod 180, half-open [0, 180).
    direction_deg(ny, -nx)
}

/// Exact scoring objective of [`detect_bridging_direction_deg`]: the sum of
/// `|edge . n|` over every floating edge, in edge order. Both the brute-force
/// reference and the pruned selector call this one function, so the value a
/// candidate is ranked by is bit-for-bit the same in either path.
fn bridging_candidate_cost(edges: &[(f64, f64)], nx: f64, ny: f64) -> f64 {
    edges
        .iter()
        .map(|&(dx, dy)| (dx * nx + dy * ny).abs())
        .sum()
}

/// Brute-force reference selector: the minimal-cost candidate, exact-cost ties
/// resolved to the smallest quantized-angle key (ADR-0061). `O(C × E)`.
///
/// Kept as the oracle [`min_cost_bridging_candidate`] is tested against.
#[doc(hidden)]
pub fn min_cost_bridging_candidate_reference(
    edges: &[(f64, f64)],
    candidates: &[(i64, f64, f64)],
) -> (i64, f64, f64) {
    let mut best: Option<(i64, f64, f64)> = None; // (key, nx, ny) at min cost
    let mut best_cost = f64::INFINITY;
    for &(key, nx, ny) in candidates {
        let cost = bridging_candidate_cost(edges, nx, ny);
        let wins = match best {
            None => true,
            Some((best_key, _, _)) => cost < best_cost || (cost == best_cost && key < best_key),
        };
        if wins {
            best = Some((key, nx, ny));
            best_cost = cost;
        }
    }
    best.expect("candidates is non-empty")
}

/// Same selection as [`min_cost_bridging_candidate_reference`], without its
/// `O(C × E)` scan.
///
/// The cost `Σ|e·n|` is a piecewise-linear function of the candidate angle, so
/// after sorting the edges by their direction folded into `[0, π)` it can be
/// evaluated for every candidate from prefix sums in `O(log E)`. That value is
/// only an *estimate*: it sums in a different order and classifies edge signs
/// by angle, so it can differ from the reference cost in the last bits. It is
/// therefore used purely as a filter. Every candidate whose estimate lies
/// within `2 × tol` of the smallest estimate is re-scored with the exact
/// reference cost ([`bridging_candidate_cost`]) and the winner is picked from
/// those by the reference rule.
///
/// Exactness: `tol` bounds `|estimate - reference|` for every candidate (both
/// differ from the real-number cost by at most a few ulps per edge of the
/// total edge length `L`, and `tol = 16 (E + 8) ε L` is several times that
/// bound). If `w` is the reference winner and `c*` the candidate with the
/// smallest estimate, then `est(w) <= ref(w) + tol <= ref(c*) + tol <=
/// est(c*) + 2 tol`, so `w` is always among the re-scored candidates. The
/// reference rule is a lexicographic `(cost, key)` minimum (keys are unique
/// after dedup), so restricting it to any subset that contains `w` returns
/// `w`.
#[doc(hidden)]
pub fn min_cost_bridging_candidate(
    edges: &[(f64, f64)],
    candidates: &[(i64, f64, f64)],
) -> (i64, f64, f64) {
    // Small inputs: the scan is already cheap and the filter cannot pay for
    // its sort.
    if candidates.len() <= 4 || edges.len() <= 8 {
        return min_cost_bridging_candidate_reference(edges, candidates);
    }
    const HALF_PI: f64 = std::f64::consts::FRAC_PI_2;
    // Fold each edge into the upper half-plane; `|e·n|` is invariant under
    // `e -> -e`.
    let fold = |x: f64, y: f64| -> (f64, f64) {
        if y < 0.0 || (y == 0.0 && x < 0.0) {
            (-x, -y)
        } else {
            (x, y)
        }
    };
    let mut folded: Vec<(f64, f64, f64)> = Vec::with_capacity(edges.len());
    let mut total_length = 0.0_f64;
    for &(dx, dy) in edges {
        let (fx, fy) = fold(dx, dy);
        total_length += dx.hypot(dy);
        folded.push((fy.atan2(fx), fx, fy));
    }
    if !total_length.is_finite() {
        return min_cost_bridging_candidate_reference(edges, candidates);
    }
    folded.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut prefix_x = Vec::with_capacity(folded.len() + 1);
    let mut prefix_y = Vec::with_capacity(folded.len() + 1);
    prefix_x.push(0.0_f64);
    prefix_y.push(0.0_f64);
    let (mut sum_x, mut sum_y) = (0.0_f64, 0.0_f64);
    for &(_, fx, fy) in &folded {
        sum_x += fx;
        sum_y += fy;
        prefix_x.push(sum_x);
        prefix_y.push(sum_y);
    }
    let estimates: Vec<f64> = candidates
        .iter()
        .map(|&(_, nx, ny)| {
            let (tx, ty) = fold(nx, ny);
            let theta = ty.atan2(tx);
            // Edges with folded angle within a quarter turn of `theta` have
            // `f·t >= 0`; the rest contribute `-f·t`.
            let (pos_x, pos_y) = if theta <= HALF_PI {
                let k = folded.partition_point(|&(a, _, _)| a <= theta + HALF_PI);
                (prefix_x[k], prefix_y[k])
            } else {
                let k = folded.partition_point(|&(a, _, _)| a < theta - HALF_PI);
                (sum_x - prefix_x[k], sum_y - prefix_y[k])
            };
            (pos_x - (sum_x - pos_x)) * tx + (pos_y - (sum_y - pos_y)) * ty
        })
        .collect();
    let tol = 16.0 * (edges.len() as f64 + 8.0) * f64::EPSILON * total_length;
    let min_estimate = estimates.iter().copied().fold(f64::INFINITY, f64::min);
    if !min_estimate.is_finite() || !tol.is_finite() {
        return min_cost_bridging_candidate_reference(edges, candidates);
    }
    let cutoff = min_estimate + 2.0 * tol;
    let contenders: Vec<(i64, f64, f64)> = candidates
        .iter()
        .zip(&estimates)
        .filter(|&(_, &estimate)| estimate <= cutoff)
        .map(|(&candidate, _)| candidate)
        .collect();
    min_cost_bridging_candidate_reference(edges, &contenders)
}

// ============================================================================
// update_external_bridge_orientation
// ============================================================================

/// Re-derive a region's bridge orientation from its classified bridge areas
/// and the RAW previous-layer contours (packet 235 Step 2, AC-6).
///
/// Invoked from `commit_shell_classification_builtin`: `region.bridge_areas`
/// was written by [`classify_unsupported_bridges_in_slices`] at the start of
/// that same stage, and `lower_layer_slices` are the committed lower-layer
/// polygons used as anchors. This call overwrites the field's initial value
/// (0.0) with the floating-edge normal-cost minimisation.
///
/// No-op when the classified areas are empty (fully supported span, or `None`
/// lower layer — the classifier writes an empty set in that case): the
/// pre-existing field value is left untouched.
pub fn update_external_bridge_orientation(
    region: &mut SlicedRegion,
    lower_layer_slices: Option<&[ExPolygon]>,
) {
    if region.bridge_areas.is_empty() {
        return;
    }
    let anchors = lower_layer_slices.unwrap_or(&[]);
    region.bridge_orientation_deg = detect_bridging_direction_deg(&region.bridge_areas, anchors);
}

// ============================================================================
// classification constants
// ============================================================================

/// Canonical OrcaSlicer's `SCALED_EPSILON`, in millimetres: exactly one PnP
/// workspace unit (1 unit = 100 nm = 1e-4 mm). `PrintObject::detect_surfaces_type`
/// diffs the lower layer with `ApplySafetyOffset::Yes`, which inflates the lower
/// set by this much so boundary-coincident material is not labelled a bridge.
const SCALED_EPSILON_MM: f32 = 0.0001;

/// Miter limit canonical passes to the bridge opening
/// (`opening_ex(..., jtMiter, 3.0)`).
const BRIDGE_OPENING_MITER_LIMIT: f64 = 3.0;

/// Arc tolerance (mm) for the safety-offset inflate of the lower layer. The
/// offset is one workspace unit with a square join, so this only bounds
/// numerical noise; it never becomes emitted geometry on its own.
const SAFETY_OFFSET_ARC_TOLERANCE_MM: f32 = 0.05;

/// Default extrusion width (mm) when neither `outer_wall_line_width` nor the
/// typed `line_width` carries a positive value — the same floor
/// `support_analysis_producer::resolve_contact_params`
/// (`crates/slicer-runtime/src/builtins/support_analysis_producer.rs`) applies,
/// and the same guest-side perimeter default.
const DEFAULT_LINE_WIDTH_MM: f32 = 0.4;

/// Resolve the external-perimeter extrusion width (mm) the way canonical's
/// `flow(frExternalPerimeter).scaled_width()` resolves it: a **positive**
/// absolute `outer_wall_line_width`, else the typed `line_width`, else
/// [`DEFAULT_LINE_WIDTH_MM`].
///
/// The positivity test is load-bearing, not defensive. Canonical's "auto" form
/// is spelled as a literal `0` (`outer_wall_line_width = 0`), and `Flow`
/// resolves it to the profile's `line_width` before any classifier sees it. A
/// resolver that returned the literal zero would not "use canonical's width",
/// it would disable every consumer's opening: both this crate's bridge opening
/// (`0.1 x width`) and `PrePass::ShellClassification`'s top/bottom opening run
/// at radius zero and delete nothing (measured on the shell side at t166:
/// 5,201,451 points in, 5,201,451 out, 6.8 ms for 974 calls).
///
/// **This is the single resolution policy for both call sites** — the bridge
/// classifier here and `resolve_opening_params`
/// (`crates/slicer-runtime/src/slice_postprocess_prepass.rs`). A percentage
/// form is left to the perimeter modules (they resolve it against the nozzle)
/// and falls back here, matching `resolve_contact_params`.
pub fn resolve_external_perimeter_width_mm(config: &ResolvedConfig) -> f32 {
    let typed_line_width = if config.line_width > 0.0 {
        config.line_width as f32
    } else {
        DEFAULT_LINE_WIDTH_MM
    };
    match config.extensions.get("outer_wall_line_width") {
        Some(ConfigValue::Float(value)) if *value > 0.0 => *value as f32,
        Some(ConfigValue::FloatOrPercent {
            value,
            is_percent: false,
        }) if *value > 0.0 => *value as f32,
        _ => typed_line_width,
    }
}

// ============================================================================
// batch_slice_objects_by_layer
// ============================================================================

/// Canonical slice plane of one object layer: the **midpoint** of the layer's
/// own band, `0.5 × (lo + hi)`, not its print top.
///
/// Canonical `new_layers` (`PrintObjectSlice.cpp`) stores `slice_z =
/// compute_slice_z(...)`, which is `0.5 × (lo + hi)` whenever ZAA is off, and
/// slices at that plane while `layer.z` (the print top, `hi + zmin`) drives
/// every downstream consumer. `effective_layer_height` is the band width
/// `hi − lo`: the uniform step, the profile step for a variable-height
/// schedule, or the catch-up span for a bridged region, so this one rule
/// covers all three.
///
/// A non-finite or non-positive band (a hand-built layer plan from a focused
/// test or a legacy fixture) falls back to the print top — the pre-midpoint
/// behaviour — rather than producing a NaN plane. Production plans always
/// carry a positive band.
pub fn layer_sample_plane_z(layer_z: f32, effective_layer_height: f32) -> f32 {
    if effective_layer_height.is_finite() && effective_layer_height > 0.0 {
        layer_z - 0.5 * effective_layer_height
    } else {
        layer_z
    }
}

/// Canonical `compute_slice_z` (`PrintObjectSlice.cpp`) slice plane.
///
/// For layer index `0` or when `zaa_min_z` is `None` (no enabled region),
/// returns the layer-band midpoint [`layer_sample_plane_z`]. For layers
/// `>= 1` with ZAA active, returns `lo + zaa_min_z` (`lo = layer_z - height`)
/// and rejects values outside `[lo, hi]` (beyond `is_approx` tolerance).
pub fn zaa_slice_plane_z(
    layer_index: u32,
    layer_z: f32,
    effective_layer_height: f32,
    zaa_min_z: Option<f32>,
) -> Result<f32, InvalidZaaMinZError> {
    let midpoint = layer_sample_plane_z(layer_z, effective_layer_height);
    let Some(z_offset) = zaa_min_z else {
        return Ok(midpoint);
    };
    if layer_index == 0 || !(effective_layer_height.is_finite() && effective_layer_height > 0.0) {
        return Ok(midpoint);
    }
    let hi = layer_z;
    let lo = layer_z - effective_layer_height;
    let slice_z = lo + z_offset;
    let approx_tolerance = 1.0e-4_f32;
    let is_approx = |a: f32, b: f32| (a - b).abs() <= approx_tolerance;
    if (slice_z < lo && !is_approx(slice_z, lo)) || (slice_z > hi && !is_approx(slice_z, hi)) {
        return Err(InvalidZaaMinZError { z_offset, lo, hi });
    }
    Ok(slice_z)
}

/// Object-effective `zaa_min_z`: minimum across this object's regions at
/// `layer_index` whose resolved config has `zaa_enabled == true`. `None` when
/// no region is enabled (or the object has no entries at this layer).
pub fn zaa_object_min_z(
    region_map: &RegionMapIR,
    layer_index: u32,
    object_id: &str,
) -> Option<f32> {
    let mut min_z: Option<f32> = None;
    for (key, plan) in &region_map.entries {
        if key.global_layer_index != layer_index || key.object_id != object_id {
            continue;
        }
        let config = &region_map.configs[plan.config.0 as usize];
        if !crate::algos::z_anti_aliasing::resolved_zaa_enabled(config) {
            continue;
        }
        let z = crate::algos::z_anti_aliasing::resolved_zaa_min_z(config);
        min_z = Some(match min_z {
            Some(current) => current.min(z),
            None => z,
        });
    }
    min_z
}

/// Layer-wide effective `zaa_min_z`: minimum across every enabled region at
/// `layer_index` (used by callers whose modifier slicing is layer-scoped).
pub fn zaa_layer_min_z(region_map: &RegionMapIR, layer_index: u32) -> Option<f32> {
    let mut min_z: Option<f32> = None;
    for (key, plan) in &region_map.entries {
        if key.global_layer_index != layer_index {
            continue;
        }
        let config = &region_map.configs[plan.config.0 as usize];
        if !crate::algos::z_anti_aliasing::resolved_zaa_enabled(config) {
            continue;
        }
        let z = crate::algos::z_anti_aliasing::resolved_zaa_min_z(config);
        min_z = Some(match min_z {
            Some(current) => current.min(z),
            None => z,
        });
    }
    min_z
}

/// Compute an object layer's canonical slice plane from the committed
/// `RegionMapIR` (ZAA-aware `compute_slice_z`).
pub fn layer_sample_plane_z_for_object(
    region_map: Option<&RegionMapIR>,
    layer_index: u32,
    object_id: &str,
    layer_z: f32,
    effective_layer_height: f32,
) -> Result<f32, InvalidZaaMinZError> {
    let min_z = region_map.and_then(|rm| zaa_object_min_z(rm, layer_index, object_id));
    zaa_slice_plane_z(layer_index, layer_z, effective_layer_height, min_z)
}

/// Compute a layer-wide canonical slice plane from the committed
/// `RegionMapIR` (minimum `zaa_min_z` across all enabled regions on the layer).
pub fn layer_sample_plane_z_for_layer(
    region_map: Option<&RegionMapIR>,
    layer_index: u32,
    layer_z: f32,
    effective_layer_height: f32,
) -> Result<f32, InvalidZaaMinZError> {
    let min_z = region_map.and_then(|rm| zaa_layer_min_z(rm, layer_index));
    zaa_slice_plane_z(layer_index, layer_z, effective_layer_height, min_z)
}

/// Pre-slice every object mesh referenced across `global_layers` in one
/// `slice_mesh_ex` call per object, instead of one call per (layer, object)
/// pair. `slice_mesh_ex` performs a full O(triangle-count) scan of the mesh
/// regardless of how many Z planes it is given — calling it once per layer,
/// as a naive per-layer loop does, makes the whole pre-pass slice step
/// O(layer-count × triangle-count) instead of O(triangle-count +
/// intersections). Returns raw (pre-closing-radius) polygons keyed by
/// `(global_layer_index, object_id)`.
///
/// Each object is sampled at its **layer midpoint** ([`layer_sample_plane_z`]), not
/// at the global layer's print top.
pub fn batch_slice_objects_by_layer(
    mesh: &MeshIR,
    global_layers: &[GlobalLayer],
    region_map: Option<&RegionMapIR>,
) -> Result<HashMap<u32, HashMap<ObjectId, Vec<ExPolygon>>>, LayerSliceError> {
    let mut layers_and_zs_by_object: HashMap<ObjectId, (Vec<u32>, Vec<f32>)> = HashMap::new();
    for layer in global_layers {
        // One plane per (global layer, object). Every region of an object at one
        // global plane shares that object's layer band by planner construction
        // (the default planner stamps one `effective_layer_height` on all of a
        // plane's proposals). Slicing is per object, so a future planner that
        // disagreed would leave no single canonical midpoint; the widest band
        // wins deterministically so the plane is never taken above the object's
        // own midpoint.
        let mut band_by_object: HashMap<&ObjectId, f32> = HashMap::new();
        for active in &layer.active_regions {
            band_by_object
                .entry(&active.object_id)
                .and_modify(|band| {
                    if active.effective_layer_height > *band {
                        *band = active.effective_layer_height;
                    }
                })
                .or_insert(active.effective_layer_height);
        }
        for (object_id, band) in band_by_object {
            let plane_z =
                layer_sample_plane_z_for_object(region_map, layer.index, object_id, layer.z, band)
                    .map_err(|error| LayerSliceError::InvalidZaaMinZ {
                        object_id: object_id.clone(),
                        layer_index: layer.index,
                        z_offset: error.z_offset,
                        lo: error.lo,
                        hi: error.hi,
                    })?;
            let entry = layers_and_zs_by_object
                .entry(object_id.clone())
                .or_default();
            if entry.0.last() != Some(&layer.index) {
                entry.0.push(layer.index);
                entry.1.push(plane_z);
            }
        }
    }

    let mut result: HashMap<u32, HashMap<ObjectId, Vec<ExPolygon>>> = HashMap::new();
    for (object_id, (layer_indices, zs)) in layers_and_zs_by_object {
        let Some(object) = mesh.objects.iter().find(|o| o.id == object_id) else {
            continue;
        };
        let sliced = slice_mesh_ex(&object_world_mesh(object), &zs);
        for (layer_index, polygons) in layer_indices.into_iter().zip(sliced) {
            result
                .entry(layer_index)
                .or_default()
                .insert(object_id.clone(), polygons);
        }
    }
    Ok(result)
}

/// Layer-invariant and per-layer data pre-computed once for a whole
/// `PrePass::Slice` run, built by [`batch_slice_objects_by_layer`] and reused
/// across every [`execute_prepass_slice_single_layer_with_cache`] call for that
/// run.
pub struct PrepassSliceCache<'a> {
    /// This layer's raw (pre-closing-radius) slice polygons, keyed by object id.
    pub raw_polygons: &'a HashMap<ObjectId, Vec<ExPolygon>>,
}

// ============================================================================
// execute_prepass_slice_single_layer
// ============================================================================

/// Produce the `SliceIR` for `layer` by slicing every referenced object mesh at
/// that object layer's **midpoint** (canonical `compute_slice_z`), while
/// `SliceIR::z` keeps the layer print top.
pub fn execute_prepass_slice_single_layer(
    mesh: &MeshIR,
    layer: &GlobalLayer,
    region_map: Option<&RegionMapIR>,
) -> Result<SliceIR, LayerSliceError> {
    execute_prepass_slice_single_layer_impl(mesh, layer, region_map, None)
}

/// Same as [`execute_prepass_slice_single_layer`], but takes pre-computed
/// per-object data from `cache` (see [`PrepassSliceCache`]) instead of
/// calling `slice_mesh_ex` from scratch.
pub fn execute_prepass_slice_single_layer_with_cache(
    mesh: &MeshIR,
    layer: &GlobalLayer,
    region_map: Option<&RegionMapIR>,
    cache: &PrepassSliceCache<'_>,
) -> Result<SliceIR, LayerSliceError> {
    execute_prepass_slice_single_layer_impl(mesh, layer, region_map, Some(cache))
}

fn execute_prepass_slice_single_layer_impl(
    mesh: &MeshIR,
    layer: &GlobalLayer,
    region_map: Option<&RegionMapIR>,
    cache: Option<&PrepassSliceCache<'_>>,
) -> Result<SliceIR, LayerSliceError> {
    let mut regions = Vec::with_capacity(layer.active_regions.len());
    for active in &layer.active_regions {
        // Region mapping surfaces modifier sub-regions in the authoritative
        // layer plan before this stage. Their geometry is minted from modifier
        // footprints after shell/paint refinement, not by re-slicing the whole
        // object under the modifier id here.
        if slicer_ir::is_modifier_namespace_id(active.region_id) {
            continue;
        }
        let object = mesh
            .objects
            .iter()
            .find(|o| o.id == active.object_id)
            .ok_or_else(|| LayerSliceError::UnknownObject {
                layer_index: layer.index,
                object_id: active.object_id.clone(),
            })?;

        let region_config = if let Some(rm) = region_map {
            let key = RegionKey {
                global_layer_index: layer.index,
                object_id: active.object_id.clone(),
                region_id: active.region_id,
                variant_chain: Vec::new(),
            };
            let entry = rm.entries.get(&key);
            if entry.is_none() {
                log::warn!(
                    "PrePass::Slice: region_map present but missing entry for \
                     (layer={}, object={}, region={}) — falling back to legacy \
                     defaults; this indicates a partial RegionMap commit",
                    layer.index,
                    active.object_id,
                    active.region_id,
                );
                debug_assert!(
                    false,
                    "PrePass::Slice: region_map present but lookup miss for \
                     (layer={}, object={}, region={}); partial RegionMap \
                     violates the scheduler contract",
                    layer.index, active.object_id, active.region_id,
                );
            }
            entry.map(|_| rm.config_for(&key))
        } else {
            None
        };

        let slice_closing_radius_mm =
            region_config.map_or(0.0_f32, |config| config.slice_closing_radius);
        let slicing_mode = match region_config {
            Some(config) => {
                config
                    .slicing_mode()
                    .map_err(|error| LayerSliceError::InvalidSlicingMode {
                        object_id: active.object_id.clone(),
                        message: error.to_string(),
                    })?
            }
            None => SlicingMode::Regular,
        };

        let raw_polygons = match cache.and_then(|c| c.raw_polygons.get(&active.object_id)) {
            Some(cached) => match slicing_mode {
                // The batch cache carries the default (EvenOdd) union; close
                // holes under the Positive fill rule for this region.
                SlicingMode::CloseHoles => close_holes_in_expolygons(cached),
                SlicingMode::Regular | SlicingMode::EvenOdd => cached.clone(),
            },
            None => {
                // No batch cache (direct call / test harness): sample this
                // object layer at its canonical `compute_slice_z` plane.
                // `layer.z` stays the print top recorded on the resulting
                // `SliceIR`.
                let plane_z = layer_sample_plane_z_for_object(
                    region_map,
                    layer.index,
                    &active.object_id,
                    layer.z,
                    active.effective_layer_height,
                )
                .map_err(|error| LayerSliceError::InvalidZaaMinZ {
                    object_id: active.object_id.clone(),
                    layer_index: layer.index,
                    z_offset: error.z_offset,
                    lo: error.lo,
                    hi: error.hi,
                })?;
                let mut sliced =
                    slice_mesh_ex_with_mode(&object_world_mesh(object), &[plane_z], slicing_mode);
                sliced.pop().unwrap_or_default()
            }
        };
        let polygons = if slice_closing_radius_mm > 0.0 {
            apply_slice_closing_radius(raw_polygons, slice_closing_radius_mm)
        } else {
            raw_polygons
        };

        let sliced_region = SlicedRegion {
            object_id: active.object_id.clone(),
            region_id: active.region_id,
            polygons: polygons.clone(),
            infill_areas: polygons,
            nonplanar_surface: None,
            effective_layer_height: active.effective_layer_height,
            segment_annotations: HashMap::new(),
            variant_chain: Vec::new(),
            top_shell_index: None,
            bottom_shell_index: None,
            top_solid_fill: Vec::new(),
            bottom_solid_fill: Vec::new(),
            top_surface_polygons: Vec::new(),
            bottom_surface_polygons: Vec::new(),
            is_bridge: false,
            bridge_areas: vec![],
            bridge_orientation_deg: 0.0,
            sparse_infill_area: Vec::new(),
            sparse_infill_height_mm: None,
            combined_sparse_infill_areas: Vec::new(),
            sparse_infill_void_areas: Vec::new(),
            internal_solid_fill: Vec::new(),
            internal_bridge_areas: Vec::new(),
            internal_bridge_angles_deg: Vec::new(),
            raft_fill: Vec::new(),
            uncompensated_polygons: None,
        };

        // Bridges are not classified here (packet 60, D3): canonical
        // `PrintObject::detect_surfaces_type` diffs the post-closing slices
        // against the lower layer's reference footprint, and a
        // `PrePass::SliceTransform` module may still rewrite both. The
        // classification runs once, at the start of
        // `PrePass::ShellClassification`
        // (`classify_unsupported_bridges_in_slices`), so `PrePass::Slice`
        // leaves `is_bridge == false` and `bridge_areas` empty.
        regions.push(sliced_region);
    }

    Ok(SliceIR {
        schema_version: CURRENT_SLICE_IR_SCHEMA_VERSION,
        global_layer_index: layer.index,
        z: layer.z,
        regions,
    })
}

#[cfg(test)]
mod tests {
    use super::resolve_external_perimeter_width_mm;
    use slicer_ir::{ConfigValue, ResolvedConfig};

    /// Canonical's `flow(frExternalPerimeter).scaled_width()` is the
    /// `outer_wall_line_width` knob when the user sets it; `line_width` is only
    /// the fallback. A regression here would silently classify at the wrong
    /// opening radius (0.1 × width), so the extension must win.
    #[test]
    fn external_perimeter_width_prefers_outer_wall_extension() {
        let mut config = ResolvedConfig {
            line_width: 0.4,
            ..ResolvedConfig::default()
        };
        config
            .extensions
            .insert("outer_wall_line_width".to_owned(), ConfigValue::Float(0.62));
        assert_eq!(resolve_external_perimeter_width_mm(&config), 0.62);
    }

    /// A *percent* `outer_wall_line_width` resolves against the nozzle, not
    /// against `line_width`, and only the config pipeline may do that; the
    /// resolver therefore ignores it and keeps the typed width, exactly as
    /// `resolve_contact_params` does.
    #[test]
    fn external_perimeter_width_ignores_percent_form() {
        let mut config = ResolvedConfig {
            line_width: 0.45,
            ..ResolvedConfig::default()
        };
        config.extensions.insert(
            "outer_wall_line_width".to_owned(),
            ConfigValue::FloatOrPercent {
                value: 150.0,
                is_percent: true,
            },
        );
        assert_eq!(resolve_external_perimeter_width_mm(&config), 0.45);
    }

    /// With no extension the typed `line_width` is the external perimeter
    /// width (canonical falls back the same way).
    #[test]
    fn external_perimeter_width_falls_back_to_typed_line_width() {
        let config = ResolvedConfig {
            line_width: 0.5,
            ..ResolvedConfig::default()
        };
        assert_eq!(resolve_external_perimeter_width_mm(&config), 0.5);
    }

    /// An unset typed width is `0.0`; the resolver must substitute the
    /// perimeter default rather than zero, which would make the opening a
    /// no-op and keep the sub-printable sliver tail.
    #[test]
    fn external_perimeter_width_defaults_when_unset() {
        let config = ResolvedConfig::default();
        assert_eq!(config.line_width, 0.0, "fixture precondition");
        assert_eq!(resolve_external_perimeter_width_mm(&config), 0.4);
    }

    /// The matched job authors `outer_wall_line_width = 0`, canonical's **auto**
    /// sentinel. Reading it literally is not "using canonical's width": the
    /// bridge opening runs at `0.1 x 0 = 0` and deletes every unsupported
    /// sliver it exists to strip (t168). The resolver must fall through to the
    /// typed width, and the resulting opening radius must be positive.
    #[test]
    fn external_perimeter_width_treats_zero_extension_as_auto() {
        let mut config = ResolvedConfig {
            line_width: 0.4,
            ..ResolvedConfig::default()
        };
        config
            .extensions
            .insert("outer_wall_line_width".to_owned(), ConfigValue::Float(0.0));
        let width = resolve_external_perimeter_width_mm(&config);
        assert_eq!(
            width, 0.4,
            "the zero sentinel must fall through to line_width"
        );
        assert!(
            0.1 * width > 0.0,
            "the bridge opening radius must be positive for the auto sentinel"
        );
    }

    /// A zero-literal in the `FloatOrPercent` absolute form is the same
    /// sentinel and takes the same fallback.
    #[test]
    fn external_perimeter_width_treats_zero_percent_form_as_auto() {
        let mut config = ResolvedConfig {
            line_width: 0.42,
            ..ResolvedConfig::default()
        };
        config.extensions.insert(
            "outer_wall_line_width".to_owned(),
            ConfigValue::FloatOrPercent {
                value: 0.0,
                is_percent: false,
            },
        );
        assert_eq!(resolve_external_perimeter_width_mm(&config), 0.42);
    }
}
