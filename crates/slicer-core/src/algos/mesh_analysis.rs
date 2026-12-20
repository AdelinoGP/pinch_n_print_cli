// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/TriangleMesh.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Mesh analysis algorithms.
//!
//! Produces a [`SurfaceClassificationIR`] from a [`MeshIR`] by classifying
//! each triangle's normal and grouping the results per object.

use std::collections::HashMap;

use rayon::prelude::*;

use slicer_ir::{
    ExPolygon, FacetClass, IndexedTriangleSet, MeshIR, ObjectId, ObjectSurfaceData, OverhangRegion,
    Point2, Point3, Polygon, SurfaceClassificationIR, SurfaceGroup, Transform3d,
    CURRENT_SURFACE_CLASSIFICATION_SCHEMA_VERSION,
};

/// Configuration for mesh analysis.
///
/// The three bridge fields are retained only so callers that construct the
/// struct keep compiling; `PrePass::MeshAnalysis` no longer produces
/// `bridge_regions`, so they have no effect on the output. The bridge product
/// was retired in perf-vs-orca ticket 150 after its reader census came back
/// empty.
#[derive(Debug, Clone, PartialEq)]
pub struct MeshAnalysisConfig {
    /// Retained for API compatibility; no longer consumed.
    pub min_bridge_length_mm: f32,
    /// Retained for API compatibility; no longer consumed.
    pub anchor_width_mm: f32,
    /// Retained for API compatibility; no longer consumed.
    pub expansion_margin_mm: f32,
    /// Facet-normal angle (from horizontal) above which a downward-facing facet is classified as Overhang.
    pub overhang_threshold_deg: f32,
}

impl Default for MeshAnalysisConfig {
    fn default() -> Self {
        Self {
            min_bridge_length_mm: 10.0,
            anchor_width_mm: 0.5,
            expansion_margin_mm: 1.0,
            overhang_threshold_deg: 45.0,
        }
    }
}

/// Default overhang threshold: a facet whose downward tilt is at or below
/// this angle (i.e. facing nearly straight down) is reported as an
/// overhang requiring support.
pub const DEFAULT_OVERHANG_THRESHOLD_DEG: f32 = 45.0;

/// Cosine-epsilon used to pick out top/bottom surfaces.
const TOP_BOTTOM_COSINE_EPSILON: f32 = 0.017_452_406; // cos(89°)→sin(1°) tolerance

/// Structured mesh-analysis failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MeshAnalysisError {
    /// An object's index buffer length is not a multiple of 3.
    IndicesNotMultipleOfThree {
        /// Object identifier.
        object_id: ObjectId,
        /// Reported index count.
        count: usize,
    },
    /// A triangle referenced a vertex index outside the vertex buffer.
    InvalidVertexIndex {
        /// Object identifier.
        object_id: ObjectId,
        /// Offending index value.
        index: u32,
        /// Vertex buffer length.
        vertex_count: usize,
    },
}

impl std::fmt::Display for MeshAnalysisError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::IndicesNotMultipleOfThree { object_id, count } => write!(
                f,
                "object '{object_id}' index buffer length {count} is not a multiple of 3"
            ),
            Self::InvalidVertexIndex {
                object_id,
                index,
                vertex_count,
            } => write!(
                f,
                "object '{object_id}' triangle references vertex index {index} but only {vertex_count} vertices exist"
            ),
        }
    }
}

impl std::error::Error for MeshAnalysisError {}

/// Execute the built-in `PrePass::MeshAnalysis` stage.
///
/// Iteration order is stable (`mesh.objects` is a `Vec`, triangles are
/// visited in index order) and the classifier is pure, so repeated
/// invocations on the same mesh yield byte-identical output.
pub fn execute_mesh_analysis(mesh: &MeshIR) -> Result<SurfaceClassificationIR, MeshAnalysisError> {
    execute_mesh_analysis_with(mesh, MeshAnalysisConfig::default())
}

