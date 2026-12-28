// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/ClipperUtils.cpp / Polygon.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Polygon clipping and offset primitives.

use clipper2_rust::Point64;
use slicer_ir::slice_ir::BoundingBox2;
use slicer_ir::{ExPolygon, Point2, Polygon};

pub use crate::polygon_ops_spatial_union::{
    union_spatial_tree, union_spatial_tree_with_options, DEFAULT_SPATIAL_UNION_CHUNK_SIZE,
    DEFAULT_SPATIAL_UNION_NESTED_PAR,
};

/// A 2D line segment with endpoints in scaled integer coordinates (1 unit = 100 nm).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Line {
    /// Start point.
    pub start: Point2,
    /// End point.
    pub end: Point2,
}

/// Generates deterministic parallel hatch segments clipped to polygon areas.
/// Coordinates remain in the IR unit system (100 nm); holes are excluded by
/// the even/odd boundary rule.
pub fn hatch_areas(areas: &[ExPolygon], spacing_mm: f32, angle_degrees: f32) -> Vec<Line> {
    let spacing = (spacing_mm.max(0.000001) * 10_000.0) as f64;
    let angle = f64::from(angle_degrees).to_radians();
    let (sin, cos) = angle.sin_cos();
    let rotate = |p: Point2| {
        (
            p.x as f64 * cos + p.y as f64 * sin,
            -(p.x as f64) * sin + p.y as f64 * cos,
        )
    };
    let unrotate = |x: f64, y: f64| Point2 {
        x: (x * cos - y * sin).round() as i64,
        y: (x * sin + y * cos).round() as i64,
    };
    let rings = areas
        .iter()
        .flat_map(|a| std::iter::once(&a.contour).chain(a.holes.iter()));
    let bounds: Vec<Vec<(f64, f64)>> = rings
        .filter(|r| r.points.len() >= 3)
        .map(|r| r.points.iter().copied().map(rotate).collect())
        .collect();
    let Some((min_y, max_y)) =
        bounds
            .iter()
            .flat_map(|r| r.iter().map(|p| p.1))
            .fold(None::<(f64, f64)>, |b, y| {
                Some(match b {
                    None => (y, y),
                    Some((lo, hi)) => (lo.min(y), hi.max(y)),
                })
            })
    else {
        return Vec::new();
    };
    let mut result = Vec::new();
    let mut y = min_y + spacing;
    while y < max_y - f64::EPSILON {
        let mut xs = Vec::new();
        for ring in &bounds {
            for edge in ring
                .windows(2)
                .chain(std::iter::once(&[ring[ring.len() - 1], ring[0]][..]))
            {
                let (x1, y1) = edge[0];
                let (x2, y2) = edge[1];
                if (y1 <= y && y < y2) || (y2 <= y && y < y1) {
                    xs.push(x1 + (y - y1) * (x2 - x1) / (y2 - y1));
                }
            }
        }
        xs.sort_by(f64::total_cmp);
        for pair in xs.as_chunks::<2>().0 {
            if (pair[1] - pair[0]).abs() > f64::EPSILON {
                result.push(Line {
                    start: unrotate(pair[0], y),
                    end: unrotate(pair[1], y),
                });
            }
        }
        y += spacing;
    }
    result
}

/// Boolean clip operation type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipOperation {
    /// Union of all subject and clip polygons.
    Union,
    /// Intersection between subject and clip polygons.
    Intersection,
    /// Difference: subject minus clip.
    Difference,
    /// Exclusive-or between subject and clip polygons.
    Xor,
}

/// Join style used for polygon offsetting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OffsetJoinType {
    /// Sharp corners.
    Miter,
    /// Rounded corners.
    Round,
    /// Squared corners.
    Square,
}

/// Converts a Polygon to a Path64 (Vec<Point64>) for clipper2-rust.
fn polygon_to_path(poly: &Polygon) -> Vec<Point64> {
    poly.points
        .iter()
        .map(|p| Point64 { x: p.x, y: p.y })
        .collect()
}

/// Converts an ExPolygon to a vector of paths (contour + holes)
/// for clipper2-rust.
fn expolygon_to_paths(exp: &ExPolygon) -> Vec<Vec<Point64>> {
    let mut paths = Vec::new();
    // Contour
    paths.push(polygon_to_path(&exp.contour));
    // Holes
    for hole in &exp.holes {
        paths.push(polygon_to_path(hole));
    }
    paths
}

/// Reconstructs `ExPolygon` contour/hole/island nesting from a Clipper2
/// `PolyTree64`. The root's direct children are top-level outer contours; each
/// contour's direct children are its holes; islands nested inside a hole are
/// fresh outer contours one level deeper. Every ring is re-oriented to the
/// Slic3r convention without otherwise changing its vertices.
///
/// This raw walk is shared with `triangle_mesh_slicer::polygons_to_expolygons`.
/// Boolean/offset callers use [`expolygons_from_tree_normalized`], which also
/// removes zero-width excursions as their existing contract requires.
pub(crate) fn expolygons_from_tree(tree: &clipper2_rust::PolyTree64) -> Vec<ExPolygon> {
    expolygons_from_tree_impl(tree, false)
}

/// Reconstructs a PolyTree with this module's zero-width-excursion
/// normalization enabled.
fn expolygons_from_tree_normalized(tree: &clipper2_rust::PolyTree64) -> Vec<ExPolygon> {
    expolygons_from_tree_impl(tree, true)
}

fn expolygons_from_tree_impl(
    tree: &clipper2_rust::PolyTree64,
    normalize_excursions: bool,
) -> Vec<ExPolygon> {
    let mut out = Vec::new();
    for &child in tree.nodes[0].children() {
        collect_expolygon_from_tree(tree, child, &mut out, normalize_excursions);
    }
    out
}

/// Build the `ExPolygon` rooted at contour node `node_idx`, attaching its
/// direct hole children and recursing into islands nested inside those holes.
fn collect_expolygon_from_tree(
    tree: &clipper2_rust::PolyTree64,
    node_idx: usize,
    out: &mut Vec<ExPolygon>,
    normalize_excursions: bool,
) {
    let contour = oriented_ring(tree.nodes[node_idx].polygon(), true, normalize_excursions);

    let mut holes = Vec::new();
    for &hole_idx in tree.nodes[node_idx].children() {
        let hole = oriented_ring(tree.nodes[hole_idx].polygon(), false, normalize_excursions);
        if hole.len() >= 3 {
            holes.push(Polygon { points: hole });
        }
        // Islands sitting inside this hole are outer contours one level deeper.
        for &inner_idx in tree.nodes[hole_idx].children() {
            collect_expolygon_from_tree(tree, inner_idx, out, normalize_excursions);
        }
    }

    if contour.len() >= 3 {
        out.push(ExPolygon {
            contour: Polygon { points: contour },
            holes,
        });
    }
}

/// Orients a Clipper ring to the Slic3r convention. When `normalize_excursions`
/// is set, zero-width excursions are removed first under
/// [`remove_zero_width_excursions`]; the raw mesh-slicer walk leaves every
/// vertex untouched.
fn oriented_ring(path: &[Point64], want_ccw: bool, normalize_excursions: bool) -> Vec<Point2> {
    let mut points: Vec<Point2> = path.iter().map(|p| Point2 { x: p.x, y: p.y }).collect();
    if normalize_excursions {
        remove_zero_width_excursions(&mut points);
    }
    let is_ccw = signed_area_points(&points) > 0.0;
    if is_ccw != want_ccw {
        points.reverse();
    }
    points
}

/// `a -> b -> c` is a **zero-width excursion**: `a`, `b`, `c` are exactly
/// collinear and the path reverses at `b` (`(b-a)·(c-b) < 0`), so the boundary
/// runs out to `b` and returns over itself. Exact integer arithmetic.
///
/// A *forward* collinear vertex (`(b-a)·(c-b) > 0`) is a legitimate straight-run
/// vertex and is deliberately **not** a zero-width excursion.
///
/// The `i128` products are exact for every coordinate a slicer produces: the
/// same `|coordinate| <= 2^30` bound the exact test oracles rely on keeps every
/// delta below `2^31` and every cross/dot product below `2^63` (see
/// `point_clears_segment` in `tests/property_geometry_common/envelopes.rs`).
fn is_zero_width_excursion(a: Point2, b: Point2, c: Point2) -> bool {
    let sub = |to: i64, from: i64| i128::from(to) - i128::from(from);
    let (in_x, in_y) = (sub(b.x, a.x), sub(b.y, a.y));
    let (out_x, out_y) = (sub(c.x, b.x), sub(c.y, b.y));
    in_x * out_y - in_y * out_x == 0 && in_x * out_x + in_y * out_y < 0
}

/// Normalises a ring by deleting every zero-width excursion, to a fixed point.
///
/// An excursion encloses no area and contributes no boundary: the path out to
/// `b` and back covers the same points twice, so removing `b` leaves the
/// enclosed region, the winding and every other vertex exactly as they were.
/// This is a normalisation, not a behavioural change.
///
/// Clipper2 can emit such an excursion when a redundant collinear input vertex
/// sits on a boundary segment coincident with the other operand and a component
/// gap forces the boundary to split at that vertex; the excursion then fails the
/// strict `validate_ring` ("ring edges intersect beyond their shared endpoint")
/// and the weakly-simple predicate the H-BOOL-SET property uses. See
/// `xor_redundant_collinear_vertex_emits_no_backtracking_spike` in
/// `tests/polygon_ops_tdd.rs`.
///
/// An excursion can close exactly on its own start, `a -> b -> a`. Deleting the
/// apex `b` then leaves `a, a` adjacent, which is a consecutive duplicate, not
/// a ring vertex: it carries no edge, so the ring fails both the strict
/// `validate_ring` and the weakly-simple predicate the H-BOOL-SET property
/// uses. The same pass therefore drops consecutive duplicates with the same
/// rule as the public [`remove_duplicates`], plus the seam pair
/// (`last -> first`) that `Vec::dedup` cannot see on a closed ring, so no
/// excursion shape Clipper2 emits can leave a duplicate behind. See
/// `needle_excursion_returning_to_its_start_leaves_no_duplicate_vertex` in
/// `tests/polygon_ops_tdd.rs`.
///
/// Removing one excursion (or one duplicate) can expose another, so the pass
/// repeats until nothing changes. Every pass removes at least one vertex, no
/// vertex is ever created, and the loop is additionally bounded by the original
/// vertex count, so a pathological ring cannot loop. A ring that collapses
/// entirely bounds no region and is cleared, which the tree walk already treats
/// as "drop".
fn remove_zero_width_excursions(points: &mut Vec<Point2>) {
    let mut budget = points.len();
    while points.len() >= 3 && budget > 0 {
        let before = points.len();
        remove_interior_zero_width_excursions(points);
        remove_seam_zero_width_excursion(points);
        remove_duplicates(points);
        // The same duplicate rule across the seam, which `Vec::dedup` cannot
        // reach. After `remove_duplicates` at most one seam pair can survive.
        if points.len() >= 2 && points[0] == points[points.len() - 1] {
            points.pop();
        }
        let removed = before - points.len();
        if removed == 0 {
            break;
        }
        budget = budget.saturating_sub(removed);
    }
    if points.len() < 3 {
        points.clear();
    }
}

/// Removes every zero-width excursion whose three vertices are consecutive in
/// the linear order, in one `O(n)` in-place pass (no second buffer: the write
/// cursor never overtakes the read cursor).
///
/// The written prefix acts as a stack: after pushing a vertex, the last three
/// are re-checked, and deleting the middle one pulls the tail down over it and
/// re-examines that new triple. This reaches the fixed point for the linear
/// sequence; only triples straddling the seam (last, first, second vertices)
/// remain for [`remove_seam_zero_width_excursion`].
fn remove_interior_zero_width_excursions(points: &mut Vec<Point2>) {
    let mut written = 0usize;
    for read in 0..points.len() {
        let point = points[read];
        points[written] = point;
        written += 1;
        while written >= 3
            && is_zero_width_excursion(
                points[written - 3],
                points[written - 2],
                points[written - 1],
            )
        {
            // Drop the middle vertex: the tail slides down over it.
            points[written - 2] = points[written - 1];
            written -= 1;
        }
    }
    points.truncate(written);
}

/// Removes a zero-width excursion straddling the ring's seam, i.e. one whose
/// apex is the first or the last vertex. Both are checked, index 0 first; a
/// removal that exposes another seam excursion is caught by the caller's next
/// pass. Interior excursions are already gone before this runs.
fn remove_seam_zero_width_excursion(points: &mut Vec<Point2>) {
    let n = points.len();
    if n < 3 {
        return;
    }
    if is_zero_width_excursion(points[n - 1], points[0], points[1]) {
        points.remove(0);
    }
    let n = points.len();
    if n >= 3 && is_zero_width_excursion(points[n - 2], points[n - 1], points[0]) {
        points.pop();
    }
}

/// Converts an open polyline (integer units) to a clipper2 open path.
fn polyline_to_path(polyline: &[Point2]) -> Vec<Point64> {
    polyline
        .iter()
        .map(|p| Point64 { x: p.x, y: p.y })
        .collect()
}

/// converts a clipper2 open-solution path back to a polyline.
fn path_to_polyline(path: &[Point64]) -> Vec<Point2> {
    path.iter().map(|p| Point2 { x: p.x, y: p.y }).collect()
}

