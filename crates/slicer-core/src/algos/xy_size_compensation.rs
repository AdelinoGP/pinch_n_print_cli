// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/PrintObjectSlice.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Coupled XY size compensation + elephant-foot slice kernel.
//!
//! Pure, ungated port of canonical `PrintObject::_shrink_contour_holes` and the
//! coupled per-layer compensation block in `PrintObject::slice_volumes`
//! (`PrintObjectSlice.cpp`). It compiles for `wasm32-unknown-unknown` without
//! the `host-algos` feature.
//!
//! All deltas and parameters here are millimetres; geometric primitives
//! (`slicer_core::polygon_ops`) take millimetre offsets and workspace-unit
//! polygons (`1 unit = 100 nm`).

use slicer_ir::{ExPolygon, Point2, Polygon, RegionId, RegionKey};

use crate::algos::elephant_foot::elephant_foot_compensation_all;
use crate::polygon_ops::{
    difference_ex, intersection_ex, offset_with_miter_limit, union_ex, OffsetJoinType,
    ORCA_DEFAULT_MITER_LIMIT,
};

use slicer_ir::region_id::MODIFIER_FOOTPRINT_REGION_ID;

/// Canonical `SCALED_EPSILON` (1e-4 mm) expressed in millimetres.
pub const SCALED_EPSILON_MM: f64 = 1.0e-4;

/// One sliced region of one object on one layer, as seen by the kernel.
#[derive(Debug, Clone, PartialEq)]
pub struct SliceCompensationRegion {
    /// Exact region identity.
    pub key: RegionKey,
    /// Committed region polygons.
    pub polygons: Vec<ExPolygon>,
}

/// One layer of one object's slice stack.
#[derive(Debug, Clone, PartialEq)]
pub struct SliceCompensationLayer {
    /// Global layer index.
    pub global_layer_index: u32,
    /// Regions on this layer, in canonical region ordering.
    pub regions: Vec<SliceCompensationRegion>,
}

/// Scalar parameters of one object's coupled compensation pass.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SliceCompensationParams {
    /// `xy_contour_compensation` (mm, positive grows the contour).
    pub xy_contour_compensation: f64,
    /// `xy_hole_compensation` (mm, positive enlarges hole apertures).
    pub xy_hole_compensation: f64,
    /// `elefant_foot_compensation` (mm).
    pub elefant_foot_compensation: f64,
    /// `elefant_foot_compensation_layers` (>= 1).
    pub elefant_foot_compensation_layers: u32,
    /// Effective raft layer count (`support_raft_layers`); non-zero disables EFC.
    pub raft_layers: u32,
    /// `outer_wall_width + outer_wall_spacing` for this layer, in mm.
    pub min_contour_width_mm: f64,
    /// `slice_closing_radius` (mm).
    pub slice_closing_radius_mm: f64,
}

