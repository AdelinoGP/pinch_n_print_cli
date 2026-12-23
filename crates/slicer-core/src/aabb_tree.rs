// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/AABBTreeIndirect.hpp
// Original code owner: Alec Jacobson (libigl) — Copyright (C) 2015 Alec Jacobson <alecjacobson@gmail.com>
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Mesh-query acceleration structure: a bounding-volume hierarchy (BVH) over a
//! triangle mesh.
//!
//! [`AabbTree::new`] builds a deterministic median-split BVH once over the
//! mesh's surviving triangles; raycasts and closest-point queries then
//! traverse it, pruning whole subtrees whose bounds the query cannot reach,
//! for average-case logarithmic query cost instead of a linear scan. Results
//! are exactly equal to the retained linear reference
//! ([`AabbTree::raycast_all_hits_reference`],
//! [`AabbTree::closest_point_reference`]) because both paths evaluate the same
//! per-triangle predicates over the same triangle values and order their
//! output with total comparators.

use slicer_ir::{BoundingBox3, IndexedTriangleSet, Point3};

const RAY_EPSILON: f32 = 1.0e-6;
const HIT_DEDUP_EPSILON: f32 = 1.0e-5;

#[cfg(test)]
thread_local! {
    /// Test-only visit counter: triangles examined by the current query path.
    ///
    /// Thread-local rather than a plain static so parallel libtest threads
    /// cannot interfere (packet 13, D8).
    static TRIANGLES_EXAMINED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Records one triangle examination for the test-only visit counter.
///
/// The body is compiled out outside `cfg(test)`, so production and guest
/// builds carry no query instrumentation.
#[inline(always)]
fn record_triangle_examined() {
    #[cfg(test)]
    TRIANGLES_EXAMINED.with(|cell| cell.set(cell.get() + 1));
}

/// Zeroes the test-only visit counter before a measured query.
#[cfg(test)]
fn reset_triangles_examined() {
    TRIANGLES_EXAMINED.with(|cell| cell.set(0));
}

/// Reads the test-only visit counter after a measured query.
#[cfg(test)]
fn triangles_examined() -> usize {
    TRIANGLES_EXAMINED.with(|cell| cell.get())
}

/// Acceleration structure for mesh raycasts, bounds queries, and closest-point lookups.
///
/// The hierarchy is built once at construction and never mutated afterwards;
/// queries only read it.
#[derive(Debug, Clone)]
pub struct AabbTree {
    triangles: Vec<Triangle>,
    bounds: Option<BoundingBox3>,
    nodes: Vec<BvhNode>,
    root: Option<u32>,
}

impl AabbTree {
    /// Creates a query tree over the provided indexed triangle mesh, building
    /// the bounding-volume hierarchy over the surviving triangles.
    pub fn new(mesh: IndexedTriangleSet) -> Self {
        let mut triangles = build_triangles(&mesh);
        let bounds = mesh_bounds(&triangles);
        let mut nodes = Vec::new();
        let root = build_bvh(&mut triangles, &mut nodes);

        Self {
            triangles,
            bounds,
            nodes,
            root,
        }
    }

    /// Returns whether the tree contains no queryable triangles.
    pub fn is_empty(&self) -> bool {
        self.triangles.is_empty()
    }

    /// Returns the mesh-space axis-aligned bounding box, if any triangles exist.
    pub fn bounds(&self) -> Option<BoundingBox3> {
        self.bounds
    }

    /// Returns the nearest hit along a ray, if the mesh is intersected.
    pub fn raycast_first_hit(&self, origin: Point3, dir: Point3) -> Option<RayHit> {
        self.raycast_all_hits(origin, dir).into_iter().next()
    }

    /// Returns every hit along a ray, sorted by increasing distance.
    pub fn raycast_all_hits(&self, origin: Point3, dir: Point3) -> Vec<RayHit> {
        if !ray_query_is_finite(origin, dir) {
            return Vec::new();
        }
        let mut hits = Vec::new();
        let Some(root) = self.root else {
            return hits;
        };
        let mut stack = vec![root];
        while let Some(index) = stack.pop() {
            let node = &self.nodes[index as usize];
            if !ray_intersects_bounds(origin, dir, &node.bounds) {
                continue;
            }
            match node.kind {
                BvhNodeKind::Branch { left, right } => {
                    stack.push(left);
                    stack.push(right);
                }
                BvhNodeKind::Leaf { start, len } => {
                    let end = start as usize + len as usize;
                    for triangle in &self.triangles[start as usize..end] {
                        record_triangle_examined();
                        if let Some(hit) = ray_triangle_intersection(origin, dir, triangle) {
                            hits.push(hit);
                        }
                    }
                }
            }
        }
        hits.sort_by(ray_hit_cmp);
        hits.dedup_by(|left, right| same_hit(*left, *right));
        hits
    }

    /// Linear-scan reference for [`AabbTree::raycast_all_hits`], retained as
    /// the differential oracle the accelerated traversal is tested against.
    ///
    /// Examines every stored triangle, then applies the same sort and dedup
    /// tail as the accelerated path. Not re-exported from the crate root.
    #[doc(hidden)]
    pub fn raycast_all_hits_reference(&self, origin: Point3, dir: Point3) -> Vec<RayHit> {
        if !ray_query_is_finite(origin, dir) {
            return Vec::new();
        }

        let mut hits: Vec<RayHit> = self
            .triangles
            .iter()
            .filter_map(|triangle| {
                record_triangle_examined();
                ray_triangle_intersection(origin, dir, triangle)
            })
            .collect();

        hits.sort_by(ray_hit_cmp);
        hits.dedup_by(|left, right| same_hit(*left, *right));
        hits
    }

    /// Returns the closest point on the mesh to the query point, if any triangles exist.
    pub fn closest_point(&self, point: Point3) -> Option<ClosestPointHit> {
        if !query_is_finite(point) {
            return None;
        }
        let root = self.root?;
        let mut best_hit: Option<ClosestPointHit> = None;
        let mut stack = vec![root];
        while let Some(index) = stack.pop() {
            let node = &self.nodes[index as usize];
            let lower_bound = squared_distance_to_bounds(point, &node.bounds);
            // Prune only when the lower bound exceeds the best distance so far
            // plus the conservative rounding margin: closest_hit_cmp breaks
            // distance ties on point_cmp, and the f32 closest-point arithmetic
            // can round a candidate or its squared distance by a few ULPs, so
            // an equally-distant (or marginally better) candidate in a pruned
            // subtree could still be the winner.
            if let Some(current) = best_hit {
                let best = f64::from(current.squared_distance);
                if lower_bound > best + closest_point_prune_margin(point, &node.bounds, best) {
                    continue;
                }
            }
            match node.kind {
                BvhNodeKind::Branch { left, right } => {
                    // Nearest-first descent: push the farther child first so
                    // the nearer child is popped first (ties visit left).
                    let left_bound =
                        squared_distance_to_bounds(point, &self.nodes[left as usize].bounds);
                    let right_bound =
                        squared_distance_to_bounds(point, &self.nodes[right as usize].bounds);
                    if left_bound <= right_bound {
                        stack.push(right);
                        stack.push(left);
                    } else {
                        stack.push(left);
                        stack.push(right);
                    }
                }
                BvhNodeKind::Leaf { start, len } => {
                    let end = start as usize + len as usize;
                    for triangle in &self.triangles[start as usize..end] {
                        record_triangle_examined();
                        let closest = closest_point_on_triangle(point, triangle);
                        let hit = ClosestPointHit {
                            point: closest,
                            squared_distance: squared_distance(point, closest),
                        };
                        if best_hit.is_none_or(|current| {
                            closest_hit_cmp(&hit, &current) == std::cmp::Ordering::Less
                        }) {
                            best_hit = Some(hit);
                        }
                    }
                }
            }
        }
        best_hit
    }

    /// Linear-scan reference for [`AabbTree::closest_point`], retained as the
    /// differential oracle the accelerated traversal is tested against.
    ///
    /// Examines every stored triangle and keeps the same `min_by` tail as the
    /// accelerated path. Not re-exported from the crate root.
    #[doc(hidden)]
    pub fn closest_point_reference(&self, point: Point3) -> Option<ClosestPointHit> {
        if !query_is_finite(point) {
            return None;
        }

        self.triangles
            .iter()
            .map(|triangle| {
                record_triangle_examined();
                let closest = closest_point_on_triangle(point, triangle);
                ClosestPointHit {
                    point: closest,
                    squared_distance: squared_distance(point, closest),
                }
            })
            .min_by(closest_hit_cmp)
    }
}

/// A ray intersection result in mesh space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RayHit {
    /// Distance from the ray origin in millimeters along the supplied direction.
    pub distance: f32,
    /// Intersection point in mesh coordinates.
    pub point: Point3,
}

