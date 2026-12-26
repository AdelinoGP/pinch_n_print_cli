// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Support/SupportCommon.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Support contact-loop generation (canonical `LoopInterfaceProcessor::generate`,
//! `Support/SupportCommon.cpp`) at `n_contact_loops = 1`.
//!
//! The canonical pass walks each top-contact contour, places hexagon stamps at
//! least `circle_distance` apart, subtracts those hexagons from the inset contact
//! contour, clips the resulting loops to the contact region expanded by the caller's
//! `margin_mm` (`SUPPORT_MATERIAL_MARGIN`, 1.5 mm in `SupportCommon.cpp`), stitches
//! fragments split at the polygon seam, and subtracts the loops' inflated band from
//! the interface fill area so the scan fill does not extrude over the loop.
//!
//! **Not gated behind `host-algos`:** guest WASM modules call [`contact_loops`].
//!
//! # Recorded divergences
//!
//! - **Overhang mask substituted by the contact region.** Canonical masks loop
//!   placement with `overhang_polygons`; that geometry is not carried on
//!   `SliceRegionView`, so callers pass the top-interface region and the kernel
//!   uses it as both the contact domain and the overhang mask. This can admit a
//!   loop on a contact island that no longer intersects the raw overhang after
//!   dilation.
use std::collections::HashMap;

use crate::polygon_ops::{
    clip_polylines, difference_ex, offset_polylines, offset_with_miter_limit, union_ex,
    OffsetJoinType, ORCA_DEFAULT_MITER_LIMIT,
};
use slicer_ir::{mm_to_units, ExPolygon, Point2, Polygon};

/// Canonical `SCALED_EPSILON` (`scale_(EPSILON)`) is 100 nm upstream; at this
/// crate's 100 nm unit (1 unit = 100 nm) it is exactly 1 unit. It cushions the
/// `ClosestPointInRadiusLookup` radius so a truncated `t2`-exit candidate at
/// `circle_distance - 1` units is accepted.
const SCALED_EPSILON_UNITS: f64 = 1.0;
/// Canonical contact domain inset: `-0.5 * flow.scaled_width()`.
const CONTACT_INSET_FACTOR: f32 = 0.5;
/// Canonical `LoopInterfaceProcessor` constructor: `circle_radius = 1.5 * w`.
const CIRCLE_RADIUS_FACTOR: f64 = 1.5;
/// Canonical `LoopInterfaceProcessor` constructor: `circle_distance = 3 * circle_radius`.
const CIRCLE_DISTANCE_FACTOR: f64 = 3.0;
/// Canonical residual trim: `offset(loop_lines, circle_radius * 1.1)`.
const RESIDUAL_TRIM_FACTOR: f32 = 1.1;
/// Canonical hexagon stamp vertex count (`for (size_t i = 0; i < 6; ++i)`).
const HEXAGON_VERTICES: usize = 6;

/// Result of one top-contact loop pass.
#[derive(Debug, Clone, PartialEq)]
pub struct ContactLoops {
    /// Closed contact-loop polylines (first and last points coincide for an
    /// unclipped loop), in scaled integer units (1 unit = 100 nm).
    pub loops: Vec<Vec<Point2>>,
    /// Top-interface fill area left after trimming the band covered by the loops
    /// (`regions - offset(loops, 1.1 * circle_radius)`).
    pub residual: Vec<ExPolygon>,
}

/// Generate contact loops for a top-interface region set.
///
/// `flow_width_mm` is the interface extrusion width (canonical
/// `interface_flow.scaled_width()` expressed in millimetres); `margin_mm` is
/// canonical `SUPPORT_MATERIAL_MARGIN` (`1.5` mm in `SupportCommon.cpp`).
pub fn contact_loops(regions: &[ExPolygon], flow_width_mm: f32, margin_mm: f32) -> ContactLoops {
    contact_loops_with_centers(regions, flow_width_mm, margin_mm).0
}

