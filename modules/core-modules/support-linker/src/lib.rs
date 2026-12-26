// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: Fill/FillBase.cpp::chain_or_connect_infill
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Support body path linker (ADR-0025).
//!
//! Runs at `Layer::SupportPostProcess` and connects traditional `SupportBody`
//! paths along their half-spacing-inset `SupportPlanIR` boundary using the
//! shared `slicer_path_connect::chain_or_connect_infill` engine
//! (`AnchorParams::solid()`). Forwards all other entries verbatim.
//!
//! NOTE: the full linking implementation requires the
//! `slicer:layer-support-postprocess@2.0.0` WIT (prior-support +
//! support-queries parameters, packet step 5). Against the current @1.0.0
//! contract this module is a manifest-correct no-op passthrough.

#![warn(missing_docs)]
#![warn(unused_imports)]

use slicer_ir::ConfigView;
use slicer_sdk::builders::SupportOutputBuilder;
use slicer_sdk::error::ModuleError;
use slicer_sdk::slicer_module;
use slicer_sdk::traits::LayerModule;
use slicer_sdk::views::SliceRegionView;

/// Support body path linker for `Layer::SupportPostProcess`.
pub struct SupportLinker {
    /// Extrusion line width in millimeters.
    #[allow(dead_code)]
    line_width: f32,
}

#[slicer_module]
impl LayerModule for SupportLinker {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        let nozzle_diameter = config.require_float("nozzle_diameter")?;
        let raw_line_width = config.require_float("line_width")? as f32;
        let line_width = match raw_line_width {
            w if w > 0.0 => w,
            _ if nozzle_diameter > 0.0 => nozzle_diameter as f32,
            _ => 0.4,
        };
        Ok(Self { line_width })
    }

    fn run_support_postprocess(
        &self,
        _layer_index: u32,
        _regions: &[SliceRegionView],
        _output: &mut SupportOutputBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        // Against the @1.0.0 WIT contract there is no prior-support input to
        // link; the @2.0.0 bump (packet step 5) adds prior-support +
        // support-queries and activates the chain_or_connect_infill path.
        Ok(())
    }
}
