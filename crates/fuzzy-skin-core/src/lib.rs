// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Feature/FuzzySkin/FuzzySkin.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Shared fuzzy-skin core.
//!
//! Holds the canonical `should_fuzzify` loop-selection gate, the three-value
//! `fuzzy_skin_mode` switch, and the resampling walk shared by all six
//! `claim:fuzzy-skin-generator` holder modules. Each holder supplies only a
//! [`NoiseSampler`] implementation: a scalar in `[-1, 1]` sampled from a
//! millimetre-space point (`fuzzy_polyline` / `fuzzy_extrusion_line` in
//! canonical `FuzzySkin.cpp`).
//!
//! Noise is sampled in millimetres: every [`Point3WithWidth`] coordinate in the
//! IR is already millimetres, and [`SamplePoint`] carries those millimetres
//! unchanged across the trait boundary.

#![warn(missing_docs)]
#![warn(unused_imports)]

use std::collections::HashMap;
use std::f64::consts::TAU;

use slicer_ir::{
    ConfigView, ExtrusionPath3D, LoopType, Point3WithWidth, WallFeatureFlags, WidthProfile,
};
use slicer_sdk::builders::PerimeterOutputBuilder;
use slicer_sdk::error::ModuleError;
use slicer_sdk::views::PerimeterRegionView;