/// The nearest point on the mesh to a query point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClosestPointHit {
    /// Closest point in mesh coordinates.
    pub point: Point3,
    /// Squared distance from the query point in square millimeters.
    pub squared_distance: f32,
}

#[derive(Debug, Clone, Copy)]
struct Triangle {
    a: Point3,
    b: Point3,
    c: Point3,
}

/// Maximum triangles in one BVH leaf. A Pinch 'n Print constant, not a
/// canonical one: the port's own contract, not the C++ file, is what the
/// packet's criteria pin.
const LEAF_MAX: usize = 8;

/// One node of the flat bounding-volume hierarchy.
#[derive(Debug, Clone, Copy)]
struct BvhNode {
    /// Component-wise bounds over every triangle beneath this node.
    bounds: BoundingBox3,
    /// Internal branch or leaf discriminant.
    kind: BvhNodeKind,
}

#[derive(Debug, Clone, Copy)]
enum BvhNodeKind {
    /// An internal node with two child indices into the node array.
    Branch { left: u32, right: u32 },
    /// A leaf holding `len` triangles at `start` in the permuted triangle array.
    Leaf { start: u32, len: u32 },
}

/// Builds the hierarchy over `triangles`, permuting them into leaf order, and
/// returns the root node index (`None` for an empty mesh).
fn build_bvh(triangles: &mut Vec<Triangle>, nodes: &mut Vec<BvhNode>) -> Option<u32> {
    if triangles.is_empty() {
        return None;
    }
    let mut indexed: Vec<(Triangle, u32)> = std::mem::take(triangles)
        .into_iter()
        .enumerate()
        .map(|(index, triangle)| (triangle, index as u32))
        .collect();
    let len = indexed.len();
    let root = build_node(&mut indexed, nodes, 0, len);
    *triangles = indexed.into_iter().map(|(triangle, _)| triangle).collect();
    Some(root)
}