/// Same as [`execute_mesh_analysis`] but with a caller-supplied config.
pub fn execute_mesh_analysis_with(
    mesh: &MeshIR,
    config: MeshAnalysisConfig,
) -> Result<SurfaceClassificationIR, MeshAnalysisError> {
    let mut per_object: HashMap<ObjectId, ObjectSurfaceData> =
        HashMap::with_capacity(mesh.objects.len());

    for object in &mesh.objects {
        let data = classify_object(
            &object.id,
            &object.mesh,
            &object.transform,
            config.overhang_threshold_deg,
        )?;
        per_object.insert(object.id.clone(), data);
    }

    Ok(SurfaceClassificationIR {
        schema_version: CURRENT_SURFACE_CLASSIFICATION_SCHEMA_VERSION,
        per_object,
        overhang_quartile_polygons: HashMap::new(),
        overhang_areas: HashMap::new(),
        prev_layer_boundaries: HashMap::new(),
        overhang_band_width_mm: 0.0,
    })
}

fn classify_object(
    object_id: &ObjectId,
    mesh: &IndexedTriangleSet,
    transform: &Transform3d,
    overhang_threshold_deg: f32,
) -> Result<ObjectSurfaceData, MeshAnalysisError> {
    if !mesh.indices.len().is_multiple_of(3) {
        return Err(MeshAnalysisError::IndicesNotMultipleOfThree {
            object_id: object_id.clone(),
            count: mesh.indices.len(),
        });
    }

    let tri_count = mesh.indices.len() / 3;
    let mut facet_classes: Vec<FacetClass> = Vec::with_capacity(tri_count);
    let mut overhang_facets: Vec<u32> = Vec::new();
    let mut overhang_max_angle: f32 = 0.0;

    let mut z_min = f32::INFINITY;
    let mut z_max = f32::NEG_INFINITY;
    let mut total_area: f32 = 0.0;
    let mut all_facet_indices: Vec<u32> = Vec::with_capacity(tri_count);

    for tri_idx in 0..tri_count {
        let i0 = mesh.indices[tri_idx * 3];
        let i1 = mesh.indices[tri_idx * 3 + 1];
        let i2 = mesh.indices[tri_idx * 3 + 2];

        let v0 = get_vertex(mesh, object_id, i0)?;
        let v1 = get_vertex(mesh, object_id, i1)?;
        let v2 = get_vertex(mesh, object_id, i2)?;

        let wv0 = apply_transform(transform, v0);
        let wv1 = apply_transform(transform, v1);
        let wv2 = apply_transform(transform, v2);

        let (normal, area) = triangle_normal_area(wv0, wv1, wv2);
        total_area += area;

        let z0 = wv0.z;
        let z1 = wv1.z;
        let z2 = wv2.z;
        z_min = z_min.min(z0).min(z1).min(z2);
        z_max = z_max.max(z0).max(z1).max(z2);

        all_facet_indices.push(tri_idx as u32);

        let class = classify_facet(normal, overhang_threshold_deg);
        if let FacetClass::Overhang { angle_deg } = class {
            overhang_facets.push(tri_idx as u32);
            if angle_deg > overhang_max_angle {
                overhang_max_angle = angle_deg;
            }
        }
        facet_classes.push(class);
    }

    if tri_count == 0 {
        z_min = 0.0;
        z_max = 0.0;
    }

    let surface_groups = if tri_count == 0 {
        Vec::new()
    } else {
        vec![SurfaceGroup {
            id: 0,
            facet_indices: all_facet_indices,
            z_min,
            z_max,
            area_mm2: total_area,
            printable: true,
            shell_count: 1,
        }]
    };

    let overhang_regions: Vec<OverhangRegion> = if overhang_facets.is_empty() {
        Vec::new()
    } else {
        let xy_footprint = compute_xy_footprint(mesh, transform, &overhang_facets);
        let overhang_set: std::collections::HashSet<u32> =
            overhang_facets.iter().copied().collect();
        let region_facets: Vec<u32> = (0..tri_count as u32)
            .filter(|facet| !overhang_set.contains(facet))
            .collect();
        vec![OverhangRegion {
            id: 0,
            facet_indices: overhang_facets,
            max_angle_deg: overhang_max_angle,
            needs_support: region_needs_support(mesh, transform, &region_facets, &xy_footprint),
            xy_footprint,
        }]
    };

    // `bridge_regions` is kept in the IR (schema unchanged) but is always
    // empty: no production reader consumes it. See perf-vs-orca ticket 150.
    Ok(ObjectSurfaceData {
        facet_classes,
        surface_groups,
        bridge_regions: Vec::new(),
        overhang_regions,
    })
}

