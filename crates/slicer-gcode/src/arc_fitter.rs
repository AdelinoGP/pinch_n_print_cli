// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source paths:
//   src/libslic3r/ArcFitter.cpp
//   src/libslic3r/ArcFitter.hpp
//   src/libslic3r/Circle.cpp
//   src/libslic3r/Circle.hpp
//   src/libslic3r/Polyline.cpp
//   src/libslic3r/GCodeWriter.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! XY-plane circular-arc fitting for the G-code emitter
//! (`enable_arc_fitting` / `G2`/`G3`).
//!
//! Ports the canonical `ArcFitter::do_arc_fitting` +
//! `ArcSegment::try_create_arc` + `Polyline::simplify_by_fitting_arc`
//! (`ArcFitter.cpp`, `Circle.cpp`, `Polyline.cpp`) shape:
//!
//! - greedily grows a contiguous extrusion run while a three-point (with
//!   least-square fallback over interior points) circle fit keeps every vertex
//!   and every segment's closest point to the center within the `resolution`
//!   tolerance and the monotonic angular sweep contains all vertices;
//! - emits arcs with at least three coalesced segments (`>= 4` points);
//! - writes canonical `G2` (CW) / `G3` (CCW) `X Y I J E [F]` text where `I`/`J`
//!   are the center offsets relative to the arc start, matching
//!   `GCodeWriter::extrude_arc_to_xy` / `GCodeG2G3Formatter`;
//! - emits `Raw` commands (no `GCodeCommand` / WIT change). `E` is written in
//!   the emitter's active relative (`M83`, \(\Delta E\)) or absolute (`M82`,
//!   cumulative E) mode and the serializer's raw-arc E accumulator keeps
//!   subsequent `G1` moves E-synced.

use slicer_ir::{ExtrusionRole, GCodeCommand};

use crate::serialize::{push_fixed_e5, push_fixed_trimmed};

/// Canonical `DEFAULT_SCALED_MAX_RADIUS` (`Circle.hpp`), millimetres.
const MAX_RADIUS_MM: f64 = 2000.0;
/// Canonical `DEFAULT_ARC_LENGTH_PERCENT_TOLERANCE` (`Circle.hpp`).
const ARC_LENGTH_PERCENT_TOLERANCE: f64 = 0.05;
/// Canonical `EPSILON` (`libslic3r.h`), millimetres.
const EPSILON_MM: f64 = 1e-4;
/// Smallest coalesced segment count accepted as an arc.
const MIN_ARC_SEGMENTS: usize = 3;

/// One contiguous linear extrusion segment ending at `(x, y, z)`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RunSegment {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) z: f32,
    pub(crate) e_abs: f32,
    pub(crate) f: f32,
    pub(crate) width: f32,
    pub(crate) flow_factor: f32,
    pub(crate) tool: u32,
}

/// Start point of a pending arc candidate run (emitted coordinates).
#[derive(Debug, Clone, Copy)]
pub(crate) struct RunStart {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) e_abs_before: f32,
}

/// A pending run of consecutive extrusion segments eligible for arc fitting.
#[derive(Debug, Default)]
pub(crate) struct ArcRun {
    start: Option<RunStart>,
    segments: Vec<RunSegment>,
}

impl ArcRun {
    /// Create a new pending run beginning at `start`.
    pub(crate) fn new(start: RunStart) -> Self {
        Self {
            start: Some(start),
            segments: Vec::new(),
        }
    }

    /// Whether the last segment in this run shares the coalescing metadata
    /// (`width`, `flow_factor`, `tool_index`, feedrate) of the new segment.
    /// `None` (empty) is compatible with anything.
    pub(crate) fn last_matches(&self, width: f32, flow_factor: f32, tool: u32, f: f32) -> bool {
        self.segments.last().is_none_or(|last| {
            last.width == width
                && last.flow_factor == flow_factor
                && last.tool == tool
                && last.f == f
        })
    }

    /// Append one more constant-Z, positive-E extrusion segment.
    pub(crate) fn push(&mut self, segment: RunSegment) {
        self.segments.push(segment);
    }

    /// Whether any segment has been buffered.
    pub(crate) fn is_empty(&self) -> bool {
        self.segments.is_empty()
    }
}

