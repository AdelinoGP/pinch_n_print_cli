// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/PerimeterGenerator.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Shared perimeter-generation helpers used by both classic and Arachne perimeter
//! modules.

use std::collections::{BTreeMap, HashMap};

use slicer_ir::slice_ir::BoundingBox2;
use slicer_ir::{
    point_in_contour_winding, units_to_mm, ExPolygon, ExtrusionPath3D, ExtrusionRole,
    MaterialBoundarySegment, PaintSemantic, PaintValue, Point2, Point3, Point3WithWidth, Polygon,
    WallBoundaryType, WallFeatureFlags, WallLoop, WidthProfile,
};

use crate::flow::{overhang_flow_point, CanonicalFlow};
use crate::geometry::closest_point_on_segment;
use crate::polygon_ops::{
    clip_polylines, difference, offset_with_miter_limit, union_ex, OffsetJoinType,
    ORCA_DEFAULT_MITER_LIMIT,
};

/// Build feature flags for wall points by propagating segment_annotations.
///
/// Reads Material and FuzzySkin semantics from `segment_annotations` for the given
/// polygon index. Sets `tool_index` from Material ToolIndex values, `fuzzy_skin`
/// from FuzzySkin Flag values. Detects adjacent material changes and returns
/// `WallBoundaryType::MaterialBoundary` with a segment for each transition.
///
/// The `is_outer` flag controls the fallback boundary type when no Material
/// annotations are present (or annotations are present but have no transitions):
/// - Outer walls (`is_outer = true`): return `WallBoundaryType::ExteriorSurface`.
/// - Inner walls (`is_outer = false`): return `WallBoundaryType::Interior`.
///
/// When Material annotations are present with transitions, both outer and inner walls
/// return `WallBoundaryType::MaterialBoundary` regardless of `is_outer`.
///
/// # Inner-wall paint sampling — geometric reprojection
///
/// Inner walls are produced by iterative polygon offsetting. The offset operation
/// does NOT carry paint data forward — `segment_annotations` remain keyed to the
/// ORIGINAL region polygons, not the inset polygons. On convex shapes the vertex
/// counts and ordering happen to match, but on concave shapes the inset ring has
/// different vertex counts and ordering, so naive index-based sampling assigns the
/// wrong tool/material color to inner-wall vertices near concave features.
///
/// When `inset_ring_points` and `original_polygons` are both `Some`, this function
/// uses **geometric reprojection** regardless of `is_outer`: for each wall vertex,
/// the nearest edge across all original contours is found, then the nearest
/// endpoint vertex of that edge is selected, and its annotation is used. This is
/// deterministic (pure function of inputs) and correct for all polygon shapes
/// including concave ones, and for any vertex set — including ones with no
/// correspondence at all to the original contour's vertex count/ordering (e.g.
/// Arachne's Voronoi-beading-derived walls).
///
/// Classic's outer wall withholds `inset_ring_points`/`original_polygons` (passing
/// `None`) because its offset preserves the original contour's vertex ordering
/// 1:1, so index-based lookup is exact and cheaper. When either input is `None`,
/// index-based lookup is used as a fallback (backward-compatible path for callers
/// that do not supply geometry) — this is correct only when the caller's vertex
/// ordering genuinely matches the original contour's.
pub fn build_wall_flags(
    num_points: usize,
    poly_idx: usize,
    segment_annotations: &HashMap<PaintSemantic, Vec<Vec<Option<PaintValue>>>>,
    is_outer: bool,
    inset_ring_points: Option<&[Point2]>,
    original_polygons: Option<&[ExPolygon]>,
    variant_fuzzy: bool,
) -> (Vec<WallFeatureFlags>, WallBoundaryType) {
    let mut flags = vec![default_feature_flags(); num_points];

    // Painted-variant FuzzySkin (D14): the signal arrives on the region's
    // `variant_chain`, not `segment_annotations`, and applies uniformly to the
    // whole painted region. Seed every vertex; per-vertex segment_annotations
    // reads below can only add fuzzy, never clear it.
    if variant_fuzzy {
        for flag in flags.iter_mut() {
            flag.fuzzy_skin = true;
        }
    }

    // Most regions carry no effective paint annotations.  In that case the
    // reprojection path below cannot change the seeded defaults or boundary
    // fallback, so avoid walking every wall vertex and every original edge.
    let has_effective_annotation =
        if let (Some(_), Some(orig_polys)) = (inset_ring_points, original_polygons) {
            has_effective_annotation_for_polygons(segment_annotations, orig_polys.len())
        } else {
            has_effective_annotation_for_poly(segment_annotations, poly_idx)
        };
    if !has_effective_annotation {
        // This also avoids the former empty-ring panic when `num_points > 0`.
        // Production callers reject empty wall paths; this defensive behavior
        // is intentionally limited to the annotation-free early-return case.
        return (
            flags,
            if is_outer {
                WallBoundaryType::ExteriorSurface
            } else {
                WallBoundaryType::Interior
            },
        );
    }

    // Determine which annotation source to use for each flag slot. Reprojection
    // is used whenever the caller supplies wall-vertex/original-polygon geometry,
    // regardless of `is_outer`: classic's outer wall withholds this geometry (its
    // offset preserves the original contour's vertex ordering 1:1, so index-based
    // lookup is exact and cheaper), but Arachne has no wall type with that
    // guarantee — its vertices come from Voronoi beading, not polygon offsetting —
    // so Arachne callers must supply geometry unconditionally, including for their
    // outer wall.
    let use_reprojection = inset_ring_points.is_some() && original_polygons.is_some();

    if use_reprojection {
        let ring_pts = inset_ring_points.unwrap();
        let orig_polys = original_polygons.unwrap();

        // For each flag slot, find the annotation values via reprojection.
        for (i, flag) in flags.iter_mut().enumerate() {
            // For the closing-repeat vertex (index == num_points - 1 when it duplicates
            // index 0), use the same annotation as vertex 0. ring_pts has N entries
            // (no closing repeat), so clamp to ring_pts.len() - 1.
            let pt = ring_pts[i.min(ring_pts.len().saturating_sub(1))];

            if let Some((orig_poly_idx, orig_vert_idx)) = nearest_original_vertex(pt, orig_polys) {
                // Material annotation
                if let Some(Some(PaintValue::ToolIndex(tool))) = segment_annotations
                    .get(&PaintSemantic::Material)
                    .and_then(|pp| pp.get(orig_poly_idx))
                    .and_then(|vv| vv.get(orig_vert_idx))
                {
                    flag.tool_index = Some(*tool);
                }
                // FuzzySkin annotation
                if let Some(Some(PaintValue::Flag(true))) = segment_annotations
                    .get(&PaintSemantic::FuzzySkin)
                    .and_then(|pp| pp.get(orig_poly_idx))
                    .and_then(|vv| vv.get(orig_vert_idx))
                {
                    flag.fuzzy_skin = true;
                }
            }
        }

        // Build the effective annotation sequence for boundary-type detection by
        // reprojecting each ring vertex to its nearest original annotation.
        let projected_mat_vals: Vec<Option<PaintValue>> = (0..num_points)
            .map(|i| {
                let pt = ring_pts[i.min(ring_pts.len().saturating_sub(1))];
                nearest_original_vertex(pt, orig_polys)
                    .and_then(|(opi, ovi)| {
                        segment_annotations
                            .get(&PaintSemantic::Material)
                            .and_then(|pp| pp.get(opi))
                            .and_then(|vv| vv.get(ovi))
                            .cloned()
                    })
                    .flatten()
            })
            .collect();

        let has_any_material = projected_mat_vals.iter().any(|v| v.is_some());
        let boundary_type = if has_any_material {
            let transitions = find_all_transitions(&projected_mat_vals);
            if transitions.is_empty() {
                if is_outer {
                    WallBoundaryType::ExteriorSurface
                } else {
                    WallBoundaryType::Interior
                }
            } else {
                WallBoundaryType::MaterialBoundary {
                    segments: transitions,
                }
            }
        } else if is_outer {
            WallBoundaryType::ExteriorSurface
        } else {
            WallBoundaryType::Interior
        };

        return (flags, boundary_type);
    }

    // ── Legacy index-based path (outer walls and callers without geometry) ────

    let material_values: Option<&Vec<Option<PaintValue>>> = segment_annotations
        .get(&PaintSemantic::Material)
        .and_then(|per_poly| per_poly.get(poly_idx));

    let fuzzy_values: Option<&Vec<Option<PaintValue>>> = segment_annotations
        .get(&PaintSemantic::FuzzySkin)
        .and_then(|per_poly| per_poly.get(poly_idx));

    if let Some(mat_vals) = material_values {
        for (i, flag) in flags.iter_mut().enumerate() {
            if let Some(Some(PaintValue::ToolIndex(tool))) = mat_vals.get(i) {
                flag.tool_index = Some(*tool);
            }
        }
    }

    if let Some(fuzzy_vals) = fuzzy_values {
        for (i, flag) in flags.iter_mut().enumerate() {
            if let Some(Some(PaintValue::Flag(true))) = fuzzy_vals.get(i) {
                flag.fuzzy_skin = true;
            }
        }
    }

    let boundary_type = match material_values {
        Some(mat_vals) => {
            let transitions = find_all_transitions(mat_vals);
            if transitions.is_empty() {
                if is_outer {
                    WallBoundaryType::ExteriorSurface
                } else {
                    WallBoundaryType::Interior
                }
            } else {
                WallBoundaryType::MaterialBoundary {
                    segments: transitions,
                }
            }
        }
        None => {
            if is_outer {
                WallBoundaryType::ExteriorSurface
            } else {
                WallBoundaryType::Interior
            }
        }
    };

    (flags, boundary_type)
}