fn get_vertex_unchecked<'a>(mesh: &'a IndexedTriangleSet, idx: u32) -> &'a Point3 {
    &mesh.vertices[idx as usize]
}

/// Union of per-facet XY triangle projections.
///
/// Builds every facet's triangle polygon up front and unions them in a
/// single clipper2 call. Clipper2's union is an n-way sweep, not a pairwise
/// primitive — invoking it once per facet (as an incremental `accum = union(accum, [tri])`
/// loop) turns an O(n) sweep into O(n) full sweeps over a growing accumulator,
/// which is what made `MeshAnalysis` take minutes on meshes with tens of
/// thousands of overhang/bridge facets (e.g. a curved hull like 3D Benchy).
///
/// Above [`PARALLEL_UNION_MIN_FACETS`] the sweep is split into a deterministic
/// spatial partition: projected centroids are Morton-ordered, contiguous bands
/// of that order are unioned in parallel, and the partial results are merged
/// with one final union. Set union is associative, so the filled region is the
/// union of the whole input; the partition only changes which worker performs
/// the sweep, not the geometry. Small inputs (3D Benchy: 22,137 overhang
/// facets) stay on the one-shot sweep, which is already cheap.
fn compute_xy_footprint(
    mesh: &IndexedTriangleSet,
    transform: &Transform3d,
    facet_indices: &[u32],
) -> Vec<ExPolygon> {
    let tris: Vec<ExPolygon> = facet_indices
        .iter()
        .map(|&t| {
            let t = t as usize;
            let i0 = mesh.indices[t * 3];
            let i1 = mesh.indices[t * 3 + 1];
            let i2 = mesh.indices[t * 3 + 2];

            let wv0 = apply_transform(transform, get_vertex_unchecked(mesh, i0));
            let wv1 = apply_transform(transform, get_vertex_unchecked(mesh, i1));
            let wv2 = apply_transform(transform, get_vertex_unchecked(mesh, i2));

            ExPolygon {
                contour: Polygon {
                    points: vec![
                        Point2::from_mm(wv0.x, wv0.y),
                        Point2::from_mm(wv1.x, wv1.y),
                        Point2::from_mm(wv2.x, wv2.y),
                    ],
                },
                holes: vec![],
            }
        })
        .collect();

    union_footprint(&tris)
}

/// Facet count above which [`compute_xy_footprint`] partitions the union.
///
/// The one-shot sweep is superlinear in the number of overlapping projected
/// facets: `tmp/base.stl`'s 326,546 overhang facets cost ~15 s in one sweep and
/// ~0.5 s as a partition, while 3D Benchy's 22,137 facets cost ~0.08 s
/// one-shot. The threshold keeps every measured small input on the unchanged
/// path.
const PARALLEL_UNION_MIN_FACETS: usize = 100_000;

/// Partition count for the parallel union. Fixed rather than derived from the
/// thread count so the resulting footprint is machine-independent.
const PARALLEL_UNION_CHUNKS: usize = 48;

/// Exact union of `tris`, partitioned and parallelized above the size
/// threshold. See [`compute_xy_footprint`].
fn union_footprint(tris: &[ExPolygon]) -> Vec<ExPolygon> {
    union_footprint_partitioned(tris, PARALLEL_UNION_MIN_FACETS)
}

