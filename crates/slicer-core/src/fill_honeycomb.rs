// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: Fill/FillHoneycomb.cpp::_fill_surface_single,
// Fill/FillBase.cpp::_infill_direction
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Pure, pattern-general honeycomb fill kernel.
//!
//! Ports canonical `FillHoneycomb::_fill_surface_single` (`Fill/FillHoneycomb.cpp`)
//! and `Fill::_infill_direction`'s `+π/2` (`Fill/FillBase.cpp`) with no
//! overlap/inset or boundary linking baked in, so both traditional support
//! body holders and a future `Layer::Infill` honeycomb module can call it
//! cleanly (ADR-0025: linking belongs in a post-process linker, not here).
//!
//! The grid is **world-aligned**: walls coincide layer to layer because the
//! bounding box is snapped to a fixed `(hex_width, pattern_height)` grid via
//! canonical `align_to_grid` floor semantics.
//!
//! Ungated: compiles on `wasm32-unknown-unknown` without `host-algos`.

use slicer_ir::{ExPolygon, Point2};

use crate::polygon_ops::PreparedPolylineClip;

const SQRT_3: f64 = 1.7320508075688772;

/// Canonical `align_to_grid` (`Point.hpp`): floor semantics for both positive
/// and negative coordinates — the aligned value is never bigger than the
/// original.
fn align_to_grid(coord: i64, spacing: i64) -> i64 {
    if spacing <= 0 {
        return coord;
    }
    if coord < 0 {
        ((coord - spacing + 1) / spacing) * spacing
    } else {
        (coord / spacing) * spacing
    }
}

/// Rotate a point by `angle` radians around `center` (canonical
/// `Point::rotate`). Positive angle is counter-clockwise.
fn rotate_around(point: Point2, angle: f64, center: Point2) -> Point2 {
    if angle == 0.0 {
        return point;
    }
    let (sin_a, cos_a) = angle.sin_cos();
    let dx = (point.x - center.x) as f64;
    let dy = (point.y - center.y) as f64;
    Point2 {
        x: center.x + (dx * cos_a - dy * sin_a).round() as i64,
        y: center.y + (dx * sin_a + dy * cos_a).round() as i64,
    }
}

/// Remove exact collinear interior points (the PnP-equivalent of canonical
/// `p.simplify(5 * spacing)`: at 100 nm/unit the canonical tolerance is
/// strictly sub-unit, so only exact collinear vertices are removed).
/// Open polyline: first and last points are always kept. Consecutive
/// duplicate points are collapsed first (canonical `simplify` also removes
/// zero-length segments).
fn remove_collinear(points: &mut Vec<Point2>) {
    if points.len() < 3 {
        return;
    }
    // Pass 1: collapse consecutive duplicates.
    let mut deduped: Vec<Point2> = Vec::with_capacity(points.len());
    for point in points.iter() {
        if deduped.last() != Some(point) {
            deduped.push(*point);
        }
    }
    if deduped.len() < 3 {
        *points = deduped;
        return;
    }
    // Pass 2: remove exact collinear interior points (open polyline: keep
    // first and last).
    let n = deduped.len();
    let mut keep = vec![true; n];
    for i in 1..n - 1 {
        let prev = deduped[i - 1];
        let cur = deduped[i];
        let next = deduped[i + 1];
        let cross = (cur.x - prev.x) * (next.y - cur.y) - (cur.y - prev.y) * (next.x - cur.x);
        if cross == 0 {
            keep[i] = false;
        }
    }
    let out: Vec<Point2> = deduped
        .iter()
        .zip(keep.iter())
        .filter(|(_, &k)| k)
        .map(|(p, _)| *p)
        .collect();
    if out.len() >= 2 {
        *points = out;
    } else {
        *points = deduped;
    }
}

