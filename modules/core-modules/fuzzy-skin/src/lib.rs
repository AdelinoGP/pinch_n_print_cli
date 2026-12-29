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
//! Implements `LayerModule::run_wall_postprocess` for the
//! `Layer::PerimetersPostProcess` stage. The canonical `should_fuzzify` gate
//! (`fuzzy_skin`, `fuzzy_skin_first_layer`) decides per wall loop whether it
//! is perturbed from its `perimeter_index` and contour/hole `loop_type`;
//! non-selected loops pass through byte-identical. `fuzzy_skin_mode` selects
//! the perturbation mode inside `apply_fuzzy_skin`: perpendicular point
//! displacement (`displacement`, default), width-only perturbation without
//! moving or subdividing the point (`extrusion`), or both (`combined`). The
//! mode is applied uniformly on both wall generators (DIV-1); canonical
//! switches on it only in its Arachne path `fuzzy_extrusion_line`.
//!
//! Core algorithm adapted from canonical `fuzzy_polyline` and
//! `fuzzy_extrusion_line` (`FuzzySkin.cpp`).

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

/// Canonical `FuzzySkinType` (`PrintConfig.cpp` `s_keys_map_FuzzySkinType`):
/// the six-value loop-selection vocabulary consumed by `should_fuzzify`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FuzzySkinType {
    /// Painted only (`none`): `should_fuzzify` perturbs nothing.
    None,
    /// Contour (`external`): outermost contour loops only.
    External,
    /// Hole (`hole`): outermost hole loops only.
    Hole,
    /// Contour and hole (`all`): loop index 0 of both boundary kinds.
    All,
    /// All walls (`allwalls`): every contour and hole loop at every depth.
    AllWalls,
    /// Disabled (`disabled_fuzzy`, the canonical default).
    DisabledFuzzy,
}

impl FuzzySkinType {
    /// Parse a canonical `fuzzy_skin` spelling, fatal on an unknown value.
    fn parse(value: &str) -> Result<Self, ModuleError> {
        match value {
            "none" => Ok(Self::None),
            "external" => Ok(Self::External),
            "hole" => Ok(Self::Hole),
            "all" => Ok(Self::All),
            "allwalls" => Ok(Self::AllWalls),
            "disabled_fuzzy" => Ok(Self::DisabledFuzzy),
            other => Err(ModuleError::fatal(
                2,
                format!(
                    "fuzzy-skin: invalid fuzzy_skin value '{other}' (expected one of: \
                     none, external, hole, all, allwalls, disabled_fuzzy)"
                ),
            )),
        }
    }
}

/// Canonical `FuzzySkinMode` (`PrintConfig.cpp` `s_keys_map_FuzzySkinMode`):
/// the three-value perturbation mode consumed by `fuzzy_extrusion_line`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FuzzySkinMode {
    /// Offset the point perpendicular to the segment by the noise sample;
    /// width is unchanged.
    Displacement,
    /// Keep point coordinates fixed; set each selected vertex's width to
    /// `max(input_width + r + 0.01, 0.01)`.
    Extrusion,
    /// Set width to `max(input_width + r + 0.01, 0.01)` and offset the point
    /// perpendicular by `(perturbed_width - input_width) / 2`.
    Combined,
}

impl FuzzySkinMode {
    /// Parse a canonical `fuzzy_skin_mode` spelling, fatal on an unknown value.
    fn parse(value: &str) -> Result<Self, ModuleError> {
        match value {
            "displacement" => Ok(Self::Displacement),
            "extrusion" => Ok(Self::Extrusion),
            "combined" => Ok(Self::Combined),
            other => Err(ModuleError::fatal(
                2,
                format!(
                    "fuzzy-skin: invalid fuzzy_skin_mode value '{other}' (expected one \
                     of: displacement, extrusion, combined)"
                ),
            )),
        }
    }
}

/// Fuzzy skin module.
///
/// Selectively perturbs wall perimeter points to create a rough textured
/// surface finish. Uses a seeded RNG for deterministic output.
pub struct FuzzySkinModule {
    /// Displacement magnitude in mm.
    fuzzy_skin_thickness: f32,
    /// Target distance between perturbation points in mm.
    fuzzy_skin_point_distance: f32,
    /// Canonical `should_fuzzify` loop-selection gate type.
    fuzzy_skin_type: FuzzySkinType,
    /// Whether layer 0 participates in the gate.
    fuzzy_skin_first_layer: bool,
    /// Canonical `fuzzy_skin_mode` perturbation mode.
    fuzzy_skin_mode: FuzzySkinMode,
}

