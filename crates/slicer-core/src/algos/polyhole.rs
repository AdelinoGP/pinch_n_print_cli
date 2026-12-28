// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/PrintObject.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Hole-to-polyhole slice-transform kernel.
//!
//! Pure, ungated kernel shared by the `com.core.polyhole` core WASM module and
//! native/integrated transports. It compiles for `wasm32-unknown-unknown`
//! without the `host-algos` feature.
//!
//! Canonical reference: `create_polyholes` and
//! `PrintObject::_transform_hole_to_polyholes` (`PrintObject.cpp`). The pass
//! runs whole-print across layers:
//!
//! 1. Collect near-circular, convex, clockwise holes with more than 8 points
//!    per enabled region. A hole qualifies when both its vertex radii and its
//!    edge-midpoint radii stay within `2 * max_variation` of each other, where
//!    `max_variation` is `max(SCALED_EPSILON, threshold)` against the hole's
//!    mean radius.
//! 2. Group holes across contiguous layers by `(filament, center, radius)`
//!    while breaking on the first Z gap.
//! 3. Replace groups spanning at least 2 layers (plus the lone layer-0 rescue
//!    that preserves the first-layer EFC footprint) with a circumscribing
//!    regular polygon (`create_polyholes`), optionally interleaved across 5
//!    rotations when twisting is enabled.
//! 4. Apply the same replacement to matching holes inside
//!    `uncompensated_polygons` when a region carries that reference footprint.
//!
//! Coordinates are the workspace integer grid (`1 unit = 100 nm`,
//! `slicer_ir::UNITS_PER_MM`). `nozzle_diameter` passed to [`create_polyholes`]
//! is in the same coordinate units as `radius`.

use std::f64::consts::PI;

use slicer_ir::polygon_measure::signed_area_units2_i128;
use slicer_ir::{ExPolygon, Point2, Polygon, RegionKey, UNITS_PER_MM};

/// Canonical `EPSILON` (mm) used by the contiguous-layer Z-gap check.
const EPSILON_MM: f64 = 1e-4;
/// Canonical `SCALED_EPSILON` expressed in workspace units.
const SCALED_EPSILON_UNITS: f64 = 1.0;
/// Canonical `hole_to_polyhole_threshold` default in millimetres.
pub const DEFAULT_THRESHOLD_MM: f64 = 0.01;
/// Canonical `hole_to_polyhole_max_edges` default.
pub const DEFAULT_MAX_EDGES: i64 = 50;
/// Canonical single-nozzle fallback diameter in millimetres.
pub const DEFAULT_NOZZLE_DIAMETER_MM: f64 = 0.4;

/// `hole_to_polyhole_threshold` value with its `float_or_percent` unit bit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PolyholeThreshold {
    /// Absolute millimetres, or percentage magnitude when [`Self::is_percent`].
    pub value: f64,
    /// True when [`Self::value`] is a percent of the hole's mean radius.
    pub is_percent: bool,
}

impl Default for PolyholeThreshold {
    fn default() -> Self {
        Self {
            value: DEFAULT_THRESHOLD_MM,
            is_percent: false,
        }
    }
}

/// Scalar parameters of `PrintObject::_transform_hole_to_polyholes` for one
/// region.
#[derive(Debug, Clone, PartialEq)]
pub struct PolyholeParams {
    /// Per-region `hole_to_polyhole` enable gate.
    pub enabled: bool,
    /// `hole_to_polyhole_threshold` and its percent flag.
    pub threshold: PolyholeThreshold,
    /// `hole_to_polyhole_twisted` 5-rotation interleave.
    pub twisted: bool,
    /// `hole_to_polyhole_max_edges` upper edge-count cap.
    pub max_edges: i64,
    /// Nozzle diameter in millimetres (single-nozzle lookup).
    pub nozzle_diameter_mm: f64,
    /// `outer_wall_filament_id` grouping key (single-extruder `0` fallback).
    pub filament_id: i32,
}

impl Default for PolyholeParams {
    fn default() -> Self {
        Self {
            enabled: false,
            threshold: PolyholeThreshold::default(),
            twisted: true,
            max_edges: DEFAULT_MAX_EDGES,
            nozzle_diameter_mm: DEFAULT_NOZZLE_DIAMETER_MM,
            filament_id: 0,
        }
    }
}

/// One sliced region of one object on one layer, as seen by the kernel.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PolyholeRegion {
    /// Exact region identity (layer, object, region and ordered variant chain).
    pub key: RegionKey,
    /// Committed printable region polygons in IR coordinates.
    pub polygons: Vec<ExPolygon>,
    /// Optional un-EFC reference footprint mirrored from `layer->lslices`.
    pub uncompensated_polygons: Option<Vec<ExPolygon>>,
    /// Region-scoped polyhole parameters.
    pub params: PolyholeParams,
}

