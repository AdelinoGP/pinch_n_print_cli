// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/VariableWidth.cpp,
// src/libslic3r/Polyline.cpp, src/libslic3r/Arachne/utils/ExtrusionLine.hpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Per-point-width variable-width path primitives.
//!
//! Ungated so guests compile them without `host-algos`. Points, widths and the
//! `clip_end` `distance_mm` argument are all millimetres, matching
//! [`slicer_ir::ThickPolyline`].

use crate::flow::flow_to_width;
use slicer_ir::{ExtrusionLine, Point2WithWidth, ThickPolyline};

/// Canonical `SCALED_EPSILON` (1e-4 mm) in millimetres.
const SCALED_EPSILON_MM: f64 = 1e-4;

/// Port of canonical `Polyline::clip_end` (`Polyline.cpp`) on a per-point-width
/// [`ThickPolyline`].
///
/// `distance_mm` is millimetres (canonical's `loop_clipping = scale_(seam_gap)`
/// is passed here as the resolved `seam_gap` in mm). A value `<= 0` clips
/// nothing; clipping past the first point leaves an empty polyline. The
/// interpolated terminal point carries the width of the retained point it was
/// clipped toward, matching canonical leaving `width` untouched at that end.
pub fn clip_end(thick: &mut ThickPolyline, distance_mm: f64) {
    if !(distance_mm > 0.0) {
        return;
    }
    let mut distance = distance_mm;
    while distance > 0.0 {
        let Some(last) = thick.points.last().copied() else {
            return;
        };
        thick.points.pop();
        let Some(retained) = thick.points.last().copied() else {
            return;
        };
        let vx = retained.x as f64 - last.x as f64;
        let vy = retained.y as f64 - last.y as f64;
        let lsqr = vx * vx + vy * vy;
        if lsqr > distance * distance {
            let len = lsqr.sqrt();
            let x = last.x as f64 + vx * (distance / len);
            let y = last.y as f64 + vy * (distance / len);
            thick.points.push(Point2WithWidth {
                x: x as f32,
                y: y as f32,
                width: retained.width,
            });
            return;
        }
        distance -= lsqr.sqrt();
    }
}

/// Port of canonical `Arachne::to_thick_polyline` (`ExtrusionLine.hpp`): one
/// output point per junction, carrying that junction's width.
#[must_use]
pub fn to_thick_polyline(line: &ExtrusionLine) -> ThickPolyline {
    ThickPolyline {
        points: line
            .junctions
            .iter()
            .map(|junction| Point2WithWidth {
                x: junction.p.x,
                y: junction.p.y,
                width: junction.p.width,
            })
            .collect(),
    }
}

#[derive(Debug, Clone, Copy)]
struct ThickLine {
    a: Point2WithWidth,
    b: Point2WithWidth,
    a_width: f64,
    b_width: f64,
}

impl ThickLine {
    fn length(&self) -> f64 {
        let dx = self.b.x as f64 - self.a.x as f64;
        let dy = self.b.y as f64 - self.a.y as f64;
        (dx * dx + dy * dy).sqrt()
    }
}

fn thick_lines(thick: &ThickPolyline) -> Vec<ThickLine> {
    let points = &thick.points;
    let mut lines = Vec::with_capacity(points.len().saturating_sub(1));
    for pair in points.windows(2) {
        lines.push(ThickLine {
            a: pair[0],
            b: pair[1],
            a_width: pair[0].width as f64,
            b_width: pair[1].width as f64,
        });
    }
    lines
}

fn push_group(
    paths: &mut Vec<Vec<Point2WithWidth>>,
    points: &[Point2WithWidth],
    mean_width_mm: f64,
    layer_height_mm: f32,
) {
    let width = flow_to_width(mean_width_mm as f32, layer_height_mm);
    paths.push(
        points
            .iter()
            .map(|point| Point2WithWidth {
                x: point.x,
                y: point.y,
                width,
            })
            .collect(),
    );
}

