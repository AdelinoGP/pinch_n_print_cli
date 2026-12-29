// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source paths:
//   src/libslic3r/PerimeterGenerator.cpp (`PerimeterGenerator::process_no_bridge`)
//   src/libslic3r/BridgeDetector.cpp (`BridgeDetector::initialize`,
//     `BridgeDetector::detect_angle`, `BridgeDetector::bridge_direction_candidates`,
//     `BridgeDetector::coverage`, `get_trapezoids3_half`)
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Counterbore hole bridging (`counterbore_hole_bridging`).
//!
//! Ports canonical `PerimeterGenerator::process_no_bridge` for the
//! `"partiallybridge"` (`chbBridges`) and `"sacrificiallayer"` (`chbFilled`)
//! modes, including the `BridgeDetector` subset (`detect_angle` + precise
//! `coverage`) that `process_no_bridge` uses to derive the bridgeable mask.
//!
//! The pass runs inside `PrePass::ShellClassification` immediately after
//! `classify_unsupported_bridges_in_slices` and before the shell passes,
//! `convert_small_sparse_islands`, `update_external_bridge_orientation` and
//! `gate_internal_bridge_sites`. It reads each region's committed `polygons`
//! and the previous layer's [`SliceIR::object_reference_footprint`] (canonical
//! `lower_layer->lslices`), authors its spans into `region.bridge_areas`
//! (setting `region.is_bridge` when non-empty), and applies canonical
//! `process_no_bridge`'s surface update: the removed unsupported spans are
//! carved from `region.polygons` so perimeters are generated on the remaining
//! supported ring instead of floating over the hole (walls land on the
//! bridge-span boundary like canonical). `region.infill_areas` stays the
//! pre-carve committed slice footprint for the shell prepass support reads.
//! Canonical's other-surface carve is applied as a subtraction from the new
//! bridge span so the net fill footprint matches.
//!
//! Canonical references (file + function only, never line numbers):
//! - `PerimeterGenerator.cpp` `PerimeterGenerator::process_no_bridge`
//! - `BridgeDetector.cpp` `BridgeDetector::initialize`,
//!   `BridgeDetector::detect_angle`, `BridgeDetector::coverage`
//! - `PrintConfig.cpp` `PrintConfigDef::init_fff_params` (`counterbore_hole_bridging`)
//! - `libslic3r.h` `BRIDGE_INFILL_MARGIN` (1.0 mm)

use std::collections::HashMap;

use clipper2_rust::core::{point_in_polygon, PointInPolygonResult};
use clipper2_rust::Point64;
use slicer_ir::{
    ConfigValue, ExPolygon, ObjectId, Point2, Polygon, RegionKey, RegionMapIR, SliceIR,
    SlicedRegion, UNITS_PER_MM,
};

use crate::flow::line_width_to_spacing;
use crate::polygon_ops::{
    clip_polylines, difference, expolygons_simplify, intersection, offset2_ex,
    offset_with_miter_limit, opening_ex, union_ex, OffsetJoinType,
};

use super::prepass_slice::resolve_external_perimeter_width_mm;

/// Config key for the counterbore bridging mode.
pub const COUNTERBORE_HOLE_BRIDGING_KEY: &str = "counterbore_hole_bridging";

/// Canonical `BRIDGE_INFILL_MARGIN` (`libslic3r.h`), in millimetres.
const BRIDGE_INFILL_MARGIN_MM: f64 = 1.0;

/// Canonical `DefaultMiterLimit` (`ClipperUtils.hpp`).
const ORCA_MITER_LIMIT: f64 = 3.0;

/// Canonical `SCALED_EPSILON` / safety offset in workspace millimetres. Matches
/// `classify_unsupported_bridge_areas`'s `ApplySafetyOffset::Yes` convention.
const SAFETY_OFFSET_MM: f64 = 0.0001;

/// Default extrusion width (mm) when neither `outer_wall_line_width` nor the
/// typed `line_width` carries a positive value.
const DEFAULT_LINE_WIDTH_MM: f32 = 0.4;

/// Canonical `counterbore_hole_bridging` enum (`PrintConfig.hpp`
/// `CounterboreHoleBridgingOption`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CounterboreHoleBridging {
    /// `chbNone` — disabled (canonical default).
    #[default]
    None,
    /// `chbBridges` — partial, mask-based bridge spans leaving the hole open.
    PartiallyBridge,
    /// `chbFilled` — full sacrificial bridge layer across unsupported holes.
    SacrificialLayer,
}

impl CounterboreHoleBridging {
    /// Canonical enum spellings in canonical order.
    pub const CONFIG_VALUES: &'static [&'static str] =
        &["none", "partiallybridge", "sacrificiallayer"];

    /// Parse the canonical spelling. Unknown spellings fall back to
    /// [`Self::None`] with zero mutation (the prepass helper contract).
    #[must_use]
    pub fn parse(value: &str) -> Self {
        match value.trim() {
            "partiallybridge" => Self::PartiallyBridge,
            "sacrificiallayer" => Self::SacrificialLayer,
            _ => Self::None,
        }
    }
}