/// Emit a pending run as `G2`/`G3` `Raw` commands where possible and linear
/// `GCodeCommand::Move` commands elsewhere, preserving exact total E.
pub(crate) fn emit_run(
    run: &ArcRun,
    role: &ExtrusionRole,
    relative: bool,
    xy_decimals: u32,
    resolution_mm: f64,
    commands: &mut Vec<GCodeCommand>,
) {
    let Some(run_start) = run.start else {
        return;
    };
    if run.segments.is_empty() {
        return;
    }

    let tolerance = resolution_mm.max(f64::from(slicer_ir::RESOLUTION_FLOOR_MM));
    let mut points = Vec::with_capacity(run.segments.len() + 1);
    points.push(Point2f {
        x: f64::from(run_start.x),
        y: f64::from(run_start.y),
    });
    for segment in &run.segments {
        points.push(Point2f {
            x: f64::from(segment.x),
            y: f64::from(segment.y),
        });
    }

    let spans = plan_spans(&points, tolerance);
    let mut last_f: Option<f32> = None;
    for span in spans {
        match span {
            FitSpan::Linear { start, end } => {
                for point_index in (start + 1)..=end {
                    let segment = run.segments[point_index - 1];
                    commands.push(GCodeCommand::Move {
                        x: Some(segment.x),
                        y: Some(segment.y),
                        z: Some(segment.z),
                        e: Some(segment.e_abs),
                        f: Some(segment.f),
                        role: role.clone(),
                    });
                    last_f = Some(segment.f);
                }
            }
            FitSpan::Arc { start, end, arc } => {
                let segment = run.segments[end - 1];
                let start_segment = &run.segments[start];
                let start_x = if start == 0 {
                    f64::from(run_start.x)
                } else {
                    f64::from(run.segments[start - 1].x)
                };
                let start_y = if start == 0 {
                    f64::from(run_start.y)
                } else {
                    f64::from(run.segments[start - 1].y)
                };
                let e_before = if start == 0 {
                    f64::from(run_start.e_abs_before)
                } else {
                    f64::from(run.segments[start - 1].e_abs)
                };
                let e_value = if relative {
                    f64::from(segment.e_abs) - e_before
                } else {
                    f64::from(segment.e_abs)
                };
                let i_offset = arc.center.x - start_x;
                let j_offset = arc.center.y - start_y;
                let mut text = String::from(match arc.direction {
                    ArcDirection::Ccw => "G3",
                    ArcDirection::Cw => "G2",
                });
                text.push_str(" X");
                push_fixed_trimmed(&mut text, segment.x, xy_decimals);
                text.push_str(" Y");
                push_fixed_trimmed(&mut text, segment.y, xy_decimals);
                text.push_str(" I");
                push_fixed_trimmed(&mut text, i_offset as f32, xy_decimals);
                text.push_str(" J");
                push_fixed_trimmed(&mut text, j_offset as f32, xy_decimals);
                text.push_str(" E");
                push_fixed_e5(&mut text, e_value);
                // Sticky F: emit only when it differs from the previous
                // emitted motion in this run.
                if last_f != Some(start_segment.f) {
                    text.push_str(" F");
                    push_fixed_trimmed(&mut text, start_segment.f, 4);
                }
                last_f = Some(start_segment.f);
                commands.push(GCodeCommand::Raw { text });
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Point2f {
    x: f64,
    y: f64,
}

impl Point2f {
    fn distance(self, other: Point2f) -> f64 {
        ((self.x - other.x).powi(2) + (self.y - other.y).powi(2)).sqrt()
    }

    fn polar(self, center: Point2f) -> f64 {
        let mut theta = (self.y - center.y).atan2(self.x - center.x);
        if theta < 0.0 {
            theta += std::f64::consts::TAU;
        }
        theta
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArcDirection {
    Cw,
    Ccw,
}

#[derive(Debug, Clone, Copy)]
struct Circle {
    center: Point2f,
    radius: f64,
}

#[derive(Debug, Clone, Copy)]
struct ArcSegment {
    center: Point2f,
    direction: ArcDirection,
    sweep: f64,
}

#[derive(Debug, Clone, Copy)]
enum FitSpan {
    Linear {
        start: usize,
        end: usize,
    },
    Arc {
        start: usize,
        end: usize,
        arc: ArcSegment,
    },
}

fn polyline_length(points: &[Point2f]) -> f64 {
    points
        .windows(2)
        .map(|pair| pair[0].distance(pair[1]))
        .sum()
}

/// Three-point circle through `p1`, `p2`, `p3` (canonical
/// `Circle::try_create_circle(p1, p2, p3, max_radius, ...)`).
fn circle_from_three(p1: Point2f, p2: Point2f, p3: Point2f) -> Option<Circle> {
    let x1 = p1.x;
    let y1 = p1.y;
    let x2 = p2.x;
    let y2 = p2.y;
    let x3 = p3.x;
    let y3 = p3.y;

    // Canonical collinearity guard: twice the triangle area.
    if ((y1 - y2) * (x1 - x3) - (y1 - y3) * (x1 - x2)).abs() <= 1e-9 {
        return None;
    }
    let a = x1 * (y2 - y3) - y1 * (x2 - x3) + x2 * y3 - x3 * y2;
    if a.abs() < 1e-12 {
        return None;
    }
    let b = (x1 * x1 + y1 * y1) * (y3 - y2)
        + (x2 * x2 + y2 * y2) * (y1 - y3)
        + (x3 * x3 + y3 * y3) * (y2 - y1);
    let c = (x1 * x1 + y1 * y1) * (x2 - x3)
        + (x2 * x2 + y2 * y2) * (x3 - x1)
        + (x3 * x3 + y3 * y3) * (x1 - x2);
    let center = Point2f {
        x: -b / (2.0 * a),
        y: -c / (2.0 * a),
    };
    let radius = center.distance(p1);
    if !radius.is_finite() || radius <= 0.0 || radius > MAX_RADIUS_MM {
        return None;
    }
    Some(Circle { center, radius })
}

/// Closest point on segment `p1`-`p2` to `center` (canonical
/// `Circle::get_closest_perpendicular_point`). Returns `None` when the closest
/// point is an endpoint (`t <= 0` or `t >= 1`), matching canonical.
fn closest_point_on_segment(p1: Point2f, p2: Point2f, center: Point2f) -> Option<Point2f> {
    let dx = p2.x - p1.x;
    let dy = p2.y - p1.y;
    let denom = dx * dx + dy * dy;
    if denom == 0.0 {
        return None;
    }
    let t = ((center.x - p1.x) * dx + (center.y - p1.y) * dy) / denom;
    if t <= 0.0 || t >= 1.0 {
        return None;
    }
    Some(Point2f {
        x: p1.x + t * dx,
        y: p1.y + t * dy,
    })
}

/// Canonical `Circle::is_over_deviation`: every interior vertex and every
/// segment's closest point to the center must lie within `tolerance` of the
/// circle's radius.
fn circle_over_deviation(circle: Circle, points: &[Point2f], tolerance: f64) -> bool {
    for (index, point) in points.iter().enumerate() {
        if index != 0 && (circle.center.distance(*point) - circle.radius).abs() > tolerance {
            return true;
        }
        if let Some(next) = points.get(index + 1) {
            if let Some(closest) = closest_point_on_segment(*point, *next, circle.center) {
                if (circle.center.distance(closest) - circle.radius).abs() > tolerance {
                    return true;
                }
            }
        }
    }
    false
}

/// Canonical `Circle::get_deviation_sum_squared`: reject any interior vertex or
/// segment projection over tolerance, otherwise return the sum of squared
/// deviations.
fn circle_deviation_sum_squared(circle: Circle, points: &[Point2f], tolerance: f64) -> Option<f64> {
    let mut total = 0.0_f64;
    for point in points.iter().skip(1).take(points.len().saturating_sub(2)) {
        let deviation = (circle.center.distance(*point) - circle.radius).abs();
        if deviation > tolerance {
            return None;
        }
        total += deviation * deviation;
    }
    for pair in points.windows(2) {
        if let Some(closest) = closest_point_on_segment(pair[0], pair[1], circle.center) {
            let deviation = (circle.center.distance(closest) - circle.radius).abs();
            if deviation > tolerance {
                return None;
            }
            total += deviation * deviation;
        }
    }
    Some(total)
}

/// Canonical `Circle::try_create_circle(points, max_radius, tolerance, ...)`.
fn circle_from_points(points: &[Point2f], tolerance: f64) -> Option<Circle> {
    let count = points.len();
    if count < 3 {
        return None;
    }
    let middle_index = count / 2;
    if count == 3 {
        let circle = circle_from_three(points[0], points[middle_index], points[count - 1])?;
        return (!circle_over_deviation(circle, points, tolerance)).then_some(circle);
    }
    let middle_point = if count.is_multiple_of(2) {
        Point2f {
            x: (points[middle_index].x + points[middle_index - 1].x) * 0.5,
            y: (points[middle_index].y + points[middle_index - 1].y) * 0.5,
        }
    } else {
        Point2f {
            x: (points[middle_index - 1].x + points[middle_index + 1].x) * 0.5,
            y: (points[middle_index - 1].y + points[middle_index + 1].y) * 0.5,
        }
    };
    if let Some(circle) = circle_from_three(points[0], middle_point, points[count - 1]) {
        if !circle_over_deviation(circle, points, tolerance) {
            return Some(circle);
        }
    }
    let mut best: Option<(f64, Circle)> = None;
    for index in 1..count - 1 {
        if index == middle_index {
            continue;
        }
        let Some(candidate) = circle_from_three(points[0], points[index], points[count - 1]) else {
            continue;
        };
        let Some(deviation) = circle_deviation_sum_squared(candidate, points, tolerance) else {
            continue;
        };
        if best.is_none_or(|(least, _)| deviation < least) {
            best = Some((deviation, candidate));
        }
    }
    best.map(|(_, circle)| circle)
}

/// Canonical `ArcSegment::try_create_arc(circle, start, mid, end, length,
/// path_tolerance_percent)`.
fn arc_from_circle(
    circle: Circle,
    start: Point2f,
    mid: Point2f,
    end: Point2f,
    approximate_length: f64,
) -> Option<ArcSegment> {
    let polar_start = start.polar(circle.center);
    let polar_mid = mid.polar(circle.center);
    let polar_end = end.polar(circle.center);
    let tau = std::f64::consts::TAU;

    let (mut direction, mut angle) = if polar_end > polar_start {
        if polar_start < polar_mid && polar_mid < polar_end {
            (ArcDirection::Ccw, polar_end - polar_start)
        } else if (0.0..polar_start).contains(&polar_mid) || (polar_end..tau).contains(&polar_mid) {
            (ArcDirection::Cw, polar_start + (tau - polar_end))
        } else {
            return None;
        }
    } else if polar_start > polar_end {
        if (polar_start < polar_mid && polar_mid < tau)
            || (0.0 < polar_mid && polar_mid < polar_end)
        {
            (ArcDirection::Ccw, polar_end + (tau - polar_start))
        } else if polar_end < polar_mid && polar_mid < polar_start {
            (ArcDirection::Cw, polar_start - polar_end)
        } else {
            return None;
        }
    } else {
        return None;
    };

    if angle.abs() < EPSILON_MM {
        return None;
    }
    let arc_length = circle.radius * angle;
    let mut difference = (arc_length - approximate_length) / approximate_length;
    if difference.abs() >= ARC_LENGTH_PERCENT_TOLERANCE {
        let test_angle = (angle - tau).abs();
        let test_length = circle.radius * test_angle;
        difference = (test_length - approximate_length) / approximate_length;
        if difference.abs() >= ARC_LENGTH_PERCENT_TOLERANCE {
            return None;
        }
        angle = test_angle;
        direction = match direction {
            ArcDirection::Ccw => ArcDirection::Cw,
            ArcDirection::Cw => ArcDirection::Ccw,
        };
    }
    Some(ArcSegment {
        center: circle.center,
        direction,
        sweep: angle,
    })
}

/// Canonical `ArcSegment::are_points_within_slice`: every vertex must advance
/// monotonically along the arc's direction within the swept angle.
fn points_within_slice(arc: ArcSegment, points: &[Point2f]) -> bool {
    if points.len() < 2 {
        return false;
    }
    let tau = std::f64::consts::TAU;
    let start = points[0];
    let polar_start = start.polar(arc.center);
    let mut previous = 0.0_f64;
    for (index, point) in points.iter().enumerate() {
        let polar = point.polar(arc.center);
        let mut delta = match arc.direction {
            ArcDirection::Ccw => (polar - polar_start).rem_euclid(tau),
            ArcDirection::Cw => (polar_start - polar).rem_euclid(tau),
        };
        // `rem_euclid` maps a tiny negative wrap to ~TAU; normalize a point
        // that sits on the start ray back to 0.
        if delta > tau - 1e-6 {
            delta = 0.0;
        }
        if index == 0 {
            previous = delta;
            continue;
        }
        if delta + 1e-6 < previous {
            return false;
        }
        if delta > arc.sweep + 1e-5 {
            return false;
        }
        previous = delta;
    }
    // The endpoint must sit at the computed sweep.
    (previous - arc.sweep).abs() <= 1e-3
}

/// Canonical `ArcSegment::try_create_arc(points, ...)`: fit a bounded circle
/// then validate the arc sweep and all vertices.
fn try_create_arc(points: &[Point2f], tolerance: f64) -> Option<ArcSegment> {
    let circle = circle_from_points(points, tolerance)?;
    let approximate_length = polyline_length(points);
    if approximate_length <= 0.0 {
        return None;
    }
    let mid_index = ((points.len() - 2) / 2) + 1;
    let arc = arc_from_circle(
        circle,
        points[0],
        points[mid_index],
        points[points.len() - 1],
        approximate_length,
    )?;
    points_within_slice(arc, points).then_some(arc)
}

/// Greedy arc-fit plan over a point run (`ArcFitter::do_arc_fitting` shape),
/// requiring at least [`MIN_ARC_SEGMENTS`] coalesced segments per arc.
fn plan_spans(points: &[Point2f], tolerance: f64) -> Vec<FitSpan> {
    let n = points.len();
    let mut spans = Vec::new();
    if n < 2 {
        return spans;
    }
    let mut front = 0usize;
    while front + 1 < n {
        let mut best: Option<(usize, ArcSegment)> = None;
        if n - 1 - front >= MIN_ARC_SEGMENTS {
            for back in (front + MIN_ARC_SEGMENTS)..n {
                let slice = &points[front..=back];
                match try_create_arc(slice, tolerance) {
                    Some(arc) => best = Some((back, arc)),
                    None => break,
                }
            }
        }
        if let Some((back, arc)) = best {
            spans.push(FitSpan::Arc {
                start: front,
                end: back,
                arc,
            });
            front = back;
            continue;
        }
        if let Some(FitSpan::Linear { end, .. }) = spans.last_mut() {
            *end = front + 1;
        } else {
            spans.push(FitSpan::Linear {
                start: front,
                end: front + 1,
            });
        }
        front += 1;
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    fn circle_points(radius: f64, count: usize) -> Vec<Point2f> {
        (0..=count)
            .map(|index| {
                let angle = std::f64::consts::TAU * (index as f64) / (count as f64);
                Point2f {
                    x: 50.0 + radius * angle.cos(),
                    y: 50.0 + radius * angle.sin(),
                }
            })
            .collect()
    }

    #[test]
    fn regular_circle_coalesces_into_at_least_one_arc() {
        let points = circle_points(5.0, 64);
        let spans = plan_spans(&points, 0.01);
        assert!(
            spans.iter().any(|span| matches!(span, FitSpan::Arc { .. })),
            "64-gon must yield an arc, got {spans:?}"
        );
        for span in &spans {
            if let FitSpan::Arc { start, end, .. } = span {
                assert!(
                    end - start >= MIN_ARC_SEGMENTS,
                    "arc must coalesce >= 3 segments, got {}",
                    end - start
                );
            }
        }
    }

    #[test]
    fn straight_polyline_never_emits_arcs() {
        let points: Vec<Point2f> = (0..=10)
            .map(|index| Point2f {
                x: index as f64,
                y: 0.0,
            })
            .collect();
        let spans = plan_spans(&points, 0.01);
        assert!(
            spans
                .iter()
                .all(|span| matches!(span, FitSpan::Linear { .. })),
            "collinear points must stay linear, got {spans:?}"
        );
    }

    #[test]
    fn square_corners_stay_linear_at_tight_tolerance() {
        let mut points = Vec::new();
        for corner in [
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 10.0),
            (0.0, 10.0),
            (0.0, 0.0),
        ] {
            points.push(Point2f {
                x: corner.0,
                y: corner.1,
            });
        }
        let spans = plan_spans(&points, 0.01);
        assert!(
            spans.is_empty()
                || spans
                    .iter()
                    .all(|span| matches!(span, FitSpan::Linear { .. })),
            "square corners must not become arcs, got {spans:?}"
        );
    }
}
