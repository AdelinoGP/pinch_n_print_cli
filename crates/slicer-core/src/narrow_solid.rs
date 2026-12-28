// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Fill/Fill.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Narrow internal-solid detection (canonical `split_solid_surface`).
//!
//! Canonical `group_fills` calls `split_solid_surface` on every
//! `stInternalSolid` surface fill when `detect_narrow_internal_solid_infill` is
//! set, and fills the narrow part with `FillConcentricInternal`. This module is
//! the ungated geometry kernel of that split: it ports both canonical branches
//! (the geometric core used by non-line patterns, and the line-based scan
//! section reconstruction used by `ipRectilinear` / `ipMonotonic` /
//! `ipMonotonicLine` / `ipAlignedRectilinear`), `filter_vibrating_extrusions`
//! with its `LineNode` helpers, and the normal-part clip domain raw emitters
//! need at the normal/narrow interface.
//!
//! Ungated so the wasm32 guests compile it without `host-algos`.
//!
//! Units: the spacing argument is millimetres, matching canonical
//! `fill.params.spacing`. Internally the scan machinery uses the port's 100 nm
//! integer grid (`slicer_ir::UNITS_PER_MM`); the morph/boolean primitives take
//! millimetres.

use crate::polygon_ops::{
    difference_ex, intersection_ex, offset2_ex, offset_with_miter_limit, union_ex, OffsetJoinType,
    ORCA_DEFAULT_MITER_LIMIT,
};
use slicer_ir::polygon_predicate::point_in_expolygon_units;
use slicer_ir::{mm_to_units_truncating, ExPolygon, Point2, Polygon};

/// Canonical `_MAX_LINE_LENGTH_TO_FILTER()` (`Fill/Fill.cpp`): 4 mm.
const MAX_LINE_LENGTH_TO_FILTER_MM: f64 = 4.0;
/// Canonical `MAX_SKIPS_ALLOWED`: propagation may cross this many long lines.
const MAX_SKIPS_ALLOWED: i32 = 2;
/// Canonical `MIN_DEPTH_FOR_LINE_REMOVING`: a run of this many short lines (the
/// canonical test is `total_short_lines > MIN_DEPTH_FOR_LINE_REMOVING`, so a run
/// of six) marks the line for removal.
const MIN_DEPTH_FOR_LINE_REMOVING: i32 = 5;
/// Canonical `constexpr double connect_extrusions = true`.
const CONNECT_EXTRUSIONS: bool = true;

/// Which canonical `split_solid_surface` branch applies to a fill holder.
///
/// Canonical chooses on `fill.params.pattern`:
/// `ipRectilinear`, `ipMonotonic`, `ipMonotonicLine` and `ipAlignedRectilinear`
/// take the line-based branch; every other pattern (gyroid included) takes the
/// geometric-core branch.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SplitBranch {
    /// Canonical non-line branch: `opening(E, s, s)` and its exact complement.
    GeometricCore,
    /// Canonical line-based branch. `line_direction_rad` is the world direction
    /// of the scan lines the holder emits on this layer (`fill.params.angle`
    /// plus the per-layer alternation), in radians.
    LineBased {
        /// World direction of the holder's scan lines, radians.
        line_direction_rad: f64,
    },
}

/// The two halves of a canonical `split_solid_surface` result.
///
/// `normal ∪ narrow == union_ex(input)` on both branches. When nothing is
/// narrow, `narrow` is empty and `normal` is the input union (canonical
/// `group_fills` then leaves the fill untouched).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NarrowSplit {
    /// Area the holder keeps filling with its own pattern.
    pub normal: Vec<ExPolygon>,
    /// Area that switches to `FillConcentricInternal`.
    pub narrow: Vec<ExPolygon>,
}

/// Port of canonical `split_solid_surface` (`Fill/Fill.cpp`).
///
/// `spacing_mm` is canonical `fill.params.spacing` — the flow spacing of the
/// internal-solid role, whatever pitch the holder's own lines use. A
/// non-positive spacing cannot partition anything and is treated as "nothing is
/// narrow"; callers already treat non-positive spacing as slice-fatal before
/// reaching here.
#[must_use]
pub fn split_solid_surface(
    expolygons: &[ExPolygon],
    spacing_mm: f64,
    branch: SplitBranch,
) -> NarrowSplit {
    if expolygons.is_empty() || !(spacing_mm > 0.0) {
        return NarrowSplit {
            normal: if expolygons.is_empty() {
                Vec::new()
            } else {
                union_ex(expolygons)
            },
            narrow: Vec::new(),
        };
    }
    match branch {
        SplitBranch::GeometricCore => split_geometric_core(expolygons, spacing_mm),
        SplitBranch::LineBased { line_direction_rad } => {
            split_line_based(expolygons, spacing_mm, line_direction_rad)
        }
    }
}

