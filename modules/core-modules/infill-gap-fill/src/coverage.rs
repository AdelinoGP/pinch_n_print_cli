// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/ExtrusionEntity.cpp +
// src/libslic3r/Fill/FillBase.cpp + src/libslic3r/Fill/Fill.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Coverage of the linked solid fill, computed per ExPolygon by clipping.
//!
//! Canonical builds coverage per `ExPolygon`: `Layer::make_fills`
//! (`Fill/Fill.cpp`) sets `f->no_overlap_expolygons = intersection_ex(
//! surface_fill.no_overlap_expolygons, {expoly})` for each ExPolygon and
//! `Fill::fill_surface_extrusion` (`FillBase.cpp`) builds a fresh
//! `ExtrusionEntityCollection` per call, so `_create_gap_fill` sees only that
//! ExPolygon's own lines. `ExtrusionPath::polygons_covered_by_spacing`
//! (`ExtrusionEntity.cpp`) then offsets each line by `0.5 * spacing +
//! scaled_epsilon`.
//!
//! The port reproduces the per-ExPolygon collection by **clipping** every
//! same-role solid path of the object to the ExPolygon, rather than assigning
//! whole segments to one ExPolygon. That matters because the linker merges
//! same-config wall-sharing sibling regions (ADR-0025 §Amendment 2026-07-01)
//! and stores the merged polyline in the majority-length region's bucket: a
//! line in region A can run straight through region B's ExPolygon with no
//! vertex on the A/B boundary, and it still covers B.

use slicer_core::flow::line_width_to_spacing;
use slicer_core::polygon_ops;
use slicer_ir::{ExPolygon, ExtrusionRole, InfillRegion, Point2};

/// `scaled_epsilon` / `ClipperSafetyOffset` are 10 nm in canonical, i.e.
/// `0.1` port units (1 unit = 100 nm). Sub-unit, so both are recorded as
/// equivalences and dropped (D8).
const _SCALED_EPSILON_IS_SUB_UNIT: () = ();

/// One same-role solid path of the object, as a bare polyline plus its point
/// width (`clip_polylines` returns bare `Point2` lists, so the width is carried
/// alongside).
#[derive(Debug, Clone, PartialEq)]
pub struct CandidatePath {
    /// Polyline vertices, in port units.
    pub points: Vec<Point2>,
    /// Uniform point width, in millimetres.
    pub width: f32,
}

/// Canonical `DefaultMiterLimit` (`ClipperUtils.hpp`) for `offset_ex`.
const DEFAULT_MITER_LIMIT: f32 = 3.0;

/// Collect every prior solid path with `role` for `object_id`, across every
/// region of that object on the layer.
///
/// The width is the path's point width. Canonical's
/// `polygons_covered_by_spacing` uses one `float spacing` per path, so a path
/// whose width varies along its length has no canonical equivalent; the holder
/// emits constant-width solid paths, and a non-uniform one is treated as its
/// first point's width.
pub fn object_role_paths(
    prior_infill: &[InfillRegion],
    object_id: &str,
    role: &ExtrusionRole,
) -> Vec<CandidatePath> {
    let mut out = Vec::new();
    for region in prior_infill {
        if region.object_id != object_id {
            continue;
        }
        for path in &region.solid_infill {
            if &path.role != role {
                continue;
            }
            let Some(width) = path.points.first().map(|point| point.width) else {
                continue;
            };
            debug_assert!(
                path.points
                    .iter()
                    .all(|point| (point.width - width).abs() < 1e-6),
                "canonical polygons_covered_by_spacing takes one spacing per path"
            );
            let points: Vec<Point2> = path
                .points
                .iter()
                .map(|point| Point2::from_mm(point.x, point.y))
                .collect();
            if points.len() < 2 {
                continue;
            }
            out.push(CandidatePath { points, width });
        }
    }
    out
}

/// Total polyline length in port units.
fn polyline_length_units(points: &[Point2]) -> f64 {
    points
        .windows(2)
        .map(|pair| {
            let dx = (pair[1].x - pair[0].x) as f64;
            let dy = (pair[1].y - pair[0].y) as f64;
            dx.hypot(dy)
        })
        .sum()
}

