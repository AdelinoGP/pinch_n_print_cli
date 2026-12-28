// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source paths:
//   src/libslic3r/PrintObject.cpp (`PrintObject::detect_surfaces_type`)
//   src/libslic3r/PerimeterGenerator.cpp (`top_fill_replaces_inner_walls`,
//     `classify_over_top`, `clip_inner_walls_over_top`,
//     `PerimeterGenerator::process_classic`,
//     `PerimeterGenerator::process_arachne`)
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Post-snapshot top-surface expansion and `only_one_wall_top` inner-wall
//! replacement helpers.
//!
//! Pure, ungated geometry kernel shared by the host `PrePass::ShellClassification`
//! built-in and the wasm32 perimeter guest modules. All public scalar parameters
//! and polygon-op deltas are millimetres; polygon coordinates are the workspace
//! integer unit grid (1 unit = 100 nm, `slicer_ir::UNITS_PER_MM`).
//!
//! Canonical references (file + function only, never line numbers):
//! - `PrintObject.cpp` `PrintObject::detect_surfaces_type` — per-island
//!   wall-band inset, `min_top` opening gate, miter grow, direction filter,
//!   margin clamp, union original + subtract bottom.
//! - `PerimeterGenerator.cpp` `top_fill_replaces_inner_walls`,
//!   `classify_over_top`, `clip_inner_walls_over_top`,
//!   `PerimeterGenerator::process_classic`, `PerimeterGenerator::process_arachne`.

use std::fmt;

use clipper2_rust::core::FillRule;
use clipper2_rust::{ClipType, Clipper64, Point64};
use slicer_ir::{
    point_in_expolygon_units, units_to_mm, ExPolygon, ExtrusionJunction, ExtrusionLine, Point2,
    Point3WithWidth, Polygon, UNITS_PER_MM,
};

use crate::polygon_ops::{
    difference, intersection, offset, offset_polylines, opening_ex, union, union_ex, OffsetJoinType,
};

/// Config key name for the direction enum, used in strict parse errors.
pub const TOP_SURFACE_EXPANSION_DIRECTION_KEY: &str = "top_surface_expansion_direction";

/// Canonical miter limit for the top-surface opening gate
/// (`PrintObject::detect_surfaces_type` calls `opening_ex(island_top, min_top)`,
/// whose canonical default miter limit is 3.0).
const OPENING_MITER_LIMIT: f64 = 3.0;

/// Canonical `SCALED_EPSILON` expressed in workspace units: canonical's
/// `EPSILON` is 1e-4 mm and 1 unit = 1e-4 mm, so one epsilon is exactly one
/// internal unit.
const SCALED_EPSILON_UNITS: i64 = 1;

/// Direction in which `top_surface_expansion` grows the top surfaces
/// (canonical `TopSurfaceExpansionDirection`, `PrintConfig.hpp`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TopSurfaceExpansionDirection {
    /// Grow both into holes and past the outer edge.
    #[default]
    InwardAndOutward,
    /// Grow only into holes left by rising features.
    Inward,
    /// Grow only past the outer edge.
    Outward,
}

impl TopSurfaceExpansionDirection {
    /// Canonical enum spellings in canonical order.
    pub const CONFIG_VALUES: &'static [&'static str] = &["inward_and_outward", "inward", "outward"];
}

/// Structured failure for an unrecognized `top_surface_expansion_direction`
/// string. The message names the offending config key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidExpansionDirectionError {
    /// The rejected string value.
    pub value: String,
}

impl fmt::Display for InvalidExpansionDirectionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{TOP_SURFACE_EXPANSION_DIRECTION_KEY}: unknown direction {:?}; expected one of {:?}",
            self.value,
            TopSurfaceExpansionDirection::CONFIG_VALUES
        )
    }
}

impl std::error::Error for InvalidExpansionDirectionError {}

/// Strictly parse a canonical `top_surface_expansion_direction` string.
/// Unknown spellings are rejected with a typed error naming the key; they are
/// never silently defaulted.
pub fn parse_direction(
    value: &str,
) -> Result<TopSurfaceExpansionDirection, InvalidExpansionDirectionError> {
    match value {
        "inward_and_outward" => Ok(TopSurfaceExpansionDirection::InwardAndOutward),
        "inward" => Ok(TopSurfaceExpansionDirection::Inward),
        "outward" => Ok(TopSurfaceExpansionDirection::Outward),
        other => Err(InvalidExpansionDirectionError {
            value: other.to_owned(),
        }),
    }
}

