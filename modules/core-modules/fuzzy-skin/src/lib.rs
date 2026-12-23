// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/GCode/FuzzySkin.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Fuzzy skin module.
//!
//! Implements `LayerModule::run_wall_postprocess` for the `Layer::PerimetersPostProcess` stage.
//! Selectively displaces outer wall perimeter points to create a rough textured surface.
//! Inner walls are never perturbed. When `apply_to_all` is true, all outer wall segments
//! are perturbed regardless of per-vertex `fuzzy_skin` feature flags. Unflagged segments on
//! mixed loops keep their original XY geometry.
//!
//! Core algorithm adapted from canonical `fuzzy_polyline` (`FuzzySkin.cpp`).

#![warn(missing_docs)]
#![warn(unused_imports)]

use std::collections::HashMap;

use slicer_ir::{
    ConfigView, ExtrusionPath3D, LoopType, Point3WithWidth, WallFeatureFlags, WallLoop,
    WidthProfile,
};
use slicer_sdk::builders::PerimeterOutputBuilder;
use slicer_sdk::error::ModuleError;
use slicer_sdk::slicer_module;
use slicer_sdk::traits::LayerModule;
use slicer_sdk::views::PerimeterRegionView;

/// Fuzzy skin module.
///
/// Selectively perturbs outer wall perimeter points to create a rough textured
/// surface finish. Uses a seeded RNG for deterministic output.
pub struct FuzzySkinModule {
    /// Displacement magnitude in mm.
    fuzzy_skin_thickness: f32,
    /// Target distance between perturbation points in mm.
    fuzzy_skin_point_distance: f32,
    /// If true, perturb all outer walls regardless of feature flags.
    apply_to_all: bool,
}

#[slicer_module]
impl LayerModule for FuzzySkinModule {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        // Required reads: the registry seeds every declared key's default into
        // a bound view, so an absent key is a contract violation, not a
        // configurable fallback (packet 06 fail-closed semantics; mirrors
        // arachne-perimeters).
        let fuzzy_skin_thickness = config.require_float("fuzzy_skin_thickness")? as f32;
        let fuzzy_skin_point_distance = config.require_float("fuzzy_skin_point_distance")? as f32;
        let apply_to_all = config.require_bool("apply_to_all")?;

        Ok(Self {
            fuzzy_skin_thickness,
            fuzzy_skin_point_distance,
            apply_to_all,
        })
    }

    fn run_wall_postprocess(
        &self,
        layer_index: u32,
        regions: &[PerimeterRegionView],
        output: &mut PerimeterOutputBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        for region in regions {
            output.begin_region(
                region.object_id(),
                *region.region_id(),
                region.variant_chain(),
            );
            for (wall_index, wall) in region.wall_loops().iter().enumerate() {
                // Only perturb outer walls
                if wall.loop_type != LoopType::Outer {
                    output
                        .push_wall_loop(wall.clone())
                        .map_err(|e| ModuleError::non_fatal(1, e))?;
                    continue;
                }

                let should_apply =
                    self.apply_to_all || wall.feature_flags.iter().any(|f| f.fuzzy_skin);

                if !should_apply {
                    output
                        .push_wall_loop(wall.clone())
                        .map_err(|e| ModuleError::non_fatal(2, e))?;
                    continue;
                }

                let (new_points, new_flags, new_widths) = apply_fuzzy_skin(
                    &wall.path,
                    &wall.feature_flags,
                    &wall.width_profile,
                    self.apply_to_all,
                    self.fuzzy_skin_thickness,
                    self.fuzzy_skin_point_distance,
                    layer_index,
                    wall_index as u32,
                );

                let fuzzed = WallLoop {
                    perimeter_index: wall.perimeter_index,
                    loop_type: wall.loop_type,
                    path: ExtrusionPath3D {
                        points: new_points,
                        role: wall.path.role.clone(),
                        speed_factor: wall.path.speed_factor,
                        tool_index: None,
                        order_lock: None,
                    },
                    width_profile: WidthProfile { widths: new_widths },
                    feature_flags: new_flags,
                    boundary_type: wall.boundary_type.clone(),
                };

                output
                    .push_wall_loop(fuzzed)
                    .map_err(|e| ModuleError::non_fatal(3, e))?;
            }
        }
        Ok(())
    }
}