impl FuzzySkinModule {
    /// Canonical `should_fuzzify` (`FuzzySkin.cpp`) clause for clause.
    ///
    /// `loop_idx` is `WallLoop::perimeter_index` (canonical's `loop_idx`) and
    /// `loop_type == LoopType::Hole` supplies `is_contour == false`.
    fn should_fuzzify(&self, layer_index: u32, loop_idx: u32, loop_type: LoopType) -> bool {
        let fuzzify_type = self.fuzzy_skin_type;
        if matches!(
            fuzzify_type,
            FuzzySkinType::None | FuzzySkinType::DisabledFuzzy
        ) {
            return false;
        }
        if !self.fuzzy_skin_first_layer && layer_index == 0 {
            // Canonical `layer_id <= 0 && !fuzzy_first_layer`.
            return false;
        }

        let is_contour = loop_type != LoopType::Hole;
        let fuzzify_contours = (loop_idx == 0 && fuzzify_type != FuzzySkinType::Hole)
            || fuzzify_type == FuzzySkinType::AllWalls;
        let fuzzify_holes = matches!(
            fuzzify_type,
            FuzzySkinType::Hole | FuzzySkinType::All | FuzzySkinType::AllWalls
        ) && (loop_idx == 0 || fuzzify_type == FuzzySkinType::AllWalls);

        if is_contour {
            fuzzify_contours
        } else {
            fuzzify_holes
        }
    }
}

/// `apply_to_all` was a PnP-invented boolean retired in favour of canonical
/// `fuzzy_skin = "allwalls"`. Fail loudly if a config view still carries it
/// (live resolution rejects it earlier as an undeclared key / `UnrecognizedKey`
/// ingestion diagnostic) instead of silently ignoring it.
fn reject_retired_apply_to_all(config: &ConfigView) -> Result<(), ModuleError> {
    if config.get_bool("apply_to_all").is_some() || config.get_string("apply_to_all").is_some() {
        return Err(ModuleError::fatal(
            2,
            "fuzzy-skin: config key 'apply_to_all' is retired; use \
             fuzzy_skin = \"allwalls\" (canonical should_fuzzify's AllWalls value)",
        ));
    }
    Ok(())
}

#[slicer_module]
impl LayerModule for FuzzySkinModule {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        // Required reads: the registry seeds every declared key's default into
        // a bound view, so an absent key is a contract violation, not a
        // configurable fallback (packet 06 fail-closed semantics; mirrors
        // arachne-perimeters).
        reject_retired_apply_to_all(config)?;
        let fuzzy_skin_thickness = config.require_float("fuzzy_skin_thickness")? as f32;
        let fuzzy_skin_point_distance = config.require_float("fuzzy_skin_point_distance")? as f32;
        let fuzzy_skin_type = FuzzySkinType::parse(config.require_string("fuzzy_skin")?)?;
        let fuzzy_skin_first_layer = config.require_bool("fuzzy_skin_first_layer")?;
        let fuzzy_skin_mode = FuzzySkinMode::parse(config.require_string("fuzzy_skin_mode")?)?;