/// Fully resolved parameters for `expand_top_surfaces`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TopSurfaceExpansionParams {
    /// `top_surface_expansion` (mm); `0.0` disables expansion.
    pub expansion_mm: f32,
    /// `top_surface_expansion_margin` (mm); walls clearance.
    pub margin_mm: f32,
    /// `top_surface_expansion_direction`.
    pub direction: TopSurfaceExpansionDirection,
    /// `top_shell_layers`; `0` disables expansion.
    pub top_shell_layers: u32,
    /// `top_surface_density` (percent); `0.0` disables expansion.
    pub top_surface_density_pct: f64,
    /// `wall_loops`.
    pub wall_loops: u32,
    /// `only_one_wall_top` (collapses the wall band to one wall).
    pub only_one_wall_top: bool,
    /// External-perimeter extrusion width (mm).
    pub ext_perimeter_width_mm: f32,
    /// Inner-perimeter inter-wall spacing (mm), from
    /// `line_width_to_spacing(inner_wall_width, layer_height)`.
    pub perimeter_spacing_mm: f32,
    /// Top-solid-infill extrusion width (mm); also the `min_top` opening radius.
    pub top_solid_infill_width_mm: f32,
}

impl Default for TopSurfaceExpansionParams {
    fn default() -> Self {
        Self {
            expansion_mm: 0.0,
            margin_mm: 0.0,
            direction: TopSurfaceExpansionDirection::InwardAndOutward,
            top_shell_layers: 3,
            top_surface_density_pct: 100.0,
            wall_loops: 0,
            only_one_wall_top: false,
            ext_perimeter_width_mm: 0.4,
            perimeter_spacing_mm: 0.4,
            top_solid_infill_width_mm: 0.4,
        }
    }
}

impl TopSurfaceExpansionParams {
    /// Canonical wall-band width:
    /// `wall_loops <= 0 ? 0 : ext_width + spacing * (wall_loops - 1)`, with
    /// `only_one_wall_top` clamping the loop count to one.
    #[must_use]
    pub fn wall_band_mm(&self) -> f32 {
        let wall_loops = if self.only_one_wall_top {
            self.wall_loops.min(1)
        } else {
            self.wall_loops
        };
        if wall_loops == 0 {
            0.0
        } else {
            self.ext_perimeter_width_mm + self.perimeter_spacing_mm * (wall_loops - 1) as f32
        }
    }
}

/// Canonical `PerimeterGenerator.cpp::top_fill_replaces_inner_walls`: inner
/// walls are only given up when a top fill takes their space and actually
/// reaches it.
#[must_use]
pub fn top_fill_replaces_inner_walls(
    top_shell_layers: u32,
    top_surface_density_pct: f64,
    top_surface_expansion_mm: f64,
) -> bool {
    top_shell_layers > 0 && top_surface_density_pct > 0.0 && top_surface_expansion_mm > 0.0
}

/// Canonical `PrintObject::detect_surfaces_type` top-surface expansion.
///
/// Returns `top` unchanged (with zero Clipper2 calls) when the feature is
/// disabled: `top_surface_expansion <= 0`, `top_shell_layers == 0`,
/// `top_surface_density <= 0`, or an empty top input.
#[must_use]
pub fn expand_top_surfaces(
    slice_polygons: &[ExPolygon],
    top: &[ExPolygon],
    bottom: &[ExPolygon],
    params: &TopSurfaceExpansionParams,
) -> Vec<ExPolygon> {
    if !(params.expansion_mm > 0.0)
        || params.top_shell_layers == 0
        || !(params.top_surface_density_pct > 0.0)
        || top.is_empty()
    {
        return top.to_vec();
    }

    let wall_band_mm = params.wall_band_mm();
    let min_top_mm = params.top_solid_infill_width_mm as f64;
    let top_union = union_ex(top);
    let islands = union_ex(slice_polygons);
    let mut grown: Vec<ExPolygon> = Vec::new();

    for island in islands {
        let infill_region = if wall_band_mm > 0.0 {
            offset(
                std::slice::from_ref(&island),
                -wall_band_mm,
                OffsetJoinType::Miter,
                0.0,
            )
        } else {
            vec![island]
        };
        if infill_region.is_empty() {
            continue;
        }
        let island_top = intersection(&top_union, &infill_region);
        if island_top.is_empty() {
            continue;
        }
        // Minimum real-top guard: never flood a sliver section inward.
        if opening_ex(
            &island_top,
            min_top_mm,
            OffsetJoinType::Miter,
            OPENING_MITER_LIMIT,
        )
        .is_empty()
        {
            continue;
        }

        let mut expanded = offset(&island_top, params.expansion_mm, OffsetJoinType::Miter, 0.0);
        if params.direction != TopSurfaceExpansionDirection::InwardAndOutward {
            let outline_polys: Vec<ExPolygon> = island_top
                .iter()
                .map(|ex| ExPolygon {
                    contour: ex.contour.clone(),
                    holes: Vec::new(),
                })
                .collect();
            let outline = union_ex(&outline_polys);
            expanded = match params.direction {
                TopSurfaceExpansionDirection::InwardAndOutward => expanded,
                TopSurfaceExpansionDirection::Inward => intersection(&expanded, &outline),
                TopSurfaceExpansionDirection::Outward => {
                    difference(&expanded, &difference(&outline, &island_top))
                }
            };
        }

        let allowed = if params.margin_mm > 0.0 {
            offset(
                &infill_region,
                -params.margin_mm,
                OffsetJoinType::Miter,
                0.0,
            )
        } else {
            infill_region
        };
        if expanded.is_empty() || allowed.is_empty() {
            continue;
        }
        grown.extend(intersection(&expanded, &allowed));
    }

    if grown.is_empty() {
        if bottom.is_empty() {
            return top.to_vec();
        }
        return difference(&top_union, bottom);
    }
    let combined = union(&top_union, &grown);
    difference(&combined, bottom)
}

