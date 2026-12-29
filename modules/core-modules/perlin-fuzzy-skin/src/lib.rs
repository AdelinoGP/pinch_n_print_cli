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
//! Perlin fractal-noise fuzzy skin generator (`claim:fuzzy-skin-generator`).
//!
//! Implements canonical `get_noise_module`'s Perlin arm: a libnoise-style
//! fractal Perlin noise sampled at millimetre coordinates, receiving
//! `SetFrequency(1 / fuzzy_skin_scale)`, `SetOctaveCount(fuzzy_skin_octaves)`,
//! and `SetPersistence(fuzzy_skin_persistence)`. The algorithm is an in-tree
//! Rust port of the published libnoise Perlin structure (DIV-2), not bit-exact
//! libnoise gradient tables.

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

const GRADIENTS: [[f64; 3]; 12] = [
    [1.0, 1.0, 0.0],
    [-1.0, 1.0, 0.0],
    [1.0, -1.0, 0.0],
    [-1.0, -1.0, 0.0],
    [1.0, 0.0, 1.0],
    [-1.0, 0.0, 1.0],
    [1.0, 0.0, -1.0],
    [-1.0, 0.0, -1.0],
    [0.0, 1.0, 1.0],
    [0.0, -1.0, 1.0],
    [0.0, 1.0, -1.0],
    [0.0, -1.0, -1.0],
];

fn fade(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + t * (b - a)
}

fn hash_lattice(x: i64, y: i64, z: i64) -> u64 {
    let mut h = (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
        ^ (z as u64).wrapping_mul(0x1656_67B1_9E37_79F9);
    h ^= h >> 30;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^ (h >> 31)
}

fn grad(hash: u64, x: f64, y: f64, z: f64) -> f64 {
    let g = GRADIENTS[(hash % 12) as usize];
    g[0] * x + g[1] * y + g[2] * z
}

/// Raw improved-Perlin gradient noise, approximately in `[-1, 1]`.
fn perlin_raw(x: f64, y: f64, z: f64) -> f64 {
    let xi = x.floor() as i64;
    let yi = y.floor() as i64;
    let zi = z.floor() as i64;
    let xf = x - xi as f64;
    let yf = y - yi as f64;
    let zf = z - zi as f64;
    let u = fade(xf);
    let v = fade(yf);
    let w = fade(zf);

    let c000 = grad(hash_lattice(xi, yi, zi), xf, yf, zf);
    let c100 = grad(hash_lattice(xi + 1, yi, zi), xf - 1.0, yf, zf);
    let c010 = grad(hash_lattice(xi, yi + 1, zi), xf, yf - 1.0, zf);
    let c110 = grad(hash_lattice(xi + 1, yi + 1, zi), xf - 1.0, yf - 1.0, zf);
    let c001 = grad(hash_lattice(xi, yi, zi + 1), xf, yf, zf - 1.0);
    let c101 = grad(hash_lattice(xi + 1, yi, zi + 1), xf - 1.0, yf, zf - 1.0);
    let c011 = grad(hash_lattice(xi, yi + 1, zi + 1), xf, yf - 1.0, zf - 1.0);
    let c111 = grad(
        hash_lattice(xi + 1, yi + 1, zi + 1),
        xf - 1.0,
        yf - 1.0,
        zf - 1.0,
    );

    let x00 = lerp(c000, c100, u);
    let x10 = lerp(c010, c110, u);
    let x01 = lerp(c001, c101, u);
    let x11 = lerp(c011, c111, u);
    let y0 = lerp(x00, x10, v);
    let y1 = lerp(x01, x11, v);
    // Improved Perlin gradient noise on these 12 unit-diagonal gradients
    // spans roughly [-0.5, 0.5]; scale to the canonical [-1, 1] sample range.
    (lerp(y0, y1, w) * 2.0).clamp(-1.0, 1.0)
}

/// Fractal Perlin noise with canonical frequency/octave/persistence controls.
fn perlin_fbm(x: f64, y: f64, z: f64, octaves: u32, persistence: f64) -> f64 {
    let mut frequency = 1.0_f64;
    let mut amplitude = 1.0_f64;
    let mut sum = 0.0_f64;
    for _ in 0..octaves.max(1) {
        sum += perlin_raw(x * frequency, y * frequency, z * frequency) * amplitude;
        amplitude *= persistence;
        frequency *= 2.0;
    }
    sum.clamp(-1.0, 1.0)
}

struct PerlinNoise {
    frequency: f64,
    octaves: u32,
    persistence: f64,
}

impl NoiseSampler for PerlinNoise {
    fn sample(&self, _rng: &mut NoiseRng, point: &SamplePoint) -> f32 {
        perlin_fbm(
            f64::from(point.x_mm) * self.frequency,
            f64::from(point.y_mm) * self.frequency,
            f64::from(point.z_mm) * self.frequency,
            self.octaves,
            self.persistence,
        ) as f32
    }
}

/// Perlin fractal-noise fuzzy skin generator.
pub struct PerlinFuzzySkin {
    settings: FuzzySkinSettings,
    sampler: PerlinNoise,
}

#[slicer_module]
impl LayerModule for PerlinFuzzySkin {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        let settings = FuzzySkinSettings::from_config(config)?;
        let scale = config.require_float("fuzzy_skin_scale")?;
        let octaves = config.require_int("fuzzy_skin_octaves")?;
        let persistence = config.require_float("fuzzy_skin_persistence")?;
        if !scale.is_finite() || scale <= 0.0 {
            return Err(ModuleError::fatal(
                2,
                format!("perlin-fuzzy-skin: fuzzy_skin_scale must be a positive finite number, got {scale}"),
            ));
        }
        let octaves = u32::try_from(octaves).map_err(|_| {
            ModuleError::fatal(
                2,
                format!("perlin-fuzzy-skin: fuzzy_skin_octaves must be in 1..=10, got {octaves}"),
            )
        })?;
        if !persistence.is_finite() || persistence <= 0.0 {
            return Err(ModuleError::fatal(
                2,
                format!(
                    "perlin-fuzzy-skin: fuzzy_skin_persistence must be a positive finite number, got {persistence}"
                ),
            ));
        }
        Ok(Self {
            settings,
            sampler: PerlinNoise {
                frequency: 1.0 / scale,
                octaves,
                persistence,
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
