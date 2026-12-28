// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/ElephantFootCompensation.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Elephant-foot compensation kernel (`elephant_foot_compensation`).
//!
//! Pure, ungated port of canonical `elephant_foot_compensation`
//! (`ElephantFootCompensation.cpp`) plus the `variable_offset_inner_ex`
//! helper it consumes (`ClipperUtils.cpp`). Shared by the
//! `com.core.slice-compensation` core WASM module and native transports; it
//! compiles for `wasm32-unknown-unknown` without the `host-algos` feature.
//!
//! Coordinates are the workspace integer grid (`1 unit = 100 nm`,
//! `slicer_ir::UNITS_PER_MM`). Canonical `SCALED_EPSILON` (1e-4 mm) is exactly
//! one workspace unit.

use clipper2_rust::{ClipType, Clipper64, FillRule, Point64};
use slicer_ir::{ExPolygon, Point2, Polygon, UNITS_PER_MM};

use crate::polygon_ops::{
    difference_ex, expolygons_simplify, union_ex, validate_polygon_simplicity,
};

/// Canonical `SCALED_EPSILON` (1e-4 mm) in workspace units.
const SCALED_EPSILON: f64 = 1.0;

fn to_f64_pair(p: Point2) -> (f64, f64) {
    (p.x as f64, p.y as f64)
}

fn point_from_f64(x: f64, y: f64) -> Point2 {
    Point2 {
        x: x as i64,
        y: y as i64,
    }
}

fn signed_area2(points: &[Point2]) -> i128 {
    if points.len() < 3 {
        return 0;
    }
    let mut acc: i128 = 0;
    for (a, b) in points.iter().zip(points.iter().cycle().skip(1)) {
        acc += i128::from(a.x) * i128::from(b.y) - i128::from(b.x) * i128::from(a.y);
    }
    acc
}

fn ring_bbox(points: &[Point2]) -> Option<(i64, i64, i64, i64)> {
    let mut it = points.iter();
    let first = it.next()?;
    let mut min_x = first.x;
    let mut max_x = first.x;
    let mut min_y = first.y;
    let mut max_y = first.y;
    for p in it {
        min_x = min_x.min(p.x);
        max_x = max_x.max(p.x);
        min_y = min_y.min(p.y);
        max_y = max_y.max(p.y);
    }
    Some((min_x, max_x, min_y, max_y))
}

#[derive(Debug, Clone, Copy)]
struct ResampledPoint {
    idx_src: usize,
    interpolated: bool,
    curve_parameter: f64,
}

fn resample_polygon(contour: &[Point2], dist: f64) -> (Vec<Point2>, Vec<ResampledPoint>) {
    let mut out = Vec::new();
    let mut parameters = Vec::new();
    if contour.len() > 2 {
        let mut pt_prev = to_f64_pair(*contour.last().expect("non-empty contour"));
        for (idx_this, pt) in contour.iter().enumerate() {
            let pt_this = to_f64_pair(*pt);
            let vx = pt_this.0 - pt_prev.0;
            let vy = pt_this.1 - pt_prev.1;
            let length = (vx * vx + vy * vy).sqrt();
            let n = (length / dist).ceil() as usize;
            let l_step = if n == 0 { 0.0 } else { length / n as f64 };
            for i in 1..n {
                let t = i as f64 / n as f64;
                let new_x = pt_prev.0 + vx * t;
                let new_y = pt_prev.1 + vy * t;
                out.push(point_from_f64(new_x, new_y));
                parameters.push(ResampledPoint {
                    idx_src: idx_this,
                    interpolated: true,
                    curve_parameter: l_step,
                });
            }
            out.push(*pt);
            parameters.push(ResampledPoint {
                idx_src: idx_this,
                interpolated: false,
                curve_parameter: l_step,
            });
            pt_prev = pt_this;
        }
        for i in 1..parameters.len() {
            parameters[i].curve_parameter += parameters[i - 1].curve_parameter;
        }
    }
    (out, parameters)
}

fn find_resampled_point(parameters: &[ResampledPoint], idx_src: usize) -> Option<usize> {
    parameters
        .iter()
        .position(|p| p.idx_src == idx_src && !p.interpolated)
}

/// Edge-grid-free equivalent of canonical `contour_distance2`: the grid is
/// built from the simplified contours (typically a handful of segments), so
/// scanning every simplified segment produces the same nearest-point answer.
struct SimplifiedSegment {
    contour_idx: usize,
    seg_idx: usize,
    start: Point2,
    end: Point2,
}