/// Observable stamp-centre variant of [`contact_loops`] for parity tests.
///
/// Returns the public [`ContactLoops`] result plus the hexagon stamp centres
/// placed on each inset expolygon, in the same order as the canonical
/// `circle_centers` vectors. Hidden from the public contract; production
/// callers use [`contact_loops`].
#[doc(hidden)]
pub fn contact_loops_with_centers(
    regions: &[ExPolygon],
    flow_width_mm: f32,
    margin_mm: f32,
) -> (ContactLoops, Vec<Vec<Point2>>) {
    let width_units = mm_to_units(flow_width_mm);
    if regions.is_empty() || width_units <= 0 || !margin_mm.is_finite() {
        return (
            ContactLoops {
                loops: Vec::new(),
                residual: regions.to_vec(),
            },
            Vec::new(),
        );
    }

    let circle_radius_units = CIRCLE_RADIUS_FACTOR * width_units as f64;
    let circle_distance_units = CIRCLE_DISTANCE_FACTOR * circle_radius_units;
    // Canonical `ClosestPointInRadiusLookup(coord_t(circle_distance - SCALED_EPSILON))`:
    // integer truncation of the cushioned radius, then a strict `< radius^2` reject.
    let search_radius_units = (circle_distance_units - SCALED_EPSILON_UNITS) as i64;
    let search_radius_sq = (search_radius_units as i128) * (search_radius_units as i128);

    // Shape of the top contact stamp: six vertices at `i * pi / 3`, `i = 0..6`.
    let hexagon: Vec<Point2> = (0..HEXAGON_VERTICES)
        .map(|index| {
            let angle = (index as f64) * std::f64::consts::PI / 3.0;
            Point2 {
                x: (circle_radius_units * angle.cos()).round() as i64,
                y: (circle_radius_units * angle.sin()).round() as i64,
            }
        })
        .collect();

    let unioned = union_ex(regions);
    // Canonical: `offset_ex(union_ex(polygons), -0.5 * flow.scaled_width())`.
    let top_contact_expolygons = offset_with_miter_limit(
        &unioned,
        -CONTACT_INSET_FACTOR * flow_width_mm,
        OffsetJoinType::Miter,
        ORCA_DEFAULT_MITER_LIMIT as f32,
        0.0,
    );
    // Canonical: `offset(union_ex(overhang_polygons), 0.5 * flow.scaled_width())`.
    // The port's overhang mask is the contact region itself.
    let overhang_with_margin = offset_with_miter_limit(
        &unioned,
        CONTACT_INSET_FACTOR * flow_width_mm,
        OffsetJoinType::Miter,
        ORCA_DEFAULT_MITER_LIMIT as f32,
        0.0,
    );

    let mut external_loops: Vec<ExPolygon> = Vec::new();
    let mut circles: Vec<ExPolygon> = Vec::new();
    let mut centers_per_expolygon: Vec<Vec<Point2>> = Vec::new();

    for contact_expolygon in &top_contact_expolygons {
        // Canonical declares the lookup, centres and `center_last` once per
        // expolygon, outside the contour loop: a hole contour continues the
        // state of a prior qualifying contour, and only the first qualifying
        // contour places the initial vertex stamp.
        let mut circle_centers: Vec<Point2> = Vec::new();
        let mut center_last = Point2::default();

        let mut contours: Vec<&Polygon> = Vec::with_capacity(1 + contact_expolygon.holes.len());
        contours.push(&contact_expolygon.contour);
        contours.extend(contact_expolygon.holes.iter());

        for contour in contours {
            if contour.points.is_empty() {
                continue;
            }
            let closed_contour = split_at_first_point(&contour.points);
            // Canonical `intersection_pl(contour.split_at_first_point(),
            // overhang_with_margin).empty()`: a contour qualifies only if it
            // touches the expanded overhang mask at all.
            if clip_polylines(std::slice::from_ref(&closed_contour), &overhang_with_margin)
                .is_empty()
            {
                continue;
            }

            // Declared per contour in canonical: `seg_current_pt`/`seg_current_t`
            // restart on every qualifying contour.
            let mut seg_current_pt: Option<usize> = None;
            let mut seg_current_t: f64 = 0.0;

            if circle_centers.is_empty() {
                // Place the first circle at the contour's first vertex.
                seg_current_pt = Some(0);
                seg_current_t = 0.0;
                center_last = contour.points[0];
                circle_centers.push(center_last);
            }

            let points = &contour.points;
            let mut point_index = 1usize;
            while point_index < points.len() {
                let p1 = points[point_index - 1];
                let p2 = points[point_index];
                // Canonical ray `(p1, p2)` against the circle centered at
                // `center_last` with radius `circle_distance`.
                let v_seg_x = (p2.x - p1.x) as f64;
                let v_seg_y = (p2.y - p1.y) as f64;
                let v_cntr_x = (p1.x - center_last.x) as f64;
                let v_cntr_y = (p1.y - center_last.y) as f64;
                let a = v_seg_x * v_seg_x + v_seg_y * v_seg_y;
                let b = 2.0 * (v_seg_x * v_cntr_x + v_seg_y * v_cntr_y);
                let c = v_cntr_x * v_cntr_x + v_cntr_y * v_cntr_y
                    - circle_distance_units * circle_distance_units;
                let disc = b * b - 4.0 * a * c;
                if disc > 0.0 {
                    let sqrt_disc = disc.sqrt();
                    let t1 = (-b - sqrt_disc) / (2.0 * a);
                    let t2 = (-b + sqrt_disc) / (2.0 * a);
                    let t0 = if seg_current_pt == Some(point_index - 1) {
                        seg_current_t
                    } else {
                        0.0
                    };
                    let t = if t0 <= t1 {
                        t0
                    } else if t2 <= 1.0 {
                        t2
                    } else {
                        // Try the following segment.
                        seg_current_pt = None;
                        point_index += 1;
                        continue;
                    };
                    seg_current_pt = Some(point_index - 1);
                    seg_current_t = t;
                    center_last = Point2 {
                        x: p1.x + (v_seg_x * t) as i64,
                        y: p1.y + (v_seg_y * t) as i64,
                    };
                    let too_close = circle_centers.iter().any(|center| {
                        let dx = (center_last.x - center.x) as i128;
                        let dy = (center_last.y - center.y) as i128;
                        dx * dx + dy * dy < search_radius_sq
                    });
                    if too_close {
                        // Canonical `--it; continue;`: re-walk the same segment
                        // with `center_last` set to the rejected candidate.
                        continue;
                    }
                } else {
                    // All of the segment is outside the circle: take p1.
                    seg_current_pt = Some(point_index - 1);
                    seg_current_t = 0.0;
                    center_last = p1;
                }
                circle_centers.push(center_last);
                point_index += 1;
            }

            external_loops.push(ExPolygon {
                contour: Polygon {
                    points: contour.points.clone(),
                },
                holes: Vec::new(),
            });
            for center in &circle_centers {
                circles.push(ExPolygon {
                    contour: Polygon {
                        points: hexagon
                            .iter()
                            .map(|vertex| Point2 {
                                x: vertex.x + center.x,
                                y: vertex.y + center.y,
                            })
                            .collect(),
                    },
                    holes: Vec::new(),
                });
            }
        }
        centers_per_expolygon.push(circle_centers);
    }

    // Canonical `loops0 = diff(external_loops, circles)`. `difference_ex`
    // returns structured expolygons; flattening each contour and hole recovers
    // canonical's flat `Polygons` ring list.
    let loops0 = difference_ex(&external_loops, &circles);
    let mut loop_polygons: Vec<Vec<Point2>> = Vec::new();
    for expolygon in &loops0 {
        if expolygon.contour.points.len() >= 3 {
            loop_polygons.push(expolygon.contour.points.clone());
        }
        for hole in &expolygon.holes {
            if hole.points.len() >= 3 {
                loop_polygons.push(hole.points.clone());
            }
        }
    }

    // Split each polygon at its first point and record the split points so
    // clipped pieces can be stitched back together.
    let mut map_split_points: HashMap<Point2, i32> = HashMap::new();
    let mut loop_lines: Vec<Vec<Point2>> = Vec::with_capacity(loop_polygons.len());
    for polygon in &loop_polygons {
        if polygon.is_empty() {
            continue;
        }
        map_split_points.insert(polygon[0], -1);
        loop_lines.push(split_at_first_point(polygon));
    }

    // Clip loops to the contact region expanded by `SUPPORT_MATERIAL_MARGIN`.
    let clip_region = offset_with_miter_limit(
        &unioned,
        margin_mm,
        OffsetJoinType::Miter,
        ORCA_DEFAULT_MITER_LIMIT as f32,
        0.0,
    );
    let mut clipped = clip_polylines(&loop_lines, &clip_region);
    stitch_split_lines(&mut clipped, &mut map_split_points);
    // Canonical `remove_degenerate`: keep only polylines with at least 2 points.
    clipped.retain(|line| line.len() >= 2);
    let loops = clipped;

    // Canonical `set_polygons_to_extrude(diff(polygons,
    // offset(loop_lines, circle_radius * 1.1)))`: `loop_lines` are open
    // polylines, so the offset is a band around each loop, not a filled
    // polygon.
    let circle_radius_mm = (circle_radius_units / slicer_ir::UNITS_PER_MM) as f32;
    let trim = offset_polylines(
        &loops,
        circle_radius_mm * RESIDUAL_TRIM_FACTOR,
        OffsetJoinType::Square,
    );
    let residual = difference_ex(regions, &trim);

    (ContactLoops { loops, residual }, centers_per_expolygon)
}