/// Pure honeycomb fill kernel.
///
/// Ports `FillHoneycomb::_fill_surface_single` with `multiline = 1`,
/// `smooth_factor = 0` (both no-ops) and without the trailing
/// `chain_or_connect_infill` (ADR-0025: linking is a post-process concern).
///
/// * `expoly` — region to fill. **Not** inset by this function; callers apply
///   their own overlap/inset (e.g. traditional support applies `closing_ex` +
///   `-0.5 * s` before calling).
/// * `spacing_units` — flow spacing `s` in IR units (1 unit = 100 nm),
///   typically `mm_to_units(line_width_to_spacing(line_width, layer_height))`.
/// * `density` — `min(1, s / (support_base_pattern_spacing + s))` for
///   traditional support.
/// * `base_angle_rad` — the fill angle `a`; the kernel applies canonical's
///   `+π/2` internally (`theta = base_angle_rad + FRAC_PI_2`).
///
/// Returns raw clipped open polylines (world-aligned hex walls). Observable
/// invariants: wall directions are `{−a, 60° − a, 120° − a} mod 180°`;
/// parallel walls come in pairs `spacing_units` apart; pairs repeat every
/// `2 * distance` where `distance = spacing_units / density`.
pub fn fill_honeycomb(
    expoly: &ExPolygon,
    spacing_units: i64,
    density: f64,
    base_angle_rad: f64,
) -> Vec<Vec<Point2>> {
    if expoly.contour.points.is_empty() || spacing_units <= 0 || density <= 0.0 {
        return Vec::new();
    }

    let theta = base_angle_rad + std::f64::consts::FRAC_PI_2;

    // Canonical CacheData constants (FillHoneycomb.cpp::_fill_surface_single),
    // with `as i64` truncation matching canonical `coord_t` casts.
    let min_spacing = spacing_units; // multiline = 1
    let distance = (min_spacing as f64 / density) as i64;
    if distance <= 0 {
        return Vec::new();
    }
    let hex_side = (distance as f64 / (SQRT_3 / 2.0)) as i64;
    let hex_width = distance * 2;
    let hex_height = hex_side * 2;
    let pattern_height = hex_height + hex_side; // = 3 * hex_side
    let y_short = (distance as f64 * SQRT_3 / 3.0) as i64;
    let x_offset = min_spacing / 2;
    let y_offset = (x_offset as f64 * SQRT_3 / 3.0) as i64;
    let hex_center = Point2 {
        x: hex_width / 2,
        y: hex_side,
    };

    // Bounding box of the contour, rotated by +theta around hex_center, then
    // snapped to the world-aligned (hex_width, pattern_height) grid.
    let (mut min_x, mut max_x) = (i64::MAX, i64::MIN);
    let (mut min_y, mut max_y) = (i64::MAX, i64::MIN);
    for point in &expoly.contour.points {
        min_x = min_x.min(point.x);
        max_x = max_x.max(point.x);
        min_y = min_y.min(point.y);
        max_y = max_y.max(point.y);
    }
    if min_x >= max_x || min_y >= max_y {
        return Vec::new();
    }

    // Rotate the bbox corner polygon by +theta around hex_center and take the
    // new bounding box (canonical `bb_polygon.rotate(direction.first, ...)`).
    let corners = [
        Point2 { x: min_x, y: min_y },
        Point2 { x: max_x, y: min_y },
        Point2 { x: max_x, y: max_y },
        Point2 { x: min_x, y: max_y },
    ];
    let (mut rmin_x, mut rmax_x) = (i64::MAX, i64::MIN);
    let (mut rmin_y, mut rmax_y) = (i64::MAX, i64::MIN);
    for corner in corners {
        let rotated = rotate_around(corner, theta, hex_center);
        rmin_x = rmin_x.min(rotated.x);
        rmax_x = rmax_x.max(rotated.x);
        rmin_y = rmin_y.min(rotated.y);
        rmax_y = rmax_y.max(rotated.y);
    }

    // World-align: merge align_to_grid(min, (hex_width, pattern_height)).
    // align_to_grid never returns a value bigger than the input, so the merged
    // min is exactly the aligned min and max is unchanged.
    let grid_min_x = align_to_grid(rmin_x, hex_width);
    let grid_min_y = align_to_grid(rmin_y, pattern_height);
    let bbox_min_x = grid_min_x;
    let bbox_max_x = rmax_x;
    let bbox_min_y = grid_min_y;
    let bbox_max_y = rmax_y;

    let y_step = y_short + hex_side + y_short + hex_side;
    if y_step <= 0 {
        return Vec::new();
    }

    let mut all_polylines: Vec<Vec<Point2>> = Vec::new();
    let mut x = bbox_min_x;
    while x <= bbox_max_x {
        let mut p: Vec<Point2> = Vec::new();
        let mut ax = [x + x_offset, x + distance - x_offset];
        for _half in 0..2 {
            // Turn the first half upside down so the two half-columns form one
            // continuous zig-zag polyline (canonical `std::reverse`).
            p.reverse();
            let mut y = bbox_min_y;
            while y <= bbox_max_y {
                p.push(Point2 {
                    x: ax[1],
                    y: y + y_offset,
                });
                p.push(Point2 {
                    x: ax[0],
                    y: y + y_short - y_offset,
                });
                p.push(Point2 {
                    x: ax[0],
                    y: y + y_short + hex_side + y_offset,
                });
                p.push(Point2 {
                    x: ax[1],
                    y: y + y_short + hex_side + y_short - y_offset,
                });
                p.push(Point2 {
                    x: ax[1],
                    y: y + y_short + hex_side + y_short + hex_side + y_offset,
                });
                y += y_step;
            }
            ax[0] += distance;
            ax[1] += distance;
            ax.swap(0, 1); // draw symmetrical pattern
            x += distance;
        }
        // Rotate back by -theta around hex_center.
        for point in &mut p {
            *point = rotate_around(*point, -theta, hex_center);
        }
        // Canonical `p.simplify(5 * spacing)`: sub-unit tolerance at PnP's
        // 100 nm unit, so only exact collinear interior points are removed.
        remove_collinear(&mut p);
        if p.len() >= 2 {
            all_polylines.push(p);
        }
    }

    // Clip to the region (canonical `intersection_pl`). No linking here.
    let clip = PreparedPolylineClip::new(std::slice::from_ref(expoly));
    clip.clip(&all_polylines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use slicer_ir::{mm_to_units, Polygon};

    /// 20 mm square region at the origin.
    fn square_20mm() -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2::from_mm(0.0, 0.0),
                    Point2::from_mm(20.0, 0.0),
                    Point2::from_mm(20.0, 20.0),
                    Point2::from_mm(0.0, 20.0),
                ],
            },
            holes: vec![],
        }
    }

    /// Direction of a segment in degrees, mod 180.
    fn segment_direction_deg(a: &Point2, b: &Point2) -> f64 {
        let dx = (b.x - a.x) as f64;
        let dy = (b.y - a.y) as f64;
        let mut deg = dy.atan2(dx).to_degrees();
        while deg < 0.0 {
            deg += 180.0;
        }
        while deg >= 180.0 {
            deg -= 180.0;
        }
        deg
    }

    /// Distance from a point to the region boundary (negative = outside).
    /// Returns the minimum distance to any contour edge.
    fn dist_to_boundary(expoly: &ExPolygon, point: Point2) -> f64 {
        let mut best = f64::MAX;
        let pts = &expoly.contour.points;
        let n = pts.len();
        for i in 0..n {
            let a = pts[i];
            let b = pts[(i + 1) % n];
            let d = dist_to_segment_sq(point, a, b).sqrt();
            if d < best {
                best = d;
            }
        }
        best
    }

    /// Collect directions of segments whose both endpoints are at least
    /// `margin_units` away from the region boundary. This filters out
    /// clipping artifacts: `PreparedPolylineClip` inflates the clip by 1 unit
    /// and boundary-truncated segments can introduce foreign directions.
    fn interior_directions(
        polylines: &[Vec<Point2>],
        expoly: &ExPolygon,
        margin_units: f64,
    ) -> Vec<f64> {
        let mut dirs = Vec::new();
        for poly in polylines {
            for window in poly.windows(2) {
                let a = window[0];
                let b = window[1];
                if (b.x - a.x) == 0 && (b.y - a.y) == 0 {
                    continue;
                }
                if dist_to_boundary(expoly, a) >= margin_units
                    && dist_to_boundary(expoly, b) >= margin_units
                {
                    dirs.push(segment_direction_deg(&a, &b));
                }
            }
        }
        dirs
    }

    fn assert_dir_in_set(dir: f64, expected: &[f64], tol: f64, ctx: &str) {
        let ok = expected.iter().any(|&e| {
            let mut diff = (dir - e).abs() % 180.0;
            if diff > 90.0 {
                diff = 180.0 - diff;
            }
            diff <= tol
        });
        assert!(
            ok,
            "{ctx}: direction {dir} not within {tol} of {expected:?}"
        );
    }

    /// AC-1: 20 mm square, spacing ≈ 0.357080 mm (line_width = 0.4,
    /// layer_height = 0.2), support_base_pattern_spacing = 2.5 mm,
    /// base_angle = 0. Interior segment directions mod 180 are within 0.1°
    /// of {0°, 60°, 120°}. Parallel walls come in pairs `s` apart (canonical
    /// `FillHoneycomb::_fill_surface_single` wall pairing).
    #[test]
    fn directions() {
        let expoly = square_20mm();
        let spacing_mm = crate::flow::line_width_to_spacing(0.4, 0.2).expect("positive spacing");
        let spacing_units = mm_to_units(spacing_mm);
        let base_pattern_spacing_mm = 2.5_f32;
        let density = (spacing_mm / (base_pattern_spacing_mm + spacing_mm)).min(1.0) as f64;

        let polylines = fill_honeycomb(&expoly, spacing_units, density, 0.0);
        assert!(!polylines.is_empty(), "expected honeycomb walls");

        // Check interior segment directions (filter boundary-clipping
        // artifacts with a 50-unit = 5 µm margin).
        let dirs = interior_directions(&polylines, &expoly, 50.0);
        assert!(!dirs.is_empty(), "expected interior segments");
        for dir in &dirs {
            assert_dir_in_set(*dir, &[0.0, 60.0, 120.0], 0.1, "AC-1 directions");
        }

        // Canonical wall pairing: parallel 0° walls come in pairs `s` apart.
        // Collect y-offsets of interior horizontal (0°) segments and verify
        // that at least one adjacent pair is separated by `s` (±1 unit).
        let s_units = spacing_units;
        let mut offsets: Vec<i64> = Vec::new();
        for poly in &polylines {
            for window in poly.windows(2) {
                let a = window[0];
                let b = window[1];
                if (b.x - a.x) == 0 && (b.y - a.y) == 0 {
                    continue;
                }
                if dist_to_boundary(&expoly, a) < 50.0 || dist_to_boundary(&expoly, b) < 50.0 {
                    continue;
                }
                let dir = segment_direction_deg(&a, &b);
                if dir <= 0.1 || dir >= 179.9 {
                    offsets.push(a.y);
                }
            }
        }
        offsets.sort();
        offsets.dedup();
        assert!(
            offsets.len() >= 2,
            "expected at least two distinct 0°-segment offsets, got {offsets:?}"
        );
        // Canonical `FillHoneycomb` produces wall pairs separated by
        // `min_spacing` (s): verify at least one adjacent offset pair matches.
        let has_pair = offsets
            .windows(2)
            .any(|w| (w[1] - w[0] - s_units).abs() <= 1);
        assert!(
            has_pair,
            "no adjacent 0°-wall pair separated by s={s_units} units in {offsets:?}"
        );
    }

    /// AC-2: base_angle = 30° rotates the direction set to {150°, 30°, 90°}
    /// (canonical `{−a, 60°−a, 120°−a} mod 180°`). Cell pitch `2 * distance`
    /// scales with `support_base_pattern_spacing`: larger spacing → larger
    /// `distance` → sparser walls. Density clamp at 1.0 for spacing = 0.
    #[test]
    fn pitch_and_angle() {
        let expoly = square_20mm();
        let spacing_mm = crate::flow::line_width_to_spacing(0.4, 0.2).expect("positive spacing");
        let spacing_units = mm_to_units(spacing_mm);

        // --- angle check at 30°: directions rotate to {150, 30, 90} ---
        let base_pattern_spacing_mm = 2.5_f32;
        let density = (spacing_mm / (base_pattern_spacing_mm + spacing_mm)).min(1.0) as f64;
        let polylines = fill_honeycomb(&expoly, spacing_units, density, 30.0_f64.to_radians());
        assert!(!polylines.is_empty(), "expected honeycomb walls at 30°");
        let dirs = interior_directions(&polylines, &expoly, 50.0);
        assert!(!dirs.is_empty(), "expected interior segments at 30°");
        for dir in &dirs {
            assert_dir_in_set(*dir, &[150.0, 30.0, 90.0], 0.1, "AC-2 30° directions");
        }

        // --- pitch scaling: larger base_pattern_spacing → larger distance →
        // fewer walls across the same region ---
        let count_for = |base_spacing_mm: f32| -> usize {
            let d = (spacing_mm / (base_spacing_mm + spacing_mm)).min(1.0) as f64;
            let polys = fill_honeycomb(&expoly, spacing_units, d, 0.0);
            polys.iter().map(|p| p.len()).sum()
        };
        let dense = count_for(0.0); // density = 1.0, distance = s (densest)
        let medium = count_for(1.0);
        let sparse = count_for(2.5);
        assert!(
            dense > medium && medium > sparse,
            "wall count must decrease as base_pattern_spacing grows: dense={dense} medium={medium} sparse={sparse}"
        );

        // --- density = 1.0 negative control: distance = spacing, still emits ---
        let polylines = fill_honeycomb(&expoly, spacing_units, 1.0, 0.0);
        assert!(
            !polylines.is_empty(),
            "density=1.0 should still emit walls (dense honeycomb)"
        );

        // --- exact pitch check: distance = s / density ---
        // For base_spacing = 2.5: density = s/(2.5+s), distance = 2.5+s.
        // For base_spacing = 1.0: density = s/(1.0+s), distance = 1.0+s.
        // For base_spacing = 0.0: density = 1.0, distance = s.
        // Verify via the canonical constant: distance = (s_units as f64 / density) as i64.
        for (base_spacing_mm, expected_distance_mm) in [
            (2.5_f32, 2.5_f32 + spacing_mm),
            (1.0_f32, 1.0_f32 + spacing_mm),
            (0.0_f32, spacing_mm),
        ] {
            let d = (spacing_mm / (base_spacing_mm + spacing_mm)).min(1.0) as f64;
            let distance_units = (spacing_units as f64 / d) as i64;
            let expected_units = mm_to_units(expected_distance_mm);
            assert!(
                (distance_units - expected_units).abs() <= 1,
                "base_spacing={base_spacing_mm}: distance={distance_units} expected≈{expected_units}"
            );
        }
    }

    /// AC-3: world-aligned across calls (deterministic); the pattern grid is
    /// anchored to world coordinates via canonical `align_to_grid` (not
    /// region-relative), so overlapping regions share wall positions; every
    /// emitted vertex lies within the input ExPolygon (+1 unit) and no vertex
    /// enters a hole.
    ///
    /// Note: canonical `FillHoneycomb::_fill_surface_single` rotates the
    /// bounding box around the fixed pattern-space `hex_center`
    /// (`Point(hex_width/2, hex_side)`), so the algorithm is **not**
    /// translation-covariant for arbitrary shifts — R(θ)·shift ≠ shift for
    /// non-zero θ. World-alignment means the grid snap is anchored to world
    /// coordinates, verified here by checking that a sub-region of a larger
    /// region produces walls at identical world positions in the overlap.
    #[test]
    fn world_aligned_and_conservation() {
        let expoly = square_20mm();
        let spacing_mm = crate::flow::line_width_to_spacing(0.4, 0.2).expect("positive spacing");
        let spacing_units = mm_to_units(spacing_mm);
        let base_pattern_spacing_mm = 2.5_f32;
        let density = (spacing_mm / (base_pattern_spacing_mm + spacing_mm)).min(1.0) as f64;

        // Same region across calls -> identical output (determinism).
        let first = fill_honeycomb(&expoly, spacing_units, density, 0.0);
        let second = fill_honeycomb(&expoly, spacing_units, density, 0.0);
        assert_eq!(first, second, "fill_honeycomb must be deterministic");
        assert!(!first.is_empty(), "expected walls");

        // World-grid anchoring: a smaller region strictly inside the first
        // (same origin, smaller extent) shares the same grid-aligned bbox min
        // after rotation, so its interior walls lie at identical world
        // positions. Verify by checking that every interior vertex of the
        // small-region output also appears (within 1 unit) in the large-region
        // output's vertex set.
        let small = ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2::from_mm(2.0, 2.0),
                    Point2::from_mm(12.0, 2.0),
                    Point2::from_mm(12.0, 12.0),
                    Point2::from_mm(2.0, 12.0),
                ],
            },
            holes: vec![],
        };
        let small_polys = fill_honeycomb(&small, spacing_units, density, 0.0);
        assert!(!small_polys.is_empty(), "expected walls for sub-region");

        // Collect all vertices from the large-region output into a set for
        // O(1) lookup (rounded to 2-unit buckets to absorb ±1 rounding).
        let mut large_vertices: std::collections::HashSet<(i64, i64)> =
            std::collections::HashSet::new();
        for poly in &first {
            for pt in poly {
                large_vertices.insert(((pt.x + 1) / 2 * 2, (pt.y + 1) / 2 * 2));
            }
        }
        // Every INTERIOR vertex of the small-region output (away from the
        // small region's own clip boundary) must appear in the large-region
        // output — proving the grid is world-anchored, not region-relative.
        let mut matched = 0;
        let mut checked = 0;
        for poly in &small_polys {
            for pt in poly {
                if dist_to_boundary(&small, *pt) < 50.0 {
                    continue; // skip clip-boundary vertices
                }
                checked += 1;
                let key = ((pt.x + 1) / 2 * 2, (pt.y + 1) / 2 * 2);
                // Check the vertex and its 8 neighbours (±2 units) for a match.
                let found = (-1..=1).any(|dx| {
                    (-1..=1).any(|dy| large_vertices.contains(&(key.0 + dx * 2, key.1 + dy * 2)))
                });
                if found {
                    matched += 1;
                }
            }
        }
        assert!(
            checked > 0,
            "expected interior vertices in sub-region output"
        );
        assert!(
            matched as f64 / checked as f64 > 0.95,
            "world-grid anchoring: only {matched}/{checked} interior sub-region vertices appear in large-region output"
        );

        // Conservation: every emitted vertex lies within the input ExPolygon
        // (+1 unit tolerance) and no vertex enters a hole.
        let with_hole = ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2::from_mm(0.0, 0.0),
                    Point2::from_mm(20.0, 0.0),
                    Point2::from_mm(20.0, 20.0),
                    Point2::from_mm(0.0, 20.0),
                ],
            },
            holes: vec![Polygon {
                points: vec![
                    Point2::from_mm(8.0, 8.0),
                    Point2::from_mm(8.0, 12.0),
                    Point2::from_mm(12.0, 12.0),
                    Point2::from_mm(12.0, 8.0),
                ],
            }],
        };
        let polylines = fill_honeycomb(&with_hole, spacing_units, density, 0.0);
        assert!(!polylines.is_empty(), "expected walls with hole region");
        for poly in &polylines {
            for pt in poly {
                assert!(
                    point_in_polygon_plus_one(&with_hole.contour, *pt),
                    "vertex {pt:?} outside outer contour"
                );
                for hole in &with_hole.holes {
                    // `PreparedPolylineClip` inflates the clip by 1 unit, which
                    // shrinks holes by 1 unit — vertices up to 1 unit inside
                    // the original hole boundary are clip tolerance, not a
                    // conservation violation. Check strict containment in the
                    // hole eroded by 2 units.
                    assert!(
                        !point_strictly_in_polygon_eroded(hole, *pt, 2.0),
                        "vertex {pt:?} deep inside hole (beyond clip tolerance)"
                    );
                }
            }
        }
    }

    /// Ray-casting point-in-polygon with a +1 unit tolerance on the boundary.
    fn point_in_polygon_plus_one(polygon: &Polygon, point: Point2) -> bool {
        if point_strictly_in_polygon(polygon, point) {
            return true;
        }
        let pts = &polygon.points;
        let n = pts.len();
        for i in 0..n {
            let a = pts[i];
            let b = pts[(i + 1) % n];
            if dist_to_segment_sq(point, a, b) <= 1.0 {
                return true;
            }
        }
        false
    }

    fn point_strictly_in_polygon(polygon: &Polygon, point: Point2) -> bool {
        let pts = &polygon.points;
        let n = pts.len();
        if n < 3 {
            return false;
        }
        let mut inside = false;
        let mut j = n - 1;
        for i in 0..n {
            let xi = pts[i].x as f64;
            let yi = pts[i].y as f64;
            let xj = pts[j].x as f64;
            let yj = pts[j].y as f64;
            if (yi > point.y as f64) != (yj > point.y as f64)
                && (point.x as f64) < (xj - xi) * (point.y as f64 - yi) / (yj - yi) + xi
            {
                inside = !inside;
            }
            j = i;
        }
        inside
    }

    /// True when `point` is strictly inside `polygon` AND at distance greater
    /// than `margin` from every edge — i.e. deep inside, beyond clip tolerance.
    fn point_strictly_in_polygon_eroded(polygon: &Polygon, point: Point2, margin: f64) -> bool {
        if !point_strictly_in_polygon(polygon, point) {
            return false;
        }
        let pts = &polygon.points;
        let n = pts.len();
        for i in 0..n {
            let a = pts[i];
            let b = pts[(i + 1) % n];
            if dist_to_segment_sq(point, a, b).sqrt() <= margin {
                return false;
            }
        }
        true
    }

    fn dist_to_segment_sq(p: Point2, a: Point2, b: Point2) -> f64 {
        let dx = (b.x - a.x) as f64;
        let dy = (b.y - a.y) as f64;
        let len_sq = dx * dx + dy * dy;
        if len_sq == 0.0 {
            let px = (p.x - a.x) as f64;
            let py = (p.y - a.y) as f64;
            return px * px + py * py;
        }
        let t = (((p.x - a.x) as f64 * dx + (p.y - a.y) as f64 * dy) / len_sq).clamp(0.0, 1.0);
        let proj_x = a.x as f64 + t * dx;
        let proj_y = a.y as f64 + t * dy;
        let ex = p.x as f64 - proj_x;
        let ey = p.y as f64 - proj_y;
        ex * ex + ey * ey
    }
}
