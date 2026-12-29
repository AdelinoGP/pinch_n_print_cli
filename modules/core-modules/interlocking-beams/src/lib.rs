// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Feature/Interlocking/InterlockingGenerator.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Interlocking beams module (`com.core.interlocking-beams`).
//!
//! Implements `PrepassModule::run_prepass_slice_postprocess` for the
//! `PrePass::SlicePostProcess` stage. Reads the six canonical `interlocking_*`
//! keys plus the co-declared wall-width readers through the global
//! `ConfigView`, pairs distinct material-tool regions on each object, and emits
//! one `set_polygons` update per changed region.

#![warn(missing_docs)]
#![warn(unused_imports)]

pub mod interlocking;
pub mod voxel;

use std::collections::{BTreeMap, BTreeSet};

use slicer_core::flow::{resolve_role_width, RoleWidthContext};
use slicer_ir::{
    is_modifier_namespace_id, ConfigView, ExPolygon, ExtrusionRole, PaintValue, RegionKey,
    MODIFIER_FOOTPRINT_REGION_ID,
};
use slicer_sdk::error::ModuleError;
use slicer_sdk::prepass_builders::SlicePostProcessOutput;
use slicer_sdk::prepass_types::{LayerPlanView, MeshObjectView, SlicePostProcessView};
use slicer_sdk::slicer_module;
use slicer_sdk::traits::PrepassModule;

use crate::interlocking::{generate_interlocking_structure, InterlockingParams};

/// Manifest key: canonical `interlocking_beam` enable flag.
pub const KEY_INTERLOCKING_BEAM: &str = "interlocking_beam";
/// Manifest key: `interlocking_beam_width` in millimetres.
pub const KEY_INTERLOCKING_BEAM_WIDTH: &str = "interlocking_beam_width";
/// Manifest key: `interlocking_beam_layer_count` in layers.
pub const KEY_INTERLOCKING_BEAM_LAYER_COUNT: &str = "interlocking_beam_layer_count";
/// Manifest key: `interlocking_depth` in beam cells.
pub const KEY_INTERLOCKING_DEPTH: &str = "interlocking_depth";
/// Manifest key: `interlocking_orientation` in degrees.
pub const KEY_INTERLOCKING_ORIENTATION: &str = "interlocking_orientation";
/// Manifest key: `interlocking_boundary_avoidance` in beam cells.
pub const KEY_INTERLOCKING_BOUNDARY_AVOIDANCE: &str = "interlocking_boundary_avoidance";
/// Co-declared host-owned base line width key.
pub const KEY_LINE_WIDTH: &str = "line_width";
/// Co-declared host-owned per-extruder nozzle diameter key.
pub const KEY_NOZZLE_DIAMETER: &str = "nozzle_diameter";
/// Co-declared host-owned outer-wall line width key.
pub const KEY_OUTER_WALL_LINE_WIDTH: &str = "outer_wall_line_width";

/// Interlocking-beams `PrePass::SlicePostProcess` module.
pub struct InterlockingBeams;

/// Resolve the module's `InterlockingParams` from the global config view.
///
/// `outer_wall_line_width` is read through `get_abs_value` against the nozzle
/// diameter (percent expansion); the auto sentinel `0` falls through
/// `resolve_role_width` to the base `line_width`.
#[must_use]
pub fn params_from_config(config: &ConfigView) -> InterlockingParams {
    let line_width = config.get_float(KEY_LINE_WIDTH).unwrap_or(0.0) as f32;
    let nozzle_diameter = config.get_float(KEY_NOZZLE_DIAMETER).unwrap_or(0.0) as f32;
    let outer_wall_line_width = config
        .get_abs_value(KEY_OUTER_WALL_LINE_WIDTH, f64::from(nozzle_diameter))
        .unwrap_or(0.0) as f32;
    let width_context = RoleWidthContext {
        line_width,
        nozzle_diameter,
        outer_wall_line_width,
        ..RoleWidthContext::default()
    };
    let width_mm = resolve_role_width(ExtrusionRole::OuterWall, false, false, &width_context);
    InterlockingParams {
        interlocking_beam: config.get_bool(KEY_INTERLOCKING_BEAM).unwrap_or(false),
        beam_width_mm: config.get_float(KEY_INTERLOCKING_BEAM_WIDTH).unwrap_or(0.8),
        beam_layer_count: config
            .get_int(KEY_INTERLOCKING_BEAM_LAYER_COUNT)
            .unwrap_or(2),
        depth: config.get_int(KEY_INTERLOCKING_DEPTH).unwrap_or(2),
        orientation_deg: config
            .get_float(KEY_INTERLOCKING_ORIENTATION)
            .unwrap_or(22.5),
        boundary_avoidance: config
            .get_int(KEY_INTERLOCKING_BOUNDARY_AVOIDANCE)
            .unwrap_or(2),
        flow_width_units: slicer_ir::mm_to_units(width_mm),
    }
}