/// Per-vertex classification of a wall against the top region (canonical
/// `classify_over_top`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopOverlap {
    /// No vertex lies over the top region.
    None,
    /// Some, but not all, vertices lie over the top region.
    Partial,
    /// Every vertex lies over the top region.
    Full,
}

/// Prepared top-region point-containment query with a cached, epsilon-inflated
/// bounding box (canonical `top_region_bbox`).
#[derive(Debug, Clone, Copy)]
pub struct TopRegionQuery<'a> {
    region: &'a [ExPolygon],
    bbox: Option<(i64, i64, i64, i64)>,
}

impl<'a> TopRegionQuery<'a> {
    /// Prepare a query over `region`.
    #[must_use]
    pub fn new(region: &'a [ExPolygon]) -> Self {
        let mut min_x = i64::MAX;
        let mut min_y = i64::MAX;
        let mut max_x = i64::MIN;
        let mut max_y = i64::MIN;
        let mut any = false;
        for ex in region {
            for ring in std::iter::once(&ex.contour).chain(ex.holes.iter()) {
                for p in &ring.points {
                    min_x = min_x.min(p.x);
                    min_y = min_y.min(p.y);
                    max_x = max_x.max(p.x);
                    max_y = max_y.max(p.y);
                    any = true;
                }
            }
        }
        let bbox = any.then_some((
            min_x - SCALED_EPSILON_UNITS,
            min_y - SCALED_EPSILON_UNITS,
            max_x + SCALED_EPSILON_UNITS,
            max_y + SCALED_EPSILON_UNITS,
        ));
        Self { region, bbox }
    }

    /// True when `point` lies inside the top region (and its prepared bbox).
    #[must_use]
    pub fn contains(&self, point: Point2) -> bool {
        let Some((min_x, min_y, max_x, max_y)) = self.bbox else {
            return false;
        };
        if point.x < min_x || point.x > max_x || point.y < min_y || point.y > max_y {
            return false;
        }
        self.region
            .iter()
            .any(|ex| point_in_expolygon_units(ex, point.x, point.y))
    }

    /// Canonical `classify_over_top(Points, top_region, bbox)`.
    #[must_use]
    pub fn classify_points(&self, points: &[Point2]) -> TopOverlap {
        let mut inside = 0usize;
        for &p in points {
            if self.contains(p) {
                inside += 1;
            }
        }
        if inside == 0 {
            TopOverlap::None
        } else if inside == points.len() {
            TopOverlap::Full
        } else {
            TopOverlap::Partial
        }
    }

    /// Canonical `classify_over_top(Arachne::ExtrusionLine, ...)`.
    #[must_use]
    pub fn classify_extrusion_line(&self, line: &ExtrusionLine) -> TopOverlap {
        let mut inside = 0usize;
        for junction in &line.junctions {
            if self.contains(point_from_mm(junction.p.x, junction.p.y)) {
                inside += 1;
            }
        }
        if inside == 0 {
            TopOverlap::None
        } else if inside == line.junctions.len() {
            TopOverlap::Full
        } else {
            TopOverlap::Partial
        }
    }
}