/// One region's emitted updates from [`apply_slice_compensation`].
#[derive(Debug, Clone, PartialEq)]
pub struct SliceCompensationUpdate {
    /// Exact region identity.
    pub key: RegionKey,
    /// Replacement printable polygons (`set_polygons`), when the region was touched.
    pub polygons: Option<Vec<ExPolygon>>,
    /// Pre-EFC reference footprint (`set_uncompensated_polygons`), when EFC ran.
    pub uncompensated_polygons: Option<Vec<ExPolygon>>,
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

fn filled_ccw(points: &[Point2]) -> ExPolygon {
    let mut points = points.to_vec();
    if signed_area2(&points) < 0 {
        points.reverse();
    }
    ExPolygon {
        contour: Polygon { points },
        holes: Vec::new(),
    }
}

fn offset_mm(polys: &[ExPolygon], delta_mm: f64) -> Vec<ExPolygon> {
    offset_with_miter_limit(
        polys,
        delta_mm as f32,
        OffsetJoinType::Miter,
        ORCA_DEFAULT_MITER_LIMIT as f32,
        0.0,
    )
}

/// Offset a single filled ring by `delta_mm` (positive grows the enclosed area).
fn offset_filled_ring(ring: &Polygon, delta_mm: f64) -> Vec<ExPolygon> {
    let input = vec![filled_ccw(&ring.points)];
    offset_mm(&input, delta_mm)
        .into_iter()
        .map(|exp| filled_ccw(&exp.contour.points))
        .collect()
}

/// Port of canonical `PrintObject::_shrink_contour_holes` (`PrintObjectSlice.cpp`).
///
/// Applies `contour_delta_mm` to every outer contour and `hole_delta_mm` to
/// every hole aperture independently, dropping islands whose contour offset
/// annihilates. Positive `hole_delta_mm` enlarges the hole aperture.
#[must_use]
pub fn shrink_contour_holes(
    contour_delta_mm: f64,
    hole_delta_mm: f64,
    polys: &[ExPolygon],
) -> Vec<ExPolygon> {
    let mut new_ex_polys: Vec<ExPolygon> = Vec::new();
    for ex_poly in polys {
        let contours: Vec<ExPolygon> = if contour_delta_mm != 0.0 {
            let offset = offset_filled_ring(&ex_poly.contour, contour_delta_mm);
            if offset.is_empty() {
                continue;
            }
            offset
        } else {
            vec![filled_ccw(&ex_poly.contour.points)]
        };

        let mut holes: Vec<ExPolygon> = Vec::new();
        for hole in &ex_poly.holes {
            if hole_delta_mm != 0.0 {
                holes.extend(offset_filled_ring(hole, hole_delta_mm));
            } else {
                holes.push(filled_ccw(&hole.points));
            }
        }

        let contours_union = union_ex(&contours);
        if contours_union.is_empty() {
            continue;
        }
        let temp = if holes.is_empty() {
            contours_union
        } else {
            difference_ex(&contours_union, &union_ex(&holes))
        };
        new_ex_polys.extend(temp);
    }
    union_ex(&new_ex_polys)
}

/// Canonical `Layer::merged(offset_scaled)` (`Layer.cpp`): offset each region
/// outward by `offset_mm`, union the result. When `offset_mm == 0`, apply the
/// canonical EPSILON expand/revert round-trip.
fn layer_merged(regions: &[Vec<ExPolygon>], offset_millimetres: f64) -> Vec<ExPolygon> {
    if offset_millimetres == 0.0 {
        let mut expanded = Vec::new();
        for polys in regions {
            expanded.extend(offset_mm(polys, SCALED_EPSILON_MM));
        }
        let merged = union_ex(&expanded);
        return offset_mm(&merged, -SCALED_EPSILON_MM);
    }
    let mut expanded = Vec::new();
    for polys in regions {
        expanded.extend(offset_mm(polys, offset_millimetres));
    }
    union_ex(&expanded)
}

fn layer_effective_region_ids(layer: &SliceCompensationLayer) -> Vec<usize> {
    layer
        .regions
        .iter()
        .enumerate()
        .filter(|(_, region)| region.key.region_id != MODIFIER_FOOTPRINT_REGION_ID)
        .map(|(idx, _)| idx)
        .collect()
}

/// Apply canonical coupled XY + elephant-foot compensation to one object's
/// slice layers.
///
/// Regions carrying [`MODIFIER_FOOTPRINT_REGION_ID`] are excluded from both
/// processing and single-/multi-region classification.
#[must_use]
pub fn apply_slice_compensation(
    layers: &[SliceCompensationLayer],
    params: &SliceCompensationParams,
) -> Vec<SliceCompensationUpdate> {
    let xy_contour = params.xy_contour_compensation;
    let xy_hole = params.xy_hole_compensation;
    let efc = params.elefant_foot_compensation;
    let efc_layers = params.elefant_foot_compensation_layers;

    let mut updates: Vec<SliceCompensationUpdate> = Vec::new();

    for layer in layers {
        let layer_id = layer.global_layer_index;
        let efc_active =
            params.raft_layers == 0 && efc > 0.0 && efc_layers > 0 && layer_id < efc_layers;
        let elfoot_mm = if efc_active {
            efc - (efc / f64::from(efc_layers)) * f64::from(layer_id)
        } else {
            0.0
        };

        let active_indices = layer_effective_region_ids(layer);
        if active_indices.is_empty() {
            continue;
        }

        // Working polygons per layer region slot (indexed like `layer.regions`).
        let mut working: Vec<Vec<ExPolygon>> =
            layer.regions.iter().map(|r| r.polygons.clone()).collect();

        let mut emitted: Vec<(usize, Option<Vec<ExPolygon>>, Option<Vec<ExPolygon>>)> = Vec::new();

        if active_indices.len() == 1 {
            let idx = active_indices[0];
            let mut polys = working[idx].clone();
            let xy_active = xy_contour != 0.0 || xy_hole != 0.0;

            if xy_contour > 0.0 || xy_hole > 0.0 {
                polys = shrink_contour_holes(xy_contour.max(0.0), xy_hole.max(0.0), &polys);
            }
            if xy_contour < 0.0 || xy_hole < 0.0 {
                polys = shrink_contour_holes(xy_contour.min(0.0), xy_hole.min(0.0), &polys);
            }

            if elfoot_mm > 0.0 {
                let uncompensated = polys.clone();
                let compensated = union_ex(&elephant_foot_compensation_all(
                    &polys,
                    params.min_contour_width_mm,
                    elfoot_mm,
                ));
                working[idx] = compensated;
                emitted.push((idx, Some(working[idx].clone()), Some(uncompensated)));
            } else if xy_active {
                working[idx] = polys;
                emitted.push((idx, Some(working[idx].clone()), None));
            }
        } else {
            let max_growth = xy_hole.max(xy_contour);
            let min_growth = xy_hole.min(xy_contour);
            let active_polys: Vec<Vec<ExPolygon>> = active_indices
                .iter()
                .map(|&idx| working[idx].clone())
                .collect();

            if max_growth > 0.0 {
                let merged = layer_merged(&active_polys, SCALED_EPSILON_MM);
                let merged_for_holes =
                    shrink_contour_holes(xy_contour.max(0.0), xy_hole.max(0.0), &union_ex(&merged));
                let count = active_indices.len();
                let mut processed: Vec<ExPolygon> = Vec::new();
                for (pos, &idx) in active_indices.iter().enumerate() {
                    let mut slices = working[idx].clone();
                    let grown = offset_mm(&slices, max_growth);
                    slices = intersection_ex(&grown, &merged_for_holes);
                    if pos > 0 {
                        slices = difference_ex(&slices, &processed);
                    }
                    if pos + 1 < count {
                        processed.extend(slices.iter().cloned());
                    }
                    working[idx] = slices;
                }
            }

            let mut uncompensated_footprint: Option<Vec<ExPolygon>> = None;
            if min_growth < 0.0 || elfoot_mm > 0.0 {
                let updated_polys: Vec<Vec<ExPolygon>> = active_indices
                    .iter()
                    .map(|&idx| working[idx].clone())
                    .collect();
                let trimming = if elfoot_mm > 0.0 {
                    let eps_mm = params.slice_closing_radius_mm * 1.5;
                    let merged = layer_merged(&updated_polys, eps_mm);
                    let pre_efc = offset_mm(&merged, -eps_mm);
                    uncompensated_footprint = Some(pre_efc.clone());
                    elephant_foot_compensation_all(&pre_efc, params.min_contour_width_mm, elfoot_mm)
                } else {
                    layer_merged(&updated_polys, SCALED_EPSILON_MM)
                };
                let trimming = if min_growth < 0.0 {
                    shrink_contour_holes(xy_contour.min(0.0), xy_hole.min(0.0), &trimming)
                } else {
                    trimming
                };
                for &idx in &active_indices {
                    let contour_exp = working[idx].clone();
                    working[idx] = intersection_ex(&contour_exp, &trimming);
                }
            }

            let touched = max_growth > 0.0 || min_growth < 0.0 || elfoot_mm > 0.0;
            if touched {
                for &idx in &active_indices {
                    emitted.push((
                        idx,
                        Some(working[idx].clone()),
                        uncompensated_footprint.clone(),
                    ));
                }
            }
        }

        for (idx, polygons, uncompensated) in emitted {
            updates.push(SliceCompensationUpdate {
                key: layer.regions[idx].key.clone(),
                polygons,
                uncompensated_polygons: uncompensated,
            });
        }
    }

    updates
}

/// True when `region_id` is the host's modifier-footprint staging marker.
#[must_use]
pub fn is_modifier_footprint_region(region_id: RegionId) -> bool {
    region_id == MODIFIER_FOOTPRINT_REGION_ID
}