/// Recursively median-splits the range `start..start + len` of `indexed` on the
/// widest centroid axis and appends the subtree's nodes to `nodes`, returning
/// the subtree root's index. Deterministic by construction: the sort key is
/// `total_cmp` on the `f64`-accumulated, `f32`-narrowed centroid coordinate,
/// then `point_cmp` on the centroid, then the original triangle index, so the
/// same mesh always produces identical node and triangle orders.
fn build_node(
    indexed: &mut [(Triangle, u32)],
    nodes: &mut Vec<BvhNode>,
    start: usize,
    len: usize,
) -> u32 {
    let bounds = range_bounds(&indexed[start..start + len]);
    if len <= LEAF_MAX {
        let index = nodes.len() as u32;
        nodes.push(BvhNode {
            bounds,
            kind: BvhNodeKind::Leaf {
                start: start as u32,
                len: len as u32,
            },
        });
        return index;
    }
    let axis = widest_centroid_axis(&indexed[start..start + len]);
    indexed[start..start + len].sort_by(|left, right| centroid_cmp(left, right, axis));
    let mid = len / 2;
    let left = build_node(indexed, nodes, start, mid);
    let right = build_node(indexed, nodes, start + mid, len - mid);
    let index = nodes.len() as u32;
    nodes.push(BvhNode {
        bounds,
        kind: BvhNodeKind::Branch { left, right },
    });
    index
}

/// Component-wise bounds over a non-empty triangle range, folded in range
/// order exactly like `mesh_bounds`, so the root bound is bit-identical to
/// `mesh_bounds` over the permuted triangle array.
fn range_bounds(range: &[(Triangle, u32)]) -> BoundingBox3 {
    let mut points = range
        .iter()
        .flat_map(|(triangle, _)| [triangle.a, triangle.b, triangle.c]);
    let first = points.next().expect("non-empty range");
    let mut min = first;
    let mut max = first;
    for point in points {
        min.x = min.x.min(point.x);
        min.y = min.y.min(point.y);
        min.z = min.z.min(point.z);
        max.x = max.x.max(point.x);
        max.y = max.y.max(point.y);
        max.z = max.z.max(point.z);
    }
    BoundingBox3 { min, max }
}

/// The triangle centroid: the vertex sum accumulated in `f64` and narrowed to
/// `f32`, so equal keys are exact-value ties resolved by the later tie-breaks.
fn centroid(triangle: &Triangle) -> Point3 {
    let narrow =
        |a: f32, b: f32, c: f32| ((f64::from(a) + f64::from(b) + f64::from(c)) / 3.0) as f32;
    Point3 {
        x: narrow(triangle.a.x, triangle.b.x, triangle.c.x),
        y: narrow(triangle.a.y, triangle.b.y, triangle.c.y),
        z: narrow(triangle.a.z, triangle.b.z, triangle.c.z),
    }
}

/// The widest axis of the centroid bounds, preferring `x`, then `y`, then `z`
/// on ties so the choice is deterministic.
fn widest_centroid_axis(range: &[(Triangle, u32)]) -> usize {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for (triangle, _) in range {
        let centroid = centroid(triangle);
        for (axis, value) in [centroid.x, centroid.y, centroid.z].into_iter().enumerate() {
            min[axis] = min[axis].min(value);
            max[axis] = max[axis].max(value);
        }
    }
    let mut widest = 0;
    for axis in 1..3 {
        if max[axis] - min[axis] > max[widest] - min[widest] {
            widest = axis;
        }
    }
    widest
}

/// The deterministic median-split sort key: the centroid coordinate on `axis`
/// under `total_cmp`, then the full centroid under `point_cmp`, then the
/// original triangle index.
fn centroid_cmp(
    left: &(Triangle, u32),
    right: &(Triangle, u32),
    axis: usize,
) -> std::cmp::Ordering {
    let left_centroid = centroid(&left.0);
    let right_centroid = centroid(&right.0);
    let axis_value = |centroid: Point3| match axis {
        0 => centroid.x,
        1 => centroid.y,
        _ => centroid.z,
    };
    axis_value(left_centroid)
        .total_cmp(&axis_value(right_centroid))
        .then_with(|| point_cmp(left_centroid, right_centroid))
        .then_with(|| left.1.cmp(&right.1))
}