/// Classify a polygon ring's vertices against `top_region`.
#[must_use]
pub fn classify_points_over_top(points: &[Point2], top_region: &[ExPolygon]) -> TopOverlap {
    TopRegionQuery::new(top_region).classify_points(points)
}

/// Canonical Classic grazing check: total length (mm) of the closed ring
/// centerline (split at its first point) that lies inside `top_region`
/// (`total_length(intersection_pl(loop.polygon.split_at_first_point(), region))`).
#[must_use]
pub fn measure_centerline_length_in_region(
    ring_points: &[Point2],
    top_region: &[ExPolygon],
) -> f64 {
    if ring_points.len() < 2 || top_region.is_empty() {
        return 0.0;
    }
    let mut open: Vec<Point2> = ring_points.to_vec();
    if open.first() != open.last() {
        open.push(ring_points[0]);
    }
    let clip_paths = expolygons_to_paths(top_region);
    let pieces = clip_open_paths(ClipType::Intersection, &open, &clip_paths);
    pieces
        .iter()
        .map(|piece| path_length_units(piece))
        .sum::<f64>()
        / UNITS_PER_MM
}

/// Canonical Classic wall band around a closed loop centerline:
/// `diff(offset(ccw, +spacing/2), offset(ccw, -spacing/2))`.
#[must_use]
pub fn wall_band_around_polygon(centerline: &Polygon, perimeter_spacing_mm: f32) -> Vec<ExPolygon> {
    let mut points = centerline.points.clone();
    if points.len() >= 2 && points.first() == points.last() {
        points.pop();
    }
    if points.len() < 3 {
        return Vec::new();
    }
    if signed_area_points(&points) < 0.0 {
        points.reverse();
    }
    let band_input = ExPolygon {
        contour: Polygon { points },
        holes: Vec::new(),
    };
    let outer = offset(
        std::slice::from_ref(&band_input),
        0.5 * perimeter_spacing_mm,
        OffsetJoinType::Miter,
        0.0,
    );
    let inner = offset(
        std::slice::from_ref(&band_input),
        -0.5 * perimeter_spacing_mm,
        OffsetJoinType::Miter,
        0.0,
    );
    difference(&outer, &inner)
}

/// Outcome of clipping one variable-width extrusion line against the top region.
#[derive(Debug, Clone, Default)]
pub struct ClipPolylineOutcome {
    /// Lines to keep: either the untouched original (grazing tolerance) or the
    /// clipped pieces.
    pub kept_lines: Vec<ExtrusionLine>,
    /// Wall bands of grazing lines kept whole, to withhold from top fill.
    pub kept_over_top: Vec<ExPolygon>,
}

