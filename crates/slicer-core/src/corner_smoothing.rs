// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Fill/FillCornerSmoothing.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Corner smoothing for infill paths (canonical `CornerSmoother`).
//!
//! Ports `Fill/FillCornerSmoothing.{hpp,cpp}`: `CornerSmoother`, `sanitize_smooth_factor`,
//! `flatten_bezier`, `subdivide_bezier`, `is_bezier_flat`,
//! `smooth_polyline_corners`, `smooth_polylines_corners` and
//! `smooth_polygons_corners`.
//!
//! All arithmetic is `f64` in the caller's coordinate units; emitted output
//! points round with `floor(x + 0.5)` onto the caller's integer grid. Canonical's
//! `CornerFilter` veto is omitted because no caller in this tree passes one.

use slicer_ir::{Point2, Polygon};

/// Canonical `EPSILON` (`libslic3r.h`) in caller units.
pub const EPSILON: f64 = 1e-4;

/// Turns sharper than this cosine are left sharp (hairpins).
const MIN_SMOOTHED_TURN_COSINE: f64 = -0.9;

type Vec2d = [f64; 2];
type QuinticBezier = [Vec2d; 6];

#[inline]
fn add(a: Vec2d, b: Vec2d) -> Vec2d {
    [a[0] + b[0], a[1] + b[1]]
}

#[inline]
fn sub(a: Vec2d, b: Vec2d) -> Vec2d {
    [a[0] - b[0], a[1] - b[1]]
}

#[inline]
fn scale(a: Vec2d, k: f64) -> Vec2d {
    [a[0] * k, a[1] * k]
}

#[inline]
fn dot(a: Vec2d, b: Vec2d) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

#[inline]
fn cross(a: Vec2d, b: Vec2d) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

#[inline]
fn norm(a: Vec2d) -> f64 {
    (a[0] * a[0] + a[1] * a[1]).sqrt()
}