/// Clips open polylines against an ExPolygon set via a single Clipper2
/// open-path intersection (ClipType::Intersection, FillRule::NonZero). All
/// contours and holes of every clip ExPolygon are fed as one closed clip
/// universe; NonZero winding handles holes natively. Coordinates are integer
/// units (1 unit = 100 nm); no unit conversion is performed.
///
/// Geometric guarantees:
/// 1. A polyline fully inside the clip set is returned whole and unsplit.
/// 2. A polyline crossing the boundary once is clipped to its inside
///    portion, with the new endpoint on the boundary.
/// 3. A polyline crossing the boundary multiple times yields one
///    sub-polyline per inside span.
/// 4. Spans passing through a hole are removed: the polyline is split
///    around the hole and no returned point lies strictly inside a hole.
/// 5. Segments collinear with a clip edge count as inside and are kept.
///    (Clipper2's inclusion of on-boundary open segments is side-dependent,
///    so the clip universe is pre-inflated by 1 unit — 100 nm — before the
///    boolean run; every reported boundary coordinate is therefore within
///    ±2 units of the exact clip boundary.)
/// 6. Multiple input polylines are clipped independently in one call;
///    fully-outside polylines are dropped. Output ordering across the
///    result Vec is unspecified.
/// 7. Input polylines with fewer than 2 points are silently skipped.
pub fn clip_polylines(polylines: &[Vec<Point2>], clip: &[ExPolygon]) -> Vec<Vec<Point2>> {
    if polylines.is_empty() || clip.is_empty() {
        return Vec::new();
    }

    let open_subjects: Vec<Vec<Point64>> = polylines
        .iter()
        .filter(|p| p.len() >= 2)
        .map(|p| polyline_to_path(p))
        .collect();
    if open_subjects.is_empty() {
        return Vec::new();
    }

    PreparedPolylineClip::new(clip).clip_open_subjects(open_subjects)
}

/// Immutable clip universe for repeated [`clip_polylines`] calls against the
/// same boundary. Preparation preserves the one-shot contour/hole order and
/// exact 1-unit inflation; each call still executes an independent intersection.
/// This is a local Rust helper, not a host service or a cross-invocation cache.
pub struct PreparedPolylineClip {
    clip_paths: Vec<Vec<Point64>>,
}

impl PreparedPolylineClip {
    /// Flattens and pre-inflates a boundary once, in scaled integer units.
    pub fn new(clip: &[ExPolygon]) -> Self {
        use clipper2_rust::{inflate_paths_64, EndType, JoinType};

        if clip.is_empty() {
            return Self {
                clip_paths: Vec::new(),
            };
        }
        // Pre-inflate by exactly 1 unit (100 nm) so contour and hole edges
        // count as inside (AC-5). Keep the original flat path order, winding,
        // and inflate parameters; do not union, simplify, or reorient here.
        let raw_clip_paths: Vec<Vec<Point64>> = clip.iter().flat_map(expolygon_to_paths).collect();
        let clip_paths = inflate_paths_64(
            &raw_clip_paths,
            1.0, // delta in integer units, matching `offset2_ex`'s convention
            JoinType::Miter,
            EndType::Polygon,
            2.0,
            0.0,
        );
        Self { clip_paths }
    }

    /// Clips polylines with all seven guarantees of [`clip_polylines`].
    /// No execution state is retained between calls, including empty results.
    pub fn clip(&self, polylines: &[Vec<Point2>]) -> Vec<Vec<Point2>> {
        let open_subjects: Vec<Vec<Point64>> = polylines
            .iter()
            .filter(|p| p.len() >= 2)
            .map(|p| polyline_to_path(p))
            .collect();
        self.clip_open_subjects(open_subjects)
    }

    fn clip_open_subjects(&self, open_subjects: Vec<Vec<Point64>>) -> Vec<Vec<Point2>> {
        use clipper2_rust::core::FillRule;
        use clipper2_rust::{ClipType, Clipper64};

        if open_subjects.is_empty() || self.clip_paths.is_empty() {
            return Vec::new();
        }
        let mut clipper = Clipper64::default();
        clipper.add_open_subject(&open_subjects);
        clipper.add_clip(&self.clip_paths);

        let mut closed_solution: Vec<Vec<Point64>> = Vec::new();
        let mut open_solution: Vec<Vec<Point64>> = Vec::new();
        let ok = clipper.execute(
            ClipType::Intersection,
            FillRule::NonZero,
            &mut closed_solution,
            Some(&mut open_solution),
        );
        if !ok {
            return Vec::new();
        }

        open_solution
            .iter()
            .filter(|path| path.len() >= 2)
            .map(|path| path_to_polyline(path))
            .collect()
    }

    /// Clips many polylines in ONE `Clipper64` engine and one `execute`, and
    /// returns, for every input polyline, exactly what a single-subject
    /// [`Self::clip`] call would return for that polyline alone (same spans,
    /// same order, same omissions). The returned outer `Vec` is indexed by
    /// the input position, so entries whose polyline had fewer than 2 points
    /// (or which produced no output) are empty.
    ///
    /// Each valid open subject is registered via
    /// `Clipper64::add_open_subject_tagged` with its subject index and read out
    /// via `Clipper64::execute_open_tagged`: because Clipper2 open subjects
    /// never intersect or join across distinct open polylines, every emitted
    /// open `OutRec` carries its exact originating subject index directly out
    /// of the single sweep with zero post-hoc geometric re-attribution and zero
    /// per-subject ambiguity fallback clips. If `execute_open_tagged` returns
    /// `Err` (or `valid_positions.len() > u32::MAX`), the method falls back to
    /// per-subject [`Self::clip`] so the contract holds unconditionally.
    ///
    /// Equivalence to the per-path chain is proved by the batch-equivalence
    /// suite (`crates/slicer-core/tests/polygon_ops_clip_batched_tdd.rs`).
    pub fn clip_batched(&self, polylines: &[Vec<Point2>]) -> Vec<Vec<Vec<Point2>>> {
        let mut results: Vec<Vec<Vec<Point2>>> = vec![Vec::new(); polylines.len()];
        if self.clip_paths.is_empty() {
            return results;
        }
        // Input positions map to valid subjects (>= 2 points) so invalid
        // positions stay empty at their original slot.
        let valid_positions: Vec<usize> = polylines
            .iter()
            .enumerate()
            .filter(|(_, polyline)| polyline.len() >= 2)
            .map(|(position, _)| position)
            .collect();
        if valid_positions.is_empty() {
            return results;
        }

        use clipper2_rust::core::FillRule;
        use clipper2_rust::{ClipType, Clipper64};

        // A single-subject invocation pays one engine + one execute either way.
        if valid_positions.len() == 1 {
            let position = valid_positions[0];
            results[position] = self.clip(&[polylines[position].clone()]);
            return results;
        }

        if u32::try_from(valid_positions.len()).is_err() {
            for &position in &valid_positions {
                results[position] = self.clip(&[polylines[position].clone()]);
            }
            return results;
        }

        let mut clipper = Clipper64::default();
        for (subject_idx, &position) in valid_positions.iter().enumerate() {
            let path = polyline_to_path(&polylines[position]);
            clipper.add_open_subject_tagged(&path, subject_idx as u32);
        }
        clipper.add_clip(&self.clip_paths);

        match clipper.execute_open_tagged(ClipType::Intersection, FillRule::NonZero) {
            Ok(tagged_open) => {
                for (source_id, path) in tagged_open {
                    if path.len() >= 2 {
                        if let Some(&position) = valid_positions.get(source_id as usize) {
                            results[position].push(path_to_polyline(&path));
                        }
                    }
                }
                results
            }
            Err(_) => {
                for &position in &valid_positions {
                    results[position] = self.clip(&[polylines[position].clone()]);
                }
                results
            }
        }
    }
}

/// Executes a boolean clip operation on polygon sets.
pub fn clip_polygons(
    subject: &[ExPolygon],
    clip: &[ExPolygon],
    op: ClipOperation,
) -> Vec<ExPolygon> {
    use clipper2_rust::core::FillRule;
    use clipper2_rust::{boolean_op_tree_64, ClipType, PolyTree64};

    // Profiling mark. `clip_polygons` is one of only three clipper2 entry points
    // in this module, so it is marked and its wrappers are not: `union`,
    // `intersection`, `difference`, `xor` — and transitively `union_ex`,
    // `intersection_ex`, `difference_ex` — do nothing but forward here with a
    // different `ClipOperation`. Marking them too would double-count the same
    // clipper2 work and make nested scopes indistinguishable from real nesting.
    // Marking the primitive also covers slicer-core's own internal callers, such
    // as `top_surface_split::split_top_surfaces`, for free.
    let _profile = crate::profile::scope(crate::profile::ScopeId::CLIP_POLYGONS);

    // Flatten all polygons (contours + holes) into separate paths — clipper2
    // boolean ops work on flat path lists as input regardless of hierarchy.
    let subject_paths: Vec<Vec<Point64>> = subject.iter().flat_map(expolygon_to_paths).collect();
    let clip_paths: Vec<Vec<Point64>> = clip.iter().flat_map(expolygon_to_paths).collect();

    let clip_type = match op {
        ClipOperation::Union => ClipType::Union,
        ClipOperation::Intersection => ClipType::Intersection,
        ClipOperation::Difference => ClipType::Difference,
        ClipOperation::Xor => ClipType::Xor,
    };

    let mut tree = PolyTree64::new();
    boolean_op_tree_64(
        clip_type,
        FillRule::NonZero,
        &subject_paths,
        &clip_paths,
        &mut tree,
    );

    expolygons_from_tree_normalized(&tree)
}

/// Net area of one `ExPolygon` in squared coordinate units (contour area
/// minus the area of every hole).
///
/// One unit is 100 nm, so one mm^2 is `1e8` squared units — see
/// `docs/08_coordinate_system.md`. Callers comparing against a mm^2 config
/// value must scale it twice, exactly as canonical `scale_(scale_(v))` does.
#[must_use]
pub fn expolygon_area(polygon: &ExPolygon) -> f64 {
    slicer_ir::polygon_measure::expolygon_area_units2(polygon)
}

/// Computes the union of polygon sets.
pub fn union(subject: &[ExPolygon], clip: &[ExPolygon]) -> Vec<ExPolygon> {
    clip_polygons(subject, clip, ClipOperation::Union)
}

/// Computes the intersection of polygon sets.
pub fn intersection(subject: &[ExPolygon], clip: &[ExPolygon]) -> Vec<ExPolygon> {
    clip_polygons(subject, clip, ClipOperation::Intersection)
}

/// Computes the difference of polygon sets.
pub fn difference(subject: &[ExPolygon], clip: &[ExPolygon]) -> Vec<ExPolygon> {
    clip_polygons(subject, clip, ClipOperation::Difference)
}

/// Computes the exclusive-or of polygon sets.
pub fn xor(subject: &[ExPolygon], clip: &[ExPolygon]) -> Vec<ExPolygon> {
    clip_polygons(subject, clip, ClipOperation::Xor)
}

/// Returned by [`validate_polygon_simplicity`] when a polygon fails the simplicity
/// check. `contour_indices` lists the indices of contours (outer = 0; holes = 1..)
/// that failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolygonSimplicityError {
    /// Indices of the contours that failed the simplicity check.
    /// Index 0 is the outer contour; indices 1.. are holes in order.
    pub contour_indices: Vec<usize>,
}

/// Verify that every contour of `poly` is simple (no self-intersections, no
/// duplicate-vertex degeneracies that would break clipper2 set-ops). Wraps the
/// clipper2-rust simplicity primitive: a polygon-set passed through clipper2's
/// union with itself produces the same area iff every contour is simple. We use
/// the more direct route — re-running the input through clipper2's union and
/// comparing contour count + signed area per contour.
///
/// Returns `Ok(())` for simple polygons; `Err(PolygonSimplicityError { contour_indices })`
/// listing the failing contour indices when invalid.
pub fn validate_polygon_simplicity(poly: &ExPolygon) -> Result<(), PolygonSimplicityError> {
    use clipper2_rust::core::FillRule;
    use clipper2_rust::{area, union_64};

    // Epsilon for area comparison: 1.0 in workspace units² (1 unit = 100 nm).
    // Self-intersecting contours (e.g. bowties) lose significant area after
    // union cleans them, so 1.0 unit² is a conservative but safe threshold.
    const AREA_EPSILON: f64 = 1.0;

    // Build a flat iterator of (index, path) for outer contour + holes.
    let outer_path: Vec<Point64> = polygon_to_path(&poly.contour);
    let all_contours: Vec<(usize, Vec<Point64>)> = std::iter::once((0usize, outer_path))
        .chain(
            poly.holes
                .iter()
                .enumerate()
                .map(|(i, h)| (i + 1, polygon_to_path(h))),
        )
        .collect();

    let mut failing: Vec<usize> = Vec::new();

    for (idx, path) in &all_contours {
        let original_area = area(path).abs();

        // Self-union a single contour; a simple ring stays as one ring with
        // the same area. A bowtie or self-crossing ring splits into 2+ rings
        // or the area changes significantly.
        let subject: Vec<Vec<Point64>> = vec![path.clone()];
        let clip: Vec<Vec<Point64>> = Vec::new();
        let result = union_64(&subject, &clip, FillRule::NonZero);

        let changed = if result.len() != 1 {
            true
        } else {
            let result_area = area(&result[0]).abs();
            (result_area - original_area).abs() > AREA_EPSILON
        };

        if changed {
            failing.push(*idx);
        }
    }

    if failing.is_empty() {
        Ok(())
    } else {
        Err(PolygonSimplicityError {
            contour_indices: failing,
        })
    }
}

/// Offsets polygons by `delta_mm` millimeters.
pub fn offset(
    polygons: &[ExPolygon],
    delta_mm: f32,
    join: OffsetJoinType,
    arc_tolerance_mm: f32,
) -> Vec<ExPolygon> {
    // Profiling mark: the single-pass clipper2 inflate entry point. Marked here
    // rather than in `inflate_once` so that a two-pass op is one scope, not two
    // — `offset2_ex` carries its own mark, and `morph_pass` (used by `opening`
    // and `closing_ex`) is an internal helper, not a public primitive.
    let _profile = crate::profile::scope(crate::profile::ScopeId::OFFSET);

    // miter_limit matches Clipper2's default (2.0); callers needing
    // OrcaSlicer's closing/opening miter limit go through `opening`/
    // `closing_ex`, which pass `ORCA_MORPH_MITER_LIMIT` explicitly.
    inflate_once(polygons, delta_mm, join, 2.0, arc_tolerance_mm)
}