/// Canonical `Polygon::split_at_first_point()`: a closed polygon becomes an
/// open polyline with the first point duplicated at both ends.
fn split_at_first_point(points: &[Point2]) -> Vec<Point2> {
    if points.is_empty() {
        return Vec::new();
    }
    let mut polyline = Vec::with_capacity(points.len() + 1);
    polyline.extend_from_slice(points);
    polyline.push(points[0]);
    polyline
}

/// Canonical `Polyline::append(Polyline &&)`: ignore an invalid (<2 point)
/// source; copy it when the target is empty; otherwise append its first point
/// through `append(point)` (skipping a duplicate of the target's last point)
/// and then append the remaining points verbatim.
fn append_polyline(target: &mut Vec<Point2>, source: Vec<Point2>) {
    if source.len() < 2 {
        return;
    }
    if target.is_empty() {
        *target = source;
        return;
    }
    if target.last() != Some(&source[0]) {
        target.push(source[0]);
    }
    target.extend_from_slice(&source[1..]);
}

/// Canonical post-`intersection_pl` stitch loop (`LoopInterfaceProcessor::generate`):
/// fragments whose first or last point is a recorded split point are joined
/// back onto the first surviving piece that owns that split point, reversing
/// as needed.
fn stitch_split_lines(lines: &mut Vec<Vec<Point2>>, split_points: &mut HashMap<Point2, i32>) {
    for line_index in 0..lines.len() {
        if lines[line_index].is_empty() {
            continue;
        }
        let first = lines[line_index][0];
        let last = *lines[line_index].last().unwrap_or(&first);
        if let Some(&entry) = split_points.get(&first) {
            if entry < 0 {
                split_points.insert(first, line_index as i32);
            } else {
                let target_index = entry as usize;
                if target_index < lines.len() && target_index != line_index {
                    if lines[target_index].first() == Some(&first) {
                        lines[target_index].reverse();
                    }
                    let source = std::mem::take(&mut lines[line_index]);
                    append_polyline(&mut lines[target_index], source);
                    split_points.insert(first, -2);
                }
            }
            continue;
        }
        if let Some(&entry) = split_points.get(&last) {
            if entry < 0 {
                split_points.insert(last, line_index as i32);
            } else {
                let target_index = entry as usize;
                if target_index < lines.len() && target_index != line_index {
                    if lines[target_index].first() == Some(&last) {
                        lines[target_index].reverse();
                    }
                    lines[line_index].reverse();
                    let source = std::mem::take(&mut lines[line_index]);
                    append_polyline(&mut lines[target_index], source);
                    split_points.insert(last, -2);
                }
            }
        }
    }
}