fn has_effective_annotation_for_poly(
    segment_annotations: &HashMap<PaintSemantic, Vec<Vec<Option<PaintValue>>>>,
    poly_idx: usize,
) -> bool {
    let material = segment_annotations
        .get(&PaintSemantic::Material)
        .and_then(|per_poly| per_poly.get(poly_idx))
        .is_some_and(|values| {
            values
                .iter()
                .any(|value| matches!(value, Some(PaintValue::ToolIndex(_))))
        });
    let fuzzy = segment_annotations
        .get(&PaintSemantic::FuzzySkin)
        .and_then(|per_poly| per_poly.get(poly_idx))
        .is_some_and(|values| {
            values
                .iter()
                .any(|value| matches!(value, Some(PaintValue::Flag(true))))
        });
    material || fuzzy
}

fn has_effective_annotation_for_polygons(
    segment_annotations: &HashMap<PaintSemantic, Vec<Vec<Option<PaintValue>>>>,
    polygon_count: usize,
) -> bool {
    (0..polygon_count)
        .any(|poly_idx| has_effective_annotation_for_poly(segment_annotations, poly_idx))
}

/// Find the nearest original contour vertex to `p` across all `original_polygons`.
///
/// Returns `(polygon_index, vertex_index)` into `original_polygons`. The search
/// finds the closest edge endpoint along the nearest segment, which gives a stable
/// nearest-vertex that respects polygon topology rather than raw Euclidean vertex
/// proximity across disconnected polygons.
///
/// Returns `None` if `original_polygons` is empty or all contours have no vertices.
fn nearest_original_vertex(p: Point2, original_polygons: &[ExPolygon]) -> Option<(usize, usize)> {
    let mut best_dist_sq = f64::MAX;
    let mut best: Option<(usize, usize)> = None;

    for (poly_idx, ep) in original_polygons.iter().enumerate() {
        let pts = &ep.contour.points;
        let n = pts.len();
        if n == 0 {
            continue;
        }
        for edge_i in 0..n {
            let edge_j = (edge_i + 1) % n;
            let cp = closest_point_on_segment(p, pts[edge_i], pts[edge_j]);
            if cp.distance_sq < best_dist_sq {
                best_dist_sq = cp.distance_sq;
                // Pick the endpoint of this edge that is nearer to the projected point.
                let da_sq = {
                    let dx = pts[edge_i].x as f64 - cp.point.x as f64;
                    let dy = pts[edge_i].y as f64 - cp.point.y as f64;
                    dx * dx + dy * dy
                };
                let db_sq = {
                    let dx = pts[edge_j].x as f64 - cp.point.x as f64;
                    let dy = pts[edge_j].y as f64 - cp.point.y as f64;
                    dx * dx + dy * dy
                };
                let vert_idx = if da_sq <= db_sq { edge_i } else { edge_j };
                best = Some((poly_idx, vert_idx));
            }
        }
    }

    best
}

/// Find all material boundary transitions on a polygon contour.
///
/// Walks the circular material paint list and emits a `MaterialBoundarySegment`
/// for each edge where two adjacent points have different tool indices.
/// Each segment records the point range (half-open `[i, i+1)`) and the
/// near/far tool indices.
pub fn find_all_transitions(mat_vals: &[Option<PaintValue>]) -> Vec<MaterialBoundarySegment> {
    let n = mat_vals.len();
    if n < 2 {
        return Vec::new();
    }

    let mut segments = Vec::new();

    for i in 0..n {
        let next = (i + 1) % n;
        let tool_a = extract_tool_index(&mat_vals[i]);
        let tool_b = extract_tool_index(&mat_vals[next]);

        if tool_a != tool_b {
            segments.push(MaterialBoundarySegment {
                point_range: i as u32..(i as u32 + 1),
                near_tool: tool_a,
                far_tool: tool_b,
            });
        }
    }

    segments
}

/// Extract tool index from a PaintValue, if it is a ToolIndex variant.
pub fn extract_tool_index(val: &Option<PaintValue>) -> Option<u32> {
    match val {
        Some(PaintValue::ToolIndex(t)) => Some(*t),
        _ => None,
    }
}

/// Return the raw signed distance from a point to the nearest boundary contour.
///
/// The query point `(x, y)` is in millimetres, boundary coordinates are scaled
/// integer units (1 unit = 100 nm), and the returned distance is in millimetres.
/// The boundary offset is deliberately not included; callers that stamp a point
/// must add `0.5 * width` using that point's own extrusion width.
///
/// `boundary` must be non-empty. Callers that gate on "no previous-layer
/// boundary was provided" (the typical empty-slice / first-layer case) must
/// decide that themselves and stamp `None` on every vertex — never a
/// sentinel — without invoking this helper.
pub fn signed_distance_to_boundary(x: f32, y: f32, boundary: &[ExPolygon]) -> f32 {
    debug_assert!(
        !boundary.is_empty(),
        "signed_distance_to_boundary: empty boundary must be gated by the caller"
    );
    let query_x = f64::from(x);
    let query_y = f64::from(y);
    let point_to_mm = |point: Point2| {
        (
            f64::from(slicer_ir::units_to_mm(point.x)),
            f64::from(slicer_ir::units_to_mm(point.y)),
        )
    };

    let inside_region = boundary
        .iter()
        .any(|expolygon| slicer_ir::point_in_polygon_winding(expolygon, query_x, query_y, 0.0));

    let mut nearest_distance_sq = None;
    for expolygon in boundary {
        for polygon in std::iter::once(&expolygon.contour).chain(expolygon.holes.iter()) {
            let point_count = polygon.points.len();
            if point_count == 0 {
                continue;
            }
            for edge_index in 0..point_count {
                let (ax, ay) = point_to_mm(polygon.points[edge_index]);
                let (bx, by) = point_to_mm(polygon.points[(edge_index + 1) % point_count]);
                let dx = bx - ax;
                let dy = by - ay;
                let length_sq = dx * dx + dy * dy;
                let projection = if length_sq == 0.0 {
                    0.0
                } else {
                    ((query_x - ax) * dx + (query_y - ay) * dy) / length_sq
                };
                let projection = projection.clamp(0.0, 1.0);
                let closest_x = ax + projection * dx;
                let closest_y = ay + projection * dy;
                let distance_sq = (query_x - closest_x).powi(2) + (query_y - closest_y).powi(2);

                match nearest_distance_sq {
                    None => nearest_distance_sq = Some(distance_sq),
                    Some(best) if distance_sq.total_cmp(&best) == std::cmp::Ordering::Less => {
                        nearest_distance_sq = Some(distance_sq);
                    }
                    Some(_) => {}
                }
            }
        }
    }

    let distance_mm = nearest_distance_sq.map(|d| d.sqrt() as f32).unwrap_or(0.0);
    if inside_region {
        -distance_mm
    } else {
        distance_mm
    }
}

/// Multipliers of the band width defining the 3 interior boundaries of the
/// 4-quartile overhang distance classification.
///
/// Per roadmap decision O-4 the nominal threshold tuple is
/// `{0.5, 1.0, 1.5, 2.0}`; the `2.0` multiplier is intentionally **not** a
/// boundary because quartile 4's outer edge is "the rest of the overhang
/// region" (capped by the region's own extent), not a fixed distance cutoff.
///
/// Lives here (not in `algos::overhang_annotation`) because the consumer side
/// is compiled into the wasm guests, which do not enable `host-algos`.
pub const OVERHANG_BAND_BOUNDARY_MULTIPLIERS: [f32; 3] = [0.5, 1.0, 1.5];

/// Signed-distance tolerance (mm) below which a vertex counts as lying **on**
/// the previous-layer boundary rather than outside it. Matches Clipper's
/// integer quantisation (1 unit = 0.0001 mm), which is what the polygon
/// difference used to do implicitly: a point the difference excludes is at most
/// one unit away from the boundary.
pub const OVERHANG_BOUNDARY_EPSILON_MM: f32 = 0.0001;

/// Derive the overhang quartile from a raw signed distance to the previous
/// layer's boundary.
///
/// This is the whole overhang classification since ticket 142: a vertex of the
/// current layer is overhanging **iff** it lies outside the previous layer
/// (`raw > epsilon`), because the old band partition's union was exactly
/// `current \ previous`. The quartile value buckets that distance at
/// `band_width_mm × {0.5, 1.0, 1.5}` (see
/// [`OVERHANG_BAND_BOUNDARY_MULTIPLIERS`]); it is reported for completeness
/// even though no production reader compares it.
///
/// `band_width_mm` is the **producer's** resolved width
/// (`SurfaceClassificationIR.overhang_band_width_mm`), never the consumer's
/// per-point extrusion width. A non-positive width collapses every positive
/// distance into quartile 4.
#[must_use]
pub fn overhang_quartile_from_distance(
    raw_signed_distance_mm: f32,
    band_width_mm: f32,
) -> Option<u8> {
    if !(raw_signed_distance_mm > OVERHANG_BOUNDARY_EPSILON_MM) {
        return None;
    }
    let width = band_width_mm.max(0.0);
    for (index, multiplier) in OVERHANG_BAND_BOUNDARY_MULTIPLIERS.iter().enumerate() {
        if raw_signed_distance_mm <= width * multiplier {
            return Some((index + 1) as u8);
        }
    }
    Some(4)
}

