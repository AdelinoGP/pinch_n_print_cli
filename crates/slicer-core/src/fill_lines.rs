// -----------------------------------------------------------------------------
// Ported from OrcaSlicer (AGPLv3). This file is an LLM-generated Rust port
// of the monotonic line-placement kernel in
// OrcaSlicerDocumented/src/libslic3r/Fill/FillRectilinear.cpp
// (fill_surface_by_lines and its helpers: ExPolygonWithOffset,
// slice_region_by_vertical_lines, connect_segment_intersections_by_contours,
// traverse_graph_generate_polylines, pinch_contours_insert_phony_outer_intersections,
// generate_montonous_regions, connect_monotonic_regions, chain_monotonic_regions,
// monotonic_3_opt, polylines_from_paths), FillBase.cpp (_adjust_solid_spacing and
// multiline_fill), and FillRectilinear.cpp (fill_surface_by_multilines and
// remove_overlapped).
//
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Fill/FillRectilinear.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Ungated solid line-placement kernel (canonical `fill_surface_by_lines`).
//!
//! Coordinates are port units (1 unit = 100 nm). Every constant that canonical
//! expresses in millimetres is therefore 1 unit on this grid (`SCALED_EPSILON`
//! and `_adjust_solid_spacing`'s `EPSILON` are both exactly 1 unit).
//!
//! The kernel holds the line placement, the monotonic branch, and the
//! canonical `has_consistent_pattern` contour traversal
//! (`traverse_graph_generate_polylines`, selected by
//! `LinesParams::contour_connect`). Callers that leave `contour_connect` off
//! keep the ADR-0025 raw-segment contract: non-monotonic callers receive
//! independent vertical segments spanning every outer-contour interval of the
//! `ExPolygonWithOffset` outer polygon. Callers that turn it on (locked-zag)
//! receive canonical contour-connected zig-zag polylines matching OrcaSlicer
//! `FillRectilinear::fill_surface_by_lines`.

use std::cmp::Ordering;
use std::f64::consts::FRAC_PI_2;

use slicer_ir::slice_ir::BoundingBox2;
use slicer_ir::{ExPolygon, Point2, Polygon};

/// `FillRectilinear::fill_surface_by_lines`' overlap-over-spacing constant.
const INFILL_OVERLAP_OVER_SPACING: f64 = 0.45;
/// `_adjust_solid_spacing`'s `EPSILON` on the 100 nm grid: 1 unit exactly.
const SOLID_SPACING_EPSILON_UNITS: i64 = 1;
/// Canonical `SCALED_EPSILON` (0.0001 mm) on the 100 nm grid: 1 unit exactly.
const SCALED_EPSILON_UNITS: i64 = 1;
/// Canonical `_adjust_solid_spacing` over-cap factor.
const SOLID_SPACING_FACTOR_MAX: f64 = 1.2;

/// Inputs to [`fill_surface_by_lines`].
///
/// `angle_rad` is the final `_infill_direction` angle *excluding* the `+π/2`
/// that the kernel applies itself. `spacing_units` is the flow spacing in port
/// units; `reference` is the object-bbox centre used to anchor the non-solid
/// line grid.
#[derive(Debug, Clone, Copy, Default)]
pub struct LinesParams {
    /// Flow spacing in port units (1 unit = 100 nm).
    pub spacing_units: i64,
    /// Fill density fraction in `(0, 1]`.
    pub density: f64,
    /// Infill angle in radians (layer angle included, `+π/2` excluded).
    pub angle_rad: f64,
    /// Object-bbox centre used as the grid reference point.
    pub reference: Point2,
    /// Take the canonical monotonic (`FillMonotonic`) branch.
    pub monotonic: bool,
    /// Disconnect fill lines from the inner contour (`FillParams::dont_connect`).
    pub dont_connect: bool,
    /// Skip `_adjust_solid_spacing` (`FillParams::dont_adjust`).
    pub dont_adjust: bool,
    /// Pattern shift along the rotated x axis in port units (canonical
    /// `pattern_shift`).
    pub pattern_shift_units: i64,
    /// Canonical `FillParams::horiz_move` in nanometres (f32).
    pub horiz_move_nm: f32,
    /// Rotate the line grid by a further `+pi/2` so skeleton lines are
    /// perpendicular to skin lines (`FillParams::locked_zag`).
    pub locked_zag: bool,
    /// Take canonical `traverse_graph_generate_polylines` (connect adjacent
    /// lines along the offset-contour links) instead of emitting raw independent
    /// `OUTER_LOW..OUTER_HIGH` segments. Used by `locked-zag-infill`, whose
    /// contour-following zig-zag connections are part of the canonical
    /// `FillRectilinear` pattern geometry, not generic infill linking.
    pub contour_connect: bool,
    /// Object bounding box (port units) for `has_consistent_pattern`
    /// alignment via canonical `extended_object_bounding_box`.
    pub consistent_pattern: Option<BoundingBox2>,
}

/// Output of [`fill_surface_by_lines`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LinesOutput {
    /// Emitted polylines in world port coordinates, in kernel order.
    pub polylines: Vec<Vec<Point2>>,
    /// The possibly adjusted line spacing (port units).
    pub spacing_units: i64,
}

/// Minimal `std::mt19937_64` clone, matching libstdc++'s engine.
///
/// Shared with `lightning-infill` (canonical `TreeNode.cpp` and
/// `FillRectilinear.cpp` both draw from a default-constructed
/// `std::mt19937_64`, seed 5489).
pub struct Mt19937_64 {
    state: [u64; 312],
    index: usize,
}

impl Mt19937_64 {
    const N: usize = 312;
    const M: usize = 156;
    const MATRIX_A: u64 = 0xB502_6F5A_A966_19E9;
    const UPPER_MASK: u64 = 0xFFFF_FFFF_8000_0000;
    const LOWER_MASK: u64 = 0x7FFF_FFFF;

    /// Construct the engine with `seed`.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        let mut state = [0_u64; Self::N];
        state[0] = seed;
        for i in 1..Self::N {
            state[i] = 6_364_136_223_846_793_005_u64
                .wrapping_mul(state[i - 1] ^ (state[i - 1] >> 62))
                .wrapping_add(i as u64);
        }
        Self {
            state,
            index: Self::N,
        }
    }

    /// Draw the next 64-bit engine output.
    pub fn next_u64(&mut self) -> u64 {
        if self.index >= Self::N {
            for i in 0..Self::N {
                let x = (self.state[i] & Self::UPPER_MASK)
                    | (self.state[(i + 1) % Self::N] & Self::LOWER_MASK);
                let mut x_a = x >> 1;
                if x & 1 != 0 {
                    x_a ^= Self::MATRIX_A;
                }
                self.state[i] = self.state[(i + Self::M) % Self::N] ^ x_a;
            }
            self.index = 0;
        }

        let mut y = self.state[self.index];
        self.index += 1;
        y ^= (y >> 29) & 0x5555_5555_5555_5555;
        y ^= (y << 17) & 0x71D6_7FFF_EDA6_0000;
        y ^= (y << 37) & 0xFFF7_EEE0_0000_0000;
        y ^ (y >> 43)
    }

    /// Equivalent of `Mt19937_64::max()`.
    #[must_use]
    pub fn max() -> u64 {
        u64::MAX
    }
}

/// `std::uniform_int_distribution<>(0, n - 1)(rng)` for `n >= 1`.
fn uniform_index(rng: &mut Mt19937_64, n: usize) -> usize {
    debug_assert!(n >= 1);
    if n == 1 {
        return 0;
    }
    // Standard downscaling rejection (libstdc++ mt19937_64 path). The Rule 8
    // differential records which STL algorithm reproduces the oracle; this is
    // the shared `uint64` range path.
    let range = (n as u64) - 1;
    let urng_range = Mt19937_64::max();
    if urng_range > range {
        let urange = range + 1;
        let scaling = urng_range / urange;
        let past = urange.wrapping_mul(scaling);
        loop {
            let ret = rng.next_u64();
            if past == 0 || ret < past {
                return (ret / scaling) as usize;
            }
        }
    } else {
        (rng.next_u64() % (n as u64)) as usize
    }
}

/// `Fill::_adjust_solid_spacing` (`FillBase.cpp`).
fn adjust_solid_spacing(width: i64, distance: i64) -> i64 {
    let adjusted_width = width.saturating_sub(SOLID_SPACING_EPSILON_UNITS);
    let number_of_intervals = adjusted_width / distance;
    if number_of_intervals < 1 {
        return distance;
    }
    let distance_new = adjusted_width / number_of_intervals;
    let factor = (distance_new as f64) / (distance as f64);
    if factor > SOLID_SPACING_FACTOR_MAX {
        return (distance as f64 * SOLID_SPACING_FACTOR_MAX + 0.5).floor() as i64;
    }
    distance_new
}

/// Canonical `Point::rotate` / `Polygon::rotate` about the origin.
fn rotate_point(p: Point2, angle: f64) -> Point2 {
    let cos_a = angle.cos();
    let sin_a = angle.sin();
    let x = p.x as f64;
    let y = p.y as f64;
    Point2 {
        x: (cos_a * x - sin_a * y).round() as i64,
        y: (cos_a * y + sin_a * x).round() as i64,
    }
}

fn rotate_ring(points: &mut [Point2], cos_a: f64, sin_a: f64) {
    for p in points.iter_mut() {
        let x = p.x as f64;
        let y = p.y as f64;
        p.x = (cos_a * x - sin_a * y).round() as i64;
        p.y = (cos_a * y + sin_a * x).round() as i64;
    }
}

fn rotate_expolygon(expoly: &ExPolygon, angle: f64) -> ExPolygon {
    if angle == 0.0 {
        return expoly.clone();
    }
    let cos_a = angle.cos();
    let sin_a = angle.sin();
    let mut contour = expoly.contour.clone();
    rotate_ring(&mut contour.points, cos_a, sin_a);
    let holes = expoly
        .holes
        .iter()
        .map(|hole| {
            let mut h = hole.clone();
            rotate_ring(&mut h.points, cos_a, sin_a);
            h
        })
        .collect();
    ExPolygon { contour, holes }
}

fn ring_signed_area(points: &[Point2]) -> f64 {
    slicer_ir::polygon_measure::signed_area_units2_i128(points) as f64 * 0.5
}

fn remove_duplicate_consecutive(points: &mut Vec<Point2>) {
    if points.len() < 2 {
        return;
    }
    let mut j = 0usize;
    for i in 1..points.len() {
        if points[j] != points[i] {
            j += 1;
            if j < i {
                points[j] = points[i];
            }
        }
    }
    let len = j + 1;
    if len < points.len() {
        points.truncate(len);
    }
}

/// Canonical `remove_sticks`: drop duplicate and collinear middle vertices.
fn remove_sticks_ring(ring: &mut PipelineRing) {
    remove_duplicate_consecutive(&mut ring.points);
    if ring.points.len() < 3 {
        ring.points.clear();
        return;
    }
    loop {
        let n = ring.points.len();
        if n < 3 {
            ring.points.clear();
            return;
        }
        let mut removed = false;
        let mut i = 0usize;
        while i < ring.points.len() && ring.points.len() >= 3 {
            let n = ring.points.len();
            let prev = ring.points[(i + n - 1) % n];
            let cur = ring.points[i];
            let next = ring.points[(i + 1) % n];
            let ax = cur.x - prev.x;
            let ay = cur.y - prev.y;
            let bx = next.x - cur.x;
            let by = next.y - cur.y;
            let cross = (ax as i128) * (by as i128) - (ay as i128) * (bx as i128);
            let dot = (ax as i128) * (bx as i128) + (ay as i128) * (by as i128);
            let same_direction = dot >= 0;
            if cross == 0 && same_direction {
                ring.points.remove(i);
                removed = true;
                if i == ring.points.len() {
                    break;
                }
            } else {
                i += 1;
            }
        }
        if !removed {
            break;
        }
    }
}

// A local alias used by remove_sticks_ring so the helper can operate on either
// a Polygon ring or a bare point list.
type PipelineRing = Polygon;

fn flatten_expolygons(polys: &[ExPolygon]) -> Vec<Polygon> {
    let mut out = Vec::new();
    for exp in polys {
        out.push(exp.contour.clone());
        out.extend(exp.holes.iter().cloned());
    }
    out
}

fn point_in_ring(point: Point2, ring: &[Point2]) -> bool {
    let mut inside = false;
    let n = ring.len();
    if n < 3 {
        return false;
    }
    for i in 0..n {
        let a = ring[i];
        let b = ring[(i + 1) % n];
        let crosses = (a.y > point.y) != (b.y > point.y);
        if crosses {
            let x = a.x as f64 + (point.y - a.y) as f64 * (b.x - a.x) as f64 / (b.y - a.y) as f64;
            if (point.x as f64) < x {
                inside = !inside;
            }
        }
    }
    inside
}

fn nest_polygons(rings: Vec<Polygon>) -> Vec<ExPolygon> {
    let mut outers: Vec<(Polygon, Vec<Polygon>)> = Vec::new();
    let mut holes: Vec<Polygon> = Vec::new();
    for ring in rings {
        if ring_signed_area(&ring.points) >= 0.0 {
            outers.push((ring, Vec::new()));
        } else {
            holes.push(ring);
        }
    }
    for hole in holes {
        if hole.points.len() < 3 {
            continue;
        }
        let probe = hole.points[0];
        let mut best: Option<usize> = None;
        let mut best_area = f64::INFINITY;
        for (i, (outer, _)) in outers.iter().enumerate() {
            let area = ring_signed_area(&outer.points).abs();
            if area > 0.0 && area < best_area && point_in_ring(probe, &outer.points) {
                best = Some(i);
                best_area = area;
            }
        }
        if let Some(i) = best {
            outers[i].1.push(hole);
        }
    }
    outers
        .into_iter()
        .map(|(contour, holes)| ExPolygon { contour, holes })
        .collect()
}

fn offset_rings(expolygons: &[ExPolygon], delta_units: i64) -> Vec<Polygon> {
    if delta_units == 0 {
        return flatten_expolygons(expolygons);
    }
    let delta_mm = (delta_units as f64 / slicer_ir::UNITS_PER_MM) as f32;
    let offset = crate::polygon_ops::offset_with_miter_limit(
        expolygons,
        delta_mm,
        crate::polygon_ops::OffsetJoinType::Miter,
        3.0,
        0.0,
    );
    flatten_expolygons(&offset)
}

fn remove_small_rings(rings: &mut Vec<Polygon>, min_area_threshold: f64) {
    rings.retain(|ring| {
        ring.points.len() >= 3 && ring_signed_area(&ring.points).abs() >= min_area_threshold
    });
}

/// Canonical `ExPolygonWithOffset`: the source expolygon plus its two inner
/// offsets (outer contour connector polygon and inner infill boundary).
struct ExPolygonWithOffset {
    polygons_src: ExPolygon,
    polygons_outer: Vec<Polygon>,
    polygons_inner: Vec<Polygon>,
}

impl ExPolygonWithOffset {
    fn new(expolygon: &ExPolygon, angle: f64, offset1: i64, offset2: i64) -> Self {
        let polygons_src = if angle != 0.0 {
            rotate_expolygon(expolygon, angle)
        } else {
            expolygon.clone()
        };

        let mut polygons_outer = offset_rings(std::slice::from_ref(&polygons_src), offset1);
        let mut polygons_inner = if offset2 < 0 {
            let outer_expolys = nest_polygons(polygons_outer.clone());
            offset_rings(&outer_expolys, -(offset1 - offset2))
        } else {
            Vec::new()
        };

        let min_area_threshold = 0.01 * (offset2 as f64) * (offset2 as f64);
        if min_area_threshold > 0.0 {
            remove_small_rings(&mut polygons_outer, min_area_threshold);
            remove_small_rings(&mut polygons_inner, min_area_threshold);
        }
        for ring in &mut polygons_outer {
            remove_sticks_ring(ring);
        }
        for ring in &mut polygons_inner {
            remove_sticks_ring(ring);
        }
        polygons_outer.retain(|ring| ring.points.len() >= 3);
        polygons_inner.retain(|ring| ring.points.len() >= 3);

        Self {
            polygons_src,
            polygons_outer,
            polygons_inner,
        }
    }

    fn n_contours(&self) -> usize {
        self.polygons_outer.len() + self.polygons_inner.len()
    }

    fn is_contour_outer(&self, idx: usize) -> bool {
        idx < self.polygons_outer.len()
    }

    fn contour(&self, idx: usize) -> &Polygon {
        if idx < self.polygons_outer.len() {
            &self.polygons_outer[idx]
        } else {
            &self.polygons_inner[idx - self.polygons_outer.len()]
        }
    }

    fn bounding_box_src(&self) -> Bbox {
        let mut bb = Bbox::empty();
        for p in &self.polygons_src.contour.points {
            bb.merge_point(*p);
        }
        for hole in &self.polygons_src.holes {
            for p in &hole.points {
                bb.merge_point(*p);
            }
        }
        bb
    }
}

#[derive(Clone, Copy)]
struct Bbox {
    min: Point2,
    max: Point2,
}

impl Bbox {
    fn empty() -> Self {
        Self {
            min: Point2 {
                x: i64::MAX,
                y: i64::MAX,
            },
            max: Point2 {
                x: i64::MIN,
                y: i64::MIN,
            },
        }
    }

    fn merge_point(&mut self, p: Point2) {
        self.min.x = self.min.x.min(p.x);
        self.min.y = self.min.y.min(p.y);
        self.max.x = self.max.x.max(p.x);
        self.max.y = self.max.y.max(p.y);
    }