fn build_segments(contours: &[Vec<Point2>]) -> Vec<SimplifiedSegment> {
    let mut segments = Vec::new();
    for (contour_idx, points) in contours.iter().enumerate() {
        let n = points.len();
        if n < 2 {
            continue;
        }
        for seg_idx in 0..n {
            segments.push(SimplifiedSegment {
                contour_idx,
                seg_idx,
                start: points[seg_idx],
                end: points[(seg_idx + 1) % n],
            });
        }
    }
    segments
}

#[allow(clippy::too_many_arguments)]
fn contour_distance2(
    contours: &[Vec<Point2>],
    segments: &[SimplifiedSegment],
    idx_contour: usize,
    resampled_points: &[Point2],
    resampled_parameters: &[ResampledPoint],
    compensation: f64,
    search_radius: f64,
) -> Vec<f64> {
    let n = resampled_points.len();
    if n <= 2 {
        return Vec::new();
    }
    let dist_same_contour_accept = 0.5 * compensation * std::f64::consts::PI;
    let dist_same_contour_reject = search_radius;
    let param_end = resampled_parameters
        .last()
        .map_or(0.0, |p| p.curve_parameter);
    let mut out = Vec::with_capacity(n);

    for idx_point in 0..n {
        let pt = to_f64_pair(resampled_points[idx_point]);
        let iprev = (idx_point + n - 1) % n;
        let inext = (idx_point + 1) % n;
        let dprev = to_f64_pair(resampled_points[iprev]);
        let dnext = to_f64_pair(resampled_points[inext]);
        let v1 = (pt.0 - dprev.0, pt.1 - dprev.1);
        let v2 = (dnext.0 - pt.0, dnext.1 - pt.1);
        let dir_inside = (-v1.1 - v2.1, v1.0 + v2.0);

        let mut found = false;
        let mut distance = f64::MAX;

        for segment in segments {
            let p0 = to_f64_pair(segment.start);
            let p1 = to_f64_pair(segment.end);
            let v = (p1.0 - p0.0, p1.1 - p0.1);
            let va = (pt.0 - p0.0, pt.1 - p0.1);
            let l2 = v.0 * v.0 + v.1 * v.1;
            let t = if l2 == 0.0 {
                0.0
            } else {
                ((va.0 * v.0 + va.1 * v.1) / l2).clamp(0.0, 1.0)
            };
            let foot = (p0.0 + t * v.0, p0.1 + t * v.1);
            let bisector = (foot.0 - pt.0, foot.1 - pt.1);
            let dist = (bisector.0 * bisector.0 + bisector.1 * bisector.1).sqrt();
            if (!found || dist < distance)
                && (dir_inside.0 * bisector.0 + dir_inside.1 * bisector.1) > 0.0
            {
                let mut accept = true;
                if segment.contour_idx == idx_contour {
                    let param_lo = resampled_parameters[idx_point].curve_parameter;
                    let mut param_hi = t * l2.sqrt();
                    if segment.seg_idx + 1 < contours[segment.contour_idx].len() {
                        let it = find_resampled_point(resampled_parameters, segment.seg_idx)
                            .expect("resampled parameter for source vertex");
                        param_hi += resampled_parameters[it].curve_parameter;
                    }
                    let (param_lo, param_hi) = if param_lo > param_hi {
                        (param_hi, param_lo)
                    } else {
                        (param_lo, param_hi)
                    };
                    let dist_along_contour =
                        (param_hi - param_lo).min(param_lo + param_end - param_hi);
                    if dist_along_contour < dist_same_contour_accept {
                        accept = false;
                    } else if dist < dist_same_contour_reject + SCALED_EPSILON {
                        let inside = if t == 0.0 {
                            inside_corner(&contours[segment.contour_idx], segment.seg_idx, pt)
                        } else if t == 1.0 {
                            let next_seg =
                                (segment.seg_idx + 1) % contours[segment.contour_idx].len();
                            inside_corner(&contours[segment.contour_idx], next_seg, pt)
                        } else {
                            left_of_segment(&contours[segment.contour_idx], segment.seg_idx, pt)
                        };
                        accept = inside && dist_along_contour > 0.6 * std::f64::consts::PI * dist;
                    }
                }
                if accept && (!found || dist < distance) {
                    distance = dist;
                    found = true;
                }
            }
        }
        out.push(if found {
            distance.min(search_radius)
        } else {
            search_radius
        });
    }
    out
}