/// Port of canonical `thick_polyline_to_extrusion_paths_2` (`VariableWidth.cpp`).
///
/// Splits the per-point-width polyline into constant-width groups whenever the
/// width drifts beyond `tolerance_mm`, subdividing a single segment whose two
/// end widths differ by more than the tolerance. Each returned group carries
/// the constant extrusion width `w̄ + layer_height·(1 − π/4)` (canonical
/// `flow.with_width(w̄ + height·(1 − 0.25·π))`), applied once here.
#[must_use]
pub fn thick_polyline_to_extrusion_paths_2(
    thick: &ThickPolyline,
    tolerance_mm: f64,
    layer_height_mm: f32,
) -> Vec<Vec<Point2WithWidth>> {
    let tolerance = tolerance_mm.max(0.0);
    let mut lines = thick_lines(thick);
    let mut paths: Vec<Vec<Point2WithWidth>> = Vec::new();

    let mut start_index = 0usize;
    let mut max_width = 0.0_f64;
    let mut min_width = 0.0_f64;

    let mut i = 0usize;
    while i < lines.len() {
        let line = lines[i];
        if i == 0 {
            max_width = line.a_width;
            min_width = line.a_width;
        }
        let line_len = line.length();
        if line_len < SCALED_EPSILON_MM {
            i += 1;
            continue;
        }
        let mut thickness_delta = (max_width - line.b_width)
            .abs()
            .max((min_width - line.b_width).abs());
        if thickness_delta > tolerance {
            if start_index != i {
                let mut length = lines[start_index].length();
                let mut sum = lines[start_index].length()
                    * 0.5
                    * (lines[start_index].a_width + lines[start_index].b_width);
                let mut points = vec![lines[start_index].a];
                for idx in (start_index + 1)..i {
                    length += lines[idx].length();
                    sum += lines[idx].length() * 0.5 * (lines[idx].a_width + lines[idx].b_width);
                    points.push(lines[idx].a);
                }
                points.push(lines[i].a);
                if length > SCALED_EPSILON_MM {
                    push_group(&mut paths, &points, sum / length, layer_height_mm);
                }
            }
            start_index = i;
            max_width = line.a_width;
            min_width = line.a_width;

            thickness_delta = (line.a_width - line.b_width).abs();
            if thickness_delta > tolerance {
                let segments = ((thickness_delta / tolerance).ceil() as usize).max(1);
                let seg_len = line_len / segments as f64;
                let dx = line.b.x as f64 - line.a.x as f64;
                let dy = line.b.y as f64 - line.a.y as f64;
                let unit = (dx / line_len, dy / line_len);
                let mut pp: Vec<Point2WithWidth> = Vec::with_capacity(segments + 1);
                let mut widths: Vec<f64> = Vec::with_capacity(segments + 1);
                pp.push(line.a);
                widths.push(line.a_width);
                for j in 1..segments {
                    let dist = j as f64 * seg_len;
                    let w = line.a_width + dist * (line.b_width - line.a_width) / line_len;
                    pp.push(Point2WithWidth {
                        x: (line.a.x as f64 + unit.0 * dist) as f32,
                        y: (line.a.y as f64 + unit.1 * dist) as f32,
                        width: w as f32,
                    });
                    widths.push(w);
                }
                pp.push(line.b);
                widths.push(line.b_width);

                let new_lines: Vec<ThickLine> = (0..segments)
                    .map(|j| ThickLine {
                        a: pp[j],
                        b: pp[j + 1],
                        a_width: widths[j],
                        b_width: widths[j + 1],
                    })
                    .collect();
                lines.splice(i..i + 1, new_lines);
                // Canonical decrements i then the for-loop increments it, so
                // the first replacement line is processed at the same index.
                continue;
            }
        } else {
            max_width = max_width.max(line.a_width.max(line.b_width));
            min_width = min_width.min(line.a_width.min(line.b_width));
        }
        i += 1;
    }

    let final_size = lines.len();
    if start_index < final_size {
        let mut length = lines[start_index].length();
        let mut sum = lines[start_index].length() * lines[start_index].a_width;
        let mut points = vec![lines[start_index].a];
        for idx in (start_index + 1)..final_size {
            length += lines[idx].length();
            sum += lines[idx].length() * lines[idx].a_width;
            points.push(lines[idx].a);
        }
        points.push(lines[final_size - 1].b);
        if length > SCALED_EPSILON_MM {
            push_group(&mut paths, &points, sum / length, layer_height_mm);
        }
    }

    paths
}