/// Canonical `FuzzySkinType` (`PrintConfig.cpp` `s_keys_map_FuzzySkinType`):
/// the six-value loop-selection vocabulary consumed by `should_fuzzify`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FuzzySkinType {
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
    pub fn parse(value: &str) -> Result<Self, ModuleError> {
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
pub enum FuzzySkinMode {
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
    pub fn parse(value: &str) -> Result<Self, ModuleError> {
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

/// Shared gate and mode settings read from the five common fuzzy-skin keys.
#[derive(Debug, Clone, PartialEq)]
pub struct FuzzySkinSettings {
    /// Displacement magnitude in mm (`fuzzy_skin_thickness`).
    pub fuzzy_skin_thickness: f32,
    /// Target distance between perturbation points in mm
    /// (`fuzzy_skin_point_distance`).
    pub fuzzy_skin_point_distance: f32,
    /// Canonical `should_fuzzify` loop-selection gate type (`fuzzy_skin`).
    pub fuzzy_skin_type: FuzzySkinType,
    /// Whether layer 0 participates in the gate (`fuzzy_skin_first_layer`).
    pub fuzzy_skin_first_layer: bool,
    /// Canonical `fuzzy_skin_mode` perturbation mode.
    pub fuzzy_skin_mode: FuzzySkinMode,
}

/// `apply_to_all` was a PnP-invented boolean retired in favour of canonical
/// `fuzzy_skin = "allwalls"`. Fail loudly if a config view still carries it.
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

impl FuzzySkinSettings {
    /// Read the five common fuzzy-skin keys from a bound module config view.
    ///
    /// Required reads: the registry seeds every declared key's default into a
    /// bound view, so an absent key is a contract violation, not a configurable
    /// fallback (packet 06 fail-closed semantics).
    pub fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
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

    /// Canonical `should_fuzzify` (`FuzzySkin.cpp`) clause for clause.
    ///
    /// `loop_idx` is `WallLoop::perimeter_index` (canonical's `loop_idx`) and
    /// `loop_type == LoopType::Hole` supplies `is_contour == false`.
    pub fn should_fuzzify(&self, layer_index: u32, loop_idx: u32, loop_type: LoopType) -> bool {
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

/// Simple deterministic PRNG (xorshift32) for reproducible perturbation.
///
/// Shared between the classic uniform sampler and the resampling walk's
/// spacing jitter. `classic`'s output for a fixed seed is byte-identical to the
/// pre-extraction `Rng`.
#[derive(Debug, Clone)]
pub struct NoiseRng {
    state: u32,
}

impl NoiseRng {
    /// Create a new seeded RNG.
    pub fn new(seed: u32) -> Self {
        // Ensure non-zero state
        Self {
            state: if seed == 0 { 1 } else { seed },
        }
    }

    /// Generate a random f32 in [-1.0, 1.0].
    pub fn next_f32(&mut self) -> f32 {
        // xorshift32
        self.state ^= self.state << 13;
        self.state ^= self.state >> 17;
        self.state ^= self.state << 5;
        // Map to [-1.0, 1.0]
        (self.state as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

/// The sampling context handed to a [`NoiseSampler`] for one resampled vertex.
///
/// `x_mm`, `y_mm`, and `z_mm` are millimetres (canonical
/// `noise->GetValue(unscale_(pa.x()), unscale_(pa.y()), slice_z)`). The
/// arc-length fields are populated only for an [`Resampling::ArcLengthGrid`]
/// sampler (canonical ripple path); random-spacing samplers receive zeroes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SamplePoint {
    /// Sample X in millimetres.
    pub x_mm: f32,
    /// Sample Y in millimetres.
    pub y_mm: f32,
    /// Sample Z (slice Z) in millimetres.
    pub z_mm: f32,
    /// Cumulative arc length at this sample in millimetres (ripple path).
    pub arc_mm: f64,
    /// Arc length of the ripple anchor in millimetres (ripple path).
    pub anchor_arc_mm: f64,
    /// Closed-loop perimeter in millimetres (ripple path).
    pub perimeter_mm: f64,
    /// Global layer index of the layer being processed.
    pub layer_index: u32,
    /// Wall-loop index within the region.
    pub wall_index: u32,
}

/// How the shared walk resamples a segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resampling {
    /// Canonical `fuzzy_polyline` / `fuzzy_extrusion_line`: per-segment random
    /// spacing (the port's historical uniform walk).
    RandomSegment,
    /// Canonical `fuzzy_polyline_ripple` / `fuzzy_extrusion_line_ripple`: a
    /// fixed global arc-length grid stepped by `fuzzy_skin_point_distance`.
    ArcLengthGrid,
}

/// One noise implementation consumed by the shared resampling walk.
///
/// Implementations return a scalar in `[-1, 1]`; the walk multiplies it by
/// `fuzzy_skin_thickness` (canonical
/// `noise->GetValue(...) * cfg.thickness`).
pub trait NoiseSampler {
    /// Sample the noise at one millimetre-space point.
    ///
    /// Classic ignores `point` and draws from `rng`; coherent generators ignore
    /// `rng` and derive a deterministic value from `point`; ripple ignores
    /// `rng` and reads the arc-length fields in `point`.
    fn sample(&self, rng: &mut NoiseRng, point: &SamplePoint) -> f32;

    /// Select the resampling rule for this sampler.
    fn resampling(&self) -> Resampling {
        Resampling::RandomSegment
    }
}

/// Canonical `ripple_phase_shift_rad` (`FuzzySkin.cpp`).
///
/// `period_index = layer_id / max(layers_between, 1)` (integer division) and
/// the phase shift is `fmod(period_index * (ripple_offset / 100) * 2π, 2π)`.
/// Zero when `ripple_offset == 0` or `layers_between == 0`.
pub fn ripple_phase_shift_rad(
    layer_index: u32,
    ripple_offset_percent: f64,
    layers_between: u32,
) -> f64 {
    if ripple_offset_percent == 0.0 || layers_between == 0 {
        return 0.0;
    }
    let period_index = u64::from(layer_index) / u64::from(layers_between.max(1));
    let raw_shift = (period_index as f64) * (ripple_offset_percent / 100.0) * TAU;
    raw_shift % TAU
}

/// Minimum width floor used by the `extrusion` / `combined` width formula
/// (`max(input_width + r + 0.01, 0.01)`; packet 09 AC-4).
const MIN_EXTRUSION_WIDTH: f32 = 0.01;

/// Compute the canonical `fuzzy_extrusion_line` width for one noise sample.
fn perturbed_width(input_width: f32, sample: f32) -> f32 {
    (input_width + sample + MIN_EXTRUSION_WIDTH).max(MIN_EXTRUSION_WIDTH)
}

/// Run the whole `Layer::PerimetersPostProcess` pass for one module.
///
/// Shared by all six `claim:fuzzy-skin-generator` holders: gates each wall loop
/// through [`FuzzySkinSettings::should_fuzzify`], applies the perturbation mode
/// through the resampling walk, and copies non-selected loops through
/// byte-identical.
pub fn run_wall_postprocess_with<S: NoiseSampler>(
    settings: &FuzzySkinSettings,
    sampler: &S,
    layer_index: u32,
    regions: &[PerimeterRegionView],
    output: &mut PerimeterOutputBuilder,
) -> Result<(), ModuleError> {
    for region in regions {
        output.begin_region(
            region.object_id(),
            *region.region_id(),
            region.variant_chain(),
        );
        for (wall_index, wall) in region.wall_loops().iter().enumerate() {
            if !settings.should_fuzzify(layer_index, wall.perimeter_index, wall.loop_type) {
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
                settings.fuzzy_skin_mode,
                settings.fuzzy_skin_thickness,
                settings.fuzzy_skin_point_distance,
                layer_index,
                wall_index as u32,
                sampler,
            );

            let fuzzed = slicer_ir::WallLoop {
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
pub fn apply_fuzzy_skin<S: NoiseSampler>(
    path: &ExtrusionPath3D,
    feature_flags: &[WallFeatureFlags],
    width_profile: &WidthProfile,
    fuzz_all_segments: bool,
    mode: FuzzySkinMode,
    fuzzy_skin_thickness: f32,
    fuzzy_skin_point_distance: f32,
    layer_index: u32,
    wall_index: u32,
    sampler: &S,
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
    let mut rng = NoiseRng::new(seed);

    let min_dist = fuzzy_skin_point_distance * 0.75;
    let range = fuzzy_skin_point_distance * 0.5;
    let resampling = sampler.resampling();
    let ripple_geometry = if resampling == Resampling::ArcLengthGrid {
        ripple_geometry(points)
    } else {
        None
    };

    let mut out_points: Vec<Point3WithWidth> = vec![points[0]];
    let mut out_flags: Vec<WallFeatureFlags> = vec![flag_for_index(feature_flags, 0)];
    let mut out_widths: Vec<f32> = vec![width_for_index(&width_profile.widths, 0)];

    let mut arc_cursor = 0.0_f64;
    for seg_idx in 0..points.len() - 1 {
        let p0 = &points[seg_idx];
        let p1 = &points[seg_idx + 1];
        let seg_flag = flag_for_index(feature_flags, seg_idx);
        let next_flag = flag_for_index(feature_flags, seg_idx + 1);
        let next_width = width_for_index(&width_profile.widths, seg_idx + 1);

        // Should this segment be fuzzed?
        let should_fuzz = fuzz_all_segments || seg_flag.fuzzy_skin;
        let mut p1_emitted = false;

        let dx = p1.x - p0.x;
        let dy = p1.y - p0.y;
        let seg_len = (dx * dx + dy * dy).sqrt();
        let seg_len_mm = f64::from(dx).hypot(f64::from(dy));
        let seg_arc_end = arc_cursor + seg_len_mm;

        if should_fuzz && seg_len >= 1e-8 {
            if mode == FuzzySkinMode::Extrusion {
                // Extrusion mode moves nothing and inserts no subdivision
                // points: keep the point count, perturb the end vertex's
                // extrusion width on both parallel channels.
                let unit = sampler.sample(
                    &mut rng,
                    &SamplePoint {
                        x_mm: p1.x,
                        y_mm: p1.y,
                        z_mm: p1.z,
                        arc_mm: if resampling == Resampling::ArcLengthGrid {
                            seg_arc_end
                        } else {
                            0.0
                        },
                        anchor_arc_mm: ripple_geometry.map_or(0.0, |g| g.1),
                        perimeter_mm: ripple_geometry.map_or(0.0, |g| g.0),
                        layer_index,
                        wall_index,
                    },
                );
                let sample = unit * fuzzy_skin_thickness;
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

                if resampling == Resampling::ArcLengthGrid {
                    if let Some((perimeter_mm, anchor_arc_mm)) = ripple_geometry {
                        let step_mm = f64::from(fuzzy_skin_point_distance);
                        let step_mm = step_mm.max(f64::from(f32::EPSILON));
                        let first_s = (arc_cursor / step_mm).ceil() * step_mm;
                        let mut s = first_s;
                        while s < seg_arc_end {
                            let t_mm = (s - arc_cursor) / seg_len_mm;
                            let t = t_mm as f32;
                            let base_x = p0.x + dx * t;
                            let base_y = p0.y + dy * t;
                            let base_z = p0.z + (p1.z - p0.z) * t;
                            let unit = sampler.sample(
                                &mut rng,
                                &SamplePoint {
                                    x_mm: base_x,
                                    y_mm: base_y,
                                    z_mm: base_z,
                                    arc_mm: s,
                                    anchor_arc_mm,
                                    perimeter_mm,
                                    layer_index,
                                    wall_index,
                                },
                            );
                            let sample = unit * fuzzy_skin_thickness;
                            emit_sample(
                                mode,
                                p0,
                                p1,
                                &seg_flag,
                                next_width,
                                perp_x,
                                perp_y,
                                base_x,
                                base_y,
                                base_z,
                                t,
                                sample,
                                &mut out_points,
                                &mut out_flags,
                                &mut out_widths,
                            );
                            s += step_mm;
                        }
                    }
                } else {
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
                        let unit = sampler.sample(
                            &mut rng,
                            &SamplePoint {
                                x_mm: base_x,
                                y_mm: base_y,
                                z_mm: base_z,
                                arc_mm: 0.0,
                                anchor_arc_mm: 0.0,
                                perimeter_mm: 0.0,
                                layer_index,
                                wall_index,
                            },
                        );
                        let sample = unit * fuzzy_skin_thickness;
                        emit_sample(
                            mode,
                            p0,
                            p1,
                            &seg_flag,
                            next_width,
                            perp_x,
                            perp_y,
                            base_x,
                            base_y,
                            base_z,
                            t,
                            sample,
                            &mut out_points,
                            &mut out_flags,
                            &mut out_widths,
                        );
                        emitted_sample = true;

                        dist += min_dist + rng.next_f32().abs() * range;
                    }

                    if !emitted_sample {
                        let t = 0.5;
                        let base_x = p0.x + dx * t;
                        let base_y = p0.y + dy * t;
                        let base_z = p0.z + (p1.z - p0.z) * t;
                        let unit = sampler.sample(
                            &mut rng,
                            &SamplePoint {
                                x_mm: base_x,
                                y_mm: base_y,
                                z_mm: base_z,
                                arc_mm: 0.0,
                                anchor_arc_mm: 0.0,
                                perimeter_mm: 0.0,
                                layer_index,
                                wall_index,
                            },
                        );
                        let sample = unit * fuzzy_skin_thickness;
                        emit_sample(
                            mode,
                            p0,
                            p1,
                            &seg_flag,
                            next_width,
                            perp_x,
                            perp_y,
                            base_x,
                            base_y,
                            base_z,
                            t,
                            sample,
                            &mut out_points,
                            &mut out_flags,
                            &mut out_widths,
                        );
                    }
                }
            }
        }

        if !p1_emitted {
            out_points.push(*p1);
            out_flags.push(next_flag);
            out_widths.push(next_width);
        }
        arc_cursor = seg_arc_end;
    }

    (out_points, out_flags, out_widths)
}

/// Emit one resampled vertex for `Displacement` or `Combined` mode.
#[allow(clippy::too_many_arguments)]
fn emit_sample(
    mode: FuzzySkinMode,
    p0: &Point3WithWidth,
    p1: &Point3WithWidth,
    seg_flag: &WallFeatureFlags,
    next_width: f32,
    perp_x: f32,
    perp_y: f32,
    base_x: f32,
    base_y: f32,
    base_z: f32,
    t: f32,
    sample: f32,
    out_points: &mut Vec<Point3WithWidth>,
    out_flags: &mut Vec<WallFeatureFlags>,
    out_widths: &mut Vec<f32>,
) {
    let (offset, point_width, profile_width) = match mode {
        FuzzySkinMode::Displacement => (sample, p1.width, next_width),
        FuzzySkinMode::Combined => {
            let width = perturbed_width(next_width, sample);
            ((width - next_width) / 2.0, width, width)
        }
        FuzzySkinMode::Extrusion => unreachable!("extrusion never calls emit_sample"),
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

/// Closed-loop ripple geometry: `(perimeter_mm, anchor_arc_mm)`.
///
/// Canonical `ripple_anchor_arc_mm` (`FuzzySkin.cpp`): the anchor is the
/// leftmost crossing of `y = 0` (fallback: the vertex with the smallest `|y|`),
/// projected onto the nearest point of the wall polyline; the returned anchor
/// is its cumulative arc length in millimetres.
fn ripple_geometry(points: &[Point3WithWidth]) -> Option<(f64, f64)> {
    if points.len() < 2 {
        return None;
    }
    let mut perimeter_mm = 0.0_f64;
    for pair in points.windows(2) {
        let dx = f64::from(pair[1].x) - f64::from(pair[0].x);
        let dy = f64::from(pair[1].y) - f64::from(pair[0].y);
        perimeter_mm += dx.hypot(dy);
    }
    if perimeter_mm < 1e-6 {
        return None;
    }

    let mut found_crossing = false;
    let mut anchor_x = 0.0_f64;
    let mut anchor_y = 0.0_f64;
    for pair in points.windows(2) {
        let xa = f64::from(pair[0].x);
        let ya = f64::from(pair[0].y);
        let xb = f64::from(pair[1].x);
        let yb = f64::from(pair[1].y);
        if (ya <= 0.0 && yb >= 0.0) || (ya >= 0.0 && yb <= 0.0) {
            let t = if (yb - ya).abs() < 1e-9 {
                0.0
            } else {
                ya / (ya - yb)
            };
            let t = t.clamp(0.0, 1.0);
            let x_cross = xa + t * (xb - xa);
            if !found_crossing || x_cross < anchor_x {
                anchor_x = x_cross;
                anchor_y = 0.0;
                found_crossing = true;
            }
        }
    }
    if !found_crossing {
        let mut best_abs_y = f64::INFINITY;
        for point in points {
            let y = f64::from(point.y);
            if y.abs() < best_abs_y {
                best_abs_y = y.abs();
                anchor_x = f64::from(point.x);
                anchor_y = y;
            }
        }
    }

    let mut best_dist_sq = f64::INFINITY;
    let mut anchor_arc_mm = 0.0_f64;
    let mut accum_mm = 0.0_f64;
    for pair in points.windows(2) {
        let xa = f64::from(pair[0].x);
        let ya = f64::from(pair[0].y);
        let dx = f64::from(pair[1].x) - xa;
        let dy = f64::from(pair[1].y) - ya;
        let seg_len = dx.hypot(dy);
        if seg_len > 1e-9 {
            let t = (((anchor_x - xa) * dx + (anchor_y - ya) * dy) / (seg_len * seg_len))
                .clamp(0.0, 1.0);
            let px = xa + dx * t;
            let py = ya + dy * t;
            let dist_sq = (px - anchor_x).powi(2) + (py - anchor_y).powi(2);
            if dist_sq < best_dist_sq {
                best_dist_sq = dist_sq;
                anchor_arc_mm = accum_mm + t * seg_len;
            }
        }
        accum_mm += seg_len;
    }
    Some((perimeter_mm, anchor_arc_mm))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rng_deterministic() {
        let mut r1 = NoiseRng::new(42);
        let mut r2 = NoiseRng::new(42);
        for _ in 0..100 {
            assert_eq!(r1.next_f32().to_bits(), r2.next_f32().to_bits());
        }
    }

    #[test]
    fn rng_range() {
        let mut r = NoiseRng::new(123);
        for _ in 0..1000 {
            let v = r.next_f32();
            assert!((-1.0..=1.0).contains(&v), "RNG out of range: {v}");
        }
    }

    #[test]
    fn ripple_phase_shift_matches_canonical_formula() {
        assert_eq!(ripple_phase_shift_rad(0, 50.0, 1), 0.0);
        assert_eq!(ripple_phase_shift_rad(1, 50.0, 1), std::f64::consts::PI);
        assert_eq!(ripple_phase_shift_rad(3, 50.0, 2), std::f64::consts::PI);
        assert_eq!(ripple_phase_shift_rad(2, 50.0, 2), std::f64::consts::PI);
        assert_eq!(ripple_phase_shift_rad(5, 0.0, 1), 0.0);
        assert_eq!(ripple_phase_shift_rad(5, 50.0, 0), 0.0);
    }
}