/// One layer of a single object's slice stack.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PolyholeLayer {
    /// Global layer index this layer was sliced from.
    pub global_layer_index: u32,
    /// Layer print-top Z in millimetres (canonical `Layer::print_z`).
    pub print_z_mm: f64,
    /// Layer band height in millimetres (canonical `Layer::height`).
    pub height_mm: f64,
    /// Regions on this layer, in canonical region ordering.
    pub regions: Vec<PolyholeRegion>,
}

/// One changed region emitted by [`transform_holes_to_polyholes`].
#[derive(Debug, Clone, PartialEq)]
pub struct PolyholeUpdate {
    /// Exact region identity the new polygons belong to.
    pub key: RegionKey,
    /// Replacement printable polygons.
    pub polygons: Vec<ExPolygon>,
    /// Replacement reference footprint when the input carried one and it
    /// changed (`None` means do not emit `set_uncompensated_polygons`).
    pub uncompensated_polygons: Option<Vec<ExPolygon>>,
}

/// Build the regular circumscribing polyhole(s) for one circle.
///
/// Mirrors canonical `create_polyholes(center, radius, nozzle_diameter,
/// multiple, max_edges)` in `PrintObject.cpp`. `radius` and `nozzle_diameter`
/// are in workspace coordinate units (`1 unit = 100 nm`); the edge-count
/// formula converts both to millimetres before applying
/// `round(4.0 * radius_mm * 0.4 / nozzle_diameter_mm)`.
///
/// When `multiple` is true, five polygons are produced at successive
/// rotations and interleaved into the canonical slot order (the `i_poly` →
/// slot map is `[0, 3, 1, 4, 2]`). Every polygon is wound clockwise (hole
/// orientation).
#[must_use]
pub fn create_polyholes(
    center: Point2,
    radius: f64,
    nozzle_diameter: f64,
    multiple: bool,
    max_edges: i64,
) -> Vec<Polygon> {
    let radius_mm = radius / UNITS_PER_MM;
    let nozzle_mm = nozzle_diameter / UNITS_PER_MM;
    let rounded_edges = if nozzle_mm > 0.0 && nozzle_mm.is_finite() {
        (4.0 * radius_mm * 0.4 / nozzle_mm).round() as i64
    } else {
        3
    };
    let nb_edges = max_edges.min(rounded_edges.max(3)).max(3) as usize;
    let nb_poly = if multiple { 5 } else { 1 };
    let rotation = if multiple {
        2.0 * PI / (nb_edges as f64 * nb_poly as f64)
    } else {
        0.0
    };
    let new_radius = radius / (PI / nb_edges as f64).cos();

    let mut list = vec![Polygon::default(); nb_poly];
    for i_poly in 0..nb_poly {
        let slot = if i_poly % 2 == 0 {
            i_poly / 2
        } else {
            nb_poly.div_ceil(2) + i_poly / 2
        };
        let mut points = Vec::with_capacity(nb_edges);
        for i_edge in 0..nb_edges {
            let angle = rotation * i_poly as f64 + 2.0 * PI * i_edge as f64 / nb_edges as f64;
            let x = (center.x as f64 + new_radius * angle.cos()).round() as i64;
            let y = (center.y as f64 + new_radius * angle.sin()).round() as i64;
            points.push(Point2 { x, y });
        }
        let mut polygon = Polygon { points };
        if signed_area_units2_i128(&polygon.points) > 0 {
            polygon.points.reverse();
        }
        list[slot] = polygon;
    }
    list
}

