// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/ContourZ.cpp
// Additional portion (volumetric extrusion ratio): src/libslic3r/GCode.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Pure, ungated Z Anti-Aliasing (ZAA) contouring kernel.
//!
//! Ports canonical `ContourZ.cpp`:
//! - `follow_slope_down`
//! - `slope_from_normal`
//! - `contour_extrusion_path`
//! and the volumetric `(path.height + z_diff) / path.height` extrusion ratio
//! from `GCode.cpp` into `Point3WithWidth.flow_factor`.
//!
//! The kernel takes pre-batched raycast hits (`raycast_samples` produces the
//! exact request order) so it runs analytically in unit tests without a mesh or
//! WASM host. All math runs in `f64` millimetres and converts to `f32` only
//! when constructing output `Point3WithWidth` values.

use slicer_ir::{ConfigValue, ExtrusionRole, Point3WithWidth, ResolvedConfig};

/// Canonical `resolution_mm` in `ContourZ.cpp::contour_extrusion_path`.
pub const ZAA_RESOLUTION_MM: f64 = 0.1;

/// Canonical `EPSILON` (mm) used for `was_contoured` and collinearity pruning.
pub const ZAA_EPSILON_MM: f64 = 1.0e-5;

/// Canonical far-from-surface upward margin (`max_up + 0.03`).
pub const ZAA_FAR_UP_MARGIN_MM: f64 = 0.03;

/// Canonical `GCode.cpp` minimum printable Z (`RuntimeError("GCode: very low z")`).
pub const ZAA_MIN_PRINT_Z_MM: f64 = 0.1;

/// One `+Z` raycast result in millimetres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ZaaRaycastHit {
    /// Distance from the ray start Z along `+Z` to the hit surface.
    pub distance: f64,
    /// Hit triangle unit normal.
    pub normal: [f64; 3],
}

/// Parameters for contouring one path on one layer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ZaaParams {
    /// Global layer index (used only for structured errors).
    pub layer_index: u32,
    /// Entity identifier (used only for structured errors).
    pub entity_id: u64,
    /// Layer print top Z (mm) — `LayerCollectionIR.z`.
    pub print_z: f64,
    /// Object ZAA slice plane (mm) — `lo + min(zaa_min_z)` for layers >= 1.
    pub slice_z: f64,
    /// Layer band height (mm) — `hi - lo`.
    pub height: f64,
    /// Object-effective `zaa_min_z` (mm) — minimum across enabled regions.
    pub min_z: f64,
    /// Region `zaa_minimize_perimeter_height` (degrees).
    pub minimize_perimeter_height_deg: f64,
}

/// Structured kernel failure.
#[derive(Debug, Clone, PartialEq)]
pub enum ZaaError {
    /// The contoured point's absolute Z fell below the canonical 0.1 mm floor
    /// (`GCode.cpp` throws `RuntimeError("GCode: very low z")`).
    LowZ {
        /// Layer index of the offending point.
        layer_index: u32,
        /// Entity identifier of the offending path.
        entity_id: u64,
        /// The offending absolute Z (mm).
        new_z: f32,
    },
}

impl std::fmt::Display for ZaaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::LowZ {
                layer_index,
                entity_id,
                new_z,
            } => write!(
                f,
                "GCode: very low z (layer {layer_index}, entity {entity_id}, z = {new_z} mm)"
            ),
        }
    }
}

impl std::error::Error for ZaaError {}

/// Eligible roles: canonical `erExternalPerimeter` (OuterWall), `erPerimeter`
/// (InnerWall), `erTopSolidInfill` (TopSolidInfill), `erIroning` (Ironing).
#[must_use]
pub fn is_eligible_role(role: &ExtrusionRole) -> bool {
    matches!(
        role,
        ExtrusionRole::OuterWall
            | ExtrusionRole::InnerWall
            | ExtrusionRole::TopSolidInfill
            | ExtrusionRole::Ironing
    )
}

/// Perimeter roles (canonical `is_perimeter(role)`): OuterWall and InnerWall.
#[must_use]
pub fn is_perimeter_role(role: &ExtrusionRole) -> bool {
    matches!(role, ExtrusionRole::OuterWall | ExtrusionRole::InnerWall)
}

/// Resolve `zaa_enabled` from a `ResolvedConfig` extensions bucket.
#[must_use]
pub fn resolved_zaa_enabled(config: &ResolvedConfig) -> bool {
    match config.extensions.get("zaa_enabled") {
        Some(ConfigValue::Bool(value)) => *value,
        Some(ConfigValue::Int(value)) => *value != 0,
        _ => false,
    }
}

/// Resolve `zaa_min_z` (mm) from a `ResolvedConfig` extensions bucket,
/// defaulting to canonical `0.05`.
#[must_use]
pub fn resolved_zaa_min_z(config: &ResolvedConfig) -> f32 {
    match config.extensions.get("zaa_min_z") {
        Some(ConfigValue::Float(value)) => *value as f32,
        Some(ConfigValue::Int(value)) => *value as f32,
        _ => 0.05,
    }
}