/// The module-side clip domain for raw (unlinked) normal-part emitters.
///
/// `rectilinear-infill` (scan segments clipped to their input expolygon) and
/// `gyroid-infill` (raw waves) rely on the infill linker for the wall-side
/// inset. At the normal/narrow interface there is no bucket boundary for the
/// linker to inset against, so the holder clips its own output to
/// `offset(normal, −0.5·s) ∪ (normal ∖ offset(narrow, +0.5·s))`.
///
/// At the interface this reproduces canonical `Fill::fill_surface`'s `−0.5·s`
/// inset: `normal`'s boundary on the line-based branch, and `core ⊖ 0.5·s` on
/// the core branch. Wall-side boundaries are unchanged.
#[must_use]
pub fn raw_emitter_clip_domain(split: &NarrowSplit, spacing_mm: f64) -> Vec<ExPolygon> {
    if split.normal.is_empty() {
        return Vec::new();
    }
    let half = 0.5 * spacing_mm;
    let shrunk_normal = offset_ex(&split.normal, -half);
    if split.narrow.is_empty() {
        return shrunk_normal;
    }
    let expanded_narrow = offset_ex(&split.narrow, half);
    let outside_narrow = difference_ex(&split.normal, &expanded_narrow);
    let mut combined = shrunk_normal;
    combined.extend(outside_narrow);
    union_ex(&combined)
}

/// Canonical `offset_ex` with `DefaultMiterLimit` (3.0) and no arc tolerance.
fn offset_ex(polygons: &[ExPolygon], delta_mm: f64) -> Vec<ExPolygon> {
    offset_with_miter_limit(
        polygons,
        delta_mm as f32,
        OffsetJoinType::Miter,
        ORCA_DEFAULT_MITER_LIMIT as f32,
        0.0,
    )
}

/// Canonical non-line branch: `core = intersection(E, opening(E, s, s))`.
///
/// This is an exact partition. An area narrower than `2·s` produces an empty
/// core and is wholly narrow; wider areas split into `E ∖ core` (narrow) and
/// `E ∩ core` (normal). Canonical returns before the line-based branch's
/// merge-small and `+0.5·s` expansion steps, so neither runs here.
fn split_geometric_core(expolygons: &[ExPolygon], spacing_mm: f64) -> NarrowSplit {
    let mut normal: Vec<ExPolygon> = Vec::new();
    let mut narrow: Vec<ExPolygon> = Vec::new();
    for expolygon in expolygons {
        let filled = std::slice::from_ref(expolygon);
        // Canonical `opening(filled_area, s, s)`: erode by s, dilate by s.
        let opened = offset2_ex(
            filled,
            -spacing_mm,
            spacing_mm,
            OffsetJoinType::Miter,
            ORCA_DEFAULT_MITER_LIMIT,
        );
        let inner_area = intersection_ex(filled, &opened);
        if inner_area.is_empty() {
            narrow.push(expolygon.clone());
            continue;
        }
        let inner_ex = union_ex(&inner_area);
        narrow.extend(difference_ex(filled, &inner_ex));
        normal.extend(intersection_ex(filled, &inner_ex));
    }
    if narrow.is_empty() {
        return NarrowSplit {
            normal: union_ex(expolygons),
            narrow,
        };
    }
    NarrowSplit { normal, narrow }
}