/// Canonical `PerimeterGenerator.cpp::clip_polyline_over_top` for one Arachne
/// extrusion line. `top_clip_region` is the top region already pulled back by
/// `+perimeter_width / 2.0` (the cut is pulled back so rounded bead ends do not
/// overlap the top fill).
#[must_use]
pub fn clip_polyline_over_top(
    line: &ExtrusionLine,
    top_region: &[ExPolygon],
    top_clip_region: &[ExPolygon],
    perimeter_width_mm: f32,
) -> ClipPolylineOutcome {
    let mut outcome = ClipPolylineOutcome::default();
    if line.junctions.is_empty() {
        return outcome;
    }
    let query = TopRegionQuery::new(top_region);
    let overlap = query.classify_extrusion_line(line);
    match overlap {
        TopOverlap::None => {
            outcome.kept_lines.push(line.clone());
            return outcome;
        }
        TopOverlap::Full => return outcome,
        TopOverlap::Partial => {}
    }

    let width_points: Vec<(Point2, f32)> = line
        .junctions
        .iter()
        .map(|j| (point_from_mm(j.p.x, j.p.y), j.p.width))
        .collect();
    let subject_points: Vec<Point2> = width_points.iter().map(|(p, _)| *p).collect();
    let clip_paths = expolygons_to_paths(top_clip_region);
    let mut pieces: Vec<Vec<Point2>> =
        clip_open_paths(ClipType::Difference, &subject_points, &clip_paths);

    // Clipper treats the subject as an open polyline, so it also cuts a closed
    // loop at its (arbitrary) start vertex and may reverse pieces. Stitch
    // pieces sharing an endpoint back together.
    let same_pt = |a: Point2, b: Point2| -> bool {
        (a.x - b.x).abs() <= SCALED_EPSILON_UNITS && (a.y - b.y).abs() <= SCALED_EPSILON_UNITS
    };
    for i in 0..pieces.len() {
        let mut j = i + 1;
        while j < pieces.len() {
            let a_front = *pieces[i].first().expect("clip piece non-empty");
            let a_back_initial = *pieces[i].last().expect("clip piece non-empty");
            let b_front = *pieces[j].first().expect("clip piece non-empty");
            let b_back_initial = *pieces[j].last().expect("clip piece non-empty");
            let _ = a_back_initial;
            if same_pt(a_front, b_front) || same_pt(a_front, b_back_initial) {
                pieces[i].reverse();
            }
            let a_back = *pieces[i].last().expect("clip piece non-empty");
            let b_back = *pieces[j].last().expect("clip piece non-empty");
            if same_pt(a_back, b_back) {
                pieces[j].reverse();
            }
            let a_back = *pieces[i].last().expect("clip piece non-empty");
            let b_front = *pieces[j].first().expect("clip piece non-empty");
            if same_pt(a_back, b_front) {
                let tail: Vec<Point2> = pieces[j][1..].to_vec();
                pieces[i].extend(tail);
                pieces.remove(j);
                j = i + 1;
            } else {
                j += 1;
            }
        }
    }

    let subject_length = path_length_units(&subject_points);
    let kept_length: f64 = pieces.iter().map(|piece| path_length_units(piece)).sum();
    let perimeter_width_units = f64::from(perimeter_width_mm) * UNITS_PER_MM;

    // If the clip removed next to nothing, keep the loop untouched instead of
    // slitting it open. The half-width pull-back already costs about one width
    // per crossing, hence two widths.
    if subject_length - kept_length < 2.0 * perimeter_width_units {
        outcome
            .kept_over_top
            .extend(covered_by_line_band(line, &width_points));
        outcome.kept_lines.push(line.clone());
        return outcome;
    }

    for piece in pieces {
        if piece.len() < 2 {
            continue;
        }
        // Discard tiny leftovers that would print as zits.
        if path_length_units(&piece) < perimeter_width_units {
            continue;
        }
        let junctions: Vec<ExtrusionJunction> = piece
            .iter()
            .map(|&pt| ExtrusionJunction {
                p: Point3WithWidth {
                    x: units_to_mm(pt.x),
                    y: units_to_mm(pt.y),
                    z: 0.0,
                    width: interpolate_width_at(&width_points, pt),
                    flow_factor: 1.0,
                    overhang_quartile: None,
                    dist_to_top_mm: 0.0,
                    overhang_distance_mm: None,
                },
                perimeter_index: line.inset_idx,
            })
            .collect();
        outcome.kept_lines.push(ExtrusionLine {
            junctions,
            inset_idx: line.inset_idx,
            is_odd: line.is_odd,
            is_closed: false,
        });
    }
    outcome
}

/// Canonical `PerimeterGenerator.cpp::clip_inner_walls_over_top`: clip the
/// inner wall lines over `top_region`, returning the kept lines plus the
/// `kept_over_top` wall bands for the caller to withhold from top fill.
#[must_use]
pub fn clip_inner_walls_over_top(
    inner_perimeters: &[ExtrusionLine],
    top_region: &[ExPolygon],
    perimeter_width_mm: f32,
) -> (Vec<ExtrusionLine>, Vec<ExPolygon>) {
    let top_clip_region = if perimeter_width_mm > 0.0 && !top_region.is_empty() {
        offset(
            top_region,
            0.5 * perimeter_width_mm,
            OffsetJoinType::Miter,
            0.0,
        )
    } else {
        top_region.to_vec()
    };
    let mut kept = Vec::with_capacity(inner_perimeters.len());
    let mut kept_over_top = Vec::new();
    for line in inner_perimeters {
        let outcome =
            clip_polyline_over_top(line, top_region, &top_clip_region, perimeter_width_mm);
        kept.extend(outcome.kept_lines);
        kept_over_top.extend(outcome.kept_over_top);
    }
    (kept, kept_over_top)
}