/// Resolve `zaa_minimize_perimeter_height` (deg) from a `ResolvedConfig`
/// extensions bucket, defaulting to canonical `35.0`.
#[must_use]
pub fn resolved_zaa_minimize_perimeter_height(config: &ResolvedConfig) -> f32 {
    match config.extensions.get("zaa_minimize_perimeter_height") {
        Some(ConfigValue::Float(value)) => *value as f32,
        Some(ConfigValue::Int(value)) => *value as f32,
        _ => 35.0,
    }
}

/// Canonical `follow_slope_down(angle_rad, dist) = -dist * sin(angle_rad)`.
#[must_use]
pub fn follow_slope_down(angle_rad: f64, dist: f64) -> f64 {
    -dist * angle_rad.sin()
}

/// Canonical `slope_from_normal`: `acos(|normalized(n).z|)` in radians.
#[must_use]
pub fn slope_from_normal(normal: [f64; 3]) -> f64 {
    let len = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
    if len <= 0.0 {
        return 0.0;
    }
    let nz = (normal[2] / len).abs().clamp(0.0, 1.0);
    nz.acos()
}

/// Sample points emitted by canonical `contour_extrusion_path` for the path's
/// XY segments, in exact raycast order: for each segment, `num_segments + 1`
/// samples where `num_segments = ceil(length_mm / 0.1)`; zero-length segments
/// are skipped.
#[must_use]
pub fn raycast_samples(points: &[Point3WithWidth]) -> Vec<(f64, f64)> {
    let mut samples = Vec::new();
    if points.len() < 2 {
        return samples;
    }
    for window in points.windows(2) {
        let p1 = &window[0];
        let p2 = &window[1];
        let (x1, y1) = (f64::from(p1.x), f64::from(p1.y));
        let (x2, y2) = (f64::from(p2.x), f64::from(p2.y));
        let dx = x2 - x1;
        let dy = y2 - y1;
        let length = (dx * dx + dy * dy).sqrt();
        let num_segments = (length / ZAA_RESOLUTION_MM).ceil() as usize;
        if num_segments == 0 {
            continue;
        }
        for i in 0..=num_segments {
            let (x, y) = if i == 0 {
                (x1, y1)
            } else if i == num_segments {
                (x2, y2)
            } else {
                let t = i as f64 / num_segments as f64;
                (x1 + dx * t, y1 + dy * t)
            };
            samples.push((x, y));
        }
    }
    samples
}

/// Squared distance from `p` to the infinite line through `a` and `b`
/// (canonical `Linef3::distance_to_infinite_squared`).
fn distance_to_infinite_squared(p: [f64; 3], a: [f64; 3], b: [f64; 3]) -> f64 {
    let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let ap = [p[0] - a[0], p[1] - a[1], p[2] - a[2]];
    let cross = [
        ap[1] * ab[2] - ap[2] * ab[1],
        ap[2] * ab[0] - ap[0] * ab[2],
        ap[0] * ab[1] - ap[1] * ab[0],
    ];
    let cross_sq = cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2];
    let ab_sq = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2];
    if ab_sq <= 0.0 {
        ap[0] * ap[0] + ap[1] * ap[1] + ap[2] * ap[2]
    } else {
        cross_sq / ab_sq
    }
}

fn lerp_f32(a: f32, b: f32, t: f64) -> f32 {
    (f64::from(a) + (f64::from(b) - f64::from(a)) * t) as f32
}