/// Apply canonical hole-to-polyhole conversion across one or more objects'
/// layer stacks.
///
/// `layers` must be ordered bottom-to-top by `global_layer_index` and contain
/// only one object's regions (callers group by object before invoking).
/// Returns one update per region whose printable polygons or reference
/// footprint changed; regions are left untouched and omitted otherwise.
#[must_use]
pub fn transform_holes_to_polyholes(layers: &[PolyholeLayer]) -> Vec<PolyholeUpdate> {
    if layers.is_empty() {
        return Vec::new();
    }

    let mut working: Vec<Vec<PolyholeRegion>> =
        layers.iter().map(|layer| layer.regions.clone()).collect();
    let candidates: Vec<Vec<Candidate>> = layers.iter().map(collect_candidates).collect();

    let mut consumed: Vec<Vec<bool>> = candidates
        .iter()
        .map(|layer_candidates| vec![false; layer_candidates.len()])
        .collect();
    let mut groups: Vec<(Candidate, Vec<(usize, usize)>)> = Vec::new();

    for layer_pos in 0..layers.len() {
        for hole_idx in 0..candidates[layer_pos].len() {
            if consumed[layer_pos][hole_idx] {
                continue;
            }
            consumed[layer_pos][hole_idx] = true;
            let id = candidates[layer_pos][hole_idx].clone();
            let mut group = vec![(layer_pos, hole_idx)];
            let mut max_z = layers[layer_pos].print_z_mm;
            for search_layer in (layer_pos + 1)..layers.len() {
                let next = &layers[search_layer];
                if next.print_z_mm - next.height_mm - max_z > EPSILON_MM {
                    break;
                }
                for search_hole in 0..candidates[search_layer].len() {
                    if consumed[search_layer][search_hole] {
                        continue;
                    }
                    let search = &candidates[search_layer][search_hole];
                    if search.filament_id == id.filament_id
                        && point_distance(search.center, id.center) < id.max_variation
                        && (id.diameter_max - search.diameter_max).abs() < id.max_variation
                    {
                        max_z = next.print_z_mm;
                        group.push((search_layer, search_hole));
                        consumed[search_layer][search_hole] = true;
                        break;
                    }
                }
            }
            let lone_first_layer = group.len() == 1 && id.global_layer_index == 0;
            if group.len() >= 2 || lone_first_layer {
                groups.push((id, group));
            }
        }
    }

    for (id, group) in groups {
        let polyholes = create_polyholes(
            id.center,
            id.diameter_max,
            id.nozzle_diameter_units,
            id.twisted,
            id.max_edges,
        );
        if polyholes.is_empty() {
            continue;
        }
        for (layer_pos, candidate_idx) in group {
            let candidate = candidates[layer_pos][candidate_idx].clone();
            let polyhole = &polyholes[candidate.global_layer_index as usize % polyholes.len()];
            let region = &mut working[layer_pos][candidate.region_index];
            let Some(expolygon) = region.polygons.get(candidate.expolygon_index) else {
                continue;
            };
            let Some(original_hole) = expolygon.holes.get(candidate.hole_index) else {
                continue;
            };
            let original_points = original_hole.points.clone();
            if let Some(uncompensated) = region.uncompensated_polygons.as_mut() {
                for clone in uncompensated.iter_mut() {
                    for hole in clone.holes.iter_mut() {
                        if hole.points == original_points {
                            hole.points = polyhole.points.clone();
                        }
                    }
                }
            }
            if let Some(expolygon) = region.polygons.get_mut(candidate.expolygon_index) {
                if let Some(hole) = expolygon.holes.get_mut(candidate.hole_index) {
                    hole.points = polyhole.points.clone();
                }
            }
        }
    }

    let mut updates = Vec::new();
    for (layer_idx, layer) in layers.iter().enumerate() {
        for (region_idx, region) in layer.regions.iter().enumerate() {
            let work = &working[layer_idx][region_idx];
            if work.polygons == region.polygons
                && work.uncompensated_polygons == region.uncompensated_polygons
            {
                continue;
            }
            updates.push(PolyholeUpdate {
                key: region.key.clone(),
                polygons: work.polygons.clone(),
                uncompensated_polygons: if work.uncompensated_polygons
                    != region.uncompensated_polygons
                {
                    work.uncompensated_polygons.clone()
                } else {
                    None
                },
            });
        }
    }
    updates
}

/// One detected near-circular hole candidate.
#[derive(Debug, Clone)]
struct Candidate {
    center: Point2,
    diameter_max: f64,
    filament_id: i32,
    max_variation: f64,
    twisted: bool,
    max_edges: i64,
    nozzle_diameter_units: f64,
    region_index: usize,
    expolygon_index: usize,
    hole_index: usize,
    global_layer_index: u32,
}