fn split_line_based(
    expolygons: &[ExPolygon],
    spacing_mm: f64,
    line_direction_rad: f64,
) -> NarrowSplit {
    // Canonical `base_angle = params.angle + π/2` (plus alternation) and
    // `aligning_angle = −base_angle + π`, which is `π/2 − angle` mod π. The
    // rotation makes the emitted scan lines vertical.
    let aligning_angle = std::f64::consts::FRAC_PI_2 - line_direction_rad;
    // Canonical `scaled<coord_t>(fill.params.spacing)` truncates.
    let s_units = mm_to_units_truncating(spacing_mm);
    if s_units <= 0 {
        return NarrowSplit {
            normal: union_ex(expolygons),
            narrow: Vec::new(),
        };
    }
    let distance_limit_reconnection = 2.0 * s_units as f64;
    let squared_distance_limit_reconnection =
        distance_limit_reconnection * distance_limit_reconnection;

    let mut normal_fill_areas: Vec<Polygon> = Vec::new();
    for expolygon in expolygons {
        let mut filled = vec![expolygon.clone()];
        rotate_expolygons(&mut filled, aligning_angle);
        let Some(bb) = extents(&filled) else {
            continue;
        };

        // `inner = intersection(E, opening(E, 2s, 3s))`, then shrunk by
        // `0.5·s − overlap` (canonical `SurfaceFillParams::overlap` is 0).
        let opened = offset2_ex(
            &filled,
            -2.0 * spacing_mm,
            3.0 * spacing_mm,
            OffsetJoinType::Miter,
            ORCA_DEFAULT_MITER_LIMIT,
        );
        let mut inner_area = intersection_ex(&filled, &opened);
        inner_area = offset_ex(&inner_area, -(0.5 * spacing_mm));

        let sections = scan_sections(&inner_area, &bb, s_units);
        let sections = filter_vibrating_extrusions(sections);
        reconstruct_sections(
            &sections,
            s_units,
            squared_distance_limit_reconnection,
            &mut normal_fill_areas,
        );
    }

    // Canonical rotates the accumulated list back once, after every expolygon.
    let mut normal_fill_areas: Vec<ExPolygon> = normal_fill_areas
        .into_iter()
        .map(|polygon| ExPolygon {
            contour: polygon,
            holes: Vec::new(),
        })
        .collect();
    rotate_expolygons(&mut normal_fill_areas, -aligning_angle);

    // Canonical `union_safety_offset_ex` applies `ClipperSafetyOffset`
    // (10 nm), which is sub-unit on this grid; `union_ex` is the recorded
    // equivalence (packet 64 D2 Unit handling).
    let mut normal_fill_areas_ex = union_ex(&normal_fill_areas);
    let mut narrow_fill_areas = difference_ex(expolygons, &normal_fill_areas_ex);

    // Merge very small areas (thinner than half a line) that touch a normal
    // area back into the normal part.
    let mut index = 0;
    while index < narrow_fill_areas.len() {
        let candidate = narrow_fill_areas[index].clone();
        if offset_ex(std::slice::from_ref(&candidate), -(0.5 * spacing_mm)).is_empty() {
            let expanded = offset_ex(std::slice::from_ref(&candidate), 0.3 * spacing_mm);
            if !intersection_ex(&normal_fill_areas_ex, &expanded).is_empty() {
                normal_fill_areas_ex.push(candidate);
                narrow_fill_areas.remove(index);
                continue;
            }
        }
        index += 1;
    }

    if narrow_fill_areas.is_empty() {
        return NarrowSplit {
            normal: union_ex(expolygons),
            narrow: Vec::new(),
        };
    }

    // Expand the normal part by `0.5·s` so no gap opens at the interface. The
    // inner area was shrunk by that amount above.
    let expanded_normal = offset_ex(&normal_fill_areas_ex, 0.5 * spacing_mm);
    NarrowSplit {
        normal: intersection_ex(&expanded_normal, expolygons),
        narrow: narrow_fill_areas,
    }
}

/// Scan `inner_area` with vertical lines and keep the sections that canonical
/// keeps.
///
/// Canonical queries an `AABBTreeLines::LinesDistancer` with
/// `intersections_with_line<true>` (sorted) and tests `outside(midpoint) < 0`.
/// Sorted segment intersections plus a point-in-ExPolygon test are equivalent:
/// those are the only two queries canonical makes.
fn scan_sections(inner_area: &[ExPolygon], bb: &Bounds, s_units: i64) -> Vec<Vec<SectionLine>> {
    let n_vlines = (bb.max.x - bb.min.x + s_units - 1) / s_units;
    if n_vlines <= 0 {
        return Vec::new();
    }
    let mut sections: Vec<Vec<SectionLine>> = Vec::with_capacity(n_vlines as usize);
    for index in 0..n_vlines {
        let x = (bb.min.x as f64 + index as f64 * s_units as f64) as i64;
        let intersections = vertical_intersections(inner_area, x, bb.min.y, bb.max.y);
        let mut lines: Vec<SectionLine> = Vec::new();
        for pair in intersections.windows(2) {
            let a = pair[0];
            let b = pair[1];
            // Canonical `(a.first + b.first) / 2` on integer points.
            let mid = Point2 {
                x: (a.x + b.x) / 2,
                y: (a.y + b.y) / 2,
            };
            if point_in_expolygons(inner_area, mid) && (a.y - b.y).abs() > s_units {
                lines.push(SectionLine { a, b });
            }
        }
        sections.push(lines);
    }
    sections
}