fn inside_corner(contour: &[Point2], seg_idx: usize, pt: (f64, f64)) -> bool {
    let n = contour.len();
    let pt_prev = to_f64_pair(contour[(seg_idx + n - 1) % n]);
    let pt_this = to_f64_pair(contour[seg_idx]);
    let pt_next = to_f64_pair(contour[(seg_idx + 1) % n]);
    let v1 = (pt_this.0 - pt_prev.0, pt_this.1 - pt_prev.1);
    let v2 = (pt_next.0 - pt_this.0, pt_next.1 - pt_this.1);
    let cross = |a: (f64, f64), b: (f64, f64)| a.0 * b.1 - a.1 * b.0;
    let left1 = cross(v1, (pt.0 - pt_prev.0, pt.1 - pt_prev.1)) > 0.0;
    let left2 = cross(v2, (pt.0 - pt_this.0, pt.1 - pt_this.1)) > 0.0;
    if cross(v1, v2) > 0.0 {
        left1 && left2
    } else {
        left1 || left2
    }
}

fn left_of_segment(contour: &[Point2], seg_idx: usize, pt: (f64, f64)) -> bool {
    let n = contour.len();
    let pt_this = to_f64_pair(contour[seg_idx]);
    let pt_next = to_f64_pair(contour[(seg_idx + 1) % n]);
    let v = (pt_next.0 - pt_this.0, pt_next.1 - pt_this.1);
    let w = (pt.0 - pt_this.0, pt.1 - pt_this.1);
    v.0 * w.1 - v.1 * w.0 > 0.0
}

fn smooth_compensation_banded(
    contour: &[Point2],
    band: f64,
    compensation: &mut [f64],
    strength: f64,
    num_iterations: usize,
) {
    let n = contour.len();
    if n <= 2 {
        return;
    }
    let dist_min2 = band * band;
    let mut out = compensation.to_vec();
    let dist2 = |a: (f64, f64), b: (f64, f64)| -> f64 {
        let dx = a.0 - b.0;
        let dy = a.1 - b.1;
        dx * dx + dy * dy
    };
    let norm = |dx: f64, dy: f64| (dx * dx + dy * dy).sqrt();
    for _ in 0..num_iterations {
        for i in 0..n {
            let pthis = to_f64_pair(contour[i]);
            let mut j = (i + n - 1) % n;
            let mut pprev = to_f64_pair(contour[j]);
            let mut prev = compensation[j];
            let l2 = dist2(pthis, pprev);
            if l2 < dist_min2 {
                let mut l = l2.sqrt();
                let mut jprev = j;
                j = (j + n - 1) % n;
                while j != i {
                    let pp = to_f64_pair(contour[j]);
                    let lthis = norm(pp.0 - pprev.0, pp.1 - pprev.1);
                    let lnext = l + lthis;
                    if lnext > band {
                        let t = (band - l) / lthis;
                        prev = compensation[jprev] + (compensation[j] - compensation[jprev]) * t;
                        break;
                    }
                    prev = compensation[j];
                    pprev = pp;
                    l = lnext;
                    jprev = j;
                    j = (j + n - 1) % n;
                }
            }

            j = (i + 1) % n;
            pprev = to_f64_pair(contour[j]);
            let mut next = compensation[j];
            let l2 = dist2(pprev, pthis);
            if l2 < dist_min2 {
                let mut l = l2.sqrt();
                let mut jprev = j;
                j = (j + 1) % n;
                while j != i {
                    let pp = to_f64_pair(contour[j]);
                    let lthis = norm(pp.0 - pprev.0, pp.1 - pprev.1);
                    let lnext = l + lthis;
                    if lnext > band {
                        let t = (band - l) / lthis;
                        next = compensation[jprev] + (compensation[j] - compensation[jprev]) * t;
                        break;
                    }
                    next = compensation[j];
                    pprev = pp;
                    l = lnext;
                    jprev = j;
                    j = (j + 1) % n;
                }
            }

            let laplacian = compensation[i] * (1.0 - strength) + 0.5 * strength * (prev + next);
            out[i] = laplacian.max(compensation[i]);
        }
        compensation.copy_from_slice(&out);
    }
}

fn add_offset_point(out: &mut Vec<Point2>, pt: (f64, f64)) {
    let x = pt.0 + 0.5 - if pt.0 < 0.0 { 1.0 } else { 0.0 };
    let y = pt.1 + 0.5 - if pt.1 < 0.0 { 1.0 } else { 0.0 };
    out.push(Point2 {
        x: x as i64,
        y: y as i64,
    });
}

