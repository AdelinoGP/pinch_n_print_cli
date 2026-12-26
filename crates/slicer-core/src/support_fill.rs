// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: Support/SupportCommon.cpp (scan-fill body filler)
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Shared pure scan-fill kernel for traditional support body and interface
//! rendering.
//!
//! Extracted from `traditional-support` (packet orca-feature-gaps_61) so the
//! renderer (interfaces/raft) and the `traditional-support-body` holder share
//! one scan-fill implementation. Ungated: compiles on `wasm32-unknown-unknown`
//! without `host-algos`.

use slicer_ir::{ExPolygon, ExtrusionPath3D, ExtrusionRole, Point2, Point3WithWidth};

pub use crate::support_regularize::SupportPitches;

/// Collect edges from a polygon's point list as (x1, y1, x2, y2) tuples.
fn collect_edges(points: &[Point2], edges: &mut Vec<(i64, i64, i64, i64)>) {
    let n = points.len();
    if n < 2 {
        return;
    }
    for i in 0..n {
        let j = (i + 1) % n;
        edges.push((points[i].x, points[i].y, points[j].x, points[j].y));
    }
}

/// Rotate a point by angle. cos_a, sin_a are cos/sin of the rotation angle.
/// x' = x*cos - y*sin, y' = x*sin + y*cos
fn rotate_point(x: i64, y: i64, cos_a: f64, sin_a: f64) -> (i64, i64) {
    let xf = x as f64;
    let yf = y as f64;
    let rx = (xf * cos_a - yf * sin_a).round() as i64;
    let ry = (xf * sin_a + yf * cos_a).round() as i64;
    (rx, ry)
}