/// A single kept scan section, ordered with `a.y < b.y` as canonical's sorted
/// intersection list yields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SectionLine {
    a: Point2,
    b: Point2,
}

impl SectionLine {
    fn length(self) -> f64 {
        let dx = (self.b.x - self.a.x) as f64;
        let dy = (self.b.y - self.a.y) as f64;
        (dx * dx + dy * dy).sqrt()
    }
}

fn point_in_expolygons(area: &[ExPolygon], point: Point2) -> bool {
    area.iter()
        .any(|expolygon| point_in_expolygon_units(expolygon, point.x, point.y))
}

/// Sorted y intersections of the infinite vertical line `x = x` with every edge
/// of `area`, restricted to the scan segment `[y_min, y_max]`.
///
/// Canonical uses `LinesDistancer::intersections_with_line<true>` on a segment
/// spanning the rotated bbox, so every crossing is inside the segment.
fn vertical_intersections(area: &[ExPolygon], x: i64, y_min: i64, y_max: i64) -> Vec<Point2> {
    let mut hits: Vec<Point2> = Vec::new();
    let mut push_edge = |a: Point2, b: Point2| {
        if a.x == b.x || (x < a.x.min(b.x)) || (x > a.x.max(b.x)) {
            return;
        }
        let t = (x - a.x) as f64 / (b.x - a.x) as f64;
        let y = a.y as f64 + t * (b.y - a.y) as f64;
        let y = y.round() as i64;
        if y < y_min || y > y_max {
            return;
        }
        hits.push(Point2 { x, y });
    };
    for expolygon in area {
        for ring in std::iter::once(&expolygon.contour).chain(expolygon.holes.iter()) {
            let points = &ring.points;
            if points.len() < 2 {
                continue;
            }
            for window in 0..points.len() {
                let a = points[window];
                let b = points[(window + 1) % points.len()];
                push_edge(a, b);
            }
        }
    }
    hits.sort_by_key(|point| point.y);
    hits
}

/// Reconstructed-area scratch state: canonical's `TracedPoly`.
#[derive(Default)]
struct TracedPoly {
    lows: Vec<Point2>,
    highs: Vec<Point2>,
}

