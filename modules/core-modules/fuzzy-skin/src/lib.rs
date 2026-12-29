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
//! Fuzzy skin module (canonical `classic` / `UniformNoise` holder).
//!
//! Implements `LayerModule::run_wall_postprocess` for the
//! `Layer::PerimetersPostProcess` stage. All shared behavior — the canonical
//! `should_fuzzify` gate, the `fuzzy_skin_mode` switch, and the resampling
//! walk — lives in `fuzzy-skin-core`; this crate contributes only its
//! `UniformNoise` sampler (the historical xorshift32 `NoiseRng`, byte-identical
//! to the pre-extraction `Rng`) and the `LayerModule` wiring.
//!
//! Core algorithm adapted from canonical `fuzzy_polyline` and
//! `fuzzy_extrusion_line` (`FuzzySkin.cpp`).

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

/// Canonical `UniformNoise` sampler: one `NoiseRng` draw in `[-1, 1]` per
/// sample, ignoring position (no frequency, octave, or persistence setter).
struct ClassicNoise;

impl NoiseSampler for ClassicNoise {
    fn sample(&self, rng: &mut NoiseRng, _point: &SamplePoint) -> f32 {
        rng.next_f32()
    }
}

/// Fuzzy skin module.
///
/// Selectively perturbs wall perimeter points to create a rough textured
/// surface finish. Uses the deterministic seeded `NoiseRng` for reproducible
/// output.
pub struct FuzzySkinModule {
    /// Shared gate, mode switch, and noise parameters.
    settings: FuzzySkinSettings,
}

#[slicer_module]
impl LayerModule for FuzzySkinModule {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        Ok(Self {
            settings: FuzzySkinSettings::from_config(config)?,
        })
    }

    fn run_wall_postprocess(
        &self,
        layer_index: u32,
        regions: &[PerimeterRegionView],
        output: &mut PerimeterOutputBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        run_wall_postprocess_with(&self.settings, &ClassicNoise, layer_index, regions, output)
    }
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
}
