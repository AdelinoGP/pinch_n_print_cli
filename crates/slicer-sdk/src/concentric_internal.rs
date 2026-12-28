// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Fill/FillConcentricInternal.cpp,
// src/libslic3r/Fill/FillConcentric.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Shared Arachne concentric-fill parameter builder.
//!
//! `concentric_arachne_params` is the single shared builder consumed by both
//! packet 14's `concentric-infill` (`FillConcentric`, passing
//! `wall_transition_length_mm = 1.0 * nozzle_mm`) and packet 64's narrow
//! internal-solid concentric fill (`FillConcentricInternal`, passing `0.4`).

use crate::host::ArachneParams;
use slicer_core::perimeter_utils::WallSequence;

/// Build the canonical `WallToolPathsParams` -> [`ArachneParams`] table shared
/// by `FillConcentric` and `FillConcentricInternal`.
///
/// Canonical fills construct `WallToolPaths(polygons, min_spacing, min_spacing,
/// loops_count, 0, layer_height, input_params)` with the fields below; only
/// `wall_transition_length` differs between the two callers, so it is an
/// argument. `wall_sequence` is fixed to [`WallSequence::InnerOuter`]
/// (`ArachneParams::default()`'s value; canonical has no wall-sequence input
/// to `WallToolPathsParams`).
#[must_use]
pub fn concentric_arachne_params(
    min_spacing_mm: f64,
    nozzle_mm: f64,
    layer_height_mm: f64,
    loops_count: u32,
    wall_transition_length_mm: f64,
) -> ArachneParams {
    let defaults = ArachneParams::default();
    ArachneParams {
        optimal_width: min_spacing_mm,
        preferred_bead_width_outer: min_spacing_mm,
        max_bead_count: loops_count.saturating_mul(2),
        distribution_count: 1,
        transition_filter_dist: 0.25 * nozzle_mm,
        min_central_distance: 0.0,
        min_length_factor: 0.5,
        min_width: min_spacing_mm,
        print_thin_walls: true,
        min_feature_size: 0.25 * nozzle_mm,
        min_bead_width: 0.85 * nozzle_mm,
        layer_height: layer_height_mm,
        wall_transition_length: wall_transition_length_mm,
        wall_transition_angle: 10.0_f64.to_radians(),
        initial_layer_min_bead_width: 0.85 * nozzle_mm,
        outer_wall_offset: 0.0,
        is_initial_layer: false,
        is_bottom_layer: false,
        is_topmost_layer: false,
        smallest_line_segment_squared: 0.25,
        allowed_error_distance_squared: 0.000625,
        maximum_extrusion_area_deviation: defaults.maximum_extrusion_area_deviation,
        wall_sequence: WallSequence::InnerOuter,
    }
}

/// Inputs of one `FillConcentricInternal::fill_surface_extrusion` call.
///
/// `seam_origin` is the object's XY bounding-box centre in world millimetres —
/// canonical `last_pos = Point(0, 0)` in the centred object frame
/// (`Print.hpp`'s `trafo_centered()` pretranslates every object by
/// `-m_center_offset`). The holder resolves it once per object through
/// `slicer_sdk::host::object_bounds`; this fill performs no host read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConcentricInternalParams {
    /// Canonical `fill.params.spacing` (mm).
    pub spacing_mm: f64,
    /// `fill.params.layer_height` (mm).
    pub layer_height_mm: f64,
    /// The region's nozzle diameter (mm); canonical uses the minimum over all
    /// extruders (ticket 265).
    pub nozzle_diameter_mm: f64,
    /// Canonical `loop_clipping` = resolved `seam_gap` (absolute mm).
    pub loop_clipping_mm: f64,
    /// Canonical fixed `last_pos`, in world scaled units.
    pub seam_origin: slicer_ir::Point2,
    /// Layer Z for the emitted paths.
    pub z: f32,
}

