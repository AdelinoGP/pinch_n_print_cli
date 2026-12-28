// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Fill/FillBase.cpp +
// src/libslic3r/VariableWidth.cpp + src/libslic3r/libslic3r.h
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! The width band, the medial axis and the `erGapFill` emission of canonical
//! `Fill::_create_gap_fill` (`FillBase.cpp`).
//!
//! Sequence, exactly as canonical writes it:
//!
//! 1. `min = 0.2 * spacing * (1 - INSET_OVERLAP_TOLERANCE)`,
//!    `max = 2 * spacing`, with `INSET_OVERLAP_TOLERANCE = 0.4` from
//!    `libslic3r.h` (`static constexpr double INSET_OVERLAP_TOLERANCE = 0.4;`).
//! 2. `gaps = diff(open(U, min/2), offset2(U, -max/2, +max/2 +
//!    ClipperSafetyOffset))`: the uncovered part whose width falls in the band.
//!    `ClipperSafetyOffset` is 10 nm, i.e. `0.1` port units — sub-unit, so the
//!    port adds 0 and records the equivalence (D8).
//! 3. `gap.simplify(SCALED_RESOLUTION * 0.1)` before the medial axis. On
//!    OrcaSlicer's 1 nm grid that expression is 1250 nm; a port unit is 100 nm,
//!    so the same physical tolerance is
//!    [`GAP_SIMPLIFY_TOLERANCE_UNITS`] = 12.5 port units, which is the value
//!    `packet.spec.md` names.
//! 4. `medial_axis(gap, min, max)`.
//! 5. drop chains shorter than `filter_out_gap_fill` (`remove_if` inside
//!    `_create_gap_fill`, reading `params.config.filter_out_gap_fill`).
//! 6. `variable_width(thick_polyline)` → `thick_polyline_to_extrusion_paths_2`
//!    with `scale_(0.05)` grouping and `flow.with_width(w + height *
//!    (1 - 0.25 * PI))`.

use slicer_core::variable_width::thick_polyline_to_extrusion_paths_2;
use slicer_core::{flow, polygon_ops};
use slicer_ir::{
    ExPolygon, ExtrusionPath3D, ExtrusionRole, Point2WithWidth, Point3WithWidth, ThickPolyline,
};

/// `INSET_OVERLAP_TOLERANCE` (`libslic3r.h`): the fraction of the bead width a
/// perimeter inset already overlaps, which is why the minimum gap width is
/// `0.2 * spacing * (1 - 0.4)` and not `0.2 * spacing`.
pub const INSET_OVERLAP_TOLERANCE: f32 = 0.4;

/// Canonical `DefaultMiterLimit` (`ClipperUtils.hpp`) used by `opening_ex` and
/// `offset2_ex`.
const DEFAULT_MITER_LIMIT: f64 = 3.0;

/// Canonical post-gap simplification tolerance in port units.
///
/// `_create_gap_fill` simplifies each gap with `SCALED_RESOLUTION * 0.1`
/// before running the medial axis. On the 1 nm canonical grid that is
/// `12.5 * 0.1 * 1000 nm = 1250 nm`, i.e. 12.5 port units on the 100 nm grid,
/// which is the value this packet's packet.spec names.
pub const GAP_SIMPLIFY_TOLERANCE_UNITS: f64 = 12.5;

/// Canonical `thick_polyline_to_extrusion_paths_2` grouping tolerance:
/// `scale_(0.05)` at the 1 nm canonical scale, i.e. 0.05 mm.
pub const WIDTH_GROUP_TOLERANCE_MM: f64 = 0.05;

/// The `[min, max]` width band, in millimetres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BandLimits {
    /// `min = 0.2 * spacing * (1 - INSET_OVERLAP_TOLERANCE)`.
    pub min: f32,
    /// `max = 2 * spacing`.
    pub max: f32,
}

impl BandLimits {
    /// Derive the band from the resolved role width and this layer's
    /// `flow.height()`.
    ///
    /// `spacing = width - height * (1 - PI/4)` is canonical
    /// `Flow::spacing()` (`slicer_core::flow::line_width_to_spacing`). A
    /// non-positive width or spacing is fatal: canonical never sees one
    /// because the host expands the width keys first.
    pub fn from_role_width(role_width_mm: f32, layer_height_mm: f32) -> Result<Self, String> {
        if !(role_width_mm > 0.0) || !role_width_mm.is_finite() {
            return Err(format!(
                "resolved role line width must be positive, got {role_width_mm}"
            ));
        }
        let spacing = flow::line_width_to_spacing(role_width_mm, layer_height_mm)
            .map_err(|error| error.to_string())?;
        Ok(Self {
            min: 0.2 * spacing * (1.0 - INSET_OVERLAP_TOLERANCE),
            max: 2.0 * spacing,
        })
    }
}