/// Convert an ExPolygon contour to a Vec<Point3WithWidth> at the given Z and width.
///
/// Converts from scaled i64 coordinates to f32 mm. The returned Vec has N+1
/// entries for an N-vertex polygon: the first point is repeated at the end so
/// the path is a closed loop in OrcaSlicer convention
/// (`ExtrusionPath::is_closed()` at `ExtrusionEntity.hpp:269`). Downstream
/// consumers (seam-placer, fuzzy-skin, G-code emitter) rely on this so the
/// final closing edge is processed exactly like every other wall segment.
///
/// `overhang_band_width_mm` classifies each vertex's `overhang_quartile` from
/// its signed distance to `prev_layer_boundary`
/// ([`overhang_quartile_from_distance`]); the same distance is stamped as
/// `overhang_distance_mm`. Pass `0.0` for callers with no band data (e.g.
/// non-planar shells, which are an explicitly separate concern — see
/// `docs/specs/perimeter-modules-orca-parity-roadmap.md` D-3) — presence still
/// follows the distance sign, only the bucket collapses to quartile 4.
pub fn expolygon_to_path3d(
    contour: &slicer_ir::Polygon,
    z: f32,
    width: f32,
    overhang_band_width_mm: f32,
    prev_layer_boundary: &[ExPolygon],
) -> Vec<Point3WithWidth> {
    let mut pts: Vec<Point3WithWidth> = contour
        .points
        .iter()
        .map(|p| {
            let x = slicer_ir::units_to_mm(p.x);
            let y = slicer_ir::units_to_mm(p.y);
            let raw_distance = if prev_layer_boundary.is_empty() {
                None
            } else {
                Some(signed_distance_to_boundary(x, y, prev_layer_boundary))
            };
            let overhang_quartile = raw_distance.and_then(|distance| {
                overhang_quartile_from_distance(distance, overhang_band_width_mm)
            });
            let overhang_distance_mm = raw_distance.map(|distance| distance + 0.5 * width);
            Point3WithWidth {
                x,
                y,
                z,
                width,
                flow_factor: 1.0,
                overhang_quartile,
                dist_to_top_mm: 0.0,
                overhang_distance_mm,
            }
        })
        .collect();
    close_loop(&mut pts);
    pts
}

/// Create default WallFeatureFlags (no paint, no bridge, no thin wall).
pub fn default_feature_flags() -> WallFeatureFlags {
    WallFeatureFlags {
        tool_index: None,
        fuzzy_skin: false,
        is_bridge: false,
        is_thin_wall: false,
        skip_ironing: false,
        custom: HashMap::new(),
    }
}

/// A seam candidate: a 3D position and a score (higher = better).
pub struct SeamCandidate {
    /// Position in mm.
    pub position: Point3,
    /// Score (higher is preferred).
    pub score: f32,
}

/// Generate seam candidates at sharp corners of the outer wall path.
///
/// All corners with a non-trivial turn angle are candidates. Concave corners
/// receive a higher score (seam is less visible there), convex corners get a
/// lower but positive score.
///
/// # Deprecated
///
/// Emits a candidate for *every* vertex with a non-zero turn angle, including
/// near-collinear noise from redundant/densely-sampled contour points. Use
/// [`generate_sharp_corner_seam_candidates`] instead, which gates candidacy on
/// an absolute turn-angle threshold (see packet 108).
#[deprecated(
    note = "use generate_sharp_corner_seam_candidates with an explicit angle threshold instead"
)]
pub fn generate_seam_candidates(contour: &slicer_ir::Polygon, z: f32) -> Vec<SeamCandidate> {
    let pts = &contour.points;
    let n = pts.len();
    if n < 3 {
        return Vec::new();
    }

    let mut signed_area: i128 = 0;
    for i in 0..n {
        let j = (i + 1) % n;
        signed_area += (pts[i].x as i128) * (pts[j].y as i128);
        signed_area -= (pts[j].x as i128) * (pts[i].y as i128);
    }
    let is_ccw = signed_area > 0;

    let mut candidates = Vec::new();

    for i in 0..n {
        let prev = if i == 0 { n - 1 } else { i - 1 };
        let next = (i + 1) % n;

        let dx1 = pts[i].x - pts[prev].x;
        let dy1 = pts[i].y - pts[prev].y;
        let dx2 = pts[next].x - pts[i].x;
        let dy2 = pts[next].y - pts[i].y;

        let cross = dx1 * dy2 - dy1 * dx2;
        if cross == 0 {
            continue;
        }

        let len1 = ((dx1 * dx1 + dy1 * dy1) as f64).sqrt();
        let len2 = ((dx2 * dx2 + dy2 * dy2) as f64).sqrt();
        let denom = len1 * len2;
        if denom == 0.0 {
            continue;
        }

        let sin_angle = (cross.unsigned_abs() as f64 / denom) as f32;
        let is_concave = if is_ccw { cross < 0 } else { cross > 0 };
        let score = if is_concave {
            sin_angle + 1.0
        } else {
            sin_angle * 0.5
        };

        let position = Point3 {
            x: slicer_ir::units_to_mm(pts[i].x),
            y: slicer_ir::units_to_mm(pts[i].y),
            z,
        };
        candidates.push(SeamCandidate { position, score });
    }

    candidates
}

/// Generate seam candidates at sharp corners of the outer wall path, gated by an
/// absolute turn-angle threshold.
///
/// Only vertices whose turn angle (deviation from a straight pass-through, in
/// degrees) is `>= angle_threshold_deg` become candidates. This filters out the
/// dense runs of near-collinear points that a contour tessellation can leave on
/// otherwise-straight edges, so a single sharp corner produces one candidate
/// instead of one per redundant point.
///
/// Both convex and concave corners qualify once they clear the threshold.
/// Concave corners keep the score bonus from [`generate_seam_candidates`] (seam
/// is less visible there); convex corners get a lower but positive score.
///
/// Parity note: OrcaSlicer's seam placer has no binary candidacy threshold — it
/// scores every vertex with a continuous Gaussian angle penalty and only uses a
/// 55° cutoff for "sharp corner" snapping. This port intentionally uses a binary
/// angle threshold (default 30°) per packet 108 design.
///
/// Guarantees a non-empty result for any non-degenerate contour (i.e. one with
/// at least one vertex whose adjacent edges both have non-zero length): a
/// contour with no vertex clearing `angle_threshold_deg` degrades to a single
/// candidate at the sharpest-turn vertex, scored by the same convention as the
/// threshold-gated candidates. OrcaSlicer has no binary candidacy cutoff — the
/// sharpest corner always competes — so this fallback keeps low-curvature
/// contours (e.g. MMU bisector-fragment perimeters) from producing zero
/// candidates, which is fatal downstream in `com.core.seam-placer`. Note that
/// [`apply_seam_paint_bias`] runs *after* this function and can still empty a
/// non-empty result via its blocker hard-filter — that fatal path is
/// intentional and unaffected by this fallback.
pub fn generate_sharp_corner_seam_candidates(
    contour: &slicer_ir::Polygon,
    z: f32,
    angle_threshold_deg: f32,
) -> Vec<SeamCandidate> {
    let pts = &contour.points;
    let n = pts.len();
    if n < 3 {
        return Vec::new();
    }

    let mut signed_area: i128 = 0;
    for i in 0..n {
        let j = (i + 1) % n;
        signed_area += (pts[i].x as i128) * (pts[j].y as i128);
        signed_area -= (pts[j].x as i128) * (pts[i].y as i128);
    }
    let is_ccw = signed_area > 0;

    let threshold_rad = (angle_threshold_deg.max(0.0) as f64).to_radians();

    let mut candidates = Vec::new();

    // Tracks the sharpest-turn usable vertex seen so far (largest absolute
    // turn angle), regardless of whether it clears `threshold_rad`. Used as a
    // fallback when the threshold gate rejects every vertex.
    let mut sharpest: Option<(f64, SeamCandidate)> = None;

    for i in 0..n {
        let prev = if i == 0 { n - 1 } else { i - 1 };
        let next = (i + 1) % n;

        let dx1 = pts[i].x - pts[prev].x;
        let dy1 = pts[i].y - pts[prev].y;
        let dx2 = pts[next].x - pts[i].x;
        let dy2 = pts[next].y - pts[i].y;

        let len1 = ((dx1 * dx1 + dy1 * dy1) as f64).sqrt();
        let len2 = ((dx2 * dx2 + dy2 * dy2) as f64).sqrt();
        let denom = len1 * len2;
        if denom == 0.0 {
            continue;
        }

        let cross = dx1 * dy2 - dy1 * dx2;
        let dot = dx1 * dx2 + dy1 * dy2;

        // Absolute turn angle (deviation from straight pass-through), in [0, pi].
        let turn_angle_rad = (cross as f64).atan2(dot as f64).abs();

        let sin_angle = (cross.unsigned_abs() as f64 / denom) as f32;
        let is_concave = if is_ccw { cross < 0 } else { cross > 0 };
        let score = if is_concave {
            sin_angle + 1.0
        } else {
            sin_angle * 0.5
        };

        let position = Point3 {
            x: slicer_ir::units_to_mm(pts[i].x),
            y: slicer_ir::units_to_mm(pts[i].y),
            z,
        };

        if sharpest
            .as_ref()
            .is_none_or(|(best_angle, _)| turn_angle_rad > *best_angle)
        {
            sharpest = Some((turn_angle_rad, SeamCandidate { position, score }));
        }

        if turn_angle_rad < threshold_rad {
            continue;
        }

        candidates.push(SeamCandidate { position, score });
    }

    if candidates.is_empty() {
        if let Some((_, fallback)) = sharpest {
            candidates.push(fallback);
        }
    }

    candidates
}