fn lerp_opt_f32(a: Option<f32>, b: Option<f32>, t: f64) -> Option<f32> {
    match (a, b) {
        (Some(a), Some(b)) => Some(lerp_f32(a, b, t)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

/// Canonical `contour_extrusion_path` using pre-batched raycast hits.
///
/// `hits` must be in [`raycast_samples`] order for `points` (missing entries
/// are treated as misses). Returns:
/// - `Ok(None)` when the path is not eligible, has fewer than two points, or
///   no sample deviated from the layer plane by more than `ZAA_EPSILON_MM`;
/// - `Ok(Some(points))` with the contoured replacement points;
/// - `Err(ZaaError::LowZ)` when any contoured point falls below `0.1` mm.
pub fn contour_path_with_hits(
    role: &ExtrusionRole,
    points: &[Point3WithWidth],
    params: &ZaaParams,
    hits: &[Option<ZaaRaycastHit>],
) -> Result<Option<Vec<Point3WithWidth>>, ZaaError> {
    if !is_eligible_role(role) || points.len() < 2 {
        return Ok(None);
    }
    let is_perimeter = is_perimeter_role(role);
    let is_ironing = matches!(role, ExtrusionRole::Ironing);
    let height = params.height;
    let min_z = params.min_z;
    let max_up = if is_ironing { height } else { min_z };
    let min_down = if is_ironing {
        -(height + 0.1)
    } else {
        -(height - min_z)
    };
    let print_minus_slice = params.print_z - params.slice_z;
    let minimize_deg = params.minimize_perimeter_height_deg;

    let mut contoured: Vec<([f64; 3], Point3WithWidth)> = Vec::new();
    let mut was_contoured = false;
    let mut hit_index = 0usize;

    for window in points.windows(2) {
        let p1 = &window[0];
        let p2 = &window[1];
        let (x1, y1) = (f64::from(p1.x), f64::from(p1.y));
        let (x2, y2) = (f64::from(p2.x), f64::from(p2.y));
        let dx = x2 - x1;
        let dy = y2 - y1;
        let length = (dx * dx + dy * dy).sqrt();
        let num_segments = (length / ZAA_RESOLUTION_MM).ceil() as usize;
        if num_segments == 0 {
            continue;
        }
        for i in 0..=num_segments {
            let hit = hits.get(hit_index).copied().flatten();
            hit_index += 1;
            let t = i as f64 / num_segments as f64;
            let (x, y) = if i == 0 {
                (x1, y1)
            } else if i == num_segments {
                (x2, y2)
            } else {
                (x1 + dx * t, y1 + dy * t)
            };

            let width = lerp_f32(p1.width, p2.width, t);
            let base_flow = lerp_f32(p1.flow_factor, p2.flow_factor, t);
            let overhang_quartile = if t < 0.5 {
                p1.overhang_quartile
            } else {
                p2.overhang_quartile
            };
            let dist_to_top_mm = lerp_f32(p1.dist_to_top_mm, p2.dist_to_top_mm, t);
            let overhang_distance_mm =
                lerp_opt_f32(p1.overhang_distance_mm, p2.overhang_distance_mm, t);

            let mut d = match hit {
                Some(hit) => hit.distance - print_minus_slice,
                None => f64::INFINITY,
            };

            if is_perimeter {
                if let Some(hit) = hit {
                    let slope_rad = slope_from_normal(hit.normal);
                    let slope_degrees = slope_rad * 180.0 / std::f64::consts::PI;
                    if d > min_down && minimize_deg > 0.0 && minimize_deg < slope_degrees {
                        let adjustment = follow_slope_down(slope_rad, f64::from(width) / 2.0);
                        d += adjustment;
                        if d < min_down {
                            d = min_down;
                        }
                    }
                }
            }

            if d < -height || d > max_up + ZAA_FAR_UP_MARGIN_MM {
                d = 0.0;
            }

            if d < min_down {
                d = min_down;
            } else if d > max_up {
                d = max_up;
            }

            if is_perimeter && d > 0.0 {
                d = 0.0;
            }

            if d.abs() > ZAA_EPSILON_MM {
                was_contoured = true;
            }

            let new_abs_z = params.print_z + d;
            if new_abs_z < ZAA_MIN_PRINT_Z_MM {
                return Err(ZaaError::LowZ {
                    layer_index: params.layer_index,
                    entity_id: params.entity_id,
                    new_z: new_abs_z as f32,
                });
            }

            let flow_multiplier = if is_ironing {
                1.0
            } else if height > 0.0 {
                (height + d) / height
            } else {
                1.0
            };
            let new_point = Point3WithWidth {
                x: x as f32,
                y: y as f32,
                z: new_abs_z as f32,
                width,
                flow_factor: (f64::from(base_flow) * flow_multiplier) as f32,
                overhang_quartile,
                dist_to_top_mm,
                overhang_distance_mm,
            };
            let relative_point = [x, y, d];

            if contoured.len() >= 2 && i != 0 {
                let prev2 = contoured[contoured.len() - 2].0;
                let prev1 = contoured[contoured.len() - 1].0;
                if distance_to_infinite_squared(relative_point, prev2, prev1)
                    < ZAA_EPSILON_MM * ZAA_EPSILON_MM
                {
                    let last = contoured.last_mut().expect("checked len >= 2");
                    *last = (relative_point, new_point);
                    continue;
                }
            }
            contoured.push((relative_point, new_point));
        }
    }

    if !was_contoured {
        return Ok(None);
    }

    let mut output: Vec<Point3WithWidth> = contoured.into_iter().map(|(_, p)| p).collect();
    let input_closed = points.len() >= 2
        && points.first().is_some_and(|first| {
            points
                .last()
                .is_some_and(|last| first.x == last.x && first.y == last.y)
        });
    if role.is_loop() && input_closed {
        if let (Some(first), Some(last)) = (output.first().copied(), output.last().copied()) {
            if let Some(last_mut) = output.last_mut() {
                last_mut.x = first.x;
                last_mut.y = first.y;
            }
            let _ = last;
        }
    }
    Ok(Some(output))
}

/// Convenience wrapper that derives sample points and calls `raycast(x, y,
/// start_z = params.slice_z)` in canonical order.
pub fn contour_path<F>(
    role: &ExtrusionRole,
    points: &[Point3WithWidth],
    params: &ZaaParams,
    mut raycast: F,
) -> Result<Option<Vec<Point3WithWidth>>, ZaaError>
where
    F: FnMut(f64, f64, f64) -> Option<ZaaRaycastHit>,
{
    let samples = raycast_samples(points);
    let hits: Vec<Option<ZaaRaycastHit>> = samples
        .into_iter()
        .map(|(x, y)| raycast(x, y, params.slice_z))
        .collect();
    contour_path_with_hits(role, points, params, &hits)
}