/// [`union_footprint`] with an injectable threshold, so the partition path can
/// be exercised by a small deterministic test.
fn union_footprint_partitioned(tris: &[ExPolygon], min_facets: usize) -> Vec<ExPolygon> {
    use crate::polygon_ops::union_ex;

    if tris.len() < min_facets {
        return union_ex(tris);
    }

    // Packet 08 (BUG-17): drop rings with fewer than three points before the
    // Morton centroid step. A ring with fewer than three points encloses no
    // area, so dropping it cannot change the union (D3), and the filter
    // removes both zero-count hazards at once: the centroid divisor
    // (`contour.points.len()`) and the chunk width (`order.len()` becoming
    // zero when `min_facets == 0` disables the early return above).
    let candidates: Vec<usize> = tris
        .iter()
        .enumerate()
        .filter(|(_, tri)| tri.contour.points.len() >= 3)
        .map(|(i, _)| i)
        .collect();
    if candidates.is_empty() {
        // Every ring encloses no area, so the union is empty. This is the
        // one-shot path on an empty input, not a Clipper2 call over empty
        // paths.
        return union_ex(&[]);
    }

    // Morton-order each projected centroid so each contiguous chunk is a
    // compact 2-D neighbourhood, then split into a fixed number of chunks.
    // Key ties are broken by facet index, keeping the partition deterministic
    // and machine-independent.
    let centroids: Vec<(i64, i64)> = candidates
        .iter()
        .map(|&i| {
            let tri = &tris[i];
            let n = tri.contour.points.len() as i128;
            let sx: i128 = tri.contour.points.iter().map(|p| i128::from(p.x)).sum();
            let sy: i128 = tri.contour.points.iter().map(|p| i128::from(p.y)).sum();
            ((sx / n) as i64, (sy / n) as i64)
        })
        .collect();
    let min_x = centroids.iter().map(|c| c.0).min().unwrap_or(0);
    let min_y = centroids.iter().map(|c| c.1).min().unwrap_or(0);
    let span = centroids
        .iter()
        .map(|&(cx, cy)| (cx - min_x).max(cy - min_y) as u64)
        .max()
        .unwrap_or(0);
    // 24 Morton bits cover 16.7 M units (1677 mm); larger inputs shift down.
    let shift = if span >= (1u64 << 24) {
        (64 - span.leading_zeros()) - 24
    } else {
        0
    };

    let morton2 = |x: u64, y: u64| -> u64 {
        fn spread(mut v: u64) -> u64 {
            v &= 0x00ff_ffff;
            v = (v | (v << 16)) & 0x0000_ffff_0000_ffff;
            v = (v | (v << 8)) & 0x00ff_00ff_00ff_00ff;
            v = (v | (v << 4)) & 0x0f0f_0f0f_0f0f_0f0f;
            v = (v | (v << 2)) & 0x3333_3333_3333_3333;
            v = (v | (v << 1)) & 0x5555_5555_5555_5555;
            v
        }
        spread(x) | (spread(y) << 1)
    };

    let mut order: Vec<(u64, u32)> = centroids
        .iter()
        .enumerate()
        .map(|(i, &(cx, cy))| {
            (
                morton2(
                    ((cx - min_x) as u64) >> shift,
                    ((cy - min_y) as u64) >> shift,
                ),
                // Original index into `tris`, so the chunk inputs below still
                // read the caller's slice after the degenerate-ring filter.
                candidates[i] as u32,
            )
        })
        .collect();
    order.sort_unstable();

    let chunk_len = order.len().div_ceil(PARALLEL_UNION_CHUNKS);
    let partials: Vec<Vec<ExPolygon>> = order
        .chunks(chunk_len)
        .collect::<Vec<_>>()
        .into_par_iter()
        .map(|chunk| {
            let input: Vec<ExPolygon> = chunk
                .iter()
                .map(|&(_, i)| tris[i as usize].clone())
                .collect();
            union_ex(&input)
        })
        .collect();

    let merged: Vec<ExPolygon> = partials.into_iter().flatten().collect();
    union_ex(&merged)
}