/// Offsets polygons with an explicit Clipper miter limit.
pub fn offset_with_miter_limit(
    polygons: &[ExPolygon],
    delta_mm: f32,
    join: OffsetJoinType,
    miter_limit: f32,
    arc_tolerance_mm: f32,
) -> Vec<ExPolygon> {
    let _profile = crate::profile::scope(crate::profile::ScopeId::OFFSET);
    inflate_once(
        polygons,
        delta_mm,
        join,
        f64::from(miter_limit),
        arc_tolerance_mm,
    )
}

/// Offsets open polylines by `delta_mm` millimeters and returns the unioned
/// offset band as [`ExPolygon`]s.
///
/// Mirrors canonical `offset(const Polylines &, float, JoinType, double,
/// EndType)` (`ClipperUtils.cpp`): each polyline is decimated at
/// `0.005 * |delta|` (Clipper1 `ShortestEdgeLength`), offset individually with
/// the requested join type and `EndType::Butt` (canonical `etOpenButt`), and
/// the resulting bands are unioned. Positive deltas expand both sides of the
/// path, as canonical `raw_offset_polyline` does.
pub fn offset_polylines(
    polylines: &[Vec<Point2>],
    delta_mm: f32,
    join: OffsetJoinType,
) -> Vec<ExPolygon> {
    use clipper2_rust::core::FillRule;
    use clipper2_rust::{
        boolean_op_tree_64, ClipType, ClipperOffset, EndType, JoinType, PolyTree64,
    };

    let delta_units = (delta_mm as f64) * slicer_ir::UNITS_PER_MM;
    if polylines.is_empty() || delta_units == 0.0 {
        return Vec::new();
    }
    let shortest = shortest_edge_units(delta_units);
    let shortest_sq = shortest * shortest;
    let join_type = match join {
        OffsetJoinType::Miter => JoinType::Miter,
        OffsetJoinType::Round => JoinType::Round,
        OffsetJoinType::Square => JoinType::Square,
    };

    let mut bands: Vec<Vec<Point64>> = Vec::new();
    for polyline in polylines {
        let Some(first) = polyline.first() else {
            continue;
        };
        let mut contour: Vec<Point64> = Vec::with_capacity(polyline.len());
        contour.push(Point64 {
            x: first.x,
            y: first.y,
        });
        let mut last = *first;
        for point in &polyline[1..] {
            let dx = (point.x - last.x) as f64;
            let dy = (point.y - last.y) as f64;
            let same = if shortest_sq > 0.0 {
                dx * dx + dy * dy < shortest_sq
            } else {
                dx == 0.0 && dy == 0.0
            };
            if same {
                continue;
            }
            contour.push(Point64 {
                x: point.x,
                y: point.y,
            });
            last = *point;
        }
        if contour.len() < 2 {
            continue;
        }
        let mut clip_offset = ClipperOffset::new(0.0, 0.0, false, false);
        clip_offset.add_path(&contour, join_type, EndType::Butt);
        let mut offset_paths = Vec::new();
        clip_offset.execute(delta_units, &mut offset_paths);
        bands.extend(offset_paths);
    }
    if bands.is_empty() {
        return Vec::new();
    }
    let mut tree = PolyTree64::new();
    let no_clip: Vec<Vec<Point64>> = Vec::new();
    boolean_op_tree_64(
        ClipType::Union,
        FillRule::NonZero,
        &bands,
        &no_clip,
        &mut tree,
    );
    expolygons_from_tree_normalized(&tree)
}

/// Offsets open polylines by `delta_mm` with canonical `offset(const
/// Polylines &, …)`'s defaults: `jtSquare` joins and `etOpenButt` ends.
///
/// Port of canonical `offset(const Polyline &polyline, delta, jtSquare,
/// DefaultMiterLimit, etOpenButt)` (`ClipperUtils.cpp`) followed by the union
/// canonical applies to the per-polyline bands. `ExtrusionPath::
/// polygons_covered_by_spacing` (`ExtrusionEntity.cpp`) uses exactly these
/// defaults to build the coverage a fill left behind.
///
/// Square joins in both Clipper1 `jtSquare` and Clipper2 `JoinType::Square`
/// are cut perpendicular to the bisector at distance `delta`; round joins or
/// `EndType::Square` covers would change the covered area, so both are load
/// bearing. The band therefore stops at the endpoints (no cap) and miter
/// joins are not used.
pub fn offset_open_polylines(polylines: &[Vec<Point2>], delta_mm: f64) -> Vec<ExPolygon> {
    offset_polylines(polylines, delta_mm as f32, OffsetJoinType::Square)
}

/// OrcaSlicer `ClipperOffsetShortestEdgeFactor` (`ClipperUtils.hpp`): the
/// pre-offset edge-decimation threshold as a fraction of `|delta|`.
///
/// Canonical applies it in `append_offset_path` (`ClipperUtils.cpp`), which
/// every `ClipperOffset` call in `ClipperUtils` feeds its rings through. The
/// factor is dimensionless, so it transfers unchanged between canonical's
/// 1 nm x 100 grid and PnP's 100 nm grid.
pub const OFFSET_SHORTEST_EDGE_FACTOR: f64 = 0.005;

/// Vertex distance, in grid units, below which `append_offset_path` drops a
/// vertex: `0.005 * |delta|`.
fn shortest_edge_units(delta_units: f64) -> f64 {
    delta_units.abs() * OFFSET_SHORTEST_EDGE_FACTOR
}

/// Signed doubled area of a ring in grid units² (positive = CCW).
///
/// Doubled, because `append_offset_path`'s caller only ever asks whether the
/// area is zero or which sign it has; `i128` keeps the shoelace sum exact for
/// any ring length this pipeline produces.
fn ring_double_area(path: &[Point64]) -> i128 {
    if path.len() < 3 {
        return 0;
    }
    let mut acc: i128 = 0;
    for (a, b) in path.iter().zip(path.iter().cycle().skip(1)) {
        acc += i128::from(a.x) * i128::from(b.y) - i128::from(b.x) * i128::from(a.y);
    }
    acc
}

/// OrcaSlicer `append_offset_path` (`ClipperUtils.cpp`), for closed rings.
///
/// Drops vertices closer than `shortest` to the **last kept** vertex — not
/// merely the previous one, so a run of near-duplicates collapses to a single
/// vertex — after trimming trailing vertices that sit within `shortest` of the
/// first (the wrap-around edge of a closed ring). A ring left with fewer than
/// three vertices is dropped entirely and `false` is returned.
///
/// `shortest == 0` degrades to exact-duplicate comparison, which is canonical's
/// behaviour at a zero offset.
fn append_offset_path(out: &mut Vec<Vec<Point64>>, path: &[Point64], shortest: f64) -> bool {
    let Some(first) = path.first() else {
        return false;
    };
    let mut high = path.len() - 1;
    let shortest2 = shortest * shortest;
    let same = |a: &Point64, b: &Point64| -> bool {
        let dx = (a.x - b.x) as f64;
        let dy = (a.y - b.y) as f64;
        if shortest2 > 0.0 {
            dx * dx + dy * dy < shortest2
        } else {
            dx == 0.0 && dy == 0.0
        }
    };
    while high > 0 && same(&path[high], first) {
        high -= 1;
    }
    let mut dst: Vec<Point64> = Vec::with_capacity(high + 1);
    dst.push(*first);
    let mut last = 0;
    for i in 1..=high {
        if !same(&path[i], &path[last]) {
            dst.push(path[i]);
            last = i;
        }
    }
    if dst.len() < 3 {
        return false;
    }
    out.push(dst);
    true
}

/// Canonical `c2_offset_expolygons`' ring harvest (`ClipperUtils.cpp`): one
/// decimated path per contour, then one per hole, with the degeneracy and
/// winding normalisation canonical applies before `ClipperOffset::AddPaths`.
///
/// A contour that decimates to zero area is kept when `delta_units >= 0` and
/// dropped otherwise (canonical: "a degenerate contour vanishes when shrunk and
/// encloses no hole when grown"); a zero-area **hole** is always dropped. Both
/// are canonical's branches verbatim.
///
/// The winding reversal is inert under [`ExPolygon`]'s invariant (contour CCW,
/// holes CW) — it exists so a caller that violates it converges on canonical's
/// behaviour instead of on Clipper2's grouped-mode guess.
fn offset_paths(polys: &[ExPolygon], delta_units: f64) -> Vec<Vec<Point64>> {
    let shortest = shortest_edge_units(delta_units);
    let mut out: Vec<Vec<Point64>> = Vec::with_capacity(polys.len() * 2);
    for exp in polys {
        let contour = polygon_to_path(&exp.contour);
        let contour_index = out.len();
        if !append_offset_path(&mut out, &contour, shortest) {
            continue;
        }
        let contour_area = ring_double_area(&out[contour_index]);
        if contour_area == 0 {
            if delta_units < 0.0 {
                out.pop();
            }
            continue;
        }
        if contour_area < 0 {
            out[contour_index].reverse();
        }
        for hole in &exp.holes {
            let path = polygon_to_path(hole);
            let hole_index = out.len();
            if append_offset_path(&mut out, &path, shortest) {
                let area = ring_double_area(&out[hole_index]);
                if area == 0 {
                    out.pop();
                } else if area > 0 {
                    out[hole_index].reverse();
                }
            }
        }
    }
    out
}

/// Canonical `c2_offset_closed`'s ring harvest for an already-flat path list —
/// the **second** pass of `offset2_ex`, whose input is pass 1's output and whose
/// threshold is `0.005 * |delta2|` (a different threshold from pass 1's).
///
/// Canonical filters degeneracy and winding in the first pass only, so this
/// stage is decimation alone.
fn offset_paths_flat(paths: &[Vec<Point64>], delta_units: f64) -> Vec<Vec<Point64>> {
    let shortest = shortest_edge_units(delta_units);
    let mut out: Vec<Vec<Point64>> = Vec::with_capacity(paths.len());
    for path in paths {
        append_offset_path(&mut out, path, shortest);
    }
    out
}

/// Single inflate pass with every Clipper2 knob explicit. All offset-shaped
/// wrappers in this module route through here. Uses `ClipperOffset::execute_tree`
/// (rather than the `inflate_paths_64` free function, which only returns a flat
/// path list) so the result's hole/island nesting survives — see
/// [`expolygons_from_tree`].
fn inflate_once(
    polygons: &[ExPolygon],
    delta_mm: f32,
    join: OffsetJoinType,
    miter_limit: f64,
    arc_tolerance_mm: f32,
) -> Vec<ExPolygon> {
    use clipper2_rust::{ClipperOffset, EndType, JoinType, PolyTree64};

    // Convert delta from mm to scaled units (1 unit = 100nm = 10^-4mm)
    let delta_units = (delta_mm as f64) * slicer_ir::UNITS_PER_MM;
    if delta_units == 0.0 {
        // Matches `inflate_paths_64`'s own delta==0.0 short-circuit: an
        // insignificant offset is a no-op, so skip the offset/cleanup pass
        // entirely and hand back the input unchanged (hole structure intact
        // for free, since we never flatten it).
        return polygons.to_vec();
    }

    // Harvest the rings exactly as canonical `c2_offset_expolygons` does:
    // decimate against `0.005 * |delta|`, drop degenerate rings, normalise
    // winding. See [`offset_paths`].
    let paths = offset_paths(polygons, delta_units);
    if paths.is_empty() {
        return Vec::new();
    }

    // Map OffsetJoinType to clipper2_rust JoinType
    let join_type = match join {
        OffsetJoinType::Miter => JoinType::Miter,
        OffsetJoinType::Round => JoinType::Round,
        OffsetJoinType::Square => JoinType::Square,
    };

    let mut clip_offset = ClipperOffset::new(
        miter_limit,
        (arc_tolerance_mm as f64) * slicer_ir::UNITS_PER_MM,
        false,
        false,
    );
    clip_offset.add_paths(&paths, join_type, EndType::Polygon);

    let mut tree = PolyTree64::new();
    clip_offset.execute_tree(delta_units, &mut tree);

    expolygons_from_tree_normalized(&tree)
}

/// Union of all subject ExPolygons with each other (no separate clip set).
///
/// Wraps the existing [`union`] by using an empty clip set so that only
/// subject-vs-subject overlaps are merged.
pub fn union_ex(subject: &[ExPolygon]) -> Vec<ExPolygon> {
    union(subject, &[])
}

/// Pairwise intersection of two ExPolygon sets.
///
/// Wraps the existing [`intersection`].
pub fn intersection_ex(a: &[ExPolygon], b: &[ExPolygon]) -> Vec<ExPolygon> {
    intersection(a, b)
}

/// Difference of two ExPolygon sets.
///
/// Wraps the existing [`difference`].
pub fn difference_ex(subject: &[ExPolygon], clip: &[ExPolygon]) -> Vec<ExPolygon> {
    difference(subject, clip)
}

/// OrcaSlicer's default miter limit for its offset helpers
/// (`ClipperUtils.hpp` `DefaultMiterLimit = 3.`), used by every `offset` /
/// `offset_ex` overload. The plain [`offset`] wrapper keeps Clipper2's default
/// of 2.0 for historical reasons; Orca-parity call sites pass this value
/// explicitly through [`offset_with_miter_limit`].
pub const ORCA_DEFAULT_MITER_LIMIT: f64 = 3.0;

/// Miter limit for the closing/opening morphological helpers — Orca's value
/// for `Miter` joins, so parity call sites match the C++ (see
/// [`ORCA_DEFAULT_MITER_LIMIT`] for the provenance).
const ORCA_MORPH_MITER_LIMIT: f64 = ORCA_DEFAULT_MITER_LIMIT;

/// Arc tolerance (mm) applied to `Round`-join morphological passes — the
/// pre-existing convention in this module. `Miter`/`Square` joins emit no
/// arcs, so they pass 0.
const MORPH_ROUND_ARC_TOLERANCE_MM: f32 = 0.05;