/// Canonical "reconstruct polygon from polygon sections": widen every section by
/// `±0.5·s` in y, walk the low/high boundaries with reconnection, and close a
/// traced polygon when no unused candidate remains in the `upper_bound` range.
fn reconstruct_sections(
    sections: &[Vec<SectionLine>],
    s_units: i64,
    squared_distance_limit_reconnection: f64,
    reconstructed_area: &mut Vec<Polygon>,
) {
    let half = s_units / 2;
    let widened: Vec<Vec<SectionLine>> = sections
        .iter()
        .map(|slice| {
            slice
                .iter()
                .map(|line| SectionLine {
                    a: Point2 {
                        x: line.a.x,
                        y: line.a.y - half,
                    },
                    b: Point2 {
                        x: line.b.x,
                        y: line.b.y + half,
                    },
                })
                .collect()
        })
        .collect();

    let mut current: Vec<TracedPoly> = Vec::new();
    for polygon_slice in &widened {
        let mut used = vec![false; polygon_slice.len()];
        for traced in current.iter_mut() {
            let low = *traced.lows.last().expect("traced poly always has a low");
            let high = *traced.highs.last().expect("traced poly always has a high");
            // Canonical `upper_bound` comparators: first segment whose `b.y` is
            // above the last low, and first whose `a.y` is above the last high.
            let candidates_begin = polygon_slice.partition_point(|seg| seg.b.y <= low.y);
            let candidates_end = polygon_slice.partition_point(|seg| seg.a.y <= high.y);

            let mut segment_added = false;
            let mut candidate = candidates_begin;
            while candidate < candidates_end && !segment_added {
                if used[candidate] {
                    candidate += 1;
                    continue;
                }
                // Canonical appends `candidates_begin->a` / `->b`, not the
                // loop's `candidate`, even when `candidates_begin` is already
                // used. Copied exactly (spec D2 step 5).
                let Some(candidate_segment) = polygon_slice.get(candidates_begin) else {
                    break;
                };
                let point_a = candidate_segment.a;
                let point_b = candidate_segment.b;

                if CONNECT_EXTRUSIONS
                    && squared_distance(low, point_a) < squared_distance_limit_reconnection
                {
                    traced.lows.push(point_a);
                } else {
                    traced.lows.push(Point2 {
                        x: low.x + half,
                        y: low.y,
                    });
                    traced.lows.push(Point2 {
                        x: point_a.x - half,
                        y: point_a.y,
                    });
                    traced.lows.push(point_a);
                }
                if CONNECT_EXTRUSIONS
                    && squared_distance(high, point_b) < squared_distance_limit_reconnection
                {
                    traced.highs.push(point_b);
                } else {
                    traced.highs.push(Point2 {
                        x: high.x + half,
                        y: high.y,
                    });
                    traced.highs.push(Point2 {
                        x: point_b.x - half,
                        y: point_b.y,
                    });
                    traced.highs.push(point_b);
                }
                segment_added = true;
                used[candidates_begin] = true;
                candidate += 1;
            }

            if !segment_added {
                // Canonical's comment calls this "zero or multiple overlapping
                // segments"; the code closes on the absence of an unused
                // candidate in range.
                traced.lows.push(Point2 {
                    x: low.x + half,
                    y: low.y,
                });
                traced.highs.push(Point2 {
                    x: high.x + half,
                    y: high.y,
                });
                close_traced_poly(traced, reconstructed_area);
            }
        }

        current.retain(|traced| !traced.lows.is_empty());

        for (index, segment) in polygon_slice.iter().enumerate() {
            if used[index] {
                continue;
            }
            let mut traced = TracedPoly::default();
            traced.lows.push(Point2 {
                x: segment.a.x - half,
                y: segment.a.y,
            });
            traced.lows.push(segment.a);
            traced.highs.push(Point2 {
                x: segment.b.x - half,
                y: segment.b.y,
            });
            traced.highs.push(segment.b);
            current.push(traced);
        }
    }

    for traced in &mut current {
        close_traced_poly(traced, reconstructed_area);
    }
}

fn close_traced_poly(traced: &mut TracedPoly, reconstructed_area: &mut Vec<Polygon>) {
    if traced.lows.is_empty() {
        return;
    }
    let mut points = std::mem::take(&mut traced.lows);
    points.extend(traced.highs.iter().rev().copied());
    traced.highs.clear();
    reconstructed_area.push(Polygon { points });
}

fn squared_distance(a: Point2, b: Point2) -> f64 {
    let dx = (a.x - b.x) as f64;
    let dy = (a.y - b.y) as f64;
    dx * dx + dy * dy
}

/// One `LineNode` of canonical `filter_vibrating_extrusions`.
#[derive(Debug, Clone)]
struct LineNode {
    line: SectionLine,
    /// `(section, index)` pairs of overlapping nodes in the next section.
    next: Vec<(usize, usize)>,
    /// `(section, index)` pairs of overlapping nodes in the previous section.
    prev: Vec<(usize, usize)>,
    is_removed: bool,
    min_skips_taken: i32,
    total_short_lines: i32,
    initial_touches_long_lines: bool,
    initialized: bool,
}

impl LineNode {
    fn new(line: SectionLine) -> Self {
        Self {
            line,
            next: Vec::new(),
            prev: Vec::new(),
            is_removed: false,
            min_skips_taken: 0,
            total_short_lines: 0,
            initial_touches_long_lines: false,
            initialized: false,
        }
    }

    fn reset_state(&mut self) {
        self.min_skips_taken = 0;
        self.total_short_lines = 0;
        self.initial_touches_long_lines = false;
        self.initialized = false;
    }

    fn is_short(&self) -> bool {
        self.line.length() < MAX_LINE_LENGTH_TO_FILTER_MM * slicer_ir::UNITS_PER_MM
    }
}

/// Canonical `are_lines_overlapping_in_y_axes`.
fn are_lines_overlapping_in_y_axes(first: SectionLine, second: SectionLine) -> bool {
    (second.a.y <= first.a.y && first.a.y <= second.b.y)
        || (second.a.y <= first.b.y && first.b.y <= second.b.y)
        || (first.a.y <= second.a.y && second.a.y <= first.b.y)
        || (first.a.y <= second.b.y && second.b.y <= first.b.y)
}