/// Port of canonical `mittered_offset_path_scaled` (`ClipperUtils.cpp`).
fn mittered_offset_path_scaled(
    contour: &[Point2],
    deltas: &[f64],
    miter_limit: f64,
) -> Vec<Point2> {
    let mut out = Vec::new();
    if contour.len() != deltas.len() {
        return out;
    }
    if deltas.len() <= 2 {
        return out;
    }
    let factor = if miter_limit > 2.0 {
        2.0 / (miter_limit * miter_limit)
    } else {
        0.5
    };
    let perp = |v: (f64, f64)| (v.1, -v.0);
    let cross = |a: (f64, f64), b: (f64, f64)| a.0 * b.1 - a.1 * b.0;
    let dot = |a: (f64, f64), b: (f64, f64)| a.0 * b.0 + a.1 * b.1;
    let normalized = |v: (f64, f64)| {
        let l = (v.0 * v.0 + v.1 * v.1).sqrt();
        if l == 0.0 {
            (0.0, 0.0)
        } else {
            (v.0 / l, v.1 / l)
        }
    };

    let lmin = deltas.iter().copied().fold(f64::NEG_INFINITY, f64::max) * 0.005;
    let l2min = lmin * lmin;
    let sin_min_parallel = 1.0;

    let mut pt = to_f64_pair(contour[0]);
    let mut iprev = contour.len() - 1;
    let mut ptprev = to_f64_pair(contour[iprev]);
    while iprev > 0 {
        ptprev = to_f64_pair(contour[iprev]);
        let dx = ptprev.0 - pt.0;
        let dy = ptprev.1 - pt.1;
        if dx * dx + dy * dy > l2min {
            break;
        }
        iprev -= 1;
    }

    if iprev == 0 {
        return out;
    }
    let ilast = iprev;
    let mut nprev = normalized(perp((pt.0 - ptprev.0, pt.1 - ptprev.1)));
    let mut i = 0usize;
    loop {
        let mut j = i + 1;
        let mut ptnext = to_f64_pair(contour[0]);
        let mut found = false;
        while j <= ilast {
            ptnext = to_f64_pair(contour[j]);
            let dx = ptnext.0 - pt.0;
            let dy = ptnext.1 - pt.1;
            if dx * dx + dy * dy > l2min {
                found = true;
                break;
            }
            j += 1;
        }
        if !found {
            i = ilast;
            ptnext = to_f64_pair(contour[0]);
        }
        let nnext = normalized(perp((ptnext.0 - pt.0, ptnext.1 - pt.1)));
        let delta = deltas[i];
        let sin_a = cross(nprev, nnext).clamp(-1.0, 1.0);
        let convex = sin_a * delta;
        if convex <= -sin_min_parallel {
            add_offset_point(&mut out, (pt.0 + nprev.0 * delta, pt.1 + nprev.1 * delta));
            add_offset_point(&mut out, pt);
            add_offset_point(&mut out, (pt.0 + nnext.0 * delta, pt.1 + nnext.1 * delta));
        } else {
            let d = dot(nprev, nnext);
            if convex < sin_min_parallel && d > 0.0 {
                add_offset_point(&mut out, (pt.0 + nprev.0 * delta, pt.1 + nprev.1 * delta));
            } else {
                let r = 1.0 + d;
                if r >= factor {
                    add_offset_point(
                        &mut out,
                        (
                            pt.0 + (nprev.0 + nnext.0) * (delta / r),
                            pt.1 + (nprev.1 + nnext.1) * (delta / r),
                        ),
                    );
                } else {
                    let dx = (sin_a.atan2(d) / 4.0).tan();
                    let pn_prev = perp(nprev);
                    let pn_next = perp(nnext);
                    let newpt1 = (
                        pt.0 + (nprev.0 - pn_prev.0 * dx) * delta,
                        pt.1 + (nprev.1 - pn_prev.1 * dx) * delta,
                    );
                    let newpt2 = (
                        pt.0 + (nnext.0 + pn_next.0 * dx) * delta,
                        pt.1 + (nnext.1 + pn_next.1 * dx) * delta,
                    );
                    add_offset_point(&mut out, newpt1);
                    add_offset_point(&mut out, newpt2);
                }
            }
        }
        if i == ilast {
            break;
        }
        nprev = nnext;
        pt = ptnext;
        i = j;
    }
    out
}