/// Apply paint-driven seam bias/exclusion to already-generated seam candidates
/// (packet 108, T-P98-SEAM). `slicer-core` cannot depend on `slicer-sdk`
/// (`PaintRegionLayerView` lives there), so this helper is data-driven: the
/// caller (a perimeter-generation module) is responsible for extracting
/// `enforcer_polys`/`blocker_polys` from `PaintSemantic::Custom("seam_enforcer")`
/// / `Custom("seam_blocker")` segment annotations and passing them in as plain
/// `ExPolygon`s.
///
/// - **Blocker** (hard filter): any candidate whose position falls inside a
///   blocker polygon is removed from `candidates` entirely — mirrors
///   OrcaSlicer's hard `Blocked` discriminator (checked before all geometric
///   scoring).
/// - **Enforcer** (soft bias): any *surviving* candidate whose position falls
///   inside an enforcer polygon has `score` multiplied by `0.1`.
///
/// # Score-direction note
///
/// `SeamCandidate::score` is documented above as "higher is preferred", but
/// the only production consumer — `seam-placer`'s `select_seam_candidate`
/// (`SeamMode::Nearest`) — picks the candidate with the **minimum**
/// `effective_score` via `Iterator::min_by` (`modules/core-modules/seam-placer/src/lib.rs`).
/// Candidates emitted by the perimeter-generation modules always carry
/// `SeamReason::Aligned` (zero reason-bonus), so `effective_score ==
/// candidate.score` for this path and *lower actually wins*. Multiplying by
/// `0.1` therefore *increases* an enforced candidate's real-world selection
/// priority, matching the packet's locked design (see docs/05_module_sdk.md,
/// "Paint-seam consumption").
pub fn apply_seam_paint_bias(
    candidates: &mut Vec<SeamCandidate>,
    enforcer_polys: &[ExPolygon],
    blocker_polys: &[ExPolygon],
) {
    if !blocker_polys.is_empty() {
        candidates.retain(|c| {
            let p = Point2 {
                x: slicer_ir::mm_to_units(c.position.x),
                y: slicer_ir::mm_to_units(c.position.y),
            };
            !point_in_any_polygon(&p, blocker_polys)
        });
    }
    if !enforcer_polys.is_empty() {
        for c in candidates.iter_mut() {
            let p = Point2 {
                x: slicer_ir::mm_to_units(c.position.x),
                y: slicer_ir::mm_to_units(c.position.y),
            };
            if point_in_any_polygon(&p, enforcer_polys) {
                c.score *= 0.1;
            }
        }
    }
}

/// Extract small "coverage" boxes around outer-wall vertices painted with
/// `semantic_name` (packet 108: `seam_enforcer` / `seam_blocker` consumption).
///
/// `segment_annotations` values live at `PaintSemantic::Custom(semantic_name)`,
/// indexed `[poly_idx][vertex_idx]` against the ORIGINAL region contour;
/// outer-wall vertex ordering/count is preserved from that contour (see
/// `slicer_core::perimeter_utils::build_wall_flags` doc comment), so index
/// alignment against `poly.contour.points` is valid. Each painted vertex
/// becomes a small square `ExPolygon` (1 mm half-size) centered on it, since
/// `apply_seam_paint_bias` tests candidate positions via point-in-polygon,
/// not point-to-point proximity.
pub fn seam_paint_boxes(
    poly_idx: usize,
    poly: &ExPolygon,
    segment_annotations: &HashMap<PaintSemantic, Vec<Vec<Option<PaintValue>>>>,
    semantic_name: &str,
) -> Vec<ExPolygon> {
    const HALF_SIZE_MM: f32 = 1.0;
    let half = slicer_ir::mm_to_units(HALF_SIZE_MM);
    // Built-in registry keys cannot carry a `Custom` annotation (the only
    // sanctioned constructor rejects colliding names), so there are no boxes
    // to extract for one.
    let Ok(semantic) = PaintSemantic::custom(semantic_name) else {
        return Vec::new();
    };
    let Some(vals) = segment_annotations
        .get(&semantic)
        .and_then(|per_poly| per_poly.get(poly_idx))
    else {
        return Vec::new();
    };
    poly.contour
        .points
        .iter()
        .enumerate()
        .filter(|(i, _)| matches!(vals.get(*i), Some(Some(PaintValue::Flag(true)))))
        .map(|(_, pt)| seam_paint_box(*pt, half))
        .collect()
}

/// Build a small axis-aligned square `ExPolygon` centered on `center` with
/// `half`-unit half-size (see [`seam_paint_boxes`]).
fn seam_paint_box(center: slicer_ir::Point2, half: i64) -> ExPolygon {
    ExPolygon {
        contour: slicer_ir::Polygon {
            points: vec![
                slicer_ir::Point2 {
                    x: center.x - half,
                    y: center.y - half,
                },
                slicer_ir::Point2 {
                    x: center.x + half,
                    y: center.y - half,
                },
                slicer_ir::Point2 {
                    x: center.x + half,
                    y: center.y + half,
                },
                slicer_ir::Point2 {
                    x: center.x - half,
                    y: center.y + half,
                },
            ],
        },
        holes: Vec::new(),
    }
}

/// Test whether a point lies strictly inside any polygon in the given slice.
///
/// Returns `true` iff `pt` is strictly inside at least one `ExPolygon` contour
/// (i.e. the standard ray-casting winding test resolves to inside). A point
/// exactly ON a boundary edge returns `false` (strict-inside semantics).
///
/// Used for per-vertex `is_bridge` derivation against `region.bridge_areas()`.
pub fn point_in_any_polygon(pt: &Point2, polys: &[ExPolygon]) -> bool {
    polys
        .iter()
        .any(|ep| point_in_polygon_strict(pt, &ep.contour.points))
}

/// Ray-casting point-in-polygon test. Returns `true` iff `pt` is strictly inside
/// the polygon defined by `verts` (closed implicitly). Returns `false` for a point
/// exactly on a boundary edge.
fn point_in_polygon_strict(pt: &Point2, verts: &[Point2]) -> bool {
    let n = verts.len();
    if n < 3 {
        return false;
    }
    let mut j = n - 1;
    for i in 0..n {
        let vi = &verts[i];
        let vj = &verts[j];
        // Check exact boundary — return false for on-edge points.
        // The cross product of (vj→vi) × (vj→pt) == 0 and t in [0,1] means on-edge.
        let dx = vi.x - vj.x;
        let dy = vi.y - vj.y;
        let ex = pt.x - vj.x;
        let ey = pt.y - vj.y;
        let cross = dx * ey - dy * ex;
        if cross == 0 {
            // Collinear — check if pt is between vj and vi.
            let t_num_x = ex;
            let t_num_y = ey;
            let in_x = if dx != 0 {
                (t_num_x >= 0) == (dx > 0) && t_num_x.unsigned_abs() <= dx.unsigned_abs()
            } else {
                ex == 0
            };
            let in_y = if dy != 0 {
                (t_num_y >= 0) == (dy > 0) && t_num_y.unsigned_abs() <= dy.unsigned_abs()
            } else {
                ey == 0
            };
            if in_x && in_y {
                return false; // on the boundary
            }
        }
        j = i;
    }
    slicer_ir::polygon_predicate::point_in_ring_units(verts, pt.x, pt.y)
}

fn close_loop<T: Clone>(items: &mut Vec<T>) {
    if let Some(first) = items.first().cloned() {
        items.push(first);
    }
}

// ── Wall sequence reorder (T-054, T-054b, T-054c) ────────────────────────

/// Wall emission sequence. Per OrcaSlicer `PerimeterGenerator::process`
/// (PerimeterGenerator.cpp:1801-1913).
///
/// - `InnerOuter` (canonical): `[Outer, Inner_0, Inner_1, ...]`. Most common.
/// - `OuterInner` (reversed): `[..., Inner_1, Inner_0, Outer]`. The first wall
///   emitted is the innermost; the outer is emitted last. Stronger outer corners.
/// - `InnerOuterInner` (sandwich): per-outer-contour grouping `[Inner_0, Outer,
///   Inner_1, ...]`. The first inner is emitted first, then the outer, then
///   the remaining inner walls. Improves outer-corner strength while keeping
///   inner walls first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WallSequence {
    /// Outer wall first, then inner walls (canonical).
    InnerOuter,
    /// Inner walls first, then outer wall last (reversed).
    OuterInner,
    /// Sandwich: first inner, then outer, then remaining inners.
    InnerOuterInner,
}

/// Reorder the generated `Vec<WallLoop>` per the configured `WallSequence`.
/// Per ADR-0011, the in-module wall tree is built during generation and
/// discarded after this call — the IR stays flat.
///
/// This is a pure function: same input → same output. No randomness, no global
/// state.
///
/// `tree` is a parallel slice of `PolygonTreeNode` (one per input polygon)
/// used to group outer-contour children for the sandwich mode. When `tree` is
/// empty or the mode is `InnerOuter` / `OuterInner`, the function falls back
/// to flat reordering (no per-outer-contour grouping).
pub fn wall_sequence_reorder(
    walls: &mut Vec<slicer_ir::WallLoop>,
    mode: WallSequence,
    tree: &[crate::polygon_tree::PolygonTreeNode],
) {
    if walls.is_empty() {
        return;
    }
    match mode {
        WallSequence::InnerOuter => {
            // Canonical order: outer (index 0) first, then inner (indices 1..N).
            // No reordering needed — generation already produces this order.
        }
        WallSequence::OuterInner => {
            // Reversed: outer (index 0) last, then inner (indices 1..N).
            walls.reverse();
        }
        WallSequence::InnerOuterInner => {
            // Sandwich: first inner, then outer, then remaining inners.
            // The walls Vec has shape `[Outer, Inner_0, Inner_1, ..., Inner_{N-1}]`.
            // After reorder: `[Inner_0, Outer, Inner_1, ..., Inner_{N-1}]`.
            let n = walls.len();
            if n == 2 {
                walls.swap(0, 1);
            } else if n >= 3 {
                let outer = walls[0].clone();
                let inners: Vec<_> = walls[1..].to_vec();
                walls.clear();
                walls.push(inners[0].clone());
                walls.push(outer);
                for inner in inners.iter().skip(1) {
                    walls.push(inner.clone());
                }
            }
        }
    }
    // `tree` is the in-module scaffold from ADR-0011; documented but unused in
    // the M1 implementation (per-outer-contour grouping happens in the caller
    // by passing per-contour wall subsets to this function for the sandwich
    // mode in M2). Suppress the unused warning without dropping the parameter.
    let _ = tree;
}