/// Canonical `sanitize_smooth_factor`: NaN or infinite disables smoothing,
/// everything else is clamped to `[0, 1]`.
#[must_use]
pub fn sanitize_smooth_factor(smooth_factor: f64) -> f64 {
    if smooth_factor.is_finite() {
        smooth_factor.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn is_on_straight_run(previous: Vec2d, vertex: Vec2d, next: Vec2d) -> bool {
    let incoming_leg = sub(vertex, previous);
    let outgoing_leg = sub(next, vertex);
    let incoming_length = norm(incoming_leg);
    let outgoing_length = norm(outgoing_leg);
    if incoming_length < EPSILON || outgoing_length < EPSILON {
        return true;
    }
    let incoming = scale(incoming_leg, 1.0 / incoming_length);
    let outgoing = scale(outgoing_leg, 1.0 / outgoing_length);
    dot(incoming, outgoing) > 0.0 && cross(incoming, outgoing).abs() < EPSILON
}

fn is_bezier_flat(curve: &QuinticBezier, incoming: Vec2d, outgoing: Vec2d, deviation: f64) -> bool {
    // Canonical maps the control point through the (incoming, outgoing) basis
    // via a 2-D vector `c.x * incoming + c.y * outgoing`.
    let map = |c: Vec2d| -> Vec2d {
        [
            c[0] * incoming[0] + c[1] * outgoing[0],
            c[0] * incoming[1] + c[1] * outgoing[1],
        ]
    };
    let chord = map(sub(curve[5], curve[0]));
    let chord_length_sq = dot(chord, chord);
    let max_cross_sq = deviation * deviation * chord_length_sq;
    for c in &curve[1..5] {
        let offset = map(sub(*c, curve[0]));
        let cr = chord[0] * offset[1] - chord[1] * offset[0];
        if cr * cr > max_cross_sq {
            return false;
        }
    }
    true
}

fn subdivide_bezier(curve: &QuinticBezier, left: &mut QuinticBezier, right: &mut QuinticBezier) {
    let mut subdivision = *curve;
    left[0] = subdivision[0];
    right[5] = subdivision[5];
    for level in 1..curve.len() {
        for i in 0..(curve.len() - level) {
            subdivision[i] = scale(add(subdivision[i], subdivision[i + 1]), 0.5);
        }
        left[level] = subdivision[0];
        right[curve.len() - level - 1] = subdivision[curve.len() - level - 1];
    }
}

fn flatten_bezier(
    curve: &QuinticBezier,
    incoming: Vec2d,
    outgoing: Vec2d,
    deviation: f64,
    output: &mut Vec<Vec2d>,
) {
    const MAX_DEPTH: usize = 16;
    let mut subcurves = vec![[[0.0; 2]; 6]; 2];
    {
        let (left, right) = subcurves.split_at_mut(1);
        subdivide_bezier(curve, &mut left[0], &mut right[0]);
    }
    for _depth in 1..MAX_DEPTH {
        let all_flat = subcurves
            .iter()
            .all(|c| is_bezier_flat(c, incoming, outgoing, deviation));
        if all_flat {
            break;
        }
        let mut finer = vec![[[0.0; 2]; 6]; subcurves.len() * 2];
        for i in 0..subcurves.len() {
            let (left, right) = finer.split_at_mut(i * 2 + 1);
            subdivide_bezier(&subcurves[i], &mut left[i * 2], &mut right[0]);
        }
        subcurves = finer;
    }
    output.clear();
    output.reserve(subcurves.len());
    for c in &subcurves {
        output.push(c[5]);
    }
}

/// Canonical `CornerSmoother`: replaces sharp corners with quintic curves.
#[derive(Debug, Clone)]
pub struct CornerSmoother {
    corner_distance_ratio: f64,
    tolerance: f64,
    max_corner_distance: f64,
    corner_points: Vec<Vec2d>,
    cached_coefficients: Vec<Vec2d>,
    cached_distance: f64,
    cached_cosine: f64,
    has_cached_coefficients: bool,
    window: [Vec2d; 3],
    held: usize,
}

impl CornerSmoother {
    /// Build a smoother with canonical's `smooth_factor`, `tolerance` and
    /// `max_corner_distance` (0 leaves the reach uncapped).
    #[must_use]
    pub fn new(smooth_factor: f64, tolerance: f64, max_corner_distance: f64) -> Self {
        Self {
            corner_distance_ratio: 0.5 * sanitize_smooth_factor(smooth_factor),
            tolerance,
            max_corner_distance,
            corner_points: Vec::new(),
            cached_coefficients: Vec::new(),
            cached_distance: 0.0,
            cached_cosine: 0.0,
            has_cached_coefficients: false,
            window: [[0.0; 2]; 3],
            held: 0,
        }
    }

    /// Whether smoothing is active (`corner_distance_ratio > 0`).
    #[must_use]
    pub fn enabled(&self) -> bool {
        self.corner_distance_ratio > 0.0
    }

    /// Push one input point, emitting any points that can already be finalised.
    pub fn push<Emit>(&mut self, point: Vec2d, emit: &mut Emit)
    where
        Emit: FnMut(Vec2d),
    {
        if self.held == 0 {
            emit(point);
            self.window[0] = point;
            self.held = 1;
            return;
        }
        if self.held > 1
            && is_on_straight_run(
                self.window[self.held - 2],
                self.window[self.held - 1],
                point,
            )
        {
            self.window[self.held - 1] = point;
            return;
        }
        if self.held < 3 {
            self.window[self.held] = point;
            self.held += 1;
            return;
        }
        self.emit_corner(self.window[0], self.window[1], self.window[2], emit);
        self.window[0] = self.window[1];
        self.window[1] = self.window[2];
        self.window[2] = point;
    }

    /// Emit the last point of the path and prepare the smoother for a new one.
    pub fn flush<Emit>(&mut self, emit: &mut Emit)
    where
        Emit: FnMut(Vec2d),
    {
        if self.held > 2 {
            self.emit_corner(self.window[0], self.window[1], self.window[2], emit);
        }
        if self.held > 1 {
            emit(self.window[self.held - 1]);
        }
        self.held = 0;
    }

    fn emit_corner<Emit>(&mut self, previous: Vec2d, corner: Vec2d, next: Vec2d, emit: &mut Emit)
    where
        Emit: FnMut(Vec2d),
    {
        self.round_corner(previous, corner, next);
        for point in &self.corner_points {
            emit(*point);
        }
    }

    fn round_corner(&mut self, previous: Vec2d, corner: Vec2d, next: Vec2d) {
        self.corner_points.clear();
        let incoming_leg = sub(corner, previous);
        let outgoing_leg = sub(next, corner);
        let incoming_length = norm(incoming_leg);
        let outgoing_length = norm(outgoing_leg);
        if incoming_length < EPSILON || outgoing_length < EPSILON {
            self.corner_points.push(corner);
            return;
        }
        let incoming = scale(incoming_leg, 1.0 / incoming_length);
        let outgoing = scale(outgoing_leg, 1.0 / outgoing_length);
        let cr = cross(incoming, outgoing);
        if cr.abs() < EPSILON || dot(incoming, outgoing) < MIN_SMOOTHED_TURN_COSINE {
            self.corner_points.push(corner);
            return;
        }
        let mut corner_distance = self.corner_distance_ratio * incoming_length.min(outgoing_length);
        if self.max_corner_distance > 0.0 {
            corner_distance = corner_distance.min(self.max_corner_distance);
        }
        let curve_start = sub(corner, scale(incoming, corner_distance));
        let curve_end = add(corner, scale(outgoing, corner_distance));
        let _ = curve_end;
        let coefficients = self.curve_coefficients(corner_distance, incoming, outgoing);
        self.corner_points.reserve(coefficients.len() + 1);
        self.corner_points.push(curve_start);
        for coefficient in coefficients {
            self.corner_points.push(add(
                corner,
                add(
                    scale(incoming, coefficient[0]),
                    scale(outgoing, coefficient[1]),
                ),
            ));
        }
    }

    fn curve_coefficients(
        &mut self,
        corner_distance: f64,
        incoming: Vec2d,
        outgoing: Vec2d,
    ) -> Vec<Vec2d> {
        let cosine = dot(incoming, outgoing);
        if self.has_cached_coefficients
            && corner_distance == self.cached_distance
            && cosine == self.cached_cosine
        {
            return self.cached_coefficients.clone();
        }
        let d = corner_distance;
        let corner_curve: QuinticBezier = [
            [-d, 0.0],
            [-0.7 * d, 0.0],
            [-0.4 * d, 0.0],
            [0.0, 0.4 * d],
            [0.0, 0.7 * d],
            [0.0, d],
        ];
        let deviation = if self.tolerance > 0.0 && self.tolerance.is_finite() {
            self.tolerance
        } else {
            EPSILON
        };
        let mut coefficients = Vec::new();
        flatten_bezier(
            &corner_curve,
            incoming,
            outgoing,
            deviation,
            &mut coefficients,
        );
        self.cached_coefficients = coefficients.clone();
        self.cached_distance = corner_distance;
        self.cached_cosine = cosine;
        self.has_cached_coefficients = true;
        coefficients
    }
}

fn round_grid(point: Vec2d) -> Point2 {
    Point2 {
        x: (point[0] + 0.5).floor() as i64,
        y: (point[1] + 0.5).floor() as i64,
    }
}

fn remove_duplicate_points(points: &mut Vec<Point2>) {
    let mut out: Vec<Point2> = Vec::with_capacity(points.len());
    for point in points.iter().copied() {
        if out.last().copied() != Some(point) {
            out.push(point);
        }
    }
    *points = out;
}

fn smooth_corners(points: &[Point2], polygon: bool, smoother: &mut CornerSmoother) -> Vec<Point2> {
    let mut skip = if polygon { 1usize } else { 0usize };
    let mut smoothed: Vec<Point2> = Vec::with_capacity(2 * points.len());
    {
        let mut emit = |point: Vec2d| {
            if skip > 0 {
                skip -= 1;
                return;
            }
            smoothed.push(round_grid(point));
        };
        if polygon {
            if let Some(last) = points.last() {
                smoother.push([last.x as f64, last.y as f64], &mut emit);
            }
        }
        for point in points {
            smoother.push([point.x as f64, point.y as f64], &mut emit);
        }
        if polygon {
            if let Some(first) = points.first() {
                smoother.push([first.x as f64, first.y as f64], &mut emit);
            }
        }
        smoother.flush(&mut emit);
    }
    if polygon {
        smoothed.pop();
    }
    smoothed
}

/// Round the corners of one open polyline in place (`smooth_polyline_corners`).
///
/// Paths with fewer than three points are left untouched.
pub fn smooth_polyline_corners(
    polyline: &mut Vec<Point2>,
    smooth_factor: f64,
    tolerance: f64,
    max_corner_distance: f64,
) {
    let mut smoother = CornerSmoother::new(smooth_factor, tolerance, max_corner_distance);
    if !smoother.enabled() || polyline.len() < 3 {
        return;
    }
    *polyline = smooth_corners(polyline, false, &mut smoother);
    remove_duplicate_points(polyline);
}

/// Round the corners of every open polyline in place (`smooth_polylines_corners`).
pub fn smooth_polylines_corners(
    polylines: &mut Vec<Vec<Point2>>,
    smooth_factor: f64,
    tolerance: f64,
    max_corner_distance: f64,
) {
    if sanitize_smooth_factor(smooth_factor) == 0.0 {
        return;
    }
    for polyline in polylines {
        smooth_polyline_corners(polyline, smooth_factor, tolerance, max_corner_distance);
    }
}

/// Round every vertex of every polygon (`smooth_polygons_corners`).
pub fn smooth_polygons_corners(
    polygons: &mut Vec<Polygon>,
    smooth_factor: f64,
    tolerance: f64,
    max_corner_distance: f64,
) {
    let mut smoother = CornerSmoother::new(smooth_factor, tolerance, max_corner_distance);
    if !smoother.enabled() {
        return;
    }
    for polygon in polygons {
        if polygon.points.len() < 3 {
            continue;
        }
        polygon.points = smooth_corners(&polygon.points, true, &mut smoother);
        remove_duplicate_points(&mut polygon.points);
        if polygon.points.len() > 1 && polygon.points.first() == polygon.points.last() {
            polygon.points.pop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_polyline(points: &[(i64, i64)], factor: f64, tolerance: f64, max: f64) -> Vec<Point2> {
        let mut polyline: Vec<Point2> = points.iter().map(|&(x, y)| Point2 { x, y }).collect();
        smooth_polyline_corners(&mut polyline, factor, tolerance, max);
        polyline
    }

    /// Canonical `CornerSmoother::round_corner` / `flatten_bezier`: for a right
    /// angle of leg 10000 with factor 1.0 and tolerance 10, `d = 0.5*10000 = 5000`,
    /// so the curve runs from `(5000, 0)` to `(10000, 5000)`.
    #[test]
    fn ac2_right_angle_curve_geometry() {
        let out = run_polyline(&[(0, 0), (10000, 0), (10000, 10000)], 1.0, 10.0, 0.0);
        assert_eq!(out.first(), Some(&Point2 { x: 0, y: 0 }));
        assert_eq!(out.last(), Some(&Point2 { x: 10000, y: 10000 }));
        assert_eq!(out[1], Point2 { x: 5000, y: 0 });
        assert_eq!(out[out.len() - 2], Point2 { x: 10000, y: 5000 });
        assert!(
            !out.contains(&Point2 { x: 10000, y: 0 }),
            "the original corner must be replaced"
        );
        // Every curve point lies inside the triangle (5000,0), (10000,0), (10000,5000):
        // x >= 5000, y >= 0, and y <= x - 5000 (below the hypotenuse).
        for p in &out[1..out.len() - 1] {
            let dx = p.x - 5000;
            let y = p.y;
            assert!(
                dx >= 0 && y >= 0 && y <= dx && y <= 5000,
                "curve point {p:?} outside triangle"
            );
        }
    }

    #[test]
    fn ac2_factor_half_and_zero_and_nan() {
        let half = run_polyline(&[(0, 0), (10000, 0), (10000, 10000)], 0.5, 10.0, 0.0);
        assert_eq!(half[1], Point2 { x: 7500, y: 0 });

        let input = vec![
            Point2 { x: 0, y: 0 },
            Point2 { x: 10000, y: 0 },
            Point2 { x: 10000, y: 10000 },
        ];
        let zero = run_polyline(&[(0, 0), (10000, 0), (10000, 10000)], 0.0, 10.0, 0.0);
        assert_eq!(zero, input);
        let nan = run_polyline(&[(0, 0), (10000, 0), (10000, 10000)], f64::NAN, 10.0, 0.0);
        assert_eq!(nan, input);
    }

    #[test]
    fn ac2_hairpin_keeps_corner_and_max_distance_caps_reach() {
        let hairpin = run_polyline(&[(0, 0), (10000, 0), (0, 100)], 1.0, 10.0, 0.0);
        assert!(
            hairpin.contains(&Point2 { x: 10000, y: 0 }),
            "hairpin corner must stay sharp: {hairpin:?}"
        );
        let capped = run_polyline(&[(0, 0), (10000, 0), (10000, 10000)], 1.0, 10.0, 1000.0);
        assert_eq!(capped[1], Point2 { x: 9000, y: 0 });
    }

    #[test]
    fn ac2_polygons_round_all_four_square_vertices() {
        let mut polygons = vec![Polygon {
            points: vec![
                Point2 { x: 0, y: 0 },
                Point2 { x: 10000, y: 0 },
                Point2 { x: 10000, y: 10000 },
                Point2 { x: 0, y: 10000 },
            ],
        }];
        smooth_polygons_corners(&mut polygons, 1.0, 10.0, 0.0);
        let out = &polygons[0].points;
        assert!(out.len() > 4, "square corners must expand into curves");
        for corner in [
            Point2 { x: 0, y: 0 },
            Point2 { x: 10000, y: 0 },
            Point2 { x: 10000, y: 10000 },
            Point2 { x: 0, y: 10000 },
        ] {
            assert!(
                !out.contains(&corner),
                "corner {corner:?} must be replaced by a curve"
            );
        }
    }
}