/// Conservative spatial padding for one slab axis.
///
/// The per-triangle predicate accepts barycentric slack of `RAY_EPSILON`,
/// whose world-space reach scales with the triangle extent (`extent *
/// RAY_EPSILON`), so a fixed `±RAY_EPSILON` pad falsely prunes large
/// triangles. The pad therefore combines the fixed tolerance, twice the
/// extent-scaled barycentric slack, and an `f32` rounding allowance for the
/// predicate's coordinate arithmetic. Computed in `f64` so `|coord| >= 32.0`
/// mm (where `32.0_f32 ± 1e-6_f32 == 32.0_f32`) still receives a real pad.
fn ray_slab_padding(origin: f64, min: f64, max: f64, extent: f64) -> f64 {
    let scale = origin
        .abs()
        .max(min.abs())
        .max(max.abs())
        .max(extent)
        .max(1.0);
    2.0 * f64::from(RAY_EPSILON) * (1.0 + extent) + 8.0 * f64::from(f32::EPSILON) * scale
}

/// Conservative ray-versus-AABB slab test performed in `f64`: each bound is
/// expanded by [`ray_slab_padding`] and the comparisons are inclusive, so a
/// ray grazing a node boundary still reaches the triangles inside that report
/// a hit under `RAY_EPSILON`. A zero direction component is never divided out
/// — it compares the origin against the expanded slab directly. Any
/// non-finite reciprocal or NaN slab parameter leaves that axis unconstrained
/// instead of letting a NaN comparison invert the interval and prune a node
/// the reference could still hit. The ray is treated as the half-line
/// `t >= -RAY_EPSILON` (with a small conservative factor) because the
/// per-triangle predicate accepts distances down to `-RAY_EPSILON` (clamped
/// to `0.0`).
fn ray_intersects_bounds(origin: Point3, dir: Point3, bounds: &BoundingBox3) -> bool {
    let mut t_min = f64::NEG_INFINITY;
    let mut t_max = f64::INFINITY;
    for (o, d, min, max) in [
        (origin.x, dir.x, bounds.min.x, bounds.max.x),
        (origin.y, dir.y, bounds.min.y, bounds.max.y),
        (origin.z, dir.z, bounds.min.z, bounds.max.z),
    ] {
        let o = f64::from(o);
        let d = f64::from(d);
        let min = f64::from(min);
        let max = f64::from(max);
        let extent = (max - min).max(0.0);
        let padding = ray_slab_padding(o, min, max, extent);
        let slab_min = min - padding;
        let slab_max = max + padding;
        if d == 0.0 {
            if o < slab_min || o > slab_max {
                return false;
            }
            continue;
        }
        let inv = 1.0 / d;
        if !inv.is_finite() {
            continue;
        }
        let t1 = (slab_min - o) * inv;
        let t2 = (slab_max - o) * inv;
        if t1.is_nan() || t2.is_nan() {
            continue;
        }
        let (lo, hi) = if t1 <= t2 { (t1, t2) } else { (t2, t1) };
        if lo > t_min {
            t_min = lo;
        }
        if hi < t_max {
            t_max = hi;
        }
        if t_min > t_max {
            return false;
        }
    }
    t_max >= -2.0 * f64::from(RAY_EPSILON)
}

fn build_triangles(mesh: &IndexedTriangleSet) -> Vec<Triangle> {
    mesh.indices
        .as_chunks::<3>()
        .0
        .iter()
        .filter_map(|indices| {
            let a = mesh.vertices.get(indices[0] as usize).copied()?;
            let b = mesh.vertices.get(indices[1] as usize).copied()?;
            let c = mesh.vertices.get(indices[2] as usize).copied()?;

            if point_is_finite(a) && point_is_finite(b) && point_is_finite(c) {
                Some(Triangle { a, b, c })
            } else {
                None
            }
        })
        .collect()
}

fn mesh_bounds(triangles: &[Triangle]) -> Option<BoundingBox3> {
    let mut points = triangles
        .iter()
        .flat_map(|triangle| [triangle.a, triangle.b, triangle.c]);
    let first = points.next()?;
    let mut min = first;
    let mut max = first;

    for point in points {
        min.x = min.x.min(point.x);
        min.y = min.y.min(point.y);
        min.z = min.z.min(point.z);
        max.x = max.x.max(point.x);
        max.y = max.y.max(point.y);
        max.z = max.z.max(point.z);
    }

    Some(BoundingBox3 { min, max })
}