/// Axis-aligned bounds of an `ExPolygon`, in workspace units.
fn expolygon_bbox(poly: &ExPolygon) -> (i64, i64, i64, i64) {
    poly.contour
        .points
        .iter()
        .chain(poly.holes.iter().flat_map(|hole| hole.points.iter()))
        .fold(
            (i64::MAX, i64::MIN, i64::MAX, i64::MIN),
            |(min_x, max_x, min_y, max_y), point| {
                (
                    min_x.min(point.x),
                    max_x.max(point.x),
                    min_y.min(point.y),
                    max_y.max(point.y),
                )
            },
        )
}

/// Whether two axis-aligned boxes touch or overlap.
fn bboxes_overlap(a: (i64, i64, i64, i64), b: (i64, i64, i64, i64)) -> bool {
    let (a_min_x, a_max_x, a_min_y, a_max_y) = a;
    let (b_min_x, b_max_x, b_min_y, b_max_y) = b;
    a_min_x <= b_max_x && b_min_x <= a_max_x && a_min_y <= b_max_y && b_min_y <= a_max_y
}

/// XY bounds of one facet's projection, in workspace units.
fn facet_xy_bbox(
    mesh: &IndexedTriangleSet,
    transform: &Transform3d,
    facet: u32,
) -> Option<(i64, i64, i64, i64)> {
    let t = facet as usize;
    let idx = [
        *mesh.indices.get(t * 3)?,
        *mesh.indices.get(t * 3 + 1)?,
        *mesh.indices.get(t * 3 + 2)?,
    ];
    let mut bounds = (i64::MAX, i64::MIN, i64::MAX, i64::MIN);
    for i in idx {
        let v = mesh.vertices.get(i as usize)?;
        let wv = apply_transform(transform, v);
        let p = Point2::from_mm(wv.x, wv.y);
        bounds = (
            bounds.0.min(p.x),
            bounds.1.max(p.x),
            bounds.2.min(p.y),
            bounds.3.max(p.y),
        );
    }
    Some(bounds)
}

/// Decide `OverhangRegion::needs_support` without unioning every non-overhang
/// facet in the mesh.
///
/// [`footprints_overlap`] reduces to a single predicate: *does some region
/// footprint bbox meet some overhang footprint bbox?* Its polygon
/// intersection cannot change the answer, because the `||` arm that follows
/// it re-tests the very bbox predicate the early return already established
/// as true.
///
/// A union component's bbox always contains the bbox of every facet merged
/// into it, so a single overlapping *facet* bbox proves the union-level
/// predicate without ever building the union. Only when no facet bbox
/// overlaps does the exact union remain necessary, and that case is rare —
/// it means the whole non-overhang body misses the overhang in XY.
///
/// Before this split, `classify_object` unioned every non-overhang facet on
/// every slice purely to read bounding boxes off the result: 203,649 facets
/// and 22.0 s on a 3DBenchy, measured.
fn region_needs_support(
    mesh: &IndexedTriangleSet,
    transform: &Transform3d,
    region_facets: &[u32],
    overhang_footprint: &[ExPolygon],
) -> bool {
    // With no overhang footprint both original branches yield false: the
    // empty-union arm fails `!xy_footprint.is_empty()`, and the overlap arm
    // finds nothing to overlap.
    if region_facets.is_empty() || overhang_footprint.is_empty() {
        return false;
    }

    let overhang_boxes: Vec<(i64, i64, i64, i64)> =
        overhang_footprint.iter().map(expolygon_bbox).collect();

    // Fast path: one overlapping facet bbox is proof of the union-level
    // predicate. Also correct when the union would be degenerate-empty — the
    // original returns true there too, since both facet lists are non-empty.
    for &facet in region_facets {
        if let Some(facet_box) = facet_xy_bbox(mesh, transform, facet) {
            if overhang_boxes
                .iter()
                .any(|&overhang_box| bboxes_overlap(facet_box, overhang_box))
            {
                return true;
            }
        }
    }

    // Slow path: no facet bbox overlapped, so fall back to the exact original
    // computation rather than guess.
    let region_polygons = compute_xy_footprint(mesh, transform, region_facets);
    if region_polygons.is_empty() {
        !region_facets.is_empty() && !overhang_footprint.is_empty()
    } else {
        footprints_overlap(&region_polygons, overhang_footprint)
    }
}