/// Port of canonical `FillConcentricInternal::fill_surface_extrusion`
/// (`Fill/FillConcentricInternal.cpp`) for one narrow ExPolygon.
///
/// Canonical fills `no_overlap_expolygons ∩ N`; the port's buckets are already
/// no-overlap (packet 63 D4.1), so the domain is `N`. The Arachne call takes the
/// first tuple element (`getToolPaths()`, not `inner_contour`), each closed line
/// is rotated to start at the vertex nearest the fixed `last_pos`, every end is
/// clipped by `loop_clipping`, and the surviving polylines are ordered with
/// `chain_points` (`reorder_by_shortest_traverse`) before the width grouping.
///
/// The returned paths carry `role = InternalSolidInfill` and `order_lock =
/// None`; the caller assigns one order-lock tag per call, which is canonical
/// `coll_nosort->no_sort` (ADR-0062).
pub fn fill_concentric_internal(
    narrow: &slicer_ir::ExPolygon,
    params: &ConcentricInternalParams,
) -> Result<Vec<slicer_ir::ExtrusionPath3D>, String> {
    use slicer_core::shortest_path::chain_points;
    use slicer_core::variable_width::{
        clip_end, thick_polyline_to_extrusion_paths_2, to_thick_polyline,
    };
    use slicer_ir::{ExtrusionPath3D, ThickPolyline};

    /// Canonical `thick_polyline_to_extrusion_paths_2` width tolerance (mm).
    const WIDTH_TOLERANCE_MM: f64 = 0.05;

    let spacing_units = slicer_ir::mm_to_units_truncating(params.spacing_mm);
    if spacing_units <= 0 {
        return Ok(Vec::new());
    }

    // `loops_count = max(bbox_w, bbox_h) / min_spacing + 1`, integer division.
    // It is a cap only; the 1 nm versus 100 nm rounding is an equivalence.
    let (mut min_x, mut max_x) = (i64::MAX, i64::MIN);
    let (mut min_y, mut max_y) = (i64::MAX, i64::MIN);
    for point in &narrow.contour.points {
        min_x = min_x.min(point.x);
        max_x = max_x.max(point.x);
        min_y = min_y.min(point.y);
        max_y = max_y.max(point.y);
    }
    let loops_count = ((max_x - min_x).max(max_y - min_y) / spacing_units + 1).max(1) as u32;

    let arachne_params = concentric_arachne_params(
        params.spacing_mm,
        params.nozzle_diameter_mm,
        params.layer_height_mm,
        loops_count,
        // `FillConcentricInternal` hardcodes `wall_transition_length = 0.4`.
        0.4,
    );
    let (lines, _inner_contour) =
        match crate::host::generate_arachne_walls(std::slice::from_ref(narrow), &arachne_params) {
            Ok(result) => result,
            // Canonical `WallToolPaths::generate` returns empty toolpaths when
            // the preprocessed outline has non-positive area (e.g. a tiny
            // opening sliver from `split_solid_surface`); it is not an error.
            Err(message) if message == "EmptyAfterPreprocess" => return Ok(Vec::new()),
            Err(message) => return Err(message),
        };

    let seam_origin_mm = (
        f64::from(slicer_ir::units_to_mm(params.seam_origin.x)),
        f64::from(slicer_ir::units_to_mm(params.seam_origin.y)),
    );

    let mut thick_paths: Vec<ThickPolyline> = Vec::new();
    for line in &lines {
        if line.junctions.is_empty() {
            continue;
        }
        let mut thick = to_thick_polyline(line);
        if line.is_closed {
            if let (Some(first), Some(last)) =
                (thick.points.first().copied(), thick.points.last().copied())
            {
                if first.x == last.x && first.y == last.y && first.width == last.width {
                    let index = nearest_point_index(&thick, seam_origin_mm);
                    rotate_to_index(&mut thick, index);
                }
            }
        }
        thick_paths.push(thick);
    }

    let mut clipped: Vec<ThickPolyline> = Vec::new();
    for mut thick in thick_paths {
        clip_end(&mut thick, params.loop_clipping_mm);
        // Canonical `Polyline::is_valid()`: fewer than two points is dropped.
        if clipped_len_ok(&thick) {
            clipped.push(thick);
        }
    }
    if clipped.is_empty() {
        return Ok(Vec::new());
    }

    let starts: Vec<slicer_ir::Point2> = clipped
        .iter()
        .map(|thick| {
            let point = thick.points[0];
            slicer_ir::Point2::from_mm(point.x, point.y)
        })
        .collect();
    let order = chain_points(&starts, None);

    let mut paths: Vec<ExtrusionPath3D> = Vec::new();
    for index in order {
        let groups = thick_polyline_to_extrusion_paths_2(
            &clipped[index],
            WIDTH_TOLERANCE_MM,
            params.layer_height_mm as f32,
        );
        for group in groups {
            if group.len() < 2 {
                continue;
            }
            let points = group
                .into_iter()
                .map(|point| slicer_ir::Point3WithWidth {
                    x: point.x,
                    y: point.y,
                    z: params.z,
                    width: point.width,
                    flow_factor: 1.0,
                    overhang_quartile: None,
                    dist_to_top_mm: 0.0,
                    overhang_distance_mm: None,
                })
                .collect();
            paths.push(ExtrusionPath3D {
                points,
                role: slicer_ir::ExtrusionRole::InternalSolidInfill,
                speed_factor: 1.0,
                tool_index: None,
                order_lock: None,
            });
        }
    }
    Ok(paths)
}

fn clipped_len_ok(thick: &slicer_ir::ThickPolyline) -> bool {
    thick.points.len() >= 2
}

/// Canonical `Point::nearest_point_index` against the fixed `last_pos`.
fn nearest_point_index(thick: &slicer_ir::ThickPolyline, target: (f64, f64)) -> usize {
    let mut best_index = 0usize;
    let mut best_distance = f64::MAX;
    for (index, point) in thick.points.iter().enumerate() {
        let dx = f64::from(point.x) - target.0;
        let dy = f64::from(point.y) - target.1;
        let distance = dx * dx + dy * dy;
        if distance < best_distance {
            best_distance = distance;
            best_index = index;
        }
    }
    best_index
}

/// Rotate a closed thick polyline so it starts at `index`, keeping the closing
/// repeat (canonical pops the duplicated point, rotates both `points` and
/// `width`, then re-appends the first point).
fn rotate_to_index(thick: &mut slicer_ir::ThickPolyline, index: usize) {
    if index == 0 || index + 1 >= thick.points.len() {
        return;
    }
    thick.points.pop();
    thick.points.rotate_left(index);
    let first = thick.points[0];
    thick.points.push(first);
}