        Ok(Self {
            fuzzy_skin_thickness,
            fuzzy_skin_point_distance,
            fuzzy_skin_type,
            fuzzy_skin_first_layer,
            fuzzy_skin_mode,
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
                // Canonical `should_fuzzify` loop-selection gate. The old
                // `LoopType::Outer`-only restriction is subsumed by the gate:
                // `allwalls` must reach inner and hole loops too.
                if !self.should_fuzzify(layer_index, wall.perimeter_index, wall.loop_type) {
                    output
                        .push_wall_loop(wall.clone())
                        .map_err(|e| ModuleError::non_fatal(2, e))?;
                    continue;
                }

                let (new_points, new_flags, new_widths) = apply_fuzzy_skin(
                    &wall.path,
                    &wall.feature_flags,
                    &wall.width_profile,
                    true,
                    self.fuzzy_skin_mode,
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
                        tool_index: wall.path.tool_index,
                        order_lock: wall.path.order_lock,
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

/// Minimum width floor used by the `extrusion` / `combined` width formula
/// (`max(input_width + r + 0.01, 0.01)`; packet AC-4).
const MIN_EXTRUSION_WIDTH: f32 = 0.01;

/// Compute the canonical `fuzzy_extrusion_line` width for one noise sample.
fn perturbed_width(input_width: f32, sample: f32) -> f32 {
    (input_width + sample + MIN_EXTRUSION_WIDTH).max(MIN_EXTRUSION_WIDTH)
}

/// Apply fuzzy skin perturbation to a wall path.
///
/// Walks each segment of the path and, for selected spans (the whole loop when
/// the canonical gate selected it, or flagged spans when `fuzz_all_segments`
/// is false), applies the configured `mode`:
///
/// - `Displacement` (canonical `fuzzy_polyline` / `fuzzy_extrusion_line`'s
///   Displacement arm): inserts perpendicular XY-displaced subdivision points.
///   Inserted samples take their width on BOTH channels from the segment end
///   (the `p1.w` convention), their flag from the segment start, and an
///   interpolated `flow_factor`; overhang annotations reset.
/// - `Extrusion`: moves nothing and inserts no subdivision points — the
///   emitted point count equals the input point count. Each selected segment's
///   end vertex keeps its coordinates and receives width
///   `max(input_width + r + 0.01, 0.01)`.
/// - `Combined`: same width formula as `Extrusion`, with the inserted sample
///   offset perpendicular by `(perturbed_width - input_width) / 2`.
///
/// Adapted from canonical `fuzzy_polyline` and `fuzzy_extrusion_line`
/// (`FuzzySkin.cpp`):
/// - min_dist = fuzzy_skin_point_distance * 3/4
/// - range = fuzzy_skin_point_distance / 2
/// - Inserted sample spacing adds `|rng| * range` to `min_dist`.
///
/// Returns (new_points, new_flags, new_widths) all with matching lengths.
#[allow(clippy::too_many_arguments)]
fn apply_fuzzy_skin(
    path: &ExtrusionPath3D,
    feature_flags: &[WallFeatureFlags],
    width_profile: &WidthProfile,
    fuzz_all_segments: bool,
    mode: FuzzySkinMode,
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
        let should_fuzz = fuzz_all_segments || seg_flag.fuzzy_skin;
        let mut p1_emitted = false;

        if should_fuzz {
            let dx = p1.x - p0.x;
            let dy = p1.y - p0.y;
            let seg_len = (dx * dx + dy * dy).sqrt();

            if seg_len >= 1e-8 {
                if mode == FuzzySkinMode::Extrusion {
                    // Extrusion mode moves nothing and inserts no subdivision
                    // points: keep the point count, perturb the end vertex's
                    // extrusion width on both parallel channels.
                    let sample = rng.next_f32() * fuzzy_skin_thickness;
                    let width = perturbed_width(next_width, sample);
                    let mut adjusted = *p1;
                    adjusted.width = width;
                    out_points.push(adjusted);
                    out_flags.push(next_flag.clone());
                    out_widths.push(width);
                    p1_emitted = true;
                } else {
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
                        let sample = rng.next_f32() * fuzzy_skin_thickness;
                        let (offset, point_width, profile_width) = match mode {
                            FuzzySkinMode::Displacement => (sample, p1.width, next_width),
                            FuzzySkinMode::Combined => {
                                let width = perturbed_width(next_width, sample);
                                ((width - next_width) / 2.0, width, width)
                            }
                            FuzzySkinMode::Extrusion => unreachable!("handled above"),
                        };

                        out_points.push(Point3WithWidth {
                            x: base_x + perp_x * offset,
                            y: base_y + perp_y * offset,
                            z: base_z,
                            width: point_width,
                            flow_factor: p0.flow_factor + (p1.flow_factor - p0.flow_factor) * t,
                            overhang_quartile: None,
                            dist_to_top_mm: 0.0,
                            overhang_distance_mm: None,
                        });
                        out_flags.push(seg_flag.clone());
                        out_widths.push(profile_width);
                        emitted_sample = true;

                        dist += min_dist + rng.next_f32().abs() * range;
                    }

                    if !emitted_sample {
                        let t = 0.5;
                        let base_x = p0.x + dx * t;
                        let base_y = p0.y + dy * t;
                        let base_z = p0.z + (p1.z - p0.z) * t;
                        let sample = rng.next_f32() * fuzzy_skin_thickness;
                        let (offset, point_width, profile_width) = match mode {
                            FuzzySkinMode::Displacement => (sample, p1.width, next_width),
                            FuzzySkinMode::Combined => {
                                let width = perturbed_width(next_width, sample);
                                ((width - next_width) / 2.0, width, width)
                            }
                            FuzzySkinMode::Extrusion => unreachable!("handled above"),
                        };

                        out_points.push(Point3WithWidth {
                            x: base_x + perp_x * offset,
                            y: base_y + perp_y * offset,
                            z: base_z,
                            width: point_width,
                            flow_factor: p0.flow_factor + (p1.flow_factor - p0.flow_factor) * t,
                            overhang_quartile: None,
                            dist_to_top_mm: 0.0,
                            overhang_distance_mm: None,
                        });
                        out_flags.push(seg_flag.clone());
                        out_widths.push(profile_width);
                    }
                }
            }
        }

        if !p1_emitted {
            out_points.push(*p1);
            out_flags.push(next_flag);
            out_widths.push(next_width);
        }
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