/// Return whether two polygon sets overlap, rejecting disjoint bounding boxes
/// before invoking the allocating polygon intersection operation.
fn footprints_overlap(region_polygons: &[ExPolygon], overhang_footprint: &[ExPolygon]) -> bool {
    let overlaps_bbox =
        |a: &ExPolygon, b: &ExPolygon| bboxes_overlap(expolygon_bbox(a), expolygon_bbox(b));

    // NOTE: this is exactly the predicate the function returns. The polygon
    // intersection that used to follow was dead — the `||` arm beneath it
    // re-tested this same predicate, which is necessarily true past the guard.
    region_polygons.iter().any(|region| {
        overhang_footprint
            .iter()
            .any(|overhang| overlaps_bbox(region, overhang))
    })
}

fn get_vertex<'a>(
    mesh: &'a IndexedTriangleSet,
    object_id: &ObjectId,
    idx: u32,
) -> Result<&'a Point3, MeshAnalysisError> {
    mesh.vertices
        .get(idx as usize)
        .ok_or_else(|| MeshAnalysisError::InvalidVertexIndex {
            object_id: object_id.clone(),
            index: idx,
            vertex_count: mesh.vertices.len(),
        })
}

/// Apply a 4x4 column-major transform to a point. A zero matrix would
/// collapse the mesh; we treat it as identity for robustness against
/// fixtures that leave `Transform3d::matrix` unset.
fn apply_transform(t: &Transform3d, p: &Point3) -> Point3 {
    crate::transform_point3(&t.matrix, *p)
}

fn triangle_normal_area(a: Point3, b: Point3, c: Point3) -> ([f32; 3], f32) {
    let ux = b.x - a.x;
    let uy = b.y - a.y;
    let uz = b.z - a.z;
    let vx = c.x - a.x;
    let vy = c.y - a.y;
    let vz = c.z - a.z;
    let nx = uy * vz - uz * vy;
    let ny = uz * vx - ux * vz;
    let nz = ux * vy - uy * vx;
    let mag = (nx * nx + ny * ny + nz * nz).sqrt();
    if mag == 0.0 {
        ([0.0, 0.0, 0.0], 0.0)
    } else {
        ([nx / mag, ny / mag, nz / mag], 0.5 * mag)
    }
}