fn ray_triangle_intersection(origin: Point3, dir: Point3, triangle: &Triangle) -> Option<RayHit> {
    let edge1 = sub(triangle.b, triangle.a);
    let edge2 = sub(triangle.c, triangle.a);
    let pvec = cross(dir, edge2);
    let det = dot(edge1, pvec);

    if det.abs() <= RAY_EPSILON {
        return None;
    }

    let inv_det = 1.0 / det;
    let tvec = sub(origin, triangle.a);
    let u = dot(tvec, pvec) * inv_det;
    if !(0.0 - RAY_EPSILON..=1.0 + RAY_EPSILON).contains(&u) {
        return None;
    }

    let qvec = cross(tvec, edge1);
    let v = dot(dir, qvec) * inv_det;
    if v < -RAY_EPSILON || u + v > 1.0 + RAY_EPSILON {
        return None;
    }

    let distance = dot(edge2, qvec) * inv_det;
    if !distance.is_finite() || distance < -RAY_EPSILON {
        return None;
    }

    Some(RayHit {
        distance: distance.max(0.0),
        point: add_scaled(origin, dir, distance.max(0.0)),
    })
}

fn closest_point_on_triangle(point: Point3, triangle: &Triangle) -> Point3 {
    let ab = sub(triangle.b, triangle.a);
    let ac = sub(triangle.c, triangle.a);
    let normal = cross(ab, ac);

    if squared_norm(normal) <= RAY_EPSILON * RAY_EPSILON {
        return closest_point_on_degenerate_triangle(point, triangle);
    }

    let ap = sub(point, triangle.a);
    let d1 = dot(ab, ap);
    let d2 = dot(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return triangle.a;
    }

    let bp = sub(point, triangle.b);
    let d3 = dot(ab, bp);
    let d4 = dot(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return triangle.b;
    }

    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return add_scaled(triangle.a, ab, v);
    }

    let cp = sub(point, triangle.c);
    let d5 = dot(ab, cp);
    let d6 = dot(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return triangle.c;
    }

    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return add_scaled(triangle.a, ac, w);
    }

    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let edge = sub(triangle.c, triangle.b);
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return add_scaled(triangle.b, edge, w);
    }

    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    add(triangle.a, add(scale(ab, v), scale(ac, w)))
}

fn closest_point_on_degenerate_triangle(point: Point3, triangle: &Triangle) -> Point3 {
    [
        closest_point_on_segment(point, triangle.a, triangle.b),
        closest_point_on_segment(point, triangle.b, triangle.c),
        closest_point_on_segment(point, triangle.c, triangle.a),
    ]
    .into_iter()
    .min_by(|left, right| {
        let distance_cmp =
            squared_distance(point, *left).total_cmp(&squared_distance(point, *right));
        if distance_cmp.is_eq() {
            point_cmp(*left, *right)
        } else {
            distance_cmp
        }
    })
    .unwrap_or(triangle.a)
}

fn closest_point_on_segment(point: Point3, start: Point3, end: Point3) -> Point3 {
    let segment = sub(end, start);
    let length_sq = squared_norm(segment);
    if length_sq <= RAY_EPSILON * RAY_EPSILON {
        return start;
    }

    let t = (dot(sub(point, start), segment) / length_sq).clamp(0.0, 1.0);
    add_scaled(start, segment, t)
}

fn same_hit(left: RayHit, right: RayHit) -> bool {
    approx_eq(left.distance, right.distance)
        && approx_eq(left.point.x, right.point.x)
        && approx_eq(left.point.y, right.point.y)
        && approx_eq(left.point.z, right.point.z)
}

fn ray_hit_cmp(left: &RayHit, right: &RayHit) -> std::cmp::Ordering {
    let distance_cmp = left.distance.total_cmp(&right.distance);
    if distance_cmp.is_eq() {
        point_cmp(left.point, right.point)
    } else {
        distance_cmp
    }
}

fn closest_hit_cmp(left: &ClosestPointHit, right: &ClosestPointHit) -> std::cmp::Ordering {
    let distance_cmp = left.squared_distance.total_cmp(&right.squared_distance);
    if distance_cmp.is_eq() {
        point_cmp(left.point, right.point)
    } else {
        distance_cmp
    }
}

fn point_cmp(left: Point3, right: Point3) -> std::cmp::Ordering {
    left.x
        .total_cmp(&right.x)
        .then(left.y.total_cmp(&right.y))
        .then(left.z.total_cmp(&right.z))
}

fn point_is_finite(point: Point3) -> bool {
    point.x.is_finite() && point.y.is_finite() && point.z.is_finite()
}

/// Whether a closest-point query input is finite. Non-finite queries
/// short-circuit to `None` on every path through this one shared guard, so the
/// accelerated traversal and the retained reference agree by construction.
fn query_is_finite(point: Point3) -> bool {
    point_is_finite(point)
}

/// Whether both ray query inputs are finite. Non-finite rays short-circuit to
/// an empty hit vector on every path through this one shared guard; without it
/// an infinite direction component can mint a spurious distance-`0.0` hit at
/// the ray origin.
fn ray_query_is_finite(origin: Point3, dir: Point3) -> bool {
    query_is_finite(origin) && query_is_finite(dir)
}

