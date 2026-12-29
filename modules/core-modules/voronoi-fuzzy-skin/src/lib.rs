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
//! Voronoi cell-noise fuzzy skin generator (`claim:fuzzy-skin-generator`).
//!
//! Implements canonical `get_noise_module`'s Voronoi arm: a libnoise-style
//! 3D Voronoi cell noise receiving only `SetFrequency(1 / fuzzy_skin_scale)`
//! and the fixed `SetDisplacement(1.0)`. Canonical never calls `SetOctaveCount`
//! or `SetPersistence` on Voronoi, so this generator is deliberately
//! byte-identical across `fuzzy_skin_octaves` and `fuzzy_skin_persistence`
//! values (AC-6). In-tree Rust port (DIV-2).

#![warn(missing_docs)]
#![warn(unused_imports)]

use fuzzy_skin_core::{
    run_wall_postprocess_with, FuzzySkinSettings, NoiseRng, NoiseSampler, SamplePoint,
};
use slicer_ir::ConfigView;
use slicer_sdk::builders::PerimeterOutputBuilder;
use slicer_sdk::error::ModuleError;
use slicer_sdk::slicer_module;
use slicer_sdk::traits::LayerModule;
use slicer_sdk::views::PerimeterRegionView;

/// Fixed `SetDisplacement(1.0)` canonical applies to its Voronoi module.
const VORONOI_DISPLACEMENT: f64 = 1.0;

fn hash_cell(x: i64, y: i64, z: i64) -> u64 {
    let mut h = (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
        ^ (z as u64).wrapping_mul(0x1656_67B1_9E37_79F9);
    h ^= h >> 30;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^ (h >> 31)
}

fn feature_point(cell_x: i64, cell_y: i64, cell_z: i64) -> [f64; 3] {
    let h = hash_cell(cell_x, cell_y, cell_z);
    let unit = |shift: u32| {
        let bits = ((h >> shift) & 0xFFFF) as f64;
        bits / 65536.0
    };
    [unit(0), unit(16), unit(32)]
}

/// Voronoi cell noise: distance to the nearest hashed feature point in the
/// 3x3x3 cell neighbourhood, scaled by `VORONOI_DISPLACEMENT`.
///
/// Libnoise's `Voronoi::GetValue` is the positive distance to the nearest
/// feature point times the displacement (`SetDisplacement(1.0)` here), so the
/// sample lies in `[0, 1]` within the trait's `[-1, 1]` range rather than
/// being centred around zero (this preserves canonical's one-sided outward
/// bulge structure).
fn voronoi_value(x: f64, y: f64, z: f64) -> f64 {
    let cell_x = x.floor() as i64;
    let cell_y = y.floor() as i64;
    let cell_z = z.floor() as i64;
    let mut min_distance_sq = f64::INFINITY;
    for dx in -1..=1 {
        for dy in -1..=1 {
            for dz in -1..=1 {
                let cx = cell_x + i64::from(dx);
                let cy = cell_y + i64::from(dy);
                let cz = cell_z + i64::from(dz);
                let feature = feature_point(cx, cy, cz);
                let px = cx as f64 + feature[0] - x;
                let py = cy as f64 + feature[1] - y;
                let pz = cz as f64 + feature[2] - z;
                let distance_sq = px * px + py * py + pz * pz;
                if distance_sq < min_distance_sq {
                    min_distance_sq = distance_sq;
                }
            }
        }
    }
    let distance = min_distance_sq.sqrt() * VORONOI_DISPLACEMENT;
    distance.clamp(0.0, 1.0)
}

struct VoronoiNoise {
    frequency: f64,
}

impl NoiseSampler for VoronoiNoise {
    fn sample(&self, _rng: &mut NoiseRng, point: &SamplePoint) -> f32 {
        voronoi_value(
            f64::from(point.x_mm) * self.frequency,
            f64::from(point.y_mm) * self.frequency,
            f64::from(point.z_mm) * self.frequency,
        ) as f32
    }
}

/// Voronoi cell-noise fuzzy skin generator.
pub struct VoronoiFuzzySkin {
    settings: FuzzySkinSettings,
    sampler: VoronoiNoise,
}

#[slicer_module]
impl LayerModule for VoronoiFuzzySkin {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        let settings = FuzzySkinSettings::from_config(config)?;
        let scale = config.require_float("fuzzy_skin_scale")?;
        // Declared identically on every coherent generator; canonical Voronoi
        // receives neither SetOctaveCount nor SetPersistence, so neither value
        // reaches the noise kernel.
        let _octaves = config.require_int("fuzzy_skin_octaves")?;
        let _persistence = config.require_float("fuzzy_skin_persistence")?;
        if !scale.is_finite() || scale <= 0.0 {
            return Err(ModuleError::fatal(
                2,
                format!("voronoi-fuzzy-skin: fuzzy_skin_scale must be a positive finite number, got {scale}"),
            ));
        }
        Ok(Self {
            settings,
            sampler: VoronoiNoise {
                frequency: 1.0 / scale,
            },
        })
    }

    fn run_wall_postprocess(
        &self,
        layer_index: u32,
        regions: &[PerimeterRegionView],
        output: &mut PerimeterOutputBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        run_wall_postprocess_with(&self.settings, &self.sampler, layer_index, regions, output)
    }
}