/// Whole-print counterbore hole bridging pass over committed slices.
///
/// Mirrors [`super::prepass_slice::classify_unsupported_bridges_in_slices`]:
/// per-layer inputs are snapshotted before any write, then each region is
/// processed against the previous layer's reference footprint
/// ([`SliceIR::object_reference_footprint`]).
pub fn classify_counterbore_bridges_in_slices(
    slices: &mut [SliceIR],
    region_map: Option<&RegionMapIR>,
) {
    use rayon::prelude::*;

    let mut footprint_by_layer: Vec<HashMap<ObjectId, Vec<ExPolygon>>> =
        Vec::with_capacity(slices.len());
    for slice in slices.iter() {
        let mut footprint: HashMap<ObjectId, Vec<ExPolygon>> = HashMap::new();
        for region in &slice.regions {
            footprint
                .entry(region.object_id.clone())
                .or_insert_with(|| slice.object_reference_footprint(&region.object_id));
        }
        footprint_by_layer.push(footprint);
    }

    slices.par_iter_mut().enumerate().for_each(|(i, slice)| {
        let global_layer_index = slice.global_layer_index;
        let previous = i.checked_sub(1).map(|prev| &footprint_by_layer[prev]);
        for region in &mut slice.regions {
            let Some(region_map) = region_map else {
                continue;
            };
            let key = RegionKey {
                global_layer_index,
                object_id: region.object_id.clone(),
                region_id: region.region_id,
                variant_chain: region.variant_chain.clone(),
            };
            if !region_map.entries.contains_key(&key) {
                continue;
            }
            let config = region_map.config_for(&key);
            let mode = match config.extensions.get(COUNTERBORE_HOLE_BRIDGING_KEY) {
                Some(ConfigValue::String(text)) => CounterboreHoleBridging::parse(text),
                _ => CounterboreHoleBridging::None,
            };
            if mode == CounterboreHoleBridging::None {
                continue;
            }
            let Some(lower) = previous
                .and_then(|map| map.get(&region.object_id))
                .map(Vec::as_slice)
            else {
                continue;
            };
            if lower.is_empty() || region.polygons.is_empty() {
                continue;
            }
            let ext_width_mm = resolve_external_perimeter_width_mm(config);
            let perimeter_spacing_mm =
                resolve_perimeter_spacing_mm(config, region.effective_layer_height);
            apply_counterbore_to_region(region, lower, mode, perimeter_spacing_mm, ext_width_mm);
        }
    });

    // Canonical `PrintObject::detect_surfaces_type`'s `chbFilled` slice-union
    // treatment: a `sacrificiallayer` region's authored fill is solid support
    // for the layer above (`layerm_slices_surfaces = union_ex(slices,
    // fill_surfaces)`). The unsupported-bottom classifier at the top of
    // `PrePass::ShellClassification` runs before this pass on the raw slice
    // footprints, so a layer above a filled hole may still carry a bridge
    // claim inside that fill; drop it now that the fill exists.
    if let Some(region_map) = region_map {
        for lower_index in 0..slices.len().saturating_sub(1) {
            let (below, rest) = slices.split_at_mut(lower_index + 1);
            let lower_slice = &below[lower_index];
            let upper_slice = &mut rest[0];
            let mut fills: HashMap<ObjectId, Vec<ExPolygon>> = HashMap::new();
            for region in &lower_slice.regions {
                if region.bridge_areas.is_empty() {
                    continue;
                }
                let key = RegionKey {
                    global_layer_index: lower_slice.global_layer_index,
                    object_id: region.object_id.clone(),
                    region_id: region.region_id,
                    variant_chain: region.variant_chain.clone(),
                };
                if !region_map.entries.contains_key(&key) {
                    continue;
                }
                let config = region_map.config_for(&key);
                let filled = matches!(
                    config.extensions.get(COUNTERBORE_HOLE_BRIDGING_KEY),
                    Some(ConfigValue::String(text))
                        if CounterboreHoleBridging::parse(text)
                            == CounterboreHoleBridging::SacrificialLayer
                );
                if filled {
                    fills
                        .entry(region.object_id.clone())
                        .or_default()
                        .extend(region.bridge_areas.iter().cloned());
                }
            }
            if fills.is_empty() {
                continue;
            }
            let fills: HashMap<ObjectId, Vec<ExPolygon>> = fills
                .into_iter()
                .map(|(object_id, polygons)| (object_id, union_ex(&polygons)))
                .collect();
            for region in &mut upper_slice.regions {
                let Some(fill) = fills.get(&region.object_id) else {
                    continue;
                };
                if region.bridge_areas.is_empty() {
                    continue;
                }
                region.bridge_areas = difference(&region.bridge_areas, fill);
                region.is_bridge = !region.bridge_areas.is_empty();
            }
        }
    }
}

/// Resolve canonical `PerimeterGenerator::perimeter_spacing` (the internal
/// perimeter flow spacing) from the region config.
fn resolve_perimeter_spacing_mm(config: &slicer_ir::ResolvedConfig, layer_height: f32) -> f32 {
    let ext_width = resolve_external_perimeter_width_mm(config);
    let nozzle = read_extension_float(config, "nozzle_diameter")
        .filter(|value| *value > 0.0)
        .unwrap_or(DEFAULT_LINE_WIDTH_MM as f64) as f32;
    let inner_width =
        resolve_extension_width_mm(config, "inner_wall_line_width", nozzle).unwrap_or(ext_width);
    let layer_height = if layer_height.is_finite() && layer_height > 0.0 {
        layer_height
    } else {
        0.2
    };
    line_width_to_spacing(inner_width, layer_height).unwrap_or(inner_width)
}