/// Canonical `gaps = diff(open(U, min/2), offset2(U, -max/2, +max/2))`.
pub fn band_gaps(uncovered: &[ExPolygon], limits: BandLimits) -> Vec<ExPolygon> {
    if uncovered.is_empty() {
        return Vec::new();
    }
    let half_min = f64::from(limits.min) / 2.0;
    let half_max = f64::from(limits.max) / 2.0;
    let opened_min = polygon_ops::opening_ex(
        uncovered,
        half_min,
        polygon_ops::OffsetJoinType::Miter,
        DEFAULT_MITER_LIMIT,
    );
    if opened_min.is_empty() {
        return Vec::new();
    }
    let opened_max = polygon_ops::offset2_ex(
        uncovered,
        -half_max,
        half_max,
        polygon_ops::OffsetJoinType::Miter,
        DEFAULT_MITER_LIMIT,
    );
    polygon_ops::difference_ex(&opened_min, &opened_max)
}

/// Run the medial axis over one band gap and emit canonical `erGapFill` paths.
///
/// The returned paths carry `role = ExtrusionRole::GapFill`, `speed_factor =
/// 1.0` (`gap_infill_speed` reaches the emitter directly), no tool override and
/// no order lock, with every point stamped at `z_mm` and `flow_factor = 1.0`.
pub fn gap_paths_for_gap(
    gap: &ExPolygon,
    limits: BandLimits,
    filter_out_gap_fill_mm: f32,
    layer_height_mm: f32,
    z_mm: f32,
) -> Vec<ExtrusionPath3D> {
    let simplified =
        slicer_sdk::contour_resolution::douglas_peucker(gap, GAP_SIMPLIFY_TOLERANCE_UNITS);
    let axes = match slicer_sdk::host::medial_axis(&simplified, limits.min, limits.max) {
        Ok(axes) => axes,
        Err(error) => {
            slicer_sdk::host::log_warn(&format!(
                "medial-axis-failed fixture=infill_gap_fill error={error}"
            ));
            return Vec::new();
        }
    };
    let mut out = Vec::new();
    for axis in axes {
        if axis.points.len() < 2 {
            continue;
        }
        if thick_length_mm(&axis) < f64::from(filter_out_gap_fill_mm) {
            continue;
        }
        out.extend(extrusion_paths_from_thick_polyline(
            &axis,
            layer_height_mm,
            z_mm,
        ));
    }
    out
}

/// Total length of a `ThickPolyline` in millimetres (its points are already
/// millimetres — see `slicer_core::medial_axis`).
pub fn thick_length_mm(polyline: &ThickPolyline) -> f64 {
    polyline
        .points
        .windows(2)
        .map(|pair| {
            let dx = f64::from(pair[1].x) - f64::from(pair[0].x);
            let dy = f64::from(pair[1].y) - f64::from(pair[0].y);
            dx.hypot(dy)
        })
        .sum()
}

/// Canonical `thick_polyline_to_extrusion_paths_2`: constant-width groups,
/// each with `flow.with_width(w_mean + height * (1 - 0.25 * PI))`.
fn extrusion_paths_from_thick_polyline(
    thick: &ThickPolyline,
    layer_height_mm: f32,
    z_mm: f32,
) -> Vec<ExtrusionPath3D> {
    thick_polyline_to_extrusion_paths_2(thick, WIDTH_GROUP_TOLERANCE_MM, layer_height_mm)
        .into_iter()
        .filter(|group| group.len() >= 2)
        .map(|group| ExtrusionPath3D {
            points: group
                .iter()
                .map(|point: &Point2WithWidth| Point3WithWidth {
                    x: point.x,
                    y: point.y,
                    z: z_mm,
                    width: point.width,
                    flow_factor: 1.0,
                    overhang_quartile: None,
                    dist_to_top_mm: 0.0,
                    overhang_distance_mm: None,
                })
                .collect(),
            role: ExtrusionRole::GapFill,
            speed_factor: 1.0,
            tool_index: None,
            order_lock: None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::BandLimits;
    use slicer_core::flow;

    /// AC-1 / AC-12 band derivation: `s = w - h(1 - PI/4)`,
    /// `min = 0.12 s`, `max = 2 s`.
    #[test]
    fn band_limits_match_the_hand_derivation() {
        let limits = BandLimits::from_role_width(0.4, 0.2).expect("valid width");
        let spacing = flow::line_width_to_spacing(0.4, 0.2).expect("positive spacing");
        assert!((spacing - 0.357080).abs() < 1e-6, "spacing {spacing}");
        assert!((limits.min - 0.042850).abs() < 1e-6, "min {}", limits.min);
        assert!((limits.max - 0.714159).abs() < 1e-6, "max {}", limits.max);

        let at_h03 = BandLimits::from_role_width(0.4, 0.3).expect("valid width");
        assert!(
            (at_h03.min - 0.040274).abs() < 1e-6,
            "min at h=0.3 {}",
            at_h03.min
        );
    }

    /// A non-positive width or spacing is rejected rather than producing a
    /// negative band.
    #[test]
    fn band_limits_reject_a_non_positive_width() {
        assert!(BandLimits::from_role_width(0.0, 0.2).is_err());
        assert!(BandLimits::from_role_width(-0.4, 0.2).is_err());
        // A width below the rounded-cross-section allowance has non-positive
        // spacing, so there is no band to derive.
        assert!(BandLimits::from_role_width(0.02, 0.2).is_err());
    }
}