// ── Steep-overhang wall reversal (`overhang_reverse` family) ─────────────

/// Canonical `EPSILON` (`libslic3r.h`) in millimetres. A resolved threshold
/// below this marks the wall class steep unconditionally.
pub const STEEP_OVERHANG_EPSILON_MM: f64 = 1e-4;

/// Canonical `SCALED_EPSILON` in millimetres: one port unit (1 unit = 100 nm).
pub const STEEP_OVERHANG_SCALED_EPSILON_MM: f32 = 1e-4;

/// Sentinel `island` value for a wall whose first point lies in no input
/// island (or only inside a hole). Such a wall is skipped for both steep
/// detection and reversal.
pub const NO_ISLAND: usize = usize::MAX;

/// Per-invocation inputs both perimeter holders resolve from config, mirroring
/// canonical `detect_steep_overhang` (`PerimeterGenerator.cpp`).
#[derive(Debug, Clone, PartialEq)]
pub struct SteepOverhangParams {
    /// `overhang_reverse && layer_index % 2 == 1 && layer_index > raft_layers`.
    pub eligible: bool,
    /// Canonical `detect_overhang_wall`. `false` marks both classes steep on
    /// every island that has a wall.
    pub detect_overhang_wall: bool,
    /// Canonical `overhang_reverse_internal_only`.
    pub internal_only: bool,
    /// Raw `overhang_reverse_threshold` magnitude (mm unless percent).
    pub threshold_value: f64,
    /// Whether `threshold_value` is a percentage of each path width.
    pub threshold_is_percent: bool,
    /// Nozzle diameter in mm, used for the half-nozzle lower footprint and
    /// the arachne second arm.
    pub nozzle_diameter_mm: f64,
    /// Arachne's `erOverhangPerimeter` second arm (`true` on arachne,
    /// `false` on classic).
    pub second_arm: bool,
    /// Extra bbox growth in port units around each width group's bbox
    /// (classic `SCALED_EPSILON` = 1, arachne 0).
    pub bbox_growth_units: i64,
}

impl Default for SteepOverhangParams {
    fn default() -> Self {
        Self {
            eligible: true,
            detect_overhang_wall: true,
            internal_only: false,
            threshold_value: 50.0,
            threshold_is_percent: true,
            nozzle_diameter_mm: 0.4,
            second_arm: false,
            bbox_growth_units: 0,
        }
    }
}

/// The previous layer's lower footprint for one region-layer, built once from
/// `SliceRegionView::prev_layer_boundary()` and `!overhang_areas().is_empty()`.
///
/// `prev_layer_boundary` is the region's concatenated previous-layer polygons
/// and is NOT pre-unioned; touching regions would leave a channel along their
/// shared edge under a negative offset, so the union happens here.
#[derive(Debug, Clone, PartialEq)]
pub struct LowerFootprint {
    /// Whether the region had any overhang area on this layer. When `false`,
    /// the region lies inside the previous footprint and the threshold arm can
    /// only fire through `threshold < EPSILON`; the second arm cannot fire.
    pub has_overhang: bool,
    /// `union_ex(prev_layer_boundary)`.
    pub unioned: Vec<ExPolygon>,
    /// `offset_with_miter_limit(unioned, 0.5 * nozzle, Miter, 3, 0)` —
    /// canonical `lower_slices_polygons()`.
    pub grown_half_nozzle: Vec<ExPolygon>,
}

impl LowerFootprint {
    /// Build the unioned lower footprint and its half-nozzle-grown companion.
    #[must_use]
    pub fn new(
        prev_layer_boundary: &[ExPolygon],
        has_overhang: bool,
        nozzle_diameter_mm: f64,
    ) -> Self {
        let unioned = if prev_layer_boundary.is_empty() {
            Vec::new()
        } else {
            union_ex(prev_layer_boundary)
        };
        let grown_half_nozzle = if unioned.is_empty() {
            Vec::new()
        } else {
            offset_with_miter_limit(
                &unioned,
                (0.5 * nozzle_diameter_mm) as f32,
                OffsetJoinType::Miter,
                ORCA_DEFAULT_MITER_LIMIT as f32,
                0.0,
            )
        };
        Self {
            has_overhang,
            unioned,
            grown_half_nozzle,
        }
    }
}

/// Borrowed view over one emitted wall for steep-overhang detection.
#[derive(Debug, Clone, Copy)]
pub struct SteepWall<'a> {
    /// Wall path points (mm).
    pub points: &'a [Point3WithWidth],
    /// Per-vertex widths (mm), parallel with `points`.
    pub widths: &'a [f32],
    /// Whether the path is a closed loop. Open walls take part in detection
    /// (with `is_contour = false`) but are never reversed.
    pub is_closed: bool,
    /// Steep class: contour (`true`) or hole (`false`). Open walls are always
    /// `false` (hole class), matching canonical `ExtrusionLine::is_contour()`.
    pub is_contour: bool,
    /// Outer loop (`perimeter_index == 0`).
    pub is_outer: bool,
    /// Owning island index, or [`NO_ISLAND`].
    pub island: usize,
}

/// Non-borrowing wall metadata for [`reorient_steep_walls`].
///
/// `reorient_steep_walls` mutates the walls, so it cannot take a slice of
/// borrowed [`SteepWall`] views alongside those mutable borrows; it builds the
/// borrowed view internally from each wall plus this metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SteepWallMeta {
    /// Whether the wall path is closed.
    pub is_closed: bool,
    /// Raw contour class (`line.is_closed && input_clockwise` on arachne; the
    /// ring `is_contour` flag on classic).
    pub is_contour: bool,
    /// `perimeter_index == 0`.
    pub is_outer: bool,
    /// Owning island index from [`island_of`], or [`NO_ISLAND`].
    pub island: usize,
}

/// Per-island steep classes, mirroring canonical `steep_overhang_contour` /
/// `steep_overhang_hole`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SteepOverhangFlags {
    /// Contour loops are steep.
    pub contour: bool,
    /// Hole loops are steep.
    pub hole: bool,
}

impl SteepOverhangFlags {
    /// Mark the class of a steep wall.
    pub fn mark(&mut self, is_contour: bool) {
        if is_contour {
            self.contour = true;
        } else {
            self.hole = true;
        }
    }

    /// Whether a wall of class `is_contour` is steep.
    #[must_use]
    pub fn is_steep(&self, is_contour: bool) -> bool {
        if is_contour {
            self.contour
        } else {
            self.hole
        }
    }
}

/// One constant-width path produced by canonical `thick_polyline_to_multi_path`
/// width assignment. `points` are scaled integer units (1 unit = 100 nm).
#[derive(Debug, Clone, PartialEq)]
pub struct CanonicalWidthPath {
    /// Extrusion width in mm (the path's first line's width; conversions from
    /// spacing add a constant that commutes with `max` and differences).
    pub width_mm: f32,
    /// Path vertices in scaled integer units.
    pub points: Vec<Point2>,
}

/// Port of canonical `clip_clipper_polygon_with_subject_bbox`
/// (`ClipperUtils.cpp`) keep/drop decision with `get_entire_polygons = true`.
/// Returns `true` when the ring's bbox-clipped form is non-empty (so the whole
/// ring is kept), `false` when it is empty (dropped).
fn ring_kept_by_subject_bbox(points: &[Point2], bbox: &BoundingBox2) -> bool {
    const LEFT: u8 = 1;
    const RIGHT: u8 = 2;
    const TOP: u8 = 4;
    const BOTTOM: u8 = 8;
    let count = points.len();
    if count < 3 {
        return false;
    }
    let sides = |p: &Point2| -> u8 {
        let mut side = 0u8;
        if p.x < bbox.min.x {
            side |= LEFT;
        }
        if p.x > bbox.max.x {
            side |= RIGHT;
        }
        if p.y < bbox.min.y {
            side |= BOTTOM;
        }
        if p.y > bbox.max.y {
            side |= TOP;
        }
        side
    };
    let mut sides_prev = sides(&points[count - 1]);
    let mut sides_this = sides(&points[0]);
    let mut kept = false;
    let last = count - 1;
    for i in 0..last {
        let sides_next = sides(&points[i + 1]);
        if sides_this == 0 || (sides_prev & sides_this & sides_next) == 0 {
            // With get_entire_polygons = true canonical replaces `out` with the
            // whole source ring once any point is kept; we only need non-empty.
            kept = true;
            sides_prev = sides_this;
        }
        sides_this = sides_next;
    }
    kept
}

/// Select lower-slice rings the way canonical
/// `clip_clipper_polygons_with_subject_bbox(..., true)` does: each contour and
/// each hole of `lower` is kept whole when its bbox-clipped form is non-empty
/// and dropped otherwise. Kept contours are rebuilt with their kept holes; a
/// dropped hole is filled, exactly as in canonical's `Polygons` offset.
#[must_use]
pub fn select_lower_rings(lower: &[ExPolygon], bbox: &BoundingBox2) -> Vec<ExPolygon> {
    let mut out = Vec::new();
    for expolygon in lower {
        if !ring_kept_by_subject_bbox(&expolygon.contour.points, bbox) {
            continue;
        }
        let holes = expolygon
            .holes
            .iter()
            .filter(|hole| ring_kept_by_subject_bbox(&hole.points, bbox))
            .cloned()
            .collect();
        out.push(ExPolygon {
            contour: expolygon.contour.clone(),
            holes,
        });
    }
    out
}

