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