/// Simple deterministic PRNG (xorshift32) for reproducible perturbation.
struct Rng {
    state: u32,
}

impl Rng {
    /// Create a new seeded RNG.
    fn new(seed: u32) -> Self {
        // Ensure non-zero state
        Self {
            state: if seed == 0 { 1 } else { seed },
        }
    }

    /// Generate a random f32 in [-1.0, 1.0].
    fn next_f32(&mut self) -> f32 {
        // xorshift32
        self.state ^= self.state << 13;
        self.state ^= self.state >> 17;
        self.state ^= self.state << 5;
        // Map to [-1.0, 1.0]
        (self.state as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

/// Apply fuzzy skin perturbation to a wall path.
///
/// Walks each segment of the path and, for flagged spans only, inserts
/// perpendicular XY-displaced subdivision points. Unflagged spans are copied
/// through unchanged so mixed loops retain flat regions.
///
/// Adapted from canonical `fuzzy_polyline` (`FuzzySkin.cpp`):
/// - min_dist = fuzzy_skin_point_distance * 3/4
/// - range = fuzzy_skin_point_distance / 2
/// - For determinism we use a fixed factor (1.0) for the distance jitter
/// - Inserted samples take their width on BOTH channels from the segment end
///   (canonical `fuzzy_extrusion_line`'s `FuzzySkinMode::Displacement` arm emits
///   `p1.w`), their flag from the segment start, and an interpolated
///   `flow_factor` (canonical has no per-junction flow factor at this seam);
///   overhang annotations reset.
///
/// Returns (new_points, new_flags, new_widths) all with matching lengths.
#[allow(clippy::too_many_arguments)]
fn apply_fuzzy_skin(
    path: &ExtrusionPath3D,
    feature_flags: &[WallFeatureFlags],
    width_profile: &WidthProfile,
    apply_to_all: bool,
    fuzzy_skin_thickness: f32,
    fuzzy_skin_point_distance: f32,
    layer_index: u32,
    wall_index: u32,
) -> (Vec<Point3WithWidth>, Vec<WallFeatureFlags>, Vec<f32>) {
    let points = &path.points;
    if points.len() < 2
        || !fuzzy_skin_thickness.is_finite()
        || !fuzzy_skin_point_distance.is_finite()
        || fuzzy_skin_thickness <= 0.0
        || fuzzy_skin_point_distance <= 0.0
    {
        return (
            points.to_vec(),
            feature_flags.to_vec(),
            width_profile.widths.clone(),
        );
    }

    // Seed from layer_index + wall_index for determinism
    let seed = layer_index
        .wrapping_mul(65537)
        .wrapping_add(wall_index.wrapping_mul(257))
        .wrapping_add(1);
    let mut rng = Rng::new(seed);

    let min_dist = fuzzy_skin_point_distance * 0.75;
    let range = fuzzy_skin_point_distance * 0.5;

    let mut out_points: Vec<Point3WithWidth> = vec![points[0]];
    let mut out_flags: Vec<WallFeatureFlags> = vec![flag_for_index(feature_flags, 0)];
    let mut out_widths: Vec<f32> = vec![width_for_index(&width_profile.widths, 0)];

    for seg_idx in 0..points.len() - 1 {
        let p0 = &points[seg_idx];
        let p1 = &points[seg_idx + 1];
        let seg_flag = flag_for_index(feature_flags, seg_idx);
        let next_flag = flag_for_index(feature_flags, seg_idx + 1);
        let next_width = width_for_index(&width_profile.widths, seg_idx + 1);

        // Should this segment be fuzzed?
        let should_fuzz = apply_to_all || seg_flag.fuzzy_skin;

        if should_fuzz {
            let dx = p1.x - p0.x;
            let dy = p1.y - p0.y;
            let seg_len = (dx * dx + dy * dy).sqrt();

            if seg_len >= 1e-8 {
                let perp_x = -dy / seg_len;
                let perp_y = dx / seg_len;
                let mut emitted_sample = false;
                let mut dist = if min_dist < seg_len {
                    min_dist
                } else {
                    seg_len * 0.5
                };

                while dist < seg_len {
                    let t = dist / seg_len;
                    let base_x = p0.x + dx * t;
                    let base_y = p0.y + dy * t;
                    let base_z = p0.z + (p1.z - p0.z) * t;
                    let displacement = rng.next_f32() * fuzzy_skin_thickness;

                    out_points.push(Point3WithWidth {
                        x: base_x + perp_x * displacement,
                        y: base_y + perp_y * displacement,
                        z: base_z,
                        width: p1.width,
                        flow_factor: p0.flow_factor + (p1.flow_factor - p0.flow_factor) * t,
                        overhang_quartile: None,
                        dist_to_top_mm: 0.0,
                        overhang_distance_mm: None,
                    });
                    out_flags.push(seg_flag.clone());
                    out_widths.push(next_width);
                    emitted_sample = true;

                    dist += min_dist + rng.next_f32().abs() * range;
                }

                if !emitted_sample {
                    let t = 0.5;
                    let base_x = p0.x + dx * t;
                    let base_y = p0.y + dy * t;
                    let base_z = p0.z + (p1.z - p0.z) * t;
                    let displacement = rng.next_f32() * fuzzy_skin_thickness;

                    out_points.push(Point3WithWidth {
                        x: base_x + perp_x * displacement,
                        y: base_y + perp_y * displacement,
                        z: base_z,
                        width: p1.width,
                        flow_factor: p0.flow_factor + (p1.flow_factor - p0.flow_factor) * t,
                        overhang_quartile: None,
                        dist_to_top_mm: 0.0,
                        overhang_distance_mm: None,
                    });
                    out_flags.push(seg_flag.clone());
                    out_widths.push(next_width);
                }
            }
        }

        out_points.push(*p1);
        out_flags.push(next_flag);
        out_widths.push(next_width);
    }

    (out_points, out_flags, out_widths)
}

fn flag_for_index(feature_flags: &[WallFeatureFlags], idx: usize) -> WallFeatureFlags {
    feature_flags
        .get(idx)
        .cloned()
        .or_else(|| feature_flags.last().cloned())
        .unwrap_or_else(|| WallFeatureFlags {
            tool_index: None,
            fuzzy_skin: false,
            is_bridge: false,
            is_thin_wall: false,
            skip_ironing: false,
            custom: HashMap::new(),
        })
}

fn width_for_index(widths: &[f32], idx: usize) -> f32 {
    widths
        .get(idx)
        .copied()
        .or_else(|| widths.last().copied())
        .unwrap_or(0.0)
}

// Owner-local, opt-in properties for the private fuzzy-skin kernel
// (`apply_fuzzy_skin`). The two gates stay stacked and separate:
// `#[cfg(test)]` confines the module to test builds, and
// `#[cfg(feature = "property_testing")]` makes the properties opt-in. Neither
// form is a literal-scanner mechanism — see that file's own AC-6 note.
#[cfg(test)]
#[cfg(feature = "property_testing")]
mod property_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rng_deterministic() {
        let mut r1 = Rng::new(42);
        let mut r2 = Rng::new(42);
        for _ in 0..100 {
            assert_eq!(r1.next_f32().to_bits(), r2.next_f32().to_bits());
        }
    }

    #[test]
    fn rng_range() {
        let mut r = Rng::new(123);
        for _ in 0..1000 {
            let v = r.next_f32();
            assert!((-1.0..=1.0).contains(&v), "RNG out of range: {v}");
        }
    }
}