fn read_extension_float(config: &slicer_ir::ResolvedConfig, key: &str) -> Option<f64> {
    match config.extensions.get(key)? {
        ConfigValue::Float(value) => Some(*value),
        ConfigValue::Int(value) => Some(*value as f64),
        ConfigValue::FloatOrPercent {
            value,
            is_percent: false,
        } => Some(*value),
        ConfigValue::String(text) => text.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn resolve_extension_width_mm(
    config: &slicer_ir::ResolvedConfig,
    key: &str,
    base_mm: f32,
) -> Option<f32> {
    match config.extensions.get(key)? {
        ConfigValue::Float(value) if *value > 0.0 => Some(*value as f32),
        ConfigValue::Int(value) if *value > 0 => Some(*value as f32),
        ConfigValue::FloatOrPercent {
            value,
            is_percent: false,
        } if *value > 0.0 => Some(*value as f32),
        ConfigValue::FloatOrPercent {
            value,
            is_percent: true,
        } if *value > 0.0 && base_mm > 0.0 => Some((*value / 100.0 * f64::from(base_mm)) as f32),
        _ => None,
    }
}

// ============================================================================
// Geometry helpers
// ============================================================================

fn offset_miter(polys: &[ExPolygon], delta_mm: f64) -> Vec<ExPolygon> {
    offset_with_miter_limit(
        polys,
        delta_mm as f32,
        OffsetJoinType::Miter,
        ORCA_MITER_LIMIT as f32,
        0.0,
    )
}

fn diff_ex_safety(subject: &[ExPolygon], clip: &[ExPolygon]) -> Vec<ExPolygon> {
    let grown = offset_miter(clip, SAFETY_OFFSET_MM);
    difference(subject, &grown)
}

fn intersection_ex_safety(a: &[ExPolygon], b: &[ExPolygon]) -> Vec<ExPolygon> {
    let grown = offset_miter(b, SAFETY_OFFSET_MM);
    intersection(a, &grown)
}

fn opening_miter(polys: &[ExPolygon], delta_mm: f64) -> Vec<ExPolygon> {
    opening_ex(polys, delta_mm, OffsetJoinType::Miter, ORCA_MITER_LIMIT)
}

fn simplify_expolygon(poly: &ExPolygon, tolerance_units: f64) -> Vec<ExPolygon> {
    let simplified = expolygons_simplify(std::slice::from_ref(poly), tolerance_units);
    union_ex(&simplified)
}

fn simplify_polygon_clean(poly: &Polygon, tolerance_units: f64) -> Vec<Polygon> {
    let simplified = expolygons_simplify(
        &[ExPolygon {
            contour: poly.clone(),
            holes: Vec::new(),
        }],
        tolerance_units,
    );
    union_ex(&simplified)
        .into_iter()
        .map(|expoly| expoly.contour)
        .collect()
}

fn ring_ccw_orientation(poly: &Polygon) -> bool {
    let pts = &poly.points;
    if pts.len() < 3 {
        return true;
    }
    let mut sum = 0.0_f64;
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        sum += (a.x as f64) * (b.y as f64) - (b.x as f64) * (a.y as f64);
    }
    sum >= 0.0
}

/// Canonical `Polygon::concave_points().size() == 0` test (default angle
/// threshold 0: cross product of adjacent edge vectors strictly concave).
fn is_convex_contour(poly: &Polygon) -> bool {
    let pts = &poly.points;
    if pts.len() < 3 {
        return true;
    }
    let ccw = ring_ccw_orientation(poly);
    for i in 0..pts.len() {
        let prev = pts[(i + pts.len() - 1) % pts.len()];
        let cur = pts[i];
        let next = pts[(i + 1) % pts.len()];
        let v1x = (cur.x - prev.x) as f64;
        let v1y = (cur.y - prev.y) as f64;
        let v2x = (next.x - cur.x) as f64;
        let v2y = (next.y - cur.y) as f64;
        let cross = v1x * v2y - v1y * v2x;
        let concave = if ccw { cross < 0.0 } else { cross > 0.0 };
        if concave {
            return false;
        }
    }
    true
}

fn rotate_point(p: Point2, cos_a: f64, sin_a: f64) -> Point2 {
    let x = p.x as f64;
    let y = p.y as f64;
    Point2 {
        x: (cos_a * x - sin_a * y).round() as i64,
        y: (cos_a * y + sin_a * x).round() as i64,
    }
}

fn rotate_polygon(poly: &Polygon, cos_a: f64, sin_a: f64) -> Polygon {
    Polygon {
        points: poly
            .points
            .iter()
            .map(|p| rotate_point(*p, cos_a, sin_a))
            .collect(),
    }
}

fn rotate_expolygon(expoly: &ExPolygon, cos_a: f64, sin_a: f64) -> ExPolygon {
    ExPolygon {
        contour: rotate_polygon(&expoly.contour, cos_a, sin_a),
        holes: expoly
            .holes
            .iter()
            .map(|hole| rotate_polygon(hole, cos_a, sin_a))
            .collect(),
    }
}

fn rotate_expolygons(polys: &[ExPolygon], cos_a: f64, sin_a: f64) -> Vec<ExPolygon> {
    polys
        .iter()
        .map(|p| rotate_expolygon(p, cos_a, sin_a))
        .collect()
}

fn point_in_ring_inclusive(ring: &Polygon, point: Point2) -> bool {
    let path: Vec<Point64> = ring
        .points
        .iter()
        .map(|p| Point64 { x: p.x, y: p.y })
        .collect();
    matches!(
        point_in_polygon(
            Point64 {
                x: point.x,
                y: point.y
            },
            &path
        ),
        PointInPolygonResult::IsInside | PointInPolygonResult::IsOn
    )
}

/// Canonical `ExPolygon::contains(point, border_result = true)`.
fn expolygon_contains_point(expoly: &ExPolygon, point: Point2) -> bool {
    if !point_in_ring_inclusive(&expoly.contour, point) {
        return false;
    }
    for hole in &expoly.holes {
        let path: Vec<Point64> = hole
            .points
            .iter()
            .map(|p| Point64 { x: p.x, y: p.y })
            .collect();
        if matches!(
            point_in_polygon(
                Point64 {
                    x: point.x,
                    y: point.y,
                },
                &path,
            ),
            PointInPolygonResult::IsInside
        ) {
            return false;
        }
    }
    true
}

fn expolygons_contain(polys: &[ExPolygon], point: Point2) -> bool {
    polys.iter().any(|p| expolygon_contains_point(p, point))
}

// ============================================================================
// BridgeDetector subset
// ============================================================================

#[derive(Debug, Clone, Copy)]
struct BridgeCandidate {
    angle: f64,
    coverage: f64,
    max_length: f64,
    anchored_percent: f64,
}

impl BridgeCandidate {
    fn new(angle: f64) -> Self {
        Self {
            angle,
            coverage: 0.0,
            max_length: 0.0,
            anchored_percent: 0.0,
        }
    }
}

struct BridgeDetector {
    expolygons: Vec<ExPolygon>,
    spacing_units: i64,
    spacing_mm: f64,
    resolution: f64,
    angle: f64,
    edges: Vec<Vec<Point2>>,
    anchor_regions: Vec<ExPolygon>,
}

impl BridgeDetector {
    fn new(expolygons: Vec<ExPolygon>, lower_slices: &[ExPolygon], spacing_units: i64) -> Self {
        let spacing_units = spacing_units.max(1);
        let spacing_mm = spacing_units as f64 / UNITS_PER_MM;
        let grown = offset_miter(&expolygons, spacing_mm);

        // Canonical `intersection_pl(to_polylines(grown), lower_contours)`.
        let grown_rings: Vec<Vec<Point2>> = grown
            .iter()
            .flat_map(|expoly| {
                std::iter::once(&expoly.contour)
                    .chain(expoly.holes.iter())
                    .filter(|ring| ring.points.len() >= 2)
                    .map(|ring| {
                        let mut pts = ring.points.clone();
                        pts.push(pts[0]);
                        pts
                    })
            })
            .collect();
        let edges = if lower_slices.is_empty() {
            Vec::new()
        } else {
            clip_polylines(&grown_rings, lower_slices)
        };

        let grown_lower = offset_miter(lower_slices, SAFETY_OFFSET_MM);
        let anchor_regions = intersection(&grown, &grown_lower);

        Self {
            expolygons,
            spacing_units,
            spacing_mm,
            resolution: std::f64::consts::PI / 36.0,
            angle: -1.0,
            edges,
            anchor_regions,
        }
    }

    fn direction_candidates(&self) -> Vec<f64> {
        // Canonical `Line::direction` (`Line.cpp`) normalizes every candidate
        // angle into [0, PI): an atan2 of PI collapses to 0 and a negative
        // atan2 adds PI. Without this normalization contour/support edge
        // directions enter as negative angles that sort ahead of 0, flipping
        // the equal-coverage tie-break from canonical 0 (horizontal bridge
        // spans) to -PI/2 (rotated 90 degrees).
        let line_direction = |dx: f64, dy: f64| -> f64 {
            let angle = dy.atan2(dx);
            if (angle - std::f64::consts::PI).abs() < 1.0e-4 {
                0.0
            } else if angle < 0.0 {
                angle + std::f64::consts::PI
            } else {
                angle
            }
        };
        let mut angles: Vec<f64> = Vec::new();
        let steps = (std::f64::consts::PI / self.resolution).floor() as i32;
        for i in 0..=steps {
            angles.push(f64::from(i) * self.resolution);
        }
        for expoly in &self.expolygons {
            for ring in std::iter::once(&expoly.contour).chain(expoly.holes.iter()) {
                for pair in ring.points.windows(2).chain(std::iter::once(
                    &[ring.points[ring.points.len() - 1], ring.points[0]][..],
                )) {
                    let dx = (pair[1].x - pair[0].x) as f64;
                    let dy = (pair[1].y - pair[0].y) as f64;
                    if dx != 0.0 || dy != 0.0 {
                        angles.push(line_direction(dx, dy));
                    }
                }
            }
        }
        for edge in &self.edges {
            if let (Some(first), Some(last)) = (edge.first(), edge.last()) {
                if first != last {
                    let dx = (last.x - first.x) as f64;
                    let dy = (last.y - first.y) as f64;
                    angles.push(line_direction(dx, dy));
                }
            }
        }
        angles.sort_by(|a, b| a.total_cmp(b));
        let min_resolution = std::f64::consts::PI / 180.0;
        let mut deduped: Vec<f64> = Vec::with_capacity(angles.len());
        for angle in angles {
            if let Some(&prev) = deduped.last() {
                if directions_parallel(angle, prev, min_resolution) {
                    continue;
                }
            }
            deduped.push(angle);
        }
        if let (Some(&first), Some(&last)) = (deduped.first(), deduped.last()) {
            if deduped.len() > 1 && directions_parallel(first, last, min_resolution) {
                deduped.pop();
            }
        }
        deduped
    }

    fn detect_angle(&mut self, bridge_direction_override: f64) -> bool {
        if self.edges.is_empty() || self.anchor_regions.is_empty() {
            return false;
        }
        let mut candidates: Vec<BridgeCandidate> = if bridge_direction_override == 0.0 {
            self.direction_candidates()
                .into_iter()
                .map(BridgeCandidate::new)
                .collect()
        } else {
            vec![BridgeCandidate::new(bridge_direction_override)]
        };

        let clip_area = offset_miter(&self.expolygons, 0.5 * self.spacing_mm);
        let mut have_coverage = false;

        for candidate in &mut candidates {
            let angle = candidate.angle;
            let (min_x, min_y, max_x, max_y) =
                extents_rotated_contours(&self.anchor_regions, -angle);
            let s = angle.sin();
            let c = angle.cos();
            let mut lines: Vec<Vec<Point2>> = Vec::new();
            let mut y = min_y;
            while y <= max_y {
                lines.push(vec![
                    Point2 {
                        x: (c * min_x as f64 - s * y as f64).round() as i64,
                        y: (c * y as f64 + s * min_x as f64).round() as i64,
                    },
                    Point2 {
                        x: (c * max_x as f64 - s * y as f64).round() as i64,
                        y: (c * y as f64 + s * max_x as f64).round() as i64,
                    },
                ]);
                y += self.spacing_units;
            }

            let clipped = if clip_area.is_empty() {
                Vec::new()
            } else {
                clip_polylines(&lines, &clip_area)
            };
            let mut total_length = 0.0_f64;
            let mut max_length = 0.0_f64;
            let mut anchored_line_num = 0usize;
            let mut clipped_line_count = 0usize;
            for polyline in &clipped {
                if polyline.len() < 2 {
                    continue;
                }
                let start = polyline[0];
                let end = polyline[polyline.len() - 1];
                clipped_line_count += 1;
                if expolygons_contain(&self.anchor_regions, start)
                    && expolygons_contain(&self.anchor_regions, end)
                {
                    let len = ((end.x - start.x) as f64).hypot((end.y - start.y) as f64);
                    total_length += len;
                    if len > max_length {
                        max_length = len;
                    }
                    anchored_line_num += 1;
                }
            }
            if clipped_line_count > 0 && anchored_line_num > 0 {
                candidate.anchored_percent = anchored_line_num as f64 / clipped_line_count as f64;
            }
            if total_length == 0.0 {
                continue;
            }
            have_coverage = true;
            candidate.coverage = total_length;
            candidate.max_length = max_length;
        }

        if !have_coverage {
            return false;
        }

        // Sort by coverage descending; stable order keeps ties deterministic.
        candidates.sort_by(|a, b| b.coverage.total_cmp(&a.coverage));

        let mut i_best = 0usize;
        let mut i = 1usize;
        while i < candidates.len()
            && candidates[i_best].coverage - candidates[i].coverage < self.spacing_units as f64
        {
            if candidates[i].max_length < candidates[i_best].max_length {
                i_best = i;
            }
            i += 1;
        }

        self.angle = candidates[i_best].angle;
        if self.angle >= std::f64::consts::PI {
            self.angle -= std::f64::consts::PI;
        }
        true
    }

    fn coverage(&self, angle: Option<f64>, precise: bool) -> Vec<ExPolygon> {
        let angle = angle.unwrap_or(self.angle);
        if angle == -1.0 {
            return Vec::new();
        }
        let rotation = std::f64::consts::FRAC_PI_2 - angle;
        let cos_a = rotation.cos();
        let sin_a = rotation.sin();

        let anchors = rotate_expolygons(&self.anchor_regions, cos_a, sin_a);

        let mut covered: Vec<ExPolygon> = Vec::new();
        for expolygon in &self.expolygons {
            let rotated = rotate_expolygon(expolygon, cos_a, sin_a);
            for expoly in offset_miter(std::slice::from_ref(&rotated), 0.5 * self.spacing_mm) {
                let trapezoids = if precise {
                    get_trapezoids3_half(&expoly, self.spacing_units)
                } else {
                    get_trapezoids2(&expoly)
                };
                for mut trapezoid in trapezoids {
                    let mut n_supported;
                    if precise {
                        let intersects = intersection(std::slice::from_ref(&trapezoid), &anchors);
                        n_supported = intersects.len();
                        if n_supported >= 2 {
                            let mut min_y = i64::MAX;
                            let mut max_y = i64::MIN;
                            for poly_bound in &intersects {
                                if let Some(cy) = ring_center_y(&poly_bound.contour) {
                                    min_y = min_y.min(cy);
                                    max_y = max_y.max(cy);
                                }
                            }
                            let pts = &trapezoid.contour.points;
                            let mut min_x = pts.first().map_or(0, |p| p.x);
                            let mut max_x = min_x;
                            for p in pts {
                                min_x = min_x.min(p.x);
                                max_x = max_x.max(p.x);
                            }
                            let spacing_quarter = self.spacing_units / 4 + 1;
                            min_x -= spacing_quarter;
                            max_x += spacing_quarter;
                            let mid_x = (min_x + max_x) / 2;
                            for p in &mut trapezoid.contour.points {
                                if p.y < min_y {
                                    p.y = min_y;
                                }
                                if p.y > max_y {
                                    p.y = max_y;
                                }
                                if p.x > min_x && p.x < mid_x {
                                    p.x = min_x;
                                }
                                if p.x < max_x && p.x > mid_x {
                                    p.x = max_x;
                                }
                            }
                        }
                    } else {
                        // Non-precise path: count trapezoid edges whose
                        // intersection with the anchors is at least one spacing.
                        n_supported = 0;
                        let pts = &trapezoid.contour.points;
                        for i in 0..pts.len() {
                            let a = pts[i];
                            let b = pts[(i + 1) % pts.len()];
                            let clipped = clip_polylines(&[vec![a, b]], &anchors);
                            for segment in clipped {
                                if segment.len() >= 2 {
                                    let d = ((segment[segment.len() - 1].x - segment[0].x) as f64)
                                        .hypot(
                                            (segment[segment.len() - 1].y - segment[0].y) as f64,
                                        );
                                    if d >= self.spacing_units as f64 {
                                        n_supported += 1;
                                    }
                                }
                            }
                        }
                    }
                    if n_supported >= 2 {
                        covered.push(trapezoid);
                    }
                }
            }
        }
        let united = union_ex(&covered);
        rotate_expolygons(&united, cos_a, -sin_a)
    }
}

fn directions_parallel(angle1: f64, angle2: f64, max_diff: f64) -> bool {
    let diff = (angle1 - angle2).abs();
    let max_diff = max_diff + 1.0e-9;
    diff < max_diff || ((diff - std::f64::consts::PI).abs()) < max_diff
}

fn extents_rotated_contours(polys: &[ExPolygon], angle: f64) -> (i64, i64, i64, i64) {
    let s = angle.sin();
    let c = angle.cos();
    let mut min_x = i64::MAX;
    let mut min_y = i64::MAX;
    let mut max_x = i64::MIN;
    let mut max_y = i64::MIN;
    for expoly in polys {
        for p in &expoly.contour.points {
            let x = (c * p.x as f64 - s * p.y as f64).round() as i64;
            let y = (c * p.y as f64 + s * p.x as f64).round() as i64;
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
    }
    (min_x, min_y, max_x, max_y)
}

fn ring_center_y(ring: &Polygon) -> Option<i64> {
    let pts = &ring.points;
    if pts.is_empty() {
        return None;
    }
    let mut min_x = i64::MAX;
    let mut min_y = i64::MAX;
    let mut max_x = i64::MIN;
    let mut max_y = i64::MIN;
    for p in pts {
        min_x = min_x.min(p.x);
        min_y = min_y.min(p.y);
        max_x = max_x.max(p.x);
        max_y = max_y.max(p.y);
    }
    let _ = (min_x, max_x);
    Some(min_y / 2 + max_y / 2)
}

/// Canonical `get_trapezoids2`: split the expolygon at every vertex x
/// coordinate into vertical slabs (no inset).
fn get_trapezoids2(expoly: &ExPolygon) -> Vec<ExPolygon> {
    let mut xs: Vec<i64> = std::iter::once(&expoly.contour)
        .chain(expoly.holes.iter())
        .flat_map(|ring| ring.points.iter().map(|p| p.x))
        .collect();
    xs.sort_unstable();
    let Some(&min_y) = std::iter::once(&expoly.contour)
        .chain(expoly.holes.iter())
        .flat_map(|ring| ring.points.iter().map(|p| p.y))
        .collect::<Vec<_>>()
        .iter()
        .min()
    else {
        return Vec::new();
    };
    let max_y = *std::iter::once(&expoly.contour)
        .chain(expoly.holes.iter())
        .flat_map(|ring| ring.points.iter().map(|p| p.y))
        .collect::<Vec<_>>()
        .iter()
        .max()
        .unwrap();
    let mut out = Vec::new();
    for pair in xs.windows(2) {
        let x = pair[0];
        let next_x = pair[1];
        if x == next_x {
            continue;
        }
        let rect = ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2 { x, y: min_y },
                    Point2 {
                        x: next_x,
                        y: min_y,
                    },
                    Point2 {
                        x: next_x,
                        y: max_y,
                    },
                    Point2 { x, y: max_y },
                ],
            },
            holes: Vec::new(),
        };
        out.extend(intersection(
            std::slice::from_ref(&rect),
            std::slice::from_ref(expoly),
        ));
    }
    out
}