/// Run a Clipper2 union of `input` with a bounding rectangle (or alone) under
/// `FillRule::Negative`, matching Clipper1 `fix_after_inner_offset` /
/// `fix_after_outer_offset` (`ClipperUtils.cpp`). For inner offsets the
/// bounding rectangle is removed from the result.
fn fix_offset(
    input: &[Point2],
    with_bounding_rect: bool,
    reverse_result: bool,
) -> Vec<Vec<Point2>> {
    if input.is_empty() {
        return Vec::new();
    }
    let mut subjects: Vec<Vec<Point64>> = Vec::with_capacity(2);
    subjects.push(input.iter().map(|p| Point64 { x: p.x, y: p.y }).collect());
    let mut rect_points: Option<Vec<Point2>> = None;
    if with_bounding_rect {
        let Some((min_x, max_x, min_y, max_y)) = ring_bbox(input) else {
            return Vec::new();
        };
        // Clipper's `IntRect.top` is min_y and `.bottom` is max_y. Canonical
        // `fix_after_inner_offset`'s pftNegative branch emits
        // (left,bottom)->(right,bottom)->(right,top)->(left,top), which is
        // clockwise in y-up workspace coordinates.
        let (l, r, top, bottom) = (min_x - 10, max_x + 10, min_y - 10, max_y + 10);
        let rect = vec![
            Point2 { x: l, y: bottom },
            Point2 { x: r, y: bottom },
            Point2 { x: r, y: top },
            Point2 { x: l, y: top },
        ];
        subjects.push(rect.iter().map(|p| Point64 { x: p.x, y: p.y }).collect());
        rect_points = Some(rect);
    }

    let mut clipper = Clipper64::new();
    let subjects64 = subjects;
    clipper.add_subject(&subjects64);
    clipper.set_reverse_solution(reverse_result);
    let mut solution: Vec<Vec<Point64>> = Vec::new();
    let _: bool = clipper.execute(ClipType::Union, FillRule::Negative, &mut solution, None);

    let mut out: Vec<Vec<Point2>> = Vec::new();
    for path in solution {
        let points: Vec<Point2> = path
            .into_iter()
            .map(|p| Point2 { x: p.x, y: p.y })
            .collect();
        if let Some(rect) = &rect_points {
            if is_same_rect(&points, rect) {
                continue;
            }
        }
        if points.len() >= 3 {
            out.push(points);
        }
    }
    out
}

fn is_same_rect(points: &[Point2], rect: &[Point2]) -> bool {
    if points.len() != 4 || rect.len() != 4 {
        return false;
    }
    let (Some((pmin_x, pmax_x, pmin_y, pmax_y)), Some((rmin_x, rmax_x, rmin_y, rmax_y))) =
        (ring_bbox(points), ring_bbox(rect))
    else {
        return false;
    };
    pmin_x == rmin_x && pmax_x == rmax_x && pmin_y == rmin_y && pmax_y == rmax_y
}

fn fix_after_inner_offset(input: &[Point2]) -> Vec<Vec<Point2>> {
    fix_offset(input, true, true)
}

fn fix_after_outer_offset(input: &[Point2]) -> Vec<Vec<Point2>> {
    fix_offset(input, false, false)
}

fn filled_ring(points: &[Point2]) -> ExPolygon {
    let mut points = points.to_vec();
    if signed_area2(&points) < 0 {
        points.reverse();
    }
    ExPolygon {
        contour: Polygon { points },
        holes: Vec::new(),
    }
}

fn variable_offset_inner_ex(
    expoly: &ExPolygon,
    deltas: &[Vec<f64>],
    miter_limit: f64,
) -> Vec<ExPolygon> {
    if expoly.holes.len() + 1 != deltas.len() {
        return Vec::new();
    }
    let outer_path = mittered_offset_path_scaled(&expoly.contour.points, &deltas[0], miter_limit);
    let contour_paths = fix_after_inner_offset(&outer_path);

    let mut hole_paths: Vec<Vec<Point2>> = Vec::new();
    for (hole_idx, hole) in expoly.holes.iter().enumerate() {
        let hole_path =
            mittered_offset_path_scaled(&hole.points, &deltas[1 + hole_idx], miter_limit);
        hole_paths.extend(fix_after_outer_offset(&hole_path));
    }

    let contour_expolys: Vec<ExPolygon> = contour_paths.iter().map(|p| filled_ring(p)).collect();
    let contours_union = union_ex(&contour_expolys);
    if hole_paths.is_empty() {
        if contour_paths.is_empty() {
            return Vec::new();
        }
        return contour_paths.iter().map(|p| filled_ring(p)).collect();
    }
    let hole_expolys: Vec<ExPolygon> = hole_paths.iter().map(|p| filled_ring(p)).collect();
    let holes_union = union_ex(&hole_expolys);
    if contours_union.is_empty() {
        return Vec::new();
    }
    difference_ex(&contours_union, &holes_union)
}