/// One erode/dilate pass of a morphological op, with per-join-type knobs
/// (`Round` keeps the historical 0.05 mm arc tolerance byte-for-byte;
/// `Miter` uses OrcaSlicer's miter limit 3.0).
fn morph_pass(subject: &[ExPolygon], delta_mm: f32, join: OffsetJoinType) -> Vec<ExPolygon> {
    let (miter_limit, arc_tolerance_mm) = match join {
        OffsetJoinType::Round => (2.0, MORPH_ROUND_ARC_TOLERANCE_MM),
        OffsetJoinType::Miter => (ORCA_MORPH_MITER_LIMIT, 0.0),
        OffsetJoinType::Square => (2.0, 0.0),
    };
    inflate_once(subject, delta_mm, join, miter_limit, arc_tolerance_mm)
}

/// Morphological opening: erode then dilate by `distance` (mm).
///
/// Opening removes thin bridges and small protrusions smaller than `distance`.
/// `join` is explicit at every call site: OrcaSlicer's `opening`/`closing`
/// default to `jtMiter` (`ClipperUtils.hpp`), so parity callers pass
/// [`OffsetJoinType::Miter`]; `Round` reproduces this helper's historical
/// hard-coded behaviour bit-for-bit.
pub fn opening(subject: &[ExPolygon], distance: f64, join: OffsetJoinType) -> Vec<ExPolygon> {
    // Marked here, not in `morph_pass`: both passes reach `inflate_once`
    // directly and so bypass `offset`'s mark. See `ScopeId::OPENING`.
    let _scope = crate::profile::scope(crate::profile::ScopeId::OPENING);
    let eroded = morph_pass(subject, -distance as f32, join);
    morph_pass(&eroded, distance as f32, join)
}

/// Morphological closing: dilate then erode by `distance` (mm).
///
/// Closing fills small gaps and holes smaller than `distance`. See
/// [`opening`] for the join-type contract (Miter = OrcaSlicer parity,
/// Round = historical behaviour).
pub fn closing_ex(subject: &[ExPolygon], distance: f64, join: OffsetJoinType) -> Vec<ExPolygon> {
    // Same `morph_pass` bypass as `opening`. See `ScopeId::CLOSING_EX`.
    let _scope = crate::profile::scope(crate::profile::ScopeId::CLOSING_EX);
    let dilated = morph_pass(subject, distance as f32, join);
    morph_pass(&dilated, -distance as f32, join)
}

/// Two-pass offset: apply `delta1_mm` first (negative = erode), then `delta2_mm` (positive = dilate).
///
/// Mirrors OrcaSlicer `ClipperUtils::offset2_ex(input, delta1, delta2, JoinType, miterLimit)`.
/// Argument order (negative-first, positive-second) is a contract: callers must pass deltas
/// in that semantic order.
///
/// `miter_limit` is forwarded to the underlying Clipper2 inflate call.  The existing `offset`
/// wrapper uses a hard-coded miter limit of 2.0; here we accept an explicit value and pass it
/// through by delegating to the low-level `inflate_paths_64` directly for both passes so that
/// the caller-supplied miter limit is respected.
pub fn offset2_ex(
    polys: &[ExPolygon],
    delta1_mm: f64,
    delta2_mm: f64,
    join: OffsetJoinType,
    miter_limit: f64,
) -> Vec<ExPolygon> {
    use clipper2_rust::{ClipperOffset, EndType, JoinType, PolyTree64};

    // Profiling mark: the two-pass clipper2 inflate entry point. It does not go
    // through `offset`, so it needs its own scope. `opening_ex` is not marked —
    // it forwards straight here, and marking it would double-count.
    let _profile = crate::profile::scope(crate::profile::ScopeId::OFFSET2_EX);

    // Pass 1: delta1 (typically negative / erode). Flat paths only — hole
    // nesting is re-derived once, from pass 2's PolyTree below. Clipper2's
    // offset cleanup pass always emits correctly-wound rings regardless of
    // whether the caller captures a tree, so feeding pass 2 with pass 1's
    // flat output is equivalent to feeding it ExPolygons.
    let intermediate = offset2_ex_first_pass(polys, delta1_mm, join, miter_limit);

    if intermediate.is_empty() {
        return Vec::new();
    }

    let join_type = match join {
        OffsetJoinType::Miter => JoinType::Miter,
        OffsetJoinType::Round => JoinType::Round,
        OffsetJoinType::Square => JoinType::Square,
    };

    // Pass 2: delta2 (typically positive / dilate). Capture the PolyTree so
    // the two-pass result's hole/island nesting survives — see
    // [`expolygons_from_tree`]. The intermediate is decimated at pass 2's own
    // threshold, exactly as canonical's `c2_offset2_closed` does.
    let delta2_units = delta2_mm * slicer_ir::UNITS_PER_MM;
    let pass2_paths = offset_paths_flat(&intermediate, delta2_units);
    let mut clip_offset = ClipperOffset::new(miter_limit, 0.0, false, false);
    clip_offset.add_paths(&pass2_paths, join_type, EndType::Polygon);
    let mut tree = PolyTree64::new();
    clip_offset.execute_tree(delta2_units, &mut tree);

    expolygons_from_tree_normalized(&tree)
}

/// Pass 1 of [`offset2_ex`], shared by the two-pass entry point and the
/// emptiness predicate so both observe **byte-identical** erosion output.
///
/// Flat paths only (the caller re-derives nesting from pass 2's tree). The
/// rings are harvested exactly as canonical `c2_offset_expolygons` harvests
/// them — decimated, degenerate rings dropped, winding normalised — and then
/// handed to the same primitive with the same mm→unit delta, join type,
/// `EndType::Polygon`, caller-supplied `miter_limit` and zero arc tolerance.
fn offset2_ex_first_pass(
    polys: &[ExPolygon],
    delta1_mm: f64,
    join: OffsetJoinType,
    miter_limit: f64,
) -> Vec<Vec<Point64>> {
    use clipper2_rust::{inflate_paths_64, EndType, JoinType};

    let join_type = match join {
        OffsetJoinType::Miter => JoinType::Miter,
        OffsetJoinType::Round => JoinType::Round,
        OffsetJoinType::Square => JoinType::Square,
    };
    let delta1_units = delta1_mm * slicer_ir::UNITS_PER_MM;
    let paths1 = offset_paths(polys, delta1_units);
    inflate_paths_64(
        &paths1,
        delta1_units,
        join_type,
        EndType::Polygon,
        miter_limit,
        0.0,
    )
}

/// True when morphological opening by `delta_mm` would produce nothing.
///
/// Exact, not an approximation, for every reachable input. For `delta_mm > 0`
/// the opening is `dilate(erode(X, d), d)`; a positive polygon offset maps
/// `∅ → ∅` and contains its input on non-empty inputs, so
/// `dilate(Y) = ∅ ⟺ Y = ∅`, hence `opening(X, d) = ∅ ⟺ erode(X, d) = ∅` and the
/// single erosion pass decides it. Shares [`offset2_ex`]'s first pass verbatim —
/// the same primitive, not a re-parameterised copy.
///
/// Outside `delta_mm > 0` this delegates to the full two-pass [`opening_ex`]:
///
/// - At `delta_mm == 0`, `inflate_paths_64` short-circuits to a clone, so the
///   "erosion" pass would skip the union cleanup the real second pass still
///   runs, and a degenerate (zero-area) ring can survive the clone yet be
///   dropped by the opening.
/// - At `delta_mm < 0` the two passes have opposite signs, so the second pass
///   can empty a non-empty first pass (a negative offset on a degenerate ring
///   does exactly that).
/// - A non-finite `delta_mm` is not proven either and takes the same
///   behaviour-preserving path.
///
/// `smaller_perimeter_threshold_mm` admits 0.0 (manifest minimum), so the first
/// case is reachable and must stay exact.
#[must_use]
pub fn opening_is_empty(
    polys: &[ExPolygon],
    delta_mm: f64,
    join: OffsetJoinType,
    miter_limit: f64,
) -> bool {
    if polys.is_empty() {
        return true;
    }
    if !(delta_mm > 0.0) {
        // `opening_ex` marks this op itself; do not double-mark the delegate.
        // Covers zero, negative and NaN: the delegate is exactly the previous
        // behaviour, so anything the fast path has not proven stays there.
        return opening_ex(polys, delta_mm, join, miter_limit).is_empty();
    }
    // Marked under the `offset2_ex` umbrella: the op *is* `opening_ex`'s
    // emptiness answer, computed with one pass instead of two.
    let _profile = crate::profile::scope(crate::profile::ScopeId::OFFSET2_EX);
    offset2_ex_first_pass(polys, -delta_mm, join, miter_limit).is_empty()
}

/// Morphological open using configurable join type and miter limit.
///
/// `opening_ex(polys, d, join, miter)` = `offset2_ex(polys, -d, +d, join, miter)`.
/// Removes thin protrusions and bridges smaller than `delta_mm`.
pub fn opening_ex(
    polys: &[ExPolygon],
    delta_mm: f64,
    join: OffsetJoinType,
    miter_limit: f64,
) -> Vec<ExPolygon> {
    offset2_ex(polys, -delta_mm, delta_mm, join, miter_limit)
}

/// Keeps only the single [`ExPolygon`] with the greatest contour area (CCW shoelace area).
///
/// On ties (equal area within float equality), the lower-indexed polygon is kept.
/// If `polys` is empty the call is a no-op.
pub fn keep_largest_contour_only(polys: &mut Vec<ExPolygon>) {
    if polys.is_empty() {
        return;
    }
    let best = polys
        .iter()
        .enumerate()
        .max_by(|(i, a), (j, b)| {
            let area_a = signed_area(&a.contour).abs();
            let area_b = signed_area(&b.contour).abs();
            // On float tie, lower index wins (so compare reversed for max_by)
            area_a
                .partial_cmp(&area_b)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(j.cmp(i)) // higher j loses → lower index is kept
        })
        .map(|(i, _)| i)
        .unwrap_or(0);
    let winner = polys.swap_remove(best);
    polys.clear();
    polys.push(winner);
}

/// Signed area of a polygon ring (contour) using the shoelace formula.
/// Returns a positive value for CCW winding, negative for CW.
fn signed_area(poly: &Polygon) -> f64 {
    signed_area_points(&poly.points)
}

/// Signed area of a point ring using the shoelace formula. Returns a
/// positive value for CCW winding, negative for CW.
///
/// The cross products accumulate in `i128`, not `i64`: the siblings
/// (`is_zero_width_excursion`, `ring_double_area`) already run this arithmetic
/// in `i128` under a `|coordinate| <= 2^30` bound that keeps their LOCAL
/// deltas under `2^63`, but the shoelace sums over the whole ring, so that
/// bound does not carry — a CCW square with corners at `(±2^30, ±2^30)` units
/// sums four `2^61` terms to `2^63`, one past `i64::MAX`. That half-extent is
/// about 107 m at 1 unit = 100 nm, so the trigger is synthetic rather than
/// print-reachable; the width is widened anyway because every guest and SDK
/// caller can reach this utility with coordinates decoded from a
/// user-supplied 3MF. The `f64` return type is unchanged (D1): only the
/// accumulator widens, converting once at the end.
fn signed_area_points(pts: &[Point2]) -> f64 {
    slicer_ir::polygon_measure::signed_area_units2(pts) * 0.5
}

/// Filter out polygons whose contour area is below `min_area`, and remove
/// holes whose area is below `min_hole_area`.  Operates in-place on `polys`.
///
/// Areas are in workspace-unit² (1 unit = 100 nm, so 1 unit² = 10⁻⁸ mm²).
pub fn remove_small_and_small_holes(polys: &mut Vec<ExPolygon>, min_area: f64, min_hole_area: f64) {
    polys.retain(|exp| signed_area(&exp.contour).abs() >= min_area);
    for exp in polys.iter_mut() {
        exp.holes
            .retain(|hole| signed_area(hole).abs() >= min_hole_area);
    }
}

/// Simplify a polygon ring to a Douglas-Peucker tolerance given in millimetres.
///
/// `tolerance_mm > 0.0` runs canonical `Polygon::simplify`: the ring is
/// closed, Douglas-Peucker'd as an open polyline, and the duplicated closing
/// vertex dropped. Zero, negative and `NaN` tolerances take the exact
/// collinear-drop path, which is this function's pre-`INC-06` behaviour.
///
/// The tolerance is converted in `f64` (`f64::from(tolerance_mm) *
/// slicer_ir::UNITS_PER_MM`), never through `mm_to_units`, so a sub-unit
/// tolerance is not quantised onto the integer grid. Rings shorter than
/// three vertices are returned unchanged on both branches.
#[must_use]
pub fn simplify_polygon_mm(polygon: &Polygon, tolerance_mm: f32) -> Polygon {
    if polygon.points.len() < 3 {
        return polygon.clone();
    }
    if tolerance_mm > 0.0 {
        simplify_ring_rdp(polygon, f64::from(tolerance_mm) * slicer_ir::UNITS_PER_MM)
    } else {
        drop_collinear_vertices(polygon)
    }
}

/// Simplify all contours (outer + holes) of each ExPolygon using the
/// Ramer-Douglas-Peucker algorithm with the given `tolerance` (in workspace
/// units). Each ring is closed before simplification — canonical
/// `Polygon::simplify` semantics — through the same [`simplify_ring_rdp`]
/// that the mm-facing [`simplify_polygon_mm`] owner uses. Zero, negative,
/// `NaN` and infinite tolerances take the exact collinear-drop path
/// ([`drop_collinear_vertices`]) instead of squaring to a positive or `NaN`
/// threshold.
pub fn expolygons_simplify(polygons: &[ExPolygon], tolerance: f64) -> Vec<ExPolygon> {
    polygons
        .iter()
        .map(|exp| ExPolygon {
            contour: simplify_polygon(&exp.contour, tolerance),
            holes: exp
                .holes
                .iter()
                .map(|h| simplify_polygon(h, tolerance))
                .collect(),
        })
        .collect()
}