fn approx_eq(left: f32, right: f32) -> bool {
    (left - right).abs() <= HIT_DEDUP_EPSILON
}

fn squared_distance(left: Point3, right: Point3) -> f32 {
    let delta = sub(left, right);
    squared_norm(delta)
}

/// Squared distance from `point` to `bounds` in `f64`. Every input is an
/// `f32`, so each difference is exact in `f64`; the result is the exact
/// lower bound used for closest-point pruning.
fn squared_distance_to_bounds(point: Point3, bounds: &BoundingBox3) -> f64 {
    let axis = |value: f32, min: f32, max: f32| -> f64 {
        let value = f64::from(value);
        let min = f64::from(min);
        let max = f64::from(max);
        if value < min {
            min - value
        } else if value > max {
            value - max
        } else {
            0.0
        }
    };
    let dx = axis(point.x, bounds.min.x, bounds.max.x);
    let dy = axis(point.y, bounds.min.y, bounds.max.y);
    let dz = axis(point.z, bounds.min.z, bounds.max.z);
    dx * dx + dy * dy + dz * dz
}

/// Conservative allowance for `f32` rounding in `closest_point_on_triangle`
/// and `squared_distance`: the rounded closest point and squared distance can
/// differ from their exact values by a few ULPs of the coordinate scale, so
/// pruning by an exact lower bound alone can discard the winning leaf.
fn closest_point_prune_margin(point: Point3, bounds: &BoundingBox3, best: f64) -> f64 {
    let scale = point
        .x
        .abs()
        .max(point.y.abs())
        .max(point.z.abs())
        .max(bounds.min.x.abs())
        .max(bounds.min.y.abs())
        .max(bounds.min.z.abs())
        .max(bounds.max.x.abs())
        .max(bounds.max.y.abs())
        .max(bounds.max.z.abs());
    let delta = 32.0 * f64::from(f32::EPSILON) * f64::from(scale).max(1.0);
    let distance = best.max(0.0).sqrt();
    2.0 * distance * delta + delta * delta + 4.0 * f64::from(f32::EPSILON) * best
}

fn squared_norm(point: Point3) -> f32 {
    dot(point, point)
}

fn dot(left: Point3, right: Point3) -> f32 {
    left.x
        .mul_add(right.x, left.y.mul_add(right.y, left.z * right.z))
}

fn cross(left: Point3, right: Point3) -> Point3 {
    Point3 {
        x: left.y.mul_add(right.z, -(left.z * right.y)),
        y: left.z.mul_add(right.x, -(left.x * right.z)),
        z: left.x.mul_add(right.y, -(left.y * right.x)),
    }
}

fn add(left: Point3, right: Point3) -> Point3 {
    Point3 {
        x: left.x + right.x,
        y: left.y + right.y,
        z: left.z + right.z,
    }
}

fn sub(left: Point3, right: Point3) -> Point3 {
    Point3 {
        x: left.x - right.x,
        y: left.y - right.y,
        z: left.z - right.z,
    }
}

fn add_scaled(origin: Point3, direction: Point3, scale: f32) -> Point3 {
    Point3 {
        x: origin.x + (direction.x * scale),
        y: origin.y + (direction.y * scale),
        z: origin.z + (direction.z * scale),
    }
}