/// Canonical `ExtrusionPath::polygons_covered_by_spacing` for one ExPolygon.
///
/// `b_mm` is the clip band the linker lets its lines reach beyond a bucket
/// (`(infill_overlap - 0.5) * line_width`, `ExPolygonWithOffset::
/// for_infill_overlap` in `infill-linker`), so a line physically near `expoly`
/// is counted exactly as the linker's own extension band intends.
///
/// Returns `None` when no clipped piece has positive length **inside**
/// `expoly` itself (a piece that only touches the band does not count):
/// canonical calls `_create_gap_fill` only under `if (!polylines.empty() ||
/// !thick_polylines.empty())`, so a surface that received no fill lines gets no
/// gap fill.
pub fn coverage_for_expolygon(
    expoly: &ExPolygon,
    b_mm: f32,
    candidates: &[CandidatePath],
    layer_height_mm: f32,
) -> Option<Vec<ExPolygon>> {
    if candidates.is_empty() || layer_height_mm <= 0.0 {
        return None;
    }
    let clip_boundary: Vec<ExPolygon> = if b_mm > 0.0 {
        polygon_ops::offset_with_miter_limit(
            std::slice::from_ref(expoly),
            b_mm,
            polygon_ops::OffsetJoinType::Miter,
            DEFAULT_MITER_LIMIT,
            0.0,
        )
    } else {
        vec![expoly.clone()]
    };
    if clip_boundary.is_empty() {
        return None;
    }

    let mut coverage: Vec<ExPolygon> = Vec::new();
    let mut band_groups: Vec<(u32, f32, Vec<Vec<Point2>>)> = Vec::new();
    // Group candidates by width so every clipped piece keeps its exact source
    // width: `clip_polylines` batches polylines, and a piece cut inside a
    // polyline no longer starts at the source's first vertex, so an
    // index/geometry match would be wrong.
    let mut width_groups: Vec<(u32, f32, Vec<Vec<Point2>>)> = Vec::new();
    for candidate in candidates {
        let key = candidate.width.to_bits();
        match width_groups.iter_mut().find(|(bits, _, _)| *bits == key) {
            Some((_, _, group)) => group.push(candidate.points.clone()),
            None => width_groups.push((key, candidate.width, vec![candidate.points.clone()])),
        }
    }
    // Canonical's skip test and its coverage are two different questions: a
    // surface with no fill line *inside* it gets no `_create_gap_fill` call at
    // all, but once `E` receives one line, every same-role piece within the `b`
    // band counts toward `E`'s coverage (the linker's own extension band).
    let mut has_piece_inside = false;
    for (_, width, group) in width_groups {
        let clips = polygon_ops::clip_polylines(&group, &clip_boundary);
        let Ok(spacing) = line_width_to_spacing(width, layer_height_mm) else {
            // A path narrower than the rounded-cross-section allowance covers
            // nothing under the canonical formula; skip it rather than emit an
            // invalid negative band.
            continue;
        };
        let delta = 0.5 * spacing;
        let key = delta.to_bits();
        for piece in clips {
            if piece.len() < 2 {
                continue;
            }
            let inside =
                polygon_ops::clip_polylines(std::slice::from_ref(&piece), &[expoly.clone()]);
            let inside_length: f64 = inside
                .iter()
                .map(|piece| polyline_length_units(piece))
                .sum();
            if inside_length > 0.0 {
                has_piece_inside = true;
            }
            match band_groups.iter_mut().find(|(bits, _, _)| *bits == key) {
                Some((_, _, pieces)) => pieces.push(piece),
                None => band_groups.push((key, delta, vec![piece])),
            }
        }
    }
    if !has_piece_inside {
        return None;
    }
    for (_, delta, group) in band_groups {
        coverage.extend(polygon_ops::offset_open_polylines(&group, f64::from(delta)));
    }
    if coverage.is_empty() {
        return None;
    }
    Some(polygon_ops::union_ex(&coverage))
}

/// The clip band the linker's own lines reach beyond a bucket:
/// `b = max(0, (infill_overlap - 0.5) * line_width)` (D4.3).
///
/// At the defaults (`infill_overlap = 0.45`, `line_width = 0.4`) this is
/// `max(0, -0.02) = 0`; its upper bound is `0.5 * line_width` from the manifest
/// bound `infill_overlap <= 1.0`.
pub fn clip_band_mm(infill_overlap: f32, line_width_mm: f32) -> f32 {
    if !line_width_mm.is_finite() || line_width_mm <= 0.0 {
        return 0.0;
    }
    ((infill_overlap - 0.5) * line_width_mm).max(0.0)
}