/// Generate raw scan-fill lines for a single ExPolygon at `line_spacing`
/// (IR units) and rotation `(cos_a, sin_a)`.
///
/// This is the shared constant-angle scan-fill kernel: it rotates the polygon
/// edges by `-angle` about the bounding-box centre, walks scan lines along the
/// rotated Y axis at `line_spacing` intervals, pairs intersections as
/// enter/exit spans, and rotates each span back by `+angle`. A centroid
/// fallback emits a single horizontal segment when the polygon is smaller
/// than `line_spacing` along the scan axis.
///
/// The `interface` flag enables the contact-polygon contour fallback: when
/// the scan emits nothing and the contour has at least two points, the
/// contour itself is emitted as a closed path so contact-inclusive interface
/// layers stay printable.
///
/// Returns raw `ExtrusionPath3D` lines with `ExtrusionRole::SupportMaterial`.
/// Callers choose inset/overlap and any post-process linking (ADR-0025).
#[allow(clippy::too_many_arguments)]
pub fn fill_rectilinear(
    expoly: &ExPolygon,
    line_spacing: i64,
    cos_a: f64,
    sin_a: f64,
    z: f32,
    speed_factor: f32,
    interface: bool,
    path_width: f32,
) -> Vec<ExtrusionPath3D> {
    // Collect all edges (contour + holes)
    let mut edges: Vec<(i64, i64, i64, i64)> = Vec::new();
    collect_edges(&expoly.contour.points, &mut edges);
    for hole in &expoly.holes {
        collect_edges(&hole.points, &mut edges);
    }

    // Compute the unrotated bounding-box centre and rotate around it.
    let (mut min_x, mut max_x) = (i64::MAX, i64::MIN);
    let (mut min_y, mut max_y) = (i64::MAX, i64::MIN);
    for &(x1, y1, x2, y2) in &edges {
        min_x = min_x.min(x1).min(x2);
        max_x = max_x.max(x1).max(x2);
        min_y = min_y.min(y1).min(y2);
        max_y = max_y.max(y1).max(y2);
    }
    if min_x >= max_x || min_y >= max_y || line_spacing <= 0 {
        return Vec::new();
    }
    let refpt_x = min_x + (max_x - min_x) / 2;
    let refpt_y = min_y + (max_y - min_y) / 2;

    let rotated_edges: Vec<(i64, i64, i64, i64)> = edges
        .iter()
        .map(|&(x1, y1, x2, y2)| {
            let (rx1, ry1) = rotate_point(x1 - refpt_x, y1 - refpt_y, cos_a, -sin_a);
            let (rx2, ry2) = rotate_point(x2 - refpt_x, y2 - refpt_y, cos_a, -sin_a);
            (rx1, ry1, rx2, ry2)
        })
        .collect();

    // Compute bounding box in rotated space
    let (mut min_y, mut max_y) = (i64::MAX, i64::MIN);
    for &(_, ry1, _, ry2) in &rotated_edges {
        min_y = min_y.min(ry1).min(ry2);
        max_y = max_y.max(ry1).max(ry2);
    }

    if min_y >= max_y {
        return Vec::new();
    }

    // Generate scan lines
    let mut paths = Vec::new();
    let mut scan_y = min_y;

    while scan_y < max_y {
        // Find intersections with all edges
        let mut x_intersections: Vec<i64> = Vec::new();

        for &(rx1, ry1, rx2, ry2) in &rotated_edges {
            if ry1 == ry2 {
                continue;
            }
            let (lo, hi) = if ry1 < ry2 { (ry1, ry2) } else { (ry2, ry1) };
            if scan_y < lo || scan_y >= hi {
                continue;
            }
            let x = rx1 as f64 + (scan_y - ry1) as f64 * (rx2 - rx1) as f64 / (ry2 - ry1) as f64;
            x_intersections.push(x.round() as i64);
        }

        x_intersections.sort();

        // Pair intersections as enter/exit segments
        let mut i = 0;
        while i + 1 < x_intersections.len() {
            let x_start = x_intersections[i];
            let x_end = x_intersections[i + 1];

            if x_start == x_end {
                i += 2;
                continue;
            }

            // Rotate back by +angle
            let (start_x, start_y) = rotate_point(x_start, scan_y, cos_a, sin_a);
            let (end_x, end_y) = rotate_point(x_end, scan_y, cos_a, sin_a);

            let start = Point3WithWidth {
                x: slicer_ir::units_to_mm(start_x + refpt_x),
                y: slicer_ir::units_to_mm(start_y + refpt_y),
                z,
                width: path_width,
                flow_factor: 1.0,
                overhang_quartile: None,
                dist_to_top_mm: 0.0,
                overhang_distance_mm: None,
            };
            let end = Point3WithWidth {
                x: slicer_ir::units_to_mm(end_x + refpt_x),
                y: slicer_ir::units_to_mm(end_y + refpt_y),
                z,
                width: path_width,
                flow_factor: 1.0,
                overhang_quartile: None,
                dist_to_top_mm: 0.0,
                overhang_distance_mm: None,
            };

            paths.push(ExtrusionPath3D {
                points: vec![start, end],
                role: ExtrusionRole::SupportMaterial,
                speed_factor,
                tool_index: None,
                order_lock: None,
            });

            i += 2;
        }

        scan_y += line_spacing;
    }

    // Centroid fallback: when the polygon is smaller than `line_spacing`
    // along the scan axis, the scan-line loop emits nothing. Drop a
    // single horizontal segment across the polygon's centroid so any
    // non-empty support polygon yields at least one fill path.
    if paths.is_empty() {
        let centroid_y = (min_y + max_y) / 2;
        let mut centroid_xs: Vec<i64> = Vec::new();
        for &(rx1, ry1, rx2, ry2) in &rotated_edges {
            let (edge_min_y, edge_max_y) = if ry1 < ry2 { (ry1, ry2) } else { (ry2, ry1) };
            if centroid_y > edge_min_y && centroid_y < edge_max_y {
                let x = rx1 as f64
                    + (centroid_y - ry1) as f64 * (rx2 - rx1) as f64 / (ry2 - ry1) as f64;
                centroid_xs.push(x.round() as i64);
            }
        }
        centroid_xs.sort();
        let mut i = 0;
        while i + 1 < centroid_xs.len() {
            // Same degeneracy rejection the scan-line branch applies: a
            // coincident pair is a zero-length span, not a stroke. Without
            // it a two-point ring emits one zero-length path.
            if centroid_xs[i] == centroid_xs[i + 1] {
                i += 2;
                continue;
            }
            let (start_x, start_y) = rotate_point(centroid_xs[i], centroid_y, cos_a, sin_a);
            let (end_x, end_y) = rotate_point(centroid_xs[i + 1], centroid_y, cos_a, sin_a);
            paths.push(ExtrusionPath3D {
                points: vec![
                    Point3WithWidth {
                        x: slicer_ir::units_to_mm(start_x + refpt_x),
                        y: slicer_ir::units_to_mm(start_y + refpt_y),
                        z,
                        width: path_width,
                        flow_factor: 1.0,
                        overhang_quartile: None,
                        dist_to_top_mm: 0.0,
                        overhang_distance_mm: None,
                    },
                    Point3WithWidth {
                        x: slicer_ir::units_to_mm(end_x + refpt_x),
                        y: slicer_ir::units_to_mm(end_y + refpt_y),
                        z,
                        width: path_width,
                        flow_factor: 1.0,
                        overhang_quartile: None,
                        dist_to_top_mm: 0.0,
                        overhang_distance_mm: None,
                    },
                ],
                role: ExtrusionRole::SupportMaterial,
                speed_factor,
                tool_index: None,
                order_lock: None,
            });
            i += 2;
        }
    }

    // Contact polygons can have no scan-line span. Keep the
    // contact-inclusive interface layer printable without restoring body
    // geometry that was carved out by the planner.
    if interface && paths.is_empty() && expoly.contour.points.len() >= 2 {
        let mut points = expoly
            .contour
            .points
            .iter()
            .map(|point| Point3WithWidth {
                x: slicer_ir::units_to_mm(point.x),
                y: slicer_ir::units_to_mm(point.y),
                z,
                width: path_width,
                flow_factor: 1.0,
                overhang_quartile: None,
                dist_to_top_mm: 0.0,
                overhang_distance_mm: None,
            })
            .collect::<Vec<_>>();
        points.push(points[0]);
        paths.push(ExtrusionPath3D {
            points,
            role: ExtrusionRole::SupportMaterial,
            speed_factor,
            tool_index: None,
            order_lock: None,
        });
    }

    paths
}

/// Derive the shared support pitches (interface width, interface flow spacing,
/// body pitch, top pitch, bottom pitch) from the canonical support-flow
/// formulas. Thin wrapper over `support_regularize::support_pitches_mm` so
/// support body holders and the renderer share one derivation.
#[allow(clippy::too_many_arguments)]
pub fn support_pitches(
    line_width_mm: f32,
    interface_flow_percent: f32,
    base_pattern_spacing_mm: f32,
    top_interface_gap_mm: f32,
    bottom_interface_gap_mm: f32,
    layer_height_mm: f32,
) -> Result<SupportPitches, crate::flow::NegativeSpacingError> {
    crate::support_regularize::support_pitches_mm(
        line_width_mm,
        interface_flow_percent,
        base_pattern_spacing_mm,
        top_interface_gap_mm,
        bottom_interface_gap_mm,
        layer_height_mm,
    )
}