fn scale(point: Point3, factor: f32) -> Point3 {
    Point3 {
        x: point.x * factor,
        y: point.y * factor,
        z: point.z * factor,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        mesh_bounds, reset_triangles_examined, triangles_examined, AabbTree, BvhNodeKind,
        ClosestPointHit, RayHit, LEAF_MAX,
    };
    use slicer_ir::{IndexedTriangleSet, Point3};

    /// A 32x16 quad grid on a half-millimetre lattice: 561 unique vertices and
    /// exactly 1,024 triangles (two per cell), all in the `z = 0` plane.
    fn grid_mesh() -> IndexedTriangleSet {
        const CELLS_X: usize = 32;
        const CELLS_Y: usize = 16;
        let mut vertices = Vec::with_capacity((CELLS_X + 1) * (CELLS_Y + 1));
        for j in 0..=CELLS_Y {
            for i in 0..=CELLS_X {
                vertices.push(Point3 {
                    x: i as f32 * 0.5,
                    y: j as f32 * 0.5,
                    z: 0.0,
                });
            }
        }
        let mut indices = Vec::with_capacity(CELLS_X * CELLS_Y * 6);
        for j in 0..CELLS_Y {
            for i in 0..CELLS_X {
                let vertex =
                    |di: usize, dj: usize| -> u32 { ((j + dj) * (CELLS_X + 1) + (i + di)) as u32 };
                let (a, b, c, d) = (vertex(0, 0), vertex(1, 0), vertex(1, 1), vertex(0, 1));
                indices.extend_from_slice(&[a, b, c, a, c, d]);
            }
        }
        IndexedTriangleSet { vertices, indices }
    }

    /// The prune-economy pin (packet 13, AC-2). The ray passes through the
    /// interior of exactly one grid cell, off the shared diagonal, so exactly
    /// one triangle reports a hit; a pruned traversal must examine far fewer
    /// triangles than the 1,024 the linear scan examines. The reference half is
    /// the non-vacuity control: the same counter, reset before each call, must
    /// record the reference scan examining all 1,024 triangles.
    #[test]
    fn raycast_examines_a_bounded_number_of_triangles() {
        let tree = AabbTree::new(grid_mesh());
        let origin = Point3 {
            x: 4.125,
            y: 2.375,
            z: -1.0,
        };
        let dir = Point3 {
            x: 0.0,
            y: 0.0,
            z: 1.0,
        };

        reset_triangles_examined();
        let hits = tree.raycast_all_hits(origin, dir);
        let accelerated = triangles_examined();

        assert_eq!(
            hits.len(),
            1,
            "the ray must hit exactly one grid triangle: {hits:?}"
        );
        assert!(
            accelerated < 64,
            "pruned raycast examined {accelerated} triangles; expected fewer than 64"
        );

        reset_triangles_examined();
        let reference_hits = tree.raycast_all_hits_reference(origin, dir);
        let reference = triangles_examined();

        assert_eq!(
            reference_hits, hits,
            "accelerated and reference hits must agree"
        );
        assert_eq!(
            reference, 1024,
            "the reference scan must examine all 1,024 triangles, examined {reference}"
        );
    }

    /// Packet 13 D8: the closest-point visit counter is wired on both the
    /// accelerated path and the reference scan, and the accelerated traversal
    /// prunes almost all of the grid's 1,024 triangles.
    #[test]
    fn closest_point_examines_a_bounded_number_of_triangles() {
        let tree = AabbTree::new(grid_mesh());
        let probe = Point3 {
            x: 4.125,
            y: 2.375,
            z: 5.0,
        };

        reset_triangles_examined();
        let closest = tree.closest_point(probe);
        let accelerated = triangles_examined();
        let expected = Some(ClosestPointHit {
            point: Point3 {
                x: 4.125,
                y: 2.375,
                z: 0.0,
            },
            squared_distance: 25.0,
        });
        assert_eq!(
            closest, expected,
            "the probe must project onto the grid plane: {closest:?}"
        );
        assert!(
            accelerated > 0 && accelerated < 64,
            "pruned closest_point examined {accelerated} triangles; expected 1..64"
        );

        reset_triangles_examined();
        let reference = tree.closest_point_reference(probe);
        let reference_examined = triangles_examined();
        assert_eq!(
            reference, expected,
            "accelerated and reference closest_point must agree"
        );
        assert_eq!(
            reference_examined, 1024,
            "the reference scan must examine all 1,024 triangles, examined {reference_examined}"
        );
    }

    /// Collects the triangle indices beneath `node` by walking its subtree.
    fn subtree_triangles(tree: &AabbTree, node: u32) -> Vec<usize> {
        let mut collected = Vec::new();
        let mut stack = vec![node];
        while let Some(index) = stack.pop() {
            match tree.nodes[index as usize].kind {
                BvhNodeKind::Branch { left, right } => {
                    stack.push(left);
                    stack.push(right);
                }
                BvhNodeKind::Leaf { start, len } => {
                    collected.extend(start as usize..start as usize + len as usize);
                }
            }
        }
        collected
    }

    /// AC-1: the build partitions every triangle into exactly one leaf, no leaf
    /// exceeds `LEAF_MAX`, every node's bounds contain each triangle beneath
    /// it, and the root bound equals `mesh_bounds` over all surviving
    /// triangles.
    #[test]
    fn bvh_structure_partitions_every_triangle() {
        let tree = AabbTree::new(grid_mesh());
        assert!(
            tree.nodes.len() > 1,
            "1,024 triangles must build more than one node, got {}",
            tree.nodes.len()
        );
        let root = tree.root.expect("a non-empty mesh has a root node");

        let mut covered = vec![0usize; tree.triangles.len()];
        let mut leaves = 0usize;
        for node in &tree.nodes {
            if let BvhNodeKind::Leaf { start, len } = node.kind {
                leaves += 1;
                assert!(
                    len as usize <= LEAF_MAX,
                    "leaf at {start} holds {len} triangles, above LEAF_MAX={LEAF_MAX}"
                );
                for index in start..start + len {
                    covered[index as usize] += 1;
                }
            }
        }
        assert!(leaves > 1, "expected a multi-leaf tree, got {leaves} leaf");
        if let Some((index, &count)) = covered.iter().enumerate().find(|(_, &count)| count != 1) {
            panic!("triangle {index} appears in {count} leaves, expected exactly one");
        }

        for (index, node) in tree.nodes.iter().enumerate() {
            for triangle_index in subtree_triangles(&tree, index as u32) {
                let triangle = &tree.triangles[triangle_index];
                for vertex in [triangle.a, triangle.b, triangle.c] {
                    assert!(
                        vertex.x >= node.bounds.min.x
                            && vertex.y >= node.bounds.min.y
                            && vertex.z >= node.bounds.min.z
                            && vertex.x <= node.bounds.max.x
                            && vertex.y <= node.bounds.max.y
                            && vertex.z <= node.bounds.max.z,
                        "node {index} bounds {:?} do not contain vertex {vertex:?} of triangle {triangle_index}",
                        node.bounds
                    );
                }
            }
        }

        let expected = mesh_bounds(&tree.triangles).expect("the grid has bounds");
        assert_eq!(tree.nodes[root as usize].bounds, expected);
        assert_eq!(tree.bounds(), Some(expected));
    }

    /// AC-N4: two triangles equidistant from the probe resolve to the
    /// lexicographically smaller point through `closest_hit_cmp`'s `point_cmp`
    /// tie-break, and coincident triangles at the same distance produce exactly
    /// one deduped `RayHit`.
    ///
    /// The fixture mounts four coincident copies of triangle L and five of
    /// triangle W (nine triangles, so the build branches into two leaves, one
    /// per distinct triangle). The probe is exactly equidistant from both
    /// distinct triangles (squared distance 35.0), and both leaves' lower
    /// bounds equal 35.0 exactly, so the second leaf is reached only because
    /// pruning is strict (`lower_bound > best`): a `>=` rule would prune the
    /// winner's leaf and return L's lexicographically larger point. The
    /// raycast arm fires one ray through L, whose four coincident copies
    /// report the same hit and dedup collapses them to exactly one.
    #[test]
    fn closest_point_tie_break_and_dedup() {
        let mesh = IndexedTriangleSet {
            vertices: vec![
                Point3 {
                    x: 8.0,
                    y: 0.0,
                    z: 0.0,
                },
                Point3 {
                    x: 12.0,
                    y: 0.0,
                    z: 0.0,
                },
                Point3 {
                    x: 8.0,
                    y: 4.0,
                    z: 0.0,
                },
                Point3 {
                    x: 0.0,
                    y: 0.0,
                    z: 10.0,
                },
                Point3 {
                    x: 2.0,
                    y: 0.0,
                    z: 10.0,
                },
                Point3 {
                    x: 0.0,
                    y: 2.0,
                    z: 10.0,
                },
            ],
            indices: vec![
                0, 1, 2, 0, 1, 2, 0, 1, 2, 0, 1, 2, // four copies of L
                3, 4, 5, 3, 4, 5, 3, 4, 5, 3, 4, 5, 3, 4, 5, // five copies of W
            ],
        };
        let tree = AabbTree::new(mesh);

        let probe = Point3 {
            x: 5.0,
            y: -1.0,
            z: 5.0,
        };
        let expected = ClosestPointHit {
            point: Point3 {
                x: 2.0,
                y: 0.0,
                z: 10.0,
            },
            squared_distance: 35.0,
        };
        let accelerated = tree.closest_point(probe);
        assert_eq!(
            accelerated,
            Some(expected),
            "the equidistant pair must resolve to the lexicographically smaller point"
        );
        assert_eq!(
            accelerated,
            tree.closest_point_reference(probe),
            "accelerated and reference closest_point must agree"
        );

        let origin = Point3 {
            x: 9.0,
            y: 1.0,
            z: -5.0,
        };
        let dir = Point3 {
            x: 0.0,
            y: 0.0,
            z: 1.0,
        };
        let hits = tree.raycast_all_hits(origin, dir);
        assert_eq!(
            hits,
            vec![RayHit {
                distance: 5.0,
                point: Point3 {
                    x: 9.0,
                    y: 1.0,
                    z: 0.0,
                },
            }],
            "coincident triangles must dedup to exactly one hit: {hits:?}"
        );
        assert_eq!(
            hits,
            tree.raycast_all_hits_reference(origin, dir),
            "accelerated and reference raycasts must agree"
        );
    }

    #[test]
    fn raycast_all_hits_deduplicates_coplanar_face_hits() {
        let mesh = IndexedTriangleSet {
            vertices: vec![
                Point3 {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                },
                Point3 {
                    x: 1.0,
                    y: 0.0,
                    z: 0.0,
                },
                Point3 {
                    x: 1.0,
                    y: 1.0,
                    z: 0.0,
                },
                Point3 {
                    x: 0.0,
                    y: 1.0,
                    z: 0.0,
                },
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
        };

        let tree = AabbTree::new(mesh);
        let hits = tree.raycast_all_hits(
            Point3 {
                x: 0.5,
                y: 0.5,
                z: -1.0,
            },
            Point3 {
                x: 0.0,
                y: 0.0,
                z: 1.0,
            },
        );

        assert_eq!(hits.len(), 1);
        assert_eq!(
            hits[0].point,
            Point3 {
                x: 0.5,
                y: 0.5,
                z: 0.0
            }
        );
    }
}