/// Canonical `get_trapezoids3_half`: cut vertical strips of `spacing` width
/// with a `spacing/4` inset at each vertical edge, then intersect each strip
/// with the expolygon.
fn get_trapezoids3_half(expoly: &ExPolygon, spacing: i64) -> Vec<ExPolygon> {
    let points: Vec<Point2> = std::iter::once(&expoly.contour)
        .chain(expoly.holes.iter())
        .flat_map(|ring| ring.points.iter().copied())
        .collect();
    if points.is_empty() {
        return Vec::new();
    }
    let min_y = points.iter().map(|p| p.y).min().unwrap_or(0);
    let max_y = points.iter().map(|p| p.y).max().unwrap_or(0);
    let min_x = points.iter().map(|p| p.x).min().unwrap_or(0);
    let max_x = points.iter().map(|p| p.x).max().unwrap_or(0);

    let mut xs: Vec<i64> = Vec::new();
    let mut x = min_x;
    while x < max_x - spacing / 2 {
        xs.push(x);
        x += spacing;
    }
    xs.push(max_x);

    let inset = spacing / 4;
    let mut out = Vec::new();
    for pair in xs.windows(2) {
        let x = pair[0];
        let next_x = pair[1];
        if x == next_x {
            continue;
        }
        let left = x + inset;
        let right = next_x - inset;
        if left >= right {
            continue;
        }
        let rect = ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2 { x: left, y: min_y },
                    Point2 { x: right, y: min_y },
                    Point2 { x: right, y: max_y },
                    Point2 { x: left, y: max_y },
                ],
            },
            holes: Vec::new(),
        };
        out.extend(intersection(
            std::slice::from_ref(&rect),
            std::slice::from_ref(expoly),
        ));
    }
    out
}