/// Ramer-Douglas-Peucker simplification of a polygon ring (workspace units).
///
/// A negative tolerance must not square to a positive one and a `NaN` or
/// infinite tolerance must not collapse the ring to a single vertex, so every
/// non-positive or non-finite tolerance falls back to the exact collinear
/// drop, matching [`simplify_polygon_mm`]'s non-positive path.
fn simplify_polygon(poly: &Polygon, tolerance: f64) -> Polygon {
    if !tolerance.is_finite() || tolerance <= 0.0 {
        drop_collinear_vertices(poly)
    } else {
        simplify_ring_rdp(poly, tolerance)
    }
}

/// Canonical `Polygon::simplify` ring Douglas-Peucker, in workspace units.
///
/// The ring is closed (the first vertex is appended), Douglas-Peucker'd as an
/// open polyline with an explicit stack — `polygon_ops` is linked into every
/// guest, whose wasm stack is small — and the duplicated closing vertex is
/// dropped. The first and last vertices of the closed polyline are always
/// kept, so the output starts at the input's first vertex and is a
/// subsequence of the input in input order. Distances are clamped
/// point-to-segment projections (matching Slic3r's
/// `MultiPoint::douglas_peucker`), with a point-distance fallback for
/// degenerate segments; every coordinate is cast to `f64` before
/// subtracting, so plate-extreme neighbours cannot overflow an `i64`
/// subtraction.
fn simplify_ring_rdp(ring: &Polygon, tolerance_units: f64) -> Polygon {
    let points = &ring.points;
    if points.len() < 3 {
        return ring.clone();
    }
    let mut closed: Vec<Point2> = points.clone();
    closed.push(points[0]);
    let last = closed.len() - 1;
    let mut keep = vec![false; closed.len()];
    keep[0] = true;
    keep[last] = true;
    let tol_sq = tolerance_units * tolerance_units;

    let mut stack: Vec<(usize, usize)> = vec![(0, last)];
    while let Some((lo, hi)) = stack.pop() {
        if hi <= lo + 1 {
            continue;
        }
        let a = closed[lo];
        let b = closed[hi];
        let ax = a.x as f64;
        let ay = a.y as f64;
        let dx = b.x as f64 - ax;
        let dy = b.y as f64 - ay;
        let seg_len_sq = dx * dx + dy * dy;
        let mut best_idx = lo;
        let mut best_dist_sq = -1.0_f64;
        for (offset, p) in closed[lo + 1..hi].iter().enumerate() {
            let px = p.x as f64 - ax;
            let py = p.y as f64 - ay;
            let dist_sq = if seg_len_sq <= f64::EPSILON {
                px * px + py * py
            } else {
                // Perpendicular distance to the *segment*: the projection is
                // clamped to [0, 1], matching Slic3r's
                // `MultiPoint::douglas_peucker`.
                let t = ((px * dx + py * dy) / seg_len_sq).clamp(0.0, 1.0);
                let ex = px - t * dx;
                let ey = py - t * dy;
                ex * ex + ey * ey
            };
            if dist_sq > best_dist_sq {
                best_dist_sq = dist_sq;
                best_idx = lo + 1 + offset;
            }
        }
        if best_dist_sq > tol_sq {
            keep[best_idx] = true;
            stack.push((lo, best_idx));
            stack.push((best_idx, hi));
        }
    }

    let mut simplified: Vec<Point2> = closed
        .iter()
        .zip(keep)
        .filter_map(|(p, k)| if k { Some(*p) } else { None })
        .collect();
    // Drop the duplicated closing vertex (always present: `keep[last]`).
    simplified.pop();
    Polygon { points: simplified }
}

/// The exact collinear drop: repeat-until-stable removal of every vertex
/// exactly collinear with its two ring neighbours.
///
/// This is the pre-`INC-06` `simplify_polygon` behaviour that
/// [`simplify_polygon_mm`] preserves for zero, negative and `NaN`
/// tolerances. The cross product `(curr - prev) x (next - curr)` is compared
/// overflow-free: coordinate differences are computed in `i128` (so an `i64`
/// span subtraction cannot overflow) and the products are compared as signs
/// plus `u128` magnitudes, whose maximum `(2^64 - 1)^2` still fits in `u128`.
/// A direct `i128` product overflows for full-range `i64` spans.
fn drop_collinear_vertices(ring: &Polygon) -> Polygon {
    fn cross_is_zero(prev: Point2, curr: Point2, next: Point2) -> bool {
        let dx1 = i128::from(curr.x) - i128::from(prev.x);
        let dy1 = i128::from(curr.y) - i128::from(prev.y);
        let dx2 = i128::from(next.x) - i128::from(curr.x);
        let dy2 = i128::from(next.y) - i128::from(curr.y);
        // Cross product of (curr - prev) x (next - curr) is
        // dx1 * dy2 - dy1 * dx2. Compare the two products by sign and
        // unsigned magnitude so no product can overflow.
        let lhs_mag = dx1.unsigned_abs() * dy2.unsigned_abs();
        let rhs_mag = dy1.unsigned_abs() * dx2.unsigned_abs();
        if lhs_mag == 0 || rhs_mag == 0 {
            lhs_mag == rhs_mag
        } else {
            let lhs_negative = (dx1 < 0) ^ (dy2 < 0);
            let rhs_negative = (dy1 < 0) ^ (dx2 < 0);
            lhs_negative == rhs_negative && lhs_mag == rhs_mag
        }
    }

    let mut points = ring.points.clone();
    if points.len() < 3 {
        return Polygon { points };
    }
    let mut changed = true;
    while changed {
        changed = false;
        let n = points.len();
        if n < 3 {
            break;
        }
        let mut keep = vec![true; n];
        for i in 0..n {
            let prev = points[(i + n - 1) % n];
            let curr = points[i];
            let next = points[(i + 1) % n];
            if cross_is_zero(prev, curr, next) {
                keep[i] = false;
                changed = true;
            }
        }
        if changed {
            points = points
                .into_iter()
                .enumerate()
                .filter(|(i, _)| keep[*i])
                .map(|(_, p)| p)
                .collect();
        }
    }
    Polygon { points }
}

/// Andrew's monotone-chain convex hull of `points`, counter-clockwise.
///
/// Duplicate points are collapsed, the rest are sorted lexicographically, and
/// collinear boundary points are dropped, so a square with interior or repeated
/// vertices yields exactly its four corners. Coordinates stay in the caller's
/// integer units (1 unit = 100 nm when the caller projects through
/// `Point2::from_mm`); the cross product runs in `i128` so plate-scale
/// coordinates cannot overflow the `i64` field range.
///
/// A degenerate input — fewer than three distinct points, or an all-collinear
/// set — returns a polygon with fewer than three vertices rather than
/// panicking; callers skip such objects.
///
/// Same algorithm as the guest-side `convex_hull` in
/// `modules/core-modules/tree-support-planner/src/lib.rs`, but that copy takes
/// a `Vec` and returns points; this host version takes a slice and returns a
/// `Polygon`.
pub fn convex_hull(points: &[Point2]) -> Polygon {
    fn cross(o: &Point2, a: &Point2, b: &Point2) -> i128 {
        (a.x as i128 - o.x as i128) * (b.y as i128 - o.y as i128)
            - (a.y as i128 - o.y as i128) * (b.x as i128 - o.x as i128)
    }

    let mut sorted = points.to_vec();
    sorted.sort_by(|a, b| a.x.cmp(&b.x).then(a.y.cmp(&b.y)));
    sorted.dedup();
    if sorted.len() < 3 {
        return Polygon { points: sorted };
    }

    let mut hull: Vec<Point2> = Vec::with_capacity(sorted.len() * 2);
    for point in &sorted {
        while hull.len() >= 2 && cross(&hull[hull.len() - 2], &hull[hull.len() - 1], point) <= 0 {
            hull.pop();
        }
        hull.push(*point);
    }
    let lower_len = hull.len() + 1;
    for point in sorted.iter().rev() {
        while hull.len() >= lower_len
            && cross(&hull[hull.len() - 2], &hull[hull.len() - 1], point) <= 0
        {
            hull.pop();
        }
        hull.push(*point);
    }
    // The first sorted point was pushed at the start of the lower chain and
    // again at the end of the upper chain; drop the closing repeat.
    hull.pop();
    Polygon { points: hull }
}

/// Remove consecutive duplicate (identical) points from `points` in-place.
pub fn remove_duplicates(points: &mut Vec<Point2>) {
    points.dedup();
}

/// Cohen-Sutherland outcodes for line clipping.
const INSIDE: u8 = 0;
const LEFT: u8 = 1;
const RIGHT: u8 = 2;
const BOTTOM: u8 = 4;
const TOP: u8 = 8;

fn outcode(p: Point2, bbox: &BoundingBox2) -> u8 {
    let mut code = INSIDE;
    if p.x < bbox.min.x {
        code |= LEFT;
    } else if p.x > bbox.max.x {
        code |= RIGHT;
    }
    if p.y < bbox.min.y {
        code |= BOTTOM;
    } else if p.y > bbox.max.y {
        code |= TOP;
    }
    code
}

/// Clip a 2D line segment to a bounding box using the Cohen-Sutherland algorithm.
///
/// Returns `Some(Line)` with the clipped endpoints, or `None` if the segment
/// lies entirely outside the bbox.
pub fn clip_line_with_bbox(line: &Line, bbox: &BoundingBox2) -> Option<Line> {
    let mut x0 = line.start.x as f64;
    let mut y0 = line.start.y as f64;
    let mut x1 = line.end.x as f64;
    let mut y1 = line.end.y as f64;

    let mut code0 = outcode(line.start, bbox);
    let mut code1 = outcode(line.end, bbox);

    loop {
        if code0 == 0 && code1 == 0 {
            return Some(Line {
                start: Point2 {
                    x: x0 as i64,
                    y: y0 as i64,
                },
                end: Point2 {
                    x: x1 as i64,
                    y: y1 as i64,
                },
            });
        }
        if code0 & code1 != 0 {
            return None;
        }

        let (x, y, new_code) = if code0 != 0 {
            clip_endpoint(x0, y0, x1, y1, code0, bbox)
        } else {
            clip_endpoint(x1, y1, x0, y0, code1, bbox)
        };

        if code0 != 0 {
            x0 = x;
            y0 = y;
            code0 = new_code;
        } else {
            x1 = x;
            y1 = y;
            code1 = new_code;
        }
    }
}