/// Band covered by one extrusion line: open-polyline offset of its centerline
/// by `max_width / 2` (canonical `covered_by`).
fn covered_by_line_band(line: &ExtrusionLine, width_points: &[(Point2, f32)]) -> Vec<ExPolygon> {
    let max_width = line
        .junctions
        .iter()
        .map(|j| j.p.width)
        .fold(0.0_f32, f32::max);
    if max_width <= 0.0 || width_points.len() < 2 {
        return Vec::new();
    }
    let centerline: Vec<Point2> = width_points.iter().map(|(p, _)| *p).collect();
    offset_polylines(
        std::slice::from_ref(&centerline),
        0.5 * max_width,
        OffsetJoinType::Square,
    )
}

fn interpolate_width_at(width_points: &[(Point2, f32)], point: Point2) -> f32 {
    if width_points.is_empty() {
        return 0.0;
    }
    for (vertex, width) in width_points {
        if (vertex.x - point.x).abs() <= SCALED_EPSILON_UNITS
            && (vertex.y - point.y).abs() <= SCALED_EPSILON_UNITS
        {
            return *width;
        }
    }
    let mut best_dist_sq = f64::INFINITY;
    let mut best_width = width_points[0].1;
    for window in width_points.windows(2) {
        let (a, wa) = window[0];
        let (b, wb) = window[1];
        let ax = a.x as f64;
        let ay = a.y as f64;
        let bx = b.x as f64;
        let by = b.y as f64;
        let dx = bx - ax;
        let dy = by - ay;
        let len_sq = dx * dx + dy * dy;
        let t = if len_sq > 0.0 {
            (((point.x as f64 - ax) * dx + (point.y as f64 - ay) * dy) / len_sq).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let px = ax + t * dx;
        let py = ay + t * dy;
        let dist_sq = (point.x as f64 - px).powi(2) + (point.y as f64 - py).powi(2);
        if dist_sq < best_dist_sq {
            best_dist_sq = dist_sq;
            best_width = wa + (wb - wa) * t as f32;
        }
    }
    best_width
}

fn point_from_mm(x_mm: f32, y_mm: f32) -> Point2 {
    Point2::from_mm(x_mm, y_mm)
}

fn expolygons_to_paths(polys: &[ExPolygon]) -> Vec<Vec<Point64>> {
    let mut paths = Vec::new();
    for ex in polys {
        for ring in std::iter::once(&ex.contour).chain(ex.holes.iter()) {
            if ring.points.len() < 3 {
                continue;
            }
            paths.push(
                ring.points
                    .iter()
                    .map(|p| Point64 { x: p.x, y: p.y })
                    .collect(),
            );
        }
    }
    paths
}

fn clip_open_paths(
    clip_type: ClipType,
    subject: &[Point2],
    clip_paths: &[Vec<Point64>],
) -> Vec<Vec<Point2>> {
    if subject.len() < 2 {
        return Vec::new();
    }
    if clip_paths.is_empty() {
        return if matches!(clip_type, ClipType::Difference) {
            vec![subject.to_vec()]
        } else {
            Vec::new()
        };
    }
    let subject_path: Vec<Point64> = subject.iter().map(|p| Point64 { x: p.x, y: p.y }).collect();
    let mut clipper = Clipper64::default();
    let open_subjects = vec![subject_path];
    let clip_owned = clip_paths.to_vec();
    clipper.add_open_subject(&open_subjects);
    clipper.add_clip(&clip_owned);
    let mut closed_solution: Vec<Vec<Point64>> = Vec::new();
    let mut open_solution: Vec<Vec<Point64>> = Vec::new();
    let ok = clipper.execute(
        clip_type,
        FillRule::NonZero,
        &mut closed_solution,
        Some(&mut open_solution),
    );
    if !ok {
        return Vec::new();
    }
    open_solution
        .into_iter()
        .filter(|path| path.len() >= 2)
        .map(|path| {
            path.into_iter()
                .map(|p| Point2 { x: p.x, y: p.y })
                .collect()
        })
        .collect()
}

fn path_length_units(path: &[Point2]) -> f64 {
    let mut total = 0.0;
    for window in path.windows(2) {
        let dx = (window[1].x - window[0].x) as f64;
        let dy = (window[1].y - window[0].y) as f64;
        total += (dx * dx + dy * dy).sqrt();
    }
    total
}

fn signed_area_points(points: &[Point2]) -> f64 {
    let n = points.len();
    if n < 3 {
        return 0.0;
    }
    let mut area2 = 0.0_f64;
    for i in 0..n {
        let a = points[i];
        let b = points[(i + 1) % n];
        area2 += a.x as f64 * b.y as f64 - b.x as f64 * a.y as f64;
    }
    0.5 * area2
}