fn is_initial_line_touching_long_lines(node: &LineNode, sections: &[Vec<LineNode>]) -> bool {
    node.prev
        .iter()
        .any(|&(section, index)| sections[section][index].initial_touches_long_lines)
}

fn is_touching_long_lines_in_previous_layer(node: &LineNode, sections: &[Vec<LineNode>]) -> bool {
    node.prev.iter().any(|&(section, index)| {
        let prev = &sections[section][index];
        !prev.is_removed
            && prev.line.length() >= MAX_LINE_LENGTH_TO_FILTER_MM * slicer_ir::UNITS_PER_MM
    })
}

fn has_next_layer_neighbours(node: &LineNode, sections: &[Vec<LineNode>]) -> bool {
    node.next
        .iter()
        .any(|&(section, index)| !sections[section][index].is_removed)
}

/// Canonical `can_line_note_be_removed`.
fn can_line_node_be_removed(node: &LineNode, sections: &[Vec<LineNode>]) -> bool {
    node.is_short()
        && (node.total_short_lines > MIN_DEPTH_FOR_LINE_REMOVING
            || (!is_initial_line_touching_long_lines(node, sections)
                && !has_next_layer_neighbours(node, sections)))
}

/// Canonical `propagate_line_node_remove`: remove the node and propagate the
/// removal to the previous sections.
fn propagate_line_node_remove(section: usize, index: usize, sections: &mut [Vec<LineNode>]) {
    let mut queue: std::collections::VecDeque<(usize, usize)> = std::collections::VecDeque::new();
    for &(prev_section, prev_index) in &sections[section][index].prev {
        if sections[prev_section][prev_index].is_removed {
            continue;
        }
        queue.push_back((prev_section, prev_index));
    }

    while let Some((check_section, check_index)) = queue.pop_front() {
        if can_line_node_be_removed(&sections[check_section][check_index], sections) {
            sections[check_section][check_index].is_removed = true;
            let predecessors = sections[check_section][check_index].prev.clone();
            for (prev_section, prev_index) in predecessors {
                if sections[prev_section][prev_index].is_removed {
                    continue;
                }
                queue.push_back((prev_section, prev_index));
            }
        }
    }
}