    fn width(&self) -> i64 {
        self.max.x - self.min.x
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InterType {
    Unknown,
    OuterLow,
    OuterHigh,
    InnerLow,
    InnerHigh,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LinkType {
    Horizontal,
    Up,
    Down,
    Phony,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LinkQuality {
    Invalid,
    Valid,
    TooLong,
}

#[derive(Debug, Clone, Copy)]
struct SegmentIntersection {
    i_contour: usize,
    i_segment: usize,
    pos_p: i64,
    pos_q: u32,
    prev_on_contour: i32,
    next_on_contour: i32,
    ty: InterType,
    prev_on_contour_type: LinkType,
    next_on_contour_type: LinkType,
    prev_on_contour_quality: LinkQuality,
    next_on_contour_quality: LinkQuality,
    consumed_vertical_up: bool,
    consumed_perimeter_right: bool,
}

impl SegmentIntersection {
    fn new() -> Self {
        Self {
            i_contour: 0,
            i_segment: 0,
            pos_p: 0,
            pos_q: 1,
            prev_on_contour: 0,
            next_on_contour: 0,
            ty: InterType::Unknown,
            prev_on_contour_type: LinkType::Horizontal,
            next_on_contour_type: LinkType::Horizontal,
            prev_on_contour_quality: LinkQuality::Valid,
            next_on_contour_quality: LinkQuality::Valid,
            consumed_vertical_up: false,
            consumed_perimeter_right: false,
        }
    }

    fn pos(&self) -> i64 {
        let q = self.pos_q as i64;
        let mut p = self.pos_p;
        if p < 0 {
            p -= q >> 1;
        } else {
            p += q >> 1;
        }
        p / q
    }

    fn is_inner(&self) -> bool {
        matches!(self.ty, InterType::InnerLow | InterType::InnerHigh)
    }

    fn is_outer(&self) -> bool {
        matches!(self.ty, InterType::OuterLow | InterType::OuterHigh)
    }

    fn is_low(&self) -> bool {
        matches!(self.ty, InterType::InnerLow | InterType::OuterLow)
    }

    fn has_left_horizontal(&self) -> bool {
        self.prev_on_contour_type == LinkType::Horizontal
    }

    fn has_right_horizontal(&self) -> bool {
        self.next_on_contour_type == LinkType::Horizontal
    }

    fn has_left_vertical_up(&self) -> bool {
        self.prev_on_contour_type == LinkType::Up
    }

    fn has_left_vertical_down(&self) -> bool {
        self.prev_on_contour_type == LinkType::Down
    }

    fn has_left_vertical(&self) -> bool {
        self.has_left_vertical_up() || self.has_left_vertical_down()
    }

    fn has_right_vertical_up(&self) -> bool {
        self.next_on_contour_type == LinkType::Up
    }

    fn has_right_vertical_down(&self) -> bool {
        self.next_on_contour_type == LinkType::Down
    }

    fn has_right_vertical(&self) -> bool {
        self.has_right_vertical_up() || self.has_right_vertical_down()
    }

    fn left_horizontal(&self) -> i32 {
        if self.has_left_horizontal() {
            self.prev_on_contour
        } else {
            -1
        }
    }

    fn right_horizontal(&self) -> i32 {
        if self.has_right_horizontal() {
            self.next_on_contour
        } else {
            -1
        }
    }

    fn left_vertical_up(&self) -> i32 {
        if self.has_left_vertical_up() {
            self.prev_on_contour
        } else {
            -1
        }
    }

    fn left_vertical_down(&self) -> i32 {
        if self.has_left_vertical_down() {
            self.prev_on_contour
        } else {
            -1
        }
    }

    fn left_vertical(&self) -> i32 {
        if self.has_left_vertical() {
            self.prev_on_contour
        } else {
            -1
        }
    }

    fn right_vertical_up(&self) -> i32 {
        if self.has_right_vertical_up() {
            self.next_on_contour
        } else {
            -1
        }
    }

    fn right_vertical_down(&self) -> i32 {
        if self.has_right_vertical_down() {
            self.next_on_contour
        } else {
            -1
        }
    }

    fn right_vertical(&self) -> i32 {
        if self.has_right_vertical() {
            self.next_on_contour
        } else {
            -1
        }
    }

    fn vertical_up(&self) -> i32 {
        if self.has_left_vertical_up() {
            self.left_vertical_up()
        } else {
            self.right_vertical_up()
        }
    }

    fn vertical_up_quality(&self) -> LinkQuality {
        if self.has_left_vertical_up() {
            self.prev_on_contour_quality
        } else {
            self.next_on_contour_quality
        }
    }

    fn vertical_down(&self) -> i32 {
        if self.has_left_vertical_down() {
            self.left_vertical_down()
        } else {
            self.right_vertical_down()
        }
    }

    fn vertical_down_quality(&self) -> LinkQuality {
        if self.has_left_vertical_down() {
            self.prev_on_contour_quality
        } else {
            self.next_on_contour_quality
        }
    }

    fn vertical_outside(&self) -> i32 {
        if self.is_low() {
            self.vertical_down()
        } else {
            self.vertical_up()
        }
    }

    fn vertical_outside_quality(&self) -> LinkQuality {
        if self.is_low() {
            self.vertical_down_quality()
        } else {
            self.vertical_up_quality()
        }
    }
}

impl PartialEq for SegmentIntersection {
    fn eq(&self, other: &Self) -> bool {
        (self.pos_p as i128) * (other.pos_q as i128) == (other.pos_p as i128) * (self.pos_q as i128)
    }
}

impl PartialOrd for SegmentIntersection {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Eq for SegmentIntersection {}

impl Ord for SegmentIntersection {
    fn cmp(&self, other: &Self) -> Ordering {
        let lhs = (self.pos_p as i128) * (other.pos_q as i128);
        let rhs = (other.pos_p as i128) * (self.pos_q as i128);
        lhs.cmp(&rhs)
    }
}

fn phony_outer_intersection(ty: InterType, pos: i64) -> SegmentIntersection {
    let mut out = SegmentIntersection::new();
    out.i_contour = usize::MAX;
    out.i_segment = usize::MAX;
    out.pos_p = pos;
    out.pos_q = 1;
    out.ty = ty;
    out.prev_on_contour = -1;
    out.next_on_contour = -1;
    out.prev_on_contour_type = LinkType::Phony;
    out.next_on_contour_type = LinkType::Phony;
    out.prev_on_contour_quality = LinkQuality::Invalid;
    out.next_on_contour_quality = LinkQuality::Invalid;
    out
}

#[derive(Debug, Clone)]
struct SegmentedIntersectionLine {
    idx: usize,
    pos: i64,
    intersections: Vec<SegmentIntersection>,
}

fn prev_idx_modulo(i: usize, len: usize) -> usize {
    if i == 0 {
        len - 1
    } else {
        i - 1
    }
}

fn next_idx_modulo(i: usize, len: usize) -> usize {
    if i + 1 == len {
        0
    } else {
        i + 1
    }
}

fn slice_region_by_vertical_lines(
    poly_with_offset: &ExPolygonWithOffset,
    n_vlines: usize,
    x0: i64,
    line_spacing: i64,
) -> Vec<SegmentedIntersectionLine> {
    let mut segs: Vec<SegmentedIntersectionLine> = (0..n_vlines)
        .map(|i| SegmentedIntersectionLine {
            idx: i,
            pos: x0 + (i as i64) * line_spacing,
            intersections: Vec::new(),
        })
        .collect();

    for i_contour in 0..poly_with_offset.n_contours() {
        let contour = &poly_with_offset.contour(i_contour).points;
        if contour.len() < 2 || segs.is_empty() {
            continue;
        }
        for i_segment in 0..contour.len() {
            let i_prev = prev_idx_modulo(i_segment, contour.len());
            let p1 = contour[i_prev];
            let p2 = contour[i_segment];
            let (mut l, mut r) = (p1.x, p2.x);
            if l > r {
                std::mem::swap(&mut l, &mut r);
            }
            let mut il = (l - x0) / line_spacing;
            while il * line_spacing + x0 < l {
                il += 1;
            }
            il = il.max(0);
            let mut ir = (r - x0 + line_spacing) / line_spacing;
            while ir * line_spacing + x0 > r {
                ir -= 1;
            }
            ir = ir.min(segs.len() as i64 - 1);
            if il > ir {
                continue;
            }
            for i in il..=ir {
                let this_x = segs[i as usize].pos;
                let mut is = SegmentIntersection::new();
                is.i_contour = i_contour;
                is.i_segment = i_segment;
                if p1.x == this_x {
                    if p2.x == this_x {
                        continue;
                    }
                    let p0 = contour[prev_idx_modulo(i_prev, contour.len())];
                    if (p0.x - p1.x) as i128 * (p2.x - p1.x) as i128 > 0 {
                        continue;
                    }
                    is.pos_p = p1.y;
                    is.pos_q = 1;
                } else if p2.x == this_x {
                    let p3 = contour[next_idx_modulo(i_segment, contour.len())];
                    if (p3.x - p2.x) as i128 * (p1.x - p2.x) as i128 > 0 {
                        continue;
                    }
                    is.pos_p = p2.y;
                    is.pos_q = 1;
                } else {
                    if p2.x > p1.x {
                        is.pos_p = this_x - p1.x;
                        is.pos_q = (p2.x - p1.x) as u32;
                    } else {
                        is.pos_p = p1.x - this_x;
                        is.pos_q = (p1.x - p2.x) as u32;
                    }
                    is.pos_p *= p2.y - p1.y;
                    is.pos_p += p1.y * (is.pos_q as i64);
                }
                segs[i as usize].intersections.push(is);
            }
        }
    }

    for i_seg in 0..segs.len() {
        let sil = &mut segs[i_seg];
        sil.intersections.sort();
        let mut j = 0usize;
        let len = sil.intersections.len();
        for i in 0..len {
            let mut is = sil.intersections[i];
            let i_contour = is.i_contour;
            let is_outer = poly_with_offset.is_contour_outer(i_contour);
            let dir = if i_contour == usize::MAX {
                0
            } else {
                let contour = &poly_with_offset.contour(i_contour).points;
                let i_segment = is.i_segment;
                let i_prev = prev_idx_modulo(i_segment, contour.len());
                contour[i_segment].x - contour[i_prev].x
            };
            let low = dir > 0;
            is.ty = if is_outer {
                if low {
                    InterType::OuterLow
                } else {
                    InterType::OuterHigh
                }
            } else if low {
                InterType::InnerLow
            } else {
                InterType::InnerHigh
            };
            let mut take_next = true;
            if j > 0 {
                let is2 = sil.intersections[j - 1];
                if i_contour == is2.i_contour && is.pos_q == 1 && is2.pos_q == 1 {
                    if is.pos_p == is2.pos_p {
                        take_next = false;
                    } else if is.ty == is2.ty {
                        if !low {
                            sil.intersections[j - 1] = is;
                        }
                        take_next = false;
                    }
                }
            }
            if take_next {
                sil.intersections[j] = is;
                j += 1;
            }
        }
        if j < sil.intersections.len() {
            sil.intersections.truncate(j);
        }
    }

    // Validate even intersection counts; invalid vertical lines are dropped.
    segs.retain(|sil| {
        if sil.intersections.len() % 2 != 0 {
            return false;
        }
        let mut i = 0usize;
        while i < sil.intersections.len() {
            if sil.intersections[i].ty != InterType::OuterLow {
                return false;
            }
            let mut j = i + 1;
            if j >= sil.intersections.len()
                || !(sil.intersections[j].ty == InterType::InnerLow
                    || sil.intersections[j].ty == InterType::OuterHigh)
            {
                return false;
            }
            while j < sil.intersections.len() && sil.intersections[j].is_inner() {
                j += 1;
            }
            if j >= sil.intersections.len() || j % 2 != 1 {
                return false;
            }
            if sil.intersections[j].ty != InterType::OuterHigh {
                return false;
            }
            if !(i + 1 == j || sil.intersections[j - 1].ty == InterType::InnerHigh) {
                return false;
            }
            i = j + 1;
        }
        true
    });
    // Re-index lines after validation drops so `idx` matches position.
    for (idx, sil) in segs.iter_mut().enumerate() {
        sil.idx = idx;
    }

    segs
}

fn distance_of_segments(poly: &Polygon, seg1: usize, seg2: usize, forward: bool) -> i32 {
    let mut d = seg2 as i64 - seg1 as i64;
    if !forward {
        d = -d;
    }
    if d < 0 {
        d += poly.points.len() as i64;
    }
    d as i32
}

fn segment_length(poly: &Polygon, seg1: usize, p1: Point2, seg2: usize, p2: Point2) -> f64 {
    let mut p_prev = p1;
    let mut len = 0.0f64;
    let n = poly.points.len();
    if seg1 <= seg2 {
        for i in seg1..seg2 {
            let p_this = poly.points[i];
            let dx = (p_prev.x - p_this.x) as f64;
            let dy = (p_prev.y - p_this.y) as f64;
            len += (dx * dx + dy * dy).sqrt();
            p_prev = p_this;
        }
    } else {
        for i in seg1..n {
            let p_this = poly.points[i];
            let dx = (p_prev.x - p_this.x) as f64;
            let dy = (p_prev.y - p_this.y) as f64;
            len += (dx * dx + dy * dy).sqrt();
            p_prev = p_this;
        }
        for i in 0..seg2 {
            let p_this = poly.points[i];
            let dx = (p_prev.x - p_this.x) as f64;
            let dy = (p_prev.y - p_this.y) as f64;
            len += (dx * dx + dy * dy).sqrt();
            p_prev = p_this;
        }
    }
    let dx = (p_prev.x - p2.x) as f64;
    let dy = (p_prev.y - p2.y) as f64;
    len + (dx * dx + dy * dy).sqrt()
}

fn polygon_segment_append(out: &mut Vec<Point2>, polygon: &Polygon, seg1: usize, seg2: usize) {
    if seg1 == seg2 {
        // nothing
    } else if seg1 < seg2 {
        out.extend_from_slice(&polygon.points[seg1..seg2]);
    } else {
        out.extend_from_slice(&polygon.points[seg1..]);
        out.extend_from_slice(&polygon.points[..seg2]);
    }
}

fn polygon_segment_append_reversed(
    out: &mut Vec<Point2>,
    polygon: &Polygon,
    seg1: usize,
    seg2: usize,
) {
    if seg1 >= seg2 {
        let mut i = seg1;
        while i > seg2 {
            out.push(polygon.points[i - 1]);
            i -= 1;
        }
    } else {
        let mut i = seg1;
        while i > 0 {
            out.push(polygon.points[i - 1]);
            i -= 1;
        }
        let mut i = polygon.points.len();
        while i > seg2 {
            out.push(polygon.points[i - 1]);
            i -= 1;
        }
    }
}

fn measure_perimeter_horizontal_segment_length(
    poly_with_offset: &ExPolygonWithOffset,
    segs: &[SegmentedIntersectionLine],
    i_vline: usize,
    i_intersection: usize,
    i_intersection2: usize,
) -> f64 {
    let vline = &segs[i_vline];
    let it = vline.intersections[i_intersection];
    let vline2 = &segs[i_vline + 1];
    let it2 = vline2.intersections[i_intersection2];
    let poly = poly_with_offset.contour(it.i_contour);
    let p1 = Point2 {
        x: vline.pos,
        y: it.pos(),
    };
    let p2 = Point2 {
        x: vline2.pos,
        y: it2.pos(),
    };
    if it.is_low() {
        segment_length(poly, it.i_segment, p1, it2.i_segment, p2)
    } else {
        segment_length(poly, it2.i_segment, p2, it.i_segment, p1)
    }
}

fn measure_perimeter_segment_on_vertical_line_length(
    poly_with_offset: &ExPolygonWithOffset,
    segs: &[SegmentedIntersectionLine],
    i_vline: usize,
    i_intersection: usize,
    i_intersection2: usize,
    forward: bool,
) -> f64 {
    let il = &segs[i_vline];
    let itsct = il.intersections[i_intersection];
    let itsct2 = il.intersections[i_intersection2];
    let poly = poly_with_offset.contour(itsct.i_contour);
    let p1 = Point2 {
        x: il.pos,
        y: itsct.pos(),
    };
    let p2 = Point2 {
        x: il.pos,
        y: itsct2.pos(),
    };
    if forward {
        segment_length(poly, itsct.i_segment, p1, itsct2.i_segment, p2)
    } else {
        segment_length(poly, itsct2.i_segment, p2, itsct.i_segment, p1)
    }
}

fn emit_perimeter_prev_next_segment(
    poly_with_offset: &ExPolygonWithOffset,
    segs: &[SegmentedIntersectionLine],
    i_vline: usize,
    i_inner_contour: usize,
    i_intersection: usize,
    i_intersection2: usize,
    out: &mut Vec<Point2>,
    dir_is_next: bool,
) {
    let i_vline_other = if dir_is_next {
        i_vline + 1
    } else {
        i_vline - 1
    };
    let il = &segs[i_vline];
    let itsct = il.intersections[i_intersection];
    let il2 = &segs[i_vline_other];
    let itsct2 = il2.intersections[i_intersection2];
    let poly = poly_with_offset.contour(i_inner_contour);
    let forward = itsct.is_low() == dir_is_next;
    if forward {
        polygon_segment_append(out, poly, itsct.i_segment, itsct2.i_segment);
    } else {
        polygon_segment_append_reversed(out, poly, itsct.i_segment, itsct2.i_segment);
    }
    out.push(Point2 {
        x: il2.pos,
        y: itsct2.pos(),
    });
}

fn emit_perimeter_segment_on_vertical_line(
    poly_with_offset: &ExPolygonWithOffset,
    segs: &[SegmentedIntersectionLine],
    i_vline: usize,
    i_inner_contour: usize,
    i_intersection: usize,
    i_intersection2: usize,
    out: &mut Vec<Point2>,
    forward: bool,
) {
    let il = &segs[i_vline];
    let itsct = il.intersections[i_intersection];
    let itsct2 = il.intersections[i_intersection2];
    let poly = poly_with_offset.contour(i_inner_contour);
    if forward {
        polygon_segment_append(out, poly, itsct.i_segment, itsct2.i_segment);
    } else {
        polygon_segment_append_reversed(out, poly, itsct.i_segment, itsct2.i_segment);
    }
    out.push(Point2 {
        x: il.pos,
        y: itsct2.pos(),
    });
}

fn connect_segment_intersections_by_contours(
    poly_with_offset: &ExPolygonWithOffset,
    segs: &mut [SegmentedIntersectionLine],
    dont_connect: bool,
    link_max_length: i64,
) {
    for i_vline in 0..segs.len() {
        let prev_len = if i_vline > 0 {
            Some(segs[i_vline - 1].intersections.len())
        } else {
            None
        };
        let next_len = if i_vline + 1 < segs.len() {
            Some(segs[i_vline + 1].intersections.len())
        } else {
            None
        };
        let il_len = segs[i_vline].intersections.len();
        for i_intersection in 0..il_len {
            let itsct = segs[i_vline].intersections[i_intersection];
            let poly = poly_with_offset.contour(itsct.i_contour);
            let forward = itsct.is_low();

            let mut iprev: i32 = -1;
            let mut d_prev: i32 = i32::MAX;
            if let Some(plen) = prev_len {
                for i in 0..plen {
                    let itsct2 = segs[i_vline - 1].intersections[i];
                    if itsct.i_contour == itsct2.i_contour && itsct.ty == itsct2.ty {
                        let d =
                            distance_of_segments(poly, itsct2.i_segment, itsct.i_segment, forward);
                        if d < d_prev {
                            iprev = i as i32;
                            d_prev = d;
                        }
                    }
                }
            }
            let mut inext: i32 = -1;
            let mut d_next: i32 = i32::MAX;
            if let Some(nlen) = next_len {
                for i in 0..nlen {
                    let itsct2 = segs[i_vline + 1].intersections[i];
                    if itsct.i_contour == itsct2.i_contour && itsct.ty == itsct2.ty {
                        let d =
                            distance_of_segments(poly, itsct.i_segment, itsct2.i_segment, forward);
                        if d < d_next {
                            inext = i as i32;
                            d_next = d;
                        }
                    }
                }
            }

            let mut same_prev = false;
            let mut same_next = false;
            for i in 0..il_len {
                if i != i_intersection {
                    let it2 = segs[i_vline].intersections[i];
                    if it2.i_contour == itsct.i_contour && it2.ty != itsct.ty {
                        let d = distance_of_segments(poly, it2.i_segment, itsct.i_segment, forward);
                        if d < d_prev {
                            iprev = i as i32;
                            d_prev = d;
                            same_prev = true;
                        }
                        let d = distance_of_segments(poly, itsct.i_segment, it2.i_segment, forward);
                        if d < d_next {
                            inext = i as i32;
                            d_next = d;
                            same_next = true;
                        }
                    }
                }
            }

            let prev_type = if same_prev {
                if iprev < i_intersection as i32 {
                    LinkType::Down
                } else {
                    LinkType::Up
                }
            } else {
                LinkType::Horizontal
            };
            let next_type = if same_next {
                if inext < i_intersection as i32 {
                    LinkType::Down
                } else {
                    LinkType::Up
                }
            } else {
                LinkType::Horizontal
            };

            let mut prev_quality = LinkQuality::Valid;
            let mut next_quality = LinkQuality::Valid;
            if same_prev {
                let (mut it, end) = (i_intersection as i32, iprev);
                let lo = it.min(end) + 1;
                let hi = it.max(end);
                it = lo;
                while it < hi {
                    if segs[i_vline].intersections[it as usize].is_inner() {
                        prev_quality = LinkQuality::Invalid;
                        break;
                    }
                    it += 1;
                }
            }
            if same_next {
                let (mut it, end) = (i_intersection as i32, inext);
                let lo = it.min(end) + 1;
                let hi = it.max(end);
                it = lo;
                while it < hi {
                    if segs[i_vline].intersections[it as usize].is_inner() {
                        next_quality = LinkQuality::Invalid;
                        break;
                    }
                    it += 1;
                }
            }
            if same_prev && same_next {
                {
                    if (iprev > i_intersection as i32) == (inext > i_intersection as i32) {
                        prev_quality = LinkQuality::Invalid;
                        next_quality = LinkQuality::Invalid;
                    }
                }
            }

            if dont_connect {
                if prev_quality == LinkQuality::Valid {
                    prev_quality = LinkQuality::TooLong;
                }
                if next_quality == LinkQuality::Valid {
                    next_quality = LinkQuality::TooLong;
                }
            } else if link_max_length > 0 {
                if prev_quality == LinkQuality::Valid {
                    let len = if same_prev {
                        measure_perimeter_segment_on_vertical_line_length(
                            poly_with_offset,
                            segs,
                            i_vline,
                            iprev as usize,
                            i_intersection,
                            forward,
                        )
                    } else {
                        measure_perimeter_horizontal_segment_length(
                            poly_with_offset,
                            segs,
                            i_vline - 1,
                            iprev as usize,
                            i_intersection,
                        )
                    };
                    if len > link_max_length as f64 {
                        prev_quality = LinkQuality::TooLong;
                    }
                }
                if next_quality == LinkQuality::Valid {
                    let len = if same_next {
                        measure_perimeter_segment_on_vertical_line_length(
                            poly_with_offset,
                            segs,
                            i_vline,
                            i_intersection,
                            inext as usize,
                            forward,
                        )
                    } else {
                        measure_perimeter_horizontal_segment_length(
                            poly_with_offset,
                            segs,
                            i_vline,
                            i_intersection,
                            inext as usize,
                        )
                    };
                    if len > link_max_length as f64 {
                        next_quality = LinkQuality::TooLong;
                    }
                }
            }

            let target = &mut segs[i_vline].intersections[i_intersection];
            target.prev_on_contour = iprev;
            target.next_on_contour = inext;
            target.prev_on_contour_type = prev_type;
            target.next_on_contour_type = next_type;
            target.prev_on_contour_quality = prev_quality;
            target.next_on_contour_quality = next_quality;
        }

        // Make LinkQuality::Invalid symmetric on vertical connections.
        let mut updates: Vec<(usize, bool)> = Vec::new();
        for i_intersection in 0..il_len {
            let it = segs[i_vline].intersections[i_intersection];
            if it.has_left_vertical() && it.prev_on_contour_quality == LinkQuality::Invalid {
                updates.push((it.left_vertical() as usize, true));
            }
            if it.has_right_vertical() && it.next_on_contour_quality == LinkQuality::Invalid {
                updates.push((it.right_vertical() as usize, false));
            }
        }
        for (idx, invalidate_prev) in updates {
            let it2 = &mut segs[i_vline].intersections[idx];
            if invalidate_prev {
                it2.prev_on_contour_quality = LinkQuality::Invalid;
            } else {
                it2.next_on_contour_quality = LinkQuality::Invalid;
            }
        }
    }
}

/// Canonical `intersection_on_prev_next_vertical_line_valid`
/// (`FillRectilinear.cpp`): can the contour link from `i_intersection` on
/// `i_vline` be followed to the previous (`side_right == false`) or next
/// (`side_right == true`) vertical line?
fn intersection_on_prev_next_vertical_line_valid(
    segs: &[SegmentedIntersectionLine],
    i_vline: usize,
    i_intersection: usize,
    side_right: bool,
) -> bool {
    let vline_this = &segs[i_vline];
    let it_this = vline_this.intersections[i_intersection];
    if if side_right {
        it_this.has_right_vertical()
    } else {
        it_this.has_left_vertical()
    } {
        return false;
    }
    let i_other = if side_right {
        it_this.right_horizontal()
    } else {
        it_this.left_horizontal()
    };
    if i_other == -1 {
        return false;
    }
    let other_vline_index = if side_right {
        if i_vline + 1 >= segs.len() {
            return false;
        }
        i_vline + 1
    } else {
        if i_vline == 0 {
            return false;
        }
        i_vline - 1
    };
    let vline_other = &segs[other_vline_index];
    let i_other = i_other as usize;
    if i_other >= vline_other.intersections.len() || i_other == 0 {
        return false;
    }
    let it_other = vline_other.intersections[i_other];
    if !it_other.is_inner() || i_other + 1 >= vline_other.intersections.len() {
        return false;
    }
    let it_other2 = vline_other.intersections[if it_other.is_low() {
        i_other - 1
    } else {
        i_other + 1
    }];
    if it_other2.is_inner() {
        return false;
    }
    let horizontal_quality = if side_right {
        it_this.next_on_contour_quality
    } else {
        it_this.prev_on_contour_quality
    };
    if horizontal_quality != LinkQuality::Valid {
        return false;
    }
    if if side_right {
        it_this.consumed_perimeter_right
    } else {
        it_other.consumed_perimeter_right
    } {
        return false;
    }
    let consumed = if it_other.is_low() {
        it_other.consumed_vertical_up
    } else {
        vline_other.intersections[i_other - 1].consumed_vertical_up
    };
    !consumed
}

/// Canonical `traverse_graph_generate_polylines` (`FillRectilinear.cpp`).
///
/// Walks the `connect_segment_intersections_by_contours` links to chain
/// adjacent fill lines along the offset-contour boundaries into connected
/// zig-zag polylines (the canonical `has_consistent_pattern` contour lock).
fn traverse_graph_generate_polylines(
    poly_with_offset: &ExPolygonWithOffset,
    segs: &mut [SegmentedIntersectionLine],
    consistent_pattern: bool,
    polylines_out: &mut Vec<Vec<Point2>>,
) {
    // Outer-only chords (no inner boundary link) are consumed up front.
    for vline in segs.iter_mut() {
        for i in 0..vline.intersections.len().saturating_sub(1) {
            if vline.intersections[i].ty == InterType::OuterLow
                && vline.intersections[i + 1].ty == InterType::OuterHigh
            {
                vline.intersections[i].consumed_vertical_up = true;
            }
        }
    }

    let mut i_vline: usize = 0;
    let mut i_intersection: i32 = -1;
    loop {
        if i_intersection == -1 {
            let mut found = false;
            'search: for i_vline2 in 0..segs.len() {
                let vline = &segs[i_vline2];
                if vline.intersections.is_empty() {
                    continue;
                }
                let forward_pass = !consistent_pattern || i_vline2 % 2 == 0;
                let n = vline.intersections.len();
                for k in 0..n {
                    let idx = if forward_pass { k } else { n - 1 - k };
                    let intrsctn = vline.intersections[idx];
                    if intrsctn.is_outer() && (intrsctn.is_low() || idx > 0) {
                        let consumed = if intrsctn.is_low() {
                            intrsctn.consumed_vertical_up
                        } else {
                            vline.intersections[idx - 1].consumed_vertical_up
                        };
                        if !consumed {
                            i_vline = i_vline2;
                            i_intersection = idx as i32;
                            found = true;
                            break 'search;
                        }
                    }
                }
            }
            if !found {
                break;
            }
            polylines_out.push(Vec::new());
            let vline = &segs[i_vline];
            let p = Point2 {
                x: vline.pos,
                y: vline.intersections[i_intersection as usize].pos(),
            };
            if let Some(polyline) = polylines_out.last_mut() {
                polyline.push(p);
            }
        }

        // Follow the line from the current intersection.
        let going_up = segs[i_vline].intersections[i_intersection as usize].is_low();
        let mut try_connect = false;
        let mut it_index = i_intersection as usize;
        if going_up {
            if segs[i_vline].intersections[it_index].is_inner() {
                if it_index == 0 {
                    // Defensive: malformed intersection ordering; finish the path.
                    i_intersection = -1;
                    continue;
                }
                it_index -= 1;
            }
            loop {
                segs[i_vline].intersections[it_index].consumed_vertical_up = true;
                it_index += 1;
                if it_index >= segs[i_vline].intersections.len() {
                    break;
                }
                if segs[i_vline].intersections[it_index].ty == InterType::OuterHigh {
                    break;
                }
            }
            if it_index > 0
                && it_index < segs[i_vline].intersections.len()
                && segs[i_vline].intersections[it_index - 1].is_inner()
            {
                it_index -= 1;
                try_connect = true;
            }
        } else {
            if segs[i_vline].intersections[it_index].is_inner() {
                segs[i_vline].intersections[it_index].consumed_vertical_up = true;
            }
            while it_index > 0 {
                it_index -= 1;
                segs[i_vline].intersections[it_index].consumed_vertical_up = true;
                if segs[i_vline].intersections[it_index].ty == InterType::OuterLow {
                    break;
                }
            }
            if it_index + 1 < segs[i_vline].intersections.len()
                && segs[i_vline].intersections[it_index + 1].is_inner()
            {
                it_index += 1;
                try_connect = true;
            }
        }
        if try_connect {
            let it = segs[i_vline].intersections[it_index];
            let i_prev = it.left_horizontal();
            let i_next = it.right_horizontal();
            let intersection_prev_valid =
                intersection_on_prev_next_vertical_line_valid(segs, i_vline, it_index, false)
                    && !consistent_pattern;
            let intersection_next_valid =
                intersection_on_prev_next_vertical_line_valid(segs, i_vline, it_index, true);
            let intersection_horizontal_valid = intersection_prev_valid || intersection_next_valid;

            if i_prev != -1 && i_vline > 0 {
                let prev_idx = i_prev as usize;
                if prev_idx < segs[i_vline - 1].intersections.len() {
                    segs[i_vline - 1].intersections[prev_idx].consumed_perimeter_right = true;
                }
            }
            if i_next != -1 {
                segs[i_vline].intersections[it_index].consumed_perimeter_right = true;
            }

            if intersection_horizontal_valid {
                let mut take_next = intersection_next_valid;
                if intersection_prev_valid && intersection_next_valid {
                    let dist_prev = measure_perimeter_horizontal_segment_length(
                        poly_with_offset,
                        segs,
                        i_vline - 1,
                        i_prev as usize,
                        it_index,
                    );
                    let dist_next = measure_perimeter_horizontal_segment_length(
                        poly_with_offset,
                        segs,
                        i_vline,
                        it_index,
                        i_next as usize,
                    );
                    take_next = dist_next < dist_prev;
                }
                let vline_pos = segs[i_vline].pos;
                let current_pos = segs[i_vline].intersections[it_index].pos();
                if let Some(polyline) = polylines_out.last_mut() {
                    polyline.push(Point2 {
                        x: vline_pos,
                        y: current_pos,
                    });
                    emit_perimeter_prev_next_segment(
                        poly_with_offset,
                        segs,
                        i_vline,
                        it.i_contour,
                        it_index,
                        if take_next {
                            i_next as usize
                        } else {
                            i_prev as usize
                        },
                        polyline,
                        take_next,
                    );
                }
                if take_next {
                    i_vline += 1;
                    i_intersection = i_next;
                } else {
                    i_vline -= 1;
                    i_intersection = i_prev;
                }
                continue;
            }

            let i_vertical = it.vertical_outside();
            let vert_index = if i_vertical == -1 {
                None
            } else if going_up {
                Some(i_vertical as usize)
            } else {
                (i_vertical > 0).then_some((i_vertical - 1) as usize)
            };
            let vertical_link_quality = match vert_index {
                Some(index)
                    if index < segs[i_vline].intersections.len()
                        && !segs[i_vline].intersections[index].consumed_vertical_up =>
                {
                    it.vertical_outside_quality()
                }
                _ => LinkQuality::Invalid,
            };
            if vertical_link_quality != LinkQuality::Invalid {
                let vline_pos = segs[i_vline].pos;
                if let Some(polyline) = polylines_out.last_mut() {
                    polyline.push(Point2 {
                        x: vline_pos,
                        y: it.pos(),
                    });
                }
                if vertical_link_quality == LinkQuality::Valid {
                    if let Some(polyline) = polylines_out.last_mut() {
                        emit_perimeter_segment_on_vertical_line(
                            poly_with_offset,
                            segs,
                            i_vline,
                            it.i_contour,
                            it_index,
                            i_vertical as usize,
                            polyline,
                            if going_up {
                                it.has_left_vertical_up()
                            } else {
                                it.has_right_vertical_down()
                            },
                        );
                    }
                } else {
                    let vline = &segs[i_vline];
                    polylines_out.push(vec![Point2 {
                        x: vline_pos,
                        y: vline.intersections[i_vertical as usize].pos(),
                    }]);
                }
                if going_up {
                    for k in it_index..=(i_vertical as usize) {
                        if k < segs[i_vline].intersections.len() {
                            segs[i_vline].intersections[k].consumed_vertical_up = true;
                        }
                    }
                } else {
                    for k in (i_vertical as usize)..=it_index {
                        if k < segs[i_vline].intersections.len() {
                            segs[i_vline].intersections[k].consumed_vertical_up = true;
                        }
                    }
                }
                segs[i_vline].intersections[it_index].consumed_perimeter_right = true;
                if going_up {
                    if it_index + 1 < segs[i_vline].intersections.len() {
                        segs[i_vline].intersections[it_index + 1].consumed_perimeter_right = true;
                    }
                } else if it_index > 0 {
                    segs[i_vline].intersections[it_index - 1].consumed_perimeter_right = true;
                }
                i_intersection = i_vertical;
                continue;
            }

            // No way to continue the current polyline. Take the rest of the
            // line up to the outer contour; this finishes the polyline.
            if going_up {
                it_index += 1;
            } else {
                it_index = it_index.saturating_sub(1);
            }
        }

        // Finish the current vertical line.
        let finish_index = it_index.min(segs[i_vline].intersections.len() - 1);
        let vline_pos = segs[i_vline].pos;
        let finish_pos = segs[i_vline].intersections[finish_index].pos();
        if let Some(polyline) = polylines_out.last_mut() {
            polyline.push(Point2 {
                x: vline_pos,
                y: finish_pos,
            });
            remove_duplicate_consecutive(polyline);
            if polyline.len() <= 1
                || (polyline.len() == 2
                    && (polyline[0].x - polyline[1].x).abs() < SCALED_EPSILON_UNITS
                    && (polyline[0].y - polyline[1].y).abs() < SCALED_EPSILON_UNITS)
            {
                polylines_out.pop();
            }
        }
        i_intersection = -1;
    }
}

fn pinch_contours_insert_phony_outer_intersections(segs: &mut [SegmentedIntersectionLine]) {
    for i_vline in 1..segs.len() {
        if segs[i_vline].intersections.is_empty() {
            continue;
        }
        let mut insert_after: Vec<usize> = Vec::new();
        {
            let il = &segs[i_vline];
            if il.intersections.len() < 2 {
                continue;
            }
            let end = il.intersections.len() - 1;
            let mut it = 1usize;
            while it < end {
                if il.intersections[it].ty == InterType::OuterHigh {
                    it += 1;
                    it += 1;
                } else {
                    let hi = it;
                    it += 1;
                    let lo2 = it;
                    if lo2 < il.intersections.len()
                        && il.intersections[lo2].ty == InterType::InnerLow
                    {
                        let up = il.intersections[hi].vertical_up();
                        let dn = il.intersections[lo2].vertical_down();
                        let pinched = dn + 1 != up;
                        if pinched {
                            insert_after.push(hi);
                        }
                    }
                    it += 1;
                }
            }
        }
        if insert_after.is_empty() {
            continue;
        }
        let old = segs[i_vline].intersections.clone();
        let mut map = vec![0usize; old.len()];
        let mut temp: Vec<SegmentIntersection> = Vec::new();
        let mut i = 0usize;
        for idx_after in insert_after {
            while i <= idx_after && i < old.len() {
                map[i] = temp.len();
                temp.push(old[i]);
                i += 1;
            }
            let pos = (temp.last().map_or(0, SegmentIntersection::pos) + old[i].pos()) / 2;
            temp.push(phony_outer_intersection(InterType::OuterHigh, pos));
            temp.push(phony_outer_intersection(InterType::OuterLow, pos));
        }
        while i < old.len() {
            map[i] = temp.len();
            temp.push(old[i]);
            i += 1;
        }
        segs[i_vline].intersections = temp;
        for ip in &mut segs[i_vline].intersections {
            if ip.has_left_vertical() {
                ip.prev_on_contour = map[ip.prev_on_contour as usize] as i32;
            }
            if ip.has_right_vertical() {
                ip.next_on_contour = map[ip.next_on_contour as usize] as i32;
            }
        }
        for ip in &mut segs[i_vline - 1].intersections {
            if ip.has_right_horizontal() {
                ip.next_on_contour = map[ip.next_on_contour as usize] as i32;
            }
        }
        if i_vline + 1 < segs.len() {
            for ip in &mut segs[i_vline + 1].intersections {
                if ip.has_left_horizontal() {
                    ip.prev_on_contour = map[ip.prev_on_contour as usize] as i32;
                }
            }
        }
    }
}

fn end_of_vertical_run_raw(il: &SegmentedIntersectionLine, start_idx: usize) -> usize {
    let mut idx = start_idx;
    loop {
        idx += 1;
        if idx >= il.intersections.len() {
            return il.intersections.len() - 1;
        }
        if il.intersections[idx].ty == InterType::OuterHigh {
            break;
        }
    }
    if idx > start_idx && il.intersections[idx - 1].is_inner() {
        idx -= 1;
    }
    idx
}

fn end_of_vertical_run(il: &SegmentedIntersectionLine, start_idx: usize) -> usize {
    let mut end_idx = end_of_vertical_run_raw(il, start_idx);
    loop {
        let end = il.intersections[end_idx];
        let up = end.vertical_up();
        if up == -1 {
            break;
        }
        let quality = if end.has_left_vertical_up() {
            end.prev_on_contour_quality
        } else {
            end.next_on_contour_quality
        };
        if quality != LinkQuality::Valid {
            break;
        }
        end_idx = end_of_vertical_run_raw(il, up as usize);
    }
    end_idx
}

fn vertical_run_bottom(il: &SegmentedIntersectionLine, start_idx: usize) -> usize {
    let mut idx = start_idx;
    loop {
        while il.intersections[idx].ty != InterType::InnerLow {
            idx -= 1;
        }
        if idx > 0 && il.intersections[idx - 1].ty == InterType::InnerHigh {
            idx -= 1;
        } else {
            let it = il.intersections[idx];
            let down = it.vertical_down();
            if down == -1 || it.vertical_down_quality() != LinkQuality::Valid {
                break;
            }
            idx = down as usize;
        }
    }
    idx
}

fn vertical_run_top(il: &SegmentedIntersectionLine, start_idx: usize) -> usize {
    let mut idx = start_idx;
    loop {
        while idx < il.intersections.len() && il.intersections[idx].ty != InterType::InnerHigh {
            idx += 1;
        }
        if idx + 1 < il.intersections.len() && il.intersections[idx + 1].ty == InterType::InnerLow {
            idx += 1;
        } else {
            let it = il.intersections[idx];
            let up = it.vertical_up();
            if up == -1 || it.vertical_up_quality() != LinkQuality::Valid {
                break;
            }
            idx = up as usize;
        }
    }
    idx
}

#[derive(Clone, Copy)]
struct MonotonicBoundary {
    vline: i32,
    low: i32,
    high: i32,
}

#[derive(Clone)]
struct MonotonicRegion {
    left: MonotonicBoundary,
    right: MonotonicBoundary,
    len1: f32,
    len2: f32,
    flips: bool,
    left_neighbors: Vec<usize>,
    right_neighbors: Vec<usize>,
}

impl MonotonicRegion {
    fn length(&self, region_flipped: bool) -> f32 {
        if region_flipped {
            self.len2
        } else {
            self.len1
        }
    }

    fn left_intersection_point(&self, region_flipped: bool) -> usize {
        if region_flipped {
            self.left.high as usize
        } else {
            self.left.low as usize
        }
    }

    fn right_intersection_point(&self, region_flipped: bool) -> usize {
        if region_flipped == self.flips {
            self.right.low as usize
        } else {
            self.right.high as usize
        }
    }
}

fn overlap_bottom(
    start: usize,
    end: usize,
    vline_this: &SegmentedIntersectionLine,
    vline_other: &SegmentedIntersectionLine,
    side_left: bool,
) -> Option<usize> {
    let mut it = start;
    loop {
        let cur = vline_this.intersections[it];
        if cur.is_inner() {
            let i = if side_left {
                cur.left_horizontal()
            } else {
                cur.right_horizontal()
            };
            if i != -1 {
                return Some(vertical_run_bottom(vline_other, i as usize));
            }
            if it == end {
                return None;
            }
        }
        if cur.ty != InterType::InnerHigh {
            if it >= vline_this.intersections.len() - 1 {
                return None;
            }
            it += 1;
        } else if it + 1 < vline_this.intersections.len()
            && vline_this.intersections[it + 1].ty == InterType::InnerLow
        {
            it += 1;
        } else {
            let up = cur.vertical_up();
            if up == -1 || cur.vertical_up_quality() != LinkQuality::Valid {
                return None;
            }
            it = up as usize;
        }
    }
}

fn overlap_top(
    start: usize,
    end: usize,
    vline_this: &SegmentedIntersectionLine,
    vline_other: &SegmentedIntersectionLine,
    side_left: bool,
) -> Option<usize> {
    let mut it = end;
    loop {
        let cur = vline_this.intersections[it];
        if cur.is_inner() {
            let i = if side_left {
                cur.left_horizontal()
            } else {
                cur.right_horizontal()
            };
            if i != -1 {
                return Some(vertical_run_top(vline_other, i as usize));
            }
            if it == start {
                return None;
            }
        }
        if cur.ty != InterType::InnerLow {
            if it == 0 {
                return None;
            }
            it -= 1;
        } else if it > 0 && vline_this.intersections[it - 1].ty == InterType::InnerHigh {
            it -= 1;
        } else {
            let down = cur.vertical_down();
            if down == -1 || cur.vertical_down_quality() != LinkQuality::Valid {
                return None;
            }
            it = down as usize;
        }
    }
}

fn left_overlap(
    start: usize,
    end: usize,
    vline_this: &SegmentedIntersectionLine,
    vline_left: &SegmentedIntersectionLine,
) -> Option<(usize, usize)> {
    let first = overlap_bottom(start, end, vline_this, vline_left, true)?;
    let second = overlap_top(start, end, vline_this, vline_left, true)?;
    Some((first, second))
}

fn right_overlap(
    start: usize,
    end: usize,
    vline_this: &SegmentedIntersectionLine,
    vline_right: &SegmentedIntersectionLine,
) -> Option<(usize, usize)> {
    let first = overlap_bottom(start, end, vline_this, vline_right, false)?;
    let second = overlap_top(start, end, vline_this, vline_right, false)?;
    Some((first, second))
}

fn generate_montonous_regions(segs: &mut [SegmentedIntersectionLine]) -> Vec<MonotonicRegion> {
    let mut monotonic_regions = Vec::new();
    for i_vline_seed in 0..segs.len() {
        let mut i_intersection_seed = 1usize;
        loop {
            {
                let il = &segs[i_vline_seed];
                if i_intersection_seed + 1 >= il.intersections.len() {
                    break;
                }
                while i_intersection_seed < il.intersections.len()
                    && il.intersections[i_intersection_seed].ty != InterType::InnerLow
                {
                    i_intersection_seed += 1;
                }
                if i_intersection_seed >= il.intersections.len() {
                    break;
                }
            }
            let start_idx = i_intersection_seed;
            let end_idx = end_of_vertical_run(&segs[i_vline_seed], start_idx);
            if !segs[i_vline_seed].intersections[start_idx].consumed_vertical_up {
                let mut region = MonotonicRegion {
                    left: MonotonicBoundary {
                        vline: i_vline_seed as i32,
                        low: start_idx as i32,
                        high: end_idx as i32,
                    },
                    right: MonotonicBoundary {
                        vline: i_vline_seed as i32,
                        low: start_idx as i32,
                        high: end_idx as i32,
                    },
                    len1: 0.0,
                    len2: 0.0,
                    flips: false,
                    left_neighbors: Vec::new(),
                    right_neighbors: Vec::new(),
                };
                segs[i_vline_seed].intersections[start_idx].consumed_vertical_up = true;
                let mut num_lines = 1usize;
                let mut left = (start_idx, end_idx);
                let mut i_vline = i_vline_seed;
                while i_vline + 1 < segs.len() {
                    i_vline += 1;
                    let right = right_overlap(left.0, left.1, &segs[i_vline - 1], &segs[i_vline]);
                    let Some(mut right) = right else {
                        break;
                    };
                    let right_top_first = vertical_run_top(&segs[i_vline], right.0);
                    if right_top_first != right.1 {
                        break;
                    }
                    let right_left =
                        left_overlap(right.0, right.1, &segs[i_vline], &segs[i_vline - 1]);
                    if right_left != Some(left) {
                        break;
                    }
                    region.right.vline = i_vline as i32;
                    region.right.low = right.0 as i32;
                    region.right.high = right.1 as i32;
                    segs[i_vline].intersections[right.0].consumed_vertical_up = true;
                    num_lines += 1;
                    left = right;
                    let _ = &mut right;
                }
                region.flips = (num_lines & 1) != 0;
                monotonic_regions.push(region);
            }
            i_intersection_seed = end_idx + 1;
        }
    }
    monotonic_regions
}

fn monotonous_region_path_length(
    region: &MonotonicRegion,
    dir: bool,
    poly_with_offset: &ExPolygonWithOffset,
    segs: &[SegmentedIntersectionLine],
) -> f32 {
    let mut i_intersection = region.left_intersection_point(dir);
    let mut i_vline = region.left.vline as usize;
    let mut total_length = 0.0f64;
    let mut no_perimeter = false;
    let mut last_point = (0.0f64, 0.0f64);
    loop {
        let vline = &segs[i_vline];
        let mut it = i_intersection;
        let going_up = vline.intersections[it].is_low();
        if no_perimeter {
            let other = if going_up { it - 1 } else { it + 1 };
            let dx = last_point.0 - vline.pos as f64;
            let dy = last_point.1 - vline.intersections[other].pos() as f64;
            total_length += (dx * dx + dy * dy).sqrt();
        }
        let mut iright = vline.intersections[it].right_horizontal();
        if going_up {
            loop {
                loop {
                    it += 1;
                    let rh = vline.intersections[it].right_horizontal();
                    if rh > iright {
                        iright = rh;
                    }
                    if !(vline.intersections[it].ty != InterType::InnerHigh
                        || (it + 1 < vline.intersections.len()
                            && vline.intersections[it + 1].ty != InterType::OuterHigh))
                    {
                        break;
                    }
                }
                let inext = vline.intersections[it].vertical_up();
                if inext == -1
                    || vline.intersections[it].vertical_up_quality() != LinkQuality::Valid
                {
                    break;
                }
                it = inext as usize;
            }
        } else {
            loop {
                loop {
                    it -= 1;
                    let rh = vline.intersections[it].right_horizontal();
                    if rh != -1 {
                        iright = rh;
                    }
                    if !(vline.intersections[it].ty != InterType::InnerLow
                        || (it > 0 && vline.intersections[it - 1].ty != InterType::OuterLow))
                    {
                        break;
                    }
                }
                let inext = vline.intersections[it].vertical_down();
                if inext == -1
                    || vline.intersections[it].vertical_down_quality() != LinkQuality::Valid
                {
                    break;
                }
                it = inext as usize;
            }
        }

        if i_vline == region.right.vline as usize {
            break;
        }
        let inext = vline.intersections[it].right_horizontal();
        let vline_right = &segs[i_vline + 1];
        let right_idx = if going_up {
            vertical_run_top(vline_right, iright as usize)
        } else {
            vertical_run_bottom(vline_right, iright as usize)
        };
        i_intersection = right_idx;
        if inext == i_intersection as i32
            && vline.intersections[it].next_on_contour_quality == LinkQuality::Valid
        {
            total_length += 0.5
                * measure_perimeter_horizontal_segment_length(
                    poly_with_offset,
                    segs,
                    i_vline,
                    it,
                    inext as usize,
                );
            no_perimeter = false;
        } else {
            let outer_idx = if going_up { it + 1 } else { it - 1 };
            last_point = (
                vline.pos as f64,
                vline.intersections[outer_idx].pos() as f64,
            );
            no_perimeter = true;
        }
        i_vline += 1;
    }
    (total_length / slicer_ir::UNITS_PER_MM) as f32
}

fn connect_monotonic_regions(
    regions: &mut [MonotonicRegion],
    poly_with_offset: &ExPolygonWithOffset,
    segs: &[SegmentedIntersectionLine],
) {
    // Map from low intersection (vline, intersection index) to region.
    let mut start_map: Vec<((i32, i32), usize)> = regions
        .iter()
        .enumerate()
        .map(|(i, r)| ((r.left.vline, r.left.low), i))
        .collect();
    let mut end_map: Vec<((i32, i32), usize)> = regions
        .iter()
        .enumerate()
        .map(|(i, r)| ((r.right.vline, r.right.low), i))
        .collect();
    start_map.sort_by_key(|entry| entry.0);
    end_map.sort_by_key(|entry| entry.0);

    let find_end = |map: &[((i32, i32), usize)], key: (i32, i32)| -> Option<usize> {
        map.binary_search_by_key(&key, |entry| entry.0)
            .ok()
            .map(|idx| map[idx].1)
    };
    let find_start = |map: &[((i32, i32), usize)], key: (i32, i32)| -> Option<usize> {
        map.binary_search_by_key(&key, |entry| entry.0)
            .ok()
            .map(|idx| map[idx].1)
    };

    let mut left_additions: Vec<(usize, usize)> = Vec::new();
    let mut right_additions: Vec<(usize, usize)> = Vec::new();
    for (region_idx, region) in regions.iter().enumerate() {
        if region.left.vline > 0 {
            let vline = &segs[region.left.vline as usize];
            let vline_left = &segs[region.left.vline as usize - 1];
            if let Some((mut lbegin, lend)) = left_overlap(
                region.left.low as usize,
                region.left.high as usize,
                vline,
                vline_left,
            ) {
                loop {
                    let key = (region.left.vline - 1, lbegin as i32);
                    if let Some(target) = find_end(&end_map, key) {
                        right_additions.push((target, region_idx));
                    }
                    let mut lnext = vertical_run_top(vline_left, lbegin);
                    if lnext == lend {
                        break;
                    }
                    while vline_left.intersections[lnext].ty != InterType::InnerLow {
                        lnext += 1;
                    }
                    lbegin = lnext;
                }
            }
        }
        if region.right.vline + 1 < segs.len() as i32 {
            let vline = &segs[region.right.vline as usize];
            let vline_right = &segs[region.right.vline as usize + 1];
            if let Some((mut rbegin, rend)) = right_overlap(
                region.right.low as usize,
                region.right.high as usize,
                vline,
                vline_right,
            ) {
                loop {
                    let key = (region.right.vline + 1, rbegin as i32);
                    if let Some(target) = find_start(&start_map, key) {
                        left_additions.push((target, region_idx));
                    }
                    let mut rnext = vertical_run_top(vline_right, rbegin);
                    if rnext == rend {
                        break;
                    }
                    while vline_right.intersections[rnext].ty != InterType::InnerLow {
                        rnext += 1;
                    }
                    rbegin = rnext;
                }
            }
        }
    }
    for (target, source) in right_additions {
        if !regions[target].right_neighbors.contains(&source) {
            regions[target].right_neighbors.push(source);
        }
    }
    for (target, source) in left_additions {
        if !regions[target].left_neighbors.contains(&source) {
            regions[target].left_neighbors.push(source);
        }
    }
    for region in regions.iter_mut() {
        region.left_neighbors.sort_unstable();
        region.right_neighbors.sort_unstable();
    }
    // Enforce symmetry.
    let mut extra_right: Vec<(usize, usize)> = Vec::new();
    let mut extra_left: Vec<(usize, usize)> = Vec::new();
    for (idx, region) in regions.iter().enumerate() {
        for &neighbor in &region.left_neighbors {
            if !regions[neighbor].right_neighbors.contains(&idx) {
                extra_right.push((neighbor, idx));
            }
        }
        for &neighbor in &region.right_neighbors {
            if !regions[neighbor].left_neighbors.contains(&idx) {
                extra_left.push((neighbor, idx));
            }
        }
    }
    for (target, source) in extra_right {
        if !regions[target].right_neighbors.contains(&source) {
            regions[target].right_neighbors.push(source);
            regions[target].right_neighbors.sort_unstable();
        }
    }
    for (target, source) in extra_left {
        if !regions[target].left_neighbors.contains(&source) {
            regions[target].left_neighbors.push(source);
            regions[target].left_neighbors.sort_unstable();
        }
    }

    for idx in 0..regions.len() {
        let len1 = monotonous_region_path_length(&regions[idx], false, poly_with_offset, segs);
        let len2 = monotonous_region_path_length(&regions[idx], true, poly_with_offset, segs);
        if len1 > len2 {
            regions[idx].len1 = len1 - len2;
            regions[idx].len2 = 0.0;
        } else {
            regions[idx].len2 = len2 - len1;
            regions[idx].len1 = 0.0;
        }
    }
}

fn monotonic_3_opt(_path: &mut [MonotonicRegionLink], _segs: &[SegmentedIntersectionLine]) {
    // Canonical `monotonic_3_opt` is a documented no-op in this revision
    // (lexicographic 3-opt was left as a comment); kept for parity of the call
    // site.
}

#[derive(Clone, Copy)]
struct AntPath {
    length: f32,
    visibility: f32,
    pheromone: f32,
}

struct AntPathMatrix {
    regions_len: usize,
    matrix: Vec<AntPath>,
}

impl AntPathMatrix {
    fn new(regions_len: usize, initial_pheromone: f32) -> Self {
        Self {
            regions_len,
            matrix: vec![
                AntPath {
                    length: -1.0,
                    visibility: -1.0,
                    pheromone: initial_pheromone,
                };
                regions_len * regions_len * 4
            ],
        }
    }

    fn update_initial_pheromone(&mut self, initial_pheromone: f32) {
        for ap in &mut self.matrix {
            ap.pheromone = initial_pheromone;
        }
    }

    fn index(&self, from: usize, flipped_from: bool, to: usize, flipped_to: bool) -> usize {
        let row = 2 * from + usize::from(flipped_from);
        let col = 2 * to + usize::from(flipped_to);
        row * self.regions_len * 2 + col
    }

    fn path(
        &mut self,
        regions: &[MonotonicRegion],
        poly_with_offset: &ExPolygonWithOffset,
        segs: &[SegmentedIntersectionLine],
        from: usize,
        flipped_from: bool,
        to: usize,
        flipped_to: bool,
    ) -> usize {
        let idx = self.index(from, flipped_from, to, flipped_to);
        if self.matrix[idx].length == -1.0 {
            let region_from = &regions[from];
            let region_to = &regions[to];
            let i_from = region_from.right_intersection_point(flipped_from);
            let i_to = region_to.left_intersection_point(flipped_to);
            let vline_from = &segs[region_from.right.vline as usize];
            let vline_to = &segs[region_to.left.vline as usize];
            let mut length = -1.0f64;
            if region_from.right.vline + 1 == region_from.left.vline {
                let i_right = vline_from.intersections[i_from].right_horizontal();
                if i_right == i_to as i32
                    && vline_from.intersections[i_from].next_on_contour_quality
                        == LinkQuality::Valid
                {
                    length = measure_perimeter_horizontal_segment_length(
                        poly_with_offset,
                        segs,
                        region_from.right.vline as usize,
                        i_from,
                        i_to,
                    ) / slicer_ir::UNITS_PER_MM;
                }
            }
            if length < 0.0 {
                let dx = (vline_to.pos - vline_from.pos) as f64;
                let dy = (vline_to.intersections[i_to].pos()
                    - vline_from.intersections[i_from].pos()) as f64;
                length = (dx * dx + dy * dy).sqrt() / slicer_ir::UNITS_PER_MM;
            }
            let length_f32 = length as f32;
            let path = &mut self.matrix[idx];
            path.length = length_f32;
            path.visibility = 1.0 / (length_f32 + 1e-4f32);
        }
        idx
    }
}

#[derive(Clone, Copy)]
struct MonotonicRegionLink {
    region: usize,
    flipped: bool,
    next: Option<usize>,
    next_flipped: Option<usize>,
}

fn monotonic_region_link_new(region: usize, flipped: bool) -> MonotonicRegionLink {
    MonotonicRegionLink {
        region,
        flipped,
        next: None,
        next_flipped: None,
    }
}

#[derive(Clone, Copy)]
struct NextCandidate {
    region: usize,
    link: usize,
    link_flipped: usize,
    probability: f32,
    dir: bool,
}

fn path_probability(path: &AntPath) -> f32 {
    path.pheromone.powf(1.0) * path.visibility.powf(2.0)
}

fn chain_monotonic_regions(
    regions: &[MonotonicRegion],
    poly_with_offset: &ExPolygonWithOffset,
    segs: &[SegmentedIntersectionLine],
    rng: &mut Mt19937_64,
) -> Vec<MonotonicRegionLink> {
    let n = regions.len();
    let mut left_neighbors_unprocessed: Vec<i32> = vec![1; n];
    let mut queue: Vec<usize> = Vec::new();
    for (idx, region) in regions.iter().enumerate() {
        if region.left_neighbors.is_empty() {
            queue.push(idx);
        } else {
            left_neighbors_unprocessed[idx] += region.left_neighbors.len() as i32;
        }
    }
    let left_neighbors_unprocessed_initial = left_neighbors_unprocessed.clone();
    let queue_initial = queue.clone();

    let mut path: Vec<MonotonicRegionLink> = Vec::new();
    let mut best_path: Vec<MonotonicRegionLink> = Vec::new();
    let mut best_path_length = f32::MAX;

    const NUM_ROUNDS: usize = 25;
    const NUM_ROUNDS_NO_CHANGE_EXIT: usize = 8;
    let num_ants = n.min(10);
    let mut pheromone_initial_deposit = 0.5f32;
    const PHEROMONE_EVAPORATION: f32 = 0.1;
    const PHEROMONE_DIVERSIFICATION: f32 = 0.1;
    const PROBABILITY_TAKE_BEST: f32 = 0.9;

    let mut path_matrix = AntPathMatrix::new(n, pheromone_initial_deposit);

    // Initial greedy path.
    {
        queue = queue_initial.clone();
        left_neighbors_unprocessed = left_neighbors_unprocessed_initial.clone();
        let first = *queue.last().expect("queue non-empty");
        let mut path_end = monotonic_region_link_new(first, false);
        queue.pop();
        left_neighbors_unprocessed[first] -= 1;

        let mut total_length = regions[first].length(false);
        while !queue.is_empty() || !regions[path_end.region].right_neighbors.is_empty() {
            let region_idx = path_end.region;
            let dir = path_end.flipped;
            let mut next_candidate = NextCandidate {
                region: usize::MAX,
                link: 0,
                link_flipped: 0,
                probability: 0.0,
                dir: false,
            };
            let right_neighbors = regions[region_idx].right_neighbors.clone();
            for next in right_neighbors {
                if left_neighbors_unprocessed[next] == 2 {
                    let idx1 = path_matrix.path(
                        regions,
                        poly_with_offset,
                        segs,
                        region_idx,
                        dir,
                        next,
                        false,
                    );
                    let v1 = path_matrix.matrix[idx1].visibility;
                    if v1 > next_candidate.probability {
                        next_candidate = NextCandidate {
                            region: next,
                            link: idx1,
                            link_flipped: idx1,
                            probability: v1,
                            dir: false,
                        };
                    }
                    let idx2 = path_matrix.path(
                        regions,
                        poly_with_offset,
                        segs,
                        region_idx,
                        dir,
                        next,
                        true,
                    );
                    let v2 = path_matrix.matrix[idx2].visibility;
                    if v2 > next_candidate.probability {
                        next_candidate = NextCandidate {
                            region: next,
                            link: idx2,
                            link_flipped: idx2,
                            probability: v2,
                            dir: true,
                        };
                    }
                }
            }
            let from_queue = next_candidate.probability == 0.0;
            if from_queue {
                for &next in &queue {
                    let idx1 = path_matrix.path(
                        regions,
                        poly_with_offset,
                        segs,
                        region_idx,
                        dir,
                        next,
                        false,
                    );
                    let v1 = path_matrix.matrix[idx1].visibility;
                    if v1 > next_candidate.probability {
                        next_candidate = NextCandidate {
                            region: next,
                            link: idx1,
                            link_flipped: idx1,
                            probability: v1,
                            dir: false,
                        };
                    }
                    let idx2 = path_matrix.path(
                        regions,
                        poly_with_offset,
                        segs,
                        region_idx,
                        dir,
                        next,
                        true,
                    );
                    let v2 = path_matrix.matrix[idx2].visibility;
                    if v2 > next_candidate.probability {
                        next_candidate = NextCandidate {
                            region: next,
                            link: idx2,
                            link_flipped: idx2,
                            probability: v2,
                            dir: true,
                        };
                    }
                }
            }
            let right_neighbors = regions[region_idx].right_neighbors.clone();
            for next in right_neighbors {
                left_neighbors_unprocessed[next] -= 1;
                if left_neighbors_unprocessed[next] == 1 && next_candidate.region != next {
                    queue.push(next);
                }
            }
            if from_queue {
                if let Some(pos) = queue.iter().position(|&x| x == next_candidate.region) {
                    let last = queue.pop().expect("queue non-empty");
                    if pos < queue.len() {
                        queue[pos] = last;
                    }
                }
            }
            assert!(next_candidate.region != usize::MAX);
            let next_region = next_candidate.region;
            let next_dir = next_candidate.dir;
            let link_idx = path_matrix.path(
                regions,
                poly_with_offset,
                segs,
                path_end.region,
                path_end.flipped,
                next_region,
                next_dir,
            );
            total_length +=
                regions[next_region].length(next_dir) + path_matrix.matrix[link_idx].length;
            path_end = monotonic_region_link_new(next_region, next_dir);
            left_neighbors_unprocessed[next_region] = 0;
        }
        pheromone_initial_deposit = 0.1f32 / total_length;
        path_matrix.update_initial_pheromone(pheromone_initial_deposit);
    }

    let mut num_rounds_no_change = 0usize;
    let mut round = 0usize;
    while round < NUM_ROUNDS && num_rounds_no_change < NUM_ROUNDS_NO_CHANGE_EXIT {
        let mut improved = false;
        for _ant in 0..num_ants {
            path.clear();
            queue = queue_initial.clone();
            left_neighbors_unprocessed = left_neighbors_unprocessed_initial.clone();
            let first_idx = uniform_index(rng, queue.len());
            let first_region = queue[first_idx];
            path.push(monotonic_region_link_new(
                first_region,
                rng.next_u64() > Mt19937_64::max() / 2,
            ));
            queue[first_idx] = *queue.last().expect("queue non-empty");
            queue.pop();
            left_neighbors_unprocessed[first_region] -= 1;

            while !queue.is_empty()
                || !regions[path.last().unwrap().region]
                    .right_neighbors
                    .is_empty()
            {
                // Note: `path` is mutated inside the loop; the canonical loop
                // condition re-reads the current tail's right neighbors.
                let region_idx = path.last().unwrap().region;
                let dir = path.last().unwrap().flipped;
                let mut next_candidates: Vec<NextCandidate> = Vec::new();
                let right_neighbors = regions[region_idx].right_neighbors.clone();
                for next in right_neighbors {
                    let unprocessed = &mut left_neighbors_unprocessed[next];
                    assert!(*unprocessed > 1);
                    *unprocessed -= 1;
                    if *unprocessed == 1 {
                        let idx1 = path_matrix.index(region_idx, dir, next, false);
                        let idx1_flipped = path_matrix.index(region_idx, !dir, next, true);
                        let idx2 = path_matrix.index(region_idx, dir, next, true);
                        let idx2_flipped = path_matrix.index(region_idx, !dir, next, false);
                        // Ensure paths are computed lazily as canonical does.
                        path_matrix.path(
                            regions,
                            poly_with_offset,
                            segs,
                            region_idx,
                            dir,
                            next,
                            false,
                        );
                        path_matrix.path(
                            regions,
                            poly_with_offset,
                            segs,
                            region_idx,
                            !dir,
                            next,
                            true,
                        );
                        path_matrix.path(
                            regions,
                            poly_with_offset,
                            segs,
                            region_idx,
                            dir,
                            next,
                            true,
                        );
                        path_matrix.path(
                            regions,
                            poly_with_offset,
                            segs,
                            region_idx,
                            !dir,
                            next,
                            false,
                        );
                        let p1 = path_probability(&path_matrix.matrix[idx1]);
                        let p2 = path_probability(&path_matrix.matrix[idx2]);
                        next_candidates.push(NextCandidate {
                            region: next,
                            link: idx1,
                            link_flipped: idx1_flipped,
                            probability: p1,
                            dir: false,
                        });
                        next_candidates.push(NextCandidate {
                            region: next,
                            link: idx2,
                            link_flipped: idx2_flipped,
                            probability: p2,
                            dir: true,
                        });
                    }
                }
                let num_direct_neighbors = next_candidates.len();
                if num_direct_neighbors == 0 {
                    for &next in &queue {
                        assert_eq!(left_neighbors_unprocessed[next], 1);
                        let idx1 = path_matrix.index(region_idx, dir, next, false);
                        let idx1_flipped = path_matrix.index(region_idx, !dir, next, true);
                        let idx2 = path_matrix.index(region_idx, dir, next, true);
                        let idx2_flipped = path_matrix.index(region_idx, !dir, next, false);
                        path_matrix.path(
                            regions,
                            poly_with_offset,
                            segs,
                            region_idx,
                            dir,
                            next,
                            false,
                        );
                        path_matrix.path(
                            regions,
                            poly_with_offset,
                            segs,
                            region_idx,
                            !dir,
                            next,
                            true,
                        );
                        path_matrix.path(
                            regions,
                            poly_with_offset,
                            segs,
                            region_idx,
                            dir,
                            next,
                            true,
                        );
                        path_matrix.path(
                            regions,
                            poly_with_offset,
                            segs,
                            region_idx,
                            !dir,
                            next,
                            false,
                        );
                        let p1 = path_probability(&path_matrix.matrix[idx1]);
                        let p2 = path_probability(&path_matrix.matrix[idx2]);
                        next_candidates.push(NextCandidate {
                            region: next,
                            link: idx1,
                            link_flipped: idx1_flipped,
                            probability: p1,
                            dir: false,
                        });
                        next_candidates.push(NextCandidate {
                            region: next,
                            link: idx2,
                            link_flipped: idx2_flipped,
                            probability: p2,
                            dir: true,
                        });
                    }
                }
                let dice = rng.next_u64() as f32 / Mt19937_64::max() as f32;
                let take_index = if dice < PROBABILITY_TAKE_BEST {
                    let mut best = 0usize;
                    for (i, cand) in next_candidates.iter().enumerate() {
                        if cand.probability > next_candidates[best].probability {
                            best = i;
                        }
                    }
                    best
                } else {
                    let total_probability: f32 =
                        next_candidates.iter().map(|c| c.probability).sum();
                    let mut probability_threshold =
                        rng.next_u64() as f32 * total_probability / Mt19937_64::max() as f32;
                    let mut chosen = next_candidates.len() - 1;
                    for (i, cand) in next_candidates.iter().enumerate() {
                        probability_threshold -= cand.probability;
                        if probability_threshold <= 0.0 {
                            chosen = i;
                            break;
                        }
                    }
                    chosen
                };
                let take = next_candidates[take_index];
                for cand in &next_candidates[..num_direct_neighbors] {
                    if (queue.is_empty() || cand.region != *queue.last().unwrap())
                        && cand.region != take.region
                    {
                        queue.push(cand.region);
                    }
                }
                if take_index >= num_direct_neighbors {
                    if let Some(pos) = queue.iter().position(|&x| x == take.region) {
                        let last = queue.pop().expect("queue non-empty");
                        if pos < queue.len() {
                            queue[pos] = last;
                        }
                    }
                }
                let last = path.last_mut().unwrap();
                last.next = Some(take.link);
                last.next_flipped = Some(take.link_flipped);
                path.push(monotonic_region_link_new(take.region, take.dir));
                path_matrix.matrix[take.link].pheromone = (1.0 - PHEROMONE_DIVERSIFICATION)
                    * path_matrix.matrix[take.link].pheromone
                    + PHEROMONE_DIVERSIFICATION * pheromone_initial_deposit;
                left_neighbors_unprocessed[take.region] = 0;
            }

            monotonic_3_opt(&mut path, segs);

            let mut path_length = path.last().unwrap().region;
            let last_link = *path.last().unwrap();
            let mut length = regions[path_length].length(last_link.flipped);
            path_length = 0;
            let _ = path_length;
            for i in 0..path.len().saturating_sub(1) {
                let link = path[i];
                let next = path[i + 1];
                let matrix_idx = path_matrix.path(
                    regions,
                    poly_with_offset,
                    segs,
                    link.region,
                    link.flipped,
                    next.region,
                    next.flipped,
                );
                length += regions[link.region].length(link.flipped)
                    + path_matrix.matrix[matrix_idx].length;
            }
            if length < best_path_length {
                best_path_length = length;
                std::mem::swap(&mut best_path, &mut path);
                if length == 0.0 {
                    return best_path;
                }
                improved = true;
            }
        }

        let total_cost = best_path_length + 1e-4;
        for link in path.iter_mut() {
            if let Some(next_idx) = link.next {
                path_matrix.matrix[next_idx].pheromone = (1.0 - PHEROMONE_EVAPORATION)
                    * path_matrix.matrix[next_idx].pheromone
                    + PHEROMONE_EVAPORATION / total_cost;
            }
        }
        if improved {
            num_rounds_no_change = 0;
        } else {
            num_rounds_no_change += 1;
        }
        round += 1;
    }
    best_path
}

fn finish_polyline(polyline: &mut Option<Vec<Point2>>, polylines_out: &mut Vec<Vec<Point2>>) {
    if let Some(points) = polyline.take() {
        let mut pts = points;
        remove_duplicate_consecutive(&mut pts);
        let remove_last = pts.len() <= 1
            || (pts.len() == 2
                && (pts[0].x - pts[1].x).abs() < SCALED_EPSILON_UNITS
                && (pts[0].y - pts[1].y).abs() < SCALED_EPSILON_UNITS);
        polylines_out.push(pts);
        if remove_last {
            polylines_out.pop();
        } else if polylines_out.len() >= 2 {
            let last_front = polylines_out[polylines_out.len() - 1][0];
            let prev_back = *polylines_out[polylines_out.len() - 2].last().unwrap();
            if (last_front.x - prev_back.x).abs() < SCALED_EPSILON_UNITS
                && (last_front.y - prev_back.y).abs() < SCALED_EPSILON_UNITS
            {
                let merged_back = Point2 {
                    x: (prev_back.x + last_front.x) / 2,
                    y: (prev_back.y + last_front.y) / 2,
                };
                let last = polylines_out.pop().unwrap();
                let prev = polylines_out.last_mut().unwrap();
                *prev.last_mut().unwrap() = merged_back;
                prev.extend_from_slice(&last[1..]);
            }
        }
    }
}

fn polylines_from_paths(
    path: &[MonotonicRegionLink],
    regions: &[MonotonicRegion],
    poly_with_offset: &ExPolygonWithOffset,
    segs: &[SegmentedIntersectionLine],
    polylines_out: &mut Vec<Vec<Point2>>,
) {
    let mut polyline: Option<Vec<Point2>> = None;

    for (seg_idx, path_segment) in path.iter().enumerate() {
        let region = &regions[path_segment.region];
        let dir = path_segment.flipped;
        let mut i_intersection = region.left_intersection_point(dir) as i32;
        let mut i_vline = region.left.vline;

        if polyline.is_some() && seg_idx > 0 {
            let prev_segment = &path[seg_idx - 1];
            let region_prev = &regions[prev_segment.region];
            let dir_prev = prev_segment.flipped;
            let i_vline_prev = region_prev.right.vline;
            let vline_prev = &segs[i_vline_prev as usize];
            let i_intersection_prev = region_prev.right_intersection_point(dir_prev) as i32;
            let ip_prev = vline_prev.intersections[i_intersection_prev as usize];
            let mut extended = false;
            if i_vline_prev + 1 == i_vline
                && ip_prev.right_horizontal() == i_intersection
                && ip_prev.next_on_contour_quality == LinkQuality::Valid
            {
                let mut points = polyline.take().unwrap();
                emit_perimeter_prev_next_segment(
                    poly_with_offset,
                    segs,
                    i_vline_prev as usize,
                    ip_prev.i_contour,
                    i_intersection_prev as usize,
                    i_intersection as usize,
                    &mut points,
                    true,
                );
                polyline = Some(points);
                extended = true;
            }
            if !extended {
                let mut points = polyline.take().unwrap();
                let mut ip_prev_idx = i_intersection_prev;
                if vline_prev.intersections[ip_prev_idx as usize].is_low() {
                    ip_prev_idx -= 1;
                } else {
                    ip_prev_idx += 1;
                }
                let n = points.len();
                points[n - 1] = Point2 {
                    x: vline_prev.pos,
                    y: vline_prev.intersections[ip_prev_idx as usize].pos(),
                };
                polyline = Some(points);
                finish_polyline(&mut polyline, polylines_out);
            }
        }

        loop {
            let vline = &segs[i_vline as usize];
            let mut it_idx = i_intersection as usize;
            let going_up = vline.intersections[it_idx].is_low();
            match polyline.as_mut() {
                None => {
                    let outer_idx = if going_up { it_idx - 1 } else { it_idx + 1 };
                    polyline = Some(vec![Point2 {
                        x: vline.pos,
                        y: vline.intersections[outer_idx].pos(),
                    }]);
                }
                Some(points) => points.push(Point2 {
                    x: vline.pos,
                    y: vline.intersections[it_idx].pos(),
                }),
            }

            let mut iright = vline.intersections[it_idx].right_horizontal();
            if going_up {
                loop {
                    loop {
                        it_idx += 1;
                        let rh = vline.intersections[it_idx].right_horizontal();
                        if rh > iright {
                            iright = rh;
                        }
                        let cur = vline.intersections[it_idx];
                        if cur.ty == InterType::InnerHigh
                            && it_idx + 1 < vline.intersections.len()
                            && vline.intersections[it_idx + 1].ty == InterType::OuterHigh
                        {
                            break;
                        }
                    }
                    let cur = vline.intersections[it_idx];
                    polyline.as_mut().unwrap().push(Point2 {
                        x: vline.pos,
                        y: cur.pos(),
                    });
                    let inext = cur.vertical_up();
                    if inext == -1 || cur.vertical_up_quality() != LinkQuality::Valid {
                        break;
                    }
                    let mut points = polyline.take().unwrap();
                    emit_perimeter_segment_on_vertical_line(
                        poly_with_offset,
                        segs,
                        i_vline as usize,
                        cur.i_contour,
                        it_idx,
                        inext as usize,
                        &mut points,
                        cur.has_left_vertical_up(),
                    );
                    polyline = Some(points);
                    it_idx = inext as usize;
                }
            } else {
                loop {
                    loop {
                        it_idx -= 1;
                        let rh = vline.intersections[it_idx].right_horizontal();
                        if rh != -1 {
                            iright = rh;
                        }
                        let cur = vline.intersections[it_idx];
                        if cur.ty == InterType::InnerLow
                            && it_idx > 0
                            && vline.intersections[it_idx - 1].ty == InterType::OuterLow
                        {
                            break;
                        }
                    }
                    let cur = vline.intersections[it_idx];
                    polyline.as_mut().unwrap().push(Point2 {
                        x: vline.pos,
                        y: cur.pos(),
                    });
                    let inext = cur.vertical_down();
                    if inext == -1 || cur.vertical_down_quality() != LinkQuality::Valid {
                        break;
                    }
                    let mut points = polyline.take().unwrap();
                    emit_perimeter_segment_on_vertical_line(
                        poly_with_offset,
                        segs,
                        i_vline as usize,
                        cur.i_contour,
                        it_idx,
                        inext as usize,
                        &mut points,
                        cur.has_right_vertical_down(),
                    );
                    polyline = Some(points);
                    it_idx = inext as usize;
                }
            }

            if i_vline == region.right.vline {
                break;
            }
            let cur = vline.intersections[it_idx];
            let inext = cur.right_horizontal();
            let vline_right = &segs[(i_vline + 1) as usize];
            let right_idx = if going_up {
                vertical_run_top(vline_right, iright as usize)
            } else {
                vertical_run_bottom(vline_right, iright as usize)
            };
            i_intersection = right_idx as i32;

            if inext == i_intersection && cur.next_on_contour_quality == LinkQuality::Valid {
                let mut points = polyline.take().unwrap();
                emit_perimeter_prev_next_segment(
                    poly_with_offset,
                    segs,
                    i_vline as usize,
                    cur.i_contour,
                    it_idx,
                    inext as usize,
                    &mut points,
                    true,
                );
                polyline = Some(points);
            } else {
                let outer_idx = if going_up { it_idx + 1 } else { it_idx - 1 };
                let mut points = polyline.take().unwrap();
                let n = points.len();
                points[n - 1] = Point2 {
                    x: vline.pos,
                    y: vline.intersections[outer_idx].pos(),
                };
                polyline = Some(points);
                finish_polyline(&mut polyline, polylines_out);
            }
            i_vline += 1;
        }
    }

    if let Some(mut points) = polyline.take() {
        let last = path.last().expect("path non-empty when polyline active");
        let region = &regions[last.region];
        let vline = &segs[region.right.vline as usize];
        let mut ip = region.right_intersection_point(last.flipped);
        if vline.intersections[ip].is_low() {
            ip -= 1;
        } else {
            ip += 1;
        }
        let n = points.len();
        points[n - 1] = Point2 {
            x: vline.pos,
            y: vline.intersections[ip].pos(),
        };
        polyline = Some(points);
        finish_polyline(&mut polyline, polylines_out);
    }
}

fn align_to_grid_floor(coord: i64, spacing: i64) -> i64 {
    if coord < 0 {
        ((coord - spacing + 1) / spacing) * spacing
    } else {
        (coord / spacing) * spacing
    }
}

/// Canonical `BoundingBox FillRectilinear::extended_object_bounding_box`,
/// placed in the rotated polygon frame about the object centre.
///
/// Canonical builds the extended box at the origin and uses it directly in the
/// rotated frame because its object boxes are origin-centred. The port runs in
/// world coordinates, so the origin-centred box (transpose merge, `sqrt(2)`
/// scale) is translated by `c.rotated(-rotate_angle)` instead of by `c`.
fn extended_object_bounding_box(bounds: BoundingBox2, rotate_angle: f64) -> Bbox {
    let c = Point2 {
        x: (bounds.min.x + bounds.max.x) / 2,
        y: (bounds.min.y + bounds.max.y) / 2,
    };
    let min_x = bounds.min.x - c.x;
    let min_y = bounds.min.y - c.y;
    let max_x = bounds.max.x - c.x;
    let max_y = bounds.max.y - c.y;
    let sym_min = min_x.min(min_y);
    let sym_max = max_x.max(max_y);
    let half_min = (sym_min as f64 * std::f64::consts::SQRT_2) as i64;
    let half_max = (sym_max as f64 * std::f64::consts::SQRT_2) as i64;
    let rotated_c = rotate_point(c, -rotate_angle);
    Bbox {
        min: Point2 {
            x: rotated_c.x + half_min,
            y: rotated_c.y + half_min,
        },
        max: Point2 {
            x: rotated_c.x + half_max,
            y: rotated_c.y + half_max,
        },
    }
}

/// Canonical `fill_surface_by_lines`' `horiz_move` / `gap_line` arm.
///
/// `horiz_move_units` is canonical's f32 nanometre value divided by 100
/// (port units); `gap_line` truncation is scale-invariant. The odd branch's
/// extra line lies beyond the source bbox and never emits a segment.
#[must_use]
fn apply_horiz_move(
    x0: i64,
    n_vlines: usize,
    horiz_move_units: f64,
    line_spacing: i64,
) -> (i64, usize) {
    let gap_line = (horiz_move_units / line_spacing as f64) as i64;
    if gap_line % 2 == 0 {
        let shifted = x0 as f64 + (horiz_move_units - gap_line as f64 * line_spacing as f64);
        (shifted as i64, n_vlines)
    } else {
        let shifted = x0 as f64 + (horiz_move_units - (gap_line - 1) as f64 * line_spacing as f64);
        (shifted as i64, n_vlines + 1)
    }
}

/// Canonical `fill_surface_by_lines` line grid (spacing, first line, count).
#[derive(Debug, Clone, Copy)]
struct FillGrid {
    line_spacing: i64,
    x0: i64,
    n_vlines: usize,
    out_spacing: i64,
}

fn compute_fill_grid(bbox_src: Bbox, params: &LinesParams, rotate_angle: f64) -> Option<FillGrid> {
    let spacing_units = params.spacing_units;
    let mut line_spacing = (spacing_units as f64 / params.density) as i64;
    if line_spacing <= 0 {
        return None;
    }
    let mut out_spacing = spacing_units;
    let full_infill = params.density > 0.9999;
    let mut bounding_box = match params.consistent_pattern {
        Some(object_bbox) => extended_object_bounding_box(object_bbox, rotate_angle),
        None => bbox_src,
    };
    if full_infill && !params.dont_adjust {
        line_spacing = adjust_solid_spacing(bbox_src.width(), line_spacing);
        out_spacing = line_spacing;
    } else {
        let mut refpt = rotate_point(params.reference, -rotate_angle);
        // align_to_grid will not work correctly with positive pattern_shift.
        let pattern_shift_scaled = params.pattern_shift_units % line_spacing;
        refpt.x -= if pattern_shift_scaled >= 0 {
            pattern_shift_scaled
        } else {
            line_spacing + pattern_shift_scaled
        };
        bounding_box.min.x = bounding_box
            .min
            .x
            .min(refpt.x + align_to_grid_floor(bounding_box.min.x - refpt.x, line_spacing));
        bounding_box.min.y = bounding_box
            .min
            .y
            .min(refpt.y + align_to_grid_floor(bounding_box.min.y - refpt.y, line_spacing));
    }
    let width = bounding_box.max.x - bounding_box.min.x;
    let n_vlines = ((width + line_spacing - 1) / line_spacing).max(0) as usize;
    if n_vlines == 0 {
        return Some(FillGrid {
            line_spacing,
            x0: 0,
            n_vlines: 0,
            out_spacing,
        });
    }
    let mut x0 = bounding_box.min.x;
    if full_infill {
        x0 += (line_spacing + SCALED_EPSILON_UNITS) / 2;
    }
    let horiz_move_units = f64::from(params.horiz_move_nm) / 100.0;
    let (x0, n_vlines) = apply_horiz_move(x0, n_vlines, horiz_move_units, line_spacing);
    Some(FillGrid {
        line_spacing,
        x0,
        n_vlines,
        out_spacing,
    })
}

/// Canonical `FillRectilinear.cpp` static `make_fill_lines`.
///
/// `pattern_shift` is in port units. `poly_with_offset` is the
/// `ExPolygonWithOffset` the vertical lines are sliced against; lines span its
/// `OUTER_LOW..OUTER_HIGH` intersections and are rotated back by `angle`.
fn make_fill_lines(
    poly_with_offset: &ExPolygonWithOffset,
    refpt: Point2,
    angle: f64,
    x_margin: i64,
    line_spacing: i64,
    pattern_shift: i64,
) -> Vec<Vec<Point2>> {
    let mut fill_lines: Vec<Vec<Point2>> = Vec::new();
    if line_spacing <= 0 {
        return fill_lines;
    }
    let bounding_box = poly_with_offset.bounding_box_src();
    // Don't produce infill lines, which fully overlap with the infill perimeter.
    let x_min = bounding_box.min.x + x_margin;
    let x_max = bounding_box.max.x - x_margin;
    // extend bounding box so that our pattern will be aligned with other layers
    // align_to_grid will not work correctly with positive pattern_shift.
    let mut refpt = refpt;
    let pattern_shift_scaled = pattern_shift % line_spacing;
    refpt.x -= if pattern_shift_scaled >= 0 {
        pattern_shift_scaled
    } else {
        line_spacing + pattern_shift_scaled
    };
    let bb_min_x = bounding_box
        .min
        .x
        .min(refpt.x + align_to_grid_floor(bounding_box.min.x - refpt.x, line_spacing));
    let bb_max_x = bounding_box.max.x;
    let n_vlines = ((bb_max_x - bb_min_x + line_spacing - 1) / line_spacing).max(0) as usize;
    if n_vlines == 0 {
        return fill_lines;
    }
    for vline in slice_region_by_vertical_lines(poly_with_offset, n_vlines, bb_min_x, line_spacing)
    {
        if vline.pos < x_min {
            continue;
        }
        if vline.pos > x_max {
            break;
        }
        let mut i = 0usize;
        while i < vline.intersections.len() {
            if vline.intersections[i].ty == InterType::OuterLow {
                let mut j = i + 1;
                while j < vline.intersections.len()
                    && vline.intersections[j].ty != InterType::OuterHigh
                {
                    j += 1;
                }
                if j < vline.intersections.len() {
                    let low = Point2 {
                        x: vline.pos,
                        y: vline.intersections[i].pos(),
                    };
                    let high = Point2 {
                        x: vline.pos,
                        y: vline.intersections[j].pos(),
                    };
                    if angle == 0.0 {
                        fill_lines.push(vec![low, high]);
                    } else {
                        fill_lines.push(vec![rotate_point(low, angle), rotate_point(high, angle)]);
                    }
                    i = j + 1;
                } else {
                    break;
                }
            } else {
                i += 1;
            }
        }
    }
    fill_lines
}

/// Port of canonical `fill_surface_by_lines`' line placement and monotonic
/// branch (`FillRectilinear.cpp`).
#[must_use]
pub fn fill_surface_by_lines(expoly: &ExPolygon, params: &LinesParams) -> LinesOutput {
    let spacing_units = params.spacing_units;
    let mut rotate_angle = params.angle_rad + FRAC_PI_2;
    if params.locked_zag {
        rotate_angle += FRAC_PI_2;
    }
    let offset1 = (-(0.5 - INFILL_OVERLAP_OVER_SPACING) * spacing_units as f64) as i64;
    let offset2 = (-0.5 * spacing_units as f64) as i64;

    let poly_with_offset = ExPolygonWithOffset::new(expoly, -rotate_angle, offset1, offset2);
    if poly_with_offset.polygons_inner.is_empty() {
        return LinesOutput {
            polylines: Vec::new(),
            spacing_units,
        };
    }

    let bbox_src = poly_with_offset.bounding_box_src();
    let Some(grid) = compute_fill_grid(bbox_src, params, rotate_angle) else {
        return LinesOutput {
            polylines: Vec::new(),
            spacing_units,
        };
    };
    let line_spacing = grid.line_spacing;
    let n_vlines = grid.n_vlines;
    let x0 = grid.x0;
    let out_spacing = grid.out_spacing;
    if n_vlines == 0 {
        return LinesOutput {
            polylines: Vec::new(),
            spacing_units: out_spacing,
        };
    }

    let mut segs = slice_region_by_vertical_lines(&poly_with_offset, n_vlines, x0, line_spacing);
    connect_segment_intersections_by_contours(&poly_with_offset, &mut segs, params.dont_connect, 0);

    let mut polylines: Vec<Vec<Point2>> = Vec::new();
    if params.monotonic {
        pinch_contours_insert_phony_outer_intersections(&mut segs);
        let mut regions = generate_montonous_regions(&mut segs);
        connect_monotonic_regions(&mut regions, &poly_with_offset, &segs);
        let first_region_vline = regions
            .iter()
            .map(|region| region.left.vline.min(region.right.vline))
            .min();
        let last_region_vline = regions
            .iter()
            .map(|region| region.left.vline.max(region.right.vline))
            .max();
        if !regions.is_empty() {
            let mut rng = Mt19937_64::new(5489);
            let path = chain_monotonic_regions(&regions, &poly_with_offset, &segs, &mut rng);
            polylines_from_paths(&path, &regions, &poly_with_offset, &segs, &mut polylines);
        }
        // A vertical line whose chord lies entirely between the outer and inner
        // offset contours crosses the outer contour only: near 45-degree corners
        // its intersections are exactly [OUTER_LOW, OUTER_HIGH]. The monotonic
        // regions are seeded only from INNER_LOW lines, so those extreme corner
        // scan lines are not represented in any region and would be dropped,
        // leaving an unprinted triangle at the two perpendicular corners.
        // Emit each outer-only span as its own two-point scan line, keeping the
        // left-of-regions lines before the monotonic path and right-of-regions
        // lines after it so scan-line precedence holds.
        let mut leading_outer_lines: Vec<Vec<Point2>> = Vec::new();
        let mut trailing_outer_lines: Vec<Vec<Point2>> = Vec::new();
        let mut middle_outer_lines: Vec<Vec<Point2>> = Vec::new();
        for (vline_idx, vline) in segs.iter().enumerate() {
            let mut i = 0usize;
            while i + 1 < vline.intersections.len() {
                if vline.intersections[i].ty == InterType::OuterLow
                    && vline.intersections[i + 1].ty == InterType::OuterHigh
                {
                    let span = vec![
                        Point2 {
                            x: vline.pos,
                            y: vline.intersections[i].pos(),
                        },
                        Point2 {
                            x: vline.pos,
                            y: vline.intersections[i + 1].pos(),
                        },
                    ];
                    let vline_i32 = vline_idx as i32;
                    if first_region_vline.is_none_or(|first| vline_i32 < first) {
                        leading_outer_lines.push(span);
                    } else if last_region_vline.is_none_or(|last| vline_i32 > last) {
                        trailing_outer_lines.push(span);
                    } else {
                        middle_outer_lines.push(span);
                    }
                    i += 2;
                } else {
                    i += 1;
                }
            }
        }
        if !leading_outer_lines.is_empty() {
            leading_outer_lines.extend(polylines);
            polylines = leading_outer_lines;
        }
        polylines.extend(middle_outer_lines);
        polylines.extend(trailing_outer_lines);
    } else if params.contour_connect {
        traverse_graph_generate_polylines(
            &poly_with_offset,
            &mut segs,
            params.consistent_pattern.is_some(),
            &mut polylines,
        );
    } else {
        for vline in &segs {
            let mut i = 0usize;
            while i < vline.intersections.len() {
                if vline.intersections[i].ty == InterType::OuterLow {
                    let mut j = i + 1;
                    while j < vline.intersections.len()
                        && vline.intersections[j].ty != InterType::OuterHigh
                    {
                        j += 1;
                    }
                    if j < vline.intersections.len() {
                        polylines.push(vec![
                            Point2 {
                                x: vline.pos,
                                y: vline.intersections[i].pos(),
                            },
                            Point2 {
                                x: vline.pos,
                                y: vline.intersections[j].pos(),
                            },
                        ]);
                    }
                    i = j + 1;
                } else {
                    i += 1;
                }
            }
        }
    }

    let cos_a = rotate_angle.cos();
    let sin_a = rotate_angle.sin();
    for polyline in &mut polylines {
        rotate_ring(polyline, cos_a, sin_a);
        remove_duplicate_consecutive(polyline);
    }

    LinesOutput {
        polylines,
        spacing_units: out_spacing,
    }
}

/// Canonical `FillBase.cpp::multiline_fill`.
///
/// Turns every pattern line into `multiline` outlines at constant material
/// density: a round-ended Clipper2 offset of the whole line set (`t == 0`
/// keeps the original centre lines for odd N; even N starts at `0.5 * spacing`).
/// `spacing_mm` is canonical `Fill::spacing`, the flow spacing
/// (`line_width_to_spacing`), never the line pitch or raw width.
pub fn multiline_fill(polylines: &mut Vec<Vec<Point2>>, multiline: u32, spacing_mm: f64) {
    use clipper2_rust::{ClipperOffset, EndType, JoinType, Point64};

    if multiline <= 1 {
        return;
    }
    polylines.retain(|points| points.len() >= 2);
    if polylines.is_empty() {
        return;
    }

    let subject_paths: Vec<Vec<Point64>> = polylines
        .iter()
        .map(|points| points.iter().map(|p| Point64 { x: p.x, y: p.y }).collect())
        .collect();

    let rings = multiline / 2;
    let mut offsets: Vec<f64> = Vec::new();
    if !multiline.is_multiple_of(2) {
        offsets.push(0.0);
        for i in 1..=rings {
            offsets.push(f64::from(i) * spacing_mm);
        }
    } else {
        let start = 0.5 * spacing_mm;
        for i in 0..rings {
            offsets.push(start + f64::from(i) * spacing_mm);
        }
    }

    // Canonical constructs `ClipperOffset offsetter(miter_limit)` (default
    // arc tolerance) and adds all subject paths once with Round/Round, so each
    // Execute returns the union of every path's band.
    let mut offsetter = ClipperOffset::new(2.0, 0.0, false, false);
    offsetter.add_paths(&subject_paths, JoinType::Round, EndType::Round);

    let mut all_polylines: Vec<Vec<Point2>> = Vec::new();
    for t in offsets {
        if t == 0.0 {
            all_polylines.extend(polylines.iter().cloned());
            continue;
        }
        let mut offset_paths = Vec::new();
        offsetter.execute(t * slicer_ir::UNITS_PER_MM, &mut offset_paths);
        for path in offset_paths {
            if path.len() < 3 {
                continue;
            }
            let mut points: Vec<Point2> = path.iter().map(|p| Point2 { x: p.x, y: p.y }).collect();
            if points.first() != points.last() {
                let first = points[0];
                points.push(first);
            }
            all_polylines.push(points);
        }
    }
    *polylines = all_polylines;
}

/// Canonical `FillRectilinear.cpp` static `remove_overlapped`.
///
/// Drops a polyline when the midpoint of its first and last points lies
/// within `< tolerance` of an already-kept polyline's midpoint, where
/// `tolerance = trunc(0.75 * line_width_units)`. A closed loop has
/// `first == last`, so its "midpoint" is its start point (ported verbatim).
pub fn remove_overlapped(polylines: &mut Vec<Vec<Point2>>, line_width_units: i64) {
    let tolerance = (0.75 * line_width_units as f64) as i64;
    let midpoint = |line: &[Point2]| -> Point2 {
        let first = line[0];
        let last = line[line.len() - 1];
        Point2 {
            x: (first.x + last.x) / 2,
            y: (first.y + last.y) / 2,
        }
    };
    let mut cleaned: Vec<Vec<Point2>> = Vec::with_capacity(polylines.len());
    for line in polylines.iter() {
        if line.is_empty() {
            continue;
        }
        let mp1 = midpoint(line);
        let mut overlapped = false;
        for existing in &cleaned {
            let mp2 = midpoint(existing);
            if (mp1.y - mp2.y).abs() > tolerance && (mp1.x - mp2.x).abs() > tolerance {
                continue;
            }
            let dx = (mp1.x - mp2.x) as f64;
            let dy = (mp1.y - mp2.y) as f64;
            if (dx * dx + dy * dy).sqrt() < tolerance as f64 {
                overlapped = true;
                break;
            }
        }
        if !overlapped {
            cleaned.push(line.clone());
        }
    }
    *polylines = cleaned;
}

/// Canonical `FillRectilinear::fill_surface_by_multilines` line generator,
/// without connection (the linker owns connection, ADR-0025).
///
/// `base_angle_rad` excludes the `_infill_direction` `+pi/2`, which this
/// function applies. The base polygon is offset by `+0.5 * multiline *
/// spacing`; `multiline_fill` runs on the sweep lines before the contraction
/// clip to `-0.5 * spacing`.
#[must_use]
pub fn fill_surface_by_multilines(
    expoly: &ExPolygon,
    spacing_units: i64,
    density: f64,
    multiline: u32,
    base_angle_rad: f64,
    reference: Point2,
    sweeps: &[(f64, i64)],
) -> Vec<Vec<Point2>> {
    if sweeps.is_empty() || density <= 0.0 || spacing_units <= 0 {
        return Vec::new();
    }
    let spacing_mm = spacing_units as f64 / slicer_ir::UNITS_PER_MM;
    let density_per_sweep = density / sweeps.len() as f64;
    let line_spacing = (spacing_units as f64 * f64::from(multiline) / density_per_sweep) as i64;
    if line_spacing <= 0 {
        return Vec::new();
    }
    let base_offset = (0.5 * f64::from(multiline) * spacing_units as f64) as i64;
    let rotate_vector_first = base_angle_rad + FRAC_PI_2;

    let mut fill_lines: Vec<Vec<Point2>> = Vec::new();
    let x_margin = spacing_units + SCALED_EPSILON_UNITS;
    for &(angle_base, pattern_shift) in sweeps {
        let angle = rotate_vector_first + angle_base;
        let poly = ExPolygonWithOffset::new(expoly, -angle, base_offset, 0);
        if poly.n_contours() == 0 {
            continue;
        }
        let refpt = rotate_point(reference, -angle);
        fill_lines.extend(make_fill_lines(
            &poly,
            refpt,
            angle,
            x_margin,
            line_spacing,
            pattern_shift,
        ));
    }

    multiline_fill(&mut fill_lines, multiline, spacing_mm);

    let contracted = crate::polygon_ops::offset(
        std::slice::from_ref(expoly),
        -(0.5 * spacing_mm) as f32,
        crate::polygon_ops::OffsetJoinType::Miter,
        0.0,
    );
    let clip_surface = if contracted.is_empty() {
        vec![expoly.clone()]
    } else {
        contracted
    };
    crate::polygon_ops::clip_polylines(&fill_lines, &clip_surface)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::line_width_to_spacing;

    fn square(center_x_mm: f32, center_y_mm: f32, side_mm: f32) -> ExPolygon {
        let (cx, cy) = (center_x_mm as f64, center_y_mm as f64);
        let half = side_mm as f64 / 2.0;
        let corners = [
            (cx - half, cy - half),
            (cx + half, cy - half),
            (cx + half, cy + half),
            (cx - half, cy + half),
        ];
        let points = corners
            .iter()
            .map(|&(x, y)| Point2 {
                x: slicer_ir::mm_to_units(x as f32),
                y: slicer_ir::mm_to_units(y as f32),
            })
            .collect();
        ExPolygon {
            contour: Polygon { points },
            holes: Vec::new(),
        }
    }

    fn spacing_units_045_02() -> i64 {
        let spacing_mm = line_width_to_spacing(0.45, 0.2).unwrap();
        slicer_ir::mm_to_units(spacing_mm)
    }

    fn adjusted_spacing(width: i64, distance: i64) -> i64 {
        let adjusted_width = width - SOLID_SPACING_EPSILON_UNITS;
        let intervals = adjusted_width / distance;
        if intervals < 1 {
            return distance;
        }
        let distance_new = adjusted_width / intervals;
        let factor = distance_new as f64 / distance as f64;
        if factor > SOLID_SPACING_FACTOR_MAX {
            (distance as f64 * SOLID_SPACING_FACTOR_MAX + 0.5).floor() as i64
        } else {
            distance_new
        }
    }

    fn point_in_polygon_inclusive(p: Point2, expoly: &ExPolygon) -> bool {
        let ring = &expoly.contour.points;
        let mut inside = false;
        for i in 0..ring.len() {
            let a = ring[i];
            let b = ring[(i + 1) % ring.len()];
            if (a.y > p.y) != (b.y > p.y) {
                let x = a.x as f64 + (p.y - a.y) as f64 * (b.x - a.x) as f64 / (b.y - a.y) as f64;
                if (p.x as f64) < x {
                    inside = !inside;
                }
            }
        }
        inside
    }

    fn near_edge(p: Point2, expoly: &ExPolygon, tol: i64) -> bool {
        let ring = &expoly.contour.points;
        for i in 0..ring.len() {
            let a = ring[i];
            let b = ring[(i + 1) % ring.len()];
            let dx = (b.x - a.x) as f64;
            let dy = (b.y - a.y) as f64;
            let len2 = dx * dx + dy * dy;
            if len2 == 0.0 {
                if (p.x - a.x).abs() <= tol && (p.y - a.y).abs() <= tol {
                    return true;
                }
                continue;
            }
            let t = (((p.x - a.x) as f64 * dx + (p.y - a.y) as f64 * dy) / len2).clamp(0.0, 1.0);
            let qx = a.x as f64 + t * dx;
            let qy = a.y as f64 + t * dy;
            let dist = ((p.x as f64 - qx).powi(2) + (p.y as f64 - qy).powi(2)).sqrt();
            if dist <= tol as f64 {
                return true;
            }
        }
        false
    }

    #[test]
    fn mt19937_64_matches_the_standard_seed_zero_vector() {
        let mut rng = Mt19937_64::new(0);
        // libstdc++ `std::mt19937_64(0)` output order.
        assert_eq!(rng.next_u64(), 2_947_667_278_772_165_694);
        assert_eq!(rng.next_u64(), 18_301_848_765_998_365_067);
    }

    #[test]
    fn fill_lines_square_monotonic_matches_hand_derived_geometry() {
        let expoly = square(10.0, 10.0, 20.0);
        let spacing = spacing_units_045_02();
        let params = LinesParams {
            spacing_units: spacing,
            density: 1.0,
            angle_rad: 0.0,
            reference: Point2::from_mm(10.0, 10.0),
            monotonic: true,
            // dont_connect / dont_adjust default false via FRU.
            ..LinesParams::default()
        };
        let out = fill_surface_by_lines(&expoly, &params);

        // `_adjust_solid_spacing(bbox_src.size().x(), line_spacing)` at full
        // infill: width 20 mm = 200000 units, spacing from line_width 0.45 and
        // layer_height 0.2 (`line_width_to_spacing`).
        let width = slicer_ir::mm_to_units(20.0);
        let expected_ls = adjusted_spacing(width, spacing);
        assert_eq!(out.spacing_units, expected_ls);

        // `x0 = bbox.min.x + (line_spacing + SCALED_EPSILON)/2`,
        // `n_vlines = (bbox_width + line_spacing - 1) / line_spacing`.
        // The kernel grid is vertical in the frame rotated by -(angle + pi/2);
        // rotating the emitted horizontal world lines back maps the line
        // coordinate to world y. The first line is at
        // `x0 = bbox.min + (ls + SCALED_EPSILON)/2` in that frame.
        let bbox_min_x = slicer_ir::mm_to_units(0.0);
        let x0 = bbox_min_x + (expected_ls + SCALED_EPSILON_UNITS) / 2;
        // The outer offset is `-(0.5 - 0.45) * spacing` (truncated to units):
        // lines whose x lies inside the shrunk outer square [203, 199797] are
        // intersected. `k = 0..=48` gives 49 lines.
        let offset1 = (-(0.5 - 0.45) * spacing as f64) as i64;
        let outer_max = width + offset1;
        let expected_vlines = (outer_max - x0) / expected_ls + 1;
        let mut distinct_y: Vec<i64> = out
            .polylines
            .iter()
            .flat_map(|pl| pl.iter().map(|p| p.y))
            .collect();
        distinct_y.sort_unstable();
        distinct_y.dedup();
        assert_eq!(
            distinct_y.len() as i64,
            expected_vlines,
            "vertical line count must match the hand-derived `_adjust_solid_spacing` count"
        );
        assert_eq!(
            *distinct_y.first().unwrap(),
            x0,
            "first line coordinate must match x0 = bbox.min + (ls + SCALED_EPSILON)/2"
        );

        // Monotonic output is one connected polyline at full density on a
        // convex square.
        assert_eq!(
            out.polylines.len(),
            1,
            "monotonic square is one connected polyline"
        );

        for polyline in &out.polylines {
            for &p in polyline {
                assert!(
                    point_in_polygon_inclusive(p, &expoly) || near_edge(p, &expoly, 1),
                    "vertex {p:?} must lie inside the input polygon (+1 unit)"
                );
            }
        }
    }

    fn u_shape() -> ExPolygon {
        // 20 x 20 mm outer square with a 6 mm wide notch cut from the top
        // edge down 8 mm, splitting the sweep into multiple regions.
        let pts_mm: [(f32, f32); 8] = [
            (0.0, 0.0),
            (20.0, 0.0),
            (20.0, 20.0),
            (13.0, 20.0),
            (13.0, 12.0),
            (7.0, 12.0),
            (7.0, 20.0),
            (0.0, 20.0),
        ];
        let points = pts_mm.iter().map(|&(x, y)| Point2::from_mm(x, y)).collect();
        ExPolygon {
            contour: Polygon { points },
            holes: Vec::new(),
        }
    }

    fn check_monotonic_precedence(polylines: &[Vec<Point2>]) -> bool {
        // Every segment is emitted after every y-overlapping segment on the
        // vertical line to its left (canonical monotonic precedence).
        let mut segments: Vec<(i64, i64, i64, usize)> = Vec::new();
        for (seq, polyline) in polylines.iter().enumerate() {
            let mut prev = polyline[0];
            for &p in &polyline[1..] {
                if p.x == prev.x && p.y != prev.y {
                    let (lo, hi) = if prev.y < p.y {
                        (prev.y, p.y)
                    } else {
                        (p.y, prev.y)
                    };
                    segments.push((p.x, lo, hi, seq));
                }
                prev = p;
            }
        }
        assert!(
            !segments.is_empty(),
            "population guard: precedence check needs a non-empty segment set"
        );
        for &(x, lo, hi, seq) in &segments {
            for &(x_left, lo_left, hi_left, seq_left) in &segments {
                if x_left < x && lo_left <= hi && lo <= hi_left && seq_left > seq {
                    return false;
                }
            }
        }
        true
    }

    #[test]
    fn fill_lines_u_shape_monotonic_precedence_and_reversed_chain_negative_control() {
        let expoly = u_shape();
        let params = LinesParams {
            spacing_units: spacing_units_045_02(),
            density: 1.0,
            angle_rad: 0.0,
            reference: Point2::from_mm(10.0, 10.0),
            monotonic: true,
            // dont_connect / dont_adjust default false via FRU.
            ..LinesParams::default()
        };
        let out = fill_surface_by_lines(&expoly, &params);
        assert!(
            !out.polylines.is_empty(),
            "population guard: the U-shape must emit polylines"
        );
        let segment_count: usize = out
            .polylines
            .iter()
            .map(|p| p.len().saturating_sub(1))
            .sum();
        assert!(
            segment_count >= 4,
            "population guard: the U-shape must emit a non-empty segment population"
        );
        assert!(
            check_monotonic_precedence(&out.polylines),
            "kernel output must satisfy monotonic precedence"
        );

        for polyline in &out.polylines {
            for &p in polyline {
                assert!(
                    point_in_polygon_inclusive(p, &expoly) || near_edge(p, &expoly, 1),
                    "vertex {p:?} must lie inside the U-shape (+1 unit)"
                );
            }
        }

        let mut reversed = out.polylines.clone();
        reversed.reverse();
        assert!(
            !check_monotonic_precedence(&reversed),
            "reversing the region chain order must fail the monotonic precedence check"
        );
    }

    #[test]
    fn non_monotonic_returns_raw_outer_spans() {
        let expoly = square(10.0, 10.0, 20.0);
        let params = LinesParams {
            spacing_units: spacing_units_045_02(),
            density: 1.0,
            angle_rad: 0.0,
            reference: Point2::from_mm(10.0, 10.0),
            monotonic: false,
            // dont_connect / dont_adjust default false via FRU.
            ..LinesParams::default()
        };
        let out = fill_surface_by_lines(&expoly, &params);
        assert!(!out.polylines.is_empty());
        for pl in &out.polylines {
            assert_eq!(pl.len(), 2);
            assert_eq!(pl[0].y, pl[1].y);
            assert_ne!(pl[0].x, pl[1].x);
        }
    }

    /// At a 45-degree scan direction on an axis-aligned square, the extreme
    /// first and last scan lines cross only the outer offset contour (their
    /// chord fits entirely inside the 0.45*spacing rim between the outer and
    /// inner offsets). The monotonic branch must emit those corner lines too,
    /// matching the non-monotonic raw spans; otherwise the two perpendicular
    /// corners are left as unprinted triangles.
    #[test]
    fn monotonic_includes_outer_only_corner_scan_lines_at_45_degrees() {
        let expoly = square(0.0, 0.0, 18.1426);
        let spacing = spacing_units_045_02();
        let mut line_sets: Vec<Vec<Vec<(i64, i64)>>> = Vec::new();
        for monotonic in [false, true] {
            let params = LinesParams {
                spacing_units: spacing,
                density: 1.0,
                angle_rad: std::f64::consts::FRAC_PI_4,
                reference: Point2::from_mm(0.0, 0.0),
                monotonic,
                dont_connect: true,
                dont_adjust: false,
                ..LinesParams::default()
            };
            let out = fill_surface_by_lines(&expoly, &params);
            assert!(
                !out.polylines.is_empty(),
                "population guard: monotonic={monotonic} emits scan lines"
            );
            let mut lines: Vec<Vec<(i64, i64)>> = out
                .polylines
                .iter()
                .map(|polyline| {
                    let mut points: Vec<(i64, i64)> =
                        polyline.iter().map(|point| (point.x, point.y)).collect();
                    points.sort_unstable();
                    points
                })
                .collect();
            lines.sort();
            line_sets.push(lines);
        }
        assert_eq!(
            line_sets[0], line_sets[1],
            "monotonic and non-monotonic scan-line sets must agree at 45 degrees"
        );
        assert_eq!(
            line_sets[0].len(),
            63,
            "expected 61 inner scan lines plus the 2 outer-only corner lines"
        );
    }

    fn point_to_segment_distance_mm(p: Point2, a: Point2, b: Point2) -> f64 {
        let scale = slicer_ir::UNITS_PER_MM;
        let (px, py) = (p.x as f64 / scale, p.y as f64 / scale);
        let (ax, ay) = (a.x as f64 / scale, a.y as f64 / scale);
        let (bx, by) = (b.x as f64 / scale, b.y as f64 / scale);
        let dx = bx - ax;
        let dy = by - ay;
        let len2 = dx * dx + dy * dy;
        let t = if len2 == 0.0 {
            0.0
        } else {
            (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0)
        };
        let cx = ax + t * dx;
        let cy = ay + t * dy;
        ((px - cx).powi(2) + (py - cy).powi(2)).sqrt()
    }

    fn shoelace_area_mm2(points: &[Point2]) -> f64 {
        let scale = slicer_ir::UNITS_PER_MM;
        let mut twice = 0.0;
        for i in 0..points.len() {
            let a = points[i];
            let b = points[(i + 1) % points.len()];
            twice += (a.x as f64 / scale) * (b.y as f64 / scale)
                - (b.x as f64 / scale) * (a.y as f64 / scale);
        }
        (twice / 2.0).abs()
    }

    fn point_distance_mm(a: Point2, b: Point2) -> f64 {
        let scale = slicer_ir::UNITS_PER_MM;
        let dx = (a.x - b.x) as f64 / scale;
        let dy = (a.y - b.y) as f64 / scale;
        (dx * dx + dy * dy).sqrt()
    }

    /// Canonical `FillBase.cpp::multiline_fill` AC-1 hand-derived cases.
    #[test]
    fn multiline_fill_identity_and_single_segment() {
        let a = Point2::from_mm(0.0, 0.0);
        let b = Point2::from_mm(10.0, 0.0);
        let single_point = vec![Point2::from_mm(0.0, 0.0)];

        let mut one = vec![single_point.clone(), vec![a, b]];
        multiline_fill(&mut one, 1, 0.5);
        assert_eq!(
            one,
            vec![single_point.clone(), vec![a, b]],
            "N = 1 returns the input unchanged, including a one-point polyline"
        );

        let mut dropped = vec![single_point];
        multiline_fill(&mut dropped, 2, 0.5);
        assert!(dropped.is_empty(), "N = 2 drops a one-point polyline");

        let mut n2 = vec![vec![a, b]];
        multiline_fill(&mut n2, 2, 0.5);
        assert_eq!(n2.len(), 1, "N = 2 single segment gives one closed outline");
        let outline = &n2[0];
        assert_eq!(outline.first(), outline.last(), "outline is closed");
        for &vertex in outline {
            let dist = point_to_segment_distance_mm(vertex, a, b);
            assert!(
                (dist - 0.25).abs() <= 0.0002,
                "even N = 2 offsets by 0.5*s/2 = 0.25 mm, got {dist}"
            );
        }
        let area = shoelace_area_mm2(outline);
        assert!(
            (5.186..=5.196_35).contains(&area),
            "area must be 10*0.5 + pi*0.25^2 = 5.19635 upper bound, got {area}"
        );

        let mut n3 = vec![vec![a, b]];
        multiline_fill(&mut n3, 3, 0.5);
        assert_eq!(n3.len(), 2, "N = 3 emits centre line plus one ring");
        let original = [a, b];
        assert!(
            n3.iter().any(|pl| pl.as_slice() == original.as_slice()),
            "odd N keeps the original centre line"
        );
        let ring = n3
            .iter()
            .find(|pl| pl.as_slice() != original.as_slice())
            .expect("N = 3 ring line");
        assert_eq!(ring.first(), ring.last(), "offset ring is closed");
        for &vertex in ring {
            let dist = point_to_segment_distance_mm(vertex, a, b);
            assert!(
                (dist - 0.5).abs() <= 0.0002,
                "N = 3 ring sits at s = 0.5 mm, got {dist}"
            );
        }

        let mut n4 = vec![vec![a, b]];
        multiline_fill(&mut n4, 4, 0.5);
        assert_eq!(n4.len(), 2, "N = 4 emits two closed outlines");
        let mut ring_distances = Vec::new();
        for ring in &n4 {
            assert_eq!(ring.first(), ring.last(), "N = 4 outlines are closed");
            let mean = ring
                .iter()
                .map(|&v| point_to_segment_distance_mm(v, a, b))
                .sum::<f64>()
                / ring.len() as f64;
            ring_distances.push(mean);
        }
        ring_distances.sort_by(f64::total_cmp);
        assert!((ring_distances[0] - 0.25).abs() <= 0.0005);
        assert!((ring_distances[1] - 0.75).abs() <= 0.0005);
    }

    /// Canonical `FillBase.cpp::multiline_fill` union case: one ClipperOffset
    /// holds every path, so four crossing segments give one outer loop and one
    /// hole (a per-segment implementation yields four loops).
    #[test]
    fn multiline_fill_union_produces_hole() {
        let seg = |x1: f32, y1: f32, x2: f32, y2: f32| {
            vec![Point2::from_mm(x1, y1), Point2::from_mm(x2, y2)]
        };
        let mut polylines = vec![
            seg(-2.0, 0.0, 7.0, 0.0),
            seg(-2.0, 5.0, 7.0, 5.0),
            seg(0.0, -2.0, 0.0, 7.0),
            seg(5.0, -2.0, 5.0, 7.0),
        ];
        multiline_fill(&mut polylines, 2, 0.5);
        assert_eq!(polylines.len(), 2, "union of four bands gives outer + hole");
        assert!(polylines.iter().all(|pl| pl.first() == pl.last()));
        let hole = polylines
            .iter()
            .min_by(|a, b| {
                shoelace_area_mm2(a)
                    .partial_cmp(&shoelace_area_mm2(b))
                    .unwrap()
            })
            .expect("hole loop");
        let hole_area = shoelace_area_mm2(hole);
        assert!(
            (hole_area - 20.25).abs() <= 0.0005,
            "hole area must be 4.5^2 = 20.25 mm^2, got {hole_area}"
        );
        let tol = 2.0 / slicer_ir::UNITS_PER_MM;
        for &vertex in hole {
            for axis in [vertex.x, vertex.y] {
                let mm = axis as f64 / slicer_ir::UNITS_PER_MM;
                assert!(
                    (0.25 - tol..=4.75 + tol).contains(&mm),
                    "hole vertex {mm} must lie in [0.25, 4.75] mm"
                );
            }
        }
    }

    /// Canonical `FillRectilinear::fill_surface_by_multilines` AC-2:
    /// N = 2 pair structure, N = 3 triples, and density conservation.
    ///
    /// `base_angle_rad = 0` is `infill_direction = 0`; canonical
    /// `Fill::_infill_direction` adds `pi/2` and `make_fill_lines` rotates the
    /// vertical lines back by it, so the emitted legs run parallel to the X
    /// axis (direction = infill_direction + 0, the same orientation
    /// `fill_surface_by_lines` emits for angle 0 and `scan_expolygon` emits
    /// for infill_direction 0).
    #[test]
    fn fill_surface_by_multilines_pair_and_triple_structure() {
        let expoly = square(10.0, 10.0, 20.0);
        let reference = Point2::from_mm(10.0, 10.0);
        let spacing = 4071_i64;
        let density = 0.2;
        let sweeps = [(0.0, 0_i64)];
        let contracted_min = 2035_i64;
        let contracted_max = 197_965_i64;
        let leg_length = |polylines: &[Vec<Point2>]| -> f64 {
            polylines
                .iter()
                .map(|pl| {
                    pl.windows(2)
                        .map(|w| point_distance_mm(w[0], w[1]))
                        .sum::<f64>()
                })
                .sum()
        };

        let n1 = fill_surface_by_multilines(&expoly, spacing, density, 1, 0.0, reference, &sweeps);
        let n2 = fill_surface_by_multilines(&expoly, spacing, density, 2, 0.0, reference, &sweeps);
        assert!(!n2.is_empty(), "N = 2 must emit legs");
        let mut ys = Vec::new();
        for leg in &n2 {
            let first = leg[0];
            let last = leg[leg.len() - 1];
            assert!(
                (first.y - last.y).abs() <= 2 && (first.x - last.x).abs() > 100_000,
                "each leg is a straight horizontal segment, got {first:?} -> {last:?}"
            );
            let dx = (last.x - first.x) as f64;
            let dy = (last.y - first.y) as f64;
            let angle = dy.atan2(dx).to_degrees().rem_euclid(180.0);
            let deviation = angle.min(180.0 - angle);
            assert!(
                deviation <= 0.01,
                "leg direction must match infill_direction = 0 (parallel X), got {angle} deg"
            );
            let (lo, hi) = (first.x.min(last.x), first.x.max(last.x));
            assert!(
                (lo - contracted_min).abs() <= 2 && (hi - contracted_max).abs() <= 2,
                "leg spans x = 0.5*s to 20 - 0.5*s, got [{lo}, {hi}]"
            );
            ys.push(first.y);
        }
        ys.sort_unstable();
        assert_eq!(ys.len() % 2, 0, "full pairs expected in this fixture");

        // Expected pair-centre grid: refpt.y = 100000, ls = trunc(4071*2/0.2)
        // = 40710; centres whose both legs lie inside the contracted square.
        let ls = 40_710_i64;
        let refpt_y = 100_000_i64;
        let aligned_min = refpt_y + align_to_grid_floor(0 - refpt_y, ls);
        let half = 2035_i64;
        let mut expected_centres = Vec::new();
        let mut centre = aligned_min;
        while centre < 200_000 + ls {
            if centre - half >= contracted_min && centre + half <= contracted_max {
                expected_centres.push(centre);
            }
            centre += ls;
        }
        assert!(
            expected_centres.len() >= 4,
            "contracted width 19.593 mm must hold at least 4 pairs"
        );
        let observed_centres: Vec<i64> = ys
            .chunks_exact(2)
            .map(|pair| {
                let gap = pair[1] - pair[0];
                assert!(
                    (gap - 4071).abs() <= 2,
                    "pair gap must be s = 4071, got {gap}"
                );
                (pair[0] + pair[1]) / 2
            })
            .collect();
        assert_eq!(observed_centres.len(), expected_centres.len());
        for (observed, expected) in observed_centres.iter().zip(&expected_centres) {
            assert!(
                (observed - expected).abs() <= 1,
                "pair centres must follow the object-centre grid: observed {observed}, expected {expected}"
            );
        }
        for pair in observed_centres.windows(2) {
            assert!((pair[1] - pair[0] - ls).abs() <= 1);
        }
        let s_mm = spacing as f64 / slicer_ir::UNITS_PER_MM;
        let total_n2 = leg_length(&n2);
        let total_n1 = leg_length(&n1);
        assert!(
            (total_n2 - total_n1).abs() <= 2.0 * (20.0 - s_mm) + 1e-6,
            "N = 2 preserves density: N=1 {total_n1} vs N=2 {total_n2}"
        );

        let n3 = fill_surface_by_multilines(&expoly, spacing, density, 3, 0.0, reference, &sweeps);
        let mut ys3: Vec<i64> = n3
            .iter()
            .map(|leg| {
                let first = leg[0];
                let last = leg[leg.len() - 1];
                assert!((first.y - last.y).abs() <= 2);
                let lo = first.x.min(last.x);
                let hi = first.x.max(last.x);
                assert!((lo - contracted_min).abs() <= 2 && (hi - contracted_max).abs() <= 2);
                first.y
            })
            .collect();
        ys3.sort_unstable();
        assert!(
            ys3.len() >= 6 && ys3.len().is_multiple_of(3),
            "complete triples expected"
        );
        let triple_ls = 61_065_i64;
        let mut triple_centres = Vec::new();
        for triple in ys3.chunks_exact(3) {
            assert!((triple[1] - triple[0] - 4071).abs() <= 2);
            assert!((triple[2] - triple[1] - 4071).abs() <= 2);
            triple_centres.push(triple[1]);
        }
        for pair in triple_centres.windows(2) {
            assert!(
                (pair[1] - pair[0] - triple_ls).abs() <= 1,
                "N = 3 centre-to-centre must be trunc(4071*3/0.2) = 61065"
            );
        }
    }

    /// Canonical `FillRectilinear.cpp` static `remove_overlapped` AC-3.
    #[test]
    fn remove_overlapped_drops_close_midpoints_in_order() {
        let a = vec![Point2 { x: 0, y: 0 }, Point2 { x: 100_000, y: 0 }];
        let b = vec![
            Point2 { x: 0, y: 2000 },
            Point2 {
                x: 100_000,
                y: 2000,
            },
        ];
        let c = vec![
            Point2 { x: 0, y: 10_000 },
            Point2 {
                x: 100_000,
                y: 10_000,
            },
        ];
        let d = vec![
            Point2 { x: 50_000, y: 1000 },
            Point2 { x: 60_000, y: 1000 },
            Point2 { x: 60_000, y: 2000 },
            Point2 { x: 50_000, y: 1000 },
        ];
        let mut lines = vec![a.clone(), b, c.clone(), d];
        remove_overlapped(&mut lines, 4000);
        assert_eq!(
            lines,
            vec![a, c],
            "B's midpoint is 2000 from A's; D's degenerate midpoint is 1000 from A's; tolerance is trunc(0.75*4000)=3000"
        );
    }

    fn congruent(coord: i64, target: i64, spacing: i64) -> bool {
        let rem = (coord - target).rem_euclid(spacing);
        rem <= 1 || spacing - rem <= 1
    }

    /// AC-1: `make_fill_lines` grid congruence on a 20 x 20 mm square.
    ///
    /// Spacing 0.45 mm = 4500 port units, density 0.1, so
    /// `line_spacing = trunc(4500 / 0.1) = 45000` units. Every line sits at
    /// `refpt.x - pattern_shift (mod ls)` (`FillRectilinear.cpp::make_fill_lines`).
    #[test]
    fn make_fill_lines_pattern_shift_congruence() {
        let expoly = square(10.0, 10.0, 20.0);
        // Zero offset: every vertex lies inside the input square (+1 unit).
        let poly = ExPolygonWithOffset::new(&expoly, 0.0, 0, 0);
        let ls = 45_000_i64;
        let refpt = Point2::from_mm(10.0, 10.0);
        for pattern_shift in [0_i64, ls / 3, -ls / 3, -2 * ls - 7] {
            let lines = make_fill_lines(&poly, refpt, 0.0, 0, ls, pattern_shift);
            assert!(
                !lines.is_empty(),
                "population guard: pattern_shift {pattern_shift} must emit lines"
            );
            let target = refpt.x - pattern_shift;
            for line in &lines {
                for &p in line {
                    assert!(
                        point_in_polygon_inclusive(p, &expoly) || near_edge(p, &expoly, 1),
                        "make_fill_lines vertex {p:?} must lie inside the input square (+1 unit)"
                    );
                    assert!(
                        congruent(p.x, target, ls),
                        "line x={} must be congruent to refpt.x - pattern_shift = {target} (mod {ls}), pattern_shift={pattern_shift}",
                        p.x
                    );
                }
            }
        }
    }

    /// AC-1: `apply_horiz_move` canonical even/odd `gap_line` arm.
    ///
    /// Hand-derived with `ls = 40000`, `x0 = -757500`, `n = 10`:
    /// - `0`: gap 0 (even) -> `(-757500, 10)`
    /// - `+1.5 ls`: gap trunc(+1.5) = 1 (odd) -> x0 += 1.5ls - 0 = +60000,
    ///   n + 1 -> `(-697500, 11)`
    /// - `-1.5 ls`: gap trunc(-1.5) = -1 (odd) -> x0 += -1.5ls - (-2)ls
    ///   = +0.5ls = +20000, n + 1 -> `(-737500, 11)`
    /// - `+2.5 ls`: gap trunc(+2.5) = 2 (even) -> x0 += 2.5ls - 2ls
    ///   = +0.5ls = +20000 -> `(-737500, 10)`
    /// - `-2.5 ls`: gap trunc(-2.5) = -2 (even, -2 % 2 == 0) ->
    ///   x0 += -2.5ls - (-2)ls = -0.5ls = -20000 -> `(-777500, 10)`
    #[test]
    fn apply_horiz_move_even_and_odd_gap_line() {
        let ls = 40_000_i64;
        let x0 = -757_500_i64;
        let n = 10_usize;
        let cases = [
            (0.0_f64, (-757_500_i64, 10_usize)),
            (1.5 * ls as f64, (-697_500, 11)),
            (-1.5 * ls as f64, (-737_500, 11)),
            (2.5 * ls as f64, (-737_500, 10)),
            (-2.5 * ls as f64, (-777_500, 10)),
        ];
        for (horiz_move, expected) in cases {
            assert_eq!(
                apply_horiz_move(x0, n, horiz_move, ls),
                expected,
                "horiz_move = {horiz_move}"
            );
        }
    }

    /// AC-1: `fill_surface_by_multilines` base offset (`+0.5 * spacing`) then
    /// the `-0.5 * spacing` contraction clip keeps every vertex inside the
    /// contracted 20 x 20 mm square, not merely the input square.
    #[test]
    fn fill_surface_by_multilines_vertices_lie_in_contracted_square() {
        let expoly = square(10.0, 10.0, 20.0);
        let spacing = 4071_i64;
        let density = 0.2;
        let sweeps = [(0.0_f64, 0_i64)];
        let lines = fill_surface_by_multilines(
            &expoly,
            spacing,
            density,
            1,
            0.0,
            Point2::from_mm(10.0, 10.0),
            &sweeps,
        );
        assert!(
            !lines.is_empty(),
            "population guard: multilines must emit legs"
        );
        let contracted = crate::polygon_ops::offset(
            std::slice::from_ref(&expoly),
            -(0.5 * spacing as f64 / slicer_ir::UNITS_PER_MM) as f32,
            crate::polygon_ops::OffsetJoinType::Miter,
            0.0,
        );
        assert!(!contracted.is_empty(), "contraction must be non-empty");
        let contracted = contracted[0].clone();
        for line in &lines {
            for &p in line {
                assert!(
                    point_in_polygon_inclusive(p, &contracted) || near_edge(p, &contracted, 1),
                    "vertex {p:?} must lie inside the contracted square (+1 unit)"
                );
            }
        }
    }

    /// AC-1: `fill_surface_by_lines` with `consistent_pattern` at an
    /// off-origin object box centred at `(40, 60)` mm and `angle = pi`.
    ///
    /// Hand-derived in the rotated frame centred at `c.rotated(-rotate_angle)`:
    /// rotate_angle = pi + pi/2 = 3pi/2; c = (400000, 600000);
    /// c.rotated(-3pi/2) = (-600000, 400000).
    /// Extended box: origin-centred [-100000, 100000]^2 scaled by sqrt(2)
    /// truncates to [-141421, 141421], giving
    /// x in [-741421, -458579], y in [258579, 541421].
    /// ls = trunc(4500 / 0.2) = 22500; aligned min x = -600000 +
    /// floor(-141421/22500)*22500 = -757500;
    /// width = -458579 - (-757500) = 298921;
    /// n_vlines = (298921 + 22499) / 22500 = 14; x0 = -757500.
    /// A verbatim origin-frame port leaves x0 = +300000 (no line intersects
    /// the rotated polygon at x' < 0) and n_vlines = 9.
    #[test]
    fn contour_connect_traverses_canonical_contour_links() {
        use std::collections::BTreeSet;

        let expoly = square(40.0, 55.0, 20.0);
        let spacing = spacing_units_045_02();
        let base = LinesParams {
            spacing_units: spacing,
            density: 0.25,
            angle_rad: 0.0,
            reference: Point2::from_mm(40.0, 55.0),
            monotonic: false,
            contour_connect: false,
            ..LinesParams::default()
        };
        let raw = fill_surface_by_lines(&expoly, &base);
        let connected = fill_surface_by_lines(
            &expoly,
            &LinesParams {
                contour_connect: true,
                ..base
            },
        );
        assert_eq!(spacing, 4_071);
        let ls = (spacing as f64 / 0.25) as i64;
        assert_eq!(ls, 16_284);
        assert_eq!(raw.spacing_units, connected.spacing_units);

        // Raw branch: independent OUTER_LOW..OUTER_HIGH segments spanning the
        // outer offset polygon (width - 2 * offset1 = 200000 - 406).
        assert!(!raw.polylines.is_empty(), "population guard: raw emits");
        assert!(raw.polylines.iter().all(|pl| pl.len() == 2));
        let outer_len = 200_000 - 2 * 203;
        for pl in &raw.polylines {
            let len = (pl[1].x - pl[0].x).abs();
            assert!(
                (len - outer_len).abs() <= 2,
                "raw span {len} must equal outer polygon width {outer_len}"
            );
        }

        // Canonical traversal: connected polylines carrying the same grid line
        // coordinates (horizontal world lines at constant y) plus contour links.
        assert!(!connected.polylines.is_empty(), "connected emits");
        assert!(
            connected.polylines.iter().any(|pl| pl.len() > 2),
            "traversal must chain fill lines into multi-point polylines"
        );
        assert!(
            connected.polylines.len() < raw.polylines.len(),
            "traversal must reduce independent segments to connected paths"
        );
        let raw_lines: BTreeSet<i64> = raw.polylines.iter().map(|pl| pl[0].y).collect();
        let connected_ys: BTreeSet<i64> = connected
            .polylines
            .iter()
            .flat_map(|pl| pl.iter().map(|p| p.y))
            .collect();
        assert_eq!(
            raw_lines, connected_ys,
            "traversal must preserve the fill-line grid coordinates"
        );

        let inner_len = 200_000 - 2 * 2_035;
        let mut fill_lengths = Vec::new();
        let mut connector_lengths = Vec::new();
        for pl in &connected.polylines {
            for pair in pl.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                if a.y == b.y {
                    assert_ne!(a.x, b.x, "zero-length fill segment");
                    fill_lengths.push((b.x - a.x).abs());
                } else if a.x == b.x {
                    connector_lengths.push((b.y - a.y).abs());
                } else {
                    panic!("unexpected non-orthogonal connector {a:?} -> {b:?}");
                }
            }
        }
        assert!(
            !connector_lengths.is_empty(),
            "population guard: contour links emitted"
        );
        for len in &connector_lengths {
            assert!(
                (len - ls).abs() <= 2,
                "contour link must span one line pitch {ls}, got {len}"
            );
        }
        assert!(
            fill_lengths.iter().any(|&len| (len - inner_len).abs() <= 2),
            "middle fill lines must span the inner polygon width {inner_len}"
        );
        assert!(
            fill_lengths.iter().all(|&len| len <= outer_len + 2),
            "no fill span may exceed the outer polygon width {outer_len}"
        );
        for pl in &connected.polylines {
            for &p in pl {
                assert!(
                    point_in_polygon_inclusive(p, &expoly) || near_edge(p, &expoly, 1),
                    "traversal vertex {p:?} must stay inside the input polygon"
                );
            }
        }
    }

    #[test]
    fn fill_surface_by_lines_consistent_pattern_off_origin_rotated_frame() {
        let expoly = square(40.0, 60.0, 10.0);
        let object_bbox = BoundingBox2 {
            min: Point2::from_mm(30.0, 50.0),
            max: Point2::from_mm(50.0, 70.0),
        };
        let params = LinesParams {
            spacing_units: 4500,
            density: 0.2,
            angle_rad: std::f64::consts::PI,
            reference: Point2 {
                x: (object_bbox.min.x + object_bbox.max.x) / 2,
                y: (object_bbox.min.y + object_bbox.max.y) / 2,
            },
            consistent_pattern: Some(object_bbox),
            ..LinesParams::default()
        };
        let rotate_angle = params.angle_rad + FRAC_PI_2;
        let poly = ExPolygonWithOffset::new(
            &expoly,
            -rotate_angle,
            (-(0.5 - INFILL_OVERLAP_OVER_SPACING) * params.spacing_units as f64) as i64,
            (-0.5 * params.spacing_units as f64) as i64,
        );
        let grid = compute_fill_grid(poly.bounding_box_src(), &params, rotate_angle)
            .expect("non-degenerate grid");
        assert_eq!(grid.line_spacing, 22_500);
        assert_eq!(grid.x0, -757_500, "first grid line x in rotated frame");
        assert_eq!(grid.n_vlines, 14, "grid line count in rotated frame");

        let out = fill_surface_by_lines(&expoly, &params);
        assert!(
            !out.polylines.is_empty(),
            "population guard: consistent-pattern grid intersects the polygon"
        );
        let refpt_x = -600_000_i64;
        for polyline in &out.polylines {
            for &p in polyline {
                let rotated = rotate_point(p, -rotate_angle);
                assert!(
                    congruent(rotated.x, refpt_x, 22_500),
                    "emitted line x'={} must be congruent to refpt.x={refpt_x} (mod 22500)",
                    rotated.x
                );
            }
        }
    }
}