fn clip_endpoint(
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    code: u8,
    bbox: &BoundingBox2,
) -> (f64, f64, u8) {
    let xmin = bbox.min.x as f64;
    let xmax = bbox.max.x as f64;
    let ymin = bbox.min.y as f64;
    let ymax = bbox.max.y as f64;

    let (mut x, mut y) = (0.0, 0.0);
    if code & TOP != 0 {
        x = x0 + (x1 - x0) * (ymax - y0) / (y1 - y0);
        y = ymax;
    } else if code & BOTTOM != 0 {
        x = x0 + (x1 - x0) * (ymin - y0) / (y1 - y0);
        y = ymin;
    } else if code & RIGHT != 0 {
        y = y0 + (y1 - y0) * (xmax - x0) / (x1 - x0);
        x = xmax;
    } else if code & LEFT != 0 {
        y = y0 + (y1 - y0) * (xmin - x0) / (x1 - x0);
        x = xmin;
    }
    (
        x,
        y,
        outcode(
            Point2 {
                x: x as i64,
                y: y as i64,
            },
            bbox,
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use slicer_ir::{ExPolygon, Point2, Polygon};

    fn make_polygon(pts: &[(i64, i64)]) -> Polygon {
        Polygon {
            points: pts.iter().map(|&(x, y)| Point2 { x, y }).collect(),
        }
    }

    // --- t169: canonical `append_offset_path` --------------------------------
    //
    // These pin the helper's three distinctive rules — the wrap-around trim,
    // comparison against the *last kept* vertex, and the `< 3` drop — each of
    // which is invisible in a square's offset output but not in a pinhole's.

    fn ring(pts: &[(i64, i64)]) -> Vec<Point64> {
        pts.iter()
            .map(|&(x, y)| Point64 { x, y })
            .collect::<Vec<_>>()
    }

    #[test]
    fn append_offset_path_trims_a_wrap_around_near_duplicate() {
        // The trailing vertex sits 1 unit from the first, inside a 50-unit
        // threshold. Canonical trims it with the wrap loop; a port that only
        // deduplicates forward (against the previous vertex) keeps it and
        // returns 5 vertices here.
        let path = ring(&[(0, 0), (1000, 0), (1000, 1000), (0, 1000), (1, 1)]);
        let mut out = Vec::new();
        assert!(append_offset_path(&mut out, &path, 50.0));
        assert_eq!(out[0].len(), 4);
        assert_eq!(out[0][3], Point64 { x: 0, y: 1000 });
    }

    #[test]
    fn append_offset_path_collapses_a_run_against_the_last_kept_vertex() {
        // Four vertices spaced 10 units apart, threshold 50. Because `same`
        // compares against the last *kept* vertex, the whole run collapses to
        // the first one; comparing against the previous vertex alone would keep
        // (0,0), (20,0) and (40,0) and return 6 vertices.
        let path = ring(&[
            (0, 0),
            (10, 0),
            (20, 0),
            (30, 0),
            (40, 0),
            (1000, 0),
            (1000, 1000),
            (0, 1000),
        ]);
        let mut out = Vec::new();
        assert!(append_offset_path(&mut out, &path, 50.0));
        assert_eq!(out[0].len(), 4);
        assert_eq!(out[0][1], Point64 { x: 1000, y: 0 });
    }

    #[test]
    fn append_offset_path_drops_a_ring_left_with_two_vertices() {
        // A 20-unit triangle under a 50-unit threshold collapses to one kept
        // vertex; the ring must be dropped, not handed on degenerate.
        let path = ring(&[(0, 0), (20, 0), (0, 20)]);
        let mut out = Vec::new();
        assert!(!append_offset_path(&mut out, &path, 50.0));
        assert!(out.is_empty());
    }

    #[test]
    fn append_offset_path_keeps_a_ring_that_decimates_to_exactly_three() {
        // The `< 3` boundary: three kept vertices survive.
        let path = ring(&[(0, 0), (10, 0), (1000, 0), (0, 1000)]);
        let mut out = Vec::new();
        assert!(append_offset_path(&mut out, &path, 50.0));
        assert_eq!(out[0].len(), 3);
    }

    #[test]
    fn append_offset_path_compares_exactly_at_a_zero_threshold() {
        // At `shortest == 0` canonical falls back to exact equality: the leading
        // duplicate and the closing repeat are removed, the corners are not.
        let path = ring(&[(0, 0), (0, 0), (1000, 0), (1000, 1000), (0, 1000), (0, 0)]);
        let mut out = Vec::new();
        assert!(append_offset_path(&mut out, &path, 0.0));
        assert_eq!(out[0].len(), 4);
    }

    #[test]
    fn offset_paths_drops_a_degenerate_contour_only_when_eroding() {
        // Canonical keeps a zero-area contour on a non-negative offset ("encloses
        // no hole when grown") and drops it when shrinking; the hole branch always
        // drops. A 4-vertex ring of zero area, plus a zero-area hole.
        let degenerate = ExPolygon {
            contour: make_polygon(&[(0, 0), (100, 0), (0, 0), (100, 0)]),
            holes: vec![make_polygon(&[(10, 0), (20, 0), (10, 0), (20, 0)])],
        };
        let erode = offset_paths(std::slice::from_ref(&degenerate), -10_000.0);
        assert!(
            erode.is_empty(),
            "a zero-area contour must vanish when shrunk, and its zero-area hole always"
        );
        let grow = offset_paths(std::slice::from_ref(&degenerate), 10_000.0);
        assert_eq!(
            grow.len(),
            1,
            "a zero-area contour survives a non-negative offset; its hole does not"
        );
    }

    #[test]
    fn prepared_polyline_clip_universe_matches_pre_hoist_reference() {
        // Recorded BEFORE extraction, not recomputed by either new entry point.
        // Pins flatten order, winding, hole inclusion and every inflated vertex.
        let reference: serde_json::Value = serde_json::from_str(include_str!(
            "../tests/fixtures/clip_polylines_prepared_reference.json"
        ))
        .unwrap();
        let cases = reference["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 5);
        for case in cases {
            let clip: Vec<ExPolygon> = serde_json::from_value(case["clip"].clone()).unwrap();
            let coords = |paths: &[Vec<Point64>]| {
                paths
                    .iter()
                    .map(|path| path.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>())
                    .collect::<Vec<_>>()
            };
            let raw: Vec<Vec<Point64>> = clip.iter().flat_map(expolygon_to_paths).collect();
            assert_eq!(
                serde_json::json!(coords(&raw)),
                case["raw_paths"],
                "raw {}",
                case["name"]
            );
            let prepared = PreparedPolylineClip::new(&clip);
            assert_eq!(
                serde_json::json!(coords(&prepared.clip_paths)),
                case["inflated_paths"],
                "inflated {}",
                case["name"]
            );
        }
    }

    fn make_expoly(contour: &[(i64, i64)], holes: &[&[(i64, i64)]]) -> ExPolygon {
        ExPolygon {
            contour: make_polygon(contour),
            holes: holes.iter().map(|h| make_polygon(h)).collect(),
        }
    }

    fn square_10() -> ExPolygon {
        make_expoly(&[(0, 0), (10, 0), (10, 10), (0, 10)], &[])
    }

    fn square_10_offset(dx: i64, dy: i64) -> ExPolygon {
        make_expoly(
            &[(dx, dy), (10 + dx, dy), (10 + dx, 10 + dy), (dx, 10 + dy)],
            &[],
        )
    }

    #[test]
    fn validate_polygon_simplicity_accepts_simple_square() {
        let square = square_10();
        assert!(validate_polygon_simplicity(&square).is_ok());
    }

    #[test]
    fn validate_polygon_simplicity_rejects_bowtie() {
        let bowtie = make_expoly(&[(0, 0), (10, 10), (10, 0), (0, 10)], &[]);
        let result = validate_polygon_simplicity(&bowtie);
        assert!(result.is_err());
        let err = result.unwrap_err();
        assert!(
            err.contour_indices.contains(&0),
            "outer contour (index 0) must be flagged"
        );
    }

    #[test]
    fn union_ex_merges_overlapping_squares() {
        let a = square_10();
        let b = square_10_offset(5, 0);
        let result = union_ex(&[a, b]);
        assert!(!result.is_empty());
    }

    /// Regression: `clip_polygons`/`union_ex` used to convert every Clipper
    /// result path into an independent solid `ExPolygon` (`holes: Vec::new()`
    /// unconditionally), discarding hole nesting entirely — see this file's
    /// pre-fix history. An outer CCW ring + a strictly-nested CW ring, passed
    /// as two flat "solid" `ExPolygon`s (exactly how a polygon-with-hole is
    /// represented as flat Clipper paths), must union under `FillRule::NonZero`
    /// into ONE `ExPolygon` with ONE hole, not two solid islands.
    #[test]
    fn union_ex_reconstructs_hole_from_opposite_wound_rings() {
        let outer = make_expoly(&[(0, 0), (10, 0), (10, 10), (0, 10)], &[]); // CCW
        let inner = make_expoly(&[(3, 3), (3, 7), (7, 7), (7, 3)], &[]); // CW
        let result = union_ex(&[outer, inner]);
        assert_eq!(
            result.len(),
            1,
            "must merge into a single ExPolygon, not two solid islands"
        );
        assert_eq!(
            result[0].holes.len(),
            1,
            "the CW inner ring must reconstruct as a hole, not a second solid contour"
        );
    }

    /// Regression for the `apply_slice_closing_radius` bug (handoff gap 1):
    /// `offset`'s underlying `inflate_once` used to flatten every result path
    /// into an independent solid `ExPolygon`, so the OrcaSlicer
    /// inflate-then-deflate `slice_closing_radius` round trip silently turned
    /// any hole into a second solid contour. The hole here (0.8mm) is much
    /// larger than 2x the closing radius (0.1mm), so it must survive both
    /// dimensionally (not closed) and hierarchically (still nested as a hole).
    #[test]
    fn offset_erodes_hole_open_correctly_when_shrinking_solid() {
        let annulus = make_expoly(
            &[(0, 0), (20000, 0), (20000, 20000), (0, 20000)],
            &[&[(6000, 6000), (6000, 14000), (14000, 14000), (14000, 6000)]],
        );
        // Erode (shrink solid) by 0.1mm — outer contour shrinks inward, hole grows.
        let result = offset(&[annulus], -0.1, OffsetJoinType::Miter, 0.0);
        assert_eq!(
            result.len(),
            1,
            "erosion must stay a single ExPolygon with its hole, not split (got {result:?})"
        );
        assert_eq!(
            result[0].holes.len(),
            1,
            "hole must survive erosion (grown, not vanished/flattened)"
        );
    }

    #[test]
    fn offset_iterative_erosion_mimics_emit_walls_loop() {
        // Mirrors classic-perimeters emit_walls's iterative inset loop: i=0 by
        // -0.2mm, i=1 by -0.4mm, i>=2 by -0.4mm each, feeding each result into
        // the next. 1 unit = 100nm, so 10_000 units = 1mm: outer 20mm square
        // (0,0)-(200000,200000), 8mm hole (60000,60000)-(140000,140000) — a
        // 6mm gap each side, matching perimeter_parity.rs's real
        // `annulus_frame_mesh` fixture dimensions. Plenty of room for 6
        // iterations (~2.4mm total consumed of a 6mm gap).
        let annulus = make_expoly(
            &[(0, 0), (200000, 0), (200000, 200000), (0, 200000)],
            &[&[
                (60000, 60000),
                (60000, 140000),
                (140000, 140000),
                (140000, 60000),
            ]],
        );
        let mut current = vec![annulus];
        let deltas = [-0.2, -0.4, -0.4, -0.4, -0.4, -0.4];
        for (i, &delta) in deltas.iter().enumerate() {
            let next = offset(&current, delta, OffsetJoinType::Miter, 0.0125);
            assert!(!next.is_empty(), "iteration {i}: offset produced no output");
            assert_eq!(
                next.len(),
                1,
                "iteration {i}: must stay a single ExPolygon, not split into solid islands"
            );
            assert_eq!(
                next[0].holes.len(),
                1,
                "iteration {i}: hole must survive this erosion step"
            );
            current = next;
        }
    }

    #[test]
    fn slice_closing_radius_round_trip_on_real_annulus_dimensions() {
        // Exact production scenario: `apply_slice_closing_radius` (Round join,
        // r=0.049mm, the ResolvedConfig default) applied to the same
        // dimensions as perimeter_parity.rs's `annulus_frame_mesh` fixture
        // (20mm outer, 6-14mm hole).
        let annulus = make_expoly(
            &[(0, 0), (200000, 0), (200000, 200000), (0, 200000)],
            &[&[
                (60000, 60000),
                (60000, 140000),
                (140000, 140000),
                (140000, 60000),
            ]],
        );
        let r = 0.049;
        let inflated = offset(&[annulus], r, OffsetJoinType::Round, 0.0);
        let result = offset(&inflated, -r, OffsetJoinType::Round, 0.0);
        assert_eq!(result.len(), 1, "must stay a single ExPolygon");
        assert_eq!(result[0].holes.len(), 1, "hole must survive the round trip");
    }

    // KEEP-review (core-cross): core offset counterpart oracle — hole nesting survives the inflate_once tree path; independent of the SDK thin wrapper.
    #[test]
    fn offset_round_trip_preserves_hole_nesting() {
        // 2mm outer square (0,0)-(20000,20000), CCW; 0.8mm hole
        // (6000,6000)-(14000,14000), CW.
        let annulus = make_expoly(
            &[(0, 0), (20000, 0), (20000, 20000), (0, 20000)],
            &[&[(6000, 6000), (6000, 14000), (14000, 14000), (14000, 6000)]],
        );
        let inflated = offset(&[annulus], 0.1, OffsetJoinType::Round, 0.0);
        let result = offset(&inflated, -0.1, OffsetJoinType::Round, 0.0);
        assert_eq!(
            result.len(),
            1,
            "must stay a single ExPolygon, not split into two solid islands"
        );
        assert_eq!(
            result[0].holes.len(),
            1,
            "the 0.8mm hole must survive the closing-radius round trip as a hole"
        );
    }

    #[test]
    fn intersection_ex_returns_overlap() {
        let a = square_10();
        let b = square_10_offset(5, 0);
        let result = intersection_ex(&[a], &[b]);
        assert!(!result.is_empty());
    }

    #[test]
    fn difference_ex_removes_overlap() {
        let a = square_10();
        let b = square_10_offset(5, 0);
        let result = difference_ex(&[a], &[b]);
        assert!(!result.is_empty());
    }

    #[test]
    fn opening_erodes_then_dilates() {
        // 20000 units = 2mm per side; erode/dilate by 0.1mm (1000 units)
        let sq = make_expoly(&[(0, 0), (20000, 0), (20000, 20000), (0, 20000)], &[]);
        let result = opening(&[sq], 0.1, OffsetJoinType::Miter);
        assert!(!result.is_empty());
    }

    #[test]
    fn closing_ex_dilates_then_erodes() {
        let sq = make_expoly(&[(0, 0), (20000, 0), (20000, 20000), (0, 20000)], &[]);
        let result = closing_ex(&[sq], 0.1, OffsetJoinType::Miter);
        assert!(!result.is_empty());
    }

    /// The `Round` join reproduces the helpers' historical hard-coded
    /// behaviour: on a sharp-cornered square it tessellates corner arcs,
    /// so it must emit strictly more vertices than the `Miter` join, which
    /// adds at most one point per corner.
    #[test]
    fn closing_ex_round_join_is_the_arc_tessellating_legacy_path() {
        let sq = make_expoly(&[(0, 0), (20000, 0), (20000, 20000), (0, 20000)], &[]);
        let round_pts: usize = closing_ex(std::slice::from_ref(&sq), 0.5, OffsetJoinType::Round)
            .iter()
            .map(|e| e.contour.points.len())
            .sum();
        let miter_pts: usize = closing_ex(&[sq], 0.5, OffsetJoinType::Miter)
            .iter()
            .map(|e| e.contour.points.len())
            .sum();
        assert!(
            round_pts > miter_pts,
            "Round closing should tessellate corner arcs (round={round_pts}, miter={miter_pts})"
        );
    }

    #[test]
    fn remove_small_removes_tiny_polygon() {
        let big = square_10();
        let tiny = make_expoly(&[(0, 0), (1, 0), (1, 1), (0, 1)], &[]);
        let mut polys = vec![big, tiny];
        // min_area = 50; tiny has area 1, big has area 100
        remove_small_and_small_holes(&mut polys, 50.0, 0.0);
        assert_eq!(polys.len(), 1);
    }

    #[test]
    fn remove_small_removes_small_holes() {
        let outer = make_polygon(&[(0, 0), (100, 0), (100, 100), (0, 100)]);
        let hole = make_polygon(&[(10, 10), (11, 10), (11, 11), (10, 11)]); // area = 1
        let mut polys = vec![ExPolygon {
            contour: outer,
            holes: vec![hole],
        }];
        remove_small_and_small_holes(&mut polys, 0.0, 50.0);
        assert!(polys[0].holes.is_empty(), "small hole should be removed");
    }

    // KEEP-review (core-cross): core RDP simplify counterpart — since packet 12 step 1 it shares the canonical ring-closing DP with simplify_polygon_mm instead of carrying a distinct copy.
    #[test]
    fn expolygons_simplify_preserves_square() {
        let sq = square_10();
        let result = expolygons_simplify(&[sq], 0.1);
        assert_eq!(result.len(), 1);
        // A square has 4 corners; RDP should keep all of them at tolerance 0.1
        assert!(result[0].contour.points.len() >= 4);
    }

    // --- packet 12 (INC-06): simplify_polygon_mm ------------------------------
    //
    // Failing-first tests for the shared mm-facing simplify owner. Every
    // expected point list is derived from the canonical ring-closing
    // Douglas-Peucker (close the ring, DP it as an open polyline with the
    // projection clamped to the segment, drop the duplicated closing vertex)
    // and from the pre-packet exact collinear drop — never from the
    // implementation under test.

    /// The AC-1 ring: a 100000-unit square with a 200-unit (0.02 mm) bump
    /// above the midpoint of its bottom edge.
    fn bump_ring() -> Polygon {
        make_polygon(&[
            (0, 0),
            (50_000, 200),
            (100_000, 0),
            (100_000, 100_000),
            (0, 100_000),
        ])
    }

    #[test]
    fn simplify_polygon_mm_drops_a_bump_within_tolerance() {
        let ring = bump_ring();
        // 0.05 mm = 500 units: the 200-unit bump is inside the tolerance and
        // is retired; the four corners survive in input order.
        assert_eq!(
            simplify_polygon_mm(&ring, 0.05).points,
            make_polygon(&[(0, 0), (100_000, 0), (100_000, 100_000), (0, 100_000)]).points
        );
        // 0.001 mm = 10 units: the bump is far outside the tolerance, so all
        // five input vertices survive in input order.
        assert_eq!(
            simplify_polygon_mm(&ring, 0.001).points,
            make_polygon(&[
                (0, 0),
                (50_000, 200),
                (100_000, 0),
                (100_000, 100_000),
                (0, 100_000),
            ])
            .points
        );
    }

    #[test]
    fn simplify_polygon_mm_non_positive_tolerance_is_the_collinear_drop() {
        // The only removable vertex of this ring is exactly collinear.
        let ring = make_polygon(&[
            (0, 0),
            (50_000, 0),
            (100_000, 0),
            (100_000, 100_000),
            (0, 100_000),
        ]);
        let expected = make_polygon(&[(0, 0), (100_000, 0), (100_000, 100_000), (0, 100_000)]);
        let at_zero = simplify_polygon_mm(&ring, 0.0);
        let at_negative = simplify_polygon_mm(&ring, -1.0);
        let at_nan = simplify_polygon_mm(&ring, f32::NAN);
        assert_eq!(at_zero.points, expected.points);
        assert_eq!(at_negative.points, expected.points);
        assert_eq!(at_nan.points, expected.points);
        // The three non-positive spellings agree with one another.
        assert_eq!(at_zero.points, at_negative.points);
        assert_eq!(at_zero.points, at_nan.points);

        // A non-collinear 900-unit (0.09 mm) bump: the exact collinear drop
        // keeps it at 0.0, and a 0.2 mm (2000-unit) tolerance retires it.
        let bump = make_polygon(&[
            (0, 0),
            (50_000, 900),
            (100_000, 0),
            (100_000, 100_000),
            (0, 100_000),
        ]);
        assert_eq!(simplify_polygon_mm(&bump, 0.0).points, bump.points);
        assert_eq!(
            simplify_polygon_mm(&bump, 0.2).points,
            make_polygon(&[(0, 0), (100_000, 0), (100_000, 100_000), (0, 100_000)]).points
        );
    }

    #[test]
    fn simplify_polygon_mm_sub_unit_tolerance_is_not_quantised() {
        // One interior vertex exactly 1 unit (0.0001 mm) off the bottom-edge
        // chord between its neighbours.
        let ring = make_polygon(&[
            (0, 0),
            (50_000, 1),
            (100_000, 0),
            (100_000, 100_000),
            (0, 100_000),
        ]);
        // 0.00005 mm = 0.5 units: 1.0 > 0.5, so the vertex survives. A
        // mm_to_units-based conversion rounds 0.5 up to a whole unit and
        // drops it, failing this half.
        assert_eq!(
            simplify_polygon_mm(&ring, 0.00005).points,
            make_polygon(&[
                (0, 0),
                (50_000, 1),
                (100_000, 0),
                (100_000, 100_000),
                (0, 100_000),
            ])
            .points
        );
        // 0.0002 mm = 2 units: 1.0 < 2.0, so the vertex is retired.
        assert_eq!(
            simplify_polygon_mm(&ring, 0.0002).points,
            make_polygon(&[(0, 0), (100_000, 0), (100_000, 100_000), (0, 100_000)]).points
        );
    }

    #[test]
    fn simplify_polygon_mm_preserves_the_start_vertex_and_input_order() {
        // A 12-vertex ring: a 100000-unit square whose edges carry eight
        // interior vertices — some exactly collinear, some perturbed by less
        // than the 0.1 mm (1000-unit) tolerance.
        let ring = make_polygon(&[
            (0, 0),
            (20_000, 400),
            (40_000, 0),
            (60_000, -300),
            (80_000, 0),
            (100_000, 0),
            (100_000, 50_000),
            (100_000, 100_000),
            (50_000, 100_000),
            (0, 100_000),
            (0, 60_000),
            (0, 20_000),
        ]);
        let simplified = simplify_polygon_mm(&ring, 0.1);
        // Literal expectation: all eight interior vertices are inside the
        // tolerance, so the four corners survive (8 >= 3 removed).
        assert_eq!(
            simplified.points,
            make_polygon(&[(0, 0), (100_000, 0), (100_000, 100_000), (0, 100_000)]).points
        );
        // The start vertex is preserved.
        assert_eq!(simplified.points[0], ring.points[0]);
        // The output is a subsequence of the input: every output vertex is
        // found at a strictly later input index than the previous one.
        let mut cursor = 0usize;
        for p in &simplified.points {
            let Some(offset) = ring.points[cursor..].iter().position(|q| q == p) else {
                panic!("output vertex {p:?} is not a subsequence member of the input");
            };
            cursor += offset + 1;
        }
        // No repeated point in the output.
        for (i, p) in simplified.points.iter().enumerate() {
            for q in &simplified.points[i + 1..] {
                assert_ne!(p, q, "output must not repeat the point {p:?}");
            }
        }
        // The ExPolygon fan-out yields the same point list as the singular
        // entry point on the same contour and the same epsilon.
        let expolygon = ExPolygon {
            contour: ring.clone(),
            holes: Vec::new(),
        };
        let tolerance_units = f64::from(0.1f32) * slicer_ir::UNITS_PER_MM;
        let via_expolygons = expolygons_simplify(&[expolygon], tolerance_units);
        assert_eq!(via_expolygons.len(), 1);
        assert_eq!(via_expolygons[0].contour.points, simplified.points);
    }

    #[test]
    fn simplify_polygon_mm_extreme_tolerances_never_grow_the_ring() {
        let ring = bump_ring();
        let input_len = ring.points.len();
        let all_five = make_polygon(&[
            (0, 0),
            (50_000, 200),
            (100_000, 0),
            (100_000, 100_000),
            (0, 100_000),
        ]);

        // +inf takes the RDP branch (`inf > 0.0`) with an infinite epsilon:
        // no vertex is further than infinity, so the ring collapses to its
        // start vertex — no panic, no growth.
        let at_infinity = simplify_polygon_mm(&ring, f32::INFINITY);
        assert_eq!(at_infinity.points, vec![Point2 { x: 0, y: 0 }]);
        assert!(at_infinity.points.len() <= input_len);

        // f32::MAX: a finite epsilon of ~3.4e42 units, still far beyond every
        // chord distance in this ring.
        let at_max = simplify_polygon_mm(&ring, f32::MAX);
        assert_eq!(at_max.points, vec![Point2 { x: 0, y: 0 }]);
        assert!(at_max.points.len() <= input_len);

        // 1.0e30: same collapse.
        let at_huge = simplify_polygon_mm(&ring, 1.0e30);
        assert_eq!(at_huge.points, vec![Point2 { x: 0, y: 0 }]);
        assert!(at_huge.points.len() <= input_len);

        // Zero, negative zero, NaN, -inf and f32::MIN all fail `> 0.0` and
        // take the exact collinear drop, which keeps all five vertices of
        // this ring (none is collinear).
        for tolerance in [0.0f32, -0.0, f32::NAN, f32::NEG_INFINITY, f32::MIN] {
            let out = simplify_polygon_mm(&ring, tolerance);
            assert_eq!(
                out.points, all_five.points,
                "tolerance {tolerance:?} must take the exact collinear drop"
            );
            assert!(out.points.len() <= input_len);
        }

        // f32::MIN_POSITIVE is > 0.0, so it takes the RDP branch with an
        // epsilon far below one unit: no vertex is within it and all five
        // survive.
        let at_tiny = simplify_polygon_mm(&ring, f32::MIN_POSITIVE);
        assert_eq!(at_tiny.points, all_five.points);
        assert!(at_tiny.points.len() <= input_len);
    }

    #[test]
    fn simplify_polygon_mm_degenerate_and_extreme_inputs() {
        // Rings shorter than three vertices are returned unchanged on both
        // branches.
        let empty = make_polygon(&[]);
        assert_eq!(
            simplify_polygon_mm(&empty, 0.0).points,
            Vec::<Point2>::new()
        );
        assert_eq!(
            simplify_polygon_mm(&empty, 0.2).points,
            Vec::<Point2>::new()
        );

        let one = make_polygon(&[(5, 5)]);
        assert_eq!(simplify_polygon_mm(&one, 0.0).points, one.points);
        assert_eq!(simplify_polygon_mm(&one, 0.2).points, one.points);

        let two = make_polygon(&[(0, 0), (10, 0)]);
        assert_eq!(simplify_polygon_mm(&two, 0.0).points, two.points);
        assert_eq!(simplify_polygon_mm(&two, 0.2).points, two.points);

        // A plain triangle: no vertex is collinear, so the collinear drop
        // keeps all three; at 0.2 mm (2000 units) every vertex is within
        // tolerance of the degenerate start segment and the ring collapses
        // to its start vertex.
        let triangle = make_polygon(&[(0, 0), (10, 0), (0, 10)]);
        assert_eq!(simplify_polygon_mm(&triangle, 0.0).points, triangle.points);
        assert_eq!(
            simplify_polygon_mm(&triangle, 0.2).points,
            vec![Point2 { x: 0, y: 0 }]
        );

        // A ring of identical points: every cross product is zero, so the
        // collinear drop retires every vertex; the RDP branch collapses to
        // the start vertex. Neither panics.
        let identical = make_polygon(&[(7, 7), (7, 7), (7, 7), (7, 7)]);
        assert_eq!(
            simplify_polygon_mm(&identical, 0.0).points,
            Vec::<Point2>::new()
        );
        assert_eq!(
            simplify_polygon_mm(&identical, 0.2).points,
            vec![Point2 { x: 7, y: 7 }]
        );

        // Plate-extreme neighbours. The spans (i64::MAX - i64::MIN) overflow
        // an i64 subtraction, so this ring panics any implementation that
        // subtracts before casting; every cross-product term fits in i128
        // because each is the span times at most 2^63.
        let extreme = make_polygon(&[(i64::MAX, 0), (i64::MIN, 0), (0, i64::MIN)]);
        // None of the three vertices is collinear, so the exact collinear
        // drop returns the input unchanged.
        assert_eq!(simplify_polygon_mm(&extreme, 0.0).points, extreme.points);
        // The RDP branch measures distances in f64 after casting: every
        // vertex is astronomically far outside the 2000-unit tolerance, so
        // all three survive.
        assert_eq!(simplify_polygon_mm(&extreme, 0.2).points, extreme.points);
    }

    /// Packet 12 follow-up: full-range `i64` spans must not overflow the
    /// collinear cross-product test. `(i64::MAX - i64::MIN)^2` exceeds
    /// `i128::MAX`, so the sign + `u128`-magnitude comparison is what keeps
    /// these rings exact without panicking.
    #[test]
    fn drop_collinear_vertices_handles_full_range_i64_spans() {
        let non_collinear = make_polygon(&[
            (i64::MIN, i64::MIN),
            (i64::MAX, i64::MIN),
            (i64::MAX, i64::MAX),
        ]);
        assert_eq!(
            simplify_polygon_mm(&non_collinear, 0.0).points,
            non_collinear.points,
            "a full-range right triangle has no collinear vertex"
        );

        // (0, 0) is the exact midpoint of the diagonal from (i64::MIN,
        // i64::MIN) to (i64::MAX, i64::MAX), so only it is dropped.
        let with_collinear = make_polygon(&[
            (i64::MIN, i64::MIN),
            (0, 0),
            (i64::MAX, i64::MAX),
            (i64::MIN, i64::MAX),
        ]);
        let expected = make_polygon(&[
            (i64::MIN, i64::MIN),
            (i64::MAX, i64::MAX),
            (i64::MIN, i64::MAX),
        ]);
        assert_eq!(
            simplify_polygon_mm(&with_collinear, 0.0).points,
            expected.points,
            "only the exact diagonal midpoint (0, 0) is collinear"
        );
    }

    /// Packet 12 follow-up: `expolygons_simplify` must not square a negative
    /// tolerance into a positive one, and must not collapse a ring to one
    /// vertex on a `NaN` or infinite tolerance.
    #[test]
    fn expolygons_simplify_non_positive_or_non_finite_tolerance_is_the_collinear_drop() {
        let ring = bump_ring();
        let expected = ring.points.clone();
        let exp = ExPolygon {
            contour: ring,
            holes: vec![],
        };
        for tolerance in [-500.0, 0.0, f64::NAN, f64::NEG_INFINITY, f64::INFINITY] {
            let out = expolygons_simplify(&[exp.clone()], tolerance);
            assert_eq!(
                out[0].contour.points, expected,
                "tolerance {tolerance:?} must take the exact collinear drop (no vertex of this ring is collinear)"
            );
        }
        // Positive tolerances still run RDP: the 200-unit bump survives 0.1
        // units and is retired at 500 units.
        assert_eq!(
            expolygons_simplify(&[exp.clone()], 0.1)[0].contour.points,
            expected
        );
        let smoothed = expolygons_simplify(&[exp], 500.0);
        assert_eq!(
            smoothed[0].contour.points,
            make_polygon(&[(0, 0), (100_000, 0), (100_000, 100_000), (0, 100_000)]).points
        );
    }

    #[test]
    fn simplify_polygon_mm_never_invents_a_vertex() {
        // A fixed table of six rings — bump, collinear vertex, densified
        // square, plain square, jagged outline, identical points.
        let rings: [Polygon; 6] = [
            bump_ring(),
            make_polygon(&[
                (0, 0),
                (50_000, 0),
                (100_000, 0),
                (100_000, 100_000),
                (0, 100_000),
            ]),
            make_polygon(&[
                (0, 0),
                (20_000, 400),
                (40_000, 0),
                (60_000, -300),
                (80_000, 0),
                (100_000, 0),
                (100_000, 50_000),
                (100_000, 100_000),
                (50_000, 100_000),
                (0, 100_000),
                (0, 60_000),
                (0, 20_000),
            ]),
            make_polygon(&[(0, 0), (10_000, 0), (10_000, 10_000), (0, 10_000)]),
            make_polygon(&[
                (0, 0),
                (30_000, 1_000),
                (60_000, -2_000),
                (90_000, 500),
                (100_000, 100_000),
                (0, 100_000),
            ]),
            make_polygon(&[(7, 7), (7, 7), (7, 7), (7, 7)]),
        ];
        for (ring_index, ring) in rings.iter().enumerate() {
            for tolerance in [0.00005f32, 0.05, 0.2] {
                let out = simplify_polygon_mm(ring, tolerance);
                assert!(
                    !out.points.is_empty(),
                    "ring {ring_index} at {tolerance:?}: positive-branch output must be nonempty"
                );
                // Set membership: every output vertex is present in the input.
                for p in &out.points {
                    assert!(
                        ring.points.contains(p),
                        "ring {ring_index} at {tolerance:?}: output vertex {p:?} is not present in the input"
                    );
                }
                // Monotonic index: the output preserves input order.
                let mut cursor = 0usize;
                for p in &out.points {
                    let Some(offset) = ring.points[cursor..].iter().position(|q| q == p) else {
                        panic!(
                            "ring {ring_index} at {tolerance:?}: output vertex {p:?} breaks input order"
                        );
                    };
                    cursor += offset + 1;
                }
            }
        }
    }

    #[test]
    fn remove_duplicates_collapses_runs() {
        let mut pts = vec![
            Point2 { x: 0, y: 0 },
            Point2 { x: 0, y: 0 },
            Point2 { x: 1, y: 1 },
            Point2 { x: 1, y: 1 },
            Point2 { x: 1, y: 1 },
            Point2 { x: 2, y: 2 },
        ];
        remove_duplicates(&mut pts);
        assert_eq!(pts.len(), 3);
        assert_eq!(pts[0], Point2 { x: 0, y: 0 });
        assert_eq!(pts[1], Point2 { x: 1, y: 1 });
        assert_eq!(pts[2], Point2 { x: 2, y: 2 });
    }

    #[test]
    fn clip_line_with_bbox_fully_inside() {
        let bbox = BoundingBox2 {
            min: Point2 { x: 0, y: 0 },
            max: Point2 { x: 100, y: 100 },
        };
        let line = Line {
            start: Point2 { x: 10, y: 10 },
            end: Point2 { x: 50, y: 50 },
        };
        let result = clip_line_with_bbox(&line, &bbox);
        assert!(result.is_some());
        let clipped = result.unwrap();
        assert_eq!(clipped.start, line.start);
        assert_eq!(clipped.end, line.end);
    }

    #[test]
    fn clip_line_with_bbox_fully_outside() {
        let bbox = BoundingBox2 {
            min: Point2 { x: 0, y: 0 },
            max: Point2 { x: 100, y: 100 },
        };
        let line = Line {
            start: Point2 { x: 200, y: 200 },
            end: Point2 { x: 300, y: 300 },
        };
        assert!(clip_line_with_bbox(&line, &bbox).is_none());
    }

    #[test]
    fn clip_line_with_bbox_partial_clip() {
        let bbox = BoundingBox2 {
            min: Point2 { x: 0, y: 0 },
            max: Point2 { x: 100, y: 100 },
        };
        let line = Line {
            start: Point2 { x: -50, y: 50 },
            end: Point2 { x: 150, y: 50 },
        };
        let result = clip_line_with_bbox(&line, &bbox);
        assert!(result.is_some());
        let clipped = result.unwrap();
        assert_eq!(clipped.start.x, 0);
        assert_eq!(clipped.end.x, 100);
    }

    // --- convex_hull ---------------------------------------------------------

    /// Twice the signed area; positive means counter-clockwise.
    fn signed_area_twice(points: &[Point2]) -> i128 {
        let mut sum = 0i128;
        for i in 0..points.len() {
            let a = points[i];
            let b = points[(i + 1) % points.len()];
            sum += a.x as i128 * b.y as i128 - b.x as i128 * a.y as i128;
        }
        sum
    }

    #[test]
    fn convex_hull_strips_interior_and_duplicate_points_from_a_square() {
        // Interior (50, 50) and repeated corners must not reach the hull; the
        // four exact corners come out in CCW order starting at the lexicographic
        // minimum.
        let hull = convex_hull(&[
            Point2 { x: 0, y: 0 },
            Point2 { x: 100, y: 0 },
            Point2 { x: 50, y: 50 },
            Point2 { x: 100, y: 100 },
            Point2 { x: 100, y: 0 },
            Point2 { x: 0, y: 100 },
            Point2 { x: 0, y: 0 },
            Point2 { x: 0, y: 100 },
        ]);
        assert_eq!(
            hull.points,
            vec![
                Point2 { x: 0, y: 0 },
                Point2 { x: 100, y: 0 },
                Point2 { x: 100, y: 100 },
                Point2 { x: 0, y: 100 },
            ]
        );
        assert!(signed_area_twice(&hull.points) > 0, "hull must be CCW");
    }

    #[test]
    fn convex_hull_reversing_the_input_order_yields_the_same_hull() {
        let forward = convex_hull(&[
            Point2 { x: 0, y: 0 },
            Point2 { x: 100, y: 0 },
            Point2 { x: 100, y: 100 },
            Point2 { x: 0, y: 100 },
        ]);
        let reversed = convex_hull(&[
            Point2 { x: 0, y: 100 },
            Point2 { x: 100, y: 100 },
            Point2 { x: 100, y: 0 },
            Point2 { x: 0, y: 0 },
        ]);
        assert_eq!(reversed.points, forward.points);
        assert_eq!(reversed.points.len(), 4);
    }

    #[test]
    fn convex_hull_drops_collinear_points_from_a_degenerate_line() {
        // All points lie on y = x. No area exists, so the result must be
        // degenerate rather than a back-and-forth "polygon"; the call must not
        // panic and must drop every collinear vertex.
        let hull = convex_hull(&[
            Point2 { x: 0, y: 0 },
            Point2 { x: 10, y: 10 },
            Point2 { x: 20, y: 20 },
            Point2 { x: 30, y: 30 },
            Point2 { x: 10, y: 10 },
        ]);
        assert!(
            hull.points.len() < 3,
            "an all-collinear input has no 2D hull, got {:?}",
            hull.points
        );
    }

    #[test]
    fn convex_hull_tolerates_fewer_than_three_distinct_points() {
        // Empty, one distinct, and two distinct points (with repeats) all fall
        // through without indexing the sort or forming a chain.
        assert!(convex_hull(&[]).points.is_empty());

        let one = convex_hull(&[
            Point2 { x: 7, y: 9 },
            Point2 { x: 7, y: 9 },
            Point2 { x: 7, y: 9 },
        ]);
        assert_eq!(one.points.len(), 1);

        let two = convex_hull(&[
            Point2 { x: 0, y: 0 },
            Point2 { x: 100, y: 0 },
            Point2 { x: 0, y: 0 },
        ]);
        assert_eq!(
            two.points,
            vec![Point2 { x: 0, y: 0 }, Point2 { x: 100, y: 0 }]
        );
    }

    /// AC-1 (BUG-21): the shoelace accumulates in `i128`. A CCW square whose
    /// corners sit at `(±2^30, ±2^30)` units is the smallest power-of-two
    /// half-extent at which the four-term sum leaves `i64`: each term is
    /// `2^61` (fits), their sum is `2^63` (`i64::MAX + 1`, overflows), and the
    /// exact area is `(2^31)^2 = 2^62`. An `i64` accumulator panics here in a
    /// debug build; `i128` returns the exact value. The half-extent is about
    /// 107 m at 1 unit = 100 nm, so the witness is synthetic — the width is
    /// pinned because SDK/guest callers can reach the utility with
    /// user-supplied coordinates.
    #[test]
    fn signed_area_points_accumulates_in_i128() {
        const H: i64 = 1 << 30; // 2^30 units
        let ccw = [
            Point2 { x: H, y: H },
            Point2 { x: -H, y: H },
            Point2 { x: -H, y: -H },
            Point2 { x: H, y: -H },
        ];
        // 2^62 = 4611686018427387904.0, the square's area (2^31)^2.
        assert_eq!(signed_area_points(&ccw), 4611686018427387904.0);

        let cw: Vec<Point2> = ccw.iter().rev().copied().collect();
        assert_eq!(signed_area_points(&cw), -4611686018427387904.0);
    }

    /// AC-N1 (BUG-21 negative): the degenerate contract is untouched by the
    /// widened accumulator — an empty ring, a 1-point ring and a 2-point ring
    /// each return `0.0`.
    #[test]
    fn signed_area_points_rejects_degenerate_rings_with_zero() {
        assert_eq!(signed_area_points(&[]), 0.0);
        assert_eq!(signed_area_points(&[Point2 { x: 5, y: 7 }]), 0.0);
        assert_eq!(
            signed_area_points(&[Point2 { x: 5, y: 7 }, Point2 { x: -3, y: 11 }]),
            0.0
        );
    }
}

#[cfg(test)]
mod offset_open_polylines_tests {
    use super::{expolygon_area, offset_open_polylines};
    use slicer_ir::Point2;

    /// AC-11a: canonical `offset(Polyline, delta, jtSquare, 0, jtSquare /
    /// etOpenButt)` on a straight segment is the rectangle the segment sweeps,
    /// with butt ends: no cap past either endpoint. `(0,0)->(10,0)`, delta
    /// `0.2` gives `[0,10] x [-0.2,0.2]`, area `10 * 0.4 = 4.0 mm²`.
    #[test]
    fn offset_open_polylines_straight_segment_is_a_butt_ended_rectangle() {
        let polyline = vec![Point2::from_mm(0.0, 0.0), Point2::from_mm(10.0, 0.0)];
        let bands = offset_open_polylines(&[polyline], 0.2);
        assert_eq!(bands.len(), 1, "one unioned band");
        let band = &bands[0];
        assert!(band.holes.is_empty(), "a straight band has no holes");
        // 4.0 mm² in units²: 1 mm² = 1e8 units².
        let area_mm2 = expolygon_area(band) / 1e8;
        assert!(
            (area_mm2 - 4.0).abs() < 0.001,
            "expected 4.0 mm², got {area_mm2}"
        );
        // Butt ends: nothing outside the segment's x range (±1 unit grid
        // slack, which is 1e-4 mm).
        let bbox = band.contour.points.iter().fold(
            (i64::MAX, i64::MIN, i64::MAX, i64::MIN),
            |(min_x, max_x, min_y, max_y), p| {
                (
                    min_x.min(p.x),
                    max_x.max(p.x),
                    min_y.min(p.y),
                    max_y.max(p.y),
                )
            },
        );
        assert!(bbox.0.abs() <= 1, "left end sits at x=0: {bbox:?}");
        assert!((bbox.1 - 100_000).abs() <= 1, "right end at x=10mm");
        assert_eq!(bbox.2, -2_000, "band spans -0.2 mm");
        assert_eq!(bbox.3, 2_000, "band spans +0.2 mm");
    }

    /// AC-11b: an L-polyline `(0,0)->(10,0)->(10,10)` at delta `0.2`.
    ///
    /// Hand derivation, from canonical square joins and butt ends:
    /// - two butt-ended bands, `4.0 mm²` each (`10 mm * 0.4 mm` for the first
    ///   arm, `10 mm * 0.4 mm` for the second) = `8.0`;
    /// - minus the inner overlap the two arms share, `[9.8,10] x [0,0.2]` =
    ///   `0.2 * 0.2 = 0.04`;
    /// - plus the convex-corner square join: a `δ²`-area corner square is cut
    ///   back to `δ²(√2 − 1)²`, so it adds
    ///   `0.04 − 0.006863 = 0.033137`.
    ///
    /// Total `8.0 − 0.04 + 0.033137 = 7.993137 mm²`. A round join (arc instead
    /// of a chamfer) or square ends would both move this number.
    #[test]
    fn offset_open_polylines_l_polyline_uses_square_joins() {
        let polyline = vec![
            Point2::from_mm(0.0, 0.0),
            Point2::from_mm(10.0, 0.0),
            Point2::from_mm(10.0, 10.0),
        ];
        let bands = offset_open_polylines(&[polyline], 0.2);
        assert_eq!(bands.len(), 1, "the L joins into one unioned band");
        let area_mm2 = bands.iter().map(expolygon_area).sum::<f64>() / 1e8;
        assert!(
            (area_mm2 - 7.993137).abs() < 0.001,
            "expected 7.993137 mm² (square join), got {area_mm2}"
        );
    }
}