/// Port of canonical `filter_vibrating_extrusions` (`Fill/Fill.cpp`).
///
/// Removes runs of short sections that would vibrate the extruder: a short line
/// is removable once more than `MIN_DEPTH_FOR_LINE_REMOVING` short lines precede
/// it, or when it neither touches a long line through a propagated initial line
/// nor continues into a live neighbour in the next section.
fn filter_vibrating_extrusions(lines_sections: Vec<Vec<SectionLine>>) -> Vec<Vec<SectionLine>> {
    let mut sections: Vec<Vec<LineNode>> = lines_sections
        .iter()
        .map(|lines| lines.iter().map(|line| LineNode::new(*line)).collect())
        .collect();

    // Precalculate, for each node, which nodes in the previous and next section
    // it overlaps in y (`are_lines_overlapping_in_y_axes`).
    for section in 0..sections.len().saturating_sub(1) {
        let pairs: Vec<(usize, usize)> = {
            let current = &sections[section];
            let next = &sections[section + 1];
            let mut pairs = Vec::new();
            for (next_index, next_node) in next.iter().enumerate() {
                for (current_index, current_node) in current.iter().enumerate() {
                    if are_lines_overlapping_in_y_axes(current_node.line, next_node.line) {
                        pairs.push((current_index, next_index));
                    }
                }
            }
            pairs
        };
        for (current_index, next_index) in pairs {
            sections[section][current_index]
                .next
                .push((section + 1, next_index));
            sections[section + 1][next_index]
                .prev
                .push((section, current_index));
        }
    }

    for initial_section in 0..sections.len() {
        // Start from non-removed short lines.
        for index in 0..sections[initial_section].len() {
            if sections[initial_section][index].is_removed
                || !sections[initial_section][index].is_short()
            {
                continue;
            }
            let touches = is_touching_long_lines_in_previous_layer(
                &sections[initial_section][index],
                &sections,
            );
            let node = &mut sections[initial_section][index];
            node.reset_state();
            node.total_short_lines = 1;
            node.initial_touches_long_lines = touches;
            node.initialized = true;
        }

        for propagation_section in initial_section..sections.len() {
            if propagation_section + 1 < sections.len() {
                for node in sections[propagation_section + 1].iter_mut() {
                    node.reset_state();
                }
            }

            for index in 0..sections[propagation_section].len() {
                if sections[propagation_section][index].is_removed
                    || !sections[propagation_section][index].initialized
                {
                    continue;
                }
                let next_neighbours = sections[propagation_section][index].next.clone();
                for (next_section, next_index) in next_neighbours {
                    if sections[next_section][next_index].is_removed {
                        continue;
                    }
                    let is_short_line = sections[next_section][next_index].is_short();
                    let propagation = &sections[propagation_section][index];
                    let is_skip_allowed = propagation.min_skips_taken < MAX_SKIPS_ALLOWED;
                    if !is_short_line && !is_skip_allowed {
                        continue;
                    }
                    let neighbour_total_short_lines =
                        propagation.total_short_lines + i32::from(is_short_line);
                    let neighbour_min_skips_taken =
                        propagation.min_skips_taken + i32::from(!is_short_line);
                    let initial_touches = propagation.initial_touches_long_lines;

                    let neighbour = &mut sections[next_section][next_index];
                    if neighbour.initialized {
                        // Canonical maximizes the possibility of removal.
                        neighbour.min_skips_taken =
                            neighbour.min_skips_taken.max(neighbour_total_short_lines);
                        neighbour.min_skips_taken =
                            neighbour.min_skips_taken.min(neighbour_min_skips_taken);
                        if neighbour.initial_touches_long_lines {
                            neighbour.initial_touches_long_lines = initial_touches;
                        }
                    } else {
                        neighbour.total_short_lines = neighbour_total_short_lines;
                        neighbour.min_skips_taken = neighbour_min_skips_taken;
                        neighbour.initial_touches_long_lines = initial_touches;
                        neighbour.initialized = true;
                    }
                }

                if can_line_node_be_removed(&sections[propagation_section][index], &sections) {
                    sections[propagation_section][index].is_removed = true;
                    propagate_line_node_remove(propagation_section, index, &mut sections);
                }
            }
        }
    }

    sections
        .into_iter()
        .map(|section| {
            section
                .into_iter()
                .filter(|node| !node.is_removed)
                .map(|node| node.line)
                .collect()
        })
        .collect()
}

/// Axis-aligned bounds in scaled integer units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Bounds {
    min: Point2,
    max: Point2,
}

fn extents(polygons: &[ExPolygon]) -> Option<Bounds> {
    let mut bounds: Option<Bounds> = None;
    for expolygon in polygons {
        for ring in std::iter::once(&expolygon.contour).chain(expolygon.holes.iter()) {
            for point in &ring.points {
                bounds = Some(match bounds {
                    None => Bounds {
                        min: *point,
                        max: *point,
                    },
                    Some(current) => Bounds {
                        min: Point2 {
                            x: current.min.x.min(point.x),
                            y: current.min.y.min(point.y),
                        },
                        max: Point2 {
                            x: current.max.x.max(point.x),
                            y: current.max.y.max(point.y),
                        },
                    },
                });
            }
        }
    }
    bounds.filter(|bounds| bounds.min.x < bounds.max.x && bounds.min.y < bounds.max.y)
}

/// Canonical `polygons_rotate`: rotate every point about the origin with
/// `Point::rotate`, i.e. `x' = round(cos·x − sin·y)`, `y' = round(cos·y + sin·x)`.
fn rotate_expolygons(polygons: &mut [ExPolygon], angle: f64) {
    if angle == 0.0 {
        return;
    }
    let cos_a = angle.cos();
    let sin_a = angle.sin();
    for expolygon in polygons {
        rotate_polygon(&mut expolygon.contour, cos_a, sin_a);
        for hole in &mut expolygon.holes {
            rotate_polygon(hole, cos_a, sin_a);
        }
    }
}