/// Apply canonical `elephant_foot_compensation` to one region's polygons.
///
/// `min_contour_width_mm` is `outer_wall_width + outer_wall_spacing` (mm) and
/// `compensation_mm` is the effective per-layer elephant-foot compensation
/// (mm). Zero or negative compensation is the identity.
#[must_use]
pub fn elephant_foot_compensation(
    input: &ExPolygon,
    min_contour_width_mm: f64,
    compensation_mm: f64,
) -> ExPolygon {
    if !(compensation_mm > 0.0) {
        return input.clone();
    }
    let scaled_compensation = compensation_mm * UNITS_PER_MM;
    let min_contour_width = min_contour_width_mm * UNITS_PER_MM;
    let min_contour_width_compensated = min_contour_width + 2.0 * scaled_compensation;
    let search_radius = min_contour_width_compensated + min_contour_width * 0.5;

    let Some((min_x, max_x, min_y, max_y)) = ring_bbox(&input.contour.points) else {
        return input.clone();
    };
    let bbox_w = (max_x - min_x) as f64;
    let bbox_h = (max_y - min_y) as f64;
    let area = signed_area2(&input.contour.points).abs() as f64 * 0.5;
    let area_without_holes = area
        - input
            .holes
            .iter()
            .map(|h| signed_area2(&h.points).abs() as f64 * 0.5)
            .sum::<f64>();

    if bbox_w < min_contour_width_compensated + SCALED_EPSILON
        || bbox_h < min_contour_width_compensated + SCALED_EPSILON
        || area_without_holes < min_contour_width_compensated * min_contour_width_compensated * 5.0
    {
        return input.clone();
    }

    let simplified_vec = expolygons_simplify(std::slice::from_ref(input), SCALED_EPSILON);
    let Some(simplified) = simplified_vec.into_iter().next() else {
        return input.clone();
    };
    if validate_polygon_simplicity(&simplified).is_err() {
        return input.clone();
    }

    // Collect simplified contours: outer contour then each hole.
    let mut simplified_contours: Vec<Vec<Point2>> = Vec::with_capacity(1 + simplified.holes.len());
    simplified_contours.push(simplified.contour.points.clone());
    for hole in &simplified.holes {
        simplified_contours.push(hole.points.clone());
    }
    let segments = build_segments(&simplified_contours);

    let resample_interval = 0.5 * UNITS_PER_MM;
    let mut resampled = simplified.clone();
    let mut deltas: Vec<Vec<f64>> = Vec::with_capacity(1 + simplified.holes.len());

    for idx_contour in 0..=simplified.holes.len() {
        let source_points: &[Point2] = if idx_contour == 0 {
            &simplified.contour.points
        } else {
            &simplified.holes[idx_contour - 1].points
        };
        let (points, parameters) = resample_polygon(source_points, resample_interval);
        let mut dists = contour_distance2(
            &simplified_contours,
            &segments,
            idx_contour,
            &points,
            &parameters,
            scaled_compensation,
            search_radius,
        );
        for d in &mut dists {
            if *d < min_contour_width {
                *d = 0.0;
            } else if *d > min_contour_width_compensated {
                *d = -scaled_compensation;
            } else {
                *d = -(*d - min_contour_width) / 2.0;
            }
        }
        smooth_compensation_banded(&points, 0.8 * resample_interval, &mut dists, 0.3, 3);
        if idx_contour == 0 {
            resampled.contour.points = points;
        } else {
            resampled.holes[idx_contour - 1].points = points;
        }
        deltas.push(dists);
    }

    let out = variable_offset_inner_ex(&resampled, &deltas, 2.0);
    if out.len() == 1 {
        out.into_iter().next().expect("single output")
    } else {
        input.clone()
    }
}

/// Apply [`elephant_foot_compensation`] to every island of a region.
#[must_use]
pub fn elephant_foot_compensation_all(
    input: &[ExPolygon],
    min_contour_width_mm: f64,
    compensation_mm: f64,
) -> Vec<ExPolygon> {
    input
        .iter()
        .map(|expoly| elephant_foot_compensation(expoly, min_contour_width_mm, compensation_mm))
        .collect()
}