#[cfg(test)]
mod tests {
    use super::*;
    use slicer_ir::{ExtrusionJunction, ExtrusionLine, Point3WithWidth};

    fn thick(points: &[(f32, f32, f32)]) -> ThickPolyline {
        ThickPolyline {
            points: points
                .iter()
                .map(|&(x, y, width)| Point2WithWidth { x, y, width })
                .collect(),
        }
    }

    #[test]
    fn clip_end_trims_half_of_last_segment_with_retained_width() {
        let mut polyline = thick(&[(0.0, 0.0, 0.4), (2.0, 0.0, 0.42), (2.0, 2.0, 0.44)]);
        clip_end(&mut polyline, 1.0);
        assert_eq!(polyline.points.len(), 3);
        let last = polyline.points.last().unwrap();
        assert!((last.x - 2.0).abs() < 1e-4);
        assert!((last.y - 1.0).abs() < 1e-4);
        assert_eq!(
            last.width, 0.42,
            "terminal point takes retained point's width"
        );
    }

    #[test]
    fn clip_end_past_first_point_leaves_fewer_than_two_points_and_zero_is_noop() {
        let mut original = thick(&[(0.0, 0.0, 0.4), (1.0, 0.0, 0.4)]);
        let mut clipped = original.clone();
        clip_end(&mut clipped, 5.0);
        assert!(clipped.points.len() < 2);
        clip_end(&mut original, 0.0);
        assert_eq!(original.points.len(), 2);
    }

    #[test]
    fn to_thick_polyline_maps_each_junction_with_its_width() {
        let junction = |x: f32, y: f32, width: f32| ExtrusionJunction {
            p: Point3WithWidth {
                x,
                y,
                width,
                ..Point3WithWidth::default()
            },
            perimeter_index: 0,
        };
        let line = ExtrusionLine {
            junctions: vec![
                junction(0.0, 0.0, 0.4),
                junction(1.0, 0.0, 0.5),
                junction(2.0, 1.0, 0.6),
            ],
            inset_idx: 0,
            is_odd: false,
            is_closed: false,
        };
        let out = to_thick_polyline(&line);
        assert_eq!(out.points.len(), 3);
        for (got, expected) in
            out.points
                .iter()
                .zip([(0.0, 0.0, 0.4), (1.0, 0.0, 0.5), (2.0, 1.0, 0.6)])
        {
            assert_eq!((got.x, got.y, got.width), expected);
        }
    }

    #[test]
    fn thick_polyline_constant_width_converts_once() {
        let polyline = thick(&[(0.0, 0.0, 0.4), (5.0, 0.0, 0.4), (10.0, 0.0, 0.4)]);
        let paths = thick_polyline_to_extrusion_paths_2(&polyline, 0.05, 0.2);
        assert_eq!(paths.len(), 1);
        let expected = 0.4_f32 + 0.2_f32 * (1.0 - std::f32::consts::FRAC_PI_4);
        for point in &paths[0] {
            assert!((point.width - expected).abs() < 1e-5);
        }
    }

    #[test]
    fn thick_polyline_splits_a_ramped_segment() {
        let polyline = thick(&[(0.0, 0.0, 0.4), (1.0, 0.0, 0.6)]);
        let paths = thick_polyline_to_extrusion_paths_2(&polyline, 0.05, 0.2);
        assert!(
            paths.len() >= 2,
            "a 0.2 mm ramp must split beyond 0.05 mm tolerance"
        );
        for path in &paths {
            assert!(path.len() >= 2);
        }
    }
}