fn collect_candidates(layer: &PolyholeLayer) -> Vec<Candidate> {
    let mut out = Vec::new();
    for (region_index, region) in layer.regions.iter().enumerate() {
        let params = &region.params;
        if !params.enabled {
            continue;
        }
        let nozzle_diameter_units = params.nozzle_diameter_mm * UNITS_PER_MM;
        for (expolygon_index, expolygon) in region.polygons.iter().enumerate() {
            for (hole_index, hole) in expolygon.holes.iter().enumerate() {
                if hole.points.len() <= 8 || !is_convex_clockwise(&hole.points) {
                    continue;
                }
                let Some(center) = polygon_centroid(&hole.points) else {
                    continue;
                };
                let point_count = hole.points.len() as f64;
                let mut diameter_min = f64::INFINITY;
                let mut diameter_max = 0.0_f64;
                let mut diameter_sum = 0.0_f64;
                for point in &hole.points {
                    let dist = point_distance(*point, center);
                    diameter_min = diameter_min.min(dist);
                    diameter_max = diameter_max.max(dist);
                    diameter_sum += dist;
                }
                let mut diameter_line_min = f64::INFINITY;
                let mut diameter_line_max = 0.0_f64;
                for index in 0..hole.points.len() {
                    let a = hole.points[index];
                    let b = hole.points[(index + 1) % hole.points.len()];
                    // Canonical `(l.a + l.b) / 2` is integer point division.
                    let midpoint = Point2 {
                        x: (a.x + b.x) / 2,
                        y: (a.y + b.y) / 2,
                    };
                    let dist = point_distance(midpoint, center);
                    diameter_line_min = diameter_line_min.min(dist);
                    diameter_line_max = diameter_line_max.max(dist);
                }
                let mean_radius_mm = (diameter_sum / point_count) / UNITS_PER_MM;
                let threshold_mm = if params.threshold.is_percent {
                    params.threshold.value / 100.0 * mean_radius_mm
                } else {
                    params.threshold.value
                };
                let max_variation = (threshold_mm * UNITS_PER_MM).max(SCALED_EPSILON_UNITS);
                if diameter_max - diameter_min < max_variation * 2.0
                    && diameter_line_max - diameter_line_min < max_variation * 2.0
                {
                    out.push(Candidate {
                        center,
                        diameter_max,
                        filament_id: params.filament_id,
                        max_variation,
                        twisted: params.twisted,
                        max_edges: params.max_edges,
                        nozzle_diameter_units,
                        region_index,
                        expolygon_index,
                        hole_index,
                        global_layer_index: layer.global_layer_index,
                    });
                }
            }
        }
    }
    out
}

fn point_distance(a: Point2, b: Point2) -> f64 {
    let dx = (a.x - b.x) as f64;
    let dy = (a.y - b.y) as f64;
    dx.hypot(dy)
}

/// Canonical `Polygon::centroid()`: area-weighted centroid rounded to integer
/// coordinates.
fn polygon_centroid(points: &[Point2]) -> Option<Point2> {
    if points.len() < 3 {
        return None;
    }
    let mut area_sum = 0.0_f64;
    let mut cx = 0.0_f64;
    let mut cy = 0.0_f64;
    let mut p1 = points[points.len() - 1];
    for p2 in points.iter().copied() {
        let a = p1.x as f64 * p2.y as f64 - p2.x as f64 * p1.y as f64;
        area_sum += a;
        cx += (p1.x as f64 + p2.x as f64) * a;
        cy += (p1.y as f64 + p2.y as f64) * a;
        p1 = p2;
    }
    if area_sum == 0.0 {
        return None;
    }
    Some(Point2 {
        x: (cx / (3.0 * area_sum)).round() as i64,
        y: (cy / (3.0 * area_sum)).round() as i64,
    })
}

/// True when the clockwise hole ring is convex: every vertex is a right turn
/// (`cross <= 0`). Any left turn (`cross > 0`) is a reflex vertex, which is
/// what canonical's `convex_points(PI).empty()` guard rejects for a clockwise
/// hole.
fn is_convex_clockwise(points: &[Point2]) -> bool {
    if points.len() < 3 {
        return false;
    }
    // Slice-plane intersections can emit sub-unit duplicate/spike vertices
    // (measured 1-2 unit edges on layer-0 circles). Drop near-duplicate
    // vertices below a 10-unit (0.001 mm) noise floor before testing turns.
    const NOISE_EDGE_UNITS: f64 = 10.0;
    let mut clean: Vec<Point2> = Vec::with_capacity(points.len());
    for point in points {
        if let Some(last) = clean.last() {
            if point_distance(*last, *point) < NOISE_EDGE_UNITS {
                continue;
            }
        }
        clean.push(*point);
    }
    while clean.len() > 1 && point_distance(clean[clean.len() - 1], clean[0]) < NOISE_EDGE_UNITS {
        clean.pop();
    }
    let count = clean.len();
    if count < 3 {
        return false;
    }
    for index in 0..count {
        let previous = clean[(index + count - 1) % count];
        let current = clean[index];
        let next = clean[(index + 1) % count];
        let v1x = (current.x - previous.x) as f64;
        let v1y = (current.y - previous.y) as f64;
        let v2x = (next.x - current.x) as f64;
        let v2y = (next.y - current.y) as f64;
        let cross = v1x * v2y - v1y * v2x;
        let lengths = v1x.hypot(v1y) * v2x.hypot(v2y);
        // Circular holes carry sub-degree rounding noise and, on a jittered
        // hole sliced at the layer plane, small left turns up to ~2.7 degrees
        // (measured 0.0467 sin(theta) on a 32-gon with 0.05 mm peak-to-peak
        // radial jitter, which canonical `convex_points(PI)` accepts). Reject
        // only turns sharper than ~14.5 degrees (sin 0.25): a real reflex
        // vertex such as an L-shaped hole's 90-degree corner (sin 1.0) is
        // still rejected.
        if lengths > 0.0 && cross / lengths > 0.25 {
            return false;
        }
    }
    true
}
