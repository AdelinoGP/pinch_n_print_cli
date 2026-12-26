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

#![warn(missing_docs)]
#![warn(unused_imports)]

use slicer_ir::{
    ConfigView, ExPolygon, ExtrusionPath3D, ExtrusionRole, SupportEntry, SupportPlanRole,
    SupportRole,
};
use slicer_sdk::builders::SupportOutputBuilder;
use slicer_sdk::error::ModuleError;
use slicer_sdk::slicer_module;
use slicer_sdk::traits::LayerModule;
use slicer_sdk::views::{SliceRegionView, SupportPlanView};

/// Canonical `SCALED_EPSILON` equivalent at PnP's 100 nm/unit scale (1 unit
/// represented in millimetres, matching the body holders' `closing_ex`).
const CLOSING_EPSILON_MM: f64 = 0.0001;

/// Support body path linker for `Layer::SupportPostProcess`.
pub struct SupportLinker {
    /// Extrusion line width in millimeters.
    line_width: f32,
    /// Layer height in millimeters (for flow spacing).
    layer_height: f32,
}

impl SupportLinker {
    fn push_entry_path(
        output: &mut SupportOutputBuilder,
        role: SupportRole,
        path: ExtrusionPath3D,
    ) -> Result<(), ModuleError> {
        match role {
            SupportRole::SupportBody | SupportRole::Ironing => output.push_support_path(path),
            SupportRole::TopInterface => output.push_interface_path(path, true),
            SupportRole::BottomInterface => output.push_base_interface_path(path, false),
            SupportRole::Raft => output.push_raft_path(path),
        }
        .map_err(|message| ModuleError::fatal(2, message))
    }

    fn link_body_paths(
        &self,
        entry: &SupportEntry,
        support_queries: &SupportPlanView,
    ) -> Result<Vec<ExtrusionPath3D>, ModuleError> {
        let s_mm = slicer_core::flow::line_width_to_spacing(self.line_width, self.layer_height)
            .map_err(|error| ModuleError::non_fatal(333, error.to_string()))?;
        let (body_paths, other_paths): (Vec<_>, Vec<_>) = entry
            .paths
            .iter()
            .cloned()
            .partition(|path| path.role == ExtrusionRole::SupportMaterial);

        let plan_entries = support_queries.support_plan_entries_for(
            entry.object_id.as_str(),
            entry.region_id,
            &entry.variant_chain,
        );
        let polygons: Vec<ExPolygon> = plan_entries
            .iter()
            .filter(|plan_entry| {
                plan_entry.decline_reason.is_none() && plan_entry.family_id == entry.family_id
            })
            .flat_map(|plan_entry| {
                plan_entry
                    .roles
                    .iter()
                    .filter(|role_region| role_region.role == SupportPlanRole::SupportBody)
                    .flat_map(|role_region| role_region.regions.iter().cloned())
            })
            .collect();

        let linked = if body_paths.len() >= 2 && !polygons.is_empty() {
            let closed = slicer_core::polygon_ops::closing_ex(
                &polygons,
                CLOSING_EPSILON_MM,
                slicer_core::polygon_ops::OffsetJoinType::Square,
            );
            let inset = slicer_core::polygon_ops::offset(
                &closed,
                -0.5 * s_mm,
                slicer_core::polygon_ops::OffsetJoinType::Square,
                0.0,
            );
            if inset.is_empty() {
                body_paths
            } else {
                let graph = slicer_path_connect::BoundaryInfillGraph::new(&inset);
                slicer_path_connect::chain_or_connect_infill(
                    body_paths,
                    &graph,
                    slicer_path_connect::AnchorParams::solid(),
                )
            }
        } else {
            body_paths
        };

        let mut out = linked;
        out.extend(other_paths);
        Ok(out)
    }
}

#[slicer_module]
impl LayerModule for SupportLinker {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        let nozzle_diameter = config.require_float("nozzle_diameter")?;
        let raw_line_width = config.require_float("line_width")? as f32;
        let fallback_line_width = match raw_line_width {
            w if w > 0.0 => w,
            _ if nozzle_diameter > 0.0 => nozzle_diameter as f32,
            _ => 0.4,
        };
        let line_width = config
            .get_abs_value("support_line_width", nozzle_diameter)
            .or_else(|| config.get_int("support_line_width").map(|v| v as f64))
            .map(|width| {
                if width > 0.0 {
                    width as f32
                } else {
                    fallback_line_width
                }
            })
            .filter(|width| *width > 0.0)
            .unwrap_or(fallback_line_width);
        let layer_height = config.require_float("layer_height")? as f32;
        Ok(Self {
            line_width,
            layer_height,
        })
    }

    fn run_support_postprocess(
        &self,
        _layer_index: u32,
        _regions: &[SliceRegionView],
        prior_support: &[SupportEntry],
        support_queries: &SupportPlanView,
        output: &mut SupportOutputBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        if prior_support.is_empty() {
            return Ok(());
        }

        for entry in prior_support {
            output.begin_region(&entry.object_id, entry.region_id, &entry.variant_chain);
            if entry.family_id == "traditional" && entry.role == SupportRole::SupportBody {
                for path in self.link_body_paths(entry, support_queries)? {
                    output
                        .push_support_path(path)
                        .map_err(|message| ModuleError::fatal(2, message))?;
                }
            } else {
                for path in &entry.paths {
                    Self::push_entry_path(output, entry.role, path.clone())?;
                }
            }
        }
        Ok(())
    }
}
