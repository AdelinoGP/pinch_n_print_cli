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
//! Arc-length ripple fuzzy skin generator (`claim:fuzzy-skin-generator`).
//!
//! Implements canonical `fuzzy_polyline_ripple` / `fuzzy_extrusion_line_ripple`
//! through the shared `fuzzy-skin-core` walk: the shared core resamples on the
//! fixed global arc-length grid and computes the closed-loop perimeter/anchor,
//! while this crate contributes the arc-length sine sampler
//! `sin(N * 2π * (s - anchor) / perimeter + 2π + ripple_phase_shift_rad)`.
//! No noise module is consulted, so `fuzzy_skin_scale`, `fuzzy_skin_octaves`,
//! and `fuzzy_skin_persistence` are ignored (AC-7).

#![warn(missing_docs)]
#![warn(unused_imports)]

use std::f64::consts::TAU;

use fuzzy_skin_core::{
    ripple_phase_shift_rad, run_wall_postprocess_with, FuzzySkinSettings, NoiseRng, NoiseSampler,
    Resampling, SamplePoint,
};
use slicer_ir::ConfigView;
use slicer_sdk::builders::PerimeterOutputBuilder;
use slicer_sdk::error::ModuleError;
use slicer_sdk::slicer_module;
use slicer_sdk::traits::LayerModule;
use slicer_sdk::views::PerimeterRegionView;

struct RippleNoise {
    ripples_per_layer: f64,
    ripple_offset_percent: f64,
    layers_between_ripple_offset: u32,
}

impl NoiseSampler for RippleNoise {
    fn sample(&self, _rng: &mut NoiseRng, point: &SamplePoint) -> f32 {
        let phase_shift = ripple_phase_shift_rad(
            point.layer_index,
            self.ripple_offset_percent,
            self.layers_between_ripple_offset,
        );
        let phase = self.ripples_per_layer * TAU * (point.arc_mm - point.anchor_arc_mm)
            / point.perimeter_mm
            + TAU
            + phase_shift;
        phase.sin() as f32
    }

    fn resampling(&self) -> Resampling {
        Resampling::ArcLengthGrid
    }
}

/// Arc-length ripple fuzzy skin generator.
pub struct RippleFuzzySkin {
    settings: FuzzySkinSettings,
    sampler: RippleNoise,
}

#[slicer_module]
impl LayerModule for RippleFuzzySkin {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        let settings = FuzzySkinSettings::from_config(config)?;
        let ripples_per_layer = config.require_int("fuzzy_skin_ripples_per_layer")?;
        if ripples_per_layer <= 0 {
            return Err(ModuleError::fatal(
                2,
                format!(
                    "ripple-fuzzy-skin: fuzzy_skin_ripples_per_layer must be positive, got {ripples_per_layer}"
                ),
            ));
        }
        let ripple_offset_percent = config
            .get_abs_value("fuzzy_skin_ripple_offset", 100.0)
            .ok_or_else(|| {
                ModuleError::fatal(
                    2,
                    "ripple-fuzzy-skin: fuzzy_skin_ripple_offset must be a percent value",
                )
            })?;
        let layers_between = config.require_int("fuzzy_skin_layers_between_ripple_offset")?;
        if layers_between <= 0 {
            return Err(ModuleError::fatal(
                2,
                format!(
                    "ripple-fuzzy-skin: fuzzy_skin_layers_between_ripple_offset must be positive, got {layers_between}"
                ),
            ));
        }
        let layers_between_ripple_offset = u32::try_from(layers_between).map_err(|_| {
            ModuleError::fatal(
                2,
                format!(
                    "ripple-fuzzy-skin: fuzzy_skin_layers_between_ripple_offset is out of range, got {layers_between}"
                ),
            )
        })?;
        Ok(Self {
            settings,
            sampler: RippleNoise {
                ripples_per_layer: ripples_per_layer as f64,
                ripple_offset_percent,
                layers_between_ripple_offset,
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