fn classify_facet(normal: [f32; 3], overhang_threshold_deg: f32) -> FacetClass {
    let nz = normal[2];

    if !nz.is_finite() || (normal[0] == 0.0 && normal[1] == 0.0 && normal[2] == 0.0) {
        return FacetClass::Normal;
    }

    if nz >= 1.0 - TOP_BOTTOM_COSINE_EPSILON {
        return FacetClass::TopSurface;
    }
    if nz <= -(1.0 - TOP_BOTTOM_COSINE_EPSILON) {
        return FacetClass::BottomSurface;
    }

    if nz < 0.0 {
        let angle_from_down_deg = (-nz).clamp(0.0, 1.0).acos().to_degrees();
        if angle_from_down_deg <= overhang_threshold_deg {
            return FacetClass::Overhang {
                angle_deg: angle_from_down_deg,
            };
        }
    }

    FacetClass::Normal
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_straight_down_normal_as_bottom() {
        assert!(matches!(
            classify_facet([0.0, 0.0, -1.0], DEFAULT_OVERHANG_THRESHOLD_DEG),
            FacetClass::BottomSurface
        ));
    }

    #[test]
    fn classifies_straight_up_normal_as_top() {
        assert!(matches!(
            classify_facet([0.0, 0.0, 1.0], DEFAULT_OVERHANG_THRESHOLD_DEG),
            FacetClass::TopSurface
        ));
    }

    fn identity_transform() -> Transform3d {
        Transform3d {
            matrix: [
                1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
            ],
        }
    }

    /// `facet_count` mutually non-overlapping unit triangles, spaced 10mm apart
    /// on the X axis so their XY projections never touch and union can never
    /// merge them into fewer output polygons.
    fn disjoint_triangle_mesh(facet_count: usize) -> IndexedTriangleSet {
        let mut vertices = Vec::with_capacity(facet_count * 3);
        let mut indices = Vec::with_capacity(facet_count * 3);
        for i in 0..facet_count {
            let ox = i as f32 * 10.0;
            let base = vertices.len() as u32;
            vertices.push(Point3 {
                x: ox,
                y: 0.0,
                z: 0.0,
            });
            vertices.push(Point3 {
                x: ox + 1.0,
                y: 0.0,
                z: 0.0,
            });
            vertices.push(Point3 {
                x: ox,
                y: 1.0,
                z: 0.0,
            });
            indices.push(base);
            indices.push(base + 1);
            indices.push(base + 2);
        }
        IndexedTriangleSet { vertices, indices }
    }

    /// Regression test for the `PrePass::MeshAnalysis` stage taking 118s+ on
    /// 3D Benchy: `compute_xy_footprint` used to call `union(&accum, &[tri])`
    /// once per facet, growing `accum` every iteration and re-running a full
    /// clipper2 boolean-op on the whole accumulated set each time — O(n)
    /// full clipper2 invocations instead of one batched union. Measured
    /// directly against the old per-facet-union implementation: 1200
    /// disjoint facets took 61ms batched vs. 20.6s incremental (338x). The
    /// threshold below leaves ~50x headroom above the batched runtime while
    /// sitting ~7x under the incremental runtime, so it fails fast and
    /// reliably if this ever regresses back to the incremental pattern.
    // KEEP-review (core-brittle): 118s Benchy regression guard; batched union measured 61ms vs 20.6s incremental (338x); 3s threshold keeps ~50x headroom.
    #[test]
    fn compute_xy_footprint_is_fast_for_thousands_of_disjoint_facets() {
        const FACET_COUNT: usize = 1200;
        let mesh = disjoint_triangle_mesh(FACET_COUNT);
        let transform = identity_transform();
        let facet_indices: Vec<u32> = (0..FACET_COUNT as u32).collect();

        let start = std::time::Instant::now();
        let footprint = compute_xy_footprint(&mesh, &transform, &facet_indices);
        let elapsed = start.elapsed();

        assert_eq!(
            footprint.len(),
            FACET_COUNT,
            "disjoint triangles must not merge into fewer polygons"
        );
        assert!(
            elapsed < std::time::Duration::from_secs(3),
            "compute_xy_footprint took {elapsed:?} for {FACET_COUNT} disjoint \
             facets (expected well under 3s; batched call measures ~61ms) — \
             this smells like a regression to per-facet incremental union \
             calls (O(n) separate clipper2 invocations instead of one \
             batched union), which is what made PrePass::MeshAnalysis take \
             118s+ on 3D Benchy"
        );
    }

    /// A rectangle covered by a lattice of unit-square triangle pairs, with an
    /// optional hole made by skipping the centre cells. Every triangle is a
    /// quarter of a cell, so adjacent pieces share exact integer edges and the
    /// union has a known shape.
    fn lattice_triangle_set(cells_x: usize, cells_y: usize, hole: bool) -> Vec<ExPolygon> {
        const STEP: i64 = 1_000;
        let mut tris = Vec::with_capacity(cells_x * cells_y * 2);
        for gy in 0..cells_y {
            for gx in 0..cells_x {
                let hole_band_x = gx >= cells_x / 4 && gx < cells_x / 2;
                let hole_band_y = gy >= cells_y / 4 && gy < cells_y / 2;
                if hole && hole_band_x && hole_band_y {
                    continue;
                }
                let x0 = gx as i64 * STEP;
                let y0 = gy as i64 * STEP;
                let x1 = x0 + STEP;
                let y1 = y0 + STEP;
                let p = |x, y| Point2 { x, y };
                tris.push(ExPolygon {
                    contour: Polygon {
                        points: vec![p(x0, y0), p(x1, y0), p(x1, y1)],
                    },
                    holes: vec![],
                });
                tris.push(ExPolygon {
                    contour: Polygon {
                        points: vec![p(x0, y0), p(x1, y1), p(x0, y1)],
                    },
                    holes: vec![],
                });
            }
        }
        tris
    }

    /// The partition+merge path must cover exactly the same region as the
    /// one-shot sweep, and must be deterministic. A low injected threshold
    /// exercises the 48-chunk path with a small lattice instead of needing a
    /// 100,000-facet fixture.
    #[test]
    fn partitioned_union_matches_one_shot_union_geometrically() {
        use crate::polygon_ops::xor;

        for hole in [false, true] {
            let tris = lattice_triangle_set(20, 10, hole);
            let one_shot = crate::polygon_ops::union_ex(&tris);
            let partitioned = union_footprint_partitioned(&tris, 1);
            assert!(
                xor(&one_shot, &partitioned).is_empty(),
                "partitioned union (hole={hole}) must cover the same region as the one-shot union"
            );
            assert_eq!(
                serde_json::to_string(&partitioned).unwrap(),
                serde_json::to_string(&union_footprint_partitioned(&tris, 1)).unwrap(),
                "the spatial partition must be deterministic"
            );

            // Packet 08 (BUG-17): a degenerate ring mixed with real ones is
            // dropped before the centroid step. It encloses no area, so the
            // partitioned result must still equal the one-shot union of the
            // real rings.
            let mut with_degenerate = tris.clone();
            with_degenerate.push(ExPolygon {
                contour: Polygon { points: Vec::new() },
                holes: Vec::new(),
            });
            let partitioned_with_degenerate = union_footprint_partitioned(&with_degenerate, 1);
            assert!(
                xor(&one_shot, &partitioned_with_degenerate).is_empty(),
                "a degenerate ring mixed into the partition must not change the union (hole={hole})"
            );
        }
    }

    /// AC-3 (packet 08, BUG-17): the partition path is total on the inputs
    /// that used to divide by zero or ask `slice::chunks` for a zero width.
    /// With `min_facets == 0` the early return is disabled, so an empty slice
    /// and slices of only degenerate rings reach the filter; each must return
    /// exactly the result of the same slice with the degenerate polygons
    /// removed (they enclose no area, so dropping them cannot change a union).
    #[test]
    fn union_footprint_partitioned_is_total_on_empty_and_degenerate_inputs() {
        let zero_point = ExPolygon {
            contour: Polygon { points: Vec::new() },
            holes: Vec::new(),
        };
        let two_point = ExPolygon {
            contour: Polygon {
                points: vec![Point2 { x: 0, y: 0 }, Point2 { x: 100, y: 0 }],
            },
            holes: Vec::new(),
        };

        // Empty slice with the early return disabled: no zero-width chunks.
        let empty = union_footprint_partitioned(&[], 0);
        assert!(empty.is_empty(), "an empty slice must union to empty");

        // A zero-point contour used to divide by zero in the centroid step.
        let one_degenerate = union_footprint_partitioned(&[zero_point.clone()], 0);
        assert_eq!(
            serde_json::to_string(&one_degenerate).unwrap(),
            serde_json::to_string(&empty).unwrap(),
            "a zero-point-contour polygon must return the same result as the slice with it removed"
        );

        // A two-point ring encloses no area either; a slice of only
        // degenerate rings must equal the empty slice.
        let only_degenerate = union_footprint_partitioned(&[zero_point, two_point], 0);
        assert_eq!(
            serde_json::to_string(&only_degenerate).unwrap(),
            serde_json::to_string(&empty).unwrap(),
            "rings with fewer than three points enclose no area and must not change the union"
        );
    }
}