/// Offset polygons with OrcaSlicer's default miter limit and zero arc
/// tolerance (miter join emits no arcs).
fn offset_orca_default(polygons: &[ExPolygon], delta_mm: f32) -> Vec<ExPolygon> {
    if polygons.is_empty() {
        return Vec::new();
    }
    offset_with_miter_limit(
        polygons,
        delta_mm,
        OffsetJoinType::Miter,
        ORCA_DEFAULT_MITER_LIMIT as f32,
        0.0,
    )
}

/// Canonical `detect_steep_overhang`'s polyline test: does any segment of
/// `polylines` survive `diff_pl(polylines, offset(lower, offset_mm))`?
///
/// `diff_pl` is expressed as `clip_polylines` against the complement of the
/// offset set inside `bbox` padded by 1 mm (following
/// `floating_edges_of_gated_area`). `clip_polylines` pre-inflates its clip
/// universe by one unit (100 nm), which shrinks the offset hole by one unit;
/// growing the offset by one extra unit (`+ STEEP_OVERHANG_SCALED_EPSILON_MM`)
/// makes the NET delta canonical's `offset_mm`.
fn segments_exit_polylines(
    polylines: &[Vec<Point2>],
    lower: &[ExPolygon],
    offset_mm: f32,
    bbox: &BoundingBox2,
) -> bool {
    if polylines.iter().all(|polyline| polyline.len() < 2) {
        return false;
    }
    let net_delta = offset_mm + STEEP_OVERHANG_SCALED_EPSILON_MM;
    let offset_set = offset_orca_default(lower, net_delta);
    if offset_set.is_empty() {
        return true;
    }
    const PAD_UNITS: i64 = 10_000; // 1 mm
    let rect = ExPolygon {
        contour: Polygon {
            points: vec![
                Point2 {
                    x: bbox.min.x - PAD_UNITS,
                    y: bbox.min.y - PAD_UNITS,
                },
                Point2 {
                    x: bbox.max.x + PAD_UNITS,
                    y: bbox.min.y - PAD_UNITS,
                },
                Point2 {
                    x: bbox.max.x + PAD_UNITS,
                    y: bbox.max.y + PAD_UNITS,
                },
                Point2 {
                    x: bbox.min.x - PAD_UNITS,
                    y: bbox.max.y + PAD_UNITS,
                },
            ],
        },
        holes: Vec::new(),
    };
    let complement = difference(&[rect], &offset_set);
    if complement.is_empty() {
        return false;
    }
    !clip_polylines(polylines, &complement).is_empty()
}

fn point3_to_units(point: &Point3WithWidth) -> Point2 {
    Point2::from_mm(point.x, point.y)
}

fn polyline_from_points(points: &[Point3WithWidth]) -> Vec<Point2> {
    points.iter().map(point3_to_units).collect()
}

/// Canonical `detect_steep_overhang` polyline test for one wall polyline:
/// `true` when some segment exits `offset(lower, offset_mm)`.
///
/// `lower` should already be the bbox-selected rings from
/// [`select_lower_rings`]; `bbox` is the same group bbox (used only to bound
/// the complement clip universe).
#[must_use]
pub fn segments_exit(
    points: &[Point3WithWidth],
    lower: &[ExPolygon],
    offset_mm: f32,
    bbox: &BoundingBox2,
) -> bool {
    if points.len() < 2 {
        return false;
    }
    segments_exit_polylines(&[polyline_from_points(points)], lower, offset_mm, bbox)
}

/// `true` when any segment of `points` lies inside (or on) `set`.
/// Canonical `intersection_pl` support test.
#[must_use]
pub fn segments_touch(points: &[Point3WithWidth], set: &[ExPolygon]) -> bool {
    if points.len() < 2 || set.is_empty() {
        return false;
    }
    !clip_polylines(&[polyline_from_points(points)], set).is_empty()
}

fn point3_bbox(points: &[Point3WithWidth], growth_units: i64) -> Option<BoundingBox2> {
    let mut min = Point2 {
        x: i64::MAX,
        y: i64::MAX,
    };
    let mut max = Point2 {
        x: i64::MIN,
        y: i64::MIN,
    };
    for point in points {
        let p = point3_to_units(point);
        min.x = min.x.min(p.x);
        min.y = min.y.min(p.y);
        max.x = max.x.max(p.x);
        max.y = max.y.max(p.y);
    }
    if min.x > max.x {
        return None;
    }
    Some(BoundingBox2 {
        min: Point2 {
            x: min.x - growth_units,
            y: min.y - growth_units,
        },
        max: Point2 {
            x: max.x + growth_units,
            y: max.y + growth_units,
        },
    })
}

fn polylines_bbox(polylines: &[Vec<Point2>], growth_units: i64) -> Option<BoundingBox2> {
    let mut min = Point2 {
        x: i64::MAX,
        y: i64::MAX,
    };
    let mut max = Point2 {
        x: i64::MIN,
        y: i64::MIN,
    };
    for point in polylines.iter().flatten() {
        min.x = min.x.min(point.x);
        min.y = min.y.min(point.y);
        max.x = max.x.max(point.x);
        max.y = max.y.max(point.y);
    }
    if min.x > max.x {
        return None;
    }
    Some(BoundingBox2 {
        min: Point2 {
            x: min.x - growth_units,
            y: min.y - growth_units,
        },
        max: Point2 {
            x: max.x + growth_units,
            y: max.y + growth_units,
        },
    })
}

/// Port of canonical `thick_polyline_to_multi_path` (`VariableWidth.cpp`)
/// width assignment on emitted wall points/widths:
///
/// 1. split every segment whose endpoint widths differ by more than `0.05` mm
///    into `ceil(delta / 0.05)` equal sub-segments with linearly interpolated
///    endpoint widths;
/// 2. give each sub-segment `max(a_width, b_width)`;
/// 3. merge consecutive sub-segments whose width is within `1e-4` mm of the
///    running path's width, keeping the running path's first width.
///
/// Classic passes uniform role widths, so the result is one path at that
/// width. Tiny segments below `SCALED_EPSILON` (1e-4 mm) are skipped as
/// canonical drops them from `thick_polyline_to_multi_path`.
#[must_use]
pub fn canonical_segment_widths(
    points: &[Point3WithWidth],
    widths: &[f32],
) -> Vec<CanonicalWidthPath> {
    const TOLERANCE_MM: f64 = 0.05;
    const MERGE_TOLERANCE_MM: f64 = 1e-4;
    let count = points.len().min(widths.len());
    if count < 2 {
        return Vec::new();
    }
    let mut paths: Vec<CanonicalWidthPath> = Vec::new();
    for i in 0..count - 1 {
        let a = &points[i];
        let b = &points[i + 1];
        let dx = f64::from(b.x) - f64::from(a.x);
        let dy = f64::from(b.y) - f64::from(a.y);
        let line_len = (dx * dx + dy * dy).sqrt();
        if line_len < 1e-4 {
            continue;
        }
        let a_width = f64::from(widths[i]);
        let b_width = f64::from(widths[i + 1]);
        let delta = (a_width - b_width).abs();
        let segments = if delta > TOLERANCE_MM {
            (delta / TOLERANCE_MM).ceil().max(1.0) as usize
        } else {
            1
        };
        for j in 0..segments {
            let t0 = j as f64 / segments as f64;
            let t1 = (j + 1) as f64 / segments as f64;
            let wa = a_width + (b_width - a_width) * t0;
            let wb = a_width + (b_width - a_width) * t1;
            let width = (wa.max(wb)) as f32;
            let start = Point2::from_mm(
                (f64::from(a.x) + dx * t0) as f32,
                (f64::from(a.y) + dy * t0) as f32,
            );
            let end = Point2::from_mm(
                (f64::from(a.x) + dx * t1) as f32,
                (f64::from(a.y) + dy * t1) as f32,
            );
            let merge = paths.last().is_some_and(|path| {
                (f64::from(path.width_mm) - f64::from(width)).abs() <= MERGE_TOLERANCE_MM
            });
            if merge {
                let path = paths.last_mut().expect("checked non-empty");
                if path.points.last() != Some(&start) {
                    path.points.push(start);
                }
                path.points.push(end);
            } else {
                paths.push(CanonicalWidthPath {
                    width_mm: width,
                    points: vec![start, end],
                });
            }
        }
    }
    paths
}