/// Material tool index carried by a variant chain: the first
/// `("material", PaintValue::ToolIndex(n))` entry, defaulting to base tool `0`.
#[must_use]
pub fn material_tool_index(variant_chain: &[(String, PaintValue)]) -> u32 {
    for (semantic, value) in variant_chain {
        if semantic == "material" {
            if let PaintValue::ToolIndex(tool) = value {
                return *tool;
            }
        }
    }
    0
}

struct RegionState {
    layers: Vec<Vec<ExPolygon>>,
    entries: Vec<(usize, RegionKey, Vec<ExPolygon>)>,
}

#[slicer_module]
impl PrepassModule for InterlockingBeams {
    fn from_config(_config: &ConfigView) -> Result<Self, ModuleError> {
        Ok(Self)
    }

    fn run_prepass_slice_postprocess(
        &self,
        _objects: &[MeshObjectView],
        _layer_plan: &LayerPlanView,
        output: &mut SlicePostProcessOutput,
        config: &ConfigView,
        regions: &SlicePostProcessView,
    ) -> Result<(), ModuleError> {
        let params = params_from_config(config);
        if !params.is_enabled() {
            return Ok(());
        }

        let mut objects: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (index, region) in regions.regions.iter().enumerate() {
            let region_id = region.key.region_id;
            if region_id == MODIFIER_FOOTPRINT_REGION_ID || is_modifier_namespace_id(region_id) {
                continue;
            }
            objects
                .entry(region.key.object_id.clone())
                .or_default()
                .push(index);
        }

        for (_object_id, indices) in objects {
            let mut layer_indices = BTreeSet::new();
            for &index in &indices {
                layer_indices.insert(regions.regions[index].key.global_layer_index);
            }
            let local_layers: BTreeMap<u32, usize> = layer_indices
                .iter()
                .enumerate()
                .map(|(local, global)| (*global, local))
                .collect();
            let layer_count = layer_indices.len();
            let mut state_map: BTreeMap<(u64, Vec<(String, PaintValue)>), (u32, RegionState)> =
                BTreeMap::new();
            for &index in &indices {
                let input = &regions.regions[index];
                let identity = (input.key.region_id, input.key.variant_chain.clone());
                let local = local_layers[&input.key.global_layer_index];
                let tool = material_tool_index(&input.key.variant_chain);
                let (state_tool, state) = state_map.entry(identity).or_insert_with(|| {
                    (
                        tool,
                        RegionState {
                            layers: vec![Vec::new(); layer_count],
                            entries: Vec::new(),
                        },
                    )
                });
                let _ = state_tool;
                state.layers[local] = input.polygons.clone();
                state
                    .entries
                    .push((local, input.key.clone(), input.polygons.clone()));
            }
            let mut states: Vec<(u32, RegionState)> = state_map.into_values().collect();
            for state in &mut states {
                state.1.entries.sort_by(|left, right| {
                    left.0
                        .cmp(&right.0)
                        .then_with(|| left.1.region_id.cmp(&right.1.region_id))
                });
            }
            for index_a in 0..states.len() {
                for index_b in (index_a + 1)..states.len() {
                    if states[index_a].0 == states[index_b].0 {
                        continue;
                    }
                    let (before, after) = states.split_at_mut(index_b);
                    generate_interlocking_structure(
                        &mut before[index_a].1.layers,
                        &mut after[0].1.layers,
                        &params,
                    );
                }
            }
            for (_, state) in states {
                let RegionState { layers, entries } = state;
                for (local, key, original) in entries {
                    if layers[local] != original {
                        output
                            .set_polygons(key, layers[local].clone())
                            .map_err(|error| {
                                ModuleError::fatal(
                                    1,
                                    format!("interlocking-beams: set_polygons: {error}"),
                                )
                            })?;
                    }
                }
            }
        }
        Ok(())
    }
}