// ============================================================================
// Counterbore pass (canonical `PerimeterGenerator::process_no_bridge`)
// ============================================================================

/// Canonical `PerimeterGenerator::process_no_bridge`'s post-bridge surface
/// update: subtract the authored fill span from the perimeter surface with a
/// safety offset, then move "thin air" remainders (pieces with no overlap in
/// the supported remainder) into the fill — the C++
/// `last = diff_ex(last, unsupported_filtered, ApplySafetyOffset::Yes)` plus
/// `intersection_ex(support, last[i]).empty()` branch.
///
/// Returns `(remaining_surface, fill_polygons)`.
fn carve_surface_after_bridges(
    last: &[ExPolygon],
    spans: Vec<ExPolygon>,
    support: &[ExPolygon],
) -> (Vec<ExPolygon>, Vec<ExPolygon>) {
    let mut fill = spans;
    let rest = diff_ex_safety(last, &fill);
    let mut kept = Vec::with_capacity(rest.len());
    for poly in rest {
        if intersection(std::slice::from_ref(&poly), support).is_empty() {
            fill.push(poly);
        } else {
            kept.push(poly);
        }
    }
    (kept, fill)
}

/// Apply canonical `PerimeterGenerator::process_no_bridge` to one region.
///
/// `lower_slices` is the previous layer's object reference footprint
/// (canonical `lower_layer->lslices`). `mode` must not be
/// [`CounterboreHoleBridging::None`]; callers short-circuit that case.
///
/// Mirrors the C++ function's two outputs:
/// * `region.bridge_areas` / `region.is_bridge` receive the authored
///   sacrificial or partial bridge spans (`fill_surfaces->append(...)`). The
///   layer's ordinary unsupported-bottom bridge rim that lies inside the
///   carved surface is replaced by these spans, matching canonical's
///   `last = remaining` + typed-slice clipping to `fill_expolygons`.
/// * `region.polygons` becomes the carved perimeter surface (`all_surfaces`'
///   `last` after `process_no_bridge`): unsupported spans removed so perimeters
///   are generated on the remaining supported ring rather than floating over
///   the hole, with walls relocated to the bridge-span boundary exactly as
///   canonical does. `region.infill_areas` is deliberately left at the
///   pre-carve committed slice footprint for the shell prepass support reads.
pub fn apply_counterbore_to_region(
    region: &mut SlicedRegion,
    lower_slices: &[ExPolygon],
    mode: CounterboreHoleBridging,
    perimeter_spacing_mm: f32,
    ext_perimeter_width_mm: f32,
) {
    if mode == CounterboreHoleBridging::None
        || lower_slices.is_empty()
        || region.polygons.is_empty()
    {
        return;
    }
    let spacing_mm = if perimeter_spacing_mm.is_finite() && perimeter_spacing_mm > 0.0 {
        f64::from(perimeter_spacing_mm)
    } else {
        f64::from(DEFAULT_LINE_WIDTH_MM) * 0.85
    };
    let ext_width_mm = if ext_perimeter_width_mm.is_finite() && ext_perimeter_width_mm > 0.0 {
        f64::from(ext_perimeter_width_mm)
    } else {
        f64::from(DEFAULT_LINE_WIDTH_MM)
    };
    let spacing_units = (spacing_mm * UNITS_PER_MM).round().max(1.0) as i64;

    let surfaces = region.polygons.clone();
    let mut authored: Vec<ExPolygon> = Vec::new();
    let mut remaining_surfaces: Vec<ExPolygon> = Vec::new();
    let mut carved_regions: Vec<ExPolygon> = Vec::new();

    for surface_idx in 0..surfaces.len() {
        let surface = &surfaces[surface_idx];
        let last = vec![surface.clone()];
        let unsupported = diff_ex_safety(&last, lower_slices);
        if unsupported.is_empty() {
            remaining_surfaces.push(surface.clone());
            continue;
        }
        let mut unsupported_filtered = opening_miter(&unsupported, spacing_mm);
        if unsupported_filtered.is_empty() {
            remaining_surfaces.push(surface.clone());
            continue;
        }

        let support = diff_ex_safety(&last, &unsupported);
        if support.is_empty() {
            remaining_surfaces.push(surface.clone());
            continue;
        }
        let support_union = union_ex(&support);

        // Canonical builds one BridgeDetector per unsupported island with the
        // finer coverage resolution `perimeter_spacing / 4`.
        let detector_spacing = spacing_units / 4;
        let mut bridgeable: Vec<ExPolygon> = Vec::new();
        for island in &unsupported_filtered {
            let mut detector = BridgeDetector::new(
                vec![island.clone()],
                &support_union,
                detector_spacing.max(1),
            );
            if detector.detect_angle(0.0) {
                let coverage = detector.coverage(None, true);
                bridgeable.extend(union_ex(&coverage));
            }
        }

        // Canonical only bridges surfaces whose outer expolygon has holes; a
        // hole-free overhang is left to the normal bridge classifier.
        if bridgeable.is_empty() || surface.holes.is_empty() {
            remaining_surfaces.push(surface.clone());
            continue;
        }

        let bridge_anchor_offset = BRIDGE_INFILL_MARGIN_MM.min(spacing_mm).min(ext_width_mm);

        if mode == CounterboreHoleBridging::SacrificialLayer {
            // `chbFilled`: shrink to survive the strict bridge-candidate
            // filter, keep convex bridgeable islands inside `last ∪ bridgeable`.
            let mut filtered = offset_miter(&unsupported_filtered, -spacing_mm);
            let tolerance_units = spacing_units as f64;
            let mut keep = 0usize;
            while keep < filtered.len() {
                let poly_unsupp = &filtered[keep];
                let contour_simplified =
                    simplify_polygon_clean(&poly_unsupp.contour, tolerance_units);
                let mut poly_unsupp_bigger = poly_unsupp.clone();
                let contour_bigger = offset_miter(
                    &[ExPolygon {
                        contour: poly_unsupp.contour.clone(),
                        holes: Vec::new(),
                    }],
                    BRIDGE_INFILL_MARGIN_MM,
                );
                if contour_bigger.len() == 1 {
                    poly_unsupp_bigger.contour = contour_bigger[0].contour.clone();
                }

                let has_bridge =
                    !intersection(std::slice::from_ref(poly_unsupp), &bridgeable).is_empty();
                let grown_bridgeable =
                    offset_miter(&bridgeable, BRIDGE_INFILL_MARGIN_MM + spacing_mm / 2.0);
                let mut allowed = last.clone();
                allowed.extend(grown_bridgeable);
                let allowed = union_ex(&allowed);
                let outside_empty =
                    diff_ex_safety(std::slice::from_ref(&poly_unsupp_bigger), &allowed).is_empty();

                if contour_simplified.len() == 1
                    && contour_bigger.len() == 1
                    && contour_simplified.first().is_some_and(is_convex_contour)
                    && has_bridge
                    && outside_empty
                {
                    keep += 1;
                } else {
                    filtered.remove(keep);
                }
            }
            unsupported_filtered = offset_miter(&filtered, spacing_mm + bridge_anchor_offset);
            unsupported_filtered = intersection(&last, &unsupported_filtered);

            let hole_wall_width = ext_width_mm / 2.0;
            let mut spans: Vec<ExPolygon> = Vec::new();
            for mut expol in unsupported_filtered {
                let mut hole_idx = 0usize;
                while hole_idx < expol.holes.len() {
                    let hole_contour = expol.holes[hole_idx].clone();
                    let hole_area = ExPolygon {
                        contour: hole_contour.clone(),
                        holes: Vec::new(),
                    };
                    let grown_hole =
                        offset_miter(std::slice::from_ref(&hole_area), hole_wall_width);
                    let hole_wall_area =
                        diff_ex_safety(&grown_hole, std::slice::from_ref(&hole_area));
                    let hole_wall_area =
                        intersection_ex_safety(&hole_wall_area, std::slice::from_ref(&expol));
                    if !hole_wall_area.is_empty()
                        && intersection_ex_safety(&hole_wall_area, lower_slices).is_empty()
                    {
                        expol.holes.remove(hole_idx);
                    } else {
                        hole_idx += 1;
                    }
                }

                // Canonical re-carves every other surface that fell inside an
                // erased hole: `new_poly = offset2(other, -margin - spacing,
                // +spacing)` becomes a hole in `expol` and replaces the other
                // surface. This port keeps one flat surface list and subtracts
                // `new_poly` from the authored bridge span instead, yielding the
                // same net fill footprint (recorded in DEV-242).
                let mut carved_sources: Vec<ExPolygon> = Vec::new();
                for (other_idx, other) in surfaces.iter().enumerate() {
                    if other_idx == surface_idx {
                        continue;
                    }
                    if !intersection(std::slice::from_ref(&expol), std::slice::from_ref(other))
                        .is_empty()
                    {
                        carved_sources.extend(offset2_ex(
                            std::slice::from_ref(other),
                            -(BRIDGE_INFILL_MARGIN_MM + spacing_mm),
                            spacing_mm,
                            OffsetJoinType::Miter,
                            ORCA_MITER_LIMIT,
                        ));
                    }
                }
                if carved_sources.is_empty() {
                    spans.push(expol);
                } else {
                    let carved = union_ex(&carved_sources);
                    spans.extend(difference(std::slice::from_ref(&expol), &carved));
                }
            }
            let (rest, surface_spans) = carve_surface_after_bridges(&last, spans, &support_union);
            if surface_spans.is_empty() {
                remaining_surfaces.push(surface.clone());
            } else {
                // Replace the normal unsupported-bottom rim inside the carved
                // region with the sacrificial span (canonical `last` update).
                carved_regions.extend(difference(std::slice::from_ref(surface), &rest));
                authored.extend(surface_spans);
                remaining_surfaces.extend(rest);
            }
        } else {
            // `chbBridges`: partial counterbore bridging. Derive the
            // bridgeable span from simplified BridgeDetector coverage anchored
            // to the supported remainder, leaving the hole interior open.
            let remaining = diff_ex_safety(&last, &unsupported_filtered);
            let tolerance_units = spacing_units as f64;
            let mut bridgeable_filtered: Vec<ExPolygon> = Vec::new();
            for poly in &bridgeable {
                bridgeable_filtered.extend(simplify_expolygon(poly, tolerance_units));
            }
            let bridgeable_filtered = opening_miter(&bridgeable_filtered, ext_width_mm);

            let mut merged = offset_miter(&remaining, spacing_mm);
            merged.extend(bridgeable_filtered);
            let mut bridgeable_filtered = union_ex(&merged);
            bridgeable_filtered = offset_miter(&bridgeable_filtered, -spacing_mm);
            bridgeable_filtered = diff_ex_safety(&bridgeable_filtered, &remaining);
            bridgeable_filtered = opening_miter(&bridgeable_filtered, ext_width_mm / 2.0);
            bridgeable_filtered = offset_miter(&bridgeable_filtered, spacing_mm);
            let remaining_inset = offset_miter(&remaining, -bridge_anchor_offset);
            bridgeable_filtered = difference(&bridgeable_filtered, &remaining_inset);

            let anchor_band = intersection(
                &remaining,
                &offset_miter(&unsupported_filtered, bridge_anchor_offset),
            );
            let mut spans = bridgeable_filtered;
            spans.extend(anchor_band);
            let spans = union_ex(&spans);
            let spans = opening_miter(&spans, bridge_anchor_offset);
            if spans.is_empty() {
                remaining_surfaces.push(surface.clone());
            } else {
                // Canonical sets `last = remaining` once a partial span
                // survives, then subtracts the span itself; the whole opened
                // unsupported ring leaves the perimeter surface.
                let (rest, surface_spans) =
                    carve_surface_after_bridges(&remaining, spans, &support_union);
                carved_regions.extend(difference(std::slice::from_ref(surface), &rest));
                authored.extend(surface_spans);
                remaining_surfaces.extend(rest);
            }
        }
    }

    if authored.is_empty() {
        return;
    }
    // The carved surface no longer carries the unsupported rim inside the
    // perimeter input; replace that rim's ordinary bridge claim with the
    // authored spans (canonical `fill_surfaces` clipped by the carved
    // `fill_expolygons`).
    let carved = union_ex(&carved_regions);
    let mut combined = difference(&region.bridge_areas, &carved);
    combined.extend(authored);
    region.bridge_areas = union_ex(&combined);
    region.is_bridge = !region.bridge_areas.is_empty();
    // The perimeter surface is carved; `infill_areas` stays the pre-carve
    // committed slice footprint at prepass time (the shell prepass reads it
    // as the raw/support reference, mirroring canonical `layer->lslices`).
    region.polygons = remaining_surfaces;
}