/// Canonical `detect_steep_overhang` threshold arm plus arachne's second arm.
///
/// The threshold arm reproduces `detect_steep_overhang` with
/// `canonical_segment_widths` grouping each path by exact width, selecting
/// lower rings by the group's bbox (grown by `bbox_growth_units`), and testing
/// `diff_pl` against the offset lower footprint. The second arm (arachne only)
/// marks the wall steep when any segment exits the lower footprint grown by
/// `0.5 * nozzle_diameter`.
#[must_use]
pub fn is_steep_wall(
    wall: &SteepWall<'_>,
    lower: &LowerFootprint,
    params: &SteepOverhangParams,
) -> bool {
    let mut paths = canonical_segment_widths(wall.points, wall.widths);
    if paths.is_empty() {
        return false;
    }
    // Canonical `std::map<double, ExtrusionPaths>` keyed by exact path width.
    // Sorting by total order and grouping equal widths gives the same buckets.
    paths.sort_by(|left, right| left.width_mm.total_cmp(&right.width_mm));
    let mut start = 0usize;
    while start < paths.len() {
        let width = paths[start].width_mm;
        let mut end = start + 1;
        while end < paths.len() && paths[end].width_mm == width {
            end += 1;
        }
        let group_paths: Vec<Vec<Point2>> = paths[start..end]
            .iter()
            .map(|path| path.points.clone())
            .collect();
        let w = f64::from(width);
        let threshold = if params.threshold_is_percent {
            params.threshold_value / 100.0 * w
        } else {
            params.threshold_value
        };
        if threshold < STEEP_OVERHANG_EPSILON_MM {
            return true;
        }
        if lower.has_overhang {
            if lower.unioned.is_empty() {
                return true;
            }
            if let Some(bbox) = polylines_bbox(&group_paths, params.bbox_growth_units) {
                let selected = select_lower_rings(&lower.unioned, &bbox);
                let offset_mm = (threshold - 0.5 * w) as f32;
                if segments_exit_polylines(&group_paths, &selected, offset_mm, &bbox) {
                    return true;
                }
            }
        }
        start = end;
    }
    if params.second_arm && lower.has_overhang && wall.points.len() >= 2 {
        // Canonical arachne clips lower_slices_polygons against the extrusion
        // bbox grown by SCALED_EPSILON and marks the class steep when any
        // erOverhangPerimeter path survives `diff_pl(extrusion, grown_lower)`.
        if let Some(bbox) = point3_bbox(wall.points, 1) {
            let selected = select_lower_rings(&lower.grown_half_nozzle, &bbox);
            let polyline = polyline_from_points(wall.points);
            if segments_exit_polylines(&[polyline], &selected, 0.0, &bbox) {
                return true;
            }
        }
    }
    false
}

/// Whether any part of the wall lies inside the lower footprint grown by
/// `0.5 * nozzle_diameter` (canonical `lower_polygons_series->back()` /
/// `lower_slices_polygons()` support test). A region with no overhang area has
/// no lower-footprint departure, so it counts as supported.
#[must_use]
pub fn has_supported_portion(wall: &SteepWall<'_>, lower: &LowerFootprint) -> bool {
    !lower.has_overhang || segments_touch(wall.points, &lower.grown_half_nozzle)
}

/// Island whose contour contains `(x_mm, y_mm)` and none of whose holes do,
/// using `point_in_contour_winding` with `eps_mm = 0.001`.
#[must_use]
pub fn island_of(x_mm: f64, y_mm: f64, islands: &[ExPolygon]) -> Option<usize> {
    const EPS_MM: f64 = 0.001;
    islands.iter().position(|island| {
        point_in_contour_winding(&island.contour, x_mm, y_mm, EPS_MM)
            && !island
                .holes
                .iter()
                .any(|hole| point_in_contour_winding(hole, x_mm, y_mm, EPS_MM))
    })
}

/// Reverse a wall loop's path points and its parallel `widths` and
/// `feature_flags` arrays in lockstep. The closed N+1 representation keeps its
/// closing repeat under a full reversal.
pub fn reverse_wall_loop(wall: &mut WallLoop) {
    wall.path.points.reverse();
    wall.width_profile.widths.reverse();
    wall.feature_flags.reverse();
}

/// Per-island steep-overhang detection and class-wide wall-loop reversal.
///
/// Returns immediately when `!params.eligible` (keeping the default path
/// inert). With `detect_overhang_wall == false`, both classes are marked steep
/// on every island that has a wall. Otherwise each wall is tested with
/// [`is_steep_wall`], short-circuiting a class once it is set for its island.
/// Then every closed wall of a steep island/class is reversed unless
/// `internal_only` skips an outer wall (always on the no-detect arm, and on the
/// detect arm when it has a supported portion).
pub fn reorient_steep_walls(
    walls: &mut [&mut WallLoop],
    meta: &[SteepWallMeta],
    lower: &LowerFootprint,
    params: &SteepOverhangParams,
) {
    if !params.eligible || walls.is_empty() {
        return;
    }
    let mut flags: BTreeMap<usize, SteepOverhangFlags> = BTreeMap::new();
    if !params.detect_overhang_wall {
        for entry in meta {
            if entry.island == NO_ISLAND {
                continue;
            }
            let island_flags = flags.entry(entry.island).or_default();
            island_flags.contour = true;
            island_flags.hole = true;
        }
    } else {
        for (wall, entry) in walls.iter().zip(meta.iter()) {
            if entry.island == NO_ISLAND {
                continue;
            }
            let island_flags = flags.entry(entry.island).or_default();
            if island_flags.is_steep(entry.is_contour) {
                continue;
            }
            let view = SteepWall {
                points: &wall.path.points,
                widths: &wall.width_profile.widths,
                is_closed: entry.is_closed,
                is_contour: entry.is_contour,
                is_outer: entry.is_outer,
                island: entry.island,
            };
            if is_steep_wall(&view, lower, params) {
                island_flags.mark(entry.is_contour);
            }
        }
    }
    for (wall, entry) in walls.iter_mut().zip(meta.iter()) {
        if entry.island == NO_ISLAND || !entry.is_closed {
            continue;
        }
        let Some(island_flags) = flags.get(&entry.island) else {
            continue;
        };
        if !island_flags.is_steep(entry.is_contour) {
            continue;
        }
        if params.internal_only && entry.is_outer {
            let skip = if !params.detect_overhang_wall {
                true
            } else {
                let view = SteepWall {
                    points: &wall.path.points,
                    widths: &wall.width_profile.widths,
                    is_closed: entry.is_closed,
                    is_contour: entry.is_contour,
                    is_outer: entry.is_outer,
                    island: entry.island,
                };
                has_supported_portion(&view, lower)
            };
            if skip {
                continue;
            }
        }
        reverse_wall_loop(wall);
    }
}

// ── Canonical overhang-wall geometric split (`erOverhangPerimeter`) ─────

/// How the split's overhang wall span derives its PnP width and flow factor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum OverhangWallSpec {
    /// Classic path: every overhang point takes the constant
    /// `overhang_flow` width and the canonical
    /// `mm3_per_mm_overhang / (width × layer_height)` flow factor.
    Constant {
        /// `overhang_flow.width()` in millimetres.
        width_mm: f32,
        /// Canonical flow multiplier represented on `Point3WithWidth`.
        flow_factor: f32,
    },
    /// Arachne path: canonical `thick_polyline_to_multi_path` converts the
    /// clipped per-vertex spacing through `overhang_flow` unless the flow is a
    /// thick-bridge round-thread flow (which overrides width with the thread
    /// diameter).
    Arachne {
        /// Canonical `LayerRegion::bridging_flow` result.
        flow: CanonicalFlow,
        /// Layer height in millimetres used to recover PnP source spacing.
        layer_height_mm: f32,
    },
}

impl OverhangWallSpec {
    /// Apply this overhang flow to one output point (width + flow factor).
    fn apply(&self, point: &mut Point3WithWidth) {
        let (width_mm, flow_factor) = match *self {
            Self::Constant {
                width_mm,
                flow_factor,
            } => (width_mm, flow_factor),
            Self::Arachne {
                flow,
                layer_height_mm,
            } => overhang_flow_point(&flow, point.width, layer_height_mm, true),
        };
        if width_mm.is_finite() && width_mm > 0.0 {
            point.width = width_mm;
        }
        if flow_factor.is_finite() && flow_factor > 0.0 {
            point.flow_factor = flow_factor;
        }
    }
}

fn polyline_units(points: &[Point3WithWidth]) -> Vec<Point2> {
    points
        .iter()
        .map(|point| Point2::from_mm(point.x, point.y))
        .collect()
}

fn polyline_length_units(points: &[Point2]) -> f64 {
    points
        .windows(2)
        .map(|pair| {
            let dx = (pair[1].x - pair[0].x) as f64;
            let dy = (pair[1].y - pair[0].y) as f64;
            (dx * dx + dy * dy).sqrt()
        })
        .sum()
}