fn rotate_polygon(polygon: &mut Polygon, cos_a: f64, sin_a: f64) {
    for point in &mut polygon.points {
        let x = point.x as f64;
        let y = point.y as f64;
        point.x = (cos_a * x - sin_a * y).round() as i64;
        point.y = (cos_a * y + sin_a * x).round() as i64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use slicer_ir::UNITS_PER_MM;

    fn short_line(y: i64) -> SectionLine {
        SectionLine {
            a: Point2 { x: 0, y },
            b: Point2 { x: 0, y: y + 200 },
        }
    }

    fn long_line(y: i64) -> SectionLine {
        SectionLine {
            a: Point2 { x: 0, y },
            b: Point2 {
                x: 0,
                y: y + (MAX_LINE_LENGTH_TO_FILTER_MM * UNITS_PER_MM) as i64 + 1000,
            },
        }
    }

    fn removed_count(sections: &[Vec<SectionLine>], filtered: &[Vec<SectionLine>]) -> usize {
        sections.iter().map(|section| section.len()).sum::<usize>()
            - filtered.iter().map(|section| section.len()).sum::<usize>()
    }

    /// Canonical `filter_vibrating_extrusions`: a long line can never be
    /// removed (`can_line_note_be_removed` requires `length < 4 mm`).
    #[test]
    fn filter_keeps_every_long_section() {
        let sections = vec![vec![long_line(0)], vec![long_line(0)], vec![long_line(0)]];
        let filtered = filter_vibrating_extrusions(sections.clone());
        assert_eq!(filtered.len(), sections.len());
        assert_eq!(removed_count(&sections, &filtered), 0);
        for (before, after) in sections.iter().zip(filtered.iter()) {
            assert_eq!(before, after);
        }
    }

    /// Canonical `can_line_note_be_removed`'s second clause: a run of short
    /// sections that never touches a long line has no live neighbour past its
    /// end, so the last node is removable and `propagate_line_node_remove` walks
    /// the removal back through the whole run.
    #[test]
    fn filter_removes_a_five_short_run_with_no_long_neighbour() {
        let sections = vec![
            vec![short_line(0)],
            vec![short_line(0)],
            vec![short_line(0)],
            vec![short_line(0)],
            vec![short_line(0)],
        ];
        let filtered = filter_vibrating_extrusions(sections.clone());
        assert_eq!(removed_count(&sections, &filtered), 5);
        assert!(filtered.iter().all(Vec::is_empty));
    }

    /// Canonical `can_line_note_be_removed`'s depth clause: a short run flanked
    /// by long lines is protected up to `MIN_DEPTH_FOR_LINE_REMOVING` short
    /// lines (the test is `total_short_lines > 5`), so five survive and six
    /// start removing. The exact number removed inside a longer interior run is
    /// order-dependent because canonical's per-initial-section state
    /// propagation leaves stale `initial_touches_long_lines` values behind, so
    /// only the threshold behaviour is asserted.
    #[test]
    fn filter_depth_threshold_is_six_interior_short_sections() {
        let build = |short_count: usize| {
            let mut sections = vec![vec![long_line(0)]];
            for _ in 0..short_count {
                sections.push(vec![short_line(1000)]);
            }
            sections.push(vec![long_line(0)]);
            sections
        };

        let five = build(5);
        let filtered = filter_vibrating_extrusions(five.clone());
        assert_eq!(
            removed_count(&five, &filtered),
            0,
            "five interior short sections are at the threshold, not over it"
        );

        let six = build(6);
        let filtered = filter_vibrating_extrusions(six.clone());
        let removed = removed_count(&six, &filtered);
        assert!(
            removed > 0,
            "six interior short sections exceed MIN_DEPTH_FOR_LINE_REMOVING"
        );
        assert!(removed <= 6);
    }

    /// A short section between long ones survives: `is_touching_long_lines_in_previous_layer`
    /// marks it, so `can_line_note_be_removed`'s second clause is false.
    #[test]
    fn filter_keeps_a_short_section_flanked_by_long_sections() {
        let sections = vec![
            vec![long_line(0)],
            vec![short_line(200)],
            vec![long_line(0)],
        ];
        let filtered = filter_vibrating_extrusions(sections.clone());
        assert_eq!(removed_count(&sections, &filtered), 0);
    }

    #[test]
    fn are_lines_overlapping_in_y_axes_covers_touching_bounds() {
        let first = SectionLine {
            a: Point2 { x: 0, y: 0 },
            b: Point2 { x: 0, y: 100 },
        };
        let second = SectionLine {
            a: Point2 { x: 0, y: 100 },
            b: Point2 { x: 0, y: 200 },
        };
        assert!(are_lines_overlapping_in_y_axes(first, second));
        assert!(are_lines_overlapping_in_y_axes(second, first));
        let apart = SectionLine {
            a: Point2 { x: 0, y: 101 },
            b: Point2 { x: 0, y: 200 },
        };
        assert!(!are_lines_overlapping_in_y_axes(first, apart));
    }
}