fn nearest_source_segment(source: &[Point2], x: f64, y: f64) -> Option<(usize, f64, f64)> {
    if source.len() < 2 {
        return None;
    }
    let mut best: Option<(usize, f64, f64)> = None;
    for index in 0..source.len() - 1 {
        let ax = source[index].x as f64;
        let ay = source[index].y as f64;
        let bx = source[index + 1].x as f64;
        let by = source[index + 1].y as f64;
        let dx = bx - ax;
        let dy = by - ay;
        let length_sq = dx * dx + dy * dy;
        let t = if length_sq > 0.0 {
            (((x - ax) * dx + (y - ay) * dy) / length_sq).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let px = ax + t * dx;
        let py = ay + t * dy;
        let dist_sq = (x - px) * (x - px) + (y - py) * (y - py);
        let replace = match best {
            None => true,
            Some((best_index, _, best_dist_sq)) => {
                dist_sq < best_dist_sq || (dist_sq == best_dist_sq && index < best_index)
            }
        };
        if replace {
            best = Some((index, t, dist_sq));
        }
    }
    best
}

fn orient_split_polyline_like_source(polyline: &mut [Point2], source: &[Point2]) {
    if polyline.len() < 2 || source.len() < 2 {
        return;
    }
    for pair in polyline.windows(2) {
        let dx = (pair[1].x - pair[0].x) as f64;
        let dy = (pair[1].y - pair[0].y) as f64;
        if dx * dx + dy * dy <= 1e-6 {
            continue;
        }
        let mid_x = (pair[0].x as f64 + pair[1].x as f64) * 0.5;
        let mid_y = (pair[0].y as f64 + pair[1].y as f64) * 0.5;
        if let Some((index, _, _)) = nearest_source_segment(source, mid_x, mid_y) {
            let sdx = (source[index + 1].x - source[index].x) as f64;
            let sdy = (source[index + 1].y - source[index].y) as f64;
            if dx * sdx + dy * sdy < 0.0 {
                polyline.reverse();
            }
        }
        break;
    }
}

fn source_parameter(source: &[Point2], point: Point2) -> f64 {
    nearest_source_segment(source, point.x as f64, point.y as f64)
        .map(|(index, t, _)| index as f64 + t)
        .unwrap_or(f64::INFINITY)
}

fn applied_copy(wall: &WallLoop, spec: &OverhangWallSpec, overhang: bool) -> WallLoop {
    let mut out = wall.clone();
    if !overhang {
        return out;
    }
    out.path.role = ExtrusionRole::OverhangPerimeter;
    for point in &mut out.path.points {
        spec.apply(point);
    }
    out.width_profile = WidthProfile {
        widths: out.path.points.iter().map(|point| point.width).collect(),
    };
    out
}

fn materialize_split_piece(
    wall: &WallLoop,
    source_units: &[Point2],
    piece_units: &[Point2],
    spec: &OverhangWallSpec,
    overhang: bool,
) -> Option<WallLoop> {
    if piece_units.len() < 2 {
        return None;
    }
    if piece_units == source_units && wall.path.points.len() == source_units.len() {
        return Some(applied_copy(wall, spec, overhang));
    }
    let source_points = &wall.path.points;
    let source_flags = &wall.feature_flags;
    let mut points = Vec::with_capacity(piece_units.len());
    let mut flags = Vec::with_capacity(piece_units.len());
    for unit_point in piece_units {
        let (segment_index, t) =
            nearest_source_segment(source_units, unit_point.x as f64, unit_point.y as f64)
                .map(|(index, t, _)| (index, t as f32))
                .unwrap_or((0, 0.0));
        let start_index = segment_index.min(source_points.len().saturating_sub(1));
        let end_index = (start_index + 1).min(source_points.len().saturating_sub(1));
        let a = source_points[start_index];
        let b = source_points[end_index];
        let mut point = Point3WithWidth {
            x: units_to_mm(unit_point.x),
            y: units_to_mm(unit_point.y),
            z: a.z + (b.z - a.z) * t,
            width: a.width + (b.width - a.width) * t,
            flow_factor: a.flow_factor + (b.flow_factor - a.flow_factor) * t,
            overhang_quartile: if t <= 0.5 {
                a.overhang_quartile
            } else {
                b.overhang_quartile
            },
            dist_to_top_mm: a.dist_to_top_mm + (b.dist_to_top_mm - a.dist_to_top_mm) * t,
            overhang_distance_mm: match (a.overhang_distance_mm, b.overhang_distance_mm) {
                (Some(start), Some(end)) => Some(start + (end - start) * t),
                _ => {
                    if t <= 0.5 {
                        a.overhang_distance_mm
                    } else {
                        b.overhang_distance_mm
                    }
                }
            },
        };
        if overhang {
            spec.apply(&mut point);
        }
        points.push(point);
        let flag_index = if t <= 0.5 { start_index } else { end_index };
        flags.push(
            source_flags
                .get(flag_index)
                .cloned()
                .unwrap_or_else(default_feature_flags),
        );
    }
    let widths: Vec<f32> = points.iter().map(|point| point.width).collect();
    let mut out = wall.clone();
    out.path = ExtrusionPath3D {
        points,
        role: if overhang {
            ExtrusionRole::OverhangPerimeter
        } else {
            wall.path.role.clone()
        },
        speed_factor: wall.path.speed_factor,
        tool_index: wall.path.tool_index,
        order_lock: wall.path.order_lock,
    };
    out.width_profile = WidthProfile { widths };
    out.feature_flags = flags;
    Some(out)
}

/// Canonical `traverse_loops` / `traverse_extrusions` geometric overhang wall
/// split (`PerimeterGenerator.cpp`).
///
/// Splits one closed or open [`WallLoop`] against `grown_lower_footprint`
/// (`offset(lower_slices, nozzle_diameter / 2)`, canonical
/// `m_lower_slices_polygons` / `lower_polygons_series->back()`):
/// - spans inside the grown lower footprint keep the wall's role/width/flow;
/// - spans outside it become `ExtrusionRole::OverhangPerimeter` spans with
///   the supplied canonical overhang flow;
/// - a ring wholly inside/outside stays one WallLoop (preserving its closing
///   repeat and exact original coordinates); a mixed ring yields one open
///   WallLoop per clipped span, ordered along the source loop direction so a
///   later reversal composes with the split.
///
/// An empty `grown_lower_footprint` means the previous layer had no support
/// (canonical empty lower slices), so the whole loop is overhang.
#[must_use]
pub fn split_wall_loop_overhang(
    wall: &WallLoop,
    grown_lower_footprint: &[ExPolygon],
    spec: &OverhangWallSpec,
) -> Vec<WallLoop> {
    if wall.path.points.len() < 2 {
        return vec![wall.clone()];
    }
    let source_units = polyline_units(&wall.path.points);
    if grown_lower_footprint.is_empty() {
        return vec![applied_copy(wall, spec, true)];
    }

    let supported_units =
        clip_polylines(std::slice::from_ref(&source_units), grown_lower_footprint);
    let mut min_x = i64::MAX;
    let mut min_y = i64::MAX;
    let mut max_x = i64::MIN;
    let mut max_y = i64::MIN;
    for point in &source_units {
        min_x = min_x.min(point.x);
        min_y = min_y.min(point.y);
        max_x = max_x.max(point.x);
        max_y = max_y.max(point.y);
    }
    const PAD_UNITS: i64 = 10_000;
    let universe = ExPolygon {
        contour: Polygon {
            points: vec![
                Point2 {
                    x: min_x - PAD_UNITS,
                    y: min_y - PAD_UNITS,
                },
                Point2 {
                    x: max_x + PAD_UNITS,
                    y: min_y - PAD_UNITS,
                },
                Point2 {
                    x: max_x + PAD_UNITS,
                    y: max_y + PAD_UNITS,
                },
                Point2 {
                    x: min_x - PAD_UNITS,
                    y: max_y + PAD_UNITS,
                },
            ],
        },
        holes: Vec::new(),
    };
    let complement = difference(&[universe], grown_lower_footprint);
    let overhang_units = if complement.is_empty() {
        Vec::new()
    } else {
        clip_polylines(std::slice::from_ref(&source_units), &complement)
    };

    let supported: Vec<&Vec<Point2>> = supported_units
        .iter()
        .filter(|polyline| polyline.len() >= 2 && polyline_length_units(polyline) > 0.0)
        .collect();
    let overhang: Vec<&Vec<Point2>> = overhang_units
        .iter()
        .filter(|polyline| polyline.len() >= 2 && polyline_length_units(polyline) > 0.0)
        .collect();
    if overhang.is_empty()
        && supported.len() == 1
        && supported[0].as_slice() == source_units.as_slice()
    {
        return vec![wall.clone()];
    }
    if supported.is_empty()
        && overhang.len() == 1
        && overhang[0].as_slice() == source_units.as_slice()
    {
        return vec![applied_copy(wall, spec, true)];
    }
    let mut pieces: Vec<(f64, bool, Vec<Point2>)> = Vec::new();
    for polyline in supported {
        let mut oriented = polyline.clone();
        orient_split_polyline_like_source(&mut oriented, &source_units);
        pieces.push((
            source_parameter(&source_units, oriented[0]),
            false,
            oriented,
        ));
    }
    for polyline in overhang {
        let mut oriented = polyline.clone();
        orient_split_polyline_like_source(&mut oriented, &source_units);
        pieces.push((source_parameter(&source_units, oriented[0]), true, oriented));
    }
    pieces.sort_by(|left, right| left.0.total_cmp(&right.0));
    let mut out = Vec::with_capacity(pieces.len());
    for (_, is_overhang, polyline) in pieces {
        if let Some(piece) =
            materialize_split_piece(wall, &source_units, &polyline, spec, is_overhang)
        {
            out.push(piece);
        }
    }
    if out.is_empty() {
        vec![wall.clone()]
    } else {
        out
    }
}

#[cfg(test)]
mod point_in_tests {
    use super::*;
    use slicer_ir::Polygon;

    fn square_with_hole() -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2 { x: 0, y: 0 },
                    Point2 { x: 10, y: 0 },
                    Point2 { x: 10, y: 10 },
                    Point2 { x: 0, y: 10 },
                ],
            },
            holes: vec![Polygon {
                points: vec![
                    Point2 { x: 4, y: 4 },
                    Point2 { x: 6, y: 4 },
                    Point2 { x: 6, y: 6 },
                    Point2 { x: 4, y: 6 },
                ],
            }],
        }
    }

    #[test]
    fn point_in_any_polygon_excludes_edges_and_keeps_contour_only_semantics() {
        let polys = vec![square_with_hole()];
        assert!(!point_in_any_polygon(&Point2 { x: 0, y: 5 }, &polys));
        assert!(!point_in_any_polygon(&Point2 { x: 5, y: 0 }, &polys));
        assert!(point_in_any_polygon(&Point2 { x: 2, y: 2 }, &polys));
        assert!(!point_in_any_polygon(&Point2 { x: 20, y: 2 }, &polys));
        // This caller derives bridge membership from contours only; holes are
        // deliberately not subtracted by point_in_any_polygon.
        assert!(point_in_any_polygon(&Point2 { x: 5, y: 5 }, &polys));
    }
}
